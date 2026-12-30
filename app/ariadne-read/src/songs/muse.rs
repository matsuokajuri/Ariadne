//! MuseScore 的乐谱（`.mscz`、`.mscx`）。第三版起一个声部一个 `voice`，时值接着时值；
//! 第二版没有这一层，换位置时写一个 `tick`。

use std::collections::{HashMap, HashSet};

use super::score::{Bit, Score, loudness, syllable};
use crate::office::xml::{El, Package, parse};

/// 是不是压缩过的谱。
pub fn read(b: &[u8]) -> Option<Score> {
    let own = if b.starts_with(b"PK") {
        let p = Package::open(b.to_vec())?;
        let n = p
            .names()
            .find(|n| n.ends_with(".mscx") && !n.contains('/'))?;
        p.read(n)?
    } else {
        let head = &b[..b.len().min(1024)];
        memchr::memmem::find(head, b"<museScore")?;
        b.to_vec()
    };
    let x = parse(&crate::mail::plain_text(&own))?;
    if !x.is("museScore") {
        return None;
    }
    // 第一版没有 `Score` 这一层。
    let own = x.kid("Score").unwrap_or(&x);
    let mut r = Reader {
        s: Score::default(),
        division: value(own, "Division").filter(|d| *d > 0.0).unwrap_or(480.0),
        starts: Vec::new(),
        size: 4.0,
        loud: super::score::PLAIN,
        ties: HashSet::new(),
        ratios: HashMap::new(),
        houses: HashMap::new(),
    };
    let mut parts = Vec::new();
    for p in own.all("Part") {
        let tool = p.kid("Instrument");
        let name = p.kid("trackName").map(|n| n.words());
        let name = name.filter(|n| !n.trim().is_empty());
        let name = name.or_else(|| Some(tool?.kid("longName")?.words()));
        let drums = tool.and_then(|t| value(t, "useDrumset")) == Some(1.0);
        let tone = tool
            .and_then(|t| t.kid("Channel")?.kid("program")?.at("value"))
            .and_then(|v| v.parse::<u8>().ok())
            .unwrap_or(0);
        for s in p.all("Staff") {
            let id = s.at("id").and_then(|i| i.parse().ok());
            let id: usize = id.unwrap_or(parts.len() + 1);
            // 和另一行是同一份内容（五线谱下面配的六线谱），只放一遍。
            let twice = s.kid("linkedTo").is_some();
            let name = name.clone().unwrap_or_default();
            let tone = (!drums).then_some(tone.min(127));
            parts.push((id, twice, (name.trim().to_owned(), tone)));
        }
    }
    for (n, staff) in own.all("Staff").enumerate() {
        let id = staff.at("id").and_then(|i| i.parse().ok()).unwrap_or(n + 1);
        let about = parts.iter().find(|p| p.0 == id);
        if about.is_some_and(|p| p.1) {
            continue;
        }
        let about = about.map(|p| p.2.clone());
        r.s.parts.push(about.unwrap_or((String::new(), Some(0))));
        r.staff(staff);
    }
    Some(r.s)
}

fn value(e: &El, name: &str) -> Option<f64> {
    e.kid(name)?.words().trim().parse().ok()
}

/// `3/4`，换成几拍。
fn fraction(s: &str) -> Option<f64> {
    let (a, b) = s.trim().split_once('/')?;
    let (a, b): (f64, f64) = (a.parse().ok()?, b.parse().ok()?);
    (b > 0.0).then_some(a / b * 4.0)
}

struct Reader {
    s: Score,
    division: f64,
    /// 每一小节从第几拍开始。
    starts: Vec<f64>,
    /// 现在一小节几拍。
    size: f64,
    loud: u8,
    /// 第二版：连音线、连音、几房子，都用编号指。
    ties: HashSet<String>,
    ratios: HashMap<String, f64>,
    houses: HashMap<String, Vec<usize>>,
}

impl Reader {
    fn staff(&mut self, staff: &El) {
        self.size = 4.0;
        self.loud = super::score::PLAIN;
        self.ties.clear();
        self.ratios.clear();
        self.houses.clear();
        let mut now = 0.0;
        for (i, m) in staff.all("Measure").enumerate().take(20_000) {
            self.s.reach(i);
            let first = self.starts.len() <= i;
            if first {
                self.starts.push(now);
            }
            self.bar(i, m, first);
            now += self.s.sizes[i];
        }
    }

    /// 一小节多长，照 `first`（最上面那一行）的。
    fn bar(&mut self, i: usize, m: &El, first: bool) {
        let part = self.s.parts.len() - 1;
        // 拍号先看，它管着“一整小节”有多长。
        let voices: Vec<&El> = m.all("voice").collect();
        let within = voices.iter().flat_map(|v| &v.kids).chain(&m.kids);
        for t in within.filter(|k| k.is("TimeSig")) {
            if let (Some(n), Some(d)) = (value(t, "sigN"), value(t, "sigD").filter(|d| *d > 0.0)) {
                self.size = (n / d * 4.0).clamp(0.25, 64.0);
            }
        }
        if first {
            self.s.sizes[i] = m.at("len").and_then(fraction).unwrap_or(self.size);
        }
        let size = self.s.sizes[i];
        if m.kid("startRepeat").is_some() {
            self.s.bars[i].start = true;
        }
        if let Some(n) = value(m, "endRepeat") {
            let b = &mut self.s.bars[i];
            b.times = b.times.max(n.clamp(1.0, 100.0) as usize);
        }
        let before = self.s.bits[i].len();
        let mut same = false;
        if voices.is_empty() {
            same |= self.voice(i, m, part, size);
        }
        for v in voices {
            same |= self.voice(i, v, part, size);
        }
        for h in self.houses.values() {
            if self.s.bars[i].endings.is_empty() {
                self.s.bars[i].endings.clone_from(h);
            }
        }
        // “与前一小节相同”。
        if same && i > 0 && self.s.bits[i].len() == before {
            let old = self.s.bits[i - 1].iter().filter(|b| b.part == part);
            let old: Vec<Bit> = old.cloned().collect();
            self.s.bits[i].extend(old);
        }
    }

    /// 一条线上的音；是不是写着“与前面相同”。
    fn voice(&mut self, i: usize, v: &El, part: usize, size: f64) -> bool {
        let mut at = 0.0;
        let mut same = false;
        let mut small: Vec<Bit> = Vec::new();
        let mut ratio = vec![1.0];
        for e in &v.kids {
            match &*e.name {
                "tick" => {
                    if let Ok(t) = e.words().trim().parse::<f64>() {
                        at = t / self.division - self.starts[i];
                    }
                }
                "location" => {
                    at += e
                        .kid("fractions")
                        .and_then(|f| fraction(&f.words()))
                        .unwrap_or(0.0);
                }
                "Tuplet" => {
                    let normal = value(e, "normalNotes").unwrap_or(2.0);
                    let own = normal / value(e, "actualNotes").unwrap_or(3.0).max(1.0);
                    match e.at("id") {
                        Some(id) => {
                            let up = e.kid("Tuplet").map(|t| t.words());
                            let up = up.and_then(|u| self.ratios.get(u.trim())).unwrap_or(&1.0);
                            self.ratios.insert(id.to_owned(), own * up);
                        }
                        None => ratio.push(own * ratio.last().unwrap_or(&1.0)),
                    }
                }
                "endTuplet" => {
                    if ratio.len() > 1 {
                        ratio.pop();
                    }
                }
                "Chord" | "Rest" => {
                    let own = e.kid("Tuplet").map(|t| t.words());
                    let own = own.and_then(|u| self.ratios.get(u.trim()).copied());
                    let k = own.or(ratio.last().copied()).unwrap_or(1.0);
                    let long = length(e, size) * k;
                    if e.is("Rest") {
                        at += long;
                        continue;
                    }
                    let grace = e.kids.iter().any(|k| {
                        let n = &*k.name;
                        n.starts_with("grace") || matches!(n, "acciaccatura" | "appoggiatura")
                    });
                    let bits = self.chord(e, part, at, long);
                    if grace {
                        small.extend(bits);
                        continue;
                    }
                    self.s.ornaments(i, &mut small, at);
                    self.s.bits[i].extend(bits);
                    at += long;
                }
                "RepeatMeasure" | "MeasureRepeat" => {
                    same = true;
                    at += size;
                }
                "Dynamic" => {
                    let mark = e.kid("subtype").and_then(|m| loudness(m.words().trim()));
                    let own = value(e, "velocity").filter(|v| *v > 0.0);
                    let own = own.map(|v| v.min(127.0) as u8);
                    self.loud = own.or(mark).unwrap_or(self.loud);
                }
                "Tempo" => {
                    if let Some(t) = value(e, "tempo").filter(|t| *t > 0.0) {
                        self.s.pace.push((i, at.max(0.0), t * 60.0));
                    }
                }
                "Marker" => {
                    let mark = e.kid("label").or_else(|| e.kid("subtype"));
                    let b = &mut self.s.bars[i];
                    match mark.map(|l| l.words()).unwrap_or_default().trim() {
                        "segno" | "varsegno" => b.segno = true,
                        "codab" | "varcoda" => b.coda = true,
                        "coda" | "tocodasym" => b.to_coda = true,
                        "fine" => b.fine = true,
                        _ => {}
                    }
                }
                "Jump" => {
                    let to = e.kid("jumpTo").map(|t| t.words()).unwrap_or_default();
                    let b = &mut self.s.bars[i];
                    match to.trim() {
                        "start" => b.from_top = true,
                        _ => b.from_segno = true,
                    }
                }
                "Spanner" if e.at("type") == Some("Volta") => {
                    if let (Some(h), Some(n)) = (e.kid("Volta"), e.kid("next")) {
                        let bars = n.kid("location").and_then(|l| value(l, "measures"));
                        for k in 0..bars.unwrap_or(1.0).clamp(1.0, 64.0) as usize {
                            self.s.reach(i + k);
                            self.s.bars[i + k].endings = passes(h);
                        }
                    }
                }
                "Volta" => {
                    if let Some(id) = e.at("id") {
                        self.houses.insert(id.to_owned(), passes(e));
                    }
                }
                "endSpanner" => {
                    let Some(own) = e.at("id").and_then(|id| self.houses.remove(id)) else {
                        continue;
                    };
                    // 写在小节后面的，这一小节还在房子里。
                    if at > 1e-6 {
                        self.s.bars[i].endings = own;
                    }
                }
                _ => {}
            }
        }
        self.s.ornaments(i, &mut small, at);
        same
    }

    fn chord(&mut self, e: &El, part: usize, at: f64, long: f64) -> Vec<Bit> {
        let words = e.all("Lyrics").filter_map(|l| {
            let text = l.kid("text")?.words();
            let ends = l
                .kid("syllabic")
                .is_none_or(|k| matches!(k.words().trim(), "single" | "end"));
            let which = value(l, "no").unwrap_or(0.0) as usize + 1;
            (!text.trim().is_empty()).then(|| (which, syllable(&text, ends)))
        });
        let mut words: Vec<_> = words.collect();
        let mut out = Vec::new();
        for n in e.all("Note") {
            let Some(key) = value(n, "pitch") else {
                continue;
            };
            let back = n
                .all("Spanner")
                .any(|s| s.at("type") == Some("Tie") && s.kid("prev").is_some());
            let ends = n.all("endSpanner").filter_map(|s| s.at("id"));
            let tied = back || ends.into_iter().any(|id| self.ties.remove(id));
            for t in n.all("Tie") {
                self.ties.extend(t.at("id").map(str::to_owned));
            }
            if value(n, "play") == Some(0.0) {
                continue;
            }
            out.push(Bit {
                part,
                at,
                long,
                key: key as i64,
                loud: self.loud,
                tied,
                lane: key as i64,
                words: std::mem::take(&mut words),
            });
        }
        out
    }
}

/// 几房子：`1, 2`。
fn passes(e: &El) -> Vec<usize> {
    let own = e.kid("endings").map(|k| k.words()).unwrap_or_default();
    let own = own.split(|c: char| !c.is_ascii_digit());
    let own: Vec<usize> = own.filter_map(|n| n.parse().ok()).collect();
    if own.is_empty() { vec![1] } else { own }
}

/// 一个音或者休止几拍，不算连音。
fn length(e: &El, size: f64) -> f64 {
    let kind = e.kid("durationType").map(|k| k.words()).unwrap_or_default();
    let own = match kind.trim() {
        "measure" => {
            let own = e.kid("duration").and_then(|d| {
                let words = d.words();
                let z = d.at("z").zip(d.at("n"));
                fraction(&words).or_else(|| fraction(&format!("{}/{}", z?.0, z?.1)))
            });
            return own.unwrap_or(size);
        }
        "longa" => 16.0,
        "breve" => 8.0,
        "whole" => 4.0,
        "half" => 2.0,
        "quarter" => 1.0,
        "eighth" => 0.5,
        "16th" => 0.25,
        "32nd" => 0.125,
        "64th" => 0.0625,
        "128th" => 0.03125,
        "256th" => 0.015625,
        "512th" => 0.0078125,
        "1024th" => 0.00390625,
        _ => 0.0,
    };
    let dots = value(e, "dots").unwrap_or(0.0).clamp(0.0, 4.0) as i32;
    own * (2.0 - 0.5f64.powi(dots))
}
