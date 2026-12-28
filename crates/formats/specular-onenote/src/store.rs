//! What both containers hold: object spaces (the section, and one for every page) full of
//! objects, each a type number and a set of properties that may refer to other objects.
//! [MS-ONESTORE] 2.1 and 2.6.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::bytes::{Bytes, Guid, utf16};
use crate::desktop::Desktop;
use crate::package::Package;

/// An extended GUID: the name of an object, revision or space.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default, Debug)]
pub struct Id {
    pub guid: Guid,
    pub n: u32,
}

impl Id {
    pub fn is_nil(&self) -> bool {
        *self == Id::default()
    }
}

/// An object space in a context: (context, space). The context is nil except for old versions
/// of a page, and the packaged form's own context.
pub type Place = (Id, Id);

/// What went wrong on the way; shared by the containers, which read lazily.
#[derive(Default)]
pub struct Faults {
    /// Something lies past the end of the file.
    pub truncated: Cell<bool>,
    /// Something doesn't make sense and was left out.
    pub damaged: Cell<u32>,
    /// Objects are encrypted: the section has a password.
    pub encrypted: Cell<bool>,
}

impl Faults {
    pub fn damage(&self) {
        self.damaged.set(self.damaged.get().saturating_add(1));
    }
}

/// The bytes of an attached file or picture.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum File<'a> {
    Here(&'a [u8]),
    /// In a folder next to the section file.
    Outside,
    /// Marked as lost by OneNote, or not where the file says.
    Lost,
}

/// How the short ids of an object's properties are told apart.
#[derive(Clone)]
pub enum Names {
    /// Short id → GUID (desktop files).
    Table(Rc<HashMap<u32, Guid>>),
    /// The ids in the order the properties use them (packages).
    Lists {
        objects: Rc<[Id]>,
        spaces: Rc<[Place]>,
    },
}

#[derive(Clone)]
pub struct Object<'a> {
    pub kind: u32,
    pub data: &'a [u8],
    pub names: Names,
    pub file: Option<File<'a>>,
}

#[derive(Default)]
pub struct Space<'a> {
    /// The objects the space starts from, by role: 1 the content, 2 the metadata.
    pub roots: HashMap<u32, Id>,
    pub objects: HashMap<Id, Object<'a>>,
    /// Older versions of the page kept next to it.
    pub versions: u32,
}

/// The context that only says which older versions there are.
pub const HISTORY: Guid = [
    0x7F, 0x49, 0x11, 0x71, 0x6B, 0x1B, 0x09, 0x42, 0x94, 0x91, 0xC9, 0x8B, 0x04, 0xCF, 0x4C, 0x5A,
];

impl<'a> Space<'a> {
    pub fn root(&self, role: u32) -> Option<&Object<'a>> {
        self.objects.get(self.roots.get(&role)?)
    }
}

pub enum Store<'a> {
    Desktop(Box<Desktop<'a>>),
    Package(Box<Package<'a>>),
}

impl<'a> Store<'a> {
    /// The space of the section or table of contents.
    pub fn root(&self) -> Option<Place> {
        match self {
            Store::Desktop(d) => d.root(),
            Store::Package(p) => p.root(),
        }
    }

    pub fn space(&self, place: Place) -> Option<Space<'a>> {
        match self {
            Store::Desktop(d) => d.space(place.1),
            Store::Package(p) => p.space(place),
        }
    }

    /// Every space, for files whose section list is lost.
    pub fn places(&self) -> Vec<Place> {
        match self {
            Store::Desktop(d) => d.places(),
            Store::Package(p) => p.places(),
        }
    }

    pub fn faults(&self) -> &Faults {
        match self {
            Store::Desktop(d) => &d.faults,
            Store::Package(p) => &p.faults,
        }
    }
}

#[derive(Clone, Debug)]
pub enum Value<'a> {
    Nothing,
    Bool(bool),
    Number(u64),
    Bytes(&'a [u8]),
    Objects(Vec<Option<Id>>),
    Spaces(Vec<Option<Place>>),
    /// References to old versions; `Space::versions` counts those there are.
    Contexts,
    Sets(Vec<Props<'a>>),
}

/// A property set. Properties are found by the lower 26 bits of their id.
#[derive(Clone, Debug, Default)]
pub struct Props<'a>(pub Vec<(u32, Value<'a>)>);

/// Real files nest two deep.
const DEEPEST: u32 = 16;

/// The short ids of one object, handed out in the order the properties ask for them.
struct Ids<'a, 'n> {
    objects: Bytes<'a>,
    spaces: Bytes<'a>,
    names: &'n Names,
    /// How many were handed out.
    used: (usize, usize),
}

fn stream<'a>(b: &mut Bytes<'a>) -> Option<(Bytes<'a>, u32)> {
    let head = b.u32()?;
    let ids = b.take((head & 0xFF_FFFF) as usize * 4)?;
    Some((Bytes(ids), head >> 30))
}

fn long(table: &HashMap<u32, Guid>, short: u32) -> Option<Id> {
    let guid = *table.get(&(short >> 8))?;
    Some(Id {
        guid,
        n: short & 0xFF,
    })
}

impl Ids<'_, '_> {
    fn objects(&mut self, count: u32) -> Vec<Option<Id>> {
        let mut found = Vec::new();
        for _ in 0..count {
            let Some(short) = self.objects.u32() else {
                break;
            };
            found.push(match self.names {
                Names::Table(t) => long(t, short),
                Names::Lists { objects, .. } => objects.get(self.used.0).copied(),
            });
            self.used.0 += 1;
        }
        found
    }

    fn spaces(&mut self, count: u32) -> Vec<Option<Place>> {
        let mut found = Vec::new();
        for _ in 0..count {
            let Some(short) = self.spaces.u32() else {
                break;
            };
            found.push(match self.names {
                Names::Table(t) => long(t, short).map(|id| (Id::default(), id)),
                Names::Lists { spaces, .. } => spaces.get(self.used.1).copied(),
            });
            self.used.1 += 1;
        }
        found
    }
}

impl<'a> Object<'a> {
    /// The properties; those before a damaged one when the set breaks off.
    pub fn props(&self) -> Props<'a> {
        let mut out = Props::default();
        let mut b = Bytes(self.data);
        let Some((objects, flags)) = stream(&mut b) else {
            return out;
        };
        let mut spaces = Bytes(&[]);
        // Bit 31: no stream of space ids. Bit 30 of that one: a stream of context ids follows.
        if flags & 2 == 0 {
            let Some((s, flags)) = stream(&mut b) else {
                return out;
            };
            spaces = s;
            if flags & 1 != 0 && stream(&mut b).is_none() {
                return out;
            }
        }
        let mut ids = Ids {
            objects,
            spaces,
            names: &self.names,
            used: (0, 0),
        };
        out.read(&mut b, &mut ids, 0);
        out
    }
}

/// Reads the objects that list the others. In sound files each has data of its own; damaged ones
/// can lead to one long piece of the file again and again.
pub struct Reader<'s> {
    faults: &'s Faults,
    /// Bytes that may still be read.
    left: Cell<usize>,
}

impl<'s> Reader<'s> {
    /// For a file with `len` bytes.
    pub fn new(len: usize, faults: &'s Faults) -> Self {
        let left = Cell::new(len.saturating_mul(8).max(1 << 20));
        Self { faults, left }
    }

    pub fn props<'a>(&self, object: &Object<'a>) -> Props<'a> {
        let Some(left) = self.left.get().checked_sub(object.data.len()) else {
            self.faults.damage();
            return Props::default();
        };
        self.left.set(left);
        object.props()
    }
}

impl<'a> Props<'a> {
    /// `None` when the data ended early; what was read stays.
    fn read(&mut self, b: &mut Bytes<'a>, ids: &mut Ids<'a, '_>, depth: u32) -> Option<()> {
        let count = usize::from(b.u16()?);
        let heads = b.take(count * 4)?;
        for head in crate::bytes::words(heads) {
            let value = match (head >> 26) & 0x1F {
                0x1 => Value::Nothing,
                0x2 => Value::Bool(head >> 31 == 1),
                0x3 => Value::Number(b.u8()?.into()),
                0x4 => Value::Number(b.u16()?.into()),
                0x5 => Value::Number(b.u32()?.into()),
                0x6 => Value::Number(b.u64()?),
                0x7 => {
                    let n = b.u32()?;
                    Value::Bytes(b.take(n as usize)?)
                }
                0x8 => Value::Objects(ids.objects(1)),
                0x9 => Value::Objects(ids.objects(b.u32()?)),
                0xA => Value::Spaces(ids.spaces(1)),
                0xB => Value::Spaces(ids.spaces(b.u32()?)),
                0xC => Value::Contexts,
                0xD => {
                    b.u32()?;
                    Value::Contexts
                }
                kind @ (0x10 | 0x11) if depth < DEEPEST => {
                    let n = if kind == 0x10 {
                        let n = b.u32()?;
                        // The property id all sets of the array share.
                        b.u32()?;
                        n
                    } else {
                        1
                    };
                    let mut sets = Vec::new();
                    let mut whole = Some(());
                    for _ in 0..n {
                        let mut set = Props::default();
                        whole = set.read(b, ids, depth + 1);
                        sets.push(set);
                        if whole.is_none() {
                            break;
                        }
                    }
                    self.0.push((head & 0x3FF_FFFF, Value::Sets(sets)));
                    whole?;
                    continue;
                }
                _ => return None,
            };
            self.0.push((head & 0x3FF_FFFF, value));
        }
        Some(())
    }

    pub fn get(&self, id: u32) -> Option<&Value<'a>> {
        self.0.iter().find(|(k, _)| *k == id).map(|(_, v)| v)
    }

    pub fn flag(&self, id: u32) -> bool {
        matches!(self.get(id), Some(Value::Bool(true)))
    }

    pub fn number(&self, id: u32) -> Option<u64> {
        match self.get(id)? {
            Value::Number(n) => Some(*n),
            _ => None,
        }
    }

    pub fn word(&self, id: u32) -> Option<u32> {
        self.number(id)?.try_into().ok()
    }

    /// A finite 32-bit float.
    pub fn real(&self, id: u32) -> Option<f64> {
        let f = f32::from_bits(self.word(id)?);
        f.is_finite().then(|| f64::from(f))
    }

    pub fn bytes(&self, id: u32) -> Option<&'a [u8]> {
        match self.get(id)? {
            Value::Bytes(b) => Some(b),
            _ => None,
        }
    }

    pub fn text(&self, id: u32) -> Option<String> {
        self.bytes(id).map(utf16)
    }

    pub fn objects(&self, id: u32) -> &[Option<Id>] {
        match self.get(id) {
            Some(Value::Objects(o)) => o,
            _ => &[],
        }
    }

    pub fn object(&self, id: u32) -> Option<Id> {
        *self.objects(id).first()?
    }

    pub fn spaces(&self, id: u32) -> &[Option<Place>] {
        match self.get(id) {
            Some(Value::Spaces(s)) => s,
            _ => &[],
        }
    }

    pub fn sets(&self, id: u32) -> &[Props<'a>] {
        match self.get(id) {
            Some(Value::Sets(s)) => s,
            _ => &[],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_data_that_many_objects_share_is_not_read_without_end() {
        let data = vec![0; 400_000];
        let object = Object {
            kind: 0,
            data: &data,
            names: Names::Table(Rc::default()),
            file: None,
        };
        let faults = Faults::default();
        let reader = Reader::new(data.len(), &faults);
        let count = (0..20).filter(|_| {
            reader.props(&object);
            faults.damaged.get() == 0
        });
        assert_eq!((count.count(), faults.damaged.get()), (8, 12));
    }
}
