//! 帮助里的图片：位图或图元文件，自己压缩过；图上还可以有几块能点的地方。

use super::store::{PIECE, line, u16_at, u32_at, unpack};
use super::topic::Link;
use crate::office::draw::png;
use crate::office::old::escher;

pub struct Picture {
    pub png: Vec<u8>,
    /// 一英寸 96 个点，有几个。
    pub size: (f64, f64),
    pub spots: Vec<Spot>,
}

/// 能点的一块，按整张图的比例写。
pub struct Spot {
    pub at: [f64; 4],
    pub link: Link,
}

struct Take<'a>(&'a [u8], usize);

impl Take<'_> {
    fn small(&mut self) -> Option<u32> {
        let v = u16_at(self.0, self.1);
        let one = self.0.get(self.1)?;
        if one & 1 == 1 {
            self.1 += 2;
            return v.map(|v| u32::from(v >> 1));
        }
        self.1 += 1;
        Some(u32::from(one >> 1))
    }

    fn long(&mut self) -> Option<u32> {
        if self.0.get(self.1)? & 1 == 1 {
            self.1 += 4;
            return Some(u32_at(self.0, self.1 - 4)? >> 1);
        }
        self.1 += 2;
        Some(u32::from(u16_at(self.0, self.1 - 2)?) >> 1)
    }

    fn raw(&mut self) -> Option<u32> {
        self.1 += 4;
        u32_at(self.0, self.1 - 4)
    }
}

/// 同一张图按不同的屏幕存了几份，挑颜色最多的。
pub fn read(b: &[u8]) -> Option<Picture> {
    let n = usize::from(u16_at(b, 2)?);
    let each = (0..n.min(64)).filter_map(|i| b.get(u32_at(b, 4 + 4 * i)? as usize..));
    let best = each.reduce(|a, b| if depth(b) > depth(a) { b } else { a })?;
    one(best)
}

fn depth(b: &[u8]) -> u32 {
    if b.first() == Some(&8) {
        return u32::MAX;
    }
    let mut t = Take(b, 2);
    let _ = (t.long(), t.long(), t.small());
    t.small().unwrap_or(0)
}

/// 重复的字节合起来写。
fn runs(b: &[u8], most: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(n) = b.get(at).filter(|_| out.len() < most) {
        let k = usize::from(n & 0x7F);
        at += 1;
        if n & 0x80 != 0 {
            let end = (at + k).min(b.len());
            out.extend(&b[at..end]);
            at = end;
        } else {
            let Some(c) = b.get(at) else { break };
            out.extend(std::iter::repeat_n(*c, k));
            at += 1;
        }
    }
    out.truncate(most);
    out
}

fn one(b: &[u8]) -> Option<Picture> {
    let how = *b.get(1)?;
    let open = |d: &[u8], most: usize| match how {
        0 => Some(d.to_vec()),
        1 => Some(runs(d, most)),
        2 => Some(unpack(d, most)),
        3 => Some(runs(&unpack(d, PIECE), most)),
        _ => None,
    };
    let part = |at: u32, size: u32| {
        let own = b.get(at as usize..)?;
        Some(&own[..own.len().min(size as usize)])
    };
    let mut t = Take(b, 2);
    if b[0] == 8 {
        t.small()?;
        let (w, h) = (u16_at(b, t.1)?, u16_at(b, t.1 + 2)?);
        t.1 += 4;
        let whole = t.long()? as usize;
        let (size, spots) = (t.long()?, t.long()?);
        let (from, spots_at) = (t.raw()?, t.raw()?);
        let wmf = open(part(from, size)?, whole.min(PIECE))?;
        // 大小是百分之一毫米。
        let twips = |v: u16| f64::from(v) / 2540.0 * 1440.0;
        let wmf = escher::with_size(twips(w), twips(h), &wmf);
        let side = |w: f64, h: f64| (w.max(h) * 3.0).clamp(64.0, 3000.0) as u32;
        let ((w, h), image) = crate::metafile::draw(&wmf, side, true)?;
        let size = (w / 0.75, h / 0.75);
        return Some(Picture {
            png: png(&image)?,
            size,
            spots: hot(part(spots_at, spots), size),
        });
    }
    if !matches!(b[0], 5 | 6) {
        return None;
    }
    t.long()?;
    t.long()?;
    let (planes, bits) = (t.small()?, t.small()?);
    let (w, h) = (t.long()?, t.long()?);
    let (used, keep) = (t.long()?, t.long()?);
    let (size, spots) = (t.long()?, t.long()?);
    let (from, spots_at) = (t.raw()?, t.raw()?);
    if planes != 1 || !matches!(bits, 1 | 4 | 8 | 16 | 24 | 32) || w == 0 || h == 0 {
        return None;
    }
    if u64::from(w) * u64::from(h) * u64::from(bits) / 8 > PIECE as u64 {
        return None;
    }
    let row = (w * bits).div_ceil(32) as usize * 4;
    let mut data = open(part(from, size)?, row * h as usize)?;
    let short = (w * bits).div_ceil(16) as usize * 2;
    if short < row && data.len() == short * h as usize {
        data = data
            .chunks(short)
            .flat_map(|c| [c, &[0, 0]].concat())
            .collect();
    }
    data.resize(row * h as usize, 0);

    let mut dib = Vec::new();
    for v in [40, w, h, 1 | bits << 16, 0, data.len() as u32, 0, 0, 0, 0] {
        dib.extend(v.to_le_bytes());
    }
    if bits <= 8 {
        let n = 1usize << bits;
        let mut table = if b[0] == 6 {
            let n = if used == 0 { n } else { (used as usize).min(n) };
            b.get(t.1..t.1 + 4 * n)?.to_vec()
        } else {
            usual(bits)
        };
        let last = table.len() - 4;
        // 写明了有透明色的，最后一种颜色就是。
        let clear =
            (keep == 1 && b[0] == 6).then(|| [table[last], table[last + 1], table[last + 2]]);
        table.resize(4 * n, 0);
        dib.extend(&table);
        dib.extend(&data);
        let mut image = crate::pixels::decode_rgba("picture.bmp", &escher::bitmap(&dib)?)?;
        if let Some([b, g, r]) = clear {
            for c in image.data.as_chunks_mut::<4>().0 {
                if c[..3] == [r, g, b] {
                    *c = [0; 4];
                }
            }
        }
        return finish(&image, part(spots_at, spots), (w, h));
    }
    dib.extend(&data);
    let image = crate::pixels::decode_rgba("picture.bmp", &escher::bitmap(&dib)?)?;
    finish(&image, part(spots_at, spots), (w, h))
}

fn finish(
    image: &crate::pixels::Rgba,
    spots: Option<&[u8]>,
    (w, h): (u32, u32),
) -> Option<Picture> {
    let size = (f64::from(w), f64::from(h));
    Some(Picture {
        png: png(image)?,
        size,
        spots: hot(spots, size),
    })
}

/// 没有自带颜色表的：黑白、十六色、灰阶。
fn usual(bits: u32) -> Vec<u8> {
    match bits {
        1 => vec![0, 0, 0, 0, 255, 255, 255, 0],
        4 => (0..16u8)
            .flat_map(|i| {
                let (full, half) = if i == 7 {
                    (192, 0)
                } else if i == 8 {
                    return [128, 128, 128, 0];
                } else if i > 8 {
                    (255, 0)
                } else {
                    (128, 0)
                };
                let on = |bit: u8| if i & bit != 0 { full } else { half };
                [on(4), on(2), on(1), 0]
            })
            .collect(),
        _ => (0..=255u8).flat_map(|v| [v, v, v, 0]).collect(),
    }
}

/// 能点的几块。
fn hot(b: Option<&[u8]>, size: (f64, f64)) -> Vec<Spot> {
    let read = || {
        let b = b.filter(|b| b.len() > 7)?;
        let n = usize::from(u16_at(b, 1)?);
        let macros = u32_at(b, 3)? as usize;
        // 名字排在后面：每块两个，自己的名字、去哪儿。
        let names = b.get(7 + 15 * n + macros..).unwrap_or(&[]);
        let mut names = names.split(|c| *c == 0);
        let mut out = Vec::new();
        for i in 0..n {
            let d = b.get(7 + 15 * i..7 + 15 * i + 15)?;
            let v = |k: usize| f64::from(u16_at(d, k).unwrap_or(0));
            let to = names.nth(1).unwrap_or(&[]);
            let link = match d[0] {
                0xC8 | 0xCC => Link::Macro(line(to).to_vec()),
                0xE2 | 0xE3 | 0xE6 | 0xE7 => Link::Hash(u32_at(d, 11)?),
                _ => Link::Away,
            };
            let (w, h) = size;
            out.push(Spot {
                at: [v(3) / w, v(5) / h, v(7) / w, v(9) / h],
                link,
            });
        }
        Some(out)
    };
    read().unwrap_or_default()
}
