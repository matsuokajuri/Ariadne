//! The words and grammar of expressions: the straight part of JavaScript, with functions.

use std::sync::Arc;

/// Longest expression read.
const LONGEST: usize = 64 << 10;

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Num(f64),
    Str(String),
    Name(String),
    Sign(&'static str),
}

#[derive(Debug)]
pub(super) enum Stmt {
    Do(Ex),
    /// `var name` and `var name = value`.
    Var(String, Option<Ex>),
    If(Ex, Vec<Stmt>, Vec<Stmt>),
    /// With what follows each round; `true` when the first round comes before the question.
    While(Ex, Vec<Stmt>, Option<Ex>, bool),
    Try(Vec<Stmt>, Vec<Stmt>),
    Return(Option<Ex>),
    Break,
    Continue,
    Throw,
}

/// A function of the expression's own.
#[derive(Debug)]
pub(super) struct Func {
    pub takes: Vec<String>,
    pub body: Vec<Stmt>,
}

/// An expression as read.
#[derive(Debug)]
pub(super) struct Code {
    pub body: Vec<Stmt>,
    /// The functions with a name, which are there before the first statement.
    pub funcs: Vec<(String, Arc<Func>)>,
}

impl Code {
    /// Reads `text`; nothing when it is more than is known here.
    pub fn read(text: &str) -> Option<Code> {
        if text.len() > LONGEST {
            return None;
        }
        let mut p = Parser {
            t: tokens(text)?,
            at: 0,
            deep: 0,
            funcs: Vec::new(),
        };
        let body = p.all()?;
        let whole = p.at == p.t.len() && !body.is_empty();
        whole.then_some(Code {
            body,
            funcs: p.funcs,
        })
    }
}

#[derive(Debug)]
pub(super) enum Ex {
    Num(f64),
    Str(String),
    Arr(Vec<Ex>),
    Name(String),
    Dot(Box<Ex>, String),
    At(Box<Ex>, Box<Ex>),
    Call(Box<Ex>, Vec<Ex>),
    One(&'static str, Box<Ex>),
    Two(&'static str, Box<Ex>, Box<Ex>),
    Pick(Box<Ex>, Box<Ex>, Box<Ex>),
    /// `name op= value`; an empty sign is a plain assignment.
    Put(String, &'static str, Box<Ex>),
    /// `name++` and the like: the step, and whether the new value counts.
    Step(String, f64, bool),
    /// `name[number] op= value`.
    PutAt(String, Box<Ex>, &'static str, Box<Ex>),
    Func(Arc<Func>),
}

const SIGNS: &[&str] = &[
    "===", "!==", "==", "!=", "<=", ">=", "&&", "||", "++", "--", "+=", "-=", "*=", "/=", "%=",
    "+", "-", "*", "/", "%", "<", ">", "!", "=", "(", ")", "[", "]", "{", "}", ",", ";", ".", "?",
    ":",
];

fn tokens(s: &str) -> Option<Vec<Token>> {
    let mut out = Vec::new();
    let mut rest = s;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
        if let Some(r) = rest.strip_prefix("//") {
            rest = r.find('\n').map_or("", |p| &r[p..]);
            continue;
        }
        if let Some(r) = rest.strip_prefix("/*") {
            rest = &r[r.find("*/")? + 2..];
            continue;
        }
        let Some(c) = rest.chars().next() else {
            return Some(out);
        };
        let digit = |c: char| c.is_ascii_digit();
        if digit(c) || c == '.' && rest[1..].starts_with(digit) {
            let mut end = rest
                .find(|c: char| !c.is_ascii_digit() && c != '.')
                .unwrap_or(rest.len());
            if rest[end..].starts_with(['e', 'E']) {
                let after = rest[end + 1..].trim_start_matches(['+', '-']);
                let from = rest.len() - after.len();
                let n = after.find(|c: char| !digit(c)).unwrap_or(after.len());
                if n > 0 {
                    end = from + n;
                }
            }
            out.push(Token::Num(rest[..end].parse().ok()?));
            rest = &rest[end..];
        } else if c == '"' || c == '\'' {
            let body = &rest[1..];
            let mut text = String::new();
            let mut chars = body.char_indices();
            let end = loop {
                let (i, x) = chars.next()?;
                match x {
                    '\\' => text.push(chars.next()?.1),
                    x if x == c => break i + 1,
                    x => text.push(x),
                }
            };
            out.push(Token::Str(text));
            rest = &body[end..];
        } else if c.is_alphabetic() || c == '_' || c == '$' {
            let end = rest
                .find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'))
                .unwrap_or(rest.len());
            out.push(Token::Name(rest[..end].to_owned()));
            rest = &rest[end..];
        } else {
            let sign = SIGNS.iter().find(|s| rest.starts_with(**s))?;
            out.push(Token::Sign(sign));
            rest = &rest[sign.len()..];
        }
    }
}

struct Parser {
    t: Vec<Token>,
    at: usize,
    deep: usize,
    funcs: Vec<(String, Arc<Func>)>,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.t.get(self.at)
    }

    fn sign(&self, s: &str) -> bool {
        matches!(self.peek(), Some(Token::Sign(x)) if *x == s)
    }

    fn eat(&mut self, s: &str) -> bool {
        let yes = self.sign(s);
        self.at += usize::from(yes);
        yes
    }

    fn word(&mut self, w: &str) -> bool {
        let yes = matches!(self.peek(), Some(Token::Name(x)) if x == w);
        self.at += usize::from(yes);
        yes
    }

    fn need(&mut self, s: &str) -> Option<()> {
        self.eat(s).then_some(())
    }

    /// Statements up to a closing brace or the end.
    fn all(&mut self) -> Option<Vec<Stmt>> {
        let mut out = Vec::new();
        while self.at < self.t.len() && !self.sign("}") {
            self.one(&mut out)?;
        }
        Some(out)
    }

    fn block(&mut self) -> Option<Vec<Stmt>> {
        self.deep += 1;
        if self.deep > 64 {
            return None;
        }
        let out = if self.eat("{") {
            let b = self.all()?;
            self.need("}")?;
            b
        } else {
            let mut b = Vec::new();
            self.one(&mut b)?;
            b
        };
        self.deep -= 1;
        Some(out)
    }

    fn one(&mut self, out: &mut Vec<Stmt>) -> Option<()> {
        if self.eat(";") {
            return Some(());
        }
        if self.word("var") || self.word("let") || self.word("const") {
            loop {
                let Some(Token::Name(n)) = self.peek().cloned() else {
                    return None;
                };
                self.at += 1;
                let v = match self.eat("=") {
                    true => Some(self.put()?),
                    false => None,
                };
                out.push(Stmt::Var(n, v));
                if !self.eat(",") {
                    break;
                }
            }
            self.eat(";");
            return Some(());
        }
        if self.word("if") {
            self.need("(")?;
            let c = self.expr()?;
            self.need(")")?;
            let yes = self.block()?;
            let no = if self.word("else") {
                self.block()?
            } else {
                Vec::new()
            };
            out.push(Stmt::If(c, yes, no));
            return Some(());
        }
        if self.word("while") {
            self.need("(")?;
            let c = self.expr()?;
            self.need(")")?;
            out.push(Stmt::While(c, self.block()?, None, false));
            return Some(());
        }
        if self.word("do") {
            let b = self.block()?;
            if !self.word("while") {
                return None;
            }
            self.need("(")?;
            let c = self.expr()?;
            self.need(")")?;
            self.eat(";");
            out.push(Stmt::While(c, b, None, true));
            return Some(());
        }
        if self.word("function") {
            let Some(Token::Name(n)) = self.peek().cloned() else {
                return None;
            };
            self.at += 1;
            let f = self.func()?;
            self.funcs.push((n, f));
            return Some(());
        }
        if self.word("try") {
            let b = self.block()?;
            let mut or = Vec::new();
            if self.word("catch") {
                if self.eat("(") {
                    self.at += 1;
                    self.need(")")?;
                }
                or = self.block()?;
            }
            out.push(Stmt::Try(b, or));
            if self.word("finally") {
                out.extend(self.block()?);
            }
            return Some(());
        }
        if self.word("return") {
            let v = match self.at == self.t.len() || self.sign(";") || self.sign("}") {
                true => None,
                false => Some(self.expr()?),
            };
            self.eat(";");
            out.push(Stmt::Return(v));
            return Some(());
        }
        for (w, s) in [("break", Stmt::Break), ("continue", Stmt::Continue)] {
            if self.word(w) {
                self.eat(";");
                out.push(s);
                return Some(());
            }
        }
        if self.word("throw") {
            self.expr()?;
            self.eat(";");
            out.push(Stmt::Throw);
            return Some(());
        }
        if self.word("for") {
            self.need("(")?;
            self.one(out)?;
            let c = if self.sign(";") {
                Ex::Num(1.0)
            } else {
                self.expr()?
            };
            self.need(";")?;
            let step = if self.sign(")") {
                None
            } else {
                Some(self.expr()?)
            };
            self.need(")")?;
            out.push(Stmt::While(c, self.block()?, step, false));
            return Some(());
        }
        if self.sign("{") {
            out.extend(self.block()?);
            return Some(());
        }
        if matches!(self.peek(), Some(Token::Name(n)) if matches!(n.as_str(), "switch" | "new" | "class"))
        {
            return None;
        }
        let e = self.expr()?;
        out.push(Stmt::Do(e));
        self.eat(";");
        Some(())
    }

    /// What follows the name of a function.
    fn func(&mut self) -> Option<Arc<Func>> {
        self.need("(")?;
        let mut takes = Vec::new();
        while !self.eat(")") {
            let Some(Token::Name(n)) = self.peek().cloned() else {
                return None;
            };
            self.at += 1;
            takes.push(n);
            self.eat(",");
        }
        if !self.sign("{") {
            return None;
        }
        let body = self.block()?;
        Some(Arc::new(Func { takes, body }))
    }

    /// Expressions with commas between: the last counts.
    fn expr(&mut self) -> Option<Ex> {
        let mut e = self.put()?;
        while self.eat(",") {
            let next = self.put()?;
            e = Ex::Two(",", Box::new(e), Box::new(next));
        }
        Some(e)
    }

    fn put(&mut self) -> Option<Ex> {
        self.deep += 1;
        if self.deep > 64 {
            return None;
        }
        let e = self.pick()?;
        let sign = [
            ("=", ""),
            ("+=", "+"),
            ("-=", "-"),
            ("*=", "*"),
            ("/=", "/"),
            ("%=", "%"),
        ]
        .into_iter()
        .find(|(s, _)| self.sign(s));
        let out = match (e, sign) {
            (Ex::Name(n), Some((_, op))) => {
                self.at += 1;
                Ex::Put(n, op, Box::new(self.put()?))
            }
            (Ex::At(o, i), Some((_, op))) if matches!(*o, Ex::Name(_)) => {
                self.at += 1;
                let Ex::Name(n) = *o else {
                    return None;
                };
                Ex::PutAt(n, i, op, Box::new(self.put()?))
            }
            (e, _) => e,
        };
        self.deep -= 1;
        Some(out)
    }

    fn pick(&mut self) -> Option<Ex> {
        let c = self.two(0)?;
        if !self.eat("?") {
            return Some(c);
        }
        let yes = self.put()?;
        self.need(":")?;
        let no = self.put()?;
        Some(Ex::Pick(Box::new(c), Box::new(yes), Box::new(no)))
    }

    fn two(&mut self, level: usize) -> Option<Ex> {
        const LEVELS: &[&[&str]] = &[
            &["||"],
            &["&&"],
            &["===", "!==", "==", "!="],
            &["<=", ">=", "<", ">"],
            &["+", "-"],
            &["*", "/", "%"],
        ];
        let Some(signs) = LEVELS.get(level) else {
            return self.unary();
        };
        let mut e = self.two(level + 1)?;
        while let Some(s) = signs.iter().find(|s| self.sign(s)) {
            self.at += 1;
            let r = self.two(level + 1)?;
            e = Ex::Two(s, Box::new(e), Box::new(r));
        }
        Some(e)
    }

    fn unary(&mut self) -> Option<Ex> {
        for s in ["-", "+", "!"] {
            if self.eat(s) {
                self.deep += 1;
                if self.deep > 64 {
                    return None;
                }
                let e = self.unary()?;
                self.deep -= 1;
                return Some(Ex::One(s, Box::new(e)));
            }
        }
        for (s, by) in [("++", 1.0), ("--", -1.0)] {
            if self.eat(s) {
                let Ex::Name(n) = self.after()? else {
                    return None;
                };
                return Some(Ex::Step(n, by, true));
            }
        }
        self.after()
    }

    fn after(&mut self) -> Option<Ex> {
        let mut e = match self.peek()?.clone() {
            Token::Num(n) => {
                self.at += 1;
                Ex::Num(n)
            }
            Token::Str(s) => {
                self.at += 1;
                Ex::Str(s)
            }
            Token::Name(n) if n == "function" => {
                self.at += 1;
                if matches!(self.peek(), Some(Token::Name(_))) {
                    self.at += 1;
                }
                Ex::Func(self.func()?)
            }
            Token::Name(n) => {
                self.at += 1;
                Ex::Name(n)
            }
            Token::Sign("(") => {
                self.at += 1;
                let e = self.expr()?;
                self.need(")")?;
                e
            }
            Token::Sign("[") => {
                self.at += 1;
                Ex::Arr(self.list("]")?)
            }
            Token::Sign(_) => return None,
        };
        loop {
            if self.eat(".") {
                let Some(Token::Name(n)) = self.peek().cloned() else {
                    return None;
                };
                self.at += 1;
                e = Ex::Dot(Box::new(e), n);
            } else if self.eat("[") {
                let i = self.expr()?;
                self.need("]")?;
                e = Ex::At(Box::new(e), Box::new(i));
            } else if self.eat("(") {
                e = Ex::Call(Box::new(e), self.list(")")?);
            } else {
                break;
            }
        }
        if let Ex::Name(n) = &e {
            for (s, by) in [("++", 1.0), ("--", -1.0)] {
                if self.sign(s) {
                    self.at += 1;
                    return Some(Ex::Step(n.clone(), by, false));
                }
            }
        }
        Some(e)
    }

    fn list(&mut self, end: &str) -> Option<Vec<Ex>> {
        let mut out = Vec::new();
        while !self.eat(end) {
            out.push(self.put()?);
            if !self.eat(",") {
                self.need(end)?;
                break;
            }
        }
        Some(out)
    }
}
