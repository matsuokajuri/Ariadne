//! Zeiss CZI (ZEN, Axioscan, Celldiscoverer, LSM 8x0 / 9x0): the `ZISRAWFILE` container.
//!
//! A CZI file is a run of segments on 32-byte boundaries, each with a 16-byte name, its
//! allocated and its used size. The file header says where the sub-block directory, the XML
//! metadata and the attachment directory are. Every image tile is a sub-block: a rectangle of
//! the document's pixel coordinates at one position of the other dimensions (C, Z, T, S for
//! scene, H phase, I illumination, R rotation, V view, B block), a mosaic index M, a pixel
//! type and a coding. A tile stored smaller than the rectangle it covers belongs to the
//! pyramid; how much smaller is free (2 and 3 are common).
//!
//! [`parse`] reads the directory once and sorts it by plane, pyramid level and row, so a region
//! touches only the tiles that cover it, however many there are. A missing or damaged directory
//! is rebuilt by going from segment to segment. A document may continue in further files
//! ([`is_part`]). Regions are composed in mosaic order (higher M on top) from the coarsest level
//! that is fine enough, box-averaged down to the size wanted; what no tile covers is NaN.
//!
//! Codings: none, JPEG, JPEG XR, zstd (0 and 1, with the low/high byte split). Pixel types:
//! every grey and BGR type; not the complex ones. LZW and the camera-specific codings are not
//! read. Tiles that can't be read are counted ([`Czi::unreadable`]) and mark the regions they
//! lie in as truncated. The alpha of BGRA tiles and the valid-pixel masks some files attach to
//! their tiles are left out.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::io::Read;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use parking_lot::Mutex;
use rayon::prelude::*;
use specular_core::Reservation;
use specular_wsi::xml::{self, Element};

use crate::{Error, MAX_PLANE, Result, Sample};

/// The segment that starts a CZI file.
pub const MAGIC: &[u8] = b"ZISRAWFILE";
/// The dimensions of a plane, in the order of [`Coords`] (X, Y and M are a tile's own).
pub const AXES: [u8; 9] = *b"ZCTRSIHVB";
const C: usize = 1;
const S: usize = 4;

/// Longest metadata XML read.
const MAX_XML: usize = 64 << 20;
/// Most channels listed.
const MAX_CHANNELS: u32 = 4096;
/// Most dimensions in one directory entry (the format has twelve).
const MAX_DIMS: usize = 64;
/// Bytes searched for the next segment, in all, once the chain of segments is broken.
const MAX_SEARCH: usize = 512 << 20;
/// Decoded tiles kept between reads (the newest one always, whatever its size).
const CACHE: usize = 128 << 20;
/// Most of them: they are looked through one by one.
const MAX_CACHED: usize = 4096;
/// Most samples averaged along each side of an output pixel.
const TAPS: u32 = 4;
/// "Not given", in the coordinates of a directory entry.
const NONE: i32 = i32::MIN;

/// Where a plane stands in each dimension of [`AXES`].
pub type Coords = [i32; 9];

/// How a tile's samples are stored (little-endian; colours blue first).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Pixel {
    Gray8,
    Gray16,
    Gray32,
    Gray32Float,
    Gray64Float,
    Bgr24,
    Bgr48,
    Bgr96Float,
    Bgra32,
    /// Two floats per sample; not read.
    Complex,
    Unknown,
}

impl Pixel {
    fn from_id(id: i32) -> Pixel {
        match id {
            0 => Pixel::Gray8,
            1 => Pixel::Gray16,
            2 => Pixel::Gray32Float,
            3 => Pixel::Bgr24,
            4 => Pixel::Bgr48,
            8 => Pixel::Bgr96Float,
            9 => Pixel::Bgra32,
            10 | 11 => Pixel::Complex,
            12 => Pixel::Gray32,
            13 => Pixel::Gray64Float,
            _ => Pixel::Unknown,
        }
    }

    /// Samples per pixel and how each is stored; `None` for the types not read.
    pub fn layout(self) -> Option<(usize, Sample)> {
        Some(match self {
            Pixel::Gray8 => (1, Sample::U8),
            Pixel::Gray16 => (1, Sample::U16),
            Pixel::Gray32 => (1, Sample::U32),
            Pixel::Gray32Float => (1, Sample::F32),
            Pixel::Gray64Float => (1, Sample::F64),
            Pixel::Bgr24 => (3, Sample::U8),
            Pixel::Bgr48 => (3, Sample::U16),
            Pixel::Bgr96Float => (3, Sample::F32),
            Pixel::Bgra32 => (4, Sample::U8),
            Pixel::Complex | Pixel::Unknown => return None,
        })
    }

    pub fn is_colour(self) -> bool {
        self.layout().is_some_and(|(n, _)| n > 1)
    }
}

/// How a tile is compressed (the file's own number).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Coding(pub i32);

impl Coding {
    const RAW: Coding = Coding(0);
    const JPEG: Coding = Coding(1);
    const JPEG_XR: Coding = Coding(4);
    const ZSTD0: Coding = Coding(5);
    const ZSTD1: Coding = Coding(6);

    pub fn is_read(self) -> bool {
        [
            Coding::RAW,
            Coding::JPEG,
            Coding::JPEG_XR,
            Coding::ZSTD0,
            Coding::ZSTD1,
        ]
        .contains(&self)
    }
}

/// A rectangle in the document's pixel coordinates (its origin is anywhere, often negative).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

impl Rect {
    fn right(&self) -> i64 {
        i64::from(self.x) + i64::from(self.w)
    }

    fn bottom(&self) -> i64 {
        i64::from(self.y) + i64::from(self.h)
    }

    fn union(self, o: Rect) -> Rect {
        let (x, y) = (self.x.min(o.x), self.y.min(o.y));
        let side = |end: i64, start: i32| u32::try_from(end - i64::from(start)).unwrap_or(u32::MAX);
        Rect {
            x,
            y,
            w: side(self.right().max(o.right()), x),
            h: side(self.bottom().max(o.bottom()), y),
        }
    }

    /// Whether this covers `o` but for a margin of `slack`.
    fn covers(&self, o: &Rect, slack: i64) -> bool {
        i64::from(self.x) <= i64::from(o.x) + slack
            && i64::from(self.y) <= i64::from(o.y) + slack
            && self.right() >= o.right() - slack
            && self.bottom() >= o.bottom() - slack
    }
}

/// A dimension of the document: its letter in [`AXES`], first position and count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dim {
    pub letter: u8,
    pub start: i32,
    pub size: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scene {
    pub index: i32,
    /// What its full-size tiles cover.
    pub bounds: Rect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Channel {
    /// Its position in the C dimension.
    pub index: i32,
    /// `None` when its pixel type is not read (or it has no tiles).
    pub pixel: Option<Pixel>,
}

/// A file inside the document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attachment {
    pub name: String,
    /// Its type as the file gives it: `JPG`, `CZI`, `CZTIMS`...
    pub kind: String,
    file: usize,
    pos: u64,
}

/// A channel's look in ZEN.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Display {
    /// Shown in ZEN.
    pub enabled: bool,
    pub colour: Option<[u8; 3]>,
    /// Black and white point, fractions of the sample range.
    pub low: f64,
    pub high: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChannelMeta {
    pub name: String,
    pub fluorophore: Option<String>,
    /// Wavelengths, nm.
    pub excitation: Option<f64>,
    pub emission: Option<f64>,
    /// Significant bits per sample.
    pub bits: Option<u32>,
    pub display: Option<Display>,
}

/// What the metadata XML says.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Meta {
    /// Metres per pixel along X, Y and Z.
    pub scaling: [Option<f64>; 3],
    /// Seconds between T positions.
    pub t_step: Option<f64>,
    /// Channels by their position in C.
    pub channels: Vec<ChannelMeta>,
    pub microscope: Option<String>,
    pub objective: Option<String>,
    pub magnification: Option<f64>,
    pub na: Option<f64>,
    pub detector: Option<String>,
    pub application: Option<String>,
    pub acquired: Option<String>,
    pub name: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub created: Option<String>,
    pub user: Option<String>,
    pub comment: Option<String>,
}

/// One tile.
#[derive(Clone, Copy, Debug)]
struct Tile {
    /// Which of the document's files holds it (none: `usize::MAX`), and where its segment is.
    file: usize,
    pos: u64,
    rect: Rect,
    stored: (u32, u32),
    m: i32,
    /// Its place in the directory.
    order: u32,
    pixel: Pixel,
    coding: Coding,
}

/// A directory entry: its tile, still without a file, and the plane it lies in.
struct Entry {
    at: Coords,
    part: i32,
    level: u8,
    tile: Tile,
}

/// The tiles of one plane and pyramid level, sorted by row.
#[derive(Debug)]
struct Run {
    at: Coords,
    level: u8,
    tiles: Range<usize>,
    bounds: Rect,
    tallest: u32,
}

/// A decoded tile, laid out as an uncompressed one.
#[derive(Debug)]
struct Block {
    pixel: Pixel,
    width: u32,
    height: u32,
    data: Vec<u8>,
    truncated: bool,
    _held: Reservation,
}

enum Data<'a> {
    Stored(&'a [u8]),
    Decoded(Arc<Block>),
}

/// What a decoded tile is known by: thousands of entries may point at the same data.
type Key = (usize, u64, (u32, u32), Pixel, Coding);

#[derive(Debug, Default)]
struct Cache {
    /// The last used one at the back. `None` could not be decoded, and is not tried again.
    blocks: VecDeque<(Key, Option<Arc<Block>>)>,
    bytes: usize,
}

/// A document: everything except the pixels.
#[derive(Debug)]
pub struct Czi {
    pub version: (u32, u32),
    /// The number of the opened file in a document of several files (0: the main one).
    pub part: i32,
    /// The directory was missing or damaged, and rebuilt from the file.
    pub rebuilt: bool,
    /// Tiles of every level.
    pub subblocks: usize,
    /// Those whose data are not there (cut off, or in a file that is missing), or are in a
    /// coding or pixel type that is not read, and entries that make no sense.
    pub unreadable: usize,
    /// The dimensions the tiles have, in the order of [`AXES`].
    pub dims: Vec<Dim>,
    /// The first and last mosaic index.
    pub mosaic: Option<(i32, i32)>,
    /// What the full-size tiles cover.
    pub bounds: Rect,
    /// The scenes, by index; empty when the document has no scene dimension.
    pub scenes: Vec<Scene>,
    pub channels: Vec<Channel>,
    /// Pixel types and codings with how many tiles have them.
    pub pixels: Vec<(Pixel, usize)>,
    pub codings: Vec<(Coding, usize)>,
    pub attachments: Vec<Attachment>,
    pub meta: Meta,
    tiles: Vec<Tile>,
    /// Sorted by plane, then level.
    runs: Vec<Run>,
    /// How many times smaller each level is.
    levels: Vec<f64>,
    cache: Mutex<Cache>,
}

/// What to read of a plane.
#[derive(Clone, Copy, Debug)]
pub struct Region<'a> {
    pub at: Coords,
    /// The top left corner, in the document's coordinates.
    pub x: i64,
    pub y: i64,
    /// The size wanted; each pixel stands for `scale` × `scale` of the document's.
    pub width: u32,
    pub height: u32,
    pub scale: u32,
    pub cancel: Option<&'a AtomicBool>,
    /// Decode tiles on every core.
    pub parallel: bool,
}

/// The pixels of a region, rows top-down: NaN where no tile lies.
#[derive(Clone, Debug, PartialEq)]
pub struct Values<T> {
    pub data: Vec<T>,
    /// Some tiles in it could not be read, or not wholly.
    pub truncated: bool,
}

/// Where a tile falls in the region being read.
#[derive(Clone, Copy)]
struct Hit {
    tile: usize,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
}

/// A tile's part of the region, `Hit::w` × `Hit::h`.
struct Patch<const N: usize> {
    data: Vec<[f32; N]>,
    truncated: bool,
}

fn bad(m: &str) -> Error {
    Error::Malformed(format!("CZI: {m}"))
}

fn le_i32(b: &[u8], at: usize) -> Option<i32> {
    crate::le_u32(b, at).map(|v| v as i32)
}

/// Text up to its first NUL.
fn text_field(b: &[u8]) -> String {
    let b = b.split(|c| *c == 0).next().unwrap_or(b);
    String::from_utf8_lossy(b).trim().to_owned()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    File,
    Directory,
    SubBlock,
    Metadata,
    AttachmentDirectory,
    Attachment,
    Deleted,
}

/// A segment's kind, what follows its header (to the end of the file, whatever size it claims),
/// and where the next segment starts.
struct Segment<'a> {
    kind: Kind,
    data: &'a [u8],
    next: usize,
}

fn segment(file: &[u8], pos: u64) -> Option<Segment<'_>> {
    let pos = usize::try_from(pos).ok()?;
    let start = pos.checked_add(32)?;
    let head = file.get(pos..start)?;
    let kind = match head[..16].split(|c| *c == 0).next()? {
        b"ZISRAWFILE" => Kind::File,
        b"ZISRAWDIRECTORY" => Kind::Directory,
        b"ZISRAWSUBBLOCK" => Kind::SubBlock,
        b"ZISRAWMETADATA" => Kind::Metadata,
        b"ZISRAWATTDIR" => Kind::AttachmentDirectory,
        b"ZISRAWATTACH" => Kind::Attachment,
        b"DELETED" => Kind::Deleted,
        _ => return None,
    };
    let allocated = usize::try_from(crate::le_u64(head, 16)?).unwrap_or(usize::MAX);
    Some(Segment {
        kind,
        data: file.get(start..)?,
        next: start.saturating_add(allocated),
    })
}

struct Header {
    version: (u32, u32),
    primary: [u8; 16],
    id: [u8; 16],
    part: i32,
    directory: u64,
    metadata: u64,
    attachments: u64,
}

fn header(file: &[u8]) -> Result<Header> {
    let s = segment(file, 0)
        .filter(|s| s.kind == Kind::File)
        .ok_or_else(|| bad("no file header"))?;
    let read = || {
        let d = s.data;
        Some(Header {
            version: (crate::le_u32(d, 0)?, crate::le_u32(d, 4)?),
            primary: d.get(16..32)?.try_into().ok()?,
            id: d.get(32..48)?.try_into().ok()?,
            part: le_i32(d, 48)?,
            directory: crate::le_u64(d, 52)?,
            metadata: crate::le_u64(d, 60)?,
            attachments: crate::le_u64(d, 72)?,
        })
    };
    read().ok_or(Error::Truncated("CZI header"))
}

/// Whether `other` is a further file of the document `main` is the main file of. ZEN calls them
/// `name(1).czi`, `name(2).czi`..., as Windows calls copies: only the ids inside tell.
pub fn is_part(main: &[u8], other: &[u8]) -> bool {
    match (header(main), header(other)) {
        (Ok(a), Ok(b)) => b.primary == a.id && b.id != a.id && b.part != a.part,
        _ => false,
    }
}

/// A directory entry (`DV` schema) and its length. The entry is `None` when it is well formed
/// but describes no tile; the whole is `None` when what follows can't be found.
fn entry(b: &[u8]) -> Option<(Option<Entry>, usize)> {
    if b.get(..2)? != b"DV" {
        return None;
    }
    let count = usize::try_from(le_i32(b, 28)?).ok()?;
    if count > MAX_DIMS {
        return None;
    }
    let len = 32 + 20 * count;
    let dims = b.get(32..len)?;
    let mut e = Entry {
        at: [NONE; 9],
        part: le_i32(b, 14)?,
        level: 0,
        tile: Tile {
            file: usize::MAX,
            pos: crate::le_u64(b, 6)?,
            rect: Rect::default(),
            stored: (0, 0),
            m: NONE,
            order: 0,
            pixel: Pixel::from_id(le_i32(b, 2)?),
            coding: Coding(le_i32(b, 18)?),
        },
    };
    let mut ok = true;
    for d in dims.chunks_exact(20) {
        let start = le_i32(d, 4)?;
        let size = u32::try_from(le_i32(d, 8)?).unwrap_or(0);
        // 0: as large as the tile is.
        let stored = u32::try_from(le_i32(d, 16)?).ok().filter(|&n| n > 0);
        let t = &mut e.tile;
        match d[0] {
            b'X' => (t.rect.x, t.rect.w, t.stored.0) = (start, size, stored.unwrap_or(size)),
            b'Y' => (t.rect.y, t.rect.h, t.stored.1) = (start, size, stored.unwrap_or(size)),
            b'M' => t.m = start,
            c => match AXES.iter().position(|a| *a == c) {
                // Several planes in one tile: none of ZEN's files have them.
                Some(k) => {
                    e.at[k] = start;
                    ok &= size <= 1;
                }
                None => ok &= start == 0,
            },
        }
    }
    let r = &e.tile.rect;
    let max = i64::from(i32::MAX);
    ok &= r.w > 0 && r.h > 0 && r.right() <= max && r.bottom() <= max;
    Some((ok.then_some(e), len))
}

/// The directory at `pos`: its tiles, the entries that make no sense, and whether it is whole.
fn directory(file: &[u8], pos: u64) -> Option<(Vec<Entry>, usize, bool)> {
    let s = segment(file, pos).filter(|s| s.kind == Kind::Directory && pos > 0)?;
    let count = usize::try_from(le_i32(s.data, 0)?).ok()?;
    let (mut out, mut senseless, mut at) = (Vec::new(), 0, 128);
    for k in 0..count {
        let Some((e, len)) = s.data.get(at..).and_then(entry) else {
            return Some((out, senseless + count - k, false));
        };
        match e {
            Some(e) => out.push(e),
            None => senseless += 1,
        }
        at += len;
    }
    Some((out, senseless, count > 0))
}

fn attachment(b: &[u8], pos: u64, file: usize) -> Option<Attachment> {
    let b = b.get(..128).filter(|b| b.starts_with(b"A1"))?;
    Some(Attachment {
        name: text_field(&b[48..]),
        kind: text_field(&b[40..48]),
        file,
        pos,
    })
}

/// What a file holds, found without its directories.
#[derive(Default)]
struct Scan {
    entries: Vec<Entry>,
    senseless: usize,
    attachments: Vec<Attachment>,
    metadata: u64,
}

/// Goes through the file from segment to segment.
fn scan(file: &[u8], index: usize) -> Scan {
    let mut out = Scan::default();
    let (mut pos, mut search) = (0, MAX_SEARCH);
    while pos < file.len() {
        let Some(s) = segment(file, pos as u64) else {
            // The chain is broken: the next segment starts on some 32-byte boundary.
            let mut rest = file[pos..].chunks_exact(32).skip(1).take(search / 32);
            let Some(n) = rest.position(|c| c.starts_with(b"ZISRAW")) else {
                break;
            };
            search -= n * 32;
            pos += (n + 1) * 32;
            continue;
        };
        match s.kind {
            Kind::SubBlock => match s.data.get(16..).and_then(entry) {
                Some((Some(mut e), _)) => {
                    e.tile.pos = pos as u64;
                    e.tile.file = index;
                    out.entries.push(e);
                }
                _ => out.senseless += 1,
            },
            Kind::Metadata => out.metadata = pos as u64,
            Kind::Attachment => out.attachments.extend(
                s.data
                    .get(16..)
                    .and_then(|b| attachment(b, pos as u64, index)),
            ),
            _ => {}
        }
        // The last segment of an unfinished file has no size, a damaged one a wrong size.
        let good = s.next == file.len() || segment(file, s.next as u64).is_some();
        pos = if good { s.next } else { pos + 32 };
    }
    out
}

/// The tiles of one file, without a file for those its directory puts in another one.
struct Listing {
    entries: Vec<Entry>,
    senseless: usize,
    /// What else the file has, when its directory was no good.
    rebuilt: Option<Scan>,
}

fn list(file: &[u8], h: &Header, index: usize) -> Listing {
    let found = directory(file, h.directory);
    if let Some((entries, senseless, true)) = found {
        return Listing {
            entries,
            senseless,
            rebuilt: None,
        };
    }
    let mut s = scan(file, index);
    let (mut entries, mut senseless) = (std::mem::take(&mut s.entries), s.senseless);
    // What a damaged directory still has may be more than what the file does.
    if let Some((e, n, _)) = found
        && e.len() > entries.len()
    {
        (entries, senseless) = (e, n);
    }
    Listing {
        entries,
        senseless,
        rebuilt: Some(s),
    }
}

/// Reads a document: its main (or only) file, then its further files ([`is_part`]) in any
/// order. Reading its pixels takes the same `files`.
pub fn parse(files: &[&[u8]]) -> Result<Czi> {
    let main = files.first().ok_or(Error::NoImage)?;
    let h = header(main)?;
    let Listing {
        mut entries,
        mut senseless,
        rebuilt,
    } = list(main, &h, 0);
    // Which file has which number. One that is not the main file still numbers itself 0.
    let mut parts = HashMap::from([(h.part, 0)]);
    parts.entry(0).or_insert(0);
    let mut damaged = rebuilt.is_some();
    let listed: HashSet<i32> = entries.iter().map(|e| e.part).collect();
    for (i, f) in files.iter().enumerate().skip(1) {
        let Ok(o) = header(f) else { continue };
        parts.entry(o.part).or_insert(i);
        if !listed.contains(&o.part) {
            // Not in the main file's directory: the file has its own.
            let l = list(f, &o, i);
            senseless += l.senseless;
            damaged |= l.rebuilt.is_some();
            entries.extend(l.entries.into_iter().map(|mut e| {
                e.tile.file = i;
                e
            }));
        }
    }
    if entries.is_empty() {
        return Err(Error::NoImage);
    }
    let mut unreadable = senseless;
    let mut types: BTreeMap<Pixel, usize> = BTreeMap::new();
    let mut codings: BTreeMap<Coding, usize> = BTreeMap::new();
    let mut there = 0;
    for (i, e) in entries.iter_mut().enumerate() {
        let t = &mut e.tile;
        t.order = i as u32;
        if t.file == usize::MAX {
            t.file = parts.get(&e.part).copied().unwrap_or(usize::MAX);
        }
        *types.entry(t.pixel).or_default() += 1;
        *codings.entry(t.coding).or_default() += 1;
        let inside = files
            .get(t.file)
            .is_some_and(|f| t.pos.saturating_add(32) <= f.len() as u64);
        there += usize::from(inside);
        if !inside || t.pixel.layout().is_none() || !t.coding.is_read() {
            unreadable += 1;
        }
    }
    if there == 0 {
        return Err(Error::Truncated("CZI tiles"));
    }
    if !types.keys().any(|p| p.layout().is_some()) {
        return Err(Error::Unsupported("CZI: pixel type".into()));
    }
    if !codings.keys().any(|c| c.is_read()) {
        let names: Vec<String> = codings.keys().map(|c| c.0.to_string()).collect();
        return Err(Error::Unsupported(format!(
            "CZI: coding {}",
            names.join(", ")
        )));
    }

    // Dimensions; a tile that leaves one out stands at its first position.
    let mut dims = Vec::new();
    let mut first = [0; 9];
    for (k, letter) in AXES.into_iter().enumerate() {
        let used = || entries.iter().map(|e| e.at[k]).filter(|v| *v != NONE);
        if let (Some(start), Some(last)) = (used().min(), used().max()) {
            first[k] = start;
            dims.push(Dim {
                letter,
                start,
                size: last.abs_diff(start).saturating_add(1),
            });
        }
    }
    for e in &mut entries {
        for (v, f) in e.at.iter_mut().zip(first) {
            if *v == NONE {
                *v = f;
            }
        }
    }
    let used = || entries.iter().map(|e| e.tile.m).filter(|v| *v != NONE);
    let mosaic = used().min().zip(used().max());

    let levels = sort_levels(&mut entries);
    entries.sort_unstable_by_key(|e| {
        let t = &e.tile;
        (e.at, e.level, t.rect.y, t.rect.x, t.order)
    });
    let mut runs: Vec<Run> = Vec::new();
    let tiles: Vec<Tile> = entries.iter().map(|e| e.tile).collect();
    for (i, e) in entries.iter().enumerate() {
        let r = e.tile.rect;
        match runs
            .last_mut()
            .filter(|l| (l.at, l.level) == (e.at, e.level))
        {
            Some(l) => {
                l.tiles.end = i + 1;
                l.bounds = l.bounds.union(r);
                l.tallest = l.tallest.max(r.h);
            }
            None => runs.push(Run {
                at: e.at,
                level: e.level,
                tiles: i..i + 1,
                bounds: r,
                tallest: r.h,
            }),
        }
    }
    drop(entries);

    // A scene is as large as its finest tiles say (coarser ones are rounded up).
    let mut scenes: BTreeMap<i32, (u8, Rect)> = BTreeMap::new();
    let mut channels: BTreeMap<i32, Pixel> = BTreeMap::new();
    for r in &runs {
        scenes
            .entry(r.at[S])
            .and_modify(|(level, b)| match r.level.cmp(level) {
                std::cmp::Ordering::Less => (*level, *b) = (r.level, r.bounds),
                std::cmp::Ordering::Equal => *b = b.union(r.bounds),
                std::cmp::Ordering::Greater => {}
            })
            .or_insert((r.level, r.bounds));
        if let Some(t) = tiles.get(r.tiles.start) {
            channels.entry(r.at[C]).or_insert(t.pixel);
        }
    }
    let scenes: Vec<Scene> = scenes
        .into_iter()
        .map(|(index, (_, bounds))| Scene { index, bounds })
        .collect();
    let bounds = scenes
        .iter()
        .map(|s| s.bounds)
        .reduce(Rect::union)
        .ok_or(Error::NoImage)?;
    let count = |letter| dims.iter().find(|d| d.letter == letter).map(|d| d.size);
    let channels = (0..count(b'C').unwrap_or(1).min(MAX_CHANNELS))
        .map(|i| {
            let index = first[C].saturating_add(i as i32);
            let pixel = channels.get(&index).copied();
            Channel {
                index,
                pixel: pixel.filter(|p| p.layout().is_some()),
            }
        })
        .collect();

    let mut attachments = attachment_directory(main, h.attachments);
    let mut metadata = metadata(main, h.metadata);
    if attachments.is_none() || metadata.is_none() {
        let s = rebuilt.as_ref();
        // Only a file that lost its directory too is worth going through.
        attachments = attachments.or_else(|| s.map(|s| s.attachments.clone()));
        metadata = metadata.or_else(|| s.and_then(|s| self::metadata(main, s.metadata)));
    }
    Ok(Czi {
        version: h.version,
        part: h.part,
        rebuilt: damaged,
        subblocks: tiles.len() + senseless,
        unreadable,
        scenes: if count(b'S').is_some() {
            scenes
        } else {
            Vec::new()
        },
        dims,
        mosaic,
        bounds,
        channels,
        pixels: types.into_iter().collect(),
        codings: codings.into_iter().collect(),
        attachments: attachments.unwrap_or_default(),
        meta: metadata.unwrap_or_default(),
        tiles,
        runs,
        levels,
        cache: Mutex::default(),
    })
}

/// Finds the pyramid levels and gives every tile its own: how many times smaller each level is,
/// the finest first.
///
/// Nothing in the file numbers the levels, and the stored size of a tile at the edge of the
/// image is rounded, the more so the smaller it is. So the largest tiles say which levels there
/// are, and a small one joins the level its rounding allows.
fn sort_levels(entries: &mut [Entry]) -> Vec<f64> {
    let longest = |e: &Entry| e.tile.stored.0.max(e.tile.stored.1);
    let shrunk = |e: &Entry| {
        let (r, s) = (&e.tile.rect, e.tile.stored);
        let f = if s.0 >= s.1 {
            f64::from(r.w) / f64::from(s.0)
        } else {
            f64::from(r.h) / f64::from(s.1)
        };
        f.max(1.0)
    };
    let mut by_size: Vec<usize> = (0..entries.len()).collect();
    by_size.sort_unstable_by_key(|&i| std::cmp::Reverse(entries.get(i).map(longest)));
    let mut levels: Vec<f64> = Vec::new();
    for i in by_size {
        let Some(e) = entries.get_mut(i) else {
            continue;
        };
        let f = shrunk(e);
        let near = levels
            .iter()
            .enumerate()
            .map(|(k, l)| (k, (f / l).max(l / f)))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        let rounding = 1.0 / f64::from(longest(e));
        let slack = 1.15 + rounding;
        e.level = match near {
            Some((k, off)) if off <= slack || levels.len() >= 64 => k as u8,
            _ => {
                let whole = f.round();
                levels.push(if (f - whole).abs() < whole * (0.01 + rounding).min(0.05) {
                    whole
                } else {
                    f
                });
                (levels.len() - 1) as u8
            }
        };
    }
    let mut order: Vec<usize> = (0..levels.len()).collect();
    order.sort_unstable_by(|&a, &b| levels[a].total_cmp(&levels[b]));
    let mut rank = vec![0; levels.len()];
    for (new, &old) in order.iter().enumerate() {
        rank[old] = new as u8;
    }
    for e in entries {
        e.level = rank[usize::from(e.level)];
    }
    order.into_iter().map(|k| levels[k]).collect()
}

fn attachment_directory(file: &[u8], pos: u64) -> Option<Vec<Attachment>> {
    let s = segment(file, pos).filter(|s| s.kind == Kind::AttachmentDirectory && pos > 0)?;
    let count = usize::try_from(le_i32(s.data, 0)?).ok()?;
    let entries = s.data.get(256..)?.chunks_exact(128).take(count);
    Some(
        entries
            .filter_map(|b| attachment(b, crate::le_u64(b, 12)?, 0))
            .collect(),
    )
}

fn metadata(file: &[u8], pos: u64) -> Option<Meta> {
    let s = segment(file, pos).filter(|s| s.kind == Kind::Metadata && pos > 0)?;
    let len = usize::try_from(le_i32(s.data, 0)?).ok()?;
    let xml = s.data.get(256..256usize.checked_add(len.min(MAX_XML))?)?;
    Some(Meta::read(
        String::from_utf8_lossy(xml).trim_matches(['\u{feff}', '\0']),
    ))
}

fn text(e: Option<&Element>) -> Option<String> {
    e.map(|e| e.text.trim().to_owned())
        .filter(|t| !t.is_empty())
}

fn num(e: Option<&Element>) -> Option<f64> {
    e?.text.trim().parse().ok().filter(|v: &f64| v.is_finite())
}

fn attr(e: Option<&Element>, name: &str) -> Option<String> {
    e?.attr(name)
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

/// The element at `path` below `e`.
fn find<'a>(e: Option<&'a Element>, path: &str) -> Option<&'a Element> {
    path.split('/').try_fold(e?, |e, name| e.child(name))
}

/// `#AARRGGBB` or `#RRGGBB`.
fn colour(e: Option<&Element>) -> Option<[u8; 3]> {
    let hex = e?.text.trim().strip_prefix('#')?;
    if !matches!(hex.len(), 6 | 8) || !hex.is_ascii() {
        return None;
    }
    let v = u32::from_str_radix(hex, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

impl Meta {
    /// Reads the metadata XML; what it does not say (or a document that is none) stays empty.
    pub fn read(xml: &str) -> Meta {
        let root = xml::parse(xml).ok();
        let meta = find(root.as_ref(), "Metadata");
        let info = find(meta, "Information");
        let image = find(info, "Image");
        let doc = find(info, "Document");
        // The objective used, among those of the microscope.
        let objectives = find(info, "Instrument/Objectives");
        let used = attr(find(image, "ObjectiveSettings/ObjectiveRef"), "Id");
        let objective = objectives
            .and_then(|o| {
                o.all("Objective")
                    .find(|o| used.is_some() && o.attr("Id") == used.as_deref())
            })
            .or_else(|| find(objectives, "Objective"));
        let detector = find(info, "Instrument/Detectors/Detector");
        let app = find(info, "Application");
        let distances = find(meta, "Scaling/Items");
        let scaling = ["X", "Y", "Z"].map(|axis| {
            let mut all = distances?.all("Distance");
            num(all.find(|d| d.attr("Id") == Some(axis))?.child("Value"))
                .filter(|v| *v > 0.0 && *v < 1.0)
        });
        Meta {
            scaling,
            t_step: num(find(image, "Dimensions/T/Positions/Interval/Increment"))
                .filter(|s| *s > 0.0),
            channels: channels(
                find(image, "Dimensions/Channels"),
                find(meta, "DisplaySetting/Channels"),
            ),
            microscope: attr(find(info, "Instrument/Microscopes/Microscope"), "Name"),
            objective: attr(objective, "Name"),
            magnification: num(find(objective, "NominalMagnification")).filter(|m| *m > 0.0),
            na: num(find(objective, "LensNA")).filter(|m| *m > 0.0),
            detector: attr(detector, "Name").or_else(|| text(find(detector, "Model"))),
            application: match (text(find(app, "Name")), text(find(app, "Version"))) {
                (Some(n), Some(v)) => Some(format!("{n} {v}")),
                (n, _) => n,
            },
            acquired: text(find(image, "AcquisitionDateAndTime")),
            name: text(find(doc, "Name")),
            title: text(find(doc, "Title")),
            description: text(find(doc, "Description")),
            created: text(find(doc, "CreationDate")),
            user: text(find(doc, "UserName")),
            comment: text(find(doc, "Comment")),
        }
    }
}

/// The channels as the image's dimensions list them, each with its display settings (by id,
/// else by position).
fn channels(info: Option<&Element>, display: Option<&Element>) -> Vec<ChannelMeta> {
    let list = |e: Option<&'_ Element>| -> Vec<Element> {
        e.map_or(Vec::new(), |e| {
            let all = e.all("Channel").take(MAX_CHANNELS as usize);
            all.cloned().collect()
        })
    };
    let (info, display) = (list(info), list(display));
    (0..info.len().max(display.len()))
        .map(|i| {
            let c = info.get(i);
            let id = c.and_then(|c| c.attr("Id"));
            let d = display
                .iter()
                .find(|d| id.is_some() && d.attr("Id") == id)
                .or_else(|| display.get(i));
            let plain = text(find(d, "ColorMode")).is_some_and(|m| m == "None");
            ChannelMeta {
                name: attr(c, "Name")
                    .or_else(|| attr(d, "Name"))
                    .unwrap_or_default(),
                fluorophore: text(find(c, "Fluor")),
                excitation: num(find(c, "ExcitationWavelength")),
                emission: num(find(c, "EmissionWavelength")),
                bits: num(find(c, "ComponentBitCount"))
                    .filter(|b| (1.0..=64.0).contains(b))
                    .map(|b| b as u32),
                display: d.map(|d| Display {
                    enabled: d.child_text("IsSelected") != Some("false"),
                    colour: colour(d.child("Color"))
                        .or_else(|| colour(find(c, "Color")))
                        .filter(|_| !plain),
                    low: num(d.child("Low")).unwrap_or(0.0),
                    high: num(d.child("High")).unwrap_or(1.0),
                }),
            }
        })
        .collect()
}

/// The stored bytes of the tile whose segment is at `pos`, cut where the file ends.
fn payload(file: &[u8], pos: u64) -> Option<&[u8]> {
    let s = segment(file, pos).filter(|s| s.kind == Kind::SubBlock)?;
    let meta = usize::try_from(le_i32(s.data, 0)?).ok()?;
    let len = usize::try_from(crate::le_u64(s.data, 8)?).ok()?;
    // Its own directory entry follows, and at least 256 bytes in all come before the metadata.
    let dims = usize::try_from(le_i32(s.data, 16 + 28)?).ok()?;
    let fixed = dims.checked_mul(20)?.checked_add(16 + 32)?.max(256);
    let data = s.data.get(fixed.checked_add(meta)?..)?;
    Some(&data[..len.min(data.len())])
}

fn zstd(b: &[u8], len: usize) -> Result<Vec<u8>> {
    let d = ruzstd::decoding::StreamingDecoder::new(b).map_err(|_| bad("zstd tile"))?;
    let mut out = Vec::new();
    // Damaged data give what came before the damage.
    let _ = d.take(len as u64).read_to_end(&mut out);
    Ok(out)
}

/// A zstd tile with a header: its size (1, or 3 with a flag that the low bytes of all 16-bit
/// samples come first, then the high ones).
fn zstd1(b: &[u8], len: usize) -> Result<Vec<u8>> {
    let (skip, split) = match b {
        [1, ..] => (1, false),
        [3, 1, flags, ..] => (3, flags & 1 != 0),
        _ => return Err(bad("zstd tile header")),
    };
    let packed = zstd(b.get(skip..).unwrap_or_default(), len)?;
    if !split {
        return Ok(packed);
    }
    if packed.len() < len || !len.is_multiple_of(2) {
        return Err(Error::Truncated("CZI tile"));
    }
    let (low, high) = packed.split_at(len / 2);
    Ok(low.iter().zip(high).flat_map(|(l, h)| [*l, *h]).collect())
}

/// Samples of 1, 3 or more channels (red first) as an uncompressed tile has them.
fn stored_order<const B: usize, T: Copy>(
    v: &[T],
    channels: usize,
    bytes: impl Fn(T) -> [u8; B],
) -> Vec<u8> {
    match channels {
        1 | 2 => v.chunks_exact(channels).flat_map(|p| bytes(p[0])).collect(),
        n => v
            .chunks_exact(n.max(3))
            .flat_map(|p| [bytes(p[2]), bytes(p[1]), bytes(p[0])])
            .flatten()
            .collect(),
    }
}

/// A decoded picture: pixel type, size, bytes and whether some of it is missing.
type Picture = (Pixel, u32, u32, Vec<u8>, bool);

/// `most`: the largest picture (in pixels) worth decoding.
fn jpeg(b: &[u8], most: u64, cancel: Option<&AtomicBool>) -> Result<Picture> {
    use specular_jpeg as jp;
    let fail = |e: jp::JpegError| match e {
        jp::JpegError::Cancelled => Error::Cancelled,
        jp::JpegError::TooLarge(_) => Error::TooLarge,
        e => Error::Malformed(format!("CZI: JPEG tile: {e}")),
    };
    let info = jp::read_info(b).map_err(fail)?;
    if u64::from(info.width) * u64::from(info.height) > most {
        return Err(Error::TooLarge);
    }
    let _held =
        specular_core::budget::reserve(jp::memory_estimate(&info, jp::Scale::Full, None).peak())?;
    if info.precision > 8 {
        let img = jp::decode_wide(b, cancel).map_err(fail)?;
        let [p] = &img.planes[..] else {
            return Err(Error::Unsupported("CZI: deep colour JPEG".into()));
        };
        let data = stored_order(&p.data, 1, u16::to_le_bytes);
        return Ok((Pixel::Gray16, p.width, p.height, data, img.truncated));
    }
    let opts = jp::DecodeOptions {
        cancel,
        parallelism: jp::Parallelism::Single,
        ..Default::default()
    };
    let p = jp::decode(b, &opts).map_err(fail)?;
    Ok(match (p.layout, &p.planes[..]) {
        (jp::PlanesLayout::Gray, [g]) => {
            let rows = g.data.chunks(g.stride.max(1)).take(g.height as usize);
            let data = rows.flat_map(|r| r.iter().take(g.width as usize).copied());
            (Pixel::Gray8, g.width, g.height, data.collect(), p.truncated)
        }
        _ => {
            let data = stored_order(&jp::planes_to_rgba(&p), 4, |v| [v]);
            (Pixel::Bgr24, p.width, p.height, data, p.truncated)
        }
    })
}

fn jpeg_xr(b: &[u8], most: u64, cancel: Option<&AtomicBool>, serial: bool) -> Result<Picture> {
    use specular_jxr as jx;
    let opts = jx::DecodeOptions {
        cancel,
        max_samples: most * 4,
        serial,
    };
    let img = jx::decode(b, &opts).map_err(|e| match e {
        jx::Error::Cancelled => Error::Cancelled,
        jx::Error::TooLarge => Error::TooLarge,
        jx::Error::NeedsMemory(n) => Error::NeedsMemory(n),
        jx::Error::Unsupported(s) => Error::Unsupported(format!("CZI: JPEG XR tile: {s}")),
        e => Error::Malformed(format!("CZI: JPEG XR tile: {e}")),
    })?;
    let colour = match img.kind {
        jx::Kind::Gray => false,
        jx::Kind::Rgb => true,
        jx::Kind::Cmyk => return Err(Error::Unsupported("CZI: CMYK tile".into())),
    };
    let n = img.channels();
    let (pixel, data) = match &img.pixels {
        jx::Pixels::U8(v) => (
            if colour { Pixel::Bgr24 } else { Pixel::Gray8 },
            stored_order(v, n, |v| [v]),
        ),
        jx::Pixels::U16(v) => (
            if colour { Pixel::Bgr48 } else { Pixel::Gray16 },
            stored_order(v, n, u16::to_le_bytes),
        ),
        jx::Pixels::F32(v) => (
            if colour {
                Pixel::Bgr96Float
            } else {
                Pixel::Gray32Float
            },
            stored_order(v, n, f32::to_le_bytes),
        ),
    };
    Ok((pixel, img.width, img.height, data, img.truncated))
}

/// Which of a tile's samples an output pixel averages: from, to, and every how many.
type Taps = (u32, u32, u32);

/// The samples of a tile side (`stored` of them over `size` pixels of the document from
/// `start`) whose centres lie in each of `count` output pixels, the first of which starts at
/// `from`; where there is none, the sample nearest to what the pixel and the tile share.
fn taps(start: i32, size: u32, stored: u32, from: i64, scale: u32, count: u32) -> Vec<Taps> {
    // i128: a side of 2^32 pixels times 2^31 samples does not fit in 64 bits.
    let (size, n, scale) = (i128::from(size), i128::from(stored), i128::from(scale));
    let from = i128::from(from) - i128::from(start);
    let clamp = |v: i128| v.clamp(0, n) as u32;
    // ceil(edge · stored / size - ½)
    let first = |edge: i128| clamp(-(size - 2 * edge * n).div_euclid(2 * size));
    (0..count)
        .map(|i| {
            let edge = from + i128::from(i) * scale;
            let (a, b) = (first(edge), first(edge + scale));
            if a < b {
                return (a, b, (b - a).div_ceil(TAPS));
            }
            // What the pixel and the tile share.
            let (from, to) = (edge.max(0), (edge + scale).min(size));
            if from >= to {
                return (0, 0, 1);
            }
            let a = clamp((from + to) * n / (2 * size)).min(stored.saturating_sub(1));
            (a, a + 1, 1)
        })
        .collect()
}

impl Czi {
    /// The first position of every dimension, but for those given (by letter).
    pub fn at(&self, given: &[(u8, i32)]) -> Coords {
        AXES.map(|a| {
            let given = given.iter().find(|g| g.0 == a).map(|g| g.1);
            let first = || self.dims.iter().find(|d| d.letter == a).map(|d| d.start);
            given.or_else(first).unwrap_or(0)
        })
    }

    /// How many times smaller the pyramid levels of a scene (or of the whole document) are,
    /// without the full size.
    pub fn pyramid(&self, scene: Option<i32>) -> Vec<f64> {
        let runs = self.runs.iter();
        let used: BTreeSet<u8> = runs
            .filter(|r| scene.is_none_or(|s| r.at[S] == s))
            .map(|r| r.level)
            .collect();
        used.into_iter()
            .filter_map(|l| self.levels.get(usize::from(l)).copied())
            .filter(|d| *d > 1.0)
            .collect()
    }

    /// The bytes of an attachment, cut where the file ends.
    pub fn attached<'a>(&self, files: &[&'a [u8]], a: &Attachment) -> Option<&'a [u8]> {
        let s = segment(files.get(a.file)?, a.pos).filter(|s| s.kind == Kind::Attachment)?;
        let len = usize::try_from(le_i32(s.data, 0)?).ok()?;
        let data = s.data.get(256..)?;
        Some(&data[..len.min(data.len())])
    }

    /// Sample `sample` of the pixels of a region (grey has one, colours blue, green and red).
    pub fn channel(&self, files: &[&[u8]], r: &Region, sample: usize) -> Result<Values<f32>> {
        let v = self.compose(files, r, |n| [sample.min(n - 1)])?;
        Ok(Values {
            data: v.data.into_flattened(),
            truncated: v.truncated,
        })
    }

    /// The pixels of a region as red, green and blue, in the values of the file.
    pub fn rgb(&self, files: &[&[u8]], r: &Region) -> Result<Values<[f32; 3]>> {
        self.compose(files, r, |n| if n < 3 { [0; 3] } else { [2, 1, 0] })
    }

    /// Bytes of decoded tiles kept.
    pub fn memory_bytes(&self) -> usize {
        self.cache.lock().bytes
    }

    /// Lets go of the decoded tiles; returns how many bytes they were.
    pub fn trim(&self) -> usize {
        std::mem::take(&mut *self.cache.lock()).bytes
    }

    /// The tiles of the plane to read a region at `scale` from: the coarsest level fine enough
    /// that is as wide and high as the finest (one that was not finished is left alone).
    fn run(&self, at: &Coords, scale: u32) -> Option<&Run> {
        let from = self.runs.partition_point(|r| r.at < *at);
        let runs = self.runs.get(from..)?;
        let runs = &runs[..runs.partition_point(|r| r.at == *at)];
        let finest = runs.first()?;
        let good = |r: &&Run| {
            let d = self.levels.get(usize::from(r.level)).copied();
            d.is_some_and(|d| {
                d <= f64::from(scale) * 1.01 && r.bounds.covers(&finest.bounds, d as i64 * 2)
            })
        };
        Some(runs.iter().rev().find(good).unwrap_or(finest))
    }

    /// The tiles in a region, in the order they are laid.
    fn hits(&self, r: &Region) -> Vec<Hit> {
        let Some(run) = self.run(&r.at, r.scale) else {
            return Vec::new();
        };
        let scale = i64::from(r.scale);
        let (right, bottom) = (
            r.x + i64::from(r.width) * scale,
            r.y + i64::from(r.height) * scale,
        );
        let tiles = self.tiles.get(run.tiles.clone()).unwrap_or_default();
        let reach = r.y - i64::from(run.tallest);
        let from = tiles.partition_point(|t| i64::from(t.rect.y) <= reach);
        let to = tiles.partition_point(|t| i64::from(t.rect.y) < bottom);
        // Where a side from `a` to `b` falls among `n` output pixels: the first and how many.
        let span = |a: i64, b: i64, n: u32| {
            let first = a.div_euclid(scale).max(0);
            let end = (b + scale - 1).div_euclid(scale).min(i64::from(n));
            (first as u32, (end - first).max(0) as u32)
        };
        let mut hits: Vec<Hit> = (from..)
            .zip(&tiles[from..to.max(from)])
            .filter(|(_, t)| {
                let b = &t.rect;
                b.bottom() > r.y && b.right() > r.x && i64::from(b.x) < right
            })
            .map(|(i, t)| {
                let b = &t.rect;
                let (x, w) = span(i64::from(b.x) - r.x, b.right() - r.x, r.width);
                let (y, h) = span(i64::from(b.y) - r.y, b.bottom() - r.y, r.height);
                let tile = run.tiles.start + i;
                Hit { tile, x, y, w, h }
            })
            .collect();
        hits.sort_unstable_by_key(|h| {
            let t = &self.tiles[h.tile];
            (t.m, t.order)
        });
        hits
    }

    fn compose<const N: usize>(
        &self,
        files: &[&[u8]],
        r: &Region,
        pick: impl Fn(usize) -> [usize; N] + Sync,
    ) -> Result<Values<[f32; N]>> {
        let area = u64::from(r.width) * u64::from(r.height);
        if area > MAX_PLANE || r.scale == 0 {
            return Err(Error::TooLarge);
        }
        if area == 0 {
            return Ok(Values {
                data: Vec::new(),
                truncated: false,
            });
        }
        // The region, and about as much again in patches.
        let _held = specular_core::budget::reserve_n(area * 2, 4 * N as u64)?;
        let mut data = vec![[f32::NAN; N]; area as usize];
        let mut truncated = false;
        let hits = self.hits(r);
        let mut rest = &hits[..];
        while !rest.is_empty() {
            // As many at a time as together are not much larger than the region.
            let mut sum = 0;
            let n = rest.iter().take(256).take_while(|h| {
                let fits = sum <= area;
                sum += u64::from(h.w) * u64::from(h.h);
                fits
            });
            let (now, later) = rest.split_at(n.count().max(1));
            rest = later;
            let one = |h: &Hit| self.patch(files, h, r, &pick, hits.len() == 1);
            let patches: Vec<Option<Patch<N>>> = if r.parallel {
                now.par_iter().map(one).collect::<Result<_>>()?
            } else {
                now.iter().map(one).collect::<Result<_>>()?
            };
            for (h, p) in now.iter().zip(patches) {
                let Some(p) = p else {
                    truncated = true;
                    continue;
                };
                truncated |= p.truncated;
                let rows = data.chunks_exact_mut(r.width as usize).skip(h.y as usize);
                for (to, from) in rows.zip(p.data.chunks_exact((h.w as usize).max(1))) {
                    for (o, v) in to[h.x as usize..].iter_mut().zip(from) {
                        if !v[0].is_nan() {
                            *o = *v;
                        }
                    }
                }
            }
        }
        Ok(Values { data, truncated })
    }

    /// What a tile puts in the region; `None` when it can't be read.
    fn patch<const N: usize>(
        &self,
        files: &[&[u8]],
        h: &Hit,
        r: &Region,
        pick: &impl Fn(usize) -> [usize; N],
        alone: bool,
    ) -> Result<Option<Patch<N>>> {
        if r.cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            return Err(Error::Cancelled);
        }
        let t = &self.tiles[h.tile];
        let data = match self.block(files, h.tile, r.cancel, !(alone && r.parallel)) {
            Ok(d) => d,
            Err(e @ (Error::Cancelled | Error::NeedsMemory(_))) => return Err(e),
            Err(_) => return Ok(None),
        };
        let (pixel, width, height, bytes, truncated) = match &data {
            Data::Stored(b) => (t.pixel, t.stored.0, t.stored.1, *b, false),
            Data::Decoded(b) => (b.pixel, b.width, b.height, &b.data[..], b.truncated),
        };
        let Some((samples, kind)) = pixel.layout() else {
            return Ok(None);
        };
        let size = kind.bytes();
        let wanted = pick(samples).map(|k| k * size);
        let bpp = samples * size;
        let stride = width as usize * bpp;
        let scale = i64::from(r.scale);
        let across = r.x + i64::from(h.x) * scale;
        let down = r.y + i64::from(h.y) * scale;
        let mut cols = taps(t.rect.x, t.rect.w, t.stored.0, across, r.scale, h.w);
        let rows = taps(t.rect.y, t.rect.h, t.stored.1, down, r.scale, h.h);
        for c in &mut cols {
            c.1 = c.1.min(width);
        }
        let mut out = vec![[f32::NAN; N]; h.w as usize * h.h as usize];
        let line = |(&(top, end, step), out): (&Taps, &mut [[f32; N]])| {
            let mut cut = false;
            let mut count = vec![0u32; out.len()];
            for y in (top..end.min(height)).step_by(step.max(1) as usize) {
                let at = y as usize * stride;
                let Some(row) = bytes.get(at..at + stride) else {
                    cut = true;
                    break;
                };
                for ((o, n), &(from, to, step)) in out.iter_mut().zip(&mut count).zip(&cols) {
                    for x in (from..to).step_by(step.max(1) as usize) {
                        let px = &row[x as usize * bpp..][..bpp];
                        let v = wanted.map(|k| kind.read(&px[k..]));
                        if v.iter().any(|v| v.is_nan()) {
                            continue;
                        }
                        if *n == 0 {
                            *o = v;
                        } else {
                            o.iter_mut().zip(v).for_each(|(o, v)| *o += v);
                        }
                        *n += 1;
                    }
                }
            }
            for (o, n) in out.iter_mut().zip(count) {
                if n > 1 {
                    o.iter_mut().for_each(|v| *v /= n as f32);
                }
            }
            cut
        };
        let lines = (h.w as usize).max(1);
        let cut = if alone && r.parallel {
            let lines = rows.par_iter().zip(out.par_chunks_mut(lines)).map(line);
            lines.reduce(|| false, |a, b| a | b)
        } else {
            let lines = rows.iter().zip(out.chunks_mut(lines)).map(line);
            lines.fold(false, |a, b| a | b)
        };
        Ok(Some(Patch {
            data: out,
            truncated: truncated || cut,
        }))
    }

    fn block<'a>(
        &self,
        files: &[&'a [u8]],
        tile: usize,
        cancel: Option<&AtomicBool>,
        serial: bool,
    ) -> Result<Data<'a>> {
        let t = &self.tiles[tile];
        let (samples, kind) = t
            .pixel
            .layout()
            .ok_or_else(|| Error::Unsupported("CZI: pixel type".into()))?;
        let (w, h) = t.stored;
        let area = u64::from(w) * u64::from(h);
        if area > MAX_PLANE {
            return Err(Error::TooLarge);
        }
        let b = files
            .get(t.file)
            .and_then(|f| payload(f, t.pos))
            .ok_or(Error::Truncated("CZI tile"))?;
        if t.coding == Coding::RAW {
            return Ok(Data::Stored(b));
        }
        let decoded = |b: Option<Arc<Block>>| b.map(Data::Decoded).ok_or_else(|| bad("tile"));
        let key = (t.file, t.pos, t.stored, t.pixel, t.coding);
        {
            let mut c = self.cache.lock();
            if let Some(i) = c.blocks.iter().position(|(k, _)| *k == key)
                && let Some(hit) = c.blocks.remove(i)
            {
                let block = hit.1.clone();
                c.blocks.push_back(hit);
                return decoded(block);
            }
        }
        let bytes = area * (samples * kind.bytes()) as u64;
        let block = match t.decode(b, area, bytes, cancel, serial) {
            Ok(b) => Some(Arc::new(b)),
            // Another time there may be memory enough.
            Err(e @ (Error::Cancelled | Error::NeedsMemory(_) | Error::TooLarge)) => {
                return Err(e);
            }
            Err(_) if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) => {
                return Err(Error::Cancelled);
            }
            Err(_) => None,
        };
        let size = |b: &Option<Arc<Block>>| b.as_ref().map_or(0, |b| b.data.len());
        let mut c = self.cache.lock();
        // Another thread may have been at the same one.
        if c.blocks.iter().all(|(k, _)| *k != key) {
            c.bytes += size(&block);
            c.blocks.push_back((key, block.clone()));
        }
        while (c.bytes > CACHE || c.blocks.len() > MAX_CACHED) && c.blocks.len() > 1 {
            if let Some((_, old)) = c.blocks.pop_front() {
                c.bytes -= size(&old);
            }
        }
        decoded(block)
    }
}

impl Tile {
    /// The picture in `b`; `area` pixels of it take `bytes`.
    fn decode(
        &self,
        b: &[u8],
        area: u64,
        bytes: u64,
        cancel: Option<&AtomicBool>,
        serial: bool,
    ) -> Result<Block> {
        let held = specular_core::budget::reserve(bytes)?;
        let (w, h) = self.stored;
        let whole = |data: Vec<u8>| {
            let truncated = (data.len() as u64) < bytes;
            (self.pixel, w, h, data, truncated)
        };
        // Some tiles hold a picture a little larger or smaller than the directory says.
        let most = area * 2 + (1 << 16);
        let (pixel, width, height, data, truncated) = match self.coding {
            Coding::JPEG => jpeg(b, most, cancel)?,
            Coding::JPEG_XR => jpeg_xr(b, most, cancel, serial)?,
            Coding::ZSTD0 => whole(zstd(b, bytes as usize)?),
            Coding::ZSTD1 => whole(zstd1(b, bytes as usize)?),
            Coding(c) => return Err(Error::Unsupported(format!("CZI: coding {c}"))),
        };
        Ok(Block {
            pixel,
            width,
            height,
            data,
            truncated,
            _held: held,
        })
    }
}
