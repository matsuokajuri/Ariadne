//! Palm OS 的位图，换成 PNG。

use crate::office::draw::png;
use crate::pixels::Rgba;

fn u2(b: &[u8], at: usize) -> usize {
    b.get(at..at + 2)
        .map_or(0, |v| usize::from(u16::from_be_bytes([v[0], v[1]])))
}

/// 系统自带的 256 种颜色：两半网页安全色，再加十几种灰和别的。
fn system() -> Vec<[u8; 3]> {
    const S: [u8; 6] = [0xFF, 0xCC, 0x99, 0x66, 0x33, 0];
    let mut out = Vec::with_capacity(256);
    for half in 0..2 {
        for r in S {
            for b in &S[half * 3..half * 3 + 3] {
                out.extend(S.map(|g| [r, g, *b]));
            }
        }
    }
    out.extend([17, 34, 68, 85, 119, 136, 170, 187, 221, 238, 192].map(|v| [v; 3]));
    out.extend([[128, 0, 0], [128, 0, 128], [0, 128, 0], [0, 128, 128]]);
    out.resize(256, [0; 3]);
    out
}

pub fn read(b: &[u8]) -> Option<Vec<u8>> {
    let (w, h, step, flags) = (u2(b, 0), u2(b, 2), u2(b, 4), u2(b, 6));
    let (depth, version) = (usize::from(*b.get(8)?).max(1), *b.get(9)?);
    if w == 0 || h == 0 || w * h > 50_000_000 || step * 8 < w * depth {
        return None;
    }
    let mut at = 16;
    let mut colors: Vec<[u8; 3]> = match depth {
        1 | 2 | 4 => {
            let most = (1 << depth) - 1;
            (0..=most)
                .map(|i| [(255 - 255 * i / most) as u8; 3])
                .collect()
        }
        8 => system(),
        16 => Vec::new(),
        _ => return None,
    };
    if flags & 0x4000 != 0 {
        let n = u2(b, at);
        for e in b.get(at + 2..)?.as_chunks::<4>().0.iter().take(n) {
            let i = usize::from(e[0]);
            if i < colors.len() {
                colors[i] = [e[1], e[2], e[3]];
            }
        }
        at += 2 + 4 * n;
    }
    if version == 2 && flags & 0x0400 != 0 {
        at += 8;
    }
    let bits = if flags & 0x8000 != 0 {
        let d = b.get(at + 2..)?;
        unpack(d, step, h, b[13])
    } else {
        b.get(at..)?.to_vec()
    };
    let clear = (flags & 0x2000 != 0).then(|| usize::from(b[12]));
    let mut data = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            if depth == 16 {
                let v = u2(&bits, y * step + 2 * x);
                let five = |v: usize| (v * 255 / 31) as u8;
                data.extend([
                    five(v >> 11),
                    ((v >> 5 & 63) * 255 / 63) as u8,
                    five(v & 31),
                    255,
                ]);
                continue;
            }
            let v = bits.get(y * step + x * depth / 8).copied().unwrap_or(0);
            let i = usize::from(v) >> (8 - depth - (x * depth) % 8) & ((1 << depth) - 1);
            data.extend(colors[i]);
            data.push(if clear == Some(i) { 0 } else { 255 });
        }
    }
    png(&Rgba {
        w: w as u32,
        h: h as u32,
        data,
    })
}

fn unpack(b: &[u8], step: usize, h: usize, kind: u8) -> Vec<u8> {
    let most = step * h;
    let mut out: Vec<u8> = Vec::with_capacity(most);
    let mut it = b.iter().copied();
    while out.len() < most {
        match kind {
            // 每八个字节前面有一个字节，说哪几个和上一行一样。
            0 => {
                let Some(mask) = it.next() else { break };
                let left = step - out.len() % step;
                for i in 0..left.min(8) {
                    let above = out.len().checked_sub(step).map_or(0, |p| out[p]);
                    out.push(if mask >> (7 - i) & 1 == 1 {
                        it.next().unwrap_or(0)
                    } else {
                        above
                    });
                }
            }
            1 => {
                let (Some(n), Some(v)) = (it.next(), it.next()) else {
                    break;
                };
                out.extend(std::iter::repeat_n(v, n.max(1).into()));
            }
            _ => {
                let Some(n) = it.next() else { break };
                if n < 128 {
                    out.extend(it.by_ref().take(usize::from(n) + 1));
                } else if n > 128 {
                    let v = it.next().unwrap_or(0);
                    out.extend(std::iter::repeat_n(v, 257 - usize::from(n)));
                }
            }
        }
    }
    out.resize(most, 0);
    out
}
