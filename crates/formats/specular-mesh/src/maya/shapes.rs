//! The plain shapes a history of a Maya mesh starts with, as Maya makes them.

use std::f64::consts::{PI, TAU};

use super::Net;
use super::parse::Node;

/// Steps around a shape, at most.
const MOST: usize = 2000;

pub(super) fn made(node: &Node) -> Option<Net> {
    let num = |n: &str, or: f64| node.num(n).unwrap_or(or);
    let count = |n: &str, or: usize| {
        let v = node.num(n).map_or(or, |v| v.max(1.0) as usize);
        v.min(MOST)
    };
    let mut net = match node.kind {
        "polyCube" => cube([num("w", 1.0), num("h", 1.0), num("d", 1.0)]),
        "polyPlane" => {
            let (w, h) = (num("w", 1.0) / 2.0, num("h", 1.0) / 2.0);
            Net::of(
                &[[-w, 0.0, h], [w, 0.0, h], [w, 0.0, -h], [-w, 0.0, -h]],
                &[&[0, 1, 2, 3]],
            )
        }
        "polySphere" => {
            let (r, around, up) = (
                num("r", 1.0),
                count("sa", 20).max(3),
                count("sh", 20).max(2),
            );
            let ring = |i: usize| {
                let a = PI * i as f64 / up as f64;
                (r * a.sin(), -r * a.cos())
            };
            turned(&(0..=up).map(ring).collect::<Vec<_>>(), around, false)
        }
        "polyCylinder" => {
            let (r, h) = (num("r", 1.0), num("h", 2.0) / 2.0);
            let around = count("sa", 20).max(3);
            turned(&[(0.0, -h), (r, -h), (r, h), (0.0, h)], around, false)
        }
        "polyCone" => {
            let (r, h) = (num("r", 1.0), num("h", 2.0) / 2.0);
            let around = count("sa", 20).max(3);
            turned(&[(0.0, -h), (r, -h), (0.0, h)], around, false)
        }
        "polyTorus" => {
            let (r, s) = (num("r", 1.0), num("sr", 0.5));
            let (around, up) = (count("sa", 20).max(3), count("sh", 20).max(3));
            let ring = |i: usize| {
                let a = TAU * i as f64 / up as f64;
                (r + s * a.cos(), s * a.sin())
            };
            turned(&(0..up).map(ring).collect::<Vec<_>>(), around, true)
        }
        _ => return None,
    };
    // Edges at more than thirty degrees are hard in these shapes, as Maya has them.
    if matches!(node.kind, "polySphere" | "polyTorus") {
        net.keys = net.corners.clone();
    } else {
        net.keys = (0..net.corners.len() as u32).collect();
    }
    // They stand along `ax`.
    let axis = node.three("ax").unwrap_or([0.0, 1.0, 0.0]);
    if axis != [0.0, 1.0, 0.0] {
        stand(&mut net, axis);
    }
    Some(net)
}

impl Net {
    fn of(points: &[[f64; 3]], faces: &[&[u32]]) -> Net {
        Net {
            points: points.iter().map(|p| p.map(|c| c as f32)).collect(),
            counts: faces.iter().map(|f| f.len() as u32).collect(),
            corners: faces.concat(),
            ..Net::default()
        }
    }
}

fn cube(size: [f64; 3]) -> Net {
    let [w, h, d] = size.map(|v| v / 2.0);
    let at = |i: usize| {
        let side = |bit: usize, v: f64| if i & bit == 0 { -v } else { v };
        [side(1, w), side(2, h), side(4, d)]
    };
    let all: Vec<[f64; 3]> = (0..8).map(at).collect();
    Net::of(
        &all,
        &[
            &[4, 5, 7, 6],
            &[6, 7, 3, 2],
            &[2, 3, 1, 0],
            &[0, 1, 5, 4],
            &[5, 1, 3, 7],
            &[0, 4, 6, 2],
        ],
    )
}

/// A line of (distance from the axis, height) turned around the axis; points on the axis
/// close it. `round`: the line's end meets its start.
fn turned(line: &[(f64, f64)], around: usize, round: bool) -> Net {
    let mut net = Net::default();
    let mut rings = Vec::new();
    for (r, h) in line {
        let first = net.points.len() as u32;
        let one = r.abs() < 1e-12;
        for k in 0..if one { 1 } else { around } {
            let a = TAU * k as f64 / around as f64;
            net.points
                .push([(r * a.cos()) as f32, *h as f32, (-r * a.sin()) as f32]);
        }
        rings.push((first, one));
    }
    let last = rings.len() - usize::from(!round);
    for i in 0..last {
        let (a, b) = (rings[i], rings[(i + 1) % rings.len()]);
        for k in 0..around as u32 {
            let next = (k + 1) % around as u32;
            let on = |r: (u32, bool), k: u32| if r.1 { r.0 } else { r.0 + k };
            let mut face = vec![on(a, k), on(a, next), on(b, next), on(b, k)];
            face.dedup();
            if face.first() == face.last() {
                face.pop();
            }
            if face.len() > 2 {
                net.counts.push(face.len() as u32);
                net.corners.extend(face);
            }
        }
    }
    net
}

/// Turns what stands along y to stand along `axis`.
fn stand(net: &mut Net, axis: [f64; 3]) {
    let l = axis.iter().map(|v| v * v).sum::<f64>().sqrt();
    if l == 0.0 || !l.is_finite() {
        return;
    }
    let y = axis.map(|v| v / l);
    let side = if y[2].abs() > 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 0.0, 1.0]
    };
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let unit = |v: [f64; 3]| {
        let l = v.iter().map(|v| v * v).sum::<f64>().sqrt();
        v.map(|c| c / l)
    };
    let x = unit(cross(y, side));
    let z = cross(x, y);
    for p in &mut net.points {
        let q = p.map(f64::from);
        *p = [0, 1, 2].map(|i| (x[i] * q[0] + y[i] * q[1] + z[i] * q[2]) as f32);
    }
}
