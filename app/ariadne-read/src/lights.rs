//! 可变光照的图像（PTM、RTI、Relight）：文物、碑刻从许多个方向照着拍过，换个方向的光，
//! 刻痕和起伏就看得出来。

use ariadne_lang::{Key, key};
use rayon::prelude::*;
use specular_core::{CancelToken, Raster};
use specular_decode::specular_rti::{Look, Mode, Rti};
use specular_decode::{DecodeError, Result, Session};

/// 光从哪儿来、怎么显示。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    /// 从图像上方起，顺时针转了多少度。
    pub azimuth: f32,
    /// 离表面多高：90 度是正对着照，0 度是贴着表面照。
    pub height: f32,
    /// [`WAYS`] 里的第几种。
    pub way: usize,
}

impl Default for Light {
    fn default() -> Light {
        Light {
            azimuth: 0.0,
            height: 90.0,
            way: 0,
        }
    }
}

impl Light {
    /// 从正上方看下来，光在圆盘的哪儿：右边、上边是正的，圆边是贴着表面照。
    pub fn at(self) -> (f32, f32) {
        let r = self.height.to_radians().cos();
        let (s, c) = self.azimuth.to_radians().sin_cos();
        (r * s, r * c)
    }

    /// 光挪到圆盘的这儿；正中间时方位不变。
    pub fn put(&mut self, x: f32, y: f32) {
        let r = x.hypot(y).min(1.0);
        self.height = r.acos().to_degrees();
        if r > 0.01 {
            self.azimuth = x.atan2(y).to_degrees().rem_euclid(360.0);
        }
    }
}

/// 显示的方式。
pub const WAYS: [(Mode, Key); 4] = [
    (Mode::Default, key!("原始色彩")),
    (Mode::Specular, key!("镜面高光")),
    (Mode::DiffuseGain, key!("增强起伏")),
    (Mode::Normals, key!("表面朝向")),
];

/// 能换光照的图像。
pub fn has(s: &dyn Session) -> bool {
    s.rti().is_some()
}

/// 换一盏灯照；不是这种图像的返回 `None`。
pub fn relit(s: &dyn Session, light: Light, cancel: &CancelToken) -> Option<Result<Raster>> {
    Some(relight(&*s.rti()?, light, cancel))
}

fn relight(own: &Rti, light: Light, cancel: &CancelToken) -> Result<Raster> {
    let look = Look {
        light: Look::light_from_disk(light.at().0, light.at().1),
        mode: WAYS.get(light.way).map_or(Mode::Default, |w| w.0),
        ..Look::default()
    };
    let ready = own.prepare(&look);
    let (w, h) = (own.width as usize, own.height as usize);
    let mut data = Vec::new();
    let room = w.checked_mul(h).and_then(|n| n.checked_mul(4));
    let room = room.filter(|n| data.try_reserve_exact(*n).is_ok());
    data.resize(room.ok_or(DecodeError::TooLarge)?, 255);
    let rows = data.par_chunks_exact_mut((w * 4).max(4)).enumerate();
    rows.for_each_init(Vec::new, |values, (y, row)| {
        if cancel.is_cancelled() {
            return;
        }
        for (x, px) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            own.values(x as u32, y as u32, values);
            let [r, g, b] =
                Rti::shade(&ready, values).map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
            *px = [r, g, b, 255];
        }
    });
    if cancel.is_cancelled() {
        return Err(DecodeError::Cancelled);
    }
    Ok(crate::page::raster(
        data,
        (0, 0),
        (own.width, own.height),
        1,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn a_light_moves_over_the_disc() {
        let mut l = Light::default();
        assert!(l.at().0.abs() < 1e-6 && l.at().1.abs() < 1e-6);
        l.put(0.5, 0.0);
        assert!((l.azimuth - 90.0).abs() < 1e-3 && (l.height - 60.0).abs() < 1e-3);
        assert!((l.at().0 - 0.5).abs() < 1e-5 && l.at().1.abs() < 1e-5);
        l.put(0.0, 0.0);
        assert!((l.azimuth - 90.0).abs() < 1e-3 && (l.height - 90.0).abs() < 1e-3);
        l.put(-3.0, 0.0);
        assert!((l.azimuth - 270.0).abs() < 1e-3 && l.height.abs() < 1e-3);
    }

    #[test]
    fn a_surface_under_another_light() {
        let b = include_bytes!("../../../crates/formats/specular-rti/tests/data/ptm_lrgb.ptm");
        let source = Arc::new(specular_core::Source::from_vec("刻文.ptm", b.to_vec()));
        let s = crate::open(source).unwrap();
        assert!(has(&*s));
        let with = |light| relit(&*s, light, &CancelToken::new()).unwrap().unwrap();
        let above = with(Light::default());
        let req = specular_decode::DecodeRequest::full(1);
        let own = s.decode(&req, &CancelToken::new()).unwrap();
        assert_eq!(above.planes[0].data, own.planes[0].data);
        let side = with(Light {
            azimuth: 45.0,
            height: 20.0,
            way: 0,
        });
        assert_ne!(above.planes[0].data, side.planes[0].data);
        for way in 1..WAYS.len() {
            let own = with(Light {
                way,
                ..Light::default()
            });
            assert_ne!(above.planes[0].data, own.planes[0].data, "{way}");
        }
    }
}
