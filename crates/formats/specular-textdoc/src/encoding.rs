//! The character set of a text file: a byte-order mark says it; UTF-16 without one is known
//! by its shape; UTF-8 is UTF-8, a few damaged bytes or not; DOS art (`.nfo`, `.diz`) that is
//! not UTF-8 is code page 437; anything else is guessed among the legacy code pages
//! (`specular_subs::charset`). Bytes that are not text (NULs outside UTF-16, many control
//! characters) are refused as binary.
//!
//! Some files hold more than one set: logs that several programs write to, documents put
//! together from others. A [`Reading`] decodes line by line, each in the set it is in.

use std::borrow::Cow;
use std::sync::OnceLock;

use encoding_rs::Encoding;

/// Bytes looked at to decide.
pub const SAMPLE: usize = 64 << 10;
/// Fewer bytes beyond ASCII than this in the first [`SAMPLE`] say too little; more are looked
/// for in the rest of the file.
const ENOUGH: usize = 64;

/// Has the last word on a guessed legacy set: given the guess and the bytes, says which it is.
pub type Second = fn(&'static Encoding, &[u8]) -> &'static Encoding;

/// The [`Second`] that agrees.
pub fn as_guessed(e: &'static Encoding, _: &[u8]) -> &'static Encoding {
    e
}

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

/// The bytes of the file `raw` to decide by: its start, and when that is (nearly) all ASCII,
/// as logs and tables are that get to names much later, the first lines that are not.
pub fn sample(raw: &[u8]) -> Cow<'_, [u8]> {
    let head = &raw[..raw.len().min(SAMPLE)];
    let far = |b: &[u8]| b.iter().filter(|b| !b.is_ascii()).count();
    if raw.len() == head.len() || head.contains(&0) || far(head) >= ENOUGH {
        return Cow::Borrowed(head);
    }
    // From the start of the line that is cut.
    let cut = head.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
    let mut all = head[..cut].to_vec();
    let end = all.len() + SAMPLE;
    each_line(
        raw,
        cut,
        |l| !l.is_ascii(),
        |l| {
            // Of a long line, what is around its first characters.
            let at = l.iter().position(|b| !b.is_ascii()).unwrap_or(0);
            all.extend_from_slice(&l[at..l.len().min(at + SAMPLE / 4)]);
            all.push(b'\n');
            all.len() < end
        },
    );
    if all.len() == cut {
        return Cow::Borrowed(head);
    }
    Cow::Owned(all)
}

/// Gives the lines of `raw[from..]` that are `wanted` to `f`, until it says no. Whole blocks
/// without any are passed over quickly.
fn each_line(
    raw: &[u8],
    from: usize,
    wanted: impl Fn(&[u8]) -> bool,
    mut f: impl FnMut(&[u8]) -> bool,
) {
    let mut at = from;
    while at < raw.len() {
        let mut end = raw.len().min(at + SAMPLE);
        if end < raw.len() {
            end = crate::scan::find(raw, end, b'\n').map_or(raw.len(), |i| i + 1);
        }
        let block = &raw[at..end];
        if wanted(block) {
            for l in block.split(|&b| b == b'\n').filter(|l| wanted(l)) {
                if !f(l) {
                    return;
                }
            }
        }
        at = end;
    }
}

/// How the lines of a file are read. Most are in one set. When that was found out, not said,
/// a line that cannot be in it is read in another: one of a legacy set in a file of UTF-8, or
/// the other way round.
#[derive(Debug)]
pub struct Reading {
    pub charset: Charset,
    /// Nobody said which set it is.
    guessed: bool,
    second: Second,
    /// The legacy set of the lines that are not UTF-8, once asked for.
    odd: OnceLock<Option<&'static Encoding>>,
}

impl Reading {
    pub fn new(charset: Charset, guessed: bool, second: Second) -> Reading {
        Reading {
            charset,
            guessed,
            second,
            odd: OnceLock::new(),
        }
    }

    /// The set of a line made of `parts`, one of `file`.
    pub fn of(&self, parts: &[&[u8]], file: &[u8]) -> Charset {
        use specular_subs::charset::{legacy, mostly_utf8, surely_utf8};
        if !self.guessed || parts.iter().all(|p| p.is_ascii()) {
            return self.charset;
        }
        let line = || match parts {
            [one] => Cow::Borrowed(*one),
            _ => Cow::Owned(parts.join(&b'\t')),
        };
        match self.charset {
            Charset::Utf8 => {
                if parts.iter().all(|p| std::str::from_utf8(p).is_ok()) || mostly_utf8(&line()) {
                    return Charset::Utf8;
                }
                let odd = self.odd.get_or_init(|| {
                    let mut all = Vec::new();
                    let bad = |l: &[u8]| std::str::from_utf8(l).is_err();
                    each_line(file, 0, bad, |l| {
                        if !mostly_utf8(l) {
                            all.extend_from_slice(&l[..l.len().min(SAMPLE)]);
                            all.push(b'\n');
                        }
                        all.len() < SAMPLE
                    });
                    legacy(&all).map(|e| (self.second)(e, &all))
                });
                odd.map_or(Charset::Utf8, Charset::of)
            }
            Charset::Legacy(_) if surely_utf8(&line()) => Charset::Utf8,
            c => c,
        }
    }

    /// `line`, one of `file`, decoded.
    pub fn text<'a>(&self, line: &'a [u8], file: &[u8]) -> Cow<'a, str> {
        self.of(&[line], file).decode(line)
    }

    /// Any part of `file` decoded, line by line where that matters.
    pub fn whole<'a>(&self, part: &'a [u8], file: &[u8]) -> Cow<'a, str> {
        let one = match self.charset {
            Charset::Utf8 => std::str::from_utf8(part).is_ok(),
            Charset::Legacy(_) => false,
            _ => true,
        };
        if one || !self.guessed {
            return self.charset.decode(part);
        }
        let mut all = String::with_capacity(part.len() * 3 / 2);
        for l in part.split_inclusive(|&b| b == b'\n') {
            all.push_str(&self.text(l, file));
        }
        Cow::Owned(all)
    }
}

/// Whether all there is beyond ASCII are the signs of measurements and prices (`°C`, `µL`,
/// `£3.50`, `±0.5`), each by itself among ASCII: too few for a guess, which would take each
/// and its neighbour for a Chinese character. The Western and the Cyrillic Windows sets have
/// them at the same places.
fn only_signs(b: &[u8]) -> bool {
    let at = |i: Option<usize>| i.and_then(|i| b.get(i)).copied().unwrap_or(b' ');
    let mut any = false;
    for (i, &c) in b.iter().enumerate().filter(|(_, c)| !c.is_ascii()) {
        let (before, after) = (at(i.checked_sub(1)), at(Some(i + 1)));
        let ends = !after.is_ascii_alphanumeric();
        let ok = match c {
            // ° º
            0xB0 | 0xBA => {
                (matches!(after, b'C' | b'F' | b'K') && !at(Some(i + 2)).is_ascii_alphanumeric())
                    || ends && !before.is_ascii_alphabetic()
            }
            // µ
            0xB5 => matches!(
                after,
                b'g' | b'l'
                    | b'L'
                    | b'm'
                    | b's'
                    | b'A'
                    | b'V'
                    | b'F'
                    | b'W'
                    | b'M'
                    | b'N'
                    | b'J'
                    | b'S'
                    | b'H'
                    | b'P'
                    | b' '
                    | b'/'
            ),
            // £ ¥ €
            0xA3 | 0xA5 | 0x80 => {
                after.is_ascii_digit()
                    || before.is_ascii_digit()
                    || ends && !before.is_ascii_alphanumeric()
            }
            // ± × ÷
            0xB1 | 0xD7 | 0xF7 => after.is_ascii_digit() || after == b' ' || after == b'/',
            // ² ³ ¹
            0xB2 | 0xB3 | 0xB9 => ends && before.is_ascii_alphanumeric(),
            // © ® §
            0xA9 | 0xAE | 0xA7 => ends || after.is_ascii_digit(),
            // ¼ ½ ¾
            0xBC..=0xBE => ends,
            _ => false,
        };
        if !ok || !before.is_ascii() || !after.is_ascii() {
            return false;
        }
        any = true;
    }
    any
}

/// Zeros in a row that are a block never written rather than part of the text.
const BLOCK: usize = 16;

/// The character set of a file by its [`sample`]; `dos` for DOS art (`.nfo`, `.diz`), `hint`
/// a language code for the legacy guess. `None`: the bytes are not text.
pub fn detect(sample: &[u8], dos: bool, hint: Option<&str>) -> Option<Detected> {
    detect_with(sample, dos, hint, as_guessed)
}

/// [`detect`], where `second` has the last word on a legacy set.
pub fn detect_with(
    sample: &[u8],
    dos: bool,
    hint: Option<&str>,
    second: Second,
) -> Option<Detected> {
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
    // A few zeros in a text (a line a device cut short), or many after it (a log a power cut
    // left unfinished), do not make it binary.
    let end = sample.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
    let (sample, padded) = (&sample[..end], end < sample.len());
    // Blocks of zeros between lines are the same power cuts, with the log going on after them.
    let blocks = sample.split(|&b| b != 0).map(<[u8]>::len);
    let blocks: usize = blocks.filter(|&n| n >= BLOCK).sum();
    let head = sample.iter().position(|&b| b == b'\n' || b == 0);
    let blocks = match head {
        Some(i) if sample[i] == b'\n' => blocks,
        _ => 0,
    };
    let zeros = sample.iter().filter(|&&b| b == 0).count() - blocks;
    if zeros + blocks > 0 || padded {
        let plain = |b: &u8| *b == 0 || !specular_subs::charset::is_stray(*b);
        if zeros > (sample.len() / 200).max(1)
            || !sample.contains(&b'\n')
            || !sample.iter().all(plain)
        {
            return None;
        }
    }
    let controls = sample
        .iter()
        .filter(|&&b| b != 0 && specular_subs::charset::is_stray(b))
        .count();
    if !dos && controls * 20 > sample.len().max(1) {
        return None;
    }
    let charset = if utf8_prefix(sample) {
        Charset::Utf8
    } else if dos {
        Charset::Cp437
    } else if specular_subs::charset::mostly_utf8(sample) {
        Charset::Utf8
    } else {
        // Cut the sample at a line end so the guess does not see half a character.
        let cut = sample
            .iter()
            .rposition(|&b| b == b'\n')
            .map_or(sample.len(), |i| i + 1);
        // The lines in UTF-8 apart: the file is what most of it is.
        let (mut utf8, mut old) = (0, Vec::new());
        for l in sample[..cut].split_inclusive(|&b| b == b'\n') {
            if specular_subs::charset::surely_utf8(l) {
                utf8 += l.len();
            } else if !l.is_ascii() {
                old.extend_from_slice(l);
            }
        }
        if utf8 > old.len() {
            Charset::Utf8
        } else if only_signs(&old) {
            Charset::Legacy(encoding_rs::WINDOWS_1252)
        } else {
            let e = specular_subs::charset::detect(&old, hint);
            Charset::of(second(e, &old))
        }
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

    fn gbk(s: &str) -> Vec<u8> {
        encoding_rs::GBK.encode(s).0.into_owned()
    }

    #[test]
    fn names_far_down_count_too() {
        let ascii = "2024-01-01 10:00:00 INFO started\n".repeat(3000);
        let late = "2024-01-01 10:00:01 错误：连接超时，正在重试\n".repeat(20);
        let found = |b: &[u8]| detect(&sample(b), false, None).map(|d| d.charset);
        let mut b = ascii.clone().into_bytes();
        assert!(b.len() > SAMPLE);
        assert_eq!(found(&b), Some(Charset::Utf8));
        b.extend(gbk(&late));
        assert_eq!(found(&b), Some(Charset::Legacy(encoding_rs::GBK)));
        let mut b = ascii.into_bytes();
        b.extend(late.bytes());
        assert_eq!(found(&b), Some(Charset::Utf8));
    }

    #[test]
    fn signs_of_measurements() {
        let found = |b: &[u8]| detect(b, false, None).map(|d| d.charset);
        let west = Some(Charset::Legacy(encoding_rs::WINDOWS_1252));
        for b in [
            &b"Time,Temp (\xB0C)\n1,20.5\n"[..],
            b"Vol (\xB5L),x\n1,2\n",
            b"item,price\ntea,\xA33.50\n",
            b"angle\n90\xB0\n45\xB0\n",
            b"area,m\xB2\n3,\xB10.5\n",
        ] {
            assert_eq!(found(b), west, "{b:x?}");
        }
        let b = gbk("温度\n二十度\n");
        assert_ne!(found(&b), west);
    }

    #[test]
    fn a_file_in_two_sets() {
        let a = "第一个程序写的：服务已经启动\n";
        let b = "第二个程序写的：连接超时，正在重试\n";
        for (utf8, old) in [(5, 2), (2, 5)] {
            let mut file = Vec::new();
            for _ in 0..utf8 {
                file.extend(a.bytes());
            }
            for _ in 0..old {
                file.extend(gbk(b));
            }
            let d = detect(&sample(&file), false, None).unwrap();
            let gb = Charset::Legacy(encoding_rs::GBK);
            assert_eq!(d.charset, if utf8 > old { Charset::Utf8 } else { gb });
            let r = Reading::new(d.charset, true, as_guessed);
            assert_eq!(r.whole(&file, &file), a.repeat(utf8) + &b.repeat(old));
            // What the user said holds for all of it.
            let r = Reading::new(gb, false, as_guessed);
            assert!(!r.whole(&file, &file).contains(a));
        }
        // A bad byte harms one character (of three bytes), on whatever line it is.
        let mut file = a.repeat(9).into_bytes();
        file.extend(b"plain w\xf4rds\n");
        file[40] = 0xFF;
        let r = Reading::new(Charset::Utf8, true, as_guessed);
        let s = r.whole(&file, &file);
        assert!(s.ends_with("plain w\u{fffd}rds\n"), "{s}");
        assert_eq!(s.matches('\u{fffd}').count(), 4, "{s}");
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

    fn name(b: &[u8]) -> Option<Charset> {
        detect(b, false, None).map(|d| d.charset)
    }

    #[test]
    fn a_few_signs_are_western() {
        let west = Some(Charset::Legacy(encoding_rs::WINDOWS_1252));
        assert_eq!(name(b"Time,Temp (\xB0C),Vol (\xB5L)\n1,2,3\n"), west);
        assert_eq!(name(b"item,price\nbook,\xA33.50\n"), west);
    }

    #[test]
    fn stray_zeros_are_still_text() {
        assert_eq!(name(b"a,b\n1\0,2\n"), Some(Charset::Utf8));
        let mut log = b"one line\n".to_vec();
        log.resize(3000, 0);
        assert_eq!(name(&log), Some(Charset::Utf8));
        // The log goes on after the block that was never written.
        log.extend(b"another line\nand one more\n");
        assert_eq!(name(&log), Some(Charset::Utf8));
        let mut tar = b"file.txt".to_vec();
        tar.resize(512, 0);
        tar.extend(b"its text\n");
        assert_eq!(name(&tar), None);
        assert_eq!(name(b"RIFF\0\0\0\0"), None);
        assert_eq!(name(b"a\0\n\0\x01\x02\0\0b\0"), None);
    }
}
