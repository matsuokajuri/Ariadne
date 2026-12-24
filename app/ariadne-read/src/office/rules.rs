//! 条件格式：什么时候变色、数据条、色阶、图标。

use std::collections::HashMap;
use std::f64::consts::{FRAC_PI_2, PI};
use std::sync::OnceLock;

use specular_drawpage::kurbo::{Affine, BezPath, Circle, Point, Rect, Shape, Stroke};
use specular_drawpage::{Op, Paint};

use super::formula::{self, Formula, Value as Answer};
use super::grid::{Area, Book, Tab, Value};
use crate::page::{Mark, Rgba};

/// 满足以后怎么变。
/// 一根数据条：根在哪、梢在哪、零在哪（占格子宽的比例）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    pub from: f64,
    pub to: f64,
    /// 画竖着的零线：位置和颜色。
    pub axis: Option<(f64, Rgba)>,
    pub color: Rgba,
    pub edge: Option<Rgba>,
    /// 从根到梢越来越淡。
    pub fade: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Effect {
    /// 套第几个改动。
    Diff(u32),
    Fill(Rgba),
    Bar {
        bar: Bar,
        bare: bool,
    },
    Icon {
        set: u8,
        at: u8,
        bare: bool,
    },
    /// 满足了，但没写变成什么样。
    Nothing,
}

/// 数据条的零线。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    None,
    /// 有负数才有，按比例定位置。
    Auto,
    Middle,
}

/// 色阶、数据条、图标的一个界限。
#[derive(Debug)]
pub enum Mark3 {
    Min,
    Max,
    /// 最小值，但至少画到零。
    Low,
    High,
    Number(f64),
    Percent(f64),
    Percentile(f64),
    Formula(Formula),
}

#[derive(Debug)]
pub enum Test {
    /// 和一两个值比：`between`、`equal`……
    Compare(String, Formula, Option<Formula>),
    Expression(Formula),
    /// 前（后）几名，或者百分之几。
    Top {
        rank: f64,
        percent: bool,
        bottom: bool,
    },
    Average {
        above: bool,
        equal: bool,
        spread: f64,
    },
    Repeated {
        unique: bool,
    },
    /// 文字包含、不包含、开头是、结尾是。
    Text(TextTest, String),
    Blank(bool),
    Broken(bool),
    Scale(Vec<(Mark3, Rgba)>),
    Bar {
        low: Mark3,
        high: Mark3,
        /// 正数、负数的颜色和边。
        colors: [(Rgba, Option<Rgba>); 2],
        axis: Axis,
        ink: Rgba,
        range: (f64, f64),
        fade: bool,
        /// 从右往左画。
        back: bool,
        bare: bool,
    },
    Icons {
        marks: Vec<(Mark3, bool)>,
        set: u8,
        reverse: bool,
        bare: bool,
        own: Vec<(u8, u8)>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextTest {
    Contains,
    Lacks,
    Begins,
    Ends,
}

#[derive(Debug)]
pub struct Rule {
    pub areas: Vec<Area>,
    pub order: i32,
    pub stop: bool,
    pub test: Test,
    pub diff: Option<u32>,
    pub seen: OnceLock<Seen>,
}

/// 整片区域里的数，用到时统计一次。
#[derive(Debug, Default)]
pub struct Seen {
    /// 从小到大。
    numbers: Vec<f64>,
    mean: f64,
    spread: f64,
    times: HashMap<String, u32>,
}

fn key(v: &Answer) -> Option<String> {
    match v {
        Answer::Number(n) => Some(format!("n{n}")),
        Answer::Text(t) if !t.is_empty() => Some(format!("t{}", t.to_lowercase())),
        Answer::Bool(b) => Some(format!("b{b}")),
        _ => None,
    }
}

impl Rule {
    pub fn covers(&self, r: u32, c: u32) -> bool {
        self.areas.iter().any(|a| a.has(r, c))
    }

    fn seen(&self, book: &Book, tab: &Tab) -> &Seen {
        self.seen.get_or_init(|| {
            let mut s = Seen::default();
            let count = matches!(self.test, Test::Repeated { .. });
            for a in &self.areas {
                let from = tab.rows.partition_point(|r| r.n < a.r0);
                for row in tab.rows[from..].iter().take_while(|r| r.n <= a.r1) {
                    for cell in row
                        .cells
                        .iter()
                        .filter(|c| (a.c0..=a.c1).contains(&u32::from(c.col)))
                    {
                        let v = value(book, tab, row.n, u32::from(cell.col));
                        if let Answer::Number(n) = v {
                            s.numbers.push(n);
                        }
                        if count && let Some(k) = key(&v) {
                            *s.times.entry(k).or_default() += 1;
                        }
                    }
                }
            }
            s.numbers.sort_by(f64::total_cmp);
            let n = s.numbers.len().max(1) as f64;
            s.mean = s.numbers.iter().sum::<f64>() / n;
            s.spread = (s.numbers.iter().map(|v| (v - s.mean).powi(2)).sum::<f64>() / n).sqrt();
            s
        })
    }

    fn mark(&self, m: &Mark3, book: &Book, tab: &Tab, r: u32, c: u32) -> Option<f64> {
        let all = || &self.seen(book, tab).numbers;
        let (lo, hi) = (*all().first()?, *all().last()?);
        Some(match m {
            Mark3::Min => lo,
            Mark3::Max => hi,
            Mark3::Low => lo.min(0.0),
            Mark3::High => hi.max(0.0),
            Mark3::Number(v) => *v,
            Mark3::Percent(p) => lo + (hi - lo) * p / 100.0,
            Mark3::Percentile(p) => {
                let v = all();
                let k = (p / 100.0).clamp(0.0, 1.0) * (v.len() - 1) as f64;
                let i = k.floor() as usize;
                v[i] + (v.get(i + 1).unwrap_or(&v[i]) - v[i]) * k.fract()
            }
            Mark3::Formula(f) => match formula::evaluate(f, book, tab, r, c)? {
                Answer::Number(v) => v,
                _ => return None,
            },
        })
    }

    /// 这一格满足就给出变成什么样。
    pub fn check(&self, book: &Book, tab: &Tab, r: u32, c: u32) -> Option<Effect> {
        let v = value(book, tab, r, c);
        let hit = match &self.test {
            Test::Compare(op, a, b) => {
                let a = formula::evaluate(a, book, tab, r, c)?;
                let b = b
                    .as_ref()
                    .and_then(|b| formula::evaluate(b, book, tab, r, c));
                compare(op, &v, &a, b.as_ref())
            }
            Test::Expression(f) => formula::holds(f, book, tab, r, c),
            Test::Top {
                rank,
                percent,
                bottom,
            } => {
                let Answer::Number(v) = v else { return None };
                let all = &self.seen(book, tab).numbers;
                let k = if *percent {
                    (all.len() as f64 * rank / 100.0).floor().max(1.0)
                } else {
                    *rank
                } as usize;
                let k = k.clamp(1, all.len());
                if *bottom {
                    v <= all[k - 1]
                } else {
                    v >= all[all.len() - k]
                }
            }
            Test::Average {
                above,
                equal,
                spread,
            } => {
                let Answer::Number(v) = v else { return None };
                let s = self.seen(book, tab);
                let line = s.mean + s.spread * spread * if *above { 1.0 } else { -1.0 };
                (if *above { v > line } else { v < line }) || *equal && (v - line).abs() < 1e-12
            }
            Test::Repeated { unique } => {
                let n = *self.seen(book, tab).times.get(&key(&v)?)?;
                (n == 1) == *unique
            }
            Test::Text(how, what) => {
                let t = match &v {
                    Answer::Text(t) => t.to_lowercase(),
                    Answer::Number(n) => super::format::general(*n),
                    _ => String::new(),
                };
                let w = what.to_lowercase();
                match how {
                    TextTest::Contains => formula::matches_text(&format!("*{w}*"), &t),
                    TextTest::Lacks => !formula::matches_text(&format!("*{w}*"), &t),
                    TextTest::Begins => formula::matches_text(&format!("{w}*"), &t),
                    TextTest::Ends => formula::matches_text(&format!("*{w}"), &t),
                }
            }
            Test::Blank(want) => {
                let blank = match &v {
                    Answer::Blank => true,
                    Answer::Text(t) => t.trim().is_empty(),
                    _ => false,
                };
                blank == *want
            }
            Test::Broken(want) => matches!(v, Answer::Error(_)) == *want,
            Test::Scale(stops) => {
                let Answer::Number(v) = v else { return None };
                let at: Vec<(f64, Rgba)> = stops
                    .iter()
                    .map(|(m, c2)| Some((self.mark(m, book, tab, r, c)?, *c2)))
                    .collect::<Option<_>>()?;
                return Some(Effect::Fill(blend(&at, v)?));
            }
            Test::Bar {
                low,
                high,
                colors,
                axis,
                ink,
                range,
                fade,
                back,
                bare,
            } => {
                let Answer::Number(v) = v else { return None };
                let (mut lo, mut hi) = (
                    self.mark(low, book, tab, r, c)?,
                    self.mark(high, book, tab, r, c)?,
                );
                if *axis == Axis::Middle {
                    hi = hi.abs().max(lo.abs());
                    lo = -hi;
                }
                if hi <= lo {
                    return None;
                }
                let share = |v: f64| ((v - lo) / (hi - lo)).clamp(0.0, 1.0);
                let (from, to, line) = if *axis != Axis::None && lo < 0.0 {
                    let zero = share(0.0);
                    (zero, share(v), (hi > 0.0).then_some((zero, *ink)))
                } else {
                    (0.0, range.0 + (range.1 - range.0) * share(v), None)
                };
                let turn = |x: f64| if *back { 1.0 - x } else { x };
                let (color, edge) = colors[usize::from(v < 0.0)];
                return Some(Effect::Bar {
                    bar: Bar {
                        from: turn(from),
                        to: turn(to),
                        axis: line.map(|l| (turn(l.0), l.1)),
                        color,
                        edge,
                        fade: *fade,
                    },
                    bare: *bare,
                });
            }
            Test::Icons {
                marks,
                set,
                reverse,
                bare,
                own,
            } => {
                let Answer::Number(v) = v else { return None };
                let mut i = 0;
                for (k, (m, ge)) in marks.iter().enumerate() {
                    let m = self.mark(m, book, tab, r, c)?;
                    if v > m || *ge && (v - m).abs() <= m.abs() * 1e-12 {
                        i = k;
                    }
                }
                let i = if *reverse { marks.len() - 1 - i } else { i };
                if let Some(&(set, at)) = own.get(i) {
                    return Some(if set == NO_ICON {
                        Effect::Nothing
                    } else {
                        Effect::Icon {
                            set,
                            at,
                            bare: *bare,
                        }
                    });
                }
                return Some(Effect::Icon {
                    set: *set,
                    at: i as u8,
                    bare: *bare,
                });
            }
        };
        hit.then(|| self.diff.map_or(Effect::Nothing, Effect::Diff))
    }
}

fn value(book: &Book, tab: &Tab, r: u32, c: u32) -> Answer {
    match tab.cell(r, c).map(|c| &c.value) {
        None | Some(Value::Blank) => Answer::Blank,
        Some(Value::Number(v)) => Answer::Number(*v),
        Some(Value::Text(t)) => Answer::Text(t.text.to_string()),
        Some(Value::Bool(b)) => Answer::Bool(*b),
        Some(Value::Error(e)) => Answer::Error(formula::error(e)),
        Some(Value::Formula(f)) => formula::evaluate(f, book, tab, r, c).unwrap_or(Answer::Blank),
    }
}

fn compare(op: &str, v: &Answer, a: &Answer, b: Option<&Answer>) -> bool {
    use std::cmp::Ordering;
    let cmp = |x: &Answer, y: &Answer| -> Option<Ordering> {
        Some(match (x, y) {
            (Answer::Blank, Answer::Number(y)) => 0.0f64.total_cmp(y),
            (Answer::Number(x), Answer::Blank) => x.total_cmp(&0.0),
            (Answer::Number(x), Answer::Number(y)) => x.partial_cmp(y)?,
            (Answer::Blank, Answer::Text(y)) => "".cmp(y.as_str()),
            (Answer::Text(x), Answer::Text(y)) => x.to_lowercase().cmp(&y.to_lowercase()),
            (Answer::Text(_), Answer::Number(_)) => Ordering::Greater,
            (Answer::Bool(x), Answer::Bool(y)) => x.cmp(y),
            _ => return None,
        })
    };
    let first = cmp(v, a);
    let is = |o: Option<Ordering>, f: fn(Ordering) -> bool| o.is_some_and(f);
    match op {
        "equal" => is(first, Ordering::is_eq),
        "notEqual" => !is(first, Ordering::is_eq),
        "greaterThan" => is(first, Ordering::is_gt),
        "greaterThanOrEqual" => is(first, Ordering::is_ge),
        "lessThan" => is(first, Ordering::is_lt),
        "lessThanOrEqual" => is(first, Ordering::is_le),
        "between" | "notBetween" => {
            let Some(b) = b else { return false };
            let (lo, hi) = if is(cmp(a, b), Ordering::is_gt) {
                (b, a)
            } else {
                (a, b)
            };
            let inside = is(cmp(v, lo), Ordering::is_ge) && is(cmp(v, hi), Ordering::is_le);
            inside == (op == "between")
        }
        _ => false,
    }
}

fn blend(at: &[(f64, Rgba)], v: f64) -> Option<Rgba> {
    let first = at.first()?;
    if v <= first.0 {
        return Some(first.1);
    }
    for w in at.windows(2) {
        let ((a, ca), (b, cb)) = (w[0], w[1]);
        if v <= b {
            let k = if b > a { (v - a) / (b - a) } else { 1.0 };
            let mix = |i: usize| {
                (f64::from(ca[i]) + (f64::from(cb[i]) - f64::from(ca[i])) * k).round() as u8
            };
            return Some([mix(0), mix(1), mix(2), 255]);
        }
    }
    at.last().map(|l| l.1)
}

// ---- 图标 ----

const RED: Rgba = [224, 67, 67, 255];
const YELLOW: Rgba = [234, 176, 32, 255];
const GREEN: Rgba = [62, 163, 90, 255];
const GRAY: Rgba = [118, 122, 128, 255];
const BLACK: Rgba = [64, 64, 66, 255];
const PINK: Rgba = [240, 160, 156, 255];
const BLUE: Rgba = [68, 119, 189, 255];
const PALE: Rgba = [205, 208, 213, 255];
pub const NO_ICON: u8 = 255;

const SETS: [&str; 20] = [
    "3Arrows",
    "3ArrowsGray",
    "3Flags",
    "3TrafficLights1",
    "3TrafficLights2",
    "3Signs",
    "3Symbols",
    "3Symbols2",
    "4Arrows",
    "4ArrowsGray",
    "4RedToBlack",
    "4Rating",
    "4TrafficLights",
    "5Arrows",
    "5ArrowsGray",
    "5Rating",
    "5Quarters",
    "3Stars",
    "3Triangles",
    "5Boxes",
];

pub fn icon_set(name: &str) -> u8 {
    if name == "NoIcons" {
        return NO_ICON;
    }
    SETS.iter().position(|s| *s == name).unwrap_or(3) as u8
}

pub fn icon(set: u8, at: u8, r: Rect, out: &mut Vec<Mark>) {
    let Some(name) = SETS.get(usize::from(set)) else {
        return;
    };
    let n = name.as_bytes()[0] - b'0';
    let at = at.min(n - 1);
    let c = r.center();
    let half = r.width() / 2.0;
    // 图形都在 -1..1 的方框里画，再放到格子里。
    let m = Affine::translate((c.x, c.y)) * Affine::scale(half);
    let mut fill = |p: BezPath, color: Rgba| {
        out.push(Mark::Op(Op::Fill {
            path: m * p,
            even_odd: false,
            paint: Paint::Solid(color),
        }));
    };
    let poly = |v: &[(f64, f64)]| {
        let mut p = BezPath::new();
        for (i, q) in v.iter().enumerate() {
            if i == 0 { p.move_to(*q) } else { p.line_to(*q) }
        }
        p.close_path();
        p
    };
    let disc = |k: f64| Circle::new((0.0, 0.0), k).to_path(0.01);
    let three = [RED, YELLOW, GREEN][usize::from(at).min(2)];
    match *name {
        "3Arrows" | "3ArrowsGray" | "4Arrows" | "4ArrowsGray" | "5Arrows" | "5ArrowsGray" => {
            // 向右的箭头转个角度。
            let turn = match (n, at) {
                (_, 0) => FRAC_PI_2,
                (3, 1) | (5, 2) => 0.0,
                (4 | 5, 1) => PI / 4.0,
                (_, k) if k == n - 1 => -FRAC_PI_2,
                _ => -PI / 4.0,
            };
            let color = if name.ends_with("Gray") {
                GRAY
            } else if at == 0 {
                RED
            } else if at == n - 1 {
                GREEN
            } else {
                YELLOW
            };
            let p = poly(&[
                (-0.85, -0.3),
                (0.05, -0.3),
                (0.05, -0.8),
                (0.9, 0.0),
                (0.05, 0.8),
                (0.05, 0.3),
                (-0.85, 0.3),
            ]);
            fill(Affine::rotate(turn) * p, color);
        }
        "3Flags" => {
            fill(poly(&[(-0.55, -0.85), (0.8, -0.35), (-0.55, 0.15)]), three);
            fill(
                poly(&[(-0.7, -0.9), (-0.52, -0.9), (-0.52, 0.9), (-0.7, 0.9)]),
                GRAY,
            );
        }
        "3TrafficLights1" => fill(disc(0.82), three),
        "3TrafficLights2" => {
            fill(
                Rect::new(-0.92, -0.92, 0.92, 0.92)
                    .to_rounded_rect(0.25)
                    .to_path(0.01),
                BLACK,
            );
            fill(disc(0.66), three);
        }
        "4TrafficLights" => fill(disc(0.82), [BLACK, RED, YELLOW, GREEN][usize::from(at)]),
        "4RedToBlack" => fill(disc(0.82), [BLACK, GRAY, PINK, RED][usize::from(at)]),
        "3Signs" => match at {
            0 => fill(
                poly(&[(0.0, -0.9), (0.9, 0.0), (0.0, 0.9), (-0.9, 0.0)]),
                RED,
            ),
            1 => fill(poly(&[(0.0, -0.85), (0.92, 0.8), (-0.92, 0.8)]), YELLOW),
            _ => fill(disc(0.82), GREEN),
        },
        "3Symbols" | "3Symbols2" => {
            let round = *name == "3Symbols";
            if round {
                fill(disc(0.9), three);
            }
            let ink = if round { [255, 255, 255, 255] } else { three };
            let k = if round { 0.62 } else { 1.0 };
            let mut p = BezPath::new();
            match at {
                0 => {
                    p.move_to((-0.55, -0.55));
                    p.line_to((0.55, 0.55));
                    p.move_to((0.55, -0.55));
                    p.line_to((-0.55, 0.55));
                }
                1 => {
                    p.move_to((0.0, -0.7));
                    p.line_to((0.0, 0.2));
                    p.move_to((0.0, 0.62));
                    p.line_to((0.0, 0.66));
                }
                _ => {
                    p.move_to((-0.6, 0.05));
                    p.line_to((-0.15, 0.5));
                    p.line_to((0.65, -0.45));
                }
            }
            let stroke =
                Stroke::new(0.3 * k * half).with_caps(specular_drawpage::kurbo::Cap::Round);
            out.push(Mark::Op(Op::Stroke {
                path: m * Affine::scale(k) * p,
                stroke,
                paint: Paint::Solid(ink),
            }));
        }
        "4Rating" | "5Rating" => {
            for i in 0..4u8 {
                let x = -0.85 + f64::from(i) * 0.45;
                let h = 0.4 + f64::from(i) * 0.4;
                let on = if n == 4 { i <= at } else { i < at };
                fill(
                    Rect::new(x, 0.85 - h, x + 0.34, 0.85).to_path(0.01),
                    if on { BLUE } else { PALE },
                );
            }
        }
        "5Quarters" => {
            // 越大涂得越少。
            fill(disc(0.85), BLACK);
            let empty = f64::from(at) / 4.0;
            if at == 4 {
                fill(disc(0.72), [255, 255, 255, 255]);
            } else if at > 0 {
                let mut p = BezPath::new();
                p.move_to((0.0, 0.0));
                p.line_to((0.0, -0.72));
                let arc = specular_drawpage::kurbo::Arc::new(
                    (0.0, 0.0),
                    (0.72, 0.72),
                    -FRAC_PI_2,
                    -empty * 2.0 * PI,
                    0.0,
                );
                p.extend(arc.append_iter(0.01));
                p.close_path();
                fill(p, [255, 255, 255, 255]);
            }
        }
        "3Stars" => {
            let star = |k: f64| {
                let v: Vec<(f64, f64)> = (0..10)
                    .map(|i| {
                        let a = f64::from(i) * PI / 5.0 - FRAC_PI_2;
                        let r = if i % 2 == 0 { k } else { k * 0.42 };
                        (a.cos() * r, a.sin() * r + 0.06)
                    })
                    .collect();
                poly(&v)
            };
            fill(star(0.95), YELLOW);
            if at < 2 {
                fill(star(0.68), [255, 255, 255, 255]);
            }
            if at == 1 {
                let s = star(0.68);
                let left = Rect::new(-1.0, -1.0, 0.0, 1.0).to_path(0.01);
                out.push(Mark::Op(Op::PushClip {
                    path: m * left,
                    even_odd: false,
                }));
                out.push(Mark::Op(Op::Fill {
                    path: m * s,
                    even_odd: false,
                    paint: Paint::Solid(YELLOW),
                }));
                out.push(Mark::Op(Op::Pop));
            }
        }
        "3Triangles" => match at {
            0 => fill(poly(&[(-0.85, -0.4), (0.85, -0.4), (0.0, 0.6)]), RED),
            1 => fill(Rect::new(-0.8, -0.2, 0.8, 0.2).to_path(0.01), YELLOW),
            _ => fill(poly(&[(-0.85, 0.4), (0.85, 0.4), (0.0, -0.6)]), GREEN),
        },
        _ => {
            // 五格方块：填几个。
            for i in 0..4u8 {
                let p = Point::new(f64::from(i % 2) * 0.9 - 0.85, 0.05 - f64::from(i / 2) * 0.9);
                fill(
                    Rect::new(p.x, p.y, p.x + 0.8, p.y + 0.8).to_path(0.01),
                    if i < at { BLUE } else { PALE },
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_between_marks() {
        let s = [(0.0, [0, 0, 0, 255]), (10.0, [100, 200, 50, 255])];
        assert_eq!(blend(&s, 5.0), Some([50, 100, 25, 255]));
        assert_eq!(blend(&s, -1.0), Some([0, 0, 0, 255]));
        assert_eq!(blend(&s, 99.0), Some([100, 200, 50, 255]));
    }

    #[test]
    fn comparisons() {
        let n = Answer::Number;
        assert!(compare("between", &n(5.0), &n(9.0), Some(&n(1.0))));
        assert!(compare("lessThan", &Answer::Blank, &n(1.0), None));
        assert!(compare(
            "equal",
            &Answer::Text("OK".into()),
            &Answer::Text("ok".into()),
            None
        ));
        assert!(!compare("greaterThan", &n(1.0), &n(1.0), None));
    }
}
