//! What a filter does to the premultiplied pixels of a group.

use crate::Filter;

/// Widest blur, output pixels: wider ones look the same and only cost time.
const WIDEST: f64 = 400.0;

/// Whether `f` changes anything at this scale.
pub(crate) fn matters(f: &Filter, px_per_pt: f64) -> bool {
    match f {
        Filter::Blur { x, y } => x.max(*y) * px_per_pt > 0.05,
        // Without the group even an unseen shadow hides it.
        Filter::Shadow { color, alone, .. } => color[3] > 0 || *alone,
        Filter::Tones { colors, amount } => !colors.is_empty() && *amount > 0.0,
        Filter::Matrix(_) => true,
    }
}

/// How far, in output pixels, `f` carries a pixel.
pub(crate) fn reach(f: &Filter, px_per_pt: f64) -> u32 {
    let far = |blur: f64| (blur * px_per_pt).clamp(0.0, WIDEST) * 3.0;
    match f {
        Filter::Blur { x, y } => far(x.max(*y)).ceil() as u32 + 1,
        Filter::Shadow { dx, dy, blur, .. } => {
            (far(*blur) + dx.abs().max(dy.abs()) * px_per_pt).ceil() as u32 + 1
        }
        _ => 0,
    }
}

/// Puts `px` (`size` pixels, premultiplied RGBA8) through `f`; nothing when out of memory.
pub(crate) fn apply(f: &Filter, px: &mut [u8], size: (u16, u16), px_per_pt: f64) -> Option<()> {
    let (w, h) = (usize::from(size.0), usize::from(size.1));
    match f {
        Filter::Blur { x, y } => blur(px, w, h, x * px_per_pt, y * px_per_pt),
        Filter::Shadow {
            dx,
            dy,
            blur: b,
            color,
            alone,
        } => {
            let own = copy(px)?;
            shade(px, *color);
            blur(px, w, h, b * px_per_pt, b * px_per_pt)?;
            let (dx, dy) = (
                (dx * px_per_pt).round() as i64,
                (dy * px_per_pt).round() as i64,
            );
            let cast = copy(px)?;
            for y in 0..h {
                for x in 0..w {
                    let (sx, sy) = (x as i64 - dx, y as i64 - dy);
                    let under = if sx >= 0 && sy >= 0 && sx < w as i64 && sy < h as i64 {
                        let i = (sy as usize * w + sx as usize) * 4;
                        [cast[i], cast[i + 1], cast[i + 2], cast[i + 3]]
                    } else {
                        [0; 4]
                    };
                    let i = (y * w + x) * 4;
                    let left = if *alone {
                        255
                    } else {
                        255 - u32::from(own[i + 3])
                    };
                    for c in 0..4 {
                        let top = if *alone { 0 } else { u32::from(own[i + c]) };
                        px[i + c] = (top + (u32::from(under[c]) * left + 127) / 255).min(255) as u8;
                    }
                }
            }
            Some(())
        }
        Filter::Tones { colors, amount } => {
            let table = tones(colors);
            let k = f32::clamp(*amount, 0.0, 1.0);
            for p in px.as_chunks_mut::<4>().0 {
                if p[3] == 0 {
                    continue;
                }
                let bright = u32::from(p[0]) * 54 + u32::from(p[1]) * 183 + u32::from(p[2]) * 19;
                let bright = (bright * 255 / (256 * u32::from(p[3]))).min(255) as usize;
                let t = table[bright];
                let a = f32::from(p[3]) / 255.0;
                // The new colour's own opacity counts too.
                let own = f32::from(t[3]) / 255.0 * k;
                for c in 0..3 {
                    let new = f32::from(t[c]) * a;
                    p[c] = (f32::from(p[c]) * (1.0 - own) + new * own).round() as u8;
                }
            }
            Some(())
        }
        Filter::Matrix(m) => {
            for p in px.as_chunks_mut::<4>().0 {
                let a = f32::from(p[3]) / 255.0;
                let v = if a > 0.0 {
                    [0, 1, 2].map(|c| f32::from(p[c]) / 255.0 / a)
                } else {
                    [0.0; 3]
                };
                let row = |r: usize| {
                    let m = &m[r * 5..r * 5 + 5];
                    (m[0] * v[0] + m[1] * v[1] + m[2] * v[2] + m[3] * a + m[4]).clamp(0.0, 1.0)
                };
                let out = row(3);
                for (c, x) in p.iter_mut().take(3).enumerate() {
                    *x = (row(c) * out * 255.0).round() as u8;
                }
                p[3] = (out * 255.0).round() as u8;
            }
            Some(())
        }
    }
}

fn copy(px: &[u8]) -> Option<Vec<u8>> {
    let mut v = Vec::new();
    v.try_reserve_exact(px.len()).ok()?;
    v.extend_from_slice(px);
    Some(v)
}

/// Everything in one colour, as opaque as it was.
fn shade(px: &mut [u8], c: [u8; 4]) {
    for p in px.as_chunks_mut::<4>().0 {
        let a = (u32::from(p[3]) * u32::from(c[3]) + 127) / 255;
        for i in 0..3 {
            p[i] = ((u32::from(c[i]) * a + 127) / 255) as u8;
        }
        p[3] = a as u8;
    }
}

/// The colour of each brightness.
fn tones(colors: &[[u8; 4]]) -> Vec<[u8; 4]> {
    (0..256usize)
        .map(|i| {
            let last = colors.len() - 1;
            if last == 0 {
                return colors[0];
            }
            let at = i as f32 / 255.0 * last as f32;
            let k = (at as usize).min(last - 1);
            let f = at - k as f32;
            let (a, b) = (colors[k], colors[k + 1]);
            [0, 1, 2, 3].map(|c| (f32::from(a[c]) * (1.0 - f) + f32::from(b[c]) * f).round() as u8)
        })
        .collect()
}

/// Three running means one after the other, as close to the bell curve as an eye can tell.
fn blur(px: &mut [u8], w: usize, h: usize, x: f64, y: f64) -> Option<()> {
    let (x, y) = (x.clamp(0.0, WIDEST), y.clamp(0.0, WIDEST));
    let mut line = Vec::new();
    line.try_reserve_exact(w.max(h)).ok()?;
    if x > 0.05 {
        let means = widths(x);
        for row in px.chunks_exact_mut(w * 4) {
            let row = row.as_chunks_mut::<4>().0;
            for &r in &means {
                line.clear();
                line.extend_from_slice(row);
                mean(&line, r, |i, v| row[i] = v);
            }
        }
    }
    if y > 0.05 {
        let means = widths(y);
        let px = px.as_chunks_mut::<4>().0;
        for c in 0..w {
            for &r in &means {
                line.clear();
                line.extend(px[c..].iter().step_by(w).copied());
                mean(&line, r, |i, v| px[c + i * w] = v);
            }
        }
    }
    Some(())
}

/// The reach to each side of three means that together spread as widely as `sd`; fractions
/// weigh the outermost pixel.
fn widths(sd: f64) -> [f64; 3] {
    let want = sd * sd / 3.0;
    // A mean over n whole pixels to each side varies by n(n + 1)/3.
    let n = (((12.0 * want + 1.0).sqrt() - 1.0) / 2.0).floor();
    let all = n * (n + 1.0) * (2.0 * n + 1.0) / 3.0;
    let next = (n + 1.0) * (n + 1.0);
    let part = (want * (2.0 * n + 1.0) - all) / (2.0 * (next - want));
    [n + part.clamp(0.0, 1.0); 3]
}

/// The mean over `reach` pixels to each side of every one in `line`; nothing lies beyond.
fn mean(line: &[[u8; 4]], reach: f64, mut put: impl FnMut(usize, [u8; 4])) {
    let n = line.len();
    let whole = reach.floor() as usize;
    let part = (reach - reach.floor()) as f32;
    let one = 1.0 / (2.0 * reach as f32 + 1.0);
    let at = |i: isize| -> [i32; 4] {
        usize::try_from(i)
            .ok()
            .and_then(|i| line.get(i))
            .map_or([0; 4], |p| p.map(i32::from))
    };
    let mut sum = [0i32; 4];
    for p in line.iter().take(whole + 1) {
        for c in 0..4 {
            sum[c] += i32::from(p[c]);
        }
    }
    for i in 0..n {
        let (l, r) = (
            at(i as isize - whole as isize - 1),
            at(i as isize + whole as isize + 1),
        );
        let mut v = [0u8; 4];
        for c in 0..4 {
            v[c] = ((sum[c] as f32 + (l[c] + r[c]) as f32 * part) * one).round() as u8;
        }
        put(i, v);
        let gone = at(i as isize - whole as isize);
        for c in 0..4 {
            sum[c] += r[c] - gone[c];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A dot spreads by the asked deviation and keeps its weight.
    #[test]
    fn blurs_like_the_bell_curve() {
        for sd in [0.7, 2.0, 5.5] {
            let (w, h) = (81usize, 41usize);
            let mut px = vec![0u8; w * h * 4];
            for y in 0..h {
                let i = (y * w + 40) * 4;
                px[i..i + 4].fill(255);
            }
            blur(&mut px, w, h, sd, 0.0).unwrap();
            let row: Vec<f64> = (0..w).map(|x| f64::from(px[(20 * w + x) * 4])).collect();
            let sum: f64 = row.iter().sum();
            assert!((sum - 255.0).abs() < 14.0, "{sd}: {sum}");
            let var: f64 = row
                .iter()
                .enumerate()
                .map(|(x, v)| (x as f64 - 40.0).powi(2) * v)
                .sum::<f64>()
                / sum;
            assert!((var.sqrt() - sd).abs() < 0.1 * sd, "{sd}: {}", var.sqrt());
        }
    }

    #[test]
    fn tones_follow_the_brightness() {
        let f = Filter::Tones {
            colors: vec![[255, 0, 0, 255], [0, 0, 255, 255]],
            amount: 1.0,
        };
        let mut px = vec![
            0, 0, 0, 255, 255, 255, 255, 255, 128, 128, 128, 128, 0, 0, 0, 0,
        ];
        apply(&f, &mut px, (4, 1), 1.0).unwrap();
        assert_eq!(&px[..8], &[255, 0, 0, 255, 0, 0, 255, 255]);
        // Half opaque white is white still.
        assert!(px[10] > 120 && px[8] < 8 && px[11] == 128, "{px:?}");
        assert_eq!(&px[12..], &[0; 4]);
    }

    #[test]
    fn a_matrix_turns_colours() {
        let mut m = [0.0f32; 20];
        // Red to green, opacity halved.
        m[5] = 1.0;
        m[18] = 0.5;
        let mut px = vec![200, 0, 0, 255];
        apply(&Filter::Matrix(Box::new(m)), &mut px, (1, 1), 1.0).unwrap();
        assert_eq!(px, vec![0, 100, 0, 128]);
    }
}
