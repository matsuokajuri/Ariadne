//! 成对的文字：翻译文件（PO、MO、XLIFF、TMX、Qt 的 TS、RESX、Apple 的 strings），一行一条，
//! 原文和译文各占一列；还有文献题录（RIS、EndNote、PubMed、Web of Science），一行一篇。

use std::ops::Range;
use std::sync::Arc;

use specular_core::Source;
use specular_decode::DecodeError;

use super::{Datum, Made, Records, extent};
use crate::markup::latex::bib;
use crate::office::xml::{El, parse};

/// 全在内存里的一张表。
pub(super) struct Flat {
    pub heads: Vec<String>,
    pub rows: Vec<Vec<Datum>>,
}

impl Records for Flat {
    fn heads(&self) -> &[String] {
        &self.heads
    }

    fn count(&self) -> u64 {
        self.rows.len() as u64
    }

    fn read(&self, from: u64, n: usize, cols: Range<usize>, _: bool) -> Vec<Vec<Datum>> {
        let from = usize::try_from(from).unwrap_or(usize::MAX);
        let one = |r: &Vec<Datum>| {
            let cell = |c| r.get(c).cloned().unwrap_or_default();
            cols.clone().map(cell).collect()
        };
        self.rows.iter().skip(from).take(n).map(one).collect()
    }
}

/// 一列也没有内容的不要。
pub(super) fn flat(heads: &[&str], mut rows: Vec<Vec<Datum>>) -> Flat {
    let used = |c: usize| {
        rows.iter()
            .any(|r| r.get(c).is_some_and(|d| !d.text.is_empty()))
    };
    let keep: Vec<bool> = (0..heads.len()).map(|c| c < 2 || used(c)).collect();
    for r in &mut rows {
        let mut k = keep.iter();
        r.retain(|_| k.next() == Some(&true));
    }
    let heads = heads.iter().zip(&keep).filter(|h| *h.1);
    Flat {
        heads: heads.map(|h| (*h.0).to_owned()).collect(),
        rows,
    }
}

/// 这里读的几种扩展名。
pub fn is(ext: &str) -> bool {
    matches!(
        ext,
        "po" | "pot"
            | "mo"
            | "gmo"
            | "xlf"
            | "xliff"
            | "sdlxliff"
            | "mqxliff"
            | "mxliff"
            | "tmx"
            | "resx"
            | "resw"
            | "strings"
            | "ris"
            | "bib"
            | "enw"
            | "nbib"
            | "ciw"
    )
}

/// Qt 的翻译文件，和视频、TypeScript 用同一个扩展名。
pub fn is_qt(b: &[u8]) -> bool {
    let head = &b[..b.len().min(512)];
    let has = |w: &[u8]| memchr::memmem::find(head, w).is_some();
    has(b"<!DOCTYPE TS") || has(b"<TS version=") || has(b"<TS language=")
}

/// 一张表：名字、列名、一行行。
type Table = (String, Vec<&'static str>, Vec<Vec<Datum>>);

/// 不是这种文件的返回 `None`。
pub fn open(source: &Arc<Source>, stem: String) -> Option<Made> {
    let ext = crate::extension(source.path());
    if matches!(&*ext, "mo" | "gmo") {
        let rows = compiled(source.bytes())?;
        return Some(made("MO", vec![(stem, pair_heads(), rows)]));
    }
    if ext == "strings" && source.bytes().starts_with(b"bplist") {
        return None;
    }
    let text = crate::plain::source_file(source, false).ok()?;
    let text = text.head_text(usize::MAX);
    let one = |rows: Vec<Vec<Datum>>, heads| Some(vec![(stem.clone(), heads, rows)]);
    let (kind, tables) = match &*ext {
        "po" | "pot" => ("PO", one(po(&text)?, pair_heads())),
        "strings" => ("Strings", one(strings(&text)?, named_heads())),
        "ris" => ("RIS", one(ris(&text)?, paper_heads())),
        "bib" => ("BibTeX", one(bibtex(&text)?, keyed_heads())),
        "enw" => ("EndNote", one(enw(&text)?, paper_heads())),
        "nbib" => ("PubMed", one(nbib(&text)?, paper_heads())),
        "ciw" => ("Web of Science", one(ciw(&text)?, paper_heads())),
        _ => {
            let Some(root) = parse(&text) else {
                return Some(Err(crate::broken()));
            };
            match &*root.name {
                "xliff" => ("XLIFF", Some(xliff(&root, &stem))),
                "tmx" => return Some(tmx(&root, stem)),
                "TS" => ("Qt", one(qt(&root), pair_heads())),
                "root" if ext.starts_with("res") => ("RESX", one(resx(&root), named_heads())),
                _ => return None,
            }
        }
    };
    Some(made(kind, tables?))
}

fn made(kind: &str, tables: Vec<Table>) -> Made {
    let rows: usize = tables.iter().map(|t| t.2.len()).sum();
    let mut list: Vec<(String, Box<dyn Records>)> = Vec::new();
    let mut wide = 0;
    for (name, heads, rows) in tables {
        let f = flat(&heads, rows);
        wide = wide.max(f.heads.len());
        list.push((name, Box::new(f)));
    }
    if list.is_empty() {
        return Err(DecodeError::Malformed("no entries".into()));
    }
    Ok((extent(kind, rows, wide), list, Vec::new()))
}

fn pair_heads() -> Vec<&'static str> {
    vec![
        t!("原文"),
        t!("译文"),
        t!("状态"),
        t!("上下文"),
        t!("备注"),
        t!("位置"),
    ]
}

fn named_heads() -> Vec<&'static str> {
    vec![t!("名称"), t!("内容"), t!("备注")]
}

/// 一条翻译。
#[derive(Default)]
struct Pair {
    from: String,
    to: String,
    /// 译过，但是说好还要再看的。
    fuzzy: bool,
    context: String,
    note: String,
    at: String,
}

impl Pair {
    fn row(self) -> Vec<Datum> {
        let state = match (self.to.trim().is_empty(), self.fuzzy) {
            (true, _) => t!("未翻译"),
            (_, true) => t!("待核对"),
            _ => "",
        };
        vec![
            Datum::text(self.from),
            Datum::text(self.to),
            Datum::faint(state),
            Datum::text(self.context),
            Datum::text(self.note),
            Datum::text(self.at),
        ]
    }
}

fn join(to: &mut String, sep: &str, s: &str) {
    if !to.is_empty() && !s.is_empty() {
        to.push_str(sep);
    }
    to.push_str(s);
}

/// 引号里的字，把转义换回来。
fn quoted(s: &str) -> Option<String> {
    let s = s.trim().strip_prefix('"')?;
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        match c {
            '"' => return Some(out),
            '\\' => match it.next()? {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => out.push('\r'),
                'U' | 'u' => {
                    let hex: String = it.clone().take(4).collect();
                    let c = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32);
                    match c.filter(|_| hex.len() == 4) {
                        Some(c) => {
                            out.push(c);
                            it.nth(3);
                        }
                        None => out.push('u'),
                    }
                }
                c => out.push(c),
            },
            c => out.push(c),
        }
    }
    Some(out)
}

fn po(text: &str) -> Option<Vec<Vec<Datum>>> {
    let mut out = Vec::new();
    let mut now = Pair::default();
    let mut field = "";
    let mut plurals = 0;
    let mut close = |now: &mut Pair, plurals: &mut usize| {
        let p = std::mem::take(now);
        *plurals = 0;
        // 开头那条没有原文的写着整个文件的说明。
        if !p.from.is_empty() {
            out.push(p.row());
        }
    };
    let mut seen = false;
    for line in text.lines().map(str::trim) {
        // 删掉不用的。
        let Some(line) = Some(line).filter(|l| !l.starts_with("#~")) else {
            continue;
        };
        if line.is_empty() || line.starts_with('#') && field.starts_with("msgstr") {
            if field.starts_with("msgstr") {
                close(&mut now, &mut plurals);
                field = "";
            }
            if line.is_empty() {
                continue;
            }
        }
        if let Some(c) = line.strip_prefix('#') {
            match c.chars().next() {
                Some(',') => now.fuzzy |= c.contains("fuzzy"),
                Some(':') => join(&mut now.at, " ", c[1..].trim()),
                Some('|') => {}
                Some('.') => join(&mut now.note, "\n", c[1..].trim()),
                _ => join(&mut now.note, "\n", c.trim()),
            }
            continue;
        }
        let (key, rest) = match line.find('"') {
            Some(i) => (line[..i].trim(), &line[i..]),
            None => continue,
        };
        let words = quoted(rest).unwrap_or_default();
        if key.starts_with("msgid") || key == "msgctxt" {
            seen = true;
            if field.starts_with("msgstr") {
                close(&mut now, &mut plurals);
            }
        }
        if !key.is_empty() {
            field = match key {
                "msgctxt" => "msgctxt",
                "msgid" => "msgid",
                "msgid_plural" => "plural",
                k if k.starts_with("msgstr") => "msgstr",
                _ => "",
            };
            // 单数、复数各写一行。
            if field == "plural" {
                now.from.push('\n');
            }
            if field == "msgstr" {
                if plurals > 0 {
                    now.to.push('\n');
                }
                plurals += 1;
            }
        }
        match field {
            "msgctxt" => now.context.push_str(&words),
            "msgid" | "plural" => now.from.push_str(&words),
            "msgstr" => now.to.push_str(&words),
            _ => {}
        }
    }
    close(&mut now, &mut plurals);
    seen.then_some(out)
}

/// 编译过的翻译。
fn compiled(b: &[u8]) -> Option<Vec<Vec<Datum>>> {
    let big = match b.get(..4)? {
        [0xDE, 0x12, 0x04, 0x95] => false,
        [0x95, 0x04, 0x12, 0xDE] => true,
        _ => return None,
    };
    let at = |i: usize| -> Option<usize> {
        let b: [u8; 4] = b.get(i..i.checked_add(4)?)?.try_into().ok()?;
        let n = if big {
            u32::from_be_bytes(b)
        } else {
            u32::from_le_bytes(b)
        };
        usize::try_from(n).ok()
    };
    let (n, from, to) = (at(8)?, at(12)?, at(16)?);
    let word = |table: usize, i: usize| {
        let place = table.checked_add(i.checked_mul(8)?)?;
        let (len, start) = (at(place)?, at(place + 4)?);
        let s = b.get(start..start.checked_add(len)?)?;
        Some(String::from_utf8_lossy(s).replace('\0', "\n"))
    };
    let one = |i: usize| {
        let (mut from, to) = (word(from, i)?, word(to, i)?);
        let mut context = String::new();
        if let Some(cut) = from.find('\u{4}') {
            context = from[..cut].to_owned();
            from.drain(..=cut);
        }
        let p = Pair {
            from,
            to,
            context,
            ..Pair::default()
        };
        Some(p.row())
    };
    let whole = (0..n.min(b.len() / 16)).filter_map(one);
    let blank = |r: &Vec<Datum>| r[0].text.is_empty();
    Some(whole.filter(|r| !blank(r)).collect())
}

/// 夹着记号的一句话：空的记号写成 `{编号}`。
fn said(e: &El) -> String {
    let mut out = e.text.clone();
    for k in &e.kids {
        if k.name.is_empty() {
            out.push_str(&k.text);
            continue;
        }
        let inner = said(k);
        if inner.is_empty() && k.kids.is_empty() {
            let id = k.at("id").or(k.at("i")).or(k.at("x")).unwrap_or("");
            out.push('{');
            out.push_str(id);
            out.push('}');
        } else {
            out.push_str(&inner);
        }
    }
    out
}

fn xliff(root: &El, stem: &str) -> Vec<Table> {
    let mut out = Vec::new();
    for (i, f) in root.all("file").enumerate() {
        let mut units = Vec::new();
        f.find_all("trans-unit", &mut units);
        f.find_all("unit", &mut units);
        let mut rows = Vec::new();
        for u in units {
            let mut note = String::new();
            let mut notes = Vec::new();
            u.find_all("note", &mut notes);
            for n in notes {
                join(&mut note, "\n", said(n).trim());
            }
            let mut parts = Vec::new();
            u.find_all("segment", &mut parts);
            if parts.is_empty() {
                parts.push(u);
            }
            for p in parts {
                let target = p.kid("target");
                let state = target.and_then(|t| t.at("state")).or(p.at("state"));
                rows.push(
                    Pair {
                        from: p.kid("source").map(said).unwrap_or_default(),
                        to: target.map(said).unwrap_or_default(),
                        fuzzy: state.is_some_and(|s| s.starts_with("needs-")),
                        context: u.at("resname").or(u.at("name")).unwrap_or("").to_owned(),
                        note: note.clone(),
                        at: u.at("id").unwrap_or("").to_owned(),
                    }
                    .row(),
                );
            }
        }
        let named = f.at("original").or(f.at("id")).unwrap_or("");
        let named = named.rsplit(['/', '\\']).next().unwrap_or(named);
        let name = match named {
            "" if i == 0 => stem.to_owned(),
            "" => (i + 1).to_string(),
            n => n.to_owned(),
        };
        out.push((name, pair_heads(), rows));
    }
    out
}

/// 翻译记忆库：每种语言一列。
fn tmx(root: &El, stem: String) -> Made {
    let mut units = Vec::new();
    root.find_all("tu", &mut units);
    let mut heads: Vec<String> = Vec::new();
    // 原文的语言在最前面。
    let first = root.kid("header").and_then(|h| h.at("srclang"));
    let first = first.filter(|l| *l != "*all*").map(str::to_owned);
    heads.extend(first);
    let mut rows: Vec<Vec<Datum>> = Vec::new();
    for u in units {
        let mut row = vec![Datum::default(); heads.len()];
        for v in u.all("tuv") {
            let lang = v.at("xml:lang").or(v.at("lang")).unwrap_or("?");
            let same = |h: &String| h.eq_ignore_ascii_case(lang);
            let i = heads.iter().position(same).unwrap_or_else(|| {
                heads.push(lang.to_owned());
                heads.len() - 1
            });
            row.resize(row.len().max(i + 1), Datum::default());
            row[i] = Datum::text(v.kid("seg").map(said).unwrap_or_default());
        }
        rows.push(row);
    }
    let what = extent("TMX", rows.len(), heads.len());
    let table: Box<dyn Records> = Box::new(Flat { heads, rows });
    Ok((what, vec![(stem, table)], Vec::new()))
}

fn qt(root: &El) -> Vec<Vec<Datum>> {
    let mut out = Vec::new();
    let mut all = Vec::new();
    root.find_all("context", &mut all);
    for c in all {
        let name = c.kid("name").map(said).unwrap_or_default();
        for m in c.all("message") {
            let to = m.kid("translation");
            let kind = to.and_then(|t| t.at("type")).unwrap_or("");
            // 源码里已经没有了的。
            if matches!(kind, "vanished" | "obsolete") {
                continue;
            }
            let forms: Vec<String> = to
                .into_iter()
                .flat_map(|t| t.all("numerusform"))
                .map(said)
                .collect();
            let words = to.map(said).unwrap_or_default();
            let mut note = String::new();
            for n in ["comment", "extracomment", "translatorcomment"] {
                join(&mut note, "\n", &m.kid(n).map(said).unwrap_or_default());
            }
            let place = m.kid("location").map(|l| {
                let line = l.at("line").unwrap_or("");
                format!("{}:{line}", l.at("filename").unwrap_or(""))
            });
            let p = Pair {
                from: m.kid("source").map(said).unwrap_or_default(),
                to: if forms.is_empty() {
                    words
                } else {
                    forms.join("\n")
                },
                fuzzy: kind == "unfinished",
                context: name.clone(),
                note,
                at: place.unwrap_or_default().trim_matches(':').to_owned(),
            };
            out.push(p.row());
        }
    }
    out
}

fn resx(root: &El) -> Vec<Vec<Datum>> {
    let one = |d: &El| {
        let say = |n: &str| d.kid(n).map(said).unwrap_or_default();
        // 图片、图标这些写成一长串的，只说是什么。
        let own = d.at("mimetype").or(d.at("type"));
        let value = match own {
            Some(t) if d.at("mimetype").is_some() => Datum::faint(format!("[{t}]")),
            _ => Datum::text(say("value").trim()),
        };
        let name = Datum::text(d.at("name").unwrap_or(""));
        vec![name, value, Datum::text(say("comment").trim())]
    };
    root.all("data").map(one).collect()
}

/// `/* 说明 */ "名字" = "内容";`
fn strings(text: &str) -> Option<Vec<Vec<Datum>>> {
    let mut out = Vec::new();
    let mut rest = text;
    let mut note = String::new();
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == ';' || c == '\u{feff}');
        if let Some(r) = rest.strip_prefix("/*") {
            let end = r.find("*/").unwrap_or(r.len());
            note = r[..end].trim().to_owned();
            rest = r.get(end + 2..).unwrap_or("");
            continue;
        }
        if let Some(r) = rest.strip_prefix("//") {
            let end = r.find('\n').unwrap_or(r.len());
            note = r[..end].trim().to_owned();
            rest = &r[end..];
            continue;
        }
        if rest.is_empty() {
            break;
        }
        let (name, after) = word(rest)?;
        let after = after.trim_start().strip_prefix('=');
        let (value, after) = word(after?.trim_start())?;
        rest = after;
        let note = std::mem::take(&mut note);
        out.push([name, value, note].map(Datum::text).to_vec());
    }
    (!out.is_empty()).then_some(out)
}

/// 带引号或者不带引号的一个词，和后面剩下的。
fn word(s: &str) -> Option<(String, &str)> {
    if !s.starts_with('"') {
        let odd = |c: char| c.is_whitespace() || matches!(c, '=' | ';' | '"');
        let end = s.find(odd).unwrap_or(s.len());
        return (end > 0).then(|| (s[..end].to_owned(), &s[end..]));
    }
    let mut skip = false;
    let end = s.bytes().enumerate().skip(1).find(|(_, b)| {
        let own = !skip && *b == b'"';
        skip = !skip && *b == b'\\';
        own
    });
    let end = end?.0 + 1;
    Some((quoted(&s[..end])?, &s[end..]))
}

fn paper_heads() -> Vec<&'static str> {
    vec![
        t!("标题"),
        t!("作者"),
        t!("年份"),
        t!("出处"),
        t!("卷期和页码"),
        t!("类型"),
        "DOI",
        t!("链接"),
        t!("关键词"),
        t!("摘要"),
    ]
}

/// 前面多一列引用时写的键。
fn keyed_heads() -> Vec<&'static str> {
    let mut all = vec![t!("引用键")];
    all.extend(paper_heads());
    all
}

/// `@article{键, …}` 的文献库；一条也没有的当作文字。
fn bibtex(text: &str) -> Option<Vec<Vec<Datum>>> {
    let all = bib::read(text);
    (!all.is_empty()).then(|| {
        all.iter()
            .map(|e| {
                let get = |n: &str| bib::plain(e.get(n).unwrap_or(""));
                let any = |all: &[&str]| all.iter().map(|n| get(n)).find(|v| !v.is_empty());
                let people = e.people().into_iter().map(|(last, first)| {
                    let (last, first) = (bib::plain(&last), bib::plain(&first));
                    match first.is_empty() {
                        true => last,
                        false => format!("{last}, {first}"),
                    }
                });
                let paper = Paper {
                    title: get("title"),
                    people: people.collect(),
                    year: bib::plain(&e.year()),
                    place: any(&["journal", "journaltitle", "booktitle"]).unwrap_or_default(),
                    press: any(&["publisher", "school", "institution", "howpublished"])
                        .unwrap_or_default(),
                    volume: get("volume"),
                    issue: get("number"),
                    pages: [get("pages"), String::new()],
                    kind: match &*e.kind {
                        "incollection" | "inbook" => t!("图书章节"),
                        k => kind(k),
                    },
                    doi: get("doi"),
                    link: get("url"),
                    keys: any(&["keywords", "keyword"]).into_iter().collect(),
                    about: get("abstract"),
                };
                let mut row = vec![Datum::text(e.key.clone())];
                row.extend(paper.row());
                row
            })
            .collect()
    })
}

/// 一篇文献。
#[derive(Default)]
struct Paper {
    title: String,
    people: Vec<String>,
    year: String,
    /// 刊物、书名、会议；没有就写出版社。
    place: String,
    press: String,
    volume: String,
    issue: String,
    pages: [String; 2],
    kind: &'static str,
    doi: String,
    link: String,
    keys: Vec<String>,
    about: String,
}

impl Paper {
    fn is_empty(&self) -> bool {
        self.title.is_empty() && self.people.is_empty() && self.place.is_empty()
    }

    fn row(self) -> Vec<Datum> {
        let mut where_ = self.volume;
        if !self.issue.is_empty() {
            where_ += &format!("({})", self.issue);
        }
        let [from, to] = self.pages;
        let pages = match to.is_empty() || to == from {
            true => from,
            false => format!("{from}–{to}"),
        };
        join(&mut where_, ": ", &pages);
        let year: String = self
            .year
            .chars()
            .take_while(|c| !matches!(c, '/' | ' '))
            .collect();
        let place = match self.place.is_empty() {
            true => self.press,
            false => self.place,
        };
        let about = Datum::text(self.about);
        [
            self.title,
            self.people.join("; "),
            year,
            place,
            where_,
            self.kind.to_owned(),
            self.doi,
            self.link,
            self.keys.join("; "),
        ]
        .into_iter()
        .map(Datum::text)
        .chain([about])
        .collect()
    }
}

/// 先写下来的算数。
fn first(to: &mut String, v: &str) {
    if to.is_empty() {
        v.clone_into(to);
    }
}

/// 各种写法的文献类型。
fn kind(s: &str) -> &'static str {
    let s = s.to_lowercase();
    let has = |all: &[&str]| all.iter().any(|w| s.contains(w));
    match () {
        () if matches!(&*s, "jour" | "j" | "mgzn" | "ejour" | "inpr") => t!("期刊论文"),
        () if matches!(&*s, "chap" | "ech") || has(&["section", "chapter"]) => t!("图书章节"),
        () if matches!(&*s, "conf" | "cpaper" | "c" | "s")
            || has(&["conference", "proceeding"]) =>
        {
            t!("会议论文")
        }
        () if matches!(&*s, "thes") || has(&["thesis", "dissertation"]) => t!("学位论文"),
        () if matches!(&*s, "rprt" | "gen_rprt") || has(&["report"]) => t!("报告"),
        () if matches!(&*s, "pat" | "p") || has(&["patent"]) => t!("专利"),
        () if matches!(&*s, "elec" | "web" | "blog") || has(&["web page", "electronic source"]) => {
            t!("网页")
        }
        () if matches!(&*s, "book" | "b" | "edbook" | "ebook") || has(&["book"]) => t!("图书"),
        () if has(&["journal", "article"]) => t!("期刊论文"),
        () => "",
    }
}

/// `TY  - JOUR` 一行一项，`ER  -` 是一篇的末尾。
fn ris(text: &str) -> Option<Vec<Vec<Datum>>> {
    let mut out = Vec::new();
    let mut now: Option<Paper> = None;
    let mut tag = String::new();
    for line in text.lines() {
        let line = line.trim_start_matches('\u{feff}');
        let head = line.get(..2).filter(|_| {
            let rest = line.get(2..).unwrap_or("").trim_start();
            rest.starts_with('-') && line.len() - rest.len() <= 5
        });
        let value = match head {
            Some(h) => {
                h.clone_into(&mut tag);
                line[2..].trim_start().trim_start_matches('-').trim()
            }
            // 接着上一行写的。
            None => line.trim(),
        };
        if tag == "TY" && head.is_some() {
            out.extend(now.take().map(Paper::row));
            now = Some(Paper {
                kind: kind(value),
                ..Paper::default()
            });
            continue;
        }
        let Some(p) = &mut now else { continue };
        if value.is_empty() && tag != "ER" {
            continue;
        }
        if head.is_none() {
            match &*tag {
                "AB" | "N2" => join(&mut p.about, " ", value),
                "TI" | "T1" => join(&mut p.title, " ", value),
                _ => {}
            }
            continue;
        }
        match &*tag {
            "ER" => out.extend(now.take().map(Paper::row)),
            "TI" | "T1" | "CT" => first(&mut p.title, value),
            "AU" | "A1" => p.people.push(value.to_owned()),
            "PY" | "Y1" | "DA" => first(&mut p.year, value),
            "JO" | "JF" | "T2" | "BT" | "JA" => first(&mut p.place, value),
            "PB" => first(&mut p.press, value),
            "VL" => first(&mut p.volume, value),
            "IS" => first(&mut p.issue, value),
            "SP" => first(&mut p.pages[0], value),
            "EP" => first(&mut p.pages[1], value),
            "DO" => first(&mut p.doi, value),
            "UR" => first(&mut p.link, value),
            "KW" => p.keys.push(value.to_owned()),
            "AB" | "N2" => first(&mut p.about, value),
            _ => {}
        }
    }
    out.extend(now.map(Paper::row));
    (!out.is_empty()).then_some(out)
}

/// `%0 Journal Article` 一行一项，空一行是下一篇。
fn enw(text: &str) -> Option<Vec<Vec<Datum>>> {
    let mut out = Vec::new();
    let mut now = Paper::default();
    let mut last = ' ';
    for line in text.lines() {
        let line = line.trim_start_matches('\u{feff}');
        let mut it = line.chars();
        let tagged = it.next() == Some('%');
        if !tagged {
            if last == 'X' && !line.trim().is_empty() {
                join(&mut now.about, " ", line.trim());
            }
            continue;
        }
        last = it.next().unwrap_or(' ');
        let v = it.as_str().trim();
        match last {
            '0' => {
                if !now.is_empty() {
                    out.push(std::mem::take(&mut now).row());
                }
                now.kind = kind(v);
            }
            'T' => first(&mut now.title, v),
            'A' => now.people.push(v.to_owned()),
            'D' => first(&mut now.year, v),
            'J' | 'B' => first(&mut now.place, v),
            'I' => first(&mut now.press, v),
            'V' => first(&mut now.volume, v),
            'N' => first(&mut now.issue, v),
            'P' => first(&mut now.pages[0], v),
            'R' => first(&mut now.doi, v),
            'U' => first(&mut now.link, v),
            'K' => now.keys.push(v.to_owned()),
            'X' => first(&mut now.about, v),
            _ => {}
        }
    }
    if !now.is_empty() {
        out.push(now.row());
    }
    (!out.is_empty()).then_some(out)
}

/// 每项一行，长的接着写在后面缩进的几行里。`wide` 是标签占几个字。
fn tagged(text: &str, wide: usize, mut each: impl FnMut(&str, String)) {
    let mut now: Option<(String, String)> = None;
    for line in text.lines() {
        let line = line.trim_start_matches('\u{feff}');
        if line.starts_with(' ') && !line.trim().is_empty() {
            if let Some(n) = &mut now {
                // 几位作者各写一行，后面分得开。
                n.1.push('\n');
                n.1.push_str(line.trim());
            }
            continue;
        }
        if let Some((tag, v)) = now.take() {
            each(&tag, v);
        }
        let (Some(tag), Some(v)) = (line.get(..wide), line.get(wide..)) else {
            // 只有标签、后面没有字的。
            if !line.trim().is_empty() {
                now = Some((line.trim().to_owned(), String::new()));
            }
            continue;
        };
        let v = v.trim_start().trim_start_matches('-').trim();
        now = Some((tag.trim().to_owned(), v.to_owned()));
    }
    if let Some((tag, v)) = now {
        each(&tag, v);
    }
}

fn one_line(v: &str) -> String {
    v.replace('\n', " ")
}

fn nbib(text: &str) -> Option<Vec<Vec<Datum>>> {
    let mut out = Vec::new();
    let mut now = Paper::default();
    // 有全名的用全名。
    let mut full = false;
    tagged(text, 4, |tag, v| match tag {
        "PMID" => {
            if !now.is_empty() {
                out.push(std::mem::take(&mut now).row());
            }
            full = false;
        }
        "TI" => first(&mut now.title, &one_line(&v)),
        "FAU" => {
            if !full {
                now.people.clear();
            }
            full = true;
            now.people.push(v);
        }
        "AU" if !full => now.people.push(v),
        "DP" => first(&mut now.year, &v),
        "JT" => v.clone_into(&mut now.place),
        "TA" => first(&mut now.place, &v),
        "VI" => first(&mut now.volume, &v),
        "IP" => first(&mut now.issue, &v),
        "PG" => first(&mut now.pages[0], &v),
        "PT" if now.kind.is_empty() => now.kind = kind(&v),
        "AID" | "LID" => {
            if let Some(d) = v.strip_suffix("[doi]") {
                first(&mut now.doi, d.trim());
            }
        }
        "OT" | "MH" => now.keys.push(v),
        "AB" => first(&mut now.about, &one_line(&v)),
        _ => {}
    });
    if !now.is_empty() {
        out.push(now.row());
    }
    (!out.is_empty()).then_some(out)
}

fn ciw(text: &str) -> Option<Vec<Vec<Datum>>> {
    let mut out = Vec::new();
    let mut now = Paper::default();
    tagged(text, 3, |tag, v| match tag {
        "PT" => now.kind = kind(&v),
        "ER" => {
            if !now.is_empty() {
                out.push(std::mem::take(&mut now).row());
            }
        }
        "TI" => first(&mut now.title, &one_line(&v)),
        "AF" => now.people = v.lines().map(str::to_owned).collect(),
        "AU" if now.people.is_empty() => {
            now.people = v.lines().map(str::to_owned).collect();
        }
        "PY" => first(&mut now.year, &v),
        "SO" => first(&mut now.place, &one_line(&v)),
        "PU" => first(&mut now.press, &one_line(&v)),
        "VL" => first(&mut now.volume, &v),
        "IS" => first(&mut now.issue, &v),
        "BP" => first(&mut now.pages[0], &v),
        "EP" => first(&mut now.pages[1], &v),
        "DI" => first(&mut now.doi, &v),
        "DE" => now.keys.push(one_line(&v)),
        "AB" => first(&mut now.about, &one_line(&v)),
        _ => {}
    });
    if !now.is_empty() {
        out.push(now.row());
    }
    (!out.is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 名字和一行行的字，表头在最前。
    type Shown = (String, Vec<Vec<String>>);

    fn table(name: &str, b: &[u8]) -> (String, Vec<Shown>) {
        let source = Arc::new(Source::from_vec(name, b.to_vec()));
        let (what, list, _) = open(&source, "a".into()).unwrap().unwrap();
        let one = |(name, r): (String, Box<dyn Records>)| {
            let n = r.heads().len();
            let mut all = vec![r.heads().to_vec()];
            let rows = r.read(0, 1000, 0..n, false);
            let cell = |d: Datum| d.text;
            all.extend(rows.into_iter().map(|r| r.into_iter().map(cell).collect()));
            (name, all)
        };
        (what, list.into_iter().map(one).collect())
    }

    #[test]
    fn gettext() {
        let po = r##"msgid ""
msgstr "Content-Type: text/plain; charset=UTF-8\n"

# from the menu
#: src/a.c:12 src/b.c:3
msgctxt "menu"
msgid "Open"
msgstr "打开"

#, fuzzy, c-format
msgid "%d file"
msgid_plural "%d files"
msgstr[0] "%d 个"
msgstr[1] ""
"%d 个文件"
msgid "A \"b\"\n"
"c"
msgstr ""

#~ msgid "gone"
#~ msgstr "没了"
"##;
        let (what, t) = table("a.po", po.as_bytes());
        assert_eq!(what, extent("PO", 3, 6));
        let rows = &t[0].1;
        assert_eq!(rows[0].len(), 6);
        assert_eq!(
            rows[1],
            [
                "Open",
                "打开",
                "",
                "menu",
                "from the menu",
                "src/a.c:12 src/b.c:3"
            ]
        );
        assert_eq!(
            rows[2][..3],
            ["%d file\n%d files", "%d 个\n%d 个文件", "待核对"]
        );
        assert_eq!(rows[3][..3], ["A \"b\"\nc", "", "未翻译"]);
        assert_eq!(rows.len(), 4);

        let mut mo = Vec::new();
        for v in [
            0x9504_12DE_u32,
            0,
            2,
            28,
            44,
            0,
            0,
            0,
            60,
            9,
            61,
            0,
            60,
            6,
            71,
        ] {
            mo.extend(v.to_le_bytes());
        }
        mo.extend("\0menu\u{4}Open\0打开\0".as_bytes());
        let (_, t) = table("a.mo", &mo);
        assert_eq!(t[0].1[1], ["Open", "打开", "menu"]);
        for n in 0..mo.len() {
            let _ = compiled(&mo[..n]);
        }
    }

    #[test]
    fn xml_kinds() {
        let one = br#"<xliff version="1.2"><file original="src/ui.html"><body><group>
<trans-unit id="7" resname="ok"><source>Press <g id="1">OK</g><x id="2"/></source>
<target state="needs-review-translation">Dr&#252;cken</target><note>button</note></trans-unit></group></body></file>
<file original="b.txt"><body><trans-unit id="1"><source>b</source></trans-unit></body></file></xliff>"#;
        let (_, t) = table("a.xlf", one);
        assert_eq!((&*t[0].0, &*t[1].0), ("ui.html", "b.txt"));
        assert_eq!(
            t[0].1[1],
            ["Press OK{2}", "Dr\u{fc}cken", "待核对", "ok", "button", "7"]
        );
        let two = br#"<xliff version="2.0" srcLang="en"><file id="f1"><unit id="u"><notes><note>n</note></notes>
<segment><source>One.</source><target>Un.</target></segment><segment><source>Two.</source></segment></unit></file></xliff>"#;
        let rows = table("a.xliff", two).1.remove(0).1;
        assert_eq!(rows[1], ["One.", "Un.", "", "n", "u"]);
        assert_eq!(rows[2], ["Two.", "", "未翻译", "n", "u"]);
        let tmx = br#"<tmx version="1.4"><header srclang="en"/><body><tu><tuv xml:lang="de"><seg>Ja</seg></tuv>
<tuv xml:lang="EN"><seg>Yes</seg></tuv></tu><tu><tuv xml:lang="fr"><seg>Non</seg></tuv></tu></body></tmx>"#;
        let rows = table("a.tmx", tmx).1.remove(0).1;
        assert_eq!(
            rows,
            [
                vec!["en", "de", "fr"],
                vec!["Yes", "Ja", ""],
                vec!["", "", "Non"]
            ]
        );
        let ts = br#"<?xml version="1.0"?><!DOCTYPE TS><TS version="2.1"><context><name>Main</name>
<message numerus="yes"><location filename="m.cpp" line="4"/><source>%n day(s)</source><translation>
<numerusform>%n Tag</numerusform><numerusform>%n Tage</numerusform></translation></message>
<message><source>old</source><translation type="vanished">alt</translation></message></context></TS>"#;
        assert!(is_qt(ts) && !is_qt(b"export const TS = 1"));
        let rows = table("a.ts", ts).1.remove(0).1;
        assert_eq!(rows[1], ["%n day(s)", "%n Tag\n%n Tage", "Main", "m.cpp:4"]);
        assert_eq!(rows.len(), 2);
        let resx = br#"<root><data name="Hi" xml:space="preserve"><value>Hello</value><comment>c</comment></data>
<data name="Icon" type="x" mimetype="application/x-microsoft.net.object.bytearray.base64"><value>AAAA</value></data></root>"#;
        let rows = table("a.resx", resx).1.remove(0).1;
        assert_eq!(rows[1], ["Hi", "Hello", "c"]);
        assert!(rows[2][1].starts_with("[application/"));
        let apple = "/* A note */\n\"a \\\"b\\\"\" = \"x\\ny\";\nplain = \"\\U4E2D\"; // end\n";
        let rows = table("a.strings", apple.as_bytes()).1.remove(0).1;
        assert_eq!(rows[1], ["a \"b\"", "x\ny", "A note"]);
        assert_eq!(rows[2][1], "\u{4e2d}");
    }

    #[test]
    fn references() {
        let ris = "TY  - JOUR\nAU  - Lee, A.\nAU  - Chen, B.\nTI  - On tides\nPY  - 2020/05/01\nJO  - Sea\nVL  - 4\nIS  - 2\nSP  - 10\nEP  - 19\nDO  - 10.1/x\nAB  - First\nsecond line\nER  - \n\nTY  - THES\nT1  - A thesis\nPB  - Uni\nER  - \n";
        let rows = table("a.ris", ris.as_bytes()).1.remove(0).1;
        assert_eq!(
            rows[1],
            [
                "On tides",
                "Lee, A.; Chen, B.",
                "2020",
                "Sea",
                "4(2): 10–19",
                "期刊论文",
                "10.1/x",
                "First second line"
            ]
        );
        assert_eq!(rows[2][3], "Uni");
        let enw = "%0 Book Section\n%A Lee, A.\n%T Tides\n%B The sea\n%D 1999\n%P 1-9\n\n%0 Patent\n%T A pump\n";
        let rows = table("a.enw", enw.as_bytes()).1.remove(0).1;
        assert_eq!(
            rows[1],
            ["Tides", "Lee, A.", "1999", "The sea", "1-9", "图书章节"]
        );
        assert_eq!(rows[2][5], "专利");
        let nbib = "PMID- 1\nDP  - 2001 Jan\nTI  - A long\n      title.\nAID - 10.1/y [doi]\nFAU - Lee, Ann\nAU  - Lee A\nPT  - Journal Article\nJT  - The journal\nTA  - J\n\nPMID- 2\nTI  - Next\nAU  - Wu C\n";
        let rows = table("a.nbib", nbib.as_bytes()).1.remove(0).1;
        assert_eq!(
            rows[1],
            [
                "A long title.",
                "Lee, Ann",
                "2001",
                "The journal",
                "期刊论文",
                "10.1/y"
            ]
        );
        assert_eq!(rows[2][1], "Wu C");
        let ciw = "FN Clarivate\nVR 1.0\nPT J\nAU Lee, A\n   Chen, B\nTI Long\n   title\nSO SEA\nPY 2003\nBP 3\nEP 5\nER\n\nEF\n";
        let rows = table("a.ciw", ciw.as_bytes()).1.remove(0).1;
        assert_eq!(
            rows[1],
            [
                "Long title",
                "Lee, A; Chen, B",
                "2003",
                "SEA",
                "3–5",
                "期刊论文"
            ]
        );
        // 不是题录的照原文显示。
        let other = Arc::new(Source::from_vec("a.ris", b"hello there".to_vec()));
        assert!(open(&other, "a".into()).is_none());
    }
}
