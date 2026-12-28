//! Stored pictures: getting at the bytes of an image file.

use std::io::Read;

use crate::bytes::{i32, part, u16, u32};
use crate::shape::Rgb;

/// Most bytes one metafile may unpack to.
const MAX_METAFILE: u64 = 64 << 20;

/// A picture used by the pages.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    /// What the data is, told by its first bytes; metafiles, TIFF and Macintosh pictures are for
    /// the caller to convert.
    pub mime: &'static str,
    pub data: Vec<u8>,
}

impl Picture {
    pub(crate) fn new(data: Vec<u8>) -> Option<Self> {
        Some(Self {
            mime: mime(&data)?,
            data,
        })
    }

    /// Width and height in pixels, for the kinds a browser shows itself.
    pub(crate) fn pixels(&self) -> Option<(f64, f64)> {
        let d = &self.data;
        let be16 = |at: usize| Some(u16(d, at)?.swap_bytes());
        let (w, h) = match self.mime {
            "image/png" => (u32(d, 16)?.swap_bytes(), u32(d, 20)?.swap_bytes()),
            "image/gif" => (u16(d, 6)?.into(), u16(d, 8)?.into()),
            "image/bmp" if u32(d, 14)? == 12 => (u16(d, 18)?.into(), u16(d, 20)?.into()),
            "image/bmp" => (i32(d, 18)?.unsigned_abs(), i32(d, 22)?.unsigned_abs()),
            "image/jpeg" => {
                let mut at = 2;
                loop {
                    let marker = be16(at)?;
                    if matches!(marker, 0xFFC0..=0xFFC3 | 0xFFC5..=0xFFC7 | 0xFFC9..=0xFFCB) {
                        break (be16(at + 7)?.into(), be16(at + 5)?.into());
                    }
                    at += 2 + usize::from(be16(at + 2)?);
                }
            }
            _ => return None,
        };
        (w > 0 && h > 0).then_some((f64::from(w), f64::from(h)))
    }

    /// Black and white, as the pictures of patterns are.
    pub(crate) fn is_pattern(&self) -> bool {
        let d = &self.data;
        self.mime == "image/bmp" && u32(d, 14) >= Some(40) && u16(d, 28) == Some(1)
    }

    /// The small black and white picture of a pattern with its two colours put in.
    pub(crate) fn pattern(&self, ink: Rgb, paper: Rgb) -> Option<Self> {
        if !self.is_pattern() {
            return None;
        }
        let d = &self.data;
        let table = 14 + u32(d, 14)? as usize;
        let mut data = d.clone();
        for entry in data.get_mut(table..table.checked_add(8)?)?.chunks_mut(4) {
            let dark = entry[..3].iter().map(|v| u32::from(*v)).sum::<u32>() < 384;
            let [r, g, b] = if dark { ink } else { paper };
            entry[..3].copy_from_slice(&[b, g, r]);
        }
        Some(Self { data, ..*self })
    }
}

fn mime(d: &[u8]) -> Option<&'static str> {
    Some(match d {
        [0x89, b'P', b'N', b'G', ..] => "image/png",
        [0xFF, 0xD8, 0xFF, ..] => "image/jpeg",
        [b'G', b'I', b'F', b'8', ..] => "image/gif",
        [b'B', b'M', ..] => "image/bmp",
        [b'I', b'I', 42, 0, ..] | [b'M', b'M', 0, 42, ..] => "image/tiff",
        [0xD7, 0xCD, 0xC6, 0x9A, ..] | [1 | 2, 0, 9, 0, ..] => "image/wmf",
        [1, 0, 0, 0, ..] if part(d, 40, 4) == b" EMF" => "image/emf",
        _ if d.len() > 522 && matches!(d[522..], [0, 0x11, 2, ..] | [0x11, 1, ..]) => {
            "image/x-pict"
        }
        _ => return None,
    })
}

/// A picture record (OfficeArtBlip) of the given type.
pub(crate) fn blip(kind: u16, inst: u16, d: &[u8]) -> Option<Picture> {
    let ids = if inst & 1 == 1 { 32 } else { 16 };
    match kind {
        0xF01A..=0xF01C => {
            let head = d.get(ids..ids + 34)?;
            let body = &d[ids + 34..];
            let raw = if head[32] == 0 {
                let mut raw = Vec::new();
                // What a damaged stream gives up to the damage is kept.
                let _ = flate2::read::ZlibDecoder::new(body)
                    .take(MAX_METAFILE)
                    .read_to_end(&mut raw);
                raw
            } else {
                body.to_vec()
            };
            Picture::new(match kind {
                0xF01B => {
                    let size = |at| f64::from(i32(head, at).unwrap_or(0)) / 12700.0;
                    placeable(raw, size(20), size(24))
                }
                // The file header of 512 bytes is left out.
                0xF01C if mime(&raw).is_none() => [vec![0; 512], raw].concat(),
                _ => raw,
            })
        }
        0xF01F => bitmap(d.get(ids + 1..)?),
        0xF01D | 0xF01E | 0xF029 | 0xF02A => Picture::new(d.get(ids + 1..)?.to_vec()),
        _ => None,
    }
}

/// Gives a Windows metafile the header that tells its size (in points).
pub(crate) fn placeable(raw: Vec<u8>, w: f64, h: f64) -> Vec<u8> {
    if mime(&raw) != Some("image/wmf") || raw.starts_with(&[0xD7, 0xCD]) {
        return raw;
    }
    let units = |v: f64| ((v / 72.0 * 1000.0).round().clamp(1.0, 32000.0) as i16).to_le_bytes();
    let mut o = vec![0xD7, 0xCD, 0xC6, 0x9A, 0, 0, 0, 0, 0, 0];
    o.extend(units(w));
    o.extend(units(h));
    o.extend(1000u16.to_le_bytes());
    o.extend([0; 4]);
    let sum = o.chunks_exact(2).fold(0, |s, c| s ^ u16(c, 0).unwrap_or(0));
    o.extend(sum.to_le_bytes());
    o.extend(raw);
    o
}

/// Gives a bitmap the file header it is stored without.
pub(crate) fn bitmap(d: &[u8]) -> Option<Picture> {
    let head = u32(d, 0)?;
    let (bits, used, masks) = match head {
        12 => (u16(d, 10)?, 0, 0),
        40..=1024 => {
            let masks = if head == 40 && u32(d, 16)? == 3 {
                12
            } else {
                0
            };
            (u16(d, 14)?, u32(d, 32)?, masks)
        }
        _ => return None,
    };
    let colors = match (bits, used) {
        (1..=8, 0) => 1 << bits,
        (1..=8, n) => n.min(256),
        _ => 0,
    };
    let start = 14 + head + colors * if head == 12 { 3 } else { 4 } + masks;
    let mut data = b"BM".to_vec();
    data.extend((d.len() as u32).wrapping_add(14).to_le_bytes());
    data.extend([0; 4]);
    data.extend(start.to_le_bytes());
    data.extend(d);
    Picture::new(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dib() -> Vec<u8> {
        let mut d = Vec::new();
        for v in [40u32, 8, 8, 1 | 1 << 16, 0, 0, 0, 0, 0, 0] {
            d.extend(v.to_le_bytes());
        }
        d.extend([0, 0, 0, 0, 255, 255, 255, 0]);
        d.extend([0xAA, 0, 0, 0].repeat(8));
        d
    }

    #[test]
    fn bitmaps_get_their_header() {
        let p = bitmap(&dib()).unwrap();
        assert_eq!((p.mime, p.pixels()), ("image/bmp", Some((8.0, 8.0))));
        assert_eq!(u32(&p.data, 10), Some(62));
        let q = p.pattern([1, 2, 3], [4, 5, 6]).unwrap();
        assert_eq!(q.data[54..62], [3, 2, 1, 0, 6, 5, 4, 0]);
        for n in 0..p.data.len() {
            let cut = Picture {
                mime: "image/bmp",
                data: p.data[..n].to_vec(),
            };
            let _ = (
                cut.pixels(),
                cut.pattern([0; 3], [0; 3]),
                bitmap(&p.data[..n]),
            );
        }
    }

    #[test]
    fn metafiles_get_their_header() {
        let raw = vec![1, 0, 9, 0, 0, 3, 0, 0];
        let d = placeable(raw.clone(), 72.0, 36.0);
        assert_eq!(d.len(), 22 + raw.len());
        assert_eq!((u16(&d, 10), u16(&d, 12)), (Some(1000), Some(500)));
        assert_eq!(placeable(d.clone(), 1.0, 1.0), d);
    }
}
