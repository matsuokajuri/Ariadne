//! 2009 版和更早的：一份 XML。样子写在样式表里，一层套一层，用代号或者名字找。

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use super::super::xml::{El, Node, number, parse, truth};
use super::model::*;
use super::{App, Files, Missed, Tally, app, code, figures};

/// 一串样式，近的在前。
type Chain<'a> = Vec<&'a El>;

/// 一张样式表：它的上一张，和里面有名字的。
#[derive(Default)]
struct Sheet<'a> {
    parent: Option<&'a str>,
    named: HashMap<&'a str, &'a El>,
}

struct Nine<'a> {
    files: &'a Files,
    top: &'a El,
    ids: HashMap<&'a str, &'a El>,
    sheets: HashMap<&'a str, Sheet<'a>>,
    /// 样式的代号 → 在哪张样式表里。
    home: HashMap<*const Node, &'a str>,
    first: Option<&'a str>,
    pictures: RefCell<HashMap<String, Option<Bytes>>>,
    missed: RefCell<Missed>,
}

pub fn read(f: &Files) -> Option<Doc> {
    let root = parse(&f.nine()?)?;
    let mut n = Nine {
        files: f,
        top: &root,
        ids: HashMap::new(),
        sheets: HashMap::new(),
        home: HashMap::new(),
        first: None,
        pictures: RefCell::default(),
        missed: RefCell::default(),
    };
    n.index(&root, None);
    let body = match app(f)? {
        App::Keynote => n.show(&root)?,
        App::Numbers => n.sheets(&root)?,
        App::Pages => n.pages(&root)?,
    };
    let lacks = n.missed.borrow().told();
    Some(Doc { body, lacks })
}

/// 属性里的值：`<sf:number sfa:number="3"/>`、`<sf:string sfa:string="…"/>`。
fn num(e: &El) -> Option<f64> {
    let k = e.kids.first()?;
    k.num("number")
}

fn string(e: &El) -> Option<&str> {
    e.kid("string")?.at("string")
}

/// 写着“没有”的，和写了但是空的。
fn is_null(e: &El) -> bool {
    e.kids.first().is_none_or(|k| {
        k.is("null") || k.flag("is-null") == Some(true) || k.at("nil").is_some_and(truth)
    })
}

fn color(e: &El) -> Option<Ink> {
    let kind = e.at("type").unwrap_or("");
    let n = |k: &str| e.num(k);
    let a = n("a").unwrap_or(1.0);
    if let Some(w) = n("w").filter(|_| kind.contains("white") || n("r").is_none()) {
        return Some(Ink::new([w; 3], a));
    }
    if let (Some(c), Some(m), Some(y), Some(k)) = (n("c"), n("m"), n("y"), n("k")) {
        return Some(Ink::cmyk([c, m, y, k], a));
    }
    Some(Ink::new([n("r")?, n("g")?, n("b")?], a))
}

/// `x y` 或者 `w h`。
fn pair(e: &El, a: &str, b: &str) -> Option<(f64, f64)> {
    Some((e.num(a)?, e.num(b)?))
}

/// 大得没边的当作没写。
fn sane((a, b): (f64, f64)) -> Option<(f64, f64)> {
    (a.abs() < 1e6 && b.abs() < 1e6).then_some((a, b))
}

impl<'a> Nine<'a> {
    fn index(&mut self, e: &'a El, sheet: Option<&'a str>) {
        let mut sheet = sheet;
        if let Some(id) = e.at("ID") {
            self.ids.entry(id).or_insert(e);
        }
        if e.is("stylesheet") {
            let id = e.at("ID").unwrap_or("");
            let parent = e.kid("parent-ref").and_then(|p| p.at("IDREF"));
            self.sheets.entry(id).or_default().parent = parent;
            self.first.get_or_insert(id);
            sheet = Some(id);
        }
        if let Some(s) = sheet
            && e.kid("property-map").is_some()
        {
            self.home.insert(std::ptr::from_ref::<Node>(e), s);
            if let Some(n) = e.at("ident") {
                let all = &mut self.sheets.entry(s).or_default().named;
                all.entry(n).or_insert(e);
            }
        }
        for k in &e.kids {
            self.index(k, sheet);
        }
    }

    /// `…-ref` 指着的东西；自己就是的原样还回去。
    fn real(&self, e: &'a El) -> &'a El {
        e.at("IDREF")
            .and_then(|i| self.ids.get(i).copied())
            .unwrap_or(e)
    }

    /// `e` 的孩子里叫 `name` 或者 `name-ref` 的。
    fn kid(&self, e: &'a El, name: &str) -> Option<&'a El> {
        e.kids.iter().find_map(|k| {
            (k.is(name) || k.name.strip_suffix("-ref") == Some(name)).then(|| self.real(k))
        })
    }

    // ---- 样式 ----

    fn named(&self, mut sheet: &'a str, name: &str) -> Option<&'a El> {
        for _ in 0..30 {
            let s = self.sheets.get(sheet)?;
            if let Some(e) = s.named.get(name) {
                return Some(e);
            }
            sheet = s.parent?;
        }
        None
    }

    /// 样式和它的祖先们。
    fn chain(&self, e: &'a El) -> Chain<'a> {
        let mut out = Vec::new();
        let mut now = Some(self.real(e));
        while let Some(e) = now {
            if out.len() > 40 {
                break;
            }
            out.push(e);
            let home = self.home.get(&std::ptr::from_ref::<Node>(e)).copied();
            let by_id = e
                .kid("parent-ref")
                .and_then(|p| p.at("IDREF"))
                .and_then(|i| self.ids.get(i).copied());
            now = by_id.or_else(|| {
                let name = e.at("parent-ident")?;
                let home = home.or(self.first)?;
                // 和自己同名的，在上一张样式表里。
                let from = if e.at("ident") == Some(name) {
                    self.sheets.get(home)?.parent?
                } else {
                    home
                };
                self.named(from, name)
            });
            if now.is_some_and(|n| out.iter().any(|o| std::ptr::eq(&***o, &**n))) {
                break;
            }
        }
        out
    }

    /// 正文里写的样式：代号或者名字。
    fn styled(&self, name: Option<&str>) -> Chain<'a> {
        let Some(n) = name else { return Vec::new() };
        let e = self.ids.get(n).copied().or_else(|| {
            self.first
                .and_then(|s| self.named(s, n))
                .or_else(|| self.sheets.values().find_map(|s| s.named.get(n).copied()))
        });
        e.map(|e| self.chain(e)).unwrap_or_default()
    }

    /// `e` 下面的 `style`：里面写着样式或者指着样式。
    fn own_style(&self, e: &'a El) -> Chain<'a> {
        let s = e.kid("style").and_then(|s| s.kids.first());
        let s = s.or_else(|| e.kid("style-ref"));
        s.map(|s| self.chain(s)).unwrap_or_default()
    }

    fn prop(chain: &[&'a El], name: &str) -> Option<&'a El> {
        chain.iter().find_map(|e| e.kid("property-map")?.kid(name))
    }

    /// 属性里写着的那个东西，不是数字、不是空。
    fn value(&self, chain: &[&'a El], name: &str) -> Option<&'a El> {
        let p = Self::prop(chain, name)?;
        (!is_null(p)).then(|| self.real(&p.kids[0]))
    }

    fn number(chain: &[&'a El], name: &str) -> Option<f64> {
        Self::prop(chain, name).and_then(num)
    }

    fn yes(chain: &[&'a El], name: &str) -> Option<bool> {
        Self::prop(chain, name).map(|e| num(e).unwrap_or(0.0) != 0.0)
    }

    /// 有这个属性：写了空的就是没有这样东西。
    fn maybe<T>(
        &self,
        chain: &[&'a El],
        name: &str,
        read: impl Fn(&'a El) -> Option<T>,
    ) -> Option<Option<T>> {
        let p = Self::prop(chain, name)?;
        Some(if is_null(p) {
            None
        } else {
            read(self.real(&p.kids[0]))
        })
    }

    fn look(&self, c: &[&'a El]) -> Look {
        let small = |n: &str| Self::prop(c, n).map(|e| num(e).unwrap_or(0.0) as u8);
        let size = Self::number(c, "fontSize");
        Look {
            bold: Self::yes(c, "bold"),
            italic: Self::yes(c, "italic"),
            size,
            font: Self::prop(c, "fontName")
                .and_then(string)
                .map(str::to_owned),
            ink: self.value(c, "fontColor").and_then(color),
            back: self.maybe(c, "textBackground", color),
            under: small("underline").map(|v| v.min(3)),
            strike: small("strikethru").map(|v| v.min(2)),
            caps: small("capitalization").map(|v| v.min(3)),
            script: small("superscript").map(|v| v.min(2)),
            raise: Self::number(c, "baselineShift"),
            track: Self::number(c, "tracking"),
        }
    }

    fn form(&self, c: &[&'a El]) -> Form {
        let stops = Self::prop(c, "tabs").map(|t| {
            let t = t.kids.first().map(|k| self.real(k));
            t.iter()
                .flat_map(|t| t.all("tabstop"))
                .filter_map(|s| {
                    Some(Stop {
                        at: s.num("pos")?,
                        kind: match s.at("align").unwrap_or("left") {
                            "center" => 1,
                            "right" => 2,
                            "decimal" => 3,
                            _ => 0,
                        },
                        lead: s.at("leader").unwrap_or("").to_owned(),
                    })
                })
                .collect()
        });
        let way = Self::prop(c, "alignment").map(|e| match num(e).unwrap_or(4.0) as i32 {
            0 => Way::Left,
            1 => Way::Right,
            2 => Way::Center,
            3 => Way::Justify,
            _ => Way::Natural,
        });
        let zero = |n: &str| Self::prop(c, n).map(|e| num(e).unwrap_or(0.0));
        Form {
            way,
            left: zero("leftIndent"),
            right: zero("rightIndent"),
            first: zero("firstLineIndent"),
            before: zero("spaceBefore"),
            after: zero("spaceAfter"),
            lead: self.value(c, "lineSpacing").and_then(spacing),
            back: self.maybe(c, "paragraphFill", color),
            rule: self.maybe(c, "paragraphStroke", |e| self.stroke(e)),
            sides: zero("paragraphBorderType").map(|v| match v as i32 {
                1 => 1,
                2 => 2,
                3 => 3,
                4 => 15,
                _ => 0,
            }),
            stops,
            turn: Self::yes(c, "pageBreakBefore"),
            keep: Self::yes(c, "keepLinesTogether"),
            next: Self::yes(c, "keepWithNext"),
            rtl: zero("writingDirection").map(|v| v == 1.0),
        }
    }

    // ---- 颜色、线、影子 ----

    fn stroke(&self, e: &'a El) -> Option<Edge> {
        let p = self.kid(e, "pattern");
        let kind = p.and_then(|p| p.at("type")).unwrap_or("solid");
        if kind == "empty" {
            return None;
        }
        let wide = e.num("width").unwrap_or(1.0);
        let lengths: Vec<f64> = p
            .and_then(|p| p.kid("pattern"))
            .iter()
            .flat_map(|p| &p.kids)
            .filter_map(|k| k.num("val").or_else(|| k.num("f")))
            .collect();
        Some(Edge {
            wide,
            ink: self.kid(e, "color").and_then(color).unwrap_or(BLACK),
            dash: if kind != "pattern" {
                Dash::Solid
            } else if lengths.first().is_none_or(|v| *v > 1.5) {
                Dash::Dashes
            } else {
                Dash::Dots
            },
        })
        .filter(|e| e.wide > 0.0)
    }

    fn fill(&self, e: &'a El) -> Option<Fill> {
        let e = self.real(e);
        match &*e.name {
            "color" => color(e).map(Fill::Plain),
            "angle-gradient" | "transform-gradient" => {
                let dim = e.num("opacity").unwrap_or(1.0);
                let mut stops: Vec<(f64, Ink)> = self
                    .kid(e, "stops")
                    .iter()
                    .flat_map(|s| &s.kids)
                    .map(|s| self.real(s))
                    .filter_map(|s| {
                        let mut c = self.kid(s, "color").and_then(color)?;
                        c.a *= dim;
                        Some((s.num("fraction")?.clamp(0.0, 1.0), c))
                    })
                    .collect();
                stops.sort_by(|a, b| a.0.total_cmp(&b.0));
                if stops.len() < 2 {
                    return stops.first().map(|s| Fill::Plain(s.1));
                }
                // 弧度，往上是正的。
                let mut angle = -e.num("angle").unwrap_or(0.0).to_degrees();
                if let (Some(a), Some(b)) = (self.kid(e, "start"), self.kid(e, "end"))
                    && let (Some(a), Some(b)) = (pair(a, "x", "y"), pair(b, "x", "y"))
                {
                    angle = (b.1 - a.1).atan2(b.0 - a.0).to_degrees();
                }
                Some(Fill::Ramp {
                    round: e.at("type") == Some("radial"),
                    angle,
                    stops,
                })
            }
            "textured-fill" => {
                let data = self.kid(e, "image").and_then(|i| self.image(i));
                match data {
                    Some(data) => Some(Fill::Picture {
                        data,
                        spread: match e.at("technique").unwrap_or("") {
                            "tile" => Spread::Tile,
                            "natural" | "original-size" => Spread::Natural,
                            _ => Spread::Stretch,
                        },
                    }),
                    None => self.kid(e, "color").and_then(color).map(Fill::Plain),
                }
            }
            _ => None,
        }
    }

    fn shade(&self, e: &'a El) -> Option<Shade> {
        if e.flag("is-null") == Some(true) {
            return None;
        }
        let a = e.num("angle").unwrap_or(315.0).to_radians();
        let far = e.num("offset").unwrap_or(5.0);
        let mut ink = self.kid(e, "color").and_then(color).unwrap_or(BLACK);
        ink.a *= e.num("opacity").unwrap_or(1.0);
        Some(Shade {
            ink,
            x: a.cos() * far,
            y: -a.sin() * far,
            blur: e.num("radius").unwrap_or(1.0),
        })
        .filter(|s| s.ink.a > 0.0)
    }

    /// 图片元素里写着的那个文件，读出来。
    fn image(&self, e: &'a El) -> Option<Bytes> {
        let mut found = Vec::new();
        self.paths(e, &mut found, 0);
        for path in found {
            if let Some(b) = self.pictures.borrow().get(path) {
                if b.is_some() {
                    return b.clone();
                }
                continue;
            }
            let b = self.files.read(path).filter(|b| !b.is_empty());
            let b = b.map(Arc::new);
            self.pictures
                .borrow_mut()
                .insert(path.to_owned(), b.clone());
            if b.is_some() {
                return b;
            }
        }
        None
    }

    /// 里面提到的文件名，调过颜色的那份在前，缩小的那份在后。
    fn paths(&self, e: &'a El, out: &mut Vec<&'a str>, deep: usize) {
        if deep > 8 {
            return;
        }
        if e.is("data") {
            out.extend(e.at("path"));
            return;
        }
        const ORDER: [&str; 6] = [
            "filtered-image",
            "filtered",
            "leveled",
            "unfiltered",
            "binary",
            "data",
        ];
        let rank = |k: &El| {
            let n = k.name.strip_suffix("-ref").unwrap_or(&k.name);
            ORDER.iter().position(|o| *o == n)
        };
        let mut kids: Vec<(usize, &'a El)> =
            e.kids.iter().filter_map(|k| Some((rank(k)?, k))).collect();
        kids.sort_by_key(|k| k.0);
        for (_, k) in kids {
            self.paths(self.real(k), out, deep + 1);
        }
    }

    // ---- 文字 ----

    fn story(&self, storage: &'a El, base: &Look) -> Story {
        let mut w = Words {
            n: self,
            base: base.clone(),
            out: Vec::new(),
            tallies: HashMap::new(),
            turn: None,
            sections: Vec::new(),
        };
        w.body(storage);
        w.out
    }

    /// 样式自带的列表样式里第 `level` 级的记号。
    fn label(
        &self,
        list: &[&'a El],
        level: usize,
        again: bool,
        tally: &mut Tally,
        look: &Look,
    ) -> Option<Label> {
        let mut own = look.clone();
        let scale = |own: &mut Look, k: Option<f64>| {
            if let (Some(k), Some(s)) = (k, own.size) {
                own.size = Some(s * k.clamp(0.1, 10.0));
            }
        };
        let (label, at, mut words);
        if let Some(levels) = self.value(list, "listLevels") {
            let one = self.real(levels.kids.get(level)?);
            if one.at("type").unwrap_or("none") == "none" {
                return None;
            }
            at = one.num("label-pos").unwrap_or(0.0);
            words = one.num("text-pos").unwrap_or(at);
            label = self.kid(one, "text-label");
            scale(&mut own, one.num("scale"));
        } else {
            let list_of = |n: &str| self.value(list, n);
            let kind = self.real(list_of("listLabelTypes")?.kids.get(level)?);
            if kind.at("type").unwrap_or("none") == "none" {
                return None;
            }
            let nth = |n: &str| list_of(n)?.kids.get(level)?.num("number");
            at = nth("listLabelIndents").unwrap_or(0.0);
            words = at + nth("listTextIndents").unwrap_or(0.0);
            label = self.kid(kind, "text-label");
            let shape = list_of("listLabelGeometries").and_then(|g| g.kids.get(level));
            scale(&mut own, shape.and_then(|g| self.real(g).num("scale")));
        }
        if let Some(c) = self.value(list, "labelCharacterStyle1") {
            own.over(&self.look(&self.chain(c)));
        }
        let text = match label {
            Some(l) => {
                let f = l.at("format").unwrap_or("\u{2022}");
                let kind = match l.at("type").unwrap_or("bullet") {
                    "decimal" => "decimal",
                    "upper-roman" => "upperRoman",
                    "lower-roman" => "lowerRoman",
                    "upper-alpha" => "upperLetter",
                    "lower-alpha" => "lowerLetter",
                    _ => "",
                };
                if kind.is_empty() {
                    f.to_owned()
                } else {
                    let first = l.num("first").map(|v| v.max(1.0) as u32);
                    let fresh = again || tally.at.get(level).is_none_or(|a| a.0 == 0);
                    let from = fresh.then(|| first.unwrap_or(1));
                    let own = tally.next(level, from, kind).to_owned();
                    let up = tally.above(level);
                    f.replace("%P", &up).replace("%L", &own)
                }
            }
            // 图片做的记号，画一个圆点。
            None => "\u{2022}".to_owned(),
        };
        // 没说字从哪里开始的，紧跟着记号。
        if words <= at {
            let size = own.size.unwrap_or(12.0);
            words = at + size * (0.4 + 0.45 * text.chars().count() as f64);
        }
        Some(Label {
            text,
            look: own,
            at,
            words,
        })
    }

    // ---- 摆着的东西 ----

    fn spot(&self, e: &'a El) -> Option<Placed> {
        self.geometry(self.kid(e, "geometry")?)
    }

    fn geometry(&self, g: &'a El) -> Option<Placed> {
        let own = |n: &str| self.kid(g, n);
        let natural = own("naturalSize")
            .and_then(|s| pair(s, "w", "h"))
            .and_then(sane);
        let size = own("size")
            .and_then(|s| pair(s, "w", "h"))
            .and_then(sane)
            .or(natural)?;
        let at = own("position")
            .and_then(|s| pair(s, "x", "y"))
            .and_then(sane)
            .unwrap_or((0.0, 0.0));
        let flag = |n: &str| g.flag(n) == Some(true);
        Some(Placed {
            spot: Spot {
                x: at.0,
                y: at.1,
                w: size.0,
                h: size.1,
            },
            natural: natural.unwrap_or(size),
            // 逆时针是正的。
            turn: -g.num("angle").unwrap_or(0.0),
            flip: (flag("horizontalFlip"), flag("verticalFlip")),
        })
    }

    fn drawables(&self, list: &'a El, deep: usize) -> Vec<Frame> {
        if deep > 20 {
            return Vec::new();
        }
        list.kids
            .iter()
            .filter_map(|k| self.drawable(self.real(k), deep))
            .collect()
    }

    fn drawable(&self, e: &'a El, deep: usize) -> Option<Frame> {
        let style = self.own_style(e);
        let framed = |p: Placed, thing: Thing| {
            let mut f = Frame::new(p.spot, thing);
            f.turn = p.turn;
            f.flip = p.flip;
            f.link = e.at("href").filter(|h| !h.is_empty()).map(str::to_owned);
            f.clear = Self::number(&style, "opacity").unwrap_or(1.0);
            f.shade = self.value(&style, "shadow").and_then(|s| self.shade(s));
            Some(f)
        };
        match &*e.name {
            "drawable-shape" | "shape" | "textbox" | "sticky-note" | "callout" => {
                let p = self.spot(e)?;
                let mut g = self.figure(&style);
                g.path = self
                    .kid(e, "path")
                    .and_then(|v| self.path(v, p.natural))
                    .filter(|p| !figures::is_box(p));
                self.ends(&style, &mut g);
                if let Some(t) = self.kid(e, "text") {
                    self.inside(t, &style, &mut g);
                }
                if g.fill.is_none() && g.edge.is_none() && g.text.is_empty() {
                    return None;
                }
                framed(p, Thing::Shape(Box::new(g)))
            }
            "line" | "connection-line" => {
                let p = self.spot(e)?;
                let mut g = self.figure(&style);
                g.fill = None;
                let ends = (self.kid(e, "head"), self.kid(e, "tail"));
                g.path = if let (Some(a), Some(b)) = ends
                    && let (Some(a), Some(b)) = (pair(a, "x", "y"), pair(b, "x", "y"))
                {
                    Some(Path {
                        size: p.natural,
                        segs: vec![Seg::Move(a.0, a.1), Seg::Line(b.0, b.1)],
                    })
                } else {
                    self.kid(e, "path").and_then(|v| self.path(v, p.natural))
                };
                g.path.as_ref()?;
                self.ends(&style, &mut g);
                framed(p, Thing::Shape(Box::new(g)))
            }
            "media" | "image" => {
                let p = self.spot(e)?;
                let content = self.kid(e, "content");
                let of = content.and_then(|c| {
                    self.kid(c, "image-media")
                        .or_else(|| self.kid(c, "movie-media"))
                });
                if content.is_some_and(|c| self.kid(c, "movie-media").is_some()) {
                    self.missed.borrow_mut().movies += 1;
                }
                let data = self
                    .image(of.unwrap_or(e))
                    .or_else(|| self.image(self.kid(of?, "poster-image")?));
                let Some(data) = data else {
                    if content.is_none_or(|c| self.kid(c, "movie-media").is_none()) {
                        self.missed.borrow_mut().pictures += 1;
                    }
                    return None;
                };
                let edge = self.value(&style, "stroke").and_then(|s| self.stroke(s));
                // 裁剪框的位置相对图片。
                let cut = self
                    .kid(e, "crop-geometry")
                    .and_then(|g| self.geometry(g))
                    .map(|c| c.spot);
                let (spot, crop) = cropped(p.spot, cut);
                framed(Placed { spot, ..p }, Thing::Image { data, crop, edge })
            }
            "group" => {
                let p = self.spot(e);
                let kids: Vec<Frame> = e
                    .kids
                    .iter()
                    .filter(|k| !matches!(&*k.name, "geometry" | "wrap" | "style"))
                    .filter_map(|k| self.drawable(self.real(k), deep + 1))
                    .collect();
                if deep > 20 || kids.is_empty() {
                    return None;
                }
                let f = framed(p.unwrap_or_default(), Thing::Group(Vec::new()))?;
                Some(grouped(f, kids))
            }
            "tabular-info" => {
                let g = self.grid(e)?;
                let mut p = self.spot(e).unwrap_or_default();
                p.spot.w = g.wide();
                p.spot.h = g.rows.iter().filter(|r| !r.hidden).map(|r| r.high).sum();
                framed(p, Thing::Table(Box::new(g)))
            }
            "chart" | "chart-info" => {
                self.missed.borrow_mut().charts += 1;
                None
            }
            "drawables" | "mutable-array" | "array" => {
                let all = self.drawables(e, deep + 1);
                (!all.is_empty()).then(|| Frame::new(Spot::default(), Thing::Group(all)))
            }
            "title-placeholder"
            | "body-placeholder"
            | "slide-number-placeholder"
            | "object-placeholder"
            | "geometry"
            | "wrap"
            | "style" => None,
            _ => {
                if self.kid(e, "geometry").is_some() {
                    self.missed.borrow_mut().other += 1;
                }
                None
            }
        }
    }

    /// 图形的颜色、边线、文字框的留白。
    fn figure(&self, style: &[&'a El]) -> Figure {
        let mut g = Figure {
            fill: self.value(style, "fill").and_then(|f| self.fill(f)),
            edge: self.value(style, "stroke").and_then(|s| self.stroke(s)),
            ..Figure::default()
        };
        self.layout(style, &mut g);
        g
    }

    /// 字在框里怎么摆。
    fn layout(&self, style: &[&'a El], g: &mut Figure) {
        if let Some(p) = self.value(style, "padding") {
            let s = |n: &str| p.num(n).unwrap_or(0.0);
            g.pad = [s("left"), s("top"), s("right"), s("bottom")];
        }
        g.up = match Self::number(style, "verticalAlignment").unwrap_or(0.0) as i32 {
            1 => Up::Middle,
            2 => Up::Bottom,
            _ => Up::Top,
        };
        g.shrink = Self::yes(style, "shrinkTextToFit") == Some(true);
        g.upright = Self::yes(style, "verticalText") == Some(true);
        g.columns = self.value(style, "columns").and_then(columns);
    }

    fn ends(&self, style: &[&'a El], g: &mut Figure) {
        for (i, n) in ["headLineEnd", "tailLineEnd"].iter().enumerate() {
            g.ends[i] = self.value(style, n).and_then(|e| {
                let id = e.at("identifier").or_else(|| e.at("ident")).unwrap_or("");
                arrow_end(id)
            });
        }
    }

    /// 图形里的字，和给字定的版面。
    fn inside(&self, t: &'a El, style: &[&'a El], g: &mut Figure) {
        let storage = self.kid(t, "text-storage").unwrap_or(t);
        if let Some(l) = storage.find("layout").and_then(|l| l.at("style")) {
            self.layout(&self.styled(Some(l)), g);
        }
        if let Some(l) = self.value(style, "layoutStyle") {
            self.layout(&self.chain(l), g);
        }
        g.text = trimmed(self.story(storage, &Look::default()));
    }

    fn path(&self, e: &'a El, natural: (f64, f64)) -> Option<Path> {
        let k = e.kids.iter().map(|k| self.real(k)).find(|k| {
            k.name.ends_with("-path") || k.is("bezier") || k.is("path") || k.is("bezier-path")
        })?;
        let size = self
            .kid(k, "size")
            .and_then(|s| pair(s, "w", "h"))
            .unwrap_or(natural);
        let point = self.kid(k, "point").and_then(|p| pair(p, "x", "y"));
        match &*k.name {
            "point-path" => {
                let (x, y) = point.unwrap_or((0.0, 0.0));
                Some(match k.at("type").unwrap_or("") {
                    "star" => figures::star(size, x, y),
                    "plus" => figures::plus(size, x, y),
                    t => figures::arrow(size, x, y, t.contains("left"), t.contains("double")),
                })
            }
            "scalar-path" => {
                let v = k.num("scalar").unwrap_or(0.0);
                Some(match k.at("type").unwrap_or("") {
                    "polygon" | "regular-polygon" => figures::polygon(size, v),
                    _ => figures::rounded(size, v),
                })
            }
            "callout2-path" | "callout-path" => {
                let tail = self
                    .kid(k, "point")
                    .or_else(|| self.kid(k, "tail-position"));
                let tail = tail
                    .and_then(|p| pair(p, "x", "y"))
                    .or_else(|| pair(k, "tailPositionX", "tailPositionY"))
                    .unwrap_or((size.0 / 2.0, size.1));
                Some(figures::bubble(
                    size,
                    tail,
                    k.num("tailSize").unwrap_or(20.0),
                    k.num("cornerRadius").unwrap_or(0.0),
                    k.flag("tailAtCenter") == Some(true),
                ))
            }
            "editable-bezier-path" => {
                let mut segs = Vec::new();
                let mut subs = Vec::new();
                k.find_all("bezier-subpath", &mut subs);
                if subs.is_empty() {
                    k.find_all("nodes", &mut subs);
                }
                for s in subs {
                    self.nodes(s, s.flag("closed") == Some(true), &mut segs);
                }
                figures::snug(segs)
            }
            _ => {
                let b = if k.is("bezier") {
                    k
                } else {
                    self.kid(k, "bezier").or_else(|| k.find("bezier"))?
                };
                let text = b.at("path").unwrap_or(&b.text);
                figures::snug(figures::path(text, size)?.segs)
            }
        }
    }

    /// 带把手的点连成的曲线。
    fn nodes(&self, s: &'a El, closed: bool, out: &mut Vec<Seg>) {
        let mut all = Vec::new();
        s.find_all("bezier-node", &mut all);
        if all.is_empty() {
            s.find_all("node", &mut all);
        }
        type Point = (f64, f64);
        let at = |n: &'a El, x: &str, k: &str| -> Option<Point> {
            let e = self.kid(n, k);
            e.and_then(|e| pair(e, "x", "y"))
                .or_else(|| pair(n, &format!("{x}X"), &format!("{x}Y")))
        };
        let points: Vec<[Point; 3]> = all
            .iter()
            .filter_map(|n| {
                let mid = at(n, "node", "node-point")?;
                Some([
                    at(n, "inControlPoint", "in-control-point").unwrap_or(mid),
                    mid,
                    at(n, "outControlPoint", "out-control-point").unwrap_or(mid),
                ])
            })
            .collect();
        figures::joined(&points, closed, out);
    }

    // ---- 表格 ----

    fn grid(&self, info: &'a El) -> Option<Grid> {
        let m = self.kid(info, "tabular-model")?;
        let g = self.kid(m, "grid")?;
        let table = self.kid(m, "tabular-style").map(|s| self.chain(s));
        let sizes = |list: &str, one: &str, n: &str| -> Vec<(f64, bool)> {
            self.kid(g, list)
                .iter()
                .flat_map(|l| l.all(one))
                .map(|c| {
                    let hidden = c.num("hiding-state").unwrap_or(0.0) != 0.0;
                    (c.num(n).unwrap_or(20.0).clamp(0.0, 5000.0), hidden)
                })
                .collect()
        };
        let columns = sizes("columns", "grid-column", "width");
        let rows = sizes("rows", "grid-row", "height");
        if columns.is_empty() || rows.is_empty() || columns.len() > 256 || rows.len() > 1 << 20 {
            return None;
        }
        let count = |n: &str| m.num(n).unwrap_or(0.0).max(0.0) as usize;
        let heads = (count("num-header-rows"), count("num-header-columns"));
        let feet = count("num-footer-rows");
        let mut out = Grid {
            name: m.at("name").unwrap_or("").to_owned(),
            titled: m.flag("name-is-visible") == Some(true),
            columns: columns
                .iter()
                .map(|c| if c.1 { 0.0 } else { c.0 })
                .collect(),
            rows: rows
                .iter()
                .map(|r| Tall {
                    high: r.0,
                    hidden: r.1,
                })
                .collect(),
            heads,
            cells: BTreeMap::new(),
            spans: Vec::new(),
        };
        let table = table.unwrap_or_default();
        let banded = Self::yes(&table, "SFTTableBandedRowsProperty") == Some(true);
        let band = self
            .value(&table, "SFTTableBandedCellFillProperty")
            .and_then(|f| self.fill(f));
        let mut styles = Styles::default();
        // 一行 256 格，一格接一格往下数；`ct` 是跳过几格。
        let mut at: i64 = -1;
        for c in self.kid(g, "datasource").iter().flat_map(|d| &d.kids) {
            at += c.num("ct").unwrap_or(1.0).clamp(0.0, 1e9) as i64;
            let Ok(n) = usize::try_from(at) else { continue };
            let (r, col) = (n / 256, n % 256);
            if r >= rows.len() || col >= columns.len() {
                continue;
            }
            let kind = if r < heads.0 {
                1
            } else if r + feet >= rows.len() {
                3
            } else if col < heads.1 {
                2
            } else {
                0
            };
            let odd = banded && kind == 0 && (r - heads.0) % 2 == 1;
            let style = self.cell_style(c.at("s"), kind, &table, &mut styles);
            let mut cell = self.cell(c, &style);
            if odd
                && let Some(b) = &band
                && !style.filled
            {
                let mut s = (*cell.style).clone();
                s.fill = Some(b.clone());
                cell.style = Arc::new(s);
            }
            let span = |n: &str| c.num(n).unwrap_or(1.0).clamp(1.0, 1e6) as u32;
            let span = (span("row-span"), span("col-span"));
            if span != (1, 1) {
                out.spans.push((r as u32, col as u32, span.0, span.1));
            }
            out.cells.insert((r as u32, col as u32), cell);
        }
        self.rules(g, &mut out);
        Some(out)
    }

    /// 格线：一条线上分几段，各用一种样式。
    fn rules(&self, g: &'a El, out: &mut Grid) {
        let (rows, cols) = (out.rows.len(), out.columns.len());
        let mut edges: HashMap<(u32, u32), [Option<Option<Edge>>; 4]> = HashMap::new();
        for (list, upright) in [
            ("vertical-gridline-styles", true),
            ("horizontal-gridline-styles", false),
        ] {
            for run in self.kid(g, list).iter().flat_map(|l| l.all("style-run")) {
                let Some(line) = run.num("gridline-index").map(|v| v.max(0.0) as usize) else {
                    continue;
                };
                for v in &run.kids {
                    let (Some(a), Some(b)) = (v.num("start-index"), v.num("stop-index")) else {
                        continue;
                    };
                    let edge = self
                        .value(&self.chain(v), "SFTStrokeProperty")
                        .and_then(|s| self.stroke(s));
                    let Some(edge) = edge else { continue };
                    let most = if upright { rows } else { cols };
                    for i in a.max(0.0) as usize..(b.max(0.0) as usize).min(most) {
                        // 线两边的格子都记上。
                        for (cell, side) in if upright {
                            [((i, line), 0), ((i, line.wrapping_sub(1)), 2)]
                        } else {
                            [((line, i), 1), ((line.wrapping_sub(1), i), 3)]
                        } {
                            if cell.0 < rows && cell.1 < cols {
                                let k = (cell.0 as u32, cell.1 as u32);
                                edges.entry(k).or_default()[side] = Some(Some(edge));
                            }
                        }
                    }
                }
            }
        }
        super::grid::apply(out, edges);
    }

    fn cell_style(
        &self,
        name: Option<&'a str>,
        kind: usize,
        table: &[&'a El],
        known: &mut Styles<'a>,
    ) -> Made<'a> {
        if let Some(m) = known.0.get(&(name.unwrap_or(""), kind)) {
            return m.clone();
        }
        let own = self.styled(name);
        let chain = if own.is_empty() {
            const USUAL: [&str; 4] = [
                "SFTDefaultBodyCellStyleProperty",
                "SFTDefaultHeaderRowCellStyleProperty",
                "SFTDefaultHeaderColumnCellStyleProperty",
                "SFTDefaultFooterRowCellStyleProperty",
            ];
            self.value(table, USUAL[kind])
                .map(|s| self.chain(s))
                .unwrap_or_default()
        } else {
            own
        };
        let para = self
            .value(&chain, "SFTCellStylePropertyParagraphStyle")
            .map(|p| self.chain(p))
            .unwrap_or_default();
        let mut g = Figure::default();
        if let Some(l) = self.value(&chain, "SFTCellStylePropertyLayoutStyle") {
            self.layout(&self.chain(l), &mut g);
        }
        let fill = self.value(&chain, "fill").and_then(|f| self.fill(f));
        let made = Made {
            filled: fill.is_some(),
            style: Arc::new(CellStyle {
                look: self.look(&para),
                form: self.form(&para),
                fill,
                up: g.up,
                pad: Some(g.pad),
                wrap: Self::yes(&chain, "SFTCellTextWrapProperty") == Some(true),
                edges: [None; 4],
            }),
            chain,
        };
        known.0.insert((name.unwrap_or(""), kind), made.clone());
        made
    }

    fn cell(&self, c: &'a El, s: &Made<'a>) -> Cell {
        let mut out = Cell {
            style: Arc::clone(&s.style),
            ..Cell::default()
        };
        // 公式的结果又是一格；弹出菜单、滑块里也套着一格。
        let mut e = c;
        for _ in 0..4 {
            let inner = match &*e.name {
                "f" => self.kid(e, "r").and_then(|r| r.kids.first()),
                "pm" | "sl" | "st" | "ro" => self
                    .kid(e, "proxied-cell")
                    .or_else(|| e.kids.iter().find(|k| k.num("v").is_some())),
                _ => None,
            };
            let Some(i) = inner else { break };
            e = self.real(i);
        }
        let name = e.name.strip_prefix('r').unwrap_or(&e.name);
        let own = |n: &str| self.kid(e, "cf").and_then(|f| self.kid(f, n));
        let usual = |n: &str| self.value(&s.chain, n);
        match name {
            "n" | "sl" | "st" | "ro" => {
                if let Some(v) = e.num("v") {
                    out.value = Value::Number(v);
                    let kind = Self::number(&s.chain, "SFTCellStylePropertyFormatType");
                    let f = own("number-format").or_else(|| {
                        kind.filter(|k| (256.0..=262.0).contains(k))?;
                        usual("SFTCellStylePropertyNumberFormat")
                    });
                    out.code = f.and_then(number_code);
                }
            }
            "t" => {
                let rich = self.kid(e, "so").or_else(|| e.kid("text-storage"));
                if let Some(r) = rich.filter(|r| r.find("p").is_some()) {
                    let t = self.story(r, &s.style.look);
                    out.value = Value::Text(words(&t));
                    out.story = Some(t);
                } else {
                    let t = self.kid(e, "ct").and_then(|t| t.at("s"));
                    out.value = Value::Text(t.unwrap_or("").to_owned());
                }
            }
            "d" => {
                let d = e.at("cell-date").or_else(|| e.at("v")).and_then(day);
                out.value = d.map_or(Value::None, Value::Date);
                let f = own("date-format").or_else(|| usual("SFTCellStylePropertyDateTimeFormat"));
                out.code = f.and_then(|f| f.at("fmt")).map(code::date);
            }
            "du" => {
                let k = |n: &str, v: f64| e.num(n).unwrap_or(0.0) * v;
                let v = k("w", 7.0)
                    + k("d", 1.0)
                    + k("h", 1.0 / 24.0)
                    + k("m", 1.0 / 1440.0)
                    + k("s", 1.0 / 86400.0)
                    + k("ms", 1.0 / 86_400_000.0);
                out.value = Value::Span(v);
            }
            "cb" | "b" | "bo" => {
                let v = e
                    .at("bv")
                    .or_else(|| e.at("cb-value"))
                    .or_else(|| e.at("v"));
                let v = v.or_else(|| e.kid("cb-value").and_then(|k| k.at("v")));
                out.value = Value::Bool(v.is_some_and(truth));
            }
            "e" | "er" => out.value = Value::Error,
            _ => {}
        }
        let note = self.kid(c, "cell-comment").or_else(|| c.kid("comment"));
        out.remark = note.map(|n| n.words()).filter(|t| !t.trim().is_empty());
        out
    }

    /// 注放在文末，不在每页下面。
    fn ends_notes(&self) -> bool {
        self.top
            .kid("publication-info")
            .and_then(|p| p.kid("kSFWPFootnoteKindProperty"))
            .and_then(num)
            .is_some_and(|v| v >= 1.0)
    }

    // ---- 三种文档 ----

    fn sheets(&self, root: &'a El) -> Option<Body> {
        let mut all = Vec::new();
        let mut spaces = Vec::new();
        root.find_all("workspace", &mut spaces);
        for w in spaces {
            let name = w.at("workspace-name").unwrap_or("");
            let mut tables = Vec::new();
            w.find_all("tabular-info", &mut tables);
            // 表格以外的，数一数有几样。
            let mut lists = Vec::new();
            w.find_all("drawables", &mut lists);
            let others = lists
                .iter()
                .flat_map(|l| &l.kids)
                .filter(|k| {
                    !k.name.starts_with("tabular-info")
                        && self.kid(self.real(k), "geometry").is_some()
                })
                .count();
            self.missed.borrow_mut().floats += others;
            for t in tables {
                if let Some(g) = self.grid(t) {
                    all.push((name.to_owned(), g));
                }
            }
        }
        (!all.is_empty()).then_some(Body::Sheets(all))
    }

    fn pages(&self, root: &'a El) -> Option<Body> {
        let print = root.kid("slprint-info");
        let size = print
            .and_then(|p| pair(p, "page-width", "page-height"))
            .unwrap_or((595.0, 842.0));
        let m = print.and_then(|p| self.kid(p, "page-margins"));
        let side = |n: &str, usual: f64| m.and_then(|m| m.num(n)).unwrap_or(usual);
        let paper = Paper {
            size,
            margin: [
                side("left", 72.0),
                side("top", 72.0),
                side("right", 72.0),
                side("bottom", 72.0),
            ],
            bands: (side("header", 36.0), side("footer", 36.0)),
        };
        let mut floats = Vec::new();
        for g in root
            .kid("drawables")
            .iter()
            .flat_map(|d| d.all("page-group"))
        {
            let page = g.num("page").or_else(|| g.num("rpage"));
            // 从 1 数起。
            let page = page.unwrap_or(1.0).max(1.0) as usize - 1;
            for list in g.kids.iter().filter(|k| k.is("drawables")) {
                floats.extend(self.drawables(list, 0).into_iter().map(|f| (page, f)));
            }
        }
        let storage = root
            .all("text-storage")
            .find(|t| t.at("kind") == Some("body"));
        let mut w = Words {
            n: self,
            base: Look::default(),
            out: Vec::new(),
            tallies: HashMap::new(),
            turn: None,
            sections: Vec::new(),
        };
        if let Some(s) = storage {
            w.body(s);
        }
        let story = w.out;
        let sections = w.sections;
        if story.is_empty() && floats.is_empty() {
            return None;
        }
        // 没有正文的是拼版的文档：一页一页摆着东西。
        if story.iter().all(|p| p.runs.is_empty()) && !floats.is_empty() {
            return Some(super::laid(size, floats));
        }
        Some(Body::Text {
            paper,
            sections,
            story,
            floats,
        })
    }

    /// 一节的页眉页脚；样式里写着用哪几份，从文档存着的里面找。
    fn section(&self, style: &[&'a El]) -> Section {
        let root = |list: &str, name: &str| -> Option<Story> {
            let all = self.lists(list);
            let e = all.iter().find(|h| h.at("name") == Some(name))?;
            let s = self.story(self.kid(e, "text-storage")?, &Look::default());
            s.iter().any(|p| !p.runs.is_empty()).then_some(s)
        };
        let differ = Self::yes(style, "pageMasterFirstPageDifferent") == Some(true);
        let sided = Self::yes(style, "pageMasterLeftRightPagesDifferent") == Some(true);
        let mut out = Section::default();
        for (i, (n, on)) in [
            ("firstPageMaster", differ),
            ("evenPageMaster", sided),
            ("oddPageMaster", true),
        ]
        .iter()
        .enumerate()
        {
            if !on {
                continue;
            }
            let Some(m) = self.value(style, n) else {
                continue;
            };
            let of = |k: &str, list: &str| m.at(k).and_then(|v| root(list, v));
            out.heads[i] = of("header", "headers");
            out.feet[i] = of("footer", "footers");
            // 首页说了不同，又什么都没写的，就是空的。
            if i < 2 {
                out.heads[i].get_or_insert_default();
                out.feet[i].get_or_insert_default();
            }
        }
        // 页码方式：接着上一节，或者从几开始。
        if Self::number(style, "sectionPageNumberKind") == Some(1.0) {
            out.start = Self::number(style, "sectionPageNumberStart").map(|v| v.max(0.0) as u32);
        }
        out
    }

    fn lists(&self, name: &'a str) -> Vec<&'a El> {
        let one = name.strip_suffix('s').unwrap_or(name);
        self.top.kid(name).iter().flat_map(|l| l.all(one)).collect()
    }

    fn show(&self, root: &'a El) -> Option<Body> {
        let theme = root.kid("theme-list").and_then(|t| t.kids.first());
        let size = root
            .kid("size")
            .or_else(|| theme?.kid("size"))
            .and_then(|s| pair(s, "w", "h"))
            .unwrap_or((1024.0, 768.0));
        let list = root.kid("slide-list")?;
        let slides: Vec<Slide> = list
            .kids
            .iter()
            .map(|s| self.real(s))
            .filter(|s| s.is("slide"))
            .enumerate()
            .map(|(i, s)| self.slide(s, i + 1))
            .collect();
        (!slides.is_empty()).then_some(Body::Show {
            size,
            slides,
            drawing: false,
        })
    }

    fn slide(&self, s: &'a El, number: usize) -> Slide {
        let style = self.own_style(s);
        let master = self.kid(s, "master");
        let own = Self::prop(&style, "fill").is_some();
        let back = if own {
            self.value(&style, "fill")
        } else {
            master.and_then(|m| self.value(&self.own_style(m), "fill"))
        };
        let mut things = Vec::new();
        let page = self.kid(s, "page");
        for l in page
            .and_then(|p| self.kid(p, "layers"))
            .iter()
            .flat_map(|l| &l.kids)
        {
            let (l, of) = if l.is("proxy-master-layer") {
                // 母版的那一层：图形照画，标题和正文的占位框不画。
                (self.kid(l, "layer"), None)
            } else {
                (Some(self.real(l)), Some(s))
            };
            let Some(list) = l.and_then(|l| self.kid(l, "drawables")) else {
                continue;
            };
            for k in &list.kids {
                let e = self.real(k);
                let held = matches!(
                    &*e.name,
                    "title-placeholder" | "body-placeholder" | "slide-number-placeholder"
                );
                if held {
                    if let Some(s) = of {
                        things.extend(self.placeholder(e, s, &style, number));
                    }
                } else {
                    things.extend(self.drawable(e, 0));
                }
            }
        }
        let mut notes = Vec::new();
        if let Some(n) = self.kid(s, "notes") {
            let t = self.kid(n, "text-storage").unwrap_or(n);
            notes = trimmed(self.story(t, &Look::default()));
        }
        let title = self.headlines(s, true);
        Slide {
            name: words(&title).replace('\n', " ").trim().to_owned(),
            hidden: s.flag("hidden") == Some(true),
            back: back.and_then(|f| self.fill(f)),
            things,
            notes,
        }
    }

    /// 标题、正文：字在 `bullets` 里，一条一条带着级别。
    fn headlines(&self, s: &'a El, title: bool) -> Story {
        let mut out = Vec::new();
        // 每一级自己数自己的，回到浅的一级，深的重新数。
        let mut tallies: Vec<Tally> = Vec::new();
        for h in self
            .kid(s, "bullets")
            .iter()
            .flat_map(|b| b.all("headline"))
        {
            let depth = h.num("depth").unwrap_or(0.0).clamp(0.0, 20.0) as usize;
            if (depth == 0) != title {
                continue;
            }
            tallies.resize_with(depth + 1, Tally::default);
            let style = self
                .kid(h, "style")
                .map(|s| self.chain(s))
                .unwrap_or_default();
            let Some(t) = self.kid(h, "text") else {
                continue;
            };
            let storage = self.kid(t, "text-storage").unwrap_or(t);
            let base = self
                .value(&style, "headlineParagraphStyle")
                .map(|p| self.chain(p))
                .unwrap_or_default();
            let mut paras = self.story(storage, &self.look(&base));
            let list = self
                .value(&style, "bulletListStyle")
                .map(|l| self.chain(l))
                .unwrap_or_default();
            let indent = Self::number(&style, "headlineIndent").unwrap_or(0.0);
            for (i, p) in paras.iter_mut().enumerate() {
                let mut form = self.form(&base);
                form.over(&p.form);
                p.form = form;
                if i == 0 && p.label.is_none() {
                    let l = self.label(&list, 0, false, &mut tallies[depth], &p.look);
                    p.label = l.map(|mut l| {
                        l.at += indent;
                        l.words += indent;
                        l
                    });
                }
                if p.label.is_none() && indent != 0.0 {
                    let k = &mut p.form;
                    k.left = Some(k.left.unwrap_or(0.0) + indent);
                    k.first = Some(k.first.unwrap_or(0.0) + indent);
                }
            }
            out.extend(paras);
        }
        trimmed(out)
    }

    fn placeholder(
        &self,
        e: &'a El,
        slide: &'a El,
        look: &[&'a El],
        number: usize,
    ) -> Option<Frame> {
        let seen = match &*e.name {
            "title-placeholder" => "titlePlaceholderVisibility",
            "body-placeholder" => "bodyPlaceholderVisibility",
            _ => "slideNumberPlaceholderVisibility",
        };
        if Self::yes(look, seen) == Some(false) {
            return None;
        }
        let style = self.own_style(e);
        // 幻灯片里写的框是假的（100×100），真的在样式里。
        let p = self
            .value(&style, "geometry")
            .and_then(|g| self.geometry(g))
            .or_else(|| self.spot(e))?;
        let mut g = self.figure(&style);
        if let Some(l) = self.value(&style, "layoutStyle") {
            self.layout(&self.chain(l), &mut g);
        }
        g.text = if e.is("slide-number-placeholder") {
            let c = self
                .value(&style, "layoutParagraphStyle")
                .or_else(|| self.value(&style, "headlineParagraphStyle"))
                .map(|c| self.chain(c))
                .unwrap_or_default();
            vec![Para {
                form: self.form(&c),
                look: self.look(&c),
                runs: vec![Run::Text {
                    text: number.to_string(),
                    look: self.look(&c),
                    link: None,
                }],
                ..Para::default()
            }]
        } else {
            self.headlines(slide, e.is("title-placeholder"))
        };
        if g.text.is_empty() && g.fill.is_none() && g.edge.is_none() {
            return None;
        }
        let mut f = Frame::new(p.spot, Thing::Shape(Box::new(g)));
        f.turn = p.turn;
        f.clear = Self::number(&style, "opacity").unwrap_or(1.0);
        f.shade = self.value(&style, "shadow").and_then(|s| self.shade(s));
        Some(f)
    }
}

/// 摆在哪里，和坐标按多大的框写的。
#[derive(Clone, Copy, Default)]
struct Placed {
    spot: Spot,
    natural: (f64, f64),
    turn: f64,
    flip: (bool, bool),
}

/// 算好的一种格子。
#[derive(Clone)]
struct Made<'a> {
    style: Arc<CellStyle>,
    chain: Chain<'a>,
    filled: bool,
}

#[derive(Default)]
struct Styles<'a>(HashMap<(&'a str, usize), Made<'a>>);

/// 走过一份文字，一段一段收起来。
struct Words<'n, 'a> {
    n: &'n Nine<'a>,
    /// 没写样式的字用的样子。
    base: Look,
    out: Story,
    /// 每种列表各数各的。
    tallies: HashMap<*const Node, Tally>,
    /// 下一段起换成第几节。
    turn: Option<usize>,
    sections: Vec<Section>,
}

/// 走到一段里面：身上的字的样子，点一下去哪。
struct Here<'a, 'b> {
    look: &'b Look,
    link: Option<&'a str>,
}

impl<'a> Words<'_, 'a> {
    fn body(&mut self, e: &'a El) {
        for k in &e.kids {
            match &*k.name {
                "p" => self.para(k),
                "section" => {
                    let style = self.n.styled(k.at("style"));
                    let mut s = self.n.section(&style);
                    s.columns = k
                        .kid("layout")
                        .map(|l| self.n.styled(l.at("style")))
                        .and_then(|l| self.n.value(&l, "columns").and_then(columns));
                    self.sections.push(s);
                    self.turn = Some(self.sections.len() - 1);
                    self.body(k);
                }
                "attachments" | "stylesheet" | "stylesheet-ref" => {}
                _ => self.body(k),
            }
        }
    }

    fn para(&mut self, e: &'a El) {
        let chain = self.n.styled(e.at("style"));
        let mut look = self.base.clone();
        look.over(&self.n.look(&chain));
        let mut p = Para {
            form: self.n.form(&chain),
            section: self.turn.take(),
            ..Para::default()
        };
        let list = match e.at("list-style") {
            Some(l) => self.n.styled(Some(l)),
            None => self
                .n
                .value(&chain, "listStyle")
                .map(|l| self.n.chain(l))
                .unwrap_or_default(),
        };
        if let Some(first) = list.first() {
            let level = e.num("list-level").unwrap_or(1.0).clamp(1.0, 20.0) as usize - 1;
            let tally = self
                .tallies
                .entry(std::ptr::from_ref::<Node>(first))
                .or_default();
            let again = e.flag("restart-list") == Some(true);
            p.label = self.n.label(&list, level, again, tally, &look);
        }
        let name = chain.iter().find_map(|c| c.at("name")).unwrap_or("");
        p.level = heading(name).or_else(|| {
            let listed = Nine::yes(&chain, "showInTOC") == Some(true);
            let level = Nine::number(&chain, "outlineLevel").unwrap_or(0.0);
            (listed && level >= 1.0).then(|| level.min(9.0) as u8)
        });
        let here = Here {
            look: &look,
            link: None,
        };
        self.inline(e, &here, &mut p.runs, 0);
        // 每段最后有一个收尾的换行。
        if e.kids.last().is_some_and(|k| k.is("br")) {
            p.runs.pop();
        }
        p.look = look;
        self.out.push(p);
    }

    fn inline(&mut self, e: &'a El, h: &Here<'a, '_>, out: &mut Vec<Run>, deep: usize) {
        if deep > 30 {
            return;
        }
        let put = |text: &str, out: &mut Vec<Run>| {
            if !text.is_empty() {
                out.push(Run::Text {
                    text: text.to_owned(),
                    look: h.look.clone(),
                    link: h.link.map(str::to_owned),
                });
            }
        };
        put(&e.text, out);
        for k in &e.kids {
            if k.name.is_empty() {
                put(&k.text, out);
                continue;
            }
            match &*k.name {
                "span" => {
                    let c = self.n.styled(k.at("style"));
                    let mut look = h.look.clone();
                    look.over(&self.n.look(&c));
                    let here = Here { look: &look, ..*h };
                    self.inline(k, &here, out, deep + 1);
                }
                "link" => {
                    let here = Here {
                        link: k.at("href").filter(|l| !l.is_empty()).or(h.link),
                        ..*h
                    };
                    self.inline(k, &here, out, deep + 1);
                }
                "tab" => put("\t", out),
                "br" | "lnbr" | "crbr" | "intratopicbr" => out.push(Run::Line),
                "pgbr" => out.push(Run::Page),
                "contbr" | "colbr" => out.push(Run::Column),
                "page-number" => out.push(Run::Number(h.look.clone())),
                "page-count" => out.push(Run::Count(h.look.clone())),
                "date-time" | "filename" | "merge-field" | "citation" => {
                    let t = k.at("value").map_or_else(|| k.words(), str::to_owned);
                    put(&t, out);
                }
                "footnote" | "footnote-ref" => {
                    let real = self.n.real(k);
                    if let Some(t) = self.n.kid(real, "text-storage") {
                        let story = trimmed(self.n.story(t, &Look::default()));
                        let end = self.n.ends_notes();
                        out.push(Run::Note { end, story });
                    }
                }
                "attachment" | "attachment-ref" => self.attached(self.n.real(k), out),
                "ghost-text-ref" => self.inline(self.n.real(k), h, out, deep + 1),
                "footnote-mark" | "footnotebr" | "page-start" | "container-hint"
                | "insertion-point" | "selection-start" | "selection-end" | "deleted" => {}
                "drawable-shape" | "media" | "tabular-info" | "group" | "image" | "shape" => {
                    self.thing(k, out);
                }
                _ => self.inline(k, h, out, deep + 1),
            }
        }
    }

    /// 跟着字走的图形、图片、表格。
    fn attached(&self, a: &'a El, out: &mut Vec<Run>) {
        for k in &a.kids {
            self.thing(self.n.real(k), out);
        }
    }

    fn thing(&self, e: &'a El, out: &mut Vec<Run>) {
        if matches!(&*e.name, "geometry" | "wrap" | "style" | "position") {
            return;
        }
        if let Some(f) = self.n.drawable(e, 0) {
            out.push(match f.thing {
                Thing::Table(g) => Run::Table(g),
                _ => Run::Thing(Box::new(f)),
            });
        }
    }
}

/// 样式的名字说的是几级标题。
pub fn heading(name: &str) -> Option<u8> {
    let n = name.trim();
    if let Some(rest) = n.strip_prefix("Heading") {
        let d = rest.trim();
        return Some(d.parse().unwrap_or(1).clamp(1, 9));
    }
    match n {
        "Title" => Some(1),
        "Subheading" | "Sub-heading" => Some(2),
        _ => None,
    }
}

/// 行距。
fn spacing(e: &El) -> Option<Lead> {
    let v = e.num("amt").or_else(|| e.num("amount"))?;
    let mode = e.at("mode").unwrap_or("relative").to_lowercase();
    let has = |k: &str| mode.contains(k);
    Some(if has("min") || has("least") {
        Lead::AtLeast(v)
    } else if has("between") || has("space") {
        Lead::Between(v)
    } else if has("exact") || has("max") || has("absolute") {
        Lead::Exact(v)
    } else {
        Lead::Times(v)
    })
}

/// 分几栏，栏与栏隔多远。
fn columns(e: &El) -> Option<(u32, f64)> {
    let e = e
        .kids
        .iter()
        .find(|k| k.name.contains("columns"))
        .unwrap_or(e);
    let n = e.num("column-count").or_else(|| e.num("count"));
    if let Some(n) = n {
        let gap = e.num("column-spacing").or_else(|| e.num("gap"));
        return Some((n.clamp(1.0, 20.0) as u32, gap.unwrap_or(18.0)));
    }
    let all: Vec<&El> = e.all("column").collect();
    let gap = all.iter().find_map(|c| c.num("spacing"));
    (!all.is_empty()).then(|| (all.len().min(20) as u32, gap.unwrap_or(18.0)))
}

/// 线头的种类换成写出来的名字。
pub fn arrow_end(id: &str) -> Option<&'static str> {
    let id = id.to_lowercase();
    let has = |k: &str| id.contains(k);
    if id.is_empty() || has("none") {
        None
    } else if has("circle") {
        Some("Circle")
    } else if has("square") || has("diamond") {
        Some("Diamond")
    } else if has("open") || has("simple") {
        Some("open arrow")
    } else if has("invert") {
        None
    } else {
        Some("Arrow")
    }
}

/// 一组东西：里面的位置相对这一组，整组转、整组翻的，换成一样一样自己转。
pub fn grouped(mut f: Frame, mut kids: Vec<Frame>) -> Frame {
    for k in &mut kids {
        carried(k, &f);
    }
    f.thing = Thing::Group(kids);
    (f.turn, f.flip) = (0.0, (false, false));
    f
}

/// 跟着整组翻、转、挪；组里还有组的，一直到最里面。
fn carried(k: &mut Frame, f: &Frame) {
    if let Thing::Group(all) = &mut k.thing {
        for g in all {
            carried(g, f);
        }
    }
    let middle = (f.spot.w / 2.0, f.spot.h / 2.0);
    // 从中心量起。
    let mut x = k.spot.x + k.spot.w / 2.0 - middle.0;
    let mut y = k.spot.y + k.spot.h / 2.0 - middle.1;
    if f.flip.0 {
        (x, k.flip.0, k.turn) = (-x, !k.flip.0, -k.turn);
    }
    if f.flip.1 {
        (y, k.flip.1, k.turn) = (-y, !k.flip.1, -k.turn);
    }
    let a = f.turn.to_radians();
    k.turn += f.turn;
    k.spot.x = f.spot.x + middle.0 + x * a.cos() - y * a.sin() - k.spot.w / 2.0;
    k.spot.y = f.spot.y + middle.1 + x * a.sin() + y * a.cos() - k.spot.h / 2.0;
}

/// 裁掉一部分的图片：看得见的框，和左上右下各裁掉几分之几。
pub fn cropped(whole: Spot, cut: Option<Spot>) -> (Spot, Option<[f64; 4]>) {
    let Some(c) = cut else { return (whole, None) };
    let (w, h) = (whole.w.max(1e-6), whole.h.max(1e-6));
    let k = [
        c.x / w,
        c.y / h,
        1.0 - (c.x + c.w) / w,
        1.0 - (c.y + c.h) / h,
    ];
    // 裁剪框完全在图片外面的，多半是读错了。
    if c.w <= 0.0 || c.h <= 0.0 || k.iter().any(|v| !(-5.0..1.0).contains(v)) {
        return (whole, None);
    }
    let spot = Spot {
        x: whole.x + c.x,
        y: whole.y + c.y,
        w: c.w,
        h: c.h,
    };
    (spot, Some(k))
}

/// 去掉末尾空的段落；全是空的就什么都没有。
pub fn trimmed(mut s: Story) -> Story {
    let empty = |p: &Para| {
        p.runs.iter().all(|r| match r {
            Run::Text { text, .. } => text.trim().is_empty(),
            Run::Line => true,
            _ => false,
        })
    };
    if s.iter().all(empty) {
        s.clear();
    }
    s
}

/// 只要字。
pub fn words(s: &Story) -> String {
    let mut o = String::new();
    for (i, p) in s.iter().enumerate() {
        if i > 0 {
            o.push('\n');
        }
        for r in &p.runs {
            match r {
                Run::Text { text, .. } => o.push_str(text),
                Run::Line => o.push('\n'),
                _ => {}
            }
        }
    }
    o
}

/// 2001 年起的秒数，或者 `2010-05-01T…`，换成 Excel 数的第几天。
fn day(v: &str) -> Option<f64> {
    /// 2001-01-01 是 Excel 的第几天。
    const FROM: f64 = 36892.0;
    if let Some(s) = number(v) {
        return Some(FROM + s / 86400.0);
    }
    let part = |a: usize, b: usize| v.get(a..b)?.parse::<i64>().ok();
    let (y, m, d) = (part(0, 4)?, part(5, 7)?, part(8, 10)?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let days = super::super::format::days(y, m as u32, d as u32) + 25569;
    let time = part(11, 13).unwrap_or(0) * 3600
        + part(14, 16).unwrap_or(0) * 60
        + part(17, 19).unwrap_or(0);
    Some(days as f64 + time as f64 / 86400.0)
}

/// 数字格式：种类、小数位、千分位……换成 Excel 的。
fn number_code(f: &El) -> Option<String> {
    let kind = f.num("format-type").unwrap_or(0.0) as i32;
    let places = f
        .num("format-decimal-places")
        .filter(|p| (0.0..=30.0).contains(p))
        .map(|p| p as u32);
    let text = f.at("format-string").unwrap_or("");
    let mut d = code::Digits {
        places,
        comma: f.flag("format-show-thousands-separator") == Some(true),
        minus: f
            .num("format-negative-style")
            .unwrap_or(0.0)
            .clamp(0.0, 3.0) as u32,
        before: String::new(),
        after: String::new(),
    };
    match kind {
        257 | 1 => {
            d.before = code::currency(f.at("format-currency-code").unwrap_or(""));
            Some(d.code())
        }
        258 | 2 => {
            d.after = "%".to_owned();
            Some(d.code())
        }
        259 | 3 => Some(code::science(places)),
        262 | 4 => {
            let a = f.num("format-fraction-accuracy").unwrap_or(-3.0);
            Some(code::fraction(a as i32))
        }
        // 没有特别设过的：小数位按数字自己的来。
        _ if text.contains(['#', '0']) => {
            if text.contains(".#") {
                d.places = None;
            }
            Some(d.code()).filter(|c| c != "0.##########")
        }
        _ => None,
    }
}
