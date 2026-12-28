//! Reads Microsoft Publisher files (Publisher 97, 98, 2000 and 2002 to 2019) and turns every page
//! into HTML and SVG.
//!
//! ```no_run
//! let data = std::fs::read("leaflet.pub")?;
//! let publication = specular_publisher::open(&data)?;
//! for page in &publication.pages {
//!     println!("{} x {} points: {}", page.size.0, page.size.1, page.html);
//! }
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! To print a publication, put [`Publication::css`], every [`Page::html`] and [`FLOW`] into one
//! document, replace each `pic:N` (in `src` or `href`) by the picture with that number, and call
//! the script's function `pubFlow()` once pictures and fonts are loaded. It measures the text, so
//! it needs a browser; it also moves the text that does not fit into a frame on to the next frame
//! of its story, which may be on another page. It returns the number of stories that are longer
//! than their frames, for which Publisher does not print the rest either; those frames get the
//! attribute `data-overset`.
//!
//! How the objects of a page are written:
//! - `<div class="o" data-shape="N">` is an object, turned and placed; `N` is its place in
//!   [`Page::shapes`]. A group has its objects inside.
//! - `<svg class="g">` in it is what it looks like without text, in points. A caller that draws
//!   Office shapes better can put its own drawing there, from [`Shape::kind`] and
//!   [`Shape::properties`].
//! - `<div class="frame" id="fS-P" data-story="S" data-part="P" data-next="…">` holds text: part
//!   `P` of the frames of story `S`, and the frame the text goes on in.
//! - `<div class="cell">` is a cell of a table.

mod blocks;
mod bytes;
mod contents;
mod escher;
mod geometry;
mod html;
mod model;
mod old;
mod pictures;
mod quill;
mod shape;
mod summary;
mod svg;
mod text;

use specular_cfb::Cfb;

pub use pictures::Picture;
pub use shape::{Props, Shape};

/// JavaScript with the function `pubFlow(root = document.body)`; see the start of this page.
pub const FLOW: &str = include_str!("flow.js");

#[derive(Debug)]
pub struct Publication {
    pub pages: Vec<Page>,
    /// The pictures the pages refer to as `pic:0` and so on.
    pub pictures: Vec<Picture>,
    /// The colours of the scheme, which colours like `0x08000003` in [`Props`] refer to.
    pub palette: Vec<[u8; 3]>,
    /// For all pages together.
    pub css: String,
    pub missing: Missing,
    /// The file is cut off or damaged, or larger than what is read at most: there may be more.
    pub truncated: bool,
    pub title: Option<String>,
    pub author: Option<String>,
}

#[derive(Debug)]
pub struct Page {
    /// One element of the size of the page.
    pub html: String,
    /// Width and height in points.
    pub size: (f64, f64),
    /// As the file gives it; mostly empty.
    pub name: String,
    /// The objects in the HTML, those of the master page first.
    pub shapes: Vec<Shape>,
}

/// How often something in the file is left out or only drawn roughly. What is on a master page
/// counts for each page that shows it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Missing {
    /// Frames made of small pictures, drawn as plain lines.
    pub border_art: u32,
    /// Table cells that may have lines or colours of their own, which are not drawn.
    pub cell_formats: u32,
    /// Shadows, double lines and the like that look simpler; solid shapes drawn flat.
    pub effects: u32,
    /// Marks in the text for something else than the page number, shown as they are.
    pub fields: u32,
    /// Fills of a kind that is not known, drawn as one colour.
    pub fills: u32,
    /// Fonts embedded in the file, which are not used.
    pub fonts: u32,
    /// Objects of other programs and unknown ones, left out.
    pub objects: u32,
    /// Paragraphs with formats that are not known, or shown in a simpler way.
    pub paragraphs: u32,
    /// Pictures without usable data, left out.
    pub pictures: u32,
    /// Shapes with an outline that is not known, drawn as rectangles.
    pub shapes: u32,
    /// Frames or cells whose text was not found.
    pub stories: u32,
    /// Tab stops that may be other than plain ones on the left.
    pub tabs: u32,
    /// Bent or slanted WordArt, drawn straight.
    pub word_art: u32,
    /// Objects that text runs around, but not as closely as in Publisher.
    pub wraps: u32,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("not a Publisher file")]
    NotPublisher,
    #[error("no pages found")]
    NoPages,
    #[error(transparent)]
    Container(#[from] specular_cfb::Error),
}

const CONTENTS: &str = "Contents";
const TEXT: &str = "Quill/QuillSub/CONTENTS";
const DRAWING: &str = "Escher/EscherStm";
const DELAYED: &str = "Escher/EscherDelayStm";

/// What the first bytes of the pages say: the number of the format.
fn version(contents: &[u8]) -> Option<u8> {
    match contents {
        [0xE8, 0xAC, v @ (0x22 | 0x2C), 0, ..] => Some(*v),
        _ => None,
    }
}

/// Tells a Publisher file from others.
pub fn sniff(data: &[u8]) -> bool {
    specular_cfb::sniff(data)
        && Cfb::open(data)
            .and_then(|f| Ok(version(&f.read(CONTENTS)?).is_some()))
            .unwrap_or(false)
}

pub fn open(data: &[u8]) -> Result<Publication, Error> {
    let file = Cfb::open(data)?;
    let mut doc = model::Doc::default();
    let mut read = |name: &str, needed: bool| match file.read(name) {
        Ok(d) => d,
        Err(_) => {
            doc.truncated |= needed || file.exists(name);
            Default::default()
        }
    };
    let contents = read(CONTENTS, true);
    let version = version(&contents).ok_or(Error::NotPublisher)?;
    let text = read(TEXT, version == 0x2C);
    let (drawing, delayed) = (read(DRAWING, version == 0x2C), read(DELAYED, false));
    let about = read("\u{5}SummaryInformation", false);

    if !text.is_empty() {
        let text = quill::read(&text);
        doc.stories = text.stories;
        doc.missing.tabs = text.tabs;
        doc.truncated |= text.truncated;
    }
    if version == 0x2C {
        contents::read(&contents, &drawing, &delayed, &mut doc)
    } else {
        // Where these files have something in the newer records is not known.
        doc.missing.objects += escher::read(&drawing).shapes.len() as u32;
        old::read(&contents, file.exists(TEXT), &mut doc)
    }
    .ok_or(Error::NoPages)?;
    if doc.pages.is_empty() || !(doc.size.0 > 0.0 && doc.size.1 > 0.0) {
        return Err(Error::NoPages);
    }
    let (title, author) = summary::read(&about);
    Ok(Publication {
        title,
        author,
        ..html::write(doc)
    })
}
