//! 连同图片、样式一起存下来的网页：Safari 的 `.webarchive`、Firefox 扩展用的 `.maff`。
//! 换成浏览器认得的单文件网页再排版，网上的东西一样不取。

use std::sync::Arc;

use base64::Engine;
use specular_archive::{Archive, Options};
use specular_core::Source;
use specular_decode::{DecodeError, Result, Session};

use crate::office::xml::parse;
use crate::plist::{self, Value};
use crate::web;

/// 没有写网址的，当作从这里来的。
const NOWHERE: &str = "http://file.invalid/";

/// 网页里的一样东西。
#[derive(Clone)]
pub struct Piece {
    pub url: String,
    pub kind: String,
    pub charset: Option<String>,
    pub body: Vec<u8>,
}

/// 二进制的属性列表：里面是网页的当网页，别的写成 XML 给人看。
pub fn open_list(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let v = plist::read(source.bytes())?;
    if v.get("WebMainResource").is_some() {
        return Some(archive(source, &v));
    }
    if !plist::is_binary(source.bytes()) {
        return None;
    }
    let name = source.path().with_extension("plist");
    let text = plist::to_xml(&v).into_bytes();
    crate::as_text(&Arc::new(Source::from_vec(name, text)))
}

pub fn open_webarchive(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let broken = || DecodeError::Malformed("not a whole web archive".into());
    Some(match plist::read(source.bytes()) {
        Some(v) if v.get("WebMainResource").is_some() => archive(source, &v),
        _ => Err(broken()),
    })
}

fn archive(source: &Arc<Source>, v: &Value) -> Result<Arc<dyn Session>> {
    let mut all = Vec::new();
    gather(v, 0, &mut all);
    let Some(main) = all.first() else {
        return Err(DecodeError::Malformed("no page in the web archive".into()));
    };
    let ext = match main.kind.as_str() {
        "application/pdf" => "pdf",
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/svg+xml" => "svg",
        "text/plain" => "txt",
        _ => "",
    };
    if !ext.is_empty() {
        // 存的就是一张图片、一份 PDF。
        let name = source.path().with_extension(ext);
        let own = Arc::new(Source::from_vec(name, all.swap_remove(0).body));
        return crate::open(own);
    }
    web::open_saved(source, &[single(&mut all)])
}

fn gather(v: &Value, deep: usize, all: &mut Vec<Piece>) {
    let main = v.get("WebMainResource").and_then(piece);
    let rest = v.get("WebSubresources").map_or(&[][..], Value::list);
    all.extend(main);
    all.extend(rest.iter().filter_map(piece));
    let frames = v.get("WebSubframeArchives").map_or(&[][..], Value::list);
    for f in frames.iter().filter(|_| deep < 10) {
        gather(f, deep + 1, all);
    }
}

fn piece(v: &Value) -> Option<Piece> {
    let text = |n: &str| v.get(n).and_then(Value::text).unwrap_or("");
    let body = match v.get("WebResourceData")? {
        // 有的程序把文字直接写成字符串。
        Value::Text(t) => t.clone().into_bytes(),
        d => d.data()?.to_vec(),
    };
    let charset = text("WebResourceTextEncodingName");
    Some(Piece {
        url: text("WebResourceURL").to_owned(),
        kind: text("WebResourceMIMEType").to_lowercase(),
        charset: Some(charset.to_owned()).filter(|c| !c.is_empty()),
        body,
    })
}

/// `.maff`：每个文件夹是一个标签页。
pub fn open_maff(source: &Arc<Source>) -> Result<Arc<dyn Session>> {
    let broken = |e| DecodeError::Malformed(format!("{e}"));
    let pack = Archive::from_bytes(source.bytes().to_vec(), Options::default()).map_err(broken)?;
    let mut pages: Vec<(String, Vec<usize>)> = Vec::new();
    for (i, e) in pack.entries().iter().enumerate() {
        let Some((folder, _)) = e.name.split_once('/').filter(|(_, r)| !r.is_empty()) else {
            continue;
        };
        match pages.iter_mut().find(|p| p.0 == folder) {
            Some(p) => p.1.push(i),
            None => pages.push((folder.to_owned(), vec![i])),
        }
    }
    let mut made = Vec::new();
    let mut torn = false;
    for (folder, own) in &pages {
        let name = |i: usize| &pack.entries()[i].name[folder.len() + 1..];
        let about = own.iter().find(|i| name(**i) == "index.rdf");
        let about = about.and_then(|i| pack.read(*i).ok()).unwrap_or_default();
        let about = facts(&String::from_utf8_lossy(&about));
        let first = about.first.unwrap_or_default();
        let main = own.iter().copied().find(|i| name(*i) == first);
        let main = main.or_else(|| own.iter().copied().find(|i| name(*i).starts_with("index.")));
        let Some(main) = main else { continue };
        let mut all = Vec::new();
        let rest = own.iter().copied().filter(|i| *i != main);
        for i in std::iter::once(main).chain(rest) {
            let Ok(body) = pack.read(i) else {
                torn = true;
                continue;
            };
            let kind = kind_of(name(i));
            all.push(Piece {
                url: format!("{NOWHERE}{}", address(name(i))),
                charset: about.charset.clone().filter(|_| i == main),
                kind: if i == main && kind.starts_with("application/o") {
                    "text/html".into()
                } else {
                    kind.into()
                },
                body,
            });
        }
        if !all.is_empty() {
            made.push(single(&mut all));
        }
    }
    if made.is_empty() {
        return Err(DecodeError::Malformed("no page in the archive".into()));
    }
    let s = web::open_saved(source, &made)?;
    if torn {
        let mut told = crate::remarks::of(&*s);
        told.push(crate::ended().to_owned());
        crate::remarks::put(s.source(), told);
    }
    Ok(s)
}

#[derive(Default)]
struct About {
    first: Option<String>,
    charset: Option<String>,
}

fn facts(rdf: &str) -> About {
    let mut own = About::default();
    let Some(root) = parse(rdf) else {
        return own;
    };
    for e in root.kids.iter().flat_map(|k| k.kids.iter()) {
        let value = e.attrs.iter().find(|a| a.0.ends_with("resource"));
        let value = value.map(|a| a.1.to_string()).filter(|v| !v.is_empty());
        let name = e.name.rsplit(':').next().unwrap_or("");
        match name.to_lowercase().as_str() {
            "indexfilename" => own.first = value,
            "charset" => own.charset = value,
            _ => {}
        }
    }
    own
}

fn kind_of(name: &str) -> &'static str {
    let ext = name.rsplit('.').next().unwrap_or("").to_lowercase();
    match ext.as_str() {
        "html" | "htm" => "text/html",
        "xhtml" | "xht" => "application/xhtml+xml",
        "css" => "text/css",
        "js" => "text/javascript",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "bmp" => "image/bmp",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "txt" => "text/plain",
        _ => "application/octet-stream",
    }
}

/// 头一样是网页本身，写成一个单文件网页。
pub fn single(all: &mut [Piece]) -> Vec<u8> {
    // 从这台电脑上的文件存的，网址是 `file:///…`，浏览器不肯给，换一个。
    for p in all.iter_mut() {
        if p.url.starts_with("file:") {
            let path = p.url.trim_start_matches("file:").trim_start_matches('/');
            p.url = format!("{NOWHERE}{path}");
        } else if p.url.is_empty() || p.url.starts_with("about:") {
            p.url = NOWHERE.to_owned();
        }
        let words = p.kind.starts_with("text/") || p.kind.ends_with("xml");
        if words && memchr::memmem::find(&p.body, b"file:///").is_some() {
            let text = String::from_utf8_lossy(&p.body).replace("file:///", NOWHERE);
            if str::from_utf8(&p.body).is_ok() {
                p.body = text.into_bytes();
            }
        }
    }
    let edge = "----=_Ariadne_Page";
    let main = all.first().map_or("", |p| p.url.as_str());
    let mut out = format!(
        "From: <Saved>\r\nSnapshot-Content-Location: {}\r\nMIME-Version: 1.0\r\n\
         Content-Type: multipart/related;\r\n\ttype=\"text/html\";\r\n\tboundary=\"{edge}\"\r\n\r\n",
        header(main)
    )
    .into_bytes();
    for (n, p) in all.iter().enumerate() {
        let kind = match p.kind.as_str() {
            "" if n == 0 => "text/html",
            "" => "application/octet-stream",
            k => k,
        };
        let charset = p.charset.as_ref();
        let charset = charset.map(|c| format!("; charset=\"{}\"", header(c)));
        let head = format!(
            "\r\n--{edge}\r\nContent-Type: {}{}\r\nContent-Transfer-Encoding: base64\r\n\
             Content-Location: {}\r\n\r\n",
            header(kind),
            charset.unwrap_or_default(),
            header(&p.url)
        );
        out.extend_from_slice(head.as_bytes());
        let own = base64::engine::general_purpose::STANDARD.encode(&p.body);
        for l in own.as_bytes().chunks(76) {
            out.extend_from_slice(l);
            out.extend_from_slice(b"\r\n");
        }
    }
    out.extend_from_slice(format!("\r\n--{edge}--\r\n").as_bytes());
    out
}

/// 写进头里的：不能换行；不是英文的转成百分号。
fn header(s: &str) -> String {
    let own: String = s.chars().filter(|c| !c.is_control() && *c != '"').collect();
    coded(&own, |b| b <= b' ' || b >= 0x7F)
}

/// 压缩包里的名字写成网址；有特别意思的几个字也转。
fn address(name: &str) -> String {
    coded(name, |b| b <= b' ' || b >= 0x7F || b"%?#".contains(&b))
}

fn coded(s: &str, odd: impl Fn(u8) -> bool) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if odd(b) {
            out.push_str(&format!("%{b:02X}"));
        } else {
            out.push(char::from(b));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use specular_core::CancelToken;

    use super::*;

    const PIXEL: &[u8] = b"GIF89a\x01\0\x01\0\x80\0\0\xFF\0\0\0\0\0!\xF9\x04\0\0\0\0\0,\0\0\0\0\x01\0\x01\0\0\x02\x02D\x01\0;";

    fn words(s: &dyn Session) -> String {
        let text = s.page_text(&CancelToken::new()).unwrap().unwrap();
        text.chars.iter().collect()
    }

    fn resource(url: &str, kind: &str, body: &[u8]) -> Value {
        let text = |t: &str| Value::Text(t.into());
        Value::Dict(vec![
            ("WebResourceURL".into(), text(url)),
            ("WebResourceMIMEType".into(), text(kind)),
            ("WebResourceTextEncodingName".into(), text("UTF-8")),
            ("WebResourceData".into(), Value::Data(body.to_vec())),
        ])
    }

    #[test]
    fn a_web_archive_shows_its_page() {
        if !web::ready() {
            return;
        }
        let page = "<title>t</title><link rel=stylesheet href=a.css><h1>First 字</h1>\
            <img src='https://example.com/x/a.gif'><iframe src='https://example.com/f'></iframe>";
        let frame = Value::Dict(vec![(
            "WebMainResource".into(),
            resource("https://example.com/f", "text/html", b"<p>FRAMED"),
        )]);
        let v = Value::Dict(vec![
            (
                "WebMainResource".into(),
                resource("https://example.com/x/", "text/html", page.as_bytes()),
            ),
            (
                "WebSubresources".into(),
                Value::List(vec![
                    resource("https://example.com/x/a.gif", "image/gif", PIXEL),
                    resource(
                        "https://example.com/x/a.css",
                        "text/css",
                        b"h1:after{content:'STYLED'}",
                    ),
                ]),
            ),
            ("WebSubframeArchives".into(), Value::List(vec![frame])),
        ]);
        for b in [plist::tests::binary(&v), plist::to_xml(&v).into_bytes()] {
            let source = Arc::new(Source::from_vec("a.webarchive", b));
            let s = crate::open(source).unwrap();
            let text = words(&*s);
            for w in ["First", "字", "STYLED", "FRAMED"] {
                assert!(text.contains(w), "{w}: {text}");
            }
            assert_eq!(crate::remarks::of(&*s), Vec::<String>::new());
        }
    }

    #[test]
    fn tabs_kept_together_follow_each_other() {
        if !web::ready() {
            return;
        }
        let rdf = |n: &str| {
            format!(
                "<?xml version=\"1.0\"?><RDF:RDF xmlns:MAF=\"http://maf.mozdev.org/metadata/rdf#\" \
                 xmlns:RDF=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><RDF:Description \
                 RDF:about=\"urn:root\"><MAF:indexfilename RDF:resource=\"{n}\"/><MAF:charset \
                 RDF:resource=\"GBK\"/></RDF:Description></RDF:RDF>"
            )
        };
        let pack = specular_office::fixture::zip(&[
            ("1/index.rdf", rdf("page.html").as_bytes()),
            (
                "1/page.html",
                b"<h1>One \xD6\xD0</h1><img src='page_files/a (1).gif'>",
            ),
            ("1/page_files/a (1).gif", PIXEL),
            ("2/index.html", b"<h1>Two"),
        ]);
        let s = crate::open(Arc::new(Source::from_vec("a.maff", pack))).unwrap();
        assert_eq!(s.page_count(), 2);
        let text = words(&*s);
        assert!(text.contains("One") && text.contains('中'), "{text}");
        assert!(words(&*s.open_page(1).unwrap()).contains("Two"));
        assert_eq!(crate::remarks::of(&*s), Vec::<String>::new());
    }

    #[test]
    fn broken_ones_are_refused() {
        for (name, b) in [
            ("a.webarchive", &b"bplist00"[..]),
            ("a.maff", b"PK\x03\x04"),
        ] {
            assert!(crate::open(Arc::new(Source::from_vec(name, b.to_vec()))).is_err());
        }
        assert_eq!(address("a (1)%字.png"), "a%20(1)%25%E5%AD%97.png");
    }
}
