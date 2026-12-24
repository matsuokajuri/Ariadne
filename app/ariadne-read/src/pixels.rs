//! 把后端解出来的画面变成 8 位 RGBA（按方向转正），给静态图和少见的视频格式用。

use rayon::prelude::*;
use specular_core::{
    CancelToken, HdrEncoding, Orientation, PixelLayout, Raster, Source, YuvEncoding, YuvMatrix,
    hdr, yuv,
};
use specular_decode::DecodeRequest;

/// 显卡贴图的边长上限。
pub const MAX_SIDE: u32 = 8192;

/// HDR 内容没有标明时按 1000 尼特峰值压到普通屏幕（单位：参考白 203 尼特）。
const PEAK: f32 = 1000.0 / 203.0;

/// 文档里夹的图片能解多大（像素）。
const MOST: u64 = 100_000_000;

/// 解出文档里夹着的一张图，什么格式都行；`None` 是认不出或太大。
pub fn decode(bytes: &[u8]) -> Option<specular_drawpage::Image> {
    decode_named("picture", bytes)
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
    to_rgba(r, i.orientation).ok()
}

pub struct Rgba {
    pub w: u32,
    pub h: u32,
    pub data: Vec<u8>,
}

pub fn to_rgba(mut r: Raster, o: Orientation) -> Result<Rgba, String> {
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
        r = yuv::to_rgb(&r).ok_or("画面数据不完整")?;
    }
    let (w, h) = (r.width as usize, r.height as usize);
    let first = r.planes.first().ok_or("没有画面数据")?;
    let bpp = r.layout.pixel_bytes();
    if w == 0 || h == 0 || first.data.len() < first.stride * (h - 1) + w * bpp {
        return Err("画面数据不完整".into());
    }
    let mut out = vec![255u8; w * h * 4];
    let layout = r.layout;
    if layout == PixelLayout::Rgb && r.planes.len() < 3 {
        return Err("画面数据不完整".into());
    }
    out.par_chunks_exact_mut(w * 4)
        .enumerate()
        .for_each(|(y, row)| {
            let line = &first.data[y * first.stride..];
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
                _ => {
                    for (px, src) in row.chunks_exact_mut(4).zip(line.chunks_exact(bpp)) {
                        px.copy_from_slice(&hdr::wide_to_srgb8(layout, src, PEAK));
                    }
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
    let (q, flip) = o.to_rotation_flip();
    if q == 0 && !flip {
        return r;
    }
    let (sw, sh) = (r.w as usize, r.h as usize);
    let (w, h) = o.display_size(r.w, r.h);
    let mut data = vec![0u8; r.data.len()];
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
                px.copy_from_slice(&r.data[i..i + 4]);
            }
        });
    Rgba { w, h, data }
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

/// 缩小到 1/`k`，每块取平均。
pub fn shrink(r: &Rgba, k: usize) -> Rgba {
    let (w, h) = ((r.w as usize / k).max(1), (r.h as usize / k).max(1));
    let mut data = vec![0u8; w * h * 4];
    data.par_chunks_exact_mut(w * 4)
        .enumerate()
        .for_each(|(y, row)| {
            for (x, px) in row.chunks_exact_mut(4).enumerate() {
                let mut sum = [0u32; 4];
                let mut n = 0;
                for sy in (y * k..(y + 1) * k).take_while(|&v| v < r.h as usize) {
                    for sx in (x * k..(x + 1) * k).take_while(|&v| v < r.w as usize) {
                        let i = (sy * r.w as usize + sx) * 4;
                        for (s, &v) in sum.iter_mut().zip(&r.data[i..i + 4]) {
                            *s += u32::from(v);
                        }
                        n += 1;
                    }
                }
                for (p, s) in px.iter_mut().zip(sum) {
                    *p = (s / n.max(1)) as u8;
                }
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
