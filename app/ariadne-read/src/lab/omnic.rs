//! 赛默飞 OMNIC：开头一张表写着各段在哪儿，2 号是谱图的头，3 号是一串单精度的数。
//! `.spg` 是好几张谱图放在一起。

use ariadne_lang::t;
use specular_decode::specular_spectra::{Axis, Spectra, Technique};

use super::{PAGES, Read, even, facts, int, number, plot, single, singles, size, waves, word};

pub fn is(b: &[u8]) -> bool {
    b.starts_with(b"Spectral Data File")
}

/// 1899-12-31 到 1970-01-01 的天数。
const EPOCH: i64 = 25_568;

/// 那天起多少秒，写成日期。
fn date(s: u32) -> Option<String> {
    let s = i64::from(s);
    let (y, m, d) = crate::office::civil(s / 86_400 - EPOCH);
    let s = s % 86_400;
    (y >= 1970).then(|| format!("{y:04}-{m:02}-{d:02} {:02}:{:02}", s / 3600, s / 60 % 60))
}

fn x_axis(code: u8) -> (Axis, Technique) {
    match code {
        1 => (waves(false), Technique::Infrared),
        2 => (Axis::new("Data point", "", false), Technique::Other),
        3 => (Axis::new("Wavelength", "nm", false), Technique::UvVis),
        4 => (Axis::new("Wavelength", "µm", false), Technique::Infrared),
        32 => (waves(true), Technique::Raman),
        _ => (Axis::new("X", "", false), Technique::Other),
    }
}

fn y_axis(code: u8) -> Axis {
    let (title, unit) = match code {
        11 => ("Reflectance", "%"),
        12 => ("log(1/R)", ""),
        15 => ("Single beam", ""),
        16 => ("Transmittance", "%"),
        17 => ("Absorbance", ""),
        20 => ("Kubelka-Munk", ""),
        21 => ("Reflectance", ""),
        22 => ("Signal", "V"),
        26 => ("Photoacoustic", ""),
        _ => ("Intensity", ""),
    };
    Axis::new(title, unit, false)
}

pub fn read(b: &[u8]) -> Read {
    // 每段：号码、在哪儿、多长。
    let count = usize::from(u16::from_le_bytes(super::low(b, 294)?));
    let rows: Vec<(u8, usize, usize)> = (0..count)
        .map_while(|i| {
            let at = 304 + i * 16;
            Some((*b.get(at)?, size(b, at + 2)?, size(b, at + 6)?))
        })
        .collect();
    let all = |key: u8| rows.iter().filter(move |r| r.0 == key);
    let heads: Vec<usize> = all(2).map(|r| r.1).collect();
    let titles: Vec<usize> = all(0x6B).map(|r| r.1).collect();
    let several = all(3).count() > 1;
    let name = word(b, 30, 256);
    let mut pages = Vec::new();
    let mut kind = Technique::Other;
    let mut fields = Vec::new();
    for (i, (_, from, len)) in all(3).take(PAGES).enumerate() {
        let Some(head) = heads.get(i) else { break };
        let end = from.saturating_add(*len).min(b.len());
        let mut y = singles(b.get(*from..end)?);
        let n = size(b, head + 4)?;
        if n > 0 && n < y.len() {
            y.truncate(n);
        }
        let (x, technique) = x_axis(*b.get(head + 8)?);
        let (first, last) = (single(b, head + 16)?, single(b, head + 20)?);
        if i == 0 {
            kind = technique;
            let scans = |at: usize| int(b, head + at).filter(|n| *n > 0);
            fields.extend(scans(36).map(|n| (t!("扫描次数").to_owned(), n.to_string())));
            fields.extend(scans(52).map(|n| (t!("背景扫描次数").to_owned(), n.to_string())));
            let laser = single(b, head + 96).filter(|v| technique == Technique::Raman && *v > 0.0);
            fields
                .extend(laser.map(|v| (t!("激发波数").to_owned(), format!("{} cm⁻¹", number(v)))));
        }
        let own = titles
            .get(i)
            .filter(|_| several)
            .and_then(|t| word(b, *t, 256));
        let title = own.or_else(|| name.clone()).unwrap_or_default();
        let at = even(first, last, y.len());
        pages.push(plot(title, x, y_axis(*b.get(head + 12)?), at, y));
    }
    let mut facts = facts("OMNIC", kind);
    facts.title = name;
    // 几张放在一起的，时间写在各自的名字后面。
    let when = match titles.first().filter(|_| several) {
        Some(at) => int(b, at + 256),
        None => int(b, 296),
    };
    facts.date = when.and_then(date);
    facts.fields = fields;
    Some(Spectra { facts, pages })
}
