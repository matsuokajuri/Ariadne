//! 代理图形：天正、Civil 3D 这类插件画的东西，别的程序不认识，
//! 但文件里往往另存了一份“样子”——线、弧、文字。这里照着样子画。

use std::f64::consts::TAU;

use acadrust::entities::hatch::{BoundaryEdge, BoundaryPath, PolylineEdge};
use acadrust::entities::{EntityCommon, EntityType, Hatch, LwPolyline, LwVertex, Text};
use acadrust::types::{Color, LineWeight, Vector2, Vector3};

type P = [f64; 3];
/// 行优先的 3×4 矩阵。
type M = [[f64; 4]; 3];

const SAME: M = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

struct Bytes<'a>(&'a [u8]);

impl Bytes<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (a, b) = self.0.split_first_chunk::<N>()?;
        self.0 = b;
        Some(*a)
    }
    fn int(&mut self) -> Option<i32> {
        self.take().map(i32::from_le_bytes)
    }
    fn num(&mut self) -> Option<f64> {
        self.take().map(f64::from_le_bytes)
    }
    fn point(&mut self) -> Option<P> {
        Some([self.num()?, self.num()?, self.num()?])
    }
    fn points(&mut self) -> Option<Vec<P>> {
        let n = usize::try_from(self.int()?).ok()?;
        (n <= self.0.len() / 24).then(|| (0..n).filter_map(|_| self.point()).collect())
    }
    /// 以零结尾、补齐到四个字节的字。
    fn words(&mut self, wide: bool, enc: &'static encoding_rs::Encoding) -> Option<String> {
        let step = if wide { 2 } else { 1 };
        let n = self
            .0
            .chunks_exact(step)
            .position(|c| c.iter().all(|b| *b == 0))?
            * step;
        let (s, rest) = self.0.split_at(n);
        let text = if wide {
            encoding_rs::UTF_16LE.decode_without_bom_handling(s).0
        } else {
            enc.decode_without_bom_handling(s).0
        };
        self.0 = rest
            .get((n + step).next_multiple_of(4) - n..)
            .unwrap_or(&[]);
        Some(text.into_owned())
    }
}

/// 按位存的数，DWG 自己的写法。
struct Bits<'a> {
    b: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn take(&mut self, n: usize) -> Option<u64> {
        let mut v = 0;
        for _ in 0..n {
            v = v << 1 | u64::from(self.b.get(self.at / 8)? >> (7 - self.at % 8) & 1);
            self.at += 1;
        }
        Some(v)
    }
    fn raw(&mut self) -> Option<[u8; 8]> {
        let mut o = [0; 8];
        for b in &mut o {
            *b = self.take(8)? as u8;
        }
        Some(o)
    }
    fn short(&mut self) -> Option<i32> {
        Some(match self.take(2)? {
            0 => i32::from((self.take(8)? as u16 | (self.take(8)? as u16) << 8).cast_signed()),
            1 => self.take(8)? as i32,
            2 => 0,
            _ => 256,
        })
    }
    fn long(&mut self) -> Option<usize> {
        Some(match self.take(2)? {
            0 => (0..4).try_fold(0usize, |v, i| Some(v | (self.take(8)? as usize) << (i * 8)))?,
            1 => self.take(8)? as usize,
            2 => 0,
            _ => return None,
        })
    }
    fn num(&mut self) -> Option<f64> {
        match self.take(2)? {
            0 => self.raw().map(f64::from_le_bytes),
            1 => Some(1.0),
            2 => Some(0.0),
            _ => None,
        }
    }
    /// 和上一个数差得不多时只存不一样的字节。
    fn near(&mut self, last: f64) -> Option<f64> {
        let mut b = last.to_le_bytes();
        let list: &[usize] = match self.take(2)? {
            0 => return Some(last),
            1 => &[0, 1, 2, 3],
            2 => &[4, 5, 0, 1, 2, 3],
            _ => return self.raw().map(f64::from_le_bytes),
        };
        for i in list {
            b[*i] = self.take(8)? as u8;
        }
        Some(f64::from_le_bytes(b))
    }
}

struct Pen<'a> {
    common: &'a EntityCommon,
    at: Vec<M>,
    colour: Color,
    weight: LineWeight,
    fill: bool,
    style: &'a str,
    enc: &'static encoding_rs::Encoding,
    out: Vec<EntityType>,
}

fn after(a: &M, b: &M) -> M {
    let mut o = [[0.0; 4]; 3];
    for (r, o) in o.iter_mut().enumerate() {
        for (c, o) in o.iter_mut().enumerate() {
            *o =
                (0..3).map(|k| a[r][k] * b[k][c]).sum::<f64>() + if c == 3 { a[r][3] } else { 0.0 };
        }
    }
    o
}

fn cross(a: P, b: P) -> P {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn unit(a: P) -> P {
    let l = a.iter().map(|v| v * v).sum::<f64>().sqrt();
    if l > 0.0 {
        a.map(|v| v / l)
    } else {
        [0.0, 0.0, 1.0]
    }
}

impl Pen<'_> {
    fn put(&self, p: P) -> P {
        self.at.last().map_or(p, |m| {
            [0, 1, 2].map(|r| m[r][0] * p[0] + m[r][1] * p[1] + m[r][2] * p[2] + m[r][3])
        })
    }
    fn turn(&self, p: P) -> P {
        self.at.last().map_or(p, |m| {
            [0, 1, 2].map(|r| m[r][0] * p[0] + m[r][1] * p[1] + m[r][2] * p[2])
        })
    }
    fn same(&self) -> EntityCommon {
        let c = self.common;
        EntityCommon {
            layer: c.layer.clone(),
            layer_handle: c.layer_handle,
            color: self.colour,
            line_weight: self.weight,
            linetype: c.linetype.clone(),
            linetype_scale: c.linetype_scale,
            transparency: c.transparency,
            invisible: c.invisible,
            owner_handle: c.owner_handle,
            entity_mode: c.entity_mode,
            ..Default::default()
        }
    }
    fn line(&mut self, points: &[P], shut: bool) {
        let bent: Vec<(P, f64)> = points.iter().map(|p| (*p, 0.0)).collect();
        self.bent(&bent, shut);
    }
    /// 带弧度的折线，看俯视的样子。
    fn bent(&mut self, points: &[(P, f64)], shut: bool) {
        if points.len() < 2 {
            return;
        }
        let up = self.turn([0.0, 0.0, 1.0])[2].signum();
        let vertices = points
            .iter()
            .map(|(p, b)| {
                let q = self.put(*p);
                LwVertex {
                    bulge: b * up,
                    ..LwVertex::from_coords(q[0], q[1])
                }
            })
            .collect();
        self.out.push(EntityType::LwPolyline(LwPolyline {
            common: self.same(),
            vertices,
            is_closed: shut,
            ..Default::default()
        }));
    }
    fn area(&mut self, rings: &[Vec<P>]) {
        if !self.fill {
            rings.iter().for_each(|r| self.line(r, true));
            return;
        }
        let mut h = Hatch::solid();
        h.common = self.same();
        for r in rings.iter().filter(|r| r.len() > 2) {
            let at = r
                .iter()
                .map(|p| self.put(*p))
                .map(|p| Vector2::new(p[0], p[1]))
                .collect();
            let mut path = BoundaryPath::external();
            path.add_edge(BoundaryEdge::Polyline(PolylineEdge::new(at, true)));
            path.flags.set_polyline(true);
            h.add_path(path);
        }
        self.out.push(EntityType::Hatch(Box::new(h)));
    }
    /// 从 `start` 方向起转 `sweep`。
    fn arc(&mut self, o: P, r: f64, n: P, start: P, sweep: f64, kind: i32) {
        let (n, x) = (unit(n), unit(start));
        let y = cross(n, x);
        let shut = sweep.abs() > TAU - 1e-9;
        let at = |a: f64| {
            let (s, c) = a.sin_cos();
            [0, 1, 2].map(|i| o[i] + (x[i] * c + y[i] * s) * r)
        };
        // 平放的弧用两三段带弧度的线，放多大都是圆的；斜着的只能多分几段。
        let flat = self.turn(x)[2].abs() + self.turn(y)[2].abs() < 1e-9;
        let (a, b) = (self.turn(x), self.turn(y));
        let even = (a[0].hypot(a[1]) - b[0].hypot(b[1])).abs() < 1e-9
            && (a[0] * b[0] + a[1] * b[1]).abs() < 1e-9;
        let (count, bulge) = if flat && even {
            let k = (sweep.abs() / 2.0).ceil().max(1.0);
            (k, (sweep / k / 4.0).tan() * n[2].signum())
        } else {
            ((sweep.abs() / 0.05).ceil().max(2.0), 0.0)
        };
        let k = count as usize;
        let mut p: Vec<(P, f64)> = (0..k + usize::from(!shut))
            .map(|i| (at(sweep * i as f64 / count), bulge))
            .collect();
        if kind == 1 && !shut {
            if let Some(l) = p.last_mut() {
                l.1 = 0.0;
            }
            p.push((o, 0.0));
        }
        if shut || kind == 0 {
            self.bent(&p, shut);
        } else {
            self.bent(&p, true);
        }
    }
    /// 过三个点的圆：圆心、半径、法线。
    fn through(a: P, b: P, c: P) -> Option<(P, f64, P)> {
        let d = |p: P, q: P| [p[0] - q[0], p[1] - q[1], p[2] - q[2]];
        let (u, v) = (d(b, a), d(c, a));
        let n = cross(u, v);
        let q = |p: P| p.iter().map(|v| v * v).sum::<f64>();
        let k = 2.0 * q(n);
        if k < 1e-300 {
            return None;
        }
        let (x, y) = (cross(n, u), cross(v, n));
        let o = [0, 1, 2].map(|i| (x[i] * q(v) + y[i] * q(u)) / k);
        Some(([0, 1, 2].map(|i| a[i] + o[i]), q(o).sqrt(), n))
    }
    fn text(&mut self, at: P, dir: P, words: &str, height: f64, width: f64, slant: f64) {
        if words.trim().is_empty() || height <= 0.0 {
            return;
        }
        let (d, up) = (
            self.turn(unit(dir)),
            self.turn([-unit(dir)[1], unit(dir)[0], 0.0]),
        );
        let q = self.put(at);
        let tall = up[0].hypot(up[1]).max(1e-9);
        let mut t = Text::with_value(words, Vector3::new(q[0], q[1], q[2]))
            .with_height(height * tall)
            .with_rotation(d[1].atan2(d[0]));
        t.width_factor = if width > 0.0 {
            width * d[0].hypot(d[1]) / tall
        } else {
            1.0
        };
        t.oblique_angle = slant;
        self.style.clone_into(&mut t.style);
        t.common = self.same();
        self.out.push(EntityType::Text(t));
    }

    fn record(&mut self, kind: u32, b: &mut Bytes) -> Option<()> {
        match kind {
            2 => {
                let (o, r, n) = (b.point()?, b.num()?, b.point()?);
                let n = unit(n);
                let x = if n[0].abs() + n[1].abs() < 1e-9 {
                    [1.0, 0.0, 0.0]
                } else {
                    cross([0.0, 0.0, 1.0], n)
                };
                self.arc(o, r, n, x, TAU, 0);
            }
            3 | 5 => {
                let (p, q, s) = (b.point()?, b.point()?, b.point()?);
                let (o, r, n) = Self::through(p, q, s)?;
                let rel = |p: P| [p[0] - o[0], p[1] - o[1], p[2] - o[2]];
                let (x, e) = (rel(p), rel(s));
                let y = cross(unit(n), x);
                let dot = |a: P, b: P| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
                let sweep = if kind == 3 {
                    TAU
                } else {
                    dot(e, y).atan2(dot(e, x)).rem_euclid(TAU)
                };
                let shape = if kind == 5 { b.int().unwrap_or(0) } else { 0 };
                self.arc(o, r, n, x, sweep, shape);
            }
            4 => {
                let (o, r, n, x, sweep) = (b.point()?, b.num()?, b.point()?, b.point()?, b.num()?);
                self.arc(o, r, n, x, sweep, b.int().unwrap_or(0));
            }
            6 | 32 => {
                let p = b.points()?;
                self.line(&p, false);
            }
            7 => {
                let p = b.points()?;
                self.area(&[p]);
            }
            8 => {
                let (r, c) = (
                    usize::try_from(b.int()?).ok()?,
                    usize::try_from(b.int()?).ok()?,
                );
                if r.checked_mul(c)? > b.0.len() / 24 {
                    return None;
                }
                let p: Vec<P> = (0..r * c).filter_map(|_| b.point()).collect();
                p.chunks(c.max(1)).for_each(|l| self.line(l, false));
                for i in 0..c {
                    let l: Vec<P> = p.iter().skip(i).step_by(c).copied().collect();
                    self.line(&l, false);
                }
            }
            9 => {
                let p = b.points()?;
                let mut left = b.int()?;
                while left > 0 {
                    let n = b.int()?;
                    left -= n.abs() + 1;
                    let ring: Option<Vec<P>> = (0..n.abs())
                        .map(|_| b.int().and_then(|i| p.get(i as usize).copied()))
                        .collect();
                    self.area(&[ring?]);
                }
            }
            10 | 36 => {
                let (at, _, dir, h, w, slant) = (
                    b.point()?,
                    b.point()?,
                    b.point()?,
                    b.num()?,
                    b.num()?,
                    b.num()?,
                );
                let words = b.words(kind == 36, self.enc)?;
                self.text(at, dir, &words, h, w, slant);
            }
            11 | 38 => {
                let (at, _, dir) = (b.point()?, b.point()?, b.point()?);
                let words = b.words(kind == 38, self.enc)?;
                let n = b.int()?;
                b.int()?;
                let words: String = if n > 0 {
                    words.chars().take(n as usize).collect()
                } else {
                    words
                };
                let (h, w, slant) = (b.num()?, b.num()?, b.num()?);
                self.text(at, dir, &words, h, w, slant);
            }
            14 => {
                self.colour = match b.int()? {
                    0 => self.common.color,
                    n @ 1..=255 => Color::Index(n as u8),
                    _ => Color::ByLayer,
                }
            }
            20 => self.fill = b.int()? == 1,
            21 => self.fill = false,
            22 => {
                let [x, g, r, how] = b.take::<4>()?;
                self.colour = match how {
                    0xC0 => Color::ByLayer,
                    0xC1 => self.common.color,
                    0xC3 => Color::Index(x),
                    _ => Color::Rgb { r, g, b: x },
                }
            }
            23 => {
                let w = b.int()?;
                self.weight = if w >= 0 {
                    LineWeight::from_value(w as i16)
                } else {
                    self.common.line_weight
                };
            }
            29 | 30 => {
                let mut m = SAME;
                for r in &mut m {
                    for c in r {
                        *c = b.num()?;
                    }
                }
                self.at.push(self.at.last().map_or(m, |a| after(a, &m)));
            }
            31 => drop(self.at.pop()),
            33 => {
                let n = b.int()?.max(0) as usize;
                self.thin(b.0.get(..n).unwrap_or(b.0))?;
            }
            _ => {}
        }
        Some(())
    }

    /// 原样存着的轻量多段线。
    fn thin(&mut self, b: &[u8]) -> Option<()> {
        let mut b = Bits { b, at: 0 };
        let flags = b.short()?;
        for f in [4, 8, 2] {
            if flags & f != 0 {
                b.num()?;
            }
        }
        if flags & 1 != 0 {
            (0..3).try_for_each(|_| b.num().map(drop))?;
        }
        let n = b.long()?;
        let bulges = if flags & 16 != 0 { b.long()? } else { 0 };
        if flags & 1024 != 0 {
            b.long()?;
        }
        if flags & 32 != 0 {
            b.long()?;
        }
        if n == 0 || n > b.b.len() * 4 {
            return None;
        }
        let mut p = vec![(
            [
                f64::from_le_bytes(b.raw()?),
                f64::from_le_bytes(b.raw()?),
                0.0,
            ],
            0.0,
        )];
        for i in 1..n {
            let l = p[i - 1].0;
            p.push(([b.near(l[0])?, b.near(l[1])?, 0.0], 0.0));
        }
        for q in p.iter_mut().take(bulges) {
            q.1 = b.num()?;
        }
        self.bent(&p, flags & 512 != 0);
        Some(())
    }
}

/// 把存下来的样子换成普通的线和字；一样都没有时是空的。
pub fn parts(
    common: &EntityCommon,
    look: Option<&[u8]>,
    style: &str,
    enc: &'static encoding_rs::Encoding,
) -> Vec<EntityType> {
    let Some(b) = look else { return vec![] };
    let mut all = Bytes(b);
    let (Some(_), Some(_)) = (all.int(), all.int()) else {
        return vec![];
    };
    let mut pen = Pen {
        common,
        at: vec![],
        colour: common.color,
        weight: common.line_weight,
        fill: false,
        style,
        enc,
        out: vec![],
    };
    while let Some(size) = all
        .int()
        .and_then(|n| usize::try_from(n).ok())
        .filter(|n| *n >= 8)
    {
        let Some(kind) = all.int() else { break };
        let n = (size - 8).min(all.0.len());
        let (own, rest) = all.0.split_at(n);
        // 一条坏了不影响别的。
        let _ = pen.record(kind as u32, &mut Bytes(own));
        all.0 = rest;
        if pen.out.len() > 200_000 {
            break;
        }
    }
    pen.out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(list: &[(u32, Vec<u8>)]) -> Vec<u8> {
        let mut o = vec![0; 8];
        for (k, d) in list {
            o.extend((d.len() as u32 + 8).to_le_bytes());
            o.extend(k.to_le_bytes());
            o.extend(d);
        }
        o
    }

    fn nums(v: &[f64]) -> Vec<u8> {
        v.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    #[test]
    fn draws_what_was_saved() {
        let mut words = nums(&[1.0, 2.0, 0.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 3.5, 0.7, 0.0]);
        words.extend(encoding_rs::GBK.encode("墙体").0.iter());
        words.extend([0; 4]);
        let mut polygon = 3i32.to_le_bytes().to_vec();
        polygon.extend(nums(&[0.0, 0.0, 0.0, 4.0, 0.0, 0.0, 0.0, 4.0, 0.0]));
        let shift = nums(&[
            2.0, 0.0, 0.0, 10.0, 0.0, 2.0, 0.0, 0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ]);
        let b = data(&[
            (14, 1i32.to_le_bytes().to_vec()),
            (29, shift),
            (10, words),
            (2, nums(&[1.0, 1.0, 0.0, 5.0, 0.0, 0.0, 1.0])),
            (31, vec![]),
            (20, 1i32.to_le_bytes().to_vec()),
            (7, polygon),
        ]);
        let o = parts(
            &EntityCommon::default(),
            Some(&b),
            "Standard",
            encoding_rs::GBK,
        );
        let [
            EntityType::Text(t),
            EntityType::LwPolyline(c),
            EntityType::Hatch(h),
        ] = &o[..]
        else {
            panic!("{o:?}")
        };
        assert_eq!(
            (t.value.as_str(), t.height, t.insertion_point.x),
            ("墙体", 7.0, 12.0)
        );
        assert_eq!(t.common.color, Color::Index(1));
        // 圆心 (12, 2)，半径 10。
        assert!(
            c.is_closed
                && c.vertices
                    .iter()
                    .all(|v| ((v.location.x - 12.0).hypot(v.location.y - 2.0) - 10.0).abs() < 1e-9)
        );
        assert_eq!(h.path_count(), 1);
    }
}
