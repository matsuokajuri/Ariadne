//! The form OneDrive and SharePoint hand sections out in: the revision store taken apart into
//! the "data elements" of the file synchronisation protocol. [MS-FSSHTTPB] 2.2.1 for the
//! elements, [MS-ONESTORE] 2.7 and 2.8 for what OneNote puts into them.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};

use crate::bytes::{Bytes, Guid};
use crate::store::{Faults, File, HISTORY, Id, Names, Object, Place, Space};

/// The kinds of stream objects used here.
mod kind {
    pub const ELEMENT: u32 = 0x01;
    pub const BLOB: u32 = 0x02;
    pub const EXCLUDED: u32 = 0x03;
    pub const BLOB_DECLARATION: u32 = 0x05;
    pub const MANIFEST_ROOT: u32 = 0x07;
    pub const REVISION_ROOT: u32 = 0x0A;
    pub const CELL_MANIFEST: u32 = 0x0B;
    pub const STORAGE_MANIFEST: u32 = 0x0C;
    pub const INDEX_REVISION: u32 = 0x0D;
    pub const INDEX_CELL: u32 = 0x0E;
    pub const INDEX_MANIFEST: u32 = 0x11;
    pub const PACKAGE: u32 = 0x15;
    pub const DATA: u32 = 0x16;
    pub const DECLARATION: u32 = 0x18;
    pub const REVISION_GROUP: u32 = 0x19;
    pub const REVISION: u32 = 0x1A;
    pub const BLOB_REFERENCE: u32 = 0x1C;
    pub const DECLARATIONS: u32 = 0x1D;
    pub const GROUP_DATA: u32 = 0x1E;
    pub const METADATA: u32 = 0x78;
    pub const METADATA_BLOCK: u32 = 0x79;
    pub const PACKAGING: u32 = 0x7A;
}

/// The manifest root that names the cell of the section itself.
pub const SECTION: Guid = [
    0xB9, 0xFA, 0xDE, 0x84, 0xA3, 0xAA, 0x0D, 0x4A, 0xA3, 0xA8, 0x52, 0x0C, 0x77, 0xAC, 0x70, 0x73,
];

enum Body<'a> {
    Data(&'a [u8]),
    Blob(Id),
    Nothing,
}

/// One part of an object: its kind, its properties or its file.
struct Part<'a> {
    object: Id,
    partition: u64,
    /// The objects and cells its properties refer to, still packed.
    objects: Bytes<'a>,
    cells: Bytes<'a>,
    body: Body<'a>,
}

#[derive(Default)]
struct Revision {
    base: Id,
    /// Role → object.
    roots: Vec<(u32, Id)>,
    groups: Vec<Id>,
}

#[derive(Default)]
pub struct Package<'a> {
    cells: HashMap<Place, Id>,
    /// Revision → the element that describes it.
    revision_elements: HashMap<Id, Id>,
    manifest_roots: HashMap<Id, Place>,
    cell_manifests: HashMap<Id, Id>,
    revisions: HashMap<Id, Revision>,
    groups: HashMap<Id, Vec<Part<'a>>>,
    blobs: HashMap<Id, &'a [u8]>,
    /// Space → how many older versions it has.
    versions: HashMap<Id, u32>,
    pub faults: Faults,
    /// Object parts, and what they and the revisions refer to, that may still be looked at:
    /// spaces share revisions and groups, but only a file made to waste time shares them all.
    budget: Cell<usize>,
}

struct Head {
    kind: u32,
    len: u64,
}

fn small(b: &mut Bytes) -> Option<u64> {
    let first = *b.0.first()?;
    let n = first.trailing_zeros() as usize + 1;
    match first {
        0 => {
            b.take(1)?;
            Some(0)
        }
        0x80 => {
            b.take(1)?;
            b.u64()
        }
        _ => {
            let raw = b.take(n)?;
            let v = raw.iter().rev().fold(0, |v, &x| (v << 8) | u64::from(x));
            Some(v >> n)
        }
    }
}

fn id(b: &mut Bytes) -> Option<Id> {
    let first = u32::from(b.u8()?);
    let n = match first.trailing_zeros() {
        _ if first == 0 => return Some(Id::default()),
        2 => first >> 3,
        5 => u32::from(b.u8()?) << 2 | first >> 6,
        6 => u32::from(b.u16()?) << 1 | first >> 7,
        7 => b.u32()?,
        _ => return None,
    };
    Some(Id { guid: b.guid()?, n })
}

fn place(b: &mut Bytes) -> Option<Place> {
    Some((id(b)?, id(b)?))
}

fn serial(b: &mut Bytes) -> Option<()> {
    if b.u8()? != 0 {
        b.take(24)?;
    }
    Some(())
}

/// Steps over a counted list and returns it without the count.
fn many<'a, T>(b: &mut Bytes<'a>, one: fn(&mut Bytes) -> Option<T>) -> Option<Bytes<'a>> {
    let count = small(b)?;
    let list = *b;
    // Every entry takes at least a byte, so the data ends a wrong count.
    for _ in 0..count {
        one(b)?;
    }
    Some(Bytes(list.0.get(..list.0.len() - b.0.len())?))
}

/// The entries of such a list, `most` of them.
fn entries<T>(
    mut list: Bytes,
    one: fn(&mut Bytes) -> Option<T>,
    most: usize,
) -> impl Iterator<Item = T> {
    std::iter::from_fn(move || one(&mut list)).take(most)
}

fn head(b: &mut Bytes) -> Option<Head> {
    match b.0.first()? & 3 {
        0 => {
            let h = u32::from(b.u16()?);
            Some(Head {
                kind: h >> 3 & 0x3F,
                len: u64::from(h >> 9),
            })
        }
        2 => {
            let h = b.u32()?;
            let len = h >> 17;
            Some(Head {
                kind: h >> 3 & 0x3FFF,
                len: if len == 0x7FFF { small(b)? } else { len.into() },
            })
        }
        _ => None,
    }
}

fn expect(b: &mut Bytes, kind: u32) -> Option<()> {
    (head(b)?.kind == kind).then_some(())
}

/// Whether the object `kind` ends here; steps over its end if so. Kinds from 0x40 on have an
/// end of two bytes.
fn end(b: &mut Bytes, kind: u32) -> bool {
    let mut rest = *b;
    let here = if kind < 0x40 {
        rest.u8().map(u32::from) == Some(kind << 2 | 1)
    } else {
        rest.u16().map(u32::from) == Some(kind << 2 | 3)
    };
    if here {
        *b = rest;
    }
    here
}

impl<'a> Package<'a> {
    /// `data` starts with the four GUIDs of the package's own header.
    pub fn open(data: &'a [u8]) -> Self {
        let mut me = Self {
            budget: Cell::new(data.len().saturating_mul(4).max(1 << 16)),
            ..Self::default()
        };
        let mut b = Bytes(data.get(68..).unwrap_or_default());
        let start = (|| {
            expect(&mut b, kind::PACKAGING)?;
            // The storage index's name and the schema.
            id(&mut b)?;
            b.guid()?;
            expect(&mut b, kind::PACKAGE)?;
            b.u8()
        })();
        if start.is_none() {
            me.faults.truncated.set(b.0.len() < 64);
            me.faults.damage();
        }
        // Bytes that may still be read once more, after something in them was wrong.
        let mut again = data.len().max(1 << 20);
        while !end(&mut b, kind::PACKAGE) {
            if b.0.is_empty() {
                me.faults.truncated.set(true);
                break;
            }
            let from = b;
            if me.element(&mut b).is_none() {
                me.faults.damage();
                let Some(left) = again.checked_sub(from.0.len() - b.0.len()) else {
                    me.faults.truncated.set(true);
                    break;
                };
                again = left;
                // Go on with the next thing that can only be the start of an element.
                let next = (1..from.0.len())
                    .filter(|&i| from.0.get(i) == Some(&0x0C))
                    .find(|&i| from.0.get(i..).is_some_and(starts_element));
                match next.and_then(|i| from.0.get(i..)) {
                    Some(rest) => b = Bytes(rest),
                    None => {
                        me.faults.truncated.set(true);
                        break;
                    }
                }
            }
        }
        let own = me.root().map(|r| r.0);
        for (context, space) in me.cells.keys() {
            if Some(*context) != own && context.guid != HISTORY {
                *me.versions.entry(*space).or_default() += 1;
            }
        }
        me
    }

    fn element(&mut self, b: &mut Bytes<'a>) -> Option<()> {
        expect(b, kind::ELEMENT)?;
        let name = id(b)?;
        serial(b)?;
        match small(b)? {
            1 => self.index(b)?,
            2 => {
                expect(b, kind::STORAGE_MANIFEST)?;
                b.guid()?;
                while !end(b, kind::ELEMENT) {
                    expect(b, kind::MANIFEST_ROOT)?;
                    let root = id(b)?;
                    self.manifest_roots.insert(root, place(b)?);
                }
            }
            3 => {
                expect(b, kind::CELL_MANIFEST)?;
                self.cell_manifests.insert(name, id(b)?);
                end(b, kind::ELEMENT).then_some(())?;
            }
            4 => {
                expect(b, kind::REVISION)?;
                let rid = id(b)?;
                let mut r = Revision {
                    base: id(b)?,
                    ..Revision::default()
                };
                while !end(b, kind::ELEMENT) {
                    match head(b)?.kind {
                        kind::REVISION_ROOT => {
                            let role = id(b)?;
                            r.roots.push((role.n, id(b)?));
                        }
                        kind::REVISION_GROUP => r.groups.push(id(b)?),
                        _ => return None,
                    }
                }
                self.revision_elements.entry(rid).or_insert(name);
                self.revisions.insert(name, r);
            }
            5 => {
                let mut parts = Vec::new();
                let whole = group(b, &mut parts);
                self.groups.insert(name, parts);
                whole?;
            }
            0xA => {
                expect(b, kind::BLOB)?;
                let len = usize::try_from(small(b)?).ok()?;
                let bytes = b.take(len).unwrap_or_else(|| {
                    self.faults.truncated.set(true);
                    std::mem::take(&mut b.0)
                });
                self.blobs.insert(name, bytes);
                end(b, kind::ELEMENT);
            }
            // Fragments of elements: only sent between computers.
            _ => return None,
        }
        Some(())
    }

    fn index(&mut self, b: &mut Bytes) -> Option<()> {
        while !end(b, kind::ELEMENT) {
            match head(b)?.kind {
                kind::INDEX_MANIFEST => {
                    id(b)?;
                }
                kind::INDEX_CELL => {
                    let cell = place(b)?;
                    self.cells.insert(cell, id(b)?);
                }
                kind::INDEX_REVISION => {
                    let revision = id(b)?;
                    self.revision_elements.insert(revision, id(b)?);
                }
                _ => return None,
            }
            serial(b)?;
        }
        Some(())
    }

    pub fn root(&self) -> Option<Place> {
        let root = Id {
            guid: SECTION,
            n: 2,
        };
        self.manifest_roots.get(&root).copied()
    }

    /// Every cell; when the index is lost, every revision nothing builds on.
    pub fn places(&self) -> Vec<Place> {
        let mut all: Vec<Place> = self.cells.keys().copied().collect();
        if all.is_empty() {
            let bases: HashSet<Id> = self.revisions.values().map(|r| r.base).collect();
            let tops = self.revision_elements.keys().filter(|r| !bases.contains(r));
            all.extend(tops.map(|r| (Id::default(), *r)));
        }
        all.sort_by_key(|(c, s)| (c.guid, c.n, s.guid, s.n));
        all
    }

    fn revision(&self, name: Id) -> Option<&Revision> {
        let element = self.revision_elements.get(&name).unwrap_or(&name);
        self.revisions.get(element)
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

    pub fn space(&self, at: Place) -> Option<Space<'a>> {
        let mut revision = match self.cells.get(&at) {
            Some(manifest) => {
                let name = self.cell_manifests.get(manifest).unwrap_or(manifest);
                if name.is_nil() {
                    return None;
                }
                *name
            }
            None => at.1,
        };
        let mut space = Space {
            versions: self.versions.get(&at.1).copied().unwrap_or(0),
            ..Space::default()
        };
        let mut seen = HashSet::new();
        let mut groups = HashSet::new();
        // From the newest back: what a later revision says is not overwritten.
        while !revision.is_nil() && seen.insert(revision) {
            let Some(r) = self.revision(revision) else {
                self.faults.damage();
                break;
            };
            if self.spend(1 + r.roots.len() + r.groups.len()).is_none() {
                break;
            }
            for (role, object) in &r.roots {
                // Role 3 is the key of an encrypted section.
                if *role == 3 {
                    self.faults.encrypted.set(true);
                }
                space.roots.entry(*role).or_insert(*object);
            }
            for group in r.groups.iter().filter(|g| groups.insert(**g)) {
                match self.groups.get(group) {
                    Some(parts) => self.objects(parts, at.1, &mut space),
                    None => self.faults.damage(),
                }
            }
            revision = r.base;
        }
        (!space.objects.is_empty()).then_some(space)
    }

    fn objects(&self, parts: &[Part<'a>], own: Id, space: &mut Space<'a>) {
        if self.spend(parts.len()).is_none() {
            return;
        }
        let mut files: HashMap<Id, File<'a>> = HashMap::new();
        let mut kinds: HashMap<Id, u32> = HashMap::new();
        for p in parts {
            match (p.partition, &p.body) {
                (4, Body::Data(d)) => {
                    kinds.extend(Bytes(d).u32().map(|k| (p.object, k)));
                }
                (2, Body::Data(d)) => {
                    files.insert(p.object, File::Here(d));
                }
                (2, Body::Blob(b)) => {
                    let file = self.blobs.get(b).map_or(File::Lost, |b| File::Here(b));
                    files.insert(p.object, file);
                }
                (2, Body::Nothing) => {
                    files.insert(p.object, File::Lost);
                }
                _ => {}
            }
        }
        for p in parts.iter().filter(|p| p.partition == 1) {
            if space.objects.contains_key(&p.object) {
                continue;
            }
            let (Some(&kind), Body::Data(data)) = (kinds.get(&p.object), &p.body) else {
                self.faults.damage();
                continue;
            };
            // Every use of an entry takes four bytes in the data.
            let most = data.len() / 4;
            let names = p.objects.0.len().min(most) + p.cells.0.len().min(most);
            if self.spend(names).is_none() {
                return;
            }
            // Cells in the space itself are contexts, the others are spaces.
            let spaces = entries(p.cells, place, most).filter(|c| c.1 != own);
            let new = Object {
                kind,
                data,
                names: Names::Lists {
                    objects: entries(p.objects, id, most).collect(),
                    spaces: spaces.collect(),
                },
                file: files.get(&p.object).copied(),
            };
            space.objects.insert(p.object, new);
        }
    }
}

/// Reads an object group: first what is in it, then the data in the same order.
fn group<'a>(b: &mut Bytes<'a>, parts: &mut Vec<Part<'a>>) -> Option<()> {
    expect(b, kind::DECLARATIONS)?;
    let mut declared = Vec::new();
    while !end(b, kind::DECLARATIONS) {
        let what = head(b)?.kind;
        let object = id(b)?;
        match what {
            kind::BLOB_DECLARATION => {
                id(b)?;
                declared.push((object, small(b)?));
            }
            kind::DECLARATION => {
                declared.push((object, small(b)?));
                small(b)?;
            }
            _ => return None,
        }
        // Reference counts.
        small(b)?;
        small(b)?;
    }
    let mut next = head(b)?.kind;
    if next == kind::METADATA_BLOCK {
        while !end(b, kind::METADATA_BLOCK) {
            expect(b, kind::METADATA)?;
            small(b)?;
        }
        next = head(b)?.kind;
    }
    if next != kind::GROUP_DATA {
        return None;
    }
    let mut declared = declared.into_iter();
    while !end(b, kind::GROUP_DATA) {
        let what = head(b)?.kind;
        let (objects, cells) = (many(b, id)?, many(b, place)?);
        let body = match what {
            kind::DATA => {
                let len = small(b)?;
                Body::Data(b.take(usize::try_from(len).ok()?)?)
            }
            kind::BLOB_REFERENCE => Body::Blob(id(b)?),
            kind::EXCLUDED => {
                small(b)?;
                Body::Nothing
            }
            _ => return None,
        };
        let (object, partition) = declared.next()?;
        parts.push(Part {
            object,
            partition,
            objects,
            cells,
            body,
        });
    }
    end(b, kind::ELEMENT).then_some(())
}

/// Whether a data element starts here: its header says how long the fields after it are.
fn starts_element(data: &[u8]) -> bool {
    let mut b = Bytes(data);
    let mut check = || {
        let h = head(&mut b)?;
        let from = b.0.len();
        id(&mut b)?;
        serial(&mut b)?;
        let what = small(&mut b)?;
        let used = (from - b.0.len()) as u64;
        Some(h.kind == kind::ELEMENT && h.len == used && matches!(what, 1..=5 | 0xA))
    };
    check().unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elements_inside_each_other_are_not_read_without_end() {
        // Revisions that never end. Each has the next one in the name of one of its groups.
        let one = [
            0xC8, 0, 4, 0x0C, 6, 0, 0, 9, 0xD0, 0, 0, 0, 0xC8, 0, 0, 0xC8, 0, 4, 0,
        ];
        let data = [vec![0; 68], one.repeat(50_000)].concat();
        let p = Package::open(&data);
        assert!(p.faults.truncated.get());
        // Read twice at most.
        assert_eq!((p.revisions.len(), p.faults.damaged.get()), (0, 4));
    }

    #[test]
    fn a_group_that_many_spaces_share_is_not_read_without_end() {
        const NAMES: usize = 1 << 16;
        let name = |n| Id { guid: [1; 16], n };
        let (ids, data) = ([0; NAMES], [0; 4 * NAMES]);
        let mut p = Package {
            budget: Cell::new(10 * NAMES),
            ..Package::default()
        };
        p.groups.insert(
            name(0),
            vec![
                Part {
                    object: name(0),
                    partition: 4,
                    objects: Bytes(&[]),
                    cells: Bytes(&[]),
                    body: Body::Data(&[0; 4]),
                },
                Part {
                    object: name(0),
                    partition: 1,
                    objects: Bytes(&ids),
                    cells: Bytes(&[]),
                    body: Body::Data(&data),
                },
            ],
        );
        for n in 1..=1000 {
            let groups = vec![name(0)];
            let revision = Revision {
                groups,
                ..Revision::default()
            };
            p.revisions.insert(name(n), revision);
        }
        let spaces = (1..=1000).filter(|n| p.space((Id::default(), name(*n))).is_some());
        assert_eq!((spaces.count(), p.faults.damaged.get()), (9, 991));
    }
}
