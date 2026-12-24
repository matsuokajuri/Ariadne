//! 换纸色：照原样、米色、夜间。
//!
//! 夜间把明暗倒过来，颜色还是那个颜色。照片不倒，不然成了底片；
//! 白底黑线的图和扫描的字，跟着纸一起倒。

use crate::pixels::Rgba;

const CREAM: [u8; 3] = [0xfa, 0xf2, 0xe0];
pub const NIGHT: [u8; 3] = [0x1c, 0x1d, 0x20];
pub const NIGHT_INK: [u8; 3] = [0xd6, 0xd9, 0xde];
/// 夜间的彩色字至少这么亮。
const CLEAR: i32 = 130;

/// 纸和墨的颜色；`None` 是照原样。
pub fn colours(tone: u8) -> Option<([u8; 3], [u8; 3])> {
    match tone {
        1 => Some((CREAM, [0, 0, 0])),
        2 => Some((NIGHT, NIGHT_INK)),
        _ => None,
    }
}

/// 一页的一块，占整页的几分之几：左、上、右、下。
pub type Area = [f32; 4];

/// 一页里夜间也照原样的地方。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Keep(Vec<Area>);

impl Keep {
    /// `page` 是整页，多小都行；`pictures` 是页里图的位置，不知道的给空的。
    pub fn of(page: &Rgba, pictures: &[Area]) -> Keep {
        let mut own: Vec<Area> = pictures.to_vec();
        own.retain(|a| (a[2] - a[0]) * (a[3] - a[1]) > 0.0004 && is_photo(page, *a));
        // 不知道哪儿是图的，整页看：大半是图就都不倒。
        if pictures.is_empty() && is_picture_page(page) {
            own.push([0.0, 0.0, 1.0, 1.0]);
        }
        Keep(own)
    }

    /// 图 `r` 是一页的 `part` 这一块，第 `y` 行里有哪些像素照原样，从左到右。
    fn spans(&self, r: &Rgba, part: Area, y: u32) -> Vec<(usize, usize)> {
        let wide = part[2] - part[0];
        let at = part[1] + (y as f32 + 0.5) / r.h as f32 * (part[3] - part[1]);
        let mut v: Vec<(usize, usize)> = self
            .0
            .iter()
            .filter(|a| a[1] <= at && at < a[3])
            .map(|a| {
                let x = |f: f32| ((f - part[0]) / wide * r.w as f32).round().max(0.0) as usize;
                (x(a[0]), x(a[2]).min(r.w as usize))
            })
            .filter(|(a, b)| a < b)
            .collect();
        v.sort_unstable();
        v
    }
}

fn pale(p: &[u8]) -> bool {
    p[..3].iter().all(|c| *c > 224)
}

fn is_picture_page(r: &Rgba) -> bool {
    let sample = r.data.chunks_exact(4).step_by(61);
    let all = sample.len();
    sample.filter(|p| pale(p)).count() * 5 < all * 2
}

/// 这一块是照片（或者别的满是颜色的画），不是白底上的线条和字。
fn is_photo(r: &Rgba, a: Area) -> bool {
    let px = |f: f32, n: u32| ((f * n as f32) as i64).clamp(0, i64::from(n)) as usize;
    let (x0, x1) = (px(a[0], r.w), px(a[2], r.w));
    let (y0, y1) = (px(a[1], r.h), px(a[3], r.h));
    let step = |n: usize| (n / 64).max(1);
    // 整页扫描的旧书，纸是黄的。
    let scan = (a[2] - a[0]) * (a[3] - a[1]) > 0.8;
    let light_enough = |p: &[u8]| pale(p) || scan && p[..3].iter().all(|c| *c > 150);
    let (mut all, mut light, mut soft) = (0u32, 0u32, 0u32);
    for y in (y0..y1).step_by(step(y1 - y0)) {
        for x in (x0..x1).step_by(step(x1 - x0)) {
            let i = (y * r.w as usize + x) * 4;
            let Some(p) = r.data.get(i..i + 3) else {
                continue;
            };
            all += 1;
            let (max, min) = (p[0].max(p[1]).max(p[2]), p[0].min(p[1]).min(p[2]));
            if light_enough(p) {
                light += 1;
            } else if max - min > 40 || (80..200).contains(&max) {
                // 有颜色，或者不深不浅。
                soft += 1;
            }
        }
    }
    let dark = all - light;
    // 白的占一半以上，剩下的多半是黑的：线条和字。
    all > 0 && !(light * 2 >= all && soft * 2 < dark.max(1))
}

/// 给一页的 `part` 这一块换纸色。
pub fn tint(r: &mut Rgba, tone: u8, keep: &Keep, part: Area) {
    let wide = r.w as usize * 4;
    match tone {
        1 => {
            for p in r.data.chunks_exact_mut(4) {
                for (c, k) in p.iter_mut().zip(CREAM) {
                    *c = (u32::from(*c) * u32::from(k) / 255) as u8;
                }
            }
        }
        2 if wide > 0 => {
            for y in 0..r.h {
                let spans = keep.spans(r, part, y);
                let Some(row) = r.data.get_mut(y as usize * wide..(y as usize + 1) * wide) else {
                    return;
                };
                let mut from = 0;
                for (a, b) in spans {
                    if a > from {
                        turn(&mut row[from * 4..a * 4]);
                    }
                    from = from.max(b);
                }
                turn(&mut row[(from * 4).min(wide)..]);
            }
        }
        _ => {}
    }
}

fn turn(row: &mut [u8]) {
    for p in row.chunks_exact_mut(4) {
        let (max, min) = (p[0].max(p[1]).max(p[2]), p[0].min(p[1]).min(p[2]));
        let k = 255 - i32::from(max) - i32::from(min);
        let turn = |c: u8| (k + i32::from(c)).clamp(0, 255);
        // 纯蓝倒过来还是纯蓝，在深色底上看不清：眼睛觉得暗的，提亮到看得清。
        let up = if max == min {
            0
        } else {
            let light = |[r, g, b]: [i32; 3]| (r * 54 + g * 183 + b * 19) >> 8;
            let was = light([p[0], p[1], p[2]].map(i32::from));
            let now = light([p[0], p[1], p[2]].map(turn));
            (((255 - was).min(CLEAR) - now) * 256 / (256 - now)).max(0)
        };
        for (i, c) in p[..3].iter_mut().enumerate() {
            let v = turn(*c);
            let v = v + (((255 - v) * up) >> 8);
            let (a, b) = (i32::from(NIGHT[i]), i32::from(NIGHT_INK[i]));
            *c = (a + v * (b - a) / 255) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHOLE: Area = [0.0, 0.0, 1.0, 1.0];

    fn paper(w: u32, h: u32) -> Rgba {
        let data = vec![255; (w * h * 4) as usize];
        Rgba { w, h, data }
    }

    fn night(mut r: Rgba, pictures: &[Area]) -> Vec<u8> {
        let keep = Keep::of(&r, pictures);
        tint(&mut r, 2, &keep, WHOLE);
        r.data
    }

    #[test]
    fn night_turns_paper_dark_but_keeps_the_hue() {
        // 一页白纸，上面有一点黑字、红字和纯蓝的链接。
        let mut r = paper(20, 20);
        r.data[..4].copy_from_slice(&[0, 0, 0, 255]);
        r.data[4..8].copy_from_slice(&[200, 0, 0, 255]);
        r.data[12..16].copy_from_slice(&[0, 0, 255, 255]);
        let d = night(r, &[]);
        assert_eq!(d[8..11], NIGHT);
        assert_eq!(d[..3], NIGHT_INK);
        // 绿和蓝只差夜间的纸和墨自己偏的那一点。
        let lean = NIGHT_INK[2].abs_diff(NIGHT_INK[1]);
        assert!(
            d[4] > d[5] + 100 && d[5].abs_diff(d[6]) <= lean,
            "红字还是红的：{:?}",
            &d[4..7]
        );
        assert!(
            d[12] > 100 && d[14] > d[12] + 60,
            "蓝字看得清：{:?}",
            &d[12..15]
        );
    }

    #[test]
    fn photos_stay_as_they_are() {
        // 整页是照片，不知道图在哪儿。
        let mut r = paper(20, 20);
        r.data
            .chunks_exact_mut(4)
            .for_each(|p| p.copy_from_slice(&[90, 120, 60, 255]));
        assert_eq!(night(r.clone(), &[]), r.data);
        // 一页字里右下角有一张照片：只有它不动。
        let mut r = paper(100, 100);
        for y in 50..100 {
            for x in 50..100 {
                r.data[(y * 100 + x) * 4..][..3].copy_from_slice(&[90, 120, 60]);
            }
        }
        let d = night(r.clone(), &[[0.5, 0.5, 1.0, 1.0]]);
        assert_eq!(d[..3], NIGHT);
        assert_eq!(d[(75 * 100 + 75) * 4..][..3], [90, 120, 60]);
        // 只画放大了的右下角，也一样。
        let keep = Keep::of(&r, &[[0.5, 0.5, 1.0, 1.0]]);
        let mut part = paper(10, 10);
        tint(&mut part, 2, &keep, [0.45, 0.45, 0.55, 0.55]);
        assert_eq!(part.data[..3], NIGHT);
        assert_eq!(part.data[99 * 4..][..3], [255, 255, 255]);
        // 白底黑线的图跟着纸一起倒。
        let mut r = paper(100, 100);
        for x in 0..100 {
            r.data[(75 * 100 + x) * 4..][..3].copy_from_slice(&[0, 0, 0]);
        }
        let d = night(r, &[[0.0, 0.5, 1.0, 1.0]]);
        assert_eq!(d[(60 * 100 + 5) * 4..][..3], NIGHT);
    }
}
