//! The revision store OneNote 2010 to 2021 write: lists of "file nodes" kept in fragments all
//! over the file, saying which revisions of which object spaces there are and where their
//! objects lie. [MS-ONESTORE] 2.2 to 2.5.
//!
//! Lists are read when they are needed and never nest on the stack: each level knows which
//! kind of list it looks into. The transaction log says how many nodes of a list count; what
//! follows them was being written when the file was last saved.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::bytes::{Bytes, Guid, guid_from_text, utf16};
use crate::store::{Faults, File, HISTORY, Id, Names, Object, Place, Space};

const LIST_MAGIC: u64 = 0xA456_7AB1_F5F7_F4C4;

/// A piece of the file.
#[derive(Clone, Copy)]
struct Chunk {
    at: u64,
    len: u64,
}

struct Node<'a> {
    kind: u32,
    /// What it points to: data, or another list.
    chunk: Option<Chunk>,
    body: Bytes<'a>,
}

pub struct Desktop<'a> {
    data: &'a [u8],
    /// List id → how many of its nodes count.
    counts: HashMap<u32, u32>,
    root: Option<Id>,
    spaces: Vec<(Id, Chunk)>,
    files: HashMap<Guid, Chunk>,
    pub faults: Faults,
    /// Nodes and id table entries that may still be read: lists that point at each other would
    /// never end.
    budget: Cell<usize>,
}

fn id(b: &mut Bytes) -> Option<Id> {
    Some(Id {
        guid: b.guid()?,
        n: b.u32()?,
    })
}

/// A 64-bit place and 32-bit length; `None` for the nil and zero ones.
fn chunk64(b: &mut Bytes) -> Option<Chunk> {
    let (at, len) = (b.u64()?, b.u32()?);
    (at != u64::MAX && len != 0).then_some(Chunk {
        at,
        len: len.into(),
    })
}

/// A string with its length in front.
fn text(b: &mut Bytes) -> Option<String> {
    let n = b.u32()? as usize;
    b.take(n.checked_mul(2)?).map(utf16)
}

impl<'a> Desktop<'a> {
    /// `data` starts with the 1024-byte header.
    pub fn open(data: &'a [u8]) -> Self {
        let mut me = Self {
            data,
            counts: HashMap::new(),
            root: None,
            spaces: Vec::new(),
            files: HashMap::new(),
            faults: Faults::default(),
            // Few nodes are as small as eight bytes, and each belongs to one page.
            budget: Cell::new((data.len() / 8).max(1 << 16)),
        };
        let field = |at: usize| data.get(at..).map(Bytes);
        let transactions = field(96).and_then(|mut b| b.u32()).unwrap_or(0);
        if let Some(log) = field(160).and_then(|mut b| chunk64(&mut b)) {
            me.log(log, transactions);
        }
        let Some(root) = field(172).and_then(|mut b| chunk64(&mut b)) else {
            me.faults.truncated.set(true);
            return me;
        };
        for mut n in me.list(root) {
            match (n.kind, n.chunk) {
                (0x004, _) => me.root = id(&mut n.body),
                (0x008, Some(chunk)) => {
                    if let Some(space) = id(&mut n.body) {
                        me.spaces.push((space, chunk));
                    }
                }
                (0x090, Some(chunk)) => {
                    for mut f in me.list(chunk) {
                        if let (0x094, Some(at), Some(guid)) = (f.kind, f.chunk, f.body.guid()) {
                            me.files.insert(guid, at);
                        }
                    }
                }
                _ => {}
            }
        }
        me
    }

    pub fn root(&self) -> Option<Place> {
        self.root.map(|r| (Id::default(), r))
    }

    pub fn places(&self) -> Vec<Place> {
        self.spaces.iter().map(|s| (Id::default(), s.0)).collect()
    }

    /// The end of the transaction log, where a package may follow (see `crate::open`).
    pub fn after_log(data: &[u8]) -> Option<usize> {
        let log = chunk64(&mut Bytes(data.get(160..)?))?;
        log.at.checked_add(log.len)?.try_into().ok()
    }

    /// The chunk's bytes; those there are when the file is cut off.
    fn piece(&self, c: Chunk) -> Option<&'a [u8]> {
        let rest = usize::try_from(c.at).ok().and_then(|a| self.data.get(a..));
        let Some(rest) = rest else {
            self.faults.truncated.set(true);
            return None;
        };
        let len = usize::try_from(c.len).unwrap_or(usize::MAX);
        if len > rest.len() {
            self.faults.truncated.set(true);
        }
        Some(rest.get(..len).unwrap_or(rest))
    }

    /// Reads how many nodes of each list count after the last finished transaction.
    fn log(&mut self, first: Chunk, transactions: u32) {
        let mut next = Some(first);
        // The parts of a log don't overlap.
        let mut left = self.data.len();
        let mut done = 0;
        while let Some(c) = next {
            let Some(b) = self.piece(c) else { return };
            let Some(rest) = left.checked_sub(b.len()).filter(|_| !b.is_empty()) else {
                self.faults.damage();
                return;
            };
            left = rest;
            let whole = b.len() as u64 == c.len;
            let entries = if whole {
                b.len().saturating_sub(12)
            } else {
                b.len()
            };
            let mut entry = Bytes(b.get(..entries).unwrap_or_default());
            while let (Some(list), Some(count)) = (entry.u32(), entry.u32()) {
                // Entry 1 closes a transaction with its checksum.
                if list == 1 {
                    done += 1;
                    if done >= transactions {
                        return;
                    }
                } else if list != 0 {
                    self.counts.insert(list, count);
                }
            }
            next = whole
                .then(|| chunk64(&mut Bytes(b.get(entries..)?)))
                .flatten();
        }
    }

    /// Takes `n` from the budget; `None` when it is used up.
    fn spend(&self, n: usize) -> Option<()> {
        let left = self.budget.get().checked_sub(n);
        self.budget.set(left.unwrap_or(0));
        if left.is_none() {
            self.faults.damage();
        }
        left.map(|_| ())
    }

    fn list(&self, first: Chunk) -> Vec<Node<'a>> {
        let mut nodes = Vec::new();
        let mut next = Some(first);
        let mut seen = HashSet::new();
        let mut left = None;
        while let Some(c) = next.take() {
            if !seen.insert(c.at) {
                self.faults.damage();
                break;
            }
            if self.spend(1).is_none() {
                break;
            }
            let Some(all) = self.piece(c) else { break };
            let whole = all.len() as u64 == c.len;
            let mut b = Bytes(all);
            if b.u64() != Some(LIST_MAGIC) {
                self.faults.damage();
                break;
            }
            let (Some(list), Some(_part)) = (b.u32(), b.u32()) else {
                break;
            };
            // The reference to the next fragment and the footer close a fragment.
            let end = all.len().saturating_sub(if whole { 36 } else { 16 });
            let mut inside = Bytes(b.0.get(..end).unwrap_or_default());
            let left = left.get_or_insert_with(|| self.counts.get(&list).copied());
            while *left != Some(0) {
                if self.spend(1).is_none() {
                    return nodes;
                }
                let Some(head) = Bytes(inside.0).u32() else {
                    break;
                };
                let kind = head & 0x3FF;
                // Zeros fill the rest; 0xFF says the list goes on in the next fragment.
                if kind == 0 || kind == 0xFF {
                    break;
                }
                let Some(node) = inside.take(((head >> 10) & 0x1FFF) as usize) else {
                    self.faults.damage();
                    break;
                };
                let mut body = Bytes(node);
                if body.u32().is_none() {
                    self.faults.damage();
                    break;
                }
                if let Some(n) = left {
                    *n -= 1;
                }
                let chunk = if (head >> 27) & 0xF == 0 {
                    None
                } else {
                    let (at, len) = ((head >> 23) & 3, (head >> 25) & 3);
                    let Some(c) = reference(&mut body, at, len) else {
                        self.faults.damage();
                        continue;
                    };
                    c
                };
                nodes.push(Node { kind, chunk, body });
            }
            if *left == Some(0) {
                break;
            }
            if whole {
                next = all
                    .get(all.len().saturating_sub(20)..)
                    .and_then(|t| chunk64(&mut Bytes(t)));
            }
        }
        nodes
    }

    /// The current revision of a space.
    pub fn space(&self, want: Id) -> Option<Space<'a>> {
        // A space is declared again when the file is repaired; the last word counts.
        let chunk = self.spaces.iter().rev().find(|s| s.0 == want)?.1;
        let newest = self
            .list(chunk)
            .into_iter()
            .rev()
            .find(|n| n.kind == 0x010)?
            .chunk?;
        let nodes = self.list(newest);
        // Where each revision starts, and the one it changes.
        let mut revisions: HashMap<Id, (usize, Id)> = HashMap::new();
        let mut active = None;
        let mut contexts = HashSet::new();
        for (i, n) in nodes.iter().enumerate() {
            let mut b = n.body;
            match n.kind {
                0x01B | 0x01E | 0x01F => {
                    let (Some(rid), Some(base)) = (id(&mut b), id(&mut b)) else {
                        continue;
                    };
                    if n.kind == 0x01B {
                        b.u64();
                    }
                    let role = b.u32();
                    // Objects of a revision marked 2 are encrypted.
                    if b.u16() == Some(2) {
                        self.faults.encrypted.set(true);
                    }
                    let context = if n.kind == 0x01F { id(&mut b) } else { None };
                    revisions.insert(rid, (i, base));
                    contexts.extend(context);
                    if role == Some(1) && context.is_none_or(|c| c.is_nil()) {
                        active = Some(rid);
                    }
                }
                0x05C | 0x05D => {
                    let (rid, role) = (id(&mut b), b.u32());
                    let context = if n.kind == 0x05D { id(&mut b) } else { None };
                    contexts.extend(context);
                    if role == Some(1) && context.is_none_or(|c| c.is_nil()) {
                        active = rid;
                    }
                }
                _ => {}
            }
        }
        let mut chain = Vec::new();
        let mut at = active?;
        while !at.is_nil() {
            // Removing it keeps a circle of revisions from turning for ever.
            let Some((start, base)) = revisions.remove(&at) else {
                self.faults.damage();
                break;
            };
            chain.push(start);
            at = base;
        }
        contexts.retain(|c| !c.is_nil() && c.guid != HISTORY);
        let mut space = Space {
            versions: contexts.len() as u32,
            ..Space::default()
        };
        let mut table = Rc::default();
        for start in chain.into_iter().rev() {
            table = self.revision(nodes.get(start + 1..)?, &table, &mut space);
        }
        Some(space)
    }

    /// Lays a revision over the ones before it. `base` is the id table of the revision it
    /// changes; its own is returned.
    fn revision(
        &self,
        nodes: &[Node<'a>],
        base: &Rc<HashMap<u32, Guid>>,
        space: &mut Space<'a>,
    ) -> Rc<HashMap<u32, Guid>> {
        let mut table = Rc::default();
        for n in nodes {
            match n.kind {
                0x01C | 0x01B | 0x01E | 0x01F => break,
                // Tables of contents put objects right into the revision, sections into groups.
                0x0B0 => {
                    let Some(chunk) = n.chunk else { continue };
                    let mut own = Rc::default();
                    for n in &self.list(chunk) {
                        self.node(n, base, &mut own, space);
                    }
                }
                _ => self.node(n, base, &mut table, space),
            }
        }
        table
    }

    fn node(
        &self,
        n: &Node<'a>,
        base: &HashMap<u32, Guid>,
        table: &mut Rc<HashMap<u32, Guid>>,
        space: &mut Space<'a>,
    ) {
        let mut b = n.body;
        // The object's full name and its data.
        let object = |b: &mut Bytes, table: &Rc<HashMap<u32, Guid>>| {
            let short = b.u32()?;
            let guid = *table.get(&(short >> 8))?;
            let id = Id {
                guid,
                n: short & 0xFF,
            };
            Some((id, Names::Table(table.clone())))
        };
        // A table that objects refer to is copied when it changes.
        if matches!(n.kind, 0x024..=0x026) {
            let shared = Rc::strong_count(table) > 1;
            let copied = if shared { table.len() } else { 0 };
            let looked = if n.kind == 0x026 { base.len() } else { 0 };
            if self.spend(copied.saturating_add(looked)).is_none() {
                return;
            }
        }
        let done = match n.kind {
            0x021 | 0x022 => {
                *table = Rc::default();
                Some(())
            }
            0x024 => b.u32().zip(b.guid()).map(|(i, g)| {
                Rc::make_mut(table).insert(i, g);
            }),
            // Entries taken over from the table of the revision before.
            0x025 => b.u32().zip(b.u32()).and_then(|(from, to)| {
                Rc::make_mut(table).insert(to, *base.get(&from)?);
                Some(())
            }),
            0x026 => (|| {
                let (from, count, to) = (b.u32()?, b.u32()?, b.u32()?);
                let own = Rc::make_mut(table);
                for (i, g) in base {
                    if let Some(d) = i.checked_sub(from).filter(|d| *d < count) {
                        own.insert(to.checked_add(d)?, *g);
                    }
                }
                Some(())
            })(),
            0x059 | 0x05A => (|| {
                let root = if n.kind == 0x059 {
                    object(&mut b, table)?.0
                } else {
                    id(&mut b)?
                };
                space.roots.insert(b.u32()?, root);
                Some(())
            })(),
            0x07C => {
                self.faults.encrypted.set(true);
                Some(())
            }
            // Objects of a table of contents: always the same kind.
            0x02D | 0x02E | 0x0A4 | 0x0A5 | 0x0C4 | 0x0C5 | 0x041 | 0x042 => (|| {
                let (id, names) = object(&mut b, table)?;
                let kind = match n.kind {
                    0x02D | 0x02E => 0x0002_0001,
                    // A change to an object keeps its kind.
                    0x041 | 0x042 => space.objects.get(&id)?.kind,
                    _ => b.u32()?,
                };
                let data = self.piece(n.chunk?)?;
                let new = Object {
                    kind,
                    data,
                    names,
                    file: None,
                };
                space.objects.insert(id, new);
                Some(())
            })(),
            0x072 | 0x073 => (|| {
                let (id, names) = object(&mut b, table)?;
                let kind = b.u32()?;
                if n.kind == 0x072 {
                    b.u8()?;
                } else {
                    b.u32()?;
                }
                let place = text(&mut b)?;
                let new = Object {
                    kind,
                    data: &[],
                    names,
                    file: Some(self.file(&place)),
                };
                space.objects.insert(id, new);
                Some(())
            })(),
            _ => Some(()),
        };
        if done.is_none() {
            self.faults.damage();
        }
    }

    fn file(&self, place: &str) -> File<'a> {
        if place.starts_with("<file>") {
            return File::Outside;
        }
        let here = || {
            let guid = guid_from_text(place.strip_prefix("<ifndf>")?)?;
            let mut b = Bytes(self.piece(*self.files.get(&guid)?)?);
            // GUID, length, twelve unused bytes.
            b.take(16)?;
            let len = usize::try_from(b.u64()?).ok()?;
            b.take(12)?;
            if len > b.0.len() {
                self.faults.truncated.set(true);
            }
            Some(File::Here(b.0.get(..len).unwrap_or(b.0)))
        };
        here().unwrap_or(File::Lost)
    }
}

/// The place and length a node starts with. `Some(None)` for the nil reference.
#[allow(clippy::option_option)] // broken / points nowhere / points there
fn reference(b: &mut Bytes, at: u32, len: u32) -> Option<Option<Chunk>> {
    let (at, nil) = match at {
        0 => (b.u64()?, u64::MAX),
        1 => (b.u32()?.into(), u32::MAX.into()),
        2 => (u64::from(b.u16()?) * 8, u64::from(u16::MAX) * 8),
        _ => (u64::from(b.u32()?) * 8, u64::from(u32::MAX) * 8),
    };
    let len = match len {
        0 => b.u32()?.into(),
        1 => b.u64()?,
        2 => u64::from(b.u8()?) * 8,
        _ => u64::from(b.u16()?) * 8,
    };
    Some((at != nil).then_some(Chunk { at, len }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_log_whose_parts_overlap_is_not_read_without_end() {
        const PARTS: usize = 20_000;
        let links = 400_000;
        let end = links + 12 * PARTS;
        let mut d = vec![0; end];
        // Each part starts a byte later than the one before, and ends with the place of the next.
        let link = |i: usize| {
            let (at, len) = (1024 + i, links + 12 * (i + 1) - 1024 - i);
            [&(at as u64).to_le_bytes()[..], &(len as u32).to_le_bytes()].concat()
        };
        d[96..100].fill(0xFF);
        d[160..172].copy_from_slice(&link(0));
        for i in 0..PARTS - 1 {
            d[links + 12 * i..][..12].copy_from_slice(&link(i + 1));
        }
        assert_eq!(Desktop::open(&d).faults.damaged.get(), 1);
    }
}
