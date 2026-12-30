use super::*;

const PLAIN: &str = r##"<mxfile><diagram name="One"><mxGraphModel><root>
<mxCell id="0"/><mxCell id="1" parent="0"/>
<mxCell id="a" value="Start" style="rounded=1;fillColor=#dae8fc;" vertex="1" parent="1"><mxGeometry x="10" y="10" width="80" height="40" as="geometry"/></mxCell>
<mxCell id="b" value="&lt;b&gt;End&lt;/b&gt;" style="ellipse;html=1;" vertex="1" parent="1"><mxGeometry x="200" y="10" width="80" height="40" as="geometry"/></mxCell>
<mxCell id="e" style="endArrow=classic;" edge="1" parent="1" source="a" target="b"><mxGeometry relative="1" as="geometry"/></mxCell>
</root></mxGraphModel></diagram></mxfile>"##;

/// A page of the cells `inner` on one layer, a frame from (0, 0) around them.
fn read(inner: &str) -> Diagram {
    let frame = r#"<mxCell id="f" style="fillColor=none;" vertex="1" parent="1"><mxGeometry width="1000" height="1000" as="geometry"/></mxCell>"#;
    let x = format!(
        r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>{frame}{inner}</root></mxGraphModel>"#
    );
    open_drawio(x.as_bytes(), None).unwrap()
}

fn vertex(id: &str, value: &str, style: &str, r: [i32; 4]) -> String {
    let [x, y, w, h] = r;
    format!(
        r#"<mxCell id="{id}" value="{value}" style="{style}" vertex="1" parent="1"><mxGeometry x="{x}" y="{y}" width="{w}" height="{h}" as="geometry"/></mxCell>"#
    )
}

/// The texts of the first page: what they say, and their middle in the drawing's own places.
fn texts(d: &Diagram) -> Vec<(String, Point)> {
    d.pages[0]
        .ops
        .iter()
        .filter_map(|o| match o {
            Op::Text(t) => {
                let s: Vec<String> = t
                    .paragraphs
                    .iter()
                    .map(|p| p.runs.iter().map(|r| r.text.as_str()).collect())
                    .collect();
                let c = t.transform * t.extent()?.center();
                let m = crate::MARGIN;
                Some((
                    s.join("\n"),
                    Point::new((c.x - m).round(), (c.y - m).round()),
                ))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn plain_diagram() {
    assert!(is_drawio(PLAIN.as_bytes()));
    let d = open_drawio(PLAIN.as_bytes(), None).unwrap();
    assert_eq!(d.pages.len(), 1);
    assert_eq!((d.shapes, d.connectors), (2, 1));
    let p = &d.pages[0];
    assert_eq!(p.name, "One");
    assert!((p.size.0 - (270.0 + 40.0)).abs() < 1e-6, "{:?}", p.size);
    assert_eq!(texts(&d).len(), 2);
}

/// Labels kept as cells of their own sit on the line, on one line of text.
#[test]
fn labels_on_lines() {
    let edge = r#"<mxCell id="e" style="html=1;" edge="1" parent="1"><mxGeometry relative="1" as="geometry"><mxPoint x="100" y="100" as="sourcePoint"/><mxPoint x="300" y="100" as="targetPoint"/></mxGeometry></mxCell>"#;
    let label = |x: &str, y: &str, offset: &str| {
        format!(
            r#"{edge}<mxCell id="l" value="是的" style="edgeLabel;html=1;align=center;verticalAlign=middle;" vertex="1" connectable="0" parent="e"><mxGeometry x="{x}" y="{y}" relative="1" as="geometry"><mxPoint {offset} as="offset"/></mxGeometry></mxCell>"#
        )
    };
    let at = |x: &str, y: &str, o: &str| texts(&read(&label(x, y, o)));
    assert_eq!(
        at("0", "0", ""),
        [("是的".into(), Point::new(200.0, 100.0))]
    );
    assert_eq!(at("-0.5", "0", "")[0].1, Point::new(150.0, 100.0));
    // Off the line, to the side its second number says; then the set offset.
    assert_eq!(at("0", "20", "")[0].1, Point::new(200.0, 80.0));
    assert_eq!(
        at("1", "0", r#"x="5" y="7""#)[0].1,
        Point::new(305.0, 107.0)
    );
    let d = read(&label("0", "0", ""));
    assert_eq!((d.shapes, d.connectors), (1, 1));
    // White under the text, so the line does not run through it.
    let i = d.pages[0]
        .ops
        .iter()
        .position(|o| matches!(o, Op::Text(_)))
        .unwrap();
    assert!(matches!(
        &d.pages[0].ops[i - 1],
        Op::Fill {
            paint: Paint::Solid([255, 255, 255, 255]),
            ..
        }
    ));
}

#[test]
fn hidden_layers_and_folded_groups() {
    let d = read(
        r#"<mxCell id="L" value="layer" parent="0" visible="0"/>
<mxCell id="h" value="hidden" vertex="1" parent="L"><mxGeometry width="50" height="20" as="geometry"/></mxCell>
<mxCell id="g" value="folded" vertex="1" collapsed="1" parent="1"><mxGeometry x="100" y="100" width="50" height="20" as="geometry"/></mxCell>
<mxCell id="k" value="inside" vertex="1" parent="g"><mxGeometry width="50" height="20" as="geometry"/></mxCell>
<mxCell id="z" value="seen" vertex="1" parent="1"><mxGeometry x="300" y="100" width="50" height="20" as="geometry"/></mxCell>
<mxCell id="e1" value="gone" edge="1" parent="1" source="h" target="z"><mxGeometry relative="1" as="geometry"/></mxCell>
<mxCell id="e2" value="kept" edge="1" parent="1" source="k" target="z"><mxGeometry relative="1" as="geometry"/></mxCell>"#,
    );
    let t: Vec<String> = texts(&d).into_iter().map(|t| t.0).collect();
    assert_eq!(t, ["folded", "seen", "kept"]);
    assert_eq!(d.connectors, 1);
    // The line of the folded shape starts at the group.
    assert_eq!(texts(&d)[2].1.x, 225.0);
}

#[test]
fn a_shape_on_a_layer_that_comes_first_lies_below() {
    let d = read(
        r#"<mxCell id="2" parent="0"/>
<mxCell id="top" value="top" vertex="1" parent="2"><mxGeometry width="50" height="20" as="geometry"/></mxCell>
<mxCell id="low" value="low" vertex="1" parent="1"><mxGeometry width="50" height="20" as="geometry"/></mxCell>"#,
    );
    let t: Vec<String> = texts(&d).into_iter().map(|t| t.0).collect();
    assert_eq!(t, ["low", "top"]);
}

#[test]
fn label_places() {
    // Spacing, sides, a lane's upright title, and values named in the label.
    let d = read(
        &(vertex(
            "a",
            "ab",
            "align=left;verticalAlign=top;spacingLeft=20;spacingTop=10;",
            [100, 100, 200, 100],
        ) + &vertex(
            "b",
            "below",
            "verticalLabelPosition=bottom;verticalAlign=top;",
            [400, 100, 50, 50],
        ) + &vertex("c", "lane", "swimlane;horizontal=0;", [500, 100, 200, 100])
            + r#"<UserObject id="u" label="%who%: 50% %page%" who="Ann" placeholders="1"><mxCell vertex="1" parent="1"><mxGeometry x="100" y="300" width="100" height="20" as="geometry"/></mxCell></UserObject>"#),
    );
    let t = texts(&d);
    assert!(
        (t[0].1.x - 129.0).abs() < 6.0 && (t[0].1.y - 119.0).abs() < 3.0,
        "{t:?}"
    );
    assert!(
        t[1].1.x == 425.0 && t[1].1.y > 155.0 && t[1].1.y < 162.0,
        "{t:?}"
    );
    assert!(
        (t[2].1.x - 512.0).abs() < 3.0 && (t[2].1.y - 150.0).abs() < 2.0,
        "{t:?}"
    );
    assert_eq!(t[3].0, "Ann: 50% Page-1");
}

#[test]
fn shapes_and_what_is_not_known() {
    let known = vertex("a", "", "shape=parallelogram;", [0, 0, 100, 50]);
    let other = vertex("b", "", "shape=mxgraph.nowhere.box;", [0, 100, 100, 50]);
    assert_eq!(read(&known).approximated, 0);
    assert_eq!(read(&(known + &other)).approximated, 1);
    // A quarter turn: a triangle that points down.
    let d = read(&vertex(
        "t",
        "",
        "triangle;direction=south;",
        [100, 100, 40, 80],
    ));
    let tip = d.pages[0].ops.iter().rev().find_map(|o| match o {
        Op::Fill { path, .. } => path
            .elements()
            .iter()
            .filter_map(|e| e.end_point())
            .max_by(|a, b| a.y.total_cmp(&b.y)),
        _ => None,
    });
    let tip = tip.unwrap() - Vec2::new(crate::MARGIN, crate::MARGIN);
    assert!(
        (tip.x - 120.0).abs() < 1e-6 && (tip.y - 180.0).abs() < 1e-6,
        "{tip:?}"
    );
}

#[test]
fn library_shapes() {
    let ops = |style: &str| {
        let d = read(&vertex("a", "", style, [0, 0, 80, 80]));
        assert_eq!(d.approximated, 0, "{style}");
        // Without the frame.
        let mut ops = d.pages.into_iter().next().unwrap().ops;
        ops.remove(0);
        ops
    };
    let fills = |ops: &[Op]| -> Vec<(Rgba, Rect)> {
        ops.iter()
            .filter_map(|o| match o {
                Op::Fill {
                    path,
                    paint: Paint::Solid(c),
                    ..
                } => {
                    let at = Vec2::new(-crate::MARGIN, -crate::MARGIN);
                    Some((*c, path.bounding_box() + at))
                }
                _ => None,
            })
            .collect()
    };
    let (orange, white) = ([0xED, 0x71, 0, 255], [255; 4]);
    // An icon on its ground, in the colour of the lines.
    let f = fills(&ops(
        "shape=mxgraph.aws4.resourceIcon;resIcon=mxgraph.aws4.ec2;fillColor=#ED7100;strokeColor=#ffffff;",
    ));
    assert_eq!((f.len(), f[0].0, f[1].0), (2, orange, white));
    assert_eq!(f[0].1, Rect::new(0.0, 0.0, 80.0, 80.0));
    assert!(f[1].1.x0 >= 8.0 - 1e-6 && f[1].1.y1 <= 72.0 + 1e-6 && f[1].1.width() > 40.0);
    // A stencil by itself keeps its proportions.
    let f = fills(&ops(
        "shape=mxgraph.aws4.ec2_instance_contents;fillColor=#ED7100;strokeColor=none;",
    ));
    assert!(f.iter().all(|f| f.0 == orange) && !f.is_empty());
    // One that has colours of its own over the style's.
    let o = ops("shape=mxgraph.cisco.routers.router;fillColor=#036897;strokeColor=#ffffff;");
    let f = fills(&o);
    assert!(f.iter().any(|f| f.0 == [3, 0x68, 0x97, 255]) && f.iter().any(|f| f.0 == white));
    assert!(o.iter().any(|o| matches!(o, Op::Stroke { .. })));
    // A round ground for a router, a square one for a switch.
    for (icon, round) in [("router", true), ("l2_switch", false)] {
        let f = fills(&ops(&format!(
            "shape=mxgraph.cisco19.rect;prIcon={icon};fillColor=#FAFAFA;strokeColor=#005073;"
        )));
        assert_eq!(f[0].0, [250, 250, 250, 255]);
        assert!(f.iter().any(|f| f.0 == [0, 0x50, 0x73, 255]), "{icon}");
        assert!((f[0].1.width() - 80.0).abs() < 0.1, "{icon} {round}");
    }
    // Sizes from the style, and from the shape where it has none.
    let hole = |style: &str| {
        let o = ops(style);
        let Some(Op::Fill { path, .. }) = o.first() else {
            panic!()
        };
        let own = path.elements().iter().filter_map(|e| e.end_point());
        let ys: Vec<f64> = own.map(|p| p.y - crate::MARGIN).collect();
        ys
    };
    assert!(hole("shape=mxgraph.basic.donut;dx=25;").contains(&25.0));
    // A line pattern that never moves on ends all the same.
    ops("shape=mxgraph.basic.patternFillRect;fillStyle=diag;step=0;");
    ops("shape=mxgraph.basic.polygon;polyCoords=[[0,0],[1,0.5],[0,1]];");
    // Turned to the left: the head of the arrow is on top.
    let up = hole("shape=mxgraph.arrows2.arrow;dy=0.6;dx=40;direction=north;");
    assert!(up.iter().any(|y| y.abs() < 1e-6));
}

#[test]
fn a_stencil_in_the_file() {
    let packed = "fVJRbsMgDD0Nn5EoLAeYuu4eLnVSVAqRoU220w9qtoZo6k/gPdsv9sNC7+MZJhRKerii0B9CqTD7/M3UzHgnJeMz475CiBOaxNwdyMLRIUdionDB2Z5SLVGF1weh90cwl5HCzZ8YU5FQcuG8qvzVoNdtfLJOvmylh0DYYOscd/ZXVSgTXKAsy+dDWig9DFLK5g8TlGnK7Rru+LrnWuKsXyX2babq16lAJodoaWKS2ly5dLDY2FFIkGzwTQMOaMQu63SDg7EJxRlxWtG7qrYx9t/GjAsR1zY/fSjuPa0MPkX7XeZ9HFV6LZVwSbwdHH3P4Ni0srHo7XfTnB3rsAZ9Qtq8/PalM8VrrQ8/";
    let style = format!("shape=stencil({packed});fillColor=#00ff00;");
    let d = read(&vertex("a", "", &style, [0, 0, 200, 100]));
    assert_eq!(d.approximated, 0);
    let ops = &d.pages[0].ops[1..];
    let kinds: Vec<&str> = ops
        .iter()
        .map(|o| match o {
            Op::Fill {
                paint: Paint::Solid([0, 255, 0, 255]),
                ..
            } => "green",
            Op::Fill {
                paint: Paint::Solid([255, 0, 0, 255]),
                ..
            } => "red",
            Op::Stroke { stroke, .. } if stroke.width == 4.0 => "line",
            Op::Text(_) => "text",
            _ => "?",
        })
        .collect();
    assert_eq!(kinds, ["green", "line", "red", "text"]);
    assert_eq!(texts(&d)[0].0, "A b");
    // A damaged one is a box.
    let d = read(&vertex("a", "", "shape=stencil(AAAA);", [0, 0, 20, 10]));
    assert_eq!(d.approximated, 1);
}

/// A stencil of these steps, as a style has it: neither compressed nor short.
fn packed(steps: &str) -> String {
    let xml = format!(
        r#"<shape w="100" h="100" aspect="variable"><foreground>{steps}</foreground></shape>"#
    );
    let mut raw = Vec::new();
    let parts = xml.as_bytes().chunks(0xFFFF);
    let last = parts.len() - 1;
    for (i, part) in parts.enumerate() {
        let n = part.len() as u16;
        raw.push(u8::from(i == last));
        raw.extend(n.to_le_bytes());
        raw.extend((!n).to_le_bytes());
        raw.extend(part);
    }
    let letters = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::from("shape=stencil(");
    for three in raw.chunks(3) {
        let v = (0..3).fold(0, |v, i| v << 8 | u32::from(*three.get(i).unwrap_or(&0)));
        for i in 0..4 {
            out.push(if i > three.len() {
                '='
            } else {
                letters[(v >> (18 - 6 * i) & 63) as usize].into()
            });
        }
    }
    out + ");"
}

/// How many elements the paths of the first page have.
fn elements(d: &Diagram) -> usize {
    let ops = d.pages[0].ops.iter();
    ops.map(|o| match o {
        Op::Fill { path, .. } | Op::Stroke { path, .. } => path.elements().len(),
        _ => 0,
    })
    .sum()
}

#[test]
fn stencils_that_would_fill_the_memory() {
    let draw = |steps: &str| read(&vertex("a", "", &packed(steps), [0, 0, 100, 100]));
    let d = draw(r#"<rect x="0" y="0" w="100" h="100"/><fillstroke/>"#);
    assert_eq!((d.approximated, d.pages[0].ops.len()), (0, 1 + 2));
    // Sizes no drawing has: curves of them are made of ever more pieces.
    for steps in [
        r#"<ellipse x="0" y="0" w="1e36" h="1"/><stroke/>"#,
        r#"<path><move x="0" y="0"/><arc rx="1e36" ry="100" x-axis-rotation="0" large-arc-flag="1" sweep-flag="1" x="0" y="100"/></path><stroke/>"#,
        r#"<roundrect x="0" y="0" w="1e300" h="1e300" arcsize="50"/><stroke/>"#,
        r#"<path><move x="1e300" y="-1e300"/><line x="1e308" y="0"/></path><stroke/>"#,
    ] {
        let d = draw(steps);
        assert!(elements(&d) < 20_000, "{steps}: {}", elements(&d));
        assert!(d.pages[0].size.0.is_finite() && d.pages[0].size.1.is_finite());
    }
    // A long path drawn again and again is left out, and counts.
    let line = r#"<line x="9" y="9"/>"#.repeat(4000);
    let d = draw(&format!(
        r#"<path><move x="0" y="0"/>{line}</path>{}"#,
        "<stroke/>".repeat(4000)
    ));
    assert_eq!(d.approximated, 1);
    assert!(elements(&d) < 100);
    // Closing what is closed adds nothing.
    let d = draw(&format!(
        r#"<path><move x="0" y="0"/><line x="9" y="9"/>{}</path><stroke/>"#,
        "<close/>".repeat(1000)
    ));
    assert!(elements(&d) < 20);
}

#[test]
fn an_icon_the_library_does_not_have() {
    let draw = |icon: &str| {
        let style = format!("shape=mxgraph.aws4.resourceIcon;resIcon={icon};fillColor=#ED7100;");
        read(&vertex("a", "", &style, [0, 0, 78, 78])).approximated
    };
    assert_eq!(draw("mxgraph.aws4.lambda"), 0);
    assert_eq!(draw("mxgraph.aws4.no_such_thing"), 1);
}

#[test]
fn a_table_has_its_lines() {
    let cell = |id: &str, row: &str, x: i32| {
        format!(
            r#"<mxCell id="{id}" value="{id}" style="shape=partialRectangle;strokeColor=inherit;fillColor=none;top=0;left=0;bottom=0;right=0;" vertex="1" parent="{row}"><mxGeometry x="{x}" width="50" height="30" as="geometry"/></mxCell>"#
        )
    };
    let row = |id: &str, y: i32| {
        format!(
            r#"<mxCell id="{id}" style="shape=tableRow;horizontal=0;startSize=0;swimlaneHead=0;swimlaneBody=0;strokeColor=inherit;top=0;left=0;bottom=0;right=0;fillColor=none;" vertex="1" parent="t"><mxGeometry y="{y}" width="100" height="30" as="geometry"/></mxCell>"#
        )
    };
    let table = r#"<mxCell id="t" style="shape=table;startSize=0;container=1;childLayout=tableLayout;strokeColor=#ff0000;" vertex="1" parent="1"><mxGeometry width="100" height="60" as="geometry"/></mxCell>"#;
    let d = read(
        &[
            table.to_owned(),
            row("r1", 0),
            cell("a", "r1", 0),
            cell("b", "r1", 50),
            row("r2", 30),
            cell("c", "r2", 0),
            cell("d", "r2", 50),
        ]
        .concat(),
    );
    let red = d.pages[0].ops.iter().find_map(|o| match o {
        Op::Stroke {
            path,
            paint: Paint::Solid([255, 0, 0, 255]),
            ..
        } => Some(path),
        _ => None,
    });
    let moves = red
        .unwrap()
        .elements()
        .iter()
        .filter(|e| matches!(e, specular_drawpage::kurbo::PathEl::MoveTo(_)))
        .count();
    // The frame, one line between the rows, one between the columns in each row.
    assert_eq!(moves, 4);
    assert_eq!(d.approximated, 0);
    assert_eq!(texts(&d).len(), 4);
}

#[test]
fn hollow_ends_and_curves() {
    let edge = |style: &str| {
        read(&format!(
            r#"<mxCell id="e" style="{style}" edge="1" parent="1"><mxGeometry relative="1" as="geometry"><mxPoint x="100" y="100" as="sourcePoint"/><mxPoint x="300" y="100" as="targetPoint"/><Array as="points"><mxPoint x="200" y="200"/></Array></mxGeometry></mxCell>"#
        ))
    };
    let fills = |d: &Diagram| {
        d.pages[0]
            .ops
            .iter()
            .filter(|o| matches!(o, Op::Fill { .. }))
            .count()
    };
    assert_eq!(fills(&edge("endArrow=block;endFill=1;")), 1);
    assert_eq!(fills(&edge("endArrow=block;endFill=0;")), 0);
    assert_eq!(fills(&edge("endArrow=ERmany;")), 0);
    let corners = |d: &Diagram| {
        d.pages[0].ops.iter().rev().find_map(|o| match o {
            Op::Stroke { path, .. } => Some(
                path.elements()
                    .iter()
                    .filter(|e| matches!(e, specular_drawpage::kurbo::PathEl::QuadTo(..)))
                    .count(),
            ),
            _ => None,
        })
    };
    assert_eq!(corners(&edge("endArrow=none;curved=1;")), Some(1));
    assert_eq!(corners(&edge("endArrow=none;rounded=0;")), Some(0));
    // Thick arrows are one outline.
    let d = edge("shape=flexArrow;endArrow=classic;fillColor=#ff0000;");
    assert_eq!(fills(&d), 1);
    // Bonds: a wedge, and one of nine strokes.
    let wedge = |more: &str| {
        edge(&format!(
            "shape=mxgraph.arrows2.wedgeArrow{more};fillColor=#ff0000;"
        ))
    };
    assert_eq!(fills(&wedge("")), 1);
    let d = wedge("Dashed");
    assert_eq!(fills(&d), 0);
    let bars = d.pages[0].ops.iter().rev().find_map(|o| match o {
        Op::Stroke { path, .. } => Some(path.elements().len()),
        _ => None,
    });
    assert_eq!(bars, Some(18));
}

/// A gradient from the middle outwards lies in its shape, wherever the page begins.
#[test]
fn round_gradients() {
    let d = read(&vertex(
        "g",
        "",
        "fillColor=#ff0000;gradientColor=#0000ff;gradientDirection=radial;",
        [-300, 40, 100, 60],
    ));
    let (middle, inside) = d.pages[0]
        .ops
        .iter()
        .find_map(|o| match o {
            Op::Fill {
                path,
                paint: Paint::Radial { transform, .. },
                ..
            } => Some((*transform * Point::ZERO, path.bounding_box())),
            _ => None,
        })
        .unwrap();
    assert!((middle - inside.center()).hypot() < 1e-6, "{middle:?}");
}

/// Damaged or circular files end, and draw what they can.
#[test]
fn odd_files() {
    let d = read(
        r#"<mxCell id="x" vertex="1" parent="y"/><mxCell id="y" vertex="1" parent="x"/>
<mxCell id="s" vertex="1" parent="s"><mxGeometry width="nan" height="-5" as="geometry"/></mxCell>
<mxCell id="e" edge="1" parent="1" source="e" target="e"><mxGeometry relative="1" as="geometry"/></mxCell>
<mxCell id="l" value="t" vertex="1" parent="e"><mxGeometry relative="1" as="geometry"/></mxCell>
<mxCell id="n" edge="1" parent="1"/>"#,
    );
    assert_eq!(d.connectors, 0);
    let (w, h) = d.pages[0].size;
    assert!(w.is_finite() && h.is_finite());
}
