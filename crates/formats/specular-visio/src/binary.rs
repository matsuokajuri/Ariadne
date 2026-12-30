//! The drawings of binary Visio files (`.vsd`, `.vss`, `.vst`; Visio 5 to 2010).
//!
//! They hold the same ShapeSheets as the XML ones, in records of fixed layout: the values come
//! first, all of them worked out, and the formulas of the cells that have one of their own
//! after them. They are read into the [`Sheet`]s the other readers make.

use std::collections::HashMap;

use encoding_rs::Encoding;
use specular_cfb::Cfb;

use crate::draw::Master;
use crate::fields;
use crate::sheet::{Cell, MAX_DEPTH, MAX_SHAPES, Piece, Row, Section, Sheet};
use crate::tree::{self, Node, Version};
use crate::{Error, Facts, PageInfo, Parts};

const FOREIGN_DATA: u32 = 0x0C;
const TEXT: u32 = 0x0E;
const PAGE: u32 = 0x15;
const FONT_LIST: u32 = 0x18;
const FONT_OLD: u32 = 0x19;
const STYLES: u32 = 0x1A;
const STENCILS: u32 = 0x1D;
const STENCIL_PAGE: u32 = 0x1E;
const OLE_DATA: u32 = 0x1F;
const PAGES: u32 = 0x27;
const NAME_LIST: u32 = 0x2C;
const NAME: u32 = 0x2D;
const NAMES: u32 = 0x32;
const NAME2: u32 = 0x33;
const NAME_INDEX_OLD: u32 = 0x34;
const PAGE_SHEET: u32 = 0x46;
const GROUP: u32 = 0x47;
const SHAPE: u32 = 0x48;
const STYLE_SHEET: u32 = 0x4A;
const GUIDE: u32 = 0x4D;
const FOREIGN: u32 = 0x4E;
const SHAPE_LIST: u32 = 0x65;
const FIELD_LIST: u32 = 0x66;
const CHAR_LIST: u32 = 0x69;
const PARA_LIST: u32 = 0x6A;
const GEOM_LIST: u32 = 0x6C;
const LAYER_LIST: u32 = 0x6F;
const SHAPE_ID: u32 = 0x83;
const NAME_INDEX: u32 = 0xC9;
const SHAPE_DATA: u32 = 0xD1;
const FONT_FACE: u32 = 0xD7;
const FONT_FACES: u32 = 0xD8;

/// No such thing.
const NONE: u32 = u32::MAX;
/// Most bytes of images in one drawing.
const MAX_MEDIA: usize = 512 << 20;

fn num(v: f64) -> Cell {
    Cell {
        v: v.to_string(),
        f: None,
    }
}

fn word(v: impl Into<String>) -> Cell {
    Cell {
        v: v.into(),
        f: None,
    }
}

/// What a drawing's text is made of, until it is known which master it goes with.
#[derive(Default)]
struct Raw {
    sheet: Sheet,
    parent: u32,
    text: Option<Vec<u8>>,
    /// How many characters each row of formats is for; nought for all that are left.
    chars: Vec<(usize, u32)>,
    paras: Vec<usize>,
    fields: Vec<String>,
    /// The fields as they are given.
    given: Vec<fields::Field>,
    /// The names fields and formats refer to.
    names: HashMap<u32, String>,
    /// The members, bottom first.
    members: Vec<u32>,
}

type Texts = HashMap<(u32, u32), Raw>;

struct Reader {
    ver: Version,
    parts: Parts,
    media: HashMap<String, Vec<u8>>,
    media_size: usize,
    /// The code page of each font.
    pages: HashMap<u32, &'static Encoding>,
    count: usize,
}

/// Reads the document, and the images its shapes refer to.
pub(crate) fn read(data: &[u8]) -> Result<(Parts, HashMap<String, Vec<u8>>), Error> {
    let mut facts = Facts {
        kind: "drawing",
        extension: "VSD",
        ..Facts::default()
    };
    let own;
    let stream: &[u8] = if data.starts_with(tree::MAGIC) {
        data
    } else {
        let cfb = Cfb::open(data).map_err(|_| Error::NotVisio)?;
        if let Ok(ps) = cfb.read("\u{5}SummaryInformation") {
            crate::vsd::summary(&ps, &mut facts);
        }
        own = cfb.read("VisioDocument").map_err(|_| Error::NotVisio)?;
        &own
    };
    let bad = || Error::Malformed("the document stream cannot be read".into());
    let (ver, trailer) = tree::read(stream).ok_or_else(bad)?;
    let mut r = Reader {
        ver,
        parts: Parts {
            facts,
            ..Parts::default()
        },
        media: HashMap::new(),
        media_size: 0,
        pages: HashMap::new(),
        count: 0,
    };
    r.document(&trailer);
    if r.parts.pages.is_empty() && r.parts.masters.is_empty() {
        return Err(bad());
    }
    Ok((r.parts, r.media))
}

impl Reader {
    fn document(&mut self, trailer: &Node) {
        for n in trailer.all(tree::COLORS) {
            let count = usize::from(n.u8(2).unwrap_or(0));
            let all = n.data.get(4..).unwrap_or_default().as_chunks::<4>().0;
            let all = all.iter().take(count);
            self.parts.palette = all.map(|c| [c[0], c[1], c[2]]).collect();
        }
        let mut names = HashMap::new();
        for n in &trailer.kids {
            match n.kind {
                FONT_FACES | FONT_LIST => self.fonts(n),
                NAMES => {
                    let all = n.all(NAME2).map(|k| (k.id, self.name(k)));
                    names.extend(all);
                }
                _ => {}
            }
        }
        for n in trailer.all(STYLES).flat_map(|n| n.all(STYLE_SHEET)) {
            let mut raw = Raw::default();
            self.sheet(n, &mut raw, 0);
            raw.sheet.id = n.id;
            [
                raw.sheet.line_style,
                raw.sheet.fill_style,
                raw.sheet.text_style,
            ] = self.styles_of(n);
            self.parts.styles.insert(n.id, raw.sheet);
        }
        let mut masters = Vec::new();
        for list in trailer.all(STENCILS) {
            let called = self.called(list, &names);
            for n in list.all(STENCIL_PAGE) {
                let name = called.get(&n.id).cloned().unwrap_or_default();
                let from = self.media.len();
                masters.push((n.id, name, self.page(n), from..self.media.len()));
            }
        }
        // The texts of the masters, which instances may only give another look.
        let mut texts = Texts::new();
        let mut held = Vec::new();
        for (id, name, (sheet, shapes, order), media) in masters {
            let mut kept = Vec::new();
            for mut raw in shapes {
                self.text(&mut raw, None);
                let look = std::mem::take(&mut raw.sheet);
                let own = look.id;
                kept.push((look, raw.parent, std::mem::take(&mut raw.members)));
                texts.insert((id, own), raw);
            }
            held.push((id, name, sheet, nest(kept, &order), media));
        }
        for (id, name, sheet, shapes, media) in held {
            self.parts.master_order.push((id, name, sheet));
            let rels = own_names(media);
            self.parts.masters.insert(id, Master { shapes, rels });
        }
        for list in trailer.all(PAGES) {
            let called = self.called(list, &names);
            for n in list.all(PAGE) {
                let from = self.media.len();
                let (sheet, shapes, order) = self.page(n);
                let media = from..self.media.len();
                let mut kept = Vec::new();
                for mut raw in shapes {
                    let key = raw.sheet.master.zip(raw.sheet.master_shape);
                    self.text(&mut raw, key.and_then(|k| texts.get(&k)));
                    kept.push((raw.sheet, raw.parent, raw.members));
                }
                let back = match self.ver {
                    Version::V5 => n.u16(0).map(|v| i32::from(v as i16) as u32),
                    _ => n.u32(8),
                };
                let name = called.get(&n.id).cloned();
                self.parts.pages.push(PageInfo {
                    id: n.id,
                    name: name.unwrap_or_default(),
                    background: !n.front,
                    back_page: back.filter(|b| *b != NONE && *b != n.id),
                    sheet,
                    shapes: nest(kept, &order),
                    rels: own_names(media),
                });
            }
        }
        self.settle_styles();
    }

    /// The names of the pages or masters of a list.
    fn called(&self, list: &Node, names: &HashMap<u32, String>) -> HashMap<u32, String> {
        let mut out = HashMap::new();
        for n in &list.kids {
            let (from, size, at) = match (n.kind, self.ver) {
                (NAME_INDEX, Version::V5) => (2, 4, 2),
                (NAME_INDEX, _) => (4, 13, 8),
                (NAME_INDEX_OLD, _) => (0, 8, 4),
                _ => continue,
            };
            for r in n.data.get(from..).unwrap_or_default().chunks_exact(size) {
                let (name, one) = if self.ver == Version::V5 {
                    (
                        tree::u16_at(r, 0).map(u32::from),
                        tree::u16_at(r, at).map(u32::from),
                    )
                } else {
                    (tree::u32_at(r, 0), tree::u32_at(r, at))
                };
                if let (Some(name), Some(one)) = (name.and_then(|n| names.get(&n)), one) {
                    out.entry(one).or_insert_with(|| name.clone());
                }
            }
        }
        out
    }

    fn fonts(&mut self, list: &Node) {
        for n in &list.kids {
            let (name, page) = match n.kind {
                FONT_FACE => (wide(n.data.get(4..).unwrap_or_default()), None),
                FONT_OLD => {
                    let b = n.data.get(6..).unwrap_or_default();
                    let b = b.split(|c| *c == 0).next().unwrap_or_default();
                    let page = code_page(n.u8(2).unwrap_or(0));
                    let own = page.unwrap_or(encoding_rs::WINDOWS_1252);
                    (own.decode_without_bom_handling(b).0.into_owned(), page)
                }
                _ => continue,
            };
            // Older fonts say the script in their name: "Arial CE".
            let named = SCRIPTS.iter().find(|s| name.ends_with(s.0));
            let (name, page) = match (page, named) {
                (None, Some((end, page))) => {
                    (name[..name.len() - end.len()].to_string(), Some(*page))
                }
                _ => (name, page),
            };
            if let Some(p) = page {
                self.pages.insert(n.id, p);
            }
            self.parts.faces.insert(n.id, name);
        }
    }

    /// A name in a list of names.
    fn name(&self, n: &Node) -> String {
        match (n.kind, self.ver) {
            (NAME2, Version::V11) => wide(n.data.get(4..).unwrap_or_default()),
            (NAME2, Version::V6) => narrow(n.data.get(4..).unwrap_or_default()),
            (NAME2, Version::V5) => narrow(n.data.get(2..).unwrap_or_default()),
            (_, Version::V11) => wide(&n.data),
            _ => narrow(&n.data),
        }
    }

    /// The page sheet, the shapes and their order of a page or a master.
    fn page(&mut self, n: &Node) -> (Sheet, Vec<Raw>, Vec<u32>) {
        self.count = 0;
        let mut sheet = Raw::default();
        let mut shapes = Vec::new();
        self.gather(n, &mut sheet, &mut shapes, 0, 0);
        (sheet.sheet, shapes, sheet.members)
    }

    fn gather(&mut self, n: &Node, sheet: &mut Raw, out: &mut Vec<Raw>, up: u32, depth: usize) {
        for k in &n.kids {
            match k.kind {
                PAGE_SHEET => self.sheet(k, sheet, 0),
                SHAPE_LIST => sheet.members.extend(members(k)),
                GROUP | SHAPE | FOREIGN | GUIDE => {
                    if self.count >= MAX_SHAPES {
                        return;
                    }
                    self.count += 1;
                    let raw = self.shape(k, up);
                    let id = raw.sheet.id;
                    out.push(raw);
                    if depth < MAX_DEPTH {
                        self.gather_members(k, out, id, depth + 1);
                    }
                }
                _ => {}
            }
        }
    }

    /// Shapes standing inside a group's own piece.
    fn gather_members(&mut self, n: &Node, out: &mut Vec<Raw>, up: u32, depth: usize) {
        self.gather(n, &mut Raw::default(), out, up, depth);
    }

    fn shape(&mut self, n: &Node, up: u32) -> Raw {
        let mut raw = Raw::default();
        let (parent, page, shape) = match self.ver {
            Version::V5 => {
                let short = |at| n.u16(at).map(|v| i32::from(v as i16) as u32);
                (short(2), short(6), short(8))
            }
            _ => (n.u32(10), n.u32(18), n.u32(26)),
        };
        let some = |v: Option<u32>| v.filter(|v| *v != NONE);
        raw.parent = some(parent).filter(|p| *p != 0).unwrap_or(up);
        let s = &mut raw.sheet;
        s.id = n.id;
        s.kind = match n.kind {
            GROUP => "Group",
            FOREIGN => "Foreign",
            GUIDE => "Guide",
            _ => "Shape",
        }
        .into();
        (s.master, s.master_shape) = (some(page), some(shape));
        [s.line_style, s.fill_style, s.text_style] = self.styles_of(n);
        if self.ver != Version::V5 {
            std::mem::swap(&mut s.line_style, &mut s.fill_style);
        }
        self.sheet(n, &mut raw, 0);
        raw
    }

    /// The three styles a shape or style sheet names, as they stand.
    fn styles_of(&self, n: &Node) -> [Option<u32>; 3] {
        let one = |at: usize| match self.ver {
            Version::V5 => n.u16(at).map(|v| i32::from(v as i16) as u32),
            _ => n.u32(34 + (at - 10) * 4),
        };
        [10, 12, 14].map(|at| one(at).filter(|v| *v != NONE))
    }

    /// Whether the line or the fill style of a shape comes first is told differently; styles
    /// say what they are for, which settles it where the two are not the same.
    fn settle_styles(&mut self) {
        fn walk(all: &[Sheet], f: &mut impl FnMut(&Sheet)) {
            for s in all {
                f(s);
                walk(&s.children, f);
            }
        }
        fn swap(all: &mut [Sheet]) {
            for s in all {
                std::mem::swap(&mut s.line_style, &mut s.fill_style);
                swap(&mut s.children);
            }
        }
        let styles = &self.parts.styles;
        let lacks = |id: Option<u32>, cell: &str| {
            let s = id.and_then(|i| styles.get(&i));
            s.is_some_and(|s| s.num(cell) == Some(0.0))
        };
        let (mut right, mut wrong) = (0usize, 0usize);
        let mut judge = |s: &Sheet| {
            let cost = |line, fill| {
                usize::from(lacks(line, "EnableLineProps"))
                    + usize::from(lacks(fill, "EnableFillProps"))
            };
            right += cost(s.fill_style, s.line_style);
            wrong += cost(s.line_style, s.fill_style);
        };
        for p in &self.parts.pages {
            walk(&p.shapes, &mut judge);
        }
        for m in self.parts.masters.values() {
            walk(&m.shapes, &mut judge);
        }
        if wrong > right && self.ver != Version::V5 {
            for p in &mut self.parts.pages {
                swap(&mut p.shapes);
            }
            for m in self.parts.masters.values_mut() {
                swap(&mut m.shapes);
            }
        }
    }

    /// The cells and sections of a sheet.
    fn sheet(&mut self, n: &Node, raw: &mut Raw, depth: usize) {
        let mut data = HashMap::new();
        curves(n, &mut data, 0);
        for k in n.ordered() {
            self.piece(k, raw, &data, depth);
        }
    }

    fn piece(&mut self, n: &Node, raw: &mut Raw, data: &HashMap<u32, &Node>, depth: usize) {
        let v5 = self.ver == Version::V5;
        let s = &mut raw.sheet;
        let set = |s: &mut Sheet, all: &[(&str, usize)]| {
            for (name, at) in all {
                if let Some(v) = n.f64(*at) {
                    s.cells.insert((*name).to_string(), num(v));
                }
            }
        };
        let bytes = |s: &mut Sheet, all: &[(&str, usize)]| {
            for (name, at) in all {
                if let Some(v) = n.u8(*at) {
                    s.cells.insert((*name).to_string(), num(v.into()));
                }
            }
        };
        match n.kind {
            // What a style is for.
            0x93 => bytes(
                s,
                &[
                    ("EnableLineProps", 0),
                    ("EnableFillProps", 1),
                    ("EnableTextProps", 2),
                ],
            ),
            0x9B => {
                set(
                    s,
                    &[
                        ("PinX", 1),
                        ("PinY", 10),
                        ("Width", 19),
                        ("Height", 28),
                        ("LocPinX", 37),
                        ("LocPinY", 46),
                        ("Angle", 55),
                    ],
                );
                bytes(s, &[("FlipX", 64), ("FlipY", 65)]);
            }
            0x9C => set(
                s,
                &[
                    ("TxtPinX", 1),
                    ("TxtPinY", 10),
                    ("TxtWidth", 19),
                    ("TxtHeight", 28),
                    ("TxtLocPinX", 37),
                    ("TxtLocPinY", 46),
                    ("TxtAngle", 55),
                ],
            ),
            0x9D => set(
                s,
                &[("BeginX", 1), ("BeginY", 10), ("EndX", 19), ("EndY", 28)],
            ),
            0xA4 => {
                let flags = n.u8(0).unwrap_or(0);
                for (name, bit) in [("NonPrinting", 2), ("HideText", 0x20)] {
                    let on = f64::from(u8::from(flags & bit != 0));
                    s.cells.insert(name.into(), num(on));
                }
            }
            0x85 => {
                set(s, &[("LineWeight", 1)]);
                let (color, rest) = if v5 { (9, 10) } else { (9, 14) };
                self.color(s, n, "LineColor", color);
                set(s, &[("Rounding", rest + 2)]);
                bytes(
                    s,
                    &[
                        ("LinePattern", rest),
                        ("EndArrowSize", rest + 10),
                        ("BeginArrow", rest + 11),
                        ("EndArrow", rest + 12),
                        ("LineCap", rest + 13),
                        ("BeginArrowSize", rest + 14),
                    ],
                );
            }
            0x86 => {
                let at = if v5 {
                    [0, 1, 2, 3, 4, 5]
                } else {
                    [0, 5, 10, 11, 16, 21]
                };
                self.color(s, n, "FillForegnd", at[0]);
                self.color(s, n, "FillBkgnd", at[1]);
                self.color(s, n, "ShdwForegnd", at[3]);
                self.color(s, n, "ShdwBkgnd", at[4]);
                bytes(s, &[("FillPattern", at[2]), ("ShdwPattern", at[5])]);
                if self.ver == Version::V11 {
                    bytes(s, &[("ShapeShdwType", 22)]);
                    set(s, &[("ShapeShdwOffsetX", 24), ("ShapeShdwOffsetY", 33)]);
                }
            }
            0x87 => {
                set(
                    s,
                    &[
                        ("LeftMargin", 1),
                        ("RightMargin", 10),
                        ("TopMargin", 19),
                        ("BottomMargin", 28),
                    ],
                );
                bytes(s, &[("VerticalAlign", 36)]);
                match n.u8(37) {
                    None | Some(0 | 255) => {
                        s.cells.insert("TextBkgnd".into(), num(0.0));
                    }
                    Some(i) => {
                        let rgba = (!v5).then(|| n.data.get(38..42)).flatten();
                        let c = self.rgb(i - 1, rgba);
                        s.cells.insert("TextBkgnd".into(), word(c));
                    }
                }
                if self.ver == Version::V11 {
                    bytes(s, &[("TextDirection", 63)]);
                }
            }
            0x92 => set(
                s,
                &[
                    ("PageWidth", 1),
                    ("PageHeight", 10),
                    ("ShdwOffsetX", 19),
                    ("ShdwOffsetY", 28),
                    ("PageScale", 37),
                    ("DrawingScale", 46),
                ],
            ),
            // The layers a shape is on: a text after the first cell's formula.
            0xA7 => {
                let len = usize::from(n.u8(13).unwrap_or(0));
                let b = n.data.get(14..).unwrap_or_default();
                let v = if self.ver == Version::V11 {
                    wide(&b[..b.len().min(len * 2)])
                } else {
                    narrow(&b[..b.len().min(len)])
                };
                s.cells.insert("LayerMember".into(), word(v));
            }
            LAYER_LIST => {
                let row = |k: &Node| Row {
                    key: k.id.to_string(),
                    cells: HashMap::from([(
                        "Visible".to_string(),
                        num(k.u8(14).unwrap_or(1).into()),
                    )]),
                    ..Row::default()
                };
                s.sections.push(Section {
                    n: "Layer".into(),
                    rows: n.all(0xA8).map(row).collect(),
                    ..Section::default()
                });
            }
            0x98 => {
                set(
                    s,
                    &[
                        ("ImgOffsetX", 1),
                        ("ImgOffsetY", 10),
                        ("ImgWidth", 19),
                        ("ImgHeight", 28),
                    ],
                );
                s.foreign_type = n.u16(36).map(|v| v.to_string());
            }
            FOREIGN_DATA => {
                let b = picture(&n.data);
                if self.media_size + b.len() <= MAX_MEDIA {
                    let name = format!("image{}", self.media.len());
                    self.media_size += b.len();
                    self.media.insert(name.clone(), b);
                    s.foreign = Some(name);
                }
            }
            // An object without a picture: counted as one not drawn.
            OLE_DATA => {
                s.foreign.get_or_insert_with(|| "object".into());
            }
            GEOM_LIST => {
                let ix = s.sections.iter().filter(|x| x.n == "Geometry").count();
                let sec = self.geometry(n, ix as u32, data);
                raw.sheet.own_geometry = true;
                raw.sheet.sections.push(sec);
            }
            CHAR_LIST => {
                let rows: Vec<&Node> = n.ordered();
                let rows = rows.into_iter().filter(|k| k.kind == 0x94);
                let mut out = Vec::new();
                for (i, k) in rows.enumerate() {
                    let (row, count, font) = self.characters(k, i);
                    raw.chars.push((count, font));
                    out.push(row);
                }
                raw.sheet.sections.push(Section {
                    n: "Character".into(),
                    rows: out,
                    ..Section::default()
                });
            }
            PARA_LIST => {
                let rows: Vec<&Node> = n.ordered();
                let rows = rows.into_iter().filter(|k| k.kind == 0x95);
                let mut out = Vec::new();
                for (i, k) in rows.enumerate() {
                    let (row, count) = self.paragraph(k, i);
                    raw.paras.push(count);
                    out.push(row);
                }
                raw.sheet.sections.push(Section {
                    n: "Paragraph".into(),
                    rows: out,
                    ..Section::default()
                });
            }
            TEXT => raw.text = Some(n.data.get(8..).unwrap_or_default().to_vec()),
            NAME_LIST => {
                let all = n.all(NAME).map(|k| (k.id, self.name(k)));
                raw.names.extend(all);
            }
            NAME => {
                raw.names.insert(n.id, self.name(n));
            }
            FIELD_LIST => {
                // Read once the names are known.
                let all = n.ordered().into_iter().filter(|k| k.kind == 0xA1);
                let all: Vec<_> = all.map(|k| fields::read(self.ver, &k.data)).collect();
                raw.given = all;
            }
            SHAPE_LIST => raw.members.extend(members(n)),
            GROUP | SHAPE | FOREIGN | GUIDE | SHAPE_DATA => {}
            _ if depth < MAX_DEPTH => {
                for k in n.ordered() {
                    self.piece(k, raw, data, depth + 1);
                }
            }
            _ => {}
        }
    }

    /// A colour of the table, unless it is given itself (newer files).
    fn rgb(&self, index: u8, rgba: Option<&[u8]>) -> String {
        let [r, g, b] = match rgba {
            Some(&[r, g, b, a]) if [r, g, b, a] != [0; 4] => [r, g, b],
            _ => {
                let own = self.parts.palette.get(usize::from(index));
                own.copied().unwrap_or_default()
            }
        };
        format!("#{r:02x}{g:02x}{b:02x}")
    }

    /// The colour cell at `at` and the one beside it that says how far it can be seen through.
    fn color(&self, s: &mut Sheet, n: &Node, name: &str, at: usize) {
        let Some(index) = n.u8(at) else { return };
        let rgba = match self.ver {
            Version::V5 => None,
            _ => n.data.get(at + 1..at + 5),
        };
        s.cells
            .insert(name.to_string(), word(self.rgb(index, rgba)));
        let through = rgba.map_or(0.0, |c| f64::from(c[3]) / 255.0);
        s.cells.insert(format!("{name}Trans"), num(through));
    }

    fn characters(&self, n: &Node, i: usize) -> (Row, usize, u32) {
        let mut cells = HashMap::new();
        let v5 = self.ver == Version::V5;
        let (count, at) = if v5 {
            (n.u16(0).map(u32::from), 2)
        } else {
            (n.u32(0), 4)
        };
        let font = u32::from(n.u16(at).unwrap_or(0));
        cells.insert("Font".to_string(), num(font.into()));
        let rgba = (!v5).then(|| n.data.get(7..11)).flatten();
        let color = self.rgb(n.u8(at + 2).unwrap_or(0), rgba);
        cells.insert("Color".into(), word(color));
        let through = rgba.map_or(0.0, |c| f64::from(c[3]) / 255.0);
        cells.insert("ColorTrans".into(), num(through));
        let from = if v5 { 5 } else { 11 };
        for (name, k) in [("Style", 0), ("Case", 1), ("Pos", 2)] {
            let v = n.u8(from + k).unwrap_or(0);
            cells.insert(name.into(), num(v.into()));
        }
        if let Some(v) = n.f64(from + 7) {
            cells.insert("Size".into(), num(v));
        }
        if !v5 {
            let more = n.u8(26).unwrap_or(0);
            for (name, bits) in [("DoubleUnderline", 1), ("Strikethru", 0x24)] {
                cells.insert(name.into(), num(f64::from(u8::from(more & bits != 0))));
            }
        }
        // In the units of type: 0x30.
        if self.ver == Version::V11
            && n.u8(51) == Some(0x30)
            && let Some(v) = n.f64(52)
        {
            cells.insert("Letterspace".into(), num(v));
        }
        let row = Row {
            key: i.to_string(),
            cells,
            ..Row::default()
        };
        (row, count.unwrap_or(0) as usize, font)
    }

    fn paragraph(&self, n: &Node, i: usize) -> (Row, usize) {
        let mut cells = HashMap::new();
        let v5 = self.ver == Version::V5;
        let (count, at) = if v5 {
            (n.u16(0).map(u32::from), 3)
        } else {
            (n.u32(0), 5)
        };
        let names = [
            "IndFirst", "IndLeft", "IndRight", "SpLine", "SpBefore", "SpAfter",
        ];
        for (k, name) in names.iter().enumerate() {
            if let Some(v) = n.f64(at + 9 * k) {
                cells.insert((*name).to_string(), num(v));
            }
        }
        let align = n.u8(at + 53).unwrap_or(1);
        cells.insert("HorzAlign".into(), num(align.into()));
        if !v5 {
            let bullet = n.u8(59).unwrap_or(0);
            cells.insert("Bullet".into(), num(bullet.into()));
            let from = if self.ver == Version::V6 { 72 } else { 123 };
            let own = formula(&n.data, from, 8).and_then(|f| self.quoted(f));
            let known = usize::from(bullet)
                .checked_sub(1)
                .and_then(|i| "•○■□❖➢✔".chars().nth(i));
            let text = own.filter(|s| !s.is_empty()).or(known.map(String::from));
            cells.insert("BulletStr".into(), word(text.unwrap_or_default()));
        }
        let row = Row {
            key: i.to_string(),
            cells,
            ..Row::default()
        };
        (row, count.unwrap_or(0) as usize)
    }

    /// The text of a formula that is nothing else.
    fn quoted(&self, f: &[u8]) -> Option<String> {
        let len = usize::from(*f.get(1).filter(|_| f[0] == 0x60)?);
        Some(if self.ver == Version::V11 {
            wide(f.get(2..2 + len * 2)?)
        } else {
            narrow(f.get(2..2 + len)?)
        })
    }

    fn geometry(&self, n: &Node, ix: u32, data: &HashMap<u32, &Node>) -> Section {
        let mut sec = Section {
            n: "Geometry".into(),
            ix: Some(ix),
            ..Section::default()
        };
        for k in n.ordered() {
            let (name, cells): (_, &[&str]) = match k.kind {
                0x89 => {
                    let flags = k.u8(0).unwrap_or(0);
                    for (name, bit) in [("NoFill", 1), ("NoLine", 2), ("NoShow", 4)] {
                        let on = f64::from(u8::from(flags & bit != 0));
                        sec.cells.insert(name.into(), num(on));
                    }
                    continue;
                }
                0x8A => ("MoveTo", &["X", "Y"]),
                0x8B => ("LineTo", &["X", "Y"]),
                0x8C => ("ArcTo", &["X", "Y", "A"]),
                0x8D => ("InfiniteLine", &["X", "Y", "A", "B"]),
                0x8F => ("Ellipse", &["X", "Y", "A", "B", "C", "D"]),
                0x90 => ("EllipticalArcTo", &["X", "Y", "A", "B", "C", "D"]),
                0xA5 => ("SplineStart", &["X", "Y"]),
                0xA6 => ("SplineKnot", &["X", "Y"]),
                0xC1 => ("PolylineTo", &["X", "Y"]),
                0xC3 => ("NURBSTo", &["X", "Y"]),
                _ => continue,
            };
            let mut r = Row {
                t: Some(name.into()),
                key: (sec.rows.len() + 1).to_string(),
                ..Row::default()
            };
            let mut set = |name: &str, v: Option<f64>| {
                if let Some(v) = v {
                    r.cells.insert(name.into(), num(v));
                }
            };
            for (i, c) in cells.iter().enumerate() {
                set(c, k.f64(1 + 9 * i));
            }
            match k.kind {
                0xA5 => {
                    set("A", k.f64(18));
                    set("B", k.f64(26));
                    set("C", k.f64(34));
                    set("D", k.u8(42).map(f64::from));
                }
                0xA6 => set("A", k.f64(18)),
                0xC3 => {
                    set("A", k.f64(18));
                    set("B", k.f64(26));
                    set("C", k.f64(34));
                    set("D", k.f64(42));
                }
                _ => {}
            }
            // The points of the two long curves: kept apart, or in the formula.
            let (flag, cell, func) = match k.kind {
                0xC1 => (19, "A", "POLYLINE"),
                0xC3 => (51, "E", "NURBS"),
                _ => {
                    sec.rows.push(r);
                    continue;
                }
            };
            let args = if matches!(k.u8(flag), Some(0x8A | 0x8B)) {
                let id = k.u32(flag + 4);
                id.and_then(|i| data.get(&i)).and_then(|n| points(n))
            } else {
                let (from, index) = if k.kind == 0xC1 { (29, 2) } else { (61, 6) };
                formula(&k.data, from, index).map(numbers)
            };
            if let Some(args) = args {
                let all: Vec<String> = args.iter().map(f64::to_string).collect();
                let v = format!("{func}({})", all.join(","));
                r.cells.insert(cell.into(), word(v));
            }
            sec.rows.push(r);
        }
        sec
    }

    /// Puts a shape's text together. `above` is its master, whose text it has when it holds
    /// none of its own.
    fn text(&self, raw: &mut Raw, above: Option<&Raw>) {
        raw.fields = raw.given.iter().map(|f| f.text(&raw.names)).collect();
        if raw.fields.is_empty() {
            raw.fields = above.map(|a| a.fields.clone()).unwrap_or_default();
        }
        let own_look = !(raw.chars.is_empty() && raw.paras.is_empty());
        let text = match (&raw.text, above) {
            (Some(t), _) => t,
            (None, Some(a)) if own_look || !raw.given.is_empty() => match &a.text {
                Some(t) => t,
                None => return,
            },
            _ => return,
        };
        let take = |own: &Vec<(usize, u32)>, up: Option<&Vec<(usize, u32)>>| {
            let some = if own.is_empty() { up } else { Some(own) };
            some.cloned().unwrap_or_default()
        };
        let chars = take(&raw.chars, above.map(|a| &a.chars));
        let paras: &[usize] = match above {
            Some(a) if raw.paras.is_empty() => &a.paras,
            _ => &raw.paras,
        };
        let size = if self.ver == Version::V11 { 2 } else { 1 };
        let units = text.len() / size;
        // Where each row starts to count, in characters; the last row goes on to the end.
        let starts = |all: &mut dyn Iterator<Item = usize>| {
            let (mut at, mut out) = (0usize, Vec::new());
            for n in all {
                if at >= units {
                    break;
                }
                out.push(at);
                at = if n == 0 { units } else { at.saturating_add(n) };
            }
            out
        };
        let cp = starts(&mut chars.iter().map(|c| c.0));
        let pp = starts(&mut paras.iter().copied());
        let mut cuts: Vec<usize> = cp.iter().chain(&pp).copied().chain([0, units]).collect();
        cuts.sort_unstable();
        cuts.dedup();
        let mut fields = raw.fields.iter();
        let mut out = Vec::new();
        let page = |i: usize| {
            let font = chars.get(i).or(chars.last()).map(|c| c.1);
            let page = font.and_then(|f| self.pages.get(&f));
            page.copied().unwrap_or(encoding_rs::WINDOWS_1252)
        };
        let mut row = 0;
        for w in cuts.windows(2) {
            if let Some(i) = pp.iter().position(|p| *p == w[0]) {
                out.push(Piece::Pp(i as u32));
            }
            if let Some(i) = cp.iter().position(|p| *p == w[0]) {
                row = i;
                out.push(Piece::Cp(i as u32));
            }
            let b = &text[w[0] * size..w[1] * size];
            let mut t = if size == 2 {
                let all = b.as_chunks::<2>().0.iter();
                let all: Vec<u16> = all.map(|c| u16::from_le_bytes(*c)).collect();
                String::from_utf16_lossy(&all)
            } else {
                page(row).decode_without_bom_handling(b).0.into_owned()
            };
            if w[1] == units {
                // It ends with the end of its last paragraph.
                t.truncate(t.trim_end_matches('\0').len());
                if t.ends_with(['\n', '\r']) {
                    t.pop();
                }
            }
            let t = t.replace("\r\n", "\n").replace(['\r', '\u{e}'], "\n");
            for (i, part) in t.split('\u{1e}').enumerate() {
                if i > 0
                    && let Some(f) = fields.next()
                {
                    out.push(Piece::Field(f.clone()));
                }
                if !part.is_empty() {
                    out.push(Piece::Text(part.replace('\0', "")));
                }
            }
        }
        raw.sheet.text = Some(out);
    }
}

/// The shapes of a list in their order, by its own numbering of them.
fn members(list: &Node) -> Vec<u32> {
    let all = list.ordered().into_iter().filter(|k| k.kind == SHAPE_ID);
    let id = |k: &Node| k.u32(0).or_else(|| k.u16(0).map(u32::from));
    all.filter_map(id).collect()
}

/// The points curves of a shape keep apart from its geometry, by their number.
fn curves<'a>(n: &'a Node, out: &mut HashMap<u32, &'a Node>, depth: usize) {
    for k in &n.kids {
        match k.kind {
            SHAPE_DATA => {
                out.insert(k.id, k);
            }
            GROUP | SHAPE | FOREIGN | GUIDE => {}
            _ if depth < MAX_DEPTH => curves(k, out, depth + 1),
            _ => {}
        }
    }
}

/// The arguments of a curve kept apart, as its formula would have them.
fn points(n: &Node) -> Option<Vec<f64>> {
    let (mut out, count, from, each) = match n.u8(0)? {
        0x80 => {
            let head = vec![n.u8(16)?.into(), n.u8(17)?.into()];
            (head, n.u32(18)?, 22, 2)
        }
        0x82 => {
            let head = vec![
                n.f64(16)?,
                n.u16(24)?.into(),
                n.u8(26)?.into(),
                n.u8(27)?.into(),
            ];
            (head, n.u32(28)?, 32, 4)
        }
        _ => return None,
    };
    for i in 0..(count as usize).saturating_mul(each) {
        match n.f64(from + i * 8) {
            Some(v) => out.push(v),
            None => break,
        }
    }
    Some(out)
}

/// The formula of the cell `index` in the list from `from`.
pub(crate) fn formula(b: &[u8], from: usize, index: u8) -> Option<&[u8]> {
    let mut at = from;
    loop {
        let len = tree::u32_at(b, at)? as usize;
        let one = b.get(at..at.checked_add(len)?).filter(|o| o.len() >= 7)?;
        if one[4] == 2 && one[5] == index {
            return Some(&one[6..]);
        }
        at += len;
    }
}

/// The numbers a formula of nothing but numbers holds. A curve's may come packed: how many
/// points, and the points as plain numbers.
fn numbers(f: &[u8]) -> Vec<f64> {
    let mut out = Vec::new();
    let real = |at: usize| Some(f64::from_le_bytes(f.get(at..at + 8)?.try_into().ok()?));
    let mut at = 0;
    if f.first() == Some(&0x8A) {
        let head = || {
            let mut v = vec![real(1)?, tree::u16_at(f, 9)?.into()];
            v.extend([f64::from(*f.get(11)?), f64::from(*f.get(12)?)]);
            Some((v, tree::u32_at(f, 13)? as usize))
        };
        if let Some((v, count)) = head() {
            out = v;
            out.extend((0..count.saturating_mul(4)).map_while(|i| real(17 + 8 * i)));
        }
        return out;
    }
    while let Some(&token) = f.get(at) {
        let (v, size) = match token {
            0x20..=0x5F => (real(at + 1), 8),
            0x60 => (tree::u32_at(f, at + 1).map(f64::from), 4),
            0x61 => (f.get(at + 1).map(|v| f64::from(*v)), 1),
            0x62 => (tree::u16_at(f, at + 1).map(f64::from), 2),
            _ => break,
        };
        let Some(v) = v else { break };
        out.push(v);
        at += 1 + size;
    }
    out
}

/// Text of two bytes a character up to its end.
fn wide(b: &[u8]) -> String {
    let all = b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c));
    let all: Vec<u16> = all.take_while(|c| *c != 0).collect();
    String::from_utf16_lossy(&all)
}

fn narrow(b: &[u8]) -> String {
    let b = b.split(|c| *c == 0).next().unwrap_or_default();
    encoding_rs::WINDOWS_1252
        .decode_without_bom_handling(b)
        .0
        .into_owned()
}

/// The code page of a Windows character set.
fn code_page(set: u8) -> Option<&'static Encoding> {
    Some(match set {
        0x80 => encoding_rs::SHIFT_JIS,
        0x81 => encoding_rs::EUC_KR,
        0x86 => encoding_rs::GBK,
        0x88 => encoding_rs::BIG5,
        0xA1 => encoding_rs::WINDOWS_1253,
        0xA2 => encoding_rs::WINDOWS_1254,
        0xA3 => encoding_rs::WINDOWS_1258,
        0xB1 => encoding_rs::WINDOWS_1255,
        0xB2 => encoding_rs::WINDOWS_1256,
        0xBA => encoding_rs::WINDOWS_1257,
        0xCC => encoding_rs::WINDOWS_1251,
        0xDE => encoding_rs::WINDOWS_874,
        0xEE => encoding_rs::WINDOWS_1250,
        _ => return None,
    })
}

/// The ends of font names of the days when every script had a font of its own.
const SCRIPTS: [(&str, &Encoding); 12] = [
    (" CE", encoding_rs::WINDOWS_1250),
    (" Cyrillic", encoding_rs::WINDOWS_1251),
    (" Cyr", encoding_rs::WINDOWS_1251),
    (" CYR", encoding_rs::WINDOWS_1251),
    (" Baltic", encoding_rs::WINDOWS_1257),
    (" Greek", encoding_rs::WINDOWS_1253),
    (" Tur", encoding_rs::WINDOWS_1254),
    (" TUR", encoding_rs::WINDOWS_1254),
    (" Hebrew", encoding_rs::WINDOWS_1255),
    (" Arabic", encoding_rs::WINDOWS_1256),
    (" Vietnamese", encoding_rs::WINDOWS_1258),
    (" Thai", encoding_rs::WINDOWS_874),
];

/// A picture as others can read it: old metafiles get the header they have in files.
fn picture(b: &[u8]) -> Vec<u8> {
    let emf = b.get(40..44) == Some(b" EMF");
    let bare = !emf && !matches!(b.first_chunk::<4>(), Some([40 | 108 | 124, 0, 0, 0]));
    let old = bare.then(|| crate::vsd::placeable_wmf(b)).flatten();
    old.unwrap_or_else(|| b.to_vec())
}

fn own_names(range: std::ops::Range<usize>) -> HashMap<String, String> {
    range
        .map(|i| (format!("image{i}"), format!("image{i}")))
        .collect()
}

/// Puts shapes into the groups they name, each level in the order its list gives.
fn nest(all: Vec<(Sheet, u32, Vec<u32>)>, order: &[u32]) -> Vec<Sheet> {
    let ids: std::collections::HashSet<u32> = all.iter().map(|s| s.0.id).collect();
    let mut under: HashMap<u32, Vec<Sheet>> = HashMap::new();
    let mut orders: HashMap<u32, Vec<u32>> = HashMap::new();
    for (sheet, parent, members) in all {
        // A group that is not there: on the page itself.
        let up = if ids.contains(&parent) && parent != sheet.id {
            parent
        } else {
            0
        };
        orders.insert(sheet.id, members);
        under.entry(up).or_default().push(sheet);
    }
    fn level(
        id: u32,
        under: &mut HashMap<u32, Vec<Sheet>>,
        orders: &HashMap<u32, Vec<u32>>,
        order: &[u32],
        depth: usize,
    ) -> Vec<Sheet> {
        let mut out = under.remove(&id).unwrap_or_default();
        let at: HashMap<u32, usize> = order.iter().enumerate().map(|(i, s)| (*s, i)).collect();
        out.sort_by_key(|s| at.get(&s.id).copied().unwrap_or(usize::MAX));
        if depth < MAX_DEPTH {
            for s in out.iter_mut().filter(|s| s.id != 0) {
                let own = orders.get(&s.id).map(Vec::as_slice).unwrap_or_default();
                s.children = level(s.id, under, orders, own, depth + 1);
            }
        }
        out
    }
    level(0, &mut under, &orders, order, 0)
}

#[cfg(test)]
mod tests {
    use specular_drawpage::{Op, Paint};

    use super::*;
    use crate::tree::tests::pack;

    /// A chunk of Visio 2003: a list has its members' order after it.
    fn chunk(kind: u32, id: u32, level: u16, data: &[u8], order: Option<&[u32]>) -> Vec<u8> {
        let mut own = data.to_vec();
        let mut out = Vec::new();
        for v in [
            kind,
            id,
            order.map_or(0, |o| o.len().max(1) as u32),
            data.len() as u32,
        ] {
            out.extend(v.to_le_bytes());
        }
        out.extend(level.to_le_bytes());
        out.push(0x54);
        if let Some(ids) = order {
            own.resize(data.len().max(8), 0);
            let size = own.len() as u32;
            own[..4].copy_from_slice(&size.to_le_bytes());
            own[4..8].copy_from_slice(&(4 * ids.len() as u32).to_le_bytes());
            out[12..16].copy_from_slice(&((own.len() + 4 * ids.len()) as u32).to_le_bytes());
            own.resize(own.len() + 8, 0);
            own.extend(ids.iter().flat_map(|i| i.to_le_bytes()));
            own.extend([9; 4]);
        }
        out.extend(own);
        out
    }

    /// Numbers each behind the byte of its unit.
    fn reals(v: &[f64]) -> Vec<u8> {
        v.iter()
            .flat_map(|v| [0x41].into_iter().chain(v.to_le_bytes()))
            .collect()
    }

    fn head(parent: u32, master: Option<(u32, u32)>, styles: [u32; 3]) -> Vec<u8> {
        let mut b = vec![0; 68];
        let (page, shape) = master.unwrap_or((NONE, NONE));
        for (at, v) in [
            (10, parent),
            (18, page),
            (26, shape),
            (34, styles[0]),
            (42, styles[1]),
            (50, styles[2]),
        ] {
            b[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }
        b
    }

    fn line(color: [u8; 4], pattern: u8) -> Vec<u8> {
        let mut b = reals(&[0.02]);
        b.push(0);
        b.extend(color);
        b.push(pattern);
        b.extend(reals(&[0.0]));
        b.extend([2, 0, 4, 0, 2]);
        b
    }

    fn fill(color: [u8; 4], index: u8) -> Vec<u8> {
        let mut b = vec![index];
        b.extend(color);
        b.extend([1, 0, 0, 0, 0, 1]);
        b.resize(61, 0);
        b
    }

    fn place(x: f64, y: f64, w: f64, h: f64) -> Vec<u8> {
        let mut b = reals(&[x, y, w, h, w / 2.0, h / 2.0, 0.0]);
        b.extend([0, 0]);
        b
    }

    /// A box, its corners from the end of the list first: the order says otherwise.
    fn square(level: u16, w: f64, h: f64) -> Vec<u8> {
        let mut out = chunk(GEOM_LIST, 1, level, &[], Some(&[0, 1, 2, 3, 4, 5]));
        out.extend(chunk(0x89, 0, level + 1, &[0, 1, 15], None));
        let mut rows: Vec<Vec<u8>> = [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h), (0.0, 0.0)]
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let kind = if i == 0 { 0x8A } else { 0x8B };
                chunk(kind, i as u32 + 1, level + 1, &reals(&[p.0, p.1]), None)
            })
            .collect();
        rows.reverse();
        out.extend(rows.concat());
        out
    }

    struct File {
        out: Vec<u8>,
    }

    impl File {
        /// Adds a stream and gives a pointer to it.
        fn put(&mut self, kind: u32, format: u16, data: &[u8]) -> Vec<u8> {
            let packed = format & 2 != 0;
            let b = if packed { pack(data) } else { data.to_vec() };
            let at = self.out.len() as u32;
            let mut p = Vec::new();
            for v in [kind, 7, at, b.len() as u32] {
                p.extend(v.to_le_bytes());
            }
            p.extend(format.to_le_bytes());
            self.out.extend(b);
            p
        }
    }

    /// A piece that is a table of pointers.
    fn table(all: &[Vec<u8>], order: &[u32]) -> Vec<u8> {
        let mut b = 8u32.to_le_bytes().to_vec();
        b.extend((order.len() as u32).to_le_bytes());
        b.extend((all.len() as u32).to_le_bytes());
        b.extend([0; 4]);
        b.extend(all.concat());
        b.extend(order.iter().flat_map(|i| i.to_le_bytes()));
        b
    }

    fn utf16(s: &str) -> Vec<u8> {
        s.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    /// Two pages, the second first; one master, a group and an instance with a look of its
    /// own for the master's text.
    fn drawing() -> Vec<u8> {
        let mut f = File {
            out: MAGIC_HEAD.to_vec(),
        };
        let mut colors = vec![0, 0, 3, 0];
        colors.extend([0, 0, 0, 0, 255, 255, 255, 0, 0, 128, 0, 0]);
        let colors = f.put(tree::COLORS, 0x40, &colors);
        let mut arial = vec![0; 4];
        arial.extend(utf16("Arial"));
        arial.resize(68, 0);
        let nothing = vec![0; 18];
        let font = f.put(FONT_FACE, 0x40, &arial);
        let faces = f.put(FONT_FACES, 0x50, &table(&[nothing.clone(), font], &[]));
        let name = |f: &mut File, s: &str| {
            let mut b = vec![1, 0, 0, 0];
            b.extend(utf16(s));
            b.extend([0, 0]);
            f.put(NAME2, 0x40, &b)
        };
        let all = ["Box", "Plan", "Back"].map(|n| name(&mut f, n));
        let names = f.put(NAMES, 0x50, &table(&all, &[]));

        let mut b = chunk(STYLES, NONE, 0, &[0; 28], Some(&[]));
        b.extend(chunk(
            STYLE_SHEET,
            0,
            1,
            &head(0, None, [NONE; 3]),
            Some(&[]),
        ));
        b.extend(chunk(0x68, 0, 2, &[], Some(&[])));
        b.extend(chunk(0x93, 0, 3, &[1, 1, 1, 0], None));
        b.extend(chunk(0x85, 1, 3, &line([0; 4], 1), None));
        b.extend(chunk(0x86, 2, 3, &fill([0; 4], 2), None));
        // Only for lines.
        b.extend(chunk(STYLE_SHEET, 1, 1, &head(0, None, [0; 3]), Some(&[])));
        b.extend(chunk(0x68, 0, 2, &[], Some(&[])));
        b.extend(chunk(0x93, 0, 3, &[1, 0, 0, 0], None));
        b.extend(chunk(0x85, 1, 3, &line([0, 0, 255, 0], 1), None));
        let styles = f.put(STYLES, 0xD2, &b);

        let page_sheet = || {
            let mut b = chunk(PAGE_SHEET, 0, 1, &head(0, None, [NONE; 3]), Some(&[]));
            b.extend(chunk(0x68, 0, 2, &[], Some(&[])));
            let page = reals(&[4.0, 3.0, 0.1, -0.1, 1.0, 1.0]);
            let mut page = chunk(0x92, 0, 3, &page, None);
            // Its own four bytes after it.
            page.extend([1; 4]);
            b.extend(page);
            b
        };
        let index = |name: u32, one: u32| {
            let mut b = vec![1, 0, 0, 0];
            for v in [name, name, one] {
                b.extend(v.to_le_bytes());
            }
            b.push(0);
            b
        };
        let mut b = chunk(STENCIL_PAGE, NONE, 0, &[0; 28], Some(&[]));
        b.extend(page_sheet());
        b.extend(chunk(SHAPE, 5, 1, &head(0, None, [0; 3]), Some(&[])));
        b.extend(chunk(0x9B, 0, 2, &place(0.5, 0.5, 1.0, 1.0), None));
        b.extend(square(2, 1.0, 1.0));
        let mut text = vec![0; 8];
        text.extend(utf16("Room \u{1e} is big\n"));
        b.extend(chunk(TEXT, 2, 2, &text, None));
        let master = f.put(STENCIL_PAGE, 0xD3, &b);
        let called = f.put(NAME_INDEX, 0x40, &index(0, 0));
        let stencils = f.put(STENCILS, 0x50, &table(&[master, called], &[]));

        let mut back = chunk(PAGE, NONE, 0, &[0; 28], Some(&[]));
        back[27..31].copy_from_slice(&NONE.to_le_bytes());
        back.extend(page_sheet());
        back.extend(chunk(SHAPE, 1, 1, &head(0, None, [0, 1, 0]), Some(&[])));
        back.extend(chunk(0x9B, 0, 2, &place(2.0, 0.5, 4.0, 1.0), None));
        back.extend(square(2, 4.0, 1.0));
        let back = f.put(PAGE, 0xD2, &back);

        let mut b = vec![0; 28];
        b[8..12].copy_from_slice(&0u32.to_le_bytes());
        let mut b = chunk(PAGE, NONE, 0, &b, Some(&[]));
        b.extend(page_sheet());
        // The group is over the box though it comes first.
        b.extend(chunk(SHAPE_LIST, 1, 2, &[], Some(&[1, 0])));
        for (i, id) in [(0u32, 2u32), (1, 9)] {
            let mut one = id.to_le_bytes().to_vec();
            one.extend(SHAPE.to_le_bytes());
            b.extend(chunk(SHAPE_ID, i, 3, &one, None));
        }
        b.extend(chunk(GROUP, 2, 1, &head(0, None, [0; 3]), Some(&[])));
        b.extend(chunk(0x9B, 0, 2, &place(1.0, 2.0, 1.0, 1.0), None));
        b.extend(chunk(SHAPE, 3, 1, &head(2, None, [0; 3]), Some(&[])));
        b.extend(chunk(0x9B, 0, 2, &place(0.5, 0.5, 0.5, 0.5), None));
        b.extend(chunk(0x86, 1, 2, &fill([255, 0, 0, 0], 0), None));
        b.extend(square(2, 0.5, 0.5));
        b.extend(chunk(
            SHAPE,
            9,
            1,
            &head(0, Some((0, 5)), [0; 3]),
            Some(&[]),
        ));
        b.extend(chunk(0x9B, 0, 2, &place(3.0, 2.0, 1.0, 1.0), None));
        let mut own = 5u32.to_le_bytes().to_vec();
        own.extend([1, 0, 0, 1, 2, 3, 0, 1, 0, 0, 0x10, 0x27, 0, 0x30]);
        own.extend(0.25f64.to_le_bytes());
        own.push(4);
        let mut rest = own.clone();
        rest[0] = 0;
        rest[11] = 2;
        b.extend(chunk(CHAR_LIST, 3, 2, &[], Some(&[0, 1])));
        b.extend(chunk(0x94, 0, 3, &own, None));
        b.extend(chunk(0x94, 1, 3, &rest, None));
        b.extend(chunk(FIELD_LIST, 4, 2, &[], Some(&[0])));
        let mut field = vec![0; 7];
        field.push(32);
        field.extend(12.5f64.to_le_bytes());
        field.extend([0xFF; 6]);
        let mut field = chunk(0xA1, 0, 3, &field, None);
        field.extend([0; 2]);
        b.extend(field);
        let front = f.put(PAGE, 0xD3, &b);
        let mut called = index(2, 0);
        called[0] = 2;
        called.extend(&index(1, 1)[4..]);
        let called = f.put(NAME_INDEX, 0x40, &called);
        let pages = f.put(PAGES, 0x50, &table(&[back, front, called], &[1, 0, 2]));

        let all = [colors, faces, names, styles, stencils, pages];
        let trailer = f.put(0x14, 0x50, &table(&all, &[]));
        f.out[0x24..0x24 + 18].copy_from_slice(&trailer);
        f.out
    }

    const MAGIC_HEAD: [u8; 0x40] = {
        let mut b = [0; 0x40];
        let mut i = 0;
        while i < tree::MAGIC.len() {
            b[i] = tree::MAGIC[i];
            i += 1;
        }
        b[0x1A] = 11;
        b
    };

    #[test]
    fn a_drawing_of_2003() {
        let d = crate::open_vsd(&drawing(), None).unwrap();
        // The background is under the page, not shown for itself.
        assert_eq!(d.facts.page_names, ["Plan"]);
        assert_eq!((d.facts.background_pages, d.facts.masters), (1, 1));
        let page = &d.pages[0];
        assert_eq!(page.size, (288.0, 216.0));
        let fills: Vec<_> = page
            .ops
            .iter()
            .filter_map(|o| match o {
                Op::Fill {
                    path,
                    paint: Paint::Solid(c),
                    ..
                } => {
                    use specular_drawpage::kurbo::Shape;
                    let b = path.bounding_box();
                    Some((b.x0.round(), b.y0.round(), b.width().round(), *c))
                }
                _ => None,
            })
            .collect();
        let green = [0, 128, 0, 255];
        assert_eq!(
            fills,
            [
                (0.0, 144.0, 288.0, green),
                (180.0, 36.0, 72.0, green),
                (54.0, 54.0, 36.0, [255, 0, 0, 255]),
            ]
        );
        // The style that is only for lines gives the background its line.
        let lines = page.ops.iter().filter_map(|o| match o {
            Op::Stroke {
                paint: Paint::Solid(c),
                ..
            } => Some(*c),
            _ => None,
        });
        assert_eq!(lines.take(1).collect::<Vec<_>>(), [[0, 0, 255, 255]]);
        // The master's words, in the looks of the instance, with its field.
        let text = page.ops.iter().find_map(|o| match o {
            Op::Text(t) => Some(t),
            _ => None,
        });
        let runs = &text.unwrap().paragraphs[0].runs;
        let runs: Vec<_> = runs
            .iter()
            .map(|r| (r.text.as_str(), r.bold, r.italic, r.size, r.color))
            .collect();
        let ink = [1, 2, 3, 255];
        assert_eq!(
            runs,
            [
                ("Room ", true, false, 18.0, ink),
                ("12.5", false, true, 18.0, ink),
                (" is big", false, true, 18.0, ink),
            ]
        );
    }

    #[test]
    fn hostile_files() {
        let whole = drawing();
        for n in (0..whole.len()).step_by(7) {
            let _ = crate::open_vsd(&whole[..n], None);
        }
        let mut seed = 5u32;
        for _ in 0..600 {
            let mut b = whole.clone();
            for _ in 0..4 {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                let at = 0x20 + (seed >> 8) as usize % (b.len() - 0x20);
                b[at] = (seed >> 3) as u8;
            }
            let _ = crate::open_vsd(&b, None);
        }
    }

    /// A list of Visio 5 holds its members itself.
    #[test]
    fn lists_of_visio_5() {
        let point = |x, y| reals(&[x, y]);
        let mut b = Vec::new();
        let mut at = Vec::new();
        // The last member stands first.
        for (kind, data) in [
            (0x8Bu16, point(2.0, 0.0)),
            (0x8A, point(1.0, 0.0)),
            (0x89, vec![1]),
        ] {
            b.resize(b.len().next_multiple_of(4), 0);
            at.push((kind, b.len() as u16));
            b.extend(data);
        }
        let end = b.len() as u16;
        at.reverse();
        for (kind, from) in &at {
            b.extend(kind.to_le_bytes());
            b.extend(from.to_le_bytes());
        }
        b.extend((at.len() as u16).to_le_bytes());
        b.extend(end.to_le_bytes());
        let mut f = File {
            out: MAGIC_HEAD.to_vec(),
        };
        f.out[0x1A] = 5;
        let mut chunk = Vec::new();
        for v in [GEOM_LIST as u16, 3, 1, 1] {
            chunk.extend(v.to_le_bytes());
        }
        chunk.extend((b.len() as u32).to_le_bytes());
        chunk.extend(b);
        let from = f.out.len() as u32;
        f.out.extend(&chunk);
        let mut p = vec![SHAPE as u8, 0, 0x80, 0, 0, 0, 0, 0];
        p.extend(from.to_le_bytes());
        p.extend((chunk.len() as u32).to_le_bytes());
        f.out[0x24..0x34].copy_from_slice(&p);
        let (ver, n) = tree::read(&f.out).unwrap();
        assert_eq!((ver, n.kind), (Version::V5, SHAPE));
        let list = n.all(GEOM_LIST).next().unwrap();
        let kinds: Vec<u32> = list.ordered().iter().map(|k| k.kind).collect();
        assert_eq!(kinds, [0x89, 0x8A, 0x8B]);
        assert_eq!(list.kids[2].f64(1), Some(2.0));
    }

    #[test]
    fn long_curves() {
        let mut b = vec![0x82; 16];
        b.extend(1.0f64.to_le_bytes());
        b.extend([3, 0, 1, 1, 2, 0, 0, 0]);
        for v in [1.0, 2.0, 0.0, 1.0, 3.0, 4.0, 0.5, 1.0] {
            b.extend(f64::to_le_bytes(v));
        }
        let n = Node {
            data: b,
            ..Node::default()
        };
        let all = points(&n).unwrap();
        assert_eq!(all[..5], [1.0, 3.0, 1.0, 1.0, 1.0]);
        assert_eq!(all.len(), 12);
        let f = [
            0x62, 1, 0, 0x62, 0, 0, 0x20, 0, 0, 0, 0, 0, 0, 0xF0, 0x3F, 0x81,
        ];
        assert_eq!(numbers(&f), [1.0, 0.0, 1.0]);
    }
}
