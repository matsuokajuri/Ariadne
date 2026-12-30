//! 不常见的电子书：UMD、盛大 Bambook（SNB）、FB3、索尼的 LRF、Psion 的 TCR、Palm 上的 zTXT 和 eReader。
//!
//! 都换成一章章的 XHTML，交给排电子书的那一套。

mod bitmap;
mod bzip;
mod fb3;
mod lrf;
mod palm;
mod replica;
pub mod scriv;
mod snb;
mod umd;

pub use replica::replica;

use std::fmt::Write;
use std::io::Read;
use std::sync::Arc;

use ariadne_lang::t;
use specular_core::Source;
use specular_decode::Result;
use specular_epub::{HtmlDoc, HtmlSection};
use specular_textdoc::Charset;

use crate::coding;
use crate::office::xml::escape;

/// 解开以后最多这么大。
const MOST: u64 = 256 << 20;

/// 换成网页；不是这几种的返回 `None`。
pub fn convert(source: &Arc<Source>) -> Option<Result<HtmlDoc>> {
    let b = source.bytes();
    let doc = if umd::sniff(b) {
        umd::read(b)
    } else if snb::sniff(b) {
        snb::read(b)
    } else if lrf::sniff(b) {
        lrf::read(b)
    } else if palm::sniff(b) {
        match palm::read(source) {
            Err(palm::Locked) => {
                return Some(Err(crate::told(t!("文件受版权保护"))));
            }
            Ok(d) => d,
        }
    } else if fb3::sniff(b) {
        fb3::read(b)
    } else {
        return None;
    };
    Some(
        doc.filter(|d| !d.sections.is_empty())
            .ok_or_else(crate::broken),
    )
}

/// 正文的样子：中文书的习惯，段首空两格，段间不空。
const PLAIN: &str = "p{margin:0;text-indent:2em}h1,h2,h3,h4{text-align:center}\
    img{max-width:100%}div.pic{text-align:center}";

/// 一章：标题和一段段的字。标题在正文开头又写了一遍的，不重复。
fn chapter(title: &str, text: &str, id: usize) -> HtmlSection {
    let mut body = String::new();
    let mut headings = Vec::new();
    let title = title.trim();
    if !title.is_empty() {
        let _ = write!(body, "<h2 id=\"c{id}\">{}</h2>", escape(title));
        headings.push((title.to_owned(), format!("c{id}"), 0));
    }
    let lines = text
        .split(['\n', '\u{2029}', '\r'])
        .map(|l| l.trim_matches(|c: char| c.is_whitespace() || c.is_control()));
    let mut first = true;
    for l in lines.filter(|l| !l.is_empty()) {
        if std::mem::take(&mut first) && l == title {
            continue;
        }
        let _ = write!(body, "<p>{}</p>", escape(l));
    }
    HtmlSection { body, headings }
}

/// 解开 zlib；尾巴坏了的，留下已经解开的。
fn unzip(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let _ = flate2::read::ZlibDecoder::new(b)
        .take(MOST)
        .read_to_end(&mut out);
    out
}

/// 没写明编码的文字：用户选了的听用户的，没选的按内容猜。
fn decoded(source: &Arc<Source>, b: &[u8]) -> String {
    let picked = coding::picked(source);
    let set = picked.unwrap_or_else(|| {
        let sample = specular_textdoc::encoding::sample(b);
        specular_textdoc::encoding::detect(&sample, false, None)
            .map_or(Charset::Legacy(encoding_rs::WINDOWS_1252), |d| d.charset)
    });
    coding::note(source, source, set.name());
    set.decode(b).into_owned()
}

fn wide(b: &[u8]) -> String {
    let two = b.as_chunks::<2>().0.iter();
    let s: Vec<u16> = two.map(|c| u16::from_le_bytes(*c)).collect();
    String::from_utf16_lossy(&s)
}

#[cfg(test)]
mod tests;
