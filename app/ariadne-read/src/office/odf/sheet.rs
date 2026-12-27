//! 电子表格：换成 Excel 的零件。

use std::collections::HashMap;
use std::fmt::Write;

use super::super::format::days;
use super::super::grid::letters;
use super::super::link;
use super::super::old::NS;
use super::super::places;
use super::super::xml::{El, Package, escape, number};
use super::{BODY, Face, MASTER, Maker, Odf, Props, Sink, Walk, border, emu, formula, ink, length};

const BOOK: &str = "xl/workbook.xml";
/// 最多到第几列、第几行。
const COLS: usize = 16384;
const ROWS: usize = 1_048_576;
/// 重复出来的格子，一张表最多写出多少字节。几十个字节就能写出“这一格重复一万遍、
/// 这一行重复一百万遍”。
const MOST: usize = 160 << 20;

/// 攒着的格式：每种格子样式一份字体、填充、边框。
#[derive(Default)]
struct Styles {
    known: HashMap<String, usize>,
    fonts: String,
    fills: String,
    borders: String,
    codes: String,
    xfs: String,
    dxfs: String,
    dxf: HashMap<String, usize>,
    /// 哪些样式带条件。
    mapped: HashMap<String, bool>,
}

struct Anchored {
    e: El,
    /// 贴着哪一格；`None` 是整张表上的位置。
    at: Option<(usize, usize)>,
}

/// 一张表读到哪了。
#[derive(Default)]
struct Tab {
    data: String,
    merges: String,
    notes: String,
    links: String,
    art: Vec<Anchored>,
    /// 每列默认的格子样式。
    cols: Vec<String>,
    /// 样式里带条件的，用在了哪些格子上。
    mapped: HashMap<String, Vec<String>>,
    /// 合并单元格盖住的格子，样子跟着左上角那格。
    over: HashMap<(usize, usize), String>,
    /// 数据验证用在哪些格子上。
    valid: std::collections::BTreeMap<String, Vec<String>>,
    /// 筛掉的行，头尾是第几行。
    sieve: Option<(usize, usize)>,
    /// 重复出来的格子写了多少字节。
    copied: usize,
}

impl Maker<'_> {
    pub fn workbook(mut self) -> Option<Package> {
        self.parts.link("", "officeDocument", BOOK);
        let mut st = Styles::default();
        self.xf(&mut st, "Default");
        let body = self.o.body.clone();
        let mut sheets = String::new();
        let mut names = String::new();
        for (i, t) in body.all("table").enumerate() {
            let name = t.at("name").unwrap_or("").to_owned();
            let path = format!("xl/worksheets/sheet{i}.xml");
            let x = self.tab(t, &name, &path, i, &mut st);
            self.parts.put(&path, x);
            let id = self.parts.link(BOOK, "worksheet", &path);
            let p = Props::of(
                &self
                    .o
                    .chain(BODY, "table", t.at("style-name").unwrap_or("")),
                "table-properties",
            );
            let state = if p.at("display") == Some("false") {
                "hidden"
            } else {
                "visible"
            };
            let _ = write!(
                sheets,
                "<sheet name=\"{}\" state=\"{state}\" r:id=\"{id}\"/>",
                escape(&name)
            );
        }
        for n in body.kid("named-expressions").iter().flat_map(|n| &n.kids) {
            let f = n
                .at("cell-range-address")
                .map(formula::reference)
                .or_else(|| n.at("expression").map(formula::convert));
            if let (Some(name), Some(f)) = (n.at("name"), f) {
                let _ = write!(
                    names,
                    "<definedName name=\"{}\">{}</definedName>",
                    escape(name),
                    escape(&f)
                );
            }
        }
        self.parts.put(
            "xl/styles.xml",
            format!(
                "<styleSheet><numFmts>{}</numFmts><fonts>{}</fonts><fills>{}</fills><borders>{}</borders><cellXfs>{}</cellXfs><dxfs>{}</dxfs></styleSheet>",
                st.codes, st.fonts, st.fills, st.borders, st.xfs, st.dxfs
            ),
        );
        self.parts.link(BOOK, "styles", "xl/styles.xml");
        self.parts.put(BOOK, format!("<workbook {NS}><workbookPr/><sheets>{sheets}</sheets><definedNames>{names}</definedNames></workbook>"));
        Some(self.parts.finish())
    }

    fn cell_chain(&self, name: &str) -> Vec<El> {
        let mut v = self.o.chain(BODY, "table-cell", name);
        if v.is_empty() {
            v = self.o.chain(BODY, "table-cell", "Default");
        }
        v.extend(self.o.defaults("table-cell"));
        v
    }

    /// 样式的编号，第一次见到时写出来。
    fn xf(&self, st: &mut Styles, name: &str) -> usize {
        if let Some(i) = st.known.get(name) {
            return *i;
        }
        let i = st.known.len();
        st.known.insert(name.to_owned(), i);
        let chain = self.cell_chain(name);
        let (t, c, p) = (
            Props::of(&chain, "text-properties"),
            Props::of(&chain, "table-cell-properties"),
            Props::of(&chain, "paragraph-properties"),
        );
        let _ = write!(
            st.fonts,
            "<font>{}</font>",
            font(&self.o.face(&t, false, 10.0), "name")
        );
        st.fills.push_str("<fill>");
        match c.at("background-color").and_then(ink) {
            Some(c) => {
                let _ = write!(
                    st.fills,
                    "<patternFill patternType=\"solid\"><fgColor rgb=\"FF{c}\"/></patternFill>"
                );
            }
            None => st.fills.push_str("<patternFill patternType=\"none\"/>"),
        }
        st.fills.push_str("</fill>");
        let _ = write!(
            st.borders,
            "<border diagonalUp=\"{}\" diagonalDown=\"{}\">{}</border>",
            u8::from(c.at("diagonal-bl-tr").and_then(border).is_some()),
            u8::from(c.at("diagonal-tl-br").and_then(border).is_some()),
            edges(&c)
        );
        let code = chain
            .iter()
            .find_map(|s| s.at("data-style-name"))
            .map(|n| code(self.o, BODY, n, 0))
            .unwrap_or_default();
        let id = if code.is_empty() || code == "General" {
            0
        } else {
            let _ = write!(
                st.codes,
                "<numFmt numFmtId=\"{}\" formatCode=\"{}\"/>",
                200 + i,
                escape(&code)
            );
            200 + i
        };
        let across = match p
            .at("text-align")
            .filter(|_| c.at("text-align-source") != Some("value-type"))
        {
            _ if c.at("repeat-content") == Some("true") => "fill",
            Some("start" | "left") => "left",
            Some("center") => "center",
            Some("end" | "right") => "right",
            Some("justify") if p.at("text-justify") == Some("distribute") => "distributed",
            Some("justify") => "justify",
            _ => "general",
        };
        let down = match c.at("vertical-align") {
            Some("justify") if c.at("vertical-justify") == Some("distribute") => "distributed",
            Some("justify") => "justify",
            Some("top") => "top",
            Some("middle") => "center",
            _ => "bottom",
        };
        // 一级缩进是 10 点。
        let pad = p.side("margin", "left").and_then(length).unwrap_or(0.0);
        let turn = if c.at("direction") == Some("ttb") {
            255.0
        } else {
            let a = c
                .at("rotation-angle")
                .and_then(|a| number(a.trim_end_matches("deg")))
                .unwrap_or(0.0)
                .rem_euclid(360.0);
            if a > 180.0 { 90.0 + (360.0 - a) } else { a }
        };
        let _ = write!(
            st.xfs,
            "<xf numFmtId=\"{id}\" fontId=\"{i}\" fillId=\"{i}\" borderId=\"{i}\"><alignment horizontal=\"{across}\" vertical=\"{down}\" padPoints=\"{pad}\" \
             textRotation=\"{turn}\" wrapText=\"{}\" shrinkToFit=\"{}\"/></xf>",
            u8::from(c.at("wrap-option") == Some("wrap")),
            u8::from(c.at("shrink-to-fit") == Some("true"))
        );
        i
    }

    /// 条件满足时换上的样子。
    fn dxf(&self, st: &mut Styles, name: &str) -> usize {
        if let Some(i) = st.dxf.get(name) {
            return *i;
        }
        let i = st.dxf.len();
        st.dxf.insert(name.to_owned(), i);
        // 只算这个样式自己写的，默认样式里的不算改动。
        let mut chain = self.o.chain(BODY, "table-cell", name);
        if chain.is_empty() {
            // LibreOffice 在条件格式里写的是样式的显示名。
            let shown = self
                .o
                .common
                .get("table-cell")
                .and_then(|t| t.values().find(|s| s.at("display-name") == Some(name)));
            chain = shown
                .and_then(|s| s.at("name"))
                .map(|n| self.o.chain(BODY, "table-cell", n))
                .unwrap_or_default();
        }
        chain.retain(|s| s.at("name") != Some("Default"));
        let (t, c) = (
            Props::of(&chain, "text-properties"),
            Props::of(&chain, "table-cell-properties"),
        );
        let mut o = String::from("<dxf><font>");
        let f = self.o.face(&t, false, 10.0);
        if t.at("font-weight").is_some() {
            let _ = write!(o, "<b val=\"{}\"/>", u8::from(f.bold));
        }
        if t.at("font-style").is_some() {
            let _ = write!(o, "<i val=\"{}\"/>", u8::from(f.italic));
        }
        if f.strike {
            o.push_str("<strike/>");
        }
        if f.under.is_some() {
            o.push_str("<u/>");
        }
        if let Some(c) = &f.color {
            let _ = write!(o, "<color rgb=\"FF{c}\"/>");
        }
        o.push_str("</font>");
        if let Some(c) = c.at("background-color").and_then(ink) {
            let _ = write!(
                o,
                "<fill><patternFill patternType=\"solid\"><fgColor rgb=\"FF{c}\"/><bgColor rgb=\"FF{c}\"/></patternFill></fill>"
            );
        }
        let code = chain
            .iter()
            .find_map(|s| s.at("data-style-name"))
            .map(|n| match code(self.o, MASTER, n, 0) {
                c if c.is_empty() => code(self.o, BODY, n, 0),
                c => c,
            })
            .filter(|c| !c.is_empty());
        if let Some(c) = code {
            let _ = write!(o, "<numFmt formatCode=\"{}\"/>", escape(&c));
        }
        let _ = write!(o, "<border>{}</border></dxf>", edges(&c));
        st.dxfs.push_str(&o);
        i
    }

    fn tab(&mut self, t: &El, name: &str, path: &str, index: usize, st: &mut Styles) -> String {
        let mut tab = Tab::default();
        let mut cols = String::new();
        let standard = self
            .o
            .defaults("table-column")
            .and_then(|d| {
                d.kid("table-column-properties")?
                    .at("column-width")
                    .and_then(length)
            })
            .unwrap_or(64.0);
        self.columns(t, false, &mut cols, &mut tab, st);
        let mut row = 0;
        self.rows(t, false, &mut row, &mut tab, st);
        for s in t.all("shapes").flat_map(|s| &s.kids) {
            tab.art.push(Anchored {
                e: s.clone(),
                at: None,
            });
        }

        let mut order = 0;
        let mut rules = String::new();
        for f in t
            .kid("conditional-formats")
            .iter()
            .flat_map(|c| c.all("conditional-format"))
        {
            let Some(area) = f.at("target-range-address") else {
                continue;
            };
            let area: Vec<String> = apart(area)
                .into_iter()
                .map(|a| {
                    formula::reference(a)
                        .rsplit('!')
                        .next()
                        .unwrap_or("")
                        .to_owned()
                })
                .collect();
            let _ = write!(
                rules,
                "<conditionalFormatting sqref=\"{}\">",
                area.join(" ")
            );
            for k in &f.kids {
                order += 1;
                let dxf = self.dxf(st, k.at("apply-style-name").unwrap_or(""));
                rules.push_str(&homed(rule(k, order, dxf).unwrap_or_default(), k));
            }
            rules.push_str("</conditionalFormatting>");
        }
        let mapped = std::mem::take(&mut tab.mapped);
        for (style, areas) in mapped {
            let chain = self.o.chain(BODY, "table-cell", &style);
            let _ = write!(
                rules,
                "<conditionalFormatting sqref=\"{}\">",
                areas.join(" ")
            );
            for m in chain.iter().flat_map(|s| s.all("map")) {
                order += 1;
                let dxf = self.dxf(st, m.at("apply-style-name").unwrap_or(""));
                let x = condition(m.at("condition").unwrap_or(""), order, dxf).unwrap_or_default();
                rules.push_str(&homed(x, m));
            }
            rules.push_str("</conditionalFormatting>");
        }

        let mut sparks = String::new();
        for g in t
            .kid("sparkline-groups")
            .iter()
            .flat_map(|g| g.all("sparkline-group"))
        {
            let kind = g.at("type").unwrap_or("line");
            let _ = write!(
                sparks,
                "<sparklineGroup type=\"{}\" displayEmptyCellsAs=\"{}\"",
                escape(kind),
                escape(g.at("display-empty-cells-as").unwrap_or("zero"))
            );
            for (from, to) in [
                ("negative", "negative"),
                ("markers", "markers"),
                ("high", "high"),
                ("low", "low"),
                ("first", "first"),
                ("last", "last"),
                ("display-x-axis", "displayXAxis"),
                ("right-to-left", "rightToLeft"),
            ] {
                if g.at(from) == Some("true") {
                    let _ = write!(sparks, " {to}=\"1\"");
                }
            }
            for (from, to) in [
                ("min-axis-type", "minAxisType"),
                ("max-axis-type", "maxAxisType"),
            ] {
                if let Some(v) = g.at(from) {
                    let _ = write!(sparks, " {to}=\"{}\"", escape(v));
                }
            }
            if let Some(w) = g.at("line-width").and_then(length) {
                let _ = write!(sparks, " lineWeight=\"{w}\"");
            }
            for (from, to) in [("manual-min", "manualMin"), ("manual-max", "manualMax")] {
                if let Some(v) = g.num(from) {
                    let _ = write!(sparks, " {to}=\"{v}\"");
                }
            }
            sparks.push('>');
            for (from, to) in [
                ("color-series", "colorSeries"),
                ("color-negative", "colorNegative"),
                ("color-axis", "colorAxis"),
                ("color-markers", "colorMarkers"),
                ("color-first", "colorFirst"),
                ("color-last", "colorLast"),
                ("color-high", "colorHigh"),
                ("color-low", "colorLow"),
            ] {
                if let Some(c) = g.at(from).and_then(ink) {
                    let _ = write!(sparks, "<{to} rgb=\"FF{c}\"/>");
                }
            }
            sparks.push_str("<sparklines>");
            for k in g.kid("sparklines").iter().flat_map(|k| k.all("sparkline")) {
                if let (Some(at), Some(from)) = (k.at("cell-address"), k.at("data-range")) {
                    let at = formula::reference(at);
                    let _ = write!(
                        sparks,
                        "<sparkline><f>{}</f><sqref>{}</sqref></sparkline>",
                        escape(&formula::reference(from)),
                        escape(at.rsplit('!').next().unwrap_or(""))
                    );
                }
            }
            sparks.push_str("</sparklines></sparklineGroup>");
        }
        if !sparks.is_empty() {
            sparks = format!("<extLst><ext>{sparks}</ext></extLst>");
        }
        let drawing = self.art(std::mem::take(&mut tab.art), path, index);
        if !tab.notes.is_empty() {
            let p = format!("xl/comments{index}.xml");
            self.parts.put(
                &p,
                format!(
                    "<comments><commentList>{}</commentList></comments>",
                    tab.notes
                ),
            );
            self.parts.link(path, "comments", &p);
        }
        let own = self
            .o
            .chain(BODY, "table", t.at("style-name").unwrap_or(""));
        let own = Props::of(&own, "table-properties");
        let tint = own.at("tab-color").and_then(ink);
        let tint = tint.map_or_else(String::new, |c| {
            format!("<sheetPr><tabColor rgb=\"FF{c}\"/></sheetPr>")
        });
        let sieve = tab.sieve.map_or_else(String::new, |(a, b)| {
            format!(
                "<autoFilter ref=\"A{}:A{b}\"><filterColumn/></autoFilter>",
                a.max(1)
            )
        });
        let hints = self.hints(&tab);
        let turned = own.at("writing-mode").is_some_and(|m| m.starts_with("rl"));
        let view = self.view(name, turned);
        format!(
            "<worksheet {NS}>{tint}<sheetViews>{view}</sheetViews><sheetFormatPr defaultColPoints=\"{standard}\" defaultRowHeight=\"12.8\"/><cols>{cols}</cols>\
             <sheetData>{}</sheetData>{sieve}<mergeCells>{}</mergeCells>{rules}{hints}<hyperlinks>{}</hyperlinks>{drawing}{sparks}</worksheet>",
            tab.data, tab.merges, tab.links
        )
    }

    /// 选中格子时给的提示：数据验证里写着的。
    fn hints(&self, tab: &Tab) -> String {
        let mut out = String::new();
        let list = self.o.body.all("content-validations");
        for v in list.flat_map(|l| l.all("content-validation")) {
            let Some(at) = v.at("name").and_then(|n| tab.valid.get(n)) else {
                continue;
            };
            let Some(h) = v
                .kid("help-message")
                .filter(|h| h.at("display") == Some("true"))
            else {
                continue;
            };
            let said: Vec<String> = h.all("p").map(|p| p.words()).collect();
            let _ = write!(
                out,
                "<dataValidation showInputMessage=\"1\" promptTitle=\"{}\" prompt=\"{}\" sqref=\"{}\"/>",
                escape(h.at("title").unwrap_or("")),
                escape(&said.join("\n")),
                at.join(" ")
            );
        }
        if !out.is_empty() {
            out = format!("<dataValidations>{out}</dataValidations>");
        }
        out
    }

    /// 冻结的行列、要不要网格线：存在设置里。
    fn view(&self, name: &str, turned: bool) -> String {
        let mut v = Vec::new();
        self.o.settings.find_all("config-item-map-named", &mut v);
        let tables = v.into_iter().find(|m| m.at("name") == Some("Tables"));
        let own = tables.and_then(|t| {
            t.all("config-item-map-entry")
                .find(|e| e.at("name") == Some(name))
        });
        let get = |n: &str| {
            own.and_then(|e| e.all("config-item").find(|i| i.at("name") == Some(n)))
                .map(|i| i.words())
        };
        let n = |k: &str| get(k).and_then(|v| number(&v)).unwrap_or(0.0);
        let grid = get("ShowGrid")
            .or_else(|| self.o.setting("ShowGrid"))
            .as_deref()
            != Some("false");
        let zeros = get("ShowZeroValues")
            .or_else(|| self.o.setting("ShowZeroValues"))
            .as_deref()
            != Some("false");
        let split = |mode: &str, at: &str| if n(mode) == 2.0 { n(at) } else { 0.0 };
        let (x, y) = (
            split("HorizontalSplitMode", "HorizontalSplitPosition"),
            split("VerticalSplitMode", "VerticalSplitPosition"),
        );
        let pane = if x + y > 0.0 {
            format!("<pane xSplit=\"{x}\" ySplit=\"{y}\" state=\"frozen\"/>")
        } else {
            String::new()
        };
        format!(
            "<sheetView breaks=\"1\" showGridLines=\"{}\" showZeros=\"{}\" rightToLeft=\"{}\">{pane}</sheetView>",
            u8::from(grid),
            u8::from(zeros),
            u8::from(turned)
        )
    }

    fn columns(&self, t: &El, hidden: bool, out: &mut String, tab: &mut Tab, st: &mut Styles) {
        for k in &t.kids {
            match &*k.name {
                "table-column" => {
                    let from = tab.cols.len();
                    let n = (k.num("number-columns-repeated").unwrap_or(1.0).max(1.0) as usize)
                        .min(COLS - from.min(COLS));
                    if n == 0 {
                        return;
                    }
                    let p = Props::of(
                        &self
                            .o
                            .chain(BODY, "table-column", k.at("style-name").unwrap_or("")),
                        "table-column-properties",
                    );
                    let style = k
                        .at("default-cell-style-name")
                        .unwrap_or("Default")
                        .to_owned();
                    let xf = self.xf(st, &style);
                    let hidden = hidden || k.at("visibility").is_some_and(|v| v != "visible");
                    let _ = write!(
                        out,
                        "<col min=\"{}\" max=\"{}\" hidden=\"{}\"",
                        from + 1,
                        from + n,
                        u8::from(hidden)
                    );
                    if xf != 0 {
                        let _ = write!(out, " style=\"{xf}\"");
                    }
                    if let Some(w) = p.len("column-width") {
                        let _ = write!(out, " points=\"{w:.3}\"");
                    }
                    out.push_str("/>");
                    tab.cols.extend(std::iter::repeat_n(style, n));
                }
                "table-column-group" => {
                    self.columns(k, hidden || k.at("display") == Some("false"), out, tab, st)
                }
                "table-columns" | "table-header-columns" => self.columns(k, hidden, out, tab, st),
                _ => {}
            }
        }
    }

    fn rows(&mut self, t: &El, hidden: bool, at: &mut usize, tab: &mut Tab, st: &mut Styles) {
        for k in &t.kids {
            match &*k.name {
                "table-row" => {
                    let row = k.num("n").and_then(|n| self.o.row(n as usize));
                    let row = row.as_ref().unwrap_or(k);
                    self.row_out(row, hidden, at, tab, st);
                }
                "table-row-group" => {
                    self.rows(k, hidden || k.at("display") == Some("false"), at, tab, st)
                }
                "table-rows" | "table-header-rows" => self.rows(k, hidden, at, tab, st),
                _ => {}
            }
        }
    }

    fn row_out(&mut self, row: &El, hidden: bool, at: &mut usize, tab: &mut Tab, st: &mut Styles) {
        let from = *at;
        let times = row.num("number-rows-repeated").unwrap_or(1.0).max(1.0) as usize;
        *at = from.saturating_add(times).min(ROWS);
        if from >= ROWS {
            return;
        }
        let p = Props::of(
            &self
                .o
                .chain(BODY, "table-row", row.at("style-name").unwrap_or("")),
            "table-row-properties",
        );
        let default = row.at("default-cell-style-name");
        // 内容写成两截：行号不同，别的都一样，重复的行照抄。
        let mut cells: Vec<(usize, String)> = Vec::new();
        let mut c: usize = 0;
        let mut any = false;
        for cell in row
            .kids
            .iter()
            .filter(|k| k.is("table-cell") || k.is("covered-table-cell"))
        {
            let n = cell.num("number-columns-repeated").unwrap_or(1.0).max(1.0) as usize;
            let own = cell.at("style-name").or(default);
            let full = cell.kids.iter().any(|k| !k.is("annotation"))
                || cell.at("value-type").is_some()
                || cell.at("formula").is_some();
            any |= full;
            // 后面一大片空格子：有样式的留一点，没样式的不写。
            let covered = cell.is("covered-table-cell") && !tab.over.is_empty();
            let shown = if full || covered {
                n.min(COLS)
            } else if own.is_some_and(|s| s != "Default") {
                n.min(256)
            } else {
                0
            };
            let (v, kind) = if full {
                self.value(cell)
            } else {
                (String::new(), "")
            };
            if c >= COLS {
                break;
            }
            for i in 0..shown {
                if i > 0 {
                    tab.copied += v.len() + 32;
                }
                if c + i >= COLS || tab.copied > MOST {
                    break;
                }
                let over = if covered {
                    tab.over.remove(&(from, c + i))
                } else {
                    None
                };
                if covered && over.is_none() && own.is_none() && !full {
                    continue;
                }
                let style = over
                    .as_deref()
                    .or(own)
                    .or_else(|| tab.cols.get(c + i).map(String::as_str))
                    .unwrap_or("Default")
                    .to_owned();
                let s = self.xf(st, &style);
                let t = if kind.is_empty() {
                    String::new()
                } else {
                    format!(" t=\"{kind}\"")
                };
                cells.push((c + i, format!(" s=\"{s}\"{t}>{v}</c>")));
                let maps = st.mapped.get(&style).copied().unwrap_or_else(|| {
                    let any = self
                        .o
                        .chain(BODY, "table-cell", &style)
                        .iter()
                        .any(|s| s.kid("map").is_some());
                    st.mapped.insert(style.clone(), any);
                    any
                });
                if maps {
                    let list = tab.mapped.entry(style).or_default();
                    if list.len() < 20_000 {
                        let l = letters((c + i) as u32);
                        list.push(format!(
                            "{l}{}:{l}{}",
                            from + 1,
                            from.saturating_add(times).min(ROWS)
                        ));
                    }
                }
            }
            let span = |n: &str| cell.num(n).unwrap_or(1.0).clamp(1.0, ROWS as f64) as usize;
            let (w, h) = (span("number-columns-spanned"), span("number-rows-spanned"));
            if w > 1 || h > 1 {
                if let Some(own) = own.filter(|_| w * h <= 4096) {
                    tab.over.extend(
                        (0..h)
                            .flat_map(|r| (0..w).map(move |k| (r, k)))
                            .skip(1)
                            .map(|(r, k)| ((from + r, c + k), own.to_owned())),
                    );
                }
                let _ = write!(
                    tab.merges,
                    "<mergeCell ref=\"{}{}:{}{}\"/>",
                    letters(c as u32),
                    from + 1,
                    letters((c + w - 1).min(COLS - 1) as u32),
                    from + h
                );
            }
            if let Some(n) = cell.kid("annotation") {
                let said: Vec<String> = n
                    .kids
                    .iter()
                    .filter(|k| k.is("p") || k.is("list"))
                    .map(|e| e.words())
                    .collect();
                let who = n.kid("creator").map(|e| e.words()).unwrap_or_default();
                let who = if who.trim().is_empty() {
                    String::new()
                } else {
                    ariadne_lang::pair(who.trim(), "")
                };
                let _ = write!(
                    tab.notes,
                    "<comment ref=\"{}{}\"><text><t>{}</t></text></comment>",
                    letters(c as u32),
                    from + 1,
                    escape(&format!("{who}{}", said.join("\n")))
                );
            }
            if let Some(v) = cell.at("content-validation-name") {
                let list = tab.valid.entry(v.to_owned()).or_default();
                if list.len() < 10_000 {
                    list.push(format!(
                        "{}{}:{}{}",
                        letters(c as u32),
                        from + 1,
                        letters((c + n - 1).min(COLS - 1) as u32),
                        from.saturating_add(times).min(ROWS)
                    ));
                }
            }
            let mut a = Vec::new();
            for p in cell.all("p") {
                p.find_all("a", &mut a);
            }
            if let Some(to) = a.iter().find_map(|a| link::odf(a.at("href")?)) {
                let to = match to.strip_prefix('#') {
                    Some(at) => format!("location=\"{}\"", link::quote(at)),
                    None => format!("web=\"{}\"", link::quote(&to)),
                };
                let _ = write!(
                    tab.links,
                    "<hyperlink ref=\"{}{}:{}{}\" {to}/>",
                    letters(c as u32),
                    from + 1,
                    letters((c + n - 1).min(COLS - 1) as u32),
                    from.saturating_add(times)
                );
            }
            for k in cell
                .kids
                .iter()
                .filter(|k| k.is("frame") || k.is("g") || super::draw::is_shape(&k.name))
            {
                tab.art.push(Anchored {
                    e: k.clone(),
                    at: Some((from, c)),
                });
            }
            c = c.saturating_add(n).min(COLS);
        }
        let hidden = hidden || row.at("visibility").is_some_and(|v| v != "visible");
        if row.at("visibility") == Some("filter") {
            let (a, _) = tab.sieve.unwrap_or((from, from));
            tab.sieve = Some((a, *at));
        }
        let mut attrs = String::new();
        if let Some(h) = p.len("row-height") {
            let _ = write!(attrs, " ht=\"{h:.3}\"");
        }
        if hidden {
            attrs.push_str(" hidden=\"1\"");
        }
        // 表格末尾常有“重复一百万次的空行”。
        let most = if any {
            times
        } else if cells.is_empty() {
            times.min(if hidden { 100_000 } else { 1000 })
        } else {
            times.min(200)
        };
        let size: usize = cells.iter().map(|c| c.1.len() + 16).sum();
        for r in from..from.saturating_add(most).min(ROWS) {
            if r > from {
                tab.copied += size;
            }
            if tab.copied > MOST {
                break;
            }
            let _ = write!(tab.data, "<row r=\"{}\"{attrs}>", r + 1);
            for (c, x) in &cells {
                let _ = write!(tab.data, "<c r=\"{}{}\"{x}", letters(*c as u32), r + 1);
            }
            tab.data.push_str("</row>");
        }
    }

    /// 格子里的值，和它的类型。
    fn value(&self, e: &El) -> (String, &'static str) {
        let v = |s: String| format!("<v>{s}</v>");
        let kind = e.at("value-type").unwrap_or("");
        let words = || -> String {
            e.kids
                .iter()
                .filter(|k| k.is("p"))
                .map(|p| p.words())
                .collect::<Vec<_>>()
                .join("\n")
        };
        match kind {
            "float" | "percentage" | "currency" => {
                if let Some(n) = e.num("value") {
                    // 出错的公式，值写的是零，字写的是错误。
                    let t = words();
                    if t.starts_with('#') && t.ends_with(['!', '?', 'A']) || t.starts_with("Err:") {
                        return (v(escape(&t)), "e");
                    }
                    return (v(n.to_string()), "");
                }
            }
            "date" => {
                if let Some(n) = e.at("date-value").and_then(date) {
                    return (v(n.to_string()), "");
                }
            }
            "time" => {
                if let Some(n) = e.at("time-value").and_then(time) {
                    return (v(n.to_string()), "");
                }
            }
            "boolean" => {
                return (
                    v(u8::from(e.at("boolean-value") == Some("true")).to_string()),
                    "b",
                );
            }
            _ => {}
        }
        let mut s = Rich {
            o: self.o,
            plain: String::new(),
            xml: String::new(),
            styled: false,
        };
        for (i, p) in e.kids.iter().filter(|k| k.is("p")).enumerate() {
            let mut w = Walk {
                blank: true,
                raw: true,
                ..Walk::default()
            };
            if i > 0 {
                s.text(&w, "\n");
            }
            self.o.inline(BODY, p, &mut w, &mut s);
        }
        if s.plain.is_empty() {
            let own = e.at("string-value").unwrap_or("");
            if own.is_empty() {
                let f = e
                    .at("formula")
                    .filter(|_| kind.is_empty())
                    .map(|f| format!("<f>{}</f>", escape(&formula::convert(f))));
                return (f.unwrap_or_default(), "");
            }
            s.plain = own.to_owned();
        }
        if s.styled {
            (format!("<is>{}</is>", s.xml), "inlineStr")
        } else {
            (v(escape(&s.plain)), "str")
        }
    }

    fn art(&mut self, list: Vec<Anchored>, path: &str, index: usize) -> String {
        if list.is_empty() {
            return String::new();
        }
        let part = format!("xl/drawings/drawing{index}.xml");
        let old = std::mem::replace(&mut self.part, part.clone());
        let mut out = String::new();
        for a in list {
            let Some(d) = self.shape(&a.e, (0.0, 0.0)) else {
                continue;
            };
            let s = d.spot;
            let ext = format!("<ext cx=\"{}\" cy=\"{}\"/>", emu(s.w), emu(s.h));
            let _ = match a.at {
                Some((r, c)) => write!(
                    out,
                    "<oneCellAnchor loose=\"1\"><from><col>{c}</col><colOff>{}</colOff><row>{r}</row><rowOff>{}</rowOff></from>{ext}{}</oneCellAnchor>",
                    emu(s.x),
                    emu(s.y),
                    d.xml
                ),
                None => write!(
                    out,
                    "<absoluteAnchor><pos x=\"{}\" y=\"{}\"/>{ext}{}</absoluteAnchor>",
                    emu(s.x),
                    emu(s.y),
                    d.xml
                ),
            };
        }
        self.part = old;
        if out.is_empty() {
            return String::new();
        }
        self.parts.put(&part, format!("<wsDr {NS}>{out}</wsDr>"));
        format!(
            "<drawing r:id=\"{}\"/>",
            self.parts.link(path, "drawing", &part)
        )
    }
}

/// Excel 的字体写法。`name` 在格式里是 `name`，在格子的文字里是 `rFont`。
fn font(f: &Face, name: &str) -> String {
    let pick = if f.latin.is_empty() { &f.ea } else { &f.latin };
    let mut o = format!("<{name} val=\"{}\"/><sz val=\"{}\"/>", escape(pick), f.size);
    for (on, tag) in [
        (f.bold, "<b/>"),
        (f.italic, "<i/>"),
        (f.strike, "<strike/>"),
        (
            f.under.is_some(),
            match &f.under {
                Some((k, _)) if k == "double" => "<u val=\"double\"/>",
                _ => "<u/>",
            },
        ),
    ] {
        if on {
            o.push_str(tag);
        }
    }
    if f.up != 0.0 {
        let _ = write!(
            o,
            "<vertAlign val=\"{}\"/>",
            if f.up > 0.0 {
                "superscript"
            } else {
                "subscript"
            }
        );
    }
    if let Some(c) = &f.color {
        let _ = write!(o, "<color rgb=\"FF{c}\"/>");
    }
    o
}

fn edges(c: &Props) -> String {
    let mut o = String::new();
    let mut one = |n: &str, s: Option<&str>| {
        if let Some((w, kind, color)) = s.and_then(border) {
            let kind = match (kind, w) {
                ("double" | "double-thin", _) => "double",
                ("dotted", _) => "dotted",
                ("dashed" | "fine-dashed", w) if w < 1.2 => "dashed",
                ("dashed" | "fine-dashed", _) => "mediumDashed",
                ("dash-dot", _) => "dashDot",
                ("dash-dot-dot", _) => "dashDotDot",
                (_, w) if w < 0.3 => "hair",
                (_, w) if w < 1.2 => "thin",
                (_, w) if w < 2.0 => "medium",
                _ => "thick",
            };
            let _ = write!(o, "<{n} style=\"{kind}\"><color rgb=\"FF{color}\"/></{n}>");
        }
    };
    for n in ["left", "right", "top", "bottom"] {
        one(n, c.side("border", n));
    }
    one(
        "diagonal",
        c.at("diagonal-bl-tr")
            .filter(|s| border(s).is_some())
            .or_else(|| c.at("diagonal-tl-br")),
    );
    o
}

/// `2024-01-05T10:30:00` → Excel 的天数。
fn date(s: &str) -> Option<f64> {
    let (d, t) = s.split_once('T').unwrap_or((s, ""));
    let neg = d.starts_with('-');
    let mut p = d
        .trim_start_matches('-')
        .splitn(3, '-')
        .map(|v| v.parse::<i64>().ok());
    let (y, m, d) = (p.next()??, p.next()??, p.next()??);
    let day = days(
        if neg { -y } else { y },
        u32::try_from(m).ok()?,
        u32::try_from(d).ok()?,
    ) + 25569;
    let mut sec = 0.0;
    for (v, k) in t.trim_end_matches('Z').split(':').zip([3600.0, 60.0, 1.0]) {
        sec += number(v).unwrap_or(0.0) * k;
    }
    Some(day as f64 + sec / 86400.0)
}

/// `PT10H30M15S` → 一天的几分之几。
fn time(s: &str) -> Option<f64> {
    let neg = s.starts_with('-');
    let s = s.trim_start_matches('-').strip_prefix('P')?;
    let (mut sum, mut n) = (0.0, String::new());
    let mut late = false;
    for c in s.chars() {
        match c {
            'T' => late = true,
            '0'..='9' | '.' | ',' => n.push(if c == ',' { '.' } else { c }),
            c => {
                let v = number(&n).unwrap_or(0.0);
                n.clear();
                sum += v * match (c, late) {
                    ('D', _) => 86400.0,
                    ('H', _) => 3600.0,
                    ('M', true) => 60.0,
                    ('S', _) => 1.0,
                    _ => 0.0,
                };
            }
        }
    }
    Some(if neg { -sum } else { sum } / 86400.0)
}

/// 空格隔开的几片区域；`'表 一'.A1` 引号里的空格不算。
fn apart(s: &str) -> Vec<&str> {
    let mut quoted = false;
    s.split(|c: char| {
        quoted ^= c == '\'';
        !quoted && c.is_whitespace()
    })
    .filter(|p| !p.is_empty())
    .collect()
}

/// 数字格式换成 Excel 的写法。
pub fn code(o: &Odf, scope: usize, name: &str, depth: usize) -> String {
    let Some(s) = o
        .style(scope, "data", name)
        .or_else(|| o.style(MASTER, "data", name))
    else {
        return String::new();
    };
    let mut out = String::new();
    if let Some(c) = s.kid("text-properties").and_then(|t| t.at("color")) {
        let c = match c.to_ascii_lowercase().as_str() {
            "#ff0000" => "Red",
            "#0000ff" => "Blue",
            "#00ff00" => "Green",
            "#ffff00" => "Yellow",
            "#00ffff" => "Cyan",
            "#ff00ff" => "Magenta",
            "#ffffff" => "White",
            _ => "",
        };
        if !c.is_empty() {
            let _ = write!(out, "[{c}]");
        }
    }
    // 中文大写之类的数字：头一个数怎么写，就是哪一种。
    match s
        .at("transliteration-format")
        .and_then(|t| t.chars().next())
    {
        Some('一') => out.push_str("[DBNum1]"),
        Some('壱' | '壹') => out.push_str("[DBNum2]"),
        Some('１') => out.push_str("[DBNum3]"),
        _ => {}
    }
    out.push_str(&place(s));
    let long = |k: &El| k.at("style") == Some("long");
    // 年号纪年、民国纪年的年。
    let eras = |k: &El| matches!(k.at("calendar"), Some("gengou" | "ROC"));
    let mut first = s.is("time-style") && s.at("truncate-on-overflow") == Some("false");
    for k in &s.kids {
        match &*k.name {
            "text" => out.push_str(&quote(&k.words())),
            "currency-symbol" => out.push_str(&quote(&k.words())),
            "fill-character" => {
                let _ = write!(out, "*{}", k.words().chars().next().unwrap_or(' '));
            }
            "text-content" => out.push('@'),
            "boolean" => out.push_str("General"),
            "number" => out.push_str(&digits(k)),
            "scientific-number" => {
                let _ = write!(
                        out,
                        "{}E+{}",
                        digits(k),
                        "0".repeat(
                            k.num("min-exponent-digits").unwrap_or(2.0).clamp(1.0, 5.0) as usize
                        )
                    );
            }
            "fraction" => {
                let n = |a: &str| "?".repeat(k.num(a).unwrap_or(1.0).clamp(1.0, 5.0) as usize);
                if k.num("min-integer-digits").is_some() {
                    out.push_str(if k.num("min-integer-digits") == Some(0.0) {
                        "# "
                    } else {
                        "0 "
                    });
                }
                let under = k
                    .at("denominator-value")
                    .map_or_else(|| n("min-denominator-digits"), str::to_owned);
                let _ = write!(out, "{}/{under}", n("min-numerator-digits"));
            }
            "era" => out.push_str(if long(k) { "ggg" } else { "g" }),
            "year" if eras(k) => out.push_str(if long(k) { "ee" } else { "e" }),
            "year" => out.push_str(if long(k) { "yyyy" } else { "yy" }),
            "month" => out.push_str(match (k.at("textual") == Some("true"), long(k)) {
                (true, true) => "mmmm",
                (true, false) => "mmm",
                (false, true) => "mm",
                _ => "m",
            }),
            "day" => out.push_str(if long(k) { "dd" } else { "d" }),
            // 没说哪里的东亚历法，按这台电脑的语言。
            "day-of-week" if eras(k) && s.at("language").is_none() => {
                out.push_str(if long(k) { "aaaa" } else { "aaa" });
            }
            "day-of-week" => out.push_str(if long(k) { "dddd" } else { "ddd" }),
            n @ ("hours" | "minutes" | "seconds") => {
                let c = &n[..1];
                let c = if long(k) { c.repeat(2) } else { c.to_owned() };
                let _ = if std::mem::take(&mut first) {
                    write!(out, "[{c}]")
                } else {
                    write!(out, "{c}")
                };
                let part = k.num("decimal-places").unwrap_or(0.0).clamp(0.0, 9.0) as usize;
                if n == "seconds" && part > 0 {
                    let _ = write!(out, ".{}", "0".repeat(part));
                }
            }
            "am-pm" => out.push_str("AM/PM"),
            _ => {}
        }
    }
    let maps: Vec<(String, String)> = s
        .all("map")
        .filter(|_| depth == 0)
        .filter_map(|m| {
            Some((
                m.at("condition")?.replace("value()", "").replace(' ', ""),
                code(o, scope, m.at("apply-style-name")?, depth + 1),
            ))
        })
        .collect();
    if maps.is_empty() {
        return out;
    }
    let find = |c: &[&str]| {
        maps.iter()
            .find(|m| c.contains(&m.0.as_str()))
            .map(|m| m.1.clone())
    };
    match (find(&[">0", ">=0"]), find(&["<0"]), find(&["=0"])) {
        (Some(p), None, None) if maps.len() == 1 => format!("{p};{out}"),
        (Some(p), Some(n), None) if maps.len() == 2 => format!("{p};{n};{out}"),
        (Some(p), Some(n), Some(z)) => format!("{p};{n};{z};{out}"),
        _ => {
            let list: Vec<String> = maps
                .iter()
                .take(2)
                .map(|(c, f)| format!("[{c}]{f}"))
                .collect();
            format!("{};{out}", list.join(";"))
        }
    }
}

/// 照原样写的文字。
fn quote(t: &str) -> String {
    let plain = |c| {
        matches!(
            c,
            ' ' | '-' | '/' | ':' | '(' | ')' | '+' | '$' | '%' | '¥' | '€'
        )
    };
    if t.chars().all(plain) {
        t.to_owned()
    } else {
        // 引号里面写不了引号。
        format!("\"{}\"", t.replace('"', "\"\\\"\""))
    }
}

/// 月份、星期用哪里的说法，按哪一种历法记年：`[$-30411]`。
fn place(s: &El) -> String {
    let named = |k: &El| {
        k.is("era") || k.is("day-of-week") || k.is("month") && k.at("textual") == Some("true")
    };
    let calendar = s.kids.iter().find_map(|k| match k.at("calendar")? {
        // 星期没有年号，不能算。
        "gengou" if !k.is("day-of-week") => Some((3, "ja-JP")),
        "ROC" if !k.is("day-of-week") => Some((4, "zh-TW")),
        "buddhist" => Some((7, "th-TH")),
        "dangi" | "dangun" => Some((5, "ko-KR")),
        _ => None,
    });
    if calendar.is_none() && !s.kids.iter().any(named) {
        return String::new();
    }
    let id = match (s.at("language"), calendar) {
        (Some(l), _) => {
            let c = s.at("country").filter(|c| !c.is_empty() && *c != "none");
            places::id_of(&c.map_or_else(|| l.to_owned(), |c| format!("{l}-{c}")))
        }
        (None, Some((_, l))) => places::id_of(l),
        (None, None) => 0,
    };
    let id = id & 0xFFFF | calendar.map_or(0, |c| c.0) << 16;
    if id == 0 {
        String::new()
    } else {
        format!("[$-{id:X}]")
    }
}

fn digits(k: &El) -> String {
    let least = k.num("min-integer-digits").unwrap_or(0.0).clamp(0.0, 30.0) as usize;
    let places = k.num("decimal-places");
    // 夹在数字中间的文字：离小数点几位，负的在小数点后面。
    let mut inside: Vec<(i64, String)> = k
        .all("embedded-text")
        .map(|t| (t.num("position").unwrap_or(0.0) as i64, quote(&t.words())))
        .collect();
    if places.is_none()
        && k.at("grouping").is_none()
        && least <= 1
        && k.is("number")
        && inside.is_empty()
    {
        return "General".into();
    }
    // 位数不够时留空位，不补零。
    let blank = k
        .num("max-blank-integer-digits")
        .unwrap_or(0.0)
        .clamp(0.0, least as f64) as usize;
    let mut whole = "?".repeat(blank) + &"0".repeat(least - blank);
    if k.at("grouping") == Some("true") {
        while whole.len() < 4 {
            whole.insert(0, '#');
        }
        let n = whole.len();
        whole = whole
            .chars()
            .enumerate()
            .flat_map(|(i, c)| [(i > 0 && (n - i).is_multiple_of(3)).then_some(','), Some(c)])
            .flatten()
            .collect();
    } else if whole.is_empty() {
        whole.push('#');
    }
    // 指数每次跳三位：`##0.0E+0`。
    let step = k.num("exponent-interval").unwrap_or(1.0).clamp(1.0, 30.0) as usize;
    while whole.len() < step {
        whole.insert(0, '#');
    }
    inside.sort_by_key(|(at, _)| *at);
    for (at, t) in inside.iter().filter(|(at, _)| (0..=30).contains(at)) {
        // 数字的位数从右往左数，已经放进去的文字和逗号不算。
        let digit = |c: &char| matches!(c, '0' | '#' | '?');
        while whole.chars().filter(digit).count() <= *at as usize {
            whole.insert(0, '#');
        }
        let mut quoted = false;
        let mut left = *at;
        let mut to = whole.len();
        for (i, c) in whole.char_indices().rev() {
            if left == 0 {
                break;
            }
            quoted ^= c == '"';
            if digit(&c) && !quoted {
                left -= 1;
                to = i;
            }
        }
        // 同一个位置的几段，按写的顺序。
        whole.insert_str(to, t);
    }
    let n = places.unwrap_or(0.0).clamp(0.0, 30.0) as usize;
    let sure = k.num("min-decimal-places").map_or(
        if k.at("decimal-replacement") == Some("") {
            0
        } else {
            n
        },
        |m| m.clamp(0.0, n as f64) as usize,
    );
    let mut part = if n > 0 {
        format!(".{}{}", "0".repeat(sure), "#".repeat(n - sure))
    } else {
        String::new()
    };
    for (at, t) in inside.iter().filter(|(at, _)| *at < 0) {
        let to = 1 + at.unsigned_abs() as usize;
        if to <= part.len() {
            part.insert_str(to, t);
        }
    }
    // 按千、百万显示。
    let scale = k
        .num("display-factor")
        .filter(|f| *f >= 1000.0)
        .map_or(0, |f| (f.log10() / 3.0).round() as usize);
    format!("{whole}{part}{}", ",".repeat(scale))
}

/// 写明条件里的相对位置从哪一格算起。
fn homed(rule: String, k: &El) -> String {
    let home = k
        .at("base-cell-address")
        .map(formula::reference)
        .unwrap_or_default()
        .replace('$', "");
    match home.rsplit('!').next() {
        Some(h) if !h.is_empty() => {
            rule.replacen("<cfRule ", &format!("<cfRule home=\"{}\" ", escape(h)), 1)
        }
        _ => rule,
    }
}

/// 一条条件格式。
fn rule(k: &El, order: u32, dxf: usize) -> Option<String> {
    let entry = |e: &El| {
        let kind = match e.at("type").unwrap_or("number") {
            "minimum" | "auto-minimum" => "min",
            "maximum" | "auto-maximum" => "max",
            "percent" => "percent",
            "percentile" => "percentile",
            "formula" => "formula",
            _ => "num",
        };
        format!(
            "<cfvo type=\"{kind}\" val=\"{}\"/>",
            escape(&formula::convert(e.at("value").unwrap_or("")))
        )
    };
    let color = |c: Option<&str>| {
        format!(
            "<color rgb=\"FF{}\"/>",
            c.and_then(ink).unwrap_or_else(|| "638EC6".into())
        )
    };
    match &*k.name {
        "condition" => condition(k.at("value")?, order, dxf),
        "color-scale" => {
            let v: Vec<&El> = k.all("color-scale-entry").collect();
            let a: String = v.iter().map(|e| entry(e)).collect();
            let b: String = v.iter().map(|e| color(e.at("color"))).collect();
            Some(format!(
                "<cfRule type=\"colorScale\" priority=\"{order}\"><colorScale>{a}{b}</colorScale></cfRule>"
            ))
        }
        "data-bar" => {
            let a: String = k
                .kids
                .iter()
                .filter(|e| e.name.ends_with("entry"))
                .map(entry)
                .collect();
            let rgb = |c: &str| k.at(c).and_then(ink).map(|v| format!("rgb=\"FF{v}\""));
            Some(format!(
                "<cfRule type=\"dataBar\" priority=\"{order}\"><dataBar showValue=\"{}\" minLength=\"{}\" maxLength=\"{}\" axisPosition=\"{}\">{a}{}\
                 <fillColor {}/><negativeFillColor {}/></dataBar></cfRule>",
                u8::from(k.at("show-value") != Some("false")),
                k.num("min-length").unwrap_or(0.0),
                k.num("max-length").unwrap_or(100.0),
                if k.at("axis-position") == Some("none") {
                    "none"
                } else {
                    "automatic"
                },
                color(k.at("positive-color")),
                rgb("positive-color").unwrap_or_default(),
                rgb("negative-color").unwrap_or_else(|| "rgb=\"FFFF0000\"".into())
            ))
        }
        "icon-set" => {
            let a: String = k
                .kids
                .iter()
                .filter(|e| e.name.ends_with("entry"))
                .map(entry)
                .collect();
            Some(format!(
                "<cfRule type=\"iconSet\" priority=\"{order}\"><iconSet iconSet=\"{}\">{a}</iconSet></cfRule>",
                escape(k.at("icon-set-type").unwrap_or("3Arrows"))
            ))
        }
        _ => None,
    }
}

/// `>5`、`between(1,2)`、`formula-is(A1>3)`，或者老写法 `cell-content()>5`。
fn condition(s: &str, order: u32, dxf: usize) -> Option<String> {
    let s = s.trim();
    let s = ["of:", "oooc:", "msoxl:"]
        .iter()
        .find_map(|p| s.strip_prefix(p))
        .unwrap_or(s);
    let s = s.strip_prefix("cell-content()").unwrap_or(s).trim();
    let head = |t: &str| format!("dxfId=\"{dxf}\" priority=\"{order}\" type=\"{t}\"");
    let f = |s: &str| format!("<formula>{}</formula>", escape(&formula::convert(s)));
    if let Some((op, rest)) = [
        ("!=", "notEqual"),
        ("<>", "notEqual"),
        (">=", "greaterThanOrEqual"),
        ("<=", "lessThanOrEqual"),
        (">", "greaterThan"),
        ("<", "lessThan"),
        ("=", "equal"),
    ]
    .iter()
    .find_map(|(c, n)| Some((*n, s.strip_prefix(c)?)))
    {
        return Some(format!(
            "<cfRule {} operator=\"{op}\">{}</cfRule>",
            head("cellIs"),
            f(rest)
        ));
    }
    let (name, inner) = s.split_once('(').unwrap_or((s, ""));
    let inner = inner.strip_suffix(')').unwrap_or(inner);
    let two = || {
        // 最外层的逗号或分号隔开两个数。
        let mut deep = 0;
        inner.char_indices().find_map(|(i, c)| match c {
            '(' => {
                deep += 1;
                None
            }
            ')' => {
                deep -= 1;
                None
            }
            ',' | ';' if deep == 0 => Some((&inner[..i], &inner[i + 1..])),
            _ => None,
        })
    };
    Some(match name {
        "formula-is" | "is-true-formula" => {
            format!("<cfRule {}>{}</cfRule>", head("expression"), f(inner))
        }
        "between" | "cell-content-is-between" => format!(
            "<cfRule {} operator=\"between\">{}{}</cfRule>",
            head("cellIs"),
            f(two()?.0),
            f(two()?.1)
        ),
        "not-between" | "cell-content-is-not-between" => format!(
            "<cfRule {} operator=\"notBetween\">{}{}</cfRule>",
            head("cellIs"),
            f(two()?.0),
            f(two()?.1)
        ),
        "duplicate" => format!("<cfRule {}/>", head("duplicateValues")),
        "unique" => format!("<cfRule {}/>", head("uniqueValues")),
        "top-elements" => format!("<cfRule {} rank=\"{}\"/>", head("top10"), escape(inner)),
        "bottom-elements" => format!(
            "<cfRule {} rank=\"{}\" bottom=\"1\"/>",
            head("top10"),
            escape(inner)
        ),
        "top-percent" => format!(
            "<cfRule {} rank=\"{}\" percent=\"1\"/>",
            head("top10"),
            escape(inner)
        ),
        "bottom-percent" => format!(
            "<cfRule {} rank=\"{}\" percent=\"1\" bottom=\"1\"/>",
            head("top10"),
            escape(inner)
        ),
        "above-average" => format!("<cfRule {}/>", head("aboveAverage")),
        "below-average" => format!("<cfRule {} aboveAverage=\"0\"/>", head("aboveAverage")),
        "above-equal-average" => format!("<cfRule {} equalAverage=\"1\"/>", head("aboveAverage")),
        "below-equal-average" => format!(
            "<cfRule {} aboveAverage=\"0\" equalAverage=\"1\"/>",
            head("aboveAverage")
        ),
        "begins-with" => format!("<cfRule {} text={}/>", head("beginsWith"), quoted(inner)),
        "ends-with" => format!("<cfRule {} text={}/>", head("endsWith"), quoted(inner)),
        "contains-text" => format!("<cfRule {} text={}/>", head("containsText"), quoted(inner)),
        "not-contains-text" => format!(
            "<cfRule {} text={}/>",
            head("notContainsText"),
            quoted(inner)
        ),
        "is-error" => format!("<cfRule {}/>", head("containsErrors")),
        "is-no-error" => format!("<cfRule {}/>", head("notContainsErrors")),
        _ => return None,
    })
}

fn quoted(s: &str) -> String {
    format!("\"{}\"", escape(s.trim().trim_matches('"')))
}

/// 格子里的字：有几种样子的才写成一截一截的。
struct Rich<'a> {
    o: &'a Odf,
    plain: String,
    xml: String,
    styled: bool,
}

impl Sink for Rich<'_> {
    fn text(&mut self, w: &Walk, s: &str) {
        self.plain.push_str(s);
        let look = if w.props.0.is_empty() {
            String::new()
        } else {
            self.styled = true;
            format!(
                "<rPr>{}</rPr>",
                font(&self.o.face(&w.props, false, 10.0), "rFont")
            )
        };
        let _ = write!(
            self.xml,
            "<r>{look}<t xml:space=\"preserve\">{}</t></r>",
            escape(s)
        );
    }

    fn thing(&mut self, w: &Walk, e: &El) {
        match &*e.name {
            "tab" => self.text(w, "\t"),
            "line-break" => self.text(w, "\n"),
            n if n == "frame" || n == "g" || super::draw::is_shape(n) => {}
            _ => self.text(w, &e.words()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn el(s: &str) -> El {
        super::super::super::xml::parse(s).unwrap()
    }

    #[test]
    fn words_inside_numbers() {
        for (attrs, inside, want) in [
            // 以万元显示一位小数、电话号码、时间。
            (
                r#"min-integer-digits="2" display-factor="1000""#,
                vec![(1, ".")],
                "0\".\"0,",
            ),
            (
                r#"min-integer-digits="11""#,
                vec![(8, "-"), (4, "-")],
                "000-0000-0000",
            ),
            (r#"min-integer-digits="4""#, vec![(2, ":")], "00:00"),
            (
                r#"min-integer-digits="1" decimal-places="1""#,
                vec![(0, "!")],
                "0\"!\".0",
            ),
            (
                r#"min-integer-digits="1" grouping="true""#,
                vec![(4, "万")],
                "#\"万\"#,##0",
            ),
            (
                r#"min-integer-digits="1" decimal-places="4""#,
                vec![(-2, " ")],
                "0.00 00",
            ),
        ] {
            let inside: String = inside
                .iter()
                .map(|(at, t)| format!(r#"<embedded-text position="{at}">{t}</embedded-text>"#))
                .collect();
            let k = el(&format!("<number {attrs}>{inside}</number>"));
            assert_eq!(digits(&k), want, "{attrs}");
        }
        let k = el(
            r#"<scientific-number decimal-places="1" min-integer-digits="1" exponent-interval="3"/>"#,
        );
        assert_eq!(digits(&k), "##0.0");
        assert_eq!(quote("5\""), "\"5\"\\\"\"\"");
    }

    #[test]
    fn days_and_years_of_a_place() {
        let of = |attrs: &str, kids: &str| {
            place(&el(&format!("<date-style {attrs}>{kids}</date-style>")))
        };
        let week = r#"<day-of-week style="long"/>"#;
        assert_eq!(of(r#"language="zh" country="CN""#, week), "[$-804]");
        let era = r#"<era calendar="gengou"/><year calendar="gengou"/>"#;
        assert_eq!(of(r#"language="ja" country="JP""#, era), "[$-30411]");
        assert_eq!(of("", r#"<year calendar="ROC"/>"#), "[$-40404]");
        assert_eq!(of("", r#"<year/><month style="long"/>"#), "");
    }
}
