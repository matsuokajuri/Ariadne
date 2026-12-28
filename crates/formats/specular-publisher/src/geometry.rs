//! Outlines of shapes as SVG paths, in points from the left upper corner of the shape.

use std::collections::HashMap;
use std::f64::consts::FRAC_PI_2;
use std::fmt::Write;
use std::sync::LazyLock;

use crate::bytes::{i32, u16};
use crate::shape::{EMU, Props};

/// One line for each outline; the numbers mean what they do in the files, but angles are in
/// degrees and `f1` is the value of formula 1.
static PRESETS: LazyLock<HashMap<u16, [&str; 7]>> = LazyLock::new(|| {
    let mut out = HashMap::new();
    for line in include_str!("presets.txt").lines() {
        let mut parts = line.split(';');
        let fields: [&str; 7] = std::array::from_fn(|_| parts.next().unwrap_or(""));
        for kind in fields[0].split(' ').filter_map(|k| k.parse().ok()) {
            out.insert(kind, fields);
        }
    }
    out
});

pub(crate) struct Path {
    pub d: String,
    pub fill: bool,
    pub line: bool,
}

pub(crate) struct Outline {
    pub paths: Vec<Path>,
    /// Where text goes: left, top, right, bottom.
    pub text: [f64; 4],
    /// Nothing but a rectangle.
    pub rect: bool,
}

/// The outline of a shape of the given type, or `None` if the type is not known.
pub(crate) fn outline(
    kind: u16,
    p: &Props,
    (w, h): (f64, f64),
    flip: (bool, bool),
) -> Option<Outline> {
    if p.data(325).is_some() && !matches!(kind, 1 | 20 | 75 | 201 | 202) {
        return freeform(p, (w, h), flip);
    }
    match kind {
        1 | 75 | 201 | 202 => Some(Outline {
            paths: vec![Path {
                d: format!("M0 0H{w:.2}V{h:.2}H0Z"),
                fill: true,
                line: true,
            }],
            text: [0.0, 0.0, w, h],
            rect: true,
        }),
        _ => preset(kind, p, (w, h), flip),
    }
}

fn preset(kind: u16, p: &Props, (w, h): (f64, f64), flip: (bool, bool)) -> Option<Outline> {
    let [_, size, adjusts, text, points, segments, formulas] = *PRESETS.get(&kind)?;
    let number = |s: &str| s.parse::<i32>().unwrap_or(0);
    let mut size = size.split(' ').map(number);
    let (gw, gh) = (size.next()?, size.next()?);
    let shifted = size.next()?;
    let mut adjust = [0.0; 10];
    let defaults = adjusts.split(' ').map(number).chain(std::iter::repeat(0));
    for ((i, a), default) in adjust.iter_mut().enumerate().zip(defaults) {
        let v = f64::from(p.int(327 + i as u16).unwrap_or(default));
        *a = if shifted >> i & 1 != 0 {
            v / 65536.0
        } else {
            v
        };
    }
    let mut words = formulas.split(' ');
    let formulas = std::iter::from_fn(|| {
        let flags = u16::from_str_radix(words.next()?, 16).ok()?;
        Some((flags, [(); 3].map(|()| words.next().map_or(0, number))))
    });
    let values = evaluate(formulas, [0, 0, gw, gh], &adjust, (w, h), 1.0);
    let value = |s: &str| match s.strip_prefix('f') {
        Some(n) => n.parse().ok().and_then(|n: usize| values.get(n).copied()),
        None => s.parse().ok(),
    };
    let points: Vec<f64> = points.split(' ').map(|s| value(s).unwrap_or(0.0)).collect();
    let points: Vec<_> = points.chunks_exact(2).map(|c| (c[0], c[1])).collect();
    let segments: Vec<u16> = segments
        .split(' ')
        .filter_map(|s| u16::from_str_radix(s, 16).ok())
        .collect();
    let map = Map {
        origin: (0.0, 0.0),
        scale: (w / f64::from(gw), h / f64::from(gh)),
        size: (w, h),
        flip,
        degrees: 1.0,
    };
    let text: Vec<f64> = text.split(' ').filter_map(value).collect();
    let text = match text[..] {
        [l, t, r, b] => {
            let ((a, b), (c, d)) = (map.point((l, t)), map.point((r, b)));
            [a.min(c), b.min(d), a.max(c), b.max(d)]
        }
        _ => [0.0, 0.0, w, h],
    };
    Some(Outline {
        paths: trace(&points, &segments, &map),
        text: inside(text, (w, h)),
        rect: false,
    })
}

/// Text needs some room, and stays with its shape.
fn inside([l, t, r, b]: [f64; 4], (w, h): (f64, f64)) -> [f64; 4] {
    if r - l > 1.0 && b - t > 1.0 && l >= -w && t >= -h && r <= 2.0 * w && b <= 2.0 * h {
        [l, t, r, b]
    } else {
        [0.0, 0.0, w, h]
    }
}

/// The values of formulas: an operation with flags that say which arguments are references.
fn evaluate(
    formulas: impl Iterator<Item = (u16, [i32; 3])>,
    room: [i32; 4],
    adjust: &[f64; 10],
    (w, h): (f64, f64),
    degrees: f64,
) -> Vec<f64> {
    // More cannot be referred to. A formula may use one further down: then it takes another round.
    let formulas: Vec<_> = formulas.take(0xFC).collect();
    let mut out = vec![0.0; formulas.len()];
    for i in 0..formulas.len() * 4 {
        let i = i % formulas.len();
        let (flags, args) = formulas[i];
        let arg = |k: usize| {
            let v = args[k];
            if flags & (0x2000 << k) == 0 {
                return f64::from(v);
            }
            match v {
                320..=323 => f64::from(room[v as usize - 320]),
                327..=336 => adjust[v as usize - 327],
                0x400..=0x4FB => out.get(v as usize - 0x400).copied().unwrap_or(0.0),
                1276 => w * EMU,
                1277 => h * EMU,
                1278 => w * EMU / 2.0,
                1279 => h * EMU / 2.0,
                // The proportion of the shape, a number of the table only.
                0x600 if h > 0.0 => w / h,
                0x600 => 1.0,
                _ => 0.0,
            }
        };
        let (x, y, z) = (arg(0), arg(1), arg(2));
        let angle = |a: f64| (a / degrees).to_radians();
        let (sin, cos) = angle(z).sin_cos();
        let v = match flags & 0x1FFF {
            0 => x + y - z,
            1 => x * y / if z == 0.0 { 1.0 } else { z },
            2 => f64::midpoint(x, y),
            3 => x.abs(),
            4 => x.min(y),
            5 => x.max(y),
            6 if x > 0.0 => y,
            6 => z,
            7 => (x * x + y * y + z * z).sqrt(),
            8 => y.atan2(x).to_degrees() * degrees,
            9 => x * angle(y).sin(),
            10 => x * angle(y).cos(),
            11 => x * z.atan2(y).cos(),
            12 => x * z.atan2(y).sin(),
            13 => x.max(0.0).sqrt(),
            14 => x + (y - z) * degrees,
            15 if y != 0.0 => z * (1.0 - (x / y).powi(2)).max(0.0).sqrt(),
            16 => x * angle(y).tan(),
            // Operations of the table: the third side of a triangle, and a turn about the
            // middle.
            0x80 => (z * z - x * x).max(0.0).sqrt(),
            0x81 => cos * (x - 10800.0) + sin * (y - 10800.0) + 10800.0,
            0x82 => cos * (y - 10800.0) - sin * (x - 10800.0) + 10800.0,
            _ => 0.0,
        };
        out[i] = if v.is_finite() { v } else { 0.0 };
    }
    out
}

/// A shape drawn from points of its own.
fn freeform(p: &Props, size: (f64, f64), flip: (bool, bool)) -> Option<Outline> {
    let d = p.data(325)?;
    let wide = u16(d, 4)? == 8;
    let points: Vec<[i32; 2]> = (0..usize::from(u16(d, 0)?))
        .map_while(|i| {
            if wide {
                Some([i32(d, 6 + i * 8)?, i32(d, 10 + i * 8)?])
            } else {
                let v = |at| u16(d, at).map(|v| i32::from(v as i16));
                Some([v(6 + i * 4)?, v(8 + i * 4)?])
            }
        })
        .collect();
    let edge = |i: u16, d: i32| p.int(320 + i).unwrap_or(d);
    let room = [edge(0, 0), edge(1, 0), edge(2, 21600), edge(3, 21600)];
    let adjust = std::array::from_fn(|i| p.int(327 + i as u16).map_or(0.0, f64::from));
    let guides = p.data(342).unwrap_or(&[]);
    let formulas = (0..usize::from(u16(guides, 0).unwrap_or(0))).map_while(|i| {
        let at = 6 + i * 8;
        let flags = u16(guides, at)?;
        let mut args = [0; 3];
        for (k, arg) in args.iter_mut().enumerate() {
            let v = u16(guides, at + 2 + k * 2)?;
            *arg = if flags & (0x2000 << k) == 0 {
                i32::from(v as i16)
            } else {
                v.into()
            };
        }
        Some((flags, args))
    });
    let values = evaluate(formulas, room, &adjust, size, 65536.0);
    // 0x80000000 and a number is the value of a formula.
    let real = |v: i32| {
        if v as u32 & 0xFFFF_0000 == 0x8000_0000 {
            values.get((v & 0xFFFF) as usize).copied().unwrap_or(0.0)
        } else {
            f64::from(v)
        }
    };
    let points: Vec<_> = points.iter().map(|p| (real(p[0]), real(p[1]))).collect();
    let segments: Vec<u16> = match p.data(326) {
        Some(s) => (0..usize::from(u16(s, 0)?))
            .map_while(|i| u16(s, 6 + i * 2))
            .collect(),
        // Lines, closed lines, curves, closed curves.
        None => {
            let kind = p.get(324).unwrap_or(1);
            let n = points.len().saturating_sub(1).min(0x1FFF) as u16;
            let run = if kind >= 2 { 0x2000 | (n / 3) } else { n };
            let close = matches!(kind, 1 | 3).then_some(0x6000);
            [0x4000, run].into_iter().chain(close).collect()
        }
    };
    let [l, t, r, b] = room.map(f64::from);
    // Where nothing says how large the drawing is, as far as its points go.
    let reach = |v: fn(&(f64, f64)) -> f64| points.iter().map(v).fold(f64::MIN, f64::max);
    let extent = if r > l && b > t {
        (r - l, b - t)
    } else {
        ((reach(|p| p.0) - l).max(1.0), (reach(|p| p.1) - t).max(1.0))
    };
    let map = Map {
        origin: (l, t),
        scale: (size.0 / extent.0, size.1 / extent.1),
        size,
        flip,
        degrees: 65536.0,
    };
    let text = p.data(343).and_then(|d| {
        let v = |i: usize| i32(d, 6 + i * 4).map(real);
        let (a, b) = (map.point((v(0)?, v(1)?)), map.point((v(2)?, v(3)?)));
        Some([a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1)])
    });
    Some(Outline {
        paths: trace(&points, &segments, &map),
        text: inside(text.unwrap_or_default(), size),
        rect: false,
    })
}

/// From the coordinates of an outline to points.
struct Map {
    origin: (f64, f64),
    scale: (f64, f64),
    size: (f64, f64),
    flip: (bool, bool),
    /// What angles have to be divided by.
    degrees: f64,
}

impl Map {
    fn point(&self, (x, y): (f64, f64)) -> (f64, f64) {
        let x = (x - self.origin.0) * self.scale.0;
        let y = (y - self.origin.1) * self.scale.1;
        (
            if self.flip.0 { self.size.0 - x } else { x },
            if self.flip.1 { self.size.1 - y } else { y },
        )
    }
}

struct Pen<'a> {
    map: &'a Map,
    paths: Vec<Path>,
    at: (f64, f64),
    open: bool,
}

/// Draws the segments: each is a kind, a number of times, and as many points as it takes.
fn trace(points: &[(f64, f64)], segments: &[u16], map: &Map) -> Vec<Path> {
    const NEW: Path = Path {
        d: String::new(),
        fill: true,
        line: true,
    };
    let mut pen = Pen {
        map,
        paths: vec![NEW],
        at: (0.0, 0.0),
        open: false,
    };
    let mut rest = points;
    // Takes the next points, or nothing at the end.
    fn next<'a, const N: usize>(rest: &mut &'a [(f64, f64)]) -> Option<&'a [(f64, f64); N]> {
        let (first, more) = rest.split_first_chunk()?;
        *rest = more;
        Some(first)
    }
    let mut lines = segments;
    let all_lines = [0x4000, points.len().min(0x1FFF) as u16];
    if lines.is_empty() {
        lines = &all_lines;
    }
    for s in lines {
        let count = usize::from(s & 0x1FFF).max(1);
        match s >> 13 {
            0 => {
                for _ in 0..count {
                    let Some([p]) = next(&mut rest) else { break };
                    pen.line(*p);
                }
            }
            1 => {
                for _ in 0..count {
                    let Some([a, b, c]) = next(&mut rest) else {
                        break;
                    };
                    pen.curve(*a, *b, *c);
                }
            }
            2 => {
                if let Some([p]) = next(&mut rest) {
                    pen.go(*p);
                }
            }
            3 => pen.close(),
            4 => {
                if pen.paths.last().is_some_and(|p| !p.d.is_empty()) {
                    pen.paths.push(NEW);
                }
                pen.open = false;
            }
            5 => {
                let n = usize::from(s & 0xFF);
                match s >> 8 & 0x1F {
                    // Middle, radii, angles: where it starts and how far it goes.
                    k @ 1..=2 => {
                        for _ in 0..n.div_ceil(3) {
                            let Some([c, r, a]) = next(&mut rest) else {
                                break;
                            };
                            let (from, sweep) = (a.0 / map.degrees, a.1 / map.degrees);
                            pen.arc(*c, *r, from, sweep, k == 2);
                        }
                    }
                    // The box of the ellipse, and points in the directions of start and end.
                    k @ 3..=6 => {
                        for _ in 0..n.div_ceil(4) {
                            let Some([a, b, p, q]) = next(&mut rest) else {
                                break;
                            };
                            let c = (f64::midpoint(a.0, b.0), f64::midpoint(a.1, b.1));
                            let r = ((b.0 - a.0).abs() / 2.0, (b.1 - a.1).abs() / 2.0);
                            let angle = |p: &(f64, f64)| {
                                let (x, y) = ((p.0 - c.0) * r.1, (p.1 - c.1) * r.0);
                                y.atan2(x).to_degrees()
                            };
                            let (from, to) = (angle(p), angle(q));
                            let sweep = if k >= 5 {
                                (to - from).rem_euclid(360.0)
                            } else {
                                -(from - to).rem_euclid(360.0)
                            };
                            let sweep = if sweep == 0.0 { 360.0 } else { sweep };
                            pen.arc(c, r, from, sweep, k % 2 == 0);
                        }
                    }
                    // Quarters of ellipses, setting out along x and y in turns.
                    k @ 7..=8 => {
                        for i in 0..n {
                            let Some([p]) = next(&mut rest) else { break };
                            pen.quarter(*p, (i % 2 == 0) == (k == 7));
                        }
                    }
                    9 => {
                        for _ in 0..n.div_ceil(2) {
                            let Some([c, q]) = next(&mut rest) else {
                                break;
                            };
                            let p = pen.at;
                            let two = |a: f64, b: f64| a + (b - a) * 2.0 / 3.0;
                            let a = (two(p.0, c.0), two(p.1, c.1));
                            let b = (two(q.0, c.0), two(q.1, c.1));
                            pen.curve(a, b, *q);
                        }
                    }
                    0x0A => pen.last().fill = false,
                    0x0B => pen.last().line = false,
                    _ => rest = rest.get(n..).unwrap_or(&[]),
                }
            }
            _ => {}
        }
    }
    pen.paths.retain(|p| !p.d.is_empty());
    pen.paths
}

impl Pen<'_> {
    fn last(&mut self) -> &mut Path {
        // There is always one.
        let i = self.paths.len() - 1;
        &mut self.paths[i]
    }
    fn put(&mut self, letter: char, points: &[(f64, f64)]) {
        let map = self.map;
        let d = &mut self.last().d;
        d.push(letter);
        for (i, p) in points.iter().enumerate() {
            let (x, y) = map.point(*p);
            let _ = write!(d, "{}{x:.2} {y:.2}", if i > 0 { " " } else { "" });
        }
        self.at = points.last().copied().unwrap_or(self.at);
        self.open = true;
    }
    fn go(&mut self, p: (f64, f64)) {
        self.put('M', &[p]);
    }
    fn line(&mut self, p: (f64, f64)) {
        self.put(if self.open { 'L' } else { 'M' }, &[p]);
    }
    fn curve(&mut self, a: (f64, f64), b: (f64, f64), c: (f64, f64)) {
        if !self.open {
            self.go(self.at);
        }
        self.put('C', &[a, b, c]);
    }
    fn close(&mut self) {
        if self.open {
            self.last().d.push('Z');
        }
    }
    fn quarter(&mut self, q: (f64, f64), flat: bool) {
        const K: f64 = 0.552_284_75;
        let p = self.at;
        let (dx, dy) = ((q.0 - p.0) * K, (q.1 - p.1) * K);
        if flat {
            self.curve((p.0 + dx, p.1), (q.0, q.1 - dy), q);
        } else {
            self.curve((p.0, p.1 + dy), (q.0 - dx, q.1), q);
        }
    }
    /// An arc of an ellipse, clockwise in degrees; joined to what is there unless `apart`.
    fn arc(&mut self, c: (f64, f64), r: (f64, f64), from: f64, sweep: f64, apart: bool) {
        let at = |a: f64| (c.0 + r.0 * a.cos(), c.1 + r.1 * a.sin());
        let (from, sweep) = (from.to_radians(), sweep.clamp(-360.0, 360.0).to_radians());
        if apart {
            self.go(at(from));
        } else {
            self.line(at(from));
        }
        let n = (sweep.abs() / FRAC_PI_2 - 1e-9).ceil().max(1.0);
        let step = sweep / n;
        let k = 4.0 / 3.0 * (step / 4.0).tan();
        for i in 0..n as usize {
            let (a, b) = (from + step * i as f64, from + step * (i + 1) as f64);
            let (p, q) = (at(a), at(b));
            self.curve(
                (p.0 - k * r.0 * a.sin(), p.1 + k * r.1 * a.cos()),
                (q.0 + k * r.0 * b.sin(), q.1 - k * r.1 * b.cos()),
                q,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (f64, f64) = (200.0, 100.0);

    #[test]
    fn every_preset_can_be_drawn() {
        assert!(PRESETS.len() > 115);
        for (kind, fields) in PRESETS.iter() {
            assert!(!fields[4].is_empty(), "{kind}");
            let o = preset(*kind, &Props::default(), SIZE, (false, false)).unwrap();
            assert!(!o.paths.is_empty(), "{kind}");
            for p in &o.paths {
                assert!(
                    p.d.starts_with('M') && !p.d.contains("NaN"),
                    "{kind} {}",
                    p.d
                );
            }
            let [l, t, r, b] = o.text;
            assert!(l < r && t < b, "{kind} {:?}", o.text);
        }
        assert!(outline(9999, &Props::default(), SIZE, (false, false)).is_none());
    }

    #[test]
    fn a_triangle_is_adjusted_and_flipped() {
        let mut p = Props::default();
        p.set(327, 5400);
        let o = outline(5, &p, SIZE, (false, false)).unwrap();
        assert_eq!(o.paths[0].d, "M50.00 0.00L200.00 100.00L0.00 100.00Z");
        let o = outline(5, &p, SIZE, (true, true)).unwrap();
        assert_eq!(o.paths[0].d, "M150.00 100.00L0.00 0.00L200.00 0.00Z");
    }

    #[test]
    fn a_freeform_with_formulas() {
        // Two points; the second one's x is the value of the only formula, right minus 100.
        let mut d = Vec::new();
        for (id, v) in [(320u16, 0u32), (321, 0), (322, 1000), (323, 500)] {
            d.extend(id.to_le_bytes());
            d.extend(v.to_le_bytes());
        }
        let points = [[0i32, 0], [0x8000_0000u32 as i32, 500]];
        d.extend((325u16 | 0x8000).to_le_bytes());
        d.extend(22u32.to_le_bytes());
        d.extend((342u16 | 0x8000).to_le_bytes());
        d.extend(14u32.to_le_bytes());
        d.extend([2, 0, 2, 0, 8, 0]);
        d.extend(points.iter().flatten().flat_map(|v| v.to_le_bytes()));
        d.extend([1, 0, 1, 0, 8, 0, 0, 0x20, 0x42, 1, 0, 0, 100, 0]);
        let mut p = Props::default();
        p.read(&d, 6);
        let o = outline(0, &p, SIZE, (false, false)).unwrap();
        assert_eq!(o.paths[0].d, "M0.00 0.00L180.00 100.00Z");
        assert_eq!(o.text, [0.0, 0.0, 200.0, 100.0]);
    }
}
