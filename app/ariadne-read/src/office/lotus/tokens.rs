//! 公式：存成后缀式的字节，读出来写成 Excel 的样子，好让人看懂。
//!
//! 函数的名字换成 Excel 里同一个；次序、起点不一样的（从 0 数起的第几个字，先写本金还是先写
//! 利率）也换过来，这样没存结果的还能自己算。有一处看不懂就整条不要，不给人看半条。

use super::super::grid::letters;
use super::super::old::{f64_at, i16_at, u16_at, u32_at};

/// 公式写在哪儿：第几张表、行、列。
#[derive(Clone, Copy)]
pub(super) struct Home {
    pub sheet: u32,
    pub row: u32,
    pub col: u32,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Grammar {
    /// 1-2-3 第 1、2 版，和照着它写的；一张表最多这么多行。
    One(u32),
    /// 第 3、4 版：短的数两个字节，长的十个。
    Three,
    /// 97 以后：短的数四个字节，长的八个。
    Late,
    /// Quattro Pro for Windows：引用另外列在后面。
    Quattro,
    /// Quattro Pro 9 以后：引用里的数都是两个字节的。
    Nine,
}

/// 引用别的表时先记着是第几张，读完了再换成名字，见 [`named`]。
const FROM: char = '\u{1}';
const TO: char = '\u{2}';

/// `-1`：后面跟着一个字节说有几项。从 0x1F 起。
const FUNCTIONS: [(&str, i8); 91] = [
    ("NA", 0),
    ("ERR", 0),
    ("ABS", 1),
    ("TRUNC", 1),
    ("SQRT", 1),
    ("LOG10", 1),
    ("LN", 1),
    ("PI", 0),
    ("SIN", 1),
    ("COS", 1),
    ("TAN", 1),
    ("ATAN2", 2),
    ("ATAN", 1),
    ("ASIN", 1),
    ("ACOS", 1),
    ("EXP", 1),
    ("MOD", 2),
    ("CHOOSE", -1),
    ("ISNA", 1),
    ("ISERR", 1),
    ("FALSE", 0),
    ("TRUE", 0),
    ("RAND", 0),
    ("DATE", 3),
    ("NOW", 0),
    ("PMT", 3),
    ("PV", 3),
    ("FV", 3),
    ("IF", 3),
    ("DAY", 1),
    ("MONTH", 1),
    ("YEAR", 1),
    ("ROUND", 2),
    ("TIME", 3),
    ("HOUR", 1),
    ("MINUTE", 1),
    ("SECOND", 1),
    ("ISNUMBER", 1),
    ("ISTEXT", 1),
    ("LEN", 1),
    ("VALUE", 1),
    ("FIXED", 2),
    ("MID", 3),
    ("CHAR", 1),
    ("CODE", 1),
    ("FIND", 3),
    ("DATEVALUE", 1),
    ("TIMEVALUE", 1),
    ("CELLPOINTER", 1),
    ("SUM", -1),
    ("AVERAGE", -1),
    ("COUNTA", -1),
    ("MIN", -1),
    ("MAX", -1),
    ("VLOOKUP", 3),
    ("NPV", 2),
    ("VARP", -1),
    ("STDEVP", -1),
    ("IRR", 2),
    ("HLOOKUP", 3),
    ("DSUM", 3),
    ("DAVERAGE", 3),
    ("DCOUNTA", 3),
    ("DMIN", 3),
    ("DMAX", 3),
    ("DVARP", 3),
    ("DSTDEVP", 3),
    ("INDEX", 3),
    ("COLUMNS", 1),
    ("ROWS", 1),
    ("REPT", 2),
    ("UPPER", 1),
    ("LOWER", 1),
    ("LEFT", 2),
    ("RIGHT", 2),
    ("REPLACE", 4),
    ("PROPER", 1),
    ("CELL", 2),
    ("TRIM", 1),
    ("CLEAN", 1),
    ("T", 1),
    ("N", 1),
    ("EXACT", 2),
    ("", 0),
    ("INDIRECT", 1),
    ("RATE", 3),
    ("TERM", 3),
    ("CTERM", 3),
    ("SLN", 3),
    ("SYD", 4),
    ("DDB", 4),
];

/// Quattro Pro 自己加的，和 Excel 里的写法一样。
fn quattro(op: u8) -> Option<(&'static str, i8)> {
    Some(match op {
        0x7A => ("STDEV", -1),
        0x7B => ("VAR", -1),
        0x7C => ("DSTDEV", 3),
        0x7D => ("DVAR", 3),
        0x7E => ("PV", 5),
        0x7F => ("PMT", 5),
        0x80 => ("FV", 5),
        0x81 => ("NPER", 5),
        0x82 => ("RATE", 5),
        0x83 => ("IPMT", 6),
        0x84 => ("PPMT", 6),
        0x85 => ("SUMPRODUCT", 2),
        0x8A => ("DEGREES", 1),
        0x8B => ("RADIANS", 1),
        0x8E => ("TODAY", 0),
        _ => return None,
    })
}

/// 多一：是个数就算好。
fn more(s: &str) -> String {
    match s.parse::<i64>() {
        Ok(n) => (n + 1).to_string(),
        Err(_) => format!("{s}+1"),
    }
}

/// 一次调用，写成 Excel 的样子。
fn call(name: &str, a: &[String], own: bool) -> String {
    let put = |n: &str, a: &[&str]| format!("{n}({})", a.join(","));
    let a: Vec<&str> = a.iter().map(String::as_str).collect();
    match (name, &a[..]) {
        ("NA", _) => "NA()".into(),
        ("ERR", _) => "#VALUE!".into(),
        ("YEAR", [x]) => format!("(YEAR({x})-1900)"),
        ("CHOOSE", [i, rest @ ..]) => format!("CHOOSE({},{})", more(i), rest.join(",")),
        ("PMT" | "PV" | "FV", _) if own => put(name, &a),
        ("PMT" | "PV" | "FV", [p, r, n]) => put(name, &[r, n, &format!("-({p})")]),
        ("IRR", [g, v]) => put(name, &[v, g]),
        ("FIND", [w, t, n]) => format!("(FIND({w},{t},{})-1)", more(n)),
        ("MID", [t, n, k]) => put(name, &[t, &more(n), k]),
        ("REPLACE", [t, n, k, w]) => put(name, &[t, &more(n), k, w]),
        ("INDEX", [t, c, r]) => put(name, &[t, &more(r), &more(c)]),
        ("VLOOKUP" | "HLOOKUP", [x, t, n, ..]) => put(name, &[x, t, &more(n)]),
        ("RATE", _) if own => put(name, &a),
        ("RATE", [f, p, n]) => put(name, &[n, "0", &format!("-({p})"), f]),
        ("TERM", [p, r, f]) => put("NPER", &[r, &format!("-({p})"), "0", f]),
        ("CTERM", [r, f, p]) => put("NPER", &[r, "0", &format!("-({p})"), f]),
        (n, [t, c, w]) if n.starts_with('D') && n != "DATE" => put(n, &[t, &more(c), w]),
        _ => put(name, &a),
    }
}

/// 两个字节的数：奇数是一个小的数乘上写明的倍数。
pub(super) fn small(v: i16) -> f64 {
    const TIMES: [f64; 8] = [
        5000.0, 500.0, 0.05, 0.005, 0.0005, 0.00005, 0.0625, 0.015625,
    ];
    if v & 1 == 0 {
        f64::from(v >> 1)
    } else {
        // 小数的倍数用除，不带进误差。
        let (n, k) = (f64::from(v >> 4), usize::from((v as u16 >> 1) & 7));
        if TIMES[k] < 1.0 {
            n / (1.0 / TIMES[k]).round()
        } else {
            n * TIMES[k]
        }
    }
}

/// 四个字节的数：高 26 位是数，低四位是 10 的几次方。
pub(super) fn packed(v: u32) -> f64 {
    let n = f64::from(v >> 6);
    let ten = 10f64.powi((v & 15) as i32);
    let n = if v & 0x10 != 0 { n / ten } else { n * ten };
    if v & 0x20 != 0 { -n } else { n }
}

/// 十个字节的数。`None`：不是数。
pub(super) fn ten(b: &[u8]) -> Option<f64> {
    let m = u64::from_le_bytes(b.get(..8)?.try_into().ok()?);
    let e = u16_at(b, 8)?;
    if e & 0x7FFF == 0x7FFF {
        return None;
    }
    let v = m as f64 * 2f64.powi(i32::from(e & 0x7FFF) - 16_383 - 63);
    Some(if e & 0x8000 != 0 { -v } else { v })
}

/// 数写出来：公式里的字。
fn figure(v: f64) -> String {
    if v == v.trunc() && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

/// 从 `from` 起到 0 为止的一段。
fn until_zero(b: &[u8], from: usize) -> Option<&[u8]> {
    let rest = b.get(from..)?;
    rest.get(..rest.iter().position(|c| *c == 0)?)
}

fn mark(sheet: (u32, u32), home: Home) -> String {
    match sheet {
        (a, b) if a == b && a == home.sheet => String::new(),
        (a, b) => format!("{FROM}{a}:{b}{TO}"),
    }
}

/// 一格，写成 `$A1`。
fn one(row: u32, col: u32, loose: (bool, bool)) -> String {
    let d = |l: bool| if l { "" } else { "$" };
    format!("{}{}{}{}", d(loose.1), letters(col), d(loose.0), row + 1)
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
    grammar: Grammar,
    home: Home,
    words: &'a dyn Fn(&[u8]) -> String,
    /// 另外列着的引用（Quattro），倒着取。
    refs: Vec<String>,
}

impl Reader<'_> {
    fn u8(&mut self) -> Option<u8> {
        self.at += 1;
        self.b.get(self.at - 1).copied()
    }

    fn u16(&mut self) -> Option<u16> {
        self.at += 2;
        u16_at(self.b, self.at - 2)
    }

    /// 第 1、2 版的一格：列、行各两个字节，最高位是相对的，低 14 位是差几个。
    fn old_ref(&mut self) -> Option<String> {
        let (c, r) = (self.u16()?, self.u16()?);
        let Grammar::One(tall) = self.grammar else {
            return None;
        };
        let place = |v: u16, own: u32, most: u32| match v & 0x8000 != 0 {
            true => {
                let d = i64::from(((v << 2) as i16) >> 2);
                (
                    (i64::from(own) + d).rem_euclid(i64::from(most)) as u32,
                    true,
                )
            }
            false => (u32::from(v & 0x3FFF) % most, false),
        };
        let (col, a) = place(c, self.home.col, 256);
        let (row, b) = place(r, self.home.row, tall);
        Some(one(row, col, (b, a)))
    }

    /// 第 3 版起的一格：行、第几张表、列。
    fn new_ref(&mut self) -> Option<(u32, u32, u32)> {
        let row = u32::from(self.u16()?);
        let sheet = u32::from(self.u8()?);
        Some((sheet, row, u32::from(self.u8()?)))
    }

    fn run(&mut self) -> Option<String> {
        use Grammar as G;
        let mut stack: Vec<String> = Vec::new();
        let (minus, plus, not, join, sums) = match self.grammar {
            G::Three | G::Late => (0x0E, 0x1D, 0x1C, 0x1E, 0x0F),
            _ => (0x08, 0x17, 0x16, 0x18, 0x09),
        };
        let early = matches!(self.grammar, G::One(_));
        const SIGNS: [&str; 11] = ["+", "-", "*", "/", "^", "=", "<>", "<=", ">=", "<", ">"];
        loop {
            if self.at >= self.b.len() || stack.len() > 4096 {
                break;
            }
            let op = self.u8()?;
            match op {
                0x00 if self.grammar == G::Three => {
                    let v = ten(self.b.get(self.at..)?)?;
                    self.at += 10;
                    stack.push(figure(v));
                }
                0x00 => {
                    let v = f64_at(self.b, self.at)?;
                    self.at += 8;
                    stack.push(figure(v));
                }
                0x01 | 0x02 if matches!(self.grammar, G::Quattro | G::Nine) => {
                    stack.push(self.refs.pop()?);
                }
                0x01 if early => stack.push(self.old_ref()?),
                0x02 if early => {
                    let (a, b) = (self.old_ref()?, self.old_ref()?);
                    stack.push(format!("{a}:{b}"));
                }
                0x01 => {
                    let f = self.u8()?;
                    let (s, r, c) = self.new_ref()?;
                    let loose = (f & 2 != 0, f & 1 != 0);
                    stack.push(mark((s, s), self.home) + &one(r, c, loose));
                }
                0x02 => {
                    let f = self.u8()?;
                    let (a, b) = (self.new_ref()?, self.new_ref()?);
                    let first = one(a.1, a.2, (f & 2 != 0, f & 1 != 0));
                    let last = one(b.1, b.2, (f & 16 != 0, f & 8 != 0));
                    stack.push(mark((a.0, b.0), self.home) + &first + ":" + &last);
                }
                0x03 => break,
                0x04 => {
                    let x = stack.pop()?;
                    stack.push(format!("({x})"));
                }
                0x05 if self.grammar == G::Three => {
                    let v = self.u16()? as i16;
                    stack.push(figure(small(v)));
                }
                0x05 if self.grammar == G::Late => {
                    let v = u32_at(self.b, self.at)?;
                    self.at += 4;
                    stack.push(figure(packed(v)));
                }
                0x05 => {
                    let v = i16_at(self.b, self.at)?;
                    self.at += 2;
                    stack.push(v.to_string());
                }
                0x06 => {
                    let s = until_zero(self.b, self.at)?;
                    self.at += s.len() + 1;
                    let s = (self.words)(s).replace('"', "\"\"");
                    stack.push(format!("\"{s}\""));
                }
                // 取了名字的一块。
                0x07 | 0x08 if matches!(self.grammar, G::Three | G::Late) => {
                    let s = until_zero(self.b, self.at)?;
                    self.at += s.len() + 1;
                    let s = (self.words)(s);
                    stack.push(s.trim_start_matches('$').to_owned());
                }
                0x09..=0x0B if matches!(self.grammar, G::Three | G::Late) => {
                    self.at += [4, 5, 10][usize::from(op - 0x09)];
                    stack.push("#REF!".into());
                }
                _ if op == minus => {
                    let x = stack.pop()?;
                    stack.push(format!("-{x}"));
                }
                _ if op == plus => {
                    let x = stack.pop()?;
                    stack.push(format!("+{x}"));
                }
                _ if op == not => {
                    let x = stack.pop()?;
                    stack.push(format!("NOT({x})"));
                }
                _ if op == join => two(&mut stack, |a, b| format!("{a}&{b}"))?,
                _ if (sums..sums + 11).contains(&op) => {
                    let sign = SIGNS[usize::from(op - sums)];
                    two(&mut stack, |a, b| format!("{a}{sign}{b}"))?;
                }
                _ if op == sums + 11 => two(&mut stack, |a, b| format!("AND({a},{b})"))?,
                _ if op == sums + 12 => two(&mut stack, |a, b| format!("OR({a},{b})"))?,
                0x1F.. => self.function(op, &mut stack)?,
                _ => return None,
            }
        }
        (stack.len() == 1).then(|| stack.pop()).flatten()
    }

    fn function(&mut self, op: u8, stack: &mut Vec<String>) -> Option<()> {
        use Grammar as G;
        let windows = matches!(self.grammar, G::Quattro | G::Nine);
        let late = matches!(self.grammar, G::Three | G::Late);
        // 写着名字的函数。
        if late && op == 0x7A {
            let n = usize::from(self.u8()?);
            let long = usize::from(self.u16()?);
            let name = (self.words)(self.b.get(self.at..self.at + long)?);
            self.at += long;
            let name: String = name.chars().filter(char::is_ascii_alphanumeric).collect();
            let a = stack.split_off(stack.len().checked_sub(n)?);
            stack.push(format!("{}({})", name.to_ascii_uppercase(), a.join(",")));
            return Some(());
        }
        let own = op >= 0x7A;
        let (name, mut n) = match FUNCTIONS.get(usize::from(op - 0x1F)) {
            Some(f) => *f,
            None if windows => quattro(op)?,
            None => return None,
        };
        if name.is_empty() {
            return None;
        }
        // 后来的版本，这几个可以多写几项。
        if late && (0x5B..=0x62).contains(&op) {
            n = -1;
        }
        if self.grammar == G::Nine && matches!(op, 0x55 | 0x5A) {
            n = 4;
        }
        let n = match u8::try_from(n) {
            Ok(n) => usize::from(n),
            Err(_) => usize::from(self.u8()?),
        };
        let a = stack.split_off(stack.len().checked_sub(n)?);
        stack.push(call(name, &a, own));
        Some(())
    }
}

fn two(stack: &mut Vec<String>, join: impl Fn(&str, &str) -> String) -> Option<()> {
    let b = stack.pop()?;
    let a = stack.pop()?;
    stack.push(join(&a, &b));
    Some(())
}

/// 一条公式写成字。
pub(super) fn text(
    b: &[u8],
    grammar: Grammar,
    home: Home,
    words: &dyn Fn(&[u8]) -> String,
) -> Option<String> {
    let mut r = Reader {
        b,
        at: 0,
        grammar,
        home,
        words,
        refs: Vec::new(),
    };
    r.run()
}

/// Quattro Pro for Windows 的：前面两个字节是引用从哪儿起，引用一条条列在后面。
pub(super) fn listed(
    b: &[u8],
    nine: bool,
    home: Home,
    words: &dyn Fn(&[u8]) -> String,
) -> Option<String> {
    let from = usize::from(u16_at(b, 0)?);
    let b = &b[2..];
    let (tokens, mut rest) = (b.get(..from.min(b.len()))?, b.get(from..)?);
    let mut refs = Vec::new();
    while !rest.is_empty() {
        let (one, n) = reference(rest, nine, home)?;
        refs.push(one);
        rest = rest.get(n..)?;
    }
    refs.reverse();
    let mut r = Reader {
        b: tokens,
        at: 0,
        grammar: if nine {
            Grammar::Nine
        } else {
            Grammar::Quattro
        },
        home,
        words,
        refs,
    };
    r.run()
}

/// 列在后面的一条引用，和它占几个字节。
fn reference(b: &[u8], nine: bool, home: Home) -> Option<(String, usize)> {
    let kind = u16_at(b, 0)?;
    let size = if nine { 8 } else { 4 };
    let long = match kind >> 12 {
        0 => size,
        1 => size * 2,
        _ => return None,
    };
    if kind & 0x3FF != 0 {
        // 在别的文件里。
        return None;
    }
    if kind & 0xC00 != 0 {
        return Some(("#REF!".into(), 2 + long));
    }
    let place = |at: usize| -> Option<(u32, String)> {
        let (col, sheet, row, flags) = if nine {
            (
                i64::from(u16_at(b, at)?),
                i64::from(u16_at(b, at + 2)?),
                i64::from(u16_at(b, at + 4)?),
                u16_at(b, at + 6)?,
            )
        } else {
            let w = u16_at(b, at + 2)?;
            (
                i64::from(*b.get(at)?),
                i64::from(*b.get(at + 1)?),
                i64::from(w & 0x1FFF),
                w & 0xE000,
            )
        };
        // 相对的是差几个，差的可以是负的：按各自的宽度绕回来。
        let turn = |v: i64, own: u32, loose: bool, most: i64| match loose {
            true => (i64::from(own) + v).rem_euclid(most) as u32,
            false => v as u32,
        };
        let (wide, tall) = if nine { (65_536, 65_536) } else { (256, 8192) };
        let col_loose = flags & 0x4000 != 0;
        let row_loose = flags & 0x2000 != 0;
        let sheet = turn(sheet, home.sheet, flags & 0x8000 != 0, wide);
        let col = turn(col, home.col, col_loose, wide);
        let row = turn(row, home.row, row_loose, tall);
        Some((sheet, one(row, col, (row_loose, col_loose))))
    };
    let (sheet, first) = place(2)?;
    if kind >> 12 == 0 {
        return Some((mark((sheet, sheet), home) + &first, 2 + long));
    }
    let (other, last) = place(2 + size)?;
    let text = mark((sheet, other), home) + &first + ":" + &last;
    Some((text, 2 + long))
}

/// 把“第几张表”换成名字。
pub(super) fn named(text: &str, name: impl Fn(u32) -> String) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((head, tail)) = rest.split_once(FROM) {
        out.push_str(head);
        let Some((at, after)) = tail.split_once(TO) else {
            break;
        };
        rest = after;
        let (a, b) = at.split_once(':').unwrap_or((at, at));
        let (a, b) = (a.parse().unwrap_or(0), b.parse().unwrap_or(0));
        let both = if a == b {
            name(a)
        } else {
            format!("{}:{}", name(a), name(b))
        };
        let plain = both.chars().all(char::is_alphanumeric) && !both.is_empty();
        if plain {
            out.push_str(&both);
        } else {
            out.push_str(&format!("'{}'", both.replace('\'', "''")));
        }
        out.push('!');
    }
    out + rest
}
