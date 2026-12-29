//! 只有原来的软件才放得出来的音乐和影片：看出是哪家加密的，告诉用户。不解密。

use specular_decode::DecodeError;

/// `ext` 要小写，`head` 是文件的开头。
fn by(ext: &str, head: &[u8]) -> Option<&'static str> {
    const KGM: [u8; 8] = [0x7C, 0xD5, 0x32, 0xEB, 0x86, 0x02, 0x7F, 0x4B];
    const VPR: [u8; 8] = [0x05, 0x28, 0xBC, 0x96, 0xE9, 0xE4, 0x5A, 0x43];
    let starts = |s: &[u8]| head.starts_with(s);
    // 没有加密、只是改了扩展名的，照常打开。
    let plain = [&b"fLaC"[..], b"OggS", b"ID3", b"FLV", b"RIFF"]
        .iter()
        .any(|s| starts(s))
        || head.get(4..8) == Some(b"ftyp");
    Some(match ext {
        _ if starts(b"CTENFDAM") => t!("网易云音乐"),
        _ if starts(b"yeelion-kuwo") => t!("酷我音乐"),
        _ if starts(&KGM) || starts(&VPR) => t!("酷狗音乐"),
        _ if starts(b"QIYI VIDEO") => t!("爱奇艺"),
        // 同一个扩展名也是音轨文件，那种开头写着名字。
        "xm" if starts(b"ID3") => t!("喜马拉雅"),
        _ if plain => return None,
        "qmc0" | "qmc2" | "qmc3" | "qmc4" | "qmc6" | "qmc8" | "qmcflac" | "qmcogg" | "mflac"
        | "mflac0" | "mflach" | "mgg" | "mgg0" | "mgg1" | "mggl" | "bkcmp3" | "bkcflac" | "tkm" => {
            t!("QQ 音乐")
        }
        "x2m" | "x3m" => t!("喜马拉雅"),
        "qlv" => t!("腾讯视频"),
        "kux" => t!("优酷"),
        _ => return None,
    })
}

pub fn why(ext: &str, b: &[u8]) -> Option<DecodeError> {
    let name = by(ext, &b[..b.len().min(64)])?;
    Some(crate::told(tf!(
        "文件由 {name} 加密，仅可在该软件中播放",
        name
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whose() {
        assert_eq!(by("ncm", b"CTENFDAM\x01"), Some("网易云音乐"));
        assert_eq!(by("mflac", b"\x12\x34\x56\x78\x9a"), Some("QQ 音乐"));
        assert_eq!(by("mflac", b"fLaC\0\0\0\x22"), None);
        assert_eq!(by("xm", b"ID3\x03"), Some("喜马拉雅"));
        assert_eq!(by("xm", b"Extended Module: "), None);
        assert_eq!(by("flac", b"fLaC"), None);
        assert_eq!(by("", b""), None);
        assert!(why("ncm", b"CTENFDAM").is_some());
    }
}
