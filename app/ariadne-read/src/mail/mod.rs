//! 邮件（.eml、.msg、.mbox……）、日历（.ics）和名片（.vcf）。
//!
//! 每封信换成一个网页，抬头是自己写的，正文是信里的网页或文字，在后台的 Edge 里排好印成 PDF。
//! 脚本一概不跑；放在网络上的图片不去拿：拿了，发信的人就知道你看过。

mod calendar;
mod mapi;
mod mime;
mod rtf;
mod sealed;
mod tnef;
mod view;
mod words;

pub(crate) use words::base64;

pub(crate) use words::whole as plain_text;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::{Value, json};
use specular_core::Source;
use specular_decode::{ContentsEntry, Result, Session};

use crate::web::{self, Batch, Paper};
use sealed::open as sealed;

/// 一份里最多排多少封信。
const MOST: usize = 500;
/// 日历、名片一页网页里放多少条。
const EACH: usize = 200;

/// 名字和地址，都可以是空的。
type Person = (String, String);

#[derive(Default)]
pub struct Letter {
    pub subject: String,
    pub from: Vec<Person>,
    pub to: Vec<Person>,
    pub cc: Vec<Person>,
    pub bcc: Vec<Person>,
    /// 从 1970 年起多少秒；读不懂的，写的是什么。
    pub date: Option<i64>,
    pub written: Option<String>,
    pub bodies: Vec<Body>,
    pub files: Vec<File>,
    /// 夹在里面的信。
    pub inside: Vec<Letter>,
    pub events: Vec<Event>,
    pub card: Option<Card>,
    /// 加了密，解不开。
    pub locked: bool,
    /// 没读的有几段。
    pub lost: usize,
}

pub enum Body {
    Html(String),
    Text(String),
}

impl Body {
    /// 有好几份时，哪份更像发信人看到的。
    fn rank(&self) -> u8 {
        match self {
            Body::Html(_) => 2,
            Body::Text(_) => 1,
        }
    }
}

/// 附件，或者正文里用到的图片。
#[derive(Default)]
pub struct File {
    pub name: String,
    pub kind: String,
    /// 正文里用 `cid:` 和它指过来。
    pub id: Option<String>,
    /// 正文里用网址指过来的。
    pub place: Option<String>,
    pub data: Vec<u8>,
}

/// 日历里的一件事。时间写成 `2023-04-05T10:20`，整天的只有日期。
#[derive(Clone, Default, Debug)]
pub struct Event {
    pub title: String,
    pub start: Option<String>,
    pub end: Option<String>,
    pub due: Option<String>,
    pub whole_day: bool,
    pub place: String,
    pub host: String,
    pub people: Vec<String>,
    pub repeat: String,
    pub address: String,
    pub note: String,
    pub cancelled: bool,
}

#[derive(Clone, Default, Debug)]
pub struct Card {
    pub name: String,
    pub fields: Vec<(Field, String)>,
    pub photo: Option<Vec<u8>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Nickname,
    Company,
    Department,
    Title,
    Phone,
    Fax,
    Mail,
    Chat,
    Address,
    Web,
    Birthday,
    Note,
}

/// 从 1970 年起多少秒，写成 `2023-04-05T10:20:30`。
fn stamp(t: i64) -> String {
    let (y, m, d) = crate::office::civil(t.div_euclid(86400));
    let s = t.rem_euclid(86400);
    let (h, n, s) = (s / 3600, s / 60 % 60, s % 60);
    format!("{y:04}-{m:02}-{d:02}T{h:02}:{n:02}:{s:02}")[..16].to_owned()
}

/// 世界时间换成这里的。
fn utc(t: i64) -> String {
    crate::office::review::local(&stamp(t))
}

/// `None`：内容不是这些。
pub fn open(source: &Arc<Source>, ext: &str) -> Option<Result<Arc<dyn Session>>> {
    let b = source.bytes();
    let mut told = Vec::new();
    let pages = match ext {
        "ics" | "ifb" | "vcs" => {
            let text = words::whole(b);
            let all = calendar::events(&text);
            if all.is_empty() && !text.to_ascii_uppercase().contains("BEGIN:VCALENDAR") {
                return None;
            }
            let title = calendar::title(&text).unwrap_or_default();
            view::events(&title, &all, EACH)
        }
        "vcf" | "vcard" => {
            let all = calendar::cards(&words::whole(b));
            if all.is_empty() {
                return None;
            }
            view::cards(&all, EACH)
        }
        _ => {
            let (letters, all) = letters(b, ext)?;
            if all > letters.len() {
                told.push(tf!(
                    "仅显示前 {n} 封邮件，共 {all} 封",
                    n = letters.len(),
                    all
                ));
            }
            view::letters(letters, &mut told)
        }
    };
    Some(print(source, &pages, told))
}

/// 读出每一封，和一共有多少封。
fn letters(b: &[u8], ext: &str) -> Option<(Vec<Letter>, usize)> {
    if specular_cfb::sniff(b) {
        return Some((vec![mapi::msg(b)?], 1));
    }
    match ext {
        "msg" | "oft" => None,
        "mbox" | "mbx" => {
            let all = split(b);
            if all.is_empty() {
                return None;
            }
            // 前面几封里一封也不像信的，不是邮箱。
            let real = |b: &&[u8]| mime::Part::new(b).is_letter();
            if !all.iter().take(5).any(real) {
                return None;
            }
            let shown = all.iter().take(MOST).map(|b| mime::letter(&unquoted(b)));
            Some((shown.collect(), all.len()))
        }
        _ => {
            // Apple 的邮件，第一行是信有多长，后面跟着它自己的记录。
            let mut b = b;
            let line = memchr::memchr(b'\n', b).unwrap_or(0);
            let size = std::str::from_utf8(&b[..line]).ok();
            if let Some(n) = size.and_then(|s| s.trim().parse::<usize>().ok()) {
                let rest = &b[line + 1..];
                b = &rest[..n.min(rest.len())];
            }
            // 开头的空行不算。
            let lead = b.iter().take_while(|c| c.is_ascii_whitespace()).count();
            let b = &b[lead..];
            let b = b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(b);
            mime::Part::new(b)
                .is_letter()
                .then(|| (vec![mime::letter(b)], 1))
        }
    }
}

/// 邮箱里的一封封：每封前面有一行 `From 谁 什么时候`。
fn split(b: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut at = 0;
    while let Some(i) = memchr::memmem::find(&b[at..], b"From ").map(|i| at + i) {
        at = i + 5;
        let before = &b[..i];
        let first = before.iter().all(u8::is_ascii_whitespace);
        // 前面要有空行；正文里碰巧这样开头的一行，后面不会有时间。
        if !first && !before.ends_with(b"\n\n") && !before.ends_with(b"\n\r\n") {
            continue;
        }
        let end = memchr::memchr(b'\n', &b[i..]).map_or(b.len(), |e| i + e);
        if first
            || b[i..end].contains(&b':')
            || b[i..end].iter().filter(|c| c.is_ascii_digit()).count() >= 4
        {
            starts.push((i, (end + 1).min(b.len())));
        }
    }
    let ends = starts.iter().skip(1).map(|s| s.0).chain([b.len()]);
    starts.iter().zip(ends).map(|(s, e)| &b[s.1..e]).collect()
}

/// 正文里以 `From ` 开头的行，存的时候前面加了 `>`。
fn unquoted(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len());
    for line in b.split_inclusive(|c| *c == b'\n') {
        let own = line.iter().take_while(|c| **c == b'>').count();
        let cut = usize::from(own > 0 && line[own..].starts_with(b"From "));
        out.extend_from_slice(&line[cut..]);
    }
    out
}

/// 一个要印的网页，和它用到的东西。
pub struct Page {
    pub html: String,
    /// 目录里叫什么、第几层；`None` 不进目录。
    pub title: Option<(String, u32)>,
    pub files: Vec<Vec<u8>>,
}

type Picture = Arc<Vec<u8>>;

struct Job<'a> {
    pages: &'a [Page],
    /// 要过、没给成的图片。
    lost: Mutex<HashSet<String>>,
    /// 换过格式的图片。
    made: Mutex<HashMap<(usize, usize), Option<Picture>>>,
}

/// 网页排多宽（CSS 像素）；信里的内容更宽时照它的，但有个头。
const WIDTH: f64 = 820.0;
const WIDEST: f64 = 2600.0;
const TALL: f64 = 1.414;

/// 在这个宽度下，内容实际占到多宽、多高，有没有底色。
const LOOK: &str = include_str!("look.js");

impl Batch for Job<'_> {
    fn address(&self, i: usize, _: bool) -> String {
        format!("{}{i}/", crate::site::HOME)
    }

    fn serve(&self, address: &str, picture: bool) -> Option<(Vec<u8>, String)> {
        let find = || {
            let own = address.strip_prefix(crate::site::HOME)?;
            let (i, file) = own.split_once('/')?;
            let i: usize = i.parse().ok()?;
            let page = self.pages.get(i)?;
            if file.is_empty() {
                let html = page.html.as_bytes().to_vec();
                return Some((html, "text/html; charset=utf-8".to_owned()));
            }
            let n: usize = file.strip_prefix('p')?.parse().ok()?;
            let b = page.files.get(n)?;
            if let Some(kind) = crate::office::web_kind(b) {
                return Some((b.clone(), kind.to_owned()));
            }
            // 浏览器不认识的，换成 PNG。
            let mut made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
            let png = made.entry((i, n)).or_insert_with(|| {
                let p = crate::pixels::decode_rgba("picture", b)?;
                crate::office::png(&p).map(Arc::new)
            });
            png.as_ref().map(|b| (b.to_vec(), "image/png".to_owned()))
        };
        let found = find().filter(|f| f.0.len() <= web::MOST);
        if picture && found.is_none() {
            let mut lost = self.lost.lock().unwrap_or_else(PoisonError::into_inner);
            lost.insert(address.to_owned());
        }
        found
    }

    fn look(&self, _: usize) -> String {
        LOOK.to_owned()
    }

    fn paper(&self, _: usize, seen: &Value) -> Paper {
        let n = |i: usize| seen[i].as_f64();
        let wide = n(0).unwrap_or(WIDTH).ceil().clamp(WIDTH, WIDEST);
        // 有底色的铺满，免得露出白条。
        let edge = if n(2) == Some(1.0) { 0.0 } else { 0.35 };
        // 短的信，纸也短一些。
        let long = n(1).unwrap_or(f64::MAX) + edge * 2.0 * 96.0 + 24.0;
        let wide = wide + edge * 2.0 * 96.0;
        let tall = long.clamp(wide * 0.5, wide * TALL);
        Paper::Print(json!({
            "printBackground": true,
            "paperWidth": wide / 96.0,
            "paperHeight": tall / 96.0,
            "marginTop": edge, "marginBottom": edge, "marginLeft": edge, "marginRight": edge,
            "generateTaggedPDF": web::tagged(),
        }))
    }
}

fn print(source: &Arc<Source>, pages: &[Page], mut told: Vec<String>) -> Result<Arc<dyn Session>> {
    let setter = web::typesetter();
    let setter =
        setter.ok_or_else(|| crate::told(t!("排版需要 Microsoft Edge，但未在此计算机上找到")))?;
    let job = Job {
        pages,
        lost: Mutex::default(),
        made: Mutex::default(),
    };
    let pdfs = setter.print_all(pages.len(), &job)?;
    // 一份也不会是空白的；真有，它的目录也不要。
    let titles: Vec<_> = (pages.iter().zip(&pdfs))
        .filter(|p| p.1.is_some())
        .map(|p| p.0.title.clone())
        .collect();
    let parts = web::Parts {
        pdfs: pdfs.into_iter().flatten().collect(),
        links: Vec::new(),
    };
    let (inner, starts) = crate::chain::bind(source, parts)?;
    web::printed(source, web::tagged());
    let contents = titles.into_iter().zip(starts).filter_map(|(t, page)| {
        let (title, depth) = t?;
        Some(ContentsEntry {
            title: title.as_str().into(),
            depth: depth as _,
            page: Some(page),
        })
    });
    let lost = job
        .lost
        .into_inner()
        .unwrap_or_else(PoisonError::into_inner);
    if !lost.is_empty() {
        told.push(tf!(
            "{n} 个图片或样式文件未加载（文件不存在，或需要连接网络）",
            n = lost.len()
        ));
    }
    let contents = contents.collect();
    Ok(crate::office::covered(source, inner, contents, told))
}

#[cfg(test)]
pub(crate) mod tests;
