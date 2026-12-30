//! Points sorted into a k-d tree: every step says how many of the points there are lie in the
//! lower half along one axis, until one or two are left, whose remaining bits follow.

use super::{Attribute, Model, RBits, Reader, bad, described, greatest, signed};
use crate::{Error, Result};

/// Bits, the highest of each four bytes first.
struct Words<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Words<'a> {
    fn new(r: &mut Reader<'a>) -> Result<Words<'a>> {
        let n = r.i32()? as u32 as usize;
        if n == 0 || !n.is_multiple_of(4) {
            return Err(bad("bits of an odd length"));
        }
        Ok(Words {
            b: r.take(n)?,
            at: 0,
        })
    }

    fn get(&mut self, n: u32) -> Result<u32> {
        let mut v = 0u32;
        for _ in 0..n {
            let byte = self.b.get(self.at / 32 * 4 + 3 - self.at % 32 / 8);
            let byte = byte.ok_or_else(|| bad("the bits end early"))?;
            v = v << 1 | u32::from(byte >> (7 - self.at % 8) & 1);
            self.at += 1;
        }
        Ok(v)
    }
}

/// How many points go where: plain, by likelihood, or with a likelihood for each place.
enum Numbers<'a> {
    Plain(Words<'a>),
    Coded(RBits<'a>),
    Folded(Vec<RBits<'a>>),
}

impl<'a> Numbers<'a> {
    fn new(r: &mut Reader<'a>, level: u8) -> Result<Numbers<'a>> {
        Ok(match level {
            0 | 1 => Numbers::Plain(Words::new(r)?),
            2 | 3 => Numbers::Coded(RBits::new(r)?),
            _ => {
                // One more is for single bits, which are not asked for.
                let all = (0..33).map(|_| RBits::new(r));
                Numbers::Folded(all.collect::<Result<_>>()?)
            }
        })
    }

    fn get(&mut self, n: u32) -> Result<u32> {
        Ok(match self {
            Numbers::Plain(w) => w.get(n)?,
            Numbers::Coded(b) => (0..n).fold(0, |v, _| v << 1 | u32::from(b.bit())),
            Numbers::Folded(all) => {
                let own = all.iter_mut().take(n as usize);
                own.fold(0, |v, b| v << 1 | u32::from(b.bit()))
            }
        })
    }
}

/// `n` points of `dims` whole numbers.
fn points(r: &mut Reader<'_>, n: usize, dims: usize, level: u8) -> Result<Vec<u32>> {
    let bits = r.i32()? as u32;
    let count = r.i32()? as u32 as usize;
    if bits > 32 || count != n {
        return Err(bad("points that do not add up"));
    }
    let mut out = Vec::new();
    if n == 0 {
        return Ok(out);
    }
    let mut numbers = Numbers::new(r, level)?;
    let mut rest = Words::new(r)?;
    let mut axes = Words::new(r)?;
    let mut halves = Words::new(r)?;
    out.reserve_exact(n * dims);
    // Where the box of each step begins, and how often each axis was halved.
    let mut base = vec![0u32; dims];
    let mut levels = vec![0u32; dims];
    let mut waiting = vec![(count, 0usize, 0usize)];
    while let Some((left, last, at)) = waiting.pop() {
        let own = at * dims;
        let axis = if level < 6 {
            (last + 1) % dims
        } else if left < 64 {
            let all = &levels[own..own + dims];
            (1..dims).fold(0, |best, i| if all[best] > all[i] { i } else { best })
        } else {
            axes.get(4)? as usize
        };
        if axis >= dims {
            return Err(bad("an axis there is not"));
        }
        let more = bits - levels[own + axis];
        if more == 0 {
            for _ in 0..left {
                out.extend_from_slice(&base[own..own + dims]);
            }
            continue;
        }
        if left <= 2 {
            for _ in 0..left {
                let first = out.len();
                out.extend_from_slice(&base[own..own + dims]);
                for k in (axis..dims).chain(0..axis) {
                    out[first + k] |= rest.get(bits - levels[own + k])?;
                }
            }
            continue;
        }
        let k = numbers.get(left.ilog2())? as usize;
        let lower = (left / 2).checked_sub(k);
        let mut lower = lower.ok_or_else(|| bad("points that do not add up"))?;
        let mut upper = left - lower;
        if lower != upper && halves.get(1)? == 0 {
            (lower, upper) = (upper, lower);
        }
        // The upper half has a box of its own; the lower keeps this one.
        levels[own + axis] += 1;
        if base.len() < own + 2 * dims {
            base.resize(own + 2 * dims, 0);
            levels.resize(own + 2 * dims, 0);
        }
        base.copy_within(own..own + dims, own + dims);
        levels.copy_within(own..own + dims, own + dims);
        base[own + dims + axis] += 1 << (more - 1);
        if lower > 0 {
            waiting.push((lower, axis, at));
        }
        if upper > 0 {
            waiting.push((upper, axis, at + 1));
        }
    }
    Ok(out)
}

/// The attributes of `n` sorted points.
pub(super) fn read(r: &mut Reader<'_>, n: usize) -> Result<Model> {
    if r.u8()? != 1 {
        return Err(bad("sorted points in several groups"));
    }
    let specs = described(r)?;
    for s in &specs {
        if !matches!(s.data, 1..=6 | 9) {
            return Err(Error::Unsupported(format!("Draco data type {}", s.data)));
        }
    }
    let dims: usize = specs.iter().map(|s| s.comps).sum();
    if dims == 0
        || n.checked_mul(dims)
            .is_none_or(|all| all > isize::MAX as usize / 8)
    {
        return Err(bad("points of an odd size"));
    }
    let level = r.u8()?;
    if level > 6 {
        return Err(Error::Unsupported(format!(
            "Draco compression level {level}"
        )));
    }
    let all = points(r, n, dims, level)?;
    // What the numbers stand for: first of the real ones, then of those with a sign.
    let mut scales = Vec::new();
    for s in specs.iter().filter(|s| s.data == 9) {
        let low: Vec<f32> = (0..s.comps).map(|_| r.f32()).collect::<Result<_>>()?;
        let range = r.f32()?;
        let bits = r.u8()?;
        if !(1..=31).contains(&bits) {
            return Err(bad("a precision out of range"));
        }
        scales.push((low, range / ((1u32 << bits) - 1) as f32));
    }
    let mut scales = scales.into_iter();
    let mut from = 0;
    let mut out = Vec::new();
    for s in specs {
        let limit = greatest(s.data);
        let own = all
            .chunks_exact(dims)
            .flat_map(|p| &p[from..from + s.comps]);
        let mut values: Vec<f32> = match s.data {
            9 => {
                let (low, step) = scales.next().unwrap_or_default();
                let one = |(i, v): (usize, &u32)| *v as f32 * step + low[i % s.comps];
                own.enumerate().map(one).collect()
            }
            1 | 3 | 5 => {
                let mut low = Vec::with_capacity(s.comps);
                for _ in 0..s.comps {
                    low.push(i64::from(signed(r.count()? as u32)));
                }
                let one = |(i, v): (usize, &u32)| (i64::from(*v) + low[i % s.comps]) as f32;
                own.enumerate().map(one).collect()
            }
            _ => own.map(|v| *v as f32).collect(),
        };
        if let Some(m) = limit.filter(|_| s.normalized) {
            values.iter_mut().for_each(|v| *v = (*v / m).max(-1.0));
        }
        from += s.comps;
        out.push(Attribute {
            id: s.id,
            kind: s.kind,
            comps: s.comps,
            values,
            most: limit.filter(|_| !s.normalized),
        });
    }
    Ok(Model {
        points: n,
        faces: Vec::new(),
        attributes: out,
    })
}
