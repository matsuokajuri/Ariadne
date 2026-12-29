//! Two plain voxel files: Qubicle's binary `.qb` (boxes of coloured cubes) and binvox
//! (`.binvox`: one box of cubes that are there or not).

use std::collections::HashMap;

use super::{Cells, Look, Paint};
use crate::builder::Builder;
use crate::{Error, Limits, Mesh, Result, Up, bad};

/// Cubes in one box, empty ones counted.
const MOST: usize = 1 << 29;

pub(crate) fn is_binvox(d: &[u8]) -> bool {
    d.starts_with(b"#binvox")
}

/// The number of looks a file may use: a cube names one in 16 bits.
#[derive(Default)]
pub(super) struct Palette {
    pub looks: Vec<Look>,
    known: HashMap<u32, u16>,
}

impl Palette {
    /// 0 for a cube that is not there; RGB, the last byte says whether it is.
    pub fn of(&mut self, c: [u8; 4]) -> u16 {
        if c[3] == 0 {
            return 0;
        }
        let key = u32::from_le_bytes([c[0], c[1], c[2], 0]);
        if let Some(i) = self.known.get(&key) {
            return *i;
        }
        // Past the last number, the nearest that is known in five bits a channel.
        let full = self.looks.len() >= usize::from(u16::MAX) - 1;
        let i = match full {
            true => {
                let near = |l: &Look| {
                    (0..3)
                        .map(|k| i32::from(l.color[k].abs_diff(c[k])))
                        .sum::<i32>()
                };
                let best = self.looks.iter().take(4096).enumerate();
                best.min_by_key(|(_, l)| near(l)).map_or(1, |(i, _)| i + 1)
            }
            false => {
                self.looks.push(Look::new([c[0], c[1], c[2]]));
                self.looks.len()
            }
        };
        self.known.insert(key, i as u16);
        i as u16
    }
}

pub(super) struct Cur<'a> {
    pub d: &'a [u8],
    pub at: usize,
}

impl<'a> Cur<'a> {
    pub fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let own = self.d.get(self.at..self.at.saturating_add(n));
        self.at = self.at.saturating_add(n);
        own.ok_or_else(|| Error::Malformed("the file ends early".into()))
    }

    pub fn word(&mut self) -> Result<[u8; 4]> {
        Ok(self.take(4)?.try_into().unwrap_or_default())
    }

    pub fn whole(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.word()?))
    }
}

pub(super) fn volume(size: [usize; 3]) -> Result<usize> {
    let n = size.iter().try_fold(1usize, |a, b| a.checked_mul(*b));
    match n.filter(|n| *n <= MOST) {
        Some(n) => Ok(n),
        None => Err(Error::TooLarge("too many voxels".into())),
    }
}

/// Qubicle's binary file, version 1.1.
pub(crate) fn read_qb(d: &[u8], limits: &Limits) -> Result<Mesh> {
    let mut c = Cur { d, at: 0 };
    let version = c.word()?;
    let (blue_first, right, packed, _mask, count) =
        (c.whole()?, c.whole()?, c.whole()?, c.whole()?, c.whole()?);
    if version[..2] != [1, 1] || blue_first > 1 || right > 1 || packed > 1 {
        return bad("not a Qubicle file");
    }
    let mut palette = Palette::default();
    let mut all: Vec<([f32; 3], Cells)> = Vec::new();
    let mut voxels = 0;
    for _ in 0..count {
        let n = c.take(1)?[0];
        c.take(usize::from(n))?;
        let mut size = [0; 3];
        for s in &mut size {
            *s = c.whole()? as usize;
        }
        let mut from = [0; 3];
        for f in &mut from {
            *f = c.whole()? as i32;
        }
        let total = volume(size)?;
        if packed == 0 && total * 4 > d.len() - c.at.min(d.len()) {
            return bad("the file ends early");
        }
        let mut cells = Cells {
            size,
            at: vec![0; total],
        };
        let mut paint = |cells: &mut Cells, i: usize, z: usize, v: [u8; 4]| {
            let [a, g, b, there] = v;
            let v = if blue_first == 1 { [b, g, a, there] } else { v };
            let kind = palette.of(v);
            voxels += usize::from(kind != 0);
            // A left-handed file counts its depth the other way.
            let z = if right == 1 { z } else { size[2] - 1 - z };
            if let Some(slot) = cells.at.get_mut(z * size[0] * size[1] + i) {
                *slot = kind;
            }
        };
        let layer = size[0] * size[1];
        for z in 0..size[2] {
            let mut i = 0;
            loop {
                if packed == 0 && i == layer {
                    break;
                }
                let v = c.word()?;
                match (packed, u32::from_le_bytes(v)) {
                    (1, 6) => break,
                    (1, 2) => {
                        let n = c.whole()? as usize;
                        let v = c.word()?;
                        for k in i..i.saturating_add(n).min(layer) {
                            paint(&mut cells, k, z, v);
                        }
                        i = i.saturating_add(n);
                    }
                    _ => {
                        if i < layer {
                            paint(&mut cells, i, z, v);
                        }
                        i += 1;
                    }
                }
            }
        }
        let mut from = from.map(|v| v as f32);
        if right == 0 {
            from[2] = -from[2] - size[2] as f32;
        }
        all.push((from, cells));
    }
    let mut b = Builder::new(limits);
    let mut paint = Paint::default();
    for (from, cells) in &all {
        let place = |p: [f32; 3]| [0, 1, 2].map(|k| p[k] + from[k]);
        cells.pour(&mut b, &mut paint, &palette.looks, place)?;
    }
    b.up = Up::Y;
    b.note(format!("{} models, {voxels} voxels", all.len()));
    let mut mesh = b.finish()?;
    mesh.flat = true;
    Ok(mesh)
}

/// `#binvox 1`, then `dim`, `translate`, `scale` and `data`: runs of a value and a count,
/// y fastest, then z, then x.
pub(crate) fn read_binvox(d: &[u8], limits: &Limits) -> Result<Mesh> {
    let mut size = [0usize; 3];
    let mut from = [0f32; 3];
    let mut scale = 1f32;
    let mut rest = d;
    loop {
        let Some(n) = rest.iter().position(|b| *b == b'\n') else {
            return bad("a binvox file without data");
        };
        let line = String::from_utf8_lossy(&rest[..n]).into_owned();
        rest = &rest[n + 1..];
        let mut w = line.split_whitespace();
        let word = w.next().unwrap_or("");
        let nums: Vec<f32> = w.map_while(|v| v.parse().ok()).collect();
        match (word, &nums[..]) {
            // Depth, height, width.
            ("dim", [a, b, c]) => size = [*a as usize, *c as usize, *b as usize],
            ("translate", [a, b, c]) => from = [*a, *b, *c],
            ("scale", [s, ..]) if *s > 0.0 => scale = *s,
            ("data", _) => break,
            _ => {}
        }
    }
    let total = volume(size)?;
    if total == 0 {
        return bad("a binvox file without a size");
    }
    let [wide, tall, deep] = size;
    let mut cells = Cells {
        size,
        at: vec![0; total],
    };
    let mut i = 0;
    let mut voxels = 0;
    for run in rest.as_chunks::<2>().0 {
        let n = usize::from(run[1]).min(total - i);
        if run[0] != 0 {
            for k in i..i + n {
                let (x, z, y) = (k / (deep * tall), k / tall % deep, k % tall);
                cells.at[(z * tall + y) * wide + x] = 1;
            }
            voxels += n;
        }
        i += n;
    }
    let mut b = Builder::new(limits);
    let step = scale / wide.max(tall).max(deep) as f32;
    let looks = [Look::new([176, 184, 196])];
    cells.pour(&mut b, &mut Paint::default(), &looks, |p| p)?;
    for p in &mut b.positions {
        *p = [0, 1, 2].map(|k| p[k] * step + from[k]);
    }
    if i < total {
        b.note("cut short: some of the voxels are missing");
    }
    b.up = Up::Y;
    b.note(format!("{voxels} voxels"));
    let mut mesh = b.finish()?;
    mesh.flat = true;
    Ok(mesh)
}
