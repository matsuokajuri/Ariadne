//! Wolfram 语言的表达式：笔记本文件整个就是一个。认得函数、列表、关联、字符串、数、
//! 常见的运算符，还有老笔记本里的盒子写法（`\(x\^2\)`）。

use std::rc::Rc;

use super::chars;

/// 套得比这还深的不再往里读。
const DEEP: usize = 400;

#[derive(Clone, Debug, PartialEq)]
pub enum Ex {
    Int(i64),
    Real(f64),
    /// 太长的整数。
    Long(Rc<str>),
    Sym(Rc<str>),
    Str(Rc<str>),
    List(Vec<Ex>),
    Call(Rc<str>, Vec<Ex>),
    /// 头不是一个名字的。
    Apply(Rc<(Ex, Vec<Ex>)>),
}

impl Ex {
    pub fn call(name: &str, args: Vec<Ex>) -> Ex {
        match name {
            "List" => Ex::List(args),
            _ => Ex::Call(name.into(), args),
        }
    }

    pub fn is(&self, name: &str) -> bool {
        matches!(self, Ex::Call(n, _) if &**n == name)
    }

    pub fn args(&self) -> &[Ex] {
        match self {
            Ex::List(a) | Ex::Call(_, a) => a,
            Ex::Apply(a) => &a.1,
            _ => &[],
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Ex::Call(n, _) | Ex::Sym(n) => n,
            Ex::List(_) => "List",
            _ => "",
        }
    }

    pub fn str(&self) -> Option<&str> {
        match self {
            Ex::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn num(&self) -> Option<f64> {
        Some(match self {
            Ex::Int(v) => *v as f64,
            Ex::Real(v) => *v,
            Ex::Long(s) => s.parse().ok()?,
            Ex::Sym(s) => match &**s {
                "Pi" => std::f64::consts::PI,
                "E" => std::f64::consts::E,
                "GoldenRatio" => 1.618_033_988_749_895,
                "Degree" => std::f64::consts::PI / 180.0,
                _ => return None,
            },
            Ex::Call(n, a) => match (&**n, &a[..]) {
                // 精确的和算好的两份。
                ("NCache", [_, v]) => v.num()?,
                ("NCache", [v]) => v.num()?,
                ("Rational", [a, b]) => a.num()? / b.num()?,
                ("Times", all) => all.iter().map(Ex::num).product::<Option<f64>>()?,
                ("Plus", all) => all.iter().map(Ex::num).sum::<Option<f64>>()?,
                ("Power", [a, b]) => a.num()?.powf(b.num()?),
                ("Minus", [a]) => -a.num()?,
                ("Sqrt", [a]) => a.num()?.sqrt(),
                _ => return None,
            },
            _ => return None,
        })
    }
}

pub fn option<'a>(all: &'a [Ex], name: &str) -> Option<&'a Ex> {
    all.iter().find_map(|a| {
        let (k, v) = rule(a)?;
        (k.name() == name || k.str() == Some(name)).then_some(v)
    })
}

/// `a -> b`、`a :> b`。
pub fn rule(e: &Ex) -> Option<(&Ex, &Ex)> {
    match e {
        Ex::Call(n, a) if matches!(&**n, "Rule" | "RuleDelayed") => Some((a.first()?, a.get(1)?)),
        _ => None,
    }
}

pub fn parse(text: &str) -> Option<Ex> {
    let mut p = Parser {
        b: text.as_bytes(),
        s: text,
        at: 0,
        deep: 0,
        names: std::collections::HashMap::new(),
    };
    p.expr(0)
}

struct Parser<'a> {
    b: &'a [u8],
    s: &'a str,
    at: usize,
    deep: usize,
    names: std::collections::HashMap<&'a str, Rc<str>>,
}

/// 二元运算符：写法、名字、多紧、右边多紧。长的在前。
const INFIX: &[(&str, &str, u8, u8)] = &[
    ("//.", "ReplaceRepeated", 22, 23),
    ("===", "SameQ", 40, 41),
    ("=!=", "UnsameQ", 40, 41),
    ("->", "Rule", 26, 26),
    (":>", "RuleDelayed", 26, 26),
    ("/.", "ReplaceAll", 22, 23),
    ("/;", "Condition", 24, 25),
    (":=", "SetDelayed", 12, 12),
    ("==", "Equal", 40, 41),
    ("!=", "Unequal", 40, 41),
    ("<=", "LessEqual", 40, 41),
    (">=", "GreaterEqual", 40, 41),
    ("&&", "And", 34, 35),
    ("||", "Or", 32, 33),
    ("<>", "StringJoin", 70, 71),
    ("/@", "Map", 74, 74),
    ("@@", "Apply", 74, 74),
    ("//", "Postfix", 10, 11),
    ("=", "Set", 12, 12),
    ("<", "Less", 40, 41),
    (">", "Greater", 40, 41),
    ("|", "Alternatives", 28, 29),
    ("+", "Plus", 50, 51),
    ("-", "Subtract", 50, 51),
    ("*", "Times", 56, 57),
    ("/", "Divide", 58, 59),
    ("^", "Power", 66, 66),
    ("@", "Prefix", 76, 76),
    (";", "CompoundExpression", 4, 5),
];

impl<'a> Parser<'a> {
    fn space(&mut self) {
        loop {
            let rest = &self.b[self.at..];
            match rest {
                [b' ' | b'\n' | b'\r' | b'\t', ..] => self.at += 1,
                [b'\\', b'\n', ..] => self.at += 2,
                [b'\\', b'\r', b'\n', ..] => self.at += 3,
                [b'(', b'*', ..] => {
                    // 注释可以套注释。
                    let mut deep = 0;
                    while self.at < self.b.len() {
                        match &self.b[self.at..] {
                            [b'(', b'*', ..] => (deep, self.at) = (deep + 1, self.at + 2),
                            [b'*', b')', ..] => (deep, self.at) = (deep - 1, self.at + 2),
                            _ => self.at += 1,
                        }
                        if deep == 0 {
                            break;
                        }
                    }
                }
                _ => return,
            }
        }
    }

    fn peek(&self) -> u8 {
        self.b.get(self.at).copied().unwrap_or(0)
    }

    fn eat(&mut self, w: &str) -> bool {
        let hit = self.b[self.at..].starts_with(w.as_bytes());
        self.at += if hit { w.len() } else { 0 };
        hit
    }

    fn expr(&mut self, tight: u8) -> Option<Ex> {
        self.deep += 1;
        let made = match self.deep > DEEP {
            true => None,
            false => self.climb(tight),
        };
        self.deep -= 1;
        made
    }

    fn climb(&mut self, tight: u8) -> Option<Ex> {
        let mut left = self.atom()?;
        loop {
            // 调用要紧挨着。
            while self.peek() == b'[' && !self.b[self.at..].starts_with(b"[[") {
                self.at += 1;
                let args = self.until(b']')?;
                left = match left {
                    Ex::Sym(n) if &*n == "List" => Ex::List(args),
                    Ex::Sym(n) => Ex::Call(n, args),
                    other => Ex::Apply(Rc::new((other, args))),
                };
            }
            if self.eat("[[") {
                let mut args = vec![left];
                args.extend(self.until(b']')?);
                if !self.eat("]") {
                    return None;
                }
                left = Ex::call("Part", args);
                continue;
            }
            self.space();
            let rest = &self.b[self.at..];
            // `f&`：纯函数。
            if rest.first() == Some(&b'&') && rest.get(1) != Some(&b'&') {
                if tight > 20 {
                    return Some(left);
                }
                self.at += 1;
                left = Ex::call("Function", vec![left]);
                continue;
            }
            // `|>` 是关联的末尾，不是“或”。
            if rest.starts_with(b"|>") {
                return Some(left);
            }
            let found = INFIX.iter().find(|o| rest.starts_with(o.0.as_bytes()));
            if let Some(&(sign, name, own, right)) = found {
                if own < tight {
                    return Some(left);
                }
                self.at += sign.len();
                self.space();
                // `a;` 后面可以没有东西。
                if sign == ";" && matches!(self.peek(), 0 | b']' | b'}' | b')' | b',') {
                    left = Ex::call("CompoundExpression", vec![left]);
                    continue;
                }
                let other = self.expr(right)?;
                left = joined(name, left, other);
                continue;
            }
            // 挨着写的是相乘。
            let starts = matches!(rest.first(), Some(c) if c.is_ascii_alphanumeric()
                || matches!(c, b'(' | b'{' | b'"' | b'#' | b'$' | b'\\' | b'.'));
            let ends = rest.starts_with(b"\\)") || rest.starts_with(b"\\>");
            if !starts || ends || tight > 56 {
                return Some(left);
            }
            let other = self.expr(57)?;
            left = joined("Times", left, other);
        }
    }

    /// 逗号隔开的，直到 `end`。
    fn until(&mut self, end: u8) -> Option<Vec<Ex>> {
        let mut all = Vec::new();
        loop {
            self.space();
            match self.peek() {
                0 => return None,
                c if c == end => {
                    self.at += 1;
                    return Some(all);
                }
                b',' => {
                    // 空着的一项。
                    self.at += 1;
                    self.space();
                    if matches!(self.peek(), b',') || self.peek() == end {
                        all.push(Ex::Sym("Null".into()));
                    }
                }
                _ => all.push(self.expr(0)?),
            }
        }
    }

    fn atom(&mut self) -> Option<Ex> {
        self.space();
        let c = self.peek();
        match c {
            b'{' => {
                self.at += 1;
                Some(Ex::List(self.until(b'}')?))
            }
            b'<' if self.eat("<|") => {
                let mut all = Vec::new();
                loop {
                    self.space();
                    if self.eat("|>") {
                        return Some(Ex::call("Association", all));
                    }
                    if self.eat(",") {
                        continue;
                    }
                    all.push(self.expr(27 - 1)?);
                }
            }
            b'(' => {
                self.at += 1;
                let e = self.expr(0)?;
                self.space();
                self.eat(")").then_some(e)
            }
            b'"' => {
                self.at += 1;
                Some(Ex::Str(self.string()?.into()))
            }
            b'-' => {
                self.at += 1;
                Some(match self.expr(57)? {
                    Ex::Int(v) => Ex::Int(-v),
                    Ex::Real(v) => Ex::Real(-v),
                    e => Ex::call("Minus", vec![e]),
                })
            }
            b'+' => {
                self.at += 1;
                self.expr(57)
            }
            b'!' => {
                self.at += 1;
                Some(Ex::call("Not", vec![self.expr(36)?]))
            }
            b'#' => {
                self.at += 1;
                let more = self.eat("#");
                let from = self.at;
                while self.peek().is_ascii_digit() {
                    self.at += 1;
                }
                let n = self.s[from..self.at].parse().unwrap_or(1);
                let name = if more { "SlotSequence" } else { "Slot" };
                Some(Ex::call(name, vec![Ex::Int(n)]))
            }
            b'0'..=b'9' | b'.' => self.number(),
            b'\\' if self.eat("\\(") => Some(self.boxes()),
            b'\\' if self.b.get(self.at + 1) == Some(&b'[') => {
                let c = chars::escape(&self.s[self.at + 1..])?;
                self.at += 1 + c.1;
                Some(Ex::Sym(c.0.as_str().into()))
            }
            _ if c.is_ascii_alphabetic() || c == b'$' || c == b'_' || c >= 0x80 => {
                let from = self.at;
                while matches!(self.peek(), b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'$' | b'`' | b'_' | 0x80..)
                {
                    self.at += 1;
                }
                let name = &self.s[from..self.at];
                // 系统的名字前面有时写着出处。
                let name = name.strip_prefix("System`").unwrap_or(name);
                let own = self.names.entry(name).or_insert_with(|| name.into());
                Some(Ex::Sym(Rc::clone(own)))
            }
            _ => None,
        }
    }

    fn number(&mut self) -> Option<Ex> {
        let from = self.at;
        while self.peek().is_ascii_digit() {
            self.at += 1;
        }
        let whole = self.at;
        if self.peek() == b'.' {
            self.at += 1;
            while self.peek().is_ascii_digit() {
                self.at += 1;
            }
        }
        let digits = &self.s[from..self.at];
        if digits == "." {
            return None;
        }
        let mut real = self.at > whole;
        // 精度：`1.5``、`1.5`20.`、`1.5``20`。
        if self.eat("`") {
            real = true;
            self.eat("`");
            while matches!(self.peek(), b'0'..=b'9' | b'.') {
                self.at += 1;
            }
        }
        let mut power = 0i32;
        if self.eat("*^") {
            let at = self.at;
            self.eat("-");
            while self.peek().is_ascii_digit() {
                self.at += 1;
            }
            power = self.s[at..self.at].parse().ok()?;
        }
        if !real && power == 0 {
            return Some(match digits.parse() {
                Ok(v) => Ex::Int(v),
                Err(_) => Ex::Long(digits.into()),
            });
        }
        let v: f64 = match power {
            0 => digits.parse().ok()?,
            _ => format!("{digits}e{power}").parse().ok()?,
        };
        Some(Ex::Real(v))
    }

    /// 引号里面的，读到收尾的引号。
    fn string(&mut self) -> Option<String> {
        let mut out = String::new();
        // `\<…\>` 里面的换行照原样；外面的换行是写文件时折的。
        let mut kept = false;
        loop {
            let run = memchr::memchr3(b'"', b'\\', b'\n', &self.b[self.at..])?;
            out.push_str(&self.s[self.at..self.at + run]);
            self.at += run;
            match self.b[self.at] {
                b'"' => {
                    self.at += 1;
                    return Some(out);
                }
                b'\n' => {
                    if out.ends_with('\r') {
                        out.pop();
                    }
                    out.push('\n');
                    self.at += 1;
                }
                _ => {
                    self.at += 1;
                    if self.eat("\r\n") || self.eat("\n") {
                        while !kept && matches!(self.peek(), b' ' | b'\t') {
                            self.at += 1;
                        }
                        continue;
                    }
                    if self.eat("<") {
                        kept = true;
                        continue;
                    }
                    if self.eat(">") {
                        kept = false;
                        continue;
                    }
                    if self.b[self.at..].starts_with(b"!\\(")
                        && let Some(n) = closing(&self.b[self.at + 3..])
                    {
                        out.push_str(&self.inset(self.at + 3, n));
                        self.at += 3 + n + 2;
                        continue;
                    }
                    let (text, n) = chars::escape(&self.s[self.at..])?;
                    out.push_str(&text);
                    self.at += n;
                }
            }
        }
    }

    /// 字符串里夹着的盒子 `\!\(\*SubscriptBox["x", "1"]\)`，写成一行字。里面的引号多一层反斜杠。
    fn inset(&self, from: usize, n: usize) -> String {
        let text = self.s[from..from + n + 2].replace("\\\"", "\"");
        let mut p = Parser {
            b: text.as_bytes(),
            s: &text,
            at: 0,
            deep: self.deep + 1,
            names: std::collections::HashMap::new(),
        };
        if p.deep > DEEP {
            return String::new();
        }
        super::boxes::linear(&p.boxes(), &super::boxes::TEXT)
    }

    /// 盒子写法：`\(` 已经读过了，读到 `\)`。里面是一串字，`\^` 之类把前后两样连成一个盒子。
    fn boxes(&mut self) -> Ex {
        let mut row: Vec<Ex> = Vec::new();
        while let Some(item) = self.box_item() {
            match item {
                Piece::End => break,
                Piece::Box(b) => row.push(b),
                Piece::Sign(sign) => {
                    let base = match sign {
                        b'@' => Ex::Str("".into()),
                        _ => take_base(&mut row),
                    };
                    let Some(next) = self.box_arg() else {
                        break;
                    };
                    let mut args = vec![base, next];
                    let mut name = match sign {
                        b'^' => "SuperscriptBox",
                        b'_' => "SubscriptBox",
                        b'&' => "OverscriptBox",
                        b'+' => "UnderscriptBox",
                        b'/' => "FractionBox",
                        b'@' => "SqrtBox",
                        _ => "FormBox",
                    };
                    if sign == b'@' {
                        args.remove(0);
                    }
                    if sign == b'`' {
                        args.swap(0, 1);
                    }
                    if self.b[self.at..].starts_with(b"\\%") {
                        self.at += 2;
                        let Some(third) = self.box_arg() else {
                            break;
                        };
                        args.push(third);
                        name = match name {
                            "SubscriptBox" => "SubsuperscriptBox",
                            "SuperscriptBox" => {
                                args.swap(1, 2);
                                "SubsuperscriptBox"
                            }
                            "OverscriptBox" => {
                                args.swap(1, 2);
                                "UnderoverscriptBox"
                            }
                            "UnderscriptBox" => "UnderoverscriptBox",
                            _ => "RadicalBox",
                        };
                    }
                    row.push(Ex::call(name, args));
                }
            }
        }
        match row.len() {
            1 => row.remove(0),
            _ => Ex::call("RowBox", vec![Ex::List(row)]),
        }
    }

    fn box_arg(&mut self) -> Option<Ex> {
        loop {
            match self.box_item()? {
                Piece::Box(Ex::Str(s)) if s.trim().is_empty() => {}
                Piece::Box(b) => return Some(b),
                _ => return None,
            }
        }
    }

    fn box_item(&mut self) -> Option<Piece> {
        self.deep += 1;
        let made = (self.deep <= DEEP).then(|| self.box_piece());
        self.deep -= 1;
        made?
    }

    fn box_piece(&mut self) -> Option<Piece> {
        let text = |s: &str| Some(Piece::Box(Ex::Str(s.into())));
        let c = *self.b.get(self.at)?;
        match c {
            b'\\' => {
                self.at += 1;
                let c = *self.b.get(self.at)?;
                match c {
                    b')' => {
                        self.at += 1;
                        Some(Piece::End)
                    }
                    b'(' => {
                        self.at += 1;
                        Some(Piece::Box(self.boxes()))
                    }
                    b'^' | b'_' | b'&' | b'+' | b'/' | b'@' | b'`' => {
                        self.at += 1;
                        Some(Piece::Sign(c))
                    }
                    // `\*StyleBox[…]`：里面照平常的写法。
                    b'*' => {
                        self.at += 1;
                        Some(Piece::Box(self.expr(70)?))
                    }
                    b'\r' | b'\n' => {
                        self.at += 1;
                        text("")
                    }
                    b' ' | b'!' | b'<' | b'>' => {
                        self.at += 1;
                        text(if c == b' ' { " " } else { "" })
                    }
                    _ => {
                        let (s, n) = chars::escape(&self.s[self.at..])?;
                        self.at += n;
                        text(&s)
                    }
                }
            }
            b'"' => {
                self.at += 1;
                let s = self.string()?;
                text(&format!("\"{s}\""))
            }
            b'\r' | b'\n' | b' ' | b'\t' => {
                let from = self.at;
                while matches!(self.peek(), b'\r' | b'\n' | b' ' | b'\t') {
                    self.at += 1;
                }
                // 折行后面的缩进不算。
                let run = &self.s[from..self.at];
                text(if run.contains('\n') { "" } else { run })
            }
            _ => {
                let from = self.at;
                let word = |c: u8| c.is_ascii_alphanumeric() || c == b'$' || c >= 0x80;
                match word(c) {
                    true => {
                        while word(self.peek()) {
                            self.at += 1;
                        }
                        // 小数。
                        if self.peek() == b'.'
                            && self.s[from..self.at].bytes().all(|c| c.is_ascii_digit())
                        {
                            self.at += 1;
                            while self.peek().is_ascii_digit() {
                                self.at += 1;
                            }
                        }
                    }
                    false => {
                        let rest = &self.b[from..];
                        let sign = INFIX.iter().find(|o| rest.starts_with(o.0.as_bytes()));
                        self.at += sign.map_or(1, |o| o.0.len());
                    }
                }
                text(&self.s[from..self.at])
            }
        }
    }
}

/// 和已经读过的 `\(` 配对的 `\)` 在哪里。
fn closing(b: &[u8]) -> Option<usize> {
    let (mut deep, mut at) = (1, 0);
    loop {
        at += memchr::memchr(b'\\', &b[at..])?;
        match b.get(at + 1)? {
            b'(' => deep += 1,
            b')' => deep -= 1,
            _ => {}
        }
        if deep == 0 {
            return Some(at);
        }
        at += 2;
    }
}

enum Piece {
    Box(Ex),
    Sign(u8),
    End,
}

/// 上标、分数前面的那一样：一个盒子，或者一对括号连同里面的、前面的函数名。
fn take_base(row: &mut Vec<Ex>) -> Ex {
    while row
        .last()
        .is_some_and(|e| e.str().is_some_and(|s| s.trim().is_empty()))
    {
        row.pop();
    }
    let Some(last) = row.last() else {
        return Ex::Str("".into());
    };
    let open = match last.str() {
        Some(")") => "(",
        Some("]") => "[",
        Some("}") => "{",
        _ => return row.pop().unwrap_or(Ex::List(Vec::new())),
    };
    let close: Rc<str> = last.str().unwrap_or_default().into();
    let mut deep = 0;
    let from = row.iter().rposition(|e| {
        let s = e.str();
        deep += i32::from(s == Some(&*close)) - i32::from(s == Some(open));
        deep == 0
    });
    let mut from = from.unwrap_or(0);
    let named = |e: &Ex| {
        e.str()
            .is_some_and(|s| s.starts_with(|c: char| c.is_alphabetic() || c == '$'))
    };
    if open == "[" && from > 0 && named(&row[from - 1]) {
        from -= 1;
    }
    Ex::call("RowBox", vec![Ex::List(row.split_off(from))])
}

fn joined(name: &str, left: Ex, right: Ex) -> Ex {
    // 除、减换成乘、加，算数只要认一种。
    match name {
        "Divide" => match (&left, &right) {
            (Ex::Int(a), Ex::Int(b)) => Ex::call("Rational", vec![Ex::Int(*a), Ex::Int(*b)]),
            _ => {
                let down = Ex::call("Power", vec![right, Ex::Int(-1)]);
                Ex::call("Times", vec![left, down])
            }
        },
        "Subtract" => Ex::call("Plus", vec![left, Ex::call("Minus", vec![right])]),
        // `f@x`、`x//f`。
        "Prefix" | "Postfix" => {
            let (f, x) = match name {
                "Prefix" => (left, right),
                _ => (right, left),
            };
            match f {
                Ex::Sym(n) => Ex::call(&n, vec![x]),
                f => Ex::Apply(Rc::new((f, vec![x]))),
            }
        }
        "Plus" | "Times" | "And" | "Or" | "Alternatives" | "StringJoin" | "CompoundExpression" => {
            match left {
                Ex::Call(n, mut a) if &*n == name => {
                    a.push(right);
                    Ex::Call(n, a)
                }
                left => Ex::call(name, vec![left, right]),
            }
        }
        _ => Ex::call(name, vec![left, right]),
    }
}
