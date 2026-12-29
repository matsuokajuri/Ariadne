//! 查找表画出来的样子：一张试片套用前后各是什么颜色，灰阶走的是什么曲线。

use ariadne_lang::t;

use super::lut::Look;
use super::{EDGE, INKS, Line, Sheet, WIDE, byte};

/// 试片多大。
const W: usize = 440;
const H: usize = 300;

/// 标准色卡的二十四格（sRGB）。
const CARD: [[u8; 3]; 24] = [
    [115, 82, 68],
    [194, 150, 130],
    [98, 122, 157],
    [87, 108, 67],
    [133, 128, 177],
    [103, 189, 170],
    [214, 126, 44],
    [80, 91, 166],
    [193, 90, 99],
    [94, 60, 108],
    [157, 188, 64],
    [224, 163, 46],
    [56, 61, 150],
    [70, 148, 73],
    [175, 54, 60],
    [231, 199, 31],
    [187, 86, 149],
    [8, 133, 161],
    [243, 243, 242],
    [200, 200, 200],
    [160, 160, 160],
    [122, 122, 121],
    [85, 85, 85],
    [52, 52, 52],
];

/// 试片上的一点：上面是各种颜色从白到黑，中间是灰阶，下面是色卡。
fn test(x: usize, y: usize) -> [f32; 3] {
    let u = x as f32 / (W - 1) as f32;
    if y < 130 {
        let hue = u * 6.0;
        let pure = [0.0f32, 4.0, 2.0].map(|k| {
            let d = (hue + k) % 6.0;
            ((d - 3.0).abs() - 1.0).clamp(0.0, 1.0)
        });
        let v = y as f32 / 129.0;
        return pure.map(|c| {
            if v < 0.5 {
                1.0 + (c - 1.0) * v * 2.0
            } else {
                c * (1.0 - v) * 2.0
            }
        });
    }
    if y < 160 {
        return [u; 3];
    }
    let (col, row) = (x * 12 / W, (y - 160) * 2 / (H - 160));
    CARD[(row * 12 + col).min(23)].map(|c| f32::from(c) / 255.0)
}

pub fn draw(looks: &[Look], name: &str) -> Option<Sheet> {
    let first = looks.first()?;
    let title = if looks.len() == 1 && !first.title.is_empty() {
        &first.title
    } else {
        name
    };
    let mut s = Sheet::new(title);
    for l in looks {
        if looks.len() > 1 {
            s.y += 40.0;
            let y = s.y;
            s.text(EDGE, y, 19.0, "#222", "font-weight=\"600\"", &l.title);
        }
        for (k, v) in &l.rows {
            s.row(k, v);
        }
        s.y += 36.0;
        let (y, right) = (s.y, WIDE / 2.0 + 20.0);
        s.head(EDGE, y, t!("应用前"));
        s.head(right, y, t!("应用后"));
        let mut before = Vec::with_capacity(W * H * 3);
        let mut after = Vec::with_capacity(W * H * 3);
        for y in 0..H {
            for x in 0..W {
                let c = test(x, y);
                before.extend(c.map(byte));
                after.extend(l.eval(c).map(byte));
            }
        }
        let size = (W as u32, H as u32);
        let at = |x: f64| [x, y + 12.0, W as f64, H as f64];
        s.image(at(EDGE), size, &before, "");
        s.image(at(right), size, &after, "");
        s.y += 12.0 + H as f64 + 36.0;
        let y = s.y;
        s.head(EDGE, y, t!("灰阶曲线"));
        let lines: Vec<Line> = (0..3)
            .map(|c| Line {
                color: INKS[c],
                points: (0..=256)
                    .map(|i| {
                        let v = i as f32 / 256.0;
                        [f64::from(v), f64::from(l.eval([v; 3])[c])]
                    })
                    .collect(),
            })
            .collect();
        s.chart([EDGE, y + 12.0, W as f64, W as f64 * 0.75], &lines, true);
        s.y += 12.0 + W as f64 * 0.75;
    }
    Some(s)
}
