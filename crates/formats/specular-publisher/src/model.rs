//! A publication as read from either kind of file, ready to be written as HTML.

use std::collections::HashMap;
use std::sync::Arc;

use crate::Missing;
use crate::pictures::Picture;
use crate::shape::{Props, Rgb, Shape};
use crate::text::Story;

#[derive(Default)]
pub(crate) struct Doc {
    /// Width and height of the pages in points.
    pub size: (f64, f64),
    pub palette: Vec<Rgb>,
    pub pages: Vec<Sheet>,
    pub masters: Vec<Sheet>,
    pub stories: HashMap<u32, Story>,
    pub pictures: Vec<Picture>,
    /// What to fall back on for a font that is not installed.
    pub generic: HashMap<String, &'static str>,
    /// Text always runs around whatever lies on its frame.
    pub always_around: bool,
    pub missing: Missing,
    pub truncated: bool,
}

/// A page, or a master page, whose objects lie under those of the pages that use it.
#[derive(Default)]
pub(crate) struct Sheet {
    pub name: String,
    /// Which of the masters.
    pub master: Option<usize>,
    /// Bottom to top.
    pub shapes: Vec<Shape>,
    pub background: Option<Shape>,
}

impl Doc {
    /// Moves everything from places relative to the middle of the page to its corner.
    pub fn place_from_middle(&mut self) {
        fn shift(shapes: &mut [Shape], by: (f64, f64)) {
            for s in shapes {
                s.rect[0] += by.0;
                s.rect[1] += by.1;
                shift(Arc::make_mut(&mut s.kids).as_mut_slice(), by);
            }
        }
        let by = (self.size.0 / 2.0, self.size.1 / 2.0);
        for sheet in self.pages.iter_mut().chain(&mut self.masters) {
            shift(&mut sheet.shapes, by);
            if let Some(b) = &mut sheet.background {
                b.rect = [0.0, 0.0, self.size.0, self.size.1];
            }
        }
    }
}

/// Outlines a rectangle on some sides: left, top, right, bottom as width (points) and colour.
pub(crate) fn set_sides(props: &mut Props, sides: [(f64, u32); 4]) {
    for (i, (width, color)) in sides.into_iter().enumerate() {
        let base = 0x540 + 0x40 * i as u16;
        props.set(base, color);
        props.set(base + 11, (width * crate::shape::EMU) as u32);
        props.set_flag(base + 0x3F, 3, width > 0.0);
    }
    // The lines lie inside the frame.
    props.set_flag(511, 6, true);
}
