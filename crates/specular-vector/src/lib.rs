//! Vector scenes for 2D drawings.
//!
//! [`scene`] is the model a drawing format parses into ([`VectorScene`]); [`prep`] turns
//! it into a display list (dashes applied, text laid out with [`fonts`]); [`draw`] walks
//! that list for a view into a backend: [`raster`] on the CPU, vello on the GPU (in
//! `specular-render`).

pub mod draw;
pub mod fonts;
pub mod prep;
pub mod raster;
pub mod scene;
pub mod shx;

pub use kurbo;

/// A letter as placed on a page: points, y down.
#[derive(Clone, Debug, PartialEq)]
pub struct Letter {
    pub c: char,
    /// The start of its cell on the baseline.
    pub at: [f32; 2],
    /// From there to the end of its cell on the baseline.
    pub along: [f32; 2],
    /// One em up from the baseline.
    pub up: [f32; 2],
}

impl Letter {
    /// A letter `advance` wide at `at`, both in a space that `to_page` maps to the page; `up`
    /// is one em up in that space.
    pub fn new(c: char, to_page: kurbo::Affine, at: kurbo::Point, advance: f64, up: f64) -> Letter {
        let [xx, yx, xy, yy, ..] = to_page.as_coeffs();
        let p = to_page * at;
        Letter {
            c,
            at: [p.x as f32, p.y as f32],
            along: [(xx * advance) as f32, (yx * advance) as f32],
            up: [(xy * up) as f32, (yy * up) as f32],
        }
    }
}
pub use scene::*;
