//! 版面：路径、填充和描边、图片、文本框、绕排。坐标都是磅，换到页面左上角为原点。

use std::fmt::Write as _;

use super::super::draw::r2;
use super::super::xml::{El, escape};
use super::Desk;
use super::styles::{Chain, Paint, hex, own};

/// `x' = a·x + c·y + e`，`y' = b·x + d·y + f`。
pub type M = [f64; 6];
pub const SAME: M = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// 先 `c` 后 `p`。
pub fn then(p: &M, c: &M) -> M {
    [
        p[0] * c[0] + p[2] * c[1],
        p[1] * c[0] + p[3] * c[1],
        p[0] * c[2] + p[2] * c[3],
        p[1] * c[2] + p[3] * c[3],
        p[0] * c[4] + p[2] * c[5] + p[4],
        p[1] * c[4] + p[3] * c[5] + p[5],
    ]
}

pub fn at(m: &M, (x, y): (f64, f64)) -> (f64, f64) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

fn back(m: &M) -> Option<M> {
    let det = m[0] * m[3] - m[1] * m[2];
    (det.abs() > 1e-9).then(|| {
        let [a, b, c, d] = [m[3] / det, -m[1] / det, -m[2] / det, m[0] / det];
        [a, b, c, d, -(a * m[4] + c * m[5]), -(b * m[4] + d * m[5])]
    })
}

pub fn numbers(s: &str) -> Vec<f64> {
    let all = s.split_whitespace().filter_map(|v| v.parse().ok());
    all.filter(|v: &f64| v.is_finite()).collect()
}

pub fn matrix(e: &El) -> M {
    let v = numbers(e.at("ItemTransform").unwrap_or(""));
    v.try_into().unwrap_or(SAME)
}

fn moved(m: &M) -> bool {
    m[..4].iter().zip(&SAME).all(|(a, b)| (a - b).abs() < 1e-6)
}

/// 左、上、右、下。
pub type Edges = [f64; 4];

pub fn around(points: impl Iterator<Item = (f64, f64)>) -> Option<Edges> {
    let mut b: Option<Edges> = None;
    for (x, y) in points {
        let o = b.get_or_insert([x, y, x, y]);
        *o = [o[0].min(x), o[1].min(y), o[2].max(x), o[3].max(y)];
    }
    b
}

pub fn corners([l, t, r, b]: Edges) -> [(f64, f64); 4] {
    [(l, t), (r, t), (r, b), (l, b)]
}

pub fn meet(a: &Edges, b: &Edges) -> bool {
    a[0] < b[2] && a[2] > b[0] && a[1] < b[3] && a[3] > b[1]
}

/// 一段路径：每个点和它前后的两个把手。
struct Line {
    open: bool,
    points: Vec<[(f64, f64); 3]>,
}

pub struct Shape {
    lines: Vec<Line>,
    pub edges: Edges,
}

pub fn shape(e: &El) -> Option<Shape> {
    let mut lines = Vec::new();
    for g in e.down("Properties/PathGeometry")?.all("GeometryPathType") {
        let pair = |p: &El, name: &str| {
            let v = numbers(p.at(name)?);
            (v.len() == 2).then(|| (v[0], v[1]))
        };
        let points = g.kid("PathPointArray")?.all("PathPointType");
        let one = |p: &El| {
            let a = pair(p, "Anchor")?;
            let side = |name| pair(p, name).unwrap_or(a);
            Some([side("LeftDirection"), a, side("RightDirection")])
        };
        lines.push(Line {
            open: g.at("PathOpen") == Some("true"),
            points: points.filter_map(one).collect(),
        });
    }
    let edges = around(lines.iter().flat_map(|l| &l.points).flatten().copied())?;
    Some(Shape { lines, edges })
}

impl Shape {
    /// 每段路径上首尾相接的几截：起点、两个把手、终点。
    fn pieces(l: &Line) -> impl Iterator<Item = [(f64, f64); 4]> + '_ {
        let n = l.points.len();
        (0..if l.open { n.saturating_sub(1) } else { n }).map(move |i| {
            let (a, b) = (&l.points[i], &l.points[(i + 1) % n]);
            [a[1], a[2], b[0], b[1]]
        })
    }

    pub fn path(&self) -> String {
        let mut d = String::new();
        for l in &self.lines {
            let Some(first) = l.points.first() else {
                continue;
            };
            let _ = write!(d, "M{} {}", r2(first[1].0), r2(first[1].1));
            for [a, p, q, b] in Shape::pieces(l) {
                if a == p && q == b {
                    let _ = write!(d, "L{} {}", r2(b.0), r2(b.1));
                } else {
                    let v = [p.0, p.1, q.0, q.1, b.0, b.1].map(r2);
                    let [a, b, c, e, f, g] = v;
                    let _ = write!(d, "C{a} {b} {c} {e} {f} {g}");
                }
            }
            if !l.open {
                d.push('Z');
            }
        }
        d
    }

    /// 直的角换成圆角、斜角、凹角。`all` 从左上角起顺时针：什么样的、多大。
    fn cut(&self, all: &[(&str, f64)]) -> String {
        let mut d = String::new();
        for l in &self.lines {
            let n = l.points.len();
            let straight = l.points.iter().all(|p| p[0] == p[1] && p[1] == p[2]);
            if l.open || n < 3 || !straight {
                return self.path();
            }
            let to = |a: (f64, f64), b: (f64, f64), r: f64| {
                let far = (b.0 - a.0).hypot(b.1 - a.1).max(1e-9);
                let r = r.min(far / 2.0);
                (a.0 + (b.0 - a.0) * r / far, a.1 + (b.1 - a.1) * r / far)
            };
            let turn: f64 = (0..n)
                .map(|i| (l.points[i][1], l.points[(i + 1) % n][1]))
                .map(|(a, b)| a.0 * b.1 - b.0 * a.1)
                .sum();
            for i in 0..n {
                let (before, a) = (l.points[(i + n - 1) % n][1], l.points[i][1]);
                let after = l.points[(i + 1) % n][1];
                // 四个角各写各的只有方框才有，按在哪一角来认。
                let which = match (
                    a.0 - self.edges[0] > self.edges[2] - a.0,
                    a.1 - self.edges[1] > self.edges[3] - a.1,
                ) {
                    _ if all.len() < 4 => 0,
                    (false, false) => 0,
                    (true, false) => 1,
                    (true, true) => 2,
                    (false, true) => 3,
                };
                let (kind, r) = all[which];
                let short = |b: (f64, f64)| (b.0 - a.0).hypot(b.1 - a.1) / 2.0;
                let r = r.min(short(before)).min(short(after));
                let (p, q) = (to(a, before, r), to(a, after, r));
                let start = if i == 0 { 'M' } else { 'L' };
                let _ = write!(d, "{start}{} {}", r2(p.0), r2(p.1));
                let side = u8::from(turn > 0.0);
                match kind {
                    _ if r < 0.01 || kind == "None" => continue,
                    "BevelCorner" => {}
                    "InsetCorner" => {
                        let c = (p.0 + q.0 - a.0, p.1 + q.1 - a.1);
                        let _ = write!(d, "L{} {}", r2(c.0), r2(c.1));
                    }
                    "InverseRoundedCorner" | "FancyCorner" => {
                        let (r, back) = (r2(r), 1 - side);
                        let _ = write!(d, "A{r} {r} 0 0 {back} {} {}", r2(q.0), r2(q.1));
                        continue;
                    }
                    _ => {
                        let r = r2(r);
                        let _ = write!(d, "A{r} {r} 0 0 {side} {} {}", r2(q.0), r2(q.1));
                        continue;
                    }
                }
                let _ = write!(d, "L{} {}", r2(q.0), r2(q.1));
            }
            d.push('Z');
        }
        d
    }

    /// 换成一圈圈折线。
    fn rings(&self, m: &M) -> Vec<Vec<(f64, f64)>> {
        let mut out = Vec::new();
        for l in &self.lines {
            let mut ring = Vec::new();
            for [a, p, q, b] in Shape::pieces(l) {
                let steps = if a == p && q == b { 1 } else { 12 };
                for i in 0..steps {
                    let t = f64::from(i) / f64::from(steps);
                    let s = 1.0 - t;
                    let w = [s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t];
                    let sum = |f: fn(&(f64, f64)) -> f64| {
                        [a, p, q, b].iter().zip(w).map(|(v, w)| f(v) * w).sum()
                    };
                    ring.push(at(m, (sum(|v| v.0), sum(|v| v.1))));
                }
            }
            out.push(ring);
        }
        out
    }
}

/// 文字要绕开的一样东西，页面坐标。
#[derive(Clone)]
pub struct Wrap {
    owner: String,
    rings: Vec<Vec<(f64, f64)>>,
    /// 左右、上下再让开多少。
    space: (f64, f64),
    /// 旁边一点文字都不放。
    whole: bool,
    /// 它下面直到这一栏结束也不放。
    below: bool,
    /// 只在一边放：-1 左，1 右。
    side: i8,
}

/// 画在哪一页。
pub struct Spot<'a> {
    /// 页码，照文件里写的。
    pub name: &'a str,
    /// 第几页，给母版上的文字起名字用。
    pub index: usize,
    /// 母版上的，每页一份。
    pub master: bool,
    pub wraps: &'a [Wrap],
    pub edges: Edges,
    /// 跟着文字走的：里面的文字直接写在里面。
    pub inline: bool,
}

const ITEMS: [&str; 18] = [
    "Rectangle",
    "TextFrame",
    "Oval",
    "Polygon",
    "GraphicLine",
    "Group",
    "Button",
    "MultiStateObject",
    "EPSText",
    "CheckBox",
    "ComboBox",
    "ListBox",
    "RadioButton",
    "SignatureField",
    "TextBox",
    "EndnoteTextFrame",
    "FormField",
    "Splines",
];

pub fn is_item(e: &El) -> bool {
    ITEMS.contains(&&*e.name)
}

const GRAPHICS: [&str; 9] = [
    "Image",
    "PDF",
    "EPS",
    "WMF",
    "PICT",
    "ImportedPage",
    "SVG",
    "Graphic",
    "HTMLItem",
];

/// 组合、按钮里面的东西；按钮和多种状态的只看显示着的那一种。
fn inside(e: &El) -> Vec<&El> {
    let states: Vec<&El> = e.all("State").collect();
    let on = states.iter().find(|s| s.at("Active") == Some("true"));
    match on.or(states.first()) {
        Some(s) => s.kids.iter().filter(|k| is_item(k)).collect(),
        None => e.kids.iter().filter(|k| is_item(k)).collect(),
    }
}

/// 在它自己父亲的坐标里占的地方。
pub fn extent(e: &El, up: &M) -> Option<Edges> {
    let m = then(up, &matrix(e));
    let own = shape(e).and_then(|s| around(corners(s.edges).into_iter().map(|p| at(&m, p))));
    let grouped = matches!(&*e.name, "Group" | "Button" | "MultiStateObject");
    if own.is_some() && !grouped {
        return own;
    }
    let kids = inside(e).into_iter().filter_map(|k| extent(k, &m));
    around(kids.chain(own).flat_map(corners))
}

fn blend(mode: Option<&str>) -> Option<&'static str> {
    Some(match mode? {
        "Multiply" => "multiply",
        "Screen" => "screen",
        "Overlay" => "overlay",
        "SoftLight" => "soft-light",
        "HardLight" => "hard-light",
        "ColorDodge" => "color-dodge",
        "ColorBurn" => "color-burn",
        "Darken" => "darken",
        "Lighten" => "lighten",
        "Difference" => "difference",
        "Exclusion" => "exclusion",
        "Hue" => "hue",
        "Saturation" => "saturation",
        "Color" => "color",
        "Luminosity" => "luminosity",
        _ => return None,
    })
}

/// 透明度和混合方式写成 CSS；没有的是空的。
fn clear(c: &Chain, setting: &str) -> String {
    let c = c.within(&format!("{setting}/BlendingSetting"));
    let mut s = String::new();
    let o = c.num("Opacity").unwrap_or(100.0);
    if o < 99.95 {
        let _ = write!(s, "opacity:{:.3};", (o / 100.0).clamp(0.0, 1.0));
    }
    if let Some(b) = blend(c.at("BlendMode")) {
        let _ = write!(s, "mix-blend-mode:{b};");
    }
    s
}

pub fn svg(m: &M, inner: &str) -> String {
    let mut s = String::from("<svg class=\"g\" viewBox=\"0 0 1 1\"><g transform=\"matrix(");
    let v: Vec<String> = m.iter().map(|v| format!("{v:.5}")).collect();
    s.push_str(&v.join(" "));
    let _ = write!(s, ")\">{inner}</g></svg>");
    s
}

/// 放一个 `w`×`h` 的框，框的左上角在 `m` 的坐标里是 `l`、`t`。
fn place(m: &M, l: f64, t: f64) -> String {
    let m = then(m, &[1.0, 0.0, 0.0, 1.0, l, t]);
    if moved(&m) {
        return format!("left:{}pt;top:{}pt;", r2(m[4]), r2(m[5]));
    }
    let px = 96.0 / 72.0;
    format!(
        "left:0;top:0;transform:matrix({:.6},{:.6},{:.6},{:.6},{:.3},{:.3});",
        m[0],
        m[1],
        m[2],
        m[3],
        m[4] * px,
        m[5] * px
    )
}

impl Desk<'_> {
    /// 收下 `e` 和它里面的东西要文字绕开的地方。
    pub fn wraps(&self, e: &El, up: &M, out: &mut Vec<Wrap>) {
        let m = then(up, &matrix(e));
        let style = self.styles.of(e, "AppliedObjectStyle");
        let c = style.within("TextWrapPreference");
        let mode = c.at("TextWrapMode").unwrap_or("None");
        if mode != "None" && e.at("Visible") != Some("false") {
            let gap = c.list("TextWrapOffset");
            let gap = |side: &str| gap.and_then(|g| g.num(side)).unwrap_or(0.0);
            let own = shape(e);
            let edges = own.as_ref().map(|s| s.edges);
            let edges = edges.or_else(|| {
                extent(e, &SAME).and_then(|b| {
                    let m = back(&matrix(e))?;
                    around(corners(b).into_iter().map(|p| at(&m, p)))
                })
            });
            let [t, l, b, r] = ["Top", "Left", "Bottom", "Right"].map(gap);
            let round = mode == "Contour";
            let rings = match (&own, edges) {
                (Some(s), _) if round => s.rings(&m),
                (_, Some(e)) => {
                    let e = [e[0] - l, e[1] - t, e[2] + r, e[3] + b];
                    vec![corners(e).map(|p| at(&m, p)).to_vec()]
                }
                _ => Vec::new(),
            };
            if !rings.is_empty() {
                out.push(Wrap {
                    owner: e.at("Self").unwrap_or("").to_owned(),
                    rings,
                    space: if round { (t, t) } else { (0.0, 0.0) },
                    whole: matches!(mode, "JumpObjectTextWrap" | "NextColumnTextWrap"),
                    below: mode == "NextColumnTextWrap",
                    side: match c.at("TextWrapSide") {
                        Some("LeftSide") => -1,
                        Some("RightSide") => 1,
                        _ => 0,
                    },
                });
            }
        }
        for k in inside(e) {
            self.wraps(k, &m, out);
        }
    }

    fn see(&self, e: &El, c: &Chain) -> bool {
        e.at("Visible") != Some("false")
            && !c.on("Nonprinting")
            && e.at("ItemLayer").is_none_or(|l| !self.off.contains(l))
    }

    pub fn item(&mut self, e: &El, up: &M, spot: &Spot<'_>, out: &mut String) {
        let c = self.styles.of(e, "AppliedObjectStyle");
        if !self.see(e, &c) || self.path.len() > 60 {
            return;
        }
        let m = then(up, &matrix(e));
        let css = clear(&c, "TransparencySetting");
        if !css.is_empty() {
            let _ = write!(out, "<div class=\"o all\" style=\"{css}\">");
        }
        let link = e.at("Self").and_then(|s| self.links.get(s)).cloned();
        if let Some(l) = &link {
            let _ = write!(out, "<a href=\"{}\">", escape(l));
        }
        self.path.push(e.at("Self").unwrap_or("").to_owned());
        match &*e.name {
            "Group" | "Button" | "MultiStateObject" => {
                for k in inside(e) {
                    self.item(k, &m, spot, out);
                }
            }
            _ => self.one(e, &c, &m, spot, out),
        }
        self.path.pop();
        if link.is_some() {
            out.push_str("</a>");
        }
        if !css.is_empty() {
            out.push_str("</div>");
        }
    }

    /// 渐变写进 `defs`，返回怎么引用它。
    fn paint(
        &mut self,
        p: &Paint,
        c: &Chain,
        what: &str,
        b: Edges,
        defs: &mut String,
    ) -> Option<String> {
        let (round, stops) = match p {
            Paint::None => return None,
            Paint::Flat(v) => return Some(hex(*v)),
            Paint::Fade(round, stops) => (*round, stops),
        };
        let num = |name: &str| c.num(&format!("Gradient{what}{name}"));
        let angle = num("Angle").unwrap_or(0.0).to_radians();
        let (dx, dy) = (angle.cos(), -angle.sin());
        let (w, h) = (b[2] - b[0], b[3] - b[1]);
        let mid = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
        let start = c
            .at(&format!("Gradient{what}Start"))
            .map(numbers)
            .filter(|v| v.len() == 2);
        let long = num("Length").filter(|l| *l > 0.0);
        self.marks += 1;
        let id = format!("k{}", self.marks);
        let tag = if round {
            let (x, y) = start.map_or(mid, |v| (v[0], v[1]));
            let r = long.unwrap_or(w.hypot(h) / 2.0);
            let _ = write!(
                defs,
                "<radialGradient id=\"{id}\" gradientUnits=\"userSpaceOnUse\" cx=\"{}\" cy=\"{}\" r=\"{}\">",
                r2(x),
                r2(y),
                r2(r)
            );
            "radialGradient"
        } else {
            let far = long.unwrap_or((w * dx).abs() + (h * dy).abs());
            let from = match (start, long) {
                (Some(v), Some(_)) => (v[0], v[1]),
                _ => (mid.0 - dx * far / 2.0, mid.1 - dy * far / 2.0),
            };
            let to = (from.0 + dx * far, from.1 + dy * far);
            let _ = write!(
                defs,
                "<linearGradient id=\"{id}\" gradientUnits=\"userSpaceOnUse\" x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\">",
                r2(from.0),
                r2(from.1),
                r2(to.0),
                r2(to.1)
            );
            "linearGradient"
        };
        for (at, v) in stops {
            let _ = write!(
                defs,
                "<stop offset=\"{at:.4}\" stop-color=\"{}\"/>",
                hex(*v)
            );
        }
        let _ = write!(defs, "</{tag}>");
        Some(format!("url(#{id})"))
    }

    fn one(&mut self, e: &El, c: &Chain, m: &M, spot: &Spot<'_>, out: &mut String) {
        let Some(s) = shape(e) else { return };
        // 对象样式可以只管一部分。
        let part = |switch: &str| {
            let on = |e: &&El| !e.is("ObjectStyle") || own(e, switch) != Some("false");
            Chain(c.0.iter().filter(on).cloned().collect())
        };
        let kinds = ["TopLeft", "TopRight", "BottomRight", "BottomLeft"];
        let plain = (
            c.at("CornerOption").unwrap_or("None"),
            c.num("CornerRadius").unwrap_or(12.0),
        );
        let each = kinds.map(|k| {
            let kind = c.at(&format!("{k}CornerOption")).unwrap_or(plain.0);
            (kind, c.num(&format!("{k}CornerRadius")).unwrap_or(plain.1))
        });
        let d = match (&*e.name, each.iter().any(|k| k.0 != "None")) {
            ("Rectangle" | "TextFrame", true) => s.cut(&each),
            _ if plain.0 != "None" => s.cut(&[plain]),
            _ => s.path(),
        };
        let line = e.is("GraphicLine");
        let mut defs = String::new();
        let looks = part("EnableFill");
        let fill = self
            .styles
            .paint(looks.at("FillColor"), looks.num("FillTint"));
        let fill = self
            .paint(&fill, &looks, "Fill", s.edges, &mut defs)
            .filter(|_| !line || s.lines.iter().any(|l| l.points.len() > 2));
        let stroked = part("EnableStroke");
        let weight = stroked
            .num("StrokeWeight")
            .unwrap_or(0.0)
            .clamp(0.0, 2000.0);
        let stroke = self
            .styles
            .paint(stroked.at("StrokeColor"), stroked.num("StrokeTint"));
        let mut ink = String::new();
        let stroke = self
            .paint(&stroke, &stroked, "Stroke", s.edges, &mut ink)
            .filter(|_| weight > 0.0);
        let pictures: Vec<&El> = e
            .kids
            .iter()
            .filter(|k| GRAPHICS.contains(&&*k.name))
            .collect();
        self.shadow(
            c,
            &d,
            m,
            weight,
            (fill.is_some() || !pictures.is_empty(), stroke.is_some()),
            out,
        );
        if let Some(f) = &fill {
            let css = clear(c, "FillTransparencySetting");
            let body = format!("<defs>{defs}</defs><path d=\"{d}\" fill=\"{f}\" style=\"{css}\"/>");
            out.push_str(&svg(m, &body));
        }
        let kids = inside(e);
        if !pictures.is_empty() || !kids.is_empty() {
            let clip = self.clip(&s, &d, m);
            let _ = write!(
                out,
                "<div class=\"o all\" style=\"{clip}{}\">",
                clear(c, "ContentTransparencySetting")
            );
            for p in pictures {
                self.picture(p, m, s.edges, out);
            }
            for k in kids {
                self.item(k, m, spot, out);
            }
            out.push_str("</div>");
        }
        self.objects += e
            .kids
            .iter()
            .filter(|k| matches!(&*k.name, "Movie" | "Sound" | "MediaItem"))
            .count();
        if let Some(story) = e
            .at("ParentStory")
            .filter(|_| !matches!(&*e.name, "GraphicLine"))
        {
            self.frame(e, c, story, &s, m, spot, out);
        }
        for t in e.all("TextPath") {
            self.on_path(t, &s, m, out);
        }
        if let Some(k) = stroke {
            self.stroke(c, (&d, &s), (&k, &ink, weight), m, out);
        }
    }

    /// 只露出这个形状里面的。
    fn clip(&mut self, s: &Shape, d: &str, m: &M) -> String {
        let _ = s;
        self.marks += 1;
        let v: Vec<String> = m.iter().map(|v| format!("{v:.5}")).collect();
        let _ = write!(
            self.clips,
            "<clipPath id=\"k{}\" clipPathUnits=\"userSpaceOnUse\"><path d=\"{d}\" clip-rule=\"evenodd\" transform=\"scale(1.3333333) matrix({})\"/></clipPath>",
            self.marks,
            v.join(" ")
        );
        format!("clip-path:url(#k{});", self.marks)
    }

    fn shadow(
        &mut self,
        c: &Chain,
        d: &str,
        m: &M,
        weight: f64,
        (body, line): (bool, bool),
        out: &mut String,
    ) {
        let all = c.within("TransparencySetting");
        let on = |c: &Chain| c.on("Applied");
        let others = [
            "InnerShadowSetting",
            "OuterGlowSetting",
            "InnerGlowSetting",
            "BevelAndEmbossSetting",
            "SatinSetting",
            "DirectionalFeatherSetting",
            "GradientFeatherSetting",
        ];
        self.rough += others.iter().filter(|n| on(&all.within(n))).count();
        self.rough += usize::from(
            all.within("FeatherSetting")
                .at("Mode")
                .is_some_and(|m| m != "None"),
        );
        let k = all.within("DropShadowSetting");
        if k.at("Mode") != Some("Drop") || !(body || line) {
            return;
        }
        let paint = self.styles.paint(k.at("EffectColor"), None);
        let color = hex(paint.flat().unwrap_or([0; 3]));
        let num = |name: &str, or: f64| k.num(name).unwrap_or(or);
        let (x, y) = (num("XOffset", 7.0), num("YOffset", 7.0));
        let size = num("Size", 5.0).clamp(0.0, 200.0);
        self.marks += 1;
        let id = self.marks;
        // 影子往页面的右下偏，不管图形自己怎么转。
        let shift = then(&[1.0, 0.0, 0.0, 1.0, x, y], m);
        let ink = match body {
            true => format!("fill=\"{color}\""),
            false => format!(
                "fill=\"none\" stroke=\"{color}\" stroke-width=\"{}\"",
                r2(weight)
            ),
        };
        let mode = blend(k.at("BlendMode").or(Some("Multiply"))).unwrap_or("normal");
        let _ = write!(
            out,
            "<div class=\"o all\" style=\"opacity:{:.3};mix-blend-mode:{mode}\">{}</div>",
            (num("Opacity", 75.0) / 100.0).clamp(0.0, 1.0),
            svg(
                &shift,
                &format!(
                    "<defs><filter id=\"k{id}\" x=\"-50%\" y=\"-50%\" width=\"200%\" height=\"200%\"><feGaussianBlur stdDeviation=\"{}\"/></filter></defs><path d=\"{d}\" {ink} filter=\"url(#k{id})\"/>",
                    r2(size / 2.0)
                )
            )
        );
    }

    fn stroke(
        &mut self,
        c: &Chain,
        (d, s): (&str, &Shape),
        (color, defs, weight): (&str, &str, f64),
        m: &M,
        out: &mut String,
    ) {
        let mut defs = defs.to_owned();
        let mut more = String::new();
        let kind = c.at("StrokeType").unwrap_or("");
        let kind = kind.rsplit('/').next().unwrap_or("");
        let mut width = weight;
        let inner = match c.at("StrokeAlignment") {
            Some("InsideAlignment") => Some(true),
            Some("OutsideAlignment") => Some(false),
            _ => None,
        };
        if let Some(inner) = inner.filter(|_| s.lines.iter().all(|l| !l.open)) {
            width *= 2.0;
            self.marks += 1;
            let id = self.marks;
            let far = weight * 4.0 + 10.0;
            let [l, t, r, b] = s.edges;
            let rest = match inner {
                true => String::new(),
                false => format!(
                    "M{} {}H{}V{}H{}Z",
                    r2(l - far),
                    r2(t - far),
                    r2(r + far),
                    r2(b + far),
                    r2(l - far)
                ),
            };
            let _ = write!(
                defs,
                "<clipPath id=\"k{id}\"><path d=\"{rest}{d}\" clip-rule=\"evenodd\"/></clipPath>"
            );
            let _ = write!(more, " clip-path=\"url(#k{id})\"");
        }
        let lower = kind.to_lowercase();
        let dash = match () {
            () if lower.contains("dott") || lower.contains("dots") => {
                more.push_str(" stroke-linecap=\"round\"");
                vec![0.0, weight * 2.0]
            }
            () if lower == "dashed" => {
                let own = numbers(c.at("StrokeDashAndGap").unwrap_or(""));
                match own.iter().sum::<f64>() > 0.0 {
                    true => own,
                    false => vec![weight * 4.0, weight * 3.0],
                }
            }
            () if lower.contains("3x2") => vec![weight * 3.0, weight * 2.0],
            () if lower.contains("4x4") => vec![weight * 4.0, weight * 4.0],
            () => Vec::new(),
        };
        if !dash.is_empty() {
            let v: Vec<String> = dash.iter().map(|v| r2(*v).to_string()).collect();
            let _ = write!(more, " stroke-dasharray=\"{}\"", v.join(" "));
        }
        match c.at("EndCap") {
            Some("RoundEndCap") if !more.contains("linecap") => {
                more.push_str(" stroke-linecap=\"round\"")
            }
            Some("ProjectingEndCap") if !more.contains("linecap") => {
                more.push_str(" stroke-linecap=\"square\"")
            }
            _ => {}
        }
        match c.at("EndJoin") {
            Some("RoundEndJoin") => more.push_str(" stroke-linejoin=\"round\""),
            Some("BevelEndJoin") => more.push_str(" stroke-linejoin=\"bevel\""),
            _ => {
                let _ = write!(
                    more,
                    " stroke-miterlimit=\"{}\"",
                    c.num("MiterLimit").unwrap_or(4.0)
                );
            }
        }
        for (name, spot) in [("LeftLineEnd", "start"), ("RightLineEnd", "end")] {
            if let Some(tip) = c.at(name).filter(|t| *t != "None") {
                self.marks += 1;
                let id = self.marks;
                let _ = write!(
                    defs,
                    "<marker id=\"k{id}\" orient=\"auto-start-reverse\" markerUnits=\"strokeWidth\" markerWidth=\"9\" markerHeight=\"9\" viewBox=\"-9 -4.5 9 9\" refX=\"0\" refY=\"0\" overflow=\"visible\">{}</marker>",
                    tip_of(tip, color)
                );
                let _ = write!(more, " marker-{spot}=\"url(#k{id})\"");
            }
        }
        // 几条平行线的：粗线中间挖掉几条。
        let hollow: &[(f64, f64)] = match () {
            () if lower.contains("triple") => &[(0.6, 0.0), (0.2, 1.0)],
            () if lower.contains("thinthick") || lower.contains("thickthin") => {
                self.rough += 1;
                &[(0.4, 0.0)]
            }
            () if lower.contains("thinthin") => &[(0.5, 0.0)],
            () if lower.contains("thickthick") => &[(0.3, 0.0)],
            () => {
                self.rough += usize::from(
                    ["wavy", "hash", "diamond"]
                        .iter()
                        .any(|k| lower.contains(k)),
                );
                &[]
            }
        };
        if !hollow.is_empty() {
            self.marks += 1;
            let id = self.marks;
            let far = weight * 2.0 + 10.0;
            let [l, t, r, b] = s.edges;
            let _ = write!(
                defs,
                "<mask id=\"k{id}\" maskUnits=\"userSpaceOnUse\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"><path d=\"{d}\" fill=\"none\" stroke=\"#fff\" stroke-width=\"{}\"/>",
                r2(l - far),
                r2(t - far),
                r2(r - l + far * 2.0),
                r2(b - t + far * 2.0),
                r2(width)
            );
            for (part, white) in hollow {
                let ink = if *white > 0.0 { "#fff" } else { "#000" };
                let _ = write!(
                    defs,
                    "<path d=\"{d}\" fill=\"none\" stroke=\"{ink}\" stroke-width=\"{}\"/>",
                    r2(width * part)
                );
            }
            defs.push_str("</mask>");
            let _ = write!(more, " mask=\"url(#k{id})\"");
        }
        let css = clear(c, "StrokeTransparencySetting");
        out.push_str(&svg(m, &format!(
            "<defs>{defs}</defs><path d=\"{d}\" fill=\"none\" stroke=\"{color}\" stroke-width=\"{}\"{more} style=\"{css}\"/>",
            r2(width)
        )));
    }

    fn picture(&mut self, e: &El, m: &M, frame: Edges, out: &mut String) {
        if e.at("Visible") == Some("false") {
            return;
        }
        let own = then(m, &matrix(e));
        let box_ = e
            .down("Properties/GraphicBounds")
            .map(|b| ["Left", "Top", "Right", "Bottom"].map(|s| b.num(s).unwrap_or(0.0)));
        let b = box_.filter(|b| b[2] > b[0] && b[3] > b[1]);
        let link = e.kid("Link");
        let uri = link.and_then(|l| l.at("LinkResourceURI")).unwrap_or("");
        let data = e.down("Properties/Contents").or_else(|| e.kid("Contents"));
        let data = data.map(|d| d.words()).filter(|d| !d.trim().is_empty());
        // 摆出来多大，图就换算到多细。
        let (w, h) = b.map_or((frame[2] - frame[0], frame[3] - frame[1]), |b| {
            (
                (b[2] - b[0]) * own[0].hypot(own[1]),
                (b[3] - b[1]) * own[2].hypot(own[3]),
            )
        });
        let found = self.find(uri, data.as_deref(), (w, h));
        let css = {
            let c = self.styles.of(e, "AppliedObjectStyle");
            clear(&c, "TransparencySetting")
        };
        match found {
            Some(i) => {
                let (m, b) = match b {
                    Some(b) => (own, b),
                    None => (*m, frame),
                };
                out.push_str(&svg(&m, &format!(
                    "<image href=\"pic:{i}\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" preserveAspectRatio=\"none\" style=\"{css}\"/>",
                    r2(b[0]), r2(b[1]), r2(b[2] - b[0]), r2(b[3] - b[1])
                )));
            }
            None => {
                let name = super::file_name(uri);
                let _ = write!(
                    out,
                    "<div class=\"o miss\" style=\"{}width:{}pt;height:{}pt\">{}</div>",
                    place(m, frame[0], frame[1]),
                    r2(frame[2] - frame[0]),
                    r2(frame[3] - frame[1]),
                    escape(&name)
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn frame(
        &mut self,
        e: &El,
        c: &Chain,
        story: &str,
        s: &Shape,
        m: &M,
        spot: &Spot<'_>,
        out: &mut String,
    ) {
        let p = c.within("TextFramePreference");
        let vertical = self.vertical(story);
        let all: Vec<f64> = match p.list("InsetSpacing") {
            Some(l) if !l.kids.is_empty() => (l.kids.iter())
                .map(|k| k.words().trim().parse().unwrap_or(0.0))
                .collect(),
            _ => numbers(p.at("InsetSpacing").unwrap_or("")),
        };
        // 上、左、下、右。
        let [it, il, ib, ir] = match all.len() {
            4 => [all[0], all[1], all[2], all[3]],
            1 => [all[0]; 4],
            _ => [0.0; 4],
        };
        let [l, t, r, b] = s.edges;
        let (w, h) = (r - l, b - t);
        let (iw, ih) = ((w - il - ir).max(1.0), (h - it - ib).max(1.0));
        let n = p.num("TextColumnCount").unwrap_or(1.0).clamp(1.0, 40.0) as usize;
        let gap = p.num("TextColumnGutter").unwrap_or(12.0).max(0.0);
        let along = if vertical { ih } else { iw };
        let size = ((along - gap * (n as f64 - 1.0)) / n as f64).max(1.0);
        let own = e.at("Self").unwrap_or("");
        let vj = match p.at("VerticalJustification") {
            Some("CenterAlign") => "mid",
            Some("BottomAlign") => "end",
            Some("JustifyAlign") => "all",
            _ => "",
        };
        let first = match p.at("FirstBaselineOffset") {
            Some("CapHeight") => "cap",
            Some("LeadingOffset") => "lead",
            Some("XHeight") => "x",
            Some("EmboxHeight") => "em",
            Some("FixedHeight") => "fixed",
            _ => "d",
        };
        let least = p.num("MinimumFirstBaselineOffset").unwrap_or(0.0);
        let _ = write!(
            out,
            "<div class=\"o\" style=\"{}width:{}pt;height:{}pt\"",
            place(m, l, t),
            r2(w),
            r2(h)
        );
        let key = match spot.master {
            true => format!("{own}m{}", spot.index),
            false => own.to_owned(),
        };
        let inline = spot.inline;
        if !inline && self.placed.contains(&key) {
            // 跨两页的，另一页上照抄排好的。
            let _ = write!(out, " data-copy=\"f{}\"></div>", escape(&key));
            return;
        }
        let _ = write!(out, " id=\"f{}\">", escape(&key));
        // 不是方的，或者有要绕开的东西：说明每一栏里一条条带子两边各让开多少。
        let round = s.lines.len() != 1
            || s.lines[0].points.len() != 4
            || !{
                let box_ = corners(s.edges);
                (s.lines[0].points.iter()).all(|p| {
                    p[0] == p[1]
                        && p[1] == p[2]
                        && box_
                            .iter()
                            .any(|c| (c.0 - p[1].0).hypot(c.1 - p[1].1) < 0.5)
                })
            };
        let ignore = p.on("IgnoreWrap");
        let near: Vec<&Wrap> = (spot.wraps.iter())
            .filter(|w| !ignore && !self.path.contains(&w.owner))
            .collect();
        for k in 0..n {
            let go = (size + gap) * k as f64;
            let (x, y, w, h) = match vertical {
                true => (il, it + go, iw, size),
                false => (il + go, it, size, ih),
            };
            let class = if vertical { " v" } else { "" };
            let _ = write!(
                out,
                "<div class=\"frame{class} {vj}\"{} data-first=\"{first} {}\"{} style=\"left:{}pt;top:{}pt;width:{}pt;height:{}pt\"",
                match inline {
                    true => String::new(),
                    false => format!(
                        " data-k=\"{k}\" data-g=\"{}\" data-page=\"{}\"",
                        escape(&key),
                        escape(spot.name)
                    ),
                },
                r2(least),
                if p.on("VerticalBalanceColumns") && n > 1 {
                    " data-even"
                } else {
                    ""
                },
                r2(x),
                r2(y),
                r2(w),
                r2(h),
            );
            if !vertical && !inline && (round || !near.is_empty()) {
                let own = then(m, &[1.0, 0.0, 0.0, 1.0, l + x, t + y]);
                let shape = round.then(|| s.rings(&[1.0, 0.0, 0.0, 1.0, -(l + x), -(t + y)]));
                self.keep_off(&own, (w, h), &near, shape.as_deref(), out);
            }
            out.push_str("><div class=\"c\">");
            if inline && k == 0 {
                let text = self.story(story);
                out.push_str(&text);
            }
            out.push_str("</div></div>");
        }
        out.push_str("</div>");
        if !inline {
            self.placed.insert(key.clone());
            let of = match spot.master {
                true => format!("{story}m{}", spot.index),
                false => story.to_owned(),
            };
            let list = self
                .cols
                .entry(of)
                .or_insert_with(|| (story.to_owned(), Vec::new()));
            list.1.push((own.to_owned(), key, n));
        }
    }

    /// 一栏里每一条横带，左边、右边各让出多少。
    fn keep_off(
        &mut self,
        m: &M,
        (w, h): (f64, f64),
        near: &[&Wrap],
        own: Option<&[Vec<(f64, f64)>]>,
        out: &mut String,
    ) {
        /// 几圈轮廓。
        type Rings = Vec<Vec<(f64, f64)>>;
        let Some(home) = back(m) else { return };
        let mut boxes: Vec<(Rings, &Wrap, bool)> = Vec::new();
        for o in near {
            let rings: Vec<Vec<_>> = (o.rings.iter())
                .map(|r| r.iter().map(|p| at(&home, *p)).collect())
                .collect();
            let Some(e) = around(rings.iter().flatten().copied()) else {
                continue;
            };
            let (sx, sy) = o.space;
            if e[0] - sx >= w || e[2] + sx <= 0.0 || e[1] - sy >= h || e[3] + sy <= 0.0 {
                continue;
            }
            // 整个盖住的，字没有地方可绕。
            if e[0] <= 0.5 && e[1] <= 0.5 && e[2] >= w - 0.5 && e[3] >= h - 0.5 {
                continue;
            }
            let flat = rings.iter().all(|r| {
                r.len() == 4
                    && r.iter().all(|p| {
                        ((p.0 - e[0]).abs() < 0.05 || (p.0 - e[2]).abs() < 0.05)
                            && ((p.1 - e[1]).abs() < 0.05 || (p.1 - e[3]).abs() < 0.05)
                    })
            });
            boxes.push((rings, o, flat));
        }
        if boxes.is_empty() && own.is_none() {
            return;
        }
        let mut cuts = vec![0.0, h];
        for (rings, o, flat) in &boxes {
            let Some(e) = around(rings.iter().flatten().copied()) else {
                continue;
            };
            let (from, to) = (e[1] - o.space.1, e[3] + o.space.1);
            cuts.extend([from, to]);
            if !flat {
                cuts.extend(
                    (1..)
                        .map(|i| from + 3.0 * f64::from(i))
                        .take_while(|y| *y < to)
                        .take(2000),
                );
            }
        }
        if own.is_some() {
            cuts.extend(
                (1..)
                    .map(|i| 3.0 * f64::from(i))
                    .take_while(|y| *y < h)
                    .take(2000),
            );
        }
        cuts.retain(|y| (0.0..=h).contains(y));
        cuts.sort_by(f64::total_cmp);
        cuts.dedup_by(|a, b| (*a - *b).abs() < 0.01);
        let mut bands: Vec<(f64, f64, f64)> = Vec::new();
        let (mut both, mut down) = (false, false);
        let mut beside: Option<(f64, f64)> = None;
        for v in cuts.windows(2) {
            let (y0, y1) = (v[0], v[1]);
            let mut taken: Vec<(f64, f64)> = Vec::new();
            for (rings, o, _) in &boxes {
                let Some((a, b)) = reach(rings, y0 - o.space.1, y1 + o.space.1) else {
                    continue;
                };
                down |= o.below;
                taken.push(match (o.whole, o.side) {
                    (true, _) => (0.0, w),
                    (_, -1) => (a - o.space.0, w),
                    (_, 1) => (0.0, b + o.space.0),
                    _ => (a - o.space.0, b + o.space.0),
                });
            }
            if down {
                taken.push((0.0, w));
            }
            if let Some(own) = own {
                match reach(own, (y0 + y1) / 2.0 - 0.01, (y0 + y1) / 2.0 + 0.01) {
                    Some((a, b)) => taken.extend([(f64::MIN, a), (b, f64::MAX)]),
                    None => taken.push((0.0, w)),
                }
            }
            taken.sort_by(|a, b| a.0.total_cmp(&b.0));
            // 最宽的一段空着的地方放字；两边都放不了。两边差不多宽的，和上一条带子放同一边，
            // 不然一行左、一行右。
            let (mut best, mut from, mut wide) = ((0.0, 0.0), 0.0f64, 0);
            let score = |(a, b): (f64, f64)| {
                let same =
                    beside.is_some_and(|(x, y): (f64, f64)| b.min(y) - a.max(x) > (b - a) / 2.0);
                (b - a) * if same { 1.5 } else { 1.0 }
            };
            for (a, b) in taken.into_iter().chain([(w, w)]) {
                let a = a.min(w);
                wide += u32::from(a - from > 60.0);
                if score((from, a)) > score(best) + 0.5 {
                    best = (from, a);
                }
                from = from.max(b);
            }
            both |= wide > 1;
            beside = (best.1 - best.0 < w - 0.5).then_some(best);
            if best.1 - best.0 < 14.0 {
                best = (w, w);
            }
            let (a, b) = (best.0, w - best.1);
            match bands.last_mut() {
                Some(l) if (l.1 - a).abs() < 0.01 && (l.2 - b).abs() < 0.01 => l.0 += y1 - y0,
                _ => bands.push((y1 - y0, a, b)),
            }
        }
        self.rough += usize::from(both);
        while bands.last().is_some_and(|b| b.1 < 0.01 && b.2 < 0.01) {
            bands.pop();
        }
        let all: Vec<String> = (bands.iter())
            .map(|(h, a, b)| format!("[{h:.2},{a:.2},{b:.2}]"))
            .collect();
        let _ = write!(out, " data-off=\"[{}]\"", all.join(","));
    }

    /// 沿着路径排的文字。
    fn on_path(&mut self, t: &El, s: &Shape, m: &M, out: &mut String) {
        let Some(story) = t.at("ParentStory") else {
            return;
        };
        let Some((spans, anchor)) = self.line(story) else {
            return;
        };
        self.marks += 1;
        let id = self.marks;
        let start = match anchor {
            "middle" => "50%",
            "end" => "100%",
            _ => "0",
        };
        out.push_str(&svg(m, &format!(
            "<defs><path id=\"k{id}\" d=\"{}\"/></defs><text text-anchor=\"{anchor}\"><textPath href=\"#k{id}\" startOffset=\"{start}\">{spans}</textPath></text>",
            s.path()
        )));
    }
}

/// `y0` 到 `y1` 这一条里，从哪儿占到哪儿。
fn reach(rings: &[Vec<(f64, f64)>], y0: f64, y1: f64) -> Option<(f64, f64)> {
    let mut out: Option<(f64, f64)> = None;
    let mut add = |x: f64| {
        let o = out.get_or_insert((x, x));
        *o = (o.0.min(x), o.1.max(x));
    };
    for r in rings {
        for (i, a) in r.iter().enumerate() {
            let b = r[(i + 1) % r.len()];
            let (a, b) = if a.1 <= b.1 { (*a, b) } else { (b, *a) };
            if b.1 <= y0 || a.1 >= y1 {
                continue;
            }
            let x = |y: f64| match b.1 - a.1 {
                d if d.abs() < 1e-9 => None,
                d => Some(a.0 + (b.0 - a.0) * (y - a.1) / d),
            };
            for (p, y) in [(a, y0), (b, y1)] {
                match x(y) {
                    Some(x) if y > a.1 && y < b.1 => add(x),
                    _ if p.1 >= y0 && p.1 <= y1 => add(p.0),
                    _ => {}
                }
            }
        }
    }
    out.filter(|o| o.1 - o.0 > 0.01)
}

/// 线头，尖在原点，朝右。
fn tip_of(name: &str, color: &str) -> String {
    let fill = |d: &str| format!("<path d=\"{d}\" fill=\"{color}\"/>");
    let line = |d: &str| format!("<path d=\"{d}\" fill=\"none\" stroke=\"{color}\"/>");
    match name {
        "SimpleArrowHead" => line("M-4 -3L0 0L-4 3"),
        "SimpleWideArrowHead" => line("M-3 -4L0 0L-3 4"),
        "TriangleArrowHead" => fill("M-6 -2.5L0 0L-6 2.5Z"),
        "TriangleWideArrowHead" => fill("M-5 -4L0 0L-5 4Z"),
        "CircleArrowHead" => line("M0 0A2.5 2.5 0 1 1 -5 0A2.5 2.5 0 1 1 0 0Z"),
        "CircleSolidArrowHead" => fill("M0 0A2.5 2.5 0 1 1 -5 0A2.5 2.5 0 1 1 0 0Z"),
        "SquareArrowHead" => line("M0 -2.5H-5V2.5H0Z"),
        "SquareSolidArrowHead" => fill("M0 -2.5H-5V2.5H0Z"),
        "BarArrowHead" => line("M0 -4V4"),
        "CurvedArrowHead" => fill("M-6 -3Q-3 -1 0 0Q-3 1 -6 3Q-4.5 0 -6 -3Z"),
        _ => fill("M-6 -3L0 0L-6 3L-4.5 0Z"),
    }
}
