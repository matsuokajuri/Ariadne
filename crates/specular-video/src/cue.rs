//! Cue sheets: where each track of a disc kept as one sound file starts, and what it is
//! called. A `.cue` file beside the sound, a tag in it, or a FLAC file's own table.

use crate::extras::Chapter;

/// The tracks a sheet may list (a disc has 99).
const MOST: usize = 10_000;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sheet {
    pub title: String,
    pub performer: String,
    /// The sound files it names, as written.
    pub files: Vec<String>,
    pub tracks: Vec<Track>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Track {
    pub number: u32,
    /// Empty when the sheet has none.
    pub title: String,
    pub performer: String,
    /// Which of [`Sheet::files`] it starts in.
    pub file: usize,
    pub start_us: i64,
}

impl Sheet {
    /// Reads the text of a cue sheet: its sound tracks that start somewhere, in order.
    pub fn parse(text: &str) -> Sheet {
        let mut out = Sheet::default();
        // The track being read, and whether it is sound and has its start.
        let mut open: Option<(Track, bool, bool)> = None;
        let done = |open: Option<(Track, bool, bool)>, out: &mut Sheet| {
            if let Some((t, true, true)) = open {
                out.tracks.push(t);
            }
        };
        for l in text.trim_start_matches('\u{feff}').lines().map(str::trim) {
            let (word, rest) = l.split_once([' ', '\t']).unwrap_or((l, ""));
            let rest = rest.trim();
            match word.to_ascii_uppercase().as_str() {
                "FILE" => out.files.push(file_name(rest).to_owned()),
                "TRACK" => {
                    done(open.take(), &mut out);
                    let (n, kind) = rest.split_once([' ', '\t']).unwrap_or((rest, ""));
                    let sound = kind.trim().is_empty() || kind.trim().eq_ignore_ascii_case("AUDIO");
                    let number = n.parse().unwrap_or(out.tracks.len() as u32 + 1);
                    let t = Track {
                        number,
                        ..Track::default()
                    };
                    open = Some((t, sound, false));
                }
                "TITLE" => match &mut open {
                    Some((t, ..)) => t.title = plain(rest),
                    None => out.title = plain(rest),
                },
                "PERFORMER" => match &mut open {
                    Some((t, ..)) => t.performer = plain(rest),
                    None => out.performer = plain(rest),
                },
                // 01 is where it starts, 00 the pause before (it may be in the file before).
                "INDEX" => {
                    if let (Some((t, _, started)), Some((n, at))) =
                        (&mut open, rest.split_once([' ', '\t']))
                        && !*started
                        && n.parse() == Ok(1u32)
                        && let Some(at) = frames_us(at)
                    {
                        *started = true;
                        t.start_us = at;
                        t.file = out.files.len().saturating_sub(1);
                    }
                }
                _ => {}
            }
            if out.tracks.len() >= MOST {
                break;
            }
        }
        done(open, &mut out);
        out
    }

    /// The table of a FLAC file (a `CUESHEET` block): the starts only. `rate` is its sample
    /// rate.
    pub(crate) fn flac(b: &[u8], rate: u32) -> Option<Sheet> {
        let mut at = 128 + 8 + 1 + 258;
        let n = *b.get(at)?;
        at += 1;
        let mut out = Sheet::default();
        for _ in 0..n {
            let h = b.get(at..at + 36)?;
            at += 36;
            let from = u64::from_be_bytes(h[..8].try_into().ok()?);
            let (number, sound, points) = (h[8], h[21] & 0x80 == 0, h[35]);
            let mut start = 0;
            for _ in 0..points {
                let p = b.get(at..at + 12)?;
                at += 12;
                if p[8] == 1 {
                    start = u64::from_be_bytes(p[..8].try_into().ok()?);
                }
            }
            // The last one says where the disc ends.
            if sound && points > 0 && number < 100 {
                let us =
                    u128::from(from.saturating_add(start)) * 1_000_000 / u128::from(rate.max(1));
                out.tracks.push(Track {
                    number: number.into(),
                    start_us: i64::try_from(us).ok()?,
                    ..Track::default()
                });
            }
        }
        Some(out)
    }

    /// The tracks in the `file`th of the files.
    pub fn of_file(&self, file: usize) -> Vec<Track> {
        let mut v: Vec<Track> = self
            .tracks
            .iter()
            .filter(|t| t.file == file)
            .cloned()
            .collect();
        v.sort_by_key(|t| t.start_us);
        v
    }

    /// The same as chapters.
    pub(crate) fn chapters(&self) -> Vec<Chapter> {
        let named = |t: &Track| match t.title.is_empty() {
            true => Vec::new(),
            false => vec![(String::new(), t.title.clone())],
        };
        self.of_file(0)
            .iter()
            .map(|t| Chapter {
                start_us: t.start_us,
                end_us: None,
                names: named(t),
            })
            .collect()
    }
}

/// A text in quotes, or as it is.
fn plain(s: &str) -> String {
    s.trim_matches('"').trim().to_owned()
}

/// `"the name.wav" WAVE`, or `name.wav WAVE`.
fn file_name(s: &str) -> &str {
    if let Some(r) = s.strip_prefix('"') {
        return r.split_once('"').map_or(r, |x| x.0);
    }
    s.rsplit_once([' ', '\t']).map_or(s, |x| x.0).trim()
}

/// `minutes:seconds:frames`, 75 frames a second.
fn frames_us(s: &str) -> Option<i64> {
    let mut n = s.trim().split(':').map(|n| {
        let n = n.trim().parse::<i64>().ok();
        n.filter(|n| (0..1_000_000_000).contains(n))
    });
    let (m, s, f) = (n.next()??, n.next()??, n.next()??);
    Some((m * 60 + s) * 1_000_000 + f * 1_000_000 / 75)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_disc_in_one_file() {
        let s = Sheet::parse(
            "\u{feff}REM GENRE Rock\r\nPERFORMER \"乐队\"\r\nTITLE \"唱片\"\r\n\
             FILE \"整 轨.flac\" WAVE\r\n  TRACK 01 AUDIO\r\n    TITLE \"一\"\r\n    \
             PERFORMER \"甲\"\r\n    INDEX 01 00:00:00\r\n  TRACK 02 AUDIO\r\n    \
             TITLE \"二\"\r\n    INDEX 00 03:58:00\r\n    INDEX 01 04:00:15\r\n    \
             INDEX 02 04:10:00\r\n  TRACK 03 MODE1/2352\r\n    INDEX 01 09:00:00\r\n  \
             TRACK 04 AUDIO\r\n    INDEX 01 99999999999999999:00:00\r\n  track 05 audio\r\n    \
             index 1 10:00:74",
        );
        assert_eq!((s.title.as_str(), s.performer.as_str()), ("唱片", "乐队"));
        assert_eq!(s.files, ["整 轨.flac"]);
        let got: Vec<_> = s
            .tracks
            .iter()
            .map(|t| (t.number, t.title.as_str(), t.performer.as_str(), t.start_us))
            .collect();
        assert_eq!(
            got,
            [
                (1, "一", "甲", 0),
                (2, "二", "", 240_200_000),
                (5, "", "", 600_986_666)
            ]
        );
    }

    /// A track whose pause is at the end of the file before it.
    #[test]
    fn a_file_for_each_track() {
        let s = Sheet::parse(
            "FILE one.wav WAVE\nTRACK 01 AUDIO\nINDEX 01 00:00:00\nTRACK 02 AUDIO\n\
             INDEX 00 03:00:00\nFILE \"two.wav\" WAVE\nINDEX 01 00:00:00",
        );
        assert_eq!(s.files, ["one.wav", "two.wav"]);
        assert_eq!((s.of_file(0).len(), s.of_file(1).len()), (1, 1));
        assert_eq!(s.of_file(1)[0].number, 2);
    }

    #[test]
    fn a_table_in_flac() {
        let mut b = vec![0u8; 128 + 8 + 1 + 258];
        b.push(3);
        let mut track = |from: u64, number: u8, flags: u8, points: &[(u64, u8)]| {
            b.extend(from.to_be_bytes());
            b.push(number);
            b.extend([0; 12]);
            b.push(flags);
            b.extend([0; 13]);
            b.push(points.len() as u8);
            for (at, n) in points {
                b.extend(at.to_be_bytes());
                b.push(*n);
                b.extend([0; 3]);
            }
        };
        track(0, 1, 0, &[(0, 1)]);
        track(44_100, 2, 0, &[(0, 0), (22_050, 1)]);
        track(441_000, 170, 0, &[]);
        let s = Sheet::flac(&b, 44_100).unwrap();
        let got: Vec<_> = s.tracks.iter().map(|t| (t.number, t.start_us)).collect();
        assert_eq!(got, [(1, 0), (2, 1_500_000)]);
        assert!(Sheet::flac(&b[..b.len() - 1], 44_100).is_none());
        assert!(Sheet::flac(&[], 44_100).is_none());
    }
}
