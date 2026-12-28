//! Curves as the points of a line: the cubic splines scene formats use, and NURBS. `N`
//! numbers go with every control point (a position, perhaps with a colour and a width) and
//! all are blended alike.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Basis {
    Bezier,
    BSpline,
    CatmullRom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wrap {
    Open,
    /// The end joins the start.
    Closed,
    /// Open, and it reaches its first and last control point whatever the basis.
    Pinned,
}

/// Straight pieces a curved piece is drawn with, fewer when there are very many of them.
pub(crate) fn steps(pieces: usize) -> usize {
    match pieces {
        0..20_000 => 12,
        20_000..200_000 => 6,
        _ => 3,
    }
}

pub(crate) fn cubic<const N: usize>(
    ctrl: &[[f64; N]],
    basis: Basis,
    wrap: Wrap,
    steps: usize,
) -> Vec<[f64; N]> {
    let n = ctrl.len();
    if n < 2 {
        return ctrl.to_vec();
    }
    let mut ext: Vec<[f64; N]>;
    let (ctrl, pieces, stride) = match (basis, wrap) {
        (Basis::Bezier, Wrap::Closed) => (ctrl, n / 3, 3),
        (Basis::Bezier, _) => (ctrl, (n - 1) / 3, 3),
        (_, Wrap::Closed) => (ctrl, n, 1),
        (_, Wrap::Open) => (ctrl, n.saturating_sub(3), 1),
        (_, Wrap::Pinned) => {
            let past = |a: [f64; N], b: [f64; N]| std::array::from_fn(|k| 2.0 * a[k] - b[k]);
            ext = Vec::with_capacity(n + 2);
            ext.push(past(ctrl[0], ctrl[1]));
            ext.extend_from_slice(ctrl);
            ext.push(past(ctrl[n - 1], ctrl[n - 2]));
            (&ext[..], n - 1, 1)
        }
    };
    if pieces == 0 {
        return ctrl.to_vec();
    }
    let n = ctrl.len();
    let mut out = Vec::with_capacity(pieces * steps + 1);
    for p in 0..pieces {
        let c: [[f64; N]; 4] = std::array::from_fn(|k| ctrl[(p * stride + k) % n]);
        let last = usize::from(p + 1 == pieces);
        for s in 0..steps + last {
            let t = s as f64 / steps as f64;
            let w = weights(basis, t);
            out.push(std::array::from_fn(|k| {
                (0..4).map(|i| w[i] * c[i][k]).sum()
            }));
        }
    }
    out
}

fn weights(basis: Basis, t: f64) -> [f64; 4] {
    let (u, t2, t3) = (1.0 - t, t * t, t * t * t);
    match basis {
        Basis::Bezier => [u * u * u, 3.0 * t * u * u, 3.0 * t2 * u, t3],
        Basis::BSpline => [
            u * u * u / 6.0,
            (3.0 * t3 - 6.0 * t2 + 4.0) / 6.0,
            (-3.0 * t3 + 3.0 * t2 + 3.0 * t + 1.0) / 6.0,
            t3 / 6.0,
        ],
        Basis::CatmullRom => [
            (-t3 + 2.0 * t2 - t) / 2.0,
            (3.0 * t3 - 5.0 * t2 + 2.0) / 2.0,
            (-3.0 * t3 + 4.0 * t2 + t) / 2.0,
            (t3 - t2) / 2.0,
        ],
    }
}

/// A NURBS curve of `order` (degree + 1) over `ctrl.len() + order` knots; `None` when the
/// numbers do not make one. `weights`: one for each control point, or none.
pub(crate) fn nurbs<const N: usize>(
    ctrl: &[[f64; N]],
    weights: &[f64],
    order: usize,
    knots: &[f64],
    steps: usize,
) -> Option<Vec<[f64; N]>> {
    let n = ctrl.len();
    if !(2..=32).contains(&order) || n < order || knots.len() != n + order {
        return None;
    }
    if knots
        .windows(2)
        .any(|w| w[1].is_nan() || w[0].is_nan() || w[1] < w[0])
    {
        return None;
    }
    let weight = |i: usize| match weights.len() == n {
        true if weights[i] > 0.0 => weights[i],
        _ => 1.0,
    };
    let at = |span: usize, t: f64| -> [f64; N] {
        // De Boor's scheme on weighted points.
        let mut d: Vec<([f64; N], f64)> = (0..order)
            .map(|k| {
                let i = span + 1 - order + k;
                let w = weight(i);
                (ctrl[i].map(|c| c * w), w)
            })
            .collect();
        for r in 1..order {
            for k in (r..order).rev() {
                let i = span + 1 - order + k;
                let (a, b) = (knots[i], knots[i + order - r]);
                let f = if b > a { (t - a) / (b - a) } else { 0.0 };
                let (p, q) = (d[k - 1], d[k]);
                d[k] = (
                    std::array::from_fn(|c| p.0[c] * (1.0 - f) + q.0[c] * f),
                    p.1 * (1.0 - f) + q.1 * f,
                );
            }
        }
        let (p, w) = d[order - 1];
        p.map(|c| c / w)
    };
    let steps = if order == 2 { 1 } else { steps };
    let mut out = Vec::new();
    let mut end = None;
    for span in order - 1..n {
        let (a, b) = (knots[span], knots[span + 1]);
        if b > a {
            for s in 0..steps {
                out.push(at(span, a + (b - a) * s as f64 / steps as f64));
            }
            end = Some((span, b));
        }
    }
    let (span, t) = end?;
    out.push(at(span, t));
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: [f64; 2], b: [f64; 2]) -> bool {
        (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9
    }

    #[test]
    fn splines_start_and_end_where_they_should() {
        let c = [[0.0, 0.0], [1.0, 2.0], [3.0, 2.0], [4.0, 0.0]];
        let b = cubic(&c, Basis::Bezier, Wrap::Open, 4);
        assert_eq!(b.len(), 5);
        assert!(near(b[0], c[0]) && near(b[4], c[3]) && near(b[2], [2.0, 1.5]));
        // A Catmull-Rom curve runs through the inner points, pinned through all of them.
        let r = cubic(&c, Basis::CatmullRom, Wrap::Open, 4);
        assert!(near(r[0], c[1]) && near(r[4], c[2]));
        let r = cubic(&c, Basis::CatmullRom, Wrap::Pinned, 4);
        assert!((0..4).all(|i| near(r[i * 4], c[i])));
        // Evenly spaced points on a line stay on it; a closed curve returns to its start.
        let line = [[0.0, 0.0], [1.0, 1.0], [2.0, 2.0], [3.0, 3.0], [4.0, 4.0]];
        let s = cubic(&line, Basis::BSpline, Wrap::Open, 3);
        assert!(near(s[0], [1.0, 1.0]) && near(s[s.len() - 1], [3.0, 3.0]));
        let s = cubic(&line, Basis::BSpline, Wrap::Pinned, 3);
        assert!(near(s[0], [0.0, 0.0]) && near(s[s.len() - 1], [4.0, 4.0]));
        let s = cubic(&c, Basis::BSpline, Wrap::Closed, 3);
        assert!(near(s[0], s[s.len() - 1]));
    }

    #[test]
    fn a_quarter_of_a_circle_is_round() {
        let c = [[1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        let w = [1.0, std::f64::consts::FRAC_1_SQRT_2, 1.0];
        let p = nurbs(&c, &w, 3, &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0], 8).unwrap();
        assert_eq!(p.len(), 9);
        assert!(p.iter().all(|p| (p[0].hypot(p[1]) - 1.0).abs() < 1e-9));
        assert!(near(p[8], [0.0, 1.0]));
        // Numbers that make no curve.
        assert!(nurbs(&c, &w, 3, &[0.0, 1.0], 8).is_none());
        assert!(nurbs(&c, &w, 4, &[0.0; 7], 8).is_none());
        assert!(nurbs(&c, &w, 3, &[1.0, 0.0, 0.0, 1.0, 1.0, 1.0], 8).is_none());
        assert!(nurbs(&c, &w, 3, &[0.0; 6], 8).is_none());
    }
}
