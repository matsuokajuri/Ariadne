//! 把一页页的东西写成 PDF 的画法。

use std::collections::HashMap;
use std::f64::consts::PI;
use std::fmt::Write as _;
use std::rc::Rc;

use specular_drawpage::kurbo::{
    Affine, BezPath, ParamCurve, ParamCurveArclen, ParamCurveDeriv, PathSeg, Point, Rect,
    Shape as _, Vec2,
};

use super::super::leaves::Leaves;
use super::super::ofd::Font;
use super::super::pdf::{Id, matrix, num, nums, path};
use super::paint::{Blend, Color, Fill, Inks, Line, Picture, Tile};
use super::shapes::{Shape, closed};
use super::tree::{Doc, Drawing, Missing, Node, Thing, framed};
use super::words::{Look, Para, Story};

/// 一英寸有多少点。
const INCH: f64 = 72.0;
/// 图案里又有图案，最多多少层。
const DEEPEST: usize = 6;
/// 一份文件最多写出多少字节的画法。
const MOST: usize = 512 << 20;
/// 线再细，箭头也按这么粗的画。
const THIN: f64 = 0.014;
/// 没写行距的，按字高的几倍算。
const PITCH: f64 = 1.2;

pub struct Press {
    pub leaves: Leaves,
    pub missing: Missing,
    depth: usize,
    written: usize,
}

/// 第几张图片，黑的、白的各用什么颜色。
type Dye = (u32, [u8; 3], Option<[u8; 3]>);

/// 画一份内容时用到的。
struct Scene<'a> {
    doc: &'a Doc,
    inks: Inks,
    /// 放进去了的图片。
    images: HashMap<Dye, Option<Id>>,
    framed: HashMap<u32, (usize, usize)>,
    /// 每个文字框多大。
    boxes: HashMap<u32, [f64; 2]>,
    laid: HashMap<usize, Rc<Laid>>,
    /// 从这里的坐标，到写着画法的这一处原本的坐标。
    root: Affine,
}

/// 一种字怎么写。
#[derive(Clone)]
struct Cast {
    font: usize,
    /// 英寸。
    size: f64,
    look: Look,
}

/// 摆好了的一个字，往下是正的，英寸。
struct Glyph {
    c: char,
    cast: usize,
    at: [f64; 2],
    turn: f64,
}

/// 排好了的一篇文字，按框分开。
#[derive(Default)]
struct Laid {
    casts: Vec<Cast>,
    frames: Vec<Vec<Glyph>>,
}

/// 一行里的一个字：字、哪种写法、宽、沿路径排的挪动。
type Cell = (char, usize, f64, [f64; 3]);

impl<'a> Scene<'a> {
    fn new(doc: &'a Doc, root: Affine) -> Scene<'a> {
        let mut boxes = HashMap::new();
        for n in doc.pages.iter().flat_map(|p| &p.body) {
            n.walk(&mut |t| {
                if let Shape::Frame(size) = t.shape {
                    boxes.insert(t.id, size);
                }
            });
        }
        Scene {
            doc,
            inks: doc.inks(),
            images: HashMap::new(),
            framed: framed(&doc.stories),
            boxes,
            laid: HashMap::new(),
            root,
        }
    }

    fn fill(&self, t: &Thing) -> Option<&'a Fill> {
        self.doc.fills.get(&t.fill?)
    }

    fn line(&self, t: &Thing) -> Option<&'a Line> {
        self.doc.lines.get(&t.line?).filter(|l| l.shown())
    }

    fn rgb(&self, c: &Color) -> [u8; 3] {
        self.inks.rgb(c)
    }

    /// 一种填充只能用一种颜色时，用哪种。
    fn one(&self, f: &Fill) -> Option<[u8; 3]> {
        match f {
            Fill::Solid(c) | Fill::Dots { ink: c, .. } => Some(self.rgb(c)),
            Fill::Blend(b) => b.stops.get(b.stops.len() / 2).map(|s| self.rgb(&s.1)),
            _ => None,
        }
    }
}

fn unit(c: [u8; 3]) -> String {
    nums(&c.map(|v| f64::from(v) / 255.0))
}

impl Press {
    pub fn new() -> Press {
        Press {
            leaves: Leaves::new(),
            missing: Missing::default(),
            depth: 0,
            written: 0,
        }
    }

    /// 全部页面。给出没有颜色数据的专色有几种。
    pub fn pages(&mut self, doc: &Doc) -> usize {
        let mut s = Scene::new(doc, Affine::IDENTITY);
        for p in &doc.pages {
            let (w, h) = (p.size.width() * INCH, p.size.height() * INCH);
            s.root = Affine::new([1.0, 0.0, 0.0, -1.0, 0.0, h]);
            let base = Affine::new([INCH, 0.0, 0.0, -INCH, -p.size.x0 * INCH, p.size.y1 * INCH]);
            let mut o = String::new();
            self.nodes(&mut s, &p.body, base, &mut o);
            self.leaves.page([w, h], 1.0, &o);
        }
        s.inks.unknown.take().len()
    }

    fn nodes(&mut self, s: &mut Scene, all: &[Node], base: Affine, o: &mut String) {
        // 先写的在上面，要倒着画。
        let n = all.len();
        for i in 0..n {
            let i = if s.doc.backwards { n - 1 - i } else { i };
            match &all[i] {
                Node::Group(all) => self.nodes(s, all, base, o),
                Node::Thing(t) => self.thing(s, t, base, o),
            }
        }
    }

    fn thing(&mut self, s: &mut Scene, t: &Thing, base: Affine, o: &mut String) {
        if self.written > MOST {
            self.missing.others += 1;
            return;
        }
        let from = o.len();
        let alpha = (t.alpha * 255.0).round() as u8;
        o.push_str("q ");
        if alpha < 255 {
            let n = self.leaves.state(alpha, false);
            let _ = write!(o, "/G{n} gs ");
        }
        match &t.shape {
            Shape::Path(p) => {
                let at = t.place * p;
                if let Some(f) = s.fill(t) {
                    self.fill(s, f, &closed(&at), t.place, base, o);
                }
                if let Some(l) = s.line(t) {
                    self.line(s, l, &at, t.place, base, o);
                }
            }
            Shape::Picture(id, at, clip) => self.picture(s, t, *id, *at, clip.as_ref(), base, o),
            Shape::Words(own) if !own.is_empty() => {
                let para = Para {
                    style: t.style,
                    marks: vec![0; own.len()],
                    raw: own.clone(),
                    ..Para::default()
                };
                let story = Story {
                    frames: vec![0],
                    paras: vec![para],
                };
                let laid = self.lay(s, &story, &[None]);
                self.text(s, t, &laid, 0, base, o);
            }
            Shape::Words(_) | Shape::Frame(_) => match s.framed.get(&t.id).copied() {
                Some((story, frame)) => {
                    let laid = match s.laid.get(&story) {
                        Some(l) => Rc::clone(l),
                        None => {
                            let doc = s.doc;
                            let all = &doc.stories[story];
                            let frames = all.frames.iter();
                            let boxes: Vec<_> = frames.map(|f| s.boxes.get(f).copied()).collect();
                            let l = Rc::new(self.lay(s, all, &boxes));
                            s.laid.insert(story, Rc::clone(&l));
                            l
                        }
                    };
                    self.text(s, t, &laid, frame, base, o);
                }
                None if s.doc.version < 500 => self.missing.words += 1,
                None => {}
            },
            Shape::Embedded => self.missing.embedded += 1,
        }
        o.push_str("Q\n");
        self.written += o.len() - from;
    }

    /// `at` 在页面的坐标里，往上是正的。
    fn fill(
        &mut self,
        s: &mut Scene,
        f: &Fill,
        at: &BezPath,
        place: Affine,
        base: Affine,
        o: &mut String,
    ) {
        let area = at.bounding_box();
        if at.is_empty() || !(area.width() > 0.0 && area.height() > 0.0) {
            return;
        }
        let shape = path(at, base);
        let made = match f {
            Fill::None => return,
            Fill::Solid(_) => None,
            Fill::Blend(b) => {
                let turn = if b.turns { spin(place) } else { 0.0 };
                self.blend(s, b, at, turn, base, &shape, o);
                return;
            }
            Fill::Dots {
                id,
                tile,
                ink,
                paper,
            } => s.doc.dots.get(id).and_then(|d| {
                let p = d.colors(s.rgb(ink), s.rgb(paper));
                let picture = self.leaves.pixels(&p);
                self.tile(s, *tile, area, base, |press, w, h| {
                    let n = press.leaves.form(picture);
                    Some(format!("{} 0 0 {} 0 0 cm /X{n} Do", num(w), num(h)))
                })
            }),
            Fill::Picture { id, tile } => {
                let black = ([0; 3], Some([255; 3]));
                self.image(s, *id, black).and_then(|picture| {
                    self.tile(s, *tile, area, base, |press, w, h| {
                        let n = press.leaves.form(picture);
                        Some(format!("{} 0 0 {} 0 0 cm /X{n} Do", num(w), num(h)))
                    })
                })
            }
            Fill::Drawing { id, tile } => {
                let doc = s.doc;
                let id = *id;
                match doc.drawings.get(&id) {
                    Some(d) => {
                        self.tile(s, *tile, area, base, |press, w, h| press.cell(doc, d, w, h))
                    }
                    None => {
                        let black = ([0; 3], Some([255; 3]));
                        self.image(s, id, black).and_then(|picture| {
                            self.tile(s, *tile, area, base, |press, w, h| {
                                let n = press.leaves.form(picture);
                                Some(format!("{} 0 0 {} 0 0 cm /X{n} Do", num(w), num(h)))
                            })
                        })
                    }
                }
            }
        };
        match (made, s.one(f)) {
            (Some(n), _) => {
                let _ = write!(o, "/Pattern cs /P{n} scn {shape}f* ");
            }
            (None, Some(c)) => {
                let _ = write!(o, "{} rg {shape}f* ", unit(c));
            }
            (None, None) => self.missing.others += 1,
        }
    }

    /// 铺满：一格的内容由 `draw` 写，从左下角起，往上是正的，单位是点。
    fn tile(
        &mut self,
        s: &Scene,
        tile: Tile,
        area: Rect,
        base: Affine,
        draw: impl FnOnce(&mut Press, f64, f64) -> Option<String>,
    ) -> Option<usize> {
        let whole = [area.width(), area.height()];
        let size = [0, 1].map(|i| {
            let v = tile.size[i].abs();
            (if tile.relative { v * whole[i] } else { v }) * INCH
        });
        // 小得看不清的，铺起来没完没了。
        if self.depth >= DEEPEST || size.iter().any(|v| !(1.0..1e5).contains(v)) {
            return None;
        }
        self.depth += 1;
        let body = draw(self, size[0], size[1]);
        self.depth -= 1;
        let body = body?;
        self.written += body.len();
        let corner = Affine::translate((
            area.x0 + tile.off[0] * size[0] / INCH,
            area.y0 + tile.off[1] * size[1] / INCH,
        ));
        let m = s.root * base * corner * Affine::scale(1.0 / INCH);
        let [w, h] = size.map(num);
        let dict = format!(
            "/PatternType 1/PaintType 1/TilingType 1/BBox[0 0 {w} {h}]/XStep {w}/YStep {h}\
             /Matrix[{}]/Resources {} 0 R",
            matrix(m),
            self.leaves.shared()
        );
        let id = self.leaves.pdf().stream(&dict, body.as_bytes());
        Some(self.leaves.pattern(id))
    }

    /// 矢量小图画满一格。
    fn cell(&mut self, doc: &Doc, d: &Drawing, w: f64, h: f64) -> Option<String> {
        let size = d.size.filter(|r| r.width() > 0.0 && r.height() > 0.0)?;
        let base = Affine::scale_non_uniform(w / size.width(), h / size.height())
            * Affine::translate((-size.x0, -size.y0));
        let doc = d.own.as_deref().unwrap_or(doc);
        let mut s = Scene::new(doc, Affine::IDENTITY);
        let mut o = String::new();
        self.nodes(&mut s, &d.body, base, &mut o);
        Some(o)
    }

    #[expect(clippy::too_many_arguments, reason = "一处用到，拆开更难懂")]
    fn blend(
        &mut self,
        s: &Scene,
        b: &Blend,
        at: &BezPath,
        turn: f64,
        base: Affine,
        shape: &str,
        o: &mut String,
    ) {
        let mut stops: Vec<(f64, [f64; 3])> = (b.stops.iter())
            .map(|(at, c)| (*at, s.rgb(c).map(|v| f64::from(v) / 255.0)))
            .collect();
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        let ([(_, first), ..], Some((_, last))) = (&stops[..], stops.last()) else {
            return;
        };
        let (first, last) = (*first, *last);
        // 只有两种颜色的，可以另外说正中间的颜色在哪儿。
        if stops.len() == 2 && b.middle > 0.0 && b.middle < 1.0 && (b.middle - 0.5).abs() > 1e-3 {
            let mixed = [0, 1, 2].map(|i| f64::midpoint(first[i], last[i]));
            stops.insert(1, (b.middle, mixed));
        }
        if stops.len() == 1 {
            let _ = write!(o, "{} rg {shape}f* ", nums(&first));
            return;
        }
        // 跟着东西转的，在转正了的方向上算。
        let turned = Affine::rotate(turn);
        let area = (turned.inverse() * at).bounding_box();
        let (w, h) = (area.width(), area.height());
        let place = s.root * base * turned;
        let edge = 1.0 - 2.0 * (b.edge / 100.0).clamp(0.0, 0.49);
        let c = area.center();
        let off = c + Vec2::new(b.off[0] * w, b.off[1] * h);
        let (sin, cos) = b.angle.sin_cos();
        let far = |p: Point| {
            let corners = [(area.x0, area.y0), (area.x1, area.y1)];
            let corners = corners.map(|(x, y)| Vec2::new((x - p.x).abs(), (y - p.y).abs()));
            Vec2::new(
                corners[0].x.max(corners[1].x),
                corners[0].y.max(corners[1].y),
            )
        };
        let smooth = |kind: &str| {
            format!(
                "<</PatternType 2/Matrix[{}]/Shading<<{kind}/ColorSpace/DeviceRGB/Function {}\
                 /Extend[true true]>>>>",
                matrix(place * Affine::scale(1.0 / INCH)),
                steps(&stops)
            )
        };
        let made = match b.kind {
            // 从中间往外，外面是第一种颜色。
            2 => {
                let r = far(off).hypot() * edge * INCH;
                let (x, y) = (off.x * INCH, off.y * INCH);
                let ends = nums(&[x, y, r, x, y, 0.0]);
                self.leaves
                    .pdf()
                    .add(smooth(&format!("/ShadingType 3/Coords[{ends}]")))
            }
            3 | 4 => {
                let mesh = if b.kind == 3 {
                    cone(off, far(off).hypot() * 1.01, b.angle, edge, &stops)
                } else {
                    let (sin, cos) = (sin.abs(), cos.abs());
                    let half = Vec2::new(w * cos + h * sin, w * sin + h * cos) / 2.0 * edge;
                    rings(off, half, b.angle, &stops)
                };
                // 网格外面没有颜色，先涂上最外面的那种。
                let _ = write!(o, "{} rg {shape}f* ", nums(&first));
                let Some((dict, data)) = mesh.write() else {
                    return;
                };
                let id = self.leaves.pdf().stream(&dict, &data);
                self.leaves.pdf().add(format!(
                    "<</PatternType 2/Matrix[{}]/Shading {id} 0 R>>",
                    matrix(place * Affine::scale(1.0 / INCH))
                ))
            }
            _ => {
                let long = ((w * cos).abs() + (h * sin).abs()) / 2.0 * edge;
                let d = Vec2::new(cos, sin) * long;
                let (from, to) = (c - d, c + d);
                let ends = nums(&[from.x, from.y, to.x, to.y].map(|v| v * INCH));
                self.leaves
                    .pdf()
                    .add(smooth(&format!("/ShadingType 2/Coords[{ends}]")))
            }
        };
        let n = self.leaves.pattern(made);
        let _ = write!(o, "/Pattern cs /P{n} scn {shape}f* ");
    }

    fn line(
        &mut self,
        s: &Scene,
        l: &Line,
        at: &BezPath,
        place: Affine,
        base: Affine,
        o: &mut String,
    ) {
        let mut wide = l.width.abs() * if l.stretch > 0.0 { l.stretch } else { 1.0 };
        if l.kind & 0x20 != 0 {
            let [a, b, c, d, ..] = place.as_coeffs();
            wide *= a.hypot(b).max(c.hypot(d));
        }
        let color = unit(s.rgb(&l.color));
        let _ = write!(
            o,
            "{color} RG {} w {} J {} j 10 M ",
            num(wide * INCH),
            l.cap.min(2),
            l.join.min(2)
        );
        if l.kind & 4 != 0 && l.dashes.iter().any(|d| *d > 0.0) {
            let all: Vec<f64> = (l.dashes.iter())
                .map(|d| d * wide.max(THIN / 4.0) * INCH)
                .collect();
            let _ = write!(o, "[{}] 0 d ", nums(&all));
        }
        let heads = l.arrows.map(|id| s.doc.arrows.get(&id));
        if heads.iter().all(Option::is_none) {
            let _ = write!(o, "{}S ", path(at, base));
            return;
        }
        let size = 2.0 * wide.max(THIN);
        let mut tips = String::new();
        for part in parts(at) {
            let part = tip(part, heads, size, &mut tips, base);
            let _ = write!(o, "{}S ", path(&part, base));
        }
        if !tips.is_empty() {
            let _ = write!(o, "{color} rg {tips}");
        }
    }

    /// 放进去的一张图。`inks`：只有黑白两种的，黑的和白的各用什么颜色。
    fn image(&mut self, s: &mut Scene, id: u32, inks: ([u8; 3], Option<[u8; 3]>)) -> Option<Id> {
        let picture = s.doc.pictures.get(&id)?;
        let plain = matches!(picture, Picture::Raw(r) if r.plain());
        let (ink, paper) = if plain { inks } else { ([0; 3], None) };
        let key = (id, ink, paper);
        if let Some(known) = s.images.get(&key) {
            return *known;
        }
        let made = match picture {
            Picture::File(b) => self.leaves.picture(b),
            Picture::Raw(r) => {
                let p = r.colors(&s.inks, ink, paper);
                p.map(|p| self.leaves.pixels(&p))
            }
        };
        s.images.insert(key, made);
        made
    }

    #[expect(clippy::too_many_arguments, reason = "一张图片就有这么几样")]
    fn picture(
        &mut self,
        s: &mut Scene,
        t: &Thing,
        id: u32,
        at: Rect,
        clip: Option<&BezPath>,
        base: Affine,
        o: &mut String,
    ) {
        let line = s.line(t);
        let ink = line.map_or([0; 3], |l| s.rgb(&l.color));
        let paper = s.fill(t).and_then(|f| s.one(f));
        let Some(made) = self.image(s, id, (ink, paper)) else {
            self.missing.others += 1;
            return;
        };
        let m = base * t.place;
        o.push_str("q ");
        if let Some(clip) = clip {
            let _ = write!(o, "{}W* n ", path(clip, m));
        }
        let n = self.leaves.form(made);
        let to = m
            * Affine::translate((at.x0, at.y0))
            * Affine::scale_non_uniform(at.width(), at.height());
        let _ = write!(o, "{} cm /X{n} Do Q ", matrix(to));
        let plain = matches!(s.doc.pictures.get(&id), Some(Picture::Raw(r)) if r.plain());
        if let Some(l) = line.filter(|_| !plain) {
            let edge = clip.cloned().unwrap_or_else(|| at.to_path(1e-6));
            self.line(s, l, &(t.place * &edge), t.place, base, o);
        }
    }

    fn cast(&mut self, look: Look) -> Cast {
        let name = look.font.clone().unwrap_or_else(|| "Arial".to_owned());
        let bold = look.bold.unwrap_or(false);
        let italic = look.italic.unwrap_or(false);
        let key = format!("{name}/{bold}/{italic}");
        let font = self
            .leaves
            .font(&key, || Font::new(None, &name, "", bold, italic));
        let size = look.size.filter(|s| (1e-4..100.0).contains(s));
        Cast {
            font,
            size: size.unwrap_or(24.0 / INCH),
            look,
        }
    }

    /// 排一篇文字。`boxes`：每个框多大；没有大小的是美术字，不换行。
    fn lay(&mut self, s: &Scene, story: &Story, boxes: &[Option<[f64; 2]>]) -> Laid {
        let mut laid = Laid::default();
        laid.frames.resize_with(boxes.len().max(1), Vec::new);
        // 排到第几个框，上一行的底线在哪儿。
        let (mut frame, mut y) = (0, 0.0);
        let mut fresh = true;
        for para in &story.paras {
            let base = para.base.clone().over(&s.doc.words.look(para.style));
            let look = |key: u8| {
                let own = para.looks.get(&key).cloned().unwrap_or_default();
                own.over(&base)
            };
            let letters = para.letters(&look);
            let mut known: HashMap<u8, usize> = HashMap::new();
            let mut cells: Vec<Cell> = Vec::with_capacity(letters.len());
            for (c, key, shift) in letters {
                let cast = *known.entry(key).or_insert_with(|| {
                    laid.casts.push(self.cast(look(key)));
                    laid.casts.len() - 1
                });
                let k = &laid.casts[cast];
                let wide = match c {
                    '\t' => k.size * 2.0,
                    c if c < ' ' => 0.0,
                    c => self.leaves.wide(k.font, c) * k.size,
                };
                cells.push((c, cast, wide, shift));
            }
            let empty = base.size.unwrap_or(24.0 / INCH);
            let spacing = base.spacing.unwrap_or([1.0, 0.0, 0.0]);
            let gap = |v: f64, size: f64| if v < 0.0 { -v } else { v * size * PITCH };
            let [left, first, right] = base.indent.unwrap_or_default();
            let align = base.align.unwrap_or(1);
            let mut opening = true;
            for hard in cells.split(|c| matches!(c.0, '\r' | '\n' | '\u{B}' | '\u{2028}')) {
                let mut rest = hard;
                loop {
                    let start = left + if opening { first } else { 0.0 };
                    let room = (boxes.get(frame).copied().flatten())
                        .map(|b| (b[0] - start - right).max(empty));
                    let n = room.map_or(rest.len(), |w| fit(rest, w));
                    let (now, later) = rest.split_at(n);
                    let size = (now.iter().map(|c| laid.casts[c.1].size)).fold(0.0, f64::max);
                    let size = if size > 0.0 { size } else { empty };
                    let pitch = match spacing[0] {
                        0.0 => size * PITCH,
                        v => gap(v, size),
                    };
                    let framed = boxes.get(frame).copied().flatten();
                    if fresh {
                        // 框里头一行，字要整个在框里；美术字的原点就在底线上。
                        y = if framed.is_some() { size * 0.9 } else { 0.0 };
                    } else {
                        y += pitch + if opening { gap(spacing[1], size) } else { 0.0 };
                    }
                    fresh = false;
                    if framed.is_some_and(|b| b[1] > 0.0 && y > b[1] + size * 0.3) {
                        frame += 1;
                        fresh = true;
                        // 后面没有框了，剩下的本来就看不见。
                        if frame >= boxes.len() {
                            return laid;
                        }
                        continue;
                    }
                    line_up(now, start, room, align, later.is_empty(), |i, x, more| {
                        let (c, cast, _, shift) = now[i];
                        let k = &laid.casts[cast];
                        let own = k.look.shift;
                        laid.frames[frame].push(Glyph {
                            c,
                            cast,
                            at: [
                                x + (shift[0] + own[0]) * k.size,
                                y - (shift[1] + own[1]) * k.size,
                            ],
                            turn: shift[2] + k.look.turn.unwrap_or(0.0) + more,
                        });
                    });
                    opening = false;
                    rest = later;
                    if rest.is_empty() {
                        break;
                    }
                }
            }
            y += gap(spacing[2], empty);
        }
        laid
    }

    fn text(
        &mut self,
        s: &Scene,
        t: &Thing,
        laid: &Laid,
        frame: usize,
        base: Affine,
        o: &mut String,
    ) {
        let Some(all) = laid.frames.get(frame) else {
            return;
        };
        let m = base * t.place * Affine::scale_non_uniform(1.0 / INCH, -1.0 / INCH);
        let _ = write!(o, "{} cm ", matrix(m));
        let mut last = None;
        for g in all.iter().filter(|g| !g.c.is_control()) {
            let k = &laid.casts[g.cast];
            if last != Some(g.cast) {
                last = Some(g.cast);
                let fill = k.look.fill.or(t.fill).and_then(|id| s.doc.fills.get(&id));
                let line = k.look.line.or(t.line).and_then(|id| s.doc.lines.get(&id));
                let color = match fill {
                    None => [0; 3],
                    Some(Fill::None) => match line.filter(|l| l.shown()) {
                        // 只描边的字，按描边的颜色写。
                        Some(l) => s.rgb(&l.color),
                        None => {
                            last = None;
                            continue;
                        }
                    },
                    Some(f) => s.one(f).unwrap_or([0; 3]),
                };
                let _ = write!(o, "{} rg ", unit(color));
            }
            let (at, size) = (g.at.map(|v| v * INCH), k.size * INCH);
            if g.turn == 0.0 {
                o.push_str("BT ");
                self.leaves.letter(k.font, g.c, size, at, o);
                o.push_str("ET ");
            } else {
                let turn = Affine::translate((at[0], at[1])) * Affine::rotate(-g.turn);
                let _ = write!(o, "q {} cm BT ", matrix(turn));
                self.leaves.letter(k.font, g.c, size, [0.0; 2], o);
                o.push_str("ET Q ");
            }
        }
    }
}

/// 这么宽能放几个字，至少一个。
fn fit(all: &[Cell], room: f64) -> usize {
    let east = |c: char| u32::from(c) > 0x2E80;
    let (mut x, mut good) = (0.0, 0);
    for (i, (c, _, wide, _)) in all.iter().enumerate() {
        // 汉字之间都能断开，标点不能放在一行开头。
        let stop = "\u{3001}\u{3002}\u{FF0C}\u{FF01}\u{FF1F}\u{FF1A}\u{FF1B}\u{FF09}\u{300D}\u{300F}\u{300B}\u{201D}";
        if i > 0 && (east(*c) || east(all[i - 1].0)) && !stop.contains(*c) {
            good = i;
        }
        x += wide;
        if x > room + 1e-6 && *c != ' ' {
            return if good > 0 { good } else { i.max(1) };
        }
        if matches!(c, ' ' | '-' | '\t') {
            good = i + 1;
        }
    }
    all.len()
}

/// 一行里每个字的左边在哪儿。
fn line_up(
    now: &[Cell],
    start: f64,
    room: Option<f64>,
    align: u32,
    last: bool,
    mut put: impl FnMut(usize, f64, f64),
) {
    let ink = now.iter().rposition(|c| c.0 != ' ').map_or(0, |i| i + 1);
    let wide: f64 = now[..ink].iter().map(|c| c.2).sum();
    let free = room.map_or(-wide, |r| r - wide);
    let mut x = start;
    let mut more = [0.0; 2];
    match align {
        2 => x += free / 2.0,
        3 => x += free,
        4 | 5 if room.is_some() && free > 0.0 && (align == 5 || !last) => {
            let gaps = now[..ink].iter().filter(|c| c.0 == ' ').count();
            if gaps > 0 {
                more[0] = free / gaps as f64;
            } else if ink > 1 {
                more[1] = free / (ink - 1) as f64;
            }
        }
        _ => {}
    }
    for (i, c) in now.iter().enumerate() {
        put(i, x, 0.0);
        x += c.2 + more[1] + if c.0 == ' ' { more[0] } else { 0.0 };
    }
}

/// 东西转了多少。
fn spin(m: Affine) -> f64 {
    let [a, b, ..] = m.as_coeffs();
    b.atan2(a)
}

/// 几种颜色慢慢过渡，写成 PDF 的函数。
fn steps(stops: &[(f64, [f64; 3])]) -> String {
    let part = |a: &(f64, [f64; 3]), b: &(f64, [f64; 3])| {
        format!(
            "<</FunctionType 2/Domain[0 1]/C0[{}]/C1[{}]/N 1>>",
            nums(&a.1),
            nums(&b.1)
        )
    };
    let mut all = stops.to_vec();
    let ends = (all[0].1, all[all.len() - 1].1);
    if all[0].0 > 0.0 {
        all.insert(0, (0.0, ends.0));
    }
    if all[all.len() - 1].0 < 1.0 {
        all.push((1.0, ends.1));
    }
    let parts: String = all.windows(2).map(|w| part(&w[0], &w[1])).collect();
    let n = all.len() - 1;
    let inner: Vec<f64> = all[1..n].iter().map(|s| s.0).collect();
    format!(
        "<</FunctionType 3/Domain[0 1]/Functions[{parts}]/Bounds[{}]/Encode[{}]>>",
        nums(&inner),
        "0 1 ".repeat(n)
    )
}

fn mix(stops: &[(f64, [f64; 3])], t: f64) -> [f64; 3] {
    let i = stops.iter().position(|s| s.0 >= t);
    match i {
        None => stops[stops.len() - 1].1,
        Some(0) => stops[0].1,
        Some(i) => {
            let (a, b) = (stops[i - 1], stops[i]);
            let k = (t - a.0) / (b.0 - a.0).max(1e-9);
            [0, 1, 2].map(|c| a.1[c] + (b.1[c] - a.1[c]) * k)
        }
    }
}

/// 一片片三角形，角上各有颜色。
#[derive(Default)]
struct Mesh(Vec<(Point, [f64; 3])>);

impl Mesh {
    fn write(&self) -> Option<(String, Vec<u8>)> {
        let first = self.0.first()?.0;
        let all = (self.0.iter()).fold(Rect::from_points(first, first), |r, p| r.union_pt(p.0));
        let part = |v: f64, a: f64, b: f64| ((v - a) / (b - a).max(1e-9) * 65535.0) as u16;
        let mut data = Vec::with_capacity(self.0.len() * 8);
        for (at, c) in &self.0 {
            data.push(0);
            data.extend(part(at.x, all.x0, all.x1).to_be_bytes());
            data.extend(part(at.y, all.y0, all.y1).to_be_bytes());
            data.extend(c.map(|v| (v * 255.0).round() as u8));
        }
        let ends = [all.x0, all.x1, all.y0, all.y1].map(|v| v * INCH);
        let dict = format!(
            "/ShadingType 4/ColorSpace/DeviceRGB/BitsPerCoordinate 16/BitsPerComponent 8\
             /BitsPerFlag 8/Decode[{} 0 1 0 1 0 1]",
            nums(&ends)
        );
        Some((dict, data))
    }
}

/// 绕着一点转的渐变：两边对称，`angle` 那边是最后一种颜色。
fn cone(c: Point, r: f64, angle: f64, edge: f64, stops: &[(f64, [f64; 3])]) -> Mesh {
    const N: i32 = 180;
    let mut m = Mesh::default();
    let color = |i: i32| {
        let t = f64::from((i - N / 2).abs()) / f64::from(N / 2);
        mix(stops, ((1.0 - t - 0.5) / edge + 0.5).clamp(0.0, 1.0))
    };
    let at = |i: i32| {
        let a = angle + PI * f64::from(2 * i - N) / f64::from(N);
        c + Vec2::from_angle(a) * r * 1.01
    };
    for i in 0..N {
        let (a, b) = (color(i), color(i + 1));
        let mid = [0, 1, 2].map(|k| f64::midpoint(a[k], b[k]));
        m.0.extend([(c, mid), (at(i), a), (at(i + 1), b)]);
    }
    m
}

/// 一圈圈方的渐变，最外面是第一种颜色。
fn rings(c: Point, half: Vec2, angle: f64, stops: &[(f64, [f64; 3])]) -> Mesh {
    let mut m = Mesh::default();
    let place = Affine::translate(c.to_vec2()) * Affine::rotate(angle);
    let corner = |i: usize, t: f64| {
        let (x, y) = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)][i % 4];
        place * Point::new(x * half.x * (1.0 - t), y * half.y * (1.0 - t))
    };
    for w in stops.windows(2) {
        let ((s, a), (t, b)) = (w[0], w[1]);
        for i in 0..4 {
            let (p, q) = ((corner(i, s), a), (corner(i + 1, s), a));
            let (u, v) = ((corner(i, t), b), (corner(i + 1, t), b));
            m.0.extend([p, q, v, p, v, u]);
        }
    }
    m
}

/// 分成一条条不断开的。
fn parts(p: &BezPath) -> Vec<BezPath> {
    let mut all: Vec<BezPath> = Vec::new();
    for e in p.elements() {
        match (e, all.last_mut()) {
            (specular_drawpage::kurbo::PathEl::MoveTo(_), _) | (_, None) => {
                all.push(BezPath::from_vec(vec![*e]));
            }
            (e, Some(p)) => p.push(*e),
        }
    }
    all
}

/// 两头加上箭头，线往里缩一点，免得从尖上露出来。
fn tip(
    p: BezPath,
    heads: [Option<&BezPath>; 2],
    size: f64,
    tips: &mut String,
    base: Affine,
) -> BezPath {
    let mut segs: Vec<PathSeg> = p.segments().collect();
    let shut = matches!(
        p.elements().last(),
        Some(specular_drawpage::kurbo::PathEl::ClosePath)
    );
    if shut || segs.is_empty() {
        return p;
    }
    for (end, head) in heads.into_iter().enumerate() {
        let Some(head) = head.filter(|h| !h.is_empty()) else {
            continue;
        };
        let i = if end == 0 { 0 } else { segs.len() - 1 };
        let seg = segs[i];
        let (at, out) = match end {
            0 => (seg.eval(0.0), -heading(seg, 0.0)),
            _ => (seg.eval(1.0), heading(seg, 1.0)),
        };
        // 箭头自己的坐标里，尖朝上，尖在线的一头。
        let area = head.bounding_box();
        let flip = if end == 0 { 1.0 } else { -1.0 };
        let turn = Affine::rotate(out.atan2() - PI / 2.0);
        let m = Affine::translate(at.to_vec2())
            * turn
            * Affine::scale_non_uniform(size * flip, size)
            * Affine::translate((0.0, -area.y1));
        let _ = write!(tips, "{}f ", path(&(m * head), base));
        let long = seg.arclen(1e-4);
        let cut = (area.height() * size / 2.0).min(long * 0.9);
        if long > 0.0 {
            segs[i] = match end {
                0 => seg.subsegment(seg.inv_arclen(cut, 1e-4)..1.0),
                _ => seg.subsegment(0.0..seg.inv_arclen(long - cut, 1e-4)),
            };
        }
    }
    BezPath::from_path_segments(segs.into_iter())
}

/// 走到这儿时朝哪边，长度是一。
fn heading(s: PathSeg, t: f64) -> Vec2 {
    let near = |a: f64, b: f64| s.eval(b) - s.eval(a);
    let d = match s {
        PathSeg::Line(l) => l.p1 - l.p0,
        PathSeg::Quad(q) => q.deriv().eval(t).to_vec2(),
        PathSeg::Cubic(c) => c.deriv().eval(t).to_vec2(),
    };
    // 控制点和端点重合的，看旁边一点。
    let d = if d.hypot() > 1e-9 {
        d
    } else if t < 0.5 {
        near(0.0, 0.01)
    } else {
        near(0.99, 1.0)
    };
    if d.hypot() > 0.0 {
        d.normalize()
    } else {
        Vec2::new(1.0, 0.0)
    }
}
