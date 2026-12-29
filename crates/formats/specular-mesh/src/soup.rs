//! What the readers of game and character models share: fields at offsets, a loose list of
//! triangles turned the right way out, textures looked for beside the model.

use std::collections::HashMap;

use crate::builder::{Affine, Builder, cross, sub};
use crate::motion::{self, Frame, Hold, Local};
use crate::{ImageData, Material, Resolver, Result, bad};

/// Little-endian fields; beyond the end everything is zero, so counts are checked against the
/// length first ([`Bin::table`]).
#[derive(Clone, Copy)]
pub(crate) struct Bin<'a>(pub &'a [u8]);

impl<'a> Bin<'a> {
    fn n<const N: usize>(self, at: usize) -> [u8; N] {
        let end = at.saturating_add(N);
        self.0
            .get(at..end)
            .and_then(|b| b.try_into().ok())
            .unwrap_or([0; N])
    }
    pub fn u8(self, at: usize) -> u8 {
        self.n::<1>(at)[0]
    }
    pub fn u16(self, at: usize) -> u16 {
        u16::from_le_bytes(self.n(at))
    }
    pub fn i16(self, at: usize) -> i16 {
        i16::from_le_bytes(self.n(at))
    }
    pub fn u32(self, at: usize) -> u32 {
        u32::from_le_bytes(self.n(at))
    }
    pub fn i32(self, at: usize) -> i32 {
        i32::from_le_bytes(self.n(at))
    }
    /// A count or an offset; a negative one is zero.
    pub fn len(self, at: usize) -> usize {
        self.i32(at).max(0) as usize
    }
    /// A finite number.
    pub fn f32(self, at: usize) -> f32 {
        let v = f32::from_le_bytes(self.n(at));
        if v.is_finite() { v } else { 0.0 }
    }
    pub fn v2(self, at: usize) -> [f32; 2] {
        [self.f32(at), self.f32(at + 4)]
    }
    pub fn v3(self, at: usize) -> [f32; 3] {
        [self.f32(at), self.f32(at + 4), self.f32(at + 8)]
    }
    /// As many of `n` bytes as there are.
    pub fn bytes(self, at: usize, n: usize) -> &'a [u8] {
        let b = self.0.get(at.min(self.0.len())..).unwrap_or_default();
        &b[..b.len().min(n)]
    }
    /// The bytes of a text field up to its first zero.
    pub fn raw(self, at: usize, n: usize) -> &'a [u8] {
        let b = self.bytes(at, n);
        &b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())]
    }
    pub fn text(self, at: usize, n: usize) -> String {
        String::from_utf8_lossy(self.raw(at, n)).trim().to_owned()
    }
    /// Where the `n` records of `size` bytes at `at` start, when the file holds them all.
    pub fn table(self, at: usize, n: usize, size: usize) -> Result<impl Iterator<Item = usize>> {
        let end = n.checked_mul(size).and_then(|b| b.checked_add(at));
        match end {
            Some(end) if end <= self.0.len() => Ok((0..n).map(move |i| at + i * size)),
            _ => bad("a table runs past the end of the file"),
        }
    }
}

/// Triangles over one set of vertices.
#[derive(Default)]
pub(crate) struct Soup {
    pub at: Vec<[f32; 3]>,
    /// As many as `at`, or none.
    pub normals: Vec<[f32; 3]>,
    pub uv: Vec<[f32; 2]>,
    pub colors: Vec<[u8; 4]>,
    pub faces: Vec<([u32; 3], Option<u32>)>,
    /// Which joints of the model's only skin pull at each vertex, or none.
    pub pull: Vec<Vec<(u32, f32)>>,
}

impl Soup {
    /// Whether the faces are listed clockwise: against the file's normals, or where it has
    /// none by the volume they enclose.
    pub fn inside_out(&self) -> bool {
        let mut sum = 0.0f64;
        let known = self.normals.len() == self.at.len();
        let far = |p: [f32; 3]| p.map(f64::from);
        let o = far(self.at.first().copied().unwrap_or_default());
        for (f, _) in &self.faces {
            let Some([a, b, c]) = self.corners(*f) else {
                continue;
            };
            let n = far(cross(sub(b, a), sub(c, a)));
            let to = if known {
                let n = f.map(|i| self.normals[i as usize]);
                far([0, 1, 2].map(|k| n[0][k] + n[1][k] + n[2][k]))
            } else {
                let a = far(a);
                [a[0] - o[0], a[1] - o[1], a[2] - o[2]]
            };
            sum += n[0] * to[0] + n[1] * to[1] + n[2] * to[2];
        }
        sum < 0.0
    }

    fn corners(&self, f: [u32; 3]) -> Option<[[f32; 3]; 3]> {
        let p = |i: u32| self.at.get(i as usize).copied();
        Some([p(f[0])?, p(f[1])?, p(f[2])?])
    }

    /// The vertices at other places, with the normals they have there; those with the same
    /// number in `keys` share one. To be asked before the triangles are poured.
    pub fn frame(&self, at: Vec<[f32; 3]>, keys: &[u32], turn: bool) -> Frame {
        let slots = keys.iter().map(|k| *k as usize + 1).max().unwrap_or(0);
        let mut sum = vec![[0.0f32; 3]; slots];
        for (f, _) in &self.faces {
            let p = |i: u32| at.get(i as usize).copied();
            let (Some(a), Some(b), Some(c)) = (p(f[0]), p(f[1]), p(f[2])) else {
                continue;
            };
            let n = cross(sub(b, a), sub(c, a));
            for i in f {
                if let Some(s) = keys.get(*i as usize).map(|k| &mut sum[*k as usize]) {
                    *s = [0, 1, 2].map(|k| if turn { s[k] - n[k] } else { s[k] + n[k] });
                }
            }
        }
        Frame {
            normals: keys.iter().map(|k| sum[*k as usize]).collect(),
            positions: at,
        }
    }

    /// Hands the triangles on, counter-clockwise from outside.
    pub fn pour(self, b: &mut Builder) -> Result<()> {
        let turn = self.inside_out();
        b.reserve_vertices(self.at.len())?;
        b.reserve_triangles(self.faces.len())?;
        let first = b.vertex_count();
        for (i, p) in self.at.iter().enumerate() {
            b.vertex(
                *p,
                self.normals.get(i).copied(),
                self.colors.get(i).copied(),
                self.uv.get(i).copied(),
            )?;
        }
        for (f, m) in &self.faces {
            if self.corners(*f).is_none() {
                continue;
            }
            b.material(*m);
            let [x, y, z] = f.map(|i| first + i);
            let (y, z) = if turn { (z, y) } else { (y, z) };
            b.triangle(x, y, z)?;
        }
        if self.pull.len() == self.at.len() && !self.pull.is_empty() {
            let hold = Hold::skin(0, self.pull.into_iter());
            b.follow(first, self.at, self.normals, 0, hold);
        }
        Ok(())
    }
}

/// The textures of one model, each read once.
pub(crate) struct Skins<'a> {
    resolver: &'a dyn Resolver,
    seen: HashMap<String, Option<u32>>,
}

/// What game textures are kept as beside their models.
const KINDS: [&str; 9] = [
    "png", "tga", "dds", "jpg", "bmp", "pcx", "blp", "vtf", "webp",
];

impl<'a> Skins<'a> {
    pub fn new(resolver: &'a dyn Resolver) -> Skins<'a> {
        Skins {
            resolver,
            seen: HashMap::new(),
        }
    }

    /// The texture `name`: the file itself, else one of that name kept another way.
    pub fn named(&mut self, name: &str, b: &mut Builder) -> Option<u32> {
        let name = name.trim().replace('\\', "/");
        if name.is_empty() {
            return None;
        }
        if let Some(i) = self.seen.get(&name) {
            return *i;
        }
        let found = self.find(&name, b);
        self.seen.insert(name, found);
        found
    }

    fn find(&self, name: &str, b: &mut Builder) -> Option<u32> {
        let max = b.limits.max_side_file;
        let mut reason = String::new();
        let file = name.rsplit('/').next().unwrap_or(name);
        let stem = match file.rfind('.') {
            Some(i) => &name[..name.len() - (file.len() - i)],
            None => name,
        };
        let others = KINDS.iter().map(|k| format!("{stem}.{k}"));
        for t in [name.to_owned()].into_iter().chain(others) {
            match self.resolver.read(&t, max) {
                Ok(bytes) => {
                    let ext = t.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
                    let mime = (ext == "tga").then(|| "image/x-tga".to_owned());
                    return b.add_image(ImageData::Bytes { bytes, mime });
                }
                Err(e) if reason.is_empty() => reason = e,
                Err(_) => {}
            }
        }
        b.add_image(ImageData::Missing {
            name: name.to_owned(),
            reason,
        })
    }
}

/// A white material wearing `texture`, or a grey one without.
pub(crate) fn wearing(name: String, texture: Option<u32>, b: &Builder) -> Material {
    let shown = texture.is_some_and(|t| matches!(b.images[t as usize], ImageData::Bytes { .. }));
    let v = if shown { 1.0 } else { 0.6 };
    Material {
        name,
        base_color: [v, v, v, 1.0],
        texture,
        ..Material::default()
    }
}

/// Joints given by where they are in the model, each with the one it hangs on; those must
/// come first.
pub(crate) fn hang(joints: &[(Option<usize>, Joint)]) -> Vec<motion::Joint> {
    let whole: Vec<Affine> = joints.iter().map(|j| j.1.affine()).collect();
    let own = |(i, (up, _)): (usize, &(Option<usize>, Joint))| {
        let up = up.filter(|p| *p < i);
        let back = up.and_then(|p| whole[p].inverse());
        motion::Joint {
            parent: up.map(|p| p as u32),
            rest: Local::Whole(back.map_or(whole[i], |b| b.then_after(&whole[i]))),
        }
    };
    joints.iter().enumerate().map(own).collect()
}

/// Pixels kept in a model, as a TGA file.
pub(crate) fn tga(w: usize, h: usize, pixels: impl Iterator<Item = [u8; 4]>) -> ImageData {
    let mut d = vec![0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    d.extend((w as u16).to_le_bytes());
    d.extend((h as u16).to_le_bytes());
    d.extend([32, 0x28]);
    d.extend(pixels.take(w * h).flat_map(|[r, g, b, a]| [b, g, r, a]));
    d.resize(18 + 4 * w * h, 255);
    ImageData::Bytes {
        bytes: d,
        mime: Some("image/x-tga".into()),
    }
}

/// A bone's place: a turn (rows) and a move.
#[derive(Clone, Copy)]
pub(crate) struct Joint {
    pub turn: [[f32; 3]; 3],
    pub at: [f32; 3],
}

impl Joint {
    /// Turns about x, then y, then z, in radians.
    pub fn euler(at: [f32; 3], [x, y, z]: [f32; 3]) -> Joint {
        let ((sx, cx), (sy, cy), (sz, cz)) = (x.sin_cos(), y.sin_cos(), z.sin_cos());
        Joint {
            turn: [
                [cy * cz, sx * sy * cz - cx * sz, cx * sy * cz + sx * sz],
                [cy * sz, sx * sy * sz + cx * cz, cx * sy * sz - sx * cz],
                [-sy, sx * cy, cx * cy],
            ],
            at,
        }
    }

    pub fn quat(at: [f32; 3], [x, y, z, w]: [f32; 4]) -> Joint {
        Joint {
            turn: [
                [
                    1.0 - 2.0 * (y * y + z * z),
                    2.0 * (x * y - w * z),
                    2.0 * (x * z + w * y),
                ],
                [
                    2.0 * (x * y + w * z),
                    1.0 - 2.0 * (x * x + z * z),
                    2.0 * (y * z - w * x),
                ],
                [
                    2.0 * (x * z - w * y),
                    2.0 * (y * z + w * x),
                    1.0 - 2.0 * (x * x + y * y),
                ],
            ],
            at,
        }
    }

    pub fn aim(&self, v: [f32; 3]) -> [f32; 3] {
        self.turn.map(|r| r[0] * v[0] + r[1] * v[1] + r[2] * v[2])
    }

    pub fn place(&self, v: [f32; 3]) -> [f32; 3] {
        let p = self.aim(v);
        [0, 1, 2].map(|k| p[k] + self.at[k])
    }

    pub fn affine(&self) -> Affine {
        let (m, t) = (&self.turn, self.at);
        let row = |r: usize| [m[r][0], m[r][1], m[r][2], t[r]].map(f64::from);
        Affine([row(0), row(1), row(2)])
    }

    /// `inner`, given in this one's space.
    pub fn over(&self, inner: &Joint) -> Joint {
        let column = |c: usize| self.aim([inner.turn[0][c], inner.turn[1][c], inner.turn[2][c]]);
        let (x, y, z) = (column(0), column(1), column(2));
        Joint {
            turn: [0, 1, 2].map(|r| [x[r], y[r], z[r]]),
            at: self.place(inner.at),
        }
    }
}
