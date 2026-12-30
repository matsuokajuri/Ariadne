//! Irrlicht's static meshes (`.irrmesh`, XML): buffers of vertices with normals, colours and
//! texture coordinates, each with its material. Irrlicht is left-handed: z is turned round.

use super::beside;
use crate::builder::{Affine, Builder, srgb_to_linear};
use crate::poly::{Attr, Poly, emit};
use crate::soup::{Skins, wearing};
use crate::xml::{self, Node};
use crate::{Limits, Mesh, Resolver, Result, Up, bad};

pub(crate) fn read(bytes: &[u8], resolver: &dyn Resolver, limits: &Limits) -> Result<Mesh> {
    let root = xml::parse(bytes, 10_000_000)?;
    if root.name != "mesh" {
        return bad("not an Irrlicht mesh");
    }
    let mut b = Builder::new(limits);
    b.up = Up::Y;
    let mut skins = Skins::new(resolver);
    for own in root.all("buffer") {
        buffer(own, &mut b, &mut skins)?;
    }
    b.finish()
}

/// `aarrggbb`, as four numbers from red to alpha.
fn colour(s: &str) -> [u8; 4] {
    let v = u32::from_str_radix(s.trim(), 16).unwrap_or(0xffff_ffff);
    let [a, r, g, b] = v.to_be_bytes();
    [r, g, b, a]
}

fn material(m: &Node, b: &mut Builder, skins: &mut Skins<'_>) -> u32 {
    let of = |name: &str| {
        let own = m.children.iter().find(|c| c.attr("name") == Some(name));
        own.and_then(|c| c.attr("value")).unwrap_or("")
    };
    let kind = of("Type");
    let texture = skins.named(beside(of("Texture1")), b);
    let mut own = wearing(String::new(), texture, b);
    // Without light nothing of the material's own colours counts.
    let lit = of("Lighting") != "false";
    if lit || own.base_color[0] < 1.0 {
        let c = colour(of("Diffuse"));
        let [r, g, bl] = [c[0], c[1], c[2]].map(|v| srgb_to_linear(f32::from(v) / 255.0));
        own.base_color = [r, g, bl, 1.0];
    }
    if kind.starts_with("lightmap") && !of("Texture2").is_empty() {
        b.note_once("light maps are not shown");
    }
    if !kind.starts_with("trans") {
        own.alpha = crate::Alpha::Opaque;
    }
    b.add_material(own)
}

fn buffer(n: &Node, b: &mut Builder, skins: &mut Skins<'_>) -> Result<()> {
    let look = n.child("material").map(|m| material(m, b, skins));
    let (mut at, mut normals, mut colors, mut uvs) = (vec![], vec![], vec![], vec![]);
    for v in n.all("vertices") {
        let wide = match v.attr("type").unwrap_or("standard") {
            "2tcoords" => 11,
            "tangents" => 15,
            _ => 9,
        };
        let words: Vec<&str> = v.text.split_ascii_whitespace().collect();
        for w in words.chunks_exact(wide) {
            let f = |i: usize| super::num(w[i]) as f32;
            at.push([f(0), f(1), f(2)]);
            normals.push([f(3), f(4), f(5)]);
            colors.push(colour(w[6]));
            uvs.push([f(7), f(8)]);
        }
    }
    let own = n
        .all("indices")
        .flat_map(|i| i.text.split_ascii_whitespace());
    let indices: Vec<u32> = own.filter_map(|w| w.parse().ok()).collect();
    let counts = vec![3; indices.len() / 3];
    let mut p = Poly::new(&at, &counts, &indices);
    p.normals = Attr::Vertex(&normals);
    p.uvs = Attr::Vertex(&uvs);
    if colors.iter().any(|c| *c != [255; 4]) {
        p.colors = Attr::Vertex(&colors);
    }
    p.material = look;
    let mirror = Affine([
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, -1.0, 0.0],
    ]);
    emit(b, &p, &mirror)
}
