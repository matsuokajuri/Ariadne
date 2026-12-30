//! The expressions on properties: the straight part of JavaScript that After Effects users
//! write (assignments, conditions, loops, functions) and After Effects' own functions about
//! time, keys and loops, other layers, their effects, shapes and paths. One that asks for
//! anything else is not read at all, and the property keeps its own keys.

mod parse;
mod places;

use std::collections::HashMap;
use std::sync::{Arc, PoisonError};

use serde_json::Value;
use specular_drawpage::kurbo::{ParamCurve, ParamCurveArclen, ParamCurveDeriv};
use specular_drawpage::{Affine, Point};

use crate::prop::{Bez, PathProp};
use parse::{Code, Ex, Func, Stmt};
use places::{By, Home, Node, Raw, around, place};
pub(crate) use places::{Doc, Got};

/// Most steps one evaluation takes, with all it asks for on the way.
const STEPS: usize = 60_000;
/// Properties that ask for each other, and functions that call each other, this deep.
const DEEP: usize = 24;

/// What an expression can ask about: the file, and where in it the property is.
#[derive(Debug, Default, Clone)]
pub(crate) struct Around {
    pub frame_rate: f64,
    pub size: (f64, f64),
    pub duration: f64,
    pub doc: Arc<Doc>,
    /// The composition among the assets; none: the main one.
    pub asset: Option<usize>,
    /// The layer's place in it.
    pub layer: usize,
}

impl Around {
    fn home(&self) -> Option<Home<'_>> {
        let json = &self.doc.json;
        let comp = match self.asset {
            Some(n) => json.get("assets")?.get(n)?,
            None => json,
        };
        let layers = comp.get("layers")?;
        let layer = layers.get(self.layer)?;
        Some(Home { layers, layer })
    }
}

/// A property an expression stands on.
pub(crate) trait Motion {
    fn value(&self, t: f64) -> Vec<f64>;
    /// The times of its keys, frames.
    fn keys(&self) -> Vec<f64>;
    /// What it is when it is a path; its value is then the time itself.
    fn path(&self, _t: f64) -> Option<Bez> {
        None
    }
}

/// A path's keys, its value at each time the time itself.
pub(crate) struct Times<'a>(pub &'a PathProp);

impl Motion for Times<'_> {
    fn value(&self, t: f64) -> Vec<f64> {
        vec![t]
    }
    fn keys(&self) -> Vec<f64> {
        self.0.times()
    }
    fn path(&self, t: f64) -> Option<Bez> {
        Some(self.0.at(t))
    }
}

/// A read expression.
#[derive(Debug, Clone)]
pub(crate) struct Expr {
    code: Arc<Code>,
    around: Arc<Around>,
    /// Where the property lies in the file.
    own: usize,
}

#[derive(Debug, Clone)]
enum V<'a> {
    None,
    Num(f64),
    Bool(bool),
    Str(String),
    Arr(Vec<V<'a>>),
    /// A key, counted from 1, of another property or of its own.
    Key(Option<Node<'a>>, usize),
    Path(Arc<Bez>),
    Func(Arc<Func>),
    /// Something of the file.
    Node(Node<'a>),
    /// Something with members, or a function.
    Known(&'static str),
}

const KNOWN: &[&str] = &[
    "Math",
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
    "degreesToRadians",
    "radiansToDegrees",
    "timeToFrames",
    "framesToTime",
    "add",
    "sum",
    "mod",
    "eval",
    "createPath",
    "posterizeTime",
    "Number",
    "String",
    "parseFloat",
    "parseInt",
    "isNaN",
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

impl Expr {
    /// Reads `text`, the expression of the property `own`.
    pub fn parse(text: &str, around: &Arc<Around>, own: &Value) -> Option<Expr> {
        Some(Expr {
            code: Arc::new(Code::read(text)?),
            around: Arc::clone(around),
            own: place(own),
        })
    }

    /// The property's value at `t` frames.
    pub fn at(&self, m: &dyn Motion, t: f64) -> Option<Got> {
        let home = self.around.home();
        Run::new(m, t, &self.around, home, self.own).code(&self.code)
    }
}

struct Run<'a> {
    m: &'a dyn Motion,
    t: f64,
    around: &'a Around,
    home: Option<Home<'a>>,
    own: usize,
    /// The names of the expression itself, and of each function being called.
    vars: Vec<HashMap<String, V<'a>>>,
    steps: usize,
    deep: usize,
    last: V<'a>,
}

/// How a statement ended.
enum Flow<'a> {
    On,
    Break,
    Continue,
    Return(V<'a>),
}

fn of<'a>(v: &[f64]) -> V<'a> {
    match v {
        [one] => V::Num(*one),
        v => V::Arr(v.iter().map(|x| V::Num(*x)).collect()),
    }
}

fn num(v: &V<'_>) -> Option<f64> {
    match v {
        V::Num(n) => Some(*n),
        V::Bool(b) => Some(f64::from(u8::from(*b))),
        V::Arr(a) => num(a.first()?),
        V::Str(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn truth(v: &V<'_>) -> bool {
    match v {
        V::None => false,
        V::Num(n) => *n != 0.0 && !n.is_nan(),
        V::Bool(b) => *b,
        V::Str(s) => !s.is_empty(),
        _ => true,
    }
}

/// Number by number; a single one goes with every one of a list.
fn math<'a>(op: &str, a: &V<'a>, b: &V<'a>) -> Option<V<'a>> {
    let f = |x: f64, y: f64| match op {
        "+" => x + y,
        "-" => x - y,
        "*" => x * y,
        "/" => x / y,
        _ => x % y,
    };
    Some(match (a, b) {
        (V::Str(_), _) | (_, V::Str(_)) if op == "+" => V::Str(text(a)? + &text(b)?),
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

fn text(v: &V<'_>) -> Option<String> {
    Some(match v {
        V::Str(s) => s.clone(),
        V::Arr(a) => a.iter().map(text).collect::<Option<Vec<_>>>()?.join(","),
        V::Bool(b) => b.to_string(),
        v => num(v)?.to_string(),
    })
}

fn same(a: &V<'_>, b: &V<'_>) -> bool {
    match (a, b) {
        (V::Str(a), V::Str(b)) => a == b,
        (V::None, V::None) => true,
        (V::Node(a), V::Node(b)) => a == b,
        _ => matches!((num(a), num(b)), (Some(x), Some(y)) if x == y),
    }
}

/// How `v` asks for something of the file.
fn by<'s>(v: &'s V<'_>) -> Option<By<'s>> {
    Some(match v {
        V::Str(s) => By::Name(s),
        v => By::Number(num(v)?),
    })
}

/// The point as far along a path as `part` of its length, and which way it goes there.
fn along(b: &Bez, part: f64) -> Option<(Point, Point)> {
    let curves = b.curves();
    let long: Vec<f64> = curves.iter().map(|c| c.arclen(1e-4)).collect();
    let mut left = long.iter().sum::<f64>() * part.clamp(0.0, 1.0);
    for (i, (c, l)) in curves.iter().zip(&long).enumerate() {
        if left <= *l || i + 1 == curves.len() {
            let u = c.inv_arclen(left.min(*l), 1e-4);
            let near = (c.eval((u + 1e-4).min(1.0)) - c.eval((u - 1e-4).max(0.0))).normalize();
            let d = c.deriv().eval(u).to_vec2();
            let d = if d.hypot() > 1e-9 {
                d.normalize()
            } else {
                near
            };
            return Some((c.eval(u), d.to_point()));
        }
        left -= l;
    }
    let v = b.v.first()?;
    Some((Point::new(v[0], v[1]), Point::ZERO))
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

impl<'a> Run<'a> {
    fn new(
        m: &'a dyn Motion,
        t: f64,
        around: &'a Around,
        home: Option<Home<'a>>,
        own: usize,
    ) -> Run<'a> {
        Run {
            m,
            t,
            around,
            home,
            own,
            vars: vec![HashMap::new()],
            steps: STEPS,
            deep: 0,
            last: V::None,
        }
    }

    /// All of an expression: what the property is then.
    fn code(&mut self, code: &Code) -> Option<Got> {
        for (n, f) in &code.funcs {
            self.vars[0].insert(n.clone(), V::Func(Arc::clone(f)));
        }
        self.all(&code.body)?;
        let last = std::mem::replace(&mut self.last, V::None);
        let v = match self.vars[0].remove("$bm_rt") {
            None | Some(V::None) => last,
            Some(v) => v,
        };
        let v = self.plain(v)?;
        let mut own = self.m.value(self.t);
        match v {
            V::Path(b) => return Some(Got::Path((*b).clone())),
            V::Num(n) if n.is_finite() => {
                own.truncate(1);
                own.fill(n);
            }
            V::Bool(b) => {
                own.truncate(1);
                own.fill(f64::from(u8::from(b)));
            }
            V::Arr(a) => {
                for (i, x) in a.iter().enumerate() {
                    let n = num(x).filter(|n| n.is_finite())?;
                    match own.get_mut(i) {
                        Some(o) => *o = n,
                        None => own.push(n),
                    }
                }
            }
            _ => return None,
        }
        Some(Got::Numbers(own))
    }

    fn step(&mut self) -> Option<()> {
        self.steps = self.steps.checked_sub(1)?;
        Some(())
    }

    fn all(&mut self, body: &[Stmt]) -> Option<Flow<'a>> {
        for s in body {
            self.step()?;
            let flow = match s {
                Stmt::Do(e) => {
                    self.last = self.ex(e)?;
                    Flow::On
                }
                Stmt::Var(n, e) => {
                    let v = match e {
                        Some(e) => self.ex(e)?,
                        None => V::None,
                    };
                    let vars = self.vars.last_mut()?;
                    if e.is_some() || !vars.contains_key(n) {
                        vars.insert(n.clone(), v);
                    }
                    Flow::On
                }
                Stmt::If(c, yes, no) => {
                    let c = self.val(c)?;
                    self.all(if truth(&c) { yes } else { no })?
                }
                Stmt::While(c, body, step, first) => self.round_and_round(c, body, step, *first)?,
                Stmt::Try(body, or) => {
                    let scopes = self.vars.len();
                    match self.all(body) {
                        Some(f) => f,
                        // Out of steps is out of steps.
                        None if self.steps == 0 => return None,
                        None => {
                            self.vars.truncate(scopes);
                            self.all(or)?
                        }
                    }
                }
                Stmt::Return(e) => Flow::Return(match e {
                    Some(e) => self.ex(e)?,
                    None => V::None,
                }),
                Stmt::Break => Flow::Break,
                Stmt::Continue => Flow::Continue,
                Stmt::Throw => return None,
            };
            if !matches!(flow, Flow::On) {
                return Some(flow);
            }
        }
        Some(Flow::On)
    }

    fn round_and_round(
        &mut self,
        c: &Ex,
        body: &[Stmt],
        step: &Option<Ex>,
        mut first: bool,
    ) -> Option<Flow<'a>> {
        loop {
            if !std::mem::take(&mut first) && !truth(&self.val(c)?) {
                return Some(Flow::On);
            }
            match self.all(body)? {
                Flow::Break => return Some(Flow::On),
                Flow::Return(v) => return Some(Flow::Return(v)),
                Flow::On | Flow::Continue => {}
            }
            if let Some(s) = step {
                self.ex(s)?;
            }
        }
    }

    /// A property as its value now; anything else as it is.
    fn plain(&mut self, v: V<'a>) -> Option<V<'a>> {
        match v {
            V::Node(n @ Node::Prop(..)) => self.then(n, self.t),
            V::Arr(a) if a.iter().any(|v| matches!(v, V::Node(_))) => Some(V::Arr(
                a.into_iter()
                    .map(|v| self.plain(v))
                    .collect::<Option<_>>()?,
            )),
            v => Some(v),
        }
    }

    fn val(&mut self, e: &Ex) -> Option<V<'a>> {
        let v = self.ex(e)?;
        self.plain(v)
    }

    /// A property of the file at `t`, its own expression counted.
    fn got(&mut self, n: Node<'a>, t: f64) -> Option<Got> {
        let Node::Prop(home, v, path) = n else {
            return None;
        };
        if v.get("s").and_then(Value::as_bool) == Some(true) {
            let mut one = |k: &str| match self.got(Node::Prop(home, v.get(k)?, false), t)? {
                Got::Numbers(n) => n.first().copied(),
                Got::Path(_) => None,
            };
            return Some(Got::Numbers(vec![one("x")?, one("y")?]));
        }
        self.step()?;
        let told = self.around.doc.told(v, path);
        let last = |told: &places::Told| {
            let last = told.last.lock().unwrap_or_else(PoisonError::into_inner);
            (last.as_ref().filter(|l| l.0 == t.to_bits())).map(|l| l.1.clone())
        };
        if let Some(g) = last(&told) {
            return Some(g);
        }
        let own = match &told.raw {
            Raw::Numbers(p) => Got::Numbers(p.at(t)),
            Raw::Path(p) => Got::Path(p.at(t)),
        };
        let mut out = None;
        if let Some(code) = &told.code {
            if self.deep >= DEEP {
                return None;
            }
            let path = match &told.raw {
                Raw::Path(p) => Some(Times(p)),
                Raw::Numbers(_) => None,
            };
            let m: &dyn Motion = match (&told.raw, &path) {
                (Raw::Numbers(p), _) => p,
                (_, Some(p)) => p,
                _ => return None,
            };
            let mut run = Run::new(m, t, self.around, Some(home), place(v));
            (run.steps, run.deep) = (self.steps, self.deep + 1);
            out = run.code(code);
            self.steps = run.steps;
            if self.steps == 0 {
                return None;
            }
            if let (Some(Got::Numbers(n)), Raw::Path(p)) = (&out, &told.raw) {
                out = n.first().map(|t| Got::Path(p.at(*t)));
            }
        }
        let out = out.unwrap_or(own);
        let mut last = told.last.lock().unwrap_or_else(PoisonError::into_inner);
        *last = Some((t.to_bits(), out.clone()));
        Some(out)
    }

    fn then(&mut self, n: Node<'a>, t: f64) -> Option<V<'a>> {
        Some(match self.got(n, t)? {
            Got::Numbers(n) => of(&n),
            Got::Path(b) => V::Path(Arc::new(b)),
        })
    }

    /// The value of `who`, or of the property itself.
    fn value(&mut self, who: Option<Node<'a>>, t: f64) -> Option<Vec<f64>> {
        match who {
            None => Some(self.m.value(t)),
            Some(n) => match self.got(n, t)? {
                Got::Numbers(n) => Some(n),
                Got::Path(_) => None,
            },
        }
    }

    fn keys(&self, who: Option<Node<'a>>) -> Vec<f64> {
        match who {
            None => self.m.keys(),
            Some(Node::Prop(_, v, path)) => match &self.around.doc.told(v, path).raw {
                Raw::Numbers(p) => p.keys(),
                Raw::Path(p) => p.times(),
            },
            Some(_) => Vec::new(),
        }
    }

    fn ex(&mut self, e: &Ex) -> Option<V<'a>> {
        self.step()?;
        Some(match e {
            Ex::Num(n) => V::Num(*n),
            Ex::Str(s) => V::Str(s.clone()),
            Ex::Arr(a) => V::Arr(a.iter().map(|e| self.val(e)).collect::<Option<_>>()?),
            Ex::Func(f) => V::Func(Arc::clone(f)),
            Ex::Name(n) => self.name(n)?,
            Ex::Dot(o, n) => {
                let o = self.ex(o)?;
                self.member(&o, n)?
            }
            Ex::At(o, i) => {
                let (o, i) = (self.val(o)?, self.val(i)?);
                let i = num(&i)?;
                match o {
                    V::Arr(a) => a.get(i as usize)?.clone(),
                    V::Num(n) if i == 0.0 => V::Num(n),
                    V::Str(s) => V::Str(s.chars().nth(i as usize)?.to_string()),
                    _ => return None,
                }
            }
            Ex::Call(f, args) => self.called(f, args)?,
            Ex::One(s, e) => {
                let v = self.val(e)?;
                match *s {
                    "-" => math("*", &v, &V::Num(-1.0))?,
                    "!" => V::Bool(!truth(&v)),
                    _ => v,
                }
            }
            Ex::Two("&&", a, b) => {
                let a = self.val(a)?;
                if truth(&a) { self.ex(b)? } else { a }
            }
            Ex::Two("||", a, b) => {
                let a = self.val(a)?;
                if truth(&a) { a } else { self.ex(b)? }
            }
            Ex::Two(s, a, b) => {
                let (a, b) = (self.val(a)?, self.val(b)?);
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
                let c = self.val(c)?;
                self.ex(if truth(&c) { yes } else { no })?
            }
            Ex::Put(n, op, e) => {
                let mut v = self.ex(e)?;
                if !op.is_empty() {
                    let old = self.name(n)?;
                    let old = self.plain(old)?;
                    let new = self.plain(v)?;
                    v = math(op, &old, &new)?;
                }
                self.put(n, v.clone());
                v
            }
            Ex::PutAt(n, i, op, e) => {
                let i = num(&self.val(i)?).filter(|i| (0.0..10_000.0).contains(i))? as usize;
                let mut v = self.val(e)?;
                let all = self.name(n)?;
                let V::Arr(mut all) = self.plain(all)? else {
                    return None;
                };
                if !op.is_empty() {
                    v = math(op, all.get(i)?, &v)?;
                }
                if i >= all.len() {
                    all.resize_with(i + 1, || V::None);
                }
                all[i] = v.clone();
                self.steps = self.steps.checked_sub(all.len() / 16)?;
                self.put(n, V::Arr(all));
                v
            }
            Ex::Step(n, by, new) => {
                let old = self.name(n)?;
                let old = num(&self.plain(old)?)?;
                self.put(n, V::Num(old + by));
                V::Num(if *new { old + by } else { old })
            }
        })
    }

    /// Sets a name where it is known: in the function, or in the expression around it.
    fn put(&mut self, n: &str, v: V<'a>) {
        let here = self.vars.len() - 1;
        let at = if self.vars[here].contains_key(n) {
            here
        } else {
            0
        };
        self.vars[at].insert(n.to_owned(), v);
    }

    fn called(&mut self, f: &Ex, args: &[Ex]) -> Option<V<'a>> {
        let mut on = None;
        let f = match f {
            Ex::Dot(o, n) => {
                on = Some((self.ex(o)?, n));
                V::None
            }
            Ex::Name(n) => match self.known(n) {
                Some(v) => v,
                None if matches!(&**n, "thisLayer" | "parent" | "transform") => self.name(n)?,
                None => {
                    on = Some((V::Node(Node::Layer(self.home?)), n));
                    V::None
                }
            },
            f => self.ex(f)?,
        };
        let args: Vec<V> = args.iter().map(|e| self.val(e)).collect::<Option<_>>()?;
        if let Some((o, n)) = on {
            return self.method(o, n, &args);
        }
        match f {
            V::Known(f) => self.call(None, f, &args),
            V::Node(n) => Some(V::Node(n.child(by(args.first()?)?)?)),
            V::Func(f) => {
                if self.deep >= DEEP {
                    return None;
                }
                let mut own = HashMap::new();
                for (i, n) in f.takes.iter().enumerate() {
                    own.insert(n.clone(), args.get(i).cloned().unwrap_or(V::None));
                }
                self.deep += 1;
                self.vars.push(own);
                let out = self.all(&f.body);
                self.vars.pop();
                self.deep -= 1;
                Some(match out? {
                    Flow::Return(v) => v,
                    _ => V::None,
                })
            }
            _ => None,
        }
    }

    fn seconds(&self, frames: f64) -> V<'a> {
        V::Num(frames / self.around.frame_rate)
    }

    fn known(&self, n: &str) -> Option<V<'a>> {
        let own = self.vars.last().and_then(|v| v.get(n));
        if let Some(v) = own.or_else(|| self.vars[0].get(n)) {
            return Some(v.clone());
        }
        KNOWN.iter().find(|k| **k == n).map(|k| V::Known(k))
    }

    fn name(&mut self, n: &str) -> Option<V<'a>> {
        if let Some(v) = self.known(n) {
            return Some(v);
        }
        Some(match n {
            "time" => self.seconds(self.t),
            "value" => match self.m.path(self.t) {
                Some(b) => V::Path(Arc::new(b)),
                None => of(&self.m.value(self.t)),
            },
            "true" => V::Bool(true),
            "false" => V::Bool(false),
            "undefined" | "null" => V::None,
            "NaN" => V::Num(f64::NAN),
            "Infinity" => V::Num(f64::INFINITY),
            "numKeys" | "velocity" | "speed" => self.member(&V::Known("thisProperty"), n)?,
            "thisLayer" => V::Node(Node::Layer(self.home?)),
            "thisComp" => V::Node(Node::Comp(self.home?.layers)),
            n => self.member(&V::Node(Node::Layer(self.home?)), n)?,
        })
    }

    fn member(&mut self, o: &V<'a>, n: &str) -> Option<V<'a>> {
        let a = self.around;
        Some(match o {
            V::Arr(v) if n == "length" => V::Num(v.len() as f64),
            V::Str(s) if n == "length" => V::Num(s.chars().count() as f64),
            V::Key(who, k) => {
                let at = *self.keys(*who).get(k - 1)?;
                match n {
                    "index" => V::Num(*k as f64),
                    "time" => self.seconds(at),
                    "value" => of(&self.value(*who, at)?),
                    _ => return None,
                }
            }
            V::Known("Math") => match n {
                "PI" => V::Num(std::f64::consts::PI),
                "E" => V::Num(std::f64::consts::E),
                _ => return None,
            },
            V::Known("thisProperty") => match n {
                "propertyIndex" => {
                    let (v, _) = around(self.home?, self.own)?;
                    V::Num(v.get("ix")?.as_f64()?)
                }
                n => self.of_property(None, n)?,
            },
            V::Node(node) => {
                let json = node.json();
                let own = |k: &str| json.get(k).and_then(Value::as_f64);
                match (node, n) {
                    (Node::Comp(_), "frameDuration") => V::Num(1.0 / a.frame_rate),
                    (Node::Comp(_), "width") => V::Num(a.size.0),
                    (Node::Comp(_), "height") => V::Num(a.size.1),
                    (Node::Comp(_), "duration") => self.seconds(a.duration),
                    (Node::Comp(_), "displayStartTime") => V::Num(0.0),
                    (Node::Comp(v), "numLayers") => V::Num(v.as_array()?.len() as f64),
                    (Node::Comp(_), _) => return None,
                    (Node::Prop(..), "propertyIndex") => V::Num(own("ix")?),
                    (Node::Prop(..), n) => self.of_property(Some(*node), n)?,
                    (_, "name" | "_name") => V::Str(json.get("nm")?.as_str()?.to_owned()),
                    (_, "matchName") => V::Str(json.get("mn")?.as_str()?.to_owned()),
                    (Node::Layer(_), "index") => V::Num(own("ind")?),
                    (Node::Layer(_), "inPoint") => self.seconds(own("ip")?),
                    (Node::Layer(_), "outPoint") => self.seconds(own("op")?),
                    (Node::Layer(_), "startTime") => self.seconds(own("st")?),
                    (Node::Layer(_), "active") => {
                        let (from, to) = (own("ip")?, own("op")?);
                        V::Bool(from <= self.t && self.t < to)
                    }
                    (Node::Layer(_), "enabled") => V::Bool(json.get("hd").is_none()),
                    (Node::Layer(h), "hasParent") => V::Bool(Node::parent(*h).is_some()),
                    (Node::Layer(h), "parent") => V::Node(Node::parent(*h)?),
                    (Node::Layer(_), "width") => V::Num(own("w").or(own("sw"))?),
                    (Node::Layer(_), "height") => V::Num(own("h").or(own("sh"))?),
                    (Node::Shapes(_, v), "numProperties") => V::Num(v.as_array()?.len() as f64),
                    (_, "propertyIndex") => V::Num(own("ix")?),
                    (_, n) => V::Node(node.named(n)?),
                }
            }
            _ => return None,
        })
    }

    /// What every property has.
    fn of_property(&mut self, who: Option<Node<'a>>, n: &str) -> Option<V<'a>> {
        Some(match n {
            "numKeys" => V::Num(self.keys(who).len() as f64),
            "velocity" => self.velocity(who, self.t)?,
            "speed" => self.speed(who, self.t)?,
            "value" => match who {
                Some(n) => self.then(n, self.t)?,
                None => self.name("value")?,
            },
            "length" => {
                let V::Arr(v) = self.of_property(who, "value")? else {
                    return None;
                };
                V::Num(v.len() as f64)
            }
            _ => return None,
        })
    }

    /// `o.n(args)`.
    fn method(&mut self, o: V<'a>, n: &str, args: &[V<'a>]) -> Option<V<'a>> {
        let at = |i: usize| args.get(i).and_then(num);
        let shape = |o: V<'a>, run: &mut Self| -> Option<Arc<Bez>> {
            match o {
                V::Known("thisProperty") => run.m.path(run.t).map(Arc::new),
                o => match run.plain(o)? {
                    V::Path(b) => Some(b),
                    _ => None,
                },
            }
        };
        let pairs = |v: &[[f64; 2]]| V::Arr(v.iter().map(|p| of(p)).collect());
        Some(match (&o, n) {
            (V::Known("Math"), n) => {
                let f = KNOWN.iter().find(|k| **k == n)?;
                self.call(None, f, args)?
            }
            (V::Known("thisProperty"), "propertyGroup") => {
                let (_, up) = around(self.home?, self.own)?;
                let n = at(0).unwrap_or(1.0) as usize;
                V::Node(*up.get(n.checked_sub(1)?)?)
            }
            (V::Node(Node::Comp(layers)), "layer") => {
                V::Node(Node::layer(layers, by(args.first()?)?)?)
            }
            (V::Node(Node::Layer(h)), "effect") => V::Node(Node::effect(*h, by(args.first()?)?)?),
            (V::Node(Node::Layer(h)), "mask") => V::Node(Node::mask(*h, by(args.first()?)?)?),
            (V::Node(n), "content") => V::Node(n.content(by(args.first()?)?)?),
            (
                V::Node(Node::Layer(h)),
                "toComp" | "toWorld" | "fromComp" | "fromWorld" | "toCompVec" | "fromCompVec",
            ) => {
                let V::Arr(mut p) = args.first()?.clone() else {
                    return None;
                };
                let t = at(1).map_or(self.t, |s| s * self.around.frame_rate);
                let mut m = self.space(*h, t)?;
                if n.starts_with("from") {
                    if m.determinant().abs() < 1e-12 {
                        return None;
                    }
                    m = m.inverse();
                }
                let from = Point::new(num(p.first()?)?, num(p.get(1)?)?);
                let mut to = m * from;
                if n.ends_with("Vec") {
                    to -= (m * Point::ZERO).to_vec2();
                }
                (p[0], p[1]) = (V::Num(to.x), V::Num(to.y));
                V::Arr(p)
            }
            (V::Known("thisProperty") | V::Node(Node::Prop(..)) | V::Path(_), "points") => {
                pairs(&shape(o, self)?.v)
            }
            (V::Known("thisProperty") | V::Node(Node::Prop(..)) | V::Path(_), "inTangents") => {
                pairs(&shape(o, self)?.i)
            }
            (V::Known("thisProperty") | V::Node(Node::Prop(..)) | V::Path(_), "outTangents") => {
                pairs(&shape(o, self)?.o)
            }
            (V::Known("thisProperty") | V::Node(Node::Prop(..)) | V::Path(_), "isClosed") => {
                V::Bool(shape(o, self)?.closed)
            }
            (_, "pointOnPath" | "tangentOnPath" | "normalOnPath") => {
                let b = shape(o, self)?;
                self.steps = self.steps.checked_sub(b.v.len())?;
                let (p, d) = along(&b, at(0)?)?;
                match n {
                    "pointOnPath" => of(&[p.x, p.y]),
                    "tangentOnPath" => of(&[d.x, d.y]),
                    _ => of(&[-d.y, d.x]),
                }
            }
            (V::Known("thisProperty"), n) => {
                let f = KNOWN.iter().find(|k| **k == n)?;
                self.call(None, f, args)?
            }
            (V::Node(p @ Node::Prop(..)), n) => {
                let f = KNOWN.iter().find(|k| **k == n)?;
                self.call(Some(*p), f, args)?
            }
            (V::Node(node), n) => {
                let V::Node(node) = self.member(&V::Node(*node), n)? else {
                    return None;
                };
                V::Node(node.child(by(args.first()?)?)?)
            }
            (V::Str(s), n) => words(s, n, args)?,
            (V::Num(n), "toFixed") => V::Str(format!("{n:.*}", at(0).unwrap_or(0.0) as usize % 21)),
            (v @ V::Num(_), "toString") => V::Str(text(v)?),
            (V::Arr(a), "join") => {
                let with = args.first().map_or(Some(",".into()), text)?;
                let all: Vec<String> = a.iter().map(text).collect::<Option<_>>()?;
                V::Str(all.join(&with))
            }
            (V::Arr(a), "slice") => {
                let (from, to) = part(a.len(), at(0), at(1));
                V::Arr(a[from..to].to_vec())
            }
            (V::Arr(a), "concat") => {
                let more = args.iter().flat_map(|v| match v {
                    V::Arr(a) => a.clone(),
                    v => vec![v.clone()],
                });
                V::Arr(a.iter().cloned().chain(more).collect())
            }
            (V::Arr(a), "indexOf") => {
                let v = args.first()?;
                let i = a.iter().position(|x| same(x, v));
                V::Num(i.map_or(-1.0, |i| i as f64))
            }
            _ => return None,
        })
    }

    /// From a layer's own coordinates to those of its composition.
    fn space(&mut self, home: Home<'a>, t: f64) -> Option<Affine> {
        let mut m = Affine::IDENTITY;
        let mut next = Some(home);
        for _ in 0..64 {
            let Some(h) = next else {
                break;
            };
            let mut part = |n: &str, d: f64| match Node::Layer(h).named(n) {
                Some(p) => self.value(Some(p), t),
                None => Some(vec![d, d]),
            };
            let two = |v: Vec<f64>| Some((*v.first()?, v.get(1).copied().unwrap_or(0.0)));
            let (a, p, s) = (
                two(part("anchorPoint", 0.0)?)?,
                two(part("position", 0.0)?)?,
                two(part("scale", 100.0)?)?,
            );
            let mut one = |n: &str| Some(part(n, 0.0)?.first().copied().unwrap_or(0.0));
            let own = Affine::translate(p)
                * Affine::rotate(one("rotation")?.to_radians())
                * crate::render::slant(one("skew")?, one("skewAxis")?)
                * Affine::scale_non_uniform(s.0 / 100.0, s.1 / 100.0)
                * Affine::translate((-a.0, -a.1));
            m = own * m;
            next = match Node::parent(h) {
                Some(Node::Layer(p)) => Some(p),
                _ => None,
            };
        }
        Some(m)
    }

    fn velocity(&mut self, who: Option<Node<'a>>, t: f64) -> Option<V<'a>> {
        let (a, b) = (self.value(who, t - 0.01)?, self.value(who, t + 0.01)?);
        let k = self.around.frame_rate / 0.02;
        let all: Vec<f64> = a.iter().zip(&b).map(|(a, b)| (b - a) * k).collect();
        Some(of(&all))
    }

    fn speed(&mut self, who: Option<Node<'a>>, t: f64) -> Option<V<'a>> {
        Some(V::Num(match self.velocity(who, t)? {
            V::Arr(a) => a.iter().filter_map(num).map(|x| x * x).sum::<f64>().sqrt(),
            v => num(&v).unwrap_or(0.0).abs(),
        }))
    }

    /// One of the functions known here; `who`: called on another property.
    fn call(&mut self, who: Option<Node<'a>>, f: &str, args: &[V<'a>]) -> Option<V<'a>> {
        let n = |i: usize| args.get(i).and_then(num);
        let fr = self.around.frame_rate;
        let single = |g: fn(f64) -> f64| n(0).map(|x| V::Num(g(x)));
        Some(match f {
            "$bm_sum" | "add" | "sum" => math("+", args.first()?, args.get(1)?)?,
            "$bm_sub" | "sub" => math("-", args.first()?, args.get(1)?)?,
            "$bm_mul" | "mul" => math("*", args.first()?, args.get(1)?)?,
            "$bm_div" | "div" => math("/", args.first()?, args.get(1)?)?,
            "$bm_mod" | "mod" => math("%", args.first()?, args.get(1)?)?,
            "eval" => {
                let V::Str(s) = args.first()? else {
                    return args.first().cloned();
                };
                self.steps = self.steps.checked_sub(s.len())?;
                if self.deep >= DEEP {
                    return None;
                }
                let code = Code::read(s)?;
                self.deep += 1;
                let last = std::mem::replace(&mut self.last, V::None);
                let out = self.all(&code.body);
                self.deep -= 1;
                out?;
                std::mem::replace(&mut self.last, last)
            }
            "posterizeTime" => V::None,
            "Number" | "parseFloat" => V::Num(n(0).unwrap_or(f64::NAN)),
            "parseInt" => V::Num(n(0).map_or(f64::NAN, f64::trunc)),
            "isNaN" => V::Bool(n(0).is_none_or(f64::is_nan)),
            "String" => V::Str(text(args.first()?)?),
            "createPath" => {
                let two = |i: usize| -> Option<Vec<[f64; 2]>> {
                    let Some(V::Arr(a)) = args.get(i) else {
                        return Some(Vec::new());
                    };
                    a.iter()
                        .map(|p| match p {
                            V::Arr(p) => Some([num(p.first()?)?, num(p.get(1)?)?]),
                            _ => None,
                        })
                        .collect()
                };
                let (v, mut i, mut o) = (two(0)?, two(1)?, two(2)?);
                i.resize(v.len(), [0.0; 2]);
                o.resize(v.len(), [0.0; 2]);
                let closed = args.get(3).is_none_or(truth);
                V::Path(Arc::new(Bez { closed, v, i, o }))
            }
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
                let l = num(&self.call(None, "length", args)?)?;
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
                let index = self.home.and_then(|h| h.layer.get("ind")?.as_i64());
                let row = index.unwrap_or(0) * 31;
                let mut v = self.value(who, self.t)?;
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
                if k == 0 || k > self.keys(who).len() {
                    return None;
                }
                V::Key(who, k)
            }
            "nearestKey" => {
                let at = n(0)? * fr;
                let keys = self.keys(who);
                let near = keys
                    .iter()
                    .enumerate()
                    .min_by(|a, b| (a.1 - at).abs().total_cmp(&(b.1 - at).abs()))?;
                V::Key(who, near.0 + 1)
            }
            "valueAtTime" => match (who, self.m.path(n(0)? * fr)) {
                (Some(p), _) => self.then(p, n(0)? * fr)?,
                (None, Some(b)) => V::Path(Arc::new(b)),
                (None, None) => of(&self.m.value(n(0)? * fr)),
            },
            "velocityAtTime" => self.velocity(who, n(0)? * fr)?,
            "speedAtTime" => self.speed(who, n(0)? * fr)?,
            "loopOut" | "loopIn" | "loopOutDuration" | "loopInDuration" => {
                self.round(who, f, args)?
            }
            _ => return None,
        })
    }

    /// The keys over and over, before the first or after the last.
    fn round(&mut self, who: Option<Node<'a>>, f: &str, args: &[V<'a>]) -> Option<V<'a>> {
        let kind = match args.first() {
            Some(V::Str(s)) => s.to_ascii_lowercase(),
            None | Some(V::None) => "cycle".into(),
            _ => return None,
        };
        let some = args.get(1).and_then(num).unwrap_or(0.0).max(0.0);
        let keys = self.keys(who);
        let out = f.starts_with("loopOut");
        let t = self.t;
        let (Some(&first), Some(&last)) = (keys.first(), keys.last()) else {
            return Some(of(&self.value(who, t)?));
        };
        if keys.len() < 2 || out && t <= last || !out && t >= first {
            return Some(of(&self.value(who, t)?));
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
            return Some(of(&self.value(who, t)?));
        }
        if kind == "continue" {
            let end = if out { last } else { first };
            let near = if out { end - 0.01 } else { end + 0.01 };
            let (v, w) = (self.value(who, end)?, self.value(who, near)?);
            let k = (t - end) / (end - near);
            let on: Vec<f64> = v.iter().zip(&w).map(|(v, w)| v + (v - w) * k).collect();
            return Some(of(&on));
        }
        let turns = ((t - a) / long).floor();
        let into = (t - a) - turns * long;
        Some(of(&match kind.as_str() {
            "pingpong" if turns.rem_euclid(2.0) >= 1.0 => self.value(who, b - into)?,
            "offset" => {
                let (from, to) = (self.value(who, a)?, self.value(who, b)?);
                let mut v = self.value(who, a + into)?;
                for (i, x) in v.iter_mut().enumerate() {
                    *x += (to.get(i)? - from.get(i)?) * turns;
                }
                v
            }
            _ => self.value(who, a + into)?,
        }))
    }
}

/// From where to where a slice goes; numbers below nothing count from the end.
fn part(all: usize, from: Option<f64>, to: Option<f64>) -> (usize, usize) {
    let at = |v: f64| match v < 0.0 {
        true => (all as f64 + v).max(0.0) as usize,
        false => (v as usize).min(all),
    };
    let (from, to) = (from.map_or(0, at), to.map_or(all, at));
    (from.min(to), to)
}

/// What text can do.
fn words<'a>(s: &str, n: &str, args: &[V<'a>]) -> Option<V<'a>> {
    let at = |i: usize| args.get(i).and_then(num);
    let all: Vec<char> = s.chars().collect();
    let cut = |(from, to): (usize, usize)| V::Str(all[from..to].iter().collect());
    Some(match n {
        "split" => {
            let with = text(args.first()?)?;
            let one = |s: &str| V::Str(s.to_owned());
            V::Arr(match with.is_empty() {
                true => all.iter().map(|c| V::Str(c.to_string())).collect(),
                false => s.split(&*with).map(one).collect(),
            })
        }
        "slice" => cut(part(all.len(), at(0), at(1))),
        "substring" => {
            let (a, b) = (at(0)?.max(0.0), at(1).map(|v| v.max(0.0)));
            let b = b.unwrap_or(all.len() as f64);
            cut(part(all.len(), Some(a.min(b)), Some(a.max(b))))
        }
        "substr" => {
            let (from, _) = part(all.len(), at(0), None);
            let long = at(1).map_or(all.len(), |v| v.max(0.0) as usize);
            cut((from, from.saturating_add(long).min(all.len())))
        }
        "charAt" => V::Str(all.get(at(0)? as usize)?.to_string()),
        "indexOf" => {
            let i = s.find(&*text(args.first()?)?);
            V::Num(i.map_or(-1.0, |i| s[..i].chars().count() as f64))
        }
        "replace" => V::Str(s.replacen(&*text(args.first()?)?, &text(args.get(1)?)?, 1)),
        "toUpperCase" => V::Str(s.to_uppercase()),
        "toLowerCase" => V::Str(s.to_lowercase()),
        "trim" => V::Str(s.trim().to_owned()),
        "toString" => V::Str(s.to_owned()),
        _ => return None,
    })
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
        let json = r#"{"layers":[{"nm":"one","ind":1,"ip":0,"op":100,"parent":2,
            "ks":{"p":{"k":[10,20]},"r":{"k":90},"a":{"k":[1,0]}},
            "ef":[{"nm":"Slider","mn":"ADBE Slider Control","ix":1,
                "ef":[{"nm":"Slider","mn":"ADBE Slider Control-0001","ix":1,"v":{"k":7}}]}],
            "shapes":[{"ty":"gr","nm":"Group","ix":1,"it":[
                {"ty":"rc","nm":"Box","ix":1,"s":{"k":[8,6],"ix":2},"p":{"k":[0,0],"ix":3},
                    "r":{"k":0,"ix":4,"x":"thisProperty.propertyGroup(1)(2)[0] / 4"}},
                {"ty":"sh","nm":"Way","ix":2,"ks":{"k":
                    {"c":false,"v":[[0,0],[10,0],[10,10]],"i":[[0,0],[0,0],[0,0]],
                    "o":[[0,0],[0,0],[0,0]]}}},
                {"ty":"tr","a":{"k":[0,0],"ix":1},"s":{"k":[50,100],"ix":3}}]}]},
            {"nm":"two","ind":2,"ks":{"p":{"s":true,"x":{"k":100},"y":{"k":0,"x":"time * 5"}},
                "s":{"k":[200,200]}}},
            {"nm":"loop","ind":3,"ks":{"r":{"k":3,"x":"thisComp.layer('loop').rotation + 1"}}}]}"#;
        let json = serde_json::from_str(json).unwrap();
        Arc::new(Around {
            frame_rate: 10.0,
            doc: Arc::new(Doc::new(json)),
            ..Around::default()
        })
    }

    fn all(text: &str, t: f64) -> Option<Vec<f64>> {
        let e = Expr::parse(text, &around(), &Value::Null)?;
        match e.at(&Ramp, t)? {
            Got::Numbers(n) => Some(n),
            Got::Path(_) => None,
        }
    }

    fn at(text: &str, t: f64) -> Option<f64> {
        all(text, t).map(|v| v[0])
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
        assert!(at("switch (1) { }", 0.0).is_none());
        assert!(at("thisComp.layer('three').rotation", 0.0).is_none());
        assert!(at("while (true) { a = 1 }", 0.0).is_none());
        assert!(at(&"(".repeat(5000), 0.0).is_none());
        assert!(at("'abc", 0.0).is_none());
    }

    #[test]
    fn functions_and_failures() {
        assert_eq!(
            at("function f(a, b) { return a - b } f(5, 2)", 0.0),
            Some(3.0)
        );
        let late = "var $bm_rt; var x = 1; $bm_rt = f(); \
            function f() { var x = 2; while (true) { x++; if (x > 5) break; } return x; }";
        assert_eq!(at(late, 0.0), Some(6.0));
        assert_eq!(
            at("try { nothing.at.all; } catch (e) { $bm_rt = 4 }", 0.0),
            Some(4.0)
        );
        assert_eq!(at("var a = [1, 2]; a[1] += 5; a[1]", 0.0), Some(7.0));
        assert_eq!(at("function f() { return f() } f()", 0.0), None);
        assert_eq!(at("while (true) { }", 0.0), None);
        assert_eq!(at("var i = 0; do { i++ } while (i < 3); i", 0.0), Some(3.0));
        assert_eq!(at("'a::b'.split('::')[1] == 'b' ? 1 : 0", 0.0), Some(1.0));
    }

    /// Other layers, what they hold, and where they are.
    #[test]
    fn the_rest_of_the_file() {
        assert_eq!(at("thisComp.layer('two').position[1]", 10.0), Some(5.0));
        assert_eq!(at("parent(6)('Position')[0]", 0.0), Some(100.0));
        assert_eq!(
            at("effect(1)(1) + effect('Slider')(1).value", 0.0),
            Some(14.0)
        );
        let box_ = "content('Group').content('Box')";
        assert_eq!(at(&format!("{box_}.size[0]"), 0.0), Some(8.0));
        assert_eq!(at(&format!("{box_}(2)[1] - 6"), 0.0), Some(0.0));
        // Its roundness asks its own shape for the size.
        assert_eq!(at(&format!("{box_}.roundness"), 0.0), Some(2.0));
        assert_eq!(at("thisLayer(2)('Group')(3)('Scale')[0]", 0.0), Some(50.0));
        assert_eq!(
            at("thisLayer(2)('Group')(2)(2)._name == 'Way'", 0.0),
            Some(1.0)
        );
        // A quarter turn at (10, 20) round (1, 0), in one twice as large at (100, 0).
        let to = |s: &str| all(&format!("{s}([3, 0])"), 0.0).unwrap();
        let there = to("toComp");
        assert!((there[0] - 120.0).abs() < 1e-9 && (there[1] - 44.0).abs() < 1e-9);
        let back = all("fromComp([120, 44, 0])", 0.0).unwrap();
        assert!((back[0] - 3.0).abs() < 1e-9 && back[1].abs() < 1e-9);
        let way = "content('Group').content('Way').path";
        let half = at(&format!("{way}.pointOnPath(0.75)[1]"), 0.0).unwrap();
        assert!((half - 5.0).abs() < 1e-2, "{half}");
        assert_eq!(at(&format!("{way}.points()[1][0]"), 0.0), Some(10.0));
        // One that asks for itself gets its own keys at some depth.
        assert!(at("thisComp.layer('loop').rotation", 0.0).is_some());
        let up = "var s = 1, c = 'thisLayer'; \
            while (eval([c][0]).hasParent) { c += '.parent'; s *= eval(c).scale[0] / 100; } s";
        assert_eq!(at(up, 0.0), Some(2.0));
    }

    #[test]
    fn paths_of_others() {
        let around = around();
        let own = &around.doc.json["layers"][0]["shapes"][0]["it"][1]["ks"];
        let own = PathProp::parse(Some(own));
        let of = |s: &str| {
            let e = Expr::parse(s, &around, &Value::Null)?;
            match e.at(&Times(&own), 3.0)? {
                Got::Path(b) => Some(b),
                Got::Numbers(_) => None,
            }
        };
        let way = "$bm_rt = content('Group').content('Way').path;";
        assert_eq!(of(way), Some(own.at(0.0)));
        assert_eq!(of("value"), Some(own.at(0.0)));
        let made = of("createPath([[1, 2], [3, 4]], [], [], false)").unwrap();
        assert_eq!((made.v.len(), made.closed), (2, false));
    }
}
