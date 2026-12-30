//! REAPER 的工程（`.rpp`）：一行一项的文本，`<` 开始一块，`>` 结束。时间用秒，MIDI 里用拍。

use std::collections::HashMap;

use super::{Clip, Desk, lay};
use crate::songs::Note;

/// 一行里的词；带空格的用引号括着。
fn words(line: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut s = line.trim_start();
    while let Some(c) = s.chars().next() {
        let (own, rest) = if matches!(c, '"' | '\'' | '`') {
            s[1..].split_once(c).unwrap_or((&s[1..], ""))
        } else {
            s.split_once(char::is_whitespace).unwrap_or((s, ""))
        };
        out.push(own);
        s = rest.trim_start();
    }
    out
}

fn num(w: &[&str], i: usize) -> f64 {
    let v = w.get(i).and_then(|v| v.parse::<f64>().ok());
    v.filter(|v| v.is_finite()).unwrap_or(0.0)
}

/// 秒和拍：几秒起，这时是第几拍，一秒几拍。
struct Clock(Vec<(f64, f64, f64)>);

impl Clock {
    fn new(dots: &[(f64, f64)]) -> Self {
        let mut all: Vec<(f64, f64, f64)> = Vec::new();
        for &(at, pace) in dots {
            let speed = pace.clamp(1.0, 5000.0) / 60.0;
            let beat = all.last().map_or(0.0, |l| l.1 + (at - l.0) * l.2);
            all.push((at, beat, speed));
        }
        Clock(all)
    }

    fn beat(&self, second: f64) -> f64 {
        let i = self.0.partition_point(|c| c.0 <= second).max(1) - 1;
        self.0.get(i).map_or(0.0, |c| c.1 + (second - c.0) * c.2)
    }
}

/// 一段 MIDI：音，和一圈多长。
#[derive(Default)]
struct Source {
    notes: Vec<Note>,
    long: f64,
    ticks: f64,
    beat: f64,
    held: HashMap<(u8, u8), (f64, u8)>,
    drum: bool,
}

impl Source {
    /// `E 480 90 3c 60`：离上一个多久、三个字节。
    fn event(&mut self, w: &[&str]) {
        self.ticks += num(w, 1);
        let at = self.ticks / self.beat.max(1.0);
        self.long = at;
        let byte = |i: usize| w.get(i).and_then(|v| u8::from_str_radix(v, 16).ok());
        let (Some(kind), Some(key), Some(loud)) = (byte(2), byte(3), byte(4)) else {
            return;
        };
        if w[0].ends_with('m') || !matches!(kind >> 4, 8 | 9) {
            return;
        }
        let channel = kind & 15;
        self.drum |= channel == 9;
        if let Some((from, loud)) = self.held.remove(&(channel, key)) {
            self.notes.push(Note {
                at: from,
                long: at - from,
                key: i64::from(key),
                loud,
                word: String::new(),
            });
        }
        if kind >> 4 == 9 && loud > 0 {
            self.held.insert((channel, key), (at, loud));
        }
    }
}

/// 摆在时间线上的一块；每一遍录的各有一份内容。
#[derive(Default)]
struct Item {
    at: f64,
    long: f64,
    from: f64,
    round: bool,
    mute: bool,
    takes: Vec<Option<Source>>,
    chosen: usize,
}

pub fn read(text: &str) -> Option<Desk> {
    let mut stack: Vec<String> = Vec::new();
    let mut dots: Vec<(f64, f64)> = Vec::new();
    let mut usual = 120.0;
    let mut tracks: Vec<(String, bool, Vec<Item>)> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if let Some(own) = line.strip_prefix('<') {
            let w = words(own);
            let kind = w.first().copied().unwrap_or_default();
            // 块里的一条长消息，也占着时间。
            if kind.eq_ignore_ascii_case("x")
                && let Some(Some(s)) = take(&mut tracks)
            {
                s.event(&w[..w.len().min(2)]);
            }
            match kind {
                "TRACK" => tracks.push(Default::default()),
                "ITEM" => {
                    if let Some(t) = tracks.last_mut() {
                        t.2.push(Item::default());
                    }
                }
                "SOURCE" if inside(&stack, "ITEM") => {
                    let midi = w.get(1).is_some_and(|k| k.starts_with("MIDI"));
                    // 套在别的里面的（剪过的一段、倒放的），外面那层不算。
                    let nested = inside(&stack, "SOURCE");
                    if let Some(i) = tracks.last_mut().and_then(|t| t.2.last_mut()) {
                        if nested {
                            i.takes.pop();
                        }
                        i.takes.push(midi.then(Source::default));
                    }
                }
                _ => {}
            }
            stack.push(kind.to_owned());
            continue;
        }
        if line == ">" {
            stack.pop();
            continue;
        }
        let w = words(line);
        let Some(first) = w.first() else { continue };
        let block = stack.last().map(String::as_str).unwrap_or_default();
        match (block, *first) {
            ("REAPER_PROJECT", "TEMPO") => usual = num(&w, 1),
            ("TEMPOENVEX", "PT") => dots.push((num(&w, 1).max(0.0), num(&w, 2))),
            ("TRACK", "NAME") => {
                if let Some(t) = tracks.last_mut() {
                    t.0 = w.get(1).copied().unwrap_or_default().to_owned();
                }
            }
            ("TRACK", "MUTESOLO") => {
                if let Some(t) = tracks.last_mut() {
                    t.1 = num(&w, 1) != 0.0;
                }
            }
            ("ITEM", name) => {
                let Some(i) = tracks.last_mut().and_then(|t| t.2.last_mut()) else {
                    continue;
                };
                match name {
                    "POSITION" => i.at = num(&w, 1),
                    "LENGTH" => i.long = num(&w, 1),
                    "LOOP" => i.round = num(&w, 1) != 0.0,
                    "MUTE" => i.mute = num(&w, 1) != 0.0,
                    "TAKE" => {
                        if w.get(1) == Some(&"SEL") {
                            i.chosen = i.takes.len();
                        }
                    }
                    "SOFFS" if i.chosen == i.takes.len() || i.takes.is_empty() => {
                        i.from = num(&w, 1);
                    }
                    _ => {}
                }
            }
            ("SOURCE", "HASDATA") => {
                if let Some(Some(s)) = take(&mut tracks) {
                    s.beat = num(&w, 2);
                }
            }
            ("SOURCE", "E" | "e" | "Em" | "em") => {
                if let Some(Some(s)) = take(&mut tracks) {
                    s.event(&w);
                }
            }
            _ => {}
        }
    }
    if dots.is_empty() {
        dots.push((0.0, usual));
    }
    dots.sort_by(|a, b| a.0.total_cmp(&b.0));
    let clock = Clock::new(&dots);
    let mut d = Desk {
        pace: dots.iter().map(|p| (clock.beat(p.0), p.1)).collect(),
        ..Desk::default()
    };
    for (n, (name, mute, items)) in tracks.into_iter().enumerate() {
        if mute {
            continue;
        }
        let mut notes = Vec::new();
        let mut drums = false;
        for mut i in items {
            if i.mute || i.chosen >= i.takes.len() {
                continue;
            }
            let Some(s) = i.takes.swap_remove(i.chosen) else {
                d.sounds += 1;
                continue;
            };
            drums |= s.drum;
            let at = clock.beat(i.at);
            let clip = Clip {
                at,
                long: clock.beat(i.at + i.long) - at,
                from: clock.beat(i.at + i.from) - at,
                round: i.round.then_some((0.0, s.long)),
            };
            lay(&s.notes, &clip, &mut notes);
        }
        if notes.is_empty() {
            continue;
        }
        let name = if name.is_empty() {
            (n + 1).to_string()
        } else {
            name
        };
        d.add(name, drums.then_some(0), notes);
    }
    Some(d)
}

fn inside(stack: &[String], name: &str) -> bool {
    stack.iter().any(|s| s == name)
}

/// 正在写的那一份内容。
fn take(tracks: &mut [(String, bool, Vec<Item>)]) -> Option<&mut Option<Source>> {
    tracks.last_mut()?.2.last_mut()?.takes.last_mut()
}
