//! 一个东西的形状：矩形、椭圆、曲线、多边形、图片和文字框，都在它自己的坐标里，往上是正的。

use std::f64::consts::TAU;

use specular_drawpage::kurbo::{Affine, Arc, BezPath, PathEl, Point, Rect, Shape as _, Vec2};

use super::chunks::Bytes;

/// 四分之一圆用一段曲线画，控制点在哪儿。
const BOW: f64 = 0.552_284_75;
/// 一个形状最多多少个点。
const MOST: usize = 4_000_000;

#[derive(Clone, Debug)]
pub enum Shape {
    Path(BezPath),
    /// 图片：编号、多大一块、只露出哪一部分。
    Picture(u32, Rect, Option<BezPath>),
    /// 美术字。早先的一种，字就写在这里。
    Words(Vec<u8>),
    /// 段落文字的框，左上角是原点。
    Frame([f64; 2]),
    /// 嵌着别的程序做的东西。
    Embedded,
}

/// 点和每个点的用处，换成路径。
pub fn curve(dots: &[[f64; 2]], kinds: &[u8]) -> BezPath {
    let mut p = BezPath::new();
    let mut held: Vec<Point> = Vec::new();
    for (d, k) in dots.iter().zip(kinds) {
        let at = Point::new(d[0], d[1]);
        let begun = !p.elements().is_empty();
        match k & 0xC0 {
            0x40 if begun => {
                held.clear();
                p.line_to(at);
            }
            0x80 if begun => {
                match held[..] {
                    [.., a, b] => p.curve_to(a, b, at),
                    [a] => p.quad_to(a, at),
                    [] => p.line_to(at),
                }
                held.clear();
            }
            0xC0 => held.push(at),
            _ => {
                held.clear();
                p.move_to(at);
            }
        }
        if k & 8 != 0 && k & 0xC0 != 0xC0 {
            p.close_path();
        }
    }
    p
}

/// 一串点：先是个数，再是位置，最后是用处。
fn dots(r: &mut Bytes, n: usize) -> Option<BezPath> {
    if n > MOST {
        return None;
    }
    let mut at = Vec::with_capacity(n);
    for _ in 0..n {
        at.push([r.coord()?, r.coord()?]);
    }
    Some(curve(&at, r.take(n)?))
}

fn counted(r: &mut Bytes) -> Option<BezPath> {
    let n = usize::from(r.u16()?);
    r.skip(2)?;
    dots(r, n)
}

/// 读一个形状。`kind` 是哪种东西；`None` 是读不出，`Some(None)` 是没有形状的。
pub fn read(kind: u32, r: &mut Bytes) -> Option<Shape> {
    let old = r.v < 400;
    // 早先的编号都小一。
    let kind = if old && kind < 6 { kind + 1 } else { kind };
    Some(match kind {
        1 => Shape::Path(boxed(r)?),
        2 => Shape::Path(round(r)?),
        3 | 0x14 => Shape::Path(counted(r)?),
        4 if (400..500).contains(&r.v) => {
            r.skip(2)?;
            let n = usize::from(r.u16()?);
            r.skip(2)?;
            let mut s = Vec::with_capacity(n);
            for _ in 0..n {
                let flags = r.u8()?;
                s.push(r.u8()?);
                r.skip(if flags & 1 != 0 { 23 } else { 1 })?;
            }
            Shape::Words(s)
        }
        4 => Shape::Words(Vec::new()),
        5 => picture(r)?,
        6 => {
            r.skip(if r.short() { 2 } else { 4 })?;
            Shape::Frame([r.coord()?.abs(), r.coord()?.abs()])
        }
        0x25 => {
            r.skip(4)?;
            let n = usize::from(r.u16()?) + usize::from(r.u16()?);
            r.skip(16)?;
            Shape::Path(dots(r, n)?)
        }
        0xA => Shape::Embedded,
        _ => return None,
    })
}

fn picture(r: &mut Bytes) -> Option<Shape> {
    if r.short() {
        let (x, y) = (r.coord()?, r.coord()?);
        if r.v < 400 {
            r.skip(2)?;
        }
        r.skip(8)?;
        let id = r.word()?;
        return Some(Shape::Picture(id, Rect::new(0.0, 0.0, x, y).abs(), None));
    }
    let at = Rect::new(r.coord()?, r.coord()?, r.coord()?, r.coord()?).abs();
    r.skip(32)?;
    let id = r.word()?;
    r.skip(match r.v {
        900.. => 20,
        800.. => 12,
        _ => 8,
    })?;
    // 剪裁的边读不出，就整张都露出来。
    let clip = counted(r).filter(|p| p.elements().len() > 2);
    Some(Shape::Picture(id, at, clip))
}

fn boxed(r: &mut Bytes) -> Option<BezPath> {
    // 圆角从原点那个角起，绕一圈；每个角两个方向的半径，和是圆的、凹的还是切掉的。
    let mut corners = [([0.0; 2], 0u8); 4];
    let far;
    if r.v < 1500 {
        far = [r.coord()?, r.coord()?];
        if r.v < 900 {
            let c = r.coord().unwrap_or(0.0).abs();
            corners = [([c; 2], 0); 4];
        } else {
            for c in corners.iter_mut().rev() {
                c.0 = [r.coord()?.abs(); 2];
            }
        }
    } else {
        far = [r.fine()?, r.fine()?];
        let one = |v: f64| if v.abs() < 1e-9 { 1.0 } else { v.abs() };
        let scale = [one(r.f64()?), one(r.f64()?)];
        let with = r.u8()? != 0;
        r.skip(7)?;
        let half = (far[0] * scale[0]).abs().min((far[1] * scale[1]).abs()) / 2.0;
        for c in corners.iter_mut().rev() {
            let size = r.f64()?.abs();
            let size = if with { size / 254_000.0 } else { size * half };
            c.0 = [size / scale[0], size / scale[1]];
            c.1 = r.u8().unwrap_or(0);
            // 最后一个角后面可能什么也没有了。
            let _ = r.skip(15);
        }
    }
    Some(corner_box(far, corners))
}

/// 四个角各有各的样子的矩形，从原点到 `far`。
pub fn corner_box([x, y]: [f64; 2], corners: [([f64; 2], u8); 4]) -> BezPath {
    let at = [[0.0, 0.0], [0.0, y], [x, y], [x, 0.0]];
    let mut p = BezPath::new();
    for (i, (size, kind)) in corners.iter().enumerate() {
        let [a, b] = at[i];
        // 从上一个角过来，再往下一个角去。
        let to = |other: [f64; 2]| {
            let d = Vec2::new(other[0] - a, other[1] - b);
            let room = d.hypot() / 2.0;
            let want = if d.x.abs() > d.y.abs() {
                size[0]
            } else {
                size[1]
            };
            if room > 0.0 {
                d / d.hypot() * want.min(room)
            } else {
                Vec2::ZERO
            }
        };
        let (back, on) = (to(at[(i + 3) % 4]), to(at[(i + 1) % 4]));
        let here = Point::new(a, b);
        let first = here + back;
        if i == 0 {
            p.move_to(first);
        } else {
            p.line_to(first);
        }
        if back.hypot() < 1e-9 || on.hypot() < 1e-9 {
            continue;
        }
        let last = here + on;
        match kind {
            1 => {
                let inner = here + back + on;
                p.curve_to(
                    first + (inner - first) * BOW,
                    last + (inner - last) * BOW,
                    last,
                );
            }
            2 => p.line_to(last),
            _ => p.curve_to(
                first + (here - first) * BOW,
                last + (here - last) * BOW,
                last,
            ),
        }
    }
    p.close_path();
    p
}

fn round(r: &mut Bytes) -> Option<BezPath> {
    let (x, y) = (r.coord()?, r.coord()?);
    let (from, to) = (r.angle()?, r.angle()?);
    let pie = r.word()? != 0;
    let (c, size) = (Point::new(x / 2.0, y / 2.0), Vec2::new(x / 2.0, y / 2.0));
    Some(oval(c, size.x.abs(), size.y.abs(), from, to, pie))
}

/// 椭圆，或者从 `from` 转到 `to` 的一段。
pub fn oval(c: Point, rx: f64, ry: f64, from: f64, to: f64, pie: bool) -> BezPath {
    let mut turn = (to - from).rem_euclid(TAU);
    let whole = !(1e-6..TAU - 1e-6).contains(&turn);
    if whole {
        turn = TAU;
    }
    let bow = Arc::new(c, (rx, ry), from, turn, 0.0);
    let mut p = BezPath::new();
    let start = c + Vec2::new(rx * from.cos(), ry * from.sin());
    if pie && !whole {
        p.move_to(c);
        p.line_to(start);
    } else {
        p.move_to(start);
    }
    for e in bow.append_iter(1e-5) {
        p.push(e);
    }
    if whole || pie {
        p.close_path();
    }
    p
}

/// 多边形和星形：把一瓣照着转一圈。
#[derive(Clone, Copy, Debug)]
pub struct Spun {
    n: u32,
    next: u32,
    size: [f64; 2],
    at: [f64; 2],
}

impl Spun {
    pub fn read(r: &mut Bytes) -> Option<Spun> {
        if r.v < 1300 {
            r.skip(4)?;
        }
        let n = r.u32()?;
        let mut next = r.u32()?;
        if next <= 1 {
            next = r.u32()?;
        } else {
            r.skip(4)?;
        }
        if r.v >= 1300 {
            r.skip(4)?;
        }
        Some(Spun {
            n,
            next,
            size: [r.f64()?, r.f64()?],
            at: [r.coord()?, r.coord()?],
        })
    }

    pub fn turned(&self, one: &BezPath) -> BezPath {
        let mut out = BezPath::new();
        if self.n == 0 || self.n > 10_000 || one.is_empty() {
            return out;
        }
        let step = TAU / f64::from(self.n);
        let place = Affine::translate((self.at[0], self.at[1]))
            * Affine::scale_non_uniform(self.size[0], self.size[1]);
        let next = self.next.max(1);
        // 隔几个角连一条；隔着的数整除角数的话，是几个套在一起的。
        let rings = if self.n.is_multiple_of(next) { next } else { 1 };
        for ring in 0..rings {
            let start = out.elements().len();
            for i in 0..self.n / rings {
                let turn = -step * f64::from(i * next + ring);
                for e in one.elements() {
                    match (place * Affine::rotate(turn)) * *e {
                        PathEl::MoveTo(p) if out.elements().len() > start => out.line_to(p),
                        PathEl::ClosePath => {}
                        e => out.push(e),
                    }
                }
            }
            out.close_path();
        }
        out
    }
}

/// 样条：一组点是一段，两个点是直线，三个点是一段二次曲线，更多的按三次样条画。
pub fn spline(r: &mut Bytes) -> Option<BezPath> {
    let n = usize::from(r.u16()?);
    r.skip(4)?;
    let mut at = Vec::with_capacity(n);
    for _ in 0..n {
        at.push(Point::new(r.coord()?, r.coord()?));
    }
    let mut p = BezPath::new();
    p.move_to(*at.first()?);
    // 起点的那个标记没有用处。
    r.skip(4)?;
    let mut group = vec![at[0]];
    for d in &at[1..] {
        group.push(*d);
        if r.u32()? != 0 {
            piece(&group, &mut p);
            group = vec![*d];
        }
    }
    piece(&group, &mut p);
    Some(p)
}

fn piece(g: &[Point], p: &mut BezPath) {
    match g {
        [] | [_] => {}
        [_, b] => p.line_to(*b),
        [_, b, c] => p.quad_to(*b, *c),
        [_, b, c, d] => p.curve_to(*b, *c, *d),
        _ => {
            // 两头夹紧、中间均匀的节点。
            let last = g.len() - 1;
            let spans = (last - 2) as f64;
            let knot = |i: usize| (i as f64 - 3.0).clamp(0.0, spans);
            let on = |from: usize, a: f64, b: f64, c: f64| blossom(g, &knot, from, [a, b, c]);
            for s in 3..=last {
                let (a, b) = (knot(s), knot(s + 1));
                p.curve_to(on(s, a, a, b), on(s, a, b, b), on(s, b, b, b));
            }
        }
    }
}

/// 三次样条在三个参数上的极形式。
fn blossom(g: &[Point], knot: &dyn Fn(usize) -> f64, span: usize, t: [f64; 3]) -> Point {
    let mut d = [0, 1, 2, 3].map(|i| g[span + i - 3]);
    for (round, t) in t.into_iter().enumerate() {
        for j in (round + 1..4).rev() {
            let i = span + j - 3;
            let (a, b) = (knot(i), knot(i + 3 - round));
            let k = if b > a { (t - a) / (b - a) } else { 0.0 };
            d[j] = d[j - 1].lerp(d[j], k);
        }
    }
    d[3]
}

/// 要填颜色的部分：没有首尾相接的不填。
pub fn closed(p: &BezPath) -> BezPath {
    let mut out = BezPath::new();
    let mut from = 0;
    let all = p.elements();
    for i in 1..=all.len() {
        if i < all.len() && !matches!(all[i], PathEl::MoveTo(_)) {
            continue;
        }
        let part = &all[from..i];
        let shut = matches!(part.last(), Some(PathEl::ClosePath)) || {
            let part = BezPath::from_vec(part.to_vec());
            let ends = (part.elements().first(), part.current_position());
            matches!(ends, (Some(PathEl::MoveTo(a)), Some(b)) if a.distance(b) < 1e-6)
                && part.area().abs() > 0.0
        };
        if shut {
            out.extend(part.iter().copied());
        }
        from = i;
    }
    out
}
