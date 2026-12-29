//! Video CD and Super Video CD: every track after the first is one MPEG programme stream,
//! and `VCD/ENTRIES.VCD` lists the places one can jump to.
//!
//! A CD's film sectors carry more than the 2048 bytes a disc image usually keeps of each, so
//! a film is there only in whole-sector images (`.bin`) and in the files Windows makes of
//! the tracks (`.DAT`, those sectors behind a RIFF header).

use super::{Chapter, Kind, Refusal, Span, Title, Volume};

/// Bytes of a whole sector.
pub const SECTOR: u64 = 2352;
/// What is read of a track's ends to learn its times.
const EDGE: u64 = 512 << 10;

fn bcd(b: u8) -> u64 {
    u64::from(b >> 4) * 10 + u64::from(b & 15)
}

/// The places one can jump to: their track, and their sector on the disc.
fn entries(b: &[u8]) -> Vec<(u64, u64)> {
    if !b.starts_with(b"ENTRY") {
        return Vec::new();
    }
    let count = b
        .get(10..12)
        .map_or(0, |n| usize::from(n[0]) << 8 | usize::from(n[1]));
    let list = b.get(12..).unwrap_or_default().as_chunks::<4>().0;
    let list = list.iter().take(count.min(500));
    // Times on the disc, whose first two seconds come before its first sector.
    let sector = |e: &[u8; 4]| ((bcd(e[1]) * 60 + bcd(e[2])) * 75 + bcd(e[3])).checked_sub(150);
    list.filter_map(|e| Some((bcd(e[0]), sector(e)?))).collect()
}

pub fn titles(v: &Volume) -> Result<Vec<Title>, Refusal> {
    let mut files: Vec<String> = ["MPEGAV/", "MPEG2/"]
        .iter()
        .flat_map(|d| [".DAT", ".MPG"].map(|e| v.list(d, e)))
        .flatten()
        .collect();
    files.sort_unstable();
    let list = ["VCD/ENTRIES.VCD", "SVCD/ENTRIES.SVD"].iter();
    let list = list.filter_map(|n| v.read(n)).next();
    let list = list.map_or_else(Vec::new, |b| entries(&b));
    let mut out = Vec::new();
    for (i, file) in files.into_iter().enumerate() {
        let Some(len) = v.raw_len(&file).filter(|&n| n > SECTOR) else {
            continue;
        };
        let (head, whole) = match v.raw_at(&file, 0, 12) {
            Some(b) if b.starts_with(b"RIFF") => (44, true),
            Some(b) => (0, b[..2] == [0, 0xFF]),
            None => continue,
        };
        let edge = EDGE.min(len) as usize;
        let first = v.raw_at(&file, 0, edge).unwrap_or_default();
        let last = v.raw_at(&file, len - edge as u64, edge);
        let last = last.unwrap_or_default();
        let clock = |b: &[u8], last: bool| crate::ps::clock_in(b, last);
        let (Some(from), Some(to)) = (clock(&first, false), clock(&last, true)) else {
            continue;
        };
        // The track's number, from its file's name (`AVSEQ01`: the disc's second track).
        let digits: String = file.chars().rev().skip(4).take(2).collect();
        let digits: String = digits.chars().rev().collect();
        let track = digits.parse().unwrap_or(i as u64 + 1) + 1;
        let mine: Vec<u64> = list.iter().filter(|e| e.0 == track).map(|e| e.1).collect();
        let size = if whole { SECTOR } else { 2048 };
        let length_us = (to - from).max(0) * 100 / 9;
        // Counted from the track's start, which only an image tells; the first place is near.
        let start = v.sector(&file).or(mine.first().copied()).unwrap_or(0);
        let chapters = mine
            .iter()
            .filter_map(|&at| {
                let at = head + at.checked_sub(start)? * size;
                // About when: as far into the time as into the bytes.
                let us = i128::from(at) * i128::from(length_us) / i128::from(len);
                (at < len).then_some(Chapter {
                    span: 0,
                    at,
                    us: us as i64,
                })
            })
            .collect();
        out.push(Title {
            kind: Kind::Vcd,
            number: i as u32 + 1,
            angle: 1,
            angles: 1,
            length_us,
            files: vec![file],
            spans: vec![Span {
                file: 0,
                from: 0,
                to: len,
            }],
            chapters,
            ..Title::default()
        });
    }
    if out.is_empty() {
        return Err(Refusal::NoFilm);
    }
    Ok(out)
}
