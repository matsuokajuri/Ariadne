//! Surfer 的网格（`.grd`）：文本的 DSAA，二进制的 DSBB（6 版）和 DSRB（7 版）。
//!
//! 换成 ESRI 的文本网格交给上游的地图：两家只是行的先后相反，一家从下往上写，一家从上往下写。

use std::fmt::Write as _;
use std::sync::Arc;

use specular_core::Source;
use specular_decode::{Format, Result, Session};

/// 最多这么多格。
const MOST: usize = 1 << 28;
/// 6 版里大过这个数的是空的。
const BLANK: f64 = 1.701_41e38;

struct Grid {
    size: [usize; 2],
    /// 左下角那个点在哪里，点和点隔多远。
    from: [f64; 2],
    step: [f64; 2],
    /// 从最下面一行写起；空的是 NaN。
    values: Vec<f32>,
}

pub fn sniff(b: &[u8]) -> bool {
    matches!(b.get(..4), Some(b"DSAA" | b"DSBB" | b"DSRB"))
}

pub fn open(source: &Arc<Source>) -> Result<Arc<dyn Session>> {
    let b = source.bytes();
    let grid = match &b[..4] {
        b"DSAA" => text(b),
        b"DSBB" => old(b),
        _ => tagged(b),
    };
    let g = grid.ok_or_else(crate::broken)?;
    let [w, h] = g.size;
    let mut o = format!(
        "ncols {w}\nnrows {h}\nxllcenter {}\nyllcenter {}\ndx {}\ndy {}\nnodata_value -9999e30\n",
        g.from[0], g.from[1], g.step[0], g.step[1]
    );
    for row in g.values.chunks(w).rev() {
        for v in row {
            match v.is_nan() {
                true => o.push_str("-9999e30 "),
                false => {
                    let _ = write!(o, "{v} ");
                }
            }
        }
        o.push('\n');
    }
    let name = source.path().with_extension("asc");
    let made = Arc::new(Source::from_vec(name, o.into_bytes()));
    crate::registry().open_as(made, Format::EsriAscii)
}

impl Grid {
    /// `lo`、`hi` 是两头的点。
    fn new(size: [usize; 2], lo: [f64; 2], hi: [f64; 2], values: Vec<f32>) -> Option<Grid> {
        let n = size[0].checked_mul(size[1])?;
        if size[0] < 2 || size[1] < 2 || values.len() != n {
            return None;
        }
        let step = [0, 1].map(|k| (hi[k] - lo[k]) / (size[k] - 1) as f64);
        (step.iter().all(|s| s.is_finite() && *s > 0.0)).then_some(Grid {
            size,
            from: lo,
            step,
            values,
        })
    }
}

fn some(v: f64, blank: impl Fn(f64) -> bool) -> f32 {
    if blank(v) { f32::NAN } else { v as f32 }
}

fn text(b: &[u8]) -> Option<Grid> {
    let text = String::from_utf8_lossy(&b[4..]);
    let mut all = text
        .split_whitespace()
        .map(|v| v.replace(',', ".").parse::<f64>().ok());
    let mut next = || all.next().flatten();
    let size = [next()?, next()?].map(|v| v.max(0.0) as usize);
    let (x, y) = ([next()?, next()?], [next()?, next()?]);
    let _heights = [next()?, next()?];
    let n = size[0]
        .checked_mul(size[1])
        .filter(|n| *n <= MOST && *n <= b.len())?;
    let values = (0..n)
        .map(|_| Some(some(next()?, |v| v >= BLANK)))
        .collect::<Option<_>>()?;
    Grid::new(size, [x[0], y[0]], [x[1], y[1]], values)
}

fn double(b: &[u8], at: usize) -> Option<f64> {
    Some(f64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

fn old(b: &[u8]) -> Option<Grid> {
    let short = |at: usize| {
        Some(usize::from(u16::from_le_bytes([
            *b.get(at)?,
            *b.get(at + 1)?,
        ])))
    };
    let size = [short(4)?, short(6)?];
    let at = |i: usize| double(b, 8 + i * 8);
    let n = size[0] * size[1];
    let own = b.get(56..56 + n * 4)?.as_chunks::<4>().0;
    let values = own
        .iter()
        .map(|v| some(f64::from(f32::from_le_bytes(*v)), |v| v >= BLANK));
    Grid::new(size, [at(0)?, at(2)?], [at(1)?, at(3)?], values.collect())
}

/// 7 版：一节一节的，每节前面是种类和长度。
fn tagged(b: &[u8]) -> Option<Grid> {
    let whole = |at: usize| Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?));
    let mut at = 0;
    let mut version = 1;
    // 几列几行、左下角、间隔、空的写成什么。
    type Head = ([usize; 2], [f64; 2], [f64; 2], f64);
    let mut head: Option<Head> = None;
    while let (Some(id), Some(size)) = (whole(at), whole(at + 4)) {
        let own = at + 8;
        let size = size as usize;
        match &id.to_le_bytes() {
            b"DSRB" => version = whole(own)?,
            b"GRID" => {
                let rows = whole(own)? as usize;
                let cols = whole(own + 4)? as usize;
                let v = |i: usize| double(b, own + 8 + i * 8);
                // 左下角、间隔、最低最高、转了几度、空的写成什么。
                head = Some(([cols, rows], [v(0)?, v(1)?], [v(2)?, v(3)?], v(7)?));
            }
            b"DATA" => {
                let (dims, from, step, blank) = head?;
                let n = dims[0].checked_mul(dims[1]).filter(|n| *n <= MOST)?;
                let data = b.get(own..own.checked_add(n.checked_mul(8)?)?)?;
                let gone = |v: f64| if version >= 2 { v == blank } else { v >= blank };
                let values = data.as_chunks::<8>().0.iter();
                let values = values.map(|v| some(f64::from_le_bytes(*v), gone)).collect();
                let hi = [0, 1].map(|k| from[k] + step[k] * (dims[k].max(1) - 1) as f64);
                return Grid::new(dims, from, hi, values);
            }
            _ => {}
        }
        at = own.checked_add(size)?;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_versions() {
        let values = [1.0f64, 2.0, 3.0, 4.0, 5.0, 1.701_41e38];
        let text = "DSAA\r\n3 2\r\n10 30\r\n0 5\r\n1 5\r\n1 2 3\r\n4 5 1.70141e+038\r\n";
        let mut old = b"DSBB\x03\0\x02\0".to_vec();
        for v in [10.0f64, 30.0, 0.0, 5.0, 1.0, 5.0] {
            old.extend(v.to_le_bytes());
        }
        values
            .iter()
            .for_each(|v| old.extend((*v as f32).to_le_bytes()));
        let mut new = b"DSRB\x04\0\0\0\x01\0\0\0GRID".to_vec();
        for v in [72i32, 2, 3] {
            new.extend(v.to_le_bytes());
        }
        for v in [10.0, 0.0, 10.0, 5.0, 1.0, 5.0, 0.0, 1.701_41e38] {
            new.extend(f64::to_le_bytes(v));
        }
        new.extend(b"DATA\x30\0\0\0");
        values.iter().for_each(|v| new.extend(v.to_le_bytes()));
        for b in [text.as_bytes().to_vec(), old, new] {
            assert!(sniff(&b));
            let s = open(&Arc::new(Source::from_vec("a.grd", b.clone()))).unwrap();
            assert_eq!((s.info().width, s.info().height), (3, 2));
            for n in 4..b.len() - 1 {
                let _ = open(&Arc::new(Source::from_vec("a.grd", b[..n].to_vec())));
            }
        }
    }
}
