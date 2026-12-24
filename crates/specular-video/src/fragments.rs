//! Movie fragments (`moof`): the samples a fragmented MP4 (a DASH or CMAF download, a live
//! recording, a screen recorder's crash-safe file) keeps outside its `moov`.
//!
//! The `moov` of such a file describes the tracks (and holds the first samples, or none); every
//! `moof` after it lists more of them. [`append`] reads the fragments in file order and adds
//! their samples to the tracks already parsed. A file cut short plays what it holds.

use crate::mp4::{AudioCodec, MAX_SAMPLES, Movie, Rd, Result, Sample, boxes, child};

/// What a track's samples take when a fragment does not say (`trex`).
#[derive(Clone, Copy, Default)]
struct Defaults {
    duration: u32,
    size: u32,
    flags: u32,
}

/// The samples of one track gathered from the fragments.
struct Run {
    id: u32,
    defaults: Defaults,
    /// Bytes and media time of one uncompressed audio frame, when the track is that: a `trun`
    /// counts every audio frame as a sample, so each run becomes one piece.
    whole_runs: bool,
    samples: Vec<Sample>,
    count: usize,
    /// Media time after the last sample.
    end: u64,
    /// Media time of the first sample.
    first: Option<u64>,
}

/// `sample_is_non_sync_sample`.
const NOT_SYNC: u32 = 0x1_0000;

/// Adds the samples of the fragments of `data` to the video track `video` and the sound track
/// `audio` (their `track_ID`s) of `m`, whose `moov` is `moov`. `samples`: also list them, not
/// only count them.
pub(crate) fn append(
    data: &[u8],
    moov: &[u8],
    m: &mut Movie,
    video: Option<u32>,
    audio: Option<u32>,
    samples: bool,
) {
    let Ok(Some(mvex)) = child(moov, b"mvex") else {
        return;
    };
    let defaults = |id: u32| {
        boxes(mvex)
            .map_while(|b| b.ok())
            .filter(|b| &b.kind == b"trex")
            .find_map(|b| {
                let r = Rd(b.body);
                (r.u32(4).ok()? == id).then_some(Defaults {
                    duration: r.u32(12).ok()?,
                    size: r.u32(16).ok()?,
                    flags: r.u32(20).ok()?,
                })
            })
            .unwrap_or_default()
    };
    let run = |id: u32, have: &[Sample], whole_runs: bool| Run {
        id,
        defaults: defaults(id),
        whole_runs,
        samples: Vec::new(),
        count: 0,
        end: have
            .last()
            .map_or(0, |s| s.dts.saturating_add(u64::from(s.duration))),
        first: None,
    };
    let mut runs = Vec::with_capacity(2);
    if let (Some(id), Some(v)) = (video, &m.video) {
        runs.push(run(id, &v.samples, false));
    }
    if let (Some(id), Some(a)) = (audio, &m.audio) {
        let raw = matches!(a.codec, AudioCodec::Pcm { .. } | AudioCodec::G711 { .. });
        runs.push(run(id, &a.samples, raw));
    }
    let mut found = false;
    for (at, body) in top_level(data) {
        found = true;
        // A damaged fragment costs itself only.
        let _ = moof(body, at, data.len() as u64, samples, &mut runs);
    }
    if !found {
        return;
    }
    // A recording joined midway counts its time from when the broadcast began.
    let begun_empty = m.video.as_ref().is_none_or(|v| v.sample_count == 0)
        && m.audio.as_ref().is_none_or(|a| a.sample_count == 0);
    let scale = |m: &Movie, id: u32| {
        if Some(id) == video {
            m.video.as_ref().map_or(0, |v| v.timescale)
        } else {
            m.audio.as_ref().map_or(0, |a| a.timescale)
        }
    };
    let origin = runs
        .iter()
        .filter_map(|r| {
            let ts = scale(m, r.id);
            (ts > 0).then_some(u128::from(r.first?) * 1_000_000 / u128::from(ts))
        })
        .min()
        .filter(|_| begun_empty)
        .unwrap_or(0);
    let mut longest = 0u64;
    for mut r in runs {
        let ts = scale(m, r.id);
        if r.count == 0 || ts == 0 {
            continue;
        }
        let back = (origin * u128::from(ts) / 1_000_000) as u64;
        for s in &mut r.samples {
            s.dts = s.dts.saturating_sub(back);
            s.cts = s.cts.saturating_sub(back.min(i64::MAX as u64) as i64);
        }
        let end = r.end.saturating_sub(back);
        longest = longest.max((u128::from(end) * 1_000_000 / u128::from(ts)) as u64);
        // The header's own duration, and the edit's, cover the samples in `moov` alone.
        if Some(r.id) == video
            && let Some(v) = &mut m.video
        {
            v.samples.append(&mut r.samples);
            v.sample_count = v.sample_count.saturating_add(r.count as u32);
            v.duration = end;
            v.edit.length_us = None;
        } else if let Some(a) = &mut m.audio {
            a.samples.append(&mut r.samples);
            a.sample_count = a.sample_count.saturating_add(r.count as u32);
            a.duration = end;
            a.edit.length_us = None;
        }
    }
    if longest > 0 {
        m.duration_us = Some(longest);
    }
}

/// The `moof` boxes of a file with their offsets. The last box may run past the end of the
/// file (a recording cut short).
fn top_level(data: &[u8]) -> impl Iterator<Item = (u64, &[u8])> {
    let mut pos = 0usize;
    std::iter::from_fn(move || {
        loop {
            let rest = data.get(pos..)?;
            let r = Rd(rest);
            let (size, head) = match r.u32(0).ok()? {
                0 => (rest.len() as u64, 8),
                1 => (r.u64(8).ok()?, 16),
                n => (u64::from(n), 8),
            };
            if size < head as u64 {
                return None;
            }
            let at = pos as u64;
            let kind = rest.get(4..8)?;
            let end = usize::try_from(size).unwrap_or(usize::MAX).min(rest.len());
            pos = pos.saturating_add(end.max(8));
            if kind == b"moof" {
                return Some((at, rest.get(head..end)?));
            }
        }
    })
}

/// One `moof` at `at`: its track fragments' samples go to the runs of their tracks.
fn moof(body: &[u8], at: u64, len: u64, list: bool, runs: &mut [Run]) -> Result<()> {
    // Without an explicit base, a track fragment's data follows the previous one's.
    let mut follow = at;
    for b in boxes(body) {
        let b = b?;
        if &b.kind != b"traf" {
            continue;
        }
        let Some(tfhd) = child(b.body, b"tfhd")? else {
            continue;
        };
        let r = Rd(tfhd);
        let has = r.u32(0)?;
        let id = r.u32(4)?;
        let mut o = 8;
        let mut base = if has & 0x2_0000 != 0 { at } else { follow };
        if has & 0x1 != 0 {
            base = r.u64(o)?;
            o += 8;
        }
        if has & 0x2 != 0 {
            o += 4;
        }
        let mut field = |bit: u32| -> Result<Option<u32>> {
            if has & bit == 0 {
                return Ok(None);
            }
            o += 4;
            r.u32(o - 4).map(Some)
        };
        let (duration, size, flags) = (field(0x8)?, field(0x10)?, field(0x20)?);
        let mut skipped = Run {
            id,
            defaults: Defaults::default(),
            whole_runs: false,
            samples: Vec::new(),
            count: 0,
            end: 0,
            first: None,
        };
        let wanted = runs.iter().position(|r| r.id == id);
        // Tracks not played still move the data position.
        let run = match wanted {
            Some(i) => &mut runs[i],
            None => &mut skipped,
        };
        let d = Defaults {
            duration: duration.unwrap_or(run.defaults.duration),
            size: size.unwrap_or(run.defaults.size),
            flags: flags.unwrap_or(run.defaults.flags),
        };
        if let Some(t) = child(b.body, b"tfdt")? {
            let t = Rd(t);
            run.end = if t.u8(0)? == 1 {
                t.u64(4)?
            } else {
                u64::from(t.u32(4)?)
            };
        }
        let mut pos = base;
        for t in boxes(b.body) {
            let t = t?;
            if &t.kind == b"trun" {
                pos = trun(t.body, base, pos, len, d, list && wanted.is_some(), run)?;
            }
        }
        follow = pos;
    }
    Ok(())
}

/// One run of samples: returns the position after its data.
fn trun(
    body: &[u8],
    base: u64,
    mut pos: u64,
    len: u64,
    d: Defaults,
    list: bool,
    run: &mut Run,
) -> Result<u64> {
    let r = Rd(body);
    let has = r.u32(0)? & 0xFF_FFFF;
    let n = r.u32(4)? as usize;
    let mut o = 8;
    if has & 0x1 != 0 {
        pos = base.saturating_add_signed(i64::from(r.u32(o)? as i32));
        o += 4;
    }
    let mut first_flags = None;
    if has & 0x4 != 0 {
        first_flags = Some(r.u32(o)?);
        o += 4;
    }
    let each = 4 * (has & 0xF00).count_ones() as usize;
    if each > 0 && body.len().saturating_sub(o) / each < n {
        // More entries than bytes: nothing here can be trusted.
        return r.u32(body.len()).map(u64::from);
    }
    if run.whole_runs && has & 0x300 == 0 {
        // Uncompressed sound: one piece of the whole run.
        let size = u64::from(d.size).saturating_mul(n as u64);
        let duration = u64::from(d.duration.max(1)).saturating_mul(n as u64);
        let (Ok(size32), Ok(duration32)) = (u32::try_from(size), u32::try_from(duration)) else {
            return Ok(pos.saturating_add(size));
        };
        if n > 0 && pos.saturating_add(size) <= len {
            push(run, list, pos, size32, duration32, 0, true);
        }
        return Ok(pos.saturating_add(size));
    }
    // Without a table every sample is alike: a count no file could hold is damage.
    if each == 0 && u64::from(d.size).saturating_mul(n as u64) > len {
        return r.u32(body.len()).map(u64::from);
    }
    for i in 0..n {
        let mut p = o + i * each;
        let mut field = |bit: u32| -> Result<Option<u32>> {
            if has & bit == 0 {
                return Ok(None);
            }
            p += 4;
            r.u32(p - 4).map(Some)
        };
        let duration = field(0x100)?.unwrap_or(d.duration);
        let size = field(0x200)?.unwrap_or(d.size);
        let own = field(0x400)?;
        let shift = field(0x800)?.unwrap_or(0) as i32;
        let flags = match (i, first_flags) {
            (0, Some(f)) => f,
            _ => own.unwrap_or(d.flags),
        };
        let end = pos.saturating_add(u64::from(size));
        if end > len {
            // Cut short here: the rest of the run is past the file too.
            return Ok(end);
        }
        push(run, list, pos, size, duration, shift, flags & NOT_SYNC == 0);
        pos = end;
    }
    Ok(pos)
}

/// Adds one sample at `offset`, decoded when the one before it ends.
fn push(run: &mut Run, list: bool, offset: u64, size: u32, duration: u32, shift: i32, sync: bool) {
    if run.count >= MAX_SAMPLES {
        return;
    }
    let dts = run.end;
    run.first.get_or_insert(dts);
    run.count += 1;
    run.end = dts.saturating_add(u64::from(duration));
    if list {
        run.samples.push(Sample {
            offset,
            size,
            dts,
            cts: (dts.min(i64::MAX as u64) as i64).saturating_add(i64::from(shift)),
            duration,
            sync,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mp4::build::{bx, full};
    use crate::mp4::{self, Codec};

    fn be32(v: &[u32]) -> Vec<u8> {
        v.iter().flat_map(|x| x.to_be_bytes()).collect()
    }

    /// A box whose version and flags are `head`.
    fn flagged(kind: &[u8; 4], head: u32, body: &[u8]) -> Vec<u8> {
        bx(kind, &[&head.to_be_bytes(), body].concat())
    }

    /// `ftyp` and a `moov` with one H.264 track (ID 1, timescale 90 000) without samples.
    fn head() -> Vec<u8> {
        let movie = mp4::build::movie(&mp4::build::Spec {
            samples: &[],
            ..Default::default()
        });
        let mut out = Vec::new();
        for b in boxes(&movie) {
            let b = b.unwrap();
            if &b.kind == b"moov" {
                let trex = full(b"trex", 0, &be32(&[1, 1, 3000, 0, 0x1_0000]));
                out.extend(bx(b"moov", &[b.body, &bx(b"mvex", &trex)[..]].concat()));
            } else if &b.kind == b"ftyp" {
                out.extend(bx(b"ftyp", b.body));
            }
        }
        out
    }

    /// A fragment at media time `t`: a sync frame, then plain ones with composition offsets.
    fn fragment(t: u64, frames: &[&[u8]]) -> Vec<u8> {
        let make = |offset: u32| {
            let mut run = be32(&[frames.len() as u32, offset, 0]);
            for (i, f) in frames.iter().enumerate() {
                run.extend(be32(&[f.len() as u32, 3000 * (i as u32 % 2)]));
            }
            let traf = [
                flagged(b"tfhd", 0x2_0000, &be32(&[1])),
                flagged(b"tfdt", 0x100_0000, &t.to_be_bytes()),
                flagged(b"trun", 0xA05, &run),
            ]
            .concat();
            let mfhd = full(b"mfhd", 0, &be32(&[1]));
            bx(b"moof", &[mfhd, bx(b"traf", &traf)].concat())
        };
        let n = make(0).len() as u32;
        [make(n + 8), bx(b"mdat", &frames.concat())].concat()
    }

    #[test]
    fn fragments_give_their_samples() {
        let mut d = head();
        d.extend(fragment(0, &[b"key-1", b"p1", b"p-2"]));
        d.extend(fragment(9000, &[b"key-two", b"q"]));
        let m = mp4::parse(&d, true).unwrap();
        let v = m.video.as_ref().unwrap();
        assert_eq!(v.codec, Some(Codec::H264));
        let got: Vec<_> = v
            .samples
            .iter()
            .map(|s| (mp4::sample_bytes(&d, s).unwrap(), s.dts, s.cts, s.sync))
            .collect();
        assert_eq!(
            got,
            [
                (&b"key-1"[..], 0, 0, true),
                (b"p1", 3000, 6000, false),
                (b"p-2", 6000, 6000, false),
                (b"key-two", 9000, 9000, true),
                (b"q", 12000, 15000, false),
            ]
        );
        assert_eq!((v.sample_count, v.duration), (5, 15000));
        // The headers alone give the same count and length.
        let short = mp4::parse(&d, false).unwrap();
        assert_eq!(short.duration_us(), m.duration_us());
        assert_eq!(short.video.unwrap().sample_count, 5);
    }

    #[test]
    fn a_recording_joined_midway_starts_at_zero() {
        let mut d = head();
        d.extend(fragment(900_000_000, &[b"key", b"p"]));
        let v = mp4::parse(&d, true).unwrap().video.unwrap();
        assert_eq!((v.samples[0].dts, v.samples[1].dts), (0, 3000));
        assert_eq!(v.duration, 6000);
    }

    #[test]
    fn a_cut_file_plays_what_it_holds() {
        let mut d = head();
        d.extend(fragment(0, &[b"key-1", b"p1"]));
        d.extend(fragment(6000, &[b"key-2", b"last"]));
        for cut in 0..d.len() {
            // Never a panic, and never a sample past the end.
            if let Ok(m) = mp4::parse(&d[..cut], true) {
                for s in &m.video.unwrap().samples {
                    assert!(s.offset + u64::from(s.size) <= cut as u64);
                }
            }
        }
        let m = mp4::parse(&d[..d.len() - 2], true).unwrap();
        assert_eq!(m.video.unwrap().samples.len(), 3);
    }
}
