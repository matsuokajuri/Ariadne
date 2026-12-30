//! 色卡：换成 Photoshop 的色板（`.aco`）交给上游显示。

use serde_json::Value;

use super::{Take, named};
use crate::office::xml::Package;

/// 一种颜色：种类（0 红绿蓝、2 印刷四色、7 Lab）、四个数、名字。
type Ink = (u16, [u16; 4], String);

fn written(all: &[Ink]) -> Option<Vec<u8>> {
    let count = u16::try_from(all.len()).ok().filter(|n| *n > 0)?;
    let mut out = Vec::new();
    for version in [1u16, 2] {
        out.extend(version.to_be_bytes());
        out.extend(count.to_be_bytes());
        for (space, parts, name) in all {
            out.extend(space.to_be_bytes());
            out.extend(parts.iter().flat_map(|p| p.to_be_bytes()));
            if version == 2 {
                let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
                out.extend((name.len() as u32).to_be_bytes());
                out.extend(name.iter().flat_map(|c| c.to_be_bytes()));
            }
        }
    }
    Some(out)
}

/// Photoshop 的色标簿（`.acb`）：潘通之类。
pub fn adobe(b: &[u8]) -> Option<Vec<u8>> {
    let mut t = Take(b.get(8..)?);
    let _title = t.text()?;
    // 名字前后各加什么。
    let [before, after] = [t.text()?, t.text()?].map(|s| {
        let own = s.strip_prefix("$$$").and_then(|s| s.split_once('='));
        own.map_or(s.clone(), |s| s.1.to_owned())
    });
    let _about = t.text()?;
    let count = t.short()?;
    t.bytes(4)?;
    let space = t.short()?;
    let mut all = Vec::new();
    for _ in 0..count {
        let Some(name) = t.text() else { break };
        if t.bytes(6).is_none() {
            break;
        }
        let Some(own) = t.bytes(if space == 2 { 4 } else { 3 }) else {
            break;
        };
        // 空的只用来占位。
        if name.is_empty() {
            continue;
        }
        let wide = |i: usize| own.get(i).map_or(0, |v| u16::from(*v) * 257);
        let parts = if space == 7 {
            let l = f64::from(own[0]) / 255.0 * 10000.0;
            let side = |v: u8| ((i16::from(v) - 128) * 100).cast_unsigned();
            [l.round() as u16, side(own[1]), side(own[2]), 0]
        } else {
            [0, 1, 2, 3].map(wide)
        };
        all.push((space, parts, format!("{before}{}{after}", named(&name))));
    }
    written(&all)
}

/// Procreate 的调色板（`.swatches`）。
pub fn procreate(b: &[u8]) -> Option<Vec<u8>> {
    let pack = Package::open(b.to_vec())?;
    let v: Value = serde_json::from_slice(&pack.read("Swatches.json")?).ok()?;
    let one = v.as_array().and_then(|a| a.first()).unwrap_or(&v);
    let all = one.get("swatches")?.as_array()?;
    let all: Vec<Ink> = all
        .iter()
        .filter(|s| s.is_object())
        .map(|s| {
            let get = |k: &str| s.get(k).and_then(Value::as_f64).unwrap_or(0.0);
            let (h, sat, v) = (get("hue") * 6.0, get("saturation"), get("brightness"));
            let [r, g, b] = [5.0, 3.0, 1.0].map(|n: f64| {
                let k = (n + h).rem_euclid(6.0);
                let v = v - v * sat * k.min(4.0 - k).clamp(0.0, 1.0);
                (v.clamp(0.0, 1.0) * 65535.0).round() as u16
            });
            (0, [r, g, b, 0], String::new())
        })
        .collect();
    written(&all)
}

/// `.pal`：Paint Shop Pro 的是文字，Windows 的是 RIFF。
pub fn is_table(b: &[u8]) -> bool {
    b.starts_with(b"JASC-PAL") || b.starts_with(b"RIFF") && b.get(8..16) == Some(b"PAL data")
}

pub fn table(b: &[u8]) -> Option<Vec<u8>> {
    let ink = |c: [u8; 3]| {
        let [r, g, b] = c.map(|v| u16::from(v) * 257);
        (0, [r, g, b, 0], String::new())
    };
    let all: Vec<Ink> = if b.starts_with(b"RIFF") {
        let count = usize::from(u16::from_le_bytes(*b.get(22..)?.first_chunk()?));
        let own = b.get(24..)?.as_chunks::<4>().0;
        own.iter()
            .take(count)
            .map(|c| ink([c[0], c[1], c[2]]))
            .collect()
    } else {
        // 头三行是记号、版本和多少种颜色。
        let text = String::from_utf8_lossy(b);
        let lines = text.lines().skip(3);
        lines
            .filter_map(|l| {
                let mut all = l.split_whitespace().map_while(|v| v.parse().ok());
                Some(ink([all.next()?, all.next()?, all.next()?]))
            })
            .collect()
    };
    written(&all)
}
