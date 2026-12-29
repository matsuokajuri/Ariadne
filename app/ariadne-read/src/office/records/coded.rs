//! 数据文件里的字是用什么编码写的：写明了的照它，用户另外选了的听用户的，都没有就按内容猜。

use std::sync::Arc;

use encoding_rs::Encoding;
use specular_core::Source;

use super::dbf::{guess, system};
use crate::coding;

#[derive(Clone, Copy)]
pub(in crate::office) enum Charset {
    Known(&'static Encoding),
    /// DOS 时代的，交给系统换。
    System(u32),
}

impl Charset {
    /// `name` 是文件里写的编码名，`page` 是代码页的编号；`sample` 给一些字来猜。
    pub fn find(
        source: &Arc<Source>,
        name: &str,
        page: i32,
        sample: impl FnOnce() -> Vec<u8>,
    ) -> Charset {
        let found = match coding::picked(source) {
            Some(specular_textdoc::Charset::Legacy(e)) => Charset::Known(e),
            Some(specular_textdoc::Charset::Utf8) => Charset::Known(encoding_rs::UTF_8),
            _ => named(name)
                .or_else(|| numbered(page))
                .unwrap_or_else(|| guessed(&sample())),
        };
        let name = match found {
            Charset::Known(e) => specular_textdoc::Charset::of(e).name(),
            Charset::System(_) => "",
        };
        coding::note(source, source, name);
        found
    }

    pub fn text(&self, b: &[u8]) -> String {
        let b = b.split(|c| *c == 0).next().unwrap_or_default();
        if b.is_ascii() {
            return String::from_utf8_lossy(b).into_owned();
        }
        match self {
            Charset::Known(e) => e.decode_without_bom_handling(b).0.into_owned(),
            Charset::System(n) => {
                system(*n, b).unwrap_or_else(|| String::from_utf8_lossy(b).into_owned())
            }
        }
    }
}

fn named(name: &str) -> Option<Charset> {
    if name.is_empty() {
        return None;
    }
    if let Some(e) = Encoding::for_label(name.as_bytes()) {
        return Some(Charset::Known(e));
    }
    // `cp936`、`CP437`、`windows-31J`。
    let digits: String = name.chars().filter(char::is_ascii_digit).collect();
    let page = match name.to_ascii_lowercase().as_str() {
        "windows-31j" => 932,
        _ => digits.parse().ok()?,
    };
    numbered(page)
}

/// 代码页。2 和 3 是“七位、八位的 ASCII”，等于没说。
pub(in crate::office) fn numbered(page: i32) -> Option<Charset> {
    use encoding_rs as e;
    Some(match page {
        65001 => Charset::Known(e::UTF_8),
        932 => Charset::Known(e::SHIFT_JIS),
        936 => Charset::Known(e::GBK),
        54936 => Charset::Known(e::GB18030),
        949 => Charset::Known(e::EUC_KR),
        950 => Charset::Known(e::BIG5),
        874 => Charset::Known(e::WINDOWS_874),
        1250 => Charset::Known(e::WINDOWS_1250),
        1251 => Charset::Known(e::WINDOWS_1251),
        1252 => Charset::Known(e::WINDOWS_1252),
        1253 => Charset::Known(e::WINDOWS_1253),
        1254 => Charset::Known(e::WINDOWS_1254),
        1255 => Charset::Known(e::WINDOWS_1255),
        1256 => Charset::Known(e::WINDOWS_1256),
        1257 => Charset::Known(e::WINDOWS_1257),
        1258 => Charset::Known(e::WINDOWS_1258),
        28592 => Charset::Known(e::ISO_8859_2),
        28591 | 28605 => Charset::Known(e::WINDOWS_1252),
        n @ (37 | 437..=1149 | 10_000..=29_000) => Charset::System(n as u32),
        _ => return None,
    })
}

fn guessed(b: &[u8]) -> Charset {
    // 夹着数字，猜之前只留一段段的字。
    let mut words = Vec::new();
    for w in b.split(|c| *c < b' ') {
        if w.len() > 1 && !w.is_ascii() {
            words.extend_from_slice(w);
            words.push(b'\n');
        }
        if words.len() > 1 << 16 {
            break;
        }
    }
    Charset::Known(if words.is_empty() || std::str::from_utf8(&words).is_ok() {
        encoding_rs::UTF_8
    } else {
        guess(&words).unwrap_or(encoding_rs::WINDOWS_1252)
    })
}
