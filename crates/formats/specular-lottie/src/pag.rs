//! PAG animations (Tencent's libpag, version 1 files), read into the same layer tree as
//! Lottie ones.
//!
//! A file is a stream of tags: fonts, pictures, then compositions, the last of which is the
//! one shown. Most tags are blocks: a row of bits says which attributes are there and which
//! of them move, then come their values. Compositions kept as pictures (frames that change
//! parts of the one before) or as H.264 video, its opacity beside the colours, are decoded
//! frame by frame.
//!
//! Layers, shapes, masks, mattes, text with its animators, blurs, shadows and glows are
//! drawn; the other effects and styles, cameras and sounds are counted.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use specular_drawpage::{Image, ImageDecoder, Point};

use crate::cut::How;
use crate::effect::Effect;
use crate::film::{Film, Patch, Shot};
use crate::prop::{Bez, Key, PathKey, PathProp, Prop};
use crate::text::{Along, Animator, Doc, Font, Fonts, Range, Text};
use crate::{
    Animation, Content, Error, Gradient, Ink, Item, Layer, MAX_DEPTH, Mask, Picture, Star, Style,
    Transform, blend,
};

/// Steps of positions and of easing curves, and of gradient places.
const PLACE: f64 = 0.05;
const EASE: f64 = 0.005;
const STOP: f64 = 0.00002;
/// A blur's deviation is half its measure; effects count 0.3 for each unit.
const BLUR: f64 = 0.5 / 0.3;

/// Whether `d` is a PAG file (of any version).
pub fn is_pag(d: &[u8]) -> bool {
    d.len() >= 11
        && d.starts_with(b"PAG")
        && (1..=3).contains(&d[3])
        && matches!(d[8], b'U' | b'Z' | b'L')
}

/// Reads a file of bytes and bits, the lowest bit of a byte first.
struct Bits<'a> {
    d: &'a [u8],
    bit: usize,
}

impl<'a> Bits<'a> {
    fn new(d: &'a [u8]) -> Bits<'a> {
        Bits { d, bit: 0 }
    }

    /// Bytes from the next whole one on.
    fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let at = self.bit.div_ceil(8);
        let b = self.d.get(at..at.checked_add(n)?)?;
        self.bit = (at + n) * 8;
        Some(b)
    }

    fn left(&self) -> usize {
        self.d.len() - self.bit.div_ceil(8).min(self.d.len())
    }

    fn u8(&mut self) -> Option<u8> {
        Some(self.bytes(1)?[0])
    }

    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.bytes(2)?.try_into().ok()?))
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.bytes(4)?.try_into().ok()?))
    }

    fn f32(&mut self) -> Option<f64> {
        let v = f32::from_bits(self.u32()?);
        v.is_finite().then_some(f64::from(v))
    }

    /// Seven bits a byte, the lowest first.
    fn long(&mut self) -> Option<u64> {
        let mut v = 0u64;
        for k in 0..10 {
            let b = self.u8()?;
            v |= u64::from(b & 0x7F).checked_shl(7 * k).unwrap_or(0);
            if b & 0x80 == 0 {
                return Some(v);
            }
        }
        None
    }

    /// The sign in the lowest bit.
    fn signed(&mut self) -> Option<i64> {
        let v = self.long()?;
        let n = (v >> 1) as i64;
        Some(if v & 1 == 1 { -n } else { n })
    }

    /// How many things follow, each at least `bits` long.
    fn count(&mut self, bits: usize) -> Option<usize> {
        let n = usize::try_from(self.long()?).ok()?;
        (n <= self.left() * 8 / bits).then_some(n)
    }

    fn ubits(&mut self, n: u32) -> Option<u32> {
        let mut v = 0u32;
        for k in 0..n {
            let b = self.d.get(self.bit / 8)? >> (self.bit % 8) & 1;
            v |= u32::from(b) << k;
            self.bit += 1;
        }
        Some(v)
    }

    fn ibits(&mut self, n: u32) -> Option<i32> {
        let v = self.ubits(n)?;
        Some(((v << (32 - n)) as i32) >> (32 - n))
    }

    fn flag(&mut self) -> Option<bool> {
        Some(self.ubits(1)? == 1)
    }

    /// How many bits each of the numbers that follow has.
    fn width(&mut self) -> Option<u32> {
        Some(self.ubits(5)? + 1)
    }

    fn align(&mut self) {
        self.bit = self.bit.div_ceil(8) * 8;
    }

    fn text(&mut self) -> Option<String> {
        let at = self.bit.div_ceil(8);
        let rest = self.d.get(at..)?;
        let n = rest.iter().position(|b| *b == 0)?;
        self.bit = (at + n + 1) * 8;
        Some(String::from_utf8_lossy(&rest[..n]).into_owned())
    }

    fn blob(&mut self) -> Option<&'a [u8]> {
        let n = self.count(8)?;
        self.bytes(n)
    }

    fn colour(&mut self) -> Option<Vec<f64>> {
        Some(
            self.bytes(3)?
                .iter()
                .map(|c| f64::from(*c) / 255.0)
                .collect(),
        )
    }

    /// The next tag: its number and what is in it; nothing at the end.
    fn tag(&mut self) -> Option<(u16, Bits<'a>)> {
        let w = self.u16()?;
        if w == 0 {
            return None;
        }
        let n = match w & 63 {
            63 => self.u32()? as usize,
            n => n.into(),
        };
        let n = n.min(self.left());
        Some((w >> 6, Bits::new(self.bytes(n)?)))
    }
}

/// What a property's values are.
#[derive(Clone, Copy, PartialEq)]
enum Of {
    Float,
    /// A byte (opacities, kinds).
    Small,
    Flag,
    Point,
    Space,
    Colour,
}

impl Of {
    fn one(self, r: &mut Bits) -> Option<Vec<f64>> {
        Some(match self {
            Of::Float => vec![r.f32()?],
            Of::Small => vec![r.u8()?.into()],
            Of::Flag => vec![f64::from(u8::from(r.u8()? != 0))],
            Of::Point => vec![r.f32()?, r.f32()?],
            Of::Space => vec![r.f32()?, r.f32()?, r.f32()?],
            Of::Colour => r.colour()?,
        })
    }

    /// Several in a row, packed.
    fn list(self, r: &mut Bits, n: usize, spatial: bool) -> Option<Vec<Vec<f64>>> {
        match self {
            Of::Small => {
                let w = r.width()?;
                (0..n).map(|_| Some(vec![r.ubits(w)?.into()])).collect()
            }
            Of::Flag => (0..n)
                .map(|_| Some(vec![f64::from(u8::from(r.flag()?))]))
                .collect(),
            Of::Point | Of::Space if spatial => {
                let w = r.width()?;
                (0..n)
                    .map(|_| {
                        (0..self.size())
                            .map(|_| Some(r.ibits(w)? as f64 * PLACE))
                            .collect()
                    })
                    .collect()
            }
            _ => (0..n).map(|_| self.one(r)).collect(),
        }
    }

    fn size(self) -> usize {
        match self {
            Of::Point => 2,
            Of::Space | Of::Colour => 3,
            _ => 1,
        }
    }
}

/// One stretch between two keys.
struct Stretch<T> {
    start: f64,
    end: f64,
    from: T,
    to: T,
    hold: bool,
    ease: Vec<[f64; 4]>,
    /// Which way it leaves and comes in.
    out: Option<Vec<f64>>,
    into: Option<Vec<f64>>,
}

enum Found<T> {
    One(T),
    Keys(Vec<Stretch<T>>),
}

/// The attributes of a tag. Kinds: `b` a bit, `v` a value, `f` one that is always there, `s`
/// a property, `d` one that jumps, `m` one whose parts ease apart, `p` a place, `c` what has
/// its own form.
struct Block<'a, 'b> {
    r: &'b mut Bits<'a>,
    /// Kind, whether it is there, moves, and has ways.
    flags: Vec<(u8, bool, bool, bool)>,
    next: usize,
}

impl<'a, 'b> Block<'a, 'b> {
    fn open(r: &'b mut Bits<'a>, kinds: &str) -> Option<Block<'a, 'b>> {
        let mut flags = Vec::with_capacity(kinds.len());
        for k in kinds.bytes() {
            let there = k == b'f' || r.flag()?;
            let moves = there && matches!(k, b's' | b'd' | b'm' | b'p') && r.flag()?;
            let ways = moves && k == b'p' && r.flag()?;
            flags.push((k, there, moves, ways));
        }
        r.align();
        Some(Block { r, flags, next: 0 })
    }

    fn take(&mut self) -> Option<(u8, bool, bool, bool)> {
        self.next += 1;
        self.flags.get(self.next - 1).copied()
    }

    fn bit(&mut self) -> Option<bool> {
        Some(self.take()?.1)
    }

    fn value<T>(&mut self, default: T, read: impl FnOnce(&mut Bits<'a>) -> Option<T>) -> Option<T> {
        if self.take()?.1 {
            read(self.r)
        } else {
            Some(default)
        }
    }

    fn small(&mut self, default: u8) -> Option<u8> {
        self.value(default, Bits::u8)
    }

    fn float(&mut self, default: f64) -> Option<f64> {
        self.value(default, Bits::f32)
    }

    fn found<T: Clone>(
        &mut self,
        default: T,
        size: usize,
        one: impl Fn(&mut Bits<'a>) -> Option<T>,
        list: impl Fn(&mut Bits<'a>, usize) -> Option<Vec<T>>,
    ) -> Option<Found<T>> {
        let (kind, there, moves, ways) = self.take()?;
        let r = &mut *self.r;
        if !there {
            return Some(Found::One(default));
        }
        if !moves {
            return Some(Found::One(one(r)?));
        }
        let n = r.count(8)?;
        let how: Vec<u32> = if kind == b'd' {
            vec![3; n]
        } else {
            (0..n).map(|_| r.ubits(2)).collect::<Option<_>>()?
        };
        let times: Vec<f64> = (0..=n)
            .map(|_| Some(r.long()? as f64))
            .collect::<Option<_>>()?;
        let values = list(r, n + 1)?;
        let mut ease = vec![Vec::new(); n];
        if how.contains(&2) {
            let w = r.width()?;
            let parts = if kind == b'm' { size } else { 1 };
            for (e, _) in ease.iter_mut().zip(&how).filter(|(_, h)| **h == 2) {
                for _ in 0..parts {
                    let mut c = [0.0; 4];
                    for c in &mut c {
                        *c = f64::from(r.ibits(w)?) * EASE;
                    }
                    e.push(c);
                }
            }
        }
        let mut way = vec![(None, None); n];
        if ways {
            let there: Vec<(bool, bool)> = (0..n)
                .map(|_| Some((r.flag()?, r.flag()?)))
                .collect::<Option<_>>()?;
            let w = r.width()?;
            let mut read = |yes: bool| -> Option<Option<Vec<f64>>> {
                if !yes {
                    return Some(None);
                }
                let v: Option<Vec<f64>> = (0..size)
                    .map(|_| Some(f64::from(r.ibits(w)?) * PLACE))
                    .collect();
                Some(Some(v?))
            };
            for (w, (into, out)) in way.iter_mut().zip(there) {
                let i = read(into)?;
                *w = (i, read(out)?);
            }
        }
        Some(Found::Keys(
            ease.into_iter()
                .zip(way)
                .enumerate()
                .map(|(i, (ease, (into, out)))| Stretch {
                    start: times[i],
                    end: times[i + 1],
                    from: values[i].clone(),
                    to: values[i + 1].clone(),
                    hold: how[i] == 3,
                    ease,
                    out,
                    into,
                })
                .collect(),
        ))
    }

    /// A property of numbers, `k` times what the file says.
    fn prop(&mut self, of: Of, default: &[f64], k: f64) -> Option<Prop> {
        let spatial = self.flags.get(self.next)?.0 == b'p';
        let found = self.found(
            default.to_vec(),
            of.size(),
            |r| of.one(r),
            |r, n| of.list(r, n, spatial),
        )?;
        let by = |v: Vec<f64>| v.into_iter().map(|v| v * k).collect::<Vec<f64>>();
        Some(match found {
            Found::One(v) => Prop::Fixed(by(v)),
            Found::Keys(all) => {
                let last = all.last().map(|s| (s.end, by(s.to.clone())));
                let zero = || vec![0.0; of.size()];
                let mut keys: Vec<Key> = all
                    .into_iter()
                    .map(|s| {
                        let ways = s.out.is_some() || s.into.is_some();
                        Key {
                            t: s.start,
                            s: by(s.from),
                            e: Some(by(s.to)),
                            ease: s.ease,
                            hold: s.hold,
                            to: ways.then(|| by(s.out.unwrap_or_else(zero))),
                            ti: ways.then(|| by(s.into.unwrap_or_else(zero))),
                        }
                    })
                    .collect();
                let Some((t, s)) = last else {
                    return Some(Prop::Fixed(by(default.to_vec())));
                };
                keys.push(Key {
                    t,
                    s,
                    e: None,
                    ease: Vec::new(),
                    hold: false,
                    to: None,
                    ti: None,
                });
                Prop::Keys(keys)
            }
        })
    }

    fn float_prop(&mut self, default: f64, k: f64) -> Option<Prop> {
        self.prop(Of::Float, &[default], k)
    }

    /// 0–255 made `full`.
    fn opacity(&mut self, default: f64, full: f64) -> Option<Prop> {
        self.prop(Of::Small, &[default], full / 255.0)
    }

    fn point(&mut self, x: f64, y: f64, k: f64) -> Option<Prop> {
        self.prop(Of::Point, &[x, y], k)
    }

    /// A path; those of more than one part come apart if they stand still.
    fn paths(&mut self) -> Option<Vec<PathProp>> {
        let found = self.found(Vec::new(), 1, path, |r, n| {
            (0..n).map(|_| path(r)).collect()
        })?;
        Some(match found {
            Found::One(all) => all.into_iter().map(PathProp::Fixed).collect(),
            Found::Keys(all) => {
                let first = |v: &[Bez]| v.first().cloned().unwrap_or_default();
                let mut keys: Vec<PathKey> = all
                    .iter()
                    .map(|s| PathKey {
                        t: s.start,
                        s: first(&s.from),
                        e: Some(first(&s.to)),
                        ease: s.ease.first().copied().unwrap_or([0.0, 0.0, 1.0, 1.0]),
                        hold: s.hold,
                    })
                    .collect();
                if let Some(l) = all.last() {
                    keys.push(PathKey {
                        t: l.end,
                        s: first(&l.to),
                        e: None,
                        ease: [0.0, 0.0, 1.0, 1.0],
                        hold: false,
                    });
                }
                vec![PathProp::Keys(keys)]
            }
        })
    }

    /// The colours of a gradient, as [`Gradient::stops`], and how many colours there are.
    fn colours(&mut self) -> Option<(usize, Prop)> {
        let one = (Vec::new(), Vec::new());
        let found = self.found(one, 1, stops, |r, n| (0..n).map(|_| stops(r)).collect())?;
        let (mut most, mut clear) = (0, 0);
        let mut longest = |s: &Stops| {
            most = most.max(s.1.len());
            clear = clear.max(s.0.len());
        };
        match &found {
            Found::One(s) => longest(s),
            Found::Keys(k) => k.iter().for_each(|k| {
                longest(&k.from);
                longest(&k.to);
            }),
        }
        // Every key has as many; what is missing repeats the last.
        let flat = |s: &Stops| {
            let mut out = Vec::with_capacity(4 * most + 2 * clear);
            for i in 0..most {
                let (at, c) = s.1.get(i).or(s.1.last()).cloned().unwrap_or_default();
                out.push(at);
                out.extend(c);
            }
            for i in 0..clear {
                let (at, a) = s.0.get(i).or(s.0.last()).copied().unwrap_or((1.0, 1.0));
                out.extend([at, a]);
            }
            out
        };
        let prop = match found {
            Found::One(s) => Prop::Fixed(flat(&s)),
            Found::Keys(all) => {
                let key = |t: f64, s: &Stops, e: Option<&Stops>, k: &Stretch<Stops>| Key {
                    t,
                    s: flat(s),
                    e: e.map(flat),
                    ease: k.ease.clone(),
                    hold: k.hold,
                    to: None,
                    ti: None,
                };
                let mut keys: Vec<Key> = all
                    .iter()
                    .map(|k| key(k.start, &k.from, Some(&k.to), k))
                    .collect();
                if let Some(k) = all.last() {
                    keys.push(key(k.end, &k.to, None, k));
                }
                Prop::Keys(keys)
            }
        };
        Some((most, prop))
    }
}

/// Opacities and colours with their places.
type Stops = (Vec<(f64, f64)>, Vec<(f64, [f64; 3])>);

fn stops(r: &mut Bits) -> Option<Stops> {
    let clear = r.count(40)?;
    let n = r.count(56)?;
    let place = |r: &mut Bits| Some(f64::from(r.u16()?) * STOP);
    let mut opacities = Vec::new();
    for _ in 0..clear {
        let (at, middle) = (place(r)?, place(r)?);
        opacities.push((at, middle, [f64::from(r.u8()?) / 255.0; 3]));
    }
    let mut colours = Vec::new();
    for _ in 0..n {
        let (at, middle) = (place(r)?, place(r)?);
        let c = r.colour()?;
        colours.push((at, middle, [c[0], c[1], c[2]]));
    }
    // Where the middle between two is not half way it is a stop too.
    let full = |v: &mut Vec<(f64, f64, [f64; 3])>| {
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut out = Vec::new();
        for (i, a) in v.iter().enumerate() {
            out.push((a.0, a.2));
            if let Some(b) = v.get(i + 1)
                && (a.1 - 0.5).abs() > 1e-3
            {
                let c = [0, 1, 2].map(|k| f64::midpoint(a.2[k], b.2[k]));
                out.push((a.0 + (b.0 - a.0) * a.1, c));
            }
        }
        out
    };
    let clear = full(&mut opacities).into_iter().map(|(at, a)| (at, a[0]));
    Some((clear.collect(), full(&mut colours)))
}

/// A path: what its steps are, then their numbers.
fn path(r: &mut Bits) -> Option<Vec<Bez>> {
    let n = r.count(3)?;
    let steps: Vec<u32> = (0..n).map(|_| r.ubits(3)).collect::<Option<_>>()?;
    let mut out: Vec<Bez> = Vec::new();
    if steps.is_empty() {
        return Some(out);
    }
    let w = r.width()?;
    let mut at = [0.0f64; 2];
    let mut num = || Some(f64::from(r.ibits(w)?) * PLACE);
    let none = [0.0; 2];
    for s in steps {
        if s == 0 {
            if let Some(b) = out.last_mut() {
                b.closed = true;
            }
            continue;
        }
        let end = match s {
            1 | 2 => [num()?, num()?],
            3 => [num()?, at[1]],
            4 => [at[0], num()?],
            _ => {
                let one = if s == 5 { at } else { [num()?, num()?] };
                let two = if s == 6 { None } else { Some([num()?, num()?]) };
                let end = [num()?, num()?];
                let two = two.unwrap_or(end);
                let b = match out.last_mut() {
                    Some(b) if !b.closed => b,
                    _ => {
                        let mut b = Bez::default();
                        b.push(at, none, none);
                        out.push(b);
                        out.last_mut()?
                    }
                };
                if let Some(o) = b.o.last_mut() {
                    *o = [one[0] - at[0], one[1] - at[1]];
                }
                b.push(end, [two[0] - end[0], two[1] - end[1]], none);
                at = end;
                continue;
            }
        };
        if s == 1 || out.last().is_none_or(|b| b.closed) {
            let mut b = Bez::default();
            if s != 1 {
                b.push(at, none, none);
            }
            out.push(b);
        }
        out.last_mut()?.push(end, none, none);
        at = end;
    }
    for b in &mut out {
        // The way back to the start is the closing itself.
        let n = b.v.len();
        if b.closed && n > 2 && b.v[0] == b.v[n - 1] {
            b.i[0] = b.i[n - 1];
            b.v.pop();
            b.i.pop();
            b.o.pop();
        }
    }
    out.retain(|b| b.v.len() > 1);
    Some(out)
}

/// A composition.
#[derive(Default)]
struct Comp {
    id: u64,
    size: (f64, f64),
    rate: f64,
    duration: f64,
    layers: Vec<Layer>,
    film: Option<Film>,
}

/// A file being read.
struct File<'x> {
    images: Option<&'x ImageDecoder>,
    fonts: RefCell<Fonts>,
    names: Vec<(String, String)>,
    pictures: HashMap<String, Picture>,
    comps: Vec<Comp>,
    notes: RefCell<Vec<String>>,
}

impl File<'_> {
    fn note(&self, what: &str) {
        let mut n = self.notes.borrow_mut();
        if !n.iter().any(|x| x == what) {
            n.push(what.to_owned());
        }
    }

    /// A picture: `more` 1 with its scale, 2 with its size and place too.
    fn picture(&mut self, r: &mut Bits, more: u8) -> Option<()> {
        let id = r.long()?;
        let data = r.blob()?;
        let mut scale = 1.0;
        let mut at = (0.0, 0.0);
        if more == 1 && !data.is_empty() || more == 2 {
            scale = r.f32().filter(|s| *s > 0.0).unwrap_or(1.0);
        }
        if more == 2 {
            let _size = (r.signed()?, r.signed()?);
            at = (r.signed()? as f64, r.signed()? as f64);
        }
        match self.images.and_then(|f| f(data)) {
            Some((w, h, px)) => {
                self.pictures.insert(
                    id.to_string(),
                    Picture {
                        size: Some((f64::from(w) / scale, f64::from(h) / scale)),
                        image: Arc::new(Image::from_rgba(w, h, px)?),
                        at: (-at.0, -at.1),
                    },
                );
            }
            None if data.is_empty() => {}
            None => self.note("pictures"),
        }
        Some(())
    }

    fn tags(&mut self, r: &mut Bits) {
        while let Some((code, mut r)) = r.tag() {
            let r = &mut r;
            // A damaged tag costs only itself.
            let _ = match code {
                1 => r.count(16).map(|n| {
                    self.names = (0..n).map_while(|_| Some((r.text()?, r.text()?))).collect();
                }),
                4 => r.count(8).map(|n| {
                    for _ in 0..n {
                        if self.picture(r, 0).is_none() {
                            break;
                        }
                    }
                }),
                47 => self.picture(r, 0),
                48 => self.picture(r, 1),
                49 => self.picture(r, 2),
                2 | 45 | 50 => self.composition(code, r),
                _ => Some(()),
            };
        }
    }

    fn composition(&mut self, kind: u16, r: &mut Bits) -> Option<()> {
        let mut c = Comp {
            id: r.long()?,
            ..Comp::default()
        };
        let clear = kind == 50 && r.u8()? != 0;
        let mut films: Vec<Film> = Vec::new();
        while let Some((code, mut r)) = r.tag() {
            let r = &mut r;
            match code {
                3 => {
                    c.size = (r.signed()? as f64, r.signed()? as f64);
                    c.duration = r.long()? as f64;
                    c.rate = r.f32()?;
                }
                5 => c.layers.extend(self.layer(r)),
                46 => films.extend(self.patches(r)),
                51 => films.extend(video(r, clear)),
                55 => self.note("sounds"),
                _ => {}
            }
        }
        c.film = films.into_iter().max_by_key(|f| f.size.0);
        if kind != 2 && c.film.is_none() {
            self.note("video");
        }
        // Each layer that has one takes the layer above it as its matte.
        for i in 0..c.layers.len() {
            if c.layers[i].matte > 0 {
                c.layers[i].matte_by = i.checked_sub(1).and_then(|k| c.layers[k].index);
            }
        }
        self.comps.push(c);
        Some(())
    }

    /// Frames kept as pictures of what changed.
    fn patches(&self, r: &mut Bits) -> Option<Film> {
        let (w, h) = (r.signed()?, r.signed()?);
        let rate = r.f32()?;
        let n = r.count(8)?;
        let keys: Vec<bool> = (0..n).map(|_| r.flag()).collect::<Option<_>>()?;
        let mut shots = Vec::with_capacity(n);
        for key in keys {
            let k = r.count(24)?;
            let patches = (0..k)
                .map(|_| {
                    Some(Patch {
                        x: r.signed()?,
                        y: r.signed()?,
                        data: r.blob()?.to_vec(),
                    })
                })
                .collect::<Option<_>>()?;
            shots.push(Shot { key, patches });
        }
        Film::pictures((w, h), rate, shots, self.images?.clone())
    }

    fn layer(&self, r: &mut Bits) -> Option<Layer> {
        let kind = r.u8()?;
        let id = r.long()?;
        let mut l = Layer {
            index: Some(id as i64),
            parent: None,
            content: Content::Null,
            transform: Transform::still(),
            in_point: 0.0,
            out_point: 0.0,
            start: 0.0,
            stretch: 1.0,
            hidden: false,
            masks: Vec::new(),
            matte: 0,
            matte_by: None,
            is_matte: false,
            blend: None,
            effects: Vec::new(),
            styles: Vec::new(),
            orient: false,
            open: false,
        };
        let mut mask_ids = Vec::new();
        let mut items = Vec::new();
        let mut text = Text::default();
        while let Some((code, mut r)) = r.tag() {
            let r = &mut r;
            // As above: a damaged tag costs only itself.
            let _ = self.part(code, r, kind, &mut l, &mut mask_ids, &mut items, &mut text);
        }
        match kind {
            3 => l.content = Content::Text(Box::new(text)),
            4 => l.content = Content::Shapes(items),
            7 => self.note("cameras"),
            _ => {}
        }
        Some(l)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "the parts of a layer being put together"
    )]
    fn part(
        &self,
        code: u16,
        r: &mut Bits,
        kind: u8,
        l: &mut Layer,
        mask_ids: &mut Vec<u64>,
        items: &mut Vec<Item>,
        text: &mut Text,
    ) -> Option<()> {
        match code {
            6 | 52 | 62 => {
                let seen = kind != 7;
                let mut kinds = String::from("bb");
                if code == 62 && seen {
                    kinds.push('b');
                }
                kinds.push_str(if seen { "vvvvvsf" } else { "vvvsf" });
                let mut b = Block::open(r, &kinds)?;
                l.hidden = !b.bit()?;
                l.orient = b.bit()?;
                if code == 62 && seen {
                    b.bit()?;
                }
                l.parent = b.value(0, Bits::long)?.try_into().ok().filter(|p| *p != 0);
                b.value((), |r| {
                    r.signed()?;
                    r.long().map(|_| ())
                })?;
                let start = b.value(0, Bits::long)? as f64;
                if seen {
                    l.blend = blend(b.small(0)?.into());
                    l.matte = b.small(0)?;
                }
                b.float_prop(0.0, 1.0)?;
                let long = b.value(0, Bits::long)? as f64;
                l.in_point = start;
                l.out_point = start + long.max(1.0);
            }
            13 => l.transform = transform(r)?,
            90 => l.transform = in_space(r)?,
            14 | 84 => {
                let soft = code == 84;
                let mut b = Block::open(r, if soft { "fbvspss" } else { "fbvsss" })?;
                let id = b.value(0, Bits::long)?;
                let inverted = b.bit()?;
                let mode = b.small(1)?;
                let paths = b.paths()?;
                let feather = if soft {
                    b.point(0.0, 0.0, 1.0)?
                } else {
                    Prop::Fixed(vec![0.0, 0.0])
                };
                mask_ids.push(id);
                l.masks.push(Mask {
                    mode: match mode {
                        0 => 'n',
                        2 => 's',
                        3 => 'i',
                        4 => 'l',
                        5 => 'd',
                        6 => 'f',
                        _ => 'a',
                    },
                    inverted,
                    path: paths
                        .into_iter()
                        .next()
                        .unwrap_or(PathProp::Fixed(Bez::default())),
                    feather,
                    opacity: b.opacity(255.0, 100.0)?,
                    expansion: b.float_prop(0.0, 1.0)?,
                });
            }
            7 => {
                let c = r.bytes(3)?;
                l.content = Content::Solid {
                    colour: [c[0], c[1], c[2], 255],
                    w: r.signed()? as f64,
                    h: r.signed()? as f64,
                };
            }
            11 => l.content = Content::Image(r.long()?.to_string()),
            12 => {
                l.content = Content::Precomp {
                    id: r.long()?.to_string(),
                    w: 0.0,
                    h: 0.0,
                    remap: None,
                };
                l.start = r.long()? as f64;
            }
            15..=27 => items.extend(self.shape(code, r, 0)?),
            8 | 64 | 68 => {
                let mut b = Block::open(r, "d")?;
                let one = |r: &mut Bits| self.doc(r, code);
                let found = b.found(Doc::default(), 1, one, |r, n| {
                    (0..n).map(|_| one(r)).collect()
                })?;
                match found {
                    Found::One(d) => text.docs.push((f64::NEG_INFINITY, d)),
                    Found::Keys(k) => {
                        let last = k.last().map(|k| (k.end, k.to.clone()));
                        text.docs.extend(k.into_iter().map(|k| (k.start, k.from)));
                        text.docs.extend(last);
                    }
                }
            }
            69 => {
                let mut b = Block::open(r, "vdddss")?;
                let id = b.value(0, Bits::long)?;
                let back = b.prop(Of::Flag, &[0.0], 1.0)?;
                let upright = b.prop(Of::Flag, &[1.0], 1.0)?;
                b.prop(Of::Flag, &[0.0], 1.0)?;
                let (first, last) = (b.float_prop(0.0, 1.0)?, b.float_prop(0.0, 1.0)?);
                text.along = mask_ids.iter().position(|m| *m == id).map(|mask| Along {
                    mask,
                    first,
                    last,
                    back,
                    upright,
                });
            }
            10 => {
                let mut b = Block::open(r, "vm")?;
                text.group = b.small(0)? + 1;
                text.align = b.point(0.0, 0.0, 1.0)?;
            }
            70 => text.animators.push(self.animator(r)?),
            60 => {
                let mut b = Block::open(r, "sdd")?;
                l.effects.push(Effect::Blur {
                    amount: b.float_prop(0.0, BLUR)?,
                    way: match b.prop(Of::Small, &[0.0], 1.0)? {
                        Prop::Fixed(v) => {
                            Prop::Fixed(vec![v.first().map_or(1.0, |v| f64::from(*v as u8) + 1.0)])
                        }
                        p => p,
                    },
                });
            }
            29 | 65 => {
                let mut b = Block::open(r, if code == 65 { "dssssss" } else { "dssssd" })?;
                b.prop(Of::Small, &[0.0], 1.0)?;
                let colour = b.prop(Of::Colour, &[0.0; 3], 1.0)?;
                let opacity = b.opacity(191.0, 100.0)?;
                let angle = b.float_prop(120.0, 1.0)?;
                let distance = b.float_prop(5.0, 1.0)?;
                let softness = b.float_prop(5.0, 1.0)?;
                l.styles
                    .push(shadow(colour, opacity, angle, distance, softness));
            }
            93 => {
                let mut b = Block::open(r, "dssssssdssss")?;
                b.prop(Of::Small, &[0.0], 1.0)?;
                let opacity = b.opacity(191.0, 100.0)?;
                b.float_prop(0.0, 1.0)?;
                let many = b.prop(Of::Small, &[0.0], 1.0)?;
                let colour = b.prop(Of::Colour, &[1.0, 1.0, 190.0 / 255.0], 1.0)?;
                b.colours()?;
                b.float_prop(1.0, 1.0)?;
                b.prop(Of::Small, &[0.0], 1.0)?;
                b.float_prop(0.0, 1.0)?;
                let softness = b.float_prop(5.0, 1.0)?;
                if many.num(0.0) != 0.0 {
                    self.note("layer styles");
                }
                let none = || Prop::Fixed(vec![0.0]);
                l.styles
                    .push(shadow(colour, opacity, none(), none(), softness));
            }
            85 | 92 => self.note("layer styles"),
            56..=59 | 61 | 66 | 81 | 82 | 86 | 87 => self.note("effects"),
            91 => self.note("cameras"),
            _ => {}
        }
        Some(())
    }

    /// One item of a shape layer.
    fn shape(&self, code: u16, r: &mut Bits, depth: usize) -> Option<Vec<Item>> {
        let mut above = false;
        let mut paint = |blend: u8, order: u8| {
            above = order == 1;
            if blend != 0 {
                self.note("blend modes of shapes");
            }
        };
        let one = match code {
            15 => {
                let mut b = Block::open(r, "vppmssssc")?;
                if b.small(0)? != 0 {
                    self.note("blend modes of shapes");
                }
                let anchor = b.point(0.0, 0.0, 1.0)?;
                let position = b.point(0.0, 0.0, 1.0)?;
                let scale = b.point(1.0, 1.0, 100.0)?;
                let (skew, skew_axis) = (b.float_prop(0.0, 1.0)?, b.float_prop(0.0, 1.0)?);
                let rotation = b.float_prop(0.0, 1.0)?;
                let opacity = b.opacity(255.0, 100.0)?;
                let mut items = Vec::new();
                if b.bit()? && depth < MAX_DEPTH {
                    while let Some((code, mut r)) = b.r.tag() {
                        items.extend(self.shape(code, &mut r, depth + 1).into_iter().flatten());
                    }
                }
                Item::Group {
                    items,
                    transform: Some(Box::new(Transform {
                        anchor,
                        position,
                        split: None,
                        scale,
                        rotation,
                        opacity,
                        skew,
                        skew_axis,
                        space: None,
                    })),
                }
            }
            16 => {
                let mut b = Block::open(r, "bmps")?;
                Item::Rect {
                    back: b.bit()?,
                    size: b.point(100.0, 100.0, 1.0)?,
                    position: b.point(0.0, 0.0, 1.0)?,
                    round: b.float_prop(0.0, 1.0)?,
                }
            }
            17 => {
                let mut b = Block::open(r, "bmp")?;
                Item::Ellipse {
                    back: b.bit()?,
                    size: b.point(100.0, 100.0, 1.0)?,
                    position: b.point(0.0, 0.0, 1.0)?,
                }
            }
            18 => {
                let mut b = Block::open(r, "bvspsssss")?;
                Item::Star(Box::new(Star {
                    back: b.bit()?,
                    star: b.small(0)? == 0,
                    points: b.float_prop(5.0, 1.0)?,
                    position: b.point(0.0, 0.0, 1.0)?,
                    rotation: b.float_prop(0.0, 1.0)?,
                    inner: b.float_prop(50.0, 1.0)?,
                    outer: b.float_prop(100.0, 1.0)?,
                    inner_round: b.float_prop(0.0, 100.0)?,
                    outer_round: b.float_prop(0.0, 100.0)?,
                }))
            }
            19 => {
                let all = Block::open(r, "s")?.paths()?;
                return Some(all.into_iter().map(|p| Item::Path(p, false)).collect());
            }
            20 => {
                let mut b = Block::open(r, "vvvss")?;
                paint(b.small(0)?, b.small(0)?);
                Item::Fill {
                    even_odd: b.small(0)? == 1,
                    colour: b.prop(Of::Colour, &[1.0, 0.0, 0.0], 1.0)?,
                    opacity: b.opacity(255.0, 100.0)?,
                }
            }
            21 => {
                let mut b = Block::open(r, "vvvvssssc")?;
                paint(b.small(0)?, b.small(0)?);
                let (cap, join) = (b.small(0)? + 1, b.small(0)? + 1);
                let miter = b.float_prop(4.0, 1.0)?;
                let colour = b.prop(Of::Colour, &[1.0; 3], 1.0)?;
                let opacity = b.opacity(255.0, 100.0)?;
                Item::Stroke {
                    paint: Box::new(Ink::Colour(colour)),
                    opacity,
                    line: Box::new(Style {
                        width: b.float_prop(2.0, 1.0)?,
                        cap,
                        join,
                        miter: miter.num(0.0).max(1.0),
                        dashes: dashes(&mut b)?,
                    }),
                }
            }
            22 => {
                let mut b = Block::open(r, "vvvvppss")?;
                paint(b.small(0)?, b.small(0)?);
                let even_odd = b.small(0)? == 1;
                Item::GradientFill {
                    g: Box::new(self.gradient(&mut b)?),
                    opacity: b.opacity(255.0, 100.0)?,
                    even_odd,
                }
            }
            23 => {
                let mut b = Block::open(r, "vvvppsssvvsc")?;
                paint(b.small(0)?, b.small(0)?);
                let g = self.gradient(&mut b)?;
                let opacity = b.opacity(255.0, 100.0)?;
                let width = b.float_prop(2.0, 1.0)?;
                let (cap, join) = (b.small(0)? + 1, b.small(0)? + 1);
                let miter = b.float_prop(4.0, 1.0)?.num(0.0).max(1.0);
                Item::Stroke {
                    paint: Box::new(Ink::Gradient(g)),
                    opacity,
                    line: Box::new(Style {
                        width,
                        cap,
                        join,
                        miter,
                        dashes: dashes(&mut b)?,
                    }),
                }
            }
            24 => Item::Merge(match r.u8()? {
                0 => None,
                2 => Some(How::Subtract),
                3 => Some(How::Intersect),
                4 => Some(How::Exclude),
                _ => Some(How::Add),
            }),
            25 => {
                let mut b = Block::open(r, "sssv")?;
                Item::Trim {
                    start: b.float_prop(0.0, 100.0)?,
                    end: b.float_prop(1.0, 100.0)?,
                    offset: b.float_prop(0.0, 1.0)?,
                    together: b.small(0)? == 1,
                }
            }
            26 => {
                let mut b = Block::open(r, "vssppmsss")?;
                let above = b.small(0)? == 1;
                let copies = b.float_prop(3.0, 1.0)?;
                let offset = b.float_prop(0.0, 1.0)?;
                let transform = Transform {
                    anchor: b.point(0.0, 0.0, 1.0)?,
                    position: b.point(100.0, 100.0, 1.0)?,
                    scale: b.point(1.0, 1.0, 100.0)?,
                    rotation: b.float_prop(0.0, 1.0)?,
                    ..Transform::still()
                };
                Item::Repeat {
                    copies,
                    offset,
                    transform: Box::new(transform),
                    start: b.opacity(255.0, 100.0)?,
                    end: b.opacity(255.0, 100.0)?,
                    above,
                }
            }
            27 => Item::Round(Block::open(r, "s")?.float_prop(10.0, 1.0)?),
            _ => return Some(Vec::new()),
        };
        Some(if above {
            vec![one, Item::Above]
        } else {
            vec![one]
        })
    }

    /// Kind, ends and colours of a gradient.
    fn gradient(&self, b: &mut Block) -> Option<Gradient> {
        let kind = b.small(0)?;
        if kind > 1 {
            self.note("some gradients");
        }
        let start = b.point(0.0, 0.0, 1.0)?;
        let end = b.point(100.0, 0.0, 1.0)?;
        let (count, stops) = b.colours()?;
        Some(Gradient {
            radial: kind != 0,
            start,
            end,
            count,
            stops,
            highlight: None,
        })
    }

    /// What a text is; `code` the tag it stands in.
    fn doc(&self, r: &mut Bits, code: u16) -> Option<Doc> {
        r.align();
        let mut kinds = "bbbbbb".to_owned() + &"v".repeat(12);
        kinds.push_str(match code {
            8 => "",
            64 => "vv",
            _ => "vvv",
        });
        kinds.push('c');
        let mut b = Block::open(r, &kinds)?;
        let (fill, line, boxed) = (b.bit()?, b.bit()?, b.bit()?);
        let (bold, italic, line_over) = (b.bit()?, b.bit()?, b.bit()?);
        let rise = b.float(0.0)?;
        let first = b.float(0.0)?;
        let pair = |r: &mut Bits| Some((r.f32()?, r.f32()?));
        let at = b.value((0.0, 0.0), pair)?;
        let size = b.value((0.0, 0.0), pair)?;
        let colour = |r: &mut Bits| Some(crate::colour01(&r.colour()?));
        let black = [0, 0, 0, 255];
        let fill_colour = b.value(black, colour)?;
        let height = b.float(24.0)?;
        let line_colour = b.value(black, colour)?;
        let line_width = b.float(1.0)?;
        let text = b.value(String::new(), Bits::text)?;
        let side = b.small(0)?;
        let leading = b.float(0.0)?;
        let tracking = b.float(0.0)?;
        if code != 8 {
            b.value([255; 4], colour)?;
            // What is not said is what the tag began with: opaque.
            if b.small(0)? != 0 {
                self.note("text backgrounds");
            }
        }
        if code == 68 && b.small(2)? == 2 {
            self.note("vertical text");
        }
        let font = b.value(None, |r| Some(Some(r.long()? as usize)))?;
        let (family, style) = font
            .and_then(|f| self.names.get(f).cloned())
            .unwrap_or_default();
        let name = format!("{family}\n{style}\n{bold}\n{italic}");
        let low = style.to_ascii_lowercase();
        self.fonts.borrow_mut().list.insert(
            name.clone(),
            Font {
                family,
                bold: bold || ["bold", "black", "heavy"].iter().any(|w| low.contains(w)),
                italic: italic || low.contains("italic") || low.contains("oblique"),
                style,
                ascent: 75.0,
            },
        );
        Some(Doc {
            text,
            font: name,
            size: height,
            fill: fill.then_some(fill_colour),
            line: line.then_some(line_colour),
            line_width,
            line_over,
            side: match side {
                1 => 2,
                2 => 1,
                s => s,
            },
            tracking,
            leading: if leading == 0.0 {
                height * 1.2
            } else {
                leading
            },
            rise,
            caps: 0,
            frame: boxed.then_some((Point::new(at.0, at.1), size.0)),
            first: boxed.then_some(first),
        })
    }

    fn animator(&self, r: &mut Bits) -> Option<Animator> {
        let mut a = Animator::default();
        while let Some((code, mut r)) = r.tag() {
            let r = &mut r;
            match code {
                71 => {
                    let mut b = Block::open(r, "sssvvdsvsssbs")?;
                    let (start, end) = (b.float_prop(0.0, 100.0)?, b.float_prop(1.0, 100.0)?);
                    let offset = b.float_prop(0.0, 100.0)?;
                    b.small(0)?;
                    let by = b.small(0)? + 1;
                    let mode = b.prop(Of::Small, &[1.0], 1.0)?.num(0.0) as u8;
                    let amount = b.float_prop(1.0, 100.0)?;
                    let shape = b.small(0)? + 1;
                    let smooth = b.float_prop(1.0, 100.0)?;
                    let (ease_high, ease_low) =
                        (b.float_prop(0.0, 100.0)?, b.float_prop(0.0, 100.0)?);
                    if b.bit()? {
                        self.note("random text ranges");
                    }
                    a.ranges.push(Range {
                        start,
                        end,
                        offset,
                        amount,
                        ease_low,
                        ease_high,
                        smooth,
                        by,
                        shape,
                        count: false,
                        mode,
                    });
                }
                80 => self.note("random text ranges"),
                73 => a.tracking = Some(Block::open(r, "s")?.float_prop(0.0, 1.0)?),
                74 | 75 => {
                    let c = Block::open(r, "s")?.prop(Of::Colour, &[1.0, 0.0, 0.0], 1.0)?;
                    if code == 74 {
                        a.fill = Some(c);
                    } else {
                        a.line = Some(c);
                    }
                }
                76 => a.position = Some(Block::open(r, "p")?.point(0.0, 0.0, 1.0)?),
                77 => a.scale = Some(Block::open(r, "m")?.point(1.0, 1.0, 100.0)?),
                78 => a.rotation = Some(Block::open(r, "s")?.float_prop(0.0, 1.0)?),
                79 => a.opacity = Some(Block::open(r, "s")?.opacity(255.0, 100.0)?),
                _ => {}
            }
        }
        Some(a)
    }
}

/// A shadow behind a layer.
fn shadow(colour: Prop, opacity: Prop, angle: Prop, distance: Prop, softness: Prop) -> Effect {
    Effect::Shadow {
        colour,
        opacity,
        full: 100.0,
        angle,
        light: true,
        distance,
        softness,
        by: 0.5,
        alone: Prop::Fixed(vec![0.0]),
    }
}

/// Where a line's dashes begin and how long they are.
fn dashes(b: &mut Block) -> Option<Vec<(char, Prop)>> {
    if !b.bit()? {
        return Some(Vec::new());
    }
    b.r.align();
    let n = b.r.ubits(3)? as usize + 1;
    let mut b = Block::open(b.r, &"s".repeat(n + 1))?;
    let offset = b.float_prop(0.0, 1.0)?;
    let mut out: Vec<(char, Prop)> = (0..n)
        .map(|_| Some(('d', b.float_prop(10.0, 1.0)?)))
        .collect::<Option<_>>()?;
    out.push(('o', offset));
    Some(out)
}

fn transform(r: &mut Bits) -> Option<Transform> {
    let mut b = Block::open(r, "ppssmss")?;
    let anchor = b.point(0.0, 0.0, 1.0)?;
    let position = b.point(0.0, 0.0, 1.0)?;
    let apart = b.flags[2].1 || b.flags[3].1;
    let (x, y) = (b.float_prop(0.0, 1.0)?, b.float_prop(0.0, 1.0)?);
    let still = matches!(&position, Prop::Fixed(v) if v.iter().all(|v| *v == 0.0));
    Some(Transform {
        anchor,
        position,
        split: (apart && still).then_some((x, y)),
        scale: b.point(1.0, 1.0, 100.0)?,
        rotation: b.float_prop(0.0, 1.0)?,
        opacity: b.opacity(255.0, 100.0)?,
        ..Transform::still()
    })
}

fn in_space(r: &mut Bits) -> Option<Transform> {
    let mut b = Block::open(r, "ppssssmssss")?;
    let anchor = b.prop(Of::Space, &[0.0; 3], 1.0)?;
    let position = b.prop(Of::Space, &[0.0; 3], 1.0)?;
    let apart = b.flags[2].1 || b.flags[3].1;
    let (x, y) = (b.float_prop(0.0, 1.0)?, b.float_prop(0.0, 1.0)?);
    b.float_prop(0.0, 1.0)?;
    let or = b.prop(Of::Space, &[0.0; 3], 1.0)?;
    let scale = b.prop(Of::Space, &[1.0; 3], 100.0)?;
    let (rx, ry) = (b.float_prop(0.0, 1.0)?, b.float_prop(0.0, 1.0)?);
    let still = matches!(&position, Prop::Fixed(v) if v.iter().all(|v| *v == 0.0));
    Some(Transform {
        anchor,
        position,
        split: (apart && still).then_some((x, y)),
        scale,
        rotation: b.float_prop(0.0, 1.0)?,
        opacity: b.opacity(255.0, 100.0)?,
        space: Some([rx, ry, or]),
        ..Transform::still()
    })
}

/// Frames kept as H.264 video.
fn video(r: &mut Bits, clear: bool) -> Option<Film> {
    let (w, h) = (r.signed()?, r.signed()?);
    let rate = r.f32()?;
    let beside = if clear {
        Some((r.signed()?, r.signed()?))
    } else {
        None
    };
    let sets = vec![r.blob()?.to_vec(), r.blob()?.to_vec()];
    let n = r.count(16)?;
    let keys: Vec<bool> = (0..n).map(|_| r.flag()).collect::<Option<_>>()?;
    let frames = keys
        .into_iter()
        .map_while(|key| Some((key, r.long()? as u32, r.blob()?.to_vec())))
        .collect();
    Film::video((w, h), rate, beside, sets, frames)
}

/// Reads a PAG file. `images` decodes its pictures (WebP).
pub fn open_pag(d: &[u8], images: Option<&ImageDecoder>) -> Result<Animation, Error> {
    if !is_pag(d) {
        return Err(Error::Malformed("not a PAG file".into()));
    }
    if d[3] > 2 {
        return Err(Error::Unsupported("encrypted PAG file".into()));
    }
    if d[8] != b'U' {
        return Err(Error::Unsupported("PAG compression".into()));
    }
    let long = u32::from_le_bytes([d[4], d[5], d[6], d[7]]) as usize;
    let body = &d[9..];
    let mut f = File {
        images,
        fonts: RefCell::default(),
        names: Vec::new(),
        pictures: HashMap::new(),
        comps: Vec::new(),
        notes: RefCell::default(),
    };
    f.tags(&mut Bits::new(&body[..long.min(body.len())]));
    // The last one is the one shown.
    let main = f
        .comps
        .last()
        .filter(|c| c.size.0 > 0.0 && c.size.1 > 0.0 && c.rate > 0.0 && c.duration > 0.0)
        .ok_or_else(|| Error::Malformed("no composition".into()))?;
    let (size, rate, duration, id) = (main.size, main.rate, main.duration, main.id);
    if size.0 > 16384.0 || size.1 > 16384.0 {
        return Err(Error::Malformed("size".into()));
    }
    let known: HashMap<String, ((f64, f64), f64)> = f
        .comps
        .iter()
        .map(|c| (c.id.to_string(), (c.size, c.rate)))
        .collect();
    let mut comps = HashMap::new();
    let mut films = HashMap::new();
    for mut c in f.comps {
        for l in &mut c.layers {
            if let Content::Precomp { id, w, h, .. } = &mut l.content
                && let Some((size, rate)) = known.get(id)
            {
                (*w, *h) = *size;
                l.stretch = if *rate > 0.0 && c.rate > 0.0 {
                    c.rate / rate
                } else {
                    1.0
                };
            }
        }
        if let Some(mut film) = c.film {
            film.shown(c.size, c.rate);
            films.insert(c.id.to_string(), film);
        } else {
            comps.insert(c.id.to_string(), c.layers);
        }
    }
    let id = id.to_string();
    let layers = comps.remove(&id).unwrap_or_else(|| {
        vec![Layer {
            index: None,
            parent: None,
            content: Content::Precomp {
                id,
                w: size.0,
                h: size.1,
                remap: None,
            },
            transform: Transform::still(),
            in_point: 0.0,
            out_point: duration,
            start: 0.0,
            stretch: 1.0,
            hidden: false,
            masks: Vec::new(),
            matte: 0,
            matte_by: None,
            is_matte: false,
            blend: None,
            effects: Vec::new(),
            styles: Vec::new(),
            orient: false,
            open: false,
        }]
    });
    Ok(Animation {
        width: size.0,
        height: size.1,
        frame_rate: rate,
        in_point: 0.0,
        out_point: duration,
        name: String::new(),
        version: String::new(),
        layers,
        precomps: comps,
        images: f.pictures,
        films,
        fonts: f.fonts.into_inner(),
        not_drawn: f.notes.into_inner(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes what [`Bits`] reads.
    #[derive(Default, Clone)]
    struct W {
        d: Vec<u8>,
        bit: usize,
    }

    impl W {
        fn bytes(mut self, b: &[u8]) -> W {
            self.d.extend(b);
            self.bit = self.d.len() * 8;
            self
        }
        fn bits(mut self, v: u32, n: u32) -> W {
            for k in 0..n {
                if self.bit / 8 >= self.d.len() {
                    self.d.push(0);
                }
                self.d[self.bit / 8] |= ((v >> k & 1) as u8) << (self.bit % 8);
                self.bit += 1;
            }
            self
        }
        /// A row of bits as text.
        fn flags(self, f: &str) -> W {
            let mut w = f.bytes().fold(self, |w, b| w.bits(u32::from(b == b'1'), 1));
            w.bit = w.d.len() * 8;
            w
        }
        fn u8(self, v: u8) -> W {
            self.bytes(&[v])
        }
        fn f(self, v: f32) -> W {
            self.bytes(&v.to_le_bytes())
        }
        fn long(self, mut v: u64) -> W {
            let mut b = Vec::new();
            loop {
                let more = v > 0x7F;
                b.push((v & 0x7F) as u8 | if more { 0x80 } else { 0 });
                v >>= 7;
                if !more {
                    return self.bytes(&b);
                }
            }
        }
        fn signed(self, v: i64) -> W {
            self.long(v.unsigned_abs() << 1 | u64::from(v < 0))
        }
        fn tag(self, code: u16, w: W) -> W {
            let n = w.d.len();
            if n < 63 {
                self.bytes(&(code << 6 | n as u16).to_le_bytes())
            } else {
                self.bytes(&(code << 6 | 63).to_le_bytes())
                    .bytes(&(n as u32).to_le_bytes())
            }
            .bytes(&w.d)
        }
        fn end(self) -> W {
            self.bytes(&[0, 0])
        }
    }

    fn w() -> W {
        W::default()
    }

    fn file(body: W) -> Vec<u8> {
        let mut d = b"PAG\x01".to_vec();
        d.extend((body.d.len() as u32).to_le_bytes());
        d.push(b'U');
        d.extend(body.d);
        d
    }

    /// Size, frames and rate.
    fn about(size: i64, long: u64, rate: f32) -> W {
        w().signed(size)
            .signed(size)
            .long(long)
            .f(rate)
            .bytes(&[255; 3])
    }

    /// Shown all the time, all else as usual; `matte` its kind.
    fn plain(matte: u8, shown: bool) -> W {
        let there = if matte > 0 { "1" } else { "0" };
        let on = if shown { "1" } else { "0" };
        let x = w().flags(&format!("{on}00000{there}0"));
        let x = if matte > 0 { x.u8(matte) } else { x };
        x.long(10)
    }

    fn layer(kind: u8, id: u64, parts: W) -> W {
        let mut x = w().u8(kind).long(id);
        x = x.bytes(&parts.d);
        x.end()
    }

    fn seen(d: &[u8], t: f64, at: &[(usize, usize)]) -> Vec<[u8; 3]> {
        let decode: ImageDecoder = Arc::new(|d: &[u8]| {
            let (n, px) = d.split_first()?;
            Some(((*n).into(), (*n).into(), px.to_vec()))
        });
        let a = open_pag(d, Some(&decode)).unwrap();
        assert!(a.not_drawn.is_empty(), "{:?}", a.not_drawn);
        let req = specular_drawpage::RenderRequest {
            scale_x: 1.0,
            scale_y: 1.0,
            x: 0,
            y: 0,
            width: 100,
            height: 100,
        };
        let px = specular_drawpage::render(&crate::frame_page(&a, t), req, &|| false).unwrap();
        at.iter()
            .map(|(x, y)| {
                let i = (y * 100 + x) * 4;
                [px[i], px[i + 1], px[i + 2]]
            })
            .collect()
    }

    const RED: [u8; 3] = [255, 0, 0];
    const NONE: [u8; 3] = [255; 3];

    fn solid(c: [u8; 3], width: i64, height: i64) -> W {
        w().bytes(&c).signed(width).signed(height)
    }

    /// A square moves along with an easing; the one that hides it is above it.
    #[test]
    fn solids_move() {
        // The position: one stretch from frame 0 to 10, eased.
        let place = w().flags("0111000000").long(1).bits(2, 2).long(0).long(10);
        // Values in twentieths, packed: 0,0 and 80,0.
        let place = place.bits(12, 5);
        let place = [0u32, 0, 1600, 0].iter().fold(place, |p, v| p.bits(*v, 13));
        // Even easing, given as a curve.
        let place = place.bits(8, 5);
        let place = [100u32, 100, 100, 100]
            .iter()
            .fold(place, |p, v| p.bits(*v, 9));
        // No ways of its own.
        let place = place.bits(0, 2).bits(0, 5);
        let comp = w()
            .long(1)
            .tag(3, about(100, 10, 10.0))
            .tag(
                5,
                layer(
                    2,
                    7,
                    w().tag(6, plain(0, true))
                        .tag(13, place)
                        .tag(7, solid(RED, 20, 20)),
                ),
            )
            .end();
        let d = file(w().tag(2, comp).end());
        assert_eq!(seen(&d, 0.0, &[(10, 10), (50, 10)]), [RED, NONE]);
        assert_eq!(seen(&d, 5.0, &[(10, 10), (50, 10)]), [NONE, RED]);
        assert!(open_pag(&d[..8], None).is_err());
        let mut locked = d.clone();
        locked[3] = 3;
        assert!(matches!(
            open_pag(&locked, None),
            Err(Error::Unsupported(_))
        ));
        // However it is cut, it does no harm.
        for n in 11..d.len() {
            let _ = open_pag(&d[..n], None);
        }
    }

    /// A star shape filled and lined, seen through the layer above it.
    #[test]
    fn shapes_and_mattes() {
        let shape = |size: f32, at: f32, items: W| {
            w().tag(
                16,
                w().flags("01010")
                    .f(size)
                    .f(size)
                    .bytes(&at.to_le_bytes())
                    .f(50.0),
            )
            .bytes(&items.d)
        };
        let red = w().tag(20, w().flags("0001000").bytes(&RED));
        let comp = w()
            .long(1)
            .tag(3, about(100, 10, 10.0))
            // The matte: the left half, itself not shown.
            .tag(
                5,
                layer(4, 1, shape(100.0, 0.0, red.clone()).tag(6, plain(0, false))),
            )
            .tag(
                5,
                layer(4, 2, shape(60.0, 50.0, red).tag(6, plain(1, true))),
            )
            .end();
        let d = file(w().tag(2, comp).end());
        assert_eq!(
            seen(&d, 0.0, &[(30, 50), (70, 50), (10, 50)]),
            [RED, NONE, NONE]
        );
    }

    /// Frames that change a part of the one before, in a composition of another speed.
    #[test]
    fn kept_pictures() {
        let px = |n: u8, c: [u8; 3]| {
            let mut v = vec![n];
            for _ in 0..usize::from(n) * usize::from(n) {
                v.extend([c[0], c[1], c[2], 255]);
            }
            v
        };
        let blob = |x: W, d: &[u8]| x.long(d.len() as u64).bytes(d);
        let film = w().signed(10).signed(10).f(5.0).long(2).flags("10");
        let film = blob(film.long(1).signed(0).signed(0), &px(10, RED));
        let film = blob(film.long(1).signed(5).signed(0), &px(5, [0, 0, 255]));
        let film = w().long(4).tag(3, about(100, 10, 10.0)).tag(46, film).end();
        let main = w()
            .long(5)
            .tag(3, about(100, 20, 20.0))
            .tag(
                5,
                layer(
                    6,
                    9,
                    w().tag(6, w().flags("10000000").long(20))
                        .tag(12, w().long(4).long(2)),
                ),
            )
            .end();
        let d = file(w().tag(45, film).tag(2, main).end());
        let at = [(75, 25), (75, 75)];
        // It begins at frame 2 and goes at a quarter of the speed.
        assert_eq!(seen(&d, 2.0, &at), [RED, RED]);
        assert_eq!(seen(&d, 6.0, &at), [[0, 0, 255], RED]);
        assert_eq!(seen(&d, 2.0, &at), [RED, RED]);
    }

    /// Video with its opacity to the right of the colours.
    #[test]
    fn kept_video() {
        use specular_h264enc as enc;
        let mut e = enc::Encoder::new(enc::Config::new(128, 64, 10, 1, 16)).unwrap();
        let packets: Vec<_> = (0..3u8)
            .map(|k| {
                // Grey, brighter each time; the lower half clear.
                let y: Vec<u8> = (0..128 * 64)
                    .map(|i| match (i % 128 < 64, i / 128 < 32) {
                        (true, _) => 60 + 60 * k,
                        (_, true) => 235,
                        _ => 16,
                    })
                    .collect();
                let c = vec![128u8; 64 * 32];
                e.encode(
                    &enc::Frame {
                        y: &y,
                        u: &c,
                        v: &c,
                        y_stride: 128,
                        c_stride: 64,
                    },
                    false,
                )
            })
            .collect();
        let stream = enc::annex_b(&e.sps(), &e.pps(), &packets);
        let nals = specular_h264::split_annexb(&stream);
        let blob = |x: W, d: &[u8]| x.long(d.len() as u64).bytes(d);
        let of = |t: u8| nals.iter().filter(move |n| n[0] & 31 == t);
        let film = w().signed(64).signed(64).f(10.0).signed(64).signed(0);
        let mut film = blob(film, of(7).next().unwrap());
        film = blob(film, of(8).next().unwrap());
        let frames: Vec<_> = nals.iter().filter(|n| matches!(n[0] & 31, 1 | 5)).collect();
        assert_eq!(frames.len(), 3);
        let keys: String = frames
            .iter()
            .map(|n| if n[0] & 31 == 5 { '1' } else { '0' })
            .collect();
        film = film.long(3).flags(&keys);
        for (k, n) in frames.iter().enumerate() {
            film = blob(film.long(k as u64), n);
        }
        let film = w()
            .long(4)
            .u8(1)
            .tag(3, about(100, 3, 10.0))
            .tag(51, film)
            .end();
        let d = file(w().tag(50, film).end());
        let at = [(50, 20), (50, 80)];
        let grey = |k: f64| ((60.0 + 60.0 * k - 16.0) * 255.0 / 219.0) as u8;
        for k in [0.0, 2.0, 1.0] {
            let v = seen(&d, k, &at);
            assert!(v[0][0].abs_diff(grey(k)) < 5 && v[1][0] > 250, "{k}: {v:?}");
        }
    }

    /// The numbers of a path, and lines that only say where they go.
    #[test]
    fn paths_of_steps() {
        // Move, across, down, curve, close.
        let steps = [1u32, 3, 4, 7, 0];
        let p = steps.iter().fold(w().long(5), |p, s| p.bits(*s, 3));
        let nums = [0i32, 0, 100, 100, 80, 120, 20, 120, 0, 0];
        let p = nums
            .iter()
            .fold(p.bits(12, 5), |p, v| p.bits((*v * 20) as u32 & 0x1FFF, 13));
        let all = path(&mut Bits::new(&p.d)).unwrap();
        assert_eq!(all.len(), 1);
        let b = &all[0];
        assert!(b.closed);
        assert_eq!(b.v, [[0.0, 0.0], [100.0, 0.0], [100.0, 100.0]]);
        assert_eq!(b.o[2], [-20.0, 20.0]);
        assert_eq!(b.i[0], [20.0, 120.0]);
    }
}
