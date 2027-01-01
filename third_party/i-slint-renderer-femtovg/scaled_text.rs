// Copyright © SixtyFPS GmbH <info@slint.dev>
// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

//! Text under a scale: the label of a button that swells, a panel that opens.
//!
//! femtovg keeps pictures of the glyphs at sizes a sixteenth apart and stretches them to the true
//! size by their nearest texels. While the scale moves, strokes double and vanish, letters shake,
//! and at every sixteenth all of them change their shape. Here the outlines of the text at rest,
//! hinted for its own size, are scaled as they are and rasterized for every frame, by the
//! rasterizer that makes femtovg's pictures. They move as evenly as the scale does, and end as
//! the very letters that femtovg draws at rest.

use std::collections::HashMap;
use std::rc::Rc;

use femtovg::{FontId, PositionedGlyph};
use i_slint_core::textlayout::sharedparley::parley;
use rgb::alt::Gray;
use swash::scale::{ScaleContext, outline::Outline};
use swash::zeno::{Command, Mask, Scratch, Vector, Verb};
use swash::{CacheKey, FontRef};

/// The scales it is for. Much larger text would show that its outlines were hinted for a small
/// size.
const SCALES: std::ops::Range<f32> = 0.01..1.5;

/// How far from its own size text has to be for where it will rest not to matter.
const LANDING: f32 = 0.02;

/// Outlines that are kept: more than any window shows at a time.
const MOST: usize = 8192;

/// The most pixels a run may cover, and the longest side a texture can have on every graphics card.
const LARGEST: f32 = 4e6;
const LONGEST: f32 = 8192.;

#[derive(PartialEq, Eq, Hash)]
struct Key {
    font: FontId,
    glyph: u16,
    size: u32,
    coords: Box<[i16]>,
}

#[derive(Default)]
pub(crate) struct Outlines {
    context: ScaleContext,
    /// Where a font begins in its file, and the key that swash knows it by. `None` if it has
    /// pictures for glyphs, or nothing that can be scaled.
    fonts: HashMap<FontId, Option<(u32, CacheKey)>>,
    /// `None` for a glyph that draws nothing.
    outlines: HashMap<Key, Option<Rc<Outline>>>,
    /// The outlines of the run being drawn, and what rasterizing it needs.
    run: Run,
    scratch: Scratch,
    covered: Vec<u8>,
}

#[derive(Default)]
struct Run {
    commands: Vec<Command>,
    /// The corners of a box around all of it.
    corners: Option<[Vector; 2]>,
}

/// How much of each pixel a run covers, and where its first pixel lies on the target.
pub(crate) struct Picture {
    pub pixels: Vec<Gray<u8>>,
    pub left: f32,
    pub top: f32,
    pub width: usize,
    pub height: usize,
}

/// Where a run of glyphs goes.
pub(crate) struct Place {
    /// The canvas: how far the text is stretched, and where the origin of the glyphs is.
    pub scale: [f32; 2],
    pub origin: [f32; 2],
    /// Where that origin would be without any scale, and where text at rest is moved to from there.
    pub rest: [f32; 2],
    pub aligned: [f32; 2],
    /// A faux italic: how far it leans for each pixel over this baseline.
    pub lean: Option<(f32, f32)>,
}

impl Place {
    /// `None` where femtovg draws the text well: not scaled, or turned. `anchor` is the point of
    /// the text that is on a whole pixel at rest.
    pub(crate) fn new(canvas: [f32; 6], rest: [f32; 2], anchor: [f32; 2]) -> Option<Self> {
        let [a, b, c, d, x, y] = canvas;
        let one = |v: f32| (v - 1.).abs() < 1e-5;
        let turned = b.abs() > 1e-5 || c.abs() > 1e-5;
        if turned || (one(a) && one(d)) || !SCALES.contains(&a) || !SCALES.contains(&d) {
            return None;
        }
        let aligned = [0, 1].map(|i| (rest[i] + anchor[i]).round() - anchor[i]);
        Some(Self { scale: [a, d], origin: [x, y], rest, aligned, lean: None })
    }

    /// How far a glyph is moved to end where femtovg draws it at rest: on a tenth of a pixel
    /// across, on a whole one down. The nearer the text is to its own size, the more of that.
    fn landing(&self, x: f32, y: f32) -> [f32; 2] {
        let off = (self.scale[0] - 1.).abs().max((self.scale[1] - 1.).abs());
        let near = (1. - off / LANDING).max(0.);
        let (ends_x, ends_y) = (self.aligned[0] + x, self.aligned[1] + y);
        [
            ((ends_x * 10.).round() / 10. - self.rest[0] - x) * near,
            (ends_y.round() - self.rest[1] - y) * near,
        ]
    }

    fn add(&self, run: &mut Run, outline: &Outline, glyph: &PositionedGlyph) {
        let [dx, dy] = self.landing(glyph.x, glyph.y);
        let (lean, baseline) = self.lean.unwrap_or((0., glyph.y));
        let mut points = outline.points().iter().map(|p| {
            let (x, y) = (glyph.x + p.x, glyph.y - p.y);
            let x = x + lean * (baseline - y);
            let point = Vector::new(
                self.origin[0] + self.scale[0] * x + dx,
                self.origin[1] + self.scale[1] * y + dy,
            );
            let [least, most] = run.corners.unwrap_or([point; 2]);
            run.corners = Some([
                Vector::new(least.x.min(point.x), least.y.min(point.y)),
                Vector::new(most.x.max(point.x), most.y.max(point.y)),
            ]);
            point
        });
        let mut next = || points.next().unwrap_or_default();
        run.commands.extend(outline.verbs().iter().map(|verb| match verb {
            Verb::MoveTo => Command::MoveTo(next()),
            Verb::LineTo => Command::LineTo(next()),
            Verb::QuadTo => Command::QuadTo(next(), next()),
            Verb::CurveTo => Command::CurveTo(next(), next(), next()),
            Verb::Close => Command::Close,
        }));
    }
}

impl Outlines {
    fn font(&mut self, id: FontId, font: &parley::FontData) -> Option<(u32, CacheKey)> {
        *self.fonts.entry(id).or_insert_with(|| {
            let font = FontRef::from_index(font.data.data(), font.index as usize)?;
            let scaler = self.context.builder(font).build();
            let pictures = scaler.has_color_outlines() || scaler.has_color_bitmaps();
            (scaler.has_outlines() && !pictures).then_some((font.offset, font.key))
        })
    }

    /// `None` if femtovg has to draw the text.
    pub(crate) fn picture(
        &mut self,
        (id, font): (FontId, &parley::FontData),
        size: f32,
        coords: &[i16],
        glyphs: &[PositionedGlyph],
        place: &Place,
    ) -> Option<Picture> {
        let (offset, key) = self.font(id, font)?;
        let font = FontRef { data: font.data.data(), offset, key };
        if self.outlines.len() > MOST {
            self.outlines.clear();
        }

        self.run.commands.clear();
        self.run.corners = None;
        for glyph in glyphs {
            let key = Key {
                font: id,
                glyph: glyph.glyph_id,
                size: size.to_bits(),
                coords: coords.into(),
            };
            let outline = self.outlines.entry(key).or_insert_with(|| {
                let scaler = self.context.builder(font).size(size).hint(true);
                let mut scaler = scaler.normalized_coords(coords).build();
                scaler.scale_outline(glyph.glyph_id).map(Rc::new)
            });
            if let Some(outline) = outline {
                place.add(&mut self.run, outline, glyph);
            }
        }

        let [least, most] = self.run.corners.unwrap_or_default();
        let (left, top) = (least.x.floor(), least.y.floor());
        let (width, height) = (most.x.ceil() - left, most.y.ceil() - top);
        if width * height > LARGEST || width.max(height) > LONGEST {
            return None;
        }
        let (width, height) = (width as usize, height as usize);
        self.covered.clear();
        self.covered.resize(width * height, 0);
        Mask::with_scratch(&self.run.commands[..], &mut self.scratch)
            .offset([-left, -top])
            .size(width as u32, height as u32)
            .render_into(&mut self.covered, None);
        let pixels = self.covered.iter().map(|&covered| Gray(covered)).collect();
        Some(Picture { pixels, left, top, width, height })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(scale: f32) -> Place {
        let canvas = [1.2, 0., 0., 1.2, 0., 0.];
        Place { scale: [scale; 2], ..Place::new(canvas, [3.2, 7.1], [0.4, 0.]).unwrap() }
    }

    /// Far from its own size text keeps the place it is given, at its own size it stands where
    /// femtovg puts it, and on the way there it never jumps.
    #[test]
    fn text_lands_where_it_rests() {
        assert_eq!(place(1.05).landing(7.07, 13.3), [0., 0.]);
        let [x, y] = place(1.).landing(7.07, 13.3);
        // The anchor goes from 3.6 to 4, the glyph from 10.27 to 10.67 and on to 10.7; down from
        // 20.4 to 20.
        assert!((x - 0.43).abs() < 1e-4 && (y + 0.4).abs() < 1e-4, "{x} {y}");
        let steps = (0..=40).map(|i| place(0.98 + 0.001 * i as f32).landing(7.07, 13.3)[1]);
        let steps: Vec<f32> = steps.collect();
        assert!(steps.windows(2).all(|w| (w[1] - w[0]).abs() < 0.03));
    }

    #[test]
    fn only_scaled_text_that_is_not_turned() {
        let place = |t| Place::new(t, [0.; 2], [0.; 2]).is_some();
        assert!(place([1.03, 0., 0., 1.03, 5., 5.]) && place([0.97, 0., 0., 1., 5., 5.]));
        assert!(!place([1., 0., 0., 1., 5.5, 5.]) && !place([1., 0.1, -0.1, 1., 5., 5.]));
        assert!(!place([3., 0., 0., 3., 5., 5.]) && !place([0., 0., 0., 0., 5., 5.]));
    }
}
