//! 图形、线条和表格。

use std::fmt::Write as _;

use specular_drawpage::kurbo::{self, Affine, BezPath, Ellipse, Point, Rect, Shape as _, Vec2};

use super::parts::{Cut, Frame};
use super::words::{self, Words};
use super::{Leaves, num, nums};
use crate::office::pdf;

/// 图形里面填什么。
#[derive(Debug, PartialEq)]
pub enum Fill {
    /// `0xAARRGGBB`。
    Plain(u32),
    /// 渐变或者图案，换成差不多的一种颜色。
    Rough(u32),
    Picture(i32),
}

/// 图片对象：编号，和裁出来的那一块（左、上、右、下，按图片的像素）。
pub fn picture(all: &[Frame<'_>]) -> Option<(i32, Option<[f64; 4]>)> {
    let Some(Fill::Picture(id)) = all.iter().find(|f| f.kind == 7).and_then(fill) else {
        return None;
    };
    let f = all.iter().find(|f| f.kind == 3);
    let crop = f.filter(|f| f.has.has(1) && !f.has.has(0)).and_then(|f| {
        let mut c = f.more.clone();
        let mut n = || c.i32().map(f64::from);
        Some([n()?, n()?, n()?, n()?])
    });
    Some((id, crop))
}

/// 边线。
#[derive(Debug, PartialEq)]
pub struct Edge {
    color: u32,
    rough: bool,
    wide: f64,
    dash: u8,
    cap: u8,
    join: u8,
    /// 开头和末尾有没有箭头。
    arrows: [bool; 2],
}

/// 纯色或者渐变。`typed` 是前面还写着种类的。
fn color(c: &mut Cut<'_>, typed: bool) -> Option<Option<(u32, bool)>> {
    let has = c.mask()?;
    let kind = match typed {
        true => c.u8()?,
        false => u8::from(has.has(0)),
    };
    let plain = c.u32()?;
    if kind != 1 {
        return Some((kind == 0).then_some((plain, false)));
    }
    c.take(1 + 2 + 8)?;
    let mut sum = [0_u32; 4];
    let n = u32::from(c.u8()?);
    for _ in 0..n {
        for (s, b) in sum.iter_mut().zip(c.u32()?.to_le_bytes()) {
            *s += u32::from(b);
        }
        c.u32()?;
    }
    let mean = sum.map(|s| (s / n.max(1)) as u8);
    let mean = if n > 0 {
        u32::from_le_bytes(mean)
    } else {
        plain
    };
    Some(Some((mean, true)))
}

/// 图形的那段里写的填充。
pub fn fill(f: &Frame<'_>) -> Option<Fill> {
    let mut c = f.more.clone();
    for bit in 0..5 {
        if !f.has.has(bit) {
            continue;
        }
        let n = match bit {
            0 => c.len()?,
            1 => 1,
            _ => 4,
        };
        c.take(n)?;
    }
    if !f.has.has(5) {
        return None;
    }
    let n = c.len()?;
    let mut c = Cut::new(c.take(n)?);
    match c.u8()? {
        1 => match color(&mut c, false)?? {
            (v, false) => Some(Fill::Plain(v)),
            (v, true) => Some(Fill::Rough(v)),
        },
        2 => {
            c.u8()?;
            Some(Fill::Picture(c.i32()?))
        }
        3 => {
            c.take(8)?;
            Some(Fill::Rough(c.u32()?))
        }
        _ => None,
    }
}

/// 第 6 段：边线的颜色和样子。`None` 是没有边线。
pub fn edge(all: &[Frame<'_>]) -> Option<Edge> {
    let mut e = Edge {
        color: 0xFF00_0000,
        rough: false,
        wide: 2.0,
        dash: 0,
        cap: 0,
        join: 0,
        arrows: [false; 2],
    };
    let Some(f) = all.iter().find(|f| f.kind == 6) else {
        return Some(e);
    };
    let mut c = f.more.clone();
    if f.has.has(0) || f.has.has(1) {
        return Some(e);
    }
    let mut sized = |bit: usize| {
        let n = f.has.has(bit).then(|| c.len()).flatten()?;
        c.take(n).map(Cut::new)
    };
    if let Some(mut c) = sized(2) {
        (e.color, e.rough) = color(&mut c, true).unwrap_or(Some((e.color, false)))?;
    }
    if let Some(mut c) = sized(3) {
        let _ = e.style(&mut c);
    }
    (e.wide > 0.0 && e.color >> 24 != 0).then_some(e)
}

impl Edge {
    fn style(&mut self, c: &mut Cut<'_>) -> Option<()> {
        self.wide = c.f32()?.clamp(0.0, 1e4);
        c.u8()?;
        self.dash = c.u8()?;
        self.cap = c.u8()?.min(2);
        self.join = c.u8()?.min(2);
        for a in &mut self.arrows {
            *a = c.u8()? != 0;
            c.u8()?;
        }
        Some(())
    }

    fn set(&self, leaves: &mut Leaves, o: &mut String) {
        let state = leaves.state((self.color >> 24) as u8, false);
        let w = self.wide;
        let _ = write!(
            o,
            "/G{state} gs {0} RG {0} rg {1} w {2} J {3} j ",
            words::rgb(self.color),
            num(w),
            self.cap,
            self.join
        );
        let dash: &[f64] = match self.dash {
            1 => &[0.01, 2.0],
            2 => &[2.0, 1.0],
            3 => &[4.0, 3.0],
            4 => &[4.0, 3.0, 1.0, 3.0],
            5 => &[8.0, 3.0],
            6 => &[8.0, 3.0, 1.0, 3.0],
            7 => &[8.0, 3.0, 1.0, 3.0, 1.0, 3.0],
            _ => return,
        };
        let dash: Vec<f64> = dash.iter().map(|d| d * w).collect();
        let _ = write!(o, "[{}] 0 d ", nums(&dash));
    }
}

/// 路径。不认识的一步开始，后面的都不要。
fn path(c: &mut Cut<'_>) -> Option<BezPath> {
    let mut p = BezPath::new();
    let n = c.u32()?;
    for _ in 0..n {
        let verb = c.u8()?;
        let mut at = || Some(Point::new(c.f64()?, c.f64()?));
        // 没有起点的画不了。
        if p.elements().is_empty() && !matches!(verb, 1 | 5 | 7) {
            return None;
        }
        match verb {
            1 => p.move_to(at()?),
            2 => p.line_to(at()?),
            3 => p.quad_to(at()?, at()?),
            4 => p.curve_to(at()?, at()?, at()?),
            5 => {
                let (from, size, turn) = (at()?, at()?, at()?);
                let half = Vec2::new(size.x / 2.0, size.y / 2.0);
                let arc = kurbo::Arc::new(
                    from + half,
                    half,
                    turn.x.to_radians(),
                    turn.y.clamp(-360.0, 360.0).to_radians(),
                    0.0,
                );
                let start = !p.elements().is_empty();
                for (i, e) in arc.path_elements(0.1).enumerate() {
                    p.push(match e {
                        kurbo::PathEl::MoveTo(a) if i == 0 && start => kurbo::PathEl::LineTo(a),
                        e => e,
                    });
                }
            }
            6 => p.close_path(),
            7 => {
                let r = Rect::from_points(at()?, at()?);
                p.extend(Ellipse::from_rect(r).path_elements(0.1));
            }
            _ => return None,
        }
    }
    (!p.is_empty()).then_some(p)
}

/// 一个图形：在哪、转了多少、什么轮廓。
pub struct Outline {
    pub place: [f64; 4],
    pub turn: f64,
    path: BezPath,
}

pub fn outline(f: &Frame<'_>) -> Option<Outline> {
    let mut c = f.fixed.clone();
    c.u32()?;
    let [l, t, r, b] = [c.f64()?, c.f64()?, c.f64()?, c.f64()?];
    let place = [l.min(r), t.min(b), l.max(r), t.max(b)];
    let turn = c.f32()?;
    let n = c.len()?;
    let path = path(&mut Cut::new(c.take(n)?))?;
    // 左右、上下翻过来的。
    let flip = |bit: usize, swapped: bool| if f.set.has(bit) != swapped { -1.0 } else { 1.0 };
    let (fx, fy) = (flip(0, l > r), flip(1, t > b));
    let mid = Vec2::new((l + r) / 2.0, (t + b) / 2.0);
    let to = Affine::translate(mid) * Affine::scale_non_uniform(fx, fy) * Affine::translate(-mid);
    Some(Outline {
        place,
        turn,
        path: to * path,
    })
}

impl Outline {
    /// 返回有没有换成近似的颜色。
    pub fn write(
        &self,
        fill: Option<&Fill>,
        edge: Option<&Edge>,
        leaves: &mut Leaves,
        o: &mut String,
    ) -> bool {
        let path = pdf::path(&self.path, Affine::IDENTITY);
        let mut rough = false;
        if let Some(Fill::Plain(c) | Fill::Rough(c)) = fill
            && c >> 24 != 0
        {
            rough = matches!(fill, Some(Fill::Rough(_)));
            let state = leaves.state((c >> 24) as u8, false);
            let _ = writeln!(o, "q /G{state} gs {} rg {path} f Q", words::rgb(*c));
        }
        if let Some(e) = edge {
            o.push_str("q ");
            e.set(leaves, o);
            let _ = writeln!(o, "{path} S Q");
            rough |= e.rough;
        }
        rough
    }
}

/// 一条线：直的、折的或者弯的。
pub fn line(f: &Frame<'_>, edge: &Edge, leaves: &mut Leaves, o: &mut String) -> Option<()> {
    let mut c = f.fixed.clone();
    let straight = c.u8()? == 0;
    c.u8()?;
    let n = usize::from(c.u8()?);
    c.take(n * 16)?;
    let mut at = || Some(Point::new(c.f64()?, c.f64()?));
    let (from, to) = (at()?, at()?);
    let mut c = f.more.clone();
    for (bit, n) in [(0, 8), (1, 4), (2, 4)] {
        if f.has.has(bit) {
            c.take(n)?;
        }
    }
    let own = f.has.has(3).then(|| path(&mut c)).flatten();
    let own = match own {
        Some(p) => p,
        None if straight => {
            let mut p = BezPath::new();
            p.move_to(from);
            p.line_to(to);
            p
        }
        None => return None,
    };
    o.push_str("q ");
    edge.set(leaves, o);
    let _ = write!(o, "{} S ", pdf::path(&own, Affine::IDENTITY));
    let points: Vec<Point> = own
        .elements()
        .iter()
        .filter_map(kurbo::PathEl::end_point)
        .collect();
    if let [a, b, ..] = points[..]
        && edge.arrows[0]
    {
        head(b, a, edge.wide, o);
    }
    if let [.., a, b] = points[..]
        && edge.arrows[1]
    {
        head(a, b, edge.wide, o);
    }
    o.push_str("Q\n");
    Some(())
}

/// 从 `a` 指向 `b` 的箭头，尖在 `b`。
fn head(a: Point, b: Point, wide: f64, o: &mut String) {
    let way = b - a;
    if way.hypot() < 1e-6 {
        return;
    }
    let way = way.normalize();
    let side = Vec2::new(-way.y, way.x) * (wide * 2.5 + 5.0);
    let foot = b - way * (wide * 3.0 + 10.0);
    let [p, q] = [foot + side, foot - side];
    let _ = write!(
        o,
        "{} m {} l {} l h f ",
        nums(&[b.x, b.y]),
        nums(&[p.x, p.y]),
        nums(&[q.x, q.y])
    );
}

/// 表格里的一条记录：和对象的段差不多，前面少了大小和种类。
fn record(b: &[u8]) -> Option<Frame<'_>> {
    let mut c = Cut::new(b);
    let more = c.len()?;
    let (set, has) = (c.mask()?, c.mask()?);
    let more = if (c.at..=b.len()).contains(&more) {
        more
    } else {
        b.len()
    };
    Some(Frame {
        kind: 0,
        set,
        has,
        fixed: Cut::new(b.get(c.at..more)?),
        more: Cut::new(b.get(more..)?),
    })
}

/// 左、上、右、下四条边：颜色和粗细。
type Sides = [(u32, f64); 4];

fn sides(b: &[u8]) -> Option<Sides> {
    let mut c = record(b)?.fixed;
    let mut out = Sides::default();
    for s in &mut out {
        *s = (c.u32()?, c.f32()?.clamp(0.0, 200.0));
        c.take(8)?;
    }
    Some(out)
}

struct Cell<'a> {
    column: usize,
    span: [usize; 2],
    back: Option<u32>,
    sides: Option<Sides>,
    text: &'a [u8],
}

fn cell(b: &[u8]) -> Option<Cell<'_>> {
    let mut f = record(b)?;
    let c = &mut f.fixed;
    let column = c.len()?;
    let span = [c.len()?.clamp(1, 1000), c.len()?.clamp(1, 1000)];
    let back = c.u32()?;
    c.take(32 + 1)?;
    let n = c.len()?;
    let text = c.take(n)?;
    let sides = f.has.has(0).then(|| {
        let n = f.more.len()?;
        sides(f.more.take(n)?)
    });
    Some(Cell {
        column,
        span,
        back: f.set.has(0).then_some(back),
        sides: sides.flatten(),
        text,
    })
}

/// 表格，画满 `place`。
pub fn table(
    f: &Frame<'_>,
    place: [f64; 4],
    leaves: &mut Leaves,
    dense: f64,
    o: &mut String,
) -> Option<()> {
    let mut c = f.more.clone();
    let mut widths = Vec::new();
    let mut rows: Vec<(f64, Vec<Cell<'_>>)> = Vec::new();
    let (mut border, mut head, mut back) = (None, None, None);
    for bit in 0..=13 {
        if !f.has.has(bit) {
            continue;
        }
        match bit {
            2 => {
                for _ in 0..c.u32()? {
                    widths.push(c.f32()?.max(0.0));
                }
            }
            3 => {
                for _ in 0..c.u32()? {
                    let n = c.len()?;
                    let mut r = record(c.take(n)?)?.fixed;
                    let tall = r.f32()?.max(0.0);
                    r.u32()?;
                    let mut cells = Vec::new();
                    for _ in 0..r.u32()? {
                        let n = r.len()?;
                        cells.extend(cell(r.take(n)?));
                    }
                    rows.push((tall, cells));
                }
            }
            4 => _ = c.take(32)?,
            5 | 11 => {
                let n = c.len()?;
                let own = c.take(n)?;
                if bit == 11 {
                    border = sides(own);
                }
            }
            6 => _ = c.u8()?,
            7 | 8 => {
                let n = c.len()?;
                c.take(n.checked_mul(4)?)?;
            }
            12 => head = Some(c.u32()?),
            13 => back = Some(c.u32()?),
            _ => _ = c.u32()?,
        }
    }
    let ends = |from: f64, to: f64, each: &mut dyn Iterator<Item = f64>| {
        let mut all = vec![0.0];
        all.extend(each.scan(0.0, |s, v| {
            *s += v;
            Some(*s)
        }));
        let whole = all.last().copied().unwrap_or(0.0);
        let k = if whole > 0.0 {
            (to - from) / whole
        } else {
            0.0
        };
        all.iter_mut().for_each(|v| *v = from + *v * k);
        all
    };
    let xs = ends(place[0], place[2], &mut widths.iter().copied());
    let ys = ends(place[1], place[3], &mut rows.iter().map(|r| r.0));
    if xs.len() < 2 || ys.len() < 2 {
        return None;
    }
    let plain = [(0xFF99_9999, 1.0); 4];
    let mut lines = String::new();
    for (n, (_, cells)) in rows.iter().enumerate() {
        for e in cells {
            let right = (e.column + e.span[1]).min(xs.len() - 1);
            let foot = (n + e.span[0]).min(ys.len() - 1);
            let Some(&l) = xs.get(e.column).filter(|_| e.column < right) else {
                continue;
            };
            let (t, r, b) = (ys[n], xs[right], ys[foot]);
            // 第一列、第一行可以是标题。
            let titled = f.set.has(0) && e.column == 0 || f.set.has(1) && n == 0;
            let own = e.back.or(head.filter(|_| titled)).or(back);
            if let Some(c) = own.filter(|c| c >> 24 != 0) {
                let state = leaves.state((c >> 24) as u8, false);
                let at = nums(&[l, t, r - l, b - t]);
                let _ = writeln!(o, "q /G{state} gs {} rg {at} re f Q", words::rgb(c));
            }
            if let Some(w) = Words::of(e.text).filter(|w| !w.is_empty()) {
                // 单元格里的字号多半直接按页面的单位写。
                let k = if w.largest() >= 24.0 { 1.0 } else { dense };
                words::boxed(&w, leaves, [l, t, r, b], k, o);
            }
            let four = [[l, t, l, b], [l, t, r, t], [r, t, r, b], [l, b, r, b]];
            for ((c, w), [x, y, x2, y2]) in
                e.sides.or(border).unwrap_or(plain).into_iter().zip(four)
            {
                if c >> 24 != 0 && w > 0.0 {
                    let (from, to) = (nums(&[x, y]), nums(&[x2, y2]));
                    let _ = write!(
                        lines,
                        "{} RG {} w {from} m {to} l S ",
                        words::rgb(c),
                        num(w)
                    );
                }
            }
        }
    }
    let state = leaves.state(255, false);
    let _ = writeln!(o, "q /G{state} gs 2 J {lines}Q");
    Some(())
}
