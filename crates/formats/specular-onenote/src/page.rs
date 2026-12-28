//! Turns the objects of one page into HTML: where things stand, the outlines with their
//! paragraphs, tables, pictures and attached files. [MS-ONE] 2.2.
//!
//! Every object is written once. That is how it is in sound files, and it ends circles and
//! keeps a small file from describing an endless page.

use std::collections::{HashMap, HashSet};
use std::fmt::Write;

use crate::bytes::{units, words};
use crate::html::{FARTHEST, Pt, clip, colour, escape, escaped, web};
use crate::ink::{Bounds, Pens};
use crate::list::Lists;
use crate::look::{Look, Style, style};
use crate::names::{kind, prop};
use crate::store::{File, Id, Props, Space};
use crate::{Missing, Page, Picture};

/// Lengths are stored in half inches.
pub const HALF_INCH: f64 = 36.0;

/// Outlines, elements, tables and cells inside one another.
const DEEPEST: u32 = 64;

/// The HTML of a section may have this many bytes; no browser lays out more.
const MOST_HTML: usize = 256 << 20;

/// Where text that has no place of its own starts: below the title.
const BODY_TOP: f64 = 2.4 * HALF_INCH;
const BODY_LEFT: f64 = HALF_INCH;

/// What the pages of a section share.
pub struct Shared<'a> {
    pub pictures: Vec<Picture<'a>>,
    /// Pictures by where their data lies: copies of one picture are kept once.
    known: HashMap<(usize, usize), usize>,
    pub missing: Missing,
    /// Bytes of properties that may still be read.
    budget: usize,
    /// Bytes of the titles of missing pages that may still be kept.
    titles: usize,
    written: usize,
}

impl Shared<'_> {
    /// For a file with `len` bytes. Styles and tags are read again on every page, so more than
    /// the file's own length is normal.
    pub fn new(len: usize) -> Self {
        Self {
            pictures: Vec::new(),
            known: HashMap::new(),
            missing: Missing::default(),
            budget: len.saturating_mul(8).max(1 << 20),
            titles: len.max(1 << 20),
            written: 0,
        }
    }

    /// Counts a page that the file doesn't have.
    pub fn lost_page(&mut self, title: &str) {
        let left = self.titles.checked_sub(title.len());
        self.titles = left.unwrap_or(0);
        // The number of them stays right.
        let title = left.map_or("", |_| title);
        self.missing.pages.push(title.to_owned());
    }
}

/// How much room something takes, in points. Only the browser knows how wide text is; this is
/// a guess from the kinds of its characters.
#[derive(Clone, Copy, Default, Debug)]
pub struct Room {
    pub w: f64,
    pub h: f64,
}

impl Room {
    fn below(&mut self, other: Room) {
        self.w = self.w.max(other.w);
        self.h += other.h;
    }
}

/// The outline or cell being written.
pub struct Flow {
    /// How far each level is moved in from the one before, by level.
    indents: Vec<f64>,
    /// Added to that below an outermost element with a number: its level has no indent for the
    /// number to stand in.
    shift: f64,
    /// Between numbers and text, in half inches.
    gap: f64,
    lists: Lists,
    pub width: f64,
    in_cell: bool,
    pub rtl: bool,
}

impl Flow {
    fn new(p: &Props, width: f64, in_cell: bool, rtl: bool) -> Self {
        // A count in a byte that is padded to four, then one number per level. The one for
        // level 0 has no meaning.
        let indents = p
            .bytes(prop::INDENTS)
            .and_then(|b| b.get(4..))
            .unwrap_or(&[]);
        let mut indents: Vec<f64> = words(indents)
            .map(|w| f64::from(f32::from_bits(w)))
            .map(|v| if (0.0..=20.0).contains(&v) { v } else { 0.0 })
            .take(32)
            .collect();
        if indents.len() < 3 {
            indents = vec![0.0, 0.0, 0.75];
        }
        Self {
            indents,
            shift: 0.0,
            gap: gap(p).unwrap_or(0.2),
            lists: Lists::default(),
            width,
            in_cell,
            rtl,
        }
    }

    fn indent(&self, level: u32) -> f64 {
        let last = self.indents.last().copied().unwrap_or(0.0);
        let level = level.min(100) as usize;
        let known: f64 = self.indents.iter().take(level + 1).skip(1).sum();
        let deeper = (level + 1).saturating_sub(self.indents.len());
        (known + deeper as f64 * last) * HALF_INCH + self.shift
    }
}

/// Something with a place of its own on the page.
struct Placed {
    x: f64,
    y: f64,
    room: Room,
    behind: bool,
    html: String,
}

pub struct Writer<'w, 'a> {
    pub space: &'w Space<'a>,
    pub shared: &'w mut Shared<'a>,
    seen: HashSet<Id>,
    styles: HashMap<Id, Style<'a>>,
    pub pens: Pens,
    /// Collects the text of the title.
    pub heard: Option<String>,
}

impl<'w, 'a> Writer<'w, 'a> {
    pub fn new(space: &'w Space<'a>, shared: &'w mut Shared<'a>) -> Self {
        Self {
            space,
            shared,
            seen: HashSet::new(),
            styles: HashMap::new(),
            pens: Pens::new(),
            heard: None,
        }
    }

    pub fn damage(&mut self) {
        let n = &mut self.shared.missing.damaged;
        *n = n.saturating_add(1);
    }

    pub fn unknown(&mut self, what: u32) {
        let kinds = &mut self.shared.missing.unknown;
        if kinds.len() < 64 && !kinds.contains(&what) {
            kinds.push(what);
        }
    }

    /// Whether the limit on HTML is reached.
    pub fn full(&mut self, out: &str) -> bool {
        let full = self.shared.written + out.len() > MOST_HTML;
        if full {
            self.damage();
        }
        full
    }

    /// An object that may be used in many places: a style, a tag, a container.
    pub fn look_up(&mut self, id: Id) -> Option<(u32, Props<'a>)> {
        let object = self.space.objects.get(&id);
        let left = object.and_then(|o| self.shared.budget.checked_sub(o.data.len()));
        let (Some(object), Some(left)) = (object, left) else {
            self.damage();
            return None;
        };
        self.shared.budget = left;
        Some((object.kind, object.props()))
    }

    /// An object that is part of the page in one place.
    pub fn node(&mut self, id: Option<Id>) -> Option<(u32, Props<'a>)> {
        match id.filter(|id| self.seen.insert(*id)) {
            Some(id) => self.look_up(id),
            None => {
                self.damage();
                None
            }
        }
    }

    pub fn style(&mut self, id: Id) -> Style<'a> {
        if let Some(s) = self.styles.get(&id) {
            return s.clone();
        }
        let s = self
            .look_up(id)
            .map_or_else(|| Style::from([]), |(_, p)| style(&p));
        self.styles.insert(id, s.clone());
        s
    }

    /// Writes the page the space holds.
    pub fn page(&mut self) -> Option<Page> {
        let (mut what, mut p) = self.node(self.space.roots.get(&1).copied())?;
        if what != kind::PAGE {
            (what, p) = self.node(p.object(prop::CONTENT))?;
        }
        if what != kind::PAGE {
            self.damage();
            return None;
        }
        let rtl = p.flag(prop::PAGE_RTL);
        let mut placed = Vec::new();
        self.heard = Some(String::new());
        for id in p.objects(prop::STRUCTURE) {
            if let Some((kind::TITLE, t)) = self.node(*id) {
                placed.push(self.title(&t, &p, rtl));
            }
        }
        let mut title = self.heard.take().unwrap_or_default();
        if title.trim().is_empty() {
            title = p.text(prop::CACHED_PAGE_TITLE).unwrap_or_default();
        }
        // Spaces below a page hold the copies that could not be merged into it.
        let conflicts = p.spaces(prop::CHILD_SPACES).len() as u32;
        self.shared.missing.conflicts = self.shared.missing.conflicts.saturating_add(conflicts);
        let mut below = BODY_TOP;
        for id in p.objects(prop::CHILDREN) {
            let Some((what, item)) = self.node(*id) else {
                continue;
            };
            let Some(new) = self.placed(what, &item, below, rtl) else {
                continue;
            };
            if !new.behind {
                below = below.max(new.y + new.room.h + 12.0);
            }
            placed.push(new);
        }
        let length = |id| {
            let v = p.real(id).map(|v| v * HALF_INCH);
            v.filter(|v| (72.0..FARTHEST).contains(v))
        };
        let size = (
            length(prop::PAGE_WIDTH).unwrap_or(754.0),
            length(prop::PAGE_HEIGHT).unwrap_or(783.0),
        );
        let (html, size) = assemble(&placed, size, rtl);
        self.shared.written += html.len();
        Some(Page {
            title: title.split_whitespace().collect::<Vec<_>>().join(" "),
            html,
            size,
            ..Page::default()
        })
    }

    fn title(&mut self, t: &Props<'a>, page: &Props<'a>, rtl: bool) -> Placed {
        let at = |margin, usual: f64, own| {
            let margin = page.real(margin).filter(|m| (0.0..20.0).contains(m));
            (margin.unwrap_or(usual) + place(t, own).unwrap_or(0.0)) * HALF_INCH
        };
        let x = at(prop::MARGIN_X, 1.0, prop::X);
        let y = at(prop::MARGIN_Y, 0.4, prop::Y);
        let mut html = String::new();
        let mut room = Room::default();
        for id in t.objects(prop::CHILDREN) {
            let Some((what, p)) = self.node(*id) else {
                continue;
            };
            let head = p.flag(prop::IS_TITLE);
            let from = html.len();
            html.push_str(if head {
                "<div class=\"on-head\">"
            } else {
                "<div class=\"on-date\">"
            });
            // Only the title itself is wanted, not the date below it.
            let heard = if head { None } else { self.heard.take() };
            let own = self.block(
                &mut html,
                what,
                &p,
                0,
                &mut Flow::new(&p, 432.0, false, rtl),
            );
            self.heard = self.heard.take().or(heard);
            html.push_str("</div>");
            // A page without a title has no line for it either; but titles are also written by
            // hand.
            let silent = self.heard.as_ref().is_some_and(|h| h.trim().is_empty());
            let drawn = html.get(from..).unwrap_or_default();
            let drawn = drawn.contains("<svg") || drawn.contains("<img");
            if head && silent && !drawn {
                html.truncate(from);
            } else {
                room.below(own);
            }
        }
        Placed {
            x,
            y,
            room,
            behind: false,
            html,
        }
    }

    fn placed(&mut self, what: u32, p: &Props<'a>, below: f64, rtl: bool) -> Option<Placed> {
        let at = |id| place(p, id).map(|v| v * HALF_INCH);
        let (x, y) = match (at(prop::X), at(prop::Y)) {
            (None, None) => (BODY_LEFT, below),
            (x, y) => (x.unwrap_or(0.0), y.unwrap_or(0.0)),
        };
        if what == kind::INK {
            let (b, html) = self.ink(p)?;
            return Some(Placed {
                x: x + b.0,
                y: y + b.1,
                room: Room {
                    w: b.2 - b.0,
                    h: b.3 - b.1,
                },
                behind: false,
                html,
            });
        }
        let mut html = String::new();
        let width = length(p, prop::MAX_WIDTH);
        let mut flow = Flow::new(p, width.unwrap_or(13.0 * HALF_INCH), false, rtl);
        if what == kind::OUTLINE {
            // Without a width set by hand an outline is only as wide as its text.
            let set = p.flag(prop::SIZED_BY_USER) && width.is_some();
            let _ = write!(
                html,
                "<div class=\"on-o\" style=\"{}width:{}\">",
                if set { "" } else { "max-" },
                Pt(flow.width)
            );
        }
        let mut room = self.block(&mut html, what, p, 0, &mut flow);
        if what == kind::OUTLINE {
            html.push_str("</div>");
            if p.flag(prop::SIZED_BY_USER) {
                room.w = room.w.max(flow.width);
            }
        }
        Some(Placed {
            x,
            y,
            room,
            behind: what == kind::IMAGE && p.flag(prop::BACKGROUND),
            html,
        })
    }

    /// Writes one thing below the one before.
    fn block(
        &mut self,
        out: &mut String,
        what: u32,
        p: &Props<'a>,
        depth: u32,
        flow: &mut Flow,
    ) -> Room {
        let mut tags = String::new();
        let mut room = Room::default();
        match what {
            kind::OUTLINE => {
                for id in p.objects(prop::CHILDREN) {
                    room.below(self.element(out, *id, 0, depth, flow));
                }
            }
            kind::GROUP | kind::ELEMENT => room = self.item(out, what, p, 0, depth, flow),
            _ => {
                room = self.content(out, what, p, depth, flow, &mut tags);
                if !tags.is_empty() {
                    let _ = write!(out, "<div class=\"on-tags\">{tags}</div>");
                }
            }
        }
        room
    }

    /// Writes an element of an outline and what is indented below it. `level` is that of the
    /// element it hangs from.
    fn element(
        &mut self,
        out: &mut String,
        id: Option<Id>,
        level: u32,
        depth: u32,
        flow: &mut Flow,
    ) -> Room {
        if depth >= DEEPEST {
            self.damage();
        } else if !self.full(out)
            && let Some((what, p)) = self.node(id)
        {
            return self.item(out, what, &p, level, depth, flow);
        }
        Room::default()
    }

    fn item(
        &mut self,
        out: &mut String,
        what: u32,
        p: &Props<'a>,
        level: u32,
        depth: u32,
        flow: &mut Flow,
    ) -> Room {
        let mut room = Room::default();
        let level = level.saturating_add(p.word(prop::CHILD_LEVEL).unwrap_or(1).min(100));
        let shift = flow.shift;
        let numbered = what == kind::ELEMENT && !p.objects(prop::NUMBERS).is_empty();
        if numbered && flow.indent(level) < 18.0 {
            flow.shift = 18.0;
        }
        match what {
            kind::ELEMENT => {
                flow.lists.reach(level);
                room = self.paragraph(out, p, level, depth, flow);
            }
            kind::GROUP => {}
            // Not wrapped into an element.
            _ => return self.block(out, what, p, depth + 1, flow),
        }
        for id in p.objects(prop::CHILDREN) {
            room.below(self.element(out, *id, level, depth + 1, flow));
        }
        flow.shift = shift;
        room
    }

    /// The contents of an element with its number and tags in front.
    fn paragraph(
        &mut self,
        out: &mut String,
        p: &Props<'a>,
        level: u32,
        depth: u32,
        flow: &mut Flow,
    ) -> Room {
        let mut number = String::new();
        let gap = gap(p).unwrap_or(flow.gap);
        for id in p.objects(prop::NUMBERS) {
            if let Some((kind::NUMBER, n)) = self.node(*id) {
                write_number(&mut number, &n, &mut flow.lists, level, gap);
            }
        }
        let rtl = flow.rtl;
        flow.rtl = p.flag(prop::ELEMENT_RTL) || rtl && p.get(prop::ELEMENT_RTL).is_none();
        let start = out.len();
        let mut tags = String::new();
        let mut room = Room::default();
        let mut indent = flow.indent(level);
        let width = flow.width;
        flow.width = (width - indent).max(36.0);
        for id in p.objects(prop::CONTENT) {
            if let Some((what, c)) = self.node(*id) {
                room.below(self.content(out, what, &c, depth + 1, flow, &mut tags));
            }
        }
        flow.width = width;
        // Tags stand left of the text and move it aside only in a cell, where there is no margin.
        if flow.in_cell {
            indent += tags.matches("<svg").count() as f64 * 14.0;
        }
        let marked = !number.is_empty() || !tags.is_empty();
        let mut head = String::from(if marked {
            "<div class=\"on-e on-m\""
        } else {
            "<div class=\"on-e\""
        });
        if flow.rtl != rtl {
            head.push_str(if flow.rtl {
                " dir=\"rtl\""
            } else {
                " dir=\"ltr\""
            });
        }
        if indent > 0.0 {
            let _ = write!(head, " style=\"margin-inline-start:{}\"", Pt(indent));
        }
        head.push('>');
        if marked {
            let _ = write!(head, "<div class=\"on-n\">{tags}{number}</div><div>");
            out.push_str("</div>");
        }
        out.insert_str(start, &head);
        out.push_str("</div>");
        flow.rtl = rtl;
        room.w += indent;
        room
    }

    fn content(
        &mut self,
        out: &mut String,
        what: u32,
        p: &Props<'a>,
        depth: u32,
        flow: &mut Flow,
        tags: &mut String,
    ) -> Room {
        match what {
            kind::TEXT => self.text(out, p, flow, tags),
            kind::TABLE => {
                self.tags(tags, p);
                self.table(out, p, depth, flow.rtl)
            }
            kind::IMAGE => {
                self.tags(tags, p);
                let mut room = self.image(out, p);
                for id in p.objects(prop::CONTENT) {
                    if let Some((what, c)) = self.node(*id).filter(|_| depth < DEEPEST) {
                        room.below(self.content(out, what, &c, depth + 1, flow, tags));
                    }
                }
                room
            }
            kind::FILE => {
                self.tags(tags, p);
                self.file(out, p)
            }
            kind::INK => match self.ink(p) {
                Some((Bounds(l, t, r, b), svg)) => {
                    let _ = write!(
                        out,
                        "<div style=\"padding:{} 0 0 {}\">{svg}</div>",
                        Pt(t.max(0.0)),
                        Pt(l.max(0.0))
                    );
                    Room {
                        w: r.max(r - l),
                        h: b.max(b - t),
                    }
                }
                None => Room::default(),
            },
            kind::FRAME => self.frame(out, p),
            kind::OUTLINE | kind::GROUP | kind::ELEMENT if depth < DEEPEST => {
                self.block(out, what, p, depth + 1, flow)
            }
            _ => {
                self.unknown(what);
                Room::default()
            }
        }
    }

    fn table(&mut self, out: &mut String, p: &Props<'a>, depth: u32, rtl: bool) -> Room {
        let widths = p.bytes(prop::COLUMN_WIDTHS).and_then(|b| b.get(1..));
        let widths: Vec<f64> = words(widths.unwrap_or(&[]))
            .map(|w| f64::from(f32::from_bits(w)) * HALF_INCH)
            .map(|w| {
                if (1.0..FARTHEST).contains(&w) {
                    w
                } else {
                    36.0
                }
            })
            .collect();
        // Borders are drawn unless the file says not to.
        let borders = p.get(prop::BORDERS).is_none() || p.flag(prop::BORDERS);
        out.push_str(if borders {
            "<table class=\"on-t on-b\">"
        } else {
            "<table class=\"on-t\">"
        });
        // A cell's padding of four points on both sides, and a border.
        const AROUND: f64 = 8.75;
        let mut room = Room {
            w: widths.iter().map(|w| w + AROUND).sum(),
            h: 1.0,
        };
        for id in p.objects(prop::CHILDREN) {
            let Some((kind::ROW, row)) = self.node(*id) else {
                continue;
            };
            out.push_str("<tr>");
            let mut tallest = 0.0;
            for (column, id) in row.objects(prop::CHILDREN).iter().enumerate() {
                let Some((kind::CELL, cell)) = self.node(*id) else {
                    continue;
                };
                let width = widths.get(column).copied();
                out.push_str("<td style=\"");
                if let Some(w) = width {
                    let _ = write!(out, "width:{};", Pt(w));
                }
                // The highest byte says how much of what lies below shows through.
                if let Some(c) = cell.word(prop::SHADING).filter(|c| c >> 24 != 0xFF) {
                    let _ = write!(out, "background:{}{:02x}", colour(c), 0xFF - (c >> 24));
                }
                out.push_str("\">");
                let mut flow = Flow::new(&cell, width.unwrap_or(72.0), true, rtl);
                let mut inside = Room::default();
                for id in cell.objects(prop::CHILDREN) {
                    inside.below(self.element(out, *id, 0, depth + 1, &mut flow));
                }
                out.push_str("</td>");
                tallest = f64::max(tallest, inside.h);
            }
            out.push_str("</tr>");
            room.h += tallest + AROUND;
        }
        out.push_str("</table>");
        room
    }

    /// The number of the picture the container holds, for `src="pic:N"`.
    fn picture(&mut self, p: &Props<'a>, name: &str) -> Option<usize> {
        let id = p.object(prop::PICTURE).or(p.object(prop::WEB_PICTURE));
        let container = id.and_then(|id| self.space.objects.get(&id));
        let file = container.and_then(|o| o.file);
        match file {
            Some(File::Here(data)) if !data.is_empty() => {
                let shared = &mut *self.shared;
                let next = shared.pictures.len();
                let place = (data.as_ptr() as usize, data.len());
                let n = *shared.known.entry(place).or_insert(next);
                if n == next {
                    shared.pictures.push(Picture {
                        name: clip(name, 260).to_owned(),
                        mime: crate::mime(data),
                        data,
                    });
                }
                Some(n)
            }
            Some(File::Outside) => {
                self.shared.missing.outside += 1;
                None
            }
            _ => {
                self.shared.missing.pictures += 1;
                None
            }
        }
    }

    fn image(&mut self, out: &mut String, p: &Props<'a>) -> Room {
        let name = p.text(prop::PICTURE_NAME).unwrap_or_default();
        let alt = p.text(prop::ALT_TEXT).unwrap_or_default();
        let w = length(p, prop::MAX_WIDTH).or(length(p, prop::PICTURE_WIDTH));
        let h = length(p, prop::MAX_HEIGHT).or(length(p, prop::PICTURE_HEIGHT));
        let link = p.text(prop::PICTURE_LINK).unwrap_or_default();
        let address = web(&link).map(escaped);
        if let Some(a) = &address {
            let _ = write!(out, "<a href=\"{a}\">");
        }
        let n = self.picture(p, &name);
        match n {
            Some(n) => {
                let _ = write!(out, "<img class=\"on-i\" src=\"pic:{n}\" alt=\"");
            }
            None => out.push_str("<div class=\"on-i on-lost\" title=\""),
        }
        escape(out, &alt);
        if address.is_none() && !link.is_empty() && n.is_some() {
            let _ = write!(out, "\" title=\"{}", escaped(&link));
        }
        out.push_str("\" style=\"");
        if let Some(w) = w {
            let _ = write!(out, "width:{};", Pt(w));
        }
        if let Some(h) = h {
            let _ = write!(out, "height:{};", Pt(h));
        }
        out.push_str(match horizontal(p) {
            2 => "margin-left:auto;margin-right:auto\">",
            3 => "margin-left:auto\">",
            _ => "\">",
        });
        if n.is_none() {
            escape(out, if alt.is_empty() { &name } else { &alt });
            out.push_str("</div>");
        }
        if address.is_some() {
            out.push_str("</a>");
        }
        Room {
            w: w.unwrap_or(240.0),
            // Without the picture there is only a line with its name.
            h: h.unwrap_or(if n.is_some() { 180.0 } else { 15.0 }),
        }
    }

    /// An attached file or recording: a box with its picture, name and size.
    fn file(&mut self, out: &mut String, p: &Props<'a>) -> Room {
        let name = p.text(prop::FILE_NAME).unwrap_or_default();
        let name = clip(&name, 260);
        let container = p.object(prop::FILE_DATA);
        let file = container
            .and_then(|id| self.space.objects.get(&id))
            .and_then(|o| o.file);
        let missing = &mut self.shared.missing;
        if p.word(prop::RECORDING).is_some_and(|r| r != 0) || is_recording(name) {
            missing.recordings.push(name.to_owned());
        } else {
            missing.files.push(name.to_owned());
        }
        if file == Some(File::Outside) {
            missing.outside += 1;
        }
        out.push_str("<div class=\"on-f\">");
        let mut room = Room { w: 150.0, h: 34.0 };
        if p.object(prop::PICTURE).is_some()
            && let Some(n) = self.picture(p, "")
        {
            let side = |id| length(p, id).map_or(24.0, |v| v.min(72.0));
            let (w, h) = (side(prop::PICTURE_WIDTH), side(prop::PICTURE_HEIGHT));
            let _ = write!(
                out,
                "<img src=\"pic:{n}\" alt=\"\" style=\"width:{};height:{}\">",
                Pt(w),
                Pt(h)
            );
            room.h += h;
        }
        let _ = write!(out, "<div>{}</div>", escaped(name));
        if let Some(File::Here(data)) = file {
            let _ = write!(out, "<div class=\"on-s\">{}</div>", bytes(data.len()));
        }
        out.push_str("</div>");
        room
    }

    /// A film or page from the web that OneNote shows in place.
    fn frame(&mut self, out: &mut String, p: &Props<'a>) -> Room {
        let address = p.text(prop::FRAME_ADDRESS).unwrap_or_default();
        let address = clip(&address, 2000);
        let text = escaped(address);
        let _ = match web(address) {
            Some(a) => write!(
                out,
                "<div class=\"on-f\"><a href=\"{}\">{text}</a></div>",
                escaped(a)
            ),
            None => write!(out, "<div class=\"on-f\">{text}</div>"),
        };
        self.shared.missing.frames.push(address.to_owned());
        Room { w: 300.0, h: 34.0 }
    }

    /// Draws the tags of something and returns the colours they give it.
    pub fn tags(&mut self, out: &mut String, p: &Props<'a>) -> (Option<u32>, Option<u32>) {
        let mut colours = (None, None);
        // OneNote allows nine.
        for tag in p.sets(prop::TAGS).iter().take(32) {
            // What a tag is stands in an object they share, or in the tag itself.
            let shared = tag
                .object(prop::TAG_DEFINITION)
                .filter(|id| self.space.objects.contains_key(id))
                .and_then(|id| self.look_up(id));
            let what = shared.as_ref().map_or(tag, |(_, p)| p);
            let done = tag.number(prop::TAG_STATUS).is_some_and(|s| s & 1 == 1);
            if let Some(shape) = what.word(prop::TAG_SHAPE) {
                let label = what.text(prop::TAG_LABEL).unwrap_or_default();
                crate::tag::icon(out, shape, done, &label);
            }
            let known = |id| what.word(id).and_then(crate::html::known);
            colours.0 = known(prop::TAG_COLOUR).or(colours.0);
            colours.1 = known(prop::TAG_HIGHLIGHT).or(colours.1);
        }
        colours
    }
}

/// The space an outline or element asks for between its numbers and the text.
fn gap(p: &Props) -> Option<f64> {
    p.real(prop::NUMBER_GAP).filter(|g| (0.05..4.0).contains(g))
}

/// Writes the bullet or number of an element, `gap` half inches from its text.
fn write_number(out: &mut String, p: &Props, lists: &mut Lists, level: u32, gap: f64) {
    let format: Vec<u16> = units(p.bytes(prop::NUMBER_FORMAT).unwrap_or(&[]))
        .take(64)
        .collect();
    let text = lists.next(level, &format, p.word(prop::NUMBER_RESTART));
    let mut look = Look::default();
    look.lay(&style(p));
    // The font of the sign itself comes before that of the text around it.
    if let Some(font) = p.get(prop::NUMBER_FONT) {
        look.lay(&[(prop::NUMBER_FONT, font.clone())]);
    }
    let _ = write!(
        out,
        "<span style=\"{}padding-inline-end:{}\">{}</span>",
        look.block_css(),
        Pt(gap * HALF_INCH),
        escaped(&text)
    );
}

/// A place in half inches; pages reach a few metres at most.
fn place(p: &Props, id: u32) -> Option<f64> {
    p.real(id).map(|v| v.clamp(-1000.0, 2000.0))
}

/// A width or height in points, if it is one.
fn length(p: &Props, id: u32) -> Option<f64> {
    let v = p.real(id)? * HALF_INCH;
    (v > 0.0).then_some(v.min(FARTHEST))
}

/// 1 left, 2 in the middle, 3 right.
fn horizontal(p: &Props) -> u32 {
    let own = p.word(prop::ALIGN_SELF).or(p.word(prop::ALIGN_IN_PARENT));
    // The highest bit says that nothing was chosen.
    own.filter(|a| a >> 31 == 0).unwrap_or(0) & 7
}

fn is_recording(name: &str) -> bool {
    let ending = name.rsplit_once('.').map_or("", |(_, e)| e);
    [
        "wma", "wmv", "wav", "mp3", "m4a", "aac", "ogg", "flac", "avi", "mp4", "mov", "mkv", "webm",
    ]
    .iter()
    .any(|e| ending.eq_ignore_ascii_case(e))
}

fn bytes(n: usize) -> String {
    let mut v = n as f64;
    let mut unit = "B";
    for next in ["KB", "MB", "GB"] {
        if v < 1000.0 {
            break;
        }
        (v, unit) = (v / 1024.0, next);
    }
    if unit == "B" || v >= 100.0 {
        format!("{v:.0} {unit}")
    } else {
        format!("{v:.1} {unit}")
    }
}

/// Puts everything on one sheet that is at least `size` and large enough for all of it.
fn assemble(placed: &[Placed], mut size: (f64, f64), rtl: bool) -> (String, (f64, f64)) {
    // Things may have been dragged past the upper left corner.
    let least = |v: fn(&Placed) -> f64| placed.iter().map(v).fold(0.0, f64::min);
    let (left, top) = (least(|p| p.x), least(|p| p.y));
    for p in placed {
        size.0 = size.0.max(p.x - left + p.room.w + HALF_INCH);
        size.1 = size.1.max(p.y - top + p.room.h + HALF_INCH);
    }
    let size = (size.0.min(FARTHEST).ceil(), size.1.min(FARTHEST).ceil());
    let mut html = format!(
        "<div class=\"on-page\"{} style=\"width:{};height:{}\">",
        if rtl { " dir=\"rtl\"" } else { "" },
        Pt(size.0),
        Pt(size.1)
    );
    // Pictures set as background lie below the rest.
    for behind in [true, false] {
        for p in placed
            .iter()
            .filter(|p| p.behind == behind && !p.html.is_empty())
        {
            let _ = write!(
                html,
                "<div class=\"on-at\" style=\"left:{};top:{}\">{}</div>",
                Pt(p.x - left),
                Pt(p.y - top),
                p.html
            );
        }
    }
    html.push_str("</div>");
    (html, size)
}
