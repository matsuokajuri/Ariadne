//! BibTeX 的文献库：`@article{键, author = {…}, …}`。

use std::collections::HashMap;

use super::expand::{braces, must, word};
use super::signs;

#[derive(Debug, Default, PartialEq)]
pub(crate) struct Entry {
    pub kind: String,
    pub key: String,
    /// 名字都是小写的。
    pub fields: Vec<(String, String)>,
}

impl Entry {
    pub fn get(&self, name: &str) -> Option<&str> {
        let own = self.fields.iter().find(|f| f.0 == name)?;
        Some(own.1.trim()).filter(|v| !v.is_empty())
    }

    /// 作者（没有的用编者），一人一个 `(姓, 名)`；写在一对括号里的是单位，没有名。
    pub fn people(&self) -> Vec<(String, String)> {
        let all = self.get("author").or(self.get("editor")).unwrap_or("");
        people(all)
    }

    pub fn year(&self) -> String {
        let y = self.get("year").or(self.get("date")).unwrap_or("");
        y.chars()
            .take(if y.contains('-') { 4 } else { 40 })
            .collect()
    }
}

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

pub(crate) fn read(text: &str) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::new();
    let mut names: HashMap<String, String> = HashMap::new();
    for (i, m) in MONTHS.iter().enumerate() {
        names.insert((*m).to_owned(), (i + 1).to_string());
    }
    let mut rest = text;
    while let Some(i) = rest.find('@') {
        rest = &rest[i + 1..];
        let end = rest
            .find(|c: char| !c.is_alphanumeric())
            .unwrap_or(rest.len());
        let kind = rest[..end].to_lowercase();
        let after = rest[end..].trim_start();
        // 也有用圆括号的，只认花括号那样的一段。
        let Some((inner, n)) = braces(after).filter(|_| !kind.is_empty()) else {
            continue;
        };
        rest = &after[n..];
        match &*kind {
            "comment" | "preamble" => {}
            "string" => {
                for (k, v) in fields(inner, &names) {
                    names.insert(k, v);
                }
            }
            _ => {
                let Some((key, all)) = inner.split_once(',') else {
                    continue;
                };
                out.push(Entry {
                    kind,
                    key: key.trim().to_owned(),
                    fields: fields(all, &names),
                });
            }
        }
    }
    inherit(&mut out);
    out
}

/// `crossref` 指着的那一条里有、自己没有的几样。
fn inherit(all: &mut [Entry]) {
    let books: HashMap<String, Vec<(String, String)>> = all
        .iter()
        .map(|e| (e.key.to_lowercase(), e.fields.clone()))
        .collect();
    for e in all {
        let Some(from) = e.get("crossref").and_then(|k| books.get(&k.to_lowercase())) else {
            continue;
        };
        for (k, v) in from {
            let name = if k == "title" { "booktitle" } else { k };
            if e.get(name).is_none() {
                e.fields.push((name.to_owned(), v.clone()));
            }
        }
    }
}

fn fields(s: &str, names: &HashMap<String, String>) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some((name, after)) = rest.split_once('=') {
        let name = name.trim().trim_start_matches(',').trim().to_lowercase();
        rest = after.trim_start();
        let mut value = String::new();
        loop {
            if let Some((inner, n)) = braces(rest) {
                value.push_str(inner);
                rest = &rest[n..];
            } else if rest.starts_with('"') {
                let (inner, n) = quoted(rest);
                value.push_str(inner);
                rest = &rest[n..];
            } else {
                let end = rest
                    .find(|c: char| c == ',' || c == '#' || c.is_whitespace())
                    .unwrap_or(rest.len());
                let own = &rest[..end];
                value.push_str(names.get(&own.to_lowercase()).map_or(own, |v| v));
                rest = &rest[end..];
            }
            rest = rest.trim_start();
            // 几段用 `#` 连起来。
            match rest.strip_prefix('#') {
                Some(r) => rest = r.trim_start(),
                None => break,
            }
        }
        // 到下一个逗号为止，写坏了的丢掉。
        rest = rest.split_once(',').map_or("", |r| r.1);
        if !name.is_empty() {
            let one: Vec<&str> = value.split_whitespace().collect();
            out.push((name, one.join(" ")));
        }
    }
    out
}

/// 引号里的，花括号里的引号不算。
fn quoted(s: &str) -> (&str, usize) {
    let mut deep = 0;
    for (i, c) in s.char_indices().skip(1) {
        match c {
            '{' => deep += 1,
            '}' => deep -= 1,
            '"' if deep == 0 => return (&s[1..i], i + 1),
            _ => {}
        }
    }
    (&s[1..], s.len())
}

fn people(s: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for one in super::apart(s, |r| {
        let r = r.strip_prefix(char::is_whitespace)?;
        let r = r.strip_prefix("and")?;
        r.starts_with(char::is_whitespace).then_some(4)
    }) {
        let one = one.trim();
        if one.is_empty() {
            continue;
        }
        if let Some((whole, n)) = braces(one)
            && n == one.len()
        {
            out.push((whole.to_owned(), String::new()));
            continue;
        }
        // `姓, 名`、`姓, Jr, 名`，或者名在前面。
        if let Some((last, first)) = one.split_once(',') {
            let first = first.rsplit(',').next().unwrap_or(first);
            out.push((last.trim().to_owned(), first.trim().to_owned()));
            continue;
        }
        let words = super::apart(one, |r| r.starts_with(char::is_whitespace).then_some(1));
        // `van der`、`de` 这样小写的归姓。
        let from = words
            .iter()
            .position(|w| w.starts_with(|c: char| c.is_ascii_lowercase()))
            .unwrap_or(words.len() - 1)
            .min(words.len() - 1);
        out.push((words[from..].join(" "), words[..from].join(" ")));
    }
    out
}

/// 只要字：去掉括号，音标合到字母上，别的命令丢掉。
pub(crate) fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while let Some(c) = s[i..].chars().next() {
        match c {
            '\\' => {
                let (name, n) = word(&s[i..]);
                i += n;
                if let Some(mark) = signs::accent(name)
                    && let Some((letters, n)) = must(&s[i..])
                {
                    let letters = letters.trim();
                    let own = match letters.strip_prefix('\\') {
                        Some(w) => signs::sign(w).unwrap_or(w),
                        None => letters.trim_matches(['{', '}']),
                    };
                    out.push_str(&signs::accented(own, mark));
                    i += n;
                } else if let Some(w) = signs::sign(name) {
                    out.push_str(match w {
                        "&amp;" => "&",
                        "&lt;" => "<",
                        "&gt;" => ">",
                        w => w,
                    });
                    if name.starts_with(|c: char| c.is_ascii_alphabetic()) {
                        i += s[i..].len() - s[i..].trim_start().len();
                    }
                }
            }
            '{' | '}' | '$' => i += 1,
            '~' => {
                out.push(' ');
                i += 1;
            }
            '-' if s[i..].starts_with("--") => {
                let n = s[i..].len() - s[i..].trim_start_matches('-').len();
                out.push(if n > 2 { '—' } else { '–' });
                i += n;
            }
            c => {
                out.push(c);
                i += c.len_utf8();
            }
        }
    }
    out.trim().to_owned()
}
