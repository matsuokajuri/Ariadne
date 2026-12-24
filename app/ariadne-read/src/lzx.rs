//! LZX 解压：CHM 里的正文用它压缩。
//!
//! 一条压缩流分成 32 KB 一帧，每隔几帧从头来过，前后互不相干，所以能一段一段分开解。

/// 一帧解开以后多大。
pub const FRAME: usize = 0x8000;

/// 从高位往低位读，两个字节一组。
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    hold: u64,
    left: u32,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Self {
        Bits {
            data,
            at: 0,
            hold: 0,
            left: 0,
        }
    }

    /// 至少备下 `n`（≤32）位；读过头的当作 0。
    fn need(&mut self, n: u32) {
        while self.left < n {
            let b = |i: usize| u64::from(self.data.get(i).copied().unwrap_or(0));
            self.hold = self.hold << 16 | b(self.at + 1) << 8 | b(self.at);
            self.at += 2;
            self.left += 16;
        }
    }

    fn peek(&mut self, n: u32) -> u32 {
        self.need(n);
        (self.hold >> (self.left - n)) as u32 & ((1u64 << n) - 1) as u32
    }

    fn take(&mut self, n: u32) -> u32 {
        let v = self.peek(n);
        self.left -= n;
        v
    }

    /// 数据已经用完了还在读。
    fn over(&self) -> bool {
        self.at.saturating_sub(self.left as usize / 8) > self.data.len() + 2
    }

    /// 跳到下一个双字节的开头，改按字节读。
    fn align(&mut self) {
        if self.left.is_multiple_of(16) {
            // 正好在开头时也要跳过一组。
            self.need(16);
            self.left -= 16;
        }
        self.at -= (self.left / 16) as usize * 2;
        (self.hold, self.left) = (0, 0);
    }

    fn raw(&mut self, n: usize) -> Option<&'a [u8]> {
        let b = self.data.get(self.at..self.at + n)?;
        self.at += n;
        Some(b)
    }
}

const FAST: u32 = 10;

/// 一张哈夫曼表；长度全是 0 的表也合法，只要不去用它。
#[derive(Default)]
struct Tree {
    /// 开头 10 位直接查：字符 << 4 | 长度，0 是要往下慢慢找。
    fast: Vec<u16>,
    first: [u32; 17],
    count: [u32; 17],
    from: [u32; 17],
    symbols: Vec<u16>,
}

impl Tree {
    fn new(lens: &[u8]) -> Option<Tree> {
        let mut t = Tree {
            fast: vec![0; 1 << FAST],
            ..Tree::default()
        };
        for &l in lens.iter().filter(|l| **l > 0) {
            t.count[usize::from(l)] += 1;
        }
        let (mut code, mut total) = (0, 0);
        for l in 1..=16 {
            code = (code + t.count[l - 1]) << 1;
            if code + t.count[l] > 1 << l {
                return None;
            }
            (t.first[l], t.from[l]) = (code, total);
            total += t.count[l];
        }
        t.symbols = vec![0; total as usize];
        let mut next = [0; 17];
        for (s, &l) in lens.iter().enumerate().filter(|(_, l)| **l > 0) {
            let (l, s) = (usize::from(l), s as u16);
            let n = next[l];
            next[l] += 1;
            t.symbols[(t.from[l] + n) as usize] = s;
            if l as u32 <= FAST {
                let shift = FAST - l as u32;
                let at = ((t.first[l] + n) << shift) as usize;
                t.fast[at..at + (1 << shift)].fill(s << 4 | l as u16);
            }
        }
        Some(t)
    }

    fn read(&self, b: &mut Bits) -> Option<usize> {
        let v = b.peek(16);
        let f = *self.fast.get((v >> (16 - FAST)) as usize)?;
        if f != 0 {
            b.left -= u32::from(f & 15);
            return Some(usize::from(f >> 4));
        }
        for l in FAST as usize + 1..=16 {
            let n = (v >> (16 - l)).wrapping_sub(self.first[l]);
            if n < self.count[l] {
                b.left -= l as u32;
                return Some(usize::from(self.symbols[(self.from[l] + n) as usize]));
            }
        }
        None
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Verbatim,
    Aligned,
    Raw,
}

/// 从一个重来点开始解。
pub struct Decoder {
    /// 最近三次重复的距离。
    recent: [usize; 3],
    main_lens: Vec<u8>,
    long_lens: [u8; 249],
    main: Tree,
    long: Tree,
    aligned: Tree,
    kind: Kind,
    left: usize,
    /// 不压缩的一块长度是单数，后面垫了一个字节。
    padded: bool,
    started: bool,
    /// 程序代码里 CALL 的地址改成了绝对的；这是当时写的文件大小。
    calls: i64,
}

impl Decoder {
    /// `window`：窗口多大，2 的 15 到 21 次方。
    pub fn new(window: usize) -> Option<Decoder> {
        let slots = match window {
            0x8000 => 30,
            0x1_0000 => 32,
            0x2_0000 => 34,
            0x4_0000 => 36,
            0x8_0000 => 38,
            0x10_0000 => 42,
            0x20_0000 => 50,
            _ => return None,
        };
        Some(Decoder {
            recent: [1; 3],
            main_lens: vec![0; 256 + slots * 8],
            long_lens: [0; 249],
            main: Tree::default(),
            long: Tree::default(),
            aligned: Tree::default(),
            kind: Kind::Raw,
            left: 0,
            padded: false,
            started: false,
            calls: 0,
        })
    }

    /// 解一帧，接在 `out` 后面。`out` 从这个重来点开始攒，也就是窗口。
    pub fn frame(&mut self, data: &[u8], size: usize, out: &mut Vec<u8>) -> Option<()> {
        let b = &mut Bits::new(data);
        let from = out.len();
        let end = from + size;
        if self.left == 0 {
            // 每一帧都从双字节的开头起，垫的那个字节已经算在上一帧里了。
            self.padded = false;
        }
        if !self.started {
            self.started = true;
            if b.take(1) == 1 {
                self.calls = i64::from(b.take(16) << 16 | b.take(16));
            }
        }
        while out.len() < end {
            if self.left == 0 {
                self.block(b)?;
            }
            let n = self.left.min(end - out.len());
            if self.kind == Kind::Raw {
                out.extend_from_slice(b.raw(n)?);
                self.left -= n;
            } else {
                let to = out.len() + n;
                self.run(b, to, out)?;
                self.left = self.left.checked_sub(out.len() - (to - n))?;
            }
            if b.over() {
                return None;
            }
        }
        (out.len() == end).then_some(())?;
        if self.calls != 0 && size > 10 {
            restore_calls(&mut out[from..], from as i64, self.calls);
        }
        Some(())
    }

    fn block(&mut self, b: &mut Bits) -> Option<()> {
        if self.padded {
            b.raw(1)?;
            self.padded = false;
        }
        let kind = b.take(3);
        self.left = (b.take(16) << 8 | b.take(8)) as usize;
        if self.left == 0 {
            return None;
        }
        self.kind = match kind {
            1 => Kind::Verbatim,
            2 => Kind::Aligned,
            3 => Kind::Raw,
            _ => return None,
        };
        if self.kind == Kind::Raw {
            b.align();
            for r in &mut self.recent {
                *r = u32::from_le_bytes(b.raw(4)?.try_into().ok()?) as usize;
            }
            self.padded = !self.left.is_multiple_of(2);
            return Some(());
        }
        if self.kind == Kind::Aligned {
            let lens: [u8; 8] = std::array::from_fn(|_| b.take(3) as u8);
            self.aligned = Tree::new(&lens)?;
        }
        let (low, high) = self.main_lens.split_at_mut(256);
        lengths(b, low)?;
        lengths(b, high)?;
        lengths(b, &mut self.long_lens)?;
        self.main = Tree::new(&self.main_lens)?;
        self.long = Tree::new(&self.long_lens)?;
        Some(())
    }

    /// 解到 `end` 为止。
    fn run(&mut self, b: &mut Bits, end: usize, out: &mut Vec<u8>) -> Option<()> {
        while out.len() < end {
            let s = self.main.read(b)?;
            let Some(s) = s.checked_sub(256) else {
                out.push(s as u8);
                continue;
            };
            let (mut long, slot) = (s & 7, s >> 3);
            if long == 7 {
                long += self.long.read(b)?;
            }
            let long = long + 2;
            let back = match slot {
                0 => self.recent[0],
                1 | 2 => {
                    self.recent.swap(0, slot);
                    self.recent[0]
                }
                _ => {
                    // 每两格多一位，到 17 位为止。
                    let extra = (slot as u32 / 2 - 1).min(17);
                    let base = if slot < 36 {
                        (2 + slot % 2) << extra
                    } else {
                        (slot - 34) << 17
                    };
                    let more = if self.kind == Kind::Aligned && extra >= 3 {
                        (b.take(extra - 3) << 3) as usize + self.aligned.read(b)?
                    } else {
                        b.take(extra) as usize
                    };
                    let back = base + more - 2;
                    self.recent = [back, self.recent[0], self.recent[1]];
                    back
                }
            };
            let from = out.len().checked_sub(back).filter(|_| back > 0)?;
            if out.len() + long > end || b.over() {
                return None;
            }
            if back >= long {
                out.extend_from_within(from..from + long);
            } else {
                for i in from..from + long {
                    out.push(out[i]);
                }
            }
        }
        Some(())
    }
}

/// 读一组长度，写的是和上一块相差多少。
fn lengths(b: &mut Bits, lens: &mut [u8]) -> Option<()> {
    let pre: [u8; 20] = std::array::from_fn(|_| b.take(4) as u8);
    let pre = Tree::new(&pre)?;
    let less = |old: u8, d: usize| ((17 + usize::from(old) - d) % 17) as u8;
    let mut i = 0;
    while i < lens.len() {
        let (n, v) = match pre.read(b)? {
            17 => (4 + b.take(4) as usize, 0),
            18 => (20 + b.take(5) as usize, 0),
            19 => {
                let n = 4 + b.take(1) as usize;
                let d = pre.read(b).filter(|d| *d < 17)?;
                (n, less(lens[i], d))
            }
            d => (1, less(lens[i], d)),
        };
        lens.get_mut(i..i + n)?.fill(v);
        i += n;
        if b.over() {
            return None;
        }
    }
    Some(())
}

/// 把 CALL 的绝对地址改回相对的。
fn restore_calls(d: &mut [u8], from: i64, size: i64) {
    let mut i = 0;
    while i + 10 < d.len() {
        if d[i] != 0xE8 {
            i += 1;
            continue;
        }
        let here = from + i as i64;
        let to = i64::from(i32::from_le_bytes([d[i + 1], d[i + 2], d[i + 3], d[i + 4]]));
        if to >= -here && to < size {
            let v = if to >= 0 { to - here } else { to + size };
            d[i + 1..i + 5].copy_from_slice(&(v as i32).to_le_bytes());
        }
        i += 5;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 把 0 和 1 拼成双字节一组的数据。
    fn pack(bits: &str) -> Vec<u8> {
        let mut v: Vec<u8> = bits.bytes().filter(|c| *c != b' ').collect();
        while !v.len().is_multiple_of(16) {
            v.push(b'0');
        }
        v.chunks(16)
            .flat_map(|c| {
                c.iter()
                    .fold(0u16, |n, b| n << 1 | u16::from(*b == b'1'))
                    .to_le_bytes()
            })
            .collect()
    }

    #[test]
    fn raw_blocks_and_padding() {
        // 不带地址改写；一块 3 个字节的原样数据，补齐，再来一块 2 个字节的。
        let mut d = pack("0 011 0000000000000000 00000011");
        d.extend([1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0]);
        d.extend(b"abc\0");
        d.extend(pack("011 0000000000000000 00000010 00000"));
        d.extend([1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0]);
        d.extend(b"de");
        let mut out = Vec::new();
        Decoder::new(0x8000)
            .unwrap()
            .frame(&d, 5, &mut out)
            .unwrap();
        assert_eq!(out, b"abcde");
    }

    #[test]
    fn matches_repeat_what_came_before() {
        // 前表里只有“0”“17”“18”和“差 16（长度 1）”；主表里 'a' 和“距离照旧、长 2+4”各占一位。
        let pre = |used: &[(usize, u8)]| -> String {
            (0..20)
                .map(|i| used.iter().find(|u| u.0 == i).map_or(0, |u| u.1))
                .map(|l| format!("{l:04b}"))
                .collect()
        };
        // 差 16 → 新长度 1；18 → 20 到 51 个 0；17 → 4 到 19 个 0；0 → 一个 0。
        let three = pre(&[(0, 2), (16, 2), (17, 2), (18, 2)]);
        let (one, few, many) = ("01", "10", "11");
        let mut bits = String::from("0 001 0000000000000000 00000111 ");
        // 前 256 个：97 个 0（51+46），一个 1，158 个 0（51×3+5）。
        bits += &three;
        bits += &format!("{many}11111 {many}11010 {one} {many}11111 {many}11111 {many}11111");
        bits += &format!("{few}0001");
        // 后 240 个：第 5 个（长度 2+4，距离照旧）是 1。
        bits += &three;
        bits += &format!("{few}0000 {one} {many}11111 {many}11111 {many}11111 {many}11111");
        bits += &format!("{many}01011");
        // 长度表全空。
        bits += &three;
        bits += &format!("{many}11111 {many}11111 {many}11111 {many}11111 {many}11001 ");
        // 一个 a，再重复 6 个。
        bits += "0 1";
        let mut out = Vec::new();
        Decoder::new(0x8000)
            .unwrap()
            .frame(&pack(&bits), 7, &mut out)
            .unwrap();
        assert_eq!(out, b"aaaaaaa");
    }

    #[test]
    fn damaged_data_is_refused() {
        for seed in 0..400u32 {
            let mut x = seed.wrapping_mul(2_654_435_761) | 1;
            let d: Vec<u8> = (0..600)
                .map(|_| {
                    x ^= x << 13;
                    x ^= x >> 17;
                    x ^= x << 5;
                    x as u8
                })
                .collect();
            let mut out = Vec::new();
            let _ = Decoder::new(0x1_0000).unwrap().frame(&d, FRAME, &mut out);
            assert!(out.len() <= FRAME);
        }
        assert!(Decoder::new(12345).is_none());
    }
}
