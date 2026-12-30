//! Photoshop 的渐变（`.grd`，第五版）。

use ariadne_lang::tf;
use specular_decode::Result;
use specular_drawpage::Stop;
use specular_psd::{Desc, Value, descriptor, lab_to_srgb8};

use super::{Own, Tile, named};

/// 位置写到这么多。
const WHOLE: f64 = 4096.0;

/// 文件坏了的给 `None`。
pub fn read(b: &[u8], told: &mut Vec<String>) -> Result<Option<Vec<Tile>>> {
    let version = b.get(5).copied().unwrap_or(0);
    if version < 5 {
        let own = tf!("不支持 Photoshop 渐变第 {version} 版", version);
        return Err(crate::told(&own));
    }
    let Some((set, _)) = b.get(10..).and_then(descriptor) else {
        return Ok(None);
    };
    let mut noise = 0u64;
    let mut out = Vec::new();
    for one in set.list(b"GrdL") {
        let Value::Obj(one) = one else { continue };
        let Some(own) = one.obj(b"Grad") else {
            continue;
        };
        let name = named(own.text(b"Nm  ").unwrap_or_default());
        let stops = stops(own);
        if stops.is_empty() {
            noise += 1;
        }
        out.push(Tile {
            name,
            note: String::new(),
            own: match stops.len() {
                0 => Own::None,
                _ => Own::Ramp(stops),
            },
        });
    }
    if noise > 0 {
        told.push(tf!("未显示的杂色渐变：{n}", n = noise));
    }
    Ok(Some(out))
}

/// 一个点：在哪里（0 到 1）、和前一个点之间的中点（0 到 1）、值。
type Dot<const N: usize> = (f64, f64, [f64; N]);

/// `at` 处的值。
fn mixed<const N: usize>(all: &[Dot<N>], at: f64) -> [f64; N] {
    let i = all.partition_point(|d| d.0 <= at);
    let (Some(a), Some(b)) = (i.checked_sub(1).map(|i| &all[i]), all.get(i)) else {
        return all.get(i.saturating_sub(1)).map_or([0.0; N], |d| d.2);
    };
    let k = (at - a.0) / (b.0 - a.0).max(1e-9);
    let half = b.1.clamp(0.01, 0.99);
    let k = if k < half {
        k / half * 0.5
    } else {
        0.5 + (k - half) / (1.0 - half) * 0.5
    };
    std::array::from_fn(|n| a.2[n] + (b.2[n] - a.2[n]) * k)
}

fn stops(own: &Desc) -> Vec<Stop> {
    let dots = |name: &[u8]| -> Vec<(f64, f64, Desc)> {
        let all = own.list(name).iter().filter_map(|v| match v {
            Value::Obj(d) => Some((
                (d.num(b"Lctn")? / WHOLE).clamp(0.0, 1.0),
                d.num(b"Mdpn").unwrap_or(50.0) / 100.0,
                d.clone(),
            )),
            _ => None,
        });
        let mut all: Vec<_> = all.collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        all
    };
    let inks: Vec<Dot<3>> = dots(b"Clrs")
        .into_iter()
        .map(|(at, half, d)| (at, half, colour(&d)))
        .collect();
    if inks.is_empty() {
        return Vec::new();
    }
    let clear: Vec<Dot<1>> = dots(b"Trns")
        .into_iter()
        .map(|(at, half, d)| (at, half, [d.num(b"Opct").unwrap_or(100.0) / 100.0]))
        .collect();
    // 两串点和它们的中点都要有。
    let mut at = vec![0.0, 1.0];
    let mut add = |all: &mut dyn Iterator<Item = (f64, f64)>| {
        let mut last = None;
        for (p, half) in all {
            if let Some(l) = last.replace(p) {
                at.push(l + (p - l) * half);
            }
            at.push(p);
        }
    };
    add(&mut inks.iter().map(|d| (d.0, d.1)));
    add(&mut clear.iter().map(|d| (d.0, d.1)));
    at.sort_by(f64::total_cmp);
    at.dedup();
    at.into_iter()
        .map(|p| {
            let c = mixed(&inks, p);
            let a = if clear.is_empty() {
                1.0
            } else {
                mixed(&clear, p)[0]
            };
            let [r, g, b, a] = [c[0], c[1], c[2], a].map(|v| (v * 255.0).round() as u8);
            Stop {
                offset: p as f32,
                color: [r, g, b, a],
            }
        })
        .collect()
}

/// 0 到 1 的红绿蓝。
fn colour(dot: &Desc) -> [f64; 3] {
    // 跟着前景色、背景色走的：默认是黑和白。
    match dot.enum_value(b"Type") {
        Some(b"FrgC") => return [0.0; 3],
        Some(b"BckC") => return [1.0; 3],
        _ => {}
    }
    let Some(own) = dot.obj(b"Clr ") else {
        return [0.0; 3];
    };
    let get = |k: &[u8]| own.num(k).unwrap_or(0.0);
    let out = match &*own.class {
        b"HSBC" => {
            let (h, s, v) = (
                get(b"H   ") / 60.0,
                get(b"Strt") / 100.0,
                get(b"Brgh") / 100.0,
            );
            [5.0, 3.0, 1.0].map(|n: f64| {
                let k = (n + h).rem_euclid(6.0);
                v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)
            })
        }
        b"CMYC" => {
            let left = 1.0 - get(b"Blck") / 100.0;
            [&b"Cyn "[..], b"Mgnt", b"Ylw "].map(|k| (1.0 - get(k) / 100.0) * left)
        }
        b"Grsc" => [1.0 - get(b"Gry ") / 100.0; 3],
        b"LbCl" => {
            let own = lab_to_srgb8(
                get(b"Lmnc") as f32,
                get(b"A   ") as f32,
                get(b"B   ") as f32,
            );
            own.map(|v| f64::from(v) / 255.0)
        }
        _ => {
            let green = own.num(b"Grn ").unwrap_or(0.0);
            [get(b"Rd  ") / 255.0, green / 255.0, get(b"Bl  ") / 255.0]
        }
    };
    out.map(|v| v.clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn midpoints_bend_the_way() {
        let all = [(0.0, 0.5, [0.0]), (1.0, 0.25, [1.0])];
        assert_eq!(mixed(&all, 0.25), [0.5]);
        assert_eq!(mixed(&all, 0.0), [0.0]);
        assert_eq!(mixed(&all, 1.0), [1.0]);
        assert!((mixed(&all, 0.625)[0] - 0.75).abs() < 1e-9);
    }
}
