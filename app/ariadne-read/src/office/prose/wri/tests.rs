use super::*;

fn body(name: &str, b: &[u8]) -> (String, Package) {
    let source = Arc::new(Source::from_vec(name, b.to_vec()));
    assert!(super::super::sniff(b));
    let p = convert(&source).expect("读得出来");
    (p.text("word/document.xml").unwrap(), p)
}

#[test]
fn a_write_file() {
    let (s, p) = body("note.wri", include_bytes!("../samples/note.wri"));
    assert!(s.contains("The Harbour Report"));
    assert!(s.contains("caf\u{e9}s"), "{s}");
    assert!(s.contains("<b/><bCs/><sz val=\"40\"/>") || s.contains("<sz val=\"40\"/>"));
    assert_eq!(s.matches("superscript").count(), 1);
    assert_eq!(s.matches("subscript").count(), 1);
    // 四张图：图元文件、位图、静态对象、画图的嵌入对象。
    assert_eq!(s.matches("<pic>").count(), 4);
    assert_eq!(p.skipped, 0);
    // 后两张存的是同一幅，只留一份。
    assert_eq!(p.names().filter(|n| n.contains("media")).count(), 3);
    // 换页写在下一段上，不多出一个空行。
    assert_eq!(s.matches("<pageBreakBefore/>").count(), 1);
    // 页眉第一页没有，页脚有。
    assert!(s.contains("<titlePg/>"));
    assert_eq!(s.matches("<headerReference").count(), 1);
    assert_eq!(s.matches("<footerReference").count(), 2);
    let foot = p.names().find(|n| n.contains("footer")).unwrap().to_owned();
    let foot = p.text(&foot).unwrap();
    assert!(foot.contains("PAGE"));
    // 缩进从纸边量，版心要减掉。
    assert!(foot.contains("<ind left=\"0\" right=\"0\""), "{foot}");
}

#[test]
fn japanese_write() {
    let (s, _) = body("japan.wri", include_bytes!("../samples/japan.wri"));
    assert!(s.contains("\u{6771}\u{4eac}"), "{s}");
    assert!(s.contains("\u{ff2d}\u{ff33} \u{660e}\u{671d}"), "{s}");
}

#[test]
fn word_for_dos() {
    let (s, p) = body("letter.doc", include_bytes!("../samples/letter.doc"));
    assert!(
        s.contains("\u{e9}\u{fc}\u{df}\u{e4} \u{2592}\u{2588}"),
        "{s}"
    );
    for tag in ["<smallCaps/>", "<strike/>", "<u val=\"double\"/>", "<pBdr>"] {
        assert!(s.contains(tag), "{tag}");
    }
    assert_eq!(s.matches("<sectPr>").count(), 2);
    assert_eq!(s.matches("<col ").count(), 2);
    let notes = p.text("word/footnotes.xml").unwrap();
    assert!(notes.contains("The text of the footnote."));
    assert!(!s.contains("The text of the footnote."));
    assert_eq!(s.matches("footnoteReference").count(), 1);
}

/// 断在哪儿都不能出错，也不能一直转。
#[test]
fn torn_files() {
    for b in [
        &include_bytes!("../samples/note.wri")[..],
        include_bytes!("../samples/letter.doc"),
    ] {
        for n in (0..b.len()).step_by(37) {
            let _ = convert(&Arc::new(Source::from_vec("a.wri", b[..n].to_vec())));
        }
        for i in (0..b.len()).step_by(5) {
            let mut v = b.to_vec();
            v[i] ^= 0xFF;
            let _ = convert(&Arc::new(Source::from_vec("a.wri", v)));
        }
    }
}
