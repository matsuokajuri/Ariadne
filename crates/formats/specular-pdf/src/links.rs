//! Where a document leads: the links on its pages and its outline (bookmarks).

use std::collections::{HashMap, HashSet};

use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object::{
    Array, Dict, MaybeRef, Name, Object, ObjectIdentifier, String as PdfString,
};
use hayro::kurbo::Point;

/// What following a link or a bookmark does.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// Shows a page of this document, from `top` points below its upper edge.
    Page { page: usize, top: Option<f32> },
    /// Opens an address.
    Uri(String),
}

/// A link of a page.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    /// The boxes that can be clicked (left, top, right, bottom) in points from the page's top
    /// left corner, y down.
    pub areas: Vec<[f32; 4]>,
    pub to: Target,
}

/// An entry of the outline.
#[derive(Clone, Debug, PartialEq)]
pub struct Bookmark {
    pub title: String,
    /// 0 at the top.
    pub depth: u32,
    pub page: Option<usize>,
}

const MAX_BOOKMARKS: usize = 50_000;
const MAX_DEPTH: u32 = 64;
const MAX_NAMES: usize = 200_000;
const MAX_LINKS: usize = 20_000;
const LONGEST_URI: usize = 8192;

/// A page and how far down it.
pub type Place = (usize, Option<f32>);

/// What destinations are looked up in.
#[derive(Default)]
pub(crate) struct Places {
    pages: HashMap<ObjectIdentifier, usize>,
    /// Named destinations: the page and the height on it (user space).
    names: HashMap<Vec<u8>, Place>,
    /// Quarters the pages are turned.
    turn: u8,
}

fn catalog(pdf: &Pdf) -> Option<Dict<'_>> {
    let xref = pdf.xref();
    xref.get::<Dict<'_>>(xref.root_id())
}

impl Places {
    pub(crate) fn new(pdf: &Pdf, turn: u8) -> Places {
        let mut p = Places {
            pages: pdf
                .pages()
                .iter()
                .enumerate()
                .filter_map(|(i, p)| Some((p.raw().obj_id()?, i)))
                .collect(),
            names: HashMap::new(),
            turn,
        };
        let Some(root) = catalog(pdf) else { return p };
        if let Some(old) = root.get::<Dict<'_>>(b"Dests") {
            for name in old.keys().take(MAX_NAMES) {
                if let Some(to) = old
                    .get::<Object<'_>>(name.as_ref())
                    .and_then(|o| p.place(&o))
                {
                    p.names.insert(name.as_ref().to_vec(), to);
                }
            }
        }
        if let Some(tree) = root
            .get::<Dict<'_>>(b"Names")
            .and_then(|n| n.get::<Dict<'_>>(b"Dests"))
        {
            p.tree(&tree, 0, &mut HashSet::new());
        }
        p
    }

    fn tree(&mut self, node: &Dict<'_>, depth: u32, seen: &mut HashSet<ObjectIdentifier>) {
        if depth > MAX_DEPTH
            || self.names.len() > MAX_NAMES
            || node.obj_id().is_some_and(|id| !seen.insert(id))
        {
            return;
        }
        if let Some(names) = node.get::<Array<'_>>(b"Names") {
            let mut it = names.iter::<Object<'_>>();
            while let (Some(key), Some(value)) = (it.next(), it.next()) {
                if let Object::String(key) = key
                    && let Some(to) = self.place(&value)
                {
                    self.names.insert(key.as_bytes().to_vec(), to);
                }
            }
        }
        if let Some(kids) = node.get::<Array<'_>>(b"Kids") {
            for k in kids.iter::<Dict<'_>>() {
                self.tree(&k, depth + 1, seen);
            }
        }
    }

    /// The page and the height on it that an explicit destination names.
    fn place(&self, o: &Object<'_>) -> Option<Place> {
        let a = match o {
            Object::Array(a) => a.clone(),
            Object::Dict(d) => d.get::<Array<'_>>(b"D")?,
            _ => return None,
        };
        let page = match a.raw_iter().next()? {
            MaybeRef::Ref(r) => *self.pages.get(&r.into())?,
            // Wrong within a document, but written and understood.
            MaybeRef::NotRef(Object::Number(n)) => n.as_f64() as usize,
            MaybeRef::NotRef(_) => return None,
        };
        let rest: Vec<Object<'_>> = a.iter::<Object<'_>>().skip(1).collect();
        let kind = match rest.first() {
            Some(Object::Name(n)) => n.as_str().to_owned(),
            _ => String::new(),
        };
        let at = match kind.as_str() {
            "XYZ" => 2,
            "FitH" | "FitBH" => 1,
            "FitR" => 4,
            _ => return Some((page, None)),
        };
        let top = match rest.get(at) {
            Some(Object::Number(n)) => Some(n.as_f64() as f32),
            _ => None,
        };
        Some((page, top))
    }

    fn destination(&self, pdf: &Pdf, o: &Object<'_>) -> Option<Target> {
        let place = match o {
            Object::String(s) => *self.names.get(s.as_bytes())?,
            Object::Name(n) => *self.names.get(n.as_ref())?,
            o => self.place(o)?,
        };
        let (page, top) = below(pdf, place, self.turn)?;
        Some(Target::Page { page, top })
    }

    pub(crate) fn named(&self, pdf: &Pdf) -> HashMap<Vec<u8>, Place> {
        let all = self.names.iter();
        all.filter_map(|(n, p)| Some((n.clone(), below(pdf, *p, self.turn)?)))
            .collect()
    }

    /// Where a link annotation or an outline entry leads.
    fn follow(&self, pdf: &Pdf, d: &Dict<'_>) -> Option<Target> {
        if let Some(o) = d.get::<Object<'_>>(b"Dest") {
            return self.destination(pdf, &o);
        }
        let action = d.get::<Dict<'_>>(b"A")?;
        match action.get::<Name<'_>>(b"S")?.as_str() {
            "GoTo" => self.destination(pdf, &action.get::<Object<'_>>(b"D")?),
            "URI" => {
                let s = action.get::<PdfString<'_>>(b"URI")?;
                let b = s.as_bytes();
                (b.len() <= LONGEST_URI)
                    .then(|| crate::decode_text_string(b))
                    .flatten()
                    .map(Target::Uri)
            }
            // Another document, or anything else on the reader's computer.
            "GoToR" | "Launch" => {
                let spec = action.get::<Object<'_>>(b"F").or_else(|| {
                    let win = action.get::<Dict<'_>>(b"Win")?;
                    win.get::<Object<'_>>(b"F")
                })?;
                let to = crate::remarks::file_path(&spec)?;
                (to.len() <= LONGEST_URI).then(|| Target::Uri(beside(&to)))
            }
            _ => None,
        }
    }

    /// Where the actions that count from the page they are on lead.
    fn turn(pdf: &Pdf, d: &Dict<'_>, page: usize) -> Option<Target> {
        let action = d.get::<Dict<'_>>(b"A")?;
        if action.get::<Name<'_>>(b"S")?.as_str() != "Named" {
            return None;
        }
        let last = pdf.pages().len().checked_sub(1)?;
        let page = match action.get::<Name<'_>>(b"N")?.as_str() {
            "NextPage" => (page + 1).min(last),
            "PrevPage" => page.saturating_sub(1),
            "FirstPage" => 0,
            "LastPage" => last,
            _ => return None,
        };
        Some(Target::Page { page, top: None })
    }
}

/// The path of a file as an address: `/C/a/b.pdf` is on drive C, others count from the document.
fn beside(path: &str) -> String {
    let path = path.trim().replace('\\', "/");
    let b = path.as_bytes();
    let whole = |rest: &str, drive: u8| format!("file:///{}:/{rest}", char::from(drive));
    let (head, path) = match b {
        [b'/', d, b'/', ..] if d.is_ascii_alphabetic() => (whole("", *d), path[3..].to_owned()),
        [d, b':', b'/', ..] if d.is_ascii_alphabetic() => (whole("", *d), path[3..].to_owned()),
        [b'/', b'/', ..] => ("file:".to_owned(), path.clone()),
        _ => (String::new(), path.clone()),
    };
    let mut out = head;
    for c in path.chars() {
        match c {
            '%' => out.push_str("%25"),
            '#' => out.push_str("%23"),
            '?' => out.push_str("%3F"),
            c => out.push(c),
        }
    }
    out
}

/// A height in user space as points below the page's upper edge.
fn below(pdf: &Pdf, (page, top): Place, turn: u8) -> Option<Place> {
    let p = pdf.pages().get(page)?;
    // Lying on its side, a page is shown from its top.
    let top = top.filter(|_| turn.is_multiple_of(2)).map(|y| {
        let at = crate::placed(p, turn) * Point::new(0.0, f64::from(y));
        at.y as f32
    });
    Some((page, top))
}

pub(crate) fn links(pdf: &Pdf, places: &Places, (index, turn): (usize, u8)) -> Option<Vec<Link>> {
    let page = pdf.pages().get(index)?;
    let to_page = crate::placed(page, turn);
    let boxed = |x: &[f64]| -> [f32; 4] {
        let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for p in x.chunks_exact(2) {
            let p = to_page * Point::new(p[0], p[1]);
            let (x, y) = (p.x as f32, p.y as f32);
            b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
        }
        b
    };
    let mut out = Vec::new();
    let annotations = page.raw().get::<Array<'_>>(b"Annots");
    for a in annotations
        .iter()
        .flat_map(Array::filter_iter::<Dict<'_>>)
        .take(MAX_LINKS)
    {
        if a.get::<Name<'_>>(b"Subtype")
            .is_none_or(|n| n.as_str() != "Link")
        {
            continue;
        }
        let to = places
            .follow(pdf, &a)
            .or_else(|| Places::turn(pdf, &a, index));
        let Some(to) = to else {
            continue;
        };
        let rect = a.get::<Vec<f64>>(b"Rect").filter(|r| r.len() == 4);
        let quads = a
            .get::<Vec<f64>>(b"QuadPoints")
            .filter(|q| q.len() >= 8)
            .unwrap_or_default();
        let mut areas: Vec<[f32; 4]> = quads.chunks_exact(8).map(boxed).collect();
        if areas.is_empty()
            && let Some(r) = rect
        {
            areas.push(boxed(&r));
        }
        out.push(Link { areas, to });
    }
    Some(out)
}

pub(crate) fn outline(pdf: &Pdf, places: &Places) -> Vec<Bookmark> {
    let mut out = Vec::new();
    let first = catalog(pdf)
        .and_then(|c| c.get::<Dict<'_>>(b"Outlines"))
        .and_then(|o| o.get::<Dict<'_>>(b"First"));
    // Entries still to be read, the next one last.
    let mut todo: Vec<(Dict<'_>, u32)> = first.map(|d| (d, 0)).into_iter().collect();
    let mut seen = HashSet::new();
    while let Some((d, depth)) = todo.pop() {
        if out.len() >= MAX_BOOKMARKS || d.obj_id().is_some_and(|id| !seen.insert(id)) {
            continue;
        }
        let title = d
            .get::<PdfString<'_>>(b"Title")
            .and_then(|s| crate::decode_text_string(s.as_bytes()))
            .unwrap_or_default();
        let page = match places.follow(pdf, &d) {
            Some(Target::Page { page, .. }) => Some(page),
            _ => None,
        };
        if let Some(next) = d.get::<Dict<'_>>(b"Next") {
            todo.push((next, depth));
        }
        if depth < MAX_DEPTH
            && let Some(child) = d.get::<Dict<'_>>(b"First")
        {
            todo.push((child, depth + 1));
        }
        out.push(Bookmark { title, depth, page });
    }
    out
}
