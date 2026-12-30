//! Draco-compressed triangle meshes (bitstream 2.2, what `KHR_draco_mesh_compression` asks
//! for; also files of their own, `.drc`, from version 1.1 on) and points, in order or sorted
//! into a k-d tree. Written from the published bitstream specification: the sequential and
//! the edgebreaker connectivity (standard, predicted and valence-coded), rANS symbols, and
//! the prediction schemes with their transforms.
//!
//! Counts in the file are only believed as far as the bytes behind them could supply, and
//! every walk over the connectivity is bounded, so a damaged file ends in an error.

use std::collections::HashMap;

use crate::builder::Builder;
use crate::strokes::PLAIN;
use crate::{Error, Limits, Result, Up};

mod sorted;

/// What an attribute is, from the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Position,
    Normal,
    Color,
    TexCoord,
    Generic,
}

/// One decoded attribute: `comps` values per point.
pub(crate) struct Attribute {
    /// The file's own number for it (what glTF refers to).
    pub id: u32,
    pub kind: Kind,
    pub comps: usize,
    /// Integers as they are stored, unless the file says they are normalised.
    pub values: Vec<f32>,
    /// The greatest value the stored integer type holds; `None` for floats and for values
    /// normalised already.
    pub most: Option<f32>,
}

pub(crate) struct Model {
    pub points: usize,
    pub faces: Vec<[u32; 3]>,
    pub attributes: Vec<Attribute>,
}

fn bad(what: &str) -> Error {
    Error::Malformed(format!("Draco: {what}"))
}

pub(crate) fn decode(bytes: &[u8], limits: &Limits) -> Result<Model> {
    let mut r = Reader {
        b: bytes,
        at: 0,
        version: (0, 0),
    };
    if r.take(5)? != b"DRACO" {
        return Err(bad("no signature"));
    }
    let (major, minor) = (r.u8()?, r.u8()?);
    let (shape, method) = (r.u8()?, r.u8()?);
    let flags = r.u16()?;
    r.version = (major, minor);
    // Files of points count on their own.
    let last = if shape == 0 { 3 } else { 2 };
    if !matches!(major, 1 | 2) || major == 2 && minor > last {
        return Err(Error::Unsupported(format!(
            "Draco bitstream version {major}.{minor}"
        )));
    }
    if flags & 0x8000 != 0 && !r.before(1, 3) {
        skip_metadata(&mut r)?;
    }
    match method {
        0 | 1 if shape == 0 => {
            let n = usize::try_from(r.i32()?).map_err(|_| bad("a size out of range"))?;
            if n > limits.max_vertices {
                return Err(Error::TooLarge("Draco points".into()));
            }
            // A byte can stand for many, but not for so many.
            if n / 4096 > r.left() {
                return Err(bad("counts that do not fit together"));
            }
            match method {
                0 => plain(&mut r, n, Vec::new()),
                _ if r.before(2, 3) => {
                    Err(Error::Unsupported("early sorted Draco point clouds".into()))
                }
                _ => sorted::read(&mut r, n),
            }
        }
        m if shape != 1 => Err(Error::Unsupported(format!("Draco encoding method {m}"))),
        0 => sequential(&mut r, limits),
        1 => edgebreaker(&mut r, limits),
        m => Err(Error::Unsupported(format!("Draco encoding method {m}"))),
    }
}

pub(crate) fn is(head: &[u8]) -> bool {
    head.starts_with(b"DRACO\x02") || head.starts_with(b"DRACO\x01")
}

/// A `.drc` file.
pub(crate) fn read(bytes: &[u8], limits: &Limits) -> Result<crate::Mesh> {
    let m = decode(bytes, limits)?;
    let mut b = Builder::new(limits);
    b.up = Up::Y;
    let of = |kind: Kind, least: usize| {
        let mut own = m.attributes.iter();
        own.find(|a| a.kind == kind && a.comps >= least)
    };
    let at = of(Kind::Position, 3).ok_or_else(|| bad("no positions"))?;
    let three = |a: &Attribute, i: usize| [0, 1, 2].map(|k| a.values[i * a.comps + k]);
    let normals = of(Kind::Normal, 3);
    let uvs = of(Kind::TexCoord, 2);
    let paint = of(Kind::Color, 3).map(|a| {
        move |i: usize| {
            let one = |k: usize| match k < a.comps {
                true => a.values[i * a.comps + k] / a.most.unwrap_or(1.0),
                false => 1.0,
            };
            [0, 1, 2, 3].map(|k| (one(k).clamp(0.0, 1.0) * 255.0 + 0.5) as u8)
        }
    });
    if m.faces.is_empty() {
        let own: Vec<[f32; 3]> = (0..m.points)
            .map(|i| b.near.place(three(at, i).map(f64::from)))
            .collect();
        let colours = paint.map(|p| (0..m.points).map(p).collect::<Vec<_>>());
        let base = match &colours {
            Some(_) => [1.0; 4],
            None => PLAIN,
        };
        b.strokes.dots(own, colours.unwrap_or_default(), base);
        return b.finish();
    }
    b.reserve_vertices(m.points)?;
    b.reserve_triangles(m.faces.len())?;
    for i in 0..m.points {
        let p = b.near.place(three(at, i).map(f64::from));
        let uv = uvs.map(|a| [a.values[i * a.comps], 1.0 - a.values[i * a.comps + 1]]);
        b.vertex(p, normals.map(|a| three(a, i)), paint.map(|p| p(i)), uv)?;
    }
    for f in &m.faces {
        b.triangle(f[0], f[1], f[2])?;
    }
    b.finish()
}

// ---------------------------------------------------------------- reading

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
    version: (u8, u8),
}

impl<'a> Reader<'a> {
    /// The file is of an earlier version.
    fn before(&self, major: u8, minor: u8) -> bool {
        self.version < (major, minor)
    }

    fn left(&self) -> usize {
        self.b.len() - self.at
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let s = self
            .at
            .checked_add(n)
            .and_then(|end| self.b.get(self.at..end));
        let s = s.ok_or_else(|| bad("the data ends early"))?;
        self.at += n;
        Ok(s)
    }

    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn i32(&mut self) -> Result<i32> {
        let b = self.take(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn f32(&mut self) -> Result<f32> {
        Ok(f32::from_bits(self.i32()? as u32))
    }

    /// Seven bits a byte, the lowest first.
    fn varint(&mut self) -> Result<u64> {
        let mut v = 0u64;
        for i in 0..10 {
            let b = self.u8()?;
            v |= u64::from(b & 0x7F) << (7 * i);
            if b & 0x80 == 0 {
                return Ok(v);
            }
        }
        Err(bad("a number never ends"))
    }

    fn count(&mut self) -> Result<usize> {
        let v = self.varint()?;
        u32::try_from(v)
            .map(|v| v as usize)
            .map_err(|_| bad("a count out of range"))
    }

    /// A number that had four bytes before this version.
    fn count_since(&mut self, major: u8, minor: u8) -> Result<usize> {
        if self.before(major, minor) {
            Ok(self.i32()? as u32 as usize)
        } else {
            self.count()
        }
    }

    /// The length of what follows, which had eight bytes before this version.
    fn long_since(&mut self, major: u8, minor: u8) -> Result<usize> {
        let v = if self.before(major, minor) {
            let (low, high) = (self.i32()? as u32, self.i32()? as u32);
            u64::from(high) << 32 | u64::from(low)
        } else {
            self.varint()?
        };
        usize::try_from(v).map_err(|_| bad("a size out of range"))
    }

    /// Bits with their length before them.
    fn bits(&mut self) -> Result<Bits<'a>> {
        let n = self.long_since(2, 2)?;
        Ok(Bits {
            b: self.take(n)?,
            at: 0,
        })
    }
}

/// Bits, the lowest of each byte first.
struct Bits<'a> {
    b: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn get(&mut self, n: u32) -> Result<u32> {
        let mut v = 0u32;
        for i in 0..n {
            let byte = self.b.get(self.at / 8);
            let byte = byte.ok_or_else(|| bad("the bits end early"))?;
            v |= u32::from(byte >> (self.at % 8) & 1) << i;
            self.at += 1;
        }
        Ok(v)
    }
}

fn skip_metadata(r: &mut Reader<'_>) -> Result<()> {
    fn element(r: &mut Reader<'_>, depth: u32) -> Result<()> {
        if depth > 64 {
            return Err(bad("metadata nested too deeply"));
        }
        for _ in 0..r.count()? {
            let n = r.u8()?;
            r.take(usize::from(n))?;
            let n = r.count()?;
            r.take(n)?;
        }
        for _ in 0..r.count()? {
            let n = r.u8()?;
            r.take(usize::from(n))?;
            element(r, depth + 1)?;
        }
        Ok(())
    }
    for _ in 0..r.count()? {
        r.count()?;
        element(r, 0)?;
    }
    element(r, 0)
}

// ---------------------------------------------------------------- entropy

/// The start of a rANS stream, which is read from its end.
fn ans_start(b: &[u8], base: u32, wide: bool) -> Result<(u32, usize)> {
    let last = *b.last().ok_or_else(|| bad("an empty entropy stream"))?;
    let n = usize::from(last >> 6) + 1;
    if n > b.len() || n == 4 && !wide {
        return Err(bad("a damaged entropy stream"));
    }
    let at = b.len() - n;
    let mut v = 0u32;
    for (i, &c) in b[at..].iter().enumerate() {
        v |= u32::from(c) << (8 * i);
    }
    let state = (v & (u32::MAX >> (34 - 8 * n as u32))).wrapping_add(base);
    if state >= base * 256 {
        return Err(bad("a damaged entropy stream"));
    }
    Ok((state, at))
}

/// Yes-or-no values with one probability.
struct RBits<'a> {
    b: &'a [u8],
    at: usize,
    state: u32,
    /// How likely a one is, out of 256.
    one: u32,
}

impl<'a> RBits<'a> {
    const BASE: u32 = 4096;

    fn new(r: &mut Reader<'a>) -> Result<RBits<'a>> {
        let zero = u32::from(r.u8()?);
        let n = r.count_since(2, 2)?;
        let b = r.take(n)?;
        let (state, at) = ans_start(b, Self::BASE, false)?;
        Ok(RBits {
            b,
            at,
            state,
            one: 256 - zero,
        })
    }

    fn bit(&mut self) -> bool {
        if self.state < Self::BASE && self.at > 0 {
            self.at -= 1;
            self.state = self.state * 256 + u32::from(self.b[self.at]);
        }
        let (quot, rem) = (self.state / 256, self.state % 256);
        let kept = quot * self.one;
        let val = rem < self.one;
        self.state = if val {
            kept + rem
        } else {
            self.state.wrapping_sub(kept).wrapping_sub(self.one)
        };
        val
    }
}

/// Symbols with a table of probabilities.
struct RSymbols<'a> {
    b: &'a [u8],
    at: usize,
    state: u32,
    bits: u32,
    /// (how likely, the sum of those before) of each symbol.
    odds: Vec<(u32, u32)>,
    /// The symbol at each point of the range.
    table: Vec<u32>,
}

impl<'a> RSymbols<'a> {
    fn new(r: &mut Reader<'a>, bit_length: u32) -> Result<RSymbols<'a>> {
        let bits = (3 * bit_length / 2).clamp(12, 20);
        let range = 1u32 << bits;
        let n = r.count_since(2, 0)?;
        // A byte covers at most 64 symbols that never occur.
        if n / 64 > r.left() {
            return Err(bad("too many symbols"));
        }
        let mut odds = vec![(0u32, 0u32); n];
        let mut i = 0;
        while i < n {
            let b = r.u8()?;
            if b & 3 == 3 {
                i += usize::from(b >> 2);
                if i >= n {
                    return Err(bad("a symbol table runs over"));
                }
            } else {
                let mut p = u32::from(b >> 2);
                for k in 0..u32::from(b & 3) {
                    p |= u32::from(r.u8()?) << (8 * (k + 1) - 2);
                }
                odds[i].0 = p;
            }
            i += 1;
        }
        let mut table = Vec::new();
        if n > 0 {
            table.reserve_exact(range as usize);
            let mut sum = 0u32;
            for (i, o) in odds.iter_mut().enumerate() {
                o.1 = sum;
                sum = sum.saturating_add(o.0);
                if sum > range {
                    return Err(bad("probabilities do not add up"));
                }
                table.resize(sum as usize, i as u32);
            }
            if sum != range {
                return Err(bad("probabilities do not add up"));
            }
        }
        let long = r.long_since(2, 0)?;
        let b = r.take(long)?;
        let (state, at) = if n > 0 {
            ans_start(b, range * 4, true)?
        } else {
            (0, 0)
        };
        Ok(RSymbols {
            b,
            at,
            state,
            bits,
            odds,
            table,
        })
    }

    fn next(&mut self) -> u32 {
        while self.state < 4 << self.bits && self.at > 0 {
            self.at -= 1;
            self.state = self.state << 8 | u32::from(self.b[self.at]);
        }
        let (quot, rem) = (self.state >> self.bits, self.state & ((1 << self.bits) - 1));
        let s = self.table[rem as usize];
        let (p, before) = self.odds[s as usize];
        self.state = quot * p + rem - before;
        s
    }
}

/// `n` values in groups of `comps`.
fn symbols(r: &mut Reader<'_>, n: usize, comps: usize) -> Result<Vec<u32>> {
    let mut out = Vec::new();
    if n == 0 {
        return Ok(out);
    }
    match r.u8()? {
        0 => {
            // How many bits each group's values have, then the bits themselves.
            let mut tags = RSymbols::new(r, 5)?;
            if tags.table.is_empty() {
                return Err(bad("no symbols"));
            }
            let mut bits = Bits {
                b: &r.b[r.at..],
                at: 0,
            };
            while out.len() < n {
                let long = tags.next();
                if long > 32 {
                    return Err(bad("a value of too many bits"));
                }
                for _ in 0..comps {
                    out.push(bits.get(long)?);
                }
            }
            let used = bits.at.div_ceil(8);
            r.take(used)?;
        }
        1 => {
            let long = u32::from(r.u8()?);
            if !(1..=18).contains(&long) {
                return Err(bad("a symbol length out of range"));
            }
            let mut s = RSymbols::new(r, long)?;
            if s.table.is_empty() {
                return Err(bad("no symbols"));
            }
            out.reserve_exact(n);
            out.extend((0..n).map(|_| s.next()));
        }
        _ => return Err(bad("an unknown symbol coding")),
    }
    Ok(out)
}

/// A symbol as a signed number: the lowest bit is the sign.
fn signed(v: u32) -> i32 {
    let half = (v >> 1) as i32;
    if v & 1 == 0 { half } else { -half - 1 }
}

// ---------------------------------------------------------------- connectivity

/// No corner, no vertex.
const NONE: u32 = u32::MAX;

fn next(c: u32) -> u32 {
    if c == NONE {
        NONE
    } else if c % 3 == 2 {
        c - 2
    } else {
        c + 1
    }
}

fn prev(c: u32) -> u32 {
    if c == NONE {
        NONE
    } else if c.is_multiple_of(3) {
        c + 2
    } else {
        c - 1
    }
}

fn get(v: &[u32], i: u32) -> u32 {
    v.get(i as usize).copied().unwrap_or(NONE)
}

/// Which corner lies across each edge, which vertex is at each corner, and where to start
/// going round each vertex.
trait Table {
    fn opposite(&self, c: u32) -> u32;
    fn vertex(&self, c: u32) -> u32;
    fn left_most(&self, v: u32) -> u32;
    fn vertices(&self) -> usize;

    fn swing_left(&self, c: u32) -> u32 {
        next(self.opposite(next(c)))
    }
    fn swing_right(&self, c: u32) -> u32 {
        prev(self.opposite(prev(c)))
    }
    fn on_boundary(&self, v: u32) -> bool {
        self.swing_left(self.left_most(v)) == NONE
    }
}

#[derive(Default)]
struct Corners {
    opposite: Vec<u32>,
    vertex: Vec<u32>,
    left_most: Vec<u32>,
}

impl Table for Corners {
    fn opposite(&self, c: u32) -> u32 {
        get(&self.opposite, c)
    }
    fn vertex(&self, c: u32) -> u32 {
        get(&self.vertex, c)
    }
    fn left_most(&self, v: u32) -> u32 {
        get(&self.left_most, v)
    }
    fn vertices(&self) -> usize {
        self.left_most.len()
    }
}

impl Corners {
    fn join(&mut self, a: u32, b: u32) {
        self.opposite[a as usize] = b;
        self.opposite[b as usize] = a;
    }
    /// A map from an edge that has nothing across it yet.
    fn open(&self, c: u32) -> bool {
        c != NONE && self.opposite(c) == NONE
    }
    fn map(&mut self, c: u32, v: u32) {
        self.vertex[c as usize] = v;
    }
    fn lead(&mut self, v: u32, c: u32) {
        if let Some(l) = self.left_most.get_mut(v as usize) {
            *l = c;
        }
    }
}

/// The connectivity of an attribute that is cut along seams the surface itself is not.
struct Seamed<'a> {
    base: &'a Corners,
    edge: Vec<bool>,
    seam: Vec<bool>,
    vertex: Vec<u32>,
    left_most: Vec<u32>,
}

impl Table for Seamed<'_> {
    fn opposite(&self, c: u32) -> u32 {
        if c == NONE || self.edge.get(c as usize) != Some(&false) {
            NONE
        } else {
            self.base.opposite(c)
        }
    }
    fn vertex(&self, c: u32) -> u32 {
        get(&self.vertex, c)
    }
    fn left_most(&self, v: u32) -> u32 {
        get(&self.left_most, v)
    }
    fn vertices(&self) -> usize {
        self.left_most.len()
    }
}

impl<'a> Seamed<'a> {
    fn new(base: &'a Corners, seams: &[u32]) -> Result<Seamed<'a>> {
        let mut s = Seamed {
            base,
            edge: vec![false; base.vertex.len()],
            seam: vec![false; base.vertices()],
            vertex: vec![NONE; base.vertex.len()],
            left_most: Vec::new(),
        };
        for &c in seams {
            for c in [c, base.opposite(c)] {
                if c == NONE {
                    continue;
                }
                s.edge[c as usize] = true;
                for v in [base.vertex(next(c)), base.vertex(prev(c))] {
                    if let Some(on) = s.seam.get_mut(v as usize) {
                        *on = true;
                    }
                }
            }
        }
        let most = base.vertex.len();
        for v in 0..base.vertices() as u32 {
            let c = base.left_most(v);
            if c == NONE {
                continue;
            }
            let mut first = c;
            if s.seam[v as usize] {
                // Back to the seam this fan starts at.
                let mut steps = 0;
                let mut at = s.swing_left(c);
                while at != NONE {
                    first = at;
                    at = s.swing_left(at);
                    steps += 1;
                    if at == c || steps > most {
                        return Err(bad("a seam that leads nowhere"));
                    }
                }
            }
            s.vertex[first as usize] = s.left_most.len() as u32;
            s.left_most.push(first);
            let mut at = base.swing_right(first);
            let mut steps = 0;
            while at != NONE && at != first {
                if s.edge[next(at) as usize] {
                    s.left_most.push(at);
                }
                s.vertex[at as usize] = s.left_most.len() as u32 - 1;
                at = base.swing_right(at);
                steps += 1;
                if steps > most {
                    return Err(bad("faces that go round for ever"));
                }
            }
        }
        Ok(s)
    }
}

/// How the triangles were taken off the mesh, in the order they are put back.
enum Walk<'a> {
    Plain(Bits<'a>),
    /// With a guess at the next triangle, which may be right.
    Guessed {
        bits: Bits<'a>,
        right: RBits<'a>,
        valence: Vec<i32>,
        guess: Option<u32>,
        last: u32,
    },
    /// Coded by how many triangles meet at the vertex being worked on.
    Valence {
        valence: Vec<i32>,
        /// Symbols of each valence, taken from the back.
        by: [Vec<u32>; 6],
        /// Those without one, in early files.
        first: Option<Bits<'a>>,
        context: Option<usize>,
        last: u32,
    },
}

const C: u32 = 0;
const S: u32 = 1;
const L: u32 = 3;
const R: u32 = 5;
const E: u32 = 7;

/// A triangle written as it is.
fn written(bits: &mut Bits<'_>) -> Result<u32> {
    if bits.get(1)? == 0 {
        return Ok(C);
    }
    Ok(1 | bits.get(2)? << 1)
}

impl Walk<'_> {
    fn symbol(&mut self) -> Result<u32> {
        match self {
            Walk::Plain(bits) => written(bits),
            Walk::Guessed {
                bits,
                right,
                guess,
                last,
                ..
            } => {
                *last = match guess {
                    Some(g) if right.bit() => *g,
                    _ => written(bits)?,
                };
                Ok(*last)
            }
            Walk::Valence {
                by,
                context,
                last,
                first,
                ..
            } => {
                *last = match context {
                    None => match first {
                        Some(bits) => written(bits)?,
                        None => E,
                    },
                    Some(i) => {
                        let s = by[*i].pop();
                        let s = s.ok_or_else(|| bad("the triangles end early"))?;
                        *[C, S, L, R, E]
                            .get(s as usize)
                            .ok_or_else(|| bad("an unknown triangle"))?
                    }
                };
                Ok(*last)
            }
        }
    }

    fn reached(&mut self, t: &Corners, c: u32) {
        let (valence, last) = match self {
            Walk::Plain(_) => return,
            Walk::Guessed { valence, last, .. } | Walk::Valence { valence, last, .. } => {
                (valence, *last)
            }
        };
        let (n, p) = (t.vertex(next(c)), t.vertex(prev(c)));
        let more: [(u32, i32); 3] = match last {
            C | S => [(n, 1), (p, 1), (NONE, 0)],
            R => [(t.vertex(c), 1), (n, 1), (p, 2)],
            L => [(t.vertex(c), 1), (n, 2), (p, 1)],
            _ => [(t.vertex(c), 2), (n, 2), (p, 2)],
        };
        for (v, k) in more {
            if let Some(a) = valence.get_mut(v as usize) {
                *a = a.saturating_add(k);
            }
        }
        let now = valence.get(n as usize).copied().unwrap_or(0);
        match self {
            Walk::Valence { context, .. } => *context = Some(now.clamp(2, 7) as usize - 2),
            Walk::Guessed { guess, .. } => {
                *guess = matches!(last, C | R).then_some(if now < 6 { R } else { C });
            }
            Walk::Plain(_) => {}
        }
    }

    fn merged(&mut self, into: u32, from: u32) {
        if let Walk::Valence { valence, .. } | Walk::Guessed { valence, .. } = self {
            let more = valence.get(from as usize).copied().unwrap_or(0);
            if let Some(a) = valence.get_mut(into as usize) {
                *a = a.saturating_add(more);
            }
        }
    }
}

/// Whether each part of the surface starts at a triangle, not at a hole.
enum Starts<'a> {
    Plain(Bits<'a>),
    Coded(RBits<'a>),
}

impl Starts<'_> {
    fn bit(&mut self) -> Result<bool> {
        match self {
            Starts::Plain(b) => Ok(b.get(1)? == 1),
            Starts::Coded(b) => Ok(b.bit()),
        }
    }
}

struct Split {
    source: usize,
    split: usize,
    right: bool,
}

/// Where parts of the surface touch again.
fn splits(r: &mut Reader<'_>, most: usize) -> Result<Vec<Split>> {
    let mut events: Vec<Split> = Vec::new();
    let n = r.count_since(2, 0)?;
    if n > most || n > r.left() * 8 {
        return Err(bad("too many splits"));
    }
    if r.before(1, 2) {
        for _ in 0..n {
            let (split, source) = (r.i32()?, r.i32()?);
            events.push(Split {
                source: source as u32 as usize,
                split: split as u32 as usize,
                right: r.u8()? & 1 == 1,
            });
        }
    } else {
        let mut last = 0usize;
        for _ in 0..n {
            let source = last + r.count()?;
            let split = source.checked_sub(r.count()?);
            let split = split.ok_or_else(|| bad("a split before the start"))?;
            events.push(Split {
                source,
                split,
                right: false,
            });
            last = source;
        }
        if n > 0 {
            let mut bits = Bits {
                b: &r.b[r.at..],
                at: 0,
            };
            let each = if r.before(2, 2) { 2 } else { 1 };
            for e in &mut events {
                e.right = bits.get(each)? & 1 == 1;
            }
            r.take((n * each as usize).div_ceil(8))?;
        }
    }
    // Holes were once listed as well, but nothing needs them.
    if r.before(2, 1) {
        for _ in 0..r.count_since(2, 0)? {
            r.count_since(1, 2)?;
        }
    }
    Ok(events)
}

fn edgebreaker(r: &mut Reader<'_>, limits: &Limits) -> Result<Model> {
    let kind = r.u8()?;
    if r.before(2, 2) {
        // How many vertices are new.
        r.count_since(2, 0)?;
    }
    let vertices = r.count_since(2, 0)?;
    let faces = r.count_since(2, 0)?;
    let seamed = usize::from(r.u8()?);
    let count = r.count_since(2, 0)?;
    let split = r.count_since(2, 0)?;
    if faces > limits.max_triangles || vertices > limits.max_vertices {
        return Err(Error::TooLarge("Draco mesh".into()));
    }
    // A triangle takes at least a bit of the traversal in the plain coding; in the valence
    // coding a well predicted run takes nearly nothing, but there are never more vertices
    // than corners.
    if count > faces || split > count || vertices > faces.saturating_mul(3) {
        return Err(bad("counts that do not fit together"));
    }
    if kind == 0 && count / 8 > r.left() || faces / 4096 > r.left() {
        return Err(bad("more triangles than data"));
    }
    // The splits once came after the triangles.
    let mut after = 0;
    let events = if r.before(2, 2) {
        let long = r.count_since(2, 0)?;
        let mut own = Reader {
            b: r.b,
            at: r.at,
            version: r.version,
        };
        own.take(long)?;
        let from = own.at;
        let events = splits(&mut own, count)?;
        after = own.at - from;
        events
    } else {
        splits(r, count)?
    };
    let most = vertices + split;
    let written = if r.before(2, 2) || kind == 0 {
        Some(r.bits()?)
    } else {
        None
    };
    let mut starts = if r.before(2, 2) {
        Starts::Plain(r.bits()?)
    } else {
        Starts::Coded(RBits::new(r)?)
    };
    let mut seams: Vec<RBits<'_>> = Vec::new();
    for _ in 0..seamed {
        seams.push(RBits::new(r)?);
    }
    let mut walk = match (kind, written) {
        (0, Some(bits)) => Walk::Plain(bits),
        (1, Some(bits)) => {
            r.i32()?;
            Walk::Guessed {
                bits,
                right: RBits::new(r)?,
                valence: vec![0; most],
                guess: None,
                last: E,
            }
        }
        (2, first) => {
            if r.before(2, 2) {
                r.count_since(2, 0)?;
                if r.u8()? != 0 {
                    return Err(Error::Unsupported("Draco valences of another range".into()));
                }
            }
            let mut by: [Vec<u32>; 6] = Default::default();
            for b in &mut by {
                let n = r.count()?;
                if n > count {
                    return Err(bad("too many symbols"));
                }
                *b = symbols(r, n, 1)?;
            }
            Walk::Valence {
                valence: vec![0; most],
                by,
                first,
                context: None,
                last: E,
            }
        }
        (k, _) => return Err(Error::Unsupported(format!("Draco traversal {k}"))),
    };
    r.take(after)?;
    let (table, hole) = rebuild(&mut walk, &mut starts, events, count, faces, most, seamed)?;
    let mut cuts: Vec<Vec<u32>> = vec![Vec::new(); seamed];
    if seamed > 0 {
        for first in (0..faces as u32 * 3).step_by(3) {
            for c in [first, first + 1, first + 2] {
                let o = table.opposite(c);
                if o == NONE {
                    cuts.iter_mut().for_each(|s| s.push(c));
                } else if o / 3 >= first / 3 || r.before(2, 1) {
                    for (s, bits) in cuts.iter_mut().zip(&mut seams) {
                        if bits.bit() {
                            s.push(c);
                        }
                    }
                }
            }
        }
    }
    let tables = cuts
        .iter()
        .map(|c| Seamed::new(&table, c))
        .collect::<Result<Vec<_>>>()?;
    let (points, of) = if seamed == 0 {
        (table.vertices(), table.vertex.clone())
    } else {
        distinct(&table, &tables, &hole)?
    };
    let model_faces: Vec<[u32; 3]> = of.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect();
    if of.iter().any(|&p| p as usize >= points) {
        return Err(bad("a corner without a point"));
    }

    // Which connectivity each group of attributes goes by, and the order they were written in.
    let groups = usize::from(r.u8()?);
    let mut orders: Vec<Order> = Vec::new();
    for _ in 0..groups {
        let data = r.u8()? as i8;
        let per_corner = r.u8()? != 0;
        let by_degree = match r.before(1, 2) {
            true => 0,
            false => r.u8()?,
        };
        let by_degree = match by_degree {
            0 => false,
            1 => true,
            t => return Err(Error::Unsupported(format!("Draco attribute order {t}"))),
        };
        let own = usize::try_from(data).ok();
        if own.is_some_and(|i| i >= seamed) || per_corner && (own.is_none() || by_degree) {
            return Err(bad("attributes without connectivity"));
        }
        orders.push(match own.filter(|_| per_corner) {
            Some(i) => Order::new(&tables[i], &of, points, by_degree)?,
            None => Order::new(&table, &of, points, by_degree)?,
        });
        orders.last_mut().expect("just pushed").table = own.filter(|_| per_corner);
    }
    let mut specs = Vec::new();
    for _ in 0..groups {
        specs.push(attribute_specs(r)?);
    }
    let mut out: Vec<Attribute> = Vec::new();
    let mut positions: Option<Positions> = None;
    for (order, specs) in orders.iter().zip(specs) {
        let table: &dyn Table = match order.table {
            Some(i) => &tables[i],
            None => &table,
        };
        let on = Mesh { table, order };
        attributes(r, specs, order, Some(&on), &mut positions, &mut out)?;
    }
    Ok(Model {
        points,
        faces: model_faces,
        attributes: out,
    })
}

/// Puts the triangles back, the last taken off first. Also says which vertices lie on the
/// edge of a hole.
#[allow(clippy::too_many_arguments)]
fn rebuild(
    walk: &mut Walk<'_>,
    starts: &mut Starts<'_>,
    mut events: Vec<Split>,
    count: usize,
    faces: usize,
    most: usize,
    seamed: usize,
) -> Result<(Corners, Vec<bool>)> {
    let broken = || bad("triangles that do not fit together");
    let mut t = Corners {
        opposite: vec![NONE; faces * 3],
        vertex: vec![NONE; faces * 3],
        left_most: Vec::with_capacity(most),
    };
    let mut hole = vec![true; most];
    let mut active: Vec<u32> = Vec::new();
    let mut waiting: HashMap<usize, u32> = HashMap::new();
    let mut gone: Vec<u32> = Vec::new();
    for id in 0..count {
        let corner = id as u32 * 3;
        let mut check = false;
        match walk.symbol()? {
            C => {
                let a = *active.last().ok_or_else(broken)?;
                let x = t.vertex(next(a));
                let b = next(t.left_most(x));
                if a == b || !t.open(a) || !t.open(b) {
                    return Err(broken());
                }
                let (ap, bn) = (t.vertex(prev(a)), t.vertex(next(b)));
                if x == ap || x == bn {
                    return Err(broken());
                }
                t.join(a, corner + 1);
                t.join(b, corner + 2);
                t.map(corner, x);
                t.map(corner + 1, bn);
                t.map(corner + 2, ap);
                t.lead(ap, corner + 2);
                if let Some(h) = hole.get_mut(x as usize) {
                    *h = false;
                }
                active.pop();
                active.push(corner);
            }
            s @ (R | L) => {
                let a = *active.last().ok_or_else(broken)?;
                if !t.open(a) {
                    return Err(broken());
                }
                let (o, l, r) = if s == R {
                    (corner + 2, corner + 1, corner)
                } else {
                    (corner + 1, corner, corner + 2)
                };
                t.join(o, a);
                let v = t.left_most.len() as u32;
                t.left_most.push(o);
                t.map(o, v);
                let vr = t.vertex(prev(a));
                t.map(r, vr);
                t.lead(vr, r);
                t.map(l, t.vertex(next(a)));
                active.pop();
                active.push(corner);
                check = true;
            }
            S => {
                let b = active.pop().ok_or_else(broken)?;
                active.extend(waiting.remove(&id));
                let a = *active.last().ok_or_else(broken)?;
                if a == b || !t.open(a) || !t.open(b) {
                    return Err(broken());
                }
                t.join(a, corner + 2);
                t.join(b, corner + 1);
                let p = t.vertex(prev(a));
                t.map(corner, p);
                t.map(corner + 1, t.vertex(next(a)));
                let bp = t.vertex(prev(b));
                t.map(corner + 2, bp);
                t.lead(bp, corner + 2);
                let mut at = next(b);
                let n = t.vertex(at);
                walk.merged(p, n);
                t.lead(p, t.left_most(n));
                let first = at;
                while at != NONE {
                    t.map(at, p);
                    at = t.swing_left(at);
                    if at == first {
                        return Err(broken());
                    }
                }
                t.lead(n, NONE);
                if seamed == 0 {
                    gone.push(n);
                }
                active.pop();
                active.push(corner);
            }
            E => {
                for k in 0..3 {
                    let v = t.left_most.len() as u32;
                    t.map(corner + k, v);
                    t.left_most.push(corner + k);
                }
                active.push(corner);
                check = true;
            }
            _ => return Err(bad("an unknown triangle")),
        }
        if t.left_most.len() > most {
            return Err(broken());
        }
        let top = *active.last().ok_or_else(broken)?;
        walk.reached(&t, top);
        if check {
            // An edge of this triangle is where a later one splits off.
            let from_end = count - id - 1;
            while let Some(e) = events.last() {
                if e.source > from_end || e.split >= count {
                    return Err(bad("a split out of order"));
                }
                if e.source < from_end {
                    break;
                }
                let at = if e.right { next(top) } else { prev(top) };
                waiting.insert(count - e.split - 1, at);
                events.pop();
            }
        }
    }
    // Where the walk began: at a hole, or at one more triangle.
    let mut made = count;
    while let Some(a) = active.pop() {
        if !starts.bit()? {
            continue;
        }
        if made >= faces {
            return Err(broken());
        }
        let n = t.vertex(next(a));
        let b = next(t.left_most(n));
        let x = t.vertex(next(b));
        let c = next(t.left_most(x));
        if a == b || a == c || b == c || !t.open(a) || !t.open(b) || !t.open(c) {
            return Err(broken());
        }
        let p = t.vertex(next(c));
        let new = made as u32 * 3;
        made += 1;
        t.join(new, a);
        t.join(new + 1, b);
        t.join(new + 2, c);
        for (k, v) in [x, p, n].into_iter().enumerate() {
            t.map(new + k as u32, v);
            if let Some(h) = hole.get_mut(v as usize) {
                *h = false;
            }
        }
    }
    if made != faces {
        return Err(broken());
    }
    // Vertices merged away leave no gaps: the last ones take their numbers.
    for v in gone {
        while t.left_most.last() == Some(&NONE) {
            t.left_most.pop();
        }
        let from = t.left_most.len() as u32;
        if from == 0 || from - 1 < v {
            continue;
        }
        let from = from - 1;
        let start = t.left_most(from);
        let mut at = start;
        let mut left = true;
        while at != NONE {
            t.map(at, v);
            at = if left {
                t.swing_left(at)
            } else {
                t.swing_right(at)
            };
            if left && at == NONE {
                left = false;
                at = t.swing_right(start);
            }
            if at != NONE && t.vertex(at) != from {
                // All the way round.
                if t.vertex(at) == v && (at == start || !left) {
                    break;
                }
                return Err(broken());
            }
        }
        t.lead(v, start);
        t.left_most.pop();
        hole[v as usize] = hole[from as usize];
    }
    while t.left_most.last() == Some(&NONE) {
        t.left_most.pop();
    }
    Ok((t, hole))
}

/// Points: corners of a vertex share one unless a seam of any attribute runs between them.
fn distinct(t: &Corners, cut: &[Seamed<'_>], hole: &[bool]) -> Result<(usize, Vec<u32>)> {
    let most = t.vertex.len();
    let mut of = vec![NONE; most];
    let mut points = 0u32;
    for v in 0..t.vertices() as u32 {
        let c = t.left_most(v);
        if c == NONE {
            continue;
        }
        let mut first = c;
        if !hole.get(v as usize).copied().unwrap_or(true) {
            'cuts: for s in cut {
                if !s.seam[t.vertex(c) as usize] {
                    continue;
                }
                let own = s.vertex(c);
                let mut at = t.swing_right(c);
                let mut steps = 0;
                while at != c {
                    steps += 1;
                    if at == NONE || steps > most {
                        return Err(bad("faces that go round for ever"));
                    }
                    if s.vertex(at) != own {
                        first = at;
                        break 'cuts;
                    }
                    at = t.swing_right(at);
                }
            }
        }
        of[first as usize] = points;
        points += 1;
        let (mut before, mut at) = (first, t.swing_right(first));
        let mut steps = 0;
        while at != NONE && at != first {
            if cut.iter().any(|s| s.vertex(at) != s.vertex(before)) {
                points += 1;
            }
            of[at as usize] = points - 1;
            before = at;
            at = t.swing_right(at);
            steps += 1;
            if steps > most {
                return Err(bad("faces that go round for ever"));
            }
        }
    }
    Ok((points as usize, of))
}

// ---------------------------------------------------------------- the order of values

/// The order a group of attributes was written in.
struct Order {
    /// The point of each value.
    points: Vec<u32>,
    /// The value of each point.
    of_point: Vec<u32>,
    /// The corner each value was reached by, and the value of each vertex.
    corners: Vec<u32>,
    of_vertex: Vec<u32>,
    /// Which connectivity it goes by; `None`: the positions'.
    table: Option<usize>,
}

struct Visit<'a, T> {
    t: &'a T,
    /// The point at each corner.
    of: &'a [u32],
    faces: Vec<bool>,
    order: Order,
}

impl<T: Table> Visit<'_, T> {
    fn face_done(&self, c: u32) -> bool {
        c == NONE || self.faces[c as usize / 3]
    }

    /// Notes the vertex at `c`; true when it was new.
    fn vertex(&mut self, c: u32) -> Result<bool> {
        let v = self.t.vertex(c) as usize;
        let slot = self.order.of_vertex.get_mut(v);
        let slot = slot.ok_or_else(|| bad("a corner without a vertex"))?;
        if *slot != NONE {
            return Ok(false);
        }
        *slot = self.order.points.len() as u32;
        self.order.points.push(self.of[c as usize]);
        self.order.corners.push(c);
        Ok(true)
    }

    /// Right as far as it goes, then left.
    fn depth_first(&mut self, start: u32) -> Result<()> {
        if self.face_done(start) {
            return Ok(());
        }
        let mut stack = vec![start];
        self.vertex(next(start))?;
        self.vertex(prev(start))?;
        while let Some(&top) = stack.last() {
            let mut c = top;
            if self.face_done(c) {
                stack.pop();
                continue;
            }
            loop {
                self.faces[c as usize / 3] = true;
                let new = self.vertex(c)?;
                let (right, left) = (self.t.opposite(next(c)), self.t.opposite(prev(c)));
                if new && !self.t.on_boundary(self.t.vertex(c)) {
                    if right == NONE {
                        return Err(bad("a hole where there is none"));
                    }
                    c = right;
                    continue;
                }
                match (self.face_done(right), self.face_done(left)) {
                    (true, true) => {
                        stack.pop();
                        break;
                    }
                    (true, false) => c = left,
                    (false, true) => c = right,
                    (false, false) => {
                        *stack.last_mut().expect("not empty") = left;
                        stack.push(right);
                        break;
                    }
                }
            }
        }
        Ok(())
    }

    /// Vertices that more triangles already predict come first.
    fn by_degree(&mut self, start: u32, degree: &mut [u32]) -> Result<()> {
        let mut stacks: [Vec<u32>; 3] = Default::default();
        stacks[0].push(start);
        let mut best = 0usize;
        for c in [next(start), prev(start), start] {
            self.vertex(c)?;
        }
        loop {
            let Some(i) = (best..3).find(|&i| !stacks[i].is_empty()) else {
                return Ok(());
            };
            best = i;
            let Some(mut c) = stacks[i].pop() else {
                return Ok(());
            };
            if self.face_done(c) {
                continue;
            }
            loop {
                self.faces[c as usize / 3] = true;
                self.vertex(c)?;
                let (right, left) = (self.t.opposite(next(c)), self.t.opposite(prev(c)));
                let (right_done, left_done) = (self.face_done(right), self.face_done(left));
                let mut priority = |me: &Self, c: u32| -> Result<usize> {
                    let v = me.t.vertex(c) as usize;
                    let seen = me.order.of_vertex.get(v);
                    if *seen.ok_or_else(|| bad("a corner without a vertex"))? != NONE {
                        return Ok(0);
                    }
                    degree[v] += 1;
                    Ok(if degree[v] > 1 { 1 } else { 2 })
                };
                if !left_done {
                    let p = priority(self, left)?;
                    if right_done && p <= best {
                        c = left;
                        continue;
                    }
                    stacks[p].push(left);
                    best = best.min(p);
                }
                if !right_done {
                    let p = priority(self, right)?;
                    if p <= best {
                        c = right;
                        continue;
                    }
                    stacks[p].push(right);
                    best = best.min(p);
                }
                break;
            }
        }
    }
}

impl Order {
    fn new<T: Table>(t: &T, of: &[u32], points: usize, by_degree: bool) -> Result<Order> {
        let mut v = Visit {
            t,
            of,
            faces: vec![false; of.len() / 3],
            order: Order {
                points: Vec::new(),
                of_point: vec![NONE; points],
                corners: Vec::new(),
                of_vertex: vec![NONE; t.vertices()],
                table: None,
            },
        };
        let mut degree = vec![0u32; if by_degree { t.vertices() } else { 0 }];
        for c in (0..of.len() as u32).step_by(3) {
            if by_degree {
                v.by_degree(c, &mut degree)?;
            } else {
                v.depth_first(c)?;
            }
        }
        let mut o = v.order;
        for (c, &p) in of.iter().enumerate() {
            o.of_point[p as usize] = get(&o.of_vertex, t.vertex(c as u32));
        }
        Ok(o)
    }

    /// Every point in turn.
    fn plain(points: usize) -> Order {
        let all: Vec<u32> = (0..points as u32).collect();
        Order {
            points: all.clone(),
            of_point: all,
            corners: Vec::new(),
            of_vertex: Vec::new(),
            table: None,
        }
    }
}

fn sequential(r: &mut Reader<'_>, limits: &Limits) -> Result<Model> {
    let faces = r.count_since(2, 2)?;
    let points = r.count_since(2, 2)?;
    if faces > limits.max_triangles || points > limits.max_vertices {
        return Err(Error::TooLarge("Draco mesh".into()));
    }
    if points > faces.saturating_mul(3) || faces / 4096 > r.left() {
        return Err(bad("counts that do not fit together"));
    }
    let n = faces * 3;
    let mut of: Vec<u32> = Vec::new();
    match r.u8()? {
        0 => {
            let mut last = 0i32;
            for s in symbols(r, n, 1)? {
                let d = (s >> 1) as i32;
                last = last.wrapping_add(if s & 1 == 1 { -d } else { d });
                of.push(last as u32);
            }
        }
        _ if points < 1 << 8 => of.extend(r.take(n)?.iter().map(|&b| u32::from(b))),
        _ if points < 1 << 16 => of.extend(
            r.take(n * 2)?
                .chunks_exact(2)
                .map(|b| u32::from(u16::from_le_bytes([b[0], b[1]]))),
        ),
        _ if points < 1 << 21 && !r.before(2, 2) => {
            for _ in 0..n {
                of.push(r.count()? as u32);
            }
        }
        _ => of.extend(
            r.take(n * 4)?
                .chunks_exact(4)
                .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])),
        ),
    }
    if of.iter().any(|&p| p as usize >= points) {
        return Err(bad("a corner without a point"));
    }
    let faces = of.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect();
    plain(r, points, faces)
}

/// The attributes of points that are kept in order.
fn plain(r: &mut Reader<'_>, points: usize, faces: Vec<[u32; 3]>) -> Result<Model> {
    let groups = usize::from(r.u8()?);
    let mut specs = Vec::new();
    for _ in 0..groups {
        specs.push(attribute_specs(r)?);
    }
    let order = Order::plain(points);
    let (mut out, mut positions) = (Vec::new(), None);
    for s in specs {
        attributes(r, s, &order, None, &mut positions, &mut out)?;
    }
    Ok(Model {
        points,
        faces,
        attributes: out,
    })
}

// ---------------------------------------------------------------- attributes

struct Spec {
    kind: Kind,
    data: u8,
    comps: usize,
    normalized: bool,
    id: u32,
    coding: u8,
}

fn attribute_specs(r: &mut Reader<'_>) -> Result<Vec<Spec>> {
    let mut out = described(r)?;
    for s in &mut out {
        s.coding = r.u8()?;
    }
    Ok(out)
}

/// What each attribute is, without how it is coded.
fn described(r: &mut Reader<'_>) -> Result<Vec<Spec>> {
    let n = r.count_since(2, 0)?;
    if n > r.left() {
        return Err(bad("too many attributes"));
    }
    let mut out = Vec::new();
    for _ in 0..n {
        let kind = match r.u8()? {
            0 => Kind::Position,
            1 => Kind::Normal,
            2 => Kind::Color,
            3 => Kind::TexCoord,
            _ => Kind::Generic,
        };
        let (data, comps, normalized) = (r.u8()?, usize::from(r.u8()?), r.u8()? != 0);
        if comps == 0 {
            return Err(bad("an attribute of nothing"));
        }
        out.push(Spec {
            kind,
            data,
            comps,
            normalized,
            id: match r.before(1, 3) {
                true => r.u16()?.into(),
                false => r.count()? as u32,
            },
            coding: 0,
        });
    }
    Ok(out)
}

/// The positions other attributes are predicted from: whole numbers, but in early files what
/// they stand for.
struct Positions {
    values: Vec<i32>,
    real: Vec<f32>,
    of_point: Vec<u32>,
}

impl Positions {
    fn at(&self, point: u32) -> [i64; 3] {
        let i = get(&self.of_point, point) as usize;
        [0, 1, 2].map(|k| {
            let v = i.checked_mul(3).and_then(|i| self.values.get(i + k));
            v.map_or(0, |v| i64::from(*v))
        })
    }

    fn real(&self, point: u32) -> [f32; 3] {
        if self.real.is_empty() {
            return self.at(point).map(|v| v as f32);
        }
        let i = get(&self.of_point, point) as usize;
        [0, 1, 2].map(|k| {
            let v = i.checked_mul(3).and_then(|i| self.real.get(i + k));
            v.copied().unwrap_or(0.0)
        })
    }
}

/// What makes real numbers of whole ones.
enum Scale {
    None,
    Range { low: Vec<f32>, step: f32 },
    Direction { most: f32 },
}

impl Scale {
    fn read(r: &mut Reader<'_>, coding: u8, comps: usize) -> Result<Scale> {
        Ok(match coding {
            2 => {
                let low: Vec<f32> = (0..comps).map(|_| r.f32()).collect::<Result<_>>()?;
                let range = r.f32()?;
                let bits = r.u8()?;
                if !(1..=30).contains(&bits) {
                    return Err(bad("a precision out of range"));
                }
                let step = range / ((1u32 << bits) - 1) as f32;
                Scale::Range { low, step }
            }
            3 => {
                let bits = r.u8()?;
                if !(2..=30).contains(&bits) {
                    return Err(bad("a precision out of range"));
                }
                Scale::Direction {
                    most: ((1u32 << bits) - 2) as f32,
                }
            }
            _ => Scale::None,
        })
    }

    fn put(&self, v: &[i32], data: u8) -> Vec<f32> {
        match self {
            Scale::None => v.iter().map(|&v| cast(v, data)).collect(),
            Scale::Range { low, step } => v
                .iter()
                .enumerate()
                .map(|(i, &v)| v as f32 * step + low[i % low.len()])
                .collect(),
            Scale::Direction { most } => {
                let to = |v: i32| v as f32 * (2.0 / most) - 1.0;
                v.chunks_exact(2)
                    .flat_map(|c| unfolded(to(c[0]), to(c[1])))
                    .collect()
            }
        }
    }
}

/// The connectivity and the order of the values being decoded.
struct Mesh<'a> {
    table: &'a dyn Table,
    order: &'a Order,
}

impl Mesh<'_> {
    /// The value at a corner's vertex.
    fn value(&self, c: u32) -> usize {
        get(&self.order.of_vertex, self.table.vertex(c)) as usize
    }
}

fn attributes(
    r: &mut Reader<'_>,
    specs: Vec<Spec>,
    order: &Order,
    mesh: Option<&Mesh<'_>>,
    positions: &mut Option<Positions>,
    out: &mut Vec<Attribute>,
) -> Result<()> {
    let n = order.points.len();
    // Early files say what the whole numbers stand for before them, later ones after all.
    let early = r.before(2, 0);
    enum Got {
        Whole(Vec<i32>),
        Real(Vec<f32>),
    }
    let mut got = Vec::new();
    for s in &specs {
        got.push(match s.coding {
            0 => Got::Real(raw(r, s, n)?),
            1..=3 => {
                let comps = if s.coding == 3 { 2 } else { s.comps };
                let (v, scale) = whole(r, n, (comps, s.coding), order, mesh, positions.as_ref())?;
                let real = scale.map(|scale| scale.put(&v, s.data));
                if s.kind == Kind::Position && comps == 3 && positions.is_none() {
                    *positions = Some(Positions {
                        values: v.clone(),
                        real: real.clone().unwrap_or_default(),
                        of_point: order.of_point.clone(),
                    });
                }
                real.map_or(Got::Whole(v), Got::Real)
            }
            c => return Err(Error::Unsupported(format!("Draco attribute coding {c}"))),
        });
        let places = early && s.coding == 0 && s.kind == Kind::Position && s.comps == 3;
        if places && let (None, Some(Got::Real(v))) = (&positions, got.last()) {
            *positions = Some(Positions {
                values: v.iter().map(|v| *v as i32).collect(),
                real: v.clone(),
                of_point: order.of_point.clone(),
            });
        }
    }
    for (s, got) in specs.iter().zip(got) {
        // Values by the file's order; one more step puts them by point.
        let comps = if s.coding == 3 { 3 } else { s.comps };
        let values: Vec<f32> = match got {
            Got::Real(v) => v,
            Got::Whole(v) => Scale::read(r, s.coding, s.comps)?.put(&v, s.data),
        };
        let limit = greatest(s.data);
        let mut by_point = Vec::with_capacity(order.of_point.len() * comps);
        for &i in &order.of_point {
            let i = i as usize;
            for k in 0..comps {
                let v = i.checked_mul(comps).and_then(|i| values.get(i + k));
                let v = v.copied().unwrap_or(0.0);
                by_point.push(match limit.filter(|_| s.normalized) {
                    Some(m) => (v / m).max(-1.0),
                    None => v,
                });
            }
        }
        out.push(Attribute {
            id: s.id,
            kind: s.kind,
            comps,
            values: by_point,
            most: limit.filter(|_| !s.normalized),
        });
    }
    Ok(())
}

/// The greatest value of a whole-number type.
fn greatest(data: u8) -> Option<f32> {
    match data {
        1 => Some(127.0),
        2 => Some(255.0),
        3 => Some(32767.0),
        4 => Some(65535.0),
        5 => Some(i32::MAX as f32),
        6 => Some(u32::MAX as f32),
        _ => None,
    }
}

/// A whole number as the type it is stored in reads it.
fn cast(v: i32, data: u8) -> f32 {
    match data {
        1 => f32::from(v as i8),
        2 => f32::from(v as u8),
        3 => f32::from(v as i16),
        4 => f32::from(v as u16),
        6 => v as u32 as f32,
        _ => v as f32,
    }
}

/// Values stored as they are.
fn raw(r: &mut Reader<'_>, s: &Spec, n: usize) -> Result<Vec<f32>> {
    let size = match s.data {
        1 | 2 | 11 => 1,
        3 | 4 => 2,
        5 | 6 | 9 => 4,
        7 | 8 | 10 => 8,
        d => return Err(Error::Unsupported(format!("Draco data type {d}"))),
    };
    let all = n.checked_mul(s.comps * size);
    let b = r.take(all.ok_or_else(|| bad("a size out of range"))?)?;
    Ok(b.chunks_exact(size)
        .map(|c| {
            let four = || i32::from_le_bytes([c[0], c[1], c[2], c[3]]);
            let eight = || u64::from_le_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]);
            match s.data {
                1 => f32::from(c[0] as i8),
                2 | 11 => f32::from(c[0]),
                3 => f32::from(i16::from_le_bytes([c[0], c[1]])),
                4 => f32::from(u16::from_le_bytes([c[0], c[1]])),
                5 => four() as f32,
                6 => four() as u32 as f32,
                9 => f32::from_bits(four() as u32),
                7 => eight() as i64 as f32,
                8 => eight() as f32,
                _ => f64::from_bits(eight()) as f32,
            }
        })
        .collect())
}

/// A point of the square the octahedron unfolds to, as a direction.
fn unfolded(mut y: f32, mut z: f32) -> [f32; 3] {
    let x = 1.0 - y.abs() - z.abs();
    let back = (-x).max(0.0);
    y += if y < 0.0 { back } else { -back };
    z += if z < 0.0 { back } else { -back };
    let l = (x * x + y * y + z * z).sqrt();
    if l > 1e-9 {
        [x / l, y / l, z / l]
    } else {
        [0.0; 3]
    }
}

// ---------------------------------------------------------------- prediction

/// How a correction is put on a prediction.
enum Fix {
    Add,
    /// Kept within the least and greatest value.
    Wrap {
        min: i32,
        max: i32,
        range: i32,
    },
    /// On the unfolded octahedron; `turned`: every quarter is brought to the same one first.
    Octahedron {
        most: i32,
        mid: i32,
        turned: bool,
    },
}

impl Fix {
    fn read(r: &mut Reader<'_>, kind: u8) -> Result<Fix> {
        match kind {
            0 => Ok(Fix::Add),
            1 => {
                let (min, max) = (r.i32()?, r.i32()?);
                let range = max.checked_sub(min).and_then(|d| d.checked_add(1));
                match range {
                    Some(range) if range > 0 => Ok(Fix::Wrap { min, max, range }),
                    _ => Err(bad("a range of values that is none")),
                }
            }
            2 | 3 => {
                let most = r.i32()?;
                if kind == 3 || r.before(2, 2) {
                    r.i32()?;
                }
                if !(3..1 << 30).contains(&most) || most % 2 == 0 {
                    return Err(bad("a precision out of range"));
                }
                // As many ones as the number of bits.
                let bits = 32 - (most as u32).leading_zeros();
                let most = ((1u32 << bits) - 1) as i32;
                Ok(Fix::Octahedron {
                    most,
                    mid: (most - 1) / 2,
                    turned: kind == 3,
                })
            }
            _ => Err(Error::Unsupported(format!("Draco transform {kind}"))),
        }
    }

    /// `pred` corrected by what is in `at`, left there.
    fn put(&self, pred: &[i32], at: &mut [i32]) {
        match *self {
            Fix::Add => {
                for (a, p) in at.iter_mut().zip(pred) {
                    *a = a.wrapping_add(*p);
                }
            }
            Fix::Wrap { min, max, range } => {
                for (a, p) in at.iter_mut().zip(pred) {
                    let v = p.clamp(&min, &max).wrapping_add(*a);
                    *a = if v > max {
                        v.wrapping_sub(range)
                    } else if v < min {
                        v.wrapping_add(range)
                    } else {
                        v
                    };
                }
            }
            Fix::Octahedron { most, mid, turned } => {
                let (mut s, mut t) = (pred[0].wrapping_sub(mid), pred[1].wrapping_sub(mid));
                let inside = s.unsigned_abs() as u64 + u64::from(t.unsigned_abs()) <= mid as u64;
                if !inside {
                    (s, t) = inverted(s, t, mid);
                }
                let still = !turned || (s, t) == (0, 0) || s < 0 && t <= 0;
                let turns = match (s.signum(), t.signum()) {
                    _ if still => 0,
                    (0, 1) | (-1, 1) => 3,
                    (0, -1) | (1, -1) => 1,
                    (1, _) => 2,
                    _ => 0,
                };
                (s, t) = quarter(s, t, turns);
                let fold = |v: i32| {
                    if v > mid {
                        v.wrapping_sub(most)
                    } else if v < -mid {
                        v.wrapping_add(most)
                    } else {
                        v
                    }
                };
                (s, t) = (fold(s.wrapping_add(at[0])), fold(t.wrapping_add(at[1])));
                (s, t) = quarter(s, t, (4 - turns) % 4);
                if !inside {
                    (s, t) = inverted(s, t, mid);
                }
                at[0] = s.wrapping_add(mid);
                at[1] = t.wrapping_add(mid);
            }
        }
    }
}

fn quarter(x: i32, y: i32, turns: i32) -> (i32, i32) {
    match turns {
        1 => (y, x.wrapping_neg()),
        2 => (x.wrapping_neg(), y.wrapping_neg()),
        3 => (y.wrapping_neg(), x),
        _ => (x, y),
    }
}

/// The corners of the square and the diamond inside it change places.
fn inverted(s: i32, t: i32, mid: i32) -> (i32, i32) {
    let (a, b) = if s >= 0 && t >= 0 {
        (1, 1)
    } else if s <= 0 && t <= 0 {
        (-1, -1)
    } else {
        (if s > 0 { 1 } else { -1 }, if t > 0 { 1 } else { -1 })
    };
    let (ca, cb) = (a * mid, b * mid);
    let us = s.wrapping_mul(2).wrapping_sub(ca);
    let ut = t.wrapping_mul(2).wrapping_sub(cb);
    let (us, ut) = if a * b >= 0 {
        (ut.wrapping_neg(), us.wrapping_neg())
    } else {
        (ut, us)
    };
    (us.wrapping_add(ca) / 2, ut.wrapping_add(cb) / 2)
}

/// `n` groups of whole numbers, predictions undone; in early files also what they stand for.
/// `shape` is how many numbers a group has, and how it is coded.
fn whole(
    r: &mut Reader<'_>,
    n: usize,
    shape: (usize, u8),
    order: &Order,
    mesh: Option<&Mesh<'_>>,
    positions: Option<&Positions>,
) -> Result<(Vec<i32>, Option<Scale>)> {
    let (comps, coding) = shape;
    let method = r.u8()? as i8;
    let kind = if method == -2 { 0 } else { r.u8()? };
    let scale = match r.before(2, 0) {
        true => Some(Scale::read(r, coding, comps)?),
        false => None,
    };
    let all = n * comps;
    let words: Vec<u32> = if r.u8()? > 0 {
        symbols(r, all, comps)?
    } else {
        let size = usize::from(r.u8()?);
        if !(1..=4).contains(&size) {
            return Err(bad("numbers of an odd size"));
        }
        let b = r.take(all * size)?;
        b.chunks_exact(size)
            .map(|c| {
                let parts = c.iter().enumerate();
                parts.fold(0, |v, (i, b)| v | u32::from(*b) << (8 * i))
            })
            .collect()
    };
    let octahedron = method != -2 && matches!(kind, 2 | 3);
    let mut v: Vec<i32> = if octahedron {
        words.into_iter().map(|w| w as i32).collect()
    } else {
        words.into_iter().map(signed).collect()
    };
    if method == -2 {
        return Ok((v, scale));
    }
    if octahedron && comps != 2 {
        return Err(bad("directions of an odd size"));
    }
    let Some(mesh) = mesh else {
        // Without connectivity every scheme falls back to the value before.
        let fix = Fix::read(r, kind)?;
        previous(&fix, &mut v, comps);
        return Ok((v, scale));
    };
    match method {
        0 => {
            let fix = Fix::read(r, kind)?;
            previous(&fix, &mut v, comps);
        }
        1 | 2 => {
            let fix = Fix::read(r, kind)?;
            parallelograms(&fix, &mut v, comps, mesh, method == 2);
        }
        3 => {
            let k = r.count_since(2, 2)?;
            let sides = sides(r, k, n)?;
            let fix = Fix::read(r, kind)?;
            let positions = positions.ok_or_else(|| bad("no positions to go by"))?;
            if comps != 2 {
                return Err(bad("texture coordinates of an odd size"));
            }
            early_texture(&fix, &mut v, mesh, positions, sides, !r.before(1, 2))?;
        }
        4 => {
            if r.before(2, 2) {
                // How the parallelograms were chosen; there is one way.
                r.u8()?;
            }
            let mut crease: [Vec<bool>; 4] = Default::default();
            for c in &mut crease {
                let k = r.count()?;
                if k > mesh.order.corners.len().saturating_mul(4) {
                    return Err(bad("too many flags"));
                }
                if k > 0 {
                    let mut bits = RBits::new(r)?;
                    *c = (0..k).map(|_| bits.bit()).collect();
                }
            }
            let fix = Fix::read(r, kind)?;
            chosen(&fix, &mut v, comps, mesh, &crease)?;
        }
        5 => {
            let k = usize::try_from(r.i32()?).map_err(|_| bad("a count out of range"))?;
            let sides = sides(r, k, n)?;
            let fix = Fix::read(r, kind)?;
            let positions = positions.ok_or_else(|| bad("no positions to go by"))?;
            if comps != 2 {
                return Err(bad("texture coordinates of an odd size"));
            }
            texture(&fix, &mut v, mesh, order, positions, sides)?;
        }
        6 => {
            let fix = Fix::read(r, kind)?;
            // From all the triangles round it, or from one.
            let all = !r.before(2, 2) || r.u8()? != 0;
            let mut flips = RBits::new(r)?;
            let positions = positions.ok_or_else(|| bad("no positions to go by"))?;
            normals(&fix, &mut v, mesh, positions, &mut flips, all)?;
        }
        m => return Err(Error::Unsupported(format!("Draco prediction {m}"))),
    }
    Ok((v, scale))
}

/// On which side of its edge each texture coordinate lies: `k` of them for `n` values.
fn sides(r: &mut Reader<'_>, k: usize, n: usize) -> Result<Vec<bool>> {
    if k > n {
        return Err(bad("too many flags"));
    }
    let mut bits = RBits::new(r)?;
    let mut last = true;
    let mut sides = Vec::with_capacity(k);
    for _ in 0..k {
        if !bits.bit() {
            last = !last;
        }
        sides.push(last);
    }
    Ok(sides)
}

/// Each value from the one before.
fn previous(fix: &Fix, v: &mut [i32], comps: usize) {
    let mut last = vec![0i32; comps];
    for at in v.chunks_exact_mut(comps) {
        fix.put(&last, at);
        last.copy_from_slice(at);
    }
}

/// The fourth corner of the parallelogram on the triangle across from `c`, when all three of
/// its corners come before value `p`.
fn fourth(v: &[i32], comps: usize, mesh: &Mesh<'_>, p: usize, c: u32, out: &mut [i32]) -> bool {
    let o = mesh.table.opposite(c);
    if o == NONE {
        return false;
    }
    let (a, n, q) = (mesh.value(o), mesh.value(next(o)), mesh.value(prev(o)));
    if a >= p || n >= p || q >= p {
        return false;
    }
    for (k, out) in out.iter_mut().enumerate() {
        let at = |i: usize| i64::from(v[i * comps + k]);
        *out = (at(n) + at(q) - at(a)) as i32;
    }
    true
}

fn parallelograms(fix: &Fix, v: &mut [i32], comps: usize, mesh: &Mesh<'_>, several: bool) {
    let mut pred = vec![0i32; comps];
    if v.len() >= comps {
        fix.put(&pred, &mut v[..comps]);
    }
    for (p, &start) in mesh.order.corners.iter().enumerate().skip(1) {
        let mut found = false;
        if several {
            // The mean of every parallelogram there is.
            let (mut sum, mut n) = (vec![0i64; comps], 0i64);
            around(mesh.table, start, |c| {
                if fourth(v, comps, mesh, p, c, &mut pred) {
                    n += 1;
                    for (s, p) in sum.iter_mut().zip(&pred) {
                        *s += i64::from(*p);
                    }
                }
                true
            });
            if n > 0 {
                found = true;
                for (s, p) in sum.iter().zip(&mut pred) {
                    *p = (s / n) as i32;
                }
            }
        } else {
            found = fourth(v, comps, mesh, p, start, &mut pred);
        }
        let (done, rest) = v.split_at_mut(p * comps);
        let pred = if found {
            &pred[..]
        } else {
            &done[(p - 1) * comps..]
        };
        fix.put(pred, &mut rest[..comps]);
    }
}

/// Calls `f` for each corner round the vertex at `start`, to the left first, until it says
/// no.
fn around(t: &dyn Table, start: u32, mut f: impl FnMut(u32) -> bool) {
    let (mut c, mut left) = (start, true);
    // Damaged connectivity may never come back to the start.
    for _ in 0..1 << 20 {
        if !f(c) {
            return;
        }
        c = if left {
            t.swing_left(c)
        } else {
            t.swing_right(c)
        };
        if c == NONE && left {
            left = false;
            c = t.swing_right(start);
        }
        if c == NONE || c == start {
            return;
        }
    }
}

/// The mean of up to four parallelograms, those across a crease left out.
fn chosen(
    fix: &Fix,
    v: &mut [i32],
    comps: usize,
    mesh: &Mesh<'_>,
    crease: &[Vec<bool>; 4],
) -> Result<()> {
    let mut found: [Vec<i32>; 4] = std::array::from_fn(|_| vec![0i32; comps]);
    let mut pred = vec![0i32; comps];
    if v.len() >= comps {
        fix.put(&pred, &mut v[..comps]);
    }
    let mut at = [0usize; 4];
    for (p, &start) in mesh.order.corners.iter().enumerate().skip(1) {
        let mut n = 0;
        around(mesh.table, start, |c| {
            if fourth(v, comps, mesh, p, c, &mut found[n]) {
                n += 1;
            }
            n < 4
        });
        let mut used = 0i32;
        pred.fill(0);
        for f in &found[..n] {
            let kind = n - 1;
            let flag = crease[kind].get(at[kind]);
            at[kind] += 1;
            if !*flag.ok_or_else(|| bad("too few flags"))? {
                used += 1;
                for (s, f) in pred.iter_mut().zip(f) {
                    *s = s.wrapping_add(*f);
                }
            }
        }
        let (done, rest) = v.split_at_mut(p * comps);
        if used == 0 {
            fix.put(&done[(p - 1) * comps..], &mut rest[..comps]);
        } else {
            pred.iter_mut().for_each(|p| *p /= used);
            fix.put(&pred, &mut rest[..comps]);
        }
    }
    Ok(())
}

fn dot(a: [i64; 3], b: [i64; 3]) -> i64 {
    (0..3).fold(0i64, |s, i| s.wrapping_add(a[i].wrapping_mul(b[i])))
}

fn sub(a: [i64; 3], b: [i64; 3]) -> [i64; 3] {
    [0, 1, 2].map(|i| a[i].wrapping_sub(b[i]))
}

/// Texture coordinates: the triangle's shape in space, laid onto the edge already placed.
fn texture(
    fix: &Fix,
    v: &mut [i32],
    mesh: &Mesh<'_>,
    order: &Order,
    positions: &Positions,
    mut sides: Vec<bool>,
) -> Result<()> {
    for (p, &c) in mesh.order.corners.iter().enumerate() {
        let (n, q) = (mesh.value(next(c)), mesh.value(prev(c)));
        let mut pred = [0i32; 2];
        let mut laid = false;
        if n < p && q < p {
            let uv = |i: usize| [i64::from(v[i * 2]), i64::from(v[i * 2 + 1])];
            let (nu, qu) = (uv(n), uv(q));
            if nu == qu {
                pred = [qu[0] as i32, qu[1] as i32];
                laid = true;
            } else {
                let at = |i: usize| positions.at(order.points[i]);
                let (tip, np, qp) = (at(p), at(n), at(q));
                let edge = sub(qp, np);
                let long = dot(edge, edge);
                if long > 0 {
                    let along = dot(edge, sub(tip, np));
                    let duv = [qu[0] - nu[0], qu[1] - nu[1]];
                    let x = [0, 1].map(|i| {
                        nu[i]
                            .wrapping_mul(long)
                            .wrapping_add(along.wrapping_mul(duv[i]))
                    });
                    let foot =
                        [0, 1, 2].map(|i| np[i].wrapping_add(along.wrapping_mul(edge[i]) / long));
                    let off = sub(tip, foot);
                    let high = (dot(off, off) as u64).wrapping_mul(long as u64).isqrt() as i64;
                    let up = [
                        duv[1].wrapping_mul(high),
                        duv[0].wrapping_neg().wrapping_mul(high),
                    ];
                    let side = sides.pop().ok_or_else(|| bad("too few flags"))?;
                    pred = [0, 1].map(|i| {
                        let v = if side {
                            x[i].wrapping_add(up[i])
                        } else {
                            x[i].wrapping_sub(up[i])
                        };
                        (v / long) as i32
                    });
                    laid = true;
                }
            }
        }
        if !laid {
            // The next corner's, else the last one's.
            let from = if n < p { Some(n) } else { p.checked_sub(1) };
            if let Some(i) = from {
                pred = [v[i * 2], v[i * 2 + 1]];
            }
        }
        fix.put(&pred, &mut v[p * 2..p * 2 + 2]);
    }
    Ok(())
}

/// The same in single precision, as early files have it. `careful`: an edge of no length is
/// not divided by.
fn early_texture(
    fix: &Fix,
    v: &mut [i32],
    mesh: &Mesh<'_>,
    positions: &Positions,
    mut sides: Vec<bool>,
    careful: bool,
) -> Result<()> {
    // Out of range or no number: the least there is.
    let to = |v: f64| match v {
        v if v >= f64::from(i32::MIN) && v <= f64::from(i32::MAX) => v as i32,
        _ => i32::MIN,
    };
    for (p, &c) in mesh.order.corners.iter().enumerate() {
        let (n, q) = (mesh.value(next(c)), mesh.value(prev(c)));
        let mut pred = [0i32; 2];
        if n < p && q < p {
            let uv = |i: usize| [v[i * 2] as f32, v[i * 2 + 1] as f32];
            let (nu, qu) = (uv(n), uv(q));
            if nu == qu {
                pred = qu.map(|v| to(f64::from(v)));
            } else {
                let at = |i: usize| positions.real(mesh.order.points[i]);
                let (tip, np, qp) = (at(p), at(n), at(q));
                let minus = |a: [f32; 3], b: [f32; 3]| [0, 1, 2].map(|i| a[i] - b[i]);
                let times = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
                let (edge, own) = (minus(qp, np), minus(tip, np));
                let long = times(edge, edge);
                let (s, t) = if !careful || long > 0.0 {
                    let s = times(edge, own) / long;
                    let off = minus(own, edge.map(|e| e * s));
                    (s, (times(off, off) / long).sqrt())
                } else {
                    (0.0, 0.0)
                };
                let d = [qu[0] - nu[0], qu[1] - nu[1]];
                let along = [d[0] * s + nu[0], d[1] * s + nu[1]];
                let side = sides.pop().ok_or_else(|| bad("too few flags"))?;
                let laid = if side {
                    [along[0] - d[1] * t, along[1] + d[0] * t]
                } else {
                    [along[0] + d[1] * t, along[1] - d[0] * t]
                };
                pred = laid.map(|v| to((f64::from(v) + 0.5).floor()));
            }
        } else if let Some(i) = if n < p { Some(n) } else { p.checked_sub(1) } {
            pred = [v[i * 2], v[i * 2 + 1]];
        }
        fix.put(&pred, &mut v[p * 2..p * 2 + 2]);
    }
    Ok(())
}

/// Normals: from the triangles round the vertex, or (`all` not set) from the one the vertex
/// was reached by.
fn normals(
    fix: &Fix,
    v: &mut [i32],
    mesh: &Mesh<'_>,
    positions: &Positions,
    flips: &mut RBits<'_>,
    all: bool,
) -> Result<()> {
    let Fix::Octahedron { most, mid, .. } = *fix else {
        return Err(bad("directions without their transform"));
    };
    let max = most - 1;
    let at = |c: u32| {
        let i = mesh.value(c);
        positions.at(mesh.order.points.get(i).copied().unwrap_or(NONE))
    };
    for (p, &start) in mesh.order.corners.iter().enumerate() {
        let here = at(start);
        let mut sum = [0i64; 3];
        around(mesh.table, start, |c| {
            let c = if all { c } else { start };
            let (a, b) = (sub(at(next(c)), here), sub(at(prev(c)), here));
            for (i, s) in sum.iter_mut().enumerate() {
                let (j, k) = ((i + 1) % 3, (i + 2) % 3);
                *s = s
                    .wrapping_add(a[j].wrapping_mul(b[k]))
                    .wrapping_sub(a[k].wrapping_mul(b[j]));
            }
            true
        });
        let size = |v: [i64; 3]| {
            v.iter()
                .fold(0u64, |s, c| s.saturating_add(c.unsigned_abs()))
        };
        let all = size(sum).min(i64::MAX as u64);
        if all > 1 << 29 {
            let k = (all >> 29) as i64;
            sum = sum.map(|c| c / k);
        }
        // Onto the octahedron.
        let all = size(sum) as i64;
        let m = i64::from(mid);
        let mut n = if all == 0 {
            [m, 0, 0]
        } else {
            let (x, y) = (sum[0].wrapping_mul(m) / all, sum[1].wrapping_mul(m) / all);
            let z = m - x.abs() - y.abs();
            [x, y, if sum[2] >= 0 { z } else { -z }]
        }
        .map(|c| c as i32);
        if flips.bit() {
            n = n.map(i32::wrapping_neg);
        }
        let (s, t) = if n[0] >= 0 {
            (n[1] + mid, n[2] + mid)
        } else {
            (
                if n[1] < 0 {
                    n[2].abs()
                } else {
                    max - n[2].abs()
                },
                if n[2] < 0 {
                    n[1].abs()
                } else {
                    max - n[1].abs()
                },
            )
        };
        // The edges of the square are the same places twice.
        let pred = if (s, t) == (0, 0) || (s, t) == (0, max) || (s, t) == (max, 0) {
            [max, max]
        } else if s == 0 && t > mid {
            [s, mid - (t - mid)]
        } else if s == max && t < mid {
            [s, mid + (mid - t)]
        } else if t == max && s < mid {
            [mid + (mid - s), t]
        } else if t == 0 && s > mid {
            [mid - (s - mid), t]
        } else {
            [s, t]
        };
        fix.put(&pred, &mut v[p * 2..p * 2 + 2]);
    }
    Ok(())
}

#[cfg(test)]
#[path = "draco_tests.rs"]
mod tests;
