//! PDFs that stop early (a download that broke off) or whose end is damaged. Such a file has
//! lost its cross-reference table and, as most write them last, its catalog and page tree: a
//! new end with all three is made from the objects that are there, so the pages whose content
//! arrived can be read.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object::{ObjectIdentifier, Stream};
use memchr::memmem;

/// Larger files are not copied for this.
const MAX_BYTES: usize = 1 << 30;
const MAX_OBJECTS: usize = 4_000_000;
/// Page tree nodes one in another.
const MAX_DEPTH: usize = 64;
/// Attributes a page may have from the nodes above it.
const PASSED_ON: [&[u8]; 4] = [b"Resources", b"MediaBox", b"CropBox", b"Rotate"];

/// What became of a file that stops early.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mended {
    /// How many pages the whole file had, where it says so.
    pub all: Option<usize>,
    /// How many of those there are miss some of their content, fonts or pictures.
    pub lacking: usize,
}

/// Whether the file stops before its end: nothing near it says where the cross-reference
/// table is, or a linearized file is shorter than it says.
pub(crate) fn is_cut(data: &[u8]) -> bool {
    let end = &data[data.len().saturating_sub(1 << 16)..];
    memmem::rfind(end, b"startxref")
        // A change added after that did not arrive whole.
        .is_none_or(|i| memmem::find(&end[i..], b" obj").is_some())
        || linearized(data)
            .and_then(|d| number(get(&d, b"L")?))
            .is_some_and(|whole: usize| whole > data.len())
}

/// The dictionary a linearized file starts with.
fn linearized(data: &[u8]) -> Option<Entries<'_>> {
    let head = &data[..data.len().min(2048)];
    let at = memmem::find(head, b"/Linearized")?;
    let start = memmem::rfind(&head[..at], b"<<")?;
    entries(&head[start..])
}

type Entries<'a> = Vec<(&'a [u8], &'a [u8])>;

fn is_space(b: u8) -> bool {
    matches!(b, 0 | 9 | 10 | 12 | 13 | 32)
}

fn is_delimiter(b: u8) -> bool {
    matches!(
        b,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
    )
}

fn skip_space(b: &[u8], mut i: usize) -> usize {
    while let Some(&c) = b.get(i) {
        if c == b'%' {
            while b.get(i).is_some_and(|c| !matches!(c, 10 | 13)) {
                i += 1;
            }
        } else if is_space(c) {
            i += 1;
        } else {
            break;
        }
    }
    i
}

/// Where the value at `i` ends; `None` if it does not. A reference is one value.
fn value_end(b: &[u8], i: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut i = i;
    loop {
        i = skip_space(b, i);
        match *b.get(i)? {
            b'<' if b.get(i + 1) == Some(&b'<') => {
                depth += 1;
                i += 2;
            }
            b'>' if b.get(i + 1) == Some(&b'>') => {
                depth = depth.checked_sub(1)?;
                i += 2;
            }
            b'[' => {
                depth += 1;
                i += 1;
            }
            b']' => {
                depth = depth.checked_sub(1)?;
                i += 1;
            }
            b'<' => i += b[i..].iter().position(|&c| c == b'>')? + 1,
            b'(' => {
                let mut open = 0usize;
                loop {
                    match *b.get(i)? {
                        b'\\' => i += 1,
                        b'(' => open += 1,
                        b')' => open -= 1,
                        _ => {}
                    }
                    i += 1;
                    if open == 0 {
                        break;
                    }
                }
            }
            b'/' => i = word_end(b, i + 1),
            b'>' | b')' | b'{' | b'}' => return None,
            c => {
                let end = word_end(b, i);
                i = end;
                // `12 0 R`
                if depth == 0 && c.is_ascii_digit() {
                    let second = skip_space(b, end);
                    let after = word_end(b, second);
                    let r = skip_space(b, after);
                    if after > second
                        && b[second..after].iter().all(u8::is_ascii_digit)
                        && b.get(r) == Some(&b'R')
                        && word_end(b, r) == r + 1
                    {
                        i = r + 1;
                    }
                }
            }
        }
        if depth == 0 {
            return Some(i);
        }
    }
}

fn word_end(b: &[u8], i: usize) -> usize {
    let rest = b.get(i..).unwrap_or_default();
    let n = rest.iter().position(|&c| is_space(c) || is_delimiter(c));
    i + n.unwrap_or(rest.len())
}

/// The entries of the dictionary `b` starts with.
fn entries(b: &[u8]) -> Option<Entries<'_>> {
    let mut i = skip_space(b, 0);
    if !b.get(i..)?.starts_with(b"<<") {
        return None;
    }
    i += 2;
    let mut out = Vec::new();
    loop {
        i = skip_space(b, i);
        match *b.get(i)? {
            b'/' => {
                let end = word_end(b, i + 1);
                let from = skip_space(b, end);
                let to = value_end(b, from)?;
                out.push((&b[i + 1..end], &b[from..to]));
                i = to;
            }
            b'>' => return Some(out),
            _ => return None,
        }
    }
}

fn get<'a>(d: &Entries<'a>, key: &[u8]) -> Option<&'a [u8]> {
    d.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}

fn number<T: std::str::FromStr>(v: &[u8]) -> Option<T> {
    std::str::from_utf8(v).ok()?.trim().parse().ok()
}

/// The objects a value refers to, anywhere in it.
fn references(v: &[u8]) -> Vec<u32> {
    let mut out = Vec::new();
    // The two numbers before.
    let mut last: [Option<u32>; 2] = [None, None];
    let mut i = 0;
    loop {
        i = skip_space(v, i);
        let Some(&c) = v.get(i) else { return out };
        let word = word_end(v, i);
        last = match c {
            b'(' | b'<' if v.get(i + 1) != Some(&b'<') => {
                i = value_end(v, i).unwrap_or(v.len());
                [None, None]
            }
            b'/' => {
                i = word_end(v, i + 1);
                [None, None]
            }
            _ if word == i => {
                // `<<` is not the start of a string.
                i += if v[i..].starts_with(b"<<") { 2 } else { 1 };
                [None, None]
            }
            _ => {
                let w = &v[i..word];
                i = word;
                if w == b"R" {
                    out.extend(last[0]);
                }
                [last[1], number(w)]
            }
        };
    }
}

#[derive(Clone, Copy, Debug)]
enum Place {
    /// Where it starts.
    File(usize),
    /// Which stream of objects it is in, and its place there.
    Stream(u32, u32),
}

/// What is known of an object.
#[derive(Default)]
struct Node<'a> {
    kind: &'a [u8],
    dict: Entries<'a>,
}

struct Scan {
    /// By number: its generation and place. The last one with a number holds.
    objects: BTreeMap<u32, (u32, usize)>,
    /// Trailers' dictionaries.
    trailers: Vec<usize>,
    /// What an object that the file stops in needs to end.
    close: &'static [u8],
    /// The stream the file stops in.
    broken: Option<u32>,
}

/// Finds the objects of a file by their `12 0 obj`.
fn scan(data: &[u8]) -> Scan {
    let mut objects = BTreeMap::new();
    let mut trailers = Vec::new();
    let mut close: &[u8] = b"";
    let mut broken = None;
    // The next of each word, looked for again only once it is behind.
    let next = |word: &'static [u8]| {
        let finder = memmem::Finder::new(word);
        let mut found = Some(0);
        move |from: usize| {
            if found.is_some_and(|f| f < from || f == 0) {
                found = finder.find(&data[from..]).map(|i| from + i);
            }
            found
        }
    };
    let mut next_object = next(b"obj");
    let mut next_end = next(b"endobj");
    let mut next_stream = next(b"stream");
    let mut next_stream_end = next(b"endstream");
    let mut at = 0;
    while let Some(word) = next_object(at) {
        at = word + 3;
        let Some((num, generation, start)) = header(data, word) else {
            continue;
        };
        if objects.len() >= MAX_OBJECTS {
            break;
        }
        objects.insert(num, (generation, start));
        let end = next_end(at);
        match next_stream(at) {
            // What is in a stream is not looked at.
            Some(s)
                if end.is_none_or(|e| s < e)
                    && matches!(data.get(s + 6), None | Some(10 | 13 | 32)) =>
            {
                match next_stream_end(s) {
                    Some(e) => at = e + 9,
                    None => {
                        close = b"\nendstream\nendobj\n";
                        broken = Some(num);
                        break;
                    }
                }
            }
            _ => match end {
                Some(e) => at = e + 6,
                None => {
                    // Cut in the middle of its dictionary, perhaps.
                    let body = &data[at..];
                    if value_end(body, 0).is_none_or(|e| e >= body.len()) {
                        objects.remove(&num);
                    }
                    // Or between it and its stream.
                    if entries(body).is_some_and(|d| get(&d, b"Length").is_some()) {
                        broken = Some(num);
                    }
                    close = b"\nendobj\n";
                    break;
                }
            },
        }
    }
    let mut from = 0;
    while let Some(i) = memmem::find(&data[from..], b"trailer") {
        from += i + 7;
        trailers.push(from);
        if trailers.len() > 256 {
            break;
        }
    }
    Scan {
        objects,
        trailers,
        close,
        broken,
    }
}

/// The number and generation before the `obj` at `word`, and where they start.
fn header(data: &[u8], word: usize) -> Option<(u32, u32, usize)> {
    let back = |mut i: usize, f: fn(u8) -> bool| {
        while i > 0 && f(data[i - 1]) {
            i -= 1;
        }
        i
    };
    let digit = |b: u8| b.is_ascii_digit();
    let a = back(word, is_space);
    let b = back(a, digit);
    let c = back(b, is_space);
    let d = back(c, digit);
    if b == a || c == b || d == c || c - d > 10 {
        return None;
    }
    Some((number(&data[d..c])?, number(&data[b..a])?, d))
}

/// Which objects miss something, or lead to one that does.
struct Lacks<'a> {
    /// What an object is, without its stream.
    text: &'a dyn Fn(u32) -> Option<&'a [u8]>,
    broken: Option<u32>,
    known: HashMap<u32, bool>,
}

impl Lacks<'_> {
    fn any(&mut self, value: &[u8], depth: usize) -> bool {
        references(value).into_iter().any(|n| self.one(n, depth))
    }

    fn one(&mut self, n: u32, depth: usize) -> bool {
        if let Some(&l) = self.known.get(&n) {
            return l;
        }
        // One that leads to itself lacks nothing by that.
        self.known.insert(n, false);
        let lacks = self.broken == Some(n)
            || match (self.text)(n) {
                Some(t) => {
                    let page = entries(t).is_some_and(|d| {
                        matches!(get(&d, b"Type"), Some(b"/Page" | b"/Pages" | b"/Catalog"))
                    });
                    !page && depth < MAX_DEPTH && self.any(t, depth + 1)
                }
                None => true,
            };
        self.known.insert(n, lacks);
        lacks
    }
}

/// Makes a copy with a new end; `None` when there are no pages to be had.
/// `open` opens a file made here.
pub(crate) fn mend(
    data: &[u8],
    open: &dyn Fn(Vec<u8>) -> Option<Pdf>,
) -> Option<(Vec<u8>, Mended)> {
    if data.len() > MAX_BYTES {
        return None;
    }
    let found = scan(data);
    let whole = |&(_, at): &(u32, usize)| -> Option<Entries<'_>> {
        let body = memmem::find(data.get(at..at + 64.min(data.len() - at))?, b"obj")?;
        entries(&data[at + body + 3..])
    };
    let mut places: BTreeMap<u32, (u32, Place)> = found
        .objects
        .iter()
        .map(|(n, o)| (*n, (o.0, Place::File(o.1))))
        .collect();
    let mut nodes: HashMap<u32, Node> = HashMap::new();
    let mut trailer: Option<Entries> = None;
    let mut streams = Vec::new();
    let mut key = None;
    for (&n, o) in &found.objects {
        let Some(dict) = whole(o) else { continue };
        if get(&dict, b"Filter") == Some(b"/Standard") && get(&dict, b"U").is_some() {
            key = Some(format!(" /Encrypt {n} {} R", o.0).into_bytes());
        }
        match get(&dict, b"Type") {
            Some(b"/ObjStm") => streams.push(n),
            // A cross-reference stream is a trailer, too.
            Some(b"/XRef") => trailer = Some(dict),
            Some(kind @ (b"/Page" | b"/Pages" | b"/Catalog")) => {
                nodes.insert(n, Node { kind, dict });
            }
            _ => {}
        }
    }
    let mut plain = found.trailers.iter().filter_map(|&at| entries(&data[at..]));
    trailer = plain.rfind(|t| get(t, b"Root").is_some()).or(trailer);
    let kept = |key: &[u8]| -> Vec<u8> {
        let v = trailer.as_ref().and_then(|t| get(t, key));
        v.map_or_else(Vec::new, |v| [b" /".as_slice(), key, b" ", v].concat())
    };
    let mut encrypt = kept(b"Encrypt");
    if encrypt.is_empty() {
        encrypt = key.unwrap_or_default();
    }
    let kept = [encrypt, kept(b"ID"), kept(b"Info")].concat();
    // The objects inside others, which only a file that opens gives.
    let unpacked = unpack(data, &found, &places, &streams, &kept, open).unwrap_or_default();
    for (s, body, members) in &unpacked {
        for (i, (n, at)) in members.iter().enumerate() {
            let i = u32::try_from(i).ok()?;
            // One written out on its own holds.
            if !matches!(places.get(n), Some((_, Place::File(_)))) {
                places.insert(*n, (0, Place::Stream(*s, i)));
                let dict = body.get(*at..).and_then(entries).unwrap_or_default();
                if let Some(kind @ (b"/Page" | b"/Pages" | b"/Catalog")) = get(&dict, b"Type") {
                    nodes.insert(*n, Node { kind, dict });
                }
            }
        }
    }
    let free = places.keys().next_back()?.checked_add(1)?;

    let pages = in_order(&nodes, &places);
    let here = |n: &u32| places.contains_key(n);
    let has_content = |dict: &Entries| {
        get(dict, b"Contents").is_none_or(|c| {
            let all = references(c);
            all.is_empty() || all.iter().any(here)
        })
    };
    let pages: Vec<_> = pages
        .into_iter()
        .filter(|(_, dict)| has_content(dict))
        .collect();
    if pages.is_empty() {
        return None;
    }

    let root = nodes.values().filter(|n| n.kind == b"/Pages");
    let root = root.filter(|n| get(&n.dict, b"Parent").is_none());
    let all = root
        .filter_map(|n| number(get(&n.dict, b"Count")?))
        .chain(linearized(data).and_then(|d| number(get(&d, b"N")?)))
        .max()
        .filter(|&n: &usize| n >= pages.len());

    let inside: HashMap<u32, &Contents> = unpacked.iter().map(|u| (u.0, u)).collect();
    let text = |n: u32| -> Option<&[u8]> {
        let rest = match places.get(&n)?.1 {
            Place::File(at) => {
                let near = data.get(at..(at + 64).min(data.len()))?;
                &data[at + memmem::find(near, b"obj")? + 3..]
            }
            Place::Stream(s, i) => {
                let (_, body, members) = inside.get(&s)?;
                body.get(members.get(i as usize)?.1..)?
            }
        };
        rest.get(..value_end(rest, 0)?)
    };
    let mut lacks = Lacks {
        text: &text,
        broken: found.broken,
        known: HashMap::new(),
    };
    let lacking = pages
        .iter()
        .filter(|(_, dict)| {
            let needs = [b"Contents".as_slice(), b"Resources"];
            let mut needs = needs.iter().filter_map(|k| get(dict, k));
            needs.any(|v| lacks.any(v, 0))
        })
        .count();

    let mut end = Tail::new(data, found.close);
    let (catalog, tree) = (free, free.checked_add(1)?);
    for (n, dict) in &pages {
        // The same page under the new tree, with what it had from the old one.
        let mut body = b"<< /Type /Page".to_vec();
        for (k, v) in dict {
            if !matches!(*k, b"Type" | b"Parent") {
                body.extend_from_slice(&[b" /".as_slice(), k, b" ", v].concat());
            }
        }
        body.extend_from_slice(format!(" /Parent {tree} 0 R >>").as_bytes());
        let generation = places.get(n).map_or(0, |p| p.0);
        let at = end.object(*n, generation, &body);
        places.insert(*n, (generation, Place::File(at)));
    }
    let kids: String = pages
        .iter()
        .map(|(n, _)| format!("{n} {} R ", places.get(n).map_or(0, |p| p.0)))
        .collect();
    let body = format!("<< /Type /Pages /Count {} /Kids [{kids}] >>", pages.len());
    let at = end.object(tree, 0, body.as_bytes());
    places.insert(tree, (0, Place::File(at)));
    let mut body = format!("<< /Type /Catalog /Pages {tree} 0 R").into_bytes();
    let catalogs = |n: &&Node| n.kind == b"/Catalog";
    let own = trailer.as_ref().and_then(|t| get(t, b"Root"));
    let own = own.and_then(|r| nodes.get(references(r).first()?));
    let old = own
        .filter(catalogs)
        .or_else(|| nodes.values().find(catalogs));
    for (k, v) in old.iter().flat_map(|n| &n.dict) {
        if !matches!(*k, b"Type" | b"Pages") {
            body.extend_from_slice(&[b" /".as_slice(), k, b" ", v].concat());
        }
    }
    body.extend_from_slice(b" >>");
    let at = end.object(catalog, 0, &body);
    places.insert(catalog, (0, Place::File(at)));
    Some((end.finish(&places, catalog, &kept), Mended { all, lacking }))
}

/// An object stream: its number, what is in it, and the number and start of each object.
type Contents = (u32, Vec<u8>, Vec<(u32, usize)>);

/// The contents of the object streams `streams`.
fn unpack(
    data: &[u8],
    found: &Scan,
    places: &BTreeMap<u32, (u32, Place)>,
    streams: &[u32],
    kept: &[u8],
    open: &dyn Fn(Vec<u8>) -> Option<Pdf>,
) -> Option<Vec<Contents>> {
    if streams.is_empty() {
        return None;
    }
    let free = places.keys().next_back()?.checked_add(1)?;
    let tree = free.checked_add(1)?;
    let mut places = places.clone();
    let mut end = Tail::new(data, found.close);
    let at = end.object(tree, 0, b"<< /Type /Pages /Count 0 /Kids [] >>");
    places.insert(tree, (0, Place::File(at)));
    let body = format!("<< /Type /Catalog /Pages {tree} 0 R >>");
    let at = end.object(free, 0, body.as_bytes());
    places.insert(free, (0, Place::File(at)));
    let pdf = open(end.finish(&places, free, kept))?;
    let read = |&n: &u32| {
        let generation = i32::try_from(places.get(&n)?.0).ok()?;
        let id = ObjectIdentifier::new(n, generation);
        let s = pdf.xref().get::<Stream<'_>>(id)?;
        let first = s.dict().get::<usize>(b"First")?;
        let body = s.decoded().ok()?.into_owned();
        let head = body.get(..first)?;
        let mut words = head.split(|&c| is_space(c)).filter(|w| !w.is_empty());
        let mut members = Vec::new();
        while let (Some(n), Some(at)) = (words.next(), words.next()) {
            members.push((number(n)?, first.checked_add(number(at)?)?));
        }
        Some((n, body, members))
    };
    Some(streams.iter().filter_map(read).collect())
}

/// The pages in reading order, with what they have from the nodes above them.
fn in_order<'a>(
    nodes: &HashMap<u32, Node<'a>>,
    places: &BTreeMap<u32, (u32, Place)>,
) -> Vec<(u32, Entries<'a>)> {
    let start = |n: &u32| match places.get(n).map(|p| p.1) {
        Some(Place::File(at)) => (at, 0),
        Some(Place::Stream(s, i)) => match places.get(&s).map(|p| p.1) {
            Some(Place::File(at)) => (at, i + 1),
            _ => (usize::MAX, i),
        },
        None => (usize::MAX, 0),
    };
    let mut pages: Vec<u32> = nodes
        .iter()
        .filter(|(_, n)| n.kind == b"/Page")
        .map(|(n, _)| *n)
        .collect();
    pages.sort_by_key(start);
    let up = |n: u32| {
        let p = *references(get(&nodes.get(&n)?.dict, b"Parent")?).first()?;
        nodes.get(&p).filter(|n| n.kind == b"/Pages").map(|_| p)
    };
    // By the topmost node there is, in the order of what is in them. Most trees are whole or
    // not there at all; parts of one follow each other as their pages do.
    let mut tops = Vec::new();
    let mut seen = BTreeSet::new();
    for &p in &pages {
        let mut top = p;
        for _ in 0..MAX_DEPTH {
            match up(top) {
                Some(u) => top = u,
                None => break,
            }
        }
        if seen.insert(top) {
            tops.push(top);
        }
    }
    let mut out = Vec::new();
    let mut done = HashSet::new();
    for top in tops {
        walk(top, nodes, &Vec::new(), &mut done, &mut out, 0);
    }
    // Those their parents do not list.
    for p in pages {
        walk(p, nodes, &Vec::new(), &mut done, &mut out, 0);
    }
    out
}

fn walk<'a>(
    n: u32,
    nodes: &HashMap<u32, Node<'a>>,
    above: &Entries<'a>,
    done: &mut HashSet<u32>,
    out: &mut Vec<(u32, Entries<'a>)>,
    depth: usize,
) {
    let Some(node) = nodes.get(&n) else { return };
    if depth > MAX_DEPTH || !done.insert(n) {
        return;
    }
    let from_above = above.iter().filter(|(k, _)| get(&node.dict, k).is_none());
    if node.kind == b"/Page" {
        let mut dict = node.dict.clone();
        dict.extend(from_above.copied());
        out.push((n, dict));
        return;
    }
    let own = node.dict.iter().filter(|(k, _)| PASSED_ON.contains(k));
    let passed: Entries = own.chain(from_above).copied().collect();
    for kid in get(&node.dict, b"Kids").map_or_else(Vec::new, references) {
        walk(kid, nodes, &passed, done, out, depth + 1);
    }
}

/// A copy of the file with objects added to it.
struct Tail(Vec<u8>);

impl Tail {
    fn new(data: &[u8], close: &[u8]) -> Tail {
        let mut out = Vec::with_capacity(data.len() + (64 << 10));
        out.extend_from_slice(data);
        out.extend_from_slice(close);
        out.push(b'\n');
        Tail(out)
    }

    fn object(&mut self, n: u32, generation: u32, body: &[u8]) -> usize {
        let at = self.0.len();
        self.0
            .extend_from_slice(format!("{n} {generation} obj\n").as_bytes());
        self.0.extend_from_slice(body);
        self.0.extend_from_slice(b"\nendobj\n");
        at
    }

    /// Adds the cross-reference stream.
    fn finish(mut self, places: &BTreeMap<u32, (u32, Place)>, root: u32, kept: &[u8]) -> Vec<u8> {
        let mut rows = Vec::with_capacity(places.len() * 13);
        let mut index = String::new();
        let mut run: Option<(u32, u32)> = None;
        for (&n, &(generation, place)) in places {
            let (kind, a, b) = match place {
                Place::File(at) => (1u8, at as u64, generation),
                Place::Stream(s, i) => (2, u64::from(s), i),
            };
            rows.push(kind);
            rows.extend_from_slice(&a.to_be_bytes());
            rows.extend_from_slice(&b.to_be_bytes());
            run = match run {
                Some((first, count)) if first + count == n => Some((first, count + 1)),
                Some((first, count)) => {
                    index.push_str(&format!("{first} {count} "));
                    Some((n, 1))
                }
                None => Some((n, 1)),
            };
        }
        if let Some((first, count)) = run {
            index.push_str(&format!("{first} {count}"));
        }
        let size = places.keys().next_back().map_or(1, |n| u64::from(*n) + 2);
        let mut body = format!(
            "<< /Type /XRef /Size {size} /Root {root} 0 R /W [1 8 4] /Index [{index}] /Length {}",
            rows.len()
        )
        .into_bytes();
        body.extend_from_slice(kept);
        body.extend_from_slice(b" >>\nstream\n");
        body.extend_from_slice(&rows);
        body.extend_from_slice(b"\nendstream");
        let own = u32::try_from(size - 1).unwrap_or(u32::MAX);
        let at = self.object(own, 0, &body);
        self.0
            .extend_from_slice(format!("startxref\n{at}\n%%EOF\n").as_bytes());
        self.0
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::{Document, OpenError, fixture};

    /// The objects in this order, and no more than that.
    fn objects(all: &[(u32, String)]) -> Vec<u8> {
        let mut out = b"%PDF-1.7\n".to_vec();
        for (n, o) in all {
            out.extend_from_slice(format!("{n} 0 obj\n{o}\nendobj\n").as_bytes());
        }
        out
    }

    fn stream(entries: &str, data: &str) -> String {
        let n = data.len();
        format!("<< {entries} /Length {n} >>\nstream\n{data}\nendstream")
    }

    fn page(n: u32, more: &str) -> (u32, String) {
        let content = n + 1;
        let body = format!("<< /Type /Page /Parent 90 0 R /Contents {content} 0 R {more} >>");
        (n, body)
    }

    fn text(n: u32) -> (u32, String) {
        (n, stream("", &format!("BT /F1 20 Tf (This is {n}) Tj ET")))
    }

    fn open(data: &[u8]) -> Result<Document, OpenError> {
        Document::open(Arc::new(data.to_vec()))
    }

    /// Three pages, then what they share, then the tree, as most write it.
    fn late_tree() -> Vec<u8> {
        objects(&[
            text(11),
            page(10, ""),
            text(21),
            page(20, "/MediaBox [0 0 100 200]"),
            text(31),
            page(30, "/Rotate 90"),
            (40, "<< /Font << /F1 41 0 R >> >>".to_owned()),
            (
                41,
                "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
            ),
            (
                90,
                "<< /Type /Pages /Count 3 /Kids [30 0 R 10 0 R 20 0 R] /MediaBox [0 0 300 400] \
                 /Resources 40 0 R >>"
                    .to_owned(),
            ),
            (91, "<< /Type /Catalog /Pages 90 0 R >>".to_owned()),
        ])
    }

    fn cut_before(data: &[u8], what: &[u8]) -> Vec<u8> {
        data[..memmem::find(data, what).unwrap()].to_vec()
    }

    #[test]
    fn pages_come_without_a_tree() {
        let all = late_tree();
        // With the tree, its order and what it passes on.
        let d = open(&all).unwrap();
        let sizes: Vec<_> = (0..3).map(|i| d.page_size(i).unwrap()).collect();
        assert_eq!(sizes, [(400.0, 300.0), (300.0, 400.0), (100.0, 200.0)]);
        let m = d.mended().unwrap();
        assert_eq!((m.all, m.lacking), (Some(3), 0));
        // Without it, in the order they are in the file.
        let d = open(&cut_before(&all, b"30 0 obj")).unwrap();
        assert_eq!(d.page_count(), 2);
        assert_eq!(d.page_size(1), Some((100.0, 200.0)));
        assert_eq!(d.mended().unwrap().all, None);
        assert!(!d.pdf.pages()[1].page_stream().unwrap().is_empty());
        // Nothing but a content stream.
        assert!(open(&cut_before(&all, b"10 0 obj")).is_err());
    }

    #[test]
    fn a_file_may_stop_anywhere() {
        let whole = fixture::build(
            &[
                fixture::Page {
                    width: 100.0,
                    height: 100.0,
                    content: "0 0 50 50 re f",
                },
                fixture::Page {
                    width: 200.0,
                    height: 100.0,
                    content: "0 0 60 60 re f",
                },
            ],
            "",
            Some("/Title (Two pages)"),
            "",
            &[],
        );
        assert!(!is_cut(&whole));
        for file in [whole, late_tree()] {
            let mut most = 0;
            for end in 0..file.len() {
                let n = open(&file[..end]).map_or(0, |d| d.page_count());
                assert!(n >= most, "{n} pages of {end} bytes, but {most} before");
                most = n;
            }
            assert!(most > 1);
        }
    }

    #[test]
    fn a_page_without_its_content_is_left_out() {
        let late = [page(10, ""), page(20, ""), page(30, ""), text(11), text(21)];
        let d = open(&objects(&late)).unwrap();
        assert_eq!(d.page_count(), 2);
        // A comment has `/Contents`, too.
        let note = "<< /Type /Annot /Subtype /Text /Contents (Look) >>";
        let e = open(&objects(&[(5, note.to_owned())]));
        assert!(matches!(e, Err(OpenError::NoPages | OpenError::Invalid)));
    }

    #[test]
    fn what_is_missing_of_a_page_is_known() {
        let fonts = "/Resources << /Font << /F1 41 0 R >> >>";
        let some = [text(11), page(10, fonts), text(21), page(20, "")];
        let m = open(&objects(&some)).unwrap().mended().unwrap();
        assert_eq!((m.all, m.lacking), (None, 1));
        // The file stops in the content of the second page.
        let some = [text(11), page(10, ""), page(20, ""), text(21)];
        let d = open(&cut_before(&objects(&some), b"is 21")).unwrap();
        assert_eq!((d.page_count(), d.mended().unwrap().lacking), (2, 1));
    }

    #[test]
    fn pages_in_object_streams_are_found() {
        let one = page(10, "").1;
        let head = format!("10 0 20 {} ", one.len() + 1);
        let body = format!("{head}{one} {}", page(20, "/MediaBox [0 0 50 60]").1);
        let entries = format!("/Type /ObjStm /N 2 /First {}", head.len());
        let some = [text(11), text(21), (50, stream(&entries, &body))];
        let d = open(&objects(&some)).unwrap();
        assert_eq!(d.page_count(), 2);
        assert_eq!(d.page_size(1), Some((50.0, 60.0)));
        assert!(!d.pdf.pages()[0].page_stream().unwrap().is_empty());
    }

    #[test]
    fn a_change_that_did_not_arrive_whole_is_a_cut() {
        let mut file = fixture::build(
            &[fixture::Page {
                width: 100.0,
                height: 100.0,
                content: "0 0 50 50 re f",
            }],
            "",
            None,
            "",
            &[],
        );
        assert!(open(&file).unwrap().mended().is_none());
        file.extend_from_slice(
            b"3 0 obj\n<< /Type /Page /Parent 2 0 R /Contents 4 0 R >>\nendobj\n7 0 obj\n<<",
        );
        assert!(is_cut(&file));
        let d = open(&file).unwrap();
        assert_eq!(d.page_count(), 1);
        // The page as it was changed last.
        assert_ne!(d.page_size(0), Some((100.0, 100.0)));
    }

    #[test]
    fn values_and_references_are_read() {
        let d =
            entries(b"<</A 1/B[1 0 R 2 0 R]/C(a\\)(b) >>)/D 7 0 R /E<</F<41>>>/G /H>>").unwrap();
        let v = |k: &[u8]| std::str::from_utf8(get(&d, k).unwrap()).unwrap();
        assert_eq!((v(b"A"), v(b"C")), ("1", "(a\\)(b) >>)"));
        assert_eq!((v(b"D"), v(b"E"), v(b"G")), ("7 0 R", "<</F<41>>>", "/H"));
        assert_eq!(references(v(b"B").as_bytes()), [1, 2]);
        assert_eq!(
            references(b"<</X 3 0 R/Y(9 0 R)/Z[<9 0 R> 4 0 R]>>"),
            [3, 4]
        );
        assert!(entries(b"<</A 1").is_none());
    }
}
