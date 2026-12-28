//! Zeiss CZI microscopy files (ZEN, Axioscan, Celldiscoverer, LSM 9x0), read by
//! [`specular_micro::czi`].
//!
//! * **Pages:** one per scene (the tissue sections of a slide, the wells of a plate), then the
//!   label, slide preview and thumbnail attachments ([`PageLabel::Slide`]). The thumbnail is
//!   also the embedded preview.
//! * **Slides and mosaics** are `specular-wsi` slides ([`wsi::external`]): levels from the
//!   scene's pyramid, every decode reads only its region at its zoom, fluorescence channels
//!   composited in their ZEN colours through their ZEN display windows (black and white
//!   point). Brightfield (BGR24, BGR48) slides read as RGB.
//! * **Stacks:** an image of at most [`wsi_dec::ND_MAX_PIXELS`] with several channels or Z, T,
//!   phase, illumination, rotation or view positions is a science image: each axis has a
//!   slider, planes are real values, channels are named and coloured from the metadata and
//!   open at their display ranges. A colour (BGR) stack's channels are its red, green and blue.
//!   Larger stacks show their first Z, T and other positions.
//! * **Documents of several files:** `name(1).czi`, `name(2).czi`... beside `name.czi` are read
//!   with it when they name it as theirs; what is in a file that is missing counts as damaged.
//! * **Facts:** microns per pixel (scale bar, readout), Z step, objective, microscope,
//!   acquisition date, channels (fluorophore, excitation and emission), codings and the
//!   pyramid, from the directory and the metadata XML.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use parking_lot::Mutex;
use specular_core::{CancelToken, Orientation, Raster, Source};
use specular_micro::czi::{self, Attachment, Channel, ChannelMeta, Czi, Dim, Display, Pixel};

use crate::remark::Unshown;
use crate::science::{
    AxisKind, Linear, NdAxis, NdPlane, PixelCalibration, PixelSource, PlaneCache, ScienceKind,
    ScienceSummary,
};
use crate::vendor_dec::micro_err;
use crate::wsi_dec::{self, wsi};
use crate::{
    DecodeError, DecodeRequest, Decoder, Format, ImageInfo, PageLabel, Result, Session, SlideImage,
};

/// The settings of the libCZI install CZI files were once opened with. They change nothing any
/// more; the settings page still has them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CziConfig {
    pub enabled: bool,
    /// A folder holding libCZI's library, when it is not where the system looks.
    pub library_dir: Option<PathBuf>,
}

/// Does nothing ([`CziConfig`]).
pub fn set_czi(_: Option<CziConfig>) {}

/// Longest side an associated image is read at.
const ASSOCIATED_MAX: u32 = 8192;
/// Most further files of one document.
const MAX_PARTS: u32 = 1024;

/// The folder holding libCZI's shared library and its version from the file name
/// (`liblibCZI.so.0.70.0`, `liblibCZI.0.70.0.dylib`; "installed" when the name has none).
/// Only for the settings page: nothing loads it.
pub fn find_czi(dir: Option<&Path>) -> std::result::Result<(PathBuf, String), String> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    match dir {
        Some(d) => dirs.push(d.to_path_buf()),
        None => {
            let var = if cfg!(windows) {
                "PATH"
            } else if cfg!(target_os = "macos") {
                "DYLD_FALLBACK_LIBRARY_PATH"
            } else {
                "LD_LIBRARY_PATH"
            };
            if let Some(v) = std::env::var_os(var) {
                dirs.extend(std::env::split_paths(&v));
            }
            let system: &[&str] = if cfg!(target_os = "macos") {
                &["/opt/homebrew/lib", "/usr/local/lib"]
            } else {
                &[
                    "/usr/lib",
                    "/usr/lib64",
                    "/usr/local/lib",
                    "/usr/local/lib64",
                    "/usr/lib/x86_64-linux-gnu",
                    "/usr/lib/aarch64-linux-gnu",
                ]
            };
            dirs.extend(system.iter().map(PathBuf::from));
        }
    }
    for d in &dirs {
        let Ok(rd) = std::fs::read_dir(d) else {
            continue;
        };
        let mut best: Option<String> = None;
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some(v) = libczi_version(&name) else {
                continue;
            };
            // The fullest version wins ("0.70.0" over "1" of the soname link).
            if best.as_ref().is_none_or(|b| v.len() > b.len()) {
                best = Some(v);
            }
        }
        if let Some(v) = best {
            let v = if v.is_empty() {
                "installed".to_owned()
            } else {
                v
            };
            return Ok((d.clone(), v));
        }
    }
    Err(match dir {
        Some(d) => format!("no libCZI library in {}", d.display()),
        None => "libCZI's library was not found where the system keeps libraries".to_owned(),
    })
}

/// The version in a libCZI library's file name ("" when it has none), or `None` for other
/// files.
fn libczi_version(name: &str) -> Option<String> {
    if cfg!(windows) || name.ends_with(".dll") {
        return name.eq_ignore_ascii_case("libCZI.dll").then(String::new);
    }
    let rest = name.strip_prefix("liblibCZI")?;
    if let Some(v) = rest.strip_prefix(".so") {
        return match v {
            "" => Some(String::new()),
            v => v.strip_prefix('.').map(str::to_owned),
        };
    }
    let v = rest.strip_suffix(".dylib")?;
    Some(v.trim_start_matches('.').to_owned())
}

pub(crate) struct CziDecoder;

impl Decoder for CziDecoder {
    fn format(&self) -> Format {
        Format::Czi
    }
    fn probe(&self, head: &[u8]) -> bool {
        head.starts_with(czi::MAGIC)
    }
    fn probe_file(&self, data: &[u8]) -> bool {
        data.starts_with(czi::MAGIC)
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["czi"]
    }
    /// Opens the first scene.
    fn open(&self, source: Arc<Source>) -> Result<Arc<dyn Session>> {
        let t0 = std::time::Instant::now();
        let doc = Arc::new(Doc::new(source)?);
        specular_log::debug!(
            target: specular_log::DECODE,
            "CZI: {} sub-blocks in {} files, {} scenes, {} channels in {:.0} ms",
            doc.czi.subblocks,
            1 + doc.further.len(),
            doc.images.len(),
            doc.czi.channels.len(),
            t0.elapsed().as_secs_f64() * 1e3
        );
        open_page(&doc, 0)
    }
}

/// The further files of the document `source` is the main file of.
fn further(source: &Source) -> Vec<Source> {
    let path = source.path();
    let (Some(folder), Some(stem)) = (path.parent(), path.file_stem().and_then(|s| s.to_str()))
    else {
        return Vec::new();
    };
    ["", " "]
        .into_iter()
        .map(|gap| -> Vec<Source> {
            (1..=MAX_PARTS)
                .map_while(|n| Source::open(folder.join(format!("{stem}{gap}({n}).czi"))).ok())
                .take_while(|s| czi::is_part(source.bytes(), s.bytes()))
                .collect()
        })
        .find(|found| !found.is_empty())
        .unwrap_or_default()
}

/// One displayed channel.
#[derive(Clone, Debug)]
struct Chan {
    /// The C coordinate.
    c: i32,
    /// Which sample of its pixels (0 blue, 1 green, 2 red), for a colour stack split into
    /// channels.
    sample: usize,
    name: String,
    colour: Option<[u8; 3]>,
    /// Values shown black and full colour (ZEN's black and white point).
    window: Option<(f64, f64)>,
}

/// One image page: a scene, or the whole document when it has none.
#[derive(Clone, Debug)]
struct ImagePage {
    scene: Option<i32>,
    rect: czi::Rect,
    name: String,
}

/// What the pages of a file share.
struct Doc {
    source: Arc<Source>,
    /// The further files of the document.
    further: Vec<Source>,
    czi: Czi,
    images: Vec<ImagePage>,
    /// Which attachments are pages.
    assoc: Vec<(usize, SlideImage)>,
    /// Decoded associated images, by associated page.
    assoc_rasters: Mutex<Vec<Option<Arc<Raster>>>>,
    /// The first channel that can be read, and its pixel type.
    first: (i32, Pixel),
    /// The dimensions past C that a plane has (Z, T, H, I, R, V, B).
    extras: Vec<Dim>,
}

fn pixel_text(p: Pixel) -> &'static str {
    match p {
        Pixel::Gray8 => "8-bit grey",
        Pixel::Gray16 => "16-bit grey",
        Pixel::Gray32 => "32-bit grey",
        Pixel::Gray32Float => "32-bit float grey",
        Pixel::Gray64Float => "64-bit float grey",
        Pixel::Bgr24 => "8-bit BGR",
        Pixel::Bgr48 => "16-bit BGR",
        Pixel::Bgr96Float => "32-bit float BGR",
        Pixel::Bgra32 => "8-bit BGRA",
        Pixel::Complex => "complex",
        Pixel::Unknown => "unknown pixels",
    }
}

/// The names of the compressions (raw identifiers).
fn coding_text(c: czi::Coding) -> String {
    match c.0 {
        0 => "uncompressed".into(),
        1 => "JPEG".into(),
        2 => "LZW".into(),
        4 => "JPEG XR".into(),
        5 => "zstd".into(),
        6 => "zstd (header)".into(),
        c => format!("coding {c}"),
    }
}

/// The largest sample value of an integer pixel type (display settings are fractions of it).
fn sample_max(p: Pixel) -> Option<f64> {
    match p {
        Pixel::Gray8 | Pixel::Bgr24 | Pixel::Bgra32 => Some(255.0),
        Pixel::Gray16 | Pixel::Bgr48 => Some(65535.0),
        _ => None,
    }
}

/// The values a channel's display settings show black and white.
fn window(d: Option<Display>, p: Pixel) -> Option<(f64, f64)> {
    let (d, max) = (d?, sample_max(p)?);
    (d.high > d.low).then_some((d.low * max, d.high * max))
}

fn channel_meta(czi: &Czi, c: i32) -> Option<&ChannelMeta> {
    czi.meta.channels.get(usize::try_from(c).ok()?)
}

fn first_channel(czi: &Czi) -> Result<(i32, Pixel)> {
    czi.channels
        .iter()
        .find_map(|c| Some((c.index, c.pixel?)))
        .ok_or_else(|| DecodeError::Unsupported("no channel with a pixel type that is read".into()))
}

impl Doc {
    fn new(source: Arc<Source>) -> Result<Doc> {
        let further = further(&source);
        let files: Vec<&[u8]> = std::iter::once(source.bytes())
            .chain(further.iter().map(Source::bytes))
            .collect();
        let czi = czi::parse(&files).map_err(micro_err)?;
        // Scenes, in index order; the whole document when it has none or one.
        let images = match &czi.scenes[..] {
            [] | [_] => vec![ImagePage {
                scene: czi.scenes.first().map(|s| s.index),
                rect: czi.bounds,
                name: String::new(),
            }],
            scenes => scenes
                .iter()
                .map(|s| ImagePage {
                    scene: Some(s.index),
                    rect: s.bounds,
                    name: format!("Scene {}", i64::from(s.index) + 1),
                })
                .collect(),
        };
        let assoc: Vec<_> = [
            ("Label", SlideImage::Label),
            ("SlidePreview", SlideImage::Macro),
            ("Thumbnail", SlideImage::Thumbnail),
        ]
        .into_iter()
        .filter_map(|(want, label)| {
            let i = czi.attachments.iter().position(|a| {
                a.name == want && matches!(a.kind.as_str(), "CZI" | "JPG" | "PNG" | "BMP")
            })?;
            Some((i, label))
        })
        .collect();
        let extras = czi.dims.iter().copied();
        Ok(Doc {
            first: first_channel(&czi)?,
            extras: extras.filter(|d| !b"CS".contains(&d.letter)).collect(),
            assoc_rasters: Mutex::new(vec![None; assoc.len()]),
            source,
            further,
            czi,
            images,
            assoc,
        })
    }

    fn files(&self) -> Vec<&[u8]> {
        std::iter::once(self.source.bytes())
            .chain(self.further.iter().map(Source::bytes))
            .collect()
    }

    fn pages(&self) -> u32 {
        (self.images.len() + self.assoc.len()) as u32
    }

    /// The channels composited, or offered by a stack.
    fn grey_channels(&self) -> Vec<Chan> {
        let grey = |c: &Channel| {
            let pixel = c.pixel.filter(|p| !p.is_colour())?;
            let meta = channel_meta(&self.czi, c.index);
            let display = meta.and_then(|m| m.display);
            Some(Chan {
                c: c.index,
                sample: 0,
                name: meta.map_or(String::new(), |m| m.name.clone()),
                colour: display.and_then(|d| d.colour),
                window: window(display, pixel),
            })
        };
        self.czi.channels.iter().filter_map(grey).collect()
    }

    /// Red, green and blue of a colour image, for a stack.
    fn colour_channels(&self) -> Vec<Chan> {
        let (c, pixel) = self.first;
        [
            ("R", 2, [255, 0, 0]),
            ("G", 1, [0, 255, 0]),
            ("B", 0, [0, 0, 255]),
        ]
        .map(|(name, sample, colour)| Chan {
            c,
            sample,
            name: name.to_owned(),
            colour: Some(colour),
            window: sample_max(pixel).map(|m| (0.0, m)),
        })
        .into()
    }

    /// The plane of channel `c` with every extra dimension at its first position plus `pos`
    /// (in `extras` order).
    fn plane(&self, scene: Option<i32>, c: i32, pos: &[u32]) -> czi::Coords {
        let mut at = vec![(b'C', c)];
        at.extend(scene.map(|s| (b'S', s)));
        at.extend(self.extras.iter().zip(pos).map(|(e, p)| {
            let p = (*p).min(e.size.saturating_sub(1));
            (e.letter, e.start.saturating_add_unsigned(p))
        }));
        self.czi.at(&at)
    }

    /// Associated page `i`, decoded once.
    fn associated(&self, i: usize, cancel: &CancelToken) -> Result<Arc<Raster>> {
        if let Some(Some(r)) = self.assoc_rasters.lock().get(i) {
            return Ok(r.clone());
        }
        if cancel.is_cancelled() {
            return Err(DecodeError::Cancelled);
        }
        let a = self
            .assoc
            .get(i)
            .and_then(|(a, _)| self.czi.attachments.get(*a))
            .ok_or_else(|| DecodeError::Malformed("no such page".into()))?;
        let data = self
            .czi
            .attached(&self.files(), a)
            .ok_or_else(|| DecodeError::Malformed(format!("attachment {} is lost", a.name)))?;
        let img = if a.kind == "CZI" {
            embedded(data, cancel.flag())?
        } else {
            let img =
                wsi::external::decode_image(data, Some(cancel.flag())).map_err(wsi_dec::map_err)?;
            let long = img.width.max(img.height);
            wsi::box_reduce_rgba(&img, wsi_dec::pow2(long.div_ceil(ASSOCIATED_MAX)))
        };
        let r = Arc::new(wsi_dec::rgba_raster(img, (0, 0), 1));
        if let Some(slot) = self.assoc_rasters.lock().get_mut(i) {
            *slot = Some(r.clone());
        }
        Ok(r)
    }

    fn assoc_bytes(&self) -> usize {
        let kept = self.assoc_rasters.lock();
        kept.iter().flatten().map(|r| r.memory_bytes()).sum()
    }

    fn memory_bytes(&self) -> usize {
        self.assoc_bytes() + self.czi.memory_bytes()
    }

    fn trim(&self) -> usize {
        let n = self.assoc_bytes();
        self.assoc_rasters.lock().iter_mut().for_each(|r| *r = None);
        n + self.czi.trim()
    }

    /// Channels that aren't shown: beside colour tiles only those are, and the other way round.
    fn hidden_channels(&self) -> usize {
        let left_out = |c: &&Channel| match c.pixel {
            Some(p) if p.is_colour() => c.index != self.first.0,
            p => p.is_none() || self.first.1.is_colour(),
        };
        self.czi.channels.iter().filter(left_out).count()
    }

    /// Lost tiles, and the attachments that are neither pages nor ZEN's own tables (event
    /// lists, time stamps, focus positions...).
    fn unshown(&self) -> Vec<Unshown> {
        let own = |a: &Attachment| a.kind.starts_with("CZ") && a.kind != "CZI" && a.kind != "CZPML";
        let files = self.czi.attachments.iter().enumerate();
        let files = files.filter(|(i, a)| !own(a) && self.assoc.iter().all(|(p, _)| p != i));
        let mut out: Vec<_> = files
            .map(|(_, a)| Unshown::Attachment(a.name.as_str().into()))
            .collect();
        if self.czi.unreadable > 0 {
            out.push(Unshown::Damaged(self.czi.unreadable));
        }
        match self.hidden_channels() {
            0 => {}
            n => out.push(Unshown::Channels(n)),
        }
        out
    }
}

/// The image of a CZI file inside another one, at most [`ASSOCIATED_MAX`] on a side.
fn embedded(data: &[u8], cancel: &AtomicBool) -> Result<wsi::Rgba> {
    let czi = czi::parse(&[data]).map_err(micro_err)?;
    let (c, pixel) = first_channel(&czi)?;
    let b = czi.bounds;
    let scale = b.w.max(b.h).div_ceil(ASSOCIATED_MAX).max(1);
    let r = czi::Region {
        at: czi.at(&[(b'C', c)]),
        x: b.x.into(),
        y: b.y.into(),
        width: b.w.div_ceil(scale),
        height: b.h.div_ceil(scale),
        scale,
        cancel: Some(cancel),
        parallel: true,
    };
    let v = czi.rgb(&[data], &r).map_err(micro_err)?;
    let window = window(channel_meta(&czi, c).and_then(|m| m.display), pixel);
    let ramp = if pixel.is_colour() {
        colour_ramp(pixel, window)
    } else {
        let (lo, hi) = window.unwrap_or_else(|| {
            let seen = || v.data.iter().map(|p| p[0]).filter(|v| v.is_finite());
            let (lo, hi) = (seen().reduce(f32::min), seen().reduce(f32::max));
            (lo.unwrap_or(0.0).into(), hi.unwrap_or(0.0).into())
        });
        ramp(lo, if hi > lo { hi } else { lo + 1.0 })
    };
    Ok(to_rgba(&v, (r.width, r.height), ramp))
}

/// What takes `lo` to 0 and `hi` to 255, rounded: a factor and an offset.
fn ramp(lo: f64, hi: f64) -> (f32, f32) {
    let k = 255.0 / (hi - lo);
    (k as f32, (0.5 - lo * k) as f32)
}

/// How a colour pixel's values are shown: 8-bit as stored, 16-bit through `window` (else the
/// top 8 bits), float from 0 to 1.
fn colour_ramp(pixel: Pixel, window: Option<(f64, f64)>) -> (f32, f32) {
    match (pixel, window) {
        (Pixel::Bgr24 | Pixel::Bgra32, _) => (1.0, 0.5),
        (Pixel::Bgr48, Some((lo, hi))) => ramp(lo, hi),
        (Pixel::Bgr48, None) => (1.0 / 256.0, 0.0),
        _ => ramp(0.0, 1.0),
    }
}

/// Through `ramp` to 8 bits; black where there is nothing.
fn to_rgba(v: &czi::Values<[f32; 3]>, size: (u32, u32), (k, b): (f32, f32)) -> wsi::Rgba {
    // The cast takes NaN to 0 and stops at 0 and 255.
    let level = |v: f32| (v * k + b) as u8;
    let pixels = v.data.iter();
    wsi::Rgba {
        width: size.0,
        height: size.1,
        data: pixels
            .flat_map(|p| [level(p[0]), level(p[1]), level(p[2]), 255])
            .collect(),
        truncated: v.truncated,
    }
}

/// The `specular-wsi` reader of one image page.
struct Reader {
    doc: Arc<Doc>,
    page: ImagePage,
    chans: Vec<Chan>,
}

impl Reader {
    /// A region of the page; Z and T as asked, other dimensions at their first position.
    fn region<'a>(&self, c: i32, o: &wsi::ReadOptions<'a>) -> wsi::Result<czi::Region<'a>> {
        let r = o
            .region
            .ok_or_else(|| wsi::Error::Malformed("no region".into()))?;
        let pos: Vec<u32> = self
            .doc
            .extras
            .iter()
            .map(|e| match e.letter {
                b'Z' => o.position.z,
                b'T' => o.position.t,
                _ => 0,
            })
            .collect();
        let scale = o.scale.max(1);
        let from = |start: i32, at: u32| i64::from(start) + i64::from(at) * i64::from(scale);
        Ok(czi::Region {
            at: self.doc.plane(self.page.scene, c, &pos),
            x: from(self.page.rect.x, r.x),
            y: from(self.page.rect.y, r.y),
            width: r.w,
            height: r.h,
            scale,
            cancel: o.cancel,
            parallel: o.parallel,
        })
    }
}

fn wsi_err(e: specular_micro::Error) -> wsi::Error {
    use specular_micro::Error as E;
    match e {
        E::Cancelled => wsi::Error::Cancelled,
        E::TooLarge => wsi::Error::TooLarge,
        E::NeedsMemory(n) => wsi::Error::NeedsMemory(n),
        E::Unsupported(s) => wsi::Error::Unsupported(s),
        e => wsi::Error::Malformed(e.to_string()),
    }
}

impl wsi::external::External for Reader {
    fn read_channel(&self, channel: u32, o: &wsi::ReadOptions) -> wsi::Result<wsi::Plane> {
        let chan = self
            .chans
            .get(channel as usize)
            .ok_or_else(|| wsi::Error::Malformed("no such channel".into()))?;
        let r = self.region(chan.c, o)?;
        let v = self
            .doc
            .czi
            .channel(&self.doc.files(), &r, chan.sample)
            .map_err(wsi_err)?;
        Ok(wsi::Plane {
            width: r.width,
            height: r.height,
            values: v.data,
            truncated: v.truncated,
        })
    }

    fn read_rgb(&self, o: &wsi::ReadOptions) -> wsi::Result<wsi::Rgba> {
        let (c, pixel) = self.doc.first;
        let r = self.region(c, o)?;
        let v = self.doc.czi.rgb(&self.doc.files(), &r).map_err(wsi_err)?;
        let display = channel_meta(&self.doc.czi, c).and_then(|m| m.display);
        let ramp = colour_ramp(pixel, window(display, pixel));
        Ok(to_rgba(&v, (r.width, r.height), ramp))
    }

    fn read_associated(&self, _i: usize, _cancel: Option<&AtomicBool>) -> wsi::Result<wsi::Rgba> {
        Err(wsi::Error::Unsupported(
            "associated images are pages".into(),
        ))
    }
}

/// The pages of a document: images first, then associated images.
fn open_page(doc: &Arc<Doc>, page: u32) -> Result<Arc<dyn Session>> {
    let n = doc.images.len() as u32;
    if page < n {
        return Ok(Arc::new(CziSession::new(doc.clone(), page)?));
    }
    let i = (page - n) as usize;
    if i >= doc.assoc.len() {
        return Err(DecodeError::Unsupported("no such page".into()));
    }
    let r = doc.associated(i, &CancelToken::new())?;
    let info = ImageInfo {
        format: Format::Czi,
        width: r.width,
        height: r.height,
        orientation: Orientation::NORMAL,
        icc_profile: None,
        has_alpha: false,
        bit_depth: 8,
        progressive: false,
        coding: "8-bit RGB".into(),
        embedded_preview: None,
        fast_regions: false,
        scales: &wsi_dec::SCALES[..4],
    };
    Ok(Arc::new(AssocSession {
        doc: doc.clone(),
        index: i,
        page,
        info,
    }))
}

/// One scene (or the whole document).
struct CziSession {
    doc: Arc<Doc>,
    page: u32,
    image: ImagePage,
    slide: wsi::Slide,
    info: ImageInfo,
    summary: ScienceSummary,
    /// Science planes for a small stack: the channels they span.
    nd: Option<Vec<Chan>>,
    planes: PlaneCache,
}

impl CziSession {
    fn new(doc: Arc<Doc>, page: u32) -> Result<CziSession> {
        let image = doc.images[page as usize].clone();
        let (w, h) = (image.rect.w, image.rect.h);
        let pixel = doc.first.1;
        let multichannel = !pixel.is_colour();
        let chans = if multichannel {
            doc.grey_channels()
        } else {
            Vec::new()
        };
        let deep = chans.len() > 1 || doc.extras.iter().any(|e| e.size > 1);
        let small = u64::from(w) * u64::from(h) <= wsi_dec::ND_MAX_PIXELS;
        let nd = (deep && small).then(|| {
            if multichannel {
                chans.clone()
            } else {
                doc.colour_channels()
            }
        });
        let mut levels = vec![wsi::Level {
            width: w,
            height: h,
            downsample: 1.0,
        }];
        levels.extend(doc.czi.pyramid(image.scene).iter().map(|d| wsi::Level {
            width: ((f64::from(w) / d).ceil() as u32).max(1),
            height: ((f64::from(h) / d).ceil() as u32).max(1),
            downsample: *d,
        }));
        let size = |letter| {
            let e = doc.extras.iter().find(|e| e.letter == letter);
            e.map_or(1, |e| e.size)
        };
        let meta = &doc.czi.meta;
        let mut props = wsi::Props::new(wsi::Vendor::Zeiss);
        props.mpp = match meta.scaling {
            [Some(x), Some(y), _] => Some((x * 1e6, y * 1e6)),
            _ => None,
        };
        props.objective = meta.magnification;
        props.scanner = meta.microscope.clone();
        props.date = meta.acquired.clone();
        props.name = Some(image.name.clone()).filter(|n| !n.is_empty());
        props.z_step = meta.scaling[2].map(|z| z * 1e6);
        props.t_step = meta.t_step;
        props.sample = sample_summary(&doc);
        let channels: Vec<wsi::Channel> = chans
            .iter()
            .map(|c| wsi::Channel {
                name: c.name.clone(),
                colour: c.colour,
                window: c.window,
            })
            .collect();
        let spec = wsi::external::Spec {
            props,
            width: w,
            height: h,
            levels: levels.clone(),
            channels: if multichannel {
                channels
            } else {
                vec![wsi::Channel::default()]
            },
            size_z: size(b'Z'),
            size_t: size(b'T'),
            associated: Vec::new(),
            multichannel,
        };
        let reader = Reader {
            doc: doc.clone(),
            page: image.clone(),
            chans,
        };
        let slide = wsi::Slide::open_external(spec, Box::new(reader)).map_err(wsi_dec::map_err)?;
        let level_sizes: Vec<(u32, u32)> = levels.iter().map(|l| (l.width, l.height)).collect();
        let mut coding = slide.props.sample.clone();
        if level_sizes.len() > 1 {
            coding += &format!(", {} levels", level_sizes.len());
        }
        let info = ImageInfo {
            format: Format::Czi,
            width: w,
            height: h,
            orientation: Orientation::NORMAL,
            icc_profile: None,
            has_alpha: false,
            bit_depth: pixel.layout().map_or(8, |(_, s)| s.bytes() as u8 * 8),
            progressive: false,
            coding,
            embedded_preview: None,
            fast_regions: true,
            scales: wsi_dec::scales_upto(slide.max_scale()),
        };
        let summary = summary(&doc, &image, &slide, nd.as_deref(), &level_sizes);
        Ok(CziSession {
            doc,
            page,
            image,
            slide,
            info,
            summary,
            nd,
            planes: PlaneCache::new(),
        })
    }

    /// Plane `index` (channel, then the extra dimensions with more than one position) at full
    /// size.
    fn plane(&self, chans: &[Chan], index: &[u32], cancel: &CancelToken) -> Result<Arc<NdPlane>> {
        let s = &self.summary;
        for (k, a) in s.axes.iter().enumerate() {
            if index.get(k).copied().unwrap_or(0) >= a.len {
                return Err(DecodeError::Malformed("no such plane".into()));
            }
        }
        let mut rest = index.iter().copied();
        let chan = match s.channel_axis {
            Some(_) => rest.next().unwrap_or(0),
            None => 0,
        };
        let chan = chans
            .get(chan as usize)
            .ok_or_else(|| DecodeError::Malformed("no such plane".into()))?;
        let pos: Vec<u32> = self
            .doc
            .extras
            .iter()
            .map(|e| match e.size {
                0 | 1 => 0,
                _ => rest.next().unwrap_or(0),
            })
            .collect();
        self.planes.get_or(index, cancel, || {
            let b = self.image.rect;
            let r = czi::Region {
                at: self.doc.plane(self.image.scene, chan.c, &pos),
                x: b.x.into(),
                y: b.y.into(),
                width: b.w,
                height: b.h,
                scale: 1,
                cancel: Some(cancel.flag()),
                parallel: true,
            };
            let v = self
                .doc
                .czi
                .channel(&self.doc.files(), &r, chan.sample)
                .map_err(micro_err)?;
            Ok(NdPlane {
                width: b.w,
                height: b.h,
                values: v.data,
                truncated: v.truncated,
            })
        })
    }
}

/// "16-bit grey (14 significant), JPEG XR": the main pixel type and the codings.
fn sample_summary(doc: &Doc) -> String {
    let mut pixels = doc.czi.pixels.clone();
    pixels.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    let main = pixels.first().map_or(Pixel::Unknown, |(p, _)| *p);
    let mut s = pixel_text(main).to_owned();
    if let Some(b) = channel_meta(&doc.czi, doc.first.0).and_then(|c| c.bits)
        && matches!(main, Pixel::Gray16 | Pixel::Bgr48)
        && b < 16
    {
        s += &format!(" ({b} significant)");
    }
    let mut codings = doc.czi.codings.clone();
    codings.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    let names: Vec<String> = codings.iter().map(|(c, _)| coding_text(*c)).collect();
    s += ", ";
    s += &names.join(" + ");
    s
}

fn kw(k: impl Into<String>, v: impl ToString) -> (String, String, String) {
    (k.into(), v.to_string(), String::new())
}

/// The axis name and unit of an extra dimension.
fn extra_name(letter: u8) -> &'static str {
    match letter {
        b'Z' => "Z",
        b'T' => "T",
        b'H' => "Phase",
        b'I' => "Illumination",
        b'R' => "Rotation",
        b'V' => "View",
        b'B' => "Block",
        _ => "",
    }
}

fn summary(
    doc: &Doc,
    image: &ImagePage,
    slide: &wsi::Slide,
    nd: Option<&[Chan]>,
    levels: &[(u32, u32)],
) -> ScienceSummary {
    let czi = &doc.czi;
    let f = &czi.meta;
    let mut axes = Vec::new();
    let mut channel_axis = None;
    let mut colours = Vec::new();
    let mut ranges = Vec::new();
    if let Some(chans) = nd {
        if chans.len() > 1 {
            channel_axis = Some(0);
            axes.push(NdAxis {
                name: "C".into(),
                len: chans.len() as u32,
                unit: String::new(),
                labels: chans.iter().map(|c| c.name.clone()).collect(),
                wcs_axis: None,
                linear: None,
                kind: AxisKind::Channel,
            });
            if chans.iter().all(|c| c.colour.is_some()) {
                colours = chans
                    .iter()
                    .filter_map(|c| c.colour)
                    .map(|c| c.map(|v| f32::from(v) / 255.0))
                    .collect();
            }
        }
        if chans.iter().all(|c| c.window.is_some()) {
            ranges = chans.iter().filter_map(|c| c.window).collect();
        }
        for e in doc.extras.iter().filter(|e| e.size > 1) {
            let (unit, step) = match e.letter {
                b'Z' => ("µm", f.scaling[2].map(|z| z * 1e6)),
                b'T' => ("s", f.t_step),
                _ => ("", None),
            };
            axes.push(NdAxis {
                name: extra_name(e.letter).into(),
                len: e.size,
                unit: step.map_or(String::new(), |_| unit.to_owned()),
                labels: Vec::new(),
                wcs_axis: None,
                linear: step.map(|step| Linear { offset: 0.0, step }),
                kind: AxisKind::Cube,
            });
        }
    }
    let pixel = slide
        .props
        .mpp
        .filter(|m| m.0 > 0.0 && m.1 > 0.0)
        .map(|(x, y)| PixelCalibration {
            x: Linear {
                offset: 0.0,
                step: x,
            },
            y: Linear {
                offset: 0.0,
                step: y,
            },
            unit_x: "µm".into(),
            unit_y: "µm".into(),
        });
    let mut k = vec![kw(
        "CZI version",
        format!("{}.{}", czi.version.0, czi.version.1),
    )];
    if !doc.further.is_empty() {
        k.push(kw("Files", 1 + doc.further.len()));
    }
    if czi.part != 0 {
        k.push(kw("File of the document", i64::from(czi.part) + 1));
    }
    k.push(kw("Sub-blocks", czi.subblocks));
    if czi.unreadable > 0 {
        k.push(kw("Unreadable sub-blocks", czi.unreadable));
    }
    if czi.rebuilt {
        k.push(kw("Directory", "damaged, rebuilt from the sub-blocks"));
    }
    k.push(kw("Pixels", sample_summary(doc)));
    let dims: Vec<String> = czi
        .dims
        .iter()
        .map(|d| format!("{} {}", char::from(d.letter), d.size))
        .collect();
    if !dims.is_empty() {
        k.push(kw("Dimensions", dims.join(", ")));
    }
    if let Some((lo, hi)) = czi.mosaic {
        k.push(kw("Mosaic tiles", i64::from(hi) - i64::from(lo) + 1));
    }
    if doc.images.len() > 1 {
        k.push(kw("Scenes", doc.images.len()));
    }
    if let Some(s) = image.scene {
        k.push(kw("Scene", i64::from(s) + 1));
    }
    k.push(kw(
        "Position",
        format!("{}, {} (sub-block coordinates)", image.rect.x, image.rect.y),
    ));
    if levels.len() > 1 {
        let l: Vec<String> = levels.iter().map(|(w, h)| format!("{w}×{h}")).collect();
        k.push(kw("Pyramid", l.join(", ")));
    }
    if let Some(z) = f.scaling[2] {
        k.push(kw("Z step (µm)", format!("{:.4}", z * 1e6)));
    }
    for c in &czi.channels {
        let m = channel_meta(czi, c.index).cloned().unwrap_or_default();
        let mut v = if m.name.is_empty() {
            format!("#{}", c.index)
        } else {
            m.name.clone()
        };
        if let Some(fl) = m.fluorophore.filter(|fl| *fl != m.name) {
            v += &format!(", {fl}");
        }
        if let Some(ex) = m.excitation {
            v += &format!(", excitation {ex} nm");
        }
        if let Some(em) = m.emission {
            v += &format!(", emission {em} nm");
        }
        if let Some(p) = c.pixel {
            v += &format!(", {}", pixel_text(p));
        }
        if let Some(b) = m.bits {
            v += &format!(", {b} bits");
        }
        if let Some(d) = m.display {
            if let Some([r, g, b]) = d.colour {
                v += &format!(", colour #{r:02X}{g:02X}{b:02X}");
            }
            v += &format!(", display {:.4}–{:.4}", d.low, d.high);
            if !d.enabled {
                v += ", hidden in ZEN";
            }
        }
        k.push(kw(format!("Channel {}", i64::from(c.index) + 1), v));
    }
    match doc.hidden_channels() {
        0 => {}
        n => k.push(kw("Channels not shown", n)),
    }
    if let Some(o) = &f.objective {
        k.push(kw("Objective", o));
    }
    if let Some(na) = f.na {
        k.push(kw("Numerical aperture", na));
    }
    if let Some(d) = &f.detector {
        k.push(kw("Detector", d));
    }
    if let Some(a) = &f.application {
        k.push(kw("Software", a));
    }
    for (key, v) in [
        ("Name", &f.name),
        ("Title", &f.title),
        ("Description", &f.description),
        ("Created", &f.created),
        ("User", &f.user),
        ("Comment", &f.comment),
    ] {
        k.extend(v.as_ref().map(|v| kw(key, v)));
    }
    if nd.is_none() && doc.extras.iter().any(|e| e.size > 1) {
        k.push(kw("Shown", "the first Z, T and other positions"));
    }
    let pyramid = levels.len() > 1;
    ScienceSummary {
        width: image.rect.w,
        height: image.rect.h,
        axes,
        channel_axis,
        sample: slide.props.sample.clone(),
        instrument: f.microscope.clone(),
        date_obs: f.acquired.clone(),
        title: f.title.clone().or_else(|| f.name.clone()),
        keywords: Arc::new(k),
        kind: if pyramid || nd.is_none() {
            ScienceKind::Slide
        } else {
            ScienceKind::Microscopy
        },
        pixel,
        pixel_source: Some(PixelSource::Vendor),
        magnification: f.magnification,
        detector: f.objective.clone(),
        channel_colours: colours,
        display_ranges: ranges,
        raster_only: nd.is_none(),
        vendor: Some("Zeiss".into()),
        levels: levels.to_vec(),
        ..Default::default()
    }
}

impl Session for CziSession {
    fn info(&self) -> &ImageInfo {
        &self.info
    }
    fn source(&self) -> &Arc<Source> {
        &self.doc.source
    }
    fn colour_model(&self) -> Option<&'static str> {
        Some(if !self.slide.multichannel() {
            "RGB"
        } else if self.slide.channels.len() > 1 {
            "Multichannel"
        } else {
            "Greyscale"
        })
    }
    /// The file's thumbnail attachment, when it has one.
    fn decode_preview(&self) -> Option<Result<Raster>> {
        let i = self
            .doc
            .assoc
            .iter()
            .position(|(_, l)| *l == SlideImage::Thumbnail)?;
        Some(
            self.doc
                .associated(i, &CancelToken::new())
                .map(|r| (*r).clone()),
        )
    }
    fn decode(&self, req: &DecodeRequest, cancel: &CancelToken) -> Result<Raster> {
        let scale = wsi_dec::pow2(req.scale);
        let flag = cancel.flag();
        let o = wsi::ReadOptions {
            scale,
            region: wsi_dec::region(req.region),
            position: wsi::Position::default(),
            cancel: Some(flag),
            parallel: req.parallel,
        };
        let img = self
            .slide
            .read(wsi::Files { data: &[] }, &o)
            .map_err(wsi_dec::map_err)?;
        let origin = req.region.map_or((0, 0), |r| (r.x, r.y));
        Ok(wsi_dec::rgba_raster(img, origin, scale))
    }
    fn decode_memory(&self, req: &DecodeRequest) -> u64 {
        let s = wsi_dec::pow2(req.scale);
        let (w, h) = match req.region {
            Some(r) => (r.w, r.h),
            None => (self.info.width.div_ceil(s), self.info.height.div_ceil(s)),
        };
        // The output, one plane per composited channel (f32) and the tiles being decoded.
        let channels = self.slide.channels.len().clamp(1, 16) as u64;
        u64::from(w) * u64::from(h) * (4 + 4 * channels + 8) + (64 << 20)
    }
    fn memory_bytes(&self) -> usize {
        self.planes.memory_bytes() + self.doc.memory_bytes()
    }
    fn trim_memory(&self) -> usize {
        self.planes.clear() + self.doc.trim()
    }
    fn page_count(&self) -> u32 {
        self.doc.pages()
    }
    fn page_index(&self) -> u32 {
        self.page
    }
    fn page_label(&self) -> Option<PageLabel> {
        if self.doc.pages() <= 1 {
            return None;
        }
        Some(PageLabel::Slide(
            if self.page == 0 && self.doc.images.len() == 1 {
                SlideImage::Main
            } else {
                SlideImage::Other(Arc::from(self.image.name.as_str()))
            },
        ))
    }
    fn open_page(&self, page: u32) -> Result<Arc<dyn Session>> {
        open_page(&self.doc, page)
    }
    fn unshown(&self) -> Vec<Unshown> {
        let mut out = self.doc.unshown();
        let flat = self.summary.raster_only && self.doc.extras.iter().any(|e| e.size > 1);
        out.extend(flat.then_some(Unshown::Positions));
        out
    }
    fn science(&self) -> Option<&ScienceSummary> {
        Some(&self.summary)
    }
    fn nd_plane(&self, index: &[u32], cancel: &CancelToken) -> Option<Result<Arc<NdPlane>>> {
        let chans = self.nd.as_ref()?;
        Some(self.plane(chans, index, cancel))
    }
}

/// A label, slide preview or thumbnail: decoded whole once, then reduced and cropped.
struct AssocSession {
    doc: Arc<Doc>,
    index: usize,
    page: u32,
    info: ImageInfo,
}

impl Session for AssocSession {
    fn info(&self) -> &ImageInfo {
        &self.info
    }
    fn source(&self) -> &Arc<Source> {
        &self.doc.source
    }
    fn colour_model(&self) -> Option<&'static str> {
        Some("RGB")
    }
    fn decode_preview(&self) -> Option<Result<Raster>> {
        None
    }
    fn decode(&self, req: &DecodeRequest, cancel: &CancelToken) -> Result<Raster> {
        let full = self.doc.associated(self.index, cancel)?;
        let scale = wsi_dec::pow2(req.scale);
        let level = if scale > 1 {
            let src = wsi::Rgba {
                width: full.width,
                height: full.height,
                data: full.planes[0].data.clone(),
                truncated: full.truncated,
            };
            wsi_dec::rgba_raster(wsi::box_reduce_rgba(&src, scale), (0, 0), scale)
        } else {
            (*full).clone()
        };
        Ok(match req.region {
            Some(r) => wsi_dec::crop(&level, r),
            None => level,
        })
    }
    fn decode_memory(&self, _req: &DecodeRequest) -> u64 {
        u64::from(self.info.width) * u64::from(self.info.height) * 4 * 3
    }
    fn memory_bytes(&self) -> usize {
        self.doc.memory_bytes()
    }
    fn trim_memory(&self) -> usize {
        self.doc.trim()
    }
    fn scaled_decode_cheap(&self) -> bool {
        false
    }
    fn page_count(&self) -> u32 {
        self.doc.pages()
    }
    fn page_index(&self) -> u32 {
        self.page
    }
    fn page_label(&self) -> Option<PageLabel> {
        Some(PageLabel::Slide(self.doc.assoc[self.index].1.clone()))
    }
    fn open_page(&self, page: u32) -> Result<Arc<dyn Session>> {
        open_page(&self.doc, page)
    }
    fn unshown(&self) -> Vec<Unshown> {
        self.doc.unshown()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn libczi_is_found_by_its_file_name() {
        if !cfg!(windows) {
            assert_eq!(
                libczi_version("liblibCZI.so.0.70.0").as_deref(),
                Some("0.70.0")
            );
            assert_eq!(libczi_version("liblibCZI.so").as_deref(), Some(""));
            assert_eq!(
                libczi_version("liblibCZI.0.70.0.dylib").as_deref(),
                Some("0.70.0")
            );
            assert_eq!(libczi_version("liblibCZIAPI.so"), None);
            assert_eq!(libczi_version("libczi.txt"), None);
        }
        let d = std::env::temp_dir().join(format!("czi-find-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        assert!(find_czi(Some(&d)).is_err());
        let name = if cfg!(windows) {
            "libCZI.dll"
        } else {
            "liblibCZI.so.0.70.0"
        };
        std::fs::write(d.join(name), b"").unwrap();
        std::fs::write(d.join("liblibCZI.so.1"), b"").unwrap();
        let (dir, v) = find_czi(Some(&d)).unwrap();
        assert_eq!(dir, d);
        assert_eq!(v, if cfg!(windows) { "installed" } else { "0.70.0" });
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn colours_through_their_ramps() {
        let show = |p: [f32; 3], ramp| {
            let v = czi::Values {
                data: vec![p, [f32::NAN; 3]],
                truncated: false,
            };
            let px = to_rgba(&v, (2, 1), ramp).data;
            assert_eq!(px[3..], [255, 0, 0, 0, 255]);
            [px[0], px[1], px[2]]
        };
        let eight = colour_ramp(Pixel::Bgr24, Some((9.0, 10.0)));
        assert_eq!(show([30.0, 20.4, 255.0], eight), [30, 20, 255]);
        let wide = [0.0, 16384.0, 65535.0];
        assert_eq!(show(wide, colour_ramp(Pixel::Bgr48, None)), [0, 64, 255]);
        let window = Some((0.0, 32768.0));
        assert_eq!(show(wide, colour_ramp(Pixel::Bgr48, window)), [0, 128, 255]);
        let float = colour_ramp(Pixel::Bgr96Float, None);
        assert_eq!(show([-1.0, 0.5, 7.0], float), [0, 128, 255]);
    }
}
