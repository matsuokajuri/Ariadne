//! Excalidraw scenes (`.excalidraw`): JSON with `"type": "excalidraw"`, its `elements`
//! (deleted ones skipped), `appState.viewBackgroundColor` and `files` (images as data
//! URLs). Elements are drawn cleanly: hachure and cross-hatch fills as a light solid fill,
//! no hand-drawn wobble.

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::Value;
use specular_drawpage::kurbo::{Ellipse, RoundedRect};
use specular_drawpage::{
    Affine, BezPath, Cap, HAlign, Image, ImageDecoder, Join, Op, Paint, Point, Rect, Shape, Stroke,
    VAlign,
};

use crate::{
    Diagram, EMPTY_BOUNDS, Error, MAX_ELEMENTS, colour, faded, grow, heads, page, text_block,
};

/// Whether `d` is an Excalidraw scene: JSON naming `"type": "excalidraw"` near its start.
pub fn is_excalidraw(d: &[u8]) -> bool {
    let h = String::from_utf8_lossy(&d[..d.len().min(1024)]);
    let t = h.trim_start_matches('\u{feff}').trim_start();
    t.starts_with('{')
        && t.split_once("\"type\"")
            .map(|(_, r)| r.trim_start().trim_start_matches(':').trim_start())
            .is_some_and(|r| r.starts_with("\"excalidraw\""))
}

fn f(v: &Value, k: &str, d: f64) -> f64 {
    v.get(k).and_then(Value::as_f64).unwrap_or(d)
}

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

/// The font for Excalidraw's family numbers, drawn cleanly (no hand lettering).
fn family(n: i64) -> &'static str {
    match n {
        3 | 8 => "monospace",
        6 => "Nunito",
        7 => "Lilita One",
        _ => "Helvetica",
    }
}

/// How a line end is drawn: the kind, its length and whether it is filled.
fn head(name: &str) -> Option<(&'static str, f64, bool)> {
    Some(match name {
        // Two strokes of 25 at 20 degrees.
        "arrow" => ("open", 23.5, true),
        "triangle" => ("block", 13.6, true),
        "triangle_outline" => ("block", 13.6, false),
        "dot" | "circle" => ("oval", 13.6, true),
        "circle_outline" => ("oval", 13.6, false),
        "bar" => ("baseDash", 30.0, true),
        "diamond" => ("diamondThin", 21.8, true),
        "diamond_outline" => ("diamondThin", 21.8, false),
        "crowfoot_one" | "cardinality_one" => ("ERone", 18.0, true),
        "crowfoot_many" | "cardinality_many" => ("ERmany", 18.0, true),
        "crowfoot_one_or_many" | "cardinality_one_or_many" => ("ERoneToMany", 18.0, true),
        "cardinality_exactly_one" => ("ERmandOne", 18.0, true),
        "cardinality_zero_or_one" => ("ERzeroToOne", 12.0, true),
        "cardinality_zero_or_many" => ("ERzeroToMany", 12.0, true),
        _ => return None,
    })
}

/// Where a line's own text sits: halfway through its points.
fn halfway(pts: &[Point]) -> Point {
    let n = pts.len();
    if n % 2 == 1 {
        pts[n / 2]
    } else {
        pts[n / 2 - 1].midpoint(pts[n / 2])
    }
}

/// Reads an Excalidraw scene as one page.
pub fn open_excalidraw(d: &[u8], images: Option<ImageDecoder>) -> Result<Diagram, Error> {
    let v: Value =
        serde_json::from_slice(d).map_err(|e| Error::Malformed(format!("not valid JSON: {e}")))?;
    if s(&v, "type") != "excalidraw" {
        return Err(Error::Malformed("not an Excalidraw scene".into()));
    }
    let background = v
        .pointer("/appState/viewBackgroundColor")
        .and_then(Value::as_str)
        .and_then(colour)
        .unwrap_or([255, 255, 255, 255]);
    let files: HashMap<&str, &str> = v
        .get("files")
        .and_then(Value::as_object)
        .map(|m| {
            m.iter()
                .filter_map(|(k, f)| Some((k.as_str(), f.get("dataURL")?.as_str()?)))
                .collect()
        })
        .unwrap_or_default();
    let mut out = Diagram {
        pages: Vec::new(),
        shapes: 0,
        connectors: 0,
        missing_pictures: 0,
        approximated: 0,
    };
    let mut ops = Vec::new();
    let mut bounds = EMPTY_BOUNDS;
    let elements = v
        .get("elements")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let live = |e: &&Value| e.get("isDeleted").and_then(Value::as_bool) != Some(true);
    // Texts that sit on a line, by the line; and the frames, by name.
    let mut on_line: HashMap<&str, &Value> = HashMap::new();
    let mut frames: HashMap<&str, (Rect, f64)> = HashMap::new();
    for e in elements.iter().filter(live) {
        match s(e, "type") {
            "text" if !s(e, "containerId").is_empty() => {
                on_line.insert(s(e, "containerId"), e);
            }
            "frame" | "magicframe" => {
                let (x, y) = (f(e, "x", 0.0), f(e, "y", 0.0));
                let r = Rect::new(x, y, x + f(e, "width", 0.0), y + f(e, "height", 0.0));
                frames.insert(s(e, "id"), (r, f(e, "angle", 0.0)));
            }
            _ => {}
        }
    }
    let mut lines: HashMap<&str, Point> = HashMap::new();
    let mut open = false;
    for e in elements.iter().filter(live).take(MAX_ELEMENTS) {
        // What a frame holds ends at its edge.
        if std::mem::take(&mut open) {
            ops.push(Op::Pop);
        }
        if let Some((r, turn)) = frames.get(s(e, "frameId")) {
            ops.push(Op::PushClip {
                path: Affine::rotate_about(*turn, r.center()) * r.to_path(0.1),
                even_odd: false,
            });
            open = true;
        }
        let (x, y, w, h) = (
            f(e, "x", 0.0),
            f(e, "y", 0.0),
            f(e, "width", 0.0),
            f(e, "height", 0.0),
        );
        let angle = f(e, "angle", 0.0);
        let rot = Affine::rotate_about(angle, (x + w / 2.0, y + h / 2.0));
        let opacity = f(e, "opacity", 100.0) / 100.0;
        let stroke_c = colour(s(e, "strokeColor")).map(|c| faded(c, opacity));
        let fill_c = colour(s(e, "backgroundColor")).map(|c| {
            // Hachure and cross-hatch drawn as a lighter solid.
            let light = if s(e, "fillStyle") == "solid" {
                1.0
            } else {
                0.45
            };
            faded(c, opacity * light)
        });
        let width = f(e, "strokeWidth", 1.0);
        let mut stroke = Stroke::new(width)
            .with_caps(Cap::Round)
            .with_join(Join::Round);
        match s(e, "strokeStyle") {
            "dashed" => {
                stroke = stroke.with_dashes(0.0, [8.0 * width.max(1.0), 6.0 * width.max(1.0)])
            }
            "dotted" => stroke = stroke.with_dashes(0.0, [0.1, 4.0 * width.max(1.0)]),
            _ => {}
        }
        let rounded = !e.get("roundness").is_none_or(Value::is_null);
        let kind = s(e, "type");
        let grow_box = |b: &mut (f64, f64, f64, f64)| {
            for (px, py) in [(x, y), (x + w, y), (x, y + h), (x + w, y + h)] {
                let p = rot * Point::new(px, py);
                grow(b, p.x, p.y);
            }
        };
        match kind {
            "rectangle" | "ellipse" | "diamond" | "frame" | "magicframe" | "embeddable"
            | "iframe" => {
                out.shapes += 1;
                grow_box(&mut bounds);
                let r = Rect::new(x, y, x + w, y + h);
                let path = match kind {
                    "ellipse" => Ellipse::from_rect(r).to_path(0.1),
                    "diamond" => {
                        let at = [
                            (x + w / 2.0, y),
                            (x + w, y + h / 2.0),
                            (x + w / 2.0, y + h),
                            (x, y + h / 2.0),
                        ]
                        .map(Point::from);
                        // Rounded corners take a quarter of each side.
                        let cut = if rounded { 0.25 } else { 0.0 };
                        let mut p = BezPath::new();
                        for k in 0..4 {
                            let (a, b, c) = (at[(k + 3) % 4], at[k], at[(k + 1) % 4]);
                            let (from, to) = (b.lerp(a, cut), b.lerp(c, cut));
                            if k == 0 {
                                p.move_to(from);
                            } else {
                                p.line_to(from);
                            }
                            if rounded {
                                p.quad_to(b, to);
                            }
                        }
                        p.close_path();
                        p
                    }
                    _ if rounded => {
                        RoundedRect::from_rect(r, (w.min(h) * 0.25).min(32.0)).to_path(0.1)
                    }
                    _ => r.to_path(0.1),
                };
                let path = rot * path;
                if let Some(c) = fill_c {
                    ops.push(Op::Fill {
                        path: path.clone(),
                        even_odd: false,
                        paint: Paint::Solid(c),
                    });
                }
                let frame = kind.contains("frame");
                let sc = if frame {
                    Some([187, 187, 187, 255])
                } else {
                    stroke_c
                };
                if let Some(c) = sc {
                    ops.push(Op::Stroke {
                        path,
                        stroke: stroke.clone(),
                        paint: Paint::Solid(c),
                    });
                }
                if frame {
                    let name = e.get("name").and_then(Value::as_str).unwrap_or("Frame");
                    if let Some(t) = text_block(
                        name,
                        (x, y - 20.0, w.max(80.0), 18.0),
                        "Helvetica",
                        12.0,
                        [120, 120, 120, 255],
                        false,
                        false,
                        HAlign::Left,
                        VAlign::Bottom,
                        0.0,
                    ) {
                        ops.push(t);
                    }
                }
                if matches!(kind, "embeddable" | "iframe") {
                    // A page from the web is not fetched: its address stands for it.
                    if let Some(t) = text_block(
                        s(e, "link"),
                        (x + 8.0, y + 8.0, (w - 16.0).max(1.0), (h - 16.0).max(1.0)),
                        "Helvetica",
                        14.0,
                        [120, 120, 120, 255],
                        false,
                        false,
                        HAlign::Centre,
                        VAlign::Middle,
                        angle.to_degrees(),
                    ) {
                        ops.push(t);
                    }
                }
            }
            "line" | "arrow" | "freedraw" => {
                out.connectors += usize::from(kind == "arrow");
                out.shapes += usize::from(kind != "arrow");
                let pts: Vec<Point> = e
                    .get("points")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|p| {
                        let a = p.as_array()?;
                        Some(rot * Point::new(x + a.first()?.as_f64()?, y + a.get(1)?.as_f64()?))
                    })
                    .collect();
                if pts.len() < 2 {
                    continue;
                }
                let mut run = pts.clone();
                let mut ends = Vec::new();
                if let Some(c) = stroke_c {
                    let paint = Paint::Solid(c);
                    for key in ["endArrowhead", "startArrowhead"] {
                        if let Some((name, long, filled)) = head(s(e, key)) {
                            let n = run.len();
                            let piece = (run[n - 1] - run[n - 2]).hypot();
                            let back = heads::draw(
                                &mut ends,
                                &heads::End {
                                    kind: name,
                                    tip: run[n - 1],
                                    from: run[n - 2],
                                    // Not longer than half of the piece it is on.
                                    long: long.min(piece / 2.0),
                                    off: 0.0,
                                    filled,
                                    paint: &paint,
                                    width,
                                },
                            );
                            heads::shorten(&mut run, if name == "open" { 0.0 } else { back });
                        }
                        run.reverse();
                    }
                }
                let mut p = BezPath::new();
                p.move_to(run[0]);
                if kind == "freedraw" {
                    // Smoothly past the points (midpoint quadratics).
                    for i in 1..run.len() - 1 {
                        p.quad_to(run[i], run[i].midpoint(run[i + 1]));
                    }
                    p.line_to(run[run.len() - 1]);
                } else if rounded && run.len() > 2 {
                    // Through the points: a curve whose slope at each is that of its neighbours.
                    for i in 0..run.len() - 1 {
                        let (a, b) = (run[i], run[i + 1]);
                        let before = run[i.saturating_sub(1)];
                        let after = run[(i + 2).min(run.len() - 1)];
                        p.curve_to(a + (b - before) / 6.0, b - (after - a) / 6.0, b);
                    }
                } else {
                    for q in &run[1..] {
                        p.line_to(*q);
                    }
                }
                lines.insert(s(e, "id"), halfway(&pts));
                for q in &pts {
                    grow(&mut bounds, q.x, q.y);
                }
                let closed =
                    kind == "line" && pts.len() > 2 && pts[0].distance(pts[pts.len() - 1]) < 1.0;
                if closed && let Some(c) = fill_c {
                    let mut fp = p.clone();
                    fp.close_path();
                    ops.push(Op::Fill {
                        path: fp,
                        even_odd: false,
                        paint: Paint::Solid(c),
                    });
                }
                let Some(c) = stroke_c else { continue };
                let paint = Paint::Solid(c);
                let st = if kind == "freedraw" {
                    Stroke::new(width * 1.5)
                        .with_caps(Cap::Round)
                        .with_join(Join::Round)
                } else {
                    stroke.clone()
                };
                // The line stops short of the text on it.
                let hole = on_line.get(s(e, "id")).map(|t| {
                    let size = (f(t, "width", 0.0) + 8.0, f(t, "height", 0.0) + 4.0);
                    Rect::from_center_size(halfway(&pts), size)
                });
                if let Some(h) = hole {
                    let mut around = p.bounding_box().union(h).inflate(1e3, 1e3).to_path(0.1);
                    around.extend(h.to_path(0.1));
                    ops.push(Op::PushClip {
                        path: around,
                        even_odd: true,
                    });
                }
                ops.push(Op::Stroke {
                    path: p,
                    stroke: st,
                    paint,
                });
                if hole.is_some() {
                    ops.push(Op::Pop);
                }
                ops.append(&mut ends);
            }
            "text" => {
                grow_box(&mut bounds);
                let align = match s(e, "textAlign") {
                    "center" => HAlign::Centre,
                    "right" => HAlign::Right,
                    _ => HAlign::Left,
                };
                let valign = match s(e, "verticalAlign") {
                    "middle" => VAlign::Middle,
                    "bottom" => VAlign::Bottom,
                    _ => VAlign::Top,
                };
                let text = e
                    .get("text")
                    .or_else(|| e.get("originalText"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let size = f(e, "fontSize", 20.0);
                // On a line: around its middle, wherever the line has gone since.
                let (x, y) = lines
                    .get(s(e, "containerId"))
                    .map_or((x, y), |m| (m.x - w / 2.0, m.y - h / 2.0));
                let fam = family(e.get("fontFamily").and_then(Value::as_i64).unwrap_or(1));
                if let Some(t) = text_block(
                    text,
                    (x, y, w.max(size), h.max(size)),
                    fam,
                    size,
                    stroke_c.unwrap_or([30, 30, 30, 255]),
                    false,
                    false,
                    align,
                    valign,
                    angle.to_degrees(),
                ) {
                    ops.push(t);
                }
            }
            "image" => {
                out.shapes += 1;
                grow_box(&mut bounds);
                let url = files.get(s(e, "fileId")).copied().unwrap_or("");
                match (crate::data_url(url), images.as_ref()) {
                    (Some(b), Some(dec)) => match Image::decode(dec, &b) {
                        Some(img) => {
                            let (iw, ih) = (f64::from(img.width), f64::from(img.height));
                            // The part shown, in the picture's own pixels.
                            let part = e
                                .get("crop")
                                .filter(|c| c.is_object())
                                .map(|c| {
                                    let kx = iw / f(c, "naturalWidth", iw).max(1e-9);
                                    let ky = ih / f(c, "naturalHeight", ih).max(1e-9);
                                    let (cx, cy) = (f(c, "x", 0.0) * kx, f(c, "y", 0.0) * ky);
                                    let (cw, ch) = (f(c, "width", 0.0), f(c, "height", 0.0));
                                    Rect::new(cx, cy, cx + cw * kx, cy + ch * ky)
                                })
                                .filter(|r| r.width() > 0.0 && r.height() > 0.0)
                                .unwrap_or(Rect::new(0.0, 0.0, iw, ih));
                            let sign = |i: usize| {
                                e.get("scale")
                                    .and_then(|v| v.get(i)?.as_f64())
                                    .map_or(1.0, |v| if v < 0.0 { -1.0 } else { 1.0 })
                            };
                            let whole = part == Rect::new(0.0, 0.0, iw, ih);
                            let frame = Rect::new(x, y, x + w, y + h);
                            if !whole {
                                ops.push(Op::PushClip {
                                    path: rot * frame.to_path(0.1),
                                    even_odd: false,
                                });
                            }
                            ops.push(Op::Image {
                                image: Arc::new(img),
                                transform: rot
                                    * Affine::translate(frame.center().to_vec2())
                                    * Affine::scale_non_uniform(
                                        sign(0) * w / part.width(),
                                        sign(1) * h / part.height(),
                                    )
                                    * Affine::translate(-part.center().to_vec2()),
                                opacity: opacity as f32,
                            });
                            if !whole {
                                ops.push(Op::Pop);
                            }
                        }
                        None => out.missing_pictures += 1,
                    },
                    _ => out.missing_pictures += 1,
                }
            }
            _ => {}
        }
    }
    if open {
        ops.push(Op::Pop);
    }
    out.pages
        .push(page("Scene".into(), bounds, ops, background));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scene() {
        let j = br##"{"type":"excalidraw","version":2,"elements":[
          {"type":"rectangle","x":0,"y":0,"width":100,"height":50,"angle":0,"strokeColor":"#1e1e1e","backgroundColor":"#a5d8ff","fillStyle":"solid","strokeWidth":2,"strokeStyle":"solid","roughness":1,"opacity":100,"roundness":{"type":3}},
          {"type":"arrow","x":100,"y":25,"width":100,"height":0,"points":[[0,0],[100,0]],"strokeColor":"#1e1e1e","backgroundColor":"transparent","strokeWidth":2,"opacity":100,"endArrowhead":"arrow"},
          {"type":"text","x":10,"y":10,"width":80,"height":25,"text":"Hello","fontSize":20,"fontFamily":1,"textAlign":"center","verticalAlign":"middle","strokeColor":"#1e1e1e","opacity":100},
          {"type":"ellipse","x":0,"y":0,"width":5,"height":5,"isDeleted":true}],
          "appState":{"viewBackgroundColor":"#ffffff"},"files":{}}"##;
        assert!(is_excalidraw(j));
        let d = open_excalidraw(j, None).unwrap();
        assert_eq!((d.shapes, d.connectors), (1, 1));
        let p = &d.pages[0];
        assert!((p.size.0 - 240.0).abs() < 1e-6, "{:?}", p.size);
        assert!(p.ops.iter().any(|o| matches!(o, Op::Text(_))));
        assert!(!is_excalidraw(b"{\"type\": \"other\"}"));
    }

    fn scene(elements: &str) -> Diagram {
        let j = format!(r#"{{"type":"excalidraw","elements":[{elements}],"files":{{}}}}"#);
        open_excalidraw(j.as_bytes(), None).unwrap()
    }

    #[test]
    fn line_ends() {
        let ops = |end: &str| {
            let d = scene(&format!(
                r##"{{"type":"arrow","points":[[0,0],[100,0]],"strokeColor":"#000000","strokeWidth":1,"endArrowhead":"{end}"}}"##
            ));
            let fills = d.pages[0]
                .ops
                .iter()
                .filter(|o| matches!(o, Op::Fill { .. }))
                .count();
            (fills, d.pages[0].ops.len())
        };
        assert_eq!(ops("triangle"), (1, 3));
        assert_eq!(ops("triangle_outline"), (0, 2));
        assert_eq!(ops("diamond_outline"), (0, 2));
        assert_eq!(ops("crowfoot_many"), (0, 2));
        assert_eq!(ops("nothing"), (0, 1));
    }

    #[test]
    fn frames_cut_and_lines_leave_room_for_their_text() {
        let d = scene(
            r##"{"type":"arrow","id":"a","points":[[0,0],[100,0]],"strokeColor":"#000000","strokeWidth":1},
            {"type":"text","containerId":"a","x":900,"y":900,"width":20,"height":25,"text":"yes","fontSize":20},
            {"type":"frame","id":"f","x":0,"y":50,"width":50,"height":50},
            {"type":"rectangle","frameId":"f","x":20,"y":60,"width":100,"height":10,"strokeColor":"#000000"}"##,
        );
        let clips: Vec<bool> = d.pages[0]
            .ops
            .iter()
            .filter_map(|o| match o {
                Op::PushClip { even_odd, .. } => Some(*even_odd),
                _ => None,
            })
            .collect();
        assert_eq!(clips, [true, false]);
        let pops = d.pages[0].ops.iter().filter(|o| matches!(o, Op::Pop));
        assert_eq!(pops.count(), 2);
        // The text went where the line is.
        let at = d.pages[0].ops.iter().find_map(|o| match o {
            Op::Text(t) => Some(t.transform * Point::new(t.width / 2.0, t.height / 2.0)),
            _ => None,
        });
        assert!((at.unwrap().x - 70.0).abs() < 1e-6, "{at:?}");
    }
}
