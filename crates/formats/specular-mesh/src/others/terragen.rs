//! Terragen's terrains (`.ter`): a grid of heights, how far apart its points are, and how
//! high its steps.

use crate::builder::{Builder, cross, srgb_to_linear};
use crate::soup::Bin;
use crate::{Limits, Material, Mesh, Result, Unit, bad};

pub(crate) fn is(d: &[u8]) -> bool {
    d.starts_with(b"TERRAGENTERRAIN ")
}

/// Points a side at most: finer grids are thinned out.
const SIDE: usize = 2049;

pub(crate) fn read(d: &[u8], limits: &Limits) -> Result<Mesh> {
    if !is(d) {
        return bad("not a Terragen terrain");
    }
    let b = Bin(d);
    let (mut wide, mut high) = (0, 0);
    // Metres a unit of the terrain has.
    let mut scale = [30.0f32; 3];
    let mut at = 16;
    while at + 8 <= d.len() {
        let kind = &d[at..at + 4];
        at += 4;
        match kind {
            b"SIZE" => {
                // The shorter side, less one.
                let n = b.u16(at) as usize + 1;
                (wide, high) = (n, n);
                at += 4;
            }
            b"XPTS" => {
                wide = b.u16(at) as usize;
                at += 4;
            }
            b"YPTS" => {
                high = b.u16(at) as usize;
                at += 4;
            }
            b"SCAL" => {
                scale = b.v3(at).map(|v| if v > 0.0 { v } else { 30.0 });
                at += 12;
            }
            b"CRAD" | b"CRVM" => at += 4,
            b"ALTW" => {
                let (times, base) = (f32::from(b.i16(at)), f32::from(b.i16(at + 2)));
                let own = b.bytes(at + 4, wide * high * 2);
                if wide < 2 || high < 2 || own.len() < 4 * wide {
                    return bad("Terragen: too few heights");
                }
                let short = own.len() < wide * high * 2;
                let high = high.min(own.len() / 2 / wide);
                let height = |x: usize, y: usize| {
                    let v = f32::from(Bin(own).i16(2 * (y * wide + x)));
                    (base + v * times / 65536.0) * scale[2]
                };
                let mut m = grid((wide, high), scale, height, limits)?;
                if short {
                    m.note("the file is cut short");
                }
                return m.finish();
            }
            _ => return bad("Terragen: an unknown part"),
        }
    }
    bad("Terragen: no heights")
}

fn grid(
    (wide, high): (usize, usize),
    scale: [f32; 3],
    height: impl Fn(usize, usize) -> f32,
    limits: &Limits,
) -> Result<Builder> {
    let mut b = Builder::new(limits);
    b.unit = Unit::Metre;
    let step = wide.max(high).div_ceil(SIDE).max(1);
    if step > 1 {
        b.note(format!("shown with every {step}th point of the terrain"));
    }
    let (nx, ny) = ((wide - 1) / step + 1, (high - 1) / step + 1);
    b.reserve_vertices(nx * ny)?;
    b.reserve_triangles((nx - 1) * (ny - 1) * 2)?;
    let m = b.add_material(Material {
        base_color: [
            srgb_to_linear(0.62),
            srgb_to_linear(0.58),
            srgb_to_linear(0.5),
            1.0,
        ],
        ..Material::default()
    });
    b.material(Some(m));
    let at = |x: usize, y: usize| {
        let (x, y) = ((x * step).min(wide - 1), (y * step).min(high - 1));
        [x as f32 * scale[0], y as f32 * scale[1], height(x, y)]
    };
    for y in 0..ny {
        for x in 0..nx {
            let (l, r) = (at(x.saturating_sub(1), y), at((x + 1).min(nx - 1), y));
            let (n, s) = (at(x, y.saturating_sub(1)), at(x, (y + 1).min(ny - 1)));
            let way = |a: [f32; 3], b: [f32; 3]| [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let normal = cross(way(l, r), way(n, s));
            b.vertex(at(x, y), Some(normal), None, None)?;
        }
    }
    let row = nx as u32;
    for y in 0..ny as u32 - 1 {
        for x in 0..row - 1 {
            let a = y * row + x;
            b.triangle(a, a + 1, a + row + 1)?;
            b.triangle(a, a + row + 1, a + row)?;
        }
    }
    Ok(b)
}
