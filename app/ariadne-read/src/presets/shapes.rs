//! Photoshop 的自定形状（`.csh`）：名字、范围，和蒙版里那种一条条的路径。

use specular_drawpage::kurbo::{Affine, BezPath, Shape};

use super::{Own, Take, Tile, named};

pub fn read(b: &[u8]) -> Option<Vec<Tile>> {
    let mut t = Take(b.get(4..)?);
    let _version = t.long()?;
    let count = t.long()?;
    let mut out = Vec::new();
    for _ in 0..count {
        let Some(own) = one(&mut t, b.len()) else {
            break;
        };
        out.push(own);
    }
    Some(out)
}

fn one(t: &mut Take<'_>, whole: usize) -> Option<Tile> {
    let name = t.text()?;
    // 凑成四个字节的倍数。
    let odd = (whole - t.0.len()) % 4;
    t.bytes((4 - odd) % 4)?;
    t.long()?;
    let size = t.size()?;
    let mut own = Take(t.bytes(size)?);
    let n = usize::from(own.bytes(1)?[0]);
    own.bytes(n)?;
    let mut side = || own.long().map(|v| f64::from(v.cast_signed()));
    let [top, left, bottom, right] = [side()?, side()?, side()?, side()?];
    let path = outline(own.0);
    let b = path.bounding_box();
    // 有的写成占宽高的几分之几：照写明的宽高拉回来。
    let ratio = (right - left) / (bottom - top);
    let given = b.width() / b.height();
    let fits = |r: f64| (r / ratio).ln().abs();
    let path = if ratio.is_finite() && ratio > 0.0 && fits(given * ratio) < fits(given) {
        Affine::scale_non_uniform(ratio, 1.0) * path
    } else {
        path
    };
    let wide = |a: f64, b: f64| (b - a).abs().round();
    Some(Tile {
        name: named(&name),
        note: format!("{} × {} px", wide(left, right), wide(top, bottom)),
        own: match b.is_zero_area() {
            true => Own::None,
            false => Own::Shape(path),
        },
    })
}

/// 每条 26 个字节：种类，和三个点（进来的把手、点、出去的把手），先竖后横。
fn outline(b: &[u8]) -> BezPath {
    let mut path = BezPath::new();
    type Knot = [(f64, f64); 3];
    let mut knots: Vec<Knot> = Vec::new();
    let mut closed = true;
    let mut end = |knots: &mut Vec<Knot>, closed: bool| {
        if let [first, rest @ ..] = &knots[..]
            && !rest.is_empty()
        {
            path.move_to(first[1]);
            let mut last = first;
            let back = closed.then_some(first);
            for k in rest.iter().chain(back) {
                path.curve_to(last[2], k[0], k[1]);
                last = k;
            }
            if closed {
                path.close_path();
            }
        }
        knots.clear();
    };
    for r in b.as_chunks::<26>().0 {
        match r[1] {
            0 | 3 => {
                end(&mut knots, closed);
                closed = r[1] == 0;
            }
            1 | 2 | 4 | 5 => {
                let part = |i: usize| {
                    let at = 2 + i * 4;
                    let v = i32::from_be_bytes([r[at], r[at + 1], r[at + 2], r[at + 3]]);
                    f64::from(v) / f64::from(1 << 24)
                };
                knots.push([(part(1), part(0)), (part(3), part(2)), (part(5), part(4))]);
            }
            _ => {}
        }
    }
    end(&mut knots, closed);
    path
}
