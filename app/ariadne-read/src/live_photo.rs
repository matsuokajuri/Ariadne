//! 苹果的实况照片存成的一个文件（`.livp`）：里面是一张照片（HEIC 或 JPEG）和一段短片（MOV）。

use std::sync::Arc;

use specular_core::Source;
use specular_decode::{Result, Session};

use crate::office::xml::Package;

fn inside(b: &[u8], kinds: &[&str]) -> Option<(String, Vec<u8>)> {
    if !b.starts_with(b"PK") {
        return None;
    }
    let pack = Package::open(b.to_vec())?;
    let own = |n: &&str| {
        let low = n.to_lowercase();
        let ext = low.rsplit('.').next().unwrap_or("");
        kinds.contains(&ext) && !low.contains("__macosx")
    };
    let name = pack.files().find(own)?.to_owned();
    let data = pack.read(&name)?;
    Some((name, data))
}

/// 照片。`None`：不是这种文件。
pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let kinds = ["heic", "heif", "jpg", "jpeg", "png"];
    let (name, data) = inside(source.bytes(), &kinds)?;
    let ext = name.rsplit('.').next().unwrap_or("heic").to_lowercase();
    let name = source.path().with_extension(ext);
    Some(crate::open(Arc::new(Source::from_vec(name, data))))
}

/// 短片。
pub fn film(b: &[u8]) -> Option<Vec<u8>> {
    inside(b, &["mov", "mp4"]).map(|f| f.1)
}

#[cfg(test)]
mod tests {
    use specular_office::fixture::zip;

    use super::*;

    #[test]
    fn a_photo_and_a_film() {
        let data = [200, 30, 30, 255].repeat(12);
        let png = crate::office::draw::png(&crate::pixels::Rgba { w: 4, h: 3, data });
        let b = zip(&[("IMG_1.MOV", b"film"), ("IMG_1.png", &png.unwrap())]);
        let s = open(&Arc::new(Source::from_vec("a.livp", b.clone())));
        let s = s.unwrap().unwrap();
        assert_eq!((s.info().width, s.info().height), (4, 3));
        assert_eq!(film(&b).unwrap(), b"film");
        assert!(open(&Arc::new(Source::from_vec("a.livp", b"text".to_vec()))).is_none());
        assert!(film(&zip(&[("a.txt", b"")])).is_none());
    }
}
