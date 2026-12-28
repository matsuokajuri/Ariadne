//! A ZIP that ends before its directory (a download cut short), made whole again from the
//! headers before each entry.
//!
//! The entries that are all there are copied as they are; the one the file breaks off in keeps
//! what of it can be unpacked, and is named, so that a reader can tell it from a whole one.

use zlib_rs::{Inflate, InflateFlush, Status};

use crate::names::{decode_zip_name, is_dir_name, normalize};
use crate::zip::{CDH_SIG, LFH_LEN, LFH_SIG, find_eocd, u16_at, u32_at, u64_at};

const EOCD64_SIG: u32 = 0x0606_4b50;
const DESCRIPTOR_SIG: u32 = 0x0807_4b50;
/// Most of a broken entry that is unpacked.
const MAX_SCRAP: usize = 256 << 20;
/// What a directory without ZIP64 records can hold.
const MAX_ENTRIES: usize = 65_534;
const MAX_BYTES: usize = 0xFFF0_0000;

/// A ZIP with its directory put back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mended {
    pub bytes: Vec<u8>,
    /// The entry the file broke off in; the archive holds its beginning.
    pub partial: Option<String>,
}

/// One entry's data and what a directory says of it.
struct Found<'a> {
    name: String,
    method: u16,
    /// General purpose flags that tell how to unpack it.
    flags: u16,
    time: [u8; 4],
    crc: u32,
    size: u64,
    data: std::borrow::Cow<'a, [u8]>,
}

/// The ZIP in `b` with a directory made from its local headers, if it has none of its own.
/// `None` for a whole ZIP, for what isn't one, and when no entry is left to show.
pub fn mend_zip(b: &[u8]) -> Option<Mended> {
    if u32_at(b, 0) != Some(LFH_SIG) || find_eocd(b).is_some() || b.len() > MAX_BYTES {
        return None;
    }
    let mut out = Writer::default();
    let mut partial = None;
    let mut at = 0;
    while out.entries < MAX_ENTRIES
        && let Some((found, next)) = entry(b, at)
    {
        if let Some(f) = found {
            if next.is_none() {
                partial = Some(f.name.clone());
            }
            out.add(&f);
        }
        let Some(n) = next else { break };
        at = n;
    }
    (out.entries > 0).then(|| Mended {
        bytes: out.finish(),
        partial,
    })
}

/// The entry whose header is at `at` (`None` for a folder, or one that can't be unpacked) and
/// where the next one starts, if the file goes on that far.
fn entry(b: &[u8], at: usize) -> Option<(Option<Found<'_>>, Option<usize>)> {
    if u32_at(b, at) != Some(LFH_SIG) {
        return None;
    }
    let h = b.get(at..at + LFH_LEN)?;
    let flags = u16_at(h, 6)?;
    let method = u16_at(h, 8)?;
    let time = h[10..14].try_into().ok()?;
    let mut crc = u32_at(h, 14)?;
    let mut packed = u64::from(u32_at(h, 18)?);
    let mut size = u64::from(u32_at(h, 22)?);
    let name_at = at + LFH_LEN;
    let extra_at = name_at + usize::from(u16_at(h, 26)?);
    let start = extra_at + usize::from(u16_at(h, 28)?);
    let raw = b.get(name_at..extra_at)?;
    let extra = b.get(extra_at..start)?;
    let mut name = decode_zip_name(raw, flags & 0x0800 != 0);
    let mut x = 0;
    while let (Some(id), Some(len)) = (u16_at(extra, x), u16_at(extra, x + 2)) {
        let Some(d) = extra.get(x + 4..x + 4 + usize::from(len)) else {
            break;
        };
        if id == 1 {
            let mut q = 0;
            for v in [&mut size, &mut packed] {
                if *v == 0xFFFF_FFFF
                    && let Some(n) = u64_at(d, q)
                {
                    *v = n;
                    q += 8;
                }
            }
        } else if id == 0x7075
            && u32_at(d, 1) == Some(crc32fast::hash(raw))
            && let Ok(s) = std::str::from_utf8(&d[5..])
        {
            name = s.to_owned();
        }
        x += 4 + usize::from(len);
    }
    let rest = &b[start..];
    let known = flags & 8 == 0 || packed != 0;
    let mut whole = usize::try_from(packed)
        .ok()
        .filter(|&n| known && n <= rest.len())
        .map(|n| (n, start + n));
    if !known {
        // The sizes come after the data; where that ends, the data itself has to tell.
        whole = None;
        let end = match method {
            8 => measure(rest).map(|m| {
                (crc, size) = (m.crc, m.size);
                m.packed
            }),
            0 => stored_end(rest).inspect(|&n| {
                (crc, size) = (crc32fast::hash(&rest[..n]), n as u64);
            }),
            _ => None,
        };
        if let Some(n) = end {
            whole = Some((n, start + n));
        }
    }
    let keep = !is_dir_name(raw) && flags & 1 == 0;
    let made = |method, crc, size, data| Found {
        name: normalize(&name),
        method,
        flags: flags & 6,
        time,
        crc,
        size,
        data,
    };
    let Some((n, mut next)) = whole else {
        let scrap = match method {
            _ if !keep || rest.is_empty() => None,
            0 => Some(rest.to_vec()),
            8 => Some(inflate_some(rest)),
            _ => None,
        };
        let found = scrap.filter(|s| !s.is_empty()).map(|s| {
            let (crc, size) = (crc32fast::hash(&s), s.len() as u64);
            made(0, crc, size, s.into())
        });
        return Some((found, None));
    };
    if flags & 8 != 0 {
        next = after_descriptor(b, next);
    }
    let found = keep.then(|| made(method, crc, size, rest[..n].into()));
    Some((found, Some(next)))
}

/// Whether another header, or the directory, starts at `at`.
fn is_header(b: &[u8], at: usize) -> bool {
    matches!(u32_at(b, at), Some(LFH_SIG | CDH_SIG | EOCD64_SIG))
}

/// The end of the data descriptor at `at`: 32 or 64 bits, with or without its mark.
fn after_descriptor(b: &[u8], at: usize) -> usize {
    let marked = u32_at(b, at) == Some(DESCRIPTOR_SIG);
    let sizes = if marked { [16, 24] } else { [12, 20] };
    let ends = sizes.map(|n| at + n);
    (ends.into_iter().chain([at]))
        .find(|&e| is_header(b, e))
        .unwrap_or(ends[0])
}

/// Where stored data of unknown length ends: at a descriptor that tells just that length.
fn stored_end(b: &[u8]) -> Option<usize> {
    let mut from = 0;
    while let Some(i) = b.get(from..)?.windows(4).position(|w| w == b"PK\x07\x08") {
        let at = from + i;
        if u32_at(b, at + 8).is_some_and(|n| n as usize == at) {
            return Some(at);
        }
        from = at + 4;
    }
    None
}

struct Measure {
    packed: usize,
    size: u64,
    crc: u32,
}

/// Runs `sink` over what the Deflate stream at the start of `b` unpacks to, as far as it goes.
/// The packed length when the stream ends within `b`.
fn inflate(b: &[u8], mut sink: impl FnMut(&[u8]) -> bool) -> Option<usize> {
    let mut z = Inflate::new(false, 15);
    let mut buf = vec![0; 64 << 10];
    loop {
        let (used, had) = (z.total_in(), z.total_out());
        let r = z.decompress(&b[used as usize..], &mut buf, InflateFlush::NoFlush);
        let n = (z.total_out() - had) as usize;
        if n > 0 && !sink(&buf[..n]) {
            return None;
        }
        match r {
            Ok(Status::StreamEnd) => return Some(z.total_in() as usize),
            Ok(_) if n > 0 || z.total_in() > used => {}
            _ => return None,
        }
    }
}

fn measure(b: &[u8]) -> Option<Measure> {
    let mut crc = crc32fast::Hasher::new();
    let mut size = 0;
    let packed = inflate(b, |d| {
        crc.update(d);
        size += d.len() as u64;
        true
    })?;
    Some(Measure {
        packed,
        size,
        crc: crc.finalize(),
    })
}

fn inflate_some(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    inflate(b, |d| {
        out.extend_from_slice(d);
        out.len() < MAX_SCRAP
    });
    out
}

/// Writes entries, then their directory.
#[derive(Default)]
struct Writer {
    bytes: Vec<u8>,
    directory: Vec<u8>,
    entries: usize,
}

impl Writer {
    fn add(&mut self, f: &Found) {
        let at = self.bytes.len();
        let (Ok(packed), Ok(size), Ok(offset), Ok(name)) = (
            u32::try_from(f.data.len()),
            u32::try_from(f.size),
            u32::try_from(at),
            u16::try_from(f.name.len()),
        ) else {
            return;
        };
        if at + f.data.len() + self.directory.len() > MAX_BYTES {
            return;
        }
        // What the local header and the directory both say.
        let mut same = Vec::with_capacity(26);
        same.extend_from_slice(&20u16.to_le_bytes());
        same.extend_from_slice(&(f.flags | 0x0800).to_le_bytes());
        same.extend_from_slice(&f.method.to_le_bytes());
        same.extend_from_slice(&f.time);
        for v in [f.crc, packed, size] {
            same.extend_from_slice(&v.to_le_bytes());
        }
        same.extend_from_slice(&name.to_le_bytes());
        same.extend_from_slice(&[0; 2]);

        self.bytes.extend_from_slice(&LFH_SIG.to_le_bytes());
        self.bytes.extend_from_slice(&same);
        self.bytes.extend_from_slice(f.name.as_bytes());
        self.bytes.extend_from_slice(&f.data);

        self.directory.extend_from_slice(&CDH_SIG.to_le_bytes());
        self.directory.extend_from_slice(&20u16.to_le_bytes());
        self.directory.extend_from_slice(&same);
        // No comment, first disk, no attributes.
        self.directory.extend_from_slice(&[0; 10]);
        self.directory.extend_from_slice(&offset.to_le_bytes());
        self.directory.extend_from_slice(f.name.as_bytes());
        self.entries += 1;
    }

    fn finish(mut self) -> Vec<u8> {
        let start = self.bytes.len() as u32;
        self.bytes.extend_from_slice(&self.directory);
        self.bytes.extend_from_slice(b"PK\x05\x06\0\0\0\0");
        let n = self.entries as u16;
        self.bytes.extend_from_slice(&n.to_le_bytes());
        self.bytes.extend_from_slice(&n.to_le_bytes());
        let size = self.directory.len() as u32;
        self.bytes.extend_from_slice(&size.to_le_bytes());
        self.bytes.extend_from_slice(&start.to_le_bytes());
        self.bytes.extend_from_slice(&[0; 2]);
        self.bytes
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write};

    use zip::write::SimpleFileOptions;
    use zip::{CompressionMethod, ZipWriter};

    use super::*;
    use crate::{Archive, Options};

    fn text(seed: u32) -> Vec<u8> {
        let mut x = seed;
        let mut words = String::new();
        for _ in 0..4000 {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            words.push_str(["one ", "two ", "three ", "four\n"][(x >> 16) as usize % 4]);
        }
        words.into_bytes()
    }

    const NAMES: [&str; 4] = ["mimetype", "folder/", "folder/one.txt", "folder/zwei ä.txt"];

    /// Entries of both methods; `told`: with their sizes in front.
    fn sample(told: bool) -> Vec<u8> {
        let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        let packed = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        fn fill<W: Write + std::io::Seek>(
            mut z: ZipWriter<W>,
            stored: SimpleFileOptions,
            packed: SimpleFileOptions,
        ) -> W {
            z.start_file(NAMES[0], stored).unwrap();
            z.write_all(b"text/plain").unwrap();
            z.add_directory("folder", stored).unwrap();
            for (i, n) in NAMES[2..].iter().enumerate() {
                z.start_file(*n, packed).unwrap();
                z.write_all(&text(i as u32)).unwrap();
            }
            z.finish().unwrap()
        }
        if told {
            return fill(ZipWriter::new(Cursor::new(Vec::new())), stored, packed).into_inner();
        }
        // Sizes behind the data, as a writer that can't go back leaves them.
        let mut out = fill(ZipWriter::new(Cursor::new(Vec::new())), stored, packed).into_inner();
        let mut made = Vec::new();
        let mut at = 0;
        while u32_at(&out, at) == Some(LFH_SIG) {
            let n = usize::from(u16_at(&out, at + 26).unwrap());
            let x = usize::from(u16_at(&out, at + 28).unwrap());
            let long = u32_at(&out, at + 18).unwrap() as usize;
            let told: Vec<u8> = out[at + 14..at + 26].to_vec();
            out[at + 6] |= 8;
            out[at + 14..at + 26].fill(0);
            let end = at + LFH_LEN + n + x + long;
            made.extend_from_slice(&out[at..end]);
            made.extend_from_slice(b"PK\x07\x08");
            made.extend_from_slice(&told);
            at = end;
        }
        made.extend_from_slice(b"PK\x01\x02");
        made
    }

    fn read(m: &Mended) -> Vec<(String, Vec<u8>)> {
        let a = Archive::from_bytes(m.bytes.clone(), Options::default()).unwrap();
        let read = |i: usize| (a.entries()[i].name.clone(), a.read(i).unwrap());
        (0..a.len()).map(read).collect()
    }

    #[test]
    fn a_whole_archive_is_left_alone() {
        assert_eq!(mend_zip(&sample(true)), None);
        assert_eq!(mend_zip(b"not a zip"), None);
        assert_eq!(mend_zip(b"PK\x03\x04"), None);
    }

    #[test]
    fn every_length_keeps_what_is_there() {
        for told in [true, false] {
            let whole = sample(told);
            let ends = if told {
                find_eocd(&whole).unwrap()
            } else {
                whole.len()
            };
            let mut most = 0;
            for n in (0..=ends).step_by(97).chain([ends]) {
                let Some(m) = mend_zip(&whole[..n]) else {
                    assert!(most == 0, "nothing left at {n}");
                    continue;
                };
                let all = read(&m);
                most = most.max(all.len());
                for (name, body) in &all {
                    let i = NAMES.iter().position(|x| x == name).unwrap();
                    let full = match i {
                        0 => b"text/plain".to_vec(),
                        i => text(i as u32 - 2),
                    };
                    if m.partial.as_ref() == Some(name) {
                        assert!(full.starts_with(body), "{name} at {n}");
                    } else {
                        assert!(full == *body, "{name} at {n}");
                    }
                }
            }
            assert_eq!(most, 3);
            assert_eq!(mend_zip(&whole[..ends]).unwrap().partial, None);
        }
    }
}
