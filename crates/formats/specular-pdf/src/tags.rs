//! What a tagged document says of a page's content: which parts are headings, and what its
//! pictures show.

use std::collections::HashSet;

use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object::{
    Array, Dict, MaybeRef, Name, Object, ObjectIdentifier, String as PdfString,
};
use hayro::kurbo::Rect;

/// What a part of a page is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tag {
    /// A heading and its level, from 1.
    Heading(u8),
    /// A picture or a formula, and the words that stand for it.
    Shows(String),
}

/// How deep the structure is followed.
const MAX_DEPTH: usize = 64;
/// The longest text taken for a picture.
const LONGEST: usize = 4000;

/// The numbers a tagged page gives its parts, in drawing order, and the box of each.
#[derive(Default)]
pub(crate) struct Pieces(Vec<(i64, Rect)>);

impl Pieces {
    pub(crate) fn add(&mut self, id: i64, area: Rect) {
        match self.0.last_mut() {
            Some((last, r)) if *last == id => *r = r.union(area),
            _ => self.0.push((id, area)),
        }
    }
}

fn number(o: &Object<'_>) -> Option<i64> {
    match o {
        Object::Number(n) => Some(n.as_i64()),
        _ => None,
    }
}

/// What `key` leads to in a number tree.
fn lookup<'a>(node: &Dict<'a>, key: i64, depth: usize) -> Option<Array<'a>> {
    if let Some(list) = node.get::<Array<'_>>(b"Nums") {
        let mut it = list.iter::<Object<'_>>();
        while let (Some(k), Some(v)) = (it.next(), it.next()) {
            if number(&k) == Some(key) {
                return match v {
                    Object::Array(a) => Some(a),
                    _ => None,
                };
            }
        }
    }
    if depth >= MAX_DEPTH {
        return None;
    }
    let kids = node.get::<Array<'_>>(b"Kids")?;
    kids.filter_iter::<Dict<'_>>().find_map(|kid| {
        let ends = kid.get::<Array<'_>>(b"Limits");
        let ends: Vec<i64> = ends.map_or(Vec::new(), |l| {
            l.iter::<Object<'_>>().filter_map(|o| number(&o)).collect()
        });
        match ends[..] {
            [from, to] if !(from..=to).contains(&key) => None,
            _ => lookup(&kid, key, depth + 1),
        }
    })
}

/// What the name of a kind of element stands for in the end.
fn kind(name: Name<'_>, roles: Option<&Dict<'_>>) -> Vec<u8> {
    let mut name = name.as_ref().to_vec();
    for _ in 0..8 {
        match roles.and_then(|r| r.get::<Name<'_>>(&name)) {
            Some(n) if n.as_ref() != name => name = n.as_ref().to_vec(),
            _ => break,
        }
    }
    name
}

/// The element a piece belongs to that says something of it, and what.
fn told(mut e: Dict<'_>, roles: Option<&Dict<'_>>, out: &mut Vec<(Option<ObjectIdentifier>, Tag)>) {
    let mut seen = HashSet::new();
    let (mut shows, mut heading) = (false, false);
    for _ in 0..MAX_DEPTH {
        if e.obj_id().is_some_and(|id| !seen.insert(id)) {
            return;
        }
        let kind = e.get::<Name<'_>>(b"S").map(|n| kind(n, roles));
        let kind = kind.unwrap_or_default();
        if !shows
            && matches!(&kind[..], b"Figure" | b"Formula")
            && let Some(alt) = e.get::<PdfString<'_>>(b"Alt")
        {
            shows = true;
            let alt = crate::decode_text_string(alt.as_bytes()).unwrap_or_default();
            let alt = alt.split_whitespace().collect::<Vec<_>>().join(" ");
            out.push((e.obj_id(), Tag::Shows(alt.chars().take(LONGEST).collect())));
        }
        let level = match kind[..] {
            [b'H', n @ b'1'..=b'9'] => Some((n - b'0').min(6)),
            _ if kind == b"H" || kind == b"Title" => Some(1),
            _ => None,
        };
        if let (Some(level), false) = (level, heading) {
            heading = true;
            out.push((e.obj_id(), Tag::Heading(level)));
        }
        match e.get::<Dict<'_>>(b"P") {
            Some(up) => e = up,
            None => return,
        }
    }
}

/// What the document says of `pieces` of page `index`, and the box of each part.
pub(crate) fn read(pdf: &Pdf, index: usize, pieces: &Pieces) -> Vec<(Tag, [f32; 4])> {
    let find = || {
        let xref = pdf.xref();
        let tree = xref
            .get::<Dict<'_>>(xref.root_id())?
            .get::<Dict<'_>>(b"StructTreeRoot")?;
        let key = pdf
            .pages()
            .get(index)?
            .raw()
            .get::<Object<'_>>(b"StructParents")?;
        let own = lookup(&tree.get(b"ParentTree")?, number(&key)?, 0)?;
        let own: Vec<_> = own.raw_iter().collect();
        Some((own, tree.get::<Dict<'_>>(b"RoleMap")))
    };
    if pieces.0.is_empty() {
        return Vec::new();
    }
    let Some((own, roles)) = find() else {
        return Vec::new();
    };
    let mut parts: Vec<(Option<ObjectIdentifier>, Tag, Rect)> = Vec::new();
    let mut last: (i64, Vec<(Option<ObjectIdentifier>, Tag)>) = (-1, Vec::new());
    for (id, area) in &pieces.0 {
        if last.0 != *id {
            let e = usize::try_from(*id).ok().and_then(|i| own.get(i));
            let e = match e {
                Some(MaybeRef::Ref(r)) => pdf.xref().get::<Dict<'_>>((*r).into()),
                Some(MaybeRef::NotRef(Object::Dict(d))) => Some(d.clone()),
                _ => None,
            };
            last = (*id, Vec::new());
            if let Some(e) = e {
                told(e, roles.as_ref(), &mut last.1);
            }
        }
        for (key, tag) in &last.1 {
            match parts.iter_mut().rev().find(|p| p.0 == *key && p.1 == *tag) {
                Some(p) => p.2 = p.2.union(*area),
                None => parts.push((*key, tag.clone(), *area)),
            }
        }
    }
    let area = |r: Rect| [r.x0 as f32, r.y0 as f32, r.x1 as f32, r.y1 as f32];
    parts.into_iter().map(|(_, t, r)| (t, area(r))).collect()
}
