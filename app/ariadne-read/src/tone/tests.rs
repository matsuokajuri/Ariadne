use specular_color::math::rgb_to_pcs;
use specular_color::profiles::matrix_shaper_icc;

use super::*;

fn profile() -> Vec<u8> {
    let m = rgb_to_pcs([0.68, 0.32], [0.265, 0.69], [0.15, 0.06], [0.3127, 0.3290]);
    matrix_shaper_icc(&m, 2.2, "A wide screen")
}

#[test]
fn a_profile() {
    let b = profile();
    let (a, c) = icc::named(&b);
    assert_eq!(a.as_deref(), Some("A wide screen"));
    assert_eq!(a, c);
    let s = icc::draw(&b, "file").unwrap().done();
    assert!(s.contains(">A wide screen<"), "{s}");
    // 没有写原来的白点，照换算过的说；范围比 sRGB 大三分之一左右。
    assert!(s.contains("x 0.345") && s.contains("y 0.358"), "{s}");
    let n = s.split("sRGB ").nth(1).unwrap();
    let n: u32 = n
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .unwrap();
    assert!((130..142).contains(&n), "{n}");
    assert_eq!(s.matches("stroke-width=\"2\"").count(), 3);
    assert!(icc::draw(b"nothing", "a").is_none());
    // 哪儿坏了都不能出事。
    for i in 0..b.len() {
        let mut b = b.clone();
        b[i] ^= 0xFF;
        let _ = icc::draw(&b, "a");
    }
}

#[test]
fn printed_ink() {
    // 只有头和说明、读不出颜色的，照样说得出是什么。
    let mut b = vec![0u8; 132];
    b[8] = 2;
    b[12..24].copy_from_slice(b"prtrCMYKLab ");
    b[36..40].copy_from_slice(b"acsp");
    let s = icc::draw(&b, "press").unwrap().done();
    assert!(s.contains(">press<") && s.contains(">CMYK<") && s.contains(">ICC 2.0<"));
}

#[test]
fn opened_as_a_picture() {
    let open = |name: &str, b: Vec<u8>| {
        let source = Arc::new(Source::from_vec(name, b));
        crate::open(source).unwrap()
    };
    for (name, b) in [
        ("a.icc", profile()),
        ("a.cube", lut::tests::sample().into_bytes()),
    ] {
        let s = open(name, b);
        assert_eq!(s.info().format, Format::Svg, "{name}");
    }
    // 分子的 `.cube` 不归这里管。
    let s = b"title\ncomment\n1 0 0 0\n2 1 0 0\n2 0 1 0\n2 0 0 1\n1 0 0 0 0\n0 1 2 3 4 5 6 7\n";
    let s = open("b.cube", s.to_vec());
    assert_ne!(s.info().format, Format::Svg);
}
