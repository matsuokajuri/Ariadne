//! Little-endian reads that answer `None` past the end.

fn take<const N: usize>(d: &[u8], at: usize) -> Option<[u8; N]> {
    d.get(at..at.checked_add(N)?)?.try_into().ok()
}

pub(crate) fn u16(d: &[u8], at: usize) -> Option<u16> {
    take(d, at).map(u16::from_le_bytes)
}

pub(crate) fn u32(d: &[u8], at: usize) -> Option<u32> {
    take(d, at).map(u32::from_le_bytes)
}

pub(crate) fn i32(d: &[u8], at: usize) -> Option<i32> {
    take(d, at).map(i32::from_le_bytes)
}

/// The bytes from `at`, at most `len` of them.
pub(crate) fn part(d: &[u8], at: usize, len: usize) -> &[u8] {
    let rest = d.get(at..).unwrap_or(&[]);
    &rest[..len.min(rest.len())]
}

/// UTF-16 up to the first NUL.
pub(crate) fn wide(d: &[u8]) -> String {
    let units = d.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]]));
    char::decode_utf16(units.take_while(|&u| u != 0))
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}
