//! Songs of games from before the General MIDI file was what they shipped, turned into
//! Standard MIDI Files: Miles Sound System's Extended MIDI (`.xmi`), Human Machine
//! Interfaces' SOS songs (`.hmi`, `.hmp`) and DMX's score of Doom and its kin (`.mus`).
//!
//! All of them hold ordinary channel messages at ticks of a fixed rate; what differs is how
//! the time between them is written, and that notes carry their length (all but MUS and HMP).

use std::ops::Range;

/// What the song is called by its maker, for `d` that is one.
pub fn sniff(d: &[u8]) -> Option<&'static str> {
    let form = |at: usize, id: &[u8]| {
        d.get(at..at + 4) == Some(b"FORM") && d.get(at + 8..at + 12) == Some(id)
    };
    if form(0, b"XDIR") || form(0, b"XMID") {
        return Some("Extended MIDI");
    }
    if d.starts_with(b"HMI-MIDISONG") {
        return Some("HMI");
    }
    if d.starts_with(b"HMIMIDIP") {
        return Some("HMP");
    }
    d.starts_with(b"MUS\x1A").then_some("MUS")
}

/// The song as a Standard MIDI File.
pub fn to_midi(d: &[u8]) -> Option<Vec<u8>> {
    match sniff(d)? {
        "Extended MIDI" => {
            let songs = events(d, 0..d.len(), 0);
            let tracks: Vec<Track> = songs.into_iter().map(|r| extended(&d[r])).collect();
            // One file may hold several songs: they play one after another.
            write(&tracks, if tracks.len() > 1 { 2 } else { 0 }, 120)
        }
        "HMI" => hmi(d),
        "HMP" => hmp(d),
        _ => write(&[doom(d)?], 0, 140),
    }
}

/// The most events of a song.
const MOST: usize = 2 << 20;

fn u16le(d: &[u8], at: usize) -> Option<usize> {
    let b = d.get(at..at + 2)?;
    Some(usize::from(u16::from_le_bytes([b[0], b[1]])))
}

fn u32le(d: &[u8], at: usize) -> Option<usize> {
    let b = d.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
}

/// Messages at their ticks, in any order.
#[derive(Default)]
struct Track {
    list: Vec<(u64, Vec<u8>)>,
    /// When it ends.
    end: u64,
}

impl Track {
    fn push(&mut self, tick: u64, message: &[u8]) {
        self.list.push((tick, message.to_vec()));
        self.end = self.end.max(tick);
    }

    /// A note that says how long it is.
    fn note(&mut self, tick: u64, status: u8, key: u8, vel: u8, length: u32) {
        self.push(tick, &[status, key, vel]);
        let off = tick + u64::from(length.max(1));
        self.push(off, &[0x80 | status & 15, key, 0]);
    }
}

/// A Standard MIDI File of `tracks` at `rate` ticks a second.
fn write(tracks: &[Track], format: u8, rate: u16) -> Option<Vec<u8>> {
    if tracks.is_empty() || rate == 0 || rate & 0x8000 != 0 {
        return None;
    }
    let mut f = b"MThd\0\0\0\x06\0".to_vec();
    f.push(format);
    f.extend(u16::try_from(tracks.len()).ok()?.to_be_bytes());
    f.extend(rate.to_be_bytes());
    for (n, t) in tracks.iter().enumerate() {
        let mut list: Vec<&(u64, Vec<u8>)> = t.list.iter().collect();
        // A key let go of when it is struck again is let go of first.
        list.sort_by_key(|(at, m)| (*at, m[0] & 0xF0 != 0x80));
        let mut out = Vec::new();
        if n == 0 {
            // A quarter is a second.
            out.extend([0, 0xFF, 0x51, 3, 0x0F, 0x42, 0x40]);
        }
        let mut last = 0;
        for (at, message) in list {
            length(&mut out, at - last);
            last = *at;
            out.extend(message);
        }
        length(&mut out, t.end - last);
        out.extend([0xFF, 0x2F, 0]);
        f.extend(b"MTrk");
        f.extend(u32::try_from(out.len()).ok()?.to_be_bytes());
        f.extend(out);
    }
    Some(f)
}

/// `n` as a MIDI variable length quantity (at most four bytes).
fn length(out: &mut Vec<u8>, n: u64) {
    let n = n.min(0x0FFF_FFFF);
    for k in (1..4).rev() {
        if n >> (7 * k) != 0 {
            out.push(0x80 | (n >> (7 * k)) as u8 & 0x7F);
        }
    }
    out.push(n as u8 & 0x7F);
}

/// Reads such a quantity.
fn quantity(d: &[u8], at: &mut usize) -> Option<u32> {
    let mut v = 0u32;
    for _ in 0..4 {
        let b = *d.get(*at)?;
        *at += 1;
        v = v << 7 | u32::from(b & 0x7F);
        if b & 0x80 == 0 {
            break;
        }
    }
    Some(v)
}

/// How many data bytes a channel message has.
fn needs(status: u8) -> usize {
    match status & 0xF0 {
        0xC0 | 0xD0 => 1,
        _ => 2,
    }
}

/// The `EVNT` chunks of every song in an Extended MIDI file.
fn events(d: &[u8], r: Range<usize>, deep: u8) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut at = r.start;
    while let Some(h) = d.get(at..at + 8).filter(|_| at + 8 <= r.end) {
        let size = u32::from_be_bytes([h[4], h[5], h[6], h[7]]) as usize;
        let body = at + 8..(at + 8).saturating_add(size).min(r.end);
        at = body.end + (size & 1);
        match &h[..4] {
            b"FORM" | b"CAT " if deep < 4 && body.len() >= 4 => {
                found.extend(events(d, body.start + 4..body.end, deep + 1));
            }
            b"EVNT" => found.push(body),
            _ => {}
        }
    }
    found
}

/// The messages of an Extended MIDI song, 120 ticks a second whatever tempo it names.
fn extended(d: &[u8]) -> Track {
    let mut t = Track::default();
    let mut tick = 0u64;
    let mut at = 0;
    // Where the running loops start, and how often each is played again.
    let mut loops: Vec<(usize, u8)> = Vec::new();
    while let Some(&b) = d.get(at) {
        at += 1;
        if t.list.len() > MOST {
            break;
        }
        if b < 0x80 {
            // Time is the sum of the bytes before a message.
            tick += u64::from(b);
            t.end = t.end.max(tick);
            continue;
        }
        if b >= 0xF0 {
            let kind = d.get(at).copied();
            at += usize::from(b == 0xFF);
            let Some(n) = quantity(d, &mut at) else { break };
            let Some(data) = d.get(at..at + n as usize) else {
                break;
            };
            at += n as usize;
            match (b, kind) {
                (0xFF, Some(0x2F)) => break,
                // (Not the tempo: the rate is fixed.)
                (0xFF, Some(k @ 1..=7)) => {
                    let mut m = vec![0xFF, k];
                    length(&mut m, u64::from(n));
                    m.extend(data);
                    t.push(tick, &m);
                }
                (0xF0, _) => {
                    let mut m = vec![0xF0];
                    length(&mut m, u64::from(n));
                    m.extend(data);
                    t.push(tick, &m);
                }
                _ => {}
            }
            continue;
        }
        let Some(m) = d.get(at..at + needs(b)) else {
            break;
        };
        at += needs(b);
        match (b & 0xF0, m) {
            (0x90, &[key, vel]) => {
                let Some(n) = quantity(d, &mut at) else { break };
                t.note(tick, b, key & 0x7F, vel & 0x7F, n);
            }
            // Loops; one without an end plays once and goes on.
            (0xB0, &[116, times]) => loops.push((at, times.max(1) - 1)),
            (0xB0, &[117, v]) => match loops.last_mut() {
                Some((start, left @ 1..)) if v >= 64 => {
                    *left -= 1;
                    at = *start;
                }
                _ => {
                    loops.pop();
                }
            },
            // The driver's own: channels locked, voices protected, calls to the game.
            (0xB0, &[110..=119, _]) => {}
            (_, &[a]) => t.push(tick, &[b, a & 0x7F]),
            (_, &[a, v]) => t.push(tick, &[b, a & 0x7F, v & 0x7F]),
            _ => {}
        }
    }
    t
}

/// Whether a track for the devices `list` names (up to a 0) is one for General MIDI.
fn for_midi(list: impl Iterator<Item = usize>) -> bool {
    let mut any = false;
    for d in list.take_while(|d| *d != 0) {
        any = true;
        // General MIDI, an MPU-401 and the AWE32; others are FM synthesisers and the MT-32.
        if matches!(d, 0xA000 | 0xA001 | 0xA008) {
            return true;
        }
    }
    !any
}

/// The tracks for General MIDI, or all of them when none is.
fn chosen(list: Vec<(bool, Track)>) -> Vec<Track> {
    let any = list.iter().any(|t| t.0 && !t.1.list.is_empty());
    let mut list: Vec<Track> = list
        .into_iter()
        .filter(|t| t.0 || !any)
        .map(|t| t.1)
        .collect();
    list.retain(|t| !t.list.is_empty());
    list
}

fn hmi(d: &[u8]) -> Option<Vec<u8>> {
    let rate = u16le(d, 0xD4)?;
    let count = u16le(d, 0xE4)?;
    let table = u32le(d, 0xE8)?;
    let start = |n: usize| u32le(d, table.checked_add(n * 4)?);
    let mut tracks = Vec::new();
    for n in 0..count.min(256) {
        let Some(from) =
            start(n).filter(|&s| d.get(s..s.saturating_add(13)) == Some(b"HMI-MIDITRACK"))
        else {
            continue;
        };
        let to = start(n + 1).filter(|&e| n + 1 < count && e > from);
        let to = to.unwrap_or(d.len()).min(d.len());
        let Some(body) = u32le(d, from + 0x57).and_then(|s| d.get(from.checked_add(s)?..to)) else {
            continue;
        };
        let devices = (0..8).map_while(|k| u16le(d, from + 0x99 + k * 2));
        tracks.push((for_midi(devices), human(body, true)));
    }
    write(&chosen(tracks), 1, u16::try_from(rate).ok()?)
}

fn hmp(d: &[u8]) -> Option<Vec<u8>> {
    let mut at = match d.get(8..14)? {
        b"013195" => 0x388,
        v if v[0] == 0 => 0x308,
        _ => return None,
    };
    let count = u32le(d, 0x30)?;
    let rate = u32le(d, 0x38)?;
    let mut tracks = Vec::new();
    for n in 0..count.min(256) {
        // Its number, its size with these twelve bytes, and the channel.
        let Some(size) = u32le(d, at + 4).filter(|s| *s >= 12) else {
            break;
        };
        let end = at.saturating_add(size).min(d.len());
        let devices = (0..5).map_while(|k| u32le(d, 0x94 + n * 20 + k * 4));
        let Some(body) = d.get(at + 12..end) else {
            break;
        };
        tracks.push((for_midi(devices), human(body, false)));
        at = end;
    }
    write(&chosen(tracks), 1, u16::try_from(rate).ok()?)
}

/// The messages of an HMI track (`long`: with lengths at the notes) or an HMP one.
fn human(d: &[u8], long: bool) -> Track {
    let time = |at: &mut usize| {
        if long {
            return quantity(d, at);
        }
        // Lowest bits first, the last byte marked.
        let mut v = 0u32;
        for k in 0..4 {
            let b = *d.get(*at)?;
            *at += 1;
            v |= u32::from(b & 0x7F) << (7 * k);
            if b & 0x80 != 0 {
                break;
            }
        }
        Some(v)
    };
    let mut t = Track::default();
    let (mut at, mut tick, mut status) = (0, 0u64, 0u8);
    let mut one = |t: &mut Track| -> Option<()> {
        tick += u64::from(time(&mut at)?);
        t.end = t.end.max(tick);
        let first = *d.get(at)?;
        match first {
            0xFE if long => {
                // Marks of the driver's: branches and loops.
                at += match d.get(at + 1)? {
                    0x10 => 9 + usize::from(*d.get(at + 4)?),
                    0x12 | 0x14 => 4,
                    0x13 | 0x15 => 8,
                    _ => return None,
                };
                return Some(());
            }
            0xF0 | 0xF7 | 0xFF => {
                let kind = d.get(at + 1).copied();
                at += 1 + usize::from(first == 0xFF);
                let n = time(&mut at)? as usize;
                let data = d.get(at..at + n)?;
                at += n;
                match (first, kind) {
                    (0xFF, Some(0x2F)) => return None,
                    (0xFF, Some(0x51)) if n == 3 => {
                        t.push(tick, &[0xFF, 0x51, 3, data[0], data[1], data[2]]);
                    }
                    (0xF0, _) => {
                        let mut m = vec![0xF0];
                        length(&mut m, n as u64);
                        m.extend(data);
                        t.push(tick, &m);
                    }
                    _ => {}
                }
                return Some(());
            }
            0xF1..=0xFE => {
                at += 1 + match first {
                    0xF2 => 2,
                    0xF1 | 0xF3 => 1,
                    _ => 0,
                };
                return Some(());
            }
            0x80..=0xEF => {
                status = first;
                at += 1;
            }
            _ if status == 0 => return None,
            _ => {}
        }
        let m = d.get(at..at + needs(status))?;
        at += needs(status);
        match *m {
            [key, vel] if long && status & 0xF0 == 0x90 => {
                let n = time(&mut at)?;
                t.note(tick, status, key & 0x7F, vel & 0x7F, n);
            }
            [a] => t.push(tick, &[status, a & 0x7F]),
            [a, v] => t.push(tick, &[status, a & 0x7F, v & 0x7F]),
            _ => {}
        }
        Some(())
    };
    while t.list.len() <= MOST && one(&mut t).is_some() {}
    t
}

/// The messages of a Doom song, 140 ticks a second.
fn doom(d: &[u8]) -> Option<Track> {
    let (size, start) = (u16le(d, 4)?, u16le(d, 6)?);
    let d = d.get(start..(start + size).min(d.len()))?;
    let mut t = Track::default();
    let mut tick = 0u64;
    let mut at = 0;
    let mut loud = [127u8; 16];
    let next = |at: &mut usize| {
        let b = d.get(*at).copied();
        *at += 1;
        b
    };
    while let Some(first) = next(&mut at) {
        let from = usize::from(first & 15);
        // The last channel plays the drums, on the tenth of General MIDI.
        let c = match from as u8 {
            15 => 9,
            c @ 9.. => c + 1,
            c => c,
        };
        let done = match first >> 4 & 7 {
            0 => next(&mut at).map(|key| t.push(tick, &[0x80 | c, key & 0x7F, 0])),
            1 => next(&mut at).map(|key| {
                if key & 0x80 != 0 {
                    loud[from] = next(&mut at).unwrap_or(127) & 0x7F;
                }
                // (A volume of 0 would let go of the key.)
                t.push(tick, &[0x90 | c, key & 0x7F, loud[from].max(1)]);
            }),
            2 => next(&mut at).map(|v| t.push(tick, &[0xE0 | c, (v & 1) << 6, v >> 1])),
            3 => next(&mut at).map(|n| {
                if let Some(&cc) = [120, 123, 126, 127, 121].get(usize::from(n).wrapping_sub(10)) {
                    t.push(tick, &[0xB0 | c, cc, 0]);
                }
            }),
            4 => next(&mut at).zip(next(&mut at)).map(|(n, v)| {
                let v = v & 0x7F;
                match n {
                    0 => t.push(tick, &[0xC0 | c, v]),
                    1..=9 => {
                        let cc = [0, 1, 7, 10, 11, 91, 93, 64, 67][usize::from(n) - 1];
                        t.push(tick, &[0xB0 | c, cc, v]);
                    }
                    _ => {}
                }
            }),
            5 => Some(()),
            7 => next(&mut at).map(|_| ()),
            _ => None,
        };
        if done.is_none() || t.list.len() > MOST {
            break;
        }
        if first & 0x80 != 0 {
            tick += u64::from(quantity(d, &mut at)?);
            t.end = tick;
        }
    }
    Some(t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::smf::{self, Kind, Song};

    /// Keys as they are struck and let go of, with their milliseconds and channel.
    fn keys(s: &Song) -> Vec<(u64, u8, i16)> {
        let of = |e: &smf::Event| match e.kind {
            Kind::NoteOn { key, .. } => Some((e.us / 1000, e.channel, i16::from(key))),
            Kind::NoteOff { key } => Some((e.us / 1000, e.channel, -i16::from(key))),
            _ => None,
        };
        s.events.iter().filter_map(of).collect()
    }

    fn read(d: &[u8]) -> Song {
        assert!(smf::is_midi(d));
        for n in 0..d.len() {
            let _ = smf::parse(&d[..n]);
        }
        smf::parse(d).unwrap()
    }

    fn chunk(id: &[u8], body: &[&[u8]]) -> Vec<u8> {
        let body = body.concat();
        let mut c = id.to_vec();
        c.extend((body.len() as u32).to_be_bytes());
        c.extend(&body);
        c.resize(c.len().next_multiple_of(2), 0);
        c
    }

    #[test]
    fn miles() {
        // A note of 120 ticks, a loop of three short ones, and one after 127 + 113 ticks.
        let song = [
            &[0xC1, 40, 0x91, 60, 100, 120, 60][..],
            &[0xB1, 116, 3, 0x91, 62, 90, 10, 12, 0xB1, 117, 127],
            &[0x7F, 113, 0x91, 64, 80, 0x82, 0x00],
            &[0xFF, 0x51, 3, 1, 2, 3, 0xFF, 0x2F, 0],
        ]
        .concat();
        let one = |s: &[u8]| {
            chunk(
                b"FORM",
                &[b"XMID", &chunk(b"TIMB", &[&[0; 2]]), &chunk(b"EVNT", &[s])],
            )
        };
        let mut file = chunk(b"FORM", &[b"XDIR", &chunk(b"INFO", &[&[2, 0]])]);
        file.extend(chunk(
            b"CAT ",
            &[
                b"XMID",
                &one(&song),
                &one(&[0x99, 35, 99, 60, 0xFF, 0x2F, 0]),
            ],
        ));
        assert_eq!(sniff(&file), Some("Extended MIDI"));
        let s = read(&file);
        let first = [
            (0, 1, 60),
            (500, 1, 62),
            (583, 1, -62),
            (600, 1, 62),
            (683, 1, -62),
            (700, 1, 62),
            (783, 1, -62),
            (1000, 1, -60),
            (2800, 1, 64),
        ];
        let k = keys(&s);
        assert_eq!(k[..9], first);
        // The next song follows.
        assert_eq!(k[9], (2800 + 2133, 1, -64));
        assert_eq!(k[10..], [(4933, 9, 35), (5433, 9, -35)]);
        assert_eq!(s.drums, 1 << 9);
    }

    #[test]
    fn human_machine_interfaces() {
        let long = [
            0, 0x90, 60, 100, 0x81, 0x00, 60, 62, 100, 30, 0, 0xFE, 0x12, 1, 2, 60, 0xFF, 0x2F, 0,
        ];
        let track = |device: u16, notes: &[u8]| {
            let mut t = b"HMI-MIDITRACK".to_vec();
            t.resize(0x57, 0);
            t.extend(0xA9u32.to_le_bytes());
            t.resize(0x99, 0);
            t.extend(device.to_le_bytes());
            t.resize(0xA9, 0);
            t.extend(notes);
            t
        };
        let mut d = b"HMI-MIDISONG061595".to_vec();
        d.resize(0xD4, 0);
        d.extend(120u16.to_le_bytes());
        d.resize(0xE4, 0);
        d.extend(2u16.to_le_bytes());
        d.resize(0xE8, 0);
        d.extend(0xECu32.to_le_bytes());
        let (a, b) = (track(0xA000, &long), track(0xA002, &long));
        d.extend(0xF4u32.to_le_bytes());
        d.extend((0xF4 + a.len() as u32).to_le_bytes());
        d.extend(a);
        d.extend(b);
        // The track for FM synthesisers is not played too.
        let k = keys(&read(&d));
        assert_eq!(k, [(0, 0, 60), (500, 0, 62), (750, 0, -62), (1066, 0, -60)]);

        let short = [
            0x80, 0x90, 60, 100, 0x3C, 0x80, 60, 0, 0x80, 0xFF, 0x2F, 0x80,
        ];
        let mut p = b"HMIMIDIP".to_vec();
        p.resize(0x308, 0);
        p[0x30] = 1;
        p[0x38] = 120;
        p.extend([0, 0, 0, 0, 24, 0, 0, 0, 0, 0, 0, 0]);
        p.extend(short);
        assert_eq!(keys(&read(&p)), [(0, 0, 60), (500, 0, -60)]);
    }

    #[test]
    fn doom_songs() {
        let score = [
            &[0x40, 0, 30, 0x1F, 36, 0x9A, 0x80 | 60, 100, 70][..],
            &[0x0F, 36, 0x8A, 60, 0x81, 0x0C, 0x60],
        ]
        .concat();
        let mut d = b"MUS\x1A".to_vec();
        for v in [score.len() as u16, 18, 1, 0, 1, 0, 30] {
            d.extend(v.to_le_bytes());
        }
        d.extend(score);
        let s = read(&d);
        let k = keys(&s);
        assert_eq!(k, [(0, 9, 36), (0, 11, 60), (500, 9, -36), (500, 11, -60)]);
        assert_eq!(s.events[0].kind, Kind::Program(30));
    }
}
