//! The text a page draws, glyph by glyph in drawing order, with where each one stands.

use hayro::hayro_interpret::font::{Glyph, GlyphRun};
use hayro::hayro_interpret::hayro_cmap::{BfString, WritingMode};
use hayro::hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
    InterpreterCache, SoftMask, interpret_page,
};
use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object::{Dict, Object, String as PdfString};
use hayro::kurbo::{Affine, BezPath, Point, Rect, Shape};

use crate::tags::{Pieces, Tag};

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

/// What a page shows: its text, the boxes of its pictures (left, top, right, bottom in points
/// from the page's top left corner), and what a tagged document says of its parts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Content {
    pub words: Vec<Word>,
    pub pictures: Vec<[f32; 4]>,
    pub tags: Vec<(Tag, [f32; 4])>,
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
    marks: Vec<Mark>,
    pieces: Pieces,
}

struct Mark {
    text: Option<(String, usize)>,
    /// Its number on the page.
    id: Option<i64>,
}

impl Reader {
    /// Something is drawn in `area`.
    fn piece(&mut self, area: impl FnOnce() -> Rect) {
        let Some(id) = self.marks.iter().rev().find_map(|m| m.id) else {
            return;
        };
        let mut r = area();
        if let Some(c) = self.clips.last() {
            r = r.intersect(*c);
        }
        if r.is_finite() && r.width() >= 0.0 && r.height() >= 0.0 {
            self.pieces.add(id, r);
        }
    }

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
        self.piece(|| Rect::from_points(from, from + along + up * 0.6));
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
    fn draw_path(&mut self, path: &BezPath, props: DrawProps<'a>, _: &DrawMode) {
        self.piece(|| props.transform.transform_rect_bbox(path.bounding_box()));
    }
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
        let own = Rect::new(0.0, 0.0, image.width().into(), image.height().into());
        self.piece(|| props.transform.transform_rect_bbox(own));
        // A stencil is drawn like text, in one colour.
        if !matches!(image, Image::Raster(_)) || self.pictures.len() >= MAX_PICTURES {
            return;
        }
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
        let id = properties.and_then(|p| p.get::<Object<'_>>(b"MCID"));
        self.marks.push(Mark {
            text: text.map(|t| (t, self.out.len())),
            id: match id {
                Some(Object::Number(n)) => Some(n.as_i64()),
                _ => None,
            },
        });
    }
    fn end_marked_content(&mut self) {
        let Some((text, from)) = self.marks.pop().and_then(|m| m.text) else {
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
pub(crate) fn read(
    pdf: &Pdf,
    (index, turn): (usize, u8),
    overlay: Option<&Pdf>,
) -> Option<Content> {
    let mut reader = Reader::default();
    walk(pdf, (index, turn), &mut reader)?;
    reader.marks.clear();
    let tags = crate::tags::read(pdf, index, &reader.pieces);
    if let Some(over) = overlay {
        walk(over, (0, turn), &mut reader)?;
    }
    Some(Content {
        words: reader.out,
        pictures: reader.pictures,
        tags,
    })
}

fn walk(pdf: &Pdf, (index, turn): (usize, u8), reader: &mut Reader) -> Option<()> {
    let page = pdf.pages().get(index)?;
    let transform = crate::placed(page, turn);
    let (w, h) = crate::size(page, turn);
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
