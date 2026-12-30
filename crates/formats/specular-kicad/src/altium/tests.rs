use specular_office::fixture::cfb;
use specular_vector::kurbo::Shape as _;
use specular_vector::{Color, Shape, VectorScene};

use super::{Props, What, scene, what};
use crate::Limits;

/// Records of properties as a schematic keeps them.
fn listed(all: &[&str]) -> Vec<u8> {
    let mut out = Vec::new();
    for one in all {
        out.extend((one.len() as u32 + 1).to_le_bytes());
        out.extend(one.as_bytes());
        out.push(0);
    }
    out
}

/// A length on a board, given in mil.
fn mil(v: f64) -> [u8; 4] {
    ((v * 10_000.0) as i32).to_le_bytes()
}

/// A binary record: its kind, then bodies with their lengths.
fn record(kind: u8, bodies: &[Vec<u8>]) -> Vec<u8> {
    let mut out = vec![kind];
    for b in bodies {
        out.extend((b.len() as u32).to_le_bytes());
        out.extend(b);
    }
    out
}

/// What every body starts with: layer, flags, net, pour, component.
fn head(layer: u8, pour: u16, part: u16) -> Vec<u8> {
    let mut b = vec![layer, 4, 0, 0, 0];
    b.extend(pour.to_le_bytes());
    b.extend(part.to_le_bytes());
    b.extend([0xff; 4]);
    b
}

fn track(layer: u8, pour: u16, at: [f64; 4], wide: f64) -> Vec<u8> {
    let mut b = head(layer, pour, 0xffff);
    for v in at.into_iter().chain([wide]) {
        b.extend(mil(v));
    }
    b.extend([0; 3]);
    record(4, &[b])
}

fn pad(layer: u8, x: f64, y: f64, (w, h): (f64, f64), hole: f64, shape: u8, turn: f64) -> Vec<u8> {
    let mut b = head(layer, 0xffff, 0);
    for v in [x, y, w, h, w, h, w, h, hole] {
        b.extend(mil(v));
    }
    b.extend([shape; 3]);
    b.extend(turn.to_le_bytes());
    b.push(1);
    b.resize(114, 0);
    let name = vec![1, b'1'];
    record(2, &[name, vec![], vec![], vec![], b, vec![]])
}

fn region(layer: u8, pour: u16, about: &str, rings: &[&[(f64, f64)]], round: bool) -> Vec<u8> {
    let mut b = head(layer, pour, 0xffff);
    b.push(0);
    b.extend((rings.len() as u16 - 1).to_le_bytes());
    b.extend([0; 2]);
    b.extend((about.len() as u32).to_le_bytes());
    b.extend(about.as_bytes());
    for (i, ring) in rings.iter().enumerate() {
        b.extend((ring.len() as u32).to_le_bytes());
        if round && i == 0 {
            // The first corner comes again at the end.
            for (x, y) in ring.iter().chain(ring.first()) {
                b.push(0);
                b.extend(mil(*x));
                b.extend(mil(*y));
                b.extend([0; 28]);
            }
        } else {
            for (x, y) in *ring {
                b.extend((x * 10_000.0).to_le_bytes());
                b.extend((y * 10_000.0).to_le_bytes());
            }
        }
    }
    record(11, &[b])
}

fn text(layer: u8, at: (f64, f64), high: f64, words: &str, designator: bool, wide: u32) -> Vec<u8> {
    let mut b = head(layer, 0xffff, 0);
    for v in [at.0, at.1, high] {
        b.extend(mil(v));
    }
    b.extend(1u16.to_le_bytes());
    b.extend(90f64.to_le_bytes());
    b.push(0);
    b.extend(mil(6.0));
    b.push(0);
    b.push(u8::from(designator));
    b.resize(115, 0);
    b.extend(wide.to_le_bytes());
    b.resize(137, 0);
    let mut own = vec![words.len() as u8];
    own.extend(words.as_bytes());
    record(5, &[b, own])
}

fn words(s: &VectorScene, sheet: usize) -> Vec<String> {
    let mut all: Vec<String> = (s.sheets[sheet].items.iter())
        .filter_map(|i| match &i.shape {
            Shape::Text(t) => Some(t.plain()),
            _ => None,
        })
        .collect();
    all.sort();
    all
}

/// The boxes round what is on a layer, in thousandths of an inch.
fn boxes(s: &VectorScene, layer: &str) -> Vec<[i64; 4]> {
    let n = s.layers.iter().position(|l| l.name == layer).expect(layer) as u32;
    let mut all = Vec::new();
    for i in s.sheets[0].items.iter().filter(|i| i.layer == n) {
        if let Shape::Fill { path, .. } | Shape::Stroke { path, .. } = &i.shape {
            let b = path.bounding_box();
            all.push([b.x0, b.y0, b.x1, b.y1].map(|v| (v / 0.0254).round() as i64));
        }
    }
    all
}

fn a_board() -> Vec<u8> {
    let board = listed(&[
        "|LAYER1NAME=Upper|LAYER1NEXT=2|LAYER2NAME=Inside|LAYER2NEXT=32\
        |LAYER32NAME=Bottom Layer|LAYER32NEXT=0\
        |VX0=0mil|VY0=0mil|KIND0=0|VX1=1000mil|VY1=0mil|KIND1=0\
        |VX2=1000mil|VY2=500mil|KIND2=0|VX3=0mil|VY3=500mil|KIND3=0",
    ]);
    let parts =
        listed(&["|LAYER=TOP|X=200mil|Y=200mil|SOURCEDESIGNATOR=R1|NAMEON=TRUE|COMMENTON=FALSE"]);
    let nets = listed(&["|NAME=GND", "|NAME=VCC"]);
    let pours = listed(&[
        "|LAYER=TOP|HATCHSTYLE=Solid|VX0=0mil|VY0=0mil|VX1=9mil|VY1=0mil|VX2=9mil|VY2=9mil",
        "|LAYER=BOTTOM|HATCHSTYLE=Solid|VX0=0mil|VY0=0mil|KIND0=0|VX1=300mil|VY1=0mil|KIND1=0\
         |VX2=300mil|VY2=300mil|KIND2=1|CX2=300mil|CY2=200mil|R2=100mil|SA2=0|EA2=90",
    ]);
    let square = [
        (500.0, 100.0),
        (700.0, 100.0),
        (700.0, 300.0),
        (500.0, 300.0),
    ];
    let gap = [
        (550.0, 150.0),
        (650.0, 150.0),
        (650.0, 250.0),
        (550.0, 250.0),
    ];
    let mut regions = region(1, 0, "|KIND=0", &[&square, &gap], false);
    // The same as the round one below: only that one counts.
    regions.extend(region(1, 0xffff, "|KIND=0", &[&square], false));
    let mut rounds = region(1, 0, "|KIND=0", &[&square, &gap], true);
    let small = [(800.0, 100.0), (900.0, 100.0), (900.0, 200.0)];
    let mech = "|V7_LAYER=MECHANICAL20|KIND=0";
    rounds.extend(region(1, 0xffff, mech, &[&small], true));
    let mut tracks = track(1, 0xffff, [100.0, 100.0, 300.0, 100.0], 10.0);
    tracks.extend(track(1, 0xfffe, [0.0, 0.0, 1000.0, 0.0], 10.0));
    let mut pads = pad(74, 200.0, 300.0, (60.0, 60.0), 30.0, 1, 0.0);
    pads.extend(pad(1, 400.0, 300.0, (80.0, 40.0), 0.0, 2, 90.0));
    let mut via = head(74, 0xffff, 0xffff);
    for v in [300.0, 100.0, 50.0, 28.0] {
        via.extend(mil(v));
    }
    via.extend([1, 32]);
    let mut texts = text(33, (200.0, 400.0), 60.0, "R1", true, 0);
    texts.extend(text(33, (600.0, 400.0), 60.0, "?", false, 7));
    let mut wide = 7u32.to_le_bytes().to_vec();
    wide.extend(6u32.to_le_bytes());
    for u in [0x7535u16, 0x963b, 0] {
        wide.extend(u.to_le_bytes());
    }
    cfb(&[
        ("FileHeader", b"PCB 6.0 Binary File"),
        ("Board6/Data", &board),
        ("Components6/Data", &parts),
        ("Nets6/Data", &nets),
        ("Polygons6/Data", &pours),
        ("Regions6/Data", &regions),
        ("ShapeBasedRegions6/Data", &rounds),
        ("Tracks6/Data", &tracks),
        ("Pads6/Data", &pads),
        ("Vias6/Data", &record(3, &[via])),
        ("Texts6/Data", &texts),
        ("WideStrings6/Data", &wide),
    ])
}

#[test]
fn board() {
    let file = a_board();
    assert_eq!(what(&file), Some(What::Board));
    let s = scene(&file, &Limits::default()).unwrap();
    let info = s.pcb.as_ref().unwrap();
    let (w, h) = info.size_mm.unwrap();
    assert!((w - 25.4).abs() < 1e-6 && (h - 12.7).abs() < 1e-6);
    let all = (info.copper_layers, info.components, info.nets, info.vias);
    assert_eq!(all, (3, 1, 2, 1));
    assert_eq!((info.holes, info.tracks), (2, 1));
    // The pour once, the track, the pad on the upper side turned upright.
    let mut upper = boxes(&s, "Upper");
    upper.sort_unstable();
    let pad = [380, 260, 420, 340];
    assert_eq!(upper, [[95, 95, 305, 105], pad, [500, 100, 700, 300]]);
    assert_eq!(boxes(&s, "Mechanical 20"), [[800, 100, 900, 200]]);
    assert_eq!(boxes(&s, "Multi-Layer").len(), 2);
    // A pour without copper is an outline, round at its corner.
    assert_eq!(boxes(&s, "Bottom Layer"), [[0, 0, 400, 300]]);
    assert_eq!(s.warnings, ["Copper pours are drawn as outlines"]);
    assert_eq!(words(&s, 0), ["R1", "\u{7535}\u{963b}"]);
}

/// Cut short or with bytes changed, a file gives something or an error, never a panic.
#[test]
fn damage() {
    for file in [a_board(), a_schematic()] {
        for n in (0..file.len()).step_by(97) {
            let _ = scene(&file[..n], &Limits::default());
            let mut other = file.clone();
            other[n] ^= 0xff;
            let _ = scene(&other, &Limits::default());
        }
    }
}

#[test]
fn footprints() {
    let mut data = vec![4, 0, 0, 0, 3];
    data.extend(b"SO8");
    data.extend(pad(1, 0.0, 0.0, (80.0, 40.0), 0.0, 3, 0.0));
    let mut other = vec![5, 0, 0, 0, 4];
    other.extend(b"0402");
    other.extend(track(33, 0xffff, [0.0, 0.0, 50.0, 0.0], 8.0));
    let file = cfb(&[
        ("FileHeader", b"PCB 6.0 Binary Library File"),
        ("Library/Data", &listed(&["|LAYER1NAME=Upper"])),
        ("FileVersionInfo/Data", &[9; 40]),
        ("0402/Data", &other),
        ("SO8/Data", &data),
    ]);
    assert_eq!(what(&file), Some(What::Footprints));
    let s = scene(&file, &Limits::default()).unwrap();
    let names: Vec<&str> = s.sheets.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["0402", "SO8"]);
    assert_eq!(s.sheets[1].items.len(), 1);
    assert!(s.layers.iter().any(|l| l.name == "Upper"));
}

fn a_schematic() -> Vec<u8> {
    let main = listed(&[
        "|HEADER=Protel for Windows - Schematic Capture Binary File Version 5.0|WEIGHT=9",
        "|RECORD=31|FONTIDCOUNT=1|SIZE1=10|FONTNAME1=Arial|SHEETSTYLE=5|AREACOLOR=16317695\
         |BORDERON=T|TITLEBLOCKON=T",
        "|RECORD=1|LIBREFERENCE=RES|PARTCOUNT=3|CURRENTPARTID=2|LOCATION.X=300|LOCATION.Y=300",
        // Owned by the part above, which is number 1 after the sheet.
        "|RECORD=14|OWNERINDEX=1|OWNERPARTID=2|LOCATION.X=300|LOCATION.Y=290|CORNER.X=340\
         |CORNER.Y=310|COLOR=128|AREACOLOR=11599871|ISSOLID=T|LINEWIDTH=1",
        "|RECORD=14|OWNERINDEX=1|OWNERPARTID=1|LOCATION.X=0|LOCATION.Y=0|CORNER.X=9|CORNER.Y=9",
        "|RECORD=2|OWNERINDEX=1|OWNERPARTID=2|PINCONGLOMERATE=26|PINLENGTH=20|LOCATION.X=300\
         |LOCATION.Y=300|NAME=I\\N\\|DESIGNATOR=7",
        "|RECORD=34|OWNERINDEX=1|OWNERPARTID=-1|LOCATION.X=300|LOCATION.Y=315|TEXT=R7|FONTID=1",
        "|RECORD=41|OWNERINDEX=1|OWNERPARTID=-1|LOCATION.X=300|LOCATION.Y=280|FONTID=1\
         |TEXT==Value|NAME=Comment",
        "|RECORD=41|OWNERINDEX=1|OWNERPARTID=-1|ISHIDDEN=T|TEXT=10k|%UTF8%TEXT=10 kΩ|NAME=Value",
        "|RECORD=41|OWNERPARTID=-1|ISHIDDEN=T|TEXT=Clock|NAME=Title",
        "|RECORD=27|LINEWIDTH=1|COLOR=8388608|LOCATIONCOUNT=2|X1=200|Y1=300|X2=280|Y2=300",
        "|RECORD=27|LINEWIDTH=1|COLOR=8388608|LOCATIONCOUNT=2|X1=240|Y1=300|X2=240|Y2=400",
        "|RECORD=25|LOCATION.X=205|LOCATION.Y=300|COLOR=128|FONTID=1|TEXT=R\\E\\SET",
        "|RECORD=17|STYLE=4|SHOWNETNAME=T|LOCATION.X=240|LOCATION.Y=400|ORIENTATION=1|TEXT=GND",
        "|RECORD=18|STYLE=3|WIDTH=60|LOCATION.X=100|LOCATION.Y=100|NAME=OUT|IOTYPE=1",
        "|RECORD=15|LOCATION.X=500|LOCATION.Y=500|XSIZE=100|YSIZE=80|ISSOLID=T|AREACOLOR=8454016",
        "|RECORD=16|OWNERINDEX=14|DISTANCEFROMTOP=2|NAME=IN2|SIDE=1",
        "|RECORD=30|LOCATION.X=20|LOCATION.Y=20|CORNER.X=60|CORNER.Y=40|EMBEDIMAGE=T\
         |FILENAME=C:\\logo.bmp",
        "|RECORD=28|LOCATION.X=20|LOCATION.Y=600|CORNER.X=120|CORNER.Y=650|TEXT=one~1two|WORDWRAP=T",
        "|RECORD=225|COLOR=255|LINESTYLE=1|LOCATIONCOUNT=3|X1=0|Y1=0|X2=50|Y2=0|X3=0|Y3=50",
        "|RECORD=211|COLOR=255|LOCATION.X=10|LOCATION.Y=10|CORNER.X=30|CORNER.Y=30",
    ]);
    let mut picture = vec![0xd0, 11];
    picture.extend(b"C:\\logo.bmp");
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    std::io::Write::write_all(&mut z, b"BM picture").unwrap();
    let z = z.finish().unwrap();
    picture.extend((z.len() as u32).to_le_bytes());
    picture.extend(z);
    let mut store = listed(&["|HEADER=Icon storage|WEIGHT=1"]);
    store.extend((picture.len() as u32 | 1 << 24).to_le_bytes());
    store.extend(picture);
    cfb(&[("FileHeader", &main), ("Storage", &store)])
}

#[test]
fn schematic() {
    let file = a_schematic();
    assert_eq!(what(&file), Some(What::Schematic));
    let s = scene(&file, &Limits::default()).unwrap();
    let all = words(&s, 0);
    for w in [
        "7",
        "IN",
        "R7B",
        "10 k\u{3a9}",
        "Clock",
        "RESET",
        "GND",
        "OUT",
        "IN2",
        "one\ntwo",
    ] {
        assert!(all.iter().any(|a| a == w), "{w} {all:?}");
    }
    assert_eq!(s.warnings, Vec::<String>::new());
    let info = s.pcb.as_ref().unwrap();
    assert_eq!((info.components, info.nets, info.tracks), (1, 2, 2));
    assert_eq!(info.project.as_deref(), Some("Clock"));
    // The paper is as large as the sheet, and the dot sits where the wires meet.
    let e = s.sheets[0].extents.unwrap();
    assert!(
        (e.width() - 241.3).abs() < 1.0 && (e.height() - 190.5).abs() < 1.0,
        "{e:?}"
    );
    let wires = boxes(&s, "Wires");
    assert!(wires.contains(&[2380, 2980, 2420, 3020]), "{wires:?}");
    let picture = s.sheets[0].items.iter().find_map(|i| match &i.shape {
        Shape::Picture { picture, .. } => Some(picture.data.clone()),
        _ => None,
    });
    assert_eq!(picture.unwrap(), b"BM picture");
    // Red is the lowest byte.
    let part = s.sheets[0]
        .items
        .iter()
        .any(|i| i.color == Color::Rgb(0xff, 0xff, 0xb0));
    assert!(part);
}

#[test]
fn schematic_as_text() {
    let file =
        b"|HEADER=Protel for Windows - Schematic Capture Ascii File Version 5.0|WEIGHT=2\r\n\
        |RECORD=31|FONTIDCOUNT=1|SIZE1=10|FONTNAME1=Arial\r\n\
        |RECORD=4|LOCATION.X=100|LOCATION.Y=100|TEXT=Hello|FONTID=1\r\n";
    let s = scene(file, &Limits::default()).unwrap();
    assert!(words(&s, 0).contains(&"Hello".to_owned()));
}

#[test]
fn symbols() {
    let head = listed(&[
        "|HEADER=Protel for Windows - Schematic Library Editor Binary File Version 5.0\
         |FONTIDCOUNT=1|SIZE1=10|FONTNAME1=Arial|COMPCOUNT=1",
    ]);
    let mut pin = 2i32.to_le_bytes().to_vec();
    pin.push(0);
    pin.extend(1i16.to_le_bytes());
    pin.extend([0; 6]);
    pin.extend([0, 4, 24]);
    for v in [20i16, 10, -30] {
        pin.extend(v.to_le_bytes());
    }
    pin.extend(0i32.to_le_bytes());
    for w in ["CLK", "12"] {
        pin.push(w.len() as u8);
        pin.extend(w.as_bytes());
    }
    let mut data = listed(&[
        "|RECORD=1|LIBREFERENCE=74HC00|PARTCOUNT=3|CURRENTPARTID=1",
        "|RECORD=14|OWNERPARTID=2|LOCATION.X=-10|LOCATION.Y=-40|CORNER.X=10|CORNER.Y=0",
    ]);
    data.extend((pin.len() as u32 | 1 << 24).to_le_bytes());
    data.extend(pin);
    let file = cfb(&[("FileHeader", &head), ("74HC00/Data", &data)]);
    assert_eq!(what(&file), Some(What::Symbols));
    let s = scene(&file, &Limits::default()).unwrap();
    let names: Vec<&str> = s.sheets.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["74HC00 A", "74HC00 B"]);
    assert_eq!(words(&s, 0), ["12", "CLK"]);
    assert_eq!(words(&s, 1), Vec::<String>::new());
}

#[test]
fn values() {
    let p = Props::parse(
        b"|A=1|a=2|LOCATION.X=10|LOCATION.X_FRAC=50000|W=12.5mil|N=\xb5\xe7\xd7\xe8|M=1\xb5F\0",
    );
    assert_eq!(p.text("A"), "1");
    assert_eq!(p.whole("LOCATION.X"), 10.5);
    assert_eq!(p.length("W"), Some(0.3175));
    assert_eq!((p.text("N"), p.text("M")), ("\u{7535}\u{963b}", "1\u{b5}F"));
}
