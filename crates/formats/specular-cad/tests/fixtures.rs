//! Hand-made fixtures (tests/data/*.dxf): what each entity becomes.

use kurbo::{Point, Rect, Shape as _};
use specular_cad::{CadError, Limits, is_dxf, parse, parse_header_only};
use specular_vector::{Color, Item, Shape, SheetKind, VectorScene};

const ENTITIES: &[u8] = include_bytes!("data/entities.dxf");
const R12: &[u8] = include_bytes!("data/r12.dxf");
const LAYOUT: &[u8] = include_bytes!("data/layout.dxf");

fn scene(bytes: &[u8]) -> VectorScene {
    parse(bytes, &Limits::default()).unwrap()
}

fn bounds(it: &Item) -> Rect {
    match &it.shape {
        Shape::Stroke { path, .. } | Shape::Fill { path, .. } | Shape::Picture { path, .. } => {
            path.bounding_box()
        }
        Shape::Point(p) | Shape::Dot(p, _) => Rect::from_points(*p, *p),
        Shape::Text(t) => {
            let o = t.transform * Point::ZERO;
            Rect::from_points(o, o)
        }
    }
}

fn near(a: Rect, b: Rect) -> bool {
    (a.x0 - b.x0).abs() < 1e-6
        && (a.y0 - b.y0).abs() < 1e-6
        && (a.x1 - b.x1).abs() < 1e-6
        && (a.y1 - b.y1).abs() < 1e-6
}

fn count(s: &VectorScene, ty: &str) -> u64 {
    s.counts.iter().find(|c| c.0 == ty).map_or(0, |c| c.1)
}

#[test]
fn sniffing() {
    assert!(is_dxf(ENTITIES));
    assert!(is_dxf(R12));
    assert!(!is_dxf(b"\x89PNG\r\n\x1a\n"));
    assert!(matches!(
        parse(b"hello world", &Limits::default()),
        Err(CadError::NotDxf)
    ));
    assert!(parse(b"", &Limits::default()).is_err());
}

/// A picture in a block placed twice as large: where its corners go and which file it is.
#[test]
fn pictures() {
    let dxf = "0\nSECTION\n2\nBLOCKS\n0\nBLOCK\n2\nB\n10\n0\n20\n0\n0\nIMAGE\n8\n0\n10\n1\n20\n2\n\
               11\n0.5\n21\n0\n12\n0\n22\n0.5\n13\n40\n23\n20\n340\nAF\n283\n20\n0\nENDBLK\n0\nENDSEC\n\
               0\nSECTION\n2\nENTITIES\n0\nINSERT\n8\n0\n2\nB\n10\n0\n20\n0\n41\n2\n42\n2\n0\nENDSEC\n\
               0\nSECTION\n2\nOBJECTS\n0\nIMAGEDEF\n5\nAF\n1\nC:\\plans\\site.png\n0\nENDSEC\n0\nEOF\n";
    let s = scene(dxf.as_bytes());
    let Shape::Picture {
        picture,
        to,
        opacity,
        ..
    } = &s.sheets[0].items[0].shape
    else {
        panic!("{:?}", s.sheets[0].items);
    };
    assert_eq!(
        (picture.name.as_str(), *opacity),
        ("C:\\plans\\site.png", 204)
    );
    assert!(near(
        bounds(&s.sheets[0].items[0]),
        Rect::new(2.0, 4.0, 42.0, 24.0)
    ));
    // The first pixel is at the top left.
    assert_eq!(*to * Point::ZERO, Point::new(2.0, 24.0));
    assert_eq!(*to * Point::new(1.0, 1.0), Point::new(42.0, 4.0));
}

#[test]
fn header() {
    let h = parse_header_only(ENTITIES).unwrap();
    assert_eq!(h.version, "AC1015");
    assert_eq!(h.release.as_deref(), Some("AutoCAD 2000"));
    assert!(!h.binary);
    assert_eq!(h.units.code, 4);
    assert_eq!(h.extents, Some(Rect::new(-10.0, -10.0, 40.0, 20.0)));
    let s = scene(ENTITIES);
    assert_eq!(s.format, "DXF");
    assert_eq!(s.units.code, 4);
}

#[test]
fn counts_are_as_stored() {
    let s = scene(ENTITIES);
    // Block definitions count once; the ATTRIB under an INSERT does not.
    assert_eq!(count(&s, "INSERT"), 5);
    assert_eq!(count(&s, "ARC"), 2);
    assert_eq!(count(&s, "LINE"), 2);
    assert_eq!(count(&s, "ATTDEF"), 1);
    assert_eq!(count(&s, "ATTRIB"), 0);
    assert_eq!(count(&s, "SEQEND"), 0);
}

#[test]
fn layers_colours_and_linetypes() {
    let s = scene(ENTITIES);
    let walls = s.layer_index("walls").unwrap();
    let l = &s.layers[walls as usize];
    assert_eq!(l.color, Color::Rgb(255, 0, 0));
    assert_eq!(l.lineweight, 50);
    let off = &s.layers[s.layer_index("Off").unwrap() as usize];
    assert!(!off.on, "a negative colour switches the layer off");
    assert_eq!(off.color, Color::Rgb(0, 255, 0));
    assert!(s.layers[s.layer_index("Frozen").unwrap() as usize].frozen);
    let dashed = s
        .linetypes
        .iter()
        .position(|t| t.name.eq_ignore_ascii_case("DASHED"))
        .unwrap() as u32;
    assert_eq!(s.linetypes[dashed as usize].pattern, vec![0.5, -0.25]);

    // The LINE on Walls: BYLAYER red, the layer's dashes at $LTSCALE.
    let model = &s.sheets[0];
    let line = &model.items[0];
    assert_eq!(line.layer, walls);
    assert_eq!(line.color, Color::Rgb(255, 0, 0));
    match &line.shape {
        Shape::Stroke { dash: Some(d), .. } => {
            assert_eq!(d.linetype, dashed);
            assert!((d.scale - 2.0).abs() < 1e-12);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn curves_and_ocs() {
    let s = scene(ENTITIES);
    let items = &s.sheets[0].items;
    // CIRCLE (5, 5) r 2.
    assert!(near(bounds(&items[1]), Rect::new(3.0, 3.0, 7.0, 7.0)));
    // ARC with extrusion (0, 0, -1): centre (3, 0) lands at (-3, 0), mirrored.
    assert!(near(bounds(&items[2]), Rect::new(-4.0, 0.0, -3.0, 1.0)));
    // LWPOLYLINE with a bulge of 1 (a half circle below) and width 0.2: a fill.
    let Shape::Fill { .. } = &items[3].shape else {
        panic!("{:?}", items[3].shape)
    };
    assert!(near(bounds(&items[3]), Rect::new(-0.1, 7.9, 8.0, 10.1)));
}

#[test]
fn text_and_mtext() {
    let s = scene(ENTITIES);
    let items = &s.sheets[0].items;
    let Shape::Text(t) = &items[4].shape else {
        panic!()
    };
    assert_eq!(t.plain(), "Hello");
    assert!((t.paragraphs[0].spans[0].height - 2.5).abs() < 1e-12);
    let Shape::Text(m) = &items[5].shape else {
        panic!()
    };
    assert_eq!(m.plain(), "Bold\nred text");
    assert_eq!(m.wrap, 20.0);
    let bold = &m.paragraphs[0].spans[0];
    assert!(bold.bold);
    assert_eq!(bold.family.as_deref(), Some("Arial"));
    let red = &m.paragraphs[1].spans[0];
    assert_eq!(red.text, "red");
    assert_eq!(red.color, Some(Color::Rgb(255, 0, 0)));
    assert_eq!(m.paragraphs[1].spans[1].color, None);
}

#[test]
fn solid_hatch() {
    let s = scene(ENTITIES);
    let h = &s.sheets[0].items[6];
    assert_eq!(h.color, Color::Rgb(0, 255, 0));
    let Shape::Fill { .. } = &h.shape else {
        panic!("{:?}", h.shape)
    };
    assert!(near(bounds(h), Rect::new(30.0, 0.0, 34.0, 4.0)));
}

#[test]
fn inserts() {
    let s = scene(ENTITIES);
    let items = &s.sheets[0].items;
    let walls = s.layer_index("Walls").unwrap();
    // Door (base (1, 0)) at (20, 0), two columns 5 apart: layer-0 entities move to Walls,
    // BYBLOCK takes the reference's green.
    for (k, x) in [(7, 20.0), (9, 25.0)] {
        assert_eq!(items[k].layer, walls);
        assert_eq!(items[k].color, Color::Rgb(0, 255, 0));
        assert!(near(bounds(&items[k]), Rect::new(x, 0.0, x + 2.0, 0.0)));
    }
    // The attribute, BYLAYER on Walls.
    let Shape::Text(a) = &items[11].shape else {
        panic!()
    };
    assert_eq!(a.plain(), "D7");
    assert_eq!(items[11].color, Color::Rgb(255, 0, 0));
    // Outer → Door, nested.
    assert!(near(bounds(&items[12]), Rect::new(0.0, -5.0, 2.0, -5.0)));
    // A block that inserts itself is drawn once, with a warning.
    assert!(near(bounds(&items[14]), Rect::new(-6.0, -1.0, -4.0, 1.0)));
    assert!(s.warnings.iter().any(|w| w.contains("contains itself")));
    // POINT on a layer that is off: still an item (the viewer hides the layer).
    assert_eq!(items.len(), 16);
    let Shape::Point(p) = items[15].shape else {
        panic!()
    };
    assert_eq!(p, Point::new(2.0, 2.0));
}

#[test]
fn extents() {
    let s = scene(ENTITIES);
    let m = &s.sheets[0];
    assert_eq!(m.kind, SheetKind::Model);
    assert_eq!(m.file_extents, Some(Rect::new(-10.0, -10.0, 40.0, 20.0)));
    let e = m.extents.unwrap();
    assert!(near(e, Rect::new(-6.0, -5.0, 34.0, 15.0)), "{e:?}");
}

#[test]
fn r12_and_code_page() {
    let s = scene(R12);
    assert_eq!(s.version, "AC1009");
    assert_eq!(s.release.as_deref(), Some("AutoCAD R11/R12"));
    assert_eq!(s.codepage.as_deref(), Some("ANSI_1252"));
    let items = &s.sheets[0].items;
    let Shape::Text(t) = &items[0].shape else {
        panic!()
    };
    assert_eq!(t.plain(), "Café ° ⌀10");
    // Closed POLYLINE: a half circle from (0, 0) to (2, 0) bulging down, then straight.
    assert!(near(bounds(&items[1]), Rect::new(0.0, -1.0, 2.0, 2.0)));
    assert_eq!(count(&s, "POLYLINE"), 1);
    assert_eq!(count(&s, "VERTEX"), 0);
}

#[test]
fn paper_space_and_viewports() {
    let s = scene(LAYOUT);
    assert_eq!(s.sheets.len(), 2);
    let l = &s.sheets[1];
    assert_eq!(l.kind, SheetKind::Layout);
    assert_eq!(l.name, "Layout1");
    assert_eq!(l.paper, Some(Rect::new(0.0, 0.0, 297.0, 210.0)));
    assert_eq!(l.items.len(), 1);
    // The sheet's own viewport (id 1) is not a view; the other shows model (50, 25) at
    // paper (150, 100), 50 model units in 100 mm.
    assert_eq!(l.viewports.len(), 1);
    let v = &l.viewports[0];
    assert!(near(v.paper, Rect::new(50.0, 50.0, 250.0, 150.0)));
    let c = v.transform * Point::new(50.0, 25.0);
    assert!((c - Point::new(150.0, 100.0)).hypot() < 1e-9);
    let one = v.transform * Point::new(51.0, 25.0) - c;
    assert!((one.hypot() - 2.0).abs() < 1e-9);
}

#[test]
fn limits() {
    // Too many items.
    let small = Limits {
        max_items: 3,
        ..Limits::default()
    };
    assert!(matches!(parse(ENTITIES, &small), Err(CadError::TooLarge)));
    // Nesting: Outer → Door is two deep.
    let shallow = Limits {
        max_depth: 1,
        ..Limits::default()
    };
    let s = parse(ENTITIES, &shallow).unwrap();
    assert!(s.warnings.iter().any(|w| w.contains("nested too deeply")));
    assert_eq!(s.sheets[0].items.len(), 14);
    // Arrays: the two-column INSERT is cut to one copy.
    let one = Limits {
        max_array: 1,
        ..Limits::default()
    };
    let s = parse(ENTITIES, &one).unwrap();
    assert!(s.warnings.iter().any(|w| w.contains("cut to 1")));
    assert_eq!(s.sheets[0].items.len(), 14);
}

/// A dimension without the block AutoCAD would have drawn it in is drawn from its points.
#[test]
fn dimensions_without_a_picture() {
    let of = |body: &str| {
        let text = format!(
            "0\nSECTION\n2\nTABLES\n0\nTABLE\n2\nDIMSTYLE\n0\nDIMSTYLE\n2\nISO\n140\n3\n41\n2\n271\n1\n0\nENDTAB\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n0\nDIMENSION\n8\n0\n3\nISO\n{body}\n0\nENDSEC\n0\nEOF\n"
        );
        let s = scene(text.as_bytes());
        let items: Vec<Item> = s.sheets[0].items.clone();
        let said = items.iter().find_map(|i| match &i.shape {
            Shape::Text(t) => Some(t.plain()),
            _ => None,
        });
        let all = items.iter().map(bounds).reduce(|a, b| a.union(b));
        (said.unwrap_or_default(), all.unwrap_or_default(), items)
    };
    // From (20, 90) to (120, 90), the line at y = 110.
    let flat = "70\n32\n10\n120\n20\n110\n13\n20\n23\n90\n14\n120\n24\n90";
    let (said, all, items) = of(flat);
    assert_eq!(said, "100");
    assert!((all.x0 - 20.0).abs() < 1e-6 && (all.x1 - 120.0).abs() < 1e-6);
    assert!((all.y1 - 111.25).abs() < 1.8, "{all:?}");
    let fills = items
        .iter()
        .filter(|i| matches!(i.shape, Shape::Fill { .. }));
    assert_eq!(fills.count(), 2, "an arrow at each end");
    // Upright, by what the drafter wrote.
    let (said, ..) = of(&format!("{flat}\n50\n0\n1\n<> mm (4x)"));
    assert_eq!(said, "100 mm (4x)");
    let (said, ..) = of("70\n36\n10\n150\n20\n100\n15\n170\n25\n115");
    assert_eq!(said, "R25");
    let (said, ..) = of("70\n35\n10\n150\n20\n100\n15\n170\n25\n115");
    assert_eq!(said, "⌀25");
    // A right angle at the origin.
    let (said, all, _) = of("70\n37\n10\n7\n20\n7\n13\n5\n23\n0\n14\n0\n24\n5\n15\n0\n25\n0");
    assert_eq!(said, "90°");
    assert!(all.x0 > -1.0 && all.y0 > -1.0, "{all:?}");
}

/// The view of an R12 viewport is in its extended data.
#[test]
fn viewports_of_r12() {
    let dxf = "0\nSECTION\n2\nTABLES\n0\nTABLE\n2\nLAYER\n0\nLAYER\n2\nDIMS\n70\n0\n62\n3\n6\nCONTINUOUS\n0\nENDTAB\n0\nENDSEC\n\
        0\nSECTION\n2\nENTITIES\n0\nLINE\n8\nDIMS\n10\n0\n20\n0\n11\n10\n21\n10\n\
        0\nVIEWPORT\n8\n0\n67\n1\n10\n100\n20\n50\n40\n40\n41\n20\n68\n2\n69\n2\n\
        1001\nACAD\n1000\nMVIEW\n1002\n{\n1070\n16\n1010\n1\n1020\n2\n1030\n0\n1010\n0\n1020\n0\n1030\n1\n\
        1040\n90\n1040\n10\n1040\n4\n1040\n3\n1040\n50\n1070\n0\n1002\n{\n1003\nDIMS\n1002\n}\n1002\n}\n\
        0\nENDSEC\n0\nEOF\n";
    let s = scene(dxf.as_bytes());
    assert!(s.warnings.is_empty(), "{:?}", s.warnings);
    let vp = &s.sheets[1].viewports[0];
    assert_eq!(s.layers[vp.frozen_layers[0] as usize].name, "DIMS");
    // The middle of the view, and ten units of its height right of it, turned up.
    let at = |x, y| vp.transform * kurbo::Point::new(x, y);
    assert!(at(5.0, 5.0).distance(kurbo::Point::new(100.0, 50.0)) < 1e-9);
    assert!(at(10.0, 5.0).distance(kurbo::Point::new(100.0, 60.0)) < 1e-9);
}

/// Letters along an arc: over it with their feet to the centre, and under it the other way.
#[test]
fn text_along_an_arc() {
    let entity = |more: &str| {
        format!(
            "0\nSECTION\n2\nENTITIES\n0\nARCALIGNEDTEXT\n8\n0\n1\nAB C\n2\nArial\n7\nStandard\n10\n5\n20\n0\n\
             40\n10\n41\n1\n42\n1\n43\n0\n44\n0.5\n45\n0\n46\n0\n50\n0\n51\n180\n70\n0\n{more}0\nENDSEC\n0\nEOF\n"
        )
    };
    let letters = |more: &str| -> Vec<(String, f64, f64)> {
        let s = scene(entity(more).as_bytes());
        assert!(s.warnings.is_empty(), "{:?}", s.warnings);
        let of = |i: &Item| match &i.shape {
            Shape::Text(t) => {
                let at = t.transform * kurbo::Point::ORIGIN - kurbo::Point::new(5.0, 0.0);
                (
                    t.paragraphs[0].spans[0].text.clone(),
                    at.atan2().to_degrees(),
                    at.hypot(),
                )
            }
            other => panic!("{other:?}"),
        };
        s.sheets[0].items.iter().map(of).collect()
    };
    let over = letters("71\n2\n72\n4\n73\n1\n");
    assert_eq!(over.iter().map(|l| l.0.as_str()).collect::<String>(), "ABC");
    assert!(over.iter().all(|l| (l.2 - 10.5).abs() < 1e-9), "{over:?}");
    // From the left to the right about the top, and evenly.
    assert!(
        over[0].1 > 90.0 && over[1].1 < over[0].1 && over[2].1 < 90.0,
        "{over:?}"
    );
    assert!((over[0].1 + over[2].1 - 180.0).abs() < 1e-9, "{over:?}");
    let under = letters("71\n1\n72\n2\n73\n2\n");
    assert!(under.iter().all(|l| (l.2 - 9.5).abs() < 1e-9), "{under:?}");
    assert!(under[0].1 < under[1].1 && under[0].1 < 5.0, "{under:?}");
    // Fitted: the outer edges of the first and last letters are the arc's ends.
    let fit = letters("71\n2\n72\n1\n73\n1\n");
    let half = (0.4f64 / 10.5).to_degrees();
    assert!(
        (fit[0].1 - (180.0 - half)).abs() < 1e-9 && (fit[2].1 - half).abs() < 1e-9,
        "{fit:?}"
    );
}

/// What looks at model space from the side shows it from the side, and a block turned out of
/// the plan view keeps its heights.
#[test]
fn views_from_the_side() {
    let line = "0\nLINE\n8\n0\n10\n0\n20\n5\n30\n0\n11\n10\n21\n7\n31\n20\n";
    let block = "0\nBLOCK\n2\nB\n70\n0\n10\n0\n20\n0\n30\n0\n\
                 0\nLINE\n8\n0\n10\n0\n20\n0\n30\n0\n11\n1\n21\n2\n31\n3\n0\nENDBLK\n";
    let insert = "0\nINSERT\n8\n0\n2\nB\n10\n0\n20\n0\n30\n0\n210\n1\n220\n0\n230\n0\n";
    let viewport = |n: i32, from: &str| {
        format!(
            "0\nVIEWPORT\n8\n0\n67\n1\n10\n100\n20\n50\n40\n60\n41\n40\n68\n{n}\n69\n{n}\n12\n5\n22\n10\n\
             {from}17\n0\n27\n0\n37\n0\n45\n40\n"
        )
    };
    let front = viewport(2, "16\n0\n26\n-3\n36\n0\n");
    let dxf = format!(
        "0\nSECTION\n2\nBLOCKS\n{block}0\nENDSEC\n0\nSECTION\n2\nENTITIES\n{line}{insert}{front}{}{front}\
         0\nENDSEC\n0\nEOF\n",
        viewport(3, "16\n0\n26\n0\n36\n1\n")
    );
    let s = scene(dxf.as_bytes());
    assert!(s.warnings.is_empty(), "{:?}", s.warnings);
    let boxes = |items: &[Item]| items.iter().map(bounds).collect::<Vec<_>>();
    // Heights upwards along the block's own y, which is up there.
    let plan = boxes(&s.sheets[0].items);
    assert!(near(plan[0], Rect::new(0.0, 5.0, 10.0, 7.0)), "{plan:?}");
    assert!(near(plan[1], Rect::new(0.0, 0.0, 3.0, 1.0)), "{plan:?}");
    assert_eq!(s.sheets[0].views.len(), 1);
    let side = boxes(&s.sheets[0].views[0]);
    assert!(near(side[0], Rect::new(0.0, 0.0, 10.0, 20.0)), "{side:?}");
    assert!(near(side[1], Rect::new(0.0, 0.0, 3.0, 2.0)), "{side:?}");
    let views: Vec<_> = s.sheets[1].viewports.iter().map(|v| v.view).collect();
    assert_eq!(views, [Some(0), None, Some(0)]);
    let at = s.sheets[1].viewports[0].transform * Point::new(5.0, 10.0);
    assert!(at.distance(Point::new(100.0, 50.0)) < 1e-9, "{at:?}");
    // Counted once: two lines, whatever looks at them.
    assert_eq!(s.layers[0].items, 2);
    assert_eq!(count(&s, "LINE"), 2);
}

/// Hyperlinks (extended data of PE_URL) cover what their entity draws, blocks included, and
/// show through a layout's viewports; texts are where they are drawn.
#[test]
fn hyperlinks_and_texts_have_their_places() {
    let url = |to: &str| format!("1001\nPE_URL\n1000\n{to}\n1002\n{{\n1000\nseen\n1002\n}}\n");
    let dxf = [
        "0\nSECTION\n2\nBLOCKS\n0\nBLOCK\n2\nB\n70\n0\n10\n0\n20\n0\n",
        "0\nLINE\n8\n0\n10\n0\n20\n0\n11\n2\n21\n1\n0\nENDBLK\n0\nENDSEC\n",
        "0\nSECTION\n2\nENTITIES\n",
        "0\nLINE\n8\n0\n10\n10\n20\n10\n11\n30\n21\n20\n",
        &url("https://example.com/a"),
        "0\nINSERT\n8\n0\n2\nB\n10\n100\n20\n50\n41\n10\n42\n10\n43\n10\n",
        &url("b.dwg"),
        "0\nTEXT\n8\nT\n10\n40\n20\n0\n40\n5\n1\nPUMP 7\n",
        "0\nENDSEC\n0\nEOF\n",
    ]
    .concat();
    let s = scene(dxf.as_bytes());
    let links = s.links_on(0);
    assert_eq!(
        links,
        [
            (Rect::new(10.0, 10.0, 30.0, 20.0), "https://example.com/a"),
            (Rect::new(100.0, 50.0, 120.0, 60.0), "b.dwg"),
        ]
    );
    let layer = s.layers.iter().position(|l| l.name == "T").unwrap();
    let fonts = specular_vector::fonts::Fonts::bundled_only();
    let ready = specular_vector::prep::prepare(std::sync::Arc::new(s), &fonts, Default::default());
    let all = ready.sheets[0].labels(&[], 10);
    let [(text, at)] = all[..] else {
        panic!("{all:?}");
    };
    assert_eq!(text, "PUMP 7");
    assert!(
        at.x0 > 39.0 && at.x0 < 42.0 && at.y0 > -0.5 && at.y1 < 6.0,
        "{at:?}"
    );
    let mut shown = vec![true; layer + 1];
    shown[layer] = false;
    assert!(ready.sheets[0].labels(&shown, 10).is_empty());
}
