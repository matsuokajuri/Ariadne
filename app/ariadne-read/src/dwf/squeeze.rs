//! 流里压缩的部分：早先是自己的一种（记住最近 64 KB，重复的只写在哪儿、多长），后来用 zlib。
//!
//! 早先的一种开始之前就“记住”一份约定好的词典。那份词典没有公开的说明，用到它的只能说明读不了。

use flate2::{Decompress, FlushDecompress, Status};

use super::whip::Stop;

/// 解开的内容，用掉了多少字节。
type Out = Result<(Vec<u8>, usize), Stop>;

pub fn zlib(b: &[u8], most: usize) -> Out {
    let mut z = Decompress::new(true);
    let mut out = Vec::with_capacity(b.len().saturating_mul(4).min(64 << 20));
    loop {
        if out.capacity() - out.len() < 1 << 15 {
            out.reserve(out.len().max(1 << 16));
        }
        let used = z.total_in() as usize;
        let before = out.len();
        match z.decompress_vec(&b[used..], &mut out, FlushDecompress::None) {
            Ok(Status::StreamEnd) => return Ok((out, z.total_in() as usize)),
            Ok(_) if out.len() > most => return Err(Stop::Unknown),
            // 不再前进：后面没有了。解开的还能看。
            Ok(_) if out.len() == before && z.total_in() as usize == used => {
                return if out.is_empty() {
                    Err(Stop::Cut)
                } else {
                    Ok((out, b.len()))
                };
            }
            Ok(_) => {}
            Err(e) if e.needs_dictionary().is_some() => return Err(Stop::Dictionary),
            Err(_) if out.is_empty() => return Err(Stop::Unknown),
            Err(_) => return Ok((out, b.len())),
        }
    }
}

pub fn runs(b: &[u8], most: usize) -> Out {
    let mut out: Vec<u8> = Vec::with_capacity(b.len().saturating_mul(3).min(64 << 20));
    let mut i = 0;
    let mut next = |n: usize| {
        let v = b.get(i..i + n).ok_or(Stop::Cut)?;
        i += n;
        Ok(v)
    };
    loop {
        let code = next(1)?[0];
        if code == 0 {
            break;
        }
        let plain = match code & 15 {
            15 => 15 + usize::from(next(1)?[0]),
            n => usize::from(n),
        };
        out.extend_from_slice(next(plain)?);
        let again = match code >> 4 {
            0 => 0,
            15 => 18 + usize::from(next(1)?[0]),
            n => usize::from(n) + 3,
        };
        if again > 0 {
            let back = next(2)?;
            let back = usize::from(u16::from_le_bytes([back[0], back[1]])) + 1;
            let from = out.len().checked_sub(back).ok_or(Stop::Dictionary)?;
            for k in from..from + again {
                out.push(out[k]);
            }
        }
        if out.len() > most {
            return Err(Stop::Unknown);
        }
    }
    Ok((out, i))
}
