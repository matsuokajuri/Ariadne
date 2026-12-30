use std::sync::Arc;

use specular_core::Source;

use super::*;

/// 把一串东西放在一定的地方。
struct Bytes(Vec<u8>);

impl Bytes {
    fn new(n: usize) -> Bytes {
        Bytes(vec![0; n])
    }

    fn put(&mut self, at: usize, b: &[u8]) -> &mut Bytes {
        if self.0.len() < at + b.len() {
            self.0.resize(at + b.len(), 0);
        }
        self.0[at..at + b.len()].copy_from_slice(b);
        self
    }

    fn floats(&mut self, v: &[f32]) -> &mut Bytes {
        self.0.extend(v.iter().flat_map(|v| v.to_le_bytes()));
        self
    }
}

fn opened(name: &str, b: Vec<u8>) -> Spectra {
    let source = Arc::new(Source::from_vec(name, b.clone()));
    let s = crate::open(source).unwrap_or_else(|e| panic!("{name}: {e}"));
    assert!(s.spectrum().is_some(), "{name}");
    reader(&crate::extension(name.as_ref()), &b).unwrap()(&b).unwrap()
}

#[test]
fn infrared_of_omnic() {
    let mut b = Bytes::new(1000);
    b.put(0, b"Spectral Data File\r\n").put(30, b"polystyrene");
    b.put(294, &2u16.to_le_bytes())
        .put(296, &3_944_678_400u32.to_le_bytes());
    for (i, (key, from, len)) in [(2u8, 600u32, 200u32), (3, 1000, 20)].iter().enumerate() {
        let at = 304 + i * 16;
        b.put(at, &[*key])
            .put(at + 2, &from.to_le_bytes())
            .put(at + 6, &len.to_le_bytes());
    }
    b.put(604, &5u32.to_le_bytes())
        .put(608, &[1])
        .put(612, &[17]);
    b.put(616, &4000f32.to_le_bytes())
        .put(620, &400f32.to_le_bytes());
    b.put(636, &32u32.to_le_bytes());
    b.floats(&[0.1, 0.2, 0.9, 0.3, 0.0]);
    let s = opened("a.spa", b.0);
    let p = &s.pages[0];
    assert_eq!(
        (p.x.title.as_str(), p.x.reversed, p.y.title.as_str()),
        ("Wavenumber", true, "Absorbance")
    );
    assert_eq!(p.traces[0].x, [4000.0, 3100.0, 2200.0, 1300.0, 400.0]);
    assert_eq!(s.facts.title.as_deref(), Some("polystyrene"));
    assert_eq!(s.facts.date.as_deref(), Some("2024-12-31 00:00"));
}

#[test]
fn pairs_of_opus() {
    let param = |all: &[(&str, i16, Vec<u8>)]| {
        let mut o = Vec::new();
        for (name, kind, v) in all {
            o.extend(name.bytes());
            o.push(0);
            o.extend(kind.to_le_bytes());
            o.extend((v.len() as u16 / 2).to_le_bytes());
            o.extend(v);
        }
        o.extend(b"END\0\0\0\0\0");
        o
    };
    let state = |n: i32, scale: f64| {
        param(&[
            ("DPF", 0, 1i32.to_le_bytes().to_vec()),
            ("NPT", 0, n.to_le_bytes().to_vec()),
            ("FXV", 1, 4000f64.to_le_bytes().to_vec()),
            ("LXV", 1, 1000f64.to_le_bytes().to_vec()),
            ("CSF", 1, scale.to_le_bytes().to_vec()),
            ("DAT", 2, b"30/12/2026".to_vec()),
            ("DXU", 3, b"WN\0\0".to_vec()),
        ])
    };
    let floats = |v: &[f32]| -> Vec<u8> { v.iter().flat_map(|v| v.to_le_bytes()).collect() };
    let blocks: Vec<(u32, Vec<u8>)> = vec![
        // 样品单光束和它的参数、吸光度和它的参数、样品说明。
        (7 | 1 << 10, floats(&[5.0, 6.0, 7.0, 0.0])),
        (7 | 1 << 4 | 1 << 10, state(3, 1.0)),
        (15 | 4 << 10, floats(&[0.5, 1.0, 0.25, 0.125])),
        (15 | 1 << 4 | 4 << 10, state(4, 2.0)),
        (10 << 4, param(&[("SNM", 2, b"PET\0".to_vec())])),
    ];
    let mut b = Bytes::new(504);
    b.put(0, &[0x0A, 0x0A, 0xFE, 0xFE])
        .put(12, &24u32.to_le_bytes());
    b.put(20, &(blocks.len() as u32).to_le_bytes());
    for (i, (kind, own)) in blocks.iter().enumerate() {
        let from = b.0.len() as u32;
        let len = own.len().div_ceil(4) as u32;
        let row = [*kind, len, from].map(u32::to_le_bytes).concat();
        b.put(24 + i * 12, &row).put(from as usize, own);
        let whole = b.0.len().next_multiple_of(4);
        b.0.resize(whole, 0);
    }
    let s = opened("a.0", b.0);
    assert_eq!(s.facts.title.as_deref(), Some("PET"));
    let [a, one] = &s.pages[..] else {
        panic!("{:?}", s.pages);
    };
    assert_eq!(a.traces[0].y, [1.0, 2.0, 0.5, 0.25]);
    assert_eq!(a.traces[0].x, [4000.0, 3000.0, 2000.0, 1000.0]);
    assert_eq!(one.traces[0].y, [5.0, 6.0, 7.0]);
    assert_eq!(one.y.title, "Single beam");
}

const COUNTS: [f32; 12] = [1.0, 2.0, 3.0, 9.0, 3.0, 2.0, 1.0, 1.0, 5.0, 1.0, 1.0, 0.0];

#[test]
fn versions_of_raw() {
    let n = COUNTS.len() as u32;
    let mut one = Bytes::new(156);
    one.put(0, b"RAW ")
        .put(4, &n.to_le_bytes())
        .put(8, &2f32.to_le_bytes());
    one.put(12, &0.5f32.to_le_bytes())
        .put(24, &10f32.to_le_bytes());
    one.put(40, b"quartz").put(72, &1.5406f32.to_le_bytes());
    one.put(152, &1u32.to_le_bytes()).floats(&COUNTS);
    let again = one.0[..].to_vec();
    one.0.extend(&again);
    let at = 204 + 152;
    one.put(at, &0u32.to_le_bytes());

    let mut two = Bytes::new(256 + 48);
    two.put(0, b"RAW2")
        .put(4, &1u16.to_le_bytes())
        .put(188, b"Cu");
    two.put(256, &48u16.to_le_bytes())
        .put(258, &(n as u16).to_le_bytes());
    two.put(268, &0.5f32.to_le_bytes())
        .put(272, &10f32.to_le_bytes())
        .floats(&COUNTS);

    let mut three = Bytes::new(712 + 304 + 8);
    three
        .put(0, b"RAW1.01\0")
        .put(12, &1u32.to_le_bytes())
        .put(326, b"quartz");
    three
        .put(712, &304u32.to_le_bytes())
        .put(716, &n.to_le_bytes());
    three
        .put(728, &10f64.to_le_bytes())
        .put(888, &0.5f64.to_le_bytes());
    three.put(712 + 256, &8u32.to_le_bytes()).floats(&COUNTS);

    let mut four = Bytes::new(61 + 40 + 160);
    four.put(0, b"RAW4.00\0")
        .put(12, b"2026-12-30")
        .put(61, &10u32.to_le_bytes());
    four.put(65, &40u32.to_le_bytes())
        .put(73, b"SAMPLEID")
        .put(97, b"PET");
    four.put(101 + 32, b"Locked Coupled")
        .put(101 + 72, &10f64.to_le_bytes());
    four.put(101 + 80, &0.5f64.to_le_bytes())
        .put(101 + 88, &n.to_le_bytes());
    four.put(101 + 136, &4u32.to_le_bytes()).floats(&COUNTS);

    for (b, pages) in [(one, 2), (two, 1), (three, 1), (four, 1)] {
        let s = opened("a.raw", b.0);
        assert_eq!(s.pages.len(), pages, "{}", s.facts.version);
        for p in &s.pages {
            let t = &p.traces[0];
            assert_eq!(
                (t.x[0], t.x[11], t.y[3]),
                (10.0, 15.5, 9.0),
                "{}",
                s.facts.version
            );
        }
    }
}

#[test]
fn written_as_xml() {
    let xml = r#"<?xml version="1.0"?><xrdMeasurements xmlns="http://www.xrdml.com/XRDMeasurement/1.5"><sample type="To be analyzed"><id>quartz</id></sample>
<xrdMeasurement><usedWavelength intended="K-Alpha 1"><kAlpha1 unit="Angstrom">1.5405980</kAlpha1></usedWavelength><scan><dataPoints>
<positions axis="Omega" unit="deg"><startPosition>5</startPosition><endPosition>7</endPosition></positions>
<positions axis="2Theta" unit="deg"><startPosition>10</startPosition><endPosition>14</endPosition></positions>
<commonCountingTime unit="seconds">10.16</commonCountingTime><intensities unit="counts">1 2 30 2 1</intensities></dataPoints></scan></xrdMeasurement></xrdMeasurements>"#;
    let s = opened("a.xrdml", xml.into());
    assert_eq!(s.pages[0].traces[0].x, [10.0, 11.0, 12.0, 13.0, 14.0]);
    assert!(
        s.facts.fields.iter().any(|f| f.1 == "1.540598 Å"),
        "{:?}",
        s.facts.fields
    );

    let steps: String = (0..12)
        .map(|i| {
            format!(
                "<Datum>1,1,{},{},{}</Datum>",
                10 + i,
                5.0 + f64::from(i) / 2.0,
                i * i
            )
        })
        .collect();
    let route = |inner: &str| {
        format!(
            "<RawData><TimeStampStarted>2026-12-30T08:00:00</TimeStampStarted><DataRoutes><DataRoute>{inner}</DataRoute></DataRoutes></RawData>"
        )
    };
    let fixed = "<ScanInformation><ScaleAxes><ScaleAxisInfo><Start>10</Start><Stop>12</Stop><Increment>0.5</Increment></ScaleAxisInfo></ScaleAxes></ScanInformation><Datum>1,1,25,4,5,6,7,8</Datum>";
    let z = specular_office::fixture::zip(&[
        ("Experiment0/RawData0.xml", route(&steps).as_bytes()),
        ("Experiment0/RawData1.xml", route(fixed).as_bytes()),
    ]);
    let s = opened("a.brml", z);
    assert_eq!(s.pages[0].traces[0].x[11], 21.0);
    assert_eq!(s.pages[0].traces[0].y[11], 121.0);
    assert_eq!(s.pages[1].traces[0].x, [10.0, 10.5, 11.0, 11.5, 12.0]);
    assert_eq!(s.pages[1].traces[0].y, [4.0, 5.0, 6.0, 7.0, 8.0]);
}

#[test]
fn plain_columns() {
    let rows: String = (0..40)
        .map(|i| format!("{} {} 1\n", 10 + i, i * i))
        .collect();
    let s = opened("a.xye", format!("# quartz\n{rows}").into_bytes());
    assert_eq!(
        (s.pages[0].title.as_str(), s.pages[0].x.title.as_str()),
        ("quartz", "2θ")
    );
    let rows: String = (0..40)
        .map(|i| format!("{},0.{i:02}\r\n", 4000 - i * 50))
        .collect();
    let s = opened("a.dpt", rows.into_bytes());
    assert_eq!(s.pages[0].x.title, "Wavenumber");
    assert!(powder::columns(b"1 2\n3 4\n").is_none());
    assert!(powder::columns("好几行字\n".repeat(40).as_bytes()).is_none());
}

#[test]
fn torn_ones_are_refused() {
    for b in [
        &b"Spectral Data File"[..],
        b"\x0a\x0a\xfe\xfe\0\0\0\0",
        b"RAW1.01\0",
        b"RAW4.00\0",
        b"RAW2",
    ] {
        let mut b = b.to_vec();
        for _ in 0..3 {
            if let Some(f) = reader("raw", &b) {
                let _ = f(&b);
            }
            b.resize(b.len() * 10, 0xFF);
        }
    }
}

#[test]
fn raman_of_renishaw() {
    let mut b = Bytes::new(512);
    b.put(0, b"WDF1").put(8, &512u64.to_le_bytes());
    b.put(60, &4u32.to_le_bytes()).put(72, &2u64.to_le_bytes());
    b.put(80, &3u32.to_le_bytes())
        .put(96, b"WiRE")
        .put(156, &12_738.85f32.to_le_bytes());
    b.put(240, b"silicon map");
    let mut section = |name: &[u8], head: &[u32], v: &[f32]| {
        let long = 16 + head.len() * 4 + v.len() * 4;
        b.0.extend(name);
        b.0.extend(1u32.to_le_bytes());
        b.0.extend((long as u64).to_le_bytes());
        b.0.extend(head.iter().flat_map(|v| v.to_le_bytes()));
        b.floats(v);
    };
    section(b"DATA", &[], &[1.0, 2.0, 9.0, 3.0, 4.0, 5.0, 6.0, 7.0]);
    section(b"YLST", &[0, 0], &[0.0]);
    section(b"XLST", &[1, 1], &[540.0, 530.0, 520.0, 510.0]);
    let s = opened("a.wdf", b.0.clone());
    assert_eq!(s.pages.len(), 2);
    assert_eq!(s.pages[0].x.title, "Raman shift");
    assert_eq!(s.pages[1].traces[0].y, [4.0, 5.0, 6.0, 7.0]);
    assert_eq!(s.facts.title.as_deref(), Some("silicon map"));
    for n in (0..b.0.len()).step_by(7) {
        wire::read(&b.0[..n]);
    }
}

#[test]
fn infrared_of_perkin_elmer() {
    fn item(key: i16, kind: u16, v: &[u8]) -> Vec<u8> {
        let mut own = key.to_le_bytes().to_vec();
        own.extend((v.len() as u32 + 2).to_le_bytes());
        own.extend(kind.to_le_bytes());
        own.extend(v);
        own
    }
    let word = |s: &str| [&(s.len() as u16).to_le_bytes()[..], s.as_bytes()].concat();
    let reals = |v: &[f64]| v.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
    let y = [90.0, 80.0, 20.0, 85.0, 95.0];
    let data = [&40u32.to_le_bytes()[..], &reals(&y)].concat();
    let inside = [
        item(-29838, 1, &reals(&[4000.0, 400.0])),
        item(-29836, 2, &reals(&[-900.0])),
        item(-29835, 3, &5u32.to_le_bytes()),
        item(-29833, 4, &word("cm-1")),
        item(-29832, 4, &word("%T")),
        item(-29827, 4, &word("film")),
        item(-29828, 5, &data),
    ]
    .concat();
    let mut b = Bytes::new(44);
    b.put(0, b"PEPE")
        .put(4, b"2D constant interval DataSet file");
    b.0.extend(120i16.to_le_bytes());
    b.0.extend((inside.len() as u32).to_le_bytes());
    b.0.extend(&inside);
    let s = opened("a.sp", b.0.clone());
    let p = &s.pages[0];
    assert_eq!(
        (p.x.title.as_str(), p.y.title.as_str()),
        ("Wavenumber", "Transmittance")
    );
    assert_eq!(p.traces[0].y, y);
    assert_eq!(s.facts.title.as_deref(), Some("film"));
    for n in 0..b.0.len() {
        elmer::read(&b.0[..n]);
    }
}
