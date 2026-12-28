//! The convex hull of some points, for formats that name a shape only by them.

use std::collections::HashSet;

use crate::curved::geom::{P, cross, dist, dot, len, sub};

/// Points looked at; of more, every so many.
const MAX_POINTS: usize = 10_000;

struct Side {
    at: [u32; 3],
    n: P,
    d: f64,
}

/// The triangles round `points`, facing out; none when these are all in one plane.
pub(crate) fn hull(points: &[P]) -> Vec<[u32; 3]> {
    let each = points.len().div_ceil(MAX_POINTS).max(1);
    let all: Vec<u32> = (0..points.len() as u32)
        .step_by(each)
        .filter(|i| points[*i as usize].iter().all(|c| c.is_finite()))
        .collect();
    let p = |i: u32| points[i as usize];
    let far = |of: &dyn Fn(P) -> f64| {
        let best = |a: &&u32, b: &&u32| of(p(**a)).total_cmp(&of(p(**b)));
        all.iter().max_by(best).copied()
    };
    // Four points that are as far from one plane as can be.
    let Some(&a) = all.first() else {
        return Vec::new();
    };
    let four = || {
        let b = far(&|q| dist(q, p(a)))?;
        let along = sub(p(b), p(a));
        let c = far(&|q| len(cross(along, sub(q, p(a)))))?;
        let n = cross(along, sub(p(c), p(a)));
        let d = far(&|q| dot(n, sub(q, p(a))).abs())?;
        let deep = dot(n, sub(p(d), p(a)));
        let size = len(along);
        (deep.abs() > size.powi(3) * 1e-9).then_some(match deep > 0.0 {
            true => ([a, c, b, d], size),
            false => ([a, b, c, d], size),
        })
    };
    let Some(([a, b, c, d], size)) = four() else {
        return Vec::new();
    };
    let side = |at: [u32; 3]| {
        let [x, y, z] = at.map(p);
        let n = cross(sub(y, x), sub(z, x));
        let l = len(n);
        let n = if l > 0.0 { n.map(|v| v / l) } else { [0.0; 3] };
        Side {
            at,
            n,
            d: dot(n, x),
        }
    };
    let mut sides: Vec<Side> = [[a, b, c], [a, d, b], [b, d, c], [c, d, a]]
        .map(side)
        .into();
    let mut edges = HashSet::new();
    for &i in &all {
        edges.clear();
        sides.retain(|s| {
            let seen = dot(s.n, p(i)) - s.d > size * 1e-7;
            if seen {
                let [x, y, z] = s.at;
                edges.extend([(x, y), (y, z), (z, x)]);
            }
            !seen
        });
        // Where what the point sees ends, it is joined on.
        let rim = edges.iter().filter(|(x, y)| !edges.contains(&(*y, *x)));
        sides.extend(rim.map(|(x, y)| side([*x, *y, i])));
    }
    sides.into_iter().map(|s| s.at).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_with_points_inside() {
        let mut points: Vec<P> = Vec::new();
        for i in 0..125 {
            points.push([i % 5, i / 5 % 5, i / 25].map(f64::from));
        }
        let t = hull(&points);
        let volume: f64 = t
            .iter()
            .map(|t| t.map(|i| points[i as usize]))
            .map(|[a, b, c]| dot(a, cross(b, c)) / 6.0)
            .sum();
        assert!((volume - 64.0).abs() < 1e-9, "{volume}");
        assert!(hull(&points[..25]).is_empty());
        assert!(hull(&[]).is_empty());
        assert!(hull(&[[f64::NAN; 3]; 5]).is_empty());
    }
}
