//! 电子书里内置引擎排不了的：竖排、注音、公式、图文环绕、底色、固定版式。
//!
//! 这样的书请 Edge 一章一章印成 PDF（见 [`crate::web`]），再按顺序接成一本；
//! 普通的书还是内置引擎排，又快又不求人。书里的东西都从内存里递过去，不落到硬盘上。

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use serde_json::{Value, json};
use specular_core::{CancelToken, Raster, Source};
use specular_decode::page_text::{LinkTarget, PageText};
use specular_decode::remark::Unshown;
use specular_decode::{
    BookModel, ContentsEntry, DecodeError, DecodeRequest, Format, ImageInfo, PageLabel, Rect,
    Result, Session,
};
pub use specular_epub::Side;
use specular_epub::{Book, Direction, HtmlDoc, Options, PageSetup, decode_named, resolve};
use specular_textdoc::Charset;

use crate::coding;
use crate::plain::{Leaf, Taste, leaf, taste};
use crate::remarks;
use crate::web::{self, Batch, Paper, typesetter};

const HOST: &str = "http://book.invalid/";
/// 接在网址后面：当普通网页读，不按 XHTML 的严格写法。
const LOOSE: &str = "?loose";
/// 我们添的封面页。
const COVER: &str = "ariadne-cover.html";
const SCRIPT: &str = include_str!("book.js");

/// 缺了会看错的，大一些的书也值得等；再大就太慢了。
const MOST_DOCS: usize = 700;
const MOST_TEXT: usize = 12 << 20;
/// 只是没那么好看的，等不了这么久。
const FEW_DOCS: usize = 150;
const SOME_TEXT: usize = 3 << 20;

/// 打开一本电子书；不是电子书时返回 `None`。
pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let b = source.bytes();
    let how = Options {
        charset: match coding::picked(source) {
            Some(Charset::Legacy(e)) => Some(e),
            _ => None,
        },
        ..Options::default()
    };
    let (format, book) = if specular_epub::is_epub(b) {
        (Format::Epub, Book::open(Arc::clone(source), &how))
    } else if specular_epub::is_mobi(b) {
        (Format::Mobi, Book::open_mobi(b, &how))
    } else if specular_epub::is_fb2(b) {
        (Format::Fb2, Book::open_fb2(b, &how))
    } else {
        return None;
    };
    // 打不开的让上游说原因。
    let book = book.ok()?;
    Some(show(book, source, format))
}

/// 排好一本书，当作 `source` 的内容。
fn show(book: Book, source: &Arc<Source>, format: Format) -> Result<Arc<dyn Session>> {
    let texts = Texts::read(&book);
    // 好好的 UTF-8 用不着指定编码。
    if let Some(e) = texts.charset.or(book.was_in()) {
        coding::note(source, source, e.name());
    } else if coding::picked(source).is_some() {
        coding::note(source, source, "");
    }
    let mut told = Vec::new();
    if texts.need_browser(&book) {
        if let Some(setter) = typesetter() {
            let print = Print::new(&book, texts);
            match print.run(setter, source, format) {
                Ok(s) => {
                    remarks::put(source, told);
                    return Ok(s);
                }
                Err(e) => {
                    specular_log::warn!(target: specular_log::DECODE, "电子书改用内置引擎：{e}");
                }
            }
        }
        told.push(t!("无法使用 Microsoft Edge 排版，部分版式可能无法正确显示").to_owned());
    }
    remarks::put(source, told);
    specular_decode::open_book(book, Arc::clone(source), format)
}

/// 请 Edge 排好一份转成网页的文档，纸张和内置引擎排的一样；`lost`：有图片没找到。
pub fn print(
    doc: &HtmlDoc,
    source: &Arc<Source>,
    format: Format,
    lost: bool,
) -> Result<Arc<dyn Session>> {
    let failed = |e: String| DecodeError::Malformed(e);
    let book = Book::open_html(doc, &Default::default()).map_err(|e| failed(e.to_string()))?;
    let setter = typesetter().ok_or_else(|| failed("no browser".into()))?;
    let texts = Texts::read(&book);
    if texts.docs.iter().map(|d| d.1.len()).sum::<usize>() > MOST_TEXT {
        return Err(failed("too long".into()));
    }
    let mut print = Print::new(&book, texts);
    let usual = PageSetup::default();
    print.leaf = Leaf {
        size: (usual.width, usual.height),
        margin: usual.margin,
        letters: 1.0,
    };
    if lost {
        print.lost = Mutex::new(HashSet::from([String::new()]));
    }
    print.run(setter, source, format)
}

/// 书里的文字部分：正文各章和样式表。
struct Texts {
    docs: Vec<(String, String)>,
    styles: String,
    /// 有几章读不出来。
    torn: usize,
    /// 第一章不是 UTF-8 的（或者坏了一点的）是什么编码。
    charset: Option<&'static encoding_rs::Encoding>,
}

impl Texts {
    fn read(book: &Book) -> Texts {
        let get = |p: &str| Some(decode_named(&book.read(p)?));
        let docs = book.spine();
        let mut torn = 0;
        let mut charset = None;
        let docs = docs
            .into_iter()
            .map(|p| {
                let kind = book.media_type_of(p);
                let text = if kind.starts_with("image/") && kind != "image/svg+xml" {
                    None
                } else {
                    let read = get(p);
                    torn += usize::from(read.is_none());
                    let (text, set) = read.unzip();
                    charset = charset.or(set.flatten());
                    text
                };
                (p.to_owned(), text.unwrap_or_default())
            })
            .collect();
        let styles = book
            .files()
            .filter(|(p, kind)| *kind == "text/css" || p.ends_with(".css"))
            .filter_map(|(p, _)| Some(get(p)?.0))
            .collect::<Vec<_>>()
            .join("\n")
            .to_ascii_lowercase();
        Texts {
            docs,
            styles,
            torn,
            charset,
        }
    }

    fn need_browser(&self, book: &Book) -> bool {
        let size: usize = self.docs.iter().map(|d| d.1.len()).sum();
        if self.docs.len() > MOST_DOCS || size > MOST_TEXT {
            return false;
        }
        let small = self.docs.len() <= FEW_DOCS && size <= SOME_TEXT;
        let look = |css: &str| match want(css) {
            Want::Must => true,
            Want::Nice => small,
            Want::No => false,
        };
        look(&self.styles)
            || self.docs.iter().enumerate().any(|(i, (_, t))| {
                let t = t.to_ascii_lowercase();
                has_tag(&t, "ruby")
                    || has_tag(&t, "math")
                    || book.is_fixed(i) && has_words(&t)
                    || styles_in(&t).any(look)
                    || small && t.contains("bgcolor=")
            })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Want {
    Must,
    Nice,
    No,
}

/// 这段样式（小写）里有没有内置引擎排不了的。
fn want(css: &str) -> Want {
    let mut nice = false;
    // 逐条看“名字: 值”。
    let mut rest = css;
    while let Some(i) = rest.find(':') {
        let name = rest[..i]
            .trim_end()
            .rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
            .next()
            .unwrap_or("");
        rest = &rest[i + 1..];
        let value = &rest[..rest.find([';', '}', '"', '{']).unwrap_or(rest.len())];
        let value = value.trim().trim_end_matches("!important").trim_end();
        let set = !matches!(
            value,
            "" | "none" | "normal" | "auto" | "inherit" | "initial" | "0"
        );
        match name {
            n if n.ends_with("writing-mode") => {
                if value.starts_with("vertical") || value.starts_with("tb") {
                    return Want::Must;
                }
            }
            n if n.ends_with("text-emphasis") || n.ends_with("text-emphasis-style") => {
                if set {
                    return Want::Must;
                }
            }
            "float" => nice |= matches!(value, "left" | "right"),
            "background" | "background-color" => {
                nice |= set && !matches!(value, "transparent" | "white" | "#fff" | "#ffffff");
            }
            "background-image"
            | "column-count"
            | "columns"
            | "border-radius"
            | "box-shadow"
            | "letter-spacing"
            | "grid-template-columns" => nice |= set,
            "display" => nice |= matches!(value, "flex" | "grid" | "inline-block"),
            "position" => nice |= matches!(value, "absolute" | "fixed"),
            _ => {}
        }
    }
    if nice { Want::Nice } else { Want::No }
}

/// 正文里直接写的样式：`<style>` 和 `style="…"`。
fn styles_in(doc: &str) -> impl Iterator<Item = &str> {
    let blocks = doc
        .match_indices("<style")
        .filter_map(|(i, _)| doc[i..].split_once('>')?.1.split("</style").next());
    let own = doc.match_indices("style=").filter_map(|(i, _)| {
        let v = &doc[i + 6..];
        let q = v.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        v[1..].split(q).next()
    });
    blocks.chain(own)
}

fn has_tag(doc: &str, tag: &str) -> bool {
    doc.match_indices(tag).any(|(i, _)| {
        // `<ruby>`、`<m:math `。
        let before = doc[..i].trim_end_matches(|c: char| c.is_ascii_alphanumeric() || c == ':');
        before.ends_with('<')
            && (before.len() + 1 == i || doc[..i].ends_with(['<', ':']))
            && !doc[i + tag.len()..].starts_with(|c: char| c.is_ascii_alphanumeric())
    })
}

/// 正文里真的有字，不只是图。
fn has_words(doc: &str) -> bool {
    let body = doc.find("<body").map_or("", |i| &doc[i..]);
    let mut inside = false;
    let mut n = 0;
    for c in body.chars() {
        match c {
            '<' => inside = true,
            '>' => inside = false,
            c if !inside && !c.is_whitespace() => n += 1,
            _ => {}
        }
        if n > 3 {
            return true;
        }
    }
    false
}

/// `href="…"` 里的地址。
fn hrefs(doc: &str) -> impl Iterator<Item = &str> {
    doc.match_indices("href=").filter_map(|(i, _)| {
        let v = &doc[i + 5..];
        let q = v.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        v[1..].split(q).next()
    })
}

fn dir_of(path: &str) -> &str {
    path.rfind('/').map_or("", |i| &path[..=i])
}

struct Print<'a> {
    book: &'a Book,
    docs: Vec<(String, String)>,
    /// 每一章里，别处要跳到的地方。
    marks: Vec<BTreeSet<String>>,
    at: HashMap<String, usize>,
    leaf: Leaf,
    taste: Taste,
    lang: String,
    tagged: bool,
    torn: usize,
    /// 书里没有的图片。
    lost: Mutex<HashSet<String>>,
}

impl<'a> Print<'a> {
    fn new(book: &'a Book, texts: Texts) -> Print<'a> {
        let torn = texts.torn;
        let mut docs = texts.docs;
        // 封面单独给的，放在最前面。
        let cover = book.names_cover().then(|| book.cover_path()).flatten();
        let first = docs.first().map_or("", |d| d.1.as_str());
        let name = |p: &str| p.rsplit('/').next().unwrap_or(p).to_owned();
        if let Some(c) = cover
            && !docs.iter().any(|d| d.0 == c)
            && !first.contains(&name(&c))
        {
            let page = format!("<img src=\"{HOST}{}\">", escape(&c));
            docs.insert(0, (COVER.into(), page));
        }
        let at: HashMap<String, usize> = docs
            .iter()
            .enumerate()
            .rev()
            .map(|(i, d)| (d.0.clone(), i))
            .collect();
        let mut marks = vec![BTreeSet::new(); docs.len()];
        let mut mark = |path: &str, id: Option<String>| {
            if let (Some(&i), Some(id)) = (at.get(path), id) {
                marks[i].insert(id);
            }
        };
        for (path, text) in &docs {
            let base = dir_of(path);
            for h in hrefs(text).filter(|h| h.contains('#') && !h.starts_with('#')) {
                if let Some((to, id)) = resolve(base, &specular_epub::unescape(h)) {
                    mark(&to, id);
                }
            }
        }
        for e in book.toc() {
            mark(&e.href, e.fragment.clone());
        }
        Print {
            lang: book
                .metadata()
                .languages
                .first()
                .cloned()
                .unwrap_or_default(),
            book,
            docs,
            marks,
            at,
            leaf: leaf(),
            taste: taste(),
            tagged: web::tagged(),
            torn,
            lost: Mutex::default(),
        }
    }

    /// 书没说用什么字体、多大行距时的样子。
    fn base(&self) -> String {
        let east = match self.lang.get(..2) {
            // 没写语言的，按界面的语言。
            None => crate::home::home().book,
            Some("ja") => "'Yu Mincho','Noto Serif JP','Yu Gothic'",
            Some("ko") => "'Malgun Gothic'",
            _ if self.lang.contains("Hant") || self.lang.contains("TW") => "'Microsoft JhengHei'",
            _ => "'Microsoft YaHei'",
        };
        format!(
            "html{{font-family:Georgia,{east},serif;line-height:1.6;-webkit-print-color-adjust:exact;print-color-adjust:exact}}\
             pre,code,kbd,samp,tt{{font-family:Consolas,{east},monospace}}pre,:not(pre)>code,kbd,samp,tt{{font-size:.9em}}\
             body{{margin:0}}img,svg,video{{max-width:100%;max-height:100vh;object-fit:contain}}\
             pre{{white-space:pre-wrap;overflow-wrap:anywhere}}h1,h2,h3,h4,h5,h6{{break-after:avoid;line-height:1.3}}\
             p{{orphans:2;widows:2}}tr,img,svg,figure{{break-inside:avoid}}"
        )
    }

    /// 压过书的：书里写给别的阅读器的页边不算，图不能比纸大；自己挑了字体的听自己的。
    fn last(&self) -> String {
        let mut own = String::new();
        let t = &self.taste;
        if !t.font.is_empty() {
            let font = t.font.replace(['\'', '\\', '<'], "");
            own += &format!(
                ":not(pre,code,kbd,samp,tt,pre *,code *){{font-family:'{font}',Georgia,{},serif!important}}",
                crate::home::home().book
            );
        }
        format!(
            "{own}@page{{margin:{}px!important}}html,body{{max-width:none!important}}\
             img,svg{{max-width:100%!important;max-height:98vh!important}}",
            self.shrunk().margin
        )
    }

    /// 字照原来的大小印，要多大的纸才和放大了字的一样。
    fn shrunk(&self) -> Leaf {
        let Leaf {
            size,
            margin,
            letters,
        } = self.leaf;
        let k = letters.clamp(0.25, 4.0);
        Leaf {
            size: (size.0 / k, size.1 / k),
            margin: margin / k,
            letters: 1.0,
        }
    }

    fn find(&self, address: &str) -> Option<(Vec<u8>, String)> {
        let whole = address.strip_prefix(HOST)?;
        let (path, _) = resolve("", whole)?;
        if let Some(&i) = self.at.get(&path) {
            let text = &self.docs[i].1;
            let kind = self.book.media_type_of(&path);
            if path == COVER || whole.ends_with(LOOSE) || kind == "text/html" {
                return Some((text.clone().into_bytes(), "text/html; charset=utf-8".into()));
            }
            if kind.starts_with("image/") && kind != "image/svg+xml" {
                // 正文里直接列了一张图。
                let page = format!("<!DOCTYPE html><img src=\"{HOST}{}?\">", escape(&path));
                return Some(if whole.ends_with('?') {
                    (self.book.read(&path)?.into_vec(), kind)
                } else {
                    (page.into_bytes(), "text/html; charset=utf-8".into())
                });
            }
            let kind = if kind == "image/svg+xml" {
                "image/svg+xml; charset=utf-8"
            } else {
                "application/xhtml+xml; charset=utf-8"
            };
            return Some((plain_names(text).into_bytes(), kind.into()));
        }
        Some((
            self.book.read(&path)?.into_vec(),
            self.book.media_type_of(&path),
        ))
    }

    fn spine_of(&self, i: usize) -> Option<usize> {
        let shift = self.docs.len() - self.book.spine().len();
        i.checked_sub(shift)
    }

    fn run(
        &self,
        setter: crate::web::Typesetter,
        source: &Arc<Source>,
        format: Format,
    ) -> Result<Arc<dyn Session>> {
        let prints = setter.print_all(self.docs.len(), self)?;
        let mut parts: Vec<Part> = Vec::new();
        // 每一章从第几页开始，它里面有名字的地方在哪儿。
        let mut starts = Vec::new();
        let mut names: Vec<HashMap<String, (u32, Option<u16>)>> = Vec::new();
        let mut pages = 0;
        let mut sides = Vec::new();
        for (i, pdf) in prints.into_iter().enumerate() {
            starts.push(pages);
            names.push(HashMap::new());
            let Some(pdf) = pdf else { continue };
            let pdf = Arc::new(pdf);
            if !self.marks[i].is_empty() {
                names[i] = places(&pdf, pages);
            }
            let file = Source::from_vec(source.path().with_extension("pdf"), pdf.to_vec());
            let first = crate::registry().open_as(Arc::new(file), Format::Pdf)?;
            let n = first.page_count();
            parts.push(Part {
                first,
                start: pages,
            });
            pages += n;
            let side = self.spine_of(i).and_then(|s| self.book.side(s));
            sides.extend((0..n).map(|_| side));
        }
        if pages == 0 {
            return Err(DecodeError::Malformed("the book has no pages".into()));
        }
        let find = |path: &str, id: Option<&str>| -> Option<(u32, Option<u16>)> {
            let i = *self.at.get(path)?;
            let at = id.and_then(|id| names[i].get(id).copied());
            Some(at.unwrap_or((starts[i].min(pages - 1), None)))
        };
        let contents: Arc<[ContentsEntry]> = self
            .book
            .toc()
            .iter()
            .map(|e| ContentsEntry {
                title: e.title.trim().into(),
                depth: e.depth,
                page: find(&e.href, e.fragment.as_deref()).map(|p| p.0),
            })
            .collect();
        let mut links = HashMap::new();
        for (i, path) in self.docs.iter().map(|d| &d.0).enumerate() {
            links.insert(path.clone(), (starts[i].min(pages - 1), None));
            for (id, to) in &names[i] {
                links.insert(format!("{path}#{id}"), *to);
            }
        }
        let mut model = specular_decode::book_model(self.book, pages as usize);
        if model.fixed_layout {
            model.sides = sides;
        }
        model.right_to_left |= self.book.metadata().direction == Direction::Default
            && self
                .docs
                .iter()
                .any(|d| styles_in(&d.1.to_ascii_lowercase()).any(|s| want(s) == Want::Must));
        let bound = Arc::new(Bound {
            chapters: OnceLock::new(),
            parts,
            pages,
            contents,
            links,
            model,
            source: Arc::clone(source),
            format,
            torn: self.torn,
            lost: !self
                .lost
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .is_empty(),
        });
        web::printed(source, self.tagged);
        Bound::page(&bound, 0)
    }
}

/// PDF 里有名字的地方：第几页、往下千分之几。
fn places(pdf: &Arc<Vec<u8>>, start: u32) -> HashMap<String, (u32, Option<u16>)> {
    let Ok(doc) = specular_pdf::Document::open(Arc::clone(pdf)) else {
        return HashMap::new();
    };
    let all = doc.places(&|| false).unwrap_or_default();
    all.into_iter()
        .filter_map(|(name, (page, top))| {
            let tall = doc.page_size(page)?.1;
            let down = top.map(|t| (t / tall * 1000.0).clamp(0.0, 1000.0) as u16);
            Some((String::from_utf8(name).ok()?, (start + page as u32, down)))
        })
        .collect()
}

/// 路径写进网址。
fn escape(path: &str) -> String {
    let mut s = String::new();
    for b in path.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => {
                s.push(char::from(b));
            }
            _ => s.push_str(&format!("%{b:02X}")),
        }
    }
    s
}

/// `&nbsp;` 这类名字，严格的 XHTML 里不认，换成字本身。
fn plain_names(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest[1..]
            .find(|c: char| !c.is_ascii_alphanumeric())
            .map_or(rest.len(), |e| e + 1);
        let known = matches!(&rest[1..end], "amp" | "lt" | "gt" | "quot" | "apos");
        if end > 1 && !known && rest[end..].starts_with(';') {
            let name = &rest[..=end];
            let c = specular_epub::unescape(name);
            // 不认识的名字照原样写出来。
            if c == name {
                out.push_str("&amp;");
                out.push_str(&name[1..]);
            } else {
                out.push_str(&c);
            }
            rest = &rest[end + 1..];
        } else if end == 1 && !rest.starts_with("&#") {
            out.push_str("&amp;");
            rest = &rest[1..];
        } else {
            out.push('&');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    out
}

impl Batch for Print<'_> {
    fn address(&self, i: usize, again: bool) -> String {
        let loose = if again { LOOSE } else { "" };
        format!("{HOST}{}{loose}", escape(&self.docs[i].0))
    }

    fn serve(&self, address: &str, picture: bool) -> Option<(Vec<u8>, String)> {
        let found = self.find(address);
        if picture && found.is_none() {
            let mut lost = self.lost.lock().unwrap_or_else(PoisonError::into_inner);
            lost.insert(address.to_owned());
        }
        found
    }

    fn look(&self, i: usize) -> String {
        let l = self.leaf;
        let (w, h) = self.book.viewport().unwrap_or(l.size);
        let o = json!({
            "host": HOST, "lang": self.lang, "base": self.base(), "last": self.last(),
            "line": self.taste.line,
            "marks": self.marks[i], "size": [w, h],
            "wide": self.shrunk().size.0 - 2.0 * self.shrunk().margin,
            "fixed": self.spine_of(i).is_some_and(|s| self.book.is_fixed(s)),
        });
        format!("{SCRIPT}({o})")
    }

    fn paper(&self, _i: usize, seen: &Value) -> Paper {
        if seen["again"] == json!(1) {
            return Paper::Again;
        }
        if seen["blank"] == json!(1) {
            return Paper::Blank;
        }
        let own = |k: usize| seen["size"][k].as_f64().filter(|v| *v > 0.0);
        let inch = |px: f64| px.clamp(48.0, 9600.0) / 96.0;
        let mut p = json!({
            "printBackground": true, "marginTop": 0, "marginBottom": 0, "marginLeft": 0, "marginRight": 0,
            "generateTaggedPDF": self.tagged,
        });
        if let (Some(w), Some(h)) = (own(0), own(1)) {
            p["paperWidth"] = json!(inch(w));
            p["paperHeight"] = json!(inch(h));
            p["pageRanges"] = json!("1");
        } else {
            // 字要大几倍，纸就小几倍：打印自带的缩放会让竖排的字跑到纸外头去。
            let l = self.shrunk();
            p["paperWidth"] = json!(inch(l.size.0.into()));
            p["paperHeight"] = json!(inch(l.size.1.into()));
            if seen["full"] != json!(1) {
                for side in ["marginTop", "marginBottom", "marginLeft", "marginRight"] {
                    p[side] = json!(l.margin / 96.0);
                }
            }
        }
        Paper::Print(p)
    }
}

/// 印好的一章。
struct Part {
    first: Arc<dyn Session>,
    start: u32,
}

/// 各章接成的一本书。
struct Bound {
    parts: Vec<Part>,
    pages: u32,
    contents: Arc<[ContentsEntry]>,
    /// 书里的地址（路径，或者路径加“#”加名字）在哪一页。
    links: HashMap<String, (u32, Option<u16>)>,
    model: BookModel,
    source: Arc<Source>,
    format: Format,
    chapters: OnceLock<Vec<Option<Arc<str>>>>,
    torn: usize,
    /// 有图片没显示出来。
    lost: bool,
}

impl Bound {
    fn page(self: &Arc<Bound>, n: u32) -> Result<Arc<dyn Session>> {
        let k = self.parts.partition_point(|p| p.start <= n);
        let part = k.checked_sub(1).and_then(|k| self.parts.get(k));
        let part = part.filter(|_| n < self.pages);
        let part = part.ok_or_else(|| DecodeError::Unsupported(format!("no page {n}")))?;
        let inner = if n == part.start {
            Arc::clone(&part.first)
        } else {
            part.first.open_page(n - part.start)?
        };
        let mut info = inner.info().clone();
        info.format = self.format;
        Ok(Arc::new(Sheet {
            book: Arc::clone(self),
            start: part.start,
            page: n,
            info,
            inner,
        }))
    }
}

struct Sheet {
    book: Arc<Bound>,
    /// 这一章从第几页开始。
    start: u32,
    page: u32,
    info: ImageInfo,
    inner: Arc<dyn Session>,
}

impl Session for Sheet {
    fn unshown(&self) -> Vec<Unshown> {
        let mut out = vec![Unshown::Damaged(self.book.torn)];
        out.extend(self.book.lost.then_some(Unshown::Pictures));
        out
    }
    fn info(&self) -> &ImageInfo {
        &self.info
    }
    fn source(&self) -> &Arc<Source> {
        &self.book.source
    }
    fn decode_preview(&self) -> Option<Result<Raster>> {
        self.inner.decode_preview()
    }
    fn decode(&self, req: &DecodeRequest, cancel: &CancelToken) -> Result<Raster> {
        self.inner.decode(req, cancel)
    }
    fn decode_zoomed(
        &self,
        zoom: f64,
        region: Rect,
        cancel: &CancelToken,
    ) -> Option<Result<Raster>> {
        self.inner.decode_zoomed(zoom, region, cancel)
    }
    fn decode_memory(&self, req: &DecodeRequest) -> u64 {
        self.inner.decode_memory(req)
    }
    fn memory_bytes(&self) -> usize {
        let all = self.book.parts.iter();
        all.map(|p| p.first.memory_bytes()).sum()
    }
    fn scaled_decode_cheap(&self) -> bool {
        self.inner.scaled_decode_cheap()
    }
    fn page_count(&self) -> u32 {
        self.book.pages
    }
    fn page_index(&self) -> u32 {
        self.page
    }
    fn page_label(&self) -> Option<PageLabel> {
        let b = &self.book;
        let all = b
            .chapters
            .get_or_init(|| specular_decode::chapters(&b.contents, b.pages as usize));
        let title = all.get(self.page as usize).cloned().flatten()?;
        Some(PageLabel::Chapter { title })
    }
    fn open_page(&self, page: u32) -> Result<Arc<dyn Session>> {
        self.book.page(page)
    }
    fn contents(&self) -> Option<Arc<[ContentsEntry]>> {
        let c = &self.book.contents;
        (!c.is_empty()).then(|| Arc::clone(c))
    }
    fn page_text(&self, cancel: &CancelToken) -> Option<Result<Arc<PageText>>> {
        let text = match self.inner.page_text(cancel)? {
            Ok(t) if !t.links.is_empty() => t,
            other => return Some(other),
        };
        let mut text = PageText::clone(&text);
        text.links.retain_mut(|l| match &mut l.to {
            LinkTarget::Page(n, _) => {
                *n += self.start;
                true
            }
            LinkTarget::Web(a) => match a.strip_prefix(HOST).map(|a| resolve("", a)) {
                None => true,
                Some(inside) => {
                    let to = inside.and_then(|(path, id)| {
                        let all = &self.book.links;
                        let exact = id.and_then(|id| all.get(&format!("{path}#{id}")));
                        exact.or_else(|| all.get(&path)).copied()
                    });
                    if let Some((n, down)) = to {
                        l.to = LinkTarget::Page(n, down);
                    }
                    to.is_some()
                }
            },
        });
        Some(Ok(Arc::new(text)))
    }
    fn page_points(&self) -> Option<(f32, f32)> {
        self.inner.page_points()
    }
    fn book(&self) -> Option<&BookModel> {
        Some(&self.book.model)
    }
}

/// 对开时怎么摆。
#[derive(Clone, Debug, PartialEq)]
pub struct Spread {
    /// 从右往左翻。
    pub leftward: bool,
    /// 照书说的配对，不是从头两页两页地配。
    pub by_book: bool,
    /// 每一页该放哪边；没说的是 `None`。
    pub sides: Vec<Option<Side>>,
}

/// 书自己说了怎么翻的才有。
pub fn spread(s: &dyn Session) -> Option<Spread> {
    if let Some(b) = s.binding() {
        let first = if b.right_to_left {
            Side::Right
        } else {
            Side::Left
        };
        return (b.right_to_left || b.cover.is_some()).then(|| Spread {
            leftward: b.right_to_left,
            by_book: true,
            sides: match b.cover {
                Some(false) => vec![Some(first)],
                _ => Vec::new(),
            },
        });
    }
    let b = s.book()?;
    let sides = if b.fixed_layout {
        b.sides.clone()
    } else {
        Vec::new()
    };
    Some(Spread {
        leftward: b.right_to_left,
        by_book: !sides.is_empty(),
        sides,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_needs_the_browser() {
        assert_eq!(want("p{margin:0;color:red}"), Want::No);
        assert_eq!(
            want("html { -epub-writing-mode : vertical-rl; }"),
            Want::Must
        );
        assert_eq!(want("body{writing-mode:horizontal-tb}"), Want::No);
        assert_eq!(want("img.a{float:left !important}"), Want::Nice);
        assert_eq!(want("div{float:none;background:none}"), Want::No);
        assert_eq!(want(".box{background:#eee url(a.png)}"), Want::Nice);
        assert_eq!(want("em{text-emphasis-style:sesame}"), Want::Must);
        // 选择器里的冒号不是样式。
        assert_eq!(want("a:hover{color:blue}"), Want::No);
    }

    #[test]
    fn tags_and_words() {
        assert!(has_tag("<p><ruby>漢<rt>かん", "ruby"));
        assert!(has_tag("<m:math xmlns", "math"));
        assert!(!has_tag("<p class=\"math\">ruby", "math"));
        assert!(!has_tag("<rubyx>", "ruby"));
        assert!(!has_words("<body><img src=\"a.jpg\"/> \n</body>"));
        assert!(has_words("<body><p>Page one</p></body>"));
        let s: Vec<_> = styles_in("<style type=\"a\">p{}</style><p style=\"x:y\">").collect();
        assert_eq!(s, ["p{}", "x:y"]);
    }

    #[test]
    fn names_become_letters() {
        assert_eq!(
            plain_names("a&nbsp;b &amp; &#65; c"),
            "a\u{a0}b &amp; &#65; c"
        );
        assert_eq!(plain_names("x & y &foo; z"), "x &amp; y &amp;foo; z");
    }
}
