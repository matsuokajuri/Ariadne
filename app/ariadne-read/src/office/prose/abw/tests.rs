use super::*;

const LETTER: &str = include_str!("../samples/letter.abw");

fn body(b: &[u8]) -> (String, Package) {
    assert!(sniff(b));
    let p = convert(b).expect("读得出来");
    (p.text("word/document.xml").unwrap(), p)
}

#[test]
fn a_letter() {
    let (s, p) = body(LETTER.as_bytes());
    // 编号自己算：第二级接着上一级的。
    for label in [">1.<", ">2.<", ">2.a)<", ">2.b)<", ">3.<", ">\u{2022}<"] {
        assert!(s.contains(label), "{label}: {s}");
    }
    // 两截字中间的空格还在。
    assert!(s.contains("</r><r><rPr><rFonts ascii=\"Times New Roman\" hAnsi=\"Times New Roman\" eastAsia=\"Times New Roman\" cs=\"Times New Roman\"/><color val=\"000000\"/><sz val=\"24\"/><szCs val=\"24\"/></rPr><t space=\"preserve\"> </t></r>"), "{s}");
    assert_eq!(s.matches("<tbl>").count(), 1);
    assert!(s.contains("<gridSpan val=\"2\"/>"));
    assert_eq!(s.matches("<vMerge").count(), 2);
    assert_eq!(s.matches("<pic>").count(), 1);
    assert_eq!(s.matches("<txbxContent>").count(), 1);
    assert!(s.contains("<ins id=\"1\"") && s.contains("<del id=\"2\""));
    assert!(s.contains("<delText"));
    // 目录列出两个标题，点了能过去。
    assert_eq!(s.matches("<hyperlink anchor=\"_Head").count(), 2);
    assert!(
        p.text("word/footnotes.xml")
            .unwrap()
            .contains("The text of the note.")
    );
    assert_eq!(s.matches("<footerReference").count(), 2);
    assert_eq!(s.matches("<headerReference").count(), 1);
    assert!(s.contains("w=\"11906\" h=\"16838\""));
    assert_eq!(p.skipped, 0);
}

#[test]
fn packed_and_torn() {
    use std::io::Write;
    let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    z.write_all(LETTER.as_bytes()).unwrap();
    let z = z.finish().unwrap();
    assert!(body(&z).0.contains("The first heading"));
    // 断在半路的，读到的部分照样显示，并且说明不完整。
    let (s, p) = body(&LETTER.as_bytes()[..5000]);
    assert!(s.contains("The first heading"));
    assert_eq!(p.skipped, 1);
    for n in (0..LETTER.len()).step_by(211) {
        let _ = convert(&LETTER.as_bytes()[..n]);
    }
}

#[test]
fn numbers() {
    assert_eq!(letters(28), "AB");
    assert_eq!(roman(1994), "MCMXCIV");
    assert_eq!(length("12pt"), Some(12.0));
    assert_eq!(length("0.5"), Some(36.0));
    assert_eq!(length("14pt+"), Some(14.0));
    assert_eq!(length("wide"), None);
    assert_eq!(revised("1,-2"), Some(("del", 2)));
    assert_eq!(revised("!3{a:b}"), None);
}
