//! LRF：索尼阅读器最早用的书（BBeB）。
//!
//! 一个个有编号的对象：页树列着页，页列着块，块引着文字或图片，样式也各是一个对象。
//! 文字是 UTF-16，和记号混在一起；记号的高字节都是 0xF5。

use std::collections::{HashMap, HashSet};
use std::fmt::Write;

use specular_epub::{HtmlDoc, HtmlSection};

use super::{MOST, PLAIN, unzip, wide};
use crate::office::xml::{El, escape, parse};

/// 对象引着对象，最多这么深。
const DEEP: usize = 12;

pub fn sniff(b: &[u8]) -> bool {
    b.starts_with(b"L\0R\0F\0")
}

fn u2(b: &[u8], at: usize) -> usize {
    b.get(at..at + 2)
        .map_or(0, |v| usize::from(u16::from_le_bytes([v[0], v[1]])))
}

fn u4(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4)
        .map_or(0, |v| u32::from_le_bytes([v[0], v[1], v[2], v[3]]))
}

/// 一个记号：是什么，带着什么。
struct Tag<'a> {
    id: u8,
    own: &'a [u8],
}

impl Tag<'_> {
    fn word(&self) -> usize {
        u2(self.own, 0)
    }

    /// 有正负的。
    fn signed(&self) -> f64 {
        f64::from(self.word() as u16 as i16)
    }

    fn id_at(&self, at: usize) -> u32 {
        u4(self.own, at)
    }

    fn ids(&self) -> impl Iterator<Item = u32> {
        let all = self.own.get(2..).unwrap_or_default();
        all.as_chunks::<4>()
            .0
            .iter()
            .map(|v| u32::from_le_bytes(*v))
    }
}

/// 从 `at` 起的一个记号，读过以后 `at` 在它后面；不是记号的返回 `None`。
fn tag<'a>(b: &'a [u8], at: &mut usize) -> Option<Tag<'a>> {
    let head = b.get(*at..*at + 2)?;
    if head[1] != 0xF5 {
        return None;
    }
    let from = *at + 2;
    let size = match head[0] {
        0x01 | 0x05 | 0x06 | 0x4D | 0x62..=0x6B | 0x6E | 0x71 | 0x72 | 0x81 | 0x82 => 0,
        0xA1 | 0xA7 | 0xD8 | 0xF2 | 0xF3 | 0xF5..=0xF8 => 4,
        0xC3 | 0xC5 | 0xC6 | 0xC8 | 0xCA => 2,
        0xA2..=0xC9 | 0xD2 | 0xD6 => 0,
        0x02..=0x04 | 0x07..=0x0A | 0x17 | 0x18 | 0x2D | 0x34 | 0x37 => 4,
        0x44 | 0x45 | 0x4B | 0x4C | 0x53 | 0x5B | 0x7B | 0x7C => 4,
        0x00 | 0x29 | 0xF9 => 6,
        0x49 | 0x4A | 0x6C | 0xD9 => 8,
        0x73 => 10,
        0x4E | 0xD1 => 12,
        0xD7 => 14,
        0x0B | 0x5C => 2 + 4 * u2(b, from),
        0x16 | 0x55 | 0x59 | 0x5A | 0x5D | 0xCC => 2 + u2(b, from),
        0x78 => 10 + u2(b, from + 6),
        _ => 2,
    };
    let own = b.get(from..from + size)?;
    *at = from + size;
    Some(Tag { id: head[0], own })
}

/// 一个对象：种类、记号和它的内容。
struct Object<'a> {
    kind: u8,
    tags: Vec<Tag<'a>>,
    stream: Vec<u8>,
}

impl Object<'_> {
    fn tag(&self, id: u8) -> Option<&Tag<'_>> {
        self.tags.iter().find(|t| t.id == id)
    }
}

/// 内容里的记号。
fn each(b: &[u8]) -> Vec<Tag<'_>> {
    let mut at = 0;
    std::iter::from_fn(|| tag(b, &mut at)).collect()
}

fn object<'a>(b: &'a [u8], key: u8) -> Option<(u32, Object<'a>)> {
    let mut at = 0;
    let first = tag(b, &mut at).filter(|t| t.id == 0)?;
    let mut o = Object {
        kind: *first.own.get(4)?,
        tags: Vec::new(),
        stream: Vec::new(),
    };
    let id = first.id_at(0);
    while let Some(t) = tag(b, &mut at) {
        match t.id {
            0x01 => break,
            0x05 => {
                let size = o.tag(4).map_or(0, |t| t.id_at(0) as usize);
                let how = o.tag(0x54).map_or(0, Tag::word);
                let to = b.len().min(at.saturating_add(size));
                let mut d = b[at..to].to_vec();
                at = to;
                if how & 0x200 != 0 && (1..=0xF0).contains(&key) {
                    let with = (d.len() % usize::from(key)) as u8 + 0x0F;
                    // 图片、字体和声音只盖住开头。
                    let most = if matches!(o.kind, 0x11 | 0x17 | 0x19) {
                        0x400
                    } else {
                        usize::MAX
                    };
                    d.iter_mut().take(most).for_each(|v| *v ^= with);
                }
                if how & 0x100 != 0 {
                    d = unzip(d.get(4..).unwrap_or_default());
                }
                o.stream = d;
            }
            _ => o.tags.push(t),
        }
    }
    Some((id, o))
}

/// 文字的样子；没写的跟着外面的。
#[derive(Clone, Default, PartialEq)]
struct Look {
    size: Option<f64>,
    bold: bool,
    italic: bool,
    color: Option<u32>,
    back: Option<u32>,
    line: Option<&'static str>,
    over: bool,
}

/// 段落的样子。
#[derive(Clone, Copy, Default)]
struct Lay {
    align: usize,
    indent: f64,
    skip: f64,
}

fn dressed(tags: &[Tag], look: &mut Look, lay: &mut Lay) {
    for t in tags {
        match t.id {
            0x11 if t.signed() > 0.0 => look.size = Some(t.signed() / 10.0),
            0x15 => look.bold = t.word() >= 700,
            0x17 => look.color = opaque(t),
            0x18 => look.back = opaque(t),
            0x1D => lay.indent = t.signed() / 10.0,
            0x1E => lay.skip = t.signed() / 10.0,
            0x3C => lay.align = t.word(),
            _ => {}
        }
    }
}

/// 颜色：第一个字节是透明的程度，后面是红、绿、蓝。
fn opaque(t: &Tag) -> Option<u32> {
    let v = t.own.get(..4)?;
    (v[0] == 0).then(|| u32::from_be_bytes([0, v[1], v[2], v[3]]))
}

struct Maker<'a> {
    all: HashMap<u32, Object<'a>>,
    /// 每一页是第几章。
    places: HashMap<u32, usize>,
    /// 链接要去的对象，和它在哪一页。
    wanted: HashMap<u32, u32>,
    /// 正文的字号。
    base: f64,
    /// 一英寸有多少个点。
    dpi: f64,
    pictures: Vec<(String, Vec<u8>)>,
    used: HashSet<u32>,
    out: String,
}

impl Maker<'_> {
    /// 有这么多点的长短，换成正文字号的倍数。
    fn em(&self, dots: f64) -> f64 {
        (dots * 72.0 / self.dpi / self.base * 1000.0).round() / 1000.0
    }

    fn walk(&mut self, id: u32, deep: usize) {
        let Some(o) = self.all.remove(&id) else {
            return;
        };
        if deep < DEEP {
            if self.wanted.contains_key(&id) && self.used.insert(id) {
                let _ = write!(self.out, "<a id=\"o{id}\"></a>");
            }
            match o.kind {
                0x02 | 0x08 => self.page(&o, deep),
                0x06 => self.block(&o, deep),
                0x0A | 0x1D => self.text(&o, deep),
                0x0C => self.image(&o, None, true),
                0x0D => self.canvas(&o, deep),
                0x13 => self.button(&o, deep),
                _ => {}
            }
        }
        self.all.insert(id, o);
    }

    fn page(&mut self, o: &Object, deep: usize) {
        for t in each(&o.stream) {
            match t.id {
                0x03 => self.walk(t.id_at(0), deep + 1),
                0x46 if t.word() > 0 => {
                    let tall = self.em(t.word().min(400) as f64);
                    let _ = write!(self.out, "<div style=\"height:{tall}em\"></div>");
                }
                0x4E | 0x73 => self.out.push_str("<hr/>"),
                _ => {}
            }
        }
    }

    fn block(&mut self, o: &Object, deep: usize) {
        let style = o.tag(0x03).map_or(0, |t| t.id_at(0));
        let mut css = String::new();
        if let Some(s) = self.all.get(&style).filter(|s| s.kind == 0x07) {
            let dots = |id| self.em(s.tag(id).map_or(0, Tag::word).min(400) as f64);
            let (above, below, side) = (dots(0x38), dots(0x3A), dots(0x39));
            if above > 0.0 || below > 0.0 {
                let _ = write!(css, "margin:{above}em 0 {below}em;");
            }
            if side > 0.0 {
                let _ = write!(css, "padding:0 {side}em;");
            }
            if let Some(c) = s.tag(0x34).and_then(opaque) {
                let _ = write!(css, "background:#{c:06x};");
            }
            let wide = s.tag(0x36).map_or(0, Tag::word);
            if wide > 0 && s.tag(0x2E).is_some_and(|t| t.word() != 0) {
                let c = s.tag(0x37).and_then(opaque).unwrap_or(0);
                let _ = write!(css, "border:{wide}px solid #{c:06x};");
            }
        }
        if css.is_empty() {
            self.out.push_str("<div>");
        } else {
            let _ = write!(self.out, "<div style=\"{css}\">");
        }
        for t in each(&o.stream).iter().filter(|t| t.id == 0x03) {
            self.walk(t.id_at(0), deep + 1);
        }
        self.out.push_str("</div>");
    }

    /// 东西各有各的位置的一块。
    fn canvas(&mut self, o: &Object, deep: usize) {
        let dots = |id| o.tag(id).map_or(0, Tag::word) as f64;
        let (w, h) = (self.em(dots(0x51)), self.em(dots(0x52)));
        let _ = write!(
            self.out,
            "<div style=\"position:relative;width:{w}em;height:{h}em\">"
        );
        for t in each(&o.stream).iter().filter(|t| t.id == 0x49) {
            let (x, y) = (self.em(t.word() as f64), self.em(u2(t.own, 2) as f64));
            let _ = write!(
                self.out,
                "<div style=\"position:absolute;left:{x}em;top:{y}em\">"
            );
            self.walk(t.id_at(4), deep + 1);
            self.out.push_str("</div>");
        }
        self.out.push_str("</div>");
    }

    /// 一张图；`size`：行内的，按磅写着大小。
    fn image(&mut self, o: &Object, size: Option<(f64, f64)>, alone: bool) {
        let from = o.tag(0x4C).map_or(0, |t| t.id_at(0));
        let Some(d) = self.all.get(&from).filter(|d| d.kind == 0x11) else {
            return;
        };
        let end = match d.stream.get(..4) {
            Some([0xFF, 0xD8, ..]) => "jpg",
            Some([0x89, b'P', ..]) => "png",
            Some([b'G', b'I', ..]) => "gif",
            Some([b'B', b'M', ..]) => "bmp",
            _ => return,
        };
        let name = format!("p{from}.{end}");
        if self.pictures.iter().all(|p| p.0 != name) {
            self.pictures.push((name.clone(), d.stream.clone()));
        }
        let own = o.tag(0x4B).map(|t| (t.word() as f64, u2(t.own, 2) as f64));
        let size = match size {
            Some((w, h)) => Some((w / self.base, h / self.base)),
            None => own.map(|(w, h)| (self.em(w), self.em(h))),
        };
        let wide = match size {
            Some((w, h)) if w > 0.0 && h > 0.0 => format!(" style=\"width:{w:.3}em\""),
            _ => String::new(),
        };
        let img = format!("<img src=\"images/{name}\" alt=\"\"{wide}/>");
        if alone {
            let _ = write!(self.out, "<div class=\"pic\">{img}</div>");
        } else {
            self.out.push_str(&img);
        }
    }

    /// 能按的图；按了去哪儿的，写成链接。
    fn button(&mut self, o: &Object, deep: usize) {
        let to = jump(o).and_then(|(page, to)| self.link(page, to));
        if let Some(to) = &to {
            let _ = write!(self.out, "<a href=\"{to}\">");
        }
        if let Some(t) = o.tag(0x03) {
            self.walk(t.id_at(0), deep + 1);
        }
        if to.is_some() {
            self.out.push_str("</a>");
        }
    }

    fn link(&self, page: u32, to: u32) -> Option<String> {
        let at = self.places.get(&page)?;
        Some(if self.wanted.contains_key(&to) {
            format!("s{at}.xhtml#o{to}")
        } else {
            format!("s{at}.xhtml")
        })
    }

    fn text(&mut self, o: &Object, deep: usize) {
        let (mut look, mut lay) = (Look::default(), Lay::default());
        let style = o.tag(0x03).map_or(0, |t| t.id_at(0));
        if let Some(s) = self.all.get(&style) {
            dressed(&s.tags, &mut look, &mut lay);
        }
        dressed(&o.tags, &mut look, &mut lay);
        let mut w = Words {
            own: look,
            lay,
            ..Words::default()
        };
        let b = &o.stream;
        let mut at = 0;
        while at + 2 <= b.len() {
            if let Some(t) = tag(b, &mut at) {
                match t.id {
                    0xCC => w.say(&mut self.out, self.base, &wide(&t.own[2..])),
                    0xA1 => w.begin(&mut self.out, self.base),
                    0xA2 => w.end(&mut self.out),
                    // 能按的一段字。
                    0xA7 => {
                        let to = self.all.get(&t.id_at(0)).and_then(jump);
                        let to = to.and_then(|(page, to)| self.link(page, to));
                        let a = to.map_or("<a>".into(), |to| format!("<a href=\"{to}\">"));
                        w.open(&mut self.out, self.base, &a, "</a>", t.id);
                    }
                    // 行内的图。
                    0xD1 => {
                        w.begin(&mut self.out, self.base);
                        let size = (u2(t.own, 0) as f64 / 10.0, u2(t.own, 2) as f64 / 10.0);
                        let id = t.id_at(4);
                        if let Some(o) = self.all.remove(&id) {
                            if o.kind == 0x0C {
                                self.image(&o, Some(size), false);
                            } else if deep + 1 < DEEP && o.kind == 0x13 {
                                self.button(&o, deep + 1);
                            }
                            self.all.insert(id, o);
                        }
                    }
                    0xD2 if w.within => self.out.push_str("<br/>"),
                    0xCA => w.say(&mut self.out, self.base, " "),
                    _ => w.mark(&mut self.out, self.base, &t),
                }
            } else if b[at + 1] == 0xF5 {
                break;
            } else {
                let from = at;
                while b.get(at + 1).is_some_and(|v| *v != 0xF5) {
                    at += 2;
                }
                w.say(&mut self.out, self.base, &wide(&b[from..at]));
            }
        }
        w.end(&mut self.out);
    }
}

/// 按钮要去的页和对象。
fn jump(o: &Object) -> Option<(u32, u32)> {
    let t = o.tags.iter().find(|t| t.id == 0x6C)?;
    Some((t.id_at(0), t.id_at(4)))
}

/// 正在写的一段。
#[derive(Default)]
struct Words {
    own: Look,
    lay: Lay,
    within: bool,
    /// 开着的外壳：是哪个记号开的，怎么关。
    shells: Vec<(u8, &'static str)>,
    /// 正开着的 `<span>` 是什么样子。
    span: Option<Look>,
}

impl Words {
    fn begin(&mut self, out: &mut String, base: f64) {
        if self.within {
            return;
        }
        self.within = true;
        let align = match self.lay.align {
            4 => "text-align:center;",
            8 => "text-align:right;",
            _ => "",
        };
        // 居中的不缩进。
        let indent = if align.is_empty() {
            self.lay.indent / base
        } else {
            0.0
        };
        let _ = write!(out, "<p style=\"{align}text-indent:{indent:.2}em");
        if self.lay.skip > 0.0 {
            let _ = write!(out, ";margin-top:{:.2}em", self.lay.skip / base);
        }
        out.push_str("\">");
    }

    fn end(&mut self, out: &mut String) {
        self.shut(out);
        for (_, end) in std::mem::take(&mut self.shells).iter().rev() {
            out.push_str(end);
        }
        if std::mem::take(&mut self.within) {
            // 空段落也占一行。
            if out.ends_with("\">") {
                out.push_str("&#160;");
            }
            out.push_str("</p>");
        }
    }

    fn shut(&mut self, out: &mut String) {
        if self.span.take().is_some() {
            out.push_str("</span>");
        }
    }

    fn say(&mut self, out: &mut String, base: f64, s: &str) {
        let s: String = (s.chars())
            .filter(|c| !c.is_control() && !matches!(c, '\u{FFFE}' | '\u{FFFF}'))
            .collect();
        if s.is_empty() || (!self.within && s.trim().is_empty()) {
            return;
        }
        self.begin(out, base);
        if self.span.as_ref() != Some(&self.own) {
            self.shut(out);
            let css = css(&self.own, base);
            if !css.is_empty() {
                let _ = write!(out, "<span style=\"{css}\">");
                self.span = Some(self.own.clone());
            }
        }
        out.push_str(&escape(&s));
    }

    fn open(&mut self, out: &mut String, base: f64, with: &str, end: &'static str, id: u8) {
        self.begin(out, base);
        self.shut(out);
        out.push_str(with);
        self.shells.push((id, end));
    }

    /// 关上 `id` 开的外壳，里面还没关的一起关。
    fn close(&mut self, out: &mut String, id: u8) {
        if let Some(at) = self.shells.iter().rposition(|s| s.0 == id) {
            self.shut(out);
            for (_, end) in self.shells.split_off(at).iter().rev() {
                out.push_str(end);
            }
        }
    }

    fn mark(&mut self, out: &mut String, base: f64, t: &Tag) {
        let shell = match t.id {
            0xB7 => ("<sup>", "</sup>"),
            0xB9 => ("<sub>", "</sub>"),
            0xBB => ("<span style=\"white-space:nowrap\">", "</span>"),
            0xBD => ("<span style=\"text-emphasis:dot\">", "</span>"),
            0xA9 => ("<ruby>", "</ruby>"),
            0xAD => ("<rt>", "</rt>"),
            0xC6 if t.word() > 0 => ("<span style=\"border:1px solid\">", "</span>"),
            _ => ("", ""),
        };
        if !shell.0.is_empty() {
            return self.open(out, base, shell.0, shell.1, t.id);
        }
        match t.id {
            0x81 => self.own.italic = true,
            0x82 => self.own.italic = false,
            0xC1 => self.own.line = Some("solid"),
            0xC2 => (self.own.line, self.own.over) = (None, false),
            0x79 => self.own.over = t.word() == 1,
            0x7A if self.own.line.is_some() => {
                self.own.line = match t.word() {
                    0 => None,
                    0x20 => Some("dashed"),
                    0x30 => Some("double"),
                    0x40 => Some("dotted"),
                    _ => Some("solid"),
                };
            }
            0xA8 | 0xAA | 0xAE | 0xB8 | 0xBA | 0xBC | 0xBE | 0xC7 => self.close(out, t.id - 1),
            _ => dressed(std::slice::from_ref(t), &mut self.own, &mut self.lay),
        }
    }
}

fn css(l: &Look, base: f64) -> String {
    let mut s = String::new();
    if let Some(size) = l.size.map(|v| v / base).filter(|v| (v - 1.0).abs() > 0.01) {
        let _ = write!(s, "font-size:{:.2}em;", size.clamp(0.3, 8.0));
    }
    if l.bold {
        s.push_str("font-weight:bold;");
    }
    if l.italic {
        s.push_str("font-style:italic;");
    }
    if let Some(c) = l.color.filter(|c| *c != 0) {
        let _ = write!(s, "color:#{c:06x};");
    }
    if let Some(c) = l.back.filter(|c| *c != 0xFF_FFFF) {
        let _ = write!(s, "background:#{c:06x};");
    }
    if let Some(line) = l.line {
        let side = if l.over { "overline" } else { "underline" };
        let _ = write!(s, "text-decoration:{side} {line};");
    }
    s
}

/// 用得最多的字号，单位是磅。
fn usual(all: &HashMap<u32, Object>) -> f64 {
    let mut seen: HashMap<u16, usize> = HashMap::new();
    for o in all.values().filter(|o| matches!(o.kind, 0x0A | 0x1D)) {
        let style = o.tag(0x03).and_then(|t| all.get(&t.id_at(0)));
        let size = o.tag(0x11).or_else(|| style.and_then(|s| s.tag(0x11)));
        if let Some(v) = size
            .map(|t| t.word() as u16)
            .filter(|v| (20..=720).contains(v))
        {
            *seen.entry(v).or_default() += o.stream.len();
        }
    }
    let most = seen.into_iter().max_by_key(|(v, n)| (*n, *v));
    most.map_or(10.0, |(v, _)| f64::from(v) / 10.0)
}

/// 目录：去哪一页、哪个对象，叫什么。
fn contents(all: &HashMap<u32, Object>) -> Vec<(u32, u32, String)> {
    let Some(o) = all.values().find(|o| o.kind == 0x1E) else {
        return Vec::new();
    };
    let b = &o.stream;
    let count = u4(b, 0) as usize;
    let mut at = 4 * (count.min(b.len()) + 1);
    let mut out = Vec::new();
    for _ in 0..count {
        let size = u2(b, at + 8);
        let Some(name) = b.get(at + 10..at + 10 + size) else {
            break;
        };
        out.push((u4(b, at), u4(b, at + 4), wide(name).trim().to_owned()));
        at += 10 + size;
    }
    out
}

/// 书名这些，是压缩过的 XML。
fn about(b: &[u8], doc: &mut HtmlDoc) {
    let size = u2(b, 0x4C);
    let from = if u2(b, 8) > 800 { 0x58 } else { 0x54 };
    let Some(d) = b.get(from..(from + size).min(b.len())) else {
        return;
    };
    let d = unzip(d);
    let text = match d.get(..2) {
        Some([0xFE, 0xFF]) => encoding_rs::UTF_16BE.decode(&d).0.into_owned(),
        Some([0xFF, 0xFE]) => wide(&d[2..]),
        Some([b'<', 0]) => wide(&d),
        _ => String::from_utf8_lossy(&d).into_owned(),
    };
    let Some(x) = parse(text.trim_start_matches('\u{FEFF}')) else {
        return;
    };
    let one = |n: &str| {
        let e: Option<&El> = x.find(n);
        e.map(|e| e.words().trim().to_owned())
            .filter(|s| !s.is_empty())
    };
    doc.title = one("Title").unwrap_or_default();
    doc.authors = one("Author").into_iter().collect();
    doc.language = one("Language");
}

pub fn read(b: &[u8]) -> Option<HtmlDoc> {
    let mut doc = HtmlDoc::default();
    about(b, &mut doc);
    let (key, count, from) = (b.get(0x0A)?, u4(b, 0x10) as usize, u4(b, 0x18) as usize);
    let list = b.get(from..)?.as_chunks::<16>().0;
    let mut all = HashMap::new();
    let mut order = Vec::new();
    let mut whole = 0u64;
    for e in list.iter().take(count) {
        let (at, size) = (u4(e, 4) as usize, u4(e, 8) as usize);
        let own = b.get(at..b.len().min(at.saturating_add(size)));
        if let Some((id, o)) = own.and_then(|d| object(d, *key)) {
            whole += o.stream.len() as u64;
            if whole > MOST {
                return None;
            }
            order.push(id);
            all.insert(id, o);
        }
    }
    let tree = order.iter().find_map(|id| {
        let t = all.get(id).filter(|o| o.kind == 0x01)?.tag(0x5C)?;
        Some(t.ids().collect::<Vec<_>>())
    });
    let mut pages = tree.unwrap_or_default();
    pages.retain(|p| all.get(p).is_some_and(|o| o.kind == 0x02));
    if pages.is_empty() {
        let is = |id: &u32| all.get(id).is_some_and(|o| o.kind == 0x02);
        pages = order.iter().copied().filter(is).collect();
    }
    let toc = contents(&all);
    let mut wanted: HashMap<u32, u32> = toc.iter().map(|t| (t.1, t.0)).collect();
    wanted.extend(all.values().filter_map(jump).map(|(page, to)| (to, page)));
    // 从右往左翻的书是竖排的。
    let upright = pages.iter().any(|p| {
        let page = &all[p];
        let style = page.tag(0x03).and_then(|t| all.get(&t.id_at(0)));
        let t = page.tag(0x35).or_else(|| style.and_then(|s| s.tag(0x35)));
        t.is_some_and(|t| t.word() == 0x41)
    });
    doc.css = PLAIN.to_owned();
    if upright {
        doc.css.push_str("body{writing-mode:vertical-rl}");
    }
    let dpi = f64::from(u2(b, 0x26) as u16) / 10.0;
    let mut m = Maker {
        base: usual(&all),
        dpi: if (50.0..=600.0).contains(&dpi) {
            dpi
        } else {
            166.0
        },
        places: pages.iter().enumerate().map(|(i, p)| (*p, i)).collect(),
        wanted,
        all,
        pictures: Vec::new(),
        used: HashSet::new(),
        out: String::new(),
    };
    for id in pages {
        let _ = write!(m.out, "<div id=\"p{id}\"></div>");
        let empty = m.out.len();
        m.walk(id, 0);
        if m.out.len() == empty {
            m.out.push_str("<p></p>");
        }
        let headings = (toc.iter().filter(|t| t.0 == id && !t.2.is_empty()))
            .map(|t| {
                let at = if m.used.contains(&t.1) {
                    format!("o{}", t.1)
                } else {
                    format!("p{id}")
                };
                (t.2.clone(), at, 0)
            })
            .collect();
        doc.sections.push(HtmlSection {
            body: std::mem::take(&mut m.out),
            headings,
        });
    }
    doc.pictures = m.pictures;
    Some(doc)
}
