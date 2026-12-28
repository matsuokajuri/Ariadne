//! Which declarations an element gets, and what they come to: custom properties put in,
//! shorthands taken apart.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use crate::css::{Decl, Key, Sheet, declarations, split, words};
use crate::tree::Tree;
use crate::value::{Rgba, Unit, color, length};

/// A value with everything put into its `var()`s may get this long.
const MAX_VALUE: usize = 1 << 16;
const MAX_NEST: usize = 24;

/// Custom properties: an element's own and those of the elements around it.
#[derive(Debug, Default)]
pub struct Vars {
    own: HashMap<String, String>,
    up: Option<Arc<Vars>>,
}

impl Vars {
    fn get(&self, name: &str) -> Option<&str> {
        let mut at = Some(self);
        while let Some(v) = at {
            if let Some(found) = v.own.get(name) {
                return Some(found);
            }
            at = v.up.as_deref();
        }
        None
    }
}

/// Everything about one element that others or its drawing need.
#[derive(Clone, Debug)]
pub struct Face {
    /// Value, and whether it is `!important`.
    pub props: BTreeMap<String, (String, bool)>,
    pub vars: Arc<Vars>,
    /// The font size.
    pub em: f64,
    pub color: Rgba,
}

/// Rules by what their last part asks for.
pub struct Index<'a> {
    sheet: &'a Sheet,
    ids: HashMap<&'a str, Vec<usize>>,
    classes: HashMap<&'a str, Vec<usize>>,
    types: HashMap<&'a str, Vec<usize>>,
    any: Vec<usize>,
}

impl<'a> Index<'a> {
    pub fn new(sheet: &'a Sheet) -> Index<'a> {
        let mut x = Index {
            sheet,
            ids: HashMap::new(),
            classes: HashMap::new(),
            types: HashMap::new(),
            any: Vec::new(),
        };
        for (n, r) in sheet.rules.iter().enumerate() {
            match r.selector.key() {
                Key::Id(s) => x.ids.entry(s).or_default().push(n),
                Key::Class(s) => x.classes.entry(s).or_default().push(n),
                Key::Type(s) => x.types.entry(s).or_default().push(n),
                Key::Any => x.any.push(n),
            }
        }
        x
    }

    /// The declarations for an element, the weightiest last.
    pub fn of(&self, tree: &Tree, i: usize) -> Vec<Decl> {
        let el = &tree.els[i];
        let mut hits = Vec::new();
        let mut look = |list: Option<&Vec<usize>>| {
            for &n in list.into_iter().flatten() {
                if self.sheet.rules[n].selector.matches(tree, i) {
                    hits.push(n);
                }
            }
        };
        look(Some(&self.any));
        look(self.types.get(el.tag.as_str()));
        look(el.attr("id").and_then(|s| self.ids.get(s)));
        for c in el
            .attr("class")
            .unwrap_or_default()
            .split_ascii_whitespace()
        {
            look(self.classes.get(c));
        }
        hits.sort_unstable();
        hits.dedup();
        let own = el.attr("style").map(declarations).unwrap_or_default();
        // Importance, the `style` attribute, layer, weight, order.
        let mut all = Vec::new();
        for n in hits {
            let r = &self.sheet.rules[n];
            for d in r.decls.iter() {
                let layer = if d.important { !r.layer } else { r.layer };
                all.push(((d.important, false, layer, r.specificity, n), d));
            }
        }
        for d in &own {
            all.push(((d.important, true, 0, [0; 3], usize::MAX), d));
        }
        all.sort_by_key(|a| a.0);
        all.into_iter().map(|(_, d)| d.clone()).collect()
    }
}

/// `s` with the values of its `var()`s, or nothing if one has none.
fn filled(s: &str, find: &mut dyn FnMut(&str) -> Option<String>, nest: usize) -> Option<String> {
    let mut out = String::new();
    let mut rest = s;
    loop {
        let Some(at) = rest.find("var(").filter(|_| nest < MAX_NEST) else {
            out.push_str(rest);
            return (out.len() <= MAX_VALUE && nest < MAX_NEST).then_some(out);
        };
        // `--my-var(` isn't one; nor is that a value.
        out.push_str(&rest[..at]);
        let inside = &rest[at + 4..];
        let mut depth = 1;
        let end = inside.find(|c| {
            depth += i32::from(c == '(') - i32::from(c == ')');
            depth == 0
        })?;
        let args = &inside[..end];
        rest = &inside[end + 1..];
        let (name, other) = match args.split_once(',') {
            Some((n, o)) => (n.trim(), Some(o.trim())),
            None => (args.trim(), None),
        };
        match find(name) {
            Some(v) => out.push_str(&v),
            None => out.push_str(&filled(other?, find, nest + 1)?),
        }
        if out.len() > MAX_VALUE {
            return None;
        }
    }
}

/// An element's custom properties, with those they refer to put in.
fn vars(decls: &[Decl], up: &Arc<Vars>) -> Arc<Vars> {
    let mut raw: HashMap<&str, &str> = HashMap::new();
    for d in decls.iter().filter(|d| d.name.starts_with("--")) {
        raw.insert(&d.name, &d.value);
    }
    if raw.is_empty() {
        return Arc::clone(up);
    }
    struct Work<'a> {
        raw: HashMap<&'a str, &'a str>,
        up: &'a Vars,
        /// `None` while it is being worked out: a circle.
        done: HashMap<String, Option<String>>,
        nest: usize,
    }
    impl Work<'_> {
        fn get(&mut self, name: &str) -> Option<String> {
            if let Some(v) = self.done.get(name) {
                return v.clone();
            }
            let Some(v) = self.raw.get(name).copied() else {
                return self.up.get(name).map(str::to_owned);
            };
            match v.trim() {
                "initial" => return None,
                "inherit" | "unset" | "revert" => return self.up.get(name).map(str::to_owned),
                _ => {}
            }
            if self.nest > 60 {
                return None;
            }
            self.nest += 1;
            self.done.insert(name.to_owned(), None);
            let v = filled(v, &mut |n| self.get(n), 0);
            self.nest -= 1;
            self.done.insert(name.to_owned(), v.clone());
            v
        }
    }
    let names: Vec<&str> = raw.keys().copied().collect();
    let mut work = Work {
        raw,
        up,
        done: HashMap::new(),
        nest: 0,
    };
    let mut own = HashMap::new();
    for n in names {
        if let Some(v) = work.get(n) {
            own.insert(n.to_owned(), v);
        }
    }
    Arc::new(Vars {
        own,
        up: Some(Arc::clone(up)),
    })
}

/// A declaration's value with an element's custom properties.
pub fn with_vars(value: &str, vars: &Vars) -> Option<String> {
    match value.contains("var(") {
        true => filled(value, &mut |n| vars.get(n).map(str::to_owned), 0),
        false => Some(value.to_owned()),
    }
}

impl Face {
    /// Around the whole document.
    pub fn outside(sheet: &Sheet) -> Face {
        Face {
            props: BTreeMap::new(),
            vars: Arc::new(Vars {
                own: sheet.initial.iter().cloned().collect(),
                up: None,
            }),
            em: 16.0,
            color: Rgba::BLACK,
        }
    }

    /// The face of an element with these declarations (the weightiest last) and attributes,
    /// inside one with the face `self`. `over`: values from an animation.
    pub fn inner(
        &self,
        decls: &[Decl],
        attr: &dyn Fn(&str) -> Option<String>,
        over: &[(String, String)],
        unit: &Unit,
    ) -> Face {
        let mut decls = std::borrow::Cow::Borrowed(decls);
        for (n, v) in over.iter().filter(|o| o.0.starts_with("--")) {
            decls.to_mut().push(Decl {
                name: n.clone(),
                value: v.clone(),
                important: false,
            });
        }
        let vars = vars(&decls, &self.vars);
        let mut props = BTreeMap::new();
        for d in decls.iter().filter(|d| !d.name.starts_with("--")) {
            let name = d.name.strip_prefix("-webkit-").unwrap_or(&d.name);
            match with_vars(&d.value, &vars) {
                Some(v) => {
                    for (n, v) in expand(name, &v) {
                        props.insert(n, (v, d.important));
                    }
                }
                // Without its variable a declaration counts, and leaves nothing.
                None => {
                    props.insert(name.to_owned(), ("unset".to_owned(), d.important));
                }
            }
        }
        for (n, v) in over.iter().filter(|o| !o.0.starts_with("--")) {
            if props.get(n).is_none_or(|p| !p.1) {
                props.insert(n.clone(), (v.clone(), false));
            }
        }
        let value = |n: &str| props.get(n).map(|p| p.0.clone()).or_else(|| attr(n));
        let em = value("font-size").and_then(|v| font_size(&v, self.em, unit));
        let color = value("color").and_then(|v| color(&v, self.color));
        Face {
            em: em.unwrap_or(self.em),
            color: color.unwrap_or(self.color),
            props,
            vars,
        }
    }
}

fn font_size(v: &str, around: f64, unit: &Unit) -> Option<f64> {
    Some(match v.trim() {
        "xx-small" => 9.6,
        "x-small" => 12.0,
        "small" => 13.33,
        "medium" | "initial" => 16.0,
        "large" => 19.2,
        "x-large" => 24.0,
        "xx-large" => 32.0,
        "smaller" => around / 1.2,
        "larger" => around * 1.2,
        v => {
            let unit = Unit {
                em: around,
                ..*unit
            };
            length(v, &unit.of(around))?
        }
    })
}

/// A shorthand as the properties it sets; anything else as it is.
pub fn expand(name: &str, value: &str) -> Vec<(String, String)> {
    let one = |n: &str, v: &str| (n.to_owned(), v.to_owned());
    match name {
        "marker" => ["marker-start", "marker-mid", "marker-end"]
            .map(|n| one(n, value))
            .to_vec(),
        "font" => font(value).unwrap_or_default(),
        "animation" => animation(value),
        "background" => {
            let last = split(value, b',').pop().unwrap_or_default();
            let c = words(last)
                .into_iter()
                .find(|w| color(w, Rgba::BLACK).is_some());
            c.map(|c| one("background-color", c)).into_iter().collect()
        }
        "offset" => {
            let mut out = Vec::new();
            for w in words(value) {
                match w {
                    w if w.contains('(') && !w.starts_with("calc") => {
                        out.push(one("offset-path", w));
                    }
                    w if w.starts_with("auto") || w == "reverse" || w.ends_with("deg") => {
                        out.push(one("offset-rotate", w));
                    }
                    w => out.push(one("offset-distance", w)),
                }
            }
            out
        }
        "motion-path" => vec![one("offset-path", value)],
        "motion-offset" => vec![one("offset-distance", value)],
        "text-decoration-line" => vec![one("text-decoration", value)],
        "mask-image" => vec![one("mask", value)],
        "text-decoration" => {
            let lines = |w: &&str| matches!(*w, "underline" | "overline" | "line-through" | "none");
            let v: Vec<&str> = words(value).into_iter().filter(lines).collect();
            vec![one(
                name,
                if v.is_empty() {
                    value.to_owned()
                } else {
                    v.join(" ")
                }
                .as_str(),
            )]
        }
        _ => vec![one(name, value)],
    }
}

/// `italic bold 12px/1.5 Arial, sans-serif`.
fn font(value: &str) -> Option<Vec<(String, String)>> {
    let all = words(value);
    let sized = |w: &str| {
        let unit = Unit::plain(crate::css::Screen {
            width: 100.0,
            height: 100.0,
        });
        let named = matches!(
            w,
            "xx-small"
                | "x-small"
                | "small"
                | "medium"
                | "large"
                | "x-large"
                | "xx-large"
                | "smaller"
                | "larger"
        );
        named || (w.parse::<f64>().is_err() && length(w, &unit).is_some())
    };
    let first = |w: &str| w.split('/').next().unwrap_or_default().to_owned();
    let at = all.iter().position(|w| sized(&first(w)))?;
    let mut family = at + 1;
    // `12px / 1.5`: the line height.
    if all.get(family) == Some(&"/") {
        family += 2;
    } else if all.get(family).is_some_and(|w| w.starts_with('/')) || all[at].ends_with('/') {
        family += 1;
    }
    let family = all.get(family..).filter(|f| !f.is_empty())?.join(" ");
    let mut out: BTreeMap<&str, String> = BTreeMap::new();
    for n in ["font-style", "font-variant", "font-weight", "font-stretch"] {
        out.insert(n, "normal".to_owned());
    }
    for w in &all[..at] {
        let n = match *w {
            "normal" => continue,
            "italic" | "oblique" => "font-style",
            "small-caps" => "font-variant",
            w if w.ends_with("condensed") || w.ends_with("expanded") => "font-stretch",
            _ => "font-weight",
        };
        out.insert(n, (*w).to_owned());
    }
    out.insert("font-size", first(all[at]));
    out.insert("font-family", family);
    Some(out.into_iter().map(|(n, v)| (n.to_owned(), v)).collect())
}

/// The lists `animation` stands for.
fn animation(value: &str) -> Vec<(String, String)> {
    const NAMES: [&str; 8] = [
        "duration",
        "delay",
        "timing-function",
        "iteration-count",
        "direction",
        "fill-mode",
        "play-state",
        "name",
    ];
    const NONE: [&str; 8] = ["0s", "0s", "ease", "1", "normal", "none", "running", "none"];
    let mut lists: [Vec<String>; 8] = Default::default();
    for one in split(value, b',') {
        let mut got: [Option<&str>; 8] = [None; 8];
        for w in words(one) {
            let low = w.to_ascii_lowercase();
            let kind = match low.as_str() {
                w if crate::value::is_time(w) => 0,
                "infinite" => 3,
                w if w.parse::<f64>().is_ok() => 3,
                "normal" | "reverse" | "alternate" | "alternate-reverse" => 4,
                "none" | "forwards" | "backwards" | "both" if got[5].is_none() => 5,
                "running" | "paused" => 6,
                w if Timing::read(w).is_some() => 2,
                _ => 7,
            };
            match kind {
                0 if got[0].is_some() => got[1] = Some(w),
                k => got[k] = Some(w),
            }
        }
        for (i, list) in lists.iter_mut().enumerate() {
            list.push(got[i].unwrap_or(NONE[i]).to_owned());
        }
    }
    let named = NAMES.iter().zip(lists);
    named
        .map(|(n, l)| (format!("animation-{n}"), l.join(", ")))
        .collect()
}

/// How a change goes from its start to its end.
#[derive(Clone, Debug, PartialEq)]
pub enum Timing {
    Curve([f64; 4]),
    /// How many steps, and whether there is one at the start and at the end.
    Steps(u32, bool, bool),
    /// Points on a line.
    Line(Vec<(f64, f64)>),
}

impl Timing {
    pub const EASE: Timing = Timing::Curve([0.25, 0.1, 0.25, 1.0]);

    pub fn read(s: &str) -> Option<Timing> {
        let low = s.trim().to_ascii_lowercase();
        Some(match low.as_str() {
            "ease" => Timing::EASE,
            "linear" => Timing::Line(vec![(0.0, 0.0), (1.0, 1.0)]),
            "ease-in" => Timing::Curve([0.42, 0.0, 1.0, 1.0]),
            "ease-out" => Timing::Curve([0.0, 0.0, 0.58, 1.0]),
            "ease-in-out" => Timing::Curve([0.42, 0.0, 0.58, 1.0]),
            "step-start" => Timing::Steps(1, true, false),
            "step-end" => Timing::Steps(1, false, true),
            s => {
                let (name, args) = s.strip_suffix(')')?.split_once('(')?;
                let args: Vec<&str> = args.split(',').map(str::trim).collect();
                match name {
                    "cubic-bezier" => {
                        let v: Vec<f64> = args.iter().filter_map(|a| a.parse().ok()).collect();
                        Timing::Curve(v.try_into().ok()?)
                    }
                    "steps" => {
                        let n = args[0].parse().ok().filter(|n| *n > 0)?;
                        let (a, b) = match args.get(1).copied() {
                            Some("start" | "jump-start") => (true, false),
                            Some("jump-both") => (true, true),
                            Some("jump-none") => (false, false),
                            _ => (false, true),
                        };
                        Timing::Steps(n, a, b)
                    }
                    "linear" => {
                        let mut points: Vec<(Option<f64>, f64)> = Vec::new();
                        for a in &args {
                            let mut v = None;
                            let mut at = Vec::new();
                            for w in a.split_ascii_whitespace() {
                                match w.strip_suffix('%') {
                                    Some(p) => at.push(p.parse::<f64>().ok()? / 100.0),
                                    None => v = Some(w.parse::<f64>().ok()?),
                                }
                            }
                            let v = v?;
                            points.push((at.first().copied(), v));
                            if let Some(b) = at.get(1) {
                                points.push((Some(*b), v));
                            }
                        }
                        Timing::Line(spread(&points)?)
                    }
                    _ => return None,
                }
            }
        })
    }

    pub fn at(&self, x: f64) -> f64 {
        match self {
            Timing::Curve(c) => crate::smil::bezier(*c, x),
            Timing::Steps(n, start, end) => {
                let n = f64::from(*n);
                let all = n - 1.0 + f64::from(u8::from(*start)) + f64::from(u8::from(*end));
                let step = (x * n).floor().min(if x >= 1.0 { n } else { n - 1.0 });
                let step = step + f64::from(u8::from(*start));
                (step / all.max(1.0)).clamp(0.0, 1.0)
            }
            Timing::Line(p) => {
                let i = p.partition_point(|p| p.0 <= x).clamp(1, p.len() - 1);
                let ((a, u), (b, v)) = (p[i - 1], p[i]);
                match b > a {
                    true => u + (v - u) * (x - a) / (b - a),
                    false => v,
                }
            }
        }
    }
}

/// Points without a place are spread evenly between those that have one.
fn spread(p: &[(Option<f64>, f64)]) -> Option<Vec<(f64, f64)>> {
    if p.len() < 2 {
        return None;
    }
    let last = p.len() - 1;
    let mut at: Vec<Option<f64>> = p.iter().map(|p| p.0).collect();
    at[0] = at[0].or(Some(0.0));
    at[last] = at[last].or(Some(1.0));
    let mut from = 0;
    for i in 1..=last {
        if let (Some(b), Some(a)) = (at[i], at[from]) {
            let long = (i - from) as f64;
            for (k, p) in at[from + 1..i].iter_mut().enumerate() {
                *p = Some(a + (b - a) * (k + 1) as f64 / long);
            }
            from = i;
        }
    }
    Some(
        at.into_iter()
            .flatten()
            .zip(p.iter().map(|p| p.1))
            .collect(),
    )
}
