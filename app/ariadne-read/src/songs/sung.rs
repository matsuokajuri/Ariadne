//! 歌声合成的工程。

use std::collections::HashMap;

use serde_json::Value;

use super::{MOST, Note, SINGS, Tune};
use crate::mail::plain_text;
use crate::office::xml::{El, Package, parse};

pub fn read(b: &[u8]) -> Option<Tune> {
    let mut tune = if b.starts_with(b"PK") {
        vocaloid5(&json(
            &Package::open(b.to_vec())?.read("Project/sequence.json")?,
        )?)?
    } else if b.starts_with(b"MThd") {
        vocaloid2(b)?
    } else {
        let head = b.trim_ascii_start();
        let head = head.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(head);
        match head.first()? {
            b'<' => {
                let x = parse(&plain_text(b))?;
                vocaloid(&x).or_else(|| cevio(&x))?
            }
            b'{' => synthesizer_v(&json(b)?)?,
            _ => {
                let text = utau_text(b);
                utau(&text).or_else(|| open_utau(&text))?
            }
        }
    };
    tune.tone = SINGS;
    for (_, notes) in &mut tune.voices {
        notes.retain(|n| n.long > 0.0 && n.at >= 0.0 && n.at.is_finite());
        notes.truncate(MOST);
        notes.sort_by(|a, b| a.at.total_cmp(&b.at));
        for n in notes {
            n.word = sung(&n.word);
        }
    }
    Some(tune)
}

/// 写着给合成器看的，换成唱的字：拖长的记号不唱，`a か` 这样带着上一个音的只留后一个。
fn sung(word: &str) -> String {
    let word = word.trim();
    let word = word.rsplit([' ', '　']).next().unwrap_or(word);
    let held = matches!(
        word,
        "-" | "+" | "+~" | "+*" | "ー" | "R" | "r" | "br" | "'"
    );
    if held { String::new() } else { word.to_owned() }
}

fn json(b: &[u8]) -> Option<Value> {
    // Synthesizer V 在后面留了一个空字符。
    let text = String::from_utf8_lossy(b);
    let text = text
        .trim_start_matches('\u{feff}')
        .trim_end_matches(['\0', ' ', '\n', '\r']);
    serde_json::from_str(text).ok()
}

fn num(v: &Value, name: &str) -> f64 {
    v[name].as_f64().unwrap_or(0.0)
}

fn list<'a>(v: &'a Value, name: &str) -> &'a [Value] {
    v[name].as_array().map_or(&[], Vec::as_slice)
}

fn word(v: &Value, name: &str) -> String {
    v[name].as_str().unwrap_or_default().to_owned()
}

/// VOCALOID 3、4 的 `.vsqx`。两版只是名字的长短不同。
fn vocaloid(x: &El) -> Option<Tune> {
    let long = x.is("vsq3");
    if !long && !x.is("vsq4") {
        return None;
    }
    let name = |a: &'static str, b: &'static str| if long { a } else { b };
    let n = |e: &El, tag: &str| {
        let k = e.kid(tag).and_then(|k| k.text.trim().parse::<f64>().ok());
        k.unwrap_or(0.0)
    };
    let master = x.kid("masterTrack")?;
    let beat = n(master, "resolution").max(1.0);
    // 前面空出来数拍子的几小节。
    let bar = master.kid("timeSig").map_or(4.0, |t| {
        let (up, low) = (n(t, name("nume", "nu")), n(t, name("denomi", "de")));
        if low > 0.0 { up * 4.0 / low } else { 4.0 }
    });
    let lead = n(master, "preMeasure") * bar * beat;
    let tick = name("posTick", "t");
    let mut tune = Tune::default();
    for t in master.all("tempo") {
        let at = (n(t, tick) - lead).max(0.0) / beat;
        tune.pace.push((at, n(t, name("bpm", "v")) / 100.0));
    }
    for t in x.all("vsTrack") {
        let title = t.kid(name("trackName", "name")).map(|k| k.words());
        let mut notes = Vec::new();
        for part in t.all(name("musicalPart", "vsPart")) {
            let from = n(part, tick) - lead;
            for e in part.all("note") {
                notes.push(Note {
                    at: (from + n(e, tick)) / beat,
                    long: n(e, name("durTick", "dur")) / beat,
                    key: n(e, name("noteNum", "n")) as i64,
                    loud: n(e, name("velocity", "v")) as u8,
                    word: e
                        .kid(name("lyric", "y"))
                        .map(|k| k.words())
                        .unwrap_or_default(),
                });
            }
        }
        tune.voices.push((title.unwrap_or_default(), notes));
    }
    Some(tune)
}

/// VOCALOID 5 起的 `.vpr`：一份 JSON。
fn vocaloid5(x: &Value) -> Option<Tune> {
    let beat = 480.0;
    let tempo = &x["masterTrack"]["tempo"];
    let mut tune = Tune::default();
    if tempo["global"]["isEnabled"].as_bool() == Some(true) {
        tune.pace
            .push((0.0, num(&tempo["global"], "value") / 100.0));
    } else {
        let all = list(tempo, "events").iter();
        tune.pace
            .extend(all.map(|t| (num(t, "pos") / beat, num(t, "value") / 100.0)));
    }
    for t in x["tracks"].as_array()? {
        let mut notes = Vec::new();
        for part in list(t, "parts") {
            let from = num(part, "pos");
            notes.extend(list(part, "notes").iter().map(|n| Note {
                at: (from + num(n, "pos")) / beat,
                long: num(n, "duration") / beat,
                key: num(n, "number") as i64,
                loud: num(n, "velocity") as u8,
                word: word(n, "lyric"),
            }));
        }
        tune.voices.push((word(t, "name"), notes));
    }
    Some(tune)
}

/// VOCALOID 2 的 `.vsq`：套着 MIDI，音写在文字事件里，像一份 INI。
fn vocaloid2(b: &[u8]) -> Option<Tune> {
    let beat = f64::from(u16::from_be_bytes([*b.get(12)?, *b.get(13)?]).max(1));
    let mut at = 14;
    let mut tune = Tune::default();
    let mut lead = 0.0;
    while let Some(h) = b.get(at..at + 8).filter(|h| h.starts_with(b"MTrk")) {
        let size = u32::from_be_bytes([h[4], h[5], h[6], h[7]]) as usize;
        let t = &b[at + 8..(at + 8).saturating_add(size).min(b.len())];
        at = (at + 8).saturating_add(size);
        let mut text = Vec::new();
        let mut p = 0;
        let mut tick = 0u32;
        let quantity = |p: &mut usize| -> Option<u32> {
            let mut v = 0u32;
            loop {
                let b = *t.get(*p)?;
                *p += 1;
                v = v << 7 | u32::from(b & 0x7F);
                if b < 0x80 {
                    return Some(v);
                }
            }
        };
        while let Some(wait) = quantity(&mut p) {
            tick = tick.saturating_add(wait);
            let Some(&first) = t.get(p) else { break };
            if first != 0xFF {
                // 控制合成器的，两个字节（换音色的一个）。
                p += if first & 0xE0 == 0xC0 { 2 } else { 3 };
                continue;
            }
            let Some(&kind) = t.get(p + 1) else { break };
            p += 2;
            let Some(n) = quantity(&mut p) else { break };
            let Some(data) = t.get(p..p + n as usize) else {
                break;
            };
            p += n as usize;
            match kind {
                // “DM:0012:”后面接着上一段。
                1 if data.starts_with(b"DM:") => {
                    let body = data[3..].iter().position(|b| *b == b':');
                    text.extend_from_slice(&data[body? + 4..]);
                }
                0x51 if n == 3 => {
                    let us = u32::from_be_bytes([0, data[0], data[1], data[2]]);
                    tune.pace
                        .push((f64::from(tick) / beat, 6e7 / f64::from(us.max(1))));
                }
                _ => {}
            }
        }
        if text.is_empty() {
            continue;
        }
        let (text, _, _) = encoding_rs::SHIFT_JIS.decode(&text);
        let of = ini(&text);
        let get = |part: &str, k: &str| of.get(part).and_then(|p| p.get(k)).copied();
        let n = |part: &str, k: &str| get(part, k).and_then(|v| v.parse::<f64>().ok());
        if let Some(m) = n("Master", "PreMeasure") {
            lead = m * 4.0;
        }
        let mut notes = Vec::new();
        for (when, ids) in of.get("EventList").into_iter().flatten() {
            let Ok(when) = when.parse::<f64>() else {
                continue;
            };
            for id in ids.split(',') {
                if get(id, "Type") != Some("Anote") {
                    continue;
                }
                let handle = get(id, "LyricHandle").and_then(|h| get(h, "L0"));
                let word = handle.and_then(|l| l.strip_prefix('"')?.split('"').next());
                notes.push(Note {
                    at: when / beat - lead,
                    long: n(id, "Length").unwrap_or(0.0) / beat,
                    key: n(id, "Note#").unwrap_or(60.0) as i64,
                    loud: n(id, "Dynamics").unwrap_or(64.0) as u8,
                    word: word.unwrap_or_default().to_owned(),
                });
            }
        }
        let name = get("Common", "Name").unwrap_or_default().to_owned();
        tune.voices.push((name, notes));
    }
    for t in &mut tune.pace {
        t.0 = (t.0 - lead).max(0.0);
    }
    (!tune.voices.is_empty()).then_some(tune)
}

/// `[段]` 和里面的 `名=值`。
fn ini(text: &str) -> HashMap<&str, HashMap<&str, &str>> {
    let mut all: HashMap<&str, HashMap<&str, &str>> = HashMap::new();
    let mut part = "";
    for l in text.lines() {
        if let Some(name) = l
            .strip_prefix('[')
            .and_then(|l| l.trim_end().strip_suffix(']'))
        {
            part = name;
        } else if let Some((k, v)) = l.split_once('=') {
            all.entry(part).or_default().insert(k, v.trim_end());
        }
    }
    all
}

/// CeVIO 的 `.ccs`。
fn cevio(x: &El) -> Option<Tune> {
    if !x.is("Scenario") {
        return None;
    }
    let beat = 960.0;
    let mut tune = Tune::default();
    let mut groups = Vec::new();
    x.find_all("Group", &mut groups);
    let mut units = Vec::new();
    x.find_all("Unit", &mut units);
    for u in units {
        let Some(song) = u.kid("Song") else { continue };
        if tune.pace.is_empty() {
            let all = song.kid("Tempo").into_iter().flat_map(|t| t.all("Sound"));
            let of = |s: &El| {
                (
                    s.num("Clock").unwrap_or(0.0) / beat,
                    s.num("Tempo").unwrap_or(120.0),
                )
            };
            tune.pace = all.map(of).collect();
        }
        let notes = song.kid("Score").into_iter().flat_map(|s| s.all("Note"));
        let notes = notes.map(|n| {
            let num = |k: &str| n.num(k).unwrap_or(0.0);
            Note {
                at: num("Clock") / beat,
                long: num("Duration") / beat,
                key: ((num("PitchOctave") + 1.0) * 12.0 + num("PitchStep")) as i64,
                loud: 90,
                word: n.at("Lyric").unwrap_or_default().to_owned(),
            }
        });
        let id = u.at("Group");
        let group = groups.iter().find(|g| id.is_some() && g.at("Id") == id);
        let name = group.and_then(|g| g.at("Name")).unwrap_or_default();
        tune.voices.push((name.to_owned(), notes.collect()));
    }
    (!tune.voices.is_empty()).then_some(tune)
}

/// Synthesizer V 的 `.svp`，和它前一代的 `.s5p`。
fn synthesizer_v(x: &Value) -> Option<Tune> {
    const BEAT: f64 = 705_600_000.0;
    let tracks = x["tracks"].as_array()?;
    let old = x["time"].is_null();
    let mut tune = Tune::default();
    let paces = if old {
        list(x, "tempo")
    } else {
        list(&x["time"], "tempo")
    };
    let bpm = if old { "beatPerMinute" } else { "bpm" };
    tune.pace = paces
        .iter()
        .map(|t| (num(t, "position") / BEAT, num(t, bpm)))
        .collect();
    let library = list(x, "library");
    for t in tracks {
        let mut notes = Vec::new();
        // 一组音，挪多少拍、几个半音。
        let mut take = |group: &Value, along: f64, up: f64| {
            notes.extend(list(group, "notes").iter().map(|n| {
                let words = word(n, if old { "lyric" } else { "lyrics" });
                Note {
                    at: (num(n, "onset") + along) / BEAT,
                    long: num(n, "duration") / BEAT,
                    key: (num(n, "pitch") + up) as i64,
                    loud: 90,
                    word: words,
                }
            }));
        };
        if old {
            take(t, 0.0, 0.0);
        } else {
            let own = &t["mainRef"];
            take(
                &t["mainGroup"],
                num(own, "blickOffset"),
                num(own, "pitchOffset"),
            );
            for r in list(t, "groups") {
                let id = &r["groupID"];
                if let Some(g) = library.iter().find(|g| g["uuid"] == *id) {
                    take(g, num(r, "blickOffset"), num(r, "pitchOffset"));
                }
            }
        }
        tune.voices.push((word(t, "name"), notes));
    }
    Some(tune)
}

/// UTAU 的文字：写着是 UTF-8 的照它读，不写的是日文 Windows 的编码。
fn utau_text(b: &[u8]) -> String {
    match std::str::from_utf8(b) {
        Ok(s) => s.trim_start_matches('\u{feff}').to_owned(),
        Err(_) => encoding_rs::SHIFT_JIS.decode(b).0.into_owned(),
    }
}

/// UTAU 的 `.ust`：音一个接一个，休止也占一个。
fn utau(text: &str) -> Option<Tune> {
    let start = text.find("[#")?;
    if !text[..start].trim().is_empty() || !text.contains("[#SETTING]") {
        return None;
    }
    let beat = 480.0;
    let mut tune = Tune::default();
    let (mut notes, mut at) = (Vec::new(), 0.0);
    let mut name = "";
    for part in text.split("\n[#") {
        let (head, body) = part.split_once('\n').unwrap_or((part, ""));
        let head = head
            .trim_end()
            .trim_start_matches("[#")
            .trim_end_matches(']');
        let get = |k: &str| {
            let of = |l: &'_ str| l.strip_prefix(k).is_some_and(|r| r.starts_with('='));
            body.lines()
                .find(|l| of(l))
                .map(|l| l[k.len() + 1..].trim())
        };
        let n = |k: &str| get(k).and_then(|v| v.replace(',', ".").parse::<f64>().ok());
        if let Some(t) = n("Tempo").filter(|t| *t > 0.0) {
            tune.pace.push((at, t));
        }
        if head == "SETTING" {
            name = get("ProjectName").unwrap_or_default();
        }
        // 编辑器插进来的前一个、后一个，不是这首里的。
        if !head.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let long = n("Length").unwrap_or(0.0).max(0.0) / beat;
        let word = get("Lyric").unwrap_or_default();
        if !matches!(word, "" | "R" | "r" | "\u{4f11}\u{7b26}") {
            notes.push(Note {
                at,
                long,
                key: n("NoteNum").unwrap_or(60.0) as i64,
                loud: n("Intensity").map_or(90, |v| (v * 0.9).clamp(1.0, 127.0) as u8),
                word: word.to_owned(),
            });
        }
        at += long;
    }
    tune.voices.push((name.to_owned(), notes));
    Some(tune)
}

/// OpenUtau 的 `.ustx`：YAML，它自己写出来的样子是固定的。
fn open_utau(text: &str) -> Option<Tune> {
    if !text.lines().any(|l| l.starts_with("ustx_version:")) {
        return None;
    }
    let clean = |v: &str| {
        let v = v.trim();
        let inner = v
            .strip_prefix(['"', '\''])
            .and_then(|s| s.strip_suffix(['"', '\'']));
        inner.unwrap_or(v).to_owned()
    };
    let (mut beat, mut pace) = (480.0f64, 120.0);
    let mut tempos: Vec<(f64, f64)> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    // 一段：哪条轨、从哪起、它的音。
    let mut parts: Vec<(usize, f64, Vec<Note>)> = Vec::new();
    let mut top = "";
    for l in text.lines() {
        let deep = l.len() - l.trim_start().len();
        let row = l.trim_start();
        let (item, row) = match row.strip_prefix("- ") {
            Some(r) => (true, r),
            None => (false, row),
        };
        let Some((k, v)) = row.split_once(':') else {
            continue;
        };
        let n = || v.trim().parse::<f64>().unwrap_or(0.0);
        if deep == 0 && !item {
            top = k;
        }
        let deep = deep + if item { 2 } else { 0 };
        match (top, deep, k) {
            ("resolution", 0, _) => beat = n().max(1.0),
            ("bpm", 0, _) => pace = n(),
            ("tempos", _, "position") => tempos.push((n(), 120.0)),
            ("tempos", _, "bpm") => {
                if let Some(t) = tempos.last_mut() {
                    t.1 = n();
                }
            }
            ("tracks", 2, _) => {
                if item {
                    names.push(String::new());
                }
                if let Some(name) = names.last_mut().filter(|_| k == "track_name") {
                    *name = clean(v);
                }
            }
            ("voice_parts", 2, _) => {
                if item {
                    parts.push((0, 0.0, Vec::new()));
                }
                match (k, parts.last_mut()) {
                    ("track_no", Some(p)) => p.0 = n() as usize,
                    ("position", Some(p)) => p.1 = n(),
                    _ => {}
                }
            }
            ("voice_parts", 4, _) => {
                let Some(p) = parts.last_mut() else { continue };
                if item && k == "position" {
                    p.2.push(Note {
                        loud: 90,
                        ..Note::default()
                    });
                }
                match (k, p.2.last_mut()) {
                    ("position", Some(e)) => e.at = n(),
                    ("duration", Some(e)) => e.long = n(),
                    ("tone", Some(e)) => e.key = n() as i64,
                    ("lyric", Some(e)) => e.word = clean(v),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    let mut tune = Tune {
        pace: match tempos.is_empty() {
            true => vec![(0.0, pace)],
            false => tempos.iter().map(|t| (t.0 / beat, t.1)).collect(),
        },
        voices: names.into_iter().map(|n| (n, Vec::new())).collect(),
        ..Tune::default()
    };
    for (track, from, notes) in parts {
        let Some(voice) = tune.voices.get_mut(track) else {
            continue;
        };
        voice.1.extend(notes.into_iter().map(|n| Note {
            at: (from + n.at) / beat,
            long: n.long / beat,
            ..n
        }));
    }
    Some(tune)
}
