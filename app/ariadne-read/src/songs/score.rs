//! 乐谱：MusicXML，和各种乐谱共用的“一小节一小节的谱换成一条时间”。

use std::collections::HashMap;

use super::turns::{Bar, order};
use super::{MOST, Note, Tune};
use crate::office::old::xml_text;
use crate::office::xml::{El, Package, parse, truth};

/// 谱上的一个音，时间从小节开头数。
#[derive(Clone, Debug, Default)]
pub struct Bit {
    pub part: usize,
    pub at: f64,
    pub long: f64,
    pub key: i64,
    pub loud: u8,
    /// 接着前一个同样的音，不重新起音。
    pub tied: bool,
    /// 哪两个音能连：谱上看音高，吉他谱看弦。
    pub lane: i64,
    /// 第几段歌词、唱什么。
    pub words: Vec<(usize, String)>,
}

/// 一首曲子的谱。
#[derive(Default)]
pub struct Score {
    pub bars: Vec<Bar>,
    /// 每一小节几拍长、有哪些音。
    pub sizes: Vec<f64>,
    pub bits: Vec<Vec<Bit>>,
    /// 第几小节、小节里的第几拍、一分钟几拍。
    pub pace: Vec<(usize, f64, f64)>,
    /// 声部的名字和乐器；没有乐器的是鼓。
    pub parts: Vec<(String, Option<u8>)>,
}

/// 装饰音占多少拍。
const TINY: f64 = 0.12;

/// 平常多响。
pub const PLAIN: u8 = 80;

/// 记号写的强弱。
pub fn loudness(mark: &str) -> Option<u8> {
    Some(match mark.to_ascii_lowercase().as_str() {
        "pppp" | "ppp" => 24,
        "pp" => 36,
        "p" => 50,
        "mp" => 64,
        "mf" => PLAIN,
        "f" => 96,
        "ff" => 112,
        "fff" | "ffff" => 124,
        "sf" | "sfz" | "fz" | "sffz" => 112,
        _ => return None,
    })
}

impl Score {
    /// 第几小节，没有的补上。
    pub fn reach(&mut self, bar: usize) {
        while self.bars.len() <= bar {
            self.bars.push(Bar::default());
            self.sizes.push(0.0);
            self.bits.push(Vec::new());
        }
    }

    /// 装饰音放在正音前面一点点。
    pub fn ornaments(&mut self, bar: usize, keys: &mut Vec<Bit>, at: f64) {
        let n = keys.len();
        for (i, mut b) in keys.drain(..).enumerate() {
            b.at = at - TINY * (n - i) as f64;
            b.long = TINY;
            // 后面接着的音不会连到它上面。
            b.lane = -1000 - b.lane;
            self.bits[bar].push(b);
        }
    }

    /// 照反复展开，排成一条时间。
    pub fn play(&self) -> Tune {
        let mut voices: Vec<Vec<Note>> = vec![Vec::new(); self.parts.len()];
        // 每个声部的每条“线”上最后一个音。
        let mut held: HashMap<(usize, i64), usize> = HashMap::new();
        let mut tune = Tune::default();
        let mut pace = self.pace.clone();
        pace.sort_by(|a, b| {
            (a.0, a.1)
                .partial_cmp(&(b.0, b.1))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let (mut now, mut speed) = (0.0, 0.0);
        let mut count = 0;
        // 几个声部唱同样的词，只写一份。
        let sings = self.singer();
        for (i, pass) in order(&self.bars) {
            let start = pace
                .iter()
                .take_while(|p| p.0 < i || p.0 == i && p.1 <= 0.0);
            let start = start.last().map_or(120.0, |p| p.2);
            if start != speed {
                tune.pace.push((now, start));
                speed = start;
            }
            for p in pace.iter().filter(|p| p.0 == i && p.1 > 0.0) {
                tune.pace.push((now + p.1, p.2));
                speed = p.2;
            }
            for b in &self.bits[i] {
                let at = (now + b.at).max(0.0);
                let Some(notes) = voices.get_mut(b.part) else {
                    continue;
                };
                let last = held.get(&(b.part, b.lane)).copied();
                if let Some(n) = last.filter(|_| b.tied).and_then(|k| notes.get_mut(k))
                    && (n.at + n.long - at).abs() < 0.02
                {
                    n.long = at + b.long - n.at;
                    continue;
                }
                count += 1;
                if count > MOST {
                    break;
                }
                let word = b.words.iter().find(|w| w.0 == pass).or(b.words.first());
                held.insert((b.part, b.lane), notes.len());
                notes.push(Note {
                    at,
                    long: b.long,
                    key: b.key,
                    loud: b.loud,
                    word: word
                        .filter(|_| sings == Some(b.part))
                        .map(|w| w.1.clone())
                        .unwrap_or_default(),
                });
            }
            now += self.sizes[i];
        }
        for (notes, (name, tone)) in voices.into_iter().zip(&self.parts) {
            let mut notes = notes;
            notes.retain(|n| n.long > 0.0 && n.long.is_finite() && n.at.is_finite());
            notes.sort_by(|a, b| a.at.total_cmp(&b.at));
            tune.voices.push((name.clone(), notes));
            tune.tools.push(*tone);
        }
        tune.long = now;
        tune
    }

    /// 字最多的那个声部。
    fn singer(&self) -> Option<usize> {
        let mut counts = vec![0usize; self.parts.len()];
        for b in self.bits.iter().flatten().filter(|b| !b.words.is_empty()) {
            if let Some(n) = counts.get_mut(b.part) {
                *n += 1;
            }
        }
        let most = counts.iter().copied().max().filter(|m| *m > 0)?;
        counts.iter().position(|n| *n == most)
    }
}

/// 一个音节后面要不要空一格：用字母写的，一个词完了才空。
pub fn syllable(text: &str, ends: bool) -> String {
    let text = text.trim();
    let letters = text
        .chars()
        .next_back()
        .is_some_and(|c| (c as u32) < 0x2E80);
    match ends && letters {
        true => format!("{text} "),
        false => text.to_owned(),
    }
}

/// 开头像不像 MusicXML。
pub fn is_music_xml(b: &[u8]) -> bool {
    let head = &b[..b.len().min(4096)];
    let has = |w: &[u8]| memchr::memmem::find(head, w).is_some();
    has(b"<score-partwise") || has(b"<score-timewise")
}

pub fn music_xml(b: &[u8]) -> Option<Score> {
    let x = if b.starts_with(b"PK") {
        let p = Package::open(b.to_vec())?;
        let list = p
            .read("META-INF/container.xml")
            .and_then(|c| parse(&xml_text(&c)));
        let named = list.as_ref().and_then(|l| {
            let f = l.down("rootfiles/rootfile")?.at("full-path")?;
            p.read(f)
        });
        // 没有写清楚的，找第一份谱。
        let any = || {
            let n = p.names().find(|n| {
                (n.ends_with(".xml") || n.ends_with(".musicxml")) && !n.starts_with("META-INF")
            })?;
            p.read(n)
        };
        parse(&xml_text(&named.or_else(any)?))?
    } else {
        parse(&xml_text(b))?
    };
    let mut parts: Vec<(&str, Vec<&El>)> = Vec::new();
    if x.is("score-partwise") {
        for p in x.all("part") {
            parts.push((p.at("id").unwrap_or(""), p.all("measure").collect()));
        }
    } else if x.is("score-timewise") {
        for m in x.all("measure") {
            for (i, p) in m.all("part").enumerate() {
                if parts.len() <= i {
                    parts.push((p.at("id").unwrap_or(""), Vec::new()));
                }
                parts[i].1.push(p);
            }
        }
    } else {
        return None;
    }
    let mut s = Score::default();
    for (id, bars) in parts {
        let about = x
            .kid("part-list")
            .and_then(|l| l.all("score-part").find(|p| p.at("id") == Some(id)));
        Reader::new(&mut s, about).part(&bars);
    }
    Some(s)
}

fn value(e: &El, name: &str) -> Option<f64> {
    e.kid(name)?.words().trim().parse().ok()
}

fn chosen(e: &El, name: &str) -> bool {
    e.at(name).is_some_and(|v| !v.is_empty() && v != "no")
}

struct Reader<'a, 's> {
    s: &'s mut Score,
    name: String,
    tone: Option<u8>,
    /// 打击乐的每一件是哪个键。
    drums: HashMap<&'a str, i64>,
    /// 这个声部的每一行谱在成品里是第几个。
    staves: HashMap<i64, usize>,
    /// 一拍分几份、移调、多响。
    beat: f64,
    shift: i64,
    loud: u8,
    /// 正在走的反复线（“一、二房子”）。
    house: Vec<usize>,
    /// “与前几小节相同”。
    same: Option<usize>,
}

impl<'a, 's> Reader<'a, 's> {
    fn new(s: &'s mut Score, about: Option<&'a El>) -> Self {
        let mut drums = HashMap::new();
        let (mut tone, mut channel) = (None, 0.0);
        for m in about.iter().flat_map(|a| a.all("midi-instrument")) {
            if let Some(k) = value(m, "midi-unpitched") {
                drums.insert(m.at("id").unwrap_or(""), k.clamp(1.0, 128.0) as i64 - 1);
            }
            tone = tone.or(value(m, "midi-program").map(|p| (p - 1.0).clamp(0.0, 127.0) as u8));
            channel = value(m, "midi-channel").unwrap_or(channel);
        }
        let sound = about.and_then(|a| a.kid("score-instrument")?.kid("instrument-sound"));
        let sound = sound.map(|k| k.words()).unwrap_or_default();
        let name = about.and_then(|a| a.kid("part-name")).map(|k| k.words());
        let name = name.unwrap_or_default().trim().to_owned();
        let usual = tone.or_else(|| family(&sound)).unwrap_or(0);
        Self {
            s,
            name,
            tone: (channel != 10.0).then_some(usual),
            drums,
            staves: HashMap::new(),
            beat: 1.0,
            shift: 0,
            loud: PLAIN,
            house: Vec::new(),
            same: None,
        }
    }

    fn stave(&mut self, e: &El) -> usize {
        let n = value(e, "staff").unwrap_or(1.0) as i64;
        *self.staves.entry(n).or_insert_with(|| {
            self.s.parts.push((self.name.clone(), self.tone));
            self.s.parts.len() - 1
        })
    }

    fn part(&mut self, bars: &[&'a El]) {
        for (i, m) in bars.iter().enumerate().take(20_000) {
            self.s.reach(i);
            self.bar(i, m);
        }
    }

    fn bar(&mut self, i: usize, m: &'a El) {
        let (mut at, mut from, mut end) = (0.0f64, 0.0, 0.0f64);
        let mut small: Vec<Bit> = Vec::new();
        let before = self.s.bits[i].len();
        for e in &m.kids {
            let long = value(e, "duration").unwrap_or(0.0) / self.beat;
            match &*e.name {
                "attributes" => self.attributes(e),
                "backup" => at = (at - long).max(0.0),
                "forward" => at += long,
                "direction" => {
                    let off = value(e, "offset").unwrap_or(0.0) / self.beat;
                    self.direction(i, at + off, e);
                }
                "sound" => self.sound(i, at, e),
                "barline" => self.line(i, e),
                "note" => {
                    let part = self.stave(e);
                    let chord = e.kid("chord").is_some();
                    let grace = e.kid("grace").is_some();
                    let start = if chord { from } else { at };
                    if let Some(b) = self.note(e, part, start, long) {
                        if grace {
                            small.push(b);
                        } else {
                            if !chord {
                                self.s.ornaments(i, &mut small, start);
                            }
                            self.s.bits[i].push(b);
                        }
                    }
                    if !chord && !grace {
                        from = at;
                        at += long;
                    }
                }
                _ => {}
            }
            end = end.max(at);
        }
        self.s.ornaments(i, &mut small, at);
        if let Some(n) = self.same.filter(|n| *n > 0 && *n <= i)
            && self.s.bits[i].len() == before
        {
            let mine: Vec<usize> = self.staves.values().copied().collect();
            let old = self.s.bits[i - n].iter();
            let old: Vec<Bit> = old.filter(|b| mine.contains(&b.part)).cloned().collect();
            self.s.bits[i].extend(old);
        }
        self.s.sizes[i] = self.s.sizes[i].max(end);
    }

    fn attributes(&mut self, e: &El) {
        if let Some(d) = value(e, "divisions").filter(|d| *d > 0.0) {
            self.beat = d;
        }
        if let Some(t) = e.kid("transpose") {
            let steps = value(t, "chromatic").unwrap_or(0.0);
            let octaves = value(t, "octave-change").unwrap_or(0.0);
            self.shift = (steps + octaves * 12.0).clamp(-120.0, 120.0) as i64;
        }
        if let Some(r) = e.down("measure-style/measure-repeat") {
            let n = r.words().trim().parse().unwrap_or(1);
            self.same = (r.at("type") != Some("stop")).then_some(n);
        }
    }

    fn note(&self, e: &El, part: usize, at: f64, long: f64) -> Option<Bit> {
        if e.kid("rest").is_some() || e.kid("cue").is_some() {
            return None;
        }
        let place = |p: &El, step: &str, octave: &str| {
            let step = match p.kid(step)?.words().trim() {
                "C" => 0,
                "D" => 2,
                "E" => 4,
                "F" => 5,
                "G" => 7,
                "A" => 9,
                "B" => 11,
                _ => return None,
            };
            Some(step + 12 * (value(p, octave)?.clamp(-2.0, 12.0) as i64 + 1))
        };
        let key = match (e.kid("pitch"), e.kid("unpitched")) {
            (Some(p), _) => {
                let alter = value(p, "alter").unwrap_or(0.0).round().clamp(-12.0, 12.0) as i64;
                place(p, "step", "octave")? + alter + self.shift
            }
            (None, u) => {
                let id = e.kid("instrument").and_then(|i| i.at("id"));
                let own = id.and_then(|i| self.drums.get(i).copied());
                own.or_else(|| place(u?, "display-step", "display-octave"))?
            }
        };
        let words = e.all("lyric").enumerate().filter_map(|(n, l)| {
            let text: String = l.all("text").map(|t| t.words()).collect();
            let ends = l
                .kid("syllabic")
                .is_none_or(|k| matches!(k.words().trim(), "single" | "end"));
            let number = l.at("number").and_then(|n| n.parse().ok());
            (!text.trim().is_empty()).then(|| (number.unwrap_or(n + 1), syllable(&text, ends)))
        });
        let loud = e.num("dynamics").map(|d| (d * 0.9).clamp(1.0, 127.0) as u8);
        let tied = e.all("tie").any(|t| t.at("type") == Some("stop"));
        Some(Bit {
            part,
            at,
            long,
            key,
            loud: loud.unwrap_or(self.loud),
            tied,
            lane: key,
            words: words.collect(),
        })
    }

    fn direction(&mut self, i: usize, at: f64, e: &'a El) {
        let mut said = String::new();
        let mut tempo = None;
        for k in e.all("direction-type").flat_map(|t| &t.kids) {
            match &*k.name {
                "segno" => self.s.bars[i].segno = true,
                "coda" => {
                    // 写在小节后半的是“从这里跳走”，写在开头的是跳到的地方。
                    match at > 0.0 && at + 1e-6 >= self.s.sizes[i] {
                        true => self.s.bars[i].to_coda = true,
                        false => self.s.bars[i].coda = true,
                    }
                }
                "words" => said.push_str(&k.words()),
                "dynamics" => {
                    let mark = k.kids.first().and_then(|m| loudness(&m.name));
                    self.loud = mark.unwrap_or(self.loud);
                }
                "metronome" => tempo = metronome(k),
                _ => {}
            }
        }
        if let Some(s) = e.kid("sound") {
            tempo = s.num("tempo").or(tempo);
            self.sound(i, at, s);
        } else {
            self.instruction(i, &said);
        }
        if let Some(t) = tempo.filter(|t| *t > 0.0) {
            self.s.pace.push((i, at, t));
        }
    }

    /// 只写成字的“从头反复”这些。
    fn instruction(&mut self, i: usize, said: &str) {
        let said: String = said.split_whitespace().collect::<String>().to_lowercase();
        let b = &mut self.s.bars[i];
        if said.starts_with("d.c.") || said.starts_with("dacapo") {
            b.from_top = true;
        } else if said.starts_with("d.s.") || said.starts_with("dalsegno") {
            b.from_segno = true;
        } else if said.starts_with("tocoda") {
            b.to_coda = true;
        } else if said == "fine" {
            b.fine = true;
        }
    }

    fn sound(&mut self, i: usize, at: f64, e: &El) {
        if let Some(d) = e.num("dynamics") {
            self.loud = (d * 0.9).clamp(1.0, 127.0) as u8;
        }
        if e.name.as_ref() == "sound"
            && let Some(t) = e.num("tempo").filter(|t| *t > 0.0)
        {
            self.s.pace.push((i, at, t));
        }
        let b = &mut self.s.bars[i];
        b.from_top |= chosen(e, "dacapo");
        b.from_segno |= chosen(e, "dalsegno");
        b.segno |= chosen(e, "segno");
        b.coda |= chosen(e, "coda");
        b.to_coda |= chosen(e, "tocoda");
        b.fine |= chosen(e, "fine");
        b.start |= e.at("forward-repeat").is_some_and(truth);
    }

    fn line(&mut self, i: usize, e: &El) {
        self.sound(i, 0.0, e);
        let ending = e.kid("ending");
        let kind = ending.and_then(|k| k.at("type")).unwrap_or("");
        if kind == "start" {
            let list = ending.and_then(|k| k.at("number")).unwrap_or("1");
            self.house = list
                .split(|c: char| !c.is_ascii_digit())
                .filter_map(|n| n.parse().ok())
                .collect();
        }
        if !self.house.is_empty() {
            self.s.bars[i].endings = self.house.clone();
        }
        if matches!(kind, "stop" | "discontinue") {
            self.house.clear();
        }
        let b = &mut self.s.bars[i];
        match e.kid("repeat") {
            Some(r) if r.at("direction") == Some("backward") => {
                let n = r.num("times").unwrap_or(2.0).clamp(1.0, 100.0);
                b.times = b.times.max(n as usize);
            }
            Some(_) => b.start = true,
            None => {}
        }
    }
}

/// `♩. = 96`，换成一分钟几个四分音符。
fn metronome(e: &El) -> Option<f64> {
    let unit = match e.kid("beat-unit")?.words().trim() {
        "whole" => 4.0,
        "half" => 2.0,
        "quarter" => 1.0,
        "eighth" => 0.5,
        "16th" => 0.25,
        _ => return None,
    };
    let dots = e.all("beat-unit-dot").count().min(4) as i32;
    let unit = unit * (2.0 - 0.5f64.powi(dots));
    let count = e.kid("per-minute")?.words();
    let count = count.trim_start_matches(|c: char| !c.is_ascii_digit());
    let to = count.find(|c: char| !c.is_ascii_digit() && c != '.');
    let n: f64 = count[..to.unwrap_or(count.len())].parse().ok()?;
    Some(n * unit)
}

/// MusicXML 的乐器名字，换成通用 MIDI 里相近的一种。
fn family(sound: &str) -> Option<u8> {
    const FAMILIES: [(&str, u8); 24] = [
        ("keyboard.harpsichord", 6),
        ("keyboard.celesta", 8),
        ("keyboard.organ", 19),
        ("keyboard", 0),
        ("pluck.guitar", 24),
        ("pluck.bass", 32),
        ("pluck.harp", 46),
        ("pluck", 24),
        ("strings.violin", 40),
        ("strings.viola", 41),
        ("strings.cello", 42),
        ("strings.contrabass", 43),
        ("strings", 48),
        ("brass.trumpet", 56),
        ("brass.trombone", 57),
        ("brass.tuba", 58),
        ("brass.french-horn", 60),
        ("brass", 61),
        ("wind.reed.saxophone", 65),
        ("wind.reed.clarinet", 71),
        ("wind.reed.oboe", 68),
        ("wind.reed.bassoon", 70),
        ("wind.flutes", 73),
        ("voice", 53),
    ];
    let hit = FAMILIES.iter().find(|f| sound.starts_with(f.0));
    hit.map(|f| f.1)
}
