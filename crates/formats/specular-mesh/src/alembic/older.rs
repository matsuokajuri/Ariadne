//! The older container of Alembic archives, an HDF5 file. An object is a group within the one
//! it hangs on, with its metadata as the attribute `.prop.meta` and its properties in the
//! group `.prop`. A property is a handful of attributes and datasets of the group it is in:
//! `<name>.info` (what kind it is, how many samples), `<name>.meta`, `<name>.smp0` (the first
//! sample) and the group `<name>.smpi` with the others by their numbers; one made of others
//! is a group. A scalar's samples are attributes, an array's are datasets. Written from what
//! Alembic's own reader (AbcCoreHDF5) expects.

use super::{Kind, Pod, Property, Times};
use crate::{Error, Result};
use specular_hdf5::{File, Kind as What, Object, Value};
use std::collections::HashMap;

/// Most groups and datasets in a file: every sample of an array is one.
const MOST: usize = 1_000_000;

pub(super) struct Older<'a> {
    d: &'a [u8],
    file: File,
    /// The groups in a group, by its place in the list of the file's objects.
    within: HashMap<usize, Vec<usize>>,
}

fn told(e: specular_hdf5::Error) -> Error {
    use specular_hdf5::Error as E;
    match e {
        E::Unsupported(m) => Error::Unsupported(m),
        E::TooLarge | E::NeedsMemory(_) => Error::TooLarge(e.to_string()),
        _ => Error::Malformed(e.to_string()),
    }
}

fn text(o: &Object, name: &str) -> String {
    let v = o.attr(name).and_then(Value::as_str);
    v.unwrap_or_default().to_owned()
}

/// Handles count from one: nothing is at 0.
fn handle(i: Option<usize>) -> u64 {
    i.map_or(0, |i| i as u64 + 1)
}

impl<'a> Older<'a> {
    /// The archive, the handle of its top object, its metadata and its lists of times.
    pub(super) fn open(d: &'a [u8]) -> Result<(Older<'a>, u64, String, Vec<Times>)> {
        let file = File::open_most(d, MOST, &|| false).map_err(told)?;
        if file.objects.len() >= MOST {
            return Err(Error::TooLarge(format!("more than {MOST} samples")));
        }
        let Some(top) = file.index_of("/ABC") else {
            return Err(Error::Malformed("not an Alembic (HDF5) file".into()));
        };
        let mut within: HashMap<usize, Vec<usize>> = HashMap::new();
        for (i, o) in file.objects.iter().enumerate() {
            let up = o.path.rsplit_once('/').map(|p| p.0);
            if let (What::Group, Some(up)) = (&o.kind, up.and_then(|p| file.index_of(p))) {
                within.entry(up).or_default().push(i);
            }
        }
        let meta = text(&file.objects[top], ".prop.meta");
        let times = times(&file);
        Ok((Older { d, file, within }, handle(Some(top)), meta, times))
    }

    fn at(&self, handle: u64) -> Option<(usize, &Object)> {
        let i = usize::try_from(handle.checked_sub(1)?).ok()?;
        Some((i, self.file.objects.get(i)?))
    }

    /// The child objects of an object: (name, metadata, handle).
    pub(super) fn objects(&self, g: u64) -> Vec<(String, String, u64)> {
        let own = self.at(g).and_then(|(i, _)| self.within.get(&i));
        let own = own
            .into_iter()
            .flatten()
            .map(|&i| (i, &self.file.objects[i]));
        own.filter(|(_, o)| o.name() != ".prop")
            .map(|(i, o)| (o.name().to_owned(), text(o, ".prop.meta"), handle(Some(i))))
            .collect()
    }

    /// Where the properties of an object are.
    pub(super) fn own(&self, g: u64) -> u64 {
        let own = self.at(g).map(|(_, o)| format!("{}/.prop", o.path));
        handle(own.and_then(|p| self.file.index_of(&p)))
    }

    /// The properties in a group.
    pub(super) fn properties(&self, g: u64) -> Vec<Property> {
        let Some((_, o)) = self.at(g) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for a in &o.attrs {
            let info = a.value.as_f64s().unwrap_or_default();
            let info: Vec<u32> = info.iter().map(|v| *v as i64 as u32).collect();
            let (Some(name), Some(&what)) = (a.name.strip_suffix(".info"), info.first()) else {
                continue;
            };
            let kind = match what & 3 {
                0 => Kind::Compound,
                1 => Kind::Scalar,
                _ => Kind::Array,
            };
            let mut p = Property {
                kind,
                name: name.to_owned(),
                pod: None,
                extent: (what >> 8 & 0xFF) as usize,
                samples: 0,
                moves: false,
                changed: [0; 2],
                time: 0,
                meta: text(o, &format!("{name}.meta")),
                raw: g,
            };
            if p.kind == Kind::Compound {
                p.raw = handle(self.file.index_of(&format!("{}/{name}", o.path)));
                out.push(p);
                continue;
            }
            let first = format!("{name}.smp0");
            p.pod = Pod::from_code(what >> 2 & 15);
            let there = match p.kind {
                // Its values are read as what attributes come as.
                Kind::Scalar => match o.attr(&first) {
                    Some(v) => {
                        p.pod = match v {
                            Value::Float(_) => Some(Pod::F64),
                            Value::Int(_) | Value::UInt(_) => Some(Pod::I64),
                            _ => p.pod,
                        };
                        true
                    }
                    None => false,
                },
                _ => self.file.index_of(&format!("{}/{first}", o.path)).is_some(),
            };
            let timed = usize::from(what & 0x40 != 0 && info.len() > 1);
            if timed != 0 {
                p.time = info[info.len() - 1];
            }
            let more = &info[1..info.len() - timed];
            p.samples = more.first().copied().unwrap_or(u32::from(there));
            p.changed = match *more {
                [_, from, to, ..] => [from, to],
                [n] if what & 0x80 != 0 => [1, n.saturating_sub(1)],
                _ => [0; 2],
            };
            p.moves = p.samples > 1 && p.changed[0] > 0 && p.changed[1] >= p.changed[0];
            out.push(p);
        }
        out
    }

    /// How many different samples of a property there are.
    pub(super) fn kept(&self, p: &Property) -> usize {
        let rest = self
            .at(p.raw)
            .map(|(_, o)| format!("{}/{}.smpi", o.path, p.name));
        let rest = rest.and_then(|r| self.file.get(&r));
        let most = |o: &Object| match p.kind {
            Kind::Scalar => o.attrs.len(),
            _ => (p.changed[1] - p.changed[0].min(p.changed[1])) as usize + 1,
        };
        1 + rest.map_or(0, most).min(MOST)
    }

    /// One of the different samples of a property.
    pub(super) fn raw(&self, p: &Property, nth: usize) -> Result<Vec<u8>> {
        let Some((_, o)) = self.at(p.raw) else {
            return Ok(Vec::new());
        };
        // The first is by itself; the others go by their numbers.
        let number = p.changed[0] as usize + nth.saturating_sub(1);
        if p.kind == Kind::Scalar {
            if nth == 0 {
                return Ok(o
                    .attr(&format!("{}.smp0", p.name))
                    .map_or(Vec::new(), bytes));
            }
            let Some(rest) = self.file.get(&format!("{}/{}.smpi", o.path, p.name)) else {
                return Ok(Vec::new());
            };
            let name = format!("{number:04}");
            // Most often they are in their order.
            let near = rest.attrs.get(nth - 1).filter(|a| a.name == name);
            let own = near.map(|a| &a.value).or_else(|| rest.attr(&name));
            return Ok(own.map_or(Vec::new(), bytes));
        }
        let path = match nth {
            0 => format!("{}/{}.smp0", o.path, p.name),
            _ => format!("{}/{}.smpi/{number:04}", o.path, p.name),
        };
        let Some(i) = self.file.index_of(&path) else {
            return Ok(Vec::new());
        };
        let Some(set) = self.file.object(i).and_then(Object::dataset) else {
            return Ok(Vec::new());
        };
        if set.space.count() == 0 {
            return Ok(Vec::new());
        }
        let (kind, size) = (set.dtype.num(), p.pod.map_or(1, Pod::size));
        if kind.is_some_and(|(n, _)| n.size() != size) {
            return Err(Error::Malformed("samples of another type".into()));
        }
        let from = vec![0; set.shape().len()];
        let all = self
            .file
            .read_box_bytes(self.d, i, &from, set.shape(), &|| false);
        let mut all = all.map_err(told)?;
        if kind.is_some_and(|(_, big)| big) {
            all.chunks_exact_mut(size).for_each(<[u8]>::reverse);
        }
        Ok(all)
    }
}

/// The value of an attribute, numbers as eight bytes each.
fn bytes(v: &Value) -> Vec<u8> {
    match v {
        Value::Int(v) => v.iter().flat_map(|v| v.to_le_bytes()).collect(),
        Value::UInt(v) => v.iter().flat_map(|v| v.to_le_bytes()).collect(),
        Value::Float(v) => v.iter().flat_map(|v| v.to_le_bytes()).collect(),
        Value::Str(v) => v.concat().into_bytes(),
        _ => Vec::new(),
    }
}

/// The lists of times: the first is one a second from zero on, the others are attributes of
/// the file.
fn times(file: &File) -> Vec<Times> {
    let mut out = vec![Times {
        at: vec![0.0],
        cycle: 1.0,
    }];
    let Some(root) = file.get("/") else {
        return out;
    };
    let read = |i: usize, what: &str| root.attr(&format!("{i}.{what}"))?.as_f64s();
    while out.len() < 4096 {
        let i = out.len();
        let (count, cycle) = (read(i, "tspc"), read(i, "ttpc"));
        if count.is_none() && cycle.is_none() {
            break;
        }
        let first = |v: Option<Vec<f64>>| v.and_then(|v| v.first().copied());
        // So many a cycle that there are none: every sample has its own time.
        let each = first(count).is_some_and(|n| n >= f64::from(u32::MAX) || n < 0.0);
        let mut at = read(i, "time").unwrap_or_default();
        if at.is_empty() {
            at.push(0.0);
        }
        let cycle = first(cycle).unwrap_or(1.0);
        out.push(Times {
            at,
            cycle: if each { f64::MAX } else { cycle },
        });
    }
    out
}

#[cfg(test)]
mod tests;
