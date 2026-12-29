//! The playlists of Windows Media Player and Winamp, written as tags: ASX (also `.wax`,
//! `.wvx`, `.wmx`), WPL and ZPL (`<media src="…">` in a SMIL body) and B4S (`<entry
//! Playstring="file:…">`).
//!
//! Real ASX files are rarely valid XML (bare `&` in addresses, tags closed in another case,
//! attributes without quotes), and Windows Media Player takes them, so the tags are picked out
//! here without an XML reader.

use std::path::Path;

use crate::{Entry, Error, Kind, Playlist, locate};

/// A tag: its name in lower case, `/` first when it closes; its attributes; the text after it.
struct Tag<'a> {
    name: String,
    attrs: Vec<(String, String)>,
    after: &'a str,
}

impl Tag<'_> {
    fn get(&self, name: &str) -> Option<&str> {
        let own = self.attrs.iter().find(|a| a.0 == name);
        own.map(|a| a.1.trim()).filter(|v| !v.is_empty())
    }
}

fn tags(text: &str) -> Vec<Tag<'_>> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find('<') {
        rest = &rest[i + 1..];
        if let Some(note) = rest.strip_prefix("!--") {
            rest = note.find("-->").map_or("", |e| &note[e + 3..]);
            continue;
        }
        let end = close(rest);
        let (own, after) = rest.split_at(end);
        rest = after.strip_prefix('>').unwrap_or(after);
        let cut = own
            .char_indices()
            .find(|(i, c)| c.is_whitespace() || *i > 0 && *c == '/');
        let (name, attrs) = own.split_at(cut.map_or(own.len(), |c| c.0));
        out.push(Tag {
            name: name.to_ascii_lowercase(),
            attrs: attributes(attrs),
            after: &rest[..rest.find('<').unwrap_or(rest.len())],
        });
    }
    out
}

/// Where the tag at the start of `t` ends: a `>` outside quotes.
fn close(t: &str) -> usize {
    let mut quote = None;
    for (i, c) in t.char_indices() {
        match (c, quote) {
            ('"' | '\'', None) => quote = Some(c),
            (c, Some(q)) if c == q => quote = None,
            ('>', None) => return i,
            _ => {}
        }
    }
    // A quote that is never closed.
    t.find('>').unwrap_or(t.len())
}

fn attributes(mut t: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    while let Some(i) = t.find('=') {
        let name = t[..i].split_whitespace().next_back().unwrap_or("");
        let value = t[i + 1..].trim_start();
        let (value, rest) = match value.chars().next() {
            Some(q @ ('"' | '\'')) => value[1..].split_once(q).unwrap_or((&value[1..], "")),
            _ => value.split_at(value.find(char::is_whitespace).unwrap_or(value.len())),
        };
        out.push((name.to_ascii_lowercase(), unescape(value)));
        t = rest;
    }
    out
}

/// `&amp;`, `&#39;` … resolved; a bare `&` stays.
fn unescape(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    let mut rest = t;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i + 1..];
        let end = rest.as_bytes().iter().take(10).position(|b| *b == b';');
        let c = end.and_then(|e| match &rest[..e] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            n => {
                let n = n.strip_prefix('#')?;
                let n = match n.strip_prefix(['x', 'X']) {
                    Some(h) => u32::from_str_radix(h, 16).ok()?,
                    None => n.parse().ok()?,
                };
                char::from_u32(n)
            }
        });
        match (c, end) {
            (Some(c), Some(e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            _ => out.push('&'),
        }
    }
    out.push_str(rest);
    out
}

/// `01:02:03.4`, `02:03` or `3.4` in seconds.
fn clock(t: &str) -> Option<f64> {
    let mut all = 0.0;
    for part in t.split(':') {
        all = all * 60.0 + part.trim().parse::<f64>().ok()?;
    }
    (all.is_finite() && all > 0.0).then_some(all)
}

/// What an old Windows Media redirector says instead of tags: `[Reference]` and `Ref1=…`.
fn redirector(text: &str, base: &Path) -> Playlist {
    let refs = text.lines().filter_map(|l| {
        let (k, v) = l.split_once('=')?;
        let k = k.trim().to_ascii_lowercase();
        let own = k.strip_prefix("ref")?.bytes().all(|b| b.is_ascii_digit());
        own.then(|| entry(v.trim(), base)).flatten()
    });
    Playlist {
        title: None,
        entries: refs.collect(),
    }
}

fn entry(at: &str, base: &Path) -> Option<Entry> {
    // Winamp writes the scheme before a plain path.
    let plain = at.strip_prefix("file:").filter(|p| !p.starts_with('/'));
    Some(Entry {
        location: locate(plain.unwrap_or(at), base)?,
        title: None,
        duration: None,
    })
}

pub(crate) fn read(text: &str, kind: Kind, base: &Path) -> Result<Playlist, Error> {
    let tags = tags(text);
    let root = |n: &str| tags.iter().any(|t| t.name == n);
    let known = match kind {
        Kind::Asx => root("asx"),
        Kind::B4s => root("winampxml"),
        _ => root("smil"),
    };
    if !known {
        let list = redirector(text, base);
        return match kind == Kind::Asx && !list.entries.is_empty() {
            true => Ok(list),
            false => Err(Error::NotPlaylist),
        };
    }
    let mut out = Playlist::default();
    let words = |t: &Tag<'_>| Some(unescape(t.after.trim())).filter(|t| !t.is_empty());
    match kind {
        Kind::Asx => {
            // One entry can name several sources of the same thing: the first counts.
            let mut now: Option<Entry> = None;
            let (mut title, mut author, mut length) = (None, None, None);
            let mut inside = false;
            for t in &tags {
                match t.name.as_str() {
                    "entry" => {
                        inside = true;
                        (now, title, author, length) = (None, None, None, None);
                    }
                    "/entry" => {
                        inside = false;
                        out.entries.extend(now.take().map(|e| Entry {
                            title: named(author.take(), title.take()),
                            duration: length,
                            ..e
                        }));
                    }
                    "ref" if inside && now.is_none() => {
                        now = t.get("href").and_then(|a| entry(a, base));
                    }
                    "entryref" => out
                        .entries
                        .extend(t.get("href").and_then(|a| entry(a, base))),
                    "title" if inside => title = words(t),
                    "title" if out.title.is_none() => out.title = words(t),
                    "author" if inside => author = words(t),
                    "duration" if inside => length = t.get("value").and_then(clock),
                    _ => {}
                }
            }
        }
        Kind::B4s => {
            let mut inside = false;
            for t in &tags {
                match t.name.as_str() {
                    "playlist" => out.title = t.get("label").map(str::to_owned),
                    "entry" => {
                        let own = t.get("playstring").and_then(|a| entry(a, base));
                        inside = own.is_some();
                        out.entries.extend(own);
                    }
                    "name" | "length" if inside => {
                        let last = out.entries.last_mut();
                        let Some((e, w)) = last.zip(words(t)) else {
                            continue;
                        };
                        match t.name.as_str() {
                            "name" => e.title = Some(w),
                            _ => e.duration = w.parse::<f64>().ok().map(|ms| ms / 1000.0),
                        }
                    }
                    _ => {}
                }
            }
        }
        _ => {
            for t in &tags {
                match t.name.as_str() {
                    "title" if out.title.is_none() => out.title = words(t),
                    "media" | "audio" | "video" | "ref" => {
                        let own = t.get("src").and_then(|a| entry(a, base));
                        out.entries.extend(own.map(|e| Entry {
                            // Zune writes them beside the address.
                            title: named(
                                t.get("trackartist").map(str::to_owned),
                                t.get("tracktitle").map(str::to_owned),
                            ),
                            ..e
                        }));
                    }
                    _ => {}
                }
            }
        }
    }
    Ok(out)
}

fn named(author: Option<String>, title: Option<String>) -> Option<String> {
    match (author, title) {
        (Some(a), Some(t)) => Some(format!("{a} - {t}")),
        (_, t) => t,
    }
}
