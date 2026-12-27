//! DivX's picture subtitles (XSUB, `DXSB` and `DXSA` in AVI): a packet is the time it shows as
//! text (`[00:00:01.000-00:00:02.500]`, 27 bytes), its size and place (little-endian 16-bit
//! numbers), four colours, then the even lines and the odd lines in a DVD sub-picture's run
//! codes.

use std::sync::Arc;

use crate::vobsub::Nibbles;
use crate::{Bitmap, Body, Cue};

/// The picture of a packet; `alpha`: each colour has its own (`DXSA`), else the first is
/// clear and the others solid.
pub fn bitmap(b: &[u8], alpha: bool, canvas: (u32, u32)) -> Option<Bitmap> {
    let n = |k: usize| {
        let b = b.get(27 + 2 * k..29 + 2 * k)?;
        Some(u32::from(u16::from_le_bytes([b[0], b[1]])))
    };
    let (w, h, x, y) = (n(0)?, n(1)?, n(2)?, n(3)?);
    if w == 0 || h == 0 || w * h > 4_000_000 {
        return None;
    }
    // Two more numbers are the far corner, one where the odd lines start; some files have
    // that wrong.
    let colours = b.get(41..53)?;
    let clear = if alpha {
        b.get(53..57)?
    } else {
        &[0, 255, 255, 255]
    };
    let lut: Vec<[u8; 4]> = colours
        .chunks_exact(3)
        .zip(clear)
        .map(|(c, &a)| [c[0], c[1], c[2], a])
        .collect();
    let mut runs = Nibbles::new(b, if alpha { 57 } else { 53 }, b.len());
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    'lines: for y in (0..h).step_by(2).chain((1..h).step_by(2)) {
        let mut x = 0;
        while x < w {
            let Some(v) = runs.code() else { break 'lines };
            let left = w - x;
            // No length: to the end of the line.
            let n = Some(v >> 2).filter(|&n| n > 0).unwrap_or(left).min(left);
            let at = ((y * w + x) * 4) as usize;
            for p in rgba[at..at + n as usize * 4].chunks_exact_mut(4) {
                p.copy_from_slice(&lut[(v & 3) as usize]);
            }
            x += n;
        }
        runs.align();
    }
    let canvas = if canvas.0 > 0 && canvas.1 > 0 {
        canvas
    } else {
        (x + w, y + h)
    };
    rgba.chunks_exact(4).any(|p| p[3] > 0).then(|| Bitmap {
        x,
        y,
        w,
        h,
        canvas,
        rgba: Arc::from(rgba),
    })
}

pub fn cue(b: &[u8], alpha: bool, canvas: (u32, u32), start_us: i64, end_us: i64) -> Option<Cue> {
    Some(Cue {
        start_us,
        end_us,
        body: Body::Bitmap(bitmap(b, alpha, canvas)?),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_picture() {
        let mut b = b"[00:00:01.000-00:00:02.500]".to_vec();
        for n in [6u16, 3, 10, 20, 15, 22, 0] {
            b.extend(n.to_le_bytes());
        }
        b.extend([0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255]);
        // Line 0: two of colour 1, the rest colour 0. Line 2: all colour 2. Line 1: colour 3.
        b.extend([0b1001_0000, 0, 0, 0x00, 0x02, 0x00, 0x03]);
        // The first line's second code is the four nibbles 0000 after 1001: padded to a byte.
        let c = bitmap(&b, false, (320, 240)).unwrap();
        assert_eq!((c.x, c.y, c.w, c.h, c.canvas), (10, 20, 6, 3, (320, 240)));
        let at = |x: usize, y: usize| c.rgba[(y * 6 + x) * 4..][..4].to_vec();
        assert_eq!(at(1, 0), [255, 0, 0, 255]);
        assert_eq!(at(2, 0), [0, 0, 0, 0]);
        assert_eq!(at(5, 2), [0, 255, 0, 255]);
        assert_eq!(at(0, 1), [0, 0, 255, 255]);
        for n in 0..b.len() {
            let _ = bitmap(&b[..n], true, (0, 0));
        }
    }
}
