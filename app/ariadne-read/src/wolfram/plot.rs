//! 平面的图（`GraphicsBox`）：线、多边形、点、文字、点阵，连同坐标轴和刻度，画成 SVG。

use std::fmt::Write as _;

use base64::Engine as _;

use super::boxes::{self, TEXT};
use super::expr::{Ex, option, rule};
use super::pack;
use crate::office::xml::escape;
use crate::pixels::Rgba;

/// SVG 最多写这么长。
const LONG: usize = 48 << 20;
/// 图套图最多几层。
const DEEP: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color(pub [f64; 3], pub f64);

impl Color {
    pub fn hex(&self) -> String {
        let b = self.0.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
        format!("#{:02x}{:02x}{:02x}", b[0], b[1], b[2])
    }
}

/// `RGBColor[…]` 一类。
pub fn color(e: &Ex) -> Option<Color> {
    let a = e.args();
    // 一组数写在一个列表里的。
    let a = match a {
        [Ex::List(inner), ..] => &inner[..],
        a => a,
    };
    let v: Vec<f64> = a.iter().map_while(Ex::num).collect();
    let at = |i: usize, or: f64| v.get(i).copied().unwrap_or(or);
    Some(match e.name() {
        "RGBColor" if v.len() >= 3 => Color([v[0], v[1], v[2]], at(3, 1.0)),
        "GrayLevel" if !v.is_empty() => Color([v[0]; 3], at(1, 1.0)),
        "Hue" if !v.is_empty() => {
            let (h, s, b) = (v[0].rem_euclid(1.0) * 6.0, at(1, 1.0), at(2, 1.0));
            let part = |n: f64| {
                let k = (n + h) % 6.0;
                b - b * s * k.min(4.0 - k).clamp(0.0, 1.0)
            };
            Color([part(5.0), part(3.0), part(1.0)], at(3, 1.0))
        }
        "CMYKColor" if v.len() >= 4 => {
            let part = |c: f64| (1.0 - c) * (1.0 - v[3]);
            Color([part(v[0]), part(v[1]), part(v[2])], at(4, 1.0))
        }
        "Opacity" => return a.get(1).and_then(color).map(|c| Color(c.0, at(0, 1.0))),
        _ => return None,
    })
}

/// 样式里的字色，写成 `#rrggbb`；黑的不算。
pub fn color_of(style: &[Ex]) -> Option<String> {
    let c = option(style, "FontColor").and_then(color)?;
    (c.0 != [0.0; 3]).then(|| c.hex())
}

/// 一个位置：坐标，加上屏幕上再挪多少；`scaled` 的坐标是图框的几分之几。
#[derive(Clone, Copy, Debug, Default)]
struct P {
    x: f64,
    y: f64,
    dx: f64,
    dy: f64,
    scaled: bool,
}

/// 现在的样式：颜色、面的颜色、边、粗细、点的大小、虚线、箭头、字号。
#[derive(Clone, Debug)]
pub struct Pen {
    pub color: Color,
    pub face: Option<Color>,
    pub edge: Option<(Color, f64)>,
    pub width: f64,
    pub dot: f64,
    pub dash: Vec<f64>,
    pub head: f64,
    pub size: f64,
}

impl Default for Pen {
    fn default() -> Pen {
        Pen {
            color: Color([0.0; 3], 1.0),
            face: None,
            edge: None,
            width: 1.0,
            dot: 3.5,
            dash: Vec::new(),
            head: 11.0,
            size: 10.0,
        }
    }
}

enum Item {
    Path {
        parts: Vec<Vec<P>>,
        /// 每三个点一段的曲线。
        curve: bool,
        closed: bool,
        stroke: Option<(Color, f64, Vec<f64>)>,
        fill: Option<Color>,
        head: f64,
    },
    Dots(Vec<P>, Color, f64),
    Disk {
        at: P,
        r: (f64, f64),
        arc: Option<(f64, f64)>,
        stroke: Option<(Color, f64, Vec<f64>)>,
        fill: Option<Color>,
    },
    Text {
        at: P,
        align: (f64, f64),
        words: String,
        color: Color,
        size: f64,
        turn: f64,
    },
    Image(String, P, P),
    Inset(String, (f64, f64), P, (f64, f64)),
}

/// 收集要画的东西。
struct Drawing<'l> {
    items: Vec<Item>,
    lost: &'l mut usize,
    deep: usize,
    /// 图有多宽（像素）：按比例写的粗细要用。
    width: f64,
}

/// `GraphicsComplexBox` 里大家共用的点和颜色。
#[derive(Clone, Copy, Default)]
struct Shared<'a> {
    points: Option<&'a [Ex]>,
    colors: Option<&'a [Ex]>,
}

pub fn pair(e: &Ex) -> Option<(f64, f64)> {
    match e {
        Ex::List(a) => match &a[..] {
            [x, y] => Some((x.num()?, y.num()?)),
            _ => None,
        },
        _ => None,
    }
}

fn place(e: &Ex, shared: Shared) -> Option<P> {
    if let (Ex::Int(i), Some(all)) = (e, shared.points) {
        return place(all.get(usize::try_from(i - 1).ok()?)?, Shared::default());
    }
    let a = e.args();
    match e {
        Ex::List(_) => {
            let (x, y) = pair(e)?;
            Some(P {
                x,
                y,
                ..P::default()
            })
        }
        Ex::Call(n, _) => match &**n {
            "Scaled" | "ImageScaled" => {
                let (x, y) = pair(a.first()?)?;
                Some(P {
                    x,
                    y,
                    scaled: true,
                    ..P::default()
                })
            }
            "Offset" => {
                let (dx, dy) = pair(a.first()?)?;
                let on = a.get(1).and_then(|p| place(p, shared)).unwrap_or_default();
                Some(P { dx, dy, ..on })
            }
            "NCache" => place(a.get(1)?, shared),
            _ => None,
        },
        _ => None,
    }
}

/// 一条线，或者几条。
fn lines(e: &Ex, shared: Shared) -> Vec<Vec<P>> {
    let opened = pack::open(e);
    let e = opened.as_ref().unwrap_or(e);
    // 带洞的多边形：`点 -> 哪几个`。
    if let Some((points, which)) = rule(e) {
        let own = Shared {
            points: Some(points.args()),
            ..shared
        };
        return lines(which, own);
    }
    if e.is("NCache") {
        return e
            .args()
            .get(1)
            .map(|e| lines(e, shared))
            .unwrap_or_default();
    }
    let all = e.args();
    let Some(first) = all.first() else {
        return Vec::new();
    };
    match place(first, shared) {
        Some(_) => vec![all.iter().filter_map(|p| place(p, shared)).collect()],
        None => all.iter().flat_map(|a| lines(a, shared)).collect(),
    }
}

/// 样式指令改 `pen`；不是指令返回 `false`。
pub fn directive(e: &Ex, pen: &mut Pen, width: f64) -> bool {
    let a = e.args();
    let first = a.first();
    if let Some(c) = color(e) {
        pen.color = c;
        pen.face = None;
        return true;
    }
    let number = first.and_then(Ex::num);
    // 按图宽写的，或者用像素写的。
    let wide = |by: f64| match first {
        Some(Ex::Sym(s)) => match &**s {
            "Tiny" => 0.5,
            "Small" => 0.7,
            "Medium" => 1.2,
            "Large" => 2.0,
            _ => 1.0,
        },
        _ => number.unwrap_or(0.0) * by,
    };
    match e.name() {
        "Directive" => {
            for d in a.iter().flat_map(|d| match d {
                Ex::List(l) => &l[..],
                d => std::slice::from_ref(d),
            }) {
                directive(d, pen, width);
            }
        }
        "Opacity" => {
            let v = number.unwrap_or(1.0);
            pen.color.1 = v;
            if let Some(f) = &mut pen.face {
                f.1 = v;
            }
        }
        "AbsoluteThickness" => pen.width = wide(1.0),
        "Thickness" => pen.width = wide(width),
        "AbsolutePointSize" => pen.dot = wide(1.0),
        "PointSize" => pen.dot = wide(width).max(1.0),
        "AbsoluteDashing" | "Dashing" => {
            let by = if e.name() == "Dashing" { width } else { 1.0 };
            pen.dash = match first {
                Some(Ex::List(l)) => l
                    .iter()
                    .filter_map(|d| match d {
                        Ex::Sym(s) => Some(if &**s == "Large" { 8.0 } else { 4.0 }),
                        d => Some((d.num()? * by).max(0.5)),
                    })
                    .collect(),
                Some(Ex::Sym(_)) => vec![4.0, 4.0],
                Some(v) => v
                    .num()
                    .map(|v| vec![(v * by).max(0.5); 2])
                    .unwrap_or_default(),
                None => Vec::new(),
            };
        }
        "EdgeForm" => {
            let mut own = pen.clone();
            own.width = 1.0;
            pen.edge = match first {
                None => None,
                Some(Ex::Sym(s)) if &**s == "None" => None,
                Some(d) => {
                    let list = Ex::call("Directive", vec![d.clone()]);
                    directive(&list, &mut own, width);
                    Some((own.color, own.width))
                }
            };
        }
        "FaceForm" => {
            let mut own = pen.clone();
            match first {
                None => own.color.1 = 0.0,
                Some(Ex::Sym(s)) if &**s == "None" => own.color.1 = 0.0,
                Some(d) => {
                    let list = Ex::call("Directive", vec![d.clone()]);
                    directive(&list, &mut own, width);
                }
            }
            pen.face = Some(own.color);
        }
        "Arrowheads" => {
            pen.head = match first {
                Some(Ex::Sym(s)) if &**s == "Small" => 7.0,
                Some(Ex::Sym(s)) if &**s == "Large" => 16.0,
                Some(Ex::List(l)) => l
                    .iter()
                    .filter_map(|h| h.num().or_else(|| h.args().first()?.num()))
                    .fold(0.0, |a, b| f64::max(a, b.abs() * width)),
                _ => number.map_or(11.0, |v| v.abs() * width),
            };
        }
        "CapForm" | "JoinForm" | "Texture" | "Glow" | "Specularity" | "Lighting" => {}
        "Rule" | "RuleDelayed" => {
            if let Some((k, v)) = rule(e)
                && k.name() == "FontSize"
                && let Some(v) = v.num()
            {
                pen.size = v;
            }
        }
        _ => return false,
    }
    true
}

/// 线的颜色、宽度和虚线。
type Line = (Color, f64, Vec<f64>);

impl Drawing<'_> {
    fn line(&self, pen: &Pen) -> Option<Line> {
        (pen.color.1 > 0.0).then(|| (pen.color, pen.width, pen.dash.clone()))
    }

    fn filled(&self, pen: &Pen) -> (Option<Line>, Option<Color>) {
        let edge = pen.edge.map(|(c, w)| (c, w, Vec::new()));
        let face = pen.face.unwrap_or(pen.color);
        (edge, (face.1 > 0.0).then_some(face))
    }

    /// 一样东西；一个列表里的样式只管到列表末尾。
    fn draw(&mut self, e: &Ex, pen: &mut Pen, shared: Shared, deep: usize) {
        if deep > 200 {
            return;
        }
        let a = e.args();
        if let Ex::List(all) = e {
            let mut own = pen.clone();
            for k in all {
                self.draw(k, &mut own, shared, deep + 1);
            }
            return;
        }
        if directive(e, pen, self.width) {
            return;
        }
        let Ex::Call(name, _) = e else { return };
        let Some(first) = a.first() else { return };
        let centre = |i: usize| a.get(i).and_then(|p| place(p, shared));
        match &**name {
            "TagBox" | "InterpretationBox" | "TooltipBox" | "ButtonBox" | "MouseoverBox"
            | "GraphicsGroupBox" | "AnnotationBox" | "EventHandlerBox" | "DynamicBox"
            | "StatusAreaBox" | "PopupWindowBox" | "ActionMenuBox" => {
                self.draw(first, pen, shared, deep + 1);
            }
            "PaneSelectorBox" => {
                let picked = boxes::shown(e).into_owned();
                if &picked != e {
                    self.draw(&picked, pen, shared, deep + 1);
                }
            }
            "StyleBox" => {
                let mut own = pen.clone();
                for d in &a[1..] {
                    directive(d, &mut own, self.width);
                }
                self.draw(first, &mut own, shared, deep + 1);
            }
            "GraphicsComplexBox" => {
                let points = pack::open(first);
                let points = points.as_ref().unwrap_or(first).args();
                let colors = option(a, "VertexColors");
                let opened = colors.and_then(pack::open);
                let colors = opened.as_ref().or(colors).map(Ex::args);
                let own = Shared {
                    points: Some(points),
                    colors,
                };
                if let Some(inner) = a.get(1) {
                    let mut pen = pen.clone();
                    self.draw(inner, &mut pen, own, deep + 1);
                }
            }
            "LineBox" => {
                let stroke = self.line(pen);
                self.path(lines(first, shared), false, false, stroke, None, 0.0);
            }
            "ArrowBox" => {
                let (inner, curve) = match first {
                    Ex::Call(n, a) if n.ends_with("Box") => (a.first(), &**n == "BezierCurveBox"),
                    e => (Some(e), false),
                };
                let parts = inner.map(|e| lines(e, shared)).unwrap_or_default();
                let stroke = self.line(pen);
                self.path(parts, curve, false, stroke, None, pen.head);
            }
            "BezierCurveBox" => {
                let stroke = self.line(pen);
                self.path(lines(first, shared), true, false, stroke, None, 0.0);
            }
            "BSplineCurveBox" => {
                let parts = lines(first, shared)
                    .into_iter()
                    .map(|p| spline(&p))
                    .collect();
                let stroke = self.line(pen);
                self.path(parts, false, false, stroke, None, 0.0);
            }
            "PolygonBox" => {
                let (stroke, fill) = self.filled(pen);
                let colors = option(a, "VertexColors");
                let opened = colors.and_then(pack::open);
                let own = opened.as_ref().or(colors).map(Ex::args);
                self.polygons(first, shared, own, stroke, fill);
            }
            "FilledCurveBox" | "JoinedCurveBox" => {
                let (stroke, fill) = match &**name {
                    "FilledCurveBox" => self.filled(pen),
                    _ => (self.line(pen), None),
                };
                if let Some(points) = a.get(1).filter(|p| matches!(p, Ex::List(_) | Ex::Call(..))) {
                    let parts = segments(first, points, shared);
                    let closed = &**name == "FilledCurveBox";
                    self.path(parts, true, closed, stroke, fill, 0.0);
                }
            }
            "RectangleBox" => {
                let from = place(first, shared).unwrap_or_default();
                let to = centre(1).unwrap_or(P {
                    x: from.x + 1.0,
                    y: from.y + 1.0,
                    ..from
                });
                let (stroke, fill) = self.filled(pen);
                let at = |x: P, y: P| P {
                    y: y.y,
                    dy: y.dy,
                    ..x
                };
                let ring = vec![from, at(to, from), to, at(from, to)];
                self.path(vec![ring], false, true, stroke, fill, 0.0);
            }
            "DiskBox" | "CircleBox" => {
                let r = match a.get(1) {
                    Some(r @ Ex::List(_)) => pair(r).unwrap_or((1.0, 1.0)),
                    Some(r) => r.num().map_or((1.0, 1.0), |r| (r, r)),
                    None => (1.0, 1.0),
                };
                let arc = a.get(2).and_then(pair);
                let (stroke, fill) = match &**name {
                    "DiskBox" => self.filled(pen),
                    _ => (self.line(pen), None),
                };
                // 几个圆心写在一起的。
                let all = match place(first, shared) {
                    Some(p) => vec![p],
                    None => lines(first, shared).concat(),
                };
                for at in all {
                    let (stroke, fill) = (stroke.clone(), fill);
                    self.items.push(Item::Disk {
                        at,
                        r,
                        arc,
                        stroke,
                        fill,
                    });
                }
            }
            "PointBox" => {
                let all = match place(first, shared) {
                    Some(p) => vec![p],
                    None => lines(first, shared).concat(),
                };
                self.items
                    .push(Item::Dots(all, pen.face.unwrap_or(pen.color), pen.dot));
            }
            "InsetBox" => self.inset(e, pen, shared),
            "RasterBox" => match raster(e) {
                Some((png, from, to)) => self.items.push(Item::Image(png, from, to)),
                None => *self.lost += 1,
            },
            "GeometricTransformationBox" => {
                let from = self.items.len();
                self.draw(first, pen, shared, deep + 1);
                self.moved(from, a.get(1));
            }
            n if n.ends_with("Box") => {
                // 不认识的外壳看看里面，图形就数一下。
                match first {
                    Ex::List(_) | Ex::Call(..) if !matches!(first, Ex::List(l) if l.first().is_some_and(|f| f.num().is_some())) =>
                    {
                        self.draw(first, pen, shared, deep + 1);
                    }
                    _ => *self.lost += 1,
                }
            }
            _ => {}
        }
    }

    /// 平移、旋转、缩放：矩阵和位移，可以有几个（每个画一份，这里只取第一个）。
    fn moved(&mut self, from: usize, how: Option<&Ex>) {
        let Some(how) = how else { return };
        let read = |e: &Ex| -> Option<([f64; 4], (f64, f64))> {
            if let Some((x, y)) = pair(e) {
                return Some(([1.0, 0.0, 0.0, 1.0], (x, y)));
            }
            let a = e.args();
            let m = a.first()?.args();
            let (r1, r2) = (pair(m.first()?)?, pair(m.get(1)?)?);
            let by = a.get(1).and_then(pair).unwrap_or_default();
            Some(([r1.0, r1.1, r2.0, r2.1], by))
        };
        let Some((m, by)) = read(how).or_else(|| read(how.args().first()?)) else {
            *self.lost += 1;
            return;
        };
        let turn = |p: &mut P| {
            if !p.scaled {
                let (x, y) = (p.x, p.y);
                p.x = m[0] * x + m[1] * y + by.0;
                p.y = m[2] * x + m[3] * y + by.1;
            }
        };
        for item in &mut self.items[from..] {
            match item {
                Item::Path { parts, .. } => parts.iter_mut().flatten().for_each(turn),
                Item::Dots(all, ..) => all.iter_mut().for_each(turn),
                Item::Disk { at, r, .. } => {
                    turn(at);
                    let by = (m[0] * m[3] - m[1] * m[2]).abs().sqrt();
                    *r = (r.0 * by, r.1 * by);
                }
                Item::Text { at, .. } | Item::Inset(_, _, at, _) => turn(at),
                Item::Image(_, a, b) => {
                    turn(a);
                    turn(b);
                }
            }
        }
    }

    fn path(
        &mut self,
        parts: Vec<Vec<P>>,
        curve: bool,
        closed: bool,
        stroke: Option<(Color, f64, Vec<f64>)>,
        fill: Option<Color>,
        head: f64,
    ) {
        if parts.iter().any(|p| !p.is_empty()) && (stroke.is_some() || fill.is_some()) {
            self.items.push(Item::Path {
                parts,
                curve,
                closed,
                stroke,
                fill,
                head,
            });
        }
    }

    fn polygons(
        &mut self,
        e: &Ex,
        shared: Shared,
        own: Option<&[Ex]>,
        stroke: Option<(Color, f64, Vec<f64>)>,
        fill: Option<Color>,
    ) {
        let opened = pack::open(e);
        let e = opened.as_ref().unwrap_or(e);
        let Some(colors) = own.or(shared.colors) else {
            // 一样颜色的画成一条路径，相邻的之间不露缝。
            return self.path(lines(e, shared), false, true, stroke, fill, 0.0);
        };
        // 每个角一种颜色：取平均。
        let shade = |i: usize| -> Option<Color> {
            let c = colors.get(i)?;
            color(c).or_else(|| {
                let v: Vec<f64> = c.args().iter().map_while(Ex::num).collect();
                (v.len() >= 3).then(|| Color([v[0], v[1], v[2]], 1.0))
            })
        };
        let one = |p: &Ex| p.args().first().is_some_and(|f| place(f, shared).is_some());
        let all = match one(e) {
            true => std::slice::from_ref(e),
            false => e.args(),
        };
        let mut nth = 0;
        for p in all {
            let corners = p.args();
            let picked: Vec<Color> = corners
                .iter()
                .enumerate()
                .filter_map(|(i, c)| match c {
                    Ex::Int(v) if own.is_none() => shade(usize::try_from(v - 1).ok()?),
                    _ => shade(nth + i),
                })
                .collect();
            nth += corners.len();
            let n = picked.len().max(1) as f64;
            let sum = |i: usize| picked.iter().map(|c| c.0[i]).sum::<f64>() / n;
            let mean = match picked.is_empty() {
                true => fill,
                false => Some(Color([sum(0), sum(1), sum(2)], fill.map_or(1.0, |f| f.1))),
            };
            let edge = stroke.clone().or(mean.map(|c| (c, 0.6, Vec::new())));
            self.path(lines(p, shared), false, true, edge, mean, 0.0);
        }
    }

    fn inset(&mut self, e: &Ex, pen: &Pen, shared: Shared) {
        let a = e.args();
        let what = boxes::shown(&a[0]);
        let at = a.get(1).and_then(|p| place(p, shared));
        let at = at.unwrap_or(P {
            x: 0.5,
            y: 0.5,
            scaled: true,
            ..P::default()
        });
        let side = |e: &Ex| match e.name() {
            "Left" | "Bottom" => -1.0,
            "Right" | "Top" => 1.0,
            "Center" | "Baseline" | "Axis" => 0.0,
            _ => e.num().unwrap_or(0.0),
        };
        let align = match a.get(2) {
            Some(Ex::List(l)) if l.len() == 2 => (side(&l[0]), side(&l[1])),
            Some(e @ Ex::Call(..)) if e.name() == "ImageScaled" => {
                let (x, y) = e.args().first().and_then(pair).unwrap_or((0.5, 0.5));
                (x * 2.0 - 1.0, y * 2.0 - 1.0)
            }
            Some(e @ Ex::Sym(_)) => (side(e), 0.0),
            _ => (0.0, 0.0),
        };
        if boxes::has_picture(&what) {
            if self.deep >= DEEP {
                *self.lost += 1;
                return;
            }
            let made = match what.name() {
                "GraphicsBox" => draw(&what, self.lost, self.deep + 1),
                _ => None,
            };
            match made {
                Some((svg, size)) => {
                    self.items.push(Item::Inset(svg, size, at, align));
                }
                None => *self.lost += 1,
            }
            return;
        }
        let words = boxes::linear(&what, &TEXT);
        if words.trim().is_empty() {
            return;
        }
        let mut own = pen.clone();
        style(&a[0], &mut own);
        let turn = a
            .get(4)
            .and_then(pair)
            .map_or(0.0, |(x, y)| y.atan2(x).to_degrees());
        self.items.push(Item::Text {
            at,
            align,
            words,
            color: Color(own.color.0, own.color.1),
            size: own.size,
            turn,
        });
    }
}

/// 套在文字外面的字号、颜色。
fn style(e: &Ex, pen: &mut Pen) {
    let mut e = e;
    for _ in 0..16 {
        let a = e.args();
        if e.is("StyleBox") {
            if let Some(c) = option(a, "FontColor")
                .and_then(color)
                .or_else(|| a.iter().find_map(color))
            {
                pen.color = c;
            }
            let size = a.iter().find_map(|s| match s {
                Ex::Int(_) | Ex::Real(_) => s.num(),
                _ => None,
            });
            if let Some(v) = option(a, "FontSize").and_then(Ex::num).or(size) {
                pen.size = v;
            }
        }
        match (e, a.first()) {
            (Ex::Call(..), Some(inner @ Ex::Call(..))) => e = inner,
            _ => return,
        }
    }
}

/// 均匀的三次 B 样条，两头固定。
fn spline(p: &[P]) -> Vec<P> {
    if p.len() < 3 {
        return p.to_vec();
    }
    let mut c = vec![p[0], p[0]];
    c.extend_from_slice(p);
    c.extend([p[p.len() - 1]; 2]);
    let mut out = Vec::new();
    for w in c.windows(4) {
        for i in 0..8 {
            let t = f64::from(i) / 8.0;
            let b = [
                (1.0 - t).powi(3),
                3.0 * t.powi(3) - 6.0 * t * t + 4.0,
                -3.0 * t.powi(3) + 3.0 * t * t + 3.0 * t + 1.0,
                t.powi(3),
            ];
            let sum = |f: fn(&P) -> f64| w.iter().zip(b).map(|(p, b)| f(p) * b).sum::<f64>() / 6.0;
            out.push(P {
                x: sum(|p| p.x),
                y: sum(|p| p.y),
                ..p[0]
            });
        }
    }
    out.push(p[p.len() - 1]);
    out
}

/// 几段连成的轮廓：每段写着是直线还是曲线、用掉几个点。都换成曲线（三个点一段）。
fn segments(kinds: &Ex, points: &Ex, shared: Shared) -> Vec<Vec<P>> {
    let opened = pack::open(points);
    let points = opened.as_ref().unwrap_or(points);
    let mut out = Vec::new();
    for (kinds, points) in kinds.args().iter().zip(points.args()) {
        let unpacked = pack::open(points);
        let points = unpacked.as_ref().unwrap_or(points);
        let all: Vec<P> = points
            .args()
            .iter()
            .filter_map(|p| place(p, shared))
            .collect();
        let Some(&start) = all.first() else { continue };
        let mut path = vec![start];
        let (mut last, mut at) = (start, 0);
        for k in kinds.args() {
            let k: Vec<usize> = k
                .args()
                .iter()
                .map(|v| v.num().unwrap_or(0.0) as usize)
                .collect();
            let [kind, n, ..] = k[..] else { continue };
            let mut part = all.get(at..(at + n).min(all.len())).unwrap_or_default();
            // 第一段把起点也算在里面。
            if at == 0 {
                part = part.get(1..).unwrap_or_default();
            }
            at += n;
            match kind {
                1 if part.len() % 3 == 0 => path.extend_from_slice(part),
                _ => {
                    for &p in part {
                        path.extend([last, p, p]);
                        last = p;
                    }
                }
            }
            last = *path.last().unwrap_or(&start);
        }
        out.push(path);
    }
    out
}

/// 点阵：PNG（base64）和两个角。
fn raster(e: &Ex) -> Option<(String, P, P)> {
    let a = e.args();
    let data = pack::open(&a[0]);
    let rows = data.as_ref().unwrap_or(&a[0]).args();
    let (w, h) = (rows.first()?.args().len(), rows.len());
    if w == 0 || w.checked_mul(h)? > 64 << 20 {
        return None;
    }
    let (low, high) = a.get(2).and_then(pair).unwrap_or((0.0, 1.0));
    let by = |v: f64| ((v - low) / (high - low) * 255.0).round().clamp(0.0, 255.0) as u8;
    let paint = option(a, "ColorFunction").map(Ex::name).unwrap_or_default();
    let mut data = Vec::with_capacity(w * h * 4);
    for row in rows {
        let row = row.args();
        for i in 0..w {
            let Some(cell) = row.get(i) else {
                data.extend([0; 4]);
                continue;
            };
            let v: Vec<f64> = match cell {
                Ex::List(l) => l.iter().map(|v| v.num().unwrap_or(0.0)).collect(),
                v => match (v.num(), color(v)) {
                    (Some(v), _) => vec![v],
                    (None, Some(c)) => {
                        let c = Color(
                            c.0.map(|v| low + v * (high - low)),
                            low + c.1 * (high - low),
                        );
                        vec![c.0[0], c.0[1], c.0[2], c.1]
                    }
                    _ => vec![low],
                },
            };
            data.extend(match (&v[..], paint) {
                ([h, s, b], "Hue") => {
                    let c = Ex::call(
                        "Hue",
                        [h, s, b].map(|v| Ex::Real((v - low) / (high - low))).into(),
                    );
                    let c = color(&c)?.0.map(|v| (v * 255.0).round() as u8);
                    [c[0], c[1], c[2], 255]
                }
                ([c, m, y, k], "CMYKColor") => {
                    let ink = |v: f64| (255 - u32::from(by(v))) * (255 - u32::from(by(*k))) / 255;
                    [ink(*c) as u8, ink(*m) as u8, ink(*y) as u8, 255]
                }
                ([r, g, b, a, ..], _) => [by(*r), by(*g), by(*b), by(*a)],
                ([r, g, b], _) => [by(*r), by(*g), by(*b), 255],
                ([g, a], _) => [by(*g), by(*g), by(*g), by(*a)],
                ([g], _) => [by(*g), by(*g), by(*g), 255],
                _ => [0; 4],
            });
        }
    }
    let png = crate::office::draw::png(&Rgba {
        w: w as u32,
        h: h as u32,
        data,
    })?;
    let png = base64::engine::general_purpose::STANDARD.encode(png);
    let corner = |i: usize| {
        a.get(1)?
            .args()
            .get(i)
            .and_then(|p| place(p, Shared::default()))
    };
    let from = corner(0).unwrap_or_default();
    let to = corner(1).unwrap_or(P {
        x: w as f64,
        y: h as f64,
        ..P::default()
    });
    Some((png, from, to))
}

pub fn svg(e: &Ex, lost: &mut usize) -> Option<String> {
    Some(draw(e, lost, 0)?.0)
}

/// 选项摊平：有的多包了一层列表。
pub fn options(e: &Ex) -> Vec<Ex> {
    let mut out = Vec::new();
    for a in e.args().iter().skip(1) {
        match a {
            Ex::List(l) => out.extend(l.iter().cloned()),
            a => out.push(a.clone()),
        }
    }
    out
}

fn draw(e: &Ex, lost: &mut usize, deep: usize) -> Option<(String, (f64, f64))> {
    let opts = options(e);
    let get = |name: &str| option(&opts, name);
    let (mut wide, mut high) = (None, None);
    match get("ImageSize") {
        Some(Ex::List(l)) => {
            wide = l.first().and_then(Ex::num);
            high = l.get(1).and_then(Ex::num);
        }
        Some(v) => {
            wide = v.num().or(match v.name() {
                "Tiny" => Some(100.0),
                "Small" => Some(180.0),
                "Medium" => Some(360.0),
                "Large" => Some(576.0),
                _ => None,
            });
        }
        None => {}
    }
    let full = wide.unwrap_or(360.0).clamp(4.0, 4000.0);
    let mut d = Drawing {
        items: Vec::new(),
        lost,
        deep,
        width: full,
    };
    for part in [get("Prolog"), e.args().first(), get("Epilog")]
        .into_iter()
        .flatten()
    {
        d.draw(part, &mut Pen::default(), Shared::default(), 0);
    }
    let items = d.items;
    if items.is_empty() {
        return None;
    }
    // 画多大一块。
    let mut own = bounds(&items);
    let given = get("PlotRange");
    let span = |e: &Ex| pair(e).filter(|(a, b)| b > a);
    let mut set = [false; 2];
    match given {
        Some(Ex::List(l)) if l.len() == 2 && l.iter().all(|v| v.num().is_none()) => {
            for (i, r) in l.iter().enumerate() {
                if let Some(r) = span(r) {
                    own[i] = r;
                    set[i] = true;
                }
            }
        }
        Some(e) => {
            if let Some(r) = span(e) {
                own[1] = r;
                set[1] = true;
            }
        }
        None => {}
    }
    for r in &mut own {
        if !(r.1 - r.0 > 0.0 && (r.1 - r.0).is_finite()) {
            let c = if r.0.is_finite() { r.0 } else { 0.0 };
            *r = (c - 0.5, c + 0.5);
        }
    }
    let only_raster = matches!(items[..], [Item::Image(..)]);
    let pad = get("PlotRangePadding");
    let amount = |axis: usize, end: usize, r: (f64, f64)| -> f64 {
        let len = r.1 - r.0;
        let one = |e: &Ex| match e {
            e if e.is("Scaled") => e.args().first().and_then(Ex::num).map(|v| v * len),
            Ex::Sym(s) if &**s == "None" => Some(0.0),
            Ex::Sym(_) => Some(if set[axis] { 0.0 } else { 0.02 * len }),
            e => e.num(),
        };
        match pad {
            None => (!only_raster && !set[axis]).then_some(0.02 * len),
            Some(Ex::List(l)) => l.get(axis).and_then(|p| match p {
                Ex::List(ends) => ends.get(end).and_then(one),
                p => one(p),
            }),
            Some(p) => one(p),
        }
        .unwrap_or(0.0)
    };
    let range = [0, 1].map(|i| {
        let r = own[i];
        (r.0 - amount(i, 0, r), r.1 + amount(i, 1, r))
    });

    let truth = |e: Option<&Ex>| -> [bool; 2] {
        let on = |e: &Ex| matches!(e.name(), "True" | "Automatic" | "All");
        match e {
            Some(Ex::List(l)) if l.len() == 2 => [0, 1].map(|i| match &l[i] {
                Ex::List(ends) => ends.iter().any(on),
                e => on(e),
            }),
            Some(e) => [on(e); 2],
            None => [false; 2],
        }
    };
    let (axes, frame) = (truth(get("Axes")), truth(get("Frame")));
    let framed = frame[0] || frame[1];
    // 各边的标注。
    let label = |e: Option<&Ex>| -> String {
        match e {
            Some(Ex::Sym(s)) if matches!(&**s, "None" | "Automatic" | "False" | "Null") => {
                String::new()
            }
            Some(e) => boxes::linear(e, &TEXT).trim().to_owned(),
            None => String::new(),
        }
    };
    let title = label(get("PlotLabel"));
    let (mut left, mut bottom) = (String::new(), String::new());
    let (mut right, mut top) = (String::new(), String::new());
    if let Some(Ex::List(l)) = get("FrameLabel") {
        match &l[..] {
            [Ex::List(v), Ex::List(h)] => {
                (left, right) = (label(v.first()), label(v.get(1)));
                (bottom, top) = (label(h.first()), label(h.get(1)));
            }
            [b, rest @ ..] => {
                (bottom, left) = (label(Some(b)), label(rest.first()));
                (top, right) = (label(rest.get(1)), label(rest.get(2)));
            }
            [] => {}
        }
    }
    let ends = match get("AxesLabel") {
        Some(Ex::List(l)) => [label(l.first()), label(l.get(1))],
        e => [String::new(), label(e)],
    };
    // 刻度：框的左、下两边，或者坐标轴的。
    let ticks = [0, 1].map(|i| {
        let given = if framed {
            get("FrameTicks").and_then(|t| match t {
                // {{左, 右}, {下, 上}}
                Ex::List(l) => match l.get(1 - i) {
                    Some(Ex::List(e))
                        if matches!(e.first(), Some(Ex::Sym(_) | Ex::Call(..) | Ex::List(_))) =>
                    {
                        e.first()
                    }
                    e => e,
                },
                e => Some(e),
            })
        } else {
            get("Ticks").and_then(|t| match t {
                Ex::List(l) => l.get(i),
                e => Some(e),
            })
        };
        match axes[i] || framed {
            true => marks(given, range[i]),
            false => Vec::new(),
        }
    });
    let longest = |t: &[Tick]| t.iter().map(|t| t.words.chars().count()).max().unwrap_or(0) as f64;
    let mut edge = [2.0, 2.0, 2.0, 2.0]; // 左 上 右 下
    if framed {
        edge = [10.0 + 5.6 * longest(&ticks[1]), 6.0, 8.0, 20.0];
    } else if axes[0] || axes[1] {
        edge = [6.0 + 5.6 * longest(&ticks[1]) * 0.5, 10.0, 12.0, 12.0];
    }
    edge[0] += if left.is_empty() { 0.0 } else { 15.0 };
    edge[2] += if right.is_empty() { 0.0 } else { 15.0 };
    edge[3] += if bottom.is_empty() { 0.0 } else { 15.0 };
    edge[1] += if top.is_empty() { 0.0 } else { 15.0 };
    if !ends[0].is_empty() {
        edge[2] += 6.0 * ends[0].chars().count().min(20) as f64;
    }
    edge[1] += if ends[1].is_empty() { 0.0 } else { 12.0 };
    edge[1] += if title.is_empty() { 0.0 } else { 18.0 };
    let sides = (edge[0] + edge[2], edge[1] + edge[3]);
    let natural = (range[1].1 - range[1].0) / (range[0].1 - range[0].0);
    let ratio = match get("AspectRatio") {
        Some(e) => e.num().unwrap_or(natural),
        None => natural,
    };
    let ratio = ratio.clamp(0.001, 1000.0);
    let mut pw = (full - sides.0).max(4.0);
    let mut ph = pw * ratio;
    if let Some(h) = high.filter(|h| *h > sides.1 + 2.0) {
        // 宽、高都给了：装得下为准。
        let most = h - sides.1;
        if ph > most || wide.is_none() {
            ph = most;
            pw = ph / ratio;
        }
    } else if ph > 1200.0 {
        ph = 1200.0;
        pw = ph / ratio;
    }
    let (w, h) = (pw + sides.0, ph + sides.1);
    let area = Area {
        at: (edge[0], edge[1]),
        size: (pw, ph),
        range,
    };

    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" \
         width=\"{0:.0}\" height=\"{1:.0}\" viewBox=\"0 0 {0:.2} {1:.2}\" \
         font-family=\"Arial, sans-serif\">",
        w, h
    );
    if let Some(c) = get("Background").and_then(color) {
        let _ = write!(
            out,
            "<rect width=\"{w:.2}\" height=\"{h:.2}\" fill=\"{}\"/>",
            c.hex()
        );
    }
    // 网格线。
    if let Some(g) = get("GridLines") {
        for (i, own) in range.iter().enumerate() {
            let one = match g {
                Ex::List(l) => l.get(i),
                e => Some(e),
            };
            let all = match one {
                Some(Ex::Sym(s)) if &**s == "Automatic" => marks(None, *own),
                Some(e @ Ex::List(_)) => marks(Some(e), *own),
                _ => continue,
            };
            for t in all.iter().filter(|t| t.long) {
                let v = area.along(i, t.at);
                let (a, b) = match i {
                    0 => ((v, area.at.1), (v, area.at.1 + ph)),
                    _ => ((area.at.0, v), (area.at.0 + pw, v)),
                };
                rule_line(&mut out, a, b, "#c8c8c8", 0.6);
            }
        }
    }
    let clip =
        !matches!(get("PlotRangeClipping"), Some(Ex::Sym(s)) if &**s == "False") && given.is_some();
    // 名字各不相同：一页里有好几张图。
    let key = format!(
        "k{:x}",
        (w * 977.0) as u64 ^ (items.len() as u64) << 20 ^ (out.len() as u64) << 40
    );
    if clip {
        let _ = write!(
            out,
            "<clipPath id=\"{key}\"><rect x=\"{:.2}\" y=\"{:.2}\" width=\"{:.2}\" height=\"{:.2}\"/></clipPath>\
             <g clip-path=\"url(#{key})\">",
            area.at.0 - 1.0,
            area.at.1 - 1.0,
            pw + 2.0,
            ph + 2.0
        );
    }
    for item in items
        .iter()
        .filter(|i| !matches!(i, Item::Text { .. } | Item::Inset(..)))
    {
        area.write(item, &mut out);
        if out.len() > LONG {
            *lost += 1;
            return None;
        }
    }
    if clip {
        out.push_str("</g>");
    }
    for item in items
        .iter()
        .filter(|i| matches!(i, Item::Text { .. } | Item::Inset(..)))
    {
        area.write(item, &mut out);
    }
    if framed {
        area.frame(&mut out, &ticks);
    } else {
        area.axes(&mut out, axes, &ticks, get("AxesOrigin").and_then(pair));
    }
    let mut say = |x: f64, y: f64, anchor: &str, size: f64, more: &str, s: &str| {
        if !s.is_empty() {
            let _ = write!(
                out,
                "<text x=\"{x:.1}\" y=\"{y:.1}\" font-size=\"{size}\" fill=\"#333\" \
                 text-anchor=\"{anchor}\"{more}>{}</text>",
                escape(s)
            );
        }
    };
    let (mx, my) = (area.at.0 + pw / 2.0, area.at.1 + ph / 2.0);
    let turned = |x: f64| format!(" transform=\"rotate(-90 {x:.1} {my:.1})\"");
    say(w / 2.0, 13.0, "middle", 12.0, "", &title);
    say(mx, h - 4.0, "middle", 11.0, "", &bottom);
    say(mx, edge[1] - 5.0, "middle", 11.0, "", &top);
    say(11.0, my, "middle", 11.0, &turned(11.0), &left);
    say(w - 4.0, my, "middle", 11.0, &turned(w - 4.0), &right);
    if !framed {
        let origin = get("AxesOrigin").and_then(pair).unwrap_or_default();
        let y = area.along(1, origin.1.clamp(range[1].0, range[1].1));
        let x = area.along(0, origin.0.clamp(range[0].0, range[0].1));
        say(area.at.0 + pw + 4.0, y + 4.0, "start", 11.0, "", &ends[0]);
        say(x, area.at.1 - 4.0, "middle", 11.0, "", &ends[1]);
    }
    out.push_str("</svg>");
    Some((out, (w, h)))
}

/// 一根刻度。
pub struct Tick {
    pub at: f64,
    pub words: String,
    pub long: bool,
}

/// 刻度：给了的照给的，没给的取整齐的数。
pub fn marks(given: Option<&Ex>, r: (f64, f64)) -> Vec<Tick> {
    let slack = (r.1 - r.0) * 1e-6;
    let within = |v: f64| v >= r.0 - slack && v <= r.1 + slack;
    match given {
        Some(Ex::Sym(s)) if matches!(&**s, "None" | "False") => return Vec::new(),
        Some(Ex::List(all)) if !all.is_empty() => {
            let read = |e: &Ex| -> Option<Tick> {
                if let Some(v) = e.num() {
                    return Some(Tick {
                        at: v,
                        words: number(v, 0.0),
                        long: true,
                    });
                }
                let a = e.args();
                let at = a.first()?.num()?;
                let words = match a.get(1) {
                    Some(l) if l.num().is_some() => number(l.num()?, 0.0),
                    Some(l) => boxes::linear(l, &TEXT).trim().to_owned(),
                    None => number(at, 0.0),
                };
                Some(Tick {
                    at,
                    long: !words.is_empty(),
                    words,
                })
            };
            let read: Vec<Tick> = all
                .iter()
                .filter_map(read)
                .filter(|t| within(t.at))
                .collect();
            if !read.is_empty() {
                return read;
            }
        }
        // 对数的：坐标存的是自然对数。
        Some(e @ (Ex::Call(..) | Ex::Apply(_))) if logarithmic(e, 0) => {
            let ten = std::f64::consts::LN_10;
            let (a, b) = ((r.0 / ten).ceil() as i32, (r.1 / ten).floor() as i32);
            if b > a && b - a < 400 {
                let step = ((b - a) / 7 + 1).max(1);
                let mut out = Vec::new();
                for k in a - 1..=b {
                    for m in 1..10 {
                        let at = (f64::from(k) + f64::from(m).log10()) * ten;
                        if !within(at) || (m > 1 && step > 1) {
                            continue;
                        }
                        let named = m == 1 && (k - a) % step == 0;
                        let words = match named {
                            true => number(10f64.powi(k), 0.0),
                            false => String::new(),
                        };
                        out.push(Tick {
                            at,
                            words,
                            long: m == 1,
                        });
                    }
                }
                return out;
            }
        }
        _ => {}
    }
    let step = nice((r.1 - r.0) / 6.0);
    let small = step / 5.0;
    let from = (r.0 / small).ceil() as i64;
    let mut out = Vec::new();
    for i in from..from.saturating_add(200) {
        let at = i as f64 * small;
        if !within(at) {
            break;
        }
        let long = i % 5 == 0;
        let words = if long {
            number(at, step)
        } else {
            String::new()
        };
        out.push(Tick { at, words, long });
    }
    out
}

fn logarithmic(e: &Ex, deep: usize) -> bool {
    let a = e.args();
    deep < 6
        && (matches!(e, Ex::List(l) if matches!(&l[..], [Ex::Sym(x), Ex::Sym(y)] if &**x == "Log" && &**y == "Exp"))
            || a.iter().any(|a| logarithmic(a, deep + 1)))
}

/// 1、2、5 乘上十的几次方里不小于 `v` 的最小一个。
pub fn nice(v: f64) -> f64 {
    let ten = 10f64.powf(v.log10().floor());
    let by = [1.0, 2.0, 5.0, 10.0]
        .into_iter()
        .find(|b| b * ten >= v * 0.999);
    by.unwrap_or(10.0) * ten
}

/// 数写得短：`step` 是相邻两个差多少。
pub fn number(v: f64, step: f64) -> String {
    let v = if v.abs() < step * 1e-6 { 0.0 } else { v };
    if v != 0.0 && !(1e-4..1e7).contains(&v.abs()) {
        let top = format!("{:.3}", v / 10f64.powf(v.abs().log10().floor()));
        let top = top.trim_end_matches('0').trim_end_matches('.');
        return top.to_owned()
            + "×10"
            + &(v.abs().log10().floor() as i32)
                .to_string()
                .chars()
                .map(|c| match c {
                    '-' => '⁻',
                    '1' => '¹',
                    '2' => '²',
                    '3' => '³',
                    c => char::from_u32(0x2070 + c as u32 - '0' as u32).unwrap_or(c),
                })
                .collect::<String>();
    }
    let digits = match step > 0.0 {
        true => (-step.log10().floor()).clamp(0.0, 8.0) as usize,
        false => 6,
    };
    let s = format!("{v:.digits$}");
    match s.contains('.') {
        true if step == 0.0 => s.trim_end_matches('0').trim_end_matches('.').to_owned(),
        _ => s,
    }
}

/// 画出来的东西占多大一块。
fn bounds(items: &[Item]) -> [(f64, f64); 2] {
    let mut r = [(f64::INFINITY, f64::NEG_INFINITY); 2];
    let mut add = |p: &P, by: (f64, f64)| {
        if !p.scaled && p.x.is_finite() && p.y.is_finite() {
            r[0] = (r[0].0.min(p.x - by.0), r[0].1.max(p.x + by.0));
            r[1] = (r[1].0.min(p.y - by.1), r[1].1.max(p.y + by.1));
        }
    };
    for item in items {
        match item {
            Item::Path { parts, .. } => parts.iter().flatten().for_each(|p| add(p, (0.0, 0.0))),
            Item::Dots(all, ..) => all.iter().for_each(|p| add(p, (0.0, 0.0))),
            Item::Disk { at, r, .. } => add(at, *r),
            Item::Text { at, .. } | Item::Inset(_, _, at, _) => add(at, (0.0, 0.0)),
            Item::Image(_, a, b) => {
                add(a, (0.0, 0.0));
                add(b, (0.0, 0.0));
            }
        }
    }
    r
}

fn rule_line(out: &mut String, a: (f64, f64), b: (f64, f64), color: &str, width: f64) {
    let _ = write!(
        out,
        "<line x1=\"{:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" stroke=\"{color}\" \
         stroke-width=\"{width}\"/>",
        a.0, a.1, b.0, b.1
    );
}

/// 图画在哪一块、坐标从哪到哪。
struct Area {
    at: (f64, f64),
    size: (f64, f64),
    range: [(f64, f64); 2],
}

impl Area {
    /// 坐标 `v` 在第 `i` 条轴上落在哪里（像素）。
    fn along(&self, i: usize, v: f64) -> f64 {
        let r = self.range[i];
        let t = ((v - r.0) / (r.1 - r.0)).clamp(-50.0, 50.0);
        match i {
            0 => self.at.0 + t * self.size.0,
            _ => self.at.1 + (1.0 - t) * self.size.1,
        }
    }

    fn to(&self, p: &P) -> (f64, f64) {
        let (x, y) = match p.scaled {
            true => (
                self.at.0 + p.x * self.size.0,
                self.at.1 + (1.0 - p.y) * self.size.1,
            ),
            false => (self.along(0, p.x), self.along(1, p.y)),
        };
        (x + p.dx, y - p.dy)
    }

    fn write(&self, item: &Item, out: &mut String) {
        let paint = |stroke: &Option<(Color, f64, Vec<f64>)>, fill: &Option<Color>| {
            let mut s = match fill {
                Some(c) if c.1 < 0.999 => {
                    format!(" fill=\"{}\" fill-opacity=\"{:.3}\"", c.hex(), c.1)
                }
                Some(c) => format!(" fill=\"{}\"", c.hex()),
                None => " fill=\"none\"".to_owned(),
            };
            if let Some((c, w, dash)) = stroke {
                s += &format!(" stroke=\"{}\" stroke-width=\"{w:.2}\"", c.hex());
                if c.1 < 0.999 {
                    s += &format!(" stroke-opacity=\"{:.3}\"", c.1);
                }
                s += " stroke-linejoin=\"round\"";
                if !dash.is_empty() {
                    let all: Vec<String> = dash.iter().map(|d| format!("{d:.1}")).collect();
                    s += &format!(" stroke-dasharray=\"{}\"", all.join(" "));
                }
            }
            s
        };
        match item {
            Item::Path {
                parts,
                curve,
                closed,
                stroke,
                fill,
                head,
            } => {
                out.push_str("<path d=\"");
                for part in parts {
                    for (i, p) in part.iter().enumerate() {
                        let (x, y) = self.to(p);
                        let sign = match i {
                            0 => "M",
                            i if *curve && i % 3 == 1 => "C",
                            _ if *curve => " ",
                            _ => "L",
                        };
                        let _ = write!(out, "{sign}{x:.2} {y:.2}");
                    }
                    if *closed && !part.is_empty() {
                        out.push('Z');
                    }
                }
                let _ = write!(out, "\" fill-rule=\"evenodd\"{}/>", paint(stroke, fill));
                if *head > 0.0
                    && let Some((c, ..)) = stroke
                {
                    for part in parts {
                        let [.., before, end] = &part[..] else {
                            continue;
                        };
                        let (a, b) = (self.to(before), self.to(end));
                        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                        let len = dx.hypot(dy);
                        if len < 1e-6 {
                            continue;
                        }
                        let (ux, uy) = (dx / len * head, dy / len * head);
                        let _ = write!(
                            out,
                            "<path d=\"M{:.2} {:.2}L{:.2} {:.2}L{:.2} {:.2}L{:.2} {:.2}Z\" fill=\"{}\"/>",
                            b.0,
                            b.1,
                            b.0 - ux - uy * 0.35,
                            b.1 - uy + ux * 0.35,
                            b.0 - ux * 0.75,
                            b.1 - uy * 0.75,
                            b.0 - ux + uy * 0.35,
                            b.1 - uy - ux * 0.35,
                            c.hex()
                        );
                    }
                }
            }
            Item::Dots(all, c, size) => {
                // 零长的线加圆头就是一个点。
                out.push_str("<path d=\"");
                for p in all {
                    let (x, y) = self.to(p);
                    let _ = write!(out, "M{x:.2} {y:.2}h.01");
                }
                let _ = write!(
                    out,
                    "\" fill=\"none\" stroke=\"{}\" stroke-opacity=\"{:.3}\" \
                     stroke-width=\"{size:.2}\" stroke-linecap=\"round\"/>",
                    c.hex(),
                    c.1
                );
            }
            Item::Disk {
                at,
                r,
                arc,
                stroke,
                fill,
            } => {
                let c = self.to(at);
                let rx = r.0 * self.size.0 / (self.range[0].1 - self.range[0].0);
                let ry = r.1 * self.size.1 / (self.range[1].1 - self.range[1].0);
                match arc.filter(|(a, b)| (b - a).abs() < std::f64::consts::TAU - 1e-9) {
                    None => {
                        let _ = write!(
                            out,
                            "<ellipse cx=\"{:.2}\" cy=\"{:.2}\" rx=\"{rx:.2}\" ry=\"{ry:.2}\"{}/>",
                            c.0,
                            c.1,
                            paint(stroke, fill)
                        );
                    }
                    Some((a, b)) => {
                        let on = |t: f64| (c.0 + rx * t.cos(), c.1 - ry * t.sin());
                        let (from, to) = (on(a), on(b));
                        let big = i32::from((b - a).abs() > std::f64::consts::PI);
                        let way = i32::from(b < a);
                        let start = match fill {
                            Some(_) => {
                                format!("M{:.2} {:.2}L{:.2} {:.2}", c.0, c.1, from.0, from.1)
                            }
                            None => format!("M{:.2} {:.2}", from.0, from.1),
                        };
                        let end = if fill.is_some() { "Z" } else { "" };
                        let _ = write!(
                            out,
                            "<path d=\"{start}A{rx:.2} {ry:.2} 0 {big} {way} {:.2} {:.2}{end}\"{}/>",
                            to.0,
                            to.1,
                            paint(stroke, fill)
                        );
                    }
                }
            }
            Item::Text {
                at,
                align,
                words,
                color,
                size,
                turn,
            } => {
                let (x, y) = self.to(at);
                let anchor = match align.0 {
                    a if a < -0.3 => "start",
                    a if a > 0.3 => "end",
                    _ => "middle",
                };
                let all: Vec<&str> = words.lines().collect();
                let tall = size * 1.2 * all.len() as f64;
                let top = y - tall / 2.0 + align.1 * tall / 2.0;
                let turn = match turn.abs() > 0.01 {
                    true => format!(" transform=\"rotate({:.1} {x:.1} {y:.1})\"", -turn),
                    false => String::new(),
                };
                for (i, line) in all.iter().enumerate() {
                    let _ = write!(
                        out,
                        "<text x=\"{x:.2}\" y=\"{:.2}\" font-size=\"{size:.1}\" fill=\"{}\" \
                         text-anchor=\"{anchor}\"{turn}>{}</text>",
                        top + size * (0.95 + 1.2 * i as f64),
                        color.hex(),
                        escape(line)
                    );
                }
            }
            Item::Image(png, a, b) => {
                let (a, b) = (self.to(a), self.to(b));
                // 第一行在 `a` 那一头：翻过来的翻回去。
                let (w, h) = (b.0 - a.0, b.1 - a.1);
                let _ = write!(
                    out,
                    "<image preserveAspectRatio=\"none\" width=\"1\" height=\"1\" \
                     transform=\"matrix({w:.4} 0 0 {h:.4} {:.4} {:.4})\" \
                     image-rendering=\"optimizeSpeed\" \
                     xlink:href=\"data:image/png;base64,{png}\"/>",
                    a.0, a.1
                );
            }
            Item::Inset(svg, size, at, align) => {
                let (x, y) = self.to(at);
                let x = x - size.0 * (align.0 + 1.0) / 2.0;
                let y = y - size.1 * (1.0 - align.1) / 2.0;
                let own = svg.replacen("<svg ", &format!("<svg x=\"{x:.2}\" y=\"{y:.2}\" "), 1);
                out.push_str(&own);
            }
        }
    }

    fn frame(&self, out: &mut String, ticks: &[Vec<Tick>; 2]) {
        let (x0, y0) = self.at;
        let (x1, y1) = (x0 + self.size.0, y0 + self.size.1);
        let _ = write!(
            out,
            "<rect x=\"{x0:.2}\" y=\"{y0:.2}\" width=\"{:.2}\" height=\"{:.2}\" fill=\"none\" \
             stroke=\"#666\" stroke-width=\"0.8\"/>",
            self.size.0, self.size.1
        );
        for (i, all) in ticks.iter().enumerate() {
            for t in all {
                let v = self.along(i, t.at);
                let n = if t.long { 5.0 } else { 3.0 };
                match i {
                    0 => {
                        rule_line(out, (v, y1), (v, y1 - n), "#666", 0.8);
                        rule_line(out, (v, y0), (v, y0 + n), "#666", 0.8);
                        words(out, v, y1 + 13.0, "middle", &t.words);
                    }
                    _ => {
                        rule_line(out, (x0, v), (x0 + n, v), "#666", 0.8);
                        rule_line(out, (x1, v), (x1 - n, v), "#666", 0.8);
                        words(out, x0 - 4.0, v + 3.5, "end", &t.words);
                    }
                }
            }
        }
    }

    fn axes(
        &self,
        out: &mut String,
        on: [bool; 2],
        ticks: &[Vec<Tick>; 2],
        origin: Option<(f64, f64)>,
    ) {
        // 没说交在哪里：零在里面就交在零，不然交在边上。
        let cross = [0, 1].map(|i| {
            let r = self.range[i];
            let at = origin.map_or(0.0, |o| if i == 0 { o.0 } else { o.1 });
            at.clamp(r.0, r.1)
        });
        let (x, y) = (self.along(0, cross[0]), self.along(1, cross[1]));
        for i in 0..2 {
            if !on[i] {
                continue;
            }
            match i {
                0 => rule_line(
                    out,
                    (self.at.0, y),
                    (self.at.0 + self.size.0, y),
                    "#666",
                    0.8,
                ),
                _ => rule_line(
                    out,
                    (x, self.at.1),
                    (x, self.at.1 + self.size.1),
                    "#666",
                    0.8,
                ),
            }
            for t in &ticks[i] {
                let v = self.along(i, t.at);
                let n = if t.long { 4.0 } else { 2.5 };
                // 两条轴相交的地方不写。
                let shown = (t.at - cross[i]).abs() > (self.range[i].1 - self.range[i].0) * 1e-6
                    || !on[1 - i];
                let own = if shown { &*t.words } else { "" };
                match i {
                    0 => {
                        rule_line(out, (v, y), (v, y - n), "#666", 0.8);
                        words(out, v, y + 12.0, "middle", own);
                    }
                    _ => {
                        rule_line(out, (x, v), (x + n, v), "#666", 0.8);
                        words(out, x - 4.0, v + 3.5, "end", own);
                    }
                }
            }
        }
    }
}

fn words(out: &mut String, x: f64, y: f64, anchor: &str, s: &str) {
    if !s.is_empty() {
        let _ = write!(
            out,
            "<text x=\"{x:.1}\" y=\"{y:.1}\" font-size=\"10\" fill=\"#444\" \
             text-anchor=\"{anchor}\">{}</text>",
            escape(s)
        );
    }
}
