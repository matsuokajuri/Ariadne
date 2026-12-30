//! 写 SWF：按位写的数、矩阵、颜色变换、标签。只写给播放器看，不存成文件。

/// 先横着乘 `[a, b]`，再竖着乘 `[c, d]`，最后挪 `[tx, ty]`（像素）。
pub type Matrix = [f64; 6];
pub const PLAIN: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// 先过 `b`，再过 `a`。
pub fn after(a: Matrix, b: Matrix) -> Matrix {
    [
        a[0] * b[0] + a[2] * b[1],
        a[1] * b[0] + a[3] * b[1],
        a[0] * b[2] + a[2] * b[3],
        a[1] * b[2] + a[3] * b[3],
        a[0] * b[4] + a[2] * b[5] + a[4],
        a[1] * b[4] + a[3] * b[5] + a[5],
    ]
}

pub fn moved(m: Matrix, (x, y): (f64, f64)) -> (f64, f64) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

pub fn back(m: Matrix) -> Option<Matrix> {
    let d = m[0] * m[3] - m[1] * m[2];
    if d.abs() < 1e-12 || !d.is_finite() {
        return None;
    }
    let (a, b, c, e) = (m[3] / d, -m[1] / d, -m[2] / d, m[0] / d);
    Some([a, b, c, e, -(a * m[4] + c * m[5]), -(b * m[4] + e * m[5])])
}

/// 颜色：先乘后加（0–255），红绿蓝和不透明度。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tint {
    pub mul: [f64; 4],
    pub add: [f64; 4],
}

impl Tint {
    pub const NONE: Tint = Tint {
        mul: [1.0; 4],
        add: [0.0; 4],
    };

    /// 先过 `inner`，再过自己。
    pub fn after(&self, inner: &Tint) -> Tint {
        let of = |i: usize| self.mul[i] * inner.add[i] + self.add[i];
        Tint {
            mul: std::array::from_fn(|i| self.mul[i] * inner.mul[i]),
            add: std::array::from_fn(of),
        }
    }

    pub fn toward(&self, to: &Tint, t: f64) -> Tint {
        let mix = |a: [f64; 4], b: [f64; 4]| std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t);
        Tint {
            mul: mix(self.mul, to.mul),
            add: mix(self.add, to.add),
        }
    }
}

/// 从高位往低位写。
#[derive(Default)]
pub struct Bits {
    pub out: Vec<u8>,
    left: u8,
}

/// 写得下 `v` 要几位，连符号位。
pub fn signed(v: i32) -> u32 {
    33 - if v < 0 { !v } else { v }.leading_zeros()
}

impl Bits {
    pub fn put(&mut self, v: u32, n: u32) {
        for i in (0..n).rev() {
            if self.left == 0 {
                self.out.push(0);
                self.left = 8;
            }
            self.left -= 1;
            if (v >> i) & 1 != 0
                && let Some(b) = self.out.last_mut()
            {
                *b |= 1 << self.left;
            }
        }
    }

    pub fn put_signed(&mut self, v: i32, n: u32) {
        self.put(v.cast_unsigned(), n);
    }

    /// 后面从整字节写起。
    pub fn whole(&mut self) {
        self.left = 0;
    }

    pub fn bytes(&mut self, b: &[u8]) {
        self.whole();
        self.out.extend_from_slice(b);
    }

    pub fn rect(&mut self, [x0, y0, x1, y1]: [i32; 4]) {
        self.whole();
        let all = [x0, x1, y0, y1];
        let n = all.iter().map(|v| signed(*v)).max().unwrap_or(1).min(31);
        self.put(n, 5);
        for v in all {
            self.put_signed(v, n);
        }
        self.whole();
    }

    /// `zoom`：横竖和斜的再乘多少；挪动的总是像素换成 1/20 像素。
    pub fn matrix(&mut self, m: Matrix) {
        self.whole();
        let fixed = |v: f64| (v * 65536.0).round().clamp(-1e9, 1e9) as i32;
        let pair = |b: &mut Bits, x: f64, y: f64, rest: f64| {
            if x == rest && y == rest {
                b.put(0, 1);
                return;
            }
            let (x, y) = (fixed(x), fixed(y));
            let n = signed(x).max(signed(y)).min(31);
            b.put(1, 1);
            b.put(n, 5);
            b.put_signed(x, n);
            b.put_signed(y, n);
        };
        pair(self, m[0], m[3], 1.0);
        pair(self, m[1], m[2], 0.0);
        let (x, y) = (twips(m[4]), twips(m[5]));
        let n = if (x, y) == (0, 0) {
            0
        } else {
            signed(x).max(signed(y)).min(31)
        };
        self.put(n, 5);
        self.put_signed(x, n);
        self.put_signed(y, n);
        self.whole();
    }

    pub fn tint(&mut self, t: &Tint) {
        self.whole();
        let whole = |v: f64, k: f64| (v * k).round().clamp(-16000.0, 16000.0) as i32;
        let mul = t.mul.map(|v| whole(v, 256.0));
        let add = t.add.map(|v| whole(v, 1.0));
        let (has_mul, has_add) = (mul != [256; 4], add != [0; 4]);
        let mut n = 1;
        for v in (mul.iter().filter(|_| has_mul)).chain(add.iter().filter(|_| has_add)) {
            n = n.max(signed(*v));
        }
        self.put(u32::from(has_add), 1);
        self.put(u32::from(has_mul), 1);
        self.put(n, 4);
        for v in (mul.into_iter().filter(|_| has_mul)).chain(add.into_iter().filter(|_| has_add)) {
            self.put_signed(v, n);
        }
        self.whole();
    }
}

pub fn twips(px: f64) -> i32 {
    (px * 20.0).round().clamp(-1e8, 1e8) as i32
}

/// 一个标签：编号、长度、内容。
pub fn tag(out: &mut Vec<u8>, code: u16, body: &[u8]) {
    let short = body.len() < 63;
    let n = if short { body.len() as u16 } else { 63 };
    out.extend_from_slice(&(code << 6 | n).to_le_bytes());
    if !short {
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    }
    out.extend_from_slice(body);
}

/// 整个文件：画面多大（像素）、每秒几帧、共几帧、`<标签>`。
pub fn movie(size: (f64, f64), rate: f64, frames: usize, tags: &[u8]) -> Vec<u8> {
    let mut b = Bits::default();
    b.rect([0, 0, twips(size.0).max(20), twips(size.1).max(20)]);
    let mut body = b.out;
    let rate = (rate * 256.0).round().clamp(3.0, 65535.0) as u16;
    body.extend_from_slice(&rate.to_le_bytes());
    body.extend_from_slice(&(frames.clamp(1, 65535) as u16).to_le_bytes());
    body.extend_from_slice(tags);
    body.extend_from_slice(&[0, 0]);
    let mut out = b"CWS\x0f".to_vec();
    out.extend_from_slice(&(body.len() as u32 + 8).to_le_bytes());
    out.extend_from_slice(&packed(&body));
    out
}

pub fn packed(b: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    // 写进内存，不会出错。
    let _ = z.write_all(b);
    z.finish().unwrap_or_default()
}

pub fn text(out: &mut Vec<u8>, s: &str) {
    out.extend(s.bytes().filter(|b| *b != 0));
    out.push(0);
}
