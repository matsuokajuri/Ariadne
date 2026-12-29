use std::path::Path;

use super::*;

const SIX: &[u8] = include_bytes!("../samples/six.wpd");
const FIVE: &[u8] = include_bytes!("../samples/five.wp5");
const MAC: &[u8] = include_bytes!("../samples/mac.wpd");
const FOUR: &[u8] = include_bytes!("../samples/four.wp");

fn body(b: &[u8]) -> (String, Package) {
    let p = convert(b).expect("读得出来");
    (p.text("word/document.xml").unwrap(), p)
}

/// 去掉标签，只看字。
fn words(s: &str) -> String {
    let mut out = String::new();
    let mut tag = false;
    for c in s.chars() {
        match c {
            '<' => tag = true,
            '>' => tag = false,
            c if !tag => out.push(c),
            _ => {}
        }
    }
    out
}

#[test]
fn six() {
    assert!(sniff(SIX));
    let (s, p) = body(SIX);
    let w = words(&s);
    // 扩充的字、软空格、撤销掉的内容。
    assert!(
        w.contains("caf\u{e9} na\u{ef}ve \u{2019}quoted\u{2018} \u{3b1}\u{411}."),
        "{w}"
    );
    assert!(w.contains("Long enough to wrap on"));
    assert!(!w.contains("DELETED"));
    for tag in [
        "<smallCaps/>",
        "<strike/>",
        "<u val=\"double\"/>",
        "<shd val=\"clear\" fill=\"FFFF00\"/>",
        "<color val=\"C80000\"/>",
        "<sz val=\"29\"/>",
        "<gridSpan val=\"3\"/>",
        "<vMerge val=\"restart\"/>",
        "<vMerge/>",
        "<trHeight val=\"600\" hRule=\"atLeast\"/><tblHeader/>",
        "<tab val=\"decimal\"",
        "<footnoteReference",
        "<endnoteReference",
        "<commentReference",
        "<cols num=\"2\"",
        "<txbxContent>",
    ] {
        assert!(s.contains(tag), "{tag}");
    }
    assert_eq!(s.matches("<pic>").count(), 2);
    // 第一页不显示页眉，页脚照样有。
    assert!(s.contains("<titlePg/>"));
    let notes = p.text("word/footnotes.xml").unwrap();
    assert_eq!(words(&notes).trim(), "The text of the footnote.");
    assert!(
        p.text("word/comments.xml")
            .unwrap()
            .contains("Check this figure.")
    );
    let foot: Vec<String> = p
        .names()
        .filter(|n| n.contains("footer"))
        .map(|n| p.text(n).unwrap())
        .collect();
    assert!(foot[0].contains("PAGE") && foot[0].contains("NUMPAGES"));
}

#[test]
fn inside_ole() {
    let b = specular_office::fixture::cfb(&[("PerfectOffice_MAIN", SIX)]);
    assert!(sniff(&b));
    assert!(body(&b).0.contains("Report"));
}

#[test]
fn five() {
    assert!(sniff(FIVE));
    let (s, p) = body(FIVE);
    let w = words(&s);
    assert!(
        w.contains("underlined and \u{e9}t\u{e9}. The line goes on until it wraps."),
        "{w}"
    );
    assert!(s.contains("<jc val=\"center\"/></pPr><r><rPr><rFonts ascii=\"Arial\""));
    assert!(s.contains("line=\"480\""));
    assert_eq!(s.matches("<pic>").count(), 1);
    assert_eq!(s.matches("<vMerge").count(), 2);
    assert!(
        p.text("word/footnotes.xml")
            .unwrap()
            .contains("A footnote from version 5.")
    );
    // 页眉里的页码、页脚正中的页码。
    let bands: String = p
        .names()
        .filter(|n| n.contains("header") || n.contains("footer"))
        .map(|n| p.text(n).unwrap())
        .collect();
    // 单页、双页各写一份。
    assert_eq!(bands.matches("PAGE").count(), 4);
}

#[test]
fn mac() {
    assert!(sniff(MAC));
    let (s, p) = body(MAC);
    let w = words(&s);
    assert!(w.contains("green and r\u{e9}sum\u{e9}. Next words."), "{w}");
    assert!(s.contains("<gridSpan val=\"2\"/>"));
    assert!(s.contains("<shd val=\"clear\" fill=\"C0E0FF\"/>") || s.contains("C0E0FF"));
    assert!(
        p.text("word/footnotes.xml")
            .unwrap()
            .contains("A Mac footnote.")
    );
}

#[test]
fn four() {
    assert!(!sniff(FOUR));
    assert!(is_old(Path::new("a.wp"), FOUR));
    // 名字不像的、内容就是文字的，都不去认。
    assert!(!is_old(Path::new("a.txt"), FOUR));
    assert!(!is_old(Path::new("a.wp"), "文字文件，没有码。".as_bytes()));
    assert!(!is_old(Path::new("a.wp"), b"plain text only"));
    let (s, p) = body(FOUR);
    let w = words(&s);
    assert!(w.contains("in caf\u{e9}s. Second part"), "{w}");
    assert!(s.contains("subscript"));
    assert!(
        p.text("word/footnotes.xml")
            .unwrap()
            .contains("An old footnote.")
    );
    let head = p.names().find(|n| n.contains("header")).unwrap().to_owned();
    assert_eq!(words(&p.text(&head).unwrap()), "Old header");
}

#[test]
fn locked_and_torn() {
    let mut b = SIX.to_vec();
    b[12] = 9;
    assert!(convert(&b).is_err());
    for b in [SIX, FIVE, MAC, FOUR] {
        for n in (0..b.len()).step_by(29) {
            let _ = convert(&b[..n]);
        }
        for i in (16..b.len()).step_by(3) {
            for x in [0xFF, 0x41] {
                let mut v = b.to_vec();
                v[i] ^= x;
                let _ = convert(&v);
            }
        }
    }
}

#[test]
fn font_names() {
    for (a, b) in [
        ("Arial Bold", "Arial"),
        ("Times New Roman Regular", "Times New Roman"),
        ("Courier 10cpi", "Courier New"),
        ("Book Antiqua", "Book Antiqua"),
        ("Humanst521 Lt BT", "Humanst521 Lt"),
        ("CG Times (Scalable)", "Times New Roman"),
    ] {
        assert_eq!(font_name(a), b);
    }
}
