//! Kindle's KFX books (`.kfx`, format 10) as EPUB. Amazon publishes nothing about the format;
//! this is written from what books hold, and from the names boko (GPL-3.0-or-later,
//! https://github.com/zacharydenton/boko) gives the numbered symbols. None of its code is here.
//!
//! - A container (`CONT`): a header, the book's own symbols, an index, then the fragments the
//!   index names by type and name, each with a small header (`ENTY`). Fragments are binary Ion
//!   ([`super::ion`]); pictures and fonts are the plain files.
//! - The document data puts the sections in reading order. A section's page templates name the
//!   storyline with what is on them: text, containers, lists, tables, pictures, one in another.
//!   Texts lie in fragments of their own; spans of them have looks, links, ruby.
//! - Looks are lists of properties much like CSS, and become classes of one style sheet.
//! - Every element has a number. Links and contents point at a number and a character in it.
//!
//! Locked books are refused, whether the whole file is locked or a fragment in it.

use std::borrow::Cow;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write;
use std::rc::Rc;

use super::ion::{self, Value};
use super::{Builder, Meta, Toc, esc, image_type};
use crate::{DrmScheme, Error, MAX_TEXT_PART, Unshown};

/// What a locked book, or a locked part of one, starts with.
const LOCKED: &[u8] = b"\xeaDRMION\xee";

/// Values read from the fragments of a book.
const MAX_VALUES: usize = 4 << 20;
/// Elements a book may have, those shown again counted again.
const MAX_ITEMS: usize = 4 << 20;
/// What the looks of all elements may take to put together, in about a nanosecond each: one
/// element may be shown a million times, with a look made of many.
const MAX_LOOKS: u64 = 2_000_000_000;
/// Bytes of text, with its tags, in all sections of a book together.
const MAX_TEXT: usize = 128 << 20;
/// Elements inside elements.
const MAX_DEPTH: usize = 64;
/// Spans over one character.
const MAX_SPANS: usize = 32;
/// Names longer than this name nothing: they are compared and copied wherever they stand.
const LONGEST_NAME: usize = 1 << 12;

/// The numbers of the symbols that hold a book together. Those of the looks are in [`PROPS`].
mod sym {
    pub const NAME: u32 = 4;
    pub const IMPORTS: u32 = 6;
    pub const SYMBOLS: u32 = 7;
    pub const MAX_ID: u32 = 8;
    pub const LANGUAGE: u32 = 10;
    pub const FIXED_WIDTH: u32 = 66;
    pub const FIXED_HEIGHT: u32 = 67;
    pub const LIST_STYLE: u32 = 100;
    pub const LIST_START: u32 = 104;
    pub const PAGE_TEMPLATES: u32 = 141;
    pub const STYLE_EVENTS: u32 = 142;
    pub const OFFSET: u32 = 143;
    pub const LENGTH: u32 = 144;
    pub const CONTENT: u32 = 145;
    pub const CONTENT_LIST: u32 = 146;
    pub const COLUMN_SPAN: u32 = 148;
    pub const ROW_SPAN: u32 = 149;
    pub const HEADER: u32 = 151;
    pub const COLUMN_FORMAT: u32 = 152;
    pub const TITLE: u32 = 153;
    pub const DESCRIPTION: u32 = 154;
    pub const ID: u32 = 155;
    pub const LAYOUT: u32 = 156;
    pub const STYLE: u32 = 157;
    pub const PARENT_STYLE: u32 = 158;
    pub const TYPE: u32 = 159;
    pub const EXTERNAL_RESOURCE: u32 = 164;
    pub const LOCATION: u32 = 165;
    pub const READING_ORDERS: u32 = 169;
    pub const SECTIONS: u32 = 170;
    pub const RESOURCE_NAME: u32 = 175;
    pub const STORY_NAME: u32 = 176;
    pub const LINK_TO: u32 = 179;
    pub const POSITION: u32 = 183;
    pub const URI: u32 = 186;
    pub const DIRECTION: u32 = 192;
    pub const TOC: u32 = 212;
    pub const ISSUE_DATE: u32 = 219;
    pub const AUTHOR: u32 = 222;
    pub const ASIN: u32 = 224;
    pub const PUBLISHER: u32 = 232;
    pub const NAV_TYPE: u32 = 235;
    pub const PAGE_LIST: u32 = 237;
    pub const LANDMARK_TYPE: u32 = 238;
    pub const REPRESENTATION: u32 = 241;
    pub const LABEL: u32 = 244;
    pub const TARGET_POSITION: u32 = 246;
    pub const ENTRIES: u32 = 247;
    pub const PATH: u32 = 249;
    pub const SHAPE_LIST: u32 = 250;
    pub const METADATA: u32 = 258;
    pub const STORYLINE: u32 = 259;
    pub const SECTION: u32 = 260;
    pub const FONT: u32 = 262;
    pub const ANCHOR: u32 = 266;
    pub const TEXT: u32 = 269;
    pub const IMAGE: u32 = 271;
    pub const KVG: u32 = 272;
    pub const SHAPE: u32 = 273;
    pub const PLUGIN: u32 = 274;
    pub const LIST: u32 = 276;
    pub const LIST_ITEM: u32 = 277;
    pub const TABLE: u32 = 278;
    pub const TABLE_ROW: u32 = 279;
    pub const SIDEBAR: u32 = 280;
    pub const FOOTNOTE: u32 = 281;
    pub const INLINE: u32 = 283;
    pub const UNIT: u32 = 306;
    pub const VALUE: u32 = 307;
    pub const SCALE_FIT: u32 = 326;
    pub const NULL: u32 = 348;
    pub const RTL: u32 = 375;
    pub const BOOK_NAVIGATION: u32 = 389;
    pub const NAV_CONTAINER: u32 = 391;
    pub const NAV_CONTAINERS: u32 = 392;
    pub const INDEX: u32 = 403;
    pub const COMPRESSION: u32 = 410;
    pub const DRM_SCHEME: u32 = 411;
    pub const INDEX_AT: u32 = 413;
    pub const INDEX_LENGTH: u32 = 414;
    pub const SYMBOLS_AT: u32 = 415;
    pub const SYMBOLS_LENGTH: u32 = 416;
    pub const RAW_MEDIA: u32 = 417;
    pub const RAW_FONT: u32 = 418;
    pub const RESOURCE_WIDTH: u32 = 422;
    pub const RESOURCE_HEIGHT: u32 = 423;
    pub const COVER_IMAGE: u32 = 424;
    pub const PAGE_SPREAD: u32 = 437;
    pub const FACING_PAGE: u32 = 438;
    pub const ZOOM_TARGET: u32 = 439;
    pub const BODY: u32 = 454;
    pub const FOOTER: u32 = 455;
    pub const BOOK_METADATA: u32 = 490;
    pub const CATEGORIES: u32 = 491;
    pub const KEY: u32 = 492;
    pub const DOCUMENT_DATA: u32 = 538;
    pub const VERTICAL_LR: u32 = 558;
    pub const VERTICAL_RL: u32 = 559;
    pub const WRITING_MODE: u32 = 560;
    pub const ALT_TEXT: u32 = 584;
    pub const HORIZONTAL_RULE: u32 = 596;
    pub const RENDER: u32 = 601;
    pub const BLOCK: u32 = 602;
    pub const STRUCTURE: u32 = 608;
    pub const VARIANTS: u32 = 635;
    pub const TILES: u32 = 636;
    pub const PATH_BUNDLE: u32 = 692;
    pub const PATHS: u32 = 693;
    pub const RUBY_CONTENT: u32 = 756;
    pub const RUBY_NAME: u32 = 757;
    pub const RUBY_ID: u32 = 758;
    pub const RUBY_IDS: u32 = 759;
    pub const HEADING_LEVEL: u32 = 790;
    pub const HEADINGS: u32 = 798;
    pub const H1: u32 = 799;
    pub const H6: u32 = 804;
}

/// The Ion fragments that are read. The others are maps between positions, and records of how
/// the book was made.
const READ: &[u32] = &[
    sym::CONTENT,
    sym::STYLE,
    sym::EXTERNAL_RESOURCE,
    sym::METADATA,
    sym::STORYLINE,
    sym::SECTION,
    sym::FONT,
    sym::ANCHOR,
    sym::BOOK_NAVIGATION,
    sym::NAV_CONTAINER,
    sym::BOOK_METADATA,
    sym::DOCUMENT_DATA,
    sym::STRUCTURE,
    sym::PATH_BUNDLE,
    sym::RUBY_CONTENT,
];

fn u32le(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        d.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

fn u64le(d: &[u8], at: usize) -> Option<usize> {
    let b = d.get(at..at.checked_add(8)?)?.try_into().ok()?;
    usize::try_from(u64::from_le_bytes(b)).ok()
}

fn bad(m: &str) -> Error {
    Error::Damaged(format!("KFX {m}"))
}

fn too_much() -> Error {
    Error::TooLarge("more text than a book can have".into())
}

/// A KFX container, or one locked with DRM.
pub fn is_kfx(head: &[u8]) -> bool {
    matches!(head, [b'C', b'O', b'N', b'T', 1 | 2, 0, ..]) || head.starts_with(LOCKED)
}

/// What is in the container.
struct Kfx<'a> {
    /// The book's own symbols, and the number of the first.
    names: Vec<Cow<'a, str>>,
    first: u32,
    /// Ion fragments by type and name.
    parts: HashMap<u32, BTreeMap<String, Value<'a>>>,
    /// Pictures and fonts by name.
    raw: HashMap<String, &'a [u8]>,
    /// The sections as they lie in the file.
    sections: Vec<String>,
    unshown: Unshown,
}

impl<'a> Kfx<'a> {
    fn open(data: &'a [u8]) -> Result<Kfx<'a>, Error> {
        if data.starts_with(LOCKED) {
            return Err(Error::Drm(DrmScheme::Kindle));
        }
        if !is_kfx(data) {
            return Err(Error::NotEpub);
        }
        let mut left = MAX_VALUES;
        let short = || bad("header cut short");
        let at = |i| u32le(data, i).map(|n| n as usize).ok_or_else(short);
        let (head, info) = (at(6)?, at(10)?..at(10)?.saturating_add(at(14)?));
        let info = data.get(info).ok_or_else(short)?;
        let info = ion::read(info, &mut left).ok_or_else(|| bad("header not readable"))?;
        if info.int(sym::DRM_SCHEME).unwrap_or(0) != 0 {
            return Err(Error::Drm(DrmScheme::Kindle));
        }
        if info.int(sym::COMPRESSION).unwrap_or(0) != 0 {
            return Err(Error::Unsupported(
                "this Kindle KFX book is compressed in a way that is not known".into(),
            ));
        }
        let table = |from, len| {
            let get = |k| info.int(k).and_then(|n| usize::try_from(n).ok());
            data.get(get(from)?..)
                .map(|d| &d[..d.len().min(get(len).unwrap_or(0))])
        };
        let index = table(sym::INDEX_AT, sym::INDEX_LENGTH).ok_or_else(short)?;
        let own = table(sym::SYMBOLS_AT, sym::SYMBOLS_LENGTH).unwrap_or_default();
        let own = ion::read(own, &mut left).unwrap_or(Value::Other);
        let names = own.list(sym::SYMBOLS).iter();
        let names = names.map(|v| match v {
            Value::Str(s) => s.clone(),
            _ => Cow::Borrowed(""),
        });
        let mut k = Kfx {
            names: names.collect(),
            first: 0,
            parts: HashMap::new(),
            raw: HashMap::new(),
            sections: Vec::new(),
            unshown: Unshown::default(),
        };
        let entries = || {
            index.chunks_exact(24).filter_map(|e| {
                let (name, kind) = (u32le(e, 0)?, u32le(e, 4)?);
                Some((name, kind, u64le(e, 8)?, u64le(e, 16)?))
            })
        };
        // The book's symbols follow Ion's nine and the shared ones. Some programs count the
        // nine among the shared: the names of the fragments tell which it is.
        let shared = own.list(sym::IMPORTS).iter();
        let shared = shared.filter_map(|i| u32::try_from(i.int(sym::MAX_ID)?).ok());
        let shared = shared.fold(0, u32::saturating_add);
        let known = |first: u32| {
            let named = |n: &u32| (n.wrapping_sub(first) as usize) < k.names.len();
            entries().filter(|e| named(&e.0)).count()
        };
        let (all, fewer) = (shared.saturating_add(10), shared.saturating_add(1));
        k.first = if known(fewer) > known(all) {
            fewer
        } else {
            all
        };
        // Fragments that lie over one another again and again are no book's.
        let mut room = data.len().saturating_mul(2);
        for (name, kind, from, len) in entries() {
            let from = head.saturating_add(from);
            let whole = from.checked_add(len).is_some_and(|end| end <= data.len());
            k.unshown.truncated |= !whole;
            // Of a picture the beginning is something.
            let raw = matches!(kind, sym::RAW_MEDIA | sym::RAW_FONT);
            let Some(d) = data.get(from..).filter(|_| whole || raw) else {
                continue;
            };
            let d = &d[..d.len().min(len)];
            room = room
                .checked_sub(d.len())
                .ok_or_else(|| bad("fragments lie over one another"))?;
            let Some(d) = fragment(d, &mut left)? else {
                k.unshown.parts += usize::from(whole);
                continue;
            };
            let name = k.symbol(name).into_owned();
            if raw {
                k.raw.insert(name, d);
            } else if READ.contains(&kind) {
                let Some(v) = ion::read(d, &mut left) else {
                    k.unshown.parts += 1;
                    continue;
                };
                let same = k.parts.entry(kind).or_default().insert(name.clone(), v);
                if kind == sym::SECTION && same.is_none() {
                    k.sections.push(name);
                }
            }
        }
        Ok(k)
    }

    fn symbol(&self, n: u32) -> Cow<'_, str> {
        let own = n.checked_sub(self.first).and_then(|i| {
            let name = self.names.get(i as usize)?;
            (name.len() <= LONGEST_NAME).then_some(Cow::Borrowed(&**name))
        });
        own.unwrap_or_else(|| Cow::Owned(format!("${n}")))
    }

    /// The name a value is: things are named by symbols, and here and there by strings.
    fn name<'s>(&'s self, v: Option<&'s Value>) -> Cow<'s, str> {
        match v {
            Some(Value::Str(s)) if s.len() <= LONGEST_NAME => Cow::Borrowed(s),
            Some(Value::Sym(n)) => self.symbol(*n),
            _ => Cow::Borrowed(""),
        }
    }

    fn part(&self, kind: u32, name: Option<&Value>) -> Option<&Value<'a>> {
        self.parts.get(&kind)?.get(&*self.name(name))
    }

    /// The fragment there is one of.
    fn only(&self, kind: u32) -> &Value<'a> {
        let all = self.parts.get(&kind).and_then(|p| p.values().next());
        all.unwrap_or(&Value::Other)
    }

    /// What the book says of itself: by `key`, or in the field `old` of older books.
    fn said(&self, key: &str, old: u32) -> Vec<String> {
        let words = |v: &Value| match v {
            Value::Str(s) => Some(s.to_string()),
            Value::Sym(n) => Some(self.symbol(*n).into_owned()),
            Value::Int(n) => Some(n.to_string()),
            Value::Bool(b) => Some(u8::from(*b).to_string()),
            _ => None,
        };
        let all = self.only(sym::BOOK_METADATA).list(sym::CATEGORIES).iter();
        let all = all.flat_map(|c| c.list(sym::METADATA));
        let all = all.filter(|e| self.name(e.get(sym::KEY)) == key);
        let all = all.filter_map(|e| words(e.get(sym::VALUE)?));
        let mut seen = HashSet::new();
        let all = all.filter(|s| !s.trim().is_empty() && seen.insert(s.clone()));
        let mut out: Vec<String> = all.collect();
        if out.is_empty() {
            out.extend(self.only(sym::METADATA).get(old).and_then(words));
        }
        out
    }

    fn meta(&self) -> Meta {
        let first = |key, old| self.said(key, old).into_iter().next();
        let id = first("ASIN", sym::ASIN).or_else(|| first("book_id", sym::NULL));
        Meta {
            title: first("title", sym::TITLE).unwrap_or_default(),
            authors: self.said("author", sym::AUTHOR),
            publisher: first("publisher", sym::PUBLISHER),
            date: first("issue_date", sym::ISSUE_DATE),
            language: first("language", sym::LANGUAGE),
            description: first("description", sym::DESCRIPTION),
            identifier: id.or_else(|| first("asset_id", sym::NULL)),
            ..Meta::default()
        }
    }

    /// The names of the sections, first to last.
    fn order(&self) -> Vec<String> {
        for holder in [sym::DOCUMENT_DATA, sym::METADATA] {
            if let Some(o) = self.only(holder).list(sym::READING_ORDERS).first() {
                let all = o.list(sym::SECTIONS).iter();
                let mut seen = HashSet::new();
                return all
                    .map(|s| self.name(Some(s)).into_owned())
                    .filter(|s| seen.insert(s.clone()))
                    .collect();
            }
        }
        self.sections.clone()
    }

    /// The element itself, where another names it.
    fn actual<'s>(&'s self, v: &'s Value<'a>) -> Option<&'s Value<'a>> {
        match v {
            Value::Sym(_) => self.part(sym::STRUCTURE, Some(v)),
            v => Some(v),
        }
    }

    /// What is in an element: listed there, or in a storyline.
    fn kids<'s>(&'s self, v: &'s Value<'a>) -> &'s [Value<'a>] {
        let own = v.list(sym::CONTENT_LIST);
        match self.part(sym::STORYLINE, v.get(sym::STORY_NAME)) {
            Some(s) if own.is_empty() => s.list(sym::CONTENT_LIST),
            _ => own,
        }
    }

    fn text<'s>(&'s self, v: &'s Value<'a>) -> Option<&'s str> {
        if let Value::Str(s) = v {
            return Some(s);
        }
        let all = self.part(sym::CONTENT, v.get(sym::NAME))?;
        let n = usize::try_from(v.int(sym::INDEX)?).ok()?;
        match all.list(sym::CONTENT_LIST).get(n)? {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }

    /// Where the properties of an element are said, the nearest first.
    fn look<'s>(&'s self, v: &'s Value<'a>) -> Vec<&'s Value<'a>> {
        let mut all = vec![v];
        let mut next = v.get(sym::STYLE);
        while let Some(s) = self.part(sym::STYLE, next).filter(|_| all.len() < 8) {
            all.push(s);
            next = s.get(sym::PARENT_STYLE);
        }
        all
    }

    /// The file of a picture: the largest there is of it.
    fn media(&self, name: Option<&Value>) -> Option<&'a [u8]> {
        let main = self.part(sym::EXTERNAL_RESOURCE, name)?;
        let more = main.list(sym::VARIANTS).iter();
        let more = more.filter_map(|n| self.part(sym::EXTERNAL_RESOURCE, Some(n)));
        // Not those cut into tiles.
        let more = more.filter(|r| r.get(sym::TILES).is_none());
        let file = |r: &Value| {
            let size = |k| r.int(k).unwrap_or(0);
            let size = size(sym::RESOURCE_WIDTH).saturating_mul(size(sym::RESOURCE_HEIGHT));
            let d = self.raw.get(&*self.name(r.get(sym::LOCATION)))?;
            Some((size, *d))
        };
        // Of equals the last one is taken.
        let all = more.chain([main]).filter_map(file);
        all.max_by_key(|f| f.0).map(|f| f.1)
    }
}

/// What is in a fragment (after its header); `None` when it can't be read.
fn fragment<'a>(d: &'a [u8], left: &mut usize) -> Result<Option<&'a [u8]>, Error> {
    let locked = Err(Error::Drm(DrmScheme::Kindle));
    let head = u32le(d, 6).filter(|_| d.starts_with(b"ENTY"));
    let Some((info, body)) = head.and_then(|h| d.split_at_checked(h as usize)) else {
        return Ok(None);
    };
    let info = info.get(10..).and_then(|i| ion::read(i, left));
    let says = |k| info.as_ref().and_then(|i| i.int(k)).unwrap_or(0);
    if says(sym::DRM_SCHEME) != 0 || body.starts_with(LOCKED) {
        return locked;
    }
    Ok((says(sym::COMPRESSION) == 0).then_some(body))
}

/// Kinds of properties: how their values are written in CSS.
#[derive(Clone, Copy)]
enum Kind {
    Length,
    Word,
    /// A colour, and the property with its opacity.
    Color(u32),
}

/// Properties by the number of their name. Borders, lines on text and fonts are put together
/// from several, see [`Writer::css`].
const PROPS: &[(u32, &str, Kind)] = {
    use Kind::{Color, Length, Word};
    &[
        (12, "font-style", Word),
        (13, "font-weight", Word),
        (15, "font-stretch", Word),
        (16, "font-size", Length),
        (583, "font-variant", Word),
        (19, "color", Color(20)),
        (21, "background-color", Color(22)),
        (70, "background-color", Color(72)),
        (31, "vertical-align", Length),
        (44, "vertical-align", Word),
        (633, "vertical-align", Word),
        (32, "letter-spacing", Length),
        (33, "word-spacing", Length),
        (34, "text-align", Word),
        (35, "text-align-last", Word),
        (36, "text-indent", Length),
        (41, "text-transform", Word),
        (42, "line-height", Length),
        (45, "white-space", Word),
        (716, "white-space", Word),
        (569, "word-break", Word),
        (127, "hyphens", Word),
        (46, "margin", Length),
        (47, "margin-top", Length),
        (48, "margin-left", Length),
        (49, "margin-bottom", Length),
        (50, "margin-right", Length),
        (51, "padding", Length),
        (52, "padding-top", Length),
        (53, "padding-left", Length),
        (54, "padding-bottom", Length),
        (55, "padding-right", Length),
        (56, "width", Length),
        (57, "height", Length),
        (62, "min-height", Length),
        (63, "min-width", Length),
        (64, "max-height", Length),
        (65, "max-width", Length),
        (546, "box-sizing", Word),
        (183, "position", Word),
        (58, "top", Length),
        (59, "left", Length),
        (60, "bottom", Length),
        (61, "right", Length),
        (140, "float", Word),
        (628, "clear", Word),
        (68, "visibility", Word),
        (133, "break-after", Word),
        (134, "break-before", Word),
        (788, "break-after", Word),
        (789, "break-before", Word),
        (135, "break-inside", Word),
        (541, "border-radius", Length),
        (459, "border-top-left-radius", Length),
        (460, "border-top-right-radius", Length),
        (461, "border-bottom-left-radius", Length),
        (462, "border-bottom-right-radius", Length),
        (150, "border-collapse", Word),
        (100, "list-style-type", Word),
        (551, "list-style-position", Word),
        (112, "column-count", Word),
        (113, "column-gap", Length),
        (192, "direction", Word),
        (682, "direction", Word),
        (674, "unicode-bidi", Word),
        (560, "writing-mode", Word),
        (706, "text-orientation", Word),
        (707, "text-combine-upright", Word),
        (717, "text-emphasis-style", Word),
        (718, "text-emphasis-color", Color(0)),
    ]
};

/// The word CSS has for a value of the property `of`.
fn word(of: u32, v: &Value) -> Option<Cow<'static, str>> {
    let n = match v {
        Value::Sym(n) => *n,
        Value::Bool(b) => {
            let w = match (of, b) {
                (45, true) => "nowrap",
                (68, false) => "hidden",
                (150, true) => "collapse",
                (150, false) => "separate",
                _ => return None,
            };
            return Some(w.into());
        }
        // Weights, and numbers of columns.
        Value::Int(n) if matches!(of, 13 | 112) => return Some(n.to_string().into()),
        _ => return None,
    };
    let w = match (of, n) {
        (546, 378) => "border-box",
        (546, _) => return None,
        (133 | 134 | 788 | 789, 352) => "page",
        // Floats to the top or the middle of a page have no counterpart.
        (140, 58 | 60 | 320) => return None,
        (_, 58) => "top",
        (_, 59) => "left",
        (_, 60) => "bottom",
        (_, 61) => "right",
        (633, 320) => "middle",
        (_, 320) => "center",
        (_, 321) => "justify",
        (_, 324) => "absolute",
        (_, 340) => "disc",
        (_, 341) => "square",
        (_, 342) => "circle",
        (_, 343) => "decimal",
        (_, 344) => "lower-roman",
        (_, 345) => "upper-roman",
        (_, 346) => "lower-alpha",
        (_, 347) => "upper-alpha",
        (_, 349) => "none",
        (44, 350) => "baseline",
        (_, 350) => "normal",
        (_, 353) => "avoid",
        (_, 355) => "100",
        (_, 356) => "200",
        (_, 357) => "300",
        (_, 358) => "400",
        (_, 359) => "500",
        (_, 360) => "600",
        (_, 361) => "bold",
        (_, 362) => "800",
        (_, 363 | 364) => "900",
        (_, 365) => "condensed",
        (_, 366) => "semi-condensed",
        (_, 367) => "semi-expanded",
        (_, 368) => "expanded",
        (_, 369) => "small-caps",
        (_, 370) => "super",
        (_, 371) => "sub",
        (_, 372) => "uppercase",
        (_, 373) => "lowercase",
        (_, 374) => "capitalize",
        (_, 375) => "rtl",
        (_, 376) => "ltr",
        (_, 381) => "oblique",
        (_, 382) => "italic",
        (_, 383) => "auto",
        (_, 384) => "manual",
        (_, 421) => "both",
        (_, 488) => "relative",
        (_, 552) => "inside",
        (_, 553) => "outside",
        (_, 557) => "horizontal-tb",
        (_, 558) => "vertical-lr",
        (_, 559) => "vertical-rl",
        (_, 561) => "all-small-caps",
        (_, 570) => "break-all",
        (_, 573) => "all",
        (_, 675) => "embed",
        (_, 676) => "isolate",
        (_, 677) => "bidi-override",
        (_, 678) => "isolate-override",
        (_, 679) => "plaintext",
        (_, 680) => "start",
        (_, 681) => "end",
        (_, 715) => "nowrap",
        (_, 724) => "filled",
        (_, 725) => "open",
        (_, 726) => "filled dot",
        (_, 727) => "open dot",
        (_, 728) => "filled circle",
        (_, 729) => "open circle",
        (_, 730) => "filled double-circle",
        (_, 731) => "open double-circle",
        (_, 732) => "filled triangle",
        (_, 733) => "open triangle",
        (_, 734) => "filled sesame",
        (_, 735) => "open sesame",
        (_, 736) => "cjk-ideographic",
        (_, 737) => "cjk-earthly-branch",
        (_, 738) => "cjk-heavenly-stem",
        (_, 739) => "hiragana",
        (_, 740) => "hiragana-iroha",
        (_, 741) => "katakana",
        (_, 742) => "katakana-iroha",
        (_, 743) => "japanese-formal",
        (_, 744) => "japanese-informal",
        (_, 745) => "simp-chinese-informal",
        (_, 746) => "simp-chinese-formal",
        (_, 747) => "trad-chinese-informal",
        (_, 748) => "trad-chinese-formal",
        (_, 778) => "sideways",
        (_, 779) => "upright",
        (_, 791) => "lower-greek",
        (_, 793) => "lower-armenian",
        (_, 794) => "upper-armenian",
        (_, 795) => "georgian",
        (_, 796) => "decimal-leading-zero",
        _ => return None,
    };
    Some(w.into())
}

/// A number as CSS and SVG write it. One of three hundred digits is no size of anything.
fn number(n: f64) -> String {
    let n = if n.is_nan() { 0.0 } else { n.clamp(-1e9, 1e9) };
    let s = format!("{n:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

/// A length of the property `of`.
fn length(of: u32, v: &Value) -> Option<String> {
    const LINE_HEIGHT: u32 = 42;
    let unit = v.sym(sym::UNIT);
    let n = v.get(sym::VALUE).unwrap_or(v).num()?;
    let (n, unit) = match unit {
        // A line as high as the font wants it, 1.2 em for most.
        Some(310) if of == LINE_HEIGHT && (n - 1.0).abs() < 1e-3 => return Some("normal".into()),
        Some(310) if of == LINE_HEIGHT => (n * 1.2, ""),
        Some(308) if of == LINE_HEIGHT => (n, ""),
        Some(310) => (n * 1.2, "em"),
        Some(308) => (n, "em"),
        Some(309) => (n, "ex"),
        Some(311) => (n, "vw"),
        Some(312) => (n, "vh"),
        Some(313) => (n, "vmin"),
        Some(314) => (n, "%"),
        Some(315) => (n, "cm"),
        Some(316) => (n, "mm"),
        Some(317) => (n, "in"),
        // A pixel is written as 0.45 points.
        Some(318) if ((n / 0.225).round() * 0.225 - n).abs() < 1e-6 => (n / 0.45, "px"),
        Some(318) => (n, "pt"),
        Some(319) | None => (n, "px"),
        Some(505) => (n, "rem"),
        Some(506) => (n, "ch"),
        Some(507) => (n, "vmax"),
        Some(_) => return None,
    };
    Some(number(n) + unit)
}

/// `0xAARRGGBB`, times an opacity.
fn color(v: &Value, opacity: Option<f64>) -> Option<String> {
    let Value::Int(n) = v else { return None };
    let [a, r, g, b] = u32::try_from(*n).ok()?.to_be_bytes();
    let a = f64::from(a) / 255.0 * opacity.unwrap_or(1.0).clamp(0.0, 1.0);
    Some(if a >= 1.0 {
        format!("#{r:02x}{g:02x}{b:02x}")
    } else {
        format!("rgba({r},{g},{b},{})", number(a))
    })
}

fn prop<'s, 'a>(look: &[&'s Value<'a>], id: u32) -> Option<&'s Value<'a>> {
    look.iter().find_map(|l| l.get(id))
}

fn prop_sym(look: &[&Value], id: u32) -> Option<u32> {
    match prop(look, id)? {
        Value::Sym(n) => Some(*n),
        _ => None,
    }
}

/// Font names: a list as in CSS, without quotes.
fn families(s: &str) -> String {
    const GENERIC: &[&str] = &["serif", "sans-serif", "monospace", "cursive", "fantasy"];
    let clean = |f: &str| f.replace(['\'', '"', '\\', ';', '{', '}', '<', '\n', '\r'], "");
    let all = s.split(',').filter(|f| f.len() < 100);
    let all = all.map(|f| clean(f).trim().to_owned());
    // "default" is the reader's own font.
    let all = all.filter(|f| !f.is_empty() && !f.eq_ignore_ascii_case("default"));
    let all = all.map(
        |f| match GENERIC.iter().find(|g| f.eq_ignore_ascii_case(g)) {
            Some(g) => (*g).to_owned(),
            None => format!("'{f}'"),
        },
    );
    all.take(16).collect::<Vec<_>>().join(",")
}

/// The properties a picture on a line of its own leaves to that line.
const LINE: &[u32] = &[
    34, 35, 36, 46, 47, 48, 49, 50, 133, 134, 135, 628, 788, 789, BOX_ALIGN,
];
const BOX_ALIGN: u32 = 580;

#[derive(Clone, Copy, PartialEq)]
enum Of {
    All,
    /// The line a picture is on, and the picture in it.
    Line,
    Picture,
}

/// A page of the book: a section, or half of a spread.
struct Page<'k, 'a> {
    item: &'k Value<'a>,
    /// Its own size in pixels.
    size: Option<(f64, f64)>,
    side: Option<&'static str>,
}

/// Text, or a picture or the like between it, which counts as one character.
enum Piece<'k, 'a> {
    Text(&'k str),
    Thing(&'k Value<'a>),
}

/// Something over a stretch of text. Many share an address or a ruby text, so neither is
/// copied before it is written.
struct Span<'k> {
    from: usize,
    to: usize,
    /// How it looks, as attributes.
    looks: String,
    link: Option<Rc<str>>,
    ruby: Option<&'k str>,
}

impl Span<'_> {
    fn open(&self, out: &mut String) {
        // The page is given up at the next `Writer::spend`.
        if out.len() as u64 > MAX_TEXT_PART {
            return;
        }
        let looks = &self.looks;
        let _ = match (&self.ruby, &self.link) {
            (Some(_), _) => write!(out, "<ruby>"),
            (_, Some(to)) => write!(out, "<a href=\"{to}\"{looks}>"),
            _ => write!(out, "<span{looks}>"),
        };
    }

    /// Ends the element, at the end of the span or where it goes on in another.
    fn close(&self, whole: bool, out: &mut String) {
        if out.len() as u64 > MAX_TEXT_PART {
            return;
        }
        let _ = match (self.ruby, &self.link) {
            (Some(text), _) if whole => write!(out, "<rt>{}</rt></ruby>", esc(text)),
            (Some(_), _) => write!(out, "</ruby>"),
            (_, Some(_)) => write!(out, "</a>"),
            _ => write!(out, "</span>"),
        };
    }
}

/// The spans of a text, put one inside the other, and the places in it links point at.
struct Spans<'k> {
    all: Vec<Span<'k>>,
    next: usize,
    open: Vec<usize>,
    places: std::vec::IntoIter<(usize, String)>,
}

impl Spans<'_> {
    /// What is to be written before the character `at`.
    fn turn(&mut self, at: usize, out: &mut String) {
        let ends = self.open.iter().position(|&s| self.all[s].to <= at);
        if let Some(i) = ends {
            // Those inside one that ends go on after it.
            let inside = self.open.split_off(i);
            for &s in inside.iter().rev() {
                let s = &self.all[s];
                s.close(s.to <= at, out);
            }
            for s in inside.into_iter().filter(|&s| self.all[s].to > at) {
                self.all[s].open(out);
                self.open.push(s);
            }
        }
        while let Some((_, id)) = self.places.as_slice().first().filter(|p| p.0 <= at) {
            let _ = write!(out, "<span id=\"{id}\"></span>");
            self.places.next();
        }
        while let Some(s) = self.all.get(self.next).filter(|s| s.from <= at) {
            if s.to > at && self.open.len() < MAX_SPANS {
                s.open(out);
                self.open.push(self.next);
            }
            self.next += 1;
        }
    }

    fn in_link(&self) -> bool {
        self.open.iter().any(|&s| self.all[s].link.is_some())
    }
}

/// The name of the character `offset` in the element `id`.
fn mark(id: i64, offset: usize) -> String {
    match offset {
        0 => format!("e{id}"),
        n => format!("e{id}-{n}"),
    }
}

fn push_text(out: &mut String, s: &str) {
    let mut rest = s;
    while let Some((line, more)) = rest.split_once(['\n', '\u{2028}', '\u{2029}']) {
        out.push_str(&esc(line));
        out.push_str("<br/>");
        rest = more;
    }
    out.push_str(&esc(rest));
}

/// The first `n` characters of `s`, and the others.
fn split_chars(s: &str, n: usize) -> (&str, &str) {
    s.split_at(s.char_indices().nth(n).map_or(s.len(), |c| c.0))
}

struct Writer<'k, 'a> {
    k: &'k Kfx<'a>,
    b: Builder,
    /// The body of the page being written.
    out: String,
    /// The page every element is on, and whether characters of it can be told apart.
    places: HashMap<i64, (usize, bool)>,
    /// The characters links and contents point at, by element, until they are written.
    marks: HashMap<i64, BTreeSet<usize>>,
    /// Where the named links go, as it is written.
    links: HashMap<String, Rc<str>>,
    /// Elements that are headings, and how high.
    headings: HashMap<i64, u32>,
    classes: HashMap<String, usize>,
    css: String,
    pictures: HashMap<String, String>,
    /// Ruby texts by the name of their list and their number.
    ruby: HashMap<(&'k str, i64), &'k str>,
    /// Bytes in the navigation document.
    nav: usize,
    /// Inside a link.
    linked: bool,
    /// The page is this one picture, of this size.
    fit: Option<(f64, f64)>,
    /// Elements that may still be looked at: one that contains itself has no end.
    left: usize,
    /// What is left of [`MAX_LOOKS`].
    looks: u64,
    depth: usize,
    lost: usize,
}

type Done = Result<(), Error>;

/// Looks elements have in browsers and not on a Kindle, where all is said.
const BASE: &str = "body{margin:0}\n\
p,h1,h2,h3,h4,h5,h6,ul,ol{margin:0}\n\
h1,h2,h3,h4,h5,h6{font-size:1em;font-weight:normal;font-weight:inherit}\n\
img,svg{max-width:100%}\n\
td{padding:0}\n";

impl<'k, 'a> Writer<'k, 'a> {
    /// Counts what is looked at and written.
    fn spend(&mut self, n: usize) -> Done {
        let left = self.left.checked_sub(n);
        match left.filter(|_| self.out.len() as u64 <= MAX_TEXT_PART) {
            Some(left) => self.left = left,
            None => return Err(too_much()),
        }
        Ok(())
    }

    fn spend_on_looks(&mut self, work: usize) -> Done {
        let left = self.looks.checked_sub(work as u64);
        self.looks = left.ok_or_else(too_much)?;
        Ok(())
    }

    /// The pages of a section's template: itself, or the two of a spread.
    fn pages(
        &mut self,
        item: &'k Value<'a>,
        side: Option<&'static str>,
        depth: usize,
        out: &mut Vec<Page<'k, 'a>>,
    ) -> Done {
        self.spend(1)?;
        let layout = item.sym(sym::LAYOUT);
        if matches!(layout, Some(sym::PAGE_SPREAD | sym::FACING_PAGE)) && depth < 4 {
            let mut sides = ["page-spread-left", "page-spread-right"];
            if self.b.rtl {
                sides.reverse();
            }
            let k = self.k;
            for (page, side) in k.kids(item).iter().zip(sides.iter().cycle()) {
                match k.actual(page) {
                    Some(p) => self.pages(p, Some(side), depth + 1, out)?,
                    None => {
                        self.spend(1)?;
                        self.lost += 1;
                    }
                }
            }
            return Ok(());
        }
        let of = |k| item.get(k).and_then(Value::num).filter(|n| *n >= 1.0);
        let size = of(sym::FIXED_WIDTH).zip(of(sym::FIXED_HEIGHT));
        let size = size.filter(|_| layout == Some(sym::SCALE_FIT) || side.is_some());
        out.push(Page { item, size, side });
        Ok(())
    }

    /// Whether the page is one picture.
    fn is_picture(&self, item: &'k Value<'a>) -> bool {
        let mut item = item;
        for _ in 0..MAX_DEPTH {
            if item.sym(sym::TYPE) == Some(sym::IMAGE) {
                return true;
            }
            let kids = self.k.kids(item).iter().filter_map(|c| self.k.actual(c));
            let mut kids = kids.filter(|c| c.sym(sym::TYPE) != Some(sym::ZOOM_TARGET));
            match (kids.next(), kids.next()) {
                (Some(one), None) if item.get(sym::CONTENT).is_none() => item = one,
                _ => return false,
            }
        }
        false
    }

    /// Notes which page the elements are on.
    fn locate(&mut self, v: &'k Value<'a>, page: usize, depth: usize) -> Done {
        self.spend(1)?;
        let Some(v) = self.k.actual(v).filter(|_| depth <= MAX_DEPTH) else {
            return Ok(());
        };
        let kids = self.k.kids(v);
        if let Some(id) = v.int(sym::ID) {
            let text = |k: &Value| matches!(k, Value::Str(_));
            let run = v.get(sym::CONTENT).is_some() || kids.iter().any(text);
            self.places.entry(id).or_insert((page, run));
        }
        for c in kids {
            self.locate(c, page, depth + 1)?;
        }
        Ok(())
    }

    /// The address of a position, which gets a name.
    fn aim(&mut self, at: Option<&Value>) -> Option<String> {
        let id = at?.int(sym::ID)?;
        let &(page, run) = self.places.get(&id)?;
        let offset = at?.int(sym::OFFSET).filter(|_| run);
        let offset = offset.and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
        self.marks.entry(id).or_default().insert(offset);
        Some(format!("p{page}.xhtml#{}", mark(id, offset)))
    }

    /// The lists of the book's navigation, with what they are of.
    fn navigation(&self) -> Vec<(u32, &'k [Value<'a>])> {
        let mut out = Vec::new();
        let k = self.k;
        for all in k.parts.get(&sym::BOOK_NAVIGATION).into_iter().flatten() {
            let orders = match all.1 {
                Value::List(l) => l,
                one => std::slice::from_ref(one),
            };
            for c in orders.iter().flat_map(|o| o.list(sym::NAV_CONTAINERS)) {
                let c = match c {
                    Value::Sym(_) => k.part(sym::NAV_CONTAINER, Some(c)),
                    c => Some(c),
                };
                if let Some(c) = c
                    && let Some(kind) = c.sym(sym::NAV_TYPE)
                {
                    out.push((kind, c.list(sym::ENTRIES)));
                }
            }
        }
        out
    }

    /// Whether there is room for an entry of the navigation document: nothing at all is
    /// read of one that is too long.
    fn listed(&mut self, title: &str, href: &str) -> bool {
        const ROOM: usize = MAX_TEXT_PART as usize - 1024;
        self.nav += title.len() + href.len() + 48;
        if self.nav <= ROOM {
            self.nav += esc(title).len().saturating_sub(title.len());
        }
        self.lost += usize::from(self.nav > ROOM);
        self.nav <= ROOM
    }

    fn contents(&mut self, all: &'k [Value<'a>], depth: u32, out: &mut Vec<Toc>) -> Done {
        for e in all {
            self.spend(1)?;
            let title = e.get(sym::REPRESENTATION).and_then(|r| r.get(sym::LABEL));
            let title = match title {
                Some(Value::Str(s)) => &**s,
                _ => "",
            };
            let href = self.aim(e.get(sym::TARGET_POSITION)).unwrap_or_default();
            let said = !title.trim().is_empty() || !href.is_empty();
            if said && self.listed(title, &href) {
                let title = title.to_owned();
                out.push(Toc { title, href, depth });
            }
            self.contents(e.list(sym::ENTRIES), depth + 1, out)?;
        }
        Ok(())
    }

    fn note_headings(&mut self, all: &'k [Value<'a>], above: Option<u32>) -> Done {
        for e in all {
            self.spend(1)?;
            let own = e.sym(sym::LANDMARK_TYPE);
            let own = own.filter(|n| (sym::H1..=sym::H6).contains(n));
            let level = own.map(|n| n - sym::H1 + 1).or(above);
            let at = e.get(sym::TARGET_POSITION);
            if let Some(level) = level
                && let Some(id) = at.and_then(|a| a.int(sym::ID))
            {
                self.headings.insert(id, level);
            }
            self.note_headings(e.list(sym::ENTRIES), level)?;
        }
        Ok(())
    }

    /// The class that has these declarations, as an attribute.
    fn class(&mut self, css: &str) -> String {
        if css.is_empty() {
            return String::new();
        }
        let n = match self.classes.get(css) {
            Some(n) => *n,
            // Nothing at all is read of a sheet that is too long.
            None if (self.css.len() + css.len() + 64) as u64 > MAX_TEXT_PART => {
                self.lost += 1;
                return String::new();
            }
            None => {
                let n = self.classes.len();
                let _ = writeln!(self.css, ".s{n}{{{css}}}");
                self.classes.insert(css.to_owned(), n);
                n
            }
        };
        format!(" class=\"s{n}\"")
    }

    fn css(&mut self, look: &[&'k Value<'a>], of: Of) -> Result<String, Error> {
        let here = |id: u32| match of {
            Of::All => true,
            Of::Line => LINE.contains(&id),
            Of::Picture => !LINE.contains(&id),
        };
        let fields = look.iter().map(|l| match l {
            Value::Struct(f) => f.len(),
            _ => 0,
        });
        self.spend_on_looks(look.len() * 150 + fields.sum::<usize>() * 5)?;
        let mut css = String::new();
        for &(id, name, kind) in PROPS {
            let Some(v) = prop(look, id).filter(|_| here(id)) else {
                continue;
            };
            let v = match kind {
                Kind::Length => length(id, v).map(Cow::Owned),
                Kind::Word => word(id, v),
                Kind::Color(o) => color(v, prop(look, o).and_then(Value::num)).map(Cow::Owned),
            };
            if let Some(v) = v {
                let _ = write!(css, "{name}:{v};");
            }
        }
        self.spend_on_looks(css.len() * 15)?;
        // Where a box narrower than its line is.
        let (left, right) = match prop_sym(look, BOX_ALIGN) {
            Some(320) => (true, true),
            Some(61 | 681) => (true, false),
            _ => (false, false),
        };
        if of == Of::Line {
            css.push_str(match (left, right) {
                (true, true) => "text-align:center;",
                (true, false) => "text-align:right;",
                _ => "",
            });
            if prop(look, 36).is_none() {
                css.push_str("text-indent:0;");
            }
            return Ok(css);
        }
        if of == Of::All {
            for (auto, id, name) in [(left, 48, "margin-left"), (right, 50, "margin-right")] {
                if auto && prop(look, id).is_none() {
                    let _ = write!(css, "{name}:auto;");
                }
            }
        }
        if let Some(Value::Str(f)) = prop(look, 11) {
            self.spend(f.len() / 256)?;
            let f = families(f);
            if !f.is_empty() {
                let _ = write!(css, "font-family:{f};");
            }
        }
        let mut lines = String::new();
        for (id, name) in [(23, "underline"), (27, "line-through"), (554, "overline")] {
            match prop_sym(look, id) {
                Some(349) if lines.is_empty() => lines.push_str("none"),
                Some(328..=331) => {
                    lines = format!("{} {name}", lines.trim_start_matches("none"));
                }
                _ => {}
            }
        }
        if !lines.is_empty() {
            let _ = write!(css, "text-decoration:{};", lines.trim());
        }
        // Style, colour and weight of the borders: of one side, or of all.
        let side = |i: u32| {
            let get = |all: u32| prop(look, all + i).or_else(|| prop(look, all));
            let style = match get(88) {
                Some(Value::Sym(n)) => match n {
                    328 => "solid",
                    329 | 332 | 333 => "double",
                    330 => "dashed",
                    331 => "dotted",
                    334 => "groove",
                    335 => "ridge",
                    336 => "inset",
                    337 => "outset",
                    _ => "none",
                },
                _ => return None,
            };
            let width = get(93).and_then(|v| length(93, v));
            let color = get(83).and_then(|v| color(v, None));
            let all = [width, Some(style.to_owned()), color];
            Some(all.into_iter().flatten().collect::<Vec<_>>().join(" "))
        };
        let sides = [1, 2, 3, 4].map(side);
        if let [Some(a), rest @ ..] = &sides
            && rest.iter().all(|s| s.as_ref() == Some(a))
        {
            let _ = write!(css, "border:{a};");
        } else {
            for (s, name) in sides.iter().zip(["top", "left", "bottom", "right"]) {
                if let Some(s) = s {
                    let _ = write!(css, "border-{name}:{s};");
                }
            }
        }
        let gaps = [457, 456].map(|id| prop(look, id).and_then(|v| length(id, v)));
        if let [Some(x), Some(y)] = gaps {
            let _ = write!(css, "border-spacing:{x} {y};");
        }
        if let Some(name) = prop(look, 479) {
            let path = self.picture(Some(name))?;
            let _ = write!(css, "background-image:url({path});");
            let _ = match prop_sym(look, 484) {
                Some(485) => write!(css, "background-repeat:repeat-x;"),
                Some(486) => write!(css, "background-repeat:repeat-y;"),
                Some(487) => write!(css, "background-repeat:no-repeat;"),
                _ => Ok(()),
            };
            for (x, y, name) in [(480, 481, "position"), (482, 483, "size")] {
                let [x, y] = [x, y].map(|id| {
                    let v = prop(look, id)?;
                    length(id, v).map(Cow::Owned).or_else(|| word(id, v))
                });
                if let (Some(x), Some(y)) = (x, y) {
                    let _ = write!(css, "background-{name}:{x} {y};");
                }
            }
        }
        Ok(css)
    }

    /// The path of a picture, which goes into the book. One that isn't there has a path all
    /// the same: what shows the page finds nothing, and says so.
    fn picture(&mut self, name: Option<&Value>) -> Result<String, Error> {
        let key = self.k.name(name).into_owned();
        if let Some(p) = self.pictures.get(&key) {
            return Ok(p.clone());
        }
        let mut path = format!("img/{}", self.pictures.len());
        if let Some(d) = self.k.media(name) {
            // Browsers don't know JPEG XR: it is read as PNG.
            let kind = image_type(d).or_else(|| is_jxr(d).then_some(("image/png", "png")));
            if let Some((mime, ext)) = kind {
                path = format!("{path}.{ext}");
                self.b.add(&path, mime, d.to_vec(), false)?;
            }
        }
        self.pictures.insert(key, path.clone());
        Ok(path)
    }

    /// The name of an element links point at, as an attribute.
    fn id(&mut self, v: &Value) -> String {
        let id = v.int(sym::ID).unwrap_or(0);
        match self.marks.get_mut(&id).map(|m| m.remove(&0)) {
            Some(true) => format!(" id=\"{}\"", mark(id, 0)),
            _ => String::new(),
        }
    }

    fn language(look: &[&Value]) -> String {
        match prop(look, sym::LANGUAGE) {
            Some(Value::Str(l)) if l.len() < 40 => format!(" xml:lang=\"{}\"", esc(l)),
            _ => String::new(),
        }
    }

    /// Where an element leads.
    fn link(&self, v: &Value) -> Option<Rc<str>> {
        let to = v.get(sym::LINK_TO).filter(|_| !self.linked);
        self.links.get(&*self.k.name(Some(to?))).cloned()
    }

    /// An element and what is in it.
    fn item(&mut self, v: &'k Value<'a>, inline: bool) -> Done {
        self.spend(1)?;
        let actual = self.k.actual(v).filter(|_| self.depth < MAX_DEPTH);
        let Some(v) = actual else {
            self.lost += 1;
            return Ok(());
        };
        self.depth += 1;
        let done = self.element(v, inline);
        self.depth -= 1;
        done
    }

    fn element(&mut self, v: &'k Value<'a>, inline: bool) -> Done {
        if let Value::Str(s) = v {
            push_text(&mut self.out, s);
            return Ok(());
        }
        let inline = match v.sym(sym::RENDER) {
            Some(sym::INLINE) => true,
            Some(sym::BLOCK) => false,
            _ => inline,
        };
        let count = |k| v.int(k).filter(|n| (1..=10_000).contains(n));
        match v.sym(sym::TYPE).unwrap_or(0) {
            // Where a tap shows a part of the page larger: nothing that isn't there already.
            sym::ZOOM_TARGET => Ok(()),
            sym::IMAGE => self.image(v, inline),
            sym::KVG => self.drawing(v),
            sym::PLUGIN => {
                // Sounds, videos, slide shows: counted by who shows the page.
                self.out.push_str("<audio></audio>");
                Ok(())
            }
            sym::HORIZONTAL_RULE => {
                let look = self.k.look(v);
                let mut css = self.css(&look, Of::All)?;
                if css.contains("border") {
                    css.insert_str(0, "border:0;");
                }
                let tag = format!("<hr{}{}/>", self.id(v), self.class(&css));
                self.out.push_str(&tag);
                Ok(())
            }
            sym::TABLE => self.table(v),
            sym::HEADER => self.block("thead", v, ""),
            sym::BODY => self.block("tbody", v, ""),
            sym::FOOTER => self.block("tfoot", v, ""),
            sym::TABLE_ROW => self.row(v),
            sym::LIST => {
                let bullets = matches!(
                    prop_sym(&self.k.look(v), sym::LIST_STYLE),
                    None | Some(340..=342 | 349)
                );
                let start = v.int(sym::LIST_START).map(|n| format!(" start=\"{n}\""));
                match bullets {
                    true => self.block("ul", v, ""),
                    false => self.block("ol", v, &start.unwrap_or_default()),
                }
            }
            sym::LIST_ITEM => {
                let n = v.int(sym::LIST_START).map(|n| format!(" value=\"{n}\""));
                self.block("li", v, &n.unwrap_or_default())
            }
            sym::SIDEBAR | sym::FOOTNOTE => self.block("aside", v, ""),
            sym::TEXT if inline => self.block("span", v, ""),
            sym::TEXT => {
                let level = count(sym::HEADING_LEVEL).map(|n| n as u32);
                let level = level.or_else(|| self.headings.get(&v.int(sym::ID)?).copied());
                let tag = match level.map(|n| n.clamp(1, 6)) {
                    _ if self.has_blocks(v) => "div",
                    None => "p",
                    Some(1) => "h1",
                    Some(2) => "h2",
                    Some(3) => "h3",
                    Some(4) => "h4",
                    Some(5) => "h5",
                    Some(_) => "h6",
                };
                self.block(tag, v, "")
            }
            _ if inline => self.block("span", v, " style=\"display:inline-block\""),
            _ => self.block("div", v, ""),
        }
    }

    /// Whether an element has others that are on lines of their own.
    fn has_blocks(&self, v: &'k Value<'a>) -> bool {
        let kids = self.k.kids(v);
        let own_line = |k: &Value<'a>| {
            let k = self.k.actual(k).unwrap_or(k);
            k.sym(sym::RENDER) != Some(sym::INLINE) && !is_drawn(k)
        };
        !kids.iter().any(|k| matches!(k, Value::Str(_))) && kids.iter().any(own_line)
    }

    fn block(&mut self, tag: &str, v: &'k Value<'a>, more: &str) -> Done {
        let look = self.k.look(v);
        let mut css = self.css(&look, Of::All)?;
        // Spaces are kept on a Kindle.
        let text = v.get(sym::CONTENT).and_then(|c| self.k.text(c));
        if text.is_some_and(|t| t.starts_with(' ') || t.contains("  ") || t.contains('\t')) {
            css.push_str("white-space:pre-wrap;");
        }
        let (id, class) = (self.id(v), self.class(&css));
        let lang = Self::language(&look);
        let _ = write!(self.out, "<{tag}{id}{class}{lang}{more}>");
        let listed = matches!(tag, "ul" | "ol" | "thead" | "tbody" | "tfoot");
        let link = self.link(v).filter(|_| !listed);
        if let Some(to) = &link {
            let _ = write!(self.out, "<a href=\"{to}\">");
            self.linked = true;
        }
        self.inside(v)?;
        if link.is_some() {
            self.out.push_str("</a>");
            self.linked = false;
        }
        let _ = write!(self.out, "</{tag}>");
        Ok(())
    }

    fn inside(&mut self, v: &'k Value<'a>) -> Done {
        let kids = self.k.kids(v);
        if kids.is_empty() && v.get(sym::STORY_NAME).is_some() {
            let story = self.k.part(sym::STORYLINE, v.get(sym::STORY_NAME));
            self.lost += usize::from(story.is_none());
        }
        // Text by itself, and text with pictures or the like in it.
        if let Some(c) = v.get(sym::CONTENT) {
            match self.k.text(c) {
                Some(s) => self.run(v, vec![Piece::Text(s)])?,
                None => self.lost += 1,
            }
        }
        if kids.iter().any(|k| matches!(k, Value::Str(_))) {
            self.spend(kids.len() / 8)?;
            let all = kids.iter().map(|k| match k {
                Value::Str(s) => Piece::Text(s),
                k => Piece::Thing(k),
            });
            return self.run(v, all.collect());
        }
        let in_text = v.sym(sym::TYPE) == Some(sym::TEXT);
        for k in kids {
            let drawn = in_text && self.k.actual(k).is_some_and(is_drawn);
            self.item(k, drawn)?;
        }
        Ok(())
    }

    /// Text, and what lies between it, with the spans over it.
    fn run(&mut self, v: &'k Value<'a>, all: Vec<Piece<'k, 'a>>) -> Done {
        let id = v.int(sym::ID).unwrap_or(0);
        let places = self.marks.get_mut(&id).map(std::mem::take);
        let places = places.unwrap_or_default().into_iter();
        let places: Vec<_> = places.map(|n| (n, mark(id, n))).collect();
        let spans = self.spans(v)?;
        let mut cuts: Vec<usize> = spans.iter().flat_map(|s| [s.from, s.to]).collect();
        cuts.extend(places.iter().map(|p| p.0));
        cuts.sort_unstable();
        let mut cuts = cuts.into_iter().peekable();
        let mut spans = Spans {
            all: spans,
            next: 0,
            open: Vec::new(),
            places: places.into_iter(),
        };
        let outer = self.linked;
        let mut at = 0;
        for piece in all {
            let mut rest = match piece {
                Piece::Text(s) => s,
                Piece::Thing(v) => {
                    spans.turn(at, &mut self.out);
                    self.linked = outer || spans.in_link();
                    self.item(v, true)?;
                    self.linked = outer;
                    at += 1;
                    continue;
                }
            };
            while !rest.is_empty() {
                self.spend(0)?;
                spans.turn(at, &mut self.out);
                while cuts.next_if(|c| *c <= at).is_some() {}
                let n = cuts.peek().map_or(usize::MAX, |c| c - at);
                let (now, later) = split_chars(rest, n);
                push_text(&mut self.out, now);
                at += now.chars().count();
                rest = later;
            }
        }
        spans.turn(usize::MAX, &mut self.out);
        self.spend(0)
    }

    /// The spans over the text of `v`, the outer ones first.
    fn spans(&mut self, v: &'k Value<'a>) -> Result<Vec<Span<'k>>, Error> {
        let mut out = Vec::new();
        for e in v.list(sym::STYLE_EVENTS) {
            self.spend(1)?;
            let at = |e: &Value, k| usize::try_from(e.int(k).unwrap_or(0)).unwrap_or(0);
            let from = at(e, sym::OFFSET);
            let to = from.saturating_add(at(e, sym::LENGTH));
            let look = self.k.look(e);
            let css = self.css(&look, Of::All)?;
            let looks = self.class(&css) + &Self::language(&look);
            let link = self.link(e);
            if link.is_some() || !looks.is_empty() {
                out.push(Span {
                    from,
                    to,
                    looks,
                    link,
                    ruby: None,
                });
            }
            // One ruby text for all of it, or several for parts.
            let ruby = e.get(sym::RUBY_NAME).map(|n| self.k.name(Some(n)));
            let parts = match e.list(sym::RUBY_IDS) {
                [] => std::slice::from_ref(e),
                parts => parts,
            };
            for p in parts {
                let Some(name) = &ruby else { break };
                self.spend(1)?;
                let text = p.int(sym::RUBY_ID);
                let text = text.and_then(|n| self.ruby.get(&(&**name, n)));
                let Some(&text) = text else {
                    self.lost += 1;
                    continue;
                };
                let (from, to) = match std::ptr::eq(p, e) {
                    true => (from, to),
                    false => {
                        let from = from.saturating_add(at(p, sym::OFFSET));
                        (from, from.saturating_add(at(p, sym::LENGTH)))
                    }
                };
                out.push(Span {
                    from,
                    to,
                    looks: String::new(),
                    link: None,
                    ruby: Some(text),
                });
            }
        }
        // Large first letters, over as many lines.
        let look = self.k.look(v);
        let count = |id| prop(&look, id).and_then(Value::num);
        if let (Some(lines), Some(to)) = (count(125), count(126))
            && (2.0..=20.0).contains(&lines)
            && (1.0..=100.0).contains(&to)
        {
            // A capital is about 0.7 em high.
            let size = (lines - 1.0) * 1.2 / 0.7 + 1.0;
            let css = format!(
                "float:left;font-size:{}em;line-height:{};padding-right:0.05em;",
                number(size),
                number(lines * 1.2 / size)
            );
            out.push(Span {
                from: 0,
                to: to as usize,
                looks: self.class(&css),
                link: None,
                ruby: None,
            });
        }
        out.sort_by_key(|s| (s.from, Reverse(s.to)));
        Ok(out)
    }

    fn image(&mut self, v: &'k Value<'a>, inline: bool) -> Done {
        let look = self.k.look(v);
        let src = self.picture(v.get(sym::RESOURCE_NAME))?;
        let alt = match v.get(sym::ALT_TEXT) {
            Some(Value::Str(s)) => esc(s),
            _ => String::new(),
        };
        let float = matches!(prop_sym(&look, 140), Some(59 | 61));
        let placed = prop_sym(&look, sym::POSITION) == Some(324);
        let on_line = !(inline || float || placed || self.fit.is_some());
        let css = match self.fit {
            Some((w, h)) => format!(
                "display:block;width:{}px;height:{}px;object-fit:contain;",
                number(w),
                number(h)
            ),
            None => self.css(&look, if on_line { Of::Picture } else { Of::All })?,
        };
        let (id, class) = (self.id(v), self.class(&css));
        let link = self.link(v);
        if on_line {
            let line = self.css(&look, Of::Line)?;
            let line = self.class(&line);
            let _ = write!(self.out, "<div{id}{line}>");
        }
        if let Some(to) = &link {
            let _ = write!(self.out, "<a href=\"{to}\">");
        }
        let id = if on_line { "" } else { &id };
        let _ = write!(self.out, "<img{id}{class} src=\"{src}\" alt=\"{alt}\"/>");
        self.out.push_str(link.map_or("", |_| "</a>"));
        self.out.push_str(if on_line { "</div>" } else { "" });
        Ok(())
    }

    fn table(&mut self, v: &'k Value<'a>) -> Done {
        let look = self.k.look(v);
        let css = self.css(&look, Of::All)?;
        let (id, class) = (self.id(v), self.class(&css));
        let _ = write!(self.out, "<table{id}{class}>");
        let columns = v.list(sym::COLUMN_FORMAT);
        if !columns.is_empty() {
            self.out.push_str("<colgroup>");
            for c in columns.iter().take(1000) {
                self.spend(1)?;
                let css = self.css(&self.k.look(c), Of::All)?;
                let class = self.class(&css);
                let span = c.int(118).filter(|n| (2..=1000).contains(n));
                let span = span.map(|n| format!(" span=\"{n}\"")).unwrap_or_default();
                let _ = write!(self.out, "<col{class}{span}/>");
            }
            self.out.push_str("</colgroup>");
        }
        self.inside(v)?;
        self.out.push_str("</table>");
        Ok(())
    }

    /// A row: whatever is in it is a cell.
    fn row(&mut self, v: &'k Value<'a>) -> Done {
        let css = self.css(&self.k.look(v), Of::All)?;
        let (id, class) = (self.id(v), self.class(&css));
        let _ = write!(self.out, "<tr{id}{class}>");
        for c in self.k.kids(v) {
            self.spend(1)?;
            let Some(cell) = self.k.actual(c) else {
                self.lost += 1;
                continue;
            };
            let mut spans = String::new();
            for (id, name) in [(sym::COLUMN_SPAN, "colspan"), (sym::ROW_SPAN, "rowspan")] {
                let n = prop(&self.k.look(cell), id).and_then(Value::num);
                if let Some(n) = n.filter(|n| (2.0..=1000.0).contains(n)) {
                    let _ = write!(spans, " {name}=\"{}\"", n as u32);
                }
            }
            if matches!(cell.sym(sym::TYPE), Some(sym::TEXT | 270)) {
                self.depth += 1;
                self.block("td", cell, &spans)?;
                self.depth -= 1;
            } else {
                let _ = write!(self.out, "<td{spans}>");
                self.item(cell, false)?;
                self.out.push_str("</td>");
            }
        }
        self.out.push_str("</tr>");
        Ok(())
    }

    /// A drawing of paths (formulas, mostly) as SVG.
    fn drawing(&mut self, v: &'k Value<'a>) -> Done {
        let of = |k| v.get(k).and_then(Value::num).filter(|n| *n > 0.0);
        let size = of(sym::FIXED_WIDTH).zip(of(sym::FIXED_HEIGHT));
        let Some((w, h)) = size else {
            self.lost += 1;
            return Ok(());
        };
        let css = self.css(&self.k.look(v), Of::All)?;
        let (id, class) = (self.id(v), self.class(&css));
        let _ = write!(
            self.out,
            "<svg xmlns=\"http://www.w3.org/2000/svg\"{id}{class} viewBox=\"0 0 {} {}\">",
            number(w),
            number(h)
        );
        for s in v.list(sym::SHAPE_LIST) {
            self.spend(1)?;
            let path = match s.get(sym::PATH) {
                Some(Value::List(p)) => Some(&p[..]),
                Some(at) => {
                    let all = self.k.part(sym::PATH_BUNDLE, at.get(sym::NAME));
                    let n = at.int(sym::INDEX).and_then(|n| usize::try_from(n).ok());
                    match all.zip(n).and_then(|(a, n)| a.list(sym::PATHS).get(n)) {
                        Some(Value::List(p)) => Some(&p[..]),
                        _ => None,
                    }
                }
                None => None,
            };
            let path = path.filter(|_| s.sym(sym::TYPE) == Some(sym::SHAPE));
            self.spend(path.map_or(0, <[_]>::len) / 16)?;
            let Some(d) = path.and_then(outline) else {
                self.lost += 1;
                continue;
            };
            let _ = write!(self.out, "<path d=\"{d}\"");
            let m = s.list(98).iter().take(7).filter_map(Value::num);
            let m: Vec<_> = m.collect();
            if let [a, c, b, d, e, f] = m[..] {
                // Rows first, unlike SVG.
                let m = [a, b, c, d, e, f].map(number).join(" ");
                let _ = write!(self.out, " transform=\"matrix({m})\"");
            }
            for (id, name) in [(70, "fill"), (75, "stroke")] {
                if let Some(c) = s.get(id).and_then(|c| color(c, None)) {
                    let _ = write!(self.out, " {name}=\"{c}\"");
                }
            }
            if let Some(n) = s.get(76).and_then(Value::num) {
                let _ = write!(self.out, " stroke-width=\"{}\"", number(n));
            }
            self.out.push_str("/>");
        }
        self.out.push_str("</svg>");
        Ok(())
    }

    /// The fonts in the book, for the style sheet.
    fn fonts(&mut self) -> Done {
        let mut files: HashMap<&str, String> = HashMap::new();
        let k = self.k;
        for f in k.parts.get(&sym::FONT).into_iter().flat_map(|p| p.values()) {
            let file = k.raw.get_key_value(&*k.name(f.get(sym::LOCATION)));
            let ext = file.and_then(|(_, d)| match d.get(..4)? {
                b"OTTO" => Some("otf"),
                b"\0\x01\0\0" | b"true" => Some("ttf"),
                b"wOFF" => Some("woff"),
                b"wOF2" => Some("woff2"),
                _ => None,
            });
            let (Some(Value::Str(family)), Some((name, d)), Some(ext)) = (f.get(11), file, ext)
            else {
                self.lost += 1;
                continue;
            };
            if !files.contains_key(&**name) {
                let path = format!("font/{}.{ext}", files.len());
                self.b
                    .add(&path, &format!("font/{ext}"), d.to_vec(), false)?;
                files.insert(name, path);
            }
            let family = families(family);
            let _ = write!(self.css, "@font-face{{font-family:{family};");
            for (id, name) in [(12, "style"), (13, "weight"), (15, "stretch")] {
                if let Some(w) = f.get(id).and_then(|v| word(id, v)) {
                    let _ = write!(self.css, "font-{name}:{w};");
                }
            }
            let _ = writeln!(self.css, "src:url({})}}", files[&**name]);
        }
        Ok(())
    }

    fn write(mut self) -> Result<(Vec<u8>, Unshown), Error> {
        let k = self.k;
        let data = k.only(sym::DOCUMENT_DATA);
        let mode = data.sym(sym::WRITING_MODE);
        self.b.meta = k.meta();
        self.b.rtl = data.sym(sym::DIRECTION) == Some(sym::RTL) || mode == Some(sym::VERTICAL_RL);
        if let Some(m @ (sym::VERTICAL_LR | sym::VERTICAL_RL)) = mode {
            let m = word(sym::WRITING_MODE, &Value::Sym(m)).unwrap_or_default();
            let _ = writeln!(self.css, "html{{writing-mode:{m}}}");
        }
        let mut pages = Vec::new();
        for name in k.order() {
            let sections = k.parts.get(&sym::SECTION);
            let Some(s) = sections.and_then(|s| s.get(&name)) else {
                self.lost += 1;
                continue;
            };
            // Templates for this or that screen may show the same story.
            let mut told = HashSet::new();
            for t in s.list(sym::PAGE_TEMPLATES) {
                let story = t.get(sym::STORY_NAME);
                if story.is_none() || told.insert(k.name(story)) {
                    self.pages(t, None, 0, &mut pages)?;
                }
            }
        }
        if pages.is_empty() {
            return Err(match k.unshown.truncated {
                true => bad("book cut short before its text"),
                false => Error::NoPages,
            });
        }
        self.b.fixed = pages.iter().all(|p| p.size.is_some());
        for (i, p) in pages.iter().enumerate() {
            self.locate(p.item, i, 0)?;
        }
        for (name, a) in k.parts.get(&sym::ANCHOR).into_iter().flatten() {
            let to = match a.get(sym::URI) {
                Some(Value::Str(uri)) => Some(uri.to_string()),
                _ => self.aim(a.get(sym::POSITION)),
            };
            if let Some(to) = to {
                self.links.insert(name.clone(), esc(&to).into());
            }
        }
        for (kind, entries) in self.navigation() {
            let mut all = Vec::new();
            match kind {
                sym::TOC | sym::PAGE_LIST => self.contents(entries, 0, &mut all)?,
                sym::HEADINGS => self.note_headings(entries, None)?,
                _ => {}
            }
            match kind {
                sym::TOC => self.b.toc.append(&mut all),
                _ => self.b.page_list.append(&mut all),
            }
        }
        if let Some(c) = k.said("cover_image", sym::COVER_IMAGE).pop() {
            let path = self.picture(Some(&Value::Str(c.into())))?;
            self.b.set_cover(&path);
        }
        self.fonts()?;
        for (name, r) in k.parts.get(&sym::RUBY_CONTENT).into_iter().flatten() {
            for t in r.list(sym::CONTENT_LIST) {
                let text = t.get(sym::CONTENT).and_then(|c| k.text(c));
                if let Some((n, text)) = t.int(sym::RUBY_ID).zip(text) {
                    self.ruby.insert((name, n), text);
                }
            }
        }
        self.left = MAX_ITEMS;
        let mut written = 0;
        for (i, p) in pages.iter().enumerate() {
            self.out = String::new();
            self.fit = p.size.filter(|_| self.is_picture(p.item));
            self.block("div", p.item, "")?;
            let mut view = String::new();
            let mut body = String::new();
            if let Some((w, h)) = p.size {
                let (w, h) = (number(w), number(h));
                view = format!("<meta name=\"viewport\" content=\"width={w}, height={h}\"/>");
                body = format!(" style=\"position:relative;width:{w}px;height:{h}px\"");
            }
            let title = esc(&self.b.meta.title);
            let lang = self.b.meta.language.as_deref().map(esc).unwrap_or_default();
            let doc = format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xml:lang=\"{lang}\"><head><title>{title}</title>{view}<link rel=\"stylesheet\" type=\"text/css\" href=\"style.css\"/></head><body{body}>{}</body></html>\n",
                self.out
            );
            let fixed = p.size.is_some() && !self.b.fixed;
            let fixed = fixed.then_some("rendition:layout-pre-paginated");
            let says: Vec<_> = p.side.into_iter().chain(fixed).collect();
            let path = format!("p{i}.xhtml");
            let kind = "application/xhtml+xml";
            // Many sections can show the same long text.
            written += doc.len();
            if written > MAX_TEXT {
                return Err(too_much());
            }
            self.b
                .add_as(&path, kind, doc.into_bytes(), Some(says.join(" ")))?;
        }
        let css = std::mem::take(&mut self.css);
        self.b
            .add("style.css", "text/css", css.into_bytes(), false)?;
        let mut unshown = k.unshown;
        unshown.parts += self.lost;
        Ok((self.b.finish(), unshown))
    }
}

fn is_drawn(v: &Value) -> bool {
    matches!(v.sym(sym::TYPE), Some(sym::IMAGE | sym::KVG))
}

/// SVG path data from numbers: each step's kind, then its coordinates.
fn outline(path: &[Value]) -> Option<String> {
    let mut n = path.iter().map(Value::num);
    let mut d = String::new();
    while let Some(step) = n.next() {
        let step = step?;
        let steps = [('M', 2), ('L', 2), ('Q', 4), ('C', 6), ('Z', 0)];
        let (c, count) = steps.iter().zip(0..).find(|s| f64::from(s.1) == step)?.0;
        d.push(*c);
        for i in 0..*count {
            d.push_str(if i > 0 { " " } else { "" });
            d.push_str(&number(n.next()??));
        }
    }
    Some(d)
}

/// Converts a KFX book to an EPUB package, and says what of it is not in there.
pub fn to_epub(data: &[u8]) -> Result<(Vec<u8>, Unshown), Error> {
    let k = Kfx::open(data)?;
    let w = Writer {
        k: &k,
        b: Builder::default(),
        out: String::new(),
        places: HashMap::new(),
        marks: HashMap::new(),
        links: HashMap::new(),
        headings: HashMap::new(),
        classes: HashMap::new(),
        css: BASE.into(),
        pictures: HashMap::new(),
        ruby: HashMap::new(),
        nav: 0,
        linked: false,
        fit: None,
        left: MAX_ITEMS,
        looks: MAX_LOOKS,
        depth: 0,
        lost: 0,
    };
    w.write()
}

pub(crate) fn is_jxr(d: &[u8]) -> bool {
    d.starts_with(b"II\xBC\x01")
}

/// A JPEG XR picture as PNG, if it has eight bits a channel.
pub(crate) fn jxr_to_png(d: &[u8]) -> Option<Vec<u8>> {
    use specular_jxr::{Kind, Pixels};
    use specular_png::ColorType as Png;
    let i = specular_jxr::decode(d, &Default::default()).ok()?;
    let kind = match (i.kind, i.alpha) {
        (Kind::Gray, false) => Png::Gray,
        (Kind::Gray, true) => Png::GrayAlpha,
        (Kind::Rgb, false) => Png::Rgb,
        (Kind::Rgb, true) => Png::Rgba,
        (Kind::Cmyk, _) => return None,
    };
    match &i.pixels {
        Pixels::U8(p) if !i.premultiplied => specular_png::encode(i.width, i.height, kind, p).ok(),
        _ => None,
    }
}
