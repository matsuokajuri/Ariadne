//! The words sung in a MIDI file: karaoke text events (`.kar`) or lyric events, one a
//! syllable, joined into lines.

/// A text event: its tick and track, whether it is a lyric event (FF 05), and its bytes.
pub(crate) struct Syllable {
    pub tick: u64,
    pub track: u16,
    pub lyric: bool,
    pub bytes: Vec<u8>,
}

/// Lines longer than this end at a space when the file marks no line ends itself.
const LONG: usize = 36;
/// A rest between two syllables that ends a line then (microseconds).
const REST: u64 = 1_500_000;
const MOST: usize = 10_000;

const BREAKS: [u8; 2] = *b"\r\n";

/// Whether a syllable starts a new line: `/` and `\` in karaoke files and Yamaha's XF
/// lyrics, `<` in the latter.
fn opens(s: &Syllable) -> bool {
    match s.bytes.first() {
        Some(b'/' | b'\\') => true,
        Some(b'<') => s.lyric,
        Some(b) => BREAKS.contains(b),
        None => false,
    }
}

/// The lines, each with the microsecond it starts; `karaoke`: the file says it is one.
pub(crate) fn lines(
    all: &[Syllable],
    karaoke: bool,
    time_of: impl Fn(u64) -> u64,
) -> Vec<(u64, String)> {
    // One track's events of one kind: the words are often there twice, as text and as lyrics.
    let mut kinds: Vec<(bool, u16)> = all.iter().map(|s| (s.lyric, s.track)).collect();
    kinds.sort_unstable();
    kinds.dedup();
    let of = |k: (bool, u16)| {
        all.iter()
            .filter(move |s| (s.lyric, s.track) == k && !(!s.lyric && s.bytes.starts_with(b"@")))
    };
    let count = |k: (bool, u16)| match k.0 || karaoke || of(k).filter(|s| opens(s)).count() > 1 {
        true => of(k).count(),
        false => 0,
    };
    let Some(best) = kinds
        .into_iter()
        .max_by_key(|&k| count(k))
        .filter(|&k| count(k) > 1)
    else {
        return Vec::new();
    };
    let mut words: Vec<&Syllable> = of(best).collect();
    words.sort_by_key(|s| s.tick);
    let marked = words
        .iter()
        .any(|s| opens(s) || s.bytes.iter().any(|b| BREAKS.contains(b)));
    let edge = |b: Option<&u8>| b.is_some_and(|b| *b == b' ');
    let spaced = words
        .iter()
        .any(|s| edge(s.bytes.first()) || edge(s.bytes.last()));
    // Whole words without a space anywhere: "-" ends the part of a word.
    let latin = !spaced && words.iter().all(|s| s.bytes.is_ascii());

    let mut out: Vec<(u64, Vec<u8>)> = Vec::new();
    let mut line: Vec<u8> = Vec::new();
    let (mut start, mut last) = (0, 0);
    let mut end = |line: &mut Vec<u8>, start: u64| {
        let text = line.trim_ascii();
        if !text.is_empty() && out.len() < MOST {
            out.push((start, text.to_vec()));
        }
        line.clear();
    };
    for s in words {
        let us = time_of(s.tick);
        let mut b = &s.bytes[..];
        let full = line.len() >= LONG && (!spaced || line.ends_with(b" ") || b.starts_with(b" "));
        if opens(s) || !marked && (full || us > last + REST) {
            end(&mut line, start);
        }
        if opens(s) {
            b = &b[1..];
        }
        last = us;
        // Both kinds of line end are used, and sometimes text goes on after one.
        for (i, part) in b.split(|c| BREAKS.contains(c)).enumerate() {
            if i > 0 {
                end(&mut line, start);
            }
            if part.is_empty() {
                continue;
            }
            if line.is_empty() {
                start = us;
            } else if latin && line.ends_with(b"-") {
                line.pop();
            } else if latin {
                line.push(b' ');
            }
            line.extend_from_slice(part);
        }
    }
    end(&mut line, start);
    // One encoding for the whole song; without UTF-8, a character a byte, for the caller to
    // tell which it is.
    let utf8 = out.iter().all(|l| std::str::from_utf8(&l.1).is_ok());
    let text = |b: Vec<u8>| match utf8 {
        true => String::from_utf8(b).unwrap_or_default(),
        false => b.iter().map(|&c| char::from(c)).collect(),
    };
    out.into_iter().map(|(t, b)| (t, text(b))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sung(lyric: bool, words: &[&[u8]]) -> Vec<(u64, String)> {
        let all: Vec<Syllable> = words
            .iter()
            .zip(0..)
            .map(|(w, tick)| Syllable {
                tick,
                track: 1,
                lyric,
                bytes: w.to_vec(),
            })
            .collect();
        lines(&all, false, |t| t * 1000)
    }

    fn is(got: Vec<(u64, String)>, want: &[(u64, &str)]) {
        let got: Vec<(u64, &str)> = got.iter().map(|l| (l.0, l.1.as_str())).collect();
        assert_eq!(got, want);
    }

    #[test]
    fn karaoke_lines() {
        let w: [&[u8]; 7] = [
            b"@Ttitle", b"\\Hel", b"lo ", b"world", b"/Sec", b"ond ", b"line",
        ];
        is(
            sung(false, &w),
            &[(1000, "Hello world"), (4000, "Second line")],
        );
        // Remarks are no lyrics.
        is(sung(false, &[b"made by", b"somebody"]), &[]);
    }

    #[test]
    fn lyric_events_end_their_lines() {
        let w: [&[u8]; 6] = [b"Hel", b"lo ", b"world\r", b"Sec", b"ond\n", b"third"];
        is(
            sung(true, &w),
            &[(0, "Hello world"), (3000, "Second"), (5000, "third")],
        );
        // The line end an event of its own.
        is(
            sung(true, &[b"one", b"\r", b"two"]),
            &[(0, "one"), (2000, "two")],
        );
    }

    #[test]
    fn lines_without_ends() {
        let w: Vec<&[u8]> = vec![b"la-", b"la", b"land"];
        is(sung(true, &w), &[(0, "lala land")]);
        let long: Vec<&[u8]> = vec![b"word "; 20];
        let l = sung(true, &long);
        assert!(l.len() == 3 && l.iter().all(|l| l.1.len() < 45), "{l:?}");
    }

    #[test]
    fn other_encodings_come_as_bytes() {
        // Two syllables of one character each, and one character in two syllables.
        let w: [&[u8]; 5] = [b"\\\xB5\xDA", b"\xD2\xBB", b"\xBE", b"\xE4", b"/\xB5\xDA"];
        is(
            sung(false, &w),
            &[
                (0, "\u{B5}\u{DA}\u{D2}\u{BB}\u{BE}\u{E4}"),
                (4000, "\u{B5}\u{DA}"),
            ],
        );
        is(
            sung(false, &["\\第".as_bytes(), "/一".as_bytes()]),
            &[(0, "第"), (1000, "一")],
        );
    }
}
