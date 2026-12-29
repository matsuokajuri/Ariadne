//! 手机的铃声：诺基亚的 RTTTL（`.rtttl`、`.rtx`）和 iMelody（`.imy`）。都是写成文字的一串音。

use super::{Note, Tune};

pub fn read(b: &[u8]) -> Option<Tune> {
    if b.len() > 1 << 20 {
        return None;
    }
    let text = crate::mail::plain_text(b);
    let text = text.trim();
    match text
        .get(..13)
        .is_some_and(|h| h.eq_ignore_ascii_case("BEGIN:IMELODY"))
    {
        true => imelody(text),
        false => rtttl(text),
    }
}

/// 音名是几个半音。
fn step(c: char) -> Option<i64> {
    Some(match c.to_ascii_lowercase() {
        'c' => 0,
        'd' => 2,
        'e' => 4,
        'f' => 5,
        'g' => 7,
        'a' => 9,
        'b' | 'h' => 11,
        _ => return None,
    })
}

fn note(at: f64, long: f64, key: i64, loud: u8) -> Note {
    // 两个一样的音之间听得出断开。
    let long = long * 0.95;
    Note {
        at,
        long,
        key,
        loud,
        word: String::new(),
    }
}

/// `名字:d=4,o=5,b=63:8e6,8d6.,p,4f#5`。
fn rtttl(text: &str) -> Option<Tune> {
    let mut parts = text.splitn(3, ':');
    let (name, set, body) = (parts.next()?, parts.next()?, parts.next()?);
    let (mut length, mut octave, mut pace) = (4.0, 6, 63.0);
    for s in set.split(',').filter(|s| !s.trim().is_empty()) {
        let (k, v) = s.split_once('=')?;
        let v: f64 = v.trim().parse().ok()?;
        match k.trim() {
            "d" | "D" => length = v,
            "o" | "O" => octave = v as i64,
            "b" | "B" => pace = v,
            _ => {}
        }
    }
    let mut notes = Vec::new();
    let mut at = 0.0;
    for s in body.split(',') {
        let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
        if s.is_empty() {
            continue;
        }
        let digits = s.bytes().take_while(u8::is_ascii_digit).count();
        let l = s[..digits].parse().unwrap_or(length);
        let mut rest = s[digits..].chars();
        let c = rest.next()?;
        let tail: String = rest.collect();
        let dots = tail.matches('.').count().min(3) as i32;
        let long = 4.0 / l.max(0.1) * (2.0 - 0.5f64.powi(dots));
        if !c.eq_ignore_ascii_case(&'p') {
            let up = i64::from(tail.contains(['#', '_']));
            let o = tail
                .chars()
                .find_map(|c| c.to_digit(10))
                .map_or(octave, i64::from);
            notes.push(note(at, long, (o + 1) * 12 + step(c)? + up, 100));
        }
        at += long;
    }
    // “:”在别的文字里也有：得真有音。
    (!notes.is_empty() && pace > 0.0).then(|| Tune {
        pace: vec![(0.0, pace)],
        voices: vec![(name.trim().to_owned(), notes)],
        tone: 80,
        ..Tune::default()
    })
}

/// iMelody：`*4c3*5#d2.r3(c2d2@2)`，灯、震动的记号不管。
fn imelody(text: &str) -> Option<Tune> {
    // 太长的一行折开写，下一行前面空一格。
    let text = text
        .replace("\r\n", "\n")
        .replace("\n ", "")
        .replace("\n\t", "");
    let get = |name: &str| {
        let row = |l: &&str| {
            let k = l.split(':').next().unwrap_or_default();
            k.eq_ignore_ascii_case(name)
        };
        text.lines()
            .find(row)
            .and_then(|l| Some(l.split_once(':')?.1.trim()))
    };
    let pace = get("BEAT").and_then(|v| v.parse().ok()).unwrap_or(120.0);
    let score: Vec<char> = get("MELODY")?.chars().collect();
    let mut tune = Tune {
        pace: vec![(0.0, pace)],
        tone: 80,
        ..Tune::default()
    };
    let mut state = State {
        at: 0.0,
        octave: 4,
        loud: 7,
        notes: Vec::new(),
    };
    play(&score, &mut state, 0);
    let name = get("NAME").unwrap_or_default().to_owned();
    tune.voices.push((name, state.notes));
    Some(tune)
}

struct State {
    at: f64,
    octave: i64,
    loud: u8,
    notes: Vec<Note>,
}

fn play(s: &[char], o: &mut State, deep: u8) {
    let mut i = 0;
    let digits = |i: &mut usize| {
        let from = *i;
        while s.get(*i).is_some_and(char::is_ascii_digit) {
            *i += 1;
        }
        let own = s.get(from..*i)?;
        own.iter().collect::<String>().parse::<u32>().ok()
    };
    while i < s.len() && o.notes.len() < 20_000 {
        let c = s[i];
        i += 1;
        match c {
            '*' => o.octave = digits(&mut i).map_or(4, i64::from),
            'V' | 'v' => match s.get(i) {
                Some('+') => (o.loud, i) = ((o.loud + 1).min(15), i + 1),
                Some('-') => (o.loud, i) = (o.loud.saturating_sub(1), i + 1),
                // 震动开关（`vibeon`）也是这个字母开头。
                Some('i') => i = (i + 5 + usize::from(s.get(i + 5) == Some(&'f'))).min(s.len()),
                _ => o.loud = digits(&mut i).map_or(7, |v| v.min(15) as u8),
            },
            '(' if deep < 4 => {
                // 括号里的重复，`@` 后面是几次；0 是一直重复，放一遍。
                let mut open = 1;
                let to = s[i..].iter().position(|c| {
                    open += i32::from(*c == '(') - i32::from(*c == ')');
                    open == 0
                });
                let to = to.map_or(s.len(), |n| i + n);
                let inner = &s[i..to];
                let at = inner.iter().rposition(|c| *c == '@').unwrap_or(inner.len());
                let times: String = inner[at..].iter().filter(|c| c.is_ascii_digit()).collect();
                for _ in 0..times.parse().unwrap_or(1u32).clamp(1, 64) {
                    play(&inner[..at], o, deep + 1);
                }
                i = to + 1;
            }
            'l' | 'b' if s[i..].starts_with(&['e', 'd']) || s[i..].starts_with(&['a', 'c']) => {
                // `ledon`、`ledoff`、`backon`、`backoff`。
                let rest: String = s[i..].iter().take(7).collect();
                let end = rest
                    .find("off")
                    .map(|n| n + 3)
                    .or(rest.find("on").map(|n| n + 2));
                i += end.unwrap_or(0);
            }
            '#' | '&' | 'a'..='g' | 'r' => {
                let (up, c) = match c {
                    '#' | '&' => {
                        i += 1;
                        (
                            if c == '#' { 1 } else { -1 },
                            s.get(i - 1).copied().unwrap_or('r'),
                        )
                    }
                    c => (0, c),
                };
                let long = 4.0 / f64::from(1u32 << digits(&mut i).unwrap_or(2).min(5));
                let long = match s.get(i) {
                    Some('.') => long * 1.5,
                    Some(':') => long * 1.75,
                    Some(';') => long * 2.0 / 3.0,
                    _ => long,
                };
                i += usize::from(matches!(s.get(i), Some('.' | ':' | ';')));
                if let Some(k) = step(c) {
                    // 第四组的 a 是 880 赫兹。
                    let key = (o.octave + 2) * 12 + k + up;
                    o.notes.push(note(o.at, long, key, 30 + o.loud * 6));
                }
                o.at += long;
            }
            _ => {}
        }
    }
}
