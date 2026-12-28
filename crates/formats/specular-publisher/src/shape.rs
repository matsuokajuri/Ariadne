//! A shape as the file describes it, before it is drawn.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::bytes::{self, u16, u32};

/// The drawing properties of a shape, by the numbers of the Office drawing format (MS-ODRAW).
///
/// Shapes of Publisher 97, 98 and 2000, which have records of their own, are given the
/// properties that say the same.
#[derive(Clone, Debug, Default)]
pub struct Props {
    own: BTreeMap<u16, (u32, Vec<u8>)>,
    /// Counts where nothing is said here. Shared: a copy for each shape could fill the memory.
    base: Option<Arc<Props>>,
}

impl PartialEq for Props {
    fn eq(&self, other: &Props) -> bool {
        self.iter().eq(other.iter())
    }
}

impl Props {
    pub fn get(&self, id: u16) -> Option<u32> {
        let own = self.own.get(&id).map(|v| v.0);
        let base = || self.base.as_ref()?.get(id);
        match own {
            // Switches of one group may be said in part here and in part there.
            Some(v) if id & 63 == 63 => Some(base().map_or(v, |b| mixed(v, b))),
            _ => own.or_else(base),
        }
    }
    /// What comes with a property besides its number: points, segments, text.
    pub fn data(&self, id: u16) -> Option<&[u8]> {
        match self.own.get(&id) {
            Some(v) => Some(&v.1[..]).filter(|d| !d.is_empty()),
            None => self.base.as_ref()?.data(id),
        }
    }
    /// Number, value and data of every property.
    pub fn iter(&self) -> impl Iterator<Item = (u16, u32, &[u8])> {
        let base = self.base.iter().flat_map(|b| b.own.keys());
        let ids: BTreeSet<u16> = self.own.keys().chain(base).copied().collect();
        ids.into_iter()
            .filter_map(|id| Some((id, self.get(id)?, self.data(id).unwrap_or_default())))
    }
    /// One of the switches kept together in one number; `None` where it is not set either way.
    pub fn flag(&self, id: u16, bit: u32) -> Option<bool> {
        let v = self.get(id)?;
        (v >> 16 >> bit & 1 != 0).then_some(v >> bit & 1 != 0)
    }
    pub(crate) fn int(&self, id: u16) -> Option<i32> {
        self.get(id).map(|v| v as i32)
    }
    /// A 16.16 number.
    pub(crate) fn fixed(&self, id: u16) -> Option<f64> {
        self.int(id).map(|v| f64::from(v) / 65536.0)
    }
    /// A length in points.
    pub(crate) fn points(&self, id: u16) -> Option<f64> {
        self.int(id).map(|v| f64::from(v) / EMU)
    }
    pub(crate) fn text(&self, id: u16) -> Option<String> {
        self.data(id).map(bytes::wide).filter(|t| !t.is_empty())
    }

    pub(crate) fn set(&mut self, id: u16, v: u32) {
        self.own.insert(id, (v, Vec::new()));
    }
    pub(crate) fn set_flag(&mut self, id: u16, bit: u32, on: bool) {
        let old = self.get(id).unwrap_or(0);
        self.set(id, mixed((1 << 16 | u32::from(on)) << bit, old));
    }
    /// Reads a table of `n` properties.
    pub(crate) fn read(&mut self, d: &[u8], n: usize) {
        let mut at = n * 6;
        for i in 0..n {
            let (Some(id), Some(v)) = (u16(d, i * 6), u32(d, i * 6 + 2)) else {
                break;
            };
            let mut extra = &[][..];
            if id & 0x8000 != 0 {
                let mut len = v as usize;
                // The length of an array sometimes leaves out its own six bytes of header.
                if let (Some(count), Some(size)) = (u16(d, at), u16(d, at + 4))
                    && matches!(id & 0x3FFF, 325 | 326 | 337..=343 | 407 | 899)
                    && len == usize::from(count) * if size == 0xFFF0 { 4 } else { size.into() }
                {
                    len += 6;
                }
                extra = bytes::part(d, at, len);
                at = at.saturating_add(len);
            }
            let id = id & 0x3FFF;
            // Switches of one group may be spread over several tables.
            let v = match self.get(id) {
                Some(old) if id & 63 == 63 => mixed(v, old),
                _ => v,
            };
            self.own.insert(id, (v, extra.to_vec()));
        }
    }
    /// Takes what is not set here from `base`, which has no base of its own.
    pub(crate) fn fill_from(&mut self, base: &Arc<Props>) {
        self.base = Some(Arc::clone(base));
    }
}

/// Two sets of switches: `own` decides where it says something.
fn mixed(own: u32, base: u32) -> u32 {
    let said = own >> 16;
    (own & said | base & !said & 0xFFFF) | (own | base) & 0xFFFF_0000
}

pub(crate) const EMU: f64 = 12700.0;

/// A shape on a page.
#[derive(Clone, Debug, Default)]
pub struct Shape {
    /// The number the file gives it.
    pub id: u32,
    /// The shape type of the Office drawing format: 1 rectangle, 3 ellipse, 75 picture, 202 text
    /// frame and so on; 0 is drawn from the points in the properties.
    pub kind: u16,
    /// Left, top, width and height on the page in points, before the rotation.
    pub rect: [f64; 4],
    /// Clockwise, in degrees, about the middle.
    pub rotation: f64,
    pub flip_h: bool,
    pub flip_v: bool,
    pub properties: Arc<Props>,
    /// Holds other shapes, which follow it.
    pub group: bool,

    pub(crate) kids: Arc<Vec<Shape>>,
    /// What the drawing records call it.
    pub(crate) drawing_id: u32,
    /// Every side has a line of its own.
    pub(crate) sides: bool,
    /// The story shown in it.
    pub(crate) text: Option<u32>,
    /// The next frame of the story, by its number in the drawing records.
    pub(crate) next: Option<u32>,
    /// 0 top, 1 middle, 2 bottom.
    pub(crate) anchor: u8,
    pub(crate) table: Option<Arc<Table>>,
    /// Pictures by their place in the publication.
    pub(crate) picture: Option<usize>,
    pub(crate) fill_picture: Option<usize>,
    /// The shape type a picture is cut to.
    pub(crate) crop: Option<u16>,
    pub(crate) border_art: bool,
    /// The shapes its text runs around.
    pub(crate) around: Arc<[u32]>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Table {
    /// Widths and heights in points.
    pub cols: Vec<f64>,
    pub rows: Vec<f64>,
    pub cells: Vec<Cell>,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Cell {
    /// First and last row, first and last column.
    pub rows: (u32, u32),
    pub cols: (u32, u32),
    /// Left, top, right, bottom in points.
    pub margins: [f64; 4],
}

pub(crate) type Rgb = [u8; 3];

/// The colour a number stands for; `fill` is the fill colour, which some are made from.
pub(crate) fn color(v: u32, fill: u32, palette: &[Rgb]) -> Rgb {
    let plain = [v as u8, (v >> 8) as u8, (v >> 16) as u8];
    match v >> 24 {
        0x08 => palette
            .get((v & 0xFF_FFFF) as usize)
            .copied()
            .unwrap_or_default(),
        0x10 => {
            let base = match v & 0xFF {
                0xF0 | 0xF1 | 0xF4 | 0xF7 if fill >> 24 != 0x10 => color(fill, 0, palette),
                n if n < 0x20 => system(n),
                _ => [128; 3],
            };
            let k = f64::from(v >> 16 & 0xFF);
            base.map(|x| {
                let x = f64::from(x);
                match v >> 8 & 15 {
                    1 => x * k / 255.0,
                    2 => 255.0 - (255.0 - x) * k / 255.0,
                    3 => x + k,
                    4 => x - k,
                    5 => k - x,
                    _ => x,
                }
                .round()
                .clamp(0.0, 255.0) as u8
            })
        }
        _ => plain,
    }
}

/// The colours of the Windows interface.
fn system(n: u32) -> Rgb {
    match n {
        5 | 9 | 14 | 20 | 24 => [255; 3],
        6 | 7 | 8 | 18 | 21 | 23 => [0; 3],
        12 | 16 | 17 => [128; 3],
        13 => [0, 120, 215],
        _ => [240; 3],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_are_resolved() {
        let palette = [[1, 2, 3], [200, 100, 0]];
        assert_eq!(color(0x0003_0201, 0, &palette), [1, 2, 3]);
        assert_eq!(color(0x0800_0001, 0, &palette), [200, 100, 0]);
        assert_eq!(color(0x0800_0009, 0, &palette), [0; 3]);
        // The fill colour at half its strength, and half way to white.
        assert_eq!(color(0x1080_01F0, 0x0800_0001, &palette), [100, 50, 0]);
        assert_eq!(color(0x1080_02F0, 0, &palette), [127; 3]);
        // A colour made from itself ends.
        assert_eq!(color(0x1000_01F0, 0x1000_01F0, &palette), [0; 3]);
    }

    #[test]
    fn property_tables() {
        // Two properties with data; the array leaves its header out of the length.
        let mut d = Vec::new();
        for (id, v) in [(0xC145u16, 8u32), (0x01BF, 0x0010_0010), (0x8105, 4)] {
            d.extend(id.to_le_bytes());
            d.extend(v.to_le_bytes());
        }
        d.extend([2, 0, 2, 0, 4, 0, 1, 0, 2, 0, 3, 0, 4, 0]);
        d.extend([b'a', 0, 0, 0]);
        let mut p = Props::default();
        p.read(&d, 3);
        assert_eq!(p.data(325).map(<[u8]>::len), Some(14));
        assert_eq!(p.text(261).as_deref(), Some("a"));
        assert_eq!(p.flag(447, 4), Some(true));
        assert_eq!(p.flag(447, 3), None);
        let mut own = Props::default();
        own.set_flag(447, 4, false);
        own.set(261, 7);
        own.fill_from(&Arc::new(p));
        assert_eq!(own.flag(447, 4), Some(false));
        assert!(own.data(325).is_some());
        // What is set here hides the data of the same number, and each comes once.
        assert_eq!((own.get(261), own.text(261)), (Some(7), None));
        let all: Vec<_> = own.iter().map(|(id, _, d)| (id, d.len())).collect();
        assert_eq!(all, [(261, 0), (325, 14), (447, 0)]);
        // Cut anywhere.
        for n in 0..d.len() {
            Props::default().read(&d[..n], 3);
        }
    }
}
