//! Title and author, from the summary information every Office file has.

use encoding_rs::{Encoding, UTF_8, WINDOWS_1252};

use crate::bytes::{part, u16, u32, wide};

const TITLE: u32 = 2;
const AUTHOR: u32 = 4;

pub(crate) fn read(d: &[u8]) -> (Option<String>, Option<String>) {
    let set = u32(d, 44)
        .and_then(|at| d.get(at as usize..))
        .unwrap_or(&[]);
    let find = |id| {
        (0..u32(set, 4)?.min(1000) as usize)
            .find(|i| u32(set, 8 + i * 8) == Some(id))
            .and_then(|i| set.get(u32(set, 12 + i * 8)? as usize..))
    };
    let page = find(1).and_then(|v| u16(v, 4)).unwrap_or(1252);
    let encoding = match page {
        65001 => UTF_8,
        932 => encoding_rs::SHIFT_JIS,
        936 => encoding_rs::GBK,
        949 => encoding_rs::EUC_KR,
        950 => encoding_rs::BIG5,
        n => Encoding::for_label(format!("windows-{n}").as_bytes()).unwrap_or(WINDOWS_1252),
    };
    let text = |id| {
        let v = find(id)?;
        let len = u32(v, 4)? as usize;
        let s = match u32(v, 0)? {
            0x1E if page != 1200 => {
                let raw = part(v, 8, len);
                let end = raw.iter().position(|b| *b == 0).unwrap_or(raw.len());
                encoding.decode_without_bom_handling(&raw[..end]).0.into()
            }
            0x1E => wide(part(v, 8, len)),
            0x1F => wide(part(v, 8, len.saturating_mul(2))),
            _ => return None,
        };
        Some(s.trim().to_owned()).filter(|s| !s.is_empty())
    };
    (text(TITLE), text(AUTHOR))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_and_author() {
        let mut d = vec![0; 44];
        d.extend(48u32.to_le_bytes());
        for v in [0u32, 3, 1, 32, 2, 40, 4, 56] {
            d.extend(v.to_le_bytes());
        }
        d.extend([2, 0, 0, 0, 0xE3, 4, 0, 0]);
        d.extend([0x1E, 0, 0, 0, 5, 0, 0, 0, 0xCF, 0xF0, 0xE8, 0, 0, 0, 0, 0]);
        d.extend([0x1F, 0, 0, 0, 3, 0, 0, 0, b'M', 0, b'e', 0, 0, 0]);
        let want = (Some("\u{41f}\u{440}\u{438}".into()), Some("Me".into()));
        assert_eq!(read(&d), want);
        for n in 0..d.len() {
            read(&d[..n]);
        }
    }
}
