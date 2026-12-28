//! The synthetic fixtures (tests/gen_fixtures.py): KiCad 6, 8 and 9 boards and schematics,
//! legacy refusals and broken files.

use std::path::Path;

use specular_kicad::{Error, Limits, is_kicad_pcb, is_kicad_sch, pcb, sch};
use specular_vector::kurbo::{Point, Shape as _};
use specular_vector::{Color, PcbKind, Shape, VectorScene};

fn data(name: &str) -> Vec<u8> {
    std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/data")
            .join(name),
    )
    .expect("fixture")
}

fn board(name: &str) -> VectorScene {
    pcb::scene(&data(name), &Limits::default()).expect("board")
}

fn schematic(name: &str) -> VectorScene {
    let resolve = |f: &str| {
        std::fs::read(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/data")
                .join(f),
        )
        .ok()
    };
    sch::scene(&data(name), &resolve, &Limits::default()).expect("schematic")
}

fn layer_items<'a>(s: &'a VectorScene, layer: &str) -> Vec<&'a Shape> {
    let i = s
        .layers
        .iter()
        .position(|l| l.name == layer)
        .unwrap_or_else(|| panic!("no layer {layer}"));
    s.sheets[0]
        .items
        .iter()
        .filter(|it| it.layer == i as u32)
        .map(|it| &it.shape)
        .collect()
}

fn texts(s: &VectorScene, sheet: usize) -> Vec<String> {
    s.sheets[sheet]
        .items
        .iter()
        .filter_map(|it| match &it.shape {
            Shape::Text(t) => Some(t.plain()),
            _ => None,
        })
        .collect()
}

/// Two pixels red over two blue, 200 pixels an inch.
const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAACXBIWXMAAB7CAAAewgFu0HU+AAAAEUlEQVR42mM4wcAARAxg8gQAFe4DIaIfhLoAAAAASUVORK5CYII=";

/// Pictures of schematics (before and since they have their own resolution, and of KiCad 5) and
/// of boards.
#[test]
fn pictures() {
    let sch = |version: u32, data: &str| {
        let text = format!(
            "(kicad_sch (version {version}) (paper \"A4\") (wire (pts (xy 0 0) (xy 90 0)))
             (image (at 50 40) (scale 10) (uuid \"x\") (data {data})))"
        );
        sch::scene(text.as_bytes(), &|_| None, &Limits::default()).expect("schematic")
    };
    let boxes = |s: &VectorScene| -> Vec<_> {
        let all = s.sheets[0].items.iter().filter_map(|i| match &i.shape {
            Shape::Picture { path, picture, .. } => Some((path.bounding_box(), &picture.data)),
            _ => None,
        });
        all.map(|(b, d)| ((b.width() * 1e3).round(), b.center(), d.len()))
            .collect()
    };
    let (a, b) = PNG.split_at(40);
    let len = PNG_BYTES.len();
    let want = |w: f64| [(w, Point::new(50.0, -40.0), len)];
    // 20 pixels at 300 and at 198 an inch (78 a centimetre: KiCad drops the fraction); the
    // bytes bare over two lines, and quoted.
    let old = sch(20211123, &format!("{a}\n      {b}"));
    assert_eq!(boxes(&old), want(1693.0));
    let new = sch(20250114, &format!("\"{a}\"\n \"{b}\""));
    assert_eq!(boxes(&new), want(2566.0));
    assert!(new.warnings.is_empty(), "{:?}", new.warnings);
    assert_eq!(sch(20250114, "\"AAAA\"").warnings, ["1 pictures not shown"]);

    let bytes: String = PNG_BYTES.iter().map(|b| format!("{b:02X} ")).collect();
    let five = format!(
        "EESchema Schematic File Version 4\nEELAYER 30 0\nEELAYER END\n$Descr A4 11693 8268\n$EndDescr\n\
         $Bitmap\nPos 1000 2000\nScale 10.0\nData\n{}\n{}\nEndData\n$EndBitmap\n$EndSCHEMATC\n",
        &bytes[..60],
        &bytes[60..]
    );
    let five = sch::scene(five.as_bytes(), &|_| None, &Limits::default()).expect("schematic");
    assert_eq!(
        boxes(&five),
        [(1693.0, Point::new(25.4, -50.8), PNG_BYTES.len())]
    );

    let board = format!(
        "(kicad_pcb (version 20240108) (layers (0 \"F.Cu\" signal) (40 \"Dwgs.User\" user))
         (image (at 50 40) (layer \"Dwgs.User\") (scale 10) (data \"{PNG}\")))"
    );
    let board = pcb::scene(board.as_bytes(), &Limits::default()).expect("board");
    assert_eq!(boxes(&board), want(2566.0));
}

const PNG_BYTES: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 2, 0, 0, 0, 2, 8, 2, 0,
    0, 0, 253, 212, 154, 115, 0, 0, 0, 9, 112, 72, 89, 115, 0, 0, 30, 194, 0, 0, 30, 194, 1, 110,
    208, 117, 62, 0, 0, 0, 17, 73, 68, 65, 84, 120, 218, 99, 56, 193, 192, 0, 68, 12, 96, 242, 4,
    0, 21, 238, 3, 33, 162, 31, 132, 186, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

fn count(s: &VectorScene, what: &str) -> u64 {
    s.counts.iter().find(|c| c.0 == what).map_or(0, |c| c.1)
}

#[test]
fn kicad6_board() {
    let s = board("board6.kicad_pcb");
    assert_eq!(s.format, "KiCad");
    assert_eq!(s.release.as_deref(), Some("KiCad 6"));
    assert_eq!(s.units.code, 4);
    let info = s.pcb.as_deref().expect("facts");
    assert_eq!(info.kind, PcbKind::KicadBoard);
    assert_eq!(info.size_mm, Some((50.0, 30.0)));
    assert_eq!(info.thickness_mm, Some(1.6));
    assert_eq!(info.copper_layers, 2);
    assert_eq!(info.components, 1);
    assert_eq!(info.nets, 2);
    assert_eq!(info.tracks, 3);
    assert_eq!(info.vias, 1);
    // Two pad holes, the mounting hole and the via.
    assert_eq!(info.holes, 4);
    assert_eq!(info.drill_sizes, 4);
    assert_eq!(info.project.as_deref(), Some("Fixture six"));
    assert_eq!(count(&s, "pad"), 8);
    // Layers bottom to top, with the user names KiCad shows.
    let names: Vec<&str> = s.layers.iter().map(|l| l.name.as_str()).collect();
    let pos = |n: &str| names.iter().position(|x| *x == n).unwrap_or(usize::MAX);
    assert!(pos("B.Cu") < pos("F.Cu"), "{names:?}");
    assert!(pos("F.Cu") < pos("F.Silkscreen"), "{names:?}");
    assert_eq!(names.last(), Some(&"Edge.Cuts"));
    assert_eq!(s.layer_opacity.len(), s.layers.len());
    // The thru-hole pads are on both copper layers; the hidden value is not drawn, the user
    // text took the reference.
    // The filled zone and its outline: KiCad 6 says `filled_areas_thickness no` without one.
    assert_eq!(layer_items(&s, "B.Cu").len(), 2 + 1 + 1 + 2);
    let t = texts(&s, 0);
    assert!(t.contains(&"U1".to_string()), "{t:?}");
    assert_eq!(t.iter().filter(|x| *x == "U1").count(), 2, "{t:?}");
    assert!(!t.contains(&"Pads".to_string()), "{t:?}");
    assert!(t.contains(&"Board six".to_string()));
    // Holes punch through in the background colour.
    assert!(
        layer_items(&s, "Holes").len() == 4
            && s.sheets[0]
                .items
                .iter()
                .filter(|i| i.color == Color::Background)
                .count()
                == 4
    );
    // y is up: the board spans y from -30 to 0.
    let e = s.sheets[0].extents.expect("extents");
    assert!(e.y0 < -29.0 && e.y1 > -0.5, "{e:?}");
    // The footprint at (20, 15) turned 90°: its silkscreen line from (-3,-3) to (3,-3) runs
    // vertically at x = 20 - 3.
    let silk = layer_items(&s, "F.Silkscreen");
    let line = silk
        .iter()
        .find_map(|sh| match sh {
            Shape::Fill { path, .. } => {
                let b = path.bounding_box();
                (b.height() > 5.9 && b.width() < 0.2).then_some(b)
            }
            _ => None,
        })
        .expect("the turned silkscreen line");
    assert!((line.center().x - 17.0).abs() < 1e-6, "{line:?}");
    assert!((line.center().y + 15.0).abs() < 1e-6, "{line:?}");
}

#[test]
fn kicad8_board() {
    let s = board("board8.kicad_pcb");
    assert_eq!(s.release.as_deref(), Some("KiCad 8"));
    let info = s.pcb.as_deref().unwrap();
    assert_eq!(info.generator.as_deref(), Some("pcbnew 8.0"));
    assert_eq!(info.copper_layers, 4);
    assert_eq!(info.size_mm, Some((40.0, 20.0)));
    assert_eq!(info.thickness_mm, Some(1.2));
    assert_eq!(info.components, 2);
    let t = texts(&s, 0);
    for want in ["R7", "10k", "H1", "Hole", "40.00 mm", "Notes\nline two"] {
        assert!(t.contains(&want.to_string()), "{want} in {t:?}");
    }
    // The hidden footprint field is left out.
    assert!(!t.contains(&"Fixture:R".to_string()), "{t:?}");
    // Back-side text reads mirrored.
    let r7 = s.sheets[0]
        .items
        .iter()
        .find_map(|it| match &it.shape {
            Shape::Text(tb) if tb.plain() == "R7" => Some(tb.transform),
            _ => None,
        })
        .unwrap();
    assert!(r7.determinant() < 0.0);
    // Inner layers sit between the outer ones, In2 below In1.
    let names: Vec<&str> = s.layers.iter().map(|l| l.name.as_str()).collect();
    let pos = |n: &str| names.iter().position(|x| *x == n).unwrap();
    assert!(
        pos("B.Cu") < pos("In2.Cu") && pos("In2.Cu") < pos("In1.Cu") && pos("In1.Cu") < pos("F.Cu")
    );
    // The thru-hole pad of H1 is on all four copper layers.
    assert_eq!(layer_items(&s, "In2.Cu").len(), 2);
    assert_eq!(count(&s, "dimension"), 1);
}

#[test]
fn kicad9_board() {
    let s = board("board9.kicad_pcb");
    assert_eq!(s.release.as_deref(), Some("KiCad 9"));
    let names: Vec<&str> = s.layers.iter().map(|l| l.name.as_str()).collect();
    assert!(
        names.contains(&"F.Courtyard") && names.contains(&"User.1"),
        "{names:?}"
    );
    let t = texts(&s, 0);
    assert_eq!(t, vec!["C3".to_string()]);
    // The outline with an arc in its points bulges to x = 22.
    let info = s.pcb.as_deref().unwrap();
    let (w, h) = info.size_mm.unwrap();
    assert!(
        (w - 22.0).abs() < 1e-3 && (h - 10.0).abs() < 1e-3,
        "{w} {h}"
    );
    // The keepout is an outline (a hairline), not a fill.
    assert!(
        layer_items(&s, "F.Cu")
            .iter()
            .any(|sh| matches!(sh, Shape::Stroke { .. }))
    );
}

#[test]
fn kicad6_schematic_with_a_sheet() {
    let s = schematic("sch6.kicad_sch");
    assert_eq!(s.release.as_deref(), Some("KiCad 6"));
    assert_eq!(s.sheets.len(), 2);
    assert_eq!(s.sheets[0].name, "/");
    assert_eq!(s.sheets[1].name, "/power/");
    let info = s.pcb.as_deref().unwrap();
    assert_eq!(info.kind, PcbKind::KicadSchematic);
    assert_eq!(info.sheets, 2);
    // R1, U1 and X1 on the root, R5 below; the power symbol counted apart.
    assert_eq!(info.components, 4);
    assert_eq!(count(&s, "power symbol"), 1);
    let t = texts(&s, 0);
    // References from the root's symbol_instances, the unit letter for the second unit.
    for want in [
        "R1",
        "10k",
        "U1B",
        "GND",
        "NET1",
        "CLK",
        "OUT",
        "A note",
        "power",
        "sub6.kicad_sch",
        "VIN",
        "Fixture schematic",
        "X1",
        "&",
    ] {
        assert!(t.contains(&want.to_string()), "{want} in {t:?}");
    }
    assert!(
        !t.iter().any(|x| x == "#PWR01" || x == "R?" || x == "U?"),
        "{t:?}"
    );
    // The pins of R are numbered but the numbers are hidden; NAND's names show.
    assert!(!t.contains(&"1".to_string()));
    assert!(t.contains(&"C".to_string()), "{t:?}");
    let sub = texts(&s, 1);
    assert!(sub.contains(&"R5".to_string()), "{sub:?}");
    assert!(
        sub.contains(&"/power/   sub6.kicad_sch   #2".to_string()),
        "{sub:?}"
    );
    // The paper: A4 landscape, A5 below.
    let p = s.sheets[0].paper.unwrap();
    assert!((p.width() - 297.0).abs() < 1e-9 && (p.height() - 210.0).abs() < 1e-9);
    let p = s.sheets[1].paper.unwrap();
    assert!((p.width() - 210.0).abs() < 1e-9);
    // The R at (50.8, 64.77): its body runs vertically around it (y up in the scene).
    let body = s.sheets[0]
        .items
        .iter()
        .filter(|it| it.layer == 3)
        .find_map(|it| match &it.shape {
            Shape::Fill { path, .. } => {
                let b = path.bounding_box();
                (b.contains(Point::new(50.8, -64.77)) && b.height() > 5.0 && b.width() < 2.5)
                    .then_some(b)
            }
            _ => None,
        });
    assert!(body.is_some());
}

#[test]
fn kicad8_schematic_instances_and_missing_sheets() {
    let s = schematic("sch8.kicad_sch");
    assert_eq!(s.release.as_deref(), Some("KiCad 8"));
    // The root and the same file twice, with each instance's own references.
    let names: Vec<&str> = s.sheets.iter().map(|x| x.name.as_str()).collect();
    assert_eq!(names, ["/", "/chan/", "/chan2/"]);
    assert!(texts(&s, 0).contains(&"R9".to_string()));
    assert!(
        texts(&s, 1).contains(&"R101".to_string()),
        "{:?}",
        texts(&s, 1)
    );
    assert!(
        texts(&s, 2).contains(&"R201".to_string()),
        "{:?}",
        texts(&s, 2)
    );
    assert!(texts(&s, 0).contains(&"Boxed note".to_string()));
    assert!(
        s.warnings.iter().any(|w| w.contains("missing.kicad_sch")),
        "{:?}",
        s.warnings
    );
    assert_eq!(count(&s, "bus"), 1);
    let p = s.sheets[0].paper.unwrap();
    assert!((p.width() - 420.0).abs() < 1e-9);
}

#[test]
fn a_sheet_that_contains_itself_is_shown_once() {
    let s = schematic("cycle.kicad_sch");
    assert_eq!(s.sheets.len(), 2);
    assert!(
        s.warnings.iter().any(|w| w.contains("contains itself")),
        "{:?}",
        s.warnings
    );
}

/// The files beside `old.sch`.
fn old_project(name: &str) -> Option<Vec<u8>> {
    match name {
        specular_kicad::legacy::CACHE => Some(data("old-cache.lib")),
        "old_sub.sch" => Some(data(name)),
        _ => None,
    }
}

#[test]
fn kicad5_schematic_with_its_library_and_sheets() {
    let s = sch::scene(&data("old.sch"), &old_project, &Limits::default()).expect("schematic");
    assert!(s.warnings.is_empty(), "{:?}", s.warnings);
    assert_eq!(s.release.as_deref(), Some("KiCad 5"));
    let info = s.pcb.as_deref().expect("facts");
    assert_eq!(info.project.as_deref(), Some("Old amplifier"));
    assert_eq!(info.revision.as_deref(), Some("B"));
    assert_eq!(count(&s, "symbol"), 6);
    assert_eq!(count(&s, "power symbol"), 2);
    assert_eq!(count(&s, "wire"), 11);
    assert_eq!(count(&s, "bus"), 1);
    assert_eq!(count(&s, "label"), 6);
    assert_eq!(count(&s, "sheet"), 1);
    assert_eq!(s.sheets.len(), 2);
    assert_eq!(s.sheets[1].name, "/Output/");
    let root = texts(&s, 0);
    for t in [
        "R1",
        "10k",
        "U1A",
        "U1B",
        "LM358",
        "GND",
        "+5V",
        "RESET",
        "DATA",
        "IN",
        "D0",
        "OE",
        "Amplifier\nstage",
        "Output",
        "KiCad 5",
    ] {
        assert!(root.iter().any(|x| x == t), "{t} is not in {root:?}");
    }
    // The hidden reference of a power symbol stays hidden.
    assert!(!root.iter().any(|x| x.contains("PWR")), "{root:?}");
    // The reference the sheet's own path gives, not the one of the sheet by itself.
    assert!(texts(&s, 1).iter().any(|x| x == "R3"));
    let find = |t: &str| {
        s.sheets[0]
            .items
            .iter()
            .find_map(|it| match &it.shape {
                Shape::Text(x) if x.plain() == t => Some(x),
                _ => None,
            })
            .expect("text")
    };
    let mm = |v: f64| v * 0.0254;
    // Above the resistor and to its right, its value below.
    let at = find("R1").transform * specular_vector::kurbo::Point::ORIGIN;
    assert!(
        (at.x - mm(4070.0)).abs() < 1e-6 && (at.y + mm(1954.0)).abs() < 1e-6,
        "{at:?}"
    );
    // Turned by half: its fields are on the other side.
    let at = find("C1").transform * specular_vector::kurbo::Point::ORIGIN;
    assert!(
        (at.x - mm(5085.0)).abs() < 1e-6 && (at.y + mm(2746.0)).abs() < 1e-6,
        "{at:?}"
    );
    assert_eq!(find("C1").halign, specular_vector::HAlign::Right);
    // The bar over an active-low name.
    assert!(find("RESET").paragraphs[0].spans[0].overline);
    assert!(!find("DATA").paragraphs[0].spans[0].overline);

    // Without the library: said, and the wires are there.
    let sub = |n: &str| (n == "old_sub.sch").then(|| data(n));
    let s = sch::scene(&data("old.sch"), &sub, &Limits::default()).expect("schematic");
    assert_eq!(count(&s, "wire"), 11);
    assert!(
        s.warnings
            .iter()
            .any(|w| w.contains("-cache.lib is not beside")),
        "{:?}",
        s.warnings
    );
    // Cut short: said.
    let old = data("old.sch");
    let s =
        sch::scene(&old[..old.len() - 300], &old_project, &Limits::default()).expect("schematic");
    assert!(
        s.warnings.iter().any(|w| w.contains("truncated")),
        "{:?}",
        s.warnings
    );
}

/// A board of 2011: lengths in tenths of mils, layers from the back to the front.
#[test]
fn board_of_before_kicad4() {
    let s = board("old.brd");
    assert!(s.warnings.is_empty(), "{:?}", s.warnings);
    let info = s.pcb.as_ref().unwrap();
    assert_eq!(
        info.generator.as_deref(),
        Some("Pcbnew(2011-05-30 BZR 2946)-stable")
    );
    assert_eq!(
        (info.project.as_deref(), info.revision.as_deref()),
        (Some("Timer"), Some("B"))
    );
    assert_eq!(
        (info.copper_layers, info.nets, info.vias, info.tracks),
        (4, 1, 1, 2)
    );
    assert!((info.thickness_mm.unwrap() - 1.6002).abs() < 1e-9);
    let bounds = |layer: &str, n: usize| match layer_items(&s, layer)[n] {
        Shape::Fill { path, .. } | Shape::Stroke { path, .. } => path.bounding_box(),
        other => panic!("{other:?}"),
    };
    let middle = |layer: &str, n: usize| {
        let c = bounds(layer, n).center();
        // In the file's units, y down as there.
        ((c.x / 0.00254).round(), (-c.y / 0.00254).round())
    };
    // The part is turned a quarter: its pads are above each other, the first below.
    assert_eq!(
        (middle("F.Cu", 0), middle("F.Cu", 1)),
        ((5000.0, 6500.0), (5000.0, 3500.0))
    );
    let pad = bounds("F.Cu", 1);
    assert!((pad.width() - 400.0 * 0.00254).abs() < 1e-6, "{pad:?}");
    assert!((pad.height() - 800.0 * 0.00254).abs() < 1e-6, "{pad:?}");
    // A pad through the board is on each of its four layers; the names of its own stay.
    for layer in ["B.Cu", "Inner", "GND_plane", "F.Mask", "B.Mask"] {
        assert_eq!(middle(layer, 0), (5000.0, 6500.0), "{layer}");
    }
    assert_eq!(middle("Inner", 1), (9000.0, 4250.0));
    // The hole of a via that does not say its drill is the class's.
    let holes = [bounds("Holes", 0).width(), bounds("Holes", 1).width()];
    assert!((holes[0] - 320.0 * 0.00254).abs() < 1e-3, "{holes:?}");
    assert!((holes[1] - 250.0 * 0.00254).abs() < 1e-3, "{holes:?}");
    // Filled with its smallest width around.
    let zone = layer_items(&s, "B.Cu");
    assert!(zone.len() >= 3, "{}", zone.len());
    assert_eq!(texts(&s, 0), ["R1", "TIMER\n2011", "2.0000"]);
    assert_eq!(count(&s, "dimension"), 1);
    let (w, h) = info.size_mm.unwrap();
    assert!(
        (w - 50.8).abs() < 0.4 && (h - 25.4).abs() < 0.4,
        "{w} × {h}"
    );
}

#[test]
fn legacy_and_broken_files() {
    let l = Limits::default();
    let nothing = board("pcbnew4.brd");
    assert_eq!(nothing.release.as_deref(), Some("KiCad 2013"));
    assert_eq!(nothing.item_count(), 0);
    let none = |_: &str| None;
    let empty = sch::scene(&data("legacy.sch"), &none, &l).expect("an empty sheet");
    assert_eq!(empty.release.as_deref(), Some("KiCad 5"));
    assert!(empty.warnings.is_empty(), "{:?}", empty.warnings);
    assert!(matches!(
        pcb::scene(&data("truncated.kicad_pcb"), &l),
        Err(Error::Truncated(_))
    ));
    assert!(matches!(
        pcb::scene(&data("not_kicad.kicad_pcb"), &l),
        Err(Error::NotThisFormat)
    ));
    assert!(matches!(
        sch::scene(&data("board6.kicad_pcb"), &none, &l),
        Err(Error::NotThisFormat)
    ));
    assert!(is_kicad_pcb(&data("board8.kicad_pcb")));
    assert!(is_kicad_sch(&data("sch8.kicad_sch")));
    // Every prefix of a board and a schematic: an error or a scene, never a panic.
    let old = data("old.sch");
    for cut in (0..old.len()).step_by(41) {
        let _ = sch::scene(&old[..cut], &old_project, &l);
    }
    for name in ["board6.kicad_pcb", "sch6.kicad_sch", "old.brd"] {
        let d = data(name);
        for cut in (0..d.len()).step_by(97) {
            let _ = pcb::scene(&d[..cut], &l);
            let _ = sch::scene(&d[..cut], &none, &l);
        }
    }
    // The item cap stops a board early with a warning.
    let small = Limits {
        items: 5,
        ..Limits::default()
    };
    let s = pcb::scene(&data("board6.kicad_pcb"), &small).unwrap();
    assert_eq!(s.sheets[0].items.len(), 5);
    assert!(s.warnings.iter().any(|w| w.contains("left out")));
}

/// What KiCad 5 and older write otherwise: layers by the user's names, zones drawn with a
/// pen, dimensions as lines, vias of the default drill, `%R` and `~` in text.
#[test]
fn boards_of_kicad_5() {
    let board = r#"(kicad_pcb (version 20171130) (host pcbnew 5.1.10)
      (general (thickness 1.6))
      (layers (0 Top signal) (1 In1.Cu power) (31 Bottom signal) (36 B.SilkS user)
        (37 F.SilkS user) (44 Edge.Cuts user) (49 F.Fab user))
      (net 0 "") (net 1 GND)
      (net_class Default "" (clearance 0.2) (trace_width 0.25) (via_dia 0.8) (via_drill 0.4))
      (module R_0805 (layer Top) (tedit 0) (at 100 100 90)
        (fp_text reference R1 (at 0 -1.65 90) (layer F.SilkS)
          (effects (font (size 1 1) (thickness 0.15))))
        (fp_text user "%R ~CS~ 5~~9" (at 0 0 90) (layer F.Fab)
          (effects (font (size 0.5 0.5) (thickness 0.08))))
        (fp_arc (start 0 0) (end 1 0) (angle 90) (layer F.SilkS) (width 0.12))
        (pad 1 smd rect (at -1 0 90) (size 1 1.45) (layers Top F.Paste F.Mask) (net 1 GND))
        (pad 2 thru_hole circle (at 1 0 90) (size 2 2) (drill 1) (layers *.Cu *.Mask)))
      (gr_line (start 90 90) (end 110 90) (layer Edge.Cuts) (width 0.1))
      (target plus (at 95 95) (size 3) (width 0.15) (layer Edge.Cuts))
      (dimension 20 (width 0.3) (layer F.Fab)
        (gr_text "20 mm" (at 100 80) (layer F.Fab) (effects (font (size 1 1) (thickness 0.15))))
        (feature1 (pts (xy 110 90) (xy 110 80)))
        (feature2 (pts (xy 90 90) (xy 90 80)))
        (crossbar (pts (xy 90 80) (xy 110 80))))
      (segment (start 100 100) (end 105 100) (width 0.25) (layer Bottom) (net 1))
      (via (at 105 100) (size 0.8) (layers Top Bottom) (net 1))
      (zone (net 1) (net_name GND) (layer Top) (hatch edge 0.508) (min_thickness 1)
        (fill yes (arc_segments 16))
        (polygon (pts (xy 90 105) (xy 95 105) (xy 95 110) (xy 90 110)))
        (filled_polygon (pts (xy 90 105) (xy 95 105) (xy 95 110) (xy 90 110)))))"#;
    let s = pcb::scene(board.as_bytes(), &Limits::default()).expect("reads");
    assert_eq!(s.release.as_deref(), Some("KiCad 5"));
    assert!(s.warnings.is_empty(), "{:?}", s.warnings);
    let info = s.pcb.as_ref().expect("facts");
    assert_eq!(
        (info.copper_layers, info.holes, info.drill_sizes),
        (3, 2, 2)
    );
    let of = |name: &str| {
        let i = s.layers.iter().position(|l| l.name == name).expect(name);
        let items = s.sheets[0].items.iter();
        items.filter(move |t| t.layer == i as u32).map(|t| &t.shape)
    };
    // The user's names, in KiCad's colours: the pads and the zone with its pen.
    let top = s.layers.iter().find(|l| l.name == "Top").expect("top");
    assert_eq!(top.color, Color::Rgb(200, 52, 52));
    let zone = of("Top").filter_map(|s| match s {
        Shape::Fill { path, .. } => Some(path.bounding_box()),
        _ => None,
    });
    let x0 = zone.map(|b| b.x0).fold(f64::MAX, f64::min);
    assert!((x0 - 89.5).abs() < 0.05, "{x0}");
    assert!(of("Bottom").count() >= 2 && of("In1.Cu").count() == 1);
    let texts: Vec<String> = of("F.Fab")
        .filter_map(|s| match s {
            Shape::Text(t) => Some(t.plain()),
            _ => None,
        })
        .collect();
    assert_eq!(texts, ["R1 CS 5~9", "20 mm"]);
    assert_eq!(of("F.Fab").count(), 5);
}
