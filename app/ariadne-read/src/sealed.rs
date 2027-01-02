//! 只有原来的软件才打得开的：看出是哪家加密的音乐和影片，或者哪个软件没有公开的格式，
//! 告诉用户。不解密。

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

/// 加了密的歌词：酷狗的开头写着，QQ 音乐的不是文字，或者是一长串十六进制的数。
pub fn is_lyric(ext: &str, b: &[u8]) -> bool {
    let words = || str::from_utf8(b).is_ok_and(|s| s.contains(['[', '<']));
    match ext {
        "krc" => b.starts_with(b"krc1"),
        "qrc" => !b.is_empty() && !words(),
        _ => false,
    }
}

pub fn why(ext: &str, b: &[u8]) -> Option<DecodeError> {
    if is_lyric(ext, b) {
        return Some(crate::told(t!("此歌词文件已加密，无法读取")));
    }
    // 证书连同私钥：打开要密码。
    if matches!(ext, "p12" | "pfx") && b.starts_with(&[0x30]) {
        return Some(crate::told(t!("文件保存证书和私钥，受密码保护，无法显示")));
    }
    if ext == "pag" && b.starts_with(b"PAG\x03") {
        return Some(crate::told(t!("不支持此文件的加密方式")));
    }
    let name = by(ext, &b[..b.len().min(64)])?;
    Some(crate::told(tf!(
        "文件由 {name} 加密，仅可在该软件中播放",
        name
    )))
}

/// 没有公开、也没有人写过读法的格式，是哪个软件的。谁都没认出来时才问这里。
pub fn whose(path: &std::path::Path) -> Option<DecodeError> {
    let name = match crate::extension(path).as_str() {
        "pzf" => "GraphPad Prism",
        "opj" | "opju" => "Origin",
        "ceb" | "cebx" => t!("方正 Apabi"),
        "jtd" | "jtt" | "jtdc" => t!("一太郎"),
        "qxd" | "qxp" | "qxt" => "QuarkXPress",
        "p65" | "pm6" | "pm5" | "pmd" | "pt6" => "Adobe PageMaker",
        "fh" | "fh4" | "fh5" | "fh7" | "fh8" | "fh9" | "fh10" | "fh11" => "FreeHand",
        "mb" => "Maya",
        "c4d" => "Cinema 4D",
        "ztl" | "zpr" => "ZBrush",
        "hip" | "hiplc" | "hipnc" => "Houdini",
        "x_t" | "x_b" => "Parasolid",
        "veg" | "vf" => "VEGAS Pro",
        "camproj" | "camrec" => "Camtasia",
        "prel" => "Adobe Premiere Elements",
        "sib" => "Sibelius",
        "musx" => "Finale",
        "cpr" => "Cubase",
        "ptx" | "ptf" => "Pro Tools",
        "cwp" => "Cakewalk",
        "npr" => "Nuendo",
        "nrg" => "Nero",
        "ecw" => "ECW",
        "sid" => "MrSID",
        "braw" => "Blackmagic RAW",
        "r3d" => "REDCODE RAW",
        "lit" => "Microsoft Reader",
        "afdesign" | "afphoto" | "afpub" | "af" => "Affinity",
        "sai2" => "PaintTool SAI 2",
        _ => return None,
    };
    Some(crate::told(tf!("不支持 {name} 的专有格式", name)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn by_whom() {
        assert_eq!(by("ncm", b"CTENFDAM\x01"), Some("网易云音乐"));
        assert_eq!(by("mflac", b"\x12\x34\x56\x78\x9a"), Some("QQ 音乐"));
        assert_eq!(by("mflac", b"fLaC\0\0\0\x22"), None);
        assert_eq!(by("xm", b"ID3\x03"), Some("喜马拉雅"));
        assert_eq!(by("xm", b"Extended Module: "), None);
        assert_eq!(by("flac", b"fLaC"), None);
        assert_eq!(by("", b""), None);
        assert!(why("ncm", b"CTENFDAM").is_some());
        assert!(why("krc", b"krc1\x01\x02").is_some() && why("krc", b"[0,1]<0,1,0>a").is_none());
        assert!(is_lyric("qrc", b"\x98\x25\xB0\xAC") && is_lyric("qrc", b"9825B0ACE3028368"));
        assert!(!is_lyric("qrc", b"[0,1]a(0,1)") && !is_lyric("lrc", b"\x98"));
        assert!(whose("甲.PZF".as_ref()).is_some() && whose("甲.xyz".as_ref()).is_none());
    }
}
