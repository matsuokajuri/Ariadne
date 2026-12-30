use specular_office::fixture::zip;

use super::*;

fn wide(s: &str) -> Vec<u8> {
    let own: Vec<u16> = s.encode_utf16().chain([0]).collect();
    let mut out = (own.len() as u32).to_be_bytes().to_vec();
    out.extend(own.iter().flat_map(|c| c.to_be_bytes()));
    out
}

fn id(s: &str) -> Vec<u8> {
    let n = if s.len() == 4 { 0 } else { s.len() as u32 };
    [&n.to_be_bytes()[..], s.as_bytes()].concat()
}

fn text(s: &str) -> Vec<u8> {
    [b"TEXT".to_vec(), wide(s)].concat()
}

fn whole(v: i32) -> Vec<u8> {
    [&b"long"[..], &v.to_be_bytes()].concat()
}

fn real(v: f64) -> Vec<u8> {
    [&b"doub"[..], &v.to_bits().to_be_bytes()].concat()
}

fn set(class: &str, items: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut out = vec![0, 0, 0, 1, 0, 0];
    out.extend(id(class));
    out.extend((items.len() as u32).to_be_bytes());
    for (k, v) in items {
        out.extend(id(k));
        out.extend(v);
    }
    out
}

fn inner(class: &str, items: &[(&str, Vec<u8>)]) -> Vec<u8> {
    [b"Objc".to_vec(), set(class, items)].concat()
}

fn list(all: &[Vec<u8>]) -> Vec<u8> {
    let count = (all.len() as u32).to_be_bytes();
    [&b"VlLs"[..], &count, &all.concat()].concat()
}

/// 4 × 2 的一小块：上面一行浓，下面一行淡。
fn tip(packed: bool) -> Vec<u8> {
    let mut out: Vec<u8> = [0u32, 0, 2, 4]
        .iter()
        .flat_map(|v| v.to_be_bytes())
        .collect();
    out.extend([0, 8, u8::from(packed)]);
    if packed {
        out.extend([0, 2, 0, 5, 0xFD, 200, 3, 10, 20, 30, 40]);
    } else {
        out.extend([200, 200, 200, 200, 10, 20, 30, 40]);
    }
    out
}

fn dot(source: &Tiles, t: &Tile, room: Rect) -> usize {
    let mut s = Sheet::new(SIZE);
    source.put(&mut s, &t.own, room);
    s.marks.len()
}

fn new_brushes() -> Vec<u8> {
    let key = "$01234567-89ab-cdef-0123-456789abcde";
    let mut samp = Vec::new();
    for (k, packed) in [(key, true), ("$other-one", false)] {
        let mut own = vec![k.len() as u8];
        own.extend(k.as_bytes());
        own.extend([0; 264]);
        own.extend(tip(packed));
        samp.extend((own.len() as u32).to_be_bytes());
        own.resize(own.len().next_multiple_of(4), 0);
        samp.extend(own);
    }
    let round = inner(
        "computedBrush",
        &[("Dmtr", real(13.0)), ("Hrdn", real(50.0))],
    );
    let stamp = inner(
        "sampledBrush",
        &[("Dmtr", real(4.0)), ("sampledData", text(key))],
    );
    let all = list(&[
        inner(
            "brushPreset",
            &[("Nm  ", text("$$$/x=\u{5706}")), ("Brsh", round)],
        ),
        inner(
            "brushPreset",
            &[("Nm  ", text("\u{58A8}")), ("Brsh", stamp)],
        ),
    ]);
    let desc = [vec![0, 0, 0, 16], set("null", &[("Brsh", all)])].concat();
    let mut b = vec![0, 6, 0, 2];
    for (k, own) in [("samp", samp), ("desc", desc)] {
        b.extend(b"8BIM");
        b.extend(k.as_bytes());
        b.extend((own.len() as u32).to_be_bytes());
        b.extend(own);
    }
    b
}

#[test]
fn photoshop_brushes() {
    let b = new_brushes();
    assert!(is(&b, "abr"));
    let all = brushes::adobe(&b).unwrap();
    let names: Vec<_> = all.iter().map(|t| (&*t.name, &*t.note)).collect();
    assert_eq!(names, [("圆", "13 px"), ("墨", "4 px"), ("3", "4 × 2 px")]);
    let Own::Tip(t) = &all[1].own else { panic!() };
    let p = t.image(&b).unwrap();
    assert_eq!((p.width, p.height), (4, 2));
    // 第二版：名字写在笔尖前面。
    let mut own = [0; 6].to_vec();
    own.extend(wide("\u{8001}"));
    own.extend([0; 9]);
    own.extend(tip(false));
    let mut old = vec![0, 2, 0, 1, 0, 2];
    old.extend((own.len() as u32).to_be_bytes());
    old.extend(own);
    let all = brushes::adobe(&old).unwrap();
    assert_eq!((&*all[0].name, all.len()), ("老", 1));
    let source = Arc::new(Source::from_vec("a.abr", b.clone()));
    let s = open(&source, "abr").unwrap();
    assert_eq!(s.page_count(), 1);
    for i in 0..b.len() {
        let mut b = b.clone();
        b[i] ^= 0xFF;
        if let Some(all) = brushes::adobe(&b) {
            for t in all {
                if let Own::Tip(t) = t.own {
                    t.image(&b);
                }
            }
        }
    }
}

#[test]
fn shapes_gradients_and_colours() {
    // 一个三角形，宽是高的两倍，点写成占宽高的几分之几。
    let mut own = vec![2, b'a', b'b'];
    own.extend([0u32, 0, 100, 200].iter().flat_map(|v| v.to_be_bytes()));
    let knot = |x: f64, y: f64| {
        let part = |v: f64| ((v * f64::from(1 << 24)) as i32).to_be_bytes();
        let one = [part(y), part(x)].concat();
        [vec![0, 2], one.repeat(3)].concat()
    };
    own.extend([[0, 0].to_vec(), vec![0; 24]].concat());
    for (x, y) in [(0.0, 0.0), (1.0, 0.0), (0.5, 1.0)] {
        own.extend(knot(x, y));
    }
    let mut b = b"cush\0\0\0\x02\0\0\0\x01".to_vec();
    b.extend(wide("\u{4E09}\u{89D2}"));
    b.resize(b.len().next_multiple_of(4), 0);
    b.extend([0, 0, 0, 1]);
    b.extend((own.len() as u32).to_be_bytes());
    b.extend(own);
    let all = shapes::read(&b).unwrap();
    assert_eq!((&*all[0].name, &*all[0].note), ("三角", "200 × 100 px"));
    let Own::Shape(p) = &all[0].own else { panic!() };
    let r = p.bounding_box();
    assert!((r.width() / r.height() - 2.0).abs() < 1e-6, "{r:?}");

    let ink = |class: &str, parts: [(&str, f64); 3], at: i32| {
        let own = parts.map(|(k, v)| (k, real(v)));
        inner(
            "Clrt",
            &[
                ("Clr ", inner(class, &own)),
                ("Lctn", whole(at)),
                ("Mdpn", whole(50)),
            ],
        )
    };
    let clear = |v: f64, at: i32| {
        inner(
            "TrnS",
            &[("Opct", real(v)), ("Lctn", whole(at)), ("Mdpn", whole(50))],
        )
    };
    let red = ink("RGBC", [("Rd  ", 255.0), ("Grn ", 0.0), ("Bl  ", 0.0)], 0);
    let blue = ink(
        "HSBC",
        [("H   ", 240.0), ("Strt", 100.0), ("Brgh", 100.0)],
        4096,
    );
    let grad = inner(
        "Grdn",
        &[
            ("Nm  ", text("\u{971E}")),
            ("Clrs", list(&[red, blue])),
            ("Trns", list(&[clear(100.0, 0), clear(0.0, 4096)])),
        ],
    );
    let noise = inner("Grdn", &[("Nm  ", text("x"))]);
    let all = list(&[
        inner("Grdn", &[("Grad", grad)]),
        inner("Grdn", &[("Grad", noise)]),
    ]);
    let mut b = b"8BGR\0\x05\0\0\0\x10".to_vec();
    b.extend(set("null", &[("GrdL", all)]));
    let mut told = Vec::new();
    let all = gradients::read(&b, &mut told).unwrap().unwrap();
    assert_eq!((all.len(), told.len(), &*all[0].name), (2, 1, "霞"));
    let Own::Ramp(stops) = &all[0].own else {
        panic!()
    };
    let colours: Vec<_> = stops.iter().map(|s| s.color).collect();
    assert_eq!(
        colours,
        [[255, 0, 0, 255], [128, 0, 128, 128], [0, 0, 255, 0]]
    );
    let source = Arc::new(Source::from_vec("a.grd", b));
    let tiles = Tiles {
        all,
        source: Arc::clone(&source),
        columns: 3,
        high: 60.0,
    };
    let room = Rect::new(0.0, 0.0, 200.0, 60.0);
    assert_eq!(dot(&tiles, &tiles.all[0], room), 2);
    assert!(tiles.draw(0, &CancelToken::default()).unwrap().marks.len() > 4);

    let mut b = b"8BCB\0\x01\0\0".to_vec();
    for s in ["\u{4E66}", "$$$/a=P ", " C", ""] {
        b.extend(wide(s));
    }
    b.extend([0, 2, 0, 6, 0, 0, 0, 0]);
    for (name, own) in [("185", [255, 0, 0]), ("286", [0, 0, 255])] {
        b.extend(wide(name));
        b.extend(b"abcdef");
        b.extend(own);
    }
    let own = colours::adobe(&b).unwrap();
    assert_eq!(own[..14], [0, 1, 0, 2, 0, 0, 255, 255, 0, 0, 0, 0, 0, 0]);
    let source = Arc::new(Source::from_vec("a.acb", b));
    let s = open(&source, "acb").unwrap();
    assert_eq!(s.info().format, Format::PhotoshopSwatches);
}

#[test]
fn procreate_and_krita() {
    let mut picture = Vec::new();
    let mut e = png::Encoder::new(&mut picture, 2, 2);
    e.set_color(png::ColorType::Rgba);
    let mut w = e.write_header().unwrap();
    w.write_image_data(&[255; 16]).unwrap();
    w.finish().unwrap();
    let plist = |s: &str| {
        let own = format!("<plist version=\"1.0\"><dict>{s}</dict></plist>");
        own.into_bytes()
    };
    let named = |s: &str| {
        plist(&format!(
            "<key>$objects</key><array><string>$null</string><dict><key>name</key><string>{s}</string></dict></array>"
        ))
    };
    let order = plist("<key>brushes</key><array><string>B</string><string>A</string></array>");
    let (one, two) = (named("\u{4E00}"), named("\u{4E8C}"));
    let b = zip(&[
        ("brushset.plist", &order),
        ("A/QuickLook/Thumbnail.png", &picture),
        ("A/Brush.archive", &one),
        ("B/QuickLook/Thumbnail.png", &picture),
        ("B/Brush.archive", &two),
    ]);
    let all = brushes::procreate(&b).unwrap();
    let names: Vec<_> = all.iter().map(|t| &*t.name).collect();
    assert_eq!(names, ["二", "一"]);

    let b = zip(&[
        ("mimetype", b"application/x-krita-resourcebundle"),
        ("paintoppresets/ink_01.kpp", &picture),
        ("META-INF/manifest.xml", b"<a/>"),
    ]);
    assert_eq!(brushes::krita(&b).unwrap()[0].name, "ink 01");

    let own = br#"[{"name":"a","swatches":[{"hue":0.5,"saturation":1,"brightness":1},null]}]"#;
    let own = colours::procreate(&zip(&[("Swatches.json", own)])).unwrap();
    assert_eq!(
        own[..14],
        [0, 1, 0, 1, 0, 0, 0, 0, 255, 255, 255, 255, 0, 0]
    );
}

#[test]
fn colour_tables() {
    let text = b"JASC-PAL\r\n0100\r\n2\r\n255 0 0\r\n0 128 255\r\n".to_vec();
    let mut riff = b"RIFF\x18\0\0\0PAL data\x0c\0\0\0\0\x03\x02\0".to_vec();
    riff.extend([255, 0, 0, 0, 0, 128, 255, 0]);
    for b in [text, riff] {
        let own = super::colours::table(&b).unwrap();
        // 每种颜色写成十六位的。
        assert_eq!(own[..4], [0, 1, 0, 2]);
        assert_eq!(own[4..14], [0, 0, 255, 255, 0, 0, 0, 0, 0, 0]);
        assert_eq!(own[14..24], [0, 0, 0, 0, 128, 128, 255, 255, 0, 0]);
        let s = Arc::new(Source::from_vec("a.pal", b));
        super::open(&s, "pal").unwrap();
    }
    assert!(!super::colours::is_table(b"\0\0\0"));
}
