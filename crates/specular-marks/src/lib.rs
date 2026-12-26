//! Letters with accents, and the fonts that can show them.
//!
//! A font without "ế" often has "ê" and a separate "´". Text stacks take that for enough and
//! put the letter together from the two, but only a font that also says where its accents go
//! gets a letter out of it; Georgia, Verdana, Yu Gothic and many others don't, and "Tiếng"
//! comes out as "Tiê´ng". So a font is asked three things: which one letter the piece of
//! text stands for ([`whole`]), whether it has a glyph for that letter, and if not, whether
//! the accents end up in place ([`placed`]).

use std::cell::RefCell;
use std::collections::HashMap;

pub use harfrust::FontRef;
use harfrust::{ShapeOptions, ShaperData, UnicodeBuffer};
use icu_normalizer::ComposingNormalizerBorrowed;
use icu_normalizer::properties::{
    CanonicalCombiningClassMapBorrowed, CanonicalDecompositionBorrowed, Decomposed,
};

/// The one letter a grapheme cluster stands for, when it is a letter with accents: "ế" for
/// "ế" itself and for "e" with its two accents written after it. `None` for everything else,
/// also when Unicode has no such letter.
pub fn whole(cluster: impl IntoIterator<Item = char>) -> Option<char> {
    let mut chars = cluster.into_iter();
    let first = chars.next()?;
    let Some(second) = chars.next() else {
        return is_accented(first).then_some(first);
    };
    // Most clusters of several characters are a line end or an emoji.
    if !(' '..'\u{1f000}').contains(&first) {
        return None;
    }
    let mut composed = ComposingNormalizerBorrowed::new_nfc()
        .normalize_iter([first, second].into_iter().chain(chars));
    let one = composed.next()?;
    composed.next().is_none().then_some(one)
}

/// Whether Unicode takes `c` apart into a letter and an accent.
fn is_accented(c: char) -> bool {
    // Latin starts here; ideographs and Hangul have no accents.
    if c < '\u{c0}' || ('\u{3400}'..='\u{d7ff}').contains(&c) {
        return false;
    }
    match CanonicalDecompositionBorrowed::new().decompose(c) {
        Decomposed::Expansion(_, mark) => {
            CanonicalCombiningClassMapBorrowed::new().get_u8(mark) != 0
        }
        Decomposed::Default | Decomposed::Singleton(_) => false,
    }
}

/// Whether `font`, which has no glyph for `letter`, puts it together with the accents in
/// place. It doesn't when a part is missing, or when a part other than the base letter
/// stays where the pen happened to be.
pub fn placed(font: &FontRef<'_>, letter: char) -> bool {
    let data = ShaperData::new(font);
    let mut buffer = UnicodeBuffer::new();
    buffer.add(letter, 0);
    buffer.guess_segment_properties();
    let out = data.shaper(font).build().shape(buffer, ShapeOptions::new());
    let loose = out
        .glyph_positions()
        .iter()
        .filter(|p| p.x_offset == 0 && p.y_offset == 0)
        .count();
    loose <= 1 && out.glyph_infos().iter().all(|g| g.glyph_id != 0)
}

/// [`placed`] for the font at `index` of the file `data`, remembered under the file's `id`,
/// which must be its own for as long as the program runs.
pub fn placed_by(id: u64, data: &[u8], index: u32, letter: char) -> bool {
    /// Answers kept: more than a text in any one script asks for.
    const MOST: usize = 4096;
    thread_local! {
        static KNOWN: RefCell<HashMap<(u64, u32, char), bool>> = RefCell::default();
    }
    KNOWN.with_borrow_mut(|known| {
        if known.len() >= MOST {
            known.clear();
        }
        *known.entry((id, index, letter)).or_insert_with(|| {
            FontRef::from_index(data, index).is_ok_and(|font| placed(&font, letter))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(s: &str) -> Option<char> {
        whole(s.chars())
    }

    #[test]
    fn finds_the_letter() {
        // Written in one piece, apart, and the way Windows-1258 has it.
        assert_eq!(of("\u{1ebf}"), Some('ế'));
        assert_eq!(of("e\u{302}\u{301}"), Some('ế'));
        assert_eq!(of("\u{ea}\u{301}"), Some('ế'));
        // The dot below goes before the circumflex in Unicode's own order.
        assert_eq!(of("\u{ea}\u{323}"), Some('ệ'));
        assert_eq!(of("\u{1ce}"), Some('ǎ'));
        assert_eq!(of("か\u{3099}"), Some('が'));
        assert_eq!(of("\u{1112}\u{1161}\u{11ab}"), Some('한'));
    }

    #[test]
    fn leaves_the_rest_alone() {
        for s in ["", "a", "字", "한", "đ", "\r\n", "👩\u{200d}💻", "🇻🇳", "คำ"] {
            assert_eq!(of(s), None, "{s:?}");
        }
        // No single letter has these accents.
        assert_eq!(of("m\u{302}\u{323}\u{301}"), None);
        // Two halves of a Bengali vowel sign are no accents.
        assert_eq!(of("\u{9cb}"), None);
    }

    /// Installed fonts; elsewhere there is nothing to ask.
    #[cfg(windows)]
    #[test]
    fn knows_which_fonts_place_accents() {
        let ask = |file: &str, letter| {
            let data = std::fs::read(format!(r"C:\Windows\Fonts\{file}")).ok()?;
            let id = file.bytes().fold(0, |n, b| n * 31 + u64::from(b));
            Some(placed_by(id, &data, 0, letter))
        };
        // Has "ê" and "´" and no word on where to put them.
        assert_ne!(ask("georgia.ttf", 'ế'), Some(true));
        assert_ne!(ask("georgia.ttf", 'ǎ'), Some(true));
        // Has no hook above at all.
        assert_ne!(ask("georgia.ttf", 'ở'), Some(true));
        // Has the letters, so of course it can.
        assert_ne!(ask("segoeui.ttf", 'ế'), Some(false));
    }
}
