//! The numbered fills of Visio's Fill dialog: patterns (2–24) and gradients (25–40).

use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI};

use specular_drawpage::kurbo::{Affine, BezPath, Point, Rect, Shape, Stroke, Vec2};
use specular_drawpage::{Op, Paint, Rgba, Stop};

/// A pattern repeats over so many points; it has eight cells.
const TILE: f64 = 7.2;
const CELL: f64 = TILE / 8.0;
/// Most lines and dots drawn for one shape: past it the colours are mixed.
const MAX_MARKS: f64 = 20_000.0;

/// What a pattern is made of, over its background.
enum Marks {
    /// Lines: their angles, how far apart, and how wide.
    Lines(&'static [f64], f64, f64),
    /// Squares of so many cells at these cells of a tile so many cells wide.
    Dots(f64, &'static [(f64, f64)], f64),
}

const LEVEL: f64 = 0.0;
const UPRIGHT: f64 = FRAC_PI_2;
const UP: f64 = -FRAC_PI_4;
const DOWN: f64 = FRAC_PI_4;

/// One cell in four.
const QUARTER: [(f64, f64); 4] = [(0.0, 0.0), (2.0, 1.0), (0.0, 2.0), (2.0, 3.0)];

/// The marks of pattern `n`, and whether its colours change places.
fn marks(n: i64) -> (Marks, bool) {
    use Marks::{Dots, Lines};
    let thin = 0.72;
    let thick = TILE / 4.0;
    let m = match n {
        2 => Lines(&[UP], TILE, thin),
        3 => Lines(&[LEVEL, UPRIGHT], TILE, thin),
        4 => Lines(&[UP, DOWN], TILE, thin),
        5 => Lines(&[DOWN], TILE, thin),
        6 => Lines(&[LEVEL], TILE, thin),
        7 => Lines(&[UPRIGHT], TILE, thin),
        // From here on the same patterns as a spreadsheet's: 6, 12, 50, 75 and 25 per cent…
        8 => Dots(1.0, &[(0.0, 0.0), (4.0, 4.0)], 8.0),
        9 => Dots(1.0, &[(0.0, 0.0), (2.0, 2.0)], 4.0),
        10 => Dots(1.0, &[(0.0, 0.0), (1.0, 1.0)], 2.0),
        11 => return (Dots(1.0, &QUARTER, 4.0), true),
        12 => Dots(1.0, &QUARTER, 4.0),
        // …dark lines, a chequer board, a trellis…
        13 => Lines(&[LEVEL], TILE / 2.0, thick),
        14 => Lines(&[UPRIGHT], TILE / 2.0, thick),
        15 => Lines(&[DOWN], TILE / 2.0, thick),
        16 => Lines(&[UP], TILE / 2.0, thick),
        17 => Dots(2.0, &[(0.0, 0.0), (2.0, 2.0)], 4.0),
        18 => Lines(&[UP, DOWN], TILE / 2.0, thick * 0.8),
        // …and light lines.
        19 => Lines(&[LEVEL], TILE / 2.0, thin),
        20 => Lines(&[UPRIGHT], TILE / 2.0, thin),
        21 => Lines(&[DOWN], TILE / 2.0, thin),
        22 => Lines(&[UP], TILE / 2.0, thin),
        23 => Lines(&[LEVEL, UPRIGHT], TILE / 2.0, thin),
        _ => Lines(&[UP, DOWN], TILE / 2.0, thin),
    };
    (m, false)
}

fn fill(ops: &mut Vec<Op>, path: &BezPath, paint: Paint) {
    ops.push(Op::Fill {
        path: path.clone(),
        even_odd: true,
        paint,
    });
}

fn mix(a: Rgba, b: Rgba) -> Rgba {
    std::array::from_fn(|i| ((u16::from(a[i]) + u16::from(b[i])) / 2) as u8)
}

/// Fills `path` (page points) with pattern `n` (2–24).
pub(crate) fn pattern(ops: &mut Vec<Op>, path: &BezPath, n: i64, fg: Rgba, bg: Rgba) {
    let (marks, swapped) = marks(n);
    let (fg, bg) = if swapped { (bg, fg) } else { (fg, bg) };
    let area = path.bounding_box();
    let count = match &marks {
        Marks::Lines(angles, apart, _) => {
            angles.len() as f64 * (area.width() + area.height()) / apart
        }
        Marks::Dots(_, at, tile) => at.len() as f64 * area.area() / (tile * CELL).powi(2),
    };
    if count.is_nan() || count > MAX_MARKS {
        return fill(ops, path, Paint::Solid(mix(fg, bg)));
    }
    if bg[3] > 0 {
        fill(ops, path, Paint::Solid(bg));
    }
    if fg[3] == 0 {
        return;
    }
    ops.push(Op::PushClip {
        path: path.clone(),
        even_odd: true,
    });
    let paint = Paint::Solid(fg);
    match marks {
        Marks::Lines(angles, apart, width) => {
            let mut lines = BezPath::new();
            for a in angles {
                let along = Vec2::from_angle(*a);
                let across = Vec2::new(-along.y, along.x);
                // Lines at whole steps from the page's corner, so neighbours match.
                let c = area.center();
                let reach = area.width().hypot(area.height()) / 2.0 + width;
                let mid = c.to_vec2().dot(across);
                let (from, to) = ((mid - reach) / apart, (mid + reach) / apart);
                for i in from.ceil() as i64..=to.floor() as i64 {
                    let p = c + across * (i as f64 * apart - mid);
                    lines.move_to(p - along * reach);
                    lines.line_to(p + along * reach);
                }
            }
            ops.push(Op::Stroke {
                path: lines,
                stroke: Stroke::new(width),
                paint,
            });
        }
        Marks::Dots(side, at, tile) => {
            let (side, tile) = (side * CELL, tile * CELL);
            let mut dots = BezPath::new();
            for j in (area.y0 / tile).floor() as i64..=(area.y1 / tile).floor() as i64 {
                for i in (area.x0 / tile).floor() as i64..=(area.x1 / tile).floor() as i64 {
                    for (x, y) in at {
                        let p = Point::new(i as f64 * tile + x * CELL, j as f64 * tile + y * CELL);
                        dots.extend(Rect::from_origin_size(p, (side, side)).path_elements(0.1));
                    }
                }
            }
            ops.push(Op::Fill {
                path: dots,
                even_odd: false,
                paint,
            });
        }
    }
    ops.push(Op::Pop);
}

/// Fills `path` (page points) with gradient `n` (25–40) over the box `bb`, which `mt` maps to
/// the page (its y runs up).
pub(crate) fn gradient(
    ops: &mut Vec<Op>,
    path: &BezPath,
    n: i64,
    (fg, bg): (Rgba, Rgba),
    bb: Rect,
    mt: Affine,
) {
    let stops = |list: &[(f32, Rgba)]| -> Vec<Stop> {
        list.iter()
            .map(|&(offset, color)| Stop { offset, color })
            .collect()
    };
    let there = stops(&[(0.0, fg), (1.0, bg)]);
    let middle = stops(&[(0.0, bg), (0.5, fg), (1.0, bg)]);
    let line = |angle: f64, stops: Vec<Stop>| linear(stops, bb, mt, angle);
    let paint = match n {
        25 => line(0.0, there),
        26 => line(0.0, middle),
        27 => line(PI, there),
        28 => line(-FRAC_PI_2, there),
        29 => line(-FRAC_PI_2, middle),
        30 => line(FRAC_PI_2, there),
        31 => line(-FRAC_PI_4, there),
        32 => line(-3.0 * FRAC_PI_4, there),
        33 => line(FRAC_PI_4, there),
        34 => line(3.0 * FRAC_PI_4, there),
        35 => {
            // Rectangles within each other: from side to side, then the wedges above and below.
            fill(ops, path, line(0.0, middle));
            ops.push(Op::PushClip {
                path: path.clone(),
                even_odd: true,
            });
            let c = bb.center();
            for y in [bb.y0, bb.y1] {
                let mut wedge = BezPath::new();
                wedge.move_to(Point::new(bb.x0, y));
                wedge.line_to(Point::new(bb.x1, y));
                wedge.line_to(c);
                wedge.close_path();
                wedge.apply_affine(mt);
                fill(
                    ops,
                    &wedge,
                    Paint::Linear {
                        start: mt * c,
                        end: mt * Point::new(c.x, y),
                        stops: there.clone(),
                    },
                );
            }
            ops.push(Op::Pop);
            return;
        }
        _ => {
            let c = match n {
                36 => Point::new(bb.x0, bb.y1),
                37 => Point::new(bb.x1, bb.y1),
                38 => Point::new(bb.x0, bb.y0),
                39 => Point::new(bb.x1, bb.y0),
                _ => bb.center(),
            };
            radial(there, bb, mt, c)
        }
    };
    fill(ops, path, paint);
}

/// A gradient over the box `bb` at `angle` (radians, the box's y runs up), which `mt` maps to
/// the page.
pub(crate) fn linear(stops: Vec<Stop>, bb: Rect, mt: Affine, angle: f64) -> Paint {
    let c = bb.center();
    let dir = Vec2::from_angle(angle);
    let half = (bb.width() * dir.x.abs() + bb.height() * dir.y.abs()) / 2.0;
    Paint::Linear {
        start: mt * (c - dir * half),
        end: mt * (c + dir * half),
        stops,
    }
}

/// A round gradient about `c`, reaching half the box's diagonal.
pub(crate) fn radial(stops: Vec<Stop>, bb: Rect, mt: Affine, c: Point) -> Paint {
    let r = (bb.width().hypot(bb.height()) / 2.0).max(1e-9);
    Paint::Radial {
        transform: mt * Affine::translate(c.to_vec2()) * Affine::scale(r),
        stops,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use specular_drawpage::{Page, RenderRequest, render};

    const FG: Rgba = [0, 0, 0, 255];
    const BG: Rgba = [255, 255, 255, 255];

    /// A 72 pt square filled by `f`, one pixel a cell.
    fn draw(f: impl Fn(&mut Vec<Op>, &BezPath, Rect)) -> (Vec<u8>, usize) {
        let bb = Rect::new(0.0, 0.0, 72.0, 72.0);
        let mut page = Page::new("p", (72.0, 72.0));
        f(&mut page.ops, &bb.to_path(0.1), bb);
        let k = 4.0 / CELL;
        let side = 320;
        let req = RenderRequest {
            scale_x: k,
            scale_y: k,
            x: 0,
            y: 0,
            width: side,
            height: side,
        };
        (render(&page, req, &|| false).unwrap(), side as usize)
    }

    fn dark(px: &[u8]) -> f64 {
        px.chunks_exact(4)
            .map(|p| 1.0 - f64::from(p[0]) / 255.0)
            .sum::<f64>()
            / (px.len() / 4) as f64
    }

    #[test]
    fn patterns_are_as_dense_as_they_say() {
        let share = |n| dark(&draw(|ops, path, _| pattern(ops, path, n, FG, BG)).0);
        for (n, want) in [
            (6, 0.1),
            (8, 0.03),
            (9, 0.125),
            (10, 0.5),
            (11, 0.75),
            (12, 0.25),
            (13, 0.5),
            (16, 0.5),
            (17, 0.5),
            (20, 0.2),
        ] {
            let got = share(n);
            assert!((got - want).abs() < 0.03, "{n}: {got}");
        }
        for n in 2..=24 {
            let got = share(n);
            assert!((0.02..0.9).contains(&got), "{n}: {got}");
        }
    }

    #[test]
    fn gradients_run_the_right_way() {
        // The page's y runs down, the shape's up.
        let mt = Affine::new([1.0, 0.0, 0.0, -1.0, 0.0, 72.0]);
        let at = |n: i64, x: usize, y: usize| {
            let (px, w) = draw(|ops, path, bb| gradient(ops, path, n, (FG, BG), bb, mt));
            px[(y * w + x) * 4]
        };
        let (near, mid, far) = (8, 160, 312);
        // Foreground (dark) at: the left, the middle, the top, the top left…
        for (n, x, y) in [
            (25, near, mid),
            (26, mid, near),
            (27, far, mid),
            (28, mid, near),
            (29, near, mid),
            (30, mid, far),
            (31, near, near),
            (32, far, near),
            (33, near, far),
            (34, far, far),
            (35, mid, mid),
            (36, near, near),
            (37, far, near),
            (38, near, far),
            (39, far, far),
            (40, mid, mid),
        ] {
            assert!(at(n, x, y) < 40, "{n}: {}", at(n, x, y));
        }
        assert!(at(35, mid, near) > 200 && at(35, near, mid) > 200);
        assert!(at(26, near, mid) > 200 && at(29, mid, far) > 200);
    }
}
