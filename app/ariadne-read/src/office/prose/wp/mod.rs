//! WordPerfect 的文档：DOS、Windows 的 4.2、5.x、6–X 版和 Mac 的 2–3.5 版。
//!
//! 格式没有公开的完整说明，这里照 libwpd（MPL 2.0 / LGPL 2.1+）认得的那些码来读；
//! 不认得的码按它自己写的长度跳过去。各版本的码不一样，读出来以后都交给 [`flow::Flow`]。

mod five;
mod flow;
mod four;
mod mac;
mod sets;
mod six;

use ariadne_lang::t;
use specular_decode::DecodeError;

use super::Rgb;
use crate::office::xml::Package;

pub use six::plain;

/// 1/1200 英寸换成磅。
const UNIT: f64 = 72.0 / 1200.0;

/// 套在 OLE 文件里的正文。
const STREAM: &str = "PerfectOffice_MAIN";

pub fn sniff(b: &[u8]) -> bool {
    kind(b).is_some() || inside(b).is_some()
}

/// 4.2 版没有文件头，只能看里面的码写得对不对；名字也像的才去认。
pub fn is_old(name: &std::path::Path, b: &[u8]) -> bool {
    let ext = name
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    matches!(ext.as_str(), "wp" | "wp4" | "wpd" | "wpt" | "wpw") && four::sniff(b)
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Five,
    Six,
    Mac,
}

fn kind(b: &[u8]) -> Option<Kind> {
    if b.get(1..4) != Some(b"WPC") {
        return None;
    }
    match (b.get(9)?, b.get(10)?) {
        (0x0A, 0) => Some(Kind::Five),
        (0x0A, 2) => Some(Kind::Six),
        (0x2C, 2..=4) => Some(Kind::Mac),
        _ => None,
    }
}

fn inside(b: &[u8]) -> Option<Vec<u8>> {
    if !specular_cfb::sniff(b) {
        return None;
    }
    let v = specular_cfb::Cfb::open(b).ok()?.read(STREAM).ok()?;
    let v = v.into_owned();
    kind(&v).is_some().then_some(v)
}

pub fn convert(b: &[u8]) -> Result<Package, DecodeError> {
    let own;
    let (b, kind) = match kind(b) {
        Some(k) => (b, k),
        None => match inside(b) {
            Some(v) => {
                own = v;
                (&own[..], kind(&own).ok_or_else(crate::broken)?)
            }
            None => return Ok(four::read(b)),
        },
    };
    if le2(b, 12) != 0 {
        return Err(crate::told(t!(
            "文档设置了密码，目前无法打开加密的 WordPerfect 文档"
        )));
    }
    let body = b.get(le4(b, 4)..).ok_or_else(crate::broken)?;
    Ok(match kind {
        Kind::Five => five::read(b, body),
        Kind::Six => six::read(b, body),
        Kind::Mac => mac::read(b, body),
    })
}

// 读数：越界的当作 0。

fn u1(b: &[u8], at: usize) -> usize {
    b.get(at).map_or(0, |v| usize::from(*v))
}

fn le2(b: &[u8], at: usize) -> usize {
    u1(b, at) | u1(b, at + 1) << 8
}

fn le4(b: &[u8], at: usize) -> usize {
    le2(b, at) | le2(b, at + 2) << 16
}

fn be2(b: &[u8], at: usize) -> usize {
    u1(b, at) << 8 | u1(b, at + 1)
}

fn be4(b: &[u8], at: usize) -> usize {
    be2(b, at) << 16 | be2(b, at + 2)
}

/// 有正负的 1/1200 英寸，换成磅。
fn signed(v: usize) -> f64 {
    f64::from(v as u16 as i16) * UNIT
}

/// 高 16 位是整数、低 16 位是小数的。
fn fixed(v: usize) -> f64 {
    f64::from(v as u32 as i32) / 65536.0
}

/// 颜色后面还有一个百分数：越小越淡。
fn shaded(b: &[u8], at: usize) -> Rgb {
    let k = (u1(b, at + 3) as f64 / 100.0).min(1.0);
    [0, 1, 2].map(|i| (255.0 + (u1(b, at + i) as f64 - 255.0) * k).round() as u8)
}

/// 填充的前景、背景两种颜色混起来是什么。
fn mixed(b: &[u8], at: usize) -> Rgb {
    // 全是 0 的其实是白。
    let one = |at: usize| {
        let c = [0, 1, 2, 3].map(|i| u1(b, at + i) as f64);
        if c == [0.0; 4] {
            [255.0, 255.0, 255.0, 100.0]
        } else {
            c
        }
    };
    let (f, g) = (one(at), one(at + 4));
    let (k, m) = (f[3] / 100.0, ((g[3] - f[3]) / 100.0).max(0.0));
    [0, 1, 2].map(|i| (f[i] * k + g[i] * m).clamp(0.0, 255.0) as u8)
}

/// 字体名字后面常跟着粗细、字符集之类的说明，去掉。
fn font_name(s: &str) -> String {
    const TAIL: [&str; 22] = [
        "bold",
        "book",
        "demi",
        "extrabold",
        "heavy",
        "italic",
        "light",
        "medium",
        "normal",
        "oblique",
        "regular",
        "roman",
        "standard",
        "thin",
        "bd",
        "it",
        "bt",
        "(scalable)",
        "(tt)",
        "(type 1)",
        "(speedo)",
        "10cpi",
    ];
    let mut s = s.trim();
    if let Some(at) = s.find("-WP") {
        s = s[..at].trim_end();
    }
    while let Some((head, last)) = s.rsplit_once([' ', '-']) {
        // “Times New Roman”“Times Roman”里的 Roman 是名字。
        let own = last.eq_ignore_ascii_case("roman") && head.to_lowercase().contains("times");
        if own || !TAIL.iter().any(|t| last.eq_ignore_ascii_case(t)) {
            break;
        }
        s = head.trim_end_matches([' ', '-']);
    }
    // 打印机里的老字体，换成 Windows 上一样宽的。
    const OLD: [(&str, &str); 14] = [
        ("times new roman", ""),
        ("courier", "Courier New"),
        ("line printer", "Courier New"),
        ("letter gothic", "Courier New"),
        ("prestige", "Courier New"),
        ("roman 10cpi", "Courier New"),
        ("times", "Times New Roman"),
        ("tms rmn", "Times New Roman"),
        ("cg times", "Times New Roman"),
        ("dutch", "Times New Roman"),
        ("helv", "Arial"),
        ("swiss", "Arial"),
        ("univers", "Arial"),
        ("cg triumvirate", "Arial"),
    ];
    let low = s.to_lowercase();
    match OLD.iter().find(|o| low.starts_with(o.0)) {
        Some((_, to)) if !to.is_empty() => (*to).to_owned(),
        _ => s.to_owned(),
    }
}

#[cfg(test)]
mod tests;
