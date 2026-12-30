//! Drawing a page's display list with vello_cpu.

use kurbo::{Affine, BezPath, Rect, Shape, Stroke};
use vello_cpu::color::{AlphaColor, DynamicColor, Srgb};
use vello_cpu::peniko::{
    BlendMode, ColorStop, Compose, Extend, Fill, Gradient, ImageQuality, ImageSampler, Mix,
};
use vello_cpu::{
    Image as VImage, ImageSource, Mask as VMask, PaintType, PixmapMut, RasterizerSettings,
    RenderContext, Resources, TargetInit,
};

use crate::text::layout;
use crate::{Blend, Filter, MAX_LAYERS, Mask, Op, Page, Paint, Rgba, Stop, filter};

/// Thinnest line drawn, output pixels.
const MIN_LINE_PX: f64 = 0.75;
/// Slant of a synthesised italic.
const FAKE_ITALIC: f64 = 0.2;
/// What a synthesised bold adds around its letters, of the em.
const FAKE_BOLD: f64 = 0.035;

fn colour(c: Rgba) -> AlphaColor<Srgb> {
    AlphaColor::from_rgba8(c[0], c[1], c[2], c[3])
}

fn stops(s: &[Stop]) -> Vec<ColorStop> {
    s.iter()
        .map(|s| ColorStop {
            offset: s.offset.clamp(0.0, 1.0),
            color: DynamicColor::from_alpha_color(colour(s.color)),
        })
        .collect()
}

/// Sets `paint` on the context; `false` when nothing would be drawn.
fn set_paint(ctx: &mut RenderContext, paint: &Paint) -> bool {
    ctx.reset_paint_transform();
    match paint {
        Paint::Solid(c) => {
            if c[3] == 0 {
                return false;
            }
            ctx.set_paint(colour(*c));
        }
        Paint::Linear {
            start,
            end,
            stops: s,
        } => match s.as_slice() {
            [] => return false,
            [one] => ctx.set_paint(colour(one.color)),
            _ => {
                if (*start - *end).hypot() < 1e-9 {
                    ctx.set_paint(colour(s[s.len() - 1].color));
                } else {
                    let g = Gradient::new_linear(*start, *end)
                        .with_extend(Extend::Pad)
                        .with_stops(stops(s).as_slice());
                    ctx.set_paint(PaintType::Gradient(g));
                }
            }
        },
        Paint::Radial {
            transform,
            stops: s,
        } => match s.as_slice() {
            [] => return false,
            [one] => ctx.set_paint(colour(one.color)),
            _ => {
                if !transform.determinant().is_finite() || transform.determinant() == 0.0 {
                    ctx.set_paint(colour(s[s.len() - 1].color));
                } else {
                    let g = Gradient::new_radial(kurbo::Point::ZERO, 1.0)
                        .with_extend(Extend::Pad)
                        .with_stops(stops(s).as_slice());
                    ctx.set_paint(PaintType::Gradient(g));
                    ctx.set_paint_transform(*transform);
                }
            }
        },
        Paint::Focal {
            transform,
            focal,
            stops: s,
        } => match s.as_slice() {
            [] => return false,
            [one] => ctx.set_paint(colour(one.color)),
            _ if !transform.determinant().is_finite() || transform.determinant() == 0.0 => {
                ctx.set_paint(colour(s[s.len() - 1].color));
            }
            _ => {
                // Within the circle: on it or outside, parts of the plane have no colour.
                let far = focal.to_vec2().hypot();
                let f = if far > 0.99 {
                    (focal.to_vec2() * (0.99 / far)).to_point()
                } else {
                    *focal
                };
                let g = Gradient::new_two_point_radial(f, 0.0, kurbo::Point::ZERO, 1.0)
                    .with_extend(Extend::Pad)
                    .with_stops(stops(s).as_slice());
                ctx.set_paint(PaintType::Gradient(g));
                ctx.set_paint_transform(*transform);
            }
        },
        Paint::Image {
            image,
            transform,
            repeat,
        } => {
            let (kx, ky) = image.pixmap_scale();
            let ext = if *repeat { Extend::Repeat } else { Extend::Pad };
            ctx.set_paint(VImage {
                image: ImageSource::Pixmap(image.pixmap.clone()),
                sampler: ImageSampler {
                    x_extend: ext,
                    y_extend: ext,
                    quality: ImageQuality::Medium,
                    alpha: 1.0,
                },
            });
            ctx.set_paint_transform(*transform * Affine::scale_non_uniform(kx, ky));
        }
    }
    true
}

/// Draws `page` into `w`×`h` straight RGBA8, opaque `on_white`: page point `p` lands on pixel
/// `scale · p − origin`.
pub(crate) fn render(
    page: &Page,
    scale: (f64, f64),
    origin: (u32, u32),
    size: (u16, u16),
    on_white: bool,
    cancelled: &dyn Fn() -> bool,
) -> Option<Vec<u8>> {
    let (w, h) = size;
    let base = Affine::translate((-f64::from(origin.0), -f64::from(origin.1)))
        * Affine::scale_non_uniform(scale.0, scale.1);
    let px_per_pt = (scale.0 * scale.1).abs().sqrt();
    let mut ctx = RenderContext::new(w, h);
    ctx.set_transform(base);
    if page.background[3] > 0 {
        ctx.set_paint(colour(page.background));
        ctx.fill_rect(&Rect::new(0.0, 0.0, page.size.0, page.size.1));
    }
    let sight = Sight::new(base, px_per_pt, size);
    draw(&mut ctx, &page.ops, &sight, sight.whole(), 0, cancelled)?;
    let mut buf = pixels(ctx, size, on_white)?;
    let all = buf.as_chunks_mut::<4>().0;
    if on_white {
        // Over opaque white premultiplied is straight; pin alpha.
        all.iter_mut().for_each(|px| px[3] = 255);
    } else {
        for px in all.iter_mut().filter(|px| !matches!(px[3], 0 | 255)) {
            let a = u32::from(px[3]);
            for c in &mut px[..3] {
                *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    Some(buf)
}

/// What `ctx` was given, as premultiplied RGBA8 over nothing or over white.
fn pixels(mut ctx: RenderContext, size: (u16, u16), on_white: bool) -> Option<Vec<u8>> {
    ctx.flush();
    let (w, h) = size;
    let len = usize::from(w) * usize::from(h) * 4;
    let mut buf = Vec::new();
    buf.try_reserve_exact(len).ok()?;
    buf.resize(len, 0);
    let under = match on_white {
        true => vello_cpu::color::palette::css::WHITE,
        false => vello_cpu::color::palette::css::TRANSPARENT,
    };
    ctx.render_with(
        PixmapMut::new(w, h, &mut buf)?,
        &mut Resources::default(),
        RasterizerSettings {
            target_init: TargetInit::Clear(under),
            ..Default::default()
        },
    );
    Some(buf)
}

/// What of a page is drawn, and how large.
struct Sight {
    base: Affine,
    px_per_pt: f64,
    view: Rect,
    size: (u16, u16),
}

impl Sight {
    fn new(base: Affine, px_per_pt: f64, size: (u16, u16)) -> Sight {
        let all = Rect::new(0.0, 0.0, f64::from(size.0), f64::from(size.1));
        Sight {
            base,
            px_per_pt,
            view: base.inverse().transform_rect_bbox(all).inflate(2.0, 2.0),
            size,
        }
    }

    /// Everything, in output pixels.
    fn whole(&self) -> Rect {
        Rect::new(0.0, 0.0, f64::from(self.size.0), f64::from(self.size.1))
    }

    /// The same drawing, but only `a` of it.
    fn part(&self, a: Area) -> Sight {
        let shift = Affine::translate((-f64::from(a.x), -f64::from(a.y)));
        Sight::new(shift * self.base, self.px_per_pt, (a.w, a.h))
    }
}

/// Whole output pixels; parts of what a filter takes in may lie outside the output.
#[derive(Clone, Copy)]
struct Area {
    x: i32,
    y: i32,
    w: u16,
    h: u16,
}

/// The whole pixels `r` touches.
fn around(r: Rect) -> Option<Area> {
    let (x, y) = (r.x0.floor(), r.y0.floor());
    let side = |from: f64, to: f64| (to.ceil() - from).clamp(0.0, f64::from(u16::MAX)) as u16;
    let a = Area {
        x: x as i32,
        y: y as i32,
        w: side(x, r.x1),
        h: side(y, r.y1),
    };
    (r.x1 > r.x0 && r.y1 > r.y0 && a.w > 0 && a.h > 0).then_some(a)
}

/// Larger than any output.
const EVERYWHERE: Rect = Rect::new(-1e6, -1e6, 1e6, 1e6);

/// Where `ops` can leave anything, output pixels; no larger area is worth drawing apart.
fn span(ops: &[Op], s: &Sight) -> Rect {
    enum Kind<'a> {
        Clip(Rect),
        Filter(&'a Filter),
        Other,
    }
    let nothing = Rect::ZERO;
    let join = |a: Rect, b: Rect| match (a.is_zero_area(), b.is_zero_area()) {
        (true, _) => b,
        (_, true) => a,
        _ => a.union(b),
    };
    // Page points to pixels, with room for soft edges and the thinnest lines.
    let seen = |r: Rect, more: f64| {
        let r = s.base.transform_rect_bbox(r.inflate(more, more));
        match r.is_finite() {
            true => r.inflate(2.0, 2.0).intersect(EVERYWHERE),
            false => EVERYWHERE,
        }
    };
    let mut open: Vec<(Kind, Rect)> = Vec::new();
    let mut all = nothing;
    let mut left = ops.iter();
    loop {
        let op = left.next();
        let own = match op {
            Some(Op::PushClip { path, .. }) => {
                open.push((Kind::Clip(seen(path.bounding_box(), 0.0)), nothing));
                continue;
            }
            Some(Op::PushFilter(f)) => {
                open.push((Kind::Filter(f), nothing));
                continue;
            }
            Some(Op::PushOpacity(_) | Op::PushMask(_) | Op::PushBlend(_)) => {
                open.push((Kind::Other, nothing));
                continue;
            }
            Some(Op::Fill { path, .. }) if path.elements().is_empty() => continue,
            Some(Op::Fill { path, .. }) => seen(path.bounding_box(), 0.0),
            Some(Op::Stroke { path, .. }) if path.elements().is_empty() => continue,
            Some(Op::Stroke { path, stroke, .. }) => {
                let point = stroke.miter_limit.clamp(2.0, 100.0);
                seen(path.bounding_box(), stroke.width * point / 2.0)
            }
            Some(Op::Image {
                image, transform, ..
            }) => {
                let (w, h) = (f64::from(image.width), f64::from(image.height));
                seen(
                    transform.transform_rect_bbox(Rect::new(0.0, 0.0, w, h)),
                    0.0,
                )
            }
            Some(Op::Text(t)) => seen(room(t), 0.0),
            // What is left open ends with the last operation.
            Some(Op::Pop) | None => match open.pop() {
                Some((Kind::Clip(c), own)) => own.intersect(c),
                Some((Kind::Filter(f), own)) => {
                    let r = f64::from(filter::reach(f, s.px_per_pt));
                    match f {
                        // Opacity where there was none.
                        Filter::Matrix(m) if m[19] > 0.0 => EVERYWHERE,
                        _ if own.is_zero_area() => own,
                        _ => own.inflate(r, r),
                    }
                }
                Some((Kind::Other, own)) => own,
                None if op.is_none() => return all,
                None => continue,
            },
        };
        let to = open.last_mut().map_or(&mut all, |o| &mut o.1);
        *to = join(*to, own);
    }
}

/// Where a block of text can reach, page points.
fn room(t: &crate::TextBlock) -> Rect {
    t.transform
        .transform_rect_bbox(Rect::new(0.0, 0.0, t.width, t.height))
        .inflate(t.width.abs() + t.height.abs() + 50.0, t.height.abs() + 50.0)
}

/// Masks in masks drawn; deeper ones hide nothing.
const MAX_MASKS: usize = 6;

/// The mask as one byte a pixel of what is seen: drawn within `a`, empty elsewhere.
fn mask(
    m: &Mask,
    s: &Sight,
    a: Option<Area>,
    deep: usize,
    cancelled: &dyn Fn() -> bool,
) -> Option<VMask> {
    let (w, h) = s.size;
    let len = usize::from(w) * usize::from(h);
    let mut all = Vec::new();
    all.try_reserve_exact(len).ok()?;
    all.resize(len, if m.inverted { 255 } else { 0 });
    let Some(a) = a else {
        return Some(VMask::from_parts(all, w, h));
    };
    let buf = picture(&m.ops, &s.part(a), deep, cancelled)?;
    let light = |&[r, g, b, a]: &[u8; 4]| {
        // Premultiplied: the brightness already counts the opacity.
        let v = if m.luminance {
            let v = u32::from(r) * 54 + u32::from(g) * 183 + u32::from(b) * 19;
            (v >> 8) as u8
        } else {
            a
        };
        if m.inverted { 255 - v } else { v }
    };
    let rows = buf.as_chunks::<4>().0.chunks_exact(usize::from(a.w));
    for (y, row) in rows.enumerate() {
        let from = (a.y as usize + y) * usize::from(w) + a.x as usize;
        for (to, px) in all[from..].iter_mut().zip(row) {
            *to = light(px);
        }
    }
    Some(VMask::from_parts(all, w, h))
}

fn blend(b: Blend) -> BlendMode {
    let mix = match b {
        Blend::Multiply => Mix::Multiply,
        Blend::Screen => Mix::Screen,
        Blend::Overlay => Mix::Overlay,
        Blend::Darken => Mix::Darken,
        Blend::Lighten => Mix::Lighten,
        Blend::ColorDodge => Mix::ColorDodge,
        Blend::ColorBurn => Mix::ColorBurn,
        Blend::HardLight => Mix::HardLight,
        Blend::SoftLight => Mix::SoftLight,
        Blend::Difference => Mix::Difference,
        Blend::Exclusion => Mix::Exclusion,
        Blend::Hue => Mix::Hue,
        Blend::Saturation => Mix::Saturation,
        Blend::Color => Mix::Color,
        Blend::Luminosity => Mix::Luminosity,
        Blend::Add => return BlendMode::new(Mix::Normal, Compose::Plus),
    };
    BlendMode::new(mix, Compose::SrcOver)
}

/// Draws `ops`, `deep` masks down, of which `within` (output pixels) is seen; nothing when
/// cancelled or out of memory.
fn draw(
    ctx: &mut RenderContext,
    ops: &[Op],
    sight: &Sight,
    within: Rect,
    deep: usize,
    cancelled: &dyn Fn() -> bool,
) -> Option<()> {
    let Sight {
        base,
        px_per_pt,
        view,
        ..
    } = *sight;
    // Pushed layers: whether each was really pushed (past MAX_LAYERS they are not), and what
    // is seen within it.
    let mut layers: Vec<(bool, Rect)> = Vec::new();
    // Where what a filter took in, or what is not seen at all, ends.
    let mut resume = 0;
    for (i, op) in ops.iter().enumerate() {
        if i % 256 == 0 && cancelled() {
            return None;
        }
        if i < resume {
            continue;
        }
        ctx.set_transform(base);
        let seen = layers.last().map_or(within, |l| l.1);
        match op {
            Op::PushClip { path, even_odd } => {
                let real = layers.len() < MAX_LAYERS;
                if !real {
                    layers.push((false, seen));
                    continue;
                }
                let own = base.transform_rect_bbox(path.bounding_box());
                let own = match own.is_finite() {
                    true => seen.intersect(own.inflate(1.0, 1.0)),
                    false => seen,
                };
                if own.is_zero_area() {
                    layers.push((false, own));
                    resume = closing(ops, i);
                    continue;
                }
                ctx.set_fill_rule(rule(*even_odd));
                ctx.push_clip_layer(path);
                layers.push((true, own));
            }
            Op::PushOpacity(a) => {
                let real = layers.len() < MAX_LAYERS;
                if real {
                    ctx.push_opacity_layer(a.clamp(0.0, 1.0));
                }
                layers.push((real, seen));
            }
            Op::PushMask(m) => {
                let real = layers.len() < MAX_LAYERS && deep < MAX_MASKS;
                if !real {
                    layers.push((false, seen));
                    continue;
                }
                // Only where both the drawing and its mask are, there is anything to do.
                let end = closing(ops, i);
                let own = seen.intersect(span(&ops[i + 1..end], sight));
                let lit = around(own.intersect(span(&m.ops, sight)));
                if own.is_zero_area() || (lit.is_none() && !m.inverted) {
                    layers.push((false, seen));
                    resume = end;
                    continue;
                }
                ctx.push_mask_layer(mask(m, sight, lit, deep + 1, cancelled)?);
                layers.push((true, own));
            }
            Op::PushBlend(b) => {
                let real = layers.len() < MAX_LAYERS;
                if real {
                    ctx.push_blend_layer(blend(*b));
                }
                layers.push((real, seen));
            }
            Op::PushFilter(f) => {
                // Drawn apart, changed, and put back as an image; its Pop then closes nothing.
                let end = closing(ops, i);
                resume = end;
                layers.push((false, seen));
                filtered(ctx, f, &ops[i + 1..end], sight, seen, deep, cancelled)?;
            }
            Op::Pop => {
                if layers.pop().is_some_and(|l| l.0) {
                    ctx.pop_layer();
                }
            }
            Op::Fill {
                path,
                even_odd,
                paint,
            } => {
                if !visible(path, 0.0, &view) || !set_paint(ctx, paint) {
                    continue;
                }
                ctx.set_fill_rule(rule(*even_odd));
                ctx.fill_path(path);
            }
            Op::Stroke {
                path,
                stroke,
                paint,
            } => {
                if !visible(path, stroke.width, &view) || !set_paint(ctx, paint) {
                    continue;
                }
                ctx.set_stroke(thin(stroke, px_per_pt));
                ctx.stroke_path(path);
            }
            Op::Image {
                image,
                transform,
                opacity,
            } => {
                if *opacity <= 0.0 {
                    continue;
                }
                let (kx, ky) = image.pixmap_scale();
                let m = *transform * Affine::scale_non_uniform(kx, ky);
                if !m.determinant().is_finite() || m.determinant() == 0.0 {
                    continue;
                }
                ctx.set_transform(base * m);
                ctx.reset_paint_transform();
                ctx.set_paint(VImage {
                    image: ImageSource::Pixmap(image.pixmap.clone()),
                    sampler: ImageSampler {
                        x_extend: Extend::Pad,
                        y_extend: Extend::Pad,
                        quality: ImageQuality::Medium,
                        alpha: opacity.clamp(0.0, 1.0),
                    },
                });
                ctx.set_fill_rule(Fill::NonZero);
                ctx.fill_rect(&Rect::new(
                    0.0,
                    0.0,
                    f64::from(image.pixmap.width()),
                    f64::from(image.pixmap.height()),
                ));
            }
            Op::Text(t) => {
                if room(t).intersect(view).is_zero_area() {
                    continue;
                }
                draw_text(ctx, base, t);
            }
        }
    }
    while let Some((real, _)) = layers.pop() {
        if real {
            ctx.pop_layer();
        }
    }
    Some(())
}

/// The place of the [`Op::Pop`] that closes the layer opened at `at`, or the end.
fn closing(ops: &[Op], at: usize) -> usize {
    let mut open = 0usize;
    for (i, op) in ops.iter().enumerate().skip(at) {
        match op {
            Op::PushClip { .. }
            | Op::PushOpacity(_)
            | Op::PushMask(_)
            | Op::PushBlend(_)
            | Op::PushFilter(_) => open += 1,
            Op::Pop => {
                open -= 1;
                if open == 0 {
                    return i;
                }
            }
            _ => {}
        }
    }
    ops.len()
}

/// Filters in filters (and masks) drawn; deeper ones leave the drawing as it is.
const MAX_FILTERS: usize = 6;

/// Draws `ops` apart, puts the pixels through `f` and paints them; `seen` is where that
/// counts.
fn filtered(
    ctx: &mut RenderContext,
    f: &Filter,
    ops: &[Op],
    sight: &Sight,
    seen: Rect,
    deep: usize,
    cancelled: &dyn Fn() -> bool,
) -> Option<()> {
    if deep >= MAX_FILTERS || !filter::matters(f, sight.px_per_pt) {
        return draw(ctx, ops, sight, seen, deep, cancelled);
    }
    // No picture is wider than 65535 pixels, with what is moved into it.
    let (w, h) = sight.size;
    let far = filter::reach(f, sight.px_per_pt).min(u32::from(u16::MAX - w.max(h)) / 2);
    let far = f64::from(far);
    let own = span(ops, sight);
    let after = match f {
        Filter::Matrix(m) if m[19] > 0.0 => EVERYWHERE,
        _ if own.is_zero_area() => return Some(()),
        _ => own.inflate(far, far),
    };
    let Some(to) = around(seen.intersect(after)) else {
        return Some(());
    };
    // What lies outside is seen too when it is moved or blurred inwards, and a blur needs
    // the room it spreads into.
    let end = |from: i32, long: u16| f64::from(from) + f64::from(long);
    let shown = Rect::new(to.x.into(), to.y.into(), end(to.x, to.w), end(to.y, to.h));
    let from = around(shown.inflate(far, far).intersect(after))?;
    let mut buf = picture(ops, &sight.part(from), deep + 1, cancelled)?;
    if cancelled() {
        return None;
    }
    filter::apply(f, &mut buf, (from.w, from.h), sight.px_per_pt)?;
    let (w, h) = (usize::from(to.w), usize::from(to.h));
    let mut part = Vec::new();
    part.try_reserve_exact(w * h * 4).ok()?;
    let (left, top) = ((to.x - from.x) as usize, (to.y - from.y) as usize);
    for row in buf.chunks_exact(usize::from(from.w) * 4).skip(top).take(h) {
        part.extend_from_slice(&row[left * 4..(left + w) * 4]);
    }
    let pix = vello_cpu::Pixmap::from_parts(
        part,
        to.w,
        to.h,
        vello_cpu::PixelMetadata::new(vello_cpu::peniko::ImageAlphaType::AlphaPremultiplied, true),
    );
    ctx.set_transform(Affine::translate((f64::from(to.x), f64::from(to.y))));
    ctx.reset_paint_transform();
    ctx.set_paint(VImage {
        image: ImageSource::Pixmap(std::sync::Arc::new(pix)),
        sampler: ImageSampler {
            x_extend: Extend::Pad,
            y_extend: Extend::Pad,
            quality: ImageQuality::Low,
            alpha: 1.0,
        },
    });
    ctx.set_fill_rule(Fill::NonZero);
    ctx.fill_rect(&Rect::new(0.0, 0.0, f64::from(to.w), f64::from(to.h)));
    Some(())
}

/// `ops` over nothing, premultiplied.
fn picture(ops: &[Op], s: &Sight, deep: usize, cancelled: &dyn Fn() -> bool) -> Option<Vec<u8>> {
    let (w, h) = s.size;
    let mut ctx = RenderContext::new(w, h);
    draw(&mut ctx, ops, s, s.whole(), deep, cancelled)?;
    pixels(ctx, s.size, false)
}

fn rule(even_odd: bool) -> Fill {
    if even_odd {
        Fill::EvenOdd
    } else {
        Fill::NonZero
    }
}

/// Whether a path (widened by `width`) can touch the view.
fn visible(path: &BezPath, width: f64, view: &Rect) -> bool {
    if path.elements().is_empty() {
        return false;
    }
    let b = path.bounding_box().inflate(width, width);
    b.x0 <= view.x1 && b.x1 >= view.x0 && b.y0 <= view.y1 && b.y1 >= view.y0
}

/// A stroke no thinner than [`MIN_LINE_PX`] at `px_per_pt`.
fn thin(s: &Stroke, px_per_pt: f64) -> Stroke {
    let min = MIN_LINE_PX / px_per_pt.max(1e-9);
    let mut s = s.clone();
    if s.width.is_nan() || s.width < min {
        s.width = min;
    }
    s
}

fn draw_text(ctx: &mut RenderContext, base: Affine, t: &crate::TextBlock) {
    if t.is_empty() {
        return;
    }
    let (glyphs, lines) = layout(t);
    let m = base * crate::text::frame(t);
    ctx.set_fill_rule(Fill::NonZero);
    ctx.reset_paint_transform();
    for l in &lines {
        ctx.set_transform(m);
        ctx.set_paint(colour(l.color));
        ctx.fill_rect(&Rect::new(
            l.x0,
            l.y - l.thickness / 2.0,
            l.x1,
            l.y + l.thickness / 2.0,
        ));
    }
    for g in &glyphs {
        let Some(glyph) = g.face.glyph(g.shape) else {
            continue;
        };
        if glyph.path.elements().is_empty() {
            continue;
        }
        // Font units (y up) → box space at the glyph's baseline origin.
        let slant = if g.face.fake_italic { FAKE_ITALIC } else { 0.0 };
        let gm = if g.turned {
            m * Affine::new([0.0, -g.scale, -g.scale, -slant * g.scale, g.x, g.y])
        } else {
            m * Affine::new([g.scale, 0.0, slant * g.scale, -g.scale, g.x, g.y])
        };
        if !gm.determinant().is_finite() || gm.determinant() == 0.0 {
            continue;
        }
        ctx.set_transform(gm);
        ctx.set_paint(colour(g.color));
        ctx.fill_path(&glyph.path);
        if g.face.fake_bold {
            ctx.set_stroke(Stroke::new(f64::from(g.face.units_per_em) * FAKE_BOLD));
            ctx.stroke_path(&glyph.path);
        }
    }
}
