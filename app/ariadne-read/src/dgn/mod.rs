//! MicroStation 的图纸（`.dgn`，V8 以前的）：一个接一个的图元，每个开头写着是哪一种、在哪
//! 一层、有多长。读出来写成 DXF，交给同一个图纸查看器，图层照样能开关。
//!
//! V8 起换成了另一种没有公开的存法，不在这里。

mod bend;
mod write;

use std::collections::BTreeSet;
use std::sync::Arc;

use specular_core::Source;
use specular_decode::{DecodeError, Format, Result, Session};

use crate::office::records::coded::Charset;
use bend::{Bend, akima};
use write::{Look, Out};

type P3 = [f64; 3];

pub fn sniff(b: &[u8]) -> bool {
    matches!(b, [0x08 | 0xC8, 0x09, 0xFE, 0x02, ..])
}

pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let b = source.bytes();
    sniff(b).then(|| {
        let t = std::time::Instant::now();
        let charset = Charset::find(source, "", 0, || words(b));
        let (dxf, lost) = convert(b, charset);
        let none = specular_cad::Outside {
            read: &|_| None,
            nested: false,
        };
        let mut scene =
            specular_cad::parse_with(dxf.as_bytes(), &specular_cad::Limits::default(), &none)
                .map_err(|e| DecodeError::Malformed(format!("DGN: {e}")))?;
        scene
            .warnings
            .extend(lost.into_iter().map(|n| n.to_owned() + crate::NOT_DRAWN));
        scene.format = "DGN".into();
        scene.version = "V7".into();
        scene.release = None;
        specular_decode::drawing_session(
            Arc::clone(source),
            scene,
            Format::Dwg,
            t.elapsed().as_secs_f64() * 1e3,
        )
    })
}

/// 四字节的整数：高的一半在前，每一半里低的字节在前。
fn int(b: &[u8], at: usize) -> Option<i32> {
    let p = b.get(at..at + 4)?;
    Some(i32::from_le_bytes([p[2], p[3], p[0], p[1]]))
}

fn half(b: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_le_bytes([*b.get(at)?, *b.get(at + 1)?]).into())
}

/// VAX 的双精度：指数在前，尾数有 55 位，每两个字节掉了个头。
fn real(b: &[u8], at: usize) -> Option<f64> {
    let p = b.get(at..at + 8)?;
    let w = |i: usize| u64::from(u16::from_le_bytes([p[i], p[i + 1]]));
    let power = (w(0) >> 7 & 0xFF) as i32;
    if power == 0 {
        return Some(0.0);
    }
    let rest = (w(0) & 0x7F) << 48 | w(2) << 32 | w(4) << 16 | w(6);
    let v = (0.5 + rest as f64 / 2f64.powi(56)) * 2f64.powi(power - 128);
    Some(if w(0) & 0x8000 != 0 { -v } else { v })
}

/// 一个图元。
#[derive(Clone, Copy)]
struct Part<'a> {
    b: &'a [u8],
    at: usize,
    kind: u8,
    level: u8,
    /// 属于前面的单元、复合线或者曲面。
    inner: bool,
    deleted: bool,
}

fn parts(b: &[u8]) -> impl Iterator<Item = Part<'_>> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let head = b.get(at..at + 4)?;
        if head[..2] == [0xFF, 0xFF] {
            return None;
        }
        let long = 4 + 2 * usize::from(u16::from_le_bytes([head[2], head[3]]));
        let own = Part {
            b: &b[at..(at + long).min(b.len())],
            at,
            kind: head[1] & 0x7F,
            level: head[0] & 0x3F,
            inner: head[0] & 0x80 != 0,
            deleted: head[1] & 0x80 != 0,
        };
        at += long;
        Some(own)
    })
}

impl<'a> Part<'a> {
    /// 后面跟着的属性。
    fn extras(&self) -> &'a [u8] {
        let has = half(self.b, 32).is_some_and(|p| p & 0x800 != 0);
        let at = 32 + 2 * half(self.b, 30).unwrap_or(0);
        self.b.get(at..).filter(|_| has).unwrap_or_default()
    }

    /// 填什么颜色。
    fn fill(&self) -> Option<u8> {
        let mut b = self.extras();
        while b.len() >= 4 {
            let long = match b {
                [0, 0 | 0x80, ..] => 8,
                [n, f, ..] if f & 0x10 != 0 => 2 * usize::from(*n) + 2,
                _ => return None,
            };
            if half(b, 2) == Some(0x41) && !matches!(b, [0, 0 | 0x80, ..]) {
                return b.get(8).copied();
            }
            b = b.get(long..)?;
        }
        None
    }

    fn look(&self) -> Look {
        let get = |i: usize| self.b.get(i).copied().unwrap_or(0);
        Look {
            level: self.level,
            style: get(34) & 7,
            weight: get(34) >> 3,
            color: get(35),
        }
    }

    /// 文字的字节；一个字占两个字节的，换回一串字节。
    fn text(&self, solid: bool) -> Option<Vec<u8>> {
        let (n, from) = if solid { (74, 76) } else { (58, 60) };
        let n = usize::from(*self.b.get(n)?);
        let own = self.b.get(from..(from + n).min(self.b.len()))?;
        let Some(units) = own.strip_prefix(&[0xFF, 0xFD]) else {
            return Some(own.to_vec());
        };
        let mut out = Vec::new();
        for u in units.chunks_exact(2) {
            if u[1] != 0 {
                out.push(u[1]);
            }
            out.push(u[0]);
        }
        Some(out)
    }
}

/// 图纸里的文字，用来猜编码。
fn words(b: &[u8]) -> Vec<u8> {
    let solid = b[0] == 0xC8;
    let mut out = Vec::new();
    for p in parts(b).filter(|p| p.kind == 17 && !p.deleted) {
        out.extend(p.text(solid).unwrap_or_default());
        out.push(b'\n');
        if out.len() > 1 << 16 {
            break;
        }
    }
    out
}

/// 默认的 256 种颜色。
fn palette() -> [[u8; 3]; 256] {
    const FIRST: [u32; 16] = [
        0xFFFFFF, 0x0000FF, 0x00FF00, 0xFF0000, 0xFFFF00, 0xFF00FF, 0xFF7F00, 0x00FFFF, 0x404040,
        0xC0C0C0, 0xFE0060, 0xA0E000, 0x00FEA0, 0x8000A0, 0xB0B0B0, 0x00F0F0,
    ];
    std::array::from_fn(|i| {
        if let Some(v) = FIRST.get(i) {
            return [(v >> 16) as u8, (v >> 8) as u8, *v as u8];
        }
        // 往后每 16 个暗一级，八种颜色轮两遍。
        let step = (i / 16 - 1) as u8;
        let v = 0xF0 - 15 * step;
        match (i, i % 8) {
            (254, _) => [0xC0; 3],
            (255, _) => [0x1C, 0, 0x64],
            (_, 0) => [v; 3],
            (_, 1) => [0, 0, v],
            (_, 2) => [0, v, 0],
            (_, 3) => [v, 0, 0],
            (_, 4) => [v, v, 0],
            (_, 5) => [v, 0, v],
            (_, 6) => [v, 0x7A - 5 * step, 0],
            _ if i % 16 == 7 => [0, v, v],
            _ => [0, v - 15, v - 15],
        }
    })
}

/// 图纸里的位置怎么换成主单位。
struct Rule {
    solid: bool,
    scale: f64,
    origin: P3,
}

impl Rule {
    fn place(&self, v: P3) -> P3 {
        std::array::from_fn(|i| v[i] * self.scale - self.origin[i])
    }

    /// 从 `at` 起的一个点，存成整数。
    fn point(&self, b: &[u8], at: usize) -> Option<P3> {
        let one = |i: usize| int(b, at + 4 * i).map(f64::from);
        let z = if self.solid { one(2)? } else { 0.0 };
        Some(self.place([one(0)?, one(1)?, z]))
    }

    /// 同上，存成浮点数。
    fn exact(&self, b: &[u8], at: usize) -> Option<P3> {
        let z = if self.solid { real(b, at + 16)? } else { 0.0 };
        Some(self.place([real(b, at)?, real(b, at + 8)?, z]))
    }

    /// `n` 个点；属性里可能有小于一个单位的零头。
    fn points(&self, p: &Part<'_>, at: usize, n: usize) -> Vec<P3> {
        let size = if self.solid { 12 } else { 8 };
        let mut all: Vec<P3> = (0..n)
            .map_while(|i| self.point(p.b, at + i * size))
            .collect();
        let extra = p.extras();
        if let Some(i) = memchr::memmem::find(extra, &[0xA9, 0x51]) {
            for (k, v) in all.iter_mut().enumerate() {
                for (c, v) in v.iter_mut().take(2).enumerate() {
                    if let Some(d) = half(extra, i + 6 + 4 * k + 2 * c) {
                        *v += f64::from(d as u16 as i16) / 32767.0 * self.scale;
                    }
                }
            }
        }
        all
    }
}

/// 从四元数到三个轴。
fn turned(b: &[u8], at: usize) -> Option<[P3; 3]> {
    let q = |i: usize| int(b, at + 4 * i).map(|v| f64::from(v) / 2f64.powi(31));
    // 存的是反过来转的。
    let (w, x, y, z) = (q(0)?, -q(1)?, -q(2)?, -q(3)?);
    let n = (w * w + x * x + y * y + z * z).sqrt();
    if n < 1e-6 {
        return Some([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
    }
    let (w, x, y, z) = (w / n, x / n, y / n, z / n);
    Some([
        [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y + w * z),
            2.0 * (x * z - w * y),
        ],
        [
            2.0 * (x * y - w * z),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z + w * x),
        ],
        [
            2.0 * (x * z + w * y),
            2.0 * (y * z - w * x),
            1.0 - 2.0 * (x * x + y * y),
        ],
    ])
}

fn flat(angle: f64) -> [P3; 3] {
    let (s, c) = angle.to_radians().sin_cos();
    [[c, s, 0.0], [-s, c, 0.0], [0.0, 0.0, 1.0]]
}

fn degrees(b: &[u8], at: usize) -> Option<f64> {
    int(b, at).map(|v| f64::from(v) / 360_000.0)
}

/// 椭圆和弧。
pub struct Oval {
    pub at: P3,
    /// 两个半轴。
    pub axes: [P3; 2],
    /// 从哪儿起、转多少，弧度。
    pub from: f64,
    pub sweep: f64,
}

impl Oval {
    pub fn points(&self) -> Vec<P3> {
        let n = ((self.sweep.abs() / std::f64::consts::TAU * 72.0).ceil() as usize).max(2);
        (0..=n)
            .map(|i| {
                let (s, c) = (self.from + self.sweep * i as f64 / n as f64).sin_cos();
                std::array::from_fn(|k| self.at[k] + self.axes[0][k] * c + self.axes[1][k] * s)
            })
            .collect()
    }
}

/// 正在拼的复合形状：填色要等所有的边都到齐。
struct Ring {
    end: usize,
    slot: usize,
    color: u8,
    points: Vec<P3>,
    look: Look,
}

struct Reader {
    rule: Rule,
    out: Out,
    charset: Charset,
    lost: BTreeSet<&'static str>,
    bend: Option<Bend>,
    ring: Option<Ring>,
    /// 共享单元的定义到哪儿为止：不是画在图上的。
    skip: bool,
}

fn convert(b: &[u8], charset: Charset) -> (String, BTreeSet<&'static str>) {
    let mut rule = Rule {
        solid: b[0] == 0xC8,
        scale: 1.0,
        origin: [0.0; 3],
    };
    let mut out = Out::new(palette());
    if let Some(p) = parts(b).find(|p| p.kind == 9) {
        settings(p.b, &mut rule, &mut out);
    }
    let table = |p: &Part<'_>| p.kind == 5 && p.level == 1 && !p.deleted && p.b.len() >= 806;
    if let Some(p) = parts(b).filter(table).last() {
        for (i, c) in out.colors.iter_mut().enumerate() {
            let at = if i == 255 { 38 } else { 41 + 3 * i };
            c.copy_from_slice(&p.b[at..at + 3]);
        }
    }
    let mut r = Reader {
        rule,
        out,
        charset,
        lost: BTreeSet::new(),
        bend: None,
        ring: None,
        skip: false,
    };
    for p in parts(b) {
        if !p.deleted {
            r.part(&p);
        }
    }
    r.close(usize::MAX);
    r.unbend();
    (r.out.finish(), r.lost)
}

/// 设计文件的设置：单位、原点、各个视图里关掉的图层。
fn settings(b: &[u8], rule: &mut Rule, out: &mut Out) {
    if let Some(v) = b.get(1214) {
        rule.solid = v & 0x40 != 0;
    }
    let (sub, uor) = (int(b, 1112).unwrap_or(0), int(b, 1116).unwrap_or(0));
    if sub > 0 && uor > 0 {
        rule.scale = 1.0 / (f64::from(sub) * f64::from(uor));
        for (i, o) in rule.origin.iter_mut().enumerate() {
            let v = real(b, 1240 + 8 * i).unwrap_or(0.0) * rule.scale;
            *o = if v.is_finite() { v } else { 0.0 };
        }
    }
    let name = b.get(1120..1122).unwrap_or_default().to_ascii_uppercase();
    let name = String::from_utf8_lossy(&name);
    out.units = match name.trim_matches(|c: char| c == ' ' || c == '\0') {
        "IN" | "\"" => 1,
        "FT" | "'" => 2,
        "MI" => 3,
        "MM" => 4,
        "CM" => 5,
        "M" | "MT" | "ME" => 6,
        "KM" => 7,
        "YD" => 10,
        "DM" => 14,
        _ => 0,
    };
    let mut on = [0u8; 8];
    for v in 0..8 {
        for (o, b) in on
            .iter_mut()
            .zip(b.get(48 + v * 118..56 + v * 118).unwrap_or_default())
        {
            *o |= b;
        }
    }
    out.shown = u64::from_le_bytes(on);
}

impl Reader {
    fn part(&mut self, p: &Part<'_>) {
        if self.skip && p.inner {
            return;
        }
        self.skip = false;
        self.close(p.at);
        if !matches!(p.kind, 21 | 25 | 26 | 28) {
            self.unbend();
        }
        if self.draw(p).is_none() {
            // 写坏了的图元：缺一截，跳过去。
            self.lost.insert("DAMAGED");
        }
    }

    fn draw(&mut self, p: &Part<'_>) -> Option<()> {
        let b = p.b;
        let look = p.look();
        match p.kind {
            3 => {
                let all = self.rule.points(p, 36, 2);
                (all.len() == 2).then_some(())?;
                self.path(&look, &all, false);
            }
            4 | 6 => {
                let all = self.rule.points(p, 38, half(b, 36)?);
                if p.kind == 6
                    && let Some(c) = p.fill()
                {
                    self.out.fill(&look, c, &all);
                }
                self.path(&look, &all, p.kind == 6);
            }
            11 => {
                let all = self.rule.points(p, 38, half(b, 36)?);
                self.path(&look, &akima(&all), false);
            }
            12 | 14 => {
                if p.kind == 14
                    && let Some(color) = p.fill()
                {
                    self.ring = Some(Ring {
                        // 长度从这个字段后面数起。
                        end: p.at + 38 + 2 * half(b, 36)?,
                        slot: self.out.slot(),
                        color,
                        points: Vec::new(),
                        look,
                    });
                }
            }
            15 => {
                let (long, short) = (real(b, 36)?, real(b, 44)?);
                let (axes, at) = if self.rule.solid {
                    (turned(b, 52)?, self.rule.exact(b, 68)?)
                } else {
                    (flat(degrees(b, 52)?), self.rule.exact(b, 56)?)
                };
                let o = self.oval(at, &axes, long, short, (0.0, 360.0));
                if let Some(c) = p.fill() {
                    self.out.fill(&look, c, &o.points());
                }
                self.arc(&look, &o);
            }
            16 => {
                let from = degrees(b, 36)?;
                let raw = b.get(40..44)?;
                let back = raw[1] & 0x80 != 0;
                let size = int(&[raw[0], raw[1] & 0x7F, raw[2], raw[3]], 0)?;
                let size = f64::from(size) / 360_000.0;
                let sweep = match (size, back) {
                    (0.0, _) => 360.0,
                    (v, true) => -v,
                    (v, false) => v,
                };
                let (long, short) = (real(b, 44)?, real(b, 52)?);
                let (axes, at) = if self.rule.solid {
                    (turned(b, 60)?, self.rule.exact(b, 76)?)
                } else {
                    (flat(degrees(b, 60)?), self.rule.exact(b, 64)?)
                };
                let o = self.oval(at, &axes, long, short, (from, sweep));
                self.arc(&look, &o);
            }
            17 => self.text(p, &look)?,
            21 if self.bend.is_some() => {
                let all = self.rule.points(p, 38, half(b, 36)?);
                if let Some(bend) = &mut self.bend {
                    bend.rows.push(all.len());
                    bend.poles.extend(all);
                }
            }
            21 => {
                let all = self.rule.points(p, 38, half(b, 36)?);
                self.path(&look, &all, false);
            }
            23 => {
                let axes = turned(b, 38)?;
                let ends = [(54, 78), (86, 110)].map(|(at, r)| {
                    let own = self.rule.exact(b, at)?;
                    let r = real(b, r)?;
                    Some(self.oval(own, &axes, r, r, (0.0, 360.0)))
                });
                let [Some(one), Some(two)] = ends else {
                    return None;
                };
                self.arc(&look, &one);
                self.arc(&look, &two);
                // 四条母线。
                for (a, z) in one.points().iter().zip(two.points()).step_by(18).take(4) {
                    self.out.line(&look, &[*a, z], false);
                }
            }
            24 | 27 => {
                let mut bend = Bend::new(p.kind == 24, b, look)?;
                let edge = |at: usize| Some(f64::from(int(b, at)?.wrapping_add(i32::MIN)));
                let low = self.rule.place([edge(4)?, edge(8)?, 0.0]);
                let high = self.rule.place([edge(16)?, edge(20)?, 0.0]);
                bend.range = (high[0] > low[0] || high[1] > low[1])
                    .then_some([low[0], low[1], high[0], high[1]]);
                self.bend = Some(bend);
            }
            26 | 28 => {
                let extra = p.extras().len();
                let n = b.len().checked_sub(36 + extra)? / 4;
                let all = (0..n).filter_map(|i| int(b, 36 + 4 * i));
                let all = all.map(|v| f64::from(v) / f64::from(i32::MAX));
                let bend = self.bend.as_mut()?;
                if p.kind == 26 {
                    bend.knots.extend(all);
                } else {
                    bend.weights.extend(all);
                }
            }
            33 => {
                self.lost.insert("DIMENSION");
            }
            34 => self.skip = true,
            35 => {
                self.lost.insert("SHAREDCELL");
            }
            36 => {
                self.lost.insert("MLINE");
            }
            22 => {
                self.lost.insert("POINTSTRING");
            }
            37 => {
                self.lost.insert("TAG");
            }
            87 => {
                self.lost.insert("RASTER");
            }
            5 if p.level == 9 => {
                self.lost.insert("DGNUNDERLAY");
            }
            // 单元、曲面、文字块的开头：内容在后面的图元里。
            _ => {}
        }
        Some(())
    }

    /// 复合形状的边都到齐了，填色。
    fn close(&mut self, at: usize) {
        if let Some(r) = self.ring.take_if(|r| r.end <= at) {
            self.out.fill_at(r.slot, &r.look, r.color, &r.points);
        }
    }

    fn unbend(&mut self) {
        if let Some(b) = self.bend.take() {
            let look = b.look;
            for l in b.lines() {
                self.path(&look, &l, false);
            }
        }
    }

    fn path(&mut self, look: &Look, all: &[P3], closed: bool) {
        if let Some(r) = &mut self.ring {
            r.points.extend(all);
        }
        self.out.line(look, all, closed);
    }

    fn arc(&mut self, look: &Look, o: &Oval) {
        if let Some(r) = &mut self.ring {
            r.points.extend(o.points());
        }
        self.out.oval(look, o);
    }

    fn oval(
        &self,
        at: P3,
        axes: &[P3; 3],
        long: f64,
        short: f64,
        (from, sweep): (f64, f64),
    ) -> Oval {
        let by = |a: P3, k: f64| a.map(|v| v * k * self.rule.scale);
        Oval {
            at,
            axes: [by(axes[0], long), by(axes[1], short)],
            from: from.to_radians(),
            sweep: sweep.to_radians(),
        }
    }

    fn text(&mut self, p: &Part<'_>, look: &Look) -> Option<()> {
        let b = p.b;
        let solid = self.rule.solid;
        let raw = p.text(solid)?;
        let s = self.charset.text(&raw);
        if s.trim().is_empty() {
            return Some(());
        }
        // 字的宽和高，千分之六个单位一格。
        let size = |at: usize| Some(f64::from(int(b, at)?) * self.rule.scale * 0.006);
        let (wide, tall) = (size(38)?.abs(), size(42)?.abs());
        let (axes, at) = if solid {
            (turned(b, 46)?, self.rule.point(b, 62)?)
        } else {
            (flat(degrees(b, 46)?), self.rule.point(b, 50)?)
        };
        // 字体在 MicroStation 自己的文件里，字的宽窄不知道；图元占的地方知道。
        let usual = s.chars().count() as f64 * wide;
        let mut long = usual;
        let edge = |at: usize| Some(f64::from(int(b, at)?.wrapping_add(i32::MIN)));
        if axes[2][2].abs() > 0.999
            && let (Some(x0), Some(y0), Some(x1), Some(y1)) = (edge(4), edge(8), edge(16), edge(20))
        {
            let both = (x1 - x0 + y1 - y0) * self.rule.scale;
            let own = both / (axes[0][0].abs() + axes[0][1].abs()) - tall;
            if own > usual * 0.2 && own < usual * 3.0 {
                long = own;
            }
        }
        self.out.text(look, &s, at, &axes, tall, long);
        Some(())
    }
}

#[cfg(test)]
mod tests;
