//! DVD-Video: the `.IFO` files say which stretches (cells) of a title set's `.VOB` files make
//! a title, in which order, where its chapters begin, the languages of its sound and
//! subtitles and the subtitles' colours.
//!
//! Menus and the programs behind their buttons are not run; every title can be chosen
//! instead, and every camera angle of one is a title of its own.

use super::{Chapter, Kind, Note, Refusal, Span, Stream, Title, Volume};

const SECTOR: u64 = 2048;
/// Interleaved pieces followed in one cell.
const PIECES: usize = 100_000;

fn b16(b: &[u8], at: usize) -> usize {
    b.get(at..at + 2)
        .map_or(0, |b| usize::from(u16::from_be_bytes([b[0], b[1]])))
}

fn b32(b: &[u8], at: usize) -> usize {
    b.get(at..at + 4)
        .map_or(0, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize)
}

/// A playback time: hours, minutes, seconds and frames in decimal digits.
fn time_us(b: &[u8]) -> i64 {
    let Some(&[h, m, s, f]) = b.get(..4) else {
        return 0;
    };
    let digits = |x: u8| i64::from(x >> 4) * 10 + i64::from(x & 15);
    let frames = digits(f & 0x3F);
    let frame = if f >> 6 == 3 {
        frames * 1_001_000 / 30
    } else {
        frames * 40_000
    };
    ((digits(h) * 60 + digits(m)) * 60 + digits(s)) * 1_000_000 + frame
}

/// A table of a file, at the sector its header names at `at`.
fn table(ifo: &[u8], at: usize) -> Option<&[u8]> {
    let sector = b32(ifo, at);
    (sector > 0)
        .then(|| ifo.get(sector * SECTOR as usize..))
        .flatten()
}

/// A title set.
struct Set {
    number: u32,
    ifo: Vec<u8>,
    /// Its title `.VOB` files and how long each is.
    vobs: Vec<(String, u64)>,
}

impl Set {
    fn open(v: &Volume, number: u32) -> Option<Set> {
        let name = |k: u32, ext: &str| format!("VIDEO_TS/VTS_{number:02}_{k}.{ext}");
        let ifo = ["IFO", "BUP"].iter().find_map(|e| {
            v.read(&name(0, e))
                .filter(|b| b.starts_with(b"DVDVIDEO-VTS"))
        })?;
        let vobs = (1..10)
            .map_while(|k| {
                let n = name(k, "VOB");
                Some((v.len(&n)?, n))
            })
            .map(|(len, n)| (n, len))
            .collect();
        Some(Set { number, ifo, vobs })
    }

    /// The bytes `from..to` of the title `.VOB` files taken as one, in each.
    fn spans(&self, from: u64, to: u64, out: &mut Vec<Span>) {
        let mut start = 0;
        for (i, (_, len)) in self.vobs.iter().enumerate() {
            let (a, b) = (from.max(start), to.min(start + len));
            if a < b {
                let new = Span {
                    file: i,
                    from: a - start,
                    to: b - start,
                };
                match out.last_mut() {
                    Some(l) if l.file == i && l.to == new.from => l.to = new.to,
                    _ => out.push(new),
                }
            }
            start += len;
        }
    }

    /// The navigation pack at a sector: where its piece of interleaved video ends and the
    /// next one starts, counted from it. `None` when it is not interleaved.
    fn piece(&self, v: &Volume, sector: u64) -> Option<(u64, Option<u64>)> {
        let mut at = Vec::new();
        self.spans(sector * SECTOR, (sector + 1) * SECTOR, &mut at);
        let s = at.first()?;
        let b = v.read_at(&self.vobs[s.file].0, s.from, SECTOR as usize)?;
        // Private stream 2, the data search information.
        if b.get(0x400..0x404)? != [0, 0, 1, 0xBF] || b[0x406] != 1 {
            return None;
        }
        let d = &b[0x407..];
        if b16(d, 32) & 0x4000 == 0 {
            return None;
        }
        let next = b32(d, 38) as u64;
        let more = !matches!(next, 0 | 0xFFFF_FFFF | 0x7FFF_FFFF);
        Some((b32(d, 34) as u64, more.then_some(next)))
    }

    /// One title: the program chains its chapters name, seen from one camera angle.
    fn title(&self, v: &Volume, nth: usize, number: u32, angle: usize) -> Option<Title> {
        let chapters = table(&self.ifo, 0xC8)?;
        let count = b16(chapters, 0);
        if nth == 0 || nth > count {
            return None;
        }
        let from = b32(chapters, 8 + 4 * (nth - 1));
        let to = if nth < count {
            b32(chapters, 8 + 4 * nth)
        } else {
            b32(chapters, 4) + 1
        };
        // (Program chain, program), numbered from 1.
        let parts: Vec<(usize, usize)> = chapters
            .get(from..to.min(chapters.len()))?
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| (b16(c, 0), b16(c, 2)))
            .take(999)
            .collect();
        let mut t = Title {
            kind: Kind::Dvd,
            number,
            angle,
            angles: 1,
            files: self.vobs.iter().map(|x| x.0.clone()).collect(),
            ..Title::default()
        };
        let pgcs = table(&self.ifo, 0xCC)?;
        let mut done: Vec<usize> = Vec::new();
        for &(pgcn, _) in &parts {
            if done.contains(&pgcn) || pgcn == 0 || pgcn > b16(pgcs, 0) {
                continue;
            }
            done.push(pgcn);
            let pgc = pgcs.get(b32(pgcs, 8 + 8 * (pgcn - 1) + 4)..)?;
            self.chain(v, &mut t, pgc, angle, |program| {
                parts.contains(&(pgcn, program))
            });
            if done.len() == 1 {
                self.streams(&mut t, pgc);
            }
        }
        (!t.spans.is_empty()).then_some(t)
    }

    /// Adds a program chain's cells. `marks`: whether a chapter starts with a program.
    fn chain(
        &self,
        v: &Volume,
        t: &mut Title,
        pgc: &[u8],
        angle: usize,
        marks: impl Fn(usize) -> bool,
    ) {
        let programs = usize::from(pgc.get(2).copied().unwrap_or(0));
        let cells = usize::from(pgc.get(3).copied().unwrap_or(0));
        let map = b16(pgc, 0xE6);
        let list = b16(pgc, 0xE8);
        if list == 0 {
            return;
        }
        let first = |p: usize| pgc.get(map + p).copied().map_or(0, usize::from);
        // The place in a block of angles.
        let mut seat = 0;
        for c in 0..cells {
            let Some(cell) = pgc.get(list + 24 * c..list + 24 * (c + 1)) else {
                break;
            };
            seat = match cell[0] >> 6 {
                0 => 0,
                1 => 1,
                _ => seat + 1,
            };
            t.angles = t.angles.max(seat);
            let program = (0..programs).find(|&p| map > 0 && first(p) == c + 1);
            if program.is_some_and(|p| marks(p + 1)) {
                t.chapters.push(Chapter {
                    span: t.spans.len(),
                    at: 0,
                    us: t.length_us,
                });
            }
            if seat > 0 {
                // A block with fewer angles shows its first.
                let has = self.seats(pgc, list, c + 1 - seat, cells);
                if seat != if has >= angle { angle } else { 1 } {
                    continue;
                }
            }
            let (from, last) = (b32(cell, 8) as u64, b32(cell, 20) as u64);
            if last < from {
                continue;
            }
            let before = t.spans.len();
            // Where this cell begins, should it go on in the span before it.
            let mut spans = Vec::new();
            if cell[0] & 4 != 0 {
                let mut at = from;
                for _ in 0..PIECES {
                    let Some((end, next)) = self.piece(v, at) else {
                        // Not interleaved after all, or damaged: the rest as it lies.
                        self.spans(at * SECTOR, (last + 1) * SECTOR, &mut spans);
                        break;
                    };
                    let to = (at + end).min(last) + 1;
                    self.spans(at * SECTOR, to * SECTOR, &mut spans);
                    match next.map(|n| at + n) {
                        Some(n) if n <= last && n > at => at = n,
                        _ => break,
                    }
                }
            } else {
                self.spans(from * SECTOR, (last + 1) * SECTOR, &mut spans);
            }
            let mut rest = spans.into_iter();
            if let Some(s) = rest.next() {
                match t.spans.last_mut() {
                    Some(l) if l.file == s.file && l.to == s.from => {
                        for ch in &mut t.chapters {
                            if ch.span == before {
                                (ch.span, ch.at) = (before - 1, l.to - l.from);
                            }
                        }
                        l.to = s.to;
                    }
                    _ => t.spans.push(s),
                }
            }
            t.spans.extend(rest);
            t.length_us += time_us(&cell[4..]);
        }
        let n = t.spans.len();
        t.chapters.retain(|c| c.span < n);
    }

    /// How many angles the block of cells beginning with cell `c` has.
    fn seats(&self, pgc: &[u8], list: usize, c: usize, cells: usize) -> usize {
        let kind = |c: usize| pgc.get(list + 24 * c).map_or(0, |b| b >> 6);
        1 + (c + 1..cells).take_while(|&c| kind(c) > 1).count()
    }

    /// The sound and subtitle streams a program chain uses.
    fn streams(&self, t: &mut Title, pgc: &[u8]) {
        let ifo = &self.ifo;
        let wide = ifo.get(0x200).is_some_and(|b| b >> 2 & 3 == 3);
        let lang = |a: &[u8]| {
            let c = [a[2], a[3]];
            c.iter()
                .all(u8::is_ascii_lowercase)
                .then(|| String::from_utf8_lossy(&c).into_owned())
        };
        for i in 0..b16(ifo, 0x202).min(8) {
            let (Some(a), used) = (ifo.get(0x204 + 8 * i..0x20C + 8 * i), b16(pgc, 0xC + 2 * i))
            else {
                break;
            };
            if used & 0x8000 == 0 {
                continue;
            }
            let n = (used >> 8 & 7) as u64;
            let id = match a[0] >> 5 {
                0 => 0xBD80 + n,
                2 | 3 => 0xC000 + (n << 8),
                4 => 0xBDA0 + n,
                6 => 0xBD88 + n,
                _ => continue,
            };
            t.sounds.push(Stream {
                id,
                lang: (a[0] >> 2 & 3 == 1).then(|| lang(a)).flatten(),
                note: match a[5] {
                    2 => Note::Described,
                    3 | 4 => Note::Commentary,
                    _ => Note::None,
                },
                default: t.sounds.is_empty(),
            });
        }
        for i in 0..b16(ifo, 0x254).min(32) {
            let (Some(a), used) = (
                ifo.get(0x256 + 6 * i..0x25C + 6 * i),
                b32(pgc, 0x1C + 4 * i),
            ) else {
                break;
            };
            if used & 0x8000_0000 == 0 {
                continue;
            }
            let n = if wide { used >> 16 } else { used >> 24 } & 0x1F;
            t.words.push(Stream {
                id: 0xBD20 + n as u64,
                lang: (a[0] & 3 == 1).then(|| lang(a)).flatten(),
                note: match a[5] {
                    5..=7 => Note::Captions,
                    9 => Note::Forced,
                    13..=15 => Note::Commentary,
                    _ => Note::None,
                },
                default: false,
            });
        }
        t.palette = (0..16)
            .map(|i| {
                let c = pgc.get(0xA4 + 4 * i..0xA8 + 4 * i).unwrap_or(&[0; 4]);
                rgb(c[1], c[2], c[3])
            })
            .collect();
    }
}

/// A colour of studio range BT.601: luma, red and blue difference.
fn rgb(y: u8, cr: u8, cb: u8) -> [u8; 3] {
    let y = 1.164_383 * (f32::from(y) - 16.0);
    let (r, b) = (f32::from(cr) - 128.0, f32::from(cb) - 128.0);
    [
        y + 1.596_027 * r,
        y - 0.812_968 * r - 0.391_762 * b,
        y + 2.017_232 * b,
    ]
    .map(|v| v.round().clamp(0.0, 255.0) as u8)
}

/// The title sets opened so far.
struct Sets<'a> {
    volume: &'a Volume,
    open: Vec<Set>,
}

impl Sets<'_> {
    fn get(&mut self, number: u32) -> Option<&Set> {
        let at = self.open.iter().position(|s| s.number == number);
        if at.is_none() {
            self.open.push(Set::open(self.volume, number)?);
        }
        self.open.get(at.unwrap_or(self.open.len() - 1))
    }
}

/// The titles of the disc, or of the title set `only`.
pub fn titles(v: &Volume, only: Option<u32>) -> Result<Vec<Title>, Refusal> {
    let mut sets = Sets {
        volume: v,
        open: Vec::new(),
    };
    // (Title set, which of its titles.)
    let mut list: Vec<(u32, usize)> = Vec::new();
    let whole = ["IFO", "BUP"].iter().find_map(|e| {
        v.read(&format!("VIDEO_TS/VIDEO_TS.{e}"))
            .filter(|b| b.starts_with(b"DVDVIDEO-VMG"))
    });
    if let Some(t) = whole.as_ref().and_then(|w| table(w, 0xC4))
        && only.is_none()
    {
        let rows = t.get(8..).unwrap_or_default().as_chunks::<12>().0;
        let rows = rows.iter().take(b16(t, 0).min(99));
        list.extend(rows.map(|r| (u32::from(r[6]), usize::from(r[7]))));
    }
    if list.is_empty() {
        for n in only.map_or(1..=99, |n| n..=n) {
            if let Some(set) = sets.get(n) {
                let count = table(&set.ifo, 0xC8).map_or(0, |t| b16(t, 0));
                list.extend((1..=count.min(99)).map(|k| (n, k)));
            }
        }
    }
    let mut out = Vec::new();
    for (i, &(n, nth)) in list.iter().enumerate() {
        let number = i as u32 + 1;
        let Some(set) = sets.get(n) else { continue };
        let Some(first) = set.title(v, nth, number, 1) else {
            continue;
        };
        let angles = first.angles.min(9);
        out.push(first);
        for a in 2..=angles {
            out.extend(set.title(v, nth, number, a));
        }
    }
    if out.is_empty() {
        return Err(match list.is_empty() {
            true => Refusal::NoFilm,
            false => Refusal::Damaged,
        });
    }
    Ok(out)
}

/// Whether the video of a title is scrambled (packs whose payload is marked so).
pub fn scrambled(v: &Volume, t: &Title) -> bool {
    let whole: u64 = t.spans.iter().map(|s| s.to - s.from).sum();
    (0..12).any(|k| {
        let mut at = whole / 12 * k / SECTOR * SECTOR;
        let Some(s) = t.spans.iter().find(|s| {
            let n = s.to - s.from;
            let here = at < n;
            if !here {
                at -= n;
            }
            here
        }) else {
            return false;
        };
        let size = (s.to - s.from - at).min(256 * SECTOR) as usize;
        let Some(b) = v.read_at(&t.files[s.file], s.from + at, size) else {
            return false;
        };
        b.as_chunks::<{ SECTOR as usize }>().0.iter().any(|p| {
            p.starts_with(&[0, 0, 1, 0xBA])
                && p[14..17] == [0, 0, 1]
                && matches!(p[17], 0xBD | 0xC0..=0xEF)
                && p[20] >> 6 == 2
                && p[20] >> 4 & 3 != 0
        })
    })
}
