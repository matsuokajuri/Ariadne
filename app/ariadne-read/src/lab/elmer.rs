//! 珀金埃尔默的红外和紫外光谱（`.sp`）：开头四个字母和一段说明，后面一项一项，每项写着号码和
//! 长度。号码 120 的里面套着别的项，照样往下读。

use specular_decode::specular_spectra::{Axis, Spectra, Technique};

use super::{Read, double, even, facts, low, plot, size, waves, word};

pub fn is(b: &[u8]) -> bool {
    b.starts_with(b"PEPE")
}

/// 带长度的字：前两个字节是有多长。
fn label(b: &[u8]) -> Option<String> {
    let n = usize::from(u16::from_le_bytes(low(b, 0)?));
    word(b, 2, n)
}

pub fn read(b: &[u8]) -> Read {
    let mut at = 44;
    let (mut range, mut step, mut points) = (None, None, 0);
    let (mut across, mut up, mut name) = (None, None, None);
    let mut y = Vec::new();
    while let (Some(key), Some(long)) = (low(b, at).map(i16::from_le_bytes), size(b, at + 2)) {
        at += 6;
        // 外面的一层：里面的接着读。
        if key == 120 {
            continue;
        }
        // 别的段（历史、仪器）整个跳过；值前面两个字节是种类。
        let end = at.checked_add(long)?;
        let own = b.get((at + 2).min(b.len())..end.min(b.len()));
        let own = own.unwrap_or_default();
        match key {
            -29838 => range = double(own, 0).zip(double(own, 8)),
            -29836 => step = double(own, 0),
            -29835 => points = size(own, 0)?,
            -29833 => across = label(own),
            -29832 => up = label(own),
            -29827 => name = label(own),
            -29828 => {
                let all = own.get(4..)?.as_chunks::<8>().0.iter();
                y = all.map(|v| f64::from_le_bytes(*v)).collect();
            }
            _ => {}
        }
        at = end;
    }
    if points > 0 {
        y.truncate(points);
    }
    let (first, last) = range?;
    // 横轴照间隔的正负走。
    let (first, last) = match step {
        Some(s) if (s < 0.0) != (last < first) => (last, first),
        _ => (first, last),
    };
    let across = across.unwrap_or_default();
    let (x, technique) = match &*across.to_ascii_lowercase() {
        "cm-1" | "wavenumber" | "wavenumbers" => (waves(false), Technique::Infrared),
        "nm" | "nanometers" => (Axis::new("Wavelength", "nm", false), Technique::UvVis),
        _ => (Axis::new(&*across, "", first > last), Technique::Other),
    };
    let up = up.unwrap_or_default();
    let y_axis = match &*up.to_ascii_uppercase() {
        "%T" => Axis::new("Transmittance", "%", false),
        "%R" => Axis::new("Reflectance", "%", false),
        "A" => Axis::new("Absorbance", "", false),
        "" => Axis::new("Intensity", "", false),
        _ => Axis::new(up, "", false),
    };
    let title = name.or_else(|| word(b, 4, 40));
    let mut facts = facts("PerkinElmer", technique);
    facts.title.clone_from(&title);
    let at = even(first, last, y.len());
    let page = plot(title.unwrap_or_default(), x, y_axis, at, y);
    Some(Spectra {
        facts,
        pages: vec![page],
    })
}
