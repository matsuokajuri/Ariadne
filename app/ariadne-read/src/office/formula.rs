//! 表格公式。
//!
//! 平常用文件里存好的结果；条件格式的条件，和有些软件写出来没存结果的格子，才自己算。
//! 不认识的函数算不了，返回 `None`，由调用者决定怎么显示。

use std::cell::Cell as Counter;
use std::collections::HashMap;
use std::sync::Mutex;

use super::format;
use super::grid::{Area, Book, Tab, Value as Stored};

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Blank,
    Number(f64),
    Text(String),
    Bool(bool),
    Error(&'static str),
    /// 一块格子，用到时才取值。
    Area(Option<usize>, Area),
    List(Vec<Vec<Value>>),
}

/// 一条公式，和它写在哪一格（相对引用要跟着挪）。
#[derive(Debug)]
pub struct Formula {
    pub text: String,
    pub home: (u32, u32),
    /// 数组公式。
    pub array: bool,
    expr: Option<Expr>,
}

impl Formula {
    pub fn new(text: &str, home: (u32, u32)) -> Formula {
        Formula {
            expr: parse(text),
            text: text.to_owned(),
            home,
            array: false,
        }
    }
}

#[derive(Clone, Debug)]
struct Spot {
    row: i64,
    col: i64,
    fixed: (bool, bool),
}

#[derive(Clone, Debug)]
enum Expr {
    Value(Value),
    /// 工作表名、两个角；整行整列用很大的范围。
    Ref(Option<String>, Spot, Spot),
    /// 表格名、列、哪些行。
    Table(String, Option<(String, String)>, Part),
    Name(String),
    Call(String, Vec<Option<Expr>>),
    Two(&'static str, Box<Expr>, Box<Expr>),
    Minus(Box<Expr>),
    Percent(Box<Expr>),
    List(Vec<Vec<Expr>>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    All,
    Data,
    Headers,
    Totals,
    This,
}

// ---- 解析 ----

struct Reader<'a> {
    s: &'a [u8],
    text: &'a str,
    i: usize,
    deep: u32,
    /// 一长串加减乘除接了多少个。
    links: u32,
}

/// 括号最多套几层；Excel 自己的上限是 64。
const DEEPEST: u32 = 80;
/// 一条公式里最多接多少个运算符。Excel 的公式最长 8192 个字，接不到这么多。
const LONGEST: u32 = 4096;

fn parse(text: &str) -> Option<Expr> {
    let text = text.trim().trim_start_matches('=');
    let mut r = Reader {
        s: text.as_bytes(),
        text,
        i: 0,
        deep: 0,
        links: 0,
    };
    let e = r.compare()?;
    r.gap();
    (r.i == r.s.len()).then_some(e)
}

const ERRORS: [&str; 9] = [
    "#NULL!", "#DIV/0!", "#VALUE!", "#REF!", "#NAME?", "#NUM!", "#N/A", "#SPILL!", "#CALC!",
];

pub fn error(s: &str) -> &'static str {
    ERRORS
        .iter()
        .find(|e| s.starts_with(**e))
        .copied()
        .unwrap_or("#VALUE!")
}

impl Reader<'_> {
    fn gap(&mut self) {
        while self.s.get(self.i).is_some_and(u8::is_ascii_whitespace) {
            self.i += 1;
        }
    }

    fn eat(&mut self, t: &str) -> bool {
        self.gap();
        let hit = self.s[self.i..].starts_with(t.as_bytes());
        if hit {
            self.i += t.len();
        }
        hit
    }

    /// 又深了一层。栈就那么大，套得太深的不算。
    fn enter(&mut self) -> Option<()> {
        self.deep += 1;
        (self.deep <= DEEPEST).then_some(())
    }

    fn two(&mut self, op: &'static str, a: Expr, b: Expr) -> Option<Expr> {
        self.links += 1;
        (self.links <= LONGEST).then(|| Expr::Two(op, Box::new(a), Box::new(b)))
    }

    fn compare(&mut self) -> Option<Expr> {
        self.enter()?;
        let mut a = self.join()?;
        while let Some(op) = ["<=", ">=", "<>", "=", "<", ">"]
            .into_iter()
            .find(|o| self.eat(o))
        {
            let b = self.join()?;
            a = self.two(op, a, b)?;
        }
        self.deep -= 1;
        Some(a)
    }

    fn join(&mut self) -> Option<Expr> {
        let mut a = self.sum()?;
        while self.eat("&") {
            let b = self.sum()?;
            a = self.two("&", a, b)?;
        }
        Some(a)
    }

    fn sum(&mut self) -> Option<Expr> {
        let mut a = self.product()?;
        while let Some(op) = ["+", "-"].into_iter().find(|o| self.eat(o)) {
            let b = self.product()?;
            a = self.two(op, a, b)?;
        }
        Some(a)
    }

    fn product(&mut self) -> Option<Expr> {
        let mut a = self.power()?;
        while let Some(op) = ["*", "/"].into_iter().find(|o| self.eat(o)) {
            let b = self.power()?;
            a = self.two(op, a, b)?;
        }
        Some(a)
    }

    fn power(&mut self) -> Option<Expr> {
        let mut a = self.sign()?;
        while self.eat("^") {
            let b = self.sign()?;
            a = self.two("^", a, b)?;
        }
        Some(a)
    }

    fn sign(&mut self) -> Option<Expr> {
        let mut minus = false;
        loop {
            if self.eat("-") {
                minus = !minus;
            } else if !self.eat("+") && !self.eat("@") {
                break;
            }
        }
        let mut a = self.atom()?;
        let mut signs = 0;
        while self.eat("%") {
            signs += 1;
            if signs > DEEPEST {
                return None;
            }
            a = Expr::Percent(Box::new(a));
        }
        Some(if minus { Expr::Minus(Box::new(a)) } else { a })
    }

    fn atom(&mut self) -> Option<Expr> {
        self.gap();
        let c = *self.s.get(self.i)?;
        match c {
            b'(' => {
                self.i += 1;
                let e = self.compare()?;
                self.eat(")").then_some(e)
            }
            b'"' => {
                let mut out = String::new();
                loop {
                    let n = self.text[self.i + 1..].find('"')?;
                    out.push_str(&self.text[self.i + 1..self.i + 1 + n]);
                    self.i += n + 2;
                    if self.s.get(self.i) != Some(&b'"') {
                        return Some(Expr::Value(Value::Text(out)));
                    }
                    out.push('"');
                }
            }
            b'{' => {
                self.i += 1;
                self.enter()?;
                let mut rows = vec![Vec::new()];
                loop {
                    let e = self.sign()?;
                    rows.last_mut()?.push(e);
                    if self.eat(";") {
                        rows.push(Vec::new());
                    } else if self.eat("}") {
                        self.deep -= 1;
                        return Some(Expr::List(rows));
                    } else if !self.eat(",") {
                        return None;
                    }
                }
            }
            b'#' => {
                let e = ERRORS
                    .iter()
                    .find(|e| self.text[self.i..].starts_with(**e))?;
                self.i += e.len();
                Some(Expr::Value(Value::Error(e)))
            }
            b'0'..=b'9' | b'.' => {
                // `3:7` 是整行。
                if let Some(r) = self.whole(None) {
                    return Some(r);
                }
                let from = self.i;
                while self
                    .s
                    .get(self.i)
                    .is_some_and(|c| c.is_ascii_digit() || *c == b'.')
                {
                    self.i += 1;
                }
                if self.s.get(self.i).is_some_and(|c| *c | 32 == b'e') {
                    let sign = usize::from(matches!(self.s.get(self.i + 1), Some(b'+' | b'-')));
                    if self
                        .s
                        .get(self.i + 1 + sign)
                        .is_some_and(u8::is_ascii_digit)
                    {
                        self.i += 1 + sign;
                        while self.s.get(self.i).is_some_and(u8::is_ascii_digit) {
                            self.i += 1;
                        }
                    }
                }
                Some(Expr::Value(Value::Number(
                    self.text[from..self.i].parse().ok()?,
                )))
            }
            b'[' => self.table(String::new()),
            _ => self.named(),
        }
    }

    /// 名字开头的：引用、函数、定义的名称、别的表里的格子。
    fn named(&mut self) -> Option<Expr> {
        let mut sheet = None;
        if self.s[self.i] == b'\'' {
            let mut name = String::new();
            loop {
                let n = self.text[self.i + 1..].find('\'')?;
                name.push_str(&self.text[self.i + 1..self.i + 1 + n]);
                self.i += n + 2;
                if self.s.get(self.i) != Some(&b'\'') {
                    break;
                }
                name.push('\'');
            }
            if !self.eat("!") {
                return None;
            }
            sheet = Some(name);
        } else {
            let word = self.word();
            if self.s.get(self.i + word.len()) == Some(&b'!') && !word.is_empty() {
                sheet = Some(word.to_owned());
                self.i += word.len() + 1;
            }
        }
        // 引用别的文件里的格子，这里看不到。
        if sheet.as_ref().is_some_and(|s| s.contains('[')) {
            return None;
        }
        if let Some(r) = self.whole(sheet.clone()) {
            return Some(r);
        }
        if let Some(a) = self.spot() {
            let from = self.i;
            if self.eat(":") {
                let again = self.text[self.i..].starts_with('$')
                    || self.s.get(self.i).is_some_and(u8::is_ascii_alphabetic);
                if let Some(b) = again.then(|| self.spot()).flatten() {
                    return Some(Expr::Ref(sheet, a, b));
                }
                self.i = from;
            }
            return Some(Expr::Ref(sheet, a.clone(), a));
        }
        if self.text[self.i..].starts_with("#REF!") {
            self.i += 5;
            return Some(Expr::Value(Value::Error("#REF!")));
        }
        let word = self.word().to_owned();
        if word.is_empty() {
            return None;
        }
        self.i += word.len();
        match self.s.get(self.i) {
            Some(b'(') => {
                self.i += 1;
                let name = word.to_ascii_uppercase();
                let name = name
                    .trim_start_matches("_XLFN.")
                    .trim_start_matches("_XLWS.")
                    .to_owned();
                let mut args = Vec::new();
                if self.eat(")") {
                    return Some(Expr::Call(name, args));
                }
                loop {
                    self.gap();
                    if matches!(self.s.get(self.i), Some(b',' | b')')) {
                        args.push(None);
                    } else {
                        args.push(Some(self.compare()?));
                    }
                    if self.eat(")") {
                        return Some(Expr::Call(name, args));
                    }
                    if !self.eat(",") {
                        return None;
                    }
                }
            }
            Some(b'[') => self.table(word),
            _ => Some(match word.to_ascii_uppercase().as_str() {
                "TRUE" => Expr::Value(Value::Bool(true)),
                "FALSE" => Expr::Value(Value::Bool(false)),
                _ => Expr::Name(word),
            }),
        }
    }

    /// 从这里开始的一个词，不往前走。
    fn word(&self) -> &str {
        let t = &self.text[self.i..];
        let n = t
            .find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '.' | '\\' | '?')))
            .unwrap_or(t.len());
        &t[..n]
    }

    /// `$A$1`。后面还连着字母、左括号的不是。
    fn spot(&mut self) -> Option<Spot> {
        let mut i = self.i;
        let take = |i: &mut usize, c: u8| {
            let hit = self.s.get(*i) == Some(&c);
            *i += usize::from(hit);
            hit
        };
        let fc = take(&mut i, b'$');
        let from = i;
        while self.s.get(i).is_some_and(u8::is_ascii_alphabetic) {
            i += 1;
        }
        let letters = &self.text[from..i];
        if letters.is_empty() || letters.len() > 3 {
            return None;
        }
        let fr = take(&mut i, b'$');
        let digits = i;
        while self.s.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        let row: i64 = self.text[digits..i]
            .parse()
            .ok()
            .filter(|r| (1..=1_048_576).contains(r))?;
        if self.text[i..]
            .chars()
            .next()
            .is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | '(' | '.' | '!' | '['))
        {
            return None;
        }
        let col = letters.bytes().fold(0i64, |v, b| {
            v * 26 + i64::from(b.to_ascii_uppercase() - b'A') + 1
        });
        if col > 16384 {
            return None;
        }
        self.i = i;
        Some(Spot {
            row: row - 1,
            col: col - 1,
            fixed: (fr, fc),
        })
    }

    /// 整列 `A:C`、整行 `3:7`。
    fn whole(&mut self, sheet: Option<String>) -> Option<Expr> {
        let t = &self.text[self.i..];
        let n = t
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '$' | ':')))
            .unwrap_or(t.len());
        let (a, b) = t[..n].split_once(':')?;
        let strip = |s: &str| s.replace('$', "");
        let (pa, pb) = (strip(a), strip(b));
        let letters =
            |s: &str| !s.is_empty() && s.len() <= 3 && s.bytes().all(|b| b.is_ascii_alphabetic());
        let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        let area = Area::parse(&t[..n])?;
        let fixed = |s: &str| s.starts_with('$');
        let e = if letters(&pa) && letters(&pb) {
            Expr::Ref(
                sheet,
                Spot {
                    row: 0,
                    col: area.c0.into(),
                    fixed: (true, fixed(a)),
                },
                Spot {
                    row: 1_048_575,
                    col: area.c1.into(),
                    fixed: (true, fixed(b)),
                },
            )
        } else if digits(&pa) && digits(&pb) {
            Expr::Ref(
                sheet,
                Spot {
                    row: area.r0.into(),
                    col: 0,
                    fixed: (fixed(a), true),
                },
                Spot {
                    row: area.r1.into(),
                    col: 16383,
                    fixed: (fixed(b), true),
                },
            )
        } else {
            return None;
        };
        self.i += n;
        Some(e)
    }

    /// `表1[列]`、`表1[[#This Row],[列]]`、`[@列]`。
    fn table(&mut self, name: String) -> Option<Expr> {
        let from = self.i;
        let mut deep = 0;
        loop {
            match self.s.get(self.i)? {
                b'\'' => self.i += 1,
                b'[' => deep += 1,
                b']' => deep -= 1,
                _ => {}
            }
            self.i += 1;
            if deep == 0 {
                break;
            }
        }
        let inner = self.text.get(from + 1..self.i - 1)?;
        let mut part = Part::Data;
        let mut cols: Vec<String> = Vec::new();
        let mut item = |s: &str, part: &mut Part| {
            let s = s.trim();
            match s {
                "#All" => *part = Part::All,
                "#Data" | "" => {}
                "#Headers" => *part = Part::Headers,
                "#Totals" => *part = Part::Totals,
                "#This Row" => *part = Part::This,
                _ => cols.push(s.replace('\'', "")),
            }
        };
        let inner = match inner.strip_prefix('@') {
            Some(rest) => {
                item("#This Row", &mut part);
                rest
            }
            None => inner,
        };
        if inner.contains('[') {
            let mut rest = inner;
            while let Some(i) = rest.find('[') {
                let n = rest[i..].find(']')?;
                item(&rest[i + 1..i + n], &mut part);
                rest = &rest[i + n + 1..];
            }
        } else {
            item(inner, &mut part);
        }
        let first = cols.first().cloned();
        let last = cols.last().cloned();
        Some(Expr::Table(name, first.zip(last), part))
    }
}

// ---- 计算 ----

/// 算的时候看得到的东西。
struct Scene<'a> {
    book: &'a Book,
    tab: &'a Tab,
    at: (u32, u32),
    /// 相对引用挪多少。
    shift: (i64, i64),
    deep: u32,
    /// 还能算多少步，防着算不完。
    left: &'a Counter<u32>,
    /// 引用得太深，要先单独算出来的那一格。
    first: &'a Counter<Option<Place>>,
    /// 正算到第几层：函数套函数、名称套名称、格子引用格子，都算在一起。
    nest: &'a Counter<u32>,
    /// 这里要整块格子参加运算；平常只取同一行（列）的那一格。
    array: bool,
}

type Answer = Option<Value>;

/// 哪张表（内存里的位置）的哪一格。
type Place = (usize, u32, u32);
/// 算过的格子。
pub type Memo = Mutex<HashMap<Place, Answer>>;

fn recall(book: &Book, p: Place) -> Option<Answer> {
    book.memo.lock().ok()?.get(&p).cloned()
}

fn keep(book: &Book, p: Place, v: &Answer) {
    if let Ok(mut m) = book.memo.lock() {
        m.insert(p, v.clone());
    }
}

fn place(tab: &Tab, r: u32, c: u32) -> Place {
    (std::ptr::from_ref(tab).addr(), r, c)
}

/// 算的时候最多套多少层。
const NEST: u32 = 200;

/// 在 `tab` 的 `(r, c)` 格算这条公式。
pub fn evaluate(f: &Formula, book: &Book, tab: &Tab, r: u32, c: u32) -> Answer {
    // 格子引用格子，一环扣一环可能有几千环；太深的先单独算好记下来，再回头算这一格。
    let mut waiting: Vec<Place> = Vec::new();
    let left = Counter::new(400_000);
    let nest = Counter::new(0);
    loop {
        let first = Counter::new(None);
        let v = evaluate_within(f, book, tab, (r, c), 0, &left, &first, &nest);
        let Some(p) = first.take() else { return v };
        waiting.push(p);
        while let Some(&p) = waiting.last() {
            let first = Counter::new(None);
            let all = || book.tabs.iter().chain(&book.hidden);
            let found = all()
                .find(|t| std::ptr::from_ref(*t).addr() == p.0)
                .and_then(|t| Some((t, t.cell(p.1, p.2)?)));
            let v = match found {
                Some((t, cell)) => match &cell.value {
                    Stored::Formula(f) => {
                        evaluate_within(f, book, t, (p.1, p.2), 0, &left, &first, &nest)
                    }
                    v => stored(v),
                },
                None => Some(Value::Blank),
            };
            match first.take() {
                // 绕回自己的，算不了。
                Some(q) if !waiting.contains(&q) && waiting.len() < 20_000 => waiting.push(q),
                Some(_) => keep(book, waiting.pop()?, &None),
                None => keep(book, waiting.pop()?, &v),
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn evaluate_within(
    f: &Formula,
    book: &Book,
    tab: &Tab,
    at: (u32, u32),
    deep: u32,
    left: &Counter<u32>,
    first: &Counter<Option<Place>>,
    nest: &Counter<u32>,
) -> Answer {
    let shift = (
        i64::from(at.0) - i64::from(f.home.0),
        i64::from(at.1) - i64::from(f.home.1),
    );
    let s = Scene {
        book,
        tab,
        at,
        shift,
        deep,
        left,
        first,
        nest,
        array: f.array,
    };
    let v = s.eval(f.expr.as_ref()?)?;
    Some(s.single(v))
}

/// 迷你图的数据：一行或一列格子里的数。
pub fn series(text: &str, book: &Book, tab: &Tab) -> Vec<Option<f64>> {
    let nest = Counter::new(0);
    let left = Counter::new(200_000);
    let first = Counter::new(None);
    let s = Scene {
        book,
        tab,
        at: (0, 0),
        shift: (0, 0),
        deep: 0,
        left: &left,
        first: &first,
        nest: &nest,
        array: true,
    };
    let mut out = Vec::new();
    if let Some(v) = parse(text).and_then(|e| s.eval(&e)) {
        let _ = s.each(&v, &mut |v| {
            if out.len() < 5000 {
                out.push(if let Value::Number(n) = v {
                    Some(*n)
                } else {
                    None
                });
            }
        });
    }
    out
}

/// 图表引用的一块格子，见 [`super::draw::Lookup`]。
pub fn cells(text: &str, book: &Book) -> super::draw::Found {
    let nest = Counter::new(0);
    let left = Counter::new(200_000);
    let first = Counter::new(None);
    let Some(tab) = book.tabs.first() else {
        return Default::default();
    };
    let s = Scene {
        book,
        tab,
        at: (0, 0),
        shift: (0, 0),
        deep: 0,
        left: &left,
        first: &first,
        nest: &nest,
        array: true,
    };
    let mut out = Vec::new();
    let mut numeric = true;
    let mut code = String::new();
    let mut levels = Vec::new();
    // 几块拼起来的写成 `(甲!A1:A3,乙!B1:B3)`。
    let parts = text
        .trim()
        .strip_prefix('(')
        .and_then(|t| t.strip_suffix(')'))
        .unwrap_or(text);
    for p in parts.split(',') {
        let Some(v) = parse(p).and_then(|e| s.eval(&e)) else {
            continue;
        };
        if let (Value::Area(t, a), true) = (&v, code.is_empty()) {
            let at = t.map_or(tab, |i| book.tabs.get(i).unwrap_or(tab));
            let style = at
                .cell(a.r0, a.c0)
                .and_then(|c| book.styles.get(c.style as usize));
            code = style.map(|s| s.code.to_string()).unwrap_or_default();
            let (rows, cols) = (a.r1 - a.r0 + 1, a.c1 - a.c0 + 1);
            if rows > 1 && cols > 1 && rows.max(cols) < 5000 {
                // 哪边短哪边是层。
                let deep = rows.min(cols);
                for k in (0..deep).rev() {
                    let one = |i: u32| {
                        let (r, c) = if cols <= rows {
                            (a.r0 + i, a.c0 + k)
                        } else {
                            (a.r0 + k, a.c0 + i)
                        };
                        match s.cell(*t, r, c)? {
                            Value::Number(n) => {
                                let code = at
                                    .cell(r, c)
                                    .and_then(|c| book.styles.get(c.style as usize))
                                    .map(|s| s.code.to_string());
                                Some(format::show(n, &code.unwrap_or_default(), book.old_mac).text)
                            }
                            Value::Text(t) if !t.is_empty() => Some(t),
                            _ => None,
                        }
                    };
                    levels.push((0..rows.max(cols)).map(one).collect());
                }
            }
        }
        let _ = s.each(&v, &mut |v| {
            if out.len() < 20_000 {
                out.push(match v {
                    Value::Number(n) => Some(n.to_string()),
                    Value::Text(t) => {
                        numeric = false;
                        Some(t.clone())
                    }
                    _ => None,
                });
            }
        });
    }
    if out.iter().all(Option::is_none) {
        out.clear();
    }
    super::draw::Found {
        list: out,
        numeric,
        code,
        levels,
    }
}

/// 公式里的 `HYPERLINK(…)` 指着哪；`text` 已经挪到了这一格。
pub fn link(text: &str, book: &Book, tab: &Tab, r: u32, c: u32) -> Option<String> {
    fn seek(e: &Expr) -> Option<&Expr> {
        match e {
            Expr::Call(name, args) if name.eq_ignore_ascii_case("HYPERLINK") => {
                args.first()?.as_ref()
            }
            Expr::Call(_, args) => args.iter().flatten().find_map(seek),
            Expr::Two(_, a, b) => seek(a).or_else(|| seek(b)),
            _ => None,
        }
    }
    if !text.to_ascii_uppercase().contains("HYPERLINK") {
        return None;
    }
    let f = Formula {
        expr: Some(seek(&parse(text)?)?.clone()),
        text: String::new(),
        home: (r, c),
        array: false,
    };
    match evaluate(&f, book, tab, r, c)? {
        Value::Text(t) => Some(t),
        _ => None,
    }
}

/// 条件成立没有。
pub fn holds(f: &Formula, book: &Book, tab: &Tab, r: u32, c: u32) -> bool {
    match evaluate(f, book, tab, r, c) {
        Some(Value::Bool(b)) => b,
        Some(Value::Number(v)) => v != 0.0,
        _ => false,
    }
}

const NA: Value = Value::Error("#N/A");
const VALUE: Value = Value::Error("#VALUE!");
const NUM: Value = Value::Error("#NUM!");
const DIV: Value = Value::Error("#DIV/0!");
const REF: Value = Value::Error("#REF!");

fn n(v: f64) -> Value {
    if v.is_finite() { Value::Number(v) } else { NUM }
}

fn text(v: &Value) -> Result<String, Value> {
    Ok(match v {
        Value::Blank => String::new(),
        Value::Number(v) => format::general(*v),
        Value::Text(t) => t.clone(),
        Value::Bool(b) => if *b { "TRUE" } else { "FALSE" }.into(),
        Value::Error(e) => return Err(Value::Error(e)),
        _ => return Err(VALUE),
    })
}

/// 文字当数字用。
pub fn parse_number(t: &str) -> Option<f64> {
    let t = t.trim();
    if let Some(p) = t.strip_suffix('%') {
        return parse_number(p).map(|v| v / 100.0);
    }
    let plain = t.replace(',', "");
    let plain = plain.trim_start_matches(['$', '¥', '￥', '€', '£']);
    if plain.is_empty()
        || !plain
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'+' | b'e' | b'E'))
    {
        return parse_date(t);
    }
    plain.parse().ok().or_else(|| parse_date(t))
}

fn parse_date(t: &str) -> Option<f64> {
    let t = t.replace(['年', '月'], "-").replace('日', "");
    let (day, clock) =
        t.split_once(' ')
            .unwrap_or(if t.contains(':') { ("", &t) } else { (&t, "") });
    let mut out = 0.0;
    if !day.is_empty() {
        let v: Vec<i64> = day
            .split(['-', '/'])
            .map(|p| p.trim().parse().ok())
            .collect::<Option<_>>()?;
        let [y, m, d] = v[..] else { return None };
        if !(1900..=9999).contains(&y) || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
            return None;
        }
        out = serial(y, m, d);
    }
    if !clock.is_empty() {
        let v: Vec<f64> = clock
            .split(':')
            .map(|p| p.trim().parse().ok())
            .collect::<Option<_>>()?;
        if v.len() < 2 || v.len() > 3 {
            return None;
        }
        out += (v[0] * 3600.0 + v[1] * 60.0 + v.get(2).unwrap_or(&0.0)) / 86400.0;
    }
    (!day.is_empty() || !clock.is_empty()).then_some(out)
}

/// 某天的序号：1900 年 1 月 1 日是 1，和 Excel 一样多算一个 1900 年 2 月 29 日。
pub fn serial(y: i64, m: i64, d: i64) -> f64 {
    let (y, m) = (y + (m - 1).div_euclid(12), (m - 1).rem_euclid(12) + 1);
    let days = format::days(y, m as u32, 1) + d - 1 + 25569;
    (if days < 61 { days - 1 } else { days }) as f64
}

pub fn ymd(v: f64) -> (i64, i64, i64) {
    let v = v.floor() as i64;
    // Excel 有第 0 天，也以为 1900 年是闰年。
    match v {
        0 => return (1900, 1, 0),
        60 => return (1900, 2, 29),
        _ => {}
    }
    let (y, m, d) = format::civil(if v < 60 { v + 1 } else { v } - 25569);
    (y, m.into(), d.into())
}

/// 今天的序号和时刻，本地时间。
fn now() -> f64 {
    super::local_now()
}

/// 数字 < 文字 < 逻辑值；文字不分大小写。
fn order(a: &Value, b: &Value) -> std::cmp::Ordering {
    let rank = |v: &Value| match v {
        Value::Text(_) => 1,
        Value::Bool(_) => 2,
        _ => 0,
    };
    let blank_as = |v: &Value, o: &Value| match (v, o) {
        (Value::Blank, Value::Text(_)) => Value::Text(String::new()),
        (Value::Blank, Value::Bool(_)) => Value::Bool(false),
        (Value::Blank, _) => Value::Number(0.0),
        _ => v.clone(),
    };
    let (a, b) = (blank_as(a, b), blank_as(b, a));
    match (&a, &b) {
        (Value::Number(x), Value::Number(y)) => {
            // 十五位有效数字以内的差别不算。
            if (x - y).abs() <= x.abs().max(y.abs()) * 1e-15 {
                std::cmp::Ordering::Equal
            } else {
                x.total_cmp(y)
            }
        }
        (Value::Text(x), Value::Text(y)) => x.to_lowercase().cmp(&y.to_lowercase()),
        (Value::Bool(x), Value::Bool(y)) => x.cmp(y),
        _ => rank(&a).cmp(&rank(&b)),
    }
}

fn wild(p: &[char], t: &[char]) -> bool {
    match p.first() {
        None => t.is_empty(),
        Some('*') => (0..=t.len()).any(|i| wild(&p[1..], &t[i..])),
        Some('?') => !t.is_empty() && wild(&p[1..], &t[1..]),
        Some('~') if p.len() > 1 => t.first() == Some(&p[1]) && wild(&p[2..], &t[1..]),
        Some(c) => t.first() == Some(c) && wild(&p[1..], &t[1..]),
    }
}

pub fn matches_text(pattern: &str, t: &str) -> bool {
    let c = |s: &str| s.to_lowercase().chars().take(300).collect::<Vec<_>>();
    wild(&c(pattern), &c(t))
}

/// COUNTIF 那一类的条件：`">=5"`、`"苹果*"`、`12`。
fn criterion(c: &Value) -> impl Fn(&Value) -> bool + use<> {
    let c = match c {
        Value::Blank => Value::Number(0.0),
        c => c.clone(),
    };
    let (op, target) = match &c {
        Value::Text(t) => {
            let op = ["<=", ">=", "<>", "=", "<", ">"]
                .into_iter()
                .find(|o| t.starts_with(o));
            let rest = &t[op.map_or(0, str::len)..];
            let v = match rest.to_ascii_uppercase().as_str() {
                "TRUE" => Value::Bool(true),
                "FALSE" => Value::Bool(false),
                _ => parse_number(rest).map_or_else(|| Value::Text(rest.to_owned()), Value::Number),
            };
            (op.unwrap_or("="), v)
        }
        v => ("=", v.clone()),
    };
    move |v: &Value| {
        let same = match (&target, v) {
            (Value::Text(p), Value::Text(t)) => matches_text(p, t),
            (Value::Text(p), Value::Blank) => p.is_empty(),
            (Value::Text(_), _) => false,
            (Value::Number(a), Value::Text(t)) => parse_number(t).is_some_and(|b| b == *a),
            (Value::Number(_), Value::Blank) => false,
            (a, b) => order(a, b).is_eq(),
        };
        let kind = std::mem::discriminant(&target) == std::mem::discriminant(v);
        match op {
            "=" => same,
            "<>" => !same,
            _ if !kind => false,
            "<" => order(v, &target).is_lt(),
            ">" => order(v, &target).is_gt(),
            "<=" => order(v, &target).is_le(),
            _ => order(v, &target).is_ge(),
        }
    }
}

fn stored(v: &Stored) -> Option<Value> {
    Some(match v {
        Stored::Blank => Value::Blank,
        Stored::Number(v) => Value::Number(*v),
        Stored::Text(t) => Value::Text(t.text.to_string()),
        Stored::Bool(b) => Value::Bool(*b),
        Stored::Error(e) => Value::Error(error(e)),
        Stored::Formula(_) => return None,
    })
}

impl Scene<'_> {
    fn step(&self, k: u32) -> Option<()> {
        self.left.set(self.left.get().checked_sub(k)?);
        Some(())
    }

    fn tab_at(&self, i: Option<usize>) -> &Tab {
        match i {
            Some(i) => self
                .book
                .tabs
                .iter()
                .chain(&self.book.hidden)
                .nth(i)
                .unwrap_or(self.tab),
            None => self.tab,
        }
    }

    fn sheet(&self, name: Option<&String>) -> Option<Option<usize>> {
        let Some(name) = name else { return Some(None) };
        let same = |t: &Tab| t.name.to_lowercase() == name.to_lowercase();
        self.book
            .tabs
            .iter()
            .chain(&self.book.hidden)
            .position(same)
            .map(Some)
    }

    fn cell(&self, tab: Option<usize>, r: u32, c: u32) -> Answer {
        self.step(1)?;
        let t = self.tab_at(tab);
        let Some(cell) = t.cell(r, c) else {
            return Some(Value::Blank);
        };
        if let Stored::Formula(f) = &cell.value {
            let p = place(t, r, c);
            if let Some(v) = recall(self.book, p) {
                return v;
            }
            if self.deep > 16 || self.nest.get() > NEST / 2 {
                self.first.set(Some(p));
                return None;
            }
            let v = evaluate_within(
                f,
                self.book,
                t,
                (r, c),
                self.deep + 1,
                self.left,
                self.first,
                self.nest,
            );
            let waits = self.first.take();
            if waits.is_none() && self.left.get() > 0 {
                keep(self.book, p, &v);
            }
            self.first.set(waits);
            return v;
        }
        stored(&cell.value)
    }

    /// 一块格子里真有东西的范围。
    fn real(&self, tab: Option<usize>, a: Area) -> Area {
        let t = self.tab_at(tab);
        let last = t.rows.last().map_or(0, |r| r.n);
        let wide = t.xs.len().max(1) as u32 - 1;
        Area {
            r1: a.r1.min(last.max(a.r0)),
            c1: a.c1.min(wide.max(a.c0)),
            ..a
        }
    }

    /// 依次看一块格子里的每个值；空格子也算。
    fn each(&self, v: &Value, f: &mut dyn FnMut(&Value)) -> Option<()> {
        match v {
            Value::Area(t, a) => {
                let a = self.real(*t, *a);
                for r in a.r0..=a.r1 {
                    for c in a.c0..=a.c1 {
                        f(&self.cell(*t, r, c)?);
                    }
                }
            }
            Value::List(rows) => rows.iter().flatten().for_each(f),
            v => f(v),
        }
        Some(())
    }

    fn size(&self, v: &Value) -> (usize, usize) {
        match v {
            Value::Area(_, a) => ((a.r1 - a.r0 + 1) as usize, (a.c1 - a.c0 + 1) as usize),
            Value::List(l) => (l.len(), l.first().map_or(0, Vec::len)),
            _ => (1, 1),
        }
    }

    /// 第 `r` 行第 `c` 列，从 0 数。
    fn pick(&self, v: &Value, r: usize, c: usize) -> Answer {
        match v {
            Value::Area(t, a) => {
                let (r, c) = (a.r0 + r as u32, a.c0 + c as u32);
                if r > a.r1 || c > a.c1 {
                    Some(REF)
                } else {
                    self.cell(*t, r, c)
                }
            }
            Value::List(l) => Some(l.get(r).and_then(|x| x.get(c)).cloned().unwrap_or(REF)),
            v => Some(v.clone()),
        }
    }

    /// 只要一个值的地方给了一块格子：取同行或同列的那个。
    fn single(&self, v: Value) -> Value {
        match &v {
            Value::Area(t, a) => {
                let r = if a.r0 == a.r1 {
                    Some(a.r0)
                } else {
                    (a.r0..=a.r1).contains(&self.at.0).then_some(self.at.0)
                };
                let c = if a.c0 == a.c1 {
                    Some(a.c0)
                } else {
                    (a.c0..=a.c1).contains(&self.at.1).then_some(self.at.1)
                };
                match (r, c) {
                    (Some(r), Some(c)) => self.cell(*t, r, c).unwrap_or(VALUE),
                    _ => VALUE,
                }
            }
            Value::List(l) => l.first().and_then(|r| r.first()).cloned().unwrap_or(VALUE),
            _ => v,
        }
    }

    fn number(&self, v: Value) -> Result<f64, Value> {
        match self.single(v) {
            Value::Number(v) => Ok(v),
            Value::Bool(b) => Ok(f64::from(u8::from(b))),
            Value::Blank => Ok(0.0),
            Value::Text(t) => parse_number(&t).ok_or(VALUE),
            e @ Value::Error(_) => Err(e),
            _ => Err(VALUE),
        }
    }

    fn eval(&self, e: &Expr) -> Answer {
        self.step(1)?;
        let nest = self.nest.get();
        if nest > NEST {
            return None;
        }
        self.nest.set(nest + 1);
        let v = self.eval_one(e);
        self.nest.set(nest);
        v
    }

    fn eval_one(&self, e: &Expr) -> Answer {
        Some(match e {
            Expr::Value(v) => v.clone(),
            Expr::Ref(sheet, a, b) => {
                let Some(t) = self.sheet(sheet.as_ref()) else {
                    return Some(REF);
                };
                let one = |s: &Spot| {
                    let r = if s.fixed.0 {
                        s.row
                    } else {
                        (s.row + self.shift.0).rem_euclid(1_048_576)
                    };
                    let c = if s.fixed.1 {
                        s.col
                    } else {
                        (s.col + self.shift.1).rem_euclid(16384)
                    };
                    (r as u32, c as u32)
                };
                let (a, b) = (one(a), one(b));
                Value::Area(
                    t,
                    Area {
                        r0: a.0.min(b.0),
                        c0: a.1.min(b.1),
                        r1: a.0.max(b.0),
                        c1: a.1.max(b.1),
                    },
                )
            }
            Expr::Table(name, cols, part) => self.table(name, cols.as_ref(), *part),
            Expr::Name(name) => {
                let text = self.book.names.get(&name.to_lowercase())?;
                if self.deep > 20 {
                    return None;
                }
                let e = parse(text)?;
                let s = Scene {
                    deep: self.deep + 1,
                    ..*self
                };
                return s.eval(&e);
            }
            Expr::Minus(a) => {
                let a = self.eval(a)?;
                self.map(&a, &|v| match self.number(v) {
                    Ok(v) => n(-v),
                    Err(e) => e,
                })?
            }
            Expr::Percent(a) => {
                let a = self.eval(a)?;
                self.map(&a, &|v| match self.number(v) {
                    Ok(v) => n(v / 100.0),
                    Err(e) => e,
                })?
            }
            Expr::List(rows) => Value::List(
                rows.iter()
                    .map(|r| r.iter().map(|e| self.eval(e)).collect::<Option<_>>())
                    .collect::<Option<_>>()?,
            ),
            Expr::Two(..) => {
                // `1+2+3+…` 是一层套一层的，摊平了从头算，再长也不会把栈用光。
                let mut chain = Vec::new();
                let mut e = e;
                while let Expr::Two(op, a, b) = e {
                    chain.push((op, b));
                    e = a;
                }
                let mut v = self.eval(e)?;
                while let Some((op, b)) = chain.pop() {
                    self.step(1)?;
                    v = self.zip(op, &v, &self.eval(b)?)?;
                }
                v
            }
            Expr::Call(name, args) => return self.call(name, args),
        })
    }

    fn map(&self, v: &Value, f: &dyn Fn(Value) -> Value) -> Answer {
        if let (false, Value::Area(..)) = (self.array, v) {
            return Some(f(self.single(v.clone())));
        }
        let (h, w) = self.size(v);
        if (h, w) == (1, 1) {
            return Some(f(self.pick(v, 0, 0)?));
        }
        let (h, w) = self.trimmed(v, h, w);
        (0..h)
            .map(|r| {
                (0..w)
                    .map(|c| Some(f(self.pick(v, r, c)?)))
                    .collect::<Option<_>>()
            })
            .collect::<Option<_>>()
            .map(Value::List)
    }

    fn trimmed(&self, v: &Value, h: usize, w: usize) -> (usize, usize) {
        if let Value::Area(t, a) = v {
            let b = self.real(*t, *a);
            return ((b.r1 - b.r0 + 1) as usize, (b.c1 - b.c0 + 1) as usize);
        }
        (h, w)
    }

    fn zip(&self, op: &str, a: &Value, b: &Value) -> Answer {
        if !self.array && !matches!((a, b), (Value::List(_), _) | (_, Value::List(_))) {
            return Some(self.two(op, self.single(a.clone()), self.single(b.clone())));
        }
        let (sa, sb) = (self.size(a), self.size(b));
        if sa == (1, 1) && sb == (1, 1) {
            return Some(self.two(op, self.pick(a, 0, 0)?, self.pick(b, 0, 0)?));
        }
        let (ta, tb) = (self.trimmed(a, sa.0, sa.1), self.trimmed(b, sb.0, sb.1));
        let (h, w) = (
            if sa.0 > 1 { ta.0 } else { tb.0 },
            if sa.1 > 1 { ta.1 } else { tb.1 },
        );
        let at = |v: &Value, s: (usize, usize), r: usize, c: usize| {
            self.pick(
                v,
                if s.0 == 1 { 0 } else { r },
                if s.1 == 1 { 0 } else { c },
            )
        };
        (0..h)
            .map(|r| {
                (0..w)
                    .map(|c| Some(self.two(op, at(a, sa, r, c)?, at(b, sb, r, c)?)))
                    .collect::<Option<_>>()
            })
            .collect::<Option<_>>()
            .map(Value::List)
    }

    fn two(&self, op: &str, a: Value, b: Value) -> Value {
        for v in [&a, &b] {
            if let Value::Error(e) = v {
                return Value::Error(e);
            }
        }
        match op {
            "&" => match (text(&a), text(&b)) {
                (Ok(a), Ok(b)) => Value::Text(a + &b),
                (Err(e), _) | (_, Err(e)) => e,
            },
            "+" | "-" | "*" | "/" | "^" => {
                let (x, y) = match (self.number(a), self.number(b)) {
                    (Ok(x), Ok(y)) => (x, y),
                    (Err(e), _) | (_, Err(e)) => return e,
                };
                match op {
                    "+" => n(x + y),
                    "-" => {
                        // 0.3-0.2-0.1 这类剩下的一丁点当零。
                        let d = x - y;
                        n(if d.abs() < x.abs().max(y.abs()) * 1e-15 {
                            0.0
                        } else {
                            d
                        })
                    }
                    "*" => n(x * y),
                    "/" => {
                        if y == 0.0 {
                            DIV
                        } else {
                            n(x / y)
                        }
                    }
                    _ => n(x.powf(y)),
                }
            }
            _ => {
                let o = order(&a, &b);
                Value::Bool(match op {
                    "=" => o.is_eq(),
                    "<>" => o.is_ne(),
                    "<" => o.is_lt(),
                    ">" => o.is_gt(),
                    "<=" => o.is_le(),
                    _ => o.is_ge(),
                })
            }
        }
    }

    fn table(&self, name: &str, cols: Option<&(String, String)>, part: Part) -> Value {
        let all = self.book.tabs.iter().chain(&self.book.hidden).enumerate();
        let found = if name.is_empty() {
            self.tab
                .tables
                .iter()
                .find(|t| t.area.has(self.at.0, self.at.1))
                .map(|t| (None, t))
        } else {
            all.flat_map(|(i, t)| t.tables.iter().map(move |x| (Some(i), x)))
                .find(|(_, t)| t.name.eq_ignore_ascii_case(name))
        };
        let Some((i, t)) = found else { return REF };
        let mut a = t.area;
        let top = a.r0 + u32::from(t.header);
        let bottom = a.r1 - u32::from(t.total);
        match part {
            Part::All => {}
            Part::Data => (a.r0, a.r1) = (top, bottom.max(top)),
            Part::Headers => a.r1 = a.r0,
            Part::Totals => a.r0 = a.r1,
            Part::This => (a.r0, a.r1) = (self.at.0, self.at.0),
        }
        if let Some((x, y)) = cols {
            let find = |n: &str| {
                t.columns
                    .iter()
                    .position(|c| c.eq_ignore_ascii_case(n))
                    .map(|i| i as u32)
            };
            let (Some(x), Some(y)) = (find(x), find(y)) else {
                return REF;
            };
            (a.c0, a.c1) = (a.c0 + x.min(y), a.c0 + x.max(y));
        }
        Value::Area(i, a)
    }
}

/// 参数是文字、数字时算不下去，直接把错误当结果。
macro_rules! ok {
    ($e:expr) => {
        match $e {
            Ok(v) => v,
            Err(e) => return Some(e),
        }
    };
}

fn round_to(v: f64, d: f64, f: fn(f64) -> f64) -> f64 {
    let k = 10f64.powi(d.clamp(-300.0, 300.0) as i32);
    let x = v * k;
    // 2.675 存下来是 2.67499…，按写出来的数四舍五入。
    let near = x.round();
    let x = if (x - near).abs() < x.abs() * 1e-14 {
        near
    } else {
        x
    };
    let y = x.abs()
        + if (x.abs().fract() - 0.5).abs() < 1e-9 {
            1e-9
        } else {
            0.0
        };
    f(y).copysign(v) / k
}

impl Scene<'_> {
    /// 参数里的数字：格子里的文字和逻辑值跳过，直接写的照算。
    fn numbers(&self, args: &[Value]) -> Option<Result<Vec<f64>, Value>> {
        let mut out = Vec::new();
        let mut bad = None;
        for a in args {
            let direct = !matches!(a, Value::Area(..) | Value::List(_));
            self.each(a, &mut |v| match v {
                Value::Number(v) => out.push(*v),
                Value::Error(e) => {
                    bad.get_or_insert(Value::Error(e));
                }
                Value::Bool(b) if direct => out.push(f64::from(u8::from(*b))),
                Value::Text(t) if direct => match parse_number(t) {
                    Some(v) => out.push(v),
                    None => {
                        bad.get_or_insert(VALUE);
                    }
                },
                _ => {}
            })?;
        }
        Some(bad.map_or(Ok(out), Err))
    }

    /// `…IFS`：满足全部条件的位置。
    fn chosen(&self, pairs: &[Value]) -> Option<Vec<bool>> {
        let mut out: Vec<bool> = Vec::new();
        for p in pairs.chunks_exact(2) {
            let test = criterion(&self.single(p[1].clone()));
            let mut i = 0;
            self.each(&p[0], &mut |v| {
                let hit = test(v);
                match out.get_mut(i) {
                    Some(o) => *o &= hit,
                    None => out.push(hit),
                }
                i += 1;
            })?;
        }
        Some(out)
    }

    fn at_chosen(&self, v: &Value, mask: &[bool]) -> Option<Vec<f64>> {
        let (mut i, mut out) = (0, Vec::new());
        // 求和区域按条件区域的大小来。
        self.each(v, &mut |v| {
            if let (Some(true), Value::Number(v)) = (mask.get(i), v) {
                out.push(*v);
            }
            i += 1;
        })?;
        Some(out)
    }

    /// 在一列（一行）里找。`mode`：0 完全一样，1 不大于的最后一个，-1 不小于的最后一个。
    fn find(&self, what: &Value, v: &Value, mode: i32) -> Option<Option<usize>> {
        let (mut i, mut hit, mut done) = (0, None, false);
        self.each(v, &mut |x| {
            if !done {
                let kind = std::mem::discriminant(x) == std::mem::discriminant(what);
                match mode {
                    0 => {
                        let same = match (what, x) {
                            (Value::Text(p), Value::Text(t)) => matches_text(p, t),
                            _ => kind && order(what, x).is_eq(),
                        };
                        if same {
                            (hit, done) = (Some(i), true);
                        }
                    }
                    1 if kind => {
                        if order(x, what).is_le() {
                            hit = Some(i)
                        } else {
                            done = true
                        }
                    }
                    -1 if kind => {
                        if order(x, what).is_ge() {
                            hit = Some(i)
                        } else {
                            done = true
                        }
                    }
                    _ => {}
                }
            }
            i += 1;
        })?;
        Some(hit)
    }

    #[allow(clippy::too_many_lines, reason = "一个函数一行，拆开反而难找")]
    fn call(&self, name: &str, args: &[Option<Expr>]) -> Answer {
        let arrays = matches!(
            name,
            "SUMPRODUCT" | "INDEX" | "MATCH" | "LOOKUP" | "XLOOKUP" | "AGGREGATE" | "MMULT"
        );
        let within = Scene {
            array: self.array || arrays,
            ..*self
        };
        let raw = |i: usize| -> Answer {
            match args.get(i) {
                Some(Some(e)) => within.eval(e),
                _ => Some(Value::Blank),
            }
        };
        let given = |i: usize| matches!(args.get(i), Some(Some(_)));
        let one = |i: usize| -> Answer { Some(self.single(raw(i)?)) };
        let num = |i: usize| -> Option<Result<f64, Value>> { Some(self.number(raw(i)?)) };
        let num_or = |i: usize, d: f64| -> Option<Result<f64, Value>> {
            if given(i) { num(i) } else { Some(Ok(d)) }
        };
        let txt = |i: usize| -> Option<Result<String, Value>> { Some(text(&one(i)?)) };
        let truth = |v: Value| -> Result<bool, Value> {
            match self.single(v) {
                Value::Bool(b) => Ok(b),
                Value::Number(v) => Ok(v != 0.0),
                Value::Blank => Ok(false),
                Value::Text(t) if t.eq_ignore_ascii_case("true") => Ok(true),
                Value::Text(t) if t.eq_ignore_ascii_case("false") => Ok(false),
                e @ Value::Error(_) => Err(e),
                _ => Err(VALUE),
            }
        };
        // 不用先把参数全算出来的。
        match name {
            "IF" => {
                let t = ok!(truth(raw(0)?));
                return match (t, given(1), given(2)) {
                    (true, true, _) => raw(1),
                    (true, false, _) => Some(Value::Number(0.0)),
                    (false, _, true) => raw(2),
                    (false, ..) => Some(if args.len() > 2 {
                        Value::Number(0.0)
                    } else {
                        Value::Bool(false)
                    }),
                };
            }
            "IFS" => {
                for i in (0..args.len()).step_by(2) {
                    if ok!(truth(raw(i)?)) {
                        return raw(i + 1);
                    }
                }
                return Some(NA);
            }
            "IFERROR" => {
                return Some(match self.single(raw(0)?) {
                    Value::Error(_) => raw(1)?,
                    v => v,
                });
            }
            "IFNA" => {
                return Some(match self.single(raw(0)?) {
                    Value::Error("#N/A") => raw(1)?,
                    v => v,
                });
            }
            "CHOOSE" => {
                return Some(match ok!(num(0)?) as usize {
                    0 => VALUE,
                    i if i < args.len() => raw(i)?,
                    _ => VALUE,
                });
            }
            "SWITCH" => {
                let v = one(0)?;
                let mut i = 1;
                while i + 1 < args.len() {
                    if order(&v, &one(i)?).is_eq() {
                        return raw(i + 1);
                    }
                    i += 2;
                }
                return if i < args.len() { raw(i) } else { Some(NA) };
            }
            _ => {}
        }
        let all: Vec<Value> = (0..args.len()).map(raw).collect::<Option<_>>()?;
        let nums = |from: usize| self.numbers(all.get(from..).unwrap_or(&[]));
        let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
        let spread = |v: &[f64], k: f64| {
            let m = mean(v);
            v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / (v.len() as f64 - k)
        };
        let sorted = |mut v: Vec<f64>| {
            v.sort_by(f64::total_cmp);
            v
        };
        let share = |v: &[f64], k: f64| {
            let p = k * (v.len() as f64 - 1.0);
            let i = p.floor() as usize;
            v[i] + (v.get(i + 1).unwrap_or(&v[i]) - v[i]) * p.fract()
        };
        let per_item = |f: &dyn Fn(f64) -> f64| -> Answer {
            self.map(all.first()?, &|v| match self.number(v) {
                Ok(v) => n(f(v)),
                Err(e) => e,
            })
        };
        let kind = |f: &dyn Fn(&Value) -> bool| -> Answer {
            self.map(all.first()?, &|v| Value::Bool(f(&v)))
        };
        let first_cell = || match all.first() {
            Some(Value::Area(_, a)) => (a.r0, a.c0),
            _ => self.at,
        };
        Some(match name {
            "TRUE" => Value::Bool(true),
            "FALSE" => Value::Bool(false),
            "NA" => NA,
            "PI" => n(std::f64::consts::PI),
            "TODAY" => n(now().floor()),
            "NOW" => n(now()),
            "SUM" => n(ok!(nums(0)?).iter().sum()),
            "AVERAGE" => {
                let v = ok!(nums(0)?);
                if v.is_empty() { DIV } else { n(mean(&v)) }
            }
            "MIN" => n(ok!(nums(0)?).into_iter().reduce(f64::min).unwrap_or(0.0)),
            "MAX" => n(ok!(nums(0)?).into_iter().reduce(f64::max).unwrap_or(0.0)),
            "PRODUCT" => n(ok!(nums(0)?).iter().product()),
            "SUMSQ" => n(ok!(nums(0)?).iter().map(|v| v * v).sum()),
            "COUNT" | "COUNTA" | "COUNTBLANK" => {
                let mut k = 0.0;
                for a in &all {
                    let direct = !matches!(a, Value::Area(..) | Value::List(_));
                    if let (Value::Area(_, x), "COUNTBLANK") = (a, name) {
                        k += f64::from(x.r1 - x.r0 + 1) * f64::from(x.c1 - x.c0 + 1);
                    }
                    self.each(a, &mut |v| match name {
                        "COUNT" => {
                            k += f64::from(u8::from(
                                matches!(v, Value::Number(_))
                                    || direct && matches!(v, Value::Bool(_)),
                            ))
                        }
                        "COUNTA" => k += f64::from(u8::from(!matches!(v, Value::Blank))),
                        _ => {
                            if !matches!(v, Value::Blank)
                                && !matches!(v, Value::Text(t) if t.is_empty())
                            {
                                k -= 1.0
                            }
                        }
                    })?;
                }
                n(k)
            }
            "MEDIAN" => {
                let v = sorted(ok!(nums(0)?));
                if v.is_empty() { NUM } else { n(share(&v, 0.5)) }
            }
            "STDEV" | "STDEV.S" | "VAR" | "VAR.S" | "STDEV.P" | "STDEVP" | "VAR.P" | "VARP" => {
                let v = ok!(nums(0)?);
                let k = if name.ends_with('P') { 0.0 } else { 1.0 };
                if (v.len() as f64) <= k {
                    return Some(DIV);
                }
                let s = spread(&v, k);
                n(if name.starts_with("ST") { s.sqrt() } else { s })
            }
            "LARGE" | "SMALL" => {
                let v = sorted(ok!(self.numbers(&all[..1])?));
                let k = ok!(num(1)?) as usize;
                if k == 0 || k > v.len() {
                    return Some(NUM);
                }
                n(if name == "LARGE" {
                    v[v.len() - k]
                } else {
                    v[k - 1]
                })
            }
            "PERCENTILE" | "PERCENTILE.INC" | "QUARTILE" | "QUARTILE.INC" => {
                let v = sorted(ok!(self.numbers(&all[..1])?));
                let k = ok!(num(1)?) / if name.starts_with('Q') { 4.0 } else { 1.0 };
                if v.is_empty() || !(0.0..=1.0).contains(&k) {
                    return Some(NUM);
                }
                n(share(&v, k))
            }
            "MODE" | "MODE.SNGL" => {
                let v = ok!(nums(0)?);
                let times = |x: f64| v.iter().filter(|y| **y == x).count();
                let best = v.iter().copied().fold((1, None), |b, x| {
                    let t = times(x);
                    if t > b.0 { (t, Some(x)) } else { b }
                });
                best.1.map_or(NA, n)
            }
            "RANK" | "RANK.EQ" | "RANK.AVG" => {
                let x = ok!(num(0)?);
                let v = ok!(self.numbers(&all[1..2])?);
                let up = ok!(num_or(2, 0.0)?) != 0.0;
                if !v.contains(&x) {
                    return Some(NA);
                }
                n(1.0
                    + v.iter()
                        .filter(|y| if up { **y < x } else { **y > x })
                        .count() as f64)
            }
            "SUMPRODUCT" => {
                let size = self.size(all.first()?);
                if all.iter().any(|a| self.size(a) != size) {
                    return Some(VALUE);
                }
                let mut total: Vec<f64> = Vec::new();
                let mut bad = None;
                for (k, a) in all.iter().enumerate() {
                    let mut i = 0;
                    self.each(a, &mut |v| {
                        let v = match v {
                            Value::Number(v) => *v,
                            Value::Error(e) => {
                                bad.get_or_insert(Value::Error(e));
                                0.0
                            }
                            _ => 0.0,
                        };
                        if k == 0 {
                            total.push(v)
                        } else if let Some(t) = total.get_mut(i) {
                            *t *= v
                        }
                        i += 1;
                    })?;
                    total.truncate(i);
                }
                if let Some(e) = bad {
                    return Some(e);
                }
                n(total.iter().sum())
            }
            "SUBTOTAL" | "AGGREGATE" => {
                let f = ok!(num(0)?) as u32 % 100;
                let v = nums(if name == "SUBTOTAL" { 1 } else { 2 })?;
                let v = if name == "SUBTOTAL" {
                    ok!(v)
                } else {
                    v.unwrap_or_default()
                };
                match f {
                    1 if v.is_empty() => DIV,
                    1 => n(mean(&v)),
                    2 | 3 => n(v.len() as f64),
                    4 => n(v.into_iter().reduce(f64::max).unwrap_or(0.0)),
                    5 => n(v.into_iter().reduce(f64::min).unwrap_or(0.0)),
                    6 => n(v.iter().product()),
                    9 => n(v.iter().sum()),
                    _ => return None,
                }
            }
            "COUNTIF" | "COUNTIFS" => {
                let v = self.chosen(&all)?;
                n(v.iter().filter(|b| **b).count() as f64)
            }
            "SUMIF" | "AVERAGEIF" => {
                let mask = self.chosen(&all[..2.min(all.len())])?;
                let area = match (all.first()?, all.get(2)) {
                    (Value::Area(_, k), Some(Value::Area(t, a))) if given(2) => Value::Area(
                        *t,
                        Area {
                            r1: a.r0 + (k.r1 - k.r0),
                            c1: a.c0 + (k.c1 - k.c0),
                            ..*a
                        },
                    ),
                    (first, _) => first.clone(),
                };
                let v = self.at_chosen(&area, &mask)?;
                if name == "SUMIF" {
                    n(v.iter().sum())
                } else if v.is_empty() {
                    DIV
                } else {
                    n(mean(&v))
                }
            }
            "SUMIFS" | "AVERAGEIFS" | "MAXIFS" | "MINIFS" => {
                let mask = self.chosen(&all[1..])?;
                let v = self.at_chosen(all.first()?, &mask)?;
                match name {
                    "SUMIFS" => n(v.iter().sum()),
                    "MAXIFS" => n(v.into_iter().reduce(f64::max).unwrap_or(0.0)),
                    "MINIFS" => n(v.into_iter().reduce(f64::min).unwrap_or(0.0)),
                    _ => {
                        if v.is_empty() {
                            DIV
                        } else {
                            n(mean(&v))
                        }
                    }
                }
            }
            "AND" | "OR" | "XOR" => {
                let (mut yes, mut no, mut bad) = (0u32, 0u32, None);
                for a in &all {
                    let direct = !matches!(a, Value::Area(..));
                    self.each(a, &mut |v| match v {
                        Value::Blank => {}
                        Value::Text(_) if !direct => {}
                        v => match truth(v.clone()) {
                            Ok(true) => yes += 1,
                            Ok(false) => no += 1,
                            Err(e) => {
                                bad.get_or_insert(e);
                            }
                        },
                    })?;
                }
                if let Some(e) = bad {
                    return Some(e);
                }
                Value::Bool(match name {
                    "AND" => no == 0,
                    "OR" => yes > 0,
                    _ => yes % 2 == 1,
                })
            }
            "NOT" => Value::Bool(!ok!(truth(raw(0)?))),
            "ABS" => per_item(&f64::abs)?,
            "INT" => per_item(&f64::floor)?,
            "SIGN" => per_item(&|v| if v == 0.0 { 0.0 } else { v.signum() })?,
            "SQRT" => per_item(&f64::sqrt)?,
            "EXP" => per_item(&f64::exp)?,
            "LN" => per_item(&f64::ln)?,
            "LOG10" => per_item(&f64::log10)?,
            "SIN" => per_item(&f64::sin)?,
            "COS" => per_item(&f64::cos)?,
            "TAN" => per_item(&f64::tan)?,
            "ASIN" => per_item(&f64::asin)?,
            "ACOS" => per_item(&f64::acos)?,
            "ATAN" => per_item(&f64::atan)?,
            "RADIANS" => per_item(&f64::to_radians)?,
            "DEGREES" => per_item(&f64::to_degrees)?,
            "EVEN" => per_item(&|v| ((v.abs() / 2.0).ceil() * 2.0).copysign(v))?,
            "ODD" => {
                per_item(&|v| (((v.abs() - 1.0) / 2.0).ceil().max(0.0) * 2.0 + 1.0).copysign(v))?
            }
            "N" => match one(0)? {
                Value::Number(v) => n(v),
                Value::Bool(b) => n(f64::from(u8::from(b))),
                e @ Value::Error(_) => e,
                _ => n(0.0),
            },
            "T" => match one(0)? {
                t @ (Value::Text(_) | Value::Error(_)) => t,
                _ => Value::Text(String::new()),
            },
            "ATAN2" => {
                let (x, y) = (ok!(num(0)?), ok!(num(1)?));
                n(y.atan2(x))
            }
            "LOG" => {
                let (x, b) = (ok!(num(0)?), ok!(num_or(1, 10.0)?));
                n(x.ln() / b.ln())
            }
            "POWER" => {
                let (x, y) = (ok!(num(0)?), ok!(num(1)?));
                n(x.powf(y))
            }
            "FACT" => {
                let x = ok!(num(0)?);
                if !(0.0..171.0).contains(&x) {
                    NUM
                } else {
                    n((1..=x as u32).map(f64::from).product())
                }
            }
            "MOD" => {
                let (x, y) = (ok!(num(0)?), ok!(num(1)?));
                if y == 0.0 {
                    DIV
                } else {
                    n(x - y * (x / y).floor())
                }
            }
            "QUOTIENT" => {
                let (x, y) = (ok!(num(0)?), ok!(num(1)?));
                if y == 0.0 { DIV } else { n((x / y).trunc()) }
            }
            "ROUND" | "ROUNDUP" | "ROUNDDOWN" | "TRUNC" => {
                let d = ok!(num_or(1, 0.0)?);
                let f: fn(f64) -> f64 = match name {
                    "ROUND" => f64::round,
                    "ROUNDUP" => |v| (v - 1e-9).ceil(),
                    _ => |v| (v + 1e-12).floor(),
                };
                self.map(&all[0], &|v| match self.number(v) {
                    Ok(v) => n(round_to(v, d, f)),
                    Err(e) => e,
                })?
            }
            "CEILING" | "FLOOR" | "CEILING.MATH" | "FLOOR.MATH" | "MROUND" => {
                let (x, s) = (ok!(num(0)?), ok!(num_or(1, 1.0)?).abs());
                if s == 0.0 {
                    return Some(n(0.0));
                }
                let k = x / s;
                let k = if (k - k.round()).abs() < 1e-10 {
                    k.round()
                } else {
                    k
                };
                n(s * match name {
                    "MROUND" => k.round(),
                    _ if name.starts_with('C') => k.ceil(),
                    _ => k.floor(),
                })
            }
            // 文字
            "LEN" => n(ok!(txt(0)?).encode_utf16().count() as f64),
            "LEFT" | "RIGHT" => {
                let (t, k) = (ok!(txt(0)?), ok!(num_or(1, 1.0)?).max(0.0) as usize);
                let all: Vec<char> = t.chars().collect();
                let k = k.min(all.len());
                Value::Text(if name == "LEFT" {
                    all[..k].iter().collect()
                } else {
                    all[all.len() - k..].iter().collect()
                })
            }
            "MID" => {
                let (t, from, k) = (ok!(txt(0)?), ok!(num(1)?), ok!(num(2)?));
                if from < 1.0 || k < 0.0 {
                    return Some(VALUE);
                }
                Value::Text(t.chars().skip(from as usize - 1).take(k as usize).collect())
            }
            "UPPER" => Value::Text(ok!(txt(0)?).to_uppercase()),
            "LOWER" => Value::Text(ok!(txt(0)?).to_lowercase()),
            "PROPER" => {
                let mut start = true;
                Value::Text(
                    ok!(txt(0)?)
                        .chars()
                        .flat_map(|c| {
                            let v: Vec<char> = if start {
                                c.to_uppercase().collect()
                            } else {
                                c.to_lowercase().collect()
                            };
                            start = !c.is_alphabetic();
                            v
                        })
                        .collect(),
                )
            }
            "TRIM" => Value::Text(
                ok!(txt(0)?)
                    .split(' ')
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" "),
            ),
            "CLEAN" => Value::Text(ok!(txt(0)?).chars().filter(|c| !c.is_control()).collect()),
            "CONCATENATE" | "CONCAT" => {
                let (mut s, mut bad) = (String::new(), None);
                for a in &all {
                    self.each(a, &mut |v| match text(v) {
                        Ok(t) => s.push_str(&t),
                        Err(e) => {
                            bad.get_or_insert(e);
                        }
                    })?;
                }
                bad.unwrap_or(Value::Text(s))
            }
            "TEXTJOIN" => {
                let sep = ok!(txt(0)?);
                let skip = ok!(truth(raw(1)?));
                let (mut v, mut bad) = (Vec::new(), None);
                for a in all.get(2..)? {
                    self.each(a, &mut |x| match text(x) {
                        Ok(t) => {
                            if !(skip && t.is_empty()) {
                                v.push(t)
                            }
                        }
                        Err(e) => {
                            bad.get_or_insert(e);
                        }
                    })?;
                }
                bad.unwrap_or_else(|| Value::Text(v.join(&sep)))
            }
            "REPT" => {
                let (t, k) = (ok!(txt(0)?), ok!(num(1)?).clamp(0.0, 32767.0) as usize);
                if t.len() * k > 200_000 {
                    VALUE
                } else {
                    Value::Text(t.repeat(k))
                }
            }
            "SUBSTITUTE" => {
                let (t, a, b) = (ok!(txt(0)?), ok!(txt(1)?), ok!(txt(2)?));
                if a.is_empty() {
                    return Some(Value::Text(t));
                }
                if !given(3) {
                    return Some(Value::Text(t.replace(&a, &b)));
                }
                let k = ok!(num(3)?) as usize;
                let at = t.match_indices(&a).nth(k.checked_sub(1)?).map(|m| m.0);
                Value::Text(at.map_or_else(
                    || t.clone(),
                    |i| format!("{}{b}{}", &t[..i], &t[i + a.len()..]),
                ))
            }
            "REPLACE" => {
                let (t, from, k, new) = (
                    ok!(txt(0)?),
                    ok!(num(1)?).max(1.0) as usize - 1,
                    ok!(num(2)?).max(0.0) as usize,
                    ok!(txt(3)?),
                );
                let c: Vec<char> = t.chars().collect();
                let (a, b) = (from.min(c.len()), (from + k).min(c.len()));
                Value::Text(
                    c[..a].iter().collect::<String>() + &new + &c[b..].iter().collect::<String>(),
                )
            }
            "FIND" | "SEARCH" => {
                let (a, t, from) = (
                    ok!(txt(0)?),
                    ok!(txt(1)?),
                    ok!(num_or(2, 1.0)?).max(1.0) as usize - 1,
                );
                let c: Vec<char> = t.chars().collect();
                let hit = if name == "FIND" {
                    let p: Vec<char> = a.chars().collect();
                    (from..=c.len().saturating_sub(p.len()))
                        .find(|i| c.get(*i..i + p.len()) == Some(&p[..]))
                } else {
                    let p = format!("{a}*");
                    (from..=c.len()).find(|i| matches_text(&p, &c[*i..].iter().collect::<String>()))
                };
                hit.map_or(VALUE, |i| n(i as f64 + 1.0))
            }
            "EXACT" => Value::Bool(ok!(txt(0)?) == ok!(txt(1)?)),
            "TEXT" => {
                let code = ok!(txt(1)?);
                match one(0)? {
                    e @ Value::Error(_) => e,
                    Value::Text(t) => match parse_number(&t) {
                        Some(v) => Value::Text(format::show(v, &code, self.book.old_mac).text),
                        None => Value::Text(format::show_text(&t, &code).text),
                    },
                    v => Value::Text(
                        format::show(ok!(self.number(v)), &code, self.book.old_mac).text,
                    ),
                }
            }
            "FIXED" => {
                let (v, d) = (ok!(num(0)?), ok!(num_or(1, 2.0)?).clamp(0.0, 30.0) as usize);
                Value::Text(
                    format::show(
                        v,
                        &format!("#,##0{}{}", if d > 0 { "." } else { "" }, "0".repeat(d)),
                        false,
                    )
                    .text,
                )
            }
            "VALUE" | "DATEVALUE" | "TIMEVALUE" => parse_number(&ok!(txt(0)?)).map_or(VALUE, n),
            "CHAR" | "UNICHAR" => {
                char::from_u32(ok!(num(0)?) as u32).map_or(VALUE, |c| Value::Text(c.to_string()))
            }
            "CODE" | "UNICODE" => ok!(txt(0)?)
                .chars()
                .next()
                .map_or(VALUE, |c| n(f64::from(c as u32))),
            "HYPERLINK" => {
                if given(1) {
                    one(1)?
                } else {
                    one(0)?
                }
            }
            // 日期
            "DATE" => {
                let (y, m, d) = (ok!(num(0)?), ok!(num(1)?), ok!(num(2)?));
                let y = if y < 1900.0 { y + 1900.0 } else { y };
                n(serial(y as i64, m as i64, d as i64))
            }
            "TIME" => {
                let (h, m, s) = (ok!(num(0)?), ok!(num(1)?), ok!(num(2)?));
                n(((h * 3600.0 + m * 60.0 + s) / 86400.0).rem_euclid(1.0))
            }
            "YEAR" => n(ymd(ok!(num(0)?)).0 as f64),
            "MONTH" => n(ymd(ok!(num(0)?)).1 as f64),
            "DAY" => n(ymd(ok!(num(0)?)).2 as f64),
            "HOUR" | "MINUTE" | "SECOND" => {
                let s = (ok!(num(0)?).rem_euclid(1.0) * 86400.0).round() as i64 % 86400;
                n(match name {
                    "HOUR" => s / 3600,
                    "MINUTE" => s / 60 % 60,
                    _ => s % 60,
                } as f64)
            }
            "WEEKDAY" => {
                let (v, k) = (ok!(num(0)?), ok!(num_or(1, 1.0)?) as i64);
                // 星期日是 0。
                let w = (v.floor() as i64 - 1).rem_euclid(7);
                n(match k {
                    1 | 17 => w + 1,
                    2 | 11 => (w + 6) % 7 + 1,
                    3 => (w + 6) % 7,
                    12..=16 => (w + 18 - k) % 7 + 1,
                    _ => return Some(NUM),
                } as f64)
            }
            "WEEKNUM" | "ISOWEEKNUM" => {
                let v = ok!(num(0)?).floor();
                let y = ymd(v).0;
                if name == "ISOWEEKNUM" || ok!(num_or(1, 1.0)?) == 21.0 {
                    let thursday = v - ((v as i64 - 2).rem_euclid(7)) as f64 + 3.0;
                    return Some(n(((thursday - serial(ymd(thursday).0, 1, 1)) / 7.0)
                        .floor()
                        + 1.0));
                }
                let monday = ok!(num_or(1, 1.0)?) == 2.0 || ok!(num_or(1, 1.0)?) == 11.0;
                let jan = serial(y, 1, 1);
                let first = (jan as i64 - if monday { 2 } else { 1 }).rem_euclid(7) as f64;
                n(((v - jan + first) / 7.0).floor() + 1.0)
            }
            "DAYS" => n(ok!(num(0)?).floor() - ok!(num(1)?).floor()),
            "EDATE" | "EOMONTH" => {
                let (y, m, d) = ymd(ok!(num(0)?));
                let k = ok!(num(1)?).trunc() as i64;
                let last = ymd(serial(y, m + k + 1, 0)).2;
                n(serial(
                    y,
                    m + k,
                    if name == "EDATE" { d.min(last) } else { last },
                ))
            }
            "DATEDIF" => {
                let (a, b, u) = (
                    ok!(num(0)?).floor(),
                    ok!(num(1)?).floor(),
                    ok!(txt(2)?).to_ascii_uppercase(),
                );
                if a > b {
                    return Some(NUM);
                }
                let ((y0, m0, d0), (y1, m1, d1)) = (ymd(a), ymd(b));
                let months = (y1 - y0) * 12 + m1 - m0 - i64::from(d1 < d0);
                n(match u.as_str() {
                    "D" => b - a,
                    "M" => months as f64,
                    "Y" => (months / 12) as f64,
                    "YM" => (months % 12) as f64,
                    "MD" => b - serial(y0, m0 + months, d0),
                    "YD" => b - serial(y0 + months / 12, m0, d0),
                    _ => return Some(NUM),
                })
            }
            "NETWORKDAYS" | "WORKDAY" => {
                let a = ok!(num(0)?).floor() as i64;
                let b = ok!(num(1)?).trunc() as i64;
                let off: Vec<i64> = ok!(self.numbers(all.get(2..).unwrap_or(&[]))?)
                    .iter()
                    .map(|v| v.floor() as i64)
                    .collect();
                let works = |d: i64| (d - 2).rem_euclid(7) < 5 && !off.contains(&d);
                if name == "NETWORKDAYS" {
                    self.step((a - b).unsigned_abs().min(400_000) as u32)?;
                    let k = (a.min(b)..=a.max(b)).filter(|d| works(*d)).count() as f64;
                    return Some(n(if a > b { -k } else { k }));
                }
                self.step(b.unsigned_abs().min(400_000) as u32)?;
                let (mut d, mut left) = (a, b.abs());
                while left > 0 {
                    d += b.signum();
                    left -= i64::from(works(d));
                }
                n(d as f64)
            }
            // 查找
            "VLOOKUP" | "HLOOKUP" => {
                let what = one(0)?;
                let Some(Value::Area(t, a)) = all.get(1).cloned() else {
                    return None;
                };
                let k = ok!(num(2)?) as u32;
                let exact = given(3) && !ok!(truth(raw(3)?)) || args.len() > 3 && !given(3);
                let down = name == "VLOOKUP";
                let line = if down {
                    Area { c1: a.c0, ..a }
                } else {
                    Area { r1: a.r0, ..a }
                };
                if k == 0 {
                    return Some(VALUE);
                }
                match self.find(&what, &Value::Area(t, line), i32::from(!exact))? {
                    Some(i) if down && a.c0 + k - 1 <= a.c1 => {
                        self.cell(t, a.r0 + i as u32, a.c0 + k - 1)?
                    }
                    Some(i) if !down && a.r0 + k - 1 <= a.r1 => {
                        self.cell(t, a.r0 + k - 1, a.c0 + i as u32)?
                    }
                    Some(_) => REF,
                    None => NA,
                }
            }
            "MATCH" => {
                let mode = ok!(num_or(2, 1.0)?);
                let mode = if mode > 0.0 {
                    1
                } else if mode < 0.0 {
                    -1
                } else {
                    0
                };
                self.find(&one(0)?, all.get(1)?, mode)?
                    .map_or(NA, |i| n(i as f64 + 1.0))
            }
            "LOOKUP" | "XLOOKUP" => {
                let mode = i32::from(name == "LOOKUP");
                let to = if given(2) { all.get(2)? } else { all.get(1)? };
                match self.find(&one(0)?, all.get(1)?, mode)? {
                    Some(i) => {
                        let (h, w) = self.size(to);
                        if h > 1 && w > 1 {
                            return None;
                        }
                        if h > 1 {
                            self.pick(to, i, 0)?
                        } else {
                            self.pick(to, 0, i)?
                        }
                    }
                    None if name == "XLOOKUP" && given(3) => one(3)?,
                    None => NA,
                }
            }
            "INDEX" => {
                let (r, c) = (ok!(num_or(1, 0.0)?) as usize, ok!(num_or(2, 0.0)?) as usize);
                let v = all.first()?;
                let (h, w) = self.size(v);
                // 只给一个数时，横排的按列取。
                let (r, c) = if !given(2) && h == 1 && w > 1 {
                    (1, r)
                } else {
                    (r, c)
                };
                if r > h || c > w {
                    return Some(REF);
                }
                match (v, r, c) {
                    (Value::Area(t, a), 0, 0) => Value::Area(*t, *a),
                    (Value::Area(t, a), 0, c) => Value::Area(
                        *t,
                        Area {
                            c0: a.c0 + c as u32 - 1,
                            c1: a.c0 + c as u32 - 1,
                            ..*a
                        },
                    ),
                    (Value::Area(t, a), r, 0) if w > 1 => Value::Area(
                        *t,
                        Area {
                            r0: a.r0 + r as u32 - 1,
                            r1: a.r0 + r as u32 - 1,
                            ..*a
                        },
                    ),
                    (Value::Area(t, a), r, c) => Value::Area(
                        *t,
                        Area::one(a.r0 + r as u32 - 1, a.c0 + c.max(1) as u32 - 1),
                    ),
                    (v, r, c) => self.pick(v, r.max(1) - 1, c.max(1) - 1)?,
                }
            }
            "OFFSET" => {
                let Some(Value::Area(t, a)) = all.first() else {
                    return Some(VALUE);
                };
                let (dr, dc) = (ok!(num(1)?) as i64, ok!(num(2)?) as i64);
                let (h, w) = (
                    ok!(num_or(3, f64::from(a.r1 - a.r0 + 1))?) as i64,
                    ok!(num_or(4, f64::from(a.c1 - a.c0 + 1))?) as i64,
                );
                let (r, c) = (i64::from(a.r0) + dr, i64::from(a.c0) + dc);
                if r < 0 || c < 0 || h < 1 || w < 1 || r + h > 1_048_576 || c + w > 16384 {
                    return Some(REF);
                }
                Value::Area(
                    *t,
                    Area {
                        r0: r as u32,
                        c0: c as u32,
                        r1: (r + h - 1) as u32,
                        c1: (c + w - 1) as u32,
                    },
                )
            }
            "INDIRECT" => {
                let e = parse(&ok!(txt(0)?))?;
                match e {
                    Expr::Ref(..) | Expr::Name(..) | Expr::Table(..) => {
                        return Scene {
                            shift: (0, 0),
                            deep: self.deep + 1,
                            ..*self
                        }
                        .eval(&e);
                    }
                    _ => REF,
                }
            }
            "ADDRESS" => {
                let (r, c, k) = (
                    ok!(num(0)?) as u32,
                    ok!(num(1)?) as u32,
                    ok!(num_or(2, 1.0)?) as u32,
                );
                let l = super::grid::letters(c.checked_sub(1)?);
                Value::Text(match k {
                    1 => format!("${l}${r}"),
                    2 => format!("{l}${r}"),
                    3 => format!("${l}{r}"),
                    _ => format!("{l}{r}"),
                })
            }
            "ROW" => n(f64::from(first_cell().0) + 1.0),
            "COLUMN" => n(f64::from(first_cell().1) + 1.0),
            "ROWS" => n(self.size(all.first()?).0 as f64),
            "COLUMNS" => n(self.size(all.first()?).1 as f64),
            // 是什么
            "ISBLANK" => kind(&|v| matches!(v, Value::Blank))?,
            "ISNUMBER" => kind(&|v| matches!(v, Value::Number(_)))?,
            "ISTEXT" => kind(&|v| matches!(v, Value::Text(_)))?,
            "ISNONTEXT" => kind(&|v| !matches!(v, Value::Text(_)))?,
            "ISLOGICAL" => kind(&|v| matches!(v, Value::Bool(_)))?,
            "ISERROR" => kind(&|v| matches!(v, Value::Error(_)))?,
            "ISERR" => kind(&|v| matches!(v, Value::Error(e) if *e != "#N/A"))?,
            "ISNA" => kind(&|v| matches!(v, Value::Error("#N/A")))?,
            "ISEVEN" => Value::Bool(ok!(num(0)?).trunc() % 2.0 == 0.0),
            "ISODD" => Value::Bool(ok!(num(0)?).trunc() % 2.0 != 0.0),
            // 钱
            "PMT" | "PV" | "FV" | "NPER" | "IPMT" | "PPMT" => {
                let split = matches!(name, "IPMT" | "PPMT");
                let k = usize::from(split);
                let rate = ok!(num(0)?);
                let (a, b, c) = (ok!(num(1 + k)?), ok!(num(2 + k)?), ok!(num_or(3 + k, 0.0)?));
                let due = ok!(num_or(4 + k, 0.0)?);
                let grow = |t: f64| (1.0 + rate).powf(t);
                let pay = |t: f64, pv: f64, fv: f64| {
                    if rate == 0.0 {
                        -(pv + fv) / t
                    } else {
                        -(pv * grow(t) + fv) * rate / ((1.0 + rate * due) * (grow(t) - 1.0))
                    }
                };
                match name {
                    "PMT" => n(pay(a, b, c)),
                    "PV" => n(if rate == 0.0 {
                        -(c + b * a)
                    } else {
                        -(c + b * (1.0 + rate * due) * (grow(a) - 1.0) / rate) / grow(a)
                    }),
                    "FV" => n(if rate == 0.0 {
                        -(c + b * a)
                    } else {
                        -(c * grow(a) + b * (1.0 + rate * due) * (grow(a) - 1.0) / rate)
                    }),
                    "NPER" => n(if rate == 0.0 {
                        -(b + c) / a
                    } else {
                        let q = a * (1.0 + rate * due);
                        ((q - c * rate) / (q + b * rate)).ln() / (1.0 + rate).ln()
                    }),
                    _ => {
                        let t = ok!(num(1)?);
                        let p = pay(a, b, c);
                        let before = if rate == 0.0 {
                            b + p * (t - 1.0)
                        } else {
                            b * grow(t - 1.0)
                                + p * (1.0 + rate * due) * (grow(t - 1.0) - 1.0) / rate
                        };
                        let i = if due != 0.0 && t == 1.0 {
                            0.0
                        } else {
                            -before * rate / if due != 0.0 { 1.0 + rate } else { 1.0 }
                        };
                        n(if name == "IPMT" { i } else { p - i })
                    }
                }
            }
            "NPV" => {
                let r = ok!(num(0)?);
                n(ok!(nums(1)?)
                    .iter()
                    .enumerate()
                    .map(|(i, v)| v / (1.0 + r).powi(i as i32 + 1))
                    .sum())
            }
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::grid::{Cell, Phrase, Row};
    use super::*;
    use std::sync::Arc;

    fn book() -> Book {
        // A1:A4 = 1 2 3 文字，B1:B4 = 10 20 30 40
        let rows = (0..4u32)
            .map(|r| {
                let a = if r == 3 {
                    Stored::Text(Arc::new(Phrase::plain("苹果")))
                } else {
                    Stored::Number(f64::from(r) + 1.0)
                };
                let cells = vec![
                    Cell {
                        col: 0,
                        style: 0,
                        value: a,
                    },
                    Cell {
                        col: 1,
                        style: 0,
                        value: Stored::Number(f64::from(r + 1) * 10.0),
                    },
                ];
                Row {
                    n: r,
                    cells,
                    ..Row::default()
                }
            })
            .collect();
        let tab = Tab {
            name: "表 1".into(),
            rows,
            xs: vec![0.0; 4],
            ys: vec![0.0; 6],
            ..Tab::default()
        };
        Book::of(vec![tab])
    }

    fn run(f: &str) -> Answer {
        let b = book();
        evaluate(&Formula::new(f, (0, 0)), &b, &b.tabs[0], 0, 0)
    }

    /// 特意写得很深很长的公式，算不了就算不了，不能把程序弄没。
    #[test]
    fn deep_and_long_formulas() {
        for c in ["{", "(", "-(", "SUM(", "1%", "1+(", "IF({"] {
            assert_eq!(run(&c.repeat(200_000)), None, "{c}");
        }
        for c in ["1+", "1&", "2^", "1=", "1%*"] {
            assert_eq!(run(&format!("{}1", c.repeat(200_000))), None, "{c}");
        }
        assert_eq!(run(&format!("1{}", "%".repeat(200_000))), None);
        // 真有人这样写的，照样算得出。
        let long = format!("{}1", "1+".repeat(3000));
        assert_eq!(run(&long), Some(Value::Number(3001.0)));
        let deep = format!("{}1{}", "SUM(".repeat(60), ")".repeat(60));
        assert_eq!(run(&deep), Some(Value::Number(1.0)));
        assert_eq!(run("SUM({1,2;3,4})"), Some(Value::Number(10.0)));
    }

    /// 一格引用一格，每一格自己又套了很多层。
    #[test]
    fn deep_formulas_that_lead_to_each_other() {
        let rows = (0..2000u32)
            .map(|r| {
                let next = if r == 1999 {
                    "1".to_owned()
                } else {
                    format!("A{}+1", r + 2)
                };
                let text = format!("{}{next}{}", "SUM(".repeat(60), ")".repeat(60));
                let value = Stored::Formula(Arc::new(Formula::new(&text, (r, 0))));
                let cells = vec![Cell {
                    col: 0,
                    style: 0,
                    value,
                }];
                Row {
                    n: r,
                    cells,
                    ..Row::default()
                }
            })
            .collect();
        let tab = Tab {
            name: "表".into(),
            rows,
            xs: vec![0.0; 4],
            ys: vec![0.0; 2002],
            ..Tab::default()
        };
        let b = Book::of(vec![tab]);
        let v = evaluate(&Formula::new("A1", (0, 3)), &b, &b.tabs[0], 0, 3);
        assert_eq!(v, Some(Value::Number(2000.0)));
    }

    #[test]
    fn arithmetic_and_references() {
        assert_eq!(run("1+2*3^2"), Some(Value::Number(19.0)));
        assert_eq!(run("-2^2"), Some(Value::Number(4.0)));
        assert_eq!(run("SUM(A1:B2)*50%"), Some(Value::Number(16.5)));
        assert_eq!(run("'表 1'!B3&\"元\""), Some(Value::Text("30元".into())));
        assert_eq!(run("SUM(B:B)"), Some(Value::Number(100.0)));
        assert_eq!(run("1/0"), Some(DIV));
        assert_eq!(run("没有的名字+1"), None);
    }

    #[test]
    fn lookups_and_conditions() {
        assert_eq!(run("VLOOKUP(2,A1:B4,2,FALSE)"), Some(Value::Number(20.0)));
        assert_eq!(
            run("INDEX(B1:B4,MATCH(\"苹果\",A1:A4,0))"),
            Some(Value::Number(40.0))
        );
        assert_eq!(run("SUMIF(A1:A3,\">1\",B1:B3)"), Some(Value::Number(50.0)));
        assert_eq!(run("COUNTIF(A:A,\"苹*\")"), Some(Value::Number(1.0)));
        assert_eq!(
            run("IF(AND(A1=1,B1>5),\"对\",\"错\")"),
            Some(Value::Text("对".into()))
        );
        assert_eq!(
            run("SUMPRODUCT((A1:A3>1)*(B1:B3))"),
            Some(Value::Number(50.0))
        );
    }

    #[test]
    fn dates_and_rounding() {
        assert_eq!(run("DATE(2024,2,29)"), Some(Value::Number(45351.0)));
        assert_eq!(
            run("TEXT(EOMONTH(DATE(2024,1,31),1),\"yyyy-mm-dd\")"),
            Some(Value::Text("2024-02-29".into()))
        );
        assert_eq!(run("WEEKDAY(45351,2)"), Some(Value::Number(4.0)));
        assert_eq!(
            run("DATEDIF(DATE(2020,5,20),DATE(2024,2,29),\"Y\")"),
            Some(Value::Number(3.0))
        );
        assert_eq!(run("ROUND(2.675,2)"), Some(Value::Number(2.68)));
        assert_eq!(run("ROUNDUP(1.21,1)"), Some(Value::Number(1.3)));
        assert_eq!(
            run("ROUND(PMT(0.05/12,360,200000),2)"),
            Some(Value::Number(-1073.64))
        );
    }

    #[test]
    fn relative_references_move() {
        let b = book();
        let f = Formula::new("A1+$A$1", (0, 2));
        assert_eq!(evaluate(&f, &b, &b.tabs[0], 2, 2), Some(Value::Number(4.0)));
    }
}
