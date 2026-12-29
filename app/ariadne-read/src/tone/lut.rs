//! 调色用的查找表：Adobe/DaVinci 的 `.cube`、Lustre 的 `.3dl`、cineSpace 的 `.csp`、
//! Imageworks 的 `.spi1d`/`.spi3d`、松下的 `.vlt`、IRIDAS 的 `.look`、ASC CDL，和 ACES 的 `.clf`。

use std::sync::Arc;

use ariadne_lang::{t, tf};
use specular_core::Source;

use crate::office::xml::{El, parse};

type Rgb = [f32; 3];

/// 三维表最多每边多少格；一维的最多多少格。
const GRID: usize = 256;
const LONG: usize = 1 << 20;
/// 一个文件里最多画几份。
const MOST: usize = 24;

/// 一维的表：每个通道一条，数值从 `from` 到 `to` 平分。
#[derive(Debug)]
struct Ramp {
    from: Rgb,
    to: Rgb,
    rows: Vec<Rgb>,
}

/// 三维的表：红的走得最快。
#[derive(Debug)]
struct Cube {
    from: Rgb,
    to: Rgb,
    size: [usize; 3],
    rows: Vec<Rgb>,
}

/// 一步。
#[derive(Debug)]
enum Step {
    Ramp(Ramp),
    /// 输入不是平分的：每个通道自己的一串“输入、输出”。
    Bend([Vec<[f32; 2]>; 3]),
    Cube(Cube),
    /// 三行四列。
    Matrix([[f32; 4]; 3]),
    /// ASC CDL：斜率、偏移、幂、饱和度。
    Grade {
        slope: Rgb,
        offset: Rgb,
        power: Rgb,
        saturation: f32,
    },
    Range {
        scale: f32,
        offset: f32,
        low: Option<f32>,
        high: Option<f32>,
    },
    Power(Rgb),
}

pub struct Look {
    pub title: String,
    pub rows: Vec<(String, String)>,
    steps: Vec<Step>,
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// `v` 在平分成 `n` 格的一段里落在哪一格、偏多少。
fn cell(v: f32, from: f32, to: f32, n: usize) -> (usize, f32) {
    let wide = to - from;
    if n < 2 || wide == 0.0 || !v.is_finite() {
        return (0, 0.0);
    }
    let at = ((v - from) / wide * (n - 1) as f32).clamp(0.0, (n - 1) as f32);
    let i = (at as usize).min(n - 2);
    (i, at - i as f32)
}

impl Ramp {
    fn eval(&self, v: Rgb) -> Rgb {
        std::array::from_fn(|c| {
            let (i, t) = cell(v[c], self.from[c], self.to[c], self.rows.len());
            let a = self.rows[i][c];
            mix(a, self.rows.get(i + 1).map_or(a, |r| r[c]), t)
        })
    }
}

impl Cube {
    fn eval(&self, v: Rgb) -> Rgb {
        let [r, g, b] = std::array::from_fn(|c| cell(v[c], self.from[c], self.to[c], self.size[c]));
        let at = |i: usize, j: usize, k: usize| {
            let n = |a: usize, c: usize| a.min(self.size[c] - 1);
            self.rows[(n(k, 2) * self.size[1] + n(j, 1)) * self.size[0] + n(i, 0)]
        };
        std::array::from_fn(|c| {
            let line = |j, k| mix(at(r.0, j, k)[c], at(r.0 + 1, j, k)[c], r.1);
            let face = |k| mix(line(g.0, k), line(g.0 + 1, k), g.1);
            mix(face(b.0), face(b.0 + 1), b.1)
        })
    }
}

/// 亮度的几份（BT.709）：CDL 的饱和度按它算。
const LUMA: Rgb = [0.2126, 0.7152, 0.0722];

impl Step {
    fn eval(&self, v: Rgb) -> Rgb {
        match self {
            Step::Ramp(r) => r.eval(v),
            Step::Cube(c) => c.eval(v),
            Step::Bend(all) => std::array::from_fn(|c| {
                let all = &all[c];
                let i = all.partition_point(|p| p[0] <= v[c]);
                match (i.checked_sub(1).map(|i| all[i]), all.get(i)) {
                    (Some(a), Some(b)) => mix(a[1], b[1], (v[c] - a[0]) / (b[0] - a[0])),
                    (Some(a), None) => a[1],
                    (None, Some(b)) => b[1],
                    (None, None) => v[c],
                }
            }),
            Step::Matrix(m) => m.map(|r| r[0] * v[0] + r[1] * v[1] + r[2] * v[2] + r[3]),
            Step::Grade {
                slope,
                offset,
                power,
                saturation,
            } => {
                let v: Rgb = std::array::from_fn(|c| {
                    (v[c] * slope[c] + offset[c]).clamp(0.0, 1.0).powf(power[c])
                });
                let l = v[0] * LUMA[0] + v[1] * LUMA[1] + v[2] * LUMA[2];
                v.map(|c| l + (c - l) * saturation)
            }
            Step::Range {
                scale,
                offset,
                low,
                high,
            } => v.map(|c| {
                let c = c * scale + offset;
                let c = low.map_or(c, |l| c.max(l));
                high.map_or(c, |h| c.min(h))
            }),
            Step::Power(p) => std::array::from_fn(|c| v[c].max(0.0).powf(p[c])),
        }
    }
}

impl Look {
    fn new(title: String) -> Look {
        Look {
            title,
            rows: Vec::new(),
            steps: Vec::new(),
        }
    }

    pub fn eval(&self, v: Rgb) -> Rgb {
        self.steps.iter().fold(v, |v, s| s.eval(v))
    }

    fn row(&mut self, k: &str, v: String) {
        if !v.is_empty() {
            self.rows.push((k.to_owned(), v));
        }
    }

    /// 几步里的表各有多大。
    fn sizes(mut self) -> Option<Look> {
        if self.steps.is_empty() {
            return None;
        }
        for s in &self.steps {
            let (k, v, from, to) = match s {
                Step::Ramp(r) => (
                    t!("一维查找表"),
                    tf!("{n} 级", n = r.rows.len()),
                    r.from,
                    r.to,
                ),
                Step::Cube(c) => (
                    t!("三维查找表"),
                    c.size.map(|n| n.to_string()).join(" × "),
                    c.from,
                    c.to,
                ),
                _ => continue,
            };
            self.rows.push((k.to_owned(), v));
            if from != [0.0; 3] || to != [1.0; 3] {
                let one = |v: Rgb| {
                    let n = v.map(|v| crate::facts::trim(f64::from(v), 4));
                    if v[0] == v[1] && v[1] == v[2] {
                        n[0].clone()
                    } else {
                        format!("({})", n.join(", "))
                    }
                };
                let v = format!("{} – {}", one(from), one(to));
                self.rows.push((t!("输入范围").to_owned(), v));
            }
        }
        Some(self)
    }
}

/// 一行里的几个数；有一个不是数就都不要。
fn numbers(line: &str) -> Option<Vec<f32>> {
    let all: Option<Vec<f32>> = line
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|w| !w.is_empty())
        .map(|w| w.parse().ok().filter(|v: &f32| v.is_finite()))
        .collect();
    all.filter(|v| !v.is_empty())
}

fn triple(v: &[f32]) -> Option<Rgb> {
    match *v {
        [r, g, b, ..] => Some([r, g, b]),
        [v] => Some([v; 3]),
        _ => None,
    }
}

/// `.cube`，和写法一样、数值是 12 位整数的 `.vlt`。
fn cube(text: &str) -> Option<Look> {
    let panasonic = text
        .lines()
        .take(5)
        .any(|l| l.starts_with('#') && l.to_ascii_lowercase().contains("vlt"));
    let mut look = Look::new(String::new());
    let (mut one, mut three) = (0usize, 0usize);
    let mut range = [[0.0f32; 3], [1.0; 3]];
    let mut first = range;
    let mut data: Vec<Rgb> = Vec::new();
    let mut notes = Vec::new();
    for line in text.lines().map(str::trim) {
        if let Some(n) = line.strip_prefix('#') {
            let n = n.trim_matches([' ', '#', '-', '=', '*']);
            if data.is_empty() && !n.is_empty() && notes.len() < 12 {
                notes.push(n.to_owned());
            }
            continue;
        }
        if line.starts_with(|c: char| c.is_ascii_alphabetic()) {
            let (key, rest) = line
                .split_once(char::is_whitespace)
                .map_or((line, ""), |(k, r)| (k, r.trim()));
            let n = || numbers(rest);
            match key.to_ascii_uppercase().as_str() {
                "TITLE" => look.title = rest.trim_matches('"').trim().to_owned(),
                "LUT_1D_SIZE" => one = rest.parse().ok()?,
                "LUT_3D_SIZE" => three = rest.parse().ok()?,
                "DOMAIN_MIN" => range[0] = triple(&n()?)?,
                "DOMAIN_MAX" => range[1] = triple(&n()?)?,
                k @ ("LUT_1D_INPUT_RANGE" | "LUT_3D_INPUT_RANGE") => {
                    let [a, b] = n()?[..] else { return None };
                    let own = [[a; 3], [b; 3]];
                    if k == "LUT_1D_INPUT_RANGE" {
                        first = own;
                    } else {
                        range = own;
                    }
                }
                _ => {}
            }
        } else if !line.is_empty() {
            data.push(triple(&numbers(line)?).filter(|_| data.len() < GRID * GRID * GRID)?);
        }
    }
    if one > LONG || three > GRID || one == 0 && three == 0 {
        return None;
    }
    if panasonic {
        data.iter_mut().flatten().for_each(|v| *v /= 4095.0);
    }
    if one > 0 {
        if data.len() < one {
            return None;
        }
        let rest = data.split_off(one);
        let [from, to] = if three > 0 { first } else { range };
        look.steps.push(Step::Ramp(Ramp {
            from,
            to,
            rows: data,
        }));
        data = rest;
    }
    if three > 0 {
        data.truncate(three * three * three);
        look.steps.push(solid(range, [three; 3], data)?);
    }
    look.row(t!("备注"), notes.join("\n"));
    look.sizes()
}

/// 数目对不上的不要。
fn solid([from, to]: [Rgb; 2], size: [usize; 3], rows: Vec<Rgb>) -> Option<Step> {
    let n = size.iter().product::<usize>();
    let fine = size.iter().all(|s| (2..=GRID).contains(s)) && rows.len() == n;
    fine.then_some(Step::Cube(Cube {
        from,
        to,
        size,
        rows,
    }))
}

/// 蓝的走得最快的，换成红的走得最快。
fn turned(rows: &[Rgb], n: usize) -> Vec<Rgb> {
    let mut out = Vec::with_capacity(rows.len());
    for b in 0..n {
        for g in 0..n {
            for r in 0..n {
                out.push(rows[(r * n + g) * n + b]);
            }
        }
    }
    out
}

/// 边长；不是立方数的不算。
fn side(rows: usize) -> Option<usize> {
    let n = (rows as f64).cbrt().round() as usize;
    (n * n * n == rows && (2..=GRID).contains(&n)).then_some(n)
}

/// `.3dl`：第一行是输入的刻度，后面是整数，蓝的走得最快。
fn lustre(text: &str) -> Option<Look> {
    let mut look = Look::new(String::new());
    let mut mesh = Vec::new();
    let mut data: Vec<Rgb> = Vec::new();
    let (mut bits, mut ticks) = (None, None);
    for line in text.lines().map(str::trim) {
        if let Some(rest) = line.strip_prefix("Mesh").or(line.strip_prefix("MESH")) {
            // `Mesh 4 12`：格子和输出各是几位的。
            if let Some([cells, own]) = numbers(rest).as_deref() {
                bits = Some(*own);
                ticks = Some(cells.clamp(0.0, 8.0).exp2() as usize + 1);
            }
            continue;
        }
        let Some(n) = numbers(line) else { continue };
        let first = mesh.is_empty() && data.is_empty();
        if first && (n.len() > 3 || ticks == Some(n.len())) {
            mesh = n;
        } else if n.len() == 3 {
            data.push(triple(&n)?);
            if data.len() > GRID * GRID * GRID {
                return None;
            }
        }
    }
    let n = side(data.len())?;
    let most = data.iter().flatten().fold(0.0f32, |a, b| a.max(*b));
    let full = bits
        .filter(|b| (8.0..=16.0).contains(b))
        .map(|b| b.exp2() - 1.0)
        .filter(|f| *f >= most)
        .or_else(|| {
            [1.0, 255.0, 1023.0, 4095.0, 65535.0]
                .into_iter()
                .find(|f| *f >= most * 0.98)
        })?;
    data.iter_mut().flatten().for_each(|v| *v /= full);
    if mesh.len() == n {
        // 刻度平分的占绝大多数；不平分的按刻度找格子。
        let last = mesh[n - 1];
        let even = |i: usize| i as f32 / (n - 1) as f32;
        let flat = mesh
            .iter()
            .enumerate()
            .all(|(i, v)| (v / last - even(i)).abs() < 0.01);
        if last > 0.0 && !flat && mesh.is_sorted_by(|a, b| a < b) {
            let bend: Vec<[f32; 2]> = mesh
                .iter()
                .enumerate()
                .map(|(i, v)| [v / last, even(i)])
                .collect();
            look.steps
                .push(Step::Bend([bend.clone(), bend.clone(), bend]));
        }
    }
    look.steps
        .push(solid([[0.0; 3], [1.0; 3]], [n; 3], turned(&data, n))?);
    look.sizes()
}

/// `.csp`：先是三个通道各自的一条曲线，再是表。
fn cinespace(text: &str) -> Option<Look> {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    if !lines.next()?.starts_with("CSPLUTV100") {
        return None;
    }
    let three = lines.next()?.eq_ignore_ascii_case("3D");
    let mut look = Look::new(String::new());
    let mut line = lines.next()?;
    if line.starts_with("BEGIN META") {
        let mut notes = Vec::new();
        for l in lines.by_ref().take(1000) {
            if l.starts_with("END META") {
                break;
            }
            notes.push(l.to_owned());
        }
        notes.truncate(12);
        look.row(t!("备注"), notes.join("\n"));
        line = lines.next()?;
    }
    let mut bends: [Vec<[f32; 2]>; 3] = Default::default();
    let mut last = [1.0f32; 3];
    for c in 0..3 {
        let n: usize = line.parse().ok()?;
        let from = numbers(lines.next()?)?;
        let to = numbers(lines.next()?)?;
        if from.len() != n || to.len() != n || !from.is_sorted_by(|a, b| a < b) {
            return None;
        }
        last[c] = *to.last()?;
        bends[c] = from.iter().zip(&to).map(|(a, b)| [*a, *b]).collect();
        line = lines.next()?;
    }
    let plain = |b: &Vec<[f32; 2]>| b.iter().all(|p| (p[0] - p[1]).abs() < 1e-6);
    if !bends.iter().all(plain) || last != [1.0; 3] {
        look.steps.push(Step::Bend(bends));
    }
    let size: Vec<usize> = line
        .split_whitespace()
        .map(|w| w.parse().ok())
        .collect::<Option<_>>()?;
    let mut rows = Vec::new();
    for l in lines {
        rows.push(triple(&numbers(l)?).filter(|_| rows.len() < GRID * GRID * GRID)?);
    }
    let unit = [[0.0; 3], [1.0; 3]];
    if three {
        let size = size.try_into().ok()?;
        look.steps.push(solid(unit, size, rows)?);
    } else {
        if size != [rows.len()] || rows.len() < 2 {
            return None;
        }
        look.steps.push(Step::Ramp(Ramp {
            from: unit[0],
            to: unit[1],
            rows,
        }));
    }
    look.sizes()
}

fn imageworks_ramp(text: &str) -> Option<Look> {
    let mut look = Look::new(String::new());
    let (mut from, mut to, mut parts) = (0.0, 1.0, 1);
    let mut rows = Vec::new();
    let mut inside = false;
    for line in text.lines().map(str::trim) {
        let mut words = line.split_whitespace();
        let key = words.next().unwrap_or("");
        let mut n = || words.next()?.parse::<f32>().ok();
        match key {
            "From" => (from, to) = (n()?, n()?),
            "Components" => parts = n()? as usize,
            "Version" | "Length" | "" => {}
            "{" => inside = true,
            "}" => break,
            _ if inside => {
                let v = numbers(line).filter(|v| v.len() >= parts.min(3))?;
                rows.push(
                    triple(&v)
                        .or(Some([v[0]; 3]))
                        .filter(|_| rows.len() < LONG)?,
                );
            }
            _ => return None,
        }
    }
    if rows.len() < 2 {
        return None;
    }
    look.steps.push(Step::Ramp(Ramp {
        from: [from; 3],
        to: [to; 3],
        rows,
    }));
    look.sizes()
}

fn imageworks_cube(text: &str) -> Option<Look> {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    if !lines.next()?.starts_with("SPILUT") {
        return None;
    }
    lines.next()?;
    let size: Vec<usize> = lines
        .next()?
        .split_whitespace()
        .map(|w| w.parse().ok())
        .collect::<Option<_>>()?;
    let size: [usize; 3] = size.try_into().ok()?;
    if !size.iter().all(|s| (2..=GRID).contains(s)) {
        return None;
    }
    let mut rows = vec![[0.0f32; 3]; size.iter().product()];
    let mut seen = 0;
    for l in lines {
        let v = numbers(l)?;
        let [r, g, b, x, y, z] = v[..] else {
            return None;
        };
        let (r, g, b) = (r as usize, g as usize, b as usize);
        if r >= size[0] || g >= size[1] || b >= size[2] {
            return None;
        }
        rows[(b * size[1] + g) * size[0] + r] = [x, y, z];
        seen += 1;
    }
    if seen != rows.len() {
        return None;
    }
    let mut look = Look::new(String::new());
    look.steps.push(solid([[0.0; 3], [1.0; 3]], size, rows)?);
    look.sizes()
}

/// `.look`：XML，数据是十六进制写的小端浮点数。
fn iridas(root: &El) -> Option<Look> {
    let lut = root.find("LUT")?;
    let bare = |name: &str| -> Option<String> {
        let t = lut.kid(name)?.words();
        let keep = |c: &char| !c.is_whitespace() && *c != '"';
        Some(t.chars().filter(keep).collect())
    };
    let n: usize = bare("size")?.parse().ok()?;
    let hex = bare("data")?;
    let digit = |c: u8| char::from(c).to_digit(16);
    let mut bytes = Vec::with_capacity(hex.len() / 2);
    for p in hex.as_bytes().chunks_exact(2) {
        bytes.push((digit(p[0])? * 16 + digit(p[1])?) as u8);
    }
    let rows: Vec<Rgb> = bytes
        .chunks_exact(12)
        .map(|r| {
            std::array::from_fn(|i| {
                let v = f32::from_le_bytes([r[i * 4], r[i * 4 + 1], r[i * 4 + 2], r[i * 4 + 3]]);
                if v.is_finite() { v } else { 0.0 }
            })
        })
        .collect();
    let mut look = Look::new(String::new());
    look.steps.push(solid([[0.0; 3], [1.0; 3]], [n; 3], rows)?);
    look.sizes()
}

/// ASC CDL 的一份校正。
fn grade(at: &El) -> Option<Step> {
    let sop = at.find("SOPNode");
    let get = |name: &str, plain: f32| {
        let own = sop.and_then(|s| s.kid(name));
        own.and_then(|e| triple(&numbers(&e.words())?))
            .unwrap_or([plain; 3])
    };
    let sat = at.find("SatNode").or_else(|| at.find("SATNode"));
    if sop.is_none() && sat.is_none() {
        return None;
    }
    let sat = sat.and_then(|s| s.find("Saturation"));
    let sat = sat.and_then(|s| s.words().trim().parse().ok());
    Some(Step::Grade {
        slope: get("Slope", 1.0),
        offset: get("Offset", 0.0),
        power: get("Power", 1.0).map(|p| p.clamp(0.01, 100.0)),
        saturation: sat.filter(|s: &f32| s.is_finite()).unwrap_or(1.0),
    })
}

fn grades(root: &El, told: &mut Vec<String>) -> Option<Vec<Look>> {
    let mut found = Vec::new();
    if root.is("ColorCorrection") {
        found.push(root);
    }
    root.find_all("ColorCorrection", &mut found);
    let count = found.len();
    let mut all = Vec::new();
    for at in found.into_iter().take(MOST) {
        let step = grade(at)?;
        let id = at.at("id").unwrap_or_default();
        let mut look = Look::new(id.to_owned());
        if let Step::Grade {
            slope,
            offset,
            power,
            saturation,
        } = &step
        {
            let three = |v: &Rgb| v.map(|v| crate::facts::trim(f64::from(v), 4)).join("  ");
            look.row(t!("斜率（Slope）"), three(slope));
            look.row(t!("偏移（Offset）"), three(offset));
            look.row(t!("幂（Power）"), three(power));
            let s = crate::facts::trim(f64::from(*saturation), 4);
            look.row(t!("饱和度"), s);
        }
        let note = at.kid("Description").map(|d| d.words());
        look.row(t!("备注"), note.unwrap_or_default().trim().to_owned());
        look.steps.push(step);
        all.push(look);
    }
    if count > MOST {
        told.push(tf!(
            "仅显示前 {n} 项校正，共 {all} 项",
            n = MOST,
            all = count
        ));
    }
    (!all.is_empty()).then_some(all)
}

/// 整数位深对应的满值；浮点的是 1。
fn full(depth: &str) -> f32 {
    match depth {
        "8i" => 255.0,
        "10i" => 1023.0,
        "12i" => 4095.0,
        "16i" => 65535.0,
        _ => 1.0,
    }
}

/// ACES 的通用查找表：一串步骤，前一步的结果给后一步。
fn aces(root: &El, told: &mut Vec<String>) -> Option<Look> {
    if !root.is("ProcessList") {
        return None;
    }
    let named = root.at("name").filter(|n| !n.is_empty());
    let mut look = Look::new(named.unwrap_or_default().to_owned());
    let notes: Vec<String> = root.all("Description").map(|d| d.words()).collect();
    look.row(t!("备注"), notes.join("\n"));
    let mut skipped = false;
    for e in &root.kids {
        let (a, b) = (
            full(e.at("inBitDepth").unwrap_or("")),
            full(e.at("outBitDepth").unwrap_or("")),
        );
        let array = e.kid("Array");
        let dim: Vec<usize> = array
            .and_then(|a| a.at("dim"))
            .unwrap_or("")
            .split_whitespace()
            .filter_map(|w| w.parse().ok())
            .collect();
        let nums = || -> Option<Vec<f32>> { numbers(&array?.words()) };
        let unit = [[0.0; 3], [1.0; 3]];
        let step = match &*e.name {
            "LUT1D" if e.at("halfDomain").is_none() => {
                let v = nums()?;
                let (n, c) = (*dim.first()?, *dim.get(1)?);
                if v.len() != n.checked_mul(c)? || !matches!(c, 1 | 3) || !(2..=LONG).contains(&n) {
                    return None;
                }
                let rows = v.chunks_exact(c).filter_map(triple);
                Step::Ramp(Ramp {
                    from: unit[0],
                    to: unit[1],
                    rows: rows.map(|r| r.map(|v| v / b)).collect(),
                })
            }
            "LUT3D" => {
                let v = nums()?;
                let rows: Vec<Rgb> = v.chunks_exact(3).filter_map(triple).collect();
                let n = side(rows.len())?;
                let mut rows = turned(&rows, n);
                rows.iter_mut().flatten().for_each(|v| *v /= b);
                solid(unit, [n; 3], rows)?
            }
            "Matrix" => {
                let v = nums()?;
                let wide = *dim.get(1)?;
                if v.len() < 3 * wide || !matches!(wide, 3 | 4) {
                    return None;
                }
                Step::Matrix(std::array::from_fn(|r| {
                    let r = &v[r * wide..];
                    let k = a / b;
                    let last = if wide == 4 { r[3] / b } else { 0.0 };
                    [r[0] * k, r[1] * k, r[2] * k, last]
                }))
            }
            "Range" => {
                let get = |name: &str, by: f32| {
                    let own = e.kid(name)?.words();
                    Some(own.trim().parse::<f32>().ok()? / by)
                };
                let (il, ih) = (get("minInValue", a), get("maxInValue", a));
                let (ol, oh) = (get("minOutValue", b), get("maxOutValue", b));
                let scale = match (il, ih, ol, oh) {
                    (Some(il), Some(ih), Some(ol), Some(oh)) if ih != il => (oh - ol) / (ih - il),
                    _ => 1.0,
                };
                let offset = match (il, ol, ih, oh) {
                    (Some(i), Some(o), ..) | (_, _, Some(i), Some(o)) => o - i * scale,
                    _ => 0.0,
                };
                let clamp = e.at("style") != Some("noClamp");
                Step::Range {
                    scale,
                    offset,
                    low: ol.filter(|_| clamp),
                    high: oh.filter(|_| clamp),
                }
            }
            "Exponent" | "Gamma" => {
                let style = e.at("style").unwrap_or("basicFwd");
                let mut power = [1.0f32; 3];
                let params = e.kids.iter().filter(|k| k.name.ends_with("Params"));
                for p in params {
                    let v = p.at("exponent").or_else(|| p.at("gamma"));
                    let v: f32 = v?.parse().ok()?;
                    match p.at("channel") {
                        Some("R") => power[0] = v,
                        Some("G") => power[1] = v,
                        Some("B") => power[2] = v,
                        _ => power = [v; 3],
                    }
                }
                match style {
                    "basicFwd" => Step::Power(power),
                    "basicRev" => Step::Power(power.map(|p| 1.0 / p.max(0.01))),
                    _ => {
                        skipped = true;
                        continue;
                    }
                }
            }
            "ASC_CDL" => grade(e)?,
            "Description" | "InputDescriptor" | "OutputDescriptor" | "Info" => continue,
            _ => {
                skipped = true;
                continue;
            }
        };
        look.steps.push(step);
    }
    if skipped {
        told.push(t!("部分处理步骤未应用，效果与实际不同").to_owned());
    }
    look.sizes()
}

pub fn read(source: &Arc<Source>, ext: &str, told: &mut Vec<String>) -> Option<Vec<Look>> {
    let text = crate::plain::source_file(source, false).ok()?;
    let text = text.head_text(usize::MAX);
    let one = |l: Option<Look>| l.map(|l| vec![l]);
    match ext {
        "cube" | "vlt" => one(cube(&text)),
        "3dl" => one(lustre(&text)),
        "csp" => one(cinespace(&text)),
        "spi1d" => one(imageworks_ramp(&text)),
        "spi3d" => one(imageworks_cube(&text)),
        "look" => one(iridas(&parse(&text)?)),
        "clf" | "ctf" => one(aces(&parse(&text)?, told)),
        _ => grades(&parse(&text)?, told),
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    fn close(a: Rgb, b: Rgb) {
        assert!(
            a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-4),
            "{a:?} {b:?}"
        );
    }

    /// 红蓝对调、绿的减半的表；红的走得最快。
    fn swapped(n: usize, k: f32) -> String {
        let mut o = String::new();
        let v = |i: usize| i as f32 / (n - 1) as f32 * k;
        for b in 0..n {
            for g in 0..n {
                for r in 0..n {
                    o.push_str(&format!("{} {} {}\n", v(b), v(g) / 2.0, v(r)));
                }
            }
        }
        o
    }

    pub fn sample() -> String {
        format!(
            "# Made by hand\nTITLE \"Swap\"\nLUT_3D_SIZE 3\nDOMAIN_MIN 0 0 0\nDOMAIN_MAX 1 1 1\n\n{}",
            swapped(3, 1.0)
        )
    }

    #[test]
    fn cube_files() {
        let l = cube(&sample()).unwrap();
        assert_eq!(l.title, "Swap");
        close(l.eval([0.2, 0.6, 0.9]), [0.9, 0.3, 0.2]);
        // 一维的，加上范围。
        let l = cube("LUT_1D_SIZE 3\nDOMAIN_MIN 0 0 0\nDOMAIN_MAX 2 2 2\n0 0 0\n.5 1 0\n1 1 4\n");
        let l = l.unwrap();
        close(l.eval([0.5, 1.0, 1.5]), [0.25, 1.0, 2.0]);
        // 先一维再三维。
        let both = format!(
            "LUT_1D_SIZE 2\nLUT_1D_INPUT_RANGE 0 2\nLUT_3D_SIZE 2\nLUT_3D_INPUT_RANGE 0 1\n0 0 0\n1 1 1\n{}",
            swapped(2, 1.0)
        );
        close(cube(&both).unwrap().eval([2.0, 1.0, 0.0]), [0.0, 0.25, 1.0]);
        // 分子的、少了行的、不是数的，都不算。
        for bad in [
            "title\ncomment\n 3 0 0 0\n",
            "LUT_3D_SIZE 3\n0 0 0\n",
            "LUT_1D_SIZE 2\n0 0 0\na b c\n",
            "LUT_3D_SIZE 99999\n",
            "",
        ] {
            assert!(cube(bad).is_none(), "{bad}");
        }
        let v = cube(&format!(
            "# panasonic vlt file version 1.0\nLUT_3D_SIZE 2\n{}",
            swapped(2, 4095.0)
        ));
        close(v.unwrap().eval([1.0, 1.0, 0.0]), [0.0, 0.5, 1.0]);
    }

    #[test]
    fn other_tables() {
        // 蓝的走得最快：把红蓝对调的表这样写，读出来就是绿的减半。
        let s = format!(
            "3DMESH\nMesh 1 12\n0 200 1023\n{}gamma 1.0\n",
            swapped(3, 4095.0)
        );
        assert!(lustre(&s).is_some());
        let s = format!("0 300 700 1023\n{}", swapped(4, 1023.0));
        let l = lustre(&s).unwrap();
        close(l.eval([1.0, 1.0, 0.0]), [1.0, 0.5, 0.0]);
        // 刻度不平分：300/1023 是第二格。
        assert!((l.eval([300.0 / 1023.0; 3])[0] - 1.0 / 3.0).abs() < 1e-3);
        let s = format!(
            "CSPLUTV100\n3D\n\nBEGIN METADATA\nnote\nEND METADATA\n\n2\n0 1\n0 1\n2\n0 1\n0 1\n2\n0 2\n0 1\n\n2 2 2\n{}",
            swapped(2, 1.0)
        );
        close(
            cinespace(&s).unwrap().eval([0.5, 1.0, 1.0]),
            [0.5, 0.5, 0.5],
        );
        let s = "Version 1\nFrom -1 1\nLength 3\nComponents 1\n{\n 0\n .25\n 1\n}\n";
        close(
            imageworks_ramp(s).unwrap().eval([-1.0, 0.0, 0.5]),
            [0.0, 0.25, 0.625],
        );
        let mut s = String::from("SPILUT 1.0\n3 3\n2 2 2\n");
        for i in 0..8 {
            let (r, g, b) = (i & 1, i >> 1 & 1, i >> 2);
            s.push_str(&format!("{r} {g} {b} {b} {g} {r}\n"));
        }
        close(
            imageworks_cube(&s).unwrap().eval([1.0, 0.5, 0.0]),
            [0.0, 0.5, 1.0],
        );
        let hex: String = (0..8)
            .flat_map(|i| [i >> 2, i >> 1 & 1, i & 1])
            .flat_map(|v| (v as f32).to_le_bytes())
            .map(|b| format!("{b:02X}"))
            .collect();
        let s = format!("<look><LUT><size>\"2\"</size><data>\"{hex}\"</data></LUT></look>");
        close(
            iridas(&parse(&s).unwrap()).unwrap().eval([1.0, 0.5, 0.0]),
            [0.0, 0.5, 1.0],
        );
    }

    #[test]
    fn grades_and_steps() {
        let s = "<ColorCorrectionCollection><ColorCorrection id=\"a\"><SOPNode><Slope>2 1 1</Slope>\
            <Offset>0 0.5 0</Offset><Power>1 1 2</Power></SOPNode><SatNode><Saturation>1</Saturation>\
            </SatNode></ColorCorrection><ColorCorrection id=\"b\"><SatNode><Saturation>0</Saturation>\
            </SatNode></ColorCorrection></ColorCorrectionCollection>";
        let all = grades(&parse(s).unwrap(), &mut Vec::new()).unwrap();
        assert_eq!((all.len(), all[0].title.as_str()), (2, "a"));
        close(all[0].eval([0.25, 0.25, 0.5]), [0.5, 0.75, 0.25]);
        close(all[1].eval([1.0, 0.0, 0.0]), [0.2126; 3]);
        let s = "<ProcessList id=\"1\" name=\"N\"><Matrix inBitDepth=\"10i\" outBitDepth=\"16f\"><Array dim=\"3 3\">\
            0 0 0.00097751 0 0.00097751 0 0.00097751 0 0</Array></Matrix>\
            <LUT1D inBitDepth=\"16f\" outBitDepth=\"10i\"><Array dim=\"2 1\">0 511.5</Array></LUT1D>\
            <Range inBitDepth=\"10i\" outBitDepth=\"10i\"><minInValue>0</minInValue><maxInValue>1023</maxInValue>\
            <minOutValue>0</minOutValue><maxOutValue>511.5</maxOutValue></Range><Log/></ProcessList>";
        let mut told = Vec::new();
        let l = aces(&parse(s).unwrap(), &mut told).unwrap();
        close(l.eval([1.0, 0.5, 0.0]), [0.0, 0.125, 0.25]);
        assert_eq!(told.len(), 1);
    }
}
