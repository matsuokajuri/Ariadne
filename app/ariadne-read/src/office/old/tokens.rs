//! 编译好的公式换回文字，和记录里的字符串、数。
//!
//! .xls（BIFF5、BIFF8）和 .xlsb（BIFF12）的记号是一样的，只是地址写得宽窄不同。

use std::collections::HashMap;

use encoding_rs::Encoding;

use super::{f64_at, i16_at, i32_at, u8_at, u16_at, u32_at, wide};
use crate::office::grid::letters;

/// 哪一代的写法。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Age {
    /// 5.0 和 95：字符按代码页，行号里带着相对的标记。
    Five,
    /// 97–2003。
    Eight,
    /// .xlsb：行号四个字节，一百多万行。
    Twelve,
}

/// 公式引用到的一本工作簿，或者一套外加的函数。
#[derive(Default)]
pub struct Shelf {
    /// 就是这本自己。
    pub own: bool,
    /// 别的工作簿：带方括号的文件名。
    pub title: String,
    pub sheets: Vec<String>,
    pub names: Vec<String>,
}

/// 哪一格：行、列；列号的高两位是“相对”的标记。
type Place = (u32, u16);

pub struct Reader {
    pub age: Age,
    pub code: &'static Encoding,
    pub sheets: Vec<String>,
    pub names: Vec<String>,
    /// 只在哪张表里管用的名字；整本都管用的是空的。
    pub scopes: Vec<Option<usize>>,
    pub shelves: Vec<Shelf>,
    /// 公式里引用别的表要查的：哪一本、从第几张到第几张。
    pub externs: Vec<(usize, i32, i32)>,
    /// 套了表格的：编号 → 名字和各列的名字。
    pub tables: HashMap<u32, (String, Vec<String>)>,
}

/// 工作表的名字要不要用引号围起来。
fn quoted(name: &str) -> String {
    let plain = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | '[' | ']');
    // 像格子的地址，也要围起来。
    let digits = name.trim_start_matches(|c: char| c.is_ascii_alphabetic());
    let cell = (1..=3).contains(&(name.len() - digits.len()))
        && digits.bytes().all(|b| b.is_ascii_digit())
        && (!digits.is_empty() || matches!(name, "R" | "C" | "r" | "c"));
    if name.chars().all(plain)
        && !name.starts_with(|c: char| c.is_ascii_digit() || c == '.')
        && !cell
    {
        name.to_owned()
    } else {
        format!("'{}'", name.replace('\'', "''"))
    }
}

/// 列名里有特别意思的符号前面加一撇。
fn column(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        if matches!(c, '[' | ']' | '#' | '\'' | '@') {
            out.push('\'');
        }
        out.push(c);
    }
    out
}

fn text(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

impl Reader {
    pub fn new(age: Age, code: &'static Encoding) -> Reader {
        Reader {
            age,
            code,
            sheets: Vec::new(),
            names: Vec::new(),
            scopes: Vec::new(),
            shelves: Vec::new(),
            externs: Vec::new(),
            tables: HashMap::new(),
        }
    }

    /// 字数在前面的字符串；`two` 是字数占两个字节。返回文字和一共几个字节。
    pub fn string(&self, d: &[u8], two: bool) -> Option<(String, usize)> {
        let (n, mut at) = if two {
            (usize::from(u16_at(d, 0)?), 2)
        } else {
            (usize::from(u8_at(d, 0)?), 1)
        };
        if self.age == Age::Five {
            let b = d.get(at..(at + n).min(d.len()))?;
            return Some((
                self.code.decode_without_bom_handling(b).0.into_owned(),
                at + n,
            ));
        }
        let flags = u8_at(d, at)?;
        at += 1;
        if flags & 8 != 0 {
            at += 2;
        }
        if flags & 4 != 0 {
            at += 4;
        }
        let (t, len) = self.chars(d.get(at..)?, n, flags);
        Some((t, at + len))
    }

    pub fn chars(&self, d: &[u8], n: usize, flags: u8) -> (String, usize) {
        if flags & 1 != 0 {
            let b = &d[..(n * 2).min(d.len())];
            (wide(b), n * 2)
        } else {
            (
                d[..n.min(d.len())].iter().map(|b| char::from(*b)).collect(),
                n,
            )
        }
    }

    // ---- 公式 ----

    fn reference(&self, i: u16) -> String {
        let named = || {
            let (b, first, last) = *self.externs.get(usize::from(i))?;
            let shelf = self.shelves.get(b);
            let sheets = shelf.filter(|s| !s.own).map_or(&self.sheets, |s| &s.sheets);
            let title = shelf.map_or("", |s| s.title.as_str());
            let name = |i: i32| sheets.get(usize::try_from(i).ok()?);
            let (a, b) = (name(first)?, name(last)?);
            Some(quoted(&if a == b {
                format!("{title}{a}")
            } else {
                format!("{title}{a}:{b}")
            }))
        };
        named().unwrap_or_else(|| "#REF".into())
    }

    /// 别处的名字：别的工作簿里取的名，或者外加的函数。
    fn outside(&self, book: u16, i: usize) -> Option<String> {
        let b = self.externs.get(usize::from(book))?.0;
        let shelf = self.shelves.get(b)?;
        if shelf.own {
            let name = self.names.get(i)?;
            let sheet = self.scopes.get(i).copied().flatten();
            return Some(match sheet.and_then(|s| self.sheets.get(s)) {
                Some(s) => format!("{}!{name}", quoted(s)),
                None => name.clone(),
            });
        }
        let name = shelf.names.get(i)?;
        Some(if shelf.title.is_empty() {
            name.clone()
        } else {
            format!("{}!{name}", quoted(shelf.title.trim_matches(['[', ']'])))
        })
    }

    /// `表格[[#Headers],[列]]` 这样的引用。
    fn part_of_table(&self, d: &[u8]) -> Option<String> {
        let flags = u16_at(d, 2)?;
        let (name, columns) = self.tables.get(&u32_at(d, 4)?)?;
        let col = |i: usize| Some(column(columns.get(usize::from(u16_at(d, i)?))?));
        let rows: Vec<&str> = [
            (1, "#All"),
            (2, "#Headers"),
            (4, "#Data"),
            (8, "#Totals"),
            (16, "#This Row"),
        ]
        .into_iter()
        .filter(|r| flags >> 2 & r.0 != 0)
        .map(|r| r.1)
        .collect();
        let columns = match flags & 3 {
            0 => None,
            1 => Some(col(8)?),
            _ => Some(format!("[{}]:[{}]", col(8)?, col(10)?)),
        };
        Some(match (&rows[..], columns) {
            ([], None) => format!("{name}[]"),
            ([one], None) => format!("{name}[{one}]"),
            ([], Some(c)) => format!("{name}[{c}]"),
            (many, c) => {
                let mut v: Vec<String> = many.iter().map(|r| format!("[{r}]")).collect();
                v.extend(c.map(|c| {
                    if c.starts_with('[') {
                        c
                    } else {
                        format!("[{c}]")
                    }
                }));
                format!("{name}[{}]", v.join(","))
            }
        })
    }

    /// 公式里直接写着的一组数，存在公式后面；返回文字和用了几个字节。
    fn array(&self, d: &[u8]) -> Option<(String, usize)> {
        let (rows, columns, mut at) = if self.age == Age::Twelve {
            (u32_at(d, 0)? as usize, u32_at(d, 4)? as usize, 8)
        } else {
            let columns = usize::from(u8_at(d, 0)?);
            // 95 里 256 列写成 0，97 起写的是少一的数。
            let columns = match self.age {
                Age::Five if columns == 0 => 256,
                Age::Five => columns,
                _ => columns + 1,
            };
            let rows = usize::from(u16_at(d, 1)?);
            (rows + usize::from(self.age == Age::Eight), columns, 3)
        };
        if rows.checked_mul(columns)? > d.len() {
            return None;
        }
        let mut out = String::from("{");
        for r in 0..rows {
            for c in 0..columns {
                if r + c > 0 {
                    out.push(if c == 0 { ';' } else { ',' });
                }
                let kind = u8_at(d, at)?;
                at += 1;
                let one = if self.age == Age::Twelve {
                    let (s, n) = match kind {
                        0 => (f64_at(d, at)?.to_string(), 8),
                        1 => {
                            let n = usize::from(u16_at(d, at)?) * 2;
                            (text(&wide(d.get(at + 2..at + 2 + n)?)), 2 + n)
                        }
                        2 => (yes(u8_at(d, at)?).into(), 1),
                        4 => (fault(u8_at(d, at)?).into(), 4),
                        _ => return None,
                    };
                    at += n;
                    s
                } else {
                    let (s, n) = match kind {
                        0 => (String::new(), 8),
                        1 => (f64_at(d, at)?.to_string(), 8),
                        2 => {
                            let (s, n) = self.string(d.get(at..)?, self.age == Age::Eight)?;
                            (text(&s), n)
                        }
                        4 => (yes(u8_at(d, at)?).into(), 8),
                        16 => (fault(u8_at(d, at)?).into(), 8),
                        _ => return None,
                    };
                    at += n;
                    s
                };
                out.push_str(&one);
            }
        }
        out.push('}');
        Some((out, at))
    }

    /// 把编译好的公式写回文字。`more` 是公式后面跟着的数据，`home` 是它所在的格子。
    #[allow(clippy::too_many_lines, reason = "一种记号一段，拆开反而难对照")]
    pub fn formula(&self, d: &[u8], mut more: &[u8], home: (u32, u32)) -> Option<String> {
        let mut st: Vec<String> = Vec::new();
        let mut at = 0;
        let big = self.age == Age::Twelve;
        let (rows, columns) = if big {
            (0xF_FFFF, 0x3FFF)
        } else {
            (0xFFFF, 0xFF)
        };
        let cell = |(r, c): Place, near: bool| {
            let (rr, cr) = (c & 0x8000 != 0, c & 0x4000 != 0);
            let mut col = u32::from(c) & columns;
            let mut row = r;
            if near {
                if rr {
                    row = row.wrapping_add(home.0) & rows;
                }
                if cr {
                    col = (col + home.1) & columns;
                }
            }
            (
                format!("{}{}", if cr { "" } else { "$" }, letters(col)),
                format!("{}{}", if rr { "" } else { "$" }, u64::from(row) + 1),
            )
        };
        // BIFF5 的行号里带着相对的标记，列只有一个字节。
        let place = |at: usize| -> Option<(Place, usize)> {
            Some(match self.age {
                Age::Twelve => ((u32_at(d, at)?, u16_at(d, at + 4)?), 6),
                Age::Eight => ((u16_at(d, at)?.into(), u16_at(d, at + 2)?), 4),
                Age::Five => {
                    let r = u16_at(d, at)?;
                    let c = u16::from(u8_at(d, at + 2)?) | r & 0xC000;
                    (((r & 0x3FFF).into(), c), 3)
                }
            })
        };
        let block = |at: usize| -> Option<([Place; 2], usize)> {
            Some(match self.age {
                Age::Twelve => (
                    [
                        (u32_at(d, at)?, u16_at(d, at + 8)?),
                        (u32_at(d, at + 4)?, u16_at(d, at + 10)?),
                    ],
                    12,
                ),
                Age::Eight => (
                    [
                        (u16_at(d, at)?.into(), u16_at(d, at + 4)?),
                        (u16_at(d, at + 2)?.into(), u16_at(d, at + 6)?),
                    ],
                    8,
                ),
                Age::Five => {
                    let (a, b) = (u16_at(d, at)?, u16_at(d, at + 2)?);
                    let (c, e) = (u16::from(u8_at(d, at + 4)?), u16::from(u8_at(d, at + 5)?));
                    (
                        [
                            ((a & 0x3FFF).into(), c | a & 0xC000),
                            ((b & 0x3FFF).into(), e | b & 0xC000),
                        ],
                        6,
                    )
                }
            })
        };
        let single = |p: Place, near: bool| {
            let (c, r) = cell(p, near);
            c + &r
        };
        let pair = |[a, b]: [Place; 2], near: bool| {
            let (from, to) = (cell(a, near), cell(b, near));
            // 整行、整列不写另一半。
            let most = if self.age == Age::Five { 0x3FFF } else { rows };
            if a.0 == 0 && b.0 == most {
                format!("{}:{}", from.0, to.0)
            } else if u32::from(a.1) & columns == 0 && u32::from(b.1) & columns == columns {
                format!("{}:{}", from.1, to.1)
            } else {
                format!("{}{}:{}{}", from.0, from.1, to.0, to.1)
            }
        };
        while at < d.len() {
            let t = d[at];
            at += 1;
            let base = if t >= 0x20 { t & 0x1F | 0x20 } else { t };
            match base {
                0x03..=0x11 => {
                    let b = st.pop()?;
                    let a = st.pop()?;
                    let op = [
                        "+", "-", "*", "/", "^", "&", "<", "<=", "=", ">=", ">", "<>", " ", ",",
                        ":",
                    ][usize::from(base) - 3];
                    st.push(format!("{a}{op}{b}"));
                }
                0x12 | 0x13 => {
                    let a = st.pop()?;
                    st.push(format!("{}{a}", if base == 0x12 { "+" } else { "-" }));
                }
                0x14 => {
                    let a = st.pop()?;
                    st.push(format!("{a}%"));
                }
                0x15 => {
                    let a = st.pop()?;
                    st.push(format!("({a})"));
                }
                0x16 => st.push(String::new()),
                0x17 if big => {
                    let n = usize::from(u16_at(d, at)?) * 2;
                    st.push(text(&wide(d.get(at + 2..at + 2 + n)?)));
                    at += 2 + n;
                }
                0x17 => {
                    let (s, n) = self.string(d.get(at..)?, false)?;
                    st.push(text(&s));
                    at += n;
                }
                0x18 if u8_at(d, at)? == 0x19 && big => {
                    st.push(self.part_of_table(d.get(at + 1..)?)?);
                    at += 13;
                }
                // 自然语言标签之类，后面都是四个字节。
                0x18 => at += 5,
                0x19 => {
                    let (g, w) = (u8_at(d, at)?, u16_at(d, at + 1)?);
                    at += 3;
                    if g & 4 != 0 {
                        at += (usize::from(w) + 1) * 2;
                    }
                    if g & 0x10 != 0 {
                        let a = st.pop()?;
                        st.push(format!("SUM({a})"));
                    }
                }
                0x1C => {
                    st.push(fault(u8_at(d, at)?).into());
                    at += 1;
                }
                0x1D => {
                    st.push(yes(u8_at(d, at)?).into());
                    at += 1;
                }
                0x1E => {
                    st.push(u16_at(d, at)?.to_string());
                    at += 2;
                }
                0x1F => {
                    st.push(format!("{}", f64_at(d, at)?));
                    at += 8;
                }
                0x20 => {
                    let (s, n) = self.array(more)?;
                    more = more.get(n..)?;
                    st.push(s);
                    at += if big { 14 } else { 7 };
                }
                0x21 | 0x22 => {
                    let (n, id) = if base == 0x21 {
                        let id = u16_at(d, at)?;
                        at += 2;
                        (None, id)
                    } else {
                        let n = u8_at(d, at)? & 0x7F;
                        let id = u16_at(d, at + 1)? & 0x7FFF;
                        at += 3;
                        (Some(n), id)
                    };
                    let known = FUNCTIONS.iter().find(|f| f.0 == id);
                    let n = usize::from(match n {
                        Some(n) => n,
                        None => known?.2,
                    });
                    let mut args = st.split_off(st.len().checked_sub(n)?);
                    let name = match known {
                        Some(f) => f.1.to_owned(),
                        // 255 是外面加进来的函数，名字是第一个参数。
                        None if id == 255 && !args.is_empty() => args.remove(0),
                        None => return None,
                    };
                    st.push(format!("{name}({})", args.join(",")));
                }
                0x23 => {
                    let i = if big {
                        u32_at(d, at)? as usize
                    } else {
                        usize::from(u16_at(d, at)?)
                    };
                    st.push(self.names.get(i.checked_sub(1)?)?.clone());
                    at += if self.age == Age::Five { 14 } else { 4 };
                }
                0x24 | 0x2C => {
                    let (p, n) = place(at)?;
                    at += n;
                    st.push(single(p, base == 0x2C));
                }
                0x25 | 0x2D => {
                    let (b, n) = block(at)?;
                    at += n;
                    st.push(pair(b, base == 0x2D));
                }
                0x26..=0x28 => {
                    at += 6;
                    // 事先算好的几块地方存在公式后面，用不着，跳过去。
                    if base == 0x26 {
                        let n = match self.age {
                            Age::Twelve => 4 + 16 * u32_at(more, 0)? as usize,
                            Age::Eight => 2 + 8 * usize::from(u16_at(more, 0)?),
                            Age::Five => 2 + 6 * usize::from(u16_at(more, 0)?),
                        };
                        more = more.get(n..)?;
                    }
                }
                0x29 => at += 2,
                0x2A | 0x2B => {
                    at += match (self.age, base) {
                        (Age::Twelve, 0x2A) => 6,
                        (Age::Twelve, _) => 12,
                        (Age::Eight, 0x2A) => 4,
                        (Age::Eight, _) => 8,
                        (Age::Five, 0x2A) => 3,
                        (Age::Five, _) => 6,
                    };
                    st.push("#REF!".into());
                }
                0x39 if self.age != Age::Five => {
                    let i = if big {
                        u32_at(d, at + 2)? as usize
                    } else {
                        usize::from(u16_at(d, at + 2)?)
                    };
                    st.push(self.outside(u16_at(d, at)?, i.checked_sub(1)?)?);
                    at += 6;
                }
                0x3A if self.age != Age::Five => {
                    let i = u16_at(d, at)?;
                    let (p, n) = place(at + 2)?;
                    at += 2 + n;
                    st.push(format!("{}!{}", self.reference(i), single(p, big)));
                }
                0x3B if self.age != Age::Five => {
                    let i = u16_at(d, at)?;
                    let (b, n) = block(at + 2)?;
                    at += 2 + n;
                    st.push(format!("{}!{}", self.reference(i), pair(b, big)));
                }
                0x3C | 0x3D if self.age != Age::Five => {
                    at += match (big, base) {
                        (true, 0x3C) => 8,
                        (true, _) => 14,
                        (false, 0x3C) => 6,
                        (false, _) => 10,
                    };
                    st.push("#REF!".into());
                }
                _ => return None,
            }
        }
        (st.len() == 1).then(|| st.pop()).flatten()
    }

    /// 引用别的表要查的表：一项是三个数，宽窄随年代。
    pub fn learn(&mut self, d: &[u8]) {
        let one = |i: usize| -> Option<(usize, i32, i32)> {
            Some(if self.age == Age::Twelve {
                let at = 4 + i * 12;
                (
                    u32_at(d, at)? as usize,
                    i32_at(d, at + 4)?,
                    i32_at(d, at + 8)?,
                )
            } else {
                let at = 2 + i * 6;
                (
                    u16_at(d, at)?.into(),
                    i16_at(d, at + 2)?.into(),
                    i16_at(d, at + 4)?.into(),
                )
            })
        };
        let more: Vec<_> = (0..).map_while(one).collect();
        self.externs.extend(more);
    }
}

fn yes(b: u8) -> &'static str {
    if b != 0 { "TRUE" } else { "FALSE" }
}

pub fn fault(b: u8) -> &'static str {
    match b {
        0x00 => "#NULL!",
        0x07 => "#DIV/0!",
        0x0F => "#VALUE!",
        0x17 => "#REF!",
        0x1D => "#NAME?",
        0x24 => "#NUM!",
        _ => "#N/A",
    }
}

pub fn rk(v: u32) -> f64 {
    let n = if v & 2 != 0 {
        f64::from(v as i32 >> 2)
    } else {
        f64::from_bits(u64::from(v & 0xFFFF_FFFC) << 32)
    };
    if v & 1 != 0 { n / 100.0 } else { n }
}

#[rustfmt::skip]
/// 内置函数：编号、名字、固定几个参数（不定的写 0）。
const FUNCTIONS: &[(u16, &str, u8)] = &[
    (0, "COUNT", 0), (1, "IF", 0), (2, "ISNA", 1), (3, "ISERROR", 1), (4, "SUM", 0), (5, "AVERAGE", 0), (6, "MIN", 0), (7, "MAX", 0),
    (8, "ROW", 0), (9, "COLUMN", 0), (10, "NA", 0), (11, "NPV", 0), (12, "STDEV", 0), (13, "DOLLAR", 0), (14, "FIXED", 0), (15, "SIN", 1),
    (16, "COS", 1), (17, "TAN", 1), (18, "ATAN", 1), (19, "PI", 0), (20, "SQRT", 1), (21, "EXP", 1), (22, "LN", 1), (23, "LOG10", 1),
    (24, "ABS", 1), (25, "INT", 1), (26, "SIGN", 1), (27, "ROUND", 2), (28, "LOOKUP", 0), (29, "INDEX", 0), (30, "REPT", 2), (31, "MID", 3),
    (32, "LEN", 1), (33, "VALUE", 1), (34, "TRUE", 0), (35, "FALSE", 0), (36, "AND", 0), (37, "OR", 0), (38, "NOT", 1), (39, "MOD", 2),
    (40, "DCOUNT", 3), (41, "DSUM", 3), (42, "DAVERAGE", 3), (43, "DMIN", 3), (44, "DMAX", 3), (45, "DSTDEV", 3), (46, "VAR", 0),
    (47, "DVAR", 3), (48, "TEXT", 2), (49, "LINEST", 0), (50, "TREND", 0), (51, "LOGEST", 0), (52, "GROWTH", 0), (56, "PV", 0), (57, "FV", 0),
    (58, "NPER", 0), (59, "PMT", 0), (60, "RATE", 0), (61, "MIRR", 3), (62, "IRR", 0), (63, "RAND", 0), (64, "MATCH", 0), (65, "DATE", 3),
    (66, "TIME", 3), (67, "DAY", 1), (68, "MONTH", 1), (69, "YEAR", 1), (70, "WEEKDAY", 0), (71, "HOUR", 1), (72, "MINUTE", 1),
    (73, "SECOND", 1), (74, "NOW", 0), (75, "AREAS", 1), (76, "ROWS", 1), (77, "COLUMNS", 1), (78, "OFFSET", 0), (82, "SEARCH", 0),
    (83, "TRANSPOSE", 1), (86, "TYPE", 1), (97, "ATAN2", 2), (98, "ASIN", 1), (99, "ACOS", 1), (100, "CHOOSE", 0), (101, "HLOOKUP", 0),
    (102, "VLOOKUP", 0), (105, "ISREF", 1), (109, "LOG", 0), (111, "CHAR", 1), (112, "LOWER", 1), (113, "UPPER", 1), (114, "PROPER", 1),
    (115, "LEFT", 0), (116, "RIGHT", 0), (117, "EXACT", 2), (118, "TRIM", 1), (119, "REPLACE", 4), (120, "SUBSTITUTE", 0), (121, "CODE", 1),
    (124, "FIND", 0), (125, "CELL", 0), (126, "ISERR", 1), (127, "ISTEXT", 1), (128, "ISNUMBER", 1), (129, "ISBLANK", 1), (130, "T", 1),
    (131, "N", 1), (140, "DATEVALUE", 1), (141, "TIMEVALUE", 1), (142, "SLN", 3), (143, "SYD", 4), (144, "DDB", 0), (148, "INDIRECT", 0),
    (162, "CLEAN", 1), (163, "MDETERM", 1), (164, "MINVERSE", 1), (165, "MMULT", 2), (167, "IPMT", 0), (168, "PPMT", 0), (169, "COUNTA", 0),
    (183, "PRODUCT", 0), (184, "FACT", 1), (189, "DPRODUCT", 3), (190, "ISNONTEXT", 1), (193, "STDEVP", 0), (194, "VARP", 0),
    (195, "DSTDEVP", 3), (196, "DVARP", 3), (197, "TRUNC", 0), (198, "ISLOGICAL", 1), (199, "DCOUNTA", 3), (204, "USDOLLAR", 0),
    (205, "FINDB", 0), (206, "SEARCHB", 0), (207, "REPLACEB", 4), (208, "LEFTB", 0), (209, "RIGHTB", 0), (210, "MIDB", 3), (211, "LENB", 1),
    (212, "ROUNDUP", 2), (213, "ROUNDDOWN", 2), (214, "ASC", 1), (215, "DBCS", 1), (216, "RANK", 0), (219, "ADDRESS", 0), (220, "DAYS360", 0),
    (221, "TODAY", 0), (222, "VDB", 0), (227, "MEDIAN", 0), (228, "SUMPRODUCT", 0), (229, "SINH", 1), (230, "COSH", 1), (231, "TANH", 1),
    (232, "ASINH", 1), (233, "ACOSH", 1), (234, "ATANH", 1), (235, "DGET", 3), (244, "INFO", 1), (247, "DB", 0), (252, "FREQUENCY", 2),
    (261, "ERROR.TYPE", 1), (269, "AVEDEV", 0), (270, "BETADIST", 0), (271, "GAMMALN", 1), (272, "BETAINV", 0), (273, "BINOMDIST", 4),
    (274, "CHIDIST", 2), (275, "CHIINV", 2), (276, "COMBIN", 2), (277, "CONFIDENCE", 3), (278, "CRITBINOM", 3), (279, "EVEN", 1),
    (280, "EXPONDIST", 3), (281, "FDIST", 3), (282, "FINV", 3), (283, "FISHER", 1), (284, "FISHERINV", 1), (285, "FLOOR", 2),
    (286, "GAMMADIST", 4), (287, "GAMMAINV", 3), (288, "CEILING", 2), (289, "HYPGEOMDIST", 4), (290, "LOGNORMDIST", 3), (291, "LOGINV", 3),
    (292, "NEGBINOMDIST", 3), (293, "NORMDIST", 4), (294, "NORMSDIST", 1), (295, "NORMINV", 3), (296, "NORMSINV", 1), (297, "STANDARDIZE", 3),
    (298, "ODD", 1), (299, "PERMUT", 2), (300, "POISSON", 3), (301, "TDIST", 3), (302, "WEIBULL", 4), (303, "SUMXMY2", 2), (304, "SUMX2MY2", 2),
    (305, "SUMX2PY2", 2), (306, "CHITEST", 2), (307, "CORREL", 2), (308, "COVAR", 2), (309, "FORECAST", 3), (310, "FTEST", 2),
    (311, "INTERCEPT", 2), (312, "PEARSON", 2), (313, "RSQ", 2), (314, "STEYX", 2), (315, "SLOPE", 2), (316, "TTEST", 4), (317, "PROB", 0),
    (318, "DEVSQ", 0), (319, "GEOMEAN", 0), (320, "HARMEAN", 0), (321, "SUMSQ", 0), (322, "KURT", 0), (323, "SKEW", 0), (324, "ZTEST", 0),
    (325, "LARGE", 2), (326, "SMALL", 2), (327, "QUARTILE", 2), (328, "PERCENTILE", 2), (329, "PERCENTRANK", 0), (330, "MODE", 0),
    (331, "TRIMMEAN", 2), (332, "TINV", 2), (336, "CONCATENATE", 0), (337, "POWER", 2), (342, "RADIANS", 1), (343, "DEGREES", 1),
    (344, "SUBTOTAL", 0), (345, "SUMIF", 0), (346, "COUNTIF", 2), (347, "COUNTBLANK", 1), (350, "ISPMT", 4), (351, "DATEDIF", 3),
    (352, "DATESTRING", 1), (353, "NUMBERSTRING", 2), (354, "ROMAN", 0), (358, "GETPIVOTDATA", 0), (359, "HYPERLINK", 0), (360, "PHONETIC", 1),
    (361, "AVERAGEA", 0), (362, "MAXA", 0), (363, "MINA", 0), (364, "STDEVPA", 0), (365, "VARPA", 0), (366, "STDEVA", 0), (367, "VARA", 0),
    // 以下是 2007 起写在 .xlsb 里的。
    (368, "BAHTTEXT", 1), (379, "RTD", 0), (380, "CUBEVALUE", 0), (381, "CUBEMEMBER", 0), (382, "CUBEMEMBERPROPERTY", 3),
    (383, "CUBERANKEDMEMBER", 0), (384, "HEX2BIN", 0), (385, "HEX2DEC", 1), (386, "HEX2OCT", 0), (387, "DEC2BIN", 0), (388, "DEC2HEX", 0),
    (389, "DEC2OCT", 0), (390, "OCT2BIN", 0), (391, "OCT2HEX", 0), (392, "OCT2DEC", 1), (393, "BIN2DEC", 1), (394, "BIN2OCT", 0),
    (395, "BIN2HEX", 0), (396, "IMSUB", 2), (397, "IMDIV", 2), (398, "IMPOWER", 2), (399, "IMABS", 1), (400, "IMSQRT", 1), (401, "IMLN", 1),
    (402, "IMLOG2", 1), (403, "IMLOG10", 1), (404, "IMSIN", 1), (405, "IMCOS", 1), (406, "IMEXP", 1), (407, "IMARGUMENT", 1),
    (408, "IMCONJUGATE", 1), (409, "IMAGINARY", 1), (410, "IMREAL", 1), (411, "COMPLEX", 0), (412, "IMSUM", 0), (413, "IMPRODUCT", 0),
    (414, "SERIESSUM", 4), (415, "FACTDOUBLE", 1), (416, "SQRTPI", 1), (417, "QUOTIENT", 2), (418, "DELTA", 0), (419, "GESTEP", 0),
    (420, "ISEVEN", 1), (421, "ISODD", 1), (422, "MROUND", 2), (423, "ERF", 0), (424, "ERFC", 1), (425, "BESSELJ", 2), (426, "BESSELK", 2),
    (427, "BESSELY", 2), (428, "BESSELI", 2), (429, "XIRR", 0), (430, "XNPV", 3), (431, "PRICEMAT", 0), (432, "YIELDMAT", 0), (433, "INTRATE", 0),
    (434, "RECEIVED", 0), (435, "DISC", 0), (436, "PRICEDISC", 0), (437, "YIELDDISC", 0), (438, "TBILLEQ", 3), (439, "TBILLPRICE", 3),
    (440, "TBILLYIELD", 3), (441, "PRICE", 0), (442, "YIELD", 0), (443, "DOLLARDE", 2), (444, "DOLLARFR", 2), (445, "NOMINAL", 2),
    (446, "EFFECT", 2), (447, "CUMPRINC", 6), (448, "CUMIPMT", 6), (449, "EDATE", 2), (450, "EOMONTH", 2), (451, "YEARFRAC", 0),
    (452, "COUPDAYBS", 0), (453, "COUPDAYS", 0), (454, "COUPDAYSNC", 0), (455, "COUPNCD", 0), (456, "COUPNUM", 0), (457, "COUPPCD", 0),
    (458, "DURATION", 0), (459, "MDURATION", 0), (460, "ODDLPRICE", 0), (461, "ODDLYIELD", 0), (462, "ODDFPRICE", 0), (463, "ODDFYIELD", 0),
    (464, "RANDBETWEEN", 2), (465, "WEEKNUM", 0), (466, "AMORDEGRC", 0), (467, "AMORLINC", 0), (468, "CONVERT", 3), (469, "ACCRINT", 0),
    (470, "ACCRINTM", 0), (471, "WORKDAY", 0), (472, "NETWORKDAYS", 0), (473, "GCD", 0), (474, "MULTINOMIAL", 0), (475, "LCM", 0),
    (476, "FVSCHEDULE", 2), (477, "CUBEKPIMEMBER", 0), (478, "CUBESET", 0), (479, "CUBESETCOUNT", 1), (480, "IFERROR", 2), (481, "COUNTIFS", 0),
    (482, "SUMIFS", 0), (483, "AVERAGEIF", 0), (484, "AVERAGEIFS", 0),
];

#[cfg(test)]
mod tests {
    use super::super::codepage;
    use super::*;

    fn reader() -> Reader {
        let mut r = Reader::new(Age::Eight, codepage(936));
        r.sheets = vec!["表 1".into()];
        r.names = vec!["税率".into()];
        r.shelves = vec![Shelf {
            own: true,
            ..Shelf::default()
        }];
        r.externs = vec![(0, 0, 0)];
        r
    }

    #[test]
    fn formulas_back_to_text() {
        let r = reader();
        // A1（相对）+ 5
        assert_eq!(
            r.formula(&[0x44, 0, 0, 0, 0xC0, 0x1E, 5, 0, 0x03], &[], (0, 0))
                .as_deref(),
            Some("A1+5")
        );
        // SUM('表 1'!$B$2:$C$3)*税率
        let f = [
            0x3B, 0, 0, 1, 0, 2, 0, 1, 0, 2, 0, 0x19, 0x10, 0, 0, 0x43, 1, 0, 0, 0, 0x05,
        ];
        assert_eq!(
            r.formula(&f, &[], (0, 0)).as_deref(),
            Some("SUM('表 1'!$B$2:$C$3)*税率")
        );
        // 相对的写法：往上一行。
        assert_eq!(
            r.formula(&[0x4C, 0xFF, 0xFF, 0, 0xC0], &[], (4, 1))
                .as_deref(),
            Some("B4")
        );
        assert_eq!(
            r.formula(&[0x17, 2, 1, 0x2D, 0x4E, 0x87, 0x65], &[], (0, 0))
                .as_deref(),
            Some("\"中文\"")
        );
        assert_eq!(
            r.formula(&[0x1E, 1, 0, 0x1E, 2, 0, 0x41, 27, 0], &[], (0, 0))
                .as_deref(),
            Some("ROUND(1,2)")
        );
    }

    #[test]
    fn small_numbers() {
        assert_eq!(rk(0x3FF0_0000), 1.0);
        assert_eq!(rk((123 << 2) | 3), 1.23);
        assert_eq!(rk(((-5i32) << 2) as u32 | 2), -5.0);
    }

    fn bytes(s: &str) -> Vec<u8> {
        s.split_whitespace()
            .map(|b| u8::from_str_radix(b, 16).unwrap())
            .collect()
    }

    /// 从 Excel 自己存的 .xlsb 里抄来的。
    #[test]
    fn wide_formulas() {
        let mut r = Reader::new(Age::Twelve, codepage(1200));
        r.sheets = vec!["Rules".into(), "F s".into()];
        r.names = vec!["_xlfn.IFS".into()];
        r.shelves = vec![Shelf {
            own: true,
            ..Shelf::default()
        }];
        r.externs = vec![(0, 1, 1), (0, 0, 0)];
        r.tables
            .insert(1, ("Tab1".into(), vec!["k".into(), "v v".into()]));
        let f = |d: &str, more: &str, home| r.formula(&bytes(d), &bytes(more), home);
        let one = |d: &str| f(d, "", (0, 0));
        // 共用的公式：左边一格乘二，加上 A1。
        assert_eq!(
            f(
                "4c 00 00 00 00 ff ff 1e 02 00 05 44 00 00 00 00 00 00 03",
                "",
                (3, 1)
            )
            .as_deref(),
            Some("A4*2+$A$1")
        );
        assert_eq!(
            f(
                "44 00 00 00 00 00 c0 60 02 00 01 00 00 00 00 00 00 00 40 ba 7e bf 42 02 1c 00",
                "02 00 00 00 03 00 00 00 00 00 00 00 00 00 00 f0 3f 00 00 00 00 00 00 00 00 40 \
                 00 00 00 00 00 00 00 08 40 01 01 00 61 00 01 01 00 62 00 01 01 00 63 00",
                (0, 2)
            )
            .as_deref(),
            Some("LOOKUP(A1,{1,2,3;\"a\",\"b\",\"c\"})")
        );
        // 整列、整行；后面跟着算好的地方的合并引用。
        assert_eq!(
            one(
                "25 00 00 00 00 02 00 00 00 00 c0 00 c0 25 00 00 00 00 ff ff 0f 00 01 40 01 40 \
                 25 02 00 00 00 02 00 00 00 00 80 ff bf 42 03 04 00"
            )
            .as_deref(),
            Some("SUM(A1:A3,B:B,3:3)")
        );
        // 条件格式里引用别的表也是相对的。
        assert_eq!(
            f("5a 00 00 00 00 00 00 ee ff 1e 03 00 0d", "", (0, 18)).as_deref(),
            Some("'F s'!A1>3")
        );
        assert_eq!(
            one("5a 01 00 00 00 00 00 00 00").as_deref(),
            Some("Rules!$A$1")
        );
        assert_eq!(
            one("23 01 00 00 00 1d 01 1e 02 00 42 03 ff 00").as_deref(),
            Some("_xlfn.IFS(TRUE,2)")
        );
        let list = |flags: &str, a: u8, b: u8| {
            one(&format!(
                "18 19 00 00 {flags} 00 01 00 00 00 {a:02x} 00 {b:02x} 00"
            ))
            .unwrap()
        };
        assert_eq!(list("01", 1, 1), "Tab1[v v]");
        assert_eq!(list("02", 0, 1), "Tab1[[k]:[v v]]");
        assert_eq!(list("04", 0, 0), "Tab1[#All]");
        assert_eq!(list("41", 0, 0), "Tab1[[#This Row],[k]]");
        assert_eq!(list("1a", 0, 1), "Tab1[[#Headers],[#Data],[k]:[v v]]");
    }

    /// 97 的数组常量，和外加的函数。
    #[test]
    fn older_extras() {
        let mut r = reader();
        assert_eq!(
            r.formula(
                &[0x60, 0, 0, 0, 0, 0, 0, 0],
                &bytes("01 00 00 01 00 00 00 00 00 00 f0 3f 02 01 00 00 61"),
                (0, 0)
            )
            .as_deref(),
            Some("{1,\"a\"}")
        );
        r.shelves.push(Shelf {
            names: vec!["EDATE".into()],
            ..Shelf::default()
        });
        r.externs.push((1, -2, -2));
        assert_eq!(
            r.formula(
                &bytes("39 01 00 01 00 00 00 44 00 00 00 c0 1e 01 00 42 03 ff 00"),
                &[],
                (0, 0)
            )
            .as_deref(),
            Some("EDATE(A1,1)")
        );
    }

    #[test]
    fn sheet_names_quoted_when_needed() {
        for (n, q) in [
            ("Sheet1", "Sheet1"),
            ("表", "表"),
            ("a b", "'a b'"),
            ("A1", "'A1'"),
            ("2024", "'2024'"),
            ("it's", "'it''s'"),
        ] {
            assert_eq!(quoted(n), q);
        }
    }
}
