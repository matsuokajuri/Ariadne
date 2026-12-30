//! The expressions on properties: the straight part of JavaScript that After Effects users
//! write (assignments, conditions, loops, arithmetic) and After Effects' own functions
//! about time, keys and loops. One that asks for anything else is not read at all, and the
//! property keeps its own keys.

use std::collections::HashMap;
use std::sync::Arc;

use crate::prop::Prop;

/// Most steps one evaluation takes.
const STEPS: usize = 20_000;
/// Longest expression read.
const LONGEST: usize = 64 << 10;

/// What an expression can ask about the layer it is in.
#[derive(Debug, Default, Clone)]
pub(crate) struct Around {
    pub frame_rate: f64,
    pub size: (f64, f64),
    pub duration: f64,
    /// In, out and start of the layer, frames.
    pub times: (f64, f64, f64),
    pub index: f64,
    pub name: String,
    pub controls: Vec<Control>,
}

/// An effect's values by name.
#[derive(Debug, Clone)]
pub(crate) struct Control {
    pub names: [String; 2],
    pub values: Vec<([String; 2], Prop)>,
}

/// A property an expression stands on.
pub(crate) trait Motion {
    fn value(&self, t: f64) -> Vec<f64>;
    /// The times of its keys, frames.
    fn keys(&self) -> Vec<f64>;
}

/// A read expression.
#[derive(Debug, Clone)]
pub(crate) struct Expr {
    body: Arc<Vec<Stmt>>,
    around: Arc<Around>,
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Num(f64),
    Str(String),
    Name(String),
    Sign(&'static str),
}

#[derive(Debug)]
enum Stmt {
    Do(Ex),
    If(Ex, Vec<Stmt>, Vec<Stmt>),
    While(Ex, Vec<Stmt>, Option<Ex>),
}

#[derive(Debug, Clone)]
enum Ex {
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
}

#[derive(Debug, Clone, PartialEq)]
enum V {
    None,
    Num(f64),
    Bool(bool),
    Str(String),
    Arr(Vec<V>),
    /// A key, counted from 1.
    Key(usize),
    Effect(usize),
    /// Something with members, or a function.
    Known(&'static str),
}

const SIGNS: &[&str] = &[
    "===", "!==", "==", "!=", "<=", ">=", "&&", "||", "++", "--", "+=", "-=", "*=", "/=", "%=",
    "+", "-", "*", "/", "%", "<", ">", "!", "=", "(", ")", "[", "]", "{", "}", ",", ";", ".", "?",
    ":",
];

const KNOWN: &[&str] = &[
    "Math",
    "thisComp",
    "thisLayer",
    "thisProperty",
    "key",
    "nearestKey",
    "valueAtTime",
    "velocityAtTime",
    "speedAtTime",
    "loopOut",
    "loopIn",
    "loopOutDuration",
    "loopInDuration",
    "wiggle",
    "linear",
    "ease",
    "easeIn",
    "easeOut",
    "clamp",
    "random",
    "seedRandom",
    "effect",
    "degreesToRadians",
    "radiansToDegrees",
    "timeToFrames",
    "framesToTime",
    "add",
    "sub",
    "mul",
    "div",
    "length",
    "normalize",
    "$bm_sum",
    "$bm_sub",
    "$bm_mul",
    "$bm_div",
    "$bm_mod",
    "$bm_neg",
    "$bm_isInstanceOfArray",
    "sin",
    "cos",
    "tan",
    "asin",
    "acos",
    "atan",
    "atan2",
    "abs",
    "floor",
    "ceil",
    "round",
    "sqrt",
    "pow",
    "exp",
    "log",
    "min",
    "max",
    "sign",
    "trunc",
    "hypot",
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
                if self.eat("=") {
                    let v = self.put()?;
                    out.push(Stmt::Do(Ex::Put(n, "", Box::new(v))));
                }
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
            out.push(Stmt::While(c, self.block()?, None));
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
            out.push(Stmt::While(c, self.block()?, step));
            return Some(());
        }
        if self.sign("{") {
            out.extend(self.block()?);
            return Some(());
        }
        if matches!(self.peek(), Some(Token::Name(n)) if matches!(n.as_str(), "function" | "return" | "break" | "continue" | "switch" | "try" | "do" | "throw" | "new" | "class"))
        {
            return None;
        }
        let e = self.expr()?;
        out.push(Stmt::Do(e));
        self.eat(";");
        Some(())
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
        let out = if let Ex::Name(n) = &e {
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
            match sign {
                Some((_, op)) => {
                    self.at += 1;
                    Ex::Put(n.clone(), op, Box::new(self.put()?))
                }
                None => e,
            }
        } else {
            e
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

impl Expr {
    /// Reads `text`; nothing when it is more than is known here.
    pub fn parse(text: &str, around: &Arc<Around>) -> Option<Expr> {
        if text.len() > LONGEST {
            return None;
        }
        let mut p = Parser {
            t: tokens(text)?,
            at: 0,
            deep: 0,
        };
        let body = p.all()?;
        (p.at == p.t.len() && !body.is_empty()).then(|| Expr {
            body: Arc::new(body),
            around: around.clone(),
        })
    }

    /// The property's value at `t` frames.
    pub fn at(&self, m: &dyn Motion, t: f64) -> Option<Vec<f64>> {
        let mut run = Run {
            m,
            t,
            around: &self.around,
            vars: HashMap::new(),
            steps: STEPS,
            last: V::None,
        };
        run.all(&self.body)?;
        let v = run.vars.remove("$bm_rt").unwrap_or(run.last);
        let mut own = m.value(t);
        match v {
            V::Num(n) if n.is_finite() => {
                own.truncate(1);
                own.fill(n);
            }
            V::Arr(a) => {
                for (i, x) in a.iter().enumerate() {
                    let V::Num(n) = x else { return None };
                    if !n.is_finite() {
                        return None;
                    }
                    match own.get_mut(i) {
                        Some(o) => *o = *n,
                        None => own.push(*n),
                    }
                }
            }
            _ => return None,
        }
        Some(own)
    }
}

struct Run<'a> {
    m: &'a dyn Motion,
    t: f64,
    around: &'a Around,
    vars: HashMap<String, V>,
    steps: usize,
    last: V,
}

fn of(v: &[f64]) -> V {
    match v {
        [one] => V::Num(*one),
        v => V::Arr(v.iter().map(|x| V::Num(*x)).collect()),
    }
}

fn num(v: &V) -> Option<f64> {
    match v {
        V::Num(n) => Some(*n),
        V::Bool(b) => Some(f64::from(u8::from(*b))),
        V::Arr(a) => num(a.first()?),
        V::Str(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn truth(v: &V) -> bool {
    match v {
        V::None => false,
        V::Num(n) => *n != 0.0 && !n.is_nan(),
        V::Bool(b) => *b,
        V::Str(s) => !s.is_empty(),
        _ => true,
    }
}

/// Number by number; a single one goes with every one of a list.
fn math(op: &str, a: &V, b: &V) -> Option<V> {
    let f = |x: f64, y: f64| match op {
        "+" => x + y,
        "-" => x - y,
        "*" => x * y,
        "/" => x / y,
        _ => x % y,
    };
    Some(match (a, b) {
        (V::Str(_), _) | (_, V::Str(_)) if op == "+" => {
            let text = |v: &V| match v {
                V::Str(s) => Some(s.clone()),
                v => num(v).map(|n| n.to_string()),
            };
            V::Str(text(a)? + &text(b)?)
        }
        (V::Arr(a), V::Arr(b)) => V::Arr(
            (0..a.len().max(b.len()))
                .map(|i| match (a.get(i), b.get(i)) {
                    (Some(x), Some(y)) => Some(V::Num(f(num(x)?, num(y)?))),
                    (Some(x), None) | (None, Some(x)) => Some(x.clone()),
                    (None, None) => None,
                })
                .collect::<Option<_>>()?,
        ),
        // A sum with a single number changes the first one only.
        (V::Arr(a), b) | (b, V::Arr(a)) if op == "+" => {
            let mut a = a.clone();
            let first = a.first_mut()?;
            *first = V::Num(num(first)? + num(b)?);
            V::Arr(a)
        }
        (V::Arr(a), b) if op == "-" => {
            let mut a = a.clone();
            let first = a.first_mut()?;
            *first = V::Num(f(num(first)?, num(b)?));
            V::Arr(a)
        }
        (V::Arr(a), b) => {
            let b = num(b)?;
            V::Arr(
                a.iter()
                    .map(|x| Some(V::Num(f(num(x)?, b))))
                    .collect::<Option<_>>()?,
            )
        }
        (a, V::Arr(b)) => {
            let a = num(a)?;
            V::Arr(
                b.iter()
                    .map(|x| Some(V::Num(f(a, num(x)?))))
                    .collect::<Option<_>>()?,
            )
        }
        (a, b) => V::Num(f(num(a)?, num(b)?)),
    })
}

fn same(a: &V, b: &V) -> bool {
    match (num(a), num(b)) {
        (Some(x), Some(y)) => x == y,
        _ => a == b,
    }
}

/// A number between 0 and 1 that looks like chance and is the same every time.
fn chance(seed: i64) -> f64 {
    let mut x = (seed as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x5DEE_CE66;
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    (x >> 11) as f64 / (1u64 << 53) as f64
}

/// Smooth chance between −1 and 1 along `x`.
fn noise(x: f64, row: i64) -> f64 {
    let k = x.floor();
    let f = x - k;
    let f = f * f * (3.0 - 2.0 * f);
    let at = |i: f64| chance(i as i64 * 7919 + row * 104_729) * 2.0 - 1.0;
    at(k) * (1.0 - f) + at(k + 1.0) * f
}

impl Run<'_> {
    fn step(&mut self) -> Option<()> {
        self.steps = self.steps.checked_sub(1)?;
        Some(())
    }

    fn all(&mut self, body: &[Stmt]) -> Option<()> {
        for s in body {
            self.step()?;
            match s {
                Stmt::Do(e) => self.last = self.ex(e)?,
                Stmt::If(c, yes, no) => {
                    let c = self.ex(c)?;
                    self.all(if truth(&c) { yes } else { no })?;
                }
                Stmt::While(c, body, step) => loop {
                    let c = self.ex(c)?;
                    if !truth(&c) {
                        break;
                    }
                    self.all(body)?;
                    if let Some(s) = step {
                        self.ex(s)?;
                    }
                },
            }
        }
        Some(())
    }

    fn ex(&mut self, e: &Ex) -> Option<V> {
        self.step()?;
        Some(match e {
            Ex::Num(n) => V::Num(*n),
            Ex::Str(s) => V::Str(s.clone()),
            Ex::Arr(a) => V::Arr(a.iter().map(|e| self.ex(e)).collect::<Option<_>>()?),
            Ex::Name(n) => self.name(n)?,
            Ex::Dot(o, n) => {
                let o = self.ex(o)?;
                self.member(&o, n)?
            }
            Ex::At(o, i) => {
                let (o, i) = (self.ex(o)?, self.ex(i)?);
                let i = num(&i)?;
                match o {
                    V::Arr(a) => a.get(i as usize)?.clone(),
                    V::Num(n) if i == 0.0 => V::Num(n),
                    _ => return None,
                }
            }
            Ex::Call(f, args) => {
                let f = self.ex(f)?;
                let args: Vec<V> = args.iter().map(|e| self.ex(e)).collect::<Option<_>>()?;
                match f {
                    V::Known(f) => self.call(f, &args)?,
                    V::Effect(k) => {
                        let c = &self.around.controls[k];
                        let i = match args.first()? {
                            V::Str(s) => c.values.iter().position(|(n, _)| n.contains(s))?,
                            v => (num(v)? as usize).checked_sub(1)?,
                        };
                        of(&c.values.get(i)?.1.at(self.t))
                    }
                    _ => return None,
                }
            }
            Ex::One(s, e) => {
                let v = self.ex(e)?;
                match *s {
                    "-" => math("*", &v, &V::Num(-1.0))?,
                    "!" => V::Bool(!truth(&v)),
                    _ => v,
                }
            }
            Ex::Two("&&", a, b) => {
                let a = self.ex(a)?;
                if truth(&a) { self.ex(b)? } else { a }
            }
            Ex::Two("||", a, b) => {
                let a = self.ex(a)?;
                if truth(&a) { a } else { self.ex(b)? }
            }
            Ex::Two(s, a, b) => {
                let (a, b) = (self.ex(a)?, self.ex(b)?);
                match *s {
                    "," => b,
                    "==" | "===" => V::Bool(same(&a, &b)),
                    "!=" | "!==" => V::Bool(!same(&a, &b)),
                    "<" => V::Bool(num(&a)? < num(&b)?),
                    ">" => V::Bool(num(&a)? > num(&b)?),
                    "<=" => V::Bool(num(&a)? <= num(&b)?),
                    ">=" => V::Bool(num(&a)? >= num(&b)?),
                    op => math(op, &a, &b)?,
                }
            }
            Ex::Pick(c, yes, no) => {
                let c = self.ex(c)?;
                self.ex(if truth(&c) { yes } else { no })?
            }
            Ex::Put(n, op, e) => {
                let mut v = self.ex(e)?;
                if !op.is_empty() {
                    let old = self.vars.get(n)?.clone();
                    v = math(op, &old, &v)?;
                }
                self.vars.insert(n.clone(), v.clone());
                v
            }
            Ex::Step(n, by, new) => {
                let old = num(self.vars.get(n)?)?;
                self.vars.insert(n.clone(), V::Num(old + by));
                V::Num(if *new { old + by } else { old })
            }
        })
    }

    fn seconds(&self, frames: f64) -> V {
        V::Num(frames / self.around.frame_rate)
    }

    fn name(&self, n: &str) -> Option<V> {
        if let Some(v) = self.vars.get(n) {
            return Some(v.clone());
        }
        let a = self.around;
        Some(match n {
            "time" => self.seconds(self.t),
            "value" => of(&self.m.value(self.t)),
            "true" => V::Bool(true),
            "false" => V::Bool(false),
            "undefined" | "null" => V::None,
            "numKeys" | "velocity" | "speed" => self.member(&V::Known("thisProperty"), n)?,
            "inPoint" => self.seconds(a.times.0),
            "outPoint" => self.seconds(a.times.1),
            "startTime" => self.seconds(a.times.2),
            "index" => V::Num(a.index),
            "name" => V::Str(a.name.clone()),
            n => V::Known(KNOWN.iter().find(|k| **k == n)?),
        })
    }

    fn member(&self, o: &V, n: &str) -> Option<V> {
        let a = self.around;
        Some(match (o, n) {
            (V::Arr(v), "length") => V::Num(v.len() as f64),
            (V::Key(k), "index") => V::Num(*k as f64),
            (V::Key(k), "time") => self.seconds(*self.m.keys().get(k - 1)?),
            (V::Key(k), "value") => of(&self.m.value(*self.m.keys().get(k - 1)?)),
            (V::Known("Math"), "PI") => V::Num(std::f64::consts::PI),
            (V::Known("Math"), "E") => V::Num(std::f64::consts::E),
            (V::Known("Math"), n) => V::Known(KNOWN.iter().find(|k| **k == n)?),
            (V::Known("thisComp"), "frameDuration") => V::Num(1.0 / a.frame_rate),
            (V::Known("thisComp"), "width") => V::Num(a.size.0),
            (V::Known("thisComp"), "height") => V::Num(a.size.1),
            (V::Known("thisComp"), "duration") => self.seconds(a.duration),
            (V::Known("thisComp"), "displayStartTime") => V::Num(0.0),
            (V::Known("thisProperty"), "numKeys") => V::Num(self.m.keys().len() as f64),
            (V::Known("thisProperty"), "velocity") => self.velocity(self.t),
            (V::Known("thisProperty"), "speed") => self.speed(self.t),
            (V::Known("thisProperty" | "thisLayer"), n) => self.name(n)?,
            _ => return None,
        })
    }

    fn velocity(&self, t: f64) -> V {
        let (a, b) = (self.m.value(t - 0.01), self.m.value(t + 0.01));
        let k = self.around.frame_rate / 0.02;
        of(&a
            .iter()
            .zip(&b)
            .map(|(a, b)| (b - a) * k)
            .collect::<Vec<_>>())
    }

    fn speed(&self, t: f64) -> V {
        let v = match self.velocity(t) {
            V::Arr(a) => a.iter().filter_map(num).map(|x| x * x).sum::<f64>().sqrt(),
            v => num(&v).unwrap_or(0.0).abs(),
        };
        V::Num(v)
    }

    fn call(&mut self, f: &str, args: &[V]) -> Option<V> {
        let n = |i: usize| args.get(i).and_then(num);
        let fr = self.around.frame_rate;
        let single = |g: fn(f64) -> f64| n(0).map(|x| V::Num(g(x)));
        Some(match f {
            "$bm_sum" | "add" => math("+", args.first()?, args.get(1)?)?,
            "$bm_sub" | "sub" => math("-", args.first()?, args.get(1)?)?,
            "$bm_mul" | "mul" => math("*", args.first()?, args.get(1)?)?,
            "$bm_div" | "div" => math("/", args.first()?, args.get(1)?)?,
            "$bm_mod" => math("%", args.first()?, args.get(1)?)?,
            "$bm_neg" => math("*", args.first()?, &V::Num(-1.0))?,
            "$bm_isInstanceOfArray" => V::Bool(matches!(args.first(), Some(V::Arr(_)))),
            "sin" => single(f64::sin)?,
            "cos" => single(f64::cos)?,
            "tan" => single(f64::tan)?,
            "asin" => single(f64::asin)?,
            "acos" => single(f64::acos)?,
            "atan" => single(f64::atan)?,
            "atan2" => V::Num(n(0)?.atan2(n(1)?)),
            "abs" => single(f64::abs)?,
            "floor" => single(f64::floor)?,
            "ceil" => single(f64::ceil)?,
            "round" => V::Num((n(0)? + 0.5).floor()),
            "trunc" => single(f64::trunc)?,
            "sqrt" => single(f64::sqrt)?,
            "sign" => V::Num(if n(0)? == 0.0 { 0.0 } else { n(0)?.signum() }),
            "pow" => V::Num(n(0)?.powf(n(1)?)),
            "exp" => single(f64::exp)?,
            "log" => single(f64::ln)?,
            "min" => V::Num(args.iter().filter_map(num).fold(f64::INFINITY, f64::min)),
            "max" => V::Num(
                args.iter()
                    .filter_map(num)
                    .fold(f64::NEG_INFINITY, f64::max),
            ),
            "hypot" => V::Num(
                args.iter()
                    .filter_map(num)
                    .map(|x| x * x)
                    .sum::<f64>()
                    .sqrt(),
            ),
            "degreesToRadians" => V::Num(n(0)?.to_radians()),
            "radiansToDegrees" => V::Num(n(0)?.to_degrees()),
            "timeToFrames" => V::Num(n(0).unwrap_or(self.t / fr) * fr),
            "framesToTime" => V::Num(n(0)? / fr),
            "length" => {
                let v = match args.get(1) {
                    Some(b) => math("-", args.first()?, b)?,
                    None => args.first()?.clone(),
                };
                let V::Arr(v) = v else {
                    return Some(V::Num(num(&v)?.abs()));
                };
                V::Num(v.iter().filter_map(num).map(|x| x * x).sum::<f64>().sqrt())
            }
            "normalize" => {
                let l = num(&self.call("length", args)?)?;
                math("/", args.first()?, &V::Num(l))?
            }
            "clamp" => match args.first()? {
                V::Arr(a) => V::Arr(
                    a.iter()
                        .map(|x| Some(V::Num(num(x)?.max(n(1)?).min(n(2)?))))
                        .collect::<Option<_>>()?,
                ),
                v => V::Num(num(v)?.max(n(1)?).min(n(2)?)),
            },
            "linear" | "ease" | "easeIn" | "easeOut" => {
                let (from, to, a, b) = if args.len() >= 5 {
                    (n(1)?, n(2)?, &args[3], &args[4])
                } else {
                    (0.0, 1.0, args.get(1)?, args.get(2)?)
                };
                let x = if to == from {
                    f64::from(u8::from(n(0)? >= to))
                } else {
                    ((n(0)? - from) / (to - from)).clamp(0.0, 1.0)
                };
                let x = match f {
                    "ease" => crate::prop::ease((0.333, 0.0), (0.667, 1.0), x),
                    "easeIn" => crate::prop::ease((0.333, 0.0), (0.833, 0.833), x),
                    "easeOut" => crate::prop::ease((0.167, 0.167), (0.667, 1.0), x),
                    _ => x,
                };
                let part = math("*", &math("-", b, a)?, &V::Num(x))?;
                math("+", a, &part)?
            }
            "seedRandom" => V::None,
            "random" => {
                let r = chance((self.t * 31.0) as i64 + self.steps as i64);
                match (n(0), n(1)) {
                    (Some(a), Some(b)) => V::Num(a + (b - a) * r),
                    (Some(a), None) => V::Num(a * r),
                    _ => V::Num(r),
                }
            }
            "wiggle" => {
                let (freq, amp) = (n(0)?, n(1)?);
                let octaves = n(2).unwrap_or(1.0).clamp(1.0, 8.0) as u32;
                let less = n(3).unwrap_or(0.5);
                let at = n(4).unwrap_or(self.t / fr);
                let row = self.around.index as i64 * 31;
                let mut v = self.m.value(self.t);
                for (d, x) in v.iter_mut().enumerate() {
                    let (mut f, mut a) = (freq, amp);
                    for o in 0..octaves {
                        *x += noise(at * f, row + d as i64 * 8 + i64::from(o)) * a;
                        f *= 2.0;
                        a *= less;
                    }
                }
                of(&v)
            }
            "key" => {
                let k = n(0)? as usize;
                if k == 0 || k > self.m.keys().len() {
                    return None;
                }
                V::Key(k)
            }
            "nearestKey" => {
                let at = n(0)? * fr;
                let keys = self.m.keys();
                let near = keys
                    .iter()
                    .enumerate()
                    .min_by(|a, b| (a.1 - at).abs().total_cmp(&(b.1 - at).abs()))?;
                V::Key(near.0 + 1)
            }
            "valueAtTime" => of(&self.m.value(n(0)? * fr)),
            "velocityAtTime" => self.velocity(n(0)? * fr),
            "speedAtTime" => self.speed(n(0)? * fr),
            "effect" => V::Effect(match args.first()? {
                V::Str(s) => self
                    .around
                    .controls
                    .iter()
                    .position(|c| c.names.contains(s))?,
                v => {
                    let k = (num(v)? as usize).checked_sub(1)?;
                    (k < self.around.controls.len()).then_some(k)?
                }
            }),
            "loopOut" | "loopIn" | "loopOutDuration" | "loopInDuration" => self.round(f, args)?,
            _ => return None,
        })
    }

    /// The keys over and over, before the first or after the last.
    fn round(&self, f: &str, args: &[V]) -> Option<V> {
        let kind = match args.first() {
            Some(V::Str(s)) => s.to_ascii_lowercase(),
            None | Some(V::None) => "cycle".into(),
            _ => return None,
        };
        let some = args.get(1).and_then(num).unwrap_or(0.0).max(0.0);
        let keys = self.m.keys();
        let out = f.starts_with("loopOut");
        let (t, m) = (self.t, self.m);
        let (Some(&first), Some(&last)) = (keys.first(), keys.last()) else {
            return Some(of(&m.value(t)));
        };
        if keys.len() < 2 || out && t <= last || !out && t >= first {
            return Some(of(&m.value(t)));
        }
        // The part that comes back.
        let (a, b) = match (f, some > 0.0) {
            ("loopOut", true) => (keys[keys.len().saturating_sub(1 + some as usize)], last),
            ("loopIn", true) => (first, keys[(some as usize).min(keys.len() - 1)]),
            ("loopOutDuration", true) => (last - some * self.around.frame_rate, last),
            ("loopInDuration", true) => (first, first + some * self.around.frame_rate),
            _ => (first, last),
        };
        let long = b - a;
        if long <= 0.0 {
            return Some(of(&m.value(t)));
        }
        if kind == "continue" {
            let end = if out { last } else { first };
            let near = if out { end - 0.01 } else { end + 0.01 };
            let (v, w) = (m.value(end), m.value(near));
            let k = (t - end) / (end - near);
            let on: Vec<f64> = v.iter().zip(&w).map(|(v, w)| v + (v - w) * k).collect();
            return Some(of(&on));
        }
        let turns = ((t - a) / long).floor();
        let into = (t - a) - turns * long;
        Some(of(&match kind.as_str() {
            "pingpong" if turns.rem_euclid(2.0) >= 1.0 => m.value(b - into),
            "offset" => {
                let (from, to) = (m.value(a), m.value(b));
                let mut v = m.value(a + into);
                for (i, x) in v.iter_mut().enumerate() {
                    *x += (to.get(i)? - from.get(i)?) * turns;
                }
                v
            }
            _ => m.value(a + into),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// From 0 to 10 over ten frames.
    struct Ramp;

    impl Motion for Ramp {
        fn value(&self, t: f64) -> Vec<f64> {
            vec![t.clamp(0.0, 10.0)]
        }
        fn keys(&self) -> Vec<f64> {
            vec![0.0, 10.0]
        }
    }

    fn around() -> Arc<Around> {
        Arc::new(Around {
            frame_rate: 10.0,
            controls: vec![Control {
                names: ["Slider".into(), "ADBE Slider Control".into()],
                values: vec![(
                    ["Slider".into(), "ADBE Slider Control-0001".into()],
                    Prop::Fixed(vec![7.0]),
                )],
            }],
            ..Around::default()
        })
    }

    fn at(text: &str, t: f64) -> Option<f64> {
        let e = Expr::parse(text, &around())?;
        e.at(&Ramp, t).map(|v| v[0])
    }

    #[test]
    fn keys_come_round() {
        let of = |s: &str| format!("var $bm_rt;\n$bm_rt = {s};");
        assert_eq!(at(&of("loopOut('cycle')"), 13.0), Some(3.0));
        assert_eq!(at(&of("loopOut()"), 5.0), Some(5.0));
        assert_eq!(at(&of("loopOut('pingpong')"), 13.0), Some(7.0));
        assert_eq!(at(&of("loopOut('offset')"), 13.0), Some(13.0));
        assert_eq!(at(&of("thisProperty.loopIn(\"cycle\")"), -3.0), Some(7.0));
        let on = at(&of("loopOut('continue')"), 15.0).unwrap();
        assert!((on - 15.0).abs() < 1e-6, "{on}");
    }

    #[test]
    fn sums_and_conditions() {
        assert_eq!(at("$bm_rt = $bm_mul(time, 360);", 5.0), Some(180.0));
        assert_eq!(
            at("value * 2 + effect('Slider')('Slider')", 5.0),
            Some(17.0)
        );
        assert_eq!(
            at(
                "var n = 0; for (i = 0; i < 4; i++) { n += i } if (n > 5) { n = 1 } else n = 2; n",
                0.0
            ),
            Some(1.0)
        );
        assert_eq!(at("time > 1 ? 5 : Math.max(1, 2, 3)", 0.0), Some(3.0));
        let bounce = "var amp, freq, decay, n, t, v; amp = 0.1; freq = 2; decay = 4;
            $bm_rt = n = 0;
            if (numKeys > 0) { $bm_rt = n = nearestKey(time).index; if (key(n).time > time) { n--; } }
            if (n == 0) { $bm_rt = t = 0; } else { $bm_rt = t = $bm_sub(time, key(n).time); }
            if (n > 0 && t < 1) {
                v = velocityAtTime($bm_sub(key(n).time, $bm_div(thisComp.frameDuration, 10)));
                $bm_rt = $bm_sum(value, $bm_div($bm_mul($bm_mul(v, amp), Math.sin($bm_mul($bm_mul($bm_mul(freq, t), 2), Math.PI))), Math.exp($bm_mul(decay, t))));
            } else { $bm_rt = value; }";
        let v = at(bounce, 11.0).unwrap();
        assert!(v > 10.3 && v < 11.0, "{v}");
        // Always the same, and near the value.
        let w = at("wiggle(2, 3)", 5.0).unwrap();
        assert!((w - 5.0).abs() <= 3.0 && at("wiggle(2, 3)", 5.0) == Some(w));
    }

    #[test]
    fn others_are_left_alone() {
        assert!(at("thisComp.layer('Null 1').transform.position", 0.0).is_none());
        assert!(at("function f() { return 1 } f()", 0.0).is_none());
        assert!(at("while (true) { a = 1 }", 0.0).is_none());
        assert!(at(&"(".repeat(5000), 0.0).is_none());
        assert!(at("'abc", 0.0).is_none());
    }
}
