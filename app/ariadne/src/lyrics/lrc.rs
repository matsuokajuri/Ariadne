//! LRC：每行前面写着 `[分:秒]`。常见的几种补充都认：词的时间（`<分:秒>` 或者夹在字里的
//! `[分:秒]`）、一行的结尾、翻译、几个人唱，还有 LyricsX 的 `.lrcx`。

use super::{Draft, Part};

/// 同一个时间的两行，是同一句的原文和翻译。
const SAME: f64 = 0.01;

/// 全是数字的一段。
fn whole(s: &str) -> Option<f64> {
    (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
}

/// 数字，可以带小数；有的文件用逗号。
fn real(s: &str) -> Option<f64> {
    match s.split_once(['.', ',']) {
        Some((a, b)) => Some(whole(a)? + fraction(b)?),
        None => whole(s),
    }
}

/// 小数点后面的几位。
fn fraction(s: &str) -> Option<f64> {
    Some(whole(s)? / 10f64.powi(i32::try_from(s.len()).ok()?))
}

/// 方括号、尖括号里的时间：`分:秒`，也有 `分:秒:百分秒`、`时:分:秒.百分秒`。
pub(super) fn stamp(s: &str) -> Option<f64> {
    // 有的软件写的时间后面多一截“-1”。
    let s = s.trim();
    let s = s.split_once('-').map_or(s, |(a, _)| a);
    let p: Vec<&str> = s.split(':').map(str::trim).collect();
    match p[..] {
        [m, s] => Some(whole(m)? * 60.0 + real(s)?),
        [h, m, s] if s.contains(['.', ',']) => {
            Some(whole(h)? * 3600.0 + whole(m)? * 60.0 + real(s)?)
        }
        [m, s, x] => Some(whole(m)? * 60.0 + whole(s)? + fraction(x)?),
        _ => None,
    }
}

/// `[offset:毫秒]`：正数是歌词提前。
pub(super) fn offset(key: &str, value: &str) -> Option<f64> {
    let ms = value.trim().trim_start_matches('+').parse::<f64>().ok()?;
    (key.trim().eq_ignore_ascii_case("offset") && ms.is_finite()).then_some(ms / 1000.0)
}

/// 网易云把作词、作曲写成一行行的 JSON。
pub(super) fn credit(line: &str) -> Option<Draft> {
    if !line.starts_with("{\"t\"") {
        return None;
    }
    let v: serde_json::Value = serde_json::from_str(line).ok()?;
    let words = v.get("c")?.as_array()?;
    let words = words.iter().filter_map(|w| w.get("tx")?.as_str());
    Some(Draft {
        at: Some(v.get("t")?.as_f64()?.max(0.0) / 1000.0),
        parts: vec![Part::plain(&words.collect::<String>())],
        ..Draft::default()
    })
}

/// 字里夹着的时间把它分成几段：每一段前面的时间，和这一段字。
fn cut(s: &str) -> Vec<(Option<f64>, &str)> {
    let mut out = Vec::new();
    let (mut at, mut from, mut look) = (None, 0, 0);
    while let Some(open) = s[look..].find(['<', '[']).map(|i| i + look) {
        let close = if s[open..].starts_with('<') { '>' } else { ']' };
        let inside = s[open..].find(close).map(|n| &s[open + 1..open + n]);
        look = open + 1;
        if let Some((n, t)) = inside.and_then(|i| Some((i.len(), stamp(i)?))) {
            out.push((at, &s[from..open]));
            (at, from) = (Some(t), open + n + 2);
            look = from;
        }
    }
    out.push((at, &s[from..]));
    out
}

/// 一行里的字，和这一行唱到什么时候为止。`start`：这一行的时间。
fn words(s: &str, start: f64) -> (Vec<Part>, Option<f64>) {
    let mut out: Vec<Part> = Vec::new();
    let mut end = None;
    let all = cut(s);
    let timed = all
        .iter()
        .any(|(at, t)| at.is_some() && !t.trim().is_empty());
    for (at, text) in all {
        if text.trim().is_empty() {
            // 后面没有字的时间，是前一个词唱完的时候。
            if let (Some(t), Some(w)) = (at, out.last_mut()) {
                w.end = w.at.and(w.end.or(at));
                w.text += text;
                end = Some(t);
            }
            continue;
        }
        end = None;
        out.push(Part {
            text: text.to_owned(),
            // 第一个词和这一行一起开始。
            at: at.or(timed.then_some(start)),
            ..Part::default()
        });
    }
    (out, end)
}

/// 谁唱的：`v1:`、`v2:`。
fn singer(s: &str) -> Option<(&str, &str)> {
    let (who, rest) = s.split_once(':')?;
    let who = who.trim();
    let n = who.strip_prefix(['v', 'V'])?;
    whole(n).map(|_| (who, rest.trim_start()))
}

/// LyricsX 的一行，写在字的后面：词的时间、翻译、注音。
fn attach(line: &mut Draft, key: &str, value: &str) {
    match key.split(':').next().unwrap_or(key) {
        "tr" if !value.trim().is_empty() => line.more.push(value.trim().to_owned()),
        "ro" => value.trim().clone_into(&mut line.sound),
        // `<毫秒,第几个字>`，最后一个只有毫秒。
        "tt" => {
            let text: String = line.parts.iter().map(|p| p.text.as_str()).collect();
            let start = line.at.unwrap_or(0.0);
            let marks: Vec<(f64, usize)> = value
                .split('<')
                .filter_map(|m| m.trim_end().strip_suffix('>'))
                .filter_map(|m| {
                    let (ms, at) = m.split_once(',').unwrap_or((m, ""));
                    let at = at.trim().parse().unwrap_or(usize::MAX);
                    Some((start + whole(ms.trim())? / 1000.0, at))
                })
                .collect();
            let place = |n: usize| text.char_indices().nth(n).map_or(text.len(), |(i, _)| i);
            let parts: Vec<Part> = marks
                .windows(2)
                .filter(|m| m[0].1 < m[1].1)
                .map(|m| Part {
                    text: text[place(m[0].1)..place(m[1].1)].to_owned(),
                    at: Some(m[0].0),
                    end: Some(m[1].0),
                    ..Part::default()
                })
                .collect();
            // 和这行字对不上的不要。
            if parts.iter().map(|p| p.text.len()).sum::<usize>() == text.len() {
                line.parts = parts;
            }
        }
        _ => {}
    }
}

pub(super) fn read(text: &str) -> Vec<Draft> {
    let text = text.trim_start_matches('\u{FEFF}');
    let mut early = 0.0;
    let mut out: Vec<Draft> = Vec::new();
    let mut plain: Vec<Draft> = Vec::new();
    // 最近的一行有几个时间。
    let mut last = 0;
    for raw in text.lines() {
        let mut rest = raw.trim();
        if let Some(d) = credit(rest) {
            out.push(d);
            last = 1;
            continue;
        }
        let mut stamps = Vec::new();
        let mut tag = false;
        while let Some((inner, after)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
            if let Some(t) = stamp(inner) {
                stamps.push(t);
            } else if let Some(line) = (!stamps.is_empty())
                .then(|| out.iter_mut().rev().find(|d| d.at == Some(stamps[0])))
                .flatten()
                && matches!(
                    inner.split(':').next(),
                    Some("tt" | "tr" | "ro" | "fu" | "dot" | "tags")
                )
            {
                attach(line, inner, after);
                tag = true;
            } else if let Some((key, value)) = inner.split_once(':').filter(|_| stamps.is_empty()) {
                if let Some(by) = offset(key, value) {
                    early = by;
                } else if key.trim().eq_ignore_ascii_case("bg")
                    && let Some(line) = out.last_mut()
                {
                    // 和声：接在它那一行后面。
                    let (parts, end) = words(value, line.at.unwrap_or(0.0));
                    line.back(parts, end);
                }
                tag = true;
            } else {
                break;
            }
            rest = after.trim_start();
            if tag && !stamps.is_empty() {
                break;
            }
        }
        if tag {
            continue;
        }
        if stamps.is_empty() {
            if rest.is_empty() {
                continue;
            }
            let at = out.len() - last;
            // 紧跟着一行歌词、自己没有时间的，是那一行的翻译。
            let said = |d: &&mut Draft| !d.parts.is_empty() && !rest.starts_with('[');
            for d in out[at..].iter_mut().filter(said) {
                d.more.push(rest.to_owned());
            }
            plain.push(Draft {
                parts: vec![Part::plain(rest)],
                ..Draft::default()
            });
            continue;
        }
        let (who, rest) = singer(rest).unwrap_or(("", rest));
        let (parts, end) = words(rest, stamps[0]);
        // 词有时间的只唱一遍。
        if parts.iter().any(|p| p.at.is_some()) {
            stamps.truncate(1);
        }
        last = stamps.len();
        out.extend(stamps.iter().map(|&at| Draft {
            at: Some(at),
            end: end.filter(|e| *e > at),
            parts: parts.clone(),
            singer: who.to_owned(),
            ..Draft::default()
        }));
    }
    if out.is_empty() {
        return plain;
    }
    for d in &mut out {
        d.shift(-early);
    }
    out.sort_by(|a, b| a.start().total_cmp(&b.start()));
    together(out)
}

/// 同一个时间的几行合成一句；没有字的一行说明前面那句唱到哪里。
pub(super) fn together(all: Vec<Draft>) -> Vec<Draft> {
    let mut out: Vec<Draft> = Vec::new();
    // 唱完了的有几句。
    let mut ended = 0;
    for mut d in all {
        if d.parts.is_empty() {
            for l in &mut out[ended..] {
                l.end = l.end.or(d.at.filter(|t| *t > l.start()));
            }
            ended = out.len();
            continue;
        }
        let same = |l: &&mut Draft| d.start() - l.start() < SAME;
        if let Some(l) = out.last_mut().filter(same) {
            // 有词的时间的那一行是原文。
            let timed = |d: &Draft| d.parts.iter().any(|p| p.at.is_some());
            if timed(&d) && !timed(l) {
                std::mem::swap(l, &mut d);
            }
            l.more.push(d.text());
            l.more.append(&mut d.more);
            l.end = l.end.or(d.end);
            continue;
        }
        ended = out.len();
        out.push(d);
    }
    out
}
