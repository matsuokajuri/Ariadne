//! Numbers 的表格写成 Excel 的零件：每张表格一页。

use std::collections::HashMap;
use std::fmt::Write;
use std::sync::Arc;

use super::super::link;
use super::super::old::{NS, Parts};
use super::super::xml::{Package, escape};
use super::model::*;
use super::write::{over_white, plain};

const BOOK: &str = "xl/workbook.xml";

#[derive(Default)]
struct Styles {
    known: HashMap<String, usize>,
    /// 同一份样式、同一种数字格式只算一次。
    seen: HashMap<(usize, Option<String>), usize>,
    fonts: String,
    fills: String,
    borders: String,
    codes: String,
    xfs: String,
}

pub fn convert(all: &[(String, Grid)], lacks: Vec<String>) -> Option<Package> {
    if all.is_empty() {
        return None;
    }
    let mut parts = Parts::default();
    parts.lacks = lacks;
    let mut st = Styles::default();
    parts.link("", "officeDocument", BOOK);
    st.xf(&Arc::new(CellStyle::default()), None);
    let mut sheets = String::new();
    for (i, (name, g)) in all.iter().enumerate() {
        let path = format!("xl/worksheets/sheet{i}.xml");
        let xml = sheet(g, i, &path, &mut st, &mut parts);
        parts.put(&path, xml);
        let id = parts.link(BOOK, "worksheet", &path);
        // 一页上有好几张表格的，把表格的名字也写上。
        let many = all.iter().filter(|o| o.0 == *name).count() > 1;
        let title = if name.is_empty() {
            g.name.clone()
        } else if many && !g.name.is_empty() {
            format!("{name} \u{2013} {}", g.name)
        } else {
            name.clone()
        };
        let _ = write!(
            sheets,
            "<sheet name=\"{}\" state=\"visible\" r:id=\"{id}\"/>",
            escape(&title)
        );
    }
    let looks = format!(
        "<styleSheet><numFmts>{}</numFmts><fonts>{}</fonts><fills>{}</fills><borders>{}</borders><cellXfs>{}</cellXfs></styleSheet>",
        st.codes, st.fonts, st.fills, st.borders, st.xfs
    );
    parts.put("xl/styles.xml", looks);
    parts.link(BOOK, "styles", "xl/styles.xml");
    parts.put(
        BOOK,
        format!("<workbook {NS}><sheets>{sheets}</sheets></workbook>"),
    );
    Some(parts.finish())
}

/// 第几列的字母，从 0 数起。
fn letters(mut c: u32) -> String {
    let mut v = Vec::new();
    loop {
        v.push(b'A' + (c % 26) as u8);
        if c < 26 {
            break;
        }
        c = c / 26 - 1;
    }
    v.iter().rev().map(|b| char::from(*b)).collect()
}

/// 字的样子：格子的样式里字体的标签叫 `name`，格子中间的一截叫 `rFont`。
fn face(l: &Look, tag: &str) -> String {
    let mut o = String::new();
    let (family, bold, italic) = l
        .font
        .as_deref()
        .map(super::model::face)
        .unwrap_or_default();
    let family = if family.is_empty() {
        "Helvetica Neue"
    } else {
        &family
    };
    let _ = write!(
        o,
        "<{tag} val=\"{}\"/><sz val=\"{}\"/>",
        escape(family),
        l.size.unwrap_or(10.0)
    );
    if l.bold.or(bold) == Some(true) || bold == Some(true) {
        o.push_str("<b/>");
    }
    if l.italic.or(italic) == Some(true) || italic == Some(true) {
        o.push_str("<i/>");
    }
    if l.strike.unwrap_or(0) > 0 {
        o.push_str("<strike/>");
    }
    match l.under.unwrap_or(0) {
        0 => {}
        2 => o.push_str("<u val=\"double\"/>"),
        _ => o.push_str("<u/>"),
    }
    if let Some(c) = l.ink {
        let _ = write!(o, "<color rgb=\"FF{}\"/>", over_white(c).hex());
    }
    match l.script {
        Some(1) => o.push_str("<vertAlign val=\"superscript\"/>"),
        Some(2) => o.push_str("<vertAlign val=\"subscript\"/>"),
        _ => {}
    }
    o
}

fn filled(f: Option<&Fill>) -> String {
    let inner = match f {
        Some(Fill::Ramp {
            round: false,
            angle,
            stops,
        }) => {
            let mut o = format!("<gradientFill degree=\"{}\">", angle.rem_euclid(360.0));
            for (at, c) in stops {
                let _ = write!(
                    o,
                    "<stop position=\"{at}\"><color rgb=\"FF{}\"/></stop>",
                    over_white(*c).hex()
                );
            }
            o + "</gradientFill>"
        }
        Some(f) if let Some(c) = plain(f).filter(|c| c.a > 0.0) => format!(
            "<patternFill patternType=\"solid\"><fgColor rgb=\"FF{}\"/></patternFill>",
            over_white(c).hex()
        ),
        _ => "<patternFill patternType=\"none\"/>".to_owned(),
    };
    format!("<fill>{inner}</fill>")
}

fn ruled(edges: &[Option<Edge>; 4]) -> String {
    let mut o = String::from("<border>");
    for (e, side) in edges.iter().zip(["left", "top", "right", "bottom"]) {
        let Some(e) = e else { continue };
        let kind = match (e.dash, e.wide) {
            (Dash::Dots, _) => "dotted",
            (Dash::Dashes, w) if w > 1.0 => "mediumDashed",
            (Dash::Dashes, _) => "dashed",
            (Dash::Solid, w) if w >= 2.0 => "thick",
            (Dash::Solid, w) if w > 1.0 => "medium",
            (Dash::Solid, w) if w >= 0.5 => "thin",
            (Dash::Solid, _) => "hair",
        };
        let _ = write!(
            o,
            "<{side} style=\"{kind}\"><color rgb=\"FF{}\"/></{side}>",
            over_white(e.ink).hex()
        );
    }
    o + "</border>"
}

fn placed(s: &CellStyle) -> String {
    let across = match s.form.way {
        Some(Way::Left) => " horizontal=\"left\"",
        Some(Way::Right) => " horizontal=\"right\"",
        Some(Way::Center) => " horizontal=\"center\"",
        Some(Way::Justify) => " horizontal=\"justify\"",
        _ => "",
    };
    let up = match s.up {
        Up::Top => "top",
        Up::Middle => "center",
        Up::Bottom => "bottom",
    };
    format!(
        "<alignment{across} vertical=\"{up}\" wrapText=\"{}\"/>",
        u8::from(s.wrap)
    )
}

impl Styles {
    fn xf(&mut self, s: &Arc<CellStyle>, code: Option<&str>) -> usize {
        let seen = (Arc::as_ptr(s) as usize, code.map(str::to_owned));
        if let Some(i) = self.seen.get(&seen) {
            return *i;
        }
        let font = format!("<font>{}</font>", face(&s.look, "name"));
        let (fill, border, looks) = (filled(s.fill.as_ref()), ruled(&s.edges), placed(s));
        let key = format!("{font}{fill}{border}{looks}{code:?}");
        let i = match self.known.get(&key) {
            Some(i) => *i,
            None => {
                let i = self.known.len();
                self.known.insert(key, i);
                self.fonts.push_str(&font);
                self.fills.push_str(&fill);
                self.borders.push_str(&border);
                let n = code.map_or(0, |_| 200 + i);
                if let Some(c) = code {
                    let _ = write!(
                        self.codes,
                        "<numFmt numFmtId=\"{n}\" formatCode=\"{}\"/>",
                        escape(c)
                    );
                }
                let _ = write!(
                    self.xfs,
                    "<xf numFmtId=\"{n}\" fontId=\"{i}\" fillId=\"{i}\" borderId=\"{i}\">{looks}</xf>"
                );
                i
            }
        };
        self.seen.insert(seen, i);
        i
    }
}

fn sheet(g: &Grid, number: usize, path: &str, st: &mut Styles, parts: &mut Parts) -> String {
    let mut cols = String::new();
    for (i, w) in g.columns.iter().enumerate() {
        let _ = write!(
            cols,
            "<col min=\"{0}\" max=\"{0}\" hidden=\"{1}\" points=\"{w}\"/>",
            i + 1,
            u8::from(*w <= 0.0)
        );
    }
    let mut data = String::new();
    let mut links = String::new();
    let mut notes = String::new();
    let mut cells = g.cells.iter().peekable();
    for (r, tall) in g.rows.iter().enumerate() {
        let _ = write!(
            data,
            "<row r=\"{}\" ht=\"{}\" hidden=\"{}\">",
            r + 1,
            tall.high,
            u8::from(tall.hidden)
        );
        while let Some((at, c)) = cells.next_if(|c| c.0.0 as usize <= r) {
            if at.0 as usize != r {
                continue;
            }
            let name = format!("{}{}", letters(at.1), r + 1);
            let usual = match c.value {
                Value::Date(_) => Some("yyyy-mm-dd"),
                Value::Span(_) => Some("[h]:mm:ss"),
                _ => None,
            };
            let xf = st.xf(&c.style, c.code.as_deref().or(usual));
            let (v, kind) = value(c);
            let _ = write!(data, "<c r=\"{name}\" s=\"{xf}\"{kind}>{v}</c>");
            if let Some(l) = c.story.as_ref().and_then(linked) {
                let to = match l.strip_prefix('#') {
                    Some(t) => format!("location=\"{}\"", escape(t)),
                    None => {
                        link::web(l).map_or(String::new(), |w| format!("web=\"{}\"", escape(&w)))
                    }
                };
                if !to.is_empty() {
                    let _ = write!(links, "<hyperlink ref=\"{name}\" {to}/>");
                }
            }
            if let Some(t) = &c.remark {
                let _ = write!(
                    notes,
                    "<comment ref=\"{name}\"><text><t>{}</t></text></comment>",
                    escape(t)
                );
            }
        }
        data.push_str("</row>");
    }
    let mut merges = String::new();
    for (r, c, h, w) in &g.spans {
        let _ = write!(
            merges,
            "<mergeCell ref=\"{}{}:{}{}\"/>",
            letters(*c),
            r + 1,
            letters(c + w - 1),
            r + h
        );
    }
    if !notes.is_empty() {
        let p = format!("xl/comments{number}.xml");
        let xml = format!("<comments><commentList>{notes}</commentList></comments>");
        parts.put(&p, xml);
        parts.link(path, "comments", &p);
    }
    let pane = match g.heads {
        (0, 0) => String::new(),
        (r, c) => format!("<pane state=\"frozen\" ySplit=\"{r}\" xSplit=\"{c}\"/>"),
    };
    format!(
        "<worksheet {NS}><sheetViews><sheetView showGridLines=\"0\">{pane}</sheetView></sheetViews><sheetFormatPr defaultColPoints=\"98\" defaultRowHeight=\"20\"/><cols>{cols}</cols>\
         <sheetData>{data}</sheetData><mergeCells>{merges}</mergeCells><hyperlinks>{links}</hyperlinks></worksheet>"
    )
}

/// 格子里的内容，和它的类型。
fn value(c: &Cell) -> (String, &'static str) {
    let text = |t: &str| (format!("<v>{}</v>", escape(t)), " t=\"str\"");
    match &c.value {
        Value::None => (String::new(), ""),
        Value::Number(v) | Value::Date(v) | Value::Span(v) => (format!("<v>{v}</v>"), ""),
        Value::Bool(b) => (format!("<v>{}</v>", u8::from(*b)), " t=\"b\""),
        Value::Error => text("\u{26A0}"),
        Value::Text(t) => match &c.story {
            Some(s) => (format!("<is>{}</is>", runs(s)), " t=\"inlineStr\""),
            None => text(t),
        },
    }
}

/// 一格里一截一截样子不同的字。
fn runs(s: &Story) -> String {
    let mut o = String::new();
    let mut put = |t: &str, l: &Look| {
        let _ = write!(
            o,
            "<r><rPr>{}</rPr><t xml:space=\"preserve\">{}</t></r>",
            face(l, "rFont"),
            escape(t)
        );
    };
    for (i, p) in s.iter().enumerate() {
        if i > 0 {
            put("\n", &p.look);
        }
        if let Some(l) = &p.label {
            put(&format!("{} ", l.text), &l.look);
        }
        for r in &p.runs {
            match r {
                Run::Text { text, look, .. } => put(text, look),
                Run::Line => put("\n", &p.look),
                _ => {}
            }
        }
    }
    o
}

/// 第一个链接。
fn linked(s: &Story) -> Option<&str> {
    s.iter().flat_map(|p| &p.runs).find_map(|r| match r {
        Run::Text { link, .. } => link.as_deref(),
        _ => None,
    })
}
