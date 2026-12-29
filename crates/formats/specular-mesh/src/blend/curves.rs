//! Curves, NURBS surfaces and text of a Blender file as meshes: tubes and ribbons along a
//! line, filled outlines with a thickness, grids.

use std::sync::Arc;

use super::file::View;
use super::shape::Shape;
use crate::curve::{Basis, Wrap, cubic, nurbs};
use crate::curved::geom::{Frame, Surface, add, cross, dot, mul, sub, unit};
use crate::curved::mesh::Face;
use crate::letters;

/// Place, radius, tilt.
type Knot = [f64; 5];

struct Line {
    at: Vec<Knot>,
    closed: bool,
    slot: u16,
    round: bool,
}

const SPACE: i64 = 1;
const FILLED: i64 = 2 | 4;
const CAPS: i64 = 1 << 14;
/// Points along one piece of a curve, at most.
const FINE: i64 = 64;

/// The mesh of a curve, a surface or text; whether all of it could be made.
pub(super) fn made(ob: &View<'_, '_>) -> Option<(Shape, bool)> {
    let c = ob.to("data")?;
    let mut s = Shape::default();
    let mut all = true;
    if ob.int("type") == 3 {
        for n in c.list("nurb|nurbs") {
            all &= sheet(&n, &mut s).is_some();
        }
        return Some((s, all));
    }
    if ob.int("type") == 4 {
        let loops = text(&c)?;
        let depth = c.num("ext1|extrude") + c.num("ext2|bevel_radius");
        for l in loops {
            fill(&l, depth, 0, c.int("flag") & FILLED != 0, &mut s);
        }
        return Some((s, c.num("ext2|bevel_radius") == 0.0));
    }
    let lines: Vec<Line> = (c.list("nurb|nurbs").iter())
        .filter_map(|n| line(n, &c))
        .collect();
    let (deep, round) = (c.num("ext1|extrude"), c.num("ext2|bevel_radius"));
    let flat = c.int("flag") & SPACE == 0;
    if flat && c.int("flag") & FILLED != 0 {
        let closed = lines.iter().filter(|l| l.closed && l.at.len() > 2);
        let loops: Vec<Vec<[f64; 2]>> = closed
            .map(|l| l.at.iter().map(|p| [p[0], p[1]]).collect())
            .collect();
        let slot = lines.first().map_or(0, |l| l.slot);
        if !loops.is_empty() {
            fill(&loops, deep + round, slot, true, &mut s);
            return Some((s, round == 0.0 && !c.set("bevobj")));
        }
    }
    let profile = match c.to("bevobj") {
        Some(o) => {
            let own = o.to("data");
            let own = own.and_then(|c| line(c.list("nurb|nurbs").first()?, &c));
            let own = own.map(|l| (l.at.iter().map(|p| [p[0], p[1]]).collect(), l.closed));
            own.unwrap_or_default()
        }
        None => profile(deep, round, c.int("bevresol|bevel_resolution")),
    };
    if profile.0.len() < 2 {
        // Only a line, which is not there in a picture.
        return Some((s, true));
    }
    let caps = c.int("flag") & CAPS != 0;
    let ends = |n: &str, other: f64| if c.has(n) { c.num(n) } else { other };
    let (from, to) = (ends("bevfac1", 0.0), ends("bevfac2", 1.0));
    for l in lines {
        tube(part(l, from, to), &profile, flat, caps, &mut s);
    }
    Some((s, !c.set("taperobj")))
}

/// Some of a line: from and to a share of it.
fn part(mut l: Line, from: f64, to: f64) -> Line {
    let (from, to) = (from.clamp(0.0, 1.0), to.clamp(0.0, 1.0));
    if from <= 0.0 && to >= 1.0 || l.at.len() < 2 {
        return l;
    }
    if l.closed {
        l.at.push(l.at[0]);
        l.closed = false;
    }
    let last = (l.at.len() - 1) as f64;
    let at = |t: f64| {
        let (i, f) = ((t * last).floor() as usize, (t * last).fract());
        let next = l.at[(i + 1).min(l.at.len() - 1)];
        std::array::from_fn(|k| l.at[i][k] * (1.0 - f) + next[k] * f)
    };
    let mut out: Vec<Knot> = Vec::new();
    if from < to {
        out.push(at(from));
        let inside = |i: &usize| (*i as f64) > from * last && (*i as f64) < to * last;
        out.extend((0..l.at.len()).filter(inside).map(|i| l.at[i]));
        out.push(at(to));
    }
    l.at = out;
    l
}

/// The outline drawn along a line: across it, and up.
fn profile(deep: f64, round: f64, fine: i64) -> (Vec<[f64; 2]>, bool) {
    if round <= 0.0 {
        return match deep > 0.0 {
            true => (vec![[0.0, -deep], [0.0, deep]], false),
            false => (Vec::new(), false),
        };
    }
    let half = (fine.clamp(0, 32) as usize + 2) * 2;
    let mut out = Vec::new();
    // Up one side and down the other, apart as far as the curve is extruded.
    for (from, up) in [(0.0, deep), (std::f64::consts::PI, -deep)] {
        for i in 0..=half {
            let last = i == half;
            if last && deep <= 0.0 {
                continue;
            }
            let a = from + std::f64::consts::PI * i as f64 / half as f64;
            out.push([round * a.cos(), up + round * a.sin()]);
        }
    }
    (out, true)
}

/// The points of a curve.
fn line(n: &View<'_, '_>, c: &View<'_, '_>) -> Option<Line> {
    let closed = n.int("flagu") & 1 != 0;
    let fine = n.int("resolu").max(c.int("resolu")).clamp(1, FINE) as usize;
    let at: Vec<Knot> = match n.int("type") & 7 {
        1 => {
            let mut all: Vec<Knot> = Vec::new();
            for b in n.each("bezt") {
                let v = b.nums("vec");
                let radius = if b.has("radius") {
                    b.num("radius")
                } else {
                    1.0
                };
                let more = [radius, b.num("alfa|tilt")];
                for k in 0..3 {
                    let p = v.get(k * 3..k * 3 + 3)?;
                    all.push([p[0], p[1], p[2], more[0], more[1]]);
                }
            }
            // It begins with the handle before the first point.
            if !all.is_empty() {
                all.rotate_left(1);
            }
            let wrap = if closed { Wrap::Closed } else { Wrap::Open };
            if !closed {
                all.truncate(all.len().saturating_sub(2));
            }
            let mut out = cubic(&all, Basis::Bezier, wrap, fine);
            if closed && out.len() > 1 {
                out.pop();
            }
            out
        }
        4 => {
            let (at, weights) = points(n)?;
            let order = (n.int("orderu").max(2) as usize).min(at.len());
            across(at, &weights, order, n.int("flagu"), fine)?
        }
        _ => points(n)?.0,
    };
    (at.len() > 1).then(|| Line {
        at,
        closed,
        slot: n.int("mat_nr").max(0) as u16,
        round: n.int("flag") & 1 != 0,
    })
}

/// Control points and their weights.
fn points(n: &View<'_, '_>) -> Option<(Vec<Knot>, Vec<f64>)> {
    let mut at = Vec::new();
    let mut weights = Vec::new();
    for b in n.each("bp") {
        let v: [f64; 4] = b.nums("vec").first_chunk().copied()?;
        let radius = if b.has("radius") {
            b.num("radius")
        } else {
            1.0
        };
        at.push([v[0], v[1], v[2], radius, b.num("alfa|tilt")]);
        weights.push(v[3]);
    }
    Some((at, weights))
}

/// A NURBS curve over Blender's knots, which follow from its flags.
fn across(
    mut at: Vec<Knot>,
    weights: &[f64],
    order: usize,
    flag: i64,
    fine: usize,
) -> Option<Vec<Knot>> {
    let mut weights = weights.to_vec();
    let closed = flag & 1 != 0;
    if closed {
        // Round and round: the first points once more.
        let more = order - 1;
        for i in 0..more {
            at.push(at[i]);
            weights.push(weights[i]);
        }
    }
    let n = at.len();
    let all = n + order;
    let knots: Vec<f64> = if closed || flag & 6 == 0 {
        (0..all).map(|i| i as f64).collect()
    } else if flag & 2 != 0 && flag & 4 == 0 || !(3..=4).contains(&order) {
        let inside = |i: usize| i.clamp(order - 1, n) as f64;
        (0..all).map(inside).collect()
    } else if order == 4 {
        (0..all).map(|i| (0.34 + i as f64 / 3.0).floor()).collect()
    } else {
        let mut k = 0.6;
        (0..all)
            .map(|i| {
                k += if i >= order && i <= n { 0.5 } else { 0.0 };
                f64::floor(k)
            })
            .collect()
    };
    let mut out = nurbs(&at, &weights, order, &knots, fine)?;
    if closed && out.len() > 1 {
        out.pop();
    }
    Some(out)
}

/// A NURBS surface: first along each row, with the weights carried on, then across the rows.
fn sheet(n: &View<'_, '_>, s: &mut Shape) -> Option<()> {
    let (wide, tall) = (n.int("pntsu") as usize, n.int("pntsv") as usize);
    let (at, weights) = points(n)?;
    if wide < 2 || tall < 2 || at.len() != wide.checked_mul(tall)? {
        return None;
    }
    let heavy = |i: usize| {
        let (p, w) = (at[i], weights[i].max(1e-9));
        [p[0] * w, p[1] * w, p[2] * w, w, 0.0]
    };
    let along = |own: Vec<Knot>, names: [&str; 3]| {
        let order = (n.int(names[0]).max(2) as usize).min(own.len());
        let fine = n.int(names[2]).clamp(1, 32) as usize;
        let same = vec![1.0; own.len()];
        across(own, &same, order, n.int(names[1]), fine)
    };
    let rows: Vec<Vec<Knot>> = (0..tall)
        .map(|r| {
            let own = (r * wide..(r + 1) * wide).map(heavy).collect();
            along(own, ["orderu", "flagu", "resolu"])
        })
        .collect::<Option<_>>()?;
    let grid: Vec<Vec<[f64; 3]>> = (0..rows.first()?.len())
        .map(|k| {
            let own = rows.iter().map(|r| r[k]).collect();
            let own = along(own, ["orderv", "flagv", "resolv"])?;
            let back = |p: &Knot| [p[0] / p[3], p[1] / p[3], p[2] / p[3]];
            Some(own.iter().map(back).collect())
        })
        .collect::<Option<_>>()?;
    let closed = (n.int("flagu") & 1 != 0, n.int("flagv") & 1 != 0);
    weave(&grid, closed, n, s);
    Some(())
}

fn weave(grid: &[Vec<[f64; 3]>], closed: (bool, bool), n: &View<'_, '_>, s: &mut Shape) {
    let first = s.at.len() as u32;
    let (wide, tall) = (grid.len(), grid.first().map_or(0, Vec::len));
    s.at.extend(grid.iter().flatten().map(|p| p.map(|c| c as f32)));
    let slot = n.int("mat_nr").max(0) as u16;
    let round = n.int("flag") & 1 != 0;
    for u in 0..if closed.0 { wide } else { wide - 1 } {
        for v in 0..if closed.1 { tall } else { tall - 1 } {
            let p = |u: usize, v: usize| first + ((u % wide) * tall + v % tall) as u32;
            s.corners
                .extend([p(u, v), p(u + 1, v), p(u + 1, v + 1), p(u, v + 1)]);
            s.counts.push(4);
            s.slots.push(slot);
            s.round.push(round);
        }
    }
}

/// The outline `profile` moved along a line.
fn tube(l: Line, profile: &(Vec<[f64; 2]>, bool), flat: bool, caps: bool, s: &mut Shape) {
    let mut at = l.at;
    at.dedup_by(|a, b| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-9));
    let n = at.len();
    if n < 2 {
        return;
    }
    let place = |i: usize| [at[i][0], at[i][1], at[i][2]];
    let way = |i: usize| {
        let before = match i {
            0 if l.closed => n - 1,
            0 => 0,
            _ => i - 1,
        };
        let after = match i + 1 == n {
            true if l.closed => 0,
            true => i,
            false => i + 1,
        };
        let one = |a: usize, b: usize| unit(sub(place(b), place(a))).unwrap_or_default();
        let sum = add(one(before, i), one(i, after));
        unit(sum).unwrap_or([1.0, 0.0, 0.0])
    };
    // Up, as straight as the way allows, and from there turned as little as possible.
    let straight = |t: [f64; 3], up: [f64; 3]| unit(sub(up, mul(t, dot(up, t))));
    let first = way(0);
    let sky = straight(first, [0.0, 0.0, 1.0]).or_else(|| straight(first, [0.0, 1.0, 0.0]));
    let mut ups = vec![sky.unwrap_or([0.0, 0.0, 1.0])];
    for i in 1..n {
        let from = if flat { [0.0, 0.0, 1.0] } else { ups[i - 1] };
        ups.push(straight(way(i), from).unwrap_or(ups[i - 1]));
    }
    // Round a ring what is left over is spread along it.
    let over = match l.closed && !flat {
        true => {
            let back = straight(first, ups[n - 1]).unwrap_or(ups[0]);
            let side = cross(first, ups[0]);
            f64::atan2(dot(back, side), dot(back, ups[0]))
        }
        false => 0.0,
    };
    let base = s.at.len() as u32;
    let (outline, ring) = profile;
    let k = outline.len();
    for (i, up) in ups.iter().enumerate() {
        let t = way(i);
        let turn = at[i][4] - over * i as f64 / n as f64;
        let side = cross(t, *up);
        // Where the line bends the outline is as wide as before on both sides of it.
        let next = if i + 1 < n { i + 1 } else { 0 };
        let ends = !l.closed && (i == 0 || i + 1 == n);
        let bend = unit(sub(place(next), place(i))).filter(|_| !ends);
        let wide = bend.map_or(1.0, |b| (1.0 / dot(b, t).max(0.35)).min(2.0));
        let (sin, cos) = turn.sin_cos();
        for [x, y] in outline {
            let (x, y) = (x * cos - y * sin, x * sin + y * cos);
            let across = add(mul(side, x * wide), mul(*up, y));
            let p = add(place(i), mul(across, at[i][3]));
            s.at.push(p.map(|c| c as f32));
        }
    }
    let mut face = |own: &[u32], round: bool| {
        s.corners.extend(own);
        s.counts.push(own.len() as u32);
        s.slots.push(l.slot);
        s.round.push(round);
    };
    for i in 0..if l.closed { n } else { n - 1 } {
        for j in 0..if *ring { k } else { k - 1 } {
            let p = |i: usize, j: usize| base + ((i % n) * k + j % k) as u32;
            let own = [p(i, j), p(i + 1, j), p(i + 1, j + 1), p(i, j + 1)];
            face(&own, l.round && (k > 2));
        }
    }
    if caps && *ring && !l.closed {
        let start: Vec<u32> = (0..k as u32).map(|j| base + j).collect();
        let last = base + ((n - 1) * k) as u32;
        let end: Vec<u32> = (0..k as u32).rev().map(|j| last + j).collect();
        face(&start, false);
        face(&end, false);
    }
}

/// Closed outlines, filled, with a thickness to both sides.
fn fill(loops: &[Vec<[f64; 2]>], deep: f64, slot: u16, faces: bool, s: &mut Shape) {
    let mut add = |own: &[u32]| {
        s.corners.extend(own);
        s.counts.push(own.len() as u32);
        s.slots.push(slot);
        s.round.push(false);
    };
    let up = Frame::new([0.0; 3], [0.0, 0.0, 1.0], Some([1.0, 0.0, 0.0]));
    let own = Face {
        surface: Arc::new(Surface::Plane(match up {
            Some(f) => f,
            None => return,
        })),
        loops: loops
            .iter()
            .map(|l| l.iter().map(|p| [p[0], p[1], 0.0]).collect())
            .collect(),
        flip: false,
    };
    let patch = crate::curved::patches(&[own]).pop().flatten();
    if let Some(p) = patch.filter(|_| faces) {
        let sides: &[f64] = if deep > 0.0 { &[1.0, -1.0] } else { &[1.0] };
        for side in sides {
            let first = s.at.len() as u32;
            let z = deep * side;
            s.at.extend(p.at.iter().map(|q| [q[0] as f32, q[1] as f32, z as f32]));
            for t in &p.tri {
                let t = t.map(|i| first + i);
                add(&if *side > 0.0 { t } else { [t[0], t[2], t[1]] });
            }
        }
    }
    if deep <= 0.0 {
        return;
    }
    for (i, l) in loops.iter().enumerate() {
        // Outlines round something run one way, holes the other.
        let area = |l: &[[f64; 2]]| -> f64 {
            let next = l.iter().cycle().skip(1);
            let own = l.iter().zip(next);
            own.map(|(a, b)| a[0] * b[1] - a[1] * b[0]).sum()
        };
        let Some(p) = l.first() else { continue };
        let others = loops.iter().enumerate().filter(|(k, _)| *k != i);
        let hole = others.filter(|(_, o)| holds(o, *p)).count() % 2 == 1;
        let ahead = (area(l) > 0.0) != hole;
        let (first, n) = (s.at.len() as u32, l.len() as u32);
        for z in [-deep, deep] {
            s.at.extend(l.iter().map(|q| [q[0] as f32, q[1] as f32, z as f32]));
        }
        for i in 0..n {
            let j = (i + 1) % n;
            let own = [first + i, first + j, first + n + j, first + n + i];
            let back = [own[1], own[0], own[3], own[2]];
            s.corners.extend(if ahead { own } else { back });
            s.counts.push(4);
            s.slots.push(slot);
            s.round.push(false);
        }
    }
}

/// Whether a point is inside a closed line.
fn holds(l: &[[f64; 2]], p: [f64; 2]) -> bool {
    let next = l.iter().cycle().skip(1);
    let crossed = l.iter().zip(next).filter(|(a, b)| {
        (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
    });
    crossed.count() % 2 == 1
}

/// The outlines of the letters of a text; `None` without fonts.
fn text(c: &View<'_, '_>) -> Option<Vec<letters::Glyph>> {
    let own = c.raw("str").unwrap_or_default();
    let own = own.split(|b| *b == 0).next().unwrap_or_default();
    let own = String::from_utf8_lossy(own).into_owned();
    let font = c.to("vfont").map(|f| f.title()).unwrap_or_default();
    let family = if font.starts_with("Bfont") { "" } else { &font };
    let font = letters::Font {
        family,
        ..letters::Font::default()
    };
    let size = c.num("fsize");
    let down = if c.has("linedist") {
        c.num("linedist")
    } else {
        1.0
    };
    let (shear, x, y) = (c.num("shear"), c.num("xof"), c.num("yof"));
    let mut out = Vec::new();
    for (i, l) in own.lines().enumerate() {
        let made = letters::line(l, &font)?;
        let left = match c.int("spacemode") {
            1 => made.width / 2.0,
            2 => made.width,
            _ => 0.0,
        };
        for g in made.glyphs {
            let place = |p: &[f64; 2]| {
                let y = p[1] - i as f64 * down;
                [(p[0] - left + shear * p[1]) * size, y * size]
            };
            let all = |l: &Vec<[f64; 2]>| {
                let own = l.iter().map(place).map(|p| [p[0] + x, p[1] + y]);
                own.collect()
            };
            out.push(g.iter().map(all).collect());
        }
    }
    Some(out)
}
