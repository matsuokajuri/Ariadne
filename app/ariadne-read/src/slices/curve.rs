//! 一个像素自己的谱线：高光谱图像、元素分布图、质谱成像和天文数据立方，每个像素都带着一整条。

use std::fmt::Write as _;

use specular_decode::Session;
use specular_decode::science::Spectrum;

use super::{now, with_unit};

/// 画得出来的一条谱线。
#[derive(Clone, Debug, PartialEq)]
pub struct Curve {
    /// 描在 1000 × 400 的方框里，上面是大的。
    pub way: String,
    /// 横轴是什么：“波长（nm）”。
    pub name: String,
    /// 横轴两端。
    pub ends: [String; 2],
    /// 最小和最大的值。
    pub range: [String; 2],
}

/// 横着最多分这么多格，一格里只留最低和最高的。
const WIDE: usize = 480;
const ACROSS: f64 = 1000.0;
const TALL: f64 = 400.0;

/// 画面上第（`x`，`y`）个像素的谱线；没有的返回 `None`。
pub fn curve(s: &dyn Session, x: u32, y: u32) -> Option<Curve> {
    let own = now(s)?;
    let all = own.session.science()?.spectra.as_ref()?;
    let one = all.at(x, y, &own.index)?;
    let (name, unit) = all.x_axis();
    let name = crate::spectra::axis(&name);
    let name = match unit.trim() {
        "" => name,
        unit => ariadne_lang::aside(name, unit),
    };
    drawn(&one, name)
}

/// 每个像素都有谱线。
pub fn has_curves(s: &dyn Session) -> bool {
    let own = now(s).and_then(|n| n.session.science());
    own.is_some_and(|c| c.spectra.is_some())
}

fn drawn(s: &Spectrum, name: String) -> Option<Curve> {
    let n = s.y.len();
    let (a, b) = s.x_range()?;
    if n < 2 || !(a.is_finite() && b.is_finite()) || a == b {
        return None;
    }
    let (left, right) = (a.min(b), a.max(b));
    let good = s.y.iter().copied().filter(|v| v.is_finite()).map(f64::from);
    let (low, high) = good.fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), v| {
        (l.min(v), h.max(v))
    });
    if low > high {
        return None;
    }
    // 一根根的峰从零画起；一条平线画在中间。
    let floor = if s.sticks { low.min(0.0) } else { low };
    let (floor, tall) = match high - floor {
        d if d > 0.0 => (floor, d),
        _ => (floor - 0.5, 1.0),
    };
    let across = |k: usize| ((s.x_at(k) - left) / (right - left)).clamp(0.0, 1.0) * ACROSS;
    let up = |v: f32| TALL - (f64::from(v) - floor) / tall * TALL;
    let mut way = String::new();
    if s.sticks {
        // 同一格里只留最高的。
        let mut best = vec![None::<f32>; WIDE + 1];
        for (k, v) in s.y.iter().enumerate().filter(|(_, v)| v.is_finite()) {
            let x = across(k);
            if x.is_finite() {
                let own = &mut best[(x / ACROSS * WIDE as f64) as usize];
                *own = Some(own.map_or(*v, |o| o.max(*v)));
            }
        }
        for (i, v) in best.iter().enumerate() {
            if let Some(v) = v {
                let x = i as f64 / WIDE as f64 * ACROSS;
                let _ = write!(way, "M{x:.1} {:.1}L{x:.1} {:.1}", up(0.0), up(*v));
            }
        }
    } else {
        let mut pen = false;
        let each = n.div_ceil(WIDE);
        for (i, part) in s.y.chunks(each).enumerate() {
            let own = part.iter().enumerate().filter(|(_, v)| v.is_finite());
            let own = own.map(|(k, v)| (i * each + k, *v));
            let low = own.clone().min_by(|a, b| a.1.total_cmp(&b.1));
            let high = own.max_by(|a, b| a.1.total_cmp(&b.1));
            // 没有数据的地方断开。
            let (Some(p), Some(q)) = (low, high) else {
                pen = false;
                continue;
            };
            let two = [
                if p.0 <= q.0 { p } else { q },
                if p.0 <= q.0 { q } else { p },
            ];
            for (k, v) in &two[..if p.0 == q.0 { 1 } else { 2 }] {
                let x = across(*k);
                if x.is_finite() {
                    let _ = write!(way, "{}{x:.1} {:.1}", if pen { 'L' } else { 'M' }, up(*v));
                    pen = true;
                }
            }
        }
    }
    Some(Curve {
        way,
        name,
        ends: [with_unit(left, ""), with_unit(right, "")],
        range: [with_unit(low, ""), with_unit(high, "")],
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use specular_core::Source;
    use specular_decode::science::SpectrumX;

    use super::*;

    /// 2 × 1 个像素、4 个波长的 FITS 立方。
    fn cube() -> Vec<u8> {
        let cards = [
            "SIMPLE  =                    T",
            "BITPIX  =                   16",
            "NAXIS   =                    3",
            "NAXIS1  =                    2",
            "NAXIS2  =                    1",
            "NAXIS3  =                    4",
            "CTYPE3  = 'WAVE    '",
            "CUNIT3  = 'nm      '",
            "CRPIX3  =                  1.0",
            "CRVAL3  =                400.0",
            "CDELT3  =                100.0",
            "END",
        ];
        let mut b: Vec<u8> = cards
            .iter()
            .flat_map(|c| format!("{c:<80}").into_bytes())
            .collect();
        b.resize(2880, b' ');
        for v in [1i16, 10, 2, 40, 3, 20, 4, 30] {
            b.extend(v.to_be_bytes());
        }
        b.resize(5760, 0);
        b
    }

    #[test]
    fn a_cube_has_one_for_every_pixel() {
        let own = Arc::new(Source::from_vec("a.fits", cube()));
        let s = crate::open(own).unwrap();
        assert!(has_curves(&*s));
        let c = curve(&*s, 1, 0).unwrap();
        assert_eq!(c.range, ["10", "40"]);
        assert_eq!(c.way.matches('L').count(), 3);
        assert!(c.way.starts_with("M0.0 400.0L333.3 0.0"), "{}", c.way);
        assert!(curve(&*s, 2, 0).is_none());
    }

    fn of(y: Vec<f32>, x: Vec<f64>, sticks: bool) -> Option<Curve> {
        let x = SpectrumX::Values(x.into());
        drawn(&Spectrum { y, x, sticks }, String::new())
    }

    #[test]
    fn gaps_order_and_long_ones() {
        // 从大到小的波长也从左往右由小到大。
        let c = of(vec![4.0, f32::NAN, 1.0], vec![700.0, 600.0, 500.0], false).unwrap();
        assert_eq!(c.ends, ["500", "700"]);
        assert_eq!(c.way, "M1000.0 0.0M0.0 400.0");
        assert!(of(vec![f32::NAN; 3], vec![1.0, 2.0, 3.0], false).is_none());
        assert!(of(vec![1.0], vec![1.0], false).is_none());
        let flat = of(vec![5.0; 2], vec![1.0, 2.0], false).unwrap();
        assert_eq!(flat.way, "M0.0 200.0L1000.0 200.0");
        let mut long = vec![0.0; 100_000];
        long[77_777] = 9.0;
        let c = of(long, (0..100_000).map(f64::from).collect(), false).unwrap();
        assert!(c.way.contains(" 0.0") && c.way.len() < 20_000);
        let c = of(vec![2.0, 8.0], vec![100.0, 300.0], true).unwrap();
        assert_eq!(c.way, "M0.0 400.0L0.0 300.0M1000.0 400.0L1000.0 0.0");
    }
}
