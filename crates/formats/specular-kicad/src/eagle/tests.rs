use super::*;

const LAYERS: &str = r#"<layers>
<layer number="1" name="Top" color="4" fill="1" visible="yes" active="yes"/>
<layer number="16" name="Bottom" color="1" fill="1" visible="yes" active="yes"/>
<layer number="17" name="Pads" color="2" fill="1" visible="yes" active="yes"/>
<layer number="18" name="Vias" color="2" fill="1" visible="yes" active="yes"/>
<layer number="19" name="Unrouted" color="6" fill="1" visible="yes" active="yes"/>
<layer number="20" name="Dimension" color="15" fill="1" visible="yes" active="yes"/>
<layer number="21" name="tPlace" color="7" fill="1" visible="yes" active="yes"/>
<layer number="22" name="bPlace" color="7" fill="1" visible="yes" active="yes"/>
<layer number="25" name="tNames" color="7" fill="1" visible="yes" active="yes"/>
<layer number="26" name="bNames" color="7" fill="1" visible="yes" active="yes"/>
<layer number="27" name="tValues" color="7" fill="1" visible="no" active="yes"/>
<layer number="45" name="Holes" color="7" fill="1" visible="yes" active="yes"/>
<layer number="91" name="Nets" color="2" fill="1" visible="yes" active="yes"/>
<layer number="92" name="Busses" color="1" fill="1" visible="yes" active="yes"/>
<layer number="94" name="Symbols" color="4" fill="1" visible="yes" active="yes"/>
<layer number="95" name="Names" color="7" fill="1" visible="yes" active="yes"/>
<layer number="96" name="Values" color="7" fill="1" visible="yes" active="yes"/>
</layers>"#;

fn file(what: &str) -> Vec<u8> {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE eagle SYSTEM \"eagle.dtd\">\n\
         <eagle version=\"7.5.0\"><drawing><settings/><grid distance=\"0.1\"/>{LAYERS}{what}\
         </drawing></eagle>"
    )
    .into_bytes()
}

fn board_file() -> Vec<u8> {
    file(
        r#"<board>
<plain>
<wire x1="0" y1="0" x2="50" y2="0" width="0.1" layer="20"/>
<wire x1="50" y1="0" x2="50" y2="30" width="0.1" layer="20"/>
<wire x1="50" y1="30" x2="0" y2="30" width="0.1" layer="20"/>
<wire x1="0" y1="30" x2="0" y2="0" width="0.1" layer="20"/>
<hole x="3" y="3" drill="3.2"/>
<text x="5" y="25" size="2" layer="21">Rev &gt;1</text>
<dimension x1="0" y1="0" x2="50" y2="0" x3="25" y3="-5" textsize="1.778" layer="20"/>
</plain>
<libraries><library name="rcl"><packages>
<package name="R">
<wire x1="-2" y1="1" x2="2" y2="1" width="0.2" layer="21"/>
<smd name="1" x="-2" y="0" dx="1" dy="2" layer="1"/>
<smd name="2" x="2" y="0" dx="1" dy="2" layer="1" roundness="100"/>
<text x="-2" y="2" size="1.27" layer="25">&gt;NAME</text>
<text x="-2" y="-3" size="1.27" layer="27">&gt;VALUE</text>
</package>
<package name="T">
<pad name="1" x="0" y="0" drill="0.8"/>
<pad name="2" x="5" y="0" drill="0.8" diameter="2" shape="long" rot="R90"/>
</package></packages></library></libraries>
<attributes/><variantdefs/><classes/>
<designrules name="default"><param name="rvPadTop" value="0.25"/>
<param name="rlMinPadTop" value="10mil"/><param name="rlMaxPadTop" value="20mil"/></designrules>
<elements>
<element name="R1" library="rcl" package="R" value="10k" x="10" y="10" rot="R90"/>
<element name="R2" library="rcl" package="R" value="22k" x="30" y="10" smashed="yes" rot="MR0">
<attribute name="NAME" x="31" y="14" size="1" layer="26" rot="MR0"/></element>
<element name="X1" library="rcl" package="T" value="" x="20" y="20"/>
</elements>
<signals>
<signal name="N$1"><contactref element="R1" pad="1"/>
<wire x1="10" y1="8" x2="20" y2="8" width="0.4" layer="1"/>
<wire x1="20" y1="8" x2="20" y2="20" width="0.4" layer="16" curve="-90"/>
<via x="20" y="8" extent="1-16" drill="0.6"/>
<wire x1="20" y1="20" x2="30" y2="10" width="0" layer="19" extent="1-1"/>
</signal>
<signal name="GND"><polygon width="0.3" layer="16"><vertex x="1" y="1"/><vertex x="49" y="1"/>
<vertex x="49" y="29"/><vertex x="1" y="29"/></polygon></signal>
</signals></board>"#,
    )
}

fn boxes(s: &VectorScene, layer: &str) -> Vec<Rect> {
    let at = s.layers.iter().position(|l| l.name == layer).unwrap() as u32;
    (s.sheets[0].items.iter())
        .filter(|i| i.layer == at)
        .filter_map(|i| match &i.shape {
            Shape::Fill { path, .. } | Shape::Stroke { path, .. } => Some(path.bounding_box()),
            _ => None,
        })
        .collect()
}

fn texts(s: &VectorScene, sheet: usize) -> Vec<(String, Point, f64)> {
    (s.sheets[sheet].items.iter())
        .filter_map(|i| match &i.shape {
            Shape::Text(t) => {
                let o = t.transform * Point::ORIGIN;
                let d = t.transform * Point::new(1.0, 0.0) - o;
                Some((t.plain(), o, d.y.atan2(d.x).to_degrees()))
            }
            _ => None,
        })
        .collect()
}

fn near(a: Rect, b: [f64; 4]) -> bool {
    let a = [a.x0, a.y0, a.x1, a.y1];
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.02)
}

#[test]
fn tells_its_files() {
    let b = board_file();
    assert!(is_eagle(&b));
    assert_eq!(is_board(&b), Some(true));
    assert!(!is_eagle(b"(kicad_pcb (version 4)"));
    assert!(is_binary(&[0x10, 0, 2, 0, 9, 0, 0, 0, 5, 11]));
    assert!(!is_binary(b"\x10\0nothing"));
    assert_eq!(Rot::read("SMR270").deg, 270.0);
    assert!(Rot::read("SMR270").mirror && Rot::read("SMR270").spin);
    assert_eq!(Rot::read("R22.5").deg, 22.5);
}

#[test]
fn boards_are_placed_and_measured() {
    let s = scene(&board_file(), &Limits::default()).unwrap();
    let info = s.pcb.as_ref().unwrap();
    let (w, h) = info.size_mm.unwrap();
    // The dimension is on the outline's layer; so is its height of the board.
    assert!((w - 50.1).abs() < 0.3 && h > 30.0, "{w} × {h}");
    assert_eq!((info.components, info.nets, info.tracks), (3, 2, 2));
    assert_eq!((info.vias, info.holes, info.copper_layers), (1, 4, 2));
    // R1 stands on end: its pads are over and under its centre.
    let top = boxes(&s, "Top");
    assert!(
        top.iter().any(|r| near(*r, [9.0, 7.5, 11.0, 8.5])),
        "{top:?}"
    );
    // R2 is on the other side, so its pads are too.
    let bottom = boxes(&s, "Bottom");
    assert!(
        bottom.iter().any(|r| near(*r, [31.5, 9.0, 32.5, 11.0])),
        "{bottom:?}"
    );
    // The copper round a drilled hole comes from the rules: 0.8 + 2 × 0.254.
    let pads = boxes(&s, "Pads");
    assert!(
        pads.iter()
            .any(|r| near(*r, [19.346, 19.346, 20.654, 20.654])),
        "{pads:?}"
    );
    // A long one, turned: twice as high as wide.
    assert!(
        pads.iter().any(|r| near(*r, [24.0, 18.0, 26.0, 22.0])),
        "{pads:?}"
    );
    let t = texts(&s, 0);
    let find = |w: &str| t.iter().find(|t| t.0 == w).unwrap();
    assert!((find("R1").2 - 90.0).abs() < 1e-6);
    let r2 = find("R2");
    assert!((r2.1.x - 31.0).abs() < 1e-6 && (r2.2.abs() - 180.0).abs() < 1e-6);
    assert!(find("50.00").1.y < -4.0);
    assert!(t.iter().any(|t| t.0 == "Rev >1"));
    assert!(!s.layers.iter().find(|l| l.name == "tValues").unwrap().on);
    assert!(s.warnings.iter().any(|w| w == POURS));
}

#[test]
fn arcs_bend_the_right_way() {
    // A quarter turn counter-clockwise from (1, 0) to (0, 1) goes round the origin.
    let mut p = BezPath::new();
    let (a, b) = (Point::new(1.0, 0.0), Point::new(0.0, 1.0));
    p.move_to(a);
    bend(&mut p, a, b, 90.0);
    let r = p.bounding_box();
    assert!(r.x1 < 1.001 && r.y1 < 1.001 && r.x0 > -0.001 && r.y0 > -0.001);
    assert!(p.perimeter(1e-4) > 1.57 && p.perimeter(1e-4) < 1.572);
    // Clockwise, three quarters the other way.
    let mut p = BezPath::new();
    p.move_to(a);
    bend(&mut p, a, b, -270.0);
    assert!((p.perimeter(1e-4) - 1.5 * std::f64::consts::PI).abs() < 0.01);
    let r = p.bounding_box();
    assert!(
        (r.x0 + 1.0).abs() < 0.01 && (r.y0 + 1.0).abs() < 0.01,
        "{r:?}"
    );
}

#[test]
fn schematics_have_sheets_symbols_and_names() {
    let s = scene(
        &file(
            r#"<schematic><description/><libraries><library name="my"><packages/><symbols>
<symbol name="GATE"><rectangle x1="-5" y1="-5" x2="5" y2="5" layer="94"/>
<pin name="!OE" x="-10.16" y="0" length="middle" function="dot"/>
<pin name="Y" x="10.16" y="0" length="middle" rot="R180"/>
<text x="-5" y="6" size="1.778" layer="95">&gt;NAME</text>
<text x="-5" y="-8" size="1.778" layer="96">&gt;VALUE</text></symbol>
<symbol name="FRAME"><frame x1="0" y1="0" x2="100" y2="80" columns="4" rows="2" layer="94"/>
<text x="80" y="5" size="2" layer="94">&gt;SHEET</text></symbol></symbols>
<devicesets><deviceset name="74*00"><gates><gate name="A" symbol="GATE" x="0" y="0"/>
<gate name="B" symbol="GATE" x="0" y="0"/></gates><devices><device name="D" package="SO">
<connects><connect gate="A" pin="!OE" pad="1"/><connect gate="A" pin="Y" pad="3 4"/></connects>
<technologies><technology name="HC"/></technologies></device></devices></deviceset>
<deviceset name="F"><gates><gate name="G$1" symbol="FRAME" x="0" y="0"/></gates>
<devices><device name=""/></devices></deviceset></devicesets></library></libraries>
<parts><part name="IC1" library="my" deviceset="74*00" device="D" technology="HC"/>
<part name="FRAME1" library="my" deviceset="F" device=""/></parts>
<sheets><sheet><plain/><instances><instance part="IC1" gate="A" x="50" y="40"/>
<instance part="FRAME1" gate="G$1" x="0" y="0"/></instances><busses/>
<nets><net name="CLK" class="0"><segment><pinref part="IC1" gate="A" pin="Y"/>
<wire x1="60.16" y1="40" x2="80" y2="40" width="0.1524" layer="91"/>
<junction x="80" y="40"/><label x="70" y="40" size="1.778" layer="95"/></segment></net></nets>
</sheet><sheet><description>Power</description><plain/><instances>
<instance part="IC1" gate="B" x="20" y="20" smashed="yes" rot="MR0">
<attribute name="NAME" x="24" y="30" size="1.778" layer="95" rot="MR0"/></instance></instances>
<busses/><nets/></sheet></sheets></schematic>"#,
        ),
        &Limits::default(),
    )
    .unwrap();
    assert_eq!(s.sheets.len(), 2);
    assert_eq!((&*s.sheets[0].name, &*s.sheets[1].name), ("1", "Power"));
    let t = texts(&s, 0);
    let find = |w: &str| {
        t.iter()
            .find(|t| t.0 == w)
            .unwrap_or_else(|| panic!("{w}: {t:?}"))
    };
    find("IC1A");
    find("74HC00D");
    find("1/2");
    find("CLK");
    // The number of the first of a pin's pads, on the line; the pin's name inside.
    // (The frame counts its columns, too.)
    let threes: Vec<f64> = t.iter().filter(|t| t.0 == "3").map(|t| t.1.x).collect();
    assert!(
        threes.iter().any(|x| (x - 55.58).abs() < 0.01),
        "{threes:?}"
    );
    assert!((find("Y").1.x - 53.81).abs() < 0.01 && find("Y").2.abs() < 1e-6);
    assert!(
        t.iter().filter(|t| t.0 == "A").count() == 2,
        "rows of the frame"
    );
    // Mirrored, but still to be read, from the other side of its point.
    let t = texts(&s, 1);
    let name = t.iter().find(|t| t.0 == "IC1B").unwrap();
    assert!(name.2.abs() < 1e-6);
    let info = s.pcb.as_ref().unwrap();
    assert_eq!((info.sheets, info.nets, info.components), (2, 1, 2));
}

#[test]
fn broken_files_are_told() {
    let e = scene(b"<eagle version=\"7\"><drawing>", &Limits::default()).unwrap_err();
    assert!(matches!(e, Error::Malformed(_)));
    let e = scene(&file("<library/>"), &Limits::default()).unwrap_err();
    assert!(matches!(e, Error::Malformed(_)));
}

#[test]
fn a_library_has_a_page_per_part() {
    let b = file(
        r#"<library><packages><package name="R0603">
<smd name="1" x="-0.8" y="0" dx="0.8" dy="0.9" layer="1"/>
<text x="0" y="1" size="1.27" layer="25">&gt;NAME</text></package></packages>
<symbols><symbol name="R"><wire x1="-2" y1="1" x2="2" y2="1" width="0.2" layer="94"/>
<pin name="A" x="-7.62" y="0" visible="off" length="middle"/></symbol></symbols></library>"#,
    );
    assert_eq!(is_board(&b), Some(false));
    let s = scene(&b, &Limits::default()).unwrap();
    let names: Vec<_> = s.sheets.iter().map(|s| &*s.name).collect();
    assert_eq!(names, ["R", "R0603"]);
    assert_eq!(texts(&s, 1)[0].0, ">NAME");
    assert_eq!(s.pcb.unwrap().components, 2);
}
