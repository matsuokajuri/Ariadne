use super::*;

fn made(name: &str, text: &str) -> Draft {
    let source = Source::from_vec(name, text.as_bytes().to_vec());
    read(&source, &crate::extension(source.path())).unwrap()
}

fn glyph<'a>(d: &'a Draft, name: &str) -> &'a DraftGlyph {
    d.glyphs.iter().find(|g| g.name == name).unwrap()
}

/// 轮廓的左、下、右、上。
fn edges(g: &DraftGlyph) -> [f32; 4] {
    let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for el in &g.path {
        let (x, y) = match *el {
            PathEl::MoveTo(x, y) | PathEl::LineTo(x, y) => (x, y),
            PathEl::QuadTo(_, _, x, y) | PathEl::CubicTo(_, _, _, _, x, y) => (x, y),
            PathEl::Close => continue,
        };
        b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
    }
    b.map(f32::round)
}

const FORGE: &str = "SplineFontDB: 3.2
FontName: Boxy-Bold
FullName: Boxy Bold
FamilyName: Boxy
Weight: Bold
ItalicAngle: 0
Ascent: 800
Descent: 200
Order2: 0
BeginChars: 65536 3

StartChar: A
Encoding: 65 65 0
Width: 600
Flags: W
LayerCount: 2
Back
SplineSet
0 0 m 0
 999 999 l 0
EndSplineSet
Fore
SplineSet
100 0 m 1
 100 700 l 1
 300 700 500 350 500 0 c 0
 100 0 l 1
EndSplineSet
EndChar

StartChar: Aacute
Encoding: 193 193 1
AltUni2: 000391.ffffffff.0 000041.00fe01.0
Width: 620
Fore
Refer: 0 65 N 1 0 0 1 10 0 2
Refer: 2 -1 S 0.5 0 0 0.5 200 720 2
EndChar

StartChar: mark
Encoding: 65537 -1 2
Width: 200
Fore
SplineSet
0 0 m 1
 100 0 l 1
 100 100 l 1
 0 0 l 1
EndSplineSet
EndChar
EndChars
EndSplineFont
";

#[test]
fn a_font_of_fontforge() {
    let d = made("a.sfd", FORGE);
    assert_eq!(
        (&*d.family, &*d.style, d.units_per_em),
        ("Boxy", "Bold", 1000.0)
    );
    let a = glyph(&d, "A");
    assert_eq!((a.chars.clone(), a.advance), (vec![65], 600.0));
    assert_eq!(edges(a), [100.0, 0.0, 500.0, 700.0]);
    // 用别的字形拼起来的。
    let two = glyph(&d, "Aacute");
    assert_eq!(two.chars, [193, 0x391]);
    assert_eq!(edges(two), [110.0, 0.0, 510.0, 770.0]);
    assert!(glyph(&d, "mark").chars.is_empty());
    let source = Arc::new(Source::from_vec("a.sfd", FORGE.into()));
    let s = crate::open(source).unwrap();
    assert!(s.page_count() >= 1);
    let font = specular_font::open(&d.to_opentype(), Limits::default()).unwrap();
    assert_eq!(font.faces[0].glyph_index('Á'), Some(2));
    // 二次曲线的字体，两个控制点写成同一个。
    let quad = FORGE.replace("Order2: 0", "Order2: 1");
    let quad = quad.replace("300 700 500 350", "500 700 500 700");
    let d = made("a.sfd", &quad);
    let path = &glyph(&d, "A").path;
    assert!(
        path.contains(&PathEl::QuadTo(500.0, 700.0, 500.0, 0.0)),
        "{path:?}"
    );
}

#[test]
fn fonts_of_glyphs() {
    let old = r#"{
.appVersion = "1347"; familyName = "圆 Test"; unitsPerEm = 1000;
fontMaster = ( { ascender = 750; descender = -250; id = "M-1"; name = Light; } );
glyphs = (
{ glyphname = a; unicode = 0061; layers = (
 { layerId = other; width = 1; },
 { layerId = "M-1"; width = 500; paths = ( { closed = 1; nodes = ( "0 0 LINE", "0 400 LINE", "100 400 OFFCURVE", "400 300 OFFCURVE", "400 0 CURVE SMOOTH" ); } ); } ); },
{ glyphname = adieresis; unicode = "00E4,0101"; layers = ( { layerId = "M-1"; width = 520; components = ( { name = a; transform = "{1, 0, 0, 1, 20, 0}"; } ); } ); }
); }"#;
    let d = made("a.glyphs", old);
    assert_eq!(
        (&*d.family, d.ascent, d.descent),
        ("圆 Test", 750.0, -250.0)
    );
    let a = glyph(&d, "a");
    assert_eq!((a.chars.clone(), a.advance), (vec![0x61], 500.0));
    assert_eq!(a.path[0], PathEl::MoveTo(400.0, 0.0));
    assert!(
        a.path
            .contains(&PathEl::CubicTo(100.0, 400.0, 400.0, 300.0, 400.0, 0.0))
    );
    let b = glyph(&d, "adieresis");
    assert_eq!(b.chars, [0xE4, 0x101]);
    assert_eq!(edges(b), [20.0, 0.0, 420.0, 400.0]);
    let new = r#"{ .formatVersion = 3; formatVersion = 3; familyName = New; unitsPerEm = 2000;
metrics = ( { type = ascender; }, { type = descender; } );
fontMaster = ( { id = m; metricValues = ( { pos = 1600; }, { pos = -400; } ); name = Regular; } );
glyphs = ( { glyphname = b; unicode = 98; layers = ( { layerId = m; width = 700; shapes = (
 { closed = 1; nodes = ( (0,0,l), (200,0,l), (200,100,ls) ); },
 { ref = c; pos = (50,60); scale = (2,2); angle = 90; } ); } ); },
 { glyphname = c; layers = ( { layerId = m; width = 700; shapes = ( { closed = 1; nodes = ( (0,0,l), (10,0,l), (10,20,l) ); } ); } ); } ); }"#;
    let d = made("b.glyphs", new);
    assert_eq!(
        (d.ascent, d.descent, d.units_per_em),
        (1600.0, -400.0, 2000.0)
    );
    let b = glyph(&d, "b");
    assert_eq!(b.chars, [98]);
    // 放大两倍、逆时针转九十度，再挪过去。
    let turned = DraftGlyph {
        path: b.path[5..].to_vec(),
        ..DraftGlyph::default()
    };
    assert_eq!(edges(&turned), [10.0, 60.0, 50.0, 80.0]);
}

const INFO: &str = r#"<plist version="1.0"><dict><key>familyName</key><string>Uni</string><key>styleName</key><string>Thin</string><key>unitsPerEm</key><integer>1000</integer><key>ascender</key><integer>800</integer><key>descender</key><integer>-200</integer></dict></plist>"#;
const LIST: &str = r#"<plist version="1.0"><dict><key>A</key><string>A_.glif</string><key>B</key><string>B_.glif</string></dict></plist>"#;
const ONE: &str = r#"<?xml version="1.0"?><glyph name="A" format="2"><advance width="640"/><unicode hex="0041"/><outline>
<contour><point x="0" y="0" type="line"/><point x="300" y="0" type="line"/><point x="300" y="300"/><point x="0" y="300"/><point x="0" y="150" type="qcurve"/></contour>
<contour><point x="5" y="5" type="move" name="top"/></contour></outline></glyph>"#;
const TWO: &str = r#"<glyph name="B" format="2"><advance width="100"/><outline><component base="A" xScale="-1" xOffset="300"/></outline></glyph>"#;

#[test]
fn a_folder_of_ufo() {
    let dir = std::env::temp_dir().join(format!("ariadne-ufo-{}.ufo", std::process::id()));
    std::fs::create_dir_all(dir.join("glyphs")).unwrap();
    for (name, text) in [
        ("fontinfo.plist", INFO),
        ("glyphs/contents.plist", LIST),
        ("glyphs/A_.glif", ONE),
        ("glyphs/B_.glif", TWO),
    ] {
        std::fs::write(dir.join(name), text).unwrap();
    }
    assert!(in_ufo(&dir.join("fontinfo.plist")));
    let source = Source::open(dir.join("fontinfo.plist")).unwrap();
    let d = read(&source, "plist").unwrap();
    assert_eq!((&*d.full_name, d.glyphs.len()), ("Uni Thin", 2));
    let a = glyph(&d, "A");
    assert_eq!(a.path.len(), 6);
    // 两个控制点正中间补出来的点。
    assert!(a.path.contains(&PathEl::QuadTo(300.0, 300.0, 150.0, 300.0)));
    assert_eq!(edges(glyph(&d, "B")), [0.0, 0.0, 300.0, 300.0]);
    let source = Source::open(dir.join("glyphs/B_.glif")).unwrap();
    let d = read(&source, "glif").unwrap();
    assert_eq!((d.glyphs.len(), &*d.glyphs[0].name), (1, "B"));
    assert_eq!(d.glyphs[0].path.len(), 6);
    drop(source);
    let _ = std::fs::remove_dir_all(dir);
    let zip = specular_office::fixture::zip(&[
        ("Uni.ufo/fontinfo.plist", INFO.as_bytes()),
        ("Uni.ufo/glyphs/contents.plist", LIST.as_bytes()),
        ("Uni.ufo/glyphs/A_.glif", ONE.as_bytes()),
        ("Uni.ufo/glyphs/B_.glif", TWO.as_bytes()),
    ]);
    let d = read(&Source::from_vec("Uni.ufoz", zip), "ufoz").unwrap();
    assert_eq!(d.glyphs.len(), 2);
}

#[test]
fn a_dump_of_fonttools() {
    let text = r#"<?xml version="1.0" encoding="UTF-8"?><ttFont sfntVersion="\x00\x01\x00\x00" ttLibVersion="4.40">
<head><unitsPerEm value="2048"/></head><hhea><ascent value="1900"/><descent value="-500"/></hhea>
<hmtx><mtx name="a" width="1000" lsb="0"/><mtx name="b" width="900" lsb="0"/></hmtx>
<cmap><tableVersion version="0"/><cmap_format_4 platformID="3" platEncID="1" language="0"><map code="0x61" name="a"/></cmap_format_4>
<cmap_format_0 platformID="1" platEncID="0" language="0"><map code="0x80" name="b"/></cmap_format_0></cmap>
<glyf><TTGlyph name="a" xMin="0"><contour><pt x="0" y="0" on="1"/><pt x="100" y="200" on="0"/><pt x="200" y="0" on="1"/></contour><instructions/></TTGlyph>
<TTGlyph name="b"><component glyphName="a" x="10" y="20" scale="0.5" flags="0x4"/></TTGlyph></glyf>
<name><namerecord nameID="1" platformID="3" platEncID="1" langID="0x409">
      Dumped
    </namerecord></name></ttFont>"#;
    let d = made("a.ttx", text);
    assert_eq!(
        (&*d.family, d.units_per_em, d.ascent),
        ("Dumped", 2048.0, 1900.0)
    );
    assert_eq!(glyph(&d, "a").chars, [0x61]);
    assert!(glyph(&d, "b").chars.is_empty());
    assert_eq!(edges(glyph(&d, "b")), [10.0, 20.0, 110.0, 20.0]);
    // 不认得的照文字显示。
    let other = Arc::new(Source::from_vec("a.ttx", b"<x/>".to_vec()));
    assert!(draft(&other, "ttx").is_none());
    assert!(crate::open(other).is_ok());
}
