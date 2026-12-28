//! The drawing code of draw.io's own shapes. It is JavaScript of a very plain kind: numbers, `if`,
//! `while`, `for`, and calls of the canvas; only what is in `library/` has to work.

use std::collections::HashMap;
use std::sync::Arc;

use specular_drawpage::kurbo::Join;
use specular_drawpage::{Point, Rect};

use super::canvas::Canvas;
use super::stencil::{Stencil, named};
use crate::colour;

/// Steps a shape may take, however odd the values in a file are.
const MOST: u32 = 100_000;

pub(super) struct Script {
    /// What the shape takes where the style says nothing.
    values: HashMap<String, f64>,
    body: Vec<Stmt>,
}

enum Stmt {
    Set(String, Expr),
    Do(Expr),
    If(Expr, Vec<Stmt>, Vec<Stmt>),
    /// Condition, what runs each time, and after it.
    While(Expr, Vec<Stmt>, Vec<Stmt>),
}

enum Expr {
    Num(f64),
    Str(String),
    Name(String),
    List(Vec<Expr>),
    Member(Box<Expr>, String),
    Index(Box<Expr>, Box<Expr>),
    Call(Box<Expr>, Vec<Expr>),
    Not(Box<Expr>),
    Minus(Box<Expr>),
    Two(&'static str, Box<Expr>, Box<Expr>),
}

#[derive(Clone)]
enum Value {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    List(Arc<[Value]>),
    Stencil(Arc<Stencil>),
}

impl Value {
    fn num(&self) -> f64 {
        match self {
            Value::Num(v) => *v,
            Value::Bool(b) => f64::from(u8::from(*b)),
            // As far as there is a number, like `parseFloat`.
            Value::Str(s) => {
                let s = s.trim();
                let end = s
                    .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e')))
                    .unwrap_or(s.len());
                s[..end].parse().unwrap_or(f64::NAN)
            }
            _ => f64::NAN,
        }
    }

    fn truth(&self) -> bool {
        match self {
            Value::Null => false,
            Value::Bool(b) => *b,
            Value::Num(v) => *v != 0.0 && !v.is_nan(),
            Value::Str(s) => !s.is_empty(),
            _ => true,
        }
    }

    fn same(&self, o: &Value) -> bool {
        match (self, o) {
            (Value::Null, Value::Null) => true,
            (Value::Null, _) | (_, Value::Null) => false,
            (Value::Str(a), Value::Str(b)) => a == b,
            _ => self.num() == o.num(),
        }
    }

    fn colour(&self) -> Option<[u8; 4]> {
        match self {
            Value::Str(s) => colour(s),
            _ => None,
        }
    }
}

const MARKS: [&str; 9] = ["===", "!==", "==", "!=", "<=", ">=", "&&", "||", "++"];

/// Operators, the loosest first.
const LEVELS: [&[&str]; 6] = [
    &["||"],
    &["&&"],
    &["==", "!="],
    &["<=", ">=", "<", ">"],
    &["+", "-"],
    &["*", "/", "%"],
];

struct Reader<'a> {
    words: Vec<&'a str>,
    at: usize,
}

fn words(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = s.trim_start();
    while let Some(c) = rest.chars().next() {
        let part = |ok: fn(char) -> bool| rest.find(|c| !ok(c)).unwrap_or(rest.len());
        let n = if c == '\'' || c == '"' {
            rest[1..].find(c).map_or(rest.len(), |i| i + 2)
        } else if c.is_ascii_digit()
            || c == '.' && rest[1..].starts_with(|c: char| c.is_ascii_digit())
        {
            part(|c| c.is_ascii_digit() || c == '.')
        } else if c.is_ascii_alphabetic() || c == '_' {
            part(|c| c.is_ascii_alphanumeric() || c == '_')
        } else {
            let mark = MARKS.iter().find(|m| rest.starts_with(**m));
            mark.map_or(c.len_utf8(), |m| m.len())
        };
        out.push(&rest[..n]);
        rest = rest[n..].trim_start();
    }
    out
}

impl Reader<'_> {
    fn peek(&self) -> &str {
        self.words.get(self.at).copied().unwrap_or("")
    }

    fn eat(&mut self, w: &str) -> bool {
        let is = self.peek() == w;
        self.at += usize::from(is);
        is
    }

    fn need(&mut self, w: &str) -> Option<()> {
        self.eat(w).then_some(())
    }

    /// Statements up to the brace that closes them.
    fn block(&mut self) -> Option<Vec<Stmt>> {
        if !self.eat("{") {
            let mut out = Vec::new();
            self.stmt(&mut out)?;
            return Some(out);
        }
        let mut out = Vec::new();
        while !self.eat("}") {
            self.stmt(&mut out)?;
        }
        Some(out)
    }

    /// `name=…` or `name++`, else a call.
    fn plain(&mut self) -> Option<Stmt> {
        self.eat("var");
        let left = self.expr(0)?;
        let one = |n: &str| {
            let is = Box::new(Expr::Name(n.to_owned()));
            Expr::Two("+", is, Box::new(Expr::Num(1.0)))
        };
        Some(match left {
            Expr::Name(n) if self.eat("=") => Stmt::Set(n, self.expr(0)?),
            Expr::Name(n) if self.eat("++") => {
                let next = one(&n);
                Stmt::Set(n, next)
            }
            // `c.pointerEvents=false` is for the mouse.
            Expr::Member(..) if self.eat("=") => Stmt::Do(self.expr(0)?),
            e => Stmt::Do(e),
        })
    }

    fn stmt(&mut self, out: &mut Vec<Stmt>) -> Option<()> {
        if self.eat(";") {
            return Some(());
        }
        if self.eat("try") {
            out.append(&mut self.block()?);
            self.need("catch")?;
            self.need("(")?;
            self.at += 1;
            self.need(")")?;
            self.block()?;
            return Some(());
        }
        if self.eat("if") {
            self.need("(")?;
            let test = self.expr(0)?;
            self.need(")")?;
            let yes = self.block()?;
            let no = if self.eat("else") {
                self.block()?
            } else {
                Vec::new()
            };
            out.push(Stmt::If(test, yes, no));
            return Some(());
        }
        if self.eat("while") {
            self.need("(")?;
            let test = self.expr(0)?;
            self.need(")")?;
            out.push(Stmt::While(test, self.block()?, Vec::new()));
            return Some(());
        }
        if self.eat("for") {
            self.need("(")?;
            out.push(self.plain()?);
            self.need(";")?;
            let test = self.expr(0)?;
            self.need(";")?;
            let step = self.plain()?;
            self.need(")")?;
            out.push(Stmt::While(test, self.block()?, vec![step]));
            return Some(());
        }
        out.push(self.plain()?);
        // One of the shapes leaves it out at the end of a line.
        self.eat(";");
        Some(())
    }

    fn expr(&mut self, level: usize) -> Option<Expr> {
        let Some(ops) = LEVELS.get(level) else {
            return self.one();
        };
        let mut left = self.expr(level + 1)?;
        while let Some(op) = {
            let w = self.peek();
            let w = w.strip_suffix('=').filter(|s| s.len() == 2).unwrap_or(w);
            ops.iter().find(|o| **o == w)
        } {
            self.at += 1;
            let right = self.expr(level + 1)?;
            left = Expr::Two(op, Box::new(left), Box::new(right));
        }
        Some(left)
    }

    fn list(&mut self, end: &str) -> Option<Vec<Expr>> {
        let mut out = Vec::new();
        while !self.eat(end) {
            out.push(self.expr(0)?);
            if !self.eat(",") {
                self.need(end)?;
                break;
            }
        }
        Some(out)
    }

    fn one(&mut self) -> Option<Expr> {
        let w = *self.words.get(self.at)?;
        self.at += 1;
        let c = w.chars().next()?;
        let mut e = match w {
            "!" => return Some(Expr::Not(Box::new(self.one()?))),
            "-" => return Some(Expr::Minus(Box::new(self.one()?))),
            "(" => {
                let e = self.expr(0)?;
                self.need(")")?;
                e
            }
            "[" => Expr::List(self.list("]")?),
            _ if c == '\'' || c == '"' => Expr::Str(w.trim_matches(c).to_owned()),
            _ if c.is_ascii_digit() || c == '.' => Expr::Num(w.parse().ok()?),
            _ if c.is_ascii_alphabetic() || c == '_' => Expr::Name(w.to_owned()),
            _ => return None,
        };
        loop {
            e = if self.eat(".") {
                let name = (*self.words.get(self.at)?).to_owned();
                self.at += 1;
                Expr::Member(Box::new(e), name)
            } else if self.eat("[") {
                let i = self.expr(0)?;
                self.need("]")?;
                Expr::Index(Box::new(e), Box::new(i))
            } else if self.eat("(") {
                Expr::Call(Box::new(e), self.list(")")?)
            } else {
                return Some(e);
            };
        }
    }
}

struct Run<'a, 'c, 'r> {
    script: &'a Script,
    /// What the style says of a key.
    style: &'a dyn Fn(&str) -> Option<String>,
    names: HashMap<&'a str, Value>,
    c: &'c mut Canvas<'r>,
    left: u32,
}

impl Script {
    pub fn read(values: &str, code: &str) -> Option<Script> {
        let mut r = Reader {
            words: words(code),
            at: 0,
        };
        let body = r.block()?;
        let values = values
            .split(',')
            .filter_map(|v| v.split_once('='))
            .filter_map(|(k, v)| Some((k.to_owned(), v.parse().ok()?)))
            .collect();
        (r.at == r.words.len()).then_some(Script { values, body })
    }

    /// Draws the shape `w` by `h`.
    pub fn draw(
        &self,
        c: &mut Canvas<'_>,
        (w, h): (f64, f64),
        style: &dyn Fn(&str) -> Option<String>,
    ) {
        let names = [("x", 0.0), ("y", 0.0), ("w", w), ("h", h)];
        let mut run = Run {
            script: self,
            style,
            names: names.map(|(k, v)| (k, Value::Num(v))).into(),
            c,
            left: MOST,
        };
        run.all(&self.body);
    }
}

impl<'a> Run<'a, '_, '_> {
    fn all(&mut self, body: &'a [Stmt]) {
        for s in body {
            if self.left == 0 {
                return;
            }
            self.left -= 1;
            match s {
                Stmt::Set(name, e) => {
                    let v = self.value(e);
                    self.names.insert(name, v);
                }
                Stmt::Do(e) => {
                    self.value(e);
                }
                Stmt::If(test, yes, no) => {
                    let which = if self.value(test).truth() { yes } else { no };
                    self.all(which);
                }
                Stmt::While(test, body, after) => {
                    while self.left > 0 && self.value(test).truth() {
                        self.left -= 1;
                        self.all(body);
                        self.all(after);
                    }
                }
            }
        }
    }

    fn value(&mut self, e: &'a Expr) -> Value {
        match e {
            Expr::Num(v) => Value::Num(*v),
            Expr::Str(s) => Value::Str(s.clone()),
            Expr::List(v) => Value::List(v.iter().map(|e| self.value(e)).collect()),
            Expr::Name(n) => match n.as_str() {
                "true" => Value::Bool(true),
                "false" => Value::Bool(false),
                n => self.names.get(n).cloned().unwrap_or(Value::Null),
            },
            Expr::Not(e) => Value::Bool(!self.value(e).truth()),
            Expr::Minus(e) => Value::Num(-self.value(e).num()),
            Expr::Index(list, i) => {
                let i = self.value(i).num();
                match self.value(list) {
                    Value::List(v) if i >= 0.0 => v.get(i as usize).cloned(),
                    _ => None,
                }
                .unwrap_or(Value::Null)
            }
            Expr::Member(of, name) => self.member(of, name),
            Expr::Call(f, args) => self.call(f, args),
            Expr::Two(op, a, b) => self.two(op, a, b),
        }
    }

    fn two(&mut self, op: &str, a: &'a Expr, b: &'a Expr) -> Value {
        let left = self.value(a);
        if op == "&&" && !left.truth() || op == "||" && left.truth() {
            return left;
        }
        let right = self.value(b);
        let (x, y) = (left.num(), right.num());
        match op {
            "&&" | "||" => right,
            "==" => Value::Bool(left.same(&right)),
            "!=" => Value::Bool(!left.same(&right)),
            "<=" => Value::Bool(x <= y),
            ">=" => Value::Bool(x >= y),
            "<" => Value::Bool(x < y),
            ">" => Value::Bool(x > y),
            "+" => match (left, right) {
                (Value::Str(a), Value::Str(b)) => Value::Str(a + &b),
                _ => Value::Num(x + y),
            },
            "-" => Value::Num(x - y),
            "*" => Value::Num(x * y),
            "/" => Value::Num(x / y),
            _ => Value::Num(x % y),
        }
    }

    fn member(&mut self, of: &'a Expr, name: &str) -> Value {
        match of {
            Expr::Name(n) if n == "Math" && name == "PI" => Value::Num(std::f64::consts::PI),
            Expr::Name(n) if n == "mxConstants" && name == "STYLE_POINTER_EVENTS" => {
                Value::Str("pointerEvents".into())
            }
            Expr::Name(n) if n == "this" => match name {
                "strokeOpacity" => {
                    let v = (self.style)("strokeOpacity");
                    Value::Num(v.and_then(|v| v.parse().ok()).unwrap_or(100.0))
                }
                // There where it is drawn, too, only not to be read as a value.
                "style" | "state" => Value::Bool(true),
                name => (self.script.values.get(name)).map_or(Value::Null, |v| Value::Num(*v)),
            },
            of => match self.value(of) {
                Value::List(v) if name == "length" => Value::Num(v.len() as f64),
                _ => Value::Null,
            },
        }
    }

    fn call(&mut self, f: &'a Expr, args: &'a [Expr]) -> Value {
        let (of, name) = match f {
            Expr::Member(of, name) => (&**of, name.as_str()),
            // `parseFloat`.
            _ => {
                let v = args.first().map_or(f64::NAN, |e| self.value(e).num());
                return Value::Num(v);
            }
        };
        let of_name = match of {
            Expr::Name(n) => n.as_str(),
            _ => "",
        };
        match (of_name, name) {
            ("mxUtils", "getValue") => {
                let key = args.get(1).map_or(Value::Null, |e| self.value(e));
                let said = match &key {
                    Value::Str(k) => (self.style)(k),
                    _ => None,
                };
                return match said {
                    Some(v) => Value::Str(v),
                    None => args.get(2).map_or(Value::Null, |e| self.value(e)),
                };
            }
            ("mxStencilRegistry", "getStencil") => {
                return match args.first().map(|e| self.value(e)) {
                    Some(Value::Str(n)) => {
                        let found = named(&n);
                        self.c.missed |= found.is_none() && !n.is_empty();
                        found.map_or(Value::Null, Value::Stencil)
                    }
                    _ => Value::Null,
                };
            }
            ("JSON", "parse") => {
                return match args.first().map(|e| self.value(e)) {
                    Some(Value::Str(s)) => serde_json::from_str(&s).map_or(Value::Null, json),
                    _ => Value::Null,
                };
            }
            _ => {}
        }
        let v: Vec<Value> = args.iter().map(|e| self.value(e)).collect();
        let n = |i: usize| v.get(i).map_or(f64::NAN, Value::num);
        if of_name == "Math" {
            let all = v.iter().map(Value::num);
            return Value::Num(match name {
                "min" => all.fold(f64::INFINITY, f64::min),
                "max" => all.fold(f64::NEG_INFINITY, f64::max),
                "sin" => n(0).sin(),
                "cos" => n(0).cos(),
                "tan" => n(0).tan(),
                "atan" => n(0).atan(),
                "atan2" => n(0).atan2(n(1)),
                "sqrt" => n(0).sqrt(),
                "abs" => n(0).abs(),
                "round" => (n(0) + 0.5).floor(),
                "floor" => n(0).floor(),
                _ => f64::NAN,
            });
        }
        if of_name == "c" {
            self.paint(name, &v);
            return Value::Null;
        }
        match (self.value(of), name) {
            (Value::List(all), "includes") => {
                Value::Bool(v.first().is_some_and(|v| all.iter().any(|a| a.same(v))))
            }
            (Value::Stencil(s), "drawShape") => {
                let r = Rect::from_origin_size((n(2), n(3)), (n(4), n(5)));
                if r.is_finite() {
                    s.draw(self.c, r);
                }
                Value::Null
            }
            _ => Value::Null,
        }
    }

    fn paint(&mut self, what: &str, v: &[Value]) {
        let n = |i: usize| v.get(i).map_or(0.0, Value::num);
        let p = |i: usize| Point::new(n(i), n(i + 1));
        let c = &mut *self.c;
        let drawn = matches!(
            what,
            "moveTo" | "lineTo" | "quadTo" | "curveTo" | "arcTo" | "rect" | "ellipse" | "roundrect"
        );
        if drawn && (0..v.len()).any(|i| !n(i).is_finite()) {
            return;
        }
        let rect = Rect::from_origin_size(p(0), (n(2), n(3)));
        match what {
            "begin" => c.begin(),
            "moveTo" => c.move_to(p(0)),
            "lineTo" => c.line_to(p(0)),
            "quadTo" => c.quad_to(p(0), p(2)),
            "curveTo" => c.curve_to(p(0), p(2), p(4)),
            "arcTo" => c.arc_to((n(0), n(1)), n(2), n(3) != 0.0, n(4) != 0.0, p(5)),
            "close" => c.close(),
            "rect" => c.rect(rect),
            "ellipse" => c.ellipse(rect),
            "fill" => c.paint(true, false),
            "stroke" => c.paint(false, true),
            "fillAndStroke" => c.paint(true, true),
            "setShadow" => c.shadow = v.first().is_some_and(Value::truth),
            "setFillColor" => {
                c.pen.fill = v.first().and_then(Value::colour);
                c.pen.gradient = None;
            }
            "setGradient" => {
                let way = match v.get(6) {
                    Some(Value::Str(s)) => s.clone(),
                    _ => "south".into(),
                };
                c.pen.fill = v.first().and_then(Value::colour);
                c.pen.gradient = v.get(1).and_then(Value::colour).map(|to| (to, way));
            }
            "setStrokeColor" => c.pen.stroke = v.first().and_then(Value::colour),
            "setStrokeWidth" => c.pen.width = n(0),
            "setAlpha" => c.pen.alpha = n(0).clamp(0.0, 1.0),
            "setFillAlpha" => c.pen.fill_alpha = n(0).clamp(0.0, 1.0),
            "setLineJoin" => {
                c.pen.join = match v.first() {
                    Some(Value::Str(s)) if s == "round" => Join::Round,
                    _ => Join::Miter,
                };
            }
            // `translate` is by the place of the shape, which the canvas knows; `end` does nothing.
            _ => {}
        }
    }
}

fn json(v: serde_json::Value) -> Value {
    match v {
        serde_json::Value::Number(n) => Value::Num(n.as_f64().unwrap_or(f64::NAN)),
        serde_json::Value::String(s) => Value::Str(s),
        serde_json::Value::Bool(b) => Value::Bool(b),
        serde_json::Value::Array(v) => Value::List(v.into_iter().map(json).collect()),
        _ => Value::Null,
    }
}
