//! 帮助文件的外壳：里面又是一个个小文件，名字记在一棵树里；还有两层压缩的写法。

use std::collections::HashMap;

/// 一样东西解开以后最多这么大。
pub const PIECE: usize = 64 << 20;

pub fn u16_at(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?))
}

pub fn u32_at(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?))
}

/// 到 0 为止的一段字。
pub fn line(b: &[u8]) -> &[u8] {
    &b[..memchr::memchr(0, b).unwrap_or(b.len())]
}

pub struct Store<'a> {
    b: &'a [u8],
    names: HashMap<&'a [u8], usize>,
}

impl<'a> Store<'a> {
    pub fn open(b: &'a [u8]) -> Option<Store<'a>> {
        let list = held(b, u32_at(b, 4)? as usize)?;
        let mut names = HashMap::new();
        leaves(list, |e| {
            let name = line(e);
            names.insert(name, u32_at(e, name.len() + 1)? as usize);
            Some(name.len() + 5)
        });
        Some(Store { b, names })
    }

    /// 里面的一个小文件；老的不写名字前面的那一竖。
    pub fn file(&self, name: &str) -> Option<&'a [u8]> {
        let bar = format!("|{name}");
        let at = self.names.get(bar.as_bytes());
        held(self.b, *at.or_else(|| self.names.get(name.as_bytes()))?)
    }
}

/// 小文件前面有九个字节：占了多少、用了多少。尾巴不全的，有多少算多少。
fn held(b: &[u8], at: usize) -> Option<&[u8]> {
    let used = u32_at(b, at.checked_add(4)?)? as usize;
    let own = b.get(at + 9..)?;
    Some(&own[..used.min(own.len())])
}

/// 树上的每一项按次序过一遍；`each` 说这一项有多长。
pub fn leaves<'a>(tree: &'a [u8], mut each: impl FnMut(&'a [u8]) -> Option<usize>) -> Option<()> {
    if u16_at(tree, 0)? != 0x293B {
        return None;
    }
    let size = usize::from(u16_at(tree, 4)?);
    let page = |n: u16| tree.get(38 + usize::from(n) * size..);
    let mut n = u16_at(tree, 26)?;
    for _ in 1..u16_at(tree, 32)?.min(32) {
        n = u16_at(page(n)?, 4)?;
    }
    for _ in 0..u16_at(tree, 30)? {
        let p = page(n)?;
        let mut own = p.get(8..size.min(p.len()))?;
        for _ in 0..u16_at(p, 2)? {
            own = own.get(each(own)?..)?;
        }
        n = u16_at(p, 6)?;
        if n == 0xFFFF {
            break;
        }
    }
    Some(())
}

/// 解开 LZ77，最多要 `most` 个字节。
pub fn unpack(b: &[u8], most: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(most.min(b.len() * 3));
    let mut at = 0;
    while at < b.len() && out.len() < most {
        let flags = b[at];
        at += 1;
        for i in 0..8 {
            if flags >> i & 1 == 0 {
                let Some(c) = b.get(at) else { return out };
                out.push(*c);
                at += 1;
            } else {
                let Some(v) = u16_at(b, at).map(usize::from) else {
                    return out;
                };
                at += 2;
                let back = (v & 0xFFF) + 1;
                for _ in 0..(v >> 12) + 3 {
                    // 窗口一开始是空的。
                    let c = out.len().checked_sub(back).map_or(0, |i| out[i]);
                    out.push(c);
                }
            }
            if out.len() >= most {
                break;
            }
        }
    }
    out.truncate(most);
    out
}

/// 常用的词单独存一份，正文里写编号。
#[derive(Default)]
pub struct Phrases {
    text: Vec<u8>,
    ends: Vec<usize>,
    /// 4.0 的写法。
    hall: bool,
}

impl Phrases {
    /// `old`：3.0 的，词表自己不压缩。
    pub fn read(s: &Store<'_>, old: bool) -> Phrases {
        let hall = || Phrases::hall(s.file("PhrIndex")?, s.file("PhrImage")?);
        let plain = || Phrases::plain(s.file("Phrases")?, old);
        hall().or_else(plain).unwrap_or_default()
    }

    fn plain(b: &[u8], old: bool) -> Option<Phrases> {
        let n = usize::from(u16_at(b, 0)?);
        let head = if old { 4 } else { 8 };
        let first = 2 * (n + 1);
        let ends = (0..=n).map(|i| Some(usize::from(u16_at(b, head + 2 * i)?).max(first) - first));
        let ends = ends.collect::<Option<Vec<_>>>()?;
        let own = b.get(head + first..)?;
        let text = if old {
            own.to_vec()
        } else {
            unpack(own, u32_at(b, 4)? as usize)
        };
        Some(Phrases {
            text,
            ends,
            hall: false,
        })
    }

    fn hall(index: &[u8], image: &[u8]) -> Option<Phrases> {
        let n = u32_at(index, 4)? as usize;
        let (whole, packed) = (u32_at(index, 12)? as usize, u32_at(index, 16)? as usize);
        let width = u32::from(u16_at(index, 24)? & 15);
        let bits = index.get(28..)?;
        let mut at = 0;
        let mut bit = || {
            let v = bits.get(at / 8)? >> (at % 8) & 1;
            at += 1;
            Some(usize::from(v))
        };
        let mut ends = vec![0];
        for _ in 0..n.min(1 << 20) {
            let mut len = 1;
            while bit()? == 1 {
                len += 1 << width;
            }
            for k in 0..width.clamp(1, 5) {
                len += bit()? << k;
            }
            ends.push(ends.last()? + len);
        }
        let text = if packed == whole {
            image.to_vec()
        } else {
            unpack(image, whole.min(PIECE))
        };
        Some(Phrases {
            text,
            ends,
            hall: true,
        })
    }

    fn one(&self, i: usize) -> &[u8] {
        let ends = self.ends.get(i).zip(self.ends.get(i + 1));
        ends.and_then(|(a, b)| self.text.get(*a..*b)).unwrap_or(&[])
    }

    /// 换回原来的字，一共 `most` 个字节。
    pub fn expand(&self, b: &[u8], most: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(most.min(b.len() * 4));
        let mut at = 0;
        while at < b.len() && out.len() < most {
            let c = usize::from(b[at]);
            let next = usize::from(b.get(at + 1).copied().unwrap_or(0));
            at += 1;
            if !self.hall {
                if c == 0 || c >= 16 {
                    out.push(c as u8);
                    continue;
                }
                at += 1;
                let code = c << 8 | next;
                out.extend(self.one((code - 0x100) / 2));
                if code & 1 == 1 {
                    out.push(b' ');
                }
            } else if c & 1 == 0 {
                out.extend(self.one(c / 2));
            } else if c & 3 == 1 {
                at += 1;
                out.extend(self.one((c + 1) * 64 + next));
            } else if c & 7 == 3 {
                let end = (at + c / 8 + 1).min(b.len());
                out.extend(&b[at..end]);
                at = end;
            } else {
                let fill = if c & 15 == 7 { b' ' } else { 0 };
                out.extend(std::iter::repeat_n(fill, c / 16 + 1));
            }
        }
        out.truncate(most);
        out
    }
}

/// 上下文名字在文件里只留下这样算出来的一个数。
pub fn hash(name: &[u8]) -> u32 {
    let mut h = 0u32;
    for c in name {
        let v = match c {
            b'1'..=b'9' => c - b'0',
            b'0' => 10,
            b'.' => 12,
            b'_' => 13,
            b'A'..=b'Z' => c - b'A' + 17,
            b'a'..=b'z' => c - b'a' + 17,
            // 日文、中文的名字也有：别的字节按它在表里的位置。
            _ => continue,
        };
        h = h.wrapping_mul(43).wrapping_add(u32::from(v));
    }
    h
}
