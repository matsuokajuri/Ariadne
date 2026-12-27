//! SAMI (`.smi`, `.sami`), the subtitles of Windows Media Player and of most Korean films:
//! HTML-like text in `<SYNC Start=ms>` blocks, a `<P Class=…>` for each language. Text stays
//! until the class's next paragraph; one with nothing but `&nbsp;` clears it. The classes'
//! names and languages are in the `<STYLE>` block.

use crate::{Body, Cue, Error, Language, Result, Track, markup};

/// How long the last text shows.
const LAST_US: i64 = 5_000_000;

/// Whether `text` reads as SAMI.
pub fn sniff(text: &str) -> bool {
    let head: String = text.chars().take(512).collect();
    head.to_ascii_lowercase().contains("<sami")
}

/// A tag's name and the rest of it, lower-cased, with the text that follows it.
struct Piece<'a> {
    name: String,
    rest: &'a str,
    text: &'a str,
}

/// Splits at every tag whose name is in `names`; other tags stay in the text.
fn pieces<'a>(s: &'a str, names: &[&str]) -> Vec<Piece<'a>> {
    let mut out: Vec<Piece<'a>> = Vec::new();
    let mut from = 0;
    let mut at = 0;
    while let Some(open) = s[at..].find('<').map(|i| at + i) {
        if s[open..].starts_with("<!--") {
            // A comment (or the style block's wrapping): over it.
            at = s[open..].find("-->").map_or(s.len(), |e| open + e + 3);
            continue;
        }
        let Some(close) = s[open..].find('>').map(|i| open + i) else {
            break;
        };
        let inner = &s[open + 1..close];
        let end = inner
            .find(|c: char| c.is_whitespace())
            .unwrap_or(inner.len());
        let name = inner[..end].to_ascii_lowercase();
        if names.contains(&name.as_str()) {
            if let Some(last) = out.last_mut() {
                last.text = &s[from..open];
            }
            out.push(Piece {
                name,
                rest: inner[end..].trim(),
                text: "",
            });
            from = close + 1;
        }
        at = close + 1;
    }
    if let Some(last) = out.last_mut() {
        last.text = &s[from..];
    }
    out
}

/// The value of `key` in a tag's attributes, quoted or not.
fn attribute<'a>(rest: &'a str, key: &str) -> Option<&'a str> {
    let lower = rest.to_ascii_lowercase();
    let mut from = 0;
    loop {
        let at = from + lower[from..].find(key)?;
        let before = lower[..at].chars().next_back();
        let after = rest[at + key.len()..].trim_start();
        if before.is_none_or(char::is_whitespace)
            && let Some(v) = after.strip_prefix('=')
        {
            let v = v.trim_start();
            return Some(match v.chars().next() {
                Some(q @ ('"' | '\'')) => v[1..].split(q).next().unwrap_or(""),
                _ => v.split_whitespace().next().unwrap_or(""),
            });
        }
        from = at + key.len();
    }
}

/// The classes the style block names: (class, language code, name).
fn styles(text: &str) -> Vec<(String, Language)> {
    let lower = text.to_ascii_lowercase();
    let Some(from) = lower.find("<style") else {
        return Vec::new();
    };
    let to = lower[from..]
        .find("</style")
        .map_or(text.len(), |e| from + e);
    let mut out = Vec::new();
    let mut rest = &text[from..to];
    while let Some(open) = rest.find('{') {
        let head = rest[..open].trim_end();
        let class = head
            .rfind(|c: char| c.is_whitespace() || c == '}' || c == '>')
            .map_or(head, |i| head[i..].trim_start_matches(['}', '>']).trim());
        let body = &rest[open + 1..];
        let end = body.find('}').unwrap_or(body.len());
        if let Some(class) = class.strip_prefix('.') {
            let of = |key: &str| {
                body[..end].split(';').find_map(|p| {
                    let (k, v) = p.split_once(':')?;
                    let v = v.trim().trim_matches(['"', '\'']);
                    (k.trim().eq_ignore_ascii_case(key) && !v.is_empty()).then(|| v.to_owned())
                })
            };
            out.push((
                class.to_ascii_lowercase(),
                Language {
                    code: of("lang"),
                    name: of("name"),
                },
            ));
        }
        rest = &body[end..];
    }
    out
}

/// Each class's paragraphs in time order: (class, [(start, text)]).
fn classes(text: &str) -> Vec<(String, Vec<(i64, &str)>)> {
    let mut out: Vec<(String, Vec<(i64, &str)>)> = Vec::new();
    for sync in pieces(text, &["sync", "/body", "/sami"]) {
        if sync.name != "sync" {
            continue;
        }
        let digits = attribute(sync.rest, "start").unwrap_or("");
        let digits: String = digits.chars().take_while(char::is_ascii_digit).collect();
        let Ok(ms) = digits.parse::<i64>() else {
            continue;
        };
        let mut put = |class: String, words| match out.iter_mut().find(|(c, _)| *c == class) {
            Some((_, list)) => list.push((ms * 1000, words)),
            None => out.push((class, vec![(ms * 1000, words)])),
        };
        let paragraphs = pieces(sync.text, &["p", "/p", "/sync"]);
        if paragraphs.is_empty() {
            put(String::new(), sync.text);
        }
        for p in paragraphs {
            if p.name == "p" {
                let class = attribute(p.rest, "class").unwrap_or("");
                put(class.to_ascii_lowercase(), p.text);
            }
        }
    }
    // A class that never says anything is no track.
    out.retain(|(_, list)| list.iter().any(|(_, t)| !cue(t).is_empty()));
    out
}

fn cue(text: &str) -> crate::TextCue {
    // Line ends in the source are spaces, as in HTML.
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut c = markup::parse(&flat);
    for l in &mut c.lines {
        if let Some(s) = l.first_mut() {
            s.text = s.text.trim_start().to_owned();
        }
        if let Some(s) = l.last_mut() {
            s.text = s.text.trim_end().to_owned();
        }
    }
    c
}

/// The languages in the file, in its order; one or none when there is no choice.
pub fn languages(text: &str) -> Vec<Language> {
    let named = styles(text);
    let of = |class: &str| named.iter().find(|(c, _)| c == class);
    classes(text)
        .iter()
        .map(|(c, _)| of(c).map(|(_, l)| l.clone()).unwrap_or_default())
        .collect()
}

/// Parses the `which`-th language of a SAMI file.
pub fn parse(text: &str, which: usize) -> Result<Track> {
    let mut all = classes(text);
    if which >= all.len() {
        return Err(Error::Malformed("no SAMI text".into()));
    }
    let mut list = all.swap_remove(which).1;
    list.sort_by_key(|(t, _)| *t);
    let cues = list.iter().enumerate().filter_map(|(i, &(start, text))| {
        let c = cue(text);
        let next = list[i + 1..].iter().map(|n| n.0).find(|&n| n > start);
        (!c.is_empty()).then(|| Cue {
            start_us: start,
            end_us: next.unwrap_or(start + LAST_US),
            body: Body::Text(c),
        })
    });
    Ok(Track::new(cues.collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TWO: &str = "<SAMI>\n<HEAD><STYLE TYPE=\"text/css\">\n<!--\nP { font-size:20pt; }\n\
        .KRCC { Name:Korean; lang:ko-KR; SAMIType:CC; }\n.ENCC {Name: English; lang: en-US;}\n-->\n\
        </STYLE></HEAD>\n<BODY>\n<SYNC Start=1000><P Class=KRCC>안녕<br>하세요\n\
        <SYNC Start=1000><P Class=ENCC><i>Hello</i>\nthere\n<SYNC Start=\"3000\"><P Class=KRCC>&nbsp;\n\
        <SYNC Start=4000><P Class=ENCC>&nbsp;\n<SYNC Start=5000><P Class=KRCC>끝\n</BODY></SAMI>";

    #[test]
    fn two_languages() {
        assert!(sniff(TWO));
        let l = languages(TWO);
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].code.as_deref(), Some("ko-KR"));
        assert_eq!(l[1].name.as_deref(), Some("English"));
        let k = parse(TWO, 0).unwrap();
        let words = |t: &Track, i: usize| t.cues[i].text().unwrap().plain_text();
        assert_eq!(k.cues.len(), 2);
        assert_eq!(words(&k, 0), "안녕\n하세요");
        assert_eq!(
            (k.cues[0].start_us, k.cues[0].end_us),
            (1_000_000, 3_000_000)
        );
        assert_eq!(k.cues[1].end_us, 10_000_000);
        let e = parse(TWO, 1).unwrap();
        assert_eq!(words(&e, 0), "Hello there");
        assert!(e.cues[0].text().unwrap().lines[0][0].italic);
        assert_eq!(e.cues[0].end_us, 4_000_000);
    }

    #[test]
    fn plain_and_damaged() {
        let t = parse("<sami><body><sync start=0>Only<sync start=900>", 0).unwrap();
        assert_eq!(t.cues[0].end_us, 900_000);
        assert!(parse("<sami>", 0).is_err());
        assert!(parse("<sami><sync start=x><p class=a>b", 0).is_err());
        assert!(languages("<sami><style>.a{").is_empty());
    }
}
