//! The text a page draws, glyph by glyph in drawing order, with where each one stands.

use hayro::hayro_interpret::font::{Glyph, GlyphRun};
use hayro::hayro_interpret::hayro_cmap::{BfString, WritingMode};
use hayro::hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
    InterpreterCache, SoftMask, TransformExt, interpret_page,
};
use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object::{Dict, String as PdfString};
use hayro::kurbo::{Affine, BezPath, Point, Rect, Shape};

/// A glyph and the text it stands for, in points from the page's top left corner, y down.
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub text: Box<str>,
    /// The start of its cell on the baseline.
    pub at: [f32; 2],
    /// From there to the end of its cell.
    pub along: [f32; 2],
    /// One em up from the baseline.
    pub up: [f32; 2],
    /// Set in vertical writing.
    pub vertical: bool,
}

/// What a page shows: its text, and the boxes of its pictures (left, top, right, bottom in
/// points from the page's top left corner).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Content {
    pub words: Vec<Word>,
    pub pictures: Vec<[f32; 4]>,
}

/// Glyphs kept of one page; pages with more are maps and plots.
const MAX_GLYPHS: usize = 1 << 20;
/// Pictures kept of one page: one cut into more strips than this is not worth telling.
const MAX_PICTURES: usize = 4096;

#[derive(Default)]
struct Reader {
    out: Vec<Word>,
    pictures: Vec<[f32; 4]>,
    clips: Vec<Rect>,
    /// Marked content being read, with the text that replaces it and where in `out` it began.
    marks: Vec<Option<(String, usize)>>,
}

impl Reader {
    fn glyph(&mut self, g: &Glyph<'_>, place: Affine, vertical: bool) {
        let text: Box<str> = match g.as_unicode() {
            Some(BfString::Char(c)) => c.to_string().into(),
            Some(BfString::String(s)) => s.into(),
            // Without any table to go by, the codes of most such fonts are plain ASCII.
            None => match u8::try_from(g.char_code()) {
                Ok(c @ 0x21..=0x7e) => char::from(c).to_string().into(),
                _ => "\u{fffd}".into(),
            },
        };
        if text.is_empty() {
            return;
        }
        let width = match g {
            Glyph::Outline(g) => g.advance_width(),
            Glyph::Type3(g) => g.advance_width(),
        };
        let from = place * Point::ZERO;
        let along = place * Point::new(f64::from(width.unwrap_or(500.0)), 0.0) - from;
        let up = place * Point::new(0.0, 1000.0) - from;
        if self
            .clips
            .last()
            .is_some_and(|c| !c.contains(from + along * 0.5 + up * 0.3))
        {
            return;
        }
        self.out.push(Word {
            text,
            at: [from.x as f32, from.y as f32],
            along: [along.x as f32, along.y as f32],
            up: [up.x as f32, up.y as f32],
            vertical,
        });
    }
}

impl<'a> Device<'a> for Reader {
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, clip: &ClipPath) {
        let r = clip.path.bounding_box();
        self.clips
            .push(self.clips.last().map_or(r, |c| c.intersect(r)));
    }
    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<SoftMask<'a>>,
        _: BlendMode,
        _: bool,
        _: bool,
    ) {
    }
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, _: &DrawMode) {
        let vertical = run.writing_mode() == WritingMode::Vertical;
        for g in run.glyphs() {
            if self.out.len() >= MAX_GLYPHS {
                return;
            }
            self.glyph(g, props.transform * g.transform(), vertical);
        }
    }
    fn draw_image(&mut self, image: Image<'a, '_>, props: ImageDrawProps<'a>) {
        // A stencil is drawn like text, in one colour.
        if !matches!(image, Image::Raster(_)) || self.pictures.len() >= MAX_PICTURES {
            return;
        }
        let own = Rect::new(0.0, 0.0, image.width().into(), image.height().into());
        let mut r = props.transform.transform_rect_bbox(own);
        if let Some(c) = self.clips.last() {
            r = r.intersect(*c);
        }
        if r.width() > 0.5 && r.height() > 0.5 {
            self.pictures
                .push([r.x0 as f32, r.y0 as f32, r.x1 as f32, r.y1 as f32]);
        }
    }
    fn pop_clip(&mut self) {
        self.clips.pop();
    }
    fn pop_transparency_group(&mut self) {}
    fn begin_marked_content(&mut self, _: &[u8], properties: Option<&Dict<'_>>) {
        let text = properties
            .and_then(|p| p.get::<PdfString<'_>>(b"ActualText"))
            .map(|s| crate::decode_text_string(s.as_bytes()).unwrap_or_default());
        self.marks.push(text.map(|t| (t, self.out.len())));
    }
    fn end_marked_content(&mut self) {
        let Some(Some((text, from))) = self.marks.pop() else {
            return;
        };
        replace(&mut self.out, from, &text);
    }
}

/// Puts `text` in place of what the glyphs from `from` on say.
fn replace(out: &mut Vec<Word>, from: usize, text: &str) {
    let (Some(first), Some(last)) = (out.get(from), out.last()) else {
        return;
    };
    let n = text.chars().count();
    if n == out.len() - from {
        for (w, c) in out[from..].iter_mut().zip(text.chars()) {
            w.text = c.to_string().into();
        }
    } else if n == 0 {
        out.truncate(from);
    } else {
        // One cell over all of them, shared out among the characters.
        let end = [last.at[0] + last.along[0], last.at[1] + last.along[1]];
        let mut one = first.clone();
        one.text = text.into();
        if !one.vertical {
            one.along = [end[0] - one.at[0], end[1] - one.at[1]];
        }
        out.truncate(from);
        out.push(one);
    }
}

/// `overlay`: the page's looks that the document leaves out.
pub(crate) fn read(pdf: &Pdf, index: usize, overlay: Option<&Pdf>) -> Option<Content> {
    let mut reader = Reader::default();
    walk(pdf, index, &mut reader)?;
    if let Some(over) = overlay {
        walk(over, 0, &mut reader)?;
    }
    Some(Content {
        words: reader.out,
        pictures: reader.pictures,
    })
}

fn walk(pdf: &Pdf, index: usize, reader: &mut Reader) -> Option<()> {
    let page = pdf.pages().get(index)?;
    let transform = page.initial_transform(true).to_kurbo();
    let (w, h) = page.render_dimensions();
    let cache = InterpreterCache::new();
    let mut context = Context::new(
        transform,
        Rect::new(0.0, 0.0, f64::from(w), f64::from(h)),
        &cache,
        page.xref(),
        crate::settings(),
    );
    interpret_page(page, &mut context, reader);
    Some(())
}
