//! 苹果的 Pages、Keynote、Numbers：2009 版是一份大 XML，2013 年以后是一堆压缩过的对象
//! （`.iwa`）。两种都先读成同一份内容，再借开放文档和 Excel 的路显示出来。

mod cells;
mod code;
mod figures;
mod grid;
mod iwa;
mod model;
mod newer;
mod nine;
mod write;

use std::io::Read;
use std::sync::Arc;

use specular_core::Source;
use specular_decode::{Format, Result, Session};

use super::xml::{Package, escape};
use model::{Body, Frame, Slide};

/// 解压以后最大多少：防着故意做坏的文件。
const MOST: u64 = 512 << 20;

/// ` name="value"`。
fn attr(o: &mut String, name: &str, value: &str) {
    o.push(' ');
    o.push_str(name);
    o.push_str("=\"");
    o.push_str(&escape(value));
    o.push('"');
}

/// 包里的文件。访达压缩的，前面多一层 `名字.pages/`；有些里面还套着一个 `Index.zip`。
struct Files {
    outer: Package,
    inner: Option<Package>,
    top: String,
}

const MARKS: [&str; 9] = [
    "index/document.iwa",
    "index.zip",
    "index.apxl",
    "index.apxl.gz",
    "index.xml",
    "index.xml.gz",
    ".iwpv2",
    ".iwph",
    "presentation.apxl.gz",
];

impl Files {
    fn open(b: &[u8]) -> Option<Files> {
        if !b.starts_with(b"PK") {
            return None;
        }
        let outer = Package::open(b.to_vec())?;
        let mut top = None;
        for n in outer.names() {
            let (head, rest) = match n.split_once('/') {
                Some((h, r)) if is_bundle(h) => (&n[..=h.len()], r),
                _ => ("", n),
            };
            if MARKS.contains(&rest) {
                top = Some(head.to_owned());
                break;
            }
        }
        let top = top?;
        let mut f = Files {
            outer,
            inner: None,
            top,
        };
        f.inner = f.read("Index.zip").and_then(Package::open);
        Some(f)
    }

    fn read(&self, name: &str) -> Option<Vec<u8>> {
        let own = self.inner.as_ref().and_then(|i| i.read(name));
        own.or_else(|| self.outer.read(&format!("{}{name}", self.top)))
    }

    fn has(&self, name: &str) -> bool {
        self.inner.as_ref().is_some_and(|i| i.has(name))
            || self.outer.has(&format!("{}{name}", self.top))
    }

    /// 小写的名字。
    fn names(&self) -> impl Iterator<Item = &str> {
        let inner = self.inner.iter().flat_map(Package::names);
        inner.chain(
            self.outer
                .names()
                .filter_map(|n| n.strip_prefix(self.top.to_lowercase().as_str())),
        )
    }

    /// 2009 版的正文。
    fn nine(&self) -> Option<String> {
        for n in ["index.apxl", "index.xml", "presentation.apxl"] {
            let b = match self.read(n) {
                Some(b) => b,
                None => match self.read(&format!("{n}.gz")) {
                    Some(z) => {
                        let mut b = Vec::new();
                        let gz = flate2::read::MultiGzDecoder::new(&*z);
                        gz.take(MOST).read_to_end(&mut b).ok()?;
                        b
                    }
                    None => continue,
                },
            };
            return String::from_utf8(b).ok();
        }
        None
    }

    fn locked(&self) -> bool {
        self.has(".iwpv2") || self.has(".iwph")
    }
}

fn is_bundle(name: &str) -> bool {
    [
        ".pages",
        ".numbers",
        ".key",
        ".template",
        ".nmbtemplate",
        ".kth",
    ]
    .iter()
    .any(|e| name.to_lowercase().ends_with(e))
}

pub fn is(ext: &str) -> bool {
    matches!(
        ext,
        "pages" | "numbers" | "key" | "kth" | "template" | "nmbtemplate"
    )
}

/// 是哪一种，只看开头。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum App {
    Pages,
    Keynote,
    Numbers,
}

/// 光看有没有那几个文件不够：`index.xml` 太常见，还要看里面是不是。
fn app(f: &Files) -> Option<App> {
    if f.has("Index/Document.iwa") {
        if f.names()
            .any(|n| n.starts_with("index/slide") || n.starts_with("index/masterslide"))
        {
            return Some(App::Keynote);
        }
        return iwa::app(&f.read("Index/Document.iwa")?);
    }
    let t = f.nine()?;
    let head: String = t.chars().take(4096).collect();
    let root = |n: &str| head.contains(&format!("namespaces/{n}\""));
    Some(if root("keynote2") || root("keynote") {
        App::Keynote
    } else if root("ls") {
        App::Numbers
    } else if root("sl") {
        App::Pages
    } else {
        return None;
    })
}

pub fn sniff(b: &[u8]) -> bool {
    Files::open(b).is_some_and(|f| f.locked() || app(&f).is_some())
}

pub fn is_sheet(b: &[u8]) -> Option<bool> {
    Files::open(b)
        .and_then(|f| app(&f))
        .map(|a| a == App::Numbers)
}

pub fn open(source: &Arc<Source>) -> Result<Arc<dyn Session>> {
    let b = source.bytes();
    let f = Files::open(b).ok_or_else(super::broken)?;
    if f.locked() {
        return Err(crate::told(t!("文件受密码保护，不支持显示")));
    }
    if let Some(s) = printed(source, &f) {
        return Ok(s);
    }
    let made = super::open(source, "");
    if made.is_ok() {
        return made;
    }
    // 读不懂的，或者没有 Edge：里面多半还存着一张第一页的小图。
    let glimpse = crate::registry().open_as(Arc::clone(source), Format::Iwork);
    match glimpse {
        Ok(s) => {
            crate::remarks::put(
                s.source(),
                vec![t!("仅显示文件内嵌的预览图，暂不支持读取其内容").to_owned()],
            );
            Ok(s)
        }
        Err(_) => made,
    }
}

/// 应用自己存的、和文档一样的 PDF：每一页都在，比我们排的准。讲稿和每页的标题另外读。
fn printed(source: &Arc<Source>, f: &Files) -> Option<Arc<dyn Session>> {
    let which = app(f)?;
    if which == App::Numbers {
        return None;
    }
    let pdf = f
        .read("QuickLook/Preview.pdf")
        .filter(|p| p.starts_with(b"%PDF"))?;
    let made = crate::web::Parts {
        pdfs: vec![pdf],
        ..Default::default()
    };
    let inner = crate::chain::open(source, made).ok()?;
    let all = match content(f).map(|d| d.body) {
        Some(Body::Show {
            slides,
            drawing: false,
            ..
        }) => slides,
        _ => Vec::new(),
    };
    // 跳过的几页，有的印出来，有的没有。
    let count = inner.page_count() as usize;
    let seen = all.iter().filter(|s| !s.hidden).count();
    let shown: Vec<&Slide> = match all.len() {
        n if n == count => all.iter().collect(),
        _ if seen == count => all.iter().filter(|s| !s.hidden).collect(),
        _ => Vec::new(),
    };
    let pages = shown.iter().map(|s| super::Page {
        name: s.name.clone(),
        level: 0,
        notes: nine::words(&s.notes),
        hidden: s.hidden,
    });
    Some(super::Leaf::bound(
        inner,
        source,
        &pages.collect::<Vec<_>>(),
        which == App::Keynote,
    ))
}

fn content(f: &Files) -> Option<model::Doc> {
    if f.has("Index/Document.iwa") {
        newer::read(f)
    } else {
        nine::read(f)
    }
}

/// 换成我们会显示的零件。
pub fn convert(b: &[u8]) -> Result<Package> {
    let f = Files::open(b).ok_or_else(super::broken)?;
    if f.locked() {
        return Err(crate::told(t!("文件受密码保护，不支持显示")));
    }
    let doc = content(&f).ok_or_else(super::broken)?;
    if let Body::Sheets(all) = &doc.body {
        return cells::convert(all, doc.lacks).ok_or_else(super::broken);
    }
    let text = write::write(&doc);
    let mut p = super::odf::convert(text.as_bytes())?;
    p.lacks.extend(doc.lacks);
    Ok(p)
}

/// 没有正文的是拼版的文档：一页一页摆着东西。
fn laid(size: (f64, f64), floats: Vec<(usize, Frame)>) -> Body {
    let last = floats.iter().map(|f| f.0).max().unwrap_or(0).min(4999);
    let mut slides: Vec<Slide> = (0..=last).map(|_| Slide::default()).collect();
    for (page, f) in floats {
        if let Some(s) = slides.get_mut(page) {
            s.things.push(f);
        }
    }
    Body::Show {
        size,
        slides,
        drawing: true,
    }
}

/// 没读懂的东西各有几样，最后告诉用户。
#[derive(Default)]
struct Missed {
    charts: usize,
    movies: usize,
    other: usize,
    pictures: usize,
    floats: usize,
}

impl Missed {
    fn told(&self) -> Vec<String> {
        let mut v = Vec::new();
        if self.charts > 0 {
            v.push(tf!("{n} 个图表未显示", n = self.charts));
        }
        if self.movies > 0 {
            v.push(t!("不支持播放文档中的视频和音频").to_owned());
        }
        if self.pictures > 0 {
            v.push(tf!("{n} 张图片未显示", n = self.pictures));
        }
        if self.floats > 0 {
            v.push(tf!("表格以外的 {n} 个对象未显示", n = self.floats));
        }
        if self.other > 0 {
            v.push(tf!("{n} 个嵌入对象未显示", n = self.other));
        }
        v
    }
}

/// 数着的编号：一级一个数，回到浅的一级，深的就清零。
#[derive(Clone, Default)]
struct Tally {
    at: Vec<(u32, String)>,
}

impl Tally {
    /// 第 `level` 级的下一个；`start` 是重新从几数起。
    fn next(&mut self, level: usize, start: Option<u32>, kind: &str) -> &str {
        let level = level.min(20);
        self.at.truncate(level + 1);
        while self.at.len() <= level {
            self.at.push((0, String::new()));
        }
        let one = &mut self.at[level];
        one.0 = start.unwrap_or(one.0 + 1);
        // 平假名没有现成的数法，照片假名的数了再换。
        let plain = match kind {
            "hiragana" => "aiueo",
            "hiraganaIroha" => "iroha",
            k => k,
        };
        one.1 = super::numbers::count(one.0.into(), plain);
        if plain != kind {
            let turn = |c| match c {
                '\u{30A1}'..='\u{30F6}' => char::from_u32(c as u32 - 0x60).unwrap_or(c),
                c => c,
            };
            one.1 = one.1.chars().map(turn).collect();
        }
        &one.1
    }

    /// 这一段没有编号：同级和更深的重新数。
    fn stop(&mut self, level: usize) {
        self.at.truncate(level);
    }

    /// 上面几级的，`1.2.` 这样。
    fn above(&self, level: usize) -> String {
        let up = self.at.iter().take(level).filter(|a| a.0 > 0);
        up.map(|a| format!("{}.", a.1)).collect()
    }
}

#[cfg(test)]
mod tests;
