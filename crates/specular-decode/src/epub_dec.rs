//! EPUB 2 and 3 books (`specular-epub`): every laid-out page is a session page, from the
//! cover. Reflowable books are laid out at 600 × 900 CSS px with the bundled fonts and the
//! book's own (the same pages on every machine); fixed-layout pages keep their own size.
//! Pictures in the book are decoded with our own decoders.
//!
//! Like PDF, a page's full raster is the page at 288 dpi (CSS px are 0.75 pt), doubled
//! until crisp and capped ([`crate::pdf_dec::raster_size`]); every scale and region renders
//! from the laid-out page. The table of contents ([`Session::contents`]) gives each entry's
//! page. Locked books (DRM) are refused with the scheme's name.

use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use specular_core::{CancelToken, Orientation, PixelLayout, Raster, RasterPlane, Source};
use specular_epub::{Book, Direction, Layout, LinkTo, PageSetup, Pages};

use crate::page_text::{LinkTarget, PageLink, PageText};
use crate::remark::Unshown;
use crate::{
    BookModel, ContentsEntry, DecodeError, DecodeRequest, Decoder, Format, ImageInfo, PageLabel,
    Rect, Result, Session,
};

/// CSS px per point.
const PX_PER_PT: f32 = 4.0 / 3.0;

/// Page setup for the reflowable books opened from now on; `None` uses the defaults. Text
/// documents ([`open_document`]) don't follow it.
static PAGE: Mutex<Option<(f32, f32, f32, f32)>> = Mutex::new(None);

/// Lays out the reflowable books opened from now on for pages of `width` × `height` with
/// `margin` around the text and `font_size` as the base font size (all CSS px).
pub fn set_book_page(width: f32, height: f32, margin: f32, font_size: f32) {
    let page = (
        width.clamp(200.0, 2000.0),
        height.clamp(200.0, 4000.0),
        margin.clamp(0.0, 90.0),
        font_size.clamp(6.0, 64.0),
    );
    *PAGE.lock().unwrap_or_else(PoisonError::into_inner) = Some(page);
}

/// The reader's own font and line spacing for the reflowable books opened from now on.
static TEXT: Mutex<(Option<String>, f32)> = Mutex::new((None, 1.0));

/// Sets the reflowable books opened from now on in `font` (`None` leaves it to the book), with
/// line heights `line_scale` times the book's.
pub fn set_book_text(font: Option<String>, line_scale: f32) {
    *TEXT.lock().unwrap_or_else(PoisonError::into_inner) = (font, line_scale);
}

/// The largest picture decoded for a page (pixels).
const MAX_PICTURE_PIXELS: u64 = 64_000_000;

/// RGBA rows `w` × `h` turned upright as `o` says (a flip first, then quarter turns
/// clockwise).
fn oriented(o: Orientation, w: u32, h: u32, rgba: Vec<u8>) -> (u32, u32, Vec<u8>) {
    let (turns, flip) = o.to_rotation_flip();
    if turns == 0 && !flip {
        return (w, h, rgba);
    }
    let (w, h) = (w as usize, h as usize);
    let px = |x: usize, y: usize| {
        let x = if flip { w - 1 - x } else { x };
        let i = (y * w + x) * 4;
        [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
    };
    let (ow, oh) = if turns % 2 == 1 { (h, w) } else { (w, h) };
    let mut out = Vec::with_capacity(ow * oh * 4);
    for oy in 0..oh {
        for ox in 0..ow {
            // The stored pixel that lands at (ox, oy).
            let (x, y) = match turns {
                1 => (oy, h - 1 - ox),
                2 => (w - 1 - ox, h - 1 - oy),
                3 => (w - 1 - oy, ox),
                _ => (ox, oy),
            };
            out.extend_from_slice(&px(x, y));
        }
    }
    (ow as u32, oh as u32, out)
}

/// The book's pictures through our decoders, at the smallest native scale still as large as
/// asked.
/// Decodes the book's pictures; `0` is the book (pictures are nested inside it).
struct Pictures(Arc<Source>);

/// A file name for a picture of `media_type`, so formats chosen by extension (SVG) open.
fn picture_name(media_type: &str) -> &'static str {
    match media_type {
        "image/svg+xml" => "picture.svg",
        "image/jpeg" => "picture.jpg",
        "image/png" => "picture.png",
        "image/gif" => "picture.gif",
        "image/webp" => "picture.webp",
        "image/avif" => "picture.avif",
        "image/jxl" => "picture.jxl",
        _ => "picture",
    }
}

impl specular_epub::ImageDecoder for Pictures {
    fn decode(
        &self,
        bytes: &[u8],
        media_type: &str,
        max_w: u32,
        max_h: u32,
    ) -> Option<specular_epub::Image> {
        let session = crate::svg::registry()
            .open(Arc::new(
                Source::from_vec(picture_name(media_type), bytes.to_vec()).within(&self.0),
            ))
            .ok()?;
        let info = session.info();
        let (w, h) = info.display_size();
        if u64::from(w) * u64::from(h) > MAX_PICTURE_PIXELS {
            specular_log::debug!(target: specular_log::DECODE, "EPUB picture of {w}×{h} px not loaded: too large");
            return None;
        }
        // A drawing is drawn as large as it is shown, not enlarged from its own size.
        let zoom =
            (f64::from(max_w) / f64::from(w.max(1))).min(f64::from(max_h) / f64::from(h.max(1)));
        if zoom > 1.0 {
            let of = |v: u32| (f64::from(v) * zoom).round() as u32;
            let (x, y, w, h) = (0, 0, of(w), of(h));
            if u64::from(w) * u64::from(h) <= MAX_PICTURE_PIXELS
                && let Some(Ok(r)) =
                    session.decode_zoomed(zoom, Rect { x, y, w, h }, &CancelToken::new())
            {
                let (width, height, rgba) = crate::svg::to_rgba8(r)?;
                return Some(specular_epub::Image {
                    width,
                    height,
                    rgba,
                });
            }
        }
        // The coarsest native scale that still covers the box asked for.
        let scale = info
            .scales
            .iter()
            .copied()
            .filter(|&s| w.div_ceil(s) >= max_w.min(w) && h.div_ceil(s) >= max_h.min(h))
            .max()
            .unwrap_or(1);
        let r = session
            .decode(&DecodeRequest::full(scale), &CancelToken::new())
            .ok()?;
        let (rw, rh, rgba) = crate::svg::to_rgba8(r)?;
        let (rw, rh, rgba) = oriented(info.orientation, rw, rh, rgba);
        Some(specular_epub::Image {
            width: rw,
            height: rh,
            rgba,
        })
    }

    fn size(&self, bytes: &[u8], media_type: &str) -> Option<(u32, u32)> {
        let session = crate::svg::registry()
            .open(Arc::new(
                Source::from_vec(picture_name(media_type), bytes.to_vec()).within(&self.0),
            ))
            .ok()?;
        // A small drawing is read enlarged; on the page it is as large as it says.
        natural(bytes, &session.info().coding).or_else(|| Some(session.info().display_size()))
    }
}

/// The size an SVG gives itself in both directions; one that names none fills the width.
fn natural(bytes: &[u8], coding: &str) -> Option<(u32, u32)> {
    let (w, h) = coding
        .strip_prefix("vector ")?
        .split_once(',')?
        .0
        .split_once('×')?;
    let from = bytes.windows(4).position(|w| w == b"<svg")?;
    let tag = &bytes[from..];
    let tag = &tag[..tag.iter().position(|b| *b == b'>')?];
    let tag = String::from_utf8_lossy(tag);
    let says = |n: &str| {
        let value = tag.split(n).nth(1)?.trim_start_matches(['"', '\'']);
        value.split(['"', '\'']).next().filter(|v| !v.contains('%'))
    };
    says(" width=").and(says(" height="))?;
    Some((w.parse().ok()?, h.parse().ok()?)).filter(|(w, h)| *w > 0 && *h > 0)
}

pub struct EpubDecoder;

impl Decoder for EpubDecoder {
    fn format(&self) -> Format {
        Format::Epub
    }
    /// No signature of its own (a ZIP package): the `mimetype` member or the container.
    fn probe(&self, head: &[u8]) -> bool {
        specular_epub::is_epub(head)
    }
    fn probe_file(&self, data: &[u8]) -> bool {
        specular_epub::is_epub(data)
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["epub"]
    }
    fn open(&self, source: Arc<Source>) -> Result<Arc<dyn Session>> {
        let book = Book::open(source.clone(), &Default::default()).map_err(map_err)?;
        open_book(book, source, Format::Epub)
    }
}

fn map_err(e: specular_epub::Error) -> DecodeError {
    use specular_epub::Error as E;
    match e {
        E::Drm(_) | E::NotEpub | E::Unsupported(_) => DecodeError::Unsupported(e.to_string()),
        E::Cancelled => DecodeError::Cancelled,
        // `TooLarge` too: only a file made to blow up has more in it than the limits allow
        // (`DecodeError::TooLarge` is about pictures).
        e => DecodeError::Malformed(e.to_string()),
    }
}

/// Whether `d` is a ZIP whose first member is an `.fb2` (a `.fb2.zip`).
fn zipped_fb2(d: &[u8]) -> bool {
    if !d.starts_with(b"PK\x03\x04") || d.len() < 30 {
        return false;
    }
    let n = usize::from(u16::from_le_bytes([d[26], d[27]]));
    d.get(30..30 + n)
        .is_some_and(|name| name.to_ascii_lowercase().ends_with(b".fb2"))
}

/// Mobipocket, Kindle (KFX too) and FictionBook books: rewritten as EPUB (`specular-epub`),
/// then shown like one.
pub struct EbookDecoder(pub Format);

impl EbookDecoder {
    fn book(&self, data: &[u8]) -> std::result::Result<Book, specular_epub::Error> {
        match self.0 {
            Format::Fb2 => Book::open_fb2(data, &Default::default()),
            _ if specular_epub::is_kfx(data) => Book::open_kfx(data, &Default::default()),
            _ => Book::open_mobi(data, &Default::default()),
        }
    }
}

impl Decoder for EbookDecoder {
    fn format(&self) -> Format {
        self.0
    }
    fn probe(&self, head: &[u8]) -> bool {
        match self.0 {
            Format::Fb2 => specular_epub::is_fb2(head) || zipped_fb2(head),
            _ => specular_epub::is_mobi(head) || specular_epub::is_kfx(head),
        }
    }
    /// The Palm database's type sits at byte 60, past the usual probe head.
    fn probe_file(&self, data: &[u8]) -> bool {
        self.probe(&data[..data.len().min(4096)])
    }
    fn extensions(&self) -> &'static [&'static str] {
        match self.0 {
            Format::Fb2 => &["fb2", "fb2.zip"],
            _ => &["mobi", "prc", "azw", "azw3", "kfx"],
        }
    }
    fn open(&self, source: Arc<Source>) -> Result<Arc<dyn Session>> {
        let book = self.book(source.bytes()).map_err(map_err)?;
        open_book(book, source, self.0)
    }
}

/// A Mobipocket, Kindle or FictionBook book's cover standing for it (thumbnails), as
/// [`open_cover`] does for EPUB.
pub(crate) fn ebook_cover(source: &Arc<Source>) -> Option<Arc<dyn Session>> {
    let d = source.bytes();
    let format = if specular_epub::is_mobi(d) || specular_epub::is_kfx(d) {
        Format::Mobi
    } else if specular_epub::is_fb2(d) || zipped_fb2(d) {
        Format::Fb2
    } else {
        return None;
    };
    let book = EbookDecoder(format).book(d).ok()?;
    cover_session(source, &book, format)
}

/// Lays `book` out and shows it as the content of `source`.
pub fn open_book(book: Book, source: Arc<Source>, format: Format) -> Result<Arc<dyn Session>> {
    let mut setup = PageSetup::default();
    if let Some(p) = *PAGE.lock().unwrap_or_else(PoisonError::into_inner) {
        (setup.width, setup.height, setup.margin, setup.font_size) = p;
    }
    lay_out(book, source, format, setup)
}

/// A text document written as a book (Markdown, subtitles…): always on the default page, not
/// on the one the reader's books are fitted to.
pub(crate) fn open_document(
    book: Book,
    source: Arc<Source>,
    format: Format,
) -> Result<Arc<dyn Session>> {
    lay_out(book, source, format, PageSetup::default())
}

fn lay_out(
    book: Book,
    source: Arc<Source>,
    format: Format,
    mut setup: PageSetup,
) -> Result<Arc<dyn Session>> {
    (setup.font, setup.line_scale) = TEXT.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let pages = book
        .paginate(&setup, Arc::new(Pictures(source.clone())), &|| false)
        .map_err(map_err)?;
    if pages.is_empty() {
        return Err(DecodeError::Malformed(
            "the book has no pages that can be shown".into(),
        ));
    }
    let contents: Arc<[ContentsEntry]> = book
        .toc()
        .iter()
        .enumerate()
        .map(|(i, e)| ContentsEntry {
            title: e.title.trim().into(),
            depth: e.depth,
            page: pages.toc_page(i).and_then(|p| u32::try_from(p).ok()),
        })
        .collect();
    let mut model = book_model(&book, pages.len());
    if model.fixed_layout {
        model.sides = (0..pages.len())
            .map(|i| book.side(pages.spine_of(i)?))
            .collect();
    }
    let shared = Arc::new(Shared {
        book,
        pages,
        contents,
        model,
        source,
        format,
        chapters: OnceLock::new(),
    });
    Ok(Arc::new(EpubSession::new(shared, 0)?))
}

/// What `book` says about itself.
pub fn book_model(book: &Book, pages: usize) -> BookModel {
    let m = book.metadata();
    let fonts = book.font_paths().len();
    BookModel {
        title: m.title.clone(),
        authors: m
            .creators
            .iter()
            .filter(|c| c.role.as_deref().is_none_or(|r| r == "aut"))
            .map(|c| c.name.clone())
            .collect(),
        publisher: m.publisher.clone(),
        language: m.languages.first().cloned(),
        date: m.date.clone(),
        identifier: m.identifier.clone(),
        subjects: m.subjects.clone(),
        rights: m.rights.clone(),
        version: Some(m.version.clone()).filter(|v| !v.is_empty()),
        fixed_layout: m.layout == Layout::PrePaginated,
        right_to_left: m.direction == Direction::Rtl,
        sides: Vec::new(),
        contents: book.toc().len(),
        pages,
        fonts,
        obfuscated_fonts: book.obfuscated_fonts().len(),
    }
}

struct Shared {
    book: Book,
    pages: Pages,
    contents: Arc<[ContentsEntry]>,
    model: BookModel,
    source: Arc<Source>,
    /// EPUB, or the format rewritten as EPUB (MOBI, KFX, FB2).
    format: Format,
    /// The chapter title of every page (from the contents), made once.
    chapters: OnceLock<Vec<Option<Arc<str>>>>,
}

impl Shared {
    fn chapter(&self, page: usize) -> Option<Arc<str>> {
        let titles = self
            .chapters
            .get_or_init(|| chapters(&self.contents, self.pages.len()));
        titles.get(page).cloned().flatten()
    }
}

/// The chapter each of `pages` pages belongs to, from the contents.
pub fn chapters(contents: &[ContentsEntry], pages: usize) -> Vec<Option<Arc<str>>> {
    let mut out: Vec<Option<Arc<str>>> = vec![None; pages];
    // Entries in reading order: each one names the pages from its own to the next.
    let mut starts: Vec<(usize, Arc<str>)> = contents
        .iter()
        .filter_map(|e| Some((e.page? as usize, e.title.clone())))
        .filter(|(_, t)| !t.is_empty())
        .collect();
    starts.sort_by_key(|s| s.0);
    for (k, (p, t)) in starts.iter().enumerate() {
        let end = starts
            .get(k + 1)
            .map_or(pages, |n| n.0.max(*p + 1))
            .min(pages);
        for slot in out.iter_mut().take(end).skip(*p) {
            *slot = Some(t.clone());
        }
    }
    out
}

struct EpubSession {
    shared: Arc<Shared>,
    page: u32,
    info: ImageInfo,
    /// The page's size in CSS px.
    css: (f32, f32),
}

impl EpubSession {
    fn new(shared: Arc<Shared>, page: u32) -> Result<EpubSession> {
        let css = shared
            .pages
            .page_size(page as usize)
            .ok_or_else(|| DecodeError::Unsupported(format!("no page {page}")))?;
        let (pw, ph) = (css.0 / PX_PER_PT, css.1 / PX_PER_PT);
        let (w, h, k) = crate::pdf_dec::raster_size(pw, ph)
            .ok_or_else(|| DecodeError::Malformed("page without a size".into()))?;
        let m = shared.book.metadata();
        let layout = if m.layout == Layout::PrePaginated {
            "fixed layout"
        } else {
            "reflowable"
        };
        let info = ImageInfo {
            format: shared.format,
            width: w,
            height: h,
            orientation: Orientation::NORMAL,
            icc_profile: None,
            has_alpha: false,
            bit_depth: 8,
            progressive: false,
            coding: format!(
                "{}, {layout}, {:.0}×{:.0} px page, rendered at {:.0} dpi",
                match shared.format {
                    Format::Epub => format!("EPUB {}", m.version),
                    f => named(f, &shared.source).to_owned(),
                },
                css.0,
                css.1,
                k * 72.0
            ),
            embedded_preview: None,
            fast_regions: true,
            scales: &[1, 2, 4, 8],
        };
        Ok(EpubSession {
            shared,
            page,
            info,
            css,
        })
    }
}

impl EpubSession {
    /// The part `region` of the page at `k` device px per CSS px.
    fn render(&self, k: f32, region: Rect, scale: u32) -> Result<Raster> {
        let Rect { x, y, w, h } = region;
        let img = self
            .shared
            .pages
            .render(self.page as usize, k, Some((x, y, w, h)))
            .map_err(|e| match e {
                specular_epub::Error::Cancelled => DecodeError::Cancelled,
                specular_epub::Error::TooLarge(_) => DecodeError::TooLarge,
                e => DecodeError::Malformed(e.to_string()),
            })?;
        if img.width != w || img.height != h || img.rgba.len() != w as usize * h as usize * 4 {
            return Err(DecodeError::Malformed(
                "page rendered at the wrong size".into(),
            ));
        }
        Ok(Raster {
            width: w,
            height: h,
            origin: (x, y),
            scale,
            layout: PixelLayout::Rgba,
            planes: vec![RasterPlane {
                width: w,
                height: h,
                stride: w as usize * 4,
                data: img.rgba,
                h_div: 1,
                v_div: 1,
            }],
            truncated: false,
        })
    }
}

impl Session for EpubSession {
    fn unshown(&self) -> Vec<Unshown> {
        let book = &self.shared.book;
        let lost = |p: &&str| {
            let kind = book.media_type_of(p);
            let picture = kind.starts_with("image/") && kind != "image/svg+xml";
            !picture && book.read(p).is_none()
        };
        let rewritten = book.unshown();
        let mut out = vec![Unshown::Damaged(
            book.spine().iter().filter(|p| lost(p)).count() + rewritten.parts,
        )];
        if rewritten.truncated {
            out.push(Unshown::Pages {
                all: None,
                lacking: 0,
            });
        }
        if self.shared.pages.lost_images() > 0 {
            out.push(Unshown::Pictures);
        }
        if self.shared.pages.media() > 0 {
            out.push(Unshown::Media);
        }
        out
    }
    fn info(&self) -> &ImageInfo {
        &self.info
    }
    fn alpha(&self) -> Option<crate::Alpha> {
        None
    }
    fn source(&self) -> &Arc<Source> {
        &self.shared.source
    }
    fn decode_preview(&self) -> Option<Result<Raster>> {
        None
    }
    fn decode(&self, req: &DecodeRequest, cancel: &CancelToken) -> Result<Raster> {
        if cancel.is_cancelled() {
            return Err(DecodeError::Cancelled);
        }
        let scale = req.scale.clamp(1, 8);
        let (sw, sh) = (
            self.info.width.div_ceil(scale),
            self.info.height.div_ceil(scale),
        );
        let (x, y, w, h) = match req.region {
            Some(Rect { x, y, w, h }) => {
                let x = x.min(sw);
                let y = y.min(sh);
                (x, y, w.min(sw - x), h.min(sh - y))
            }
            None => (0, 0, sw, sh),
        };
        if w == 0 || h == 0 {
            return Err(DecodeError::Unsupported("empty region".into()));
        }
        // Device px per CSS px at this scale.
        self.render(sw as f32 / self.css.0, Rect { x, y, w, h }, scale)
    }
    fn decode_zoomed(
        &self,
        zoom: f64,
        region: Rect,
        _cancel: &CancelToken,
    ) -> Option<Result<Raster>> {
        let k = (f64::from(self.info.width) * zoom / f64::from(self.css.0)) as f32;
        Some(self.render(k, region, 1))
    }
    fn decode_memory(&self, req: &DecodeRequest) -> u64 {
        let s = req.scale.clamp(1, 8);
        let px = match req.region {
            Some(r) => u64::from(r.w) * u64::from(r.h),
            None => {
                u64::from(self.info.width.div_ceil(s)) * u64::from(self.info.height.div_ceil(s))
            }
        };
        // The output, the rasteriser's canvas and the page's decoded pictures.
        px * 4 * 2 + (32 << 20)
    }
    fn colour_model(&self) -> Option<&'static str> {
        Some("RGB")
    }
    fn page_count(&self) -> u32 {
        u32::try_from(self.shared.pages.len()).unwrap_or(u32::MAX)
    }
    fn page_index(&self) -> u32 {
        self.page
    }
    fn page_label(&self) -> Option<PageLabel> {
        self.shared
            .chapter(self.page as usize)
            .map(|title| PageLabel::Chapter { title })
    }
    fn open_page(&self, page: u32) -> Result<Arc<dyn Session>> {
        Ok(Arc::new(EpubSession::new(self.shared.clone(), page)?))
    }
    fn page_text(&self, _cancel: &CancelToken) -> Option<Result<Arc<PageText>>> {
        let (page, (w, h)) = (self.page as usize, self.css);
        let mut out = PageText::default();
        for l in self.shared.pages.text(page) {
            let chars = l.chars.iter().copied();
            out.push_row(l.rtl, l.wraps, (l.top, l.bottom), chars, self.css);
        }
        out.links = self
            .shared
            .pages
            .links(page)
            .map(|(a, to)| PageLink {
                areas: vec![[a[0] / w, a[1] / h, a[2] / w, a[3] / h]],
                to: match to {
                    LinkTo::Page(p) => LinkTarget::Page(u32::try_from(*p).unwrap_or(0), None),
                    LinkTo::Address(s) => LinkTarget::Web(s.as_str().into()),
                },
            })
            .collect();
        let headings = self.shared.pages.headings(page).into_iter();
        out.heads = headings
            .map(|(a, level)| ([a[0] / w, a[1] / h, a[2] / w, a[3] / h], level))
            .collect();
        for (a, alt) in self.shared.pages.pictures(page) {
            let a = [a[0] / w, a[1] / h, a[2] / w, a[3] / h];
            out.pictures.push(a);
            out.told.extend(alt.map(|s| (a, Arc::clone(s))));
        }
        Some(Ok(Arc::new(out)))
    }
    fn contents(&self) -> Option<Arc<[ContentsEntry]>> {
        (!self.shared.contents.is_empty()).then(|| self.shared.contents.clone())
    }
    fn book(&self) -> Option<&BookModel> {
        Some(&self.shared.model)
    }
    fn embedded_xmp(&self) -> Option<Vec<u8>> {
        let m = &self.shared.model;
        specular_pdf::Info {
            title: m.title.clone(),
            author: Some(m.authors.join(", ")).filter(|a| !a.is_empty()),
            subject: None,
            keywords: Some(m.subjects.join(", ")).filter(|s| !s.is_empty()),
            creator: None,
            producer: None,
        }
        .to_xmp()
    }
}

/// A book's cover picture standing for the book (thumbnails): no page is laid out, which
/// for a long book takes seconds. `None` when the book has no cover picture or it does not
/// decode (the first page is then laid out as usual).
pub(crate) fn open_cover(source: &Arc<Source>) -> Option<Arc<dyn Session>> {
    let book = Book::open(source.clone(), &Default::default()).ok()?;
    cover_session(source, &book, Format::Epub)
}

fn cover_session(source: &Arc<Source>, book: &Book, format: Format) -> Option<Arc<dyn Session>> {
    let (part, media_type) = book.cover()?;
    let name = source.path().with_file_name(picture_name(&media_type));
    // The picture's bytes keep their reservation for as long as the source holds them.
    let (bytes, held) = part.into_parts();
    let inner = crate::svg::registry()
        .open(Arc::new(
            Source::from_vec(name, bytes)
                .with_reservation(held)
                .within(source),
        ))
        .ok()?;
    let mut info = inner.info().clone();
    info.format = format;
    info.coding = match format {
        Format::Epub => format!("EPUB {}, cover", book.metadata().version),
        f => format!("{}, cover", named(f, source)),
    };
    Some(Arc::new(CoverSession {
        inner,
        info,
        source: source.clone(),
    }))
}

/// What the format of a rewritten book is called: KFX books open as Kindle books of the older
/// kind do, and are not MOBI files.
fn named(format: Format, source: &Source) -> &'static str {
    if format == Format::Mobi && specular_epub::is_kfx(source.bytes()) {
        "KFX"
    } else {
        format.name()
    }
}

struct CoverSession {
    inner: Arc<dyn Session>,
    info: ImageInfo,
    source: Arc<Source>,
}

impl Session for CoverSession {
    fn info(&self) -> &ImageInfo {
        &self.info
    }
    fn source(&self) -> &Arc<Source> {
        &self.source
    }
    fn alpha(&self) -> Option<crate::Alpha> {
        self.inner.alpha()
    }
    fn decode_preview(&self) -> Option<Result<Raster>> {
        self.inner.decode_preview()
    }
    fn decode(&self, req: &DecodeRequest, cancel: &CancelToken) -> Result<Raster> {
        self.inner.decode(req, cancel)
    }
    fn decode_memory(&self, req: &DecodeRequest) -> u64 {
        self.inner.decode_memory(req)
    }
    fn colour_model(&self) -> Option<&'static str> {
        self.inner.colour_model()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_turn_upright() {
        // 2 × 1: red, green.
        let px = vec![255, 0, 0, 255, 0, 255, 0, 255];
        // A quarter turn clockwise (EXIF 6): red on top.
        let (w, h, d) = oriented(Orientation(6), 2, 1, px.clone());
        assert_eq!((w, h), (1, 2));
        assert_eq!(&d[..4], &[255, 0, 0, 255]);
        // Mirrored (EXIF 2): green first.
        let (_, _, d) = oriented(Orientation(2), 2, 1, px.clone());
        assert_eq!(&d[..4], &[0, 255, 0, 255]);
        // Three quarter turns (EXIF 8): green on top.
        let (_, _, d) = oriented(Orientation(8), 2, 1, px);
        assert_eq!(&d[..4], &[0, 255, 0, 255]);
    }
}
