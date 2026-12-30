//! 一条条随时间起伏的线：脑电、心电、睡眠的记录（EDF、BDF、BrainVision、PhysioNet），地震台的
//! 记录（MiniSEED、SAC），测井记录（LAS），汽车上的测量记录（MDF 4），膜片钳的记录（ABF），和 DNA 测序的峰图（`.ab1`、`.scf`）。脑电一页十秒，每个导联一行，
//! 和医院里打印出来的一样；峰图一页几行，峰上写着碱基。

mod clamp;
mod edf;
mod leads;
mod mdf;
mod quake;
mod strip;
mod trace;
pub mod well;

use std::sync::Arc;

use specular_core::Source;
use specular_decode::{Result, Session};
use specular_drawpage::Op;
use specular_drawpage::Paint;
use specular_drawpage::kurbo::{BezPath, Join, Stroke};

use crate::page::{Mark, Rgba, Sheet, shifted};
use crate::typeset::{Look, setter};

const INK: Rgba = [30, 34, 42, 255];
const SOFT: Rgba = [118, 124, 136, 255];
const RULE: Rgba = [228, 231, 236, 255];

pub use leads::{brain, described, physio};

/// 看内容就认得出来的。
pub fn is(b: &[u8]) -> bool {
    edf::sniff(b) || is_trace(b) || quake::is(b) || mdf::is(b) || clamp::is(b)
}

fn is_trace(b: &[u8]) -> bool {
    b.starts_with(b"ABIF") || b.starts_with(b".scf")
}

pub fn open(source: &Arc<Source>) -> Result<Arc<dyn Session>> {
    let b = source.bytes();
    match () {
        () if is_trace(b) => trace::open(source),
        () if edf::sniff(b) => edf::open(source),
        () if mdf::is(b) => mdf::open(source),
        () if clamp::is(b) => clamp::open(source),
        () => quake::open(source),
    }
}

/// `x` 是字的左边还是中间。
#[derive(Clone, Copy, PartialEq)]
enum Side {
    Left,
    Middle,
}

/// 写一行字，`y` 是基线；太长的从后面截断。
fn write(sheet: &mut Sheet, text: &str, look: &Look, (x, y): (f32, f32), side: Side, wide: f32) {
    if text.is_empty() {
        return;
    }
    let mut l = setter().plain(text, look);
    if l.width > wide {
        let mut s: Vec<char> = text.chars().collect();
        while l.width > wide && s.len() > 1 {
            let keep = (s.len() as f32 * wide / l.width) as usize;
            s.truncate(keep.min(s.len() - 1).max(1));
            let t: String = s.iter().chain(&['…']).collect();
            l = setter().plain(&t, look);
            if s.len() == 1 {
                break;
            }
        }
    }
    let x = match side {
        Side::Left => x,
        Side::Middle => x - l.width / 2.0,
    };
    sheet.marks.extend(shifted(l.marks, x, y));
}

/// 一条折线。
fn curve(points: impl Iterator<Item = (f32, f32)>, width: f64, color: Rgba) -> Option<Mark> {
    let mut path = BezPath::new();
    for (i, (x, y)) in points.enumerate() {
        let p = (f64::from(x), f64::from(y));
        if i == 0 {
            path.move_to(p);
        } else {
            path.line_to(p);
        }
    }
    (path.elements().len() > 1).then(|| {
        Mark::Op(Op::Stroke {
            path,
            stroke: Stroke::new(width).with_join(Join::Round),
            paint: Paint::Solid(color),
        })
    })
}

#[cfg(test)]
mod tests;
