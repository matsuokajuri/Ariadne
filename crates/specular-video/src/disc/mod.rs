//! Films on discs (DVD-Video, Blu-ray, Video CD), from the disc's folder or an image of it: which
//! titles there are, and one of them as a single stretch of bytes the readers of programme
//! and transport streams take like any file.
//!
//! [`Disc::open`] lists the titles. [`Disc::source`] maps the files of one behind a sheet
//! ([`Sheet`]) that says which parts of the bytes to play, in which order, and what the
//! streams themselves do not: languages, chapters, the subtitles' colours. [`crate::ps`] and
//! [`crate::ts`] read the sheet with [`sheet`].
//!
//! Scrambled discs (CSS, AACS) are refused; nothing here undoes protection.

use std::fmt::Write as _;
use std::fs::File;
use std::io::{self, Read as _, Seek as _, SeekFrom};
use std::ops::Range;
use std::path::{Path, PathBuf};

use specular_core::Source;

mod bluray;
mod dvd;
#[cfg(test)]
mod tests;
mod udf;
mod vcd;

/// The largest table read (an `.IFO`, a playlist).
const TABLE: u64 = 8 << 20;
use specular_decode::DISC_MAGIC as MAGIC;
/// The magic, a byte for the kind of disc, a zero, the sheet's length, how many stretches.
const HEAD: usize = MAGIC.len() + 2 + 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Dvd,
    BluRay,
    /// Video CD, Super Video CD.
    Vcd,
}

/// Why a disc is not played.
#[derive(Debug)]
pub enum Refusal {
    /// It holds no film (a data disc, a music disc), or is no disc at all.
    NoFilm,
    /// Its video is encrypted.
    Protected,
    /// Its tables make no sense, or files are missing.
    Damaged,
    Io(io::Error),
}

/// Whom a stream is for, as far as the disc says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Note {
    #[default]
    None,
    /// Sound that describes the picture.
    Described,
    /// Captions for the hard of hearing.
    Captions,
    /// Shown even when subtitles are off.
    Forced,
    /// Comments of the makers.
    Commentary,
}

/// A stream the title uses: its id as [`crate::parse_movie_with`] takes it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stream {
    pub id: u64,
    pub lang: Option<String>,
    pub note: Note,
    pub default: bool,
}

/// A part of one of a title's files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Span {
    file: usize,
    from: u64,
    to: u64,
}

/// Where a chapter starts: `at` bytes into a span (DVD), and about when.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Chapter {
    span: usize,
    at: u64,
    us: i64,
}

/// The part of a span's clock that is played, and where on the timeline (90 kHz).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Clip {
    span: usize,
    from: i64,
    to: i64,
    at: i64,
}

#[derive(Clone, Debug, Default)]
pub struct Title {
    kind: Kind,
    pub number: u32,
    /// Which camera angle this is, of how many (0 or 1: there is only one).
    pub angle: usize,
    pub angles: usize,
    pub length_us: i64,
    pub sounds: Vec<Stream>,
    pub words: Vec<Stream>,
    palette: Vec<[u8; 3]>,
    files: Vec<String>,
    spans: Vec<Span>,
    chapters: Vec<Chapter>,
    clips: Vec<Clip>,
}

impl Title {
    pub fn chapters(&self) -> usize {
        self.chapters.len()
    }

    /// The same bytes, seen from the same angle.
    fn same(&self, o: &Title) -> bool {
        self.files == o.files && self.spans == o.spans && self.clips == o.clips
    }

    /// Whether everything `o` shows is part of this one.
    fn covers(&self, o: &Title) -> bool {
        self.files == o.files
            && !o.spans.is_empty()
            && o.spans.iter().all(|s| {
                let mut mine = self.spans.iter().filter(|m| m.file == s.file);
                mine.any(|m| m.from <= s.from && s.to <= m.to)
            })
    }
}

enum Place {
    /// The folder that holds `VIDEO_TS` or `BDMV`; or what is in `VIDEO_TS` itself, which
    /// may have any name, when `inner` is that name.
    Folder { root: PathBuf, inner: &'static str },
    Image {
        file: File,
        path: PathBuf,
        len: u64,
        tree: udf::Tree,
        raw: Option<Raw>,
    },
}

/// An image that keeps CD sectors whole.
#[derive(Clone, Copy, Debug)]
struct Raw {
    /// From one sector to the next (some keep the subchannels, too).
    size: u64,
    /// Where in a sector its 2048 bytes are.
    data: u64,
}

impl Raw {
    fn of(file: &File) -> Option<Raw> {
        const SYNC: [u8; 12] = [0, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 0];
        let head = read_at(file, 0, 16).filter(|b| b.starts_with(&SYNC))?;
        let next = |&n: &u64| read_at(file, n, 12).is_some_and(|b| b == SYNC);
        Some(Raw {
            size: [vcd::SECTOR, 2448].into_iter().find(next)?,
            data: if head[15] == 2 { 24 } else { 16 },
        })
    }

    /// The `n` bytes at `at` of the image without what is around the sectors' own.
    fn read(self, file: &File, at: u64, n: usize) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(n);
        while out.len() < n {
            let at = at + out.len() as u64;
            let inside = at % 2048;
            let some = (2048 - inside).min((n - out.len()) as u64);
            let from = at / 2048 * self.size + self.data + inside;
            out.extend(read_at(file, from, some as usize)?);
        }
        Some(out)
    }
}

/// The files of a disc, by paths like `VIDEO_TS/VTS_01_0.IFO`.
struct Volume(Place);

fn read_at(mut file: &File, at: u64, n: usize) -> Option<Vec<u8>> {
    file.seek(SeekFrom::Start(at)).ok()?;
    let mut out = Vec::with_capacity(n);
    file.take(n as u64).read_to_end(&mut out).ok()?;
    (out.len() == n).then_some(out)
}

impl Volume {
    fn image(path: &Path) -> Result<Volume, Refusal> {
        let file = specular_core::open_regular(path).map_err(Refusal::Io)?;
        let len = file.metadata().map_err(Refusal::Io)?.len();
        let raw = Raw::of(&file);
        let tree = match raw {
            Some(r) => udf::tree(&|at, n| r.read(&file, at, n), len / r.size * 2048),
            None => udf::tree(&|at, n| read_at(&file, at, n), len),
        };
        let tree = tree.ok_or(Refusal::NoFilm)?;
        Ok(Volume(Place::Image {
            raw,
            path: path.to_owned(),
            len,
            tree,
            file,
        }))
    }

    fn label(&self) -> String {
        match &self.0 {
            Place::Folder { .. } => String::new(),
            Place::Image { tree, .. } => tree.label.clone(),
        }
    }

    /// The file `name` of a folder. (A camera's card has short names: `00000.MTS`.)
    fn path(root: &Path, inner: &str, name: &str) -> PathBuf {
        let p = root.join(name.strip_prefix(inner).unwrap_or(name));
        let short = match name.rsplit_once('.') {
            Some((_, "MPLS")) => "MPL",
            Some((_, "M2TS")) => "MTS",
            Some((_, "CLPI")) => "CPI",
            _ => return p,
        };
        if p.exists() {
            p
        } else {
            p.with_extension(short)
        }
    }

    fn len(&self, name: &str) -> Option<u64> {
        match &self.0 {
            Place::Folder { root, inner } => Volume::path(root, inner, name)
                .metadata()
                .ok()
                .filter(|m| m.is_file())
                .map(|m| m.len()),
            Place::Image { tree, .. } => tree.files.get(name).map(|e| e.iter().map(|e| e.1).sum()),
        }
    }

    fn read_at(&self, name: &str, at: u64, n: usize) -> Option<Vec<u8>> {
        match &self.0 {
            Place::Folder { root, inner } => {
                let p = Volume::path(root, inner, name);
                read_at(&specular_core::open_regular(&p).ok()?, at, n)
            }
            Place::Image {
                tree, file, raw, ..
            } => {
                let mut out = Vec::with_capacity(n);
                for (at, n) in udf::cut(tree.files.get(name)?, at, n as u64) {
                    out.extend(match raw {
                        Some(r) => r.read(file, at, n as usize)?,
                        None => read_at(file, at, n as usize)?,
                    });
                }
                (out.len() == n).then_some(out)
            }
        }
    }

    /// The parts of the image that hold a file, with what is around its sectors.
    fn whole(extents: &[udf::Extent], raw: Option<Raw>) -> Vec<udf::Extent> {
        let size = raw.map_or(2048, |r| r.size);
        extents
            .iter()
            .map(|&(at, n)| (at / 2048 * size, n.div_ceil(2048) * size))
            .collect()
    }

    /// [`Volume::len`] with what is around the sectors.
    fn raw_len(&self, name: &str) -> Option<u64> {
        match &self.0 {
            Place::Image {
                tree, raw: Some(r), ..
            } => {
                let whole = Volume::whole(tree.files.get(name)?, Some(*r));
                Some(whole.iter().map(|e| e.1).sum())
            }
            _ => self.len(name),
        }
    }

    /// The sector of the disc a file starts in, as far as an image tells.
    fn sector(&self, name: &str) -> Option<u64> {
        match &self.0 {
            Place::Folder { .. } => None,
            Place::Image { tree, .. } => tree.files.get(name)?.first().map(|e| e.0 / 2048),
        }
    }

    /// [`Volume::read_at`] with what is around the sectors.
    fn raw_at(&self, name: &str, at: u64, n: usize) -> Option<Vec<u8>> {
        let Place::Image {
            tree,
            file,
            raw: Some(r),
            ..
        } = &self.0
        else {
            return self.read_at(name, at, n);
        };
        let whole = Volume::whole(tree.files.get(name)?, Some(*r));
        let mut out = Vec::with_capacity(n);
        for (at, n) in udf::cut(&whole, at, n as u64) {
            out.extend(read_at(file, at, n as usize)?);
        }
        (out.len() == n).then_some(out)
    }

    fn read(&self, name: &str) -> Option<Vec<u8>> {
        let len = self.len(name).filter(|&n| n > 0 && n <= TABLE)?;
        self.read_at(name, 0, len as usize)
    }

    /// The files whose paths begin and end so (in upper case).
    fn list(&self, start: &str, end: &str) -> Vec<String> {
        match &self.0 {
            Place::Folder { root, inner } => {
                std::fs::read_dir(root.join(start.strip_prefix(inner).unwrap_or(start)))
                    .into_iter()
                    .flatten()
                    .flatten()
                    .map(|e| e.file_name().to_string_lossy().to_uppercase())
                    .map(|n| match n.strip_suffix(".MPL") {
                        Some(stem) => format!("{start}{stem}.MPLS"),
                        None => format!("{start}{n}"),
                    })
                    .filter(|n| n.ends_with(end))
                    .collect()
            }
            Place::Image { tree, .. } => tree
                .files
                .keys()
                .filter(|n| n.starts_with(start) && n.ends_with(end))
                .cloned()
                .collect(),
        }
    }
}

/// What of a disc a path means.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Want {
    /// The folder is `VIDEO_TS` itself.
    Dvd(Option<u32>),
    BluRay(Option<String>),
    Vcd,
    Image,
}

/// The disc a path belongs to, by names alone (and by looking whether the folders are
/// there): the disc's folder, `VIDEO_TS` (by any name), `BDMV`, `MPEGAV`, an `.IFO`, a
/// playlist, an image.
fn belongs(path: &Path) -> Option<(PathBuf, Want)> {
    let upper = |p: Option<&std::ffi::OsStr>| p.map(|n| n.to_string_lossy().to_uppercase());
    let name = upper(path.file_name()).unwrap_or_default();
    let ext = upper(path.extension()).unwrap_or_default();
    let up = |p: &Path| p.parent().map(Path::to_owned);
    if path.is_dir() {
        let dvd = |p: &Path| p.join("VIDEO_TS.IFO").is_file() || p.join("VTS_01_0.IFO").is_file();
        let bluray = |p: &Path| p.join("PLAYLIST").is_dir() && p.join("STREAM").is_dir();
        let vcd = |p: &Path| p.join("AVSEQ01.DAT").is_file() || p.join("AVSEQ01.MPG").is_file();
        return if dvd(path) {
            Some((path.to_owned(), Want::Dvd(None)))
        } else if name == "BDMV" && bluray(path) {
            Some((up(path)?, Want::BluRay(None)))
        } else if bluray(&path.join("BDMV")) {
            Some((path.to_owned(), Want::BluRay(None)))
        } else if dvd(&path.join("VIDEO_TS")) {
            Some((path.join("VIDEO_TS"), Want::Dvd(None)))
        } else if vcd(&path.join("MPEGAV")) || vcd(&path.join("MPEG2")) {
            Some((path.to_owned(), Want::Vcd))
        } else if matches!(&*name, "MPEGAV" | "MPEG2") && vcd(path) {
            Some((up(path)?, Want::Vcd))
        } else {
            // A camera's card.
            let places = ["AVCHD", "PRIVATE/AVCHD"].map(|p| path.join(p));
            let card = places.into_iter().find(|p| bluray(&p.join("BDMV")));
            Some((card?, Want::BluRay(None)))
        };
    }
    let inside = |p: &Path, folder: &str| upper(p.file_name()).as_deref() == Some(folder);
    match &*ext {
        "IFO" | "BUP" => {
            let set = name
                .strip_prefix("VTS_")
                .and_then(|n| n.get(..2)?.parse().ok());
            Some((up(path)?, Want::Dvd(set)))
        }
        "MPLS" | "MPL" => {
            let list = path.parent().filter(|p| inside(p, "PLAYLIST"))?;
            let bdmv = list.parent().filter(|p| inside(p, "BDMV"))?;
            let stem = path.file_stem()?.to_string_lossy().into_owned();
            Some((up(bdmv)?, Want::BluRay(Some(stem))))
        }
        "BDMV" | "BDM" => {
            let bdmv = path.parent().filter(|p| inside(p, "BDMV"))?;
            Some((up(bdmv)?, Want::BluRay(None)))
        }
        "ISO" | "UDF" | "IMG" | "BIN" | "MDF" => Some((path.to_owned(), Want::Image)),
        _ => None,
    }
}

/// Whether [`Disc::open`] is for this path.
pub fn is_disc(path: &Path) -> bool {
    belongs(path).is_some()
}

pub struct Disc {
    volume: Volume,
    pub kind: Kind,
    /// The volume's name, when it is an image.
    pub label: String,
    /// In the disc's order; the same film twice is listed once.
    pub titles: Vec<Title>,
    /// The one to begin with.
    pub main: usize,
}

impl Disc {
    pub fn open(path: &Path) -> Result<Disc, Refusal> {
        let (root, want) = belongs(path).ok_or(Refusal::NoFilm)?;
        let volume = match want {
            Want::Image => Volume::image(&root)?,
            _ => Volume(Place::Folder {
                root,
                inner: match want {
                    Want::Dvd(_) => "VIDEO_TS/",
                    _ => "",
                },
            }),
        };
        let any = |start: &str, end: &str| !volume.list(start, end).is_empty();
        let titles = match want {
            Want::Dvd(set) => dvd::titles(&volume, set),
            Want::BluRay(list) => bluray::titles(&volume, list.as_deref()),
            Want::Image if any("BDMV/PLAYLIST/", ".MPLS") => bluray::titles(&volume, None),
            Want::Image if any("VIDEO_TS/", ".IFO") => dvd::titles(&volume, None),
            Want::Vcd | Want::Image => vcd::titles(&volume),
        }?;
        let mut kept: Vec<Title> = Vec::new();
        for t in titles {
            if !kept.iter().any(|k| k.same(&t)) {
                kept.push(t);
            }
        }
        // Blank stretches between menus, unless there is nothing else.
        if kept.iter().any(|t| t.length_us >= 10_000_000) {
            kept.retain(|t| t.length_us >= 3_000_000);
        }
        kept.truncate(400);
        let main = main_title(&kept);
        Ok(Disc {
            kind: kept.first().map_or(Kind::Dvd, |t| t.kind),
            label: volume.label(),
            volume,
            titles: kept,
            main,
        })
    }

    /// The title at `n` as one file named `path`.
    pub fn source(&self, n: usize, path: &Path) -> Result<Source, Refusal> {
        let t = self.titles.get(n).ok_or(Refusal::NoFilm)?;
        let scrambled = match t.kind {
            Kind::Dvd => dvd::scrambled(&self.volume, t),
            Kind::BluRay => bluray::scrambled(&self.volume, t),
            Kind::Vcd => false,
        };
        if scrambled {
            return Err(Refusal::Protected);
        }
        // The files to map, and each span's parts in them.
        let (files, places) = self.files(t)?;
        let lens = files.iter().map(|f| f.1);
        let (starts, _) = specular_core::joined::places(lens)
            .ok_or_else(|| Refusal::Io(io::ErrorKind::FileTooLarge.into()))?;
        let places: Vec<Vec<Range<u64>>> = places
            .into_iter()
            .map(|span| {
                span.into_iter()
                    .map(|(file, r)| {
                        let at = starts[file] as u64;
                        at + r.start..at + r.end
                    })
                    .collect()
            })
            .collect();
        let head = write(t, &places);
        Source::joined(path, &head, files).map_err(Refusal::Io)
    }

    /// The files a title needs, whole, and where each of its spans is in them.
    #[allow(clippy::type_complexity)]
    fn files(
        &self,
        t: &Title,
    ) -> Result<(Vec<(File, u64)>, Vec<Vec<(usize, Range<u64>)>>), Refusal> {
        match &self.volume.0 {
            Place::Folder { root, inner } => {
                // Only those that are used.
                let mut seat = vec![None; t.files.len()];
                let mut files = Vec::new();
                let mut places = Vec::new();
                for s in &t.spans {
                    let k = match seat[s.file] {
                        Some(k) => k,
                        None => {
                            let p = Volume::path(root, inner, &t.files[s.file]);
                            let f = specular_core::open_regular(&p).map_err(Refusal::Io)?;
                            let len = f.metadata().map_err(Refusal::Io)?.len();
                            files.push((f, len));
                            *seat[s.file].insert(files.len() - 1)
                        }
                    };
                    let len = files[k].1;
                    places.push(vec![(k, s.from.min(len)..s.to.min(len))]);
                }
                Ok((files, places))
            }
            Place::Image {
                path,
                len,
                tree,
                raw,
                ..
            } => {
                let f = specular_core::open_regular(path).map_err(Refusal::Io)?;
                let place = |s: &Span| {
                    let e = tree.files.get(&t.files[s.file]).map_or(&[][..], |e| e);
                    let whole = raw.map(|r| Volume::whole(e, Some(r)));
                    udf::cut(whole.as_deref().unwrap_or(e), s.from, s.to - s.from)
                        .into_iter()
                        .map(|(at, n)| (0, at.min(*len)..(at + n).min(*len)))
                        .collect()
                };
                Ok((vec![(f, *len)], t.spans.iter().map(place).collect()))
            }
        }
    }
}

/// The film: the longest title. When others are about as long and not part of it, they are
/// the episodes of a series, and the first of them begins.
fn main_title(all: &[Title]) -> usize {
    let first = all.iter().filter(|t| t.angle < 2);
    let Some(long) = first
        .clone()
        .max_by_key(|t| (t.length_us, u32::MAX - t.number))
    else {
        return 0;
    };
    let like = |t: &Title| {
        t.angle < 2 && t.length_us > long.length_us / 3 * 2 && !long.covers(t) && !t.covers(long)
    };
    let main = if all.iter().any(like) {
        first.clone().find(|t| like(t) || t.same(long))
    } else {
        Some(long)
    };
    all.iter()
        .position(|t| main.is_some_and(|m| std::ptr::eq(m, t)))
        .unwrap_or(0)
}

/// The sheet in front of a title's files: [`HEAD`], the stretches (pairs of 64 bits, counted
/// from the first file), then lines of text for the rest.
fn write(t: &Title, places: &[Vec<Range<u64>>]) -> Vec<u8> {
    let mut stretches: Vec<Range<u64>> = Vec::new();
    // The first stretch of each span, and how many it has.
    let mut firsts = Vec::new();
    for span in places {
        firsts.push(stretches.len());
        stretches.extend(span.iter().filter(|r| r.start < r.end).cloned());
    }
    firsts.push(stretches.len());
    let mut s = String::new();
    let _ = writeln!(s, "length {}", t.length_us);
    for (what, list) in [("sound", &t.sounds), ("words", &t.words)] {
        for x in list {
            let note = match x.note {
                Note::None => '-',
                Note::Described => 'd',
                Note::Captions => 'c',
                Note::Forced => 'f',
                Note::Commentary => 'm',
            };
            let lang = x.lang.as_deref().unwrap_or("-");
            let _ = writeln!(s, "{what} {} {lang} {note} {}", x.id, u8::from(x.default));
        }
    }
    if !t.palette.is_empty() {
        s.push_str("palette");
        for [r, g, b] in &t.palette {
            let _ = write!(s, " {r:02x}{g:02x}{b:02x}");
        }
        s.push('\n');
    }
    for c in &t.chapters {
        // The stretch that holds the place.
        let mut at = c.at;
        let mut k = firsts[c.span];
        while let Some(r) = stretches.get(k).filter(|r| at >= r.end - r.start) {
            at -= r.end - r.start;
            k += 1;
        }
        if k < stretches.len() {
            let _ = writeln!(s, "chapter {k} {at} {}", c.us);
        }
    }
    for c in &t.clips {
        let (a, b) = (firsts[c.span], firsts[c.span + 1]);
        if a < b {
            let _ = writeln!(s, "clip {a} {b} {} {} {}", c.from, c.to, c.at);
        }
    }
    let mut out = MAGIC.to_vec();
    out.push(match t.kind {
        Kind::Dvd | Kind::Vcd => 1,
        Kind::BluRay => 2,
    });
    out.push(0);
    let size = HEAD + stretches.len() * 16 + s.len();
    out.extend((size as u32).to_le_bytes());
    out.extend((stretches.len() as u32).to_le_bytes());
    for r in &stretches {
        out.extend(r.start.to_le_bytes());
        out.extend(r.end.to_le_bytes());
    }
    out.extend_from_slice(s.as_bytes());
    out
}

/// A clip of a sheet: its stretches, the part of its clock played, and where on the
/// timeline (90 kHz).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Played {
    pub stretches: Vec<Range<usize>>,
    pub from: i64,
    pub to: i64,
    pub at: i64,
}

/// What the sheet in front of a disc's film says.
#[derive(Clone, Debug, Default)]
pub(crate) struct Sheet {
    pub kind: Kind,
    pub length_us: i64,
    /// The parts of the bytes to play, in order.
    pub stretches: Vec<Range<usize>>,
    pub sounds: Vec<Stream>,
    pub words: Vec<Stream>,
    /// As an `.idx` file has them.
    pub palette: String,
    /// (Stretch, byte in it, about when in µs).
    pub chapters: Vec<(usize, usize, i64)>,
    pub clips: Vec<Played>,
}

/// The kind of disc whose sheet `data` starts with; a Video CD's is read like a DVD's.
pub(crate) fn kind(data: &[u8]) -> Option<Kind> {
    match data.strip_prefix(MAGIC)?.first()? {
        1 => Some(Kind::Dvd),
        2 => Some(Kind::BluRay),
        _ => None,
    }
}

/// The sheet's length and how many stretches it lists.
fn head(data: &[u8]) -> Option<(usize, usize)> {
    kind(data)?;
    let n = |at: usize| {
        let b = data.get(at..at + 4)?;
        Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
    };
    let (size, count) = (n(HEAD - 8)?, n(HEAD - 4)?);
    (size <= data.len() && HEAD + count * 16 <= size).then_some((size, count))
}

/// Stretch `k` of the sheet in front of `data`.
fn stretch(data: &[u8], size: usize, k: usize) -> Range<usize> {
    let base = size.next_multiple_of(specular_core::joined::STEP);
    let n = |at: usize| {
        data.get(at..at + 8)
            .and_then(|b| b.try_into().ok())
            .map_or(0, u64::from_le_bytes) as usize
    };
    let at = HEAD + 16 * k;
    let end = (base + n(at + 8)).min(data.len());
    (base + n(at)).min(end)..end
}

/// Where the stretch that holds the byte `at` ends, and where the one after it starts.
pub(crate) fn after(data: &[u8], at: usize) -> Option<(usize, Option<usize>)> {
    let (size, count) = head(data)?;
    let k = (0..count).find(|&k| stretch(data, size, k).contains(&at))?;
    let next = (k + 1 < count).then(|| stretch(data, size, k + 1).start);
    Some((stretch(data, size, k).end, next))
}

/// The sheet in front of `data`, if it is a disc's.
pub(crate) fn sheet(data: &[u8]) -> Option<Sheet> {
    let (size, count) = head(data)?;
    let mut s = Sheet {
        kind: kind(data)?,
        stretches: (0..count).map(|k| stretch(data, size, k)).collect(),
        ..Sheet::default()
    };
    let text = std::str::from_utf8(&data[HEAD + 16 * count..size]).ok()?;
    for line in text.lines() {
        let (what, rest) = line.split_once(' ')?;
        let mut parts = rest.split(' ');
        let mut num = || parts.next()?.parse::<i64>().ok();
        match what {
            "length" => s.length_us = num()?,
            "sound" | "words" => {
                let id = num()? as u64;
                let lang = Some(parts.next()?).filter(|l| *l != "-");
                let x = Stream {
                    id,
                    lang: lang.map(str::to_owned),
                    note: match parts.next()? {
                        "d" => Note::Described,
                        "c" => Note::Captions,
                        "f" => Note::Forced,
                        "m" => Note::Commentary,
                        _ => Note::None,
                    },
                    default: parts.next() == Some("1"),
                };
                match what {
                    "sound" => s.sounds.push(x),
                    _ => s.words.push(x),
                }
            }
            "palette" => s.palette = rest.replace(' ', ", "),
            "chapter" => {
                let (k, at, us) = (num()? as usize, num()? as usize, num()?);
                s.chapters.push((k, at, us));
            }
            "clip" => {
                let (a, b) = (num()? as usize, num()? as usize);
                s.clips.push(Played {
                    stretches: s.stretches.get(a..b)?.to_vec(),
                    from: num()?,
                    to: num()?,
                    at: num()?,
                });
            }
            _ => {}
        }
    }
    (!s.stretches.is_empty()).then_some(s)
}
