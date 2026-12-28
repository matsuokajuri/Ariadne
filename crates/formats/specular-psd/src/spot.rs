//! Spot-ink channels printed over the merged image. Photoshop leaves them out of the image it
//! stores and shows them on top of it, each in its ink's colour.

use crate::convert::lab_to_srgb8;
use crate::decode::{Source, for_rows};
use crate::{ColorMode, Info, Options, Planes, Psd, Result, Samples};

/// A spot channel of the merged image.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    /// Which channel of the file's image data it is.
    pub channel: usize,
    /// What the ink at its fullest leaves of each colour channel, as the file stores those:
    /// 1 is white, or no ink.
    leaves: [f32; 4],
    /// How much of what is under it a full ink hides.
    solid: f32,
}

/// The channels that resource 1077 (or 1007, its older form) calls spot inks.
pub(crate) fn read(info: &Info, body: &[u8], old: bool) -> Vec<Spot> {
    let colours = info.mode.color_channels(info.channels);
    let cmyk = info.mode == ColorMode::Cmyk;
    if !(cmyk || info.mode == ColorMode::Rgb && colours == 3) || info.depth == 1 {
        return Vec::new();
    }
    let (body, size) = match old {
        true => (body, 14),
        false => (body.get(4..).unwrap_or_default(), 13),
    };
    let all: Vec<&[u8]> = body.chunks_exact(size).collect();
    // The merged image's own transparency is not among them, and comes first.
    let Some(first) = usize::from(info.channels).checked_sub(all.len()) else {
        return Vec::new();
    };
    let known = all.iter().enumerate().filter(|(_, c)| c[12] == 2);
    known
        .filter_map(|(i, c)| {
            let v = |i: usize| u16::from_be_bytes([c[i], c[i + 1]]);
            let leaves = ink(v(0), [v(2), v(4), v(6), v(8)], cmyk)?;
            Some(Spot {
                channel: first + i,
                leaves,
                solid: (f32::from(v(10)) / 100.0).clamp(0.0, 1.0),
            })
        })
        .filter(|s| s.channel >= colours)
        .collect()
}

/// An ink's colour in the channels of the document; `None`: named by a swatch book only.
fn ink(space: u16, v: [u16; 4], cmyk: bool) -> Option<[f32; 4]> {
    let part = |v: u16| f32::from(v) / 65535.0;
    let rgb = match space {
        0 => [part(v[0]), part(v[1]), part(v[2])],
        1 => hsb(part(v[0]), part(v[1]), part(v[2])),
        2 if cmyk => return Some(v.map(part)),
        2 => [0, 1, 2].map(|i| part(v[i]) * part(v[3])),
        7 => {
            let ab = |v: u16| f32::from(v as i16) / 100.0;
            let c = lab_to_srgb8(f32::from(v[0]) / 100.0, ab(v[1]), ab(v[2]));
            c.map(|c| f32::from(c) / 255.0)
        }
        // 0 is black, 10 000 white.
        8 => [(f32::from(v[0]) / 10_000.0).min(1.0); 3],
        _ => return None,
    };
    Some([rgb[0], rgb[1], rgb[2], 1.0])
}

fn hsb(h: f32, s: f32, b: f32) -> [f32; 3] {
    [5.0, 3.0, 1.0].map(|n| {
        let k = (n + h * 6.0) % 6.0;
        b * (1.0 - s * k.min(4.0 - k).clamp(0.0, 1.0))
    })
}

/// Prints the spot channels over the colour planes.
pub(crate) fn print(psd: &Psd, data: &[u8], opts: &Options, p: &mut Planes) -> Result<()> {
    let last = psd.spots.iter().map(|s| s.channel).max();
    let Some(last) = last else { return Ok(()) };
    let src = Source::new(psd, data, last + 1)?;
    let (w, h) = (p.width as usize, p.height as usize);
    let planes = p.color_channels.min(4);
    let step = usize::from(psd.info.depth / 8);
    for s in &psd.spots {
        // 0 is a full ink, as in the CMYK channels.
        let cover = |r: &[u8], x: usize| {
            let r = &r[x * step..];
            1.0 - match step {
                1 => f32::from(r[0]) / 255.0,
                2 => f32::from(u16::from_be_bytes([r[0], r[1]])) / 65535.0,
                _ => f32::from_be_bytes([r[0], r[1], r[2], r[3]]).clamp(0.0, 1.0),
            }
        };
        let over = |v: f32, c: f32, leaves: f32| {
            let hides = c * s.solid;
            v * (1.0 - c * (1.0 - leaves)) * (1.0 - hides) + leaves * hides
        };
        let row = |i: usize| (i % h, s.leaves[i / h]);
        match &mut p.samples {
            Samples::U8(v) => {
                let v = &mut v[..planes * w * h];
                for_rows(v, w, opts.parallel, Vec::new, |b, i, o| {
                    let (y, leaves) = row(i);
                    let (r, _) = src.row(s.channel * h + y, b);
                    for (x, o) in o.iter_mut().enumerate() {
                        *o = (over(f32::from(*o) / 255.0, cover(r, x), leaves) * 255.0).round()
                            as u8;
                    }
                });
            }
            Samples::U16(v) => {
                let v = &mut v[..planes * w * h];
                for_rows(v, w, opts.parallel, Vec::new, |b, i, o| {
                    let (y, leaves) = row(i);
                    let (r, _) = src.row(s.channel * h + y, b);
                    for (x, o) in o.iter_mut().enumerate() {
                        let v = over(f32::from(*o) / 65535.0, cover(r, x), leaves);
                        *o = (v * 65535.0).round() as u16;
                    }
                });
            }
            Samples::F32(v) => {
                let v = &mut v[..planes * w * h];
                for_rows(v, w, opts.parallel, Vec::new, |b, i, o| {
                    let (y, leaves) = row(i);
                    let (r, _) = src.row(s.channel * h + y, b);
                    for (x, o) in o.iter_mut().enumerate() {
                        *o = over(*o, cover(r, x), leaves);
                    }
                });
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inks_in_every_colour_space() {
        let near = |a: Option<[f32; 4]>, b: [f32; 4]| {
            let a = a.expect("a colour");
            assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.02), "{a:?}");
        };
        near(ink(0, [65535, 32768, 0, 0], true), [1.0, 0.5, 0.0, 1.0]);
        near(
            ink(1, [21845, 65535, 65535, 0], false),
            [0.0, 1.0, 0.0, 1.0],
        );
        near(ink(2, [65535, 0, 0, 65535], true), [1.0, 0.0, 0.0, 1.0]);
        near(
            ink(2, [65535, 65535, 65535, 0], false),
            [0.0, 0.0, 0.0, 1.0],
        );
        near(ink(7, [10_000, 0, 0, 0], false), [1.0; 4]);
        near(ink(8, [5000, 0, 0, 0], false), [0.5, 0.5, 0.5, 1.0]);
        assert_eq!(ink(3, [123, 0, 0, 0], false), None);
    }
}
