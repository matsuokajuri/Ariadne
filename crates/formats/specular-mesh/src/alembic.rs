//! Alembic (`.abc`) archives: the object hierarchy with each object's
//! schema, and every polygon mesh (`AbcGeom_PolyMesh`, and subdivision surfaces, smoothed),
//! curve (`AbcGeom_Curve`) and set of points (`AbcGeom_Points`), with its normals and
//! colours, placed by its transforms (`AbcGeom_Xform` scale, translate, rotate and matrix
//! operations). At rest it is at its first sample; [`moves`] has the others.
//! There are two containers for them, Ogawa and before it HDF5 ([`older`]).
//!
//! Ogawa is a tree of groups (lists of child offsets) and data blocks (a size and bytes); the
//! archive's root group holds the top object, metadata and an indexed-metadata table; each
//! object group holds its property compound, its children and a block of child headers.
//! Written from the Alembic file format documentation and by inspecting files.

use crate::builder::{Affine, Builder, linear_to_srgb8};
use crate::curve::{self, Basis, Wrap};
use crate::poly::{Attr, Creases, Poly, emit, emit_smooth};
use crate::strokes::PLAIN;
use crate::{Error, Limits, Mesh, Result, Strand, Up, bad};
use older::Older;
use std::borrow::Cow;

mod moves;
mod older;

/// Most children of one group read.
const MAX_CHILDREN: u64 = 1 << 24;
/// Deepest object nesting.
const MAX_DEPTH: usize = 256;
/// Most objects listed.
const MAX_OBJECTS: usize = 100_000;

/// Whether `head` starts an Ogawa archive.
pub fn probe(head: &[u8]) -> bool {
    head.starts_with(b"Ogawa")
}

/// Whether `head` starts an HDF5 file (Alembic's older container).
pub fn is_hdf5(head: &[u8]) -> bool {
    head.starts_with(b"\x89HDF\r\n\x1a\n")
}

struct Ogawa<'a> {
    d: &'a [u8],
}

const DATA_BIT: u64 = 1 << 63;

impl<'a> Ogawa<'a> {
    fn u64_at(&self, at: u64) -> Result<u64> {
        let at = usize::try_from(at).map_err(|_| truncated())?;
        let b = self.d.get(at..at + 8).ok_or_else(truncated)?;
        Ok(u64::from_le_bytes(b.try_into().map_err(|_| truncated())?))
    }

    /// The raw child entries of the group at `off` (0: an empty group).
    fn children(&self, off: u64) -> Result<Vec<u64>> {
        if off == 0 {
            return Ok(Vec::new());
        }
        let n = self.u64_at(off)?;
        if n > MAX_CHILDREN || n.saturating_mul(8) > self.d.len() as u64 {
            return Err(Error::Malformed(
                "an Ogawa group lists more children than fit".into(),
            ));
        }
        (0..n).map(|i| self.u64_at(off + 8 + i * 8)).collect()
    }

    /// The bytes of data entry `raw` (empty when it is not data or has offset 0).
    fn data(&self, raw: u64) -> Result<&'a [u8]> {
        if raw & DATA_BIT == 0 {
            return Err(Error::Malformed("expected an Ogawa data block".into()));
        }
        let off = raw & !DATA_BIT;
        if off == 0 {
            return Ok(&[]);
        }
        let n = self.u64_at(off)?;
        let s = usize::try_from(off + 8).map_err(|_| truncated())?;
        let e = usize::try_from(n)
            .ok()
            .and_then(|n| s.checked_add(n))
            .ok_or_else(truncated)?;
        self.d.get(s..e).ok_or_else(truncated)
    }

    fn group(raw: u64) -> Result<u64> {
        if raw & DATA_BIT != 0 {
            return Err(Error::Malformed("expected an Ogawa group".into()));
        }
        Ok(raw)
    }
}

fn truncated() -> Error {
    Error::Malformed("the Alembic file is cut short".into())
}

/// A little-endian reader over a header block.
struct Rd<'a> {
    d: &'a [u8],
    at: usize,
}

impl<'a> Rd<'a> {
    fn bytes(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.at.checked_add(n).ok_or_else(truncated)?;
        let b = self.d.get(self.at..end).ok_or_else(truncated)?;
        self.at = end;
        Ok(b)
    }
    fn u8(&mut self) -> Result<u8> {
        Ok(self.bytes(1)?[0])
    }
    fn u32(&mut self) -> Result<u32> {
        let b = self.bytes(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    /// A size of 1, 2 or 4 bytes (`hint` 0, 1, 2).
    fn sized(&mut self, hint: u32) -> Result<u32> {
        Ok(match hint {
            0 => self.u8()? as u32,
            1 => {
                let b = self.bytes(2)?;
                u16::from_le_bytes([b[0], b[1]]) as u32
            }
            _ => self.u32()?,
        })
    }
    fn string(&mut self, n: usize) -> Result<String> {
        Ok(String::from_utf8_lossy(self.bytes(n)?).into_owned())
    }
}

/// Plain old data types.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pod {
    Bool,
    U8,
    I8,
    U16,
    I16,
    U32,
    I32,
    U64,
    I64,
    F16,
    F32,
    F64,
    Str,
    WStr,
}

impl Pod {
    fn from_code(v: u32) -> Option<Pod> {
        use Pod::*;
        [
            Bool, U8, I8, U16, I16, U32, I32, U64, I64, F16, F32, F64, Str, WStr,
        ]
        .get(v as usize)
        .copied()
    }
    fn size(self) -> usize {
        match self {
            Pod::Bool | Pod::U8 | Pod::I8 | Pod::Str | Pod::WStr => 1,
            Pod::U16 | Pod::I16 | Pod::F16 => 2,
            Pod::U32 | Pod::I32 | Pod::F32 => 4,
            Pod::U64 | Pod::I64 | Pod::F64 => 8,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Kind {
    Compound,
    Scalar,
    Array,
}

#[derive(Clone, Debug)]
struct Property {
    kind: Kind,
    name: String,
    pod: Option<Pod>,
    /// How many of them make one value.
    extent: usize,
    samples: u32,
    /// Its samples are not all alike.
    moves: bool,
    /// The samples that are not like the one before: from one number to another.
    changed: [u32; 2],
    /// Which of the archive's lists of times are its.
    time: u32,
    meta: String,
    raw: u64,
}

/// One object: its name, schema and where its group is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Object {
    /// The full path, `/parent/child`.
    pub path: String,
    /// The schema (`AbcGeom_PolyMesh_v1`, `AbcGeom_Xform_v3`…), empty for none.
    pub schema: String,
}

/// What an archive holds.
#[derive(Clone, Debug, Default)]
pub struct Archive {
    pub objects: Vec<Object>,
    /// The archive's metadata (`_ai_Application`, `_ai_DateWritten`…), as stored.
    pub metadata: Vec<(String, String)>,
}

fn metadata_pairs(s: &str) -> Vec<(String, String)> {
    s.split(';')
        .filter_map(|kv| kv.split_once('='))
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect()
}

enum Holder<'a> {
    Ogawa(Ogawa<'a>),
    Older(Box<Older<'a>>),
}

struct Reader<'a> {
    o: Holder<'a>,
    /// Indexed metadata strings (index 0 is empty).
    indexed: Vec<String>,
    /// The times samples are at.
    times: Vec<Times>,
}

/// When the samples of a property are: at these times, and again after every `cycle`.
struct Times {
    at: Vec<f64>,
    cycle: f64,
}

impl Times {
    /// The time of a sample, in seconds.
    fn of(&self, sample: u32) -> f64 {
        let (n, i) = (self.at.len(), sample as usize);
        match self.at.get(i) {
            Some(t) => *t,
            None if n == 0 => f64::from(sample),
            // Without an end they do not repeat.
            None if self.cycle > 1e100 => self.at[n - 1],
            None => self.at[i % n] + self.cycle * (i / n) as f64,
        }
    }

    fn read(d: &[u8]) -> Vec<Times> {
        let mut rd = Rd { d, at: 0 };
        let mut out = Vec::new();
        let mut one = || -> Result<Times> {
            rd.u32()?;
            let real = |b: &[u8]| f64::from_le_bytes(b.try_into().unwrap_or([0; 8]));
            let cycle = real(rd.bytes(8)?);
            let n = rd.u32()? as usize;
            let at = rd.bytes(n.checked_mul(8).ok_or_else(truncated)?)?;
            Ok(Times {
                at: at.chunks_exact(8).map(real).collect(),
                cycle,
            })
        };
        while let Ok(t) = one() {
            out.push(t);
        }
        out
    }
}

impl<'a> Reader<'a> {
    fn open(d: &'a [u8]) -> Result<(Reader<'a>, u64, String)> {
        if is_hdf5(d) {
            let (o, top, meta, times) = Older::open(d)?;
            let r = Reader {
                o: Holder::Older(Box::new(o)),
                indexed: Vec::new(),
                times,
            };
            return Ok((r, top, meta));
        }
        if !probe(d) || d.len() < 16 {
            return Err(Error::Malformed("not an Alembic (Ogawa) file".into()));
        }
        let o = Ogawa { d };
        let root = o.u64_at(8)?;
        let kids = o.children(Ogawa::group(root)?)?;
        if kids.len() < 3 {
            return Err(Error::Malformed(
                "the Alembic archive has no top object".into(),
            ));
        }
        let top = Ogawa::group(kids[2])?;
        let meta = kids
            .get(3)
            .and_then(|r| o.data(*r).ok())
            .map(|b| String::from_utf8_lossy(b).into_owned())
            .unwrap_or_default();
        let mut indexed = vec![String::new()];
        if let Some(r) = kids.get(5)
            && let Ok(b) = o.data(*r)
        {
            let mut rd = Rd { d: b, at: 0 };
            while rd.at < b.len() && indexed.len() < 256 {
                let Ok(n) = rd.u8() else { break };
                let Ok(s) = rd.string(n as usize) else { break };
                indexed.push(s);
            }
        }
        let times = kids.get(4).and_then(|r| o.data(*r).ok());
        let times = times.map(Times::read).unwrap_or_default();
        let o = Holder::Ogawa(o);
        Ok((Reader { o, indexed, times }, top, meta))
    }

    /// The child objects of the object group `g`: (name, metadata, group).
    fn child_objects(&self, g: u64) -> Result<Vec<(String, String, u64)>> {
        let o = match &self.o {
            Holder::Ogawa(o) => o,
            Holder::Older(o) => return Ok(o.objects(g)),
        };
        let kids = o.children(g)?;
        if kids.len() < 2 {
            return Ok(Vec::new());
        }
        let headers = o.data(kids[kids.len() - 1])?;
        let body = &headers[..headers.len().saturating_sub(32)];
        let mut rd = Rd { d: body, at: 0 };
        let mut out = Vec::new();
        let mut i = 1;
        while rd.at < body.len() && i < kids.len() - 1 {
            let n = rd.u32()? as usize;
            let name = rd.string(n)?;
            let mi = rd.u8()?;
            let meta = if mi == 0xFF {
                let n = rd.u32()? as usize;
                rd.string(n)?
            } else {
                self.indexed.get(mi as usize).cloned().unwrap_or_default()
            };
            out.push((name, meta, Ogawa::group(kids[i])?));
            i += 1;
        }
        Ok(out)
    }

    /// The properties of the object `g`.
    fn own(&self, g: u64) -> Result<Vec<Property>> {
        match &self.o {
            Holder::Ogawa(o) => match o.children(g)?.first() {
                Some(p) if p & DATA_BIT == 0 => self.properties(*p),
                _ => Ok(Vec::new()),
            },
            Holder::Older(o) => Ok(o.properties(o.own(g))),
        }
    }

    /// The properties of the compound property group `g`.
    fn properties(&self, g: u64) -> Result<Vec<Property>> {
        let o = match &self.o {
            Holder::Ogawa(o) => o,
            Holder::Older(o) => return Ok(o.properties(g)),
        };
        let kids = o.children(g)?;
        let Some(last) = kids.last() else {
            return Ok(Vec::new());
        };
        let h = o.data(*last)?;
        let mut rd = Rd { d: h, at: 0 };
        let mut out = Vec::new();
        while rd.at < h.len() && out.len() < kids.len() - 1 {
            let info = rd.u32()?;
            let kind = match info & 3 {
                0 => Kind::Compound,
                1 => Kind::Scalar,
                _ => Kind::Array,
            };
            let hint = (info >> 2) & 3;
            let (mut pod, mut samples, mut time) = (None, 0u32, 0);
            let mut changed = [0; 2];
            if kind != Kind::Compound {
                pod = Pod::from_code((info >> 4) & 15);
                samples = rd.sized(hint)?;
                if info & 0x200 != 0 {
                    changed = [rd.sized(hint)?, rd.sized(hint)?];
                } else if info & 0x800 == 0 {
                    changed = [1, samples.saturating_sub(1)];
                }
                if info & 0x100 != 0 {
                    time = rd.sized(hint)?;
                }
            }
            let n = rd.sized(hint)? as usize;
            let name = rd.string(n)?;
            let meta = match (info >> 20) & 0xFF {
                0xFF => {
                    let n = rd.sized(hint)? as usize;
                    rd.string(n)?
                }
                i => self.indexed.get(i as usize).cloned().unwrap_or_default(),
            };
            out.push(Property {
                kind,
                name,
                pod,
                extent: (info >> 12 & 0xFF) as usize,
                samples,
                moves: samples > 1 && info & 0x800 == 0 && changed[1] >= changed[0].max(1),
                changed,
                time,
                meta,
                raw: kids[out.len()],
            });
        }
        Ok(out)
    }

    /// The times a property has other values at than before, that of its first value to
    /// begin with; none when it does not change. Their places here are what [`Reader::raw`]
    /// calls them by.
    fn keys(&self, p: &Property) -> Vec<f64> {
        if !p.moves {
            return Vec::new();
        }
        let [from, to] = p.changed;
        let kept = match &self.o {
            Holder::Ogawa(o) => {
                let kids = Ogawa::group(p.raw).and_then(|g| o.children(g));
                kids.map_or(0, |k| k.len()) / if p.kind == Kind::Array { 2 } else { 1 }
            }
            Holder::Older(o) => o.kept(p),
        };
        let at = |i: u32| {
            self.times
                .get(p.time as usize)
                .map_or(f64::from(i), |t| t.of(i))
        };
        let all = (from - 1..=to).take(kept).map(at);
        let all: Vec<f64> = all.collect();
        match all.iter().all(|t| t.is_finite()) && all.is_sorted() {
            true => all,
            false => Vec::new(),
        }
    }

    /// One of the different values of a scalar or array property, as it is stored.
    fn raw(&self, p: &Property, nth: usize) -> Result<Cow<'a, [u8]>> {
        if p.samples == 0 {
            return Ok(Cow::Borrowed(&[]));
        }
        let o = match &self.o {
            Holder::Ogawa(o) => o,
            Holder::Older(o) => return Ok(Cow::Owned(o.raw(p, nth)?)),
        };
        let step = if p.kind == Kind::Array { 2 } else { 1 };
        let kids = o.children(Ogawa::group(p.raw)?)?;
        let Some(own) = kids.get(nth * step) else {
            return Ok(Cow::Borrowed(&[]));
        };
        let d = o.data(*own)?;
        // Each sample starts with its 16-byte digest.
        Ok(Cow::Borrowed(d.get(16..).unwrap_or(&[])))
    }

    fn f32s(&self, p: &Property, nth: usize) -> Result<Vec<f32>> {
        let d = self.raw(p, nth)?;
        Ok(match p.pod {
            Some(Pod::F16) => {
                let one = |c: &[u8]| half(u16::from_le_bytes([c[0], c[1]]));
                d.chunks_exact(2).map(one).collect()
            }
            Some(Pod::F32) => d
                .chunks_exact(4)
                .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                .collect(),
            Some(Pod::F64) => d
                .chunks_exact(8)
                .map(|c| f64::from_le_bytes(c.try_into().unwrap_or([0; 8])) as f32)
                .collect(),
            _ => return bad("positions are not floating point"),
        })
    }

    fn threes(&self, p: &Property, nth: usize) -> Result<Vec<[f32; 3]>> {
        let all = self.f32s(p, nth)?;
        Ok(all.as_chunks::<3>().0.to_vec())
    }

    fn f64s(&self, p: &Property, nth: usize) -> Result<Vec<f64>> {
        Ok(match p.pod {
            Some(Pod::F16 | Pod::F32) => self.f32s(p, nth)?.into_iter().map(f64::from).collect(),
            Some(Pod::F64) => self
                .raw(p, nth)?
                .chunks_exact(8)
                .map(|c| f64::from_le_bytes(c.try_into().unwrap_or([0; 8])))
                .collect(),
            _ => Vec::new(),
        })
    }

    fn ints(&self, p: &Property, nth: usize) -> Result<Vec<i64>> {
        let d = self.raw(p, nth)?;
        let Some(pod) = p.pod else {
            return Ok(Vec::new());
        };
        let s = pod.size();
        Ok(d.chunks_exact(s)
            .map(|c| match pod {
                Pod::Bool | Pod::U8 => c[0] as i64,
                Pod::I8 => c[0] as i8 as i64,
                Pod::U16 => u16::from_le_bytes([c[0], c[1]]) as i64,
                Pod::I16 => i16::from_le_bytes([c[0], c[1]]) as i64,
                Pod::U32 => u32::from_le_bytes([c[0], c[1], c[2], c[3]]) as i64,
                Pod::I32 => i32::from_le_bytes([c[0], c[1], c[2], c[3]]) as i64,
                _ => i64::from_le_bytes(c.try_into().unwrap_or([0; 8])),
            })
            .collect())
    }

    fn u32s(&self, p: &Property, nth: usize) -> Result<Vec<u32>> {
        let all = self.ints(p, nth)?;
        Ok(all
            .into_iter()
            .map(|v| u32::try_from(v).unwrap_or(u32::MAX))
            .collect())
    }

    /// The properties of the compound of that name.
    fn within(&self, props: &[Property], name: &str) -> Result<Option<Vec<Property>>> {
        let own = props
            .iter()
            .find(|p| p.name == name && p.kind == Kind::Compound);
        own.map(|p| self.properties(Ogawa::group(p.raw)?))
            .transpose()
    }

    /// The first values of something each point, corner or face has, one for each: they may
    /// be written once with numbers that say which.
    fn spread(&self, p: &Property) -> Result<Vec<f32>> {
        if p.kind != Kind::Compound {
            return self.f32s(p, 0);
        }
        let own = self.properties(Ogawa::group(p.raw)?)?;
        let find = |n: &str| own.iter().find(|p| p.name == n);
        let (Some(values), Some(which)) = (find(".vals"), find(".indices")) else {
            return Ok(Vec::new());
        };
        let width = values.extent.max(1);
        let (all, which) = (self.f32s(values, 0)?, self.u32s(which, 0)?);
        let one = |i: &u32| {
            let at = (*i as usize).saturating_mul(width);
            all.get(at..at.saturating_add(width)).unwrap_or_default()
        };
        Ok(which.iter().flat_map(one).copied().collect())
    }
}

/// A number of half precision.
fn half(v: u16) -> f32 {
    let (e, m) = (i32::from(v >> 10 & 31), f32::from(v & 1023) / 1024.0);
    let k = match e {
        0 => m * 2f32.powi(-14),
        31 => f32::NAN,
        _ => (1.0 + m) * 2f32.powi(e - 15),
    };
    if v >> 15 == 0 { k } else { -k }
}

/// Lists the objects of an Alembic archive and its metadata.
pub fn archive(bytes: &[u8]) -> Result<Archive> {
    let (r, top, meta) = Reader::open(bytes)?;
    let mut out = Archive {
        objects: Vec::new(),
        metadata: metadata_pairs(&meta),
    };
    let mut stack = vec![(top, String::new(), 0usize)];
    while let Some((g, path, depth)) = stack.pop() {
        if depth > MAX_DEPTH || out.objects.len() >= MAX_OBJECTS {
            break;
        }
        let kids = r.child_objects(g)?;
        for (name, meta, cg) in kids.into_iter().rev() {
            let p = format!("{path}/{name}");
            let schema = metadata_pairs(&meta)
                .into_iter()
                .find(|(k, _)| k == "schema")
                .map(|(_, v)| v)
                .unwrap_or_default();
            out.objects.push(Object {
                path: p.clone(),
                schema,
            });
            stack.push((cg, p, depth + 1));
        }
    }
    // Depth-first order as in the file.
    out.objects.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

/// The transform of an `.xform` compound.
#[derive(Clone, Debug)]
struct Turn {
    /// It goes on from its parent's.
    inherits: bool,
    ops: Vec<i64>,
    values: Vec<f64>,
    /// Its values, when there are others later.
    moves: Option<Property>,
}

impl Turn {
    fn of(r: &Reader, props: &[Property]) -> Result<Option<Turn>> {
        let Some(own) = r.within(props, ".xform")? else {
            return Ok(None);
        };
        let find = |n: &str| own.iter().find(|p| p.name == n);
        let inherits = find(".inherits").map(|p| r.ints(p, 0)).transpose()?;
        let values = find(".vals");
        Ok(Some(Turn {
            inherits: inherits.and_then(|v| v.first().copied()).unwrap_or(1) != 0,
            ops: find(".ops")
                .map(|p| r.ints(p, 0))
                .transpose()?
                .unwrap_or_default(),
            values: values
                .map(|p| r.f64s(p, 0))
                .transpose()?
                .unwrap_or_default(),
            moves: values.filter(|p| p.moves).cloned(),
        }))
    }

    /// The transform with these values.
    fn affine(&self, values: &[f64]) -> Result<Affine> {
        let mut m = Affine::IDENTITY;
        let mut at = 0usize;
        let mut v = |n: usize| -> Vec<f64> {
            let all = (at..at + n).map(|i| values.get(i).copied().unwrap_or(0.0));
            at += n;
            all.collect()
        };
        for op in &self.ops {
            let a = match (op >> 4) & 15 {
                0 => {
                    let s = v(3);
                    Affine([
                        [s[0], 0.0, 0.0, 0.0],
                        [0.0, s[1], 0.0, 0.0],
                        [0.0, 0.0, s[2], 0.0],
                    ])
                }
                1 => {
                    let t = v(3);
                    Affine([
                        [1.0, 0.0, 0.0, t[0]],
                        [0.0, 1.0, 0.0, t[1]],
                        [0.0, 0.0, 1.0, t[2]],
                    ])
                }
                2 => {
                    let r = v(4);
                    rotation([r[0], r[1], r[2]], r[3])
                }
                3 => {
                    // Imath row-vector matrix, row major: transposed into column form.
                    let e = v(16);
                    Affine([
                        [e[0], e[4], e[8], e[12]],
                        [e[1], e[5], e[9], e[13]],
                        [e[2], e[6], e[10], e[14]],
                    ])
                }
                4 => rotation([1.0, 0.0, 0.0], v(1)[0]),
                5 => rotation([0.0, 1.0, 0.0], v(1)[0]),
                6 => rotation([0.0, 0.0, 1.0], v(1)[0]),
                _ => return bad("unknown transform operation"),
            };
            // The first operation is the outermost.
            m = m.then_after(&a);
        }
        Ok(m)
    }
}

/// A rotation of `deg` degrees about `axis`.
fn rotation(axis: [f64; 3], deg: f64) -> Affine {
    let l = (axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2]).sqrt();
    if l == 0.0 || !l.is_finite() {
        return Affine::IDENTITY;
    }
    let [x, y, z] = axis.map(|v| v / l);
    let (s, c) = deg.to_radians().sin_cos();
    let t = 1.0 - c;
    Affine([
        [t * x * x + c, t * x * y - s * z, t * x * z + s * y, 0.0],
        [t * x * y + s * z, t * y * y + c, t * y * z - s * x, 0.0],
        [t * x * z - s * y, t * y * z + s * x, t * z * z + c, 0.0],
    ])
}

/// One polygon mesh as stored (sample 0), with its placement in the archive.
#[derive(Clone, Debug)]
pub struct RawMesh {
    pub path: String,
    pub positions: Vec<[f32; 3]>,
    pub counts: Vec<u32>,
    pub indices: Vec<u32>,
    /// Object to archive transform: `out[r] = Σ m[r][c]·in[c] + m[r][3]`.
    pub transform: [[f64; 4]; 3],
    /// Its points or its place change over time.
    pub moves: bool,
    /// A subdivision surface: its creases, corners and holes.
    pub smooth: Option<Creases>,
    normals: Vec<[f32; 3]>,
    /// sRGB, one for each point, corner or face.
    colors: Vec<[u8; 4]>,
    /// The number of its place among [`Found::places`].
    place: usize,
    shape: MeshAt,
}

/// Where the shape of a mesh is in the file.
#[derive(Clone, Debug)]
struct MeshAt {
    points: Property,
    corners: Property,
    counts: Property,
}

/// One set of curves or points as stored (sample 0).
struct RawStrand {
    joined: bool,
    place: usize,
    props: Vec<Property>,
}

/// Where something is: a transform, or something that is not there at times.
#[derive(Debug)]
struct Place {
    up: Option<usize>,
    turn: Option<Turn>,
    /// Whether it is seen: 0 not, 1 yes, else as what it is in.
    seen: Option<Property>,
    /// Where it is at first.
    world: Affine,
    /// It or something above it moves or comes and goes.
    moves: bool,
}

/// Everything a walk through an archive finds.
struct Found {
    places: Vec<Place>,
    meshes: Vec<RawMesh>,
    strands: Vec<RawStrand>,
    skipped: Vec<String>,
}

/// The polygon meshes and subdivision surfaces (sample 0) of an archive, the schemas of
/// the other objects it holds (transforms excluded), and the archive's metadata.
pub fn meshes(bytes: &[u8]) -> Result<(Vec<RawMesh>, Vec<String>, String)> {
    let (r, top, meta) = Reader::open(bytes)?;
    let f = find(&r, top)?;
    Ok((f.meshes, f.skipped, meta))
}

/// The curves of an `AbcGeom_Curve` or the points of an `AbcGeom_Points` as they are at the
/// `nth` of their different samples: position and thickness.
fn lines(r: &Reader, props: &[Property], joined: bool, nth: usize) -> Result<Vec<Vec<[f64; 4]>>> {
    let find = |n: &str| props.iter().find(|p| p.name == n);
    let plain = |n: &str| find(n).filter(|p| p.kind != Kind::Compound);
    let Some(pp) = find("P") else {
        return Ok(Vec::new());
    };
    // What does not change is there once.
    let own = |p: &Property| if p.moves { nth } else { 0 };
    let flat = r.threes(pp, own(pp))?;
    let name = if joined { "width" } else { ".widths" };
    let widths = match find(name) {
        Some(w) if w.kind == Kind::Compound => r.spread(w)?.into_iter().map(f64::from).collect(),
        Some(w) => r.f64s(w, own(w))?,
        None => Vec::new(),
    };
    let n = flat.len();
    let points: Vec<[f64; 4]> = (flat.iter().enumerate())
        .map(|(i, p)| {
            let [x, y, z] = p.map(f64::from);
            let w = match widths.len() {
                1 => widths[0],
                k if k == n => widths[i],
                _ => 0.0,
            };
            [x, y, z, w / 2.0]
        })
        .collect();
    if !joined {
        return Ok(vec![points]);
    }
    let ints = |n: &str| plain(n).map(|p| r.ints(p, own(p))).transpose();
    let counts = ints("nVertices")?.unwrap_or_else(|| vec![n as i64]);
    let kind = ints("curveBasisAndType")?.unwrap_or_default();
    let kind = |i: usize| kind.get(i).copied().unwrap_or(0);
    let wrap = if kind(1) == 1 {
        Wrap::Closed
    } else {
        Wrap::Open
    };
    let basis = match kind(2) {
        1 => Some(Basis::Bezier),
        2 => Some(Basis::BSpline),
        3 => Some(Basis::CatmullRom),
        _ => None,
    };
    let orders = ints(".orders")?.unwrap_or_default();
    let knots = plain(".knots").map(|p| r.f64s(p, own(p))).transpose()?;
    let knots = knots.unwrap_or_default();
    let steps = curve::steps(n);
    let (mut start, mut knot) = (0usize, 0usize);
    let mut out = Vec::new();
    for (nth, c) in counts.into_iter().enumerate() {
        let count = usize::try_from(c).unwrap_or(0);
        let Some(own) = points.get(start..start.saturating_add(count)) else {
            break;
        };
        start += count;
        let order = orders.get(nth).map_or(4, |&o| usize::from(o as u8));
        let own_knots = knots.get(knot..knot + count + order).unwrap_or(&[]);
        knot += count + order;
        let mut at = match (kind(0), basis) {
            (0, Some(b)) => curve::cubic(own, b, wrap, steps),
            (0 | 2, _) => curve::nurbs(own, &[], order, own_knots, steps).unwrap_or(own.to_vec()),
            _ => own.to_vec(),
        };
        if kind(0) == 1 && wrap == Wrap::Closed {
            at.extend(at.first().copied());
        }
        out.push(at);
    }
    Ok(out)
}

/// The colours of a surface: the first there are among what a program has added to it.
fn colours(r: &Reader, geom: &[Property]) -> Result<Vec<[u8; 4]>> {
    let Some(own) = r.within(geom, ".arbGeomParams")? else {
        return Ok(Vec::new());
    };
    let rgb = |p: &&Property| {
        p.meta.contains("interpretation=rgb") || matches!(&*p.name, "Cs" | "Cd" | "Col")
    };
    let Some(p) = own.iter().find(rgb) else {
        return Ok(Vec::new());
    };
    let values = match p.kind {
        Kind::Compound => r.within(&own, &p.name)?.unwrap_or_default(),
        _ => vec![p.clone()],
    };
    let width = values
        .iter()
        .find(|p| p.name != ".indices")
        .map_or(0, |p| p.extent);
    // Whole numbers are not colours this knows.
    let all = r.spread(p).unwrap_or_default();
    let one = |c: &[f32]| {
        let [x, y, z] = [c[0], c[1], c[2]].map(linear_to_srgb8);
        let a = c
            .get(3)
            .map_or(255, |a| (a.clamp(0.0, 1.0) * 255.0).round() as u8);
        [x, y, z, a]
    };
    Ok(match width {
        3 | 4 => all.chunks_exact(width).map(one).collect(),
        _ => Vec::new(),
    })
}

/// A mesh with the `.geom` properties `gp`, at `place`.
fn mesh(
    r: &Reader,
    gp: &[Property],
    round: bool,
    path: &str,
    (place, at): (usize, &Place),
) -> Result<Option<RawMesh>> {
    let find = |n: &str| gp.iter().find(|p| p.name == n);
    let (Some(points), Some(corners), Some(counts)) =
        (find("P"), find(".faceIndices"), find(".faceCounts"))
    else {
        return Ok(None);
    };
    let ints = |n: &str| find(n).map_or(Ok(Vec::new()), |p| r.u32s(p, 0));
    let reals = |n: &str| find(n).map_or(Ok(Vec::new()), |p| r.f64s(p, 0));
    let flat = find(".scheme")
        .and_then(|p| r.raw(p, 0).ok())
        .is_some_and(|s| s.starts_with(b"bilinear"));
    let smooth = match round && !flat {
        true => Some(Creases {
            runs: ints(".creaseIndices")?,
            lengths: ints(".creaseLengths")?,
            sharpness: reals(".creaseSharpnesses")?,
            corners: ints(".cornerIndices")?,
            corner_sharpness: reals(".cornerSharpnesses")?,
            holes: ints(".holes")?,
            round: ints(".interpolateBoundary")?.first() == Some(&2),
        }),
        false => None,
    };
    let normals = find("N").map(|p| r.spread(p)).transpose();
    let normals = normals.unwrap_or_default().unwrap_or_default();
    Ok(Some(RawMesh {
        path: path.to_owned(),
        positions: r.threes(points, 0)?,
        counts: r.u32s(counts, 0)?,
        indices: r.u32s(corners, 0)?,
        transform: at.world.0,
        moves: at.moves || points.moves || corners.moves,
        smooth,
        normals: normals.as_chunks::<3>().0.to_vec(),
        colors: colours(r, gp)?,
        place,
        shape: MeshAt {
            points: points.clone(),
            corners: corners.clone(),
            counts: counts.clone(),
        },
    }))
}

fn find(r: &Reader, top: u64) -> Result<Found> {
    let mut out = Found {
        places: vec![Place {
            up: None,
            turn: None,
            seen: None,
            world: Affine::IDENTITY,
            moves: false,
        }],
        meshes: Vec::new(),
        strands: Vec::new(),
        skipped: Vec::new(),
    };
    let mut stack = vec![(top, 0usize, String::new(), 0usize)];
    let mut visited = 0usize;
    while let Some((g, up, path, depth)) = stack.pop() {
        if depth > MAX_DEPTH {
            continue;
        }
        for (name, meta, cg) in r.child_objects(g)? {
            visited += 1;
            if visited > MAX_OBJECTS {
                return Err(Error::TooLarge(format!("more than {MAX_OBJECTS} objects")));
            }
            let path = format!("{path}/{name}");
            let schema = metadata_pairs(&meta)
                .into_iter()
                .find(|(k, _)| k == "schema")
                .map(|(_, v)| v)
                .unwrap_or_default();
            let props = r.own(cg)?;
            let turn = match schema.starts_with("AbcGeom_Xform") {
                true => Turn::of(r, &props)?,
                false => None,
            };
            let seen = props
                .iter()
                .find(|p| p.name == "visible" && p.kind != Kind::Compound);
            let mut place = up;
            if turn.is_some() || seen.is_some() {
                let above = &out.places[up];
                let world = match &turn {
                    Some(t) if t.inherits => above.world.then_after(&t.affine(&t.values)?),
                    Some(t) => t.affine(&t.values)?,
                    None => above.world,
                };
                let own = turn.as_ref().is_some_and(|t| t.moves.is_some());
                place = out.places.len();
                out.places.push(Place {
                    up: Some(up),
                    moves: above.moves || own || seen.is_some_and(|p| p.moves),
                    turn,
                    seen: seen.cloned(),
                    world,
                });
            }
            let geom = r.within(&props, ".geom")?;
            let is = |what: &str| {
                schema
                    .strip_prefix("AbcGeom_")
                    .is_some_and(|s| s.starts_with(what))
            };
            match geom {
                Some(gp) if is("PolyMesh") || is("SubD") => {
                    let at = (place, &out.places[place]);
                    out.meshes.extend(mesh(r, &gp, is("SubD"), &path, at)?);
                }
                Some(gp) if is("Curve") || is("Points") => out.strands.push(RawStrand {
                    joined: is("Curve"),
                    place,
                    props: gp,
                }),
                // Names for some of the faces of a mesh.
                _ if is("Xform") || is("PolyMesh") || is("SubD") || is("FaceSet") => {}
                _ if !schema.is_empty() && !out.skipped.contains(&schema) => {
                    out.skipped.push(schema.clone());
                }
                _ => {}
            }
            stack.push((cg, place, path, depth + 1));
        }
    }
    Ok(out)
}

/// Reads every polygon mesh and subdivision surface, curve and set of points, placed by its
/// transforms.
pub fn read(bytes: &[u8], limits: &Limits) -> Result<Mesh> {
    let (r, top, meta) = Reader::open(bytes)?;
    let found = find(&r, top)?;
    if found.meshes.is_empty() && found.strands.is_empty() {
        return Err(Error::Unsupported(if found.skipped.is_empty() {
            "this Alembic archive holds no geometry".into()
        } else {
            format!(
                "this Alembic archive holds no geometry to show, only {}",
                found.skipped.join(", ")
            )
        }));
    }
    let mut b = Builder::new(limits);
    moves::build(&r, &found, &mut b)?;
    for s in found.skipped {
        b.note(format!("{s} objects are not drawn"));
    }
    let mut m = b.finish()?;
    m.up = Up::Y;
    let meta = metadata_pairs(&meta);
    m.generator = meta
        .iter()
        .find(|(k, _)| k == "_ai_Application")
        .map(|(_, v)| v.clone());
    m.title = meta
        .iter()
        .find(|(k, _)| k == "_ai_Description")
        .map(|(_, v)| v.clone())
        .filter(|s| !s.is_empty() && s != "unknown");
    Ok(m)
}

/// Adds a mesh, as something at `xf`.
fn put(b: &mut Builder, m: &RawMesh, xf: &Affine) -> Result<()> {
    let poly = poly(m);
    match &m.smooth {
        Some(creases) => emit_smooth(b, &poly, creases, xf),
        None => emit(b, &poly, xf),
    }
}

fn poly(m: &RawMesh) -> Poly<'_> {
    let mut poly = Poly::new(&m.positions, &m.counts, &m.indices);
    // Alembic faces wind clockwise.
    poly.clockwise = true;
    let n = |len: usize| (len == m.indices.len(), len == m.positions.len());
    poly.normals = match n(m.normals.len()) {
        (true, _) => Attr::Corner(&m.normals),
        (_, true) => Attr::Vertex(&m.normals),
        _ => Attr::None,
    };
    poly.colors = match n(m.colors.len()) {
        (true, _) => Attr::Corner(&m.colors),
        (_, true) => Attr::Vertex(&m.colors),
        _ if m.colors.len() == m.counts.len() => Attr::Face(&m.colors),
        _ if m.colors.len() == 1 => Attr::Constant(m.colors[0]),
        _ => Attr::None,
    };
    if m.normals.is_empty() || m.positions.is_empty() {
        poly.normals = Attr::None;
    }
    if m.colors.is_empty() {
        poly.colors = Attr::None;
    }
    poly
}

/// A generated archive for tests elsewhere ([`crate::fixtures::alembic`]).
#[doc(hidden)]
pub mod fixture {
    use super::DATA_BIT;

    /// Writes an Ogawa file: groups and data blocks appended, children as offsets.
    struct W {
        d: Vec<u8>,
    }

    type Prop = (u64, Vec<u8>);

    impl W {
        fn data(&mut self, b: &[u8]) -> u64 {
            if b.is_empty() {
                return DATA_BIT;
            }
            let at = self.d.len() as u64;
            self.d.extend_from_slice(&(b.len() as u64).to_le_bytes());
            self.d.extend_from_slice(b);
            at | DATA_BIT
        }
        fn group(&mut self, kids: &[u64]) -> u64 {
            let at = self.d.len() as u64;
            self.d.extend_from_slice(&(kids.len() as u64).to_le_bytes());
            for k in kids {
                self.d.extend_from_slice(&k.to_le_bytes());
            }
            at
        }
        /// A one-sample property (`kind` 1 scalar, 2 array) of `pod` with `extent`.
        fn prop(&mut self, kind: u32, name: &str, pod: u32, extent: u32, values: &[u8]) -> Prop {
            self.moving(kind, name, pod, extent, &[values.to_vec()])
        }
        /// The same with several samples, at the times of the second list.
        fn moving(
            &mut self,
            kind: u32,
            name: &str,
            pod: u32,
            extent: u32,
            values: &[Vec<u8>],
        ) -> Prop {
            let mut kids = Vec::new();
            for v in values {
                let mut sample = vec![0u8; 16];
                sample.extend_from_slice(v);
                kids.push(self.data(&sample));
                if kind == 2 {
                    kids.push(self.data(&[]));
                }
            }
            let g = self.group(&kids);
            let timed = u32::from(values.len() > 1) << 8;
            let info: u32 = kind | (pod << 4) | timed | (extent << 12);
            let mut h = info.to_le_bytes().to_vec();
            h.push(values.len() as u8);
            if timed != 0 {
                h.push(1);
            }
            h.push(name.len() as u8);
            h.extend_from_slice(name.as_bytes());
            (g, h)
        }
        fn compound(&mut self, props: &[Prop]) -> u64 {
            let mut headers = Vec::new();
            let mut kids: Vec<u64> = Vec::new();
            for (g, h) in props {
                kids.push(*g);
                headers.extend_from_slice(h);
            }
            kids.push(self.data(&headers));
            self.group(&kids)
        }
        /// The archive whose top object is `top`.
        fn finish(mut self, top: u64) -> Vec<u8> {
            let v = self.data(&1i32.to_le_bytes());
            let lib = self.data(&10703i32.to_le_bytes());
            let meta = self.data(b"_ai_Application=Specular test");
            // One a second, and one every tenth from one second on.
            let mut times = Vec::new();
            for (cycle, start) in [(1.0f64, 0.0f64), (0.1, 1.0)] {
                times.extend_from_slice(&3u32.to_le_bytes());
                times.extend_from_slice(&cycle.to_le_bytes());
                times.extend_from_slice(&1u32.to_le_bytes());
                times.extend_from_slice(&start.to_le_bytes());
            }
            let ts = self.data(&times);
            let idx = self.data(&[]);
            let root = self.group(&[v, lib, top, meta, ts, idx]);
            self.d[8..16].copy_from_slice(&root.to_le_bytes());
            self.d
        }
        fn compound_header(name: &str) -> Vec<u8> {
            let mut h = 0u32.to_le_bytes().to_vec();
            h.push(name.len() as u8);
            h.extend_from_slice(name.as_bytes());
            h
        }
    }

    fn le<T: Copy, const N: usize>(v: &[T], f: impl Fn(T) -> [u8; N]) -> Vec<u8> {
        v.iter().flat_map(|x| f(*x)).collect()
    }

    fn object_header(name: &str, schema: &str) -> Vec<u8> {
        let mut h = (name.len() as u32).to_le_bytes().to_vec();
        h.extend_from_slice(name.as_bytes());
        h.push(0xFF);
        let meta = format!("schema={schema}");
        h.extend_from_slice(&(meta.len() as u32).to_le_bytes());
        h.extend_from_slice(meta.as_bytes());
        h.extend_from_slice(&[0u8; 32]);
        h
    }

    /// An archive with `/xf/quad`: a unit quad translated by (10, 0, 0).
    pub fn quad_archive() -> Vec<u8> {
        let mut w = W {
            d: b"Ogawa\xff\x00\x01\0\0\0\0\0\0\0\0".to_vec(),
        };
        let pts = [0f32, 0., 0., 1., 0., 0., 1., 1., 0., 0., 1., 0.];
        let p = w.prop(2, "P", 10, 3, &le(&pts, f32::to_le_bytes));
        let fi = w.prop(
            2,
            ".faceIndices",
            6,
            1,
            &le(&[0i32, 1, 2, 3], i32::to_le_bytes),
        );
        let fc = w.prop(2, ".faceCounts", 6, 1, &le(&[4i32], i32::to_le_bytes));
        let geom = w.compound(&[p, fi, fc]);
        let quad_props = w.compound(&[(geom, W::compound_header(".geom"))]);
        let quad_headers = w.data(&[0u8; 32]);
        let quad = w.group(&[quad_props, quad_headers]);
        // One translate operation and its three values.
        let ops = w.prop(1, ".ops", 1, 1, &[0x10]);
        let vals = w.prop(1, ".vals", 11, 3, &le(&[10f64, 0.0, 0.0], f64::to_le_bytes));
        let xform = w.compound(&[ops, vals]);
        let xf_props = w.compound(&[(xform, W::compound_header(".xform"))]);
        let xf_headers = w.data(&object_header("quad", "AbcGeom_PolyMesh_v1"));
        let xf = w.group(&[xf_props, quad, xf_headers]);
        let top_props = w.compound(&[]);
        let top_headers = w.data(&object_header("xf", "AbcGeom_Xform_v3"));
        let top = w.group(&[top_props, xf, top_headers]);
        w.finish(top)
    }

    /// An archive in which everything there is moves over two tenths of a second: `/xf` turns
    /// half round z and goes 10 up, on it `/xf/quad` whose points spread and `/xf/ghost` that
    /// comes at the second sample; `/drop` whose faces change, `/line` and `/dots`.
    pub fn moving_archive() -> Vec<u8> {
        let mut w = W {
            d: b"Ogawa\xff\x00\x01\0\0\0\0\0\0\0\0".to_vec(),
        };
        let floats = |v: &[f32]| le(v, f32::to_le_bytes);
        let ints = |v: &[i32]| le(v, i32::to_le_bytes);
        let square =
            |s: f32, x: f32| -> [f32; 12] { [x, 0., 0., x + s, 0., 0., x + s, s, 0., x, s, 0.] };
        let object = |w: &mut W, props: Vec<Prop>, more: Vec<Prop>| {
            let geom = w.compound(&props);
            let mut own = vec![(geom, W::compound_header(".geom"))];
            own.extend(more);
            let own = w.compound(&own);
            let none = w.data(&[0u8; 32]);
            w.group(&[own, none])
        };
        let mesh = |w: &mut W, points: &[[f32; 12]], more: Vec<Prop>| {
            let own: Vec<Vec<u8>> = points.iter().map(|p| floats(p)).collect();
            let props = vec![
                w.moving(2, "P", 10, 3, &own),
                w.prop(2, ".faceIndices", 6, 1, &ints(&[0, 1, 2, 3])),
                w.prop(2, ".faceCounts", 6, 1, &ints(&[4])),
            ];
            object(w, props, more)
        };
        let quad = mesh(
            &mut w,
            &[square(1.0, 1.0), square(1.0, 1.0), square(2.0, 1.0)],
            vec![],
        );
        let seen = w.moving(1, "visible", 2, 1, &[vec![0], vec![1], vec![255]]);
        let ghost = mesh(&mut w, &[square(1.0, 5.0)], vec![seen]);
        let ops = w.prop(1, ".ops", 1, 2, &[0x10, 0x60]);
        let turn = |up: f64, by: f64| le(&[0.0, 0.0, up, by], f64::to_le_bytes);
        let steps = [turn(0.0, 0.0), turn(5.0, 90.0), turn(10.0, 180.0)];
        let vals = w.moving(1, ".vals", 11, 4, &steps);
        let xform = w.compound(&[ops, vals]);
        let props = w.compound(&[(xform, W::compound_header(".xform"))]);
        let listed = |all: &[(&str, &str)]| {
            let own = |(n, s): &(&str, &str)| {
                let mut h = object_header(n, s);
                h.truncate(h.len() - 32);
                h
            };
            let mut h: Vec<u8> = all.iter().flat_map(own).collect();
            h.extend_from_slice(&[0; 32]);
            h
        };
        let kids = [
            ("quad", "AbcGeom_PolyMesh_v1"),
            ("ghost", "AbcGeom_PolyMesh_v1"),
        ];
        let heads = w.data(&listed(&kids));
        let xf = w.group(&[props, quad, ghost, heads]);

        let small = [100f32, 0., 0., 101., 0., 0., 100., 1., 0.];
        let props = vec![
            w.moving(
                2,
                "P",
                10,
                3,
                &[floats(&small), floats(&square(3.0, 100.0))],
            ),
            w.moving(
                2,
                ".faceIndices",
                6,
                1,
                &[ints(&[0, 1, 2]), ints(&[0, 1, 2, 3])],
            ),
            w.moving(2, ".faceCounts", 6, 1, &[ints(&[3]), ints(&[4])]),
        ];
        let drop = object(&mut w, props, vec![]);

        let lines = [
            [200f32, 0., 0., 200., 0., 10.],
            [200., 0., 0., 210., 0., 0.],
        ];
        let props = vec![
            w.moving(2, "P", 10, 3, &[floats(&lines[0]), floats(&lines[1])]),
            w.prop(2, "nVertices", 6, 1, &ints(&[2])),
            w.prop(1, "curveBasisAndType", 1, 4, &[1, 0, 0, 0]),
            w.prop(2, "width", 10, 1, &floats(&[0.2])),
        ];
        let line = object(&mut w, props, vec![]);

        let one = [300f32, 0., 0.];
        let two = [300f32, 0., 5., 308., 0., 0.];
        let ids = |v: &[u64]| le(v, u64::to_le_bytes);
        let props = vec![
            w.moving(
                2,
                "P",
                10,
                3,
                &[floats(&one), floats(&two), floats(&[308.0, 0.0, 5.0])],
            ),
            w.moving(2, ".pointIds", 7, 1, &[ids(&[7]), ids(&[7, 9]), ids(&[9])]),
            w.prop(2, ".widths", 10, 1, &floats(&[0.2])),
        ];
        let dots = object(&mut w, props, vec![]);

        let none = w.compound(&[]);
        let heads = w.data(&listed(&[
            ("xf", "AbcGeom_Xform_v3"),
            ("drop", "AbcGeom_PolyMesh_v1"),
            ("line", "AbcGeom_Curve_v2"),
            ("dots", "AbcGeom_Points_v1"),
        ]));
        let top = w.group(&[none, xf, drop, line, dots, heads]);
        w.finish(top)
    }

    /// An archive of a straight curve, a cubic one that is given as its four points only
    /// (no basis or knots: its points are joined), and two points.
    pub fn strand_archive() -> Vec<u8> {
        let mut w = W {
            d: b"Ogawa\xff\x00\x01\0\0\0\0\0\0\0\0".to_vec(),
        };
        let pts = [0f32, 0., 0., 1., 0., 0., 1., 1., 0., 0., 0., 5., 2., 0., 5.];
        let p = w.prop(2, "P", 10, 3, &le(&pts, f32::to_le_bytes));
        let n = w.prop(2, "nVertices", 6, 1, &le(&[3i32, 2], i32::to_le_bytes));
        let kind = w.prop(1, "curveBasisAndType", 1, 4, &[1, 0, 0, 0]);
        let geom = w.compound(&[p, n, kind]);
        let props = w.compound(&[(geom, W::compound_header(".geom"))]);
        let none = w.data(&[0u8; 32]);
        let line = w.group(&[props, none]);
        let p = w.prop(2, "P", 10, 3, &le(&pts[..6], f32::to_le_bytes));
        let wide = w.prop(2, ".widths", 10, 1, &le(&[0.1f32, 0.05], f32::to_le_bytes));
        let geom = w.compound(&[p, wide]);
        let props = w.compound(&[(geom, W::compound_header(".geom"))]);
        let none = w.data(&[0u8; 32]);
        let dots = w.group(&[props, none]);
        let props = w.compound(&[]);
        let mut h = object_header("line", "AbcGeom_Curve_v2");
        h.truncate(h.len() - 32);
        h.extend(object_header("dots", "AbcGeom_Points_v1"));
        let headers = w.data(&h);
        let top = w.group(&[props, line, dots, headers]);
        w.finish(top)
    }
}

#[cfg(test)]
mod tests {
    use super::fixture::{moving_archive, quad_archive};
    use super::*;

    #[test]
    fn generated_quad() {
        let d = quad_archive();
        let a = archive(&d).unwrap();
        let objects: Vec<(&str, &str)> = a
            .objects
            .iter()
            .map(|o| (o.path.as_str(), o.schema.as_str()))
            .collect();
        assert_eq!(
            objects,
            vec![
                ("/xf", "AbcGeom_Xform_v3"),
                ("/xf/quad", "AbcGeom_PolyMesh_v1")
            ]
        );
        let (meshes, skipped, _) = meshes(&d).unwrap();
        assert!(skipped.is_empty());
        assert_eq!(meshes[0].counts, vec![4]);
        assert_eq!(meshes[0].transform[0][3], 10.0);
        let m = read(&d, &Limits::default()).unwrap();
        assert_eq!(m.triangle_count(), 2);
        assert_eq!(m.generator.as_deref(), Some("Specular test"));
        assert!(m.positions.iter().all(|p| p[0] >= 10.0 && p[0] <= 11.0));
    }

    #[test]
    fn everything_that_moves() {
        let d = moving_archive();
        let mut m = read(&d, &Limits::default()).unwrap();
        assert_eq!(m.notes, Vec::<String>::new());
        let clips = &m.motion.as_ref().unwrap().clips;
        assert_eq!(clips.len(), 1);
        assert_eq!(clips[0].start, 1.0);
        assert!((clips[0].length() - 0.2).abs() < 1e-5);
        // What is there between two places on x, as whole numbers; points and lines without
        // their thickness.
        let thick = m.positions.iter().map(|p| 300.0 - p[0]);
        let thick = thick.filter(|x| *x < 50.0).fold(0.0, f32::max);
        let around = |m: &Mesh, x: std::ops::Range<f32>| {
            let mut b = crate::Bounds::EMPTY;
            for t in m.indices.as_chunks::<3>().0 {
                let t = t.map(|i| m.positions[i as usize]);
                if t.iter().all(|p| x.contains(&p[0])) && t[0] != t[1] {
                    t.iter().for_each(|p| b.add(*p));
                }
            }
            let less = if x.start > 250.0 { thick } else { 0.0 };
            let whole = |v: f32| if v.is_finite() { v.round() as i32 } else { -99 };
            [
                b.min.map(|v| whole(v + less)),
                b.max.map(|v| whole(v - less)),
            ]
        };
        let near = -50.0..50.0;
        assert_eq!(around(&m, near.clone()), [[1, 0, 0], [2, 1, 0]]);
        assert_eq!(around(&m, 90.0..110.0), [[100, 0, 0], [101, 1, 0]]);
        assert_eq!(around(&m, 195.0..220.0), [[200, 0, 0], [200, 0, 10]]);
        assert_eq!(around(&m, 295.0..320.0), [[300, 0, 0], [300, 0, 0]]);
        m.move_to(Some(0), 0.05);
        // An eighth of a turn, half way to where it is next.
        let b = around(&m, near.clone());
        assert!([[2, 2], [3, 3]].contains(&[b[0][2], b[1][2]]), "{b:?}");
        m.move_to(Some(0), 0.1);
        assert_eq!(around(&m, near.clone()), [[-1, 1, 5], [0, 6, 5]]);
        assert_eq!(around(&m, 90.0..110.0), [[100, 0, 0], [103, 3, 0]]);
        assert_eq!(around(&m, 195.0..220.0), [[200, 0, 0], [210, 0, 0]]);
        assert_eq!(around(&m, 295.0..320.0), [[300, 0, 0], [308, 0, 5]]);
        m.move_to(Some(0), 0.2);
        assert_eq!(around(&m, near), [[-6, -2, 10], [-1, 0, 10]]);
        assert_eq!(around(&m, 295.0..320.0), [[308, 0, 5], [308, 0, 5]]);
        // Damage makes nothing worse than an error.
        for i in (16..d.len()).step_by(7) {
            let mut x = d.clone();
            x[i] ^= 0x5A;
            let _ = read(&x, &Limits::default());
        }
        for n in (0..d.len()).step_by(11) {
            let _ = read(&d[..n], &Limits::default());
        }
    }

    #[test]
    fn refusals_and_damage() {
        let hdf5 = b"\x89HDF\r\n\x1a\n\0\0\0\0\0\0\0\0";
        assert!(read(hdf5, &Limits::default()).is_err());
        let d = quad_archive();
        for n in 0..d.len() {
            let _ = read(&d[..n], &Limits::default());
            let _ = archive(&d[..n]);
        }
        let mut x = d.clone();
        for i in (16..x.len()).step_by(5) {
            x[i] ^= 0xA5;
            let _ = read(&x, &Limits::default());
        }
    }
}
