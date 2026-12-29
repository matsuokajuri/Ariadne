//! Anycubic 的 Photon Workshop：`.pws`、`.pw0`、`.pwmx`、`.pm3` 等。开头是一张表，写着各部分在哪里；
//! 每部分以自己的名字开头。

use specular_decode::Result;

use super::{Stack, climbing, f4, name, u2, u4};

pub fn is(b: &[u8]) -> bool {
    b.starts_with(b"ANYCUBIC\0\0\0\0")
}

pub fn read<'a>(b: &'a [u8], ext: &str) -> Result<Stack<'a>> {
    head(b, ext).ok_or_else(crate::broken)
}

fn head<'a>(b: &'a [u8], ext: &str) -> Option<Stack<'a>> {
    // 名字 12 字节，后面 4 字节是这一部分多长。
    let part = |slot: usize, title: &[u8]| {
        let at = u4(b, slot)? as usize;
        b.get(at..)?.starts_with(title).then_some(at + 16)
    };
    let own = part(20, b"HEADER")?;
    let list = part(36, b"LAYERDEF")?;
    let machine = (u4(b, 12)? >= 516).then(|| part(44, b"MACHINE")).flatten();
    let passes = u4(b, own + 40)?.clamp(1, 16) as usize;
    let (mut wide, mut tall) = (u4(b, own + 44)? as usize, u4(b, own + 48)? as usize);
    // 分辨率太大的机器，那两个数放不下，另写在机器的说明里。
    if let (0, Some(m)) = (wide * tall, machine) {
        (wide, tall) = (u2(b, m + 188)? as usize, u2(b, m + 190)? as usize);
    }
    if wide == 0 || tall == 0 {
        return None;
    }
    let count = u4(b, list)? as usize;
    if count > b.len() / 32 {
        return None;
    }
    let entry = move |i: usize| list + 4 + 32 * i;
    let mut z = 0.0;
    let heights: Vec<f32> = (0..count)
        .map_while(|i| f4(b, entry(i) + 20))
        .map(|h| {
            z += h;
            z
        })
        .collect();
    // 有的一开始就写着用哪种图，没有的看扩展名。
    let kind = machine.and_then(|m| b.get(m + 96..m + 112)).map(name);
    let thin = match kind.as_deref() {
        Some("pwsImg") => true,
        Some("pw0Img") => false,
        _ => ext == "pws",
    };
    let pixel = f4(b, own)? / 1000.0;
    Some(Stack {
        wide,
        tall,
        pixel: [pixel; 2],
        heights: climbing(heights, f4(b, own + 4)?),
        mirrored: true,
        seconds: u4(b, own + 68).filter(|s| *s < 10_000_000).unwrap_or(0),
        machine: machine
            .and_then(|m| b.get(m..m + 96))
            .map(name)
            .unwrap_or_default(),
        layer: Box::new(move |i, pen| {
            let e = entry(i);
            let at = u4(b, e)? as usize;
            let d = b.get(at..at.checked_add(u4(b, e + 4)? as usize)?)?;
            if thin {
                // 几遍黑白图首尾相接，叠起来是灰度。
                let white = (255 / passes) as u8;
                for b in d {
                    pen.run(usize::from(b & 0x7F), if b & 0x80 == 0 { 0 } else { white });
                }
                return Some(());
            }
            let mut it = d.iter();
            while let Some(b) = it.next() {
                let (grey, n) = (b >> 4, usize::from(b & 15));
                match grey {
                    // 黑的、白的常常很长，个数有 12 位。
                    0 | 15 => pen.run(n << 8 | usize::from(*it.next()?), grey * 17),
                    _ => pen.run(n, grey * 17),
                }
            }
            Some(())
        }),
    })
}
