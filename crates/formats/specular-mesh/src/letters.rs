//! Letters as flat surfaces. The fonts are the caller's: it gives the outlines of a line of
//! text, which become triangles here. Without them text is noted as not shown.

use std::sync::{Arc, OnceLock};

use crate::Result;
use crate::builder::{Affine, Builder};
use crate::curved::geom::{Frame, Surface};
use crate::curved::mesh::Face;

/// The font a line is set in.
#[derive(Clone, Copy, Debug, Default)]
pub struct Font<'a> {
    /// As the file names it: a font, or `SERIF`, `SANS` or `TYPEWRITER`; may be empty.
    pub family: &'a str,
    pub bold: bool,
    pub italic: bool,
}

/// A letter's outlines: closed lines, holes among them.
pub type Glyph = Vec<Vec<[f64; 2]>>;

/// A line of letters one unit tall, its baseline along x from the origin.
#[derive(Clone, Debug, Default)]
pub struct Line {
    pub glyphs: Vec<Glyph>,
    pub width: f64,
}

pub type Setter = fn(&str, &Font) -> Line;

static SETTER: OnceLock<Setter> = OnceLock::new();

/// Gives this crate letters, once for the program.
pub fn set_letters(f: Setter) {
    let _ = SETTER.set(f);
}

/// A line of letters; `None` where the program has none.
pub(crate) fn line(text: &str, font: &Font) -> Option<Line> {
    SETTER.get().map(|f| f(text, font))
}

/// Adds a line in the plane z = 0, each point of it moved by `place`.
pub(crate) fn add(
    b: &mut Builder,
    line: &Line,
    place: impl Fn([f64; 2]) -> [f64; 2],
    xf: &Affine,
    ink: [f32; 4],
) -> Result<()> {
    let up = Frame::new([0.0; 3], [0.0, 0.0, 1.0], Some([1.0, 0.0, 0.0]));
    let Some(plane) = up.map(|f| Arc::new(Surface::Plane(f))) else {
        return Ok(());
    };
    let faces: Vec<Face> = (line.glyphs.iter())
        .map(|g| Face {
            surface: Arc::clone(&plane),
            loops: (g.iter())
                .map(|l| {
                    l.iter()
                        .map(|p| place(*p))
                        .map(|p| [p[0], p[1], 0.0])
                        .collect()
                })
                .collect(),
            flip: false,
        })
        .collect();
    for (p, f) in crate::curved::patches(&faces).iter().zip(&faces) {
        if let Some(p) = p {
            crate::curved::add(b, p, xf)?;
            continue;
        }
        // Outlines that cross each other are drawn as they are.
        for l in &f.loops {
            let at = l.iter().chain(l.first());
            let at = at.map(|p| b.near.place(xf.exact(*p))).collect();
            b.strokes.line(at, Vec::new(), ink);
        }
    }
    Ok(())
}
