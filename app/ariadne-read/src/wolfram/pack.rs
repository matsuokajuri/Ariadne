//! `CompressedData["1:eJx…"]`：一个压缩了的表达式，或者一大片数。

use std::io::Read as _;

use base64::Engine as _;

use super::expr::Ex;

/// 解开来最多这么大。
const MOST: u64 = 512 << 20;
const DEEP: usize = 200;

/// `e` 是压缩数据就解开。
pub fn open(e: &Ex) -> Option<Ex> {
    if !matches!(e.name(), "CompressedData" | "RawArray" | "NumericArray") {
        return None;
    }
    // 类型写在前面的数组：数据是后一个参数。
    let data = e.args().iter().rev().find(|a| a.is("CompressedData"));
    let data = data.unwrap_or(e).args().first();
    match data? {
        Ex::Str(s) => unpack(s),
        other => Some(other.clone()),
    }
}

fn unpack(s: &str) -> Option<Ex> {
    let s: String = s
        .chars()
        .filter(|c| !matches!(c, '\\' | '"') && !c.is_whitespace())
        .collect();
    let s = s.split_once(':').map_or(&*s, |(_, r)| r);
    let engine = base64::engine::general_purpose::GeneralPurpose::new(
        &base64::alphabet::STANDARD,
        base64::engine::GeneralPurposeConfig::new()
            .with_decode_padding_mode(base64::engine::DecodePaddingMode::Indifferent)
            .with_decode_allow_trailing_bits(true),
    );
    let packed = engine.decode(s).ok()?;
    let mut b = Vec::new();
    let zlib = flate2::read::ZlibDecoder::new(&packed[..]);
    zlib.take(MOST).read_to_end(&mut b).ok()?;
    let b = b.strip_prefix(b"!boR")?;
    let mut r = Reader { b, at: 0 };
    r.item(0).or_else(|| array(b))
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let v = self.b.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(v)
    }

    fn int(&mut self) -> Option<usize> {
        let v = i32::from_le_bytes(self.take(4)?.try_into().ok()?);
        usize::try_from(v).ok()
    }

    fn text(&mut self) -> Option<String> {
        let n = self.int()?;
        let b = self.take(n)?;
        Some(match std::str::from_utf8(b) {
            Ok(s) => s.to_owned(),
            Err(_) => b.iter().map(|c| char::from(*c)).collect(),
        })
    }

    fn item(&mut self, deep: usize) -> Option<Ex> {
        if deep > DEEP {
            return None;
        }
        Some(match self.take(1)?[0] {
            b'i' => Ex::Int(i32::from_le_bytes(self.take(4)?.try_into().ok()?).into()),
            b'r' => Ex::Real(f64::from_le_bytes(self.take(8)?.try_into().ok()?)),
            b'I' => {
                let s = self.text()?;
                match s.parse() {
                    Ok(v) => Ex::Int(v),
                    Err(_) => Ex::Long(s.into()),
                }
            }
            b'R' => {
                let s = self.text()?;
                let digits = s.split('`').next()?;
                match digits.parse() {
                    Ok(v) => Ex::Real(v),
                    Err(_) => Ex::Long(s.into()),
                }
            }
            b's' => {
                let s = self.text()?;
                Ex::Sym(s.strip_prefix("System`").unwrap_or(&s).into())
            }
            b'S' => Ex::Str(self.text()?.into()),
            b'f' => {
                let n = self.int()?;
                let head = self.item(deep + 1)?;
                if n > self.b.len() - self.at {
                    return None;
                }
                let mut all = Vec::with_capacity(n);
                for _ in 0..n {
                    all.push(self.item(deep + 1)?);
                }
                match head {
                    Ex::Sym(h) => Ex::call(&h, all),
                    h => Ex::Apply(std::rc::Rc::new((h, all))),
                }
            }
            b'e' => {
                let rank = self.int().filter(|n| (1..=8).contains(n))?;
                let sizes = (0..rank).map(|_| self.int()).collect::<Option<Vec<_>>>()?;
                let n = sizes.iter().try_fold(1usize, |a, b| a.checked_mul(*b))?;
                let b = self.take(n.checked_mul(8)?)?;
                let v = b.as_chunks::<8>().0;
                nested(
                    &sizes,
                    &mut v.iter().map(|b| Ex::Real(f64::from_le_bytes(*b))),
                )
            }
            _ => return None,
        })
    }
}

/// 照各维的大小套成列表。
fn nested(sizes: &[usize], all: &mut dyn Iterator<Item = Ex>) -> Ex {
    let n = sizes[0];
    Ex::List(match sizes.len() {
        1 => all.take(n).collect(),
        _ => (0..n).map(|_| nested(&sizes[1..], all)).collect(),
    })
}

/// 记号不认识的整片数组：维数、各维的大小写在前面，后面的长度刚好对得上一种大小的数，就是它。
fn array(b: &[u8]) -> Option<Ex> {
    let word = |at: usize| Some(i32::from_le_bytes(*b.get(at..)?.first_chunk()?));
    for at in 0..b.len().min(96) {
        let Some(rank @ 1..=4) = word(at) else {
            continue;
        };
        let rank = rank as usize;
        let sizes: Option<Vec<usize>> = (0..rank)
            .map(|i| {
                usize::try_from(word(at + 4 + 4 * i)?)
                    .ok()
                    .filter(|n| *n > 0)
            })
            .collect();
        let Some(sizes) = sizes else { continue };
        let Some(n) = sizes.iter().try_fold(1usize, |a, b| a.checked_mul(*b)) else {
            continue;
        };
        let data = &b[at + 4 + 4 * rank..];
        if !(4..=100_000_000).contains(&n) || !data.len().is_multiple_of(n) {
            continue;
        }
        let mut all: Box<dyn Iterator<Item = Ex>> = match data.len() / n {
            1 => Box::new(data.iter().map(|v| Ex::Int((*v).into()))),
            2 => {
                let v = data.as_chunks::<2>().0.iter();
                Box::new(v.map(|b| Ex::Int(u16::from_le_bytes(*b).into())))
            }
            4 => {
                let v = data.as_chunks::<4>().0.iter();
                Box::new(v.map(|b| Ex::Int(i32::from_le_bytes(*b).into())))
            }
            8 => {
                let v = data.as_chunks::<8>().0;
                // 64 位的整数，高位多半是空的；小数不会都这么小。
                let whole = v
                    .iter()
                    .all(|b| i64::from_le_bytes(*b).unsigned_abs() < 1 << 48);
                Box::new(v.iter().map(move |b| match whole {
                    true => Ex::Int(i64::from_le_bytes(*b)),
                    false => Ex::Real(f64::from_le_bytes(*b)),
                }))
            }
            _ => continue,
        };
        return Some(nested(&sizes, &mut *all));
    }
    None
}
