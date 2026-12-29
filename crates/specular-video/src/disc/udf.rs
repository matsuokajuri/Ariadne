//! The file systems of discs as they are kept in an image: UDF (every DVD and Blu-ray disc)
//! and ISO 9660 (DVDs have both). Read only as far as finding files by their paths.

use std::collections::HashMap;

/// Bytes of a file: where they are in the image, and how many.
pub type Extent = (u64, u64);

pub const SECTOR: u64 = 2048;
/// Entries of a directory looked at, and directories in all.
const MOST: usize = 20_000;
/// The longest directory read.
const LONGEST: u64 = 16 << 20;

/// Reads `len` bytes at an offset of the image, all of them.
pub type Read<'a> = &'a dyn Fn(u64, usize) -> Option<Vec<u8>>;

/// The files of an image by their paths: upper case, `/` between the parts.
#[derive(Debug, Default)]
pub struct Tree {
    pub label: String,
    pub files: HashMap<String, Vec<Extent>>,
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    b.get(at..at + 2)
        .map_or(0, |b| u16::from_le_bytes([b[0], b[1]]))
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4)
        .map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// The files of the image `read` gives, `len` bytes long.
pub fn tree(read: Read, len: u64) -> Option<Tree> {
    let udf = Udf::open(read, len).and_then(|u| u.tree());
    udf.filter(|t| !t.files.is_empty()).or_else(|| iso(read))
}

/// Extents that touch, as one.
fn join(list: impl IntoIterator<Item = Extent>) -> Vec<Extent> {
    let mut out: Vec<Extent> = Vec::new();
    for (at, n) in list.into_iter().filter(|e| e.1 > 0) {
        match out.last_mut() {
            Some(l) if l.0 + l.1 == at => l.1 += n,
            _ => out.push((at, n)),
        }
    }
    out
}

fn gather(read: Read, extents: &[Extent]) -> Option<Vec<u8>> {
    if extents.iter().map(|e| e.1).sum::<u64>() > LONGEST {
        return None;
    }
    let mut out = Vec::new();
    for &(at, n) in extents {
        out.extend(read(at, n as usize)?);
    }
    Some(out)
}

/// A partition as the volume's map names it.
enum Map {
    /// Blocks from this sector on.
    Plain(u64),
    /// Blocks of the metadata file.
    Meta(Vec<Extent>),
}

struct Udf<'a> {
    read: Read<'a>,
    maps: Vec<Map>,
    root: (u32, u16),
    label: String,
}

/// A node: whether a directory, and its bytes (or where they are).
enum Node {
    Inline(bool, Vec<u8>),
    Out(bool, Vec<Extent>),
}

/// A name of OSTA compressed Unicode: its first byte says how wide the characters are.
fn cs0(b: &[u8]) -> String {
    match b.split_first() {
        Some((16 | 255, rest)) => {
            let wide: Vec<u16> = rest
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_be_bytes(*c))
                .collect();
            String::from_utf16_lossy(&wide)
        }
        Some((_, rest)) => rest.iter().map(|&b| char::from(b)).collect(),
        None => String::new(),
    }
}

impl<'a> Udf<'a> {
    fn open(read: Read<'a>, len: u64) -> Option<Udf<'a>> {
        let last = (len / SECTOR).checked_sub(1)?;
        let anchor = [256, last, last.saturating_sub(256), 512]
            .into_iter()
            .find_map(|at| {
                let b = read(at * SECTOR, 512)?;
                (u16_at(&b, 0) == 2).then_some(b)
            })?;
        let mut parts: HashMap<u16, u64> = HashMap::new();
        let mut volume: Option<Vec<u8>> = None;
        for at in [16, 24] {
            let (n, start) = (u32_at(&anchor, at), u32_at(&anchor, at + 4));
            for k in 0..u64::from(n / SECTOR as u32).min(64) {
                let Some(b) = read((u64::from(start) + k) * SECTOR, SECTOR as usize) else {
                    break;
                };
                match u16_at(&b, 0) {
                    5 => {
                        let _ = parts
                            .entry(u16_at(&b, 22))
                            .or_insert(u64::from(u32_at(&b, 188)));
                    }
                    6 => volume = Some(b),
                    8 => break,
                    _ => {}
                }
            }
            if volume.is_some() && !parts.is_empty() {
                break;
            }
        }
        let v = volume?;
        if u32_at(&v, 212) != SECTOR as u32 {
            return None;
        }
        let mut u = Udf {
            read,
            maps: Vec::new(),
            root: (0, 0),
            label: String::new(),
        };
        let mut at = 440;
        for _ in 0..u32_at(&v, 268).min(8) {
            let m = v.get(at..)?;
            let size = usize::from(*m.get(1)?);
            if size == 0 {
                break;
            }
            let map = if m[0] == 1 {
                Map::Plain(*parts.get(&u16_at(m, 4))?)
            } else {
                let start = *parts.get(&u16_at(m, 38))?;
                if m.get(5..28)?.starts_with(b"*UDF Metadata Partition") {
                    // The metadata file is in the partition around it, or its mirror is.
                    u.maps.push(Map::Plain(start));
                    let own = u.maps.len() as u16 - 1;
                    let file =
                        [40, 44]
                            .into_iter()
                            .find_map(|k| match u.node(u32_at(m, k), own)? {
                                Node::Out(_, e) if !e.is_empty() => Some(e),
                                _ => None,
                            });
                    u.maps.pop();
                    Map::Meta(file?)
                } else if m.get(5..28)?.starts_with(b"*UDF Virtual Partition") {
                    return None;
                } else {
                    Map::Plain(start)
                }
            };
            u.maps.push(map);
            at += size;
        }
        // The file set, then the root.
        let set = u.block(u32_at(&v, 252), u16_at(&v, 256))?;
        let b = read(set, SECTOR as usize)?;
        if u16_at(&b, 0) != 256 {
            return None;
        }
        u.root = (u32_at(&b, 404), u16_at(&b, 408));
        let id = v.get(84..212)?;
        let n = usize::from(id[127]).min(127);
        u.label = cs0(&id[..n]).trim_matches(['\0', ' ']).to_owned();
        Some(u)
    }

    /// Where a block of a partition is in the image.
    fn block(&self, block: u32, part: u16) -> Option<u64> {
        self.place(block, part, SECTOR).first().map(|e| e.0)
    }

    /// Where `len` bytes from a block of a partition on are.
    fn place(&self, block: u32, part: u16, len: u64) -> Vec<Extent> {
        match self.maps.get(usize::from(part)) {
            Some(Map::Plain(start)) => vec![((start + u64::from(block)) * SECTOR, len)],
            Some(Map::Meta(file)) => cut(file, u64::from(block) * SECTOR, len),
            None => Vec::new(),
        }
    }

    fn node(&self, block: u32, part: u16) -> Option<Node> {
        let b = (self.read)(self.block(block, part)?, SECTOR as usize)?;
        // A file entry, or an extended one.
        let (sizes, from) = match u16_at(&b, 0) {
            261 => (168, 176),
            266 => (208, 216),
            _ => return None,
        };
        let len = u64::from(u32_at(&b, 56)) | u64::from(u32_at(&b, 60)) << 32;
        let dir = b[27] == 4;
        let from = from + u32_at(&b, sizes) as usize;
        let to = from.checked_add(u32_at(&b, sizes + 4) as usize)?;
        let mut list = b.get(from..to.min(b.len()))?.to_vec();
        let kind = u16_at(&b, 34) & 7;
        if kind == 3 {
            list.truncate(len as usize);
            return Some(Node::Inline(dir, list));
        }
        let step = if kind == 0 { 8 } else { 16 };
        let mut out = Vec::new();
        let (mut at, mut left) = (0, len);
        while left > 0 && out.len() < MOST {
            let Some(d) = list.get(at..at + step) else {
                break;
            };
            at += step;
            let (n, block) = (u32_at(d, 0), u32_at(d, 4));
            let own = if kind == 0 { part } else { u16_at(d, 8) };
            let size = u64::from(n & 0x3FFF_FFFF);
            match n >> 30 {
                _ if size == 0 => break,
                // The list goes on elsewhere.
                3 => {
                    let b = (self.read)(self.block(block, own)?, SECTOR as usize)?;
                    if u16_at(&b, 0) != 258 {
                        break;
                    }
                    let to = (24 + u32_at(&b, 20) as usize).min(b.len());
                    list = b.get(24..to)?.to_vec();
                    at = 0;
                }
                0 => {
                    let take = size.min(left);
                    out.extend(self.place(block, own, take));
                    left -= take;
                }
                // Not recorded.
                _ => return None,
            }
        }
        Some(Node::Out(dir, join(out)))
    }

    fn tree(&self) -> Option<Tree> {
        let mut t = Tree {
            label: self.label.clone(),
            ..Tree::default()
        };
        let mut todo = vec![(String::new(), self.root)];
        let mut seen = 0;
        while let Some((path, (block, part))) = todo.pop() {
            let Some(node) = self.node(block, part) else {
                continue;
            };
            let bytes = match node {
                Node::Inline(true, b) => b,
                Node::Out(true, e) => match gather(self.read, &e) {
                    Some(b) => b,
                    None => continue,
                },
                Node::Out(false, e) => {
                    t.files.insert(path, e);
                    continue;
                }
                Node::Inline(false, _) => continue,
            };
            let mut at = 0;
            while let Some(d) = bytes.get(at..).filter(|d| d.len() >= 38) {
                seen += 1;
                if u16_at(d, 0) != 257 || seen > MOST {
                    break;
                }
                let name_at = 38 + usize::from(u16_at(d, 36));
                let name_to = name_at + usize::from(d[19]);
                // Not the parent, not a deleted one.
                if d[18] & 0x0C == 0
                    && let Some(n) = d.get(name_at..name_to)
                {
                    let mut p = path.clone();
                    if !p.is_empty() {
                        p.push('/');
                    }
                    p.push_str(&cs0(n).to_uppercase());
                    if p.matches('/').count() < 8 {
                        todo.push((p, (u32_at(d, 24), u16_at(d, 28))));
                    }
                }
                at += name_to.next_multiple_of(4);
            }
        }
        Some(t)
    }
}

/// `len` bytes at `from` of what `extents` hold.
pub fn cut(extents: &[Extent], from: u64, len: u64) -> Vec<Extent> {
    let mut out = Vec::new();
    let (mut skip, mut left) = (from, len);
    for &(at, n) in extents {
        if left == 0 {
            break;
        }
        if skip >= n {
            skip -= n;
            continue;
        }
        let take = (n - skip).min(left);
        out.push((at + skip, take));
        left -= take;
        skip = 0;
    }
    join(out)
}

/// The files of an ISO 9660 image.
fn iso(read: Read) -> Option<Tree> {
    let v = read(16 * SECTOR, SECTOR as usize)?;
    if v[0] != 1 || &v[1..6] != b"CD001" || u16_at(&v, 128) != SECTOR as u16 {
        return None;
    }
    let mut t = Tree {
        label: String::from_utf8_lossy(&v[40..72]).trim().to_owned(),
        ..Tree::default()
    };
    let start = |r: &[u8]| (u64::from(u32_at(r, 2)) * SECTOR, u64::from(u32_at(r, 10)));
    let mut todo = vec![(String::new(), start(&v[156..190]))];
    let mut seen = 0;
    while let Some((path, extent)) = todo.pop() {
        let Some(b) = gather(read, &[extent]) else {
            continue;
        };
        let mut at = 0;
        while at < b.len() && seen < MOST {
            let n = usize::from(b[at]);
            if n == 0 {
                // Records do not cross sectors.
                at = (at + 1).next_multiple_of(SECTOR as usize);
                continue;
            }
            let Some(r) = b.get(at..at + n).filter(|r| r.len() > 33) else {
                break;
            };
            at += n;
            seen += 1;
            let Some(name) = r.get(33..33 + usize::from(r[32])) else {
                continue;
            };
            if matches!(name, [0] | [1]) {
                continue;
            }
            let name = String::from_utf8_lossy(name).to_uppercase();
            let name = name.split(';').next().unwrap_or_default();
            let name = name.trim_end_matches('.');
            let p = if path.is_empty() {
                name.to_owned()
            } else {
                format!("{path}/{name}")
            };
            if r[25] & 2 != 0 {
                if p.matches('/').count() < 8 {
                    todo.push((p, start(r)));
                }
            } else {
                // One in several extents has a record for each.
                let list = t.files.entry(p).or_default();
                *list = join(list.drain(..).chain([start(r)]));
            }
        }
    }
    Some(t)
}
