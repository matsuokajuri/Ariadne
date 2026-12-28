// Copyright 2018 the Resvg Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use crate::OptionLog;

/// Specular: the limit used to be a rectangle at the canvas, which layers in layers, each with
/// an origin of its own, moved away from.
pub struct Context {
    /// How far a filter may look beyond the pixmap, each way.
    pub reach: (i32, i32),
}

impl Context {
    pub fn of(width: u32, height: u32) -> Self {
        let twice = |n: u32| i32::try_from(n).unwrap_or(i32::MAX).min(i32::MAX / 8) * 2;
        Self {
            reach: (twice(width), twice(height)),
        }
    }

    /// The pixmap and what is that far around it.
    fn around(&self, pixmap: &tiny_skia::PixmapMut) -> tiny_skia::IntRect {
        let (x, y) = self.reach;
        let end = |n: u32| i32::try_from(n).unwrap_or(i32::MAX);
        tiny_skia::IntRect::from_ltrb(
            -x.max(1),
            -y.max(1),
            end(pixmap.width()).saturating_add(x).min(i32::MAX / 2),
            end(pixmap.height()).saturating_add(y).min(i32::MAX / 2),
        )
        .unwrap()
    }
}

pub fn render_nodes(
    parent: &usvg::Group,
    ctx: &Context,
    transform: tiny_skia::Transform,
    pixmap: &mut tiny_skia::PixmapMut,
) {
    for node in parent.children() {
        render_node(node, ctx, transform, pixmap);
    }
}

pub fn render_node(
    node: &usvg::Node,
    ctx: &Context,
    transform: tiny_skia::Transform,
    pixmap: &mut tiny_skia::PixmapMut,
) {
    match node {
        usvg::Node::Group(group) => {
            render_group(group, ctx, transform, pixmap);
        }
        usvg::Node::Path(path) => {
            crate::path::render(
                path,
                tiny_skia::BlendMode::SourceOver,
                ctx,
                transform,
                pixmap,
            );
        }
        usvg::Node::Image(image) => {
            crate::image::render(image, transform, pixmap);
        }
        usvg::Node::Text(text) => {
            render_group(text.flattened(), ctx, transform, pixmap);
        }
    }
}

fn render_group(
    group: &usvg::Group,
    ctx: &Context,
    transform: tiny_skia::Transform,
    pixmap: &mut tiny_skia::PixmapMut,
) -> Option<()> {
    let transform = transform.pre_concat(group.transform());

    if !group.should_isolate() {
        render_nodes(group, ctx, transform, pixmap);
        return Some(());
    }

    let bbox = group.layer_bounding_box().transform(transform)?;

    let mut ibbox = if group.filters().is_empty() {
        // Convert group bbox into an integer one, expanding each side outwards by 2px
        // to make sure that anti-aliased pixels would not be clipped.
        tiny_skia::IntRect::from_xywh(
            (bbox.x().floor() as i32).checked_sub(2)?,
            (bbox.y().floor() as i32).checked_sub(2)?,
            (bbox.width().ceil() as u32).checked_add(4)?,
            (bbox.height().ceil() as u32).checked_add(4)?,
        )?
    } else {
        // The bounding box for groups with filters is special and should not be expanded by 2px,
        // because it's already acting as a clipping region.
        let bbox = tiny_skia::IntRect::from_xywh(
            bbox.x().floor() as i32,
            bbox.y().floor() as i32,
            bbox.width().ceil().max(1.0) as u32,
            bbox.height().ceil().max(1.0) as u32,
        )?;
        // Make sure our filter region does not reach further than 2x the canvas size around
        // the pixmap. This is required mainly to prevent huge filter regions that would tank
        // the performance. It should not affect the final result in any way.
        crate::geom::fit_to_rect(bbox, ctx.around(pixmap))?
    };

    // Specular: only what lands on the pixmap is drawn. A filter looks at what is around it,
    // and then the pixmap is that much larger.
    if group.filters().is_empty() {
        let seen = tiny_skia::IntRect::from_xywh(0, 0, pixmap.width(), pixmap.height())?;
        ibbox = crate::geom::fit_to_rect(ibbox, seen)?;
    }

    let shift_ts = {
        // Original shift.
        let mut dx = bbox.x();
        let mut dy = bbox.y();

        // Account for subpixel positioned layers.
        dx -= bbox.x() - ibbox.x() as f32;
        dy -= bbox.y() - ibbox.y() as f32;

        tiny_skia::Transform::from_translate(-dx, -dy)
    };

    let transform = shift_ts.pre_concat(transform);

    let mut sub_pixmap = tiny_skia::Pixmap::new(ibbox.width(), ibbox.height())
        .log_none(|| log::warn!("Failed to allocate a group layer for: {:?}.", ibbox))?;

    render_nodes(group, ctx, transform, &mut sub_pixmap.as_mut());

    if !group.filters().is_empty() {
        for filter in group.filters() {
            crate::filter::apply(filter, transform, &mut sub_pixmap);
        }
    }

    if let Some(clip_path) = group.clip_path() {
        crate::clip::apply(clip_path, transform, &mut sub_pixmap);
    }

    if let Some(mask) = group.mask() {
        crate::mask::apply(mask, ctx, transform, &mut sub_pixmap);
    }

    let paint = tiny_skia::PixmapPaint {
        opacity: group.opacity().get(),
        blend_mode: convert_blend_mode(group.blend_mode()),
        quality: tiny_skia::FilterQuality::Nearest,
    };

    pixmap.draw_pixmap(
        ibbox.x(),
        ibbox.y(),
        sub_pixmap.as_ref(),
        &paint,
        tiny_skia::Transform::identity(),
        None,
    );

    Some(())
}

pub fn convert_blend_mode(mode: usvg::BlendMode) -> tiny_skia::BlendMode {
    match mode {
        usvg::BlendMode::Normal => tiny_skia::BlendMode::SourceOver,
        usvg::BlendMode::Multiply => tiny_skia::BlendMode::Multiply,
        usvg::BlendMode::Screen => tiny_skia::BlendMode::Screen,
        usvg::BlendMode::Overlay => tiny_skia::BlendMode::Overlay,
        usvg::BlendMode::Darken => tiny_skia::BlendMode::Darken,
        usvg::BlendMode::Lighten => tiny_skia::BlendMode::Lighten,
        usvg::BlendMode::ColorDodge => tiny_skia::BlendMode::ColorDodge,
        usvg::BlendMode::ColorBurn => tiny_skia::BlendMode::ColorBurn,
        usvg::BlendMode::HardLight => tiny_skia::BlendMode::HardLight,
        usvg::BlendMode::SoftLight => tiny_skia::BlendMode::SoftLight,
        usvg::BlendMode::Difference => tiny_skia::BlendMode::Difference,
        usvg::BlendMode::Exclusion => tiny_skia::BlendMode::Exclusion,
        usvg::BlendMode::Hue => tiny_skia::BlendMode::Hue,
        usvg::BlendMode::Saturation => tiny_skia::BlendMode::Saturation,
        usvg::BlendMode::Color => tiny_skia::BlendMode::Color,
        usvg::BlendMode::Luminosity => tiny_skia::BlendMode::Luminosity,
    }
}

#[cfg(test)]
mod tests {

    // A mask far larger than the drawing, in groups that are clipped.
    #[test]
    fn layers_in_layers_stay_where_they_are() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20">
            <clipPath id="a"><path d="M0 0H20V20H0Z"/></clipPath>
            <clipPath id="b"><path d="M-300 -300H300V300H-300Z"/></clipPath>
            <mask id="m" maskUnits="userSpaceOnUse" x="-900" y="-900" width="1800" height="1800">
                <path d="M-900 -900H900V900H-900Z" fill="white"/></mask>
            <g clip-path="url(#a)"><g clip-path="url(#b)"><g opacity="0.999"><g mask="url(#m)">
                <path d="M-900 -900H900V900H-900Z" fill="red"/></g></g></g></g></svg>"##;
        let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).unwrap();
        let mut pixmap = tiny_skia::Pixmap::new(20, 20).unwrap();
        crate::render(
            &tree,
            tiny_skia::Transform::identity(),
            &mut pixmap.as_mut(),
        );
        let p = pixmap.pixel(10, 10).unwrap();
        assert!(p.red() > 250 && p.alpha() > 250, "{p:?}");
    }

    #[test]
    fn a_blur_sees_what_is_beside_the_canvas() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20">
            <filter id="f" filterUnits="userSpaceOnUse" x="-40" y="-40" width="100" height="100">
                <feGaussianBlur stdDeviation="8"/></filter>
            <g opacity="0.999"><g filter="url(#f)"><g opacity="0.999">
                <path d="M-40 -40H0V60H-40Z"/></g></g></g></svg>"##;
        let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).unwrap();
        let mut pixmap = tiny_skia::Pixmap::new(20, 20).unwrap();
        crate::render(
            &tree,
            tiny_skia::Transform::identity(),
            &mut pixmap.as_mut(),
        );
        let p = pixmap.pixel(1, 10).unwrap();
        assert!((90..130).contains(&p.alpha()), "{p:?}");
    }

    // Derived from https://github.com/servo/servo/issues/42258.
    #[test]
    fn filter_bbox_outside_int_rect() {
        let svg = r#"<svg filter="url(#f)"><filter id="f" x="2em"><feFlood/></filter><path d="M0 0H1e8V1"/></svg>"#;
        let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).unwrap();
        let mut pixmap = tiny_skia::Pixmap::new(1, 1).unwrap();

        // Just make sure we don't panic.
        crate::render(
            &tree,
            tiny_skia::Transform::identity(),
            &mut pixmap.as_mut(),
        );
    }
}
