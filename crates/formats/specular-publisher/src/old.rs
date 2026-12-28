//! The `Contents` stream of Publisher 97, 98 and 2000.
//!
//! What the records and their fields mean follows libmspub 0.1.6 (Mozilla Public License 2.0,
//! <https://wiki.documentfoundation.org/DLP/Libraries/libmspub>). This file is subject to the
//! terms of that licence, version 2.0; a copy is at <https://mozilla.org/MPL/2.0/>. The lists
//! inside records, the order of the pages, the places of the fields in Publisher 98, the
//! tables, margins and columns, and the fonts of Publisher 97 were read from the test files.
//!
//! A record starts with its type and the size of its header; a list may follow the header:
//! number of entries, room, size of an entry, four more bytes, the entries.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use encoding_rs::{Encoding, WINDOWS_1250, WINDOWS_1251, WINDOWS_1252, WINDOWS_1253, WINDOWS_1254};
use encoding_rs::{WINDOWS_1255, WINDOWS_1256, WINDOWS_1257};

use crate::bytes::{i32, part, u16, u32};
use crate::model::{Doc, Sheet, set_sides};
use crate::pictures::{self, Picture};
use crate::shape::{self, EMU, Props, Shape, Table, color as rgb};
use crate::text::{CharStyle, MAX_RUNS, Para, Run, Story};

const MAX_DEPTH: u32 = 32;
const MAX_SHAPES: usize = 20_000;
/// Entries of lists; several records may be in the same place.
const MAX_ENTRIES: usize = 4_000_000;
/// Bytes of pictures kept at most.
const MAX_PICTURES: usize = 256 << 20;

#[derive(Clone, Copy, PartialEq)]
enum Version {
    V97,
    V98,
    V2000,
}
use Version::{V97, V98, V2000};

struct Chunk<'a> {
    id: u32,
    parent: u32,
    kind: u16,
    data: &'a [u8],
}

struct File<'a> {
    version: Version,
    chunks: Vec<Chunk<'a>>,
    by_id: HashMap<u32, usize>,
    kids: HashMap<u32, Vec<usize>>,
    /// The middle of the page in the coordinates of the file (points).
    middle: f64,
    seen: HashSet<u32>,
    /// Entries of lists still to be read.
    left: Cell<usize>,
    /// Bytes of pictures so far.
    kept: Cell<usize>,
}

impl Chunk<'_> {
    fn u16(&self, at: usize) -> u16 {
        u16(self.data, at).unwrap_or(0)
    }
    fn u32(&self, at: usize) -> u32 {
        u32(self.data, at).unwrap_or(0)
    }
    /// The entries of the list after the header, but no more than are `left` for all lists.
    fn list(&self, left: &Cell<usize>) -> impl Iterator<Item = &[u8]> {
        let at = usize::from(self.u16(2) >> 8);
        let size = usize::from(self.u16(at + 4));
        let n = usize::from(self.u16(at)).min(left.get());
        left.set(left.get() - n);
        let entries = self.data.get(at + 10..).unwrap_or(&[]);
        entries.chunks_exact(size.max(1)).take(n)
    }
}

/// Reads the pages into `doc`; `None` when there is nothing to read.
pub(crate) fn read(d: &[u8], has_quill: bool, doc: &mut Doc) -> Option<()> {
    let at = u32(d, 0x16)? as usize;
    let n = usize::from(u16(d, at)?);
    let mut chunks = Vec::new();
    for i in 0..n {
        let e = part(d, at + 2 + i * 10, 10);
        let (Some(id), Some(parent), Some(start)) = (u16(e, 2), u16(e, 4), u32(e, 6)) else {
            doc.truncated = true;
            break;
        };
        let data = d.get(start as usize..).unwrap_or(&[]);
        doc.truncated |= data.is_empty();
        chunks.push(Chunk {
            id: id.into(),
            parent: parent.into(),
            kind: u16(data, 0).unwrap_or(u16::MAX),
            data,
        });
    }
    // A record ends where the next one starts.
    let mut starts: Vec<usize> = chunks.iter().map(|c| d.len() - c.data.len()).collect();
    starts.push(at);
    starts.sort_unstable();
    for c in &mut chunks {
        let start = d.len() - c.data.len();
        let next = starts.partition_point(|s| *s <= start);
        let end = starts.get(next).map_or(d.len(), |s| *s);
        c.data = part(d, start, end - start);
    }

    let left = Cell::new(MAX_ENTRIES);
    let info = chunks.iter().find(|c| c.kind == 0x15)?;
    let version = match (has_quill, info.data.get(2)?) {
        (false, _) => V97,
        // The sizes in the files of the two at hand are 0xD2 and 0xE8.
        (true, ..0xDD) => V98,
        _ => V2000,
    };
    let points = |at| f64::from(info.u32(at)) / EMU;
    doc.size = (points(0x14), points(0x18));
    let order: Vec<u32> = info
        .list(&left)
        .filter_map(|e| u16(e, 0))
        .map(u32::from)
        .collect();
    // Publisher 97 counts from the corner of its work area.
    let middle = match (version, info.u16(0x12)) {
        (V97, 7) => 120.0 * 72.0,
        (V97, _) => 25.0 * 72.0,
        _ => 0.0,
    };
    let palette = chunks.iter().find(|c| c.kind == 0x47);
    doc.palette = (0..8)
        .filter_map(|i| palette.map(|c| rgb(color(c.u32(0xA0 + i * 4)), 0, &[])))
        .collect();
    doc.always_around = true;

    let mut file = File {
        version,
        by_id: HashMap::new(),
        kids: HashMap::new(),
        chunks,
        middle,
        seen: HashSet::new(),
        left,
        kept: Cell::new(0),
    };
    for (i, c) in file.chunks.iter().enumerate() {
        file.by_id.entry(c.id).or_insert(i);
        file.kids.entry(c.parent).or_default().push(i);
    }
    if version == V97 {
        let fonts = file.fonts();
        stories(d, &fonts, doc);
    }
    file.pages(&order, doc);
    doc.truncated |= file.left.get() == 0;
    doc.place_from_middle();
    Some(())
}

impl File<'_> {
    fn chunk(&self, id: u32) -> Option<&Chunk<'_>> {
        self.chunks.get(*self.by_id.get(&id)?)
    }

    /// The document lists the left and the right master page, the pages, and some pages of its
    /// own at the end: one in Publisher 97, three later.
    fn pages(&mut self, order: &[u32], doc: &mut Doc) {
        let mut order: Vec<u32> = order
            .iter()
            .copied()
            .filter(|id| self.chunk(*id).is_some_and(|c| c.kind == 0x14))
            .collect();
        if order.len() < 3 {
            // The list is damaged: every page that holds something.
            let pages = self.chunks.iter().filter(|c| c.kind == 0x14);
            order = pages.map(|c| c.id).collect();
            // Several records may have the same number, and each look takes its time.
            let mut full = HashMap::new();
            order.retain(|id| {
                *full
                    .entry(*id)
                    .or_insert_with(|| self.children(*id).next().is_some())
            });
            order.splice(0..0, [0, 0]);
            doc.truncated = true;
        } else {
            for _ in 0..if self.version == V97 { 1 } else { 3 } {
                if order.len() > 3
                    && order
                        .last()
                        .is_some_and(|id| self.children(*id).next().is_none())
                {
                    order.pop();
                }
            }
        }
        let mut done = HashSet::new();
        for (i, id) in order.into_iter().enumerate() {
            let mut sheet = Sheet::default();
            // Listed again, a page has nothing left to show.
            let shapes: Vec<usize> = if done.insert(id) {
                self.children(id).collect()
            } else {
                Vec::new()
            };
            for i in shapes {
                sheet.shapes.extend(self.shape(i, doc, 0));
            }
            if i < 2 {
                doc.masters.push(sheet);
                continue;
            }
            // Pages on the left have a master of their own only in two-sided publications.
            let left = i % 2 == 1 && !doc.masters[0].shapes.is_empty();
            sheet.master = Some(usize::from(!left));
            doc.pages.push(sheet);
        }
    }

    /// The objects in a page or group, in their order in its list.
    fn children(&self, id: u32) -> impl Iterator<Item = usize> {
        let listed = self.chunk(id).into_iter().flat_map(|c| {
            let ids = c.list(&self.left).filter_map(|e| u16(e, 0)).map(u32::from);
            ids.filter_map(|id| self.by_id.get(&id).copied())
        });
        let listed: Vec<usize> = listed.filter(|i| self.chunks[*i].parent == id).collect();
        let first = self.kids.get(&id).map_or(&[][..], |k| k).iter().copied();
        let known: HashSet<usize> = listed.iter().copied().collect();
        let rest: Vec<usize> = first.filter(|i| !known.contains(i)).collect();
        let all = listed.into_iter().chain(rest);
        all.filter(|i| self.chunks[*i].kind <= 0x0F)
    }

    fn shape(&mut self, index: usize, doc: &mut Doc, depth: u32) -> Option<Shape> {
        let id = self.chunks[index].id;
        if self.seen.contains(&id) {
            return None;
        }
        if depth > MAX_DEPTH || self.seen.len() >= MAX_SHAPES {
            doc.truncated = true;
            return None;
        }
        self.seen.insert(id);
        let kids: Vec<usize> = if self.chunks[index].kind == 0x0F {
            self.children(id).collect()
        } else {
            Vec::new()
        };
        let kids = kids
            .into_iter()
            .filter_map(|i| self.shape(i, doc, depth + 1))
            .collect();
        let c = &self.chunks[index];
        let place = |at| i32(c.data, at).map(|v| f64::from(v) / EMU - self.middle);
        let [Some(l), Some(t), Some(r), Some(b)] = [6, 10, 14, 18].map(place) else {
            doc.truncated = true;
            return None;
        };
        let mut s = Shape {
            id,
            rect: [l.min(r), t.min(b), (r - l).abs(), (b - t).abs()],
            kids: Arc::new(kids),
            ..Shape::default()
        };
        let mut props = Props::default();
        // Where the fill and the first line are, the other lines, and the text.
        let (fill, first, sides, text) = match self.version {
            V97 => (0x18, 0x22, 0x2D, 0x46),
            V98 => (0x20, 0x2A, 0x35, 0x58),
            V2000 => (0x22, 0x2C, 0x35, 0x58),
        };
        let is_text = c.kind == if self.version == V97 { 0 } else { 8 };
        let mut flips = 0;
        match c.kind {
            0x0F => s.group = true,
            0x02 | 0x03 | 0x05 => s.kind = 1,
            0x04 => {
                s.kind = 20;
                flips = c.u16(if self.version == V97 { 0x39 } else { 0x41 });
            }
            0x06 => {
                s.kind = autoshape(c.u16(0x31) as u8);
                doc.missing.shapes += u32::from(s.kind == 1);
                flips = c.u16(0x33);
            }
            0x07 => s.kind = 3,
            0x0A if self.version != V97 => {
                s.kind = 1;
                s.table = self.table(c).map(Arc::new);
                s.text = Some(c.u16(0x66).into());
                doc.missing.cell_formats += self.cell_formats(c);
            }
            _ if is_text => {
                s.kind = 202;
                s.text = Some(c.u16(text).into());
                // Twentieths of a point.
                let twips = |at| u32::from(c.u16(at)) * 635;
                let margins = if self.version == V97 { 0x3E } else { 0x46 };
                for i in 0..4 {
                    props.set(129 + i, twips(margins + usize::from(i) * 2));
                }
                if self.version != V97 {
                    props.set(140, u32::from(c.u16(0x56)).clamp(1, 63));
                    props.set(141, twips(0x4E) * 2);
                }
            }
            _ => {
                doc.missing.objects += 1;
                return None;
            }
        }
        s.flip_v = flips & 1 != 0;
        s.flip_h = flips & 0x12 != 0;
        // Tenths of a degree, the other way round; that of a group is already in its objects.
        if !s.group && s.kind != 20 {
            s.rotation = (360.0 - f64::from(c.u16(4)) / 10.0).rem_euclid(360.0);
        }
        if matches!(c.kind, 2 | 3) {
            s.picture = self.picture(id, (s.rect[2], s.rect[3]), &mut doc.pictures);
            doc.missing.pictures += u32::from(s.picture.is_none());
        }
        // 0 is none and 2 plain colour. New frames of Publisher 97 have 1, a black first and a white
        // second colour, so it is taken for the second one alone; others are not known.
        let filled = c.u16(fill + 8) as u8;
        let ink = fill + if filled == 1 { 4 } else { 0 };
        props.set(385, color(c.u32(ink)));
        props.set(387, color(c.u32(fill + 4)));
        props.set_flag(447, 4, filled != 0 && !s.group);
        doc.missing.fills += u32::from(filled > 2 && !s.group);
        let line = |at: usize| (width(c.u16(at) as u8), color(c.u32(at + 1)));
        if s.group {
            props.set_flag(511, 3, false);
        } else if s.kind == 1 || s.kind == 202 {
            let next = |i: usize| line(sides + i * 6);
            props.set_flag(511, 3, true);
            s.sides = true;
            set_sides(&mut props, [line(first), next(0), next(1), next(2)]);
        } else {
            let (width, color) = line(first);
            props.set(448, color);
            props.set(459, (width * EMU) as u32);
            props.set_flag(511, 3, width > 0.0);
        }
        s.properties = Arc::new(props);
        Some(s)
    }

    /// The picture kept in a record of its own under the shape.
    fn picture(&self, id: u32, size: (f64, f64), all: &mut Vec<Picture>) -> Option<usize> {
        let mut kids = self.kids.get(&id)?.iter().map(|i| &self.chunks[*i]);
        let c = kids.find(|c| c.kind == 0x21)?;
        let raw = part(c.data, 8, c.u32(4) as usize).to_vec();
        self.kept.set(self.kept.get() + c.data.len());
        if self.kept.get() > MAX_PICTURES {
            return None;
        }
        let picture = Picture::new(pictures::placeable(raw, size.0, size.1));
        all.push(picture.or_else(|| pictures::bitmap(c.data.get(8..)?))?);
        Some(all.len() - 1)
    }

    fn table(&self, c: &Chunk<'_>) -> Option<Table> {
        let kids = self.kids.get(&c.id)?.iter().map(|i| &self.chunks[*i]);
        let cells: Vec<shape::Cell> = kids
            .filter(|c| c.kind == 0x4F)
            .flat_map(|c| c.list(&self.left))
            .filter_map(|e| {
                let at = |i: usize| e.get(i).map(|v| u32::from(*v));
                Some(shape::Cell {
                    rows: (at(2)?, at(3)?),
                    cols: (at(4)?, at(5)?),
                    margins: [2.85; 4],
                })
            })
            .collect();
        let cols = cells.iter().map(|c| c.cols.1 as usize + 1).max()?;
        let mut sizes = c
            .list(&self.left)
            .map(|e| f64::from(u32(e, 4).unwrap_or(0)) / EMU);
        Some(Table {
            cols: sizes.by_ref().take(cols).collect(),
            rows: sizes.collect(),
            cells,
        })
    }

    /// Cells with something besides margins in the record of their looks, which is not known.
    fn cell_formats(&self, c: &Chunk<'_>) -> u32 {
        let kids = self.kids.get(&c.id).map_or(&[][..], |k| k);
        let looks = kids
            .iter()
            .map(|i| &self.chunks[*i])
            .filter(|c| c.kind == 0x4E);
        let plain = |e: &&[u8]| {
            part(e, 1, 10)
                .iter()
                .chain(part(e, 19, 26))
                .all(|v| *v == 0)
        };
        looks
            .map(|c| c.list(&self.left).filter(|e| !plain(e)).count() as u32)
            .sum()
    }

    /// The fonts of Publisher 97: two bytes and a name for each, after a list of places.
    fn fonts(&self) -> Vec<Vec<u8>> {
        let Some(c) = self.chunks.iter().find(|c| c.kind == 0x1E) else {
            return Vec::new();
        };
        (0..usize::from(c.u16(4)))
            .map(|i| {
                let at = 0x0E + usize::from(c.u16(0x0E + i * 2));
                let name = part(c.data, at + 2, 64);
                name.iter().copied().take_while(|b| *b != 0).collect()
            })
            .collect()
    }
}

/// The width of a line in points.
fn width(v: u8) -> f64 {
    let v = f64::from(v);
    let quarters = match v {
        ..=128.0 => v * 4.0,
        129.0 => 0.0,
        _ => ((v - 129.0) / 3.0).floor() * 4.0 + (v - 129.0) % 3.0 + 1.0,
    };
    quarters / 4.0
}

/// The shape types of the drawing records that are the same; 1 for those that have none.
fn autoshape(v: u8) -> u16 {
    match v {
        0x01 => 6,
        0x03 => 68,
        0x04 => 12,
        0x05 => 74,
        0x06 => 5,
        0x07 => 7,
        0x09 => 70,
        0x0A => 59,
        0x0B => 64,
        0x0C => 4,
        0x0D => 8,
        0x0E => 55,
        0x0F => 91,
        0x10 => 92,
        0x12 => 56,
        0x13 => 15,
        0x15 => 101,
        0x16 => 71,
        0x18 => 9,
        0x1C => 72,
        0x1D => 95,
        0x1E => 10,
        0x1F => 11,
        0x20 => 16,
        0x22 => 73,
        _ => 1,
    }
}

/// A colour as the drawing records of later versions write it.
pub(crate) fn color(v: u32) -> u32 {
    #[rustfmt::skip]
    const FIXED: [u32; 56] = [
        0x000000, 0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF, 0xFFFF00, 0x00FFFF, 0xFF00FF,
        0x808080, 0xC0C0C0, 0x800000, 0x008000, 0x000080, 0x808000, 0x008080, 0x800080,
        0xFF9933, 0x330033, 0x000099, 0x009900, 0x999900, 0xCC6600, 0x990000, 0xCC99CC,
        0x6666FF, 0x66FF66, 0xFFFF99, 0xFFCC99, 0xFF6666, 0xFF9900, 0x0066FF, 0xFFCC00,
        0x990033, 0x663300, 0x424242, 0xFF9966, 0x993300, 0xFF6600, 0x333300, 0x99CC00,
        0xFFFF99, 0x003300, 0x339966, 0xCCFFCC, 0x003366, 0x33CCCC, 0xCCFFFF, 0x3366FF,
        0x00CCFF, 0x99CCFF, 0x333399, 0x666699, 0x993366, 0xCC99FF, 0x333333, 0x969696,
    ];
    match v >> 24 {
        0xC0 | 0xE0 => 0x0800_0000 | v & 0xFF,
        0x90 | 0x20 => v & 0xFF_FFFF,
        0x80 | 0x00 => {
            let c = FIXED.get((v & 0xFF) as usize).copied().unwrap_or(0);
            c.swap_bytes() >> 8
        }
        _ => 0,
    }
}

/// The code page the letters of a font are in, and its name without the mark that tells.
fn script(name: &[u8], text: &[u8]) -> (&'static Encoding, String) {
    const MARKS: [(&[u8], &Encoding); 7] = [
        (b" Cyr", WINDOWS_1251),
        (b" CE", WINDOWS_1250),
        (b" Greek", WINDOWS_1253),
        (b" Tur", WINDOWS_1254),
        (b" Baltic", WINDOWS_1257),
        (b" (Hebrew)", WINDOWS_1255),
        (b" (Arabic)", WINDOWS_1256),
    ];
    for (mark, encoding) in MARKS {
        if let Some(name) = name.strip_suffix(mark) {
            return (
                encoding,
                encoding.decode_without_bom_handling(name).0.into(),
            );
        }
    }
    // Words of nothing but accented letters are Russian rather than anything Western.
    let letters = text.iter().filter(|b| b.is_ascii_alphabetic()).count();
    let high = text.iter().filter(|b| **b >= 0xC0).count();
    let encoding = if high > 3 && high > letters * 2 {
        WINDOWS_1251
    } else {
        WINDOWS_1252
    };
    (
        encoding,
        WINDOWS_1252.decode_without_bom_handling(name).0.into(),
    )
}

/// The formats of the text in pages of 512 bytes: where each stretch ends, and its record.
fn formats(d: &[u8], pages: std::ops::Range<u16>) -> Vec<(usize, &[u8])> {
    let mut out = Vec::new();
    for page in pages {
        let d = part(d, usize::from(page) * 512, 512);
        let n = usize::from(d.get(511).copied().unwrap_or(0));
        for i in 0..n {
            let (Some(end), Some(at)) = (u32(d, i * 4 + 4), d.get(n * 4 + 4 + i)) else {
                break;
            };
            let at = usize::from(*at) * 2;
            let len = if at == 0 {
                0
            } else {
                d.get(at).copied().unwrap_or(0)
            };
            out.push((end as usize, part(d, at + 1, len.into())));
        }
    }
    out.sort_by_key(|s| s.0);
    out
}

/// The text of Publisher 97, which is in the same stream as the pages. The story of a frame is
/// found by counting.
fn stories(d: &[u8], fonts: &[Vec<u8>], doc: &mut Doc) {
    let Some(head) = u32(d, 0x12).and_then(|at| d.get((at as usize).checked_add(14)?..)) else {
        doc.truncated = true;
        return;
    };
    let at = |i| u32(head, i).unwrap_or(0) as usize;
    let page = |i| u16(head, i).unwrap_or(0);
    let start = at(0);
    let text = part(d, start, at(4).saturating_sub(start));
    doc.truncated |= at(4) > d.len();
    let letters = formats(d, page(8)..page(10));
    // A plain paragraph has two bytes; what is in longer ones is not known.
    doc.missing.paragraphs += formats(d, page(10)..page(12))
        .iter()
        .filter(|p| p.1.len() > 2)
        .count() as u32;
    let (mut at, mut count) = (start, 0);
    for (i, story) in text.split_inclusive(|b| *b == 0x0C).enumerate() {
        let mut paras = Vec::new();
        for para in story.split_inclusive(|b| *b == b'\n') {
            if count > MAX_RUNS {
                doc.truncated = true;
                break;
            }
            let mut runs = Vec::new();
            let mut from = 0;
            while from < para.len() {
                let span = letters.partition_point(|s| s.0 <= at + from);
                let (end, format) = letters.get(span).map_or((usize::MAX, &[][..]), |s| *s);
                let to = (end - at).min(para.len());
                let bytes: Vec<u8> = para[from..to]
                    .iter()
                    .copied()
                    .filter(|b| !matches!(b, b'\r' | b'\n' | 0x0C))
                    .collect();
                from = to;
                let byte = |i: usize| format.get(i).copied().unwrap_or(0);
                let font = fonts.get(usize::from(byte(2)));
                let (encoding, font) = script(font.map_or(b"", |f| f), &bytes);
                if bytes.is_empty() && !runs.is_empty() {
                    continue;
                }
                let delta = i16::from_le_bytes([byte(4), byte(5)]);
                runs.push(Run {
                    text: encoding.decode_without_bom_handling(&bytes).0.into(),
                    style: CharStyle {
                        font,
                        size: (10.0 + f64::from(delta) / 2.0).clamp(1.0, 1000.0),
                        color: color(u32(format, 0x0C).unwrap_or(0)),
                        bold: byte(0) & 1 != 0,
                        italic: byte(0) & 2 != 0,
                        underline: byte(8) & 1,
                        ..CharStyle::default()
                    },
                    link: None,
                });
            }
            at += para.len();
            count += runs.len();
            // The mark that ends a story is not a paragraph.
            if para != b"\x0C" || paras.is_empty() {
                paras.push(Para {
                    runs,
                    ..Para::default()
                });
            }
        }
        let story = Story {
            paras,
            ..Story::default()
        };
        doc.stories.insert(i as u32, story);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_widths_and_colors() {
        assert_eq!(
            [0, 1, 4, 0x81, 0x82, 0x84].map(width),
            [0.0, 1.0, 4.0, 0.0, 0.5, 1.25]
        );
        assert_eq!(color(0xC000_0003), 0x0800_0003);
        assert_eq!(color(0x8000_0002), 0x0000_00FF);
        assert_eq!(color(0x9012_3456), 0x0012_3456);
    }

    #[test]
    fn code_pages_of_fonts() {
        let (encoding, name) = script(b"Times New Roman Cyr", b"");
        assert_eq!((encoding, &name[..]), (WINDOWS_1251, "Times New Roman"));
        let text = b"\xD0\xF3\xF1\xF1\xEA\xE8\xE9";
        assert_eq!(script(b"Arial", text).0, WINDOWS_1251);
        assert_eq!(script(b"Arial", b"caf\xE9").0, WINDOWS_1252);
    }

    #[test]
    fn text_of_publisher_97() {
        // The text at 0x200, one page of letter formats at 0x400, one of paragraphs at 0x600.
        let mut d = vec![0u8; 0x800];
        let text = b"One \xE9\x0Btwo\r\nThree\r\n\x0CNext\r\n\x0C";
        d[0x12] = 0x20;
        d[0x200..0x200 + text.len()].copy_from_slice(text);
        let end = 0x200 + text.len() as u32;
        d[0x2E..0x32].copy_from_slice(&0x200u32.to_le_bytes());
        d[0x32..0x36].copy_from_slice(&end.to_le_bytes());
        d[0x36..0x3E].copy_from_slice(&[2, 0, 3, 0, 4, 0, 4, 0]);
        for (i, v) in [0x200u32, 0x204, end].iter().enumerate() {
            d[0x400 + i * 4..0x404 + i * 4].copy_from_slice(&v.to_le_bytes());
        }
        d[0x40C] = 0x80;
        d[0x500..0x507].copy_from_slice(&[6, 1, 0, 0, 0, 4, 0]);
        d[0x5FF] = 2;
        let mut doc = Doc::default();
        stories(&d, &[b"Arial".to_vec()], &mut doc);
        let got = &doc.stories;
        assert_eq!((got.len(), doc.missing.paragraphs), (2, 0));
        let one = &got[&0].paras;
        assert_eq!(one.len(), 2);
        assert_eq!(one[0].runs[0].text, "One ");
        assert!(one[0].runs[0].style.bold && !one[0].runs[1].style.bold);
        assert_eq!(one[0].runs[0].style.size, 12.0);
        assert_eq!(one[0].runs[1].text, "\u{e9}\u{b}two");
        assert_eq!(got[&1].paras[0].runs[0].text, "Next");
        for n in (0..d.len()).step_by(7) {
            stories(&d[..n], &[], &mut Doc::default());
        }
    }

    /// A Publisher 98 file with a master, two pages, a turned star and a group with a frame.
    fn sample() -> Vec<u8> {
        let chunk = |kind: u8, head: usize, more: &[(usize, &[u8])], items: &[Vec<u8>]| {
            let mut o = vec![0; head];
            (o[0], o[2], o[3]) = (kind, 0xD2, head as u8);
            for (at, v) in more {
                o[*at..at + v.len()].copy_from_slice(v);
            }
            let size = items.first().map_or(2, Vec::len) as u8;
            o.extend([
                items.len() as u8,
                0,
                items.len() as u8,
                0,
                size,
                0,
                0,
                0,
                0,
                0,
            ]);
            o.extend(items.concat());
            o
        };
        let ids = |v: &[u8]| -> Vec<Vec<u8>> { v.iter().map(|v| vec![*v, 0]).collect() };
        let place = |v: [i32; 4]| v.map(|v| (v * 12700).to_le_bytes()).concat();
        let size = [100i32, 200].map(|v| (v * 12700).to_le_bytes()).concat();
        let chunks = [
            (
                1,
                0,
                chunk(0x15, 0xB2, &[(0x14, &size)], &ids(&[2, 3, 4, 5, 6, 7, 8])),
            ),
            (2, 1, chunk(0x14, 0x1E, &[], &[])),
            (3, 1, chunk(0x14, 0x1E, &[], &[])),
            (4, 1, chunk(0x14, 0x1E, &[], &ids(&[10, 9]))),
            (5, 1, chunk(0x14, 0x1E, &[], &[])),
            (6, 1, chunk(0x14, 0x1E, &[], &[])),
            (7, 1, chunk(0x14, 0x1E, &[], &[])),
            (8, 1, chunk(0x14, 0x1E, &[], &[])),
            (
                9,
                4,
                chunk(
                    6,
                    0x3D,
                    &[
                        (4, &900u16.to_le_bytes()),
                        (6, &place([-10, -10, 10, 10])),
                        (0x20, &[3, 0, 0, 0xC0, 1, 0, 0, 0, 2]),
                        (0x2A, &[1, 2, 0, 0, 0x80]),
                        (0x31, &[4]),
                    ],
                    &[],
                ),
            ),
            (
                10,
                4,
                chunk(0x0F, 0x30, &[(6, &place([0, 0, 50, 50]))], &ids(&[11])),
            ),
            (
                11,
                10,
                chunk(
                    8,
                    0x76,
                    &[
                        (6, &place([0, 0, 50, 25])),
                        (0x46, &[40, 0]),
                        (0x58, &[7, 0]),
                    ],
                    &[],
                ),
            ),
        ];
        let mut d = vec![0xE8, 0xAC, 0x22, 0];
        d.resize(0x20, 0);
        let mut directory = vec![chunks.len() as u8, 0];
        for (id, parent, data) in chunks {
            directory.extend([0, 0, id, 0, parent, 0]);
            directory.extend((d.len() as u32).to_le_bytes());
            d.extend(data);
        }
        let at = (d.len() as u32).to_le_bytes();
        d[0x16..0x1A].copy_from_slice(&at);
        d.extend(directory);
        d
    }

    #[test]
    fn pages_of_publisher_98() {
        let mut doc = Doc::default();
        read(&sample(), true, &mut doc).unwrap();
        assert!(!doc.truncated);
        assert_eq!(doc.size, (100.0, 200.0));
        // The three empty ones at the end are the program's own.
        assert_eq!((doc.masters.len(), doc.pages.len()), (2, 2));
        let [group, star] = &doc.pages[0].shapes[..] else {
            panic!("{:?}", doc.pages[0].shapes);
        };
        assert_eq!((star.kind, star.rotation), (12, 270.0));
        assert_eq!(star.rect, [40.0, 90.0, 20.0, 20.0]);
        let p = &star.properties;
        assert_eq!(
            (p.get(385), p.flag(447, 4)),
            (Some(0x0800_0003), Some(true))
        );
        assert_eq!((p.points(459), p.get(448)), (Some(1.0), Some(0xFF)));
        let frame = &group.kids[0];
        assert_eq!((group.group, frame.text), (true, Some(7)));
        assert_eq!(frame.properties.points(129), Some(2.0));
    }

    #[test]
    fn pages_listed_again_and_objects_cut_short() {
        let mut d = sample();
        let ids = [2, 0, 3, 0, 4, 0, 5, 0];
        let at = d.windows(8).position(|w| w == ids).unwrap();
        d[at + 6] = 4;
        let mut doc = Doc::default();
        read(&d, true, &mut doc).unwrap();
        let shapes: Vec<usize> = doc.pages.iter().map(|p| p.shapes.len()).collect();
        assert_eq!((&shapes[..], doc.truncated), (&[2, 0][..], false));
        // The star's record starts so late that its place is not all there.
        let mut d = sample();
        let table = u32(&d, 0x16).unwrap() as usize;
        let entry = |i: usize| table + 2 + i * 10;
        let next = u32(&d, entry(9) + 6).unwrap();
        d[entry(8) + 6..][..4].copy_from_slice(&(next - 12).to_le_bytes());
        let mut doc = Doc::default();
        read(&d, true, &mut doc).unwrap();
        assert_eq!((doc.pages[0].shapes.len(), doc.truncated), (1, true));
    }

    #[test]
    fn damaged_pages() {
        let d = sample();
        for n in 0..d.len() {
            read(&d[..n], true, &mut Doc::default());
            read(&d[..n], false, &mut Doc::default());
            let mut e = d.clone();
            e[n] ^= 0xFF;
            read(&e, true, &mut Doc::default());
        }
    }
}
