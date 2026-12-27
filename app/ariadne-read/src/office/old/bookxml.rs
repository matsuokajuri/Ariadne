//! “XML 电子表格 2003”：整本写在一个 XML 里，很多网站和软件把它叫 .xls 导出。换成新格式的零件。

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;

use super::super::format::days;
use super::super::grid::letters;
use super::super::xml::{El, Package, escape, number, parse, truth};
use super::{NS, Parts, literal};

const BOOK: &str = "xl/workbook.xml";
const SPACE: &str = "urn:schemas-microsoft-com:office:spreadsheet";
const COLS: usize = 16384;
const ROWS: usize = 1_048_576;
/// 一次建多少字节的树：几十兆的报表不整个装进内存。
const CHUNK: usize = 1 << 20;

/// 看开头：是 Excel 的一整本，不是别的 XML。
pub fn sniff(head: &str) -> bool {
    head.contains("Workbook") && head.contains(SPACE)
}

/// 攒着的格式：每种样式一份字体、填充、边框。
#[derive(Default)]
struct Styles {
    known: HashMap<String, El>,
    at: HashMap<String, usize>,
    fonts: String,
    fills: String,
    borders: String,
    codes: String,
    xfs: String,
    dxfs: String,
    diffs: usize,
}

fn color(v: Option<&str>) -> Option<String> {
    let v = v?.strip_prefix('#')?;
    (v.len() == 6 && v.bytes().all(|b| b.is_ascii_hexdigit())).then(|| v.to_uppercase())
}

/// 数字格式：有名字的几种照本机的写法。
fn code(name: &str) -> Result<u32, &str> {
    Ok(match name {
        "" | "General" | "General Number" => 0,
        "General Date" => 22,
        "Medium Date" => 15,
        "Short Date" => 14,
        "Long Time" => 19,
        "Medium Time" => 18,
        "Short Time" => 20,
        "Currency" => 8,
        "Fixed" => 2,
        "Standard" => 4,
        "Percent" => 10,
        "Scientific" => 11,
        "Long Date" => return Err("[$-F800]"),
        "Euro Currency" => return Err("[$€-2] #,##0.00_);[Red]([$€-2] #,##0.00)"),
        "Yes/No" => return Err("\"Yes\";\"Yes\";\"No\""),
        "True/False" => return Err("\"True\";\"True\";\"False\""),
        "On/Off" => return Err("\"On\";\"On\";\"Off\""),
        n => return Err(n),
    })
}

fn pattern(name: &str) -> &'static str {
    match name {
        "Solid" => "solid",
        "Gray75" => "darkGray",
        "Gray50" => "mediumGray",
        "Gray25" => "lightGray",
        "Gray125" => "gray125",
        "Gray0625" => "gray0625",
        "HorzStripe" => "darkHorizontal",
        "VertStripe" => "darkVertical",
        "ReverseDiagStripe" => "darkDown",
        "DiagStripe" => "darkUp",
        "DiagCross" => "darkGrid",
        "ThickDiagCross" => "darkTrellis",
        "ThinHorzStripe" => "lightHorizontal",
        "ThinVertStripe" => "lightVertical",
        "ThinReverseDiagStripe" => "lightDown",
        "ThinDiagStripe" => "lightUp",
        "ThinHorzCross" => "lightGrid",
        "ThinDiagCross" => "lightTrellis",
        _ => "none",
    }
}

fn edge(b: &El) -> Option<&'static str> {
    let heavy = b.num("Weight").unwrap_or(0.0);
    Some(match b.at("LineStyle")? {
        "Continuous" if heavy < 1.0 => "hair",
        "Continuous" if heavy < 2.0 => "thin",
        "Continuous" if heavy < 3.0 => "medium",
        "Continuous" => "thick",
        "Dash" if heavy < 2.0 => "dashed",
        "Dash" => "mediumDashed",
        "Dot" => "dotted",
        "DashDot" if heavy < 2.0 => "dashDot",
        "DashDot" => "mediumDashDot",
        "DashDotDot" if heavy < 2.0 => "dashDotDot",
        "DashDotDot" => "mediumDashDotDot",
        "SlantDashDot" => "slantDashDot",
        "Double" => "double",
        _ => return None,
    })
}

impl Styles {
    /// 这一项写在哪一级就整项用哪一级的；都没写的用默认样式的。
    fn part(&self, id: &str, name: &str) -> Option<&El> {
        let mut id = id;
        for _ in 0..20 {
            let s = self.known.get(id)?;
            if let Some(e) = s.kid(name) {
                return Some(e);
            }
            match s.at("Parent") {
                Some(p) => id = p,
                None if id == "Default" => return None,
                None => id = "Default",
            }
        }
        None
    }

    /// 样式的编号，第一次用到时写出来。
    fn xf(&mut self, id: &str) -> usize {
        if let Some(i) = self.at.get(id) {
            return *i;
        }
        let i = self.at.len();
        self.at.insert(id.to_owned(), i);
        // 没有这个样式的，当默认的。
        let id = if self.known.contains_key(id) {
            id
        } else {
            "Default"
        };

        let mut font = String::new();
        if let Some(f) = self.part(id, "Font") {
            font = face(f, "name");
            // 写了字体这一项，没提的名字和字号就是最早的默认值。
            if f.at("FontName").is_none() {
                font.push_str("<name val=\"Arial\"/>");
            }
            if f.at("Size").is_none() {
                font.push_str("<sz val=\"10\"/>");
            }
        }
        let fill = self.part(id, "Interior").map_or_else(String::new, |f| {
            let kind = pattern(f.at("Pattern").unwrap_or("None"));
            let (mut ink, mut back) = (color(f.at("PatternColor")), color(f.at("Color")));
            if kind == "solid" {
                ink = back.take();
            }
            let part = |name: &str, c: Option<String>| {
                c.map(|c| format!("<{name} rgb=\"FF{c}\"/>"))
                    .unwrap_or_default()
            };
            format!(
                "<patternFill patternType=\"{kind}\">{}{}</patternFill>",
                part("fgColor", ink),
                part("bgColor", back)
            )
        });
        let (mut lines, mut slant) = (String::new(), String::new());
        for b in self
            .part(id, "Borders")
            .iter()
            .flat_map(|b| b.all("Border"))
        {
            let Some(style) = edge(b) else { continue };
            let side = match b.at("Position") {
                Some("Left") => "left",
                Some("Top") => "top",
                Some("Right") => "right",
                Some("Bottom") => "bottom",
                Some("DiagonalLeft") => {
                    slant.push_str(" diagonalDown=\"1\"");
                    "diagonal"
                }
                Some("DiagonalRight") => {
                    slant.push_str(" diagonalUp=\"1\"");
                    "diagonal"
                }
                _ => continue,
            };
            let ink = color(b.at("Color")).unwrap_or_else(|| {
                // “背景”是窗口的底色。
                if b.at("Color") == Some("Background") {
                    "FFFFFF"
                } else {
                    "000000"
                }
                .into()
            });
            let _ = write!(
                lines,
                "<{side} style=\"{style}\"><color rgb=\"FF{ink}\"/></{side}>"
            );
        }
        let number = self
            .part(id, "NumberFormat")
            .and_then(|n| n.at("Format"))
            .unwrap_or("");
        let number = match code(number) {
            Ok(n) => n as usize,
            Err(c) => {
                let c = escape(c);
                let _ = write!(
                    self.codes,
                    "<numFmt numFmtId=\"{}\" formatCode=\"{c}\"/>",
                    200 + i
                );
                200 + i
            }
        };
        let own = self.part("Default", "Alignment");
        let middle = own.and_then(|a| a.at("Vertical")) == Some("Center");
        let a = self.part(id, "Alignment").cloned();
        let get = |k: &str| a.as_ref().and_then(|a| a.at(k));
        let across = match get("Horizontal") {
            Some("Left") => "left",
            Some("Center") => "center",
            Some("Right") => "right",
            Some("Fill") => "fill",
            Some("Justify") => "justify",
            Some("CenterAcrossSelection") => "centerContinuous",
            Some("Distributed" | "JustifyDistributed") => "distributed",
            _ => "general",
        };
        let down = match get("Vertical") {
            Some("Top") => "top",
            Some("Center") => "center",
            Some("Bottom") => "bottom",
            Some("Justify") => "justify",
            Some("Distributed" | "JustifyDistributed") => "distributed",
            _ if middle => "center",
            _ => "bottom",
        };
        let on = |k: &str| u8::from(get(k).is_some_and(truth));
        let turn = if on("VerticalText") == 1 {
            255.0
        } else {
            let t = get("Rotate").and_then(self::number).unwrap_or(0.0);
            if t < 0.0 { 90.0 - t } else { t }
        };
        let _ = write!(self.fonts, "<font>{font}</font>");
        let _ = write!(self.fills, "<fill>{fill}</fill>");
        let _ = write!(self.borders, "<border{slant}>{lines}</border>");
        let _ = write!(
            self.xfs,
            "<xf numFmtId=\"{number}\" fontId=\"{i}\" fillId=\"{i}\" borderId=\"{i}\"><alignment horizontal=\"{across}\" vertical=\"{down}\" \
             indent=\"{}\" textRotation=\"{turn}\" wrapText=\"{}\" shrinkToFit=\"{}\"/></xf>",
            get("Indent").and_then(self::number).unwrap_or(0.0),
            on("WrapText"),
            on("ShrinkToFit")
        );
        i
    }

    /// 条件满足时换上的样子，写成网页的样式。
    fn dxf(&mut self, css: &str) -> usize {
        let (mut font, mut fill, mut lines) = (String::new(), String::new(), String::new());
        let ink = |v: &str| {
            let c = color(Some(v)).or_else(|| {
                let [r, g, b, _] = super::super::draw::named(&v.to_ascii_lowercase())?.to_bytes();
                Some(super::hex([r, g, b]))
            })?;
            Some(format!("rgb=\"FF{c}\""))
        };
        for rule in css.split(';') {
            let Some((k, v)) = rule.split_once(':') else {
                continue;
            };
            let (k, v) = (k.trim().to_ascii_lowercase(), v.trim());
            match k.as_str() {
                "color" => {
                    if let Some(c) = ink(v) {
                        let _ = write!(font, "<color {c}/>");
                    }
                }
                "font-weight" => {
                    let bold = v == "bold" || number(v).is_some_and(|n| n >= 600.0);
                    let _ = write!(font, "<b val=\"{}\"/>", u8::from(bold));
                }
                "font-style" => {
                    let _ = write!(font, "<i val=\"{}\"/>", u8::from(v == "italic"));
                }
                "text-decoration" if v.contains("line-through") => font.push_str("<strike/>"),
                "text-decoration" if v.contains("underline") => font.push_str("<u/>"),
                "text-underline-style" if v != "none" => font.push_str("<u/>"),
                "background" | "background-color" => {
                    if let Some(c) = v.split_whitespace().find_map(ink) {
                        fill = format!(
                            "<fill><patternFill patternType=\"solid\"><fgColor {c}/><bgColor {c}/></patternFill></fill>"
                        );
                    }
                }
                "border" | "border-left" | "border-top" | "border-right" | "border-bottom" => {
                    let style = v
                        .split_whitespace()
                        .find_map(|w| {
                            Some(match w {
                                "solid" => "thin",
                                "dashed" => "dashed",
                                "dotted" => "dotted",
                                "hairline" => "hair",
                                "dot-dash" => "dashDot",
                                "dot-dot-dash" => "dashDotDot",
                                _ => return None,
                            })
                        })
                        .unwrap_or("none");
                    let c = v.split_whitespace().find_map(ink);
                    let c = c.unwrap_or_else(|| "auto=\"1\"".into());
                    for side in ["left", "top", "right", "bottom"] {
                        if k == "border" || k.ends_with(side) {
                            let _ =
                                write!(lines, "<{side} style=\"{style}\"><color {c}/></{side}>");
                        }
                    }
                }
                _ => {}
            }
        }
        let _ = write!(
            self.dxfs,
            "<dxf><font>{font}</font>{fill}<border>{lines}</border></dxf>"
        );
        self.diffs += 1;
        self.diffs - 1
    }
}

/// 字体：样式里的，或者一格之内某几个字的（属性名不一样）。
fn face(f: &El, name: &str) -> String {
    let mut o = String::new();
    if let Some(v) = f.at("FontName").or_else(|| f.at("Face")) {
        let _ = write!(o, "<{name} val=\"{}\"/>", escape(v));
    }
    if let Some(v) = f.num("Size") {
        let _ = write!(o, "<sz val=\"{v}\"/>");
    }
    if let Some(c) = color(f.at("Color")) {
        let _ = write!(o, "<color rgb=\"FF{c}\"/>");
    }
    for (from, to) in [("Bold", "b"), ("Italic", "i"), ("StrikeThrough", "strike")] {
        if f.flag(from) == Some(true) {
            let _ = write!(o, "<{to}/>");
        }
    }
    o.push_str(match f.at("Underline") {
        None | Some("None") => "",
        Some("Double") => "<u val=\"double\"/>",
        Some("SingleAccounting") => "<u val=\"singleAccounting\"/>",
        Some("DoubleAccounting") => "<u val=\"doubleAccounting\"/>",
        _ => "<u/>",
    });
    match f.at("VerticalAlign") {
        Some("Superscript") => o.push_str("<vertAlign val=\"superscript\"/>"),
        Some("Subscript") => o.push_str("<vertAlign val=\"subscript\"/>"),
        _ => {}
    }
    o
}

/// 一格里字体不一样的几段：里面写的是网页的标签。
fn runs(e: &El, look: &str, out: &mut String) {
    if !e.text.is_empty() {
        let _ = write!(
            out,
            "<r><rPr>{look}</rPr><t xml:space=\"preserve\">{}</t></r>",
            literal(&e.text)
        );
    }
    for k in &e.kids {
        let more = match &*k.name {
            "B" => "<b/>".into(),
            "I" => "<i/>".into(),
            "U" => "<u/>".into(),
            "S" => "<strike/>".into(),
            "Sup" => "<vertAlign val=\"superscript\"/>".into(),
            "Sub" => "<vertAlign val=\"subscript\"/>".into(),
            "Font" => face(k, "rFont"),
            _ => String::new(),
        };
        runs(k, &format!("{look}{more}"), out);
    }
}

/// `R1C1` 写法里的一个位置：行、列，各自是不是写死的。
#[derive(Clone, Copy, Debug, PartialEq)]
struct Spot {
    row: Option<(usize, bool)>,
    col: Option<(usize, bool)>,
}

/// 从 `s` 开头读一个位置，返回它和后面剩下的。
fn spot(s: &str, home: (usize, usize)) -> Option<(Spot, &str)> {
    let part = |s: &str, name: char, own: usize, most: usize| -> Option<((usize, bool), usize)> {
        let rest = s
            .strip_prefix(name)
            .or_else(|| s.strip_prefix(name.to_ascii_lowercase()))?;
        if let Some(r) = rest.strip_prefix('[') {
            let end = r.find(']')?;
            let n: i64 = r[..end].parse().ok()?;
            let at = (own as i64 + n).rem_euclid(most as i64) as usize;
            return Some(((at, false), end + 3));
        }
        let n = rest.bytes().take_while(u8::is_ascii_digit).count();
        if n == 0 {
            return Some(((own, false), 1));
        }
        let v: usize = rest[..n].parse().ok()?;
        (1..=most).contains(&v).then_some(((v - 1, true), n + 1))
    };
    let (mut at, mut spot) = (
        0,
        Spot {
            row: None,
            col: None,
        },
    );
    if let Some((r, n)) = part(s, 'R', home.0, ROWS) {
        spot.row = Some(r);
        at = n;
    }
    if let Some((c, n)) = part(&s[at..], 'C', home.1, COLS) {
        spot.col = Some(c);
        at += n;
    }
    let rest = &s[at..];
    // 后面还连着字的是名字或者函数，不是位置。
    let more =
        rest.starts_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | '(' | '\\'));
    (at > 0 && !more).then_some((spot, rest))
}

impl Spot {
    fn whole(&self) -> bool {
        self.row.is_none() || self.col.is_none()
    }
    fn name(&self) -> String {
        let sign = |f: bool| if f { "$" } else { "" };
        let c = self
            .col
            .map(|(c, f)| format!("{}{}", sign(f), letters(c as u32)));
        let r = self.row.map(|(r, f)| format!("{}{}", sign(f), r + 1));
        c.unwrap_or_default() + &r.unwrap_or_default()
    }
}

/// 公式里的 `R[-1]C` 换成 `A5` 的写法；`home` 是写着公式的那一格。
fn formula(f: &str, home: (usize, usize)) -> String {
    let f = f.strip_prefix('=').unwrap_or(f);
    let mut out = String::with_capacity(f.len());
    let mut rest = f;
    let mut before = ' ';
    while let Some(c) = rest.chars().next() {
        // 引号里的文字和表名照抄。
        if c == '"' || c == '\'' {
            let end = rest[1..].find(c).map_or(rest.len(), |i| i + 2);
            out.push_str(&rest[..end]);
            rest = &rest[end..];
            before = c;
            continue;
        }
        let edge = !(before.is_alphanumeric() || matches!(before, '_' | '.' | '\\' | '['));
        if edge && let Some((a, after)) = spot(rest, home) {
            let second = after.strip_prefix(':').and_then(|s| spot(s, home));
            match second.filter(|(b, _)| {
                (a.row.is_some(), a.col.is_some()) == (b.row.is_some(), b.col.is_some())
            }) {
                Some((b, after)) => {
                    let _ = write!(out, "{}:{}", a.name(), b.name());
                    rest = after;
                }
                None => {
                    out.push_str(&a.name());
                    if a.whole() {
                        let _ = write!(out, ":{}", a.name());
                    }
                    rest = after;
                }
            }
            before = '1';
            continue;
        }
        out.push(c);
        before = c;
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// `R1C19:R6C19,R3C20:R9C20` 这样的几片。
fn areas(s: &str) -> String {
    let all = formula(s, (0, 0)).replace('$', "");
    all.split(',')
        .map(|a| a.rsplit('!').next().unwrap_or(a).trim())
        .collect::<Vec<_>>()
        .join(" ")
}

/// `2023-03-24T13:05:06.000` 是第几天。
fn date(v: &str, old_mac: bool) -> Option<f64> {
    let (d, t) = v.trim().split_once('T').unwrap_or((v.trim(), ""));
    let mut p = d.splitn(3, '-').map(|n| n.parse::<i64>().ok());
    let (y, m, d) = (p.next()??, p.next()??, p.next()??);
    let mut n = days(y, u32::try_from(m).ok()?, u32::try_from(d).ok()?) + 25569;
    // Excel 以为 1900 年是闰年，在那之前的差一天。
    if n < 61 {
        n -= 1;
    }
    if old_mac {
        n -= 1462;
    }
    let mut unit = 86400.0;
    let mut time = 0.0;
    for v in t.trim_end_matches('Z').split(':') {
        unit /= if unit > 80000.0 { 24.0 } else { 60.0 };
        time += number(v).unwrap_or(0.0) * unit;
    }
    Some(n as f64 + time / 86400.0)
}

/// 一张表读到哪了。
#[derive(Default)]
struct Tab {
    row: usize,
    data: String,
    merges: String,
    notes: String,
    links: String,
    /// 每列默认的格子样式。
    cols: Vec<Option<String>>,
    /// 合并的格子盖住的，样子跟着左上角那格。
    over: BTreeMap<usize, Vec<(usize, usize)>>,
}

impl Tab {
    /// 把 `to` 行之前只被盖住、自己没有写的行补上。
    fn catch_up(&mut self, to: usize) {
        while let Some((&r, _)) = self.over.first_key_value() {
            if r >= to {
                break;
            }
            if let Some((r, cells)) = self.over.pop_first() {
                self.put(r, "", Vec::new(), cells);
            }
        }
    }

    fn put(
        &mut self,
        r: usize,
        looks: &str,
        mut cells: Vec<(usize, String)>,
        over: Vec<(usize, usize)>,
    ) {
        for (c, xf) in over {
            if !cells.iter().any(|x| x.0 == c) {
                cells.push((c, format!(" s=\"{xf}\"/>")));
            }
        }
        cells.sort_by_key(|c| c.0);
        let _ = write!(self.data, "<row r=\"{}\"{looks}>", r + 1);
        for (c, x) in cells {
            let _ = write!(self.data, "<c r=\"{}{}\"{x}", letters(c as u32), r + 1);
        }
        self.data.push_str("</row>");
    }

    fn row_of(&mut self, row: &El, st: &mut Styles, old_mac: bool) {
        if let Some(i) = row.num("Index") {
            self.row = self.row.max(i.max(1.0) as usize - 1);
        }
        let r = self.row;
        if r >= ROWS {
            return;
        }
        self.catch_up(r);
        let own = row.at("StyleID");
        let mut looks = String::new();
        if let Some(h) = row.num("Height") {
            let _ = write!(looks, " ht=\"{h}\"");
        }
        if row.flag("Hidden") == Some(true) {
            looks.push_str(" hidden=\"1\"");
        }
        if let Some(s) = own {
            let _ = write!(looks, " s=\"{}\" customFormat=\"1\"", st.xf(s));
        }
        let mut cells = Vec::new();
        let mut c = 0;
        for cell in row.all("Cell") {
            if let Some(i) = cell.num("Index") {
                c = i.max(1.0) as usize - 1;
            }
            if c >= COLS {
                break;
            }
            let style = cell
                .at("StyleID")
                .or(own)
                .or_else(|| self.cols.get(c).and_then(Option::as_deref));
            let xf = st.xf(style.unwrap_or("Default"));
            let name = format!("{}{}", letters(c as u32), r + 1);
            cells.push((c, format!(" s=\"{xf}\"{}", value(cell, (r, c), old_mac))));
            if let Some(n) = cell.kid("Comment") {
                let text = n.kid("Data").map(|d| d.words()).unwrap_or_default();
                let _ = write!(
                    self.notes,
                    "<comment ref=\"{name}\"><text><t>{}</t></text></comment>",
                    escape(&text)
                );
            }
            if let Some(to) = cell.at("HRef").filter(|t| !t.is_empty()) {
                let (kind, to) = match to.strip_prefix('#') {
                    Some(t) => ("location", t),
                    None => ("web", to),
                };
                let _ = write!(
                    self.links,
                    "<hyperlink ref=\"{name}\" {kind}=\"{}\"/>",
                    escape(to)
                );
            }
            let span = |k: &str| cell.num(k).unwrap_or(0.0).max(0.0) as usize;
            let (w, h) = (
                span("MergeAcross").min(COLS - 1 - c),
                span("MergeDown").min(ROWS - 1 - r),
            );
            if w + h > 0 {
                let _ = write!(
                    self.merges,
                    "<mergeCell ref=\"{name}:{}{}\"/>",
                    letters((c + w) as u32),
                    r + h + 1
                );
                if (w + 1) * (h + 1) <= 4096 {
                    cells.extend((1..=w).map(|k| (c + k, format!(" s=\"{xf}\"/>"))));
                    for k in 1..=h {
                        let row = self.over.entry(r + k).or_default();
                        row.extend((0..=w).map(|k| (c + k, xf)));
                    }
                }
            }
            c += w + 1;
        }
        let over = self.over.remove(&r).unwrap_or_default();
        if !cells.is_empty() || !looks.is_empty() || !over.is_empty() {
            self.put(r, &looks, cells, over);
        }
        // 一样的空行，后面还有几行。
        let more = row.num("Span").unwrap_or(0.0).max(0.0) as usize;
        if !looks.is_empty() {
            for k in 1..=more.min(ROWS - 1 - r).min(100_000) {
                let over = self.over.remove(&(r + k)).unwrap_or_default();
                self.put(r + k, &looks, Vec::new(), over);
            }
        }
        self.row = r.saturating_add(more).saturating_add(1);
    }
}

/// 一格的内容，接在 `<c r=… s=…` 后面。
fn value(cell: &El, at: (usize, usize), old_mac: bool) -> String {
    let f = cell.at("Formula").map(|f| {
        let text = escape(&formula(f, at));
        match cell.at("ArrayRange") {
            Some(a) => {
                let a = formula(a, at).replace('$', "");
                format!("<f t=\"array\" ref=\"{a}\">{text}</f>")
            }
            None => format!("<f>{text}</f>"),
        }
    });
    // 网页里的公式已经是 `A1` 的写法。
    let f = f.or_else(|| Some(format!("<f>{}</f>", escape(cell.at("Plain")?))));
    let f = f.unwrap_or_default();
    let Some(d) = cell.kid("Data") else {
        return if f.is_empty() {
            "/>".into()
        } else {
            format!(">{f}</c>")
        };
    };
    let text = d.words();
    match d.at("Type") {
        Some("Number") => format!(">{f}<v>{}</v></c>", escape(text.trim())),
        Some("Boolean") => format!(" t=\"b\">{f}<v>{}</v></c>", u8::from(truth(text.trim()))),
        Some("Error") => format!(" t=\"e\">{f}<v>{}</v></c>", escape(text.trim())),
        Some("DateTime") if let Some(v) = date(&text, old_mac) => {
            format!(">{f}<v>{v}</v></c>")
        }
        _ if d.kids.is_empty() || !f.is_empty() => {
            if text.is_empty() && f.is_empty() {
                "/>".into()
            } else {
                format!(" t=\"str\">{f}<v>{}</v></c>", literal(&text))
            }
        }
        _ => {
            let mut o = String::new();
            runs(d, "", &mut o);
            format!(" t=\"inlineStr\"><is>{o}</is></c>")
        }
    }
}

/// 冻结的行列、要不要网格线。
fn view(o: Option<&El>) -> String {
    let has = |k: &str| o.is_some_and(|o| o.kid(k).is_some());
    let n = |k: &str| {
        let v = o.and_then(|o| o.kid(k)).map(|v| v.words());
        v.and_then(|v| number(&v)).unwrap_or(0.0).max(0.0) as usize
    };
    let mut pane = String::new();
    let mut corner = String::new();
    if has("FreezePanes") {
        pane = format!(
            "<pane xSplit=\"{}\" ySplit=\"{}\" state=\"frozen\"/>",
            n("SplitVertical"),
            n("SplitHorizontal")
        );
        corner = format!(
            " topLeftCell=\"{}{}\"",
            letters(n("LeftColumnVisible").min(COLS - 1) as u32),
            n("TopRowVisible") + 1
        );
    }
    format!(
        "<sheetView showGridLines=\"{}\" showZeros=\"{}\"{corner}>{pane}</sheetView>",
        u8::from(!has("DoNotDisplayGridlines")),
        u8::from(!has("DoNotDisplayZeros"))
    )
}

fn rules(sheet: &El, st: &mut Styles) -> String {
    let mut out = String::new();
    let mut order = 0;
    for f in sheet.all("ConditionalFormatting") {
        let Some(area) = f.kid("Range").map(|r| areas(&r.words())) else {
            continue;
        };
        // 公式里的相对位置从这一片的左上角算起。
        let home = area
            .split(' ')
            .filter_map(super::super::grid::Area::parse)
            .map(|a| (a.r0 as usize, a.c0 as usize))
            .reduce(|a, b| (a.0.min(b.0), a.1.min(b.1)))
            .unwrap_or_default();
        let _ = write!(out, "<conditionalFormatting sqref=\"{area}\">");
        for c in f.all("Condition") {
            order += 1;
            let css = c.kid("Format").and_then(|f| f.at("Style")).unwrap_or("");
            let dxf = st.dxf(css);
            let test = match c.kid("Qualifier").map(|q| q.words()).as_deref() {
                Some("Between") => "between",
                Some("NotBetween") => "notBetween",
                Some("Equal") => "equal",
                Some("NotEqual") => "notEqual",
                Some("Greater") => "greaterThan",
                Some("Less") => "lessThan",
                Some("GreaterOrEqual") => "greaterThanOrEqual",
                Some("LessOrEqual") => "lessThanOrEqual",
                _ => "",
            };
            let kind = if test.is_empty() {
                "type=\"expression\"".to_owned()
            } else {
                format!("type=\"cellIs\" operator=\"{test}\"")
            };
            let _ = write!(
                out,
                "<cfRule {kind} dxfId=\"{dxf}\" priority=\"{order}\" stopIfTrue=\"1\">"
            );
            for v in ["Value1", "Value2"].iter().filter_map(|k| c.kid(k)) {
                let _ = write!(
                    out,
                    "<formula>{}</formula>",
                    escape(&formula(v.words().trim(), home))
                );
            }
            out.push_str("</cfRule>");
        }
        out.push_str("</conditionalFormatting>");
    }
    out
}

fn columns(table: &El, tab: &mut Tab, st: &mut Styles) -> String {
    let mut out = String::new();
    let all = table.at("StyleID").map(str::to_owned);
    let mut c = 0;
    for k in table.all("Column") {
        if let Some(i) = k.num("Index") {
            c = i.max(1.0) as usize - 1;
        }
        let last = (c + k.num("Span").unwrap_or(0.0).max(0.0) as usize).min(COLS - 1);
        if c > last {
            break;
        }
        let style = k.at("StyleID").map(str::to_owned).or_else(|| all.clone());
        let _ = write!(
            out,
            "<col min=\"{}\" max=\"{}\" hidden=\"{}\"",
            c + 1,
            last + 1,
            u8::from(k.flag("Hidden") == Some(true))
        );
        if let Some(w) = k.num("Width") {
            let _ = write!(out, " points=\"{w}\"");
        }
        if let Some(s) = &style {
            let _ = write!(out, " style=\"{}\"", st.xf(s));
        }
        out.push_str("/>");
        if style.is_some() {
            tab.cols.resize(tab.cols.len().max(last + 1), all.clone());
            tab.cols[c..=last].fill(style);
        }
        c = last + 1;
    }
    if let Some(s) = &all {
        if c < COLS {
            let _ = write!(
                out,
                "<col min=\"{}\" max=\"{COLS}\" style=\"{}\"/>",
                c + 1,
                st.xf(s)
            );
        }
        tab.cols.resize(COLS, all.clone());
    }
    out
}

/// 从 `from` 起找标签 `name`（不管前缀），`close` 找的是收尾的。返回标签从哪到哪。
fn tag(text: &str, from: usize, name: &str, close: bool) -> Option<(usize, usize)> {
    let mut at = from;
    loop {
        let i = at + text[at..].find(name)?;
        let head = text[..i].rfind('<')?;
        let prefix = &text[head + 1..i];
        let prefix = if close {
            prefix.strip_prefix('/')
        } else {
            Some(prefix)
        };
        let plain = prefix.is_some_and(|p| {
            p.is_empty() || p.ends_with(':') && !p.contains(|c: char| c.is_whitespace() || c == '/')
        });
        let end = i + name.len();
        if plain && text[end..].starts_with(|c: char| c == '>' || c == '/' || c.is_whitespace()) {
            return Some((head, end + text[end..].find('>')? + 1));
        }
        at = end;
    }
}

pub fn convert(text: &str) -> Option<Package> {
    // 根元素的开头：每一段单独建树，都要用它声明的前缀。
    let (_, open) = tag(text, 0, "Workbook", false)?;
    let root = text[text.find("<Workbook").or_else(|| text.find(":Workbook"))?..open].to_owned();
    let root = if root.starts_with('<') {
        root
    } else {
        text[text[..open].rfind('<')?..open].to_owned()
    };
    let name = root[1..]
        .split(|c: char| c.is_whitespace() || c == '>')
        .next()?
        .to_owned();
    let tree = |s: &str| parse(&format!("{root}{s}</{name}>"));

    // 格子单独一段段地读，剩下的建成一棵树。
    let mut shell = String::new();
    let mut tables: Vec<&str> = Vec::new();
    let mut at = open;
    while let Some((_, from)) = tag(text, at, "Table", false) {
        shell.push_str(&text[at..from]);
        at = from;
        if text[..from].ends_with("/>") {
            tables.push("");
            continue;
        }
        let (to, _) = tag(text, from, "Table", true)?;
        let body = &text[from..to];
        // 列写在最前面，留在树里。
        let cut = tag(body, 0, "Row", false).map_or(body.len(), |r| r.0);
        shell.push_str(&body[..cut]);
        tables.push(&body[cut..]);
        at = to;
    }
    let (end, _) = tag(text, at, "Workbook", true)?;
    shell.push_str(&text[at..end]);
    let book = tree(&shell)?;

    let mut parts = Parts::default();
    parts.link("", "officeDocument", BOOK);
    let mut st = Styles {
        known: book
            .kid("Styles")
            .iter()
            .flat_map(|s| s.all("Style"))
            .filter_map(|s| Some((s.at("ID")?.to_owned(), s.clone())))
            .collect(),
        ..Styles::default()
    };
    st.xf("Default");
    let old_mac = book
        .down("ExcelWorkbook/Date1904")
        .is_some_and(|d| d.words().trim() != "False");
    let mut sheets = String::new();
    let mut names = String::new();
    let mut name_them = |n: &El| {
        if let (Some(name), Some(to)) = (n.at("Name"), n.at("RefersTo")) {
            let _ = write!(
                names,
                "<definedName name=\"{}\">{}</definedName>",
                escape(name),
                escape(&formula(to, (0, 0)))
            );
        }
    };
    let list = |e: &El| -> Vec<El> {
        let n = e.kid("Names").cloned().unwrap_or_default();
        n.all("NamedRange").cloned().collect()
    };
    list(&book).iter().for_each(&mut name_them);
    let mut tables = tables.into_iter();
    for (i, s) in book.all("Worksheet").enumerate() {
        let path = format!("xl/worksheets/sheet{i}.xml");
        let mut tab = Tab::default();
        let (mut cols, mut format) = (String::new(), String::new());
        if let Some(t) = s.kid("Table") {
            cols = columns(t, &mut tab, &mut st);
            for (from, to) in [
                ("DefaultColumnWidth", "defaultColPoints"),
                ("DefaultRowHeight", "defaultRowHeight"),
            ] {
                if let Some(v) = t.num(from) {
                    let _ = write!(format, " {to}=\"{v}\"");
                }
            }
            let mut rest = tables.next().unwrap_or("");
            while !rest.is_empty() {
                let mut near = CHUNK.min(rest.len());
                while !rest.is_char_boundary(near) {
                    near += 1;
                }
                let cut = tag(rest, near, "Row", true).map_or(rest.len(), |r| r.1);
                for r in tree(&rest[..cut])?.all("Row") {
                    tab.row_of(r, &mut st, old_mac);
                }
                rest = &rest[cut..];
            }
            tab.catch_up(ROWS);
        }
        list(s).iter().for_each(&mut name_them);
        let options = s.kid("WorksheetOptions");
        let hidden = options
            .and_then(|o| o.kid("Visible"))
            .is_some_and(|v| v.words().contains("Hidden"));
        let rules = rules(s, &mut st);
        if !tab.notes.is_empty() {
            let p = format!("xl/comments{i}.xml");
            parts.put(
                &p,
                format!(
                    "<comments><commentList>{}</commentList></comments>",
                    tab.notes
                ),
            );
            parts.link(&path, "comments", &p);
        }
        parts.put(
            &path,
            format!(
                "<worksheet {NS}><sheetViews>{}</sheetViews><sheetFormatPr fit=\"1\"{format}/><cols>{cols}</cols>\
                 <sheetData>{}</sheetData><mergeCells>{}</mergeCells>{rules}<hyperlinks>{}</hyperlinks></worksheet>",
                view(options),
                tab.data,
                tab.merges,
                tab.links
            ),
        );
        let id = parts.link(BOOK, "worksheet", &path);
        let _ = write!(
            sheets,
            "<sheet name=\"{}\" state=\"{}\" r:id=\"{id}\"/>",
            escape(s.at("Name").unwrap_or("")),
            if hidden { "hidden" } else { "visible" }
        );
    }
    parts.put(
        "xl/styles.xml",
        format!(
            "<styleSheet><numFmts>{}</numFmts><fonts>{}</fonts><fills>{}</fills><borders>{}</borders><cellXfs>{}</cellXfs><dxfs>{}</dxfs></styleSheet>",
            st.codes, st.fonts, st.fills, st.borders, st.xfs, st.dxfs
        ),
    );
    parts.link(BOOK, "styles", "xl/styles.xml");
    parts.put(
        BOOK,
        format!(
            "<workbook {NS}><workbookPr date1904=\"{}\"/><sheets>{sheets}</sheets><definedNames>{names}</definedNames></workbook>",
            u8::from(old_mac)
        ),
    );
    Some(parts.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formulas_from_r1c1() {
        let f = |s: &str| formula(s, (5, 2));
        assert_eq!(f("=R[-1]C+1"), "C5+1");
        assert_eq!(f("=SUM(C1,R2,R[1])"), "SUM($A:$A,$2:$2,7:7)");
        assert_eq!(
            f("=SUM(R1C1:R[2]C[3],C[1]:C[2],A!RC)"),
            "SUM($A$1:F8,D:E,A!C6)"
        );
        assert_eq!(f("=COUNTA(C,R)&\"RC\""), "COUNTA(C:C,6:6)&\"RC\"");
        assert_eq!(
            f("='R C'!R2C1:R2C1*Rate+RC10x"),
            "'R C'!$A$2:$A$2*Rate+RC10x"
        );
        assert_eq!(f("=ROUND(RC[-1],2)+COS(R1C1)"), "ROUND(B6,2)+COS($A$1)");
        assert_eq!(areas("R1C19:R6C19,R3C20:R9C20"), "S1:S6 T3:T9");
    }

    #[test]
    fn dates() {
        assert_eq!(date("2023-03-24T12:00:00.000", false), Some(45009.5));
        assert_eq!(date("1899-12-31T06:00:00.000", false), Some(0.25));
        assert_eq!(date("1904-01-02T00:00:00.000", true), Some(1.0));
    }

    #[test]
    fn a_small_book() {
        let x = r#"<?xml version="1.0"?><?mso-application progid="Excel.Sheet"?>
<ss:Workbook xmlns:ss="urn:schemas-microsoft-com:office:spreadsheet">
<ss:Styles><ss:Style ss:ID="Default"><ss:Font ss:Size="12"/></ss:Style><ss:Style ss:ID="b"><ss:Font ss:Bold="1"/></ss:Style></ss:Styles>
<ss:Worksheet ss:Name="甲"><ss:Table><ss:Column ss:Width="99"/>
<ss:Row ss:Index="2"><ss:Cell ss:MergeAcross="1" ss:MergeDown="1" ss:StyleID="b"><ss:Data ss:Type="String">a &amp; b</ss:Data></ss:Cell><ss:Cell><ss:Data ss:Type="Number">5</ss:Data></ss:Cell></ss:Row>
</ss:Table></ss:Worksheet><ss:Worksheet ss:Name="乙"/></ss:Workbook>"#;
        assert!(sniff(x));
        let p = convert(x).unwrap();
        let s = p.text("xl/worksheets/sheet0.xml").unwrap();
        assert!(s.contains(r#"<c r="A2" s="1" t="str"><v>a &amp; b</v></c><c r="B2" s="1"/><c r="C2" s="0"><v>5</v></c>"#), "{s}");
        assert!(
            s.contains(r#"<row r="3"><c r="A3" s="1"/><c r="B3" s="1"/></row>"#),
            "{s}"
        );
        assert!(s.contains(r#"<mergeCell ref="A2:B3"/>"#));
        assert!(p.has("xl/worksheets/sheet1.xml"));
        assert!(
            p.text("xl/styles.xml")
                .unwrap()
                .contains("<b/><name val=\"Arial\"/><sz val=\"10\"/>")
        );
    }
}
