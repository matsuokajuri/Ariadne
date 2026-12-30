//! 网页归档（WARC、它之前的 ARC，和装着 WARC 的 WACZ）：抓取时网站的每一次回应都原样留着。
//! 挑出其中的网页，各配上用到的图片和样式，换成单文件网页再排版。

use std::collections::HashMap;
use std::io::Read;
use std::sync::Arc;

use flate2::read::{DeflateDecoder, MultiGzDecoder, ZlibDecoder};
use specular_archive::{Archive, Options};
use specular_core::Source;
use specular_decode::{DecodeError, Result, Session};

use crate::remarks;
use crate::saved::{Piece, single};
use crate::web;

/// 一共解开多少、最多排几个网页。
const MOST: u64 = 1 << 30;
const PAGES: usize = 20;

/// ARC 的第一条，说明的是这个文件自己。
const OLD: &[u8] = b"filedesc://";

pub fn is_warc(b: &[u8]) -> bool {
    let mut head = [0; 11];
    let plain = |h: &[u8]| h.starts_with(b"WARC/") || h.starts_with(OLD);
    plain(b)
        || b.starts_with(&[0x1F, 0x8B])
            && MultiGzDecoder::new(b).read_exact(&mut head).is_ok()
            && plain(&head)
}

pub fn open(source: &Arc<Source>) -> Result<Arc<dyn Session>> {
    let mut web = Web::default();
    let b = source.bytes();
    if b.starts_with(b"PK") {
        let broken = |e| DecodeError::Malformed(format!("{e}"));
        let pack = Archive::from_bytes(b.to_vec(), Options::default()).map_err(broken)?;
        for (i, e) in pack.entries().iter().enumerate() {
            let name = e.name.to_lowercase();
            if name.ends_with(".warc") || name.ends_with(".warc.gz") {
                match pack.read(i) {
                    Ok(b) => web.add(&b),
                    Err(_) => web.torn = true,
                }
            } else if name.ends_with("pages.jsonl") {
                web.list(&pack.read(i).unwrap_or_default());
            }
        }
    } else {
        web.add(b);
    }
    web.show(source)
}

#[derive(Default)]
struct Web {
    /// 网址 → 第几样。同一个网址抓了几次的，留第一次。
    at: HashMap<String, usize>,
    all: Vec<Piece>,
    /// 清单里写明是网页的。
    wanted: Vec<String>,
    /// 转去了别的网址的。
    moved: HashMap<String, String>,
    torn: bool,
}

impl Web {
    /// WACZ 的清单：一行一个网页。
    fn list(&mut self, b: &[u8]) {
        for l in String::from_utf8_lossy(b).lines() {
            let v: Option<serde_json::Value> = serde_json::from_str(l).ok();
            if let Some(u) = v.as_ref().and_then(|v| v["url"].as_str()) {
                self.wanted.push(u.to_owned());
            }
        }
    }

    fn add(&mut self, b: &[u8]) {
        let mut text = Vec::new();
        let b = if b.starts_with(&[0x1F, 0x8B]) {
            // 断在半路的，前面解出来的照用。
            self.torn |= MultiGzDecoder::new(b)
                .take(MOST)
                .read_to_end(&mut text)
                .is_err();
            &text
        } else {
            b
        };
        if b.starts_with(OLD) {
            return self.old(b);
        }
        let mut at = 0;
        while let Some(from) = memchr::memmem::find(&b[at..], b"WARC/").map(|n| at + n) {
            let Some(end) = blank(&b[from..]).map(|n| from + n) else {
                self.torn = true;
                return;
            };
            let head = fields(&b[from..end]);
            let get = |n: &str| head.iter().find(|h| h.0 == n).map(|h| h.1.as_str());
            let long = get("content-length").and_then(|n| n.parse::<usize>().ok());
            let to = end.saturating_add(long.unwrap_or(0));
            self.torn |= to > b.len();
            let body = &b[end..to.min(b.len())];
            let url = get("warc-target-uri").unwrap_or("");
            // 有的程序在两头加了尖括号。
            let url = url.trim_matches(['<', '>']);
            match get("warc-type") {
                Some("response") if url.starts_with("http") => self.response(url, body),
                Some("resource") => {
                    let kind = get("content-type").unwrap_or("").to_owned();
                    self.put(url, &kind, body.to_vec());
                }
                _ => {}
            }
            // 长度写错的，从正文里找下一条。
            at = if to <= b.len() { to } else { end };
            if at <= from {
                break;
            }
        }
    }

    /// ARC：每条只有一行头——网址、地址、日期、类型……最后是长度，后面就是网站的回应。
    fn old(&mut self, b: &[u8]) {
        // 第二行的头一个数是版本，第二版一行里多几样。
        let second = b.split(|c| *c == b'\n').nth(1).unwrap_or(b"");
        let rest = if second.starts_with(b"2") { 9 } else { 4 };
        let mut at = 0;
        while at < b.len() {
            let end = memchr::memchr(b'\n', &b[at..]).map_or(b.len(), |n| at + n);
            let line = String::from_utf8_lossy(&b[at..end]);
            let line = line.trim();
            at = end + 1;
            if line.is_empty() {
                continue;
            }
            // 网址里可以有空格，从后面数。
            let own: Vec<&str> = line.rsplitn(rest + 1, ' ').collect();
            let (Some(long), Some(url)) = (own[0].parse::<usize>().ok(), own.get(rest)) else {
                // 长度写错了，往后找下一条的头。
                self.torn = true;
                continue;
            };
            let to = at.saturating_add(long);
            self.torn |= to > b.len();
            let body = b.get(at..to.min(b.len())).unwrap_or(&[]);
            if url.starts_with("http") {
                match body.starts_with(b"HTTP/") {
                    true => self.response(url, body),
                    false => self.put(url, own[rest - 3], body.to_vec()),
                }
            }
            at = to;
        }
    }

    /// 网站的一次回应：状态、头、正文。
    fn response(&mut self, url: &str, b: &[u8]) {
        let Some(end) = blank(b) else { return };
        let head = fields(&b[..end]);
        let get = |n: &str| head.iter().find(|h| h.0 == n).map(|h| h.1.to_lowercase());
        let first = b.split(|c| *c == b'\n').next().unwrap_or(b"");
        let state = String::from_utf8_lossy(first);
        let state = state.split_whitespace().nth(1).unwrap_or("").to_owned();
        if state.starts_with('3') {
            let to = head.iter().find(|h| h.0 == "location");
            if let Some(to) = to.and_then(|t| joined(url, &t.1)) {
                self.moved.insert(url.to_owned(), to);
            }
            return;
        }
        if !state.starts_with('2') {
            return;
        }
        let mut body = b[end..].to_vec();
        if get("transfer-encoding").is_some_and(|t| t.contains("chunked")) {
            // 有的程序存的时候已经拼好了，头却没改。
            body = whole(&body).unwrap_or(body);
        }
        let packed = get("content-encoding").unwrap_or_default();
        for way in packed.split(',').map(str::trim).rev() {
            body = opened(way, &body).unwrap_or(body);
        }
        let kind = get("content-type").unwrap_or_default();
        self.put(url, &kind, body);
    }

    fn put(&mut self, url: &str, kind: &str, body: Vec<u8>) {
        if url.is_empty() || body.is_empty() || self.at.contains_key(url) {
            return;
        }
        let (kind, more) = kind.split_once(';').unwrap_or((kind, ""));
        let charset = more
            .split(';')
            .find_map(|p| p.trim().strip_prefix("charset="));
        self.at.insert(url.to_owned(), self.all.len());
        self.all.push(Piece {
            url: url.to_owned(),
            kind: kind.trim().to_owned(),
            charset: charset.map(|c| c.trim_matches('"').to_owned()),
            body,
        });
    }

    fn is_page(&self, i: usize) -> bool {
        let p = &self.all[i];
        matches!(p.kind.as_str(), "text/html" | "application/xhtml+xml")
    }

    fn show(self, source: &Arc<Source>) -> Result<Arc<dyn Session>> {
        // 转走的，跟过去。
        let find = |url: &str| {
            let mut url = url;
            for _ in 0..10 {
                if let Some(i) = self.at.get(url) {
                    return Some(*i);
                }
                url = self.moved.get(url)?;
            }
            None
        };
        let mut pages: Vec<usize> = Vec::new();
        for i in self.wanted.iter().filter_map(|u| find(u)) {
            if self.is_page(i) && !pages.contains(&i) {
                pages.push(i);
            }
        }
        if pages.is_empty() {
            pages = (0..self.all.len()).filter(|i| self.is_page(*i)).collect();
            // 嵌在别的网页里的，不单独算一页。
            let framed: Vec<usize> = pages
                .iter()
                .copied()
                .filter(|i| pages.iter().any(|p| p != i && self.frames(*p, *i)))
                .collect();
            if framed.len() < pages.len() {
                pages.retain(|p| !framed.contains(p));
            }
        }
        let many = pages.len();
        if many == 0 {
            return self.lone();
        }
        pages.truncate(PAGES);
        let made: Vec<Vec<u8>> = pages.iter().map(|p| self.bound(*p)).collect();
        let s = web::open_saved(source, &made)?;
        let mut told = remarks::of(&*s);
        if many > PAGES {
            let (n, all) = (PAGES, many);
            told.push(tf!("仅显示前 {n} 个网页，共 {all} 个", n, all));
        }
        if self.torn {
            told.push(t!("文件不完整，末尾数据缺失").to_owned());
        }
        remarks::put(s.source(), told);
        Ok(s)
    }

    /// 一个网页也没有，只抓了一张图片、一份文件的。
    fn lone(mut self) -> Result<Arc<dyn Session>> {
        let most = (0..self.all.len()).max_by_key(|i| self.all[*i].body.len());
        let Some(i) = most else {
            return Err(crate::told(t!("归档中没有可显示的网页")));
        };
        let p = self.all.swap_remove(i);
        let name = p.url.split(['?', '#']).next().unwrap_or("");
        let name = name.rsplit('/').next().filter(|n| n.contains('.'));
        let name = name.unwrap_or("x.txt").to_owned();
        crate::open(Arc::new(Source::from_vec(name, p.body)))
    }

    /// `page` 里嵌着 `i`。
    fn frames(&self, page: usize, i: usize) -> bool {
        let b = &self.all[page].body;
        memchr::memmem::find(b, b"frame").is_some() && self.uses(b, &self.all[i].url)
    }

    /// 这段文字里提到了这个网址：写全的、只写路径的、只写最后一截的。
    fn uses(&self, b: &[u8], url: &str) -> bool {
        let bare = url.split('#').next().unwrap_or(url);
        let path = bare.split("://").nth(1).unwrap_or(bare);
        let last = path.rsplit('/').find(|p| !p.is_empty()).unwrap_or(path);
        let hit = |w: &str| w.len() > 2 && memchr::memmem::find(b, w.as_bytes()).is_some();
        // 属性里的 `&` 写成 `&amp;`。
        hit(last) || last.contains('&') && hit(&last.replace('&', "&amp;"))
    }

    /// 一个网页，和它用到的东西。
    fn bound(&self, page: usize) -> Vec<u8> {
        let mut own = vec![page];
        let mut from = 0;
        // 网页提到样式，样式又提到图片和字体。
        while from < own.len() && own.len() < 3000 {
            let b = &self.all[own[from]].body;
            let words = matches!(
                self.all[own[from]].kind.as_str(),
                "text/html" | "application/xhtml+xml" | "text/css" | "image/svg+xml"
            );
            for i in (0..self.all.len()).filter(|_| words) {
                if !own.contains(&i) && self.uses(b, &self.all[i].url) {
                    own.push(i);
                }
            }
            from += 1;
        }
        let mut all: Vec<Piece> = own.iter().map(|i| self.all[*i].clone()).collect();
        single(&mut all)
    }
}

/// 空行后面。
fn blank(b: &[u8]) -> Option<usize> {
    let long = memchr::memmem::find(b, b"\r\n\r\n").map(|n| n + 4);
    let short = memchr::memmem::find(b, b"\n\n").map(|n| n + 2);
    match (long, short) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// 一行一项的头，名字小写。
fn fields(b: &[u8]) -> Vec<(String, String)> {
    let text = String::from_utf8_lossy(b);
    let pair = |l: &str| {
        let (a, b) = l.split_once(':')?;
        Some((a.trim().to_lowercase(), b.trim().to_owned()))
    };
    text.lines().skip(1).filter_map(pair).collect()
}

/// 一段一段传的，拼起来。
fn whole(mut b: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let end = memchr::memmem::find(b, b"\r\n")?;
        let size = str::from_utf8(&b[..end]).ok()?;
        let size = size.split(';').next().unwrap_or("").trim();
        let n = usize::from_str_radix(size, 16).ok()?;
        b = &b[end + 2..];
        if n == 0 {
            return Some(out);
        }
        out.extend_from_slice(b.get(..n)?);
        b = b.get(n..)?.strip_prefix(b"\r\n")?;
    }
}

fn opened(way: &str, b: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    match way {
        // 没有压缩的标记，是存的时候已经解开了，头却没改。
        "gzip" | "x-gzip" if b.starts_with(&[0x1F, 0x8B]) => {
            // 后面断了或者多出几个字节的，前面解出来的照样能看。
            let _ = MultiGzDecoder::new(b).take(MOST).read_to_end(&mut out);
        }
        "deflate" => {
            let zlib = ZlibDecoder::new(b).take(MOST).read_to_end(&mut out);
            if zlib.is_err() {
                out.clear();
                DeflateDecoder::new(b)
                    .take(MOST)
                    .read_to_end(&mut out)
                    .ok()?;
            }
        }
        "br" => out = specular_brotli::decompress(b, MOST as usize).ok()?,
        "zstd" => out = specular_gis::codec::zstd(b, MOST as usize).ok()?,
        _ => return None,
    }
    Some(out)
}

/// 转去的网址可能只写了一截。
fn joined(base: &str, to: &str) -> Option<String> {
    if to.starts_with("http") {
        return Some(to.to_owned());
    }
    let (scheme, rest) = base.split_once("://")?;
    if to.starts_with("//") {
        return Some(format!("{scheme}:{to}"));
    }
    let host = rest.split('/').next()?;
    if to.starts_with('/') {
        return Some(format!("{scheme}://{host}{to}"));
    }
    let folder = rest.rsplit_once('/').map_or(rest, |r| r.0);
    Some(format!("{scheme}://{folder}/{to}"))
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use specular_core::CancelToken;

    use super::*;

    fn record(kind: &str, url: &str, more: &str, body: &[u8]) -> Vec<u8> {
        let mut out = format!(
            "WARC/1.0\r\nWARC-Type: {kind}\r\nWARC-Target-URI: {url}\r\n{more}Content-Length: {}\r\n\r\n",
            body.len()
        )
        .into_bytes();
        out.extend(body);
        out.extend(b"\r\n\r\n");
        out
    }

    fn answer(url: &str, head: &str, body: &[u8]) -> Vec<u8> {
        let head = format!("HTTP/1.1 {head}\r\n\r\n");
        record("response", url, "", &[head.as_bytes(), body].concat())
    }

    fn gz(b: &[u8]) -> Vec<u8> {
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        e.write_all(b).unwrap();
        e.finish().unwrap()
    }

    fn sample() -> Vec<Vec<u8>> {
        let page = b"<title>One</title><link rel=stylesheet href='/s/a.css?v=1&amp;x=2'><h1>FIRST</h1><iframe src=f.html></iframe>";
        let chunks = [
            b"5\r\n<h1>S\r\n".as_slice(),
            b"6;x=y\r\nECOND\n\r\n0\r\n\r\n",
        ]
        .concat();
        vec![
            record("warcinfo", "", "", b"software: test\r\n"),
            answer("http://e.org/", "302 Found\r\nLocation: /p/", b""),
            answer(
                "http://e.org/p/",
                "200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Encoding: gzip",
                &gz(page),
            ),
            answer(
                "http://e.org/s/a.css?v=1&x=2",
                "200 OK\r\nContent-Type: text/css",
                b"h1:after{content:'STYLED'}",
            ),
            answer(
                "http://e.org/p/f.html",
                "200 OK\r\nContent-Type: text/html",
                b"<p>FRAMED",
            ),
            answer(
                "http://e.org/two",
                "200 OK\r\nContent-Type: text/html\r\nTransfer-Encoding: chunked",
                &chunks,
            ),
            answer(
                "http://e.org/gone",
                "404 Not Found\r\nContent-Type: text/html",
                b"<h1>GONE",
            ),
        ]
    }

    #[test]
    fn records_are_read_and_joined() {
        let all = sample();
        let mut w = Web::default();
        w.add(&all.concat());
        assert!(!w.torn);
        let urls: Vec<&str> = w.all.iter().map(|p| p.url.as_str()).collect();
        assert_eq!(
            urls,
            [
                "http://e.org/p/",
                "http://e.org/s/a.css?v=1&x=2",
                "http://e.org/p/f.html",
                "http://e.org/two"
            ]
        );
        assert!(w.all[0].body.starts_with(b"<title>One"));
        assert_eq!(w.all[3].body, b"<h1>SECOND\n");
        assert_eq!(w.moved["http://e.org/"], "http://e.org/p/");
        let page = String::from_utf8(w.bound(0)).unwrap();
        assert!(
            page.contains("a.css?v=1&x=2") && page.contains("f.html") && !page.contains("/two")
        );
        let whole = all.concat();
        for n in (0..whole.len()).step_by(13) {
            let mut w = Web::default();
            w.add(&whole[..n]);
        }
        assert!(
            is_warc(&whole) && is_warc(&gz(&whole)) && !is_warc(b"WARP") && !is_warc(&gz(b"x"))
        );
    }

    #[test]
    fn packed_pages_with_ragged_ends() {
        let z = gz(b"<p>WHOLE PAGE</p>");
        let more = [&z, &b"\0\0\r\n"[..]].concat();
        assert_eq!(opened("gzip", &more).unwrap(), b"<p>WHOLE PAGE</p>");
        assert!(
            opened("gzip", &z[..z.len() - 9])
                .unwrap()
                .starts_with(b"<p>")
        );
        assert!(opened("gzip", b"<p>").is_none());
    }

    #[test]
    fn the_older_archives() {
        let page = "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n\r\n<p>ONE</p>";
        let first = "filedesc://a.arc.gz 127.0.0.1 20140216050221 text/plain 69\n1 0 Capture\nURL IP-address Archive-date Content-type Archive-length\n\n";
        let one = format!(
            "{first}http://e.org/a b 1.2.3.4 20140216050221 text/html {}\n{page}\nhttp://e.org/c.txt 1.2.3.4 20140216050221 text/plain 2\nhi\nhttp://e.org/d 1.2.3.4 2014 text/html abc\n",
            page.len()
        );
        let mut w = Web::default();
        w.add(one.as_bytes());
        assert!(is_warc(one.as_bytes()) && is_warc(&gz(one.as_bytes())) && w.torn);
        assert_eq!(w.all.len(), 2);
        assert_eq!(
            (&*w.all[0].url, &*w.all[0].body),
            ("http://e.org/a b", &b"<p>ONE</p>"[..])
        );
        assert_eq!(
            (&*w.all[1].kind, &*w.all[1].body),
            ("text/plain", &b"hi"[..])
        );
        // 第二版一行里有十样。
        let two = format!(
            "filedesc://a.arc 0.0.0.0 2014 text/plain 200 - - 0 a.arc 8\n2 0 x\n\n\nhttp://e.org/ 1.2.3.4 2014 text/html 200 ab12 - 90 a.arc {}\n{page}\n",
            page.len()
        );
        let mut w = Web::default();
        w.add(&gz(two.as_bytes()));
        assert_eq!((w.all.len(), w.is_page(0), w.torn), (1, true, false));
    }

    #[test]
    fn an_archive_shows_its_pages() {
        if !web::ready() {
            return;
        }
        let packed: Vec<u8> = sample().iter().flat_map(|r| gz(r)).collect();
        let source = Arc::new(Source::from_vec("a.warc.gz", packed.clone()));
        let s = open(&source).unwrap();
        let text = |s: &dyn Session| -> String {
            let t = s.page_text(&CancelToken::new()).unwrap().unwrap();
            t.chars.iter().collect()
        };
        let first = text(&*s);
        assert!(
            first.contains("FIRST") && first.contains("STYLED") && first.contains("FRAMED"),
            "{first}"
        );
        assert!(crate::missing(&*s, false).is_empty());
        let wacz = specular_office::fixture::zip(&[
            ("archive/data.warc.gz", &packed),
            (
                "pages/pages.jsonl",
                b"{\"format\":\"json-pages-1.0\"}\n{\"url\":\"http://e.org/two\"}\n",
            ),
        ]);
        let s = open(&Arc::new(Source::from_vec("a.wacz", wacz))).unwrap();
        assert!(text(&*s).contains("SECOND"));
        // 比一屏长，又写着脚本：脚本不跑，也不等它。
        let long = format!("<script src=/a.js></script>{}", "<p>LONG</p>\n".repeat(200));
        let kind = "200 OK\r\nContent-Type: text/html";
        let one = answer("http://e.org/", kind, long.as_bytes());
        let start = std::time::Instant::now();
        let s = open(&Arc::new(Source::from_vec("a.warc", one))).unwrap();
        assert!(s.page_count() > 1 && text(&*s).contains("LONG"));
        assert!(start.elapsed().as_secs() < 15, "{:?}", start.elapsed());
    }
}
