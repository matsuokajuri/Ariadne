//! The `VisioDocument` stream of binary drawings (Visio 5 to 2010) as a tree.
//!
//! The stream starts with a pointer to its trailer, and pointers lead on from there: to one
//! piece of data that may hold a table of further pointers, or to a run of chunks, each with a
//! header that says how deep it stands. Either may be packed. Three generations differ in the
//! widths of the headers; the layouts follow the public description in libvisio (MPL-2.0),
//! checked against a drawing of Visio 2003.

/// Most bytes unpacked and copied from one file.
const MAX_BYTES: usize = 512 << 20;
/// Most pieces read from one file.
const MAX_NODES: usize = 4_000_000;
/// Deepest nesting followed.
const MAX_DEPTH: usize = 48;

pub(crate) const COLORS: u32 = 0x16;
const OLE_LIST: u32 = 0x0D;
const OLE_DATA: u32 = 0x1F;
const NAME_LIST: u32 = 0x2C;
const NAME: u32 = 0x2D;
const NAME_INDEX: u32 = 0xC9;
const SHAPE_DATA: u32 = 0xD1;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Debug)]
pub(crate) enum Version {
    /// Visio 5 and before.
    V5,
    /// Visio 2000 and 2002.
    V6,
    /// Visio 2003 to 2010.
    V11,
}

/// One piece of the document.
#[derive(Debug, Default)]
pub(crate) struct Node {
    pub kind: u32,
    pub id: u32,
    pub data: Vec<u8>,
    pub kids: Vec<Node>,
    /// The ids of a list's members in their order, when it says one.
    pub order: Vec<u32>,
    /// Of pages: not a background.
    pub front: bool,
}

impl Node {
    pub fn u8(&self, at: usize) -> Option<u8> {
        self.data.get(at).copied()
    }
    pub fn u16(&self, at: usize) -> Option<u16> {
        u16_at(&self.data, at)
    }
    pub fn u32(&self, at: usize) -> Option<u32> {
        u32_at(&self.data, at)
    }
    pub fn f64(&self, at: usize) -> Option<f64> {
        let v = f64::from_le_bytes(self.data.get(at..at.checked_add(8)?)?.try_into().ok()?);
        v.is_finite().then_some(v)
    }

    pub fn all(&self, kind: u32) -> impl Iterator<Item = &Node> {
        self.kids.iter().filter(move |k| k.kind == kind)
    }

    /// The members: those the list names first, then the others as they stand.
    pub fn ordered(&self) -> Vec<&Node> {
        let mut out: Vec<&Node> = Vec::with_capacity(self.kids.len());
        let at: std::collections::HashMap<u32, usize> = (self.kids.iter().enumerate())
            .rev()
            .map(|(i, k)| (k.id, i))
            .collect();
        let mut used = vec![false; self.kids.len()];
        for id in &self.order {
            if let Some(&i) = at.get(id)
                && !std::mem::replace(&mut used[i], true)
            {
                out.push(&self.kids[i]);
            }
        }
        out.extend((self.kids.iter().zip(&used)).filter_map(|(k, u)| (!u).then_some(k)));
        out
    }
}

pub(crate) fn u16_at(d: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        d.get(o..o.checked_add(2)?)?.try_into().ok()?,
    ))
}

pub(crate) fn u32_at(d: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        d.get(o..o.checked_add(4)?)?.try_into().ok()?,
    ))
}

struct Pointer {
    kind: u32,
    format: u16,
    at: usize,
    len: usize,
}

struct Tree<'a> {
    d: &'a [u8],
    ver: Version,
    bytes: usize,
    nodes: usize,
}

/// The magic of the stream, which starts files older than compound ones too.
pub(crate) const MAGIC: &[u8] = b"Visio (TM) Drawing\r\n\0";

/// Reads the whole document: its trailer with everything under it.
pub(crate) fn read(d: &[u8]) -> Option<(Version, Node)> {
    if !d.starts_with(MAGIC) {
        return None;
    }
    let ver = match d.get(0x1A)? {
        1..=5 => Version::V5,
        6 => Version::V6,
        11 => Version::V11,
        _ => return None,
    };
    let mut t = Tree {
        d,
        ver,
        bytes: MAX_BYTES,
        nodes: MAX_NODES,
    };
    let trailer = t.pointer(d, 0x24)?;
    Some((ver, t.stream(&trailer, 0, 0)?))
}

/// Unpacks a stream: literals and copies from the last 4096 bytes, eight to a flag byte.
fn unpack(b: &[u8], most: usize) -> Vec<u8> {
    let mut ring = [0u8; 4096];
    let mut out = Vec::with_capacity((b.len() * 3).min(most));
    let mut at = 0;
    'all: while let Some(&flags) = b.get(at) {
        at += 1;
        for bit in 0..8 {
            if out.len() >= most {
                break 'all;
            }
            if flags >> bit & 1 != 0 {
                let Some(&c) = b.get(at) else { break 'all };
                at += 1;
                ring[out.len() & 4095] = c;
                out.push(c);
            } else {
                let Some(&[low, high]) = b.get(at..at + 2).and_then(|v| v.first_chunk()) else {
                    break 'all;
                };
                at += 2;
                let from = (usize::from(high & 0xF0) << 4 | usize::from(low)) + 18;
                for i in 0..usize::from(high & 15) + 3 {
                    let c = ring[(from + i) & 4095];
                    ring[out.len() & 4095] = c;
                    out.push(c);
                }
            }
        }
    }
    out
}

impl Tree<'_> {
    fn pointer(&self, b: &[u8], o: usize) -> Option<Pointer> {
        let (kind, format) = match self.ver {
            Version::V5 => (u32::from(*b.get(o)?), u16::from(*b.get(o + 2)?)),
            _ => (u32_at(b, o)?, u16_at(b, o + 16)?),
        };
        Some(Pointer {
            kind,
            format,
            at: u32_at(b, o + 8)? as usize,
            len: u32_at(b, o + 12)? as usize,
        })
    }

    /// `n` bytes more; `None` once there are too many.
    fn take(&mut self, n: usize) -> Option<()> {
        self.bytes = self.bytes.checked_sub(n)?;
        self.nodes = self.nodes.checked_sub(1)?;
        Some(())
    }

    fn stream(&mut self, p: &Pointer, id: u32, depth: usize) -> Option<Node> {
        let end = p.at.saturating_add(p.len).min(self.d.len());
        let raw = self.d.get(p.at..end)?;
        // What is packed starts with four bytes of its own.
        let packed = p.format & 2 != 0;
        let b = if packed {
            unpack(raw, self.bytes)
        } else {
            raw.to_vec()
        };
        self.take(b.len())?;
        let front = p.format & 1 != 0;
        if matches!(p.format >> 4 & 15, 8 | 0xC | 0xD) {
            let mut all = self.chunks(&b, depth);
            // The first is the stream's own piece.
            if all.first().is_some_and(|n| n.kind == p.kind) {
                let mut own = all.remove(0);
                (own.id, own.front) = (id, front);
                own.kids.extend(all);
                return Some(own);
            }
            return Some(Node {
                kind: p.kind,
                id,
                kids: all,
                front,
                ..Node::default()
            });
        }
        let mut b = b;
        if packed {
            b.drain(..b.len().min(4));
        }
        let kids = match p.format >> 4 & 15 {
            0 => matches!(p.kind, 0x64..=0x76 | OLE_LIST),
            5 => p.kind != COLORS,
            _ => false,
        };
        let mut own = Node {
            kind: p.kind,
            id,
            front,
            ..Node::default()
        };
        if kids && depth < MAX_DEPTH {
            own.kids = self.table(&b, p.kind, depth).unwrap_or_default();
        }
        self.members(&mut own, &b, depth);
        own.data = b;
        Some(own)
    }

    /// The streams a table of pointers leads to, in their order.
    fn table(&mut self, b: &[u8], kind: u32, depth: usize) -> Option<Vec<Node>> {
        let (start, count, size, ordered) = if self.ver == Version::V5 {
            let at = match kind {
                0x14 => 0x82,
                0x15 => 0x42,
                0x18 => 0x2E,
                0x1A => 0x12,
                0x1D | 0x4E => 0x1E,
                0x1E => 0x36,
                k if k > 0x45 => 0x1E,
                _ => 0x0A,
            };
            (at + 2, usize::from(u16_at(b, at)?), 16, 0)
        } else {
            let at = u32_at(b, 0)? as usize;
            let ordered = u32_at(b, at.checked_sub(4)?)? as usize;
            (at.checked_add(8)?, u32_at(b, at)? as usize, 18, ordered)
        };
        let end = count.checked_mul(size)?.checked_add(start)?;
        if end > b.len() {
            return None;
        }
        let mut order: Vec<usize> = Vec::new();
        if ordered > 1 && ordered <= (b.len() - end) / 4 {
            order = (0..ordered)
                .filter_map(|i| u32_at(b, end + 4 * i).map(|i| i as usize))
                .collect();
        }
        let mut done = vec![false; count];
        let mut out = Vec::new();
        for i in order.into_iter().chain(0..count) {
            if done.get(i).is_none_or(|d| *d) {
                continue;
            }
            done[i] = true;
            let p = self.pointer(b, start + i * size)?;
            if p.kind == 0 || p.len == 0 {
                continue;
            }
            out.extend(self.stream(&p, i as u32, depth + 1));
            if self.nodes == 0 {
                break;
            }
        }
        Some(out)
    }

    /// A run of chunks, put under each other by the levels they say.
    fn chunks(&mut self, b: &[u8], depth: usize) -> Vec<Node> {
        // The open ones, outermost first.
        let mut open: Vec<(u32, Node)> = vec![(0, Node::default())];
        let shut = |open: &mut Vec<(u32, Node)>, level: u32| {
            while open.len() > 1 && open.last().is_some_and(|o| o.0 > level) {
                let done = open.pop().map(|o| o.1);
                if let Some(o) = open.last_mut() {
                    o.1.kids.extend(done);
                }
            }
        };
        let mut at = 0;
        loop {
            while b.get(at) == Some(&0) {
                at += 1;
            }
            let Some((mut n, level, size, tail)) = self.chunk(b, at) else {
                break;
            };
            if self.take(n.data.len()).is_none() {
                break;
            }
            self.members(&mut n, &[], depth);
            // Levels are counted from one here: nought is the holder of all.
            shut(&mut open, level);
            if open.len() < MAX_DEPTH {
                open.push((level + 1, n));
            } else if let Some(o) = open.last_mut() {
                o.1.kids.push(n);
            }
            at = match at.checked_add(size).and_then(|a| a.checked_add(tail)) {
                Some(a) if a < b.len() => a,
                _ => break,
            };
        }
        shut(&mut open, 0);
        open.swap_remove(0).1.kids
    }

    /// The chunk at `at`, its level, its size with the header, and what follows it.
    fn chunk(&self, b: &[u8], at: usize) -> Option<(Node, u32, usize, usize)> {
        let (kind, id, list, len, level, mark, head);
        if self.ver == Version::V5 {
            kind = u32::from(u16_at(b, at)?);
            id = u32::from(u16_at(b, at + 2)?);
            (level, mark) = (u32::from(*b.get(at + 4)?), *b.get(at + 5)?);
            list = u16_at(b, at + 6)? != 0;
            (len, head) = (u32_at(b, at + 8)? as usize, 12);
        } else {
            (kind, id) = (u32_at(b, at)?, u32_at(b, at + 4)?);
            list = u32_at(b, at + 8)? != 0;
            len = u32_at(b, at + 12)? as usize;
            level = u32::from(u16_at(b, at + 16)?);
            (mark, head) = (*b.get(at + 18)?, 19);
        }
        let from = at + head;
        let end = from.checked_add(len)?.min(b.len());
        let data = b.get(from..end)?.to_vec();
        let mut n = Node {
            kind,
            id,
            data,
            ..Node::default()
        };
        if list && self.ver != Version::V5 {
            n.order = order(b.get(from..)?);
        }
        let tail = self.tail(kind, list, level, mark);
        Some((n, level, head + len, tail))
    }

    /// The bytes between a chunk's data and the next header.
    fn tail(&self, kind: u32, list: bool, level: u32, mark: u8) -> usize {
        match self.ver {
            Version::V5 => 0,
            Version::V6 => match kind {
                OLE_DATA | NAME_INDEX => 0,
                _ if list => 8,
                0x64..=0x73 | 0x76 | NAME_LIST | OLE_LIST => 8,
                _ => 0,
            },
            Version::V11 => {
                if matches!(kind, OLE_DATA | NAME_INDEX | NAME | SHAPE_DATA) {
                    return 0;
                }
                let head = list
                    || matches!(
                        kind,
                        0x71 | 0x70 | 0x6B | 0x6A | 0x69 | 0x66 | 0x65 | NAME_LIST
                    );
                let sum = list
                    || level == 2 && (mark == 0x55 || mark == 0x54 && kind == 0xAA)
                    || level == 3 && !matches!(mark, 0x50 | 0x54)
                    || matches!(
                        kind,
                        0x64..=0x66 | 0x69..=0x6B | 0x6F | 0x71 | 0x92 | 0xA9 | 0xB4 | 0xB6 | 0xB9
                            | 0xC7
                    );
                usize::from(head) * 8 + usize::from(sum) * 4
            }
        }
    }

    /// Lists of the oldest generation hold their members themselves: at the end, how many
    /// there are, and for each what it is and where it starts, the last one first.
    fn members(&mut self, n: &mut Node, b: &[u8], depth: usize) {
        if self.ver != Version::V5 || !matches!(n.kind, 0x64..=0x76) || depth >= MAX_DEPTH {
            return;
        }
        let b = if n.data.is_empty() { b } else { &n.data };
        let mut read = || -> Option<Vec<Node>> {
            let foot = b.len().checked_sub(4)?;
            let count = usize::from(u16_at(b, foot)?);
            let mut end = usize::from(u16_at(b, foot + 2)?);
            let table = foot.checked_sub(4 * count)?;
            let mut out = Vec::new();
            for i in 0..count {
                let kind = u32::from(u16_at(b, table + 4 * i)?);
                let at = usize::from(u16_at(b, table + 4 * i + 2)?);
                let from = at.next_multiple_of(4);
                if from >= end {
                    continue;
                }
                let data = b.get(from..end.min(table))?.to_vec();
                end = at;
                self.take(data.len())?;
                let mut one = Node {
                    kind,
                    id: i as u32,
                    data,
                    ..Node::default()
                };
                self.members(&mut one, &[], depth + 1);
                out.push(one);
            }
            Some(out)
        };
        let kids = read().unwrap_or_default();
        n.kids.extend(kids);
    }
}

/// The order a list gives: the sizes of its own part and of the ids after it come first.
fn order(b: &[u8]) -> Vec<u32> {
    let read = || {
        let own = u32_at(b, 0)? as usize;
        let len = u32_at(b, 4)? as usize;
        let from = own.checked_add(8)?;
        b.get(from..from.checked_add(len)?)
    };
    let ids = read().unwrap_or_default().as_chunks::<4>().0;
    ids.iter().map(|v| u32::from_le_bytes(*v)).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Everything as literals.
    pub fn pack(b: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        for c in b.chunks(8) {
            out.push(0xFF);
            out.extend(c);
        }
        out
    }

    #[test]
    fn copies_reach_back() {
        // "ab", then six from two back, then what was never written.
        let from = (4096 - 18u16).to_le_bytes();
        let b = [0b0000_0011, b'a', b'b', from[0], (from[1] << 4) | 3, 100, 0];
        assert_eq!(unpack(&b, 100), b"abababab\0\0\0");
        assert_eq!(unpack(&pack(b"0123456789"), 100), b"0123456789");
        assert!(unpack(&pack(&[7; 100]), 10).len() <= 18);
    }
}
