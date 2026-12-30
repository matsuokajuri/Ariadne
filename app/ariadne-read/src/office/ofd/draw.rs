//! 把 OFD 页面上的东西写成 PDF 的画法：文字、路径、图片、几种渐变，还有套在一起的。

use std::collections::HashMap;
use std::fmt::Write;
use std::rc::Rc;

use specular_drawpage::kurbo::{
    self, Affine, Arc as Bow, BezPath, Point, Rect, Shape, SvgArc, Vec2,
};

use super::super::pdf::{self, Id, Pdf, matrix, num, nums};
use super::super::xml::{El, Package};
use super::font::{Font, Letter};
use super::{Missing, Res};
use crate::pixels;

/// 一层套一层最多多深。
const DEEPEST: usize = 24;
/// 一份文件最多写出多少字节的画法，防着故意做坏的。
const MOST: usize = 512 << 20;

/// 全部页面共用的：写到一半的 PDF，和已经放进去的字体、图片、渐变。
#[derive(Default)]
pub struct Sink {
    pub pdf: Pdf,
    pub missing: Missing,
    /// 第几份文件的几号字体。
    fonts: HashMap<(usize, String), usize>,
    all: Vec<Font>,
    images: HashMap<(usize, String), Option<Id>>,
    /// 画过的图片。
    forms: Vec<Id>,
    /// 透明度：填充、描边，和是不是正片叠底。
    states: Vec<(u8, u8, bool)>,
    patterns: Vec<Id>,
    pub written: usize,
    /// 读过几份文件，印章里套着的也算。
    files: usize,
}

impl Sink {
    /// 所有页面共用一份资源，最后写。
    pub fn resources(&mut self) -> String {
        let mut o = String::from("<</Font<<");
        for (i, f) in self.all.iter().enumerate() {
            for (n, id) in f.letters.write(&mut self.pdf).into_iter().enumerate() {
                let _ = write!(o, "/F{i}_{n} {id} 0 R");
            }
        }
        o.push_str(">>/XObject<<");
        for (i, id) in self.forms.iter().enumerate() {
            let _ = write!(o, "/X{i} {id} 0 R");
        }
        o.push_str(">>/ExtGState<<");
        for (i, (fill, stroke, dark)) in self.states.iter().enumerate() {
            let part = |v: &u8| num(f64::from(*v) / 255.0);
            let mode = if *dark { "Multiply" } else { "Normal" };
            let _ = write!(
                o,
                "/G{i}<</ca {}/CA {}/BM/{mode}>>",
                part(fill),
                part(stroke)
            );
        }
        o.push_str(">>/Pattern<<");
        for (i, id) in self.patterns.iter().enumerate() {
            let _ = write!(o, "/P{i} {id} 0 R");
        }
        o.push_str(">>>>");
        o
    }

    /// 又一份文件，是第几份。
    pub fn file(&mut self) -> usize {
        self.files += 1;
        self.files
    }

    fn state(&mut self, s: (u8, u8, bool)) -> usize {
        self.states.iter().position(|o| *o == s).unwrap_or_else(|| {
            self.states.push(s);
            self.states.len() - 1
        })
    }

    fn form(&mut self, id: Id) -> usize {
        self.forms.iter().position(|f| *f == id).unwrap_or_else(|| {
            self.forms.push(id);
            self.forms.len() - 1
        })
    }
}

/// 画在哪儿：一页，或者平铺的一小格。
pub struct Canvas<'a> {
    pub sink: &'a mut Sink,
    pub pkg: &'a Package,
    pub res: &'a Res,
    /// 整份里共用的那一份资源，平铺的图案要写明。
    pub shared: Id,
    pub out: String,
    /// 从现在画的地方到 PDF 的页面。
    pub place: Affine,
    pub links: Vec<(Rect, El)>,
    depth: usize,
    dark: bool,
}

/// 用什么颜色画。
enum Paint {
    Flat(String, u8),
    Pattern(usize, u8),
}

impl Paint {
    fn alpha(&self) -> u8 {
        match self {
            Paint::Flat(_, a) | Paint::Pattern(_, a) => *a,
        }
    }
}

/// 一样东西的画法：自己写的在前，引用的画法在后，再后面是整层的。
struct Look<'e>(Vec<&'e El>);

impl<'e> Look<'e> {
    fn at(&self, name: &str) -> Option<&'e str> {
        self.0.iter().find_map(|e| e.at(name))
    }
    fn num(&self, name: &str) -> Option<f64> {
        self.at(name).and_then(|v| v.trim().parse().ok())
    }
    fn kid(&self, name: &str) -> Option<&'e El> {
        self.0.iter().find_map(|e| e.kid(name))
    }
}

/// 一串数，空格分开。
pub fn numbers(s: &str) -> Vec<f64> {
    let all = s.split(|c: char| c.is_whitespace() || c == ',');
    all.filter_map(|v| v.parse().ok()).collect()
}

/// 左、上、宽、高，毫米。
pub fn area(s: Option<&str>) -> Option<Rect> {
    match numbers(s?)[..] {
        [x, y, w, h] if [x, y, w, h].iter().all(|v| v.is_finite()) => {
            Some(Rect::new(x, y, x + w, y + h))
        }
        _ => None,
    }
}

fn turn(e: &El) -> Affine {
    match numbers(e.at("CTM").unwrap_or(""))[..] {
        [a, b, c, d, x, y] => Affine::new([a, b, c, d, x, y]),
        _ => Affine::IDENTITY,
    }
}

fn point(s: Option<&str>) -> Option<Point> {
    match numbers(s?)[..] {
        [x, y, ..] => Some(Point::new(x, y)),
        _ => None,
    }
}

/// `M 0 0 L 1 1 C` 这样的路径。
pub fn path(s: &str) -> BezPath {
    let mut p = BezPath::new();
    let mut words = s.split_whitespace().peekable();
    let mut now = Point::ZERO;
    while let Some(op) = words.next() {
        let mut v = [0.0; 7];
        let want = match op {
            "M" | "L" | "S" => 2,
            "Q" => 4,
            "B" => 6,
            "A" => 7,
            _ => 0,
        };
        let mut had = 0;
        while had < want
            && let Some(n) = words.peek().and_then(|w| w.parse::<f64>().ok())
        {
            v[had] = if n.is_finite() { n } else { 0.0 };
            had += 1;
            words.next();
        }
        if had < want {
            continue;
        }
        let at = |i: usize| Point::new(v[i], v[i + 1]);
        if p.elements().is_empty() && !matches!(op, "M" | "S") {
            p.move_to(now);
        }
        match op {
            "M" | "S" => {
                now = at(0);
                p.move_to(now);
            }
            "L" => {
                now = at(0);
                p.line_to(now);
            }
            "Q" => {
                now = at(2);
                p.quad_to(at(0), now);
            }
            "B" => {
                now = at(4);
                p.curve_to(at(0), at(2), now);
            }
            "A" => {
                let to = at(5);
                let bow = SvgArc {
                    from: now,
                    to,
                    radii: Vec2::new(v[0].abs(), v[1].abs()),
                    x_rotation: v[2].to_radians(),
                    large_arc: v[3] != 0.0,
                    sweep: v[4] != 0.0,
                };
                match Bow::from_svg_arc(&bow) {
                    Some(b) => b.to_cubic_beziers(0.01, |a, b, c| p.curve_to(a, b, c)),
                    None => p.line_to(to),
                }
                now = to;
            }
            "C" => p.close_path(),
            _ => {}
        }
    }
    p
}

/// `g 3 5.2 4` 是三个 5.2，再一个 4。
fn steps(s: Option<&str>) -> Vec<f64> {
    let mut out = Vec::new();
    let mut words = s.unwrap_or("").split_whitespace();
    while let Some(w) = words.next() {
        if w.eq_ignore_ascii_case("g") {
            let n = words.next().and_then(|n| n.parse::<usize>().ok());
            let v = words.next().and_then(|v| v.parse::<f64>().ok());
            if let (Some(n), Some(v)) = (n, v) {
                out.extend(std::iter::repeat_n(v, n.min(1 << 16)));
            }
        } else if let Ok(v) = w.parse() {
            out.push(v);
        }
    }
    out
}

impl<'a> Canvas<'a> {
    pub fn new(
        sink: &'a mut Sink,
        pkg: &'a Package,
        res: &'a Res,
        shared: Id,
        place: Affine,
    ) -> Canvas<'a> {
        Canvas {
            sink,
            pkg,
            res,
            shared,
            out: String::new(),
            place,
            links: Vec::new(),
            depth: 0,
            dark: false,
        }
    }

    /// 印章：盖在文字上，下面的字还看得见。
    pub fn dark(mut self) -> Self {
        self.dark = true;
        self
    }

    /// 里面的东西一样样画；`over` 是外面一层层给的画法。
    pub fn group(&mut self, all: &El, over: &[&El], alpha: f64) {
        if self.depth > DEEPEST || self.sink.written + self.out.len() > MOST {
            self.sink.missing.objects += 1;
            return;
        }
        self.depth += 1;
        let own = self.res.looks(all.at("DrawParam"));
        let over: Vec<&El> = own.iter().chain(over.iter().copied()).collect();
        for e in &all.kids {
            self.object(e, &over, alpha);
        }
        self.depth -= 1;
    }

    fn object(&mut self, e: &El, over: &[&El], alpha: f64) {
        if e.flag("Visible") == Some(false) {
            return;
        }
        let kind = &*e.name;
        if self.depth > DEEPEST {
            return;
        }
        if matches!(kind, "PageBlock" | "Layer") {
            return self.group(e, over, alpha);
        }
        if !matches!(
            kind,
            "TextObject" | "PathObject" | "ImageObject" | "CompositeObject"
        ) {
            return;
        }
        let bounds = area(e.at("Boundary")).unwrap_or_default();
        let alpha = alpha * e.num("Alpha").unwrap_or(255.0).clamp(0.0, 255.0) / 255.0;
        let own = self.res.looks(e.at("DrawParam"));
        let look: Vec<&El> = [e]
            .into_iter()
            .chain(&own)
            .chain(over.iter().copied())
            .collect();
        let look = Look(look);
        let (out, place) = (std::mem::take(&mut self.out), self.place);
        let to = Affine::translate(bounds.origin().to_vec2());
        self.place = place * to;
        if let Some(a) = e.kid("Actions") {
            let r = Rect::from_origin_size(Point::ZERO, bounds.size());
            self.links
                .push((self.place.transform_rect_bbox(r), a.clone()));
        }
        let own = turn(e);
        // 超出自己那一块的不画。文字的框常常写得太小，不裁；线条留出粗细。
        let room = match kind {
            "TextObject" => None,
            "PathObject" => Some(look.num("LineWidth").unwrap_or(0.353).max(0.1)),
            _ => Some(0.0),
        };
        if let Some(w) = room.filter(|_| e.at("Boundary").is_some()) {
            let r = Rect::from_origin_size(Point::ZERO, bounds.size());
            self.out.push_str(&within(r.inflate(w, w)));
        }
        self.clips(e);
        self.place *= own;
        match kind {
            "TextObject" => self.text(e, &look, alpha),
            "PathObject" => self.path(e, &look, alpha),
            "ImageObject" => self.image(e, bounds, alpha),
            _ => self.composite(e, &look, alpha),
        }
        let body = std::mem::replace(&mut self.out, out);
        self.place = place;
        if !body.is_empty() {
            // 裁剪写在变换前面，所以两段分开。
            let (clips, body) = body.split_once(HERE).unwrap_or(("", &body));
            let m = matrix(to);
            let _ = writeln!(self.out, "q {m} cm {clips}{} cm {body}Q", matrix(own));
        }
    }

    /// 裁剪；最后留一个记号，后面接着写内容。
    fn clips(&mut self, e: &El) {
        let own = turn(e);
        for all in e.all("Clips") {
            let moved = all.flag("TransFlag") != Some(false);
            for clip in all.all("Clip") {
                let mut whole = BezPath::new();
                for a in clip.all("Area") {
                    let m = if moved { own } else { Affine::IDENTITY } * turn(a);
                    for p in &a.kids {
                        let at = area(p.at("Boundary")).unwrap_or_default().origin();
                        let m = m * Affine::translate(at.to_vec2()) * turn(p);
                        match &*p.name {
                            "Path" => {
                                let d = p.kid("AbbreviatedData").map(|d| path(&d.words()));
                                whole.extend(m * d.unwrap_or_default());
                            }
                            "Text" => {
                                for (g, at) in self.letters(p) {
                                    whole.extend(m * at * &g.letter.path);
                                }
                            }
                            _ => {}
                        }
                    }
                }
                let _ = write!(self.out, "{}W n ", pdf::path(&whole, Affine::IDENTITY));
            }
        }
        self.out.push(HERE);
    }

    fn state(&mut self, fill: f64, stroke: f64) {
        let part = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        let s = (part(fill), part(stroke), self.dark);
        if s != (255, 255, false) {
            let n = self.sink.state(s);
            let _ = write!(self.out, "/G{n} gs ");
        }
    }

    fn path(&mut self, e: &El, look: &Look<'_>, alpha: f64) {
        let d = match e.kid("AbbreviatedData") {
            Some(d) => path(&d.words()),
            None => return,
        };
        if d.elements().is_empty() {
            return;
        }
        let on = |name: &str, usual: bool| e.flag(name).unwrap_or(usual);
        let fill = on("Fill", false).then(|| self.paint(look.kid("FillColor"), None));
        let stroke = on("Stroke", true).then(|| self.paint(look.kid("StrokeColor"), Some("0 0 0")));
        let (fill, stroke) = (fill.flatten(), stroke.flatten());
        let part = |p: &Option<Paint>| p.as_ref().map_or(1.0, |p| f64::from(p.alpha()) / 255.0);
        self.state(alpha * part(&fill), alpha * part(&stroke));
        let even = e
            .at("Rule")
            .is_some_and(|r| r.eq_ignore_ascii_case("Even-Odd"));
        let op = match (&fill, &stroke) {
            (Some(_), Some(_)) if even => "B*",
            (Some(_), Some(_)) => "B",
            (Some(_), None) if even => "f*",
            (Some(_), None) => "f",
            (None, Some(_)) => "S",
            (None, None) => return,
        };
        if let Some(p) = &fill {
            self.ink(p, false);
        }
        if let Some(p) = &stroke {
            self.ink(p, true);
            self.pen(look);
        }
        let _ = write!(self.out, "{}{op} ", pdf::path(&d, Affine::IDENTITY));
    }

    fn pen(&mut self, look: &Look<'_>) {
        let cap = match look.at("Cap") {
            Some("Round") => 1,
            Some("Square") => 2,
            _ => 0,
        };
        let join = match look.at("Join") {
            Some("Round") => 1,
            Some("Bevel") => 2,
            _ => 0,
        };
        let width = look.num("LineWidth").unwrap_or(0.353).max(0.0);
        let _ = write!(self.out, "{} w {cap} J {join} j ", num(width));
        if let Some(m) = look.num("MiterLimit").filter(|m| *m >= 1.0) {
            let _ = write!(self.out, "{} M ", num(m));
        }
        let dash = numbers(look.at("DashPattern").unwrap_or(""));
        if dash.iter().any(|d| *d > 0.0) && dash.iter().all(|d| *d >= 0.0) {
            let from = look.num("DashOffset").unwrap_or(0.0).max(0.0);
            let _ = write!(self.out, "[{}] {} d ", nums(&dash), num(from));
        }
    }

    fn ink(&mut self, p: &Paint, line: bool) {
        match p {
            Paint::Flat(c, _) => {
                let n = c.split(' ').count();
                let op = match (n, line) {
                    (1, false) => "g",
                    (1, true) => "G",
                    (4, false) => "k",
                    (4, true) => "K",
                    (_, false) => "rg",
                    (_, true) => "RG",
                };
                let _ = write!(self.out, "{c} {op} ");
            }
            Paint::Pattern(n, _) if line => {
                let _ = write!(self.out, "/Pattern CS /P{n} SCN ");
            }
            Paint::Pattern(n, _) => {
                let _ = write!(self.out, "/Pattern cs /P{n} scn ");
            }
        }
    }

    /// `usual`：没写颜色时用的。
    fn paint(&mut self, e: Option<&El>, usual: Option<&str>) -> Option<Paint> {
        let plain = || usual.map(|c| Paint::Flat(c.to_owned(), 255));
        let Some(e) = e else {
            return plain();
        };
        let alpha = e.num("Alpha").unwrap_or(255.0).clamp(0.0, 255.0) as u8;
        for k in &e.kids {
            let made = match &*k.name {
                "AxialShd" | "RadialShd" => self.shade(k),
                "GouraudShd" | "LaGouraudShd" => self.web(k),
                "Pattern" => self.tile(k),
                _ => continue,
            };
            return match made {
                Some(n) => Some(Paint::Pattern(n, alpha)),
                None => plain(),
            };
        }
        match self.res.color(e) {
            Some(c) => Some(Paint::Flat(c, alpha)),
            None => plain(),
        }
    }

    fn pattern(&mut self, id: Id) -> usize {
        self.sink.patterns.push(id);
        self.sink.patterns.len() - 1
    }

    /// 沿一条线、或者从一个圆到另一个圆慢慢变的颜色。
    fn shade(&mut self, e: &El) -> Option<usize> {
        let mut stops: Vec<(f64, [f64; 3])> = Vec::new();
        let all: Vec<&El> = e.all("Segment").collect();
        for (i, s) in all.iter().enumerate() {
            let even = i as f64 / (all.len() - 1).max(1) as f64;
            let at = s.num("Position").unwrap_or(even).clamp(0.0, 1.0);
            let c = s.kid("Color").and_then(|c| self.res.color(c))?;
            stops.push((stops.last().map_or(at, |l| l.0.max(at)), rgb(&c)));
        }
        let (first, last) = (*stops.first()?, *stops.last()?);
        if first.0 > 0.0 {
            stops.insert(0, (0.0, first.1));
        }
        if last.0 < 1.0 || stops.len() < 2 {
            stops.push((1.0, last.1));
        }
        let mut place = self.place;
        let (from, to) = (point(e.at("StartPoint"))?, point(e.at("EndPoint"))?);
        // 一遍遍重复的，接着往两头排。
        let kind = e.at("MapType").unwrap_or("Direct");
        let radial = e.is("RadialShd");
        let mut span = [from, to];
        if !radial && kind != "Direct" {
            let whole = (to - from).hypot();
            let unit = e.num("MapUnit").filter(|u| *u > 0.0).unwrap_or(whole);
            (span, stops) = repeat(span, unit / whole.max(1e-9), stops, kind == "Reflect");
        }
        let part = |a: &(f64, [f64; 3]), b: &(f64, [f64; 3])| {
            let (a, b) = (nums(&a.1), nums(&b.1));
            format!("<</FunctionType 2/Domain[0 1]/C0[{a}]/C1[{b}]/N 1>>")
        };
        let parts: String = stops.windows(2).map(|w| part(&w[0], &w[1])).collect();
        let n = stops.len() - 1;
        let inner: Vec<f64> = stops[1..n].iter().map(|s| s.0).collect();
        let encode = "0 1 ".repeat(n);
        let f = format!(
            "<</FunctionType 3/Domain[0 1]/Functions[{parts}]/Bounds[{}]/Encode[{encode}]>>",
            nums(&inner)
        );
        let more = e.num("Extend").unwrap_or(0.0) as u8;
        let extend = format!("{} {}", more & 1 != 0, more & 2 != 0);
        let shape = if radial {
            let r = |n: &str| e.num(n).unwrap_or(0.0).max(0.0);
            let long = e.num("Eccentricity").unwrap_or(0.0).clamp(0.0, 0.9999);
            let (mut a, mut b) = (from, to);
            if long > 0.0 {
                // 椭圆：把它的短轴压扁，圆心也要反过来摆。
                let turned = Affine::rotate(e.num("Angle").unwrap_or(0.0).to_radians());
                let squeeze = Affine::scale_non_uniform(1.0, (1.0 - long * long).sqrt());
                let m = Affine::translate(from.to_vec2()) * turned * squeeze;
                let m = m * Affine::translate(-from.to_vec2());
                place *= m;
                let back = m.inverse();
                (a, b) = (back * a, back * b);
            }
            let circles = [a.x, a.y, r("StartRadius"), b.x, b.y, r("EndRadius")];
            format!("/ShadingType 3/Coords[{}]", nums(&circles))
        } else {
            let ends = [span[0].x, span[0].y, span[1].x, span[1].y];
            format!("/ShadingType 2/Coords[{}]", nums(&ends))
        };
        let id = self.sink.pdf.add(format!(
            "<</PatternType 2/Matrix[{}]/Shading<<{shape}/ColorSpace/DeviceRGB/Function {f}\
             /Extend[{extend}]>>>>",
            matrix(place)
        ));
        Some(self.pattern(id))
    }

    /// 几个点各有颜色，中间慢慢过渡。
    fn web(&mut self, e: &El) -> Option<usize> {
        let mut dots = Vec::new();
        for p in e.all("Point") {
            let at = Point::new(p.num("X")?, p.num("Y")?);
            let c = rgb(&self.res.color(p.kid("Color")?)?);
            dots.push((at, c, p.num("EdgeFlag").unwrap_or(0.0) as u8));
        }
        let first = dots.first()?.0;
        let whole = dots
            .iter()
            .fold(Rect::from_points(first, first), |r, d| r.union_pt(d.0));
        let row = e.num("VerticesPerRow").map_or(0, |n| n as usize);
        let grid = e.is("LaGouraudShd");
        if grid && row < 2 {
            return None;
        }
        let mut data = Vec::new();
        for (at, c, flag) in &dots {
            if !grid {
                data.push(flag & 3);
            }
            let part = |v: f64, a: f64, b: f64| ((v - a) / (b - a).max(1e-9) * 65535.0) as u16;
            data.extend(part(at.x, whole.x0, whole.x1).to_be_bytes());
            data.extend(part(at.y, whole.y0, whole.y1).to_be_bytes());
            data.extend(c.map(|v| (v * 255.0).round() as u8));
        }
        let (kind, more) = if grid {
            (5, format!("/VerticesPerRow {row}"))
        } else {
            (4, "/BitsPerFlag 8".to_owned())
        };
        let ends = [
            whole.x0,
            whole.x1.max(whole.x0 + 1e-6),
            whole.y0,
            whole.y1.max(whole.y0 + 1e-6),
        ];
        let dict = format!(
            "/ShadingType {kind}/ColorSpace/DeviceRGB/BitsPerCoordinate 16/BitsPerComponent 8{more}\
             /Decode[{} 0 1 0 1 0 1]",
            nums(&ends)
        );
        let id = self.sink.pdf.stream(&dict, &data);
        let m = matrix(self.place);
        let id = (self.sink.pdf).add(format!("<</PatternType 2/Matrix[{m}]/Shading {id} 0 R>>"));
        Some(self.pattern(id))
    }

    /// 一小格铺满。
    fn tile(&mut self, e: &El) -> Option<usize> {
        if self.depth > DEEPEST {
            return None;
        }
        let good = |n: &str| e.num(n).filter(|v| *v > 0.0 && v.is_finite());
        let (w, h) = (good("Width")?, good("Height")?);
        let (dx, dy) = (good("XStep").unwrap_or(w), good("YStep").unwrap_or(h));
        let content = e.kid("CellContent")?;
        // 翻着面铺的，四格合成一大格。
        let how = e.at("ReflectMethod").unwrap_or("Normal");
        let flip = (
            matches!(how, "Column" | "RowAndColumn"),
            matches!(how, "Row" | "RowAndColumn"),
        );
        let place = self.place * turn(e);
        let saved = (std::mem::take(&mut self.out), self.place, self.depth);
        let links = self.links.len();
        self.depth += 1;
        // 图案里再有图案，从这一格算起。
        self.place = Affine::IDENTITY;
        let mut cell = String::new();
        for (i, j) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            if i == 1 && !flip.0 || j == 1 && !flip.1 {
                continue;
            }
            let side = |n: i32, step: f64, size: f64| match n {
                0 => (1.0, 0.0),
                _ => (-1.0, step + size),
            };
            let ((sx, x), (sy, y)) = (side(i, dx, w), side(j, dy, h));
            self.group(content, &[], 1.0);
            let one = std::mem::take(&mut self.out);
            let _ = write!(cell, "q {} cm {one}Q ", nums(&[sx, 0.0, 0.0, sy, x, y]));
        }
        (self.out, self.place, self.depth) = saved;
        self.links.truncate(links);
        let k = |f: bool| if f { 2.0 } else { 1.0 };
        let steps = (dx * k(flip.0), dy * k(flip.1));
        let size = (
            if flip.0 { dx + w } else { w },
            if flip.1 { dy + h } else { h },
        );
        let dict = format!(
            "/PatternType 1/PaintType 1/TilingType 1/BBox[0 0 {}]/XStep {}/YStep {}/Matrix[{}]\
             /Resources {} 0 R",
            nums(&[size.0, size.1]),
            num(steps.0),
            num(steps.1),
            matrix(place),
            self.shared
        );
        self.sink.written += cell.len();
        let id = self.sink.pdf.stream(&dict, cell.as_bytes());
        Some(self.pattern(id))
    }

    fn font(&mut self, id: &str) -> usize {
        let key = (self.res.file, id.to_owned());
        if let Some(n) = self.sink.fonts.get(&key) {
            return *n;
        }
        let none = (El::default(), None);
        let (e, at) = self.res.fonts.get(id).unwrap_or(&none);
        let file = at.as_ref().and_then(|at| self.pkg.read(at));
        let given = at.is_some();
        let f = Font::new(
            file,
            e.at("FontName").unwrap_or("").trim(),
            e.at("FamilyName").unwrap_or("").trim(),
            e.flag("Bold").unwrap_or(false),
            e.flag("Italic").unwrap_or(false),
        );
        self.sink.missing.fonts += u32::from(given && !f.embedded());
        let n = self.sink.all.len();
        self.sink.all.push(f);
        self.sink.fonts.insert(key, n);
        n
    }

    /// 一段文字里的每个字，和它摆在哪儿（一千分之一个字的坐标，到这段文字的坐标）。
    fn letters(&mut self, e: &El) -> Vec<(Mark, Affine)> {
        let size = e.num("Size").filter(|s| s.is_finite()).unwrap_or(3.175);
        let wide = e.num("HScale").filter(|s| s.is_finite()).unwrap_or(1.0);
        let turned = e.num("CharDirection").unwrap_or(0.0).to_radians();
        let read = e.num("ReadDirection").unwrap_or(0.0);
        let bold = e.num("Weight").is_some_and(|w| w >= 600.0);
        let italic = e.flag("Italic") == Some(true);
        let font = self.font(e.at("Font").unwrap_or(""));
        let mut out = Vec::new();
        let mut now = Point::ZERO;
        let mut maps: Vec<&El> = Vec::new();
        for t in &e.kids {
            if t.is("CGTransform") {
                maps.push(t);
                continue;
            }
            if !t.is("TextCode") {
                continue;
            }
            let text: Vec<char> = t.words().chars().collect();
            let mut at = Point::new(t.num("X").unwrap_or(now.x), t.num("Y").unwrap_or(now.y));
            now = at;
            let (dx, dy) = (steps(t.at("DeltaX")), steps(t.at("DeltaY")));
            let told = !dx.is_empty() || !dy.is_empty();
            for (n, (gids, words)) in shapes(&text, &std::mem::take(&mut maps))
                .into_iter()
                .enumerate()
            {
                let f = &mut self.sink.all[font];
                let mut own = at;
                for (i, gid) in gids.iter().enumerate() {
                    let words = if i == 0 { &*words } else { "" };
                    let l = f.letter(*gid, words);
                    let lean = if l.upright || italic && !f.italic {
                        0.2
                    } else {
                        0.0
                    };
                    let m = Affine::translate(own.to_vec2())
                        * Affine::rotate(turned)
                        * Affine::new([size * wide, 0.0, size * lean, -size, 0.0, 0.0])
                        * Affine::scale(0.001);
                    let step = l.width * size * wide;
                    own += match read {
                        90.0 => Vec2::new(0.0, size),
                        180.0 => Vec2::new(-step, 0.0),
                        270.0 => Vec2::new(0.0, -size),
                        _ => Vec2::new(step, 0.0),
                    };
                    let thick = l.thin || bold && !f.bold;
                    out.push((
                        Mark {
                            font,
                            letter: l,
                            thick,
                        },
                        m,
                    ));
                }
                if told {
                    // 不够的按最后一个算。
                    let d = |v: &[f64]| v.get(n).or(v.last()).copied().unwrap_or(0.0);
                    at += Vec2::new(d(&dx), d(&dy));
                } else {
                    at = own;
                }
            }
        }
        out
    }

    fn text(&mut self, e: &El, look: &Look<'_>, alpha: f64) {
        let on = |name: &str, usual: bool| e.flag(name).unwrap_or(usual);
        let fill = on("Fill", true).then(|| self.paint(look.kid("FillColor"), Some("0 0 0")));
        let stroke =
            on("Stroke", false).then(|| self.paint(look.kid("StrokeColor"), Some("0 0 0")));
        let (fill, stroke) = (fill.flatten(), stroke.flatten());
        let part = |p: &Option<Paint>| p.as_ref().map_or(1.0, |p| f64::from(p.alpha()) / 255.0);
        self.state(alpha * part(&fill), alpha * part(&stroke));
        if let Some(p) = &fill {
            self.ink(p, false);
        }
        let all = self.letters(e);
        if all.is_empty() {
            return;
        }
        self.out
            .push_str(if fill.is_some() { "BT " } else { "BT 3 Tr " });
        let mut last = None;
        for (m, at) in &all {
            let l = &m.letter;
            if last != Some((m.font, l.set)) {
                last = Some((m.font, l.set));
                let _ = write!(self.out, "/F{}_{} 1 Tf ", m.font, l.set);
            }
            // 字体自己已经按一千分之一算过。
            let at = matrix(*at * Affine::scale(1000.0));
            let _ = write!(self.out, "{at} Tm<{:02X}>Tj ", l.code);
        }
        self.out.push_str("ET ");
        if let Some(p) = &stroke {
            self.ink(p, true);
            self.pen(look);
            for (m, at) in &all {
                self.out.push_str(&pdf::path(&m.letter.path, *at));
            }
            self.out.push_str("S ");
        } else if let Some(p) = fill.filter(|_| all.iter().any(|a| a.0.thick)) {
            // 找不到粗体：照着字的边再描一圈。
            self.ink(&p, true);
            let size = e.num("Size").unwrap_or(3.175);
            let _ = write!(self.out, "{} w 1 j ", num(size / 36.0));
            for (m, at) in all.iter().filter(|a| a.0.thick) {
                self.out.push_str(&pdf::path(&m.letter.path, *at));
            }
            self.out.push_str("S ");
        }
    }

    fn image(&mut self, e: &El, bounds: Rect, alpha: f64) {
        let id = e.at("ResourceID").unwrap_or("");
        let mask = e.at("ImageMask").unwrap_or("");
        let Some(n) = self.picture(id, mask) else {
            self.sink.missing.pictures += 1;
            return;
        };
        self.state(alpha, alpha);
        // 没写变换的，铺满自己的一块。
        if e.at("CTM").is_none() {
            let size = [bounds.width(), 0.0, 0.0, bounds.height(), 0.0, 0.0];
            let _ = write!(self.out, "{} cm ", nums(&size));
        }
        self.show(n);
    }

    fn show(&mut self, picture: Id) {
        let n = self.sink.form(picture);
        let _ = write!(self.out, "1 0 0 -1 0 1 cm /X{n} Do ");
    }

    /// 整张图片，铺满变换以后的一块。
    pub fn whole(&mut self, picture: Id, to: Affine) {
        self.state(1.0, 1.0);
        let _ = write!(self.out, "{} cm ", matrix(to));
        self.show(picture);
    }

    /// 批注的样子：一组东西，自己有一块地方。
    pub fn held(&mut self, e: &El) {
        let at = area(e.at("Boundary"))
            .unwrap_or_default()
            .origin()
            .to_vec2();
        let (out, place) = (std::mem::take(&mut self.out), self.place);
        let to = Affine::translate(at);
        self.place = place * to;
        self.group(e, &[], 1.0);
        let body = std::mem::replace(&mut self.out, out);
        self.place = place;
        let _ = writeln!(self.out, "q {} cm {body}Q", matrix(to));
    }

    fn picture(&mut self, id: &str, mask: &str) -> Option<Id> {
        let key = (self.res.file, format!("{id} {mask}"));
        if let Some(n) = self.sink.images.get(&key) {
            return *n;
        }
        let read = |id: &str| self.pkg.read(self.res.pictures.get(id)?);
        let made = read(id).and_then(|b| {
            let mask = read(mask).and_then(|m| pixels::decode_rgba("mask", &m));
            put_picture(&mut self.sink.pdf, &b, mask.as_ref())
        });
        self.sink.images.insert(key, made);
        made
    }

    fn composite(&mut self, e: &El, look: &Look<'_>, alpha: f64) {
        let unit = (e.at("ResourceID")).and_then(|id| self.res.composites.get(id));
        let Some(content) = unit.and_then(|u| u.kid("Content")) else {
            self.sink.missing.objects += 1;
            return;
        };
        let over: Vec<&El> = look.0[1..].to_vec();
        self.group(content, &over, alpha);
    }
}

/// 隔开裁剪和内容的记号，画法里不会有。
const HERE: char = '\u{1}';

/// 用的是哪种字体的哪个字。
pub struct Mark {
    font: usize,
    letter: Rc<Letter>,
    thick: bool,
}

/// 一段文字分成一格格：每格有几个字形，代表哪几个字。`maps` 说哪些字不按字符找字形。
fn shapes(text: &[char], maps: &[&El]) -> Vec<(Vec<Option<u16>>, String)> {
    let mut out: Vec<(Vec<Option<u16>>, String)> =
        text.iter().map(|c| (vec![None], c.to_string())).collect();
    for m in maps {
        let n = |name: &str, usual: usize| m.num(name).map_or(usual, |v| v.max(0.0) as usize);
        let from = n("CodePosition", 0);
        let ids: Vec<u16> = m
            .kid("Glyphs")
            .map(|g| numbers(&g.words()).into_iter().map(|v| v as u16).collect())
            .unwrap_or_default();
        let count = n("CodeCount", 1).min(out.len().saturating_sub(from));
        if count == 0 || ids.is_empty() {
            continue;
        }
        if ids.len() >= count {
            for (i, id) in ids.iter().enumerate() {
                let own = &mut out[from + i.min(count - 1)].0;
                if i < count {
                    *own = vec![Some(*id)];
                } else {
                    own.push(Some(*id));
                }
            }
        } else {
            // 几个字合成一个字形（ﬁ）：文字都算在前面的字形上。
            let rest: String = out[from..from + count]
                .iter()
                .map(|o| o.1.as_str())
                .collect();
            for (i, o) in out[from..from + count].iter_mut().enumerate() {
                *o = match ids.get(i) {
                    Some(id) => (vec![Some(*id)], String::new()),
                    None => (Vec::new(), String::new()),
                };
            }
            out[from].1 = rest;
        }
    }
    out
}

/// 颜色写法换成红绿蓝，渐变里用。
fn rgb(c: &str) -> [f64; 3] {
    match numbers(c)[..] {
        [g] => [g; 3],
        [r, g, b] => [r, g, b],
        [c, m, y, k] => [c, m, y].map(|v| (1.0 - v) * (1.0 - k)),
        _ => [0.0; 3],
    }
}

/// 一段渐变往两头接着排，正着、反着轮流。
fn repeat(
    [from, to]: [Point; 2],
    unit: f64,
    stops: Vec<(f64, [f64; 3])>,
    back: bool,
) -> ([Point; 2], Vec<(f64, [f64; 3])>) {
    const TIMES: i32 = 24;
    let unit = unit.clamp(1e-3, 1.0);
    let step = (to - from) * unit;
    let mut all = Vec::new();
    for n in -TIMES..TIMES {
        let turned = back && n.rem_euclid(2) == 1;
        let mut own: Vec<(f64, [f64; 3])> = stops.clone();
        if turned {
            own = own.iter().rev().map(|s| (1.0 - s.0, s.1)).collect();
        }
        let whole = f64::from(2 * TIMES);
        all.extend(
            own.into_iter()
                .map(|(p, c)| ((f64::from(n + TIMES) + p) / whole, c)),
        );
    }
    let far = step * f64::from(TIMES);
    ([from - far, from + far], all)
}

/// 照片原样放进去，别的解开；`mask` 里亮的地方才显示。
pub fn put_picture(out: &mut Pdf, b: &[u8], mask: Option<&pixels::Rgba>) -> Option<Id> {
    if let Some((w, h, n)) = photo(b) {
        let soft = mask.map_or_else(String::new, |m| veil(out, m, 0));
        let space = if n == 1 { "Gray" } else { "RGB" };
        let dict = format!(
            "/Type/XObject/Subtype/Image/Width {w}/Height {h}/ColorSpace/Device{space}\
             /BitsPerComponent 8/Filter/DCTDecode{soft}"
        );
        return Some(out.raw(&dict, b));
    }
    let p = pixels::decode_rgba("picture", b)?;
    Some(put_pixels(out, &p, mask))
}

/// 每个点多不透明：取 `m` 的第几种颜色。
fn veil(out: &mut Pdf, m: &pixels::Rgba, part: usize) -> String {
    let dict = format!(
        "/Type/XObject/Subtype/Image/Width {}/Height {}/ColorSpace/DeviceGray/BitsPerComponent 8",
        m.w, m.h
    );
    let a: Vec<u8> = m.data.chunks_exact(4).map(|p| p[part]).collect();
    format!("/SMask {} 0 R", out.stream(&dict, &a))
}

/// 解开了的图；没有另给 `mask` 的，用它自己的透明度。
pub fn put_pixels(out: &mut Pdf, p: &pixels::Rgba, mask: Option<&pixels::Rgba>) -> Id {
    let clear = p.data.chunks_exact(4).any(|p| p[3] < 255);
    let soft = match mask {
        Some(m) => veil(out, m, 0),
        None if clear => veil(out, p, 3),
        None => String::new(),
    };
    let color: Vec<u8> = p
        .data
        .chunks_exact(4)
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect();
    let dict = format!(
        "/Type/XObject/Subtype/Image/Width {}/Height {}/ColorSpace/DeviceRGB/BitsPerComponent 8{soft}",
        p.w, p.h
    );
    out.stream(&dict, &color)
}

/// 普通的 JPEG：宽、高、几种颜色。四色的和少见的不算。
fn photo(b: &[u8]) -> Option<(u16, u16, u8)> {
    if !b.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return None;
    }
    let mut at = 2;
    loop {
        let [0xFF, kind, hi, lo] = *b.get(at..at + 4)? else {
            return None;
        };
        let len = usize::from(u16::from_be_bytes([hi, lo]));
        if matches!(kind, 0xC0..=0xC2) {
            let s = b.get(at + 4..at + 10)?;
            let two = |i: usize| u16::from_be_bytes([s[i], s[i + 1]]);
            let good = s[0] == 8 && matches!(s[5], 1 | 3) && two(1) > 0 && two(3) > 0;
            return good.then(|| (two(3), two(1), s[5]));
        }
        if matches!(kind, 0xC3..=0xCF | 0xD9 | 0xDA) && kind != 0xC4 {
            return None;
        }
        at += 2 + len;
    }
}

/// 一个框，写成 PDF 的。
pub fn bounds(r: Rect) -> String {
    let r = r.abs();
    nums(&[r.x0, r.y0, r.x1, r.y1])
}

/// 只画这一块。
pub fn within(r: Rect) -> String {
    let p = r.to_path(kurbo::DEFAULT_ACCURACY);
    format!("{}W n ", pdf::path(&p, Affine::IDENTITY))
}
