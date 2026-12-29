//! Blu-ray films: a playlist (`.mpls`) names the clips (`.m2ts`) to play, from which time to
//! which, with the languages of their streams and the chapters.
//!
//! Menus (HDMV and BD-J programs) are not run; every playlist can be chosen instead. Of a
//! 3-D film the left eye's picture is shown.

use super::{Chapter, Clip, Kind, Note, Refusal, Span, Stream, Title, Volume};

fn b16(b: &[u8], at: usize) -> usize {
    b.get(at..at + 2)
        .map_or(0, |b| usize::from(u16::from_be_bytes([b[0], b[1]])))
}

fn b32(b: &[u8], at: usize) -> usize {
    b.get(at..at + 4)
        .map_or(0, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize)
}

/// Playlists looked at, items of one.
const PLAYLISTS: usize = 2000;
const ITEMS: usize = 2000;
/// Bytes of a packet with its arrival time.
const PACKET: u64 = 192;

/// One stretch of a playlist.
struct Item {
    /// The clip each camera angle shows.
    clips: Vec<(String, u8)>,
    from: i64,
    to: i64,
    sounds: Vec<Stream>,
    words: Vec<Stream>,
}

struct Playlist {
    items: Vec<Item>,
    /// (Item, time in it).
    marks: Vec<(usize, i64)>,
}

fn stream(b: &[u8]) -> Option<(u64, u8, &[u8])> {
    let entry = b.get(1..1 + usize::from(*b.first()?))?;
    let own = b.get(1 + entry.len()..)?;
    let own = own.get(1..1 + usize::from(*own.first()?))?;
    // In the clip itself (1), or in one beside it.
    (entry.first() == Some(&1)).then_some(())?;
    Some((b16(entry, 1) as u64, *own.first()?, own))
}

fn language(b: Option<&[u8]>) -> Option<String> {
    b.filter(|c| c.iter().all(u8::is_ascii_alphabetic))
        .map(|c| String::from_utf8_lossy(c).to_ascii_lowercase())
        .filter(|c| c != "und")
}

impl Playlist {
    fn parse(b: &[u8]) -> Option<Playlist> {
        if !b.starts_with(b"MPLS") {
            return None;
        }
        let list = b.get(b32(b, 8)..)?;
        let count = b16(list, 6).min(ITEMS);
        let mut items = Vec::new();
        let mut at = 10;
        for _ in 0..count {
            let size = b16(list, at);
            let i = list.get(at + 2..at + 2 + size)?;
            at += 2 + size;
            let name = |b: &[u8]| Some((String::from_utf8_lossy(b.get(..5)?).into_owned(), b[9]));
            let mut item = Item {
                clips: Vec::new(),
                from: b32(i, 12) as i64 * 2,
                to: b32(i, 16) as i64 * 2,
                sounds: Vec::new(),
                words: Vec::new(),
            };
            let mut first = name(i.get(..10)?)?;
            first.1 = *i.get(11)?;
            item.clips.push(first);
            let mut k = 32;
            if i[10] & 0x10 != 0 {
                let n = usize::from(*i.get(k)?);
                k += 2;
                for _ in 1..n {
                    item.clips.push(name(i.get(k..k + 10)?)?);
                    k += 10;
                }
            }
            // The streams: video, sound, subtitles, menus, …
            let counts = i.get(k + 4..k + 11)?;
            let mut s = i.get(k + 16..)?;
            let mut rows = |n: u8| {
                let mut out = Vec::new();
                for _ in 0..n {
                    out.extend(stream(s));
                    let a = s.first().map_or(0, |&n| 1 + usize::from(n));
                    let b = s.get(a).map_or(0, |&n| 1 + usize::from(n));
                    s = s.get(a + b..).unwrap_or_default();
                }
                out
            };
            rows(counts[0]);
            for (id, _, own) in rows(counts[1]) {
                item.sounds.push(Stream {
                    id,
                    lang: language(own.get(2..5)),
                    note: Note::None,
                    default: item.sounds.is_empty(),
                });
            }
            for (id, coding, own) in rows(counts[2]) {
                let at = if coding == 0x92 { 2 } else { 1 };
                item.words.push(Stream {
                    id,
                    lang: language(own.get(at..at + 3)),
                    note: Note::None,
                    default: false,
                });
            }
            if item.to > item.from {
                items.push(item);
            }
        }
        let mut marks = Vec::new();
        if let Some(m) = b.get(b32(b, 12)..).filter(|_| b32(b, 12) > 0) {
            for r in m.get(6..).unwrap_or_default().as_chunks::<14>().0.iter() {
                if marks.len() >= b16(m, 4).min(5000) {
                    break;
                }
                // An entry mark; the others are for programs.
                marks.push((r[1] == 1).then(|| (b16(r, 2), b32(r, 4) as i64 * 2)));
            }
        }
        (!items.is_empty()).then_some(Playlist {
            items,
            marks: marks.into_iter().flatten().collect(),
        })
    }

    fn length(&self) -> i64 {
        self.items.iter().map(|i| i.to - i.from).sum()
    }

    fn title(&self, v: &Volume, angle: usize) -> Option<Title> {
        let mut t = Title {
            kind: Kind::BluRay,
            angle,
            ..Title::default()
        };
        let mut at = 0i64;
        for (n, i) in self.items.iter().enumerate() {
            let (clip, clock) = i.clips.get(angle - 1).or(i.clips.first())?;
            let file = format!("BDMV/STREAM/{clip}.M2TS");
            let len = v.len(&file)?;
            t.angles = t.angles.max(i.clips.len());
            let info = v.read(&format!("BDMV/CLIPINF/{clip}.CLPI"));
            let (from, to) = info
                .and_then(|b| clock_span(&b, *clock))
                .unwrap_or((0, u64::MAX));
            let k = t.files.iter().position(|f| *f == file);
            let k = k.unwrap_or_else(|| {
                t.files.push(file);
                t.files.len() - 1
            });
            for (_, time) in self.marks.iter().filter(|m| m.0 == n) {
                t.chapters.push(Chapter {
                    span: t.spans.len(),
                    at: 0,
                    us: (at + (time - i.from).clamp(0, i.to - i.from)) * 100 / 9,
                });
            }
            t.clips.push(Clip {
                span: t.spans.len(),
                from: i.from,
                to: i.to,
                at,
            });
            t.spans.push(Span {
                file: k,
                from: from.min(len),
                to: to.min(len),
            });
            at += i.to - i.from;
        }
        t.length_us = at * 100 / 9;
        t.sounds = self.items[0].sounds.clone();
        t.words = self.items[0].words.clone();
        Some(t)
    }
}

/// The part of a clip in which its clock number `id` runs: the times of another part can be
/// the same.
fn clock_span(b: &[u8], id: u8) -> Option<(u64, u64)> {
    if !b.starts_with(b"HDMV") {
        return None;
    }
    let s = b.get(b32(b, 8)..)?;
    let mut starts = Vec::new();
    let mut at = 6;
    for _ in 0..*s.get(5)? {
        let count = usize::from(*s.get(at + 4)?);
        let first = usize::from(*s.get(at + 5)?);
        at += 6;
        for k in 0..count {
            starts.push((first + k, b32(s.get(at..at + 14)?, 2) as u64 * PACKET));
            at += 14;
        }
    }
    if starts.len() < 2 {
        return None;
    }
    let k = starts.iter().position(|s| s.0 == usize::from(id))?;
    let end = starts.get(k + 1).map_or(u64::MAX, |s| s.1);
    Some((starts[k].1, end))
}

/// The films of the disc, or the playlist `only` (its file name without `.mpls`).
pub fn titles(v: &Volume, only: Option<&str>) -> Result<Vec<Title>, Refusal> {
    let mut names: Vec<String> = match only {
        Some(n) => vec![format!("BDMV/PLAYLIST/{}.MPLS", n.to_uppercase())],
        None => v.list("BDMV/PLAYLIST/", ".MPLS"),
    };
    names.sort();
    names.truncate(PLAYLISTS);
    let mut all: Vec<Playlist> = Vec::new();
    let mut found = false;
    let same = |a: &Playlist, b: &Playlist| {
        a.items.len() == b.items.len()
            && a.items
                .iter()
                .zip(&b.items)
                .all(|(a, b)| (&a.clips, a.from, a.to) == (&b.clips, b.from, b.to))
    };
    // One that shows the same clip over and over is a menu's background, or meant to mislead.
    let loops = |p: &Playlist| {
        let first = &p.items[0];
        let again = |i: &&Item| i.clips == first.clips && i.from == first.from;
        p.items.iter().filter(again).count() > 2
    };
    for n in names {
        let Some(p) = v.read(&n).and_then(|b| Playlist::parse(&b)) else {
            continue;
        };
        found = true;
        if only.is_some() || !loops(&p) && !all.iter().any(|o| same(o, &p)) {
            all.push(p);
        }
    }
    let mut out = Vec::new();
    for p in all.iter().filter(|p| p.length() > 0) {
        let Some(mut first) = p.title(v, 1) else {
            continue;
        };
        first.number = out.last().map_or(0, |t: &Title| t.number) + 1;
        let (number, angles) = (first.number, first.angles.min(9));
        out.push(first);
        for a in 2..=angles {
            out.extend(p.title(v, a).map(|t| Title { number, ..t }));
        }
    }
    if out.is_empty() {
        return Err(if found {
            Refusal::Damaged
        } else {
            Refusal::NoFilm
        });
    }
    Ok(out)
}

/// Whether the video of a title is encrypted: its packets are marked so, and only the first
/// of each unit of 32 can be told apart.
pub fn scrambled(v: &Volume, t: &Title) -> bool {
    t.spans.iter().take(8).any(|s| {
        let n = ((s.to - s.from) / (32 * PACKET)).min(20) * 32 * PACKET;
        v.read_at(&t.files[s.file], s.from, n as usize)
            .is_some_and(|b| {
                b.as_chunks::<6144>().0.iter().any(|u| {
                    u[0] & 0xC0 != 0 && (1..32).filter(|k| u[k * 192 + 4] == 0x47).count() < 8
                })
            })
    })
}
