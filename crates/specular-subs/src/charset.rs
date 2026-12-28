//! The character set of a subtitle file: a byte-order mark says it (UTF-8, UTF-16 LE/BE);
//! UTF-16 without one is known by its shape; UTF-8, whole or with a few damaged bytes, is
//! UTF-8; anything else is guessed among the legacy code pages subtitles are still shared in
//! (Windows-125x, ISO-8859-x, KOI8-R, code page 866, Shift_JIS, GBK, Big5, EUC-KR), of which
//! a few damaged bytes do not rule out one either.
//!
//! The guess scores each decoding by how plausible its words are: words whose letters are
//! all in one script, and the share of that script's most common letters. A language hint
//! (the file name's `.he` or the interface language) breaks near ties.

use encoding_rs::Encoding;

/// The character sets a user can force, in menu order.
pub const CHOICES: &[&Encoding] = &[
    encoding_rs::UTF_8,
    encoding_rs::UTF_16LE,
    encoding_rs::WINDOWS_1252,
    encoding_rs::WINDOWS_1250,
    encoding_rs::WINDOWS_1251,
    encoding_rs::KOI8_R,
    encoding_rs::IBM866,
    encoding_rs::WINDOWS_1253,
    encoding_rs::WINDOWS_1254,
    encoding_rs::WINDOWS_1255,
    encoding_rs::WINDOWS_1256,
    encoding_rs::WINDOWS_1257,
    encoding_rs::WINDOWS_874,
    encoding_rs::WINDOWS_1258,
    encoding_rs::SHIFT_JIS,
    encoding_rs::EUC_JP,
    encoding_rs::GBK,
    encoding_rs::BIG5,
    encoding_rs::EUC_KR,
];

/// Single-byte candidates for detection.
const SINGLE: &[&Encoding] = &[
    encoding_rs::WINDOWS_1252,
    encoding_rs::WINDOWS_1250,
    encoding_rs::WINDOWS_1251,
    encoding_rs::KOI8_R,
    encoding_rs::IBM866,
    encoding_rs::WINDOWS_1253,
    encoding_rs::WINDOWS_1254,
    encoding_rs::WINDOWS_1255,
    encoding_rs::WINDOWS_1256,
    encoding_rs::WINDOWS_1257,
    encoding_rs::WINDOWS_874,
];

const MULTI: &[&Encoding] = &[
    encoding_rs::SHIFT_JIS,
    encoding_rs::EUC_JP,
    encoding_rs::GBK,
    encoding_rs::BIG5,
    encoding_rs::EUC_KR,
];

/// Whether `bytes` start with UTF-32's byte-order mark; `true` for big-endian. To be asked
/// before UTF-16, whose little-endian mark is the first half of this one.
pub fn utf32_mark(bytes: &[u8]) -> Option<bool> {
    match bytes.get(..4)? {
        [0, 0, 0xFE, 0xFF] => Some(true),
        [0xFF, 0xFE, 0, 0] => Some(false),
        _ => None,
    }
}

/// UTF-32 without its mark; what is not a character becomes U+FFFD.
pub fn utf32(bytes: &[u8], big: bool) -> String {
    let (all, _) = bytes.as_chunks::<4>();
    all.iter()
        .map(|c| {
            let v = if big {
                u32::from_be_bytes(*c)
            } else {
                u32::from_le_bytes(*c)
            };
            char::from_u32(v).unwrap_or('\u{fffd}')
        })
        .collect()
}

/// Decodes `bytes` (a BOM is removed). `force` overrides detection.
pub fn decode(
    bytes: &[u8],
    force: Option<&'static Encoding>,
    hint: Option<&str>,
) -> (String, &'static Encoding) {
    if let (Some(big), None) = (utf32_mark(bytes), force) {
        return (utf32(&bytes[4..], big), encoding_rs::UTF_8);
    }
    if let Some((enc, bom)) = Encoding::for_bom(bytes) {
        let enc = force.unwrap_or(enc);
        let body = if force.is_none() {
            &bytes[bom..]
        } else {
            bytes
        };
        let (s, _) = enc.decode_without_bom_handling(body);
        return (s.trim_start_matches('\u{feff}').to_owned(), enc);
    }
    let enc = force.unwrap_or_else(|| detect(bytes, hint));
    let (s, _) = enc.decode_without_bom_handling(bytes);
    (s.into_owned(), enc)
}

/// Guesses the character set of text without a BOM.
pub fn detect(bytes: &[u8], hint: Option<&str>) -> &'static Encoding {
    if let Some(e) = utf16_unmarked(bytes) {
        return e;
    }
    if mostly_utf8(bytes) {
        return encoding_rs::UTF_8;
    }
    let telling = telling(bytes);
    let bytes = &*telling;
    if reads_as_thai(bytes) {
        return encoding_rs::WINDOWS_874;
    }
    // Multi-byte sets: (hardly) any errors, and most non-ASCII characters are CJK or
    // kana/hangul.
    let mut best_multi: Option<(&'static Encoding, f64)> = None;
    for &e in MULTI {
        let (s, had_errors) = e.decode_without_bom_handling(bytes);
        let errors = if had_errors {
            s.chars().filter(|&c| c == '\u{fffd}').count()
        } else {
            0
        };
        let (mut cjk, mut other, mut kana, mut hangul) = (0usize, 0usize, 0usize, 0usize);
        let mut narrow = 0usize;
        for c in s.chars().filter(|c| !c.is_ascii() && *c != '\u{fffd}') {
            if matches!(c as u32, 0x2010..=0x2026 | 0x3000..=0x303F | 0xFF00..=0xFFEF) {
                // Quotes, dashes, full-width punctuation and forms: neutral.
                narrow += usize::from(matches!(c, '\u{ff61}'..='\u{ff9f}'));
                continue;
            }
            match script(c) {
                Script::Han => cjk += 1,
                Script::Kana => kana += 1,
                Script::Hangul => hangul += 1,
                _ => other += 1,
            }
        }
        // GBK and EUC-KR text keeps to their core sets (both bytes 0xA1 and up); Japanese
        // read as them lands in the rarely used extensions.
        if (e == encoding_rs::GBK || e == encoding_rs::EUC_KR) && core_share(bytes) < 0.9 {
            continue;
        }
        let total = cjk + kana + hangul + other;
        if total == 0 {
            continue;
        }
        let good = cjk + kana + hangul;
        // Accented letters among ASCII ones can look like characters of these sets; but those
        // seldom stand alone, one by one.
        if total >= 3 && !in_company(&s) {
            continue;
        }
        if errors > 0 && (errors * 20 > good || !everyday(e, bytes, kana, good)) {
            continue;
        }
        let mut score = (good as f64 - errors as f64) / total as f64;
        // A Chinese sentence read as Shift_JIS is mostly half-width katakana.
        score -= 0.3 * narrow as f64 / (total + narrow) as f64;
        // Japanese has kana throughout, Korean is nearly all hangul.
        if (e == encoding_rs::SHIFT_JIS || e == encoding_rs::EUC_JP) && kana * 10 >= good {
            score += 0.2;
        } else if e == encoding_rs::EUC_JP && kana == 0 {
            // Labels in Chinese read just as well as this; and it is rare outside Unix.
            score -= 0.05;
        }
        if e == encoding_rs::EUC_KR {
            if hangul * 10 < good * 8 {
                continue;
            }
            score += 0.2;
        }
        // Either of the Chinese sets reads the other's bytes without an error, but as rare
        // characters.
        if e == encoding_rs::GBK || e == encoding_rs::BIG5 {
            score -= 0.1 * (1.0 - common_share(e, bytes));
        }
        if e == encoding_rs::GBK && hint.is_some_and(|h| h.starts_with("zh")) {
            score += 0.05;
        }
        if score > 0.9 && best_multi.is_none_or(|(_, b)| score > b) {
            best_multi = Some((e, score));
        }
    }
    if let Some((e, _)) = best_multi {
        return e;
    }
    single(bytes, hint).0
}

/// Whether this is Thai: nearly every byte is where Thai has it (the vowels and tones written
/// over and under a letter after one, the vowels written before a letter before one), and
/// there are as many vowels as Thai has. Two bytes of a Chinese or Korean character seldom
/// manage that for long.
fn reads_as_thai(b: &[u8]) -> bool {
    let letter = |b: Option<&u8>| matches!(b, Some(0xA1 | 0xA2 | 0xA4 | 0xA6..=0xCE));
    let over = |b: Option<&u8>| matches!(b, Some(0xD1 | 0xD4..=0xD9 | 0xE7..=0xED));
    let (mut all, mut odd, mut vowels) = (0usize, 0usize, 0usize);
    for (i, &c) in b.iter().enumerate().filter(|(_, c)| !c.is_ascii()) {
        all += 1;
        let (before, after) = (i.checked_sub(1).and_then(|i| b.get(i)), b.get(i + 1));
        // The second byte of many a character in Big5 is one of these.
        if matches!(after, Some(b'@'..=b'Z' | b']'..=b'z' | b'|' | b'~') | Some(b'[')) {
            odd += 1;
            continue;
        }
        vowels += usize::from(matches!(c, 0xD0..=0xDA | 0xE0..=0xE4 | 0xE7..=0xED));
        let fits = match c {
            0x85 | 0x91..=0x97 => true,
            // Hardly ever written, or no characters at all.
            0..=0xA0 | 0xA3 | 0xA5 | 0xCF | 0xDA..=0xDF | 0xE5 | 0xEE | 0xEF | 0xFA.. => false,
            // Figures stand by themselves.
            0xF0..=0xF9 => before.is_none_or(|b| matches!(b, 0..=0x7F | 0xF0..=0xF9)),
            0xE0..=0xE4 => letter(after),
            _ => !over(Some(&c)) || letter(before) || over(before),
        };
        odd += usize::from(!fits);
    }
    let plain = || common_share(encoding_rs::GBK, b) >= 1.0;
    all >= 24 && odd * 40 <= all && vowels * 10 >= all * 3 && (all >= 64 || !plain())
}

/// The most plausible single-byte set, and how plausible it is./// The most plausible single-byte set, and how plausible it is.
fn single(bytes: &[u8], hint: Option<&str>) -> (&'static Encoding, f64) {
    let hinted = hint.and_then(lang_encoding);
    let mut best = (encoding_rs::WINDOWS_1252, f64::MIN);
    for &e in SINGLE {
        let (s, _) = e.decode_without_bom_handling(bytes);
        let mut score = plausibility(&s);
        if Some(e) == hinted {
            score += 0.15;
        }
        if score > best.1 {
            best = (e, score);
        }
    }
    best
}

/// Has the last word on a guess, for the program may know where files come from: given the
/// guess and the bytes, says which set it is.
pub type Judge = fn(&'static Encoding, &[u8]) -> &'static Encoding;

static JUDGE: std::sync::OnceLock<Judge> = std::sync::OnceLock::new();

/// Sets the [`Judge`] of [`names`]; the first one stays.
pub fn use_judge(j: Judge) {
    let _ = JUDGE.set(j);
}

/// The set of the names and labels in a file that does not say it: few and short, so that
/// there is little to guess by. ASCII and UTF-8 are UTF-8.
pub fn names(bytes: &[u8]) -> &'static Encoding {
    if std::str::from_utf8(bytes).is_ok() {
        return encoding_rs::UTF_8;
    }
    let guess = detect(bytes, None);
    JUDGE.get().map_or(guess, |j| j(guess, bytes))
}

/// A name in a file that does not say its set, see [`names`].
pub fn name(bytes: &[u8]) -> String {
    let (s, _) = names(bytes).decode_without_bom_handling(bytes);
    s.into_owned()
}

/// Whether `e` is one of the sets of East Asia.
pub fn is_multibyte(e: &'static Encoding) -> bool {
    MULTI.contains(&e)
}

/// The legacy set `bytes`, some lines of a file in UTF-8, are written in; `None` when they
/// are too few to say, or more likely just damaged.
pub fn legacy(bytes: &[u8]) -> Option<&'static Encoding> {
    if bytes.iter().filter(|b| !b.is_ascii()).count() < 4 {
        return None;
    }
    let e = detect(bytes, None);
    let sure = MULTI.contains(&e) || e != encoding_rs::UTF_8 && single(bytes, None).1 > 0.5;
    sure.then_some(e)
}

/// What there is to guess by in a long text: lines beyond ASCII, up to a quarter of a
/// megabyte of them.
fn telling(b: &[u8]) -> std::borrow::Cow<'_, [u8]> {
    const MOST: usize = 256 << 10;
    if b.len() <= MOST {
        return b.into();
    }
    let mut all = Vec::new();
    for l in b.split_inclusive(|&b| b == b'\n').filter(|l| !l.is_ascii()) {
        all.extend_from_slice(&l[..l.len().min(MOST)]);
        if all.len() >= MOST {
            break;
        }
    }
    all.into()
}

/// How much of `b` speaks for UTF-8, and how many pieces of it are no UTF-8 at all. Two
/// bytes of a legacy set are often a character of UTF-8 by chance, three hardly ever.
fn utf8_signs(b: &[u8]) -> (usize, usize) {
    let (mut signs, mut bad) = (0, 0);
    for c in b.utf8_chunks() {
        let more = c.valid().chars().filter(|c| !c.is_ascii());
        signs += more.map(|c| c.len_utf8() * 2 - 3).sum::<usize>();
        bad += usize::from(!c.invalid().is_empty());
    }
    (signs, bad)
}

/// Whether `b` is UTF-8, perhaps with some of it damaged: a byte lost or changed, a cut
/// somewhere in a character.
pub fn mostly_utf8(b: &[u8]) -> bool {
    std::str::from_utf8(b).is_ok() || {
        let (signs, bad) = utf8_signs(b);
        signs >= bad * 5 && signs >= 6
    }
}

/// Whether `b` is UTF-8 and surely nothing else: whole, with enough characters beyond ASCII
/// in it that they cannot be there by chance.
pub fn surely_utf8(b: &[u8]) -> bool {
    !b.is_ascii() && std::str::from_utf8(b).is_ok() && utf8_signs(b).0 >= 6
}

/// Whether some of the characters beyond ASCII are next to one another.
fn in_company(s: &str) -> bool {
    let mut before = false;
    s.chars().any(|c| {
        let far = !c.is_ascii();
        std::mem::replace(&mut before, far) && far
    })
}

/// Whether the characters are those everyday text in the set `e` is made of (`kana` and
/// `good` count them): asked for when some bytes are none of its characters.
fn everyday(e: &'static Encoding, bytes: &[u8], kana: usize, good: usize) -> bool {
    if e == encoding_rs::SHIFT_JIS || e == encoding_rs::EUC_JP {
        return kana * 5 >= good;
    }
    common_share(e, bytes) >= 0.85
}

/// The share of the characters (punctuation aside) in the rows of the common ones.
fn common_share(e: &'static Encoding, bytes: &[u8]) -> f64 {
    let rows = if e == encoding_rs::GBK {
        0xB0..=0xD7
    } else if e == encoding_rs::BIG5 {
        0xA4..=0xC6
    } else {
        0xB0..=0xC8
    };
    let (mut common, mut all) = (0usize, 0usize);
    let mut b = bytes.iter().copied();
    while let Some(lead) = b.next() {
        // Full-width punctuation is in all of them.
        if lead >= 0x81 && b.next().is_some() && !(0xA1..=0xA3).contains(&lead) {
            all += 1;
            common += usize::from(rows.contains(&lead));
        }
    }
    if all == 0 {
        1.0
    } else {
        common as f64 / all as f64
    }
}

/// The share of two-byte pairs whose bytes are both 0xA1 or more.
fn core_share(bytes: &[u8]) -> f64 {
    let (mut core, mut all) = (0usize, 0usize);
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] < 0x80 {
            i += 1;
            continue;
        }
        let next = bytes.get(i + 1).copied().unwrap_or(0);
        all += 1;
        if bytes[i] >= 0xA1 && next >= 0xA1 {
            core += 1;
        }
        i += 2;
    }
    if all == 0 {
        1.0
    } else {
        core as f64 / all as f64
    }
}

/// A control code that text has no use for: layout (tab, line ends, form feed), backspace,
/// escape (terminal colours in logs) and DOS's end-of-file mark are not.
pub fn is_stray(b: u8) -> bool {
    b < 0x20 && !matches!(b, b'\t' | b'\n' | b'\r' | 0x0C | 0x08 | 0x1B | 0x1A)
}

/// UTF-16 without a byte-order mark, in any script. Text in every other character set has
/// neither NULs nor stray control codes; UTF-16 has them as halves of its line ends, spaces
/// and CJK punctuation. Read in the right order such a file is all letters and marks of
/// living scripts, with some spaces, line ends or stops among them, which 16-bit data is not.
pub fn utf16_unmarked(bytes: &[u8]) -> Option<&'static Encoding> {
    let b = &bytes[..bytes.len().min(64 << 10)];
    if b.len() < 4 || !b.iter().any(|&b| is_stray(b)) {
        return None;
    }
    let little = utf16_likeness(b, u16::from_le_bytes);
    let big = utf16_likeness(b, u16::from_be_bytes);
    match (little, big) {
        (None, None) => None,
        (l, b) if l >= b => Some(encoding_rs::UTF_16LE),
        _ => Some(encoding_rs::UTF_16BE),
    }
}

/// How much `b` is like UTF-16 text in this byte order; `None`: it is not.
fn utf16_likeness(b: &[u8], order: fn([u8; 2]) -> u16) -> Option<usize> {
    let (units, _) = b.as_chunks::<2>();
    // Half a surrogate pair may be cut off at the end.
    let mut all = 0usize;
    let (mut marks, mut ascii, mut near, mut east, mut other, mut stray) = (0, 0, 0, 0, 0, 0);
    let mut chars = char::decode_utf16(units.iter().map(|u| order(*u))).peekable();
    while let Some(c) = chars.next() {
        let Ok(c) = c else {
            if chars.peek().is_none() && all > 0 {
                break;
            }
            return None;
        };
        all += 1;
        match u32::from(c) {
            0x0A | 0x0D | 0x20 | 0x3000..=0x3002 | 0x300C..=0x300F => marks += 1,
            0xFF01 | 0xFF0C | 0xFF1A | 0xFF1B | 0xFF1F => marks += 1,
            0x09 | 0x0C | 0x2000..=0x2BFF | 0xF900..=0xFAFF | 0xFEFF => {}
            0x1F000..=0x1FFFF => {}
            0x00..=0x1F | 0x7F..=0x9F => stray += 1,
            0xFFF0..=0xFFFF => return None,
            0x21..=0x7E => ascii += 1,
            0xA0..=0x1FFF if c.is_alphanumeric() => near += 1,
            0xA0..=0xBF => {}
            0x3003..=0x30FF | 0x4E00..=0x9FFF | 0xAC00..=0xD7A3 | 0xFF00..=0xFFEF => east += 1,
            _ => other += 1,
        }
    }
    let text = other * 8 <= all
        && stray * 50 <= all
        && (marks + ascii) * 100 >= all
        && marks + ascii > 0
        // An alphabet's words have spaces between them.
        && (near * 4 <= all || marks * 25 >= all);
    // Two ASCII letters together are a CJK character, so strings with NULs between them can
    // look like Chinese; but few of their bytes are NULs.
    let read = std::str::from_utf8(&b[..b.len().saturating_sub(3)]).is_err()
        || east * 2 <= all
        || marks > 0 && b.iter().filter(|&&b| is_stray(b)).count() * 8 >= b.len();
    (text && read).then_some((all - other - stray) + 4 * (marks + ascii))
}

/// The legacy code page usual for a language code.
fn lang_encoding(lang: &str) -> Option<&'static Encoding> {
    let l = lang.split(['-', '_']).next()?.to_ascii_lowercase();
    Some(match l.as_str() {
        "he" | "heb" | "iw" => encoding_rs::WINDOWS_1255,
        "ar" | "ara" | "fa" | "fas" | "per" | "ur" => encoding_rs::WINDOWS_1256,
        "ru" | "rus" | "uk" | "ukr" | "bg" | "bul" | "sr" | "be" | "mk" => {
            encoding_rs::WINDOWS_1251
        }
        "el" | "ell" | "gre" => encoding_rs::WINDOWS_1253,
        "tr" | "tur" => encoding_rs::WINDOWS_1254,
        "pl" | "pol" | "cs" | "cze" | "ces" | "sk" | "hu" | "hun" | "ro" | "hr" | "sl" => {
            encoding_rs::WINDOWS_1250
        }
        "lt" | "lv" | "et" => encoding_rs::WINDOWS_1257,
        "th" | "tha" => encoding_rs::WINDOWS_874,
        _ => encoding_rs::WINDOWS_1252,
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
enum Script {
    Latin,
    Greek,
    Cyrillic,
    Hebrew,
    Arabic,
    Thai,
    Han,
    Kana,
    Hangul,
    /// Punctuation, symbols, controls.
    Other,
}

fn script(c: char) -> Script {
    let u = c as u32;
    if c.is_ascii_alphabetic() {
        return Script::Latin;
    }
    match u {
        0xC0..=0x24F if c.is_alphabetic() => Script::Latin,
        0x370..=0x3FF => Script::Greek,
        0x400..=0x52F => Script::Cyrillic,
        0x5D0..=0x5EA => Script::Hebrew,
        0x620..=0x64A | 0x66E..=0x6D3 | 0x6FA..=0x6FF => Script::Arabic,
        0xE01..=0xE5B => Script::Thai,
        0x3040..=0x30FF => Script::Kana,
        0x4E00..=0x9FFF | 0x3400..=0x4DBF => Script::Han,
        0xAC00..=0xD7AF | 0x1100..=0x11FF => Script::Hangul,
        _ => Script::Other,
    }
}

/// Letter frequencies (percent) of each script's main language, for the profile match.
fn profile(s: Script) -> &'static [(char, f64)] {
    match s {
        Script::Hebrew => &[
            ('י', 11.1),
            ('ו', 10.4),
            ('ה', 8.7),
            ('ל', 7.3),
            ('א', 6.3),
            ('מ', 6.1),
            ('ר', 5.6),
            ('ת', 5.3),
            ('ב', 4.7),
            ('ש', 4.4),
            ('נ', 4.2),
            ('כ', 3.0),
            ('ע', 3.0),
            ('ד', 2.6),
            ('ח', 2.4),
            ('ק', 2.2),
            ('ם', 2.0),
            ('פ', 1.8),
            ('ן', 1.5),
            ('ג', 1.2),
            ('ז', 1.0),
            ('ס', 1.0),
            ('ט', 0.9),
            ('צ', 0.8),
        ],
        Script::Arabic => &[
            ('ا', 16.0),
            ('ل', 11.0),
            ('ي', 8.0),
            ('م', 6.0),
            ('و', 6.0),
            ('ن', 6.0),
            ('ر', 4.5),
            ('ه', 4.0),
            ('ت', 4.0),
            ('ب', 3.6),
            ('ة', 3.0),
            ('ع', 3.0),
            ('ك', 2.7),
            ('د', 2.6),
            ('ف', 2.6),
            ('ق', 2.3),
            ('س', 2.0),
            ('أ', 2.0),
            ('ح', 1.8),
            ('ج', 1.4),
            ('ى', 1.2),
            ('إ', 1.0),
            ('ش', 1.0),
            ('ص', 0.8),
            ('خ', 0.8),
            ('ذ', 0.7),
            ('ط', 0.6),
            ('ز', 0.5),
            ('ث', 0.5),
            ('ض', 0.4),
            ('غ', 0.4),
        ],
        Script::Cyrillic => &[
            ('о', 11.0),
            ('е', 8.5),
            ('а', 8.0),
            ('и', 7.4),
            ('н', 6.7),
            ('т', 6.3),
            ('с', 5.5),
            ('р', 4.7),
            ('в', 4.5),
            ('л', 4.4),
            ('к', 3.5),
            ('м', 3.2),
            ('д', 3.0),
            ('п', 2.8),
            ('у', 2.6),
            ('я', 2.0),
            ('ы', 1.9),
            ('ь', 1.7),
            ('г', 1.7),
            ('з', 1.6),
            ('б', 1.6),
            ('ч', 1.4),
            ('й', 1.2),
            ('х', 1.0),
            ('ж', 0.9),
            ('ш', 0.7),
            ('ю', 0.6),
            ('ц', 0.5),
            ('щ', 0.4),
            ('э', 0.3),
            ('ф', 0.3),
            ('і', 0.5),
            ('ї', 0.2),
            ('є', 0.2),
        ],
        Script::Greek => &[
            ('α', 11.0),
            ('ο', 9.5),
            ('ι', 8.6),
            ('ε', 8.0),
            ('τ', 8.0),
            ('σ', 7.5),
            ('ν', 6.5),
            ('η', 5.0),
            ('ρ', 4.5),
            ('υ', 4.0),
            ('π', 4.0),
            ('κ', 4.0),
            ('μ', 3.5),
            ('λ', 2.8),
            ('ω', 2.0),
            ('γ', 1.8),
            ('δ', 1.7),
            ('θ', 1.3),
            ('χ', 1.2),
            ('φ', 0.8),
            ('β', 0.7),
            ('ξ', 0.4),
            ('ζ', 0.4),
            ('ψ', 0.2),
        ],
        _ => &[],
    }
}

/// A letter folded for the profile: lower case, Greek accents and final sigma removed.
fn fold(c: char) -> char {
    let c = c.to_lowercase().next().unwrap_or(c);
    match c {
        'ά' => 'α',
        'έ' => 'ε',
        'ή' => 'η',
        'ί' | 'ϊ' | 'ΐ' => 'ι',
        'ό' => 'ο',
        'ύ' | 'ϋ' | 'ΰ' => 'υ',
        'ώ' => 'ω',
        'ς' => 'σ',
        _ => c,
    }
}

/// Accented letters common in the Latin-script languages of the Windows-125x pages.
fn common_latin(c: char) -> bool {
    "éèàçùâêîôûëïüœáíóúñãõäöüßąćęłńśźżčďěňřšťůžőűğışşİ"
        .contains(c.to_lowercase().next().unwrap_or(c))
}

/// Cosine similarity of the counted letters with a script's profile.
fn match_profile(s: Script, counts: &std::collections::HashMap<char, f64>) -> f64 {
    let p = profile(s);
    if p.is_empty() {
        return 0.5;
    }
    let (mut dot, mut na, mut nb) = (0.0, 0.0, 0.0);
    for (c, n) in counts {
        na += n * n;
        if let Some((_, f)) = p.iter().find(|(pc, _)| pc == c) {
            dot += n * f;
        }
    }
    for (_, f) in p {
        nb += f * f;
    }
    if na == 0.0 || nb == 0.0 {
        0.0
    } else {
        dot / (na.sqrt() * nb.sqrt())
    }
}

/// How plausible decoded text is: per word, letters of one script score, mixed scripts
/// and controls cost; letters of a non-Latin script must also look like its language's
/// letter frequencies.
fn plausibility(s: &str) -> f64 {
    let mut score = 0.0f64;
    let mut letters = 0usize;
    let mut hist: std::collections::HashMap<Script, std::collections::HashMap<char, f64>> =
        std::collections::HashMap::new();
    // Symbols and controls a text would not hold cost; the usual punctuation is free.
    for c in s.chars().filter(|c| !c.is_ascii() && !c.is_alphabetic()) {
        if !"،؛؟«»–—‘’‚“”„…\u{a0}·°€".contains(c) {
            score -= 2.0;
            letters += 1;
        }
    }
    for word in s.split(|c: char| !c.is_alphabetic()) {
        let non_ascii: Vec<char> = word.chars().filter(|c| !c.is_ascii()).collect();
        if non_ascii.is_empty() {
            continue;
        }
        let scripts: Vec<Script> = non_ascii.iter().map(|&c| script(c)).collect();
        let first = scripts[0];
        let ascii_letters = word.chars().filter(|c| c.is_ascii_alphabetic()).count();
        let pure = scripts.iter().all(|&s| s == first);
        let others = scripts.iter().filter(|&&s| s == Script::Other).count();
        letters += non_ascii.len();
        score -= 2.0 * others as f64;
        if !pure || first == Script::Other {
            score -= non_ascii.len() as f64;
            continue;
        }
        if first == Script::Latin {
            // Accented letters live among plain ones: a word of only accented letters is a
            // misread non-Latin word.
            if ascii_letters == 0 && non_ascii.len() > 1 {
                score -= non_ascii.len() as f64;
            } else {
                score += non_ascii.iter().filter(|&&c| common_latin(c)).count() as f64;
            }
        } else {
            if ascii_letters > 0 {
                // A non-Latin letter inside a Latin word: a misread accent.
                score -= (non_ascii.len() + ascii_letters) as f64;
                continue;
            }
            score += non_ascii.len() as f64 * 0.5;
            let h = hist.entry(first).or_default();
            for &c in &non_ascii {
                *h.entry(fold(c)).or_default() += 1.0;
            }
        }
    }
    if letters == 0 {
        return 0.0;
    }
    let mut total = score / letters as f64;
    // The main non-Latin script's letters against its language's frequencies.
    if let Some((sc, h)) = hist.iter().max_by(|a, b| {
        a.1.values()
            .sum::<f64>()
            .total_cmp(&b.1.values().sum::<f64>())
    }) {
        let share = h.values().sum::<f64>() / letters as f64;
        total += 2.0 * match_profile(*sc, h) * share.min(1.0);
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    fn enc(e: &'static Encoding, s: &str) -> Vec<u8> {
        e.encode(s).0.into_owned()
    }

    #[test]
    fn boms_and_utf8() {
        let (s, e) = decode(b"\xef\xbb\xbfhello", None, None);
        assert_eq!((s.as_str(), e), ("hello", encoding_rs::UTF_8));
        let le: Vec<u8> = [0xFF, 0xFE]
            .into_iter()
            .chain("שלום".encode_utf16().flat_map(|u| u.to_le_bytes()))
            .collect();
        let (s, e) = decode(&le, None, None);
        assert_eq!((s.as_str(), e), ("שלום", encoding_rs::UTF_16LE));
        let be: Vec<u8> = [0xFE, 0xFF]
            .into_iter()
            .chain("مرحبا".encode_utf16().flat_map(|u| u.to_be_bytes()))
            .collect();
        assert_eq!(decode(&be, None, None).0, "مرحبا");
        assert_eq!(detect("ça va".as_bytes(), None), encoding_rs::UTF_8);
    }

    #[test]
    fn legacy_code_pages() {
        let cases: &[(&'static Encoding, &str)] = &[
            (
                encoding_rs::WINDOWS_1255,
                "1\n00:00:01,000 --> 00:00:02,000\nשלום, מה שלומך היום? אני בסדר גמור, תודה רבה לך.\n",
            ),
            (
                encoding_rs::WINDOWS_1256,
                "مرحبا، كيف حالك اليوم؟ أنا بخير، شكرا جزيلا لك على السؤال.\n",
            ),
            (
                encoding_rs::WINDOWS_1251,
                "Привет, как у тебя дела сегодня? У меня всё хорошо, спасибо.\n",
            ),
            (
                encoding_rs::KOI8_R,
                "Привет, как у тебя дела сегодня? У меня всё хорошо, спасибо.\n",
            ),
            (
                encoding_rs::IBM866,
                "Привет, как у тебя дела сегодня? У меня всё хорошо, спасибо.\n",
            ),
            (encoding_rs::IBM866, "Вторая строка: ошибка базы данных.\n"),
            (
                encoding_rs::WINDOWS_874,
                "สวัสดีครับ วันนี้อากาศดีมาก เราไปเดินเล่นที่สวนสาธารณะ\n",
            ),
            (
                encoding_rs::WINDOWS_1252,
                "Ça va très bien, merci beaucoup. Où est la bibliothèque? Déjà vu.\n",
            ),
            (
                encoding_rs::WINDOWS_1253,
                "Γεια σου, τι κάνεις σήμερα; Είμαι πολύ καλά, ευχαριστώ.\n",
            ),
            (
                encoding_rs::WINDOWS_1250,
                "Dzień dobry, jak się masz? Wszystko w porządku, dziękuję bardzo.\n",
            ),
            (
                encoding_rs::SHIFT_JIS,
                "こんにちは、今日は元気ですか？はい、元気です。\n",
            ),
            (
                encoding_rs::GBK,
                "你好，你今天好吗？我很好，谢谢你的关心。\n",
            ),
            (
                encoding_rs::EUC_KR,
                "안녕하세요, 오늘 어떻게 지내세요? 저는 잘 지내요.\n",
            ),
        ];
        for (e, text) in cases {
            let bytes = enc(e, text);
            let got = detect(&bytes, None);
            assert_eq!(got, *e, "{} detected as {}", e.name(), got.name());
            let (s, _) = decode(&bytes, None, None);
            assert_eq!(s, *text);
        }
    }

    #[test]
    fn some_damage_changes_nothing() {
        let line = "第二天早上，他们离开了那个村子。\n";
        let whole = line.repeat(20);
        // A byte changed, one lost, the start cut off.
        let mut changed = whole.clone().into_bytes();
        changed[100] = 0xFF;
        let mut lost = whole.clone().into_bytes();
        lost.remove(100);
        let cut = &whole.as_bytes()[1..];
        for b in [&changed[..], &lost, cut] {
            assert_eq!(detect(b, None), encoding_rs::UTF_8);
            let (s, _) = decode(b, None, None);
            assert!(
                s.contains(line) && s.matches('\u{fffd}').count() <= 2,
                "{s}"
            );
        }
        for (e, line) in [
            (encoding_rs::GBK, line),
            (encoding_rs::BIG5, "第二天早上，他們離開了那個村子。\n"),
            (encoding_rs::SHIFT_JIS, "次の日の朝、彼らはその村を出た。\n"),
            (
                encoding_rs::EUC_KR,
                "다음 날 아침 그들은 그 마을을 떠났다.\n",
            ),
        ] {
            let whole = enc(e, &line.repeat(20));
            let mut changed = whole.clone();
            changed[90] = 0xFF;
            let mut lost = whole.clone();
            lost.remove(2);
            for b in [changed, lost] {
                assert_eq!(detect(&b, None), e, "{}", e.name());
            }
            // Nor is a legacy set taken for damaged UTF-8.
            assert!(!mostly_utf8(&whole) && !surely_utf8(&whole));
        }
    }

    #[test]
    fn accents_among_letters_are_no_characters() {
        for (e, s) in [
            (
                encoding_rs::WINDOWS_1252,
                "Die schöne Müllerin fährt für ein Jahr über Land",
            ),
            (
                encoding_rs::WINDOWS_1252,
                "La canción más fácil también está aquí",
            ),
            (encoding_rs::WINDOWS_1250, "Zażółć gęślą jaźń, proszę cię"),
        ] {
            assert_eq!(detect(&enc(e, s), None), e, "{s}");
        }
    }

    #[test]
    fn the_odd_lines_of_a_file() {
        let gbk = enc(encoding_rs::GBK, "连接超时，正在重试\n");
        assert_eq!(legacy(&gbk), Some(encoding_rs::GBK));
        assert_eq!(
            legacy(b"caf\xe9 br\xfbl\xe9e, d\xe9j\xe0\n"),
            Some(encoding_rs::WINDOWS_1252)
        );
        // A flipped bit is no accent.
        assert_eq!(legacy(b"connec\xf4ed\n"), None);
    }

    #[test]
    fn forced_set_wins() {
        let bytes = enc(encoding_rs::WINDOWS_1255, "שלום");
        let (s, e) = decode(&bytes, Some(encoding_rs::WINDOWS_1252), None);
        assert_eq!(e, encoding_rs::WINDOWS_1252);
        assert_ne!(s, "שלום");
    }
}
