//! MPEG programme streams (MPEG-1 system streams and MPEG-2 programme streams: `.mpg`,
//! `.mpeg`, `.vob`, `.mod`, `.tod`, `.vro`, `.m2p`) and bare MPEG-1/2 video elementary streams
//! (`.m1v`, `.m2v`, `.mpv`) into the same [`Movie`] the MP4 demuxer gives.
//!
//! Recorders of surveillance cameras write H.264 and HEVC into them ([`nal`]), with
//! telephone sound the programme stream map names.
//!
//! - Pack headers of either version, system headers, padding and DVD navigation packs are
//!   walked by their lengths; the first video stream (0xE0–0xEF) and one sound stream are
//!   taken: AC-3 in private stream 1 first (a DVD's first audio stream), else MPEG audio
//!   (0xC0–0xDF), DVD LPCM or DTS. [`audio_tracks`] lists all of them, [`subtitles`] a
//!   DVD's sub-pictures.
//! - The clock may start again in the middle: a DVD title in several parts, files joined end
//!   to end. The times after it go on from those before ([`Runs`]).
//! - Video samples are pictures, cut at start codes across PES packets (a field pair is one
//!   sample): a PES packet's PTS belongs to the first picture that starts in it, and pictures
//!   without one are timed from their GOP's temporal references.
//! - Sound samples are PES packets.
//!
//! A sample is located by the file offset of the PES packet it starts in, with the offset into
//! that packet's payload in the top 16 bits of [`Sample::offset`] (files are far below 2^48
//! bytes); [`PsLayout::read`] gathers its bytes from that packet on.

use std::collections::{BTreeMap, BTreeSet};

mod nal;

use crate::disc;
use crate::extras::{Packet as SubPacket, SubStream, TrackInfo};
use crate::mp4::{
    AudioCodec, AudioTrack, Codec, Edit, Error, Layout, MAX_SAMPLES, Movie, Result, Sample,
    VideoTrack,
};

const PACK: u8 = 0xBA;
const END: u8 = 0xB9;
const PRIVATE1: u8 = 0xBD;
/// Bytes of a file read at both ends to describe it without its sample table.
const EDGE: usize = 4 << 20;
const SKIP_SHIFT: u32 = 48;
/// The pieces an elementary stream is cut into (offsets in a piece fit 16 bits).
const ES_PIECE: usize = 1 << 16;

fn bad(s: impl Into<String>) -> Error {
    Error::Malformed(s.into())
}

/// Where a programme stream track's samples are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PsLayout {
    pub stream: u8,
    /// Private stream 1 substream (0 for none).
    pub sub: u8,
    /// H.264 or HEVC, read as length-prefixed units.
    pub nal: bool,
}

impl PsLayout {
    fn new(stream: u8, sub: u8) -> PsLayout {
        PsLayout {
            stream,
            sub,
            nal: false,
        }
    }
}

/// Whether `head` starts a programme stream (a pack header) or a bare MPEG-1/2 video
/// stream (a sequence header).
pub fn sniff(head: &[u8]) -> bool {
    let pack = |head: &[u8]| {
        head.starts_with(&[0, 0, 1, PACK]) && head.len() > 4 && matches!(head[4] >> 4, 2 | 4..=7)
    };
    // Hikvision's recorders put 40 bytes of their own ahead.
    pack(head)
        || head.starts_with(b"IMKH") && head.get(40..).is_some_and(pack)
        || disc::kind(head) == Some(disc::Kind::Dvd)
        || specular_decode::cd_film(head)
        || sniff_es(head)
}

/// A bare MPEG-1/2 video stream: a sequence header with a plausible size first. Zero bytes
/// may come before it (stuffing before a start code, ISO/IEC 13818-2 5.3; Sony's
/// conformance stream sony-ct3.bs has ten).
fn sniff_es(head: &[u8]) -> bool {
    let zeros = head.iter().take(256).take_while(|&&b| b == 0).count();
    let Some(head) = zeros.checked_sub(2).and_then(|z| head.get(z..)) else {
        return false;
    };
    head.starts_with(&[0, 0, 1, 0xB3])
        && head.len() >= 8
        && (u16::from(head[4]) << 4 | u16::from(head[5] >> 4)) > 0
        && (u16::from(head[5] & 15) << 8 | u16::from(head[6])) > 0
}

/// One packet of the stream: its start code and where it ends.
struct Packet {
    code: u8,
    at: usize,
    end: usize,
}

/// The packet at `at` (which holds a start code), or the next start code after damage.
fn packet(data: &[u8], at: usize) -> Option<Packet> {
    let b = data.get(at..at + 6)?;
    if b[..3] != [0, 0, 1] {
        return None;
    }
    let code = b[3];
    let end = match code {
        PACK => {
            let m = *data.get(at + 4)?;
            if m >> 6 == 1 {
                at + 14 + usize::from(*data.get(at + 13)? & 7)
            } else {
                at + 12
            }
        }
        END => at + 4,
        0xBB..=0xFF => at + 6 + usize::from(u16::from_be_bytes([b[4], b[5]])),
        _ => return None,
    };
    Some(Packet { code, at, end })
}

/// The next start code at or after `from` that begins a packet.
fn resync(data: &[u8], from: usize) -> Option<usize> {
    let mut i = from;
    while i + 4 <= data.len() {
        if data[i + 2] > 1 {
            i += 3;
            continue;
        }
        if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 && data[i + 3] >= 0xB9 {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// A PES packet's payload range (file offsets), its PTS and DTS, and for private stream 1
/// its substream (whose own header is skipped).
struct Pes {
    stream: u8,
    sub: u8,
    payload: std::ops::Range<usize>,
    pts: Option<i64>,
    dts: Option<i64>,
}

fn ts33(t: &[u8]) -> i64 {
    (i64::from(t[0] >> 1 & 7) << 30)
        | (i64::from(t[1]) << 22)
        | (i64::from(t[2] >> 1) << 15)
        | (i64::from(t[3]) << 7)
        | i64::from(t[4] >> 1)
}

fn pes(data: &[u8], p: &Packet) -> Option<Pes> {
    let stream = p.code;
    if !(stream == PRIVATE1 || (0xC0..=0xEF).contains(&stream)) {
        return None;
    }
    let end = p.end.min(data.len());
    let b = data.get(p.at..end)?;
    let (mut h, mut pts, mut dts) = (6usize, None, None);
    if b.get(6).is_some_and(|&x| x >> 6 == 2) {
        // MPEG-2 PES header.
        let flags = *b.get(7)? >> 6;
        let hl = usize::from(*b.get(8)?);
        if flags & 2 != 0 {
            pts = b.get(9..14).map(ts33);
        }
        if flags == 3 {
            dts = b.get(14..19).map(ts33);
        }
        h = 9 + hl;
    } else {
        // MPEG-1: stuffing, the STD buffer size, then the times.
        while b.get(h) == Some(&0xFF) && h < 6 + 16 {
            h += 1;
        }
        if b.get(h).is_some_and(|&x| x >> 6 == 1) {
            h += 2;
        }
        match b.get(h).map(|&x| x >> 4) {
            Some(2) => {
                pts = b.get(h..h + 5).map(ts33);
                h += 5;
            }
            Some(3) => {
                pts = b.get(h..h + 5).map(ts33);
                dts = b.get(h + 5..h + 10).map(ts33);
                h += 10;
            }
            _ => h += 1,
        }
    }
    let mut sub = 0;
    if stream == PRIVATE1 {
        sub = *b.get(h)?;
        h += match sub {
            0x80..=0x8F => 4,
            0xA0..=0xAF => 7,
            _ => 1,
        };
    }
    let start = (p.at + h).min(end);
    Some(Pes {
        stream,
        sub,
        payload: start..end,
        pts,
        dts,
    })
}

impl PsLayout {
    /// Gathers `size` bytes from the packet at `offset` (payload offset in the top bits).
    fn gather(&self, data: &[u8], offset: u64, size: usize) -> Option<Vec<u8>> {
        let mut at = usize::try_from(offset & ((1 << SKIP_SHIFT) - 1)).ok()?;
        let mut skip = (offset >> SKIP_SHIFT) as usize;
        let mut out = Vec::with_capacity(size.min(1 << 24));
        while out.len() < size {
            let Some(p) = packet(data, at) else {
                at = resync(data, at + 1)?;
                continue;
            };
            at = p.end;
            let Some(pes) = pes(data, &p) else {
                continue;
            };
            if pes.stream != self.stream || pes.sub != self.sub {
                continue;
            }
            let pl = data.get(pes.payload.clone())?;
            let pl = pl.get(skip.min(pl.len())..)?;
            skip = 0;
            let n = pl.len().min(size - out.len());
            out.extend_from_slice(&pl[..n]);
        }
        Some(out)
    }

    pub fn read(&self, data: &[u8], s: &Sample) -> Option<Vec<u8>> {
        let b = self.gather(data, s.offset, s.size as usize)?;
        Some(if self.nal {
            crate::ts::length_prefixed(&b)
        } else {
            b
        })
    }
}

/// Whether `head` starts a bare video stream, without packs.
pub(crate) fn bare(head: &[u8]) -> bool {
    sniff_es(head)
}

/// Where the first pack in `data` starts.
pub(crate) fn first_pack(data: &[u8]) -> Option<usize> {
    let mut at = resync(data, 0)?;
    while data[at + 3] != PACK {
        at = resync(data, at + 4)?;
    }
    Some(at)
}

/// Where the last pack that starts at or before the byte `at` does.
pub(crate) fn pack_before(data: &[u8], at: usize) -> Option<usize> {
    let from = at.saturating_sub(1 << 20);
    let near = data.get(from..(at + 4).min(data.len()))?;
    let start = near.windows(4).rposition(|w| w == [0, 0, 1, PACK])?;
    Some(from + start)
}

/// Where in the file the packet a sample starts in is.
pub(crate) fn packet_of(s: &Sample) -> usize {
    (s.offset & ((1 << SKIP_SHIFT) - 1)) as usize
}

/// The packet a sample starts in, and how far into its payload it does: what orders the
/// samples as they are in the file.
pub(crate) fn place_of(s: &Sample) -> u64 {
    s.offset.rotate_right(SKIP_SHIFT)
}

/// A PES packet of a chosen stream, as listed.
#[derive(Clone, Copy)]
struct Piece {
    /// The packet's start.
    at: usize,
    payload_start: usize,
    len: usize,
    pts: Option<i64>,
    dts: Option<i64>,
    /// How often the clock had started again before it.
    run: usize,
}

/// A pack header's clock (90 kHz).
fn pack_clock(data: &[u8], at: usize) -> Option<i64> {
    let b = data.get(at + 4..at + 9)?;
    if b[0] >> 4 == 2 {
        return Some(ts33(b));
    }
    (b[0] >> 6 == 1).then(|| {
        i64::from(b[0] >> 3 & 7) << 30
            | i64::from(b[0] & 3) << 28
            | i64::from(b[1]) << 20
            | i64::from(b[2] >> 3) << 15
            | i64::from(b[2] & 3) << 13
            | i64::from(b[3]) << 5
            | i64::from(b[4] >> 3)
    })
}

/// The first clock in `data`, or the last.
pub(crate) fn clock_in(data: &[u8], last: bool) -> Option<i64> {
    let mut found = None;
    let mut at = resync(data, 0);
    while let Some(a) = at {
        if data[a + 3] == PACK
            && let Some(now) = pack_clock(data, a)
        {
            found = Some(now);
            if !last {
                break;
            }
        }
        at = resync(data, a + 4);
    }
    found
}

/// The first pack in `r` whose clock does not go on from the one before it.
pub(crate) fn clock_jump(data: &[u8], r: std::ops::Range<usize>) -> Option<usize> {
    let near = &data[..r.end.min(data.len())];
    let mut last = None;
    let mut at = resync(near, r.start);
    while let Some(a) = at {
        if near[a + 3] == PACK
            && let Some(now) = pack_clock(near, a)
        {
            if last.is_some_and(|l| !Runs::goes_on(l, now)) {
                return Some(a);
            }
            last = Some(now);
        }
        at = resync(near, a + 4);
    }
    None
}

/// The stretches of a stream between which its clock starts again.
#[derive(Default)]
struct Runs {
    /// The last clock before each new start, and the first after it.
    jumps: Vec<(i64, i64)>,
    /// What to add to the times of each stretch.
    shift: Vec<i64>,
    /// A disc's film, cut together from several places: its pictures follow each other.
    disc: bool,
}

impl Runs {
    /// Whether the clock went from `last` to `now` without a break. (It runs evenly; it
    /// stands still, and then jumps, only where nothing is sent for a while.)
    fn goes_on(last: i64, now: i64) -> bool {
        (last - 9_000..=last + 10 * 90_000).contains(&now)
    }

    /// The same on a disc, which marks every second at least: what is further away was put
    /// there by the disc's order.
    fn follows(last: i64, now: i64) -> bool {
        (last - 9_000..=last + 120_000).contains(&now)
    }

    /// Lines the stretches up by the times of `pieces`.
    fn settle(&mut self, pieces: &[Piece]) {
        let mut spans: Vec<Option<(i64, i64)>> = vec![None; self.jumps.len() + 1];
        for p in pieces {
            if let (Some(t), Some(s)) = (p.pts, spans.get_mut(p.run)) {
                *s = Some(s.map_or((t, t), |(a, b)| (a.min(t), b.max(t))));
            }
        }
        self.shift = vec![0];
        // The latest time so far, on the common timeline.
        let mut high = spans[0].map(|s| s.1);
        for (i, &(last, first)) in self.jumps.iter().enumerate() {
            let before = self.shift[i];
            let clock = before + last - first;
            let shift = match (high, spans[i + 1]) {
                (Some(high), Some((low, _))) => {
                    let near = |s: i64| (low + s - high).abs() < 5 * 90_000;
                    if self.disc {
                        high + 3_600 - low
                    } else if near(clock) {
                        clock.max(high + 3_600 - low)
                    } else if near(before) {
                        // Only the pack headers' clock did.
                        before
                    } else {
                        high + 3_600 - low
                    }
                }
                _ => clock,
            };
            high = high.max(spans[i + 1].map(|s| s.1 + shift));
            self.shift.push(shift);
        }
    }

    /// Puts `pieces` on the common timeline.
    fn apply(&self, pieces: &mut [Piece]) {
        for p in pieces {
            let s = self.shift.get(p.run).copied().unwrap_or(0);
            p.pts = p.pts.map(|t| t + s);
            p.dts = p.dts.map(|t| t + s);
        }
    }
}

/// Whether the clock starts again somewhere in `data`, as far as looking in a few places
/// tells.
fn clock_restarts(data: &[u8]) -> bool {
    let mut last = i64::MIN;
    (0..24).any(|k| {
        let from = data.len() / 24 * k;
        let near = &data[..data.len().min(from + (64 << 10))];
        let mut at = resync(near, from);
        while let Some(a) = at.filter(|&a| near[a + 3] != PACK) {
            at = resync(near, a + 4);
        }
        let Some(now) = at.and_then(|a| pack_clock(data, a)) else {
            return false;
        };
        std::mem::replace(&mut last, now) > now
    })
}

/// The parts of `data` that are the film, in order: all of it, or what a disc's sheet says.
fn stretches(data: &[u8]) -> Vec<std::ops::Range<usize>> {
    let all = std::iter::once(0..data.len());
    disc::sheet(data).map_or_else(|| all.collect(), |s| s.stretches)
}

/// Bytes a thread of [`walk`] takes at a time.
const BLOCK: usize = 4 << 20;
/// Packs of a disc, and of what is recorded for one, fill sectors.
const SECTOR: usize = 2048;

/// The packets found in one run of bytes.
#[derive(Default)]
struct Walked {
    found: Vec<(u8, u8, Piece)>,
    /// The first and the last clock.
    first: Option<i64>,
    last: Option<i64>,
    /// Where the clock starts again in between.
    jumps: Vec<(i64, i64)>,
}

fn walk_block(
    data: &[u8],
    r: std::ops::Range<usize>,
    goes_on: fn(i64, i64) -> bool,
    keep: &(impl Fn(u8, u8) -> bool + Sync),
) -> Walked {
    let mut w = Walked::default();
    let Some(mut at) = resync(data, r.start) else {
        return w;
    };
    while at < r.end {
        let Some(p) = packet(data, at) else {
            match resync(data, at + 1) {
                Some(a) => {
                    at = a;
                    continue;
                }
                None => break,
            }
        };
        at = p.end.max(p.at + 4);
        if p.code == END {
            continue;
        }
        if p.code == PACK {
            if let Some(now) = pack_clock(data, p.at) {
                w.first.get_or_insert(now);
                if let Some(last) = w.last.replace(now).filter(|&l| !goes_on(l, now)) {
                    w.jumps.push((last, now));
                }
            }
            continue;
        }
        if let Some(pes) = pes(data, &p)
            && keep(pes.stream, pes.sub)
        {
            let piece = Piece {
                at: p.at,
                payload_start: pes.payload.start,
                len: pes.payload.len(),
                pts: pes.pts,
                dts: pes.dts,
                run: w.jumps.len(),
            };
            w.found.push((pes.stream, pes.sub, piece));
        }
    }
    w
}

/// A piece of a stream: its id and substream.
type Tagged = (u8, u8, Piece);

/// The PES packets in `ranges` of the streams (id and substream) `keep` names. `joined`: the
/// ranges are a disc's film, one after the other.
fn walk(
    data: &[u8],
    ranges: &[std::ops::Range<usize>],
    joined: bool,
    keep: impl Fn(u8, u8) -> bool + Sync,
) -> Result<(Vec<Tagged>, Runs)> {
    // Where every pack fills a sector, several threads can start anywhere.
    let sectors = |r: &std::ops::Range<usize>| {
        r.len() > 2 * BLOCK
            && (0..64).all(|k| {
                let at = r.start + r.len() / 64 / SECTOR * SECTOR * k;
                data[at..].starts_with(&[0, 0, 1, PACK])
            })
    };
    // Each block, and whether it goes on from the one before.
    let mut blocks: Vec<(std::ops::Range<usize>, bool)> = Vec::new();
    for r in ranges {
        let size = if sectors(r) { BLOCK } else { r.len().max(1) };
        for at in r.clone().step_by(size) {
            let goes_on = joined || at > r.start;
            blocks.push((at..(at + size).min(r.end), goes_on));
        }
    }
    let goes_on = if joined { Runs::follows } else { Runs::goes_on };
    let mut runs = Runs {
        disc: joined,
        ..Runs::default()
    };
    let mut all = Vec::new();
    let mut clock = None;
    // Some at a time, which bounds what waits to be put in order.
    for group in 0..blocks.len().div_ceil(128) {
        let part = group * 128..((group + 1) * 128).min(blocks.len());
        let done = crate::ts::in_order(8, part, |b| {
            let r = blocks[b].0.clone();
            if r.len() == BLOCK {
                specular_core::will_need(&data[r.clone()]);
            }
            walk_block(data, r, goes_on, &keep)
        });
        for (b, w) in done {
            if !blocks[b].1 {
                clock = None;
            }
            if let (Some(last), Some(now)) = (clock, w.first)
                && !goes_on(last, now)
            {
                runs.jumps.push((last, now));
            }
            let before = runs.jumps.len();
            clock = w.last.or(clock);
            runs.jumps.extend(w.jumps);
            all.extend(w.found.into_iter().map(|(stream, sub, mut p)| {
                p.run += before;
                (stream, sub, p)
            }));
        }
        if all.len() > 2 * MAX_SAMPLES {
            return Err(Error::Unsupported("too many packets".into()));
        }
    }
    Ok((all, runs))
}

/// Whether the packets near the start, or in a few places further on, are marked as
/// scrambled: copied from a protected disc.
fn scrambled(data: &[u8]) -> bool {
    glimpses(data).into_iter().any(|r| {
        let mut at = resync(data, r.start);
        let mut marked = 0;
        while let Some(p) = at.filter(|&a| a < r.end).and_then(|a| packet(data, a)) {
            let b = data.get(p.at + 6).copied().unwrap_or(0);
            let own = p.code == PRIVATE1 || (0xC0..=0xEF).contains(&p.code);
            if own && b >> 6 == 2 && b >> 4 & 3 != 0 {
                marked += 1;
                if marked == 4 {
                    return true;
                }
            }
            at = Some(p.end.max(p.at + 4));
        }
        false
    })
}

/// The sound codings a programme stream carries, best first.
fn audio_rank(stream: u8, sub: u8) -> Option<(u8, AudioCodec)> {
    Some(match (stream, sub) {
        (0xC0..=0xDF, _) => (1, AudioCodec::Mpa(0)),
        (PRIVATE1, 0xA0..=0xA7) => (
            2,
            AudioCodec::Pcm {
                bits: 16,
                float: false,
                little_endian: false,
            },
        ),
        (PRIVATE1, 0x80..=0x87) => (0, AudioCodec::Ac3),
        (PRIVATE1, 0x88..=0x8F) => (3, AudioCodec::Other(*b"dtsc", 0)),
        _ => return None,
    })
}

/// A sound stream's id for [`parse_with`]: the stream and its substream.
fn track_id(stream: u8, sub: u8) -> u64 {
    u64::from(stream) << 8 | u64::from(sub)
}

/// The stretches of `data` that say which streams there are: its start and a few places
/// further on, for those that begin later.
fn glimpses(data: &[u8]) -> Vec<std::ops::Range<usize>> {
    let parts = stretches(data);
    let whole: usize = parts.iter().map(|r| r.len()).sum();
    let mut out = Vec::with_capacity(8);
    if let Some(r) = parts.first() {
        out.push(r.start..r.end.min(r.start + EDGE));
    }
    if whole > 4 * EDGE {
        for k in 1..8 {
            let mut at = whole / 8 * k;
            for r in &parts {
                if at < r.len() {
                    let at = r.start + at;
                    out.push(at..r.end.min(at + (1 << 20)));
                    break;
                }
                at -= r.len();
            }
        }
    }
    out
}

/// The sound tracks, when there are several.
pub fn audio_tracks(data: &[u8]) -> Vec<TrackInfo> {
    if sniff_es(data) || !sniff(data) {
        return Vec::new();
    }
    let mut found: BTreeMap<(u8, u8), Vec<Piece>> = BTreeMap::new();
    let sound = |stream, sub| audio_rank(stream, sub).is_some();
    if let Ok((all, _)) = walk(data, &glimpses(data), false, sound) {
        for (stream, sub, p) in all {
            let list = found.entry((stream, sub)).or_default();
            if list.len() < 8 {
                list.push(p);
            }
        }
    }
    if found.len() < 2 {
        return Vec::new();
    }
    let main = main_sound(found.keys().copied());
    found
        .iter()
        .filter_map(|(&(stream, sub), pieces)| {
            let (_, codec) = audio_rank(stream, sub)?;
            let layout = PsLayout::new(stream, sub);
            let t = audio_track(data, layout, codec, pieces, 0, true);
            let mut movie = Movie {
                audio: Some(t),
                ..Movie::default()
            };
            crate::complete(data, &mut movie);
            let t = movie.audio?;
            Some(TrackInfo {
                id: track_id(stream, sub),
                codec: t.codec.name(),
                default: main == Some((stream, sub)),
                channels: t.channels,
                ..TrackInfo::default()
            })
        })
        .collect()
}

/// The sound stream that plays unless another is asked for.
fn main_sound(all: impl Iterator<Item = (u8, u8)>) -> Option<(u8, u8)> {
    all.filter_map(|(stream, sub)| Some((audio_rank(stream, sub)?.0, stream, sub)))
        .min()
        .map(|(_, stream, sub)| (stream, sub))
}
/// The sub-pictures in a stretch of a stream.
pub(crate) struct Words {
    /// The stream's own time at the stretch's 0.
    pub origin: i64,
    /// The size of the pictures they belong to.
    pub size: (u32, u32),
    /// By stream: where in the stretch each starts, when it is shown, and the whole of it.
    pub list: BTreeMap<u8, Vec<(usize, i64, Vec<u8>)>>,
}

/// A DVD's sub-pictures (private stream 1, 0x20 and on), on the picture's timeline.
pub(crate) fn words(data: &[u8]) -> Option<Words> {
    if sniff_es(data) || !sniff(data) {
        return None;
    }
    let mut found: BTreeMap<u8, Vec<Piece>> = BTreeMap::new();
    let words = |stream, sub| stream == PRIVATE1 && (0x20..=0x3F).contains(&sub);
    if let Ok((all, _)) = walk(data, &stretches(data), true, words) {
        for (_, sub, p) in all {
            found.entry(sub).or_default().push(p);
        }
    }
    if found.is_empty() {
        return None;
    }
    let (movie, runs, origin) = demux(data, true, None).ok()?;
    let v = movie.video.as_ref()?;
    let mut list = BTreeMap::new();
    for (sub, mut pieces) in found {
        runs.apply(&mut pieces);
        // A sub-picture says how long it is; it may take several packets.
        let mut all = Vec::new();
        let mut open: Option<(usize, i64, Vec<u8>)> = None;
        for p in pieces {
            let bytes = &data[p.payload_start..p.payload_start + p.len];
            match (&mut open, p.pts) {
                (o, Some(t)) => *o = Some((p.at, t - origin, bytes.to_vec())),
                (Some(o), None) => o.2.extend_from_slice(bytes),
                (None, None) => continue,
            }
            let whole = open.as_ref().is_some_and(|(_, _, b)| {
                b.len() > 2 && b.len() >= usize::from(u16::from_be_bytes([b[0], b[1]]))
            });
            if whole {
                all.extend(open.take());
            }
        }
        list.insert(sub, all);
    }
    Some(Words {
        origin,
        size: (v.width.max(1), v.height.max(1)),
        list,
    })
}

/// A DVD's subtitle streams.
pub fn subtitles(data: &[u8]) -> Vec<SubStream> {
    let Some(w) = words(data) else {
        return Vec::new();
    };
    let sheet = disc::sheet(data);
    let packet = |(_, t, data): (usize, i64, Vec<u8>)| SubPacket {
        start_us: t * 100 / 9,
        dur_us: None,
        data: data.into(),
    };
    (w.list.into_iter())
        .filter(|(_, l)| !l.is_empty())
        .map(|(sub, l)| sub_stream(sub, w.size, sheet.as_ref(), l.into_iter().map(packet)))
        .collect()
}

/// One of a DVD's subtitle streams.
pub(crate) fn sub_stream(
    sub: u8,
    (w, h): (u32, u32),
    sheet: Option<&disc::Sheet>,
    packets: impl Iterator<Item = SubPacket>,
) -> SubStream {
    let mut size = format!("size: {w}x{h}\n");
    if let Some(s) = sheet.filter(|s| !s.palette.is_empty()) {
        size.push_str(&format!("palette: {}\n", s.palette));
    }
    SubStream {
        info: TrackInfo {
            id: track_id(PRIVATE1, sub),
            codec: "S_VOBSUB".into(),
            ..TrackInfo::default()
        },
        private: size.into_bytes(),
        packets: packets.collect(),
    }
}

/// When the first picture in `data` that has a time is shown, by the stream's own clock.
pub(crate) fn first_time(data: &[u8]) -> Option<i64> {
    let mut at = resync(data, 0)?;
    loop {
        if (0xE0..=0xEF).contains(&data[at + 3])
            && let Some(t) = packet(data, at).and_then(|p| pes(data, &p)?.pts)
        {
            return Some(t);
        }
        at = resync(data, at + 4)?;
    }
}

/// Parses a programme stream or a bare MPEG video stream. With `samples`, every picture and
/// sound packet is listed; without, only the ends of the file are read.
pub fn parse(data: &[u8], samples: bool) -> Result<Movie> {
    parse_with(data, samples, None)
}

/// [`parse`] with the sound stream `audio` (an id from [`audio_tracks`]).
pub fn parse_with(data: &[u8], samples: bool, audio: Option<u64>) -> Result<Movie> {
    if sniff_es(data) {
        return parse_es(data, samples);
    }
    demux(data, samples, audio).map(|d| d.0)
}

/// The movie in a programme stream; the stretches of its clock, lined up, and the time on
/// them that is the movie's 0.
fn demux(data: &[u8], samples: bool, wanted: Option<u64>) -> Result<(Movie, Runs, i64)> {
    if !sniff(data) {
        return Err(bad("not an MPEG programme stream"));
    }
    if !specular_core::fill::pending(data) && scrambled(data) {
        return Err(Error::Unsupported(
            "a copy-protected disc's film (scrambled)".into(),
        ));
    }
    let film = disc::sheet(data);
    let whole = stretches(data);
    // Between the ends the clock may start again; how long it is, all of it says then. (A
    // disc's sheet says it, too.)
    let all = samples
        || data.len() <= 2 * EDGE
        || film.is_none() && !specular_core::fill::pending(data) && clock_restarts(data);
    let begin = whole[0].start..whole[0].end.min(whole[0].start + EDGE);
    let ranges: Vec<std::ops::Range<usize>> = if all {
        whole
    } else if film.is_some() {
        vec![begin.clone()]
    } else {
        vec![0..EDGE, data.len() - EDGE..data.len()]
    };
    let mut video_id: Option<u8> = None;
    let mut sounds = BTreeSet::new();
    let mut vpieces: Vec<Piece> = Vec::new();
    let mut apieces: Vec<Piece> = Vec::new();
    // First pass over the head: which streams there are.
    for (stream, sub, _) in walk(data, std::slice::from_ref(&begin), false, |_, _| true)?.0 {
        if (0xE0..=0xEF).contains(&stream) {
            video_id.get_or_insert(stream);
        }
        if audio_rank(stream, sub).is_some() {
            sounds.insert((stream, sub));
        }
    }
    // One that begins later is there to be asked for, too.
    let asked = wanted.map(|id| ((id >> 8) as u8, id as u8));
    let audio = asked
        .or_else(|| main_sound(sounds.iter().copied()))
        .and_then(|(stream, sub)| Some((stream, sub, audio_rank(stream, sub)?.1)))
        .map(|(stream, sub, codec)| {
            // Recorders of cameras: telephone sound where MPEG audio usually is.
            let named = match stream {
                0xC0..=0xDF => nal::stream_types(data).into_iter().find(|t| t.0 == stream),
                _ => None,
            };
            let codec = match named.map(|t| t.1) {
                Some(0x90) => AudioCodec::G711 { alaw: true },
                Some(0x91) => AudioCodec::G711 { alaw: false },
                _ => codec,
            };
            (stream, sub, codec)
        });
    if video_id.is_none() && audio.is_none() {
        return Err(Error::Unsupported("no video or sound in the stream".into()));
    }
    let heard = audio.as_ref().map(|a| (a.0, a.1));
    let keep = |stream, sub| Some(stream) == video_id || heard == Some((stream, sub));
    let (list, mut runs) = walk(data, &ranges, film.is_some(), keep)?;
    for (stream, _, piece) in list {
        if Some(stream) == video_id {
            vpieces.push(piece);
        } else {
            apieces.push(piece);
        }
    }
    runs.settle(if vpieces.is_empty() {
        &apieces
    } else {
        &vpieces
    });
    runs.apply(&mut vpieces);
    let mut origin = vpieces
        .iter()
        .filter_map(|p| p.pts)
        .chain(apieces.iter().filter(|p| p.run == 0).filter_map(|p| p.pts))
        .min()
        .unwrap_or(0);
    let mut movie = Movie {
        brand: *b"mpps",
        timescale: 90_000,
        has_audio: audio.is_some(),
        ..Movie::default()
    };
    if let Some(id) = video_id {
        let layout = PsLayout::new(id, 0);
        let es = Es::new(data, &vpieces);
        let codec = nal::codec(&es);
        let codes = es.codes(|c| codec.is_some() || matches!(c, 0 | 0xB3 | 0xB8))?;
        let known = (codec, &codes[..]);
        let (mut v, later) = video_track(data, layout, &vpieces, origin, known)?;
        // Pictures without times of their own can reach into the next stretch.
        if later.iter().any(|&t| t > 0) {
            for p in &mut vpieces {
                let t = later.get(p.run).copied().unwrap_or(0);
                p.pts = p.pts.map(|p| p + t);
                p.dts = p.dts.map(|p| p + t);
            }
            for (s, t) in runs.shift.iter_mut().zip(&later) {
                *s += t;
            }
            (v, _) = video_track(data, layout, &vpieces, origin, known)?;
        }
        // A picture without a PTS shown before the first one with a PTS (an I picture
        // whose packet only has a DTS, ahead of the B pictures after it): the movie starts
        // with it, not before it (it was cut as lying before the start).
        if let Some(early) = v.samples.iter().map(|s| s.cts).min().filter(|&c| c < 0) {
            origin += early;
            (v, _) = video_track(data, layout, &vpieces, origin, known)?;
        }
        if !samples {
            v.samples.clear();
        }
        movie.video = Some(v);
    }
    runs.apply(&mut apieces);
    if let Some((stream, sub, codec)) = audio {
        movie.audio = Some(audio_track(
            data,
            PsLayout::new(stream, sub),
            codec,
            &apieces,
            origin,
            samples,
        ));
    }
    movie.origin = origin;
    let d = movie
        .video
        .as_ref()
        .map_or(0, |v| v.duration)
        .max(movie.audio.as_ref().map_or(0, |a| a.duration));
    movie.duration_us = match film.filter(|_| !all) {
        Some(s) => u64::try_from(s.length_us).ok(),
        None => (d > 0).then(|| d * 1_000_000 / 90_000),
    };
    Ok((movie, runs, origin))
}

/// A picture found in the video stream: where it starts (the first header byte of its
/// sample), its kind and timing.
struct Pic {
    piece: usize,
    skip: usize,
    es: u64,
    pts: Option<i64>,
    dts: Option<i64>,
    tr: u16,
    gop: usize,
    intra: bool,
    bidir: bool,
    /// Where the sample ends when a left-out picture follows it.
    end: Option<u64>,
}

/// The video elementary stream of `pieces` read as one: bytes at stream position `pos`.
struct Es<'a> {
    data: &'a [u8],
    pieces: &'a [Piece],
    /// Stream position of each piece's first payload byte.
    starts: Vec<u64>,
}

/// A start code: its piece, where in its payload, its place in the stream, and its value.
type Code = (usize, usize, u64, u8);

impl<'a> Es<'a> {
    fn new(data: &'a [u8], pieces: &'a [Piece]) -> Es<'a> {
        let mut starts = Vec::with_capacity(pieces.len());
        let mut pos = 0u64;
        for p in pieces {
            starts.push(pos);
            pos += p.len as u64;
        }
        Es {
            data,
            pieces,
            starts,
        }
    }

    fn payload(&self, k: usize) -> &'a [u8] {
        let p = self.pieces[k];
        &self.data[p.payload_start..p.payload_start + p.len]
    }

    /// The start codes `keep` wants, also those across pieces, in order.
    fn codes(&self, keep: impl Fn(u8) -> bool + Sync) -> Result<Vec<Code>> {
        // Pieces a thread takes at a time.
        const SOME: usize = 2048;
        let count = self.pieces.len();
        let parts = crate::ts::in_order(8, 0..count.div_ceil(SOME), |n| {
            let mut codes: Vec<Code> = Vec::new();
            for k in n * SOME..((n + 1) * SOME).min(count) {
                let pl = self.payload(k);
                // A start code straddling the previous piece's end.
                let tail = k.checked_sub(1).map_or(&[][..], |k| {
                    let before = self.payload(k);
                    &before[before.len().saturating_sub(3)..]
                });
                if !tail.is_empty() {
                    let joint = [tail, &pl[..pl.len().min(3)]].concat();
                    specular_mpeg2::start_codes(&joint, |i, c| {
                        if i < tail.len() && i + 3 >= tail.len() && keep(c) {
                            let pos = self.starts[k] - (tail.len() - i) as u64;
                            let (pk, off) = locate(self, pos);
                            codes.push((pk, off, pos, c));
                        }
                    });
                }
                specular_mpeg2::start_codes(pl, |i, c| {
                    if keep(c) {
                        codes.push((k, i, self.starts[k] + i as u64, c));
                    }
                });
            }
            codes
        });
        if parts.iter().map(|p| p.1.len()).sum::<usize>() > 8 * MAX_SAMPLES {
            return Err(Error::Unsupported("too many pictures".into()));
        }
        let mut codes: Vec<Code> = parts.into_iter().flat_map(|p| p.1).collect();
        codes.sort_by_key(|c| c.2);
        Ok(codes)
    }

    fn bytes(&self, pos: u64, n: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(n);
        let mut k = self.starts.partition_point(|&s| s <= pos).saturating_sub(1);
        let mut off = (pos - self.starts.get(k).copied().unwrap_or(0)) as usize;
        while out.len() < n && k < self.pieces.len() {
            let p = self.pieces[k];
            let pl = &self.data[p.payload_start..p.payload_start + p.len];
            if off < pl.len() {
                let m = (pl.len() - off).min(n - out.len());
                out.extend_from_slice(&pl[off..off + m]);
            }
            off = 0;
            k += 1;
        }
        out
    }
}

/// The video track, its start codes found before; and by how much the pictures of each stretch of the clock have to come
/// later, not to start before those of the one before have ended.
fn video_track(
    data: &[u8],
    layout: PsLayout,
    pieces: &[Piece],
    origin: i64,
    (codec, codes): (Option<Codec>, &[Code]),
) -> Result<(VideoTrack, Vec<i64>)> {
    let es = Es::new(data, pieces);
    let total = es.starts.last().map_or(0, |&s| s) + pieces.last().map_or(0, |p| p.len as u64);
    if let Some(codec) = codec {
        let mut movie = Movie::default();
        let v = nal::track(&es, codes, codec, layout, origin, total, &mut movie)?;
        return Ok((v, Vec::new()));
    }
    // Cut into pictures: a sample starts at its sequence or GOP header, else at its picture
    // header; a second field stays with its first.
    let mut pics: Vec<Pic> = Vec::new();
    let mut header_start: Option<(usize, usize, u64)> = None;
    let mut in_picture = false;
    let mut open_field: Option<specular_mpeg2::Structure> = None;
    let mut gop = 0usize;
    let mut config: Vec<u8> = Vec::new();
    let mut used_pts = vec![false; pieces.len()];
    let (mut started, mut leading_b, mut closed) = (false, false, false);
    let mut run = 0;
    for &(k, off, pos, code) in codes {
        if pieces[k].run != run {
            // Another recording: nothing in it predicts from the one before.
            run = pieces[k].run;
            (started, in_picture, open_field) = (false, false, None);
            header_start = None;
            gop += 1;
        }
        match code {
            0xB3 | 0xB8 => {
                if in_picture {
                    in_picture = false;
                    open_field = None;
                }
                if header_start.is_none() {
                    header_start = Some((k, off, pos));
                }
                if code == 0xB8 {
                    gop += 1;
                    closed = es.bytes(pos, 12).get(7).is_some_and(|b| b & 0x40 != 0);
                }
                if code == 0xB3 && config.is_empty() {
                    let head = es.bytes(pos, 4096);
                    if let Some(b) = specular_mpeg2::sequence_bytes(&head) {
                        config = b.to_vec();
                    }
                }
            }
            0x00 => {
                let head = es.bytes(pos, 128);
                let info = specular_mpeg2::scan(&head).pictures.first().copied();
                let structure = info.map_or(specular_mpeg2::Structure::Frame, |i| i.structure);
                let second = matches!((open_field, structure), (Some(o), s) if s != specular_mpeg2::Structure::Frame && s != o);
                if second {
                    open_field = None;
                    continue;
                }
                let (sk, soff, spos) = header_start.take().unwrap_or((k, off, pos));
                // A recording that starts mid-stream: pictures before the first sequence
                // header and I picture, and the B pictures right after it that predict from
                // before it, can't be decoded and are left out.
                let kind = info.map(|i| i.kind);
                let skip = if !started {
                    if kind == Some(specular_mpeg2::PictureType::I) && !config.is_empty() {
                        started = true;
                        leading_b = !closed;
                        false
                    } else {
                        true
                    }
                } else if leading_b && kind == Some(specular_mpeg2::PictureType::B) {
                    true
                } else {
                    leading_b = false;
                    false
                };
                if skip {
                    // The packet's time is this picture's, not the next one's.
                    used_pts[k] = true;
                    if let Some(prev) = pics.last_mut() {
                        prev.end.get_or_insert(spos);
                    }
                    in_picture = true;
                    open_field =
                        (structure != specular_mpeg2::Structure::Frame).then_some(structure);
                    continue;
                }
                let pts = (!used_pts[k]).then_some(pieces[k].pts).flatten();
                let dts = pts.and(pieces[k].dts);
                used_pts[k] = true;
                pics.push(Pic {
                    piece: sk,
                    skip: soff,
                    es: spos,
                    pts,
                    dts,
                    tr: info.map_or(0, |i| i.temporal_reference),
                    gop,
                    intra: info.is_some_and(|i| i.kind == specular_mpeg2::PictureType::I),
                    bidir: info.is_some_and(|i| i.kind == specular_mpeg2::PictureType::B),
                    end: None,
                });
                in_picture = true;
                open_field = (structure != specular_mpeg2::Structure::Frame).then_some(structure);
            }
            0x01..=0xAF => {}
            _ => {}
        }
        if pics.len() > MAX_SAMPLES {
            return Err(Error::Unsupported(format!("{} pictures", pics.len())));
        }
    }
    let seq = specular_mpeg2::probe(&config);
    let codec = if seq.as_ref().is_some_and(|s| !s.mpeg2) {
        Codec::Mpeg1
    } else {
        Codec::Mpeg2
    };
    let frame_ticks = seq
        .as_ref()
        .and_then(|s| s.frame_rate())
        .map_or(3600, |r| (90_000.0 / r).round() as i64)
        .max(1);
    // Pictures without a PTS: from their GOP's temporal references.
    let mut base_of_gop: std::collections::HashMap<usize, i64> = std::collections::HashMap::new();
    for p in &pics {
        if let Some(t) = p.pts {
            base_of_gop
                .entry(p.gop)
                .or_insert(t - i64::from(p.tr) * frame_ticks);
        }
    }
    // GOPs without times ahead of the first one with: just before it, each as long as its
    // temporal references say (they were put at the start, on top of the timed ones; a
    // stream copied from a bare one gives only its B pictures a PTS).
    if let Some(first) = pics.iter().find(|p| p.pts.is_some()).map(|p| p.gop) {
        let mut frames: std::collections::BTreeMap<usize, i64> = Default::default();
        for p in pics.iter().filter(|p| p.gop < first) {
            let n = frames.entry(p.gop).or_insert(0);
            *n = (*n).max(i64::from(p.tr) + 1);
        }
        let mut next = base_of_gop[&first];
        for (&g, &n) in frames.iter().rev() {
            next -= n * frame_ticks;
            base_of_gop.insert(g, next);
        }
    }
    let mut last_base = None::<(usize, i64, i64)>;
    let mut times = Vec::with_capacity(pics.len());
    for p in &pics {
        let base = match base_of_gop.get(&p.gop) {
            Some(&b) => b,
            None => {
                // A GOP without times: after the previous one.
                let b = last_base.map_or(origin, |(_, b, n)| b + n * frame_ticks);
                base_of_gop.insert(p.gop, b);
                b
            }
        };
        let pts = p.pts.unwrap_or(base + i64::from(p.tr) * frame_ticks);
        let n = match last_base {
            Some((g, b, n)) if g == p.gop && b == base => n.max(i64::from(p.tr) + 1),
            _ => i64::from(p.tr) + 1,
        };
        last_base = Some((p.gop, base, n));
        times.push((pts, p.dts));
    }
    let mut spans: Vec<Option<(i64, i64)>> = Vec::new();
    for (p, &(t, _)) in pics.iter().zip(&times) {
        let r = pieces[p.piece].run;
        if spans.len() <= r {
            spans.resize(r + 1, None);
        }
        spans[r] = Some(spans[r].map_or((t, t), |(a, b)| (a.min(t), b.max(t))));
    }
    let (mut add, mut high) = (0, None::<i64>);
    let later: Vec<i64> = spans
        .iter()
        .map(|s| {
            if let Some((low, top)) = *s {
                if let Some(h) = high {
                    add += (h + frame_ticks - (low + add)).max(0);
                }
                high = Some(high.map_or(top + add, |h: i64| h.max(top + add)));
            }
            add
        })
        .collect();
    // Two pictures stamped with the same time (muxers do that) stay two frames: the later
    // in decoding order a tick after.
    let mut by_time: Vec<usize> = (0..times.len()).collect();
    // B pictures are shown before the reference decoded ahead of them.
    by_time.sort_by_key(|&i| (times[i].0, !pics[i].bidir, i));
    for w in 1..by_time.len() {
        let (a, b) = (by_time[w - 1], by_time[w]);
        if times[b].0 <= times[a].0 {
            times[b].0 = times[a].0 + 1;
        }
    }
    let mut list: Vec<Sample> = Vec::with_capacity(pics.len());
    for (i, p) in pics.iter().enumerate() {
        let next_es = p.end.unwrap_or(pics.get(i + 1).map_or(total, |n| n.es));
        let (pts, _dts) = times[i];
        list.push(Sample {
            offset: pieces[p.piece].at as u64 | (p.skip as u64) << SKIP_SHIFT,
            size: (next_es - p.es).min(u64::from(u32::MAX)) as u32,
            dts: 0,
            cts: pts - origin,
            duration: 0,
            sync: p.intra,
        });
    }
    // Decode times: in decoding order, each no later than its presentation.
    let mut sorted: Vec<i64> = list.iter().map(|s| s.cts).collect();
    sorted.sort_unstable();
    for (s, &t) in list.iter_mut().zip(&sorted) {
        s.dts = t.max(0) as u64;
    }
    let mut order = sorted.clone();
    order.dedup();
    for s in &mut list {
        let k = order.partition_point(|&c| c <= s.cts);
        s.duration = order
            .get(k)
            .map_or(frame_ticks, |n| n - s.cts)
            .clamp(0, i64::from(u32::MAX)) as u32;
    }
    if !list.iter().any(|s| s.sync)
        && let Some(s) = list.first_mut()
    {
        s.sync = true;
    }
    let mut v = VideoTrack {
        codec: Some(codec),
        config,
        timescale: 90_000,
        layout: Layout::Ps(layout),
        ..VideoTrack::default()
    };
    v.duration = order.last().map_or(0, |&l| (l + frame_ticks).max(0) as u64);
    v.sample_count = list.len() as u32;
    v.samples = list;
    if let Some(s) = &seq {
        (v.width, v.height) = (s.width, s.height);
        v.display = (s.width, s.height);
        if let Some(par) = s.pixel_aspect() {
            v.pixel_aspect = Some(par);
            v.display = v.shown_size();
        }
        v.interlaced = s.mpeg2 && !s.progressive;
    }
    Ok((v, later))
}

/// The piece and payload offset of stream position `pos`.
fn locate(es: &Es, pos: u64) -> (usize, usize) {
    let k = es.starts.partition_point(|&s| s <= pos).saturating_sub(1);
    (k, (pos - es.starts[k]) as usize)
}

fn audio_track(
    data: &[u8],
    layout: PsLayout,
    mut codec: AudioCodec,
    pieces: &[Piece],
    origin: i64,
    samples: bool,
) -> AudioTrack {
    let mut channels = 2u16;
    let mut sample_rate = 48_000u32;
    let mut byte_ticks: Option<f64> = None;
    match &mut codec {
        AudioCodec::Mpa(layer) => {
            let head: Vec<u8> = pieces
                .iter()
                .take(8)
                .flat_map(|p| {
                    data[p.payload_start..p.payload_start + p.len]
                        .iter()
                        .copied()
                })
                .collect();
            if let Some(h) = specular_mpa::probe(&head) {
                *layer = h.layer;
                channels = h.channels() as u16;
                sample_rate = h.sample_rate;
                byte_ticks =
                    (h.kbps() > 0).then(|| 90_000.0 * 8.0 / (f64::from(h.kbps()) * 1000.0));
            }
        }
        AudioCodec::Pcm { bits, .. } => {
            // DVD LPCM: the header's last bytes (just before the samples).
            if let Some(p) = pieces.first()
                && p.payload_start >= 3
            {
                let h = &data[p.payload_start - 3..p.payload_start];
                *bits = match h[1] >> 6 {
                    0 => 16,
                    1 => 20,
                    _ => 24,
                };
                sample_rate = if (h[1] >> 4) & 3 == 1 { 96_000 } else { 48_000 };
                channels = u16::from(h[1] & 7) + 1;
                byte_ticks = Some(
                    90_000.0
                        / (f64::from(sample_rate) * f64::from(channels) * f64::from(*bits) / 8.0),
                );
            }
            if let AudioCodec::Pcm {
                bits: b @ (20 | 24),
                ..
            } = codec
            {
                // 20 and 24-bit DVD LPCM pack their samples in groups (`wave_sound::DvdLpcm`).
                codec = AudioCodec::Other(*b"DVDL", b as u8);
            }
        }
        AudioCodec::G711 { .. } => {
            (channels, sample_rate) = (1, 8000);
            byte_ticks = Some(90_000.0 / 8000.0);
        }
        _ => {}
    }
    let mut list: Vec<Sample> = Vec::with_capacity(pieces.len());
    let mut last: Option<(i64, usize)> = None;
    for p in pieces {
        let t = match p.pts {
            Some(t) => t - origin,
            None => match (last, byte_ticks) {
                (Some((t, len)), Some(bt)) => t + (len as f64 * bt) as i64,
                (Some((t, _)), None) => t,
                _ => 0,
            },
        };
        last = Some((t, p.len));
        list.push(Sample {
            offset: p.at as u64,
            size: p.len.min(u32::MAX as usize) as u32,
            dts: t.max(0) as u64,
            cts: t,
            duration: 0,
            sync: true,
        });
    }
    for i in 0..list.len() {
        let next = list.get(i + 1).map(|n| n.dts);
        let s = &mut list[i];
        s.duration = next
            .map_or(0, |n| n.saturating_sub(s.dts))
            .min(u64::from(u32::MAX)) as u32;
    }
    if let Some(l) = list.len().checked_sub(2) {
        let d = list[l].duration;
        list[l + 1].duration = d;
    }
    AudioTrack {
        codec,
        channels,
        sample_rate,
        timescale: 90_000,
        duration: list.last().map_or(0, |s| s.dts + u64::from(s.duration)),
        sample_count: list.len() as u32,
        samples: if samples { list } else { Vec::new() },
        edit: Edit::default(),
        layout: Layout::Ps(layout),
        extra: Default::default(),
    }
}

/// A bare MPEG-1/2 video stream: one sample per picture, timed by the frame rate.
fn parse_es(data: &[u8], samples: bool) -> Result<Movie> {
    // Pieces of at most 64 KiB, like PES payloads: a sample's offset in its piece has 16 bits
    // (one piece of the whole stream put every picture past 64 KiB at the wrong place).
    let pieces: Vec<Piece> = (0..data.len().max(1))
        .step_by(ES_PIECE)
        .map(|at| Piece {
            at,
            payload_start: at,
            len: ES_PIECE.min(data.len() - at),
            pts: (at == 0).then_some(0),
            dts: None,
            run: 0,
        })
        .collect();
    let codes = Es::new(data, &pieces).codes(|c| matches!(c, 0 | 0xB3 | 0xB8))?;
    let (mut v, _) = video_track(data, PsLayout::new(0, 0), &pieces, 0, (None, &codes))?;
    // Contiguous bytes: the samples are plain ranges.
    v.layout = Layout::Contiguous;
    for s in &mut v.samples {
        s.offset = (s.offset & ((1 << SKIP_SHIFT) - 1)) + (s.offset >> SKIP_SHIFT);
    }
    if !samples {
        v.samples.clear();
    }
    let d = v.duration;
    Ok(Movie {
        brand: *b"mpvs",
        timescale: 90_000,
        duration_us: (d > 0).then(|| d * 1_000_000 / 90_000),
        video: Some(v),
        ..Movie::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(run: usize, pts: i64) -> Piece {
        Piece {
            at: 0,
            payload_start: 0,
            len: 0,
            pts: Some(pts),
            dts: None,
            run,
        }
    }

    fn lined_up(jumps: &[(i64, i64)], times: &[(usize, i64)]) -> Vec<i64> {
        let mut pieces: Vec<Piece> = times.iter().map(|t| at(t.0, t.1)).collect();
        let mut runs = Runs {
            jumps: jumps.to_vec(),
            ..Runs::default()
        };
        runs.settle(&pieces);
        runs.apply(&mut pieces);
        pieces.iter().filter_map(|p| p.pts).collect()
    }

    /// Files joined end to end: each goes on where the one before stops.
    #[test]
    fn joined_files_follow_each_other() {
        let t = lined_up(
            &[(900_000, 0), (450_000, 0)],
            &[
                (0, 45_000),
                (0, 945_000),
                (1, 45_000),
                (1, 495_000),
                (2, 45_000),
            ],
        );
        assert!(t.windows(2).all(|w| w[0] < w[1]), "{t:?}");
        assert!((t[2] - t[1]) < 90_000 && (t[4] - t[3]) < 90_000, "{t:?}");
        // What is inside each piece keeps its length.
        assert_eq!((t[1] - t[0], t[3] - t[2]), (900_000, 450_000));
    }

    /// Only the pack headers' clock starts again; the packets' times go on by themselves.
    #[test]
    fn times_that_go_on_are_left_alone() {
        let times = [(0, 45_000), (0, 945_000), (1, 948_600), (1, 990_000)];
        let t = lined_up(&[(900_000, 0)], &times);
        assert_eq!(t, [45_000, 945_000, 948_600, 990_000]);
    }

    #[test]
    fn a_pack_header_s_clock() {
        // MPEG-2: 33 bits in three pieces, marker bits between.
        let t: i64 = 0x1_2345_6789;
        let b = [
            0x44 | (t >> 27 & 0x38) as u8 | (t >> 28 & 3) as u8,
            (t >> 20) as u8,
            (t >> 12 & 0xF8) as u8 | 4 | (t >> 13 & 3) as u8,
            (t >> 5) as u8,
            (t << 3 & 0xF8) as u8 | 4,
        ];
        let d = [&[0, 0, 1, 0xBA][..], &b].concat();
        assert_eq!(pack_clock(&d, 0), Some(t));
        assert_eq!(pack_clock(&d[..8], 0), None);
    }
}
