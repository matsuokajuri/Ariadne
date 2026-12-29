//! Pages of one PDF for use inside another: each becomes a form XObject (ISO 32000-1 §8.10)
//! that stands upright with its lower left corner at the origin, one unit a point. What the
//! pages refer to is copied with new numbers; annotations are drawn into the page.

use std::collections::HashMap;
use std::fmt::Write as _;

use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object::{Array, Dict, MaybeRef, Name, Object, ObjectIdentifier, Stream};
use hayro::hayro_syntax::page::Page;
use hayro::hayro_syntax::xref::XRef;

/// Bytes copied at most.
const MOST: usize = 1 << 30;
/// Arrays and dictionaries inside each other.
const DEEPEST: usize = 64;

/// What [`take`] found.
#[derive(Default)]
pub struct Taken {
    /// The bodies of the objects, numbered one after another from the number given.
    pub objects: Vec<Vec<u8>>,
    /// For each page asked for: the number of its form and its width and height; `None` when
    /// the file has no such page.
    pub pages: Vec<Option<(usize, [f64; 2])>>,
}

/// `pages` (from zero) of the PDF `data` as objects numbered from `first`. `None` when it
/// cannot be read, or not without a password.
pub fn take(data: &[u8], pages: &[usize], first: usize) -> Option<Taken> {
    let pdf = Pdf::new(data.to_vec()).ok()?;
    let mut copy = Copy {
        xref: pdf.xref(),
        first,
        out: Vec::new(),
        known: HashMap::new(),
        queue: Vec::new(),
        bytes: 0,
    };
    let mut done: HashMap<usize, Option<(usize, [f64; 2])>> = HashMap::new();
    let mut found = Vec::new();
    for n in pages {
        let own = *done
            .entry(*n)
            .or_insert_with(|| Some(copy.page(pdf.pages().get(*n)?)));
        found.push(own);
    }
    copy.follow();
    Some(Taken {
        objects: copy.out,
        pages: found,
    })
}

struct Copy<'a> {
    xref: &'a XRef,
    first: usize,
    out: Vec<Vec<u8>>,
    known: HashMap<ObjectIdentifier, usize>,
    /// Numbered, but not written yet.
    queue: Vec<(ObjectIdentifier, usize)>,
    bytes: usize,
}

impl<'a> Copy<'a> {
    fn reserve(&mut self) -> usize {
        self.out.push(b"null".to_vec());
        self.first + self.out.len() - 1
    }

    fn put(&mut self, id: usize, body: Vec<u8>) {
        self.bytes += body.len();
        self.out[id - self.first] = body;
    }

    fn page(&mut self, page: &Page<'a>) -> (usize, [f64; 2]) {
        let area = page.intersected_crop_box();
        let (w, h) = page.render_dimensions();
        let place = page.initial_transform(false).as_coeffs();
        let mut body = b"q\n".to_vec();
        body.extend_from_slice(page.page_stream().unwrap_or_default());
        body.extend_from_slice(b"\nQ\n");
        let mut marks = String::new();
        self.annotations(page, &mut body, &mut marks);

        let mut o = String::from("<</Type/XObject/Subtype/Form/BBox[");
        for v in [area.x0, area.y0, area.x1, area.y1] {
            let _ = write!(o, "{v} ");
        }
        o.push_str("]/Matrix[");
        for v in place {
            let _ = write!(o, "{v} ");
        }
        o.push_str("]/Group<</S/Transparency>>/Resources<<");
        let mut o = o.into_bytes();
        let own = page.resources();
        for (name, d) in [
            ("ExtGState", &own.ext_g_states),
            ("Font", &own.fonts),
            ("Properties", &own.properties),
            ("ColorSpace", &own.color_spaces),
            ("Pattern", &own.patterns),
            ("Shading", &own.shadings),
        ] {
            if !d.is_empty() {
                o.extend_from_slice(format!("/{name}").as_bytes());
                self.dict(d, &mut o, 0, "");
            }
        }
        o.extend_from_slice(b"/XObject");
        self.dict(&own.x_objects, &mut o, 0, &marks);
        o.extend_from_slice(format!(">>/Length {}>>stream\n", body.len()).as_bytes());
        o.extend_from_slice(&body);
        o.extend_from_slice(b"\nendstream");
        let id = self.reserve();
        self.put(id, o);
        (id, [f64::from(w), f64::from(h)])
    }

    /// The annotations as they look: their names go to `marks`, how to draw them to `body`.
    fn annotations(&mut self, page: &Page<'a>, body: &mut Vec<u8>, marks: &mut String) {
        let Some(all) = page.raw().get::<Array<'_>>(b"Annots".as_slice()) else {
            return;
        };
        for (n, a) in all.iter::<Dict<'_>>().enumerate().take(1 << 16) {
            let flags = a.get::<i32>(b"F".as_slice()).unwrap_or(0);
            let popup = a
                .get::<Name<'_>>(b"Subtype".as_slice())
                .is_some_and(|s| *s == *b"Popup");
            // Hidden, or not for the screen.
            if popup || flags & 0b10_0010 != 0 {
                continue;
            }
            let Some((look, how)) = look(&a) else {
                continue;
            };
            let id = self.numbered(look.obj_id());
            let _ = write!(marks, "/AriadneMark{n} {id} 0 R");
            let mut line = String::from("q ");
            for v in how {
                let _ = write!(line, "{v} ");
            }
            let _ = writeln!(line, "cm /AriadneMark{n} Do Q");
            body.extend_from_slice(line.as_bytes());
        }
    }

    fn numbered(&mut self, id: ObjectIdentifier) -> usize {
        if let Some(n) = self.known.get(&id) {
            return *n;
        }
        let n = self.reserve();
        self.known.insert(id, n);
        self.queue.push((id, n));
        n
    }

    fn follow(&mut self) {
        while let Some((id, n)) = self.queue.pop() {
            if self.bytes > MOST {
                return;
            }
            let mut o = Vec::new();
            match self.xref.get::<Object<'_>>(id) {
                Some(v) => self.value(&v, &mut o, 0),
                None => o.extend_from_slice(b"null"),
            }
            self.put(n, o);
        }
    }

    fn any(&mut self, v: &MaybeRef<Object<'a>>, out: &mut Vec<u8>, deep: usize) {
        match v {
            MaybeRef::Ref(r) => {
                let n = self.numbered((*r).into());
                out.extend_from_slice(format!("{n} 0 R").as_bytes());
            }
            MaybeRef::NotRef(v) => self.value(v, out, deep),
        }
    }

    fn value(&mut self, v: &Object<'a>, out: &mut Vec<u8>, deep: usize) {
        if deep > DEEPEST {
            out.extend_from_slice(b"null");
            return;
        }
        match v {
            Object::Null(_) => out.extend_from_slice(b"null"),
            Object::Boolean(b) => out.extend_from_slice(b.to_string().as_bytes()),
            Object::Number(n) => {
                let v = n.as_f64();
                let v = if v.is_finite() { v } else { 0.0 };
                out.extend_from_slice(v.to_string().as_bytes());
            }
            Object::String(s) => {
                out.push(b'<');
                for b in s.as_bytes() {
                    out.extend_from_slice(format!("{b:02X}").as_bytes());
                }
                out.push(b'>');
            }
            Object::Name(n) => name(n, out),
            Object::Array(a) => {
                out.push(b'[');
                for v in a.raw_iter() {
                    self.any(&v, out, deep + 1);
                    out.push(b' ');
                }
                out.push(b']');
            }
            Object::Dict(d) => self.dict(d, out, deep, ""),
            Object::Stream(s) => {
                let data = s.raw_data();
                let more = format!("/Length {}", data.len());
                self.dict(s.dict(), out, deep, &more);
                out.extend_from_slice(b"stream\n");
                out.extend_from_slice(&data);
                out.extend_from_slice(b"\nendstream");
            }
        }
    }

    /// `more` goes in as it is.
    fn dict(&mut self, d: &Dict<'a>, out: &mut Vec<u8>, deep: usize, more: &str) {
        out.extend_from_slice(b"<<");
        for (k, v) in d.entries() {
            // They lead back to the whole file, or are given anew.
            let skip: [&[u8]; 6] = [
                b"Parent",
                b"StructParent",
                b"StructParents",
                b"Metadata",
                b"PieceInfo",
                b"Length",
            ];
            if skip.contains(&&*k) {
                continue;
            }
            name(&k, out);
            out.push(b' ');
            self.any(&v, out, deep + 1);
        }
        out.extend_from_slice(more.as_bytes());
        out.extend_from_slice(b">>");
    }
}

fn name(n: &Name<'_>, out: &mut Vec<u8>) {
    out.push(b'/');
    for b in n.iter() {
        if b.is_ascii_graphic() && !b"#()<>[]{}/%".contains(b) {
            out.push(*b);
        } else {
            out.extend_from_slice(format!("#{b:02X}").as_bytes());
        }
    }
}

/// How an annotation looks normally, and the matrix that puts it on the page (§12.5.5).
fn look<'a>(a: &Dict<'a>) -> Option<(Stream<'a>, [f64; 6])> {
    let four = |d: &Dict<'_>, k: &str| -> Option<[f64; 4]> {
        let v: Vec<f64> = d.get::<Array<'_>>(k)?.iter::<f64>().collect();
        let [a, b, c, d] = v[..] else { return None };
        Some([a.min(c), b.min(d), a.max(c), b.max(d)])
    };
    let all = a.get::<Dict<'_>>(b"AP".as_slice())?;
    let look = match all.get::<Object<'_>>(b"N".as_slice())? {
        Object::Stream(s) => s,
        Object::Dict(d) => {
            let state = a.get::<Name<'_>>(b"AS".as_slice())?;
            d.get::<Stream<'_>>(&*state)?
        }
        _ => return None,
    };
    let to = four(a, "Rect")?;
    let area = four(look.dict(), "BBox")?;
    let m: Vec<f64> = look
        .dict()
        .get::<Array<'_>>(b"Matrix".as_slice())
        .map(|m| m.iter::<f64>().collect())
        .unwrap_or_default();
    let m: [f64; 6] = m.try_into().unwrap_or([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    let corners = [(0, 1), (2, 1), (2, 3), (0, 3)].map(|(x, y)| {
        let (x, y) = (area[x], area[y]);
        [m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]]
    });
    let range = |k: usize| {
        let all = corners.map(|c| c[k]);
        let low = all.into_iter().fold(f64::INFINITY, f64::min);
        (low, all.into_iter().fold(f64::NEG_INFINITY, f64::max))
    };
    let ((x0, x1), (y0, y1)) = (range(0), range(1));
    let scale = |long: f64, to: f64| if long > 0.0 { to / long } else { 1.0 };
    let (sx, sy) = (scale(x1 - x0, to[2] - to[0]), scale(y1 - y0, to[3] - to[1]));
    Some((look, [sx, 0.0, 0.0, sy, to[0] - x0 * sx, to[1] - y0 * sy]))
}
