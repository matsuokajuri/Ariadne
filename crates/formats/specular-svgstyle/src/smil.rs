//! `<animate>`, `<set>`, `<animateTransform>` and `<animateMotion>`.

use std::collections::HashMap;

use crate::geom::{Matrix, Op, Track, morph, transform};
use crate::tree::Tree;
use crate::value::{Unit, apart, mix, plus, short};

/// How far ahead the starts are worked out, in seconds, when they depend on each other in a
/// circle.
const HORIZON: f64 = 90.0;
/// Starts of one animation that are kept.
const MAX_SPANS: usize = 4000;
const MAX_ROUNDS: usize = 4000;

/// What starts or ends an animation.
#[derive(Clone, Debug, PartialEq)]
enum When {
    At(f64),
    /// With the start or the end of another one.
    With(usize, bool, f64),
    /// A click, a key: never here.
    Never,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Mode {
    Discrete,
    Linear,
    Paced,
    Spline,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Turn {
    No,
    Along,
    Against,
    By(f64),
}

#[derive(Clone, Debug, PartialEq)]
enum What {
    Value,
    /// `rotate`, `scale`, …
    Transform(String),
    Motion(Track, Turn),
}

#[derive(Debug)]
pub struct Smil {
    /// The element that changes.
    pub el: usize,
    /// The attribute or property.
    pub name: String,
    what: What,
    values: Vec<String>,
    /// Only `to`: from whatever it is.
    onward: bool,
    /// Only `by`: that much more.
    further: bool,
    times: Vec<f64>,
    splines: Vec<[f64; 4]>,
    mode: Mode,
    sum: bool,
    pile: bool,
    freeze: bool,
    dur: f64,
    active: f64,
    begins: Vec<When>,
    ends: Vec<When>,
    /// `Some(true)`: always, `Some(false)`: not while it runs, `None`: never.
    restart: Option<bool>,
    /// When it runs.
    pub spans: Vec<(f64, f64)>,
}

/// What an animation makes of an element at a moment.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Value(String),
    /// The `transform` attribute; added to it if so.
    Transform(Vec<Op>, bool),
    Motion(Matrix),
}

/// `1.5s`, `200ms`, `2min`, `01:30`.
fn clock(s: &str) -> Option<f64> {
    let s = s.trim();
    if s.contains(':') {
        let mut all = 0.0;
        for p in s.split(':') {
            all = all * 60.0 + p.trim().parse::<f64>().ok()?;
        }
        return Some(all);
    }
    let n = s.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(s.len());
    let v: f64 = s[..n].trim().parse().ok()?;
    Some(match &s[n..] {
        "ms" => v / 1000.0,
        "s" | "" => v,
        "min" => v * 60.0,
        "h" => v * 3600.0,
        _ => return None,
    })
}

/// A part of `begin` or `end`. `known`: animations by their id.
fn when(s: &str, known: &HashMap<&str, usize>, own: usize) -> Option<When> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let signed = |s: &str| {
        let s = s.trim();
        match s.strip_prefix('-') {
            Some(r) => clock(r).map(|v| -v),
            None => clock(s.strip_prefix('+').unwrap_or(s)),
        }
    };
    if s.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '+' | '-' | '.')) {
        return signed(s).map(When::At);
    }
    for (what, end) in [(".begin", false), (".end", true)] {
        if let Some((id, rest)) = s.rsplit_once(what) {
            let id = id.replace('\\', "");
            let after = if rest.trim().is_empty() {
                Some(0.0)
            } else {
                signed(rest)
            };
            let to = match id.as_str() {
                "prev" => own.checked_sub(1),
                id => known.get(id).copied(),
            };
            return Some(match (to, after) {
                (Some(i), Some(o)) => When::With(i, end, o),
                _ => When::Never,
            });
        }
    }
    Some(When::Never)
}

pub fn read(tree: &Tree) -> Vec<Smil> {
    const TAGS: [&str; 5] = [
        "animate",
        "set",
        "animateTransform",
        "animateMotion",
        "animateColor",
    ];
    let own = |i: &usize| {
        let e = &tree.els[*i];
        e.svg && TAGS.contains(&e.tag.as_str()) && !e.shared
    };
    let all: Vec<usize> = (0..tree.els.len()).filter(own).collect();
    let mut known = HashMap::new();
    for (n, &i) in all.iter().enumerate() {
        if let Some(id) = tree.els[i].attr("id") {
            known.entry(id).or_insert(n);
        }
    }
    let mut out: Vec<Smil> = Vec::new();
    // References are to places in `all`: one that can't be read keeps its place.
    for (n, &i) in all.iter().enumerate() {
        out.push(one(tree, i, n, &known).unwrap_or_else(idle));
    }
    settle(&mut out);
    out
}

/// An animation that does nothing.
fn idle() -> Smil {
    Smil {
        el: 0,
        name: String::new(),
        what: What::Value,
        values: Vec::new(),
        onward: false,
        further: false,
        times: Vec::new(),
        splines: Vec::new(),
        mode: Mode::Linear,
        sum: false,
        pile: false,
        freeze: false,
        dur: f64::INFINITY,
        active: 0.0,
        begins: Vec::new(),
        ends: Vec::new(),
        restart: None,
        spans: Vec::new(),
    }
}

fn one(tree: &Tree, i: usize, n: usize, known: &HashMap<&str, usize>) -> Option<Smil> {
    let e = &tree.els[i];
    let get = |k: &str| e.attr(k).map(str::trim);
    let el = match get("href") {
        Some(h) => tree.link(h)?,
        None => e.parent?,
    };
    let mut what = match e.tag.as_str() {
        "animateTransform" => What::Transform(get("type").unwrap_or("translate").to_owned()),
        "animateMotion" => What::Motion(Track::default(), Turn::No),
        _ => What::Value,
    };
    let name = match what {
        What::Value => get("attributeName")?,
        _ => get("attributeName").unwrap_or("transform"),
    };
    let name = name.rsplit(':').next()?.to_owned();
    let list = |s: &str| -> Vec<String> {
        let mut v: Vec<String> = s.split(';').map(|s| s.trim().to_owned()).collect();
        if v.last().is_some_and(String::is_empty) {
            v.pop();
        }
        v
    };
    let mut values = get("values").map(list).unwrap_or_default();
    let (from, to, by) = (get("from"), get("to"), get("by"));
    let (mut onward, mut further) = (false, false);
    if values.is_empty() {
        match (from, to, by) {
            (Some(a), Some(b), _) => values = vec![a.to_owned(), b.to_owned()],
            (Some(a), None, Some(b)) => {
                values = vec![
                    a.to_owned(),
                    plus(a, b, 1.0).unwrap_or_else(|| b.to_owned()),
                ];
            }
            (None, Some(b), _) => {
                values = vec![b.to_owned()];
                onward = e.tag != "set";
            }
            (None, None, Some(b)) => {
                values = vec![plus(b, b, -1.0)?, b.to_owned()];
                further = true;
            }
            _ => {}
        }
    }
    let mut mode = match get("calcMode") {
        _ if e.tag == "set" => Mode::Discrete,
        Some("discrete") => Mode::Discrete,
        Some("paced") => Mode::Paced,
        Some("spline") => Mode::Spline,
        None if matches!(what, What::Motion(..)) => Mode::Paced,
        _ => Mode::Linear,
    };
    let numbers =
        |s: &str| -> Vec<f64> { s.split(';').filter_map(|v| v.trim().parse().ok()).collect() };
    let mut times = get("keyTimes").map(numbers).unwrap_or_default();
    if let What::Motion(track, turn) = &mut what {
        let line = tree.els[i]
            .kids
            .iter()
            .find(|k| tree.els[**k].tag == "mpath");
        let line = line.and_then(|k| tree.link(tree.els[*k].attr("href")?));
        let d = match line {
            Some(p) => crate::outline_of(tree, p),
            None => get("path").map(str::to_owned),
        };
        let d = d.or_else(|| {
            let mut points = values.iter().map(|v| v.replace(',', " "));
            let first = match onward {
                true => "0 0".to_owned(),
                false => points.next()?,
            };
            Some(points.fold(format!("M{first}"), |s, p| format!("{s} L{p}")))
        })?;
        *track = Track::new(&d);
        *turn = match get("rotate") {
            None => Turn::No,
            Some("auto") => Turn::Along,
            Some("auto-reverse") => Turn::Against,
            Some(a) => a.parse().map_or(Turn::No, Turn::By),
        };
        onward = false;
        let ends = track.length();
        values = match get("keyPoints").map(numbers).filter(|p| !p.is_empty()) {
            Some(p) => {
                if mode == Mode::Paced {
                    mode = Mode::Linear;
                }
                p.into_iter().map(|p| short(p * ends)).collect()
            }
            // At a steady pace the whole line is one stretch.
            None if mode == Mode::Paced => vec!["0".to_owned(), short(ends)],
            None => track.stops.iter().copied().map(short).collect(),
        };
    }
    if values.is_empty() {
        return None;
    }
    if times.len() != values.len() || mode == Mode::Paced || onward {
        times.clear();
    }
    let splines = get("keySplines").map(|s| {
        let one = |s: &str| {
            let v: Vec<f64> = svgtypes::NumberListParser::from(s).flatten().collect();
            <[f64; 4]>::try_from(v).ok()
        };
        s.split(';').filter_map(one).collect::<Vec<_>>()
    });
    let splines = splines.unwrap_or_default();
    let dur = match get("dur") {
        None | Some("indefinite" | "media") => f64::INFINITY,
        Some(d) => clock(d).filter(|d| *d > 0.0)?,
    };
    let count = get("repeatCount").map(|c| match c {
        "indefinite" => f64::INFINITY,
        c => c.parse().unwrap_or(1.0),
    });
    let long = get("repeatDur").map(|c| match c {
        "indefinite" => f64::INFINITY,
        c => clock(c).unwrap_or(f64::INFINITY),
    });
    let mut active = match (count, long) {
        (None, None) => dur,
        (Some(c), None) => dur * c,
        (None, Some(l)) => l,
        (Some(c), Some(l)) => l.min(dur * c),
    };
    if let Some(m) = get("max").and_then(clock) {
        active = active.min(m);
    }
    if let Some(m) = get("min").and_then(clock) {
        active = active.max(m);
    }
    let moments = |k: &str| -> Vec<When> {
        let all = get(k).map(|s| s.split(';').filter_map(|s| when(s, known, n)).collect());
        all.unwrap_or_default()
    };
    let mut begins = moments("begin");
    if get("begin").is_none() {
        begins.push(When::At(0.0));
    }
    Some(Smil {
        el,
        name,
        what,
        values,
        onward,
        further,
        times,
        splines,
        mode,
        sum: get("additive") == Some("sum"),
        pile: get("accumulate") == Some("sum"),
        freeze: get("fill") == Some("freeze"),
        dur,
        active,
        begins,
        ends: moments("end"),
        restart: match get("restart") {
            Some("whenNotActive") => Some(false),
            Some("never") => None,
            _ => Some(true),
        },
        spans: Vec::new(),
    })
}

/// Works out when each one runs. Those that wait for others are done again until nothing
/// changes, or the horizon is reached.
fn settle(all: &mut [Smil]) {
    let bound = |s: &Smil| {
        let each = s.begins.iter().chain(&s.ends);
        each.filter(|w| matches!(w, When::With(..))).count() > 0
    };
    let (mut work, mut waits) = (Vec::new(), Vec::new());
    for (i, s) in all.iter().enumerate() {
        work.push(i);
        if bound(s) {
            waits.push(i);
        }
    }
    let mut steps = 0;
    for _ in 0..MAX_ROUNDS {
        let mut moved = false;
        for &i in &work {
            let spans = spans(all, i);
            steps += spans.len() + 1;
            if spans != all[i].spans {
                all[i].spans = spans;
                moved = true;
            }
        }
        if !moved || waits.is_empty() || steps > 4_000_000 {
            break;
        }
        work.clone_from(&waits);
    }
}

fn spans(all: &[Smil], i: usize) -> Vec<(f64, f64)> {
    let s = &all[i];
    let moments = |list: &[When]| {
        let mut out = Vec::new();
        for w in list {
            match w {
                When::At(t) => out.push(*t),
                When::With(k, end, by) => {
                    let of = all[*k].spans.iter();
                    out.extend(of.map(|s| if *end { s.1 } else { s.0 } + by));
                }
                When::Never => {}
            }
        }
        out.retain(|t| *t <= HORIZON);
        out.sort_by(f64::total_cmp);
        out.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
        out.truncate(MAX_SPANS);
        out
    };
    let (begins, ends) = (moments(&s.begins), moments(&s.ends));
    let open = s.ends.is_empty() || s.ends.contains(&When::Never);
    let mut out: Vec<(f64, f64)> = Vec::new();
    for b in begins {
        if let Some(last) = out.last_mut() {
            match s.restart {
                Some(true) => last.1 = last.1.min(b),
                Some(false) if last.1 > b + 1e-6 => continue,
                Some(false) => {}
                None => break,
            }
        }
        let mut end = b + s.active;
        match ends.iter().find(|e| **e > b) {
            Some(e) => end = end.min(*e),
            None if open || s.ends.iter().any(|w| matches!(w, When::With(..))) => {}
            None => continue,
        }
        out.push((b, end));
    }
    out
}

/// How far a change with this curve has come at `x`.
pub fn bezier(c: [f64; 4], x: f64) -> f64 {
    let at = |a: f64, b: f64, t: f64| {
        let u = 1.0 - t;
        3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
    };
    if x <= 0.0 || x >= 1.0 {
        return x.clamp(0.0, 1.0);
    }
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..40 {
        let mid = (lo + hi) / 2.0;
        if at(c[0], c[2], mid) < x {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    at(c[1], c[3], (lo + hi) / 2.0)
}

impl Smil {
    /// How long one round is if it goes on for ever, and since when.
    pub fn endless(&self) -> Option<(f64, f64)> {
        let last = self.spans.last()?;
        if last.1.is_infinite() && self.dur.is_finite() {
            return Some((last.0, self.dur));
        }
        // Started again and again by others, or by itself.
        let circle = self.begins.iter().any(|b| matches!(b, When::With(..)));
        let n = self.spans.len();
        if circle && n >= 3 && last.0 > HORIZON * 0.8 {
            return Some((self.spans[0].0, last.0 - self.spans[n - 2].0));
        }
        None
    }

    /// When it changes the last time, for those that end or stay.
    pub fn done(&self) -> f64 {
        let last = self.spans.last();
        last.map_or(0.0, |s| if s.1.is_finite() { s.1 } else { s.0 })
    }

    /// Since when it has been running, or been holding what it came to, at `t`; and what it
    /// does then. `under` is what the attribute is without it.
    pub fn at(&self, t: f64, under: &dyn Fn() -> String, unit: &Unit) -> Option<(f64, Effect)> {
        let (begin, end) = *self.spans.iter().rev().find(|s| s.0 <= t)?;
        let over = t >= end;
        if over && !self.freeze {
            return None;
        }
        let gone = if over { end - begin } else { t - begin };
        let (round, part) = match self.dur.is_finite() {
            false => (0.0, 0.0),
            true => {
                let n = gone / self.dur;
                match over && n > 0.0 && (n - n.round()).abs() < 1e-9 {
                    true => (n.round() - 1.0, 1.0),
                    false => (n.floor(), n.fract()),
                }
            }
        };
        let (a, b, u) = self.stretch(part);
        let (a, b) = (self.values.get(a)?, self.values.get(b)?);
        let effect = match &self.what {
            What::Motion(track, turn) => {
                let far = |s: &str| s.parse::<f64>().unwrap_or(0.0);
                let far = far(a) + (far(b) - far(a)) * u;
                let ((x, y), way) = track.at(far)?;
                let deg = match turn {
                    Turn::No => 0.0,
                    Turn::Along => way,
                    Turn::Against => way + 180.0,
                    Turn::By(a) => *a,
                };
                Effect::Motion(Matrix::shift(x, y).over(Matrix::turn(deg)))
            }
            What::Transform(kind) => {
                let mut v = mix(a, b, u)?;
                if self.onward {
                    // From nothing at all, as far as this goes.
                    let none = b.split([' ', ',']).filter(|w| !w.is_empty());
                    let none = none.enumerate().map(|(i, w)| match kind.as_str() {
                        "scale" => "1",
                        // The point it turns around stays.
                        "rotate" if i > 0 => w,
                        _ => "0",
                    });
                    let none = none.collect::<Vec<_>>().join(" ");
                    v = mix(&none, b, part).unwrap_or(v);
                }
                if self.pile && round > 0.0 {
                    v = plus(&v, self.values.last()?, round).unwrap_or(v);
                }
                let ops = transform(&format!("{kind}({v})"), unit, (1.0, 1.0))?;
                Effect::Transform(ops, self.sum || self.further)
            }
            What::Value => {
                let between = |a: &str, b: &str, t: f64| {
                    let line = matches!(self.name.as_str(), "d" | "path");
                    match line {
                        true => morph(a, b, t),
                        false => mix(a, b, t),
                    }
                    .unwrap_or_else(|| if t < 0.5 { a } else { b }.to_owned())
                };
                let mut v = match self.onward {
                    true => between(&under(), b, part),
                    false => between(a, b, u),
                };
                if self.pile && round > 0.0 && !self.onward {
                    v = plus(&v, self.values.last()?, round).unwrap_or(v);
                }
                if (self.sum || self.further) && !self.onward {
                    v = plus(&under(), &v, 1.0).unwrap_or(v);
                }
                Effect::Value(v)
            }
        };
        Some((begin, effect))
    }

    /// Which two values it is between, and how far from the first.
    fn stretch(&self, part: f64) -> (usize, usize, f64) {
        let n = self.values.len();
        if n == 1 {
            return (0, 0, 0.0);
        }
        if self.mode == Mode::Discrete {
            let i = match self.times.is_empty() {
                true => (part * n as f64) as usize,
                false => self.times.partition_point(|t| *t <= part).max(1) - 1,
            };
            let i = i.min(n - 1);
            return (i, i, 0.0);
        }
        let paced;
        let times = match (self.mode, self.times.is_empty()) {
            (Mode::Paced, _) => {
                let mut far = 0.0;
                let mut all = vec![0.0];
                for w in self.values.windows(2) {
                    far += apart(&w[0], &w[1]);
                    all.push(far);
                }
                if far <= 0.0 {
                    return (0, 0, 0.0);
                }
                paced = all.iter().map(|a| a / far).collect::<Vec<_>>();
                &paced
            }
            (_, true) => {
                paced = (0..n)
                    .map(|i| i as f64 / (n - 1) as f64)
                    .collect::<Vec<_>>();
                &paced
            }
            (_, false) => &self.times,
        };
        let i = times.partition_point(|t| *t <= part).clamp(1, n - 1) - 1;
        let (from, to) = (times[i], times[i + 1]);
        let mut u = match to > from {
            true => ((part - from) / (to - from)).clamp(0.0, 1.0),
            false => 1.0,
        };
        if self.mode == Mode::Spline
            && let Some(c) = self.splines.get(i)
        {
            u = bezier(*c, u);
        }
        (i, i + 1, u)
    }
}
