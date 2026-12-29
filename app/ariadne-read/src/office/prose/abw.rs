//! AbiWord 的 `.abw`：整份写在一个 XML 里，样子都写在 `props` 里，写法和 CSS 差不多；
//! 压缩过的 `.zabw` 解开就是它。

use std::collections::HashMap;
use std::io::Read;

use base64::Engine;
use roxmltree::{Document, Node, ParsingOptions};

use super::{
    Book, Cell, Edge, Edges, Layout, Line, Look, Rgb, Row, Runs, Sheet, Spot, Tab, field, run,
    table,
};
use crate::office::old::xml_text;
use crate::office::xml::{Package, completed};

/// 解开以后最多这么大。
const MOST: u64 = 512 << 20;
/// 表格、文本框、脚注一层套一层，最多这么深。
const DEEPEST: usize = 12;

fn is_root(text: &str) -> bool {
    ["<abiword", "<awml"].iter().any(|t| text.contains(t))
}

fn unpacked(b: &[u8], most: u64) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    // 断在半路的，解出多少算多少。
    let _ = flate2::read::GzDecoder::new(b)
        .take(most)
        .read_to_end(&mut out);
    (!out.is_empty()).then_some(out)
}

pub fn sniff(b: &[u8]) -> bool {
    if b.starts_with(&[0x1F, 0x8B]) {
        return unpacked(b, 2048).is_some_and(|h| is_root(&xml_text(&h)));
    }
    b.iter().take(64).any(|c| *c == b'<') && is_root(&xml_text(&b[..b.len().min(2048)]))
}

pub fn convert(b: &[u8]) -> Option<Package> {
    let made;
    let b = if b.starts_with(&[0x1F, 0x8B]) {
        made = unpacked(b, MOST)?;
        &made
    } else {
        b
    };
    let text = xml_text(b);
    let options = || ParsingOptions {
        allow_dtd: !text.contains("<!ENTITY"),
        ..Default::default()
    };
    let whole;
    let mut cut = false;
    let doc = match Document::parse_with_options(&text, options()) {
        Ok(d) => d,
        Err(_) => {
            whole = completed(&text)?;
            cut = true;
            Document::parse_with_options(&whole, options()).ok()?
        }
    };
    let root = doc.root_element();
    let mut r = Reader {
        styles: HashMap::new(),
        data: HashMap::new(),
        lists: HashMap::new(),
        bands: HashMap::new(),
        notes: HashMap::new(),
        book: Book {
            default_tab: 36.0,
            base: Look {
                size: 12.0,
                font: "Times New Roman".to_owned(),
                ..Look::default()
            },
            ..Book::default()
        },
        sheet: Sheet::default(),
        heads: Vec::new(),
        labels: HashMap::new(),
    };
    r.book.parts.skipped = usize::from(cut);
    let body = r.read(root);
    Some(r.book.finish(&body))
}

type Props = HashMap<String, String>;

fn props(s: &str) -> Props {
    s.split(';')
        .filter_map(|p| {
            let (k, v) = p.split_once(':')?;
            Some((k.trim().to_owned(), v.trim().to_owned()))
        })
        .collect()
}

struct Listed {
    parent: String,
    kind: i64,
    start: i64,
    delim: String,
    point: String,
}

/// 一个编号列表数到哪儿了。
#[derive(Default)]
struct Count {
    n: i64,
    /// 上一级当时的编号。
    above: String,
}

struct Reader<'a, 'i> {
    styles: HashMap<&'a str, Props>,
    data: HashMap<&'a str, Node<'a, 'i>>,
    lists: HashMap<&'a str, Listed>,
    /// 页眉页脚，按编号。
    bands: HashMap<&'a str, Node<'a, 'i>>,
    /// 早先的版本把注文放在正文之外。
    notes: HashMap<&'a str, Node<'a, 'i>>,
    book: Book,
    sheet: Sheet,
    /// 标题：第几级、文字、书签；目录用。
    heads: Vec<(u8, String, String)>,
    labels: HashMap<String, Count>,
}

/// 写在哪儿：能用多宽，套了几层。
#[derive(Clone, Copy)]
struct Room {
    wide: f64,
    deep: usize,
}

/// 带单位的长度，换成磅。没有单位的当英寸。
fn length(s: &str) -> Option<f64> {
    let s = s.trim().trim_end_matches('+');
    let at = s
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+')))
        .unwrap_or(s.len());
    let n: f64 = s[..at].parse().ok()?;
    let k = match s[at..].trim() {
        "pt" => 1.0,
        "cm" => 72.0 / 2.54,
        "mm" => 7.2 / 2.54,
        "pi" => 12.0,
        "px" => 0.75,
        "" | "in" => 72.0,
        _ => return None,
    };
    let v = n * k;
    v.is_finite().then_some(v)
}

fn color(s: &str) -> Option<Rgb> {
    let s = s.trim().trim_start_matches('#');
    if s.len() != 6 || !s.is_ascii() {
        return None;
    }
    let v = u32::from_str_radix(s, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

fn at<'a>(n: Node<'a, '_>, name: &str) -> Option<&'a str> {
    n.attributes()
        .find(|a| a.name() == name)
        .map(|a| a.value())
        .filter(|v| !v.is_empty())
}

fn kids<'a, 'i>(n: Node<'a, 'i>, name: &'static str) -> impl Iterator<Item = Node<'a, 'i>> {
    n.children().filter(move |k| k.tag_name().name() == name)
}

/// 一条边线。AbiWord 的样式是数字：0 没有，1 实线，2 虚线，3 点线。
fn edge(p: &Props, side: &str, plain: Option<Edge>) -> Option<Edge> {
    let get = |what: &str| p.get(&format!("{side}-{what}")).map(String::as_str);
    let kind = match get("style") {
        None => plain.as_ref()?.kind,
        Some("0" | "none") => return None,
        Some("2" | "dashed") => "dashed",
        Some("3" | "dotted") => "dotted",
        _ => "single",
    };
    let base = plain.unwrap_or(Edge {
        kind,
        width: 0.75,
        color: [0; 3],
    });
    Some(Edge {
        kind,
        width: get("thickness")
            .and_then(length)
            .unwrap_or(base.width)
            .clamp(0.1, 12.0),
        color: get("color").and_then(color).unwrap_or(base.color),
    })
}

fn edges(p: &Props, plain: Option<&Edge>) -> Edges {
    ["top", "left", "bot", "right"].map(|s| edge(p, s, plain.cloned()))
}

fn back(p: &Props) -> Option<Rgb> {
    if p.get("bg-style").is_some_and(|v| v == "0")
        || p.get("shading-pattern").is_some_and(|v| v == "0")
    {
        return None;
    }
    ["background-color", "shading-foreground-color", "bgcolor"]
        .iter()
        .find_map(|k| color(p.get(*k)?))
}

/// 编号写成哪种样子。
fn counted(kind: i64, n: i64) -> String {
    let u = u32::try_from(n.max(0)).unwrap_or(0);
    match kind {
        1 => letters(u).to_lowercase(),
        2 => letters(u),
        3 => roman(u).to_lowercase(),
        4 => roman(u),
        _ => n.to_string(),
    }
}

/// A…Z、AA…：和表格的列一样数。
fn letters(mut n: u32) -> String {
    let mut s = Vec::new();
    while n > 0 {
        s.push(char::from(b'A' + ((n - 1) % 26) as u8));
        n = (n - 1) / 26;
    }
    s.iter().rev().collect()
}

pub fn roman(n: u32) -> String {
    if n == 0 || n > 3999 {
        return n.to_string();
    }
    let mut n = n;
    let mut s = String::new();
    for (v, t) in [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ] {
        while n >= v {
            s.push_str(t);
            n -= v;
        }
    }
    s
}

/// 不是编号的那几种列表的记号。
fn bullet(kind: i64) -> &'static str {
    match kind {
        6 => "\u{2013}",
        7 => "\u{25A0}",
        8 => "\u{25B2}",
        9 => "\u{2666}",
        10 => "\u{2733}",
        11 => "\u{21D2}",
        12 => "\u{2713}",
        13 => "\u{2752}",
        14 => "\u{261E}",
        15 => "\u{2665}",
        16 => "\u{27A3}",
        _ => "\u{2022}",
    }
}

impl<'a, 'i> Reader<'a, 'i> {
    fn read(&mut self, root: Node<'a, 'i>) -> String {
        for s in kids(root, "styles").flat_map(|n| kids(n, "s")) {
            if let Some(name) = at(s, "name") {
                let mut p = props(at(s, "props").unwrap_or(""));
                if let Some(b) = at(s, "basedon") {
                    p.insert("*".to_owned(), b.to_owned());
                }
                self.styles.insert(name, p);
            }
        }
        for d in kids(root, "data").flat_map(|n| kids(n, "d")) {
            if let Some(name) = at(d, "name") {
                self.data.insert(name, d);
            }
        }
        for l in kids(root, "lists").flat_map(|n| kids(n, "l")) {
            let n = |k: &str| at(l, k).and_then(|v| v.parse::<i64>().ok());
            if let Some(id) = at(l, "id") {
                self.lists.insert(
                    id,
                    Listed {
                        parent: at(l, "parentid").unwrap_or("0").to_owned(),
                        kind: n("type").unwrap_or(0),
                        start: n("start-value").unwrap_or(1),
                        delim: at(l, "list-delim").unwrap_or("%L").to_owned(),
                        point: at(l, "list-decimal").unwrap_or(".").to_owned(),
                    },
                );
            }
        }
        let whole = props(at(root, "props").unwrap_or(""));
        if let Some(v) = self.styles.get("Normal").cloned() {
            let look = self.look(&v, &self.book.base.clone());
            self.book.base = look;
        }
        if whole.get("dom-dir").is_some_and(|v| v == "rtl") {
            self.book.base.rtl = true;
        }
        self.book.marks = ["document-footnote-type", "document-endnote-type"].map(|k| match whole
            .get(k)
            .map_or("", String::as_str)
        {
            v if v.starts_with("upper-roman") => "upperRoman",
            v if v.starts_with("lower-roman") => "lowerRoman",
            v if v.starts_with("upper") => "upperLetter",
            v if v.starts_with("lower") => "lowerLetter",
            _ => "",
        });
        if let Some(v) = whole.get("default-tab-interval").and_then(|v| length(v)) {
            self.book.default_tab = v;
        }
        if let Some(p) = kids(root, "pagesize").next() {
            self.paper(p);
        }
        let sections: Vec<Node<'a, 'i>> = kids(root, "section").collect();
        let mut plain = Vec::new();
        for s in sections {
            match at(s, "type") {
                Some(t) if t.starts_with("header") || t.starts_with("footer") => {
                    if let Some(id) = at(s, "id") {
                        self.bands.insert(id, s);
                    }
                }
                Some(t) if t.starts_with("endnote") || t.starts_with("footnote") => {
                    if let Some(id) = at(s, "id") {
                        self.notes.insert(id, s);
                    }
                }
                _ => plain.push(s),
            }
        }
        self.outline(root);
        let mut out = String::new();
        let count = plain.len();
        let mut before: Option<Sheet> = None;
        for (i, s) in plain.into_iter().enumerate() {
            let sheet = self.section(s, before.as_ref());
            let room = Room {
                wide: sheet.columns.first().map_or(sheet.room(), |c| c.0),
                deep: 0,
            };
            let xml = self.blocks(s, room);
            out.push_str(&xml);
            if i + 1 == count {
                out.push_str(&sheet.xml());
            } else {
                out.push_str(&format!("<p><pPr>{}</pPr></p>", sheet.xml()));
            }
            before = Some(sheet);
        }
        out
    }

    fn paper(&mut self, p: Node<'a, 'i>) {
        let unit = at(p, "units").unwrap_or("in");
        let get = |k: &str| length(&format!("{}{unit}", at(p, k)?));
        if let (Some(w), Some(h)) = (get("width"), get("height"))
            && (36.0..=7200.0).contains(&w)
            && (36.0..=7200.0).contains(&h)
        {
            let wide = at(p, "orientation") == Some("landscape");
            // 横放的有两种写法：宽高换过来的，和没换的。
            (self.sheet.w, self.sheet.h) = if wide && w < h { (h, w) } else { (w, h) };
        }
    }

    fn section(&mut self, s: Node<'a, 'i>, before: Option<&Sheet>) -> Sheet {
        let p = props(at(s, "props").unwrap_or(""));
        let get = |k: &str| p.get(k).and_then(|v| length(v));
        let mut o = self.sheet.clone();
        for (i, k) in ["top", "left", "bottom", "right"].iter().enumerate() {
            o.margins[i] = get(&format!("page-margin-{k}")).unwrap_or(72.0).max(0.0);
        }
        o.head = get("page-margin-header").unwrap_or(0.0).max(0.0);
        o.foot = get("page-margin-footer").unwrap_or(0.0).max(0.0);
        let many: usize = p.get("columns").and_then(|v| v.parse().ok()).unwrap_or(1);
        if (2..=20).contains(&many) {
            let gap = get("column-gap").unwrap_or(18.0).max(0.0);
            let wide = (o.room() - gap * (many - 1) as f64) / many as f64;
            if wide > 9.0 {
                o.columns = vec![(wide, gap); many];
            }
        }
        o.rule = p.get("column-line").is_some_and(|v| v == "on");
        if p.get("section-restart").is_some_and(|v| v == "1") {
            o.start = p.get("section-restart-value").and_then(|v| v.parse().ok());
        }
        // 纸和边距都一样的，接着排在同一页上。
        if before.is_some_and(|b| (b.w, b.h, b.margins) == (o.w, o.h, o.margins)) {
            o.kind = "continuous";
        }
        for (which, name) in ["header", "footer"].iter().enumerate() {
            for (kind, tail) in [("default", ""), ("even", "-even"), ("first", "-first")] {
                let Some(b) = at(s, &format!("{name}{tail}")).and_then(|id| self.bands.get(id))
                else {
                    continue;
                };
                let b = *b;
                let path = self.book.band(which);
                self.book.part.clone_from(&path);
                let room = Room {
                    wide: o.room(),
                    deep: 1,
                };
                let xml = self.blocks(b, room);
                self.book.part.clear();
                o.refs += &self.book.hang(which, &path, kind, &xml);
                match kind {
                    "even" => self.book.even = true,
                    "first" => o.title = true,
                    _ => {}
                }
            }
        }
        o
    }

    /// 样式和它依据的样式，从远到近合起来。
    fn style(&self, name: &str) -> Props {
        let mut chain = Vec::new();
        let mut at = Some(name);
        while let Some(p) = at.and_then(|n| self.styles.get(n)) {
            chain.push(p);
            at = p.get("*").map(String::as_str);
            if chain.len() > 32 {
                break;
            }
        }
        let mut out = Props::new();
        for p in chain.iter().rev() {
            out.extend(p.iter().map(|(k, v)| (k.clone(), v.clone())));
        }
        out
    }

    fn look(&self, p: &Props, base: &Look) -> Look {
        let mut l = base.clone();
        for (k, v) in p {
            match k.as_str() {
                "font-family" => l.font.clone_from(v),
                "font-size" => {
                    if let Some(v) = length(v) {
                        l.size = v.clamp(1.0, 1638.0);
                    }
                }
                "font-weight" => l.bold = v == "bold" || v.parse::<f64>().is_ok_and(|n| n >= 600.0),
                "font-style" => l.italic = matches!(v.as_str(), "italic" | "oblique"),
                "font-variant" => l.small = v == "small-caps",
                "text-transform" => l.caps = v == "uppercase",
                "text-decoration" => {
                    let has = |w: &str| v.split_whitespace().any(|x| x == w);
                    l.under = u8::from(has("underline"));
                    l.over = has("overline");
                    l.strike = has("line-through");
                }
                "text-position" => {
                    l.rise = match v.as_str() {
                        "superscript" => 1,
                        "subscript" => -1,
                        _ => 0,
                    };
                }
                "color" => l.color = color(v),
                "bgcolor" => l.back = color(v),
                "display" => l.hidden = v == "none",
                "lang" => {
                    l.lang = if v == "-none-" {
                        String::new()
                    } else {
                        v.clone()
                    }
                }
                "dir-override" => l.rtl = v == "rtl",
                _ => {}
            }
        }
        l
    }

    fn layout(&self, p: &Props) -> Layout {
        let get = |k: &str| p.get(k).and_then(|v| length(v)).unwrap_or(0.0);
        let on = |k: &str| p.get(k).is_some_and(|v| v == "yes" || v == "1");
        let mut l = Layout {
            align: match p.get("text-align").map_or("", String::as_str) {
                "center" => "center",
                "right" => "right",
                "justify" => "both",
                _ => "left",
            },
            left: get("margin-left"),
            right: get("margin-right"),
            first: get("text-indent"),
            before: get("margin-top"),
            after: get("margin-bottom"),
            whole: on("keep-together"),
            next: on("keep-with-next"),
            rtl: match p.get("dom-dir") {
                Some(v) => v == "rtl",
                None => self.book.base.rtl,
            },
            edges: edges(p, None),
            back: back(p),
            ..Layout::default()
        };
        if l.rtl {
            // Word 的“左”是段落开头那边。
            l.align = match l.align {
                "left" => "right",
                "right" => "left",
                v => v,
            };
        }
        if let Some(v) = p.get("line-height") {
            l.line = match (v.parse::<f64>(), length(v)) {
                (Ok(k), _) if (0.1..=20.0).contains(&k) => {
                    if k == 1.0 {
                        Line::Plain
                    } else {
                        Line::Times(k)
                    }
                }
                (Err(_), Some(n)) if n > 0.0 => {
                    if v.ends_with('+') {
                        Line::Least(n)
                    } else {
                        Line::Exact(n)
                    }
                }
                _ => Line::Plain,
            };
        }
        for t in p.get("tabstops").map_or("", String::as_str).split(',') {
            let (place, kind) = t.split_once('/').unwrap_or((t, "L0"));
            let Some(at) = length(place) else { continue };
            let mut c = kind.chars();
            l.tabs.push(Tab {
                at,
                kind: match c.next() {
                    Some('C') => "center",
                    Some('R') => "right",
                    Some('D') => "decimal",
                    Some('B') => "bar",
                    _ => "left",
                },
                lead: match c.next() {
                    Some('1') => "dot",
                    Some('2') => "hyphen",
                    Some('3') => "underscore",
                    _ => "none",
                },
            });
        }
        l.tabs.sort_by(|a, b| a.at.total_cmp(&b.at));
        l
    }

    /// 先把标题都找出来，目录可能在它们前面。
    fn outline(&mut self, root: Node<'a, 'i>) {
        for p in root.descendants().filter(|n| n.tag_name().name() == "p") {
            if let Some(level) = level(at(p, "style").unwrap_or("")) {
                let text: String = p
                    .descendants()
                    .filter(Node::is_text)
                    .filter(|t| {
                        // 脚注里的字不是标题的字。
                        !t.ancestors()
                            .take_while(|a| *a != p)
                            .any(|a| matches!(a.tag_name().name(), "foot" | "endnote" | "ann"))
                    })
                    .filter_map(|t| t.text())
                    .collect();
                if !text.trim().is_empty() {
                    let name = format!("_Head{}", p.id().get());
                    self.heads.push((level, text.trim().to_owned(), name));
                }
            }
        }
    }

    /// 段落、表格、文本框、目录，一个接一个。
    fn blocks(&mut self, n: Node<'a, 'i>, room: Room) -> String {
        let mut out = String::new();
        if room.deep > DEEPEST {
            return out;
        }
        // 文本框、浮动的图挂在后面的一段上。
        let mut hung = String::new();
        for k in n.children().filter(Node::is_element) {
            match k.tag_name().name() {
                "p" => out += &self.para(k, room, &std::mem::take(&mut hung)),
                "table" => {
                    if !hung.is_empty() {
                        out += &format!("<p>{}</p>", std::mem::take(&mut hung));
                    }
                    out += &self.table(k, room);
                }
                "frame" => hung += &self.frame(k, room),
                "toc" => out += &self.toc(k),
                "section" => out += &self.blocks(k, room),
                _ => {}
            }
        }
        if !hung.is_empty() {
            out += &format!("<p>{hung}</p>");
        }
        out
    }

    fn para(&mut self, n: Node<'a, 'i>, room: Room, hung: &str) -> String {
        let style = at(n, "style").unwrap_or("Normal");
        let mut p = self.style(style);
        p.remove("*");
        p.extend(props(at(n, "props").unwrap_or("")));
        let mut layout = self.layout(&p);
        let base = self.look(&p, &self.book.base.clone());
        layout.level = level(style);
        let label = at(n, "listid")
            .filter(|id| *id != "0")
            .map(|id| self.label(id, &p));
        let mut runs = Runs::default();
        if !hung.is_empty() {
            runs.raw(hung);
        }
        if layout.level.is_some() {
            let mark = self.book.bookmark(&format!("_Head{}", n.id().get()));
            runs.raw(&mark);
        }
        self.inline(n, &base, label.as_deref(), &mut runs, room);
        let inner = runs.take();
        // 空段落的高矮要看它的字多大。
        let end = if inner.is_empty() {
            run(&base, "")
        } else {
            String::new()
        };
        format!("<p>{}{inner}{end}</p>", layout.xml())
    }

    /// 列表里的这一条是第几个、怎么写。
    fn label(&mut self, id: &str, p: &Props) -> String {
        let Some(l) = self.lists.get(id) else {
            return String::new();
        };
        if !(0..5).contains(&l.kind) {
            return bullet(l.kind).to_owned();
        }
        let above = self
            .labels
            .get(&l.parent)
            .map_or(String::new(), |c| c.above.clone());
        let start = p
            .get("start-value")
            .and_then(|v| v.parse().ok())
            .unwrap_or(l.start);
        let old = self.labels.get(id);
        // 上一级往下走了一条，这一级重新数。
        let n = match old {
            Some(c)
                if self.labels.get(&l.parent).is_none_or(|u| u.above == above) && c.n >= start =>
            {
                c.n + 1
            }
            _ => start,
        };
        let own = counted(l.kind, n);
        let full = if above.is_empty() {
            own
        } else {
            format!("{above}{}{own}", l.point)
        };
        let shown = l.delim.replace("%L", &full);
        // 这一级的变了，下面各级都从头来。
        let below: Vec<String> = self
            .lists
            .iter()
            .filter(|(_, v)| v.parent == id)
            .map(|(k, _)| (*k).to_owned())
            .collect();
        for k in below {
            self.labels.remove(&k);
        }
        self.labels.insert(id.to_owned(), Count { n, above: full });
        shown
    }

    /// 段落里的字、图、域。
    fn inline(
        &mut self,
        n: Node<'a, 'i>,
        look: &Look,
        label: Option<&str>,
        runs: &mut Runs,
        room: Room,
    ) {
        for k in n.children() {
            if k.is_text() {
                // 文件里的换行只是排版，不是空格。
                let s: String = (k.text().unwrap_or(""))
                    .chars()
                    .filter(|c| !matches!(c, '\n' | '\r'))
                    .collect();
                runs.text(look, &s);
                continue;
            }
            match k.tag_name().name() {
                "c" | "a" => {
                    let mut l = look.clone();
                    if let Some(s) = at(k, "style") {
                        l = self.look(&self.style(s), &l);
                    }
                    if let Some(p) = at(k, "props") {
                        l = self.look(&props(p), &l);
                    }
                    let to = (k.tag_name().name() == "a")
                        .then(|| at(k, "href"))
                        .flatten();
                    let mark = at(k, "revision").map(revised);
                    if to.is_none() && mark.is_none() {
                        self.inline(k, &l, label, runs, room);
                        continue;
                    }
                    let mut own = Runs::default();
                    self.inline(k, &l, label, &mut own, room);
                    let mut inner = own.take();
                    if let Some(to) = to {
                        inner = self.book.link(to, &inner);
                    }
                    if let Some((tag, id)) = mark.flatten() {
                        inner = format!("<{tag} id=\"{id}\" author=\"\">{inner}</{tag}>");
                        if tag == "del" {
                            inner = inner
                                .replace("<t space", "<delText space")
                                .replace("</t>", "</delText>");
                        }
                    }
                    runs.raw(&inner);
                }
                "br" => runs.text(look, "\n"),
                "pbr" => runs.text(look, "\u{0C}"),
                "cbr" => runs.text(look, "\u{0E}"),
                "field" | "f" => {
                    let mut l = look.clone();
                    if let Some(p) = at(k, "props") {
                        l = self.look(&props(p), &l);
                    }
                    self.field(k, &l, label, runs);
                }
                "image" | "i" => {
                    let s = self.image(k, room);
                    runs.raw(&s);
                }
                "bookmark" => {
                    if at(k, "type") != Some("end")
                        && let Some(name) = at(k, "name")
                    {
                        let s = self.book.bookmark(name);
                        runs.raw(&s);
                    }
                }
                name @ ("foot" | "endnote") => {
                    let s = self.note(usize::from(name == "endnote"), k, look, room);
                    runs.raw(&s);
                }
                "math" | "embed" => {
                    // 对象存着一张画好的样子。
                    match at(k, "dataid").and_then(|id| self.picture(&format!("snapshot-png-{id}")))
                    {
                        Some(b) => {
                            let p = props(at(k, "props").unwrap_or(""));
                            let s = self.placed(&b, &p, room, "");
                            runs.raw(&s);
                        }
                        None => {
                            let words = t!("［对象］");
                            runs.text(look, words);
                            self.book.parts.skipped += 1;
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn field(&mut self, k: Node<'a, 'i>, look: &Look, label: Option<&str>, runs: &mut Runs) {
        let kind = at(k, "type").unwrap_or("");
        let what = match kind {
            "list_label" => {
                runs.text(look, label.unwrap_or(""));
                return;
            }
            // 脚注的编号由排版的一方来写。
            "footnote_ref" | "endnote_ref" => {
                let (which, name) = if kind == "footnote_ref" {
                    (0, "footnote-id")
                } else {
                    (1, "endnote-id")
                };
                if let Some(n) = at(k, name).and_then(|id| self.notes.get(id)) {
                    let n = *n;
                    let room = Room {
                        wide: self.sheet.room(),
                        deep: 1,
                    };
                    let s = self.note(which, n, look, room);
                    runs.raw(&s);
                }
                return;
            }
            "footnote_anchor" | "endnote_anchor" => {
                let mut l = look.clone();
                l.rise = 1;
                let tag = if kind == "footnote_anchor" {
                    "<footnoteRef/>"
                } else {
                    "<endnoteRef/>"
                };
                runs.raw(&run(&l, tag));
                return;
            }
            "page_number" | "page_ref" => "PAGE",
            "page_count" => "NUMPAGES",
            _ => {
                // 日期、文件名、字数这些：存着的结果没有，只能写上是什么。
                let s: String = k.descendants().filter_map(|t| t.text()).collect();
                if s.trim().is_empty() {
                    self.book
                        .lack(t!("日期、文件名等自动更新的内容没有保存结果，未显示"));
                }
                runs.text(look, s.trim());
                return;
            }
        };
        runs.raw(&field(look, what, "1"));
    }

    fn note(&mut self, which: usize, n: Node<'a, 'i>, look: &Look, room: Room) -> String {
        if room.deep >= DEEPEST {
            return String::new();
        }
        let old = std::mem::replace(&mut self.book.part, Book::note_part(which).to_owned());
        let body = self.blocks(
            n,
            Room {
                wide: self.sheet.room(),
                deep: room.deep + 1,
            },
        );
        self.book.part = old;
        self.book.note(which, &body, look, None)
    }

    fn picture(&self, id: &str) -> Option<Vec<u8>> {
        let d = self.data.get(id)?;
        let text = d.text()?;
        if at(*d, "base64") == Some("no") {
            return Some(text.trim().as_bytes().to_vec());
        }
        let clean: Vec<u8> = text.bytes().filter(|c| !c.is_ascii_whitespace()).collect();
        base64::engine::general_purpose::STANDARD
            .decode(&clean)
            .ok()
            .filter(|b| !b.is_empty())
    }

    fn image(&mut self, k: Node<'a, 'i>, room: Room) -> String {
        let p = props(at(k, "props").unwrap_or(""));
        let alt = at(k, "alt").or(at(k, "title")).unwrap_or("");
        match at(k, "dataid").and_then(|id| self.picture(id)) {
            Some(b) => self.placed(&b, &p, room, alt),
            None => {
                self.book.parts.skipped += 1;
                String::new()
            }
        }
    }

    /// 和字排在一行里的图。
    fn placed(&mut self, b: &[u8], p: &Props, room: Room, alt: &str) -> String {
        let size = sized(b, p, room.wide);
        self.book.image(b, size, None, alt)
    }

    fn frame(&mut self, k: Node<'a, 'i>, room: Room) -> String {
        let p = props(at(k, "props").unwrap_or(""));
        let get = |k: &str| p.get(k).and_then(|v| length(v));
        let from = match p.get("position-to").map_or("", String::as_str) {
            "page-above-text" => ["page"; 2],
            "column-above-text" => ["column", "margin"],
            _ => ["column", "paragraph"],
        };
        let place = |axis: &str| {
            let first = match from[1] {
                "page" => "frame-page-",
                "margin" => "frame-col-",
                _ => "",
            };
            get(&format!("{first}{axis}"))
                .or_else(|| get(axis))
                .unwrap_or(0.0)
        };
        let spot = Spot {
            from,
            x: place("xpos"),
            y: place("ypos"),
            align: [""; 2],
            wrap: match p.get("wrap-mode").map_or("", String::as_str) {
                "above-text" => "none",
                "below-text" => "behind",
                "wrapped-to-left" => "left",
                "wrapped-to-right" => "right",
                "wrapped-topbot" => "topAndBottom",
                _ => "square",
            },
        };
        if let Some(b) = at(k, "strux-image-dataid").and_then(|id| self.picture(id)) {
            let mut q = p.clone();
            for (a, b) in [("frame-width", "width"), ("frame-height", "height")] {
                if let Some(v) = p.get(a) {
                    q.insert(b.to_owned(), v.clone());
                }
            }
            let size = sized(&b, &q, room.wide);
            return self
                .book
                .image(&b, size, Some(spot), at(k, "alt").unwrap_or(""));
        }
        let size = (
            get("frame-width").unwrap_or(144.0).clamp(9.0, 3000.0),
            get("frame-height").unwrap_or(72.0).clamp(9.0, 3000.0),
        );
        let body = self.blocks(
            k,
            Room {
                wide: size.0,
                deep: room.deep + 1,
            },
        );
        let line = Edge {
            kind: "single",
            width: 0.75,
            color: [0; 3],
        };
        let e = edges(&p, Some(&line));
        self.book
            .frame(&body, size, Some(spot), e[0].as_ref(), back(&p), 2.0)
    }

    fn toc(&mut self, k: Node<'a, 'i>) -> String {
        let p = props(at(k, "props").unwrap_or(""));
        let mut out = String::new();
        if p.get("toc-has-heading").is_none_or(|v| v != "0")
            && let Some(h) = p.get("toc-heading")
        {
            let look = Look {
                bold: true,
                size: 16.0,
                ..self.book.base.clone()
            };
            let mut r = Runs::default();
            r.text(&look, h);
            out = format!("<p>{}{}</p>", Layout::default().xml(), r.take());
        }
        for (level, text, name) in self.heads.clone() {
            let mut r = Runs::default();
            r.text(&self.book.base.clone(), &text);
            let inner = self.book.link(&format!("#{name}"), &r.take());
            let layout = Layout {
                left: f64::from(level - 1) * 18.0,
                ..Layout::default()
            };
            out += &format!("<p>{}{inner}</p>", layout.xml());
        }
        out
    }

    fn table(&mut self, k: Node<'a, 'i>, room: Room) -> String {
        struct One<'a, 'i> {
            n: Node<'a, 'i>,
            p: Props,
            /// 左、右、上、下在第几条线。
            at: [usize; 4],
        }
        let p = props(at(k, "props").unwrap_or(""));
        let mut cells: Vec<One<'a, 'i>> = Vec::new();
        for n in kids(k, "cell") {
            let q = props(at(n, "props").unwrap_or(""));
            let get = |k: &str| q.get(k).and_then(|v| v.parse::<usize>().ok());
            let (l, t) = (
                get("left-attach").unwrap_or(0),
                get("top-attach").unwrap_or(0),
            );
            let r = get("right-attach").unwrap_or(l + 1).max(l + 1);
            let b = get("bot-attach").unwrap_or(t + 1).max(t + 1);
            if r > 256 || b > 100_000 {
                self.book.parts.skipped += 1;
                continue;
            }
            cells.push(One {
                n,
                p: q,
                at: [l, r, t, b],
            });
        }
        let cols = cells.iter().map(|c| c.at[1]).max().unwrap_or(0);
        let rows = cells.iter().map(|c| c.at[3]).max().unwrap_or(0);
        if cols == 0 {
            return String::new();
        }
        let list = |key: &str| -> Vec<Option<f64>> {
            p.get(key)
                .map_or("", String::as_str)
                .split('/')
                .map(length)
                .collect()
        };
        let indent = p
            .get("table-column-leftpos")
            .and_then(|v| length(v))
            .unwrap_or(0.0);
        let mut widths: Vec<f64> = list("table-column-props")
            .into_iter()
            .map(|v| v.unwrap_or(0.0))
            .chain(std::iter::repeat(0.0))
            .take(cols)
            .collect();
        // 没写宽度的平分剩下的。
        let known: f64 = widths.iter().sum();
        let loose = widths.iter().filter(|w| **w <= 0.0).count();
        if loose > 0 {
            let each = ((room.wide - indent - known) / loose as f64).max(18.0);
            for w in widths.iter_mut().filter(|w| **w <= 0.0) {
                *w = each;
            }
        }
        let talls = list("table-row-heights");
        let line = Edge {
            kind: "single",
            width: 0.75,
            color: [0; 3],
        };
        cells.sort_by_key(|c| (c.at[2], c.at[0]));
        let mut out: Vec<Row> = (0..rows.min(cells.len() * 4 + 4))
            .map(|i| Row {
                tall: talls
                    .get(i)
                    .copied()
                    .flatten()
                    .filter(|v| *v > 0.0)
                    .map(|v| (v, false)),
                ..Row::default()
            })
            .collect();
        // 每一行里各格从第几列起，最后按列排好。
        let mut places: Vec<Vec<(usize, usize, Cell)>> = vec![Vec::new(); out.len()];
        for c in cells {
            let [l, r, t, b] = c.at;
            let mut q = p.clone();
            q.extend(c.p.iter().map(|(k, v)| (k.clone(), v.clone())));
            let wide: f64 = widths[l.min(cols)..r.min(cols)].iter().sum();
            let body = self.blocks(
                c.n,
                Room {
                    wide,
                    deep: room.deep + 1,
                },
            );
            let cell = Cell {
                body,
                cols: r - l,
                merge: u8::from(b > t + 1),
                edges: edges(&q, Some(&line)),
                back: back(&c.p).or_else(|| back(&p)),
                stand: match q.get("vert-align").and_then(|v| v.parse::<i32>().ok()) {
                    Some(50) => "center",
                    Some(100) => "bottom",
                    _ => "top",
                },
                upright: false,
            };
            for (i, row) in places.iter_mut().enumerate().take(b).skip(t) {
                let mut one = cell.clone();
                if i > t {
                    one.body = String::new();
                    one.merge = 2;
                }
                row.push((l, r, one));
            }
        }
        for (row, mut line) in out.iter_mut().zip(places) {
            line.sort_by_key(|c| c.0);
            let mut at = 0;
            for (l, r, c) in line {
                // 空着的格子补上，重叠的不要。
                if l < at {
                    continue;
                }
                if l > at {
                    row.cells.push(Cell {
                        cols: l - at,
                        ..Cell::default()
                    });
                }
                row.cells.push(c);
                at = r;
            }
        }
        table(&widths, &out, "", indent, [5.4; 2])
    }
}

/// 图有多大：写了的照写的，没写的按像素；不超出能用的宽度。
fn sized(b: &[u8], p: &Props, wide: f64) -> (f64, f64) {
    let get = |k: &str| p.get(k).and_then(|v| length(v)).filter(|v| *v > 0.5);
    let own = || {
        let r = crate::pixels::decode_rgba("picture", b)?;
        Some((f64::from(r.w) * 0.75, f64::from(r.h) * 0.75))
    };
    let (w, h) = match (get("width"), get("height")) {
        (Some(w), Some(h)) => (w, h),
        (w, h) => {
            let own = own().unwrap_or((72.0, 72.0));
            match (w, h) {
                (Some(w), _) => (w, w * own.1 / own.0.max(1.0)),
                (_, Some(h)) => (h * own.0 / own.1.max(1.0), h),
                _ => own,
            }
        }
    };
    let k = (wide.max(18.0) / w).min(1.0);
    (w * k, h * k)
}

/// 样式的名字说明是第几级标题。
fn level(style: &str) -> Option<u8> {
    let n = style
        .strip_prefix("Heading ")
        .or_else(|| style.strip_prefix("Numbered Heading "))
        .or_else(|| style.strip_prefix("Chapter Heading"))
        .map(|v| if v.is_empty() { "1" } else { v })?;
    n.trim().parse().ok().filter(|v| (1..=9).contains(v))
}

/// 修订：`+3` 或者 `3` 是加上的，`-4` 是删掉的，`!5{…}` 只改了样子。
fn revised(s: &str) -> Option<(&'static str, u32)> {
    let last = s.split(',').rfind(|p| !p.starts_with('!'))?;
    let (tag, n) = match last.strip_prefix('-') {
        Some(n) => ("del", n),
        None => ("ins", last.trim_start_matches('+')),
    };
    let n: String = n.chars().take_while(char::is_ascii_digit).collect();
    Some((tag, n.parse().ok()?))
}

#[cfg(test)]
mod tests;
