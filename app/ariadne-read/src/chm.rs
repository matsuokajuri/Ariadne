//! 编译过的 HTML 帮助（.chm）：一叠网页、一份目录，压在一起。
//!
//! 老软件的帮助和很多中文电子书是这种。解开以后按目录的次序排成一本书，
//! 目录里没有、只有链接点得到的网页排在最后。

use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::ops::Range;
use std::sync::Arc;

use encoding_rs::Encoding;
use rayon::prelude::*;
use specular_core::Source;
use specular_decode::{DecodeError, Result, Session};
use specular_epub::{Builder, Toc};

use crate::lzx::{Decoder, FRAME};

mod related;

use related::{Button, Related};

/// 最多解开这么多内容。
const MOST: u64 = 512 << 20;
/// 最多收多少个文件。
const FILES: usize = 60_000;

pub fn sniff(b: &[u8]) -> bool {
    b.starts_with(b"ITSF") && b.len() > 0x60
}

pub fn open(source: &Arc<Source>) -> Result<Arc<dyn Session>> {
    crate::book::made(bind(source.bytes())?, source)
}

fn broken(what: &str) -> DecodeError {
    DecodeError::Malformed(format!("CHM: {what}"))
}

fn long(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?))
}

fn wide(b: &[u8], i: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(i..i + 8)?.try_into().ok()?))
}

/// 一个文件在哪：是不是压缩的、从哪起、多长。
#[derive(Clone, Copy)]
struct Entry {
    packed: bool,
    at: u64,
    len: u64,
}

/// 解开的内容，和里面解不开、空着的几段。
type Unpacked = (Vec<u8>, Vec<Range<u64>>);

struct Chm<'a> {
    raw: &'a [u8],
    /// 不压缩的内容从文件的哪里开始。
    base: usize,
    /// 名字全小写，不带开头的 `/`。
    files: HashMap<String, Entry>,
    /// 文件里的先后次序。
    order: Vec<String>,
    lang: u32,
    /// 压缩的内容，全部解开。
    body: Vec<u8>,
    /// `body` 里解不开、空着的几段。
    torn: Vec<Range<u64>>,
}

impl<'a> Chm<'a> {
    fn open(raw: &'a [u8]) -> Result<Chm<'a>> {
        let mut c = Self::index(raw).ok_or_else(|| broken("directory"))?;
        (c.body, c.torn) = c.unpack().ok_or_else(|| broken("compressed data"))??;
        Ok(c)
    }

    fn index(raw: &'a [u8]) -> Option<Chm<'a>> {
        let place = |i| usize::try_from(wide(raw, i)?).ok();
        let (dir, size) = (place(0x48)?, place(0x50)?);
        let base = if long(raw, 4)? >= 3 {
            place(0x58)?
        } else {
            dir.checked_add(size)?
        };
        let mut c = Chm {
            raw,
            base,
            files: HashMap::new(),
            order: Vec::new(),
            lang: long(raw, 0x14)?,
            body: Vec::new(),
            torn: Vec::new(),
        };
        let head = raw.get(dir..)?;
        if !head.starts_with(b"ITSP") {
            return None;
        }
        let (skip, page) = (long(head, 8)? as usize, long(head, 16)? as usize);
        if page < 32 {
            return None;
        }
        // 一页一页接着放；索引页跳过，名字都在列表页里。
        for p in head.get(skip..size.min(head.len()))?.chunks_exact(page) {
            if p.starts_with(b"PMGL") {
                let free = long(p, 4)? as usize;
                c.list(p.get(20..page.checked_sub(free)?)?);
            }
        }
        (!c.files.is_empty()).then_some(c)
    }

    fn list(&mut self, mut p: &[u8]) {
        let number = |p: &mut &[u8]| -> Option<u64> {
            let mut v = 0u64;
            for _ in 0..10 {
                let (&c, rest) = p.split_first()?;
                *p = rest;
                v = v << 7 | u64::from(c & 0x7F);
                if c < 0x80 {
                    return Some(v);
                }
            }
            None
        };
        while let Some(n) = number(&mut p) {
            let Some((name, rest)) = p.split_at_checked(n as usize) else {
                return;
            };
            p = rest;
            let (Some(part), Some(at), Some(len)) =
                (number(&mut p), number(&mut p), number(&mut p))
            else {
                return;
            };
            let name = String::from_utf8_lossy(name);
            if name.ends_with('/') || self.files.len() >= 4 * FILES {
                continue;
            }
            let name = name.trim_start_matches('/').to_lowercase();
            let e = Entry {
                packed: part != 0,
                at,
                len,
            };
            if self.files.insert(name.clone(), e).is_none() {
                self.order.push(name);
            }
        }
    }

    fn read(&self, name: &str) -> Option<&[u8]> {
        let e = self.files.get(name)?;
        let (from, all) = if e.packed {
            (e.at, &self.body[..])
        } else {
            (e.at.checked_add(self.base as u64)?, self.raw)
        };
        let from = usize::try_from(from).ok()?;
        // 尾巴上缺了一截的，有多少给多少。
        let to = from.checked_add(usize::try_from(e.len).ok()?)?;
        all.get(from..to.min(all.len()))
    }

    /// 这个文件里有没有解不开、缺了的地方。
    fn hurt(&self, name: &str) -> bool {
        let Some(e) = self.files.get(name) else {
            return false;
        };
        let to = e.at.saturating_add(e.len);
        if e.packed {
            return self.torn.iter().any(|t| t.start < to && e.at < t.end);
        }
        to.saturating_add(self.base as u64) > self.raw.len() as u64
    }

    /// 解开压缩的那一段，和里面解不开的几段。外层 `None` 是文件坏了。
    fn unpack(&self) -> Option<Result<Unpacked>> {
        const AT: &str = "::dataspace/storage/mscompressed/";
        let Some(data) = self.read(&format!("{AT}content")) else {
            // 有些只有几个网页，没有压缩。
            return Some(Ok(Default::default()));
        };
        let control = self.read(&format!("{AT}controldata"))?;
        if control.get(4..8)? != b"LZXC" {
            return None;
        }
        let unit = if long(control, 8)? >= 2 { FRAME } else { 1 };
        let reset = (long(control, 12)? as usize).checked_mul(unit)? / FRAME;
        let window = (long(control, 16)? as usize).checked_mul(unit)?;
        let table = self.read(&format!(
            "{AT}transform/{{7fc28940-9d31-11d0-9b27-00a0c91e9c7c}}/instancedata/resettable"
        ))?;
        let (n, head) = (long(table, 4)? as usize, long(table, 12)? as usize);
        let (size, packed) = (wide(table, 16)?, wide(table, 24)?);
        if size > MOST {
            return Some(Err(DecodeError::TooLarge));
        }
        if n == 0 || reset == 0 || wide(table, 32)? != FRAME as u64 {
            return None;
        }
        let size = size as usize;
        let mut at: Vec<usize> = table
            .get(head..)?
            .chunks_exact(8)
            .take(n)
            .map(|c| wide(c, 0).map(|v| v as usize))
            .collect::<Option<_>>()?;
        at.truncate(size.div_ceil(FRAME));
        at.push((packed as usize).min(data.len()));
        let frames: Vec<usize> = (0..at.len() - 1).collect();
        // 每个重来点互不相干，一起解。坏了的一段空着，不连累别的。
        let parts: Vec<(Vec<u8>, Option<Range<u64>>)> = frames
            .par_chunks(reset)
            .map(|part| {
                let want = |f: usize| size.saturating_sub(f * FRAME).min(FRAME);
                let whole = part.iter().map(|f| want(*f)).sum();
                let mut out = Vec::with_capacity(whole);
                if let Some(mut d) = Decoder::new(window) {
                    for &f in part {
                        let from = data.get(at[f]..at[f + 1].max(at[f]));
                        if from.and_then(|b| d.frame(b, want(f), &mut out)).is_none() {
                            break;
                        }
                    }
                }
                let from = (part[0] * FRAME) as u64;
                let lost = from + out.len() as u64..from + whole as u64;
                out.resize(whole, 0);
                (out, (!lost.is_empty()).then_some(lost))
            })
            .collect();
        let mut body = Vec::with_capacity(size);
        let mut torn = Vec::new();
        for (part, lost) in parts {
            body.extend(part);
            torn.extend(lost);
        }
        Some(Ok((body, torn)))
    }
}

/// 没有写明编码的网页和目录，按做帮助的人用的语言。
pub fn encoding_of(lang: u32) -> &'static Encoding {
    use encoding_rs::*;
    match (lang & 0xFFFF, lang & 0x3FF) {
        (0x0404 | 0x0C04 | 0x1404, _) => BIG5,
        (_, 0x04) => GBK,
        (_, 0x11) => SHIFT_JIS,
        (_, 0x12) => EUC_KR,
        (_, 0x19 | 0x22 | 0x23 | 0x02 | 0x2F) => WINDOWS_1251,
        (_, 0x08) => WINDOWS_1253,
        (_, 0x1F) => WINDOWS_1254,
        (_, 0x0D) => WINDOWS_1255,
        (_, 0x01 | 0x29 | 0x20) => WINDOWS_1256,
        (_, 0x25..=0x27) => WINDOWS_1257,
        (_, 0x2A) => WINDOWS_1258,
        (_, 0x1E) => WINDOWS_874,
        (_, 0x05 | 0x0E | 0x15 | 0x18 | 0x1A | 0x1B | 0x1C | 0x24) => WINDOWS_1250,
        _ => WINDOWS_1252,
    }
}

/// `#SYSTEM` 里记的：标题、目录文件、第一页、语言。
#[derive(Default)]
struct About {
    title: Vec<u8>,
    contents: String,
    first: String,
    lang: u32,
}

fn about(c: &Chm) -> About {
    let mut a = About {
        lang: c.lang,
        ..About::default()
    };
    let mut p = c
        .read("#system")
        .and_then(|b| b.get(4..))
        .unwrap_or_default();
    while let [k, _, n0, n1, rest @ ..] = p {
        let n = usize::from(u16::from_le_bytes([*n0, *n1]));
        let Some((v, more)) = rest.split_at_checked(n) else {
            break;
        };
        let text = v.split(|c| *c == 0).next().unwrap_or_default();
        let name = || String::from_utf8_lossy(text).to_lowercase();
        match k {
            0 => a.contents = name(),
            2 => a.first = name(),
            3 => a.title = text.to_vec(),
            4 => a.lang = long(v, 0).filter(|l| *l != 0).unwrap_or(a.lang),
            _ => {}
        }
        p = more;
    }
    a
}

/// 一段网页的原文；写明了编码就照它的。
fn decode(b: &[u8], usual: &'static Encoding) -> String {
    if let Some((e, n)) = Encoding::for_bom(b) {
        return e.decode_without_bom_handling(&b[n..]).0.into_owned();
    }
    let head = String::from_utf8_lossy(&b[..b.len().min(2048)]).to_ascii_lowercase();
    let named = head.split_once("charset=").and_then(|(_, r)| {
        let r = r.trim_start_matches(['"', '\'', ' ']);
        let end = r.find(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_');
        Encoding::for_label(&r.as_bytes()[..end.unwrap_or(r.len())])
    });
    // 都是 UTF-8 的字就不用猜；标错编码的也不少。
    if !b.is_ascii()
        && let Ok(s) = str::from_utf8(b)
    {
        return s.to_owned();
    }
    let e = named.filter(|e| *e != encoding_rs::UTF_8).unwrap_or(usual);
    e.decode_without_bom_handling(b).0.into_owned()
}

/// 改写过的网页、样式表。里面写的还是原来的编码，靠开头的记号说明已经是 UTF-8。
fn marked(text: &str) -> Vec<u8> {
    [
        b"\xEF\xBB\xBF",
        text.trim_start_matches('\u{FEFF}').as_bytes(),
    ]
    .concat()
}

/// 标签里的一项：在标签里的位置和值。
fn attribute<'t>(tag: &'t str, name: &str) -> Option<(usize, &'t str)> {
    let b = tag.as_bytes();
    let mut i = 0;
    while i < b.len() {
        // 名字
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/') {
            i += 1;
        }
        let from = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'=' {
            i += 1;
        }
        let key = &tag[from..i];
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if b.get(i) != Some(&b'=') {
            i = i.max(from + 1);
            continue;
        }
        i += 1;
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let (from, to) = match b.get(i) {
            Some(&q @ (b'"' | b'\'')) => {
                let from = i + 1;
                let to = tag[from..].find(q as char).map_or(b.len(), |n| from + n);
                i = to + 1;
                (from, to)
            }
            _ => {
                let from = i;
                while i < b.len() && !b[i].is_ascii_whitespace() {
                    i += 1;
                }
                (from, i)
            }
        };
        if key.eq_ignore_ascii_case(name) {
            return Some((from, &tag[from..to]));
        }
    }
    None
}

/// 依次给出每个标签：在原文里的位置、`<` 和 `>` 中间的内容。
fn tags(s: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut at = 0;
    std::iter::from_fn(move || {
        loop {
            let from = at + s[at..].find('<')? + 1;
            if s[from..].starts_with("!--") {
                at = from + s[from..].find("-->")? + 3;
                continue;
            }
            let end = from + s[from..].find('>')?;
            at = end + 1;
            return Some((from, &s[from..end]));
        }
    })
}

/// 标签叫什么（小写，带 `/`）和后面的内容。
fn name_of(tag: &str) -> (String, usize) {
    let end = tag
        .find(|c: char| c.is_ascii_whitespace())
        .unwrap_or(tag.len());
    (tag[..end].to_ascii_lowercase(), end)
}

/// 相对地址指的是帮助里的哪个文件（小写）；外面的返回 `None`。
fn resolve(from: &str, link: &str) -> Option<String> {
    let link = specular_epub::unescape(link.trim());
    let mut link = link.replace('\\', "/");
    if let Some(i) = link.find("::") {
        // ms-its:别的.chm::/页面.htm；多半指的就是自己。
        link = link[i + 2..].to_owned();
    } else if link.split('/').next().is_some_and(|h| h.contains(':')) {
        return None;
    }
    let link = link.split(['#', '?']).next().unwrap_or_default();
    let link = plain(link);
    let mut parts: Vec<&str> = match from.rsplit_once('/') {
        Some((dir, _)) if !link.starts_with('/') => dir.split('/').collect(),
        _ => Vec::new(),
    };
    for p in link.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    Some(parts.join("/").to_lowercase()).filter(|p| !p.is_empty())
}

/// `%20` 这样的写法换回原来的字。
fn plain(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = (b[i] == b'%')
            .then(|| {
                s.get(i + 1..i + 3)
                    .and_then(|h| u8::from_str_radix(h, 16).ok())
            })
            .flatten();
        out.push(hex.unwrap_or(b[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn fragment(link: &str) -> &str {
    link.find('#').map_or("", |i| &link[i..])
}

/// 目录（.hhc）：标题、地址、第几层。
fn contents(text: &str) -> Vec<(String, String, u32)> {
    let mut out: Vec<(String, String, u32)> = Vec::new();
    let mut depth = 0u32;
    let mut item: Option<(String, String)> = None;
    for (_, t) in tags(text) {
        let (name, end) = name_of(t);
        match name.as_str() {
            "ul" => depth += 1,
            "/ul" => depth = depth.saturating_sub(1),
            "object" => item = Some(Default::default()),
            "param" => {
                let rest = &t[end..];
                let value = attribute(rest, "value").map_or("", |v| v.1);
                let value = || specular_epub::unescape(value).trim().to_owned();
                if let (Some(i), Some((_, key))) = (&mut item, attribute(rest, "name")) {
                    if key.eq_ignore_ascii_case("name") && i.0.is_empty() {
                        i.0 = value();
                    } else if key.eq_ignore_ascii_case("local") && i.1.is_empty() {
                        i.1 = value();
                    }
                }
            }
            "/object" => {
                if let Some((title, link)) = item.take()
                    && !title.is_empty()
                    && out.len() < 200_000
                {
                    out.push((title, link, depth.saturating_sub(1)));
                }
            }
            _ => {}
        }
    }
    out
}

fn title_of(html: &str) -> Option<String> {
    let low = html.get(..html.floor_char_boundary(8192)).unwrap_or(html);
    let from = tags(low).find(|t| name_of(t.1).0 == "title")?;
    let rest = &low[from.0 + from.1.len() + 1..];
    let t = specular_epub::unescape(&rest[..rest.find('<')?]);
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    (!t.is_empty()).then_some(t)
}

fn is_page(name: &str) -> bool {
    matches!(
        name.rsplit_once('.').map(|n| n.1),
        Some("htm" | "html" | "xhtml" | "xhtm" | "shtml" | "asp" | "php")
    )
}

fn media(name: &str) -> Option<&'static str> {
    Some(match name.rsplit_once('.')?.1 {
        "jpg" | "jpeg" | "jpe" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "css" => "text/css",
        _ => return None,
    })
}

/// 解开，订成一本电子书。
fn bind(raw: &[u8]) -> Result<Vec<u8>> {
    let c = Chm::open(raw)?;
    let a = about(&c);
    let usual = encoding_of(a.lang);
    // 名字里什么字都有，大小写也对不上：都换成编号。
    let kept: Vec<&String> = c
        .order
        .iter()
        .filter(|n| !n.starts_with(['#', '$', ':']) && (is_page(n) || media(n).is_some()))
        .take(FILES)
        .collect();
    let ids: HashMap<&str, String> = kept
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let ext = if is_page(n) {
                "xhtml"
            } else {
                n.rsplit_once('.').map_or("", |e| e.1)
            };
            (n.as_str(), format!("{i}.{ext}"))
        })
        .collect();

    let list = [a.contents.as_str()]
        .into_iter()
        .chain(
            c.order
                .iter()
                .map(String::as_str)
                .filter(|n| n.ends_with(".hhc")),
        )
        .find_map(|n| Some((n.to_owned(), c.read(n)?)));
    let mut toc = Vec::new();
    let mut spine: Vec<&str> = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    let mut put = |n: &str, spine: &mut Vec<_>| {
        if let Some((&n, _)) = ids.get_key_value(n)
            && is_page(n)
            && seen.insert(n)
        {
            spine.push(n);
        }
    };
    if let Some(f) = resolve("", &a.first) {
        put(&f, &mut spine);
    }
    if let Some((name, b)) = &list {
        for (title, link, depth) in contents(&decode(b, usual)) {
            let to = resolve(name, &link).unwrap_or_default();
            put(&to, &mut spine);
            toc.push((title, to, fragment(&link).to_owned(), depth));
        }
    }
    let listed = spine.len();
    for n in &kept {
        put(n, &mut spine);
    }
    if spine.is_empty() {
        return Err(DecodeError::Unsupported(
            "there is no page in this CHM".into(),
        ));
    }

    // 一小段内容可以被很多个名字指着，解出来以前先算算总共有多少。
    let whole: usize = kept.iter().filter_map(|n| c.read(n)).map(<[u8]>::len).sum();
    if whole as u64 > MOST {
        return Err(DecodeError::TooLarge);
    }

    let shop = Shop {
        related: Related::read(&c, usual, &ids),
        c: &c,
        usual,
        ids,
    };
    let ids = &shop.ids;
    let (pages, framed): (Vec<String>, Vec<Vec<String>>) = spine
        .par_iter()
        .map(|n| {
            let text = decode(c.read(n).unwrap_or_default(), usual);
            let mut framed = Vec::new();
            let mut page = boxes(&shop.relink(&text, n, Some(&mut framed)));
            if c.hurt(n) {
                page = page.replace('\0', "");
                let told = t!("此页数据已损坏，部分内容缺失");
                let _ = write!(page, "<p><b>{}</b></p>", specular_epub::html_escape(told));
            }
            (page, framed)
        })
        .unzip();
    let framed: HashSet<String> = framed.into_iter().flatten().collect();
    let mut book = Builder::default();
    book.meta.title = usual.decode_without_bom_handling(&a.title).0.into_owned();
    if toc.is_empty() {
        // 没有目录：每页自己的标题就是目录。
        for (n, p) in spine.iter().zip(&pages) {
            if let Some(t) = title_of(p) {
                toc.push((t, (*n).to_owned(), String::new(), 0));
            }
        }
    }
    book.toc = links(toc, ids);
    let add = |book: &mut Builder, n: &str, kind: &str, b: Vec<u8>, page| {
        book.add(&ids[n], kind, b, page)
            .map_err(|_| DecodeError::TooLarge)
    };
    for (i, (n, p)) in spine.iter().zip(pages).enumerate() {
        // 目录里没有、又是空壳（只放框架、脚本）的，已经并进别的页里的，不要。
        if i >= listed && (listed > 0 && hollow(&p) || framed.contains(*n)) {
            continue;
        }
        add(&mut book, n, "text/html", marked(&p), true)?;
    }
    for n in kept.iter().filter(|n| !is_page(n)) {
        let b = c.read(n).unwrap_or_default();
        let kind = media(n).unwrap_or_default();
        let b = if kind == "text/css" {
            marked(&decode(b, usual))
        } else {
            b.to_vec()
        };
        add(&mut book, n, kind, b, false)?;
    }
    Ok(book.finish())
}

/// 目录的每一项指到哪儿；只有标题、没有页的，指到它下面第一个有页的。
fn links(toc: Vec<(String, String, String, u32)>, ids: &HashMap<&str, String>) -> Vec<Toc> {
    let mut next = String::new();
    let mut out: Vec<Toc> = toc
        .into_iter()
        .rev()
        .filter_map(|(title, to, mark, depth)| {
            let href = match ids.get(to.as_str()) {
                Some(id) => format!("{id}{mark}"),
                None => next.clone(),
            };
            next.clone_from(&href);
            (!href.is_empty()).then_some(Toc { title, href, depth })
        })
        .collect();
    out.reverse();
    out
}

/// 页面里没有字也没有图。
fn hollow(html: &str) -> bool {
    let body = tags(html)
        .find(|t| name_of(t.1).0 == "body")
        .map_or(html, |t| &html[t.0 + t.1.len()..]);
    if tags(body).any(|t| name_of(t.1).0 == "img") {
        return false;
    }
    let mut at = 0;
    let mut skip = false;
    for (from, t) in tags(body) {
        let text = body.get(at..from - 1).unwrap_or_default();
        if !skip
            && text
                .trim_start_matches('>')
                .chars()
                .any(char::is_alphanumeric)
        {
            return false;
        }
        let name = name_of(t).0;
        skip = matches!(name.as_str(), "script" | "style" | "title");
        at = from + t.len() + 1;
    }
    true
}

/// 改写网页要用的东西。
struct Shop<'a> {
    c: &'a Chm<'a>,
    usual: &'static Encoding,
    /// 每个文件的新名字。
    ids: HashMap<&'a str, String>,
    related: Related,
}

impl Shop<'_> {
    /// 地址换成新的名字，帮助控件换成链接，分框里的网页并进来；外面的链接照原样。
    /// 并进来的网页记在 `framed` 里；`framed` 是 `None` 时自己就在分框里，不再往下并。
    fn relink(&self, html: &str, page: &str, mut framed: Option<&mut Vec<String>>) -> String {
        let mut out = String::with_capacity(html.len() + 256);
        let mut done = 0;
        let button = |from: usize, t: &str| related::button(html, from, t, page, self);
        // 看不见的按钮常常写在按它的字后面。
        let mut hidden: Option<HashMap<String, Button>> = None;
        let mut lists: Option<HashMap<String, Button>> = None;
        for (from, t) in tags(html) {
            if from < done {
                continue;
            }
            let (name, end) = name_of(t);
            let get = |k: &str| attribute(&t[end..], k).map_or("", |a| a.1);
            let after = from + t.len() + 1;
            let key = match name.as_str() {
                "a" | "area" | "link" => "href",
                "img" | "input" => "src",
                "body" | "table" | "td" => "background",
                "object" => {
                    if let Some(b) = button(from + end, &t[end..]) {
                        out.push_str(&html[done..from - 1]);
                        out.push_str(&b.html());
                        done = b.end;
                    }
                    continue;
                }
                "iframe" => {
                    if let Some(all) = framed.as_deref_mut()
                        && let Some((name, inside)) = self.frame(page, get("src"))
                    {
                        out.push_str(&html[done..from - 1]);
                        if !inside.contains("ofVBANavText") {
                            let _ = write!(
                                out,
                                "<div>{}</div>",
                                self.relink(body(&inside), &name, None)
                            );
                        }
                        all.push(name);
                        done = html[after..]
                            .find("</")
                            .filter(|i| {
                                let rest = html.as_bytes().get(after + i + 2..after + i + 9);
                                rest.is_some_and(|r| r.eq_ignore_ascii_case(b"iframe>"))
                            })
                            .map_or(after, |i| after + i + 9);
                    }
                    continue;
                }
                "span" if get("class").eq_ignore_ascii_case("ofvbanavreuse") => {
                    let all = lists.get_or_insert_with(|| {
                        tags(html)
                            .filter(|(_, t)| name_of(t).0 == "iframe")
                            .find_map(|(_, t)| self.frame(page, attribute(&t[6..], "src")?.1))
                            .map(|(name, inside)| related::popups(&inside, &name, self))
                            .unwrap_or_default()
                    });
                    let Some(to) = html[after..].find("</") else {
                        continue;
                    };
                    out.push_str(&html[done..from - 1]);
                    if let Some(b) = all.get(&get("id").to_ascii_lowercase()) {
                        let _ = write!(out, "{}<br>", b.html());
                    }
                    done = (after + to + 7).min(html.len());
                    while !html.is_char_boundary(done) {
                        done -= 1;
                    }
                    continue;
                }
                _ => continue,
            };
            let Some((at, link)) = attribute(&t[end..], key) else {
                continue;
            };
            if link.starts_with('#') {
                continue;
            }
            let at = from + end + at;
            if let Some(id) = related::clicked(link) {
                let all = hidden.get_or_insert_with(|| {
                    tags(html)
                        .filter_map(|(from, t)| {
                            let (name, end) = name_of(t);
                            button(from + end, t.get(end..).filter(|_| name == "object")?)
                        })
                        .map(|b| (b.id.clone(), b))
                        .collect()
                });
                if let Some(to) = all.get(&id).and_then(Button::to) {
                    out.push_str(&html[done..at]);
                    out.push_str(to);
                    done = at + link.len();
                }
                continue;
            }
            let Some(id) = resolve(page, link).and_then(|to| self.ids.get(to.as_str())) else {
                continue;
            };
            out.push_str(&html[done..at]);
            out.push_str(id);
            out.push_str(fragment(link));
            done = at + link.len();
        }
        out.push_str(&html[done..]);
        out
    }

    /// 分框里的网页：名字和原文。
    fn frame(&self, page: &str, link: &str) -> Option<(String, String)> {
        let name = resolve(page, link).filter(|n| n != page && is_page(n))?;
        let text = decode(self.c.read(&name)?, self.usual);
        // 几页共用一个大分框的，不一页页地重复。
        (text.len() < 64 << 10).then_some((name, text))
    }
}

/// 正文里的内容。
fn body(html: &str) -> &str {
    let at = |tag: &str| tags(html).find(|t| name_of(t.1).0 == tag);
    let from = at("body").map_or(0, |(i, t)| i + t.len() + 1);
    let to = at("/body").map_or(html.len(), |(i, _)| i - 1);
    html.get(from..to).unwrap_or(html)
}

/// 没有写明照标准来的网页，那时候的浏览器把边和留白算在宽度里面：`width:100%`
/// 再加留白，照现在的算法就比纸还宽。
fn boxes(html: &str) -> String {
    let kind = tags(html.get(..2048.min(html.len())).unwrap_or(html))
        .map(|t| t.1.to_ascii_lowercase())
        .find(|t| t.starts_with("!doctype"));
    let old = kind.is_none_or(|k| {
        k.contains("//dtd html") && !k.contains("strict") && !k.contains("http://")
    });
    let at = |tag: &str| tags(html).find(|t| name_of(t.1).0 == tag);
    let place = at("head").or_else(|| at("html"));
    match place {
        Some((i, t)) if old => {
            let (a, b) = html.split_at(i + t.len() + 1);
            format!("{a}<style>*{{box-sizing:border-box}}</style>{b}")
        }
        _ => html.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 一份没有压缩的帮助：目录两层，页面名字大小写不一致。
    fn sample() -> Vec<u8> {
        let page = |t: &str, b: &str| format!("<html><head><title>{t}</title></head><body>{b}");
        let gbk = |s: &str| encoding_rs::GBK.encode(s).0.into_owned();
        let hhc = "<UL><LI><OBJECT type=\"text/sitemap\"><param name=\"Name\" value=\"第一章\">\
            <param name=\"Local\" value=\"Text\\One.htm\"></OBJECT><UL><LI><OBJECT>\
            <param value='甲 &amp; 乙' name=Name><param name=Local value=\"text/two.htm#b\"></OBJECT></UL></UL>";
        let mut system = vec![3, 0, 0, 0];
        for (k, v) in [(2u8, &b"text/one.htm\0"[..]), (3, &gbk("帮助\0"))] {
            system.extend([k, 0, v.len() as u8, 0]);
            system.extend(v);
        }
        system.extend([4, 0, 4, 0, 4, 8, 0, 0]);
        let long = |v: &[u32]| -> Vec<u8> { v.iter().flat_map(|v| v.to_le_bytes()).collect() };
        // 主题：标题在 #STRINGS 的哪儿、地址在 #URLTBL 的哪儿。
        let topics = long(&[0, 1, 0, 2, 0, 4, 12, 2]);
        let urls = long(&[0, 0, 0, 0, 1, 21]);
        // 关联表：一块，两个关键字；第二个有两个主题。
        let mut table = vec![0x3B, 0x29, 4, 1, 0, 2];
        table.resize(0x4C, 0);
        let mut block = vec![0, 0, 2, 0];
        block.extend(long(&[u32::MAX; 2]));
        for (word, to) in [("Next", &[1u32][..]), ("both", &[0, 1])] {
            block.extend(word.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
            block.extend(long(&[0, 0, 0, to.len() as u32]));
            block.extend(long(to));
            block.extend(long(&[1, 0]));
        }
        block.resize(512, 0);
        table.extend(block);
        let files: Vec<(&str, Vec<u8>)> = vec![
            ("/#SYSTEM", system),
            ("/目录.hhc", gbk(hhc)),
            (
                "/Text/One.htm",
                // 写明了编码，字又少得猜不准：改写过的不能再照它读一遍。
                gbk(&page("一", "春眠不觉晓 <a href=TWO.htm#b>下一页</a>")
                    .replace("<title>", "<meta charset=gb2312><title>")),
            ),
            (
                "/Text/Two.htm",
                gbk(&page(
                    "二",
                    "<p>处处闻啼鸟<a name=b></a><iframe src=/links/l.htm></iframe><iframe src=/links/plain.htm></iframe>",
                )),
            ),
            ("/x/frame.htm", gbk(&page("空", "<script>var a</script>"))),
            (
                "/links/l.htm",
                gbk(
                    "<html><body><div id=seealso style='display:none'><a href=../text/two.htm>二</a>\
                    <a href='../text/one.htm'>一</a></div><object id=ofVBANavText>\
                    <param name=DataURL value=t.txt></object></body></html>",
                ),
            ),
            (
                "/links/t.txt",
                gbk("INDEX~TEXT\r\nseealso~\"相关项目\"\r\n"),
            ),
            (
                "/links/plain.htm",
                gbk("<html><body bgcolor=red><a href=../text/two.htm>框里</a></body>"),
            ),
            ("/#TOPICS", topics),
            ("/#STRINGS", gbk("\0一\0二\0")),
            ("/#URLTBL", urls),
            (
                "/#URLSTR",
                b"\0\0\0\0\0\0\0\0Text/One.htm\0\0\0\0\0\0\0\0\0Text/Two.htm#b\0".to_vec(),
            ),
            ("/$WWAssociativeLinks/BTree", table),
        ];
        let number = |v: usize| -> Vec<u8> { vec![(v >> 7) as u8 | 0x80, v as u8 & 0x7F] };
        let (mut list, mut data) = (vec![], vec![]);
        for (n, b) in files {
            list.extend(number(n.len()));
            list.extend(n.as_bytes());
            list.push(0);
            list.extend(number(data.len()));
            list.extend(number(b.len()));
            data.extend(b);
        }
        let mut dir = b"ITSP".to_vec();
        for v in [1u32, 0x54, 10, 0x1000] {
            dir.extend(v.to_le_bytes());
        }
        dir.resize(0x54, 0);
        dir.extend(b"PMGL");
        dir.extend((0x1000 - 20 - list.len() as u32).to_le_bytes());
        dir.extend([0; 12]);
        dir.extend(list);
        dir.resize(0x54 + 0x1000, 0);
        let mut f = b"ITSF".to_vec();
        f.extend(3u32.to_le_bytes());
        f.resize(0x48, 0);
        f.extend(0x60u64.to_le_bytes());
        f.extend((dir.len() as u64).to_le_bytes());
        f.extend((0x60 + dir.len() as u64).to_le_bytes());
        f.extend(dir);
        f.extend(data);
        f
    }

    #[test]
    fn contents_order_and_links() {
        let b = sample();
        assert!(sniff(&b));
        let c = Chm::open(&b).unwrap();
        assert_eq!(about(&c).lang, 0x804);
        assert_eq!(c.files.len(), 13);
        let s = open(&Arc::new(Source::from_vec("a.chm", b))).unwrap();
        let toc = s.contents().unwrap();
        let toc: Vec<(&str, u32, Option<u32>)> =
            toc.iter().map(|e| (&*e.title, e.depth, e.page)).collect();
        assert_eq!(toc, [("第一章", 0, Some(0)), ("甲 & 乙", 1, Some(1))]);
        assert_eq!(s.page_count(), 2, "空壳页、并进别的页里的不要");
        let page = s.page_text(&Default::default()).unwrap().unwrap();
        let text: String = page.chars.iter().collect();
        assert!(text.contains("春眠不觉晓"), "{text}");
    }

    #[test]
    fn buttons_of_the_help_control() {
        let b = sample();
        let c = Chm::open(&b).unwrap();
        let ids: HashMap<&str, String> = [("text/one.htm", "1.x"), ("text/two.htm", "2.x")]
            .map(|(n, i)| (n, i.to_owned()))
            .into();
        let shop = Shop {
            related: Related::read(&c, encoding_rs::GBK, &ids),
            c: &c,
            usual: encoding_rs::GBK,
            ids,
        };
        let see = |body: &str| shop.relink(body, "text/one.htm", None);
        let object = |id: &str, params: &str| {
            format!(
                "<OBJECT id={id} type=\"application/x-oleobject\" \
                 classid=\"clsid:ADB880A6-D8FF-11CF-9377-00AA003B7A11\">\
                 <param name=Command value=\"ALink\"><param name=Item1 value=\"\">{params}</OBJECT>"
            )
        };
        let one = object(
            "h1",
            "<param name=Text value=\"Text:A&amp;B\"><param name=Item2 value=NEXT>",
        );
        assert_eq!(
            see(&format!("x {one} y")),
            "x <a href=\"2.x#b\">A&amp;B</a> y"
        );
        let two = object(
            "h2",
            "<param name=Text value=\"Text:See\"><param name=Item2 value=\"none; Both\">",
        );
        assert_eq!(
            see(&two),
            "<span>See: <a href=\"1.x\">一</a> | <a href=\"2.x#b\">二</a></span>"
        );
        // 看不见的按钮：点前面的字替人按它。
        let click = "<a href=\"JavaScript:H3.Click()\">字</a>";
        let three = object("h3", "<param name=Item2 value=next>");
        assert_eq!(
            see(&format!("{click}{three}.")),
            "<a href=\"2.x#b\">字</a>."
        );
        assert_eq!(see(click), click);
        let far = object(
            "h4",
            "<param name=Text value=\"Text:Far\"><param name=Item2 value=far>",
        );
        assert_eq!(see(&far), "<span>Far</span>");
        let topics = "<object classid='clsid:adb880a6-d8ff-11cf-9377-00aa003b7a11'>\
            <param name=Command value='Related Topics, MENU'><param name=Button value='Text:More'>\
            <param name=Item1 value='T;two.htm#c'></object>";
        assert_eq!(see(topics), "<a href=\"2.x#c\">More</a>");
        let flash = "<object classid='clsid:d27cdb6e-ae6d-11cf-96b8-444553540000'>a</object>";
        assert_eq!(see(flash), flash);
    }

    #[test]
    fn frames_become_part_of_the_page() {
        let b = sample();
        let c = Chm::open(&b).unwrap();
        let ids = [("text/one.htm", "1.x"), ("text/two.htm", "2.x")];
        let shop = Shop {
            related: Related::default(),
            c: &c,
            usual: encoding_rs::GBK,
            ids: ids.map(|(n, i)| (n, i.to_owned())).into(),
        };
        let mut framed = Vec::new();
        let html = "<span class=\"ofvbanavreuse\" id=\"SeeAlso\">&nbsp;</span>\
            <span class=ofvbanavreuse id=events>&nbsp;</span>.<IFRAME src=../links/l.htm></IFRAME>!";
        assert_eq!(
            shop.relink(html, "text/one.htm", Some(&mut framed)),
            "<span>相关项目: <a href=\"2.x\">二</a> | <a href=\"1.x\">一</a></span><br>.!"
        );
        let html =
            "a<iframe src='/links/plain.htm'>没有分框</iframe>b<iframe src=http://a.b/></iframe>";
        assert_eq!(
            shop.relink(html, "text/one.htm", Some(&mut framed)),
            "a<div><a href=2.x>框里</a></div>b<iframe src=http://a.b/></iframe>"
        );
        assert_eq!(framed, ["links/l.htm", "links/plain.htm"]);
    }

    #[test]
    fn old_pages_count_padding_in() {
        let style = "<style>*{box-sizing:border-box}</style>";
        let page = |kind: &str| boxes(&format!("{kind}<html><head><title>a</title></head>"));
        assert!(page("").starts_with(&format!("<html><head>{style}<title>")));
        assert!(page("<!DOCTYPE HTML PUBLIC \"-//W3C//DTD HTML 3.2 Final//EN\">").contains(style));
        assert!(!page("<!doctype html>").contains(style));
        let strict = "<!DOCTYPE HTML PUBLIC \"-//W3C//DTD HTML 4.01//EN\" \"http://www.w3.org/TR/html4/strict.dtd\">";
        assert!(!page(strict).contains(style));
    }

    #[test]
    fn links_stay_inside() {
        let to = |l| resolve("a/b/c.htm", l);
        assert_eq!(to("../D%20e.HTM#x").as_deref(), Some("a/d e.htm"));
        assert_eq!(to("/top.htm").as_deref(), Some("top.htm"));
        assert_eq!(to("ms-its:z.chm::/k.htm").as_deref(), Some("k.htm"));
        assert_eq!(to("http://a.b/c.htm"), None);
        assert_eq!(to("mailto:a@b"), None);
        assert_eq!(attribute(" a = 'x y' b=z", "b").unwrap().1, "z");
        assert_eq!(attribute(" a = 'x y' b=z", "A").unwrap().1, "x y");
    }
}
