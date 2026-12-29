use super::*;

const XML: &str = include_str!("sample.cdxml");
const BINARY: &[u8] = include_bytes!("sample.cdx");

fn svg(root: &crate::office::xml::El) -> String {
    let art = draw::draw(root);
    assert!(!art.lost);
    art.svg.unwrap()
}

/// 同一张图的两种写法画出来一样。
#[test]
fn both_kinds_draw_the_same() {
    let a = svg(&parse(XML).unwrap());
    let b = svg(&cdx::read(BINARY).unwrap());
    let count = |s: &str, what: &str| s.matches(what).count();
    for what in ["<path", "<text", "<tspan", "<ellipse", "<circle", "<rect"] {
        assert_eq!(count(&a, what), count(&b, what), "{what}");
    }
    let box_of = |s: &str| s.split("viewBox=\"").nth(1).unwrap()[..20].to_owned();
    assert_eq!(box_of(&a), box_of(&b));
    // 化学式里的数字是下标；没写字的氮补上了。
    assert!(a.contains(">SO</tspan>"));
    assert!(a.contains(">NH</tspan>"));
    assert!(b.contains("90 \u{b0}C"));
    // 有颜色的那个氧。
    assert!(a.contains("#ff0000") && b.contains("#ff0000"));
}

#[test]
fn torn_files_do_not_crash() {
    for n in (0..BINARY.len()).step_by(7) {
        if let Some(r) = cdx::read(&BINARY[..n]) {
            draw::draw(&r);
        }
    }
    for i in (28..BINARY.len()).step_by(3) {
        let mut b = BINARY.to_vec();
        b[i] ^= 0xFF;
        if let Some(r) = cdx::read(&b) {
            draw::draw(&r);
        }
    }
}

#[test]
fn opens_as_a_picture() {
    for (name, b) in [("a.cdxml", XML.as_bytes()), ("a.cdx", BINARY)] {
        let source = Arc::new(Source::from_vec(name, b.to_vec()));
        let s = open(&source).unwrap().unwrap();
        assert_eq!(s.info().format, Format::Svg);
    }
}
