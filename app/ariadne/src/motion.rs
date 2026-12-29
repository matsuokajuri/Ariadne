//! 动态照片：照片还带着拍摄前后的一小段影片。Google、三星的就在照片文件里，苹果的是旁边
//! 同名的 .mov。

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use specular_core::Source;
use specular_decode::Session;

/// 那段短片在哪里。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Clip {
    /// 照片文件里的一段。
    Within(Range<usize>),
    /// 旁边的影片。
    Beside(PathBuf),
    /// 和照片装在同一个文件里（`.livp`）。
    Packed,
}

impl Clip {
    /// 在哪个文件里。
    pub fn file<'a>(&'a self, photo: &'a Path) -> &'a Path {
        match self {
            Clip::Within(_) | Clip::Packed => photo,
            Clip::Beside(p) => p,
        }
    }

    /// 从那个文件里取出短片；照片换过、短了，取不出来。
    pub fn part(&self, whole: Source) -> Option<Source> {
        let at = match self {
            Clip::Within(at) => at,
            Clip::Beside(_) => return Some(whole),
            Clip::Packed => {
                let film = ariadne_read::live_photo::film(whole.bytes())?;
                let name = whole.path().with_extension("mov");
                return Some(Source::from_vec(name, film));
            }
        };
        let name = whole.path().with_extension("mp4");
        let whole = Arc::new(whole);
        let part = whole.bytes().get(at.clone())?;
        Source::from_slice(name, Arc::clone(&whole), part)
    }
}

/// 照片带着的短片。`photo` 是用户打开的那个文件。
pub fn clip(photo: &Path, s: &dyn Session) -> Option<Clip> {
    if photo
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("livp"))
    {
        return Some(Clip::Packed);
    }
    let (b, path) = (s.source().bytes(), s.source().path());
    if !specular_video::may_have_motion(path) || s.animation().is_some() {
        return None;
    }
    let own = match specular_video::jpeg_xmp(b) {
        Some(x) => Some(x.into()),
        None => specular_decode::embedded_metadata(b).xmp,
    };
    let xmp = own.as_deref().and_then(|x| std::str::from_utf8(x).ok());
    let found = specular_video::probe_embedded(b, xmp)
        .or_else(|| specular_video::probe_live(path, specular_decode::exif_tiff(b).as_deref()))?;
    Some(match found.source {
        specular_video::Source::Embedded(r) => Clip::Within(r),
        specular_video::Source::Sibling(p) => Clip::Beside(p),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_part_is_taken_out_of_the_photo() {
        let photo = Path::new("a/IMG.jpg");
        let whole = || Source::from_vec(photo, b"photo-movie".to_vec());
        let within = Clip::Within(6..11);
        assert_eq!(within.file(photo), photo);
        let part = within.part(whole()).unwrap();
        assert_eq!(part.bytes(), b"movie");
        assert_eq!(part.path(), Path::new("a/IMG.mp4"));
        assert!(Clip::Within(6..12).part(whole()).is_none());
        let beside = Clip::Beside("a/IMG.mov".into());
        assert_eq!(beside.file(photo), Path::new("a/IMG.mov"));
    }
}
