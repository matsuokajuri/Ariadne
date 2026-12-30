//! Pictures that LightWave lays over a surface by where its points are, not by coordinates
//! stored with them: flat, around a cylinder or a sphere, or from the six sides of a cube.

use std::f64::consts::{PI, TAU};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Way {
    #[default]
    Flat,
    Cylinder,
    Sphere,
    Cube,
}

#[derive(Clone, Debug)]
pub struct Wrap {
    pub way: Way,
    /// The axis it is seen along, or that it goes around.
    pub axis: usize,
    pub center: [f64; 3],
    pub size: [f64; 3],
    /// Heading, pitch and bank.
    pub turn: [f64; 3],
    /// How many times the picture goes around, and from pole to pole.
    pub times: [f64; 2],
}

impl Default for Wrap {
    fn default() -> Wrap {
        Wrap {
            way: Way::Flat,
            axis: 2,
            center: [0.0; 3],
            size: [1.0; 3],
            turn: [0.0; 3],
            times: [1.0; 2],
        }
    }
}

/// Which way a face looks, as long as it is large.
fn facing(points: &[[f64; 3]]) -> [f64; 3] {
    let mut n = [0.0; 3];
    for (i, a) in points.iter().enumerate() {
        let b = points[(i + 1) % points.len()];
        for (k, n) in n.iter_mut().enumerate() {
            let (u, v) = ((k + 1) % 3, (k + 2) % 3);
            *n += (a[u] - b[u]) * (a[v] + b[v]);
        }
    }
    n
}

/// The angle about the y axis, zero at z.
fn around(x: f64, z: f64) -> f64 {
    if x == 0.0 && z == 0.0 {
        0.0
    } else {
        (-x).atan2(z).rem_euclid(TAU)
    }
}

impl Wrap {
    /// A point in the space of the picture.
    fn own(&self, p: [f32; 3]) -> [f64; 3] {
        let mut p: [f64; 3] = std::array::from_fn(|k| f64::from(p[k]) - self.center[k]);
        // Turned back: heading, pitch, bank.
        for (axis, angle) in [1, 0, 2].into_iter().zip(self.turn) {
            if angle != 0.0 {
                let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
                let (s, c) = (-angle).sin_cos();
                (p[u], p[v]) = (p[u] * c - p[v] * s, p[u] * s + p[v] * c);
            }
        }
        p
    }

    /// Where the corners of a face are on the picture, from its top left corner.
    pub fn corners(&self, points: &[[f32; 3]]) -> Vec<[f32; 2]> {
        let part = |p: &[f64; 3], k: usize| {
            let size = if self.size[k].abs() > 1e-9 {
                self.size[k]
            } else {
                1.0
            };
            p[k] / size
        };
        let flat = |p: &[f64; 3], axis: usize| match axis {
            0 => [part(p, 2) + 0.5, 0.5 - part(p, 1)],
            1 => [part(p, 0) + 0.5, 0.5 - part(p, 2)],
            _ => [part(p, 0) + 0.5, 0.5 - part(p, 1)],
        };
        let own: Vec<[f64; 3]> = points.iter().map(|p| self.own(*p)).collect();
        if matches!(self.way, Way::Flat | Way::Cube) {
            let axis = if self.way == Way::Cube {
                let n = facing(&own).map(f64::abs);
                (0..3).max_by(|a, b| n[*a].total_cmp(&n[*b])).unwrap_or(2)
            } else {
                self.axis
            };
            return own
                .iter()
                .map(|p| flat(p, axis).map(|v| v as f32))
                .collect();
        }
        // The same thing for each axis: x to the side, y along the axis, z at the seam.
        let along = |p: &[f64; 3]| match self.axis {
            0 => [p[2], p[0], -p[1]],
            1 => [-p[0], p[1], p[2]],
            _ => [-p[0], p[2], -p[1]],
        };
        let mut out: Vec<([f64; 2], bool)> = Vec::with_capacity(own.len());
        for p in &own {
            let [x, y, z] = along(p);
            let u = 1.0 - around(x, z) / TAU;
            let v = if self.way == Way::Cylinder {
                0.5 - part(p, self.axis)
            } else {
                0.5 - y.atan2(x.hypot(z)) / PI
            };
            out.push(([u, v], x.hypot(z) < 1e-6 * y.abs().max(1e-12)));
        }
        // A face over the seam stays in one piece: its corners are less than half the way
        // around from each other.
        let first = out.iter().find(|c| !c.1).map_or(0.0, |c| c.0[0]);
        let (mut sum, mut count) = (0.0, 0.0);
        for (c, _) in out.iter_mut().filter(|c| !c.1) {
            c[0] -= (c[0] - first).round();
            sum += c[0];
            count += 1.0;
        }
        // A pole is everywhere at once: the middle of the others.
        for (c, _) in out.iter_mut().filter(|c| c.1) {
            c[0] = if count > 0.0 { sum / count } else { 0.5 };
        }
        let high = if self.way == Way::Sphere {
            self.times[1]
        } else {
            1.0
        };
        out.iter()
            .map(|(c, _)| [(c[0] * self.times[0]) as f32, (c[1] * high) as f32])
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: [f32; 2], b: [f32; 2]) -> bool {
        (a[0] - b[0]).abs() < 1e-5 && (a[1] - b[1]).abs() < 1e-5
    }

    fn at(w: &Wrap, p: [f32; 3]) -> [f32; 2] {
        w.corners(&[p])[0]
    }

    #[test]
    fn flat_and_from_six_sides() {
        let mut w = Wrap {
            center: [1.0, 0.0, 0.0],
            size: [2.0, 4.0, 8.0],
            ..Wrap::default()
        };
        assert!(
            near(at(&w, [2.0, 2.0, 9.0]), [1.0, 0.0]),
            "the top right corner"
        );
        w.axis = 1;
        assert!(near(at(&w, [0.0, 2.0, -4.0]), [0.0, 1.0]));
        w.axis = 0;
        assert!(near(at(&w, [5.0, 0.0, 4.0]), [1.0, 0.5]));
        w.way = Way::Cube;
        let own = w.corners(&[[1.0, 0.0, 4.0], [1.1, 0.0, 0.0], [1.0, 2.0, 0.0]]);
        assert!(near(own[0], [1.0, 0.5]) && near(own[2], [0.5, 0.0]));
        // A quarter turn about z: what was up is to the side.
        let w = Wrap {
            turn: [0.0, 0.0, std::f64::consts::FRAC_PI_2],
            ..Wrap::default()
        };
        assert!(near(at(&w, [0.0, 0.5, 0.0]), [1.0, 0.5]));
    }

    #[test]
    fn around_things() {
        let mut w = Wrap {
            way: Way::Sphere,
            axis: 1,
            ..Wrap::default()
        };
        // The middle of the picture is in front, its right half on the right.
        assert!(near(at(&w, [0.0, 0.0, -1.0]), [0.5, 0.5]));
        assert!(near(at(&w, [1.0, 0.0, 0.0]), [0.75, 0.5]));
        assert!(near(at(&w, [0.0, 1.0, -1.0]), [0.5, 0.25]));
        // Over the seam and at the pole.
        let own = w.corners(&[[0.1, 0.0, 1.0], [-0.1, 0.0, 1.0], [0.0, 1.0, 0.0]]);
        assert!((own[0][0] - own[1][0]).abs() < 0.1, "{own:?}");
        assert!((own[2][0] - (own[0][0] + own[1][0]) / 2.0).abs() < 1e-5);
        assert_eq!(own[2][1], 0.0);
        w.times = [2.0, 3.0];
        assert!(near(at(&w, [0.0, 0.0, -1.0]), [1.0, 1.5]));
        w.way = Way::Cylinder;
        w.size[1] = 2.0;
        assert!(near(at(&w, [0.0, 1.0, -1.0]), [1.0, 0.0]));
    }
}
