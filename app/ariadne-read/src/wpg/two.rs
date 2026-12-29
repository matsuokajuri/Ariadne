//! 第二版的 WPG：WordPerfect 6 以后和 Presentations 用的。坐标有 16 位和 32 位两种，
//! 每个形状前面有一段说明，里面可以写变换矩阵。

use std::fmt::Write;

use super::{
    Art, Canvas, Pen, Point, Rgb, css, fits, i2, i4, indexed, le2, le4, n, palette, polyline, u1,
    varied,
};
use crate::office::draw::picture_url;
use crate::office::prose::wp;
use crate::pixels::Rgba;

/// 每种虚线：画多长、空多长，218 是 3.6 磅。
const DASHES: [&[f64]; 16] = [
    &[],
    &[218.0, 73.0],
    &[145.0, 73.0],
    &[73.0, 73.0],
    &[36.0, 36.0],
    &[18.0, 18.0],
    &[18.0, 55.0],
    &[18.0, 55.0, 18.0, 55.0, 18.0, 127.0],
    &[164.0, 55.0, 18.0, 55.0],
    &[145.0, 36.0, 18.0, 36.0, 18.0, 36.0],
    &[91.0, 55.0, 91.0, 55.0, 18.0, 55.0],
    &[91.0, 36.0, 91.0, 36.0, 18.0, 36.0, 18.0, 36.0],
    &[182.0, 73.0, 73.0, 73.0],
    &[182.0, 36.0, 55.0, 36.0, 55.0, 36.0],
    &[255.0, 73.0, 266.0, 73.0, 73.0, 73.0],
    &[273.0, 36.0, 273.0, 36.0, 55.0, 36.0, 55.0, 36.0],
];

/// 顺着读的数；越界的当作 0。
struct Reader<'a> {
    b: &'a [u8],
    at: usize,
    /// 坐标是 32 位的。
    wide: bool,
}

impl Reader<'_> {
    fn u1(&mut self) -> usize {
        self.at += 1;
        u1(self.b, self.at - 1)
    }
    fn u2(&mut self) -> usize {
        self.at += 2;
        le2(self.b, self.at - 2)
    }
    fn u4(&mut self) -> usize {
        self.at += 4;
        le4(self.b, self.at - 4)
    }
    fn i4(&mut self) -> f64 {
        self.at += 4;
        i4(self.b, self.at - 4)
    }
    /// 一个坐标。
    fn xy(&mut self) -> f64 {
        if self.wide {
            self.i4() / 65536.0
        } else {
            self.at += 2;
            i2(self.b, self.at - 2)
        }
    }
    fn left(&self) -> usize {
        self.b.len().saturating_sub(self.at)
    }
    /// 还能放下几个 `each` 个坐标的东西。
    fn count(&mut self, each: usize) -> usize {
        let k = self.u2();
        k.min(self.left() / each / if self.wide { 4 } else { 2 })
    }
    /// 颜色和不透明度。
    fn color(&mut self, deep: bool) -> (Rgb, f64) {
        let v = [0; 4].map(|_| if deep { self.u2() >> 8 } else { self.u1() } as u8);
        ([v[0], v[1], v[2]], 1.0 - f64::from(v[3]) / 255.0)
    }
}

/// 形状前面的说明。
#[derive(Clone)]
struct Trait {
    winding: bool,
    filled: bool,
    closed: bool,
    framed: bool,
    /// 先横后竖：a b c d e f。
    turn: [f64; 6],
}

const SAME: [f64; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

fn traits(r: &mut Reader<'_>) -> Trait {
    let f = r.u2();
    let has = |bit: usize| f & bit != 0;
    if has(0x80) {
        r.u4();
    }
    if has(0x20) && r.u2() & 0x8000 != 0 {
        r.u2();
    }
    if has(0x10) {
        r.u4();
    }
    let mut m = SAME;
    if has(0x18) {
        (m[0], m[3]) = (r.i4() / 65536.0, r.i4() / 65536.0);
    }
    if has(0x14) {
        (m[2], m[1]) = (r.i4() / 65536.0, r.i4() / 65536.0);
    }
    if has(2) {
        r.u2();
        m[4] = r.i4();
        r.u2();
        m[5] = r.i4();
    }
    if has(1) {
        r.u4();
        r.u4();
    }
    Trait {
        winding: has(0x1000),
        filled: has(0x2000),
        closed: has(0x4000),
        framed: has(0x8000),
        turn: m,
    }
}

/// 图上的坐标换成画布上的。
#[derive(Clone, Copy)]
struct Frame {
    x: f64,
    y: f64,
    h: f64,
    /// 一个单位是多少个 1/1200 英寸。
    k: (f64, f64),
}

impl Frame {
    fn at(&self, m: &[f64; 6], (x, y): Point) -> Point {
        let (x, y) = (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]);
        ((x - self.x) * self.k.0, (self.h - (y - self.y)) * self.k.1)
    }

    fn area(&self, m: &[f64; 6], a: Point, b: Point) -> [f64; 4] {
        let (a, b) = (self.at(m, a), self.at(m, b));
        [
            a.0.min(b.0),
            a.1.min(b.1),
            (a.0 - b.0).abs(),
            (a.1 - b.1).abs(),
        ]
    }
}

/// 文字往哪儿写。
enum Words {
    Line(Point, usize, f64),
    Block([f64; 4]),
}

/// 几条线合成的一个形状，还差几条记录。
struct Whole {
    look: Trait,
    path: String,
}

struct Two {
    c: Canvas,
    f: Frame,
    wide: bool,
    pen: Pen,
    dashes: Vec<Vec<f64>>,
    colors: Vec<Rgb>,
    /// 渐变的角度和参考点（百分比）。
    slope: (f64, f64),
    words: Option<Words>,
    /// 位图摆在哪儿，左右、上下要不要翻过来。
    area: Option<([f64; 4], [bool; 2])>,
    capsule: Option<[f64; 4]>,
    /// 套着的记录：各还剩几条。
    nest: Vec<(usize, Option<Whole>)>,
    fades: usize,
}

pub fn read(b: &[u8]) -> Option<Art> {
    let mut at = 0;
    let mut art: Option<Two> = None;
    while at + 4 <= b.len() {
        let kind = b[at + 1];
        if kind == 0 || kind > 0x3F {
            break;
        }
        let (more, used) = varied(b, at + 2);
        let (size, used2) = varied(b, at + 2 + used);
        let from = at + 2 + used + used2;
        let d = &b[from.min(b.len())..(from + size).min(b.len())];
        at = from + size;
        if kind == 1 {
            if art.is_some() {
                break;
            }
            art = Some(start(d)?);
            continue;
        }
        let Some(a) = &mut art else { continue };
        if kind == 2 {
            break;
        }
        if let Some(top) = a.nest.last_mut() {
            top.0 = top.0.saturating_sub(1);
        }
        let whole = a.record(kind, d);
        if more > 0 {
            a.nest.push((more, whole));
        }
        while a.nest.last().is_some_and(|t| t.0 == 0) {
            if let Some((_, Some(w))) = a.nest.pop() {
                a.close(&w);
            }
        }
    }
    let mut a = art?;
    while let Some((_, w)) = a.nest.pop() {
        if let Some(w) = w {
            a.close(&w);
        }
    }
    a.c.finish()
}

fn start(d: &[u8]) -> Option<Two> {
    let (mut kx, mut ky) = (le2(d, 0) as f64, le2(d, 2) as f64);
    if kx == 0.0 || ky == 0.0 {
        (kx, ky) = (1200.0, 1200.0);
    }
    let wide = match d.get(4)? {
        0 => false,
        1 => true,
        _ => return None,
    };
    let mut r = Reader {
        b: d,
        at: if wide { 21 } else { 13 },
        wide,
    };
    let [x1, y1, x2, y2] = [0; 4].map(|_| r.xy());
    let (w, h) = ((x2 - x1).abs(), (y2 - y1).abs());
    let k = (1200.0 / kx, 1200.0 / ky);
    Some(Two {
        c: Canvas::new(w * k.0, h * k.1)?,
        f: Frame {
            x: x1.min(x2),
            y: y1.min(y2),
            h,
            k,
        },
        wide,
        pen: Pen::default(),
        dashes: DASHES
            .iter()
            .map(|d| d.iter().map(|v| v * 60.0 / 218.0).collect())
            .collect(),
        colors: palette(&super::palette::TWO),
        slope: (0.0, 100.0),
        words: None,
        area: None,
        capsule: None,
        nest: Vec::new(),
        fades: 0,
    })
}

impl Two {
    /// 画完一个形状：在合成的形状里面，就接到它的路径上。
    fn draw(&mut self, d: &str, t: &Trait) {
        if let Some((_, Some(w))) = self.nest.last_mut() {
            // 接着上一段画的连成一条线，另起的先把上一段合上。
            let from = d.get(1..).unwrap_or_default();
            let from = from.split(['L', 'C', 'Z']).next().unwrap_or_default();
            let end = w.path.trim_end();
            let goes_on = !from.is_empty()
                && end
                    .strip_suffix(from.trim())
                    .is_some_and(|s| !s.ends_with(|c: char| c.is_ascii_digit() || c == '-'));
            if goes_on {
                w.path.push('L');
                w.path += &d[1..];
                return;
            }
            if w.look.closed && !end.is_empty() && !end.ends_with('Z') {
                w.path.push('Z');
            }
            w.path += d;
            return;
        }
        let style = Canvas::style(&self.pen, t.framed, t.filled, t.winding);
        self.c.path(d, &style);
    }

    fn close(&mut self, w: &Whole) {
        let mut d = w.path.clone();
        if w.look.closed && !d.is_empty() && !d.ends_with('Z') {
            d.push('Z');
        }
        let style = Canvas::style(&self.pen, w.look.framed, w.look.filled, w.look.winding);
        self.c.path(&d, &style);
    }

    /// 形状里面的颜色、线条是给别的用的，不管。
    fn inside(&self) -> bool {
        matches!(self.nest.last(), Some((_, Some(_))))
    }

    fn record(&mut self, kind: u8, d: &[u8]) -> Option<Whole> {
        let mut r = Reader {
            b: d,
            at: 0,
            wide: self.wide,
        };
        let f = self.f;
        match kind {
            0x08 => {
                let i = r.u2();
                let n = r.count(2) * 2;
                let list = (0..n)
                    .map(|_| if self.wide { r.i4() / 65536.0 } else { r.u2() as f64 } * 60.0 / 218.0)
                    .collect();
                if i < 4096 {
                    if self.dashes.len() <= i {
                        self.dashes.resize(i + 1, Vec::new());
                    }
                    self.dashes[i] = list;
                }
            }
            0x0C | 0x0D => {
                let (from, n) = (r.u2(), r.u2().min(256));
                for i in from..from + n {
                    if r.left() == 0 {
                        break;
                    }
                    let c = r.color(kind == 0x0D).0;
                    if let Some(to) = self.colors.get_mut(i) {
                        *to = c;
                    }
                }
            }
            0x0E => {
                let (area, flip) = self.area.take()?;
                match bitmap(d, &self.colors) {
                    Some(p) => {
                        let [x, y, w, h] = area;
                        let mut more = String::new();
                        if flip != [false; 2] {
                            let one = |on: bool, from: f64, size: f64| {
                                if on {
                                    (2.0 * from + size, -1)
                                } else {
                                    (0.0, 1)
                                }
                            };
                            let (a, b) = (one(flip[0], x, w), one(flip[1], y, h));
                            let _ = write!(
                                more,
                                " transform=\"translate({} {}) scale({} {})\"",
                                n(a.0),
                                n(b.0),
                                a.1,
                                b.1
                            );
                        }
                        self.c.pixels(&p, area, &more);
                    }
                    None => self.c.lost = true,
                }
            }
            0x0F => self.text(d),
            0x12 => {
                let skip = 2 + r.u2();
                let area = self.capsule.take()?;
                let b = d.get(skip..).unwrap_or_default();
                match picture_url(b) {
                    Some(url) => self.c.image(&url, area, ""),
                    None => self.c.lost = true,
                }
            }
            0x15 | 0x16 => {
                let t = traits(&mut r);
                let count = r.count(2);
                let list: Vec<Point> = (0..count)
                    .map(|_| f.at(&t.turn, (r.xy(), r.xy())))
                    .collect();
                self.draw(&polyline(&list, t.closed && !self.inside()), &t);
            }
            0x17 => {
                let t = traits(&mut r);
                let mut p = String::new();
                let mut last: Option<Point> = None;
                for _ in 0..r.count(6) {
                    let [a, b, c] = [0; 3].map(|_| f.at(&t.turn, (r.xy(), r.xy())));
                    match last {
                        None => {
                            let _ = write!(p, "M{} {}", n(b.0), n(b.1));
                        }
                        Some(o) => {
                            let v = [o.0, o.1, a.0, a.1, b.0, b.1].map(|v| n(v).to_string());
                            let _ = write!(p, "C{}", v.join(" "));
                        }
                    }
                    last = Some(c);
                }
                if t.closed && !p.is_empty() && !self.inside() {
                    p.push('Z');
                }
                self.draw(&p, &t);
            }
            0x18 => {
                let t = traits(&mut r);
                let [x1, y1, x2, y2, rx, ry] = [0; 6].map(|_| r.xy());
                self.draw(&rounded(f, &t.turn, [x1, y1, x2, y2], (rx, ry)), &t);
            }
            0x19 => {
                let t = traits(&mut r);
                let v = [0; 8].map(|_| r.xy());
                self.draw(&arc(f, &t.turn, v, t.closed), &t);
            }
            0x1A => {
                return Some(Whole {
                    look: traits(&mut r),
                    path: String::new(),
                });
            }
            0x1B => {
                let t = traits(&mut r);
                let (a, b) = ((r.xy(), r.xy()), (r.xy(), r.xy()));
                let mut m = t.turn;
                let flip = [m[0] < 0.0, m[3] < 0.0];
                if m[1] == 0.0 && m[2] == 0.0 {
                    (m[0], m[3]) = (m[0].abs(), m[3].abs());
                }
                self.area = Some((f.area(&m, a, b), flip));
            }
            0x1C => {
                let t = traits(&mut r);
                r.u2();
                let at = f.at(&t.turn, (r.xy(), r.xy()));
                let align = r.u1();
                r.u1();
                self.words = Some(Words::Line(at, align, r.i4() / 65536.0));
            }
            0x1D => {
                let t = traits(&mut r);
                let (a, b) = ((r.xy(), r.xy()), (r.xy(), r.xy()));
                self.words = Some(Words::Block(f.area(&t.turn, a, b)));
            }
            0x1E => {
                self.words = None;
                self.c.lost = true;
            }
            0x1F => self.c.lost = true,
            0x21 => {
                let t = traits(&mut r);
                let (a, b) = ((r.xy(), r.xy()), (r.xy(), r.xy()));
                self.capsule = Some(f.area(&t.turn, a, b));
            }
            0x25 | 0x26 if !self.inside() => {
                let (c, k) = r.color(kind == 0x26 && self.wide);
                (self.pen.line, self.pen.clear[0]) = (Some(c), k);
            }
            0x29 => self.pen.dash = self.dashes.get(r.u2()).cloned().unwrap_or_default(),
            0x2B => self.pen.width = r.u2() as f64 * f.k.0,
            0x2C => self.pen.width = r.u4() as f64 / 256.0 * f.k.0,
            0x2F | 0x30 => {
                let (a, b) = (r.u2() as f64, r.u2() as f64);
                let (frac, whole) = if kind == 0x2F { (a, b) } else { (b, a) };
                r.u2();
                self.slope = (whole + frac / 65536.0, r.u2() as f64 * 100.0 / 65536.0);
            }
            0x31 | 0x32 if !self.inside() => self.brush(&mut r, kind == 0x32 && self.wide),
            _ => {}
        }
        None
    }

    fn brush(&mut self, r: &mut Reader<'_>, deep: bool) {
        let kind = r.u1();
        if kind == 0 {
            let (c, k) = r.color(deep);
            (self.pen.fill, self.pen.clear[1]) = (css(c), k);
            return;
        }
        let count = r.u2().min(r.left() / if deep { 8 } else { 4 }).min(256);
        let colors: Vec<(Rgb, f64)> = (0..count).map(|_| r.color(deep)).collect();
        let Some(first) = colors.first() else {
            return;
        };
        if count == 1 {
            (self.pen.fill, self.pen.clear[1]) = (css(first.0), first.1);
            return;
        }
        self.fades += 1;
        let id = format!("f{}", self.fades);
        let last = (count - 1) as f64;
        let mut stops = String::new();
        // 颜色是倒着排的：最后一种在开头。
        for (i, c) in colors.iter().rev().enumerate() {
            let _ = write!(
                stops,
                "<stop offset=\"{}\" stop-color=\"{}\" stop-opacity=\"{}\"/>",
                n(i as f64 / last),
                css(c.0),
                n(c.1)
            );
        }
        let _ = if kind == 1 {
            write!(
                self.c.out,
                "<linearGradient id=\"{id}\" gradientTransform=\"rotate({} 0.5 0.5)\" x1=\"0.5\" y1=\"0\" x2=\"0.5\" y2=\"1\">{stops}</linearGradient>",
                n(-self.slope.0)
            )
        } else {
            write!(
                self.c.out,
                "<radialGradient id=\"{id}\">{stops}</radialGradient>"
            )
        };
        self.pen.fill = format!("url(#{id})");
        self.pen.clear[1] = 1.0;
    }

    /// 文字是一小段 WordPerfect 的正文。
    fn text(&mut self, d: &[u8]) {
        let Some(place) = self.words.take() else {
            return;
        };
        let lines = wp::plain(d);
        let (x, mut y, align, turn, block) = match place {
            Words::Line((x, y), align, turn) => (x, y, align, turn, false),
            Words::Block([x, y, _, _]) => (x, y, 0, 0.0, true),
        };
        let from = (x, y);
        for line in lines {
            let size = line.iter().map(|s| s.size).fold(0.0, f64::max).max(1.0) / 0.06;
            if block {
                y += size * 0.9;
            }
            let mut inner = String::new();
            for s in &line {
                let mut m = format!(" font-size=\"{}\"", n(s.size / 0.06));
                if s.bold {
                    m.push_str(" font-weight=\"bold\"");
                }
                if s.italic {
                    m.push_str(" font-style=\"italic\"");
                }
                if s.under {
                    m.push_str(" text-decoration=\"underline\"");
                }
                if let Some(c) = s.color {
                    let _ = write!(m, " fill=\"{}\"", css(c));
                }
                if !s.font.is_empty() {
                    let _ = write!(m, " font-family=\"{}\"", super::escape(&s.font));
                }
                let _ = write!(inner, "<tspan{m}>{}</tspan>", super::escape(&s.text));
            }
            let anchor = ["start", "middle", "end"].get(align).unwrap_or(&"start");
            let mut more = format!(" text-anchor=\"{anchor}\"");
            if turn != 0.0 {
                let _ = write!(
                    more,
                    " transform=\"rotate({} {} {})\"",
                    n(-turn),
                    n(from.0),
                    n(from.1)
                );
            }
            if !inner.is_empty() {
                let _ = write!(
                    self.c.out,
                    "<text x=\"{}\" y=\"{}\" xml:space=\"preserve\"{more}>{inner}</text>",
                    n(x),
                    n(y)
                );
                self.c.marks += 1;
            }
            y += size * if block { 0.3 } else { 1.2 };
        }
    }
}

/// 圆弧离圆心多远处放控制点，四分之一圆用。
const ROUND: f64 = 0.552_284_749_8;

/// 矩形，四个角可以是圆的。
fn rounded(f: Frame, m: &[f64; 6], [x1, y1, x2, y2]: [f64; 4], (rx, ry): Point) -> String {
    let (l, r, b, t) = (x1.min(x2), x1.max(x2), y1.min(y2), y1.max(y2));
    let (rx, ry) = (rx.abs().min((r - l) / 2.0), ry.abs().min((t - b) / 2.0));
    if rx <= 0.0 || ry <= 0.0 {
        let list = [(l, b), (r, b), (r, t), (l, t)].map(|p| f.at(m, p));
        return polyline(&list, true);
    }
    let (kx, ky) = (rx * (1.0 - ROUND), ry * (1.0 - ROUND));
    let mut d = String::new();
    let mut go = |c: char, list: &[Point]| {
        d.push(c);
        for p in list {
            let (x, y) = f.at(m, *p);
            let _ = write!(d, "{} {} ", n(x), n(y));
        }
    };
    go('M', &[(l + rx, b)]);
    go('L', &[(r - rx, b)]);
    go('C', &[(r - kx, b), (r, b + ky), (r, b + ry)]);
    go('L', &[(r, t - ry)]);
    go('C', &[(r, t - ky), (r - kx, t), (r - rx, t)]);
    go('L', &[(l + rx, t)]);
    go('C', &[(l + kx, t), (l, t - ky), (l, t - ry)]);
    go('L', &[(l, b + ry)]);
    go('C', &[(l, b + ky), (l + kx, b), (l + rx, b)]);
    d + "Z"
}

/// 椭圆的一段：圆心、两个半径、起点和终点离圆心多远。起点就是终点的是整个椭圆。
fn arc(f: Frame, m: &[f64; 6], v: [f64; 8], closed: bool) -> String {
    let [cx, cy, rx, ry, ix, iy, ex, ey] = v;
    let (rx, ry) = (rx.abs().max(1e-6), ry.abs().max(1e-6));
    let whole = (ix, iy) == (ex, ey);
    let from = (iy / ry).atan2(ix / rx);
    let mut sweep = (ey / ry).atan2(ex / rx) - from;
    if whole {
        sweep = std::f64::consts::TAU;
    } else if sweep <= 0.0 {
        sweep += std::f64::consts::TAU;
    }
    // 分成不超过四分之一圆的几段曲线，变换过的也画得对。
    let k = (sweep / std::f64::consts::FRAC_PI_2).ceil().max(1.0);
    let step = sweep / k;
    let h = 4.0 / 3.0 * (step / 4.0).tan();
    let on = |a: f64| (cx + rx * a.cos(), cy + ry * a.sin());
    let mut d = String::new();
    let p = f.at(m, on(from));
    let _ = write!(d, "M{} {}", n(p.0), n(p.1));
    for i in 0..k as usize {
        let (a, b) = (from + step * i as f64, from + step * (i + 1) as f64);
        let (p, q) = (on(a), on(b));
        let list = [
            (p.0 - rx * a.sin() * h, p.1 + ry * a.cos() * h),
            (q.0 + rx * b.sin() * h, q.1 - ry * b.cos() * h),
            q,
        ];
        d.push('C');
        for p in list {
            let (x, y) = f.at(m, p);
            let _ = write!(d, "{} {} ", n(x), n(y));
        }
    }
    if whole || closed {
        d.push('Z');
    }
    d
}

fn bitmap(d: &[u8], colors: &[Rgb]) -> Option<Rgba> {
    let (w, h, kind) = (le2(d, 0), le2(d, 2), u1(d, 4));
    if !fits(w, h) {
        return None;
    }
    let step = match kind {
        1 => w.div_ceil(8),
        2 => w.div_ceil(4),
        3 => w.div_ceil(2),
        4 | 12 => w,
        5..=7 => w * 2,
        8 => w * 3,
        9 => w * 4,
        _ => return None,
    };
    let raw = d.get(6..)?;
    let own;
    let b = match u1(d, 5) {
        0 => raw,
        1 => {
            own = unpack(raw, w, step, step * h);
            &own
        }
        _ => return None,
    };
    if let 1..=4 = kind {
        return indexed(b, w, h, 1 << (kind - 1), colors);
    }
    let mut data = Vec::with_capacity(w * h * 4);
    let each = step / w;
    for i in 0..w * h {
        let v = |k: usize| u1(b, i * each + k) as u8;
        let two = u32::from(v(0)) | u32::from(v(1)) << 8;
        let part = |shift: u32, bits: u32| {
            let most = (1 << bits) - 1;
            ((two >> shift & most) * 255 / most) as u8
        };
        data.extend(match kind {
            5 => [v(1), v(1), v(1), 0xFF],
            6 => [part(10, 5), part(5, 5), part(0, 5), 0xFF],
            7 => [part(0, 4), part(4, 4), part(8, 4), 0xFF],
            8 => [v(0), v(1), v(2), 0xFF],
            9 => [v(0), v(1), v(2), 0xFF],
            _ => [v(0), v(0), v(0), 0xFF],
        });
    }
    Some(Rgba {
        w: w as u32,
        h: h as u32,
        data,
    })
}

/// 压缩过的点：`w` 是一行几个点，`step` 是一行几个字节，一共 `most` 个字节。
pub fn unpack(b: &[u8], w: usize, step: usize, most: usize) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    let mut it = b.iter().copied();
    let mut line = step;
    let mut last = vec![0u8];
    // 到这儿的一行还要和上一行异或。
    let mut mix: Option<usize> = None;
    while out.len() < most {
        let Some(c) = it.next() else { break };
        match c {
            0x7D => {
                let k = usize::from(it.next().unwrap_or(1)).max(1);
                last = vec![0; k];
                line = k * w;
            }
            0x7E => mix = Some(out.len() + line),
            0x7F | 0xFF => {
                let k = (usize::from(it.next().unwrap_or(0)) + 1) * last.len();
                out.extend(std::iter::repeat_n(if c == 0x7F { 0 } else { 0xFF }, k));
            }
            0xFD => {
                for _ in 0..=it.next().unwrap_or(0) {
                    out.extend(&last);
                }
            }
            0xFE => {
                let k = it.next().unwrap_or(0);
                if out.len() < line {
                    break;
                }
                for _ in 0..=k {
                    out.extend_from_within(out.len() - line..);
                }
            }
            0x80..=0xFC => {
                for v in &mut last {
                    *v = it.next().unwrap_or(0);
                }
                for _ in 0..=c & 0x7F {
                    out.extend(&last);
                }
            }
            _ => {
                let k = (usize::from(c) + 1) * last.len();
                out.extend(it.by_ref().take(k));
            }
        }
        if let Some(to) = mix.filter(|to| out.len() >= *to) {
            mix = None;
            if to >= 2 * line {
                for i in to - line..to {
                    out[i] ^= out[i - line];
                }
            }
        }
    }
    out.resize(most, 0);
    out
}
