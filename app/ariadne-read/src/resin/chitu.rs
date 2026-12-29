//! Chitubox 的 `.cbddlp`、`.photon`（一层几遍黑白图，叠起来是灰度）和 `.ctb`（一层一张 7 位灰度图，
//! 可以用文件里写着的数搅乱）。

use specular_decode::Result;

use super::{Pen, Stack, climbing, f4, u4};

const PLAIN: u32 = 0x12FD_0019;
/// 用厂商的密钥加密的。
const LOCKED: u32 = 0x12FD_0107;
const GREY: [u32; 3] = [0x12FD_0086, 0x12FD_0106, 0xFF22_0810];

/// 搅乱用的常数，两份资料差了 1；看用哪一个解出来的像素数对。
const SALT: [u32; 2] = [0xD8A8_3423, 0xD8A8_3424];

pub fn is(b: &[u8]) -> bool {
    u4(b, 0).is_some_and(|m| m == PLAIN || m == LOCKED || GREY.contains(&m))
}

pub fn read(b: &[u8]) -> Result<Stack<'_>> {
    if u4(b, 0) == Some(LOCKED) {
        return Err(crate::told(t!("不支持此文件的加密方式")));
    }
    head(b).ok_or_else(crate::broken)
}

fn head(b: &[u8]) -> Option<Stack<'_>> {
    let grey = u4(b, 0)? != PLAIN;
    let (wide, tall) = (u4(b, 52)? as usize, u4(b, 56)? as usize);
    let table = u4(b, 64)? as usize;
    let count = u4(b, 68)? as usize;
    // 一层的说明 36 字节。
    if wide == 0 || tall == 0 || count > b.len() / 36 {
        return None;
    }
    let entry = move |i: usize| table.checked_add(36 * i);
    let heights = (0..count).map_while(|i| f4(b, entry(i)?)).collect();
    let passes = match u4(b, 4)? {
        0 | 1 => 1,
        _ if grey => 1,
        _ => u4(b, 92)?.clamp(1, 16) as usize,
    };
    let key = if grey { u4(b, 100)? } else { 0 };
    let data = move |i: usize| {
        let e = entry(i)?;
        // 超过 4 GB 的文件，另有一个数说明在第几个 4 GB 里。
        let at = u4(b, e + 12)? as usize + ((u4(b, e + 20)? as usize) << 32);
        b.get(at..at.checked_add(u4(b, e + 16)? as usize)?)
    };
    let total = wide * tall;
    let salt = SALT.into_iter().find(|s| {
        let first = (0..count).filter_map(data).find(|d| !d.is_empty());
        first.is_none_or(|d| pixels(d, key, 0, *s) == Some(total))
    });
    let salt = salt.unwrap_or(SALT[0]);
    let up = climbing(heights, f4(b, 32)?);
    let seconds = u4(b, 76)?;
    Some(Stack {
        wide,
        tall,
        pixel: [f4(b, 8)? / wide as f32, f4(b, 12)? / tall as f32],
        heights: up,
        mirrored: u4(b, 80)? != 0,
        seconds,
        machine: String::new(),
        layer: Box::new(move |i, pen| {
            if grey {
                return shades(data(i)?, key, i as u32, salt, &mut |n, v| pen.run(n, v));
            }
            for p in 0..passes {
                pen.at = 0;
                bits(data(p * count + i)?, (255 / passes) as u8, pen);
            }
            Some(())
        }),
    })
}

/// 最高的一位是黑是白，下面七位是几个像素。
fn bits(d: &[u8], white: u8, pen: &mut Pen<'_>) {
    for b in d {
        pen.run(usize::from(b & 0x7F), if b & 0x80 == 0 { 0 } else { white });
    }
}

/// 一共有多少像素。
fn pixels(d: &[u8], key: u32, i: u32, salt: u32) -> Option<usize> {
    let mut all = 0usize;
    shades(d, key, i, salt, &mut |n, _| all += n)?;
    Some(all)
}

/// 七位的灰度；最高的一位说明后面有没有个数，个数前面有几个 1 就再多几个字节。
fn shades(d: &[u8], key: u32, i: u32, salt: u32, put: &mut dyn FnMut(usize, u8)) -> Option<()> {
    let step = key.wrapping_mul(0x2D83_CDAC).wrapping_add(salt);
    let mut word = (i.wrapping_mul(0x1E15_30CD))
        .wrapping_add(0xEC3D_47CD)
        .wrapping_mul(step);
    let mut n = 0;
    let mut it = d.iter().map(|b| {
        if key == 0 {
            return *b;
        }
        let k = word.to_le_bytes()[n];
        n += 1;
        if n == 4 {
            n = 0;
            word = word.wrapping_add(step);
        }
        b ^ k
    });
    while let Some(b) = it.next() {
        let grey = match b & 0x7F {
            0 => 0,
            g => g << 1 | 1,
        };
        let mut run = 1;
        if b & 0x80 != 0 {
            let first = it.next()?;
            let more = first.leading_ones().min(3);
            run = usize::from(first) & (0x7F >> more);
            for _ in 0..more {
                run = run << 8 | usize::from(it.next()?);
            }
        }
        put(run, grey);
    }
    Some(())
}

/// 测试用：搅乱和还原是同一回事。
#[cfg(test)]
pub fn stir(d: &[u8], key: u32, i: u32) -> Vec<u8> {
    let step = key.wrapping_mul(0x2D83_CDAC).wrapping_add(SALT[1]);
    let first = (i.wrapping_mul(0x1E15_30CD))
        .wrapping_add(0xEC3D_47CD)
        .wrapping_mul(step);
    let word = |n: usize| {
        first
            .wrapping_add(step.wrapping_mul((n / 4) as u32))
            .to_le_bytes()
    };
    d.iter()
        .enumerate()
        .map(|(n, b)| b ^ word(n)[n % 4])
        .collect()
}
