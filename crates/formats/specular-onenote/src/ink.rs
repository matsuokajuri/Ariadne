//! Handwriting and drawings as SVG. [MS-ONE] says little about ink; the properties follow
//! onenote_parser 2.1.1 (MPL-2.0, <https://github.com/msiemens/onenote.rs>), the packing of
//! the numbers the Ink Serialized Format.
//!
//! Points are in hundredths of a millimetre from the container's place.

use std::collections::HashMap;
use std::fmt::Write;
use std::rc::Rc;

use crate::bytes::{Bytes, Guid};
use crate::html::{Pt, colour, known, short};
use crate::names::prop;
use crate::page::Writer;
use crate::store::{Id, Props};

pub const X: Guid = [
    0x8F, 0x6A, 0x8A, 0x59, 0xC0, 0x52, 0xA0, 0x4B, 0x93, 0xAF, 0xAF, 0x35, 0x74, 0x11, 0xA5, 0x61,
];
pub const Y: Guid = [
    0x75, 0x9F, 0x3F, 0xB5, 0xE0, 0x04, 0x98, 0x44, 0xA7, 0xEE, 0xC3, 0x0D, 0xBB, 0x5A, 0x90, 0x11,
];
const PRESSURE: Guid = [
    0x2D, 0x50, 0x07, 0x73, 0xF4, 0xF9, 0x18, 0x4E, 0xB3, 0xF2, 0x2C, 0xE1, 0xB1, 0xA3, 0x61, 0x0C,
];

/// Hundredths of a millimetre in half an inch, and in a point.
const PER_HALF_INCH: f64 = 1270.0;
const PER_POINT: f64 = 2540.0 / 72.0;

/// Groups of ink inside one another.
const DEEPEST: u32 = 16;

/// Left, top, right, bottom.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Bounds(pub f64, pub f64, pub f64, pub f64);

impl Bounds {
    const NONE: Bounds = Bounds(f64::MAX, f64::MAX, f64::MIN, f64::MIN);

    fn hold(&mut self, x: f64, y: f64, around: f64) {
        self.0 = self.0.min(x - around);
        self.1 = self.1.min(y - around);
        self.2 = self.2.max(x + around);
        self.3 = self.3.max(y + around);
    }
}

pub struct Pen {
    /// Which of the values of a point is what.
    x: usize,
    y: usize,
    /// With the lowest and highest value.
    pressure: Option<(usize, f64, f64)>,
    values: usize,
    width: f64,
    height: f64,
    colour: String,
    opacity: f64,
    highlighter: bool,
}

impl Pen {
    fn new(p: &Props) -> Option<Self> {
        let dimensions: Vec<(Guid, f64, f64)> = p
            .bytes(prop::PEN_DIMENSIONS)?
            .chunks_exact(32)
            .filter_map(|d| {
                let mut b = Bytes(d);
                let id = b.guid()?;
                let mut limit = || Some(f64::from(b.u32()? as i32));
                Some((id, limit()?, limit()?))
            })
            .collect();
        // The eight bytes after the limits say in which unit the device measured.
        let find = |id: Guid| dimensions.iter().position(|d| d.0 == id);
        let pressure = find(PRESSURE)
            .filter(|_| !p.flag(prop::PEN_NO_PRESSURE))
            .and_then(|i| dimensions.get(i).map(|d| (i, d.1, d.2)))
            .filter(|(_, low, high)| high > low);
        // The thinnest pen draws a hair line, the thickest covers a page.
        let side = |id| p.real(id).unwrap_or(53.0).clamp(5.0, 20_000.0);
        Some(Self {
            x: find(X)?,
            y: find(Y)?,
            pressure,
            values: dimensions.len(),
            width: side(prop::PEN_WIDTH),
            height: side(prop::PEN_HEIGHT),
            colour: colour(p.word(prop::PEN_COLOUR).and_then(known).unwrap_or(0)),
            opacity: 1.0 - p.number(prop::PEN_TRANSPARENCY).unwrap_or(0).min(255) as f64 / 255.0,
            // The raster operation "mask pen": what lies below shows through.
            highlighter: p.number(prop::PEN_RASTER) == Some(9),
        })
    }

    /// How thick the line is on its way by (`dx`, `dy`) at this share of the full pressure.
    fn thickness(&self, dx: f64, dy: f64, pressure: Option<f64>) -> f64 {
        let way = dx.hypot(dy);
        let tip = if way > 0.0 {
            (self.height * dx / way).hypot(self.width * dy / way)
        } else {
            self.width.max(self.height)
        };
        // Half the pressure draws the width the pen was set to.
        short(
            tip * pressure.map_or(1.0, |p| 0.5 + p.clamp(0.0, 1.0)),
            100.0,
        )
    }
}

/// The numbers of a stroke: their count, then each in groups of seven bits, the lowest bit
/// being the sign.
fn numbers(data: &[u8]) -> Vec<i64> {
    let mut rest = data.iter();
    let mut next = || {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let b = *rest.next()?;
            v |= u64::from(b & 0x7F) << shift;
            if b & 0x80 == 0 {
                return Some(v);
            }
        }
        None
    };
    let count = next().unwrap_or(0) >> 1;
    let mut out = Vec::new();
    while (out.len() as u64) < count {
        let Some(v) = next() else { break };
        let n = (v >> 1) as i64;
        out.push(if v & 1 == 1 { -n } else { n });
    }
    out
}

/// Draws one stroke. The scale turns its units into hundredths of a millimetre.
fn stroke(out: &mut String, bounds: &mut Bounds, pen: &Pen, path: &[u8], scale: (f64, f64)) {
    let numbers = numbers(path);
    // All values of one kind stand together; the first is a place, the rest are steps.
    let points = numbers.len() / pen.values.max(1);
    let line = |i: usize| {
        let steps = numbers.get(i * points..(i + 1) * points).unwrap_or(&[]);
        steps.iter().scan(0i64, |at, step| {
            *at = at.saturating_add(*step);
            Some(*at as f64)
        })
    };
    let place = |v: f64, scale: f64| (v * scale).clamp(-1e7, 1e7).round();
    let pressure: Vec<f64> = pen.pressure.map_or(Vec::new(), |(i, low, high)| {
        line(i).map(|v| (v - low) / (high - low)).collect()
    });
    let mut points = line(pen.x)
        .zip(line(pen.y))
        .map(|(x, y)| (place(x, scale.0), place(y, scale.1)))
        .enumerate();
    let Some((_, (mut x, mut y))) = points.next() else {
        return;
    };
    let _ = write!(out, "<g stroke=\"{}\"", pen.colour);
    if pen.opacity < 1.0 {
        let _ = write!(out, " opacity=\"{}\"", short(pen.opacity, 100.0));
    }
    if pen.highlighter {
        out.push_str(" style=\"mix-blend-mode:multiply\"");
    }
    out.push('>');
    // A line can have only one width, so it is cut where the width changes; in coarse steps,
    // for there may be a point every hundredth of a second.
    let step = pen.width.max(pen.height) / 6.0;
    let mut current = None;
    let mut line_to = |x: f64, y: f64, dx: f64, dy: f64, i: usize| {
        let thick = pen.thickness(dx, dy, pressure.get(i).copied());
        let level = (thick / step).round().max(1.0);
        if current != Some(level) {
            if current.is_some() {
                out.push_str("\"/>");
            }
            let _ = write!(
                out,
                "<path stroke-width=\"{}\" d=\"M{} {}",
                short(level * step, 10.0),
                x - dx,
                y - dy
            );
            current = Some(level);
        }
        let _ = write!(out, "L{x} {y}");
        bounds.hold(x - dx, y - dy, thick / 2.0);
        bounds.hold(x, y, thick / 2.0);
    };
    let mut drawn = false;
    for (i, (to_x, to_y)) in points {
        // Resting pens repeat their place.
        if (to_x, to_y) != (x, y) {
            line_to(to_x, to_y, to_x - x, to_y - y, i);
            (x, y) = (to_x, to_y);
            drawn = true;
        }
    }
    if !drawn {
        line_to(x, y, 0.0, 0.0, 0);
    }
    out.push_str("\"/></g>");
}

impl<'a> Writer<'_, 'a> {
    /// The strokes of an ink container, and of those in it.
    pub fn ink(&mut self, p: &Props<'a>) -> Option<(Bounds, String)> {
        let mut out = String::new();
        let mut bounds = Bounds::NONE;
        self.container(&mut out, &mut bounds, p, (0.0, 0.0), 0);
        finish(bounds, &out)
    }

    fn container(
        &mut self,
        out: &mut String,
        bounds: &mut Bounds,
        p: &Props<'a>,
        at: (f64, f64),
        depth: u32,
    ) {
        if let Some(data) = p.object(prop::INK_DATA) {
            let scale = |id| p.real(id).filter(|s| *s != 0.0).unwrap_or(1.0);
            let mut inside = Bounds::NONE;
            let mut strokes = String::new();
            let scale = (scale(prop::INK_SCALE_X), scale(prop::INK_SCALE_Y));
            self.strokes(&mut strokes, &mut inside, data, scale);
            if inside != Bounds::NONE {
                let (x, y) = (at.0.round(), at.1.round());
                if (x, y) == (0.0, 0.0) {
                    out.push_str(&strokes);
                } else {
                    let _ = write!(out, "<g transform=\"translate({x} {y})\">{strokes}</g>");
                }
                bounds.hold(inside.0 + x, inside.1 + y, 0.0);
                bounds.hold(inside.2 + x, inside.3 + y, 0.0);
            }
        }
        for id in p.objects(prop::CONTENT) {
            let Some((_, p)) = self.node(*id).filter(|_| depth < DEEPEST) else {
                continue;
            };
            let to = |id| p.real(id).unwrap_or(0.0).clamp(-2000.0, 2000.0) * PER_HALF_INCH;
            let at = (at.0 + to(prop::X), at.1 + to(prop::Y));
            self.container(out, bounds, &p, at, depth + 1);
        }
    }

    fn strokes(&mut self, out: &mut String, bounds: &mut Bounds, data: Id, scale: (f64, f64)) {
        let Some((_, data)) = self.node(Some(data)) else {
            return;
        };
        for id in data.objects(prop::STROKES) {
            if self.full(out) {
                return;
            }
            let Some((_, p)) = self.node(*id) else {
                continue;
            };
            let pen = p.object(prop::PEN).and_then(|id| self.pen(id));
            match (pen, p.bytes(prop::PATH)) {
                (Some(pen), Some(path)) => stroke(out, bounds, &pen, path, scale),
                _ => self.damage(),
            }
        }
    }

    fn pen(&mut self, id: Id) -> Option<Rc<Pen>> {
        if let Some(known) = self.pens.get(&id) {
            return known.clone();
        }
        let pen = self
            .look_up(id)
            .and_then(|(_, p)| Pen::new(&p))
            .map(Rc::new);
        self.pens.insert(id, pen.clone());
        pen
    }

    /// Handwriting in a line of text. `place` says which part of the ink the line shows.
    pub fn written(&mut self, data: Id, place: Option<&Props<'a>>) -> Option<(Bounds, String)> {
        let mut out = String::new();
        let mut bounds = Bounds::NONE;
        self.strokes(&mut out, &mut bounds, data, (1.0, 1.0));
        let field = |id| Some(place?.real(id)?.clamp(-2000.0, 2000.0) * PER_HALF_INCH);
        if let (Some(x), Some(y), Some(w), Some(h)) = (
            field(prop::INK_START_X),
            field(prop::INK_START_Y),
            field(prop::INK_WIDTH).filter(|w| *w > 0.0),
            field(prop::INK_HEIGHT).filter(|h| *h > 0.0),
        ) && bounds != Bounds::NONE
        {
            bounds = Bounds(x, y, x + w, y + h);
        }
        finish(bounds, &out)
    }
}

pub type Pens = HashMap<Id, Option<Rc<Pen>>>;

/// Wraps the strokes; the bounds become points.
fn finish(b: Bounds, strokes: &str) -> Option<(Bounds, String)> {
    if b == Bounds::NONE {
        return None;
    }
    let b = Bounds(b.0.floor(), b.1.floor(), b.2.ceil(), b.3.ceil());
    let (w, h) = (b.2 - b.0, b.3 - b.1);
    let size = |v: f64| Pt(v / PER_POINT);
    let svg = format!(
        "<svg class=\"on-w\" viewBox=\"{} {} {w} {h}\" style=\"width:{};height:{}\">{strokes}</svg>",
        b.0,
        b.1,
        size(w),
        size(h)
    );
    let b = Bounds(
        b.0 / PER_POINT,
        b.1 / PER_POINT,
        b.2 / PER_POINT,
        b.3 / PER_POINT,
    );
    Some((b, svg))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Value;

    fn pack(values: &[i64]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut put = |mut v: u64| {
            while v > 0x7F {
                out.push(v as u8 & 0x7F | 0x80);
                v >>= 7;
            }
            out.push(v as u8);
        };
        put((values.len() as u64) << 1);
        for v in values {
            put(v.unsigned_abs() << 1 | u64::from(*v < 0));
        }
        out
    }

    fn dimensions(ids: &[Guid]) -> Vec<u8> {
        let mut out = Vec::new();
        for id in ids {
            out.extend(id);
            out.extend(0i32.to_le_bytes());
            out.extend(1000i32.to_le_bytes());
            out.extend([0; 8]);
        }
        out
    }

    fn real(v: f32) -> Value<'static> {
        Value::Number(v.to_bits().into())
    }

    #[test]
    fn numbers_come_back() {
        let v = [0, 1, -1, 63, 64, -8191, 1 << 40];
        assert_eq!(numbers(&pack(&v)), v);
        assert_eq!(numbers(&[0xFF; 30]), []);
        // A count larger than the data.
        assert_eq!(numbers(&[0xFE, 0xFF, 0x03, 2, 4]), [1, 2]);
        assert_eq!(numbers(&[]), []);
    }

    #[test]
    fn a_stroke_is_drawn_in_steps() {
        let d = dimensions(&[X, Y]);
        let props = Props(vec![
            (prop::PEN_DIMENSIONS, Value::Bytes(&d)),
            (prop::PEN_WIDTH, real(50.0)),
            (prop::PEN_HEIGHT, real(50.0)),
            (prop::PEN_COLOUR, Value::Number(0xFF)),
        ]);
        let pen = Pen::new(&props).unwrap();
        let (mut out, mut b) = (String::new(), Bounds::NONE);
        // 500,300 → 512,297 → 527,299
        let path = pack(&[500, 12, 15, 300, -3, 2]);
        stroke(&mut out, &mut b, &pen, &path, (1.0, 1.0));
        assert_eq!(
            out,
            "<g stroke=\"#ff0000\"><path stroke-width=\"50\" d=\"M500 300L512 297L527 299\"/></g>"
        );
        assert_eq!(b, Bounds(475.0, 272.0, 552.0, 325.0));
        let (b, svg) = finish(b, &out).unwrap();
        assert!(svg.contains("viewBox=\"475 272 77 53\" style=\"width:2.18pt;height:1.5pt\""));
        assert!((b.0 - 13.46).abs() < 0.01);
    }

    #[test]
    fn pressure_changes_the_width_and_a_dot_is_drawn() {
        let d = dimensions(&[X, Y, PRESSURE]);
        let props = Props(vec![
            (prop::PEN_DIMENSIONS, Value::Bytes(&d)),
            (prop::PEN_WIDTH, real(60.0)),
            (prop::PEN_HEIGHT, real(60.0)),
            (prop::PEN_RASTER, Value::Number(9)),
            (prop::PEN_TRANSPARENCY, Value::Number(128)),
        ]);
        let pen = Pen::new(&props).unwrap();
        let (mut out, mut b) = (String::new(), Bounds::NONE);
        let path = pack(&[0, 100, 100, 0, 0, 0, 0, 500, 500]);
        stroke(&mut out, &mut b, &pen, &path, (1.0, 2.0));
        assert_eq!(
            out,
            "<g stroke=\"#000000\" opacity=\"0.5\" style=\"mix-blend-mode:multiply\">\
             <path stroke-width=\"60\" d=\"M0 0L100 0\"/><path stroke-width=\"90\" d=\"M100 0L200 0\"/></g>"
        );
        out.clear();
        stroke(&mut out, &mut b, &pen, &pack(&[5, 5, 0]), (1.0, 1.0));
        assert!(out.contains("d=\"M5 5L5 5\""), "{out}");
    }
}
