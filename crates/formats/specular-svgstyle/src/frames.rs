//! CSS animations: `@keyframes` on their way.

use std::collections::BTreeMap;

use crate::cascade::{Face, Timing, expand, with_vars};
use crate::css::{Sheet, split, words};
use crate::geom::{Op, between, morph, product, styled, transform};
use crate::value::{Rgba, Unit, color, length, mix, time};

/// A property's way: where, what (`None`: what it is without the animation), and how on to
/// the next.
type Way = Vec<(f64, Option<String>, Timing)>;

#[derive(Debug)]
pub struct Motion {
    pub el: usize,
    pub delay: f64,
    pub dur: f64,
    pub count: f64,
    /// Backwards in the first round, and in every other one.
    turns: (bool, bool),
    /// Before the start, after the end.
    fill: (bool, bool),
    pub paused: bool,
    ways: BTreeMap<String, Way>,
}

/// What a property's values are measured with.
pub struct About<'a> {
    pub unit: Unit,
    /// The room the element takes, for `transform`.
    pub size: (f64, f64),
    pub face: &'a Face,
}

/// The animations an element's style asks for.
pub fn read(el: usize, face: &Face, sheet: &Sheet) -> Vec<Motion> {
    let list = |n: &str| -> Vec<&str> {
        let v = face.props.get(&format!("animation-{n}"));
        let v = v.map(|v| split(&v.0, b',').into_iter().map(str::trim).collect());
        v.unwrap_or_default()
    };
    let names = list("name");
    if names.is_empty() || names == ["none"] {
        return Vec::new();
    }
    // Driven by scrolling, not by time.
    let timeline = face.props.get("animation-timeline");
    if timeline.is_some_and(|t| t.0 != "auto") {
        return Vec::new();
    }
    let all = [
        list("duration"),
        list("delay"),
        list("timing-function"),
        list("iteration-count"),
        list("direction"),
        list("fill-mode"),
        list("play-state"),
    ];
    let mut out = Vec::new();
    for (i, name) in names.iter().enumerate() {
        let Some(stops) = sheet.frames.get(name.trim_matches(['"', '\''])) else {
            continue;
        };
        // Shorter lists start over.
        let get = |k: usize| {
            let l: &Vec<&str> = &all[k];
            (!l.is_empty()).then(|| l[i % l.len()])
        };
        let dur = get(0).and_then(time).unwrap_or(0.0).max(0.0);
        let timing = get(2).and_then(Timing::read).unwrap_or(Timing::EASE);
        let count = match get(3) {
            Some("infinite") => f64::INFINITY,
            Some(n) => n.parse().unwrap_or(1.0),
            None => 1.0,
        };
        let mut ways: BTreeMap<String, Way> = BTreeMap::new();
        for (at, decls) in stops.iter() {
            let own = decls.iter().find(|d| d.name == "animation-timing-function");
            let own = own.and_then(|d| Timing::read(&d.value));
            let how = own.unwrap_or_else(|| timing.clone());
            for d in decls.iter().filter(|d| !d.name.starts_with("animation-")) {
                let name = d.name.strip_prefix("-webkit-").unwrap_or(&d.name);
                let Some(v) = with_vars(&d.value, &face.vars) else {
                    continue;
                };
                for (n, v) in expand(name, &v) {
                    let way = ways.entry(n).or_default();
                    way.retain(|w| w.0 != *at);
                    way.push((*at, Some(v), how.clone()));
                }
            }
        }
        for way in ways.values_mut() {
            if way[0].0 > 0.0 {
                way.insert(0, (0.0, None, timing.clone()));
            }
            if way[way.len() - 1].0 < 1.0 {
                way.push((1.0, None, timing.clone()));
            }
        }
        out.push(Motion {
            el,
            delay: get(1).and_then(time).unwrap_or(0.0),
            dur,
            count,
            turns: match get(4) {
                Some("reverse") => (true, false),
                Some("alternate") => (false, true),
                Some("alternate-reverse") => (true, true),
                _ => (false, false),
            },
            fill: match get(5) {
                Some("forwards") => (false, true),
                Some("backwards") => (true, false),
                Some("both") => (true, true),
                _ => (false, false),
            },
            paused: get(6) == Some("paused"),
            ways,
        });
    }
    out
}

impl Motion {
    /// How long it takes until it does the same again.
    pub fn round(&self) -> f64 {
        self.dur * if self.turns.1 { 2.0 } else { 1.0 }
    }

    /// Whether it changes something others are measured by.
    pub fn deep(&self) -> bool {
        let mut names = self.ways.keys();
        names.any(|n| n.starts_with("--") || n == "color" || n == "font-size")
    }

    /// What it makes of its element's properties at `t`.
    pub fn at(
        &self,
        t: f64,
        about: &About,
        under: &dyn Fn(&str) -> String,
    ) -> Vec<(String, String)> {
        let gone = if self.paused { 0.0 } else { t } - self.delay;
        let whole = if self.dur > 0.0 {
            self.dur * self.count
        } else {
            0.0
        };
        if gone < 0.0 && !self.fill.0 || gone >= whole && !self.fill.1 {
            return Vec::new();
        }
        let (round, part) = match () {
            () if gone < 0.0 => (0.0, 0.0),
            () if gone >= whole => {
                let n = self.count.ceil() - 1.0;
                (n.max(0.0), self.count - n.max(0.0))
            }
            () => ((gone / self.dur).floor(), (gone / self.dur).fract()),
        };
        let odd = self.turns.1 && round % 2.0 == 1.0;
        let part = if self.turns.0 != odd {
            1.0 - part
        } else {
            part
        };
        let mut out = Vec::new();
        for (name, way) in &self.ways {
            let i = way.partition_point(|w| w.0 <= part).clamp(1, way.len() - 1);
            let ((a, from, how), (b, to, _)) = (&way[i - 1], &way[i]);
            let u = match b > a {
                true => how.at((part - a) / (b - a)),
                false => 1.0,
            };
            let value = |v: &Option<String>| v.clone().unwrap_or_else(|| under(name));
            let v = match (from == to, u) {
                (true, _) | (_, 0.0) => value(from),
                (_, 1.0) => value(to),
                (_, u) => blend(name, &value(from), &value(to), u, about),
            };
            out.push((name.clone(), v));
        }
        out
    }
}

/// `u` of the way between two values of a property.
fn blend(name: &str, a: &str, b: &str, u: f64, about: &About) -> String {
    let flip = || if u < 0.5 { a } else { b }.to_owned();
    let on = |hidden: &str| match (a == hidden, b == hidden) {
        (true, false) => b.to_owned(),
        (false, true) => a.to_owned(),
        _ => flip(),
    };
    let whole = |w: f64| about.unit.of(w);
    let lengths = |w: f64| {
        let (x, y) = (length(a, &whole(w))?, length(b, &whole(w))?);
        Some(format!("{}px", crate::value::short(x + (y - x) * u)))
    };
    match name {
        "visibility" => on("hidden"),
        "display" => on("none"),
        "transform" => {
            let read = |s: &str| styled(s, &about.unit, about.size);
            match (read(a), read(b)) {
                (Some(x), Some(y)) => product(&between(&x, &y, u)).css(),
                _ => flip(),
            }
        }
        "translate" | "rotate" | "scale" => {
            let read = |s: &str| alone(name, s, &about.unit, about.size);
            match (read(a), read(b)) {
                (Some(x), Some(y)) => match between(&[x], &[y], u)[..] {
                    [Op::Move(x, y)] => format!("{x}px {y}px"),
                    [Op::Turn(a)] => format!("{a}deg"),
                    [Op::Scale(x, y)] => format!("{x} {y}"),
                    _ => flip(),
                },
                _ => flip(),
            }
        }
        "d" => {
            let line = |s: &str| {
                Some(
                    s.split_once('(')?
                        .1
                        .trim_end_matches(')')
                        .trim_matches([' ', '"', '\''])
                        .to_owned(),
                )
            };
            let both = line(a).zip(line(b)).and_then(|(a, b)| morph(&a, &b, u));
            both.map_or_else(flip, |d| format!("path(\"{d}\")"))
        }
        "opacity" | "fill-opacity" | "stroke-opacity" | "stop-opacity" | "flood-opacity" => {
            let (x, y) = (length(a, &whole(1.0)), length(b, &whole(1.0)));
            x.zip(y)
                .map_or_else(flip, |(x, y)| (x + (y - x) * u).to_string())
        }
        "stroke-dasharray" => {
            let list = |s: &str| -> Option<Vec<f64>> {
                let s = s.replace(',', " ");
                words(&s)
                    .into_iter()
                    .map(|w| length(w, &whole(100.0)))
                    .collect()
            };
            let (Some(x), Some(y)) = (list(a), list(b)) else {
                return flip();
            };
            if x.is_empty() || y.is_empty() || x.len() * y.len() > 4096 {
                return flip();
            }
            // Both repeat; so does what is between them.
            let n = (x.len()..).step_by(x.len()).find(|n| n % y.len() == 0);
            let n = n.unwrap_or(x.len());
            let one = |i: usize| x[i % x.len()] + (y[i % y.len()] - x[i % x.len()]) * u;
            (0..n)
                .map(|i| crate::value::short(one(i)))
                .collect::<Vec<_>>()
                .join(" ")
        }
        "filter" => {
            let (x, y) = match (a == "none", b == "none") {
                (true, false) => (idle(b), b.to_owned()),
                (false, true) => (a.to_owned(), idle(a)),
                _ => (a.to_owned(), b.to_owned()),
            };
            mix(&x, &y, u).unwrap_or_else(flip)
        }
        "clip-path" => {
            let (x, y) = (sides(a), sides(b));
            mix(&x, &y, u).unwrap_or_else(flip)
        }
        "fill" | "stroke" | "color" | "stop-color" | "flood-color" | "lighting-color"
        | "background-color" => {
            let read = |s: &str| color(s, about.face.color);
            match (read(a), read(b)) {
                (Some(x), Some(y)) => x.mix(y, u).css(),
                _ => flip(),
            }
        }
        _ => mix(a, b, u).or_else(|| lengths(100.0)).unwrap_or_else(flip),
    }
}

/// `translate: 10px 20px` and its like.
pub fn alone(name: &str, s: &str, unit: &Unit, size: (f64, f64)) -> Option<Op> {
    let w = words(s);
    let none = matches!(s.trim(), "none" | "" | "initial" | "unset");
    Some(match name {
        "translate" if none => Op::Move(0.0, 0.0),
        "translate" => {
            let x = length(w.first()?, &unit.of(size.0))?;
            let y = w.get(1).and_then(|y| length(y, &unit.of(size.1)));
            Op::Move(x, y.unwrap_or(0.0))
        }
        "scale" if none => Op::Scale(1.0, 1.0),
        "scale" => {
            let x = length(w.first()?, &unit.of(1.0))?;
            let y = w.get(1).and_then(|y| length(y, &unit.of(1.0)));
            Op::Scale(x, y.unwrap_or(x))
        }
        _ if none => Op::Turn(0.0),
        _ => {
            let a = crate::value::angle(w.iter().find(|w| {
                crate::value::angle(w).is_some() && w.ends_with(|c: char| c.is_ascii_alphabetic())
                    || **w == "0"
            })?)?;
            match w[..] {
                ["x", _] | [_, "x"] => Op::TurnX(a),
                ["y", _] | [_, "y"] => Op::TurnY(a),
                [x, y, z, _] => {
                    let line = format!("rotate3d({x},{y},{z},{a}deg)");
                    *transform(&line, unit, size)?.first()?
                }
                _ => Op::Turn(a),
            }
        }
    })
}

/// Filters of the same kinds that change nothing.
fn idle(filters: &str) -> String {
    let one = |w: &str| {
        let name = w.split('(').next().unwrap_or_default();
        let v = match name {
            "blur" => "0px",
            "drop-shadow" => return "drop-shadow(0px 0px 0px transparent)".to_owned(),
            "grayscale" | "sepia" | "invert" => "0",
            "hue-rotate" => "0deg",
            _ => match w.contains('%') {
                true => "100%",
                false => "1",
            },
        };
        format!("{name}({v})")
    };
    words(filters)
        .into_iter()
        .map(one)
        .collect::<Vec<_>>()
        .join(" ")
}

/// `inset(10px)` with all four sides.
fn sides(s: &str) -> String {
    let inner = s
        .trim()
        .strip_prefix("inset(")
        .and_then(|s| s.strip_suffix(')'));
    let Some(inner) = inner.filter(|s| !s.contains("round")) else {
        return s.to_owned();
    };
    let w = words(inner);
    let get = |i: usize| w.get(i).copied();
    let a = get(0).unwrap_or("0");
    let b = get(1).unwrap_or(a);
    let (c, d) = (get(2).unwrap_or(a), get(3).unwrap_or(b));
    format!("inset({a} {b} {c} {d})")
}

/// The room that is left of `room` in a basic shape, as path data.
pub fn shape(s: &str, unit: &Unit, room: crate::geom::Room) -> Option<String> {
    use std::f64::consts::SQRT_2;
    let s = s.trim();
    let (name, args) = s.split_once('(')?;
    let args = &args[..args.rfind(')')?];
    let (w, h) = room.size();
    let (across, down) = (unit.of(w), unit.of(h));
    let ring = |cx: f64, cy: f64, rx: f64, ry: f64| {
        format!(
            "M{} {cy}A{rx} {ry} 0 1 1 {} {cy}A{rx} {ry} 0 1 1 {} {cy}Z",
            cx - rx,
            cx + rx,
            cx - rx
        )
    };
    let (own, place) = args.split_once("at ").map_or((args, ""), |(a, b)| (a, b));
    let place = position(place, unit, (w, h)).unwrap_or((w / 2.0, h / 2.0));
    let (cx, cy) = (room.x0 + place.0, room.y0 + place.1);
    Some(match name.to_ascii_lowercase().as_str() {
        "circle" => {
            let far = [place.0, w - place.0, place.1, h - place.1].map(f64::abs);
            let r = match own.trim() {
                "" | "closest-side" => far.into_iter().fold(f64::MAX, f64::min),
                "farthest-side" => far.into_iter().fold(0.0, f64::max),
                r => length(r, &unit.of(w.hypot(h) / SQRT_2))?,
            };
            ring(cx, cy, r, r)
        }
        "ellipse" => {
            let r = words(own);
            let one = |i: usize, unit: &Unit, a: f64, b: f64| match r.get(i).copied() {
                None | Some("closest-side") => Some(a.abs().min(b.abs())),
                Some("farthest-side") => Some(a.abs().max(b.abs())),
                Some(r) => length(r, unit),
            };
            let rx = one(0, &across, place.0, w - place.0)?;
            ring(cx, cy, rx, one(1, &down, place.1, h - place.1)?)
        }
        "inset" | "rect" | "xywh" => {
            let (own, round) = own.split_once("round").unwrap_or((own, ""));
            let v = words(own);
            let get = |i: usize| match i % 2 {
                0 => length(v.get(i)?, &down),
                _ => length(v.get(i)?, &across),
            };
            let (x0, y0, x1, y1) = if name == "xywh" {
                let (x, y) = (length(v.first()?, &across)?, length(v.get(1)?, &down)?);
                let (w, h) = (length(v.get(2)?, &across)?, length(v.get(3)?, &down)?);
                (x, y, x + w, y + h)
            } else {
                let top = get(0)?;
                let one = |i: usize| match i {
                    1 => length(v.first()?, &across),
                    _ => None,
                };
                let right = get(1).or_else(|| one(1))?;
                let bottom = get(2).unwrap_or(top);
                let left = get(3).unwrap_or(right);
                match name {
                    "rect" => (left, top, right, bottom),
                    _ => (left, top, w - right, h - bottom),
                }
            };
            let (x0, x1) = (room.x0 + x0, room.x0 + x1.max(x0));
            let (y0, y1) = (room.y0 + y0, room.y0 + y1.max(y0));
            let r = words(round).first().and_then(|r| length(r, &across));
            let r = r.unwrap_or(0.0).min((x1 - x0) / 2.0).min((y1 - y0) / 2.0);
            match r > 0.0 {
                false => format!("M{x0} {y0}H{x1}V{y1}H{x0}Z"),
                true => format!(
                    "M{} {y0}H{}A{r} {r} 0 0 1 {x1} {}V{}A{r} {r} 0 0 1 {} {y1}H{}A{r} {r} 0 0 1 {x0} {}V{}A{r} {r} 0 0 1 {} {y0}Z",
                    x0 + r,
                    x1 - r,
                    y0 + r,
                    y1 - r,
                    x1 - r,
                    x0 + r,
                    y1 - r,
                    y0 + r,
                    x0 + r
                ),
            }
        }
        "polygon" => {
            let mut d = String::new();
            for p in split(args, b',') {
                let p = words(p);
                if p.len() < 2 {
                    continue;
                }
                let x = room.x0 + length(p[0], &across)?;
                let y = room.y0 + length(p[1], &down)?;
                let c = if d.is_empty() { 'M' } else { 'L' };
                d += &format!("{c}{x} {y}");
            }
            d + "Z"
        }
        "path" => {
            let d = split(args, b',').pop()?.trim();
            let d = d.trim_matches(['"', '\'']);
            // From the corner of the room.
            let m = crate::geom::Matrix::shift(room.x0, room.y0);
            crate::geom::moved(d, m)
        }
        _ => return None,
    })
}

/// `center`, `10px 20%`, `left top`.
pub fn position(s: &str, unit: &Unit, size: (f64, f64)) -> Option<(f64, f64)> {
    let w = words(s);
    let (a, b) = match w[..] {
        [] => return None,
        [a] => match a {
            "top" | "bottom" => ("center", a),
            a => (a, "center"),
        },
        [a, b, ..] => match (a, b) {
            ("top" | "bottom", b) => (b, a),
            (a, "left" | "right") => (b, a),
            (a, b) => (a, b),
        },
    };
    let one = |v: &str, whole: f64| match v {
        "left" | "top" => Some(0.0),
        "center" => Some(whole / 2.0),
        "right" | "bottom" => Some(whole),
        v => length(v, &unit.of(whole)),
    };
    Some((one(a, size.0)?, one(b, size.1)?))
}

/// What a property is when nothing sets it.
pub fn initial(name: &str) -> &'static str {
    match name {
        "fill" | "stop-color" | "flood-color" | "color" => "#000",
        "lighting-color" => "#fff",
        "background-color" => "transparent",
        "opacity" | "fill-opacity" | "stroke-opacity" | "stop-opacity" | "flood-opacity"
        | "stroke-width" => "1",
        "stroke-miterlimit" => "4",
        "stroke-linecap" => "butt",
        "stroke-linejoin" => "miter",
        "fill-rule" | "clip-rule" => "nonzero",
        "visibility" => "visible",
        "display" => "inline",
        "font-size" => "16px",
        "font-weight" | "font-style" | "letter-spacing" | "word-spacing" => "normal",
        "text-anchor" => "start",
        "stroke" | "transform" | "filter" | "clip-path" | "mask" | "stroke-dasharray"
        | "translate" | "rotate" | "scale" | "marker-start" | "marker-mid" | "marker-end" => "none",
        _ => "0",
    }
}

/// Whether an element without a value of its own has that of the one around it.
pub fn inherited(name: &str) -> bool {
    let start = [
        "font",
        "stroke",
        "marker",
        "text-anchor",
        "text-rendering",
        "letter-",
        "word-",
        "--",
    ];
    matches!(
        name,
        "fill"
            | "fill-opacity"
            | "fill-rule"
            | "clip-rule"
            | "color"
            | "visibility"
            | "cursor"
            | "direction"
            | "writing-mode"
            | "paint-order"
            | "shape-rendering"
            | "image-rendering"
            | "color-interpolation"
            | "color-interpolation-filters"
            | "white-space"
            | "line-height"
            | "text-align"
    ) || start.iter().any(|s| name.starts_with(s))
}

/// Colours that need to be written out for a renderer that knows only the old ways.
pub fn old_color(v: &str, current: Rgba) -> Option<String> {
    let v = v.trim();
    let low = v.to_ascii_lowercase();
    let old = !low.contains('(') || low.starts_with("url(") || low == "currentcolor";
    if old {
        return None;
    }
    color(v, current).map(Rgba::css)
}
