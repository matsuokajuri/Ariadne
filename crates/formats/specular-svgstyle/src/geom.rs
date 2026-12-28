//! Transforms, outlines and how much room shapes take.

use svgtypes::{PathParser, PathSegment, SimplePathSegment, SimplifyingPathParser};

use crate::css::{split, words};
use crate::value::{Kind, Unit, angle, length, measure, short};

/// `a b c d e f` as in `matrix()`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Matrix(pub [f64; 6]);

impl Matrix {
    pub const ONE: Matrix = Matrix([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    pub fn shift(x: f64, y: f64) -> Matrix {
        Matrix([1.0, 0.0, 0.0, 1.0, x, y])
    }

    pub fn turn(deg: f64) -> Matrix {
        let (s, c) = crate::value::turned(deg).to_radians().sin_cos();
        Matrix([c, s, -s, c, 0.0, 0.0])
    }

    /// First `inner`, then `self`.
    pub fn over(self, inner: Matrix) -> Matrix {
        let (m, n) = (self.0, inner.0);
        Matrix([
            m[0] * n[0] + m[2] * n[1],
            m[1] * n[0] + m[3] * n[1],
            m[0] * n[2] + m[2] * n[3],
            m[1] * n[2] + m[3] * n[3],
            m[0] * n[4] + m[2] * n[5] + m[4],
            m[1] * n[4] + m[3] * n[5] + m[5],
        ])
    }

    /// Around the point `x`, `y` instead of the origin.
    pub fn around(self, x: f64, y: f64) -> Matrix {
        Matrix::shift(x, y).over(self).over(Matrix::shift(-x, -y))
    }

    pub fn at(self, x: f64, y: f64) -> (f64, f64) {
        let m = self.0;
        (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
    }

    pub fn css(self) -> String {
        let all = self.0.map(short);
        format!("matrix({})", all.join(" "))
    }
}

/// One function of a transform.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    Move(f64, f64),
    Scale(f64, f64),
    Turn(f64),
    /// Around the axes in the plane: only the width or the height changes, seen from far away.
    TurnX(f64),
    TurnY(f64),
    Skew(f64, f64),
    Matrix(Matrix),
}

impl Op {
    pub fn matrix(self) -> Matrix {
        let cos = |a: f64| a.to_radians().cos();
        let tan = |a: f64| a.to_radians().tan();
        match self {
            Op::Move(x, y) => Matrix::shift(x, y),
            Op::Scale(x, y) => Matrix([x, 0.0, 0.0, y, 0.0, 0.0]),
            Op::Turn(a) => Matrix::turn(a),
            Op::TurnX(a) => Matrix([1.0, 0.0, 0.0, cos(a), 0.0, 0.0]),
            Op::TurnY(a) => Matrix([cos(a), 0.0, 0.0, 1.0, 0.0, 0.0]),
            Op::Skew(x, y) => Matrix([1.0, tan(y), tan(x), 1.0, 0.0, 0.0]),
            Op::Matrix(m) => m,
        }
    }

    /// The function of this kind that does nothing.
    fn idle(self) -> Op {
        match self {
            Op::Move(..) => Op::Move(0.0, 0.0),
            Op::Scale(..) => Op::Scale(1.0, 1.0),
            Op::Turn(_) => Op::Turn(0.0),
            Op::TurnX(_) => Op::TurnX(0.0),
            Op::TurnY(_) => Op::TurnY(0.0),
            Op::Skew(..) => Op::Skew(0.0, 0.0),
            Op::Matrix(_) => Op::Matrix(Matrix::ONE),
        }
    }
}

pub fn product(ops: &[Op]) -> Matrix {
    ops.iter().fold(Matrix::ONE, |m, o| m.over(o.matrix()))
}

/// The functions of a `transform` in CSS, which wants units on everything but zero.
pub fn styled(s: &str, unit: &Unit, size: (f64, f64)) -> Option<Vec<Op>> {
    for part in s.split_inclusive(')') {
        let Some((name, args)) = part.split_once('(') else {
            continue;
        };
        let name = name.trim_matches([' ', ',', '\n', '\t', '\r']);
        let name = name.to_ascii_lowercase();
        let moves = name.starts_with("translate");
        let turns = name.starts_with("skew") || name.starts_with("rotate") && name != "rotate3d";
        if (moves || turns)
            && !args.contains('(')
            && args.trim_end_matches(')').split(',').any(|a| {
                let got = measure(a, unit);
                got.is_none_or(|(v, k)| k == Kind::Number && v != 0.0)
            })
        {
            return None;
        }
    }
    transform(s, unit, size)
}

/// The functions of a `transform`, of CSS or of the attribute. `size` is what percentages are
/// of.
pub fn transform(s: &str, unit: &Unit, size: (f64, f64)) -> Option<Vec<Op>> {
    let mut s = s.trim();
    let mut out = Vec::new();
    if s.eq_ignore_ascii_case("none") {
        return Some(out);
    }
    while !s.is_empty() {
        let (name, rest) = s.split_once('(')?;
        let mut depth = 1;
        let end = rest.find(|c| {
            depth += i32::from(c == '(') - i32::from(c == ')');
            depth == 0
        })?;
        let args = &rest[..end];
        s = rest[end + 1..].trim_start_matches([' ', ',', '\n', '\t', '\r']);
        let args = match args.contains("calc") || args.contains(',') {
            true => split(args, b',').into_iter().flat_map(words).collect(),
            false => words(args),
        };
        // `translate(10-5)` is two numbers in the attribute.
        let mut loose = Vec::new();
        if args.iter().any(|a| measure(a, unit).is_none()) {
            loose = svgtypes::NumberListParser::from(&rest[..end])
                .collect::<Result<Vec<f64>, _>>()
                .ok()?;
        }
        let n = if loose.is_empty() {
            args.len()
        } else {
            loose.len()
        };
        let get = |i: usize, whole: f64| match loose.get(i) {
            Some(v) => Some(*v),
            None => length(args.get(i)?, &unit.of(whole)),
        };
        let num = |i: usize| get(i, 1.0);
        let turn = |i: usize| match loose.get(i) {
            Some(v) => Some(*v),
            None => angle(args.get(i)?),
        };
        let op = match name.trim().to_ascii_lowercase().as_str() {
            "translate" | "translate3d" => Op::Move(get(0, size.0)?, get(1, size.1).unwrap_or(0.0)),
            "translatex" => Op::Move(get(0, size.0)?, 0.0),
            "translatey" => Op::Move(0.0, get(0, size.1)?),
            "scale" | "scale3d" => {
                let x = num(0)?;
                Op::Scale(x, num(1).unwrap_or(x))
            }
            "scalex" => Op::Scale(num(0)?, 1.0),
            "scaley" => Op::Scale(1.0, num(0)?),
            "rotate" if n == 3 => {
                let (x, y) = (num(1)?, num(2)?);
                out.extend([Op::Move(x, y), Op::Turn(turn(0)?), Op::Move(-x, -y)]);
                continue;
            }
            "rotate" | "rotatez" => Op::Turn(turn(0)?),
            "rotatex" => Op::TurnX(turn(0)?),
            "rotatey" => Op::TurnY(turn(0)?),
            "rotate3d" => {
                let (x, y, z, a) = (num(0)?, num(1)?, num(2)?, turn(3)?);
                match (x != 0.0, y != 0.0, z != 0.0) {
                    (true, false, false) => Op::TurnX(a),
                    (false, true, false) => Op::TurnY(a),
                    (false, false, _) => Op::Turn(a * z.signum()),
                    _ => Op::Matrix(about([x, y, z], a)),
                }
            }
            "skew" => Op::Skew(turn(0)?, turn(1).unwrap_or(0.0)),
            "skewx" => Op::Skew(turn(0)?, 0.0),
            "skewy" => Op::Skew(0.0, turn(0)?),
            "matrix" => {
                let mut m = [0.0; 6];
                for (i, m) in m.iter_mut().enumerate() {
                    *m = num(i)?;
                }
                Op::Matrix(Matrix(m))
            }
            "matrix3d" => {
                let mut m = [0.0; 6];
                for (m, i) in m.iter_mut().zip([0, 1, 4, 5, 12, 13]) {
                    *m = num(i)?;
                }
                Op::Matrix(Matrix(m))
            }
            // Depth alone changes nothing here.
            "translatez" | "scalez" | "perspective" => continue,
            _ => return None,
        };
        out.push(op);
    }
    Some(out)
}

/// Turned by `deg` about an axis in space, seen from the front.
fn about(axis: [f64; 3], deg: f64) -> Matrix {
    let len = axis.iter().map(|a| a * a).sum::<f64>().sqrt();
    let [x, y, z] = axis.map(|a| a / len);
    let (s, c) = deg.to_radians().sin_cos();
    let k = 1.0 - c;
    Matrix([
        c + x * x * k,
        y * x * k + z * s,
        x * y * k - z * s,
        c + y * y * k,
        0.0,
        0.0,
    ])
}

/// `t` of the way from one transform to another: function by function while they are alike,
/// the rest as matrices.
pub fn between(a: &[Op], b: &[Op], t: f64) -> Vec<Op> {
    let mix = |a: f64, b: f64| a + (b - a) * t;
    let mut out = Vec::new();
    for i in 0..a.len().max(b.len()) {
        let (x, y) = match (a.get(i), b.get(i)) {
            (Some(a), Some(b)) => (*a, *b),
            (Some(a), None) => (*a, a.idle()),
            (None, Some(b)) => (b.idle(), *b),
            (None, None) => break,
        };
        out.push(match (x, y) {
            (Op::Move(a, b), Op::Move(c, d)) => Op::Move(mix(a, c), mix(b, d)),
            (Op::Scale(a, b), Op::Scale(c, d)) => Op::Scale(mix(a, c), mix(b, d)),
            (Op::Turn(a), Op::Turn(b)) => Op::Turn(mix(a, b)),
            (Op::TurnX(a), Op::TurnX(b)) => Op::TurnX(mix(a, b)),
            (Op::TurnY(a), Op::TurnY(b)) => Op::TurnY(mix(a, b)),
            (Op::Skew(a, b), Op::Skew(c, d)) => Op::Skew(mix(a, c), mix(b, d)),
            _ => {
                let rest = |o: &[Op]| product(o.get(i..).unwrap_or_default());
                out.push(Op::Matrix(mixed(rest(a), rest(b), t)));
                break;
            }
        });
    }
    out
}

/// Between two matrices: the shift, turn, scale and skew each on their own.
fn mixed(a: Matrix, b: Matrix, t: f64) -> Matrix {
    struct Parts {
        shift: (f64, f64),
        turn: f64,
        scale: (f64, f64),
        skew: f64,
    }
    let apart = |m: Matrix| {
        let [a, b, c, d, e, f] = m.0;
        let sx = a.hypot(b);
        if sx == 0.0 {
            return None;
        }
        let (a, b) = (a / sx, b / sx);
        let mut skew = a * c + b * d;
        let (c, d) = (c - a * skew, d - b * skew);
        let mut sy = c.hypot(d);
        if sy == 0.0 {
            return None;
        }
        skew /= sy;
        if a * d - b * c < 0.0 {
            (sy, skew) = (-sy, -skew);
        }
        Some(Parts {
            shift: (e, f),
            turn: b.atan2(a).to_degrees(),
            scale: (sx, sy),
            skew,
        })
    };
    let mix = |a: f64, b: f64| a + (b - a) * t;
    let (Some(p), Some(q)) = (apart(a), apart(b)) else {
        return Matrix(std::array::from_fn(|i| mix(a.0[i], b.0[i])));
    };
    // The short way round.
    let mut to = q.turn;
    if (to - p.turn).abs() > 180.0 {
        to -= 360.0 * (to - p.turn).signum();
    }
    let skew = Matrix([1.0, 0.0, mix(p.skew, q.skew), 1.0, 0.0, 0.0]);
    let scale = Op::Scale(mix(p.scale.0, q.scale.0), mix(p.scale.1, q.scale.1));
    Matrix::shift(mix(p.shift.0, q.shift.0), mix(p.shift.1, q.shift.1))
        .over(Matrix::turn(mix(p.turn, to)))
        .over(skew)
        .over(scale.matrix())
}

// --- Room -----------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

impl Room {
    pub fn new(x: f64, y: f64, w: f64, h: f64) -> Room {
        Room {
            x0: x,
            y0: y,
            x1: x + w,
            y1: y + h,
        }
    }

    pub fn point(x: f64, y: f64) -> Room {
        Room::new(x, y, 0.0, 0.0)
    }

    pub fn with(self, o: Room) -> Room {
        Room {
            x0: self.x0.min(o.x0),
            y0: self.y0.min(o.y0),
            x1: self.x1.max(o.x1),
            y1: self.y1.max(o.y1),
        }
    }

    pub fn size(self) -> (f64, f64) {
        (self.x1 - self.x0, self.y1 - self.y0)
    }

    pub fn through(self, m: Matrix) -> Room {
        let c = [
            (self.x0, self.y0),
            (self.x1, self.y0),
            (self.x0, self.y1),
            (self.x1, self.y1),
        ];
        let all = c.map(|(x, y)| m.at(x, y)).map(|(x, y)| Room::point(x, y));
        all.into_iter().skip(1).fold(all[0], Room::with)
    }
}

/// Straight lines and curves, all with absolute points.
pub fn outline(d: &str) -> Vec<SimplePathSegment> {
    // What comes before a mistake is drawn.
    SimplifyingPathParser::from(d)
        .map_while(Result::ok)
        .collect()
}

/// The room an outline takes.
pub fn room(path: &[SimplePathSegment]) -> Option<Room> {
    let mut out: Option<Room> = None;
    let mut at = (0.0, 0.0);
    let mut add = |x: f64, y: f64| {
        let p = Room::point(x, y);
        out = Some(out.map_or(p, |o| o.with(p)));
    };
    for s in path {
        match *s {
            SimplePathSegment::MoveTo { x, y } | SimplePathSegment::LineTo { x, y } => {
                add(x, y);
                at = (x, y);
            }
            SimplePathSegment::CurveTo {
                x1,
                y1,
                x2,
                y2,
                x,
                y,
            } => {
                let p = [at, (x1, y1), (x2, y2), (x, y)];
                for t in peaks(p.map(|p| p.0))
                    .into_iter()
                    .chain(peaks(p.map(|p| p.1)))
                {
                    let q = cubic(p, t);
                    add(q.0, q.1);
                }
                add(x, y);
                at = (x, y);
            }
            SimplePathSegment::Quadratic { x1, y1, x, y } => {
                for (a, b, c) in [(at.0, x1, x), (at.1, y1, y)] {
                    let t = (a - b) / (a - 2.0 * b + c);
                    if (0.0..1.0).contains(&t) {
                        let q = square([at, (x1, y1), (x, y)], t);
                        add(q.0, q.1);
                    }
                }
                add(x, y);
                at = (x, y);
            }
            SimplePathSegment::ClosePath => {}
        }
    }
    out
}

type Point = (f64, f64);

fn cubic(p: [Point; 4], t: f64) -> Point {
    let u = 1.0 - t;
    let k = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
    let sum = |f: fn(&Point) -> f64| p.iter().zip(k).map(|(p, k)| f(p) * k).sum();
    (sum(|p| p.0), sum(|p| p.1))
}

fn square(p: [Point; 3], t: f64) -> Point {
    let u = 1.0 - t;
    let k = [u * u, 2.0 * u * t, t * t];
    let sum = |f: fn(&Point) -> f64| p.iter().zip(k).map(|(p, k)| f(p) * k).sum();
    (sum(|p| p.0), sum(|p| p.1))
}

/// Where a curve turns back in one direction.
fn peaks(p: [f64; 4]) -> Vec<f64> {
    let a = -p[0] + 3.0 * p[1] - 3.0 * p[2] + p[3];
    let b = 2.0 * (p[0] - 2.0 * p[1] + p[2]);
    let c = p[1] - p[0];
    let all = match a.abs() < 1e-9 {
        true => vec![-c / b],
        false => {
            let a = 3.0 * a;
            let b = 3.0 * b;
            let c = 3.0 * c;
            let d = (b * b - 4.0 * a * c).sqrt();
            vec![(-b + d) / (2.0 * a), (-b - d) / (2.0 * a)]
        }
    };
    all.into_iter().filter(|t| *t > 0.0 && *t < 1.0).collect()
}

/// A line to move along: points, and how far each is from the start.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    points: Vec<(Point, f64)>,
    /// How far the end of each part of the path is.
    pub stops: Vec<f64>,
}

impl Track {
    pub fn new(d: &str) -> Track {
        const FINE: usize = 48;
        let mut t = Track::default();
        let (mut at, mut start) = ((0.0, 0.0), (0.0, 0.0));
        let add = |t: &mut Track, p: Point, jump: bool| {
            let far = t.points.last().map_or(0.0, |(q, far)| match jump {
                true => *far,
                false => far + (p.0 - q.0).hypot(p.1 - q.1),
            });
            t.points.push((p, far));
        };
        for s in outline(d) {
            let to = match s {
                SimplePathSegment::MoveTo { x, y } => {
                    add(&mut t, (x, y), true);
                    if t.stops.is_empty() {
                        t.stops.push(0.0);
                    }
                    (at, start) = ((x, y), (x, y));
                    continue;
                }
                SimplePathSegment::LineTo { x, y } => (x, y),
                SimplePathSegment::ClosePath => start,
                SimplePathSegment::CurveTo {
                    x1,
                    y1,
                    x2,
                    y2,
                    x,
                    y,
                } => {
                    let p = [at, (x1, y1), (x2, y2), (x, y)];
                    for i in 1..FINE {
                        add(&mut t, cubic(p, i as f64 / FINE as f64), false);
                    }
                    (x, y)
                }
                SimplePathSegment::Quadratic { x1, y1, x, y } => {
                    let p = [at, (x1, y1), (x, y)];
                    for i in 1..FINE {
                        add(&mut t, square(p, i as f64 / FINE as f64), false);
                    }
                    (x, y)
                }
            };
            add(&mut t, to, false);
            t.stops.push(t.length());
            at = to;
        }
        t
    }

    pub fn length(&self) -> f64 {
        self.points.last().map_or(0.0, |p| p.1)
    }

    /// The point `far` along, and which way the line goes there, in degrees.
    pub fn at(&self, far: f64) -> Option<(Point, f64)> {
        let first = self.points.first()?;
        if self.points.len() == 1 {
            return Some((first.0, 0.0));
        }
        let far = far.clamp(0.0, self.length());
        let mut i = self.points.partition_point(|p| p.1 < far).max(1);
        i = i.min(self.points.len() - 1);
        // Two points in one place show no way.
        let mut k = i;
        while k + 1 < self.points.len() && self.points[k].1 <= self.points[k - 1].1 {
            k += 1;
        }
        while k > 1 && self.points[k].1 <= self.points[k - 1].1 {
            k -= 1;
        }
        let ((a, fa), (b, fb)) = (self.points[k - 1], self.points[k]);
        let t = match fb > fa {
            true => ((far - fa) / (fb - fa)).clamp(0.0, 1.0),
            false => 0.0,
        };
        let way = (b.1 - a.1).atan2(b.0 - a.0).to_degrees();
        Some(((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t), way))
    }
}

// --- Between two outlines -------------------------------------------------------------------

/// The letters and numbers of path data.
fn steps(d: &str) -> Option<Vec<(char, Vec<f64>)>> {
    PathParser::from(d)
        .map(|s| {
            let s = s.ok()?;
            let flag = |b: bool| f64::from(u8::from(b));
            Some(match s {
                PathSegment::MoveTo { abs, x, y } => (letter('M', abs), vec![x, y]),
                PathSegment::LineTo { abs, x, y } => (letter('L', abs), vec![x, y]),
                PathSegment::HorizontalLineTo { abs, x } => (letter('H', abs), vec![x]),
                PathSegment::VerticalLineTo { abs, y } => (letter('V', abs), vec![y]),
                PathSegment::CurveTo {
                    abs,
                    x1,
                    y1,
                    x2,
                    y2,
                    x,
                    y,
                } => (letter('C', abs), vec![x1, y1, x2, y2, x, y]),
                PathSegment::SmoothCurveTo { abs, x2, y2, x, y } => {
                    (letter('S', abs), vec![x2, y2, x, y])
                }
                PathSegment::Quadratic { abs, x1, y1, x, y } => {
                    (letter('Q', abs), vec![x1, y1, x, y])
                }
                PathSegment::SmoothQuadratic { abs, x, y } => (letter('T', abs), vec![x, y]),
                PathSegment::EllipticalArc {
                    abs,
                    rx,
                    ry,
                    x_axis_rotation,
                    large_arc,
                    sweep,
                    x,
                    y,
                } => {
                    let v = vec![rx, ry, x_axis_rotation, flag(large_arc), flag(sweep), x, y];
                    (letter('A', abs), v)
                }
                PathSegment::ClosePath { .. } => ('Z', Vec::new()),
            })
        })
        .collect()
}

fn letter(c: char, abs: bool) -> char {
    if abs { c } else { c.to_ascii_lowercase() }
}

/// The same with absolute lines and curves only.
fn plain_steps(d: &str) -> Vec<(char, Vec<f64>)> {
    let one = |s| match s {
        SimplePathSegment::MoveTo { x, y } => ('M', vec![x, y]),
        SimplePathSegment::LineTo { x, y } => ('L', vec![x, y]),
        SimplePathSegment::CurveTo {
            x1,
            y1,
            x2,
            y2,
            x,
            y,
        } => ('C', vec![x1, y1, x2, y2, x, y]),
        SimplePathSegment::Quadratic { x1, y1, x, y } => ('Q', vec![x1, y1, x, y]),
        SimplePathSegment::ClosePath => ('Z', Vec::new()),
    };
    outline(d).into_iter().map(one).collect()
}

/// Path data `t` of the way from `a` to `b`, if they are built alike.
pub fn morph(a: &str, b: &str, t: f64) -> Option<String> {
    let like = |a: &[(char, Vec<f64>)], b: &[(char, Vec<f64>)]| {
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.0 == b.0)
    };
    let (x, y) = (steps(a)?, steps(b)?);
    // `H` for `L` counts as different too, as in browsers.
    if !like(&x, &y) {
        return None;
    }
    let mut out = String::new();
    for ((c, a), (_, b)) in x.iter().zip(&y) {
        out.push(*c);
        for (i, (a, b)) in a.iter().zip(b).enumerate() {
            let v = a + (b - a) * t;
            let v = match matches!(c, 'A' | 'a') && matches!(i, 3 | 4) {
                true => f64::from(u8::from(v != 0.0)),
                false => v,
            };
            out.push_str(&short(v));
            out.push(' ');
        }
    }
    Some(out)
}

/// Path data moved by `m`.
pub fn moved(d: &str, m: Matrix) -> String {
    let mut out = String::new();
    for (c, v) in plain_steps(d) {
        out.push(c);
        for p in v.chunks_exact(2) {
            let (x, y) = m.at(p[0], p[1]);
            out.push_str(&format!("{} {} ", short(x), short(y)));
        }
    }
    out
}
