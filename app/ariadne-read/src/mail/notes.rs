//! Evernote 导出的笔记（`.enex`）：一份 XML，每条笔记的正文是一段网页，图片和附件接在后面，
//! 正文里按内容的 MD5 指过去。

use std::fmt::Write;

use md5::{Digest, Md5};

use super::view::{STYLE, apart, date, linked, row};
use super::{File, Page, utc};
use crate::office::xml::{El, escape};

/// 正文里几样东西的样子；别的照网页自己的。
const LOOKS: &str = "body{margin:0;font:15px/1.55 \"Segoe UI\",\"Microsoft YaHei UI\",\
\"Yu Gothic UI\",\"Malgun Gothic\",sans-serif;color:#222}\
.en-note{padding:0 var(--edge) 16px;overflow-wrap:anywhere}\
.en-note img{max-width:100%;height:auto}\
.en-note pre{white-space:pre-wrap}\
.en-note input{margin:0 6px 0 0;vertical-align:-2px}\
.en-note .file,.en-note .shut{display:inline-block;border:1px solid #ccc;border-radius:4px;\
padding:1px 10px;color:#555}\
.en-note .shut{border-style:dashed}\
.en-note table{border-collapse:collapse;max-width:100%}";

/// `20230405T102000Z` 是哪一刻，从 1970 年起多少秒。
fn moment(t: &str) -> Option<i64> {
    let n: Vec<i64> = t
        .bytes()
        .filter(u8::is_ascii_digit)
        .map(|c| i64::from(c - b'0'))
        .collect();
    let take = |from: usize, len: usize| {
        let d = n.get(from..from + len)?;
        Some(d.iter().fold(0, |a, b| a * 10 + b))
    };
    let days = crate::office::days(take(0, 4)?, take(4, 2)? as u32, take(6, 2)? as u32);
    let clock = [8, 10, 12].map(|i| take(i, 2).unwrap_or(0));
    Some(days * 86400 + clock[0] * 3600 + clock[1] * 60 + clock[2])
}

fn hex(b: &[u8]) -> String {
    b.iter().fold(String::new(), |mut s, c| {
        let _ = write!(s, "{c:02x}");
        s
    })
}

/// 一条笔记。
struct Note {
    title: String,
    /// 正文，已经是网页的写法。
    body: String,
    files: Vec<File>,
    used: Vec<bool>,
    rows: Vec<(&'static str, String)>,
}

/// `None`：不是这种文件。`told` 里说没显示的。
pub fn read(root: &El, told: &mut Vec<String>) -> Option<Vec<Page>> {
    if !root.is("en-export") {
        return None;
    }
    let mut notes: Vec<Note> = root.all("note").map(note).collect();
    let all = notes.len();
    notes.truncate(super::MOST);
    if all > notes.len() {
        told.push(tf!(
            "仅显示前 {n} 条笔记，共 {all} 条",
            n = notes.len(),
            all
        ));
    }
    let mut names = Vec::new();
    let mut shut = false;
    let pages = notes
        .into_iter()
        .map(|n| {
            shut |= n.body.contains("class=\"shut\"");
            page(n, &mut names)
        })
        .collect();
    if shut {
        told.push(t!("加密的内容未显示").to_owned());
    }
    if !names.is_empty() {
        told.push(tf!(
            "包含未显示的附件：{files}",
            files = ariadne_lang::some(&names)
        ));
    }
    Some(pages)
}

fn note(n: &El) -> Note {
    let words = |k: &str| n.kid(k).map(|e| e.words().trim().to_owned());
    let own = n.kid("note-attributes");
    let more = |k: &str| {
        own.and_then(|o| o.kid(k))
            .map(|e| e.words().trim().to_owned())
    };
    let files: Vec<File> = n.all("resource").map(resource).collect();
    let mut used = vec![false; files.len()];
    let body = html(&words("content").unwrap_or_default(), &files, &mut used);
    let when = |k: &str| {
        let t = words(k)?;
        Some(escape(&moment(&t).map_or(t, |m| date(&utc(m)))))
    };
    let tags: Vec<String> = n.all("tag").map(|e| escape(e.words().trim())).collect();
    let made = when("created");
    let place = more("latitude").zip(more("longitude"));
    let rows = [
        (t!("创建时间"), made.clone()),
        (
            t!("修改时间"),
            when("updated").filter(|t| Some(t) != made.as_ref()),
        ),
        (t!("作者"), more("author").map(|a| escape(&a))),
        (t!("标签"), Some(tags.join(", "))),
        (t!("网站"), more("source-url").map(|u| linked(&u))),
        (
            t!("位置"),
            place.map(|(a, b)| escape(&format!("{}, {}", short(&a), short(&b)))),
        ),
    ];
    Note {
        title: words("title").unwrap_or_default(),
        body,
        files,
        used,
        rows: rows
            .into_iter()
            .filter_map(|(k, v)| Some((k, v.filter(|v| !v.is_empty())?)))
            .collect(),
    }
}

/// 经纬度留五位小数，差一米。
fn short(v: &str) -> String {
    v.parse::<f64>().map_or(v.to_owned(), |v| format!("{v:.5}"))
}

fn resource(r: &El) -> File {
    let data = r.kid("data").map(|d| d.words()).unwrap_or_default();
    let own = r.kid("resource-attributes");
    let name = own.and_then(|o| o.kid("file-name"));
    let data = super::base64(data.as_bytes());
    File {
        name: name
            .map(|e| e.words().trim().to_owned())
            .unwrap_or_default(),
        kind: r
            .kid("mime")
            .map(|e| e.words().trim().to_ascii_lowercase())
            .unwrap_or_default(),
        id: Some(hex(&Md5::digest(&data))),
        data,
        ..File::default()
    }
}

/// 一个标签里写的 `name="…"`。
fn at<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = tag;
    loop {
        let i = rest.find(name)?;
        let after = &rest[i + name.len()..];
        let clean = rest[..i].ends_with(|c: char| c.is_whitespace());
        let value = after.trim_start().strip_prefix('=').map(str::trim_start);
        if let Some(v) = value.filter(|_| clean) {
            let q = v.chars().next().filter(|q| matches!(q, '"' | '\''))?;
            return v[1..].split(q).next();
        }
        rest = after;
    }
}

/// 没有内容、也不用收尾的标签。
const EMPTY: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

/// 笔记的正文换成普通的网页：图片、附件、待办的方框和加了密的字各有自己的写法；
/// `<div/>` 这样收尾的，网页里不认。
fn html(text: &str, files: &[File], used: &mut [bool]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        if rest.starts_with("<!--") {
            rest = rest.find("-->").map_or("", |e| &rest[e + 3..]);
            continue;
        }
        // 引号里的 `>` 不算收尾。
        let mut quote = None;
        let end = rest.char_indices().find(|(_, c)| {
            match (quote, c) {
                (None, '>') => return true,
                (None, '"' | '\'') => quote = Some(*c),
                (Some(q), c) if q == *c => quote = None,
                _ => {}
            }
            false
        });
        let Some((end, _)) = end else {
            break;
        };
        let tag = &rest[1..end];
        rest = &rest[end + 1..];
        if tag.starts_with(['?', '!']) {
            continue;
        }
        let single = tag.ends_with('/');
        let tag = tag.trim_end_matches('/').trim_end();
        let name = tag
            .split(|c: char| c.is_whitespace())
            .next()
            .unwrap_or_default();
        match name {
            "en-note" => {
                let style = at(tag, "style").unwrap_or_default();
                let _ = write!(
                    out,
                    "<div class=\"en-note\" dir=\"auto\" style=\"{style}\">"
                );
            }
            "/en-note" => out.push_str("</div>"),
            "en-media" => {
                media(tag, files, used, &mut out);
            }
            "en-todo" => {
                let done = at(tag, "checked") == Some("true");
                let done = if done { " checked" } else { "" };
                let _ = write!(out, "<input type=\"checkbox\"{done}>");
            }
            "en-crypt" => {
                let _ = write!(out, "<span class=\"shut\">{}</span>", escape(t!("已加密")));
                if !single {
                    rest = rest
                        .find("</en-crypt>")
                        .map_or("", |e| &rest[e + "</en-crypt>".len()..]);
                }
            }
            "/en-media" | "/en-todo" | "/en-crypt" => {}
            // 正文里不该有的。
            "script" | "/script" | "iframe" | "/iframe" => {}
            _ if single && !EMPTY.contains(&name) => {
                let _ = write!(out, "<{tag}></{name}>");
            }
            _ => {
                let _ = write!(out, "<{tag}>");
            }
        }
    }
    out.push_str(rest);
    out
}

fn media(tag: &str, files: &[File], used: &mut [bool], out: &mut String) {
    let id = at(tag, "hash").unwrap_or_default();
    let same = |f: &File| f.id.as_deref().is_some_and(|i| i.eq_ignore_ascii_case(id));
    let Some(n) = files.iter().position(same) else {
        return;
    };
    let f = &files[n];
    if f.kind.starts_with("image/") || crate::office::web_kind(&f.data).is_some() {
        used[n] = true;
        let _ = write!(out, "<img src=\"p{n}\"");
        for k in ["width", "height", "style", "alt"] {
            if let Some(v) = at(tag, k).filter(|v| !v.is_empty()) {
                // 数字后面偶尔写着单位。
                let v = v.trim_end_matches("px");
                let _ = write!(out, " {k}=\"{v}\"");
            }
        }
        out.push('>');
    } else {
        let name = if f.name.is_empty() { &f.kind } else { &f.name };
        let size = crate::facts::bytes(f.data.len() as u64);
        let _ = write!(out, "<span class=\"file\">{} · {size}</span>", escape(name));
    }
}

fn page(n: Note, names: &mut Vec<String>) -> Page {
    let title = if n.title.is_empty() {
        t!("（无标题）")
    } else {
        &n.title
    };
    let mut head = format!("<header><h1 dir=\"auto\">{}</h1>", escape(title));
    for (k, v) in &n.rows {
        row(&mut head, k, v);
    }
    head.push_str("</header>");
    let mut rest = String::new();
    for (i, f) in n.files.iter().enumerate().filter(|(i, _)| !n.used[*i]) {
        if f.kind.starts_with("image/") {
            let _ = write!(
                rest,
                "<figure><img src=\"p{i}\"><figcaption>{}</figcaption></figure>",
                escape(&f.name)
            );
        } else {
            let name = if f.name.is_empty() { &f.kind } else { &f.name };
            names.push(name.clone());
        }
    }
    let rest = if rest.is_empty() {
        rest
    } else {
        apart(&rest, STYLE)
    };
    Page {
        html: format!(
            "<!DOCTYPE html><html><head><style>{LOOKS}</style></head><body>{}{}{rest}</body></html>",
            apart(&head, STYLE),
            n.body
        ),
        titles: vec![(title.to_owned(), 0)],
        files: n.files.into_iter().map(|f| f.data).collect(),
        ..Page::default()
    }
}
