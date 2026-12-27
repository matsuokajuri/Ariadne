//! The character set of a text file: a byte-order mark says it; UTF-16 without one is known
//! by its shape; valid UTF-8 is UTF-8; DOS art (`.nfo`, `.diz`) that is not UTF-8 is code page 437; anything else is guessed among
//! the legacy code pages (`specular_subs::charset`). Bytes that are not text (NULs outside
//! UTF-16, many control characters) are refused as binary.

use std::borrow::Cow;

use encoding_rs::Encoding;

/// Bytes looked at to decide.
pub const SAMPLE: usize = 64 << 10;

/// A character set the readers decode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Charset {
    Utf8,
    Utf16Le,
    Utf16Be,
    Utf32Le,
    Utf32Be,
    /// IBM PC code page 437, with its pictures for control codes (DOS art).
    Cp437,
    /// A legacy code page: Windows-125x, ISO-8859-x, KOI8, Shift_JIS, GBK, Big5, EUC.
    Legacy(&'static Encoding),
}

impl Charset {
    /// The set `encoding_rs` calls `e`.
    pub fn of(e: &'static Encoding) -> Charset {
        if e == encoding_rs::UTF_8 {
            Charset::Utf8
        } else if e == encoding_rs::UTF_16LE {
            Charset::Utf16Le
        } else if e == encoding_rs::UTF_16BE {
            Charset::Utf16Be
        } else {
            Charset::Legacy(e)
        }
    }

    /// The length of this set's own byte-order mark at the start of `b`.
    pub fn mark(self, b: &[u8]) -> usize {
        let mark: &[u8] = match self {
            Charset::Utf8 => b"\xEF\xBB\xBF",
            Charset::Utf16Le => b"\xFF\xFE",
            Charset::Utf16Be => b"\xFE\xFF",
            Charset::Utf32Le => b"\xFF\xFE\0\0",
            Charset::Utf32Be => b"\0\0\xFE\xFF",
            Charset::Cp437 | Charset::Legacy(_) => b"",
        };
        if b.starts_with(mark) { mark.len() } else { 0 }
    }

    /// Its name as the info panel shows it.
    pub fn name(self) -> &'static str {
        match self {
            Charset::Utf8 => "UTF-8",
            Charset::Utf16Le => "UTF-16 LE",
            Charset::Utf16Be => "UTF-16 BE",
            Charset::Utf32Le => "UTF-32 LE",
            Charset::Utf32Be => "UTF-32 BE",
            Charset::Cp437 => "CP437 (DOS)",
            Charset::Legacy(e) => e.name(),
        }
    }

    /// Not ASCII-compatible: line ends cannot be looked for in the bytes.
    pub fn is_wide(self) -> bool {
        use Charset::{Utf16Be, Utf16Le, Utf32Be, Utf32Le};
        matches!(self, Utf16Le | Utf16Be | Utf32Le | Utf32Be)
    }

    /// Decodes `b` (no byte-order mark in it); malformed sequences become U+FFFD.
    pub fn decode(self, b: &[u8]) -> Cow<'_, str> {
        match self {
            Charset::Utf8 => String::from_utf8_lossy(b),
            Charset::Utf16Le => Cow::Owned(
                encoding_rs::UTF_16LE
                    .decode_without_bom_handling(b)
                    .0
                    .into_owned(),
            ),
            Charset::Utf16Be => Cow::Owned(
                encoding_rs::UTF_16BE
                    .decode_without_bom_handling(b)
                    .0
                    .into_owned(),
            ),
            Charset::Utf32Le => Cow::Owned(specular_subs::charset::utf32(b, false)),
            Charset::Utf32Be => Cow::Owned(specular_subs::charset::utf32(b, true)),
            Charset::Cp437 => Cow::Owned(b.iter().map(|&c| cp437(c)).collect()),
            Charset::Legacy(e) => e.decode_without_bom_handling(b).0,
        }
    }
}

/// What [`detect`] found: the character set and the byte-order mark's length.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Detected {
    pub charset: Charset,
    pub bom: usize,
}

/// The characters of code page 437 above 0x7F.
const CP437_HIGH: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐└┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■\u{a0}";
/// The pictures code page 437 shows for the control codes 0x01–0x1F.
const CP437_LOW: &str = "☺☻♥♦♣♠•◘○◙♂♀♪♫☼►◄↕‼¶§▬↨↑↓→←∟↔▲▼";

/// One code page 437 byte. Tab, line feed and carriage return stay themselves; NUL is a
/// space.
pub fn cp437(b: u8) -> char {
    static TABLE: std::sync::LazyLock<[char; 256]> = std::sync::LazyLock::new(|| {
        let mut t = [' '; 256];
        for (i, slot) in t.iter_mut().enumerate() {
            *slot = (i as u8) as char;
        }
        t[0] = ' ';
        for (i, c) in CP437_LOW.chars().enumerate() {
            t[i + 1] = c;
        }
        for &b in b"\t\n\r" {
            t[usize::from(b)] = b as char;
        }
        t[0x7F] = '⌂';
        for (i, c) in CP437_HIGH.chars().enumerate() {
            t[0x80 + i] = c;
        }
        t
    });
    TABLE[usize::from(b)]
}

/// Whether `b` is valid UTF-8 but for a character cut off at its end (a sample's edge).
fn utf8_prefix(b: &[u8]) -> bool {
    match std::str::from_utf8(b) {
        Ok(_) => true,
        Err(e) => e.error_len().is_none() && b.len() - e.valid_up_to() < 4,
    }
}

/// The character set of a file starting with `sample` (its first [`SAMPLE`] bytes or so);
/// `dos` for DOS art (`.nfo`, `.diz`), `hint` a language code for the legacy guess. `None`:
/// the bytes are not text.
pub fn detect(sample: &[u8], dos: bool, hint: Option<&str>) -> Option<Detected> {
    // Before UTF-16: its little-endian mark starts the UTF-32 one.
    if let Some(big) = specular_subs::charset::utf32_mark(sample) {
        let charset = if big {
            Charset::Utf32Be
        } else {
            Charset::Utf32Le
        };
        return Some(Detected { charset, bom: 4 });
    }
    if let Some((enc, bom)) = Encoding::for_bom(sample) {
        let charset = if enc == encoding_rs::UTF_16LE {
            Charset::Utf16Le
        } else if enc == encoding_rs::UTF_16BE {
            Charset::Utf16Be
        } else {
            Charset::Utf8
        };
        return Some(Detected { charset, bom });
    }
    if let Some(e) = specular_subs::charset::utf16_unmarked(sample) {
        let charset = Charset::of(e);
        return Some(Detected { charset, bom: 0 });
    }
    if sample.contains(&0) {
        return None;
    }
    let controls = sample
        .iter()
        .filter(|&&b| specular_subs::charset::is_stray(b))
        .count();
    if !dos && controls * 20 > sample.len().max(1) {
        return None;
    }
    let charset = if utf8_prefix(sample) {
        Charset::Utf8
    } else if dos {
        Charset::Cp437
    } else {
        // Cut the sample at a line end so the guess does not see half a character.
        let cut = sample
            .iter()
            .rposition(|&b| b == b'\n')
            .map_or(sample.len(), |i| i + 1);
        let e = specular_subs::charset::detect(&sample[..cut], hint);
        Charset::of(e)
    };
    Some(Detected { charset, bom: 0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_page_437() {
        assert_eq!(CP437_HIGH.chars().count(), 128);
        assert_eq!(CP437_LOW.chars().count(), 31);
        assert_eq!(cp437(0xC9), '╔');
        assert_eq!(cp437(0xDB), '█');
        assert_eq!(cp437(0x01), '☺');
        assert_eq!(cp437(b'A'), 'A');
        assert_eq!(Charset::Cp437.decode(b"\xB0\xB1\xB2 ok\r\n"), "░▒▓ ok\r\n");
    }

    #[test]
    fn detects() {
        let d = |b: &[u8], dos| detect(b, dos, None).map(|d| (d.charset, d.bom));
        assert_eq!(d(b"\xEF\xBB\xBFhi", false), Some((Charset::Utf8, 3)));
        assert_eq!(d(b"\xFF\xFEh\0i\0", false), Some((Charset::Utf16Le, 2)));
        assert_eq!(
            d("h\0e\0l\0l\0o\0".as_bytes(), false),
            Some((Charset::Utf16Le, 0))
        );
        assert_eq!(
            d("\0h\0e\0l\0l\0o".as_bytes(), false),
            Some((Charset::Utf16Be, 0))
        );
        // UTF-16 in other scripts, as Windows programs save it without saying so.
        for text in [
            "第一章　离别\r\n\r\n　　他说：“我们走吧。”\r\n",
            "没有换行的一行字，只有标点。",
            "你好世界\r\n",
            "吾輩は猫である。名前はまだ無い。\r\nどこで生れたかとんと見当がつかぬ。\r\n",
            "죽는 날까지 하늘을 우러러 한 점 부끄럼이 없기를\r\n",
            "Все счастливые семьи похожи друг на друга.\r\n",
            "כל המשפחות המאושרות דומות זו לזו\r\n",
            "Bush hid the facts",
        ] {
            let le: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
            let be: Vec<u8> = text.encode_utf16().flat_map(u16::to_be_bytes).collect();
            assert_eq!(d(&le, false), Some((Charset::Utf16Le, 0)), "{text}");
            assert_eq!(d(&be, false), Some((Charset::Utf16Be, 0)), "{text}");
            assert_eq!(d(text.as_bytes(), false), Some((Charset::Utf8, 0)));
            let (gbk, _, lossy) = encoding_rs::GB18030.encode(text);
            let utf16 = [Some(Charset::Utf16Le), Some(Charset::Utf16Be)];
            assert!(lossy || !utf16.contains(&d(&gbk, false).map(|d| d.0)));
            let (sjis, _, lossy) = encoding_rs::SHIFT_JIS.encode(text);
            assert!(lossy || !utf16.contains(&d(&sjis, false).map(|d| d.0)));
        }
        // 16-bit samples, strings with NULs between them and executables are not text.
        let ramp = |from: u16, step: u16| -> Vec<u8> {
            (0..4000u16)
                .flat_map(|i| (from + i % 900 * step).to_le_bytes())
                .collect()
        };
        for (from, step) in [(0, 1), (0x410, 1), (20_000, 7), (30_000, 1), (0x3000, 1)] {
            assert_eq!(d(&ramp(from, step), false), None, "{from}");
        }
        assert_eq!(
            d(b"PATH=/bin\0HOME=/root\0USER=me\0TERM=xterm\0", false),
            None
        );
        assert_eq!(
            d("plain ascii\n".as_bytes(), false),
            Some((Charset::Utf8, 0))
        );
        assert_eq!(
            d(b"\xFF\xFE\0\0h\0\0\0", false),
            Some((Charset::Utf32Le, 4))
        );
        assert_eq!(
            d(b"\0\0\xFE\xFF\0\0\0h", false),
            Some((Charset::Utf32Be, 4))
        );
        assert_eq!(Charset::Utf32Be.decode(b"\0\0\x4E\x2D\0\x01\xF6\0"), "中😀");
        // A sample cut inside a character is still UTF-8.
        assert_eq!(d(&"שלום".as_bytes()[..7], false), Some((Charset::Utf8, 0)));
        assert_eq!(d(b"\xC9\xCD\xBB art", true), Some((Charset::Cp437, 0)));
        assert_eq!(
            d(b"caf\xE9 cr\xE8me br\xFBl\xE9e et \xE0 la carte\n", false),
            Some((Charset::Legacy(encoding_rs::WINDOWS_1252), 0))
        );
        // Binary data.
        assert_eq!(d(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR", false), None);
        assert_eq!(d(&[1, 2, 3, 4, 5, 6, 7, b'a'], false), None);
    }
}
