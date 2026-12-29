//! 这几家的字怎么编码：第 3 版以后的 1-2-3 一段字里可以混着好几种编码，字前面写着是哪一种
//! （LMBCS）；别的整个文件用一种，文件里大多不写，要猜。

use std::sync::Arc;

use specular_core::Source;

use super::super::records::{Charset, guess, numbered};

/// LMBCS 的一组字是哪个代码页。
fn page(group: u8) -> Option<i32> {
    Some(match group {
        0x01 => 850,
        0x02 => 869,
        0x03 => 1255,
        0x04 => 1256,
        0x05 => 1251,
        0x06 => 852,
        0x08 => 1254,
        0x0B => 874,
        0x10 => 932,
        0x11 => 949,
        0x12 => 950,
        0x13 => 936,
        _ => return None,
    })
}

/// 一段 LMBCS，到 0 为止；`usual` 是没写哪一组时用的。
pub(super) fn lmbcs(b: &[u8], usual: u8) -> String {
    let mut out = String::new();
    let mut i = 0;
    while let Some(&c) = b.get(i) {
        i += 1;
        let (group, from) = match c {
            0 => break,
            b'\t' | b'\n' | b' '..=0x7F => {
                out.push(char::from(c));
                continue;
            }
            // 控制字符：加了 0x20 存着。
            0x0F => {
                if let Some(&x) = b.get(i) {
                    i += 1;
                    let x = if x < 0x80 { x.wrapping_sub(0x20) } else { x };
                    if x == b'\n' || x == b'\t' {
                        out.push(char::from(x));
                    }
                }
                continue;
            }
            // 直接写 Unicode，高字节在前。
            0x14 => {
                if let Some(&[a, b]) = b.get(i..i + 2) {
                    out.extend(char::from_u32(u32::from(u16::from_be_bytes([a, b]))));
                }
                i += 2;
                continue;
            }
            0x80.. => (usual, i - 1),
            _ if page(c).is_some() => (c, i),
            _ => continue,
        };
        let first = b.get(from).copied().unwrap_or(0);
        // 日文的半角片假名只有一个字节。
        let alone = group == 0x10 && (0xA1..=0xDF).contains(&first);
        let n = if (0x10..=0x13).contains(&group) && !alone {
            2
        } else {
            1
        };
        i = from + n;
        let part = b.get(from..i).unwrap_or_default();
        if let Some(set) = page(group).and_then(numbered) {
            out.push_str(&set.text(part));
        }
    }
    out
}

/// 整个文件用一种编码的：写明了的听它的，不然看字猜。`dos` 是 DOS 时代的软件写的。
pub(super) fn find(source: &Arc<Source>, sample: &[u8], dos: bool) -> Charset {
    use encoding_rs as e;
    let east = [e::SHIFT_JIS, e::GBK, e::GB18030, e::BIG5, e::EUC_KR];
    if guess(sample).is_some_and(|g| east.contains(&g)) {
        return Charset::find(source, "", -1, || sample.to_vec());
    }
    let count = |r: std::ops::RangeInclusive<u8>| sample.iter().filter(|b| r.contains(*b)).count();
    // DOS 的带重音的字母在前半段，Windows 和 1-2-3 自己的编码在后半段。
    let page = if dos && count(0x80..=0xA8) >= count(0xC0..=0xFF) {
        850
    } else {
        1252
    };
    Charset::find(source, "", page, Vec::new)
}
