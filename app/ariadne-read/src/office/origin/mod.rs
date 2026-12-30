//! OriginLab 的项目文件（`.opj`）：工作表、矩阵和笔记换成 Excel 的工作表，图形换成图表。
//!
//! 图上每个图层各画成一张和页面一样大的透明图表，按原来的位置叠在一起；
//! 双 Y 轴、几个面板的图都是这么来的。

mod curves;
mod file;

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;

use ariadne_lang::{aside, t, tf};
use encoding_rs::Encoding;
use specular_decode::DecodeError;

pub use file::sniff;
use file::{Item, Project, Window, u16_at, until_zero};

use super::grid::letters;
use super::old::{NS, Parts};
use super::xml::{Package, escape};

const BOOK: &str = "xl/workbook.xml";
const COLS: usize = 16_384;
const ROWS: usize = 1_048_576;
/// Origin 的日期从零数到 1899 年 12 月 30 日有多少天。
const DAY_ZERO: f64 = 2_415_018.0;

/// 一列里的数是什么。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Sort {
    #[default]
    Number,
    Date,
    Time,
}

/// 一列数据在工作表里怎么写。
#[derive(Clone, Default)]
struct Column {
    /// 是第几份数据。
    set: usize,
    /// 短名字，如 `A(X)`。
    short: String,
    long: String,
    units: String,
    comment: String,
    /// 数字的写法。
    code: String,
    sort: Sort,
    /// 几个字宽。
    wide: f64,
}

impl Column {
    /// 图例和轴标题里怎么叫它。
    fn said(&self) -> &str {
        if self.long.is_empty() {
            self.short.split('(').next().unwrap_or_default()
        } else {
            &self.long
        }
    }
}

/// 一列数据写在了哪儿，图要引用它。
struct Place {
    sheet: String,
    column: u32,
    /// 从第几行起，共几行。
    rows: (usize, usize),
    words: bool,
    own: Column,
}

impl Place {
    fn range(&self) -> String {
        let c = letters(self.column);
        let name = self.sheet.replace('\'', "''");
        let (from, n) = self.rows;
        escape(&format!("'{name}'!${c}${}:${c}${}", from + 1, from + n))
    }
}

/// 表格里几种样子：平常、标题、说明，再往后是各种数字写法。
#[derive(Default)]
struct Looks {
    codes: Vec<String>,
}

const PLAIN: usize = 0;
const HEAD: usize = 1;
const FAINT: usize = 2;

impl Looks {
    fn of(&mut self, code: &str) -> usize {
        if code.is_empty() {
            return PLAIN;
        }
        let known = self.codes.iter().position(|c| c == code);
        3 + known.unwrap_or_else(|| {
            self.codes.push(code.to_owned());
            self.codes.len() - 1
        })
    }

    fn write(&self) -> String {
        let (mut codes, mut xfs) = (String::new(), String::new());
        for (i, c) in self.codes.iter().enumerate() {
            let id = 170 + i;
            let _ = write!(
                codes,
                "<numFmt numFmtId=\"{id}\" formatCode=\"{}\"/>",
                escape(c)
            );
            let _ = write!(
                xfs,
                "<xf numFmtId=\"{id}\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/>"
            );
        }
        format!(
            "<styleSheet><numFmts>{codes}</numFmts>\
             <fonts><font><sz val=\"11\"/><name val=\"Calibri\"/></font><font><b/><sz val=\"11\"/><name val=\"Calibri\"/></font>\
             <font><sz val=\"11\"/><color rgb=\"FF5A6472\"/><name val=\"Calibri\"/></font></fonts>\
             <fills><fill><patternFill patternType=\"none\"/></fill><fill><patternFill patternType=\"gray125\"/></fill>\
             <fill><patternFill patternType=\"solid\"><fgColor rgb=\"FFEAEEF5\"/></patternFill></fill></fills>\
             <borders><border/></borders><cellXfs><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/>\
             <xf numFmtId=\"0\" fontId=\"1\" fillId=\"2\" borderId=\"0\"/><xf numFmtId=\"0\" fontId=\"2\" fillId=\"2\" borderId=\"0\"/>{xfs}</cellXfs></styleSheet>"
        )
    }
}

struct Maker<'a> {
    file: &'a Project<'a>,
    words: &'static Encoding,
    parts: Parts,
    looks: Looks,
    /// 写好的每一张：名字、零件、藏起来没有。
    sheets: Vec<(String, String, bool)>,
    places: HashMap<usize, Place>,
    charts: usize,
    /// 没画出来的曲线、图和图形对象。
    lost: Lost,
}

#[derive(Default)]
struct Lost {
    curves: usize,
    charts: usize,
    marks: usize,
    rows: usize,
    scale: bool,
}

pub fn convert(b: &[u8]) -> Result<Package, DecodeError> {
    if file::is_new(b) {
        let why = t!("暂不支持 Origin 2018 及更高版本的 OPJU 项目文件");
        return Err(crate::told(why));
    }
    let file = file::read(b);
    if file.sets.is_empty() && file.windows.is_empty() && file.notes.is_empty() {
        return Err(crate::broken());
    }
    let mut m = Maker {
        words: tongue(&file),
        file: &file,
        parts: Parts::default(),
        looks: Looks::default(),
        sheets: Vec::new(),
        places: HashMap::new(),
        charts: 0,
        lost: Lost::default(),
    };
    m.parts.link("", "officeDocument", BOOK);
    m.whole();
    Ok(m.finish())
}

/// 整份文件用的是哪种编码：文件里不写。
fn tongue(p: &Project<'_>) -> &'static Encoding {
    let mut all: Vec<u8> = Vec::new();
    let mut add = |b: &[u8]| {
        if all.len() < 1 << 16 && !b.is_ascii() {
            all.extend(b.iter().filter(|c| !matches!(c, 0..=8 | 14..=31)));
            all.push(b'\n');
        }
    };
    for n in &p.notes {
        add(n.text);
    }
    for w in &p.windows {
        add(title(w));
        for l in &w.layers {
            l.curves.iter().for_each(|c| add(until_zero(c.1)));
            l.marks.iter().for_each(|k| add(until_zero(k.text)));
        }
    }
    for s in &p.sets {
        add(s.home);
        for i in 0..s.count().min(200) {
            if let Item::Text(t) = s.get(i) {
                add(t);
            }
        }
    }
    specular_subs::charset::names(&all)
}

/// 窗口的长名字：后面可以跟着别的设置。
fn title<'a>(w: &Window<'a>) -> &'a [u8] {
    let own = file::name_at(w.head, 0xC3, usize::MAX);
    let end = memchr::memmem::find(own, b"@${").unwrap_or(own.len());
    &own[..end]
}

/// 数字的写法。`kind`、`digits`：曲线说明里的两个字节。
fn code(kind: u8, digits: u8) -> (String, Sort) {
    let at = usize::from(digits.wrapping_sub(0x80));
    match kind {
        0x02 | 0x12 | 0x22 | 0x32 => {
            const ALL: [&str; 11] = [
                "hh:mm",
                "hh",
                "hh:mm:ss",
                "hh:mm:ss.00",
                "hh AM/PM",
                "hh:mm AM/PM",
                "mm:ss",
                "mm:ss.00",
                "hhmm",
                "hhmmss",
                "hh:mm:ss.000",
            ];
            let code = ALL.get(at).copied().unwrap_or("hh:mm:ss");
            (code.to_owned(), Sort::Time)
        }
        0x03 | 0x13 | 0x23 | 0x33 => {
            const ALL: [&str; 21] = [
                "dd\\.mm\\.yyyy",
                "yyyy",
                "mmm d",
                "m/d",
                "d",
                "ddd",
                "ddd",
                "yyyy",
                "yy",
                "dd\\.mm\\.yyyy hh:mm",
                "dd\\.mm\\.yyyy hh:mm:ss",
                "yymmdd",
                "yymmdd hh:mm",
                "yymmdd hh:mm:ss",
                "yymmdd hhmm",
                "yymmdd hhmmss",
                "mmm",
                "mmmmm",
                "yyyy\\-mm",
                "m\\-d\\-yyyy",
                "hh:mm:ss.000",
            ];
            let code = match digits {
                0x09 => "yyyy/mm/dd hh:mm",
                0x0A => "yyyy/mm/dd hh:mm:ss",
                _ => ALL.get(at).copied().unwrap_or("yyyy/mm/dd"),
            };
            (code.to_owned(), Sort::Date)
        }
        0x00 | 0x10 | 0x20 | 0x30 | 0x09 | 0x19 | 0x29 | 0x39 => {
            // 写明几位小数的才照着写；几位有效数字的按原来的数。
            let places = match digits {
                3..=0x7F => Some(usize::from(digits - 3).min(15)),
                _ => None,
            };
            let tail = match places {
                Some(0) | None => String::new(),
                Some(n) => format!(".{}", "0".repeat(n)),
            };
            let code = match (kind >> 4, places) {
                (1, None) => "0.00E+00".to_owned(),
                (1, _) => format!("0{tail}E+00"),
                (2, None) => "##0.00E+0".to_owned(),
                (2, _) => format!("##0{tail}E+0"),
                (3, None) => "#,##0.######".to_owned(),
                (3, _) => format!("#,##0{tail}"),
                (_, None) => String::new(),
                _ => format!("0{tail}"),
            };
            (code, Sort::Number)
        }
        _ => (String::new(), Sort::Number),
    }
}

/// Origin 在字里夹着的写法：上下标、斜体、希腊字母，只留下字。`%(…)` 交给 `own`。
fn plain(s: &str, own: &dyn Fn(&str) -> String) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find(['\\', '%']) {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let open = rest.find('(').filter(|n| *n < 40);
        let end = open.and_then(|n| Some(n + closing(&rest[n..])?));
        let (Some(open), Some(end)) = (open, end) else {
            out.push_str(&rest[..1]);
            rest = &rest[1..];
            continue;
        };
        let (what, inner) = (&rest[1..open], &rest[open + 1..end]);
        let shift = |set: &str| {
            let all: String = plain(inner, own);
            let one = |c: char| set.chars().nth("0123456789+-n".find(c)?);
            all.chars().map(one).collect::<Option<_>>().unwrap_or(all)
        };
        let word: Option<String> = match (rest.as_bytes()[0], what) {
            (b'%', "") => Some(own(inner)),
            (_, "+") => Some(shift("⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻ⁿ")),
            (_, "-") => Some(shift("₀₁₂₃₄₅₆₇₈₉₊₋ₙ")),
            (_, "g") => Some(plain(inner, own).chars().map(crate::chem::greek).collect()),
            (_, "x") => u32::from_str_radix(inner.trim(), 16)
                .ok()
                .and_then(char::from_u32)
                .map(String::from),
            (_, "l" | "L") => Some(String::new()),
            (b'\\', w)
                if w.starts_with(['b', 'i', 'u', 'f', 'p', 'c', 'q', 'v', 's', 'o', '=']) =>
            {
                Some(plain(inner, own))
            }
            _ => None,
        };
        match word {
            Some(w) => {
                out.push_str(&w);
                rest = &rest[end + 1..];
            }
            None => {
                out.push_str(&rest[..1]);
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// 和开头的括号配对的在哪儿。
fn closing(s: &str) -> Option<usize> {
    let mut deep = 0;
    for (i, c) in s.char_indices() {
        match c {
            '(' => deep += 1,
            ')' => deep -= 1,
            _ => {}
        }
        if deep == 0 {
            return Some(i);
        }
    }
    None
}

impl<'a> Maker<'a> {
    fn say(&self, b: &[u8]) -> String {
        let s = self.words.decode_without_bom_handling(b).0;
        s.trim().replace("\r\n", "\n")
    }

    /// 不和别的重名，也不太长。
    fn named(&self, name: String) -> String {
        let name = if name.is_empty() { "?".into() } else { name };
        let mut own = name.clone();
        for n in 2.. {
            if self.sheets.iter().all(|s| s.0 != own) {
                break;
            }
            own = aside(&name, n.to_string());
        }
        own
    }

    fn whole(&mut self) {
        let same = |a: &[u8], b: &[u8]| a.eq_ignore_ascii_case(b);
        // 一本工作表由哪些列组成。
        let mut books: Vec<(&[u8], Vec<usize>)> = Vec::new();
        for (i, s) in self.file.sets.iter().enumerate() {
            if s.is_function() || s.home.is_empty() {
                continue;
            }
            match books.iter_mut().find(|b| same(b.0, s.home)) {
                Some(b) => b.1.push(i),
                None => books.push((s.home, vec![i])),
            }
        }
        let window = |name: &[u8]| self.file.windows.iter().position(|w| same(w.name, name));
        // 图要引用数据，所以先写数据；排列还按窗口的先后。
        let mut order: BTreeMap<(usize, usize), (String, String, bool)> = BTreeMap::new();
        for (n, (name, sets)) in books.iter().enumerate() {
            let at = window(name);
            let from = self.sheets.len();
            self.book(at.map(|i| &self.file.windows[i]), name, sets);
            let place = at.unwrap_or(self.file.windows.len() + n);
            for (k, s) in self.sheets[from..].iter().enumerate() {
                order.insert((place, k), s.clone());
            }
        }
        for (i, w) in self.file.windows.iter().enumerate() {
            if books.iter().any(|b| same(b.0, w.name)) {
                continue;
            }
            let from = self.sheets.len();
            self.graph(w);
            for (k, s) in self.sheets[from..].iter().enumerate() {
                order.insert((i, k), s.clone());
            }
        }
        let from = self.sheets.len();
        for n in &self.file.notes {
            self.note(n);
        }
        let notes = self.sheets.split_off(from);
        self.sheets = order.into_values().chain(notes).collect();
    }

    fn put(&mut self, name: String, body: String, hidden: bool) {
        let path = format!("xl/worksheets/sheet{}.xml", self.sheets.len() + 1);
        self.parts.put(&path, body);
        self.sheets.push((name, path, hidden));
    }

    /// 一本工作表，或者一本矩阵。
    fn book(&mut self, w: Option<&'a Window<'a>>, name: &[u8], sets: &[usize]) {
        let hidden = w.is_some_and(|w| w.head.get(0x69).is_some_and(|b| b & 8 != 0));
        let short = self.say(name);
        let long = w.map(|w| self.say(title(w))).unwrap_or_default();
        let whole = match long.as_str() {
            "" => short,
            l if l == short => short,
            l => aside(&short, l),
        };
        let mut leaves: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for &i in sets {
            leaves.entry(self.file.sets[i].leaf).or_default().push(i);
        }
        let many = leaves.len() > 1;
        for (leaf, sets) in leaves {
            let layer = w.and_then(|w| w.layers.get(leaf));
            let own = layer.map(|l| self.say(file::name_at(l.head, 0xD2, 32)));
            let own = own.filter(|s| !s.is_empty() && !s.contains(char::is_control));
            let name = match (many, own) {
                (false, _) => whole.clone(),
                (_, Some(o)) => format!("{whole} - {o}"),
                (_, None) => format!("{whole} - {}", leaf + 1),
            };
            let name = self.named(name);
            if self.file.sets[sets[0]].column.is_none() {
                for i in sets {
                    self.matrix(name.clone(), i, layer.map(|l| l.head), hidden);
                }
                continue;
            }
            let mut columns = Vec::new();
            for (head, more) in layer.iter().flat_map(|l| &l.curves) {
                let at = u16_at(head, 4).map_or(0, usize::from);
                let set = at.checked_sub(1).filter(|i| sets.contains(i));
                // 很早的版本不写编号，照名字找。
                let set = set.or_else(|| {
                    let name = file::name_at(head, 0x12, 12);
                    let same = |i: &&usize| self.file.sets[**i].column == Some(name);
                    sets.iter().find(same).copied()
                });
                if let Some(i) = set
                    && columns.iter().all(|c: &Column| c.set != i)
                {
                    columns.push(self.column(i, head, more));
                }
            }
            for i in sets {
                if columns.iter().all(|c| c.set != i) {
                    columns.push(self.column(i, &[], &[]));
                }
            }
            self.table(name, columns, hidden);
        }
    }

    fn column(&self, set: usize, head: &[u8], more: &[u8]) -> Column {
        let mut short = self.say(self.file.sets[set].column.unwrap_or_default());
        let role = match head.get(0x11) {
            Some(3) => "(X)",
            Some(0) => "(Y)",
            Some(5) => "(Z)",
            Some(6) => "(xEr\u{b1})",
            Some(2) => "(yEr\u{b1})",
            Some(4) => "(L)",
            _ => "",
        };
        short.push_str(role);
        // 说明：长名字、单位，再往下都是注释；后面还可能跟着别的设置。
        let own = until_zero(more);
        let end = memchr::memmem::find(own, b"@${").unwrap_or(own.len());
        let text = self.words.decode_without_bom_handling(&own[..end]).0;
        let mut lines = text.splitn(3, '\n').map(|l| {
            let l = l.trim_end_matches(['\r', '\n']);
            plain(l.trim(), &|w| format!("%({w})"))
        });
        let mut next = || lines.next().unwrap_or_default();
        let (long, units, comment) = (next(), next(), next());
        let (code, sort) = match (head.get(0x1E), head.get(0x1F)) {
            (Some(k), Some(d)) => code(*k, *d),
            _ => Default::default(),
        };
        let wide = u16_at(head, 0x4A).map_or(0.0, |w| f64::from(w) / 10.0);
        Column {
            set,
            short,
            long,
            units,
            comment,
            code,
            sort,
            wide: if wide > 0.0 {
                wide.clamp(1.0, 80.0)
            } else {
                9.0
            },
        }
    }

    /// 开头是列名、长名称、单位和注释，下面是数据。
    fn table(&mut self, name: String, columns: Vec<Column>, hidden: bool) {
        let columns = &columns[..columns.len().min(COLS)];
        let mut data = String::new();
        let mut row = 0;
        let heads = |c: &Column, i: usize| [&c.short, &c.long, &c.units, &c.comment][i].clone();
        for (i, look) in [HEAD, HEAD, FAINT, FAINT].into_iter().enumerate() {
            if row > 0 && columns.iter().all(|c| heads(c, i).is_empty()) {
                continue;
            }
            row += 1;
            let _ = write!(data, "<row r=\"{row}\">");
            for (k, c) in columns.iter().enumerate() {
                words(&mut data, k, row, look, &heads(c, i));
            }
            data.push_str("</row>");
        }
        let top = row;
        let sets: Vec<_> = columns.iter().map(|c| &self.file.sets[c.set]).collect();
        let looks: Vec<usize> = columns.iter().map(|c| self.looks.of(&c.code)).collect();
        // 末尾空着的不算。
        let filled = |s: &&file::Set<'_>| {
            let last = (0..s.count()).rev().find(|i| s.get(*i) != Item::Nothing);
            last.map_or(0, |i| i + 1)
        };
        let counts: Vec<usize> = sets.iter().map(filled).collect();
        let all = counts.iter().copied().max().unwrap_or(0);
        let shown = all.min(ROWS - top);
        self.lost.rows += all - shown;
        let mut texts = vec![false; sets.len()];
        for i in 0..shown {
            let _ = write!(data, "<row r=\"{}\">", top + i + 1);
            for (k, s) in sets.iter().enumerate() {
                match s.get(i) {
                    Item::Nothing => {}
                    Item::Number(v) => {
                        let v = match columns[k].sort {
                            Sort::Date => v - DAY_ZERO,
                            _ => v,
                        };
                        let (c, look) = (letters(k as u32), looks[k]);
                        let r = top + i + 1;
                        let _ = write!(data, "<c r=\"{c}{r}\" s=\"{look}\"><v>{v}</v></c>");
                    }
                    Item::Text(t) => {
                        texts[k] = true;
                        words(&mut data, k, top + i + 1, PLAIN, &self.say(t));
                    }
                }
            }
            data.push_str("</row>");
        }
        for (k, c) in columns.iter().enumerate() {
            let place = Place {
                sheet: name.clone(),
                column: k as u32,
                rows: (top, counts[k].min(shown)),
                words: texts[k],
                own: c.clone(),
            };
            self.places.insert(c.set, place);
        }
        let mut cols = String::new();
        for (k, c) in columns.iter().enumerate() {
            let said = [&c.short, &c.long, &c.units].map(|s| s.chars().count());
            let least = said.into_iter().max().unwrap_or(0).min(40) as f64 + 2.0;
            let points = c.wide.max(least) * 6.0;
            let n = k + 1;
            let _ = write!(cols, "<col min=\"{n}\" max=\"{n}\" points=\"{points}\"/>");
        }
        self.put(name, sheet(top, &cols, &data), hidden);
    }

    fn matrix(&mut self, name: String, set: usize, head: Option<&[u8]>, hidden: bool) {
        let s = &self.file.sets[set];
        let wide = head.and_then(|h| u16_at(h, 0x2B)).map_or(0, usize::from);
        let count = s.count();
        // 没写几列的，当作方的。
        let wide = if wide == 0 { count.isqrt() } else { wide };
        let wide = wide.clamp(1, COLS);
        let all = count.div_ceil(wide);
        let shown = all.min(ROWS);
        self.lost.rows += all - shown;
        let mut data = String::new();
        for r in 0..shown {
            let _ = write!(data, "<row r=\"{}\">", r + 1);
            for c in 0..wide {
                if let Item::Number(v) = s.get(r * wide + c) {
                    let _ = write!(
                        data,
                        "<c r=\"{}{}\"><v>{v}</v></c>",
                        letters(c as u32),
                        r + 1
                    );
                }
            }
            data.push_str("</row>");
        }
        let cols = format!("<col min=\"1\" max=\"{wide}\" points=\"60\"/>");
        self.put(name, sheet(0, &cols, &data), hidden);
    }

    fn note(&mut self, n: &file::Note<'_>) {
        let text = self.say(n.text);
        if text.is_empty() {
            return;
        }
        let name = match n.log {
            true => t!("结果日志").to_owned(),
            false => self.say(n.name),
        };
        let mut data = String::new();
        for (i, l) in text.lines().take(ROWS).enumerate() {
            let _ = write!(data, "<row r=\"{}\">", i + 1);
            words(&mut data, 0, i + 1, PLAIN, l);
            data.push_str("</row>");
        }
        let name = self.named(name);
        self.put(
            name,
            sheet(0, "<col min=\"1\" max=\"1\" points=\"520\"/>", &data),
            false,
        );
    }

    fn finish(mut self) -> Package {
        let mut sheets = String::new();
        for (name, path, hidden) in &self.sheets {
            let id = self.parts.link(BOOK, "worksheet", path);
            let state = if *hidden { "hidden" } else { "visible" };
            let _ = write!(
                sheets,
                "<sheet name=\"{}\" state=\"{state}\" r:id=\"{id}\"/>",
                escape(name)
            );
        }
        self.parts.put("xl/styles.xml", self.looks.write());
        self.parts.link(BOOK, "styles", "xl/styles.xml");
        self.parts.put(
            BOOK,
            format!("<workbook {NS}><workbookPr/><sheets>{sheets}</sheets></workbook>"),
        );
        let l = &self.lost;
        let mut told = Vec::new();
        if l.rows > 0 {
            told.push(tf!("表格较长，其余 {n} 行未显示", n = l.rows));
        }
        if l.charts > 0 {
            told.push(tf!("{n} 个图表未显示", n = l.charts));
        }
        if l.curves > 0 {
            told.push(tf!("{n} 条曲线未显示", n = l.curves));
        }
        if l.marks > 0 {
            told.push(tf!("{n} 个图形未显示", n = l.marks));
        }
        if l.scale {
            told.push(t!("部分坐标轴的刻度类型不受支持，已按线性刻度显示").to_owned());
        }
        if self.file.enclosed > 0 {
            told.push(tf!("{n} 个嵌入对象未显示", n = self.file.enclosed));
        }
        self.parts.lacks = told;
        self.parts.skipped = usize::from(self.file.torn);
        self.parts.finish()
    }
}

fn words(out: &mut String, column: usize, row: usize, look: usize, s: &str) {
    if s.is_empty() && look == PLAIN {
        return;
    }
    let _ = write!(
        out,
        "<c r=\"{}{row}\" s=\"{look}\" t=\"str\"><v>{}</v></c>",
        letters(column as u32),
        escape(s)
    );
}

/// 一张工作表，开头 `top` 行一直看得见。
fn sheet(top: usize, cols: &str, data: &str) -> String {
    let pane = match top {
        0 => String::new(),
        n => format!("<pane xSplit=\"0\" ySplit=\"{n}\" state=\"frozen\"/>"),
    };
    format!(
        "<worksheet {NS}><sheetViews><sheetView breaks=\"1\">{pane}</sheetView></sheetViews>\
         <sheetFormatPr defaultColPoints=\"54\" defaultRowHeight=\"15\"/><cols>{cols}</cols><sheetData>{data}</sheetData></worksheet>"
    )
}

#[cfg(test)]
mod tests;
