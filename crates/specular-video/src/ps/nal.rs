//! H.264 and HEVC in programme streams, as surveillance recorders and Blu-ray-era tools write
//! them. A picture may take several PES packets, its parameter sets packets of their own, and
//! only the first of them need have a time.

use std::collections::HashMap;

use super::{Es, Piece, PsLayout, SKIP_SHIFT, locate};
use crate::es::{avc_pps, avc_slice, avc_sps};
use crate::mp4::{Codec, Error, Layout, MAX_SAMPLES, Movie, Result, Sample, VideoTrack};
use crate::ts::{ParamSets, h264_kind, hevc_kind};

/// Bytes of a picture read to find its kind and the parameter sets.
const PEEK: usize = 4096;
/// Ticks of a picture when nothing says how long it is (25 a second).
const USUAL: i64 = 3600;

/// Whether the video stream is H.264 or HEVC: its first bytes hold a sequence parameter set
/// that makes sense, and no MPEG-1/2 sequence header.
pub(super) fn codec(es: &Es) -> Option<Codec> {
    let head = es.bytes(0, 256 << 10);
    if specular_mpeg2::sequence_bytes(&head).is_some() {
        return None;
    }
    let whole = |s: &ParamSets| {
        s.size
            .is_some_and(|(w, h)| w >= 16 && h >= 16 && w.max(h) <= 16384)
    };
    let mut sets = ParamSets::default();
    h264_kind(&head, &mut sets, &mut Movie::default());
    if whole(&sets) && sets.avcc().len() > 12 {
        return Some(Codec::H264);
    }
    let mut sets = ParamSets::default();
    hevc_kind(&head, &mut sets);
    (whole(&sets) && !sets.hvcc().is_empty()).then_some(Codec::Hevc)
}

/// An access unit: a picture, or both fields of one.
struct Unit {
    from: u64,
    to: u64,
    /// The first and last packet that may give its time.
    pieces: (usize, usize),
    run: usize,
    /// A field waiting for its other half: its frame number and whether it is the bottom one.
    field: Option<(u32, bool)>,
    pts: Option<i64>,
}

/// Cuts the stream at `codes` (piece, offset, position, first byte of each unit).
fn units(es: &Es, codes: &[(usize, usize, u64, u8)], hevc: bool, total: u64) -> Vec<Unit> {
    let mut out: Vec<Unit> = Vec::new();
    let (mut sps, mut pps) = (HashMap::new(), HashMap::new());
    // The unit being read, and whether its picture has come.
    let mut cur: Option<(Unit, bool)> = None;
    for (n, &(k, _, pos, code)) in codes.iter().enumerate() {
        let end = codes.get(n + 1).map_or(total, |c| c.2);
        let nal = |most: usize| es.bytes(pos + 3, most.min((end - pos - 3) as usize));
        let run = es.pieces[k].run;
        let kind = if hevc { code >> 1 & 63 } else { code & 31 };
        let (picture, opens) = if hevc {
            match kind {
                0..=31 => (true, nal(3).get(2).is_some_and(|b| b & 0x80 != 0)),
                _ => (false, matches!(kind, 32..=35 | 39 | 41..=44 | 48..=55)),
            }
        } else {
            match kind {
                1 | 2 | 5 => (true, nal(2).get(1).is_some_and(|b| b & 0x80 != 0)),
                _ => (false, matches!(kind, 6..=9 | 14..=18)),
            }
        };
        let mut field = None;
        if !hevc {
            match kind {
                7 => sps.extend(avc_sps(&nal(1024))),
                8 => pps.extend(avc_pps(&nal(1024)).map(|(p, s, bf)| (p, (s, bf)))),
                1 | 2 | 5 if opens => {
                    field = avc_slice(&nal(64), &sps, &pps)
                        .and_then(|(s, _)| Some((s.frame_num, s.bottom?)));
                }
                _ => {}
            }
        }
        let done = cur
            .as_ref()
            .is_none_or(|(u, had)| opens && *had || u.run != run);
        if done {
            out.extend(cur.take().filter(|c| c.1).map(|c| c.0));
            cur = Some((
                Unit {
                    from: pos,
                    to: pos,
                    pieces: (k, k),
                    run,
                    field: None,
                    pts: None,
                },
                false,
            ));
        }
        let Some((u, had)) = &mut cur else { continue };
        if picture && !*had {
            *had = true;
            u.pieces.1 = k;
            u.field = field;
            // The other field of the picture before.
            let first = out.last_mut().filter(|p| p.run == run);
            if let (Some((n, bottom)), Some(p)) = (field, first)
                && p.field == Some((n, !bottom))
            {
                p.field = None;
                let mut both = out.pop();
                if let Some(b) = both.take() {
                    *u = b;
                }
            }
        }
        u.to = end;
    }
    out.extend(cur.filter(|c| c.1).map(|c| c.0));
    out
}

/// Gives every unit a time: its packet's, else spread between those before and after.
fn time(units: &mut [Unit], pieces: &[Piece]) {
    let mut used = 0;
    for u in units.iter_mut() {
        // A packet's time is that of the first picture that starts in it.
        let from = u.pieces.0.max(used);
        for p in pieces.get(from..=u.pieces.1).unwrap_or_default() {
            u.pts = u.pts.or(p.pts);
        }
        used = used.max(u.pieces.1 + 1);
    }
    let timed: Vec<usize> = (0..units.len())
        .filter(|&i| units[i].pts.is_some())
        .collect();
    let at = |u: &[Unit], i: usize| u[i].pts.unwrap_or(0);
    // How long a picture is: the commonest step between timed neighbours.
    let mut steps: Vec<i64> = timed
        .windows(2)
        .map(|w| (at(units, w[1]) - at(units, w[0])) / (w[1] - w[0]) as i64)
        .filter(|&d| (300..90_000 * 2).contains(&d))
        .collect();
    steps.sort_unstable();
    let step = steps.get(steps.len() / 2).copied().unwrap_or(USUAL);
    let first = timed.first().copied().unwrap_or(0);
    let start = units.get(first).and_then(|u| u.pts).unwrap_or(0);
    for (i, u) in units.iter_mut().take(first).enumerate() {
        u.pts = Some(start - (first - i) as i64 * step);
    }
    let mut last = (first, start);
    for i in first..units.len() {
        if let Some(t) = units[i].pts {
            last = (i, t);
            continue;
        }
        let next = timed.get(timed.partition_point(|&k| k < i)).copied();
        let n = (i - last.0) as i64;
        units[i].pts = Some(match next.map(|k| (k, at(units, k))) {
            Some((k, t)) if t > last.1 && units[k].run == units[i].run => {
                last.1 + (t - last.1) * n / (k - last.0) as i64
            }
            _ => last.1 + n * step,
        });
    }
}

/// The video track, times from `origin`.
pub(super) fn track(
    es: &Es,
    codes: &[(usize, usize, u64, u8)],
    codec: Codec,
    layout: PsLayout,
    origin: i64,
    total: u64,
    movie: &mut Movie,
) -> Result<VideoTrack> {
    let hevc = codec == Codec::Hevc;
    let mut list = units(es, codes, hevc, total);
    if list.len() > MAX_SAMPLES {
        return Err(Error::Unsupported(format!("{} pictures", list.len())));
    }
    time(&mut list, es.pieces);
    let mut sets = ParamSets::default();
    let mut samples: Vec<Sample> = Vec::with_capacity(list.len());
    for u in &list {
        let head = es.bytes(u.from, PEEK.min((u.to - u.from) as usize));
        let sync = if hevc {
            hevc_kind(&head, &mut sets)
        } else {
            h264_kind(&head, &mut sets, movie)
        };
        let (k, off) = locate(es, u.from);
        samples.push(Sample {
            offset: es.pieces[k].at as u64 | (off as u64) << SKIP_SHIFT,
            size: (u.to - u.from).min(u64::from(u32::MAX)) as u32,
            dts: 0,
            cts: u.pts.unwrap_or(origin) - origin,
            duration: 0,
            sync,
        });
    }
    // Two pictures stamped with one time stay two.
    let mut order: Vec<usize> = (0..samples.len()).collect();
    order.sort_by_key(|&i| (samples[i].cts, i));
    for w in 1..order.len() {
        let before = samples[order[w - 1]].cts;
        let s = &mut samples[order[w]];
        s.cts = s.cts.max(before + 1);
    }
    let mut times: Vec<i64> = samples.iter().map(|s| s.cts).collect();
    times.sort_unstable();
    let step = times
        .windows(2)
        .map(|w| w[1] - w[0])
        .filter(|&d| d > 1)
        .min()
        .unwrap_or(USUAL);
    // Decoding order: each no later than it is shown.
    for (s, &t) in samples.iter_mut().zip(&times) {
        s.dts = t.max(0) as u64;
        let next = times.partition_point(|&c| c <= s.cts);
        let d = times.get(next).map_or(step, |n| n - s.cts);
        s.duration = d.clamp(0, i64::from(u32::MAX)) as u32;
    }
    if !samples.iter().any(|s| s.sync)
        && let Some(s) = samples.first_mut()
    {
        s.sync = true;
    }
    let mut v = VideoTrack {
        codec: Some(codec),
        config: if hevc { sets.hvcc() } else { sets.avcc() },
        timescale: 90_000,
        layout: Layout::Ps(PsLayout {
            nal: true,
            ..layout
        }),
        duration: times.last().map_or(0, |&l| (l + step).max(0) as u64),
        sample_count: samples.len() as u32,
        interlaced: sets.interlaced,
        ..VideoTrack::default()
    };
    if let Some((w, h)) = sets.size {
        (v.width, v.height) = (w, h);
        v.display = (w, h);
    }
    if let Some(par) = sets.aspect {
        v.pixel_aspect = Some(par);
        v.display = v.shown_size();
    }
    v.samples = samples;
    Ok(v)
}

/// The kinds of the streams, from a programme stream map: (stream, its type).
pub(super) fn stream_types(data: &[u8]) -> Vec<(u8, u8)> {
    let mut at = 0;
    let head = &data[..data.len().min(super::EDGE)];
    while let Some(a) = super::resync(head, at) {
        let Some(p) = super::packet(head, a) else {
            at = a + 4;
            continue;
        };
        at = p.end.max(a + 4);
        if p.code != 0xBC {
            continue;
        }
        let read = || {
            let b = head.get(a + 6..p.end.min(head.len()))?;
            let two = |i: usize| {
                Some(usize::from(u16::from_be_bytes([
                    *b.get(i)?,
                    *b.get(i + 1)?,
                ])))
            };
            let mut i = 4 + two(2)?;
            let end = i + 2 + two(i)?;
            i += 2;
            let mut out = Vec::new();
            while i + 4 <= end.min(b.len()) {
                out.push((b[i + 1], b[i]));
                i += 4 + two(i + 2)?;
            }
            Some(out)
        };
        if let Some(list) = read().filter(|l| !l.is_empty()) {
            return list;
        }
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::*;

    /// One PES packet of the stream 0xE0.
    fn pes(pts: Option<i64>, body: &[u8]) -> Vec<u8> {
        let mut h = vec![0x80, 0, 0];
        if let Some(t) = pts {
            h = vec![
                0x80,
                0x80,
                5,
                0x21 | (t >> 29 & 14) as u8,
                (t >> 22) as u8,
                1 | (t >> 14 & 0xFE) as u8,
                (t >> 7) as u8,
                1 | (t << 1 & 0xFE) as u8,
            ];
        }
        let mut v = vec![0, 0, 1, 0xE0];
        v.extend_from_slice(&((h.len() + body.len()) as u16).to_be_bytes());
        v.extend_from_slice(&h);
        v.extend_from_slice(body);
        v
    }

    const PACK_HEAD: [u8; 14] = [0, 0, 1, 0xBA, 0x44, 0, 4, 0, 4, 1, 0, 0, 3, 0xF8];
    /// 320×240, Constrained Baseline.
    const SPS: [u8; 15] = [
        0, 0, 0, 1, 0x67, 0x42, 0xC0, 0x0D, 0xD9, 0x01, 0x41, 0xFA, 0x10, 0x00, 0x80,
    ];
    const PPS: [u8; 8] = [0, 0, 0, 1, 0x68, 0xCB, 0x83, 0xCB];

    #[test]
    fn pictures_over_several_packets() {
        let mut d = PACK_HEAD.to_vec();
        // A key frame: its sets in packets of their own, its slice over two.
        d.extend(pes(Some(90_000), &SPS));
        d.extend(pes(None, &PPS));
        let mut slice = vec![0, 0, 0, 1, 0x65, 0x88, 0x84];
        slice.extend([0x55; 60]);
        d.extend(pes(None, &slice[..40]));
        d.extend(pes(None, &slice[40..]));
        // Two pictures in one packet, one more later.
        let next = [&[0, 0, 0, 1, 0x41, 0x9A][..], &[0x33; 20]].concat();
        d.extend(pes(Some(93_600), &[&next[..], &next[..]].concat()));
        d.extend(pes(Some(100_800), &next));
        assert!(sniff(&d));
        let m = parse(&d, true).unwrap();
        let v = m.video.as_ref().unwrap();
        assert_eq!(v.codec, Some(Codec::H264));
        assert!(!v.config.is_empty() && v.width > 0);
        let cts: Vec<i64> = v.samples.iter().map(|s| s.cts).collect();
        assert_eq!(cts, [0, 3600, 7200, 10_800]);
        let sync: Vec<bool> = v.samples.iter().map(|s| s.sync).collect();
        assert_eq!(sync, [true, false, false, false]);
        let first = v.layout.read(&d, &v.samples[0]).unwrap();
        // Length-prefixed: the two sets, then the slice joined again.
        assert_eq!(&first[..4], &[0, 0, 0, 11]);
        assert!(first.ends_with(&slice[4..]));
        let second = v.layout.read(&d, &v.samples[2]).unwrap();
        assert_eq!(second, [&[0, 0, 0, 22][..], &next[4..]].concat());
    }

    #[test]
    fn a_stream_map_names_telephone_sound() {
        let map = [
            0, 0, 1, 0xBC, 0, 18, 0xE1, 0xFF, 0, 0, 0, 8, 0x1B, 0xE0, 0, 0, 0x90, 0xC0, 0, 0, 0, 0,
            0, 0,
        ];
        let d = [&PACK_HEAD[..], &map].concat();
        assert_eq!(stream_types(&d), [(0xE0, 0x1B), (0xC0, 0x90)]);
        assert!(stream_types(&d[..20]).is_empty());
    }
}
