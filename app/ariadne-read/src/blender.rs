//! Blender 的文件（`.blend`）：解开压缩，交给模型库读场景；一个物体也没有的（只存了材质、
//! 节点的），退回到文件里的缩略图。

use std::borrow::Cow;
use std::io::Read;
use std::sync::Arc;

use rayon::prelude::*;
use specular_core::Source;
use specular_decode::specular_mesh::{DirResolver, Limits, read_blend};
use specular_decode::{Format, Result, Session};
use specular_gis::codec;

use crate::remarks;

const MOST: usize = 4 << 30;
const ZSTD: [u8; 4] = [0x28, 0xB5, 0x2F, 0xFD];

pub fn open(source: &Arc<Source>) -> Result<Arc<dyn Session>> {
    let preview = || crate::registry().open_as(source.clone(), Format::Blend);
    let Some(b) = plain(source.bytes()) else {
        return preview();
    };
    let resolver = DirResolver::for_file(source.path());
    match read_blend(&b, &resolver, &Limits::default()) {
        Ok(mesh) => Ok(specular_decode::mesh_session(
            Arc::clone(source),
            Format::Blend,
            mesh,
            None,
        )),
        Err(e) => {
            specular_log::debug!(target: specular_log::DECODE, "Blender scene not shown: {e}");
            let s = preview()?;
            let mut told = remarks::of(&*s);
            told.push(t!("文件中没有可显示的物体，显示为缩略图").to_owned());
            remarks::put(s.source(), told);
            Ok(s)
        }
    }
}

/// 2.x 用 gzip 压，3.0 起用 Zstandard。
fn plain(b: &[u8]) -> Option<Cow<'_, [u8]>> {
    if b.starts_with(&[0x1F, 0x8B]) {
        let mut out = Vec::new();
        let read = flate2::read::MultiGzDecoder::new(b);
        read.take(MOST as u64).read_to_end(&mut out).ok()?;
        return Some(out.into());
    }
    if b.starts_with(&ZSTD) {
        return frames(b).map(Cow::Owned);
    }
    b.starts_with(b"BLENDER").then_some(b.into())
}

/// 切成许多段分别压的；最后有一张表，记着每段多长。
fn frames(b: &[u8]) -> Option<Vec<u8>> {
    let word = |at: usize| Some(u32::from_le_bytes(*b.get(at..)?.first_chunk()?) as usize);
    let sizes = || {
        let foot = b.len().checked_sub(9)?;
        if word(foot + 5)? != 0x8F92_EAB1 {
            return None;
        }
        // 每段可能还带着校验。
        let each = if b[foot + 4] & 0x80 == 0 { 8 } else { 12 };
        let n = word(foot)?;
        let from = foot.checked_sub(n.checked_mul(each)?)?;
        let mut at = 0;
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let (long, whole) = (word(from + i * each)?, word(from + i * each + 4)?);
            out.push((b.get(at..at + long)?, whole));
            at += long;
        }
        let all = out.iter().map(|p| p.1).sum::<usize>();
        (all <= MOST).then_some(out)
    };
    let Some(parts) = sizes() else {
        return codec::zstd(b, MOST).ok();
    };
    let all: Option<Vec<Vec<u8>>> = parts
        .par_iter()
        .map(|(b, whole)| codec::zstd(b, *whole).ok())
        .collect();
    Some(all?.concat())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_joined() {
        // 不压缩的一段：头、大小、一块原样的。
        let frame = |d: &[u8]| {
            let mut o = ZSTD.to_vec();
            o.extend([0x20, d.len() as u8]);
            o.extend(&((d.len() as u32) << 3 | 1).to_le_bytes()[..3]);
            o.extend(d);
            o
        };
        let (a, c) = (frame(b"BLENDER-v300"), frame(b" and more"));
        let mut b = [a.clone(), c.clone()].concat();
        // 只有一段的，没有表也行。
        assert_eq!(plain(&a).unwrap(), b"BLENDER-v300".as_slice());
        let table: Vec<u8> = [(a.len(), 12), (c.len(), 9)]
            .iter()
            .flat_map(|(l, w)| [*l as u32, *w as u32])
            .flat_map(u32::to_le_bytes)
            .collect();
        b.extend(0x184D_2A5E_u32.to_le_bytes());
        b.extend((table.len() as u32 + 9).to_le_bytes());
        b.extend(table);
        b.extend(2u32.to_le_bytes());
        b.push(0);
        b.extend(0x8F92_EAB1_u32.to_le_bytes());
        assert_eq!(plain(&b).unwrap(), b"BLENDER-v300 and more".as_slice());
        assert!(plain(b"other").is_none());
    }
}
