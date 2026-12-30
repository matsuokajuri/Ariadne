//! Smaller model formats, most of them text: 3ds Max's ASCII export ([`ase`]), OpenGEX
//! ([`ogex`]), the Neutral File Format ([`nff`]), Irrlicht's meshes ([`irr`]), Quick3D
//! ([`quick`]), trueSpace ([`cob`]), Terragen's terrains ([`terragen`]), the points of motion
//! capture ([`csm`]) and LightWave's scenes ([`lws`]).

use crate::builder::{Affine, Builder, srgb_to_linear};
use crate::soup::{Skins, wearing};

pub(crate) mod ase;
pub(crate) mod cob;
pub(crate) mod csm;
pub(crate) mod irr;
pub(crate) mod lws;
pub(crate) mod nff;
pub(crate) mod ogex;
pub(crate) mod quick;
pub(crate) mod terragen;
#[cfg(test)]
mod tests;

/// Where to look for a file a model names: beside it, when the name says where it was on the
/// disk of whoever made it.
fn beside(name: &str) -> &str {
    let name = name.trim();
    let whole = name.contains(':') || name.starts_with(['/', '\\']);
    match whole {
        true => name.rsplit(['/', '\\']).next().unwrap_or(name),
        false => name,
    }
}

/// A material of an sRGB colour and what is not see-through of it, or of its texture alone
/// where that is there.
fn dyed(
    b: &mut Builder,
    skins: &mut Skins<'_>,
    name: &str,
    (colour, alpha): ([f32; 3], f32),
    texture: &str,
) -> u32 {
    let texture = skins.named(beside(texture), b);
    let mut m = wearing(name.to_owned(), texture, b);
    if m.base_color[0] < 1.0 {
        let c = colour.map(|c| srgb_to_linear(c.clamp(0.0, 1.0)));
        m.base_color = [c[0], c[1], c[2], 1.0];
    }
    m.base_color[3] = alpha.clamp(0.0, 1.0);
    b.add_material(m)
}

/// A number, or zero for what is none.
fn num(w: &str) -> f64 {
    let v = w.trim_end_matches([',', ';', 'f']).parse::<f64>();
    v.ok().filter(|v| v.is_finite()).unwrap_or(0.0)
}

fn nums<const N: usize, S: AsRef<str>>(words: &[S]) -> [f64; N] {
    std::array::from_fn(|i| words.get(i).map_or(0.0, |w| num(w.as_ref())))
}

/// A transform from the rows of a matrix that row vectors are multiplied by: three axes and
/// where the origin goes.
fn rows(m: &[[f64; 3]; 4]) -> Affine {
    let mut a = Affine::IDENTITY;
    for (r, own) in m.iter().enumerate() {
        for (c, v) in own.iter().enumerate() {
            a.0[c][r] = *v;
        }
    }
    a
}
