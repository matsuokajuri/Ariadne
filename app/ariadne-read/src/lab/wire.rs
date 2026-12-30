//! 雷尼绍 WiRE 的拉曼光谱（`.wdf`）：一段接一段，每段开头是四个字母的名字和长度。
//! `XLST` 是横轴，`DATA` 是所有的谱挨着放。

use ariadne_lang::t;
use specular_decode::specular_spectra::{Axis, Spectra, Technique};

use super::{PAGES, Read, facts, int, low, number, plot, single, singles, size, waves, word};

pub fn is(b: &[u8]) -> bool {
    b.starts_with(b"WDF1")
}

/// 一段的内容，不算开头十六个字节。
fn part<'a>(b: &'a [u8], name: &[u8; 4]) -> Option<&'a [u8]> {
    let mut at = 0usize;
    loop {
        let long = usize::try_from(u64::from_le_bytes(low(b, at + 8)?)).ok()?;
        if long < 16 {
            return None;
        }
        let end = at.checked_add(long)?;
        if b[at..].starts_with(name) {
            return b.get(at + 16..end.min(b.len()));
        }
        at = end;
    }
}

fn axis(unit: u32) -> (Axis, Technique) {
    let raman = Technique::Raman;
    match unit {
        1 => (waves(true), raman),
        2 => (waves(false), Technique::Infrared),
        3 => (Axis::new("Wavelength", "nm", false), Technique::Other),
        4 => (Axis::new("Photon energy", "eV", false), Technique::Other),
        5 => (Axis::new("Wavelength", "µm", false), Technique::Other),
        _ => (Axis::new("X", "", false), raman),
    }
}

pub fn read(b: &[u8]) -> Read {
    let points = size(b, 60).filter(|n| *n > 0)?;
    let count = usize::try_from(u64::from_le_bytes(low(b, 72)?)).ok()?;
    let list = part(b, b"XLST")?;
    let at = singles(list.get(8..)?.get(..points.checked_mul(4)?)?);
    let (x, technique) = axis(int(list, 4)?);
    let data = part(b, b"DATA")?;
    let title = word(b, 240, 160);
    let pages = (data.chunks_exact(points * 4))
        .take(count.min(PAGES))
        .enumerate()
        .map(|(i, own)| {
            let name = match count {
                1 => title.clone().unwrap_or_default(),
                _ => format!("{}", i + 1),
            };
            let y = Axis::new("Intensity", "", false);
            plot(name, x.clone(), y, at.clone(), singles(own))
        })
        .collect::<Vec<_>>();
    let mut facts = facts("WiRE", technique);
    facts.title = title;
    facts.origin = word(b, 208, 32);
    facts.instrument = word(b, 96, 24);
    let scans = int(b, 80).filter(|n| *n > 0);
    (facts.fields).extend(scans.map(|n| (t!("扫描次数").to_owned(), n.to_string())));
    let laser = single(b, 156).filter(|v| *v > 0.0);
    (facts.fields)
        .extend(laser.map(|v| (t!("激发波数").to_owned(), format!("{} cm⁻¹", number(v)))));
    if pages.len() < count.min(PAGES) {
        facts.warnings.push("truncated".to_owned());
    }
    Some(Spectra { facts, pages })
}
