//! A cursor over a slice. Every read is checked; `None` means the data ended.

/// A GUID as stored (little-endian fields).
pub type Guid = [u8; 16];

/// The bytes not read yet.
#[derive(Clone, Copy)]
pub struct Bytes<'a>(pub &'a [u8]);

impl<'a> Bytes<'a> {
    pub fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(head)
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (head, rest) = self.0.split_first_chunk::<N>()?;
        self.0 = rest;
        Some(*head)
    }

    pub fn u8(&mut self) -> Option<u8> {
        self.array::<1>().map(|b| b[0])
    }

    pub fn u16(&mut self) -> Option<u16> {
        self.array().map(u16::from_le_bytes)
    }

    pub fn u32(&mut self) -> Option<u32> {
        self.array().map(u32::from_le_bytes)
    }

    pub fn u64(&mut self) -> Option<u64> {
        self.array().map(u64::from_le_bytes)
    }

    pub fn guid(&mut self) -> Option<Guid> {
        self.array()
    }
}

/// UTF-16LE text without its closing zeros.
pub fn utf16(b: &[u8]) -> String {
    let units: Vec<u16> = units(b).collect();
    let end = units.iter().rposition(|&u| u != 0).map_or(0, |i| i + 1);
    String::from_utf16_lossy(units.get(..end).unwrap_or_default())
}

pub fn units(b: &[u8]) -> impl Iterator<Item = u16> + '_ {
    b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]]))
}

pub fn words(b: &[u8]) -> impl Iterator<Item = u32> + '_ {
    b.chunks_exact(4)
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
}

/// The GUID written `{hhhhhhhh-hhhh-hhhh-hhhh-hhhhhhhhhhhh}` (braces optional).
pub fn guid_from_text(s: &str) -> Option<Guid> {
    let hex: Vec<u8> = s
        .bytes()
        .filter(|b| !matches!(b, b'{' | b'}' | b'-'))
        .collect();
    if hex.len() != 32 {
        return None;
    }
    let mut g = [0u8; 16];
    // The first three fields are little-endian in the file.
    const PLACE: [usize; 16] = [3, 2, 1, 0, 5, 4, 7, 6, 8, 9, 10, 11, 12, 13, 14, 15];
    for (pair, at) in hex.chunks_exact(2).zip(PLACE) {
        let digit = |b: u8| char::from(b).to_digit(16);
        g[at] = (digit(pair[0])? * 16 + digit(pair[1])?) as u8;
    }
    Some(g)
}
