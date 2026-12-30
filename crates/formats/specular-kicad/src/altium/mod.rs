//! Altium Designer: boards (`.PcbDoc`), schematics (`.SchDoc`) and the libraries of both
//! (`.PcbLib`, `.SchLib`), written from what KiCad's importer and the python-altium notes say
//! about the files.
//!
//! All four are compound files. A schematic is one stream of records, each a list of
//! `|KEY=VALUE`; a board keeps a storage per kind of object, most of them in binary records.

mod board;
pub(crate) mod paint;
mod sheet;
#[cfg(test)]
mod tests;

use std::borrow::Cow;
use std::collections::HashMap;

use specular_cfb::{Cfb, Kind};
use specular_vector::VectorScene;

use crate::{Error, Limits};

/// What an Altium file is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Board,
    Footprints,
    Schematic,
    Symbols,
}

impl What {
    pub fn is_schematic(self) -> bool {
        matches!(self, What::Schematic | What::Symbols)
    }
}

/// The streams of a file by their paths; the tests bring their own.
type Streams<'a> = dyn Fn(&str) -> Option<Cow<'a, [u8]>> + 'a;

const SHEET: &[u8] = b"Protel for Windows - Schematic Capture ";
const SYMBOLS: &[u8] = b"Protel for Windows - Schematic Library ";

fn holds(d: &[u8], what: &[u8]) -> bool {
    d.windows(what.len()).any(|w| w == what)
}

fn kind_of(file: &Cfb<'_>) -> Option<What> {
    if file.exists("Board6/Data") {
        return Some(What::Board);
    }
    if file.exists("Library/Data") && file.exists("FileHeader") {
        return Some(What::Footprints);
    }
    let head = file.read("FileHeader").ok()?;
    let head = &head[..head.len().min(400)];
    match () {
        () if holds(head, SHEET) => Some(What::Schematic),
        () if holds(head, SYMBOLS) => Some(What::Symbols),
        () => None,
    }
}

/// Which of Altium's files `data` is, if any.
pub fn what(data: &[u8]) -> Option<What> {
    if is_text(data) {
        return Some(What::Schematic);
    }
    if !specular_cfb::sniff(data) {
        return None;
    }
    kind_of(&Cfb::open(data).ok()?)
}

/// A schematic saved as text.
fn is_text(data: &[u8]) -> bool {
    data.starts_with(b"|HEADER=Protel for Windows - Schematic Capture ")
}

/// Reads any of them; a picture beside the file comes from `beside`.
pub fn scene(data: &[u8], limits: &Limits) -> Result<VectorScene, Error> {
    if is_text(data) {
        let rows: Vec<Props> = data
            .split(|b| *b == b'\n')
            .filter(|l| l.len() > 2)
            .map(Props::parse)
            .collect();
        return sheet::schematic(rows, Vec::new(), &[], *limits);
    }
    let file = Cfb::open(data).map_err(|e| Error::Malformed(e.to_string()))?;
    let get = |path: &str| file.read(path).ok();
    match kind_of(&file) {
        None => Err(Error::NotThisFormat),
        Some(What::Board) => board::board(&get, *limits),
        Some(What::Footprints) => board::footprints(&get, &storages(&file), *limits),
        Some(What::Schematic) => {
            let main = get("FileHeader").ok_or(Error::NotThisFormat)?;
            let more = get("Additional").unwrap_or_default();
            let pictures = get("Storage").unwrap_or_default();
            sheet::schematic(records(&main), records(&more), &pictures, *limits)
        }
        Some(What::Symbols) => {
            let head = get("FileHeader").ok_or(Error::NotThisFormat)?;
            let head = records(&head).into_iter().next().unwrap_or_default();
            let all: Vec<Vec<Props>> = storages(&file)
                .iter()
                .filter_map(|s| Some(records(&get(&format!("{s}/Data"))?)))
                .collect();
            let pictures = get("Storage").unwrap_or_default();
            sheet::symbols(&head, all, &pictures, *limits)
        }
    }
}

/// The storages at the top that have a `Data` stream: a library's things, by name.
fn storages(file: &Cfb<'_>) -> Vec<String> {
    let mut all: Vec<String> = file
        .list()
        .filter(|(_, e)| e.kind == Kind::Stream)
        .filter_map(|(path, _)| path.trim_start_matches('/').strip_suffix("/Data"))
        .filter(|s| !s.contains('/') && !matches!(*s, "Library" | "FileVersionInfo"))
        .map(str::to_owned)
        .collect();
    all.sort_by_key(|s| s.to_lowercase());
    all
}

/// The records of a stream: a length in three bytes, what kind it is, and that many bytes.
/// Kind 0 is a list of properties, 1 a packed one (of pins).
fn records(d: &[u8]) -> Vec<Props> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some((kind, body)) = framed(d, &mut at) {
        out.push(match kind {
            0 => Props::parse(body),
            _ => packed_pin(body).unwrap_or_default(),
        });
    }
    out
}

fn framed<'a>(d: &'a [u8], at: &mut usize) -> Option<(u8, &'a [u8])> {
    let head = d.get(*at..*at + 4)?;
    let long = u32::from_le_bytes([head[0], head[1], head[2], 0]) as usize;
    let from = *at + 4;
    let to = (from + long).min(d.len());
    *at = to;
    Some((head[3], &d[from..to]))
}

/// A pin of a symbol library: the same facts as of one in a schematic, without their names.
fn packed_pin(b: &[u8]) -> Option<Props> {
    let mut c = Cursor { d: b, at: 0 };
    if c.i32()? != 2 {
        return None;
    }
    let mut p = Props::default();
    let mut set = |k: &str, v: String| {
        p.0.insert(k.to_owned(), v);
    };
    set("RECORD", "2".into());
    c.u8()?;
    set("OWNERPARTID", c.i16()?.to_string());
    set("OWNERPARTDISPLAYMODE", c.u8()?.to_string());
    set("SYMBOL_INNEREDGE", c.u8()?.to_string());
    set("SYMBOL_OUTEREDGE", c.u8()?.to_string());
    set("SYMBOL_INNER", c.u8()?.to_string());
    set("SYMBOL_OUTER", c.u8()?.to_string());
    c.short()?;
    c.u8()?;
    set("ELECTRICAL", c.u8()?.to_string());
    set("PINCONGLOMERATE", c.u8()?.to_string());
    set("PINLENGTH", c.i16()?.to_string());
    set("LOCATION.X", c.i16()?.to_string());
    set("LOCATION.Y", c.i16()?.to_string());
    set("COLOR", c.i32()?.to_string());
    set("NAME", c.short()?);
    set("DESIGNATOR", c.short().unwrap_or_default());
    Some(p)
}

/// Little-endian values one after the other.
struct Cursor<'a> {
    d: &'a [u8],
    at: usize,
}

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let b = self.d.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(b)
    }

    fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }

    fn i16(&mut self) -> Option<i16> {
        Some(i16::from_le_bytes(self.take(2)?.try_into().ok()?))
    }

    fn i32(&mut self) -> Option<i32> {
        Some(i32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    /// A byte that says how long, then the text.
    fn short(&mut self) -> Option<String> {
        let n = self.u8()?;
        Some(words(self.take(usize::from(n))?))
    }
}

/// Text in no stated code page. UTF-8 where it is that; a Chinese system's where every
/// letter outside ASCII comes in pairs, as such text does and Western text hardly ever does.
fn words(b: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(b) {
        return s.to_owned();
    }
    let paired = b
        .chunk_by(|a, b| (*a >= 0x80) == (*b >= 0x80))
        .filter(|run| run[0] >= 0x80)
        .all(|run| run.len() % 2 == 0 && run.iter().all(|c| *c >= 0xa1));
    let from = match paired {
        true => encoding_rs::GBK,
        false => encoding_rs::WINDOWS_1252,
    };
    from.decode_without_bom_handling(b).0.into_owned()
}

/// `|KEY=VALUE|KEY=VALUE…`, the names in capitals.
#[derive(Clone, Debug, Default)]
struct Props(HashMap<String, String>);

impl Props {
    fn parse(b: &[u8]) -> Props {
        let mut out = HashMap::new();
        let mut wide = Vec::new();
        for part in b.split(|c| *c == b'|') {
            let Some(eq) = part.iter().position(|c| *c == b'=') else {
                continue;
            };
            let key = words(&part[..eq]).trim().to_uppercase();
            let end = |c: &u8| matches!(c, 0 | b'\r' | b'\n');
            let mut value = &part[eq + 1..];
            while value.last().is_some_and(end) {
                value = &value[..value.len() - 1];
            }
            match key.strip_prefix("%UTF8%") {
                Some(k) => wide.push((k.to_owned(), String::from_utf8_lossy(value).into_owned())),
                None => {
                    out.entry(key).or_insert_with(|| words(value));
                }
            }
        }
        // The same again without loss.
        out.extend(wide);
        Props(out)
    }

    fn get(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(String::as_str)
    }

    fn text(&self, key: &str) -> &str {
        self.get(key).unwrap_or_default()
    }

    fn num(&self, key: &str) -> Option<f64> {
        let v: f64 = self.get(key)?.trim().parse().ok()?;
        v.is_finite().then_some(v)
    }

    fn int(&self, key: &str) -> i64 {
        self.num(key).unwrap_or(0.0) as i64
    }

    fn yes(&self, key: &str) -> bool {
        matches!(self.get(key), Some("T" | "TRUE" | "True" | "true"))
    }

    /// A number with its fraction in a value of its own, in hundred-thousandths.
    fn whole(&self, key: &str) -> f64 {
        let part = self.num(&format!("{key}_FRAC")).unwrap_or(0.0);
        self.num(key).unwrap_or(0.0) + part / 100_000.0
    }

    /// A length on a board (`12.5mil`), in millimetres.
    fn length(&self, key: &str) -> Option<f64> {
        let s = self.get(key)?.trim();
        let (number, unit) = match s.strip_suffix("mil") {
            Some(n) => (n, 0.0254),
            None => (s.strip_suffix("mm").unwrap_or(s), 1.0),
        };
        let v: f64 = number.trim().parse().ok()?;
        v.is_finite().then_some(v * unit)
    }
}
