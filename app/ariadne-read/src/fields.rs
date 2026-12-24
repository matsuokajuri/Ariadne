//! 隔行扫描的录像（DV、DVD、电视台的 1080i）：一帧里交错着先后两个瞬间，各占一半的行。
//!
//! 这里每个瞬间出一幅完整的画面，50i 就放出 50 帧，动作和电视上一样顺。缺的那一半行：
//!
//! - 不动的画面，两场原样拼上；
//! - 电影转成的电视（25p 装进 50i、24p 的 3:2 下拉），每一场总和前面或后面的一场是同一瞬间，
//!   认出来以后拼回原来的那一格，清晰度一点不丢；
//! - 别的按动静来补：不动的地方照抄，动的地方顺着边缘从上下两行推出来。这一步的做法
//!   和 yadif 一样，按它公开的算法重写。
//!
//! 先放哪一半行，文件里写的常常不对，所以从画面自己看：顺序对的时候，这一场和上一场的
//! 差别总是比较小。

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use rayon::prelude::*;
use specular_core::{CancelToken, PixelLayout, Raster};
use specular_decode::{DecodeError, Frame, Frames, Result};

/// 差多少才算对不上（8 位深）。
const TOOTH: i16 = 10;
/// 一小块（16 列 × 8 行）里有这么多处对不上，就算没拼上。
const BITE: u32 = 12;
/// 计算用的位深最多 13 位，三个差加起来还装得进 `i16`。
const DEEP: u8 = 13;

/// 隔行的画面变成两倍的帧。
pub struct Fields {
    inner: Box<dyn Frames>,
    prev: Option<Frame>,
    cur: Option<Frame>,
    next: Option<Frame>,
    /// 后面没有了。
    end: bool,
    /// 提前读下一帧时出的错，轮到它了再说。
    bad: Option<DecodeError>,
    /// 接下来给后一场。
    second: bool,
    /// 先放奇偶哪一半：正的是上面那半先，绝对值是把握。
    vote: i32,
    /// 这一帧看过先后了。
    seen: bool,
    /// 只要个大概，不为了看动静多解一帧。
    rough: bool,
    film: Film,
}

/// 是不是电影转成的。
///
/// 每一场拿去和前一场、后一场拼：真正隔行拍的，两边差不多一样对不上；电影转的，总有一边是
/// 同一格，而且这一场是后面那边，下一场就是前面那边，来回交替。
#[derive(Clone, Copy, Default)]
struct Film {
    sure: i32,
    /// 上次对得上的是哪一边，`1` 是后面。
    side: i32,
}

impl Film {
    /// `own` 是和同一帧里的另一场、和旁边一帧的另一场拼，对不上的程度之比。
    fn hear(&mut self, ratio: f64, second: bool) {
        let clear = ratio.min(1.0 / ratio);
        if clear > 0.95 {
            self.sure = (self.sure - 3).max(0);
        } else if clear < 0.9 {
            let side = if (ratio < 1.0) == second { -1 } else { 1 };
            let turn = side != self.side;
            self.sure = (self.sure + if turn { 1 } else { -3 }).clamp(0, 24);
            self.side = side;
        }
    }

    fn yes(self) -> bool {
        self.sure >= 8
    }
}

impl Fields {
    /// `inner` 给的是没有处理过、两场交错着的帧。`bottom`：文件说下半场在先。
    pub fn new(inner: Box<dyn Frames>, bottom: bool) -> Fields {
        Fields {
            inner,
            prev: None,
            cur: None,
            next: None,
            end: false,
            bad: None,
            second: false,
            vote: if bottom { -1 } else { 1 },
            seen: false,
            rough: false,
            film: Film::default(),
        }
    }

    /// 做小图用的：快，粗一点没关系。
    pub fn rough(self) -> Fields {
        Fields {
            rough: true,
            ..self
        }
    }

    fn forget(&mut self) {
        (self.prev, self.cur, self.next) = (None, None, None);
        (self.end, self.bad, self.second, self.seen) = (false, None, false, false);
    }

    /// 手上的往前挪一帧。
    fn advance(&mut self) {
        self.prev = self.cur.take();
        self.cur = self.next.take();
        (self.second, self.seen) = (false, false);
    }

    /// 备好这一帧和下一帧。`None`：放完了。
    fn ready(&mut self, cancel: &CancelToken) -> Option<Result<()>> {
        if self.cur.is_none() {
            if let Some(e) = self.bad.take() {
                self.end = false;
                return Some(Err(e));
            }
            if self.end {
                return None;
            }
            match self.inner.next_frame(cancel)? {
                Ok(f) => self.cur = Some(f),
                Err(e) => return Some(Err(e)),
            }
        }
        if self.next.is_none() && !self.end && !self.rough {
            match self.inner.next_frame(cancel) {
                Some(Ok(f)) => self.next = Some(f),
                Some(Err(e @ DecodeError::Cancelled)) => return Some(Err(e)),
                Some(Err(e)) => (self.end, self.bad) = (true, Some(e)),
                None => self.end = true,
            }
        }
        Some(Ok(()))
    }
}

impl Frames for Fields {
    fn next_frame(&mut self, cancel: &CancelToken) -> Option<Result<Frame>> {
        if let Err(e) = self.ready(cancel)? {
            return Some(Err(e));
        }
        let cur = self.cur.as_ref()?;
        if !self.seen {
            self.seen = true;
            // 认准了是电影就不再看：25p 的两场没有先后。
            let v = self
                .prev
                .as_ref()
                .filter(|_| !self.film.yes())
                .and_then(|p| order(&p.raster, &cur.raster));
            if let Some(v) = v {
                self.vote = (self.vote + v).clamp(-6, 6);
                // 换向要有几分把握，不来回跳。换了向，前面认的都不算数。
                if self.vote == 0 {
                    self.vote = v;
                    self.film = Film::default();
                }
            }
        }
        let second = self.second;
        let raster = whole(
            &cur.raster,
            beside(&self.prev, cur),
            beside(&self.next, cur),
            second,
            (self.vote > 0) != second,
            &mut self.film,
        );
        let half = cur.delay / 2;
        let out = Frame {
            index: cur.index * 2 + u32::from(second),
            raster,
            delay: if second { cur.delay - half } else { half },
        };
        if second {
            self.advance();
        } else {
            self.second = true;
        }
        Some(Ok(out))
    }

    fn rewind(&mut self) -> Result<()> {
        self.forget();
        self.inner.rewind()
    }

    fn seek(&mut self, index: u32) -> Result<bool> {
        let (k, second) = (index / 2, index % 2 == 1);
        let at = |f: &Option<Frame>| f.as_ref().is_some_and(|f| f.index == k);
        // 手上就有的，不用再解一遍。
        if at(&self.next) {
            self.advance();
        }
        if !at(&self.cur) {
            self.forget();
            if !self.inner.seek(k)? {
                return Ok(false);
            }
        }
        self.second = second;
        Ok(true)
    }

    fn delays(&self) -> Option<Vec<Duration>> {
        let d = self.inner.delays()?;
        Some(d.iter().flat_map(|&d| [d / 2, d - d / 2]).collect())
    }

    fn sync_frames(&self) -> Option<Vec<u32>> {
        let s = self.inner.sync_frames()?;
        Some(s.iter().map(|i| i * 2).collect())
    }

    fn set_interrupt(&mut self, flag: Arc<AtomicBool>) -> bool {
        self.inner.set_interrupt(flag)
    }
}

/// 旁边那一帧的画面，大小、格式一样才能用。
fn beside<'a>(f: &'a Option<Frame>, cur: &Frame) -> Option<&'a Raster> {
    let r = &f.as_ref()?.raster;
    alike(r, &cur.raster).then_some(r)
}

fn alike(a: &Raster, b: &Raster) -> bool {
    a.layout == b.layout
        && a.planes.len() == b.planes.len()
        && a.planes
            .iter()
            .zip(&b.planes)
            .all(|(a, b)| (a.width, a.height, a.stride) == (b.width, b.height, b.stride))
}

/// 每个样本几位。不是分开存的亮度和色差，就给 `None`。
fn bits(r: &Raster) -> Option<u8> {
    match r.layout {
        PixelLayout::Yuv(e) => Some(e.bits),
        _ => None,
    }
}

/// 一行样本，深的压到 [`DEEP`] 位。
fn load(r: &Raster, plane: usize, y: usize, bits: u8, to: &mut [i16]) {
    let p = &r.planes[plane];
    let row = &p.data[y * p.stride..];
    if bits > 8 {
        let down = bits.saturating_sub(DEEP);
        for (t, s) in to.iter_mut().zip(row.chunks_exact(2)) {
            *t = (u16::from_ne_bytes([s[0], s[1]]) >> down) as i16;
        }
    } else {
        for (t, &s) in to.iter_mut().zip(row) {
            *t = i16::from(s);
        }
    }
}

fn store(from: &[i16], bits: u8, to: &mut [u8]) {
    if bits > 8 {
        let down = bits.saturating_sub(DEEP);
        for (t, &s) in to.chunks_exact_mut(2).zip(from) {
            t.copy_from_slice(&((s.max(0) as u16) << down).to_ne_bytes());
        }
    } else {
        for (t, &s) in to.iter_mut().zip(from) {
            *t = s.clamp(0, 255) as u8;
        }
    }
}

/// 先放的是上面那半（`1`）还是下面那半（`-1`）；没动静、看不出来就是 `None`。
fn order(prev: &Raster, cur: &Raster) -> Option<i32> {
    let bits = bits(cur).filter(|_| alike(prev, cur))?;
    let (w, h) = (cur.planes[0].width as usize, cur.planes[0].height as usize);
    if h < 8 {
        return None;
    }
    let still = TOOTH << (bits.min(DEEP) - 8);
    // 这一帧的一半行，和上一帧的另一半行，拼在一起差多少；只算动了的地方。
    let gap = |parity: usize| -> (u64, u64) {
        (1..h / 8)
            .into_par_iter()
            .map(|i| {
                let y = i * 8 - 2 + parity;
                let mut rows = [vec![0i16; w], vec![0; w], vec![0; w], vec![0; w]];
                load(cur, 0, y - 1, bits, &mut rows[0]);
                load(cur, 0, y + 1, bits, &mut rows[1]);
                load(prev, 0, y, bits, &mut rows[2]);
                load(cur, 0, y, bits, &mut rows[3]);
                let [a, b, c, now] = &rows;
                let mut sum = (0, 0);
                for x in 0..w {
                    if (now[x] - c[x]).abs() > still {
                        sum.0 += tooth(a[x], b[x], c[x]);
                        sum.1 += 1;
                    }
                }
                sum
            })
            .reduce(|| (0, 0), |a, b| (a.0 + b.0, a.1 + b.1))
    };
    let ((top, m), (bottom, n)) = (gap(1), gap(0));
    // 动的地方太少，看不准。
    if m.min(n) < (w * (h / 8) / 200) as u64 {
        return None;
    }
    let (top, bottom) = (top * n, bottom * m);
    if top.max(bottom) * 100 < top.min(bottom) * 103 {
        return None;
    }
    Some(if top < bottom { 1 } else { -1 })
}

/// 缺的那半行，用同一帧里的和用 `other` 里的，对不上的程度之比，小于 1 是同一帧里的更合适。
/// 两边都一样（不动）就给 `None`。
fn fit(cur: &Raster, other: &Raster, missing: usize, bits: u8) -> Option<f64> {
    let (w, h) = (cur.planes[0].width as usize, cur.planes[0].height as usize);
    let moved = TOOTH << (bits.min(DEEP) - 8);
    let (own, that, n) = (1..h / 4)
        .into_par_iter()
        .map(|i| {
            let y = i * 4 - 2 + missing;
            let mut rows = [vec![0i16; w], vec![0; w], vec![0; w], vec![0; w]];
            load(cur, 0, y - 1, bits, &mut rows[0]);
            load(cur, 0, y + 1, bits, &mut rows[1]);
            load(cur, 0, y, bits, &mut rows[2]);
            load(other, 0, y, bits, &mut rows[3]);
            let [a, b, c, o] = &rows;
            let mut sum = (0, 0, 0);
            for x in 0..w {
                if (c[x] - o[x]).abs() > moved {
                    sum.0 += tooth(a[x], b[x], c[x]);
                    sum.1 += tooth(a[x], b[x], o[x]);
                    sum.2 += 1;
                }
            }
            sum
        })
        .reduce(|| (0, 0, 0), |a, b| (a.0 + b.0, a.1 + b.1, a.2 + b.2));
    (n > w * h / 4 / 500).then(|| own.max(1) as f64 / that.max(1) as f64)
}

/// 中间一行超出上下两行多少，就是一根“梳齿”有多长。
fn tooth(a: i16, b: i16, c: i16) -> u64 {
    (c - a.max(b)).max(a.min(b) - c).max(0) as u64
}

/// 两场照原样拼着，有没有哪一小块对不上。
fn combed(cur: &Raster, missing: usize, bits: u8) -> bool {
    let (w, h) = (cur.planes[0].width as usize, cur.planes[0].height as usize);
    let most = TOOTH << (bits.min(DEEP) - 8);
    (0..h.div_ceil(16)).into_par_iter().any(|b| {
        let mut count = vec![0u32; w.div_ceil(16)];
        let (mut a, mut c, mut e) = (vec![0i16; w], vec![0i16; w], vec![0i16; w]);
        for y in (b * 16 + missing..((b + 1) * 16).min(h - 1)).step_by(2) {
            if y == 0 {
                continue;
            }
            load(cur, 0, y - 1, bits, &mut a);
            load(cur, 0, y, bits, &mut c);
            load(cur, 0, y + 1, bits, &mut e);
            for (((n, a), c), e) in count
                .iter_mut()
                .zip(a.chunks(16))
                .zip(c.chunks(16))
                .zip(e.chunks(16))
            {
                let hit = a.iter().zip(c).zip(e).map(|((&a, &c), &e)| {
                    let (p, q) = (c - a, c - e);
                    u16::from(((p > most) & (q > most)) | ((p < -most) & (q < -most)))
                });
                *n += u32::from(hit.sum::<u16>());
            }
        }
        count.iter().any(|&n| n >= BITE)
    })
}

/// 一场变成一幅完整的画面。`second` 是一帧里后放的那场，`top` 是占着第 0、2、4… 行的那场。
fn whole(
    cur: &Raster,
    prev: Option<&Raster>,
    next: Option<&Raster>,
    second: bool,
    top: bool,
    film: &mut Film,
) -> Raster {
    let Some(bits) = bits(cur).filter(|_| cur.planes[0].height >= 4) else {
        return cur.clone();
    };
    let missing = usize::from(top);
    // 前一场、后一场在哪一帧里。
    let (before, after) = if second {
        (Some(cur), next)
    } else {
        (prev, Some(cur))
    };
    let other = if second { after } else { before };
    // 少了一边，就用另一边再远一场的来看动静。
    let far = if second { prev } else { next };
    let ratio = other.or(far).and_then(|o| fit(cur, o, missing, bits));
    if let (Some(r), Some(_)) = (ratio, other) {
        film.hear(r, second);
    }
    if !combed(cur, missing, bits) {
        return cur.clone();
    }
    // 电影：拼回原来的那一格。
    let weave = match (ratio, other) {
        _ if !film.yes() => None,
        (Some(r), o) if r > 1.0 => o,
        _ => return cur.clone(),
    };
    let mut out = cur.clone();
    let (before, after) = (before.or(next), after.or(prev));
    for (i, p) in out.planes.iter_mut().enumerate() {
        let (w, h, stride) = (p.width as usize, p.height as usize, p.stride);
        if h < 4 || w == 0 {
            continue;
        }
        p.data
            .par_chunks_mut(stride)
            .enumerate()
            .with_min_len(8)
            .filter(|(y, _)| y % 2 == missing && *y < h)
            .for_each_init(
                || Rows::new(w),
                |r, (y, row)| {
                    if let Some(o) = weave {
                        let from = &o.planes[i].data[y * stride..];
                        let n = row.len();
                        row.copy_from_slice(&from[..n]);
                        return;
                    }
                    r.fill(cur, i, y, bits, [before, after, prev, next]);
                    store(&r.out, bits, row);
                },
            );
    }
    out
}

/// 补一行要看的那些行。
struct Rows {
    w: usize,
    /// 这一场里上面、下面的一行，两头各多三个样本。
    up: Vec<i16>,
    down: Vec<i16>,
    /// 前一场、后一场的同一行，和它们上下各隔一行的。
    old: [Vec<i16>; 3],
    new: [Vec<i16>; 3],
    /// 上一帧、下一帧里，和这一场同一半的上面、下面一行。
    past: [Vec<i16>; 2],
    later: [Vec<i16>; 2],
    out: Vec<i16>,
}

impl Rows {
    fn new(w: usize) -> Rows {
        let row = || vec![0i16; w];
        Rows {
            w,
            up: vec![0; w + 6],
            down: vec![0; w + 6],
            old: [row(), row(), row()],
            new: [row(), row(), row()],
            past: [row(), row()],
            later: [row(), row()],
            out: row(),
        }
    }

    fn fill(&mut self, cur: &Raster, i: usize, y: usize, bits: u8, near: [Option<&Raster>; 4]) {
        let (w, h) = (self.w, cur.planes[i].height as usize);
        // 最上、最下一行缺一边，用有的那边代替。
        let above = if y == 0 { 1 } else { y - 1 };
        let below = if y + 1 < h { y + 1 } else { y - 1 };
        for (row, y) in [(&mut self.up, above), (&mut self.down, below)] {
            load(cur, i, y, bits, &mut row[3..w + 3]);
            let (a, b) = (row[3], row[w + 2]);
            row[..3].fill(a);
            row[w + 3..].fill(b);
        }
        let [Some(before), Some(after), prev, next] = near else {
            // 只有孤零零一帧：看不出动静，全从上下两行推。
            let w = self.w;
            slant(&self.up, &self.down, &mut self.out[..w]);
            return;
        };
        for (rows, from) in [(&mut self.old, before), (&mut self.new, after)] {
            load(from, i, y, bits, &mut rows[0]);
            // 靠边没有隔行的，用上下行代替，等于不看它。
            if y >= 2 {
                load(from, i, y - 2, bits, &mut rows[1]);
            } else {
                rows[1].copy_from_slice(&self.up[3..w + 3]);
            }
            if y + 2 < h {
                load(from, i, y + 2, bits, &mut rows[2]);
            } else {
                rows[2].copy_from_slice(&self.down[3..w + 3]);
            }
        }
        for (rows, from) in [(&mut self.past, prev), (&mut self.later, next)] {
            let from = from.unwrap_or(cur);
            load(from, i, above, bits, &mut rows[0]);
            load(from, i, below, bits, &mut rows[1]);
        }
        slant(&self.up, &self.down, &mut self.out[..w]);
        self.settle();
    }

    /// 动静小的地方，补出来的要靠近前后两场的平均。
    fn settle(&mut self) {
        let w = self.w;
        let (c, e) = (&self.up[3..w + 3], &self.down[3..w + 3]);
        let [o, ou, od] = &self.old;
        let [n, nu, nd] = &self.new;
        let (o, ou, od) = (&o[..w], &ou[..w], &od[..w]);
        let (n, nu, nd) = (&n[..w], &nu[..w], &nd[..w]);
        let (pc, pe) = (&self.past[0][..w], &self.past[1][..w]);
        let (lc, le) = (&self.later[0][..w], &self.later[1][..w]);
        let out = &mut self.out[..w];
        for x in 0..w {
            let (c, e) = (c[x], e[x]);
            let d = (o[x] + n[x]) >> 1;
            let moved = ((o[x] - n[x]).abs() >> 1)
                .max(((pc[x] - c).abs() + (pe[x] - e).abs()) >> 1)
                .max(((lc[x] - c).abs() + (le[x] - e).abs()) >> 1);
            let (b, f) = ((ou[x] + nu[x]) >> 1, (od[x] + nd[x]) >> 1);
            let high = (d - e).max(d - c).max((b - c).min(f - e));
            let low = (d - e).min(d - c).min((b - c).max(f - e));
            let span = moved.max(low).max(-high);
            out[x] = out[x].max(d - span).min(d + span);
        }
    }
}

/// 顺着边缘的方向，从上下两行推出中间一行。两行的两头各多三个样本。
fn slant(up: &[i16], down: &[i16], out: &mut [i16]) {
    let w = out.len();
    let u: [&[i16]; 7] = std::array::from_fn(|k| &up[k..k + w]);
    let d: [&[i16]; 7] = std::array::from_fn(|k| &down[k..k + w]);
    for x in 0..w {
        // 往左、往右各歪一两个样本，看哪个方向上下最像。
        let score = |j: usize| {
            (u[j - 1][x] - d[5 - j][x]).abs()
                + (u[j][x] - d[6 - j][x]).abs()
                + (u[j + 1][x] - d[7 - j][x]).abs()
        };
        let mid = |j: usize| (u[j][x] + d[6 - j][x]) >> 1;
        let (mut s, mut v) = (score(3) - 1, mid(3));
        for (near, far) in [(2, 1), (4, 5)] {
            let a = score(near);
            let better = a < s;
            s = if better { a } else { s };
            v = if better { mid(near) } else { v };
            let a = score(far);
            let better = better & (a < s);
            s = if better { a } else { s };
            v = if better { mid(far) } else { v };
        }
        out[x] = v;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use specular_core::{Raster, RasterPlane, YuvEncoding};

    const W: u32 = 128;
    const H: u32 = 64;

    /// 时刻 `t` 的画面：有纹理的底子，一个方块每个时刻往右走 4 个样本。
    fn at(t: u32, x: u32, y: u32) -> u8 {
        let left = 4 + t * 4 % 96;
        if (left..left + 20).contains(&x) && (12..52).contains(&y) {
            220
        } else {
            40 + (x * 7 + y * 3) as u8 % 5
        }
    }

    fn picture(top: u32, bottom: u32) -> Raster {
        let plane = |w: u32, h: u32, div: u8, data: Vec<u8>| RasterPlane {
            width: w,
            height: h,
            stride: w as usize,
            data,
            h_div: div,
            v_div: div,
        };
        let y = (0..H)
            .flat_map(|y| (0..W).map(move |x| (x, y)))
            .map(|(x, y)| at(if y % 2 == 0 { top } else { bottom }, x, y))
            .collect();
        let grey = || plane(W / 2, H / 2, 2, vec![128; (W * H / 4) as usize]);
        Raster {
            width: W,
            height: H,
            origin: (0, 0),
            scale: 1,
            layout: PixelLayout::Yuv(YuvEncoding::from_bytes([1, 0, 8, 1]).unwrap()),
            planes: vec![plane(W, H, 1, y), grey(), grey()],
            truncated: false,
        }
    }

    /// 每一帧两半各是哪个时刻的。
    struct Reel(Vec<(u32, u32)>, usize);

    impl Frames for Reel {
        fn next_frame(&mut self, _: &CancelToken) -> Option<Result<Frame>> {
            let &(top, bottom) = self.0.get(self.1)?;
            self.1 += 1;
            Some(Ok(Frame {
                index: self.1 as u32 - 1,
                raster: picture(top, bottom),
                delay: Duration::from_millis(41),
            }))
        }
        fn rewind(&mut self) -> Result<()> {
            self.1 = 0;
            Ok(())
        }
        fn seek(&mut self, index: u32) -> Result<bool> {
            self.1 = index as usize;
            Ok(true)
        }
        fn delays(&self) -> Option<Vec<Duration>> {
            Some(vec![Duration::from_millis(41); self.0.len()])
        }
        fn sync_frames(&self) -> Option<Vec<u32>> {
            Some(vec![0, 5])
        }
    }

    fn run(reel: Vec<(u32, u32)>, bottom: bool) -> Vec<Frame> {
        let mut f = Fields::new(Box::new(Reel(reel, 0)), bottom);
        std::iter::from_fn(|| f.next_frame(&CancelToken::default()))
            .map(|f| f.unwrap())
            .collect()
    }

    /// 和时刻 `t` 的画面差多少（只看亮度，平均每个样本）。
    fn off(f: &Frame, t: u32) -> f64 {
        let want = picture(t, t);
        let sum: u32 = f.raster.planes[0]
            .data
            .iter()
            .zip(&want.planes[0].data)
            .map(|(&a, &b)| u32::from(a.abs_diff(b)))
            .sum();
        f64::from(sum) / f64::from(W * H)
    }

    #[test]
    fn every_field_is_a_picture() {
        // 上半场在先，每一场都往前走一步。文件说反了也认得出来。
        let reel: Vec<_> = (0..12).map(|i| (i * 2, i * 2 + 1)).collect();
        for wrong in [false, true] {
            let out = run(reel.clone(), wrong);
            assert_eq!(out.len(), 24);
            for (i, f) in out.iter().enumerate().skip(4) {
                assert_eq!(f.index, i as u32);
                assert!(off(f, i as u32) < 1.0, "第 {i} 幅差 {}", off(f, i as u32));
            }
            // 一帧的时间分成两份，加起来不变。
            assert_eq!(out[0].delay + out[1].delay, Duration::from_millis(41));
        }
        // 下半场在先。
        let reel = (0..12).map(|i| (i * 2 + 1, i * 2)).collect();
        for (i, f) in run(reel, false).iter().enumerate().skip(4) {
            assert!(off(f, i as u32) < 1.0, "第 {i} 幅差 {}", off(f, i as u32));
        }
    }

    #[test]
    fn film_comes_back_whole() {
        // 25p 装在 50i 里，两场本来就是一格。
        let out = run((0..12).map(|i| (i * 2, i * 2)).collect(), false);
        for (i, f) in out.iter().enumerate().skip(10) {
            assert_eq!(off(f, i as u32 / 2 * 2), 0.0, "第 {i} 幅");
        }
        // 24p 的 3:2 下拉：四格摊成五帧。
        let reel = (0..5).flat_map(|k| {
            let [a, b, c, d] = [0, 1, 2, 3].map(|i| (k * 4 + i) * 2);
            [(a, a), (a, b), (b, c), (c, c), (d, d)]
        });
        let reel: Vec<_> = reel.collect();
        let shown: Vec<u32> = reel.iter().flat_map(|&(a, b)| [a, b]).collect();
        for (i, f) in run(reel, false).iter().enumerate().skip(16) {
            assert_eq!(off(f, shown[i]), 0.0, "第 {i} 幅");
        }
    }

    #[test]
    fn finds_its_place() {
        let reel = Reel((0..12).map(|i| (i * 2, i * 2 + 1)).collect(), 0);
        let mut f = Fields::new(Box::new(reel), false);
        assert_eq!(f.sync_frames().unwrap(), [0, 10]);
        assert_eq!(f.delays().unwrap().len(), 24);
        for i in [9, 10, 11, 4, 23, 0] {
            assert!(f.seek(i).unwrap());
            let g = f.next_frame(&CancelToken::default()).unwrap().unwrap();
            assert_eq!(g.index, i);
            assert!(off(&g, i) < 1.0, "第 {i} 幅差 {}", off(&g, i));
        }
        f.rewind().unwrap();
        let n = std::iter::from_fn(|| f.next_frame(&CancelToken::default())).count();
        assert_eq!(n, 24);
    }
}
