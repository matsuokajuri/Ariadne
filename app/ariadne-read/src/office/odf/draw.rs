//! 框、形状、线、组合：换成 Office 的图形。

use std::collections::HashMap;
use std::fmt::Write;

use specular_drawpage::kurbo::{Affine, BezPath, Ellipse, PathEl, Point, Rect, Shape, Vec2};
use specular_odf::geometry::{self, Eval, Part};

use super::super::depth::{Extrusion, Lights};
use super::super::draw::EMU;
use super::super::link;
use super::super::xml::{El, escape, number};
use super::{CM, Kind, Maker, Props, emu, ink, length, percent};

pub fn is_shape(n: &str) -> bool {
    matches!(
        n,
        "rect"
            | "ellipse"
            | "circle"
            | "line"
            | "connector"
            | "path"
            | "polygon"
            | "polyline"
            | "regular-polygon"
            | "custom-shape"
            | "caption"
            | "measure"
    )
}

/// 在哪、多大、转了多少（度，顺时针）。
#[derive(Clone, Copy, Debug, Default)]
pub struct Spot {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub turn: f64,
    pub flip: (bool, bool),
}

impl Spot {
    /// 转过以后占的地方。
    pub fn bounds(&self) -> Rect {
        let c = Point::new(self.x + self.w / 2.0, self.y + self.h / 2.0);
        let m = Affine::rotate_about(self.turn.to_radians(), c);
        m.transform_rect_bbox(Rect::new(self.x, self.y, self.x + self.w, self.y + self.h))
    }

    pub fn xml(&self, from: (f64, f64)) -> String {
        let mut a = String::new();
        if self.turn != 0.0 {
            let _ = write!(
                a,
                " rot=\"{}\"",
                (self.turn.rem_euclid(360.0) * 60000.0).round()
            );
        }
        for (on, n) in [(self.flip.0, "flipH"), (self.flip.1, "flipV")] {
            if on {
                let _ = write!(a, " {n}=\"1\"");
            }
        }
        format!(
            "<xfrm{a}><off x=\"{}\" y=\"{}\"/><ext cx=\"{}\" cy=\"{}\"/></xfrm>",
            emu(self.x - from.0),
            emu(self.y - from.1),
            emu(self.w),
            emu(self.h)
        )
    }
}

/// `rotate (1.57) translate (2cm 3cm)`：写在前面的先做。
fn transform(s: &str) -> Affine {
    let mut m = Affine::IDENTITY;
    for part in s.split(')').take(64) {
        let Some((name, args)) = part.split_once('(') else {
            continue;
        };
        let args: Vec<&str> = args.split([' ', ',']).filter(|a| !a.is_empty()).collect();
        let n = |i: usize| args.get(i).and_then(|a| number(a));
        let l = |i: usize| args.get(i).and_then(|a| length(a).or_else(|| number(a)));
        let op = match name.trim() {
            "rotate" => n(0).map(|a| Affine::rotate(-a)),
            "translate" => l(0).map(|x| Affine::translate((x, l(1).unwrap_or(0.0)))),
            "scale" => n(0).map(|x| Affine::scale_non_uniform(x, n(1).unwrap_or(x))),
            "skewX" => n(0).map(|a| Affine::skew(-a.tan(), 0.0)),
            "skewY" => n(0).map(|a| Affine::skew(0.0, -a.tan())),
            "matrix" => (|| Some(Affine::new([n(0)?, n(1)?, n(2)?, n(3)?, l(4)?, l(5)?])))(),
            _ => None,
        };
        m = op.unwrap_or(Affine::IDENTITY) * m;
    }
    m
}

fn view(e: &El) -> Option<Rect> {
    let v: Vec<f64> = e
        .at("viewBox")?
        .split([' ', ','])
        .filter(|s| !s.is_empty())
        .filter_map(number)
        .collect();
    (v.len() == 4 && v[2] > 0.0 && v[3] > 0.0)
        .then(|| Rect::new(v[0], v[1], v[0] + v[2], v[1] + v[3]))
}

/// 每一条路径自己的坐标大小：`100 100 0 0`。
fn sizes(e: &El) -> HashMap<usize, Rect> {
    let v: Vec<f64> = e
        .at("ooo:sub-view-size")
        .unwrap_or("")
        .split_whitespace()
        .map(|n| number(n).unwrap_or(0.0))
        .collect();
    v.as_chunks::<2>()
        .0
        .iter()
        .enumerate()
        .filter(|(_, [w, h])| *w > 0.0 && *h > 0.0)
        .map(|(i, [w, h])| (i, Rect::new(0.0, 0.0, *w, *h)))
        .collect()
}

fn into_box(v: Rect, w: f64, h: f64) -> Affine {
    Affine::scale_non_uniform(w / v.width(), h / v.height()) * Affine::translate((-v.x0, -v.y0))
}

/// 把路径里正好写着原来宽、高的坐标换成放宽以后的；横竖隔一个数轮一次。
fn stretch(path: &str, from: (f64, f64), to: (f64, f64)) -> String {
    let mut out = String::with_capacity(path.len() + 16);
    let mut across = true;
    let mut rest = path;
    while let Some(c) = rest.chars().next() {
        let inside = |c: char| !c.is_whitespace() && c != ',' && !c.is_ascii_uppercase();
        let n = if inside(c) {
            rest.find(|c| !inside(c)).unwrap_or(rest.len())
        } else {
            c.len_utf8()
        };
        let (word, tail) = rest.split_at(n);
        if inside(c) {
            let (a, b) = if across {
                (from.0, to.0)
            } else {
                (from.1, to.1)
            };
            match number(word) {
                Some(v) if (v - a).abs() < 1e-6 => {
                    let _ = write!(out, "{b}");
                }
                _ => out.push_str(word),
            }
            across = !across;
        } else {
            across |= c.is_ascii_uppercase();
            out.push_str(word);
        }
        rest = tail;
    }
    out
}

fn points(s: &str) -> Vec<Point> {
    s.split_whitespace()
        .filter_map(|p| p.split_once(','))
        .filter_map(|(x, y)| Some(Point::new(number(x)?, number(y)?)))
        .collect()
}

/// 歪着的图形：转多少度说不清楚，直接把轮廓歪好，按外框摆正。
fn slant(parts: &mut [Part], s: &mut Spot, m: Affine) {
    let [a, b, c, d, ..] = m.as_coeffs();
    let (kx, long) = (a.hypot(b).max(1e-9), c.hypot(d));
    if (a * c + b * d).abs() < 0.01 * kx * long {
        return;
    }
    // 轮廓现在按摆正以后的大小画着，先缩回原来的坐标。
    let ky = ((a * d - b * c).abs() / kx).max(1e-9);
    let m = Affine::new([a / kx, b / kx, c / ky, d / ky, 0.0, 0.0]);
    let mid = m * Point::new(s.w / 2.0, s.h / 2.0);
    for p in parts.iter_mut() {
        p.path.apply_affine(m);
    }
    let Some(r) = parts
        .iter()
        .map(|p| p.path.bounding_box())
        .reduce(|a, b| a.union(b))
    else {
        return;
    };
    for p in parts {
        p.path.apply_affine(Affine::translate((-r.x0, -r.y0)));
    }
    let (x, y) = (
        s.x + s.w / 2.0 + r.x0 - mid.x,
        s.y + s.h / 2.0 + r.y0 - mid.y,
    );
    *s = Spot {
        x,
        y,
        w: r.width(),
        h: r.height(),
        ..Spot::default()
    };
}

fn degrees(s: &str) -> Option<f64> {
    let s = s.trim();
    if let Some(r) = s.strip_suffix("grad") {
        return number(r).map(|v| v * 0.9);
    }
    s.strip_suffix("rad")
        .and_then(number)
        .map(f64::to_degrees)
        .or_else(|| number(s.trim_end_matches("deg")))
}

/// 一条路径写成 Office 的自画形状。
/// 只写着 Office 那边叫什么的形状，用那边的画法。
fn office_shape(e: &El) -> &str {
    let kind = e.kid("enhanced-geometry").and_then(|g| g.at("type"));
    kind.and_then(|k| k.strip_prefix("ooxml-"))
        .filter(|k| k.bytes().all(|b| b.is_ascii_alphanumeric()))
        .unwrap_or("rect")
}

fn geometry_xml(parts: &[Part], text: Option<Rect>) -> String {
    let mut o = String::from("<custGeom>");
    if let Some(r) = text {
        let _ = write!(
            o,
            "<rect l=\"{}\" t=\"{}\" r=\"{}\" b=\"{}\"/>",
            emu(r.x0),
            emu(r.y0),
            emu(r.x1),
            emu(r.y1)
        );
    }
    o.push_str("<pathLst>");
    for p in parts {
        let _ = write!(
            o,
            "<path fill=\"{}\" stroke=\"{}\">",
            if p.fill { "norm" } else { "none" },
            u8::from(p.stroke)
        );
        let pt = |p: Point| format!("<pt x=\"{}\" y=\"{}\"/>", emu(p.x), emu(p.y));
        for e in p.path.elements() {
            o.push_str(&match *e {
                PathEl::MoveTo(a) => format!("<moveTo>{}</moveTo>", pt(a)),
                PathEl::LineTo(a) => format!("<lnTo>{}</lnTo>", pt(a)),
                PathEl::QuadTo(a, b) => format!("<quadBezTo>{}{}</quadBezTo>", pt(a), pt(b)),
                PathEl::CurveTo(a, b, c) => {
                    format!("<cubicBezTo>{}{}{}</cubicBezTo>", pt(a), pt(b), pt(c))
                }
                PathEl::ClosePath => "<close/>".into(),
            });
        }
        o.push_str("</path>");
    }
    o.push_str("</pathLst></custGeom>");
    o
}

/// 尺寸线上没有写字的，量出来写上。
fn said_length(e: &El, p: &Props, long: f64) -> El {
    let unit = p.at("unit").unwrap_or("cm");
    let k = match unit {
        "mm" => CM / 10.0,
        "m" => CM * 100.0,
        "km" => CM * 100_000.0,
        "pt" => 1.0,
        "pc" => 12.0,
        "inch" => 72.0,
        "ft" => 864.0,
        "mi" => 72.0 * 63_360.0,
        _ => CM,
    };
    let digits = p
        .at("decimal-places")
        .and_then(number)
        .unwrap_or(2.0)
        .clamp(0.0, 10.0) as usize;
    let mut text = format!("{:.digits$}", long / k);
    if p.at("show-unit") == Some("true") {
        let _ = write!(text, " {}", if unit == "automatic" { "cm" } else { unit });
    }
    let line = super::super::xml::Node {
        name: "p".into(),
        text,
        ..Default::default()
    };
    let mut all = super::super::xml::Node {
        name: e.name.clone(),
        ..Default::default()
    };
    all.kids.push(line.into());
    all.into()
}

fn one(path: BezPath, closed: bool) -> Vec<Part> {
    vec![Part {
        path,
        fill: closed,
        stroke: true,
    }]
}

/// 画好的东西：放在哪，和它的 XML。
pub struct Drawn {
    pub spot: Spot,
    pub xml: String,
}

impl Maker<'_> {
    pub fn spot(&self, e: &El) -> Option<Spot> {
        let l = |n: &str| e.at(n).and_then(length);
        if let (Some(x1), Some(y1), Some(x2), Some(y2)) = (
            l("x1").or_else(|| l("start-x")),
            l("y1").or_else(|| l("start-y")),
            l("x2").or_else(|| l("end-x")),
            l("y2").or_else(|| l("end-y")),
        ) {
            return Some(Spot {
                x: x1.min(x2),
                y: y1.min(y2),
                w: (x1 - x2).abs(),
                h: (y1 - y2).abs(),
                turn: 0.0,
                flip: (x2 < x1, y2 < y1),
            });
        }
        if e.is("g") {
            let b = e
                .kids
                .iter()
                .filter_map(|k| self.spot(k))
                .map(|s| s.bounds())
                .reduce(|a, b| a.union(b))?;
            return Some(Spot {
                x: b.x0,
                y: b.y0,
                w: b.width(),
                h: b.height(),
                ..Spot::default()
            });
        }
        if !e.is("frame") && !is_shape(&e.name) {
            return None;
        }
        let (mut w, mut h) = (l("width").unwrap_or(0.0), l("height").unwrap_or(0.0));
        if let Some(b) = e.kid("text-box") {
            let least = |n: &str| b.at(n).and_then(length).unwrap_or(0.0);
            (w, h) = (w.max(least("min-width")), h.max(least("min-height")));
        }
        let (x, y) = (l("x").unwrap_or(0.0), l("y").unwrap_or(0.0));
        let Some(t) = e.at("transform") else {
            return Some(Spot {
                x,
                y,
                w,
                h,
                ..Spot::default()
            });
        };
        let m = transform(t);
        let [a, b, c, d, ..] = m.as_coeffs();
        let (kx, det) = (a.hypot(b).max(1e-9), a * d - b * c);
        let mid = m * Point::new(x + w / 2.0, y + h / 2.0);
        let (w, h) = (w * kx, h * det.abs() / kx);
        Some(Spot {
            x: mid.x - w / 2.0,
            y: mid.y - h / 2.0,
            w,
            h,
            turn: b.atan2(a).to_degrees(),
            flip: (false, det < 0.0),
        })
    }

    /// 图形。`from` 是坐标的原点。
    pub fn shape(&mut self, e: &El, from: (f64, f64)) -> Option<Drawn> {
        if e.at("layer")
            .is_some_and(|l| self.o.hidden.iter().any(|h| h == l))
            || matches!(
                e.at("ooo:display").or(e.at("display")),
                Some("none" | "printer")
            )
        {
            return None;
        }
        // 套着超链接的，或者写明了点一下做什么的。
        let (mut d, to) = if e.is("a") {
            let d = e.kids.iter().find_map(|k| self.shape(k, from))?;
            (d, e.at("href").and_then(link::odf))
        } else {
            (self.bare(e, from)?, link::action(e))
        };
        if let Some(to) = to
            && let Some(at) = d.xml.find('>').filter(|_| !d.xml.starts_with("<gr"))
        {
            let link = format!("<nvLink><hlinkClick href=\"{}\"/></nvLink>", escape(&to));
            d.xml.insert_str(at + 1, &link);
        }
        Some(d)
    }

    fn bare(&mut self, e: &El, from: (f64, f64)) -> Option<Drawn> {
        let mut spot = self.spot(e)?;
        let chain = self
            .o
            .shape_chain(self.scope, e.at("style-name").unwrap_or(""));
        let mut p = Props::of(&chain, "graphic-properties");
        p.0.extend(
            self.o
                .defaults("graphic")
                .and_then(|d| d.kid("graphic-properties").cloned()),
        );
        if e.is("g") {
            let mut inner = String::new();
            for k in &e.kids {
                if let Some(d) = self.shape(k, (0.0, 0.0)) {
                    inner.push_str(&d.xml);
                }
            }
            let own = spot.xml(from).replace("</xfrm>", "");
            let xml = format!(
                "<grpSp><nvGrpSpPr/><grpSpPr>{own}<chOff x=\"{}\" y=\"{}\"/><chExt cx=\"{}\" cy=\"{}\"/></xfrm></grpSpPr>{inner}</grpSp>",
                emu(spot.x),
                emu(spot.y),
                emu(spot.w),
                emu(spot.h)
            );
            return Some(Drawn { spot, xml });
        }
        if e.is("frame") {
            return self.frame(e, spot, &chain, &p, from);
        }
        if e.is("measure") {
            return Some(self.measure(e, &chain, &p, from));
        }
        if let Some(g) = e.kid("enhanced-geometry") {
            let mirror = ["mirror-horizontal", "mirror-vertical"].map(|n| g.at(n) == Some("true"));
            spot.flip.0 ^= mirror[0];
            spot.flip.1 ^= mirror[1];
            // 先转再翻：只往一个方向翻过的，看上去是往回转。
            if mirror[0] != mirror[1] {
                spot.turn = -spot.turn;
            }
        }
        self.mirror = spot.flip;
        let line = matches!(&*e.name, "line" | "connector" | "measure" | "polyline");
        let (mut parts, text) = self.outline(e, &mut spot);
        if let (Some(v), Some(t)) = (&mut parts, e.at("transform"))
            && !e.is("custom-shape")
        {
            slant(v, &mut spot, transform(t));
        }
        if let (Some(g), Some(v)) = (e.kid("enhanced-geometry"), &parts)
            && g.at("text-path") == Some("true")
        {
            return Some(self.word_art(e, v, &chain, &p, spot, from));
        }
        let geometry = match &parts {
            Some(p) => geometry_xml(p, text),
            None => format!(
                "<prstGeom prst=\"{}\"/>",
                if line { "line" } else { office_shape(e) }
            ),
        };
        let fill = if line {
            "<noFill/>".into()
        } else {
            self.fill(&p, true)
        };
        self.mirror = (false, false);
        self.ground(&fill);
        if e.is("line") && !e.words().trim().is_empty() {
            return Some(self.told_line(e, &chain, &p, spot, from));
        }
        let xml = format!(
            "<sp>{}<spPr>{}{geometry}{fill}{}{}{}</spPr>{}</sp>",
            self.holder(e),
            spot.xml(from),
            stroke(self, &p, true),
            shadow(&p),
            e.kid("enhanced-geometry")
                .map_or(String::new(), |g| extrusion(g, &p, (spot.w, spot.h))),
            self.words(e, e, &chain, &p, spot, true)
        );
        Some(Drawn { spot, xml })
    }

    /// 写着字的直线：字跟着线倾斜，从左往右读。
    fn told_line(
        &mut self,
        e: &El,
        chain: &[El],
        p: &Props,
        spot: Spot,
        from: (f64, f64),
    ) -> Drawn {
        let down = if spot.flip.0 == spot.flip.1 {
            spot.h
        } else {
            -spot.h
        };
        let long = spot.w.hypot(spot.h);
        let along = Spot {
            x: spot.x + (spot.w - long) / 2.0,
            y: spot.y + spot.h / 2.0,
            w: long,
            h: 0.0,
            turn: down.atan2(spot.w).to_degrees(),
            flip: (false, false),
        };
        let line = format!(
            "<sp>{}<spPr>{}<prstGeom prst=\"line\"/><noFill/>{}{}</spPr></sp>",
            self.holder(e),
            spot.xml(from),
            stroke(self, p, true),
            shadow(p),
        );
        let words = self.words(e, e, chain, p, along, true);
        let xml = format!(
            "<grpSp><nvGrpSpPr/><grpSpPr/>{line}<sp><spPr>{}<prstGeom prst=\"rect\"/><noFill/></spPr>{words}</sp></grpSp>",
            along.xml(from),
        );
        Drawn { spot, xml }
    }

    /// 艺术字：路径是字的上下两条线，形状的颜色和边线是字的。
    fn word_art(
        &mut self,
        e: &El,
        parts: &[Part],
        chain: &[El],
        p: &Props,
        spot: Spot,
        from: (f64, f64),
    ) -> Drawn {
        let unit = Affine::scale_non_uniform(1.0 / spot.w.max(1e-6), 1.0 / spot.h.max(1e-6));
        let d: String = parts
            .iter()
            .flat_map(|p| (unit * &p.path).elements().to_vec())
            .map(|e| {
                let q = |p: Point| format!("{:.5} {:.5}", p.x, p.y);
                match e {
                    PathEl::MoveTo(a) => format!("M{}", q(a)),
                    PathEl::LineTo(a) => format!("L{}", q(a)),
                    PathEl::QuadTo(a, b) => format!("Q{} {}", q(a), q(b)),
                    PathEl::CurveTo(a, b, c) => format!("C{} {} {}", q(a), q(b), q(c)),
                    PathEl::ClosePath => String::new(),
                }
            })
            .collect();
        let warp = format!(
            "<prstTxWarp full=\"1\" d=\"{d}\">{}{}</prstTxWarp></bodyPr>",
            self.fill(p, true),
            stroke(self, p, true)
        );
        // 没有字的，什么也不画。
        let words = self
            .words(e, e, chain, p, spot, true)
            .replacen("</bodyPr>", &warp, 1);
        let xml = format!(
            "<sp>{}<spPr>{}<prstGeom prst=\"rect\"/><noFill/><ln><noFill/></ln>{}</spPr>{words}</sp>",
            self.holder(e),
            spot.xml(from),
            shadow(p),
        );
        Drawn { spot, xml }
    }

    /// 尺寸线：两头的界线、带箭头的线和线上的数。
    fn measure(&mut self, e: &El, chain: &[El], p: &Props, from: (f64, f64)) -> Drawn {
        let l = |n: &str| e.at(n).and_then(length).unwrap_or(0.0);
        let (a, b) = (Point::new(l("x1"), l("y1")), Point::new(l("x2"), l("y2")));
        let long = (b - a).hypot();
        let along = if long > 0.0 {
            (b - a) / long
        } else {
            (1.0, 0.0).into()
        };
        // 从左往右量的，线在上面；写了“below”的反过来。
        let side = if p.at("placing") == Some("below") {
            -1.0
        } else {
            1.0
        };
        let out = Vec2::new(along.y, -along.x) * side;
        let get = |n: &str, d: f64| p.len(n).unwrap_or(d);
        let far = get("line-distance", CM * 0.8);
        let (gap, over) = (
            get("guide-distance", CM * 0.1),
            get("guide-overhang", CM * 0.2),
        );
        let (c, d) = (a + out * far, b + out * far);
        let guide = |q: Point, more: f64| (q + out * gap, q + out * (far + over + more));
        let mut lines = vec![(c, d, true)];
        for (q, n) in [(a, "start-guide"), (b, "end-guide")] {
            let (x, y) = guide(q, get(n, 0.0));
            lines.push((x, y, false));
        }
        let pen = stroke(self, p, true);
        // 界线没有箭头。
        let plain = pen
            .find("<headEnd")
            .or_else(|| pen.find("<tailEnd"))
            .map_or_else(|| pen.clone(), |i| format!("{}</ln>", &pen[..i]));
        let mut bounds = Rect::from_points(c, d);
        let mut xml = String::new();
        for (x, y, main) in lines {
            let r = Rect::from_points(x, y);
            bounds = bounds.union(r);
            let mut path = BezPath::new();
            path.move_to(x - r.origin().to_vec2());
            path.line_to(y - r.origin().to_vec2());
            let spot = Spot {
                x: r.x0,
                y: r.y0,
                w: r.width(),
                h: r.height(),
                ..Spot::default()
            };
            let _ = write!(
                xml,
                "<sp><spPr>{}{}<noFill/>{}</spPr></sp>",
                spot.xml(from),
                geometry_xml(&one(path, false), None),
                if main { &pen } else { &plain }
            );
        }
        // 数写在线的外侧，跟着线转，不倒着写。
        let mut turn = along.y.atan2(along.x).to_degrees();
        let flipped = !(-90.0..90.0).contains(&turn);
        if flipped {
            turn += 180.0;
        }
        let tall = CM;
        let up = if flipped { -side } else { side };
        let mid = c.midpoint(d) + Vec2::new(along.y, -along.x) * (side * tall / 2.0);
        let spot = Spot {
            x: mid.x - long / 2.0,
            y: mid.y - tall / 2.0,
            w: long,
            h: tall,
            turn,
            flip: (false, false),
        };
        let mut own = e.clone();
        if own.words().trim().is_empty() {
            own = said_length(e, p, long);
        }
        let words = self.words(&own, e, chain, p, spot, true);
        if let Some((_, rest)) = words.split_once('>').filter(|_| !words.is_empty()) {
            let rest = rest.split_once("</bodyPr>").map_or(rest, |r| r.1);
            let _ = write!(
                xml,
                "<sp><spPr>{}<prstGeom prst=\"rect\"/><noFill/></spPr><txBody><bodyPr lIns=\"0\" rIns=\"0\" tIns=\"12700\" bIns=\"12700\" wrap=\"none\" anchor=\"{}\"/>{}</sp>",
                spot.xml(from),
                if up > 0.0 { "b" } else { "t" },
                rest.replace("algn=\"l\"", "algn=\"ctr\"")
            );
        }
        Drawn {
            spot: Spot {
                x: bounds.x0,
                y: bounds.y0,
                w: bounds.width(),
                h: bounds.height(),
                ..Spot::default()
            },
            xml: format!("<grpSp><nvGrpSpPr/><grpSpPr/>{xml}</grpSp>"),
        }
    }

    /// 形状的轮廓和放字的地方；直线和方框不用。
    fn outline(&self, e: &El, s: &mut Spot) -> (Option<Vec<Part>>, Option<Rect>) {
        let (w, h) = (s.w, s.h);
        let boxed = |path: &str| -> Option<BezPath> {
            let p = BezPath::from_svg(path).ok()?;
            let v = view(e).unwrap_or_else(|| p.bounding_box());
            Some(into_box(v, w.max(1e-6), h.max(1e-6)) * p)
        };
        let round = |r: f64| {
            let r = r.min(w / 2.0).min(h / 2.0);
            Rect::new(0.0, 0.0, w, h).to_rounded_rect(r).to_path(0.01)
        };
        match &*e.name {
            "caption" => {
                let r = e.at("corner-radius").and_then(length).unwrap_or(0.0);
                let body = if r > 0.0 {
                    round(r)
                } else {
                    Rect::new(0.0, 0.0, w, h).to_path(0.01)
                };
                let mut v = one(body, true);
                let l = |n: &str| e.at(n).and_then(length);
                if let (Some(x), Some(y)) = (l("caption-point-x"), l("caption-point-y"))
                    && !Rect::new(0.0, 0.0, w, h).contains(Point::new(x, y))
                {
                    // 从左右两边的中间出去；正上方、正下方的，从上下出去。
                    let from = if x < 0.0 {
                        Point::new(0.0, h / 2.0)
                    } else if x > w {
                        Point::new(w, h / 2.0)
                    } else {
                        Point::new(w / 2.0, if y < 0.0 { 0.0 } else { h })
                    };
                    let mut p = BezPath::new();
                    p.move_to(from);
                    p.line_to((x, y));
                    v.extend(one(p, false));
                }
                (Some(v), Some(Rect::new(0.0, 0.0, w, h)))
            }
            "rect" => (
                e.at("corner-radius")
                    .and_then(length)
                    .filter(|r| *r > 0.0)
                    .map(|r| one(round(r), true)),
                None,
            ),
            "ellipse" | "circle" => {
                let kind = e.at("kind").unwrap_or("full");
                let k = 0.5 - std::f64::consts::FRAC_1_SQRT_2 / 2.0;
                let text = Some(Rect::new(w * k, h * k, w * (1.0 - k), h * (1.0 - k)));
                let (Some(a), Some(b)) = (
                    e.at("start-angle").and_then(degrees),
                    e.at("end-angle").and_then(degrees),
                ) else {
                    return (
                        Some(one(
                            Ellipse::from_rect(Rect::new(0.0, 0.0, w, h)).to_path(0.01),
                            true,
                        )),
                        text,
                    );
                };
                if kind == "full" {
                    return (
                        Some(one(
                            Ellipse::from_rect(Rect::new(0.0, 0.0, w, h)).to_path(0.01),
                            true,
                        )),
                        text,
                    );
                }
                let sweep = (b - a).rem_euclid(360.0);
                let sweep = if sweep == 0.0 { 360.0 } else { sweep };
                let c = Point::new(w / 2.0, h / 2.0);
                let arc = specular_drawpage::kurbo::Arc::new(
                    c,
                    (w / 2.0, h / 2.0),
                    -a.to_radians(),
                    -sweep.to_radians(),
                    0.0,
                );
                let mut p = arc.to_path(0.01);
                if kind == "section" {
                    p.line_to(c);
                }
                if kind != "arc" {
                    p.close_path();
                }
                (Some(one(p, kind != "arc")), None)
            }
            "path" => (
                e.at("d").and_then(boxed).map(|p| {
                    let closed = p.elements().contains(&PathEl::ClosePath);
                    one(p, closed)
                }),
                None,
            ),
            "polygon" | "polyline" => {
                let v = points(e.at("points").unwrap_or(""));
                let mut p = BezPath::new();
                for (i, q) in v.iter().enumerate() {
                    if i == 0 { p.move_to(*q) } else { p.line_to(*q) }
                }
                if p.elements().is_empty() {
                    return (None, None);
                }
                if e.is("polygon") {
                    p.close_path();
                }
                let v = view(e).unwrap_or_else(|| p.bounding_box());
                (
                    Some(one(
                        into_box(v, w.max(1e-6), h.max(1e-6)) * p,
                        e.is("polygon"),
                    )),
                    None,
                )
            }
            "regular-polygon" => {
                let n = e.num("corners").unwrap_or(3.0).clamp(3.0, 1000.0) as usize;
                let star = e.at("concave") == Some("true");
                let sharp = e
                    .at("sharpness")
                    .and_then(percent)
                    .unwrap_or(0.0)
                    .clamp(0.0, 1.0);
                let n = if star { n * 2 } else { n };
                let mut p = BezPath::new();
                for i in 0..n {
                    let a =
                        std::f64::consts::TAU * i as f64 / n as f64 - std::f64::consts::FRAC_PI_2;
                    let k = if star && i % 2 == 1 { 1.0 - sharp } else { 1.0 };
                    let q =
                        Point::new(w / 2.0 * (1.0 + k * a.cos()), h / 2.0 * (1.0 + k * a.sin()));
                    if i == 0 { p.move_to(q) } else { p.line_to(q) }
                }
                p.close_path();
                (Some(one(p, true)), None)
            }
            "connector" => {
                // 没有存走线的，中间拐两个直角，或者弯过去。
                if e.at("d").is_none() {
                    let q = |x: f64, y: f64| {
                        Point::new(
                            if s.flip.0 { w - x } else { x },
                            if s.flip.1 { h - y } else { y },
                        )
                    };
                    let mid = if w >= h {
                        [(w / 2.0, 0.0), (w / 2.0, h)]
                    } else {
                        [(0.0, h / 2.0), (w, h / 2.0)]
                    };
                    let [a, b] = mid.map(|(x, y)| q(x, y));
                    let mut p = BezPath::new();
                    p.move_to(q(0.0, 0.0));
                    match e.at("type") {
                        Some("line" | "lines") => {}
                        Some("curve") => p.curve_to(a, b, q(w, h)),
                        _ => {
                            p.line_to(a);
                            p.line_to(b);
                        }
                    }
                    if e.at("type") != Some("curve") {
                        p.line_to(q(w, h));
                    }
                    s.flip = (false, false);
                    return (Some(one(p, false)), None);
                }
                // 走线存着时照着画；坐标是百分之一毫米，从起点算起。
                let k = CM / 1000.0;
                let Some(p) = e
                    .at("d")
                    .and_then(|d| BezPath::from_svg(d).ok())
                    .filter(|p| p.elements().len() > 1)
                else {
                    return (None, None);
                };
                let Some(&PathEl::MoveTo(a)) = p.elements().first() else {
                    return (None, None);
                };
                let l = |n: &str| e.at(n).and_then(length).unwrap_or(0.0);
                let at = Affine::translate((l("x1"), l("y1")))
                    * Affine::scale(k)
                    * Affine::translate((-a.x, -a.y));
                let p = at * p;
                let b = p.bounding_box();
                *s = Spot {
                    x: b.x0,
                    y: b.y0,
                    w: b.width(),
                    h: b.height(),
                    ..Spot::default()
                };
                (
                    Some(one(Affine::translate((-b.x0, -b.y0)) * p, false)),
                    None,
                )
            }
            "custom-shape" => {
                let Some(g) = e.kid("enhanced-geometry") else {
                    return (None, None);
                };
                let modifiers: Vec<f64> = g
                    .at("modifiers")
                    .unwrap_or("")
                    .split([' ', ','])
                    .filter(|s| !s.is_empty())
                    .map(|v| number(v).unwrap_or(0.0))
                    .collect();
                let formulas: Vec<(String, String)> = g
                    .all("equation")
                    .map(|q| {
                        (
                            q.at("name").unwrap_or("").to_owned(),
                            q.at("formula").unwrap_or("").to_owned(),
                        )
                    })
                    .collect();
                let size = (w / CM * 1000.0, h / CM * 1000.0);
                let v = view(g)
                    .unwrap_or_else(|| Rect::new(0.0, 0.0, size.0.max(1.0), size.1.max(1.0)));
                // 有拉伸点的图形，圆角这些不跟着拉扁：长的那一边把坐标放宽，写死的右边、下边也跟着挪。
                let long = (size.0.max(1e-6) / size.1.max(1e-6)) * (v.height() / v.width());
                let wide = if long > 1.0 && g.at("path-stretchpoint-x").is_some() {
                    long
                } else {
                    1.0
                };
                let tall = if long < 1.0 && g.at("path-stretchpoint-y").is_some() {
                    1.0 / long
                } else {
                    1.0
                };
                let edge = (v.width(), v.height());
                let v = Rect::new(v.x0, v.y0, v.x0 + edge.0 * wide, v.y0 + edge.1 * tall);
                let move_edge = |s: &str| {
                    if wide > 1.0 || tall > 1.0 {
                        stretch(s, edge, (v.width(), v.height()))
                    } else {
                        s.to_owned()
                    }
                };
                let frame = geometry::Frame {
                    view: v,
                    log_w: size.0,
                    log_h: size.1,
                    has_fill: true,
                    has_stroke: true,
                };
                let mut ev = Eval::new(&formulas, &modifiers, frame);
                let to = into_box(v, w, h);
                let parts = match g.at("ooo:enhanced-path").or_else(|| g.at("enhanced-path")) {
                    Some(p) => {
                        // 从 Office 的格式转来的形状，每一条路径可以有自己的坐标大小；是 0 的
                        // 跟着整个形状。
                        let own = sizes(g);
                        p.split_inclusive('N')
                            .enumerate()
                            .flat_map(|(i, p)| match own.get(&i) {
                                Some(r) => geometry::build(p, &mut ev, into_box(*r, w, h)),
                                None => geometry::build(&move_edge(p), &mut ev, to),
                            })
                            .collect()
                    }
                    None => geometry::preset(g.at("type").unwrap_or(""), w, h)
                        .map(|p| one(p, true))
                        .unwrap_or_default(),
                };
                let text = g
                    .at("text-areas")
                    .and_then(|a| geometry::text_area(&move_edge(a), &mut ev))
                    .map(|r| to.transform_rect_bbox(r));
                let text = text.filter(|r| r.width() > 1.0 && r.height() > 1.0);
                ((!parts.is_empty()).then_some(parts), text)
            }
            _ => (None, None),
        }
    }

    /// 框里的东西：图片、文本、图表、表格。
    fn frame(
        &mut self,
        e: &El,
        spot: Spot,
        chain: &[El],
        p: &Props,
        from: (f64, f64),
    ) -> Option<Drawn> {
        let done = |xml: String| Some(Drawn { spot, xml });
        // 同一张图常存两份：LibreOffice 自己的矢量格式（.svm）别人不认，用另一份。
        let own = |k: &El| k.is("image") && k.at("href").is_some_and(|h| h.ends_with(".svm"));
        let spare = e.all("image").any(|k| !own(k));
        let known = e.kids.iter().any(|k| {
            matches!(
                &*k.name,
                "object" | "object-ole" | "plugin" | "applet" | "floating-frame"
            )
        });
        for k in e.kids.iter().filter(|k| !(spare && own(k))) {
            match &*k.name {
                "text-box" => {
                    // 框默认没有填充和边线。
                    let own = Props(
                        p.0.iter()
                            .filter(|g| {
                                g.at("fill").is_some() || g.at("background-color").is_some()
                            })
                            .cloned()
                            .collect(),
                    );
                    let corner = k.at("corner-radius").and_then(length).filter(|r| *r > 0.0);
                    let geometry = corner.map_or_else(
                        || "<prstGeom prst=\"rect\"/>".to_owned(),
                        |r| {
                            geometry_xml(
                                &one(
                                    Rect::new(0.0, 0.0, spot.w, spot.h)
                                        .to_rounded_rect(r)
                                        .to_path(0.01),
                                    true,
                                ),
                                None,
                            )
                        },
                    );
                    let fill = self.fill(&own, false);
                    self.ground(&fill);
                    return done(format!(
                        "<sp>{}<spPr>{}{geometry}{fill}{}{}</spPr>{}</sp>",
                        self.holder(e),
                        spot.xml(from),
                        stroke(self, p, false),
                        shadow(p),
                        self.words(k, e, chain, p, spot, false)
                    ));
                }
                "table" => {
                    let t = self.slide_table(k, spot);
                    return done(format!(
                        "<graphicFrame>{}<graphic><graphicData>{t}</graphicData></graphic></graphicFrame>",
                        spot.xml(from)
                    ));
                }
                "object" => {
                    let Some((o, styles)) = self.object(k) else {
                        continue;
                    };
                    // 外面还套着一层 `office:chart`，名字一样。
                    let mut all = Vec::new();
                    o.find_all("chart", &mut all);
                    if let Some(c) = all
                        .into_iter()
                        .find(|c| c.kid("plot-area").is_some())
                        .cloned()
                    {
                        let path = format!("charts/chart{}.xml", self.next());
                        let body = super::chart::convert(self.o, &o, styles.as_ref(), &c);
                        self.parts.put(&path, body);
                        let id = self.parts.link(&self.part, "chart", &path);
                        return done(format!(
                            "<graphicFrame>{}<graphic><graphicData><chart r:id=\"{id}\"/></graphicData></graphic></graphicFrame>",
                            spot.xml(from)
                        ));
                    }
                    let math = if o.is("math") {
                        Some(o.clone())
                    } else {
                        o.find("math").cloned()
                    };
                    if let Some(m) = math {
                        let m = super::super::math::raw(&m);
                        return done(format!(
                            "<sp><spPr>{}<prstGeom prst=\"rect\"/><noFill/></spPr><txBody><bodyPr lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\" wrap=\"none\" anchor=\"ctr\"/><p>{m}</p></txBody></sp>",
                            spot.xml(from)
                        ));
                    }
                }
                "image" => {
                    let id = match self.picture(k) {
                        Some(id) => id,
                        // 后面还有别的样子可用的，不急着说没有。
                        None if e.kids.iter().filter(|k| k.is("image")).count() > 1 || known => {
                            continue;
                        }
                        // 链接到别处的图片，不去读；写明在哪儿，由后面统一说。
                        None => match k.at("href").filter(|h| !h.is_empty()) {
                            Some(h) => self.parts.external(&self.part, "image", h),
                            None => continue,
                        },
                    };
                    let crop = self.crop(k, p, (spot.w, spot.h));
                    let alpha = p
                        .at("image-opacity")
                        .or_else(|| p.at("opacity"))
                        .and_then(percent)
                        .filter(|a| *a < 1.0);
                    let alpha = alpha
                        .map(|a| format!("<alphaModFix amt=\"{}\"/>", (a * 100_000.0).round()))
                        .unwrap_or_default();
                    let mode = p.at("color-mode").unwrap_or("standard");
                    let (mut bright, mut contrast) = (
                        p.at("luminance").and_then(percent).unwrap_or(0.0),
                        p.at("contrast").and_then(percent).unwrap_or(0.0),
                    );
                    let tone = match mode {
                        "greyscale" => "<grayscl/>",
                        "mono" => "<biLevel thresh=\"50000\"/>",
                        _ => "",
                    };
                    if mode == "watermark" {
                        (bright, contrast) = (bright + 0.5, contrast - 0.7);
                    }
                    let mut gray = tone.to_owned();
                    if bright != 0.0 || contrast != 0.0 {
                        let _ = write!(
                            gray,
                            "<lum bright=\"{:.0}\" contrast=\"{:.0}\"/>",
                            bright * 100_000.0,
                            contrast.max(-1.0) * 100_000.0
                        );
                    }
                    let mut s = spot;
                    let mirror = p.at("mirror").unwrap_or("none");
                    s.flip.0 ^= mirror.contains("horizontal");
                    s.flip.1 ^= mirror.contains("vertical");
                    let line = stroke(self, p, false);
                    return done(format!(
                        "<pic><nvPicPr>{}</nvPicPr><blipFill><blip r:embed=\"{id}\">{alpha}{gray}</blip>{crop}<stretch><fillRect/></stretch></blipFill>\
                         <spPr>{}<prstGeom prst=\"rect\"/>{line}{}</spPr></pic>",
                        said(e),
                        s.xml(from),
                        shadow(p)
                    ));
                }
                "object-ole" | "plugin" | "applet" => {}
                _ => {}
            }
        }
        known.then(|| Drawn {
            spot,
            xml: format!(
                "<sp><spPr>{}<prstGeom prst=\"rect\"/><noFill/><ln w=\"9525\"><solidFill><srgbClr val=\"999999\"/></solidFill><prstDash val=\"dash\"/></ln></spPr>\
                 <txBody><bodyPr anchor=\"ctr\"/><p><pPr algn=\"ctr\"/><r><rPr sz=\"1000\"/><t>{}</t></r></p></txBody></sp>",
                spot.xml(from),
                t!("嵌入对象，不支持显示")
            ),
        })
    }

    /// 图片裁掉的边：写的是按图片原来的大小量的长度。
    fn crop(&self, image: &El, p: &Props, frame: (f64, f64)) -> String {
        let Some(c) = p.at("clip").and_then(|c| c.trim().strip_prefix("rect(")) else {
            return String::new();
        };
        let v: Vec<f64> = c
            .trim_end_matches(')')
            .split([' ', ','])
            .filter(|s| !s.is_empty())
            .map(|s| length(s).unwrap_or(0.0))
            .collect();
        if v.len() != 4 || v.iter().all(|v| v.abs() < 0.01) {
            return String::new();
        }
        let Some((w, h)) = self.natural(image) else {
            return String::new();
        };
        let size = scale_said(&v, (w, h), frame);
        let (w, h) = (w * size, h * size);
        let k = |v: f64, all: f64| (v / all * 100_000.0).round();
        format!(
            "<srcRect l=\"{}\" t=\"{}\" r=\"{}\" b=\"{}\"/>",
            k(v[3], w),
            k(v[0], h),
            k(v[1], w),
            k(v[2], h)
        )
    }

    /// 替代文字，和占位符的种类：标题要认出来，目录里用。
    fn holder(&self, e: &El) -> String {
        let kind = match e.at("class") {
            Some("title") => "<nvPr><ph type=\"title\"/></nvPr>",
            _ => "",
        };
        format!("<nvSpPr>{}{kind}</nvSpPr>", said(e))
    }

    /// 形状里的字。`solid` 是形状（字默认离边一点），否则是文本框。
    fn words(
        &mut self,
        e: &El,
        own: &El,
        chain: &[El],
        p: &Props,
        spot: Spot,
        solid: bool,
    ) -> String {
        let kids: Vec<El> = e
            .kids
            .iter()
            .filter(|k| matches!(&*k.name, "p" | "h" | "list" | "table" | "section"))
            .cloned()
            .collect();
        // 连在一起的文本框：字都在第一个里，后面的只写着接第几个。
        let link = own
            .at("name")
            .and_then(|n| self.text.chains.get(n))
            .copied();
        let link = link.filter(|_| self.kind == Kind::Text);
        let held = |k: &El| {
            !k.words().trim().is_empty()
                || k.find("frame").is_some()
                || ["page-number", "date-time", "header", "footer"]
                    .iter()
                    .any(|n| k.find(n).is_some())
                || k.find("s").is_some()
        };
        if !kids.iter().any(held) && link.is_none_or(|l| l.1 == 0) {
            return String::new();
        }
        let inset = |side: &str, d: f64| {
            p.side("padding", side).and_then(length).unwrap_or(
                if solid && self.kind != Kind::Slides {
                    d
                } else {
                    0.0
                },
            )
        };
        let mut b = format!(
            "<bodyPr lIns=\"{}\" tIns=\"{}\" rIns=\"{}\" bIns=\"{}\"",
            emu(inset("left", 7.1)),
            emu(inset("top", 3.55)),
            emu(inset("right", 7.1)),
            emu(inset("bottom", 3.55))
        );
        b.push_str(
            match p
                .at("textarea-vertical-align")
                .or_else(|| p.at("vertical-align"))
            {
                Some("middle") => " anchor=\"ctr\"",
                Some("bottom") => " anchor=\"b\"",
                _ => " anchor=\"t\"",
            },
        );
        if self.kind != Kind::Text {
            // 文字比框窄时，整块居中。
            if p.at("textarea-horizontal-align") == Some("center") {
                b.push_str(" anchorCtr=\"1\"");
            }
            if p.at("overflow-behavior") == Some("clip") {
                b.push_str(" vertOverflow=\"clip\"");
            }
            let turn = e
                .kid("enhanced-geometry")
                .and_then(|g| g.at("text-rotate-angle"))
                .and_then(|a| number(a).or_else(|| degrees(a)))
                .filter(|a| *a != 0.0);
            if let Some(a) = turn {
                let _ = write!(b, " rot=\"{}\"", (-a * 60_000.0).round());
            }
            if let Some(c) = p.kid("columns") {
                let n = c.num("column-count").unwrap_or(1.0);
                let gap = c.at("column-gap").and_then(length).unwrap_or(0.0);
                let _ = write!(b, " numCol=\"{n}\" spcCol=\"{}\"", emu(gap));
            }
        }
        // 默认样式里也写着横排，所以找的是哪一层说了竖排。
        let para = Props::of(chain, "paragraph-properties");
        let way =
            p.0.iter()
                .chain(&para.0)
                .filter_map(|e| e.at("writing-mode"))
                .find(|m| !m.starts_with("lr") && !m.starts_with("rl"));
        b.push_str(match way {
            Some("sideways-rl") => " vert=\"vert\"",
            Some("sideways-lr" | "bt-lr") => " vert=\"vert270\"",
            Some(m) if m.starts_with("tb") => " vert=\"eaVert\"",
            _ => "",
        });
        // 文本框总是换行的，这一项只管画出来的形状。
        if solid && p.at("wrap-option") == Some("no-wrap")
            || p.at("auto-grow-width") == Some("true") && self.kind == Kind::Slides
        {
            b.push_str(" wrap=\"none\"");
        }
        b.push('>');
        if p.at("fit-to-size") == Some("shrink-to-fit") || p.at("shrink-to-fit") == Some("true") {
            let k = p
                .at("fit-to-size-font-scale")
                .and_then(percent)
                .map(|v| format!(" fontScale=\"{}\"", (v * 100_000.0).round()))
                .unwrap_or_default();
            let _ = write!(b, "<normAutofit{k}/>");
        } else if self.kind == Kind::Text
            && link.is_none()
            && if solid {
                p.at("auto-grow-height") == Some("true")
            } else {
                e.at("min-height").is_some()
                    || e.kid("text-box")
                        .is_some_and(|t| t.at("min-height").is_some())
            }
        {
            b.push_str("<spAutoFit/>");
        }
        b.push_str("</bodyPr>");
        if self.kind == Kind::Text {
            let id = match link {
                Some((i, k)) if k > 0 => {
                    return format!("<linkedTxbx id=\"s{i}\" seq=\"{k}\"/>{b}");
                }
                Some((i, _)) => format!(" id=\"s{i}\""),
                None => String::new(),
            };
            let t = self.boxed(&kids, chain, spot, solid);
            return format!("<txbx{id}><txbxContent>{t}</txbxContent></txbx>{b}");
        }
        let t = self.paragraphs(&kids, own, chain);
        format!("<txBody>{b}{t}</txBody>")
    }

    pub fn fill(&mut self, p: &Props, solid: bool) -> String {
        let (o, scope) = (self.o, self.scope);
        let named = |tag: &str, by: &str| p.at(by).and_then(|n| o.style(scope, tag, n)).cloned();
        let veil = named("opacity", "opacity-name")
            .filter(|_| p.at("opacity").and_then(percent).is_none_or(|a| a >= 1.0));
        let veil = veil.map(|v| {
            Ramp::of(
                &v,
                (self.mirror, self.o.tenths),
                |s| {
                    s.at("stop-opacity")
                        .and_then(|o| percent(o).or_else(|| number(o)))
                },
                |v, end| {
                    v.at(if end { "end" } else { "start" })
                        .and_then(percent)
                        .unwrap_or(0.0)
                },
            )
        });
        let plain = p.at("opacity").and_then(percent).unwrap_or(1.0);
        let color = |c: &str, k: f64, veil: Option<f64>| {
            let a = plain * veil.unwrap_or(1.0);
            let a = if a < 1.0 {
                format!("<alpha val=\"{}\"/>", (a * 100_000.0).round())
            } else {
                String::new()
            };
            let c = ink(c).unwrap_or_else(|| "000000".into());
            let v = |i: usize| {
                (f64::from(u8::from_str_radix(&c[i..i + 2], 16).unwrap_or(0)) * k).round() as u8
            };
            format!(
                "<srgbClr val=\"{:02X}{:02X}{:02X}\">{a}</srgbClr>",
                v(0),
                v(2),
                v(4)
            )
        };
        let back = p.at("background-color").filter(|c| ink(c).is_some());
        let image = p
            .kid("background-image")
            .filter(|i| {
                i.at("href").is_some_and(|h| !h.is_empty()) || i.kid("binary-data").is_some()
            })
            .cloned();
        if let Some(i) =
            image.filter(|i| p.at("fill").is_none() && i.at("repeat") != Some("no-repeat"))
            && let Some(id) = self.picture(&i)
        {
            let how = if i.at("repeat") == Some("stretch") {
                "<stretch><fillRect/></stretch>"
            } else {
                "<tile/>"
            };
            return format!("<blipFill><blip r:embed=\"{id}\"/>{how}</blipFill>");
        }
        match p.at("fill") {
            Some("none") => "<noFill/>".into(),
            Some("gradient") => {
                let Some(g) = named("gradient", "fill-gradient-name") else {
                    return "<noFill/>".into();
                };
                let ramp = Ramp::of(
                    &g,
                    (self.mirror, self.o.tenths),
                    |s| {
                        Some((
                            s.at("color-value")
                                .or_else(|| s.at("stop-color"))?
                                .to_owned(),
                            1.0,
                        ))
                    },
                    |g, end| {
                        let (c, k) = if end {
                            ("end-color", "end-intensity")
                        } else {
                            ("start-color", "start-intensity")
                        };
                        (
                            g.at(c).unwrap_or("#000000").to_owned(),
                            g.at(k).and_then(percent).unwrap_or(1.0),
                        )
                    },
                );
                // 颜色和透明度各有各的渐变：方向一样就合成一条；不一样只能取透明度的平均值。
                let same = veil.as_ref().is_some_and(|v| v.way == ramp.way);
                let mean = veil.as_ref().map(Ramp::mean);
                let list: Vec<(f64, String)> = if let Some(v) = veil.as_ref().filter(|_| same) {
                    let mut at: Vec<f64> = ramp
                        .stops
                        .iter()
                        .map(|s| s.0)
                        .chain(v.stops.iter().map(|s| s.0))
                        .collect();
                    at.sort_by(f64::total_cmp);
                    at.dedup();
                    at.iter()
                        .map(|&t| {
                            let (c, k) = ramp.near(t);
                            (t, color(&c, k, Some(v.value(t))))
                        })
                        .collect()
                } else {
                    ramp.stops
                        .iter()
                        .map(|(o, (c, k))| (*o, color(c, *k, mean)))
                        .collect()
                };
                gradient(&list, &ramp.way)
            }
            Some("bitmap") => {
                let Some(id) =
                    named("fill-image", "fill-image-name").and_then(|i| self.picture(&i))
                else {
                    return "<noFill/>".into();
                };
                let how = match p.at("repeat") {
                    Some("stretch") => "<stretch><fillRect/></stretch>".to_owned(),
                    r => tile(p, r == Some("no-repeat")),
                };
                let fade = if plain < 1.0 {
                    format!("<alphaModFix amt=\"{}\"/>", (plain * 100_000.0).round())
                } else {
                    String::new()
                };
                format!("<blipFill><blip r:embed=\"{id}\">{fade}</blip>{how}</blipFill>")
            }
            Some("hatch") => {
                let h = named("hatch", "fill-hatch-name").unwrap_or_default();
                let a = h
                    .at("rotation")
                    .map_or(0.0, |a| {
                        number(a).map_or_else(|| degrees(a).unwrap_or(0.0), |v| v / 10.0)
                    })
                    .rem_euclid(180.0);
                let gap = h.at("distance").and_then(length).unwrap_or(3.0);
                let fold = match h.at("style") {
                    Some("double") => 2,
                    Some("triple") => 3,
                    _ => 1,
                };
                let solid = p.at("fill-hatch-solid") == Some("true");
                let back = if solid {
                    color(p.at("fill-color").unwrap_or("#ffffff"), 1.0, None)
                } else {
                    "<srgbClr val=\"FFFFFF\"><alpha val=\"0\"/></srgbClr>".into()
                };
                format!(
                    "<pattFill prst=\"hatch:{gap:.2}:{a:.1}:{fold}\"><fgClr>{}</fgClr><bgClr>{back}</bgClr></pattFill>",
                    color(h.at("color").unwrap_or("#000000"), 1.0, None)
                )
            }
            Some("solid") => match &veil {
                Some(v) => {
                    let c = p.at("fill-color").unwrap_or("#729fcf");
                    let list: Vec<_> = v
                        .stops
                        .iter()
                        .map(|(o, a)| (*o, color(c, 1.0, Some(*a))))
                        .collect();
                    gradient(&list, &v.way)
                }
                None => format!(
                    "<solidFill>{}</solidFill>",
                    color(p.at("fill-color").unwrap_or("#729fcf"), 1.0, None)
                ),
            },
            _ => match (back, p.at("fill-color")) {
                (Some(c), _) => format!("<solidFill>{}</solidFill>", color(c, 1.0, None)),
                (None, Some(c)) if solid => {
                    format!("<solidFill>{}</solidFill>", color(c, 1.0, None))
                }
                _ => "<noFill/>".into(),
            },
        }
    }
}

/// 图片怎么铺：一格多大、从形状的哪里铺起；`once` 是只放一张。
fn tile(p: &Props, once: bool) -> String {
    let long = |n: &str| p.len(n).filter(|v| *v > 0.0);
    let size = long("fill-image-width").zip(long("fill-image-height"));
    let size = size.map_or_else(String::new, |(w, h)| {
        format!(" w=\"{}\" h=\"{}\"", emu(w), emu(h))
    });
    let at = match p.at("fill-image-ref-point").unwrap_or("center") {
        "top-left" => "tl",
        "top" => "t",
        "top-right" => "tr",
        "left" => "l",
        "right" => "r",
        "bottom-left" => "bl",
        "bottom" => "b",
        "bottom-right" => "br",
        _ => "ctr",
    };
    let once = if once { " once=\"1\"" } else { "" };
    format!("<tile algn=\"{at}\"{size}{once}/>")
}

/// 一条渐变：各处的值，和怎么铺（写好的 `lin` 或 `path`）。颜色和透明度都用它。
struct Ramp<T> {
    stops: Vec<(f64, T)>,
    way: String,
}

impl<T: Clone> Ramp<T> {
    /// `stop` 读一个中间的点，`end` 读老写法的头和尾。
    fn of(
        g: &El,
        (mirror, tenths): ((bool, bool), bool),
        stop: impl Fn(&El) -> Option<T>,
        end: impl Fn(&El, bool) -> T,
    ) -> Self {
        let mut stops: Vec<(f64, T)> = g
            .kids
            .iter()
            .filter(|k| k.is("gradient-stop") || k.is("opacity-stop"))
            .filter_map(|s| Some((s.num("offset")?, stop(s)?)))
            .collect();
        if stops.len() < 2 {
            stops = vec![(0.0, end(g, false)), (1.0, end(g, true))];
        }
        let edge = g
            .at("border")
            .and_then(percent)
            .unwrap_or(0.0)
            .clamp(0.0, 0.99);
        for s in &mut stops {
            s.0 = edge + s.0 * (1.0 - edge);
        }
        let style = g.at("style").unwrap_or("linear");
        let round = !matches!(style, "linear" | "axial");
        if style == "axial" {
            // 从中间往两边。
            let half = stops.iter().rev();
            let mut all: Vec<_> = half.map(|(o, c)| (0.5 - o / 2.0, c.clone())).collect();
            all.extend(stops.iter().map(|(o, c)| (0.5 + o / 2.0, c.clone())));
            stops = all;
        } else if round {
            // 这里从外往里数，Office 从里往外数。
            stops = stops
                .iter()
                .rev()
                .map(|(o, c)| (1.0 - o, c.clone()))
                .collect();
        }
        let way = if round {
            let at = |n: &str, back: bool| {
                let v = g.at(n).and_then(percent).unwrap_or(0.5) * 100_000.0;
                if back { 100_000.0 - v } else { v }
            };
            let (x, y) = (at("cx", mirror.0), at("cy", mirror.1));
            let kind = match style {
                "ellipsoid" => "ellipsoid",
                "square" | "rectangular" => "rect",
                _ => "radial",
            };
            format!(
                "<path path=\"{kind}\"><fillToRect l=\"{x}\" r=\"{}\" t=\"{y}\" b=\"{}\"/></path>",
                100_000.0 - x,
                100_000.0 - y
            )
        } else {
            let a = g.at("angle").map_or(0.0, |a| {
                number(a).map_or_else(
                    || degrees(a).unwrap_or(0.0),
                    |v| if tenths || v > 360.0 { v / 10.0 } else { v },
                )
            });
            let a = 90.0 - a;
            format!(
                "<lin ang=\"{}\" scaled=\"0\"/>",
                (a.rem_euclid(360.0) * 60000.0).round()
            )
        };
        Ramp { stops, way }
    }

    /// `t` 那里用哪一点的值。
    fn near(&self, t: f64) -> T {
        let s = self
            .stops
            .iter()
            .rfind(|s| s.0 <= t)
            .unwrap_or(&self.stops[0]);
        s.1.clone()
    }
}

impl Ramp<f64> {
    fn value(&self, t: f64) -> f64 {
        let i = self.stops.partition_point(|s| s.0 <= t);
        match (i.checked_sub(1).map(|i| self.stops[i]), self.stops.get(i)) {
            (Some(a), Some(b)) => a.1 + (b.1 - a.1) * (t - a.0) / (b.0 - a.0).max(1e-9),
            (Some(a), None) => a.1,
            (None, b) => b.map_or(1.0, |b| b.1),
        }
    }

    fn mean(&self) -> f64 {
        (0..=20)
            .map(|i| self.value(f64::from(i) / 20.0))
            .sum::<f64>()
            / 21.0
    }
}

/// 形状怎么转、怎么翻，线性渐变的方向都不变。
fn gradient(stops: &[(f64, String)], way: &str) -> String {
    let list: String = stops
        .iter()
        .map(|(o, c)| format!("<gs pos=\"{}\">{c}</gs>", (o * 100_000.0).round()))
        .collect();
    format!("<gradFill rotWithShape=\"0\"><gsLst>{list}</gsLst>{way}</gradFill>")
}

pub fn stroke(m: &Maker<'_>, p: &Props, solid: bool) -> String {
    let none = "<ln><noFill/></ln>".to_owned();
    let kind = p
        .at("stroke")
        .unwrap_or(if solid { "solid" } else { "none" });
    if kind == "none" {
        // 文字处理里的框用边框的写法。
        let edge = p.side("border", "top").and_then(super::border);
        let Some((w, style, c)) = edge.filter(|_| !solid) else {
            return none;
        };
        let dash = match style {
            "dotted" => "<prstDash val=\"sysDot\"/>",
            "dashed" => "<prstDash val=\"dash\"/>",
            _ => "",
        };
        return format!(
            "<ln w=\"{}\"><solidFill><srgbClr val=\"{c}\"/></solidFill>{dash}<miter/></ln>",
            emu(w)
        );
    }
    let width = p.len("stroke-width").unwrap_or(0.0);
    let color = p
        .at("stroke-color")
        .and_then(ink)
        .unwrap_or_else(|| "000000".into());
    let alpha = p
        .at("stroke-opacity")
        .and_then(|a| percent(a).or_else(|| number(a)))
        .filter(|a| *a < 1.0);
    let alpha = alpha
        .map(|a| format!("<alpha val=\"{}\"/>", (a * 100_000.0).round()))
        .unwrap_or_default();
    let cap = match p.at("stroke-linecap") {
        Some("round") => " cap=\"rnd\"",
        Some("square") => " cap=\"sq\"",
        _ => "",
    };
    let mut o = format!(
        "<ln w=\"{}\"{cap}><solidFill><srgbClr val=\"{color}\">{alpha}</srgbClr></solidFill>",
        emu(width)
    );
    if kind == "dash" {
        let d = p
            .at("stroke-dash")
            .and_then(|n| m.o.style(m.scope, "stroke-dash", n))
            .cloned()
            .unwrap_or_default();
        // 长度写成绝对的，或者线宽的百分之几。
        let long = |n: &str| {
            d.at(n)
                .and_then(|v| percent(v).or_else(|| length(v).map(|l| l / width.max(0.75))))
                .unwrap_or(0.0)
        };
        // 没写多长的，是一个点。
        let one = |n: &str| Some(long(n)).filter(|v| *v > 0.0).unwrap_or(1.0);
        let gap = one("distance");
        let mut list = String::new();
        for i in ["1", "2"] {
            let many = d.num(&format!("dots{i}")).unwrap_or(0.0).clamp(0.0, 8.0) as usize;
            let v = one(&format!("dots{i}-length"));
            let ds = format!(
                "<ds d=\"{}\" sp=\"{}\"/>",
                (v * 100_000.0).round(),
                (gap * 100_000.0).round()
            );
            list += &ds.repeat(many);
        }
        o.push_str(&if list.is_empty() {
            "<prstDash val=\"dash\"/>".to_owned()
        } else {
            format!("<custDash>{list}</custDash>")
        });
    }
    o.push_str(if p.at("stroke-linejoin") == Some("miter") {
        "<miter/>"
    } else {
        "<round/>"
    });
    for (side, tag) in [("marker-start", "headEnd"), ("marker-end", "tailEnd")] {
        if let Some(n) = p.at(side).filter(|n| !n.is_empty()) {
            let n = n.to_lowercase();
            let has = |w: &str| n.contains(w);
            let kind = if has("circle") || has("oval") {
                "oval"
            } else if has("diamond") || has("square") {
                "diamond"
            } else if has("concave") || has("stealth") {
                "stealth"
            } else if has("open") || has("line_20_arrow") {
                "arrow"
            } else {
                "triangle"
            };
            let k = p.len(&format!("{side}-width")).unwrap_or(0.0) / width.max(0.75);
            let size = if k > 4.2 {
                "lg"
            } else if k < 2.5 && k > 0.0 {
                "sm"
            } else {
                "med"
            };
            let _ = write!(o, "<{tag} type=\"{kind}\" w=\"{size}\" len=\"{size}\"/>");
        }
    }
    o.push_str("</ln>");
    o
}

/// `#808080 0.18cm 0.18cm`：颜色和往右下错开多少。
pub fn cast(s: &str) -> Option<(String, f64, f64)> {
    let mut v = s.split_whitespace();
    let c = ink(v.next()?)?;
    Some((c, length(v.next()?)?, length(v.next()?)?))
}

fn said(e: &El) -> String {
    let own = ["desc", "title"].iter().find_map(|n| {
        let s = e.kid(n)?.words();
        Some(s.trim().to_owned()).filter(|s| !s.is_empty())
    });
    own.map_or(String::new(), |s| {
        format!("<cNvPr descr=\"{}\"/>", escape(&s))
    })
}

/// 图片没写分辨率的，LibreOffice 按写文件那台电脑的屏幕算大小：屏幕放大到 150% 的，
/// 图只有三分之二大。剩下的部分和框一样形状的那个倍数，就是当时的。
pub fn scale_said(cut: &[f64], (w, h): (f64, f64), frame: (f64, f64)) -> f64 {
    let ratio = frame.0 / frame.1.max(0.01);
    let k = (cut[1] + cut[3] - ratio * (cut[0] + cut[2])) / (w - ratio * h);
    let near = |k: f64, to: f64| (k / to - 1.0).abs() < 0.02;
    [1.25, 1.5, 1.75, 2.0, 2.5, 3.0]
        .into_iter()
        .map(|z| 1.0 / z)
        .find(|z| near(k, *z))
        .unwrap_or(1.0)
}

/// 影子、发光、柔化的边缘。
fn shadow(p: &Props) -> String {
    let hue = |n: &str| p.at(n).and_then(ink).unwrap_or_else(|| "808080".into());
    let part = |n: &str| p.at(n).and_then(percent);
    let drop = |c: &str, a: f64, blur: f64, (x, y): (f64, f64)| {
        format!(
            "<outerShdw blurRad=\"{}\" dist=\"{}\" dir=\"{}\"><srgbClr val=\"{c}\"><alpha val=\"{}\"/></srgbClr></outerShdw>",
            emu(blur),
            emu(x.hypot(y)),
            (y.atan2(x).to_degrees().rem_euclid(360.0) * 60000.0).round(),
            (a * 100_000.0).round()
        )
    };
    let long = |n: &str| p.len(n).unwrap_or(0.0);
    let mut out = String::new();
    if let Some((c, x, y)) = p.at("shadow").and_then(cast) {
        out = drop(&c, 1.0, 0.0, (x, y));
    } else if p.at("shadow") == Some("visible") {
        out = drop(
            &hue("shadow-color"),
            part("shadow-opacity").unwrap_or(1.0),
            long("shadow-blur"),
            (long("shadow-offset-x"), long("shadow-offset-y")),
        );
    }
    let glow = long("glow-radius");
    if glow > 0.0 {
        out.push_str(&format!(
            "<glow rad=\"{}\"><srgbClr val=\"{}\"><alpha val=\"{}\"/></srgbClr></glow>",
            emu(glow),
            hue("glow-color"),
            ((1.0 - part("glow-transparency").unwrap_or(0.0)) * 100_000.0).round()
        ));
    }
    let soft = long("softedge-radius");
    if soft > 0.0 {
        out.push_str(&format!("<softEdge rad=\"{}\"/>", emu(soft)));
    }
    if out.is_empty() {
        return out;
    }
    format!("<effectLst>{out}</effectLst>")
}

/// 自选图形的立体样式。
fn extrusion(g: &El, p: &Props, size: (f64, f64)) -> String {
    if g.at("extrusion") != Some("true") {
        return String::new();
    }
    let usual = Extrusion::default();
    let list = |n: &str| -> Vec<&str> {
        let s = g.at(n).unwrap_or("").trim_matches(['(', ')']);
        s.split_whitespace().collect()
    };
    let pair = |n: &str, d: (f64, f64)| match list(n)[..] {
        [a, b, ..] => (number(a).unwrap_or(d.0), number(b).unwrap_or(d.1)),
        _ => d,
    };
    let skew = pair("extrusion-skew", (50.0, usual.skew.1));
    let eye = list("extrusion-viewpoint");
    let at = |i: usize| {
        let v = eye.get(i).and_then(|v| length(v));
        v.map_or(usual.eye[i], |v| v * EMU)
    };
    Extrusion {
        depth: list("extrusion-depth")
            .first()
            .and_then(|v| length(v))
            .map_or(usual.depth, |v| v * EMU),
        turn: pair("extrusion-rotation-angle", usual.turn),
        parallel: g.at("projection") != Some("perspective"),
        skew: (skew.0 / 100.0, skew.1),
        eye: [at(0), at(1), at(2)],
        origin: pair("extrusion-origin", usual.origin),
        color: p
            .at("secondary-fill-color")
            .filter(|_| g.at("extrusion-color") == Some("true"))
            .and_then(ink),
        lights: {
            let l = usual.lights;
            let level = |n: &str, d: f64| {
                let v = g.at(n).and_then(|v| number(v.trim_end_matches('%')));
                v.map_or(d, |v| v / 100.0)
            };
            let hard = |n: &str, d: bool| g.at(n).map_or(d, |v| v == "true");
            let way = |n: &str, d: [f64; 3]| match list(n)[..] {
                [a, b, c, ..] => {
                    [(a, d[0]), (b, d[1]), (c, d[2])].map(|(v, d)| number(v).map_or(d, |v| v * 1e4))
                }
                _ => d,
            };
            Lights {
                around: level("extrusion-brightness", l.around),
                key: (
                    way("extrusion-first-light-direction", l.key.0),
                    level("extrusion-first-light-level", l.key.1),
                    hard("extrusion-first-light-harsh", l.key.2),
                ),
                fill: (
                    way("extrusion-second-light-direction", l.fill.0),
                    level("extrusion-second-light-level", l.fill.1),
                    hard("extrusion-second-light-harsh", l.fill.2),
                ),
                shine: level("extrusion-specularity", 0.0) > 0.05,
                metal: hard("extrusion-metal", false),
            }
        },
    }
    .xml((size.0 * EMU, size.1 * EMU))
}

/// 图片原来有多大（点），按里面写的分辨率。
pub fn natural(b: &[u8]) -> Option<(f64, f64)> {
    let (w, h) = super::super::draw::measure(b)?;
    let be = |i: usize, n: usize| {
        b.get(i..i + n)
            .map(|v| v.iter().fold(0u32, |a, b| a << 8 | u32::from(*b)))
    };
    let mut dpi = (96.0, 96.0);
    if b.starts_with(b"\x89PNG") {
        if let Some(i) = b[..b.len().min(4096)].windows(4).position(|w| w == b"pHYs")
            && b.get(i + 12) == Some(&1)
        {
            let k = |i: usize| f64::from(be(i, 4).unwrap_or(0)) * 0.0254;
            dpi = (k(i + 4), k(i + 8));
        }
    } else if b.get(6..11) == Some(b"JFIF\0") {
        let k = |i: usize| f64::from(be(i, 2).unwrap_or(0));
        match b.get(13) {
            Some(1) => dpi = (k(14), k(16)),
            Some(2) => dpi = (k(14) * 2.54, k(16) * 2.54),
            _ => {}
        }
    }
    if dpi.0 < 10.0 || dpi.1 < 10.0 {
        dpi = (96.0, 96.0);
    }
    Some((w * 72.0 / dpi.0, h * 72.0 / dpi.1))
}
