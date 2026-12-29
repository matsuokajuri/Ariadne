use std::io::Write as _;

use specular_core::CancelToken;

use super::*;

const PAGES: &str = include_str!("sample.xml");

fn file(name: &str, text: &str) -> Arc<Source> {
    let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    z.write_all(text.as_bytes()).unwrap();
    Arc::new(Source::from_vec(name, z.finish().unwrap()))
}

fn words(s: &dyn Session) -> String {
    let t = s.page_text(&CancelToken::new()).unwrap().unwrap();
    t.chars.iter().collect()
}

#[test]
fn a_handwritten_note() {
    let folder = std::env::temp_dir().join(format!("ariadne-xournal-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let paper = include_bytes!("turned.pdf");
    std::fs::write(folder.join("slides.pdf"), paper).unwrap();
    let source = file(folder.join("a.xopp").to_str().unwrap(), PAGES);
    let s = open(&source).unwrap().unwrap();
    assert_eq!(s.info().format, Format::Pdf);
    assert_eq!(s.page_count(), 4);
    let size = |s: &dyn Session| (s.info().width, s.info().height);
    let first = size(&*s);
    assert_eq!(words(&*s).trim(), "Hello <b>\n第二行");
    // 批注的 PDF：横过来的一页，字和图章都在。
    let two = s.open_page(1).unwrap();
    let two_by_one = size(&*two);
    assert_eq!((first.0 * 3, two_by_one.0), (first.1 * 4, two_by_one.1 * 2));
    assert_eq!(words(&*two).trim(), "Turned");
    let told = crate::missing(&*s, false);
    assert_eq!(told, ["未找到作为背景的文件：gone.png"]);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn colors_and_numbers() {
    assert_eq!(color("#ff000080", false), ([1.0, 0.0, 0.0], 128));
    assert_eq!(color("blue", true).0[0], f64::from(0xA0) / 255.0);
    assert_eq!(color("?", true).0, [1.0; 3]);
    assert_eq!(numbers("1 nan 2.5"), [1.0, 0.0, 2.5]);
    assert_eq!(count(Some("12ll")), 12);
    let none = open(&Arc::new(Source::from_vec("a.xoj", b"<html/>".to_vec())));
    assert!(none.is_none());
    let empty = open(&Arc::new(Source::from_vec("a.xoj", b"<xournal/>".to_vec())));
    assert!(empty.unwrap().is_err());
}
