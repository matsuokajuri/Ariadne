//! The outlines of draw.io's shapes, in a box of `w` by `h` from the origin.

use specular_drawpage::kurbo::{Ellipse, RoundedRect};
use specular_drawpage::{BezPath, Point, Rect, Shape};

use super::style::Style;

/// How a shape is drawn.
#[derive(Default)]
pub(super) struct Figure {
    /// Filled and outlined.
    pub body: BezPath,
    /// Lines over it.
    pub lines: BezPath,
    /// The body has no outline of its own.
    pub bare: bool,
    /// Parts of the body a little darker.
    pub shade: BezPath,
    /// Room a label leaves when it keeps inside the shape: left, top, right, bottom.
    pub margin: [f64; 4],
}

/// Straight lines through `pts`.
fn line(p: &mut BezPath, pts: &[(f64, f64)]) {
    for (i, &q) in pts.iter().enumerate() {
        if i == 0 {
            p.move_to(q);
        } else {
            p.line_to(q);
        }
    }
}

/// A closed polygon, its corners rounded by `r`.
fn polygon(pts: &[(f64, f64)], r: f64) -> BezPath {
    let mut p = BezPath::new();
    let n = pts.len();
    if r <= 0.0 {
        line(&mut p, pts);
        p.close_path();
        return p;
    }
    let near = |a: Point, b: Point| {
        let v = b - a;
        let len = v.hypot().max(1e-9);
        a + v * (r.min(len / 2.0) / len)
    };
    for i in 0..n {
        let [a, b, c] = [i + n - 1, i, i + 1].map(|k| Point::from(pts[k % n]));
        if i == 0 {
            p.move_to(near(b, a));
        } else {
            p.line_to(near(b, a));
        }
        p.quad_to(b, near(b, c));
    }
    p.close_path();
    p
}

/// The local name of a flow chart stencil with a shape of its own here.
fn stencil(name: &str) -> &str {
    let Some(n) = name.strip_prefix("mxgraph.flowchart.") else {
        return name;
    };
    match n {
        "annotation_1" | "annotation_2" => "annotation",
        "card" => "card",
        "collate" => "collate",
        "data" => "parallelogram",
        "database" | "direct_data" => "cylinder3",
        "decision" => "rhombus",
        "delay" => "delay",
        "display" => "display",
        "document" | "document2" => "document",
        "extract_or_measurement" => "up",
        "merge_or_storage" => "down",
        "internal_storage" => "internalStorage",
        "loop_limit" => "loopLimit",
        "manual_input" => "manualInput",
        "manual_operation" => "manualOperation",
        "off-page_reference" => "offPageConnector",
        "on-page_reference" | "start_1" | "start_2" | "sequential_data" => "ellipse",
        "or" => "orEllipse",
        "summing_function" => "sumEllipse",
        "paper_tape" => "tape",
        "predefined_process" => "process",
        "preparation" => "hexagon",
        "process" => "rect",
        "sort" => "sortShape",
        "stored_data" => "dataStorage",
        "terminator" => "terminator",
        _ => name,
    }
}

/// The figure of the shape `name`; `None` for one not known here.
#[allow(clippy::too_many_lines)]
pub(super) fn figure(name: &str, st: &Style, w: f64, h: f64) -> Option<Figure> {
    let mut f = Figure::default();
    let name = stencil(name);
    let round = if st.flag("rounded") {
        st.num("arcSize", 20.0) / 2.0
    } else {
        0.0
    };
    let (cx, cy) = (w / 2.0, h / 2.0);
    // A size that is a share of `of`, or pixels when the style says so.
    let share = |of: f64, part: f64, px: f64, most: f64| {
        if st.flag("fixedSize") {
            st.num("size", px).clamp(0.0, of * most)
        } else {
            of * st.num("size", part).clamp(0.0, most)
        }
    };
    let px = |k: &str, default: f64, most: f64| st.num(k, default).clamp(0.0, most.max(0.0));
    let all = Rect::new(0.0, 0.0, w, h);
    let mut p = BezPath::new();
    match name {
        "label" | "rect" | "rectangle" | "ext" | "mxgraph.basic.rect" => {
            let r = if !st.flag("rounded") {
                0.0
            } else if st.flag("absoluteArcSize") {
                (st.num("arcSize", 20.0) / 2.0).min(cx).min(cy)
            } else {
                w.min(h) * (st.num("arcSize", 15.0) / 100.0).clamp(0.0, 0.5)
            };
            f.body = if r > 0.0 {
                RoundedRect::from_rect(all, r).to_path(0.05)
            } else {
                all.to_path(0.05)
            };
            if st.flag("double") {
                f.lines = all.inset(-(st.num("margin", 2.0) + 1.0)).to_path(0.05);
            }
        }
        "terminator" => {
            f.body = RoundedRect::from_rect(all, w.min(h) / 2.0).to_path(0.05);
        }
        "ellipse" | "doubleEllipse" | "orEllipse" | "sumEllipse" | "lineEllipse" => {
            f.body = Ellipse::from_rect(all).to_path(0.05);
            match name {
                "doubleEllipse" => {
                    let m = st.num("margin", 3.0f64.max(0.0)).min(w.min(h) / 5.0);
                    f.lines = Ellipse::from_rect(all.inset(-m)).to_path(0.05);
                }
                "orEllipse" => {
                    line(&mut f.lines, &[(0.0, cy), (w, cy)]);
                    line(&mut f.lines, &[(cx, 0.0), (cx, h)]);
                }
                "sumEllipse" => {
                    let (a, b) = (w * 0.145, h * 0.145);
                    line(&mut f.lines, &[(a, b), (w - a, h - b)]);
                    line(&mut f.lines, &[(w - a, b), (a, h - b)]);
                }
                "lineEllipse" => line(&mut f.lines, &[(0.0, cy), (w, cy)]),
                _ => {}
            }
        }
        "rhombus" | "sortShape" => {
            f.body = polygon(&[(cx, 0.0), (w, cy), (cx, h), (0.0, cy)], round);
            if name == "sortShape" {
                line(&mut f.lines, &[(0.0, cy), (w, cy)]);
            } else if st.flag("double") {
                let m = 2.0 * st.num("margin", 2.0) + 2.0;
                if w > 2.0 * m && h > 2.0 * m {
                    f.lines = polygon(&[(cx, m), (w - m, cy), (cx, h - m), (m, cy)], 0.0);
                }
            }
        }
        "triangle" => f.body = polygon(&[(0.0, 0.0), (w, cy), (0.0, h)], round),
        "up" => f.body = polygon(&[(cx, 0.0), (w, h), (0.0, h)], round),
        "down" => f.body = polygon(&[(0.0, 0.0), (w, 0.0), (cx, h)], round),
        "hexagon" => {
            let s = share(w, 0.25, 20.0, 0.5);
            f.body = polygon(
                &[
                    (s, 0.0),
                    (w - s, 0.0),
                    (w, cy),
                    (w - s, h),
                    (s, h),
                    (0.0, cy),
                ],
                round,
            );
        }
        "parallelogram" => {
            let s = share(w, 0.2, 20.0, 1.0);
            f.body = polygon(&[(0.0, h), (s, 0.0), (w, 0.0), (w - s, h)], round);
        }
        "trapezoid" => {
            let s = share(w, 0.2, 20.0, 0.5);
            f.body = polygon(&[(0.0, h), (s, 0.0), (w - s, 0.0), (w, h)], round);
        }
        "manualOperation" => {
            let s = w * 0.2;
            f.body = polygon(&[(0.0, 0.0), (w, 0.0), (w - s, h), (s, h)], round);
        }
        "step" => {
            let s = share(w, 0.2, 20.0, 1.0);
            f.body = polygon(
                &[
                    (0.0, 0.0),
                    (w - s, 0.0),
                    (w, cy),
                    (w - s, h),
                    (0.0, h),
                    (s, cy),
                ],
                round,
            );
        }
        "process" | "process2" | "process3" => {
            f.body = if round > 0.0 {
                RoundedRect::from_rect(all, w.min(h) * 0.15).to_path(0.05)
            } else {
                all.to_path(0.05)
            };
            let s = share(w, 0.1, 10.0, 0.5);
            line(&mut f.lines, &[(s, 0.0), (s, h)]);
            line(&mut f.lines, &[(w - s, 0.0), (w - s, h)]);
            f.margin = [s, 0.0, s, 0.0];
        }
        "card" => {
            let s = px("size", 30.0, w.min(h));
            f.body = polygon(&[(s, 0.0), (w, 0.0), (w, h), (0.0, h), (0.0, s)], round);
        }
        "note" | "note2" => {
            let s = px("size", 30.0, w.min(h));
            f.body = polygon(&[(0.0, 0.0), (w - s, 0.0), (w, s), (w, h), (0.0, h)], 0.0);
            let fold = [(w - s, 0.0), (w - s, s), (w, s)];
            line(&mut f.lines, &fold);
            f.shade = polygon(&fold, 0.0);
            f.margin[1] = s;
        }
        "document" => {
            let d = h * st.num("size", 0.3).clamp(0.0, 1.0);
            line(&mut p, &[(0.0, 0.0), (w, 0.0), (w, h - d / 2.0)]);
            p.quad_to((w * 0.75, h - d * 1.4), (cx, h - d / 2.0));
            p.quad_to((w / 4.0, h + d * 0.4), (0.0, h - d / 2.0));
            p.close_path();
            f.body = p;
            f.margin[3] = d;
        }
        "tape" => {
            let d = h * st.num("size", 0.4).clamp(0.0, 1.0);
            p.move_to((0.0, d / 2.0));
            p.quad_to((w / 4.0, d * 1.4), (cx, d / 2.0));
            p.quad_to((w * 0.75, -d * 0.4), (w, d / 2.0));
            p.line_to((w, h - d / 2.0));
            p.quad_to((w * 0.75, h - d * 1.4), (cx, h - d / 2.0));
            p.quad_to((w / 4.0, h + d * 0.4), (0.0, h - d / 2.0));
            p.close_path();
            f.body = p;
            f.margin = [0.0, d, 0.0, d];
        }
        "cylinder" | "cylinder2" | "cylinder3" | "datastore" => {
            // The height of the lid's half; four thirds of it bend a curve that high.
            let e = match name {
                "cylinder3" => px("size", 15.0, h / 2.0),
                "datastore" => (h / 8.0).round().min(cy),
                _ => (h / 5.0).round().min(40.0) * 0.75,
            };
            let k = e * 4.0 / 3.0;
            p.move_to((0.0, e));
            p.curve_to((0.0, e - k), (w, e - k), (w, e));
            p.line_to((w, h - e));
            p.curve_to((w, h - e + k), (0.0, h - e + k), (0.0, h - e));
            p.close_path();
            f.body = p;
            let rings = if name == "datastore" { 3 } else { 1 };
            for i in 0..rings {
                let y = e + f64::from(i) * e / 2.0;
                f.lines.move_to((0.0, y));
                f.lines.curve_to((0.0, y + k), (w, y + k), (w, y));
            }
            if name == "cylinder3" && st.off("lid") {
                f.lines = BezPath::new();
            }
            f.margin[1] = 2.0 * e;
        }
        "cube" => {
            let s = px("size", 20.0, w.min(h));
            f.body = polygon(
                &[
                    (0.0, 0.0),
                    (w - s, 0.0),
                    (w, s),
                    (w, h),
                    (s, h),
                    (0.0, h - s),
                ],
                0.0,
            );
            line(&mut f.lines, &[(s, h), (s, s), (0.0, 0.0)]);
            line(&mut f.lines, &[(s, s), (w, s)]);
            f.shade = polygon(&[(0.0, 0.0), (s, s), (s, h), (0.0, h - s)], 0.0);
            f.margin = [s, s, 0.0, 0.0];
        }
        "isoCube" | "isoCube2" => {
            let s = h / 4.0;
            f.body = polygon(
                &[
                    (cx, 0.0),
                    (w, s),
                    (w, h - s),
                    (cx, h),
                    (0.0, h - s),
                    (0.0, s),
                ],
                0.0,
            );
            line(&mut f.lines, &[(0.0, s), (cx, 2.0 * s), (w, s)]);
            line(&mut f.lines, &[(cx, 2.0 * s), (cx, h)]);
        }
        "internalStorage" => {
            f.body = all.to_path(0.05);
            let (dx, dy) = (px("dx", 20.0, w), px("dy", 20.0, h));
            line(&mut f.lines, &[(0.0, dy), (w, dy)]);
            line(&mut f.lines, &[(dx, 0.0), (dx, h)]);
            f.margin = [dx, dy, 0.0, 0.0];
        }
        "delay" => {
            let d = w.min(cy);
            line(&mut p, &[(0.0, 0.0), (w - d, 0.0)]);
            p.quad_to((w, 0.0), (w, cy));
            p.quad_to((w, h), (w - d, h));
            p.line_to((0.0, h));
            p.close_path();
            f.body = p;
        }
        "display" => {
            let d = w.min(cy);
            let s = (st.num("size", 0.25).max(0.0) * w).min(w - d);
            line(&mut p, &[(0.0, cy), (s, 0.0), (w - d, 0.0)]);
            p.quad_to((w, 0.0), (w, cy));
            p.quad_to((w, h), (w - d, h));
            p.line_to((s, h));
            p.close_path();
            f.body = p;
        }
        "or" | "xor" => {
            p.move_to((0.0, 0.0));
            p.quad_to((w, 0.0), (w, cy));
            p.quad_to((w, h), (0.0, h));
            if name == "xor" {
                p.quad_to((cx, cy), (0.0, 0.0));
            }
            p.close_path();
            f.body = p;
        }
        "dataStorage" => {
            let s = share(w, 0.1, 20.0, 1.0);
            line(&mut p, &[(s, 0.0), (w, 0.0)]);
            p.quad_to((w - s * 2.0, cy), (w, h));
            p.line_to((s, h));
            p.quad_to((-s, cy), (s, 0.0));
            p.close_path();
            f.body = p;
        }
        "manualInput" => {
            let s = px("size", 30.0, h);
            f.body = polygon(&[(0.0, h), (0.0, s), (w, 0.0), (w, h)], round);
        }
        "loopLimit" => {
            let s = px("size", 20.0, cx.min(h));
            f.body = polygon(
                &[
                    (s, 0.0),
                    (w - s, 0.0),
                    (w, s * 0.8),
                    (w, h),
                    (0.0, h),
                    (0.0, s * 0.8),
                ],
                round,
            );
        }
        "offPageConnector" => {
            let s = h * st.num("size", 0.375).clamp(0.0, 1.0);
            f.body = polygon(
                &[(0.0, 0.0), (w, 0.0), (w, h - s), (cx, h), (0.0, h - s)],
                round,
            );
        }
        "collate" => {
            f.body = polygon(&[(0.0, 0.0), (w, 0.0), (0.0, h), (w, h)], 0.0);
        }
        "callout" => {
            let s = px("size", 30.0, h);
            let base = st.num("base", 20.0).clamp(0.0, w);
            let dx = w * st.num("position", 0.5).clamp(0.0, 1.0);
            let tip = w * st.num("position2", 0.5).clamp(0.0, 1.0);
            f.body = polygon(
                &[
                    (0.0, 0.0),
                    (w, 0.0),
                    (w, h - s),
                    ((dx + base).min(w), h - s),
                    (tip, h),
                    (dx, h - s),
                    (0.0, h - s),
                ],
                round,
            );
            f.margin[3] = s;
        }
        "singleArrow" | "doubleArrow" => {
            let half = h * st.num("arrowWidth", 0.3).clamp(0.0, 1.0) / 2.0;
            let long = w * st.num("arrowSize", 0.2).clamp(0.0, 1.0);
            let (t, b, r) = (cy - half, cy + half, w - long);
            let head = [(r, t), (r, 0.0), (w, cy), (r, h), (r, b)];
            let mut pts = if name == "singleArrow" {
                vec![(0.0, t)]
            } else {
                vec![(long, h), (0.0, cy), (long, 0.0), (long, t)]
            };
            pts.extend(head);
            pts.push(if name == "singleArrow" {
                (0.0, b)
            } else {
                (long, b)
            });
            f.body = polygon(&pts, 0.0);
        }
        "cross" => {
            let s = w.min(h) * st.num("size", 0.2).clamp(0.0, 1.0) / 2.0;
            let (l, r, t, b) = (cx - s, cx + s, cy - s, cy + s);
            f.body = polygon(
                &[
                    (0.0, t),
                    (l, t),
                    (l, 0.0),
                    (r, 0.0),
                    (r, t),
                    (w, t),
                    (w, b),
                    (r, b),
                    (r, h),
                    (l, h),
                    (l, b),
                    (0.0, b),
                ],
                round,
            );
        }
        "corner" => {
            let (dx, dy) = (px("dx", 20.0, w), px("dy", 20.0, h));
            f.body = polygon(
                &[(0.0, 0.0), (w, 0.0), (w, dy), (dx, dy), (dx, h), (0.0, h)],
                round,
            );
        }
        "tee" => {
            let (dx, dy) = (px("dx", 20.0, w) / 2.0, px("dy", 20.0, h));
            f.body = polygon(
                &[
                    (0.0, 0.0),
                    (w, 0.0),
                    (w, dy),
                    (cx + dx, dy),
                    (cx + dx, h),
                    (cx - dx, h),
                    (cx - dx, dy),
                    (0.0, dy),
                ],
                round,
            );
        }
        "crossbar" => {
            line(&mut f.lines, &[(0.0, 0.0), (0.0, h)]);
            line(&mut f.lines, &[(w, 0.0), (w, h)]);
            line(&mut f.lines, &[(0.0, cy), (w, cy)]);
        }
        "line" => line(&mut f.lines, &[(0.0, cy), (w, cy)]),
        "annotation" => {
            let s = w.min(h) / 4.0;
            line(&mut f.lines, &[(s, 0.0), (0.0, 0.0), (0.0, h), (s, h)]);
        }
        "curlyBracket" => {
            let s = w * st.num("size", 0.5).clamp(0.0, 1.0);
            let r = if round > 0.0 {
                round.min(s).min(w - s).min(h / 4.0)
            } else {
                0.0
            };
            f.lines.move_to((w, 0.0));
            f.lines.line_to((s + r, 0.0));
            f.lines.quad_to((s, 0.0), (s, r));
            f.lines.line_to((s, cy - r));
            f.lines.quad_to((s, cy), (s - r, cy));
            f.lines.line_to((0.0, cy));
            f.lines.move_to((s - r, cy));
            f.lines.quad_to((s, cy), (s, cy + r));
            f.lines.line_to((s, h - r));
            f.lines.quad_to((s, h), (s + r, h));
            f.lines.line_to((w, h));
        }
        "umlActor" => {
            f.body = Ellipse::from_rect(Rect::new(w / 4.0, 0.0, w * 0.75, h / 4.0)).to_path(0.05);
            let (arms, hips) = (h / 3.0, h * 2.0 / 3.0);
            line(&mut f.lines, &[(cx, h / 4.0), (cx, hips), (0.0, h)]);
            line(&mut f.lines, &[(cx, hips), (w, h)]);
            line(&mut f.lines, &[(0.0, arms), (w, arms)]);
        }
        "actor" => {
            let q = w / 3.0;
            p.move_to((0.0, h));
            p.curve_to((0.0, h * 0.6), (0.0, h * 0.4), (cx, h * 0.4));
            p.curve_to((cx - q, h * 0.4), (cx - q, 0.0), (cx, 0.0));
            p.curve_to((cx + q, 0.0), (cx + q, h * 0.4), (cx, h * 0.4));
            p.curve_to((w, h * 0.4), (w, h * 0.6), (w, h));
            p.close_path();
            f.body = p;
        }
        "cloud" => {
            let at = |x: f64, y: f64| (w * x, h * y);
            p.move_to(at(0.25, 0.25));
            p.curve_to(at(0.05, 0.25), at(0.0, 0.5), at(0.16, 0.55));
            p.curve_to(at(0.0, 0.66), at(0.18, 0.9), at(0.31, 0.8));
            p.curve_to(at(0.4, 1.0), at(0.7, 1.0), at(0.8, 0.8));
            p.curve_to(at(1.0, 0.8), at(1.0, 0.6), at(0.875, 0.5));
            p.curve_to(at(1.0, 0.3), at(0.8, 0.1), at(0.625, 0.2));
            p.curve_to(at(0.5, 0.05), at(0.3, 0.05), at(0.25, 0.25));
            p.close_path();
            f.body = p;
        }
        "folder" => {
            let (tw, th) = (px("tabWidth", 60.0, w), px("tabHeight", 20.0, h));
            let left = st.get("tabPosition") == Some("left");
            f.body = if left {
                polygon(
                    &[(0.0, 0.0), (tw, 0.0), (tw, th), (w, th), (w, h), (0.0, h)],
                    round,
                )
            } else {
                polygon(
                    &[
                        (w - tw, 0.0),
                        (w, 0.0),
                        (w, h),
                        (0.0, h),
                        (0.0, th),
                        (w - tw, th),
                    ],
                    round,
                )
            };
            line(&mut f.lines, &[(0.0, th), (w, th)]);
            f.margin[1] = th;
        }
        "module" | "component" => {
            let (dw, dh) = if name == "module" {
                (20.0, 10.0)
            } else {
                (32.0, 12.0)
            };
            let (jw, jh) = (px("jettyWidth", dw, w), px("jettyHeight", dh, h));
            let x = jw / 2.0;
            f.body = Rect::new(x, 0.0, w, h).to_path(0.05);
            for y in [0.3 * h - jh / 2.0, 0.7 * h - jh / 2.0] {
                let jetty = Rect::new(0.0, y, jw, y + jh).to_path(0.05);
                f.body.extend(jetty.clone());
                f.lines.extend(jetty);
            }
            f.margin[0] = jw;
        }
        "umlFrame" => {
            let (tw, th) = (px("width", 60.0, w), px("height", 30.0, h));
            f.body = polygon(
                &[
                    (0.0, 0.0),
                    (tw, 0.0),
                    (tw, th / 2.0),
                    (tw * 0.85, th),
                    (0.0, th),
                ],
                0.0,
            );
            f.lines = all.to_path(0.05);
        }
        "umlLifeline" => {
            let s = px("size", 40.0, h);
            f.body = Rect::new(0.0, 0.0, w, s).to_path(0.05);
            // Dashes of the line down.
            let mut y = s;
            while y < h && f.lines.elements().len() < 20_000 {
                line(&mut f.lines, &[(cx, y), (cx, (y + 6.0).min(h))]);
                y += 12.0;
            }
            f.margin[3] = h - s;
        }
        "umlDestroy" => {
            line(&mut f.lines, &[(0.0, 0.0), (w, h)]);
            line(&mut f.lines, &[(w, 0.0), (0.0, h)]);
        }
        "umlEntity" => {
            f.body = Ellipse::from_rect(all).to_path(0.05);
            line(&mut f.lines, &[(w / 8.0, h), (w * 7.0 / 8.0, h)]);
        }
        "umlBoundary" => {
            f.body = Ellipse::from_rect(Rect::new(w / 6.0, 0.0, w, h)).to_path(0.05);
            line(&mut f.lines, &[(0.0, h / 4.0), (0.0, h * 0.75)]);
            line(&mut f.lines, &[(0.0, cy), (w / 6.0, cy)]);
        }
        "umlControl" => {
            f.body = Ellipse::from_rect(Rect::new(0.0, h / 8.0, w, h)).to_path(0.05);
            let (x, y) = (w * 3.0 / 8.0, h / 8.0);
            line(
                &mut f.lines,
                &[(w * 0.625, 0.0), (x, y), (w * 0.625, 2.0 * y)],
            );
        }
        "partialRectangle" | "tableRow" => {
            f.body = all.to_path(0.05);
            f.bare = true;
            for (key, a, b) in [
                ("top", (0.0, 0.0), (w, 0.0)),
                ("right", (w, 0.0), (w, h)),
                ("bottom", (w, h), (0.0, h)),
                ("left", (0.0, h), (0.0, 0.0)),
            ] {
                if !st.off(key) && name != "tableRow" {
                    line(&mut f.lines, &[a, b]);
                }
            }
        }
        "table" | "swimlane" => {
            // Only the title is filled; the lane under it is clear unless it has a colour.
            let up = !st.off("horizontal");
            let head = st
                .num("startSize", if name == "table" { 0.0 } else { 40.0 })
                .clamp(0.0, if up { h } else { w });
            let r = if round > 0.0 {
                (w.min(h) * st.num("arcSize", 15.0) / 100.0).min(head)
            } else {
                0.0
            };
            let frame = if r > 0.0 {
                RoundedRect::from_rect(all, r).to_path(0.05)
            } else {
                all.to_path(0.05)
            };
            let title = if up {
                Rect::new(0.0, 0.0, w, head)
            } else {
                Rect::new(0.0, 0.0, head, h)
            };
            f.bare = true;
            f.body = if r > 0.0 {
                let radii = if up {
                    (r, r, 0.0, 0.0)
                } else {
                    (r, 0.0, 0.0, r)
                };
                RoundedRect::from_rect(title, radii).to_path(0.05)
            } else {
                title.to_path(0.05)
            };
            if !st.off("swimlaneBody") {
                f.lines = frame;
                if head > 0.0 && !st.off("swimlaneLine") && !st.off("swimlaneHead") {
                    let b = if up { (w, head) } else { (head, h) };
                    let a = if up { (0.0, head) } else { (head, 0.0) };
                    line(&mut f.lines, &[a, b]);
                }
            } else if !st.off("swimlaneHead") {
                f.lines = f.body.clone();
            }
        }
        _ => return None,
    }
    Some(f)
}

/// The corners of the border lines join to, for a perimeter that is not the box itself.
pub(super) fn border(perimeter: &str, st: &Style, w: f64, h: f64) -> Option<Vec<Point>> {
    let shape = match perimeter {
        "rhombusPerimeter" => "rhombus",
        "trianglePerimeter" => "triangle",
        "hexagonPerimeter" | "hexagonPerimeter2" => "hexagon",
        "parallelogramPerimeter" => "parallelogram",
        "trapezoidPerimeter" => "trapezoid",
        "stepPerimeter" => "step",
        _ => return None,
    };
    let mut pts = Vec::new();
    // Rounded corners do not count.
    let plain: String = ["size", "fixedSize"]
        .iter()
        .filter_map(|k| Some(format!("{k}={};", st.get(k)?)))
        .collect();
    let f = figure(shape, &Style::parse(&plain, false), w, h)?;
    for e in f.body.elements() {
        if let Some(q) = e.end_point() {
            pts.push(q);
        }
    }
    Some(pts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(name: &str, style: &str) -> Figure {
        figure(name, &Style::parse(style, false), 100.0, 60.0).unwrap()
    }

    #[test]
    fn known_shapes_stay_in_their_box() {
        for name in "label terminator ellipse doubleEllipse orEllipse sumEllipse rhombus sortShape \
                     triangle hexagon parallelogram trapezoid step process card note document tape \
                     cylinder cylinder3 datastore cube isoCube internalStorage delay display or \
                     dataStorage manualInput loopLimit offPageConnector collate callout \
                     singleArrow doubleArrow cross corner tee crossbar line curlyBracket umlActor \
                     actor cloud folder module component umlFrame umlLifeline umlDestroy umlEntity \
                     umlBoundary umlControl partialRectangle table swimlane"
            .split_whitespace()
        {
            for style in [
                "",
                "rounded=1;",
                "size=900;",
                "fixedSize=1;",
                "horizontal=0;",
            ] {
                let f = of(name, style);
                let mut all = f.body.clone();
                all.extend(f.lines);
                let b = all.bounding_box();
                assert!(
                    b.x0 > -2.0 && b.y0 > -2.0 && b.x1 < 102.0 && b.y1 < 62.0,
                    "{name} {style} {b:?}"
                );
                assert!(
                    b.width() > 40.0 || b.height() > 20.0,
                    "{name} {style} {b:?}"
                );
            }
        }
        assert!(figure("mxgraph.aws4.ec2", &Style::parse("", false), 9.0, 9.0).is_none());
    }

    #[test]
    fn sizes() {
        let xs = |f: &Figure| -> Vec<f64> {
            f.body
                .elements()
                .iter()
                .filter_map(|e| e.end_point())
                .map(|p| p.x)
                .collect()
        };
        assert_eq!(xs(&of("parallelogram", "")), [0.0, 20.0, 100.0, 80.0]);
        assert_eq!(
            xs(&of("parallelogram", "fixedSize=1;size=5")),
            [0.0, 5.0, 100.0, 95.0]
        );
        assert_eq!(
            xs(&of("mxgraph.flowchart.data", "")),
            [0.0, 20.0, 100.0, 80.0]
        );
    }

    #[test]
    fn a_lane_fills_only_its_title() {
        let f = of("swimlane", "startSize=20;");
        assert_eq!(f.body.bounding_box(), Rect::new(0.0, 0.0, 100.0, 20.0));
        let f = of("swimlane", "startSize=20;horizontal=0;");
        assert_eq!(f.body.bounding_box(), Rect::new(0.0, 0.0, 20.0, 60.0));
        assert!(f.bare);
    }

    #[test]
    fn borders() {
        let st = Style::parse("", false);
        let b = border("rhombusPerimeter", &st, 10.0, 10.0).unwrap();
        assert_eq!(b.len(), 4);
        assert!(border("rectanglePerimeter", &st, 10.0, 10.0).is_none());
    }
}
