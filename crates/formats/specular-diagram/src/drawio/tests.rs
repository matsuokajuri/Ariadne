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
    let other = vertex("b", "", "shape=mxgraph.aws4.ec2;", [0, 100, 100, 50]);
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
