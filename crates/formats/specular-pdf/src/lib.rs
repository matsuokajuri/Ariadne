//! PDF and Adobe Illustrator pages through hayro, and EPS previews.
//!
//! [`Document`] wraps a parsed `hayro` PDF: page count, page sizes in points, document info and
//! XMP, and [`Document::render`], which rasterises any rectangle of a page at any scale onto an
//! opaque white background. Regions render directly (a translated transform), so deep zoom and
//! tiles cost only the pixels asked for.
//!
//! Bounds: hayro reads only the bytes it is given. It has no JavaScript, no network and no
//! external-file access, and it never looks up a system font (the standard 14 fonts and the
//! predefined CMaps are compiled in) unless the application passes [`use_platform_fonts`] a way
//! to. Renders run on their own thread
//! so a pathological page can be timed out or cancelled. hayro cannot be interrupted, so a
//! timed-out render is abandoned: it finishes in the background and is counted, and while
//! [`MAX_ABANDONED`] such renders are still running new ones wait, then fail.
//!
//! [`eps`] reads the previews of Encapsulated PostScript files: the TIFF or WMF section of a DOS
//! EPS binary header, and the EPSI hex preview in the comments. PostScript itself is never run.

pub mod annotate;
mod appear;
mod binding;
mod cmaps;
pub mod embed;
pub mod eps;
#[doc(hidden)]
pub mod fixture;
pub mod geo;
mod guard;
mod links;
pub mod measure;
mod mend;
mod remarks;
mod tags;
mod text;
pub mod textdoc;
mod words;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use hayro::hayro_interpret::font::FontQuery;
use hayro::hayro_interpret::{InterpreterSettings, InterpreterWarning, TransformExt};
use hayro::hayro_syntax::object::{Dict, Stream};
use hayro::hayro_syntax::page::Page;
use hayro::hayro_syntax::{DecryptionError, LoadPdfError, Pdf, PdfVersion};
use hayro::kurbo::Affine;
use hayro::vello_cpu::{self, PixmapMut, RasterizerSettings, RenderContext, TargetInit};
use hayro::{RenderCache, RenderSettings};

pub use binding::Binding;
pub use hayro::hayro_interpret::font::{FallbackFontQuery, FontData};
pub use hayro::hayro_interpret::hayro_cmap::CidFamily;
pub use links::{Bookmark, Link, Place, Target};
pub use remarks::{Mark, Remark, State};
pub use tags::Tag;
pub use text::{Info, decode_text_string};
pub use words::{Content, Word};

/// The largest side a single render may have (vello_cpu's pixmaps are `u16` wide).
pub const MAX_RENDER_SIDE: u32 = u16::MAX as u32;
/// The largest single render, in pixels (1 GiB of RGBA).
pub const MAX_RENDER_PIXELS: u64 = 256 * 1024 * 1024;
/// Default time one render may take before it is abandoned.
pub const RENDER_TIMEOUT: Duration = Duration::from_secs(30);
/// Abandoned (timed-out or cancelled) renders that may still be running before new renders are
/// refused.
pub const MAX_ABANDONED: usize = 4;
/// The largest XMP packet read from the document catalog.
const MAX_XMP_BYTES: usize = 4 * 1024 * 1024;
/// Stack of a render thread: content streams nest (forms in patterns in forms…).
const RENDER_STACK: usize = 64 * 1024 * 1024;

/// Why a document cannot be opened.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OpenError {
    /// The document needs a password to be read.
    #[error("password-protected PDF: not shown")]
    Protected,
    /// The document is encrypted for certificates, and [`use_certificates`] has none of them.
    #[error("PDF encrypted for certificates that are not here")]
    NoCertificate,
    /// The document is encrypted in a way that cannot be read.
    #[error("encrypted PDF with an unsupported or damaged encryption")]
    UnsupportedEncryption,
    /// Not a readable PDF.
    #[error("damaged or invalid PDF")]
    Invalid,
    /// A readable PDF without pages.
    #[error("PDF without pages")]
    NoPages,
}

/// Why a render failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RenderError {
    /// No such page.
    #[error("page {0} does not exist")]
    NoSuchPage(usize),
    /// The requested raster is empty or larger than the render bounds.
    #[error("page raster {0}×{1} is outside the render bounds")]
    TooLarge(u32, u32),
    /// The page took longer than the timeout.
    #[error("page took longer than {0} s to render")]
    Timeout(u64),
    /// The caller cancelled the render.
    #[error("cancelled")]
    Cancelled,
    /// Earlier renders are still running after being abandoned.
    #[error("earlier pages are still rendering")]
    Busy,
    /// The renderer failed (panicked) on this page.
    #[error("the PDF renderer failed on this page")]
    Failed,
    /// The page draws the same shapes too many times over to render (nested forms).
    #[error("the page is too complex to draw")]
    TooComplex,
}

/// The rectangle of a page to render, in output pixels, and the page's scale.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RenderRequest {
    /// Zero-based page index.
    pub page: usize,
    /// Output pixels per point, horizontally.
    pub scale_x: f64,
    /// Output pixels per point, vertically.
    pub scale_y: f64,
    /// Left edge of the region in the scaled page raster.
    pub x: u32,
    /// Top edge of the region in the scaled page raster.
    pub y: u32,
    /// Region width in pixels.
    pub width: u32,
    /// Region height in pixels.
    pub height: u32,
}

/// A parsed PDF (or PDF-compatible Illustrator) document.
pub struct Document {
    pdf: Arc<Pdf>,
    /// Whether every function is shallow enough to render (see `guard`), found on first render.
    bounded: Arc<OnceLock<bool>>,
    /// Whether each page's work fits [`guard::MAX_PAGE_WORK`], found on its first render.
    work: Arc<std::sync::Mutex<HashMap<usize, bool>>>,
    /// Page and name lookups of links, made on first use.
    places: Arc<OnceLock<links::Places>>,
    /// What pages' annotations and fields leave to the reader to draw.
    overlays: Arc<Overlays>,
    /// A picture on a page rendered so far couldn't be decoded.
    lost_pictures: Arc<AtomicBool>,
    /// The file stops early or is damaged at its end.
    mended: Option<Mended>,
    /// Quarters every page is turned clockwise, beyond its own rotation.
    turn: u8,
}

/// The looks that pages leave out, drawn on first use.
#[derive(Default)]
struct Overlays(std::sync::Mutex<HashMap<usize, Option<Arc<Pdf>>>>);

/// Overlays kept.
const MAX_OVERLAYS: usize = 256;

impl Overlays {
    fn get(&self, pdf: &Pdf, index: usize) -> Option<Arc<Pdf>> {
        let lock = || {
            self.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        };
        if let Some(o) = lock().get(&index) {
            return o.clone();
        }
        let made = appear::overlay(pdf, index).map(Arc::new);
        let mut all = lock();
        if all.len() >= MAX_OVERLAYS {
            all.clear();
        }
        all.insert(index, made.clone());
        made
    }
}

impl std::fmt::Debug for Document {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Document")
            .field("pages", &self.page_count())
            .finish()
    }
}

/// Whether `head` starts like a PDF: `%PDF-` within the first 1024 bytes (the specification
/// allows leading garbage, and Illustrator files start with it directly).
pub fn looks_like_pdf(head: &[u8]) -> bool {
    let head = &head[..head.len().min(1024)];
    head.windows(5).any(|w| w == b"%PDF-")
}

impl Document {
    /// Parses a document. An empty user password is tried, so files that are only
    /// owner-protected (printing or copying restrictions) open, then those of [`use_passwords`];
    /// anything that needs another password is [`OpenError::Protected`].
    pub fn open<T: AsRef<[u8]> + Send + Sync + 'static>(data: Arc<T>) -> Result<Self, OpenError> {
        let mut pdf = Pdf::new(Arc::clone(&data));
        if let Err(LoadPdfError::Decryption(DecryptionError::PasswordProtected)) = pdf
            && let Some(passwords) = PASSWORDS.get()
        {
            let mut open = passwords()
                .into_iter()
                .filter_map(|p| Pdf::new_with_password(Arc::clone(&data), &p).ok());
            pdf = open
                .next()
                .ok_or(LoadPdfError::Decryption(DecryptionError::PasswordProtected));
        }
        // What is left of a file that stops early.
        let (whole, pages) = match &pdf {
            Ok(p) => (!mend::is_cut((*data).as_ref()), p.pages().len()),
            Err(LoadPdfError::Invalid) => (false, 0),
            Err(_) => (true, 0),
        };
        let mut mended = None;
        if !whole || pages == 0 {
            let better = mend::mend((*data).as_ref(), &Self::open_copy)
                .and_then(|(copy, m)| Some((Self::open_copy(copy)?, m)))
                // Without its key, for one, nothing on them can be read.
                .filter(|(p, _)| p.pages().iter().any(Self::has_content));
            // The library takes anything with `/Contents` for a page, also a comment, and those
            // whose content did not arrive.
            let own = pdf.as_ref().map_or(0, |p| {
                let pages = p.pages().iter();
                pages.filter(|p| Self::has_content(p)).count()
            });
            match better {
                Some((p, m)) if p.pages().len() >= own => {
                    pdf = Ok(p);
                    mended = Some(m);
                }
                _ if own > 0 => mended = Some(Mended::default()),
                _ if pages > 0 => return Err(OpenError::NoPages),
                _ => {}
            }
        }
        let pdf = pdf.map_err(|e| match e {
            LoadPdfError::Decryption(DecryptionError::PasswordProtected) => OpenError::Protected,
            LoadPdfError::Decryption(DecryptionError::NoCertificate) => OpenError::NoCertificate,
            LoadPdfError::Decryption(_) => OpenError::UnsupportedEncryption,
            LoadPdfError::Invalid => OpenError::Invalid,
        })?;
        if pdf.pages().is_empty() {
            return Err(OpenError::NoPages);
        }
        Ok(Self {
            pdf: Arc::new(pdf),
            bounded: Arc::default(),
            work: Arc::default(),
            places: Arc::default(),
            overlays: Arc::default(),
            lost_pictures: Arc::default(),
            mended,
            turn: 0,
        })
    }

    /// The document with every page turned `quarters` more quarters clockwise.
    #[must_use]
    pub fn turned(mut self, quarters: u8) -> Self {
        self.turn = quarters % 4;
        self
    }

    fn has_content(page: &Page<'_>) -> bool {
        page.page_stream().is_some_and(|s| !s.is_empty())
    }

    fn open_copy(data: Vec<u8>) -> Option<Pdf> {
        let data = Arc::new(data);
        if let Ok(p) = Pdf::new(Arc::clone(&data)) {
            return Some(p);
        }
        let passwords = PASSWORDS.get()?();
        let mut open = passwords
            .into_iter()
            .filter_map(|p| Pdf::new_with_password(Arc::clone(&data), &p).ok());
        open.next()
    }

    /// What is missing of a file that stops early, or is damaged at its end.
    pub fn mended(&self) -> Option<Mended> {
        self.mended
    }

    /// Number of pages (at least one).
    pub fn page_count(&self) -> usize {
        self.pdf.pages().len()
    }

    /// Size of page `index` in points (1/72 inch), with the page's rotation applied; `None` for
    /// a missing page. Degenerate boxes come back as hayro reports them; callers clamp.
    pub fn page_size(&self, index: usize) -> Option<(f32, f32)> {
        let p = self.pdf.pages().get(index)?;
        Some(size(p, self.turn))
    }

    /// The PDF version, e.g. `"1.7"`.
    pub fn version(&self) -> &'static str {
        match self.pdf.version() {
            PdfVersion::Pdf10 => "1.0",
            PdfVersion::Pdf11 => "1.1",
            PdfVersion::Pdf12 => "1.2",
            PdfVersion::Pdf13 => "1.3",
            PdfVersion::Pdf14 => "1.4",
            PdfVersion::Pdf15 => "1.5",
            PdfVersion::Pdf16 => "1.6",
            PdfVersion::Pdf17 => "1.7",
            PdfVersion::Pdf20 => "2.0",
        }
    }

    /// The document information dictionary, decoded.
    pub fn info(&self) -> Info {
        Info::from_metadata(self.pdf.metadata())
    }

    /// The document's XMP packet: the catalog's `/Metadata` stream when there is one, otherwise
    /// one synthesised from the information dictionary (title, author, subject, keywords,
    /// creator, producer). `None` when there is neither.
    pub fn xmp(&self) -> Option<Vec<u8>> {
        self.catalog_xmp().or_else(|| self.info().to_xmp())
    }

    fn catalog_xmp(&self) -> Option<Vec<u8>> {
        let xref = self.pdf.xref();
        let catalog = xref.get::<Dict<'_>>(xref.root_id())?;
        let stream = catalog.get::<Stream<'_>>(b"Metadata")?;
        if stream.raw_data().len() > MAX_XMP_BYTES {
            return None;
        }
        let data = stream.decoded().ok()?;
        if data.len() > MAX_XMP_BYTES || !data.windows(9).any(|w| w == b"x:xmpmeta") {
            return None;
        }
        Some(data.into_owned())
    }

    /// Renders `req` with the default timeout. See [`Document::render_with`].
    pub fn render(
        &self,
        req: RenderRequest,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Vec<u8>, RenderError> {
        self.render_with(req, cancelled, RENDER_TIMEOUT)
    }

    /// Renders a region of a page to straight RGBA8 (`width × height × 4` bytes, every pixel
    /// opaque: pages are composited on white, as printed). `cancelled` is polled while the page
    /// renders; on cancellation or timeout the render is abandoned (see the crate docs).
    pub fn render_with(
        &self,
        req: RenderRequest,
        cancelled: &dyn Fn() -> bool,
        timeout: Duration,
    ) -> Result<Vec<u8>, RenderError> {
        if req.page >= self.page_count() {
            return Err(RenderError::NoSuchPage(req.page));
        }
        let (w, h) = (req.width, req.height);
        if w == 0
            || h == 0
            || w > MAX_RENDER_SIDE
            || h > MAX_RENDER_SIDE
            || u64::from(w) * u64::from(h) > MAX_RENDER_PIXELS
            || !(req.scale_x.is_finite() && req.scale_x > 0.0)
            || !(req.scale_y.is_finite() && req.scale_y > 0.0)
        {
            return Err(RenderError::TooLarge(w, h));
        }
        let overlays = Arc::clone(&self.overlays);
        let lost = Arc::clone(&self.lost_pictures);
        let turn = self.turn;
        self.drawing(req.page, cancelled, timeout, move |pdf| {
            let over = overlays.get(pdf, req.page);
            render_page(pdf, (req, turn), over.as_deref(), &lost)
        })
    }

    /// Whether a picture on one of the pages rendered so far couldn't be decoded, and was left
    /// out.
    pub fn lost_pictures(&self) -> bool {
        self.lost_pictures.load(Ordering::Relaxed)
    }

    /// The text page `index` draws, in drawing order.
    pub fn words(
        &self,
        index: usize,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Vec<Word>, RenderError> {
        self.content(index, cancelled).map(|c| c.words)
    }

    /// The text page `index` draws, in drawing order, where its pictures are, and what the
    /// document says of its parts.
    pub fn content(
        &self,
        index: usize,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Content, RenderError> {
        if index >= self.page_count() {
            return Err(RenderError::NoSuchPage(index));
        }
        let overlays = Arc::clone(&self.overlays);
        let turn = self.turn;
        self.drawing(index, cancelled, RENDER_TIMEOUT, move |pdf| {
            words::read(pdf, (index, turn), overlays.get(pdf, index).as_deref())
        })
    }

    /// The links on page `index`.
    pub fn links(
        &self,
        index: usize,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Vec<Link>, RenderError> {
        let (places, turn) = (Arc::clone(&self.places), self.turn);
        self.apart(cancelled, RENDER_TIMEOUT, move |pdf| {
            let places = places.get_or_init(|| links::Places::new(pdf, turn));
            links::links(pdf, places, (index, turn)).ok_or(RenderError::NoSuchPage(index))
        })
    }

    /// The document's named places: page and points below its upper edge.
    pub fn places(
        &self,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<HashMap<Vec<u8>, Place>, RenderError> {
        let (places, turn) = (Arc::clone(&self.places), self.turn);
        self.apart(cancelled, RENDER_TIMEOUT, move |pdf| {
            let places = places.get_or_init(|| links::Places::new(pdf, turn));
            Ok(places.named(pdf))
        })
    }

    /// The document's outline, in order; empty without one.
    pub fn outline(&self, cancelled: &dyn Fn() -> bool) -> Result<Vec<Bookmark>, RenderError> {
        let (places, turn) = (Arc::clone(&self.places), self.turn);
        self.apart(cancelled, RENDER_TIMEOUT, move |pdf| {
            let places = places.get_or_init(|| links::Places::new(pdf, turn));
            Ok(links::outline(pdf, places))
        })
    }

    /// What readers wrote on the pages, page by page and down each, every remark followed by its
    /// answers.
    pub fn remarks(&self, cancelled: &dyn Fn() -> bool) -> Result<Vec<Remark>, RenderError> {
        let turn = self.turn;
        let all = move |pdf: &Pdf| Ok(remarks::all(pdf, turn));
        self.apart(cancelled, RENDER_TIMEOUT, all)
    }

    /// What the pages are numbered and which way the book opens.
    pub fn binding(&self) -> Binding {
        self.apart(&|| false, RENDER_TIMEOUT, |pdf| Ok(binding::read(pdf)))
            .unwrap_or_default()
    }

    /// The names of the files the document carries.
    pub fn attachments(&self) -> Vec<String> {
        let read = |pdf: &Pdf| Ok(remarks::attachments(pdf));
        self.apart(&|| false, RENDER_TIMEOUT, read)
            .unwrap_or_default()
    }

    /// Whether the pages have sounds or videos to play, and whether they have models to turn.
    pub fn media(&self) -> (bool, bool) {
        let read = |pdf: &Pdf| Ok(remarks::media(pdf));
        self.apart(&|| false, RENDER_TIMEOUT, read)
            .unwrap_or_default()
    }

    /// Whether the pages only stand in for a form that a program lays out (dynamic XFA), which
    /// is not shown.
    pub fn is_live_form(&self) -> bool {
        let read = |pdf: &Pdf| Ok(remarks::is_live_form(pdf));
        self.apart(&|| false, RENDER_TIMEOUT, read)
            .unwrap_or_default()
    }

    /// [`Document::apart`] for a job that runs the content of page `index`, once that is known
    /// to be bounded.
    fn drawing<T: Send + 'static>(
        &self,
        index: usize,
        cancelled: &dyn Fn() -> bool,
        timeout: Duration,
        job: impl FnOnce(&Pdf) -> Option<T> + Send + 'static,
    ) -> Result<T, RenderError> {
        let bounded = Arc::clone(&self.bounded);
        let work = Arc::clone(&self.work);
        self.apart(cancelled, timeout, move |pdf| {
            if !*bounded.get_or_init(|| guard::functions_bounded(pdf)) {
                Err(RenderError::Failed)
            } else if !page_fits(pdf, &work, index) {
                Err(RenderError::TooComplex)
            } else {
                job(pdf).ok_or(RenderError::Failed)
            }
        })
    }

    /// Runs `job` on a thread of its own with a deep stack, and leaves it behind when it takes
    /// longer than `timeout` or is cancelled.
    fn apart<T: Send + 'static>(
        &self,
        cancelled: &dyn Fn() -> bool,
        timeout: Duration,
        job: impl FnOnce(&Pdf) -> Result<T, RenderError> + Send + 'static,
    ) -> Result<T, RenderError> {
        let start = Instant::now();
        // Throttle behind abandoned renders still burning CPU.
        while ABANDONED.load(Ordering::Acquire) >= MAX_ABANDONED {
            if cancelled() {
                return Err(RenderError::Cancelled);
            }
            if start.elapsed() >= timeout {
                return Err(RenderError::Busy);
            }
            std::thread::sleep(Duration::from_millis(5));
        }

        let pdf = Arc::clone(&self.pdf);
        let state = Arc::new(AtomicU8::new(RUNNING));
        let thread_state = Arc::clone(&state);
        let (tx, rx) = mpsc::sync_channel(1);
        let spawned = specular_thread::builder("dec-pdf")
            .stack_size(RENDER_STACK)
            .spawn(move || {
                let _done = DoneGuard(thread_state);
                let _ = tx.send(job(&pdf));
            });
        if spawned.is_err() {
            return Err(RenderError::Failed);
        }

        let poll = Duration::from_millis(10);
        loop {
            match rx.recv_timeout(poll) {
                Ok(out) => return out,
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(RenderError::Failed),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            let why = if cancelled() {
                RenderError::Cancelled
            } else if start.elapsed() >= timeout {
                RenderError::Timeout(timeout.as_secs())
            } else {
                continue;
            };
            // Abandon the thread unless it finished in the meantime.
            if state
                .compare_exchange(RUNNING, ABANDON, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                ABANDONED.fetch_add(1, Ordering::AcqRel);
            }
            return Err(why);
        }
    }
}

const RUNNING: u8 = 0;
const DONE: u8 = 1;
const ABANDON: u8 = 2;

/// Renders abandoned by their caller that are still running.
static ABANDONED: AtomicUsize = AtomicUsize::new(0);

/// Marks a render thread finished (also when it unwinds), releasing its abandoned slot.
struct DoneGuard(Arc<AtomicU8>);

impl Drop for DoneGuard {
    fn drop(&mut self) {
        if self.0.swap(DONE, Ordering::AcqRel) == ABANDON {
            ABANDONED.fetch_sub(1, Ordering::AcqRel);
        }
    }
}

/// Renders abandoned renders still running (for tests and diagnostics).
pub fn abandoned_renders() -> usize {
    ABANDONED.load(Ordering::Acquire)
}

/// Whether page `index` runs at most [`guard::MAX_PAGE_WORK`] instructions (found once per
/// page).
fn page_fits(pdf: &Pdf, known: &std::sync::Mutex<HashMap<usize, bool>>, index: usize) -> bool {
    if let Some(&fits) = known
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&index)
    {
        return fits;
    }
    let fits = pdf
        .pages()
        .get(index)
        .is_none_or(|p| guard::page_work(p) <= guard::MAX_PAGE_WORK);
    known
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(index, fits);
    fits
}

/// Finds a font that a document names but doesn't carry: the font file and the index in it.
pub type FindFont = fn(&FallbackFontQuery) -> Option<(FontData, u32)>;

static PLATFORM_FONTS: OnceLock<FindFont> = OnceLock::new();

static PASSWORDS: OnceLock<fn() -> Vec<String>> = OnceLock::new();

/// Tries the passwords `list` returns on documents that need one. Takes effect once.
pub fn use_passwords(list: fn() -> Vec<String>) {
    let _ = PASSWORDS.set(list);
}

/// Reads documents encrypted for certificates: `open` gets the envelopes (PKCS #7) and returns
/// what is in the first that one of the certificates at hand opens. Takes effect once.
pub fn use_certificates(open: fn(&[&[u8]]) -> Option<Vec<u8>>) {
    hayro::hayro_syntax::use_certificates(open);
}

/// Draws the fonts missing from a document with those `find` returns from now on; without an
/// answer, with one of the standard 14, which have no ideographs. Takes effect once.
pub fn use_platform_fonts(find: FindFont) {
    let _ = PLATFORM_FONTS.set(find);
}

fn settings() -> InterpreterSettings {
    let mut settings = InterpreterSettings::default();
    let embedded = Arc::clone(&settings.cmap_resolver);
    settings.cmap_resolver =
        Arc::new(move |name| embedded(name).or_else(|| cmaps::find(name.to_bytes())));
    let standard = Arc::clone(&settings.font_resolver);
    settings.font_resolver = Arc::new(move |query| match query {
        FontQuery::Fallback(font) => PLATFORM_FONTS.get()?(font),
        FontQuery::Standard(_) => standard(query),
    });
    settings
}

/// How many points one unit of a page is (`UserUnit`): large sheets are drawn smaller.
fn unit(page: &Page<'_>) -> f32 {
    page.raw()
        .get::<f32>(b"UserUnit")
        .filter(|u| (0.01..=75_000.0).contains(u))
        .unwrap_or(1.0)
}

/// The size of a page in points, turned `turn` quarters clockwise beyond its own rotation.
fn size(page: &Page<'_>, turn: u8) -> (f32, f32) {
    let unit = unit(page);
    let (w, h) = page.render_dimensions();
    let (w, h) = (w * unit, h * unit);
    if turn % 2 == 1 { (h, w) } else { (w, h) }
}

/// From a page's user space (y up) to where it is shown (points, y down), turned likewise.
fn placed(page: &Page<'_>, turn: u8) -> Affine {
    let (w, h) = page.render_dimensions();
    let (w, h) = (f64::from(w), f64::from(h));
    let turned = match turn {
        0 => Affine::IDENTITY,
        1 => Affine::new([0.0, 1.0, -1.0, 0.0, h, 0.0]),
        2 => Affine::new([-1.0, 0.0, 0.0, -1.0, w, h]),
        _ => Affine::new([0.0, -1.0, 1.0, 0.0, 0.0, w]),
    };
    Affine::scale(unit(page).into()) * turned * page.initial_transform(true).to_kurbo()
}

fn render_page(
    pdf: &Pdf,
    (req, turn): (RenderRequest, u8),
    overlay: Option<&Pdf>,
    lost: &Arc<AtomicBool>,
) -> Option<Vec<u8>> {
    let page = pdf.pages().get(req.page)?;
    let (w, h) = (
        u16::try_from(req.width).ok()?,
        u16::try_from(req.height).ok()?,
    );
    let transform = Affine::translate((-f64::from(req.x), -f64::from(req.y)))
        * Affine::scale_non_uniform(req.scale_x, req.scale_y)
        * placed(page, turn);

    let len = usize::from(w) * usize::from(h) * 4;
    let mut buf = Vec::new();
    buf.try_reserve_exact(len).ok()?;
    buf.resize(len, 0);

    let cache = RenderCache::new();
    let mut settings = settings();
    let lost = Arc::clone(lost);
    settings.warning_sink = Arc::new(move |w| {
        if matches!(w, InterpreterWarning::ImageDecodeFailure) {
            lost.store(true, Ordering::Relaxed);
        }
    });
    let mut ctx = RenderContext::new(w, h);
    hayro::render_into(
        page,
        &cache,
        &settings,
        &RenderSettings::default(),
        &mut ctx,
        transform,
    );
    if let Some(over) = overlay.and_then(|o| o.pages().first()) {
        hayro::render_into(
            over,
            &RenderCache::new(),
            &settings,
            &RenderSettings::default(),
            &mut ctx,
            transform,
        );
    }
    ctx.flush();
    ctx.render_with(
        PixmapMut::new(w, h, &mut buf)?,
        &mut vello_cpu::Resources::default(),
        RasterizerSettings {
            target_init: TargetInit::Clear(vello_cpu::color::palette::css::WHITE),
            ..Default::default()
        },
    );
    // Premultiplied over opaque white is already straight; pin alpha so nothing downstream
    // treats a page as transparent.
    for px in buf.chunks_exact_mut(4) {
        px[3] = 255;
    }
    Some(buf)
}

#[cfg(test)]
mod tests;

pub use mend::Mended;
