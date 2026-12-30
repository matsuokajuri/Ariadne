//! What the boards and the schematics are drawn with.

use std::collections::{BTreeMap, HashMap};

use specular_vector::kurbo::{Affine, BezPath, Point, Rect, Shape as _};
use specular_vector::{
    Color, FontSpec, HAlign, Item, Layer, Paragraph, PcbInfo, PcbLayer, Shape, Sheet, SheetKind,
    Span, TextBlock, Units, VAlign, VectorScene,
};

use crate::Limits;
use crate::geom::outline_dashed;

/// One layer of the drawing: the lower its place, the further down it lies.
#[derive(Clone, Debug)]
pub(crate) struct Coat {
    pub name: String,
    pub color: Color,
    pub place: u32,
    pub on: bool,
    pub opacity: f32,
}

/// Where and how a text stands.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stand {
    /// Text space (x along the line, y up) to the drawing.
    pub to: Affine,
    pub h: HAlign,
    pub v: VAlign,
    /// How wide its lines may get; 0: as wide as they are.
    pub wrap: f64,
}

/// How a text looks.
#[derive(Clone, Debug, Default)]
pub(crate) struct Face {
    /// Height of its capitals.
    pub cap: f64,
    pub family: Option<String>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    /// Letters followed by `\` have a line over them.
    pub bars: bool,
}

/// One finished page.
pub(crate) struct Page {
    pub name: String,
    pub items: Vec<(u32, Item)>,
    pub bounds: Option<Rect>,
}

pub(crate) struct Painter {
    pub limits: Limits,
    pub coats: HashMap<u32, Coat>,
    pub counts: BTreeMap<&'static str, u64>,
    pub warnings: Vec<String>,
    items: Vec<(u32, Item)>,
    bounds: Option<Rect>,
    total: usize,
    truncated: bool,
}

impl Painter {
    pub fn new(limits: Limits, coats: HashMap<u32, Coat>) -> Painter {
        Painter {
            limits,
            coats,
            counts: BTreeMap::new(),
            warnings: Vec::new(),
            items: Vec::new(),
            bounds: None,
            total: 0,
            truncated: false,
        }
    }

    pub fn count(&mut self, what: &'static str) {
        *self.counts.entry(what).or_default() += 1;
    }

    pub fn counted(&self, what: &str) -> u64 {
        self.counts.get(what).copied().unwrap_or(0)
    }

    pub fn warn(&mut self, text: impl Into<String>) {
        let text = text.into();
        if !self.warnings.contains(&text) {
            self.warnings.push(text);
        }
    }

    pub fn put(&mut self, layer: u32, color: Color, shape: Shape) {
        if self.total >= self.limits.items {
            self.truncated = true;
            return;
        }
        let around = match &shape {
            Shape::Fill { path, .. } | Shape::Stroke { path, .. } | Shape::Picture { path, .. } => {
                if path.elements().is_empty() {
                    return;
                }
                path.bounding_box()
            }
            Shape::Text(t) => measure(t),
            Shape::Point(p) | Shape::Dot(p, _) => Rect::from_points(*p, *p),
        };
        let sides = [around.x0, around.y0, around.x1, around.y1];
        // A place no board and no sheet has: a damaged number.
        if sides.iter().any(|v| !v.is_finite() || v.abs() > 1e5) {
            return;
        }
        if self.coats.get(&layer).is_none_or(|l| l.on) {
            self.bounds = Some(self.bounds.map_or(around, |b| b.union(around)));
        }
        self.total += 1;
        self.items.push((
            layer,
            Item {
                layer,
                outer: layer,
                color,
                shape,
            },
        ));
    }

    /// The colour of a layer.
    pub fn color(&self, layer: u32) -> Color {
        self.coats
            .get(&layer)
            .map_or(Color::Rgb(150, 150, 150), |l| l.color)
    }

    pub fn fill(&mut self, layer: u32, color: Color, path: BezPath) {
        let shape = Shape::Fill {
            path,
            even_odd: true,
        };
        self.put(layer, color, shape);
    }

    /// `path` as a line `width` wide with round ends (0: a hairline).
    pub fn line(
        &mut self,
        layer: u32,
        color: Color,
        path: BezPath,
        width: f64,
        dash: Option<&[f64]>,
    ) {
        if path.elements().is_empty() {
            return;
        }
        let shape = match width > 0.0 {
            true => Shape::Fill {
                path: outline_dashed(&path, width, dash),
                even_odd: false,
            },
            false => Shape::Stroke {
                path,
                weight: 0,
                dash: None,
            },
        };
        self.put(layer, color, shape);
    }

    pub fn text(&mut self, layer: u32, color: Color, text: &str, at: Stand, face: &Face) {
        if text.trim().is_empty() || face.cap <= 0.0 {
            return;
        }
        let spans = |line: &str| {
            let mut all = Vec::new();
            for (part, over) in barred(line, face.bars) {
                let mut s = Span::new(part, 0, face.cap);
                s.family.clone_from(&face.family);
                (s.bold, s.italic) = (face.bold, face.italic);
                (s.underline, s.overline) = (face.underline, over);
                all.push(s);
            }
            all
        };
        let paragraphs: Vec<Paragraph> = text
            .trim_end_matches(['\n', '\r'])
            .split('\n')
            .map(|l| Paragraph {
                spans: spans(l.trim_end_matches('\r')),
                align: None,
            })
            .collect();
        let block = TextBlock {
            transform: at.to,
            halign: at.h,
            valign: at.v,
            wrap: at.wrap,
            fit: None,
            line_spacing: 0.95,
            paragraphs,
        };
        self.put(layer, color, Shape::Text(Box::new(block)));
    }

    /// What was drawn since the last call, as a page of its own.
    pub fn page(&mut self, name: &str) -> Page {
        Page {
            name: name.to_owned(),
            items: std::mem::take(&mut self.items),
            bounds: self.bounds.take(),
        }
    }

    pub fn full(&self) -> bool {
        self.truncated
    }

    pub fn scene(mut self, pages: Vec<Page>, kind: SheetKind, mut info: PcbInfo) -> VectorScene {
        let mut used: HashMap<u32, u64> = HashMap::new();
        for (l, _) in pages.iter().flat_map(|s| &s.items) {
            *used.entry(*l).or_default() += 1;
        }
        let mut order: Vec<u32> = used.keys().copied().collect();
        let place = |l: &u32| self.coats.get(l).map_or(u32::MAX, |c| c.place);
        order.sort_by_key(|l| (place(l), *l));
        let of: HashMap<u32, u32> = (0u32..).zip(&order).map(|(i, l)| (*l, i)).collect();
        let layers: Vec<Layer> = order
            .iter()
            .map(|l| {
                let own = self.coats.get(l);
                Layer {
                    name: own.map_or_else(|| l.to_string(), |o| o.name.clone()),
                    generated: None,
                    color: self.color(*l),
                    linetype: None,
                    lineweight: 0,
                    on: own.is_none_or(|o| o.on),
                    frozen: false,
                    plot: true,
                    items: used[l],
                }
            })
            .collect();
        if self.truncated {
            let most = self.limits.items;
            self.warn(format!("More than {most} shapes: the rest is left out"));
        }
        let layer_opacity = order
            .iter()
            .map(|l| self.coats.get(l).map_or(1.0, |c| c.opacity))
            .collect();
        let sheets = pages
            .into_iter()
            .map(|p| {
                let mut s = Sheet::new(&p.name, kind);
                let mut items = p.items;
                items.sort_by_key(|(l, _)| of[l]);
                s.items = items
                    .into_iter()
                    .map(|(l, mut it)| {
                        (it.layer, it.outer) = (of[&l], of[&l]);
                        it
                    })
                    .collect();
                s.extents = p.bounds;
                s
            })
            .collect();
        info.layers = layers
            .iter()
            .map(|l| PcbLayer {
                name: l.name.clone(),
                role: String::new(),
                from_x2: false,
            })
            .collect();
        VectorScene {
            format: "Altium".into(),
            release: Some("Altium Designer".into()),
            units: Units { code: 4 },
            layers,
            fonts: vec![FontSpec::default()],
            sheets,
            counts: (self.counts.iter())
                .map(|(k, n)| ((*k).to_owned(), *n))
                .collect(),
            warnings: self.warnings,
            layer_opacity,
            pcb: Some(Box::new(info)),
            ..VectorScene::default()
        }
    }
}

/// About where a text is: its letters are taken to be six tenths as wide as high.
fn measure(t: &TextBlock) -> Rect {
    let cap = (t.paragraphs.iter().flat_map(|p| &p.spans))
        .map(|s| s.height)
        .fold(0.0, f64::max);
    let long = |p: &Paragraph| {
        let n: usize = p.spans.iter().map(|s| s.text.chars().count()).sum();
        n as f64 * cap * 0.8
    };
    let mut w = t.paragraphs.iter().map(long).fold(0.0, f64::max);
    if t.wrap > 0.0 {
        w = w.min(t.wrap);
    }
    let h = cap * (1.0 + 1.6 * (t.paragraphs.len().max(1) - 1) as f64);
    let x = match t.halign {
        HAlign::Right => -w,
        HAlign::Center => -w / 2.0,
        _ => 0.0,
    };
    let y = match t.valign {
        VAlign::Top => -h,
        VAlign::Middle => -h / 2.0,
        _ => 0.0,
    };
    let r = Rect::new(x, y, x + w, y + h);
    t.transform.transform_rect_bbox(r)
}

/// The runs of a name and whether they have a line over them: each letter so marked is
/// followed by a `\`, or the whole name follows one.
pub(crate) fn barred(line: &str, on: bool) -> Vec<(String, bool)> {
    if !on || !line.contains('\\') {
        return vec![(line.to_owned(), false)];
    }
    if let Some(rest) = line.strip_prefix('\\') {
        return vec![(rest.replace('\\', ""), true)];
    }
    let mut out: Vec<(String, bool)> = Vec::new();
    let mut all = line.chars().peekable();
    while let Some(c) = all.next() {
        let over = all.next_if_eq(&'\\').is_some();
        match out.last_mut() {
            Some((s, o)) if *o == over => s.push(c),
            _ => out.push((c.into(), over)),
        }
    }
    out
}

/// A line through `points`.
pub(crate) fn through(points: &[Point]) -> BezPath {
    let mut p = BezPath::new();
    for (i, q) in points.iter().enumerate() {
        match i {
            0 => p.move_to(*q),
            _ => p.line_to(*q),
        }
    }
    p
}
