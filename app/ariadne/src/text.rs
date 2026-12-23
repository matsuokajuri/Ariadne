//! 歌名乱码的修复。
//!
//! 老的 MP3 和 MIDI 常把 GBK、Shift_JIS 的字节当成西欧文字存进标签，读出来是“ÖÜ½ÜÂ×”这样。
//! 后端按标签写的编码原样解，每个字节对应一个字符，所以能还原字节再认一遍。

use encoding_rs::{Encoding, GB18030, SHIFT_JIS};

/// 看得懂的文字；认不准的原样返回。
pub fn readable(s: &str) -> String {
    let raw = || {
        s.chars()
            .map(|c| u8::try_from(u32::from(c)).ok())
            .collect::<Option<Vec<u8>>>()
    };
    if s.is_ascii() {
        return s.to_owned();
    }
    // 有 U+00FF 以外的字，说明本来就解对了。
    let Some(b) = raw() else { return s.to_owned() };
    if let Ok(t) = std::str::from_utf8(&b) {
        return t.to_owned();
    }
    // 0x80–0x9F 在西欧文字里是控制符，在 Shift_JIS 里却是假名和汉字的开头。
    let japanese = b.iter().any(|c| (0x80..=0x9F).contains(c));
    japanese
        .then(|| decode(SHIFT_JIS, &b))
        .flatten()
        .or_else(|| decode(GB18030, &b))
        .unwrap_or_else(|| s.to_owned())
}

/// 解得通、并且真的像中文或日文才算。
fn decode(e: &'static Encoding, b: &[u8]) -> Option<String> {
    let t = e.decode_without_bom_handling_and_without_replacement(b)?;
    // “Motörhead”“It’s”里孤立的一两个字节也能凑成一个汉字，要连着两个字才作数。
    let (mut run, mut best) = (0, 0);
    for c in t.chars() {
        run = if wide(c) { run + 1 } else { 0 };
        best = best.max(run);
    }
    // 只有一个字的歌名：两个字节都要落在常用汉字区。
    let single = matches!(b, [0xB0..=0xD7, 0xA1..=0xFE]);
    (best >= 2 || single).then(|| t.into_owned())
}

/// 汉字和（全角）假名。
fn wide(c: char) -> bool {
    matches!(u32::from(c), 0x3040..=0x30FF | 0x4E00..=0x9FFF)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 把文字按 `e` 存成字节，再当西欧文字读出来。
    fn garble(e: &'static Encoding, s: &str) -> String {
        e.encode(s).0.iter().map(|&b| char::from(b)).collect()
    }

    #[test]
    fn repairs_chinese_and_japanese() {
        for s in ["青花瓷", "周杰伦", "爱", "01 月亮代表我的心 (Live)"] {
            assert_eq!(readable(&garble(GB18030, s)), s);
        }
        for s in ["さくら", "残酷な天使のテーゼ", "千本桜"] {
            assert_eq!(readable(&garble(SHIFT_JIS, s)), s);
        }
        let utf8: String = "晴天".bytes().map(char::from).collect();
        assert_eq!(readable(&utf8), "晴天");
    }

    #[test]
    fn leaves_real_text_alone() {
        for s in [
            "Hello",
            "Motörhead",
            "Été",
            "Größe",
            "Sigur Rós – Ágætis byrjun",
            "It\u{92}s Don\u{92}t",
            "Beyoncé",
            "晴天",
            "さくら",
        ] {
            assert_eq!(readable(s), s);
        }
    }
}
