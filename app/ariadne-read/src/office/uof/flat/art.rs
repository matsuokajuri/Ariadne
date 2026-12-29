//! 图形：文字里的锚点、页面上的位置，和图形本身。

use std::fmt::Write;

use super::super::super::xml::{El, escape};
use super::super::{Fill, attr, fill, ink};
use super::Flat;

/// 图形放在哪里，单位是点。
#[derive(Clone, Copy, Default)]
pub struct Spot {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// 图形的英文名（去掉空格、连字符，小写）→ Office 的预设形状。
const SHAPES: &[(&str, &str)] = &[
    ("rectangle", "rect"),
    ("textbox", "rect"),
    ("frame", "rect"),
    ("parallelogram", "parallelogram"),
    ("trapezoid", "flowChartManualOperation"),
    ("diamond", "diamond"),
    ("roundedrectangle", "roundRect"),
    ("octagon", "octagon"),
    ("isoscelestriangle", "triangle"),
    ("righttriangle", "rtTriangle"),
    ("oval", "ellipse"),
    ("ellipse", "ellipse"),
    ("hexagon", "hexagon"),
    ("cross", "plus"),
    ("regularpentagon", "pentagon"),
    ("can", "can"),
    ("cube", "cube"),
    ("bevel", "bevel"),
    ("foldedcorner", "foldedCorner"),
    ("smileyface", "smileyFace"),
    ("donut", "donut"),
    ("nosymbol", "noSmoking"),
    ("blockarc", "blockArc"),
    ("heart", "heart"),
    ("lightning", "lightningBolt"),
    ("lightningbolt", "lightningBolt"),
    ("sun", "sun"),
    ("moon", "moon"),
    ("arc", "arc"),
    ("doublebracket", "bracketPair"),
    ("doublebrace", "bracePair"),
    ("plaque", "plaque"),
    ("leftbracket", "leftBracket"),
    ("rightbracket", "rightBracket"),
    ("leftbrace", "leftBrace"),
    ("rightbrace", "rightBrace"),
    ("rightarrow", "rightArrow"),
    ("leftarrow", "leftArrow"),
    ("uparrow", "upArrow"),
    ("downarrow", "downArrow"),
    ("leftrightarrow", "leftRightArrow"),
    ("updownarrow", "upDownArrow"),
    ("quadarrow", "quadArrow"),
    ("leftrightuparrow", "leftRightUpArrow"),
    ("bentarrow", "bentArrow"),
    ("uturnarrow", "uturnArrow"),
    ("leftuparrow", "leftUpArrow"),
    ("bentuparrow", "bentUpArrow"),
    ("curvedrightarrow", "curvedRightArrow"),
    ("curvedleftarrow", "curvedLeftArrow"),
    ("curveduparrow", "curvedUpArrow"),
    ("curveddownarrow", "curvedDownArrow"),
    ("stripedrightarrow", "stripedRightArrow"),
    ("notchedrightarrow", "notchedRightArrow"),
    ("pentagonarrow", "homePlate"),
    ("chevronarrow", "chevron"),
    ("chevron", "chevron"),
    ("rightarrowcallout", "rightArrowCallout"),
    ("leftarrowcallout", "leftArrowCallout"),
    ("uparrowcallout", "upArrowCallout"),
    ("downarrowcallout", "downArrowCallout"),
    ("leftrightarrowcallout", "leftRightArrowCallout"),
    ("updownarrowcallout", "upDownArrowCallout"),
    ("quadarrowcallout", "quadArrowCallout"),
    ("circulararrow", "circularArrow"),
    ("process", "flowChartProcess"),
    ("alternateprocess", "flowChartAlternateProcess"),
    ("decision", "flowChartDecision"),
    ("data", "flowChartInputOutput"),
    ("predefinedprocess", "flowChartPredefinedProcess"),
    ("internalstorage", "flowChartInternalStorage"),
    ("document", "flowChartDocument"),
    ("multidocument", "flowChartMultidocument"),
    ("terminator", "flowChartTerminator"),
    ("preparation", "flowChartPreparation"),
    ("manualinput", "flowChartManualInput"),
    ("manualoperation", "flowChartManualOperation"),
    ("connector", "flowChartConnector"),
    ("offpageconnector", "flowChartOffpageConnector"),
    ("card", "flowChartPunchedCard"),
    ("punchedtape", "flowChartPunchedTape"),
    ("summingjunction", "flowChartSummingJunction"),
    ("or", "flowChartOr"),
    ("collate", "flowChartCollate"),
    ("sort", "flowChartSort"),
    ("extract", "flowChartExtract"),
    ("merge", "flowChartMerge"),
    ("storeddata", "flowChartOnlineStorage"),
    ("delay", "flowChartDelay"),
    ("sequentialaccessstorage", "flowChartMagneticTape"),
    ("magneticdisk", "flowChartMagneticDisk"),
    ("directaccessstorage", "flowChartMagneticDrum"),
    ("display", "flowChartDisplay"),
    ("explosion1", "irregularSeal1"),
    ("explosion2", "irregularSeal2"),
    ("4pointstar", "star4"),
    ("5pointstar", "star5"),
    ("8pointstar", "star8"),
    ("16pointstar", "star16"),
    ("24pointstar", "star24"),
    ("32pointstar", "star32"),
    ("upribbon", "ribbon2"),
    ("downribbon", "ribbon"),
    ("curvedupribbon", "ellipseRibbon2"),
    ("curveddownribbon", "ellipseRibbon"),
    ("verticalscroll", "verticalScroll"),
    ("horizontalscroll", "horizontalScroll"),
    ("wave", "wave"),
    ("doublewave", "doubleWave"),
    ("rectangularcallout", "wedgeRectCallout"),
    ("roundedrectangularcallout", "wedgeRoundRectCallout"),
    ("ovalcallout", "wedgeEllipseCallout"),
    ("cloudcallout", "cloudCallout"),
];

/// 是不是能显示的图片。
pub fn is_picture(kind: &str) -> bool {
    let kind = kind.trim_start_matches("image/").to_lowercase();
    let known = [
        "png", "jpg", "jpeg", "bmp", "gif", "svg", "tif", "tiff", "wmf", "emf", "pict", "",
    ];
    known.contains(&kind.as_str())
}

/// 预定义图形是哪一种，认不出来的没有。
pub fn preset(made: &El) -> Option<&'static str> {
    let words = |n: &str| made.kid(n).map(|c| c.words()).unwrap_or_default();
    let name = plain_name(&words("名称"));
    let known = SHAPES.iter().find(|k| k.0 == name).map(|k| k.1);
    known.or(match words("类别").trim() {
        "11" | "22" | "23" => Some("rect"),
        "19" => Some("ellipse"),
        _ => None,
    })
}

fn plain_name(s: &str) -> String {
    s.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

impl<'a> Flat<'a, '_> {
    /// 文字里的一处图形。
    pub fn anchored(&mut self, e: &'a El) -> String {
        let u = self.u;
        let p = e.kid("锚点属性");
        let get = |n: &str| p.and_then(|p| u.inside(p, n)).filter(|v| *v > 0.0);
        let mut spot = Spot {
            w: get("宽度").unwrap_or(0.0),
            h: get("高度").unwrap_or(0.0),
            ..Spot::default()
        };
        let mut look = String::new();
        let inline = e.at("类型") == Some("inline");
        let way = p.and_then(|p| p.kid("位置"));
        for (axis, one, far) in [
            ("水平", "horizontal", &mut spot.x),
            ("垂直", "vertical", &mut spot.y),
        ] {
            let Some(k) = way.and_then(|w| w.kid(axis)).filter(|_| !inline) else {
                continue;
            };
            let from = match k.at("相对于").unwrap_or("") {
                "margin" => "page-content",
                "column" => "paragraph",
                f @ ("page" | "paragraph" | "char" | "line") => f,
                _ => "paragraph",
            };
            attr(&mut look, &format!("style:{one}-rel"), from);
            if let Some(v) = k.kid("绝对").and_then(|v| u.at(v, "值")) {
                *far = v;
                let start = if one == "vertical" {
                    "from-top"
                } else {
                    "from-left"
                };
                attr(&mut look, &format!("style:{one}-pos"), start);
            } else if let Some(r) = k.kid("相对") {
                let at = r.at("参考点").or_else(|| r.at("值")).unwrap_or("");
                let at = match at {
                    "center" if one == "vertical" => "middle",
                    a @ ("left" | "center" | "right" | "top" | "bottom" | "inside" | "outside") => {
                        a
                    }
                    _ => continue,
                };
                attr(&mut look, &format!("style:{one}-pos"), at);
            }
        }
        if let Some(r) = p.and_then(|p| p.kid("绕排")).filter(|_| !inline) {
            let side = match r.at("环绕文字").unwrap_or("") {
                s @ ("left" | "right") => s,
                "largest" => "dynamic",
                _ => "parallel",
            };
            let how = match r.at("绕排方式").unwrap_or("") {
                "behindtext" => {
                    attr(&mut look, "style:run-through", "background");
                    "run-through"
                }
                "infrontoftext" | "through" => {
                    attr(&mut look, "style:run-through", "foreground");
                    "run-through"
                }
                "square" | "tight" => side,
                "top-bottom" => "none",
                _ => "run-through",
            };
            attr(&mut look, "style:wrap", how);
        }
        if let Some(m) = p.and_then(|p| p.kid("边距")) {
            for (k, side) in [
                ("上", "top"),
                ("下", "bottom"),
                ("左", "left"),
                ("右", "right"),
            ] {
                if let Some(v) = u.at(m, k).filter(|v| (0.0..500.0).contains(v)) {
                    attr(&mut look, &format!("fo:margin-{side}"), &format!("{v}pt"));
                }
            }
        }
        let anchor = if inline { "as-char" } else { "char" };
        let ids: Vec<&'a str> = e
            .all("图形")
            .filter_map(|g| g.at("图形引用"))
            .chain(e.at("图形引用"))
            .collect();
        let mut out = String::new();
        for id in ids {
            let more = format!(" text:anchor-type=\"{anchor}\"");
            out.push_str(&self.shape(id, spot, &look, &more, 0));
        }
        out
    }

    /// 一个图形。`look` 是位置和绕排这些样子，`more` 是写在元素上的属性。
    pub fn shape(
        &mut self,
        id: &'a str,
        spot: Spot,
        look: &str,
        more: &str,
        deep: usize,
    ) -> String {
        let u = self.u;
        if deep > 20 {
            return String::new();
        }
        let Some(g) = u.shapes.get(id).copied() else {
            return self.picture(id, spot, look, more);
        };
        let made = g.kid("预定义图形");
        let looks = made.and_then(|m| m.kid("属性")).or_else(|| g.kid("属性"));
        let own = |n: &str| looks.and_then(|p| u.inside(p, n)).filter(|v| *v > 0.0);
        let mut spot = spot;
        if spot.w <= 0.0 {
            spot.w = own("宽度").unwrap_or(0.0);
        }
        if spot.h <= 0.0 {
            spot.h = own("高度").unwrap_or(0.0);
        }
        if let Some(list) = g.at("组合列表").filter(|l| !l.trim().is_empty()) {
            return self.group(list, spot, look, more, deep);
        }
        if let Some(o) = g.at("其他对象").filter(|o| !o.is_empty()) {
            return self.picture(o, spot, look, more);
        }
        let Some(made) = made else {
            self.missed += 1;
            return String::new();
        };
        let class = made.kid("类别").map(|c| c.words()).unwrap_or_default();
        let class = class.trim();
        let name = made.kid("名称").map(|c| c.words()).unwrap_or_default();
        let name = plain_name(&name);
        let path = made
            .kid("关键点坐标")
            .and_then(|k| k.at("路径"))
            .unwrap_or("");
        let straight = matches!(class, "61" | "62") || matches!(&*name, "line" | "arrow");
        let path = path_of(path).filter(|_| !straight);
        let mut style = String::from(look);
        self.paint(looks, straight, &mut style);
        if let Some(t) = g.kid("文本内容") {
            for (k, side) in [
                ("左", "left"),
                ("右", "right"),
                ("上", "top"),
                ("下", "bottom"),
            ] {
                let v = u.at(t, &format!("{k}边距"));
                if let Some(v) = v.filter(|v| (0.0..500.0).contains(v)) {
                    attr(&mut style, &format!("fo:padding-{side}"), &format!("{v}pt"));
                }
            }
            match t.at("垂直对齐").unwrap_or("") {
                "middle" | "center" => {
                    attr(&mut style, "draw:textarea-vertical-align", "middle");
                }
                v @ ("bottom" | "top") => attr(&mut style, "draw:textarea-vertical-align", v),
                _ => {}
            }
            if t.at("文字排列方向").is_some_and(|w| w.starts_with("vert")) {
                attr(&mut style, "style:writing-mode", "tb-rl");
            }
            if t.at("自动换行") == Some("false") {
                attr(&mut style, "fo:wrap-option", "no-wrap");
            }
            if t.at("大小适应文字") == Some("true") {
                attr(&mut style, "draw:auto-grow-height", "true");
            }
        }
        let style = self.graphic(&style);
        let mut s = String::new();
        let head = |tag: &str, s: &mut String| {
            let _ = write!(s, "<draw:{tag} draw:style-name=\"{style}\"{more}");
            if let Some(z) = g.num("层次") {
                attr(s, "draw:z-index", &z.to_string());
            }
        };
        let flip = made.kid("翻转").or_else(|| g.kid("翻转")).map(|f| {
            let way = f.at("方向").map_or_else(|| f.words(), str::to_owned);
            (
                way.contains('x') || way.contains("hori"),
                way.contains('y') || way.contains("vert"),
            )
        });
        let flip = flip.unwrap_or_default();
        if straight {
            head("line", &mut s);
            let (mut a, mut b) = ((spot.x, spot.y), (spot.x + spot.w, spot.y + spot.h));
            if flip.0 {
                std::mem::swap(&mut a.0, &mut b.0);
            }
            if flip.1 {
                std::mem::swap(&mut a.1, &mut b.1);
            }
            for (n, v) in [("x1", a.0), ("y1", a.1), ("x2", b.0), ("y2", b.1)] {
                let _ = write!(s, " svg:{n}=\"{v}pt\"");
            }
            s.push_str("/>");
            return s;
        }
        let turn = looks
            .and_then(|p| p.kid("旋转角度"))
            .and_then(|r| r.words().trim().parse::<f64>().ok())
            .filter(|r| r.rem_euclid(360.0) != 0.0);
        let at = place(spot, turn);
        let words = g
            .kid("文本内容")
            .map(|t| self.inside(t))
            .unwrap_or_default();
        if let Some((d, view)) = path {
            head("path", &mut s);
            let _ = write!(
                s,
                "{at} svg:viewBox=\"{} {} {} {}\" svg:d=\"{}\">{words}</draw:path>",
                view.0,
                view.1,
                view.2,
                view.3,
                escape(&d)
            );
            return s;
        }
        let known = preset(made);
        self.plain |= known.is_none();
        head("custom-shape", &mut s);
        let _ = write!(
            s,
            "{at}>{words}<draw:enhanced-geometry draw:type=\"ooxml-{}\"",
            known.unwrap_or("rect")
        );
        for (yes, n) in [(flip.0, "horizontal"), (flip.1, "vertical")] {
            if yes {
                attr(&mut s, &format!("draw:mirror-{n}"), "true");
            }
        }
        s.push_str("/></draw:custom-shape>");
        s
    }

    /// 图形里的文字。
    fn inside(&mut self, t: &'a El) -> String {
        let kept = (self.page.take(), self.link.take(), self.turn.take());
        let mut words = String::new();
        self.blocks(&t.kids, &mut words);
        (self.page, self.link, self.turn) = kept;
        words
    }

    /// 几个图形合成的一组：各自的位置按这一组的框缩放。
    fn group(&mut self, list: &'a str, spot: Spot, look: &str, more: &str, deep: usize) -> String {
        let u = self.u;
        let mut kids: Vec<(&'a str, Spot)> = Vec::new();
        for id in list.split([',', ' ', ';']).filter(|i| !i.is_empty()) {
            let Some(g) = u.shapes.get(id) else { continue };
            let looks = g.down("预定义图形/属性").or_else(|| g.kid("属性"));
            let own = |n: &str| looks.and_then(|p| u.inside(p, n)).unwrap_or(0.0);
            let at = g.kid("组合位置");
            let get = |n: &str| at.and_then(|a| u.at(a, n)).unwrap_or(0.0);
            kids.push((
                id,
                Spot {
                    x: get("x坐标"),
                    y: get("y坐标"),
                    w: own("宽度"),
                    h: own("高度"),
                },
            ));
        }
        let low = |f: fn(&Spot) -> f64| kids.iter().map(|k| f(&k.1)).fold(f64::MAX, f64::min);
        let top = |f: fn(&Spot) -> f64| kids.iter().map(|k| f(&k.1)).fold(f64::MIN, f64::max);
        let (x0, y0) = (low(|s| s.x), low(|s| s.y));
        let (w, h) = (top(|s| s.x + s.w) - x0, top(|s| s.y + s.h) - y0);
        let fit = |own: f64, all: f64| {
            if own > 0.0 && all > 0.0 {
                own / all
            } else {
                1.0
            }
        };
        let (kx, ky) = (fit(spot.w, w), fit(spot.h, h));
        let style = self.graphic(look);
        let mut s = format!("<draw:g draw:style-name=\"{style}\"{more}>");
        for (id, k) in kids {
            let k = Spot {
                x: spot.x + (k.x - x0) * kx,
                y: spot.y + (k.y - y0) * ky,
                w: k.w * kx,
                h: k.h * ky,
            };
            s.push_str(&self.shape(id, k, "", "", deep + 1));
        }
        s.push_str("</draw:g>");
        s
    }

    /// 图片这些外来的东西。
    fn picture(&mut self, id: &str, spot: Spot, look: &str, more: &str) -> String {
        let t = self.u.things.get(id).copied();
        let kind = t.and_then(|t| t.at("公共类型").or_else(|| t.at("私有类型")));
        let data = t.and_then(|t| t.kid("数据"));
        let Some(data) = data.filter(|_| is_picture(kind.unwrap_or(""))) else {
            self.missed += 1;
            return String::new();
        };
        let mut spot = spot;
        if spot.w <= 0.0 || spot.h <= 0.0 {
            // 没写多大的，照图片自己的大小。
            let size = self
                .u
                .thing(id)
                .and_then(|(b, _)| crate::office::draw::measure(&b));
            if let Some((w, h)) = size {
                (spot.w, spot.h) = (w * 0.75, h * 0.75);
            }
        }
        let style = self.graphic(look);
        format!(
            "<draw:frame draw:style-name=\"{style}\"{more}{}><draw:image><office:binary-data>{}</office:binary-data></draw:image></draw:frame>",
            place(spot, None),
            escape(&data.words())
        )
    }

    fn graphic(&mut self, look: &str) -> String {
        let key = format!("g{look}");
        if let Some(n) = self.known.get(&key) {
            return n.clone();
        }
        let n = self.next("g");
        let _ = write!(
            self.auto,
            "<style:style style:family=\"graphic\" style:name=\"{n}\"><style:graphic-properties{look}/></style:style>"
        );
        self.known.insert(key, n.clone());
        n
    }

    /// 填充和边线。
    fn paint(&mut self, p: Option<&'a El>, line: bool, o: &mut String) {
        let get = |n: &str| p.and_then(|p| p.kid(n));
        let words = |n: &str| get(n).map(|k| k.words().trim().to_owned());
        if !line {
            self.fill(get("填充"), o);
        }
        if let Some(v) = words("透明度").and_then(|v| v.trim_end_matches('%').parse::<f64>().ok())
        {
            let v = format!("{}%", 100.0 - v.clamp(0.0, 100.0));
            attr(o, "draw:opacity", &v);
            attr(o, "svg:stroke-opacity", &v);
        }
        let wide = p.and_then(|p| self.u.inside(p, "线粗细"));
        let raw = words("线粗细")
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.0);
        // 线宽在演示和表格里也常写成点。
        let wide = wide.map(|w| if w > 40.0 { raw } else { w });
        let kind = words("线型");
        let kind = kind
            .as_deref()
            .or_else(|| get("线型").and_then(|k| k.at("类型")))
            .unwrap_or("single");
        let c = words("线颜色").as_deref().and_then(ink);
        // 只有写了线的才画线。
        let shown = kind != "none" && (c.is_some() || get("线型").is_some() || wide.is_some());
        if !shown && !line {
            attr(o, "draw:stroke", "none");
            return;
        }
        let dash = kind.contains("dash") || kind.contains("dot");
        if dash {
            let n = format!("D-{}", kind.replace(' ', "-"));
            attr(o, "draw:stroke", "dash");
            attr(o, "draw:stroke-dash", &n);
            if self.known.insert(n.clone(), n.clone()).is_none() {
                let (one, two) = if kind.contains("dot-dot") {
                    (1, 2)
                } else if kind.contains("dash") && kind.contains("dot") {
                    (1, 1)
                } else {
                    (1, 0)
                };
                let long = if kind.contains("long") { 8 } else { 4 };
                let long = if kind.contains("dash") {
                    long * 100
                } else {
                    100
                };
                let _ = write!(
                    self.named,
                    "<draw:stroke-dash draw:name=\"{}\" draw:style=\"rect\" draw:dots1=\"{one}\" draw:dots1-length=\"{long}%\" draw:dots2=\"{two}\" draw:dots2-length=\"100%\" draw:distance=\"300%\"/>",
                    escape(&n)
                );
            }
        } else {
            attr(o, "draw:stroke", "solid");
        }
        attr(
            o,
            "svg:stroke-color",
            &format!("#{}", c.unwrap_or_else(|| "000000".into())),
        );
        attr(
            o,
            "svg:stroke-width",
            &format!("{}pt", wide.unwrap_or(0.75).max(0.1)),
        );
        for (k, side) in [("前端箭头", "start"), ("后端箭头", "end")] {
            let Some(a) = get(k) else { continue };
            let inner = |n: &str| {
                let v = a.at(n).map(str::to_owned);
                v.or_else(|| a.kid(n).map(|k| k.words().trim().to_owned()))
            };
            let kind = inner("式样").unwrap_or_else(|| "normal".into());
            if kind == "none" {
                continue;
            }
            attr(o, &format!("draw:marker-{side}"), &kind);
            let size: f64 = inner("大小").and_then(|s| s.parse().ok()).unwrap_or(5.0);
            // 一到九：窄、中、宽三档，各有短、中、长。
            let k = [2.0, 3.0, 5.0][((size - 1.0) / 3.0).clamp(0.0, 2.0) as usize];
            let v = k * wide.unwrap_or(0.75).max(0.75);
            attr(o, &format!("draw:marker-{side}-width"), &format!("{v}pt"));
        }
    }

    /// 图形、页面背景的填充。
    pub fn fill(&mut self, e: Option<&'a El>, o: &mut String) {
        match e.and_then(fill) {
            None => attr(o, "draw:fill", "none"),
            Some(Fill::Plain(c)) => {
                attr(o, "draw:fill", "solid");
                attr(o, "draw:fill-color", &format!("#{c}"));
            }
            Some(Fill::Pattern(front, back)) => {
                self.mixed = true;
                attr(o, "draw:fill", "solid");
                attr(o, "draw:fill-color", &format!("#{}", back.unwrap_or(front)));
            }
            Some(Fill::Ramp(r)) => {
                let n = self.next("ramp");
                let c = |k: &str| r.at(k).and_then(ink).unwrap_or_else(|| "FFFFFF".into());
                let percent = |k: &str, d: f64| r.num(k).unwrap_or(d).clamp(0.0, 100.0);
                let kind = match r.at("种子类型").unwrap_or("linear") {
                    "radar" | "radial" => "radial",
                    "oval" => "ellipsoid",
                    "square" => "square",
                    "rectangle" => "rectangular",
                    "axial" => "axial",
                    _ => "linear",
                };
                let _ = write!(
                    self.named,
                    "<draw:gradient draw:name=\"{n}\" draw:style=\"{kind}\" draw:start-color=\"#{}\" draw:end-color=\"#{}\" draw:start-intensity=\"{}%\" draw:end-intensity=\"{}%\" draw:angle=\"{}deg\" draw:border=\"{}%\" draw:cx=\"{}%\" draw:cy=\"{}%\"/>",
                    c("起始色"),
                    c("终止色"),
                    percent("起始浓度", 100.0),
                    percent("终止浓度", 100.0),
                    r.num("渐变方向").unwrap_or(0.0).rem_euclid(360.0),
                    percent("边界", 0.0),
                    percent("种子X位置", 50.0),
                    percent("种子Y位置", 50.0)
                );
                attr(o, "draw:fill", "gradient");
                attr(o, "draw:fill-gradient-name", &n);
            }
            Some(Fill::Picture(p)) => {
                let id = p.at("图形引用").unwrap_or("");
                let id = self
                    .u
                    .shapes
                    .get(id)
                    .and_then(|g| g.at("其他对象"))
                    .unwrap_or(id);
                let Some(data) = self.u.things.get(id).and_then(|t| t.kid("数据")) else {
                    attr(o, "draw:fill", "none");
                    self.missed += 1;
                    return;
                };
                let n = self.next("image");
                let _ = write!(
                    self.named,
                    "<draw:fill-image draw:name=\"{n}\"><office:binary-data>{}</office:binary-data></draw:fill-image>",
                    escape(&data.words())
                );
                attr(o, "draw:fill", "bitmap");
                attr(o, "draw:fill-image-name", &n);
                let how = match p.at("位置").unwrap_or("") {
                    "tile" => "repeat",
                    "center" => "no-repeat",
                    _ => "stretch",
                };
                attr(o, "style:repeat", how);
            }
        }
    }
}

/// 位置和大小；转过的，绕着中心转。
fn place(s: Spot, turn: Option<f64>) -> String {
    let Some(t) = turn else {
        return format!(
            " svg:x=\"{}pt\" svg:y=\"{}pt\" svg:width=\"{}pt\" svg:height=\"{}pt\"",
            s.x, s.y, s.w, s.h
        );
    };
    let a = t.to_radians();
    let (sin, cos) = a.sin_cos();
    let (hw, hh) = (s.w / 2.0, s.h / 2.0);
    format!(
        " svg:width=\"{}pt\" svg:height=\"{}pt\" draw:transform=\"rotate({}) translate({}pt {}pt)\"",
        s.w,
        s.h,
        -a,
        s.x + hw - (hw * cos - hh * sin),
        s.y + hh - (hw * sin + hh * cos)
    )
}

pub type View = (f64, f64, f64, f64);

/// 路径：SVG 的写法，或者只有一串点的；连同它占的范围。
pub fn path_of(s: &str) -> Option<(String, View)> {
    let s = s.trim();
    let first = s.chars().next()?;
    let d = if first.is_ascii_alphabetic() {
        s.to_owned()
    } else {
        let v: Vec<f64> = s
            .split(|c: char| c.is_whitespace() || matches!(c, ',' | ';'))
            .filter_map(|n| n.trim_matches(['{', '}', '(', ')']).parse().ok())
            .collect();
        let (points, _) = v.as_chunks::<2>();
        if points.len() < 2 {
            return None;
        }
        let list: Vec<String> = points
            .iter()
            .map(|p| format!("{} {}", p[0], p[1]))
            .collect();
        format!("M{}", list.join(" L"))
    };
    let b = {
        use specular_drawpage::kurbo::Shape;
        let p = specular_drawpage::kurbo::BezPath::from_svg(&d).ok()?;
        p.bounding_box()
    };
    let ok = b.is_finite() && (b.width() > 0.0 || b.height() > 0.0);
    ok.then(|| (d, (b.x0, b.y0, b.width().max(1.0), b.height().max(1.0))))
}
