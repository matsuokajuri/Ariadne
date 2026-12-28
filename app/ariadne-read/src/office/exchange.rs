//! DIF 和 SYLK（`.slk`）：电子表格之间互相搬数据的老格式，都是文本。
//!
//! DIF 只有数据，一行一行摆出来。SYLK 还记着数字格式、对齐、边框、字体、列宽和公式，照着画；
//! 公式写成 R1C1，换成平常的 A1。只写了公式、没写结果的，和 Excel 文件一样自己算。

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use icu_normalizer::ComposingNormalizerBorrowed;
use specular_core::Source;
use specular_decode::{Format, Result, Session};

use super::csv::{HIGH, WIDE, rough};
use super::formula::Formula;
use super::grid::{
    Across, Book, Cell, Column, Down, Edge, Face, Fill, Phrase, Row, Style, Tab, Value, Written,
    letters,
};
use super::records::extent;
use super::xlsx::PALETTE;
use crate::page::session;

/// 最多认多少列、多少行、多少格，写错的行号列号不能把内存占满。
const MOST: (u32, u32) = (16_384, 1_048_576);
const MOST_CELLS: usize = 4_000_000;

fn after_mark(b: &[u8]) -> &[u8] {
    b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(b)
}

/// 前几行没有空格，逐字符合才算：叫 `.dif` 的还有 DV 录像。
fn is_dif(b: &[u8]) -> bool {
    let head = after_mark(b);
    let mut lines = head[..head.len().min(64)]
        .split(|c| matches!(c, b'\r' | b'\n'))
        .map(<[u8]>::trim_ascii)
        .filter(|l| !l.is_empty());
    lines
        .next()
        .is_some_and(|l| l.eq_ignore_ascii_case(b"TABLE"))
        && lines.next().is_some_and(|l| l.starts_with(b"0,"))
}

fn is_slk(b: &[u8]) -> bool {
    after_mark(b).starts_with(b"ID;")
}

/// 内容是这两种格式的才打开。
pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let b = source.bytes();
    let read: fn(&str) -> Sheet = if is_dif(b) {
        dif
    } else if is_slk(b) {
        sylk
    } else {
        return None;
    };
    Some(show(source, read))
}

fn show(source: &Arc<Source>, read: fn(&str) -> Sheet) -> Result<Arc<dyn Session>> {
    let text = crate::plain::source_file(source, false)?.head_text(usize::MAX);
    let mut sheet = read(&text);
    if sheet.tab.rows.is_empty() {
        return Err(crate::told(t!("表格为空")));
    }
    sheet.tab.name = source
        .path()
        .file_stem()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let rows = sheet.tab.rows.last().map_or(0, |r| r.n + 1);
    let columns = (sheet.tab.rows.iter())
        .filter_map(|r| r.cells.last())
        .map(|c| c.col as usize + 1)
        .max()
        .unwrap_or(0);
    sheet.tab.lay_out(&sheet.styles, (0, 0), &[]);
    let mut book = Book::of(vec![sheet.tab]);
    book.styles = sheet.styles;
    book.old_mac = sheet.old_mac;
    book.about = extent(sheet.kind, rows, columns);
    session(Arc::new(book.into_pages()), Arc::clone(source), Format::Csv)
}

struct Sheet {
    kind: &'static str,
    tab: Tab,
    styles: Vec<Style>,
    old_mac: bool,
}

fn plain() -> Style {
    Style {
        down: Down::Middle,
        code: "General".into(),
        ..Style::default()
    }
}

fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.split('\n')
        .flat_map(|l| l.strip_suffix('\r').unwrap_or(l).split('\r'))
}

fn phrase(s: &str) -> Value {
    if s.is_empty() {
        Value::Blank
    } else {
        Value::Text(Arc::new(Phrase::plain(s)))
    }
}

/// 没写列宽的，按里面的字估计。
fn widen(widths: &mut BTreeMap<u32, f64>, col: u32, text: &str) {
    let size = f64::from(Style::default().face.size);
    let long = text
        .lines()
        .map(|l| l.chars().take(300).map(rough).sum::<f64>())
        .fold(0.0, f64::max);
    let w = widths.entry(col).or_insert(54.0);
    *w = w.max((long * size + 9.0).min(WIDE));
}

// ---- DIF ----

/// 带引号的字从 `first` 起，可能有好几行，里面的引号写两遍。
fn quoted<'a>(
    first: &'a str,
    rest: &mut std::iter::Peekable<impl Iterator<Item = &'a str>>,
) -> String {
    let Some(body) = first.trim_end().strip_prefix('"') else {
        return first.trim_end().to_owned();
    };
    let mut out = body.to_owned();
    // 引号成对，末尾那个才是结束。
    let ends = |s: &str| s.chars().rev().take_while(|c| *c == '"').count() % 2 == 1;
    while !ends(&out) {
        // 忘了写后一半引号的，到下一个数据为止。
        let next = rest.next_if(|l| {
            let head = l.split(',').next().unwrap_or("").trim();
            !matches!(head, "-1" | "0" | "1") || !l.contains(',')
        });
        let Some(next) = next else {
            return out.replace("\"\"", "\"");
        };
        out.push('\n');
        out.push_str(next.trim_end());
    }
    out.pop();
    out.replace("\"\"", "\"")
}

fn dif(text: &str) -> Sheet {
    let mut l = lines(text).peekable();
    let mut labels: BTreeMap<(u32, u32), String> = BTreeMap::new();
    // 表头：名字、两个数、一段字，三行一项。
    while let Some(topic) = l.next() {
        let numbers = l.next().unwrap_or_default();
        let words = l.next().map(|w| quoted(w, &mut l)).unwrap_or_default();
        let topic = topic.trim().to_ascii_uppercase();
        if topic == "DATA" {
            break;
        }
        // 第几列的名字，第几行。
        if topic == "LABEL" && !words.is_empty() {
            let mut n = numbers
                .split(',')
                .map(|n| n.trim().parse::<u32>().unwrap_or(0));
            let (col, line) = (n.next().unwrap_or(0), n.next().unwrap_or(0));
            if (1..=MOST.0).contains(&col) && line < 16 {
                labels.insert((line.max(1), col - 1), words);
            }
        }
    }
    let mut rows: Vec<Vec<Value>> = Vec::new();
    let mut widths = BTreeMap::new();
    let mut count = 0;
    while let Some(head) = l.next() {
        let Some((kind, number)) = head.split_once(',') else {
            continue;
        };
        let (kind, number) = (kind.trim(), number.trim());
        let Some(what) = l.next() else { break };
        let value = match kind {
            "-1" if what.trim().eq_ignore_ascii_case("BOT") => {
                rows.push(Vec::new());
                continue;
            }
            "-1" => break,
            "0" => match what.trim().to_ascii_uppercase().as_str() {
                "TRUE" => Value::Bool(true),
                "FALSE" => Value::Bool(false),
                "NA" => Value::Error("#N/A".into()),
                "ERROR" => Value::Error("#VALUE!".into()),
                _ => number
                    .parse()
                    .map_or_else(|_| phrase(number), Value::Number),
            },
            _ => phrase(&quoted(what, &mut l)),
        };
        if rows.is_empty() {
            rows.push(Vec::new());
        }
        let Some(row) = rows.last_mut() else { break };
        if row.len() >= MOST.0 as usize || count >= MOST_CELLS {
            continue;
        }
        let col = row.len() as u32;
        match &value {
            Value::Text(t) => widen(&mut widths, col, &t.text),
            Value::Number(_) => widen(&mut widths, col, number),
            _ => {}
        }
        row.push(value);
        count += 1;
    }
    let above = labels.keys().next_back().map_or(0, |k| k.0);
    let mut out: Vec<Row> = Vec::new();
    for ((line, col), words) in labels {
        widen(&mut widths, col, &words);
        let n = line - 1;
        if out.last().is_none_or(|r| r.n != n) {
            out.push(Row {
                n,
                ..Row::default()
            });
        }
        if let Some(r) = out.last_mut() {
            r.cells.push(Cell {
                col,
                style: 1,
                value: phrase(&words),
            });
        }
    }
    out.extend(rows.into_iter().enumerate().map(|(i, r)| {
        Row {
            n: i as u32 + above,
            cells: (r.into_iter().enumerate())
                .map(|(c, value)| Cell {
                    col: c as u32,
                    style: 0,
                    value,
                })
                .collect(),
            ..Row::default()
        }
    }));
    let base = Style {
        wrap: true,
        ..plain()
    };
    let mut head = base.clone();
    head.face = Arc::new(Face {
        bold: true,
        ..Face::default()
    });
    Sheet {
        kind: "DIF",
        tab: Tab {
            rows: out,
            columns: columns(&widths, &BTreeMap::new()),
            default_width: 54.0,
            default_height: HIGH,
            frozen: (above, 0),
            lines: true,
            zeros: true,
            ..Tab::default()
        },
        styles: vec![base, head],
        old_mac: false,
    }
}

fn columns(widths: &BTreeMap<u32, f64>, styles: &BTreeMap<u32, u32>) -> Vec<Column> {
    let mut all: Vec<u32> = widths.keys().chain(styles.keys()).copied().collect();
    all.sort_unstable();
    all.dedup();
    let one = |c| Column {
        first: c,
        last: c,
        width: widths.get(&c).copied(),
        hidden: widths.get(&c) == Some(&0.0),
        style: styles.get(&c).copied(),
    };
    all.into_iter().map(one).collect()
}

// ---- SYLK ----

/// 一条记录的各项：分号隔开，字里的分号写两遍。
fn fields(line: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut c = line.chars().peekable();
    while let Some(ch) = c.next() {
        if ch == ';' && c.next_if_eq(&';').is_none() {
            out.push(String::new());
        } else if let Some(f) = out.last_mut() {
            f.push(ch);
        }
    }
    out
}

/// ISO 6937 的右半边，从 0x21 起；老文件里 `ESC N` 后面跟着的字。
const MORE: &str = "¡¢£$¥#§¤‘“«←↑→↓°±²³×µ¶·÷’”»¼½¾¿\u{0}\u{300}\u{301}\u{302}\u{303}\u{304}\u{306}\u{307}\u{308}\u{0}\u{30A}\u{327}\u{0}\u{30B}\u{328}\u{30C}―¹®©™♪¬¦\u{0}\u{0}\u{0}\u{0}⅛⅜⅝⅞ΩÆĐªĦ\u{0}ĲĿŁØŒºÞŦŊŉĸæđðħıĳŀłøœßþŧŋ";

/// 字里写成 `ESC` 的：换行、带重音的字母。
fn unescaped(s: &str) -> String {
    if !s.contains('\u{1B}') {
        return s.to_owned();
    }
    let mut out = String::new();
    let mut c = s.chars();
    while let Some(ch) = c.next() {
        if ch != '\u{1B}' {
            out.push(ch);
            continue;
        }
        match c.next() {
            Some('N') => {
                let one = c.next().and_then(|x| {
                    let i = (x as usize).checked_sub(0x21)?;
                    MORE.chars().nth(i).filter(|m| *m != '\0')
                });
                match one {
                    // 重音写在字母前面。
                    Some(m @ '\u{300}'..='\u{36F}') => {
                        out.extend(c.next());
                        out.push(m);
                    }
                    Some(m) => out.push(m),
                    None => {}
                }
            }
            // 一个字节拆成两半：0x20 加高四位，0x30 加低四位。
            Some(a @ ' '..='/') => {
                if let Some(b @ '0'..='?') = c.next() {
                    let byte = ((a as u8 - 0x20) << 4) | (b as u8 - 0x30);
                    match byte {
                        b'\n' => out.push('\n'),
                        0..=0x1F => {}
                        b => out.push_str(&encoding_rs::WINDOWS_1252.decode(&[b]).0),
                    }
                }
            }
            _ => {}
        }
    }
    ComposingNormalizerBorrowed::new_nfc()
        .normalize(&out)
        .into_owned()
}

/// 一格（一列、一行）的样子。
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
struct Look {
    code: String,
    across: u8,
    bold: bool,
    italic: bool,
    shade: bool,
    /// 左、上、右、下。
    edges: [bool; 4],
    font: Option<usize>,
}

/// `F;FF2R`：种类、几位小数、怎么对齐。
fn number_code(f: &str) -> (Option<String>, u8) {
    let mut c = f.chars();
    let kind = c.next().unwrap_or('D');
    let digits: String = c.clone().take_while(|c| c.is_ascii_digit()).collect();
    let across = c.find(|c| !c.is_ascii_digit()).unwrap_or('D');
    let n = digits.parse::<usize>().unwrap_or(0).min(30);
    let tail = match n {
        0 => String::new(),
        n => format!(".{}", "0".repeat(n)),
    };
    let code = match kind {
        'F' => Some(format!("0{tail}")),
        'C' => Some(format!("#,##0{tail}")),
        '$' => Some(format!("\"$\"#,##0{tail}")),
        '%' => Some(format!("0{tail}%")),
        'E' => Some(format!("0{tail}E+00")),
        'G' => Some("General".to_owned()),
        _ => None,
    };
    (code, across as u8)
}

#[derive(Default)]
struct Reader {
    cells: BTreeMap<(u32, u32), Value>,
    formulas: BTreeMap<(u32, u32), String>,
    looks: BTreeMap<(u32, u32), Look>,
    row_looks: BTreeMap<u32, Look>,
    column_looks: BTreeMap<u32, Look>,
    heights: BTreeMap<u32, f64>,
    /// 写明了的列宽，和按字估计的。
    widths: BTreeMap<u32, f64>,
    guessed: BTreeMap<u32, f64>,
    default_width: Option<f64>,
    default_height: Option<f64>,
    default: Look,
    codes: Vec<String>,
    fonts: Vec<Face>,
    hide_lines: bool,
    hide_zeros: bool,
    show_formulas: bool,
    old_mac: bool,
    /// 现在说的是哪一格，从 1 数起；后面的记录没写的就接着用。
    x: u32,
    y: u32,
}

/// 几个字宽是多少点。
fn chars_wide(n: f64) -> f64 {
    if n <= 0.0 {
        0.0
    } else {
        (n * 7.0 + 5.0) * 0.75
    }
}

impl Reader {
    fn go(&mut self, f: &str) {
        let n = f.get(1..).and_then(|n| n.trim().parse::<u32>().ok());
        match (f.as_bytes().first(), n) {
            (Some(b'X'), Some(n)) => self.x = n,
            (Some(b'Y'), Some(n)) => self.y = n,
            _ => {}
        }
    }

    /// 现在这一格，从 0 数起。
    fn at(&self) -> Option<(u32, u32)> {
        let here = (self.y.checked_sub(1)?, self.x.checked_sub(1)?);
        (here.0 < MOST.1 && here.1 < MOST.0).then_some(here)
    }

    fn cell(&mut self, all: &[String]) {
        for f in all {
            self.go(f);
        }
        let Some(at) = self.at() else { return };
        // 和另一格写着一样的公式：那一格在哪儿。
        let mut same: (Option<u32>, Option<u32>, bool) = (None, None, false);
        for f in all {
            let Some(kind) = f.chars().next() else {
                continue;
            };
            let rest = &f[kind.len_utf8()..];
            match kind {
                'K' if self.cells.len() < MOST_CELLS || self.cells.contains_key(&at) => {
                    let value = value(rest);
                    match &value {
                        Value::Text(t) => widen(&mut self.guessed, at.1, &t.text),
                        Value::Number(_) => widen(&mut self.guessed, at.1, rest),
                        _ => {}
                    }
                    self.cells.insert(at, value);
                }
                'E' => {
                    self.formulas.insert(at, rest.to_owned());
                }
                'S' if rest.is_empty() => same.2 = true,
                'R' => same.0 = rest.trim().parse().ok(),
                'C' => same.1 = rest.trim().parse().ok(),
                _ => {}
            }
        }
        if let (Some(r), Some(c), true) = same
            && let Some(e) = self.formulas.get(&(r.wrapping_sub(1), c.wrapping_sub(1)))
        {
            let e = e.clone();
            self.formulas.insert(at, e);
        }
    }

    /// 样子：可以是一格的、一整行一整列的，也可以是全部的。
    fn format(&mut self, all: &[String]) {
        let mut look = Look::default();
        let (mut coded, mut style) = (None, false);
        let (mut row, mut column, mut placed) = (None, None, false);
        let mut height = None;
        for f in all {
            let Some(kind) = f.chars().next() else {
                continue;
            };
            let rest = &f[kind.len_utf8()..];
            let number = rest.trim().parse::<u32>().ok();
            match kind {
                'X' | 'Y' => {
                    self.go(f);
                    placed = true;
                }
                'R' => row = number,
                'C' => column = number,
                'P' => coded = number.map(|n| n as usize),
                'F' | 'D' => {
                    let (code, across) = number_code(rest);
                    if kind == 'D' {
                        // 默认的列宽写在最后。
                        let wide = rest.trim_start_matches(|c: char| !c.is_ascii_digit());
                        let wide = wide.trim_start_matches(|c: char| c.is_ascii_digit());
                        let wide = wide.trim_start_matches(|c: char| !c.is_ascii_digit());
                        self.default_width = wide.trim().parse().ok().map(chars_wide);
                    }
                    if let Some(c) = code {
                        look.code = c;
                    }
                    look.across = across;
                    style = true;
                }
                'S' => {
                    style = true;
                    let mut c = rest.chars().peekable();
                    while let Some(ch) = c.next() {
                        match ch {
                            'I' => look.italic = true,
                            'D' => look.bold = true,
                            'S' => look.shade = true,
                            'L' => look.edges[0] = true,
                            'T' => look.edges[1] = true,
                            'R' => look.edges[2] = true,
                            'B' => look.edges[3] = true,
                            'M' => {
                                let mut n = 0usize;
                                while let Some(d) = c.peek().and_then(|c| c.to_digit(10)) {
                                    n = (n * 10 + d as usize).min(100_000);
                                    c.next();
                                }
                                // 和老的 Excel 文件一样，没有第 4 号。
                                look.font = Some(if n > 4 { n - 1 } else { n });
                            }
                            _ => {}
                        }
                    }
                }
                'W' => {
                    let mut n = rest
                        .split_whitespace()
                        .filter_map(|n| n.parse::<f64>().ok());
                    if let (Some(a), Some(b), Some(w)) = (n.next(), n.next(), n.next()) {
                        let last = b.min(f64::from(MOST.0)) as u32;
                        for c in (a.max(1.0) as u32)..=last {
                            self.widths.insert(c - 1, chars_wide(w));
                        }
                    }
                }
                'M' => height = rest.trim().parse::<f64>().ok().map(|h| h / 20.0),
                'G' if rest.is_empty() => self.hide_lines = true,
                'Z' if rest.is_empty() => self.hide_zeros = true,
                'E' if rest.is_empty() => self.show_formulas = true,
                _ => {}
            }
        }
        // 写了第几号格式的，比“几位小数”更准。
        if let Some(c) = coded.and_then(|i| self.codes.get(i))
            && (c != "General" || look.code.is_empty())
        {
            look.code.clone_from(c);
            style = true;
        }
        let within = |n: &u32, most: u32| (1..=most).contains(n);
        if let Some(r) = row.filter(|r| within(r, MOST.1)) {
            if let Some(h) = height {
                self.heights.insert(r - 1, h);
            }
            if style {
                self.row_looks.insert(r - 1, look);
            }
        } else if let Some(c) = column.filter(|c| within(c, MOST.0)) {
            if style {
                self.column_looks.insert(c - 1, look);
            }
        } else if placed {
            if let Some(at) = self.at().filter(|_| style && self.looks.len() < MOST_CELLS) {
                self.looks.insert(at, look);
            }
        } else if style || height.is_some() {
            self.default = look;
            self.default_height = height.or(self.default_height);
        }
    }

    /// 数字格式和字体的清单。
    fn palette(&mut self, all: &[String]) {
        let mut face = None;
        for f in all {
            let Some(kind) = f.chars().next() else {
                continue;
            };
            let rest = &f[kind.len_utf8()..];
            match (kind, &mut face) {
                ('P', _) => self.codes.push(unescaped(rest)),
                ('F' | 'E', None) => {
                    face = Some(Face {
                        name: unescaped(rest).into(),
                        ..Face::default()
                    });
                }
                ('M', Some(f)) => {
                    if let Ok(n) = rest.parse::<f32>() {
                        f.size = (n / 20.0).clamp(1.0, 409.0);
                    }
                }
                ('S', Some(f)) => {
                    f.bold = rest.contains('B');
                    f.italic = rest.contains('I');
                    f.underline = rest.contains('U');
                    f.strike = rest.contains('S');
                }
                // 比老的 Excel 文件里的号多一。
                ('L', Some(f)) => {
                    let i = rest.parse::<usize>().ok().and_then(|i| i.checked_sub(9));
                    if let Some(c) = i.and_then(|i| PALETTE.get(i)) {
                        let [_, r, g, b] = c.to_be_bytes();
                        f.color = [r, g, b, 255];
                        f.auto = i == Some(0);
                    }
                }
                _ => {}
            }
        }
        self.fonts.extend(face);
    }

    fn style(&self, look: &Look) -> Style {
        let mut face = (look.font.or(Some(0)))
            .and_then(|i| self.fonts.get(i))
            .cloned()
            .unwrap_or_default();
        face.bold |= look.bold;
        face.italic |= look.italic;
        let line = Some(Edge::thin([0, 0, 0, 255]));
        Style {
            code: match look.code.as_str() {
                "" => "General".into(),
                c => c.into(),
            },
            across: match look.across {
                b'L' => Across::Left,
                b'C' => Across::Center,
                b'R' => Across::Right,
                b'X' => Across::Fill,
                _ => Across::General,
            },
            face: Arc::new(face),
            fill: look.shade.then_some(Fill::Solid([217, 217, 217, 255])),
            edges: look.edges.map(|on| line.filter(|_| on)),
            ..plain()
        }
    }

    fn finish(mut self) -> Sheet {
        let mut styles = Vec::new();
        let mut known: HashMap<Look, u32> = HashMap::new();
        let mut number = |l: &Look, r: &Reader| {
            *known.entry(l.clone()).or_insert_with(|| {
                styles.push(r.style(l));
                styles.len() as u32 - 1
            })
        };
        number(&self.default, &self);
        let mut formulas = Vec::new();
        for (at, e) in std::mem::take(&mut self.formulas) {
            let text = a1(&e, at);
            // 只有公式，没有结果。
            if let std::collections::btree_map::Entry::Vacant(v) = self.cells.entry(at) {
                v.insert(Value::Formula(Arc::new(Formula::new(&text, at))));
            }
            formulas.push(Written {
                at,
                text: text.into(),
                home: at,
            });
        }
        let mut spots: Vec<(u32, u32)> = (self.cells.keys())
            .chain(self.looks.keys())
            .copied()
            .collect();
        spots.sort_unstable();
        spots.dedup();
        let mut cells = std::mem::take(&mut self.cells);
        let mut rows: Vec<Row> = Vec::new();
        let start = |n: u32| Row {
            n,
            height: self.heights.get(&n).map(|h| *h as f32),
            hidden: self.heights.get(&n) == Some(&0.0),
            ..Row::default()
        };
        for at in spots {
            if rows.last().is_none_or(|r| r.n != at.0) {
                rows.push(start(at.0));
            }
            let look = (self.looks.get(&at))
                .or_else(|| self.row_looks.get(&at.0))
                .or_else(|| self.column_looks.get(&at.1))
                .unwrap_or(&self.default);
            let style = number(look, &self);
            if let Some(r) = rows.last_mut() {
                r.cells.push(Cell {
                    col: at.1,
                    style,
                    value: cells.remove(&at).unwrap_or(Value::Blank),
                });
            }
        }
        // 只写了高度或者整行样子的，夹在中间也要算上。
        let last = rows.last().map_or(0, |r| r.n);
        for n in self.heights.keys().chain(self.row_looks.keys()) {
            if *n < last
                && let Err(i) = rows.binary_search_by_key(n, |r| r.n)
            {
                rows.insert(i, start(*n));
            }
        }
        for r in &mut rows {
            r.style = self.row_looks.get(&r.n).map(|l| number(l, &self));
        }
        let column_styles: BTreeMap<u32, u32> = (self.column_looks.iter())
            .map(|(c, l)| (*c, number(l, &self)))
            .collect();
        // 写明了默认宽度的，听它的。
        let mut widths = match self.default_width {
            Some(_) => BTreeMap::new(),
            None => std::mem::take(&mut self.guessed),
        };
        widths.extend(&self.widths);
        Sheet {
            kind: "SYLK",
            tab: Tab {
                rows,
                columns: columns(&widths, &column_styles),
                default_width: self.default_width.filter(|w| *w > 0.0).unwrap_or(54.0),
                default_height: (self.default_height.filter(|h| *h > 0.0)).unwrap_or(HIGH),
                lines: !self.hide_lines,
                zeros: !self.hide_zeros,
                source: self.show_formulas,
                formulas,
                ..Tab::default()
            },
            styles,
            old_mac: self.old_mac,
        }
    }
}

fn value(k: &str) -> Value {
    let k = k.trim_end();
    if let Some(s) = k.strip_prefix('"') {
        return phrase(&unescaped(s.strip_suffix('"').unwrap_or(s)));
    }
    match k {
        "" => Value::Blank,
        "TRUE" => Value::Bool(true),
        "FALSE" => Value::Bool(false),
        k if k.starts_with('#') => Value::Error(k.into()),
        k => k
            .parse()
            .map_or_else(|_| phrase(&unescaped(k)), Value::Number),
    }
}

/// R1C1 写的公式换成 A1 的；`at` 是写在哪一格。
fn a1(f: &str, at: (u32, u32)) -> String {
    let b = f.as_bytes();
    let mut out = String::with_capacity(f.len());
    let mut i = 0;
    let mut quote = None;
    while i < b.len() {
        let c = b[i];
        if let Some(q) = quote {
            if c == q {
                quote = None;
            }
        } else if matches!(c, b'"' | b'\'') {
            quote = Some(c);
        } else if (i == 0 || !is_word(b[i - 1]))
            && let Some((text, n)) = place(&b[i..], at)
        {
            out.push_str(&text);
            i += n;
            continue;
        }
        // 一个字可能有好几个字节，整个搬。
        let n = f[i..].chars().next().map_or(1, char::len_utf8);
        out.push_str(&f[i..i + n]);
        i += n;
    }
    out
}

fn is_word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'\\' | b'?' | 0x80..)
}

/// 开头是不是 `R1C1`、`R[-1]C`、`R3`、`C[2]` 这样的一处；换成什么，占几个字节。
fn place(b: &[u8], at: (u32, u32)) -> Option<(String, usize)> {
    /// 字母后面的数：没有就是自己这一行（列），方括号里的是差几个。
    fn part(b: &[u8], own: u32, most: u32) -> Option<(u32, bool, usize)> {
        let long = |b: &[u8]| b.iter().take_while(|c| c.is_ascii_digit()).count();
        let number = |b: &[u8]| str::from_utf8(b).ok()?.parse::<i64>().ok();
        if b.first() == Some(&b'[') {
            let end = b.iter().position(|c| *c == b']')?;
            let n = i64::from(own) + number(&b[1..end])?;
            // 走出表格的，Excel 从另一头接着数。
            let n = n.rem_euclid(i64::from(most));
            return Some((u32::try_from(n).ok()?, false, end + 1));
        }
        let n = long(b);
        if n == 0 {
            return Some((own, false, 0));
        }
        let v = u32::try_from(number(&b[..n])?).ok()?.checked_sub(1)?;
        (v < most).then_some((v, true, n))
    }
    let row = b.first().filter(|c| c.eq_ignore_ascii_case(&b'R'));
    let row = row.and_then(|_| part(&b[1..], at.0, MOST.1));
    let mut n = row.map_or(0, |r| r.2 + 1);
    let column = b.get(n).filter(|c| c.eq_ignore_ascii_case(&b'C'));
    let column = column.and_then(|_| part(&b[n + 1..], at.1, MOST.0));
    n += column.map_or(0, |c| c.2 + 1);
    if n == 0 || b.get(n).is_some_and(|c| is_word(*c) || *c == b'(') {
        return None;
    }
    let fixed = |f: bool| if f { "$" } else { "" };
    let column = column.map(|(c, f, _)| format!("{}{}", fixed(f), letters(c)));
    let row = row.map(|(r, f, _)| format!("{}{}", fixed(f), r + 1));
    let text = match (row, column) {
        (Some(r), Some(c)) => format!("{c}{r}"),
        // 整行、整列；后面写着 `:` 的，另一头自己会来。
        (Some(one), None) | (None, Some(one)) => {
            format!("{one}:{one}")
        }
        (None, None) => return None,
    };
    Some((text, n))
}

fn sylk(text: &str) -> Sheet {
    let mut r = Reader::default();
    for line in lines(text) {
        let line = line.trim_start();
        let all = fields(line);
        let Some((kind, all)) = all.split_first() else {
            continue;
        };
        match kind.trim_end() {
            "C" => r.cell(all),
            "F" => r.format(all),
            "P" => r.palette(all),
            // 日期从 1904 年数起。
            "O" => r.old_mac |= all.iter().any(|f| f == "V4"),
            "E" => break,
            _ => {}
        }
    }
    r.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 一行里各格的字；数字照格式写。
    fn said(s: &Sheet, r: u32) -> Vec<String> {
        let row = s.tab.rows.iter().find(|x| x.n == r).unwrap();
        let mut out = vec![String::new(); row.cells.last().map_or(0, |c| c.col as usize + 1)];
        for c in &row.cells {
            let code = &s.styles[c.style as usize].code;
            out[c.col as usize] = match &c.value {
                Value::Blank => String::new(),
                Value::Number(v) => super::super::format::show(*v, code, s.old_mac).text,
                Value::Text(t) => t.text.to_string(),
                Value::Bool(b) => b.to_string(),
                Value::Error(e) => e.to_string(),
                Value::Formula(f) => format!("={}", f.text),
            };
        }
        out
    }

    fn look(s: &Sheet, r: u32, c: u32) -> &Style {
        let row = s.tab.rows.iter().find(|x| x.n == r).unwrap();
        &s.styles[row.cell(c).unwrap().style as usize]
    }

    #[test]
    fn told_by_their_first_lines() {
        assert!(is_dif(b"TABLE\r\n0,1\r\n\"EXCEL\"\r\n"));
        assert!(is_dif(b"\xEF\xBB\xBFtable\n0,1\n"));
        assert!(!is_dif(b"TABLE of contents\n1. Intro\n"));
        // DV 录像也叫 .dif。
        assert!(!is_dif(&[0x1F, 7, 0, 0x3F, 0x78, 0x78, 0x78]));
        assert!(is_slk(b"ID;PWXL;N;E\r\n"));
        assert!(!is_slk(b"ID,Name\n1,a\n"));
    }

    #[test]
    fn dif_rows_and_kinds() {
        let s = dif("TABLE\n0,1\n\"T\"\nVECTORS\n0,3\n\"\"\nTUPLES\n0,3\n\"\"\n\
                     LABEL\n2,1\n\"Price\"\nDATA\n0,0\n\"\"\n\
                     -1,0\nBOT\n1,0\n\"a \"\"b\"\"\"\n0,1.50\nV\n0,0\nNA\n\
                     -1,0\nBOT\n1,0\nplain\n0,1\nTRUE\n0,0\nERROR\n\
                     -1,0\nBOT\n1,0\n\"two\nlines\"\n1,0\n\"\"\n0,2\nV\n-1,0\nEOD\n");
        assert_eq!(said(&s, 0), ["", "Price"]);
        assert_eq!(said(&s, 1), ["a \"b\"", "1.5", "#N/A"]);
        assert_eq!(said(&s, 2), ["plain", "true", "#VALUE!"]);
        assert_eq!(said(&s, 3), ["two\nlines", "", "2"]);
        assert_eq!(s.tab.frozen, (1, 0));
        // 少了后一半引号的，不会把后面的数据吞掉。
        let s =
            dif("TABLE\n0,1\n\"\"\nDATA\n0,0\n\"\"\n-1,0\nBOT\n1,0\n\"5 inch\n0,7\nV\n-1,0\nEOD\n");
        assert_eq!(said(&s, 0), ["5 inch", "7"]);
        // 断在半路。
        let s = dif("TABLE\n0,1\n\"\"\nDATA\n0,0\n\"\"\n-1,0\nBOT\n1,0\n\"x\"\n0,7");
        assert_eq!(said(&s, 0), ["x"]);
    }

    #[test]
    fn sylk_values_and_formats() {
        let s = sylk(
            "ID;PWXL;N;E\r\nP;PGeneral\r\nP;P0.00\r\nP;Pyyyy/m/d;;@\r\n\
             P;FArial;M200;L9\r\nP;FArial;M200;L9\r\nP;FArial;M200;L9\r\nP;FArial;M200;L9\r\n\
             P;ETimes;M480;SBI;L11\r\n\
             F;P0;DG0G8;M300\r\nF;W1 1 20\r\nF;W3 3 0\r\nF;M600;R2\r\n\
             C;Y1;X1;K\"a;;b \"\"c\"\r\nC;X2;K1234.5\r\nC;X3;KTRUE\r\nC;X4;K#DIV/0!\r\n\
             F;P1;FF2G;SM5;Y2;X1\r\nC;K0.126\r\nF;P2;FG0R;X2\r\nC;K45000\r\n\
             F;P0;FG0C;SDTB;X3\r\nC;K\"mid\"\r\nF;Y3;X1;FE1G\r\nC;K12345\r\nF;FP0;X2;F%1L\r\nC;K.256\r\nE\r\n",
        );
        assert_eq!(said(&s, 0), ["a;b \"\"c", "1234.5", "true", "#DIV/0!"]);
        assert_eq!(said(&s, 1), ["0.13", "2023/3/15", "mid"]);
        assert_eq!(said(&s, 2), ["1.2E+04", "25.6%"]);
        let big = look(&s, 1, 0);
        assert_eq!((&*big.face.name, big.face.size), ("Times", 24.0));
        assert!(big.face.bold && big.face.italic);
        assert_eq!(big.face.color, [255, 0, 0, 255]);
        assert_eq!(look(&s, 1, 1).across, Across::Right);
        let mid = look(&s, 1, 2);
        assert_eq!(mid.across, Across::Center);
        assert_eq!(mid.edges.map(|e| e.is_some()), [false, true, false, true]);
        assert!(mid.face.bold);
        assert_eq!(&*mid.face.name, "Arial");
        assert_eq!(s.tab.rows[1].height, Some(30.0));
        assert_eq!(s.tab.default_height, 15.0);
        assert!((s.tab.default_width - 45.75).abs() < 0.01);
        assert_eq!(s.tab.columns[0].width, Some(108.75));
        assert!(s.tab.columns.iter().any(|c| c.first == 2 && c.hidden));
    }

    #[test]
    fn sylk_formulas_become_ordinary() {
        let s = sylk(
            "ID;P\nC;Y1;X1;K2\nC;Y2;X1;K3\nC;Y3;X1;K5;ESUM(R[-2]C:R[-1]C)\n\
             C;Y3;X2;ER1C1*RC[-1]\nC;Y4;X2;S;R3;C2\nE\n",
        );
        let all: Vec<(&str, (u32, u32))> =
            (s.tab.formulas.iter()).map(|w| (&*w.text, w.at)).collect();
        assert_eq!(
            all,
            [
                ("SUM(A1:A2)", (2, 0)),
                ("$A$1*A3", (2, 1)),
                ("$A$1*A4", (3, 1))
            ]
        );
        assert_eq!(said(&s, 2), ["5", "=$A$1*A3"]);
        for (from, to) in [
            ("R[1]C[1]+1", "C4+1"),
            ("IF(RC=\"RC\",R2,C[1])", "IF(B3=\"RC\",$2:$2,C:C)"),
            ("Rate*ROUND(R1C1,2)", "Rate*ROUND($A$1,2)"),
            ("'R1C1'!R1C1", "'R1C1'!$A$1"),
            ("RC(1)", "RC(1)"),
            ("数R1", "数R1"),
        ] {
            assert_eq!(a1(from, (2, 1)), to, "{from}");
        }
    }

    #[test]
    fn sylk_letters_written_with_escapes() {
        assert_eq!(unescaped("a\u{1B} :b"), "a\nb");
        assert_eq!(unescaped("caf\u{1B}NBe \u{1B}N{"), "café ß");
        assert_eq!(unescaped("\u{1B}.9"), "é");
        assert_eq!(unescaped("x\u{1B}"), "x");
        assert_eq!(fields("C;X1;K\"a;;b\""), ["C", "X1", "K\"a;b\""]);
    }

    /// 写错的行号、断掉的行，都不能出事。
    #[test]
    fn broken_lines_are_harmless() {
        for t in [
            "ID;P\nC;Y0;X0;K1\n",
            "ID;P\nC;Y4000000000;X99999999999;K1\n",
            "ID;P\nF;W0 99999999 5\nF;W\nF;F\nF;S\nP;\nP\n;\nC;K",
            "ID;P\nC;X1;Y1;S;R0;C0\nC;Y1;X1;ER[-9]C[-9]",
            "ID;P\nC;Y1;X1;E\u{1B}\nC;Y1;X2;ER[C\nC;Y1;X3;ER[]C[]",
        ] {
            sylk(t);
        }
        let t = "TABLE\n0,1\n\"\"\nDATA\n0,0\n\"\"\n-1,0\nBOT\n1,0\n\"x\"\n0,7\nV\n-1,0\nEOD\n";
        for n in 0..=t.len() {
            dif(&t[..n]);
        }
    }
}
