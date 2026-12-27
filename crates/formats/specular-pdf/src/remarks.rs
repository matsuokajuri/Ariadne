//! What readers wrote on a document's pages: its markup annotations with their replies.

use std::collections::HashMap;

use hayro::hayro_interpret::TransformExt;
use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object::{
    Array, Dict, Name, Object, ObjectIdentifier, Stream, String as PdfString,
};
use hayro::kurbo::{Affine, Point};

/// What a remark looks like on the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// A note put somewhere.
    Note,
    /// Words written straight onto the page.
    Text,
    Highlight,
    Underline,
    StrikeOut,
    /// A caret: something is to be put in here.
    Insert,
    /// Words to be struck out with what is to stand in their place.
    Replace,
    /// Lines, shapes and drawings.
    Drawing,
    Stamp,
    /// A file attached to the page.
    File,
}

/// What reviewers decided about a remark.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Accepted,
    Rejected,
    Cancelled,
    Completed,
}

/// A remark on a page.
#[derive(Clone, Debug, PartialEq)]
pub struct Remark {
    pub page: usize,
    /// Its boxes (left, top, right, bottom) in points from the page's top left corner, y down.
    pub areas: Vec<[f32; 4]>,
    pub mark: Mark,
    pub author: Option<String>,
    /// When it was last changed, in its writer's time: `2024-05-01 13:20`.
    pub date: Option<String>,
    pub text: Option<String>,
    pub color: Option<[u8; 3]>,
    pub state: Option<State>,
    /// 0 for a remark on the page, 1 for an answer to it, 2 for an answer to that.
    pub depth: u32,
}

/// Remarks read of one document.
const MAX_REMARKS: usize = 50_000;
const LONGEST: usize = 64 * 1024;
const HIDDEN: u32 = 2 | 32;

pub(crate) fn hidden(a: &Dict<'_>) -> bool {
    a.get::<u32>(b"F").unwrap_or(0) & HIDDEN != 0
}

/// A colour array: grey, RGB or CMYK. An empty one is "none".
pub(crate) fn color(a: &Dict<'_>, key: &[u8]) -> Option<[u8; 3]> {
    let c = a.get::<Vec<f64>>(key)?;
    let byte = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    match c[..] {
        [g] => Some([byte(g); 3]),
        [r, g, b] => Some([byte(r), byte(g), byte(b)]),
        [c, m, y, k] => Some([c, m, y].map(|v| byte((1.0 - v) * (1.0 - k)))),
        _ => None,
    }
}

/// A text string with its line ends.
pub(crate) fn text(d: &Dict<'_>, key: &[u8]) -> Option<String> {
    let whole = |b: &[u8]| {
        let s = crate::text::characters(b).replace("\r\n", "\n");
        let s: String = s
            .chars()
            .map(|c| if c == '\r' { '\n' } else { c })
            .filter(|c| *c == '\n' || *c == '\t' || !c.is_control())
            .take(LONGEST)
            .collect();
        let s = s.trim();
        (!s.is_empty()).then(|| s.to_owned())
    };
    match d.get::<Object<'_>>(key)? {
        Object::String(s) => whole(s.as_bytes()),
        Object::Stream(s) => whole(&s.decoded().ok()?),
        _ => None,
    }
}

/// `D:20240501132000+08'00'` as `2024-05-01 13:20`.
fn date(d: &Dict<'_>) -> Option<String> {
    let s = d
        .get::<PdfString<'_>>(b"M")
        .or_else(|| d.get::<PdfString<'_>>(b"CreationDate"))?;
    let s = crate::text::characters(s.as_bytes());
    let digits: String = s
        .trim()
        .trim_start_matches("D:")
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    let part = |from: usize, to: usize| digits.get(from..to);
    let day = format!("{}-{}-{}", part(0, 4)?, part(4, 6)?, part(6, 8)?);
    Some(match (part(8, 10), part(10, 12)) {
        (Some(h), Some(m)) => format!("{day} {h}:{m}"),
        _ => day,
    })
}

/// The name of the file a file specification stands for.
pub(crate) fn file_name(spec: &Object<'_>) -> Option<String> {
    let full = file_path(spec)?;
    let name = full.rsplit(['/', '\\']).next()?.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

/// The path a file specification gives.
pub(crate) fn file_path(spec: &Object<'_>) -> Option<String> {
    let full = match spec {
        Object::String(s) => crate::decode_text_string(s.as_bytes())?,
        Object::Dict(d) => [&b"UF"[..], b"F", b"Unix", b"DOS", b"Mac"]
            .iter()
            .find_map(|k| crate::decode_text_string(d.get::<PdfString<'_>>(k)?.as_bytes()))?,
        _ => return None,
    };
    (!full.trim().is_empty()).then_some(full)
}

/// The corners of an annotation's marked words, four points each: first the upper edge from left
/// to right, then the lower one.
pub(crate) fn quads(a: &Dict<'_>) -> Vec<[Point; 4]> {
    let q = a.get::<Vec<f64>>(b"QuadPoints").unwrap_or_default();
    q.chunks_exact(8)
        .map(|c| {
            let p = |i: usize| Point::new(c[2 * i], c[2 * i + 1]);
            let (a, b, c, d) = (p(0), p(1), p(2), p(3));
            // The standard goes around the box from the lower left; Acrobat, and everyone after
            // it, writes the upper edge and then the lower one.
            if (b - a).dot(d - c) >= 0.0 {
                [a, b, c, d]
            } else {
                [d, c, a, b]
            }
        })
        .collect()
}

pub(crate) fn bounds(points: impl IntoIterator<Item = Point>) -> Option<[f64; 4]> {
    let mut b: Option<[f64; 4]> = None;
    for p in points {
        let o = b.unwrap_or([p.x, p.y, p.x, p.y]);
        b = Some([o[0].min(p.x), o[1].min(p.y), o[2].max(p.x), o[3].max(p.y)]);
    }
    b.filter(|b| b.iter().all(|v| v.is_finite()))
}

pub(crate) fn rect(a: &Dict<'_>) -> Option<[f64; 4]> {
    let r = a.get::<Vec<f64>>(b"Rect").filter(|r| r.len() == 4)?;
    bounds([Point::new(r[0], r[1]), Point::new(r[2], r[3])])
}

fn mark(a: &Dict<'_>) -> Option<Mark> {
    Some(match a.get::<Name<'_>>(b"Subtype")?.as_str() {
        "Text" => Mark::Note,
        "FreeText" => Mark::Text,
        "Highlight" => Mark::Highlight,
        "Underline" | "Squiggly" => Mark::Underline,
        "StrikeOut" | "Redact" => Mark::StrikeOut,
        "Caret" => Mark::Insert,
        "Ink" | "Line" | "Square" | "Circle" | "Polygon" | "PolyLine" => Mark::Drawing,
        "Stamp" => Mark::Stamp,
        "FileAttachment" => Mark::File,
        _ => return None,
    })
}

fn state(a: &Dict<'_>) -> Option<State> {
    let s = crate::decode_text_string(a.get::<PdfString<'_>>(b"State")?.as_bytes())?;
    match s.as_str() {
        "Accepted" => Some(State::Accepted),
        "Rejected" => Some(State::Rejected),
        "Cancelled" => Some(State::Cancelled),
        "Completed" => Some(State::Completed),
        _ => None,
    }
}

/// An annotation while its page is being read.
struct Read {
    remark: Remark,
    /// The annotation it answers.
    answers: Option<usize>,
    /// Part of the one it answers rather than an answer: a caret with the words it replaces.
    part: bool,
    /// Says what was decided about the one it answers instead of saying something.
    decides: bool,
}

fn read(a: &Dict<'_>, page: usize, to_page: Affine) -> Option<Read> {
    let mark = mark(a)?;
    // AutoCAD hides the words of its line fonts in thousands of empty squares, so that they can
    // be searched for.
    let author = text(a, b"T");
    if author.as_deref() == Some("AutoCAD SHX Text") {
        return None;
    }
    let boxed = |b: [f64; 4]| {
        let ends = [
            to_page * Point::new(b[0], b[1]),
            to_page * Point::new(b[2], b[3]),
        ];
        bounds(ends).map(|b| b.map(|v| v as f32))
    };
    let mut areas: Vec<[f32; 4]> = quads(a)
        .into_iter()
        .filter_map(|q| boxed(bounds(q)?))
        .collect();
    if areas.is_empty() {
        areas.extend(rect(a).and_then(boxed));
    }
    let said = text(a, b"Contents");
    let said = if mark == Mark::File {
        let file = a.get::<Object<'_>>(b"FS").and_then(|f| file_name(&f));
        match (file, said) {
            (Some(f), Some(s)) if f != s => Some(format!("{f}\n{s}")),
            (f, s) => f.or(s),
        }
    } else {
        said
    };
    Some(Read {
        remark: Remark {
            page,
            areas,
            mark,
            author,
            date: date(a),
            text: said,
            color: color(a, b"C"),
            state: None,
            depth: 0,
        },
        answers: None,
        part: a
            .get::<Name<'_>>(b"RT")
            .is_some_and(|r| r.as_str() == "Group"),
        decides: a.contains_key(b"State") && a.contains_key(b"StateModel"),
    })
}

/// The remarks of page `index`, each followed by its answers, down the page.
fn of_page(pdf: &Pdf, index: usize, most: usize) -> Vec<Remark> {
    let Some(page) = pdf.pages().get(index) else {
        return Vec::new();
    };
    let to_page = page.initial_transform(true).to_kurbo();
    let annotations = page.raw().get::<Array<'_>>(b"Annots");
    let mut all: Vec<Read> = Vec::new();
    let mut ids: HashMap<ObjectIdentifier, usize> = HashMap::new();
    let mut asked = Vec::new();
    for a in annotations
        .iter()
        .flat_map(Array::filter_iter::<Dict<'_>>)
        .take(most)
    {
        // An answer is often hidden: only the one it belongs to has a place on the page.
        let to = a.get_ref(b"IRT").map(ObjectIdentifier::from);
        if to.is_none() && hidden(&a) {
            continue;
        }
        let Some(r) = read(&a, index, to_page) else {
            continue;
        };
        if let Some(id) = a.obj_id() {
            ids.insert(id, all.len());
        }
        asked.push((to, if r.decides { state(&a) } else { None }));
        all.push(r);
    }
    for (i, (to, _)) in asked.iter().enumerate() {
        all[i].answers = to.and_then(|to| ids.get(&to).copied()).filter(|p| *p != i);
    }
    // What belongs together says one thing.
    for i in 0..all.len() {
        let Some(p) = all[i].answers else { continue };
        if all[i].decides {
            all[p].remark.state = asked[i].1;
        } else if all[i].part {
            let said = all[i].remark.text.take();
            let to = &mut all[p].remark;
            if to.text.is_none() {
                to.text = said;
            }
            if to.mark == Mark::Insert && all[i].remark.mark == Mark::StrikeOut {
                let areas = std::mem::take(&mut all[i].remark.areas);
                all[p].remark.areas = areas;
                all[p].remark.mark = Mark::Replace;
            }
        }
    }
    let mut answers: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut first = Vec::new();
    for (i, r) in all.iter().enumerate() {
        match r.answers {
            _ if r.decides => {}
            Some(_) if r.part => {}
            Some(p) => answers.entry(p).or_default().push(i),
            None => first.push(i),
        }
    }
    let place = |i: &usize| {
        let a = all[*i].remark.areas.first().copied().unwrap_or_default();
        (a[1], a[0])
    };
    first.sort_by(|a, b| {
        let (a, b) = (place(a), place(b));
        a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
    });
    for list in answers.values_mut() {
        list.sort_by(|a, b| all[*a].remark.date.cmp(&all[*b].remark.date));
    }
    let mut out = Vec::new();
    // Still to be written, the next one last. Every answer is listed under one remark, so a ring
    // of them is never reached.
    let mut todo: Vec<(usize, u32)> = first.iter().rev().map(|i| (*i, 0)).collect();
    while let Some((i, depth)) = todo.pop() {
        let mut r = all[i].remark.clone();
        r.depth = depth;
        if depth > 0 {
            r.areas.clear();
        }
        out.push(r);
        let more = answers.get(&i).into_iter().flatten();
        todo.extend(more.rev().map(|k| (*k, depth + 1)));
    }
    out
}

pub(crate) fn all(pdf: &Pdf) -> Vec<Remark> {
    let mut out = Vec::new();
    for i in 0..pdf.pages().len() {
        if out.len() >= MAX_REMARKS {
            break;
        }
        out.append(&mut of_page(pdf, i, MAX_REMARKS - out.len()));
    }
    out
}

/// The files a document carries, by name.
pub(crate) fn attachments(pdf: &Pdf) -> Vec<String> {
    let xref = pdf.xref();
    let tree = xref
        .get::<Dict<'_>>(xref.root_id())
        .and_then(|c| c.get::<Dict<'_>>(b"Names"))
        .and_then(|n| n.get::<Dict<'_>>(b"EmbeddedFiles"));
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut todo: Vec<Dict<'_>> = tree.into_iter().collect();
    while let Some(node) = todo.pop() {
        if out.len() > 1000 || node.obj_id().is_some_and(|id| !seen.insert(id)) {
            continue;
        }
        if let Some(names) = node.get::<Array<'_>>(b"Names") {
            let mut it = names.iter::<Object<'_>>();
            while let (Some(key), Some(spec)) = (it.next(), it.next()) {
                let named = file_name(&spec).or_else(|| match key {
                    Object::String(s) => crate::decode_text_string(s.as_bytes()),
                    _ => None,
                });
                out.extend(named);
            }
        }
        if let Some(kids) = node.get::<Array<'_>>(b"Kids") {
            todo.extend(kids.filter_iter::<Dict<'_>>().take(10_000));
        }
    }
    out
}

/// Whether any page has sounds or videos to play, and whether any has a model to turn.
pub(crate) fn media(pdf: &Pdf) -> (bool, bool) {
    let mut seen = (false, false);
    for page in pdf.pages().iter() {
        let all = page.raw().get::<Array<'_>>(b"Annots");
        for a in all
            .iter()
            .flat_map(Array::filter_iter::<Dict<'_>>)
            .take(10_000)
        {
            let kind = a.get::<Name<'_>>(b"Subtype");
            match kind.as_ref().map_or("", |n| n.as_str()) {
                "3D" => seen.1 = true,
                "Movie" | "Sound" => seen.0 = true,
                // A button on a page can be of this kind too.
                "Screen" => {
                    let does = a.get::<Dict<'_>>(b"A");
                    let does = does.and_then(|d| d.get::<Name<'_>>(b"S"));
                    seen.0 |= does.is_some_and(|n| n.as_str() == "Rendition");
                }
                "RichMedia" => {
                    if turns(&a) {
                        seen.1 = true;
                    } else {
                        seen.0 = true;
                    }
                }
                _ => {}
            }
            if seen == (true, true) {
                return seen;
            }
        }
    }
    seen
}

/// Whether rich media shows a model.
fn turns(a: &Dict<'_>) -> bool {
    let all = a
        .get::<Dict<'_>>(b"RichMediaContent")
        .and_then(|c| c.get::<Array<'_>>(b"Configurations"));
    all.iter()
        .flat_map(Array::filter_iter::<Dict<'_>>)
        .filter_map(|c| c.get::<Name<'_>>(b"Subtype"))
        .any(|n| n.as_str() == "3D")
}

/// Whether the pages are only a stand-in for a form that is laid out by a program (XFA).
pub(crate) fn is_live_form(pdf: &Pdf) -> bool {
    let xref = pdf.xref();
    let Some(root) = xref.get::<Dict<'_>>(xref.root_id()) else {
        return false;
    };
    let form = root.get::<Dict<'_>>(b"AcroForm");
    let Some(xfa) = form.and_then(|f| f.get::<Object<'_>>(b"XFA")) else {
        return false;
    };
    if root.get::<bool>(b"NeedsRendering") == Some(true) {
        return true;
    }
    // Without the note in the catalog, the template tells: a live form has pages that grow.
    let says = |s: &Stream<'_>| {
        s.decoded().is_ok_and(|b| {
            let find = |w: &[u8]| b.windows(w.len()).any(|x| x == w);
            find(b"dynamicRender>required")
        })
    };
    match xfa {
        Object::Stream(s) => says(&s),
        Object::Array(a) => a.filter_iter::<Stream<'_>>().take(64).any(|s| says(&s)),
        _ => false,
    }
}
