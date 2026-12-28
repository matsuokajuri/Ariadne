//! The `Contents` stream of Publisher 2002 and later: pages, tables, colours, fonts.
//!
//! The directory of chunks and the numbers of most properties follow libmspub 0.1.6 (Mozilla
//! Public License 2.0, <https://wiki.documentfoundation.org/DLP/Libraries/libmspub>). This file
//! is subject to the terms of that licence, version 2.0; a copy is at
//! <https://mozilla.org/MPL/2.0/>. Which pages are masters and which are the program's own, text
//! running around objects, and the margins of table cells were read from the test files.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::blocks::{Block, record};
use crate::bytes::u32;
use crate::escher;
use crate::model::{Doc, Sheet};
use crate::shape::{self, EMU, Shape, Table};

const DOCUMENT: u32 = 0x44;
const PAGE: u32 = 0x43;
const PALETTE: u32 = 0x5C;
const FONTS: u32 = 0x6C;
const TABLE: u32 = 0x10;
const CELLS: u32 = 0x63;

struct Chunk {
    kind: u32,
    at: usize,
    parent: u32,
}

struct File<'a> {
    data: &'a [u8],
    chunks: HashMap<u32, Chunk>,
    /// Bytes of records still to be read; several numbers may lead to the same large one.
    left: Cell<usize>,
    /// Cells, rows and columns of tables that may still be kept.
    room: Cell<usize>,
}

const MAX_READ: usize = 256 << 20;
/// A cell takes two bytes in the file and many more here. Publisher's largest table has 16384.
const MAX_CELLS: usize = 2 << 20;
/// Objects that the text of one frame runs around.
const MAX_AROUND: usize = 100;

impl<'a> File<'a> {
    fn record(&self, id: u32) -> impl Iterator<Item = Block<'a>> + use<'a> {
        let mut at = self.chunks.get(&id).map_or(usize::MAX, |c| c.at);
        let len = u32(self.data, at).unwrap_or(0) as usize;
        match self.left.get().checked_sub(len.min(self.data.len())) {
            Some(left) => self.left.set(left),
            None => {
                self.left.set(0);
                at = usize::MAX;
            }
        }
        record(self.data, at)
    }
    /// As many as there is still room for.
    fn kept<T>(&self, all: impl Iterator<Item = T>) -> Vec<T> {
        let kept: Vec<T> = all.take(self.room.get()).collect();
        self.room.set(self.room.get() - kept.len());
        kept
    }
    fn of_kind(&self, kind: u32) -> Option<u32> {
        let found = self.chunks.iter().filter(|c| c.1.kind == kind);
        found.map(|c| *c.0).min()
    }
    fn page_of(&self, mut id: u32) -> Option<u32> {
        // As deep as groups may be.
        for _ in 0..40 {
            let chunk = self.chunks.get(&id)?;
            if chunk.kind == PAGE {
                return Some(id);
            }
            id = chunk.parent;
        }
        None
    }
}

/// The entries of a list, gaps left out.
fn entries<'a>(b: Block<'a>) -> impl Iterator<Item = Block<'a>> {
    b.inner().filter(|b| !b.is_gap())
}

fn directory(d: &[u8]) -> Option<File<'_>> {
    let at = u32(d, 0x1A)? as usize;
    let list = record(d, at).find(|b| b.int() != 0 && b.inner().next().is_some())?;
    let mut chunks = HashMap::new();
    for (id, entry) in list.inner().enumerate() {
        let value = |n| entry.get(n).map(|b| b.int());
        if let (Some(kind), Some(at)) = (value(2), value(4)) {
            let chunk = Chunk {
                kind,
                at: at as usize,
                parent: value(5).unwrap_or(0),
            };
            chunks.insert(id as u32, chunk);
        }
    }
    Some(File {
        data: d,
        chunks,
        left: Cell::new(MAX_READ),
        room: Cell::new(MAX_CELLS),
    })
}

/// Reads the pages into `doc`; `None` when there is nothing to read.
pub(crate) fn read(d: &[u8], drawing: &[u8], delayed: &[u8], doc: &mut Doc) -> Option<()> {
    let file = directory(d)?;
    let main = file.of_kind(DOCUMENT)?;
    let points = |b: Option<Block<'_>>| b.map_or(0.0, |b| f64::from(b.signed()) / EMU);
    let mut listed = Vec::new();
    for b in file.record(main) {
        match b.id {
            0x02 => listed.extend(entries(b).map(|b| b.int())),
            0x12 => doc.size = (points(b.get(1)), points(b.get(2))),
            _ => {}
        }
    }
    if let Some(id) = file.of_kind(PALETTE) {
        for b in file.record(id).filter(|b| b.id == 2) {
            doc.palette.extend(b.inner().map(|b| {
                let v = b.get(1).map_or(0, |b| b.int());
                [v as u8, (v >> 8) as u8, (v >> 16) as u8]
            }));
        }
        // The first colour is that of the text; when it is black it is left out.
        if doc.palette.len() < 8 {
            doc.palette.insert(0, [0; 3]);
        }
    }
    file.fonts(doc);

    let art = escher::read(drawing);
    doc.truncated |= art.truncated;
    let (pictures, index) = escher::pictures(drawing, delayed);
    doc.pictures = pictures;
    let picture = |n: u32| *index.get((n as usize).checked_sub(1)?)?;
    let mut shapes: HashMap<u32, Vec<Shape>> = HashMap::new();
    for mut shape in art.shapes {
        file.describe(&mut shape, &picture, doc);
        if let Some(page) = file.page_of(first_id(&shape)) {
            shapes.entry(page).or_default().push(shape);
        }
    }

    let mut masters = HashMap::new();
    let mut sheets = Vec::new();
    let count = listed.len();
    let mut seen = HashSet::new();
    for (i, id) in listed.into_iter().enumerate() {
        if file.chunks.get(&id).is_none_or(|c| c.kind != PAGE) || !seen.insert(id) {
            continue;
        }
        let mut sheet = Sheet {
            shapes: shapes.remove(&id).unwrap_or_default(),
            ..Sheet::default()
        };
        let (mut background, mut master, mut letter) = (None, None, String::new());
        for b in file.record(id) {
            match b.id {
                0x0A => background = Some(b.int()),
                0x0D => master = Some(b.int()),
                0x0E => letter = b.text(),
                0x0F => sheet.name = b.text(),
                _ => {}
            }
        }
        if let Some(at) = sheet.shapes.iter().position(|s| Some(s.id) == background) {
            sheet.background = Some(sheet.shapes.remove(at));
        }
        if !letter.is_empty() {
            masters.insert(id, doc.masters.len());
            doc.masters.push(sheet);
        } else if !sheet.shapes.is_empty() || i + 4 < count || id >= 0x120 {
            // The last four are for the program's own use and empty.
            sheets.push((sheet, master));
        }
    }
    for (mut sheet, master) in sheets {
        sheet.master = master.and_then(|id| masters.get(&id).copied());
        doc.pages.push(sheet);
    }
    doc.truncated |= file.left.get() == 0 || file.room.get() == 0;
    doc.place_from_middle();
    Some(())
}

/// The number of a shape, or of the first one in a group that has none.
fn first_id(s: &Shape) -> u32 {
    match s.id {
        0 => s.kids.iter().map(first_id).find(|id| *id != 0).unwrap_or(0),
        id => id,
    }
}

impl File<'_> {
    /// Adds what this stream knows about a shape.
    fn describe(&self, s: &mut Shape, picture: &impl Fn(u32) -> Option<usize>, doc: &mut Doc) {
        for kid in Arc::make_mut(&mut s.kids) {
            self.describe(kid, picture, doc);
        }
        let mut cells = None;
        let (mut sizes, mut cols) = (None, 0);
        let mut text = None;
        for b in self.record(s.id) {
            match b.id {
                0x09 => s.border_art = b.int() != 0 && b.int() != u32::MAX,
                0x27 => text = Some(b.int()),
                0x35 => s.anchor = b.int() as u8,
                0x47 => s.around = entries(b).map(|b| b.int()).take(MAX_AROUND).collect(),
                0x67 => cols = b.int() as usize,
                0x6B => cells = Some(b.int()),
                0x6D => sizes = Some(b),
                0xB7 => s.crop = Some(b.int() as u16),
                _ => {}
            }
        }
        s.text = s
            .text
            .or(s.properties.get(128))
            .or(text)
            .filter(|t| *t != 0);
        s.next = s.properties.get(138).filter(|n| *n != 0);
        let used = |id| s.properties.get(id).filter(|n| *n != 0);
        s.picture = used(260).and_then(picture);
        doc.missing.pictures += u32::from(used(260).is_some() && s.picture.is_none());
        let filled = s.properties.flag(447, 4) != Some(false);
        let kind = s.properties.get(384).unwrap_or(0);
        if filled && matches!(kind, 1..=3) {
            s.fill_picture = used(390).and_then(picture);
            doc.missing.pictures += u32::from(s.fill_picture.is_none());
        }
        doc.missing.border_art += u32::from(s.border_art);
        if self.chunks.get(&s.id).is_some_and(|c| c.kind == TABLE) {
            let mut sizes = sizes
                .into_iter()
                .flat_map(entries)
                .map(|b| b.get(2).map_or(0.0, |b| f64::from(b.int()) / EMU));
            s.table = Some(Arc::new(Table {
                cols: self.kept(sizes.by_ref().take(cols)),
                rows: self.kept(sizes),
                cells: cells.map_or(Vec::new(), |id| self.cells(id, doc)),
            }));
        }
    }

    fn cells(&self, id: u32, doc: &mut Doc) -> Vec<shape::Cell> {
        if self.chunks.get(&id).is_none_or(|c| c.kind != CELLS) {
            return Vec::new();
        }
        let cells = self.record(id).filter(|b| b.id == 2).flat_map(entries);
        self.kept(cells.map(|cell| {
            let value = |n| cell.get(n).map_or(0, |b| b.int());
            let margin = |n| cell.get(n).map_or(2.88, |b| f64::from(b.int()) / EMU);
            // Lines and colours of cells are not known.
            let known = |b: &Block<'_>| matches!(b.id, 1..=4 | 9..=0xE);
            doc.missing.cell_formats += u32::from(!cell.inner().all(|b| known(&b)));
            shape::Cell {
                rows: (value(1), value(2)),
                cols: (value(3), value(4)),
                margins: [margin(0xA), margin(0xB), margin(0xC), margin(0xD)],
            }
        }))
    }

    fn fonts(&self, doc: &mut Doc) {
        let Some(id) = self.of_kind(FONTS) else {
            return;
        };
        for font in self.record(id).filter(|b| b.id == 2).flat_map(entries) {
            let name = font.get(4).map_or(String::new(), |b| b.text());
            doc.missing.fonts += u32::from(font.get(0xC).is_some());
            // PANOSE: the family, then the kind of serifs.
            let generic = match font.get(0xD).map(|b| b.data) {
                Some([2, 11..=15, ..]) => "sans-serif",
                Some([3, ..]) => "cursive",
                Some([2, ..]) => "serif",
                _ => continue,
            };
            doc.generic.insert(name, generic);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn int(id: u8, v: u32) -> Vec<u8> {
        [&[id, 0x20][..], &v.to_le_bytes()].concat()
    }
    fn list(id: u8, items: &[Vec<u8>]) -> Vec<u8> {
        let d = items.concat();
        [&[id, 0x88][..], &(d.len() as u32 + 4).to_le_bytes(), &d].concat()
    }

    /// A master, two pages of which the second is empty, and the four pages at the end.
    fn sample() -> Vec<u8> {
        let page = |more: &[Vec<u8>]| list(0, more);
        let name = |id: u8, s: &str| {
            let d: Vec<u8> = s
                .encode_utf16()
                .chain([0])
                .flat_map(u16::to_le_bytes)
                .collect();
            [&[id, 0xC0][..], &(d.len() as u32 + 4).to_le_bytes(), &d].concat()
        };
        let size = list(0x12, &[int(1, 1_270_000), int(2, 2_540_000)]);
        let pages = [1, 2, 7, 3, 4, 5, 6].map(|id| int(0, id));
        let cells = [
            list(0, &[int(1, 0), int(2, 0), int(4, 1)]),
            list(0, &[int(1, 1), int(2, 1), int(0x77, 5)]),
        ];
        let widths = [10u32, 20, 15].map(|v| list(0, &[int(1, 0), int(2, v * 12700)]));
        let colors = list(2, &[list(0, &[int(1, 0x0000_00FF)]), vec![0, 0x78]]);
        let chunks = [
            (DOCUMENT, 0, list(0, &[size, list(2, &pages)])),
            (PAGE, 0, page(&[name(0x0E, "A")])),
            (
                PAGE,
                0,
                page(&[int(0x0D, 1), name(0x0E, ""), name(0x0F, "Cover")]),
            ),
            (PAGE, 0, page(&[])),
            (PAGE, 0, page(&[])),
            (PAGE, 0, page(&[])),
            (PAGE, 0, page(&[])),
            (PAGE, 0, page(&[int(0x0D, 1)])),
            (PALETTE, 0, list(0, &[colors])),
            (
                TABLE,
                2,
                list(
                    0,
                    &[
                        int(0x67, 2),
                        int(0x6B, 10),
                        list(0x6D, &widths),
                        int(0x27, 3),
                    ],
                ),
            ),
            (CELLS, 9, list(0, &[list(2, &cells)])),
            (1, 1, list(0, &[int(0x35, 1)])),
        ];
        stream(chunks)
    }

    /// Kind, parent and record of each chunk.
    fn stream(chunks: impl IntoIterator<Item = (u32, u32, Vec<u8>)>) -> Vec<u8> {
        let mut d = vec![0; 0x20];
        d[..4].copy_from_slice(&[0xE8, 0xAC, 0x2C, 0]);
        let mut directory = Vec::new();
        for (kind, parent, data) in chunks {
            let kind = [&[2, 0x10][..], &(kind as u16).to_le_bytes()].concat();
            directory.push(list(0, &[kind, int(4, d.len() as u32), int(5, parent)]));
            d.extend(&data[2..]);
        }
        let at = (d.len() as u32).to_le_bytes();
        d[0x1A..0x1E].copy_from_slice(&at);
        d.extend(&list(0, &[int(1, 1), int(2, 2), list(3, &directory)])[2..]);
        d
    }

    /// The table on the page and a shape on the master, after the one that stands for the group.
    fn drawing() -> Vec<u8> {
        let rec = |kind: u16, data: &[u8]| {
            let mut o = [15u16.to_le_bytes(), kind.to_le_bytes()].concat();
            o.extend((data.len() as u32).to_le_bytes());
            o.extend(data);
            o
        };
        let shape = |id: u32| {
            let own = [&[10, 0, 0, 0, 1, 0x68][..], &id.to_le_bytes()].concat();
            rec(0xF004, &rec(0xF011, &own))
        };
        rec(
            0xF002,
            &rec(0xF003, &[shape(0), shape(9), shape(11)].concat()),
        )
    }

    #[test]
    fn pages_masters_and_tables() {
        let mut doc = Doc::default();
        read(&sample(), &drawing(), &[], &mut doc).unwrap();
        assert_eq!(doc.size, (100.0, 200.0));
        assert_eq!(doc.palette, [[0; 3], [255, 0, 0], [0; 3]]);
        let names: Vec<_> = doc.pages.iter().map(|p| (&p.name[..], p.master)).collect();
        assert_eq!(names, [("Cover", Some(0)), ("", Some(0))]);
        assert_eq!(doc.masters.len(), 1);
        assert_eq!(doc.masters[0].shapes[0].anchor, 1);
        let shape = &doc.pages[0].shapes[0];
        let table = shape.table.as_ref().unwrap();
        assert_eq!(shape.text, Some(3));
        assert_eq!(
            (&table.cols[..], &table.rows[..]),
            (&[10.0, 20.0][..], &[15.0][..])
        );
        assert_eq!((table.cells[0].cols, table.cells[1].rows), ((0, 1), (1, 1)));
        // The second cell has a property that is not known.
        assert_eq!(doc.missing.cell_formats, 1);
    }

    #[test]
    fn one_page_and_many_tables_with_the_same_cells() {
        let size = list(0x12, &[int(1, 1_270_000), int(2, 2_540_000)]);
        let mut pages = vec![int(0, 1); 5000];
        pages.extend((0..4).map(|_| int(0, 99)));
        let mut chunks = vec![
            (DOCUMENT, 0, list(0, &[size, list(2, &pages)])),
            (PAGE, 0, list(0, &[])),
            (CELLS, 0, list(0, &[list(2, &vec![vec![0, 0]; 100_000])])),
        ];
        chunks.extend((0..30).map(|_| (TABLE, 1, list(0, &[int(0x6B, 2)]))));
        let rec = |kind: u16, data: &[u8]| {
            let head = [15u16.to_le_bytes(), kind.to_le_bytes()].concat();
            [&head[..], &(data.len() as u32).to_le_bytes(), data].concat()
        };
        let shape = |id: u32| {
            let own = [&[10, 0, 0, 0, 1, 0x68][..], &id.to_le_bytes()].concat();
            rec(0xF004, &rec(0xF011, &own))
        };
        let shapes: Vec<Vec<u8>> = [0].into_iter().chain(3..33).map(shape).collect();
        let drawing = rec(0xF002, &rec(0xF003, &shapes.concat()));
        let mut doc = Doc::default();
        read(&stream(chunks), &drawing, &[], &mut doc).unwrap();
        // Kept for each table, the cells of a small file could fill the memory.
        assert!(doc.truncated);
        assert_eq!((doc.pages.len(), doc.pages[0].shapes.len()), (1, 30));
        let tables = doc.pages[0].shapes.iter().filter_map(|s| s.table.as_ref());
        assert_eq!(tables.map(|t| t.cells.len()).sum::<usize>(), MAX_CELLS);
    }

    #[test]
    fn damaged_contents() {
        let d = sample();
        for n in 0..d.len() {
            read(&d[..n], &drawing(), &[], &mut Doc::default());
            let mut e = d.clone();
            e[n] ^= 0xFF;
            read(&e, &drawing(), &[], &mut Doc::default());
        }
    }
}
