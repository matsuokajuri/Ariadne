//! ABC 记谱：用字母写的谱，民谣多用这个。一个文件里可以有很多首，挨着放。

use std::collections::{HashMap, HashSet};

use super::score::{Bit, PLAIN, Score, loudness, syllable};
use super::{Note, Tune};
use crate::mail::plain_text;

/// `X:1` 开头、后面有 `K:` 的才算。
pub fn is_abc(b: &[u8]) -> bool {
    let head = &b[..b.len().min(65_536)];
    let mut number = false;
    for l in head.split(|c| *c == b'\n').map(<[u8]>::trim_ascii) {
        let l = l.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(l);
        if l.is_empty() || l.starts_with(b"%") {
            continue;
        }
        match l {
            [b'X', b':', rest @ ..] => {
                number = rest.trim_ascii().first().is_some_and(u8::is_ascii_digit);
            }
            [b'K', b':', ..] if number => return true,
            // 前面可以有别的说明，但不能有别的东西。
            [c, b':', ..] if c.is_ascii_alphabetic() => {}
            _ if number => {}
            _ => return false,
        }
    }
    false
}

pub fn read(b: &[u8]) -> Option<Tune> {
    if !is_abc(b) {
        return None;
    }
    let text = plain_text(b);
    let mut all = Tune::default();
    let mut names: Vec<String> = Vec::new();
    let mut songs: Vec<Vec<&str>> = Vec::new();
    for l in text.lines() {
        if l.trim_start().starts_with("X:") {
            songs.push(Vec::new());
        }
        // 空行是一首的结尾，下一首从 X: 开始。
        if let Some(s) = songs.last_mut() {
            s.push(l);
        }
    }
    for lines in songs.iter().take(2000) {
        let mut tune = Song::default();
        let end = lines.iter().skip(1).position(|l| l.trim().is_empty());
        for l in &lines[..end.map_or(lines.len(), |e| e + 1)] {
            tune.line(l);
        }
        let t = tune.score.play();
        if t.voices.iter().all(|v| v.1.is_empty()) {
            continue;
        }
        let from = all.long;
        all.pace.extend(t.pace.iter().map(|p| (p.0 + from, p.1)));
        for (i, ((name, notes), tool)) in t.voices.into_iter().zip(t.tools).enumerate() {
            if all.voices.len() <= i {
                all.voices.push((String::new(), Vec::new()));
                all.tools.push(tool);
                names.push(name);
            }
            let notes = notes.into_iter().map(|n| Note {
                at: n.at + from,
                ..n
            });
            all.voices[i].1.extend(notes);
        }
        // 两首之间停两拍。
        all.long = from + t.long + 2.0;
    }
    // 只有一首的，声部叫什么照写；好几首的，各首的叫法不一样。
    if songs.len() == 1 {
        for (v, n) in all.voices.iter_mut().zip(names) {
            v.0 = n;
        }
    }
    Some(all)
}

/// 正在写的一个声部。
struct Voice {
    part: usize,
    bar: usize,
    /// 小节里走到第几拍。
    at: f64,
    /// 这一小节里临时升降的。
    changed: HashMap<u8, i64>,
    /// 等着连到下一个音的键。
    ties: HashSet<i64>,
    /// 上一个音（或者和弦）在这一小节里的哪几个、有多长。
    last: (Vec<usize>, f64),
    /// 附点节奏给下一个音的倍数。
    next: f64,
    /// 连音：还有几个、每个乘多少。
    group: (usize, f64),
    small: Vec<Bit>,
    loud: u8,
    shift: i64,
    house: Vec<usize>,
    /// 最近一行音，给歌词对位；空的是小节线。
    sung: Vec<Option<(usize, usize)>>,
    verse: usize,
}

struct Song {
    score: Score,
    voices: Vec<(String, Voice)>,
    now: usize,
    /// 每个字母平常升降多少。
    signs: HashMap<u8, i64>,
    /// 一个单位音长是几拍；没写的看拍号。
    unit: Option<f64>,
    meter: f64,
    tone: Option<u8>,
    body: bool,
    shift: i64,
}

impl Default for Song {
    fn default() -> Self {
        Self {
            score: Score::default(),
            voices: Vec::new(),
            now: 0,
            signs: HashMap::new(),
            unit: None,
            meter: 4.0,
            tone: Some(0),
            body: false,
            shift: 0,
        }
    }
}

fn fraction(s: &str) -> Option<f64> {
    let (a, b) = s.trim().split_once('/')?;
    // `(2+3)/8`、`2+3/8`。
    let a: f64 = a
        .trim_matches(['(', ')', ' '])
        .split('+')
        .map(|n| n.trim().parse::<f64>().unwrap_or(0.0))
        .sum();
    let b: f64 = b.trim().parse().ok()?;
    (a > 0.0 && b > 0.0).then_some(a / b)
}

/// 调号：每个字母升降多少，和写在后面的移调。
fn signature(s: &str) -> (HashMap<u8, i64>, i64) {
    let mut out = HashMap::new();
    let mut words = s.split_whitespace();
    let first = words.next().unwrap_or("C");
    let mut rest: Vec<&str> = words.collect();
    let mut shift = 0;
    for w in &rest {
        let n = |k: &str| w.strip_prefix(k)?.parse::<i64>().ok();
        shift += n("transpose=").unwrap_or(0) + n("octave=").unwrap_or(0) * 12;
    }
    let b = first.as_bytes();
    if matches!(first, "HP" | "Hp") {
        return (HashMap::from([(b'F', 1), (b'C', 1)]), shift);
    }
    let Some(root) = b.first().filter(|c| (b'A'..=b'G').contains(*c)) else {
        return (out, shift);
    };
    let (mark, mut mode) = match b.get(1) {
        Some(b'#') => (7, &first[2..]),
        Some(b'b') => (-7, &first[2..]),
        _ => (0, first.get(1..).unwrap_or("")),
    };
    if mode.is_empty()
        && let Some(w) = rest
            .first()
            .filter(|w| !w.contains('=') && !w.starts_with(['^', '_']))
    {
        mode = w;
        rest.remove(0);
    }
    // 五度圈上的位置。
    let place = match root {
        b'C' => 0,
        b'G' => 1,
        b'D' => 2,
        b'A' => 3,
        b'E' => 4,
        b'B' => 5,
        _ => -1,
    };
    let mode = mode.to_ascii_lowercase();
    let turn = match mode.get(..3).unwrap_or(&mode) {
        "m" | "min" | "aeo" => -3,
        "mix" => -1,
        "dor" => -2,
        "phr" => -4,
        "lyd" => 1,
        "loc" => -5,
        _ => 0,
    };
    let fifths: i64 = place + mark + turn;
    for i in 0..fifths.unsigned_abs().min(14) as usize {
        let (letters, by) = match fifths > 0 {
            true => (b"FCGDAEB", 1),
            false => (b"BEADGCF", -1),
        };
        *out.entry(letters[i % 7]).or_insert(0) += by;
    }
    // 另外写明的升降：`K:D _b ^g`。
    for w in rest {
        let (by, letter) = accidental(w.as_bytes());
        if let (Some(by), Some(c)) = (by, letter.first()) {
            out.insert(c.to_ascii_uppercase(), by);
        }
    }
    (out, shift)
}

/// 升降号，和后面剩下的。
fn accidental(b: &[u8]) -> (Option<i64>, &[u8]) {
    match b {
        [b'^', b'^', r @ ..] => (Some(2), r),
        [b'^', r @ ..] => (Some(1), r),
        [b'_', b'_', r @ ..] => (Some(-2), r),
        [b'_', r @ ..] => (Some(-1), r),
        [b'=', r @ ..] => (Some(0), r),
        r => (None, r),
    }
}

/// `3/2`、`/`、`//`、`2`：乘多少。
fn length(b: &[u8], i: &mut usize) -> f64 {
    let number = |i: &mut usize| {
        let from = *i;
        while b.get(*i).is_some_and(u8::is_ascii_digit) && *i - from < 5 {
            *i += 1;
        }
        std::str::from_utf8(&b[from..*i]).ok()?.parse::<f64>().ok()
    };
    let mut v = number(i).unwrap_or(1.0);
    while b.get(*i) == Some(&b'/') {
        *i += 1;
        v /= number(i).filter(|n| *n > 0.0).unwrap_or(2.0);
    }
    v
}

impl Song {
    fn unit(&self) -> f64 {
        let usual = if self.meter < 3.0 { 0.25 } else { 0.5 };
        self.unit.unwrap_or(usual)
    }

    /// 切到这个声部，没有的开一个。
    fn voice(&mut self, name: &str) {
        let hit = self.voices.iter().position(|v| v.0 == name);
        self.now = hit.unwrap_or_else(|| {
            self.score.parts.push((name.to_owned(), self.tone));
            let v = Voice {
                part: self.score.parts.len() - 1,
                bar: 0,
                at: 0.0,
                changed: HashMap::new(),
                ties: HashSet::new(),
                last: (Vec::new(), 0.0),
                next: 1.0,
                group: (0, 1.0),
                small: Vec::new(),
                loud: PLAIN,
                shift: 0,
                house: Vec::new(),
                sung: Vec::new(),
                verse: 0,
            };
            self.voices.push((name.to_owned(), v));
            self.voices.len() - 1
        });
        self.score.reach(0);
    }

    fn line(&mut self, l: &str) {
        if let Some(m) = l.trim().strip_prefix("%%MIDI") {
            let w: Vec<&str> = m.split_whitespace().collect();
            if let ["program", .., n] = w[..] {
                let n = n.parse::<u8>().ok().filter(|n| *n < 128);
                self.tone = n.or(self.tone);
                if let (Some(v), true) = (self.voices.get(self.now), n.is_some()) {
                    self.score.parts[v.1.part].1 = n;
                }
            }
            return;
        }
        let l = without_remark(l);
        let b = l.as_bytes();
        match b {
            [] => {}
            [c, b':', ..] if c.is_ascii_alphabetic() || *c == b'+' => {
                self.field(*c, l[2..].trim());
            }
            _ if self.body => self.music(b),
            _ => {}
        }
    }

    fn field(&mut self, name: u8, s: &str) {
        match name {
            b'M' => {
                self.meter = match s {
                    "C" | "none" => 4.0,
                    "C|" => 4.0,
                    s => fraction(s).map_or(4.0, |f| f * 4.0),
                }
            }
            b'L' => self.unit = fraction(s).map(|f| f * 4.0).or(self.unit),
            b'Q' => {
                // `"Allegro" 1/4=120`、`3/8=80`、`120`。
                let s: String = s.split('"').step_by(2).collect();
                let speed = match s.split_once('=') {
                    Some((unit, n)) => {
                        let unit: f64 = unit.split_whitespace().filter_map(fraction).sum();
                        let unit = if unit > 0.0 { unit * 4.0 } else { 1.0 };
                        n.trim().parse::<f64>().ok().map(|n| n * unit)
                    }
                    None => s
                        .trim()
                        .parse::<f64>()
                        .ok()
                        .map(|n| n * self.unit().max(1.0)),
                };
                if let Some(q) = speed.filter(|q| *q > 0.0) {
                    let v = self.voices.get(self.now);
                    let (bar, at) = v.map_or((0, 0.0), |v| (v.1.bar, v.1.at));
                    self.score.pace.push((bar, at, q));
                }
            }
            b'K' => {
                if s.split_whitespace()
                    .next()
                    .is_some_and(|w| !w.contains('='))
                {
                    (self.signs, self.shift) = signature(s);
                }
                self.body = true;
            }
            b'V' => {
                let mut w = s.split_whitespace();
                let id = w.next().unwrap_or("1").to_owned();
                self.voice(&id);
                let (v, mut shift) = (&mut self.voices[self.now].1, 0);
                let named = s.split_once("name=\"").and_then(|r| r.1.split('"').next());
                if let Some(n) = named {
                    self.score.parts[v.part].0 = n.to_owned();
                }
                for w in w {
                    let n = |k: &str| w.strip_prefix(k)?.parse::<i64>().ok();
                    shift += n("transpose=").unwrap_or(0) + n("octave=").unwrap_or(0) * 12;
                }
                if shift != 0 {
                    v.shift = shift;
                }
            }
            b'w' => self.words(s),
            _ => {}
        }
    }

    /// 一行歌词，和上面那行音对齐。
    fn words(&mut self, s: &str) {
        let Some((_, v)) = self.voices.get_mut(self.now) else {
            return;
        };
        v.verse += 1;
        let mut i = 0;
        // 下一个音；跳过小节线。
        let next = |i: &mut usize| loop {
            let n = v.sung.get(*i)?;
            *i += 1;
            if n.is_some() {
                return *n;
            }
        };
        let mut word = String::new();
        let mut chars = s.chars().chain([' ']).peekable();
        while let Some(c) = chars.next() {
            let mut end = |word: &mut String, last: bool, i: &mut usize| {
                if word.is_empty() {
                    return;
                }
                if let Some((bar, n)) = next(i) {
                    let text = syllable(word, last);
                    self.score.bits[bar][n].words.push((v.verse, text));
                }
                word.clear();
            };
            match c {
                '~' => word.push(' '),
                '\\' if chars.peek() == Some(&'-') => {
                    chars.next();
                    word.push('-');
                }
                ' ' => end(&mut word, true, &mut i),
                '-' => end(&mut word, false, &mut i),
                '*' | '_' => {
                    end(&mut word, true, &mut i);
                    next(&mut i);
                }
                '|' => {
                    end(&mut word, true, &mut i);
                    while v.sung.get(i).is_some_and(Option::is_some) {
                        i += 1;
                    }
                    i += 1;
                }
                c => word.push(c),
            }
        }
    }

    /// 一行音。
    fn music(&mut self, b: &[u8]) {
        if self.voices.is_empty() {
            self.voice("1");
        }
        for v in &mut self.voices {
            if v.1.part == self.now {
                v.1.sung.clear();
                v.1.verse = 0;
            }
        }
        let mut i = 0;
        // 花括号里是装饰音。
        let mut small = false;
        while i < b.len() {
            let c = b[i];
            match c {
                b'"' => i = close(b, i + 1, b'"'),
                b'!' | b'+' => {
                    let to = close(b, i + 1, c);
                    self.mark(&b[i + 1..(to.max(i + 2) - 1).min(b.len())]);
                    i = to;
                }
                b'{' | b'}' => {
                    small = c == b'{';
                    i += 1;
                }
                b'[' if b.get(i + 1).is_some_and(u8::is_ascii_alphabetic)
                    && b.get(i + 2) == Some(&b':') =>
                {
                    let to = close(b, i + 1, b']');
                    let s = String::from_utf8_lossy(&b[i + 3..(to - 1).max(i + 3)]).into_owned();
                    self.field(b[i + 1], s.trim());
                    i = to;
                }
                b'[' if !matches!(b.get(i + 1), Some(b'|' | b'0'..=b'9' | b'"')) => {
                    i = self.chord(b, i, small);
                }
                b'|' | b':' | b']' | b'[' => i = self.line_of_bar(b, i),
                b'(' => i = self.tuplet(b, i + 1),
                b'>' | b'<' => {
                    let from = i;
                    while b.get(i) == Some(&c) {
                        i += 1;
                    }
                    self.dotted(c == b'>', (i - from).min(4) as i32);
                }
                b'z' | b'x' => {
                    i += 1;
                    let long = length(b, &mut i) * self.unit();
                    self.put(&[], long);
                }
                b'Z' | b'X' => {
                    i += 1;
                    let n = length(b, &mut i).clamp(1.0, 500.0) as usize;
                    for k in 0..n {
                        let long = self.meter;
                        self.put(&[], long);
                        if k + 1 < n {
                            self.next_bar();
                        }
                    }
                }
                b'&' => {
                    self.voices[self.now].1.at = 0.0;
                    i += 1;
                }
                b'-' => {
                    let (_, v) = &mut self.voices[self.now];
                    let bits = &self.score.bits[v.bar];
                    let keys = v.last.0.iter().filter_map(|n| bits.get(*n));
                    v.ties.extend(keys.map(|k| k.key));
                    i += 1;
                }
                b'S' => {
                    self.mark(b"segno");
                    i += 1;
                }
                b'O' => {
                    self.mark(b"coda");
                    i += 1;
                }
                b'^' | b'_' | b'=' | b'A'..=b'G' | b'a'..=b'g' => {
                    let Some(key) = self.key(b, &mut i) else {
                        i += 1;
                        continue;
                    };
                    let long = length(b, &mut i) * self.unit();
                    self.sound(&[key], long, small);
                }
                _ => i += 1,
            }
        }
    }

    /// 一个音高，读到长度前面。
    fn key(&mut self, b: &[u8], i: &mut usize) -> Option<i64> {
        let (sign, rest) = accidental(&b[*i..]);
        let c = *rest.first()?;
        if !matches!(c, b'A'..=b'G' | b'a'..=b'g') {
            return None;
        }
        *i = b.len() - rest.len() + 1;
        let up = c.to_ascii_uppercase();
        let base = match up {
            b'C' => 60,
            b'D' => 62,
            b'E' => 64,
            b'F' => 65,
            b'G' => 67,
            b'A' => 69,
            _ => 71,
        };
        let mut key = base + if c.is_ascii_lowercase() { 12 } else { 0 };
        while let Some(m) = b.get(*i).filter(|m| matches!(m, b',' | b'\'')) {
            key += if *m == b'\'' { 12 } else { -12 };
            *i += 1;
        }
        let v = &mut self.voices[self.now].1;
        if let Some(s) = sign {
            v.changed.insert(up, s);
        }
        let by = v.changed.get(&up).or(self.signs.get(&up));
        Some(key + by.copied().unwrap_or(0) + v.shift + self.shift)
    }

    fn chord(&mut self, b: &[u8], mut i: usize, small: bool) -> usize {
        i += 1;
        let (mut keys, mut long, mut tied) = (Vec::new(), None, Vec::new());
        while i < b.len() && b[i] != b']' {
            match b[i] {
                b'"' => i = close(b, i + 1, b'"'),
                b'!' => i = close(b, i + 1, b'!'),
                b'-' => {
                    tied.extend(keys.last().copied());
                    i += 1;
                }
                _ => match self.key(b, &mut i) {
                    Some(k) => {
                        keys.push(k);
                        let n = length(b, &mut i);
                        long.get_or_insert(n);
                    }
                    None => i += 1,
                },
            }
        }
        i += 1;
        let all = length(b, &mut i) * long.unwrap_or(1.0) * self.unit();
        self.sound(&keys, all, small);
        self.voices[self.now].1.ties.extend(tied);
        i
    }

    fn sound(&mut self, keys: &[i64], long: f64, small: bool) {
        if !small {
            return self.put(keys, long);
        }
        let v = &mut self.voices[self.now].1;
        for &key in keys {
            v.small.push(Bit {
                part: v.part,
                key,
                lane: key,
                loud: v.loud,
                ..Bit::default()
            });
        }
    }

    /// 放一个音、一个和弦，或者空着的一段。
    fn put(&mut self, keys: &[i64], long: f64) {
        let v = &mut self.voices[self.now].1;
        let mut long = long * std::mem::replace(&mut v.next, 1.0);
        if v.group.0 > 0 {
            v.group.0 -= 1;
            long *= v.group.1;
        }
        let long = long.clamp(0.0, 4000.0);
        if !keys.is_empty() {
            let mut small = std::mem::take(&mut v.small);
            self.score.ornaments(v.bar, &mut small, v.at);
        }
        v.last = (Vec::new(), long);
        let bits = &mut self.score.bits[v.bar];
        for (n, &key) in keys.iter().enumerate() {
            v.last.0.push(bits.len());
            if n == 0 {
                v.sung.push(Some((v.bar, bits.len())));
            }
            bits.push(Bit {
                part: v.part,
                at: v.at,
                long,
                key,
                loud: v.loud,
                tied: v.ties.remove(&key),
                lane: key,
                words: Vec::new(),
            });
        }
        if !keys.is_empty() {
            v.ties.clear();
        }
        v.at += long;
        let size = &mut self.score.sizes[v.bar];
        *size = size.max(v.at);
    }

    /// `a>b`：前一个长一半，后一个短一半。
    fn dotted(&mut self, first: bool, n: i32) {
        let v = &mut self.voices[self.now].1;
        let less = 0.5f64.powi(n);
        let (mine, other) = if first {
            (2.0 - less, less)
        } else {
            (less, 2.0 - less)
        };
        let long = v.last.1 * mine;
        for k in &v.last.0 {
            if let Some(b) = self.score.bits[v.bar].get_mut(*k) {
                b.long = long;
            }
        }
        v.at += long - v.last.1;
        v.last.1 = long;
        v.next = other;
    }

    /// `(3`、`(3:2:4`；别的括号是连线。
    fn tuplet(&mut self, b: &[u8], mut i: usize) -> usize {
        let digit = |i: usize| b.get(i).filter(|c| c.is_ascii_digit()).map(|c| c - b'0');
        let Some(p) = digit(i).filter(|p| *p > 1) else {
            return i;
        };
        i += 1;
        let (mut q, mut r) = (None, None);
        if b.get(i) == Some(&b':') {
            i += 1;
            q = digit(i);
            i += usize::from(q.is_some());
            if b.get(i) == Some(&b':') {
                i += 1;
                r = digit(i);
                i += usize::from(r.is_some());
            }
        }
        // 复拍子里的五、七、九连音当三拍。
        let compound = [1.5, 3.0, 4.5, 6.0].contains(&self.meter) && self.meter != 3.0;
        let usual = match p {
            2 | 4 | 8 => 3,
            3 | 6 => 2,
            _ if compound => 3,
            _ => 2,
        };
        let q = q.filter(|q| *q > 0).unwrap_or(usual);
        let r = r.filter(|r| *r > 0).unwrap_or(p);
        self.voices[self.now].1.group = (usize::from(r), f64::from(q) / f64::from(p));
        i
    }

    fn next_bar(&mut self) {
        let v = &mut self.voices[self.now].1;
        v.changed.clear();
        v.last = (Vec::new(), 0.0);
        // 行首的小节线前面什么也没有。
        if v.at <= 0.0 {
            return;
        }
        v.sung.push(None);
        v.bar += 1;
        v.at = 0.0;
        self.score.reach(v.bar);
        self.score.bars[v.bar].endings = v.house.clone();
    }

    /// 一处小节线，连着反复和“房子”。
    fn line_of_bar(&mut self, b: &[u8], mut i: usize) -> usize {
        let from = i;
        while b.get(i).is_some_and(|c| matches!(c, b'|' | b':' | b']'))
            || b.get(i) == Some(&b'[') && b.get(i + 1) == Some(&b'|')
        {
            i += 1;
        }
        let run = &b[from..i];
        let lines = |c: &u8| matches!(c, b'|' | b']' | b'[');
        let left = run.iter().take_while(|c| **c == b':').count();
        let right = run.iter().rev().take_while(|c| **c == b':').count();
        // `::` 一头一半。
        let (left, right) = match run.iter().any(lines) {
            true => (left, right),
            false if run.len() > 1 => (run.len() / 2, run.len() / 2),
            // 单个冒号不是小节线。
            false if !run.is_empty() => return i,
            false => (0, 0),
        };
        if left > 0 {
            let v = &self.voices[self.now].1;
            // 反复记在刚写完的那一小节上。
            let at = if v.at > 0.0 {
                v.bar
            } else {
                v.bar.saturating_sub(1)
            };
            let times = &mut self.score.bars[at].times;
            *times = (*times).max(left + 1);
        }
        let ends = left > 0 || run.len() > 1;
        if !run.is_empty() {
            self.next_bar();
        }
        let v = &mut self.voices[self.now].1;
        if ends {
            v.house.clear();
            self.score.bars[v.bar].endings.clear();
        }
        if right > 0 {
            self.score.bars[v.bar].start = true;
        }
        // `|1`、`[2`、`[1,3`、`[1-3`。
        let mut k = i + usize::from(b.get(i) == Some(&b'['));
        let digits = k;
        while b
            .get(k)
            .is_some_and(|c| c.is_ascii_digit() || matches!(c, b',' | b'-' | b'.') && k > digits)
        {
            k += 1;
        }
        if k > digits {
            v.house = passes(&String::from_utf8_lossy(&b[digits..k]));
            self.score.bars[v.bar].endings = v.house.clone();
            return k;
        }
        i.max(from + 1)
    }

    fn mark(&mut self, name: &[u8]) {
        let name = String::from_utf8_lossy(name);
        let name: String = name.chars().filter(|c| !c.is_whitespace()).collect();
        let v = &mut self.voices[self.now].1;
        if let Some(l) = loudness(&name) {
            v.loud = l;
            return;
        }
        // 写在小节末尾的跳转，算在这一小节上。
        let here = if v.at > 0.0 {
            v.bar
        } else {
            v.bar.saturating_sub(1)
        };
        let bars = &mut self.score.bars;
        match name.to_ascii_lowercase().as_str() {
            "segno" => bars[v.bar].segno = true,
            "coda" if v.at > 0.0 => bars[v.bar].to_coda = true,
            "coda" => bars[v.bar].coda = true,
            "dacoda" | "tocoda" => bars[here].to_coda = true,
            "fine" => bars[here].fine = true,
            n if n.starts_with("d.c.") || n.starts_with("dacapo") => bars[here].from_top = true,
            n if n.starts_with("d.s.") || n.starts_with("dalsegno") => {
                bars[here].from_segno = true;
            }
            _ => {}
        }
    }
}

/// `1,3-5`。
fn passes(s: &str) -> Vec<usize> {
    let mut out = Vec::new();
    for p in s.split([',', '.']) {
        let (a, b) = p.split_once('-').unwrap_or((p, p));
        if let (Ok(a), Ok(b)) = (a.parse::<usize>(), b.parse::<usize>()) {
            out.extend(a..=b.min(a + 50));
        }
    }
    out
}

/// 找到收尾的那个字符后面；没有收尾的到行末。
fn close(b: &[u8], from: usize, c: u8) -> usize {
    let hit = b[from.min(b.len())..].iter().position(|x| *x == c);
    hit.map_or(b.len(), |n| from + n + 1)
}

/// 去掉行里的注释。
fn without_remark(l: &str) -> &str {
    let mut last = ' ';
    for (i, c) in l.char_indices() {
        if c == '%' && last != '\\' {
            return l[..i].trim();
        }
        last = c;
    }
    l.trim()
}
