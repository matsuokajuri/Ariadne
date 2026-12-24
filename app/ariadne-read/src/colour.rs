//! 颜色：文件里存的数值，换算成屏幕上该有的颜色。
//!
//! 同样是 (230, 60, 50)，在 iPhone 照片（P3）里比在普通图片（sRGB）里红得多。文件用色彩配置
//! （ICC）或编码里的几个数说明自己是哪一种，照着算才看得对；不算，照片就会发灰，或者偏色。

use std::sync::{Arc, Mutex, OnceLock};

use specular_color::{SourceLut, gpu, math, policy};
use specular_core::hdr::{self, HdrEncoding, Primaries, Transfer};

/// HDR 内容没有标明时按 1000 尼特峰值压到普通屏幕（单位：参考白 203 尼特）。
pub const PEAK: f32 = 1000.0 / 203.0;

/// 曲线取多少个点；中间的直接连线。
const STEPS: usize = 4096;
/// 线性亮度变回 8 位时查的表有多细。最暗处每一档也有好几格。
const FINE: usize = 1 << 14;

type Curve = [f32; STEPS + 1];

/// 一种颜色怎么读：先变成线性的 BT.709 光，再编成 sRGB。
pub struct Ink {
    read: Read,
    /// 8 位的数值直接查，不用在曲线上找。
    bytes: Box<[[f32; 256]; 3]>,
    /// 读出来的三个分量怎么混成 BT.709，最后一列是偏移。
    mix: [[f32; 4]; 3],
    hlg: bool,
    /// 内容最亮有多亮，超出屏幕的压回来；1 是不用压。
    peak: f32,
}

enum Read {
    Curves(Box<[Curve; 3]>),
    /// `CUBE_SIZE`³ 个点，红变得最快。
    Cube(Vec<[f32; 3]>),
}

impl Ink {
    /// 照色彩配置读；`None` 是不用换算（本来就是 sRGB），或者这份配置用不了。
    pub fn profile(icc: &[u8]) -> Option<Arc<Ink>> {
        type Kept = Vec<(u64, Option<Arc<Ink>>)>;
        // 动图每帧都要问，同一个文件夹的照片也多半是同一种。
        static KEPT: Mutex<Kept> = Mutex::new(Vec::new());
        let id = specular_color::icc::hash_bytes(icc);
        if let Ok(kept) = KEPT.lock()
            && let Some((_, i)) = kept.iter().find(|(k, _)| *k == id)
        {
            return i.clone();
        }
        let ink = policy::source_lut(icc).map(|l| Arc::new(Ink::table(&l)));
        if let Ok(mut kept) = KEPT.lock() {
            if kept.len() >= 8 {
                kept.remove(0);
            }
            kept.push((id, ink.clone()));
        }
        ink
    }

    fn table(l: &SourceLut) -> Ink {
        let texel = |d: &[u16], i: usize| [0, 1, 2].map(|c| math::f16_to_f32(d[i * 4 + c]));
        match l {
            SourceLut::Curves { data, matrix } => {
                let last = gpu::CURVE_SIZE - 1;
                let curves = curves(|c, x| {
                    let x = x * last as f32;
                    let i = (x as usize).min(last - 1);
                    let (a, b) = (texel(data, i)[c], texel(data, i + 1)[c]);
                    a + (b - a) * (x - i as f32)
                });
                let m = matrix;
                let mix = [0, 4, 8].map(|i| [m[i], m[i + 1], m[i + 2], m[i + 3]]);
                Ink::new(curves, mix)
            }
            SourceLut::Cube { data } => Ink {
                read: Read::Cube((0..data.len() / 4).map(|i| texel(data, i)).collect()),
                ..Ink::new(
                    curves(|_, x| x),
                    wide([[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]]),
                )
            },
        }
    }

    /// 照编码里写的几个数读：HDR 的 PQ、HLG，和广色域的视频、图片。
    pub fn coded(e: HdrEncoding) -> &'static Ink {
        static INKS: [OnceLock<Ink>; 16] = [const { OnceLock::new() }; 16];
        INKS[usize::from(e.code()) & 15].get_or_init(|| {
            let read = match e.transfer {
                Transfer::Srgb => hdr::srgb_to_linear,
                Transfer::Linear => |v| v,
                Transfer::Pq => hdr::pq_to_linear,
                Transfer::Hlg => hdr::hlg_inverse_oetf,
            };
            Ink {
                hlg: e.transfer == Transfer::Hlg,
                peak: if e.is_hdr() { PEAK } else { 1.0 },
                ..Ink::new(curves(|_, x| read(x)), wide(hdr::to_bt709(e.primaries)))
            }
        })
    }

    fn new(curves: Box<[Curve; 3]>, mix: [[f32; 4]; 3]) -> Ink {
        let mut bytes = Box::new([[0.0; 256]; 3]);
        for (b, c) in bytes.iter_mut().zip(curves.iter()) {
            for (i, v) in b.iter_mut().enumerate() {
                *v = along(c, i as f32 / 255.0);
            }
        }
        Ink {
            read: Read::Curves(curves),
            bytes,
            mix,
            hlg: false,
            peak: 1.0,
        }
    }

    pub fn bytes(&self, v: [u8; 3]) -> [u8; 3] {
        match &self.read {
            Read::Curves(_) => {
                let b = &self.bytes;
                self.light([
                    b[0][usize::from(v[0])],
                    b[1][usize::from(v[1])],
                    b[2][usize::from(v[2])],
                ])
            }
            Read::Cube(c) => encode(inside(c, v.map(|v| f32::from(v) / 255.0))),
        }
    }

    pub fn words(&self, v: [u16; 3]) -> [u8; 3] {
        let v = v.map(|v| f32::from(v) / 65535.0);
        match &self.read {
            Read::Curves(c) => self.light([0, 1, 2].map(|i| along(&c[i], v[i]))),
            Read::Cube(c) => encode(inside(c, v)),
        }
    }

    /// 同 [`Ink::bytes`]，但停在线性的光，比白亮的、比 sRGB 艳的都留着。
    pub fn light_of_bytes(&self, v: [u8; 3]) -> [f32; 3] {
        match &self.read {
            Read::Curves(_) => self.mixed([0, 1, 2].map(|i| self.bytes[i][usize::from(v[i])])),
            Read::Cube(c) => inside(c, v.map(|v| f32::from(v) / 255.0)),
        }
    }

    pub fn light_of_words(&self, v: [u16; 3]) -> [f32; 3] {
        let v = v.map(|v| f32::from(v) / 65535.0);
        match &self.read {
            Read::Curves(c) => self.mixed([0, 1, 2].map(|i| along(&c[i], v[i]))),
            Read::Cube(c) => inside(c, v),
        }
    }

    fn light(&self, v: [f32; 3]) -> [u8; 3] {
        encode(dim(self.mixed(v), self.peak))
    }

    fn mixed(&self, mut v: [f32; 3]) -> [f32; 3] {
        if self.hlg {
            // 整体的亮度还要再过一道曲线，颜色才不会变。
            let y = 0.2627 * v[0] + 0.6780 * v[1] + 0.0593 * v[2];
            let k = PEAK * y.max(0.0).powf(0.2);
            v = v.map(|c| c * k);
        }
        self.mix
            .map(|m| m[0] * v[0] + m[1] * v[1] + m[2] * v[2] + m[3])
    }
}

/// 半精度浮点的画面（EXR、HDR）：亮度没有上限。
pub struct Float {
    mix: [[f32; 4]; 3],
    exposure: f32,
    peak: f32,
}

impl Float {
    pub fn new(p: Primaries, exposure: f32, peak: f32) -> Float {
        Float {
            mix: wide(hdr::to_bt709(p)),
            exposure,
            peak,
        }
    }

    pub fn halves(&self, v: [u16; 3]) -> [u8; 3] {
        encode(dim(self.light_of(v), self.peak))
    }

    /// 线性的光，比白亮的都留着。
    pub fn light_of(&self, v: [u16; 3]) -> [f32; 3] {
        let v = v.map(|v| {
            let v = hdr::f16_to_f32(v) * self.exposure;
            if v.is_finite() { v } else { 0.0 }
        });
        self.mix.map(|m| m[0] * v[0] + m[1] * v[1] + m[2] * v[2])
    }
}

fn wide(m: [[f32; 3]; 3]) -> [[f32; 4]; 3] {
    m.map(|r| [r[0], r[1], r[2], 0.0])
}

fn curves(f: impl Fn(usize, f32) -> f32) -> Box<[Curve; 3]> {
    let mut v = Box::new([[0.0; STEPS + 1]; 3]);
    for (c, line) in v.iter_mut().enumerate() {
        for (i, p) in line.iter_mut().enumerate() {
            *p = f(c, i as f32 / STEPS as f32);
        }
    }
    v
}

fn along(c: &Curve, x: f32) -> f32 {
    let x = x * STEPS as f32;
    let i = (x as usize).min(STEPS - 1);
    c[i] + (c[i + 1] - c[i]) * (x - i as f32)
}

/// 在立方体里按八个角取中间值。
fn inside(c: &[[f32; 3]], v: [f32; 3]) -> [f32; 3] {
    let n = gpu::CUBE_SIZE;
    let v = v.map(|v| v * (n - 1) as f32);
    let i = v.map(|v| (v as usize).min(n - 2));
    let t = [0, 1, 2].map(|k| v[k] - i[k] as f32);
    let mut out = [0.0; 3];
    for corner in 0..8 {
        let on = [corner & 1, corner >> 1 & 1, corner >> 2];
        let w: f32 = (0..3)
            .map(|k| if on[k] == 1 { t[k] } else { 1.0 - t[k] })
            .product();
        let at = (i[0] + on[0]) + n * ((i[1] + on[1]) + n * (i[2] + on[2]));
        for (o, p) in out.iter_mut().zip(c[at]) {
            *o += w * p;
        }
    }
    out
}

/// 比屏幕亮的部分平滑地压回来，颜色不变。
fn dim(v: [f32; 3], peak: f32) -> [f32; 3] {
    if peak <= 1.0 {
        return v;
    }
    let v = v.map(|c| c.max(0.0));
    let k = hdr::tone_map_scale(v[0].max(v[1]).max(v[2]), peak, 1.0);
    v.map(|c| c * k)
}

fn encode(v: [f32; 3]) -> [u8; 3] {
    static TABLE: OnceLock<Vec<u8>> = OnceLock::new();
    let t = TABLE.get_or_init(|| {
        (0..=FINE)
            .map(|i| (hdr::linear_to_srgb(i as f32 / FINE as f32) * 255.0 + 0.5) as u8)
            .collect()
    });
    v.map(|c| t[(c.clamp(0.0, 1.0) * FINE as f32 + 0.5) as usize])
}

#[cfg(test)]
mod tests {
    use super::*;
    use specular_color::math::Mat3;
    use specular_color::profiles;

    fn near(a: [u8; 3], b: [u8; 3], by: u8) -> bool {
        a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= by)
    }

    /// 参照：P3 的数值按定义算出来该是什么。
    fn p3(v: [u8; 3]) -> [u8; 3] {
        let v = v.map(|v| hdr::srgb_to_linear(f32::from(v) / 255.0));
        hdr::mat_mul(hdr::to_bt709(Primaries::DisplayP3), v)
            .map(|v| (hdr::linear_to_srgb(v.clamp(0.0, 1.0)) * 255.0).round() as u8)
    }

    #[test]
    fn photos_from_a_phone() {
        let m = profiles::display_p3().matrix.unwrap();
        let ink = Ink::profile(&profiles::matrix_srgb_curve_icc(&m, "P3")).unwrap();
        for v in [
            [180, 90, 70],
            [80, 170, 90],
            [90, 100, 190],
            [230, 60, 50],
            [9, 5, 2],
        ] {
            assert!(near(ink.bytes(v), p3(v), 1), "{v:?} {:?}", ink.bytes(v));
            let w = v.map(|v| u16::from(v) * 257);
            assert!(near(ink.words(w), p3(v), 1), "{v:?}");
        }
        // 灰的还是灰的。
        for g in [0, 1, 17, 128, 254, 255] {
            assert!(near(ink.bytes([g; 3]), [g; 3], 1), "{g}");
        }
    }

    #[test]
    fn plain_pictures_stay_as_they_are() {
        let m = profiles::srgb().matrix.unwrap();
        let icc = profiles::matrix_srgb_curve_icc(&m, "sRGB");
        assert!(Ink::profile(&icc).is_none());
        assert!(Ink::profile(b"not a profile").is_none());
        assert!(Ink::profile(&profiles::matrix_shaper_icc(&Mat3::IDENTITY, 2.2, "?")).is_some());
    }

    /// 查表的结果和逐个精确计算的一样。
    #[test]
    fn tables_match_the_formulas() {
        use specular_core::PixelLayout::Rgba16;
        for transfer in [
            Transfer::Srgb,
            Transfer::Linear,
            Transfer::Pq,
            Transfer::Hlg,
        ] {
            for primaries in [Primaries::Bt709, Primaries::DisplayP3, Primaries::Bt2020] {
                let e = HdrEncoding {
                    transfer,
                    primaries,
                };
                for i in 0..400u32 {
                    let v = [i * 163, i * 97 + 900, 65535 - i * 151].map(|v| (v & 0xffff) as u16);
                    let px: Vec<u8> = [v[0], v[1], v[2], 65535]
                        .iter()
                        .flat_map(|v| v.to_ne_bytes())
                        .collect();
                    let want = hdr::wide_to_srgb8(Rgba16(e), &px, PEAK);
                    let got = Ink::coded(e).words(v);
                    assert!(
                        near(got, [want[0], want[1], want[2]], 1),
                        "{e:?} {v:?}: {got:?} {want:?}"
                    );
                }
            }
        }
    }
}
