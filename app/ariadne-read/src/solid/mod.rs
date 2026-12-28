//! 工程零件：STEP 和 IGES。
//!
//! 文件里存的是精确的曲面和边界，不是三角形；`step`、`iges` 读出曲面和装配关系，
//! `mesh` 把每个面分成三角形，再交给和别的 3D 模型一样的查看器。
//! 个别面理不顺时跳过它，把数目写进说明里，不假装是完整的。

use std::sync::Arc;

use rayon::prelude::*;
use specular_core::Source;
use specular_decode::{DecodeError, Format, HeaderFacts, Result, Session};
use specular_mesh::{Bounds, Material, Mesh, Part, Unit, Up};

pub(crate) mod geom;
mod iges;
mod mesh;
mod p21;
mod step;

use geom::{P, Place, dist};
use mesh::{Face, Patch};

type Colour = [f32; 4];

/// 弯的地方每一步最多拐多少（弧度），离真正的曲面最多差多少（和自己的大小比）。
const TURN: f64 = 0.3;
const FINE: f64 = 0.0015;
/// 和整个模型比，再细就看不出来了。
const FLOOR: f64 = 1e-5;
const MOST_TRIANGLES: usize = 40_000_000;

#[derive(Debug, Default)]
struct Shape {
    faces: Vec<(Face, Option<Colour>)>,
    /// 文件里已经分好的三角形。
    ready: Vec<(Patch, Option<Colour>)>,
    /// 单独的线。整个文件都没有面时才画。
    lines: Vec<(Vec<P>, Option<Colour>)>,
}

impl Shape {
    fn is_empty(&self) -> bool {
        self.faces.is_empty() && self.ready.is_empty() && self.lines.is_empty()
    }
}

/// 一个形状放在一个地方。
#[derive(Debug)]
struct Use {
    shape: usize,
    place: Place,
    colour: Option<Colour>,
    name: Option<String>,
}

/// 读出来的零件，单位毫米。
#[derive(Debug, Default)]
pub struct Model {
    shapes: Vec<Shape>,
    uses: Vec<Use>,
    title: Option<String>,
    system: Option<String>,
    notes: Vec<String>,
}

pub fn is_solid(ext: &str) -> bool {
    matches!(ext, "stp" | "step" | "p21" | "igs" | "iges")
}

pub fn is_step(b: &[u8]) -> bool {
    b[..b.len().min(64)]
        .trim_ascii_start()
        .starts_with(b"ISO-10303-21")
}

pub fn open(source: &Arc<Source>) -> Result<Arc<dyn Session>> {
    let t = std::time::Instant::now();
    let b = source.bytes();
    let (format, model) = if is_step(b) {
        (Format::Step, step::read(b))
    } else {
        (Format::Iges, iges::read(b))
    };
    let model =
        model.ok_or_else(|| DecodeError::Malformed("not a whole STEP or IGES file".into()))?;
    let facts = facts(&model);
    let mesh = build(model)?;
    specular_log::debug!(target: specular_log::DECODE, "{} triangles in {} ms", mesh.triangle_count(), t.elapsed().as_millis());
    Ok(specular_decode::mesh_session(
        Arc::clone(source),
        format,
        mesh,
        Some(facts),
    ))
}

fn facts(m: &Model) -> HeaderFacts {
    let mut fields = vec![(t!("零件").to_owned(), m.uses.len().to_string())];
    let mut names: Vec<&String> = m.uses.iter().filter_map(|u| u.name.as_ref()).collect();
    names.sort();
    names.dedup();
    fields.extend(
        names
            .into_iter()
            .take(200)
            .map(|n| (t!("名称").to_owned(), n.clone())),
    );
    HeaderFacts {
        fields,
        ..Default::default()
    }
}

/// 屏幕上的颜色值换成光的强弱。
fn linear(c: Colour) -> Colour {
    let l = |v: f32| {
        if v <= 0.040_45 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    [l(c[0]), l(c[1]), l(c[2]), c[3]]
}

fn build(mut m: Model) -> Result<Mesh> {
    if m.shapes
        .iter()
        .all(|s| s.faces.is_empty() && s.ready.is_empty())
    {
        wires(&mut m);
    }
    let sizes: Vec<f64> = m
        .shapes
        .iter()
        .map(|s| {
            let (mut a, mut b) = ([f64::MAX; 3], [f64::MIN; 3]);
            let points = s
                .faces
                .iter()
                .flat_map(|f| f.0.loops.iter().flatten())
                .chain(s.ready.iter().flat_map(|p| &p.0.at));
            for p in points {
                for i in 0..3 {
                    a[i] = a[i].min(p[i]);
                    b[i] = b[i].max(p[i]);
                }
            }
            if a[0] > b[0] { 1.0 } else { dist(a, b) }
        })
        .collect();
    // 所有零件的面一起分，核都用上；大的面不会拖住别的。
    let jobs: Vec<(usize, usize)> = m
        .shapes
        .iter()
        .enumerate()
        .flat_map(|(i, s)| (0..s.faces.len()).map(move |j| (i, j)))
        .collect();
    let done: Vec<Option<Patch>> = jobs
        .par_iter()
        .map(|&(i, j)| {
            let f = &m.shapes[i].faces[j].0;
            let own = f
                .loops
                .iter()
                .flatten()
                .fold(0.0, |d: f64, p| d.max(dist(*p, f.loops[0][0])));
            let own = if own > 0.0 { own } else { f.surface.size() };
            mesh::mesh(f, (own * FINE * 0.4).max(sizes[i] * FLOOR), TURN)
        })
        .collect();
    let mut lost = 0;
    let mut patches: Vec<Vec<(Patch, Option<Colour>)>> = m
        .shapes
        .iter_mut()
        .map(|s| std::mem::take(&mut s.ready))
        .collect();
    for ((i, j), p) in jobs.into_iter().zip(done) {
        match p {
            Some(p) => patches[i].push((p, m.shapes[i].faces[j].1)),
            None => lost += 1,
        }
    }
    if lost > 0 {
        let told = tf!("{n} 个面的边界无效，未显示", n = lost);
        m.notes.push(crate::partial::own(told));
    }
    let count: usize = m
        .uses
        .iter()
        .flat_map(|u| &patches[u.shape])
        .map(|p| p.0.tri.len())
        .sum();
    if count == 0 {
        return Err(crate::told(t!(
            "文件不包含可显示的面，仅有线、点或说明文字"
        )));
    }
    if count > MOST_TRIANGLES {
        return Err(DecodeError::TooLarge);
    }
    // 同一种颜色的放在一起。
    let mut by_colour: Vec<Painted<'_>> = vec![];
    for u in &m.uses {
        for (p, c) in &patches[u.shape] {
            let key = c.or(u.colour).map(|c| c.map(f32::to_bits));
            match by_colour.iter_mut().find(|b| b.0 == key) {
                Some(b) => b.1.push((u, p)),
                None => by_colour.push((key, vec![(u, p)])),
            }
        }
    }
    let mut out = Mesh {
        format: None,
        positions: Vec::with_capacity(count),
        normals: Vec::with_capacity(count),
        colors: None,
        uvs: None,
        indices: Vec::with_capacity(count * 3),
        parts: vec![],
        materials: vec![],
        images: vec![],
        unit: Unit::Millimetre,
        up: Up::Z,
        bounds: Bounds::EMPTY,
        flat: false,
        file_normals: true,
        notes: m.notes,
        title: m.title,
        generator: m.system,
        thin: Default::default(),
    };
    // 离原点很远的模型先挪近，单精度才不会抖。
    let far = centre(&by_colour);
    let single = |p: P| p.map(|v| v as f32);
    for (key, list) in by_colour {
        let first = (out.indices.len() / 3) as u32;
        for (u, p) in &list {
            let base = out.positions.len() as u32;
            for (q, n) in p.at.iter().zip(&p.normal) {
                let q = single(geom::sub(u.place.at(*q), far));
                out.bounds.add(q);
                out.positions.push(q);
                out.normals.push(single(u.place.turn_normal(*n)));
            }
            let back = u.place.flips();
            out.indices.extend(
                p.tri
                    .iter()
                    .flat_map(|t| if back { [t[0], t[2], t[1]] } else { *t })
                    .map(|i| base + i),
            );
        }
        let material = key.map(|k| {
            let name = list[0].0.name.clone().unwrap_or_default();
            out.materials.push(Material {
                name,
                base_color: linear(k.map(f32::from_bits)),
                texture: None,
                ..Material::default()
            });
            out.materials.len() as u32 - 1
        });
        out.parts.push(Part {
            first,
            count: (out.indices.len() / 3) as u32 - first,
            material,
        });
    }
    Ok(out)
}

/// 只有线框的文件：每条线做成细细的三棱管，也能转着看。
fn wires(m: &mut Model) {
    let (mut a, mut b) = ([f64::MAX; 3], [f64::MIN; 3]);
    for u in &m.uses {
        for p in m.shapes[u.shape].lines.iter().flat_map(|l| &l.0) {
            let p = u.place.at(*p);
            for i in 0..3 {
                a[i] = a[i].min(p[i]);
                b[i] = b[i].max(p[i]);
            }
        }
    }
    let size = dist(a, b);
    if !(size > 0.0 && size.is_finite()) {
        return;
    }
    let mut thick = vec![0.0; m.shapes.len()];
    for u in &m.uses {
        thick[u.shape] = size / 1100.0 / geom::len(u.place.m[0]).max(1e-300);
    }
    for (s, r) in m.shapes.iter_mut().zip(thick) {
        let lines = std::mem::take(&mut s.lines);
        s.ready
            .extend(lines.into_iter().map(|(l, c)| (tube(&l, r), c)));
    }
}

fn tube(line: &[P], r: f64) -> Patch {
    let mut o = Patch::default();
    for w in line.windows(2) {
        let Some(f) = geom::Frame::new(w[0], geom::sub(w[1], w[0]), None) else {
            continue;
        };
        let from = o.at.len() as u32;
        for i in 0..3 {
            let a = f64::from(i) / 3.0 * std::f64::consts::TAU;
            let n = f.along(a.cos(), a.sin(), 0.0);
            for p in w {
                o.at.push(geom::add(*p, geom::mul(n, r)));
                o.normal.push(n);
            }
        }
        for i in 0..3 {
            let (a, b) = (from + i * 2, from + (i + 1) % 3 * 2);
            o.tri.extend([[a, b, b + 1], [a, b + 1, a + 1]]);
        }
    }
    o
}

/// 一种颜色和涂它的面。
type Painted<'a> = (Option<[u32; 4]>, Vec<(&'a Use, &'a Patch)>);

/// 模型离原点比自己的大小还远得多时，它的位置；否则是零。
fn centre(list: &[Painted<'_>]) -> P {
    let (mut a, mut b) = ([f64::MAX; 3], [f64::MIN; 3]);
    for (u, p) in list.iter().flat_map(|l| &l.1) {
        for q in p.at.iter().step_by((p.at.len() / 16).max(1)) {
            let q = u.place.at(*q);
            for i in 0..3 {
                a[i] = a[i].min(q[i]);
                b[i] = b[i].max(q[i]);
            }
        }
    }
    let mid = geom::lerp(a, b, 0.5);
    if geom::len(mid) > dist(a, b) * 1000.0 {
        mid
    } else {
        [0.0; 3]
    }
}
