//! Text subtitles of a line or a small block a cue:
//!
//! - YouTube's `.sbv` and SubViewer (`.sub`): `0:00:01.000,0:00:03.500`, then the text
//!   (`[br]` between SubViewer's lines);
//! - MPL2 (`.mpl`, `.txt`): `[10][35]text`, in tenths of a second, `|` between lines, `/` at
//!   a line's start for italics;
//! - TMPlayer (`.txt`): `00:00:01:text`, until the next one.

use crate::{Body, Cue, Error, Result, Span, TextCue, Track, markup};

/// How long a cue without an end shows at most.
const OPEN_US: i64 = 5_000_000;

/// `start,end` on a line of its own.
fn pair(l: &str) -> Option<(i64, i64)> {
    let (a, b) = l.trim().split_once(',')?;
    let shape = |s: &str| {
        s.matches(':').count() == 2 && s.bytes().all(|c| matches!(c, b'0'..=b'9' | b':' | b'.'))
    };
    if !shape(a) || !shape(b.trim()) {
        return None;
    }
    Some((crate::srt::time(a)?, crate::srt::time(b)?))
}

/// `[start][end]rest`, in tenths of a second; the end may be missing.
fn tenths(l: &str) -> Option<(i64, Option<i64>, &str)> {
    let (a, l) = l.strip_prefix('[')?.split_once(']')?;
    let (b, rest) = l.strip_prefix('[')?.split_once(']')?;
    let n = |s: &str| s.trim().parse::<i64>().ok().filter(|v| *v >= 0);
    let end = if b.trim().is_empty() {
        None
    } else {
        Some(n(b)?.checked_mul(100_000)?)
    };
    Some((n(a)?.checked_mul(100_000)?, end, rest))
}

/// `h:mm:ss:text` (also `=` or `,` before the text).
fn clocked(l: &str) -> Option<(i64, &str)> {
    let mut at = 0;
    let mut n = [0i64; 3];
    for (i, v) in n.iter_mut().enumerate() {
        let len = l[at..].bytes().take_while(u8::is_ascii_digit).count();
        if len == 0 || len > 2 || i > 0 && len != 2 {
            return None;
        }
        *v = l[at..at + len].parse().ok()?;
        let mark = *l.as_bytes().get(at + len)?;
        if !(mark == b':' || i == 2 && matches!(mark, b'=' | b',')) {
            return None;
        }
        at += len + 1;
    }
    (n[1] < 60 && n[2] < 60).then(|| (crate::hms_us(n[0], n[1], n[2], 0), &l[at..]))
}

/// Whether the first lines of `text` all are what `f` reads.
fn first(text: &str, f: impl Fn(&str) -> bool) -> bool {
    let mut lines = text
        .lines()
        .map(|l| l.trim_start_matches('\u{feff}').trim())
        .filter(|l| !l.is_empty())
        .take(4)
        .peekable();
    lines.peek().is_some() && lines.all(f)
}

pub fn is_mpl2(text: &str) -> bool {
    first(text, |l| tenths(l).is_some())
}

pub fn is_tmplayer(text: &str) -> bool {
    first(text, |l| clocked(l).is_some())
}

/// A line of cues: `|` between lines, `/` for italics.
fn barred(rest: &str) -> TextCue {
    let lines = rest.split('|').map(|l| {
        let l = l.trim();
        let slanted = l.strip_prefix('/');
        vec![Span {
            italic: slanted.is_some(),
            ..Span::plain(slanted.unwrap_or(l))
        }]
    });
    TextCue {
        lines: lines.collect(),
        align: 2,
        pos: None,
        margin_v: None,
        flow: Default::default(),
    }
}

/// Cues from (start, end, text), an open end lasting until the next one.
fn track(list: Vec<(i64, Option<i64>, TextCue)>) -> Result<Track> {
    if list.is_empty() {
        return Err(Error::Malformed("no subtitle lines".into()));
    }
    let starts: Vec<i64> = list.iter().map(|c| c.0).collect();
    let cues = list.into_iter().enumerate();
    let cues = cues.filter(|(_, c)| !c.2.is_empty()).map(|(i, (a, b, c))| {
        let next = starts[i + 1..].iter().copied().find(|&n| n > a);
        Cue {
            start_us: a,
            end_us: b.unwrap_or(next.map_or(a + OPEN_US, |n| n.min(a + OPEN_US))),
            body: Body::Text(c),
        }
    });
    Ok(Track::new(cues.collect()))
}

pub fn mpl2(text: &str) -> Result<Track> {
    let lines = text
        .lines()
        .map(|l| l.trim_start_matches('\u{feff}').trim());
    track(
        lines
            .filter_map(tenths)
            .map(|(a, b, t)| (a, b, barred(t)))
            .collect(),
    )
}

pub fn tmplayer(text: &str) -> Result<Track> {
    let lines = text
        .lines()
        .map(|l| l.trim_start_matches('\u{feff}').trim());
    track(
        lines
            .filter_map(clocked)
            .map(|(a, t)| (a, None, barred(t)))
            .collect(),
    )
}

/// SBV and SubViewer: a line with both times, then the text up to a blank line.
pub fn timed(text: &str) -> Result<Track> {
    let mut list: Vec<(i64, Option<i64>, TextCue)> = Vec::new();
    let mut lines = text
        .lines()
        .map(|l| l.trim_start_matches('\u{feff}'))
        .peekable();
    while let Some(l) = lines.next() {
        let Some((a, b)) = pair(l) else { continue };
        let mut body = Vec::new();
        while let Some(l) = lines.next_if(|l| !l.trim().is_empty() && pair(l).is_none()) {
            body.push(l.replace("[br]", "\n").replace("[BR]", "\n"));
        }
        list.push((a, Some(b), markup::parse(&body.join("\n"))));
    }
    track(list)
}

/// Whether `text` is SBV or SubViewer: a line with two times near its start.
pub fn is_timed(text: &str) -> bool {
    text.lines()
        .map(|l| l.trim_start_matches('\u{feff}'))
        .take(40)
        .any(|l| pair(l).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(t: &Track) -> Vec<(i64, i64, String)> {
        let of = |c: &Cue| {
            (
                c.start_us / 1000,
                c.end_us / 1000,
                c.text().unwrap().plain_text(),
            )
        };
        t.cues.iter().map(of).collect()
    }

    #[test]
    fn youtube_and_subviewer() {
        let t = "0:00:01.000,0:00:03.500\nOne\ntwo\n\n0:00:04.000,0:00:05.000\nThree\n";
        assert!(is_timed(t) && !is_mpl2(t) && !is_tmplayer(t));
        assert_eq!(
            read(&timed(t).unwrap()),
            [
                (1000, 3500, "One\ntwo".into()),
                (4000, 5000, "Three".into())
            ]
        );
        let s = "[INFORMATION]\n[TITLE]x\n[END INFORMATION]\n[SUBTITLE]\n[COLF]&HFFFFFF,[SIZE]18\n\
            00:00:01.00,00:00:03.00\nA[br]b\n";
        assert_eq!(read(&timed(s).unwrap()), [(1000, 3000, "A\nb".into())]);
        assert!(timed("nothing").is_err());
    }

    #[test]
    fn mpl2_lines() {
        let t = "[0][70]MPL2|/slanted\n[80][]open\n[400][410]last\n";
        assert!(is_mpl2(t) && !is_tmplayer(t));
        let r = mpl2(t).unwrap();
        assert_eq!(
            read(&r),
            [
                (0, 7000, "MPL2\nslanted".into()),
                (8000, 13000, "open".into()),
                (40000, 41000, "last".into())
            ]
        );
        assert!(r.cues[0].text().unwrap().lines[1][0].italic);
        assert!(!is_mpl2("[1] a footnote\n[2] another"));
        assert!(mpl2("[99999999999999999999][1]x").is_err());
    }

    #[test]
    fn tmplayer_lines() {
        let t = "00:00:01:Hi|there\n00:00:03:\n00:01:00=Late\n";
        assert!(is_tmplayer(t));
        assert_eq!(
            read(&tmplayer(t).unwrap()),
            [
                (1000, 3000, "Hi\nthere".into()),
                (60000, 65000, "Late".into())
            ]
        );
        assert!(!is_tmplayer("12:30 lunch") && !is_tmplayer("") && !is_tmplayer("1:2:3:x"));
    }
}
