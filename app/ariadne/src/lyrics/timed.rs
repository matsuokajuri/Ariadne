//! 字幕格式的歌词：ASS 的卡拉OK效果和 WebVTT 里面的时间变成每个词的时间，其余的只有每一句的。

use specular_subs::{FileKind, parse_text};

use super::{Draft, Part, lrc};

/// 有没有中日韩的文字。
fn east(s: &str) -> bool {
    s.chars()
        .any(|c| matches!(c, '\u{3040}'..='\u{30FF}' | '\u{3400}'..='\u{9FFF}' | '\u{AC00}'..='\u{D7AF}'))
}

pub(super) fn read(text: &str, kind: FileKind) -> Vec<Draft> {
    let Ok(track) = parse_text(kind, text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for c in &track.cues {
        let Some(t) = c.text() else { continue };
        let mut d = Draft {
            at: Some(c.start_us as f64 / 1e6),
            end: Some(c.end_us as f64 / 1e6),
            ..Draft::default()
        };
        let mut first = None;
        for l in &t.lines {
            let whole: String = l.iter().map(|s| s.text.as_str()).collect();
            if whole.trim().is_empty() {
                continue;
            }
            // 同一种文字的是一句分成两行，不同的是翻译。
            if *first.get_or_insert(east(&whole)) != east(&whole) {
                d.more.push(whole.trim().to_owned());
                continue;
            }
            if !d.parts.is_empty() {
                d.parts.push(Part::plain(" "));
            }
            d.parts.extend(l.iter().map(|s| Part {
                text: s.text.clone(),
                over: s.over.clone(),
                ..Part::default()
            }));
        }
        out.push(d);
    }
    lrc::together(out)
}

/// 里面写着每个词的时间的 WebVTT。
pub(super) fn is_worded(text: &str) -> bool {
    text.split('<').skip(1).any(|s| {
        let inside = s.split_once('>');
        inside.is_some_and(|(t, _)| lrc::stamp(t).is_some())
    })
}

pub(super) fn vtt(text: &str) -> Vec<Draft> {
    let mut out = Vec::new();
    let mut lines = text.lines();
    while let Some(l) = lines.next() {
        let Some((from, to)) = l.split_once("-->") else {
            continue;
        };
        let to = to.split_whitespace().next().unwrap_or_default();
        let (Some(start), Some(end)) = (lrc::stamp(from), lrc::stamp(to)) else {
            continue;
        };
        let body: Vec<&str> = (&mut lines).take_while(|l| !l.trim().is_empty()).collect();
        let mut d = Draft {
            at: Some(start),
            end: Some(end),
            ..Draft::default()
        };
        let mut at = Some(start);
        for (i, piece) in body.join(" ").split('<').enumerate() {
            let (tag, text) = match i {
                0 => ("", piece),
                _ => piece.split_once('>').unwrap_or((piece, "")),
            };
            if let Some(t) = lrc::stamp(tag) {
                at = Some(t);
            } else if let Some(who) = tag.strip_prefix("v ") {
                who.trim().clone_into(&mut d.singer);
            }
            if !text.is_empty() {
                let text = text.replace("&lt;", "<").replace("&gt;", ">");
                let text = text.replace("&nbsp;", " ").replace("&amp;", "&");
                d.parts.push(Part {
                    text,
                    at,
                    ..Part::default()
                });
            }
        }
        out.push(d);
    }
    out
}

/// `\k` 这些里面写的：每个字唱多久，从这一句开始一个接一个。
fn karaoke(text: &str, start: f64) -> Vec<Part> {
    let mut out: Vec<Part> = Vec::new();
    let mut now: Option<(f64, f64)> = None;
    for (i, piece) in text.split('{').enumerate() {
        let (tags, rest) = match i {
            0 => ("", piece),
            _ => piece.split_once('}').unwrap_or((piece, "")),
        };
        for t in tags.split('\\') {
            let Some(t) = t.trim().strip_prefix(['k', 'K']) else {
                continue;
            };
            let (at, n) = match t.strip_prefix('t') {
                Some(n) => (true, n),
                None => (false, t.trim_start_matches(['f', 'o'])),
            };
            let Ok(n) = n.trim().parse::<f64>() else {
                continue;
            };
            let end = now.map_or(start, |n| n.1);
            now = Some(match at {
                true => (start + n / 100.0, start + n / 100.0),
                false => (end, end + n.max(0.0) / 100.0),
            });
        }
        let rest = rest.replace("\\N", " ").replace("\\n", " ");
        let rest = rest.replace("\\h", " ");
        if !rest.is_empty() {
            out.push(Part {
                text: rest,
                at: now.map(|n| n.0),
                end: now.map(|n| n.1),
                ..Part::default()
            });
        }
    }
    out
}

pub(super) fn ass(text: &str) -> Vec<Draft> {
    let mut columns: Vec<String> = Vec::new();
    let mut events = false;
    let mut out: Vec<Draft> = Vec::new();
    for l in text.lines() {
        let l = l.trim();
        if l.starts_with('[') {
            events = l.eq_ignore_ascii_case("[events]");
            continue;
        }
        let Some((what, rest)) = l.split_once(':').filter(|_| events) else {
            continue;
        };
        if what.eq_ignore_ascii_case("format") {
            columns = rest.split(',').map(|c| c.trim().to_lowercase()).collect();
            continue;
        }
        let v: Vec<&str> = rest.splitn(columns.len().max(1), ',').collect();
        let of = |name: &str| {
            let i = columns.iter().position(|c| c == name);
            i.and_then(|i| v.get(i)).map_or("", |v| v.trim())
        };
        let effect = of("effect").to_lowercase();
        // 做好的特效在 fx 里，原来的那句在注释里。
        let sung = match what {
            "Dialogue" => effect != "fx",
            "Comment" => effect == "karaoke",
            _ => false,
        };
        let text = v.last().copied().unwrap_or_default();
        let (Some(start), Some(end)) = (lrc::stamp(of("start")), lrc::stamp(of("end"))) else {
            continue;
        };
        let drawn = text.split("\\p").skip(1);
        if !sung
            || drawn
                .into_iter()
                .any(|t| t.starts_with(|c| ('1'..='9').contains(&c)))
        {
            continue;
        }
        let parts = karaoke(text, start);
        let name = match of("name") {
            "" => of("actor"),
            n => n,
        };
        let plain = || {
            let t: String = parts.iter().map(|p| p.text.as_str()).collect();
            t.trim().to_owned()
        };
        // 网页歌词工具导出的，在名字里写这一句是什么。
        match (name, out.last_mut()) {
            ("x-bg", Some(l)) => l.back(parts, None),
            (n, Some(l)) if n.starts_with("x-trans") => l.more.push(plain()),
            (n, Some(l)) if n.starts_with("x-roman") => l.sound = plain(),
            _ => out.push(Draft {
                at: Some(start),
                end: Some(end),
                parts,
                singer: name.to_owned(),
                ..Draft::default()
            }),
        }
    }
    out.retain(|d| !d.text().is_empty());
    out.sort_by(|a, b| a.start().total_cmp(&b.start()));
    lrc::together(out)
}
