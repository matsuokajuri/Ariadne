//! 艺术字的变形：字照着上下两条线拉满，或者沿着一条线走。

use std::fmt::Write;
use std::sync::{Arc, LazyLock};

use specular_drawpage::kurbo::{self, Affine, BezPath, ParamCurve, PathSeg, Point, Rect, Shape};

use super::depth::Depth;
use super::draw::{self, Fill, Kit, Line, Place, Shadow, r2};
use super::geometry::{Adjust, Outline, Piece, Tone};
use super::xml::escape;
use crate::ass::faces::{Face, Faces, Han, thick};

static FACES: LazyLock<Faces> = LazyLock::new(|| Faces::new(Vec::new()));

/// 一段样子相同的字。
#[derive(Clone)]
pub struct Span {
    pub text: String,
    /// 先用前面的，缺字才往后找。
    pub families: Vec<String>,
    pub bold: bool,
    pub italic: bool,
    pub size: f64,
    pub spacing: f64,
    pub fill: Fill,
    pub line: Option<Line>,
    /// 字自己的影子；没有的用整个图形的。
    pub shadow: Option<Shadow>,
    /// 下划线、删除线。
    pub under: bool,
    pub strike: bool,
}

/// 一行字；`side` 是靠哪边：0 左，0.5 中，1 右。
#[derive(Default)]
pub struct Row {
    pub spans: Vec<Span>,
    pub side: f64,
    /// 不弯的字怎么排成段落。
    pub flow: Flow,
}

/// 段落的缩进和间距（磅）。
pub struct Flow {
    pub left: f64,
    pub right: f64,
    /// 第一行再往里多少。
    pub first: f64,
    pub before: f64,
    pub after: f64,
    /// 行距：正数是几倍，负数是固定的磅数。
    pub line: f64,
    /// 空行多高。
    pub blank: f64,
}

impl Default for Flow {
    fn default() -> Self {
        Flow {
            left: 0.0,
            right: 0.0,
            first: 0.0,
            before: 0.0,
            after: 0.0,
            line: 1.0,
            blank: 0.0,
        }
    }
}

/// 立体的字：三维格式、形状在哪儿、字的框从形状的哪儿起。
pub struct Solid<'a> {
    pub depth: &'a Depth,
    pub place: Place,
    pub at: (f64, f64),
}

/// 字照着什么走。单数条的，每条线上写一行；双数条的，两条一对，夹着字的上下。
pub struct Guides {
    pub lines: Vec<BezPath>,
    /// 沿着线写时，字也放大缩小到把线写满。
    pub full: bool,
}

/// 排好的一个字：第几段、笔的位置、走多远、轮廓（基线开头是原点）。
struct Letter {
    span: usize,
    x: f64,
    step: f64,
    path: BezPath,
}

struct Set {
    letters: Vec<Letter>,
    width: f64,
    up: f64,
    down: f64,
}

/// 从右往左写的字。
fn leftward(c: char) -> bool {
    matches!(c as u32, 0x590..=0x8FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x10800..=0x10FFF)
}

fn typeset(row: &Row, from: usize) -> Set {
    let mut set = Set {
        letters: Vec::new(),
        width: 0.0,
        up: 0.0,
        down: 0.0,
    };
    for (i, s) in row.spans.iter().enumerate() {
        let weight = if s.bold { 700 } else { 400 };
        let own: Vec<Arc<Face>> = s
            .families
            .iter()
            .filter_map(|n| FACES.named(draw::plain_name(n), weight, s.italic))
            .collect();
        let chars: Vec<char> = s.text.chars().filter(|c| !c.is_control()).collect();
        let pick = |c: char| {
            let first = own.iter().find(|f| f.has(c)).or(own.first());
            FACES.for_char(first, c, weight, s.italic, Han::Simplified)
        };
        // 同一种字体的一口气排完，连写的字才连得上。
        let mut parts: Vec<(Arc<Face>, Vec<char>)> = Vec::new();
        for c in chars {
            let f = match parts.last() {
                Some((f, _)) if c == ' ' || f.has(c) && own.iter().all(|o| !o.has(c)) => {
                    Arc::clone(f)
                }
                _ => match pick(c).or_else(|| own.first().cloned()) {
                    Some(f) => f,
                    None => continue,
                },
            };
            match parts.last_mut() {
                Some((g, v)) if Arc::ptr_eq(g, &f) => v.push(c),
                _ => parts.push((f, vec![c])),
            }
        }
        let rtl = s.text.chars().any(leftward);
        if rtl {
            parts.reverse();
        }
        for (f, text) in parts {
            let k = s.size / f.em;
            let (bold, slant) = f.fake(weight, s.italic);
            set.up = set.up.max(f.up * k);
            set.down = set.down.max(f.down * k);
            for g in f.shape(&text, rtl, true, true, false) {
                let mut p = (*f.outline(g.id)).clone();
                if slant {
                    p.apply_affine(Affine::new([1.0, 0.0, -0.34, 1.0, 0.0, 0.0]));
                }
                if bold {
                    p = thick(p, f.em);
                }
                p.apply_affine(Affine::scale(k) * Affine::translate((g.shift.0, -g.shift.1)));
                let step = g.step * k + s.spacing;
                set.letters.push(Letter {
                    span: from + i,
                    x: set.width,
                    step,
                    path: p,
                });
                set.width += step;
            }
        }
    }
    set
}

/// 一条线，按走过的长短找点。
struct Rail {
    points: Vec<(f64, Point)>,
}

impl Rail {
    fn new(p: &BezPath) -> Option<Rail> {
        let mut points: Vec<(f64, Point)> = Vec::new();
        kurbo::flatten(p, 0.02, |e| {
            if let kurbo::PathEl::MoveTo(q) | kurbo::PathEl::LineTo(q) = e {
                let far = points.last().map_or(0.0, |l| l.0 + (q - l.1).hypot());
                if q.is_finite() && points.last().is_none_or(|l| far > l.0) {
                    points.push((far, q));
                }
            }
        });
        // 缩成一点的线，当成很短的一截横线。
        if points.len() == 1 {
            let q = points[0].1;
            points.push((1e-6, q + (1e-6, 0.0)));
        }
        (points.len() > 1).then_some(Rail { points })
    }

    fn long(&self) -> f64 {
        self.points[self.points.len() - 1].0
    }

    /// 走了 `s` 以后在哪儿，朝哪边。出了头的顺着直走。
    fn at(&self, s: f64) -> (Point, f64) {
        let i = self
            .points
            .partition_point(|p| p.0 < s)
            .clamp(1, self.points.len() - 1);
        let (a, b) = (self.points[i - 1], self.points[i]);
        let k = (s - a.0) / (b.0 - a.0);
        (a.1.lerp(b.1, k), (b.1 - a.1).atan2())
    }
}

/// 把轮廓上的点一个个搬到新的地方。`grain` 是最长多少算一小段。
fn moved(p: &BezPath, grain: f64, to: &dyn Fn(Point) -> Point, d: &mut String) {
    let put = |q: Point| format!("{} {}", r2(q.x), r2(q.y));
    let mut open = false;
    let mut last = Point::new(f64::NAN, f64::NAN);
    for s in p.segments() {
        if s.start() != last {
            if open {
                d.push('Z');
            }
            open = true;
            let _ = write!(d, "M{}", put(to(s.start())));
        }
        last = s.end();
        let b = s.bounding_box();
        let least = if matches!(s, PathSeg::Line(_)) {
            1.0
        } else {
            2.0
        };
        let n = (b.width().max(b.height()) / grain)
            .ceil()
            .clamp(least, 64.0);
        for i in 0..n as usize {
            let i = i as f64;
            let [a, m, z] = [i / n, (i + 0.5) / n, (i + 1.0) / n].map(|t| to(s.eval(t)));
            // 过这三点的一段弧。
            let c = m.to_vec2() * 2.0 - (a.to_vec2() + z.to_vec2()) / 2.0;
            let _ = write!(d, "Q{} {}", put(c.to_point()), put(z));
        }
    }
    if open {
        d.push('Z');
    }
}

/// 几行字连同一对线，写进各段自己的轮廓里。
fn between(rows: &[(Set, f64)], top: &Rail, bottom: &Rail, out: &mut [String]) {
    let wide = rows.iter().map(|r| r.0.width).fold(0.0, f64::max);
    // 墨迹的边框正好贴着上下两条线。
    let mut placed: Vec<(usize, BezPath)> = Vec::new();
    let mut y = 0.0;
    for (i, (row, side)) in rows.iter().enumerate() {
        if i > 0 {
            y += row.up;
        }
        let x = (wide - row.width) * side;
        for l in &row.letters {
            placed.push((l.span, Affine::translate((x + l.x, y)) * &l.path));
        }
        y += row.down;
    }
    let ink = placed
        .iter()
        .filter(|p| !p.1.elements().is_empty())
        .map(|p| p.1.bounding_box())
        .reduce(|a, b| a.union(b));
    let Some(b) = ink.filter(|b| b.width() > 0.0 || b.height() > 0.0) else {
        return;
    };
    let b = Rect::new(b.x0, b.y0, b.x1.max(b.x0 + 1e-3), b.y1.max(b.y0 + 1e-3));
    let to = |p: Point| {
        let (u, v) = ((p.x - b.x0) / b.width(), (p.y - b.y0) / b.height());
        let t = top.at(u * top.long()).0;
        t.lerp(bottom.at(u * bottom.long()).0, v)
    };
    let grain = (b.width() / 48.0).min(b.height() / 2.0).max(1e-3);
    for (span, p) in &placed {
        moved(p, grain, &to, &mut out[*span]);
    }
}

/// 沿着一条线写一行；`drop` 是比线低多少。
fn along(row: &Set, side: f64, rail: &Rail, full: bool, drop: f64, out: &mut [String]) {
    if row.width <= 0.0 {
        return;
    }
    let long = rail.long();
    let k = if full || row.width > long {
        long / row.width
    } else {
        1.0
    };
    let from = (long - row.width * k) * side;
    for l in &row.letters {
        // 一个字不弯，照它中间那一点的方向转。
        let (at, turn) = rail.at(from + (l.x + l.step / 2.0) * k);
        let m = Affine::translate(at.to_vec2())
            * Affine::rotate(turn)
            * Affine::scale(k)
            * Affine::translate((-l.step / 2.0, drop));
        let p = m * &l.path;
        for e in p.elements() {
            let q = |p: &Point| format!("{} {}", r2(p.x), r2(p.y));
            let d = &mut out[l.span];
            let _ = match e {
                kurbo::PathEl::MoveTo(a) => write!(d, "M{}", q(a)),
                kurbo::PathEl::LineTo(a) => write!(d, "L{}", q(a)),
                kurbo::PathEl::QuadTo(a, b) => write!(d, "Q{} {}", q(a), q(b)),
                kurbo::PathEl::CurveTo(a, b, c) => write!(d, "C{} {} {}", q(a), q(b), q(c)),
                kurbo::PathEl::ClosePath => write!(d, "Z"),
            };
        }
    }
}

/// 画出来；没有字可画的返回 `None`。
pub fn draw(
    rows: &[Row],
    guides: &Guides,
    (w, h): (f64, f64),
    shadow: Option<&Shadow>,
    solid: Option<&Solid<'_>>,
    kit: &mut Kit,
) -> Option<String> {
    let rows: Vec<&Row> = rows
        .iter()
        .filter(|r| r.spans.iter().any(|s| !s.text.trim().is_empty()))
        .collect();
    let rails: Vec<Rail> = guides.lines.iter().filter_map(Rail::new).collect();
    if rows.is_empty() || rails.is_empty() {
        return None;
    }
    let mut count = 0;
    let sets: Vec<(Set, f64)> = rows
        .iter()
        .map(|r| {
            let set = typeset(r, count);
            count += r.spans.len();
            (set, r.side)
        })
        .collect();
    let mut paths = vec![String::new(); count];
    if rails.len() % 2 == 1 {
        let mut drop = 0.0;
        for (i, (set, side)) in sets.iter().enumerate() {
            // 线不够的，多出来的几行写在最后一条线的下面。
            let rail = &rails[i.min(rails.len() - 1)];
            if i >= rails.len() {
                drop += set.up + set.down;
            }
            along(set, *side, rail, guides.full, drop, &mut paths);
        }
    } else {
        // 几对线分着写，前面的多写一行。
        let mut rest = &sets[..];
        let pairs = rails.len() / 2;
        for (i, pair) in rails.chunks(2).enumerate() {
            let n = rest.len().div_ceil(pairs - i);
            let (now, more) = rest.split_at(n.min(rest.len()));
            rest = more;
            between(now, &pair[0], &pair[1], &mut paths);
        }
    }
    let step = h / rows.len() as f64;
    let texts = rows.iter().enumerate().map(|(i, r)| {
        let text = r.spans.iter().map(|s| s.text.as_str()).collect();
        (text, [0.0, step * i as f64, w, step])
    });
    let spans: Vec<&Span> = rows.iter().flat_map(|r| &r.spans).collect();
    show(&spans, paths, texts.collect(), (w, h), shadow, solid, kit)
}

/// 照轮廓把一段段字画出来；`texts` 是每行写着什么、占着哪一块（左、上、宽、高）。
fn show(
    spans: &[&Span],
    paths: Vec<String>,
    texts: Vec<(String, [f64; 4])>,
    (w, h): (f64, f64),
    shadow: Option<&Shadow>,
    solid: Option<&Solid<'_>>,
    kit: &mut Kit,
) -> Option<String> {
    let place = solid.map_or(
        Place {
            w,
            h,
            ..Place::default()
        },
        |s| s.place,
    );
    let at = solid.map_or((0.0, 0.0), |s| s.at);
    let (mut sides, mut out) = (String::new(), String::new());
    for (s, mut d) in spans.iter().zip(paths) {
        if d.is_empty() {
            continue;
        }
        if at != (0.0, 0.0)
            && let Ok(p) = BezPath::from_svg(&d)
        {
            d = (Affine::translate(at) * p).to_svg();
        }
        let o = Outline {
            pieces: vec![Piece {
                d,
                tone: Tone::Plain,
                stroke: true,
            }],
            text: [0.0; 4],
        };
        let shadow = s.shadow.as_ref().or(shadow);
        let fill = match solid {
            Some(k) => {
                sides.push_str(&k.depth.sides(&o, &place, &s.fill, s.line.as_ref()));
                &k.depth.thin(s.fill.clone())
            }
            None => &s.fill,
        };
        // 字的笔画会互相叠着，叠着的地方也是实心的。
        out.push_str(
            &draw::paint(&o, &place, fill, s.line.as_ref(), shadow, kit)
                .replace(r#"fill-rule="evenodd""#, r#"fill-rule="nonzero""#),
        );
        if let Some(k) = solid {
            out.push_str(&k.depth.relief(&o, &place, &s.fill, kit));
        }
    }
    if out.is_empty() {
        return None;
    }
    // 看不见的字盖在上面，才选得中、找得到、念得出来。
    for (text, [x, y, w, h]) in texts {
        let (w, h) = (r2(w.max(1.0)), r2(h.max(1.0)));
        let _ = write!(
            out,
            r#"<svg class="g" style="left:{}pt;top:{}pt" width="{w}pt" height="{h}pt" viewBox="0 0 {w} {h}"><text class="art" data-w="{w}" data-h="{h}" x="0" y="0" font-size="100" fill-opacity=".004">{}</text></svg>"#,
            r2(x + at.0),
            r2(y + at.1),
            escape(text.trim())
        );
    }
    let Some(k) = solid else {
        return Some(out);
    };
    let pose = k.depth.pose(&place).unwrap_or_else(|| place.css());
    Some(format!(
        r#"{sides}<div class="s" style="{pose}">{out}</div>"#
    ))
}

/// 不弯的字，在 `w` × `h` 的框里排成段落：`wraps` 是到边换行，`anchor` 是上下靠哪边。
/// 从右往左写、又要换行的排不了，返回 `None`。
pub fn flat(
    rows: &[Row],
    (w, h): (f64, f64),
    (wraps, anchor): (bool, f64),
    shadow: Option<&Shadow>,
    solid: &Solid<'_>,
    kit: &mut Kit,
) -> Option<String> {
    struct Set1 {
        set: Set,
        text: String,
        x: f64,
        y: f64,
    }
    let spans: Vec<&Span> = rows.iter().flat_map(|r| &r.spans).collect();
    let mut lines: Vec<Set1> = Vec::new();
    let (mut y, mut from, mut gap) = (0.0, 0, 0.0);
    for (i, row) in rows.iter().enumerate() {
        let f = &row.flow;
        if i > 0 {
            y += f.before + gap;
        }
        gap = f.after;
        let room = |first: bool| {
            let left = f.left + if first { f.first } else { 0.0 };
            (left, (w - left - f.right).max(1.0))
        };
        let whole = typeset(row, from);
        let text = |row: &Row| {
            row.spans
                .iter()
                .map(|s| s.text.as_str())
                .collect::<String>()
        };
        let all = if !wraps || whole.width <= room(true).1 + 0.5 {
            vec![(whole, text(row))]
        } else if text(row).chars().any(leftward) {
            return None;
        } else {
            broken(row, from, &|n| room(n == 0).1)
        };
        for (n, (set, text)) in all.into_iter().enumerate() {
            let (left, wide) = room(n == 0);
            let tall = if set.letters.is_empty() {
                f.blank
            } else {
                set.up + set.down
            };
            // 行距是从字的上面加出来、收进去的。
            let step = if f.line < 0.0 { -f.line } else { tall * f.line };
            y += step;
            lines.push(Set1 {
                x: left + (wide - set.width) * row.side,
                y: y - set.down,
                set,
                text,
            });
        }
        from += row.spans.len();
    }
    let top = (h - y) * anchor;
    let mut paths = vec![String::new(); spans.len()];
    let mut texts = Vec::new();
    for l in lines {
        let mut ends: Vec<Option<(f64, f64)>> = vec![None; spans.len()];
        for g in &l.set.letters {
            let at = Affine::translate((l.x + g.x, top + l.y));
            paths[g.span].push_str(&(at * &g.path).to_svg());
            let e = ends[g.span].get_or_insert((g.x, g.x));
            e.1 = e.1.max(g.x + g.step);
        }
        for (i, (a, b)) in ends
            .iter()
            .enumerate()
            .filter_map(|(i, e)| Some((i, (*e)?)))
        {
            let s = spans[i];
            for (_, up) in [(s.under, 0.1), (s.strike, -0.28)].iter().filter(|k| k.0) {
                let y = top + l.y + s.size * up;
                let r = Rect::new(l.x + a, y, l.x + b, y + s.size * 0.06);
                paths[i].push_str(&r.to_path(0.1).to_svg());
            }
        }
        if !l.text.trim().is_empty() {
            let (up, down) = (l.set.up, l.set.down);
            texts.push((l.text, [l.x, top + l.y - up, l.set.width, up + down]));
        }
    }
    show(&spans, paths, texts, (w, h), shadow, Some(solid), kit)
}

/// 一段字排不下的，断成几行；`wide(n)` 是第 n 行有多宽。
fn broken(row: &Row, from: usize, wide: &dyn Fn(usize) -> f64) -> Vec<(Set, String)> {
    const HEAD: &str = "，。、；：？！）》」』】〕’”…—,.!?:;)]}%·～";
    const TAIL: &str = "（《「『【〔‘“([{";
    let chars: Vec<(usize, char)> = row
        .spans
        .iter()
        .enumerate()
        .flat_map(|(i, s)| s.text.chars().map(move |c| (i, c)))
        .collect();
    let wide_char = |c: char| draw::eastern(c) == Some(true);
    // 能断开的一截截：空格自成一截，东亚文字一个字一截。
    let mut parts: Vec<&[(usize, char)]> = Vec::new();
    let mut start = 0;
    for i in 1..=chars.len() {
        let cut = i == chars.len() || {
            let (a, b) = (chars[i - 1].1, chars[i].1);
            (a == ' ') != (b == ' ')
                || a != ' '
                    && (wide_char(a) || wide_char(b) || a == '-')
                    && !HEAD.contains(b)
                    && !TAIL.contains(a)
        };
        if cut {
            parts.push(&chars[start..i]);
            start = i;
        }
    }
    let set = |part: &[(usize, char)]| {
        let first = part[0].0;
        let last = part[part.len() - 1].0;
        let spans = (first..=last).map(|n| Span {
            text: part.iter().filter(|c| c.0 == n).map(|c| c.1).collect(),
            ..row.spans[n].clone()
        });
        let row = Row {
            spans: spans.collect(),
            ..Row::default()
        };
        typeset(&row, from + first)
    };
    let empty = || {
        let none = Row::default();
        (typeset(&none, 0), String::new())
    };
    let mut out = vec![empty()];
    // 行末的空格先记着，后面还有字才算进去。
    let mut spaces: Option<(Set, String)> = None;
    let join = |to: &mut (Set, String), (set, text): (Set, String)| {
        for mut l in set.letters {
            l.x += to.0.width;
            to.0.letters.push(l);
        }
        to.0.width += set.width;
        to.0.up = to.0.up.max(set.up);
        to.0.down = to.0.down.max(set.down);
        to.1.push_str(&text);
    };
    for part in parts {
        let text: String = part.iter().map(|c| c.1).collect();
        let next = (set(part), text);
        if part[0].1 == ' ' {
            spaces = Some(next);
            continue;
        }
        let gap = spaces.take();
        let n = out.len();
        let line = &mut out[n - 1];
        let more = gap.as_ref().map_or(0.0, |g| g.0.width) + next.0.width;
        if !line.1.is_empty() && line.0.width + more > wide(n - 1) + 0.5 {
            // 断开的地方留一个空格，抄出来的字才不会连在一起。
            if gap.is_some() {
                line.1.push(' ');
            }
            let mut fresh = empty();
            join(&mut fresh, next);
            out.push(fresh);
        } else {
            if let Some(g) = gap {
                join(line, g);
            }
            join(line, next);
        }
    }
    out
}

/// 椭圆上的一段：角度按看到的方向算，顺时针，0 在右边。
fn arc(c: (f64, f64), r: (f64, f64), from: f64, sweep: f64) -> BezPath {
    let real = |a: f64| {
        let turns = (a / 360.0).round() * 360.0;
        let a = (a - turns).to_radians();
        (r.0 * a.sin()).atan2(r.1 * a.cos()).to_degrees() + turns
    };
    let (a, b) = (real(from), real(from + sweep));
    kurbo::Arc::new(c, r, a.to_radians(), (b - a).to_radians(), 0.0).to_path(0.01)
}

fn line(p: &[(f64, f64)]) -> BezPath {
    let mut o = BezPath::new();
    for (i, q) in p.iter().enumerate() {
        if i == 0 { o.move_to(*q) } else { o.line_to(*q) }
    }
    o
}

fn quad(a: (f64, f64), b: (f64, f64), c: (f64, f64)) -> BezPath {
    let mut o = BezPath::new();
    o.move_to(a);
    o.quad_to(b, c);
    o
}

fn cubic(p: &[(f64, f64)]) -> BezPath {
    let mut o = BezPath::new();
    o.move_to(p[0]);
    for c in p[1..].as_chunks::<3>().0 {
        o.curve_to(c[0], c[1], c[2]);
    }
    o
}

/// 预设的变形；不认识的返回 `None`。
pub fn preset(name: &str, adjust: &Adjust, w: f64, h: f64) -> Option<Vec<BezPath>> {
    let raw = |k: usize, d: f64| {
        let v = adjust.get(&format!("adj{k}"));
        let v = v.or_else(|| adjust.get("adj").filter(|_| k == 1));
        v.copied().unwrap_or(d)
    };
    let part = |k: usize, d: f64, least: f64, most: f64| raw(k, d).clamp(least, most) / 100_000.0;
    let angle = |d: f64| (raw(1, d) / 60_000.0).rem_euclid(360.0);
    let (cx, cy) = (w / 2.0, h / 2.0);
    let top = || line(&[(0.0, 0.0), (w, 0.0)]);
    let bottom = || line(&[(0.0, h), (w, h)]);
    // 上拱、下拱、整圈从哪个角度走多远。
    let over = |a: f64| (a, (540.0 - 2.0 * a).rem_euclid(360.0));
    let under = |a: f64| (180.0 - a, -(180.0 - 2.0 * a).rem_euclid(360.0));
    let round = |a: f64| {
        let s = (720.0 - 2.0 * a).rem_euclid(360.0);
        (a, if s < 0.01 { 360.0 } else { s })
    };
    let ring = |k: f64, (a, s): (f64, f64)| arc((cx, cy), (cx * k, cy * k), a, s);
    let waves = |n: usize, most: f64, first: f64, up: bool| {
        let y = part(1, first, 0.0, most) * h;
        let shift = part(2, 0.0, -10_000.0, 10_000.0) * w * 2.0;
        let bow = y * 10.0 / 3.0 * if up { 1.0 } else { -1.0 };
        let row = |x0: f64, x1: f64, y: f64| {
            let step = (x1 - x0) / (3 * n) as f64;
            let mut p = vec![(x0, y)];
            for i in 0..n {
                let x = x0 + step * (3 * i) as f64;
                p.extend([(x + step, y - bow), (x + 2.0 * step, y + bow)]);
                p.push((x + 3.0 * step, y));
            }
            cubic(&p)
        };
        let (left, right) = (shift.min(0.0), shift.max(0.0));
        vec![row(-left, w - right, y), row(right, w + left, h - y)]
    };
    Some(match name {
        "textPlain" => {
            let mid = part(1, 50_000.0, 30_000.0, 70_000.0) * w;
            // 比中间靠左，底下那条短；靠右，上面那条短。
            if mid >= cx {
                let x = 2.0 * (w - mid);
                vec![top(), line(&[(w - x, h), (w, h)])]
            } else {
                vec![top(), line(&[(0.0, h), (2.0 * mid, h)])]
            }
        }
        "textStop" => {
            let y = part(1, 25_000.0, 14_286.0, 50_000.0) * h;
            let (a, b) = (w / 3.0, w * 2.0 / 3.0);
            vec![
                line(&[(0.0, y), (a, 0.0), (b, 0.0), (w, y)]),
                line(&[(0.0, h - y), (a, h), (b, h), (w, h - y)]),
            ]
        }
        "textTriangle" => {
            let y = part(1, 50_000.0, 0.0, 100_000.0) * h;
            vec![line(&[(0.0, y), (cx, 0.0), (w, y)]), bottom()]
        }
        "textTriangleInverted" => {
            let y = part(1, 50_000.0, 0.0, 100_000.0) * h;
            vec![top(), line(&[(0.0, y), (cx, h), (w, y)])]
        }
        "textChevron" => {
            let y = part(1, 25_000.0, 0.0, 50_000.0) * h;
            vec![
                line(&[(0.0, y), (cx, 0.0), (w, y)]),
                line(&[(0.0, h), (cx, h - y), (w, h)]),
            ]
        }
        "textChevronInverted" => {
            let y = part(1, 75_000.0, 50_000.0, 100_000.0) * h;
            vec![
                line(&[(0.0, 0.0), (cx, h - y), (w, 0.0)]),
                line(&[(0.0, y), (cx, h), (w, y)]),
            ]
        }
        "textRingInside" | "textRingOutside" => {
            let r = part(1, 60_000.0, 50_000.0, 99_000.0) * h / 2.0;
            let s = if name == "textRingInside" {
                360.0
            } else {
                -360.0
            };
            vec![
                arc((cx, r), (cx, r), 180.0, s),
                arc((cx, h - r), (cx, r), 180.0, s),
            ]
        }
        "textArchUp" => vec![ring(1.0, over(angle(10_800_000.0)))],
        "textArchDown" => vec![ring(1.0, under(angle(0.0)))],
        "textCircle" => vec![ring(1.0, round(angle(10_819_944.0)))],
        "textButton" => {
            let a = angle(10_800_000.0);
            vec![
                ring(1.0, over(a)),
                line(&[(0.0, cy), (w, cy)]),
                ring(1.0, under(360.0 - a)),
            ]
        }
        "textArchUpPour" => {
            let (a, k) = (angle(10_800_000.0), part(2, 50_000.0, 0.0, 99_000.0));
            vec![ring(1.0, over(a)), ring(k, over(a))]
        }
        "textArchDownPour" => {
            let (a, k) = (angle(0.0), part(2, 50_000.0, 0.0, 99_000.0));
            vec![ring(k, under(a)), ring(1.0, under(a))]
        }
        "textCirclePour" => {
            let (a, k) = (angle(10_800_000.0), part(2, 50_000.0, 0.0, 99_000.0));
            vec![ring(1.0, round(a)), ring(k, round(a))]
        }
        "textButtonPour" => {
            let (a, k) = (angle(10_800_000.0), part(2, 50_000.0, 40_000.0, 100_000.0));
            let y = cy * (1.0 - k) / 2.0;
            let x = cx * (1.0 - k);
            vec![
                ring(1.0, over(a)),
                ring(k, over(a)),
                line(&[(x, cy - y), (w - x, cy - y)]),
                line(&[(x, cy + y), (w - x, cy + y)]),
                ring(k, under(360.0 - a)),
                ring(1.0, under(360.0 - a)),
            ]
        }
        "textCurveUp" | "textCurveDown" => {
            let y = part(1, 45_977.0, 0.0, 56_338.0) * h;
            let (a, b) = (w / 3.0, w * 2.0 / 3.0);
            let low = h - y * 3.0 / 8.0;
            let under = cubic(&[(0.0, low), (a, h + y / 8.0), (b, h + y / 8.0), (w, low)]);
            let over = if name == "textCurveUp" {
                [(0.0, y), (a, y * 1.25), (b, y * 0.75), (w, 0.0)]
            } else {
                [(0.0, 0.0), (a, y * 0.75), (b, y * 1.25), (w, y)]
            };
            vec![cubic(&over), under]
        }
        "textCanUp" => {
            let r = h - part(1, 85_714.0, 66_667.0, 100_000.0) * h;
            vec![
                arc((cx, r), (cx, r.max(1e-6)), 180.0, 180.0),
                arc((cx, h), (cx, r.max(1e-6)), 180.0, 180.0),
            ]
        }
        "textCanDown" => {
            let r = part(1, 14_286.0, 0.0, 33_333.0) * h;
            vec![
                arc((cx, 0.0), (cx, r.max(1e-6)), 180.0, -180.0),
                arc((cx, h - r), (cx, r.max(1e-6)), 180.0, -180.0),
            ]
        }
        "textWave1" => waves(1, 20_000.0, 12_500.0, true),
        "textWave2" => waves(1, 20_000.0, 12_500.0, false),
        "textDoubleWave1" => waves(2, 12_500.0, 6_250.0, true),
        "textWave4" => waves(2, 12_500.0, 6_250.0, false),
        "textInflate" | "textDeflate" => {
            let out = name == "textInflate";
            let most = if out { 20_000.0 } else { 37_500.0 };
            let y = part(1, 18_750.0, 0.0, most) * h;
            let (a, b) = (w / 3.0, w * 2.0 / 3.0);
            let (end, bow) = if out {
                (y, -y / 3.0)
            } else {
                (0.0, y * 4.0 / 3.0)
            };
            vec![
                cubic(&[(0.0, end), (a, bow), (b, bow), (w, end)]),
                cubic(&[(0.0, h - end), (a, h - bow), (b, h - bow), (w, h - end)]),
            ]
        }
        "textInflateBottom" => {
            let y = part(1, 81_250.0, 60_000.0, 100_000.0) * h;
            vec![top(), quad((0.0, y), (cx, 2.0 * h - y), (w, y))]
        }
        "textDeflateBottom" => {
            let y = part(1, 50_000.0, 6_250.0, 100_000.0) * h;
            vec![top(), quad((0.0, h), (cx, 2.0 * y - h), (w, h))]
        }
        "textInflateTop" => {
            let y = part(1, 18_750.0, 0.0, 50_000.0) * h;
            vec![quad((0.0, y), (cx, -y), (w, y)), bottom()]
        }
        "textDeflateTop" => {
            let y = part(1, 50_000.0, 0.0, 93_750.0) * h;
            vec![quad((0.0, 0.0), (cx, 2.0 * y), (w, 0.0)), bottom()]
        }
        "textDeflateInflate" => {
            let y = part(1, 35_000.0, 5_000.0, 95_000.0) * h;
            let bow = |end: f64, mid: f64| quad((0.0, end), (cx, 2.0 * mid - end), (w, end));
            vec![
                top(),
                bow(h * 0.45, y - h * 0.05),
                bow(h * 0.55, y + h * 0.05),
                bottom(),
            ]
        }
        "textDeflateInflateDeflate" => {
            let y = part(1, 25_000.0, 3_000.0, 47_000.0) * h;
            let bow = |end: f64, mid: f64| quad((0.0, end), (cx, 2.0 * mid - end), (w, end));
            vec![
                top(),
                bow(h * 0.30, y - h * 0.03),
                bow(h * 0.36, y + h * 0.03),
                bow(h * 0.63, h - y - h * 0.03),
                bow(h * 0.70, h - y + h * 0.03),
                bottom(),
            ]
        }
        "textFadeRight" => {
            let y = part(1, 33_333.0, 0.0, 49_999.0) * h;
            vec![line(&[(0.0, 0.0), (w, y)]), line(&[(0.0, h), (w, h - y)])]
        }
        "textFadeLeft" => {
            let y = part(1, 33_333.0, 0.0, 49_999.0) * h;
            vec![line(&[(0.0, y), (w, 0.0)]), line(&[(0.0, h - y), (w, h)])]
        }
        "textFadeUp" => {
            let x = part(1, 33_333.0, 0.0, 49_999.0) * w;
            vec![line(&[(x, 0.0), (w - x, 0.0)]), bottom()]
        }
        "textFadeDown" => {
            let x = part(1, 33_333.0, 0.0, 49_999.0) * w;
            vec![top(), line(&[(x, h), (w - x, h)])]
        }
        "textSlantUp" => {
            let y = part(1, 55_556.0, 0.0, 100_000.0) * h;
            vec![line(&[(0.0, y), (w, 0.0)]), line(&[(0.0, h), (w, h - y)])]
        }
        "textSlantDown" => {
            let y = part(1, 44_444.0, 28_569.0, 100_000.0) * h;
            vec![line(&[(0.0, 0.0), (w, h - y)]), line(&[(0.0, y), (w, h)])]
        }
        "textCascadeUp" => {
            let y = part(1, 44_444.0, 28_570.0, 100_000.0) * h;
            vec![
                line(&[(0.0, (h - y) / 4.0), (w, 0.0)]),
                line(&[(0.0, h), (w, y)]),
            ]
        }
        "textCascadeDown" => {
            let y = part(1, 44_444.0, 28_570.0, 100_000.0) * h;
            vec![
                line(&[(0.0, 0.0), (w, (h - y) / 4.0)]),
                line(&[(0.0, y), (w, h)]),
            ]
        }
        _ => return None,
    })
}

/// 老格式里的编号（136～175）叫什么，几个调整值换成多少。
pub fn old(kind: u16, adjust: &[Option<f64>]) -> Option<(&'static str, Vec<(String, i64)>)> {
    const NAMES: [&str; 40] = [
        "textPlain",
        "textStop",
        "textTriangle",
        "textTriangleInverted",
        "textChevron",
        "textChevronInverted",
        "textRingInside",
        "textRingOutside",
        "textArchUp",
        "textArchDown",
        "textCircle",
        "textButton",
        "textArchUpPour",
        "textArchDownPour",
        "textCirclePour",
        "textButtonPour",
        "textCurveUp",
        "textCurveDown",
        "textCascadeUp",
        "textCascadeDown",
        "textWave1",
        "textWave2",
        "textDoubleWave1",
        "textWave4",
        "textInflate",
        "textDeflate",
        "textInflateBottom",
        "textDeflateBottom",
        "textInflateTop",
        "textDeflateTop",
        "textDeflateInflate",
        "textDeflateInflateDeflate",
        "textFadeRight",
        "textFadeLeft",
        "textFadeUp",
        "textFadeDown",
        "textSlantUp",
        "textSlantDown",
        "textCanUp",
        "textCanDown",
    ];
    let i = usize::from(kind.checked_sub(136)?);
    let name = *NAMES.get(i)?;
    // 坐标按 21600 算，角度是十六位小数。
    let share = |v: f64| (v / 21_600.0 * 100_000.0).round() as i64;
    let turn = |v: f64| ((v / 65_536.0).rem_euclid(360.0) * 60_000.0).round() as i64;
    let mut out = Vec::new();
    for (k, v) in adjust.iter().enumerate().take(2) {
        let Some(v) = *v else { continue };
        let v = match (kind, k) {
            (144..=151, 0) => (1, turn(v)),
            (148..=151, 1) => (2, share(v * 2.0)),
            // 波浪先写歪多少，再写起伏多少。
            (156..=159, 0) => (2, share(v)),
            (156..=159, 1) => (1, share(v)),
            (_, 0) => (1, share(v)),
            _ => continue,
        };
        out.push((format!("adj{}", v.0), v.1));
    }
    Some((name, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(text: &str) -> Span {
        Span {
            text: text.into(),
            families: vec!["Arial".into()],
            bold: false,
            italic: false,
            size: 20.0,
            spacing: 0.0,
            fill: Fill::Solid(draw::Color::BLACK),
            line: None,
            shadow: None,
            under: false,
            strike: false,
        }
    }

    fn row(text: &str, side: f64) -> Row {
        Row {
            spans: vec![span(text)],
            side,
            ..Row::default()
        }
    }

    /// 画出来的轮廓占多大地方。
    fn ink(html: &str) -> Rect {
        html.split("<path d=\"")
            .skip(1)
            .map(|p| {
                let d = p.split('"').next().unwrap();
                BezPath::from_svg(d).unwrap().bounding_box()
            })
            .reduce(|a, b| a.union(b))
            .unwrap()
    }

    fn lay(name: &str, text: &str, side: f64, full: bool) -> Rect {
        let lines = preset(name, &Adjust::new(), 300.0, 100.0).unwrap();
        let g = Guides { lines, full };
        let html = draw(
            &[row(text, side)],
            &g,
            (300.0, 100.0),
            None,
            None,
            &mut Kit::new(None),
        );
        ink(&html.unwrap())
    }

    #[test]
    fn every_warp_is_known() {
        for kind in 136..=175 {
            let (name, _) = old(kind, &[]).unwrap();
            let lines = preset(name, &Adjust::new(), 300.0, 100.0).unwrap();
            assert!(lines.iter().all(|l| Rail::new(l).is_some()), "{name}");
            // 都没有跑到框外很远的地方去（绕一整圈的，字站在圈外）。
            let b = lay(name, "Word Art", 0.5, true);
            assert!(
                b.width() > 90.0 && b.x0 > -100.0 && b.x1 < 400.0,
                "{name} {b:?}"
            );
        }
        assert!(old(135, &[]).is_none() && old(176, &[]).is_none());
        assert!(preset("textNoShape", &Adjust::new(), 1.0, 1.0).is_none());
    }

    #[test]
    fn a_plain_one_fills_the_box() {
        let b = lay("textPlain", "Hxg", 0.0, false);
        for (a, b) in [(b.x0, 0.0), (b.y0, 0.0), (b.x1, 300.0), (b.y1, 100.0)] {
            assert!((a - b).abs() < 0.5, "{b}");
        }
    }

    #[test]
    fn letters_follow_the_line() {
        // 上拱：靠左的在左端的半高处，居中的在顶上。
        let b = lay("textArchUp", "II", 0.0, false);
        assert!(b.x1 < 60.0 && b.y0 > 25.0 && b.y1 < 51.0, "{b:?}");
        let b = lay("textArchUp", "II", 0.5, false);
        assert!((b.center().x - 150.0).abs() < 5.0 && b.y1 < 5.0, "{b:?}");
        // 下拱：字头朝里，坐在线上。
        let b = lay("textArchDown", "II", 0.5, false);
        assert!(b.y0 > 80.0 && b.y1 < 101.0, "{b:?}");
        // 太长的缩小到放得下。
        let b = lay("textArchUp", &"long ".repeat(30), 0.0, false);
        assert!(b.width() < 320.0);
    }

    #[test]
    fn rows_share_the_room() {
        let rows = [row("AAAA", 0.5), row("I", 0.5)];
        let lines = preset("textPlain", &Adjust::new(), 100.0, 100.0).unwrap();
        let g = Guides { lines, full: false };
        let html = draw(&rows, &g, (100.0, 100.0), None, None, &mut Kit::new(None)).unwrap();
        let b: Vec<Rect> = html
            .split("<path d=\"")
            .skip(1)
            .map(|p| ink(&format!("<path d=\"{p}")))
            .collect();
        assert!(b[0].y1 < b[1].y0);
        assert!(b[1].width() < 20.0 && (b[1].center().x - 50.0).abs() < 2.0);
        // 藏着的字还找得到。
        assert!(html.contains(">AAAA</text>") && html.contains(">I</text>"));
    }

    /// 立体的字：轮廓之外还有侧面，段落照样换行、靠边，字找得到、念得出。
    #[test]
    fn solid_text_keeps_its_lines() {
        let depth = Depth::sample(
            r#"<scene3d><camera prst="obliqueTopRight"/><lightRig rig="threePt" dir="t"/></scene3d><sp3d extrusionH="127000"/>"#,
        );
        let show = |text: &str, side: f64, wraps: bool, anchor: f64| {
            let solid = Solid {
                depth: &depth,
                place: Place {
                    x: 0.0,
                    y: 0.0,
                    w: 200.0,
                    h: 100.0,
                    turn: 0.0,
                    flip_h: false,
                    flip_v: false,
                },
                at: (0.0, 0.0),
            };
            let rows = [row(text, side)];
            let kit = &mut Kit::new(None);
            flat(&rows, (200.0, 100.0), (wraps, anchor), None, &solid, kit).unwrap()
        };
        // 侧面在前一段，正面在摆好的那一段里。
        let face = |html: &str| ink(html.rsplit("<div class=\"s\"").next().unwrap());
        let one = show("Solid", 0.0, true, 0.0);
        assert!(one.matches("<path").count() > 2, "有侧面");
        assert!(one.contains(">Solid</text>"));
        assert!(face(&one).x0 < 5.0 && face(&one).y1 < 25.0);
        let end = show("Solid", 1.0, true, 1.0);
        assert!(face(&end).x1 > 195.0 && face(&end).y0 > 75.0);
        // 一行放不下的换行；说了不换的，伸到框外面去。
        let long = "Solid words wrap at the edge";
        let (wrapped, straight) = (show(long, 0.0, true, 0.0), show(long, 0.0, false, 0.0));
        assert!(face(&wrapped).x1 <= 201.0 && face(&wrapped).y1 > 25.0);
        assert!(face(&straight).x1 > 210.0 && face(&straight).y1 < 25.0);
    }

    #[test]
    fn old_numbers() {
        let (name, v) = old(156, &[Some(0.0), Some(2700.0)]).unwrap();
        assert_eq!(name, "textWave1");
        assert_eq!(v, [("adj2".into(), 0), ("adj1".into(), 12_500)]);
        let (_, v) = old(144, &[Some(-11_796_480.0)]).unwrap();
        assert_eq!(v, [("adj1".into(), 10_800_000)]);
    }
}
