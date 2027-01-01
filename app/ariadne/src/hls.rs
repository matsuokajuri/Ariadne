//! 存到本地的 HLS：一个 .m3u8 和一堆几秒长的分段，接起来当一个影片看。

use std::fs::File;
use std::io::{BufWriter, ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ariadne_read::scratch::Scratch;
use specular_core::{CancelToken, Source};
use specular_stream::local::{self, Error};

/// 接起来不超过这么大就放在内存里，再大的写成临时文件。
const LIGHT: u64 = 256 << 20;
/// 播放列表最大这么大。
const LARGEST: u64 = 32 << 20;

/// 接好的影片。
pub struct Joined {
    pub source: Source,
    /// 缺了什么。
    pub lacks: Vec<String>,
    /// 临时文件，看完就删。
    pub keep: Option<Scratch>,
}

/// 这是一个影片的分段列表；是别的播放列表，或者不是播放列表，就是 `None`。
fn text(path: &Path) -> Option<String> {
    let list = specular_playlist::Kind::of_path(path) == Some(specular_playlist::Kind::M3u);
    let small = || {
        path.metadata()
            .is_ok_and(|m| m.is_file() && m.len() <= LARGEST)
    };
    if !list || !small() {
        return None;
    }
    let text = ariadne_read::text_of(std::fs::read(path).ok()?)?;
    local::is_hls(&text).then_some(text)
}

pub fn is(path: &Path) -> bool {
    text(path).is_some()
}

/// 不是分段列表就是 `None`。
pub fn open(path: &Path, cancel: &CancelToken) -> Option<Result<Joined, String>> {
    let text = text(path)?;
    let folder = path.parent().unwrap_or(path);
    let joined = local::read(&text, folder).and_then(|s| join(path, &s, cancel));
    Some(joined.map_err(|e| why(&e)))
}

fn join(path: &Path, s: &local::Stream, cancel: &CancelToken) -> Result<Joined, Error> {
    let stop = || cancel.is_cancelled();
    let mut lacks = Vec::new();
    if s.missing > 0 {
        lacks.push(tf!("缺少 {n} 个视频分段", n = s.missing));
    }
    if s.silent {
        lacks.push(t!("缺少单独保存的音频").to_owned());
    }
    if s.size() <= LIGHT {
        let mut all = Vec::with_capacity(s.size() as usize);
        s.join(&mut all, &stop)?;
        return Ok(Joined {
            source: Source::from_vec(named(path, &all), all),
            lacks,
            keep: None,
        });
    }
    let keep = Scratch::new()?;
    let whole = keep.dir.join("whole");
    let mut out = BufWriter::with_capacity(1 << 20, File::create(&whole)?);
    s.join(&mut out, &stop)?;
    out.flush()?;
    drop(out);
    let whole = Arc::new(Source::open(&whole)?);
    let source = Source::from_slice(
        named(path, whole.bytes()),
        Arc::clone(&whole),
        whole.bytes(),
    );
    Ok(Joined {
        source: source
            .ok_or(ErrorKind::InvalidData)
            .map_err(std::io::Error::from)?,
        lacks,
        keep: Some(keep),
    })
}

/// 换成影片自己的扩展名：叫 .m3u8 的，会被当成播放列表。
fn named(path: &Path, whole: &[u8]) -> PathBuf {
    let own = match whole {
        [0x47, ..] => "ts",
        [0xFF, b, ..] if b & 0xF6 == 0xF0 => "aac",
        [b'I', b'D', b'3', ..] => "mp3",
        _ => "mp4",
    };
    path.with_extension(own)
}

fn why(e: &Error) -> String {
    match e {
        Error::Empty => t!("播放列表为空").to_owned(),
        Error::Missing { online: true } => {
            t!("播放列表仅包含网络地址，Ariadne 只支持本地文件").to_owned()
        }
        Error::Missing { online: false } => t!("播放列表中的文件均不存在").to_owned(),
        Error::Encrypted => t!("视频分段已加密，且本地没有对应的密钥").to_owned(),
        Error::Io(e) if e.kind() == ErrorKind::StorageFull => {
            t!("磁盘空间不足，无法写入临时文件").to_owned()
        }
        Error::Io(e) if ariadne_read::in_use(e) => {
            t!("无法读取文件：没有访问权限，或文件正被其他程序占用").to_owned()
        }
        Error::Io(_) => t!("无法读取文件：磁盘或网络错误").to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_joined_film_is_no_playlist_any_more() {
        let name = |b: &[u8]| named(Path::new("片子.m3u8"), b);
        assert_eq!(name(&[0x47, 0x40, 0]), Path::new("片子.ts"));
        assert_eq!(name(b"\0\0\0\x1Cftypiso5"), Path::new("片子.mp4"));
        assert_eq!(name(&[0xFF, 0xF1, 0x50]), Path::new("片子.aac"));
    }
}
