//! Goxel's `.gox`: blocks of 16³ cubes, each held as a 64×64 PNG, placed by the layers.

use std::collections::BTreeMap;

use super::boxes::{Cur, Palette, volume};
use super::{Cells, Paint};
use crate::builder::Builder;
use crate::{Limits, Mesh, Result, Up, bad};

/// Cubes along one side of a block, and in all of it.
const SIDE: usize = 16;
const CUBES: usize = SIDE * SIDE * SIDE;
/// Above this many cubes in the box around everything, blocks stay on their own.
const JOINED: usize = 1 << 27;

type Block = Vec<[u8; 4]>;

pub(crate) fn is_gox(d: &[u8]) -> bool {
    d.starts_with(b"GOX ")
}

fn block(png: &[u8]) -> Option<Block> {
    let how = specular_png::DecodeOptions {
        output: specular_png::Output::Rgba8,
        ..Default::default()
    };
    let info = specular_png::read_info(png).ok()?;
    if (info.width, info.height) != (64, 64) {
        return None;
    }
    let own = specular_png::decode(png, &how).ok()?.to_rgba8();
    let own = own.as_chunks::<4>().0;
    (own.len() == CUBES).then(|| own.to_vec())
}

pub(crate) fn read_gox(d: &[u8], limits: &Limits) -> Result<Mesh> {
    let mut c = Cur { d, at: 4 };
    let version = c.whole()?;
    let mut blocks: Vec<Option<Block>> = Vec::new();
    // Where each block of the picture is: later layers cover earlier ones.
    let mut all: BTreeMap<[i32; 3], Block> = BTreeMap::new();
    let (mut layers, mut hidden, mut cut) = (0, 0, false);
    while c.at < d.len() {
        let chunk = (|| {
            let kind = c.word()?;
            let long = c.whole()? as usize;
            let own = c.take(long)?;
            c.take(4)?;
            Ok::<_, crate::Error>((kind, own))
        })();
        let Ok((kind, own)) = chunk else {
            cut = true;
            break;
        };
        match &kind {
            b"BL16" => blocks.push(block(own)),
            b"LAYR" => {
                let mut c = Cur { d: own, at: 0 };
                let mut parts = Vec::new();
                for _ in 0..c.whole()? {
                    let which = c.whole()? as usize;
                    let at = [c.whole()? as i32, c.whole()? as i32, c.whole()? as i32];
                    c.take(4)?;
                    let less = if version == 1 { 8 } else { 0 };
                    parts.push((which, at.map(|v| v.saturating_sub(less))));
                }
                layers += 1;
                if !shown(&mut c) {
                    hidden += 1;
                    continue;
                }
                for (which, at) in parts {
                    let Some(Some(own)) = blocks.get(which) else {
                        cut = true;
                        continue;
                    };
                    let under = all.entry(at).or_insert_with(|| vec![[0; 4]; CUBES]);
                    for (u, o) in under.iter_mut().zip(own).filter(|(_, o)| o[3] >= 127) {
                        *u = *o;
                    }
                }
            }
            _ => {}
        }
    }
    all.retain(|_, b| b.iter().any(|c| c[3] >= 127));
    if all.is_empty() {
        return bad("a Goxel file without visible voxels");
    }
    let mut palette = Palette::default();
    let mut made: Vec<([i32; 3], Cells)> = Vec::new();
    let edge = |f: fn(i32, i32) -> i32, k: usize| {
        let all = all.keys().map(|p| p[k]);
        all.reduce(f).unwrap_or(0)
    };
    let low = [0, 1, 2].map(|k| edge(i32::min, k));
    let high = [0, 1, 2].map(|k| edge(i32::max, k));
    let size = [0, 1, 2].map(|k| (i64::from(high[k]) - i64::from(low[k])) as usize + SIDE);
    let joined = volume(size).is_ok_and(|n| n <= JOINED);
    if joined {
        made.push((low, empty(size)));
    }
    let mut voxels = 0;
    for (at, own) in &all {
        if !joined {
            made.push((*at, empty([SIDE; 3])));
        }
        let Some((from, cells)) = made.last_mut() else {
            continue;
        };
        let by = [0, 1, 2].map(|k| (at[k] - from[k]) as usize);
        for (i, v) in own.iter().enumerate().filter(|(_, v)| v[3] >= 127) {
            let p = [i % SIDE, i / SIDE % SIDE, i / SIDE / SIDE];
            let p = [0, 1, 2].map(|k| p[k] + by[k]);
            let slot = (p[2] * cells.size[1] + p[1]) * cells.size[0] + p[0];
            voxels += usize::from(cells.at[slot] == 0);
            cells.at[slot] = palette.of([v[0], v[1], v[2], 255]);
        }
    }
    let mut b = Builder::new(limits);
    let mut paint = Paint::default();
    for (from, cells) in &made {
        let place = |p: [f32; 3]| [0, 1, 2].map(|k| p[k] + from[k] as f32);
        cells.pour(&mut b, &mut paint, &palette.looks, place)?;
    }
    if cut {
        b.note("cut short: some of the voxels are missing");
    }
    b.up = Up::Z;
    b.note(format!("{layers} layers, {hidden} hidden, {voxels} voxels"));
    let mut mesh = b.finish()?;
    mesh.flat = true;
    Ok(mesh)
}

fn empty(size: [usize; 3]) -> Cells {
    Cells {
        size,
        at: vec![0; size.iter().product()],
    }
}

/// The entries after a layer's blocks: a name, a value; an empty name ends them.
fn shown(c: &mut Cur<'_>) -> bool {
    let mut entry = || {
        let n = c.whole().ok()? as usize;
        let name = c.take(n).ok()?;
        let n = c.whole().ok()? as usize;
        Some((name, c.take(n).ok()?))
    };
    while let Some((name, value)) = entry().filter(|e| !e.0.is_empty()) {
        if name == b"visible" {
            return value.first() != Some(&0);
        }
    }
    true
}
