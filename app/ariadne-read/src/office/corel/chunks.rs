//! CorelDRAW 文件的外壳：一层套一层的 RIFF 块，有的整层压缩，新的把内容放在旁边的文件里。

use std::io::Read as _;

use super::super::xml::Package;

/// 最多套多少层。
const DEEPEST: usize = 128;
/// 解开的压缩内容一共最多多少。
const MOST: usize = 1 << 30;

/// 从头往后读数。长短随版本变的那几种，按 `v` 读。
#[derive(Clone)]
pub struct Bytes<'a> {
    pub b: &'a [u8],
    pub at: usize,
    pub v: u16,
}

impl<'a> Bytes<'a> {
    pub fn new(b: &'a [u8], v: u16) -> Bytes<'a> {
        Bytes { b, at: 0, v }
    }

    pub fn left(&self) -> usize {
        self.b.len().saturating_sub(self.at)
    }

    pub fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let got = self.b.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(got)
    }

    pub fn skip(&mut self, n: usize) -> Option<()> {
        self.take(n).map(|_| ())
    }

    fn all<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    pub fn u8(&mut self) -> Option<u8> {
        self.all::<1>().map(|b| b[0])
    }

    pub fn u16(&mut self) -> Option<u16> {
        self.all().map(u16::from_le_bytes)
    }

    pub fn i16(&mut self) -> Option<i16> {
        self.all().map(i16::from_le_bytes)
    }

    pub fn u32(&mut self) -> Option<u32> {
        self.all().map(u32::from_le_bytes)
    }

    pub fn i32(&mut self) -> Option<i32> {
        self.all().map(i32::from_le_bytes)
    }

    pub fn f64(&mut self) -> Option<f64> {
        let v = self.all().map(f64::from_le_bytes)?;
        Some(if v.is_finite() { v } else { 0.0 })
    }

    /// 四个字节的定点数，小数占一半。
    pub fn fixed(&mut self) -> Option<f64> {
        Some(f64::from(self.i32()?) / 65536.0)
    }

    /// 早先的版本数都短一半。
    pub fn short(&self) -> bool {
        self.v < 600
    }

    /// 编号、个数。
    pub fn word(&mut self) -> Option<u32> {
        if self.short() {
            self.u16().map(u32::from)
        } else {
            self.u32()
        }
    }

    pub fn int(&mut self) -> Option<i32> {
        if self.short() {
            self.i16().map(i32::from)
        } else {
            self.i32()
        }
    }

    /// 长度，英寸。
    pub fn coord(&mut self) -> Option<f64> {
        let per = if self.short() { 1000.0 } else { 254_000.0 };
        Some(f64::from(self.int()?) / per)
    }

    /// 角度，弧度。
    pub fn angle(&mut self) -> Option<f64> {
        let half = if self.short() { 1800.0 } else { 180e6 };
        Some(f64::from(self.int()?) / half * std::f64::consts::PI)
    }

    /// 双精度写的长度，英寸。
    pub fn fine(&mut self) -> Option<f64> {
        Some(self.f64()? / 254_000.0)
    }

    pub fn four(&mut self) -> Option<[u8; 4]> {
        self.all()
    }
}

/// 有一层层块的文件。
pub struct Held {
    pub main: Vec<u8>,
    /// 放在旁边的内容，按编号。
    aside: Vec<Vec<u8>>,
}

impl Held {
    /// `None`：不是 CorelDRAW 文件。
    pub fn open(b: &[u8]) -> Option<Held> {
        if b.starts_with(b"RIFF") {
            let kind = b.get(8..11)?;
            let ours = kind.eq_ignore_ascii_case(b"CDR") || kind.eq_ignore_ascii_case(b"CMX");
            return ours.then(|| Held {
                main: b.to_vec(),
                aside: Vec::new(),
            });
        }
        if !b.starts_with(b"PK") {
            return None;
        }
        let pkg = Package::open(b.to_vec())?;
        let old = pkg.read("content/riffData.cdr");
        let main = old.or_else(|| pkg.read("content/root.dat"))?;
        let names = pkg.text("content/dataFileList.dat").unwrap_or_default();
        let mut spent = 0;
        let aside = (names.lines().map(str::trim).filter(|n| !n.is_empty()))
            .map(|n| {
                let got = pkg.read(&format!("content/data/{n}")).unwrap_or_default();
                spent += got.len();
                if spent < MOST { got } else { Vec::new() }
            })
            .collect();
        Some(Held { main, aside })
    }

    /// 前面第 9 到 12 个字节：哪种文件、哪个版本。
    pub fn kind(&self) -> Option<[u8; 4]> {
        self.main.get(8..12)?.try_into().ok()
    }
}

/// 碰到的东西。
pub trait Visit {
    /// 开始一层。返回 `false` 就不进去了。
    fn enter(&mut self, kind: [u8; 4]) -> bool;
    fn leave(&mut self, kind: [u8; 4]);
    fn chunk(&mut self, kind: [u8; 4], body: &[u8]);
    fn version(&self) -> u16;
}

pub struct Walk<'a> {
    held: &'a Held,
    spent: usize,
}

impl<'a> Walk<'a> {
    pub fn new(held: &'a Held) -> Walk<'a> {
        Walk { held, spent: 0 }
    }

    pub fn run(&mut self, to: &mut dyn Visit) {
        let held = self.held;
        self.level(&held.main, &[], 0, to);
    }

    fn level(&mut self, b: &[u8], lengths: &[u32], deep: usize, to: &mut dyn Visit) {
        let mut at = 0;
        if deep > DEEPEST {
            return;
        }
        loop {
            // 块和块之间可能垫着零。
            while b.get(at) == Some(&0) {
                at += 1;
            }
            let Some(head) = b.get(at..at + 8) else {
                return;
            };
            let kind = [head[0], head[1], head[2], head[3]];
            let mut len = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
            // 压缩了的一层里，这儿写的是第几个长度。
            if let Some(real) = lengths.get(len) {
                len = *real as usize;
            }
            at += 8;
            let end = at.saturating_add(len).min(b.len());
            let body = &b[at..end];
            at = end;
            if &kind == b"LIST" || &kind == b"RIFF" {
                self.list(body, lengths, deep, to);
            } else {
                self.record(kind, body, to);
            }
        }
    }

    fn list(&mut self, body: &[u8], lengths: &[u32], deep: usize, to: &mut dyn Visit) {
        let Some((kind, inside)) = body.split_first_chunk::<4>() else {
            return;
        };
        if kind == b"cmpr" {
            if lengths.is_empty()
                && let Some((data, lengths)) = self.unpack(inside)
            {
                self.level(&data, &lengths, deep + 1, to);
            }
            return;
        }
        if kind == b"stlt" && to.version() >= 700 {
            to.chunk(*kind, inside);
            return;
        }
        if kind == b"sytr" || !to.enter(*kind) {
            return;
        }
        self.level(inside, lengths, deep + 1, to);
        to.leave(*kind);
    }

    /// 压缩了的一层：先是内容，后是每一块有多长。
    fn unpack(&mut self, b: &[u8]) -> Option<(Vec<u8>, Vec<u32>)> {
        // 这里的 `b` 从 `cmpr` 后面算起。
        let packed = u32::from_le_bytes(b.get(..4)?.try_into().ok()?) as usize;
        if b.get(16..20)? != b"CPng" {
            return None;
        }
        let data = b.get(24..)?;
        let (first, second) = data.split_at_checked(packed).unwrap_or((data, &[]));
        let inside = self.inflate(first)?;
        let lengths = self.inflate(second).unwrap_or_default();
        let lengths = lengths
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| u32::from_le_bytes(*c))
            .collect();
        Some((inside, lengths))
    }

    fn inflate(&mut self, b: &[u8]) -> Option<Vec<u8>> {
        let room = MOST.checked_sub(self.spent)?;
        let mut out = Vec::new();
        // 坏在半路的，前面解出来的照样能用。
        let _ = flate2::read::ZlibDecoder::new(b)
            .take(room as u64)
            .read_to_end(&mut out);
        self.spent += out.len();
        Some(out)
    }

    fn record(&self, kind: [u8; 4], body: &[u8], to: &mut dyn Visit) {
        let real = if to.version() >= 1600 && body.len() == 16 {
            self.redirect(body)
        } else {
            Some(body)
        };
        if let Some(body) = real {
            to.chunk(kind, body);
        }
    }

    /// 块里只写着：在旁边第几份内容的哪儿，多长。
    fn redirect<'b>(&'b self, body: &'b [u8]) -> Option<&'b [u8]> {
        let mut r = Bytes::new(body, 1600);
        let (n, len) = (r.u32()?, r.u32()? as usize);
        // 几个字节的，直接跟在后面。
        if n == u32::MAX {
            return body.get(8..8 + len.min(8));
        }
        let at = r.u32()? as usize;
        let all = self.held.aside.get(n as usize)?;
        all.get(at..at.checked_add(len)?)
    }
}
