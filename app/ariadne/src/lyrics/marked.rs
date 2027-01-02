//! 音乐软件的逐字歌词，已经是文字的那种：QQ 音乐的 QRC、网易云音乐的 YRC、酷狗音乐的 KRC、
//! Lyricify 的 LYS、LYL 和 LQE。加密的不解。
//!
//! 它们长得差不多：每行前面是这一行的时间，每个词的前面或者后面是这个词的时间，单位都是毫秒。

use base64::Engine;
use base64::prelude::BASE64_STANDARD;

use super::{Draft, Part, lrc};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Kind {
    /// `[开始,多长]词(开始,多长)`
    Qrc,
    /// `[开始,多长](开始,多长,0)词`
    Yrc,
    /// `[开始,多长]<从这一行开始算,多长,0>词`
    Krc,
    /// `[站在哪边]词(开始,多长)`
    Lys,
    /// `[开始,结束]整行`
    Lyl,
}

/// 行首方括号里的数字，和后面的字。
type Head<'a> = (Vec<f64>, &'a str);

/// 行首方括号里的数字，和后面的。
fn head(line: &str) -> Option<Head<'_>> {
    let (inner, rest) = line.trim_start().strip_prefix('[')?.split_once(']')?;
    Some((numbers(inner)?, rest))
}

/// 逗号隔开的几个整数。
fn numbers(s: &str) -> Option<Vec<f64>> {
    s.split(',')
        .map(|n| {
            let n = n.trim();
            let digits = n.strip_prefix('-').unwrap_or(n);
            (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
                .then(|| n.parse().ok())
                .flatten()
        })
        .collect()
}

/// 一个词的时间：在哪里、到哪里，里面的数字。
struct Mark {
    from: usize,
    to: usize,
    n: Vec<f64>,
}

/// 一行里所有的时间。字里也可能有括号，里面是两个以上的数字才算。
fn marks(s: &str, open: char, close: char) -> Vec<Mark> {
    let mut out = Vec::new();
    let mut look = 0;
    while let Some(from) = s[look..].find(open).map(|i| i + look) {
        look = from + 1;
        let Some(len) = s[from..].find(close) else {
            break;
        };
        if let Some(n) = numbers(&s[from + 1..from + len]).filter(|n| n.len() > 1) {
            look = from + len + 1;
            out.push(Mark { from, to: look, n });
        }
    }
    out
}

pub(super) fn sniff(text: &str) -> Option<Kind> {
    let lines: Vec<Head> = text.lines().filter_map(head).take(200).collect();
    let most = |f: &dyn Fn(&Head) -> bool| {
        let n = lines.iter().filter(|l| f(l)).count();
        n > 0 && n * 2 >= lines.len()
    };
    // 行首只有一个数字的，是站在哪边。
    if most(&|(h, r)| h.len() == 1 && !marks(r, '(', ')').is_empty()) {
        return Some(Kind::Lys);
    }
    let pair = |h: &[f64]| h.len() == 2;
    if most(&|(h, r)| pair(h) && marks(r, '<', '>').first().is_some_and(|m| m.from == 0)) {
        return Some(Kind::Krc);
    }
    if most(&|(h, r)| {
        pair(h)
            && marks(r, '(', ')')
                .first()
                .is_some_and(|m| m.from == 0 && m.n.len() > 2)
    }) {
        return Some(Kind::Yrc);
    }
    if most(&|(h, r)| pair(h) && !marks(r, '(', ')').is_empty()) {
        return Some(Kind::Qrc);
    }
    most(&|(h, _)| pair(h)).then_some(Kind::Lyl)
}

/// 词的时间写在字的前面（`before`）还是后面。`from`：词的时间从什么时候算起。
fn words(s: &str, marks: &[Mark], before: bool, from: f64) -> Vec<Part> {
    let mut out = Vec::new();
    let mut put = |text: &str, n: Option<&Mark>| {
        if text.is_empty() {
            return;
        }
        let at = n.map(|m| (from + m.n[0]) / 1000.0);
        out.push(Part {
            text: text.to_owned(),
            at,
            end: at.zip(n).map(|(t, m)| t + m.n[1].max(0.0) / 1000.0),
            ..Part::default()
        });
    };
    let ends = |i: usize| marks.get(i).map_or(s.len(), |m| m.from);
    if before {
        put(&s[..ends(0)], None);
        for (i, m) in marks.iter().enumerate() {
            put(&s[m.to..ends(i + 1)], Some(m));
        }
    } else {
        let mut at = 0;
        for m in marks {
            put(&s[at..m.from], Some(m));
            at = m.to;
        }
        put(&s[at..], None);
    }
    out
}

pub(super) fn read(text: &str, kind: Kind) -> Vec<Draft> {
    let mut out: Vec<Draft> = Vec::new();
    let mut early = 0.0;
    let mut other = None;
    // LYL 写的是结束的时间；没有说明的，看是不是每一行都说得通。
    let until = kind == Kind::Lyl
        && text
            .lines()
            .filter_map(head)
            .all(|(h, _)| h.len() != 2 || h[1] >= h[0]);
    for raw in text.lines() {
        let line = raw.trim();
        if let Some(d) = lrc::credit(line) {
            out.push(d);
            continue;
        }
        let Some((h, rest)) = head(line) else {
            let tag = line.strip_prefix('[').and_then(|l| l.strip_suffix(']'));
            if let Some((key, value)) = tag.and_then(|t| t.split_once(':')) {
                match key {
                    "language" => other = Some(value),
                    _ => early = lrc::offset(key, value).unwrap_or(early),
                }
            }
            continue;
        };
        let (open, close) = match kind {
            Kind::Krc => ('<', '>'),
            _ => ('(', ')'),
        };
        let found = match kind {
            Kind::Lyl => Vec::new(),
            _ => marks(rest, open, close),
        };
        let start = if h.len() > 1 { h[0] } else { 0.0 };
        let from = if kind == Kind::Krc { start } else { 0.0 };
        let parts = words(rest, &found, matches!(kind, Kind::Krc | Kind::Yrc), from);
        if kind == Kind::Lys {
            // 0 不知道，1 左 2 右；加 3 说明不是和声，加 6 是和声。
            let side = h[0] as i64;
            if side >= 6
                && let Some(l) = out.last_mut()
            {
                l.back(parts, None);
                continue;
            }
            let at = parts.iter().filter_map(|p| p.at).reduce(f64::min);
            out.extend(at.map(|at| Draft {
                at: Some(at),
                parts,
                singer: ["", "v1", "v2"][side.rem_euclid(3) as usize].to_owned(),
                ..Draft::default()
            }));
            continue;
        }
        let end = if until { h[1] } else { start + h[1] };
        out.push(Draft {
            at: Some(start / 1000.0),
            end: (end > start).then_some(end / 1000.0),
            parts,
            ..Draft::default()
        });
    }
    if let Some(v) = other {
        language(&mut out, v);
    }
    for d in &mut out {
        d.shift(-early);
    }
    out.retain(|d| !d.parts.is_empty());
    out
}

/// KRC 里的翻译和音译：Base64 里的 JSON，一行对一行。
fn language(lines: &mut [Draft], value: &str) -> Option<()> {
    let json = BASE64_STANDARD.decode(value.trim()).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&json).ok()?;
    for c in v.get("content")?.as_array()? {
        let words = c.get("lyricContent").and_then(|l| l.as_array());
        let sound = c.get("type").and_then(serde_json::Value::as_i64) == Some(0);
        for (line, w) in lines.iter_mut().zip(words.into_iter().flatten()) {
            let w = w.as_array().into_iter().flatten();
            let text: String = w.filter_map(|w| w.as_str()).collect();
            let text = text.trim();
            if text.is_empty() {
            } else if sound {
                text.clone_into(&mut line.sound);
            } else {
                line.more.push(text.to_owned());
            }
        }
    }
    Some(())
}

/// QRC 外面常包着一层 XML，歌词是一个属性，换行原样写在里面，不能交给认 XML 的库。
pub(super) fn unwrap_qrc(text: &str) -> Option<String> {
    let (_, rest) = text.split_once("LyricContent=\"")?;
    let end = rest.find("\"/>").or_else(|| rest.rfind('"'))?;
    let mut out = String::with_capacity(end);
    let mut s = &rest[..end];
    while let Some(i) = s.find('&') {
        out.push_str(&s[..i]);
        s = &s[i..];
        let entity = s.find(';').filter(|n| *n < 10).map(|n| &s[1..n]);
        let c = entity.and_then(|e| match e {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => {
                let n = e.strip_prefix('#')?;
                let n = match n.strip_prefix(['x', 'X']) {
                    Some(h) => u32::from_str_radix(h, 16),
                    None => n.parse(),
                };
                char::from_u32(n.ok()?)
            }
        });
        match (c, entity) {
            (Some(c), Some(e)) => {
                out.push(c);
                s = &s[e.len() + 2..];
            }
            _ => {
                out.push('&');
                s = &s[1..];
            }
        }
    }
    out.push_str(s);
    Some(out)
}

/// Lyricify 一起导出的：歌词、翻译、读音各一段，每段说明自己是什么格式。
pub(super) fn bundle(text: &str) -> Vec<Draft> {
    let mut parts: Vec<(&str, String)> = Vec::new();
    for line in text.lines() {
        let inner = line.trim().strip_prefix('[');
        let name = inner
            .filter(|i| i.contains("format@"))
            .and_then(|i| i.split_once(':'));
        if let Some((name, _)) = name {
            parts.push((name.trim(), String::new()));
        } else if let Some((_, body)) = parts.last_mut() {
            body.push_str(line);
            body.push('\n');
        }
    }
    let of = |name: &str| {
        parts
            .iter()
            .find(|p| p.0 == name)
            .map(|p| super::drafts(&p.1, ""))
    };
    let mut lines = of("lyrics").unwrap_or_default();
    for (name, sound) in [("translation", false), ("pronunciation", true)] {
        for d in of(name).unwrap_or_default() {
            // 时间最近的那一行。
            let far = |l: &Draft| (l.start() - d.start()).abs();
            let near = lines.iter_mut().min_by(|a, b| far(a).total_cmp(&far(b)));
            let Some(l) = near.filter(|l| far(l) < 0.5) else {
                continue;
            };
            if sound {
                l.sound = d.text();
            } else {
                l.more.push(d.text());
            }
        }
    }
    lines
}
