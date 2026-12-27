//! 歌里没存封面时，用旁边的封面图：很多整轨专辑、无损文件都是这样放的。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use specular_core::{CancelToken, Source};

use crate::loader;
use crate::pixels::Rgba;

/// 封面显示得再大也用不了更多像素。
const SIDE: u32 = 1600;
/// 比这还大的不像是封面，不去读它。
const MOST: u64 = 64 << 20;

const KINDS: [&str; 9] = [
    "jpg", "jpeg", "png", "webp", "bmp", "gif", "avif", "jxl", "heic",
];

/// 图片的名字有多像封面，越小越像；不像的是 `None`。
fn rank(name: &Path, song: &str) -> Option<usize> {
    let ext = name.extension()?.to_str()?.to_ascii_lowercase();
    let kind = KINDS.iter().position(|k| *k == ext)?;
    let stem = name.file_stem()?.to_str()?.to_lowercase();
    let whole = [
        "cover",
        "folder",
        "front",
        "封面",
        "正面",
        "表紙",
        "ジャケット",
        "앨범",
        "커버",
        "album",
        "专辑",
        "專輯",
        "专辑封面",
        "專輯封面",
        "albumart",
        "artwork",
        "thumb",
    ];
    let place = if stem == song.to_lowercase() {
        0
    } else if let Some(i) = whole.iter().position(|w| *w == stem) {
        i + 1
    } else if stem.starts_with("albumart") {
        // Windows Media Player 存的，大小两张。
        30 + usize::from(stem.contains("small"))
    } else {
        // “cover (1)”“专辑名 - front”。
        let words = |w: &str| {
            stem.split(|c: char| !c.is_alphanumeric())
                .any(|part| part == w)
        };
        let i = whole[..9].iter().position(|w| words(w))?;
        // 封底、盘面、内页不是封面。
        if ["back", "disc", "cd", "inlay", "booklet"]
            .iter()
            .any(|w| words(w))
        {
            return None;
        }
        40 + i
    };
    Some(place * KINDS.len() + kind)
}

/// `song` 旁边最像封面的图片。
fn find(song: &Path) -> Option<PathBuf> {
    let stem = song.file_stem()?.to_str()?;
    std::fs::read_dir(song.parent()?)
        .ok()?
        .filter_map(|e| {
            let e = e.ok()?;
            let r = rank(Path::new(&e.file_name()), stem)?;
            Some((r, e.path()))
        })
        .min()
        .map(|(_, p)| p)
}

pub fn beside(song: &Path, cancel: &CancelToken) -> Option<Rgba> {
    let file = find(song)?;
    let size = std::fs::metadata(&file).ok()?.len();
    if size > MOST || cancel.is_cancelled() {
        return None;
    }
    let s = ariadne_read::open(Arc::new(Source::open(&file).ok()?)).ok()?;
    let r = loader::small(&*s, SIDE, cancel)?;
    (r.w > 1 && r.h > 1).then_some(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_likeliest_picture() {
        let r = |n: &str| rank(Path::new(n), "01 歌");
        let order = [
            "01 歌.png",
            "Cover.jpg",
            "cover.png",
            "Folder.JPG",
            "front.png",
            "封面.png",
            "专辑.jpg",
            "AlbumArt_{0A1B}_Large.jpg",
            "AlbumArtSmall.jpg",
            "某专辑 - Cover.jpg",
        ];
        for w in order.windows(2) {
            assert!(r(w[0]).unwrap() < r(w[1]).unwrap(), "{w:?}");
        }
        for no in [
            "02 别的.jpg",
            "cover.txt",
            "back cover.jpg",
            "discover.jpg",
            "cover",
        ] {
            assert_eq!(r(no), None, "{no}");
        }
    }

    #[test]
    fn shown_when_the_song_has_none() {
        let dir = std::env::temp_dir().join(format!("ariadne-sleeve-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let song = dir.join("歌.wav");
        assert!(beside(&song, &CancelToken::new()).is_none());
        // 3×2 的 BMP。
        let mut b = b"BM".to_vec();
        for v in [54 + 24u32, 0, 54, 40, 3, 2] {
            b.extend(v.to_le_bytes());
        }
        b.extend([1, 0, 24, 0]);
        b.extend([0; 24]);
        b.resize(54 + 24, 200);
        std::fs::write(dir.join("Folder.bmp"), b).unwrap();
        let r = beside(&song, &CancelToken::new()).unwrap();
        assert_eq!((r.w, r.h), (3, 2));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
