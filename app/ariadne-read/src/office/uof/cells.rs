//! 表格：直接写成 Excel 的零件。

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;

use super::super::format::days;
use super::super::link;
use super::super::old::{NS, Parts};
use super::super::xml::{El, Node, Package, escape, truth};
use super::flat::art::{is_picture, preset};
use super::{Fill, Uof, fill, ink, on, rule};

const BOOK: &str = "xl/workbook.xml";
const ROWS: usize = 1_048_576;
const COLS: usize = 16_384;
const EMU: f64 = 12_700.0;

#[derive(Default)]
struct Styles {
    known: HashMap<String, usize>,
    fonts: String,
    fills: String,
    borders: String,
    codes: String,
    xfs: String,
}

struct Maker<'a, 'u> {
    u: &'u Uof<'a>,
    parts: Parts,
    styles: Styles,
    looks: HashMap<&'a str, &'a El>,
    /// 式样的代号 → 写好的第几种。
    made: HashMap<&'a str, usize>,
    usual: Option<&'a str>,
    pictures: usize,
    charts: usize,
    sheets: Vec<(&'a str, &'a El)>,
    mixed: bool,
    missed: usize,
    blank: usize,
}

pub fn convert(u: &Uof<'_>, e: &El) -> Option<Package> {
    let list: Vec<&El> = e.kid("主体")?.all("工作表").collect();
    let looks: HashMap<&str, &El> = u
        .styles("单元格式样")
        .filter_map(|s| Some((s.at("标识符")?, s)))
        .collect();
    let usual = u
        .styles("单元格式样")
        .find(|s| s.at("类型") == Some("default"))
        .and_then(|s| s.at("标识符"));
    let mut m = Maker {
        u,
        parts: Parts::default(),
        styles: Styles::default(),
        looks,
        made: HashMap::new(),
        usual,
        pictures: 0,
        charts: 0,
        sheets: list
            .iter()
            .map(|s| (s.at("名称").unwrap_or(""), *s))
            .collect(),
        mixed: false,
        missed: 0,
        blank: 0,
    };
    m.parts.link("", "officeDocument", BOOK);
    m.xf(usual);
    let mut sheets = String::new();
    let mut rules = false;
    for (i, s) in list.iter().enumerate() {
        let path = format!("xl/worksheets/sheet{i}.xml");
        let xml = m.sheet(s, i, &path);
        m.parts.put(&path, xml);
        let id = m.parts.link(BOOK, "worksheet", &path);
        let state = if s.at("隐藏").is_some_and(truth) {
            "hidden"
        } else {
            "visible"
        };
        let _ = write!(
            sheets,
            "<sheet name=\"{}\" state=\"{state}\" r:id=\"{id}\"/>",
            escape(s.at("名称").unwrap_or(""))
        );
        rules |= s.find("条件格式化").is_some();
    }
    if list.is_empty() {
        return None;
    }
    let rules = rules
        || e.kid("公用处理规则")
            .is_some_and(|r| r.find("条件格式化").is_some());
    let old = e
        .kid("公用处理规则")
        .and_then(|r| on(r, "日期系统-1904"))
        .unwrap_or(false);
    let st = &m.styles;
    let looks = format!(
        "<styleSheet><numFmts>{}</numFmts><fonts>{}</fonts><fills>{}</fills><borders>{}</borders><cellXfs>{}</cellXfs></styleSheet>",
        st.codes, st.fonts, st.fills, st.borders, st.xfs
    );
    m.parts.put("xl/styles.xml", looks);
    m.parts.link(BOOK, "styles", "xl/styles.xml");
    m.parts.put(
        BOOK,
        format!(
            "<workbook {NS}><workbookPr date1904=\"{}\"/><sheets>{sheets}</sheets></workbook>",
            u8::from(old)
        ),
    );
    if m.mixed {
        m.parts.lacks.push(t!("部分填充图案显示为纯色").to_owned());
    }
    if rules {
        m.parts.lacks.push(t!("条件格式未显示").to_owned());
    }
    if m.missed > 0 {
        let n = m.missed;
        m.parts.lacks.push(tf!("{n} 个图表未显示", n));
    }
    if m.blank > 0 {
        let n = m.blank;
        m.parts.lacks.push(tf!("{n} 个嵌入对象未显示", n));
    }
    Some(m.parts.finish())
}

/// 第几列的字母，从 0 数起。
fn letters(mut c: usize) -> String {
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

/// `$B$3` → 行、列。
fn spot(s: &str) -> Option<(usize, usize)> {
    let s = s.replace('$', "");
    let split = s.find(|c: char| c.is_ascii_digit())?;
    let col = s[..split].bytes().try_fold(0usize, |n, c| {
        let c = c.to_ascii_uppercase();
        (c.is_ascii_uppercase() && n < COLS).then(|| n * 26 + usize::from(c - b'A') + 1)
    })?;
    let row: usize = s[split..].parse().ok()?;
    Some((row.checked_sub(1)?, col.checked_sub(1)?))
}

fn solid(c: &str) -> String {
    format!("<solidFill><srgbClr val=\"{c}\"/></solidFill>")
}

/// 从 1 数起的行号、列号。
fn index(e: &El, name: &str, most: usize) -> Option<usize> {
    let n = e.num(name)?;
    (n >= 1.0 && n <= most as f64).then_some(n as usize - 1)
}

/// `2024-02-29T18:00:00`、`PT36H30M00S`、`18:30:00`：换成天数。
pub fn moment(s: &str) -> Option<f64> {
    let s = s.trim();
    if let Some(t) = s.strip_prefix("PT") {
        let (mut sum, mut n) = (0.0, String::new());
        for c in t.chars() {
            if c.is_ascii_digit() || c == '.' {
                n.push(c);
                continue;
            }
            let v: f64 = n.parse().ok()?;
            n.clear();
            sum += match c {
                'H' => v / 24.0,
                'M' => v / 1440.0,
                'S' => v / 86_400.0,
                _ => return None,
            };
        }
        return Some(sum);
    }
    let clock = |t: &str| -> Option<f64> {
        let mut v = t.split(':').map(|p| p.trim().parse::<f64>().ok());
        let (h, m) = (v.next()??, v.next()??);
        Some(h / 24.0 + m / 1440.0 + v.next().flatten().unwrap_or(0.0) / 86_400.0)
    };
    let (d, t) = s.split_once(['T', ' ']).unwrap_or((s, ""));
    let mut p = d.split(['-', '/']);
    let (Some(y), Some(mo), Some(da), None) = (p.next(), p.next(), p.next(), p.next()) else {
        return clock(s);
    };
    let (y, mo, da): (i64, u32, u32) = (y.parse().ok()?, mo.parse().ok()?, da.parse().ok()?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&da) || !(1..=9999).contains(&y) {
        return None;
    }
    let whole = days(y, mo, da) as f64 + 25_569.0;
    Some(whole + clock(t).unwrap_or(0.0))
}

/// 没写格式码的，按分类给一个。
fn code(e: &El) -> Option<String> {
    let own = e.at("格式码").filter(|c| !c.trim().is_empty());
    if let Some(c) = own.filter(|c| !c.eq_ignore_ascii_case("general")) {
        return Some(c.to_owned());
    }
    let c = match e.at("分类名称")? {
        "number" => "0.00",
        "currency" => "¥#,##0.00",
        "accounting" => "_ ¥* #,##0.00_ ;_ ¥* -#,##0.00_ ;_ ¥* \"-\"??_ ;_ @_ ",
        "percentage" => "0.00%",
        "date" => "yyyy-m-d",
        "time" => "h:mm:ss",
        "fraction" => "# ?/?",
        "scientific" => "0.00E+00",
        "text" => "@",
        _ => return None,
    };
    own.is_none().then(|| c.to_owned())
}

impl<'a> Maker<'a, '_> {
    // ---- 样子 ----

    /// 一种单元格式样，没有的用默认的。
    fn xf(&mut self, id: Option<&'a str>) -> usize {
        let id = id.or(self.usual).unwrap_or("");
        if let Some(i) = self.made.get(id) {
            return *i;
        }
        // 近的在前，一级级往上。
        let mut chain: Vec<&'a El> = Vec::new();
        let mut at = Some(id);
        while let Some(s) = at
            .and_then(|i| self.looks.get(i))
            .filter(|_| chain.len() < 20)
        {
            chain.push(s);
            at = s.at("基式样引用");
        }
        let get = |n: &str| chain.iter().find_map(|s| s.kid(n));
        let face = match get("字体格式") {
            Some(f) => format!("<font>{}</font>", self.face(f, "name", 10.0)),
            None => {
                let name = self.u.faces[1].or(self.u.faces[0]).unwrap_or("SimSun");
                format!(
                    "<font><name val=\"{}\"/><sz val=\"10\"/></font>",
                    escape(name)
                )
            }
        };
        let paint = match get("填充").and_then(fill) {
            Some(Fill::Plain(c)) => Some(c),
            Some(Fill::Pattern(front, back)) => {
                self.mixed = true;
                Some(back.unwrap_or(front))
            }
            _ => None,
        };
        let filled = match paint {
            Some(c) => format!(
                "<fill><patternFill patternType=\"solid\"><fgColor rgb=\"FF{c}\"/></patternFill></fill>"
            ),
            None => "<fill><patternFill patternType=\"none\"/></fill>".into(),
        };
        let (mut lines, mut slant) = (String::new(), String::new());
        for k in get("边框").iter().flat_map(|b| &b.kids) {
            let side = match &*k.name {
                "左" => "left",
                "右" => "right",
                "上" => "top",
                "下" => "bottom",
                "对角线1" => "diagonalDown",
                "对角线2" => "diagonalUp",
                _ => continue,
            };
            let Some(r) = rule(self.u, k) else { continue };
            let side = if side.starts_with("diagonal") {
                let _ = write!(slant, " {side}=\"1\"");
                "diagonal"
            } else {
                side
            };
            let kind = match (r.kind, r.wide) {
                ("double", _) => "double",
                ("dotted", _) => "dotted",
                ("dashed", w) if w > 1.0 => "mediumDashed",
                ("dashed", _) => "dashed",
                ("dash-dot", w) if w > 1.0 => "mediumDashDot",
                ("dash-dot", _) => "dashDot",
                ("dash-dot-dot", w) if w > 1.0 => "mediumDashDotDot",
                ("dash-dot-dot", _) => "dashDotDot",
                (_, w) if w >= 2.0 => "thick",
                (_, w) if w >= 1.1 => "medium",
                _ => "thin",
            };
            let _ = write!(
                lines,
                "<{side} style=\"{kind}\"><color rgb=\"FF{}\"/></{side}>",
                r.ink
            );
        }
        let border = format!("<border{slant}>{lines}</border>");
        let looks = get("对齐格式").map_or_else(|| "<alignment/>".to_owned(), alignment);
        let code = get("数字格式").and_then(code);
        let key = format!("{face}{filled}{border}{looks}{code:?}");
        let i = match self.styles.known.get(&key) {
            Some(i) => *i,
            None => {
                let st = &mut self.styles;
                let i = st.known.len();
                st.known.insert(key, i);
                st.fonts.push_str(&face);
                st.fills.push_str(&filled);
                st.borders.push_str(&border);
                let n = code.as_ref().map_or(0, |_| 200 + i);
                if let Some(c) = &code {
                    let _ = write!(
                        st.codes,
                        "<numFmt numFmtId=\"{n}\" formatCode=\"{}\"/>",
                        escape(c)
                    );
                }
                let _ = write!(
                    st.xfs,
                    "<xf numFmtId=\"{n}\" fontId=\"{i}\" fillId=\"{i}\" borderId=\"{i}\">{looks}</xf>"
                );
                i
            }
        };
        self.made.insert(id, i);
        i
    }

    /// 字的样子：格子的样式里字体的标签叫 `name`，格子中间的一截叫 `rFont`。
    fn face(&self, e: &Node, tag: &str, usual: f64) -> String {
        let mut o = String::new();
        let f = e.kid("字体");
        let font = |k: &str| {
            let id = f?.at(k).filter(|k| !k.is_empty())?;
            Some(self.u.font(id))
        };
        let name = font("中文字体引用")
            .or_else(|| font("西文字体引用"))
            .or_else(|| self.u.faces[1].or(self.u.faces[0]).map(str::to_owned));
        if let Some(n) = name {
            let _ = write!(o, "<{tag} val=\"{}\"/>", escape(&n));
        }
        let size = f.and_then(|f| f.num("字号")).filter(|s| *s > 0.0);
        let _ = write!(o, "<sz val=\"{}\"/>", size.unwrap_or(usual));
        for (k, t) in [
            ("粗体", "b"),
            ("斜体", "i"),
            ("空心", "outline"),
            ("阴影", "shadow"),
        ] {
            if on(e, k) == Some(true) {
                let _ = write!(o, "<{t}/>");
            }
        }
        if e.kid("删除线")
            .is_some_and(|d| d.at("类型") != Some("none"))
        {
            o.push_str("<strike/>");
        }
        match e.kid("下划线").map(|l| l.at("类型").unwrap_or("single")) {
            None | Some("none") => {}
            Some(k) if k.contains("double") => o.push_str("<u val=\"double\"/>"),
            Some(_) => o.push_str("<u/>"),
        }
        if let Some(c) = f.and_then(|f| f.at("颜色")).and_then(ink) {
            let _ = write!(o, "<color rgb=\"FF{c}\"/>");
        }
        match e.kid("位置").map(|p| p.words()).as_deref().map(str::trim) {
            Some(p) if p.starts_with("super") => {
                o.push_str("<vertAlign val=\"superscript\"/>");
            }
            Some(p) if p.starts_with("sub") => o.push_str("<vertAlign val=\"subscript\"/>"),
            _ => {}
        }
        o
    }

    // ---- 一张表 ----

    fn sheet(&mut self, s: &'a El, number: usize, path: &str) -> String {
        let u = self.u;
        let Some(body) = s.kid("工作表内容") else {
            return format!("<worksheet {NS}><sheetData/></worksheet>");
        };
        // 有的写成文档的单位，有的写成点；大到不像话的是后一种。
        let size = |e: &El, n: &str, most: f64| {
            let raw = e.num(n).filter(|v| *v > 0.0)?;
            let own = raw * u.unit;
            Some(if own > most { raw } else { own })
        };
        let base = s.at("式样引用").filter(|i| self.looks.contains_key(i));
        let ground = self.xf(base);

        let mut cols = String::new();
        // 每一列自己的样式。
        let mut own_look: BTreeMap<usize, (usize, usize)> = BTreeMap::new();
        let mut next = 0;
        for c in body.all("列") {
            let from = index(c, "列号", COLS).unwrap_or(next);
            let many = c.num("跨度").unwrap_or(1.0).clamp(1.0, COLS as f64) as usize;
            let to = (from + many).min(COLS);
            next = to;
            let xf = match c.at("式样引用") {
                Some(i) => self.xf(Some(i)),
                None => ground,
            };
            own_look.insert(from, (to, xf));
            let wide = size(c, "列宽", 1400.0)
                .or_else(|| size(body, "缺省列宽", 1400.0))
                .unwrap_or(54.0);
            let _ = write!(
                cols,
                "<col min=\"{}\" max=\"{to}\" hidden=\"{}\" points=\"{wide}\" style=\"{xf}\"/>",
                from + 1,
                u8::from(c.at("隐藏").is_some_and(truth))
            );
        }

        let mut data = String::new();
        let mut merges = String::new();
        let mut links = String::new();
        let mut notes = String::new();
        let mut row = 0;
        // 行号乱了的，后面的不覆盖前面的。
        let mut rows: BTreeMap<usize, String> = BTreeMap::new();
        for r in body.all("行") {
            let from = index(r, "行号", ROWS).unwrap_or(row);
            let many = r.num("跨度").unwrap_or(1.0).clamp(1.0, 100_000.0) as usize;
            row = from + many;
            let mut own = String::new();
            if let Some(h) = size(r, "行高", 300.0) {
                let _ = write!(own, " ht=\"{h}\"");
            }
            if r.at("隐藏").is_some_and(truth) {
                own.push_str(" hidden=\"1\"");
            }
            let base = r.at("式样引用").map(|i| self.xf(Some(i)));
            let empty = r.kid("单元格").is_none();
            for n in from..(from + many).min(ROWS) {
                let mut line = format!("<row r=\"{}\"{own}>", n + 1);
                let mut col = 0;
                for c in r.all("单元格") {
                    let k = index(c, "列号", COLS).unwrap_or(col);
                    col = k + 1;
                    if k >= COLS {
                        break;
                    }
                    let xf = match c.at("式样引用") {
                        Some(i) => self.xf(Some(i)),
                        None => base.unwrap_or_else(|| {
                            let last = own_look.range(..=k).next_back();
                            last.filter(|l| l.1.0 > k).map_or(ground, |l| l.1.1)
                        }),
                    };
                    let name = format!("{}{}", letters(k), n + 1);
                    let (v, kind) = self.value(c);
                    let _ = write!(line, "<c r=\"{name}\" s=\"{xf}\"{kind}>{v}</c>");
                    // 写的是往右、往下多占几格。
                    let more = |a: &str, b: &str, most: usize| {
                        let v = c.num(a).or_else(|| c.kid("合并")?.num(b)).unwrap_or(0.0);
                        v.clamp(0.0, most as f64) as usize
                    };
                    let (w, h) = (
                        more("合并列数", "列数", COLS),
                        more("合并行数", "行数", ROWS),
                    );
                    if w + h > 0 {
                        let _ = write!(
                            merges,
                            "<mergeCell ref=\"{name}:{}{}\"/>",
                            letters((k + w).min(COLS - 1)),
                            (n + h).min(ROWS - 1) + 1
                        );
                        col = col.max(k + 1);
                    }
                    if let Some(l) = c.at("超链接引用").and_then(|i| u.links.get(i)) {
                        let to = match l.to.strip_prefix('#') {
                            Some(t) => format!("location=\"{}\"", escape(t)),
                            None => match link::web(&l.to) {
                                Some(w) => format!("web=\"{}\"", escape(&w)),
                                None => continue,
                            },
                        };
                        let _ = write!(
                            links,
                            "<hyperlink ref=\"{name}\" tooltip=\"{}\" {to}/>",
                            escape(&l.tip)
                        );
                    }
                    if let Some(t) = c.kid("批注").and_then(|n| self.remark(n)) {
                        let _ = write!(
                            notes,
                            "<comment ref=\"{name}\"><text><t>{}</t></text></comment>",
                            escape(&t)
                        );
                    }
                }
                line.push_str("</row>");
                rows.entry(n).or_insert(line);
                if empty && own.is_empty() {
                    break;
                }
            }
        }
        rows.values().for_each(|r| data.push_str(r));
        if !notes.is_empty() {
            let p = format!("xl/comments{number}.xml");
            let xml = format!("<comments><commentList>{notes}</commentList></comments>");
            self.parts.put(&p, xml);
            self.parts.link(path, "comments", &p);
        }
        let drawing = self.objects(body, path, number);
        let tint = s.at("背景").and_then(ink).map_or(String::new(), |c| {
            format!("<sheetPr><tabColor rgb=\"FF{c}\"/></sheetPr>")
        });
        format!(
            "<worksheet {NS}>{tint}<sheetViews><sheetView/></sheetViews><sheetFormatPr defaultColPoints=\"{}\" defaultRowHeight=\"{}\"/><cols>{cols}</cols>\
             <sheetData>{data}</sheetData><mergeCells>{merges}</mergeCells><hyperlinks>{links}</hyperlinks>{drawing}</worksheet>",
            size(body, "缺省列宽", 1400.0).unwrap_or(54.0),
            size(body, "缺省行高", 300.0).unwrap_or(14.25)
        )
    }

    /// 批注里写的字。
    fn remark(&self, n: &El) -> Option<String> {
        let id = n.kid("锚点")?.at("图形引用")?;
        let t = self.u.shapes.get(id)?.kid("文本内容")?;
        let lines: Vec<String> = t.all("段落").map(said).collect();
        Some(lines.join("\n")).filter(|t| !t.trim().is_empty())
    }

    /// 格子里的内容，和它的类型。
    fn value(&self, c: &El) -> (String, &'static str) {
        let Some(d) = c.kid("数据") else {
            return (String::new(), "");
        };
        let runs: Vec<&El> = d.all("句").collect();
        let shown: String = runs.iter().map(|r| said(r)).collect();
        let raw = d.at("数据数值").unwrap_or("").trim();
        let formula = d
            .kid("公式")
            .or_else(|| c.kid("公式"))
            .map(|f| f.words())
            .map(|f| f.trim().trim_start_matches('=').to_owned())
            .filter(|f| !f.is_empty())
            .map_or(String::new(), |f| format!("<f>{}</f>", escape(&f)));
        let number = || {
            let v = if raw.is_empty() { shown.trim() } else { raw };
            v.parse::<f64>().ok().filter(|v| v.is_finite())
        };
        let kind = d.at("数据类型").unwrap_or("");
        let real = match kind {
            "text" | "string" => None,
            "date" | "time" => number().or_else(|| moment(raw)),
            "boolean" => {
                let v = if raw.is_empty() { shown.trim() } else { raw };
                return (
                    format!("{formula}<v>{}</v>", u8::from(truth(v))),
                    " t=\"b\"",
                );
            }
            "error" => {
                let v = if shown.is_empty() { raw } else { &shown };
                return (format!("{formula}<v>{}</v>", escape(v)), " t=\"e\"");
            }
            _ => number(),
        };
        if let Some(v) = real {
            return (format!("{formula}<v>{v}</v>"), "");
        }
        let t = if shown.is_empty() { raw } else { &shown };
        if t.is_empty() {
            return (formula, "");
        }
        let styled = runs
            .iter()
            .any(|r| r.kid("句属性").is_some_and(|p| !p.kids.is_empty()));
        if styled && formula.is_empty() {
            let all: String = runs
                .iter()
                .map(|r| {
                    let look = r.kid("句属性").filter(|p| !p.kids.is_empty());
                    let look = look.map_or(String::new(), |p| {
                        format!("<rPr>{}</rPr>", self.face(p, "rFont", 10.0))
                    });
                    format!(
                        "<r>{look}<t xml:space=\"preserve\">{}</t></r>",
                        escape(&said(r))
                    )
                })
                .collect();
            return (format!("<is>{all}</is>"), " t=\"inlineStr\"");
        }
        (format!("{formula}<v>{}</v>", escape(t)), " t=\"str\"")
    }

    // ---- 图片、图形、图表 ----

    fn objects(&mut self, body: &'a El, path: &str, number: usize) -> String {
        let u = self.u;
        let part = format!("xl/drawings/drawing{number}.xml");
        let mut out = String::new();
        for a in body.kids.iter().filter(|k| k.is("锚点") || k.is("图表")) {
            let get = |n: &str| u.at(a, n).unwrap_or(0.0);
            let (x, y) = (get("x坐标"), get("y坐标"));
            let (mut w, mut h) = (get("宽度"), get("高度"));
            let made = if a.is("图表") {
                let xml = self.chart(a);
                self.missed += usize::from(xml.is_none());
                xml.map(|xml| {
                    self.charts += 1;
                    let p = format!("xl/charts/chart{}.xml", self.charts);
                    self.parts.put(&p, xml);
                    let id = self.parts.link(&part, "chart", &p);
                    format!("<graphicFrame><graphic><graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/chart\"><chart r:id=\"{id}\"/></graphicData></graphic></graphicFrame>")
                })
            } else {
                a.at("图形引用").and_then(|i| {
                    let looks = u.shapes.get(i).and_then(|g| g.down("预定义图形/属性"));
                    let own = |n: &str| looks.and_then(|p| u.inside(p, n)).unwrap_or(0.0);
                    (w, h) = (
                        if w > 0.0 { w } else { own("宽度") },
                        if h > 0.0 { h } else { own("高度") },
                    );
                    self.shape(i, &part)
                })
            };
            let Some(xml) = made else { continue };
            let e = |v: f64| (v * EMU).round();
            let _ = write!(
                out,
                "<absoluteAnchor><pos x=\"{}\" y=\"{}\"/><ext cx=\"{}\" cy=\"{}\"/>{xml}</absoluteAnchor>",
                e(x),
                e(y),
                e(w),
                e(h)
            );
        }
        if out.is_empty() {
            return String::new();
        }
        self.parts.put(&part, format!("<wsDr {NS}>{out}</wsDr>"));
        format!(
            "<drawing r:id=\"{}\"/>",
            self.parts.link(path, "drawing", &part)
        )
    }

    fn shape(&mut self, id: &'a str, part: &str) -> Option<String> {
        let u = self.u;
        let g = u.shapes.get(id).copied();
        let thing = g.map_or(Some(id), |g| g.at("其他对象").filter(|o| !o.is_empty()));
        if let Some(t) = thing {
            let Some((b, kind)) = u.thing(t).filter(|t| is_picture(t.1)) else {
                self.blank += 1;
                return None;
            };
            self.pictures += 1;
            let ext = if kind.is_empty() { "png" } else { kind };
            let p = format!("xl/media/image{}.{}", self.pictures, escape(ext));
            self.parts.put(&p, b);
            let id = self.parts.link(part, "image", &p);
            return Some(format!(
                "<pic><blipFill><blip r:embed=\"{id}\"/><stretch/></blipFill><spPr><prstGeom prst=\"rect\"/></spPr></pic>"
            ));
        }
        let g = g?;
        let Some(made) = g.kid("预定义图形") else {
            self.blank += 1;
            return None;
        };
        let class = made.kid("类别").map(|c| c.words()).unwrap_or_default();
        let line = matches!(class.trim(), "61" | "62");
        let kind = if line {
            "line"
        } else {
            preset(made).unwrap_or("rect")
        };
        let p = made.kid("属性");
        let get = |n: &str| p.and_then(|p| p.kid(n));
        let paint = match get("填充").filter(|_| !line).and_then(fill) {
            Some(Fill::Plain(c)) => solid(&c),
            Some(Fill::Pattern(front, back)) => {
                self.mixed = true;
                solid(&back.unwrap_or(front))
            }
            Some(Fill::Ramp(r)) => {
                let c = |k: &str| r.at(k).and_then(ink).unwrap_or_else(|| "FFFFFF".into());
                // OpenDocument 那边从上往下是 0 度，这里从左往右是 0 度。
                let turn = (90.0 - r.num("渐变方向").unwrap_or(0.0)).rem_euclid(360.0);
                format!(
                    "<gradFill><gsLst><gs pos=\"0\"><srgbClr val=\"{}\"/></gs><gs pos=\"100000\"><srgbClr val=\"{}\"/></gs></gsLst><lin ang=\"{}\"/></gradFill>",
                    c("起始色"),
                    c("终止色"),
                    (turn * 60_000.0).round()
                )
            }
            _ => "<noFill/>".into(),
        };
        let words = |n: &str| get(n).map(|k| k.words().trim().to_owned());
        let c = words("线颜色").as_deref().and_then(ink);
        let wide = p.and_then(|p| u.inside(p, "线粗细"));
        let none = words("线型").as_deref() == Some("none");
        let edge = if !line && (none || c.is_none() && wide.is_none()) {
            "<ln><noFill/></ln>".to_owned()
        } else {
            let head = |k: &str, tag: &str| {
                let a = get(k).filter(|a| a.at("式样") != Some("none"));
                a.map_or(String::new(), |_| format!("<{tag} type=\"triangle\"/>"))
            };
            format!(
                "<ln w=\"{}\">{}{}{}</ln>",
                (wide.unwrap_or(0.75).clamp(0.25, 40.0) * EMU).round(),
                solid(&c.unwrap_or_else(|| "000000".into())),
                head("前端箭头", "headEnd"),
                head("后端箭头", "tailEnd")
            )
        };
        let turn = words("旋转角度").and_then(|r| r.parse::<f64>().ok());
        let turn = turn.unwrap_or(0.0).rem_euclid(360.0) * 60_000.0;
        let text: String = g
            .kid("文本内容")
            .iter()
            .flat_map(|t| t.all("段落"))
            .map(|p| self.lines(p))
            .collect();
        let text = match text.as_str() {
            "" => text,
            t => format!("<txBody><bodyPr/>{t}</txBody>"),
        };
        Some(format!(
            "<sp><spPr><xfrm rot=\"{turn}\"/><prstGeom prst=\"{kind}\"/>{paint}{edge}</spPr>{text}</sp>"
        ))
    }

    /// 图形里的一段字。
    fn lines(&self, p: &El) -> String {
        let way = p
            .down("段落属性/对齐")
            .and_then(|a| a.at("水平对齐"))
            .map_or("l", |a| match a {
                "center" => "ctr",
                "right" | "end" => "r",
                "justified" | "justify" => "just",
                _ => "l",
            });
        let mut o = format!("<p><pPr algn=\"{way}\"/>");
        for r in p.all("句") {
            let look = r.kid("句属性");
            let f = look.and_then(|l| l.kid("字体"));
            let size = f.and_then(|f| f.num("字号")).unwrap_or(10.5);
            let flag = |k: &str| u8::from(look.and_then(|l| on(l, k)) == Some(true));
            let _ = write!(
                o,
                "<r><rPr sz=\"{}\" b=\"{}\" i=\"{}\">",
                (size * 100.0).round(),
                flag("粗体"),
                flag("斜体")
            );
            if let Some(c) = f.and_then(|f| f.at("颜色")).and_then(ink) {
                o.push_str(&solid(&c));
            }
            for (k, t) in [("西文字体引用", "latin"), ("中文字体引用", "ea")] {
                if let Some(id) = f.and_then(|f| f.at(k)).filter(|k| !k.is_empty()) {
                    let _ = write!(o, "<{t} typeface=\"{}\"/>", escape(&self.u.font(id)));
                }
            }
            let _ = write!(o, "</rPr><t>{}</t></r>", escape(&said(r)));
        }
        o.push_str("</p>");
        o
    }

    /// 图表：只写着数据在哪一片，哪一行、哪一列是名字要自己看。
    fn chart(&self, e: &'a El) -> Option<String> {
        let sub = e.at("子类型").unwrap_or("").to_lowercase();
        let stack = if sub.contains("percent") {
            "percentStacked"
        } else if sub.contains("stack") {
            "stacked"
        } else {
            "standard"
        };
        let bars = |way: &str| {
            let g = if stack == "standard" {
                "clustered"
            } else {
                stack
            };
            format!("<barDir val=\"{way}\"/><grouping val=\"{g}\"/>")
        };
        let kind = e.at("类型").unwrap_or("").to_lowercase();
        let (tag, head) = match kind.as_str() {
            "column" => ("barChart", bars("col")),
            "bar" => ("barChart", bars("bar")),
            "line" => ("lineChart", format!("<grouping val=\"{stack}\"/>")),
            "area" => ("areaChart", format!("<grouping val=\"{stack}\"/>")),
            "pie" => ("pieChart", "<varyColors val=\"1\"/>".to_owned()),
            "ring" | "doughnut" => ("doughnutChart", "<varyColors val=\"1\"/>".to_owned()),
            _ => return None,
        };
        let from = e.kid("数据源")?;
        let area = from.at("数据区域")?.trim().trim_start_matches('=');
        let (sheet, range) = match area.rfind(['!', '.']) {
            Some(i) => (&area[..i], &area[i + 1..]),
            None => ("", area),
        };
        let sheet = sheet.trim_matches(['$', '\'']);
        let (a, b) = range.split_once(':')?;
        // 后一头也可能带着表的名字。
        let b = b.rsplit(['!', '.']).next()?;
        let (a, b) = (spot(a)?, spot(b)?);
        let (r0, r1) = (a.0.min(b.0), a.0.max(b.0));
        let (c0, c1) = (a.1.min(b.1), a.1.max(b.1));
        let body = self
            .sheets
            .iter()
            .find(|s| s.0 == sheet)
            .or_else(|| self.sheets.first())?;
        let words = texts(body.1, (r0, r1), (c0, c1));
        let text = |r: usize, c: usize| words.get(&(r, c)).copied().unwrap_or(true);
        // 第一行除了开头那格全是字的，是名字；第一列也一样。
        let top = r1 > r0 && (c0 + 1..=c1).all(|c| text(r0, c)) && c1 > c0
            || r1 > r0 && c0 == c1 && text(r0, c0);
        let side = c1 > c0 && (r0 + 1..=r1).all(|r| text(r, c0)) && r1 > r0
            || c1 > c0 && r0 == r1 && text(r0, c0);
        let (y0, x0) = (r0 + usize::from(top), c0 + usize::from(side));
        let name = format!("'{}'!", body.0.replace('\'', "''"));
        let block = |a: (usize, usize), b: (usize, usize)| {
            format!(
                "{name}${}${}:${}${}",
                letters(a.1),
                a.0 + 1,
                letters(b.1),
                b.0 + 1
            )
        };
        let across = from.at("系列产生") == Some("row");
        let many = if across { r1 + 1 - y0 } else { c1 + 1 - x0 };
        let mut list = String::new();
        for n in 0..many.min(256) {
            let _ = write!(list, "<ser><idx val=\"{n}\"/><order val=\"{n}\"/>");
            let (label, cats, vals) = if across {
                let r = y0 + n;
                (
                    side.then(|| block((r, c0), (r, c0))),
                    top.then(|| block((r0, x0), (r0, c1))),
                    block((r, x0), (r, c1)),
                )
            } else {
                let c = x0 + n;
                (
                    top.then(|| block((r0, c), (r0, c))),
                    side.then(|| block((y0, c0), (r1, c0))),
                    block((y0, c), (r1, c)),
                )
            };
            if let Some(l) = label {
                let _ = write!(list, "<tx><strRef><f>{}</f></strRef></tx>", escape(&l));
            }
            if let Some(l) = cats {
                let _ = write!(list, "<cat><strRef><f>{}</f></strRef></cat>", escape(&l));
            }
            let _ = write!(
                list,
                "<val><numRef><f>{}</f></numRef></val></ser>",
                escape(&vals)
            );
            if tag == "pieChart" {
                break;
            }
        }
        let round = matches!(tag, "pieChart" | "doughnutChart");
        let mut plot = format!("<{tag}>{head}{list}");
        if tag == "barChart" {
            let lap = if stack == "standard" { 0 } else { 100 };
            let _ = write!(plot, "<gapWidth val=\"150\"/><overlap val=\"{lap}\"/>");
        }
        if !round {
            plot.push_str("<axId val=\"1\"/><axId val=\"2\"/>");
        }
        let _ = write!(plot, "</{tag}>");
        let title = |place: &[&str]| {
            let t = e.kid("标题集")?.all("标题");
            let mut t = t.filter(|t| place.contains(&t.at("位置").unwrap_or("chart")));
            let t = t.next()?.at("名称").filter(|t| !t.is_empty())?;
            Some(format!(
                "<title><tx><rich><p><r><t>{}</t></r></p></rich></tx><overlay val=\"0\"/></title>",
                escape(t)
            ))
        };
        if !round {
            let (x, y) = if kind == "bar" {
                ("l", "b")
            } else {
                ("b", "l")
            };
            let axis = |tag: &str,
                        id: u8,
                        other: u8,
                        side: &str,
                        name: Option<String>,
                        grid: &str| {
                format!(
                    "<{tag}><axId val=\"{id}\"/><scaling><orientation val=\"minMax\"/></scaling><delete val=\"0\"/><axPos val=\"{side}\"/>{grid}{}<crossAx val=\"{other}\"/></{tag}>",
                    name.unwrap_or_default()
                )
            };
            plot.push_str(&axis(
                "catAx",
                1,
                2,
                x,
                title(&["category axis", "category"]),
                "",
            ));
            plot.push_str(&axis(
                "valAx",
                2,
                1,
                y,
                title(&["value axis", "value"]),
                "<majorGridlines/>",
            ));
        }
        let legend = e.kid("图例").map_or(String::new(), |l| {
            let side = l.at("位置").map(str::to_owned);
            let side = side.or_else(|| l.kid("位置").map(|p| p.words()));
            let side = match side.as_deref().map(str::trim) {
                Some("top") => "t",
                Some("bottom") => "b",
                Some("left") => "l",
                _ => "r",
            };
            format!("<legend><legendPos val=\"{side}\"/></legend>")
        });
        Some(format!(
            "<chartSpace {NS}><chart>{}<plotArea>{plot}</plotArea>{legend}<plotVisOnly val=\"1\"/></chart><spPr>{}<ln w=\"9525\">{}</ln></spPr></chartSpace>",
            title(&["chart", ""]).unwrap_or_else(|| "<autoTitleDeleted val=\"1\"/>".into()),
            solid("FFFFFF"),
            solid("808080")
        ))
    }
}

/// 这一片里每一格是不是文字；空着的没有。
fn texts(sheet: &El, rows: (usize, usize), cols: (usize, usize)) -> HashMap<(usize, usize), bool> {
    let mut out = HashMap::new();
    let mut row = 0;
    for r in sheet.kid("工作表内容").iter().flat_map(|b| b.all("行")) {
        let n = index(r, "行号", ROWS).unwrap_or(row);
        row = n + r.num("跨度").unwrap_or(1.0).max(1.0) as usize;
        if !(rows.0..=rows.1).contains(&n) {
            continue;
        }
        let mut col = 0;
        for c in r.all("单元格") {
            let k = index(c, "列号", COLS).unwrap_or(col);
            col = k + 1;
            let Some(d) = c.kid("数据").filter(|_| (cols.0..=cols.1).contains(&k)) else {
                continue;
            };
            let kind = d.at("数据类型").unwrap_or("");
            // 日期放在第一列，也是名字。
            let named = match kind {
                "text" | "string" | "date" | "time" => true,
                "" | "general" => d.at("数据数值").unwrap_or("").parse::<f64>().is_err(),
                _ => false,
            };
            out.insert((n, k), named);
        }
    }
    out
}

/// 写着的字，换行、制表这些也算。
fn said(e: &El) -> String {
    let mut s = String::new();
    for k in &e.kids {
        match &*k.name {
            "文本串" => s.push_str(&k.words()),
            "换行符" => s.push('\n'),
            "制表符" => s.push('\t'),
            "空格符" => {
                let n = k.num("个数").unwrap_or(1.0).clamp(1.0, 2000.0) as usize;
                s.extend(std::iter::repeat_n(' ', n));
            }
            "句" => s.push_str(&said(k)),
            _ => {}
        }
    }
    s
}

fn alignment(e: &El) -> String {
    let words = |n: &str| e.kid(n).map(|k| k.words().trim().to_owned());
    let across = words("水平对齐方式").unwrap_or_default();
    let across = match across.as_str() {
        "justify" | "justified" => "justify",
        "center-across-selection" => "centerContinuous",
        k @ ("left" | "center" | "right" | "fill" | "distributed") => k,
        _ => "general",
    };
    let down = match words("垂直对齐方式").as_deref() {
        Some("top") => "top",
        Some("center") => "center",
        Some("justify" | "justified") => "justify",
        Some("distributed") => "distributed",
        _ => "bottom",
    };
    let turn = words("文字旋转角度").and_then(|t| t.parse::<f64>().ok());
    let turn = match turn.unwrap_or(0.0).round() as i32 {
        t @ 0..=90 => t,
        t @ -90..0 => 90 - t,
        _ => 0,
    };
    // 一个字一行往下写的。
    let stacked = words("文字方向").is_some_and(|d| d == "vertical" || d.starts_with("vert"));
    let turn = if stacked && turn == 0 { 255 } else { turn };
    let indent = words("缩进").and_then(|t| t.parse::<f64>().ok());
    format!(
        "<alignment horizontal=\"{across}\" vertical=\"{down}\" indent=\"{}\" textRotation=\"{turn}\" wrapText=\"{}\" shrinkToFit=\"{}\"/>",
        indent.unwrap_or(0.0).clamp(0.0, 250.0).round(),
        u8::from(on(e, "自动换行") == Some(true)),
        u8::from(on(e, "缩小字体填充") == Some(true))
    )
}
