//! Text: bytes in the database's code page (Jet 3), UTF-16 that may be compressed (Jet 4 and
//! later).

use encoding_rs as enc;
use encoding_rs::Encoding;

/// The encoding of a Windows code page; Western European for the ones that are not known.
pub(crate) fn encoding(code_page: u16) -> &'static Encoding {
    match code_page {
        874 => enc::WINDOWS_874,
        932 => enc::SHIFT_JIS,
        936 => enc::GBK,
        949 => enc::EUC_KR,
        950 => enc::BIG5,
        1250 => enc::WINDOWS_1250,
        1251 => enc::WINDOWS_1251,
        1253 => enc::WINDOWS_1253,
        1254 => enc::WINDOWS_1254,
        1255 => enc::WINDOWS_1255,
        1256 => enc::WINDOWS_1256,
        1257 => enc::WINDOWS_1257,
        1258 => enc::WINDOWS_1258,
        10000 => enc::MACINTOSH,
        _ => enc::WINDOWS_1252,
    }
}

/// Whether `stored` is the text `s`. Jet 3 stores it in the code page of the computer, which is
/// not known here.
pub(crate) fn is_stored(stored: &[u8], s: &str, jet3: bool) -> bool {
    if !jet3 {
        let units = s.encode_utf16().flat_map(u16::to_le_bytes);
        return units.eq(stored.iter().copied());
    }
    let pages = [
        874, 932, 936, 949, 950, 1250, 1251, 1252, 1253, 1254, 1255, 1256, 1257, 1258,
    ];
    pages.into_iter().any(|p| {
        let (bytes, _, lost) = encoding(p).encode(s);
        !lost && *bytes == *stored
    })
}

/// Text as names and properties store it: in the code page `jet3`, or plain UTF-16.
pub(crate) fn plain(bytes: &[u8], jet3: Option<&'static Encoding>) -> String {
    match jet3 {
        Some(e) => e.decode_without_bom_handling(bytes).0.into_owned(),
        None => {
            let units = bytes.as_chunks::<2>().0;
            let units = units.iter().map(|c| u16::from_le_bytes(*c));
            char::decode_utf16(units)
                .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
                .collect()
        }
    }
}

/// Text as fields store it: from Jet 4 on, `FF FE` starts compressed text.
pub(crate) fn field(bytes: &[u8], jet3: Option<&'static Encoding>) -> String {
    match bytes.strip_prefix(&[0xFF, 0xFE]) {
        Some(b) if jet3.is_none() => expand(b),
        _ => plain(bytes, jet3),
    }
}

/// Runs of characters below U+0100 as single bytes, and runs of UTF-16; a zero byte ends a run.
fn expand(mut b: &[u8]) -> String {
    let mut units = Vec::with_capacity(b.len());
    let mut single = true;
    while let [first, rest @ ..] = b {
        b = rest;
        if *first == 0 {
            single = !single;
        } else if single {
            units.push(u16::from(*first));
        } else if let [second, rest @ ..] = b {
            units.push(u16::from_le_bytes([*first, *second]));
            b = rest;
        }
    }
    String::from_utf16_lossy(&units)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields() {
        assert_eq!(field(b"\xFF\xFEcaf\xE9", None), "caf\u{e9}");
        assert_eq!(field(b"a\0b\0", None), "ab");
        assert_eq!(
            field(b"\xFF\xFEab\0\x2D\x4E\x87\x65\0c", None),
            "ab\u{4e2d}\u{6587}c"
        );
        assert_eq!(field(b"\xFF\xFE", None), "");
        assert_eq!(field(b"\xCF\xF0", Some(encoding(1251))), "\u{41f}\u{440}");
        // `FF FE` is nothing special in Jet 3, and a lone surrogate does not lose the rest.
        assert_eq!(field(b"\xFF\xFE", Some(encoding(1252))), "\u{ff}\u{fe}");
        assert_eq!(field(b"a\0\0\xD8b\0", None), "a\u{fffd}b");
    }
}
