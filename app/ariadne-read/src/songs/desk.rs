//! 音乐制作软件的工程：Ableton Live（`.als`）、REAPER（`.rpp`）、FL Studio（`.flp`）、
//! LMMS（`.mmp`、`.mmpz`）。里面的 MIDI 片段照编排接成一首；录音在别的文件里，只数一数。

use std::io::Read;

use ariadne_lang::tf;

use super::{MOST, Note, Tune};
use crate::office::xml::{El, parse};

mod fruit;
mod reaper;

/// 解开以后最多多大。
const BIG: u64 = 512 << 20;

pub fn read(b: &[u8]) -> Option<Tune> {
    let own;
    let b = if b.starts_with(&[0x1F, 0x8B]) {
        own = opened(flate2::read::GzDecoder::new(b))?;
        &own[..]
    } else if let Some(b) = b
        .get(4..)
        .filter(|b| matches!(b, [0x78, 1 | 0x5E | 0x9C | 0xDA, ..]))
    {
        // Qt 压缩的：前面四个字节是原来的大小。
        own = opened(flate2::read::ZlibDecoder::new(b))?;
        &own[..]
    } else {
        b
    };
    if b.starts_with(b"FLhd") {
        return done(fruit::read(b)?);
    }
    let head = &b[..b.len().min(2048)];
    let has = |w: &[u8]| memchr::memmem::find(head, w).is_some();
    if b.trim_ascii_start().starts_with(b"<REAPER_PROJECT") {
        done(reaper::read(&crate::mail::plain_text(b))?)
    } else if has(b"<Ableton") {
        done(ableton(&parse(&crate::mail::plain_text(b))?)?)
    } else if has(b"<lmms-project") || has(b"<multimedia-project") {
        done(lmms(&parse(&crate::mail::plain_text(b))?)?)
    } else {
        None
    }
}

fn opened(r: impl Read) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    // 尾巴断了的，前面的照用。
    let ok = r.take(BIG).read_to_end(&mut out);
    (ok.is_ok() || !out.is_empty()).then_some(out)
}

/// 排好次序，数目太多的截断。
fn done(mut d: Desk) -> Option<Tune> {
    let mut tune = Tune {
        pace: d.pace,
        ..Tune::default()
    };
    tune.pace.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut left = MOST;
    for (name, notes) in &mut d.voices {
        notes.retain(|n| n.long > 0.0 && n.at.is_finite() && n.long.is_finite() && n.at >= 0.0);
        notes.sort_by(|a, b| a.at.total_cmp(&b.at));
        notes.truncate(left);
        left -= notes.len();
        tune.tools.push(match d.drums.contains(name) {
            true => None,
            false => Some(tool(name)),
        });
    }
    tune.voices = d.voices;
    if d.sounds > 0 {
        tune.told.push(tf!("未播放的音频片段：{n}", n = d.sounds));
    }
    Some(tune)
}

/// 读到的工程。
#[derive(Default)]
struct Desk {
    pace: Vec<(f64, f64)>,
    voices: Vec<(String, Vec<Note>)>,
    /// 哪几条是鼓。
    drums: Vec<String>,
    sounds: usize,
}

/// 照名字猜用什么音色；猜不出来的用钢琴。
fn tool(name: &str) -> u8 {
    let name = name.to_lowercase();
    let all: [(&str, u8); 24] = [
        ("sub", 38),
        ("808", 38),
        ("bass", 38),
        ("piano", 0),
        ("keys", 4),
        ("rhodes", 4),
        ("organ", 16),
        ("guitar", 25),
        ("violin", 40),
        ("cello", 42),
        ("string", 48),
        ("choir", 52),
        ("vocal", 53),
        ("vox", 53),
        ("trumpet", 56),
        ("brass", 61),
        ("horn", 60),
        ("sax", 65),
        ("flute", 73),
        ("lead", 81),
        ("pad", 89),
        ("bell", 14),
        ("pluck", 45),
        ("arp", 81),
    ];
    let own = all.iter().find(|(w, _)| name.contains(w));
    own.map_or(0, |w| w.1)
}

/// 一条只放一种鼓声的，叫这个名字的是哪个键。
fn drum(name: &str) -> Option<i64> {
    let name = name.to_lowercase();
    let all: [(&str, i64); 22] = [
        ("kick", 36),
        ("bassdrum", 36),
        ("bass drum", 36),
        ("snare", 38),
        ("clap", 39),
        ("rim", 37),
        ("open hat", 46),
        ("openhat", 46),
        ("hihat_opened", 46),
        ("ohat", 46),
        ("hihat", 42),
        ("hi-hat", 42),
        ("hat", 42),
        ("crash", 49),
        ("ride", 51),
        ("cymbal", 49),
        ("tom", 45),
        ("shaker", 70),
        ("tamb", 54),
        ("cowbell", 56),
        ("conga", 63),
        ("perc", 60),
    ];
    let own = all.iter().find(|(w, _)| name.contains(w));
    own.map(|w| w.1)
}

/// 一段：在整首的哪里、多长，从自己的哪里放起，放到哪里再绕回哪里。
struct Clip {
    at: f64,
    long: f64,
    from: f64,
    round: Option<(f64, f64)>,
}

/// 把一段里的音照这一段的安排放进 `out`。
fn lay(notes: &[Note], c: &Clip, out: &mut Vec<Note>) {
    if !(c.at.is_finite() && c.long.is_finite() && c.from.is_finite()) {
        return;
    }
    let mut put = |from: f64, to: f64, at: f64| {
        // 从自己的 `from` 放到 `to`，摆在 `at`。
        for n in notes {
            if n.at >= from - 1e-6 && n.at < to - 1e-6 && out.len() < MOST {
                out.push(Note {
                    at: at + n.at - from,
                    long: n.long.min(to - n.at),
                    ..n.clone()
                });
            }
        }
    };
    let Some((back, end)) = c.round.filter(|r| r.1 - r.0 > 1e-3 && c.from < r.1) else {
        put(c.from, c.from + c.long, c.at);
        return;
    };
    let (mut from, mut gone) = (c.from, 0.0);
    // 一圈圈放，绕到放满为止。
    for _ in 0..20_000 {
        if gone >= c.long - 1e-6 {
            break;
        }
        let to = end.min(from + c.long - gone);
        put(from, to, c.at + gone);
        gone += to - from;
        from = back;
    }
}

/// `<名字 Value="…"/>` 里的数。
fn value(e: &El, path: &str) -> Option<f64> {
    word(e, path)?.parse().ok()
}

fn word<'a>(e: &'a El, path: &str) -> Option<&'a str> {
    e.down(path)?.at("Value")
}

fn at(e: &El, name: &str) -> Option<f64> {
    e.at(name)?.parse().ok()
}

// ---------------------------------------------------------------- Ableton Live

fn ableton(x: &El) -> Option<Desk> {
    let set = x.kid("LiveSet")?;
    let mut d = Desk::default();
    let main = set.kid("MasterTrack").or_else(|| set.kid("MainTrack"));
    if let Some(main) = main {
        d.pace = tempo(main);
    }
    let tracks = set.kid("Tracks")?;
    // 场景里的片段：排在第几行、属于第几条音轨。
    let mut scenes: Vec<Vec<(usize, &El)>> = Vec::new();
    for t in &tracks.kids {
        let midi = t.is("MidiTrack");
        if !midi && !t.is("AudioTrack") {
            continue;
        }
        let Some(seq) = t.down("DeviceChain/MainSequencer") else {
            continue;
        };
        let off = word(t, "DeviceChain/Mixer/Speaker/Manual") == Some("false");
        let line = |name: &str| seq.down(&format!("{name}/ArrangerAutomation/Events"));
        let on = |c: &&El| word(c, "Disabled") != Some("true");
        if !midi {
            if !off {
                let own = line("Sample").into_iter();
                d.sounds += own.flat_map(|e| e.all("AudioClip")).filter(on).count();
            }
            continue;
        }
        let name = ["Name/EffectiveName", "Name/UserName"];
        let name = name.iter().find_map(|p| word(t, p)).unwrap_or_default();
        let mut notes = Vec::new();
        if !off {
            let own = line("ClipTimeable").into_iter();
            for c in own.flat_map(|e| e.all("MidiClip")).filter(on) {
                let own = held(c);
                let from = value(c, "CurrentStart").unwrap_or(0.0);
                let to = value(c, "CurrentEnd").unwrap_or(from);
                lay(&own, &looped(c, from, to - from), &mut notes);
            }
            let slots = seq.down("ClipSlotList").map(|l| l.all("ClipSlot"));
            for (i, s) in slots.into_iter().flatten().enumerate() {
                if let Some(c) = s.down("ClipSlot/Value/MidiClip") {
                    if scenes.len() <= i {
                        scenes.resize_with(i + 1, Vec::new);
                    }
                    scenes[i].push((d.voices.len(), c));
                }
            }
        }
        let name = format!("{}{name}", if name.is_empty() { "MIDI" } else { "" });
        if holds(t, "DrumGroupDevice", 0) || drum(&name).is_some() {
            d.drums.push(name.clone());
        }
        d.voices.push((name, notes));
    }
    // 没有编排过的，一个场景接一个场景。
    if d.sounds == 0 && d.voices.iter().all(|v| v.1.is_empty()) {
        let mut from = 0.0;
        for scene in scenes {
            let own: Vec<_> = scene
                .into_iter()
                .map(|(voice, c)| {
                    let long = value(c, "Loop/LoopEnd").unwrap_or(0.0)
                        - value(c, "Loop/LoopStart").unwrap_or(0.0);
                    (voice, c, long.clamp(0.0, 4096.0))
                })
                .collect();
            let long = own.iter().fold(0.0f64, |a, c| a.max(c.2));
            for (voice, c, _) in own {
                lay(&held(c), &looped(c, from, long), &mut d.voices[voice].1);
            }
            from += (long / 4.0).ceil() * 4.0;
        }
    }
    Some(d)
}

/// 里面有没有这一种，装在组里的也算。
fn holds(e: &El, name: &str, depth: usize) -> bool {
    depth < 40
        && e.kids
            .iter()
            .any(|k| k.is(name) || holds(k, name, depth + 1))
}

/// 片段怎么绕。
fn looped(c: &El, at: f64, long: f64) -> Clip {
    let get = |n: &str| value(c, &format!("Loop/{n}")).unwrap_or(0.0);
    let on = word(c, "Loop/LoopOn") == Some("true");
    let (from, to) = (get("LoopStart"), get("LoopEnd"));
    Clip {
        at,
        long,
        from: from + get("StartRelative"),
        round: on.then_some((from, to)),
    }
}

/// 片段里的音。
fn held(c: &El) -> Vec<Note> {
    let mut out = Vec::new();
    let keys = c.down("Notes/KeyTracks").map(|k| k.all("KeyTrack"));
    for k in keys.into_iter().flatten() {
        let key = value(k, "MidiKey").unwrap_or(60.0) as i64;
        let own = k.kid("Notes").map(|n| n.all("MidiNoteEvent"));
        for n in own.into_iter().flatten() {
            if n.at("IsEnabled") == Some("false") {
                continue;
            }
            out.push(Note {
                at: at(n, "Time").unwrap_or(0.0),
                long: at(n, "Duration").unwrap_or(0.0),
                key,
                loud: at(n, "Velocity").unwrap_or(100.0) as u8,
                word: String::new(),
            });
        }
    }
    out
}

fn tempo(main: &El) -> Vec<(f64, f64)> {
    let mixer = main.down("DeviceChain/Mixer/Tempo");
    let Some(own) = mixer else { return Vec::new() };
    let now = value(own, "Manual").unwrap_or(120.0);
    let id = own.kid("AutomationTarget").and_then(|t| t.at("Id"));
    let lines = main.down("AutomationEnvelopes/Envelopes");
    let line = lines.and_then(|l| {
        l.all("AutomationEnvelope")
            .find(|e| id.is_some() && word(e, "EnvelopeTarget/PointeeId") == id)
    });
    let events = line.and_then(|l| l.down("Automation/Events"));
    let dots: Vec<(f64, f64)> = events
        .map(|e| {
            let dots = e.all("FloatEvent");
            dots.filter_map(|f| Some((at(f, "Time")?.max(0.0), at(f, "Value")?)))
                .collect()
        })
        .unwrap_or_default();
    if dots.is_empty() {
        return vec![(0.0, now)];
    }
    ramped(&dots)
}

/// 两点之间慢慢变的，切成小段。
fn ramped(dots: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    for w in dots.windows(2) {
        let ((a, x), (b, y)) = (w[0], w[1]);
        let steps = match (x - y).abs() < 1e-6 {
            true => 1,
            false => ((b - a) * 2.0).ceil().clamp(1.0, 64.0) as usize,
        };
        for i in 0..steps {
            let k = i as f64 / steps as f64;
            out.push((a + (b - a) * k, x + (y - x) * k));
        }
    }
    out.extend(dots.last());
    out
}

// ---------------------------------------------------------------- LMMS

/// 一拍分成多少份，一小节多少份。
const TICKS: f64 = 48.0;
const BAR: f64 = 192.0;

fn lmms(x: &El) -> Option<Desk> {
    let song = x.kid("song")?;
    let head = x.kid("head")?;
    let pace = at(head, "bpm")
        .or_else(|| at(head.kid("bpm")?, "value"))
        .unwrap_or(140.0);
    let mut d = Desk {
        pace: vec![(0.0, pace)],
        ..Desk::default()
    };
    // 第二十三次改版以后，键的编号和 MIDI 一样；以前低一个八度。
    let version = x.at("version").and_then(|v| v.parse::<u32>().ok());
    let shift = if version.unwrap_or(0) >= 23 { 0 } else { 12 };
    let tracks: Vec<&El> = song
        .all("trackcontainer")
        .flat_map(|c| c.all("track"))
        .collect();
    // 节奏音轨：第几条、放在哪些地方。各种乐器的节奏都写在第一条里面。
    let mut beats: Vec<Vec<(f64, f64, f64)>> = Vec::new();
    let mut store = None;
    for t in &tracks {
        let own = t.kid("bbtrack").or_else(|| t.kid("patterntrack"));
        let Some(own) = own else { continue };
        store = store.or_else(|| own.kid("trackcontainer"));
        let clips = t
            .kids
            .iter()
            .filter(|k| k.is("bbtco") || k.is("patternclip"));
        let on = clips.filter(|c| !mute(c) && !mute(t));
        beats.push(
            on.map(|c| {
                let get = |n: &str| at(c, n).unwrap_or(0.0);
                (get("pos"), get("len"), get("off"))
            })
            .collect(),
        );
    }
    for t in &tracks {
        if t.kid("sampletrack").is_some() {
            let own = t
                .kids
                .iter()
                .filter(|k| k.is("sampletco") || k.is("sampleclip"));
            d.sounds += own.count();
        }
        let Some((name, key, clips)) = part(t) else {
            continue;
        };
        let mut notes = Vec::new();
        for c in clips.into_iter().filter(|c| !mute(c) && !mute(t)) {
            let pos = at(c, "pos").unwrap_or(0.0);
            let own = notes_of(c, shift, key);
            let end = own.iter().fold(0.0f64, |a, n| a.max(n.at + n.long));
            let bars = (end * TICKS / BAR).ceil().max(1.0) * BAR;
            let long = at(c, "len").filter(|l| *l > 0.0).unwrap_or(bars);
            let clip = Clip {
                at: pos / TICKS,
                long: long / TICKS,
                from: -at(c, "off").unwrap_or(0.0) / TICKS,
                round: None,
            };
            lay(&own, &clip, &mut notes);
        }
        d.add(name, key, notes);
    }
    for t in store.into_iter().flat_map(|s| s.all("track")) {
        let Some((name, key, clips)) = part(t) else {
            continue;
        };
        if mute(t) {
            continue;
        }
        let mut notes = Vec::new();
        for (i, c) in clips.into_iter().enumerate() {
            // 第几小节的就是第几条节奏的。
            let which = at(c, "pos").map_or(i, |p| (p / BAR).round() as usize);
            let own = notes_of(c, shift, key);
            let end = own.iter().fold(0.0f64, |a, n| a.max(n.at + n.long));
            let steps = at(c, "steps").unwrap_or(16.0) / 16.0 * BAR;
            let long = (end * TICKS).max(steps).max(1.0);
            let round = (long / BAR).ceil() * BAR / TICKS;
            for (pos, len, off) in beats.get(which).into_iter().flatten() {
                let clip = Clip {
                    at: pos / TICKS,
                    long: len / TICKS,
                    from: (-off / TICKS).rem_euclid(round),
                    round: Some((0.0, round)),
                };
                lay(&own, &clip, &mut notes);
            }
        }
        d.add(name, key, notes);
    }
    Some(d)
}

impl Desk {
    fn add(&mut self, name: String, key: Option<i64>, notes: Vec<Note>) {
        if key.is_some() {
            self.drums.push(name.clone());
        }
        self.voices.push((name, notes));
    }
}

fn mute(e: &El) -> bool {
    e.at("muted") == Some("1")
}

/// 一条乐器音轨：名字、是哪种鼓、有哪些片段。
fn part(t: &El) -> Option<(String, Option<i64>, Vec<&El>)> {
    let own = t.kid("instrumenttrack")?;
    let name = t.at("name").unwrap_or_default().to_owned();
    let kind = own.kid("instrument").and_then(|i| i.at("name"));
    let key = match kind {
        Some("kicker") => Some(36),
        // 放一段录音的，照名字看是不是鼓。
        Some("audiofileprocessor") => drum(&name),
        _ => None,
    };
    let clips = t
        .kids
        .iter()
        .filter(|k| k.is("pattern") || k.is("midiclip"));
    Some((name, key, clips.collect()))
}

fn notes_of(c: &El, shift: i64, drum: Option<i64>) -> Vec<Note> {
    let all = c.all("note").map(|n| {
        let get = |name: &str| at(n, name).unwrap_or(0.0);
        // 点一下的格子，长度写成负的。
        let long = match get("len") {
            l if l > 0.0 => l,
            _ => BAR / 16.0,
        };
        Note {
            at: get("pos") / TICKS,
            long: long / TICKS,
            key: drum.unwrap_or((get("key") as i64).saturating_add(shift)),
            loud: (at(n, "vol").unwrap_or(100.0) * 0.9).clamp(1.0, 127.0) as u8,
            word: String::new(),
        }
    });
    all.collect()
}

#[cfg(test)]
mod tests;
