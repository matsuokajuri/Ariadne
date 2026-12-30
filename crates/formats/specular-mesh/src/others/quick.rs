//! Quick3D objects and scenes (`.q3o`, `.q3s`): meshes of polygons with normals and texture
//! coordinates, materials, and textures kept in the file.

use crate::builder::{Affine, Builder, srgb_to_linear};
use crate::poly::{Attr, Poly, emit};
use crate::soup::{Bin, tga, wearing};
use crate::{Limits, Mesh, Result, Up, bad};

pub(crate) fn is(d: &[u8]) -> bool {
    d.starts_with(b"quick3Do") || d.starts_with(b"quick3Ds")
}

#[derive(Default)]
struct Own {
    at: Vec<[f32; 3]>,
    counts: Vec<u32>,
    indices: Vec<u32>,
    normals: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    corners: Vec<u32>,
}

/// The bytes from a place on, read one after the other.
struct Walk<'a> {
    d: Bin<'a>,
    at: usize,
}

impl Walk<'_> {
    fn count(&mut self, size: usize) -> Result<usize> {
        let n = self.d.len(self.at);
        self.at += 4;
        match n.checked_mul(size) {
            Some(b) if self.at + b <= self.d.0.len() => Ok(n),
            _ => bad("Quick3D: a list runs past the end of the file"),
        }
    }

    fn floats<const N: usize>(&mut self) -> [f32; N] {
        let from = self.at;
        self.at += 4 * N;
        std::array::from_fn(|i| self.d.f32(from + 4 * i))
    }

    fn whole(&mut self) -> u32 {
        self.at += 4;
        self.d.u32(self.at - 4)
    }

    fn name(&mut self) -> String {
        let own = self.d.raw(self.at, 1024);
        self.at += own.len() + 1;
        crate::text::string(own)
    }

    fn mesh(&mut self, textures: usize, marks: bool) -> Result<Own> {
        let mut m = Own::default();
        for _ in 0..self.count(12)? {
            m.at.push(self.floats());
        }
        let faces = self.count(2)?;
        for i in 0..faces {
            m.counts.push(u32::from(self.d.u16(self.at + 2 * i)));
        }
        self.at += 2 * faces;
        let corners: usize = m.counts.iter().map(|c| *c as usize).sum();
        if self.at + 4 * corners > self.d.0.len() {
            return bad("Quick3D: faces run past the end of the file");
        }
        for _ in 0..corners {
            m.indices.push(self.whole());
        }
        for _ in 0..self.count(12)? {
            m.normals.push(self.floats());
        }
        let uvs = self.count(8)?;
        if textures > 0 && uvs > 0 {
            for _ in 0..uvs {
                let [u, v] = self.floats();
                m.uvs.push([u, 1.0 - v]);
            }
            for _ in 0..corners.min(self.d.0.len() / 4) {
                m.corners.push(self.whole());
            }
        }
        // Its middle and how far it reaches.
        self.at += 36;
        if marks {
            self.at += faces;
        }
        Ok(m)
    }
}

pub(crate) fn read(d: &[u8], limits: &Limits) -> Result<Mesh> {
    if !is(d) || d.len() < 22 {
        return bad("not a Quick3D file");
    }
    let marks = d[8] == b'3' && d[9] > b'0';
    let mut w = Walk { d: Bin(d), at: 10 };
    let [meshes, materials, textures] = [(); 3].map(|()| w.whole() as usize);
    let mut own: Vec<Own> = Vec::new();
    let mut looks: Vec<(String, [f32; 3], f32, u32)> = Vec::new();
    let mut b = Builder::new(limits);
    b.up = Up::Y;
    let mut images = Vec::new();
    while let Some(kind) = d.get(w.at) {
        w.at += 1;
        match kind {
            b'm' if own.is_empty() => {
                for _ in 0..meshes {
                    own.push(w.mesh(textures, marks)?);
                }
            }
            b'c' if looks.is_empty() => {
                for _ in 0..materials {
                    if w.at >= d.len() {
                        break;
                    }
                    let name = w.name();
                    let [_, colour, _]: [[f32; 3]; 3] = [(); 3].map(|()| w.floats());
                    let [solid] = w.floats();
                    looks.push((name, colour, solid, w.whole()));
                }
            }
            b't' if images.is_empty() => {
                for _ in 0..textures {
                    w.name();
                    let [wide, high] = [(); 2].map(|()| w.whole() as usize);
                    let bytes = wide.checked_mul(high).and_then(|n| n.checked_mul(3));
                    let own = bytes.and_then(|n| d.get(w.at..w.at.checked_add(n)?));
                    let Some(own) = own.filter(|_| wide.max(high) < 65536) else {
                        break;
                    };
                    w.at += own.len();
                    let pixels = own.as_chunks::<3>().0.iter();
                    let image = tga(wide, high, pixels.map(|p| [p[0], p[1], p[2], 255]));
                    images.push(b.add_image(image));
                }
            }
            // The camera and the light: nothing to see.
            _ => break,
        }
    }
    let looks: Vec<u32> = looks
        .into_iter()
        .map(|(name, colour, solid, texture)| {
            let texture = images.get(texture as usize).copied().flatten();
            let mut m = wearing(name, texture, &b);
            if texture.is_none() {
                let c = colour.map(srgb_to_linear);
                m.base_color = [c[0], c[1], c[2], 1.0];
            }
            m.base_color[3] = solid.clamp(0.0, 1.0);
            b.add_material(m)
        })
        .collect();
    for (i, m) in own.iter().enumerate() {
        let mut p = Poly::new(&m.at, &m.counts, &m.indices);
        // One material for each mesh, as far as there are any.
        p.material = looks.get(i.min(looks.len().saturating_sub(1))).copied();
        if m.normals.len() == m.at.len() {
            p.normals = Attr::Vertex(&m.normals);
        }
        let of = |i: &u32| m.uvs.get(*i as usize).copied().unwrap_or_default();
        let uvs: Vec<[f32; 2]> = m.corners.iter().map(of).collect();
        if !uvs.is_empty() {
            p.uvs = Attr::Corner(&uvs);
        }
        emit(&mut b, &p, &Affine::IDENTITY)?;
    }
    b.finish()
}
