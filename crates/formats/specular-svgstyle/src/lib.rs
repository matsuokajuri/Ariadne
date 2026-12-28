//! SVG documents for renderers without CSS and without animation.
//!
//! usvg knows presentation attributes and the simplest of CSS: rules with plain selectors, and
//! none of `transform`, custom properties, nested rules, `calc()` or the newer colours; and it
//! draws a document as it is before anything moves. [`Document`] reads the text, works out what
//! every element's style comes to at a moment (cascade, `@keyframes`, `<animate>` and its
//! relatives), and writes the text again with that as plain attributes.
//!
//! Clicks, scripts and what is under the pointer don't exist here.

mod cascade;
mod css;
mod frames;
mod geom;
mod mend;
mod smil;
#[cfg(test)]
mod tests;
mod tree;
mod value;

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;
use std::ops::Range;

use cascade::{Face, Index};
use css::{Decl, Screen, Sheet, words};
use frames::{About, Motion};
use geom::{Matrix, Room, outline, product, room, transform};
pub use mend::{Mended, mend};
use smil::{Effect, Smil};
use tree::{Tree, deeper};
use value::{Unit, length, short};

/// The longest stretch that is repeated, in seconds.
const MAX_ROUND: f64 = 60.0;
/// What plays once before the rest repeats is seen again no sooner than after this.
const REST: f64 = 10.0;

/// Properties that are attributes of shapes, not of the style.
const GEOMETRY: [&str; 9] = ["x", "y", "width", "height", "rx", "ry", "r", "cx", "cy"];
/// Properties that make a `transform`.
const MOVES: [&str; 9] = [
    "transform",
    "transform-origin",
    "transform-box",
    "translate",
    "rotate",
    "scale",
    "offset-path",
    "offset-distance",
    "offset-rotate",
];
const COLORS: [&str; 7] = [
    "fill",
    "stroke",
    "color",
    "stop-color",
    "flood-color",
    "lighting-color",
    "background-color",
];
const LENGTHS: [&str; 6] = [
    "stroke-width",
    "stroke-dashoffset",
    "stroke-dasharray",
    "font-size",
    "letter-spacing",
    "word-spacing",
];

/// When a document moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Time {
    /// Where to start: past the beginning when only what repeats is worth seeing.
    pub start: f64,
    pub length: f64,
    pub endless: bool,
    /// The moment that stands for the whole.
    pub still: f64,
}

/// A piece of the document's text.
#[derive(Debug)]
enum Piece {
    Text(String),
    /// The attributes of an element that changes.
    Own(usize),
}

#[derive(Debug)]
pub struct Document {
    text: String,
    tree: Tree,
    decls: Vec<Vec<Decl>>,
    faces: Vec<Face>,
    outside: Face,
    screen: Screen,
    smil: Vec<Smil>,
    motions: Vec<Motion>,
    /// The elements that change, in order.
    moving: Vec<usize>,
    pieces: Vec<Piece>,
    /// `<clipPath>`s for elements that don't change.
    clips: String,
    pub time: Option<Time>,
}

/// What becomes of an element's attributes.
#[derive(Debug, Default)]
struct Dress {
    /// New values, or `None` for those that go.
    attrs: Vec<(String, Option<String>)>,
    clip: String,
}

impl Document {
    /// `None` when there is nothing here that a renderer wouldn't know anyway (or the text
    /// isn't XML, which it will say itself).
    ///
    /// `beside`: style sheets the document names, from its folder.
    pub fn read(text: &str, beside: &[String]) -> Option<Document> {
        let has = |s: &str| text.contains(s);
        let styled = has("<style") || has(":style") || !beside.is_empty();
        if !(styled || has("style=") || has("(") || has("<animate") || has("<set") || has(":set")) {
            return None;
        }
        let tree = Tree::read(text)?;
        let screen = screen(&tree);
        let mut sheet = Sheet::default();
        for css in beside {
            sheet.add(&css::bare(css), screen);
        }
        for e in &tree.els {
            let kind = e.attr("type").unwrap_or("text/css");
            if e.tag != "style" || !matches!(kind, "" | "text/css") {
                continue;
            }
            if e.attr("media").is_none_or(|m| css::applies(m, screen)) {
                sheet.add(&css::bare(&e.content), screen);
            }
        }
        let index = Index::new(&sheet);
        let decls: Vec<Vec<Decl>> = (0..tree.els.len()).map(|i| index.of(&tree, i)).collect();
        let outside = Face::outside(&sheet);
        let mut doc = Document {
            text: String::new(),
            decls,
            faces: Vec::with_capacity(tree.els.len()),
            outside,
            screen,
            smil: smil::read(&tree),
            motions: Vec::new(),
            moving: Vec::new(),
            pieces: Vec::new(),
            clips: String::new(),
            time: None,
            tree,
        };
        doc.smil.retain(|s| !s.spans.is_empty());
        for i in 0..doc.tree.els.len() {
            let up = doc.tree.els[i].parent;
            let up = up.map_or(&doc.outside, |p| &doc.faces[p]);
            let face = doc.face(i, up, &[]);
            if face.props.contains_key("animation-name") {
                doc.motions.extend(frames::read(i, &face, &sheet));
            }
            doc.faces.push(face);
        }
        doc.motions.retain(|m| !doc.tree.els[m.el].shared);
        doc.smil.retain(|m| !doc.tree.els[m.el].shared);
        doc.time = doc.times();
        doc.find_moving();
        let changed = doc.lay(text);
        (changed || doc.time.is_some() || !sheet.rules.is_empty()).then(|| {
            doc.text = text.to_owned();
            doc
        })
    }

    fn face(&self, i: usize, up: &Face, over: &[(String, String)]) -> Face {
        let e = &self.tree.els[i];
        let attr = |n: &str| e.attr(n).map(str::to_owned);
        let mut unit = Unit::plain(self.screen);
        unit.rem = self.faces.first().map_or(16.0, |f| f.em);
        up.inner(&self.decls[i], &attr, over, &unit)
    }

    fn times(&self) -> Option<Time> {
        let (mut done, mut rounds, mut since) = (0.0f64, Vec::new(), 0.0f64);
        for s in &self.smil {
            match s.endless() {
                Some((from, round)) => {
                    rounds.push(round);
                    since = since.max(from);
                }
                None => done = done.max(s.done()),
            }
        }
        for m in self.motions.iter().filter(|m| !m.paused && m.dur > 0.0) {
            if m.count.is_infinite() {
                rounds.push(m.round());
                since = since.max(m.delay);
            } else {
                done = done.max(m.delay + m.dur * m.count);
            }
        }
        let still = done.max(since);
        if rounds.is_empty() {
            return (done > 0.0).then_some(Time {
                start: 0.0,
                length: done,
                endless: false,
                still,
            });
        }
        let round = together(&rounds);
        let (start, length) = match done > 0.0 {
            false => (since, round),
            true => (
                0.0,
                still + round * ((REST - still) / round).ceil().max(1.0),
            ),
        };
        Some(Time {
            start,
            length,
            endless: true,
            still,
        })
    }

    fn find_moving(&mut self) {
        let mut hit = vec![false; self.tree.els.len()];
        // Others are measured by it: all inside change with it.
        let mut deep = hit.clone();
        for m in &self.motions {
            hit[m.el] = true;
            deep[m.el] |= m.deep();
        }
        for s in &self.smil {
            hit[s.el] = true;
        }
        for i in 0..hit.len() {
            let e = &self.tree.els[i];
            if e.parent.is_some_and(|p| deep[p]) {
                deep[i] = true;
                hit[i] = !e.shared;
            }
        }
        self.moving = (0..hit.len()).filter(|i| hit[*i]).collect();
    }

    /// Cuts the text where elements change, and writes the rest once and for all. Whether
    /// that differs from what it was.
    fn lay(&mut self, text: &str) -> bool {
        let mut cuts: Vec<(Range<usize>, Result<String, usize>)> = Vec::new();
        let mut moving = self.moving.iter().copied().peekable();
        let mut clips = String::new();
        for (i, e) in self.tree.els.iter().enumerate() {
            if e.shared {
                continue;
            }
            let own = moving.next_if_eq(&i).is_some();
            let room = attributes(e);
            if own {
                cuts.push((room, Err(i)));
            } else if let Some(d) = self.dress(i, &self.faces[i], &[]) {
                clips += &d.clip;
                cuts.push((room, Ok(written(e, text, &d))));
            }
            if e.tag == "style" && e.svg {
                // Its rules are in the attributes now.
                let own = &text[e.at.clone()];
                if let (Some(a), Some(b)) = (own.find('>'), own.rfind("</"))
                    && a < b
                {
                    let at = e.at.start;
                    cuts.push((at + a + 1..at + b, Ok(String::new())));
                }
            }
        }
        cuts.sort_by_key(|c| c.0.start);
        let mut from = 0;
        let mut open = String::new();
        let changed = !cuts.is_empty();
        for (at, what) in cuts {
            if at.start < from {
                continue;
            }
            open += &text[from..at.start];
            match what {
                Ok(s) => open += &s,
                Err(i) => {
                    self.pieces.push(Piece::Text(std::mem::take(&mut open)));
                    self.pieces.push(Piece::Own(i));
                }
            }
            from = at.end;
        }
        open += &text[from..];
        self.pieces.push(Piece::Text(open));
        self.clips = clips;
        changed
    }

    /// The document as it is `t` seconds after it was opened.
    pub fn at(&self, t: f64) -> String {
        let mut now: HashMap<usize, Face> = HashMap::new();
        let mut dresses: HashMap<usize, Dress> = HashMap::new();
        let mut clips = self.clips.clone();
        for &i in &self.moving {
            let up = self.tree.els[i].parent;
            let up = match up {
                Some(p) => now.get(&p).unwrap_or(&self.faces[p]),
                None => &self.outside,
            };
            let mut over: Vec<(String, String)> = Vec::new();
            let mut effects = Vec::new();
            let before = self.face(i, up, &[]);
            let under = |over: &[(String, String)], n: &str| {
                let found = over.iter().rev().find(|o| o.0 == n);
                let found = found.map(|o| o.1.clone());
                found.unwrap_or_else(|| self.under(i, &before, n))
            };
            let unit = self.unit(&before);
            let mut smil: Vec<(f64, usize, Effect, &str)> = Vec::new();
            for (n, s) in self.smil.iter().enumerate().filter(|s| s.1.el == i) {
                // Those that build on what is there build on those that came before.
                let below = || under(&over, &s.name);
                if let Some((begin, e)) = s.at(t, &below, &unit) {
                    if let Effect::Value(v) = &e {
                        over.push((s.name.clone(), v.clone()));
                    }
                    smil.push((begin, n, e, &s.name));
                }
            }
            // What began last wins.
            smil.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            over.clear();
            for (_, _, e, name) in smil {
                match e {
                    Effect::Value(v) => over.push((name.to_owned(), v)),
                    e => effects.push(e),
                }
            }
            for m in self.motions.iter().filter(|m| m.el == i) {
                let about = About {
                    unit,
                    size: self.about(i, &before).size(),
                    face: &before,
                };
                let got = m.at(t, &about, &|n| under(&over, n));
                over.extend(got);
            }
            let face = self.face(i, up, &over);
            if let Some(d) = self.dress(i, &face, &effects) {
                clips += &d.clip;
                dresses.insert(i, d);
            }
            now.insert(i, face);
        }
        let mut out = String::with_capacity(self.text.len() + self.text.len() / 4);
        for p in &self.pieces {
            match p {
                Piece::Text(s) => out += s,
                Piece::Own(i) => {
                    let e = &self.tree.els[*i];
                    match dresses.get(i) {
                        Some(d) => out += &written(e, &self.text, d),
                        None => out += &self.text[attributes(e)],
                    }
                }
            }
        }
        if !clips.is_empty()
            && let Some(end) = out.rfind("</")
        {
            // In whichever way the root's own elements are named.
            let name = &out[end + 2..];
            let prefix = name.split_once(':').map_or("", |(p, _)| p);
            let clips = match prefix.contains('>') || prefix.is_empty() {
                true => clips,
                false => clips
                    .replace("</", &format!("</{prefix}:"))
                    .replace("<c", &format!("<{prefix}:c"))
                    .replace("<p", &format!("<{prefix}:p")),
            };
            out.insert_str(end, &clips);
        }
        out
    }

    /// The text of a document without anything that moves.
    pub fn plain(&self) -> String {
        self.at(self.time.map_or(0.0, |t| t.still))
    }

    /// What an attribute or property is without an animation.
    fn under(&self, i: usize, face: &Face, name: &str) -> String {
        if let Some(v) = face.props.get(name) {
            return v.0.clone();
        }
        let up = self.tree.up(i).take(if frames::inherited(name) {
            usize::MAX
        } else {
            1
        });
        for (n, k) in up.enumerate() {
            let own = if n > 0 {
                self.faces[k].props.get(name)
            } else {
                None
            };
            let v = own
                .map(|v| v.0.as_str())
                .or_else(|| self.tree.els[k].attr(name));
            if let Some(v) = v.filter(|v| *v != "inherit") {
                return match name {
                    "transform" => v.to_owned(),
                    "d" if n == 0 => v.to_owned(),
                    _ => v.to_owned(),
                };
            }
        }
        frames::initial(name).to_owned()
    }

    fn unit(&self, face: &Face) -> Unit {
        Unit {
            em: face.em,
            rem: self.faces.first().map_or(16.0, |f| f.em),
            screen: self.screen,
            whole: 100.0,
        }
    }

    /// The size of the drawing area an element is in.
    fn area(&self, i: usize) -> (f64, f64) {
        let mut up = self.tree.up(i).skip(1);
        let found = up.find_map(|k| {
            let e = &self.tree.els[k];
            (matches!(e.tag.as_str(), "svg" | "symbol") && e.svg).then(|| area(e, self.screen))?
        });
        found.unwrap_or((self.screen.width, self.screen.height))
    }

    /// The room an element's transform is measured by.
    fn about(&self, i: usize, face: &Face) -> Room {
        let e = &self.tree.els[i];
        let own = face.props.get("transform-box").map(|v| v.0.as_str());
        let own = own.or_else(|| e.attr("transform-box"));
        match own {
            Some("fill-box" | "content-box" | "stroke-box" | "border-box") => {
                self.room(i).unwrap_or(Room::point(0.0, 0.0))
            }
            _ => {
                let (w, h) = match e.parent {
                    Some(_) => self.area(i),
                    None => area(e, self.screen).unwrap_or((self.screen.width, self.screen.height)),
                };
                Room::new(0.0, 0.0, w, h)
            }
        }
    }

    /// The room a drawn element takes, in its own coordinates.
    fn room(&self, i: usize) -> Option<Room> {
        deeper(64, || self.room_at(i))
    }

    fn room_at(&self, i: usize) -> Option<Room> {
        let e = &self.tree.els[i];
        let face = &self.faces[i];
        let unit = self.unit(face);
        let (w, h) = self.area(i);
        let get = |n: &str| {
            let v = face
                .props
                .get(n)
                .map(|v| v.0.as_str())
                .or_else(|| e.attr(n))?;
            let whole = match n {
                "x" | "cx" | "width" | "rx" => w,
                "y" | "cy" | "height" | "ry" => h,
                _ => w.hypot(h) / std::f64::consts::SQRT_2,
            };
            length(v, &unit.of(whole))
        };
        let num = |n: &str| get(n).unwrap_or(0.0);
        match e.tag.as_str() {
            "image" | "foreignObject" => {
                Some(Room::new(num("x"), num("y"), num("width"), num("height")))
            }
            "use" => {
                let to = self.tree.link(e.attr("href")?)?;
                let r = self.room(to)?;
                Some(
                    r.through(self.own(to).over(Matrix::ONE))
                        .through(Matrix::shift(num("x"), num("y"))),
                )
            }
            "text" => {
                let mut size = (0.0f64, 0.0f64);
                for k in std::iter::once(i).chain(self.inside(i)) {
                    let k = &self.tree.els[k];
                    let wide = |c: char| if c < '\u{1100}' { 0.55 } else { 1.0 };
                    let text = k.content.split_whitespace().collect::<Vec<_>>().join(" ");
                    size.0 += text.chars().map(wide).sum::<f64>() * face.em;
                }
                size.1 = face.em;
                let start = match self.under(i, face, "text-anchor").as_str() {
                    "middle" => 0.5,
                    "end" => 1.0,
                    _ => 0.0,
                };
                let x = num("x") - size.0 * start;
                Some(Room::new(x, num("y") - size.1 * 0.9, size.0, size.1 * 1.15))
            }
            "g" | "a" | "svg" | "switch" | "symbol" | "clipPath" | "mask" => {
                let mut out: Option<Room> = None;
                for &k in &e.kids {
                    if let Some(r) = self.room(k) {
                        let r = r.through(self.own(k));
                        out = Some(out.map_or(r, |o| o.with(r)));
                    }
                }
                out
            }
            _ => {
                let styled = |n: &str| face.props.get(n).map(|v| v.0.clone());
                room(&outline(&figure(&self.tree, i, &styled, &num)?))
            }
        }
    }

    /// All elements in one.
    fn inside(&self, i: usize) -> impl Iterator<Item = usize> + '_ {
        let end = self.tree.els[i].at.end;
        let all =
            (i + 1..self.tree.els.len()).take_while(move |k| self.tree.els[*k].at.start < end);
        all.filter(|k| !self.tree.els[*k].shared)
    }

    /// An element's own transform while nothing moves.
    fn own(&self, i: usize) -> Matrix {
        deeper(64, || self.moved(i, &self.faces[i], &[])).unwrap_or(Matrix::ONE)
    }

    /// The transform that style and animations make; `None` when there is only the attribute.
    fn moved(&self, i: usize, face: &Face, effects: &[Effect]) -> Option<Matrix> {
        let e = &self.tree.els[i];
        let prop = |n: &str| face.props.get(n).map(|v| v.0.as_str());
        let styled = MOVES.iter().any(|n| prop(n).is_some());
        let unit = self.unit(face);
        let old = e.attr(transform_name(&e.tag));
        if !styled && effects.is_empty() {
            return product(&transform(old?, &unit, (1.0, 1.0))?).into();
        }
        let about = self.about(i, face);
        let size = about.size();
        let base = || old.and_then(|t| transform(t, &unit, (1.0, 1.0)));
        // What `<animateTransform>` makes of the attribute.
        let mut ops = base().unwrap_or_default();
        let mut path = Matrix::ONE;
        for f in effects {
            match f {
                Effect::Transform(new, true) => ops.extend(new),
                Effect::Transform(new, false) => ops.clone_from(new),
                Effect::Motion(m) => path = *m,
                Effect::Value(_) => {}
            }
        }
        if let Some(t) = prop("transform").filter(|t| !matches!(*t, "unset" | "initial" | "revert"))
        {
            ops = geom::styled(t, &unit, size).unwrap_or(ops);
        } else if prop("transform").is_some() {
            ops.clear();
        }
        let mut m = Matrix::ONE;
        for n in ["translate", "rotate", "scale"] {
            if let Some(o) = prop(n).and_then(|v| frames::alone(n, v, &unit, size)) {
                m = m.over(o.matrix());
            }
        }
        let origin = prop("transform-origin").or_else(|| e.attr("transform-origin"));
        // The root turns around its middle, like everything in HTML.
        let origin = origin.or(if e.parent.is_none() {
            Some("50% 50%")
        } else {
            None
        });
        let origin = origin.and_then(|o| frames::position(o, &unit, size));
        let (x, y) = origin.unwrap_or((0.0, 0.0));
        let (x, y) = (about.x0 + x, about.y0 + y);
        if let Some(line) = prop("offset-path").and_then(|p| self.line(p)) {
            let whole = line.length();
            let far = prop("offset-distance").and_then(|d| length(d, &unit.of(whole)));
            let far = far.unwrap_or(0.0);
            let closed = whole > 0.0 && far > whole;
            if let Some(((px, py), way)) = line.at(if closed { far % whole } else { far }) {
                let turn = match prop("offset-rotate") {
                    None => way,
                    Some(r) => {
                        let by = words(r).into_iter().find_map(value::angle).unwrap_or(0.0);
                        match () {
                            () if r.contains("reverse") => way + 180.0 + by,
                            () if r.contains("auto") => way + by,
                            () => by,
                        }
                    }
                };
                // The origin comes to lie on the line.
                m = m.over(Matrix::shift(px - x, py - y).over(Matrix::turn(turn).around(0.0, 0.0)));
            }
        }
        let m = m.over(product(&ops)).around(x, y);
        Some(path.over(m))
    }

    fn line(&self, path: &str) -> Option<geom::Track> {
        let p = path.trim();
        let (name, args) = p.split_once('(')?;
        let args = args.trim_end_matches(')').trim_matches([' ', '"', '\'']);
        match name {
            "path" => {
                let d = args.rsplit(['"', '\'']).next()?;
                Some(geom::Track::new(d))
            }
            "url" => Some(geom::Track::new(&outline_of(
                &self.tree,
                self.tree.link(args)?,
            )?)),
            _ => None,
        }
    }

    /// What an element's style comes to. `None`: it can stay as it is.
    fn dress(&self, i: usize, face: &Face, effects: &[Effect]) -> Option<Dress> {
        let e = &self.tree.els[i];
        let mut out = Dress::default();
        let mut style = String::new();
        let mut put = |n: &str, v: &str| {
            if !style.is_empty() {
                style.push(';');
            }
            let _ = write!(style, "{n}:{v}");
        };
        if !e.svg {
            // HTML inside: everything as it is.
            if face.props.is_empty() {
                return None;
            }
            for (n, v) in &face.props {
                put(n, &v.0);
            }
            out.attrs.push(("style".to_owned(), Some(style)));
            return Some(out);
        }
        let unit = self.unit(face);
        let (w, h) = self.area(i);
        let moves = MOVES.iter().any(|n| face.props.contains_key(*n)) || !effects.is_empty();
        if moves && let Some(m) = self.moved(i, face, effects) {
            out.attrs
                .push((transform_name(&e.tag).to_owned(), Some(m.css())));
            out.attrs.push(("transform-origin".to_owned(), None));
        }
        // Attributes in notations a renderer may not know.
        let mut props: BTreeMap<&str, String> = BTreeMap::new();
        for a in e.attrs.iter().filter(|a| a.plain && a.value.contains('(')) {
            let known = COLORS.contains(&a.name.as_str()) || LENGTHS.contains(&a.name.as_str());
            if known && !face.props.contains_key(&a.name) {
                let v = cascade::with_vars(&a.value, &face.vars);
                let v = v.unwrap_or_else(|| "inherit".to_owned());
                if v != a.value || frames::old_color(&v, face.color).is_some() || v.contains("calc")
                {
                    props.insert(&a.name, v);
                }
            }
        }
        for (n, v) in &face.props {
            props.insert(n, v.0.clone());
        }
        for (n, v) in props {
            if MOVES.contains(&n) || n.starts_with("animation") || n.starts_with("transition") {
                continue;
            }
            if matches!(v.as_str(), "unset" | "initial" | "revert" | "revert-layer") {
                match v == "initial" || !frames::inherited(n) {
                    true => put(n, frames::initial(n)),
                    false => put(n, "inherit"),
                }
                continue;
            }
            if GEOMETRY.contains(&n) || n == "d" {
                // The size of the whole is for the page around it to say.
                if e.parent.is_none()
                    && (e.attr("viewBox").is_some() || e.attr(n).is_some())
                    && self.motions.is_empty()
                {
                    continue;
                }
                if n == "d" {
                    if e.tag == "path" {
                        let d = v
                            .split_once('(')
                            .map_or(v.as_str(), |(_, d)| d.trim_end_matches(')'));
                        let d = d.trim_matches([' ', '"', '\'']);
                        out.attrs.push((n.to_owned(), Some(d.to_owned())));
                    }
                    continue;
                }
                let whole = match n {
                    "x" | "cx" | "width" | "rx" => w,
                    "y" | "cy" | "height" | "ry" => h,
                    _ => w.hypot(h) / std::f64::consts::SQRT_2,
                };
                if v == "auto" {
                    if e.parent.is_some() {
                        out.attrs.push((n.to_owned(), None));
                    }
                } else if let Some(v) = length(&v, &unit.of(whole)) {
                    out.attrs.push((n.to_owned(), Some(short(v))));
                } else if e.attr(n).is_some() && e.parent.is_some() {
                    out.attrs.push((n.to_owned(), Some(v)));
                }
                continue;
            }
            if COLORS.contains(&n) {
                match frames::old_color(&v, face.color) {
                    Some(c) => put(n, &c),
                    None => put(n, &v),
                }
                continue;
            }
            if LENGTHS.contains(&n) {
                let whole = match n {
                    "font-size" => e.parent.map_or(16.0, |p| self.faces[p].em),
                    _ => w.hypot(h) / std::f64::consts::SQRT_2,
                };
                let spaced = v.replace(',', " ");
                let list = match v.contains('(') {
                    true => words(&v),
                    false => words(&spaced),
                };
                let old = |w: &str| {
                    w.ends_with(|c: char| c.is_ascii_digit() || c == '%')
                        || ["px", "em", "pt"].iter().any(|u| w.ends_with(u)) && !w.ends_with("rem")
                };
                let one = |w: &&str| match length(w, &unit.of(whole)) {
                    Some(v) if !old(w) || w.contains('(') => short(v),
                    _ => (*w).to_owned(),
                };
                put(n, &list.iter().map(one).collect::<Vec<_>>().join(" "));
                continue;
            }
            if n == "clip-path" && !v.starts_with("url") && v != "none" {
                let room = self.room(i);
                let d = room.and_then(|r| frames::shape(&v, &unit, r));
                if let Some(d) = d {
                    let _ = write!(
                        out.clip,
                        "<clipPath id=\"own-clip-{i}\"><path d=\"{d}\"/></clipPath>"
                    );
                    put(n, &format!("url(#own-clip-{i})"));
                }
                continue;
            }
            if v.contains("calc(") {
                match length(&v, &unit.of(1.0)) {
                    Some(v) => put(n, &short(v)),
                    None => put(n, &v),
                }
                continue;
            }
            // Attributes that are no properties, from `<animate>`.
            let own = n.chars().any(|c| c.is_ascii_uppercase())
                || matches!(
                    n,
                    "points"
                        | "x1"
                        | "y1"
                        | "x2"
                        | "y2"
                        | "fx"
                        | "fy"
                        | "fr"
                        | "offset"
                        | "href"
                        | "dx"
                        | "dy"
                        | "rotate"
                        | "radius"
                        | "scale"
                        | "seed"
                        | "result"
                        | "values"
                        | "slope"
                        | "intercept"
                        | "amplitude"
                        | "exponent"
                        | "azimuth"
                        | "elevation"
                        | "k1"
                        | "k2"
                        | "k3"
                        | "k4"
                        | "divisor"
                        | "bias"
                        | "order"
                        | "gradientUnits"
                        | "text-rendering"
                        | "class"
                );
            match own {
                true => out.attrs.push((n.to_owned(), Some(v))),
                false => put(n, &v),
            }
        }
        // Older than `white-space`, and all a renderer may know.
        if matches!(e.tag.as_str(), "text" | "tspan" | "textPath") {
            let space = self.under(i, face, "white-space");
            let keep = matches!(space.as_str(), "pre" | "pre-wrap" | "break-spaces");
            if keep && e.attr("space") != Some("preserve") {
                let attr = ("space".to_owned(), Some("preserve".to_owned()));
                out.attrs.push(attr);
            }
        }
        if !style.is_empty() || e.attr("style").is_some() {
            let style = (!style.is_empty()).then_some(style);
            out.attrs.push(("style".to_owned(), style));
        }
        (!out.attrs.is_empty()).then_some(out)
    }
}

fn transform_name(tag: &str) -> &'static str {
    match tag {
        "linearGradient" | "radialGradient" => "gradientTransform",
        "pattern" => "patternTransform",
        _ => "transform",
    }
}

/// Where an element's attributes are in the text, from its name on.
fn attributes(e: &tree::El) -> Range<usize> {
    let end = e.attrs.iter().map(|a| a.at.end).max().unwrap_or(e.head);
    e.head..end.max(e.head)
}

/// An element's attributes with those of `d`.
fn written(e: &tree::El, text: &str, d: &Dress) -> String {
    let mut out = String::new();
    let new: BTreeMap<&str, &Option<String>> =
        d.attrs.iter().map(|a| (a.0.as_str(), &a.1)).collect();
    // Anything between the attributes that isn't one of them (declarations of namespaces).
    let all = attributes(e);
    let mut from = all.start;
    let mut attrs: Vec<&tree::Attr> = e.attrs.iter().collect();
    attrs.sort_by_key(|a| a.at.start);
    for a in attrs {
        out += &text[from..a.at.start];
        if !new.contains_key(a.name.as_str()) {
            out += &text[a.at.clone()];
        }
        from = a.at.end;
    }
    out += &text[from..all.end];
    for (n, v) in new {
        if let Some(v) = v {
            let v = v
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('"', "&quot;");
            let _ = write!(out, " {n}=\"{v}\"");
        }
    }
    out
}

/// What a `viewBox` or the size makes of an `<svg>`.
fn area(e: &tree::El, screen: Screen) -> Option<(f64, f64)> {
    let list = e.attr("viewBox").map(|v| {
        let v = svgtypes::NumberListParser::from(v).flatten();
        v.collect::<Vec<f64>>()
    });
    if let Some([_, _, w, h]) = list.as_deref() {
        return Some((*w, *h));
    }
    let unit = Unit::plain(screen);
    let get = |n: &str, whole: f64| length(e.attr(n)?, &unit.of(whole));
    Some((get("width", screen.width)?, get("height", screen.height)?))
}

fn screen(tree: &Tree) -> Screen {
    let none = Screen {
        width: 300.0,
        height: 150.0,
    };
    let Some(root) = tree.els.first() else {
        return none;
    };
    let unit = Unit::plain(none);
    let fixed = |n: &str| {
        root.attr(n)
            .filter(|v| !v.contains('%'))
            .and_then(|v| length(v, &unit))
    };
    let size = fixed("width")
        .zip(fixed("height"))
        .or_else(|| area(root, none));
    size.filter(|(w, h)| *w > 0.0 && *h > 0.0)
        .map_or(none, |(width, height)| Screen { width, height })
}

/// A shape as path data. `styled` finds a property, `num` a length.
fn figure(
    tree: &Tree,
    i: usize,
    styled: &dyn Fn(&str) -> Option<String>,
    num: &dyn Fn(&str) -> f64,
) -> Option<String> {
    let e = &tree.els[i];
    let ring = |cx: f64, cy: f64, rx: f64, ry: f64| {
        let (a, b) = (cx + rx, cx - rx);
        format!(
            "M{a} {cy}A{rx} {ry} 0 0 1 {cx} {}A{rx} {ry} 0 0 1 {b} {cy}A{rx} {ry} 0 0 1 {cx} {}A{rx} {ry} 0 0 1 {a} {cy}Z",
            cy + ry,
            cy - ry
        )
    };
    Some(match e.tag.as_str() {
        "path" => match styled("d") {
            Some(d) => d
                .split_once('(')?
                .1
                .trim_end_matches(')')
                .trim_matches([' ', '"', '\''])
                .to_owned(),
            None => e.attr("d")?.to_owned(),
        },
        "rect" => {
            let (x, y, w, h) = (num("x"), num("y"), num("width"), num("height"));
            format!("M{x} {y}H{}V{}H{x}Z", x + w, y + h)
        }
        "circle" => ring(num("cx"), num("cy"), num("r"), num("r")),
        "ellipse" => ring(num("cx"), num("cy"), num("rx"), num("ry")),
        "line" => format!("M{} {}L{} {}", num("x1"), num("y1"), num("x2"), num("y2")),
        "polyline" => format!("M{}", e.attr("points")?),
        "polygon" => format!("M{}Z", e.attr("points")?),
        _ => return None,
    })
}

/// A shape's outline from its attributes alone.
pub(crate) fn outline_of(tree: &Tree, i: usize) -> Option<String> {
    let e = &tree.els[i];
    let num = |n: &str| e.attr(n).and_then(|v| v.trim().parse().ok()).unwrap_or(0.0);
    figure(tree, i, &|_| None, &num)
}

/// How long it takes until everything that repeats is back where it was.
fn together(rounds: &[f64]) -> f64 {
    let long = rounds.iter().copied().fold(0.0, f64::max);
    let mut all: u64 = 1;
    for r in rounds {
        let r = ((r * 1000.0).round() as u64).max(1);
        let (mut a, mut b) = (all, r);
        while b > 0 {
            (a, b) = (b, a % b);
        }
        all = (all / a).saturating_mul(r);
        if all as f64 / 1000.0 > MAX_ROUND {
            // Never again soon: whole rounds of the longest.
            return long * (MAX_ROUND / long).floor().max(1.0);
        }
    }
    all as f64 / 1000.0
}
