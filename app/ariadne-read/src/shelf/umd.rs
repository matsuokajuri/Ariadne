//! UMD：以前手机上看的书，有文字的和漫画两种。
//!
//! 一段段地排着：`#` 开头的说明是什么，`$` 开头的是数据，两者用一个随机的编号对上。

use std::collections::HashMap;

use specular_epub::{HtmlDoc, HtmlSection};

use super::{MOST, PLAIN, chapter, unzip, wide};

const MAGIC: [u8; 4] = [0x89, 0x9B, 0x9A, 0xDE];

pub fn sniff(b: &[u8]) -> bool {
    b.starts_with(&MAGIC)
}

fn u2(b: &[u8], at: usize) -> usize {
    b.get(at..at + 2)
        .map_or(0, |v| usize::from(u16::from_le_bytes([v[0], v[1]])))
}

fn u4(b: &[u8], at: usize) -> usize {
    u2(b, at) | u2(b, at + 2) << 16
}

pub fn read(b: &[u8]) -> Option<HtmlDoc> {
    let mut doc = HtmlDoc {
        css: PLAIN.to_owned(),
        ..HtmlDoc::default()
    };
    let (mut comic, mut cover) = (false, None);
    let mut kinds: HashMap<usize, usize> = HashMap::new();
    let (mut starts, mut titles) = (Vec::new(), Vec::new());
    let mut text: Vec<u8> = Vec::new();
    let mut pictures: Vec<Vec<u8>> = Vec::new();
    let mut at = 4;
    while let Some(mark) = b.get(at) {
        match mark {
            b'#' => {
                let (kind, size) = (u2(b, at + 1), usize::from(*b.get(at + 4)?).max(5));
                let d = b.get(at + 5..at + size).unwrap_or_default();
                match kind {
                    1 => comic = d.first() == Some(&2),
                    2 => doc.title = wide(d).trim().to_owned(),
                    3 => doc.authors = vec![wide(d).trim().to_owned()],
                    0x82 => {
                        kinds.insert(u4(d, 1), kind);
                    }
                    0x87 => {
                        kinds.insert(u4(d, 2), kind);
                    }
                    0x81 | 0x83 | 0x84 => {
                        kinds.insert(u4(d, 0), kind);
                    }
                    _ => {}
                }
                at += size;
            }
            b'$' => {
                let (id, size) = (u4(b, at + 1), u4(b, at + 5).max(9));
                let d = &b[(at + 9).min(b.len())..(at + size).min(b.len())];
                match kinds.get(&id) {
                    Some(0x82) => cover = Some(d.to_vec()),
                    Some(0x83) => starts = (0..d.len() / 4).map(|i| u4(d, 4 * i)).collect(),
                    Some(0x84) => {
                        let mut at = 0;
                        while let Some(n) = d.get(at) {
                            let n = usize::from(*n);
                            titles.push(wide(d.get(at + 1..at + 1 + n).unwrap_or_default()));
                            at += 1 + n;
                        }
                    }
                    Some(_) => {}
                    None if comic => pictures.push(d.to_vec()),
                    None if text.len() < MOST as usize => text.extend(unzip(d)),
                    None => {}
                }
                at += size;
            }
            // 坏了一段：找下一个像样的开头。
            _ => at += 1,
        }
    }
    if let Some(c) = cover.filter(|c| !c.is_empty()) {
        doc.pictures.push(("cover".to_owned(), c));
        doc.sections.push(picture("cover"));
    }
    if comic {
        // 一页一幅，占满宽度。
        doc.css += ".pic img{width:100%}";
        for (i, p) in pictures.into_iter().enumerate() {
            let name = format!("p{i}");
            doc.pictures.push((name.clone(), p));
            let mut s = picture(&name);
            if let Some(k) = starts.iter().position(|s| *s == i) {
                s.body = format!("<div id=\"c{k}\"></div>{}", s.body);
                if let Some(t) = titles.get(k) {
                    s.headings.push((t.clone(), format!("c{k}"), 0));
                }
            }
            doc.sections.push(s);
        }
        return Some(doc);
    }
    starts.retain(|s| *s <= text.len());
    if starts.first() != Some(&0) {
        starts.insert(0, 0);
        titles.insert(0, String::new());
    }
    for (i, from) in starts.iter().enumerate() {
        let to = starts.get(i + 1).copied().unwrap_or(text.len());
        let part = wide(text.get(*from..to.max(*from)).unwrap_or_default());
        let title = titles.get(i).map_or("", String::as_str);
        if !(title.is_empty() && part.trim().is_empty()) {
            doc.sections.push(chapter(title, &part, i));
        }
    }
    Some(doc)
}

pub fn picture(name: &str) -> HtmlSection {
    HtmlSection {
        body: format!("<div class=\"pic\"><img src=\"images/{name}\" alt=\"\"/></div>"),
        headings: Vec::new(),
    }
}
