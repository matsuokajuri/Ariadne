//! 邮件（.eml、.msg、.mbox……）和整个邮箱（.pst、.ost、.dbx、.olm）、日历（.ics）和名片（.vcf），
//! 还有写法差不多的 Evernote 笔记（.enex）。
//!
//! 每封信换成一个网页，抬头是自己写的，正文是信里的网页或文字，在后台的 Edge 里排好印成 PDF。
//! 脚本一概不跑；放在网络上的图片不去拿：拿了，发信的人就知道你看过。

mod boxes;
mod calendar;
mod mapi;
mod mime;
mod notes;
mod pst;
mod rtf;
pub(crate) mod sealed;
mod tnef;
pub(crate) mod view;
mod words;

pub(crate) use words::base64;

pub(crate) use words::whole as plain_text;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::{Value, json};
use specular_core::Source;
use specular_decode::{ContentsEntry, Format, Result, Session};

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
    /// 内容没有读进来的，有多大。
    pub size: Option<u64>,
}

/// 邮箱里的一个文件夹。
#[derive(Default)]
pub struct Folder {
    pub name: String,
    pub depth: u32,
    /// 每封信的一行，不管排不排出来。
    pub list: Vec<Brief>,
    pub letters: Vec<Letter>,
}

/// 信在目录里的一行。
pub struct Brief {
    /// `2023-04-05T10:20`；日历里的事是它开始的时间。
    pub when: Option<String>,
    pub who: String,
    pub subject: String,
}

impl Letter {
    fn brief(&self) -> Brief {
        let who = self.from.first();
        let who = who.map(|(n, m)| if n.is_empty() { m } else { n });
        let event = self.events.first();
        let start = event.and_then(|e| e.start.clone().or(e.due.clone()));
        Brief {
            when: start.or(self.date.map(utc)),
            who: who.cloned().unwrap_or_default(),
            subject: self.subject.clone(),
        }
    }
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
pub(crate) fn utc(t: i64) -> String {
    crate::office::review::local(&stamp(t))
}

/// `None`：内容不是这些。
pub fn open(source: &Arc<Source>, ext: &str) -> Option<Result<Arc<dyn Session>>> {
    let b = source.bytes();
    let mut told = Vec::new();
    let pages = match ext {
        "ics" | "ical" | "ifb" | "vcs" => {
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
        "enex" => {
            let root = crate::office::xml::parse(&words::whole(b))?;
            let pages = notes::read(&root, &mut told)?;
            if pages.is_empty() {
                return Some(Err(crate::told(t!("文件不包含可显示的内容"))));
            }
            pages
        }
        _ if ext == "olm" || boxes::is_express(b) || pst::sniff(b) => {
            let folders = match mailbox(source)? {
                Ok(f) => f,
                Err(e) => return Some(Err(e)),
            };
            let pages = view::mailbox(folders, &mut told);
            if pages.is_empty() {
                return Some(Err(crate::told(t!("文件不包含可显示的内容"))));
            }
            pages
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

/// 是不是 Outlook 发给别的软件时，把整封信装进去的那种附件（多半叫 winmail.dat）。
pub fn is_packed(b: &[u8]) -> bool {
    b.starts_with(&[0x78, 0x9F, 0x3E, 0x22])
}

/// 签了名或加了密、单独存成一份的（.p7m）：里面可能是信，也可能是任何文件。
pub fn open_sealed(source: &Arc<Source>) -> Result<Arc<dyn Session>> {
    let b = source.bytes();
    let bare = match b.first() {
        Some(0x30) => None,
        // 写成文本的，前后可能各有一行 `-----`。
        _ => {
            let text = b
                .split(|c| *c == b'\n')
                .filter(|l| !l.starts_with(b"-----"));
            Some(words::base64(&text.collect::<Vec<_>>().concat()))
        }
    };
    let Some(own) = sealed(bare.as_deref().unwrap_or(b)) else {
        return Err(crate::told(t!(
            "文件使用证书加密，Windows 证书存储中没有对应的证书，或其私钥需要输入 PIN 才能使用"
        )));
    };
    let part = mime::Part::new(&own);
    if part.is_letter() || part.head("content-type").is_some() {
        let mut told = Vec::new();
        let pages = view::letters(vec![mime::letter(&own)], &mut told);
        return print(source, &pages, told);
    }
    // 名字是在原来的后面加了 .p7m：去掉就是里面那份的。
    crate::open(Arc::new(Source::from_vec(
        source.path().with_extension(""),
        own,
    )))
}

/// 整个邮箱；`None`：没有信。
fn mailbox(source: &Arc<Source>) -> Option<Result<Vec<Folder>>> {
    let b = source.bytes();
    if pst::sniff(b) {
        return pst::read(b, MOST);
    }
    if !boxes::is_express(b) {
        return boxes::olm(b, MOST).map(Ok);
    }
    let Some(all) = boxes::express(b) else {
        return Some(Err(crate::told(t!("文件不包含可显示的内容"))));
    };
    let mut all: Vec<Letter> = all.iter().map(|b| mime::letter(b)).collect();
    all.sort_by_key(|l| std::cmp::Reverse(l.date));
    let name = source.path().file_stem();
    Some(Ok(vec![Folder {
        name: name
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        depth: 0,
        list: all.iter().map(Letter::brief).collect(),
        letters: all.into_iter().take(MOST).collect(),
    }]))
}

/// 读出每一封，和一共有多少封。
fn letters(b: &[u8], ext: &str) -> Option<(Vec<Letter>, usize)> {
    if specular_cfb::sniff(b) {
        return Some((vec![mapi::msg(b)?], 1));
    }
    let mut bare = Letter::default();
    if tnef::read(b, &mut bare) {
        return Some((vec![bare], 1));
    }
    match ext {
        "msg" | "oft" | "tnef" => None,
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
    /// 目录里叫什么、第几层；空的不进目录。
    pub titles: Vec<(String, u32)>,
    pub files: Vec<Vec<u8>>,
}

type Picture = Arc<Vec<u8>>;

struct Job<'a> {
    pages: &'a [Page],
    /// 要过、没给成的图片。
    lost: Mutex<HashSet<String>>,
    /// 换过格式的图片。
    made: Mutex<HashMap<(usize, usize), Option<Picture>>>,
    /// 纸多大由网页自己定的，怎么印。
    how: Option<Value>,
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
        if let Some(how) = &self.how {
            return Paper::Print(how.clone());
        }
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

pub fn print(source: &Arc<Source>, pages: &[Page], told: Vec<String>) -> Result<Arc<dyn Session>> {
    print_on(source, pages, told, None)
}

/// 同上；`how` 是 `Page.printToPDF` 的参数，有的话照它印，目录用印出来的标题。
pub fn print_on(
    source: &Arc<Source>,
    pages: &[Page],
    mut told: Vec<String>,
    how: Option<Value>,
) -> Result<Arc<dyn Session>> {
    let setter = web::typesetter();
    let setter =
        setter.ok_or_else(|| crate::told(t!("排版需要 Microsoft Edge，但未在此计算机上找到")))?;
    let job = Job {
        pages,
        lost: Mutex::default(),
        made: Mutex::default(),
        how,
    };
    let pdfs = setter.print_all(pages.len(), &job)?;
    // 目录在每一份自己的书签里。
    let marks = |pdf: &Vec<u8>| {
        let own = Source::from_vec(source.path().with_extension("pdf"), pdf.clone());
        let s = crate::registry().open_as(Arc::new(own), Format::Pdf).ok();
        s.and_then(|s| s.contents())
            .map_or_else(Vec::new, |c| c.to_vec())
    };
    let marks: Vec<Vec<ContentsEntry>> = match job.how {
        Some(_) => pdfs.iter().flatten().map(marks).collect(),
        None => Vec::new(),
    };
    // 一份也不会是空白的；真有，它的目录也不要。
    let titles: Vec<_> = (pages.iter().zip(&pdfs))
        .filter(|p| p.1.is_some())
        .map(|p| p.0.titles.clone())
        .collect();
    let parts = web::Parts {
        pdfs: pdfs.into_iter().flatten().collect(),
        links: Vec::new(),
    };
    let (inner, starts) = crate::chain::bind(source, parts)?;
    web::printed(source, web::tagged());
    let marks = marks
        .into_iter()
        .zip(starts.clone())
        .flat_map(|(all, from)| {
            all.into_iter().map(move |e| ContentsEntry {
                page: e.page.map(|p| p + from),
                ..e
            })
        });
    let contents = titles.into_iter().zip(starts).flat_map(|(all, page)| {
        all.into_iter().map(move |(title, depth)| ContentsEntry {
            title: title.as_str().into(),
            depth,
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
    let contents = contents.chain(marks).collect();
    Ok(crate::office::covered(source, inner, contents, told))
}

#[cfg(test)]
pub(crate) mod tests;
