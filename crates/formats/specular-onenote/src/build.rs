//! Writes small section files for the tests, in both containers.

use crate::bytes::Guid;
use crate::{ONE, ONETOC2, PACKAGE_STORE, REVISION_STORE};

pub enum V {
    Flag(bool),
    U8(u8),
    U16(u16),
    U32(u32),
    U64(u64),
    Real(f32),
    Raw(Vec<u8>),
    /// Objects of the same space, by index.
    Objects(Vec<usize>),
    /// Other spaces, by index.
    Spaces(Vec<usize>),
    Sets(Vec<Set>),
}

pub type Set = Vec<(u32, V)>;

pub fn text(s: &str) -> V {
    V::Raw(
        s.encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect(),
    )
}

pub fn numbers(n: &[u32]) -> V {
    V::Raw(n.iter().flat_map(|n| n.to_le_bytes()).collect())
}

pub struct Thing {
    pub kind: u32,
    pub set: Set,
    pub file: Option<Vec<u8>>,
}

/// An object space; the first one is the section's. Roles and the objects that have them.
#[derive(Default)]
pub struct Room {
    pub roots: Vec<(u32, usize)>,
    pub things: Vec<Thing>,
}

impl Room {
    pub fn add(&mut self, kind: u32, set: Set) -> usize {
        self.things.push(Thing {
            kind,
            set,
            file: None,
        });
        self.things.len() - 1
    }

    pub fn file(&mut self, kind: u32, data: &[u8]) -> usize {
        self.things.push(Thing {
            kind,
            set: Vec::new(),
            file: Some(data.to_vec()),
        });
        self.things.len() - 1
    }
}

/// The properties, and the objects and spaces they refer to in order.
fn encode(set: &Set, out: &mut Vec<u8>, objects: &mut Vec<usize>, spaces: &mut Vec<usize>) {
    out.extend((set.len() as u16).to_le_bytes());
    for (id, v) in set {
        let code = match v {
            V::Flag(on) => 2 | u32::from(*on) << 5,
            V::U8(_) => 3,
            V::U16(_) => 4,
            V::U32(_) | V::Real(_) => 5,
            V::U64(_) => 6,
            V::Raw(_) => 7,
            V::Objects(_) => 9,
            V::Spaces(_) => 11,
            V::Sets(_) => 16,
        };
        out.extend((id | code << 26).to_le_bytes());
    }
    let count = |n: usize| (n as u32).to_le_bytes();
    for (_, v) in set {
        match v {
            V::Flag(_) => {}
            V::U8(n) => out.push(*n),
            V::U16(n) => out.extend(n.to_le_bytes()),
            V::U32(n) => out.extend(n.to_le_bytes()),
            V::U64(n) => out.extend(n.to_le_bytes()),
            V::Real(n) => out.extend(n.to_le_bytes()),
            V::Raw(b) => {
                out.extend(count(b.len()));
                out.extend(b);
            }
            V::Objects(o) => {
                out.extend(count(o.len()));
                objects.extend(o);
            }
            V::Spaces(s) => {
                out.extend(count(s.len()));
                spaces.extend(s);
            }
            V::Sets(sets) => {
                out.extend(count(sets.len()));
                out.extend(count(0));
                for s in sets {
                    encode(s, out, objects, spaces);
                }
            }
        }
    }
}

/// An object as it lies in the file: the short ids, then the properties.
fn blob(set: &Set) -> (Vec<u8>, Vec<usize>, Vec<usize>) {
    let (mut body, mut objects, mut spaces) = (Vec::new(), Vec::new(), Vec::new());
    encode(set, &mut body, &mut objects, &mut spaces);
    let mut out = Vec::new();
    let none = if spaces.is_empty() { 1u32 << 31 } else { 0 };
    out.extend((objects.len() as u32 | none).to_le_bytes());
    out.extend(objects.iter().flat_map(|o| ((o + 1) as u32).to_le_bytes()));
    if !spaces.is_empty() {
        out.extend((spaces.len() as u32).to_le_bytes());
        // The table's second entry names the spaces.
        out.extend(
            spaces
                .iter()
                .flat_map(|s| ((1 << 8 | (s + 1)) as u32).to_le_bytes()),
        );
    }
    out.extend(body);
    (out, objects, spaces)
}

/// The GUID all objects of a space share, all spaces, and so on.
fn guid(what: u8, n: usize) -> Guid {
    let mut g = [what; 16];
    g[0] = n as u8;
    g
}

const OBJECTS: u8 = 0xA0;
const SPACES: u8 = 0xB0;
const REVISIONS: u8 = 0xC0;
const FILES: u8 = 0xD0;

fn header(kind: Guid, format: Guid) -> Vec<u8> {
    let mut out = vec![0; 1024];
    out[..16].copy_from_slice(&kind);
    out[48..64].copy_from_slice(&format);
    out
}

struct Desktop {
    out: Vec<u8>,
    /// Id and number of nodes, for the transaction log.
    lists: Vec<(u32, u32)>,
}

type Ref = (usize, usize);

impl Desktop {
    fn put(&mut self, data: &[u8]) -> Ref {
        self.out.resize(self.out.len().next_multiple_of(8), 0);
        let at = self.out.len();
        self.out.extend(data);
        (at, data.len())
    }

    fn list(&mut self, nodes: &[Vec<u8>]) -> Ref {
        let id = 16 + self.lists.len() as u32;
        self.lists.push((id, nodes.len() as u32));
        let mut f = 0xA456_7AB1_F5F7_F4C4u64.to_le_bytes().to_vec();
        f.extend(id.to_le_bytes());
        f.extend([0; 4]);
        f.extend(nodes.concat());
        f.extend([0xFF; 8]);
        f.extend([0; 4]);
        f.extend(0x8BC2_15C3_8233_BA4Bu64.to_le_bytes());
        self.put(&f)
    }
}

fn node(kind: u32, to: Option<Ref>, body: &[&[u8]]) -> Vec<u8> {
    let mut rest = Vec::new();
    if let Some((at, len)) = to {
        rest.extend((at as u32).to_le_bytes());
        rest.extend((len as u32).to_le_bytes());
    }
    rest.extend(body.concat());
    let size = rest.len() as u32 + 4;
    let base = if to.is_some() { 1 << 27 } else { 0 };
    let mut out = (kind | size << 10 | 1 << 23 | base).to_le_bytes().to_vec();
    out.extend(rest);
    out
}

fn long(g: Guid, n: u32) -> Vec<u8> {
    [&g[..], &n.to_le_bytes()].concat()
}

/// The form the desktop program writes.
pub fn desktop(rooms: &[Room]) -> Vec<u8> {
    let mut d = Desktop {
        out: header(ONE, REVISION_STORE),
        lists: Vec::new(),
    };
    let word = |n: usize| (n as u32).to_le_bytes();
    let mut root = vec![node(0x004, None, &[&long(guid(SPACES, 0), 1)])];
    let mut files = Vec::new();
    for (s, room) in rooms.iter().enumerate() {
        let mut group = vec![
            node(0x0B4, None, &[&long(guid(REVISIONS, s), 99)]),
            node(0x022, None, &[]),
            node(0x024, None, &[&word(0), &guid(OBJECTS, s)]),
            node(0x024, None, &[&word(1), &guid(SPACES, 0)]),
            node(0x028, None, &[]),
        ];
        for (i, t) in room.things.iter().enumerate() {
            let (oid, kind) = (word(i + 1), t.kind.to_le_bytes());
            if let Some(data) = &t.file {
                let name = guid(FILES, files.len());
                let mut b = name.to_vec();
                b.extend((data.len() as u64).to_le_bytes());
                b.extend([0; 12]);
                b.extend(data);
                files.push(node(0x094, Some(d.put(&b)), &[&name]));
                let hex: Vec<String> = [3, 2, 1, 0, 5, 4, 7, 6, 8, 9, 10, 11, 12, 13, 14, 15]
                    .iter()
                    .map(|&i| format!("{:02x}", name[i]))
                    .collect();
                let place = format!("<ifndf>{{{}}}", hex.concat());
                let V::Raw(mut place) = text(&place) else {
                    unreachable!()
                };
                place.truncate(place.len() - 2);
                let len = word(place.len() / 2);
                group.push(node(
                    0x072,
                    None,
                    &[&oid, &kind, &[1], &len, &place, &word(0)],
                ));
            } else {
                let at = d.put(&blob(&t.set).0);
                group.push(node(0x0A4, Some(at), &[&oid, &kind, &[1, 1]]));
            }
        }
        let group = d.list(&group);
        let mut revision = vec![
            node(
                0x014,
                None,
                &[&long(guid(SPACES, 0), s as u32 + 1), &word(0)],
            ),
            node(
                0x01E,
                None,
                &[&long(guid(REVISIONS, s), 1), &[0; 20], &word(1), &[0, 0]],
            ),
            node(0x0B0, Some(group), &[&long(guid(REVISIONS, s), 99)]),
        ];
        for (role, i) in &room.roots {
            let oid = long(guid(OBJECTS, s), *i as u32 + 1);
            revision.push(node(0x05A, None, &[&oid, &role.to_le_bytes()]));
        }
        revision.push(node(0x01C, None, &[]));
        let revision = d.list(&revision);
        let space = d.list(&[node(0x010, Some(revision), &[])]);
        root.push(node(
            0x008,
            Some(space),
            &[&long(guid(SPACES, 0), s as u32 + 1)],
        ));
    }
    if !files.is_empty() {
        let files = d.list(&files);
        root.push(node(0x090, Some(files), &[]));
    }
    let root = d.list(&root);
    let mut log: Vec<u8> = Vec::new();
    for (id, count) in d.lists.clone().into_iter().chain([(1, 0)]) {
        log.extend(id.to_le_bytes());
        log.extend(count.to_le_bytes());
    }
    log.extend([0; 12]);
    let log = d.put(&log);
    let mut out = d.out;
    out[96..100].copy_from_slice(&word(1));
    for (field, (at, len)) in [(160, log), (172, root)] {
        out[field..field + 8].copy_from_slice(&(at as u64).to_le_bytes());
        out[field + 8..field + 12].copy_from_slice(&word(len));
    }
    out
}

/// A number of the synchronisation protocol.
fn small(v: usize) -> Vec<u8> {
    let v = v as u64;
    match v {
        0 => vec![0],
        1..=0x7F => vec![(v << 1 | 1) as u8],
        0x80..=0x3FFF => ((v << 2 | 2) as u16).to_le_bytes().to_vec(),
        _ => [&[0x80], &v.to_le_bytes()[..]].concat(),
    }
}

fn name(g: Guid, n: u32) -> Vec<u8> {
    if n < 32 {
        [&[(n << 3 | 4) as u8], &g[..]].concat()
    } else {
        [&[0x80], &n.to_le_bytes()[..], &g[..]].concat()
    }
}

fn stream(kind: u32, compound: bool, body: &[&[u8]]) -> Vec<u8> {
    let body = body.concat();
    let base = u32::from(compound) << 2 | kind << 3;
    let mut out = if kind < 0x40 && body.len() < 0x80 {
        ((base | (body.len() as u32) << 9) as u16)
            .to_le_bytes()
            .to_vec()
    } else if body.len() < 0x7FFF {
        (2 | base | (body.len() as u32) << 17)
            .to_le_bytes()
            .to_vec()
    } else {
        let mut h = (2 | base | 0x7FFF << 17).to_le_bytes().to_vec();
        h.extend(small(body.len()));
        h
    };
    out.extend(body);
    out
}

fn element(what: usize, id: &[u8], inside: &[Vec<u8>]) -> Vec<u8> {
    let head = stream(0x01, true, &[id, &[0], &small(what)]);
    [head, inside.concat(), vec![0x05]].concat()
}

/// The packaged form.
pub fn package(rooms: &[Room]) -> Vec<u8> {
    const SECTION: Guid = crate::package::SECTION;
    let context = name(SECTION, 1);
    let cell = |s: usize| [context.clone(), name(guid(SPACES, 0), s as u32 + 1)].concat();
    let own = |s: usize, n: u32| name(guid(REVISIONS, s), n);
    let mut out = header(ONE, PACKAGE_STORE);
    out.truncate(64);
    out.extend([0; 4]);
    out.extend(stream(0x7A, true, &[&own(0, 90), &guid(1, 1)]));
    out.extend(stream(0x15, true, &[&[0]]));
    let mut index = Vec::new();
    let mut elements = Vec::new();
    for (s, room) in rooms.iter().enumerate() {
        index.push(stream(0x0E, false, &[&cell(s), &own(s, 1), &[0]]));
        index.push(stream(0x0D, false, &[&own(s, 2), &own(s, 3), &[0]]));
        elements.push(element(
            3,
            &own(s, 1),
            &[stream(0x0B, false, &[&own(s, 2)])],
        ));
        let mut revision = vec![stream(0x1A, false, &[&own(s, 2), &[0]])];
        for (role, i) in &room.roots {
            let object = name(guid(OBJECTS, s), *i as u32 + 1);
            revision.push(stream(0x0A, false, &[&name(SECTION, *role), &object]));
        }
        revision.push(stream(0x19, false, &[&own(s, 4)]));
        elements.push(element(4, &own(s, 3), &revision));
        let (mut declared, mut data) = (Vec::new(), Vec::new());
        for (i, t) in room.things.iter().enumerate() {
            let object = name(guid(OBJECTS, s), i as u32 + 1);
            let declare = |partition: usize| {
                stream(0x18, false, &[&object, &small(partition), &[0], &[0], &[0]])
            };
            declared.push(declare(4));
            let kind = t.kind.to_le_bytes();
            data.push(stream(0x16, false, &[&[0], &[0], &small(4), &kind]));
            let (body, objects, spaces) = blob(&t.set);
            declared.push(declare(1));
            let objects: Vec<Vec<u8>> = objects
                .iter()
                .map(|o| name(guid(OBJECTS, s), *o as u32 + 1))
                .collect();
            let spaces: Vec<Vec<u8>> = spaces.iter().map(|s| cell(*s)).collect();
            data.push(stream(
                0x16,
                false,
                &[
                    &small(objects.len()),
                    &objects.concat(),
                    &small(spaces.len()),
                    &spaces.concat(),
                    &small(body.len()),
                    &body,
                ],
            ));
            if let Some(file) = &t.file {
                let blob = own(s, 100 + i as u32);
                elements.push(element(
                    0xA,
                    &blob,
                    &[stream(0x02, false, &[&small(file.len()), file])],
                ));
                declared.push(stream(
                    0x05,
                    false,
                    &[&object, &blob, &small(2), &[0], &[0]],
                ));
                data.push(stream(0x1C, false, &[&[0], &[0], &blob]));
            }
        }
        // Tells how often each object changes; of no use here but in the way.
        let often = [
            stream(0x79, true, &[]),
            stream(0x78, false, &[&small(1)]),
            (0x79u16 << 2 | 3).to_le_bytes().to_vec(),
        ];
        let group = [
            stream(0x1D, true, &[]),
            declared.concat(),
            vec![0x1D << 2 | 1],
            often.concat(),
            stream(0x1E, true, &[]),
            data.concat(),
            vec![0x1E << 2 | 1],
        ];
        elements.push(element(5, &own(s, 4), &group));
    }
    index.push(stream(0x11, false, &[&own(0, 91), &[0]]));
    let manifest = [
        stream(0x0C, false, &[&guid(1, 2)]),
        stream(0x07, false, &[&name(SECTION, 2), &cell(0)]),
    ];
    out.extend(element(1, &own(0, 90), &index));
    out.extend(element(2, &own(0, 91), &manifest));
    out.extend(elements.concat());
    out.push(0x15 << 2 | 1);
    out.extend((0x7Au16 << 2 | 3).to_le_bytes());
    out
}

/// The same bytes as a table of contents.
pub fn toc(mut section: Vec<u8>) -> Vec<u8> {
    section[..16].copy_from_slice(&ONETOC2);
    section
}
