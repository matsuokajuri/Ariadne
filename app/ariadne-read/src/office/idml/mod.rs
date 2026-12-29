//! InDesign 的交换格式：`.idml`（一包 XML）、`.idms`（片段）和 InCopy 的 `.icml`。
//!
//! 每一页写成一页网页：图形用 SVG，文字留给 `flow.js` 流进一个个文本框。

mod page;
pub mod scribus;
mod styles;
mod text;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine;
use specular_core::Source;
use specular_decode::{DecodeError, Result, Session};

use super::draw::{measure, png, r2};
use super::link;
use super::sheaf::{Lacks, Press, Sheaf, Sheet};
use super::xml::{El, Package, escape, parse};
use page::{
    Edges, M, SAME, Spot, around, at, corners, extent, is_item, matrix, meet, numbers, then,
};
use styles::Styles;

const CSS: &str = include_str!("style.css");
const FLOW: &str = include_str!("flow.js");
/// 网页最多写多长。
const MOST: usize = 256 << 20;
/// 链接的图片最大的不读。
const BIGGEST: u64 = 1 << 30;

/// 一个文本框：它自己的号码、写在网页里的号码、分几栏。
type Column = (String, String, usize);

pub struct Desk<'a> {
    styles: Styles,
    stories: HashMap<String, El>,
    /// 链接从哪儿来 → 去哪儿。
    links: HashMap<String, String>,
    /// 不显示的条件文本。
    hidden: HashSet<String>,
    /// 关着的图层。
    off: HashSet<String>,
    /// 在找不找得到、读不读得出旁边的一个文件。
    near: &'a dyn Fn(&str) -> Option<Vec<u8>>,
    pictures: Vec<Vec<u8>>,
    seen: HashMap<String, Option<usize>>,
    /// 没有找到的图片叫什么。
    lost: BTreeSet<String>,
    /// 写好了的文章。
    told: HashMap<String, String>,
    /// 哪一篇（母版上的每页一篇）放在哪几个框里。
    cols: HashMap<String, (String, Vec<Column>)>,
    placed: HashSet<String>,
    numbers: HashMap<String, [u32; 10]>,
    /// 正在画的东西，从外到里。
    path: Vec<String>,
    clips: String,
    marks: usize,
    tale: usize,
    tales: usize,
    deep: usize,
    ends: usize,
    written: usize,
    cut: bool,
    rough: usize,
    objects: usize,
}

/// `file:/C:/图片/a%20b.jpg` 这样的地址最后的文件名；老 Mac 的路径用冒号分。
fn file_name(uri: &str) -> String {
    let name = link::percent(uri);
    let name = name.rsplit(['/', '\\', ':']).next().unwrap_or("");
    name.to_owned()
}

/// 链接的图片只在文档旁边和旁边的 `Links` 里找，别的盘、别的电脑上的不去碰。
fn beside(own: &Path, name: &str) -> Option<Vec<u8>> {
    let bad = name.is_empty()
        || name.contains(['/', '\\', ':', '\0'])
        || name.trim_matches('.').is_empty();
    let dir = own.parent().filter(|_| !bad)?;
    let places: [PathBuf; 2] = [dir.join("Links").join(name), dir.join(name)];
    let one = |p: &PathBuf| {
        let meta = std::fs::metadata(p).ok()?;
        (meta.is_file() && meta.len() <= BIGGEST).then(|| std::fs::read(p).ok())?
    };
    places.iter().find_map(one)
}

/// JPEG 里有几种颜色：印刷用的四色，浏览器显示得不对。
fn inks(b: &[u8]) -> u8 {
    let mut i = 2;
    while let Some(&[0xff, kind, hi, lo]) =
        b.get(i..i + 4).and_then(|v| <&[u8; 4]>::try_from(v).ok())
    {
        if matches!(kind, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf) {
            return b.get(i + 9).copied().unwrap_or(3);
        }
        i += 2 + usize::from(u16::from_be_bytes([hi, lo]));
    }
    3
}

impl Desk<'_> {
    /// 一张图：先用文件里带着的，再到旁边去找。`(w, h)` 是摆出来多大，磅。
    fn find(&mut self, uri: &str, data: Option<&str>, size: (f64, f64)) -> Option<usize> {
        let key = match data {
            Some(d) => format!("{}:{}", d.len(), d.trim().get(..200).unwrap_or(d)),
            None => uri.to_owned(),
        };
        if let Some(i) = self.seen.get(&key) {
            return *i;
        }
        let name = file_name(uri);
        let bytes = match data {
            Some(d) => {
                let d: String = d.split_whitespace().collect();
                base64::engine::general_purpose::STANDARD.decode(d).ok()
            }
            None => (self.near)(&name),
        };
        let done = bytes.and_then(|b| ready(b, &name, size));
        let i = done.map(|b| {
            self.pictures.push(b);
            self.pictures.len() - 1
        });
        if i.is_none() {
            let shown = if name.is_empty() {
                "?".to_owned()
            } else {
                name
            };
            self.lost.insert(shown);
        }
        self.seen.insert(key, i);
        i
    }
}

/// 换成浏览器认识的，大小按 300 dpi 够用为止。
fn ready(b: Vec<u8>, name: &str, (w, h): (f64, f64)) -> Option<Vec<u8>> {
    let want = |v: f64| (v / 72.0 * 300.0).clamp(64.0, 6000.0);
    let web = b.starts_with(b"\x89PNG") || b.starts_with(b"\xFF\xD8") && inks(&b) != 4;
    let small = measure(&b).is_some_and(|m| m.0 <= want(w) * 2.0 && m.1 <= want(h) * 2.0);
    if web && small {
        return Some(b);
    }
    let image = crate::pixels::fitted(name, &b, (want(w), want(h)))?;
    png(&image)
}

/// 一页：在哪一个跨页上，怎么从跨页换过来。
struct Leaf {
    page: El,
    spread: usize,
    /// 跨页的坐标 → 这一页的。
    home: M,
    size: (f64, f64),
}

/// `e` 是一页；换算和大小。
fn leaf(e: &El) -> Option<(M, (f64, f64))> {
    let b = numbers(e.at("GeometricBounds")?);
    let [t, l, b, r] = b[..] else { return None };
    let m = matrix(e);
    let det = m[0] * m[3] - m[1] * m[2];
    if det.abs() < 1e-9 || r - l < 1.0 || b - t < 1.0 {
        return None;
    }
    let edges = around(corners([l, t, r, b]).into_iter().map(|p| at(&m, p)))?;
    let size = (edges[2] - edges[0], edges[3] - edges[1]);
    Some(([1.0, 0.0, 0.0, 1.0, -edges[0], -edges[1]], size))
}

struct Doc {
    spreads: Vec<El>,
    masters: HashMap<String, El>,
    /// 图层从下往上。
    layers: Vec<String>,
    /// 文章照文件里的先后。
    stories: Vec<String>,
    /// 几个零件读不出来。
    broken: usize,
}

fn read(root: &El, more: &dyn Fn(&str) -> Option<El>, desk: &mut Desk<'_>) -> Doc {
    let mut doc = Doc {
        spreads: Vec::new(),
        masters: HashMap::new(),
        layers: Vec::new(),
        stories: Vec::new(),
        broken: 0,
    };
    let mut all: Vec<El> = Vec::new();
    for k in &root.kids {
        match k.at("src") {
            // 每一篇、每一个跨页单独一个零件。
            Some(src) => match more(src) {
                Some(e) => all.extend(e.kids.iter().cloned()),
                None => doc.broken += 1,
            },
            None => all.push(k.clone()),
        }
    }
    for e in &all {
        match &*e.name {
            "Spread" => doc.spreads.push(e.clone()),
            "MasterSpread" => {
                doc.masters
                    .insert(e.at("Self").unwrap_or("").to_owned(), e.clone());
            }
            "Story" | "XmlStory" => {
                let id = e.at("Self").unwrap_or("").to_owned();
                doc.stories.push(id.clone());
                desk.stories.insert(id, e.clone());
            }
            _ => {
                desk.styles.take(e);
                if e.is("Layer") {
                    let id = e.at("Self").unwrap_or("").to_owned();
                    if e.at("Visible") == Some("false") || e.at("Printable") == Some("false") {
                        desk.off.insert(id.clone());
                    }
                    doc.layers.push(id);
                }
                if e.is("Condition") && e.at("Visible") == Some("false") {
                    desk.hidden.insert(e.at("Self").unwrap_or("").to_owned());
                }
            }
        }
    }
    links(&all, desk);
    doc
}

/// 超链接：从哪一截文字、哪个图形，到哪个网址、哪一页。
fn links(all: &[El], desk: &mut Desk<'_>) {
    let named = |kind: &'static str| all.iter().filter(move |e| e.is(kind));
    let mut to: HashMap<&str, String> = HashMap::new();
    for e in all {
        let Some(id) = e.at("Self") else { continue };
        let url = match &*e.name {
            "HyperlinkURLDestination" => e.at("DestinationURL").map(str::to_owned),
            "HyperlinkPageDestination" => e.at("DestinationPage").map(|p| format!("#pg-{p}")),
            _ => None,
        };
        to.extend(url.filter(|u| !u.is_empty()).map(|u| (id, u)));
    }
    let items: HashMap<&str, &str> = named("HyperlinkPageItemSource")
        .filter_map(|e| Some((e.at("Self")?, e.at("SourcePageItem")?)))
        .collect();
    for h in named("Hyperlink") {
        let Some(source) = h.at("Source") else {
            continue;
        };
        let end = h.down("Properties/Destination").map(|d| d.words());
        let Some(end) = end else { continue };
        let url = match to.get(end.trim()) {
            Some(u) => u.clone(),
            None if end.contains("HyperlinkTextDestination") => format!("#d-{}", end.trim()),
            None => continue,
        };
        let source = items.get(source).copied().unwrap_or(source);
        desk.links.insert(source.to_owned(), url);
    }
}

/// 母版上对应的那一页：左页对左页，右页对右页。
fn side(master: &El, page: &El) -> Option<(M, (f64, f64))> {
    let pages: Vec<&El> = master.all("Page").collect();
    let left = |e: &El| {
        let b = numbers(e.at("GeometricBounds").unwrap_or(""));
        let m = matrix(e);
        b.len() == 4 && at(&m, ((b[1] + b[3]) / 2.0, 0.0)).0 < 0.0
    };
    let own = left(page);
    let pick = pages.iter().find(|p| left(p) == own).or(pages.first())?;
    leaf(pick)
}

/// 要画的一样东西：哪一层、是不是这一页自己的、什么、怎么换算、是不是母版上的。
type Thing = (usize, bool, El, M, bool);

impl Doc {
    fn layer(&self, e: &El) -> usize {
        let id = e.at("ItemLayer").unwrap_or("");
        self.layers.iter().position(|l| l == id).unwrap_or(0)
    }

    /// 母版上的东西，母版自己还可以再用母版。
    fn base(&self, page: &El, over: &HashSet<&str>, depth: usize, out: &mut Vec<Thing>) {
        let Some(master) = page.at("AppliedMaster").and_then(|m| self.masters.get(m)) else {
            return;
        };
        let Some((home, size)) = side(master, page).filter(|_| depth < 8) else {
            return;
        };
        if let Some(own) = master.kid("Page") {
            self.base(own, over, depth + 1, out);
        }
        let shift = matrix_of(page.at("MasterPageTransform"));
        let home = then(&shift, &home);
        let edges = [0.0, 0.0, size.0, size.1];
        for e in master.kids.iter().filter(|k| is_item(k)) {
            let taken = e.at("Self").is_some_and(|s| over.contains(s));
            if !taken && extent(e, &home).is_some_and(|b| meet(&b, &edges)) {
                out.push((self.layer(e), false, e.clone(), home, true));
            }
        }
    }
}

fn matrix_of(v: Option<&str>) -> M {
    numbers(v.unwrap_or("")).try_into().unwrap_or(SAME)
}

/// 不是 InDesign 的返回 `None`。
pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let b = source.bytes();
    let press = Press::start();
    if b.starts_with(b"PK") {
        let pkg = Package::open(b.to_vec())?;
        if !pkg.has("designmap.xml") {
            return None;
        }
        let part = |name: &str| parse(&text::marked(&pkg.text(name)?));
        let Some(root) = part("designmap.xml") else {
            return Some(Err(crate::broken()));
        };
        let mut told = Vec::new();
        if pkg.torn() {
            told.push(t!("文件不完整，末尾数据缺失").to_owned());
        }
        return Some(bind(source, press, &root, &part, told));
    }
    let words = crate::plain::source_file(source, false)
        .ok()?
        .head_text(usize::MAX);
    if !words
        .get(..words.len().min(4096))
        .unwrap_or("")
        .contains("<?aid ")
    {
        return None;
    }
    let Some(root) = parse(&text::marked(&words)) else {
        return Some(Err(crate::broken()));
    };
    Some(bind(source, press, &root, &|_| None, Vec::new()))
}

fn bind(
    source: &Arc<Source>,
    press: Press,
    root: &El,
    part: &dyn Fn(&str) -> Option<El>,
    mut told: Vec<String>,
) -> Result<Arc<dyn Session>> {
    let path = source.path().to_path_buf();
    let near = move |name: &str| beside(&path, name);
    let mut desk = desk(&near);
    let doc = read(root, part, &mut desk);
    let sheets = sheets(&doc, &mut desk);
    if sheets.is_empty() {
        return Err(DecodeError::Malformed("no pages".into()));
    }
    if doc.broken > 0 {
        told.push(tf!("{n} 份数据无法读取，未显示", n = doc.broken));
    }
    if desk.cut {
        told.push(t!("内容过多，仅显示一部分").to_owned());
    }
    if desk.objects > 0 {
        told.push(tf!("{n} 个嵌入对象未显示", n = desk.objects));
    }
    if desk.rough > 0 {
        told.push(tf!("{n} 处格式以近似效果显示", n = desk.rough));
    }
    if !desk.lost.is_empty() {
        let files: Vec<String> = desk.lost.iter().cloned().collect();
        told.push(tf!(
            "缺少链接的图片：{files}",
            files = ariadne_lang::some(&files)
        ));
    }
    let sheaf = Sheaf {
        sheets,
        pictures: desk.pictures.iter().map(Vec::as_slice).collect(),
        css: CSS,
        script: FLOW,
        grow: false,
    };
    let lacks = Lacks {
        pictures: 0,
        told,
        over: Some(|n| tf!("{n} 篇文字超出文本框，超出部分未显示", n = n)),
    };
    press.bind(source, sheaf, lacks)
}

fn desk<'a>(near: &'a dyn Fn(&str) -> Option<Vec<u8>>) -> Desk<'a> {
    Desk {
        styles: Styles::default(),
        stories: HashMap::new(),
        links: HashMap::new(),
        hidden: HashSet::new(),
        off: HashSet::new(),
        near,
        pictures: Vec::new(),
        seen: HashMap::new(),
        lost: BTreeSet::new(),
        told: HashMap::new(),
        cols: HashMap::new(),
        placed: HashSet::new(),
        numbers: HashMap::new(),
        path: Vec::new(),
        clips: String::new(),
        marks: 0,
        tale: 0,
        tales: 0,
        deep: 0,
        ends: 0,
        written: 0,
        cut: false,
        rough: 0,
        objects: 0,
    }
}

fn sheets(doc: &Doc, desk: &mut Desk<'_>) -> Vec<Sheet> {
    let mut pages: Vec<Leaf> = Vec::new();
    for (i, s) in doc.spreads.iter().enumerate() {
        let before = pages.len();
        for p in s.all("Page") {
            if let Some((home, size)) = leaf(p) {
                pages.push(Leaf {
                    page: p.clone(),
                    spread: i,
                    home,
                    size,
                });
            }
        }
        // 片段没有页，照里面的东西多大就是多大。
        if pages.len() == before {
            let all = s
                .kids
                .iter()
                .filter(|k| is_item(k))
                .filter_map(|k| extent(k, &SAME));
            if let Some(b) = around(all.flat_map(corners)) {
                pages.push(Leaf {
                    page: El::default(),
                    spread: i,
                    home: [1.0, 0.0, 0.0, 1.0, -b[0], -b[1]],
                    size: ((b[2] - b[0]).max(10.0), (b[3] - b[1]).max(10.0)),
                });
            }
        }
    }
    let mut out: Vec<Sheet> = Vec::new();
    for (i, p) in pages.iter().enumerate() {
        if desk.cut {
            break;
        }
        let html = one(doc, desk, p, i);
        let name = p.page.at("Name").unwrap_or("");
        out.push(Sheet {
            title: match name {
                "" if pages.len() == 1 => String::new(),
                "" => tf!("第 {n} 页", n = i + 1),
                n => tf!("第 {n} 页", n),
            },
            depth: 0,
            over: Vec::new(),
            html,
            size: p.size,
        });
    }
    // 文章从粘贴板上的框里穿过的：那几个框也要占住那几段字。
    let mut away = String::new();
    for (i, p) in pages.iter().enumerate() {
        if i > 0 && pages[i - 1].spread == p.spread {
            continue;
        }
        threads(doc, desk, p, &mut away);
    }
    let tales = tales(doc, desk);
    if let Some(first) = out.first_mut() {
        let end = first.html.len() - "</div>".len();
        let clips = std::mem::take(&mut desk.clips);
        let more = format!(
            "<div class=\"o all away\">{away}</div>{}{tales}",
            defs(&clips)
        );
        first.html.insert_str(end, &more);
    }
    if out.is_empty() {
        out.extend(loose(doc, desk));
    }
    out
}

fn defs(clips: &str) -> String {
    match clips.is_empty() {
        true => String::new(),
        false => format!("<svg class=\"defs\"><defs>{clips}</defs></svg>"),
    }
}

/// 一页。
fn one(doc: &Doc, desk: &mut Desk<'_>, p: &Leaf, index: usize) -> String {
    let edges: Edges = [0.0, 0.0, p.size.0, p.size.1];
    let spread = &doc.spreads[p.spread];
    let over = p.page.at("OverrideList").unwrap_or("");
    let over: HashSet<&str> = over.split_whitespace().collect();
    let mut things: Vec<Thing> = Vec::new();
    if spread.at("ShowMasterItems") != Some("false") {
        doc.base(&p.page, &over, 0, &mut things);
    }
    for e in spread.kids.iter().filter(|k| is_item(k)) {
        if extent(e, &p.home).is_some_and(|b| meet(&b, &edges)) {
            things.push((doc.layer(e), true, e.clone(), p.home, false));
        }
    }
    things.sort_by_key(|t| (t.0, t.1));
    let mut wraps = Vec::new();
    for t in &things {
        if t.2.at("ItemLayer").is_none_or(|l| !desk.off.contains(l)) {
            desk.wraps(&t.2, &t.3, &mut wraps);
        }
    }
    let number = (index + 1).to_string();
    let name = p.page.at("Name").unwrap_or(&number);
    let mut html = format!(
        "<div class=\"pub\" id=\"pg-{}\" style=\"width:{}pt;height:{}pt\">",
        escape(p.page.at("Self").unwrap_or("")),
        r2(p.size.0),
        r2(p.size.1)
    );
    let paper = desk.styles.paint(Some("Color/Paper"), None).flat();
    if let Some(c) = paper.filter(|c| *c != [255; 3]) {
        let _ = write!(
            html,
            "<div class=\"o all\" style=\"background:{}\"></div>",
            styles::hex(c)
        );
    }
    for (.., e, m, master) in &things {
        let spot = Spot {
            name,
            index,
            master: *master,
            wraps: &wraps,
            edges,
            inline: false,
        };
        desk.item(e, m, &spot, &mut html);
    }
    let clips = std::mem::take(&mut desk.clips);
    html.push_str(&defs(&clips));
    html.push_str("</div>");
    html
}

/// 哪一篇文章依次流过哪些框，照框自己写的前后关系。
fn order(doc: &Doc) -> HashMap<String, Vec<El>> {
    let mut all: Vec<&El> = Vec::new();
    for s in doc.spreads.iter().chain(doc.masters.values()) {
        for name in [
            "TextFrame",
            "EndnoteTextFrame",
            "Rectangle",
            "Oval",
            "Polygon",
        ] {
            s.find_all(name, &mut all);
        }
    }
    let mut of: HashMap<&str, Vec<&El>> = HashMap::new();
    for e in all {
        if let Some(s) = e.at("ParentStory") {
            of.entry(s).or_default().push(e);
        }
    }
    let mut out = HashMap::new();
    for (story, frames) in of {
        let by: HashMap<&str, &El> = frames
            .iter()
            .filter_map(|e| Some((e.at("Self")?, *e)))
            .collect();
        let known = |v: Option<&str>| v.filter(|v| by.contains_key(v)).map(str::to_owned);
        let mut line: Vec<El> = Vec::new();
        let mut had: HashSet<String> = HashSet::new();
        for head in frames
            .iter()
            .filter(|e| known(e.at("PreviousTextFrame")).is_none())
        {
            let mut now = head.at("Self").map(str::to_owned);
            while let Some(id) = now.filter(|id| had.insert(id.clone())) {
                let Some(e) = by.get(id.as_str()) else { break };
                line.push((*e).clone());
                now = known(e.at("NextTextFrame"));
            }
        }
        out.insert(story.to_owned(), line);
    }
    out
}

/// 有的框在页面外面，有的在页面里：外面的也放一份看不见的。
fn threads(doc: &Doc, desk: &mut Desk<'_>, p: &Leaf, out: &mut String) {
    for e in doc.spreads[p.spread]
        .kids
        .iter()
        .filter(|k| k.is("TextFrame"))
    {
        let (Some(id), Some(story)) = (e.at("Self"), e.at("ParentStory")) else {
            continue;
        };
        if desk.placed.contains(id) || !desk.cols.contains_key(story) {
            continue;
        }
        let spot = Spot {
            name: "",
            index: 0,
            master: false,
            wraps: &[],
            edges: [0.0; 4],
            inline: false,
        };
        desk.item(e, &p.home, &spot, out);
    }
}

/// 每一篇写在一个看不见的地方，说好放进哪几个框。
fn tales(doc: &Doc, desk: &mut Desk<'_>) -> String {
    let order = order(doc);
    let mut all: Vec<(String, (String, Vec<Column>))> = desk.cols.drain().collect();
    all.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out = String::new();
    for (_, (story, mut frames)) in all {
        if let Some(line) = order.get(&story) {
            let place = |id: &str| line.iter().position(|e| e.at("Self") == Some(id));
            frames.sort_by_key(|f| place(&f.0));
        }
        let keys: Vec<&str> = frames.iter().map(|f| f.1.as_str()).collect();
        let _ = write!(
            out,
            "<div class=\"story\" hidden data-frames=\"{}\">",
            escape(&keys.join(" "))
        );
        out.push_str(&desk.story(&story));
        out.push_str("</div>");
    }
    out
}

/// 只有文章、没有版面的（InCopy 的稿子）：排在一页接一页的 A4 上。
fn loose(doc: &Doc, desk: &mut Desk<'_>) -> Option<Sheet> {
    let mut text = String::new();
    for id in &doc.stories {
        text.push_str(&desk.story(id));
    }
    if text.is_empty() {
        return None;
    }
    let clips = std::mem::take(&mut desk.clips);
    let html = format!(
        "<div class=\"pub\" style=\"width:595.28pt;height:841.89pt\"><div class=\"o\" id=\"f0\" style=\"left:0;top:0\"><div class=\"frame\" id=\"c0\" data-k=\"0\" data-g=\"0\" data-page=\"1\" data-first=\"d 0\" style=\"left:64pt;top:64pt;width:467.28pt;height:713.89pt\"><div class=\"c\"></div></div></div>{}<div class=\"story\" hidden data-more data-frames=\"0\">{text}</div></div>",
        defs(&clips)
    );
    Some(Sheet {
        title: String::new(),
        depth: 0,
        over: Vec::new(),
        html,
        size: (595.28, 841.89),
    })
}

#[cfg(test)]
mod tests;
