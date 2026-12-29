//! Husqvarna 的 .hus 里压缩的那几段：照着 pyembroidery（MIT）认得的来解。
//!
//! 和常见的压缩是一家的：先是霍夫曼表，再是原样的字节，或者“往回多远、抄多长”。

struct Bits<'a> {
    b: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn peek(&self, n: u32) -> usize {
        let mut v = 0;
        for i in 0..n as usize {
            let at = self.at + i;
            let bit = self.b.get(at / 8).map_or(0, |b| b >> (7 - at % 8) & 1);
            v = v << 1 | usize::from(bit);
        }
        v
    }

    fn pop(&mut self, n: u32) -> usize {
        let v = self.peek(n);
        self.at += n as usize;
        v
    }

    fn over(&self) -> bool {
        self.at >= self.b.len() * 8
    }

    /// 三位的长度，满了就一位一位往上加。
    fn long(&mut self) -> u8 {
        let mut m = self.pop(3) as u8;
        if m == 7 {
            for _ in 0..13 {
                if self.pop(1) == 0 {
                    break;
                }
                m += 1;
            }
        }
        m
    }
}

/// 一张霍夫曼表。只有一种的，不占位。
#[derive(Default)]
struct Table {
    slots: Vec<u16>,
    lengths: Vec<u8>,
    width: u32,
    only: u16,
}

impl Table {
    fn one(v: usize) -> Table {
        Table {
            only: v as u16,
            ..Table::default()
        }
    }

    fn new(lengths: Vec<u8>, only: u16) -> Table {
        let width = u32::from(lengths.iter().copied().max().unwrap_or(0)).min(16);
        let mut slots = Vec::new();
        for bits in 1..=width {
            for (s, l) in lengths.iter().enumerate() {
                if u32::from(*l) == bits {
                    slots.extend(std::iter::repeat_n(s as u16, 1 << (width - bits)));
                }
            }
        }
        slots.truncate(1 << width);
        Table {
            slots,
            lengths,
            width,
            only,
        }
    }

    fn next(&self, r: &mut Bits) -> usize {
        if self.width == 0 {
            return usize::from(self.only);
        }
        let s = self.slots.get(r.peek(self.width)).copied();
        let s = usize::from(s.unwrap_or(self.only));
        r.at += usize::from(self.lengths.get(s).copied().unwrap_or(0).max(1));
        s
    }
}

fn block(r: &mut Bits) -> (Table, Table) {
    let n = r.pop(5);
    let sizes = if n == 0 {
        Table::one(r.pop(5))
    } else {
        let mut lengths = vec![0; n];
        let mut i = 0;
        while i < n {
            if i == 3 {
                i += r.pop(2);
            }
            let l = r.long();
            if let Some(o) = lengths.get_mut(i) {
                *o = l;
            }
            i += 1;
        }
        Table::new(lengths, 8)
    };
    let n = r.pop(9);
    let letters = if n == 0 {
        Table::one(r.pop(9))
    } else {
        let mut lengths = vec![0; n];
        let mut i = 0;
        while i < n && !r.over() {
            match sizes.next(r) {
                0 => i += 1,
                1 => i += 3 + r.pop(4),
                2 => i += 20 + r.pop(9),
                c => {
                    lengths[i] = (c - 2) as u8;
                    i += 1;
                }
            }
        }
        Table::new(lengths, 0)
    };
    let n = r.pop(5);
    let back = if n == 0 {
        Table::one(r.pop(5))
    } else {
        Table::new((0..n).map(|_| r.long()).collect(), 0)
    };
    (letters, back)
}

/// 解出最多 `size` 个字节。
pub fn expand(b: &[u8], size: usize) -> Vec<u8> {
    let mut r = Bits { b, at: 0 };
    let mut out: Vec<u8> = Vec::new();
    let mut left = 0;
    let mut tables = (Table::default(), Table::default());
    while !r.over() && out.len() < size {
        if left == 0 {
            left = r.pop(16);
            if left == 0 {
                break;
            }
            tables = block(&mut r);
        }
        left -= 1;
        match tables.0.next(&mut r) {
            510 => break,
            s @ 0..=255 => out.push(s as u8),
            s => {
                let k = tables.1.next(&mut r) as u32;
                let far = match k {
                    0 => 1,
                    k => (1 << (k - 1).min(20)) + r.pop((k - 1).min(20)) + 1,
                };
                let Some(from) = out.len().checked_sub(far) else {
                    break;
                };
                for i in 0..s - 253 {
                    out.push(out[from + i]);
                }
            }
        }
    }
    out.truncate(size);
    out
}
