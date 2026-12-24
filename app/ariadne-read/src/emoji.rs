//! 彩色表情：把字体里的分层图形画成填充。

use skrifa::color::{Brush, ColorGlyph, ColorPainter, ColorStop, CompositeMode, Transform};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::raw::types::BoundingBox;
use skrifa::{FontRef, GlyphId, MetadataProvider};
use specular_drawpage::kurbo::{Affine, BezPath, Point};
use specular_drawpage::{Op, Paint, Rgba, Stop};

/// 在 `at`（基线，点）画一个 `size` 大小的彩色字形；`ink` 是正文颜色，有的层跟着它变。
pub fn paint(
    font: &FontRef,
    glyph: &ColorGlyph,
    location: LocationRef,
    at: (f64, f64),
    size: f32,
    ink: Rgba,
    ops: &mut Vec<Op>,
) {
    let em = font.metrics(Size::unscaled(), location).units_per_em;
    let k = f64::from(size) / f64::from(em.max(1));
    let palettes = font.color_palettes();
    let palette = palettes.get(0);
    let mut p = Painter {
        font,
        location,
        colors: palette
            .map(|p| {
                p.colors()
                    .iter()
                    .map(|c| [c.red, c.green, c.blue, c.alpha])
                    .collect()
            })
            .unwrap_or_default(),
        ink,
        transforms: vec![Affine::translate(at) * Affine::scale_non_uniform(k, -k)],
        clips: Vec::new(),
        ops,
    };
    let _ = glyph.paint(location, &mut p);
}

struct Painter<'a, 'f> {
    font: &'a FontRef<'f>,
    location: LocationRef<'a>,
    colors: Vec<Rgba>,
    ink: Rgba,
    transforms: Vec<Affine>,
    /// 当前要填的形状；外框的裁剪不影响结果，记成空。
    clips: Vec<Option<BezPath>>,
    ops: &'a mut Vec<Op>,
}

struct Pen(BezPath);

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to((f64::from(x), f64::from(y)));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to((f64::from(x), f64::from(y)));
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        self.0
            .quad_to((f64::from(a), f64::from(b)), (f64::from(x), f64::from(y)));
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        self.0.curve_to(
            (f64::from(a), f64::from(b)),
            (f64::from(c), f64::from(d)),
            (f64::from(x), f64::from(y)),
        );
    }
    fn close(&mut self) {
        self.0.close_path();
    }
}

fn affine(t: Transform) -> Affine {
    Affine::new([t.xx, t.yx, t.xy, t.yy, t.dx, t.dy].map(f64::from))
}

impl Painter<'_, '_> {
    fn now(&self) -> Affine {
        self.transforms.last().copied().unwrap_or(Affine::IDENTITY)
    }

    fn glyph(&self, id: GlyphId) -> BezPath {
        let mut pen = Pen(BezPath::new());
        if let Some(o) = self.font.outline_glyphs().get(id) {
            let _ = o.draw(
                DrawSettings::unhinted(Size::unscaled(), self.location),
                &mut pen,
            );
        }
        self.now() * pen.0
    }

    fn color(&self, index: u16, alpha: f32) -> Rgba {
        // 0xFFFF 表示用正文的颜色。
        let mut c = self
            .colors
            .get(usize::from(index))
            .copied()
            .unwrap_or(self.ink);
        c[3] = (f32::from(c[3]) * alpha.clamp(0.0, 1.0)).round() as u8;
        c
    }

    fn stops(&self, stops: &[ColorStop]) -> Vec<Stop> {
        stops
            .iter()
            .map(|s| Stop {
                offset: s.offset,
                color: self.color(s.palette_index, s.alpha),
            })
            .collect()
    }

    fn paint(&self, brush: Brush<'_>, t: Affine) -> Paint {
        let point = |p: skrifa::raw::types::Point<f32>| Point::new(f64::from(p.x), f64::from(p.y));
        match brush {
            Brush::Solid {
                palette_index,
                alpha,
            } => Paint::Solid(self.color(palette_index, alpha)),
            Brush::LinearGradient {
                p0,
                p1,
                color_stops,
                ..
            } => Paint::Linear {
                start: t * point(p0),
                end: t * point(p1),
                stops: self.stops(color_stops),
            },
            Brush::RadialGradient {
                c1,
                r1,
                color_stops,
                ..
            } => Paint::Radial {
                transform: t
                    * Affine::translate(point(c1).to_vec2())
                    * Affine::scale(f64::from(r1.max(1e-3))),
                stops: self.stops(color_stops),
            },
            Brush::SweepGradient { color_stops, .. } => Paint::Solid(
                color_stops
                    .get(color_stops.len() / 2)
                    .map_or(self.ink, |s| self.color(s.palette_index, s.alpha)),
            ),
        }
    }

    fn fill_path(&mut self, path: BezPath, paint: Paint) {
        if !path.elements().is_empty() {
            self.ops.push(Op::Fill {
                path,
                even_odd: false,
                paint,
            });
        }
    }
}

impl ColorPainter for Painter<'_, '_> {
    fn push_transform(&mut self, t: Transform) {
        self.transforms.push(self.now() * affine(t));
    }
    fn pop_transform(&mut self) {
        self.transforms.pop();
    }
    fn push_clip_glyph(&mut self, id: GlyphId) {
        let path = self.glyph(id);
        self.clips.push(Some(path));
    }
    fn push_clip_box(&mut self, _: BoundingBox<f32>) {
        self.clips.push(None);
    }
    fn pop_clip(&mut self) {
        self.clips.pop();
    }
    fn fill(&mut self, brush: Brush<'_>) {
        let paint = self.paint(brush, self.now());
        if let Some(path) = self.clips.iter().rev().find_map(Clone::clone) {
            self.fill_path(path, paint);
        }
    }
    fn fill_glyph(&mut self, id: GlyphId, t: Option<Transform>, brush: Brush<'_>) {
        let path = self.glyph(id);
        let paint = self.paint(brush, t.map_or(self.now(), |t| self.now() * affine(t)));
        self.fill_path(path, paint);
    }
    fn push_layer(&mut self, _: CompositeMode) {}
}
