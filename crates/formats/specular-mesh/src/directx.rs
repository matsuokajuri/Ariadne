//! DirectX models (`.x`): text, binary with 32- or 64-bit numbers, and either compressed
//! (MSZIP); frames with their matrices, meshes with normals, texture coordinates, vertex
//! colours (also those in a `DeclData`), and materials with their colour and texture, in
//! place or by name. Direct3D is left-handed: z is turned round. Skins are shown as they
//! are bound and animations are not played.

use std::collections::HashMap;

use crate::builder::{Affine, Builder};
use crate::poly::{Attr, Poly, emit};
use crate::scenes::affine_rows;
use crate::{ImageData, Limits, Material, Mesh, Resolver, Result, Up, bad};

pub(crate) fn is(d: &[u8]) -> bool {
    d.starts_with(b"xof 0")
}

enum Tok {
    Word(String),
    Num(f64),
    Text(String),
    Open,
    Close,
}

/// The words of a file, whichever way it is written.
enum Words<'a> {
    Plain(&'a [u8]),
    /// Tokens as numbers; what is left of a list; whether numbers have eight bytes.
    Binary(&'a [u8], List, bool),
}

#[derive(Clone, Copy)]
enum List {
    Whole(u32),
    Real(u32),
}

impl Iterator for Words<'_> {
    type Item = Tok;

    fn next(&mut self) -> Option<Tok> {
        match self {
            Words::Plain(d) => plain(d),
            Words::Binary(d, list, wide) => binary(d, list, *wide),
        }
    }
}

fn plain(d: &mut &[u8]) -> Option<Tok> {
    let to = |d: &mut &[u8], end: u8| {
        let n = d.iter().position(|c| *c == end).unwrap_or(d.len());
        let own = String::from_utf8_lossy(&d[..n]).into_owned();
        *d = &d[(n + 1).min(d.len())..];
        own
    };
    loop {
        let (&c, rest) = d.split_first()?;
        match c {
            b'{' | b'}' => {
                *d = rest;
                return Some(if c == b'{' { Tok::Open } else { Tok::Close });
            }
            b'"' => {
                *d = rest;
                return Some(Tok::Text(to(d, b'"')));
            }
            b'#' => drop(to(d, b'\n')),
            b'/' if rest.first() == Some(&b'/') => drop(to(d, b'\n')),
            b'<' => drop(to(d, b'>')),
            c if c.is_ascii_whitespace() || c.is_ascii_control() || b";,[]()".contains(&c) => {
                *d = rest;
            }
            _ => {
                let ends = |c: &u8| {
                    c.is_ascii_whitespace() || c.is_ascii_control() || b";,{}\"<[]()".contains(c)
                };
                let n = d.iter().position(ends).unwrap_or(d.len()).max(1);
                let own = String::from_utf8_lossy(&d[..n]).into_owned();
                *d = &d[n..];
                return Some(match own.parse() {
                    Ok(v) => Tok::Num(v),
                    // `-1.#IND` and its like.
                    _ if own.contains(".#") => Tok::Num(0.0),
                    _ => Tok::Word(own),
                });
            }
        }
    }
}

fn binary(d: &mut &[u8], list: &mut List, wide: bool) -> Option<Tok> {
    fn take<const N: usize>(d: &mut &[u8]) -> Option<[u8; N]> {
        let (a, rest) = d.split_first_chunk::<N>()?;
        *d = rest;
        Some(*a)
    }
    let long = |d: &mut &[u8]| take(d).map(u32::from_le_bytes);
    let real = |d: &mut &[u8]| match wide {
        true => take(d).map(f64::from_le_bytes),
        false => take(d).map(|b| f64::from(f32::from_le_bytes(b))),
    };
    let text = |d: &mut &[u8]| {
        let n = long(d)? as usize;
        let own = d.get(..n)?;
        *d = &d[n..];
        Some(String::from_utf8_lossy(own).into_owned())
    };
    loop {
        match list {
            List::Whole(n @ 1..) => {
                *n -= 1;
                return long(d).map(|v| Tok::Num(f64::from(v)));
            }
            List::Real(n @ 1..) => {
                *n -= 1;
                return real(d).map(Tok::Num);
            }
            _ => {}
        }
        match u16::from_le_bytes(take(d)?) {
            1 => return text(d).map(Tok::Word),
            2 => return text(d).map(Tok::Text),
            3 => return long(d).map(|v| Tok::Num(f64::from(v))),
            5 => drop(take::<16>(d)?),
            6 => *list = List::Whole(long(d)?),
            7 => *list = List::Real(long(d)?),
            10 => return Some(Tok::Open),
            11 => return Some(Tok::Close),
            31 => return Some(Tok::Word("template".into())),
            // Brackets, commas and the names of types, which only templates have.
            12..=20 | 40..=52 => {}
            _ => return None,
        }
    }
}

#[derive(Default)]
struct Node {
    kind: String,
    name: String,
    data: Vec<f64>,
    text: Vec<String>,
    /// What is in it; with no kind, others it names instead of holding them.
    kids: Vec<Node>,
}

impl Node {
    fn all<'a>(&'a self, kind: &'a str) -> impl Iterator<Item = &'a Node> {
        self.kids.iter().filter(move |k| k.kind == kind)
    }
}

/// Nodes inside nodes read.
const DEEP: usize = 64;

/// The node `kind` starts; `None` when what follows is none, or a template.
fn node(kind: String, w: &mut Words, depth: usize) -> Option<Node> {
    let mut n = Node {
        kind,
        ..Node::default()
    };
    loop {
        match w.next()? {
            Tok::Open => break,
            Tok::Word(name) => n.name = name,
            Tok::Num(v) => n.name = v.to_string(),
            Tok::Text(_) => {}
            Tok::Close => return None,
        }
    }
    let template = n.kind == "template";
    // What ends early keeps what it has.
    while let Some(t) = w.next() {
        match t {
            Tok::Close => break,
            Tok::Num(v) if !template => n.data.push(v),
            Tok::Text(t) if !template => n.text.push(t),
            Tok::Open => {
                for t in w.by_ref() {
                    match t {
                        Tok::Word(name) if !template => n.kids.push(Node {
                            name,
                            ..Node::default()
                        }),
                        Tok::Close => break,
                        _ => {}
                    }
                }
            }
            Tok::Word(kind) if !template => {
                if depth > DEEP {
                    return None;
                }
                n.kids.extend(node(kind, w, depth + 1));
            }
            _ => {}
        }
    }
    (!template).then_some(n)
}

/// A file compressed in blocks of 32 KB, each with those before it as its dictionary.
fn unpack(d: &[u8], max: usize) -> Option<Vec<u8>> {
    let whole = u32::from_le_bytes(*d.first_chunk()?) as usize;
    let mut d = &d[4..];
    let mut out: Vec<u8> = Vec::new();
    while let Some(head) = d.first_chunk::<4>() {
        let own = usize::from(u16::from_le_bytes([head[0], head[1]]));
        let packed = usize::from(u16::from_le_bytes([head[2], head[3]]));
        let block = d.get(4..4 + packed)?.strip_prefix(b"CK")?;
        d = &d[4 + packed..];
        let before = &out[out.len().saturating_sub(32 << 10)..];
        let more = specular_png::inflate_raw_with_dictionary(block, before, own).ok()?;
        if out.len() + more.len() > max.min(whole) {
            return None;
        }
        out.extend(more);
    }
    Some(out)
}

struct Reader<'a> {
    resolver: &'a dyn Resolver,
    b: Builder,
    named: HashMap<&'a str, &'a Node>,
    made: HashMap<*const Node, u32>,
    images: HashMap<String, Option<u32>>,
}

impl<'a> Reader<'a> {
    fn material(&mut self, n: &'a Node) -> u32 {
        if let Some(m) = self.made.get(&std::ptr::from_ref(n)) {
            return *m;
        }
        let c = |i: usize| n.data.get(i).map_or(1.0, |c| *c as f32);
        let mut m = Material {
            name: n.name.clone(),
            base_color: [c(0), c(1), c(2), c(3).clamp(0.0, 1.0)],
            ..Material::default()
        };
        let file = (n.kids.iter())
            .filter(|k| k.kind.eq_ignore_ascii_case("TextureFilename"))
            .find_map(|k| k.text.first())
            .filter(|f| !f.is_empty());
        if let Some(file) = file {
            // Folders are written with two backslashes.
            let name = file.replace("\\\\", "/").replace('\\', "/");
            let (b, resolver) = (&mut self.b, self.resolver);
            m.texture = *self.images.entry(name.clone()).or_insert_with(|| {
                let bare = name.rsplit('/').next().unwrap_or(&name);
                let read = |n: &str| resolver.read(n, b.limits.max_side_file);
                let image = match read(&name).or_else(|e| read(bare).map_err(|_| e)) {
                    Ok(bytes) => ImageData::Bytes { bytes, mime: None },
                    Err(reason) => ImageData::Missing { name, reason },
                };
                b.add_image(image)
            });
            // Written black where the texture is all there is.
            if m.base_color[..3] == [0.0; 3] {
                m.base_color[..3].fill(1.0);
            }
        }
        let i = self.b.add_material(m);
        self.made.insert(n, i);
        i
    }

    fn mesh(&mut self, n: &'a Node, m: &Affine) -> Result<()> {
        let mut d = Numbers(&n.data);
        let Some(points) = d.rows::<3>() else {
            return bad(".x vertices");
        };
        let Some((counts, indices)) = d.faces() else {
            return bad(".x faces");
        };
        let positions: Vec<[f32; 3]> = points;
        let mut p = Poly::new(&positions, &counts, &indices);
        // Normals have faces of their own, corner for corner those of the mesh.
        let normals = n.all("MeshNormals").find_map(|k| {
            let mut d = Numbers(&k.data);
            let own = d.rows::<3>()?;
            let (c, i) = d.faces()?;
            (c == counts).then(|| {
                let of = |i: &u32| own.get(*i as usize).copied().unwrap_or([0.0; 3]);
                i.iter().map(of).collect::<Vec<_>>()
            })
        });
        let decl = n.all("DeclData").next().map(declared).unwrap_or_default();
        let fits = |n: usize| n == positions.len();
        if let Some(v) = &normals {
            p.normals = Attr::Corner(v);
        } else if fits(decl.normals.len()) {
            p.normals = Attr::Vertex(&decl.normals);
        }
        let uvs = (n.all("MeshTextureCoords")).find_map(|k| Numbers(&k.data).rows::<2>());
        if let Some(v) = uvs.as_ref().filter(|v| fits(v.len())) {
            p.uvs = Attr::Vertex(v);
        } else if fits(decl.uvs.len()) {
            p.uvs = Attr::Vertex(&decl.uvs);
        }
        let mut colours = decl.colours;
        if let Some(k) = n.all("MeshVertexColors").next() {
            colours = vec![[255; 4]; positions.len()];
            for [i, c @ ..] in Numbers(&k.data).rows::<5>().unwrap_or_default() {
                if let Some(at) = colours.get_mut(i as usize) {
                    *at = c.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8);
                }
            }
        }
        if fits(colours.len()) {
            p.colors = Attr::Vertex(&colours);
        }
        let mut slots: Vec<Option<u32>> = Vec::new();
        if let Some(list) = n.all("MeshMaterialList").next() {
            // Written here or named, in the order they are counted.
            let mut own = Vec::new();
            for k in &list.kids {
                let m = match k.kind.as_str() {
                    "" => self.named.get(k.name.as_str()).copied(),
                    "Material" => Some(k),
                    _ => continue,
                };
                own.push(m.map(|m| self.material(m)));
            }
            // One for all, or one for each face; the last goes on.
            let of = list.data.get(2..).unwrap_or_default();
            slots = (0..counts.len())
                .map(|i| of.get(i).or(of.last()).map_or(0, |v| *v as usize))
                .map(|i| own.get(i).copied().flatten())
                .collect();
        }
        if !slots.is_empty() {
            p.face_materials = Some(&slots);
        }
        emit(&mut self.b, &p, m)
    }

    fn walk(&mut self, nodes: &'a [Node], m: &Affine) -> Result<()> {
        for n in nodes {
            match n.kind.as_str() {
                "Frame" => {
                    let own = n.all("FrameTransformMatrix").next().and_then(|k| {
                        let a = k.data.first_chunk::<16>()?;
                        Some(affine_rows(&a.map(|v| v as f32)))
                    });
                    let m = own.map_or(*m, |own| m.then_after(&own));
                    self.walk(&n.kids, &m)?;
                    // Meshes may stand at the top and be named here.
                    for r in n.all("") {
                        if let Some(k) = self.named.get(r.name.as_str()).copied()
                            && k.kind == "Mesh"
                        {
                            self.mesh(k, &m)?;
                        }
                    }
                }
                "Mesh" => self.mesh(n, m)?,
                _ => {}
            }
        }
        Ok(())
    }
}

/// Numbers read from the front: lists start with how many there are.
struct Numbers<'a>(&'a [f64]);

impl Numbers<'_> {
    fn count(&mut self) -> Option<usize> {
        let (n, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(*n as usize)
    }

    fn rows<const N: usize>(&mut self) -> Option<Vec<[f32; N]>> {
        let n = self.count()?;
        let (own, rest) = self.0.split_at_checked(n.checked_mul(N)?)?;
        self.0 = rest;
        let rows = own.as_chunks::<N>().0;
        Some(rows.iter().map(|r| r.map(|v| v as f32)).collect())
    }

    /// Faces: how many corners each has, and these.
    fn faces(&mut self) -> Option<(Vec<u32>, Vec<u32>)> {
        let n = self.count()?;
        let (mut counts, mut all) = (Vec::new(), Vec::new());
        for _ in 0..n {
            let k = self.count()?;
            let (own, rest) = self.0.split_at_checked(k)?;
            self.0 = rest;
            counts.push(k as u32);
            all.extend(own.iter().map(|v| *v as u32));
        }
        Some((counts, all))
    }
}

/// What a `DeclData` has for each vertex, as its declaration says.
#[derive(Default)]
struct Declared {
    normals: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    colours: Vec<[u8; 4]>,
}

fn declared(n: &Node) -> Declared {
    let mut out = Declared::default();
    let mut d = Numbers(&n.data);
    let Some(fields) = d.rows::<4>() else {
        return out;
    };
    // The numbers are written as whole ones, whatever they are.
    let size = |kind: f32| match kind as u32 {
        k @ 0..=3 => k as usize + 1,
        4 | 5 | 6 | 8 | 9 | 11 | 13 | 14 | 15 => 1,
        _ => 2,
    };
    let each: usize = fields.iter().map(|f| size(f[0])).sum();
    if d.count().is_none() || each == 0 {
        return out;
    }
    for row in d.0.chunks_exact(each) {
        let mut at = 0;
        for f in &fields {
            let own = &row[at..at + size(f[0])];
            at += own.len();
            let real = |i: usize| own.get(i).map_or(0.0, |v| f32::from_bits(*v as u32));
            match (f[2] as u32, f[3] as u32, f[0] as u32) {
                (3, 0, 2) => out.normals.push([real(0), real(1), real(2)]),
                (5, 0, 1..=3) => out.uvs.push([real(0), real(1)]),
                (10, 0, 4) => {
                    let [b, g, r, a] = (own[0] as u32).to_le_bytes();
                    out.colours.push([r, g, b, a]);
                }
                _ => {}
            }
        }
    }
    out
}

fn collect<'a>(nodes: &'a [Node], named: &mut HashMap<&'a str, &'a Node>) {
    for n in nodes {
        if !n.name.is_empty() && matches!(n.kind.as_str(), "Material" | "Mesh") {
            named.entry(&n.name).or_insert(n);
        }
        collect(&n.kids, named);
    }
}

pub(crate) fn read(d: &[u8], resolver: &dyn Resolver, limits: &Limits) -> Result<Mesh> {
    let (Some(form), Some(wide)) = (d.get(8..12), d.get(12..16)) else {
        return bad("DirectX header cut short");
    };
    let body = &d[16..];
    let unpacked;
    let body = match form {
        b"tzip" | b"bzip" => match unpack(body, limits.max_unpacked) {
            Some(all) => {
                unpacked = all;
                &unpacked[..]
            }
            None => return bad("a compressed DirectX file that cannot be unpacked"),
        },
        _ => body,
    };
    let mut words = match form {
        b"bin " | b"bzip" => Words::Binary(body, List::Whole(0), wide == b"0064"),
        _ => Words::Plain(body),
    };
    let mut nodes = Vec::new();
    while let Some(t) = words.next() {
        if let Tok::Word(kind) = t {
            nodes.extend(node(kind, &mut words, 0));
        }
    }
    let mut r = Reader {
        resolver,
        b: Builder::new(limits),
        named: HashMap::new(),
        made: HashMap::new(),
        images: HashMap::new(),
    };
    collect(&nodes, &mut r.named);
    // One that some frame names is drawn there.
    let mut named: Vec<&String> = Vec::new();
    fn frames<'a>(nodes: &'a [Node], out: &mut Vec<&'a String>) {
        for n in nodes.iter().filter(|n| n.kind == "Frame") {
            out.extend(n.all("").map(|k| &k.name));
            frames(&n.kids, out);
        }
    }
    frames(&nodes, &mut named);
    let mirror = Affine([
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, -1.0, 0.0],
    ]);
    for n in &nodes {
        if n.kind != "Mesh" || !named.contains(&&n.name) {
            r.walk(std::slice::from_ref(n), &mirror)?;
        }
    }
    let mut b = r.b;
    if nodes.iter().any(|n| n.kind == "AnimationSet") {
        b.note(crate::STILL);
    }
    b.up = Up::Y;
    b.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NoResolver;

    const TEXT: &str = "xof 0302txt 0032
template Vector { <3D82AB5E-62DA-11cf-AB39-0020AF71E433> FLOAT x; FLOAT y; FLOAT z; }
Material Red { 1.0;0.0;0.0;1.0;; 0.0; 0;0;0;; 0;0;0;; TextureFilename { \"a\\\\b.png\"; } }
Frame Root { // a comment
 FrameTransformMatrix { 1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,5,1;; }
 Mesh tri {
  4; 0;0;0;, 1;0;0;, 1;1;0;, 0;1;0;;
  2; 3;0,2,1;, 3;0,3,2;;
  MeshNormals { 1; 0;0;-1;; 2; 3;0,0,0;, 3;0,0,0;; }
  MeshTextureCoords { 4; 0;0;, 1;0;, 1;1;, 0;1;; }
  MeshMaterialList { 2; 2; 0, 1;; { Red } Material { 0;1;0;0.5;; 0; 0;0;0;; 0;0;0;; } }
 }
}
";

    fn check(d: &[u8]) {
        assert!(is(d));
        let m = read(d, &NoResolver, &Limits::default()).unwrap();
        assert_eq!(m.triangle_count(), 2);
        // Left-handed: five away is behind.
        assert!(
            m.positions.iter().all(|p| p[2] == -5.0),
            "{:?}",
            m.positions
        );
        assert!(m.normals.iter().all(|n| n[2] == 1.0), "{:?}", m.normals);
        let [a, b, c] = [0, 1, 2].map(|i| m.positions[m.indices[i] as usize]);
        let turn = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        assert!(turn > 0.0, "facing its normal");
        assert_eq!(m.materials[0].base_color, [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(m.materials[1].base_color, [0.0, 1.0, 0.0, 0.5]);
        assert!(matches!(&m.images[0], ImageData::Missing { name, .. } if name == "a/b.png"));
        assert!(m.uvs.is_some() && m.parts.len() == 2);
    }

    /// The same as the tokens of a binary file.
    fn as_binary(wide: bool) -> Vec<u8> {
        let size: &[u8] = if wide { b"0064" } else { b"0032" };
        let mut out = [b"xof 0302bin ", size].concat();
        let mut body = &TEXT.as_bytes()[16..];
        let mut list: Vec<f64> = Vec::new();
        while let Some(t) = plain(&mut body) {
            if let Tok::Num(v) = t {
                list.push(v);
                continue;
            }
            if !list.is_empty() {
                out.extend(7u16.to_le_bytes());
                out.extend((list.len() as u32).to_le_bytes());
                for v in list.drain(..) {
                    match wide {
                        true => out.extend(v.to_le_bytes()),
                        false => out.extend((v as f32).to_le_bytes()),
                    }
                }
            }
            let mut text = |kind: u16, t: &str| {
                out.extend(kind.to_le_bytes());
                out.extend((t.len() as u32).to_le_bytes());
                out.extend(t.as_bytes());
            };
            match t {
                Tok::Word(w) if w == "template" => out.extend(31u16.to_le_bytes()),
                Tok::Word(w) => text(1, &w),
                Tok::Text(w) => {
                    text(2, &w);
                    out.extend(20u16.to_le_bytes());
                }
                Tok::Open => out.extend(10u16.to_le_bytes()),
                Tok::Close => out.extend(11u16.to_le_bytes()),
                Tok::Num(_) => {}
            }
        }
        out
    }

    fn packed(d: &[u8], kind: &[u8; 4]) -> Vec<u8> {
        let mut out = [&d[..8], kind, &d[12..16]].concat();
        let body = &d[16..];
        out.extend((body.len() as u32).to_le_bytes());
        for c in body.chunks(200) {
            // One block stored as it is.
            let n = c.len() as u16;
            out.extend(n.to_le_bytes());
            out.extend((n + 2 + 5).to_le_bytes());
            out.extend(b"CK\x01");
            out.extend(n.to_le_bytes());
            out.extend((!n).to_le_bytes());
            out.extend(c);
        }
        out
    }

    #[test]
    fn every_way_it_is_written() {
        let text = TEXT.as_bytes();
        check(text);
        for wide in [false, true] {
            let b = as_binary(wide);
            check(&b);
            check(&packed(&b, b"bzip"));
        }
        check(&packed(text, b"tzip"));
    }

    #[test]
    fn damage_is_no_panic() {
        for d in [
            TEXT.as_bytes().to_vec(),
            as_binary(false),
            packed(TEXT.as_bytes(), b"tzip"),
        ] {
            for cut in (0..d.len()).step_by(5) {
                let _ = read(&d[..cut], &NoResolver, &Limits::default());
                let mut d = d.clone();
                d[cut] ^= 0x5a;
                let _ = read(&d, &NoResolver, &Limits::default());
            }
        }
        // Nodes in nodes without end.
        let deep = format!("xof 0302txt 0032\n{}", "Frame a {".repeat(100_000));
        assert!(read(deep.as_bytes(), &NoResolver, &Limits::default()).is_err());
    }
}
