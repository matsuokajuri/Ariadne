//! Portable Float Map: `PF` (RGB), `Pf` (grey), `PF4` (RGBA, a common extension), and the
//! same with samples of half the size (`PH`, `Ph`, `PH4`).

use crate::{ColorSpace, Encoding, Error, Format, Info, Orientation, Result, for_rows};

fn magic_channels(data: &[u8]) -> Option<(u8, usize)> {
    let (ch, n) = match data {
        [b'P', b'F' | b'H', b'4', ..] => (4, 3),
        [b'P', b'F' | b'H', ..] => (3, 2),
        [b'P', b'f' | b'h', ..] => (1, 2),
        _ => return None,
    };
    data.get(n)
        .is_some_and(|b| b.is_ascii_whitespace())
        .then_some((ch, n))
}

/// How one sample is read: its bytes and what they say.
#[derive(Clone, Copy)]
struct Samples {
    size: usize,
    le: bool,
}

impl Samples {
    fn of(info: &Info) -> Samples {
        let (size, le) = match info.encoding {
            Encoding::F16Le => (2, true),
            Encoding::F16Be => (2, false),
            e => (4, e == Encoding::F32Le),
        };
        Samples { size, le }
    }

    fn read(self, b: &[u8]) -> f32 {
        if self.size == 2 {
            let b = [b[0], b[1]];
            return half(match self.le {
                true => u16::from_le_bytes(b),
                false => u16::from_be_bytes(b),
            });
        }
        let b = [b[0], b[1], b[2], b[3]];
        match self.le {
            true => f32::from_le_bytes(b),
            false => f32::from_be_bytes(b),
        }
    }
}

fn half(v: u16) -> f32 {
    let sign = if v & 0x8000 == 0 { 1.0 } else { -1.0 };
    let (exp, low) = (i32::from(v >> 10 & 31), f32::from(v & 1023) / 1024.0);
    sign * match exp {
        0 => low * 2f32.powi(-14),
        31 if low == 0.0 => f32::INFINITY,
        31 => f32::NAN,
        e => (1.0 + low) * 2f32.powi(e - 15),
    }
}

pub(crate) fn probe(data: &[u8]) -> bool {
    magic_channels(data).is_some()
}

pub(crate) fn read_info(data: &[u8]) -> Result<Info> {
    let (channels, mut pos) = magic_channels(data).ok_or(Error::NotRecognized)?;
    // Three whitespace-separated ASCII tokens, then exactly one whitespace byte.
    let token = |pos: &mut usize| -> Option<&str> {
        while *pos < data.len() && data[*pos].is_ascii_whitespace() {
            *pos += 1;
        }
        let start = *pos;
        while *pos < data.len() && !data[*pos].is_ascii_whitespace() && *pos - start < 64 {
            *pos += 1;
        }
        std::str::from_utf8(data.get(start..*pos)?).ok()
    };
    let width: u32 = token(&mut pos)
        .and_then(|t| t.parse().ok())
        .ok_or(Error::InvalidHeader("width"))?;
    let height: u32 = token(&mut pos)
        .and_then(|t| t.parse().ok())
        .ok_or(Error::InvalidHeader("height"))?;
    let scale: f32 = token(&mut pos)
        .and_then(|t| t.parse().ok())
        .filter(|s: &f32| s.is_finite() && *s != 0.0)
        .ok_or(Error::InvalidHeader("scale"))?;
    if !data.get(pos).is_some_and(|b| b.is_ascii_whitespace()) {
        return Err(Error::InvalidHeader("no whitespace after scale"));
    }
    // Some writers emit "\r\n" here.
    if data.get(pos) == Some(&b'\r') && data.get(pos + 1) == Some(&b'\n') {
        pos += 1;
    }
    pos += 1;
    Ok(Info {
        format: Format::Pfm,
        width,
        height,
        channels,
        encoding: match (data[1].eq_ignore_ascii_case(&b'h'), scale < 0.0) {
            (false, true) => Encoding::F32Le,
            (false, false) => Encoding::F32Be,
            (true, true) => Encoding::F16Le,
            (true, false) => Encoding::F16Be,
        },
        color_space: ColorSpace::Rgb,
        exposure: 1.0,
        color_correction: [1.0; 3],
        primaries: None,
        pixel_aspect: 1.0,
        orientation: Orientation::STANDARD,
        scale: scale.abs(),
        data_offset: pos,
    })
}

/// Row `y` (top-down), columns `cols`, as RGBA `f32` into `out` (`cols.len() * 4`), as
/// [`decode_into`] gives it: what is missing from a short file is zero with alpha one.
pub(crate) fn read_row(
    data: &[u8],
    info: &Info,
    y: usize,
    cols: std::ops::Range<usize>,
    out: &mut [f32],
) {
    let (w, h) = (info.width as usize, info.height as usize);
    let src_ch = info.channels as usize;
    let s = Samples::of(info);
    let src_row = w * src_ch * s.size;
    for px in out.chunks_exact_mut(4) {
        px.copy_from_slice(&[0.0, 0.0, 0.0, 1.0]);
    }
    let pixels = data.get(info.data_offset..).unwrap_or(&[]);
    let f = |b: &[u8]| s.read(b);
    let one = src_ch * s.size;
    // File rows are bottom-up; a partial last row decodes as far as it goes.
    let r = h - 1 - y;
    let Some(src) = pixels.get(r * src_row + cols.start * one..) else {
        return;
    };
    let n = cols.len() * one;
    let src = &src[..src.len().min(n)];
    for (o, p) in out.chunks_exact_mut(4).zip(src.chunks_exact(one)) {
        if src_ch == 1 {
            o[..3].fill(f(p));
        } else {
            for (c, oc) in o.iter_mut().enumerate().take(src_ch) {
                *oc = f(&p[c * s.size..]);
            }
        }
    }
}

/// Returns `truncated`.
pub(crate) fn decode_into(
    data: &[u8],
    info: &Info,
    nch: usize,
    parallel: bool,
    out: &mut [f32],
) -> bool {
    let (w, h) = (info.width as usize, info.height as usize);
    let src_ch = info.channels as usize;
    let s = Samples::of(info);
    let src_row = w * src_ch * s.size;
    if w == 0 || h == 0 {
        return false;
    }
    let pixels = data.get(info.data_offset..).unwrap_or(&[]);
    let truncated = (pixels.len() as u64) < src_row as u64 * h as u64;
    for_rows(out, w * nch, parallel, |y, row| {
        if nch == 4 {
            row.chunks_exact_mut(4).for_each(|p| p[3] = 1.0);
        }
        // File rows are bottom-up; a partial last row decodes as far as it goes.
        let r = h - 1 - y;
        let Some(src) = pixels.get(r * src_row..) else {
            return;
        };
        let src = &src[..src.len().min(src_row)];
        let f = |b: &[u8]| s.read(b);
        let one = s.size;
        match (src_ch, nch) {
            (1, _) => {
                for (o, p) in row.chunks_exact_mut(nch).zip(src.chunks_exact(one)) {
                    let v = f(p);
                    o[..3].fill(v);
                    if nch == 4 {
                        o[3] = 1.0;
                    }
                }
            }
            (3, 3) | (4, 4) => {
                for (o, p) in row.iter_mut().zip(src.chunks_exact(one)) {
                    *o = f(p);
                }
            }
            _ => {
                for (o, p) in row
                    .chunks_exact_mut(nch)
                    .zip(src.chunks_exact(src_ch * one))
                {
                    for (c, oc) in o.iter_mut().enumerate() {
                        *oc = if c < src_ch { f(&p[c * one..]) } else { 1.0 };
                    }
                }
            }
        }
    });
    truncated
}
