//! roff 这种排版语言本身：条件、宏、字符串、数字，和字里行间的反斜杠。

use std::collections::HashMap;
use std::rc::Rc;

use super::{Ink, style};

/// 一层套一层的宏最深几层、一份文档最多走几行。
const DEEP: usize = 60;
const STEPS: usize = 2_000_000;
/// 一行最长多长：互相引用的字符串会越滚越大。
const WIDE: usize = 1 << 20;

pub(super) enum Line {
    Text(String),
    /// 一个宏：名字，和后面没有拆开的部分。
    Call(String, String),
}

struct Frame {
    lines: Rc<Vec<String>>,
    at: usize,
    args: Vec<String>,
}

pub(super) struct Roff<'n> {
    frames: Vec<Frame>,
    macros: HashMap<String, Rc<Vec<String>>>,
    strings: HashMap<String, String>,
    numbers: HashMap<String, (f64, f64)>,
    /// `.tr` 换掉的字。
    swaps: HashMap<char, char>,
    /// `.ie` 判断的结果，等着 `.el` 来问。
    asked: Vec<bool>,
    again: Option<String>,
    steps: usize,
    near: &'n mut dyn FnMut(&str) -> Option<String>,
}

/// 笔现在是什么字体。
#[derive(Clone, Copy, Default)]
pub(super) struct Pen {
    pub font: u8,
    pub last: u8,
    pub level: i8,
}

impl Pen {
    pub fn pick(&mut self, name: &str) {
        let font = match name {
            "" | "P" => self.last,
            "B" | "3" => style::BOLD,
            "I" | "2" => style::LEAN,
            "BI" | "4" => style::BOLD | style::LEAN,
            "C" | "CW" | "CR" | "CO" | "L" => style::MONO,
            "CB" | "LB" => style::MONO | style::BOLD,
            "CI" | "LI" => style::MONO | style::LEAN,
            "CBI" => style::MONO | style::BOLD | style::LEAN,
            _ => 0,
        };
        self.last = self.font;
        self.font = font;
    }

    fn style(&self) -> u8 {
        match self.level {
            0 => self.font,
            1.. => self.font | style::UP,
            _ => self.font | style::DOWN,
        }
    }
}

pub(super) fn sheet(text: &str) -> Rc<Vec<String>> {
    Rc::new(
        text.lines()
            .map(|l| l.trim_end_matches('\r').to_owned())
            .collect(),
    )
}

/// 反斜杠后面从 `i` 起的一个名字：`x`、`(xx`、`[…]`；返回它和后面从哪里接着读。
fn named(s: &str, i: usize) -> (&str, usize) {
    let rest = &s[i..];
    let mut c = rest.char_indices();
    match c.next() {
        Some((_, '(')) => {
            c.next();
            c.next();
            let end = c.next().map_or(rest.len(), |c| c.0);
            (&rest[1..end], i + end)
        }
        Some((_, '[')) => match rest.find(']') {
            Some(n) => (&rest[1..n], i + n + 1),
            None => (&rest[1..], s.len()),
        },
        Some((_, x)) => (&rest[..x.len_utf8()], i + x.len_utf8()),
        None => ("", i),
    }
}

/// 从 `i` 起用头一个字当引号括起来的一段；里面又有带括号的反斜杠的，跳过去。
fn quoted(s: &str, i: usize) -> (&str, usize) {
    let rest = &s[i..];
    let Some(q) = rest.chars().next() else {
        return ("", i);
    };
    let from = q.len_utf8();
    let mut at = from;
    while at < rest.len() {
        let c = rest[at..].chars().next().unwrap_or(q);
        if c == q {
            return (&rest[from..at], i + at + c.len_utf8());
        }
        if c == '\\' {
            let next = rest[at + 1..].chars().next();
            if matches!(next, Some('w' | 'h' | 'v' | 'o')) {
                at = quoted(rest, at + 2).1;
                continue;
            }
            at += 1 + next.map_or(0, char::len_utf8);
            continue;
        }
        at += c.len_utf8();
    }
    (&rest[from..], s.len())
}

/// 注释从哪里开始。
fn remark(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    let mut i = 0;
    while i + 1 < b.len() {
        if b[i] == b'\\' {
            if matches!(b[i + 1], b'"' | b'#') {
                return Some(i);
            }
            i += 2;
        } else {
            i += 1;
        }
    }
    None
}

/// 花括号开了几个还没有关。
fn braces(s: &str) -> i64 {
    let b = s.as_bytes();
    let (mut i, mut n) = (0, 0);
    while i + 1 < b.len() {
        if b[i] == b'\\' {
            match b[i + 1] {
                b'{' => n += 1,
                b'}' => n -= 1,
                _ => {}
            }
            i += 2;
        } else {
            i += 1;
        }
    }
    n
}

/// 一个宏的参数。
pub(super) fn args(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut c = s.chars().peekable();
    loop {
        while c.next_if(|c| matches!(c, ' ' | '\t')).is_some() {}
        let mut own = String::new();
        let Some(first) = c.next() else { break };
        if first == '"' {
            while let Some(x) = c.next() {
                match x {
                    '"' if c.peek() == Some(&'"') => {
                        c.next();
                        own.push('"');
                    }
                    '"' => break,
                    '\\' => {
                        own.push(x);
                        own.extend(c.next());
                    }
                    _ => own.push(x),
                }
            }
        } else {
            let mut x = Some(first);
            while let Some(y) = x {
                own.push(y);
                if y == '\\' {
                    own.extend(c.next());
                }
                x = c.next_if(|c| *c != ' ');
            }
        }
        out.push(own);
    }
    out
}

/// 宏的名字，和后面的部分。
fn split(s: &str) -> (&str, &str) {
    let s = s.trim_start_matches([' ', '\t']);
    let n = s.find([' ', '\t']).unwrap_or(s.len());
    // `.B\fIx` 这样连着写的，名字到反斜杠为止。
    let n = s[..n].find('\\').filter(|k| *k > 0).unwrap_or(n);
    (&s[..n], s[n..].trim_start_matches([' ', '\t']))
}

impl<'n> Roff<'n> {
    pub fn new(text: &str, near: &'n mut dyn FnMut(&str) -> Option<String>) -> Roff<'n> {
        let strings = [
            ("R", "\\(rg"),
            ("S", ""),
            ("Tm", "\\(tm"),
            ("lq", "\\(lq"),
            ("rq", "\\(rq"),
            ("Lq", "\\(lq"),
            ("Rq", "\\(rq"),
            (".T", "utf8"),
            ("q", "\\(dq"),
            ("Le", "\\(<="),
            ("Ge", "\\(>="),
            ("<=", "\\(<="),
            (">=", "\\(>="),
            ("Ne", "\\(!="),
            ("Lt", "<"),
            ("Gt", ">"),
            ("Pm", "\\(+-"),
            ("If", "\\(if"),
            ("Pi", "\\(*p"),
            ("Na", "NaN"),
            ("Am", "&"),
            ("Ba", "|"),
        ];
        let numbers = [
            (".g", 1.0),
            (".x", 1.0),
            (".y", 23.0),
            (".H", 24.0),
            (".V", 40.0),
            (".l", 1872.0),
            (".u", 1.0),
            (".s", 10.0),
            (".f", 1.0),
        ];
        let first = Frame {
            lines: sheet(text),
            at: 0,
            args: Vec::new(),
        };
        Roff {
            frames: vec![first],
            macros: HashMap::new(),
            strings: strings.map(|(a, b)| (a.to_owned(), b.to_owned())).into(),
            numbers: numbers.map(|(a, b)| (a.to_owned(), (b, 0.0))).into(),
            swaps: HashMap::new(),
            asked: Vec::new(),
            again: None,
            steps: 0,
            near,
        }
    }

    /// 现在在几层宏里面。
    pub fn deep(&self) -> usize {
        self.frames.len()
    }

    /// 接着读这几行。
    pub fn push(&mut self, lines: Rc<Vec<String>>) {
        self.frames.push(Frame {
            lines,
            at: 0,
            args: Vec::new(),
        });
    }

    pub fn file(&mut self, name: &str) -> Option<String> {
        (self.near)(name)
    }

    /// 下一行；一层读完了接着读外面的一层，到只剩 `least` 层为止。
    fn raw(&mut self, least: usize) -> Option<String> {
        self.steps += 1;
        if self.steps > STEPS {
            self.frames.clear();
        }
        loop {
            if self.frames.len() <= least {
                return None;
            }
            let f = self.frames.last_mut()?;
            let Some(l) = f.lines.get(f.at) else {
                self.frames.pop();
                continue;
            };
            f.at += 1;
            let mut l = l.clone();
            // 行尾是反斜杠的，和下一行连成一行。
            loop {
                let tail = l.bytes().rev().take_while(|b| *b == b'\\').count();
                if tail % 2 == 0 || l.len() > WIDE {
                    return Some(l);
                }
                l.pop();
                match f.lines.get(f.at) {
                    Some(n) => l.push_str(n),
                    None => return Some(l),
                }
                f.at += 1;
            }
        }
    }

    /// 到 `.end` 为止的几行，换好里面的字符串。
    pub fn until(&mut self, end: &str) -> Vec<String> {
        let mut out = Vec::new();
        while let Some(l) = self.raw(0) {
            if l.strip_prefix(['.', '\''])
                .is_some_and(|l| split(l).0 == end)
            {
                break;
            }
            let l = &l[..remark(&l).unwrap_or(l.len())];
            out.push(self.filled(l));
        }
        out
    }

    /// 换掉字符串、数字和参数。
    fn filled(&mut self, s: &str) -> String {
        if !s.contains('\\') {
            return s.to_owned();
        }
        let mut out = String::with_capacity(s.len());
        self.fill(s, &mut out, 0);
        out
    }

    fn fill(&mut self, s: &str, out: &mut String, deep: usize) {
        let mut i = 0;
        while let Some(n) = s[i..].find('\\') {
            out.push_str(&s[i..i + n]);
            i += n + 1;
            let Some(c) = s[i..].chars().next() else {
                out.push('\\');
                return;
            };
            if out.len() > WIDE {
                return;
            }
            let from = i + c.len_utf8();
            match c {
                '*' => {
                    let (name, end) = named(s, from);
                    // `[name 参数]`。
                    let name = name.split(' ').next().unwrap_or("");
                    let value = self.strings.get(name).cloned();
                    if let Some(v) = value.filter(|_| deep < 20) {
                        self.fill(&v, out, deep + 1);
                    }
                    i = end;
                }
                'n' => {
                    let step = match s[from..].chars().next() {
                        Some('+') => 1.0,
                        Some('-') => -1.0,
                        _ => 0.0,
                    };
                    let (name, end) = named(s, from + usize::from(step != 0.0));
                    let mut inside = String::new();
                    if name.contains('\\') && deep < 20 {
                        // `\n[a\n[b]]`：括号里面的先换。
                        let close = matching(s, from).unwrap_or(end);
                        let own = s.get(from + 1..close.saturating_sub(1)).unwrap_or("");
                        self.fill(own, &mut inside, deep + 1);
                        i = close;
                    } else {
                        inside.push_str(name);
                        i = end;
                    }
                    let n = self.number(&inside, step);
                    out.push_str(&format!("{}", n.trunc()));
                }
                '$' => {
                    let (name, end) = named(s, from);
                    let args = self.frames.last().map_or(&[][..], |f| &f.args);
                    match name {
                        "*" => out.push_str(&args.join(" ")),
                        "@" => {
                            let all: Vec<String> =
                                args.iter().map(|a| format!("\"{a}\"")).collect();
                            out.push_str(&all.join(" "));
                        }
                        _ => {
                            let k = name.parse::<usize>().unwrap_or(0).wrapping_sub(1);
                            out.push_str(args.get(k).map_or("", String::as_str));
                        }
                    }
                    i = end;
                }
                'w' => {
                    let (own, end) = quoted(s, from);
                    let mut inside = String::new();
                    self.fill(own, &mut inside, deep + 1);
                    let mut ink = Vec::new();
                    self.ink(&inside, &mut Pen::default(), &mut ink);
                    out.push_str(&(ink.len() * 24).to_string());
                    i = end;
                }
                _ => {
                    out.push('\\');
                    out.push(c);
                    i = from;
                }
            }
        }
        out.push_str(&s[i..]);
    }

    fn number(&mut self, name: &str, step: f64) -> f64 {
        if name == ".$" {
            return self.frames.last().map_or(0, |f| f.args.len()) as f64;
        }
        match self.numbers.get_mut(name) {
            Some((v, by)) => {
                *v += *by * step;
                *v
            }
            None => 0.0,
        }
    }

    /// 写进宏里的一行：两个反斜杠算一个。
    fn copied(&mut self, l: &str) -> String {
        self.filled(l).replace("\\\\", "\\")
    }

    pub fn next(&mut self, least: usize) -> Option<Line> {
        loop {
            let l = match self.again.take() {
                Some(l) => l,
                None => self.raw(least)?,
            };
            let sign = l.starts_with(['.', '\'']);
            // 只在宏那一行，注释前面的空白才不要。
            let l = match remark(&l) {
                Some(0) => continue,
                Some(n) if sign => l[..n].trim_end_matches([' ', '\t']).to_owned(),
                Some(n) => l[..n].to_owned(),
                None => l,
            };
            if !sign {
                let l = l.replace("\\}", "");
                return Some(Line::Text(self.filled(&l)));
            }
            let (name, _) = split(&l[1..]);
            // 定义宏的几行原样收着。
            if matches!(name, "de" | "de1" | "am" | "am1" | "ig" | "dei") {
                self.define(&l);
                continue;
            }
            let l = self.filled(&l.replace("\\}", ""));
            let (name, rest) = split(&l[1..]);
            let (name, rest) = (name.to_owned(), rest.to_owned());
            if name.is_empty() || name.starts_with(['.', '\'', '\\']) {
                continue;
            }
            // 单引号起头的，不另起一行。
            if l.starts_with('\'') && matches!(name.as_str(), "in" | "ti" | "br") {
                continue;
            }
            if !self.own(&name, &rest) {
                return Some(Line::Call(name, rest));
            }
        }
    }

    fn define(&mut self, l: &str) {
        let (what, rest) = split(&l[1..]);
        let all = args(&self.filled(rest));
        let (name, end) = match what {
            "ig" => ("", all.first()),
            _ => (all.first().map_or("", String::as_str), all.get(1)),
        };
        let end = end.map_or(".", String::as_str).to_owned();
        let name = name.to_owned();
        let mut body = Vec::new();
        while let Some(l) = self.raw(0) {
            let own = l.strip_prefix('.');
            if own
                .is_some_and(|l| split(l).0 == end || end == "." && l.trim_start().starts_with('.'))
            {
                break;
            }
            if what != "ig" {
                body.push(self.copied(&l));
            }
        }
        if what == "ig" || body.len() > STEPS {
            return;
        }
        if what.starts_with("am")
            && let Some(old) = self.macros.get(&name)
        {
            body.splice(0..0, old.iter().cloned());
        }
        self.macros.insert(name, Rc::new(body));
    }

    /// 语言自己的命令和文档自己定义的宏；不是的返回 `false`。
    fn own(&mut self, name: &str, rest: &str) -> bool {
        // 有几种转换工具在每份里都重新定义一遍缩进，用我们自己的。
        let kept = matches!(name, "INDENT" | "UNINDENT");
        if let Some(m) = self.macros.get(name).filter(|_| !kept) {
            if self.frames.len() < DEEP {
                let frame = Frame {
                    lines: Rc::clone(m),
                    at: 0,
                    args: args(rest),
                };
                self.frames.push(frame);
            }
            return true;
        }
        match name {
            "if" | "ie" | "while" => {
                let (yes, after) = self.holds(rest);
                if name == "ie" {
                    self.asked.push(yes);
                }
                self.branch(yes, &after);
            }
            "el" => {
                let yes = !self.asked.pop().unwrap_or(true);
                self.branch(yes, rest);
            }
            "ds" | "ds1" | "as" | "as1" => {
                let (key, value) = split(rest);
                let value = value
                    .strip_prefix('"')
                    .unwrap_or(value)
                    .replace("\\\\", "\\");
                let own = self.strings.entry(key.to_owned()).or_default();
                if name.starts_with("ds") {
                    own.clear();
                }
                if own.len() + value.len() < WIDE {
                    own.push_str(&value);
                }
            }
            "nr" => {
                let (key, value) = split(rest);
                let by = value.starts_with(['+', '-']);
                let mut parts = value.split_whitespace();
                let n = self.sum(parts.next().unwrap_or(""));
                let step = parts.next().map(|s| self.sum(s));
                let own = self.numbers.entry(key.to_owned()).or_default();
                own.0 = if by { own.0 + n } else { n };
                own.1 = step.unwrap_or(own.1);
            }
            "rr" => {
                self.numbers.remove(rest.trim());
            }
            "rm" => {
                for k in rest.split_whitespace() {
                    self.macros.remove(k);
                    self.strings.remove(k);
                }
            }
            "rn" | "als" => {
                let mut k = rest.split_whitespace();
                let (Some(a), Some(b)) = (k.next(), k.next()) else {
                    return true;
                };
                let (from, to) = if name == "rn" { (a, b) } else { (b, a) };
                if let Some(m) = self.macros.get(from).cloned() {
                    self.macros.insert(to.to_owned(), m);
                } else if let Some(s) = self.strings.get(from).cloned() {
                    self.strings.insert(to.to_owned(), s);
                } else {
                    // 给现成的宏另起一个名字。
                    let call = format!(".{from} \\$@");
                    self.macros.insert(to.to_owned(), Rc::new(vec![call]));
                }
                if name == "rn" {
                    self.macros.remove(a);
                    self.strings.remove(a);
                }
            }
            "tr" => {
                let mut ink = Vec::new();
                let old = std::mem::take(&mut self.swaps);
                self.ink(rest, &mut Pen::default(), &mut ink);
                self.swaps = old;
                for p in ink.chunks(2) {
                    let to = p.get(1).map_or(' ', |i| i.c);
                    self.swaps.insert(p[0].c, to);
                }
            }
            "shift" => {
                let n = self.sum(rest).max(1.0) as usize;
                if let Some(f) = self.frames.last_mut() {
                    f.args.drain(..n.min(f.args.len()));
                }
            }
            "return" if self.frames.len() > 1 => {
                self.frames.pop();
            }
            "nop" => self.again = Some(rest.to_owned()),
            "do" => self.again = Some(format!(".{rest}")),
            "ex" => self.frames.clear(),
            _ => return false,
        }
        true
    }

    fn branch(&mut self, yes: bool, rest: &str) {
        let rest = rest.trim_start_matches([' ', '\t']);
        if yes {
            let own = rest.strip_prefix("\\{").unwrap_or(rest);
            let own = own.trim_start_matches([' ', '\t']);
            if !own.is_empty() {
                self.again = Some(own.to_owned());
            }
            return;
        }
        let mut open = braces(rest);
        while open > 0 {
            let Some(l) = self.raw(0) else { break };
            open += braces(&l[..remark(&l).unwrap_or(l.len())]);
        }
    }

    /// 条件成不成立，和后面的部分。
    fn holds(&mut self, s: &str) -> (bool, String) {
        let mut s = s.trim_start();
        let mut no = false;
        while let Some(r) = s.strip_prefix('!') {
            no = !no;
            s = r.trim_start();
        }
        let first = s.chars().next().unwrap_or(' ');
        let next = s[first.len_utf8().min(s.len())..].chars().next();
        let word = |s: &str| {
            let s = s[1..].trim_start_matches(' ');
            let n = s.find(' ').unwrap_or(s.len());
            (s[..n].to_owned(), s[n..].to_owned())
        };
        let (yes, rest) = match first {
            'n' | 'o' | 't' | 'e' | 'v' if !next.is_some_and(|c| c.is_ascii_alphanumeric()) => {
                (matches!(first, 'n' | 'o'), s[1..].to_owned())
            }
            'd' => {
                let (k, rest) = word(s);
                (
                    self.strings.contains_key(&k) || self.macros.contains_key(&k),
                    rest,
                )
            }
            'r' => {
                let (k, rest) = word(s);
                (self.numbers.contains_key(&k), rest)
            }
            'c' | 'F' | 'm' | 'S' => (true, word(s).1),
            _ if first.is_ascii_digit() || matches!(first, '(' | '-' | '+' | '.' | '\\') => {
                let n = room(s);
                (self.sum(&s[..n]) > 0.0, s[n..].to_owned())
            }
            _ => {
                let (a, i) = quoted(s, 0);
                let (a, from) = (a.to_owned(), i.saturating_sub(first.len_utf8()));
                let (b, end) = quoted(s, from);
                (a == b, s[end..].to_owned())
            }
        };
        (yes != no, rest)
    }

    /// 算式：从左到右，不分先后。
    pub fn sum(&self, s: &str) -> f64 {
        let mut at = 0;
        value(s.as_bytes(), &mut at, 0)
    }

    /// 一行字换成一个个带样子的字。
    pub fn ink(&self, s: &str, pen: &mut Pen, out: &mut Vec<Ink>) {
        let mut i = 0;
        while let Some(c) = s[i..].chars().next() {
            i += c.len_utf8();
            if c != '\\' {
                self.put(c, pen, out);
                continue;
            }
            let Some(e) = s[i..].chars().next() else {
                break;
            };
            i += e.len_utf8();
            match e {
                'f' => {
                    let (name, end) = named(s, i);
                    pen.pick(name);
                    i = end;
                }
                '(' | '[' => {
                    let (name, end) = named(s, i - 1);
                    self.glyph(name, pen, out);
                    i = end;
                }
                'C' => {
                    let (name, end) = quoted(s, i);
                    self.glyph(name, pen, out);
                    i = end;
                }
                'N' => {
                    let (n, end) = quoted(s, i);
                    if let Some(c) = n.parse().ok().and_then(char::from_u32) {
                        self.put(c, pen, out);
                    }
                    i = end;
                }
                'e' | '\\' => self.put('\\', pen, out),
                ' ' | '~' | '0' => self.put('\u{a0}', pen, out),
                't' => self.put('\t', pen, out),
                '-' | '\'' | '`' | '_' | '.' | '"' => self.put(e, pen, out),
                's' => i = size(s, i),
                'm' | 'M' | 'F' | 'g' | 'k' | 'O' | 'V' | 'Y' => i = named(s, i).1,
                'h' => {
                    let (n, end) = quoted(s, i);
                    // 往右挪的，空一格；往左的不管。
                    let blank = out.last().is_some_and(|l| l.c == ' ');
                    if !blank && !n.starts_with('-') && self.sum(n) >= 24.0 {
                        self.put(' ', pen, out);
                    }
                    i = end;
                }
                'v' => {
                    let (n, end) = quoted(s, i);
                    let n = n.trim_start_matches(['+', ' ']);
                    pen.level += if n.starts_with('-') { 1 } else { -1 };
                    i = end;
                }
                'u' => pen.level = pen.level.saturating_add(1),
                'd' => pen.level = pen.level.saturating_sub(1),
                'o' => {
                    // 几个字叠在一起：头一个，和压在上面的重音。
                    let (own, end) = quoted(s, i);
                    let mut all = Vec::new();
                    self.ink(own, pen, &mut all);
                    if let Some(first) = all.first() {
                        out.push(*first);
                        if let Some(c) = all.get(1).and_then(|a| over(a.c)) {
                            out.push(Ink { c, ..*first });
                        }
                    }
                    i = end;
                }
                'Z' => {
                    let (own, end) = quoted(s, i);
                    self.ink(own, pen, out);
                    i = end;
                }
                'A' | 'b' | 'B' | 'D' | 'H' | 'l' | 'L' | 'R' | 'S' | 'x' | 'X' => {
                    i = quoted(s, i).1;
                }
                // 不占地方的、只管怎样断行的，和不连下一行（在外面处理）。
                '&' | ')' | '%' | ':' | '/' | ',' | '|' | '^' | 'z' | 'c' | 'p' | 'a' | '{'
                | '}' | 'r' | '!' | '?' => {}
                _ => self.put(e, pen, out),
            }
        }
    }

    fn put(&self, c: char, pen: &Pen, out: &mut Vec<Ink>) {
        let c = self.swaps.get(&c).copied().unwrap_or(c);
        out.push(Ink {
            c,
            style: pen.style(),
            link: 0,
        });
    }

    /// `\(xx`、`\[xx]`。
    fn glyph(&self, name: &str, pen: &Pen, out: &mut Vec<Ink>) {
        let code = |h: &str| u32::from_str_radix(h, 16).ok().and_then(char::from_u32);
        if let Some(hex) = name.strip_prefix('u').filter(|h| h.len() >= 4) {
            for c in hex.split('_').filter_map(code) {
                self.put(c, pen, out);
            }
            return;
        }
        if let Some(n) = name.strip_prefix("char") {
            if let Some(c) = n.parse().ok().and_then(char::from_u32) {
                self.put(c, pen, out);
            }
            return;
        }
        if let Some((a, b)) = name.split_once(' ') {
            // 一个字和它上面的重音。
            self.glyph(a, pen, out);
            if let Some(c) = one(b).and_then(over) {
                self.put(c, pen, out);
            }
            return;
        }
        match one(name) {
            Some(c) => self.put(c, pen, out),
            None => {
                for c in name.chars() {
                    self.put(c, pen, out);
                }
            }
        }
    }
}

/// 有名字的字。
fn one(name: &str) -> Option<char> {
    let mut c = name.chars();
    if let (Some(only), None) = (c.next(), c.next()) {
        return Some(only);
    }
    let all = include_str!("glyphs.txt");
    let code = all
        .lines()
        .find_map(|l| l.strip_prefix(name)?.strip_prefix(' '))?;
    u32::from_str_radix(code.trim(), 16)
        .ok()
        .and_then(char::from_u32)
}

/// 单个的重音，写成压在前一个字上的那种。
fn over(c: char) -> Option<char> {
    Some(match c {
        '\u{b4}' | '\'' => '\u{301}',
        '`' => '\u{300}',
        '^' | '\u{2c6}' => '\u{302}',
        '~' | '\u{2dc}' => '\u{303}',
        '\u{a8}' | '"' => '\u{308}',
        '\u{2da}' => '\u{30a}',
        '\u{b8}' | ',' => '\u{327}',
        '\u{2d8}' => '\u{306}',
        '\u{2d9}' => '\u{307}',
        '\u{2dd}' => '\u{30b}',
        '\u{2c7}' => '\u{30c}',
        '\u{2db}' => '\u{328}',
        '\u{af}' => '\u{304}',
        '/' => '\u{338}',
        _ => return None,
    })
}

/// `\s` 后面的字号到哪里为止。
fn size(s: &str, i: usize) -> usize {
    let b = s.as_bytes();
    let mut at = i;
    if matches!(b.get(at), Some(b'+' | b'-')) {
        at += 1;
    }
    match b.get(at) {
        Some(b'(' | b'[') => named(s, at).1,
        Some(b'\'') => quoted(s, at).1,
        Some(d @ b'0'..=b'9') => {
            // 只有写成 1x、2x、3x 的才是两位数。
            let two = at == i && matches!(d, b'1'..=b'3');
            at + 1 + usize::from(two && b.get(at + 1).is_some_and(u8::is_ascii_digit))
        }
        _ => at,
    }
}

/// `[` 对着的 `]` 后面是哪里；里面还可以有。
fn matching(s: &str, from: usize) -> Option<usize> {
    let mut open = 0;
    for (i, c) in s[from..].char_indices() {
        match c {
            '[' => open += 1,
            ']' => open -= 1,
            _ => {}
        }
        if open == 0 {
            return Some(from + i + c.len_utf8());
        }
    }
    None
}

/// 一条算式有多长：到括号外面的空格为止。
fn room(s: &str) -> usize {
    let mut open = 0;
    for (i, c) in s.char_indices() {
        match c {
            '(' => open += 1,
            ')' => open -= 1,
            ' ' | '\t' if open <= 0 => return i,
            '\\' if s[i..].starts_with("\\{") => return i,
            _ => {}
        }
    }
    s.len()
}

fn value(b: &[u8], at: &mut usize, deep: usize) -> f64 {
    let blank = |at: &mut usize| {
        while b.get(*at) == Some(&b' ') {
            *at += 1;
        }
    };
    let one = |at: &mut usize| -> f64 {
        blank(at);
        let mut sign = 1.0;
        while let Some(c @ (b'+' | b'-')) = b.get(*at) {
            if *c == b'-' {
                sign = -sign;
            }
            *at += 1;
        }
        if b.get(*at) == Some(&b'(') && deep < 40 {
            *at += 1;
            let v = value(b, at, deep + 1);
            blank(at);
            if b.get(*at) == Some(&b')') {
                *at += 1;
            }
            return sign * v;
        }
        let from = *at;
        while b.get(*at).is_some_and(|c| c.is_ascii_digit() || *c == b'.') {
            *at += 1;
        }
        let own = std::str::from_utf8(&b[from..*at]).unwrap_or("");
        let n: f64 = own.parse().unwrap_or(0.0);
        let unit = match b.get(*at) {
            _ if from == *at => return 0.0,
            Some(b'i') => 240.0,
            Some(b'c') => 94.5,
            Some(b'P') => 40.0,
            Some(b'p') => 10.0 / 3.0,
            Some(b'm' | b'n') => 24.0,
            Some(b'v') => 40.0,
            Some(b'u' | b's' | b'z' | b'f' | b'M') => 1.0,
            _ => return sign * n,
        };
        *at += 1;
        sign * n * unit
    };
    let mut sum = one(at);
    loop {
        blank(at);
        let two = b.get(*at + 1).copied();
        let Some(op) = b.get(*at).copied() else {
            return sum;
        };
        let yes = |b: bool| if b { 1.0 } else { 0.0 };
        let wide = matches!((op, two), (b'<' | b'>', Some(b'=')) | (b'=', Some(b'=')))
            || op == b'<' && two == Some(b'>');
        *at += if wide { 2 } else { 1 };
        let mut next = || one(at);
        sum = match (op, two.filter(|_| wide)) {
            (b'+', _) => sum + next(),
            (b'-', _) => sum - next(),
            (b'*', _) => sum * next(),
            (b'/', _) => {
                let by = next();
                if by == 0.0 { 0.0 } else { (sum / by).trunc() }
            }
            (b'%', _) => {
                let by = next();
                if by == 0.0 { 0.0 } else { sum % by }
            }
            (b'<', Some(b'=')) => yes(sum <= next()),
            (b'>', Some(b'=')) => yes(sum >= next()),
            (b'<', Some(_)) => yes(sum != next()),
            (b'<', None) => yes(sum < next()),
            (b'>', _) => yes(sum > next()),
            (b'=', _) => yes(sum == next()),
            (b'&', _) => {
                let n = next();
                yes(sum > 0.0 && n > 0.0)
            }
            (b':', _) => {
                let n = next();
                yes(sum > 0.0 || n > 0.0)
            }
            _ => {
                *at -= 1;
                return sum;
            }
        };
    }
}
