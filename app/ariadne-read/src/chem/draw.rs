//! 把 CDXML 的树画成 SVG。长度的单位是磅，竖的从上往下。

use std::collections::HashMap;
use std::fmt::Write as _;

use crate::office::draw::picture_url;
use crate::office::xml::{El, Node, escape};

type P = [f64; 2];

pub struct Art {
    /// `None`：里面什么都没有。
    pub svg: Option<String>,
    pub lost: bool,
}

/// 图画多大：一磅画几个像素。
const SCALE: f64 = 2.0;
/// 图周围留的边，和最大有多大（磅）。
const EDGE: f64 = 14.0;
const WIDEST: f64 = 14_400.0;

fn add(a: P, b: P, k: f64) -> P {
    [a[0] + b[0] * k, a[1] + b[1] * k]
}

fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}

fn long(a: P) -> f64 {
    a[0].hypot(a[1])
}

/// 单位长的方向；两点重合的没有。
fn way(a: P, b: P) -> Option<P> {
    let d = sub(b, a);
    let n = long(d);
    (n > 1e-6).then(|| [d[0] / n, d[1] / n])
}

/// 顺着 `d` 看过去的右手边。
fn right(d: P) -> P {
    [-d[1], d[0]]
}

fn mid(a: P, b: P) -> P {
    [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
}

fn nums(s: &str) -> Vec<f64> {
    s.split_whitespace()
        .filter_map(|w| w.parse().ok())
        .filter(|v: &f64| v.is_finite() && v.abs() < 1e6)
        .collect()
}

fn point(e: &El, name: &str) -> Option<P> {
    let v = nums(e.at(name)?);
    Some([*v.first()?, *v.get(1)?])
}

/// 方框：左、上、右、下。
fn frame(e: &El, name: &str) -> Option<[f64; 4]> {
    let v = nums(e.at(name)?);
    let [a, b, c, d] = v[..] else { return None };
    Some([a.min(c), b.min(d), a.max(c), b.max(d)])
}

/// 首尾相连的几段，接成一圈。
fn ring(mut all: Vec<(P, P)>) -> Vec<P> {
    let Some((first, mut last)) = all.pop() else {
        return Vec::new();
    };
    let mut out = vec![first, last];
    while let Some(i) = all.iter().position(|s| s.0 == last || s.1 == last) {
        let (a, b) = all.swap_remove(i);
        last = if a == last { b } else { a };
        if last == first {
            break;
        }
        out.push(last);
    }
    out
}

/// 写成几个名字的，有没有这一个。
fn has(e: &El, name: &str, word: &str) -> bool {
    let v = e.at(name).unwrap_or_default();
    v.split_whitespace().any(|w| w.eq_ignore_ascii_case(word))
}

fn hidden(e: &El) -> bool {
    e.at("Visible")
        .is_some_and(|v| v.eq_ignore_ascii_case("no"))
}

/// 一层层的设定：自己没有写的，用外面的。
#[derive(Clone)]
struct Setting {
    line: f64,
    bold: f64,
    hash: f64,
    margin: f64,
    bond: f64,
    /// 双键两条线隔多远：键长的几分之几，或者几磅。
    space: f64,
    apart: Option<f64>,
    color: String,
    size: f64,
    font: String,
    lines: Option<f64>,
}

impl Setting {
    fn under(&self, e: &El, colors: &Colors) -> Setting {
        let n = |name: &str, old: f64| {
            let v = e.num(name).filter(|v| v.is_finite() && *v >= 0.0);
            v.unwrap_or(old)
        };
        let absolute = e.at("BondSpacingType") == Some("absolute");
        Setting {
            line: n("LineWidth", self.line).max(0.1),
            bold: n("BoldWidth", self.bold),
            hash: n("HashSpacing", self.hash).max(0.3),
            margin: n("MarginWidth", self.margin),
            bond: n("BondLength", self.bond),
            space: n("BondSpacing", self.space),
            apart: if absolute {
                e.num("BondSpacingAbs")
            } else {
                self.apart
            },
            color: e
                .at("color")
                .and_then(|c| colors.of(c))
                .unwrap_or_else(|| self.color.clone()),
            size: n("LabelSize", self.size).max(1.0),
            font: e.at("LabelFont").unwrap_or(&self.font).to_owned(),
            lines: self.lines,
        }
    }
}

struct Colors(Vec<String>);

impl Colors {
    fn read(root: &El) -> Colors {
        // 前两个写死的：黑和白。
        let mut all = vec!["#000000".to_owned(), "#ffffff".to_owned()];
        if let Some(t) = root.kid("colortable") {
            for c in t.all("color") {
                let v = ["r", "g", "b"].map(|n| {
                    let v = c.num(n).unwrap_or(0.0).clamp(0.0, 1.0);
                    (v * 255.0).round() as u8
                });
                all.push(format!("#{:02x}{:02x}{:02x}", v[0], v[1], v[2]));
            }
        }
        if all.len() == 2 {
            all.extend(["#ffffff".to_owned(), "#000000".to_owned()]);
        }
        Colors(all)
    }

    fn of(&self, i: &str) -> Option<String> {
        self.0.get(i.trim().parse::<usize>().ok()?).cloned()
    }
}

/// 一个原子：在哪儿，有没有写字。
struct Atom {
    at: P,
    /// 写着字的，字占了哪一块。
    label: Option<[f64; 4]>,
    near: Vec<P>,
}

struct Pen<'a> {
    out: String,
    colors: &'a Colors,
    fonts: &'a HashMap<String, String>,
    /// 画到了哪儿：左、上、右、下。
    seen: [f64; 4],
    back: String,
    lost: bool,
}

const DEEPEST: usize = 40;

/// 没有字的线和多边形怎么写。
fn path(points: &[P], closed: bool) -> String {
    let mut d = String::new();
    for (i, p) in points.iter().enumerate() {
        let c = if i == 0 { 'M' } else { 'L' };
        let _ = write!(d, "{c}{:.2} {:.2}", p[0], p[1]);
    }
    if closed {
        d.push('Z');
    }
    d
}

impl Pen<'_> {
    fn see(&mut self, p: P, r: f64) {
        self.seen = [
            self.seen[0].min(p[0] - r),
            self.seen[1].min(p[1] - r),
            self.seen[2].max(p[0] + r),
            self.seen[3].max(p[1] + r),
        ];
    }

    fn line(&mut self, points: &[P], width: f64, color: &str, more: &str) {
        for p in points {
            self.see(*p, width);
        }
        let _ = write!(
            self.out,
            "<path fill=\"none\" stroke=\"{color}\" stroke-width=\"{width:.2}\" {more} d=\"{}\"/>",
            path(points, false)
        );
    }

    fn shape(&mut self, points: &[P], fill: &str, stroke: &str, width: f64) {
        for p in points {
            self.see(*p, width);
        }
        let _ = write!(
            self.out,
            "<path fill=\"{fill}\" stroke=\"{stroke}\" stroke-width=\"{width:.2}\" \
             stroke-linejoin=\"round\" d=\"{}\"/>",
            path(points, true)
        );
    }

    fn all(&mut self, e: &El, set: &Setting, deep: usize) {
        if deep > DEEPEST {
            return;
        }
        let mut kids: Vec<&El> = e.kids.iter().collect();
        kids.sort_by(|a, b| {
            let z = |e: &El| e.num("Z").unwrap_or(0.0);
            z(a).total_cmp(&z(b))
        });
        for k in kids {
            self.one(k, set, deep);
        }
    }

    fn one(&mut self, e: &El, set: &Setting, deep: usize) {
        if hidden(e) || e.at("SupersededBy").is_some_and(|s| s != "0") {
            return;
        }
        match &*e.name {
            "fragment" => self.fragment(e, set, deep),
            "group" | "page" | "bracketedgroup" | "scheme" | "step" => {
                let set = set.under(e, self.colors);
                self.all(e, &set, deep + 1);
            }
            "t" => self.text(e, set, None),
            "graphic" => self.graphic(e, &set.under(e, self.colors)),
            "arrow" => self.arrow(e, &set.under(e, self.colors)),
            "curve" => self.curve(e, &set.under(e, self.colors)),
            "embeddedobject" => self.picture(e),
            "altgroup" => {
                let own = set.under(e, self.colors);
                for name in ["TextFrame", "GroupFrame"] {
                    if let Some([a, b, c, d]) = frame(e, name) {
                        let all = [[a, b], [c, b], [c, d], [a, d]];
                        self.shape(&all, "none", &own.color, own.line);
                    }
                }
                self.all(e, &own, deep + 1);
            }
            "table" => {
                let own = set.under(e, self.colors);
                for k in e.all("page") {
                    let at = frame(k, "BoundsInParent").or_else(|| frame(k, "BoundingBox"));
                    if let Some([a, b, c, d]) = at {
                        let all = [[a, b], [c, b], [c, d], [a, d]];
                        self.shape(&all, "none", &own.color, own.line);
                    }
                }
                self.all(e, &own, deep + 1);
            }
            "tlcplate" => self.plate(e, &set.under(e, self.colors)),
            "chemicalproperty" | "colortable" | "fonttable" | "s" | "border" | "unknown" | ""
            | "bracketattachment" | "crossingbond" | "geometry" | "constraint" | "represent"
            | "objecttag" | "annotation" | "templategrid" | "splitter" | "regnum"
            // 连同键一起画了。
            | "ColoredMolecularArea" => {}
            _ => self.lost = true,
        }
    }

    // ———— 分子 ————

    fn fragment(&mut self, e: &El, set: &Setting, deep: usize) {
        let set = set.under(e, self.colors);
        let mut atoms: HashMap<&str, Atom> = HashMap::new();
        for n in e.all("n") {
            let (Some(id), Some(at)) = (n.at("id"), point(n, "p")) else {
                continue;
            };
            let own = set.under(n, self.colors);
            let shown = n
                .kid("t")
                .filter(|t| !hidden(t) && !t.words().trim().is_empty());
            let label = match shown {
                Some(t) => self.taken(t, &own, at),
                None if n.kid("t").is_none() => {
                    symbol(n).and_then(|s| self.taken(&labelled(s), &own, at))
                }
                None => None,
            };
            atoms.insert(
                id,
                Atom {
                    at,
                    label,
                    near: Vec::new(),
                },
            );
        }
        let bonds: Vec<&El> = {
            let mut all: Vec<&El> = e.all("b").filter(|b| !hidden(b)).collect();
            all.sort_by(|a, b| {
                let z = |e: &El| e.num("Z").unwrap_or(0.0);
                z(a).total_cmp(&z(b))
            });
            all
        };
        let ends = |b: &El| -> Option<(String, String)> {
            Some((b.at("B")?.to_owned(), b.at("E")?.to_owned()))
        };
        let mut placed: HashMap<&str, (P, P)> = HashMap::new();
        for b in &bonds {
            let Some((x, y)) = ends(b) else { continue };
            let (Some(p), Some(q)) = (
                atoms.get(x.as_str()).map(|a| a.at),
                atoms.get(y.as_str()).map(|a| a.at),
            ) else {
                continue;
            };
            if let Some(a) = atoms.get_mut(x.as_str()) {
                a.near.push(q);
            }
            if let Some(a) = atoms.get_mut(y.as_str()) {
                a.near.push(p);
            }
            if let Some(id) = b.at("id") {
                placed.insert(id, (p, q));
            }
        }
        for a in e.all("ColoredMolecularArea") {
            let own = a.at("BasisObjects").unwrap_or("").split_whitespace();
            let own = own.filter_map(|id| placed.get(id).copied()).collect();
            if let Some(fill) = a.at("bgcolor").and_then(|c| self.colors.of(c)) {
                self.shape(&ring(own), &fill, "none", 0.0);
            }
        }
        let mut done: Vec<&str> = Vec::new();
        for b in &bonds {
            let Some((x, y)) = ends(b) else { continue };
            let (Some(p), Some(q)) = (atoms.get(x.as_str()), atoms.get(y.as_str())) else {
                continue;
            };
            let own = set.under(b, self.colors);
            // 从别的键上面跨过去：下面那条在这儿断开。
            for under in b.at("CrossingBonds").unwrap_or("").split_whitespace() {
                if done.contains(&under)
                    && let Some((c, d)) = placed.get(under)
                    && let (Some(x), Some(w)) = (cross(p.at, q.at, *c, *d), way(p.at, q.at))
                {
                    let r = own.margin.max(own.line * 2.0);
                    let back = self.back.clone();
                    let ends = [add(x, w, -r), add(x, w, r)];
                    self.line(&ends, own.line + own.margin * 2.0, &back, "");
                }
            }
            done.extend(b.at("id"));
            self.bond(b, p, q, &own);
        }
        for n in e.all("n").filter(|n| !hidden(n)) {
            self.atom(n, &set.under(n, self.colors), deep);
        }
        for k in &e.kids {
            if !matches!(&*k.name, "n" | "b") {
                self.one(k, &set, deep + 1);
            }
            for t in k.all("objecttag").filter(|t| !hidden(t)) {
                if &*k.name == "b" {
                    self.all_text(t, &set);
                }
            }
        }
    }

    fn all_text(&mut self, e: &El, set: &Setting) {
        for t in e.all("t").filter(|t| !hidden(t)) {
            self.text(t, set, None);
        }
    }

    fn atom(&mut self, n: &El, set: &Setting, deep: usize) {
        let Some(p) = point(n, "p") else { return };
        self.see(p, set.line);
        let shown = n.kid("t");
        if let Some(t) = shown {
            if !hidden(t) {
                self.text(t, set, Some(p));
            }
        } else if let Some(s) = symbol(n) {
            self.text(&labelled(s), set, Some(p));
        }
        match n.at("NodeType") {
            Some("ExternalConnectionPoint") if deep < DEEPEST => {
                let kind = n.at("ExternalConnectionType").unwrap_or("Diamond");
                let r = set.bold.max(1.0) * 1.1;
                match kind {
                    "Star" | "Wavy" | "Unspecified" => {}
                    "PolymerBead" => self.circle(p, r * 1.5, &set.color, "none", 0.0),
                    _ => {
                        let all = [[0.0, -r], [r, 0.0], [0.0, r], [-r, 0.0]];
                        let all = all.map(|d| add(p, d, 1.0));
                        self.shape(&all, &set.color, "none", 0.0);
                    }
                }
            }
            Some("MultiAttachment" | "VariableAttachment") => {
                let r = set.line * 1.5;
                let all = [[-1.0, -1.0], [1.0, 1.0]].map(|d| add(p, d, r));
                self.line(&all, set.line, &set.color, "");
                let all = [[-1.0, 1.0], [1.0, -1.0]].map(|d| add(p, d, r));
                self.line(&all, set.line, &set.color, "");
            }
            _ => {}
        }
        for t in n.all("objecttag").filter(|t| !hidden(t)) {
            self.all_text(t, set);
        }
    }

    fn circle(&mut self, c: P, r: f64, fill: &str, stroke: &str, width: f64) {
        self.see(c, r + width);
        let _ = write!(
            self.out,
            "<circle cx=\"{:.2}\" cy=\"{:.2}\" r=\"{r:.2}\" fill=\"{fill}\" stroke=\"{stroke}\" \
             stroke-width=\"{width:.2}\"/>",
            c[0], c[1]
        );
    }

    fn bond(&mut self, b: &El, x: &Atom, y: &Atom, set: &Setting) {
        let Some(d) = way(x.at, y.at) else { return };
        let full = long(sub(y.at, x.at));
        // 有字的那头缩回来一点，别画进字里。
        let cut = |a: &Atom, d: P| {
            a.label.map_or(0.0, |r| {
                let gap = set.margin * 0.6;
                let out = |i: usize| {
                    let edge = if d[i] > 0.0 {
                        r[i + 2] + gap - a.at[i]
                    } else {
                        a.at[i] - r[i] + gap
                    };
                    edge.max(0.0) / d[i].abs().max(1e-6)
                };
                out(0).min(out(1)).min(full * 0.6)
            })
        };
        let p = add(x.at, d, cut(x, d));
        let q = add(y.at, d, -cut(y, d));
        let side = right(d);
        let step = set.apart.unwrap_or(full * set.space / 100.0);
        let shown = b.at("Display").unwrap_or("Solid");
        let second = b.at("Display2").unwrap_or("Solid");
        let order = b.at("Order").unwrap_or("1");
        match order {
            "2" | "1.5" | "2.5" => {
                let place = b.at("DoublePosition").map_or_else(
                    || self.lean(x, y, d),
                    |p| match p {
                        "Right" => 1.0,
                        "Left" => -1.0,
                        _ => 0.0,
                    },
                );
                let other = if order == "2" { second } else { "Dash" };
                if place == 0.0 {
                    self.stroke([p, q].map(|a| add(a, side, step / 2.0)), shown, set);
                    self.stroke([p, q].map(|a| add(a, side, -step / 2.0)), other, set);
                } else {
                    self.stroke([p, q], shown, set);
                    let side = [side[0] * place, side[1] * place];
                    let trim = |a: &Atom, d: P| {
                        if a.label.is_some() {
                            return 0.0;
                        }
                        // 这一侧还有别的键，里面那条就缩到两条键夹角的平分线上。
                        let near = a.near.iter().filter_map(|n| way(a.at, *n));
                        let near = near.filter(|n| n[0] * side[0] + n[1] * side[1] > 0.1);
                        let angle = near
                            .map(|n| (n[0] * d[0] + n[1] * d[1]).clamp(-1.0, 1.0).acos())
                            .fold(f64::MAX, f64::min);
                        if angle > 3.0 {
                            return 0.0;
                        }
                        (step / (angle / 2.0).tan()).clamp(0.0, full * 0.35)
                    };
                    let back = [-d[0], -d[1]];
                    let inner = [
                        add(add(p, side, step), d, trim(x, d)),
                        add(add(q, side, step), d, -trim(y, back)),
                    ];
                    self.stroke(inner, other, set);
                }
            }
            "3" | "3.5" => {
                for k in [0.0, 1.0, -1.0] {
                    let kind = if k == 0.0 { shown } else { second };
                    self.stroke([p, q].map(|a| add(a, side, step * k)), kind, set);
                }
            }
            "4" => {
                for k in [-1.5, -0.5, 0.5, 1.5] {
                    self.stroke([p, q].map(|a| add(a, side, step * k * 0.8)), shown, set);
                }
            }
            "0.5" | "hydrogen" | "threecenter" if shown == "Solid" => {
                self.stroke([p, q], "Dash", set);
            }
            "dative" => {
                let size = set.line * 8.0;
                self.stroke([p, add(q, d, -size * 0.6)], shown, set);
                let base = add(q, d, -size);
                let all = [
                    q,
                    add(base, side, size * 0.35),
                    add(base, side, -size * 0.35),
                ];
                self.shape(&all, &set.color, "none", 0.0);
            }
            "ionic" => {}
            _ => self.stroke([p, q], shown, set),
        }
    }

    /// 没有说双键偏哪边的：邻居多的那边；一头是末端的居中。
    fn lean(&self, x: &Atom, y: &Atom, d: P) -> f64 {
        if x.near.len() < 2 || y.near.len() < 2 {
            return 0.0;
        }
        let side = right(d);
        let score: f64 = [x, y]
            .iter()
            .flat_map(|a| a.near.iter().filter_map(|n| way(a.at, *n)))
            .map(|n| n[0] * side[0] + n[1] * side[1])
            .filter(|v| v.abs() > 0.1)
            .map(f64::signum)
            .sum();
        if score < 0.0 { -1.0 } else { 1.0 }
    }

    /// 键里的一条线。
    fn stroke(&mut self, [p, q]: [P; 2], kind: &str, set: &Setting) {
        let Some(d) = way(p, q) else { return };
        let side = right(d);
        let n = long(sub(q, p));
        let color = set.color.clone();
        let wide = set.bold * 0.75;
        let dash = |a: f64, b: f64| format!("stroke-dasharray=\"{a:.2} {b:.2}\"");
        let hash = set.hash.max(set.line * 1.5);
        match kind {
            "Bold" => self.line(&[p, q], set.bold, &color, ""),
            "Dash" => self.line(&[p, q], set.line, &color, &dash(hash, hash)),
            "Dot" => self.line(&[p, q], set.line, &color, &dash(set.line, hash)),
            "DashDot" => {
                let l = set.line;
                let more = format!("stroke-dasharray=\"{hash:.2} {hash:.2} {l:.2} {hash:.2}\"");
                self.line(&[p, q], l, &color, &more);
            }
            "Hash" | "WedgedHashBegin" | "WedgedHashEnd" => {
                let steps = (n / hash).floor().clamp(1.0, 500.0);
                for i in 0..=steps as usize {
                    let t = i as f64 / steps;
                    let half = match kind {
                        "Hash" => wide * 0.7,
                        "WedgedHashBegin" => wide * t.max(0.08),
                        _ => wide * (1.0 - t).max(0.08),
                    };
                    let at = add(p, d, n * t);
                    let ends = [add(at, side, half), add(at, side, -half)];
                    self.line(&ends, set.line, &color, "");
                }
            }
            "WedgeBegin" | "WedgeEnd" | "HollowWedgeBegin" | "HollowWedgeEnd" => {
                let (thin, thick) = if kind.ends_with("Begin") {
                    (p, q)
                } else {
                    (q, p)
                };
                let all = [thin, add(thick, side, wide), add(thick, side, -wide)];
                if kind.starts_with('H') {
                    self.shape(&all, "none", &color, set.line);
                } else {
                    self.shape(&all, &color, "none", 0.0);
                }
            }
            "Wavy" | "WavyWedgeBegin" | "WavyWedgeEnd" => {
                let turns = (n / (set.bold * 1.2).max(1.0)).round().clamp(2.0, 400.0);
                let count = turns as usize * 8;
                let all: Vec<P> = (0..=count)
                    .map(|i| {
                        let t = i as f64 / count as f64;
                        let k = match kind {
                            "WavyWedgeBegin" => t,
                            "WavyWedgeEnd" => 1.0 - t,
                            _ => 0.6,
                        };
                        let s = (t * turns * std::f64::consts::PI).sin();
                        add(add(p, d, n * t), side, s * k * wide)
                    })
                    .collect();
                self.line(&all, set.line, &color, "");
            }
            _ => self.line(&[p, q], set.line, &color, ""),
        }
    }

    // ———— 文字 ————

    /// 一段段样子不同的字。
    fn runs(&self, e: &El, own: &Setting) -> Vec<Run> {
        let mut runs: Vec<Run> = Vec::new();
        for s in e.all("s") {
            let font = s.at("font").unwrap_or(&own.font);
            let family = self.fonts.get(font).map_or("Arial", String::as_str);
            let face = s.num("face").unwrap_or(0.0) as u32;
            runs.push(Run {
                family: family.to_owned(),
                face,
                size: s.num("size").filter(|v| *v > 0.0).unwrap_or(own.size),
                color: s
                    .at("color")
                    .and_then(|c| self.colors.of(c))
                    .unwrap_or_else(|| own.color.clone()),
                text: s.words(),
            });
        }
        let text = e.words();
        if runs.is_empty() && !text.trim().is_empty() {
            runs.push(Run {
                family: self.fonts.get(&own.font).cloned().unwrap_or("Arial".into()),
                face: 0,
                size: own.size,
                color: own.color.clone(),
                text,
            });
        }
        runs
    }

    /// 原子上的字占了哪一块：左、上、右、下。
    fn taken(&self, t: &El, set: &Setting, home: P) -> Option<[f64; 4]> {
        let runs = self.runs(t, &set.under(t, self.colors));
        let size = runs.iter().fold(0.0f64, |a, r| a.max(r.size));
        let mut scrap = String::new();
        let first = lines(&runs).into_iter().next()?;
        let wide: f64 = first.iter().map(|r| r.write(&mut scrap)).sum();
        let at = point(t, "p").unwrap_or([home[0] - size * 0.36, home[1] + size * 0.36]);
        let area = frame(t, "BoundingBox");
        let left = match t.at("Justification").or(t.at("LabelJustification")) {
            Some("Right") => area.map_or(at[0], |a| a[2]) - wide,
            Some("Center") => area.map_or(at[0], |a| (a[0] + a[2]) / 2.0) - wide / 2.0,
            _ => at[0],
        };
        Some([left, at[1] - size * 0.74, left + wide, at[1] + size * 0.02])
    }

    /// `home`：写在原子上的，原子在哪儿。
    fn text(&mut self, e: &El, set: &Setting, home: Option<P>) {
        let own = set.under(e, self.colors);
        let runs = self.runs(e, &own);
        if runs.is_empty() {
            return;
        }
        let size = runs.iter().fold(0.0f64, |a, r| a.max(r.size));
        let kind = e
            .at("Justification")
            .or_else(|| e.at("LabelJustification").filter(|_| home.is_some()))
            .or_else(|| e.at("CaptionJustification").filter(|_| home.is_none()))
            .unwrap_or("Left");
        let area = frame(e, "BoundingBox");
        // 原子的字，第一个字母正对着原子。
        let plain = home.map(|p| add(p, [-size * 0.36, size * 0.36], 1.0));
        let Some(at) = point(e, "p")
            .or(plain)
            .or(area.map(|a| [a[0], a[1] + size]))
        else {
            return;
        };
        let (x, anchor) = match kind {
            "Right" => (area.map_or(at[0], |a| a[2]), "end"),
            "Center" => (area.map_or(at[0], |a| (a[0] + a[2]) / 2.0), "middle"),
            _ => (at[0], "start"),
        };
        let step = e
            .num("LineHeight")
            .or(set.lines)
            .filter(|v| *v > 1.0)
            .unwrap_or(size * 1.15);
        let turn = e.num("RotationAngle").unwrap_or(0.0);
        let turn = if turn.abs() > 720.0 {
            turn / 65536.0
        } else {
            turn
        };
        if turn != 0.0 {
            let _ = write!(
                self.out,
                "<g transform=\"rotate({turn:.2} {:.2} {:.2})\">",
                at[0], at[1]
            );
        }
        let mut y = at[1];
        for line in lines(&runs) {
            let mut spans = String::new();
            let mut wide = 0.0;
            for r in &line {
                wide += r.write(&mut spans);
            }
            if !spans.is_empty() {
                let halo = if home.is_some() {
                    // 别的键从字下面穿过时，字的周围留白。
                    format!(
                        "stroke=\"{}\" stroke-width=\"{:.2}\" paint-order=\"stroke\" stroke-linejoin=\"round\"",
                        self.back,
                        set.margin.min(size * 0.25)
                    )
                } else {
                    String::new()
                };
                let _ = write!(
                    self.out,
                    "<text x=\"{x:.2}\" y=\"{y:.2}\" text-anchor=\"{anchor}\" xml:space=\"preserve\" {halo}>{spans}</text>"
                );
                let left = match anchor {
                    "end" => x - wide,
                    "middle" => x - wide / 2.0,
                    _ => x,
                };
                self.see([left, y - size * 0.8], 0.0);
                self.see([left + wide, y + size * 0.25], 0.0);
            }
            y += step;
        }
        if turn != 0.0 {
            self.out.push_str("</g>");
        }
    }

    // ———— 图形 ————

    fn graphic(&mut self, e: &El, set: &Setting) {
        let v = nums(e.at("BoundingBox").unwrap_or(""));
        let [ax, ay, bx, by] = v[..] else { return };
        let (a, b) = ([ax, ay], [bx, by]);
        let flat = [ax.min(bx), ay.min(by), ax.max(bx), ay.max(by)];
        let color = set.color.clone();
        match e.at("GraphicType").unwrap_or("") {
            "Line" => {
                if e.at("ArrowType").is_some_and(|t| t != "NoHead") {
                    self.arrow(e, set);
                } else {
                    self.ruled(&[b, a], e, set);
                }
            }
            "Arc" => {
                if e.at("ArrowType").is_some_and(|t| t != "NoHead") {
                    self.arrow(e, set);
                } else {
                    let all = arc(b, a, e.num("AngularSize").unwrap_or(90.0));
                    self.ruled(&all, e, set);
                }
            }
            "Rectangle" => {
                let own = |w: &str| has(e, "RectangleType", w);
                let [l, t, r, d] = flat;
                let radius = if own("RoundEdge") {
                    let k = e.num("CornerRadius").unwrap_or(600.0) / 100.0;
                    (k * set.line).min((r - l) / 2.0).min((d - t) / 2.0)
                } else {
                    0.0
                };
                let look = self.look(
                    e,
                    own("Shaded"),
                    own("Filled"),
                    own("Bold"),
                    own("Dashed"),
                    set,
                );
                if own("Shadow") {
                    // 只在右边和下面露出来，框里仍旧是空的。
                    let k = e.num("ShadowSize").unwrap_or(400.0) / 100.0;
                    let k = (k * set.line).clamp(0.0, 1e4);
                    let (x, y) = (r + k, d + k);
                    let shade = if radius > 0.0 {
                        let round = format!("A{radius:.2} {radius:.2} 0 0");
                        format!(
                            "M{r:.2} {:.2}L{x:.2} {:.2}V{:.2}{round} 1 {:.2} {y:.2}H{:.2}L{:.2} {d:.2}H{:.2}{round} 0 {r:.2} {:.2}Z",
                            t + radius,
                            t + radius + k,
                            y - radius,
                            x - radius,
                            l + radius + k,
                            l + radius,
                            r - radius,
                            d - radius,
                        )
                    } else {
                        format!(
                            "M{r:.2} {:.2}H{x:.2}V{y:.2}H{:.2}V{d:.2}H{r:.2}Z",
                            t + k,
                            l + k
                        )
                    };
                    let _ = write!(self.out, "<path fill=\"{color}\" d=\"{shade}\"/>");
                }
                self.see([l, t], set.line);
                self.see([r, d], set.line * 5.0);
                let _ = write!(
                    self.out,
                    "<rect x=\"{l:.2}\" y=\"{t:.2}\" width=\"{:.2}\" height=\"{:.2}\" rx=\"{radius:.2}\" {look}/>",
                    r - l,
                    d - t
                );
            }
            "Oval" => {
                let own = |w: &str| has(e, "OvalType", w);
                let look = self.look(
                    e,
                    own("Shaded"),
                    own("Filled"),
                    own("Bold"),
                    own("Dashed"),
                    set,
                );
                let axes = (
                    point(e, "Center3D"),
                    point(e, "MajorAxisEnd3D"),
                    point(e, "MinorAxisEnd3D"),
                );
                let (c, rx, ry, turn) = match axes {
                    (Some(c), Some(m), n) => {
                        let rx = long(sub(m, c));
                        let ry = n.map_or(rx, |n| long(sub(n, c)));
                        let d = sub(m, c);
                        (
                            c,
                            rx,
                            if own("Circle") { rx } else { ry },
                            d[1].atan2(d[0]).to_degrees(),
                        )
                    }
                    // 圆：一头是圆心，一头在圆上。
                    _ if own("Circle") => {
                        let r = long(sub(a, b));
                        (b, r, r, 0.0)
                    }
                    _ => (
                        mid(a, b),
                        (flat[2] - flat[0]) / 2.0,
                        (flat[3] - flat[1]) / 2.0,
                        0.0,
                    ),
                };
                self.see(c, rx.max(ry));
                let _ = write!(
                    self.out,
                    "<ellipse cx=\"{:.2}\" cy=\"{:.2}\" rx=\"{rx:.2}\" ry=\"{ry:.2}\" \
                     transform=\"rotate({turn:.2} {:.2} {:.2})\" {look}/>",
                    c[0], c[1], c[0], c[1]
                );
            }
            "Bracket" => self.bracket(e, a, b, flat, set),
            "Symbol" => self.sign(e, a, b, set),
            "Orbital" => self.orbital(e, a, b, set),
            _ => self.lost = true,
        }
    }

    /// 填什么、描什么。
    fn look(
        &self,
        e: &El,
        shaded: bool,
        filled: bool,
        bold: bool,
        dashed: bool,
        set: &Setting,
    ) -> String {
        let kind = |w: &str| has(e, "FillType", w);
        let (fill, more) = if filled || kind("Solid") {
            (set.color.as_str(), "")
        } else if shaded || kind("Shaded") || kind("Gradient") {
            (set.color.as_str(), "fill-opacity=\"0.25\"")
        } else {
            ("none", "")
        };
        let wide = if bold { set.bold } else { set.line };
        let dash = if dashed || has(e, "LineType", "Dashed") {
            format!("stroke-dasharray=\"{0:.2} {0:.2}\"", set.hash)
        } else {
            String::new()
        };
        format!(
            "fill=\"{fill}\" {more} stroke=\"{}\" stroke-width=\"{wide:.2}\" {dash}",
            set.color
        )
    }

    /// 一条线，照它写的虚实和粗细。
    fn ruled(&mut self, all: &[P], e: &El, set: &Setting) {
        let own = |w: &str| has(e, "LineType", w);
        let wide = if own("Bold") { set.bold } else { set.line };
        let color = set.color.clone();
        if own("Wavy") && all.len() == 2 {
            self.stroke([all[0], all[1]], "Wavy", set);
            return;
        }
        let dash = if own("Dashed") {
            format!("stroke-dasharray=\"{0:.2} {0:.2}\"", set.hash)
        } else {
            String::new()
        };
        self.line(all, wide, &color, &dash);
    }

    fn arrow(&mut self, e: &El, set: &Setting) {
        // 老的写法里方框的两头就是箭头的头和尾。
        let v = nums(e.at("BoundingBox").unwrap_or(""));
        let old = |i: usize| Some([*v.get(i)?, *v.get(i + 1)?]);
        let head = point(e, "Head3D").or_else(|| old(0));
        let tail = point(e, "Tail3D").or_else(|| old(2));
        let (Some(head), Some(tail)) = (head, tail) else {
            return;
        };
        let was = |w: &str| has(e, "ArrowType", w);
        let mut front = e.at("ArrowheadHead").unwrap_or("None").to_owned();
        let mut back = e.at("ArrowheadTail").unwrap_or("None").to_owned();
        let mut kind = e.at("ArrowheadType").unwrap_or("Solid").to_owned();
        let mut apart = e.num("ArrowShaftSpacing").unwrap_or(0.0) / 100.0 * set.line;
        if e.at("ArrowType").is_some() {
            if was("FullHead") || was("Hollow") || was("RetroSynthetic") || was("Resonance") {
                "Full".clone_into(&mut front);
            }
            if was("HalfHead") {
                "HalfLeft".clone_into(&mut front);
            }
            if was("Resonance") {
                "Full".clone_into(&mut back);
            }
            if was("Equilibrium") {
                "HalfLeft".clone_into(&mut front);
                "HalfLeft".clone_into(&mut back);
                apart = set.line * 4.0;
            }
            if was("Hollow") {
                "Hollow".clone_into(&mut kind);
                apart = set.line * 8.0;
            }
            if was("RetroSynthetic") {
                "Angle".clone_into(&mut kind);
                apart = set.line * 5.0;
            }
        }
        let k = |name: &str, plain: f64| {
            let v = e.num(name).filter(|v| *v > 0.0 && *v < 20_000.0);
            v.unwrap_or(plain) / 100.0 * set.line
        };
        let size = Head {
            long: k("HeadSize", 1000.0),
            neck: k("ArrowheadCenterSize", 875.0),
            half: k("ArrowheadWidth", 250.0),
        };
        let angle = e.num("AngularSize").unwrap_or(0.0);
        let curved = angle.abs() > 0.5 && angle.abs() < 359.5;
        let all = if curved {
            arc(tail, head, angle)
        } else {
            vec![tail, head]
        };
        let color = set.color.clone();
        let n = all.len();
        let (Some(to), Some(from)) = (way(all[n - 2], all[n - 1]), way(all[1], all[0])) else {
            return;
        };
        if kind == "Hollow" && !curved {
            self.block(tail, head, &size, apart.max(set.line * 4.0), set);
        } else if apart > 0.0 && !curved {
            // 两条杆：可逆的一来一回，逆合成的是一个尖角。
            let side = right(to);
            let half = apart / 2.0;
            if kind == "Angle" {
                let cut = size.long * half / size.half.max(half);
                for s in [half, -half] {
                    let ends = [add(tail, side, s), add(add(head, side, s), to, -cut)];
                    self.ruled(&ends, e, set);
                }
                self.head(head, to, &front, &kind, &size, set);
            } else {
                // 平衡偏向一边的，另一根短一些。
                let ratio = e.num("ArrowEquilibriumRatio").unwrap_or(100.0) / 100.0;
                let short = |k: f64| (1.0 - 1.0 / k.max(1.0)) / 2.0 * long(sub(head, tail));
                let (a, b) = if ratio >= 1.0 {
                    (0.0, short(ratio))
                } else {
                    (short(1.0 / ratio.max(0.05)), 0.0)
                };
                let up = [
                    add(add(tail, side, -half), to, a),
                    add(add(head, side, -half), to, -a),
                ];
                let down = [
                    add(add(head, side, half), to, -b),
                    add(add(tail, side, half), to, b),
                ];
                self.ruled(&up, e, set);
                self.head(up[1], to, &front, &kind, &size, set);
                self.ruled(&down, e, set);
                self.head(down[1], from, &back, &kind, &size, set);
            }
        } else {
            let cut = |on: &str| {
                if on == "Full" && kind != "Angle" {
                    size.neck * 0.8
                } else {
                    0.0
                }
            };
            let mut all = all;
            all[n - 1] = add(all[n - 1], to, -cut(&front));
            all[0] = add(all[0], from, -cut(&back));
            self.ruled(&all, e, set);
            self.head(head, to, &front, &kind, &size, set);
            self.head(tail, from, &back, &kind, &size, set);
        }
        let center = arc_mid(tail, head, if curved { angle } else { 0.0 });
        if has(e, "NoGo", "Cross") || was("NoGo") {
            let r = size.half * 2.0;
            for d in [[1.0, 1.0], [1.0, -1.0]] {
                let ends = [add(center, d, r), add(center, d, -r)];
                self.line(&ends, set.line, &color, "");
            }
        } else if has(e, "NoGo", "Hash") {
            let d = [0.5, -1.0];
            for s in [-1.0, 1.0] {
                let c = add(center, to, s * set.line * 1.6);
                let ends = [add(c, d, size.half * 2.0), add(c, d, -size.half * 2.0)];
                self.line(&ends, set.line, &color, "");
            }
        }
        if has(e, "Dipole", "yes") || was("Dipole") {
            let c = add(tail, from, -size.long * 0.6);
            let side = right(to);
            let ends = [add(c, side, size.half), add(c, side, -size.half)];
            self.line(&ends, set.line, &color, "");
        }
    }

    /// 一个箭头：尖在 `at`，朝着 `d`。
    fn head(&mut self, at: P, d: P, on: &str, kind: &str, size: &Head, set: &Setting) {
        let side = right(d);
        let base = add(at, d, -size.long);
        let neck = add(at, d, -size.neck);
        let (l, r) = (add(base, side, -size.half), add(base, side, size.half));
        let color = set.color.clone();
        let all: &[P] = match on {
            "Full" => &[l, at, r, neck],
            "HalfLeft" => &[l, at, neck],
            "HalfRight" => &[r, at, neck],
            _ => return,
        };
        if kind == "Angle" {
            let open = &all[..all.len() - 1];
            self.line(open, set.line, &color, "stroke-linejoin=\"miter\"");
        } else {
            self.shape(all, &color, "none", 0.0);
        }
    }

    /// 空心的大箭头。
    fn block(&mut self, tail: P, head: P, size: &Head, wide: f64, set: &Setting) {
        let Some(d) = way(tail, head) else { return };
        let side = right(d);
        let half = wide / 2.0;
        let tip = size.long.max(wide).min(long(sub(head, tail)));
        let base = add(head, d, -tip);
        let out = (half * 2.0).max(size.half + half);
        let all = [
            add(tail, side, half),
            add(base, side, half),
            add(base, side, out),
            head,
            add(base, side, -out),
            add(base, side, -half),
            add(tail, side, -half),
        ];
        let color = set.color.clone();
        self.shape(&all, "none", &color, set.line);
    }

    fn bracket(&mut self, e: &El, a: P, b: P, flat: [f64; 4], set: &Setting) {
        let kind = e.at("BracketType").unwrap_or("Square");
        let lip = e.num("LipSize").unwrap_or(0.0);
        let color = set.color.clone();
        if kind.ends_with("Pair") {
            let [l, t, r, d] = flat;
            let name = kind.trim_end_matches("Pair");
            self.half([l, d], [l, t], name, lip, &color, set);
            self.half([r, t], [r, d], name, lip, &color, set);
        } else {
            let name = kind.trim_end_matches('R');
            self.half(a, b, name, lip, &color, set);
        }
    }

    /// 半个括号：从 `a` 到 `b`，钩朝右手边。
    fn half(&mut self, a: P, b: P, name: &str, lip: f64, color: &str, set: &Setting) {
        let Some(d) = way(a, b) else { return };
        let side = right(d);
        let n = long(sub(b, a));
        let lip = if lip > 0.0 {
            n * lip / 100.0
        } else {
            (n * 0.12).min(6.0)
        };
        self.see(a, lip);
        self.see(b, lip);
        let at = |t: f64, s: f64| add(add(a, d, n * t), side, lip * s);
        let own = match name {
            "Round" => {
                let (p, q, r, s) = (at(0.0, 1.0), at(0.25, -0.33), at(0.75, -0.33), at(1.0, 1.0));
                format!(
                    "M{:.2} {:.2}C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}",
                    p[0], p[1], q[0], q[1], r[0], r[1], s[0], s[1]
                )
            }
            "Curly" => {
                let mut o = String::new();
                let k = lip / n;
                let all = [
                    at(0.0, 1.0),
                    at(0.0, 0.5),
                    at(k * 0.5, 0.5),
                    at(0.5 - k * 0.5, 0.5),
                    at(0.5, 0.5),
                    at(0.5, 0.0),
                    at(0.5, 0.5),
                    at(0.5 + k * 0.5, 0.5),
                    at(1.0 - k * 0.5, 0.5),
                    at(1.0, 0.5),
                    at(1.0, 1.0),
                ];
                for (c, i) in [
                    ("M", 0),
                    ("Q", 1),
                    (" ", 2),
                    ("L", 3),
                    ("Q", 4),
                    (" ", 5),
                    ("Q", 6),
                    (" ", 7),
                    ("L", 8),
                    ("Q", 9),
                    (" ", 10),
                ] {
                    let _ = write!(o, "{c}{:.2} {:.2}", all[i][0], all[i][1]);
                }
                o
            }
            _ => path(&[at(0.0, 1.0), a, b, at(1.0, 1.0)], false),
        };
        let _ = write!(
            self.out,
            "<path fill=\"none\" stroke=\"{color}\" stroke-width=\"{:.2}\" d=\"{own}\"/>",
            set.line
        );
    }

    /// 电荷、孤对电子之类的小记号。
    fn sign(&mut self, e: &El, a: P, b: P, set: &Setting) {
        let c = mid(a, b);
        let color = set.color.clone();
        let r = (set.size * 0.28).max(1.0);
        let dot = (set.line * 1.2).max(0.7);
        let bar = |s: &mut Self, d: P| {
            let ends = [add(c, d, r * 0.6), add(c, d, -r * 0.6)];
            s.line(&ends, set.line, &color, "");
        };
        let kind = e.at("SymbolType").unwrap_or("");
        match kind {
            "LonePair" => {
                let d = way(a, b).unwrap_or([1.0, 0.0]);
                for k in [-1.0, 1.0] {
                    self.circle(add(c, d, k * set.size * 0.16), dot, &color, "none", 0.0);
                }
            }
            "LonePairBar" => {
                let d = way(a, b).unwrap_or([1.0, 0.0]);
                let ends = [add(c, d, r), add(c, d, -r)];
                self.line(&ends, set.line, &color, "");
            }
            "Electron" => self.circle(c, dot, &color, "none", 0.0),
            "CirclePlus" | "CircleMinus" => {
                self.circle(c, r, "none", &color, set.line);
                bar(self, [1.0, 0.0]);
                if kind == "CirclePlus" {
                    bar(self, [0.0, 1.0]);
                }
            }
            "Plus" | "Minus" => {
                bar(self, [1.0, 0.0]);
                if kind == "Plus" {
                    bar(self, [0.0, 1.0]);
                }
            }
            "RadicalCation" | "RadicalAnion" => {
                bar(self, [1.0, 0.0]);
                if kind == "RadicalCation" {
                    bar(self, [0.0, 1.0]);
                }
                self.circle(add(c, [1.0, 0.0], r * 1.3), dot, &color, "none", 0.0);
            }
            _ => {
                let text = match kind {
                    "Dagger" => "\u{2020}",
                    "DoubleDagger" => "\u{2021}",
                    "Racemic" => "(\u{b1})",
                    "Absolute" => "Abs",
                    "Relative" => "Rel",
                    _ => {
                        self.lost = true;
                        return;
                    }
                };
                self.see(c, set.size);
                let _ = write!(
                    self.out,
                    "<text x=\"{:.2}\" y=\"{:.2}\" text-anchor=\"middle\" font-family=\"Arial\" \
                     font-size=\"{:.2}\" fill=\"{color}\">{text}</text>",
                    c[0],
                    c[1] + set.size * 0.36,
                    set.size
                );
            }
        }
    }

    fn orbital(&mut self, e: &El, a: P, b: P, set: &Setting) {
        let kind = e.at("OrbitalType").unwrap_or("s");
        let (name, look) = if let Some(n) = kind.strip_suffix("Filled") {
            (n, 1.0)
        } else if let Some(n) = kind.strip_suffix("Shaded") {
            (n, 0.3)
        } else {
            (kind, 0.0)
        };
        // 一头在中间，一头在外面。
        let c = point(e, "Center3D").unwrap_or(b);
        let end = point(e, "MajorAxisEnd3D").unwrap_or(a);
        let Some(d) = way(c, end) else { return };
        let r = long(sub(end, c));
        let mut lobe = |d: P, k: f64, fill: f64| {
            let side = right(d);
            let r = r * k;
            let at = |t: f64, s: f64| add(add(c, d, r * t), side, r * s);
            let all = [
                c,
                at(0.35, 0.12),
                at(0.45, 0.42),
                at(0.78, 0.42),
                at(1.08, 0.42),
                at(1.08, -0.42),
                at(0.78, -0.42),
                at(0.45, -0.42),
                at(0.35, -0.12),
                c,
            ];
            self.see(c, r * 1.1);
            let mut o = String::new();
            for (i, p) in all.iter().enumerate() {
                let c = match i {
                    0 => "M",
                    1 | 4 | 7 => "C",
                    _ => " ",
                };
                let _ = write!(o, "{c}{:.2} {:.2}", p[0], p[1]);
            }
            let back = if fill > 0.0 { &set.color } else { &self.back };
            let fill = if fill > 0.0 { fill } else { 1.0 };
            let _ = write!(
                self.out,
                "<path fill=\"{back}\" fill-opacity=\"{fill}\" stroke=\"{}\" stroke-width=\"{:.2}\" d=\"{o}\"/>",
                set.color, set.line
            );
        };
        let back = [-d[0], -d[1]];
        let side = right(d);
        match name {
            "lobe" => lobe(d, 1.0, look),
            "p" => {
                lobe(back, 1.0, 0.0);
                lobe(d, 1.0, look);
            }
            "hybridPlus" | "hybridMinus" => {
                let plus = name == "hybridPlus";
                lobe(back, 0.4, if plus { 0.0 } else { look });
                lobe(d, 1.0, if plus { look } else { 0.0 });
            }
            "dxy" => {
                lobe(d, 1.0, look);
                lobe(back, 1.0, look);
                lobe(side, 1.0, 0.0);
                lobe([-side[0], -side[1]], 1.0, 0.0);
            }
            "dz2Plus" | "dz2Minus" => {
                let plus = name == "dz2Plus";
                let (main, ring) = if plus { (look, 0.0) } else { (0.0, look) };
                lobe(back, 1.0, main);
                lobe(d, 1.0, main);
                lobe(side, 0.35, ring);
                lobe([-side[0], -side[1]], 0.35, ring);
            }
            _ => {
                let color = set.color.clone();
                let fill = if look > 0.0 { color.as_str() } else { "none" };
                let ry = if name == "oval" { r * 0.5 } else { r };
                self.see(c, r);
                let _ = write!(
                    self.out,
                    "<ellipse cx=\"{:.2}\" cy=\"{:.2}\" rx=\"{r:.2}\" ry=\"{ry:.2}\" fill=\"{fill}\" \
                     fill-opacity=\"{look}\" stroke=\"{color}\" stroke-width=\"{:.2}\" \
                     transform=\"rotate({:.2} {:.2} {:.2})\"/>",
                    c[0],
                    c[1],
                    set.line,
                    d[1].atan2(d[0]).to_degrees(),
                    c[0],
                    c[1]
                );
            }
        }
    }

    /// 一串贝塞尔曲线：每个点前后各有一个控制点。
    fn curve(&mut self, e: &El, set: &Setting) {
        let v = nums(e.at("CurvePoints").unwrap_or(""));
        let all: Vec<P> = v.chunks_exact(2).map(|p| [p[0], p[1]]).collect();
        if all.len() < 6 {
            return;
        }
        let nodes = all.len() / 3;
        let bits = e.num("CurveType").unwrap_or(0.0) as u32;
        let closed = bits & 1 != 0 || has(e, "Closed", "yes") || has(e, "CurveType", "Closed");
        let mut o = format!("M{:.2} {:.2}", all[1][0], all[1][1]);
        let last = if closed { nodes } else { nodes - 1 };
        for i in 0..last {
            let next = (i + 1) % nodes * 3;
            let (a, b, c) = (all[i * 3 + 2], all[next], all[next + 1]);
            let _ = write!(
                o,
                "C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}",
                a[0], a[1], b[0], b[1], c[0], c[1]
            );
        }
        for p in all.iter().skip(1).step_by(3) {
            self.see(*p, set.line);
        }
        let look = self.look(
            e,
            bits & 0x100 != 0,
            bits & 0x80 != 0,
            bits & 4 != 0 || has(e, "LineType", "Bold"),
            bits & 2 != 0,
            set,
        );
        let _ = write!(self.out, "<path {look} d=\"{o}\"/>");
        let size = |name: &str, plain: f64| {
            let v = e.num(name).filter(|v| *v > 0.0 && *v < 20_000.0);
            v.unwrap_or(plain) / 100.0 * set.line
        };
        let size = Head {
            long: size("HeadSize", 1000.0),
            neck: size("ArrowheadCenterSize", 875.0),
            half: size("ArrowheadWidth", 250.0),
        };
        let kind = e.at("ArrowheadType").unwrap_or("Solid");
        let own = |name: &str, full: u32, half: u32| -> String {
            match e.at(name) {
                Some(v) => v.to_owned(),
                None if bits & full != 0 => "Full".to_owned(),
                None if bits & half != 0 => "HalfLeft".to_owned(),
                None => "None".to_owned(),
            }
        };
        let n = nodes * 3;
        if closed {
            return;
        }
        if let Some(d) = way(all[n - 3], all[n - 2]) {
            self.head(
                all[n - 2],
                d,
                &own("ArrowheadHead", 8, 0x20),
                kind,
                &size,
                set,
            );
        }
        if let Some(d) = way(all[2], all[1]) {
            self.head(
                all[1],
                d,
                &own("ArrowheadTail", 0x10, 0x40),
                kind,
                &size,
                set,
            );
        }
    }

    /// 薄层色谱板：起点线、前沿线，和各条道上的斑点。
    fn plate(&mut self, e: &El, set: &Setting) {
        let corner = |a: &str| point(e, a);
        let all = (
            corner("TopLeft"),
            corner("TopRight"),
            corner("BottomRight"),
            corner("BottomLeft"),
        );
        let [a, b, c, d] = match (all, frame(e, "BoundingBox")) {
            ((Some(a), Some(b), Some(c), Some(d)), _) => [a, b, c, d],
            (_, Some([l, t, r, u])) => [[l, t], [r, t], [r, u], [l, u]],
            _ => return,
        };
        let color = set.color.clone();
        if !has(e, "ShowBorders", "no") {
            self.shape(&[a, b, c, d], "none", &color, set.line);
        }
        let at = |x: f64, y: f64| add(add(a, sub(b, a), x), sub(d, a), y);
        let origin = 1.0 - e.num("OriginFraction").unwrap_or(0.1);
        let front = e.num("SolventFrontFraction").unwrap_or(0.1);
        let dash = format!("stroke-dasharray=\"{0:.2} {0:.2}\"", set.hash);
        if !has(e, "ShowOrigin", "no") {
            self.line(&[at(0.0, origin), at(1.0, origin)], set.line, &color, "");
        }
        if !has(e, "ShowSolventFront", "no") {
            self.line(&[at(0.0, front), at(1.0, front)], set.line, &color, &dash);
        }
        let lanes: Vec<&El> = e.all("tlclane").collect();
        for (i, l) in lanes.iter().enumerate() {
            let x = (i as f64 + 0.5) / lanes.len() as f64;
            for s in l.all("tlcspot") {
                let own = set.under(s, self.colors);
                let rf = s.num("Rf").unwrap_or(0.0).clamp(0.0, 1.0);
                let c = at(x, origin + (front - origin) * rf);
                let r =
                    |name: &str| s.num(name).filter(|v| *v > 0.0).unwrap_or(set.size * 0.8) / 2.0;
                let look = self.look(s, false, true, false, false, &own);
                self.see(c, r("Width"));
                let _ = write!(
                    self.out,
                    "<ellipse cx=\"{:.2}\" cy=\"{:.2}\" rx=\"{:.2}\" ry=\"{:.2}\" {look}/>",
                    c[0],
                    c[1],
                    r("Width"),
                    r("Height")
                );
            }
        }
    }

    fn picture(&mut self, e: &El) {
        let Some([l, t, r, d]) = frame(e, "BoundingBox") else {
            return;
        };
        let found = e.attrs.iter().find_map(|(k, v)| {
            let known = matches!(
                &**k,
                "PNG"
                    | "JPEG"
                    | "GIF"
                    | "BMP"
                    | "TIFF"
                    | "EnhancedMetafile"
                    | "WindowsMetafile"
                    | "CompressedEnhancedMetafile"
                    | "CompressedWindowsMetafile"
            );
            let b = known.then(|| bytes(v)).flatten()?;
            let (b, _) = crate::wpg::embed(&b)?;
            picture_url(&b)
        });
        let Some(url) = found else {
            self.lost = true;
            return;
        };
        self.see([l, t], 0.0);
        self.see([r, d], 0.0);
        let _ = write!(
            self.out,
            "<image x=\"{l:.2}\" y=\"{t:.2}\" width=\"{:.2}\" height=\"{:.2}\" \
             preserveAspectRatio=\"none\" href=\"{url}\"/>",
            r - l,
            d - t
        );
    }
}

/// 图片的内容：十六进制或 BASE64 写的，可能还压缩过。
fn bytes(v: &str) -> Option<Vec<u8>> {
    use base64::Engine as _;
    let plain: Vec<u8> = v.bytes().filter(|c| !c.is_ascii_whitespace()).collect();
    let decode = |b: &[u8]| base64::engine::general_purpose::STANDARD.decode(b).ok();
    let mut b = if plain.len().is_multiple_of(2) && plain.iter().all(u8::is_ascii_hexdigit) {
        let digit = |c: u8| char::from(c).to_digit(16).unwrap_or(0) as u8;
        plain
            .chunks_exact(2)
            .map(|p| digit(p[0]) << 4 | digit(p[1]))
            .collect()
    } else {
        decode(&plain)?
    };
    if b.starts_with(b"H4sI") {
        b = decode(&b)?;
    }
    if b.starts_with(&[0x1F, 0x8B]) {
        use std::io::Read as _;
        let mut out = Vec::new();
        let packed = flate2::read::GzDecoder::new(b.as_slice());
        packed.take(256 << 20).read_to_end(&mut out).ok()?;
        b = out;
    }
    Some(b)
}

struct Head {
    long: f64,
    neck: f64,
    half: f64,
}

/// 从 `a` 到 `b` 的一段圆弧，转过 `angle` 度；正的朝右手边鼓。
fn arc(a: P, b: P, angle: f64) -> Vec<P> {
    let turn = angle.clamp(-359.0, 359.0).to_radians();
    let Some(d) = way(a, b) else {
        return vec![a, b];
    };
    let half = long(sub(b, a)) / 2.0;
    let s = (turn / 2.0).sin();
    if s.abs() < 1e-4 {
        return vec![a, b];
    }
    // 圆心在弦的中垂线上。
    let c = add(mid(a, b), right(d), half / (turn / 2.0).tan());
    let from = sub(a, c);
    let steps = (turn.abs() / 0.05).ceil().max(2.0) as usize;
    (0..=steps)
        .map(|i| {
            let (s, k) = (turn * i as f64 / steps as f64).sin_cos();
            add(
                c,
                [from[0] * k - from[1] * s, from[0] * s + from[1] * k],
                1.0,
            )
        })
        .collect()
}

fn arc_mid(a: P, b: P, angle: f64) -> P {
    if angle == 0.0 {
        return mid(a, b);
    }
    let all = arc(a, b, angle);
    all[all.len() / 2]
}

/// 两条线段交在哪儿。
fn cross(a: P, b: P, c: P, d: P) -> Option<P> {
    let (r, s) = (sub(b, a), sub(d, c));
    let k = r[0] * s[1] - r[1] * s[0];
    if k.abs() < 1e-9 {
        return None;
    }
    let q = sub(c, a);
    let t = (q[0] * s[1] - q[1] * s[0]) / k;
    let u = (q[0] * r[1] - q[1] * r[0]) / k;
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)).then(|| add(a, r, t))
}

/// 没有写字、又不是碳的原子：该写什么。
fn symbol(n: &El) -> Option<String> {
    let kind = n.at("NodeType").unwrap_or("Element");
    if !matches!(kind, "Element" | "Unspecified") {
        return None;
    }
    let e = n.num("Element").unwrap_or(6.0) as usize;
    if e == 6 {
        return None;
    }
    const ALL: &str = "H He Li Be B C N O F Ne Na Mg Al Si P S Cl Ar K Ca Sc Ti V Cr Mn Fe Co Ni Cu Zn \
        Ga Ge As Se Br Kr Rb Sr Y Zr Nb Mo Tc Ru Rh Pd Ag Cd In Sn Sb Te I Xe Cs Ba La Ce Pr Nd Pm Sm \
        Eu Gd Tb Dy Ho Er Tm Yb Lu Hf Ta W Re Os Ir Pt Au Hg Tl Pb Bi Po At Rn Fr Ra Ac Th Pa U Np Pu \
        Am Cm Bk Cf Es Fm Md No Lr Rf Db Sg Bh Hs Mt Ds Rg Cn Nh Fl Mc Lv Ts Og";
    let mut s = ALL.split_whitespace().nth(e.checked_sub(1)?)?.to_owned();
    match n.num("NumHydrogens").unwrap_or(0.0) as u32 {
        0 => {}
        1 => s.push('H'),
        h => {
            let _ = write!(s, "H{h}");
        }
    }
    match n.num("Charge").unwrap_or(0.0) as i32 {
        0 => {}
        1 => s.push('+'),
        -1 => s.push('-'),
        c => {
            let _ = write!(s, "{}{}", c.abs(), if c > 0 { '+' } else { '-' });
        }
    }
    Some(s)
}

/// 没有写字的原子，当成写着它的符号。
fn labelled(text: String) -> El {
    let own = El::new(Node {
        name: "s".into(),
        attrs: vec![("face".into(), "96".into())],
        text,
        ..Node::default()
    });
    El::new(Node {
        name: "t".into(),
        kids: vec![own],
        ..Node::default()
    })
}

/// 样子一样的一段字。
#[derive(Clone)]
struct Run {
    family: String,
    face: u32,
    size: f64,
    color: String,
    text: String,
}

fn lines(runs: &[Run]) -> Vec<Vec<Run>> {
    let mut all = vec![Vec::new()];
    for r in runs {
        for (i, t) in r.text.split('\n').enumerate() {
            if i > 0 {
                all.push(Vec::new());
            }
            if !t.is_empty()
                && let Some(last) = all.last_mut()
            {
                last.push(Run {
                    text: t.to_owned(),
                    ..r.clone()
                });
            }
        }
    }
    all
}

impl Run {
    /// 写成几段 `tspan`，返回大约多宽。
    fn write(&self, out: &mut String) -> f64 {
        let mut wide = 0.0;
        for (kind, text) in pieces(self.face, &self.text) {
            let (size, dy) = match kind {
                1 => (self.size * 0.75, self.size * 0.2),
                2 => (self.size * 0.75, -self.size * 0.33),
                _ => (self.size, 0.0),
            };
            // Symbol 字体按位置写的希腊字母，换成真的字。
            let text = if self.family.eq_ignore_ascii_case("symbol") {
                text.chars().map(greek).collect()
            } else {
                text
            };
            let mut look = String::new();
            for (bit, css) in [
                (1, "font-weight=\"bold\" "),
                (2, "font-style=\"italic\" "),
                (4, "text-decoration=\"underline\" "),
            ] {
                if self.face & bit != 0 {
                    look.push_str(css);
                }
            }
            let _ = write!(
                out,
                "<tspan font-family=\"{}, Arial, sans-serif\" font-size=\"{size:.2}\" fill=\"{}\" \
                 baseline-shift=\"{:.2}\" {look}>{}</tspan>",
                escape(&self.family),
                self.color,
                -dy,
                escape(&text)
            );
            wide += text
                .chars()
                .map(|c| match c {
                    'i' | 'l' | 'j' | 'I' | '.' | ',' | ' ' | ':' | ';' | '\'' | '(' | ')' => 0.3,
                    'm' | 'M' | 'W' | 'w' => 0.88,
                    c if u32::from(c) > 0x2E80 => 1.0,
                    c if c.is_uppercase() => 0.71,
                    _ => 0.55,
                })
                .sum::<f64>()
                * size;
        }
        wide
    }
}

/// 分成平的、下标（1）和上标（2）几段。“化学式”的数字和电荷自动放好。
fn pieces(face: u32, text: &str) -> Vec<(u8, String)> {
    match face & 0x60 {
        0x20 => return vec![(1, text.to_owned())],
        0x40 => return vec![(2, text.to_owned())],
        0x60 => {}
        _ => return vec![(0, text.to_owned())],
    }
    let all: Vec<char> = text.chars().collect();
    let mut out: Vec<(u8, String)> = Vec::new();
    let mut base = false;
    for (i, c) in all.iter().enumerate() {
        let next = all.get(i + 1);
        let end = next.is_none_or(|c| !c.is_alphanumeric());
        let kind = match c {
            '0'..='9' if base => 1,
            '+' | '-' | '\u{2212}' if base && end => 2,
            _ => 0,
        };
        if kind != 1 {
            base = c.is_alphabetic() || matches!(c, ')' | ']');
        }
        match out.last_mut() {
            Some((k, t)) if *k == kind => t.push(*c),
            _ => out.push((kind, c.to_string())),
        }
    }
    out
}

/// Symbol 字体里的字母对应的希腊字母和记号。
pub fn greek(c: char) -> char {
    const LOW: &str = "\u{3b1}\u{3b2}\u{3c7}\u{3b4}\u{3b5}\u{3c6}\u{3b3}\u{3b7}\u{3b9}\u{3d5}\u{3ba}\u{3bb}\
        \u{3bc}\u{3bd}\u{3bf}\u{3c0}\u{3b8}\u{3c1}\u{3c3}\u{3c4}\u{3c5}\u{3d6}\u{3c9}\u{3be}\u{3c8}\u{3b6}";
    const UP: &str = "\u{391}\u{392}\u{3a7}\u{394}\u{395}\u{3a6}\u{393}\u{397}\u{399}\u{3d1}\u{39a}\u{39b}\
        \u{39c}\u{39d}\u{39f}\u{3a0}\u{398}\u{3a1}\u{3a3}\u{3a4}\u{3a5}\u{3c2}\u{3a9}\u{39e}\u{3a8}\u{396}";
    let own = match c {
        'a'..='z' => LOW.chars().nth(c as usize - 'a' as usize),
        'A'..='Z' => UP.chars().nth(c as usize - 'A' as usize),
        '\u{b1}' => Some('\u{b1}'),
        '\u{b0}' => Some('\u{b0}'),
        '\u{ae}' => Some('\u{2192}'),
        '\u{b7}' => Some('\u{2022}'),
        _ => None,
    };
    own.unwrap_or(c)
}

pub fn draw(root: &El) -> Art {
    let colors = Colors::read(root);
    let mut fonts = HashMap::new();
    if let Some(t) = root.kid("fonttable") {
        for f in t.all("font") {
            if let (Some(id), Some(name)) = (f.at("id"), f.at("name")) {
                fonts.insert(id.to_owned(), name.to_owned());
            }
        }
    }
    let plain = Setting {
        line: 1.0,
        bold: 4.0,
        hash: 2.7,
        margin: 2.0,
        bond: 30.0,
        space: 12.0,
        apart: None,
        color: colors.of("3").unwrap_or_else(|| "#000000".into()),
        size: 10.0,
        font: String::new(),
        lines: None,
    };
    let set = plain.under(root, &colors);
    let pages: Vec<&El> = root.all("page").collect();
    let back = root
        .at("bgcolor")
        .or_else(|| pages.first()?.at("bgcolor"))
        .and_then(|c| colors.of(c))
        .unwrap_or_else(|| "#ffffff".into());
    let mut pen = Pen {
        out: String::new(),
        colors: &colors,
        fonts: &fonts,
        seen: [f64::MAX, f64::MAX, f64::MIN, f64::MIN],
        back: back.clone(),
        lost: false,
    };
    if pages.is_empty() {
        pen.all(root, &set, 0);
    }
    for p in &pages {
        pen.all(p, &set.under(p, &colors), 0);
    }
    let [l, t, r, d] = pen.seen;
    if pen.out.is_empty() || l > r {
        return Art {
            svg: None,
            lost: pen.lost,
        };
    }
    let (l, t) = (l - EDGE, t - EDGE);
    let (w, h) = (
        (r + EDGE - l).clamp(1.0, WIDEST),
        (d + EDGE - t).clamp(1.0, WIDEST),
    );
    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{:.0}\" height=\"{:.0}\" \
         viewBox=\"{l:.2} {t:.2} {w:.2} {h:.2}\"><rect x=\"{l:.2}\" y=\"{t:.2}\" width=\"{w:.2}\" \
         height=\"{h:.2}\" fill=\"{back}\"/>{}</svg>",
        w * SCALE,
        h * SCALE,
        pen.out
    );
    Art {
        svg: Some(svg),
        lost: pen.lost,
    }
}
