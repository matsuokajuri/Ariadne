//! 工程零件：STEP、IGES、ACIS、OpenCASCADE 的 BREP 和 FreeCAD。
//!
//! 文件里存的是精确的曲面和边界，不是三角形；`step`、`iges`、`acis`、`occt`、`freecad` 读出曲面和装配关系，
//! `mesh` 把每个面分成三角形，再交给和别的 3D 模型一样的查看器。
//! 个别面理不顺时跳过它，把数目写进说明里，不假装是完整的。

use std::sync::Arc;

use rayon::prelude::*;
use specular_core::Source;
use specular_decode::{DecodeError, Format, HeaderFacts, Result, Session};
use specular_mesh::{Bounds, Material, Mesh, Part, Unit, Up};

pub(crate) mod acis;
mod freecad;
mod iges;
mod occt;
mod p21;
mod step;
mod tolerances;

pub(crate) use specular_mesh::curved::geom;
use specular_mesh::curved::{FINE, TURN, extent, mesh, patch};

use geom::{P, Place, dist};
use mesh::{Face, Patch};

type Colour = [f32; 4];

const MOST_TRIANGLES: usize = 40_000_000;

#[derive(Debug, Default)]
struct Shape {
    faces: Vec<(Face, Option<Colour>)>,
    /// 文件里已经分好的三角形。
    ready: Painting,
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
    /// 读不懂的面。
    missed: usize,
    /// 画在零件旁边的尺寸和公差，和放在哪几处。
    remarks: Vec<(Shape, Vec<Place>)>,
    /// 用文字写着的尺寸和公差。
    told: Vec<(String, String)>,
}

/// 一个形状的三角形和颜色。
type Painting = Vec<(Patch, Option<Colour>)>;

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
    show(source, format, model, t)
}

/// ACIS、OpenCASCADE 的形状，和 FreeCAD 的文档；`None`：不是。
pub fn open_shape(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let t = std::time::Instant::now();
    let b = source.bytes();
    let mut format = Format::Brep;
    let model = if b.starts_with(b"PK") {
        format = Format::FreeCad;
        freecad::read(b)?
    } else if acis::sniff(b) {
        format = Format::Acis;
        acis::read(b)
    } else if occt::sniff(b) {
        occt::read(b)
    } else {
        return None;
    };
    Some(match model {
        Some(m) => show(source, format, m, t),
        None => Err(crate::broken()),
    })
}

fn show(
    source: &Arc<Source>,
    format: Format,
    model: Model,
    t: std::time::Instant,
) -> Result<Arc<dyn Session>> {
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
    fields.extend(m.told.iter().cloned());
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

/// IFC 建筑模型里的精确曲面：解析库把它们改写成 STEP 交过来，这里读出来分成三角形。
pub(crate) struct ForIfc;

impl specular_mesh::ifc::BrepTessellator for ForIfc {
    fn tessellate(
        &self,
        step: &[u8],
    ) -> std::result::Result<specular_mesh::ifc::Tessellation, String> {
        let mut m = step::read(step).ok_or("not a STEP file")?;
        let (patches, lost) = triangles(&mut m);
        let mut o = specular_mesh::ifc::Tessellation {
            // 写进去的单位是米，读出来是毫米。
            metres_per_unit: 0.001,
            faces_unmeshed: (lost + m.missed) as u32,
            ..Default::default()
        };
        for u in &m.uses {
            let (mut at, mut tri) = (vec![], vec![]);
            for (p, _) in &patches[u.shape] {
                let base = at.len() as u32;
                at.extend(p.at.iter().map(|q| u.place.at(*q).map(|v| v as f32)));
                tri.extend(p.tri.iter().flatten().map(|i| base + i));
            }
            o.parts.push((u.name.clone().unwrap_or_default(), at, tri));
        }
        Ok(o)
    }
}

/// 每个形状的三角形，和理不顺的面有几个。
fn triangles(m: &mut Model) -> (Vec<Painting>, usize) {
    let sizes: Vec<f64> = m
        .shapes
        .iter()
        .map(|s| {
            let edges = s.faces.iter().flat_map(|f| f.0.loops.iter().flatten());
            extent(edges.chain(s.ready.iter().flat_map(|p| &p.0.at)))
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
        .map(|&(i, j)| patch(&m.shapes[i].faces[j].0, sizes[i]))
        .collect();
    let mut lost = 0;
    let mut patches: Vec<Painting> = m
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
    (patches, lost)
}

fn build(mut m: Model) -> Result<Mesh> {
    if m.shapes
        .iter()
        .all(|s| s.faces.is_empty() && s.ready.is_empty())
    {
        wires(&mut m);
    }
    let (patches, lost) = triangles(&mut m);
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
        motion: None,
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
    beside(m.remarks, far, &mut out);
    Ok(out)
}

/// 标注用的颜色，文件没写时。
const REMARK: Colour = [0.13, 0.42, 0.86, 1.0];

/// 尺寸和公差画在零件旁边：自成一种材质，查看时可以关掉。
fn beside(all: Vec<(Shape, Vec<Place>)>, far: P, out: &mut Mesh) {
    // 粗细按零件的大小定。
    let b = out.bounds;
    let size = (0..3).map(|i| f64::from(b.max[i] - b.min[i]).powi(2));
    let thick = size.sum::<f64>().sqrt() / 1400.0;
    if all.is_empty() || !(thick > 0.0 && thick.is_finite()) {
        return;
    }
    let mut kinds: Vec<([u32; 4], Vec<Patch>)> = Vec::new();
    for (s, places) in all {
        let Shape { ready, lines, .. } = s;
        for at in &places {
            let r = thick / geom::len(at.m[0]).max(1e-300);
            let own = lines.iter().map(|(l, c)| (tube(l, r), *c));
            for (mut p, c) in own.chain(ready.iter().cloned()) {
                p.at.iter_mut().for_each(|q| *q = at.at(*q));
                p.normal.iter_mut().for_each(|n| *n = at.turn_normal(*n));
                let key = c.unwrap_or(REMARK).map(f32::to_bits);
                match kinds.iter_mut().find(|k| k.0 == key) {
                    Some(k) => k.1.push(p),
                    None => kinds.push((key, vec![p])),
                }
            }
        }
    }
    let single = |p: P| p.map(|v| v as f32);
    for (key, all) in kinds {
        let first = (out.indices.len() / 3) as u32;
        for p in all {
            let room = MOST_TRIANGLES.saturating_sub(out.indices.len() / 3);
            if p.tri.len() > room {
                break;
            }
            let base = out.positions.len() as u32;
            for (q, n) in p.at.iter().zip(&p.normal) {
                let q = single(geom::sub(*q, far));
                out.bounds.add(q);
                out.positions.push(q);
                out.normals.push(single(*n));
            }
            out.indices.extend(p.tri.iter().flatten().map(|i| base + i));
        }
        out.materials.push(Material {
            name: t!("尺寸和公差").to_owned(),
            base_color: linear(key.map(f32::from_bits)),
            unlit: true,
            aside: true,
            ..Material::default()
        });
        out.parts.push(Part {
            first,
            count: (out.indices.len() / 3) as u32 - first,
            material: Some(out.materials.len() as u32 - 1),
        });
    }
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

#[cfg(test)]
mod tests;
