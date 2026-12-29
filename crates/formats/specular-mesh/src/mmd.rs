//! MikuMikuDance models: `.pmx` (versions 2.0 and 2.1) and the older `.pmd`. Shown as they
//! stand, motions being files of their own; sphere maps, toon shading and outlines are left out.
//!
//! The format is left-handed with y up: z is turned round.

use crate::builder::{Builder, srgb_to_linear};
use crate::soup::{Bin, Skins, Soup};
use crate::{Error, Limits, Material, Mesh, Resolver, Result, Up, bad};

pub(crate) fn is(d: &[u8]) -> bool {
    let ver = Bin(d).f32(if d.starts_with(b"PMX ") { 4 } else { 3 });
    d.starts_with(b"PMX ") && (2.0..3.0).contains(&ver) || d.starts_with(b"Pmd") && ver == 1.0
}

pub(crate) fn read(d: &[u8], resolver: &dyn Resolver, limits: &Limits) -> Result<Mesh> {
    let mut b = Builder::new(limits);
    b.up = Up::Y;
    let title = if d.starts_with(b"Pmd") {
        pmd(d, resolver, &mut b)?
    } else {
        pmx(d, resolver, &mut b)?
    };
    let mut m = b.finish()?;
    m.title = Some(title).filter(|t| !t.is_empty());
    Ok(m)
}

/// The look under MikuMikuDance's own light: the ambient colour and six tenths of the diffuse.
fn paint(name: String, diffuse: [f32; 4], ambient: [f32; 3], texture: Option<u32>) -> Material {
    let c = |k: usize| srgb_to_linear((ambient[k] + 0.6 * diffuse[k]).clamp(0.0, 1.0));
    Material {
        name,
        base_color: [c(0), c(1), c(2), diffuse[3].clamp(0.0, 1.0)],
        texture,
        ..Material::default()
    }
}

/// Reads on from where it stands.
struct Walk<'a> {
    d: Bin<'a>,
    at: usize,
    wide: bool,
}

impl Walk<'_> {
    fn skip(&mut self, n: usize) -> usize {
        let at = self.at;
        self.at = at.saturating_add(n);
        at
    }
    fn byte(&mut self) -> u8 {
        let at = self.skip(1);
        self.d.u8(at)
    }
    fn count(&mut self) -> Result<usize> {
        let at = self.skip(4);
        let n = self.d.len(at);
        if self.at > self.d.0.len() || n > self.d.0.len() {
            return bad("MMD counts");
        }
        Ok(n)
    }
    fn number(&mut self) -> f32 {
        let at = self.skip(4);
        self.d.f32(at)
    }
    fn many<const N: usize>(&mut self) -> [f32; N] {
        [(); N].map(|()| self.number())
    }
    fn text(&mut self) -> Result<String> {
        let n = self.count()?;
        let at = self.skip(n);
        let b = self
            .d
            .0
            .get(at..at + n)
            .ok_or(Error::Malformed("MMD text".into()))?;
        let s = if self.wide {
            let u: Vec<u16> = b
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes(*c))
                .collect();
            String::from_utf16_lossy(&u)
        } else {
            String::from_utf8_lossy(b).into_owned()
        };
        Ok(s.trim().to_owned())
    }
    /// An index of `size` bytes; `None` for "none".
    fn index(&mut self, size: usize) -> Option<usize> {
        let at = self.skip(size);
        match size {
            1 => Some(self.d.u8(at)).filter(|v| *v != 255).map(usize::from),
            2 => Some(self.d.u16(at))
                .filter(|v| *v != 0xFFFF)
                .map(usize::from),
            _ => usize::try_from(self.d.i32(at)).ok(),
        }
    }
}

fn pmx(d: &[u8], resolver: &dyn Resolver, b: &mut Builder) -> Result<String> {
    let mut w = Walk {
        d: Bin(d),
        at: 8,
        wide: false,
    };
    let n = usize::from(w.byte());
    let set = w.skip(n);
    let set = |i: usize| usize::from(Bin(d).u8(set + i));
    if n < 8 || ![2, 3, 5].iter().all(|i| matches!(set(*i), 1 | 2 | 4)) {
        return bad("PMX header");
    }
    w.wide = set(0) == 0;
    let title = w.text()?;
    for _ in 0..3 {
        w.text()?;
    }
    let mut s = Soup::default();
    let vertices = w.count()?;
    // The smallest a vertex can be.
    if vertices.saturating_mul(38) > d.len() {
        return bad("PMX vertices");
    }
    b.reserve_vertices(vertices)?;
    for _ in 0..vertices {
        let v: [f32; 8] = w.many();
        s.at.push([v[0], v[1], -v[2]]);
        s.normals.push([v[3], v[4], -v[5]]);
        s.uv.push([v[6], v[7]]);
        w.skip(16 * set(1));
        let bone = set(5);
        let more = match w.byte() {
            0 => bone,
            1 => 2 * bone + 4,
            2 | 4 => 4 * bone + 16,
            3 => 2 * bone + 40,
            _ => return bad("PMX bone weights"),
        };
        w.skip(more + 4);
    }
    let corners = w.count()?;
    let size = set(2);
    let all = w.d.table(w.at, corners, size)?;
    let list: Vec<u32> = all
        .map(|at| match size {
            1 => u32::from(w.d.u8(at)),
            2 => u32::from(w.d.u16(at)),
            _ => w.d.u32(at),
        })
        .collect();
    w.skip(corners * size);
    let names = (0..w.count()?)
        .map(|_| w.text())
        .collect::<Result<Vec<_>>>()?;
    let mut skins = Skins::new(resolver);
    let mut first = 0;
    for _ in 0..w.count()? {
        let name = w.text()?;
        w.text()?;
        let diffuse = w.many::<4>();
        w.many::<4>();
        let ambient = w.many::<3>();
        w.skip(1 + 20);
        let texture = w.index(set(3)).and_then(|i| names.get(i));
        w.index(set(3));
        w.skip(1);
        let toon = if w.byte() == 0 { set(3) } else { 1 };
        w.skip(toon);
        w.text()?;
        let n = w.count()?;
        let texture = texture.and_then(|t| skins.named(t, b));
        let m = b.add_material(paint(name, diffuse, ambient, texture));
        let end = (first + n).min(list.len());
        for f in list[first..end].as_chunks::<3>().0 {
            s.faces.push((*f, Some(m)));
        }
        first = end;
    }
    s.pour(b)?;
    Ok(title)
}

fn pmd(d: &[u8], resolver: &dyn Resolver, b: &mut Builder) -> Result<String> {
    let r = Bin(d);
    let text = |at, n| specular_subs::charset::name(r.raw(at, n)).trim().to_owned();
    let title = text(7, 20);
    let mut at = 283;
    let mut s = Soup::default();
    let n = r.len(at);
    for v in r.table(at + 4, n, 38)? {
        let ([x, y, z], [nx, ny, nz]) = (r.v3(v), r.v3(v + 12));
        s.at.push([x, y, -z]);
        s.normals.push([nx, ny, -nz]);
        s.uv.push(r.v2(v + 24));
    }
    at += 4 + 38 * n;
    let corners = r.len(at);
    let list: Vec<u32> = r
        .table(at + 4, corners, 2)?
        .map(|i| r.u16(i).into())
        .collect();
    at += 4 + 2 * corners;
    let mut skins = Skins::new(resolver);
    let mut first = 0;
    for m in r.table(at + 4, r.len(at), 70)? {
        let c = |i: usize| r.f32(m + 4 * i);
        // `face.bmp*shine.sph`: the picture and a sphere map.
        let name = text(m + 50, 20);
        let sphere = |n: &str| {
            let n = n.to_ascii_lowercase();
            n.ends_with(".sph") || n.ends_with(".spa")
        };
        let picture = name.split('*').find(|n| !sphere(n));
        let texture = picture.and_then(|p| skins.named(p, b));
        let k = b.add_material(paint(
            name.clone(),
            [c(0), c(1), c(2), c(3)],
            [c(8), c(9), c(10)],
            texture,
        ));
        let end = first.max((first + r.len(m + 46)).min(list.len()));
        for f in list[first..end].as_chunks::<3>().0 {
            s.faces.push((*f, Some(k)));
        }
        first = end;
    }
    s.pour(b)?;
    Ok(title)
}
