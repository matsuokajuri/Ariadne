//! 实验室仪器自己的谱图文件：OMNIC 的红外和拉曼（`.spa`、`.spg`）、布鲁克 OPUS、雷尼绍的拉曼
//! （`.wdf`）、珀金埃尔默的红外和紫外（`.sp`）、X 射线粉末衍射（布鲁克 `.raw`、`.brml`，帕纳科 `.xrdml`），和两三列数的文字（`.xy`、`.xye`、`.dpt`、`.chi`）。
//! 读成上游画谱图用的模型，坐标轴、峰和读数都由它来。

mod elmer;
mod omnic;
mod opus;
mod powder;
mod wire;

use std::sync::Arc;

use specular_core::Source;
use specular_decode::specular_spectra::{Axis, Facts, Plot, Spectra, Technique, Trace};
use specular_decode::{Format, Result, Session};

/// 一份文件里最多读出这么多张谱图。
const PAGES: usize = 20_000;

type Read = Option<Spectra>;

fn reader(ext: &str, b: &[u8]) -> Option<fn(&[u8]) -> Read> {
    Some(match ext {
        _ if omnic::is(b) => omnic::read,
        _ if opus::is(b) => opus::read,
        _ if wire::is(b) => wire::read,
        _ if elmer::is(b) => elmer::read,
        _ if powder::is_raw(b) => powder::raw,
        "xrdml" => powder::xrdml,
        "brml" => powder::brml,
        "xy" | "xye" | "dpt" | "chi" => powder::columns,
        _ => return None,
    })
}

/// 开头是一行行的数。
pub fn is_columns(b: &[u8]) -> bool {
    let head = b.iter().take_while(|c| !matches!(c, b'\n' | b'\r'));
    let head = String::from_utf8_lossy(&head.copied().collect::<Vec<_>>()).into_owned();
    let mut row = head.split([',', '\t', ' ', ';']).filter(|v| !v.is_empty());
    row.clone().count() == 2 && row.all(|v| v.parse::<f64>().is_ok())
}

pub fn is(ext: &str, b: &[u8]) -> bool {
    reader(ext, b).is_some()
}

/// `None`：里面没有画得出来的。
pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let b = source.bytes();
    let mut own = reader(&crate::extension(source.path()), b)?(b)?;
    own.pages
        .retain(|p| p.traces.iter().any(|t| !t.y.is_empty()));
    let first = own.pages.first()?;
    own.facts.points = first.traces.iter().map(|t| t.y.len() as u64).max()?;
    own.facts.spectra = own.pages.len() as u64;
    let source = Arc::clone(source);
    let own = Arc::new(own);
    Some(specular_decode::spectra_session(source, own, Format::Spc))
}

/// `n` 个点，从 `a` 到 `b` 隔得一样远。
fn even(a: f64, b: f64, n: usize) -> Vec<f64> {
    let step = (b - a) / (n.max(2) - 1) as f64;
    (0..n).map(|i| a + step * i as f64).collect()
}

fn plot(title: String, x: Axis, y: Axis, at: Vec<f64>, values: Vec<f64>) -> Plot {
    Plot {
        title,
        x,
        y,
        traces: vec![Trace {
            name: String::new(),
            x: at,
            y: values,
            sticks: false,
        }],
        ..Plot::default()
    }
}

/// 波数从大到小画；拉曼位移从小到大。
fn waves(raman: bool) -> Axis {
    match raman {
        true => Axis::new("Raman shift", "cm⁻¹", false),
        false => Axis::new("Wavenumber", "cm⁻¹", true),
    }
}

fn low<const N: usize>(b: &[u8], at: usize) -> Option<[u8; N]> {
    b.get(at..at.checked_add(N)?)?.try_into().ok()
}

fn int(b: &[u8], at: usize) -> Option<u32> {
    low(b, at).map(u32::from_le_bytes)
}

fn size(b: &[u8], at: usize) -> Option<usize> {
    usize::try_from(int(b, at)?).ok()
}

fn single(b: &[u8], at: usize) -> Option<f64> {
    low(b, at).map(|v| f64::from(f32::from_le_bytes(v)))
}

fn double(b: &[u8], at: usize) -> Option<f64> {
    low(b, at).map(f64::from_le_bytes)
}

fn singles(b: &[u8]) -> Vec<f64> {
    let all = b.as_chunks::<4>().0.iter();
    all.map(|c| f64::from(f32::from_le_bytes(*c))).collect()
}

/// 一格里的字，到零为止。
fn word(b: &[u8], at: usize, len: usize) -> Option<String> {
    let own = b.get(at..at.checked_add(len)?.min(b.len()))?;
    let own = own.split(|c| *c == 0).next().unwrap_or(own);
    let own = match std::str::from_utf8(own) {
        Ok(s) => s.to_owned(),
        Err(_) => encoding_rs::WINDOWS_1252.decode(own).0.into_owned(),
    };
    let own = own.trim();
    (!own.is_empty()).then(|| own.to_owned())
}

/// 不带多余的零。
fn number(v: f64) -> String {
    let s = format!("{v:.6}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn facts(format: &str, technique: Technique) -> Facts {
    Facts {
        format: format.to_owned(),
        technique,
        ..Facts::default()
    }
}

#[cfg(test)]
mod tests;
