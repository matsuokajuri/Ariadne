//! 从一摞灰度图里取出表面：每个有里有外的小方块放一个点，相邻的点连成面（surface nets）。

#[cfg(test)]
use std::collections::HashMap;

/// 够亮的算里面。
const EDGE: f32 = 127.5;

/// `sheets` 自下而上，每张 `nx` × `ny`。外面补一圈空的，表面总是封闭的。
/// 返回的点以格子为单位；三角形从外面看是逆时针的（x 向右、y 向下、z 向上时反过来）。
pub fn wrap(sheets: &[Vec<u8>], nx: usize, ny: usize) -> (Vec<[f32; 3]>, Vec<u32>) {
    let nz = sheets.len();
    let get = |x: usize, y: usize, z: usize| -> f32 {
        let (x, y, z) = (x.wrapping_sub(1), y.wrapping_sub(1), z.wrapping_sub(1));
        if x < nx && y < ny && z < nz {
            f32::from(sheets[z][y * nx + x])
        } else {
            0.0
        }
    };
    let (cx, cy) = (nx + 1, ny + 1);
    let mut at = Vec::new();
    let mut tri = Vec::new();
    // 上一层和这一层的小方块各有哪个点。
    let mut below = vec![u32::MAX; cx * cy];
    let mut here = vec![u32::MAX; cx * cy];
    for z in 0..=nz {
        here.fill(u32::MAX);
        for y in 0..cy {
            let mut near = corners(&get, 0, y, z, None);
            for x in 0..cx {
                if x > 0 {
                    near = corners(&get, x, y, z, Some(near));
                }
                let mask = (0..8).fold(0u8, |m, i| m | u8::from(near[i] > EDGE) << i);
                if mask == 0 || mask == 255 {
                    continue;
                }
                let own = at.len() as u32;
                here[y * cx + x] = own;
                let p = middle(&near);
                // 像素的中心在格子的中间；外面补的一圈占一格。
                at.push([
                    x as f32 + p[0] - 0.5,
                    y as f32 + p[1] - 0.5,
                    z as f32 + p[2] - 0.5,
                ]);
                let inside = |i: usize| mask >> i & 1 == 1;
                let mut quad = |a: u32, b: u32, c: u32, d: u32, out: bool| {
                    if out {
                        tri.extend([a, b, c, a, c, d]);
                    } else {
                        tri.extend([a, c, b, a, d, c]);
                    }
                };
                // 从这个小方块最小的角出发的三条棱，每条棱四周的四个点是一个面。
                if y > 0 && z > 0 && inside(0) != inside(1) {
                    let (b, c, d) = (
                        here[(y - 1) * cx + x],
                        below[(y - 1) * cx + x],
                        below[y * cx + x],
                    );
                    quad(own, b, c, d, inside(0));
                }
                if x > 0 && z > 0 && inside(0) != inside(2) {
                    let (b, c, d) = (
                        below[y * cx + x],
                        below[y * cx + x - 1],
                        here[y * cx + x - 1],
                    );
                    quad(own, b, c, d, inside(0));
                }
                if x > 0 && y > 0 && inside(0) != inside(4) {
                    let (b, c, d) = (
                        here[y * cx + x - 1],
                        here[(y - 1) * cx + x - 1],
                        here[(y - 1) * cx + x],
                    );
                    quad(own, b, c, d, inside(0));
                }
            }
        }
        std::mem::swap(&mut below, &mut here);
    }
    (at, tri)
}

/// 八个角的亮度；`last` 是左边那个小方块的，它的右面就是这个的左面。
fn corners(
    get: &impl Fn(usize, usize, usize) -> f32,
    x: usize,
    y: usize,
    z: usize,
    last: Option<[f32; 8]>,
) -> [f32; 8] {
    let mut v = [0.0; 8];
    for i in 0..4 {
        let (dy, dz) = (i & 1, i >> 1);
        v[2 * i] = last.map_or_else(|| get(x, y + dy, z + dz), |l| l[2 * i + 1]);
        v[2 * i + 1] = get(x + 1, y + dy, z + dz);
    }
    v
}

/// 表面穿过各条棱的地方，取平均。
fn middle(v: &[f32; 8]) -> [f32; 3] {
    let mut sum = [0.0; 3];
    let mut n = 0.0;
    for a in 0..8usize {
        for axis in 0..3 {
            let b = a | 1 << axis;
            if b == a || (v[a] > EDGE) == (v[b] > EDGE) {
                continue;
            }
            let t = (EDGE - v[a]) / (v[b] - v[a]);
            for (k, s) in sum.iter_mut().enumerate() {
                *s += if k == axis { t } else { (a >> k & 1) as f32 };
            }
            n += 1.0;
        }
    }
    sum.map(|s| s / n)
}

/// 磨平一层层的台阶：先往四周的中间靠，再退回去一点，大小基本不变。
pub fn smooth(at: &mut [[f32; 3]], tri: &[u32]) {
    let mut sum = vec![[0.0f32; 4]; at.len()];
    for _ in 0..4 {
        for by in [0.5, -0.53] {
            sum.fill([0.0; 4]);
            for t in tri.as_chunks::<3>().0 {
                for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                    let p = at[b as usize];
                    let s = &mut sum[a as usize];
                    *s = [s[0] + p[0], s[1] + p[1], s[2] + p[2], s[3] + 1.0];
                }
            }
            for (p, s) in at.iter_mut().zip(&sum) {
                if s[3] > 0.0 {
                    for k in 0..3 {
                        p[k] += by * (s[k] / s[3] - p[k]);
                    }
                }
            }
        }
    }
}

pub fn normals(at: &[[f32; 3]], tri: &[u32]) -> Vec<[f32; 3]> {
    let mut out = vec![[0.0f32; 3]; at.len()];
    for t in tri.as_chunks::<3>().0 {
        let [a, b, c] = t.map(|i| at[i as usize]);
        let (u, v) = (
            [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
            [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
        );
        let n = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        for i in t {
            let o = &mut out[*i as usize];
            *o = [o[0] + n[0], o[1] + n[1], o[2] + n[2]];
        }
    }
    for n in &mut out {
        let l = n.iter().map(|v| v * v).sum::<f32>().sqrt();
        *n = if l > 0.0 {
            n.map(|v| v / l)
        } else {
            [0.0, 0.0, 1.0]
        };
    }
    out
}

/// 每条边正好在两个方向各用一次的，是封闭的。
#[cfg(test)]
pub fn closed(tri: &[u32]) -> bool {
    let mut all: HashMap<(u32, u32), i32> = HashMap::new();
    for t in tri.as_chunks::<3>().0 {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            *all.entry((a.min(b), a.max(b))).or_default() += if a < b { 1 } else { -1 };
        }
    }
    all.values().all(|n| *n == 0)
}
