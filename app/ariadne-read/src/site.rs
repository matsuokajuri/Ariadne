//! 喂给后台浏览器的网页：网页本身和它旁边的图片、样式都由这边递过去，浏览器不直接读文件。
//!
//! 网页的网址是编出来的 https 地址，不是 `file:`，浏览器自己就不许它去碰本机文件和网络共享
//! （`file://主机/…`、`\\主机\…`）；它要的每一样东西都要先问过这里，这里只给显示用得着的几类，
//! 脚本想读的数据一概不给。

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::Arc;

use base64::Engine;
use serde_json::{Value, json};
use specular_core::Source;
use specular_textdoc::Charset;

use crate::coding;

/// `.invalid` 是保留的，任何网络上都不会有这个名字。
pub const HOME: &str = "https://page.invalid/";
/// 和浏览器之间一句话最多一百兆上下，大的分成这么大的几段给。
pub const PART: usize = 32 << 20;
/// 要第几段，写在网址最后的记号。
pub const WHICH: &str = "?~part=";
/// 网页旁边的东西，太大的不要（录像之类，印出来也看不到）。
const BIG: u64 = 64 << 20;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Html,
    Xhtml,
    /// 单文件网页：浏览器只肯从文件里开，图片都在文件里面。
    Packed,
}

impl Kind {
    pub fn of(ext: &str) -> Kind {
        match ext {
            "mhtml" | "mht" => Kind::Packed,
            "xhtml" | "xht" => Kind::Xhtml,
            _ => Kind::Html,
        }
    }
}

pub(crate) type Headers = Vec<(&'static str, String)>;

pub struct Site {
    page: Arc<Source>,
    kind: Kind,
    /// 网页自己的路径，照网址的写法：`C:/a/b.html`、`/主机/共享/b.html`。
    own: String,
    /// 不让浏览器自己认编码的，换好的文字。
    decoded: Option<(String, Charset)>,
    /// 太大、一次给不完的网页。
    large: Option<Large>,
    /// 网页里的脚本不跑。
    quiet: bool,
    /// 整个窗口那一格叫什么，别的都是网页里的分框。
    frame: String,
    /// 要过、没给成的图片和样式。
    lost: RefCell<HashSet<String>>,
    /// 要过、没给成的脚本、分框和数据。
    others: RefCell<HashSet<String>>,
}

/// 没加载的有几个。
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Lost {
    /// 图片和样式。
    pub pictures: usize,
    /// 脚本、分框里的网页、脚本要的数据。
    pub others: usize,
}

/// 统计、广告用的，少了它们网页的内容不缺什么。
const IDLE: &[&str] = &[
    "google-analytics.com/",
    "googletagmanager.com/",
    "googlesyndication.com/",
    "googletagservices.com/",
    "googleadservices.com/",
    "doubleclick.net/",
    "facebook.net/",
    "facebook.com/tr",
    "hm.baidu.com/",
    "cnzz.com/",
    "clarity.ms/",
    "hotjar.com/",
    "scorecardresearch.com/",
    "cloudflareinsights.com/",
    "amazon-adsystem.com/",
    "adnxs.com/",
    "criteo.",
    "taboola.com/",
    "outbrain.com/",
    "sentry.io/",
    "/gtag/js",
    "/beacon",
];

/// 太大的网页换成文字，先给一页小的，由它把下文一段段要来接在自己后面。
struct Large {
    text: String,
    /// 最前面声明文档类型的那一句到哪儿为止。
    start: usize,
    /// 换成文字以前是什么编码。
    coding: String,
}

impl Large {
    fn new(b: &[u8], decoded: Option<&(String, Charset)>) -> Large {
        let (text, coding) = match decoded {
            Some((text, c)) => (local(text.as_bytes()), c.name().to_owned()),
            None => {
                let e = declared(b);
                (local(e.decode(b).0.as_bytes()), e.name().to_owned())
            }
        };
        let text = String::from_utf8(text)
            .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
        let lead = text.len() - text.trim_start().len();
        let kind = text.get(lead..lead + 9);
        let start = kind
            .filter(|k| k.eq_ignore_ascii_case("<!doctype"))
            .and_then(|_| text[lead..].find('>'))
            .map_or(0, |i| lead + i + 1);
        Large {
            text,
            start,
            coding,
        }
    }

    /// 先全部要来再写：网页可以自己写明不许再要东西。
    fn first(&self) -> String {
        format!(
            "{}<script nonce=\"own\">{{const s=[];for(let i=0;i<{};i++){{const \
             x=new XMLHttpRequest;x.open(\"GET\",\"{WHICH}\"+i,false);x.send();\
             s.push(x.responseText)}}document.currentScript.remove();\
             for(const t of s)document.write(t)}}</script>",
            &self.text[..self.start],
            parts(&self.text[self.start..]).count(),
        )
    }
}

/// 把很长的一段字分成几段。
pub fn parts(mut text: &str) -> impl Iterator<Item = &str> {
    std::iter::from_fn(move || {
        let (part, rest) = text.split_at(text.floor_char_boundary(PART));
        text = rest;
        (!part.is_empty()).then_some(part)
    })
}

/// 网页写着是什么编码；没写的，内容是 UTF-8 就是 UTF-8，不然照浏览器的习惯。
fn declared(b: &[u8]) -> &'static encoding_rs::Encoding {
    if let Some((e, _)) = encoding_rs::Encoding::for_bom(b) {
        return e;
    }
    let head = b[..b.len().min(4096)].to_ascii_lowercase();
    let named = memchr::memmem::find(&head, b"charset=").and_then(|i| {
        let rest = head[i + 8..].trim_ascii_start();
        let rest = rest.strip_prefix(b"\"").unwrap_or(rest);
        let end = rest
            .iter()
            .position(|c| !c.is_ascii_alphanumeric() && !b"-_:".contains(c));
        encoding_rs::Encoding::for_label(&rest[..end.unwrap_or(rest.len())])
    });
    match named {
        // 能读出这句话来，就不会是 UTF-16。
        Some(e) if e.is_ascii_compatible() => e,
        Some(_) => encoding_rs::UTF_8,
        None if std::str::from_utf8(b).is_ok() => encoding_rs::UTF_8,
        None => encoding_rs::WINDOWS_1252,
    }
}

impl Site {
    pub fn new(page: &Arc<Source>, kind: Kind) -> Site {
        let decoded = coding::decoded(page)
            .filter(|_| kind != Kind::Packed)
            .map(|(t, c)| (t.into_owned(), c));
        let large = kind != Kind::Packed && page.bytes().len() > PART;
        Site {
            page: Arc::clone(page),
            kind,
            own: slashed_path(page.path()),
            large: large.then(|| Large::new(page.bytes(), decoded.as_ref())),
            quiet: false,
            decoded,
            frame: String::new(),
            lost: RefCell::default(),
            others: RefCell::default(),
        }
    }

    /// 网页里的脚本不跑。平常由浏览器管；太大的网页要靠一段脚本接起来，不能都关掉。
    pub fn quiet(self) -> Site {
        Site {
            quiet: true,
            ..self
        }
    }

    /// 单文件网页（MHTML）：整份交给浏览器自己拆。
    pub fn packed(&self) -> bool {
        self.kind == Kind::Packed
    }

    /// 网页太大，要分几段给。
    pub fn large(&self) -> bool {
        self.large.is_some()
    }

    /// 网页要开在哪一格里。
    pub fn within(self, frame: &str) -> Site {
        Site {
            frame: frame.to_owned(),
            ..self
        }
    }

    /// 网页按什么编码读：空的是浏览器自己认，`None` 是写在文件里、不用问的。
    pub fn told(&self) -> Option<&str> {
        if let Some(large) = &self.large {
            return Some(&large.coding);
        }
        let own = self.decoded.as_ref().map_or("", |d| d.1.name());
        (self.kind != Kind::Packed).then_some(own)
    }

    /// 有几样东西没加载。
    pub fn lost(&self) -> Lost {
        Lost {
            pictures: self.lost.borrow().len(),
            others: self.others.borrow().len(),
        }
    }

    /// 这些没加载也不缺什么。
    pub fn forget(&self, idle: impl Fn(&str) -> bool) {
        self.lost.borrow_mut().retain(|url| !idle(url));
        self.others.borrow_mut().retain(|url| !idle(url));
    }

    pub fn address(&self) -> String {
        if self.kind == Kind::Packed {
            return file_address(self.page.path());
        }
        format!("{HOME}{}", escaped(&self.own))
    }

    /// 浏览器要一样东西（`Fetch.requestPaused`），该对它说什么。
    pub fn answer(&self, asked: &Value) -> (&'static str, Value) {
        let id = &asked["requestId"];
        let what = asked["resourceType"].as_str().unwrap_or("");
        let url = asked["request"]["url"].as_str().unwrap_or("");
        // 写在网页里面的、网页自己做出来的，没有去读什么。
        let inside = url.starts_with("data:") || url.starts_with("blob:");
        let itself = self.kind == Kind::Packed && plain(url) == plain(&self.address());
        if inside || itself {
            return ("Fetch.continueRequest", json!({ "requestId": id }));
        }
        match self.serve(what, url) {
            Some((body, headers)) => {
                let headers: Vec<Value> = headers
                    .iter()
                    .map(|(name, value)| json!({ "name": name, "value": value }))
                    .collect();
                (
                    "Fetch.fulfillRequest",
                    json!({
                        "requestId": id, "responseCode": 200, "responseHeaders": headers,
                        "body": base64::engine::general_purpose::STANDARD.encode(body),
                    }),
                )
            }
            None if matches!(what, "Image" | "Stylesheet") => {
                self.lost.borrow_mut().insert(url.to_owned());
                let answer = json!({ "requestId": id, "errorReason": "Failed" });
                ("Fetch.failRequest", answer)
            }
            None => {
                let whole = what == "Document" && asked["frameId"] == json!(self.frame);
                let told = matches!(
                    what,
                    "Script" | "Document" | "XHR" | "Fetch" | "EventSource"
                );
                if told && !whole && !IDLE.iter().any(|w| url.contains(w)) {
                    self.others.borrow_mut().insert(url.to_owned());
                }
                // 要去别处的网页说“取消了”，浏览器就留在原来那一页，不换成出错的页面。
                let why = if what == "Document" {
                    "Aborted"
                } else {
                    "Failed"
                };
                (
                    "Fetch.failRequest",
                    json!({ "requestId": id, "errorReason": why }),
                )
            }
        }
    }

    fn serve(&self, what: &str, url: &str) -> Option<(Vec<u8>, Headers)> {
        if let (Some(large), Some((page, n))) = (&self.large, url.rsplit_once(WHICH)) {
            let own = plain(page.strip_prefix(HOME)?)? == self.own;
            let part = parts(&large.text[large.start..]).nth(n.parse().ok()?);
            let kind = ("Content-Type", "text/plain; charset=utf-8".to_owned());
            return part
                .filter(|_| own)
                .map(|p| (p.as_bytes().to_vec(), vec![kind]));
        }
        let shown = matches!(
            what,
            "Document" | "Stylesheet" | "Image" | "Font" | "Script" | "Media" | "TextTrack"
        );
        if what == "Script" && !url.starts_with(HOME) {
            return crate::mermaid::program(url);
        }
        let asked = url.strip_prefix(HOME).filter(|_| shown)?;
        let asked = asked.split(['?', '#']).next().unwrap_or("");
        let asked = plain(asked)?;
        let mut headers = vec![("X-Content-Type-Options", "nosniff".to_owned())];
        if let Some(large) = self.large.as_ref().filter(|_| asked == self.own) {
            // 先给的那一小段只有英文字母；旁边没写编码的样式表跟着网页的编码读。
            let wide = large.coding.to_ascii_lowercase().starts_with("utf-16");
            let name = if wide { "utf-8" } else { &large.coding };
            headers.push(("Content-Type", format!("text/html; charset={name}")));
            if self.quiet {
                let rule = "script-src 'nonce-own'";
                headers.push(("Content-Security-Policy", rule.to_owned()));
            }
            return Some((large.first().into_bytes(), headers));
        }
        let (body, kind) = if asked == self.own {
            let body = match &self.decoded {
                Some((text, _)) => text.clone().into_bytes(),
                None => self.page.bytes().to_vec(),
            };
            let kind = match self.kind {
                Kind::Xhtml => "application/xhtml+xml",
                _ => "text/html",
            };
            (body, kind)
        } else {
            let path = beside(&self.own, &asked)?;
            let kind = media(&path);
            if what == "Document" {
                // 分框里的网页各算各的，别的网页里的脚本看不到它的内容。
                if !matches!(kind, "text/html" | "application/xhtml+xml") {
                    return None;
                }
                headers.push(("Content-Security-Policy", "sandbox allow-scripts".into()));
            }
            // 分框里的网页也要能用旁边的字体。
            if what == "Font" {
                headers.push(("Access-Control-Allow-Origin", "*".into()));
            }
            let size = std::fs::metadata(&path).ok().filter(|m| m.is_file())?.len();
            let body = (size <= BIG).then(|| std::fs::read(&path).ok()).flatten()?;
            (body, kind)
        };
        let kind = match kind {
            "text/html" | "application/xhtml+xml" => {
                let body = local(&body);
                let told = asked == self.own && self.decoded.is_some();
                let kind = if told || unnamed_utf8(&body) {
                    format!("{kind}; charset=utf-8")
                } else {
                    kind.to_owned()
                };
                headers.push(("Content-Type", kind));
                return Some((body, headers));
            }
            "text/css" => {
                headers.push(("Content-Type", kind.to_owned()));
                return Some((local(&body), headers));
            }
            _ => kind,
        };
        headers.push(("Content-Type", kind.to_owned()));
        Some((body, headers))
    }
}

/// `own` 里写的路径 `asked` 指的是哪个文件：只认和网页同一个盘、同一个共享文件夹里的。
pub fn beside(own: &str, asked: &str) -> Option<PathBuf> {
    let root = root(own)?;
    let mut rest = match asked.get(..root.len()) {
        Some(r) if r.eq_ignore_ascii_case(root) => &asked[root.len()..],
        // 从 `/` 写起的，算从盘的根目录数起。
        _ if !asked.contains(':') && !root.starts_with('/') => asked,
        _ => return None,
    };
    rest = rest.trim_start_matches('/');
    let fine = |part: &str| {
        !matches!(part, "" | "." | "..")
            && !part.contains(['\\', ':', '\0', '*', '?', '"', '<', '>', '|'])
            && !device(part)
    };
    if !rest.split('/').all(fine) {
        return None;
    }
    let root = if root.starts_with('/') {
        format!("/{root}")
    } else {
        root.to_owned()
    };
    Some(PathBuf::from(
        format!("{root}{rest}").replace('/', std::path::MAIN_SEPARATOR_STR),
    ))
}
/// 盘或者共享文件夹那一截：`C:/`、`/主机/共享/`。
fn root(own: &str) -> Option<&str> {
    let end = match own.strip_prefix('/') {
        Some(rest) => {
            let host = rest.find('/')?;
            1 + host + 1 + rest[host + 1..].find('/')?
        }
        None => own.find('/').filter(|&i| own[..i].ends_with(':'))?,
    };
    Some(&own[..=end])
}

/// `CON`、`NUL`、`COM1` 这些名字不是文件，是设备。
pub fn device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").trim_end();
    let stem = stem.to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|n| n.chars().count() == 1)
}

/// 不管写的是不是全的，都照网址的写法给全。
pub fn slashed_path(path: &Path) -> String {
    slashed(&std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()))
}

/// 路径照网址的写法：`C:/a/b.html`、`/主机/共享/b.html`。
fn slashed(path: &Path) -> String {
    let Some(Component::Prefix(p)) = path.components().next() else {
        return path.to_string_lossy().replace('\\', "/");
    };
    let head = match p.kind() {
        Prefix::Disk(d) | Prefix::VerbatimDisk(d) => format!("{}:", char::from(d)),
        Prefix::UNC(host, share) | Prefix::VerbatimUNC(host, share) => {
            format!("/{}/{}", host.to_string_lossy(), share.to_string_lossy())
        }
        _ => p.as_os_str().to_string_lossy().into_owned(),
    };
    let rest: PathBuf = path.components().skip(1).collect();
    let rest = rest.to_string_lossy().replace('\\', "/");
    format!("{head}/{}", rest.trim_start_matches('/'))
}

/// 单文件网页里浏览器不认的两种写法：换行只写了一半的整页空白；
/// 图片的地址写成 `file:///…` 的（Word 就这样存），图片全是坏的。返回改好的一份，不用改的是 `None`。
pub fn mended(b: &[u8]) -> Option<Vec<u8>> {
    let head = &b[..b.len().min(4096)];
    let bare = !head.windows(2).any(|w| w == b"\r\n") && head.contains(&b'\n');
    let mut out: Vec<u8> = Vec::with_capacity(b.len() + b.len() / 16);
    let mut changed = bare;
    // 在每一部分的头里，还是在内容里。
    let mut header = true;
    for line in b.split_inclusive(|c| *c == b'\n') {
        let end = line.strip_suffix(b"\n").unwrap_or(line);
        let end = end.strip_suffix(b"\r").unwrap_or(end);
        if end.starts_with(b"--") {
            header = true;
        } else if end.is_empty() {
            header = false;
        }
        let from = out.len();
        out.extend_from_slice(if bare { end } else { line });
        if bare && line.ends_with(b"\n") {
            out.extend_from_slice(b"\r\n");
        }
        let low = end.to_ascii_lowercase();
        let at = |what: &[u8]| low.windows(what.len()).position(|w| w == what);
        let places: &[&[u8]] = if header {
            &[b"content-location: file:///", b"content-location:file:///"]
        } else {
            &[b"src=3d\"file:///", b"src=\"file:///"]
        };
        if let Some((i, p)) = places.iter().find_map(|p| Some((at(p)?, p))) {
            let to = from + i + p.len();
            out.splice(to - 8..to, *b"http://file.invalid/");
            changed = true;
        }
    }
    changed.then_some(out)
}

/// 单文件网页要从文件里开，这是它的网址。
fn file_address(path: &Path) -> String {
    let p = slashed(path);
    // 网络共享里的是 `file://主机/共享/…`。
    let head = if p.starts_with('/') {
        "file:/"
    } else {
        "file:///"
    };
    format!("{head}{}", escaped(&p))
}

pub fn escaped(path: &str) -> String {
    let mut s = String::with_capacity(path.len() * 2);
    for b in path.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b':' | b'-' | b'_' | b'.' | b'~' => {
                s.push(char::from(b));
            }
            _ => s.push_str(&format!("%{b:02X}")),
        }
    }
    s
}

/// `%20` 这样的换回原来的字；换出来不是文字的返回 `None`。
pub fn plain(url: &str) -> Option<String> {
    let mut out = Vec::with_capacity(url.len());
    let digit = |b: Option<&u8>| char::from(*b?).to_digit(16);
    let mut b = url.as_bytes();
    while let Some((&c, rest)) = b.split_first() {
        b = rest;
        match (c, digit(rest.first()), digit(rest.get(1))) {
            (b'%', Some(h), Some(l)) => {
                out.push((h * 16 + l) as u8);
                b = &rest[2..];
            }
            _ => out.push(c),
        }
    }
    String::from_utf8(out).ok()
}

fn media(path: &Path) -> &'static str {
    let ext = path.extension().unwrap_or_default().to_string_lossy();
    match ext.to_ascii_lowercase().as_str() {
        "html" | "htm" | "shtml" => "text/html",
        "xhtml" | "xht" => "application/xhtml+xml",
        "css" => "text/css",
        "js" | "mjs" => "text/javascript",
        "vtt" => "text/vtt",
        "svg" => "image/svg+xml",
        "png" | "apng" => "image/png",
        "jpg" | "jpeg" | "jpe" | "jfif" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "ogv" => "video/ogg",
        // 图片认内容不认名字，这样写也看得到；样式和脚本不行，免得别的文件被当成它们来读。
        _ => "application/octet-stream",
    }
}

/// 内容是 UTF-8、自己却没说是什么编码的网页。浏览器只替本机文件猜 UTF-8，这里要替它说。
fn unnamed_utf8(body: &[u8]) -> bool {
    let head = body[..body.len().min(4096)].to_ascii_lowercase();
    let says = |w: &[u8]| head.windows(w.len()).any(|h| h == w);
    let marked = body.starts_with(&[0xEF, 0xBB, 0xBF])
        || body.starts_with(&[0xFF, 0xFE])
        || body.starts_with(&[0xFE, 0xFF]);
    !marked
        && !says(b"charset")
        && !says(b"encoding=")
        && !body.is_ascii()
        && std::str::from_utf8(body).is_ok()
}

/// 有的程序把图片和样式的地址写成 `file:///C:/…`，换成从根目录写起的，还找得到。
/// 正文里的、点了才去的链接都不动。
fn local(body: &[u8]) -> Vec<u8> {
    const FILE: &[u8] = b"file:///";
    let mut out = Vec::with_capacity(body.len());
    let mut from = 0;
    let mut at = 0;
    while let Some(i) = memchr::memchr2(b'f', b'F', &body[at..]).map(|i| at + i) {
        at = i + 1;
        let found = body
            .get(i..i + FILE.len() + 2)
            .is_some_and(|w| w[..FILE.len()].eq_ignore_ascii_case(FILE) && w[9] == b':');
        if found && loads(&body[i.saturating_sub(512)..i]) {
            out.extend_from_slice(&body[from..i]);
            out.push(b'/');
            from = i + FILE.len();
            at = from;
        }
    }
    out.extend_from_slice(&body[from..]);
    out
}

/// `before` 后面接着的地址是要装进来的，不是给人点的。
fn loads(before: &[u8]) -> bool {
    let trim = |b: &[u8]| b.trim_ascii_end().len();
    let mut b = &before[..trim(before)];
    b = b.strip_suffix(b"\"").or(b.strip_suffix(b"'")).unwrap_or(b);
    b = &b[..trim(b)];
    let ends = |b: &[u8], w: &str| {
        b.len() >= w.len() && b[b.len() - w.len()..].eq_ignore_ascii_case(w.as_bytes())
    };
    if ends(b, "url(") || ends(b, "@import") {
        return true;
    }
    let Some(b) = b.strip_suffix(b"=") else {
        return false;
    };
    let b = &b[..trim(b)];
    if ["src", "background", "poster"].iter().any(|w| ends(b, w)) {
        return true;
    }
    let tag = b.iter().rposition(|&c| c == b'<').map(|i| &b[i..]);
    ends(b, "href") && tag.is_some_and(|t| t.len() > 5 && t[..5].eq_ignore_ascii_case(b"<link"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site(path: &str) -> Site {
        let page = Source::from_vec(PathBuf::from(path), b"<p>x</p>".to_vec());
        Site::new(&Arc::new(page), Kind::Html)
    }

    #[test]
    fn addresses_of_files() {
        let at = |p: &str| file_address(Path::new(p));
        assert_eq!(at(r"C:\a b\中.html"), "file:///C:/a%20b/%E4%B8%AD.html");
        assert_eq!(at(r"\\nas\x\1#2.htm"), "file://nas/x/1%232.htm");
        assert_eq!(at(r"\\?\C:\a\1.htm"), "file:///C:/a/1.htm");
        assert_eq!(
            site(r"C:\a b\中.html").address(),
            "https://page.invalid/C:/a%20b/%E4%B8%AD.html"
        );
        assert_eq!(
            site(r"\\nas\x\1.htm").address(),
            "https://page.invalid//nas/x/1.htm"
        );
    }

    #[test]
    fn large_pages_come_in_parts() {
        let all = "é".repeat(PART / 2 + 3);
        let cut: Vec<_> = parts(&all).map(str::len).collect();
        assert_eq!(cut, [PART, 6]);
        assert_eq!(parts(&all[..PART]).count(), 1);
        assert_eq!(parts("").count(), 0);
        let name = |b: &[u8]| declared(b).name();
        assert_eq!(name(b"<meta charset=\"GB2312\">\xD6\xD0"), "GBK");
        assert_eq!(name(b"<meta content='text/html; charset=big5'>"), "Big5");
        assert_eq!(name(b"<meta charset=utf-16>"), "UTF-8");
        assert_eq!(name("<p>中".as_bytes()), "UTF-8");
        assert_eq!(name(b"<p>\xE9"), "windows-1252");
        let page = |b: &[u8]| Large::new(b, None);
        let first = page(b" <!doctype html>\n<p>x").first();
        assert!(first.starts_with(" <!doctype html><script "), "{first}");
        assert!(page(b"<p>x").first().starts_with("<script "));
    }

    #[test]
    fn only_files_beside_the_page() {
        let s = site(r"C:\a\b.html");
        let path = |p: &str| beside(&s.own, p).map(|p| p.to_string_lossy().into_owned());
        assert_eq!(path("C:/a/x.png").as_deref(), Some(r"C:\a\x.png"));
        assert_eq!(path("c:/x/y.css").as_deref(), Some(r"C:\x\y.css"));
        assert_eq!(path("img/x.png").as_deref(), Some(r"C:\img\x.png"));
        assert_eq!(path("/nas/x/1.png").as_deref(), Some(r"C:\nas\x\1.png"));
        for bad in [
            "D:/x.png",
            "C:/a/../../x.png",
            r"C:/a/..\x.png",
            "C:/a/x.png:other",
            "C:/a/CON",
            "C:/a/com1.png",
            "",
        ] {
            assert_eq!(path(bad), None, "{bad}");
        }
        let s = site(r"\\nas\share\a\b.html");
        let path = |p: &str| beside(&s.own, p).map(|p| p.to_string_lossy().into_owned());
        let own = path("/nas/share/a/x.png");
        assert_eq!(own.as_deref(), Some(r"\\nas\share\a\x.png"));
        for bad in ["/evil/share/x.png", "/nas/pipe/x", "x.png", "C:/x.png"] {
            assert_eq!(path(bad), None, "{bad}");
        }
    }

    #[test]
    fn scripts_get_no_data() {
        let dir = std::env::temp_dir().join(format!("ariadne-site-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.css"), "p{}").unwrap();
        std::fs::write(dir.join("a.txt"), "secret").unwrap();
        std::fs::write(dir.join("f.html"), "<p>f").unwrap();
        let s = site(&dir.join("b.html").to_string_lossy());
        let url = |n: &str| s.address().replace("b.html", n);
        let kind = |what: &str, n: &str| {
            s.serve(what, &url(n)).map(|(_, h)| {
                h.iter()
                    .map(|(k, v)| format!("{k}: {v}"))
                    .collect::<Vec<_>>()
                    .join("; ")
            })
        };
        assert!(kind("Stylesheet", "a.css").unwrap().contains("text/css"));
        assert!(kind("Document", "f.html").unwrap().contains("sandbox"));
        assert!(!kind("Document", "b.html").unwrap().contains("sandbox"));
        // 当成样式、脚本来要，得到的类型浏览器也不认。
        assert!(kind("Script", "a.txt").unwrap().contains("octet-stream"));
        for what in ["XHR", "Fetch", "Other", "EventSource", "Ping", "Manifest"] {
            assert_eq!(kind(what, "a.css"), None, "{what}");
        }
        assert_eq!(kind("Document", "a.txt"), None);
        assert_eq!(s.serve("Image", "https://example.com/a.png"), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn pages_that_do_not_say_their_encoding() {
        assert!(unnamed_utf8("<p>中文</p>".as_bytes()));
        assert!(!unnamed_utf8(b"<p>abc</p>"));
        assert!(!unnamed_utf8("<meta charset=utf-8><p>中文".as_bytes()));
        assert!(!unnamed_utf8(&[b'<', b'p', b'>', 0xD6, 0xD0, 0xCE, 0xC4]));
    }

    #[test]
    fn mends_single_file_pages() {
        let page = "MIME-Version: 1.0\r\n\r\n--x\r\nContent-Location: file:///C:/a/b.png\r\n\r\nabc src=3D\"file:///C:/a/b.png\"\r\n";
        let fixed = String::from_utf8(mended(page.as_bytes()).unwrap()).unwrap();
        assert!(fixed.contains("Content-Location: http://file.invalid/C:/a/b.png\r\n"));
        assert!(fixed.contains("src=3D\"http://file.invalid/C:/a/b.png\""));
        assert!(mended(b"MIME-Version: 1.0\r\n\r\nabc\r\n").is_none());
        assert_eq!(
            mended(b"MIME-Version: 1.0\n\nabc").unwrap(),
            b"MIME-Version: 1.0\r\n\r\nabc"
        );
    }

    #[test]
    fn full_paths_of_pictures() {
        let to = |s: &str| String::from_utf8(local(s.as_bytes())).unwrap();
        assert_eq!(
            to("<img src=\"file:///C:/a.png\">"),
            "<img src=\"/C:/a.png\">"
        );
        assert_eq!(to("a{b:url(FILE:///D:/a.png)}"), "a{b:url(/D:/a.png)}");
        assert_eq!(
            to("<link rel=x href='file:///C:/a.css'>"),
            "<link rel=x href='/C:/a.css'>"
        );
        for same in [
            "<a href=\"file:///C:/a.html\">file:///C:/a.html</a>",
            "<img src=\"file://nas/a.png\">",
            "fi",
        ] {
            assert_eq!(to(same), same);
        }
    }
}
