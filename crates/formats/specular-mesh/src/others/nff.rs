//! The Neutral File Format (`.nff`) of Eric Haines' ray tracing scenes: balls, cones and
//! tubes, polygons with or without normals, each in the colour set last.

use std::collections::HashMap;

use super::{dyed, num, nums};
use crate::builder::{Builder, cross};
use crate::poly::{Attr, Poly, emit};
use crate::soup::Skins;
use crate::text::lines;
use crate::{Error, Limits, Mesh, Resolver, Result, Up};

enum Shape {
    Ball([f64; 4]),
    /// Both ends with how wide each is.
    Cone([f64; 4], [f64; 4]),
    Face(Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<[f32; 2]>),
}

/// Triangles all balls and cones together may take.
const ROUND: usize = 4_000_000;

pub(crate) fn read(bytes: &[u8], resolver: &dyn Resolver, limits: &Limits) -> Result<Mesh> {
    let mut rows = lines(bytes)
        .map(|l| {
            let l = String::from_utf8_lossy(l);
            let l = l.split('#').next().unwrap_or("").trim().to_owned();
            l.split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<String>>()
        })
        .filter(|w| !w.is_empty());
    let mut b = Builder::new(limits);
    b.up = Up::Y;
    let mut skins = Skins::new(resolver);
    let mut looks: HashMap<Vec<String>, u32> = HashMap::new();
    let mut look = None;
    let mut shapes: Vec<(Option<u32>, Shape)> = Vec::new();
    let mut first = true;
    while let Some(w) = rows.next() {
        if std::mem::take(&mut first) && w[0].eq_ignore_ascii_case("nff") {
            return Err(Error::Unsupported(
                "the neutral file format of WorldToolKit".into(),
            ));
        }
        match &*w[0] {
            "up" => {
                let [x, y, z] = nums::<3, _>(&w[1..]).map(f64::abs);
                if z > x.max(y) {
                    b.up = Up::Z;
                }
            }
            "f" => {
                look = Some(match looks.get(&w) {
                    Some(m) => *m,
                    None => {
                        let [red, green, blue, .., clear, _] = nums::<8, _>(&w[1..]);
                        let colour = [red, green, blue].map(|c| c as f32);
                        let file = w.get(9).map_or("", |f| &**f);
                        let own = (colour, 1.0 - clear as f32);
                        let m = dyed(&mut b, &mut skins, "", own, file);
                        looks.insert(w, m);
                        m
                    }
                });
            }
            "s" => shapes.push((look, Shape::Ball(nums(&w[1..])))),
            "c" => {
                let (Some(from), Some(to)) = (rows.next(), rows.next()) else {
                    break;
                };
                shapes.push((look, Shape::Cone(nums(&from), nums(&to))));
            }
            "p" | "pp" | "tpp" | "tp" => {
                let n = w.get(1).map_or(0.0, |w| num(w)) as usize;
                let (mut at, mut normals, mut uv) = (Vec::new(), Vec::new(), Vec::new());
                let bent = w[0].ends_with("pp");
                for _ in 0..n {
                    let Some(own) = rows.next() else { break };
                    let v: [f64; 8] = nums(&own);
                    at.push([0, 1, 2].map(|k| v[k] as f32));
                    let after = if bent {
                        normals.push([3, 4, 5].map(|k| v[k] as f32));
                        6
                    } else {
                        3
                    };
                    if w[0].starts_with('t') {
                        uv.push([v[after] as f32, 1.0 - v[after + 1] as f32]);
                    }
                }
                shapes.push((look, Shape::Face(at, normals, uv)));
            }
            _ => {}
        }
        if shapes.len() > limits.max_triangles {
            return Err(Error::TooLarge("too many shapes".into()));
        }
    }
    let round = shapes.iter().filter(|s| !matches!(s.1, Shape::Face(..)));
    // A ball of n parts around has n * (n - 2) triangles.
    let each = ROUND / round.count().max(1);
    let around = (((each as f64).sqrt() as usize + 1) & !1).clamp(8, 48);
    for (m, s) in shapes {
        b.material(m);
        match s {
            Shape::Ball([x, y, z, r]) => ball(&mut b, [x, y, z], r, around)?,
            Shape::Cone(from, to) => cone(&mut b, from, to, around)?,
            Shape::Face(at, normals, uv) => {
                let list: Vec<u32> = (0..at.len() as u32).collect();
                let count = [at.len() as u32];
                let mut p = Poly::new(&at, &count, &list);
                p.material = m;
                if !normals.is_empty() {
                    p.normals = Attr::Vertex(&normals);
                }
                if !uv.is_empty() {
                    p.uvs = Attr::Vertex(&uv);
                }
                emit(&mut b, &p, &crate::builder::Affine::IDENTITY)?;
            }
        }
    }
    b.finish()
}

/// A net of `wide` by `high` quads over the points and normals of `at`.
fn net(
    b: &mut Builder,
    (wide, high): (usize, usize),
    at: impl Fn(usize, usize) -> ([f64; 3], [f64; 3]),
) -> Result<()> {
    let first = b.vertex_count();
    for j in 0..=high {
        for i in 0..=wide {
            let (p, n) = at(i, j);
            let p = b.near.place(p);
            let uv = [i as f32 / wide as f32, 1.0 - j as f32 / high as f32];
            b.vertex(p, Some(n.map(|v| v as f32)), None, Some(uv))?;
        }
    }
    let row = wide as u32 + 1;
    for j in 0..high as u32 {
        for i in 0..wide as u32 {
            let a = first + j * row + i;
            b.triangle(a, a + 1, a + row + 1)?;
            b.triangle(a, a + row + 1, a + row)?;
        }
    }
    Ok(())
}

fn ball(b: &mut Builder, c: [f64; 3], r: f64, around: usize) -> Result<()> {
    use std::f64::consts::PI;
    net(b, (around, around / 2), |i, j| {
        let (s, k) = (i as f64 / around as f64 * 2.0 * PI).sin_cos();
        let (t, u) = (j as f64 / (around / 2) as f64 * PI).sin_cos();
        // From below to above, against the clock.
        let n = [k * t, -u, -s * t];
        ([0, 1, 2].map(|a| c[a] + n[a] * r), n)
    })
}

/// Without its ends, as the format has it.
fn cone(b: &mut Builder, from: [f64; 4], to: [f64; 4], around: usize) -> Result<()> {
    let way = [0, 1, 2].map(|k| to[k] - from[k]);
    let long = way.iter().map(|v| v * v).sum::<f64>().sqrt();
    if long <= 0.0 || !long.is_finite() {
        return Ok(());
    }
    let way = way.map(|v| (v / long) as f32);
    let other = match way[1].abs() < 0.9 {
        true => [0.0, 1.0, 0.0],
        false => [1.0, 0.0, 0.0],
    };
    let x = cross(other, way);
    let l = x.iter().map(|v| v * v).sum::<f32>().sqrt();
    let x = x.map(|v| v / l);
    let y = cross(way, x);
    // How much the side leans.
    let lean = (from[3] - to[3]) / long;
    net(b, (around, 1), |i, j| {
        let (s, c) = (i as f64 / around as f64 * 2.0 * std::f64::consts::PI).sin_cos();
        let out = [0, 1, 2].map(|k| f64::from(x[k]) * c + f64::from(y[k]) * s);
        let end = if j == 0 { from } else { to };
        let n = [0, 1, 2].map(|k| out[k] + f64::from(way[k]) * lean);
        let l = n.iter().map(|v| v * v).sum::<f64>().sqrt();
        (
            [0, 1, 2].map(|k| end[k] + out[k] * end[3]),
            n.map(|v| v / l),
        )
    })
}
