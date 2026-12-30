//! EDL：一行一个剪辑点，磁带机时代传下来的写法。

use super::{Clip, Cut, Kind, Track, What};

/// 时间码的四段；分帧的那一段前面写 `;` 的跳号。
fn code(s: &str) -> Option<[u32; 4]> {
    let mut out = [0; 4];
    let mut n = 0;
    for part in s.split([':', ';', '.']) {
        *out.get_mut(n)? = part.parse().ok()?;
        n += 1;
    }
    (n == 4).then_some(out)
}

struct Event<'a> {
    n: &'a str,
    reel: &'a str,
    on: &'a str,
    how: &'a str,
    /// 转场有几帧。
    blend: u32,
    codes: [[u32; 4]; 4],
    name: String,
    to: String,
    file: String,
    speed: Option<f64>,
}

fn event(line: &str) -> Option<Event<'_>> {
    let w: Vec<&str> = line.split_whitespace().collect();
    let n = *w
        .first()
        .filter(|n| n.starts_with(|c: char| c.is_ascii_digit()))?;
    let at = w.len().checked_sub(4)?;
    let mut codes = [[0; 4]; 4];
    for (c, s) in codes.iter_mut().zip(&w[at..]) {
        *c = code(s)?;
    }
    if at < 4 {
        return None;
    }
    let blend = w[4..at].first().and_then(|s| s.parse().ok()).unwrap_or(0);
    Some(Event {
        n,
        reel: w[1],
        on: w[2],
        how: w[3],
        blend,
        codes,
        name: String::new(),
        to: String::new(),
        file: String::new(),
        speed: None,
    })
}

/// 在哪几条轨道上：画面、几路声音。
fn places(on: &str) -> Vec<(Kind, u32)> {
    let mut out = Vec::new();
    for part in on.to_uppercase().split(['/', '+', ',']) {
        let digits = part.trim_start_matches(|c: char| !c.is_ascii_digit());
        let n = digits.parse().unwrap_or(1u32).clamp(1, 99);
        match part.trim_end_matches(|c: char| c.is_ascii_digit()) {
            "V" => out.push((Kind::Video, n)),
            "A" => out.push((Kind::Sound, n)),
            "AA" => out.extend([(Kind::Sound, 1), (Kind::Sound, 2)]),
            "B" => out.extend([(Kind::Video, 1), (Kind::Sound, 1)]),
            _ => {}
        }
    }
    out
}

pub fn edl(text: &str) -> Option<Vec<Cut>> {
    let mut events: Vec<Event> = Vec::new();
    let mut c = Cut::default();
    let mut drop = false;
    let mut marks = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        let after = |head: &str| {
            let own = line.get(..head.len())?;
            let same = own.eq_ignore_ascii_case(head);
            same.then(|| line[head.len()..].trim().to_owned())
        };
        if let Some(t) = after("TITLE:") {
            c.title = t;
        } else if let Some(t) = after("FCM:") {
            drop |= t.to_uppercase().starts_with("DROP");
        } else if let Some(e) = event(line) {
            events.push(e);
        } else if let Some(e) = events.last_mut() {
            let said = |head: &str| after(&format!("* {head}")).or(after(&format!("*{head}")));
            if let Some(t) = said("FROM CLIP NAME:") {
                e.name = t;
            } else if let Some(t) = said("TO CLIP NAME:") {
                e.to = t;
            } else if let Some(t) = said("SOURCE FILE:") {
                e.file = t;
            } else if let Some(t) = after("M2 ") {
                e.speed = t.split_whitespace().nth(1).and_then(|s| s.parse().ok());
            } else if let Some(t) = said("LOC:") {
                let mut w = t.splitn(3, ' ');
                if let Some(at) = w.next().and_then(code) {
                    let name = w.nth(1).unwrap_or_default().trim().to_owned();
                    marks.push((at, name));
                }
            }
        }
    }
    if events.is_empty() {
        return None;
    }
    // 每秒几帧没有写：按见到的最大帧数猜。
    let most = events.iter().flat_map(|e| e.codes).map(|c| c[3]).max()?;
    let rate = match most {
        0..25 if !drop => 25.0,
        0..30 => 30.0,
        30..50 => 50.0,
        _ => 60.0,
    };
    let time = |[h, m, s, frames]: [u32; 4]| {
        f64::from(h) * 3600.0 + f64::from(m) * 60.0 + f64::from(s) + f64::from(frames) / rate
    };
    c.rate = Some(rate);
    let first = (events.iter())
        .filter(|e| e.codes[3] != e.codes[2])
        .map(|e| time(e.codes[2]))
        .fold(f64::INFINITY, f64::min);
    c.start = if first.is_finite() { first } else { 0.0 };
    let start = c.start;
    c.marks = (marks.into_iter())
        .map(|(at, name)| (time(at) - start, name))
        .collect();
    let mut tracks: Vec<((Kind, u32), Track)> = Vec::new();
    let mut before: Option<&Event> = None;
    for e in &events {
        let [from, _, at, end] = e.codes.map(time);
        let same = before.filter(|b| b.n == e.n);
        // 转场的下一段：名字写在两行后面。
        let next = (e.blend > 0).then_some(&e.to).filter(|t| !t.is_empty());
        let next = next.or(same.map(|b| &b.to).filter(|t| !t.is_empty()));
        before = Some(e);
        if end <= at || matches!(e.reel.to_uppercase().as_str(), "BL" | "BLACK") {
            continue;
        }
        let name = match next.unwrap_or(&e.name) {
            n if n.is_empty() => e.reel,
            n => n,
        };
        for key in places(e.on) {
            let spot = tracks.iter().position(|t| t.0 == key);
            let spot = spot.unwrap_or_else(|| {
                let mut t = Track {
                    kind: key.0,
                    ..Track::default()
                };
                t.name = format!("{}{}", if key.0 == Kind::Video { 'V' } else { 'A' }, key.1);
                tracks.push((key, t));
                tracks.len() - 1
            });
            let list = &mut tracks[spot].1.clips;
            list.push(Clip {
                name: name.to_owned(),
                at: at - c.start,
                long: end - at,
                from: Some(from),
                speed: e.speed.map_or(1.0, |s| s / rate),
                media: match e.file.is_empty() {
                    true => e.reel.to_owned(),
                    false => e.file.clone(),
                },
                ..Clip::default()
            });
            if e.blend > 0 {
                list.push(Clip {
                    name: match e.how.chars().next() {
                        Some('D' | 'd') => "Dissolve".to_owned(),
                        _ => e.how.to_owned(),
                    },
                    at: at - c.start,
                    long: f64::from(e.blend) / rate,
                    what: What::Transition,
                    ..Clip::default()
                });
            }
        }
    }
    tracks.sort_by_key(|((k, n), _)| match k {
        Kind::Sound => (1, *n),
        _ => (0, 99 - n),
    });
    c.tracks = tracks.into_iter().map(|t| t.1).collect();
    Some(vec![c])
}
