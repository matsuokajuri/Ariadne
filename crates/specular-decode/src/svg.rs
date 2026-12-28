//! SVG / SVGZ via usvg + resvg (pure Rust).
//!
//! Vector images have no pixel size, so the session picks one: the "full" (scale 1) raster
//! is the intrinsic size × k, with k a power of two chosen so the long side is at least
//! [`MIN_LONG_SIDE`] px (small icons become crisp at normal zoom), capped at [`MAX_SIDE`] px per
//! side and [`MAX_PIXELS`] (a fractional k for huge drawings). Scales 1/2/4/8 and regions are
//! rendered directly, never resampled. The background is transparent (the app draws its
//! checkerboard).
//!
//! **Text** is shaped by usvg with the system fonts plus the bundled UI fonts as a fallback.
//! The font database is built once, on the first SVG that has text (on the decode thread that
//! opens it), and shared; SVGs without text never load it.
//!
//! **Embedded images** (`<image>`): `data:` URIs, and relative references to files in the SVG's
//! own folder (or below it), are decoded by Specular's decoders through the vendored resvg's
//! raster hook (`third_party/resvg`), once per session. Network URLs, `file:` URLs, absolute
//! paths and references that leave the folder (`..`, symlinks) are refused.
//!
//! **CSS and animation** are `specular-svgstyle`'s: the document's rules are worked out and
//! written as attributes before usvg sees it, and an animated one is drawn frame by frame, each
//! from the document as it is at that moment. Its still picture is the one it comes to once
//! everything has faded in.

use crate::{
    AnimationInfo, DecodeError, DecodeRequest, Decoder, Format, Frame, Frames, ImageInfo, Rect,
    Registry, Result, Session, svg_css,
};
use parking_lot::Mutex;
use resvg::usvg::fontdb;
use resvg::{tiny_skia, usvg};
use specular_core::{CancelToken, Orientation, PixelLayout, Raster, RasterPlane, Source};
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

pub const MIN_LONG_SIDE: f32 = 1024.0;
pub const MAX_SIDE: f32 = 16384.0;
pub const MAX_PIXELS: f32 = 64e6;

/// Largest decompressed SVGZ.
const MAX_SVGZ: usize = 512 << 20;
/// Largest file an `<image>` may reference.
const MAX_IMAGE_FILE: u64 = 256 << 20;
/// Largest embedded raster, in pixels.
const MAX_IMAGE_PIXELS: u64 = 64_000_000;
/// Largest style sheet beside the SVG.
const MAX_SHEET: u64 = 4 << 20;
/// Frames of an animation in a second: as many as a screen shows if they are quick to draw.
const QUICK: f64 = 60.0;
const SLOW: f64 = 30.0;

pub struct SvgDecoder;

fn skip_ws(head: &[u8]) -> &[u8] {
    let head = head.strip_prefix(b"\xef\xbb\xbf").unwrap_or(head);
    let n = head.iter().take_while(|b| b.is_ascii_whitespace()).count();
    &head[n..]
}

/// The document's text: UTF-8, UTF-16 with its mark, or what its first line says.
fn as_text(xml: &[u8]) -> Cow<'_, str> {
    if let Some((e, _)) = encoding_rs::Encoding::for_bom(xml) {
        return e.decode(xml).0;
    }
    let head = &xml[..xml.len().min(200)];
    let named = String::from_utf8_lossy(head).into_owned();
    let named = named.split_once("?>").map_or("", |(h, _)| h);
    let named = named.split_once("encoding").and_then(|(_, n)| {
        let n = n.trim_start_matches(['=', ' ', '\t', '\r', '\n']);
        n.get(1..)?.split(['"', '\'']).next()
    });
    if let Ok(s) = std::str::from_utf8(xml) {
        return Cow::Borrowed(s);
    }
    let named = named.and_then(|n| encoding_rs::Encoding::for_label(n.as_bytes()));
    if let Some(e) = named.filter(|e| *e != encoding_rs::UTF_8) {
        return e.decode(xml).0;
    }
    // It says nothing, or something wrong.
    let (s, _, bad) = encoding_rs::GB18030.decode(xml);
    match bad {
        false => s,
        true => String::from_utf8_lossy(xml),
    }
}

/// The text without what it says about its encoding, which it no longer has.
fn undeclared(s: Cow<'_, str>) -> Cow<'_, str> {
    let body = s.trim_start_matches('\u{feff}');
    match body.starts_with("<?xml") && matches!(s, Cow::Owned(_)) {
        true => Cow::Owned(body.split_once("?>").map_or("", |(_, b)| b).to_owned()),
        false => s,
    }
}

/// Style sheets `<?xml-stylesheet?>` names in the SVG's own folder.
fn sheets(text: &str, dir: Option<&Path>) -> Vec<String> {
    let mut out = Vec::new();
    for part in text.split("<?xml-stylesheet").skip(1).take(16) {
        let head = part.split("?>").next().unwrap_or_default();
        let Some((_, name)) = head.split_once("href=") else {
            continue;
        };
        let name = name.get(1..).and_then(|n| n.split(['"', '\'']).next());
        let file = name.and_then(|n| beside(n, dir, MAX_SHEET).ok());
        if let Some(css) = file.and_then(|f| std::fs::read(f).ok()) {
            out.push(as_text(&css).into_owned());
        }
    }
    out
}

fn is_gzip(data: &[u8]) -> bool {
    data.starts_with(&[0x1f, 0x8b])
}

impl Decoder for SvgDecoder {
    fn format(&self) -> Format {
        Format::Svg
    }
    fn probe(&self, head: &[u8]) -> bool {
        let h = skip_ws(head);
        // An XML prolog or comment may come first; `open` rejects XML that is not SVG. SVGZ
        // (gzip) is recognised by extension only, as gzip is not specific to SVG.
        h.starts_with(b"<svg")
            || h.starts_with(b"<?xml") && h.windows(4).any(|w| w == b"<svg")
            || h.starts_with(b"<!DOCTYPE svg")
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["svg", "svgz"]
    }
    fn open(&self, source: Arc<Source>) -> Result<Arc<dyn Session>> {
        open_svg(source, FontSet::System)
    }
}

/// Which fonts text is shaped with.
#[derive(Clone, Copy, PartialEq, Debug)]
enum FontSet {
    /// The system's fonts, then the bundled ones.
    System,
    /// The bundled fonts only (deterministic renders for the tests).
    #[cfg_attr(not(test), allow(dead_code))]
    BundledOnly,
}

/// A font database with its generic families set.
struct Fonts {
    db: Arc<fontdb::Database>,
    /// The default family (`serif`, as in browsers).
    serif: String,
}

fn fonts(set: FontSet) -> &'static Fonts {
    static SYSTEM: OnceLock<Fonts> = OnceLock::new();
    static BUNDLED: OnceLock<Fonts> = OnceLock::new();
    let cell = match set {
        FontSet::System => &SYSTEM,
        FontSet::BundledOnly => &BUNDLED,
    };
    cell.get_or_init(|| load_fonts(set))
}

/// The system's fonts, in the order `fontdb` finds them itself.
#[cfg(not(windows))]
fn load_system_fonts(db: &mut fontdb::Database) {
    db.load_system_fonts();
}

/// The system's fonts, in the order `fontdb` finds them itself, but read on several threads:
/// designers' computers have thousands, and one after the other they take seconds. Threads
/// of its own, not rayon's: a worker waiting here could pick up another drawing and wait for
/// itself.
#[cfg(windows)]
fn load_system_fonts(db: &mut fontdb::Database) {
    use std::path::PathBuf;
    let root = std::env::var_os("SYSTEMROOT").map_or_else(|| "C:\\Windows".into(), PathBuf::from);
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
    let own = ["Local", "Roaming"].iter().filter_map(|d| {
        let home = home.as_ref()?;
        Some(
            home.join("AppData")
                .join(d)
                .join("Microsoft\\Windows\\Fonts"),
        )
    });
    let files: Vec<PathBuf> = std::iter::once(root.join("Fonts"))
        .chain(own)
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flat_map(|d| d.flatten().map(|e| e.path()))
        .filter(|p| {
            p.extension().is_some_and(|e| {
                ["ttf", "ttc", "otf", "otc"]
                    .iter()
                    .any(|k| e.eq_ignore_ascii_case(k))
            })
        })
        .collect();
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
    let jobs: Vec<_> = files
        .chunks(files.len().div_ceil(threads).max(1))
        .map(|part| {
            let part = part.to_vec();
            specular_thread::spawn("system-fonts", move || {
                let mut db = fontdb::Database::new();
                for f in part {
                    let _ = db.load_font_file(f);
                }
                db.faces().cloned().collect::<Vec<_>>()
            })
        })
        .collect();
    for face in jobs.into_iter().filter_map(|j| j.join().ok()).flatten() {
        db.push_face_info(face);
    }
}

fn load_fonts(set: FontSet) -> Fonts {
    let t0 = std::time::Instant::now();
    let mut db = fontdb::Database::new();
    if set == FontSet::System {
        load_system_fonts(&mut db);
    }
    let system_faces = db.len();
    let mut bundled = None;
    for data in specular_theme::fonts::all() {
        let ids = db.load_font_source(fontdb::Source::Binary(Arc::new(data)));
        if bundled.is_none() {
            bundled = ids
                .first()
                .and_then(|&id| db.face(id))
                .and_then(|f| f.families.first())
                .map(|(name, _)| name.clone());
        }
    }
    let bundled = bundled.unwrap_or_else(|| specular_theme::fonts::UI_FAMILY.to_owned());
    let present: HashSet<&str> = db
        .faces()
        .flat_map(|f| f.families.iter().map(|(n, _)| n.as_str()))
        .collect();
    let pick = |names: &[&str], or: &str| {
        names
            .iter()
            .find(|n| present.contains(*n))
            .map_or_else(|| or.to_owned(), |n| (*n).to_owned())
    };
    let sans = pick(
        &[
            "Arial",
            "Helvetica",
            "Liberation Sans",
            "Arimo",
            "DejaVu Sans",
            "Noto Sans",
            "FreeSans",
        ],
        &bundled,
    );
    let serif = pick(
        &[
            "Times New Roman",
            "Times",
            "Liberation Serif",
            "Tinos",
            "DejaVu Serif",
            "Noto Serif",
            "FreeSerif",
            "Georgia",
        ],
        &sans,
    );
    let mono = pick(
        &[
            "Courier New",
            "Courier",
            "Liberation Mono",
            "Cousine",
            "DejaVu Sans Mono",
            "Noto Sans Mono",
            "FreeMono",
        ],
        &sans,
    );
    db.set_serif_family(serif.clone());
    db.set_sans_serif_family(sans.clone());
    db.set_monospace_family(mono.clone());
    db.set_cursive_family(sans.clone());
    db.set_fantasy_family(sans.clone());
    specular_log::debug!(
        target: specular_log::DECODE,
        "SVG fonts: {system_faces} system faces + bundled, serif {serif:?}, sans {sans:?}, mono {mono:?}, {:.1} ms",
        t0.elapsed().as_secs_f64() * 1e3
    );
    Fonts {
        db: Arc::new(db),
        serif,
    }
}

/// Whether the document may draw text: a `text` element, or an embedded SVG (which may).
fn needs_fonts(xml: &[u8]) -> bool {
    let text = memchr::memmem::find_iter(xml, b"text").any(|at| {
        at > 0
            && matches!(xml[at - 1], b'<' | b':')
            && xml
                .get(at + 4)
                .is_some_and(|&c| c.is_ascii_whitespace() || c == b'>' || c == b'/')
    });
    text || memchr::memmem::find(xml, b"svg+xml").is_some()
        || memchr::memmem::find(xml, b"<image").is_some()
            && memchr::memmem::find(xml, b".svg").is_some()
}

pub(crate) fn registry() -> &'static Registry {
    static REGISTRY: OnceLock<Registry> = OnceLock::new();
    REGISTRY.get_or_init(Registry::default)
}

/// An SVG document (a Krita vector layer) drawn on a `w`×`h` canvas, its own size stretched
/// over it: premultiplied RGBA8. Only `data:` images are read (no files), text with the
/// system fonts. `None` when it cannot be read.
pub(crate) fn render_canvas(svg: &[u8], w: u32, h: u32) -> Option<Vec<u8>> {
    resvg::set_raster_decoder(decode_raster);
    if !specular_limits::xml_within_depth(svg, specular_limits::MAX_XML_DEPTH) {
        return None;
    }
    let mut opt = usvg::Options::default();
    if needs_fonts(svg) {
        let f = fonts(FontSet::System);
        opt.fontdb = f.db.clone();
        opt.font_family = f.serif.clone();
        opt.font_resolver.select_font = crate::svg_fonts::selector(crate::svg_fonts::Own::new());
        opt.font_resolver.select_fallback = crate::svg_fonts::fallback();
    }
    opt.image_href_resolver = usvg::ImageHrefResolver {
        resolve_data: Box::new(resolve_data),
        resolve_string: Box::new(|_, _| None),
    };
    let tree = usvg::Tree::from_data(svg, &opt).ok()?;
    let size = tree.size();
    if !(size.width() > 0.0 && size.height() > 0.0) {
        return None;
    }
    let mut pm = tiny_skia::Pixmap::new(w, h)?;
    let t = tiny_skia::Transform::from_scale(w as f32 / size.width(), h as f32 / size.height());
    resvg::render(&tree, t, &mut pm.as_mut());
    Some(pm.take())
}

fn open_svg(source: Arc<Source>, font_set: FontSet) -> Result<Arc<dyn Session>> {
    resvg::set_raster_decoder(decode_raster);
    let bytes = source.bytes();
    let mut xml: Cow<[u8]> = Cow::Borrowed(bytes);
    if is_gzip(bytes) {
        let data = specular_png::inflate_gzip(bytes, MAX_SVGZ)
            .map_err(|e| DecodeError::Malformed(format!("SVGZ: {e}")))?;
        xml = Cow::Owned(data);
    }
    // roxmltree (usvg's parser) recurses once per element level, with no limit of its own.
    if !specular_limits::xml_within_depth(&xml, specular_limits::MAX_XML_DEPTH) {
        return Err(DecodeError::Malformed("elements nested too deeply".into()));
    }
    let dir = source
        .path()
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf);
    let text = undeclared(as_text(&xml));
    let draw = |text: &str, cut| open_text(Arc::clone(&source), font_set, text, dir.clone(), cut);
    match draw(&text, false) {
        // Not XML, or not all of it: what of it can be read.
        Err(DecodeError::Malformed(why)) => match specular_svgstyle::mend(&text) {
            Some(m) => draw(&m.text, m.cut),
            None => Err(DecodeError::Malformed(why)),
        },
        r => r,
    }
}

/// `cut`: the file goes on, but cannot be read.
fn open_text(
    source: Arc<Source>,
    font_set: FontSet,
    text: &str,
    dir: Option<PathBuf>,
    cut: bool,
) -> Result<Arc<dyn Session>> {
    let styled = specular_svgstyle::Document::read(text, &sheets(text, dir.as_deref()));
    let time = styled.as_ref().and_then(|d| d.time);
    let still = match &styled {
        Some(d) => Cow::Owned(d.plain()),
        None => Cow::Borrowed(text),
    };
    let mut notes = Vec::new();
    if cut {
        notes.push("rest of the file unreadable");
    }
    let html = crate::svg_html::rewrite(&still);
    if let Some((_, found)) = &html {
        if found.text > 0 {
            notes.push("HTML text simplified");
        }
        if found.lost > 0 {
            notes.push("HTML content not shown");
        }
    }
    if has_script(text) {
        notes.push("script not run");
    }
    let has_html = html.is_some();
    let first = html.map_or(still, |(s, _)| Cow::Owned(s));
    let mut opt = usvg::Options::default();
    if needs_fonts(first.as_bytes()) {
        let f = fonts(font_set);
        opt.fontdb = f.db.clone();
        opt.font_family = f.serif.clone();
        opt.font_resolver.select_font = crate::svg_fonts::selector(crate::svg_fonts::Own::new());
        opt.font_resolver.select_fallback = crate::svg_fonts::fallback();
        notes.push("text");
    }
    if svg_css::uses_utilities(text.as_bytes()) {
        opt.style_sheet = Some(svg_css::UTILITY_SHEET.to_owned());
    }
    // `@font-face` fonts (data: URLs or files beside the SVG), which usvg ignores.
    if notes.contains(&"text") {
        let faces = crate::svg_fonts::faces(text.as_bytes(), dir.as_deref());
        if !faces.is_empty() {
            let (db, names) = crate::svg_fonts::database(&opt.fontdb, faces);
            opt.fontdb = db;
            opt.font_resolver.select_font = crate::svg_fonts::selector(names);
            notes.push("embedded fonts");
        }
    }
    // Pictures that can't be shown, each once however often it is used.
    let lost: Arc<Mutex<HashSet<u64>>> = Arc::default();
    let lose = |lost: &Mutex<HashSet<u64>>, what: &[u8]| {
        let mut h = DefaultHasher::new();
        what.hash(&mut h);
        lost.lock().insert(h.finish());
    };
    let (lost_data, lost_file) = (Arc::clone(&lost), Arc::clone(&lost));
    opt.image_href_resolver = usvg::ImageHrefResolver {
        resolve_data: Box::new(move |mime, data, opts| {
            let found = resolve_data(mime, Arc::clone(&data), opts);
            if found.is_none() {
                lose(&lost_data, &data);
            }
            found
        }),
        resolve_string: Box::new(move |href, opts| {
            let found = resolve_file(href, dir.as_deref(), opts);
            if found.is_none() {
                lose(&lost_file, href.as_bytes());
            }
            found
        }),
    };
    let read = |s: &str| usvg::Tree::from_data(s.as_bytes(), &opt);
    let tree = read(&first).map_err(|e| DecodeError::Malformed(e.to_string()))?;
    let size = tree.size();
    let (iw, ih) = (size.width(), size.height());
    if !(iw > 0.0 && ih > 0.0 && iw.is_finite() && ih.is_finite()) {
        return Err(DecodeError::Malformed("SVG without a size".into()));
    }
    let mut k = 1.0f32;
    while iw.max(ih) * k < MIN_LONG_SIDE {
        k *= 2.0;
    }
    k = k
        .min(MAX_SIDE / iw.max(ih))
        .min((MAX_PIXELS / (iw * ih)).sqrt());
    let (w, h) = (
        ((iw * k).round() as u32).max(1),
        ((ih * k).round() as u32).max(1),
    );
    let mut notes = notes.iter().map(|n| format!(", {n}")).collect::<String>();
    let lost = lost.lock().len();
    if lost > 0 {
        notes += &format!(", {lost} pictures not shown");
    }
    let moving = styled.zip(time).map(|(doc, time)| {
        let heavy = text.len() > 256 << 10 || w as u64 * h as u64 > 4_000_000;
        let fps = if heavy { SLOW } else { QUICK };
        let step = match time.endless {
            // As many whole frames as fit: the last goes over into the first.
            true => time.length / (time.length * fps).round().max(1.0),
            false => 1.0 / fps,
        };
        let count = (time.length / step).round().max(1.0) as u32 + u32::from(!time.endless);
        notes += &format!(", animated, {:.1} s", time.length);
        Arc::new(Moving {
            doc,
            opt,
            html: has_html,
            start: time.start,
            step,
            info: AnimationInfo {
                frame_count: Some(count),
                loop_count: u32::from(!time.endless),
            },
            count,
            rasters: Arc::default(),
            size: (iw, ih),
        })
    });
    let info = ImageInfo {
        format: Format::Svg,
        width: w,
        height: h,
        orientation: Orientation::NORMAL,
        icc_profile: None,
        has_alpha: true,
        bit_depth: 8,
        progressive: false,
        coding: format!("vector {iw:.0}×{ih:.0}, rendered ×{k:.3}{notes}"),
        embedded_preview: None,
        fast_regions: true,
        scales: &[1, 2, 4, 8],
    };
    Ok(Arc::new(SvgSession {
        source,
        info,
        tree,
        rasters: Arc::default(),
        moving,
    }))
}

/// Whether there is a script that does something.
fn has_script(text: &str) -> bool {
    text.split("<script").skip(1).any(|s| {
        let (tag, body) = s.split_once('>').unwrap_or((s, ""));
        let body = body.split("</script").next().unwrap_or_default();
        tag.contains("href") || !tag.ends_with('/') && !body.trim().is_empty()
    })
}

/// A `data:` URI's content.
fn resolve_data(mime: &str, data: Arc<Vec<u8>>, opts: &usvg::Options) -> Option<usvg::ImageKind> {
    if mime == "image/svg+xml" {
        return nested_svg(&data, opts);
    }
    classify(data, opts)
}

/// Raster formats resvg is told about (their size is read from the header); everything else
/// our decoders read is decoded now and handed over as a PNG.
fn classify(data: Arc<Vec<u8>>, opts: &usvg::Options) -> Option<usvg::ImageKind> {
    match registry().probe(&data).map(|d| d.format()) {
        Some(Format::Jpeg) => Some(usvg::ImageKind::JPEG(data)),
        Some(Format::Png) => Some(usvg::ImageKind::PNG(data)),
        Some(Format::Gif) => Some(usvg::ImageKind::GIF(data)),
        Some(Format::WebP) => Some(usvg::ImageKind::WEBP(data)),
        Some(Format::Svg) => nested_svg(&data, opts),
        _ if is_gzip(&data) => nested_svg(&data, opts),
        _ => {
            let (w, h, rgba) = decode_rgba(&data)?;
            let png = specular_png::encode(w, h, specular_png::ColorType::Rgba, &rgba).ok()?;
            Some(usvg::ImageKind::PNG(Arc::new(png)))
        }
    }
}

/// How deep SVG `data:` images may nest in each other. usvg parses each one from inside the
/// parse of the one around it, on this thread, without a limit of its own: gzip'd levels cost
/// about 100 bytes each, enough for a small file to overflow the stack.
const MAX_NESTED_SVG: u32 = 4;
/// A nested SVGZ image inflates to at most this much.
const MAX_NESTED_SVGZ: usize = 64 << 20;

thread_local! {
    /// SVG images being parsed on this thread, inside each other.
    static NESTED_SVG: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

fn nested_svg(data: &[u8], opts: &usvg::Options) -> Option<usvg::ImageKind> {
    let depth = NESTED_SVG.with(|d| d.get());
    if depth >= MAX_NESTED_SVG {
        specular_log::debug!(target: specular_log::DECODE, "SVG image not loaded: SVG images nested too deeply");
        return None;
    }
    struct Leave;
    impl Drop for Leave {
        fn drop(&mut self) {
            NESTED_SVG.with(|d| d.set(d.get() - 1));
        }
    }
    let xml: Cow<[u8]> = if is_gzip(data) {
        Cow::Owned(specular_png::inflate_gzip(data, MAX_NESTED_SVGZ).ok()?)
    } else {
        Cow::Borrowed(data)
    };
    if !specular_limits::xml_within_depth(&xml, specular_limits::MAX_XML_DEPTH) {
        specular_log::debug!(target: specular_log::DECODE, "SVG image not loaded: elements nested too deeply");
        return None;
    }
    NESTED_SVG.with(|d| d.set(depth + 1));
    let _leave = Leave;
    let text = undeclared(as_text(&xml));
    let plain = specular_svgstyle::Document::read(&text, &[]).map(|d| d.plain());
    // External files are not read from nested SVGs (usvg's rule): no escape through them.
    usvg::Tree::from_data_nested(plain.as_deref().unwrap_or(&text).as_bytes(), opts)
        .ok()
        .map(usvg::ImageKind::SVG)
}

/// The file `href` names in the SVG's folder, or why there is none.
fn beside(href: &str, dir: Option<&Path>, most: u64) -> std::result::Result<PathBuf, &'static str> {
    let rel = local_reference(href).ok_or("not a relative path inside the SVG's folder")?;
    let dir = dir.and_then(|d| d.canonicalize().ok());
    let dir = dir.ok_or("the SVG has no folder")?;
    let path = dir.join(&rel).canonicalize();
    let path = path.map_err(|_| "no such file")?;
    if !path.starts_with(&dir) {
        return Err("outside the SVG's folder");
    }
    match std::fs::metadata(&path) {
        Ok(m) if m.is_file() && m.len() <= most => Ok(path),
        _ => Err("not a regular file, or too large"),
    }
}

/// A non-`data:` reference: a file in the SVG's folder, or nothing.
fn resolve_file(href: &str, dir: Option<&Path>, opts: &usvg::Options) -> Option<usvg::ImageKind> {
    let refuse = |why: &str| {
        specular_log::debug!(target: specular_log::DECODE, "SVG image {href:?} not loaded: {why}");
        None
    };
    let path = match beside(href, dir, MAX_IMAGE_FILE) {
        Ok(p) => p,
        Err(why) => return refuse(why),
    };
    let Ok(data) = std::fs::read(&path) else {
        return refuse("unreadable");
    };
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    if matches!(ext.as_deref(), Some("svg" | "svgz")) {
        return nested_svg(&data, opts);
    }
    classify(Arc::new(data), opts)
}

/// The relative path an `href` names, when it is one that cannot leave the folder: no URL
/// scheme, not absolute, no `..`.
pub(crate) fn local_reference(href: &str) -> Option<PathBuf> {
    let h = href.trim();
    if let Some(colon) = h.find(':') {
        let scheme = &h[..colon];
        if scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        {
            return None;
        }
    }
    if h.starts_with("//") || h.starts_with('\\') {
        return None;
    }
    let h = h.split(['?', '#']).next()?;
    let path = PathBuf::from(percent_decode(h)?);
    if path.as_os_str().is_empty()
        || path
            .components()
            .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return None;
    }
    Some(path)
}

fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    if out.contains(&0) {
        return None;
    }
    String::from_utf8(out).ok()
}

/// Decodes an embedded raster with our decoders: straight-alpha RGBA8.
pub(crate) fn decode_rgba(data: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let session = registry()
        .open(Arc::new(Source::from_vec("svg-image", data.to_vec())))
        .ok()?;
    let info = session.info();
    if info.width as u64 * info.height as u64 > MAX_IMAGE_PIXELS {
        specular_log::debug!(target: specular_log::DECODE, "SVG image of {}×{} px not loaded: too large", info.width, info.height);
        return None;
    }
    let r = session
        .decode(&DecodeRequest::full(1), &CancelToken::new())
        .ok()?;
    to_rgba8(r)
}

/// A raster as straight-alpha RGBA8 rows: width, height, bytes.
pub(crate) fn to_rgba8(r: Raster) -> Option<(u32, u32, Vec<u8>)> {
    if matches!(r.layout, PixelLayout::Yuv(_)) {
        return to_rgba8(specular_core::yuv::to_rgb(&r)?);
    }
    let (w, h) = (r.width as usize, r.height as usize);
    let rows = |bpp: usize, f: &mut dyn FnMut(&[u8], &mut [u8])| -> Option<Vec<u8>> {
        let pl = r.planes.first()?;
        let mut out = vec![0u8; w * h * 4];
        for (y, row) in out.chunks_exact_mut(w * 4).enumerate() {
            let src = pl.data.get(y * pl.stride..y * pl.stride + w * bpp)?;
            for (s, d) in src.chunks_exact(bpp).zip(row.chunks_exact_mut(4)) {
                f(s, d);
            }
        }
        Some(out)
    };
    let hi = |s: &[u8], i: usize| (u16::from_ne_bytes([s[2 * i], s[2 * i + 1]]) >> 8) as u8;
    let out = match r.layout {
        PixelLayout::Rgba => rows(4, &mut |s, d| d.copy_from_slice(s))?,
        PixelLayout::Gray | PixelLayout::Rgb | PixelLayout::YCbCr => {
            crate::gainmap::to_rgba8(&r).planes.swap_remove(0).data
        }
        PixelLayout::Rgba16(e) if matches!(e.transfer, specular_core::Transfer::Srgb) => {
            rows(8, &mut |s, d| {
                for (i, c) in d.iter_mut().enumerate() {
                    *c = hi(s, i);
                }
            })?
        }
        PixelLayout::Gray16 => rows(2, &mut |s, d| {
            let v = hi(s, 0);
            d.copy_from_slice(&[v, v, v, 255]);
        })?,
        PixelLayout::GrayAlpha16 => rows(4, &mut |s, d| {
            let v = hi(s, 0);
            d.copy_from_slice(&[v, v, v, hi(s, 1)]);
        })?,
        // Brighter or more vivid than sRGB.
        PixelLayout::Rgba16(_) | PixelLayout::Rgba16F(_) => {
            let peak = specular_core::hdr::peak_from_nits(None);
            rows(8, &mut |s, d| {
                d.copy_from_slice(&specular_core::hdr::wide_to_srgb8(r.layout, s, peak));
            })?
        }
        PixelLayout::Yuv(_) => return None,
    };
    Some((r.width, r.height, out))
}

/// Decoded embedded rasters of one session, keyed by what their encoded bytes are (each
/// frame of an animation has them in another place).
#[derive(Default)]
struct RasterCache {
    entries: Mutex<HashMap<(usize, u64), Arc<RasterSlot>>>,
}

fn raster_key(data: &[u8]) -> (usize, u64) {
    let mut h = DefaultHasher::new();
    h.write(data);
    (data.len(), h.finish())
}

/// One embedded raster: decoded by the first render that needs it (`None`: undecodable).
type RasterSlot = OnceLock<Option<Arc<tiny_skia::Pixmap>>>;

thread_local! {
    /// The cache of the session rendering on this thread (resvg renders on the caller's).
    static RENDERING: RefCell<Option<Arc<RasterCache>>> = const { RefCell::new(None) };
}

/// Restores the previous [`RENDERING`] cache when a render ends (or unwinds).
struct Rendering(Option<Arc<RasterCache>>);

impl Rendering {
    fn enter(cache: &Arc<RasterCache>) -> Rendering {
        Rendering(RENDERING.with(|c| c.replace(Some(cache.clone()))))
    }
}

impl Drop for Rendering {
    fn drop(&mut self) {
        let prev = self.0.take();
        RENDERING.with(|c| *c.borrow_mut() = prev);
    }
}

/// resvg's raster hook.
fn decode_raster(kind: &usvg::ImageKind) -> Option<Arc<tiny_skia::Pixmap>> {
    let data = match kind {
        usvg::ImageKind::JPEG(d)
        | usvg::ImageKind::PNG(d)
        | usvg::ImageKind::GIF(d)
        | usvg::ImageKind::WEBP(d) => d,
        usvg::ImageKind::SVG(_) => return None,
    };
    let Some(cache) = RENDERING.with(|c| c.borrow().clone()) else {
        return decode_pixmap(data);
    };
    let cell = cache
        .entries
        .lock()
        .entry(raster_key(data))
        .or_default()
        .clone();
    cell.get_or_init(|| decode_pixmap(data)).clone()
}

fn decode_pixmap(data: &[u8]) -> Option<Arc<tiny_skia::Pixmap>> {
    let (w, h, mut rgba) = decode_rgba(data)?;
    for p in rgba.chunks_exact_mut(4) {
        let a = p[3] as u32;
        if a != 255 {
            for c in &mut p[..3] {
                *c = ((*c as u32 * a + 127) / 255) as u8;
            }
        }
    }
    tiny_skia::Pixmap::from_vec(rgba, tiny_skia::IntSize::from_wh(w, h)?).map(Arc::new)
}

struct SvgSession {
    source: Arc<Source>,
    info: ImageInfo,
    tree: usvg::Tree,
    rasters: Arc<RasterCache>,
    moving: Option<Arc<Moving>>,
}

/// An animated document and what is needed to read it again for each frame.
struct Moving {
    doc: specular_svgstyle::Document,
    opt: usvg::Options<'static>,
    /// It has HTML to rewrite.
    html: bool,
    /// The moment of the first frame, and the time from one to the next, in seconds.
    start: f64,
    step: f64,
    count: u32,
    info: AnimationInfo,
    rasters: Arc<RasterCache>,
    size: (f32, f32),
}

impl Moving {
    fn tree(&self, index: u32) -> Result<usvg::Tree> {
        let mut xml = self.doc.at(self.start + f64::from(index) * self.step);
        if self.html
            && let Some((s, _)) = crate::svg_html::rewrite(&xml)
        {
            xml = s;
        }
        let tree = usvg::Tree::from_data(xml.as_bytes(), &self.opt);
        tree.map_err(|e| DecodeError::Malformed(e.to_string()))
    }
}

/// The part `region` of the drawing `size` large, drawn `full` pixels large.
fn paint(
    tree: &usvg::Tree,
    rasters: &Arc<RasterCache>,
    size: (f32, f32),
    full: (f32, f32),
    region: Rect,
    scale: u32,
    cancel: &CancelToken,
) -> Result<Raster> {
    let Rect { x, y, w, h } = region;
    if w == 0 || h == 0 {
        return Err(DecodeError::Unsupported("empty region".into()));
    }
    let mut pm = tiny_skia::Pixmap::new(w, h).ok_or(DecodeError::TooLarge)?;
    let (fx, fy) = (full.0 / size.0, full.1 / size.1);
    let mut t = tiny_skia::Transform::from_row(fx, 0.0, 0.0, fy, -(x as f32), -(y as f32));
    let own = tree.size();
    if (own.width(), own.height()) != size {
        // The part that is seen moves: as large as fits, in the middle.
        let k = (size.0 / own.width()).min(size.1 / own.height());
        let (dx, dy) = (size.0 - own.width() * k, size.1 - own.height() * k);
        t = t.pre_translate(dx / 2.0, dy / 2.0).pre_scale(k, k);
    }
    {
        let _rendering = Rendering::enter(rasters);
        resvg::render(tree, t, &mut pm.as_mut());
    }
    if cancel.is_cancelled() {
        return Err(DecodeError::Cancelled);
    }
    let mut data = pm.take();
    // Premultiplied → straight alpha.
    for p in data.chunks_exact_mut(4) {
        let a = p[3] as u32;
        if a != 0 && a != 255 {
            for c in &mut p[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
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
            data,
            h_div: 1,
            v_div: 1,
        }],
        truncated: false,
    })
}

impl SvgSession {
    /// The part `region` of the drawing drawn `full` pixels large.
    fn render(
        &self,
        full: (f32, f32),
        region: Rect,
        scale: u32,
        cancel: &CancelToken,
    ) -> Result<Raster> {
        let size = self.tree.size();
        let size = (size.width(), size.height());
        paint(&self.tree, &self.rasters, size, full, region, scale, cancel)
    }
}

struct SvgFrames {
    moving: Arc<Moving>,
    /// The size of a frame.
    size: (u32, u32),
    scale: u32,
    next: u32,
}

impl Frames for SvgFrames {
    fn next_frame(&mut self, cancel: &CancelToken) -> Option<Result<Frame>> {
        let m = &self.moving;
        if self.next >= m.count {
            return None;
        }
        if cancel.is_cancelled() {
            return Some(Err(DecodeError::Cancelled));
        }
        let index = self.next;
        self.next += 1;
        let (w, h) = self.size;
        let all = Rect { x: 0, y: 0, w, h };
        let full = (w as f32, h as f32);
        let raster = m.tree(index).and_then(|t| {
            let scale = self.scale;
            paint(&t, &m.rasters, m.size, full, all, scale, cancel)
        });
        Some(raster.map(|raster| Frame {
            index,
            raster,
            delay: Duration::from_secs_f64(m.step),
        }))
    }
    fn rewind(&mut self) -> Result<()> {
        self.next = 0;
        Ok(())
    }
    /// Every frame stands alone: any one is drawn directly.
    fn seek(&mut self, index: u32) -> Result<bool> {
        self.next = index.min(self.moving.count);
        Ok(true)
    }
    fn delays(&self) -> Option<Vec<Duration>> {
        let one = Duration::from_secs_f64(self.moving.step);
        Some(vec![one; self.moving.count as usize])
    }
    fn sync_frames(&self) -> Option<Vec<u32>> {
        Some((0..self.moving.count).collect())
    }
}

impl Session for SvgSession {
    fn info(&self) -> &ImageInfo {
        &self.info
    }
    /// Vector art stores no samples: transparency is not a property of the encoding.
    fn alpha(&self) -> Option<crate::Alpha> {
        None
    }
    fn source(&self) -> &Arc<Source> {
        &self.source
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
            Some(r) => {
                let x = r.x.min(sw);
                let y = r.y.min(sh);
                (x, y, r.w.min(sw - x), r.h.min(sh - y))
            }
            None => (0, 0, sw, sh),
        };
        self.render((sw as f32, sh as f32), Rect { x, y, w, h }, scale, cancel)
    }
    fn decode_zoomed(
        &self,
        zoom: f64,
        region: Rect,
        cancel: &CancelToken,
    ) -> Option<Result<Raster>> {
        // The still picture is not the one on the screen.
        if self.moving.is_some() {
            return None;
        }
        let k = zoom as f32;
        let full = (self.info.width as f32 * k, self.info.height as f32 * k);
        Some(self.render(full, region, 1, cancel))
    }
    fn animation(&self) -> Option<&AnimationInfo> {
        self.moving.as_ref().map(|m| &m.info)
    }
    fn frames(&self, scale: u32) -> Result<Box<dyn Frames>> {
        let Some(moving) = &self.moving else {
            return Err(DecodeError::Unsupported("not animated".into()));
        };
        let scale = scale.clamp(1, 8);
        let size = (
            self.info.width.div_ceil(scale),
            self.info.height.div_ceil(scale),
        );
        Ok(Box::new(SvgFrames {
            moving: Arc::clone(moving),
            size,
            scale,
            next: 0,
        }))
    }
    fn decode_memory(&self, req: &DecodeRequest) -> u64 {
        let s = req.scale.clamp(1, 8);
        let px = match req.region {
            Some(r) => r.w as u64 * r.h as u64,
            None => self.info.width.div_ceil(s) as u64 * self.info.height.div_ceil(s) as u64,
        };
        // The pixmap plus resvg's layer buffers.
        px * 4 * 2
    }
    /// The decoded embedded rasters.
    fn memory_bytes(&self) -> usize {
        self.rasters
            .entries
            .lock()
            .values()
            .filter_map(|c| c.get().and_then(Option::as_ref))
            .map(|p| p.data().len())
            .sum()
    }
    fn trim_memory(&self) -> usize {
        let held = self.memory_bytes();
        self.rasters.entries.lock().clear();
        held
    }
}

#[cfg(test)]
mod tests;
