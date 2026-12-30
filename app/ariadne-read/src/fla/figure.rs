//! 形状：填充、线条和边，写成 SWF 的 DefineShape4 和 DefineMorphShape2。
//!
//! 边的写法：`!x y` 挪过去，`|x y` 画直线，`[a b x y` 画二次曲线，坐标都是 1/20 像素；
//! `#` 开头的是十六进制，小数点后两位是 1/256。

use specular_drawpage::kurbo::{self, BezPath, PathEl};

use super::swf::{Bits, Matrix, PLAIN, moved, signed, twips};
use crate::office::xml::El;

/// 1/20 像素。
pub type Point = (i32, i32);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Move(Point),
    Line(Point),
    Curve(Point, Point),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Fill {
    Solid([u8; 4]),
    Gradient {
        radial: bool,
        focal: f64,
        /// 0 到边为止、1 折回来、2 重复。
        spread: u8,
        linear: bool,
        matrix: Matrix,
        stops: Vec<(u8, [u8; 4])>,
    },
    Picture {
        name: String,
        matrix: Matrix,
        clipped: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// 像素。
    pub width: f64,
    pub fill: Fill,
    /// 0 圆、1 平、2 方。
    pub cap: u8,
    /// 0 圆、1 斜切、2 尖。
    pub join: u8,
    pub miter: f64,
    /// 横着、竖着放大时线不跟着变粗。
    pub fixed: (bool, bool),
    pub hinted: bool,
    pub dash: Vec<f64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Edge {
    /// 左边、右边、线：从 1 数起，0 是没有。
    pub left: usize,
    pub right: usize,
    pub line: usize,
    pub steps: Vec<Step>,
}

#[derive(Clone, Debug, Default)]
pub struct Figure {
    pub fills: Vec<Fill>,
    pub lines: Vec<Line>,
    pub edges: Vec<Edge>,
    /// 字的轮廓：重叠的地方照样填。
    pub whole: bool,
}

/// `#RRGGBB`。
pub fn color(s: Option<&str>, alpha: Option<f64>) -> [u8; 4] {
    let v = s
        .and_then(|s| u32::from_str_radix(s.trim().trim_start_matches('#'), 16).ok())
        .unwrap_or(0);
    let [_, r, g, b] = v.to_be_bytes();
    let a = (alpha.unwrap_or(1.0) * 255.0).round().clamp(0.0, 255.0) as u8;
    [r, g, b, a]
}

pub fn matrix(e: Option<&El>) -> Matrix {
    let Some(m) = e.and_then(|e| e.kid("Matrix")) else {
        return PLAIN;
    };
    let of = |k: &str, or: f64| m.num(k).filter(|v| v.is_finite()).unwrap_or(or);
    [
        of("a", 1.0),
        of("b", 0.0),
        of("c", 0.0),
        of("d", 1.0),
        of("tx", 0.0),
        of("ty", 0.0),
    ]
}

/// 一个坐标：`-12.5` 或者 `#FFFFFE.80`。
pub fn number(s: &str) -> Option<f64> {
    let Some(hex) = s.strip_prefix('#') else {
        return s.parse().ok().filter(|v: &f64| v.is_finite());
    };
    let (whole, part) = hex.split_once('.').unwrap_or((hex, ""));
    if whole.len() > 8 {
        return None;
    }
    let bits = u32::from_str_radix(whole, 16).ok()?;
    let v = if whole.len() <= 6 {
        // 只写了低 24 位。
        (bits << 8).cast_signed() >> 8
    } else {
        bits.cast_signed()
    };
    let part = match part.len() {
        0 => 0,
        1 => u32::from_str_radix(part, 16).ok()? * 16,
        _ => u32::from_str_radix(part.get(..2)?, 16).ok()?,
    };
    Some(f64::from(v) + f64::from(part) / 256.0)
}

/// 读到看不懂的地方为止。
pub fn steps(s: &str) -> Vec<Step> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    let mut pen = None;
    while at < b.len() {
        let c = b[at];
        at += 1;
        let need = match c {
            b' ' | b'\t' | b'\r' | b'\n' => continue,
            b'S' => {
                // 选中了哪些边，后面跟一个数字。
                at += usize::from(b.get(at).is_some_and(u8::is_ascii_digit));
                continue;
            }
            b'!' | b'|' | b'/' => 2,
            b'[' | b']' => 4,
            _ => break,
        };
        let mut n = [0i32; 4];
        let mut good = true;
        for v in &mut n[..need] {
            while b.get(at).is_some_and(u8::is_ascii_whitespace) {
                at += 1;
            }
            let from = at;
            while (b.get(at)).is_some_and(|c| c.is_ascii_hexdigit() || b"#.-+".contains(c)) {
                at += 1;
            }
            match number(&s[from..at]) {
                Some(x) => *v = x.round().clamp(-1e8, 1e8) as i32,
                None => good = false,
            }
        }
        if !good {
            break;
        }
        let to = (n[need - 2], n[need - 1]);
        match c {
            b'!' if pen == Some(to) => {}
            b'!' => out.push(Step::Move(to)),
            b'[' | b']' => out.push(Step::Curve((n[0], n[1]), to)),
            _ => out.push(Step::Line(to)),
        }
        pen = Some(to);
    }
    out
}

fn stops(e: &El) -> Vec<(u8, [u8; 4])> {
    let of = |s: &El| {
        let at = (s.num("ratio").unwrap_or(0.0) * 255.0).round();
        (
            at.clamp(0.0, 255.0) as u8,
            color(s.at("color"), s.num("alpha")),
        )
    };
    let mut all: Vec<_> = e.all("GradientEntry").map(of).collect();
    all.sort_by_key(|s| s.0);
    // SWF 只放得下 15 个；多的隔着取，两头留着。
    if all.len() > 15 {
        let n = all.len();
        all = (0..15).map(|i| all[i * (n - 1) / 14]).collect();
    }
    all
}

/// `<fill>`、`<FillStyle>` 里面那一种。
pub fn fill(e: &El) -> Option<Fill> {
    if let Some(s) = e.kid("SolidColor") {
        return Some(Fill::Solid(color(s.at("color"), s.num("alpha"))));
    }
    for (name, radial) in [("LinearGradient", false), ("RadialGradient", true)] {
        let Some(g) = e.kid(name) else { continue };
        let stops = stops(g);
        return Some(match stops.len() {
            0 => return None,
            1 => Fill::Solid(stops[0].1),
            _ => Fill::Gradient {
                radial,
                focal: g.num("focalPointRatio").unwrap_or(0.0).clamp(-1.0, 1.0),
                spread: match g.at("spreadMethod") {
                    Some("reflect") => 1,
                    Some("repeat") => 2,
                    _ => 0,
                },
                linear: g.at("interpolationMethod") == Some("linearRGB"),
                matrix: matrix(g.kid("matrix")),
                stops,
            },
        });
    }
    let p = e.kid("BitmapFill")?;
    Some(Fill::Picture {
        name: p.at("bitmapPath")?.to_owned(),
        matrix: matrix(p.kid("matrix")),
        clipped: p.flag("bitmapIsClipped") == Some(true),
    })
}

/// `<stroke>`、`<StrokeStyle>` 里面那一种。
pub fn line(e: &El) -> Option<Line> {
    const KINDS: [&str; 6] = [
        "SolidStroke",
        "DashedStroke",
        "DottedStroke",
        "RaggedStroke",
        "StippleStroke",
        "HatchedStroke",
    ];
    let s = KINDS.iter().find_map(|k| e.kid(k))?;
    let hair = s.at("solidStyle") == Some("hairline");
    let width = if hair {
        0.05
    } else {
        s.num("weight").unwrap_or(1.0).clamp(0.05, 3000.0)
    };
    let of = |k: &str, or: f64| s.num(k).unwrap_or(or).clamp(0.05, 3000.0);
    let (dash, dotted) = if s.is("DashedStroke") {
        (vec![of("dash1", 6.0), of("dash2", 6.0)], false)
    } else if s.is("DottedStroke") {
        (vec![0.05, of("dotSpace", 3.0) + width], true)
    } else {
        (Vec::new(), false)
    };
    Some(Line {
        width,
        fill: s
            .kid("fill")
            .and_then(fill)
            .unwrap_or(Fill::Solid([0, 0, 0, 255])),
        cap: match s.at("caps") {
            Some("none") if !dotted => 1,
            Some("square") if !dotted => 2,
            _ => 0,
        },
        join: match s.at("joints") {
            Some("bevel") => 1,
            Some("miter") => 2,
            _ => 0,
        },
        miter: s.num("miterLimit").unwrap_or(3.0).clamp(1.0, 255.0),
        fixed: match s.at("scaleMode") {
            Some("normal") => (hair, hair),
            Some("horizontal") => (false, true),
            Some("vertical") => (true, false),
            _ => (true, true),
        },
        hinted: s.flag("pixelHinting") == Some(true),
        dash,
    })
}

fn path_of(steps: &[Step]) -> BezPath {
    let p = |p: Point| (f64::from(p.0), f64::from(p.1));
    let mut out = BezPath::new();
    for s in steps {
        match *s {
            Step::Move(a) => out.move_to(p(a)),
            _ if out.elements().is_empty() => {}
            Step::Line(a) => out.line_to(p(a)),
            Step::Curve(c, a) => out.quad_to(p(c), p(a)),
        }
    }
    out
}

/// `scale`：每单位是多少个 1/20 像素。
pub fn steps_of(path: &BezPath, scale: f64) -> Vec<Step> {
    let p = |p: kurbo::Point| {
        let of = |v: f64| (v * scale).round().clamp(-1e8, 1e8) as i32;
        (of(p.x), of(p.y))
    };
    let mut out = Vec::new();
    let (mut from, mut start) = (kurbo::Point::ZERO, kurbo::Point::ZERO);
    for e in path.elements() {
        match *e {
            PathEl::MoveTo(a) => {
                out.push(Step::Move(p(a)));
                (from, start) = (a, a);
            }
            PathEl::LineTo(a) => {
                out.push(Step::Line(p(a)));
                from = a;
            }
            PathEl::QuadTo(c, a) => {
                out.push(Step::Curve(p(c), p(a)));
                from = a;
            }
            PathEl::CurveTo(a, b, c) => {
                let whole = kurbo::CubicBez::new(from, a, b, c);
                for (_, _, q) in whole.to_quads(0.5 / scale) {
                    out.push(Step::Curve(p(q.p1), p(q.p2)));
                }
                from = c;
            }
            PathEl::ClosePath => {
                if p(from) != p(start) {
                    out.push(Step::Line(p(start)));
                }
                from = start;
            }
        }
    }
    out
}

impl Figure {
    pub fn read(e: &El) -> Figure {
        let mut f = Figure::default();
        // 样式自己写着编号，不一定从 1 挨着排。
        let mut kinds = [Vec::new(), Vec::new()];
        for s in e.kid("fills").iter().flat_map(|k| k.all("FillStyle")) {
            if let Some(x) = fill(s) {
                f.fills.push(x);
                kinds[0].push(s.at("index").unwrap_or("").to_owned());
            }
        }
        for s in e.kid("strokes").iter().flat_map(|k| k.all("StrokeStyle")) {
            if let Some(x) = line(s) {
                f.lines.push(x);
                kinds[1].push(s.at("index").unwrap_or("").to_owned());
            }
        }
        for s in e.kid("edges").iter().flat_map(|k| k.all("Edge")) {
            let of = |which: usize, k: &str| {
                let want = s.at(k).unwrap_or("0");
                let at = kinds[which].iter().position(|i| i == want);
                at.map_or(0, |i| i + 1)
            };
            let g = Edge {
                left: of(0, "fillStyle0"),
                right: of(0, "fillStyle1"),
                line: of(1, "strokeStyle"),
                steps: steps(s.at("edges").unwrap_or("")),
            };
            if (g.left, g.right, g.line) != (0, 0, 0) && !g.steps.is_empty() {
                f.edges.push(g);
            }
        }
        f
    }

    /// 矩形和椭圆：轮廓（像素）加上里面写着的填充和线条。
    pub fn made(e: &El, path: &BezPath, closed: bool) -> Figure {
        let mut f = Figure {
            fills: (e.kid("fill").and_then(fill).into_iter())
                .filter(|_| closed)
                .collect(),
            lines: e.kid("stroke").and_then(line).into_iter().collect(),
            ..Figure::default()
        };
        f.edges.push(Edge {
            left: 0,
            right: f.fills.len(),
            line: f.lines.len(),
            steps: steps_of(path, 20.0),
        });
        f
    }

    pub fn is_empty(&self) -> bool {
        self.edges.is_empty()
    }

    /// 左、上、右、下（1/20 像素），线宽算在内。
    pub fn bounds(&self) -> Option<[i32; 4]> {
        let mut b = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
        for e in &self.edges {
            let half = e
                .line
                .checked_sub(1)
                .map_or(0, |i| twips(self.lines[i].width) / 2 + 1);
            let mut add = |p: Point| {
                b[0] = b[0].min(p.0 - half);
                b[1] = b[1].min(p.1 - half);
                b[2] = b[2].max(p.0 + half);
                b[3] = b[3].max(p.1 + half);
            };
            for s in &e.steps {
                match *s {
                    Step::Move(a) | Step::Line(a) => add(a),
                    Step::Curve(c, a) => {
                        add(c);
                        add(a);
                    }
                }
            }
        }
        (b[0] <= b[2]).then_some(b)
    }

    /// 线条走的路，一笔一条，给引导层用（像素）。
    pub fn tracks(&self) -> Vec<Vec<(f64, f64)>> {
        let mut out: Vec<Vec<(f64, f64)>> = Vec::new();
        for e in self.edges.iter().filter(|e| e.line > 0) {
            kurbo::flatten(path_of(&e.steps), 2.0, |el| match el {
                PathEl::MoveTo(p) => out.push(vec![(p.x / 20.0, p.y / 20.0)]),
                PathEl::LineTo(p) => {
                    if let Some(l) = out.last_mut() {
                        l.push((p.x / 20.0, p.y / 20.0));
                    }
                }
                _ => {}
            });
        }
        join(out)
    }

    /// DefineShape4 的内容；`picture` 给出图片的编号，没有的画成透明。
    pub fn define(&self, id: u16, picture: &mut dyn FnMut(&str) -> Option<u16>) -> Option<Vec<u8>> {
        let bounds = self.bounds()?;
        let mut b = Bits::default();
        b.bytes(&id.to_le_bytes());
        b.rect(bounds);
        b.rect(bounds);
        let fixed = self.lines.iter().any(|l| l.fixed != (false, false));
        b.put(0, 5);
        b.put(u32::from(self.whole), 1);
        b.put(u32::from(fixed), 1);
        b.put(
            u32::from(self.lines.iter().any(|l| l.fixed == (false, false))),
            1,
        );
        b.whole();
        count(&mut b, self.fills.len());
        for f in &self.fills {
            write_fill(&mut b, f, picture);
        }
        count(&mut b, self.lines.len());
        for l in &self.lines {
            write_line(&mut b, l, picture);
        }
        let mut pen = Pen::new(b, self.fills.len(), self.lines.len());
        for e in &self.edges {
            let dash = (e.line.checked_sub(1)).map_or(&[][..], |i| &self.lines[i].dash);
            if dash.is_empty() {
                pen.edge([e.left, e.right, e.line], &e.steps);
                continue;
            }
            if e.left != 0 || e.right != 0 {
                pen.edge([e.left, e.right, 0], &e.steps);
            }
            let dash: Vec<f64> = dash.iter().map(|d| d * 20.0).collect();
            let cut: BezPath = kurbo::dash(path_of(&e.steps).iter(), 0.0, &dash).collect();
            pen.edge([0, 0, e.line], &steps_of(&cut, 1.0));
        }
        Some(pen.done())
    }
}

/// 头尾相接的接成一条。
fn join(mut all: Vec<Vec<(f64, f64)>>) -> Vec<Vec<(f64, f64)>> {
    all.retain(|l| l.len() > 1);
    let near = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).hypot(a.1 - b.1) < 0.2;
    let mut out: Vec<Vec<(f64, f64)>> = Vec::new();
    while let Some(mut line) = all.pop() {
        loop {
            let (a, z) = (line[0], line[line.len() - 1]);
            if near(a, z) {
                break;
            }
            let ends = |l: &Vec<(f64, f64)>| (l[0], l[l.len() - 1]);
            let next = all.iter().position(|l| {
                let (b, y) = ends(l);
                near(z, b) || near(z, y) || near(a, b) || near(a, y)
            });
            let Some(i) = next else { break };
            let mut l = all.swap_remove(i);
            let (b, y) = ends(&l);
            if near(z, y) || near(a, b) {
                l.reverse();
            }
            if near(z, b) || near(z, y) {
                line.extend(l.into_iter().skip(1));
            } else {
                l.extend(line.into_iter().skip(1));
                line = l;
            }
        }
        out.push(line);
    }
    out
}

/// 样式有几种：255 种以上换长的写法。
fn count(b: &mut Bits, n: usize) {
    if n < 255 {
        b.bytes(&[n as u8]);
    } else {
        b.bytes(&[255]);
        b.bytes(&(n.min(65535) as u16).to_le_bytes());
    }
}

fn write_fill(b: &mut Bits, f: &Fill, picture: &mut dyn FnMut(&str) -> Option<u16>) {
    match f {
        Fill::Solid(c) => {
            b.bytes(&[0]);
            b.bytes(c);
        }
        Fill::Gradient {
            radial,
            focal,
            spread,
            linear,
            matrix,
            stops,
        } => {
            let off = *radial && *focal != 0.0;
            b.bytes(&[match (radial, off) {
                (false, _) => 0x10,
                (true, false) => 0x12,
                (true, true) => 0x13,
            }]);
            b.matrix(*matrix);
            b.put(u32::from(*spread), 2);
            b.put(u32::from(*linear), 2);
            b.put(stops.len() as u32, 4);
            for (at, c) in stops {
                b.bytes(&[*at]);
                b.bytes(c);
            }
            if off {
                b.bytes(&((focal * 256.0) as i16).to_le_bytes());
            }
        }
        Fill::Picture {
            name,
            matrix,
            clipped,
        } => match picture(name) {
            Some(id) => {
                b.bytes(&[0x40 + u8::from(*clipped)]);
                b.bytes(&id.to_le_bytes());
                b.matrix(*matrix);
            }
            None => b.bytes(&[0, 0, 0, 0, 0]),
        },
    }
}

fn write_line(b: &mut Bits, l: &Line, picture: &mut dyn FnMut(&str) -> Option<u16>) {
    b.bytes(&(twips(l.width).clamp(1, 65535) as u16).to_le_bytes());
    let solid = matches!(l.fill, Fill::Solid(_));
    b.put(u32::from(l.cap), 2);
    b.put(u32::from(l.join), 2);
    b.put(u32::from(!solid), 1);
    b.put(u32::from(l.fixed.0), 1);
    b.put(u32::from(l.fixed.1), 1);
    b.put(u32::from(l.hinted), 1);
    b.put(0, 6);
    b.put(u32::from(l.cap), 2);
    if l.join == 2 {
        b.bytes(&((l.miter * 256.0) as u16).to_le_bytes());
    }
    match &l.fill {
        Fill::Solid(c) => b.bytes(c),
        f => write_fill(b, f, picture),
    }
}

/// 边的记录。
struct Pen {
    b: Bits,
    fill_bits: u32,
    line_bits: u32,
    at: Point,
    styles: [usize; 3],
    fresh: bool,
}

/// 一段最长能写多远：18 位带符号的数。
const FAR: i32 = 60_000;

impl Pen {
    fn new(mut b: Bits, fills: usize, lines: usize) -> Pen {
        let bits = |n: usize| usize::BITS - n.leading_zeros();
        let (fill_bits, line_bits) = (bits(fills), bits(lines));
        b.whole();
        b.put(fill_bits, 4);
        b.put(line_bits, 4);
        Pen {
            b,
            fill_bits,
            line_bits,
            at: (0, 0),
            styles: [0; 3],
            fresh: true,
        }
    }

    fn turn(&mut self, to: Option<Point>, styles: [usize; 3]) {
        let new = |i: usize| self.fresh || styles[i] != self.styles[i];
        let (l, r, s) = (
            new(0) && self.fill_bits > 0,
            new(1) && self.fill_bits > 0,
            new(2) && self.line_bits > 0,
        );
        if to.is_none() && !l && !r && !s {
            return;
        }
        let b = &mut self.b;
        b.put(0, 2);
        b.put(u32::from(s), 1);
        b.put(u32::from(r), 1);
        b.put(u32::from(l), 1);
        b.put(u32::from(to.is_some()), 1);
        if let Some(p) = to {
            let n = signed(p.0).max(signed(p.1)).min(31);
            b.put(n, 5);
            b.put_signed(p.0, n);
            b.put_signed(p.1, n);
            self.at = p;
        }
        if l {
            b.put(styles[0] as u32, self.fill_bits);
        }
        if r {
            b.put(styles[1] as u32, self.fill_bits);
        }
        if s {
            b.put(styles[2] as u32, self.line_bits);
        }
        self.styles = styles;
        self.fresh = false;
    }

    fn straight(&mut self, to: Point) {
        let (dx, dy) = (to.0 - self.at.0, to.1 - self.at.1);
        let n = dx.abs().max(dy.abs()) / FAR + 1;
        let from = self.at;
        for i in 1..=n {
            let part =
                |from: i32, d: i32| from + (i64::from(d) * i64::from(i) / i64::from(n)) as i32;
            let p = (part(from.0, dx), part(from.1, dy));
            let (x, y) = (p.0 - self.at.0, p.1 - self.at.1);
            let w = signed(x).max(signed(y)).max(2);
            let b = &mut self.b;
            b.put(0b11, 2);
            b.put(w - 2, 4);
            b.put(1, 1);
            b.put_signed(x, w);
            b.put_signed(y, w);
            self.at = p;
        }
    }

    fn bent(&mut self, c: Point, to: Point) {
        let (a, d) = ((c.0 - self.at.0, c.1 - self.at.1), (to.0 - c.0, to.1 - c.1));
        if [a.0, a.1, d.0, d.1].iter().any(|v| v.abs() > FAR) {
            // 太长的从中间断开。
            let half = |a: Point, b: Point| (a.0.midpoint(b.0), a.1.midpoint(b.1));
            let (l, r) = (half(self.at, c), half(c, to));
            let m = half(l, r);
            self.bent(l, m);
            self.bent(r, to);
            return;
        }
        let w = [a.0, a.1, d.0, d.1]
            .iter()
            .map(|v| signed(*v))
            .max()
            .unwrap_or(2)
            .max(2);
        let b = &mut self.b;
        b.put(0b10, 2);
        b.put(w - 2, 4);
        for v in [a.0, a.1, d.0, d.1] {
            b.put_signed(v, w);
        }
        self.at = to;
    }

    fn edge(&mut self, styles: [usize; 3], steps: &[Step]) {
        let mut moved = false;
        for s in steps {
            if let Step::Move(p) = *s {
                self.turn(Some(p), styles);
                moved = true;
                continue;
            }
            if !moved {
                self.turn(Some(self.at), styles);
                moved = true;
            }
            match *s {
                Step::Line(p) => self.straight(p),
                Step::Curve(c, p) => self.bent(c, p),
                Step::Move(_) => {}
            }
        }
    }

    fn done(mut self) -> Vec<u8> {
        self.b.put(0, 6);
        self.b.whole();
        self.b.out
    }
}

/// 形状渐变里的一圈：起点和一段段的边，变之前和变之后。
#[derive(Clone, Debug, Default)]
pub struct Ring {
    pub start: (Point, Point),
    /// 控制点和终点；`straight` 的没有控制点。
    pub curves: Vec<Bend>,
    pub fills: (Option<usize>, Option<usize>),
    pub lines: (Option<usize>, Option<usize>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bend {
    pub control: (Point, Point),
    pub end: (Point, Point),
    pub straight: bool,
}

fn point(s: Option<&str>) -> Option<Point> {
    let (x, y) = s?.split_once(',')?;
    let of = |s: &str| Some(number(s.trim())?.round().clamp(-1e8, 1e8) as i32);
    Some((of(x)?, of(y)?))
}

/// `<MorphShape>` 里写着的每一圈。
pub fn rings(e: &El) -> Vec<Ring> {
    let mut out = Vec::new();
    for s in e
        .kid("morphSegments")
        .iter()
        .flat_map(|m| m.all("MorphSegment"))
    {
        let (Some(a), Some(b)) = (point(s.at("startPointA")), point(s.at("startPointB"))) else {
            continue;
        };
        let which = |k: &str| s.num(k).filter(|v| *v >= 0.0).map(|v| v as usize);
        let mut last = (a, b);
        let mut curves = Vec::new();
        for c in s.all("MorphCurves") {
            let end = (
                point(c.at("anchorPointA")).unwrap_or(last.0),
                point(c.at("anchorPointB")).unwrap_or(last.1),
            );
            let mid = |a: Point, b: Point| (a.0.midpoint(b.0), a.1.midpoint(b.1));
            curves.push(Bend {
                control: (
                    point(c.at("controlPointA")).unwrap_or(mid(last.0, end.0)),
                    point(c.at("controlPointB")).unwrap_or(mid(last.1, end.1)),
                ),
                end,
                straight: c.flag("isLine") == Some(true),
            });
            last = end;
        }
        out.push(Ring {
            start: (a, b),
            curves,
            fills: (which("fillIndex1"), which("fillIndex2")),
            lines: (which("strokeIndex1"), which("strokeIndex2")),
        });
    }
    out
}

/// 没写怎么变的：两头的边一条对一条时，照着对。
pub fn paired(a: &Figure, b: &Figure) -> Option<Vec<Ring>> {
    let flat = |f: &Figure| {
        let mut out: Vec<(usize, usize, Vec<Step>)> = Vec::new();
        for e in &f.edges {
            // 两边都有填充的边在两圈里各算一次，这里分不清，不硬对。
            if e.left != 0 && e.right != 0 {
                return None;
            }
            out.push((e.left.max(e.right), e.line, e.steps.clone()));
        }
        Some(out)
    };
    let (x, y) = (flat(a)?, flat(b)?);
    if x.len() != y.len() || x.is_empty() {
        return None;
    }
    let mut out: Vec<Ring> = Vec::new();
    for ((f, l, p), (g, m, q)) in x.into_iter().zip(y) {
        if p.len() != q.len() {
            return None;
        }
        let which = |i: usize| i.checked_sub(1);
        let mut last = ((0, 0), (0, 0));
        let mut open = false;
        for (s, t) in p.into_iter().zip(q) {
            let ends = |s: Step| match s {
                Step::Move(a) | Step::Line(a) => (None, a),
                Step::Curve(c, a) => (Some(c), a),
            };
            let ((c, a), (d, b)) = (ends(s), ends(t));
            if matches!(s, Step::Move(_)) != matches!(t, Step::Move(_)) {
                return None;
            }
            if matches!(s, Step::Move(_)) || !open {
                out.push(Ring {
                    start: (a, b),
                    curves: Vec::new(),
                    fills: (which(f), which(g)),
                    lines: (which(l), which(m)),
                });
                open = true;
            } else if let Some(r) = out.last_mut() {
                let mid = |a: Point, b: Point| (a.0.midpoint(b.0), a.1.midpoint(b.1));
                r.curves.push(Bend {
                    control: (c.unwrap_or(mid(last.0, a)), d.unwrap_or(mid(last.1, b))),
                    end: (a, b),
                    straight: c.is_none() && d.is_none(),
                });
            }
            last = (a, b);
        }
    }
    Some(out)
}

/// 两头的填充换成同一种写法，才能从一个变到另一个。
fn matched(a: &Fill, b: &Fill) -> (Fill, Fill) {
    let as_gradient = |c: [u8; 4], like: &Fill| match like {
        Fill::Gradient {
            radial,
            focal,
            spread,
            linear,
            matrix,
            stops,
        } => Fill::Gradient {
            radial: *radial,
            focal: *focal,
            spread: *spread,
            linear: *linear,
            matrix: *matrix,
            stops: stops.iter().map(|s| (s.0, c)).collect(),
        },
        _ => Fill::Solid(c),
    };
    match (a, b) {
        (Fill::Solid(_), Fill::Solid(_)) => (a.clone(), b.clone()),
        (Fill::Solid(c), Fill::Gradient { .. }) => (as_gradient(*c, b), b.clone()),
        (Fill::Gradient { .. }, Fill::Solid(c)) => (a.clone(), as_gradient(*c, a)),
        (
            Fill::Gradient {
                radial, stops: s, ..
            },
            Fill::Gradient {
                radial: r,
                focal,
                spread,
                linear,
                matrix,
                stops: t,
            },
        ) if radial == r => {
            // 停靠点一样多：少的那边重复最后一个。
            let n = s.len().max(t.len());
            let pad = |v: &[(u8, [u8; 4])]| -> Vec<(u8, [u8; 4])> {
                (0..n).map(|i| v[i.min(v.len() - 1)]).collect()
            };
            let mut first = a.clone();
            if let Fill::Gradient { stops, .. } = &mut first {
                *stops = pad(s);
            }
            let last = Fill::Gradient {
                radial: *r,
                focal: *focal,
                spread: *spread,
                linear: *linear,
                matrix: *matrix,
                stops: pad(t),
            };
            (first, last)
        }
        (Fill::Picture { name, .. }, Fill::Picture { name: m, .. }) if name == m => {
            (a.clone(), b.clone())
        }
        _ => (a.clone(), a.clone()),
    }
}

fn write_fills(b: &mut Bits, two: &(Fill, Fill), picture: &mut dyn FnMut(&str) -> Option<u16>) {
    match two {
        (Fill::Solid(x), Fill::Solid(y)) => {
            b.bytes(&[0]);
            b.bytes(x);
            b.bytes(y);
        }
        (
            Fill::Gradient {
                radial,
                matrix: m,
                stops: s,
                ..
            },
            Fill::Gradient {
                matrix: n,
                stops: t,
                ..
            },
        ) => {
            b.bytes(&[if *radial { 0x12 } else { 0x10 }]);
            b.matrix(*m);
            b.matrix(*n);
            b.bytes(&[s.len() as u8]);
            for (x, y) in s.iter().zip(t) {
                b.bytes(&[x.0]);
                b.bytes(&x.1);
                b.bytes(&[y.0]);
                b.bytes(&y.1);
            }
        }
        (
            Fill::Picture {
                name,
                matrix: m,
                clipped,
            },
            Fill::Picture { matrix: n, .. },
        ) if let Some(id) = picture(name) => {
            b.bytes(&[0x40 + u8::from(*clipped)]);
            b.bytes(&id.to_le_bytes());
            b.matrix(*m);
            b.matrix(*n);
        }
        _ => b.bytes(&[0; 9]),
    }
}

/// DefineMorphShape2 的内容：从 `a` 变到 `b`。
pub fn morph(
    id: u16,
    (a, b): (&Figure, &Figure),
    rings: &[Ring],
    picture: &mut dyn FnMut(&str) -> Option<u16>,
) -> Option<Vec<u8>> {
    let mut fills: Vec<(Fill, Fill)> = Vec::new();
    let mut lines: Vec<(Line, Line)> = Vec::new();
    let mut parts = Vec::new();
    for r in rings.iter().filter(|r| !r.curves.is_empty()) {
        let fill = |i: Option<usize>, f: &Figure| f.fills.get(i?).cloned();
        let line = |i: Option<usize>, f: &Figure| f.lines.get(i?).cloned();
        let none = Fill::Solid([0; 4]);
        let two = match (fill(r.fills.0, a), fill(r.fills.1, b)) {
            (None, None) => None,
            (x, y) => Some(matched(&x.unwrap_or(none.clone()), &y.unwrap_or(none))),
        };
        let edge = match (line(r.lines.0, a), line(r.lines.1, b)) {
            (None, None) => None,
            (Some(x), None) | (None, Some(x)) => Some((x.clone(), x)),
            (Some(x), Some(y)) => Some((x, y)),
        };
        let mut at = |two: Option<(Fill, Fill)>| {
            two.map_or(0, |t| {
                fills.iter().position(|f| *f == t).unwrap_or_else(|| {
                    fills.push(t);
                    fills.len() - 1
                }) + 1
            })
        };
        let f = at(two);
        let l = edge.map_or(0, |t| {
            lines.iter().position(|l| *l == t).unwrap_or_else(|| {
                lines.push(t);
                lines.len() - 1
            }) + 1
        });
        parts.push((f, l, r));
    }
    if parts.is_empty() || fills.len() > 250 || lines.len() > 250 {
        return None;
    }
    let mut out = Bits::default();
    out.bytes(&id.to_le_bytes());
    let box_of = |f: &Figure| f.bounds().unwrap_or([0; 4]);
    for f in [a, b, a, b] {
        out.rect(box_of(f));
    }
    let fixed = lines.iter().any(|l| l.0.fixed != (false, false));
    out.bytes(&[u8::from(fixed) << 1 | u8::from(!fixed && !lines.is_empty())]);
    let mut body = Bits::default();
    count(&mut body, fills.len());
    for f in &fills {
        write_fills(&mut body, f, picture);
    }
    count(&mut body, lines.len());
    for (x, y) in &lines {
        for l in [x, y] {
            body.bytes(&(twips(l.width).clamp(1, 65535) as u16).to_le_bytes());
        }
        let two = matched(&x.fill, &y.fill);
        let solid = matches!(two, (Fill::Solid(_), Fill::Solid(_)));
        body.put(u32::from(x.cap), 2);
        body.put(u32::from(x.join), 2);
        body.put(u32::from(!solid), 1);
        body.put(u32::from(x.fixed.0), 1);
        body.put(u32::from(x.fixed.1), 1);
        body.put(u32::from(x.hinted), 1);
        body.put(0, 6);
        body.put(u32::from(x.cap), 2);
        if x.join == 2 {
            body.bytes(&((x.miter * 256.0) as u16).to_le_bytes());
        }
        match &two {
            (Fill::Solid(c), Fill::Solid(d)) => {
                body.bytes(c);
                body.bytes(d);
            }
            _ => write_fills(&mut body, &two, picture),
        }
    }
    let draw = |pen: &mut Pen, last: bool| {
        for (f, l, r) in &parts {
            let of = |p: (Point, Point)| if last { p.1 } else { p.0 };
            let styles = if last { [0; 3] } else { [0, *f, *l] };
            pen.fresh &= !last;
            pen.turn(Some(of(r.start)), styles);
            for c in &r.curves {
                if c.straight {
                    pen.short(of(c.end));
                } else {
                    pen.curve(of(c.control), of(c.end));
                }
            }
        }
    };
    let mut start = Pen::new(body, fills.len(), lines.len());
    draw(&mut start, false);
    let start = start.done();
    let mut end = Pen::new(Bits::default(), 0, 0);
    draw(&mut end, true);
    // 终点的边从哪里开始：从这个数后面数起。
    out.bytes(&(start.len() as u32).to_le_bytes());
    out.bytes(&start);
    out.bytes(&end.done());
    Some(out.out)
}

impl Pen {
    /// 变形的两头要一段对一段，太长也不能断开，只好截住。
    fn short(&mut self, to: Point) {
        let near = |from: i32, to: i32| to.clamp(from - 2 * FAR, from + 2 * FAR);
        let p = (near(self.at.0, to.0), near(self.at.1, to.1));
        let (x, y) = (p.0 - self.at.0, p.1 - self.at.1);
        let w = signed(x).max(signed(y)).clamp(2, 17);
        let b = &mut self.b;
        b.put(0b11, 2);
        b.put(w - 2, 4);
        b.put(1, 1);
        b.put_signed(x.clamp(-FAR, FAR), w);
        b.put_signed(y.clamp(-FAR, FAR), w);
        self.at = (
            self.at.0 + x.clamp(-FAR, FAR),
            self.at.1 + y.clamp(-FAR, FAR),
        );
    }

    fn curve(&mut self, c: Point, to: Point) {
        let cut = |v: i32| v.clamp(-FAR, FAR);
        let a = (cut(c.0 - self.at.0), cut(c.1 - self.at.1));
        let c = (self.at.0 + a.0, self.at.1 + a.1);
        let d = (cut(to.0 - c.0), cut(to.1 - c.1));
        self.bent(c, (c.0 + d.0, c.1 + d.1));
    }
}

/// 先过矩阵 `m` 的形状。
pub fn turned(f: &Figure, m: Matrix) -> Figure {
    if m == PLAIN {
        return f.clone();
    }
    let p = |p: Point| {
        let (x, y) = moved(m, (f64::from(p.0) / 20.0, f64::from(p.1) / 20.0));
        (twips(x), twips(y))
    };
    let fill = |f: &Fill| match f.clone() {
        Fill::Gradient {
            radial,
            focal,
            spread,
            linear,
            matrix,
            stops,
        } => Fill::Gradient {
            radial,
            focal,
            spread,
            linear,
            matrix: super::swf::after(m, matrix),
            stops,
        },
        Fill::Picture {
            name,
            matrix,
            clipped,
        } => Fill::Picture {
            name,
            matrix: super::swf::after(m, matrix),
            clipped,
        },
        f => f,
    };
    Figure {
        fills: f.fills.iter().map(fill).collect(),
        lines: (f.lines.iter())
            .map(|l| Line {
                fill: fill(&l.fill),
                ..l.clone()
            })
            .collect(),
        edges: (f.edges.iter())
            .map(|e| Edge {
                steps: (e.steps.iter())
                    .map(|s| match *s {
                        Step::Move(a) => Step::Move(p(a)),
                        Step::Line(a) => Step::Line(p(a)),
                        Step::Curve(c, a) => Step::Curve(p(c), p(a)),
                    })
                    .collect(),
                ..e.clone()
            })
            .collect(),
        whole: f.whole,
    }
}
