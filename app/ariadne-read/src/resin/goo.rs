//! Elegoo 的 `.goo`（和同样写法的 `.prz`）：数都是高位在前。

use specular_decode::Result;

use super::{Pen, Stack, climbing, name};

/// 固定大小的开头：说明、两张预览图、打印参数。
const SHAPE: usize = 195_310;
/// 每层图前面的说明。
const HEAD: usize = 70;

pub fn is(b: &[u8]) -> bool {
    b.get(4..12) == Some(b"\x07\0\0\0DLP\0")
}

pub fn read(b: &[u8]) -> Result<Stack<'_>> {
    head(b).ok_or_else(crate::broken)
}

fn b4(b: &[u8], at: usize) -> Option<u32> {
    let v = b.get(at..at.checked_add(4)?)?;
    Some(u32::from_be_bytes([v[0], v[1], v[2], v[3]]))
}

fn head(b: &[u8]) -> Option<Stack<'_>> {
    let float = |at| b4(b, at).map(f32::from_bits);
    let count = b4(b, SHAPE)? as usize;
    let sides = b4(b, SHAPE + 4)?;
    let (wide, tall) = ((sides >> 16) as usize, (sides & 0xFFFF) as usize);
    if wide == 0 || tall == 0 {
        return None;
    }
    let flips = b.get(SHAPE + 8..SHAPE + 10)?;
    let mut at = b4(b, 195_470)? as usize;
    let mut layers: Vec<&[u8]> = Vec::new();
    let mut heights = Vec::new();
    while layers.len() < count {
        let Some(n) = b4(b, at + HEAD - 4) else { break };
        let from = at + HEAD;
        let Some(d) = b.get(from..from + n as usize) else {
            break;
        };
        heights.push(float(at + 6)?);
        layers.push(d);
        // 后面还有一个换行。
        at = from + n as usize + 2;
    }
    // 灰度只有 16 级的，写的是 0 到 15。
    let coarse = *b.get(195_474)? == 0;
    Some(Stack {
        wide,
        tall,
        pixel: [
            float(SHAPE + 10)? / wide as f32,
            float(SHAPE + 14)? / tall as f32,
        ],
        heights: climbing(heights, float(SHAPE + 22)?),
        mirrored: (flips[0] != 0) != (flips[1] != 0),
        seconds: b4(b, 195_446)?,
        machine: name(b.get(92..124)?),
        layer: Box::new(move |i, pen| shades(layers.get(i)?, coarse, pen)),
    })
}

/// 开头 `0x55`，末尾是校验。每一串：黑、白、写明了的灰、比上一串亮或者暗一点。
fn shades(d: &[u8], coarse: bool, pen: &mut Pen<'_>) -> Option<()> {
    let light = |g: u8| if coarse && g < 16 { g * 17 } else { g };
    let d = d.strip_prefix(&[0x55])?;
    let (_, d) = d.split_last()?;
    let mut it = d.iter().map(|b| usize::from(*b));
    let mut grey = 0u8;
    while let Some(b) = it.next() {
        let kind = b >> 6;
        if kind == 2 {
            let by = (b & 15) as u8;
            grey = match b & 0x20 {
                0 => grey.saturating_add(by),
                _ => grey.saturating_sub(by),
            };
            let n = if b & 0x10 == 0 { 1 } else { it.next()? };
            pen.run(n, light(grey));
            continue;
        }
        grey = match kind {
            0 => 0,
            1 => it.next()? as u8,
            _ => 255,
        };
        let mut n = 0;
        for _ in 0..b >> 4 & 3 {
            n = n << 8 | it.next()?;
        }
        pen.run(n << 4 | b & 15, light(grey));
    }
    Some(())
}
