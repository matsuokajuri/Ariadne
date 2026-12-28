//! From Dolby Vision's own colours (IPT, reshaped) to BT.2020 YCbCr in PQ, which is shown
//! like any other HDR video.
//!
//! Every sample is worked out by the formula; only the PQ curve itself is looked up. The rows
//! go in small groups through one step after another, which the compiler turns into vector
//! instructions.

use std::sync::LazyLock;

use rayon::prelude::*;
use specular_hwdec::video::{Signal, VideoFrame};

use super::rpu::{Colours, Curve, Matrix, Rpu, Shape};

/// The depth of the pictures made: finer than what comes in, so that nothing is lost in
/// between.
const BITS: u8 = 12;
const FULL: f32 = ((1u32 << BITS) - 1) as f32;
/// The colour differences' zero.
const HALF: f32 = (1u32 << (BITS - 1)) as f32 / FULL;

/// PQ (SMPTE ST 2084) to light, 1 being 10,000 cd/m².
fn light(v: f64) -> f64 {
    let p = v.clamp(0.0, 1.0).powf(32.0 / 2523.0);
    ((p - 3424.0 / 4096.0).max(0.0) / (2413.0 / 128.0 - 2392.0 / 128.0 * p)).powf(16384.0 / 2610.0)
}

/// Light to PQ.
fn pq(l: f64) -> f64 {
    let p = l.clamp(0.0, 1.0).powf(2610.0 / 16384.0);
    ((3424.0 / 4096.0 + 2413.0 / 128.0 * p) / (1.0 + 2392.0 / 128.0 * p)).powf(2523.0 / 32.0)
}

const STEPS: usize = 1 << 14;
/// Light under this is black (far under PQ's first step at 12 bits).
const DARK: f32 = 1.0 / (1u64 << 32) as f32;
/// The brightest light, and a little less: it has the last step.
const BRIGHT: f32 = 1.0 - f32::EPSILON;
/// The bits of a number's fraction that do not matter: the rest give 512 steps for each
/// doubling of the light.
const COARSE: u32 = 23 - 9;

/// The PQ curve both ways: the light over even steps, and PQ over steps that grow with the
/// light.
struct Tables {
    light: Box<[f32; STEPS]>,
    pq: Box<[f32; STEPS]>,
}

static TABLES: LazyLock<Tables> = LazyLock::new(|| {
    let mut t = Tables {
        light: Box::new([0.0; STEPS]),
        pq: Box::new([0.0; STEPS]),
    };
    for (i, v) in t.light.iter_mut().enumerate() {
        *v = light(i as f64 / (STEPS - 1) as f64) as f32;
    }
    for (i, v) in (0u32..).zip(t.pq.iter_mut()).skip(1) {
        let middle = f32::from_bits(DARK.to_bits() + (i << COARSE) + (1 << (COARSE - 1)));
        *v = pq(f64::from(middle)) as f32;
    }
    t
});

/// The nearest whole number of `v` (from 0 to 2²²).
#[inline(always)]
fn whole(v: f32) -> usize {
    ((v + 12_582_912.0).to_bits() & 0x3F_FFFF) as usize
}

fn times(a: &Matrix, b: &Matrix) -> Matrix {
    [0, 1, 2].map(|r| [0, 1, 2].map(|c| (0..3).map(|k| a[r][k] * b[k][c]).sum()))
}

/// Cone responses (Hunt, Pointer and Estevez's, equal for D65) to BT.2020's red, green and
/// blue.
const TO_RGB: Matrix = [
    [3.064_418_8, -2.165_976_8, 0.101_558_18],
    [-0.656_121_1, 1.785_541_2, -0.129_437_5],
    [0.017_363_2, -0.047_251_5, 1.030_042_5],
];

const RED: f32 = 0.2627;
const BLUE: f32 = 0.0593;

/// How many samples go through the steps together.
const GROUP: usize = 32;
type Group = [f32; GROUP];

/// The way from reshaped samples to red, green and blue.
struct Way {
    tables: &'static Tables,
    to_cones: Matrix,
    /// What the offsets come to.
    less: [f32; 3],
    to_rgb: Matrix,
}

impl Way {
    fn new(c: &Colours) -> Way {
        Way {
            tables: &TABLES,
            to_cones: c.to_cones,
            less: c.to_cones.map(|m| (0..3).map(|k| m[k] * c.offset[k]).sum()),
            to_rgb: times(&TO_RGB, &c.clear),
        }
    }

    /// Red, green and blue in PQ.
    // `max` before `min` gives a number for what isn't one, where `clamp` doesn't.
    #[allow(clippy::manual_clamp)]
    #[inline(always)]
    fn rgb(&self, v: [&Group; 3]) -> [Group; 3] {
        let through = |m: &Matrix, r: usize, less: f32, v: [&Group; 3], o: &mut Group| {
            let m = m[r];
            for k in 0..GROUP {
                o[k] = v[0][k].mul_add(m[0], v[1][k].mul_add(m[1], v[2][k].mul_add(m[2], -less)));
            }
        };
        let mut place = [0u32; GROUP];
        let mut cones = [[0.0f32; GROUP]; 3];
        for (r, o) in cones.iter_mut().enumerate() {
            through(&self.to_cones, r, self.less[r], v, o);
            for (p, o) in place.iter_mut().zip(&*o) {
                *p = whole(o.max(0.0).min(1.0) * (STEPS - 1) as f32) as u32;
            }
            for (o, p) in o.iter_mut().zip(place) {
                *o = self.tables.light[p as usize % STEPS];
            }
        }
        let mut rgb = [[0.0f32; GROUP]; 3];
        for (r, o) in rgb.iter_mut().enumerate() {
            through(&self.to_rgb, r, 0.0, [&cones[0], &cones[1], &cones[2]], o);
            for (p, o) in place.iter_mut().zip(&*o) {
                *p = (o.max(DARK).min(BRIGHT).to_bits() - DARK.to_bits()) >> COARSE;
            }
            for (o, p) in o.iter_mut().zip(place) {
                *o = self.tables.pq[p as usize % STEPS];
            }
        }
        rgb
    }

    /// Luma, and the colour differences around 0.
    #[inline(always)]
    fn turned(&self, v: [&Group; 3]) -> [Group; 3] {
        let [r, g, b] = self.rgb(v);
        let mut out = [[0.0; GROUP]; 3];
        for k in 0..GROUP {
            let y = RED * r[k] + (1.0 - RED - BLUE) * g[k] + BLUE * b[k];
            out[0][k] = y;
            out[1][k] = (b[k] - y) * (0.5 / (1.0 - BLUE));
            out[2][k] = (r[k] - y) * (0.5 / (1.0 - RED));
        }
        out
    }
}

/// Where the chroma samples are (as the picture's signal says).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Sited {
    /// On the even columns, not between two.
    pub(crate) left: bool,
    /// On the even rows.
    pub(crate) top: bool,
}

/// Turns a stream's pictures one after another.
pub(crate) struct Painter {
    curves: [Curve; 3],
    colours: Colours,
    /// The picture's reshaped chroma, kept only so as not to ask for the memory each time.
    chroma: [Vec<f32>; 2],
}

impl Painter {
    pub(crate) fn new() -> Painter {
        Painter {
            curves: [(); 3].map(|()| Curve::straight()),
            colours: Colours::default(),
            chroma: Default::default(),
        }
    }

    #[cfg(test)]
    pub(super) fn picture_key(&self) -> [Curve; 3] {
        self.curves.clone()
    }

    /// Takes the metadata of the picture that comes next. Where it has none that can be read,
    /// what the last one had goes on. `earlier` finds the picture before it that has the
    /// curves of a number.
    pub(super) fn take(&mut self, rpu: Option<Rpu>, earlier: impl Fn(u32) -> Option<[Curve; 3]>) {
        let Some(rpu) = rpu else { return };
        match rpu.shape {
            Shape::Own(_, c) => self.curves = c,
            Shape::Earlier(id) => {
                if let Some(c) = earlier(id) {
                    self.curves = c;
                }
            }
        }
        if let Some(c) = rpu.colours {
            self.colours = c;
        }
    }

    /// The picture in BT.2020's YCbCr, PQ, full range, at [`BITS`].
    pub(crate) fn paint(&mut self, f: &mut VideoFrame, at: Sited) {
        let (w, h) = (f.width as usize, f.height as usize);
        let (cw, ch) = f.chroma.plane_size(f.width, f.height);
        let (cw, ch) = (cw as usize, ch as usize);
        let (across, down) = f.chroma.divisors();
        let (across, down) = (across as usize, down as usize);
        if w == 0 || h == 0 {
            return;
        }
        for (p, n) in f.planes.iter_mut().zip([w * h, cw * ch, cw * ch]) {
            if f.bit_depth <= 8 {
                *p = p.iter().flat_map(|&v| [v, 0]).collect();
            }
            p.resize(2 * n, 0);
        }
        let top = (1u32 << f.bit_depth.clamp(8, 16)) - 1;
        let curves = &self.curves;
        // One component by itself: a table over its codes, with `fine` steps for each.
        let table = |c: usize, fine: u32| -> Vec<f32> {
            (0..=top * fine)
                .map(|n| {
                    let mut v = [0.5; 3];
                    v[c] = n as f32 / (top * fine) as f32;
                    curves[c].at(v, c)
                })
                .collect()
        };
        const FINE: u32 = 4;
        let shape = [table(0, FINE), table(1, 1), table(2, 1)];
        let seen = |i: f32| shape[0][whole(i * FINE as f32).min(shape[0].len() - 1)];
        let way = Way::new(&self.colours);

        // The chroma: reshaped, then turned with the luma that lies there.
        let [ys, us, vs] = &mut f.planes;
        for c in &mut self.chroma {
            c.resize(cw * ch, 0.0);
        }
        let [ts, ps] = &mut self.chroma;
        (
            us.par_chunks_exact_mut(2 * cw),
            vs.par_chunks_exact_mut(2 * cw),
            ts.par_chunks_exact_mut(cw),
            ps.par_chunks_exact_mut(cw),
        )
            .into_par_iter()
            .enumerate()
            .for_each_init(
                || (vec![0.0f32; w], [(); 3].map(|()| vec![0.0f32; cw])),
                |(line, [beside, u, v]), (cy, (us, vs, t, p))| {
                    read(us, u);
                    read(vs, v);
                    let y = cy * down;
                    let row = |y: usize| &ys[2 * w * y..2 * w * (y + 1)];
                    read(row(y.min(h - 1)), line);
                    if down > 1 && !at.top && y + 1 < h {
                        for (o, v) in line.iter_mut().zip(row(y + 1).chunks_exact(2)) {
                            *o = (*o + f32::from(u16::from_le_bytes([v[0], v[1]]))) * 0.5;
                        }
                    }
                    under(line, across, at.left, beside);
                    for (c, codes, out) in [(1, &*u, &mut *t), (2, &*v, &mut *p)] {
                        if curves[c].alone() {
                            for (o, &v) in out.iter_mut().zip(codes) {
                                *o = shape[c][whole(v).min(top as usize)];
                            }
                        } else {
                            curves[c].over(c, 1.0 / top as f32, [beside, u, v], out);
                        }
                    }
                    beside.iter_mut().for_each(|i| *i = seen(*i));
                    groups([beside, t, p], |n, v| {
                        let [_, cb, cr] = way.turned(v);
                        put(&mut us[2 * n..], &cb, HALF);
                        put(&mut vs[2 * n..], &cr, HALF);
                    });
                },
            );

        // The luma, with the chroma spread over it.
        let [ts, ps] = &self.chroma;
        ys.par_chunks_exact_mut(2 * w).enumerate().for_each_init(
            || [(); 3].map(|()| vec![0.0f32; w]),
            |[i, t, p], (y, row)| {
                // Where the row lies between the chroma's, in quarters.
                let q = match (down, at.top) {
                    (1, _) => 4 * y,
                    (_, true) => 2 * y,
                    (_, false) => (2 * y).saturating_sub(1),
                };
                let (a, part) = ((q / 4).min(ch - 1), (q % 4) as f32 / 4.0);
                let b = (a + 1).min(ch - 1);
                for (from, to) in [(ts, &mut *t), (ps, &mut *p)] {
                    let two = [a, b].map(|r| &from[r * cw..(r + 1) * cw]);
                    spread(two, part, across, at.left, to);
                }
                read(row, i);
                i.iter_mut().for_each(|i| *i = seen(*i));
                groups([i, t, p], |n, v| {
                    let [y, _, _] = way.turned(v);
                    put(&mut row[2 * n..], &y, 0.0);
                });
            },
        );
        f.bit_depth = BITS;
        f.signal = Some(Signal {
            full_range: true,
            primaries: Some(9),
            transfer: Some(16),
            matrix: Some(9),
        });
    }
}

/// Goes through rows of the same length a group at a time; the last group is filled up.
#[inline(always)]
fn groups(rows: [&[f32]; 3], mut each: impl FnMut(usize, [&Group; 3])) {
    for n in (0..rows[0].len()).step_by(GROUP) {
        let mut last = [[0.0; GROUP]; 3];
        let mut now = [&[0.0; GROUP]; 3];
        for ((now, last), row) in now.iter_mut().zip(&mut last).zip(rows) {
            let part = &row[n..];
            *now = match part.first_chunk() {
                Some(g) => g,
                None => {
                    last[..part.len()].copy_from_slice(part);
                    last
                }
            };
        }
        each(n, now);
    }
}

/// Samples as numbers.
fn read(from: &[u8], to: &mut [f32]) {
    for (o, v) in to.iter_mut().zip(from.chunks_exact(2)) {
        *o = f32::from(u16::from_le_bytes([v[0], v[1]]));
    }
}

/// Values from 0 to 1 (after adding `more`) as samples of the pictures made.
#[inline(always)]
fn put(to: &mut [u8], from: &Group, more: f32) {
    for (o, v) in to.chunks_exact_mut(2).zip(from) {
        let v = ((v + more) * FULL).clamp(0.0, FULL);
        o.copy_from_slice(&(whole(v) as u16).to_le_bytes());
    }
}

/// The luma where the chroma samples of a row are.
fn under(luma: &[f32], across: usize, left: bool, out: &mut [f32]) {
    if across == 1 {
        out.copy_from_slice(&luma[..out.len()]);
        return;
    }
    let mut before = luma[0];
    for (o, two) in out.iter_mut().zip(luma.chunks(2)) {
        let next = two.get(1).copied().unwrap_or(two[0]);
        *o = if left {
            (before + 2.0 * two[0] + next) * 0.25
        } else {
            (two[0] + next) * 0.5
        };
        before = next;
    }
}

/// A row of chroma, `part` of the way between two, over the columns of the luma.
fn spread([a, b]: [&[f32]; 2], part: f32, across: usize, left: bool, out: &mut [f32]) {
    let at = |k: usize| a[k] + part * (b[k] - a[k]);
    if across == 1 {
        for (k, o) in out.iter_mut().enumerate().take(a.len()) {
            *o = at(k);
        }
        return;
    }
    // On the chroma sample and halfway to the next, or a quarter to either side of it.
    let (first, second) = if left { (0.0, 0.5) } else { (0.25, 0.25) };
    let mut before = at(0);
    let mut here = before;
    for (k, two) in out.chunks_mut(2).enumerate() {
        let next = at((k + 1).min(a.len() - 1));
        two[0] = here + first * (before - here);
        if let Some(o) = two.get_mut(1) {
            *o = here + second * (next - here);
        }
        (before, here) = (here, next);
    }
}

/// The largest difference between what the steps give and the formula, in luma and in the
/// colour differences, over Display P3 up to 4,000 cd/m².
#[cfg(test)]
pub(super) fn error() -> [f64; 2] {
    let way = Way::new(&Colours::default());
    let p3 = [
        [0.753_833, 0.198_597, 0.047_57],
        [0.045_744, 0.941_777, 0.012_479],
        [-0.001_21, 0.017_602, 0.983_608],
    ];
    let wide = |m: &Matrix| m.map(|r| r.map(f64::from));
    let on = |m: &[[f64; 3]; 3], v: [f64; 3]| {
        m.map(|r| r.iter().zip(v).map(|(a, b)| a * b).sum::<f64>())
    };
    let (to_cones, to_rgb) = (wide(&way.to_cones), wide(&way.to_rgb));
    let (from_cones, from_rgb) = (inverse(&to_cones), inverse(&to_rgb));
    let mut worst = [0.0f64; 2];
    let steps = 37;
    for n in 0..steps * steps * steps {
        let rgb = [n % steps, n / steps % steps, n / steps / steps]
            .map(|c| light(f64::from(c) / f64::from(steps - 1) * 0.9));
        // As a stream has it: single precision, and then the formula on that.
        let v = on(&from_cones, on(&from_rgb, on(&p3, rgb)).map(pq));
        let v = [v[0] as f32, v[1] as f32 + 0.5, v[2] as f32 + 0.5];
        if v.iter().any(|c| !(0.0..=1.0).contains(c)) {
            continue;
        }
        let less = way.less.map(f64::from);
        let cones = on(&to_cones, v.map(f64::from));
        let cones = [0, 1, 2].map(|k| light(cones[k] - less[k]));
        let [r, g, b] = on(&to_rgb, cones).map(pq);
        let y = 0.2627 * r + 0.678 * g + 0.0593 * b;
        let got = way.turned([&[v[0]; GROUP], &[v[1]; GROUP], &[v[2]; GROUP]]);
        let got = got.map(|g| f64::from(g[7]));
        worst[0] = worst[0].max((y - got[0]).abs());
        worst[1] = (worst[1])
            .max(((b - y) / 1.8814 - got[1]).abs())
            .max(((r - y) / 1.4746 - got[2]).abs());
    }
    worst
}

#[cfg(test)]
fn inverse(m: &[[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let c = |r: usize, k: usize| {
        let (a, b, x, y) = ((r + 1) % 3, (r + 2) % 3, (k + 1) % 3, (k + 2) % 3);
        m[a][x] * m[b][y] - m[a][y] * m[b][x]
    };
    let all = (0..3).map(|k| m[0][k] * c(0, k)).sum::<f64>();
    [0, 1, 2].map(|r| [0, 1, 2].map(|k| c(k, r) / all))
}
