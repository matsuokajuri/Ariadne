//! 把读出来的图形放到纸上，变成图纸查看器认的样子，单位是毫米。

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use specular_decode::drawing::specular_vector::kurbo::{
    self, Affine, BezPath, Point, Rect, Shape as _, Vec2,
};
use specular_decode::drawing::specular_vector::scene::{
    Color, Dash, FontSpec, Generated, HAlign, Item, Layer, Linetype, Paragraph, Picture, Shape,
    Sheet, SheetKind, SheetUnits, Span, TextBlock, Units, VAlign, VectorScene,
};

use super::cut;
use super::whip::{Bitmap, Cap, Drawing, Hatch, Join, Look, Mark, Stop, What, Words};
use super::{Put, pixels};
use crate::partial;

/// 屏幕上的一个像素在纸上多大，毫米。
const PIXEL: f64 = 25.4 / 96.0;
/// 没说纸有多大的，长的一边当成这么长，毫米。
const LONG: f64 = 420.0;
/// 这么粗的线（毫米）要画对两头和拐角。
const THICK: f64 = 0.8;

pub struct Paper {
    pub size: (f64, f64),
    pub clip: Option<Rect>,
    pub color: [u8; 3],
    /// 说得准：超出纸的不画。
    pub exact: bool,
}

impl Paper {
    /// 流里自己说的纸。
    pub fn told(d: &Drawing) -> Option<Paper> {
        let p = d.plot.as_ref().filter(|p| p.show)?;
        let k = if p.inches { 25.4 } else { 1.0 };
        Some(Paper {
            size: (p.size.0 * k, p.size.1 * k),
            clip: None,
            color: d.background.map_or([255; 3], |[r, g, b, _]| [r, g, b]),
            exact: false,
        })
    }
}

/// 一张图纸。
pub struct Leaf {
    pub name: String,
    /// 从下往上。
    pub parts: Vec<Layered>,
    pub paper: Option<Paper>,
}

pub enum Layered {
    Drawing(Drawing, Option<Put>),
    Picture(pixels::Rgba, Put),
}

/// 一点点攒起来的整份图纸。
#[derive(Default)]
pub struct Scene {
    sheets: Vec<Sheet>,
    layers: Vec<Layer>,
    named: HashMap<String, u32>,
    linetypes: Vec<(Look, Linetype)>,
    fonts: Vec<FontSpec>,
    /// 没显示的图片、图形不全的流、没显示的页。
    pub pictures: usize,
    pub objects: usize,
    pub pages: usize,
    full: bool,
    cut: bool,
    pub notes: Vec<String>,
}

impl Scene {
    pub fn is_empty(&self) -> bool {
        self.sheets.is_empty()
    }

    pub fn lack(&mut self, n: usize, say: impl FnOnce(usize) -> String) {
        if n > 0 {
            self.notes.push(say(n));
        }
    }

    pub fn finish(mut self) -> VectorScene {
        let (pictures, objects, pages) = (self.pictures, self.objects, self.pages);
        self.lack(pictures, |n| tf!("{n} 张图片未显示", n));
        self.lack(pages, |n| tf!("{n} 页无法读取", n));
        self.lack(objects, |_| t!("部分图形未显示").to_owned());
        self.lack(self.full.into(), |_| {
            t!("内容过多，仅显示一部分").to_owned()
        });
        self.lack(self.cut.into(), |_| {
            t!("文件不完整，末尾数据缺失").to_owned()
        });
        VectorScene {
            format: "DWF".into(),
            version: String::new(),
            release: None,
            units: Units { code: 4 },
            layers: self.layers,
            linetypes: self.linetypes.into_iter().map(|l| l.1).collect(),
            fonts: self.fonts,
            sheets: self.sheets,
            counts: Vec::new(),
            warnings: self.notes.into_iter().map(partial::own).collect(),
            lineweight_display: true,
            point_mode: 0,
            point_size: 0.0,
            codepage: None,
            dot_radius: 0.0,
            plot: None,
            layout: None,
            layer_opacity: Vec::new(),
            pcb: None,
            survey: None,
        }
    }

    pub fn add(&mut self, leaf: Leaf) {
        let parts = leaf.parts.iter();
        let whole = parts
            .filter_map(|p| match p {
                Layered::Drawing(d, _) => extent(d),
                Layered::Picture(..) => None,
            })
            .reduce(|a, b| a.union(b));
        // 没有纸的，照图形的大小定一张。
        let told = leaf.paper.is_some();
        let paper = leaf.paper.unwrap_or_else(|| {
            let r = whole.unwrap_or(Rect::new(0.0, 0.0, LONG, LONG * 0.7));
            let k = LONG / r.width().max(r.height()).max(1e-9);
            let ground = leaf.parts.iter().find_map(|p| match p {
                Layered::Drawing(d, _) => d.background,
                Layered::Picture(..) => None,
            });
            Paper {
                size: ((r.width() * k).max(1.0), (r.height() * k).max(1.0)),
                clip: None,
                color: ground.map_or([255; 3], |[r, g, b, _]| [r, g, b]),
                exact: false,
            }
        });
        let mut size = paper.size;
        if !paper.exact
            && let Some(Layered::Drawing(d, None)) = leaf.parts.first()
            && let Some(b) = own_place(d).and_then(|to| Some(to.transform_rect_bbox(extent(d)?)))
        {
            // 说的方向和图形对不上的，纸横过来放。
            let fits = |w: f64, h: f64| b.x1 <= w * 1.02 && b.y1 <= h * 1.02;
            if !fits(size.0, size.1) && fits(size.1, size.0) {
                size = (size.1, size.0);
            }
        }
        let sheet = Rect::from_origin_size(Point::ZERO, size);
        let n = self.sheets.len() as u32 + 1;
        let mut out = if leaf.name.is_empty() {
            Sheet::generated(Generated::Page(n), SheetKind::Layout)
        } else {
            Sheet::new(leaf.name, SheetKind::Layout)
        };
        if paper.color != [255; 3] {
            let [r, g, b] = paper.color;
            let layer = self.layer("0", None);
            out.items.push(Item {
                layer,
                outer: layer,
                color: Color::Rgb(r, g, b),
                shape: Shape::Fill {
                    path: sheet.to_path(0.1),
                    even_odd: false,
                },
            });
        }
        for p in leaf.parts {
            match p {
                Layered::Drawing(d, put) => {
                    let place = put.as_ref().map_or_else(|| own_place(&d), |p| p.to);
                    let to = checked(place, extent(&d), sheet);
                    let clip = (paper.exact).then(|| {
                        let own = put.as_ref().and_then(|p| p.clip);
                        let all = [paper.clip, own].into_iter().flatten();
                        all.fold(sheet, |a, b| a.intersect(b))
                    });
                    let links = d.links.iter();
                    out.links.extend(
                        links.map(|(to_where, at)| {
                            (to.transform_rect_bbox(*at), to_where.to_string())
                        }),
                    );
                    self.drawing(d, to, clip.filter(|c| c.area() > 0.0), &mut out.items);
                }
                Layered::Picture(p, put) => self.picture(p, &put, sheet, &mut out.items),
            }
        }
        out.paper = Some(sheet);
        out.extents = Some(sheet);
        if told {
            out.units = Some(SheetUnits {
                code: 4,
                ..SheetUnits::default()
            });
        }
        self.sheets.push(out);
    }

    fn layer(&mut self, name: &str, number: Option<i64>) -> u32 {
        let key = number.map_or_else(|| name.to_owned(), |n| format!("\u{1}{n}"));
        if let Some(i) = self.named.get(&key) {
            return *i;
        }
        let i = self.layers.len() as u32;
        let made = number.map(|n| Generated::Layer(n.clamp(0, 1 << 30) as u32));
        self.layers.push(Layer {
            name: made.map_or_else(|| name.to_owned(), Generated::english),
            generated: made,
            color: Color::Foreground,
            linetype: None,
            lineweight: 0,
            on: true,
            frozen: false,
            plot: true,
            items: 0,
        });
        self.named.insert(key, i);
        i
    }

    fn drawing(&mut self, d: Drawing, to: Affine, clip: Option<Rect>, out: &mut Vec<Item>) {
        self.pictures += d.pictures;
        self.full |= d.full;
        self.cut |= d.stop == Some(Stop::Cut);
        self.objects += usize::from(d.stop.is_some_and(|s| s != Stop::Cut));
        let layers: Vec<u32> = d
            .layers
            .iter()
            .map(|(n, name)| match (*n, name.trim()) {
                (-1, _) => self.layer("0", None),
                (n, "") => self.layer("", Some(n)),
                (_, name) => self.layer(name, None),
            })
            .collect();
        let k = to.determinant().abs().sqrt();
        let mut fonts = HashMap::new();
        for m in d.marks {
            let layer = layers[m.layer];
            let before = out.len();
            for (color, shape) in self.shapes(m, to, k, clip, &mut fonts) {
                out.push(Item {
                    layer,
                    outer: layer,
                    color,
                    shape,
                });
            }
            let l = &mut self.layers[layer as usize];
            l.items += (out.len() - before) as u64;
            // 图层自己没有颜色，用它第一个图形的。
            if l.color == Color::Foreground
                && let Some(i) = out.get(before)
            {
                l.color = i.color;
            }
        }
    }

    fn shapes(
        &mut self,
        m: Mark,
        to: Affine,
        k: f64,
        clip: Option<Rect>,
        fonts: &mut HashMap<*const super::whip::Font, u32>,
    ) -> Vec<(Color, Shape)> {
        let [r, g, b, a] = m.color.unwrap_or([0, 0, 0, 255]);
        let color = |a: u8| match a {
            255 => Color::Rgb(r, g, b),
            a => Color::Rgba(r, g, b, a),
        };
        let shape = match m.what {
            What::Line { path, weight, look } => {
                let Some(path) = trimmed(to * path, clip, weight * k / 2.0, false) else {
                    return Vec::new();
                };
                self.line(path, weight * k, &look, k)
            }
            What::Area {
                path,
                even_odd,
                hatch,
                repeat,
            } => {
                let Some(path) = trimmed(to * path, clip, 0.0, true) else {
                    return Vec::new();
                };
                let a = match hatch {
                    Hatch::Solid => a,
                    Hatch::Half => a / 2,
                    Hatch::Quarter => a / 4,
                    Hatch::Lines(one, two) => {
                        let gap = gap(repeat, k);
                        let all = [Some(one), two].into_iter().flatten();
                        let line = |t: i32| {
                            let path = cut::ruled(&path, f64::from(t), gap);
                            (color(a), stroke(path, 0.0))
                        };
                        return all.map(line).collect();
                    }
                };
                return vec![(color(a), Shape::Fill { path, even_odd })];
            }
            What::Text(w) => {
                let font = *fonts
                    .entry(Rc::as_ptr(&w.font))
                    .or_insert_with(|| self.font(&w));
                let block = text(&w, to, font);
                if clip.is_some_and(|c| !c.contains(block.transform * Point::ZERO)) {
                    return Vec::new();
                }
                Shape::Text(Box::new(block))
            }
            What::Picture(p, at) => {
                let pixels = match &*p {
                    Bitmap::File(b) => {
                        let p = pixels::decode_rgba("picture", b);
                        p.map(|p| (p.w, p.h, p.data))
                    }
                    Bitmap::Rgba(w, h, d) => Some((*w, *h, d.clone())),
                };
                if pixels.is_none() {
                    self.pictures += 1;
                    return Vec::new();
                }
                let picture = Picture::default();
                picture.fill(pixels);
                framed(picture, to * upright(at), a)
            }
        };
        vec![(color(a), shape)]
    }

    /// 一条线：细的交给查看器，粗的画出轮廓，两头和拐角才对。
    fn line(&mut self, path: BezPath, mm: f64, look: &Look, k: f64) -> Shape {
        let dash = (!look.dashes.is_empty()).then(|| {
            let round: f64 = look.dashes.iter().sum();
            let scale = match look.scale {
                s if s > 0.0 => s * k / round,
                s if s < 0.0 => -s * PIXEL / round,
                _ => PIXEL,
            };
            (self.linetype(look), scale)
        });
        if mm < THICK {
            let dash = dash.map(|(linetype, scale)| Dash { linetype, scale });
            let weight = weight(mm);
            return Shape::Stroke { path, weight, dash };
        }
        let cap = match look.cap {
            Cap::Butt => kurbo::Cap::Butt,
            Cap::Square => kurbo::Cap::Square,
            Cap::Round => kurbo::Cap::Round,
        };
        let join = match look.join {
            Join::Miter => kurbo::Join::Miter,
            Join::Bevel => kurbo::Join::Bevel,
            Join::Round => kurbo::Join::Round,
        };
        let mut pen = kurbo::Stroke::new(mm).with_caps(cap).with_join(join);
        if let Some((_, scale)) = dash {
            pen = pen.with_dashes(0.0, look.dashes.iter().map(|d| d * scale));
        }
        Shape::Fill {
            path: kurbo::stroke(path, &pen, &kurbo::StrokeOpts::default(), 0.01),
            even_odd: false,
        }
    }

    fn linetype(&mut self, look: &Look) -> u32 {
        let same = |l: &&(Look, Linetype)| l.0.dashes == look.dashes;
        if let Some(i) = self.linetypes.iter().position(|l| same(&l)) {
            return i as u32;
        }
        let signed = |(i, d): (usize, &f64)| if i % 2 == 0 { *d } else { -d };
        let own = Linetype {
            name: String::new(),
            description: String::new(),
            pattern: look.dashes.iter().enumerate().map(signed).collect(),
        };
        self.linetypes.push((look.clone(), own));
        self.linetypes.len() as u32 - 1
    }

    fn font(&mut self, w: &Words) -> u32 {
        let own = FontSpec {
            style: w.font.name.clone(),
            family: Some(w.font.name.clone()),
            bold: w.font.bold,
            italic: w.font.italic,
            width_factor: 1.0,
            ..FontSpec::default()
        };
        let same =
            |f: &FontSpec| (&f.style, f.bold, f.italic) == (&own.style, own.bold, own.italic);
        let at = self.fonts.iter().position(same).unwrap_or_else(|| {
            self.fonts.push(own);
            self.fonts.len() - 1
        });
        at as u32
    }

    /// 单独的一张图片，铺在说好的地方。
    fn picture(&mut self, mut p: pixels::Rgba, put: &Put, sheet: Rect, out: &mut Vec<Item>) {
        if put.negative {
            for c in p.data.chunks_exact_mut(4) {
                c[..3].iter_mut().for_each(|c| *c = 255 - *c);
            }
        }
        let size = (f64::from(p.w), f64::from(p.h));
        let own = Rect::from_origin_size(Point::ZERO, size);
        // 占哪一块写着的照写的；没写的照变换，再不行就铺满纸。
        let turned = |to: Affine| {
            let b = to.transform_rect_bbox(own);
            let seen = b.intersect(sheet).area() > 0.0 && b.width() > sheet.width() * 0.005;
            seen.then(|| to * upright(own))
        };
        let to = (put.extents.map(upright))
            .or_else(|| put.to.and_then(turned))
            .unwrap_or_else(|| {
                let k = (sheet.width() / size.0).min(sheet.height() / size.1);
                let at = Rect::from_center_size(sheet.center(), (size.0 * k, size.1 * k));
                upright(at)
            });
        let picture = Picture::default();
        picture.fill(Some((p.w, p.h, p.data)));
        let layer = self.layer("0", None);
        self.layers[layer as usize].items += 1;
        out.push(Item {
            layer,
            outer: layer,
            color: Color::Foreground,
            shape: framed(picture, to, 255),
        });
    }
}

/// 图形占多大；文字只算起点。
fn extent(d: &Drawing) -> Option<Rect> {
    let of = |m: &Mark| match &m.what {
        What::Line { path, .. } | What::Area { path, .. } => path.control_box(),
        What::Text(w) => Rect::from_points(w.at, w.at),
        What::Picture(_, r) => *r,
    };
    d.marks.iter().map(of).reduce(|a, b| a.union(b))
}

/// 流里自己说的，从图形到纸的变换，毫米。
fn own_place(d: &Drawing) -> Option<Affine> {
    let p = d.plot.as_ref().filter(|p| p.show)?;
    let k = if p.inches { 25.4 } else { 1.0 };
    let [a, b, _, c, d, _, e, f, _] = p.to;
    let to = Affine::scale(k) * Affine::new([a, b, c, d, e, f]);
    (to.is_finite() && to.determinant() != 0.0).then_some(to)
}

/// 说的变换把图形放到了纸外面，或者小得看不见：当它没说，居中放满。
fn checked(to: Option<Affine>, own: Option<Rect>, sheet: Rect) -> Affine {
    let Some(own) = own.filter(|r| r.is_finite()) else {
        return to.unwrap_or(Affine::IDENTITY);
    };
    if let Some(to) = to {
        let at = to.transform_rect_bbox(own);
        let near = at.inflate(1.0, 1.0).overlaps(sheet);
        let long = at.width().max(at.height()) > sheet.width().max(sheet.height()) * 0.002;
        if near && (long || own.width().max(own.height()) == 0.0) {
            return to;
        }
    }
    let k = (sheet.width() / own.width().max(1e-9)).min(sheet.height() / own.height().max(1e-9));
    let k = if k.is_finite() { k } else { 1.0 };
    Affine::translate(sheet.center().to_vec2())
        * Affine::scale(k)
        * Affine::translate(-own.center().to_vec2())
}

fn trimmed(path: BezPath, clip: Option<Rect>, half: f64, closed: bool) -> Option<BezPath> {
    let Some(clip) = clip else {
        return Some(path);
    };
    let own = path.control_box().inflate(half, half);
    if clip.inflate(0.1, 0.1).contains_rect(own) {
        return Some(path);
    }
    let path = cut::path(&path, clip, closed);
    (!path.is_empty()).then_some(path)
}

/// 百分之一毫米。
fn weight(mm: f64) -> i16 {
    (mm * 100.0).round().clamp(0.0, 9999.0) as i16
}

fn stroke(path: BezPath, mm: f64) -> Shape {
    Shape::Stroke {
        path,
        weight: weight(mm),
        dash: None,
    }
}

/// 花样里的线相隔多远，毫米。
fn gap(repeat: f64, k: f64) -> f64 {
    match repeat {
        r if r > 0.0 => r * k,
        r if r < 0.0 => -r * PIXEL,
        _ => 8.0 * PIXEL,
    }
}

/// 图片的单位正方形（向下）铺到一块地方（向上）。
fn upright(r: Rect) -> Affine {
    Affine::new([r.width(), 0.0, 0.0, -r.height(), r.x0, r.y1])
}

fn framed(picture: Picture, to: Affine, opacity: u8) -> Shape {
    Shape::Picture {
        path: to * Rect::new(0.0, 0.0, 1.0, 1.0).to_path(0.1),
        picture: Arc::new(picture),
        to,
        opacity,
    }
}

/// 字体的高度里，大写字母占多少。
const CAPS: f64 = 0.716;

fn text(w: &Words, to: Affine, font: u32) -> TextBlock {
    let f = &w.font;
    // 说明了占多大一块的，宽照它；一块比字体的高度高出不少的，字体的高度不含上下的空。
    let em = match w.bounds {
        Some((_, h)) if h < f.height * 1.05 && h > f.height * 0.8 => f.height / 1.15,
        _ => f.height,
    };
    let mut line = Paragraph::default();
    let marked = |i: usize| {
        let under = f.underline || w.under.contains(&i);
        (under, w.over.contains(&i))
    };
    let mut last = None;
    for (i, c) in w.text.chars().enumerate() {
        let now = marked(i);
        if last != Some(now) {
            last = Some(now);
            let mut s = Span::new("", font, em * CAPS);
            (s.underline, s.overline) = now;
            s.width_factor = f.width.max(0.01);
            // 斜着的角度从竖直方向算起，向右为正。
            s.oblique = if f.oblique > 180.0 {
                f.oblique - 360.0
            } else {
                f.oblique
            };
            line.spans.push(s);
        }
        if let Some(s) = line.spans.last_mut() {
            s.text.push(if c.is_control() { ' ' } else { c });
        }
    }
    let turn = Affine::translate(w.at.to_vec2()) * Affine::rotate(f.turned.to_radians());
    // 横向对齐：定了宽度的，先挪到左边再撑开。
    let (halign, fit, left) = match (w.align.0, w.bounds) {
        (n, Some((wide, _))) => (HAlign::Fit, Some((wide, false)), wide * f64::from(n) / 2.0),
        (1, _) => (HAlign::Center, None, 0.0),
        (2, _) => (HAlign::Right, None, 0.0),
        _ => (HAlign::Left, None, 0.0),
    };
    let valign = match w.align.1 {
        0 => VAlign::Bottom,
        2 => VAlign::Middle,
        3 | 4 => VAlign::Top,
        _ => VAlign::Baseline,
    };
    TextBlock {
        transform: to * turn * Affine::translate(Vec2::new(-left, 0.0)),
        halign,
        valign,
        wrap: 0.0,
        fit,
        line_spacing: 1.0,
        paragraphs: vec![line],
    }
}
