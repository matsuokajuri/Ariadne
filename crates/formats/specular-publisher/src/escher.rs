//! The drawing records (Office drawing format) of Publisher 2002 and later: shapes with their
//! places and properties, and the store of pictures.

use std::collections::HashMap;
use std::sync::Arc;

use crate::bytes::{i32, part, u16, u32};
use crate::pictures::{self, Picture};
use crate::shape::{EMU, Props, Shape};

const MAX_DEPTH: u32 = 32;
const MAX_SHAPES: usize = 20_000;
/// Bytes of pictures kept at most.
const MAX_PICTURES: usize = 256 << 20;

struct Record<'a> {
    kind: u16,
    inst: u16,
    data: &'a [u8],
}

/// The records in `d`; one that is cut off gives what is there.
fn records(d: &[u8]) -> impl Iterator<Item = Record<'_>> {
    let mut at = 0usize;
    std::iter::from_fn(move || {
        let (head, kind, len) = (u16(d, at)?, u16(d, at + 2)?, u32(d, at + 4)? as usize);
        let data = part(d, at + 8, len);
        // The two outermost containers are followed by four more bytes.
        let tail = if matches!(kind, 0xF000 | 0xF002) {
            4
        } else {
            0
        };
        at = at.checked_add(8 + tail)?.checked_add(len)?;
        Some(Record {
            kind,
            inst: head >> 4,
            data,
        })
    })
}

impl<'a> Record<'a> {
    fn kids(&self) -> impl Iterator<Item = Record<'a>> + use<'a> {
        records(self.data)
    }
    /// A value of the lists Publisher keeps in its own records: a length, then numbered values.
    fn value(&self, id: u16) -> Option<u32> {
        let mut entries = self.data.get(4..)?.chunks_exact(6);
        entries.find_map(|e| (u16(e, 0)? == id).then(|| u32(e, 2))?)
    }
}

/// All shapes, bottom to top, placed relative to the middle of their page.
#[derive(Default)]
pub(crate) struct Drawing {
    pub shapes: Vec<Shape>,
    defaults: Arc<Props>,
    count: usize,
    pub truncated: bool,
}

pub(crate) fn read(d: &[u8]) -> Drawing {
    let mut defaults = Props::default();
    let lists = records(d).filter(|r| r.kind == 0xF000);
    for r in lists.flat_map(|r| r.kids()) {
        if matches!(r.kind, 0xF00B | 0xF122) {
            defaults.read(r.data, r.inst.into());
        }
    }
    let mut out = Drawing {
        defaults: Arc::new(defaults),
        ..Drawing::default()
    };
    let drawings = records(d).filter(|r| r.kind == 0xF002);
    for r in drawings.flat_map(|r| r.kids()) {
        match r.kind {
            0xF003 => {
                let shapes = out.group(&r, None, 0).kids;
                out.shapes.extend(Arc::unwrap_or_clone(shapes));
            }
            0xF004 if out.count >= MAX_SHAPES => {
                out.truncated = true;
                break;
            }
            0xF004 => {
                let (shape, _) = out.shape(&r, None);
                out.shapes.push(shape);
            }
            _ => {}
        }
    }
    out
}

/// Coordinates inside a group and the rectangle on the page they stand for.
#[derive(Clone, Copy)]
struct Space {
    own: [f64; 4],
    page: [f64; 4],
    mirror: (bool, bool),
}

impl Space {
    fn place(&self, [l, t, r, b]: [f64; 4]) -> [f64; 4] {
        let axis = |i: usize, a: f64, b: f64, mirror: bool| {
            let k = if self.own[i + 2] == 0.0 {
                1.0
            } else {
                self.page[i + 2] / self.own[i + 2]
            };
            let (at, len) = ((a - self.own[i]) * k, (b - a) * k);
            let at = if mirror {
                self.page[i + 2] - at - len
            } else {
                at
            };
            (self.page[i] + at, len)
        };
        let (x, w) = axis(0, l, r, self.mirror.0);
        let (y, h) = axis(1, t, b, self.mirror.1);
        [x, y, w, h]
    }
}

fn corners(d: &[u8]) -> Option<[f64; 4]> {
    let v = |i: usize| i32(d, i * 4).map(f64::from);
    Some([v(0)?, v(1)?, v(2)?, v(3)?])
}

impl Drawing {
    /// A group; the outermost one of a page has no place of its own.
    fn group(&mut self, r: &Record<'_>, parent: Option<Space>, depth: u32) -> Shape {
        let mut leader: Option<(Shape, Option<Space>)> = None;
        let mut kids = Vec::new();
        for r in r.kids() {
            if self.count >= MAX_SHAPES || depth > MAX_DEPTH {
                self.truncated = true;
                break;
            }
            let space = leader.as_ref().and_then(|l| l.1);
            match r.kind {
                0xF003 => kids.push(self.group(&r, space, depth + 1)),
                0xF004 if leader.is_none() => leader = Some(self.shape(&r, parent)),
                0xF004 => kids.push(self.shape(&r, space).0),
                _ => {}
            }
        }
        let mut shape = leader.map(|l| l.0).unwrap_or_default();
        shape.group = true;
        shape.kids = Arc::new(kids);
        shape
    }

    /// One shape, and the space inside if it leads a group.
    fn shape(&mut self, r: &Record<'_>, parent: Option<Space>) -> (Shape, Option<Space>) {
        self.count += 1;
        let mirror = parent.map_or((false, false), |s| s.mirror);
        let mut s = Shape::default();
        let mut props = Props::default();
        let (mut own, mut flags) = (None, 0);
        for r in r.kids() {
            match r.kind {
                0xF009 => own = corners(r.data),
                0xF00A => {
                    s.kind = r.inst;
                    s.drawing_id = u32(r.data, 0).unwrap_or(0);
                    flags = u32(r.data, 4).unwrap_or(0);
                }
                0xF00B | 0xF122 => props.read(r.data, r.inst.into()),
                0xF00D => s.text = r.value(0x2001),
                0xF00F => {
                    if let (Some(c), Some(space)) = (corners(r.data), parent) {
                        s.rect = space.place(c);
                    }
                }
                0xF010 => {
                    let v = |id| r.value(id).map_or(0.0, |v| f64::from(v as i32) / EMU);
                    let [l, t, r, b] = [v(0x2001), v(0x2002), v(0x2003), v(0x2004)];
                    s.rect = [l, t, r - l, b - t];
                }
                0xF011 => s.id = r.value(0x6801).unwrap_or(0),
                _ => {}
            }
        }
        s.flip_h = (flags & 0x40 != 0) != mirror.0;
        s.flip_v = (flags & 0x80 != 0) != mirror.1;
        if s.rect[2] < 0.0 {
            s.rect = [s.rect[0] + s.rect[2], s.rect[1], -s.rect[2], s.rect[3]];
        }
        if s.rect[3] < 0.0 {
            s.rect = [s.rect[0], s.rect[1] + s.rect[3], s.rect[2], -s.rect[3]];
        }
        let turn = props.fixed(4).unwrap_or(0.0).rem_euclid(360.0);
        // Turned about a quarter, the place written down is the one after the turn.
        if (45.0..135.0).contains(&turn) || (225.0..315.0).contains(&turn) {
            let [x, y, w, h] = s.rect;
            s.rect = [x + (w - h) / 2.0, y + (h - w) / 2.0, h, w];
        }
        // The file turns first and flips then; here it is the other way round.
        s.rotation = if s.flip_h == s.flip_v {
            turn
        } else {
            (-turn).rem_euclid(360.0)
        };
        let space = own.map(|[l, t, r, b]| Space {
            own: [l, t, r - l, b - t],
            page: s.rect,
            mirror: (s.flip_h, s.flip_v),
        });
        // A line on some sides counts where there is none all around.
        s.sides = props.get(448).is_none()
            && (0x540..0x640)
                .step_by(0x40)
                .any(|side| props.get(side).is_some() && props.flag(side + 0x3F, 3) == Some(true));
        props.fill_from(&self.defaults);
        s.properties = Arc::new(props);
        (s, space)
    }
}

/// The pictures, and for every number a shape may use (from 1 on) which one it is.
pub(crate) fn pictures(d: &[u8], delayed: &[u8]) -> (Vec<Picture>, Vec<Option<usize>>) {
    let mut out: Vec<Picture> = Vec::new();
    let mut size = 0;
    let store = records(d)
        .filter(|r| r.kind == 0xF000)
        .flat_map(|r| r.kids())
        .find(|r| r.kind == 0xF001);
    let mut index = Vec::new();
    let mut seen = HashMap::new();
    for entry in store.iter().flat_map(Record::kids) {
        let at = match (u32(entry.data, 20), u32(entry.data, 28)) {
            (Some(1..), Some(at)) if entry.kind == 0xF007 => at as usize,
            _ => usize::MAX,
        };
        index.push(*seen.entry(at).or_insert_with(|| {
            let r = records(delayed.get(at..)?).next()?;
            if size + r.data.len() > MAX_PICTURES {
                return None;
            }
            let picture = pictures::blip(r.kind, r.inst, r.data);
            // One that can't be used has taken its time as well.
            size += picture.as_ref().map_or(8 << 20, |p| p.data.len());
            let picture = picture?;
            out.push(picture);
            Some(out.len() - 1)
        }));
    }
    (out, index)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(head: u16, kind: u16, data: &[u8]) -> Vec<u8> {
        let mut o = [head.to_le_bytes(), kind.to_le_bytes()].concat();
        o.extend((data.len() as u32).to_le_bytes());
        o.extend(data);
        if matches!(kind, 0xF000 | 0xF002) {
            o.extend([0; 4]);
        }
        o
    }
    fn ints(v: &[i32]) -> Vec<u8> {
        v.iter().flat_map(|v| v.to_le_bytes()).collect()
    }
    /// One of Publisher's own lists.
    fn own(v: &[(u16, i32)]) -> Vec<u8> {
        let mut o = ints(&[4 + 6 * v.len() as i32]);
        for (id, v) in v {
            o.extend(id.to_le_bytes());
            o.extend(v.to_le_bytes());
        }
        o
    }

    #[test]
    fn a_flipped_group() {
        let place = own(&[
            (0x2001, 12700),
            (0x2002, 0),
            (0x2003, 2_552_700),
            (0x2004, 1_270_000),
        ]);
        let leader = [
            rec(1, 0xF009, &ints(&[0, 0, 200, 100])),
            rec(2, 0xF00A, &ints(&[1, 0x41])),
            rec(0, 0xF010, &place),
            rec(0, 0xF011, &own(&[(0x6801, 5)])),
        ];
        // Its rotation is of a quarter: the place is that of the turned shape.
        let child = [
            rec(3 << 4 | 2, 0xF00A, &ints(&[2, 2])),
            rec(1 << 4 | 3, 0xF00B, &[4, 0, 0, 0, 90, 0]),
            rec(0, 0xF00F, &ints(&[0, 0, 50, 100])),
            rec(0, 0xF011, &own(&[(0x6801, 6)])),
        ];
        let group = [
            rec(15, 0xF004, &leader.concat()),
            rec(15, 0xF004, &child.concat()),
        ];
        let patriarch = rec(15, 0xF004, &rec(2, 0xF00A, &ints(&[0, 5])));
        let all = [patriarch, rec(15, 0xF003, &group.concat())];
        let d = rec(15, 0xF002, &rec(15, 0xF003, &all.concat()));
        let got = read(&d);
        assert_eq!(got.shapes.len(), 1);
        let g = &got.shapes[0];
        assert_eq!((g.id, g.group, g.rect), (5, true, [1.0, 0.0, 200.0, 100.0]));
        let s = &g.kids[0];
        assert_eq!((s.id, s.kind, s.flip_h, s.flip_v), (6, 3, true, false));
        assert_eq!(s.rect, [126.0, 25.0, 100.0, 50.0]);
        assert_eq!(s.rotation, 270.0);
        for n in 0..d.len() {
            read(&d[..n]);
        }
    }

    #[test]
    fn many_shapes_share_the_defaults() {
        // Copied for each shape, these would be 20 GB.
        let mut table = [&0x8105u16.to_le_bytes()[..], &ints(&[1_000_000])].concat();
        table.resize(6 + 1_000_000, b'a');
        let mut d = rec(15, 0xF000, &rec(1 << 4 | 3, 0xF00B, &table));
        d.extend(rec(
            15,
            0xF002,
            &rec(15, 0xF004, &[]).repeat(MAX_SHAPES + 9),
        ));
        let got = read(&d);
        assert_eq!((got.shapes.len(), got.truncated), (MAX_SHAPES, true));
        let last = &got.shapes[MAX_SHAPES - 1];
        assert_eq!(last.properties.data(261).map(<[u8]>::len), Some(1_000_000));
    }

    #[test]
    fn pictures_are_found_once() {
        let png = [&[0; 17][..], b"\x89PNG and more"].concat();
        let delayed = rec(0x6E0 << 4, 0xF01E, &png);
        let entry = |size: i32, at: i32| {
            let mut e = vec![0; 20];
            e.extend(ints(&[size, 1, at]));
            rec(0, 0xF007, &e)
        };
        let store = [entry(99, 0), entry(0, 0), entry(99, 0), entry(99, 7777)].concat();
        let d = rec(15, 0xF000, &rec(15, 0xF001, &store));
        let (found, index) = pictures(&d, &delayed);
        assert_eq!(index, [Some(0), None, Some(0), None]);
        assert_eq!((found.len(), found[0].mime), (1, "image/png"));
    }
}
