//! SNB：盛大 Bambook 的书。一堆小文件，XML 合在一起用 bzip2 分块压缩，图片原样放着。

use std::collections::HashMap;
use std::fmt::Write;

use specular_epub::{HtmlDoc, HtmlSection};

use super::{PLAIN, bzip, unzip};
use crate::office::xml::{El, escape, parse};

const MAGIC: &[u8] = b"SNBP000B";
const BLOCK: usize = 0x8000;

pub fn sniff(b: &[u8]) -> bool {
    b.starts_with(MAGIC)
}

fn u4(b: &[u8], at: usize) -> usize {
    b.get(at..at + 4)
        .map_or(0, |v| u32::from_be_bytes([v[0], v[1], v[2], v[3]]) as usize)
}

/// 里面的文件：名字和内容。
fn files(b: &[u8]) -> Option<HashMap<String, Vec<u8>>> {
    let (count, packed) = (u4(b, 20), u4(b, 28));
    let (raw, plain) = (u4(b, 32), u4(b, 36));
    let list = unzip(b.get(44..44 + packed)?);
    let names: Vec<&[u8]> = list
        .get(count.checked_mul(12)?..)?
        .split(|c| *c == 0)
        .collect();
    let end = b.len().checked_sub(16).filter(|e| b[e + 8..] == *MAGIC)?;
    let (size, from) = (u4(b, end), u4(b, end + 4));
    let tail = unzip(b.get(from..from.checked_add(size)?)?);
    let (skip, blocks) = (raw.div_ceil(BLOCK), plain.div_ceil(BLOCK));
    let place = |i: usize| {
        if i < blocks {
            u4(&tail, 4 * (skip + i))
        } else {
            from
        }
    };
    let mut text = Vec::new();
    for i in 0..blocks {
        let d = b.get(place(i)..place(i + 1)).unwrap_or_default();
        let want = BLOCK.min(plain - i * BLOCK);
        let mut part = if d.starts_with(b"BZh") {
            bzip::unpack(d, want)
        } else {
            d.to_vec()
        };
        // 坏了一块的，后面的还要对得上。
        part.resize(want, b' ');
        text.extend(part);
    }
    let (mut in_raw, mut in_text) = (44 + packed, 0);
    let mut out = HashMap::new();
    for (i, name) in names.iter().enumerate().take(count) {
        let (kind, size) = (u4(&list, 12 * i), u4(&list, 12 * i + 8));
        let (from, at) = if kind & 0x4000_0000 != 0 {
            (&text[..], &mut in_text)
        } else {
            (b, &mut in_raw)
        };
        let d = from.get(*at..*at + size).unwrap_or_default().to_vec();
        *at += size;
        out.insert(
            String::from_utf8_lossy(name)
                .replace('\\', "/")
                .to_lowercase(),
            d,
        );
    }
    Some(out)
}

pub fn read(b: &[u8]) -> Option<HtmlDoc> {
    let files = files(b)?;
    let xml = |name: &str| -> Option<El> { parse(&String::from_utf8_lossy(files.get(name)?)) };
    let mut doc = HtmlDoc {
        css: PLAIN.to_owned(),
        ..HtmlDoc::default()
    };
    if let Some(m) = xml("snbf/book.snbf") {
        let one = |n: &str| m.find(n).map(|e| e.words().trim().to_owned());
        doc.title = one("name").unwrap_or_default();
        doc.authors = one("author")
            .filter(|a| !a.is_empty())
            .into_iter()
            .collect();
        doc.language = one("language").filter(|l| !l.is_empty());
        if let Some(c) = one("cover").filter(|c| !c.is_empty()) {
            picture(&files, &c, &mut doc);
            doc.sections.push(super::umd::picture(&plain(&c)));
        }
    }
    let toc = xml("snbf/toc.snbf")?;
    let mut list = Vec::new();
    toc.find_all("chapter", &mut list);
    for (i, c) in list.into_iter().enumerate() {
        let Some(src) = c.at("src") else { continue };
        let path = format!("snbc/{}", src.to_lowercase());
        let Some(x) = xml(&path) else { continue };
        let title = c.words().trim().to_owned();
        let mut s = HtmlSection {
            body: format!("<h2 id=\"c{i}\">{}</h2>", escape(&title)),
            headings: vec![(title.clone(), format!("c{i}"), 0)],
        };
        let mut first = true;
        for k in x.find("body").iter().flat_map(|b| &b.kids) {
            let words = k.words();
            let words = words.trim_matches(|c: char| c.is_whitespace());
            match &*k.name {
                "text" if std::mem::take(&mut first) && words == title => {}
                "text" => {
                    let _ = write!(s.body, "<p>{}</p>", escape(words));
                }
                "img" => {
                    picture(&files, words, &mut doc);
                    s.body.push_str(&super::umd::picture(&plain(words)).body);
                }
                _ => {}
            }
        }
        doc.sections.push(s);
    }
    Some(doc)
}

/// 图片的名字，去掉不能写进网址的。
fn plain(name: &str) -> String {
    let ok = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_');
    name.to_lowercase()
        .chars()
        .map(|c| if ok(c) { c } else { '_' })
        .collect()
}

fn picture(files: &HashMap<String, Vec<u8>>, name: &str, doc: &mut HtmlDoc) {
    let to = plain(name);
    if doc.pictures.iter().any(|p| p.0 == to) {
        return;
    }
    let low = name.to_lowercase();
    let d = files
        .get(&format!("snbc/images/{low}"))
        .or_else(|| files.get(&format!("snbc/{low}")));
    if let Some(d) = d {
        doc.pictures.push((to, d.clone()));
    }
}
