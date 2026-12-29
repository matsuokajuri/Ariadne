//! 逐行走一遍 G-code：打印头、刀具从哪儿到哪儿，哪些是真的在挤料、在切削。

use std::collections::BTreeMap;
use std::f64::consts::{PI, TAU};

/// 走的是哪一种路。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Outer,
    Inner,
    Overhang,
    Infill,
    Solid,
    Top,
    Bottom,
    Bridge,
    Gap,
    Ironing,
    Support,
    Interface,
    Skirt,
    Tower,
    Custom,
    #[default]
    Other,
    /// 机床：切削、钻孔、不切的时候挪地方。
    Cut,
    Drill,
    Rapid,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Outer => t!("外壁"),
            Kind::Inner => t!("内壁"),
            Kind::Overhang => t!("悬垂壁"),
            Kind::Infill => t!("稀疏填充"),
            Kind::Solid => t!("实心填充"),
            Kind::Top => t!("路径", "顶面"),
            Kind::Bottom => t!("底面"),
            Kind::Bridge => t!("桥接"),
            Kind::Gap => t!("缝隙填充"),
            Kind::Ironing => t!("熨烫"),
            Kind::Support => t!("支撑"),
            Kind::Interface => t!("支撑接触面"),
            Kind::Skirt => t!("裙边"),
            Kind::Tower => t!("换料塔"),
            Kind::Custom => t!("自定义"),
            Kind::Other => t!("打印路径"),
            Kind::Cut => t!("切削"),
            Kind::Drill => t!("钻孔"),
            Kind::Rapid => t!("快速移动"),
        }
    }

    pub fn colour(self) -> [u8; 3] {
        match self {
            Kind::Outer => [0xF0, 0x7C, 0x3E],
            Kind::Inner => [0xF2, 0xC9, 0x4C],
            Kind::Overhang => [0x35, 0x5C, 0xE0],
            Kind::Infill => [0xB4, 0x45, 0x3C],
            Kind::Solid => [0x8E, 0x5B, 0xC4],
            Kind::Top => [0xE0, 0x4F, 0x5F],
            Kind::Bottom => [0x5F, 0x74, 0xC9],
            Kind::Bridge => [0x4C, 0x8F, 0xC2],
            Kind::Gap => [0xD8, 0xDC, 0xE2],
            Kind::Ironing => [0xF3, 0x9C, 0x82],
            Kind::Support => [0x4F, 0xB8, 0x5C],
            Kind::Interface => [0x2C, 0x86, 0x44],
            Kind::Skirt => [0x1F, 0x92, 0x84],
            Kind::Tower => [0xA8, 0xCE, 0x9C],
            Kind::Custom => [0x62, 0xC9, 0xA0],
            Kind::Other => [0xF0, 0x7C, 0x3E],
            Kind::Cut => [0x2F, 0x7D, 0xE1],
            Kind::Drill => [0xD9, 0x48, 0x4C],
            Kind::Rapid => [0xC9, 0xA5, 0x4A],
        }
    }

    /// 切片软件写在注释里的名字；各家叫法不同，看里面有哪个词。
    fn named(s: &str) -> Kind {
        let s = s.trim().to_ascii_lowercase();
        let has = |w: &str| s.contains(w);
        const RULES: [(&str, Kind); 24] = [
            ("overhang", Kind::Overhang),
            ("interface", Kind::Interface),
            ("dense support", Kind::Interface),
            ("support", Kind::Support),
            ("gap", Kind::Gap),
            ("thin", Kind::Gap),
            ("iron", Kind::Ironing),
            ("bridge", Kind::Bridge),
            ("skirt", Kind::Skirt),
            ("brim", Kind::Skirt),
            ("raft", Kind::Support),
            ("tower", Kind::Tower),
            ("prime", Kind::Tower),
            ("top", Kind::Top),
            ("bottom", Kind::Bottom),
            ("outer", Kind::Outer),
            ("external", Kind::Outer),
            ("solid", Kind::Solid),
            ("skin", Kind::Solid),
            ("infill", Kind::Infill),
            ("fill", Kind::Infill),
            ("sparse", Kind::Infill),
            ("perimeter", Kind::Inner),
            ("wall", Kind::Inner),
        ];
        let found = RULES.iter().find(|(w, _)| has(w)).map(|(_, k)| *k);
        match found {
            Some(k) => k,
            None if has("custom") => Kind::Custom,
            None if has("inner") => Kind::Inner,
            None => Kind::Other,
        }
    }
}

/// 一笔走完的一段路。
#[derive(Clone, Debug)]
pub struct Run {
    pub kind: Kind,
    /// 用的料是什么颜色。
    pub ink: Option<[u8; 3]>,
    pub wide: f64,
    pub tall: f64,
    pub at: Vec<[f64; 3]>,
}

#[derive(Debug, Default)]
pub struct Walk {
    pub print: bool,
    pub runs: Vec<Run>,
    /// 每一层顶上有多高。
    pub layers: Vec<f64>,
    /// 看不懂的行：变量、子程序。
    pub unread: usize,
    /// 切削和空走各走了多远（毫米）。
    cut: f64,
    rapid: f64,
    /// 用过的刀，和注释里怎么说它。
    tools: BTreeMap<u32, String>,
    /// 注释里写的设置。
    said: BTreeMap<String, String>,
    maker: Option<String>,
}

/// 开头几百行像不像 G-code。
pub fn sniff(b: &[u8]) -> bool {
    let head = &b[..b.len().min(1 << 18)];
    if head.iter().take(4096).any(|c| *c == 0) {
        return false;
    }
    let (mut like, mut odd, mut moves) = (0, 0, 0);
    for l in head.split(|c| *c == b'\n').take(20_000) {
        let l = l.trim_ascii();
        let l = match l.iter().position(|c| *c == b';') {
            Some(i) => l[..i].trim_ascii_end(),
            None => l,
        };
        let Some(&c) = l.first() else { continue };
        match c {
            b'(' | b'%' | b'/' | b'#' | b'[' | b'$' | b':' => continue,
            _ => {}
        }
        let next = l[1..].iter().find(|c| **c != b' ').copied();
        let number = next.is_some_and(|c| c.is_ascii_digit() || b"-+.[#".contains(&c));
        if c.is_ascii_alphabetic() && number {
            like += 1;
            let mut code = Words(l);
            moves += usize::from(
                code.any(|(w, v)| w == b'G' && matches!(v as i64, 0..=3) || b"XY".contains(&w)),
            );
        } else {
            // Klipper 的宏是一个长名字，不算不像。
            odd +=
                usize::from(!l.iter().all(|c| {
                    c.is_ascii_uppercase() || c.is_ascii_digit() || b"_=. -\"".contains(c)
                }));
        }
        if like > 2000 {
            break;
        }
    }
    moves > 0 && like > odd * 4
}

/// 一行里的一个个字母和数。
struct Words<'a>(&'a [u8]);

impl Iterator for Words<'_> {
    type Item = (u8, f64);

    fn next(&mut self) -> Option<(u8, f64)> {
        loop {
            let i = self.0.iter().position(u8::is_ascii_alphabetic)?;
            let letter = self.0[i].to_ascii_uppercase();
            let mut at = i + 1;
            while self.0.get(at) == Some(&b' ') {
                at += 1;
            }
            let (v, n) = number(&self.0[at..]);
            self.0 = &self.0[at + n..];
            if n > 0 {
                return Some((letter, v));
            }
        }
    }
}

/// 开头的一个数，和它占几个字。
fn number(b: &[u8]) -> (f64, usize) {
    let mut i = usize::from(matches!(b.first(), Some(b'-' | b'+')));
    let (mut v, mut scale, mut digits, mut point) = (0.0f64, 1.0f64, 0, false);
    while let Some(&c) = b.get(i) {
        match c {
            b'0'..=b'9' => {
                v = v * 10.0 + f64::from(c - b'0');
                digits += 1;
                if point {
                    scale *= 10.0;
                }
            }
            b'.' if !point => point = true,
            _ => break,
        }
        i += 1;
    }
    if digits == 0 {
        return (0.0, 0);
    }
    let v = v / scale;
    (if b[0] == b'-' { -v } else { v }, i)
}

#[derive(Clone, Copy, PartialEq)]
enum Plane {
    Xy,
    Zx,
    Yz,
}

struct Reader {
    w: Walk,
    /// 机器坐标里在哪儿；写在文件里的数要加上 `shift`。
    at: [f64; 3],
    shift: [f64; 3],
    e: f64,
    inch: bool,
    /// 坐标、挤料、圆心写的是到哪儿，还是走多少。
    whole: bool,
    whole_e: bool,
    /// 单独说过挤料怎么写：后面再说坐标怎么写，不管挤料。
    said_e: bool,
    whole_ij: bool,
    plane: Plane,
    /// 接着用的走法：0–3，或者 81 这类钻孔。
    mode: u32,
    /// 钻孔：抬到哪儿、钻到哪儿、完了回到哪一头。
    drill: (f64, f64),
    back: bool,
    start: f64,
    tool: u32,
    inks: Vec<[u8; 3]>,
    kind: Kind,
    /// 注释里写的宽和高。
    wide: Option<f64>,
    tall: Option<f64>,
    /// 这一层、上一层顶上有多高。
    layer: f64,
    under: f64,
    /// 注释说换层了，还没开始挤料。
    fresh: bool,
    marked: Vec<f64>,
    seen: Vec<f64>,
    filament: f64,
    run: Option<Run>,
}

/// 读出来的一行里要用的几个数。
#[derive(Default)]
struct Line {
    x: [Option<f64>; 3],
    e: Option<f64>,
    ij: [Option<f64>; 3],
    r: Option<f64>,
}

pub fn read(b: &[u8]) -> Walk {
    let mut r = Reader {
        w: Walk::default(),
        at: [0.0; 3],
        shift: [0.0; 3],
        e: 0.0,
        inch: false,
        whole: true,
        whole_e: true,
        said_e: false,
        whole_ij: false,
        plane: Plane::Xy,
        mode: 0,
        drill: (0.0, 0.0),
        back: true,
        start: 0.0,
        tool: 0,
        inks: Vec::new(),
        kind: Kind::Other,
        wide: None,
        tall: None,
        layer: 0.0,
        under: 0.0,
        fresh: false,
        marked: Vec::new(),
        seen: Vec::new(),
        filament: 1.75,
        run: None,
    };
    r.w.print = prints(b);
    r.ahead(b);
    for l in b.split(|c| *c == b'\n') {
        r.line(l);
    }
    r.finish()
}

/// 是打印还是切削：移动的时候有没有挤料。
fn prints(b: &[u8]) -> bool {
    let mut n = 0;
    for l in b.split(|c| *c == b'\n').take(400_000) {
        let l = l.trim_ascii_start();
        if !matches!(l.first(), Some(b'G' | b'g')) {
            continue;
        }
        let l = l.split(|c| *c == b';').next().unwrap_or(l);
        let (mut goes, mut flat, mut feeds) = (false, false, false);
        for (w, v) in Words(l) {
            match w {
                b'G' => goes = matches!(v as i64, 1..=3),
                b'X' | b'Y' => flat = true,
                b'E' => feeds = true,
                _ => {}
            }
        }
        n += usize::from(goes && flat && feeds);
        if n > 5 {
            return true;
        }
    }
    n > 0
}

fn colour(s: &str) -> Option<[u8; 3]> {
    let s = s.trim().trim_matches('"').strip_prefix('#')?;
    let v = u32::from_str_radix(s.get(..6)?, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

impl Reader {
    /// 切片软件的设置常常写在末尾，先找一遍。
    fn ahead(&mut self, b: &[u8]) {
        const KEYS: [&str; 24] = [
            "extruder_colour",
            "filament_colour",
            "filament_diameter",
            "estimated printing time (normal mode)",
            "total estimated time",
            "model printing time",
            "build time",
            "time",
            "filament used [mm]",
            "filament used [g]",
            "total filament used [g]",
            "total filament weight [g]",
            "total filament length [mm]",
            "filament used",
            "filament_type",
            "temperature",
            "nozzle_temperature",
            "first_layer_temperature",
            "nozzle_temperature_initial_layer",
            "bed_temperature",
            "hot_plate_temp",
            "layer_height",
            "layer height",
            "printer_model",
        ];
        let part = 1 << 20;
        let heads = [&b[..b.len().min(part)], &b[b.len().saturating_sub(part)..]];
        for l in heads.iter().flat_map(|p| p.split(|c| *c == b'\n')) {
            let Some(l) = l.trim_ascii().strip_prefix(b";") else {
                continue;
            };
            let l = String::from_utf8_lossy(l.get(..400).unwrap_or(l));
            let l = l.trim();
            if self.w.maker.is_none() {
                self.w.maker = maker(l);
            }
            // 有的一行写两项，用分号隔开。
            for l in l.split("; ").chain([l]) {
                let Some((k, v)) = l.split_once(['=', ':']) else {
                    continue;
                };
                let k = k.trim().to_ascii_lowercase();
                if KEYS.contains(&k.as_str()) && !v.trim().is_empty() {
                    self.w.said.entry(k).or_insert_with(|| v.trim().to_owned());
                }
            }
        }
        let list = |k: &str| {
            let v = self.w.said.get(k)?;
            let all: Vec<_> = v.split([';', ',']).map(colour).collect();
            (!all.is_empty() && all.iter().all(Option::is_some)).then(|| {
                let all: Vec<[u8; 3]> = all.into_iter().flatten().collect();
                all
            })
        };
        self.inks = (list("extruder_colour"))
            .or_else(|| list("filament_colour"))
            .unwrap_or_default();
        if let Some(d) = (self.w.said.get("filament_diameter"))
            .and_then(|v| v.split([',', ';']).next()?.trim().parse().ok())
            .filter(|d| (1.0..4.0).contains(d))
        {
            self.filament = d;
        }
    }

    fn unit(&self) -> f64 {
        if self.inch { 25.4 } else { 1.0 }
    }

    fn line(&mut self, l: &[u8]) {
        let l = l.trim_ascii();
        let cut = l.iter().position(|c| *c == b';');
        if let Some(i) = cut {
            self.remark(&l[i + 1..]);
        }
        let l = &l[..cut.unwrap_or(l.len())];
        // 括号里的是说明。
        let bare: Vec<u8>;
        let l = if l.contains(&b'(') {
            let mut deep = 0;
            let mut out = Vec::with_capacity(l.len());
            let mut words = Vec::new();
            for &c in l {
                match c {
                    b'(' => deep += 1,
                    b')' => deep = (deep - 1).max(0),
                    c if deep == 0 => out.push(c),
                    c => words.push(c),
                }
            }
            self.note(&String::from_utf8_lossy(&words));
            bare = out;
            &bare
        } else {
            l
        };
        // 行首的 `/` 是“可以跳过”。
        let l = l.strip_prefix(b"/").unwrap_or(l).trim_ascii();
        let Some(&first) = l.first() else { return };
        if first == b'%' || first == b'$' {
            return;
        }
        if l.iter().any(|c| matches!(c, b'#' | b'[' | b'{')) {
            self.w.unread += 1;
            return;
        }
        // 宏的名字：一个字母后面还是字母。
        if first.is_ascii_alphabetic() && l.get(1).is_some_and(|c| c.is_ascii_alphabetic()) {
            return;
        }
        let mut now = Line::default();
        let (mut goes, mut home, mut machine) = (None, false, false);
        let (mut set, mut dwell) = (false, false);
        let unit = self.unit();
        for (w, v) in Words(l) {
            match w {
                b'G' => match (v * 10.0).round() as i64 {
                    n @ (0 | 10 | 20 | 30) => goes = Some((n / 10) as u32),
                    // 钻孔、攻丝、镗孔。
                    n @ (730 | 740 | 760 | 810..=890) if n % 10 == 0 && !self.w.print => {
                        goes = Some((n / 10) as u32);
                        self.start = self.at[2];
                    }
                    800 => goes = Some(0),
                    40 => dwell = true,
                    170 => self.plane = Plane::Xy,
                    180 => self.plane = Plane::Zx,
                    190 => self.plane = Plane::Yz,
                    200 => self.inch = true,
                    210 => self.inch = false,
                    280 | 300 => home = true,
                    530 => machine = true,
                    n @ (900 | 910) => {
                        self.whole = n == 900;
                        if !self.said_e {
                            self.whole_e = self.whole;
                        }
                    }
                    901 => self.whole_ij = true,
                    911 => self.whole_ij = false,
                    920 => set = true,
                    980 => self.back = true,
                    990 => self.back = false,
                    // 量一下床平不平、设偏移：后面的数不是要去的地方。
                    100 | 290..=292 | 1000.. => return,
                    _ => {}
                },
                b'M' => match v as i64 {
                    n @ (82 | 83) => (self.whole_e, self.said_e) = (n == 82, true),
                    97 | 98 => {
                        self.w.unread += 1;
                        return;
                    }
                    100.. => return,
                    _ => {}
                },
                b'T' => {
                    self.tool = v.max(0.0) as u32;
                    if !self.w.print {
                        self.w.tools.entry(self.tool).or_default();
                    }
                }
                b'X' => now.x[0] = Some(v * unit),
                b'Y' => now.x[1] = Some(v * unit),
                b'Z' => now.x[2] = Some(v * unit),
                b'E' => now.e = Some(v * unit),
                b'I' => now.ij[0] = Some(v * unit),
                b'J' => now.ij[1] = Some(v * unit),
                b'K' => now.ij[2] = Some(v * unit),
                b'R' => now.r = Some(v * unit),
                _ => {}
            }
        }
        if set {
            for i in 0..3 {
                if let Some(v) = now.x[i] {
                    self.shift[i] = self.at[i] - v;
                }
            }
            if let Some(e) = now.e {
                self.e = e;
            }
            return;
        }
        if home {
            self.lift();
            let all = now.x.iter().all(Option::is_none);
            for i in 0..3 {
                if all || now.x[i].is_some() {
                    self.at[i] = 0.0;
                }
            }
            return;
        }
        if dwell || machine {
            // 换刀前回到机器自己的原点，不属于零件。
            if machine {
                self.lift();
            }
            return;
        }
        if let Some(g) = goes {
            self.mode = g;
        }
        if now.x.iter().all(Option::is_none) && now.ij.iter().all(Option::is_none) {
            if let Some(e) = now.e {
                self.e = if self.whole_e { e } else { self.e + e };
            }
            return;
        }
        self.go(&now);
    }

    fn go(&mut self, l: &Line) {
        let from = self.at;
        let mut to = from;
        for i in 0..3 {
            if let Some(v) = l.x[i] {
                to[i] = if self.whole {
                    v + self.shift[i]
                } else {
                    from[i] + v
                };
            }
        }
        if self.mode >= 73 {
            return self.hole(l, to);
        }
        let mut fed = 0.0;
        if let Some(e) = l.e {
            let next = if self.whole_e { e } else { self.e + e };
            fed = next - self.e;
            self.e = next;
        }
        // 圆弧可以绕一整圈回到原处。
        let flat = self.mode > 1 || from[..2] != to[..2];
        let kind = match (self.w.print, self.mode) {
            (true, _) => (fed > 0.0 && flat).then_some(self.kind),
            (false, 0) => Some(Kind::Rapid),
            (false, _) => Some(Kind::Cut),
        };
        let path = match self.mode {
            2 | 3 => self.arc(from, to, l),
            _ => vec![to],
        };
        let long: f64 = path
            .iter()
            .scan(from, |a, b| {
                let d = (0..3).map(|i| (b[i] - a[i]).powi(2)).sum::<f64>().sqrt();
                *a = *b;
                Some(d)
            })
            .sum();
        self.at = to;
        let Some(kind) = kind.filter(|_| long > 0.0) else {
            return self.lift();
        };
        match kind {
            Kind::Rapid => self.w.rapid += long,
            _ => self.w.cut += long,
        }
        let (mut wide, mut tall) = (0.0, 0.0);
        if self.w.print {
            (wide, tall) = self.size(to[2], fed, long);
        }
        let ink = self.inks.get(self.tool as usize).copied();
        self.draw(kind, ink, (wide, tall), from, &path);
    }

    /// 接在上一段后面，或者另起一段。
    fn draw(
        &mut self,
        kind: Kind,
        ink: Option<[u8; 3]>,
        (wide, tall): (f64, f64),
        from: [f64; 3],
        path: &[[f64; 3]],
    ) {
        let same = self.run.as_ref().is_some_and(|r| {
            r.kind == kind
                && r.ink == ink
                && (r.wide - wide).abs() < 0.03
                && (r.tall - tall).abs() < 0.01
                && r.at.last() == Some(&from)
        });
        if !same {
            self.lift();
        }
        let run = self.run.get_or_insert_with(|| Run {
            kind,
            ink,
            wide,
            tall,
            at: vec![from],
        });
        run.at.extend_from_slice(path);
    }

    /// 这一段断在这里。
    fn lift(&mut self) {
        if let Some(r) = self.run.take().filter(|r| r.at.len() > 1) {
            self.w.runs.push(r);
        }
    }

    /// 挤出来的料有多宽多高：注释里写了照注释，没写的从挤了多少料算。
    fn size(&mut self, z: f64, fed: f64, long: f64) -> (f64, f64) {
        if self.fresh || (z - self.layer).abs() > 0.004 {
            if self.fresh {
                self.marked.push(z);
                self.fresh = false;
            }
            if self.seen.last() != Some(&z) {
                self.seen.push(z);
            }
            // 往上走才是新的一层；换到旁边另一件、从头打起的重新算。
            if z > self.layer + 0.004 {
                self.under = self.layer;
            } else if z < self.layer - 0.004 {
                self.under = 0.0;
            }
            self.layer = z;
        }
        let gap = self.layer - self.under;
        let tall = self.tall.unwrap_or(gap);
        let tall = if (0.02..=2.0).contains(&tall) {
            tall
        } else {
            0.2
        };
        let wide = self.wide.unwrap_or_else(|| {
            let area = fed * PI * (self.filament * 0.5).powi(2) / long.max(1e-6);
            area / tall + tall * (1.0 - PI / 4.0)
        });
        // 差一点点的当成一样宽，免得碎成一段段。
        let wide = (wide / 0.05).round() * 0.05;
        (wide.clamp(0.1, 3.0), tall)
    }

    /// 圆弧分成小段。
    fn arc(&self, from: [f64; 3], to: [f64; 3], l: &Line) -> Vec<[f64; 3]> {
        let (a, b, up) = match self.plane {
            Plane::Xy => (0, 1, 2),
            Plane::Zx => (2, 0, 1),
            Plane::Yz => (1, 2, 0),
        };
        let clockwise = self.mode == 2;
        let (p, q) = ([from[a], from[b]], [to[a], to[b]]);
        let centre = if let Some(r) = l.r {
            let d = [q[0] - p[0], q[1] - p[1]];
            let long = d[0].hypot(d[1]);
            if long < 1e-9 {
                return vec![to];
            }
            let h = (r * r - long * long / 4.0).max(0.0).sqrt();
            // 半径写成负的，是绕远的那一边。
            let side = if clockwise == (r > 0.0) { 1.0 } else { -1.0 };
            [
                (p[0] + q[0]) / 2.0 + side * h * d[1] / long,
                (p[1] + q[1]) / 2.0 - side * h * d[0] / long,
            ]
        } else {
            let at = |i: usize| match l.ij[i] {
                Some(v) if self.whole_ij => v + self.shift[i],
                v => from[i] + v.unwrap_or(0.0),
            };
            [at(a), at(b)]
        };
        let r = (p[0] - centre[0]).hypot(p[1] - centre[1]);
        if !r.is_finite() || r < 1e-9 {
            return vec![to];
        }
        let angle = |p: [f64; 2]| (p[1] - centre[1]).atan2(p[0] - centre[0]);
        let start = angle(p);
        let mut turn = angle(q) - start;
        if clockwise {
            turn = if turn >= -1e-9 { turn - TAU } else { turn };
        } else {
            turn = if turn <= 1e-9 { turn + TAU } else { turn };
        }
        // 弦离弧不超过百分之二毫米。
        let step = 2.0 * (1.0 - (0.02 / r).min(0.5)).acos();
        let n = (turn.abs() / step).ceil().clamp(1.0, 720.0) as usize;
        let mut out = Vec::with_capacity(n);
        for k in 1..n {
            let t = k as f64 / n as f64;
            let (s, c) = (start + turn * t).sin_cos();
            let mut v = to;
            v[a] = centre[0] + r * c;
            v[b] = centre[1] + r * s;
            v[up] = from[up] + (to[up] - from[up]) * t;
            out.push(v);
        }
        out.push(to);
        out
    }

    /// 钻一个孔：挪过去，落到孔口，钻下去，再抬起来。
    fn hole(&mut self, l: &Line, to: [f64; 3]) {
        if let Some(r) = l.r {
            self.drill.0 = if self.whole {
                r + self.shift[2]
            } else {
                self.at[2] + r
            };
        }
        if l.x[2].is_some() {
            self.drill.1 = if self.whole {
                to[2]
            } else {
                self.drill.0 + l.x[2].unwrap_or(0.0)
            };
        }
        let from = self.at;
        let (mouth, end) = self.drill;
        let over = [to[0], to[1], from[2]];
        let top = [to[0], to[1], mouth];
        let deep = [to[0], to[1], end];
        let up = if self.back { self.start } else { mouth };
        let last = [to[0], to[1], up.max(mouth)];
        self.draw(Kind::Rapid, None, (0.0, 0.0), from, &[over, top]);
        self.draw(Kind::Drill, None, (0.0, 0.0), top, &[deep]);
        self.draw(Kind::Rapid, None, (0.0, 0.0), deep, &[last]);
        self.w.cut += (mouth - end).abs();
        self.w.rapid += (to[0] - from[0]).hypot(to[1] - from[1]) + (last[2] - end).abs();
        self.at = last;
    }

    /// 括号里的说明：`T1  D=6. ...` 是在说刀。
    fn note(&mut self, s: &str) {
        let s = s.trim();
        let Some(rest) = s.strip_prefix('T') else {
            return;
        };
        let n: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if let (Ok(t), what) = (n.parse::<u32>(), rest[n.len()..].trim())
            && !what.is_empty()
            && !self.w.print
        {
            let what: String = what.chars().take(80).collect();
            self.w.tools.insert(t, what);
        }
    }

    /// 分号后面的：切片软件说明这是哪一种路、换层了、有多宽。
    fn remark(&mut self, c: &[u8]) {
        let c = c.trim_ascii();
        if c.is_empty() || c.len() > 200 {
            return;
        }
        let Ok(s) = std::str::from_utf8(c) else {
            return;
        };
        if !self.w.print {
            return self.note(s);
        }
        let after = |w: &str| {
            s.get(..w.len())
                .filter(|h| h.eq_ignore_ascii_case(w))
                .map(|_| s[w.len()..].trim())
        };
        let size = |v: &str| v.parse::<f64>().ok().filter(|v| *v > 0.0 && *v < 10.0);
        if let Some(k) = after("TYPE:").or_else(|| after("FEATURE:")) {
            self.kind = Kind::named(k);
        } else if let Some(k) = after("feature ") {
            self.kind = Kind::named(k);
        } else if let Some(v) = after("WIDTH:").or_else(|| after("LINE_WIDTH:")) {
            self.wide = size(v).or(self.wide);
        } else if let Some(v) = after("HEIGHT:").or_else(|| after("LAYER_HEIGHT:")) {
            self.tall = size(v).or(self.tall);
        } else if s == "LAYER_CHANGE"
            || s == "CHANGE_LAYER"
            || after("LAYER:").is_some_and(|v| v.parse::<i32>().is_ok())
            || after("layer ").is_some_and(|v| v.contains("Z ="))
        {
            self.fresh = true;
        }
    }

    fn finish(mut self) -> Walk {
        self.lift();
        let tidy = |mut v: Vec<f64>| {
            v.sort_by(f64::total_cmp);
            v.dedup_by(|a, b| *a - *b < 0.005);
            v
        };
        let (seen, marked) = (tidy(self.seen), tidy(self.marked));
        // 花瓶那样螺旋着往上的，每一段高度都不同，只有注释说得清哪儿算一层。
        let spiral = marked.len() > 1 && seen.len() > marked.len() * 3;
        let mut layers = if spiral { marked } else { seen };
        if layers.len() > 5000 {
            let step = layers.len().div_ceil(2000);
            layers = layers.into_iter().step_by(step).collect();
        }
        if let (Some(last), true) = (layers.last_mut(), self.w.print) {
            // 最后一层要包住整件。
            *last = last.max(self.layer);
        }
        self.w.layers = layers;
        self.w
    }
}

/// 哪个软件生成的。
fn maker(l: &str) -> Option<String> {
    const SAID: [&str; 5] = [
        "generated by ",
        "generated with ",
        "sliced by ",
        "sliced with ",
        "producer = ",
    ];
    let low = l.to_ascii_lowercase();
    let own = ["bambustudio ", "orcaslicer ", "ideamaker ", "kisslicer"];
    let name = if let Some(i) = SAID.iter().find_map(|w| Some(low.find(w)? + w.len())) {
        l.get(i..)?
    } else if own.iter().any(|w| low.starts_with(w)) {
        l
    } else {
        return None;
    };
    let end = [" on ", " at "].iter().filter_map(|w| name.find(w)).min();
    let name = name[..end.unwrap_or(name.len())].trim();
    (!name.is_empty()).then(|| name.chars().take(60).collect())
}

/// 几秒写成时、分、秒。
fn lasts(s: f64) -> String {
    let s = s.round().max(0.0) as u64;
    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

impl Walk {
    /// 信息面板里的几行。
    pub fn facts(&self) -> Vec<(&'static str, String)> {
        let said = |all: &[&str]| all.iter().find_map(|k| self.said.get(*k)).cloned();
        let first = |v: String| v.split([',', ';']).next().unwrap_or("").trim().to_owned();
        let long = |v: f64| tf!("{n} 米", n = crate::facts::trim(v / 1000.0, 2));
        let mut out: Vec<(&'static str, Option<String>)> = Vec::new();
        out.push((t!("创建工具"), self.maker.clone()));
        if !self.print {
            out.push((t!("切削路径"), Some(long(self.cut))));
            out.push((t!("快速移动"), (self.rapid > 0.0).then(|| long(self.rapid))));
            for (t, what) in &self.tools {
                out.push((t!("刀具"), Some(format!("T{t}  {what}").trim().to_owned())));
            }
        } else {
            let n = self.layers.len();
            out.push((t!("打印层数"), (n > 0).then(|| n.to_string())));
            let tall = said(&["layer_height", "layer height"]).map(first);
            let tall = tall.filter(|v| v.parse::<f64>().is_ok());
            out.push((t!("打印层高"), tall.map(|v| format!("{v} mm"))));
            let time = said(&[
                "estimated printing time (normal mode)",
                "total estimated time",
                "model printing time",
                "build time",
                "time",
            ]);
            let time = time.map(|t| t.parse::<f64>().map_or(t, lasts));
            out.push((t!("预计打印时间"), time));
            let used = said(&[
                "filament used [mm]",
                "total filament length [mm]",
                "filament used",
            ]);
            // 几种料的加在一起；自己带着单位的照抄。
            let sum = |v: &str| {
                let all: Result<Vec<f64>, _> = v
                    .split([',', ';'])
                    .map(|v| v.trim().parse::<f64>())
                    .collect();
                all.ok().map(|v| v.iter().sum::<f64>())
            };
            let used = used.map(|v| sum(&v).map_or(v, long));
            let heavy = said(&[
                "total filament used [g]",
                "total filament weight [g]",
                "filament used [g]",
            ])
            .and_then(|v| sum(&v))
            .filter(|v| *v > 0.0)
            .map(|v| format!("{} g", crate::facts::trim(v, 2)));
            let all: Vec<String> = used.into_iter().chain(heavy).collect();
            out.push((t!("耗材用量"), (!all.is_empty()).then(|| all.join("  "))));
            out.push((t!("耗材类型"), said(&["filament_type"])));
            let hot = |v: String| {
                let v = first(v);
                v.parse::<f64>().ok().filter(|v| *v > 0.0)?;
                Some(format!("{v} °C"))
            };
            let nozzle = said(&[
                "nozzle_temperature",
                "temperature",
                "nozzle_temperature_initial_layer",
                "first_layer_temperature",
            ]);
            out.push((t!("喷嘴温度"), nozzle.and_then(hot)));
            let bed = said(&["bed_temperature", "hot_plate_temp"]);
            out.push((t!("热床温度"), bed.and_then(hot)));
            out.push((t!("打印机"), said(&["printer_model"])));
        }
        out.into_iter().filter_map(|(k, v)| Some((k, v?))).collect()
    }
}
