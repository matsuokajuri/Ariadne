//! EPUB 2 and 3 books, and others rewritten as such (Mobipocket, Kindle, FictionBook).
//!
//! [`Book::open`] reads the package only (container, OPF, table of contents, encryption):
//! metadata, cover and contents come at once, and a book locked with DRM is refused with the
//! scheme named. Fonts obfuscated with the IDPF or Adobe algorithm are de-obfuscated when
//! read; any other encrypted part refuses the whole book.
//!
//! [`Book::paginate`] lays the spine out into pages of a fixed size with an own block layout
//! (paragraphs, headings, emphasis, lists, simple tables, images, a small CSS cascade), the
//! text stack's shaping and line breaking (parley) inside each paragraph, and the book's
//! embedded fonts. Fixed-layout (pre-paginated) documents keep their page size; a page that
//! is just a picture is that picture, fitted. Page 0 is the cover. [`Pages::render`] draws a
//! page, or a region of it, at any scale on the CPU (glyph outlines through skrifa, filled
//! with tiny-skia), from any thread.

mod convert;
mod css;
mod fonts;
mod layout;
mod package;
mod render;
mod style;
mod xml;

use std::sync::Arc;

use specular_archive::{Archive, ByteSource};

pub use convert::fb2::is_fb2;
pub use convert::html::{HtmlDoc, HtmlSection, escape as html_escape};
pub use convert::kfx::is_kfx;
pub use convert::mobi::is_mobi;
pub use convert::{Builder, Toc};
pub use fonts::{PlatformFonts, platform_fonts, use_platform_fonts};
pub use layout::{LinkTo, Pages, TextLine};
pub use package::resolve;
pub use xml::{decode_entities as unescape, decode_named, decode_text};

/// Largest XHTML, CSS, NCX or OPF part read.
const MAX_TEXT_PART: u64 = 64 << 20;
/// Largest font or image part read.
const MAX_BINARY_PART: u64 = 256 << 20;

/// Why a book cannot be shown, in plain words.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum Error {
    #[error("this is not an EPUB book")]
    NotEpub,
    #[error("the book is damaged: {0}")]
    Damaged(String),
    #[error("the book has no pages that can be shown")]
    NoPages,
    #[error("{}", .0.message())]
    Drm(DrmScheme),
    #[error("the book is too large: {0}")]
    TooLarge(String),
    #[error("cancelled")]
    Cancelled,
    #[error("there is no page {0}")]
    NoSuchPage(usize),
    /// A book of a kind this build can't read, said why.
    #[error("{0}")]
    Unsupported(String),
}

/// A DRM scheme a locked book uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrmScheme {
    /// Adobe ADEPT (Adobe Digital Editions; also Barnes & Noble, Google Play, library loans).
    Adobe,
    /// Apple FairPlay (Apple Books).
    FairPlay,
    /// Readium LCP.
    Lcp,
    /// Kobo's own DRM.
    Kobo,
    /// Mobipocket or Amazon Kindle DRM.
    Kindle,
    /// Encrypted, scheme not recognised.
    Unknown,
}

impl DrmScheme {
    pub fn name(self) -> &'static str {
        match self {
            DrmScheme::Adobe => "Adobe DRM (ADEPT)",
            DrmScheme::FairPlay => "Apple FairPlay DRM",
            DrmScheme::Lcp => "Readium LCP DRM",
            DrmScheme::Kobo => "Kobo DRM",
            DrmScheme::Kindle => "Kindle DRM",
            DrmScheme::Unknown => "an unknown DRM scheme",
        }
    }

    fn message(self) -> String {
        match self {
            DrmScheme::Unknown => {
                "the book is encrypted with an unknown scheme and cannot be opened".into()
            }
            s => format!(
                "the book is locked with {} and can only be read in the shop's own app",
                s.name()
            ),
        }
    }
}

/// Opening options.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Archive limits (entries, sizes, ratios).
    pub archive: specular_archive::Limits,
    /// The character set of the text that is not UTF-8, when the reader chose one.
    pub charset: Option<&'static encoding_rs::Encoding>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Creator {
    pub name: String,
    /// MARC relator code (`aut`, `ill`, `edt`…) when given.
    pub role: Option<String>,
    pub file_as: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Layout {
    #[default]
    Reflowable,
    /// Fixed layout: every document is one page of its own size.
    PrePaginated,
}

/// Where a page lies when the book is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    /// Alone, across the middle.
    Center,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Direction {
    #[default]
    Default,
    Ltr,
    /// Pages turn right to left (manga, Arabic, Hebrew, vertical Japanese).
    Rtl,
}

/// What the package says about the book.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Metadata {
    pub title: Option<String>,
    pub creators: Vec<Creator>,
    pub publisher: Option<String>,
    pub languages: Vec<String>,
    pub date: Option<String>,
    /// The package's unique identifier.
    pub identifier: Option<String>,
    pub identifiers: Vec<String>,
    /// Plain text (markup removed).
    pub description: Option<String>,
    pub subjects: Vec<String>,
    pub rights: Option<String>,
    pub series: Option<String>,
    /// The package version: "2.0", "3.0", "3.3"…
    pub version: String,
    pub layout: Layout,
    pub direction: Direction,
    /// `dcterms:modified` (EPUB 3).
    pub modified: Option<String>,
}

/// One entry of the table of contents.
#[derive(Debug, Clone, PartialEq)]
pub struct TocEntry {
    pub title: String,
    /// 0 for the top level.
    pub depth: u32,
    /// The spine document it points into (index into the reading order); `None` when the
    /// target is not in the spine (or the entry is a heading without a link).
    pub spine: Option<usize>,
    pub fragment: Option<String>,
    /// The target's path in the archive ("" without a target).
    pub href: String,
}

/// A decoded picture, straight (not premultiplied) RGBA8.
#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Decodes the book's pictures (the viewer's own decoders).
pub trait ImageDecoder: Send + Sync {
    /// The picture in `bytes`, at most about `max_w` × `max_h` (it may be larger; the
    /// page scales it), or `None` when it cannot be decoded.
    fn decode(&self, bytes: &[u8], media_type: &str, max_w: u32, max_h: u32) -> Option<Image>;

    /// The picture's pixel size, cheaply if the format allows (by default it is decoded).
    fn size(&self, bytes: &[u8], media_type: &str) -> Option<(u32, u32)> {
        self.decode(bytes, media_type, 4096, 4096)
            .map(|i| (i.width, i.height))
    }
}

/// How pages are laid out.
#[derive(Debug, Clone, PartialEq)]
pub struct PageSetup {
    /// Reflowable page size in CSS px.
    pub width: f32,
    pub height: f32,
    /// Page margin (CSS px) of reflowable pages.
    pub margin: f32,
    /// Base font size (CSS px).
    pub font_size: f32,
    /// Look in the platform's fonts (else the bundled fonts and the book's only: the same
    /// pages everywhere).
    pub system_fonts: bool,
    /// The reader's own font: this family for every text of reflowable pages but monospaced
    /// ones, ahead of what the book names.
    pub font: Option<String>,
    /// The line heights of reflowable text times this (1 is the book's own); headings and
    /// preformatted text keep theirs.
    pub line_scale: f32,
}

impl Default for PageSetup {
    fn default() -> Self {
        PageSetup {
            width: 600.0,
            height: 900.0,
            margin: 40.0,
            font_size: 16.0,
            system_fonts: false,
            font: None,
            line_scale: 1.0,
        }
    }
}

/// What a book has that did not get onto its pages.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Unshown {
    /// The file ends too early: what came is shown.
    pub truncated: bool,
    /// Parts that are missing, damaged or of a kind that isn't known.
    pub parts: usize,
}

/// Whether `bytes` look like an EPUB: a ZIP whose first entry is `mimetype` holding
/// `application/epub+zip`, or a ZIP whose directory names `META-INF/container.xml` and an
/// `.opf` package.
pub fn is_epub(bytes: &[u8]) -> bool {
    if !bytes.starts_with(b"PK\x03\x04") {
        return false;
    }
    if bytes.len() > 58 && &bytes[30..38] == b"mimetype" {
        let tail = &bytes[38..bytes.len().min(38 + 80)];
        if tail
            .windows(20)
            .take(40)
            .any(|w| w == b"application/epub+zip")
        {
            return true;
        }
    }
    // The central directory sits at the end.
    let from = bytes.len().saturating_sub(1 << 20);
    let dir = &bytes[from..];
    let has = |n: &[u8]| dir.windows(n.len()).any(|w| w == n);
    has(b"META-INF/container.xml") && has(b".opf") && !has(b"ComicInfo.xml")
}

pub(crate) struct Inner {
    archive: Archive,
    /// The folder the whole book lies in, with its `/`: some are zipped along with it.
    root: String,
    pkg: package::Package,
    charset: Option<&'static encoding_rs::Encoding>,
    /// The set a book rewritten as EPUB was in ([`Book::charset`]).
    was_in: Option<&'static encoding_rs::Encoding>,
    unshown: Unshown,
}

/// An entry's bytes, with the memory budget's share of them: the reservation is held as
/// long as the bytes are (a font kept by the text stack keeps it too).
pub struct Part {
    bytes: Vec<u8>,
    held: specular_core::Reservation,
}

impl Part {
    /// The bytes, giving up the reservation.
    pub fn into_vec(self) -> Vec<u8> {
        self.bytes
    }

    /// The bytes and their reservation.
    pub fn into_parts(self) -> (Vec<u8>, specular_core::Reservation) {
        (self.bytes, self.held)
    }

    /// Bytes reserved for this part.
    pub fn reserved(&self) -> u64 {
        self.held.bytes()
    }
}

impl std::ops::Deref for Part {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        &self.bytes
    }
}

impl std::fmt::Debug for Part {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Part")
            .field("len", &self.bytes.len())
            .field("reserved", &self.held.bytes())
            .finish()
    }
}

impl PartialEq<Vec<u8>> for Part {
    fn eq(&self, other: &Vec<u8>) -> bool {
        self.bytes == *other
    }
}

/// Entry `i` of `archive` if it is at most `max` bytes, read with its reservation.
fn read_part(archive: &Archive, i: usize, max: u64) -> Option<Part> {
    if archive.entries()[i].size > max {
        return None;
    }
    let (bytes, held) = archive.read_reserved(i).ok()?;
    Some(Part { bytes, held })
}

/// Text the reader chose the character set of, as UTF-8. What is UTF-8 stays.
fn recoded(mut part: Part, path: &str, charset: Option<&'static encoding_rs::Encoding>) -> Part {
    const TEXTS: &[&str] = &[
        "xhtml", "html", "htm", "xht", "xml", "opf", "ncx", "css", "svg", "txt",
    ];
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    let known =
        |b: &[u8]| std::str::from_utf8(b).is_ok() || encoding_rs::Encoding::for_bom(b).is_some();
    if let Some(e) = charset
        && TEXTS.contains(&ext.as_str())
        && !known(&part.bytes)
    {
        let (text, _) = e.decode_without_bom_handling(&part.bytes);
        // The mark says that the declaration no longer holds.
        let text = format!("\u{feff}{text}").into_bytes();
        let more = text.len().saturating_sub(part.bytes.len()) as u64;
        if part.held.grow(more).is_ok() {
            part.bytes = text;
        }
    }
    part
}

impl Inner {
    /// An entry's bytes, de-obfuscated when it is an obfuscated font.
    pub(crate) fn read(&self, path: &str, max: u64) -> Option<Part> {
        let i = find(&self.archive, &self.root, path)?;
        let mut d = read_part(&self.archive, i, max)?;
        if let Some(o) = self.pkg.obfuscated.get(path) {
            o.undo(&mut d.bytes);
        }
        // Kindle books have pictures in JPEG XR, which browsers can't show.
        if convert::kfx::is_jxr(&d.bytes)
            && let Some(png) = convert::kfx::jxr_to_png(&d.bytes)
            && (d.held.grow(png.len().saturating_sub(d.bytes.len()) as u64)).is_ok()
        {
            d.bytes = png;
        }
        Some(recoded(d, path, self.charset))
    }
}

/// Where a file of the book that lies in `root` is.
fn find(archive: &Archive, root: &str, path: &str) -> Option<usize> {
    if root.is_empty() {
        return archive.find(path);
    }
    archive.find(&format!("{root}{path}"))
}

/// The folder in which the archive's book lies.
fn root_of(archive: &Archive) -> String {
    const CONTAINER: &str = "META-INF/container.xml";
    if archive.find(CONTAINER).is_some() {
        return String::new();
    }
    let all = archive.entries().iter().filter_map(|e| {
        let root = e.name.get(..e.name.len().checked_sub(CONTAINER.len())?)?;
        let rest = &e.name[root.len()..];
        (root.ends_with('/') && rest.eq_ignore_ascii_case(CONTAINER)).then_some(root)
    });
    all.min_by_key(|r| r.len()).unwrap_or_default().to_owned()
}

struct ArchiveReader<'a> {
    archive: &'a Archive,
    root: &'a str,
    charset: Option<&'static encoding_rs::Encoding>,
    /// The file was cut short ([`specular_archive::mend_zip`]), within this entry.
    torn: bool,
    partial: Option<String>,
}

impl package::Reader for ArchiveReader<'_> {
    fn read(&self, path: &str) -> Option<Part> {
        let i = find(self.archive, self.root, path)?;
        let part = read_part(self.archive, i, MAX_TEXT_PART)?;
        Some(recoded(part, path, self.charset))
    }

    fn exists(&self, path: &str) -> bool {
        find(self.archive, self.root, path).is_some()
    }

    fn stray_package(&self) -> Option<String> {
        let names = self.archive.entries().iter().map(|e| e.name.as_str());
        names
            .filter(|n| {
                n.rsplit_once('.')
                    .is_some_and(|(_, e)| e.eq_ignore_ascii_case("opf"))
            })
            .filter_map(|n| n.strip_prefix(self.root))
            .min_by_key(|n| n.len())
            .map(str::to_owned)
    }

    fn torn(&self) -> bool {
        self.torn
    }

    fn is_partial(&self, path: &str) -> bool {
        let p = self.partial.as_deref();
        p.and_then(|p| p.strip_prefix(self.root))
            .is_some_and(|p| p.eq_ignore_ascii_case(path))
    }

    fn paths(&self) -> Vec<String> {
        let names = self.archive.entries().iter().map(|e| e.name.as_str());
        names
            .filter_map(|n| n.strip_prefix(self.root))
            .map(str::to_owned)
            .collect()
    }
}

/// An opened book: package, metadata, contents. Cheap to clone (shared).
#[derive(Clone)]
pub struct Book {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Book {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Book")
            .field("title", &self.inner.pkg.metadata.title)
            .field("spine", &self.inner.pkg.spine.len())
            .finish()
    }
}

impl Book {
    /// Opens a Mobipocket, Kindle (MOBI, AZW, AZW3) or PalmDOC book, rewritten as EPUB.
    pub fn open_mobi(data: &[u8], opts: &Options) -> Result<Book, Error> {
        let (epub, was_in) = convert::mobi::to_epub(data, opts.charset)?;
        Book::package(epub, opts, was_in, Unshown::default())
    }

    /// Opens a Kindle KFX book, rewritten as EPUB.
    pub fn open_kfx(data: &[u8], opts: &Options) -> Result<Book, Error> {
        let (epub, unshown) = convert::kfx::to_epub(data)?;
        Book::package(epub, opts, None, unshown)
    }

    /// Opens a FictionBook 2 book (FB2, or one zipped alone), rewritten as EPUB.
    pub fn open_fb2(data: &[u8], opts: &Options) -> Result<Book, Error> {
        let (epub, was_in, truncated) = convert::fb2::to_epub(data, opts.charset)?;
        let unshown = Unshown {
            truncated,
            ..Unshown::default()
        };
        Book::package(epub, opts, was_in, unshown)
    }

    /// Opens a document another reader wrote as XHTML (Markdown, RTF), packaged as EPUB.
    pub fn open_html(doc: &HtmlDoc, opts: &Options) -> Result<Book, Error> {
        Book::open(convert::html::to_epub(doc)?, opts)
    }

    /// Reads the package of the EPUB in `data` (no page is laid out).
    pub fn open(data: impl ByteSource, opts: &Options) -> Result<Book, Error> {
        Book::package(data, opts, None, Unshown::default())
    }

    fn package(
        data: impl ByteSource,
        opts: &Options,
        was_in: Option<&'static encoding_rs::Encoding>,
        unshown: Unshown,
    ) -> Result<Book, Error> {
        let how = specular_archive::Options {
            limits: opts.archive.clone(),
            ..Default::default()
        };
        // Cut short: the chapters that came are shown.
        let mended = specular_archive::mend_zip(data.bytes());
        let torn = mended.is_some();
        let (archive, partial) = match mended {
            Some(m) => (Archive::from_bytes(m.bytes, how), m.partial),
            None => (Archive::from_bytes(data, how), None),
        };
        let archive = archive.map_err(|e| match e {
            specular_archive::Error::NotAnArchive => Error::NotEpub,
            specular_archive::Error::Limit(m) => Error::TooLarge(m),
            e => Error::Damaged(e.to_string()),
        })?;
        if archive.format() != specular_archive::Format::Zip {
            return Err(Error::NotEpub);
        }
        let root = root_of(&archive);
        let pkg = package::read_package(&ArchiveReader {
            archive: &archive,
            root: &root,
            charset: opts.charset,
            torn,
            partial,
        })?;
        if pkg.spine.is_empty() {
            return Err(Error::NoPages);
        }
        Ok(Book {
            inner: Arc::new(Inner {
                archive,
                root,
                pkg,
                charset: opts.charset,
                was_in,
                unshown,
            }),
        })
    }

    pub fn metadata(&self) -> &Metadata {
        &self.inner.pkg.metadata
    }

    /// The table of contents, flattened in reading order (see [`TocEntry::depth`]).
    pub fn toc(&self) -> &[TocEntry] {
        &self.inner.pkg.toc
    }

    /// The spine documents' archive paths, in reading order (linear ones, then the rest).
    pub fn spine(&self) -> Vec<&str> {
        let p = &self.inner.pkg;
        p.spine
            .iter()
            .map(|s| p.manifest[s.manifest].path.as_str())
            .collect()
    }

    /// Whether the pages have sizes of their own (all of the book's, or this document's).
    pub fn is_fixed(&self, spine: usize) -> bool {
        let p = &self.inner.pkg;
        let own = p.spine.get(spine).map_or("", |s| s.properties.as_str());
        if p.metadata.layout == Layout::PrePaginated {
            !own.contains("rendition:layout-reflowable")
        } else {
            own.contains("rendition:layout-pre-paginated")
        }
    }

    /// Which half of an opened spread this spine document asks for.
    pub fn side(&self, spine: usize) -> Option<Side> {
        let own = &self.inner.pkg.spine.get(spine)?.properties;
        own.split_whitespace()
            .find_map(|p| match p.strip_prefix("rendition:").unwrap_or(p) {
                "page-spread-left" => Some(Side::Left),
                "page-spread-right" => Some(Side::Right),
                "page-spread-center" => Some(Side::Center),
                _ => None,
            })
    }

    /// The size of fixed-layout pages that do not tell their own.
    pub fn viewport(&self) -> Option<(f32, f32)> {
        self.inner.pkg.viewport
    }

    /// Whether the package names a cover picture or page.
    pub fn names_cover(&self) -> bool {
        let p = &self.inner.pkg;
        p.cover_image.is_some() || p.cover_page.is_some()
    }

    /// The files the package lists: path and media type.
    pub fn files(&self) -> impl Iterator<Item = (&str, &str)> {
        let all = self.inner.pkg.manifest.iter();
        all.map(|m| (m.path.as_str(), m.media_type.as_str()))
    }

    /// The package file's path.
    pub fn package_path(&self) -> &str {
        &self.inner.pkg.opf_path
    }

    /// Paths of the fonts that were obfuscated (de-obfuscated when read).
    pub fn obfuscated_fonts(&self) -> Vec<&str> {
        let mut v: Vec<&str> = self
            .inner
            .pkg
            .obfuscated
            .keys()
            .map(String::as_str)
            .collect();
        v.sort_unstable();
        v
    }

    /// Paths of the book's embedded font files (manifest items with a font media type or a
    /// font extension), sorted.
    pub fn font_paths(&self) -> Vec<&str> {
        let mut v: Vec<&str> = self
            .inner
            .pkg
            .manifest
            .iter()
            .filter(|m| {
                let ext = m.path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
                m.media_type.starts_with("font/")
                    || m.media_type.starts_with("application/font")
                    || m.media_type.starts_with("application/x-font")
                    || m.media_type == "application/vnd.ms-opentype"
                    || matches!(
                        ext.as_str(),
                        "ttf" | "otf" | "woff" | "woff2" | "ttc" | "otc"
                    )
            })
            .map(|m| m.path.as_str())
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    /// An entry's bytes (fonts de-obfuscated), with their reservation.
    pub fn read(&self, path: &str) -> Option<Part> {
        self.inner.read(path, MAX_BINARY_PART)
    }

    /// The cover picture's path, without reading it.
    pub fn cover_path(&self) -> Option<String> {
        layout::cover_path(&self.inner)
    }

    /// The cover picture's bytes and media type.
    pub fn cover(&self) -> Option<(Part, String)> {
        let path = self.cover_path()?;
        let bytes = self.inner.read(&path, MAX_BINARY_PART)?;
        Some((bytes, self.media_type_of(&path)))
    }

    /// The media type the manifest gives `path`, else one guessed from its extension.
    pub fn media_type_of(&self, path: &str) -> String {
        media_type_in(&self.inner.pkg, path)
    }

    /// The character set a Mobipocket or FictionBook book was read in, where one may doubt it
    /// ([`decode_named`]). An EPUB's documents may each be in their own.
    pub fn was_in(&self) -> Option<&'static encoding_rs::Encoding> {
        self.inner.was_in
    }

    /// What of a book in another format is not in the EPUB it was rewritten as. Pictures that
    /// are missing are known when pages are drawn ([`Pages::lost_images`]).
    pub fn unshown(&self) -> Unshown {
        self.inner.unshown
    }

    /// Lays the book out into pages. Slow for long books (all of the text is shaped);
    /// `cancel` is polled between paragraphs.
    pub fn paginate(
        &self,
        setup: &PageSetup,
        images: Arc<dyn ImageDecoder>,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Pages, Error> {
        layout::paginate(self.inner.clone(), setup, images, cancel)
    }
}

/// The media type a package gives a file; its name says more than "some bytes" does.
pub(crate) fn media_type_in(p: &package::Package, path: &str) -> String {
    p.item_by_path(path)
        .map(|i| p.manifest[i].media_type.clone())
        .filter(|m| !m.is_empty() && m != "application/octet-stream")
        .unwrap_or_else(|| media_type_from_name(path).to_owned())
}

pub(crate) fn media_type_from_name(path: &str) -> &'static str {
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "xhtml" | "xht" => "application/xhtml+xml",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        _ => "application/octet-stream",
    }
}
