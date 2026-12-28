//! Pages as HTML: every object at its place, text as text.

use std::collections::HashMap;
use std::fmt::Write;
use std::sync::Arc;

use crate::model::{Doc, Sheet};
use crate::shape::{Rgb, Shape, color};
use crate::svg::hex;
use crate::text::{Align, CharStyle, List, Para, Run, Spacing, Story, escape};
use crate::{Page, Publication};

/// Bytes of HTML written at most.
const MAX_HTML: usize = 128 << 20;
const MAX_DEPTH: u32 = 40;
/// Bytes of patterns with their colours put in; one takes about a hundred.
const MAX_PATTERNS: usize = 64 << 20;
/// Bytes of points drawn and objects looked at: work that need not show in the HTML.
const MAX_WORK: usize = 256 << 20;
/// Free space beside an object that is too narrow for text (points).
const NARROW: f64 = 24.0;

pub(crate) const CSS: &str = include_str!("style.css");

pub(crate) struct Writer {
    pub doc: Doc,
    ids: usize,
    out: String,
    /// Bytes written in the pages before.
    before: usize,
    shapes: Vec<Shape>,
    /// For the frames of stories that run through several: which it is, and whether one follows.
    parts: HashMap<u32, (usize, bool)>,
    /// The pictures made of patterns, by the pattern and its colours.
    patterns: HashMap<(usize, Rgb, Rgb), Option<usize>>,
    /// Bytes left for more of them.
    room: usize,
    /// What is left of [`MAX_WORK`].
    work: usize,
}

/// What the objects of a page, or of its master, have in common.
struct Layer<'a> {
    page: usize,
    /// Told apart from the page's own stories and from the same ones on other pages.
    master: bool,
    /// Everything on it that is not a group, bottom to top, and where each is in the list.
    all: Vec<&'a Shape>,
    places: HashMap<u32, usize>,
}

pub(crate) fn write(mut doc: Doc) -> Publication {
    let pages = std::mem::take(&mut doc.pages);
    let masters = std::mem::take(&mut doc.masters);
    let mut w = Writer {
        parts: parts(&pages, &masters, &doc.stories),
        doc,
        ids: 0,
        out: String::new(),
        before: 0,
        shapes: Vec::new(),
        patterns: HashMap::new(),
        room: MAX_PATTERNS,
        work: MAX_WORK,
    };
    let size = w.doc.size;
    let mut out = Vec::new();
    for (i, page) in pages.iter().enumerate() {
        if w.before > MAX_HTML {
            w.doc.truncated = true;
            break;
        }
        let master = page.master.and_then(|m| masters.get(m));
        let _ = write!(
            w.out,
            "<div class=\"pub\" style=\"width:{:.2}pt;height:{:.2}pt\">",
            size.0, size.1
        );
        let behind = page.background.as_ref();
        if let Some(s) = behind.or(master.and_then(|m| m.background.as_ref())) {
            let (svg, _) = w.drawing(s);
            w.svg(&svg);
        }
        for (sheet, master) in [(master, true), (Some(page), false)] {
            let Some(sheet) = sheet else { continue };
            let mut layer = Layer {
                page: i,
                master,
                all: Vec::new(),
                places: HashMap::new(),
            };
            flatten(&sheet.shapes, &mut layer.all, 0);
            layer.places = layer
                .all
                .iter()
                .enumerate()
                .map(|(i, s)| (s.id, i))
                .collect();
            for s in &sheet.shapes {
                w.object(s, (0.0, 0.0), &layer, 0);
            }
        }
        w.out.push_str("</div>");
        w.before += w.out.len();
        out.push(Page {
            html: std::mem::take(&mut w.out),
            size,
            name: page.name.clone(),
            shapes: std::mem::take(&mut w.shapes),
        });
    }
    Publication {
        pages: out,
        pictures: w.doc.pictures,
        palette: w.doc.palette,
        css: CSS.to_owned(),
        missing: w.doc.missing,
        truncated: w.doc.truncated,
        title: None,
        author: None,
    }
}

fn flatten<'a>(shapes: &'a [Shape], out: &mut Vec<&'a Shape>, depth: u32) {
    for s in shapes {
        if !s.group {
            out.push(s);
        } else if depth < MAX_DEPTH {
            flatten(&s.kids, out, depth + 1);
        }
    }
}

/// The order of the frames of every story that has more than one.
fn parts(
    pages: &[Sheet],
    masters: &[Sheet],
    stories: &HashMap<u32, Story>,
) -> HashMap<u32, (usize, bool)> {
    let mut frames: HashMap<u32, Vec<&Shape>> = HashMap::new();
    for sheet in masters.iter().chain(pages) {
        let mut all = Vec::new();
        flatten(&sheet.shapes, &mut all, 0);
        for s in all {
            if let Some(story) = s.text.filter(|_| s.table.is_none()) {
                frames.entry(story).or_default().push(s);
            }
        }
    }
    let mut out = HashMap::new();
    for (story, mut left) in frames {
        let mut order: Vec<&Shape> = Vec::new();
        let sizes = stories.get(&story).map_or(&[][..], |s| &s.frames);
        // Each frame may name the next one; nothing comes before the first.
        let named = |s: &Shape| s.next.filter(|n| *n != s.drawing_id);
        let mut at = left.iter().position(|s| {
            named(s).is_some() && !left.iter().any(|t| named(t) == Some(s.drawing_id))
        });
        while let Some(i) = at {
            let s = left.remove(i);
            order.push(s);
            at = left.iter().position(|t| named(s) == Some(t.drawing_id));
        }
        // The text stream has the sizes of the frames in their order.
        if order.is_empty() && sizes.len() == left.len() {
            for (w, h) in sizes {
                let near = |s: &&Shape| (s.rect[2] - w).abs() < 1.0 && (s.rect[3] - h).abs() < 1.0;
                if let Some(i) = left.iter().position(near) {
                    order.push(left.remove(i));
                }
            }
        }
        // Whatever is left follows in the order of the pages.
        order.append(&mut left);
        let last = order.len() - 1;
        for (i, s) in order.into_iter().enumerate() {
            out.insert(s.id, (i, i < last));
        }
    }
    out
}

/// The properties of text by their CSS names, and their values where nothing is said.
const TEXT: [(&str, &str); 13] = [
    ("font-family", ""),
    ("font-size", ""),
    ("color", "#000000"),
    ("font-weight", "400"),
    ("font-style", "normal"),
    ("font-variant-caps", "normal"),
    ("text-transform", "none"),
    ("letter-spacing", "0"),
    ("text-shadow", "none"),
    ("-webkit-text-stroke", "0"),
    ("-webkit-text-fill-color", "currentcolor"),
    // These two do not pass on to what is inside, and count for spans only.
    ("text-decoration", "none"),
    ("vertical-align", "baseline"),
];
type Css = [String; TEXT.len()];

fn difference(css: &Css, from: &[&str; TEXT.len()]) -> String {
    let mut o = String::new();
    for ((value, old), (name, _)) in css.iter().zip(from).zip(TEXT) {
        if value != old {
            let _ = write!(o, "{name}:{value};");
        }
    }
    o
}

impl Writer {
    pub(crate) fn id(&mut self) -> String {
        self.ids += 1;
        format!("pub{}", self.ids)
    }

    /// Whether so much more may be done.
    pub(crate) fn spend(&mut self, work: usize) -> bool {
        let left = self.work.checked_sub(work);
        self.work = left.unwrap_or(0);
        self.doc.truncated |= left.is_none();
        left.is_some()
    }

    /// The picture made of the pattern `n` with these colours; `None` if it is something else.
    pub(crate) fn pattern(&mut self, n: usize, ink: Rgb, paper: Rgb) -> Option<usize> {
        if let Some(made) = self.patterns.get(&(n, ink, paper)) {
            return *made;
        }
        let plain = self.doc.pictures.get(n).filter(|p| p.is_pattern());
        let made = plain.and_then(|p| {
            let Some(left) = self.room.checked_sub(p.data.len()) else {
                self.doc.missing.fills += 1;
                return None;
            };
            self.room = left;
            p.pattern(ink, paper)
        });
        let made = made.map(|p| {
            let found = self.doc.pictures.iter().rposition(|q| *q == p);
            found.unwrap_or_else(|| {
                self.doc.pictures.push(p);
                self.doc.pictures.len() - 1
            })
        });
        self.patterns.insert((n, ink, paper), made);
        made
    }

    fn svg(&mut self, content: &str) {
        if !content.is_empty() {
            let _ = write!(
                self.out,
                "<svg class=\"g\" viewBox=\"0 0 1 1\">{content}</svg>"
            );
        }
    }

    fn object(&mut self, s: &Shape, origin: (f64, f64), layer: &Layer<'_>, depth: u32) {
        if depth > MAX_DEPTH || self.before + self.out.len() > MAX_HTML {
            self.doc.truncated = true;
            return;
        }
        let [x, y, w, h] = s.rect;
        let _ = write!(
            self.out,
            "<div class=\"o\" data-shape=\"{}\" style=\"left:{:.2}pt;top:{:.2}pt;width:{w:.2}pt;height:{h:.2}pt",
            self.shapes.len(),
            x - origin.0,
            y - origin.1
        );
        if s.rotation != 0.0 {
            let _ = write!(self.out, ";transform:rotate({:.3}deg)", s.rotation);
        }
        self.out.push_str("\">");
        self.shapes.push(Shape {
            kids: Arc::default(),
            ..s.clone()
        });
        if s.group {
            for kid in s.kids.iter() {
                self.object(kid, (x, y), layer, depth + 1);
            }
        } else {
            let (svg, room) = self.drawing(s);
            self.svg(&svg);
            if let Some(id) = s.text {
                // Taken out for as long as it is written.
                if let Some(story) = self.doc.stories.remove(&id) {
                    match &s.table {
                        Some(_) => self.table(s, &story, layer),
                        None => self.frame(s, id, &story, room, layer),
                    }
                    self.doc.stories.insert(id, story);
                } else {
                    self.doc.missing.stories += 1;
                }
            }
        }
        self.out.push_str("</div>");
    }

    fn frame(&mut self, s: &Shape, id: u32, story: &Story, room: [f64; 4], layer: &Layer<'_>) {
        let p = &*s.properties;
        let (part, more) = self.parts.get(&s.id).copied().unwrap_or((0, false));
        let margin = |i: u16| p.points(129 + i).unwrap_or(2.88).clamp(-1000.0, 1000.0);
        let [l, t, r, b] = room;
        let (l, t) = (l + margin(0), t + margin(1));
        let (w, h) = ((r - margin(2) - l).max(1.0), (b - margin(3) - t).max(1.0));
        let key = if layer.master {
            format!("{id}m{}", layer.page)
        } else {
            id.to_string()
        };
        let _ = write!(
            self.out,
            "<div class=\"frame{}\" id=\"f{key}-{part}\" data-story=\"{key}\" data-part=\"{part}\"",
            ["", " mid", " end"]
                .get(usize::from(s.anchor))
                .unwrap_or(&"")
        );
        if more {
            let _ = write!(self.out, " data-next=\"f{key}-{}\"", part + 1);
        }
        if p.flag(191, 1) == Some(true) {
            self.out.push_str(" data-grow");
        }
        let flow = match p.get(136) {
            // Down the page, line by line from the right; up the page from the left.
            Some(1 | 3 | 5) => ";writing-mode:vertical-rl",
            Some(2) => ";writing-mode:sideways-lr",
            _ => "",
        };
        let _ = write!(
            self.out,
            " style=\"left:{l:.2}pt;top:{t:.2}pt;width:{w:.2}pt;height:{h:.2}pt{flow}\"><div class=\"c"
        );
        let columns = p.get(140).unwrap_or(1).clamp(1, 63);
        if columns > 1 {
            let gap = p.points(141).unwrap_or(0.0).max(0.0);
            let _ = write!(
                self.out,
                " cols\" style=\"column-count:{columns};column-gap:{gap:.2}pt"
            );
        }
        self.out.push_str("\">");
        if flow.is_empty() {
            self.wrap(s, [l, t, w, h], columns > 1, layer);
        }
        if part == 0 {
            self.paragraphs(&story.paras, layer.page);
        }
        self.out.push_str("</div></div>");
    }

    /// Keeps text off the objects it runs around: a stack of empty boxes on each side.
    fn wrap(&mut self, s: &Shape, [l, t, w, h]: [f64; 4], columns: bool, layer: &Layer<'_>) {
        // In old files, whatever lies above.
        let place = |id: &u32| layer.places.get(id).copied();
        let above = place(&s.id).map_or(layer.all.len(), |i| i + 1);
        let around: Vec<usize> = if self.doc.always_around {
            (above..layer.all.len()).collect()
        } else {
            s.around
                .iter()
                .filter(|id| **id != s.id)
                .filter_map(place)
                .collect()
        };
        let left_top = (s.rect[0] + l, s.rect[1] + t);
        // More than the most space there is around one.
        let near = |o: &&Shape| {
            let (x, y) = (o.rect[0] - left_top.0, o.rect[1] - left_top.1);
            (x - 201.0 < w && x + o.rect[2] + 201.0 > 0.0)
                && (y - 201.0 < h && y + o.rect[3] + 201.0 > 0.0)
        };
        let mut left = self.spend(around.len());
        let around: Vec<&Shape> = around.iter().map(|i| layer.all[*i]).filter(near).collect();
        left &= self.spend(around.len() * 16);
        if !left {
            self.doc.missing.wraps += 1;
            return;
        }
        let mut boxes = Vec::new();
        for o in around {
            let space = |i: u16| {
                o.properties
                    .points(900 + i)
                    .unwrap_or(0.0)
                    .clamp(0.0, 200.0)
            };
            let x0 = o.rect[0] - space(0) - left_top.0;
            let y0 = o.rect[1] - space(1) - left_top.1;
            let x1 = x0 + o.rect[2] + space(0) + space(2);
            let y1 = y0 + o.rect[3] + space(1) + space(3);
            let hits = x1 > 0.0 && x0 < w && y1 > 0.0 && y0 < h;
            // A frame that lies all over this one is not in the way of its text.
            let covers = x0 <= 0.0 && y0 <= 0.0 && x1 >= w && y1 >= h;
            if hits && !covers {
                boxes.push((x0.max(0.0), y0.max(0.0), x1.min(w), y1.min(h)));
                let outline = o.properties.data(899).map_or(0, |d| d.len() / 8);
                self.doc.missing.wraps +=
                    u32::from(outline > 5 || o.rotation != 0.0 || !(1..=202).contains(&o.kind));
            }
        }
        if boxes.is_empty() {
            return;
        }
        if columns || s.rotation != 0.0 {
            self.doc.missing.wraps += 1;
            return;
        }
        let mut cuts: Vec<f64> = boxes.iter().flat_map(|b| [b.1, b.3]).collect();
        cuts.push(0.0);
        cuts.sort_by(f64::total_cmp);
        cuts.dedup_by(|a, b| (*a - *b).abs() < 0.01);
        cuts.truncate(400);
        if !self.spend(cuts.len() * boxes.len() * 4) {
            self.doc.missing.wraps += 1;
            return;
        }
        // In each band, what is taken on the left and on the right.
        for band in cuts.windows(2) {
            let (mut from, mut to) = (0.0f64, w);
            let mut blocked: Vec<_> = boxes
                .iter()
                .filter(|b| b.1 < band[1] - 0.005 && b.3 > band[0] + 0.005)
                .collect();
            blocked.sort_by(|a, b| a.0.total_cmp(&b.0));
            // The widest free stretch; text on both sides is not possible here.
            if !blocked.is_empty() {
                let (mut best, mut at, mut wide) = ((0.0, 0.0), 0.0f64, 0);
                for (x0, x1) in blocked.iter().map(|b| (b.0, b.2)).chain([(w, w)]) {
                    wide += u32::from(x0 - at > 72.0);
                    if x0 - at > best.1 - best.0 {
                        best = (at, x0);
                    }
                    at = at.max(x1);
                }
                self.doc.missing.wraps += u32::from(wide > 1);
                (from, to) = best;
                if to - from < NARROW {
                    (from, to) = (w, w);
                }
            }
            for (class, width) in [("w", from), ("w e", w - to)] {
                let _ = write!(
                    self.out,
                    "<div class=\"{class}\" style=\"width:{width:.2}pt;height:{:.2}pt\"></div>",
                    band[1] - band[0]
                );
            }
        }
    }

    fn table(&mut self, s: &Shape, story: &Story, layer: &Layer<'_>) {
        let Some(table) = &s.table else { return };
        let edges = |sizes: &[f64]| {
            let mut at = 0.0;
            let mut out = vec![0.0];
            out.extend(sizes.iter().map(|v| {
                at += v;
                at
            }));
            out
        };
        let (cols, rows) = (edges(&table.cols), edges(&table.rows));
        let mut paras = &story.paras[..];
        for (i, cell) in table.cells.iter().enumerate() {
            if self.before + self.out.len() > MAX_HTML {
                self.doc.truncated = true;
                return;
            }
            let next = paras.partition_point(|p| p.cell <= i);
            let (own, rest) = paras.split_at(next);
            paras = rest;
            let at = |edges: &[f64], i: u32| {
                let i = (i as usize).min(edges.len() - 1);
                edges[i]
            };
            let (x, y) = (at(&cols, cell.cols.0), at(&rows, cell.rows.0));
            let w = at(&cols, cell.cols.1.saturating_add(1)) - x;
            let h = at(&rows, cell.rows.1.saturating_add(1)) - y;
            let [l, t, r, b] = cell.margins;
            let _ = write!(
                self.out,
                "<div class=\"cell\" style=\"left:{x:.2}pt;top:{y:.2}pt;width:{w:.2}pt;height:{h:.2}pt;padding:{t:.2}pt {r:.2}pt {b:.2}pt {l:.2}pt\"><div class=\"c\">"
            );
            self.paragraphs(own, layer.page);
            self.out.push_str("</div></div>");
        }
        self.doc.missing.stories += u32::from(!paras.is_empty());
    }

    fn paragraphs(&mut self, paras: &[Para], page: usize) {
        let (mut number, mut last) = (0u32, None);
        for p in paras {
            if self.before + self.out.len() > MAX_HTML {
                self.doc.truncated = true;
                return;
            }
            let mut mark = None;
            if let Some(list) = p.style.list {
                mark = Some(match list.bullet {
                    Some(c) => c.to_string(),
                    None => {
                        let kind = List {
                            restart: None,
                            ..list
                        };
                        number = match list.restart {
                            Some(n) => n,
                            None if last == Some(kind) => number.saturating_add(1),
                            None => 1,
                        };
                        last = Some(kind);
                        self.doc.missing.paragraphs += u32::from((5..=7).contains(&list.numbering));
                        list.number(number)
                    }
                });
            } else if p.runs.iter().any(|r| !r.text.is_empty()) {
                last = None;
            }
            self.paragraph(p, mark, page);
        }
    }

    fn paragraph(&mut self, p: &Para, mark: Option<String>, page: usize) {
        let s = &p.style;
        let small = p
            .runs
            .iter()
            .min_by(|a, b| a.style.size.total_cmp(&b.style.size));
        let mut css = self.css(&small.map_or(CharStyle::default(), |r| r.style.clone()));
        // What has to be said on every span.
        for (value, (_, plain)) in css.iter_mut().zip(TEXT).skip(11) {
            plain.clone_into(value);
        }
        let mut style = difference(&css, &TEXT.map(|t| t.1));
        let mut say = |name: &str, v: f64| {
            if v.abs() > 0.004 {
                let _ = write!(style, "{name}:{v:.2}pt;");
            }
        };
        say("padding-top", s.before.max(0.0));
        say("padding-bottom", s.after.max(0.0));
        say("padding-left", s.left.max(0.0));
        say("padding-right", s.right.max(0.0));
        say("text-indent", s.first);
        let mut attrs = String::new();
        match s.align {
            Align::Left => {}
            Align::Right => style.push_str("text-align:right;"),
            Align::Center => style.push_str("text-align:center;"),
            Align::Justify => style.push_str("text-align:justify;"),
        }
        match s.spacing {
            Some(Spacing::Points(v)) if v > 0.0 => {
                let _ = write!(style, "line-height:{v:.2}pt;");
            }
            Some(Spacing::Lines(v)) if v > 0.0 && (v - 1.0).abs() > 0.001 => {
                let _ = write!(style, "line-height:{:.3};", v * 1.2);
                let _ = write!(attrs, " data-ls=\"{v:.4}\"");
            }
            _ => {}
        }
        if !s.tabs.is_empty() {
            let tabs: Vec<String> = s.tabs.iter().map(|t| format!("{t:.2}")).collect();
            let _ = write!(attrs, " data-tabs=\"{}\"", tabs.join(" "));
        }
        let lang = match p.runs.first().map_or(0, |r| r.style.lang) {
            0x0804 | 0x1004 => " lang=\"zh-Hans\"",
            0x0404 | 0x0C04 => " lang=\"zh-Hant\"",
            0x0411 => " lang=\"ja\"",
            0x0412 => " lang=\"ko\"",
            _ => "",
        };
        let (lines, letters) = s.initial;
        let class = if (2..=20).contains(&lines) && mark.is_none() {
            // More than one letter is not possible here.
            self.doc.missing.paragraphs += u32::from(letters > 1);
            let _ = write!(style, "--n:{lines};");
            " class=\"cap\""
        } else {
            ""
        };
        let _ = write!(
            self.out,
            "<p{class}{lang}{attrs} style=\"{}\">",
            escape(&style)
        );
        if let Some(mark) = mark {
            let symbol = mark.chars().all(|c| ('\u{F000}'..'\u{F100}').contains(&c));
            let _ = write!(
                self.out,
                "<span class=\"b\" style=\"min-width:{:.2}pt{}\">{}</span>",
                (-s.first).max(0.0),
                if symbol { ";font-family:Symbol" } else { "" },
                escape(&mark)
            );
        }
        let base: [&str; TEXT.len()] = std::array::from_fn(|i| css[i].as_str());
        // A line without anything on it, also after a line break at the end.
        let mut empty = true;
        for r in &p.runs {
            if let Some(last) = r.text.chars().last() {
                empty = matches!(last, '\n' | '\u{b}');
            }
            self.run(r, &base, page);
        }
        self.out.push_str(if empty { "<br></p>" } else { "</p>" });
    }

    fn run(&mut self, r: &Run, base: &[&str; TEXT.len()], page: usize) {
        if r.text.is_empty() {
            return;
        }
        let mut text = r.text.as_str();
        let number;
        if r.style.special != 0 && r.link.is_none() {
            // A mark in place of the number of the page; others are not known.
            if text == "#" {
                number = (page + 1).to_string();
                text = &number;
            }
            self.doc.missing.fields += u32::from(r.text != "#");
        }
        // In a link it is not clear what the mark is for.
        self.doc.missing.fields += u32::from(r.style.special != 0 && r.link.is_some());
        let css = self.css(&r.style);
        let mut style = difference(&css, base);
        if r.style.script == 1 || r.style.script == 2 {
            style.push_str("line-height:0;");
        }
        let link = r.link.as_deref().filter(|l| !l.is_empty());
        let tag = if link.is_some() { "a" } else { "span" };
        let scaled = (r.style.scale - 100.0).abs() > 0.05;
        let wrapped = !style.is_empty() || link.is_some() || scaled;
        if wrapped {
            let _ = write!(self.out, "<{tag}");
            if let Some(link) = link {
                let _ = write!(self.out, " href=\"{}\"", escape(link));
            }
            if scaled {
                let _ = write!(self.out, " data-sx=\"{:.3}\"", r.style.scale / 100.0);
            }
            let _ = write!(self.out, " style=\"{}\">", escape(&style));
        }
        let symbols = is_symbol(&r.style.font);
        let words = r.style.underline == 2;
        let mut plain = String::new();
        for part in text.split_inclusive([' ', '\t', '\n', '\u{b}']) {
            let end = part.chars().last().filter(|c| c.is_whitespace());
            let word = &part[..part.len() - end.map_or(0, char::len_utf8)];
            plain.clear();
            plain.extend(word.chars().map(|c| match c {
                // Fonts of signs keep them here.
                ' '..='\u{FF}' if symbols => char::from_u32(0xF000 + c as u32).unwrap_or(c),
                c => c,
            }));
            if words && !word.is_empty() {
                let _ = write!(self.out, "<u>{}</u>", escape(&plain));
            } else {
                self.out.push_str(&escape(&plain));
            }
            match end {
                Some('\t') => self.out.push_str("<span class=\"tab\"></span>"),
                Some('\n' | '\u{b}') => self.out.push_str("<br>"),
                Some(c) => self.out.push(c),
                None => {}
            }
        }
        if wrapped {
            let _ = write!(self.out, "</{tag}>");
        }
    }

    pub(crate) fn font_family(&self, name: &str) -> String {
        let clean: String = name
            .chars()
            .filter(|c| !matches!(c, '\'' | '"' | '\\') && !c.is_control())
            .collect();
        let generic = self.doc.generic.get(name).copied().unwrap_or_else(|| {
            let lower = name.to_lowercase();
            let any = |words: &[&str]| words.iter().any(|w| lower.contains(w));
            if any(&["courier", "mono", "consolas", "typewriter"]) {
                "monospace"
            } else if any(&[
                "times", "garamond", "georgia", "roman", "bookman", "palatino",
            ]) {
                "serif"
            } else {
                "sans-serif"
            }
        });
        if clean.is_empty() {
            generic.to_owned()
        } else {
            format!("'{clean}',{generic}")
        }
    }

    fn css(&self, s: &CharStyle) -> Css {
        let paint = hex(color(s.color, 0xFF_FFFF, &self.doc.palette));
        let on = |on: bool, yes: &str, no: &str| if on { yes } else { no }.to_owned();
        // The space of a letter grows by its share of the average width of one.
        let spacing = (s.tracking / 100.0 - 1.0) * 0.5;
        let line = match s.underline {
            0 | 2 => "none",
            3 => "underline double",
            4 | 5 => "underline dotted",
            6 | 0x10..=0x17 => "underline 0.1em",
            7..=0xA => "underline dashed",
            0xB => "underline wavy",
            _ => "underline",
        };
        [
            self.font_family(&s.font),
            format!("{:.2}pt", s.size * if s.script == 0 { 1.0 } else { 0.66 }),
            paint.clone(),
            on(s.bold, "700", "400"),
            on(s.italic, "italic", "normal"),
            on(s.small_caps, "small-caps", "normal"),
            on(s.all_caps, "uppercase", "none"),
            if spacing.abs() < 0.001 {
                "0".into()
            } else {
                format!("{spacing:.3}em")
            },
            match (s.shadow, s.emboss, s.engrave) {
                (true, ..) => "0.06em 0.06em #999".into(),
                (_, true, _) => "0.04em 0.04em #888,-0.02em -0.02em #fff".into(),
                (_, _, true) => "-0.04em -0.04em #888,0.02em 0.02em #fff".into(),
                _ => "none".into(),
            },
            on(s.outline, "0.03em", "0"),
            on(s.outline, "#fff", "currentcolor"),
            line.into(),
            match s.script {
                1 => "0.5em",
                2 => "-0.2em",
                _ => "baseline",
            }
            .into(),
        ]
    }
}

fn is_symbol(font: &str) -> bool {
    let font = font.to_lowercase();
    font == "symbol" || font.starts_with("wingdings") || font == "webdings" || font == "marlett"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pictures::{Picture, bitmap};
    use crate::shape::{Cell, Props, Table};

    fn shape(id: u32, kind: u16, rect: [f64; 4], set: &[(u16, u32)]) -> Shape {
        let mut p = Props::default();
        set.iter().for_each(|(id, v)| p.set(*id, *v));
        Shape {
            id,
            drawing_id: id,
            kind,
            rect,
            properties: Arc::new(p),
            ..Shape::default()
        }
    }
    fn story(paras: &[&str]) -> Story {
        let para = |t: &&str| Para {
            runs: vec![Run {
                text: (*t).into(),
                ..Run::default()
            }],
            ..Para::default()
        };
        Story {
            paras: paras.iter().map(para).collect(),
            ..Story::default()
        }
    }
    fn page(shapes: Vec<Shape>) -> Sheet {
        Sheet {
            shapes,
            ..Sheet::default()
        }
    }
    fn doc(pages: Vec<Sheet>, stories: Vec<(u32, Story)>) -> Doc {
        Doc {
            size: (300.0, 400.0),
            pages,
            stories: stories.into_iter().collect(),
            ..Doc::default()
        }
    }
    const BOX: [f64; 4] = [10.0, 20.0, 100.0, 50.0];

    #[test]
    fn linked_frames() {
        let frame = |id, next: Option<u32>, w| Shape {
            text: Some(5),
            next,
            ..shape(id, 202, [10.0, 20.0, w, 50.0], &[])
        };
        // By their links, against the order on the pages.
        let pages = || {
            vec![
                page(vec![frame(1, None, 100.0), frame(2, Some(3), 90.0)]),
                page(vec![frame(3, Some(1), 80.0)]),
            ]
        };
        let out = write(doc(pages(), vec![(5, story(&["Text"]))]));
        assert!(
            out.pages[0]
                .html
                .contains("id=\"f5-0\" data-story=\"5\" data-part=\"0\" data-next=\"f5-1\"")
        );
        assert!(
            out.pages[0]
                .html
                .contains("id=\"f5-2\" data-story=\"5\" data-part=\"2\" style")
        );
        assert!(out.pages[1].html.contains("data-next=\"f5-2\""));
        assert_eq!(out.pages[0].html.matches("Text").count(), 1);
        // By their sizes, where there are no links.
        let mut pages = pages();
        for s in pages.iter_mut().flat_map(|p| &mut p.shapes) {
            s.next = None;
        }
        let mut text = story(&["Text"]);
        text.frames = vec![(80.0, 50.0), (100.0, 50.0), (90.0, 50.0)];
        let out = write(doc(pages, vec![(5, text)]));
        assert!(out.pages[1].html.contains("id=\"f5-0\""));
    }

    #[test]
    fn masters_fields_and_links() {
        let mut text = story(&["#", "a < b & 'c'\u{b}\td\u{1}"]);
        text.paras[0].runs[0].style.special = 6;
        for (link, words) in [("https://example.org/?a&b", "one"), ("", "two")] {
            text.paras[1].runs.push(Run {
                text: words.into(),
                link: Some((*link).into()),
                ..Run::default()
            });
        }
        let on = |master| Sheet {
            master,
            ..Sheet::default()
        };
        let mut d = doc(vec![on(None), on(Some(0)), on(Some(0))], vec![(1, text)]);
        d.masters.push(page(vec![Shape {
            text: Some(1),
            ..shape(1, 202, BOX, &[])
        }]));
        let out = write(d);
        assert!(!out.pages[0].html.contains("frame"));
        let html = &out.pages[2].html;
        assert!(html.contains("data-story=\"1m2\""));
        assert!(html.contains(">3</p>"), "{html}");
        assert!(html.contains("a &lt; b &amp; &#39;c&#39;<br><span class=\"tab\"></span>d<a"));
        assert!(html.contains("href=\"https://example.org/?a&amp;b\""));
        assert!(html.contains("</a>two</p>"), "{html}");
        assert_eq!(out.pages[2].shapes.len(), 1);
    }

    #[test]
    fn tables_and_lists() {
        let mut text = story(&["1", "2", "3"]);
        for (i, p) in text.paras.iter_mut().enumerate() {
            p.cell = i / 2;
            p.style.list = Some(List {
                numbering: 3,
                around: 2,
                ..List::default()
            });
        }
        let cell = |row, cols| Cell {
            rows: (row, row),
            cols,
            margins: [1.0; 4],
        };
        let table = Table {
            cols: vec![30.0, 70.0],
            rows: vec![20.0, 30.0],
            cells: vec![cell(0, (0, 1)), cell(1, (1, 1))],
        };
        let s = Shape {
            text: Some(1),
            table: Some(Arc::new(table)),
            ..shape(1, 201, BOX, &[])
        };
        let out = write(doc(vec![page(vec![s])], vec![(1, text)]));
        let html = &out.pages[0].html;
        assert!(html.contains("left:0.00pt;top:0.00pt;width:100.00pt;height:20.00pt"));
        assert!(html.contains("left:30.00pt;top:20.00pt;width:70.00pt;height:30.00pt"));
        assert!(
            html.contains("B.</span>2</p></div></div><div class=\"cell\""),
            "{html}"
        );
        assert_eq!(html.matches(">A.</span>").count(), 2);
    }

    #[test]
    fn pages_share_what_is_on_their_master() {
        let table = Arc::new(Table {
            cells: vec![Cell::default(); 1000],
            ..Table::default()
        });
        let group = Shape {
            group: true,
            kids: Arc::new(vec![Shape {
                table: Some(table),
                ..shape(2, 201, BOX, &[])
            }]),
            ..shape(1, 0, BOX, &[])
        };
        let on = || Sheet {
            master: Some(0),
            ..Sheet::default()
        };
        let mut d = doc(vec![on(), on()], vec![]);
        d.masters.push(page(vec![group]));
        let out = write(d);
        let [a, b] = [0, 1].map(|i| &out.pages[i].shapes);
        assert_eq!((a.len(), a[0].kids.len()), (2, 0));
        let (a, b) = (a[1].table.as_ref(), b[1].table.as_ref());
        assert!(Arc::ptr_eq(a.unwrap(), b.unwrap()));
    }

    #[test]
    fn patterns_are_made_once_and_not_without_end() {
        let dib = |more: usize| {
            let head = [40u32, 8, 8, 1 | 1 << 16, 0, 0, 0, 0, 0, 0];
            let mut d: Vec<u8> = head.iter().flat_map(|v| v.to_le_bytes()).collect();
            d.extend([0, 0, 0, 0, 255, 255, 255, 0]);
            d.resize(d.len() + 32 + more, 0xAA);
            bitmap(&d).unwrap()
        };
        let draw = |picture: Picture, colors: &[u32]| {
            let filled = |(i, c): (usize, &u32)| Shape {
                fill_picture: Some(0),
                ..shape(i as u32 + 1, 1, BOX, &[(384, 1), (385, *c), (387, 0)])
            };
            let shapes = colors.iter().enumerate().map(filled).collect();
            let mut d = doc(vec![page(shapes)], vec![]);
            d.pictures.push(picture);
            write(d)
        };
        let out = draw(dib(0), &[1, 2, 1, 2]);
        assert_eq!((out.pictures.len(), out.missing.fills), (3, 0));
        let html = &out.pages[0].html;
        assert_eq!(html.matches("href=\"pic:2\"").count(), 2);
        // Large ones, of which only two fit; the others keep their black and white.
        let out = draw(dib(MAX_PATTERNS / 2 - 1000), &[1, 2, 3, 4]);
        assert_eq!((out.pictures.len(), out.missing.fills), (3, 2));
        assert_eq!(out.pages[0].html.matches("href=\"pic:0\"").count(), 2);
    }

    #[test]
    fn work_that_does_not_show_ends() {
        // A gradient that no shape uses, in the properties all of them share.
        let mut table = [&0x8197u16.to_le_bytes()[..], &[0, 0, 16, 0]].concat();
        table.resize(6 + (1 << 20), 0);
        let mut base = Props::default();
        base.read(&table, 1);
        let base = Arc::new(base);
        let one = |i| Shape {
            properties: Arc::clone(&base),
            ..shape(i, 1, BOX, &[])
        };
        let out = write(doc(vec![page((0..256).map(one).collect())], vec![]));
        assert!(!out.truncated);
        let out = write(doc(vec![page((0..300).map(one).collect())], vec![]));
        assert!(out.truncated);
        assert_eq!(out.pages[0].shapes.len(), 300);
    }

    #[test]
    fn text_runs_around_objects() {
        let text = Shape {
            around: Arc::new([2]),
            text: Some(1),
            ..shape(
                1,
                202,
                [0.0, 0.0, 200.0, 100.0],
                &[(129, 0), (130, 0), (131, 0), (132, 0)],
            )
        };
        let shapes = vec![text, shape(2, 1, [150.0, 20.0, 80.0, 30.0], &[])];
        let out = write(doc(vec![page(shapes)], vec![(1, story(&["x"]))]));
        let boxes: Vec<&str> = out.pages[0].html.split("<div class=\"w").skip(1).collect();
        let want = [
            "\" style=\"width:0.00pt;height:20.00pt",
            " e\" style=\"width:0.00pt;height:20.00pt",
            "\" style=\"width:0.00pt;height:30.00pt",
            " e\" style=\"width:50.00pt;height:30.00pt",
        ];
        assert_eq!(boxes.len(), want.len());
        for (b, w) in boxes.iter().zip(want) {
            assert!(b.starts_with(w), "{b} {w}");
        }
    }

    #[test]
    fn drawings() {
        let draw = |s: Shape| {
            let out = write(doc(vec![page(vec![s])], vec![]));
            (out.pages[0].html.clone(), out.missing)
        };
        let (html, _) = draw(shape(
            1,
            1,
            BOX,
            &[(385, 0xFF), (448, 0xFF00), (459, 25400)],
        ));
        assert!(
            html.contains("fill=\"#ff0000\"")
                && html.contains("stroke=\"#00ff00\" stroke-width=\"2.00\"")
        );
        let (html, _) = draw(shape(1, 5, BOX, &[(384, 7), (396, 50)]));
        assert_eq!(html.matches("<stop ").count(), 4);
        let (html, _) = draw(shape(1, 20, BOX, &[(465, 1)]));
        assert!(html.contains("marker-end=\"url(#pub1)\"") && !html.contains("marker-start"));
        let (_, missing) = draw(shape(1, 1234, BOX, &[]));
        assert_eq!(missing.shapes, 1);
        let picture = Shape {
            picture: Some(0),
            ..shape(
                1,
                75,
                BOX,
                &[(447, 0x10_0000), (511, 0x8_0000), (258, 32768)],
            )
        };
        let (html, _) = draw(picture);
        assert!(
            html.contains("href=\"pic:0\" x=\"-100.00\" y=\"0.00\" width=\"200.00\""),
            "{html}"
        );
        assert!(html.contains("clip-path"));
    }
}
