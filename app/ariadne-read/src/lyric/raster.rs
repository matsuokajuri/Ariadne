//! 把一块字变成显卡要的图：字本身（和一层比一层虚的几张）、描边、影子、光。
//! 照搬自 Lyriplume 的 `LetterPictures` 和 `LetterRaster`。

use specular_drawpage::kurbo::{Affine, BezPath, Rect};

use super::{Piece, RUBY_STROKE, pen};
use crate::ass::ink;

/// 一张图，或者上下接着的几张。
#[derive(Clone, Debug)]
pub struct Picture {
    /// 第一张盖住的地方，和字一个坐标。
    pub place: Rect,
    pub w: usize,
    /// 一张多高。
    pub h: usize,
    pub levels: usize,
    /// 一个单位多少格。
    pub density: f64,
    /// 一格几个字节：1 是深浅，2 是远近两层光各自的深浅。
    pub bytes: usize,
    pub data: Vec<u8>,
}

/// 哪一块地方、多细。
#[derive(Clone, Copy)]
struct Grid {
    place: Rect,
    w: usize,
    h: usize,
    density: f64,
}

impl Grid {
    /// 盖住 `bounds` 和四周的 `room`。`step`：左上角落在这么大的格子上，
    /// 停着不动时正好对准屏幕的像素，笔画最清楚。
    fn of(bounds: Rect, room: f64, density: f64, step: f64) -> Grid {
        let b = bounds.inflate(room + 1.0 / density, room + 1.0 / density);
        let snap = |v: f64| (v / step).floor() * step;
        let (x, y) = (snap(b.x0), snap(b.y0));
        let cells = |v: f64| (v * density - 1e-6).ceil().max(1.0);
        let (w, h) = (cells(b.x1 - x), cells(b.y1 - y));
        Grid {
            place: Rect::new(x, y, x + w / density, y + h / density),
            w: w as usize,
            h: h as usize,
            density,
        }
    }

    /// 每格盖住了多少，0 到 1。
    fn cover(&self, paths: &[&BezPath]) -> Vec<f32> {
        let to = Affine::scale(self.density) * Affine::translate((-self.place.x0, -self.place.y0));
        let mut all = vec![0.0f32; self.w * self.h];
        for p in paths.iter().filter(|p| !p.elements().is_empty()) {
            let room = [0, 0, self.w as i32, self.h as i32];
            let Some(m) = ink::fill(&(to * *p), room) else {
                continue;
            };
            for (y, line) in m.a.chunks_exact(m.w).enumerate() {
                let row = &mut all[(m.y as usize + y) * self.w + m.x as usize..][..m.w];
                for (o, v) in row.iter_mut().zip(line) {
                    let v = f32::from(*v) / 255.0;
                    // 先后画上去的。
                    *o += (1.0 - *o) * v;
                }
            }
        }
        all
    }

    fn picture(&self, data: Vec<u8>, levels: usize, bytes: usize) -> Picture {
        Picture {
            place: self.place,
            w: self.w,
            h: self.h,
            levels,
            density: self.density,
            bytes,
            data,
        }
    }
}

impl Piece {
    /// 字本身。`soft`：虚到头时的标准差（一个单位是一个逻辑像素），和分几张虚下去。
    /// `pixel`：屏幕上一个像素有多大。
    pub fn fill(&self, density: f64, pixel: f64, soft: Option<(f64, usize)>) -> Picture {
        self.draw(&[&self.letters, &self.ruby], 0.0, density, pixel, soft)
    }

    /// 描边，一半在字里面，一半在外面。`round`：拐角是圆的。
    pub fn edge(
        &self,
        thick: f64,
        round: bool,
        density: f64,
        pixel: f64,
        soft: Option<(f64, usize)>,
    ) -> Picture {
        let (ruby, text) = self.edges(thick, round);
        self.draw(&[&ruby, &text], thick, density, pixel, soft)
    }

    /// 影子，`blur` 是虚的半径。
    pub fn shadow(&self, thick: f64, blur: f64, density: f64, pixel: f64) -> Picture {
        let g = Grid::of(self.bounds, thick + blur, density, pixel);
        let (ruby, text) = self.edges(thick, false);
        let own = [&self.letters, &self.ruby, &ruby, &text];
        let all = g.cover(if thick > 0.0 { &own } else { &own[..2] });
        g.picture(bytes(&spread(all, g.w, blur * density)), 1, 1)
    }

    /// 字周围的光：远的一圈和近的一圈，颜色画的时候再上。
    pub fn haze(&self, far: f64, thick: f64, near: f64, density: f64) -> Picture {
        let g = Grid::of(self.bounds, far + thick, density, 1.0 / density);
        let own = [&self.letters, &self.ruby];
        let edges = own.map(|p| pen(p, thick, false));
        let wide = g.cover(&[own[0], own[1], &edges[0], &edges[1]]);
        let far = spread(wide, g.w, far * density);
        let near = spread(g.cover(&own), g.w, near * density);
        let both = far
            .iter()
            .zip(&near)
            .flat_map(|(a, b)| [byte(*a), byte(*b)]);
        g.picture(both.collect(), 1, 2)
    }

    fn edges(&self, thick: f64, round: bool) -> (BezPath, BezPath) {
        if thick <= 0.0 {
            return Default::default();
        }
        (
            pen(&self.ruby, thick * RUBY_STROKE, round),
            pen(&self.letters, thick, round),
        )
    }

    fn draw(
        &self,
        paths: &[&BezPath],
        thick: f64,
        density: f64,
        pixel: f64,
        soft: Option<(f64, usize)>,
    ) -> Picture {
        let radius = soft.map_or(0.0, |s| s.0);
        let g = Grid::of(self.bounds, thick + 3.0 * radius, density, pixel);
        let cover = g.cover(paths);
        let mut data = bytes(&cover);
        let Some((_, levels)) = soft else {
            return g.picture(data, 1, 1);
        };
        // 九个点的平均：最虚时各占三分之一。点和点至少隔屏幕上的一个像素。
        let radius = radius * density;
        let distance = (radius / (2.0f64 / 3.0).sqrt()).max(pixel * density);
        let most = radius * radius / (2.0 * distance * distance);
        for i in 1..levels {
            let share = (most * i as f64 / (levels - 1) as f64) as f32;
            data.extend(bytes(&nine(&cover, g.w, distance, share)));
        }
        g.picture(data, levels, 1)
    }
}

fn byte(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

fn bytes(v: &[f32]) -> Vec<u8> {
    v.iter().map(|v| byte(*v)).collect()
}

fn add(to: &mut [f32], from: &[f32], weight: f32) {
    for (o, v) in to.iter_mut().zip(from) {
        *o += v * weight;
    }
}

/// 和 WPF 一样的高斯模糊，`radius` 以格计，标准差是它的三分之一。
fn spread(cover: Vec<f32>, w: usize, radius: f64) -> Vec<f32> {
    let reach = radius.round_ties_even() as usize;
    if reach < 1 {
        return cover;
    }
    let s = radius / 3.0;
    let weight = |d: usize| (-((d * d) as f64) / (2.0 * s * s)).exp();
    let total: f64 = weight(0) + 2.0 * (1..=reach).map(weight).sum::<f64>();
    let weights: Vec<f32> = (0..=reach).map(|d| (weight(d) / total) as f32).collect();
    let h = cover.len() / w;
    let mut across = vec![0.0; cover.len()];
    for (to, from) in across.chunks_exact_mut(w).zip(cover.chunks_exact(w)) {
        add(to, from, weights[0]);
        for (d, k) in weights
            .iter()
            .enumerate()
            .skip(1)
            .take_while(|(d, _)| *d < w)
        {
            add(&mut to[d..], &from[..w - d], *k);
            add(&mut to[..w - d], &from[d..], *k);
        }
    }
    let mut all = vec![0.0; cover.len()];
    for (y, to) in all.chunks_exact_mut(w).enumerate() {
        for from in y.saturating_sub(reach)..=(y + reach).min(h - 1) {
            add(to, &across[from * w..][..w], weights[from.abs_diff(y)]);
        }
    }
    all
}

/// 每格和它横竖隔着 `distance` 格的邻居平均，邻居各占 `share`。
fn nine(cover: &[f32], w: usize, distance: f64, share: f32) -> Vec<f32> {
    let near = distance as usize;
    let rest = (distance - near as f64) as f32;
    // 落在两格中间的，按远近取两格的平均。
    let steps = [(near, share * (1.0 - rest)), (near + 1, share * rest)];
    let steps = steps.iter().filter(|s| s.1 > 0.0);
    let h = cover.len() / w;
    let mut across = vec![0.0; cover.len()];
    for (to, from) in across.chunks_exact_mut(w).zip(cover.chunks_exact(w)) {
        add(to, from, 1.0 - 2.0 * share);
        for (d, k) in steps.clone().filter(|s| s.0 < w) {
            add(&mut to[*d..], &from[..w - d], *k);
            add(&mut to[..w - d], &from[*d..], *k);
        }
    }
    let mut all = vec![0.0; cover.len()];
    for (y, to) in all.chunks_exact_mut(w).enumerate() {
        add(to, &across[y * w..][..w], 1.0 - 2.0 * share);
        for (d, k) in steps.clone() {
            if y >= *d {
                add(to, &across[(y - d) * w..][..w], *k);
            }
            if y + d < h {
                add(to, &across[(y + d) * w..][..w], *k);
            }
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sum(v: &[f32]) -> f32 {
        v.iter().sum()
    }

    #[test]
    fn blurs_keep_the_ink() {
        let (w, h) = (60, 50);
        let mut dot = vec![0.0; w * h];
        for y in 20..30 {
            dot[y * w + 25..y * w + 35].fill(1.0);
        }
        for radius in [2.0, 5.4, 12.0] {
            let s = spread(dot.clone(), w, radius);
            assert!((sum(&s) - 100.0).abs() < 0.1, "{radius}");
            // 左右、上下都对称。
            assert!((s[25 * w + 20] - s[25 * w + 39]).abs() < 1e-5);
            assert!((s[15 * w + 30] - s[34 * w + 30]).abs() < 1e-5);
        }
        for distance in [1.0, 1.4, 2.5] {
            let s = nine(&dot, w, distance, 1.0 / 3.0);
            assert!((sum(&s) - 100.0).abs() < 0.1, "{distance}");
        }
        assert_eq!(nine(&dot, w, 1.0, 0.0), dot);
    }

    #[test]
    fn pictures_line_up_with_the_screen() {
        let pixel = 1.0 / 1.5;
        let g = Grid::of(Rect::new(3.3, 4.7, 30.1, 20.2), 2.0, 3.0, pixel);
        for v in [g.place.x0, g.place.y0] {
            assert!((v / pixel - (v / pixel).round()).abs() < 1e-9);
        }
        assert!(g.place.x0 <= 1.0 && g.place.x1 >= 32.1);
        assert_eq!(g.w as f64, (g.place.width() * 3.0).round());
    }
}
