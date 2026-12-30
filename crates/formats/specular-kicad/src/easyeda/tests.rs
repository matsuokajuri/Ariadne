use serde_json::json;
use specular_vector::kurbo::{Point, Shape as _};
use specular_vector::{HAlign, Shape, SheetKind, TextBlock, VectorScene};

use super::*;

fn limits() -> Limits {
    Limits::default()
}

/// All texts of a page with where they stand and how they are turned.
fn texts(s: &VectorScene, page: usize) -> Vec<(String, Point, f64, TextBlock)> {
    let mut out = Vec::new();
    for i in &s.sheets[page].items {
        if let Shape::Text(t) = &i.shape {
            let [a, b, .., e, f] = t.transform.as_coeffs();
            out.push((
                t.plain(),
                Point::new(e, f),
                b.atan2(a).to_degrees(),
                (**t).clone(),
            ));
        }
    }
    out
}

fn text(s: &VectorScene, page: usize, what: &str) -> (Point, f64, TextBlock) {
    let all = texts(s, page);
    let found = all.iter().find(|t| t.0 == what);
    let (_, p, a, t) = found.unwrap_or_else(|| panic!("{what:?} in {all:?}"));
    (*p, *a, t.clone())
}

fn close(p: Point, x: f64, y: f64) {
    assert!((p - Point::new(x, y)).hypot() < 1e-6, "{p:?}, not {x} {y}");
}

/// The names of the layers with something at a place of a page, from the top down.
fn over(s: &VectorScene, page: usize, x: f64, y: f64) -> Vec<String> {
    let p = Point::new(x, y);
    let hit = |shape: &Shape| match shape {
        Shape::Fill { path, even_odd } => {
            let w = path.winding(p);
            if *even_odd { w % 2 != 0 } else { w != 0 }
        }
        _ => false,
    };
    let mut out: Vec<String> = (s.sheets[page].items.iter())
        .filter(|i| hit(&i.shape))
        .map(|i| s.layers[i.layer as usize].name.clone())
        .collect();
    out.reverse();
    out
}

fn sheet() -> serde_json::Value {
    json!({
        "head": {"docType": "1", "editorVersion": "6.5.5", "x": "0", "y": "0"},
        "canvas": "CA~1000~1000~#FFFFFF~yes~#CCCCCC~5~1200~1200~line~5~pixel~5~0~0",
        "shape": [
            "LIB~400~300~package`R0603`spicePre`R`~0~0~gge1#@$\
             T~N~390~280~0~#000080~Arial~~~~~comment~10k~1~start~gge2#@$\
             T~P~390~270~0~#000080~Arial~~~~~comment~R1~1~start~gge3#@$\
             R~390~296~~~20~8~#A00000~1~0~none~gge4#@$\
             P~show~0~1~380~300~180~gge5^^380~300^^M 380 300 h 10~#880000^^0~392~303~0~1~start~~~#0000FF^^1~385~299~0~1~end~~~#0000FF^^1~387~300^^0~M 390 303 L 393 300 L 390 297",
            "W~380 300 340 300 340 350~#008800~1~0~none~gge6",
            "W~340 300 340 250~#008800~1~0~none~gge7",
            "J~340~300~2.5~#CC0000~gge8",
            "N~350~300~0~#0000FF~VOUT~gge9~start~352~298~Times New Roman~7pt",
            "F~part_netLabel_gnD~340~350~0~gge10~~0^^340~350^^GND~#000080~329~376~0~start~1~Times New Roman~9pt^^PL~340 360 340 350~#000000~1~0~none~gge11~0^^PL~331 360 349 360~#000000~1~0~none~gge12~0",
            "T~L~100~100~90~#0000FF~~12px~~~~comment~a &lt; b\\nc~1~middle~gge13",
            "A~M 200 200 A 20 20 0 0 1 240 200~~#FF0000~1~0~none~gge14",
            "ZZ~1~2"
        ]
    })
}

#[test]
fn a_standard_schematic() {
    let text_of = sheet().to_string();
    let several = json!({
        "editorVersion": "6.5.5", "docType": "5", "title": "\u{7535}\u{6e90}",
        "schematics": [
            {"docType": "1", "title": "Main", "dataStr": sheet()},
            {"docType": "1", "title": "Second", "dataStr": text_of},
        ]
    });
    let data = several.to_string().into_bytes();
    assert!(is_standard(&data));
    let s = standard(&data, &limits()).unwrap();
    let names: Vec<&str> = s.sheets.iter().map(|s| &*s.name).collect();
    assert_eq!(names, ["Main", "Second"]);
    assert_eq!(s.sheets[0].kind, SheetKind::Layout);
    assert_eq!(s.sheets[0].items.len(), s.sheets[1].items.len());
    let info = s.pcb.as_ref().unwrap();
    assert_eq!(info.project.as_deref(), Some("\u{7535}\u{6e90}"));
    assert_eq!((info.components, info.nets, info.tracks), (2, 2, 4));
    // Ten mils to the unit, y up.
    let (p, _, t) = text(&s, 0, "10k");
    close(p, 390.0 * 0.254, -280.0 * 0.254);
    assert_eq!(t.halign, HAlign::Left);
    text(&s, 0, "VOUT");
    text(&s, 0, "GND");
    // The number of the pin is shown, its name is not.
    assert_eq!(texts(&s, 0).iter().filter(|t| t.0 == "1").count(), 1);
    // Turned clockwise, two lines.
    let (_, a, t) = text(&s, 0, "a < b\nc");
    assert!((a + 90.0).abs() < 1e-6);
    assert_eq!((t.paragraphs.len(), t.halign), (2, HAlign::Center));
    // Upwards is up: the arc of a half circle, clockwise on the page.
    assert!(!over(&s, 0, 220.0 * 0.254, -180.0 * 0.254).is_empty());
    assert!(over(&s, 0, 220.0 * 0.254, -220.0 * 0.254).is_empty());
    let odd = ["2 objects of other kinds are not drawn"];
    assert_eq!(s.warnings, odd);
}

#[test]
fn a_standard_board() {
    let board = json!({
        "head": {"docType": "3", "editorVersion": "6.5.5", "x": 4000, "y": 3000},
        "canvas": "CA~1000~1000~#000000",
        "layers": ["1~TopLayer~#FF0000~true~true~true~", "2~BottomLayer~#0000FF~true~false~true~",
            "3~TopSilkLayer~#FFFFFF~true~false~true~", "21~Inner1~#999966~false~false~false~"],
        "shape": [
            "TRACK~1~10~~4000 3000 4100 3000 4100 3050 4000 3050 4000 3000~gge1~0",
            "TRACK~2~1~VCC~4010 3010 4050 3010~gge2~0",
            "VIA~4050~3010~4~VCC~1~gge3~0",
            "COPPERAREA~1~2~GND~M 4000 3000 L 4100 3000 L 4100 3050 L 4000 3050 Z~1~solid~gge4~spoke~none~\
             [[\"M 4002 3002 L 4098 3002 L 4098 3048 L 4002 3048 Z\",\"M 4040 3005 L 4060 3005 L 4060 3015 L 4040 3015 Z\"]]~0",
            "COPPERAREA~1~1~GND~M 4000 3000 L 4100 3000 L 4100 3050 L 4000 3050 Z~1~solid~gge5~spoke~none~[]~0",
            "LIB~4070~3030~package`R0603`~90~~gge6~1#@$\
             PAD~RECT~4070~3024~6~4~1~GND~1~0~~90~gge7~0~~Y~0#@$\
             PAD~ELLIPSE~4070~3036~8~6~11~VCC~2~1.5~~0~gge8~4~4069 3036 4071 3036~Y~0#@$\
             TEXT~P~4075~3030~0.6~0~0~3~~5~R1~M 4075 3030 L 4080 3030~~gge9#@$\
             SVGNODE~{\"gId\":\"g\",\"nodeType\":1,\"layerid\":\"19\",\"attrs\":{\"c_etype\":\"outline3D\"}}",
            "TEXT~L~4010~3040~0.6~90~0~3~~10~Rev \u{3b1}~~~gge10",
            "HOLE~4095~3045~2~gge11~0",
            "SOLIDREGION~3~~M 4020 3020 L 4030 3020 L 4030 3030 Z~solid~gge12~~~~0"
        ]
    });
    let s = standard(board.to_string().as_bytes(), &limits()).unwrap();
    let at = |x: f64, y: f64| over(&s, 0, (x - 4000.0) * 0.254, -(y - 3000.0) * 0.254);
    let info = s.pcb.as_ref().unwrap();
    assert_eq!((info.components, info.vias, info.holes), (1, 1, 3));
    assert_eq!((info.nets, info.copper_layers), (2, 2));
    let (w, h) = info.size_mm.unwrap();
    assert!(
        (w - 25.654).abs() < 0.01 && (h - 12.954).abs() < 0.01,
        "{w} {h}"
    );
    assert_eq!(at(4020.0, 3010.0), ["Top Layer", "Bottom Layer"]);
    // The area as it was filled, with the hole in it around the via.
    assert_eq!(at(4042.0, 3013.0), [""; 0]);
    assert_eq!(at(4051.5, 3010.0), ["Multi-Layer"]);
    // Only the track is under the hole of the via.
    assert_eq!(at(4050.0, 3010.0), ["Top Layer"]);
    // Turned by a quarter: narrow and high.
    assert_eq!(at(4070.0, 3026.5), ["Top Layer", "Bottom Layer"]);
    assert_eq!(at(4072.5, 3024.0), ["Bottom Layer"]);
    assert_eq!(at(4073.5, 3036.0), ["Multi-Layer", "Bottom Layer"]);
    assert_eq!(at(4071.0, 3036.0), ["Bottom Layer"]);
    // The strokes of its name are in the file; the other text has none.
    assert_eq!(at(4077.0, 3030.0), ["Top Silkscreen Layer", "Bottom Layer"]);
    let (p, a, _) = text(&s, 0, "Rev \u{3b1}");
    close(p, 10.0 * 0.254, -40.0 * 0.254);
    assert!((a - 90.0).abs() < 1e-6);
    let inner = s.layers.iter().find(|l| l.name == "Inner1");
    assert!(inner.is_none(), "nothing is on it");
    assert_eq!(s.warnings, ["Copper pours are drawn as outlines"]);
}

#[test]
fn notes_far_off_the_board() {
    let board = json!({
        "head": {"docType": "3"},
        "canvas": "CA~1000~1000~#000000",
        "shape": [
            "TRACK~1~10~~4000 3000 4100 3000 4100 3050 4000 3050 4000 3000~gge1~0",
            "TRACK~2~1~VCC~4010 3010 4050 3010~gge2~0",
            "LIB~4070~3030~package`X`~90~~gge3~1#@$TRACK~0.2~15~~4070 22400 4090 22430~gge4~0"
        ]
    });
    let s = standard(board.to_string().as_bytes(), &limits()).unwrap();
    let sheet = &s.sheets[0];
    assert_eq!(sheet.items.len(), 3, "it is still there");
    let e = sheet.shown.unwrap();
    assert!(e.width() < 40.0 && e.height() < 20.0, "{e:?}");
}

#[test]
fn a_symbol_with_its_footprint() {
    let part = json!({
        "success": true,
        "result": {
            "title": "NE555",
            "docType": 2,
            "dataStr": {
                "head": {"docType": "2", "editorVersion": "6.5", "x": 400, "y": 300,
                    "c_para": {"name": "NE555", "package": "SOP-8"}},
                "canvas": "CA~1000", "shape": ["E~400~300~10~10~#880000~1~0~none~gge1"]
            },
            "packageDetail": {
                "title": "SOP-8",
                "dataStr": {
                    "head": {"docType": "4", "x": 10, "y": 10}, "canvas": "CA~1000",
                    "shape": ["PAD~OVAL~10~10~4~2~1~~1~0~~0~gge2~0~~Y~0"]
                }
            }
        }
    });
    let s = standard(part.to_string().as_bytes(), &limits()).unwrap();
    let names: Vec<&str> = s.sheets.iter().map(|s| &*s.name).collect();
    assert_eq!(names, ["NE555", "SOP-8"]);
    assert_eq!(s.sheets[1].kind, SheetKind::Model);
    assert_eq!(over(&s, 1, 0.0, 0.0), ["Top Layer"]);
}

#[test]
fn what_is_not_one() {
    assert!(!is_standard(b"{\"docType\": 1, \"name\": \"x\"}"));
    assert!(!is_standard(b"[1,2]"));
    let empty = br#"{"docType":"1","editorVersion":"6","shape":[]}"#;
    assert!(matches!(
        standard(empty, &limits()),
        Err(Error::Malformed(_))
    ));
    let cut = br#"{"docType":"1","editorVersion":"6","shape":["W~1 2"#;
    assert!(matches!(standard(cut, &limits()), Err(Error::Truncated(_))));
    assert!(!is_pro(["project.json", "a.txt"].into_iter()));
    assert!(is_pro(["project.json", "PCB/ab.epcb"].into_iter()));
}

/// A package of files.
fn packed(files: &[(&str, String)]) -> VectorScene {
    let names: Vec<String> = files.iter().map(|f| f.0.to_owned()).collect();
    let get = |n: &str| {
        let f = files.iter().find(|f| f.0 == n)?;
        Some(f.1.clone().into_bytes())
    };
    pro(&names, &get, &limits()).unwrap()
}

fn lines(all: &[serde_json::Value]) -> String {
    all.iter().map(|v| format!("{v}\n")).collect()
}

#[test]
fn a_project() {
    let project = json!({
        "title": "\u{706f}",
        "schematics": {"s1": {"name": "Lamp", "sheets": [
            {"name": "Power", "id": 2, "uuid": "u2"}, {"name": "Logic", "id": 1, "uuid": "u1"}]}},
        "boards": {"Board1": {"schematic": "s1", "pcb": "b1"}},
        "pcbs": {"b1": "PCB1"},
        "symbols": {"y1": {"title": "R"}},
        "footprints": {"f1": {"title": "R0603"}},
        "devices": {"d1": {"title": "10k", "attributes":
            {"Symbol": "y1", "Footprint": "f1", "Value": "10k", "Name": "={Value} 1%"}}}
    });
    let symbol = lines(&[
        json!(["DOCTYPE", "SYMBOL", "1.1"]),
        json!(["HEAD", {"originX": 0, "originY": 0}]),
        json!(["LINESTYLE", "st1", "#A00000", 0, null, 1]),
        json!([
            "FONTSTYLE",
            "st2",
            null,
            "#0000FF",
            "Arial",
            8,
            0,
            0,
            0,
            null,
            2,
            0
        ]),
        json!(["PART", "R.1", {}]),
        json!(["RECT", "e1", -10, 4, 10, -4, 0, 0, 0, "st1", 0]),
        json!(["PIN", "e2", 1, null, -20, 0, 10, 0, null, 0, 0, 1]),
        json!(["ATTR", "e3", "e2", "NUMBER", "1", 0, 1, -12, 1, 0, "st2", 0]),
        json!(["ATTR", "e4", "e2", "NAME", "A", 0, 0, -8, 0, 0, "st2", 0]),
        json!(["PART", "R.2", {}]),
        json!(["CIRCLE", "e5", 0, 0, 50, "st1", 0]),
    ]);
    let first = lines(&[
        json!(["DOCTYPE", "SCH", "1.1"]),
        json!([
            "FONTSTYLE",
            "st3",
            null,
            null,
            null,
            10,
            0,
            0,
            0,
            null,
            2,
            0
        ]),
        json!(["COMPONENT", "c1", "R.1", 100, 50, 90, 0, {}, 0]),
        json!([
            "ATTR", "c2", "c1", "Device", "d1", 0, 0, null, null, 0, "st3", 0
        ]),
        json!([
            "ATTR",
            "c3",
            "c1",
            "Designator",
            "R1",
            0,
            1,
            110,
            55,
            0,
            "st3",
            0
        ]),
        json!(["ATTR", "c4", "c1", "Name", null, 0, 1, 110, 45, 0, "st3", 0]),
        json!(["COMPONENT", "c5", "R.1", 200, 50, 0, 1, {}, 0]),
        json!([
            "ATTR", "c6", "c5", "Symbol", "y1", 0, 0, null, null, 0, "st3", 0
        ]),
        json!(["COMPONENT", "c7", "Q.1", 200, 50, 0, 1, {}, 0]),
        json!([
            "WIRE",
            "w1",
            [[0, 0, 40, 0], [40, 0, 80, 0], [40, 0, 40, 30]],
            "st9",
            0
        ]),
        json!(["ATTR", "w2", "w1", "NET", "VCC", 0, 1, 5, 2, 0, "st3", 0]),
        json!(["TEXT", "t1", 10, 90, 0, "Note", "st3", 0]),
        json!(["TABLE", "t2", 10, 90]),
    ]);
    let footprint = lines(&[
        json!(["DOCTYPE", "FOOTPRINT", "1.3"]),
        json!(["CANVAS", 10, 0, "mil", 5, 5, 1, 1, 1]),
        json!([
            "PAD",
            "e1",
            0,
            "",
            1,
            "1",
            -20,
            0,
            0,
            null,
            ["RECT", 30, 40, 0],
            [],
            0,
            0,
            null,
            1
        ]),
        json!([
            "PAD",
            "e2",
            0,
            "",
            12,
            "2",
            50,
            20,
            0,
            ["ROUND", 10, 10],
            ["ELLIPSE", 40, 40],
            [],
            0,
            0,
            0,
            1
        ]),
        json!([
            "FILL",
            "e3",
            0,
            "",
            3,
            1,
            0,
            [[0, 40, "L", 20, 40, 20, 60, 0, 60, 0, 40]],
            0
        ]),
    ]);
    let board = lines(&[
        json!(["DOCTYPE", "PCB", "1.3"]),
        json!([
            "LAYER",
            1,
            "TOP",
            "Top Layer",
            3,
            "#ff8800",
            1,
            "#7f0000",
            0.5
        ]),
        json!(["NET", "GND"]),
        json!(["NET", "VCC"]),
        json!(["POLY", "p1", 0, "", 11, 10, ["R", 0, 0, 1000, 500, 0, 0], 0]),
        json!(["LINE", "p2", 0, "VCC", 1, 100, -100, 200, -100, 10, 0]),
        json!(["ARC", "p3", 0, "VCC", 1, 300, -100, 400, -100, 180, 10, 0]),
        json!(["VIA", "p4", 0, "GND", "", 500, -100, 12, 24, 0]),
        json!(["COMPONENT", "k1", 0, 1, 200, -300, 90, {"Device": "d1"}, 0]),
        json!([
            "ATTR",
            "k2",
            0,
            "k1",
            3,
            210,
            -250,
            "Designator",
            "R1",
            0,
            1,
            "default",
            45,
            6,
            0,
            0,
            3,
            90,
            0
        ]),
        json!(["COMPONENT", "k3", 0, 2, 600, -300, 0, {}, 0]),
        json!([
            "ATTR",
            "k4",
            0,
            "k3",
            3,
            null,
            null,
            "Footprint",
            "f1",
            0,
            0,
            "default",
            45,
            6,
            0,
            0,
            3,
            0,
            0
        ]),
        json!([
            "POUR",
            "o1",
            0,
            "GND",
            2,
            8,
            "",
            1,
            [[0, 0, "L", 1000, 0, 1000, -500, 0, -500, 0, 0]],
            ["SOLID"],
            0
        ]),
        json!([
            "POURED",
            "o2",
            "o1",
            0,
            true,
            [
                [1, -1, "L", 99, -1, 99, -49, 1, -49, 1, -1],
                [70, -10, "L", 80, -10, 80, -20, 70, -20, 70, -10]
            ]
        ]),
        json!([
            "STRING", "x1", 0, 3, 700, -50, "v1", "default", 45, 6, 0, 0, 5, 0, 0, 0, 0, 0
        ]),
    ]);
    let s = packed(&[
        ("project.json", project.to_string()),
        ("SHEET/s1/1.esch", first),
        (
            "SHEET/s1/2.esch",
            lines(&[json!(["CIRCLE", "e1", 0, 0, 5, "st1", 0])]),
        ),
        ("SYMBOL/y1.esym", symbol),
        ("FOOTPRINT/f1.efoo", footprint),
        ("PCB/b1.epcb", board),
    ]);
    let names: Vec<&str> = s.sheets.iter().map(|s| &*s.name).collect();
    assert_eq!(names, ["Logic", "Power", "PCB1"]);
    let info = s.pcb.as_ref().unwrap();
    assert_eq!(info.project.as_deref(), Some("\u{706f}"));
    assert_eq!((info.nets, info.vias), (2, 1));
    let (w, h) = info.size_mm.unwrap();
    assert!(
        (w - 25.654).abs() < 0.01 && (h - 12.954).abs() < 0.01,
        "{w} {h}"
    );

    // The sheet: what the device says is filled in.
    text(&s, 0, "R1");
    text(&s, 0, "10k 1%");
    text(&s, 0, "VCC");
    text(&s, 0, "Note");
    assert!(texts(&s, 0).iter().all(|t| t.0 != "A"), "a hidden name");
    // The numbers of the pins: of the turned one below it, of the mirrored one to its right.
    let pins: Vec<_> = (texts(&s, 0).into_iter()).filter(|t| t.0 == "1").collect();
    assert_eq!(pins.len(), 2);
    close(pins[0].1, 99.0 * 0.254, 38.0 * 0.254);
    assert!((pins[0].2 - 90.0).abs() < 1e-6);
    close(pins[1].1, 212.0 * 0.254, 51.0 * 0.254);
    assert_eq!((pins[1].2.abs(), pins[1].3.halign), (0.0, HAlign::Right));
    // One dot, where three ends meet.
    let dots = s.layers.iter().position(|l| l.name == "Junctions").unwrap();
    let dots = s.sheets[0]
        .items
        .iter()
        .filter(|i| i.layer as usize == dots);
    assert_eq!(dots.count(), 1);
    let odd = [
        "1 parts without a symbol are not drawn",
        "1 objects of other kinds are not drawn",
    ];
    assert_eq!(s.warnings, odd);

    // The board, in mils.
    let at = |x: f64, y: f64| over(&s, 2, x * 0.0254, y * 0.0254);
    assert_eq!(at(150.0, -100.0), ["Top Layer", "Bottom Layer"]);
    // Half a circle counter-clockwise from the left end to the right one: below.
    assert_eq!(at(350.0, -150.0), ["Top Layer", "Bottom Layer"]);
    assert_eq!(at(350.0, -50.0), ["Bottom Layer"]);
    assert_eq!(at(500.0, -108.0), ["Multi-Layer", "Bottom Layer"]);
    // A hole in the copper that was poured.
    assert_eq!(at(750.0, -150.0), [""; 0]);
    // The part turned by a quarter: its first pad below, thirty high.
    assert_eq!(at(200.0, -330.0), ["Top Layer", "Bottom Layer"]);
    assert_eq!(at(218.0, -330.0), ["Top Layer", "Bottom Layer"]);
    assert_eq!(at(200.0, -347.0), ["Bottom Layer"]);
    // The one on the other side is mirrored about the line through its middle.
    assert_eq!(at(570.0, -300.0), ["Bottom Layer", "Bottom Layer"]);
    assert_eq!(at(655.0, -320.0), ["Multi-Layer", "Bottom Layer"]);
    assert_eq!(
        at(600.0, -350.0),
        ["Bottom Layer", "Bottom Silkscreen Layer"]
    );
    let (p, a, t) = text(&s, 2, "R1");
    close(p, 210.0 * 0.0254, -250.0 * 0.0254);
    assert!((a - 90.0).abs() < 1e-6);
    assert_eq!((t.halign, t.valign), (HAlign::Left, VAlign::Baseline));
    assert_eq!(text(&s, 2, "v1").2.halign, HAlign::Center);
    let top = s.layers.iter().find(|l| l.name == "Top Layer").unwrap();
    assert_eq!(top.color, Color::Rgb(255, 136, 0));
}

#[test]
fn a_library() {
    let s = packed(&[
        (
            "device.json",
            json!({"devices": {}, "symbols": {"y": {"title": "Gate"}}}).to_string(),
        ),
        (
            "SYMBOL/y.esym",
            lines(&[
                json!(["PART", "G.1", {}]),
                json!(["POLY", "e1", [0, 0, 10, 0, 10, 10], 0, "st", 0]),
                json!(["PIN", "e2", 1, null, 0, 0, 10, 0, null, 2, 0, 1]),
                json!(["PART", "G.2", {}]),
                json!(["BEZIER", "e3", [0, 0, 5, 5, 10, 5, 15, 0], "st", 0]),
            ]),
        ),
        (
            "FOOTPRINT/f.efoo",
            lines(&[json!([
                "PAD",
                "e1",
                0,
                "",
                1,
                "1",
                100,
                0,
                0,
                null,
                ["POLY", [90, -5, "L", 110, -5, 110, 5, 90, 5, 90, -5]],
                [],
                0,
                0,
                null,
                1
            ])]),
        ),
    ]);
    let names: Vec<&str> = s.sheets.iter().map(|s| &*s.name).collect();
    assert_eq!(names, ["Gate (1)", "Gate (2)", "Footprint"]);
    assert_eq!(over(&s, 2, 100.0 * 0.0254, 0.0), ["Top Layer"]);
}

#[test]
fn a_project_of_version_3() {
    let line = |kind: &str, id: &str, ticket: i32, inner: serde_json::Value| {
        let inner = if inner.is_null() {
            String::new()
        } else {
            inner.to_string()
        };
        format!(
            "{}||{inner}|\n",
            json!({"type": kind, "id": id, "ticket": ticket})
        )
    };
    let head = |kind: &str, id: &str| line("DOCHEAD", "", 1, json!({"docType": kind, "uuid": id}));
    let all = [
        head("SCH", "s1"),
        line("META", "META", 1, json!({"title": "Lamp"})),
        head("SCH_PAGE", "p1"),
        line(
            "META",
            "META",
            1,
            json!({"title": "Main", "schematic": "s1", "zIndex": 1}),
        ),
        line(
            "COMPONENT",
            "c1",
            1,
            json!({"partId": "R.1", "x": 100, "y": 50, "rotation": 0,
            "isMirror": false, "attrs": {}}),
        ),
        line(
            "ATTR",
            "c2",
            1,
            json!({"parentId": "c1", "key": "Symbol", "value": "y1"}),
        ),
        line(
            "ATTR",
            "c3",
            1,
            json!({"parentId": "c1", "key": "Designator", "value": "R1",
            "valueVisible": true, "x": 110, "y": 60, "rotation": 0, "align": "CENTER_MIDDLE",
            "fontSize": 10}),
        ),
        line("WIRE", "w1", 1, json!({})),
        line(
            "LINE",
            "l1",
            1,
            json!({"lineGroup": "w1", "startX": 0, "startY": 0, "endX": 40,
            "endY": 0, "strokeColor": "#00FF00", "strokeWidth": 2}),
        ),
        line(
            "LINE",
            "l2",
            1,
            json!({"lineGroup": "w1", "startX": 40, "startY": 0, "endX": 40,
            "endY": 40}),
        ),
        line("TEXT", "t1", 1, json!({"x": 1, "y": 1, "value": "old"})),
        line("TEXT", "t1", 2, json!({"x": 1, "y": 1, "value": "new"})),
        line("TEXT", "t2", 1, json!({"x": 1, "y": 1, "value": "gone"})),
        line("TEXT", "t2", 2, serde_json::Value::Null),
        head("SYMBOL", "y1"),
        line("PART", "R.1", 1, json!({"title": "R.1"})),
        line(
            "RECT",
            "e1",
            1,
            json!({"dotX1": -10, "dotY1": 4, "dotX2": 10, "dotY2": -4,
            "strokeColor": "#A00000", "strokeWidth": 1, "fillColor": "#FFFF00"}),
        ),
        head("FOOTPRINT", "f1"),
        line(
            "PAD",
            "e1",
            1,
            json!({"layerId": 1, "num": "1", "centerX": 0, "centerY": 0,
            "padAngle": 0, "defaultPad": {"padType": "RECT", "width": 40, "height": 20}}),
        ),
        head("PCB", "b1"),
        line("META", "META", 1, json!({"title": "PCB1"})),
        line("NET", "GND", 1, json!({})),
        line(
            "COMPONENT",
            "k1",
            1,
            json!({"layerId": 2, "x": 100, "y": -100, "angle": 90,
            "attrs": {"Footprint": "f1"}}),
        ),
        line(
            "ATTR",
            "k2",
            1,
            json!({"parentId": "k1", "layerId": 4, "x": 100, "y": -50,
            "key": "Designator", "value": "R1", "valueVisible": true, "fontSize": 45,
            "origin": "CENTER_TOP", "angle": 0, "mirror": true}),
        ),
        line(
            "VIA",
            "v1",
            1,
            json!({"centerX": 300, "centerY": -100, "holeDiameter": 12,
            "viaDiameter": 24, "netName": "GND"}),
        ),
        line(
            "LINE",
            "n1",
            1,
            json!({"layerId": 1, "startX": 0, "startY": 0, "endX": 200,
            "endY": 0, "width": 10}),
        ),
        line("TEXT", "x1", 1, json!({"x": 50, "y": -300, "text": "v3"})),
    ];
    let s = packed(&[
        ("project2.json", "{\"title\": \"T\"}".into()),
        ("a.epru", all.concat()),
    ]);
    let names: Vec<&str> = s.sheets.iter().map(|s| &*s.name).collect();
    assert_eq!(names, ["Main", "PCB1"]);
    let words: Vec<String> = texts(&s, 0).into_iter().map(|t| t.0).collect();
    assert!(
        words.contains(&"new".into()) && words.contains(&"R1".into()),
        "{words:?}"
    );
    assert!(
        !words.iter().any(|w| w == "old" || w == "gone"),
        "{words:?}"
    );
    let t = text(&s, 0, "R1").2;
    assert_eq!((t.halign, t.valign), (HAlign::Center, VAlign::Middle));
    assert_eq!(over(&s, 0, 100.0 * 0.254, 50.0 * 0.254), ["Symbols"]);
    let at = |x: f64, y: f64| over(&s, 1, x * 0.0254, y * 0.0254);
    assert_eq!(at(100.0, -115.0), ["Bottom Layer"]);
    assert_eq!(at(115.0, -100.0), [""; 0]);
    assert_eq!(at(300.0, -108.0), ["Multi-Layer"]);
    assert_eq!(at(100.0, 0.0), ["Top Layer"]);
    let t = text(&s, 1, "R1").2;
    assert_eq!((t.halign, t.valign), (HAlign::Center, VAlign::Top));
    assert!(t.transform.as_coeffs()[0] < 0.0, "mirrored");
    text(&s, 1, "v3");
    assert!(s.warnings.is_empty(), "{:?}", s.warnings);
}

#[test]
fn outlines() {
    let of = |v: serde_json::Value| super::pro::outline(&v);
    let b = of(json!(["R", 10, 20, 30, 40, 0, 5])).bounding_box();
    close(Point::new(b.x0, b.y0), 10.0, -20.0);
    close(Point::new(b.x1, b.y1), 40.0, 20.0);
    let b = of(json!(["CIRCLE", 10, 20, 5])).bounding_box();
    assert!((b.width() - 10.0).abs() < 0.01 && (b.x0 - 5.0).abs() < 0.01);
    // A bare pair starts anew.
    let p = of(json!([
        0, 0, "L", 10, 0, "ARC", 90, 0, 10, 50, 50, "L", 60, 60
    ]));
    let starts = (p.elements().iter())
        .filter(|e| matches!(e, specular_vector::kurbo::PathEl::MoveTo(_)))
        .count();
    assert_eq!(starts, 2);
}
