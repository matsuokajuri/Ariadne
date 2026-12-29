//! 把后端解出来的画面变成 8 位 RGBA（按方向转正），给静态图和少见的视频格式用。

use rayon::prelude::*;
use specular_core::{
    CancelToken, HdrEncoding, Orientation, PixelLayout, Raster, Source, YuvEncoding, YuvMatrix,
    hdr, yuv,
};
use specular_decode::{DecodeRequest, Rect, Session};

use crate::colour::{Float, Ink, PEAK};

/// 显卡贴图的边长上限。
pub const MAX_SIDE: u32 = 8192;

/// 文档里夹的图片能解多大（像素）。
const MOST: u64 = 100_000_000;

/// 解出文档里夹着的一张图，什么格式都行；`None` 是认不出或太大。
pub fn decode(bytes: &[u8]) -> Option<specular_drawpage::Image> {
    decode_named("picture", bytes)
}

/// 看开头认不认得，不解开。
pub fn known(bytes: &[u8]) -> bool {
    crate::metafile::unpack(bytes).is_some() || crate::registry().probe(bytes).is_some()
}

pub fn decode_named(name: &str, bytes: &[u8]) -> Option<specular_drawpage::Image> {
    let p = decode_rgba(name, bytes)?;
    specular_drawpage::Image::from_rgba(p.w, p.h, p.data)
}

pub fn decode_rgba(name: &str, bytes: &[u8]) -> Option<Rgba> {
    if let Some(m) = crate::metafile::unpack(bytes) {
        // 文档里的图按 288 dpi 画，和页面一样细。
        if let Some((_, p)) =
            crate::metafile::draw(&m, |w, h| (w.max(h) * 4.0).clamp(64.0, 4096.0) as u32, true)
        {
            return Some(p);
        }
    }
    let source = std::sync::Arc::new(Source::from_vec(name, bytes.to_vec()));
    let s = crate::registry().open(source).ok()?;
    let i = s.info();
    if u64::from(i.width) * u64::from(i.height) > MOST {
        return None;
    }
    let r = s
        .decode(&DecodeRequest::full(1), &CancelToken::new())
        .ok()?;
    shown(&*s, r).ok()
}

/// 解出文档里夹着的一张图，宽、高（像素）比 `want` 细得多的顺手缩小。
pub fn fitted(name: &str, bytes: &[u8], want: (f64, f64)) -> Option<Rgba> {
    let fine = |w: u32, h: u32, k: u32| {
        f64::from(w) / f64::from(k) >= want.0 && f64::from(h) / f64::from(k) >= want.1
    };
    let r = if crate::metafile::unpack(bytes).is_some() {
        decode_rgba(name, bytes)?
    } else {
        let source = std::sync::Arc::new(Source::from_vec(name, bytes.to_vec()));
        let s = crate::registry().open(source).ok()?;
        let i = s.info();
        let scale = (i.scales.iter().copied())
            .filter(|k| *k == 1 || fine(i.width, i.height, *k))
            .max()
            .unwrap_or(1);
        let k = u64::from(scale);
        if u64::from(i.width) * u64::from(i.height) / (k * k) > MOST {
            return None;
        }
        let r = s
            .decode(&DecodeRequest::full(scale), &CancelToken::new())
            .ok()?;
        shown(&*s, r).ok()?
    };
    let k = (2..=64).take_while(|k| fine(r.w, r.h, *k)).last();
    Some(match k {
        Some(k) => shrink(&r, k as usize),
        None => r,
    })
}

#[derive(Clone)]
pub struct Rgba {
    pub w: u32,
    pub h: u32,
    pub data: Vec<u8>,
}

/// 文件里的一幅画面，照文件自己说的方向和颜色显示。
pub fn shown(s: &dyn Session, r: Raster) -> Result<Rgba, String> {
    let info = s.info();
    let r = if s.has_gain_map() && r.layout.is_wide() {
        // HDR 照片自带一张换算图，说明在普通屏幕上该是什么样，比统一压亮度准。
        s.gain_map(&CancelToken::new())
            .and_then(|g| hdr::sdr_rendition(&r, &g, PEAK))
            .unwrap_or(r)
    } else {
        r
    };
    let icc = info.icc_profile.as_ref().and_then(|p| Ink::profile(p));
    convert(r, info.orientation, icc.as_deref())
}

/// 整个画面缩小到 1/`scale`、转正以后，`want` 那一块的像素，和给出来的究竟是哪一块。
///
/// 特大的画面只给看得见的那一块用；解码器给的可能比要的多，也可能少一点边。
pub fn piece(
    s: &dyn Session,
    scale: u32,
    want: Rect,
    cancel: &CancelToken,
) -> specular_decode::Result<Option<(Rect, Rgba)>> {
    let info = s.info();
    let all = (info.width.div_ceil(scale), info.height.div_ceil(scale));
    let upright = info.orientation.display_size(all.0, all.1);
    let Some(want) = common(
        want,
        Rect {
            x: 0,
            y: 0,
            w: upright.0,
            h: upright.1,
        },
    ) else {
        return Ok(None);
    };
    if !s.regions_ready() {
        s.prepare_regions(cancel)?;
    }
    let raster = s.decode(
        &DecodeRequest {
            scale,
            region: Some(placed(want, upright, info.orientation, false)),
            parallel: true,
            prepare_regions: false,
        },
        cancel,
    )?;
    let got = Rect {
        x: raster.origin.0,
        y: raster.origin.1,
        w: raster.width,
        h: raster.height,
    };
    let got = placed(got, all, info.orientation, true);
    let Ok(r) = shown(s, raster) else {
        return Ok(None);
    };
    Ok(common(want, got).map(|part| (part, cut(r, got, part))))
}

/// 两块重叠的地方。
fn common(a: Rect, b: Rect) -> Option<Rect> {
    let side = |a: u32, al: u32, b: u32, bl: u32| {
        let (from, to) = (a.max(b), (a + al).min(b + bl));
        (to > from).then(|| (from, to - from))
    };
    let (x, w) = side(a.x, a.w, b.x, b.w)?;
    let (y, h) = side(a.y, a.h, b.y, b.h)?;
    Some(Rect { x, y, w, h })
}

/// `r` 是整个画面的 `all` 那一块，只留下 `part`。
fn cut(r: Rgba, all: Rect, part: Rect) -> Rgba {
    if all == part {
        return r;
    }
    let (row, from) = (r.w as usize * 4, (part.x - all.x) as usize * 4);
    let rows = r.data.chunks_exact(row).skip((part.y - all.y) as usize);
    let mut data = Vec::with_capacity(part.w as usize * part.h as usize * 4);
    for line in rows.take(part.h as usize) {
        data.extend_from_slice(&line[from..from + part.w as usize * 4]);
    }
    Rgba {
        w: part.w,
        h: part.h,
        data,
    }
}

/// `r` 这一块转正以后（`up`）在哪儿，或者反过来，转正以前在哪儿；`all` 是现在整个有多大。
fn placed(r: Rect, all: (u32, u32), o: Orientation, up: bool) -> Rect {
    let (q, flip) = o.to_rotation_flip();
    let mirror = |r: Rect, all: (u32, u32)| Rect {
        x: all.0 - r.x - r.w,
        ..r
    };
    // 顺时针转一个直角。
    let turn = |r: Rect, all: (u32, u32)| {
        let to = Rect {
            x: all.1 - r.y - r.h,
            y: r.x,
            w: r.h,
            h: r.w,
        };
        (to, (all.1, all.0))
    };
    let (mut r, mut all) = (r, all);
    if up && flip {
        r = mirror(r, all);
    }
    for _ in 0..(if up { q } else { (4 - q) % 4 }) {
        (r, all) = turn(r, all);
    }
    if !up && flip {
        r = mirror(r, all);
    }
    r
}

/// 文件没有要换算的色彩配置。
pub fn plain(s: &dyn Session) -> bool {
    let icc = s.info().icc_profile.as_ref();
    icc.and_then(|p| Ink::profile(p)).is_none()
}

/// 已经知道是普通颜色的画面，或者颜色写在编码里的视频。
pub fn to_rgba(r: Raster, o: Orientation) -> Result<Rgba, String> {
    convert(r, o, None)
}

/// JPEG、视频的亮度加色度变成 RGB，别的不动。
fn to_rgb(mut r: Raster) -> Result<Raster, String> {
    if r.layout == PixelLayout::YCbCr {
        // JPEG 的色彩就是全范围 BT.601，借用视频那条路做色度插值。
        r.layout = PixelLayout::Yuv(YuvEncoding {
            matrix: YuvMatrix::Bt601,
            full_range: true,
            bits: 8,
            cosited_x: false,
            cosited_y: false,
            bottom_y: false,
            right_x: false,
            alpha: false,
            colour: HdrEncoding::SRGB,
        });
    }
    if matches!(r.layout, PixelLayout::Yuv(_)) {
        r = yuv::to_rgb(&r).ok_or(t!("画面数据不完整"))?;
    }
    Ok(r)
}

fn convert(r: Raster, o: Orientation, icc: Option<&Ink>) -> Result<Rgba, String> {
    let r = to_rgb(r)?;
    let (w, h) = (r.width as usize, r.height as usize);
    let first = r.planes.first().ok_or(t!("没有画面数据"))?;
    let bpp = r.layout.pixel_bytes();
    if w == 0 || h == 0 || first.data.len() < first.stride * (h - 1) + w * bpp {
        return Err(t!("画面数据不完整").into());
    }
    let mut out = vec![255u8; w * h * 4];
    let layout = r.layout;
    if layout == PixelLayout::Rgb && r.planes.len() < 3 {
        return Err(t!("画面数据不完整").into());
    }
    // 编码里已经说明了颜色的，不看配置文件。
    let ink = match layout {
        PixelLayout::Rgba16(e) if e != HdrEncoding::SRGB => Some(Ink::coded(e)),
        PixelLayout::Rgba16(_) | PixelLayout::Gray16 | PixelLayout::GrayAlpha16 => {
            Some(icc.unwrap_or_else(|| Ink::coded(HdrEncoding::SRGB)))
        }
        _ => icc,
    };
    let float = match layout {
        PixelLayout::Rgba16F(p) => {
            let (exposure, peak) = hdr::float_exposure(&r);
            Some(Float::new(p, exposure, peak))
        }
        _ => None,
    };
    let word = |s: &[u8], i: usize| u16::from_ne_bytes([s[2 * i], s[2 * i + 1]]);
    // 65535 ÷ 255 正好是 257。
    let alpha = |a: u16| ((u32::from(a) + 128) / 257) as u8;
    out.par_chunks_exact_mut(w * 4)
        .enumerate()
        .for_each(|(y, row)| {
            let line = &first.data[y * first.stride..];
            let wide = || line.chunks_exact(bpp);
            match layout {
                PixelLayout::Rgba => row.copy_from_slice(&line[..w * 4]),
                PixelLayout::Gray => {
                    for (px, &g) in row.chunks_exact_mut(4).zip(line) {
                        px[..3].fill(g);
                    }
                }
                PixelLayout::Rgb => {
                    for (c, p) in r.planes[..3].iter().enumerate() {
                        let line = &p.data[y * p.stride..];
                        for (px, &v) in row.chunks_exact_mut(4).zip(line) {
                            px[c] = v;
                        }
                    }
                }
                PixelLayout::Rgba16(_) => {
                    for (px, s) in row.chunks_exact_mut(4).zip(wide()) {
                        if let Some(i) = ink {
                            px[..3].copy_from_slice(&i.words([word(s, 0), word(s, 1), word(s, 2)]));
                        }
                        px[3] = alpha(word(s, 3));
                    }
                }
                PixelLayout::Gray16 | PixelLayout::GrayAlpha16 => {
                    for (px, s) in row.chunks_exact_mut(4).zip(wide()) {
                        if let Some(i) = ink {
                            px[..3].copy_from_slice(&i.words([word(s, 0); 3]));
                        }
                        if bpp == 4 {
                            px[3] = alpha(word(s, 1));
                        }
                    }
                }
                PixelLayout::Rgba16F(_) => {
                    for (px, s) in row.chunks_exact_mut(4).zip(wide()) {
                        if let Some(f) = &float {
                            px[..3].copy_from_slice(&f.halves([
                                word(s, 0),
                                word(s, 1),
                                word(s, 2),
                            ]));
                        }
                        let a = hdr::f16_to_f32(word(s, 3)).clamp(0.0, 1.0);
                        px[3] = (a * 255.0 + 0.5) as u8;
                    }
                }
                PixelLayout::YCbCr | PixelLayout::Yuv(_) => {}
            }
            if let Some(i) = icc
                && !layout.is_wide()
            {
                let mut last = ([0; 3], i.bytes([0; 3]));
                for px in row.chunks_exact_mut(4) {
                    let v = [px[0], px[1], px[2]];
                    // 一片同样的颜色只算一次。
                    if v != last.0 {
                        last = (v, i.bytes(v));
                    }
                    px[..3].copy_from_slice(&last.1);
                }
            }
        });
    Ok(turn(
        Rgba {
            w: w as u32,
            h: h as u32,
            data: out,
        },
        o,
    ))
}

fn turn(r: Rgba, o: Orientation) -> Rgba {
    match turned(&r.data, r.w, r.h, o) {
        (Some(data), w, h) => Rgba { w, h, data },
        _ => r,
    }
}

/// 按文件说的方向转正，四个数一格；`None` 是本来就正。
fn turned<T: Copy + Default + Send + Sync>(
    from: &[T],
    sw: u32,
    sh: u32,
    o: Orientation,
) -> (Option<Vec<T>>, u32, u32) {
    let (q, flip) = o.to_rotation_flip();
    if q == 0 && !flip {
        return (None, sw, sh);
    }
    let (w, h) = o.display_size(sw, sh);
    let (sw, sh) = (sw as usize, sh as usize);
    let mut data = vec![T::default(); from.len()];
    data.par_chunks_exact_mut(w as usize * 4)
        .enumerate()
        .for_each(|(y, row)| {
            for (x, px) in row.chunks_exact_mut(4).enumerate() {
                // 显示位置倒推存储位置：先撤销旋转，再撤销翻转。
                let (mut sx, sy) = match q {
                    0 => (x, y),
                    1 => (y, sh - 1 - x),
                    2 => (sw - 1 - x, sh - 1 - y),
                    _ => (sw - 1 - y, x),
                };
                if flip {
                    sx = sw - 1 - sx;
                }
                let i = (sy * sw + sx) * 4;
                px.copy_from_slice(&from[i..i + 4]);
            }
        });
    (Some(data), w, h)
}

/// 留着比普通屏幕的白更亮、比 sRGB 更艳的部分的画面，给开着 HDR 的显示器看。
///
/// 每个像素四个半精度浮点数，照样是 sRGB 编码，只是可以大于 1 或者小于 0；1 是普通的白。
#[derive(Clone)]
pub struct Glow {
    pub w: u32,
    pub h: u32,
    pub data: Vec<u16>,
    /// 最亮的地方是普通的白的几倍（线性的光）。
    pub most: f32,
}

fn is_bright(r: &Raster) -> bool {
    match r.layout {
        PixelLayout::Rgba16(e) | PixelLayout::Yuv(YuvEncoding { colour: e, .. }) => e.is_hdr(),
        PixelLayout::Rgba16F(_) => hdr::float_exposure(r).1 > 1.0,
        _ => false,
    }
}

/// 换一台开着 HDR 的显示器，画面会更亮。
pub fn may_glow(s: &dyn Session, r: &Raster) -> bool {
    s.has_gain_map() || is_bright(r)
}

/// `room`：屏幕最亮能到普通的白的几倍，1 是没开 HDR 但颜色比 sRGB 宽的显示器。
/// `None` 是这幅画面普通屏幕就放得下，用不着。
pub fn glow(s: &dyn Session, r: &Raster, room: f32) -> Option<Glow> {
    let info = s.info();
    let map = s
        .has_gain_map()
        .then(|| s.gain_map(&CancelToken::new()))
        .flatten()
        .filter(|g| g.map.layout == PixelLayout::Rgba);
    let icc = info.icc_profile.as_ref().and_then(|p| Ink::profile(p));
    let bright = is_bright(r) || map.is_some();
    let wide = match r.layout {
        PixelLayout::Rgba16(e) | PixelLayout::Yuv(YuvEncoding { colour: e, .. })
            if e != HdrEncoding::SRGB =>
        {
            true
        }
        _ => icc.is_some(),
    };
    // 没有更亮的余地时，HDR 的画面还是压好亮度的那张好看。
    if !(bright && room > 1.0 || wide && !bright) {
        return None;
    }
    let r = to_rgb(r.clone()).ok()?;
    let first = r.planes.first()?;
    let (w, h, bpp) = (r.width as usize, r.height as usize, r.layout.pixel_bytes());
    let whole = |stride: usize, len: usize, w: usize, h: usize, bpp: usize| {
        w > 0 && h > 0 && stride >= w * bpp && len >= stride * (h - 1) + w * bpp
    };
    if !whole(first.stride, first.data.len(), w, h, bpp) {
        return None;
    }
    let srgb = Ink::coded(HdrEncoding::SRGB);
    let ink = match r.layout {
        PixelLayout::Rgba16(e) if e != HdrEncoding::SRGB => Ink::coded(e),
        _ => icc.as_deref().unwrap_or(srgb),
    };
    let float = match r.layout {
        PixelLayout::Rgba16F(p) => {
            let (exposure, peak) = hdr::float_exposure(&r);
            Some(Float::new(p, exposure, peak))
        }
        PixelLayout::Rgba | PixelLayout::Rgba16(_) => None,
        PixelLayout::Rgb => {
            let all = r.planes.get(..3)?;
            if !all.iter().all(|p| whole(p.stride, p.data.len(), w, h, 1)) {
                return None;
            }
            None
        }
        // 灰度没有更艳的颜色。
        _ => return None,
    };
    let map = match &map {
        Some(g) => {
            let p = g.map.planes.first()?;
            let (mw, mh) = (g.map.width as usize, g.map.height as usize);
            if !whole(p.stride, p.data.len(), mw, mh, 4) {
                return None;
            }
            Some((g.params, p, mw, mh, g.params.weight(room)))
        }
        None => None,
    };
    let word = |s: &[u8], i: usize| u16::from_ne_bytes([s[2 * i], s[2 * i + 1]]);
    // 取样时落在哪两格之间。
    let tap = |i: usize, n: usize, m: usize| {
        let c = ((i as f32 + 0.5) * m as f32 / n as f32 - 0.5).clamp(0.0, (m - 1) as f32);
        let a = c as usize;
        (a, (a + 1).min(m - 1), c - a as f32)
    };
    let mut data = vec![0u16; w * h * 4];
    let (most, over) = data
        .par_chunks_exact_mut(w * 4)
        .enumerate()
        .map(|(y, row)| {
            let line = &first.data[y * first.stride..];
            let (mut most, mut over) = (0f32, 0usize);
            for (x, (px, s)) in row
                .chunks_exact_mut(4)
                .zip(line.chunks_exact(bpp))
                .enumerate()
            {
                let (mut v, a) = match (&float, r.layout) {
                    (Some(f), _) => (
                        f.light_of([word(s, 0), word(s, 1), word(s, 2)]),
                        hdr::f16_to_f32(word(s, 3)).clamp(0.0, 1.0),
                    ),
                    (_, PixelLayout::Rgb) => (
                        ink.light_of_bytes([0, 1, 2].map(|c| {
                            let p = &r.planes[c];
                            p.data[y * p.stride + x]
                        })),
                        1.0,
                    ),
                    (_, PixelLayout::Rgba) => (
                        ink.light_of_bytes([s[0], s[1], s[2]]),
                        f32::from(s[3]) / 255.0,
                    ),
                    _ => (
                        ink.light_of_words([word(s, 0), word(s, 1), word(s, 2)]),
                        f32::from(word(s, 3)) / 65535.0,
                    ),
                };
                if let Some((p, m, mw, mh, weight)) = &map {
                    let ((x0, x1, fx), (y0, y1, fy)) = (tap(x, w, *mw), tap(y, h, *mh));
                    let at = |x: usize, y: usize, c: usize| {
                        f32::from(m.data[y * m.stride + x * 4 + c]) / 255.0
                    };
                    let g = [0, 1, 2].map(|c| {
                        let top = at(x0, y0, c) * (1.0 - fx) + at(x1, y0, c) * fx;
                        let low = at(x0, y1, c) * (1.0 - fx) + at(x1, y1, c) * fx;
                        top * (1.0 - fy) + low * fy
                    });
                    v = p.apply_rgb(v, g, *weight);
                }
                let top = v[0].max(v[1]).max(v[2]);
                most = most.max(top);
                over += usize::from(top > 1.003 || v.iter().any(|c| *c < -0.003));
                for (o, c) in px.iter_mut().zip(v) {
                    *o = hdr::f32_to_f16(hdr::linear_to_srgb(c.abs()).copysign(c));
                }
                px[3] = hdr::f32_to_f16(a);
            }
            (most, over)
        })
        .reduce(|| (0.0, 0), |a, b| (a.0.max(b.0), a.1 + b.1));
    // 只有零星几个点出去一点点的，看不出来。
    if over * 10_000 < w * h {
        return None;
    }
    Some(
        Glow {
            w: w as u32,
            h: h as u32,
            data,
            most,
        }
        .turn(info.orientation),
    )
}

impl Glow {
    fn turn(self, o: Orientation) -> Glow {
        let (data, w, h) = turned(&self.data, self.w, self.h, o);
        match data {
            Some(data) => Glow { w, h, data, ..self },
            None => self,
        }
    }

    /// 缩小一半，每四格取平均。
    pub fn half(&self) -> Glow {
        let (sw, sh) = (self.w as usize, self.h as usize);
        let (w, h) = ((sw / 2).max(1), (sh / 2).max(1));
        let mut data = vec![0u16; w * h * 4];
        data.par_chunks_exact_mut(w * 4)
            .enumerate()
            .for_each(|(y, row)| {
                let at = |x: usize, y: usize| (y.min(sh - 1) * sw + x.min(sw - 1)) * 4;
                for (x, px) in row.chunks_exact_mut(4).enumerate() {
                    let four =
                        [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(dx, dy)| at(2 * x + dx, 2 * y + dy));
                    let of = |i: usize, c: usize| hdr::f16_to_f32(self.data[i + c]);
                    let solid: f32 = four.iter().map(|&i| of(i, 3)).sum();
                    for (c, p) in px[..3].iter_mut().enumerate() {
                        let sum: f32 = four.iter().map(|&i| of(i, c) * of(i, 3)).sum();
                        *p = hdr::f32_to_f16(if solid > 0.0 { sum / solid } else { 0.0 });
                    }
                    px[3] = hdr::f32_to_f16(solid / 4.0);
                }
            });
        Glow {
            w: w as u32,
            h: h as u32,
            data,
            most: self.most,
        }
    }
}

/// 超过贴图上限的画面按整数倍缩小。
pub fn within_limit(r: Rgba) -> Rgba {
    match r.w.max(r.h).div_ceil(MAX_SIDE) as usize {
        0 | 1 => r,
        k => shrink(&r, k),
    }
}

/// 化开的背景：缩到很小再反复抹匀，放大后只剩颜色。
pub fn haze(r: &Rgba) -> Rgba {
    let mut s = shrink(r, (r.w.max(r.h) as usize).div_ceil(48));
    let (w, h) = (s.w as usize, s.h as usize);
    for _ in 0..3 {
        for (n, m, step, skip) in [(w, h, 4, w * 4), (h, w, w * 4, 4)] {
            for line in 0..m {
                let old: Vec<[u8; 4]> = (0..n)
                    .map(|i| {
                        let at = line * skip + i * step;
                        [0, 1, 2, 3].map(|c| s.data[at + c])
                    })
                    .collect();
                for i in 0..n {
                    let near = &old[i.saturating_sub(4)..(i + 5).min(n)];
                    for c in 0..4 {
                        let sum: usize = near.iter().map(|p| usize::from(p[c])).sum();
                        s.data[line * skip + i * step + c] = (sum / near.len()) as u8;
                    }
                }
            }
        }
    }
    s
}

/// 缩小到 1/`k`，每块取平均。越透明的点颜色占得越少：全透明的点记着什么颜色都不该混进边缘。
pub fn shrink(r: &Rgba, k: usize) -> Rgba {
    let (w, h) = ((r.w as usize / k).max(1), (r.h as usize / k).max(1));
    let mut data = vec![0u8; w * h * 4];
    data.par_chunks_exact_mut(w * 4)
        .enumerate()
        .for_each(|(y, row)| {
            for (x, px) in row.chunks_exact_mut(4).enumerate() {
                let mut sum = [0u64; 3];
                let (mut solid, mut n) = (0u64, 0u64);
                for sy in (y * k..(y + 1) * k).take_while(|&v| v < r.h as usize) {
                    for sx in (x * k..(x + 1) * k).take_while(|&v| v < r.w as usize) {
                        let i = (sy * r.w as usize + sx) * 4;
                        let a = u64::from(r.data[i + 3]);
                        for (s, &v) in sum.iter_mut().zip(&r.data[i..i + 3]) {
                            *s += u64::from(v) * a;
                        }
                        solid += a;
                        n += 1;
                    }
                }
                for (p, s) in px.iter_mut().zip(sum) {
                    *p = ((s + solid / 2) / solid.max(1)) as u8;
                }
                px[3] = ((solid + n / 2) / n.max(1)) as u8;
            }
        });
    Rgba {
        w: w as u32,
        h: h as u32,
        data,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2×1 的画面（左红右绿）按 EXIF 方向转正。
    #[test]
    fn orientation() {
        let src = || Rgba {
            w: 2,
            h: 1,
            data: vec![255, 0, 0, 255, 0, 255, 0, 255],
        };
        let red_at = |o: u8| {
            let r = turn(src(), Orientation::from_exif(o));
            (
                r.w,
                r.h,
                r.data.chunks_exact(4).position(|p| p[0] == 255).unwrap(),
            )
        };
        assert_eq!(red_at(1), (2, 1, 0));
        assert_eq!(red_at(2), (2, 1, 1));
        assert_eq!(red_at(3), (2, 1, 1));
        // 6：顺时针转 90 度，原来的左边到了上面；8 相反。
        assert_eq!(red_at(6), (1, 2, 0));
        assert_eq!(red_at(8), (1, 2, 1));
    }

    /// 透明的地方记着的颜色不混进边缘。
    #[test]
    fn what_is_clear_does_not_colour_the_edge() {
        let r = Rgba {
            w: 2,
            h: 2,
            data: [[200, 100, 50, 255], [0; 4], [200, 100, 50, 255], [0; 4]].concat(),
        };
        assert_eq!(shrink(&r, 2).data, [200, 100, 50, 128]);
        let one = |v: f32| hdr::f32_to_f16(v);
        let solid = [one(2.0), one(1.0), one(0.5), one(1.0)];
        let g = Glow {
            w: 2,
            h: 2,
            data: [solid, [0; 4], solid, [0; 4]].concat(),
            most: 2.0,
        };
        assert_eq!(g.half().data, [one(2.0), one(1.0), one(0.5), one(0.5)]);
    }

    /// 要看得见的一块：在存着的画面里找对地方，取出来、转正以后正好是那一块。
    #[test]
    fn pieces_are_found_whatever_the_orientation() {
        let whole = Rgba {
            w: 5,
            h: 3,
            data: (0..15u8).flat_map(|i| [i, 0, 0, 255]).collect(),
        };
        let all = Rect {
            x: 0,
            y: 0,
            w: 5,
            h: 3,
        };
        for o in (1..=8).map(Orientation::from_exif) {
            let up = turn(whole.clone(), o);
            let upright = Rect {
                x: 0,
                y: 0,
                w: up.w,
                h: up.h,
            };
            let want = Rect {
                x: 1,
                y: 0,
                w: 2,
                h: 2,
            };
            let stored = placed(want, (up.w, up.h), o, false);
            assert_eq!(placed(stored, (5, 3), o, true), want, "{o:?}");
            let got = turn(cut(whole.clone(), all, stored), o);
            assert_eq!(got.data, cut(up, upright, want).data, "{o:?}");
        }
    }

    #[test]
    fn huge_images_shrink() {
        let r = within_limit(Rgba {
            w: 8194,
            h: 4,
            data: vec![7; 8194 * 4 * 4],
        });
        assert_eq!((r.w, r.h, r.data[0]), (4097, 2, 7));
    }
}
