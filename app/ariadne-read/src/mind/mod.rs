//! 思维导图：XMind、FreeMind、MindManager 等。各家的文件读成同一棵树，在后台的 Edge 里量好
//! 每个主题多大，排开、连线，每张图印成一页；写在主题里的备注列在后面。

mod read;

use std::sync::Arc;

use serde_json::{Map, Value, json};
use specular_core::Source;
use specular_decode::{ContentsEntry, Format, Result, Session};

use crate::{remarks, web};

const LAY: &str = include_str!("lay.js");
const STYLE: &str = include_str!("mind.css");
/// 一份最多多少个主题、一层套一层最多多深。
const MOST: usize = 50_000;
const DEEPEST: usize = 200;

/// 一个主题。
#[derive(Clone, Debug, Default)]
pub struct Topic {
    pub id: String,
    pub text: String,
    pub kids: Vec<Topic>,
    pub note: String,
    pub labels: Vec<String>,
    /// 图标：一个字，和它的底色（没有底色的是空的）。
    pub marks: Vec<(String, &'static str)>,
    pub href: String,
    /// 第几张图片，和写明的宽高。
    pub picture: Option<(usize, f64, f64)>,
    /// 网页样式里的几项。
    pub look: Look,
    /// 在中心的哪一边：`l`、`r`，没说的是空的。
    pub side: &'static str,
    /// 标注：贴在主题旁边的一句话。
    pub calls: Vec<String>,
    /// 概要：括住第几个到第几个孩子，写的是什么。
    pub sums: Vec<(usize, usize, Topic)>,
    /// 外框：框住第几个到第几个孩子，标题。
    pub frames: Vec<(usize, usize, String)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    pub fill: String,
    pub ink: String,
    pub line: String,
    pub size: f64,
    pub bold: Option<bool>,
    pub italic: bool,
    pub strike: bool,
    /// `round`、`rect`、`ellipse`、`under`、`none`。
    pub shape: &'static str,
}

/// 怎么排开。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Way {
    /// 两边。
    #[default]
    Both,
    Right,
    Left,
    /// 组织结构图。
    Down,
    /// 一层层缩进。
    Tree,
}

#[derive(Debug, Default)]
pub struct Sheet {
    pub title: String,
    pub root: Topic,
    /// 不连着中心的。
    pub loose: Vec<Topic>,
    /// 从哪个主题到哪个主题，写的是什么。
    pub links: Vec<(String, String, String)>,
    pub way: Way,
    pub back: String,
    /// 每一支用一种颜色。
    pub colours: Vec<String>,
    /// 中心主题、第一层、再往下的样子。
    pub usual: [Look; 3],
}

#[derive(Debug, Default)]
pub struct Book {
    pub sheets: Vec<Sheet>,
    pub pictures: Vec<Vec<u8>>,
    /// 没显示的图片有几张。
    pub lost: usize,
}

fn look(l: &Look) -> Value {
    let mut o = Map::new();
    let mut put = |k: &str, v: &str| {
        if !v.is_empty() {
            o.insert(k.to_owned(), v.into());
        }
    };
    put("fill", &l.fill);
    put("ink", &l.ink);
    put("line", &l.line);
    put("shape", l.shape);
    if l.size > 0.0 {
        o.insert("size".into(), l.size.clamp(6.0, 96.0).into());
    }
    if let Some(b) = l.bold {
        o.insert("bold".into(), b.into());
    }
    for (k, v) in [("italic", l.italic), ("strike", l.strike)] {
        if v {
            o.insert(k.into(), true.into());
        }
    }
    o.into()
}

/// `left`：还能放多少个。
fn topic(t: &Topic, left: &mut usize, depth: usize) -> Value {
    *left = left.saturating_sub(1);
    let mut o = Map::new();
    o.insert("t".into(), t.text.trim().into());
    let mut put = |k: &str, v: Value, on: bool| {
        if on {
            o.insert(k.to_owned(), v);
        }
    };
    put("id", t.id.as_str().into(), !t.id.is_empty());
    put("n", t.note.trim().into(), !t.note.trim().is_empty());
    put("l", json!(t.labels), !t.labels.is_empty());
    put("m", json!(t.marks), !t.marks.is_empty());
    let web = ["http://", "https://", "mailto:"];
    let web = web.iter().any(|p| t.href.starts_with(p));
    put("h", t.href.as_str().into(), web);
    put("p", json!(t.picture), t.picture.is_some());
    put("s", look(&t.look), t.look != Look::default());
    put("side", t.side.into(), !t.side.is_empty());
    put("c", json!(t.calls), !t.calls.is_empty());
    put("f", json!(t.frames), !t.frames.is_empty());
    let mut grow = |t: &Topic| (*left > 0 && depth < DEEPEST).then(|| topic(t, left, depth + 1));
    let kids: Vec<Value> = t.kids.iter().filter_map(&mut grow).collect();
    let sums: Vec<Value> = (t.sums.iter())
        .filter_map(|(a, b, t)| Some(json!([a, b, grow(t)?])))
        .collect();
    put("k", kids.into(), !t.kids.is_empty());
    put("u", sums.into(), !t.sums.is_empty());
    o.into()
}

fn count(t: &Topic) -> usize {
    let more = t.sums.iter().map(|s| count(&s.2));
    1 + t.kids.iter().map(count).chain(more).sum::<usize>()
}

/// MindNode 的 `contents.xml`。
pub fn is_node(source: &Source) -> bool {
    let named = |n: &std::ffi::OsStr| n.eq_ignore_ascii_case("contents.xml");
    let has = |w: &[u8]| memchr::memmem::find(source.bytes(), w).is_some();
    source.path().file_name().is_some_and(named) && has(b"mindMaps") && has(b"mainNode")
}

/// `None`：内容不是思维导图。
pub fn open(source: &Arc<Source>, ext: &str) -> Option<Result<Arc<dyn Session>>> {
    let book = match read::book(source.bytes(), ext)? {
        Ok(b) => b,
        Err(e) => return Some(Err(e)),
    };
    Some(show(source, &book))
}

fn show(source: &Arc<Source>, book: &Book) -> Result<Arc<dyn Session>> {
    let mut left = MOST;
    let way = |w: Way| match w {
        Way::Both => "both",
        Way::Right => "right",
        Way::Left => "left",
        Way::Down => "down",
        Way::Tree => "tree",
    };
    let sheets: Vec<Value> = (book.sheets.iter())
        .map(|s| {
            json!({
                "root": topic(&s.root, &mut left, 0),
                "loose": s.loose.iter().map(|t| topic(t, &mut left, 0)).collect::<Vec<_>>(),
                "links": s.links,
                "way": way(s.way),
                "back": s.back,
                "colours": s.colours,
                "usual": s.usual.each_ref().map(look),
            })
        })
        .collect();
    let mut lost = book.lost;
    let pictures: Vec<Option<String>> = (book.pictures.iter())
        .map(|b| {
            let url = crate::office::picture_url(b);
            lost += usize::from(url.is_none());
            url
        })
        .collect();
    let json = |v: Value| v.to_string().replace('<', "\\u003c");
    let html = format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><style>{STYLE}</style></head><body>\
         <script>const SHEETS={},PICTURES={},NOTES={};{LAY}</script></body></html>",
        json(sheets.into()),
        json(json!(pictures)),
        json(t!("备注").into()),
    );
    let setter = web::typesetter()
        .ok_or_else(|| crate::told(t!("排版需要 Microsoft Edge，但未在此计算机上找到")))?;
    let (pdf, seen) = setter.typeset(&html, web::tagged())?;
    let name = source.path().with_extension("pdf");
    let pdf = Arc::new(Source::from_vec(name, pdf));
    web::printed(source, web::tagged());
    let inner = crate::registry().open_as(pdf, Format::Pdf)?;
    let mut contents: Vec<ContentsEntry> = (book.sheets.iter().enumerate())
        .map(|(i, s)| {
            let title = if s.title.is_empty() {
                &s.root.text
            } else {
                &s.title
            };
            entry(title.trim(), i)
        })
        .collect();
    if seen["notes"].as_u64().unwrap_or(0) > 0 {
        contents.push(entry(t!("备注"), book.sheets.len()));
    }
    let mut told = Vec::new();
    if lost > 0 {
        told.push(tf!("{n} 张图片未显示", n = lost));
    }
    let all: usize = book.sheets.iter().map(|s| count(&s.root)).sum();
    if left == 0 && all > MOST {
        told.push(t!("文档中的部分内容不受支持，未显示").to_owned());
    }
    remarks::put(source, Vec::new());
    Ok(crate::office::covered(source, inner, contents, told))
}

fn entry(title: &str, page: usize) -> ContentsEntry {
    ContentsEntry {
        title: title.lines().next().unwrap_or("").into(),
        depth: 0,
        page: Some(page as u32),
    }
}

#[cfg(test)]
mod tests;
