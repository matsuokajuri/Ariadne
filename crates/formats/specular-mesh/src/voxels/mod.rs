//! Models made of cubes: MagicaVoxel scenes ([`magica`]), Goxel ([`goxel`]), Qubicle and
//! binvox ([`boxes`]) and
//! Minecraft buildings ([`blocks`]). All fill [`Cells`], whose outside becomes faces here.

mod blocks;
mod boxes;
mod goxel;
mod magica;
mod nbt;
mod shapes;
mod tints;

pub(crate) use blocks::read_blocks;

/// Whether the first bytes are a voxel file's (Qubicle's have no signature).
pub(crate) fn is_vox(d: &[u8]) -> bool {
    magica::is_vox(d) || boxes::is_binvox(d) || goxel::is_gox(d)
}

pub(crate) fn read_vox(d: &[u8], limits: &Limits) -> Result<Mesh> {
    if magica::is_vox(d) {
        magica::read_vox(d, limits)
    } else if goxel::is_gox(d) {
        goxel::read_gox(d, limits)
    } else if boxes::is_binvox(d) {
        boxes::read_binvox(d, limits)
    } else {
        boxes::read_qb(d, limits)
    }
}

use std::collections::HashMap;

use crate::builder::Builder;
use crate::{Limits, Material, Mesh, Result};

/// What a cube looks like.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Look {
    /// sRGB; an alpha below 255 can be seen through.
    pub color: [u8; 4],
    /// Shines by itself.
    pub glows: bool,
}

impl Look {
    pub fn new([r, g, b]: [u8; 3]) -> Look {
        Look {
            color: [r, g, b, 255],
            glows: false,
        }
    }

    pub fn clear(&self) -> bool {
        self.color[3] < 255
    }
}

/// A box of cubes: 0 is empty, `i + 1` is look `i`.
pub(crate) struct Cells {
    pub size: [usize; 3],
    pub at: Vec<u16>,
}

/// Above this many faces, neighbours of one colour become one rectangle.
const MANY: usize = 400_000;

/// The six directions: the axis a face looks along and whether towards larger numbers.
const SIDES: [(usize, bool); 6] = [
    (0, true),
    (0, false),
    (1, true),
    (1, false),
    (2, true),
    (2, false),
];

/// The materials of a model, one for each way of looking.
#[derive(Default)]
pub(crate) struct Paint {
    known: HashMap<(u8, bool), u32>,
}

impl Paint {
    pub fn wear(&mut self, b: &mut Builder, look: Look) {
        let key = (look.color[3], look.glows);
        let m = *self.known.entry(key).or_insert_with(|| {
            b.add_material(Material {
                base_color: [1.0, 1.0, 1.0, f32::from(look.color[3]) / 255.0],
                unlit: look.glows,
                ..Material::default()
            })
        });
        b.material(Some(m));
    }

    /// One flat side of a box: a corner, its size along the two other axes in order.
    pub fn side(
        &mut self,
        b: &mut Builder,
        look: Look,
        (axis, up): (usize, bool),
        from: [f32; 3],
        size: [f32; 2],
    ) -> Result<()> {
        self.wear(b, look);
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        let mut normal = [0.0; 3];
        normal[axis] = if up { 1.0 } else { -1.0 };
        let [r, g, bl, _] = look.color;
        let mut idx = [0; 4];
        for (k, [a, c]) in [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]
            .into_iter()
            .enumerate()
        {
            let mut p = from;
            p[u] += a * size[0];
            p[v] += c * size[1];
            idx[k] = b.vertex(p, Some(normal), Some([r, g, bl, 255]), None)?;
        }
        if !up {
            idx.reverse();
        }
        b.triangle(idx[0], idx[1], idx[2])?;
        b.triangle(idx[0], idx[2], idx[3])
    }
}

/// One face among those that look the same way: its plane, row and place in the row.
struct Face {
    plane: u32,
    row: u32,
    at: u32,
    long: u32,
    tall: u32,
    kind: u16,
}

impl Cells {
    pub fn get(&self, p: [usize; 3]) -> u16 {
        self.at[(p[2] * self.size[1] + p[1]) * self.size[0] + p[0]]
    }

    fn beside(&self, p: [usize; 3], axis: usize, up: bool) -> u16 {
        let mut q = p;
        q[axis] = match up {
            true if p[axis] + 1 < self.size[axis] => p[axis] + 1,
            false if p[axis] > 0 => p[axis] - 1,
            _ => return 0,
        };
        self.get(q)
    }

    /// The faces between a cube and nothing, or something else that is seen through; `place`
    /// moves a corner to where it belongs.
    pub fn pour(
        &self,
        b: &mut Builder,
        paint: &mut Paint,
        looks: &[Look],
        place: impl Fn([f32; 3]) -> [f32; 3],
    ) -> Result<()> {
        let mut sides: Vec<Vec<Face>> = Vec::with_capacity(6);
        let mut total = 0;
        for (axis, up) in SIDES {
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            let mut out = Vec::new();
            for plane in 0..self.size[axis] {
                for row in 0..self.size[v] {
                    for at in 0..self.size[u] {
                        let mut p = [0; 3];
                        (p[axis], p[u], p[v]) = (plane, at, row);
                        let kind = self.get(p);
                        if kind == 0 {
                            continue;
                        }
                        let other = self.beside(p, axis, up);
                        let hidden =
                            other == kind || other != 0 && !looks[usize::from(other) - 1].clear();
                        if !hidden {
                            out.push(Face {
                                plane: plane as u32,
                                row: row as u32,
                                at: at as u32,
                                long: 1,
                                tall: 1,
                                kind,
                            });
                        }
                    }
                }
            }
            total += out.len();
            sides.push(out);
        }
        if total > MANY {
            for s in &mut sides {
                *s = joined(std::mem::take(s), looks);
            }
        }
        for ((axis, up), faces) in SIDES.into_iter().zip(sides) {
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            for f in faces {
                let mut from = [0.0; 3];
                from[axis] = (f.plane + u32::from(up)) as f32;
                (from[u], from[v]) = (f.at as f32, f.row as f32);
                let size = [f.long as f32, f.tall as f32];
                let look = looks[usize::from(f.kind) - 1];
                paint.side(b, look, (axis, up), place(from), size)?;
            }
        }
        Ok(())
    }
}

/// Neighbours of one look made into rectangles: first along their rows, then across them.
fn joined(faces: Vec<Face>, looks: &[Look]) -> Vec<Face> {
    let same = |a: u16, b: u16| looks[usize::from(a) - 1] == looks[usize::from(b) - 1];
    let mut rows: Vec<Face> = Vec::new();
    for f in faces {
        match rows.last_mut() {
            Some(l)
                if (l.plane, l.row, l.at + l.long) == (f.plane, f.row, f.at)
                    && same(l.kind, f.kind) =>
            {
                l.long += 1;
            }
            _ => rows.push(f),
        }
    }
    let mut out: Vec<Face> = Vec::new();
    // What ended in the row before: by where it starts.
    let mut open: HashMap<u32, usize> = HashMap::new();
    let mut here = (u32::MAX, u32::MAX);
    let mut next: HashMap<u32, usize> = HashMap::new();
    for f in rows {
        if here != (f.plane, f.row) {
            open = std::mem::take(&mut next);
            if here.0 != f.plane || here.1 + 1 != f.row {
                open.clear();
            }
            here = (f.plane, f.row);
        }
        let on = open.get(&f.at).copied().filter(|i| {
            let o = &out[*i];
            o.long == f.long && same(o.kind, f.kind)
        });
        let i = match on {
            Some(i) => {
                out[i].tall += 1;
                i
            }
            None => {
                out.push(f);
                out.len() - 1
            }
        };
        next.insert(out[i].at, i);
    }
    out
}

#[cfg(test)]
mod tests;
