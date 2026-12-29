//! 掌上电脑时代的书：Psion 的 TCR，Palm 上的 zTXT、eReader（Peanut Press）和 Plucker。

use std::collections::HashMap;
use std::fmt::Write;
use std::sync::Arc;

use specular_core::Source;
use specular_epub::{HtmlDoc, HtmlSection};
use specular_textdoc::Charset;

use super::{MOST, PLAIN, chapter, decoded, unzip};
use crate::coding;
use crate::office::xml::escape;

/// 买来的书带着密码。
pub struct Locked;

const TCR: &[u8] = b"!!8-Bit!!";

pub fn sniff(b: &[u8]) -> bool {
    b.starts_with(TCR) || matches!(b.get(60..68), Some(b"zTXTGPlm" | b"PNRdPPrs" | b"DataPlkr"))
}

pub fn u2(b: &[u8], at: usize) -> usize {
    b.get(at..at + 2)
        .map_or(0, |v| usize::from(u16::from_be_bytes([v[0], v[1]])))
}

pub fn u4(b: &[u8], at: usize) -> usize {
    u2(b, at) << 16 | u2(b, at + 2)
}

/// Palm 的数据库里一条条记录。
pub fn records(b: &[u8]) -> Vec<&[u8]> {
    let at: Vec<usize> = (0..u2(b, 76))
        .map(|i| u4(b, 78 + 8 * i).min(b.len()))
        .chain([b.len()])
        .collect();
    at.windows(2)
        .map(|w| b.get(w[0]..w[1]).unwrap_or_default())
        .collect()
}

pub fn read(source: &Arc<Source>) -> Result<Option<HtmlDoc>, Locked> {
    let b = source.bytes();
    if b.starts_with(TCR) {
        return Ok(Some(whole(name(source), &decoded(source, &tcr(b)), &[])));
    }
    let list = records(b);
    let title = b[..32].split(|c| *c == 0).next().unwrap_or_default();
    let title = Charset::Legacy(encoding_rs::WINDOWS_1252)
        .decode(title)
        .into_owned();
    match &b[60..68] {
        b"zTXTGPlm" => Ok(ztxt(source, &list, title)),
        b"PNRdPPrs" => ereader(source, &list, title),
        _ => Ok(plucker(&list, title)),
    }
}

fn name(source: &Source) -> String {
    let stem = source.path().file_stem();
    stem.map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// 一整份文字，按书签（从第几个字节起，叫什么）分章。
fn whole(title: String, text: &str, marks: &[(usize, String)]) -> HtmlDoc {
    let mut doc = HtmlDoc {
        title,
        css: PLAIN.to_owned(),
        ..HtmlDoc::default()
    };
    // 太长的一章排起来慢，隔一段换一章。
    const LONG: usize = 200_000;
    let mut cuts: Vec<(usize, &str)> = marks.iter().map(|m| (m.0, m.1.as_str())).collect();
    cuts.sort_by_key(|c| c.0);
    if cuts.first().is_none_or(|c| c.0 > 0) {
        cuts.insert(0, (0, ""));
    }
    let snap = |mut at: usize| {
        while at < text.len() && !text.is_char_boundary(at) {
            at += 1;
        }
        at.min(text.len())
    };
    for (i, (from, title)) in cuts.iter().enumerate() {
        let to = snap(cuts.get(i + 1).map_or(text.len(), |c| c.0));
        let (mut from, mut title) = (snap(*from), *title);
        while from < to {
            let end = text[from..to]
                .match_indices('\n')
                .map(|(i, _)| from + i + 1)
                .find(|e| e - from >= LONG)
                .unwrap_or(to);
            doc.sections
                .push(chapter(title, &text[from..end], doc.sections.len()));
            (from, title) = (end, "");
        }
    }
    doc
}

/// 前面是 256 个词，正文每个字节是一个词。
fn tcr(b: &[u8]) -> Vec<u8> {
    let mut at = TCR.len();
    let mut words: Vec<&[u8]> = Vec::with_capacity(256);
    for _ in 0..256 {
        let n = b.get(at).map_or(0, |v| usize::from(*v));
        words.push(b.get(at + 1..at + 1 + n).unwrap_or_default());
        at += 1 + n;
    }
    let mut out = Vec::new();
    for c in b.get(at..).unwrap_or_default() {
        out.extend_from_slice(words[usize::from(*c)]);
        if out.len() > MOST as usize {
            break;
        }
    }
    out
}

fn ztxt(source: &Arc<Source>, list: &[&[u8]], title: String) -> Option<HtmlDoc> {
    let head = list.first()?;
    let (count, marks, mark_at) = (u2(head, 2), u2(head, 10), u2(head, 12));
    let packed: Vec<u8> = list.get(1..=count.min(list.len() - 1))?.concat();
    let raw = unzip(&packed);
    let text = decoded(source, &raw);
    // 书签按原来的字节数，换成转码以后的位置。
    let set = coding::picked(source);
    let marks: Vec<(usize, String)> = list
        .get(mark_at)
        .into_iter()
        .filter(|_| mark_at > 0)
        .flat_map(|m| m.as_chunks::<24>().0.iter().take(marks))
        .map(|m| {
            let before = raw.get(..u4(m, 0)).unwrap_or_default();
            let words = m[4..].split(|c| *c == 0).next().unwrap_or_default();
            let set = set.unwrap_or(Charset::Legacy(encoding_rs::WINDOWS_1252));
            let at = if text.len() == raw.len() {
                before.len()
            } else {
                decoded(source, before).len()
            };
            (at, set.decode(words).into_owned())
        })
        .collect();
    Some(whole(title, &text, &marks))
}

/// PalmDoc 的压缩：往回照抄，或者一个空格带一个字。
pub fn doc(b: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::with_capacity(4096);
    let mut it = b.iter().copied();
    while let Some(c) = it.next() {
        match c {
            1..=8 => out.extend(it.by_ref().take(c.into())),
            0x80..=0xBF => {
                let v = usize::from(c) << 8 | usize::from(it.next().unwrap_or(0));
                let (back, n) = ((v & 0x3FFF) >> 3, (v & 7) + 3);
                if back == 0 || back > out.len() {
                    continue;
                }
                for _ in 0..n {
                    out.push(out[out.len() - back]);
                }
            }
            0xC0..=0xFF => out.extend([b' ', c ^ 0x80]),
            _ => out.push(c),
        }
    }
    out
}

fn ereader(source: &Arc<Source>, list: &[&[u8]], title: String) -> Result<Option<HtmlDoc>, Locked> {
    let Some(head) = list.first().filter(|h| h.len() >= 54) else {
        return Ok(None);
    };
    let packed = match u2(head, 0) {
        2 => doc,
        10 => unzip as fn(&[u8]) -> Vec<u8>,
        _ => return Err(Locked),
    };
    let texts = u2(head, 12).saturating_sub(1);
    let raw: Vec<u8> = list
        .iter()
        .skip(1)
        .take(texts)
        .flat_map(|r| packed(r))
        .collect();
    let set = coding::picked(source).unwrap_or(Charset::Legacy(encoding_rs::WINDOWS_1252));
    coding::note(source, source, set.name());
    let mut out = HtmlDoc {
        title,
        css: PLAIN.to_owned() + ".u{text-decoration:underline}.k{font-variant:small-caps}",
        ..HtmlDoc::default()
    };
    // 图片：开头写着名字。
    let from = u2(head, 40);
    let to = u2(head, 44).max(from);
    for r in list.iter().take(to).skip(from.max(1)) {
        if !r.starts_with(b"PNG ") {
            continue;
        }
        let name = r.get(4..36).unwrap_or_default();
        let name = name.split(|c| *c == 0).next().unwrap_or_default();
        if let Some(d) = r.get(62..) {
            out.pictures
                .push((safe(&String::from_utf8_lossy(name)), d.to_vec()));
        }
    }
    out.sections = pml(&set.decode(&raw));
    // 脚注：一条记录是编号的列表，后面每条一个记录。
    for (at, n) in [(48, 28), (50, 30)] {
        let (from, count) = (u2(head, at), u2(head, n));
        if from == 0 || count == 0 {
            continue;
        }
        let Some(ids) = list.get(from) else { continue };
        // 每个编号前面有两个字节的位置，后面以 0 结尾。
        let ids: Vec<String> = ids
            .split(|c| *c == 0)
            .filter(|s| !s.is_empty())
            .map(|s| {
                String::from_utf8_lossy(s)
                    .chars()
                    .filter(|c| !c.is_control())
                    .collect()
            })
            .collect();
        for (i, r) in list.iter().skip(from + 1).take(count).enumerate() {
            let words = set.decode(&packed(r)).into_owned();
            let id = ids.get(i).cloned().unwrap_or_default();
            for mut s in pml(&words) {
                s.body = format!("<div id=\"{}\">{}</div>", escape(&id), s.body);
                out.sections.push(s);
            }
        }
    }
    Ok(Some(out))
}

fn safe(name: &str) -> String {
    let ok = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_');
    name.chars().map(|c| if ok(c) { c } else { '_' }).collect()
}

/// eReader 的标记（PML）：反斜线加一个字母，成对的开和关写法一样。
fn pml(text: &str) -> Vec<HtmlSection> {
    let mut out = Vec::new();
    let mut s = HtmlSection::default();
    // 开着的行内标记，和这一段靠哪边。
    let mut open = Vec::new();
    let mut side = "";
    let mut line = String::new();
    let mut heads = 0;
    let mut head: Option<(u32, String)> = None;
    let mut rest = text;
    // 引号里的一段。
    fn quoted(rest: &mut &str) -> String {
        let Some(s) = rest.strip_prefix("=\"") else {
            return String::new();
        };
        let end = s.find('"').unwrap_or(s.len());
        let v = s[..end].to_owned();
        *rest = s.get(end + 1..).unwrap_or("");
        v
    }
    let end = |line: &mut String, open: &[Mark], side: &str, body: &mut String| {
        shut(open, line);
        let empty = line.trim().is_empty();
        let _ = write!(
            body,
            "<p{side}>{}</p>",
            if empty { "\u{a0}" } else { line.as_str() }
        );
        line.clear();
        for o in open {
            let _ = write!(line, "<{}>", o.1);
        }
    };
    while let Some(c) = rest.chars().next() {
        rest = &rest[c.len_utf8()..];
        if c != '\\' {
            match c {
                '\n' => end(&mut line, &open, side, &mut s.body),
                '\r' => {}
                c => {
                    line.push_str(&escape(c.encode_utf8(&mut [0; 4])));
                    if let Some(h) = &mut head {
                        h.1.push(c);
                    }
                }
            }
            continue;
        }
        let Some(k) = rest.chars().next() else { break };
        rest = &rest[k.len_utf8()..];
        match k {
            'p' => {
                if !line.trim().is_empty() {
                    end(&mut line, &open, side, &mut s.body);
                }
                if !s.body.is_empty() {
                    out.push(std::mem::take(&mut s));
                }
            }
            'x' | 'X' => {
                let level = if k == 'X' {
                    let d = rest.chars().next().and_then(|d| d.to_digit(10));
                    rest = rest.get(1..).unwrap_or("");
                    d.unwrap_or(0)
                } else {
                    0
                };
                match head.take() {
                    None => {
                        if k == 'x' && !(s.body.is_empty() && line.trim().is_empty()) {
                            end(&mut line, &open, side, &mut s.body);
                            out.push(std::mem::take(&mut s));
                        }
                        heads += 1;
                        let _ = write!(line, "<span id=\"h{heads}\"></span>");
                        head = Some((level, String::new()));
                    }
                    Some((level, words)) => {
                        let words = words.trim().to_owned();
                        s.headings.push((words, format!("h{heads}"), level));
                    }
                }
                toggle(&mut open, &mut line, 'x', tag('b'));
            }
            'C' => {
                rest = rest.get(1..).unwrap_or("");
                let v = quoted(&mut rest);
                heads += 1;
                let _ = write!(line, "<span id=\"h{heads}\"></span>");
                s.headings.push((v, format!("h{heads}"), 0));
            }
            'c' | 'r' => {
                let on = if k == 'c' {
                    " style=\"text-align:center;text-indent:0\""
                } else {
                    " style=\"text-align:right;text-indent:0\""
                };
                if side.is_empty() {
                    side = on;
                } else {
                    if !line.trim().is_empty() {
                        end(&mut line, &open, side, &mut s.body);
                    }
                    side = "";
                }
            }
            'i' | 'u' | 'o' | 'b' | 'B' | 'k' | 'l' => toggle(&mut open, &mut line, k, tag(k)),
            'S' => {
                let k = match rest.chars().next() {
                    Some('p') => 'p',
                    Some('b') => '_',
                    // `\Sd="…"` 是边栏的链接。
                    _ => 'd',
                };
                rest = rest.get(1..).unwrap_or("");
                if k == 'd' {
                    let to = quoted(&mut rest);
                    toggle(&mut open, &mut line, 'a', &link(&to));
                } else {
                    toggle(&mut open, &mut line, k, tag(k));
                }
            }
            'q' | 'F' => {
                if k == 'F' {
                    rest = rest.strip_prefix('n').unwrap_or(rest);
                }
                let to = quoted(&mut rest);
                toggle(&mut open, &mut line, 'a', &link(to.trim_start_matches('#')));
            }
            'Q' => {
                let id = quoted(&mut rest);
                let _ = write!(line, "<span id=\"{}\"></span>", escape(&id));
            }
            'm' => {
                let name = quoted(&mut rest);
                let _ = write!(line, "<img src=\"images/{}\" alt=\"\"/>", safe(&name));
            }
            'w' => {
                quoted(&mut rest);
                line.push_str("<hr/>");
            }
            'T' => {
                quoted(&mut rest);
                line.push('\u{2003}');
            }
            'a' => {
                let n = rest.get(..3).and_then(|v| v.parse::<u8>().ok());
                rest = rest.get(3..).unwrap_or("");
                if let Some(n) = n {
                    let s = Charset::Legacy(encoding_rs::WINDOWS_1252)
                        .decode(&[n])
                        .into_owned();
                    line.push_str(&escape(&s));
                }
            }
            'U' => {
                let n = rest.get(..4).and_then(|v| u32::from_str_radix(v, 16).ok());
                rest = rest.get(4..).unwrap_or("");
                line.extend(n.and_then(char::from_u32));
            }
            '\\' => line.push('\\'),
            // 看不见的注释。
            'v' => rest = rest.find("\\v").map_or("", |i| &rest[i + 2..]),
            _ => {}
        }
    }
    if !line.trim().is_empty() {
        end(&mut line, &open, side, &mut s.body);
    }
    if !s.body.is_empty() {
        out.push(s);
    }
    out
}

fn tag(k: char) -> &'static str {
    match k {
        'i' => "i",
        'u' => "span class=\"u\"",
        'k' => "span class=\"k\"",
        'l' => "big",
        'o' => "s",
        'p' => "sup",
        '_' => "sub",
        _ => "b",
    }
}

/// 开着的标记：哪一种，标签怎么写。
type Mark = (char, String);

fn link(to: &str) -> String {
    format!("a href=\"#{}\"", escape(to))
}

/// 从里到外都关上。
fn shut(open: &[Mark], line: &mut String) {
    for o in open.iter().rev() {
        let _ = write!(line, "</{}>", o.1.split(' ').next().unwrap_or("b"));
    }
}

/// 开了的关上，没开的打开；交错的先关再补开，保证层次对。
fn toggle(open: &mut Vec<Mark>, line: &mut String, k: char, tag: &str) {
    let Some(at) = open.iter().position(|o| o.0 == k) else {
        let _ = write!(line, "<{tag}>");
        open.push((k, tag.to_owned()));
        return;
    };
    shut(&open[at..], line);
    open.remove(at);
    for o in &open[at..] {
        let _ = write!(line, "<{}>", o.1);
    }
}

/// Plucker：离线看的网页，一页一个记录，里面是段落和控制码。
fn plucker(list: &[&[u8]], title: String) -> Option<HtmlDoc> {
    let head = list.first()?;
    let packed = match u2(head, 2) {
        1 => doc,
        _ => unzip as fn(&[u8]) -> Vec<u8>,
    };
    let mut out = HtmlDoc {
        title,
        css: "p{margin:0 0 .6em 0}h1,h2,h3{margin:.6em 0}img{max-width:100%}\
              .u{text-decoration:underline}"
            .to_owned(),
        ..HtmlDoc::default()
    };
    let mut set = encoding_rs::WINDOWS_1252;
    let mut home = 0;
    let mut pages: Vec<(usize, HtmlSection)> = Vec::new();
    let mut pictures = HashMap::new();
    // 记录 0 里写着首页等是哪几个。
    for i in 0..u2(head, 4) {
        if u2(head, 6 + 4 * i) == 0 {
            home = u2(head, 8 + 4 * i);
        }
    }
    for r in list.iter().skip(1) {
        let (id, count, kind) = (u2(r, 0), u2(r, 2), r.get(6).copied().unwrap_or(0xFF));
        let body = r.get(8..).unwrap_or_default();
        match kind {
            // 图片。
            2 | 3 => {
                let own;
                let d = if kind == 3 {
                    own = packed(body);
                    &own[..]
                } else {
                    body
                };
                if let Some(p) = super::bitmap::read(d) {
                    pictures.insert(id, p);
                }
            }
            // 说明：里面有编码。
            10 => {
                let mut at = 8;
                while at + 4 <= r.len() {
                    let (kind, size) = (u2(r, at), 2 * u2(r, at + 2));
                    if kind == 1 && u2(r, at + 4) == 106 {
                        set = encoding_rs::UTF_8;
                    }
                    at += 4 + size;
                }
            }
            0 | 1 => {
                let heads = body.get(..4 * count).unwrap_or_default();
                let text = body.get(4 * count..).unwrap_or_default();
                let own;
                let text = if kind == 1 {
                    own = packed(text);
                    &own[..]
                } else {
                    text
                };
                pages.push((id, page(id, heads, text, set)));
            }
            _ => {}
        }
    }
    pages.sort_by_key(|p| (p.0 != home, p.0));
    out.sections = pages.into_iter().map(|p| p.1).collect();
    out.pictures = pictures
        .into_iter()
        .map(|(id, d)| (format!("p{id}"), d))
        .collect();
    Some(out)
}

fn page(id: usize, heads: &[u8], text: &[u8], set: &'static encoding_rs::Encoding) -> HtmlSection {
    let mut s = String::new();
    let _ = write!(s, "<div id=\"r{id}\">");
    let mut at = 0;
    for (i, h) in heads.as_chunks::<4>().0.iter().enumerate() {
        let size = u2(h, 0);
        let part = text
            .get(at..(at + size).min(text.len()))
            .unwrap_or_default();
        at += size;
        let mut open: Vec<Mark> = Vec::new();
        let mut line = String::new();
        let mut p = 0;
        while p < part.len() {
            if part[p] != 0 {
                let end = part[p..]
                    .iter()
                    .position(|c| *c == 0)
                    .map_or(part.len(), |n| p + n);
                line.push_str(&escape(&set.decode_without_bom_handling(&part[p..end]).0));
                p = end;
                continue;
            }
            let k = part.get(p + 1).copied().unwrap_or(0);
            let a = part.get(p + 2..).unwrap_or_default();
            p += 2 + usize::from(k & 7);
            let mut mark = |k: char, on: bool, line: &mut String| {
                if open.iter().any(|o| o.0 == k) != on {
                    toggle(&mut open, line, k, tag(k));
                }
            };
            match k {
                0x08 => {
                    if open.iter().any(|o| o.0 == 'a') {
                        toggle(&mut open, &mut line, 'a', "a");
                    }
                }
                0x0A | 0x0C | 0x0D | 0x0E => {
                    if open.iter().any(|o| o.0 == 'a') {
                        toggle(&mut open, &mut line, 'a', "a");
                    }
                    let to = format!("r{}", u2(a, 0));
                    toggle(&mut open, &mut line, 'a', &link(&to));
                }
                0x11 => mark('b', matches!(a.first(), Some(1..=7)), &mut line),
                0x1A => {
                    let _ = write!(line, "<img src=\"images/p{}\" alt=\"\"/>", u2(a, 0));
                }
                0x5C => {
                    let _ = write!(line, "<img src=\"images/p{}\" alt=\"\"/>", u2(a, 2));
                }
                0x33 => line.push_str("<hr/>"),
                0x38 => line.push_str("<br/>"),
                0x40 | 0x48 => mark('i', k == 0x40, &mut line),
                0x60 | 0x68 => mark('u', k == 0x60, &mut line),
                0x70 | 0x78 => mark('o', k == 0x70, &mut line),
                0x83 => {
                    line.extend(char::from_u32(u2(a, 1) as u32));
                    // 后面跟着给不认得的软件看的替代字。
                    p += a.first().map_or(0, |n| usize::from(*n));
                }
                0x85 => {
                    line.extend(char::from_u32(u4(a, 1) as u32));
                    p += a.first().map_or(0, |n| usize::from(*n));
                }
                _ => {}
            }
        }
        shut(&open, &mut line);
        let _ = write!(s, "<p id=\"r{id}-{i}\">{line}</p>");
    }
    s.push_str("</div>");
    HtmlSection {
        body: s,
        headings: Vec::new(),
    }
}
