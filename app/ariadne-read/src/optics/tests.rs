use super::*;
use specular_office::fixture::cfb;

fn wide(s: &str) -> Vec<u8> {
    let mut b = vec![0xff, 0xfe];
    b.extend(s.encode_utf16().flat_map(u16::to_le_bytes));
    b
}

/// 一个 16 位的平面，像素从 `from` 开始数。
fn tif(from: u16) -> Vec<u8> {
    let s = Stack {
        size: (4, 3),
        bytes: 2,
        samples: 1,
        planes: [(
            (0, 0, 0),
            (from..from + 12).flat_map(u16::to_le_bytes).collect(),
        )]
        .into(),
        ..Stack::default()
    };
    s.tiff().unwrap().0
}

const MAIN: &str = r#"[ProfileSaveInfo]
IniFileName0="a.oif.files\s_C001Z001.pty"
[Axis 0 Parameters Common]
AxisCode="X"
MaxSize=4
StartPosition=0
EndPosition=2
UnitName="um"
[Axis 3 Parameters Common]
AxisCode="Z"
MaxSize=2
Interval=-500.0
UnitName="nm"
[Reference Image Parameter]
WidthConvertValue=0.25
WidthUnit="um"
HeightConvertValue=0.25
HeightUnit="um"
[Channel 1 Parameters]
CH Name="CHS1"
DyeName="DAPI"
EmissionWavelength=461
[Channel 2 Parameters]
CH Name="CHS2"
[Acquisition Parameters Common]
ImageCaputreDate='2008-01-02 03:04:05'
"#;

fn summary(s: &Arc<dyn Session>) -> specular_decode::science::ScienceSummary {
    s.science().cloned().expect("a stack")
}

#[test]
fn an_oib_reads_like_its_folder() {
    let info = wide(
        "[OibSaveInfo]\r\nStorage00001=a.oif.files\r\nStream00001=a.oif\r\nStream00002=s_C001Z001.tif\r\nStream00003=s_C002Z001.tif\r\nStream00004=s_C001Z002.tif\r\nStream00005=s_C002Z002.tif\r\nStream00006=s_C001Z001-R001.tif\r\n",
    );
    let main = wide(MAIN);
    let all = [tif(0), tif(100), tif(200), tif(300), tif(400)];
    let b = cfb(&[
        ("OibInfo.txt", &info),
        ("Stream00001", &main),
        ("Storage00001/Stream00002", &all[0]),
        ("Storage00001/Stream00003", &all[1]),
        ("Storage00001/Stream00004", &all[2]),
        ("Storage00001/Stream00005", &all[3]),
        ("Storage00001/Stream00006", &all[4]),
    ]);
    let own = oib(&b).unwrap();
    assert_eq!((own.size, own.bytes, own.planes.len()), ((4, 3), 2, 4));
    assert_eq!(own.planes[&(1, 2, 0)][..4], [44, 1, 45, 1]);
    assert_eq!(own.step, [Some(0.25), Some(0.25), Some(0.5), None]);
    let names: Vec<&str> = own.channels.values().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["DAPI", "CHS2"]);
    assert_eq!(own.rows[0].1, "'2008-01-02 03:04:05'");
    let s = open(&Arc::new(Source::from_vec("a.oib", b))).unwrap();
    let k = summary(&s);
    assert_eq!((k.width, k.height), (4, 3));
    let lens: Vec<_> = k.axes.iter().map(|a| a.len).collect();
    assert_eq!(lens, [2, 2]);
    assert!(crate::remarks::of(&*s).is_empty());
}

#[test]
fn an_oif_needs_its_folder() {
    let dir = crate::scratch::Scratch::new().unwrap();
    let p = dir.dir.join("a.oif");
    std::fs::write(&p, wide(MAIN)).unwrap();
    let get = || open(&Arc::new(Source::open(&p).unwrap()));
    assert!(get().is_err());
    let f = dir.dir.join("a.oif.files");
    std::fs::create_dir(&f).unwrap();
    std::fs::write(f.join("s_C001Z001.tif"), tif(0)).unwrap();
    std::fs::write(f.join("s_C002Z002.tif"), tif(9)).unwrap();
    std::fs::write(f.join("s_Thumb.bmp"), b"BM").unwrap();
    let s = get().unwrap();
    // 两个通道、两层，缺了两个平面。
    assert_eq!(crate::remarks::of(&*s).len(), 1);
}

fn number(v: i32) -> Vec<u8> {
    [&3i16.to_le_bytes()[..], &v.to_le_bytes()].concat()
}

fn record(at: [i32; 3], tile: i32, bytes: i32, valid: i32, data: &[u8]) -> Vec<u8> {
    let mut b: Vec<u8> = Vec::new();
    for k in 0..10 {
        b.extend(number(k));
    }
    // 一段带长度的文字。
    b.extend(8i16.to_le_bytes());
    b.extend(4i32.to_le_bytes());
    b.extend(b"a\0b\0");
    b.extend([0; 2]);
    b.extend(40i32.to_le_bytes());
    b.extend([0; 8]);
    let [c, z, t] = at;
    for v in [z, c, t, 0, tile] {
        b.extend(v.to_le_bytes());
    }
    b.extend([0; 12]);
    for k in 0..5 {
        b.extend(number(k));
    }
    b.extend([0; 4]);
    for v in [4, 3, 0, bytes, 0, 0, valid] {
        b.extend(v.to_le_bytes());
    }
    b.extend(data);
    b
}

fn labels(all: &[(i32, Vec<u8>)]) -> Vec<u8> {
    let mut b = vec![0; 8];
    b.extend((all.len() as i32).to_le_bytes());
    for (k, v) in all {
        b.extend(v);
        b.extend(3i16.to_le_bytes());
        b.extend(k.to_le_bytes());
        b.extend([0; 10]);
    }
    b
}

fn real(v: f64) -> Vec<u8> {
    [&5i16.to_le_bytes()[..], &v.to_le_bytes()].concat()
}

fn text(s: &str) -> Vec<u8> {
    // 长度算上结尾的零。
    let w = s.encode_utf16().chain([0]);
    let w: Vec<u8> = w.flat_map(u16::to_le_bytes).collect();
    [&8i16.to_le_bytes()[..], &(w.len() as i32).to_le_bytes(), &w].concat()
}

#[test]
fn zvi_planes_and_tags() {
    let grey = |from: u16| {
        (from..from + 12)
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>()
    };
    let packed = {
        use std::io::Write as _;
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        z.write_all(&grey(50)).unwrap();
        [b"WZL\0\0\0\0\0", &z.finish().unwrap()[..]].concat()
    };
    let items = [
        record([0, 0, 0], 0, 2, 2, &grey(0)),
        record([1, 0, 0], 0, 2, 0, &packed),
        record([0, 0, 0], 1, 2, 2, &grey(7)),
    ];
    let own = labels(&[
        (769, real(0.5)),
        (772, real(0.5)),
        (1284, text("FITC")),
        (1282, number(0x0000_ff00)),
        (1537, text("甲")),
    ]);
    let b = cfb(&[
        ("Image/Item(1)/Contents", &items[0]),
        ("Image/Item(1)/Tags/Contents", &own),
        ("Image/Item(2)/Contents", &items[1]),
        ("Image/Item(3)/Contents", &items[2]),
    ]);
    let s = zvi(&b).unwrap();
    assert_eq!((s.size, s.planes.len(), s.tiles), ((4, 3), 2, 2));
    assert_eq!(s.planes[&(1, 0, 0)], grey(50));
    assert_eq!(s.channels[&0].name, "FITC");
    assert_eq!(s.channels[&0].colour, Some([0, 255, 0]));
    assert_eq!(s.step[0], Some(0.5));
    assert_eq!(s.rows[0].1, "甲");
    let s = open(&Arc::new(Source::from_vec("a.zvi", b))).unwrap();
    assert_eq!(crate::remarks::of(&*s).len(), 1);
    assert_eq!(name(s.source().path()), Some("Zeiss AxioVision (ZVI)"));
}

#[test]
fn colour_is_kept_the_other_way_round() {
    let own: Vec<u8> = (0..12).flat_map(|_| [10, 20, 200]).collect();
    let b = cfb(&[("Image/Item(1)/Contents", &record([0, 0, 0], 0, 3, 2, &own))]);
    let s = zvi(&b).unwrap();
    assert_eq!(s.samples, 3);
    assert_eq!(s.planes[&(0, 0, 0)][..3], [200, 20, 10]);
    let s = open(&Arc::new(Source::from_vec("a.zvi", b))).unwrap();
    let r = s
        .decode(
            &specular_decode::DecodeRequest::full(1),
            &specular_core::CancelToken::new(),
        )
        .unwrap();
    let p = crate::pixels::to_rgba(r, specular_core::Orientation::NORMAL).unwrap();
    assert_eq!(p.data[..4], [200, 20, 10, 255]);
}

#[test]
fn broken_ones_end() {
    let whole = record([0, 0, 0], 0, 2, 2, &[0; 24]);
    for n in 0..whole.len() {
        let b = cfb(&[("Image/Item(1)/Contents", &whole[..n])]);
        assert!(
            open(&Arc::new(Source::from_vec("a.zvi", b))).is_err(),
            "{n}"
        );
    }
    for n in [0, 3, 40] {
        let b = cfb(&[(
            "OibInfo.txt",
            &wide("[OibSaveInfo]\r\nStream1=a.oif")[..n.min(20)],
        )]);
        assert!(open(&Arc::new(Source::from_vec("a.oib", b))).is_err());
    }
}
