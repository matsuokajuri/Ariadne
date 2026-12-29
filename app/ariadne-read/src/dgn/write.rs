//! 写成 DXF。

use std::collections::BTreeMap;
use std::fmt::Write;

use super::{Oval, P3};

/// 图元的样子。
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub level: u8,
    pub style: u8,
    pub weight: u8,
    pub color: u8,
}

pub struct Out {
    pub colors: [[u8; 3]; 256],
    /// 主单位是什么，DXF 的编号。
    pub units: u8,
    /// 哪些层开着，一位一层。
    pub shown: u64,
    /// 一块块写好的；填色要写在已经写了的边的前面，所以分开放。
    parts: Vec<String>,
    levels: BTreeMap<u8, ()>,
    low: [f64; 2],
    high: [f64; 2],
}

/// 每种线型：实、空，单位是一格。
const STYLES: [&[f64]; 7] = [
    &[0.5, -1.5],
    &[4.0, -2.0],
    &[8.0, -2.0],
    &[6.0, -1.5, 0.5, -1.5],
    &[2.0, -2.0],
    &[6.0, -1.5, 0.5, -1.5, 0.5, -1.5],
    &[8.0, -1.5, 2.0, -1.5],
];

/// DXF 里能写的线宽，百分之一毫米。
const WEIGHTS: [u16; 24] = [
    0, 5, 9, 13, 15, 18, 20, 25, 30, 35, 40, 50, 53, 60, 70, 80, 90, 100, 106, 120, 140, 158, 200,
    211,
];

fn put(o: &mut String, code: u16, v: impl std::fmt::Display) {
    let _ = writeln!(o, "{code}\n{v}");
}

fn point(o: &mut String, code: u16, p: P3) {
    for (i, v) in p.into_iter().enumerate() {
        put(o, code + 10 * i as u16, v);
    }
}

fn cross(a: P3, b: P3) -> P3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: P3, b: P3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn unit(a: P3) -> Option<P3> {
    let n = dot(a, a).sqrt();
    (n > 1e-300 && n.is_finite()).then(|| a.map(|v| v / n))
}

/// 平面上的图元用的坐标：DXF 只给法线，两个轴照它的规矩定。
fn plane(normal: P3) -> [P3; 2] {
    let near = normal[0].abs() < 1.0 / 64.0 && normal[1].abs() < 1.0 / 64.0;
    let up = if near {
        [0.0, 1.0, 0.0]
    } else {
        [0.0, 0.0, 1.0]
    };
    let x = unit(cross(up, normal)).unwrap_or([1.0, 0.0, 0.0]);
    [x, unit(cross(normal, x)).unwrap_or([0.0, 1.0, 0.0])]
}

impl Out {
    pub fn new(colors: [[u8; 3]; 256]) -> Out {
        Out {
            colors,
            units: 0,
            shown: 0,
            parts: vec![String::new()],
            levels: BTreeMap::new(),
            low: [f64::MAX; 2],
            high: [f64::MIN; 2],
        }
    }

    fn seen(&mut self, p: P3) {
        for (i, v) in p.iter().enumerate().take(2) {
            self.low[i] = self.low[i].min(*v);
            self.high[i] = self.high[i].max(*v);
        }
    }

    fn own(&mut self) -> &mut String {
        if self.parts.is_empty() {
            self.parts.push(String::new());
        }
        let i = self.parts.len() - 1;
        &mut self.parts[i]
    }

    /// 留一个以后再写的地方。
    pub fn slot(&mut self) -> usize {
        self.parts.push(String::new());
        self.parts.push(String::new());
        self.parts.len() - 2
    }

    fn start(&mut self, kind: &str, look: &Look, color: u8) -> String {
        self.levels.insert(look.level, ());
        let mut o = String::with_capacity(160);
        put(&mut o, 0, kind);
        put(&mut o, 8, layer(look.level));
        let [r, g, b] = self.colors[usize::from(color)];
        put(&mut o, 62, 7);
        // 白的在浅色的底上要变成黑的，不写死。
        if [r, g, b] != [255; 3] {
            put(
                &mut o,
                420,
                u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b),
            );
        }
        if look.style > 0 {
            put(&mut o, 6, format!("STYLE{}", look.style));
        }
        let want = match look.weight {
            0 => 0,
            n => 13 + 12 * u16::from(n),
        };
        let near = WEIGHTS.iter().min_by_key(|w| w.abs_diff(want));
        put(&mut o, 370, near.unwrap_or(&0));
        o
    }

    pub fn line(&mut self, look: &Look, all: &[P3], closed: bool) {
        if all.is_empty() || !all.iter().flatten().all(|v| v.is_finite()) {
            return;
        }
        for p in all {
            self.seen(*p);
        }
        let z = all[0][2];
        // 两端在一起的就是一个点。
        if all.iter().all(|p| *p == all[0]) {
            let mut o = self.start("POINT", look, look.color);
            point(&mut o, 10, all[0]);
            return self.own().push_str(&o);
        }
        let mut o;
        if let [a, b] = all {
            o = self.start("LINE", look, look.color);
            point(&mut o, 10, *a);
            point(&mut o, 11, *b);
        } else if all.iter().all(|p| p[2] == z) {
            o = self.start("LWPOLYLINE", look, look.color);
            put(&mut o, 90, all.len());
            put(&mut o, 70, u8::from(closed));
            put(&mut o, 38, z);
            for p in all {
                put(&mut o, 10, p[0]);
                put(&mut o, 20, p[1]);
            }
        } else {
            o = self.start("POLYLINE", look, look.color);
            put(&mut o, 66, 1);
            put(&mut o, 70, 8 | u8::from(closed));
            for p in all {
                put(&mut o, 0, "VERTEX");
                put(&mut o, 8, layer(look.level));
                point(&mut o, 10, *p);
                put(&mut o, 70, 32);
            }
            put(&mut o, 0, "SEQEND");
        }
        self.own().push_str(&o);
    }

    pub fn oval(&mut self, look: &Look, own: &Oval) {
        let [mut a, mut b] = own.axes;
        let (mut from, mut to) = (own.from, own.from + own.sweep);
        if to < from {
            (from, to) = (to, from);
        }
        if dot(b, b) > dot(a, a) {
            (a, b) = (b, a.map(|v| -v));
            from -= std::f64::consts::FRAC_PI_2;
            to -= std::f64::consts::FRAC_PI_2;
        }
        let Some(normal) = unit(cross(a, b)) else {
            // 有一个轴是零：从侧面看，就是一条线。
            return self.line(look, &own.points(), false);
        };
        for p in own.points() {
            self.seen(p);
        }
        let mut o = self.start("ELLIPSE", look, look.color);
        point(&mut o, 10, own.at);
        point(&mut o, 11, a);
        point(&mut o, 210, normal);
        put(&mut o, 40, (dot(b, b) / dot(a, a)).sqrt());
        put(&mut o, 41, from);
        put(&mut o, 42, to);
        self.own().push_str(&o);
    }

    pub fn fill(&mut self, look: &Look, color: u8, all: &[P3]) {
        let i = self.slot();
        self.fill_at(i, look, color, all);
    }

    pub fn fill_at(&mut self, slot: usize, look: &Look, color: u8, all: &[P3]) {
        if all.len() < 3 || !all.iter().flatten().all(|v| v.is_finite()) {
            return;
        }
        let look = Look { style: 0, ..*look };
        let mut o = self.start("HATCH", &look, color);
        point(&mut o, 10, [0.0; 3]);
        point(&mut o, 210, [0.0, 0.0, 1.0]);
        for (code, v) in [(2, "SOLID"), (70, "1"), (71, "0"), (91, "1"), (92, "3")] {
            put(&mut o, code, v);
        }
        put(&mut o, 72, 0);
        put(&mut o, 73, 1);
        put(&mut o, 93, all.len());
        for p in all {
            put(&mut o, 10, p[0]);
            put(&mut o, 20, p[1]);
        }
        for (code, v) in [(97, 0), (75, 0), (76, 1), (98, 0)] {
            put(&mut o, code, v);
        }
        self.parts[slot] = o;
    }

    /// 一行字：从 `at` 起，正好占 `long` 那么长。
    pub fn text(&mut self, look: &Look, s: &str, at: P3, axes: &[P3; 3], tall: f64, long: f64) {
        let fine = |v: f64| v.is_finite() && v > 0.0;
        if !fine(tall) || !fine(long) {
            return;
        }
        let normal = unit(axes[2]).unwrap_or([0.0, 0.0, 1.0]);
        let [x, y] = plane(normal);
        let own = |p: P3| [dot(p, x), dot(p, y), dot(p, normal)];
        let end: P3 = std::array::from_fn(|i| at[i] + axes[0][i] * long);
        self.seen(at);
        self.seen(end);
        let mut o = self.start("TEXT", look, look.color);
        point(&mut o, 10, own(at));
        point(&mut o, 11, own(end));
        put(&mut o, 40, tall);
        // `%%`、`^` 在 DXF 里另有意思。
        let s: String = s.chars().filter(|c| !c.is_control()).collect();
        let s = s.replace('^', "^ ").replace("%%", "%%037%%037");
        put(&mut o, 1, s);
        put(&mut o, 7, "STANDARD");
        put(&mut o, 72, 5);
        point(&mut o, 210, normal);
        self.own().push_str(&o);
    }

    pub fn finish(self) -> String {
        let mut o = String::new();
        let section = |o: &mut String, name: &str| {
            put(o, 0, "SECTION");
            put(o, 2, name);
        };
        section(&mut o, "HEADER");
        put(&mut o, 9, "$ACADVER");
        put(&mut o, 1, "AC1032");
        put(&mut o, 9, "$INSUNITS");
        put(&mut o, 70, self.units);
        put(&mut o, 9, "$LTSCALE");
        put(&mut o, 40, 1);
        put(&mut o, 0, "ENDSEC");
        section(&mut o, "TABLES");
        // 线型的长短在原来的软件里照屏幕定，这里照整张图的大小定。
        let whole = (0..2)
            .map(|i| self.high[i] - self.low[i])
            .fold(0.0, f64::max);
        let step = if whole > 0.0 { whole / 600.0 } else { 1.0 };
        put(&mut o, 0, "TABLE");
        put(&mut o, 2, "LTYPE");
        for (i, s) in STYLES.iter().enumerate() {
            put(&mut o, 0, "LTYPE");
            put(&mut o, 2, format!("STYLE{}", i + 1));
            put(&mut o, 70, 0);
            put(&mut o, 72, 65);
            put(&mut o, 73, s.len());
            put(&mut o, 40, s.iter().map(|v| v.abs()).sum::<f64>() * step);
            for v in *s {
                put(&mut o, 49, v * step);
                put(&mut o, 74, 0);
            }
        }
        put(&mut o, 0, "ENDTAB");
        put(&mut o, 0, "TABLE");
        put(&mut o, 2, "LAYER");
        let on = |n: u8| n == 0 || self.shown >> (n - 1) & 1 != 0;
        // 一层也没开着的，是没有写，不是都关了。
        let any = self.levels.keys().any(|n| *n > 0 && on(*n));
        for n in self.levels.keys() {
            put(&mut o, 0, "LAYER");
            put(&mut o, 2, layer(*n));
            put(&mut o, 70, 0);
            put(&mut o, 62, if any && !on(*n) { -7 } else { 7 });
        }
        put(&mut o, 0, "ENDTAB");
        put(&mut o, 0, "TABLE");
        put(&mut o, 2, "STYLE");
        put(&mut o, 0, "STYLE");
        put(&mut o, 2, "STANDARD");
        put(&mut o, 70, 0);
        put(&mut o, 3, "arial.ttf");
        put(&mut o, 0, "ENDTAB");
        put(&mut o, 0, "ENDSEC");
        section(&mut o, "ENTITIES");
        for p in &self.parts {
            o.push_str(p);
        }
        put(&mut o, 0, "ENDSEC");
        put(&mut o, 0, "EOF");
        o
    }
}

/// 图层只有编号。
fn layer(n: u8) -> String {
    n.to_string()
}
