//! FL Studio 的工程（`.flp`）：一个接一个的事件，编号的大小说明后面跟着多少个字节。

use std::collections::BTreeMap;

use super::{Clip, Desk, drum, lay};
use crate::songs::Note;

#[derive(Default)]
struct Channel {
    name: String,
    kind: u8,
    off: bool,
}

#[derive(Default)]
struct Pattern {
    notes: Vec<(u16, Note)>,
    /// 写明了的长度，几拍。
    long: f64,
}

/// 排在时间线上的一块。
struct Item {
    at: f64,
    long: f64,
    from: f64,
    pattern: Option<u16>,
    channel: u16,
    track: usize,
}

fn word(b: &[u8], at: usize) -> u16 {
    b.get(at..)
        .and_then(|b| b.first_chunk())
        .map_or(0, |b| u16::from_le_bytes(*b))
}

fn long(b: &[u8], at: usize) -> u32 {
    b.get(at..)
        .and_then(|b| b.first_chunk())
        .map_or(0, |b| u32::from_le_bytes(*b))
}

/// 一个事件：编号和内容。
fn next<'a>(b: &mut &'a [u8]) -> Option<(u8, &'a [u8])> {
    let (id, mut rest) = b.split_first()?;
    let size = match id {
        0..64 => 1,
        64..128 => 2,
        128..192 => 4,
        _ => {
            let mut n = 0usize;
            for k in 0..4 {
                let (v, more) = rest.split_first()?;
                rest = more;
                n |= usize::from(v & 0x7F) << (7 * k);
                if v & 0x80 == 0 {
                    break;
                }
            }
            n
        }
    };
    let (own, rest) = rest.split_at_checked(size)?;
    *b = rest;
    Some((*id, own))
}

/// 11.5 起是 UTF-16，以前是一个字节一个字。
fn text(b: &[u8], wide: bool) -> String {
    let own = if wide {
        let all: Vec<u16> = b
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        String::from_utf16_lossy(&all)
    } else {
        crate::mail::plain_text(b.strip_suffix(b"\0").unwrap_or(b))
    };
    own.trim_end_matches('\0').trim().to_owned()
}

pub fn read(b: &[u8]) -> Option<Desk> {
    let beat = f64::from(word(b, 12).max(1));
    let size = usize::try_from(long(b, 4)).ok()?.checked_add(16)?;
    let mut b = b.get(size..)?;
    let mut channels: BTreeMap<u16, Channel> = BTreeMap::new();
    let mut patterns: BTreeMap<u16, Pattern> = BTreeMap::new();
    let (mut channel, mut pattern) = (0u16, 0u16);
    let (mut wide, mut tracks) = (false, 499usize);
    let (mut pace, mut coarse, mut fine) = (None, 0.0, 0.0);
    // 每一套编排各有一份时间线和音轨，放第一套。
    let mut sets: Vec<(Vec<Item>, Vec<bool>)> = Vec::new();
    while let Some((id, own)) = next(&mut b) {
        let tick = |v: u32| f64::from(v) / beat;
        match id {
            0 => {
                if let Some(c) = channels.get_mut(&channel) {
                    c.off = own[0] == 0;
                }
            }
            21 => channels.entry(channel).or_default().kind = own[0],
            64 => {
                channel = word(own, 0);
                channels.entry(channel).or_default();
            }
            65 => pattern = word(own, 0),
            66 => coarse = f64::from(word(own, 0)),
            93 => fine = f64::from(word(own, 0)) / 1000.0,
            156 => pace = Some(f64::from(long(own, 0)) / 1000.0),
            99 => sets.push(Default::default()),
            164 => patterns.entry(pattern).or_default().long = tick(long(own, 0)),
            199 => {
                let own = String::from_utf8_lossy(own);
                let mut parts = own
                    .split('.')
                    .map(|p| p.trim_matches('\0').parse().unwrap_or(0));
                let v: [u32; 3] = std::array::from_fn(|_| parts.next().unwrap_or(0));
                wide = v >= [11, 5, 0];
                tracks = if v >= [12, 9, 1] { 499 } else { 198 };
            }
            192 | 203 => {
                let c = channels.entry(channel).or_default();
                let name = text(own, wide);
                if !name.is_empty() {
                    c.name = name;
                }
            }
            224 => {
                let all = own
                    .as_chunks::<24>()
                    .0
                    .iter()
                    .filter(|n| word(*n, 4) & 8 == 0);
                let all = all.map(|n| {
                    // 在格子里点一下的，长度是零。
                    let l = match long(n, 8) {
                        0 => 0.25,
                        l => tick(l),
                    };
                    let note = Note {
                        at: tick(long(n, 0)),
                        long: l,
                        key: i64::from(word(n, 12)),
                        loud: n[21].min(127),
                        word: String::new(),
                    };
                    (word(n, 6), note)
                });
                patterns.entry(pattern).or_default().notes.extend(all);
            }
            233 => {
                let size = if own.len().is_multiple_of(60) { 60 } else { 32 };
                if sets.is_empty() {
                    sets.push(Default::default());
                }
                let items = &mut sets.last_mut()?.0;
                items.extend(own.chunks_exact(size).map(|i| {
                    let (base, index) = (word(i, 4), word(i, 6));
                    // 没有裁过的写成负一，有整数的写法，也有小数的。
                    let from = match long(i, 24) {
                        0xFFFF_FFFF | 0xBF80_0000 => 0.0,
                        v if v < 1 << 28 => tick(v),
                        v => f64::from(f32::from_bits(v)).max(0.0) / beat,
                    };
                    Item {
                        at: tick(long(i, 0)),
                        long: tick(long(i, 8)),
                        from,
                        pattern: index.checked_sub(base).filter(|p| *p > 0),
                        channel: index,
                        track: tracks.saturating_sub(usize::from(word(i, 12))),
                    }
                }));
            }
            238 => {
                if let Some(s) = sets.last_mut() {
                    s.1.push(own.get(12).is_none_or(|v| *v != 0));
                }
            }
            _ => {}
        }
    }
    let mut d = Desk {
        pace: vec![(0.0, pace.unwrap_or(coarse + fine).max(10.0))],
        ..Desk::default()
    };
    let whole = |p: &Pattern| {
        let end = p.notes.iter().fold(0.0f64, |a, n| a.max(n.1.at + n.1.long));
        p.long.max((end / 4.0).ceil() * 4.0)
    };
    let mut clips: Vec<(u16, Clip)> = Vec::new();
    if let Some((items, on)) = sets.into_iter().find(|s| !s.0.is_empty()) {
        for i in items {
            if on.get(i.track) == Some(&false) {
                continue;
            }
            let Some(p) = i.pattern else {
                let kind = channels.get(&i.channel).map(|c| c.kind);
                // 自动变化的线不是录音。
                d.sounds += usize::from(kind != Some(5));
                continue;
            };
            let long = patterns.get(&p).map_or(0.0, |p| p.long);
            let round = (long > 0.0).then_some((0.0, long));
            clips.push((
                p,
                Clip {
                    at: i.at,
                    long: i.long,
                    from: i.from,
                    round,
                },
            ));
        }
    } else {
        // 没有编排过的，一段接一段。
        let mut at = 0.0;
        for (k, p) in &patterns {
            let long = whole(p);
            clips.push((
                *k,
                Clip {
                    at,
                    long,
                    from: 0.0,
                    round: None,
                },
            ));
            at += long;
        }
    }
    for (id, c) in &channels {
        if c.off {
            continue;
        }
        // 放一段录音的，照名字看是不是鼓。
        let key = if c.kind == 0 { drum(&c.name) } else { None };
        let mut notes = Vec::new();
        for (p, clip) in &clips {
            let Some(p) = patterns.get(p) else { continue };
            let own = p.notes.iter().filter(|n| n.0 == *id);
            let own: Vec<Note> = own
                .map(|n| Note {
                    key: key.unwrap_or(n.1.key),
                    ..n.1.clone()
                })
                .collect();
            lay(&own, clip, &mut notes);
        }
        if !notes.is_empty() {
            d.add(c.name.clone(), key, notes);
        }
    }
    Some(d)
}
