use super::*;

fn body(name: &str, b: &[u8]) -> (String, Package) {
    let source = Arc::new(Source::from_vec(name, b.to_vec()));
    assert!(sniff(b));
    let p = convert(&source).expect("读得出来");
    assert!(p.lacks.is_empty(), "{:?}", p.lacks);
    (p.text("word/document.xml").unwrap(), p)
}

fn part(p: &Package, what: &str) -> String {
    let name = p.names().find(|n| n.contains(what)).unwrap().to_owned();
    p.text(&name).unwrap()
}

#[test]
fn works_for_windows() {
    let (s, p) = body("early.wps", include_bytes!("../samples/early.wps"));
    assert!(s.contains("caf\u{e9} \u{201c}quoted\u{201d}"), "{s}");
    for tag in [
        "<b/>",
        "<i/>",
        "<strike/>",
        "subscript",
        "<u val=\"single\"/>",
        "ascii=\"Arial\"",
        "<tab val=\"center\" leader=\"none\" pos=\"2880\"/>",
        "<tab val=\"right\" leader=\"dot\" pos=\"5760\"/>",
        "<jc val=\"both\"/>",
        "<color val=\"FF0000\"/>",
        "<pic>",
    ] {
        assert!(s.contains(tag), "{tag}");
    }
    assert!(s.contains("\u{2713}</t>"), "{s}");
    assert_eq!(s.matches("<pageBreakBefore/>").count(), 1);
    // 注文夹在正文里，只在页脚出现。
    assert_eq!(s.matches("footnoteReference").count(), 1);
    assert!(!s.contains("The text of the footnote."));
    assert!(part(&p, "footnotes").contains("The text of the footnote."));
    // 页眉里的 &p 是页码，&r 靠右。
    let head = part(&p, "header");
    assert!(head.contains("PAGE") && !head.contains('&'), "{head}");
    assert!(part(&p, "footer").contains("PAGE"));
}

#[test]
fn works_for_dos() {
    let (s, _) = body("early-dos.wps", include_bytes!("../samples/early-dos.wps"));
    assert!(s.contains("Works f\u{fc}r DOS"), "{s}");
    assert!(s.contains("\u{2554}\u{2550}\u{2550}\u{2557}"), "{s}");
    // 没有页眉、页脚，也没有字的一份。
    let mut b = vec![0; 0x180];
    b[..2].copy_from_slice(&[1, 0xFE]);
    b[0x1A..0x22].fill(0xFF);
    b[0x23] = 1;
    b[0x26..0x28].copy_from_slice(&[2, 1]);
    b[0x100..0x102].copy_from_slice(b"\r\n");
    assert!(sniff(&b));
}

#[test]
fn works_eight() {
    let (s, p) = body("later.wps", include_bytes!("../samples/later.wps"));
    for tag in [
        "caf\u{e9} \u{1F6A2}",
        "<t space=\"preserve\">1.</t>",
        "<t space=\"preserve\">2.</t>",
        "\u{F0FC}",
        "<hyperlink ",
        "<tab val=\"right\" leader=\"dot\" pos=\"7200\"/>",
        "<gridSpan val=\"2\"/>",
        "<vMerge val=\"restart\"/>",
        "<txbxContent>",
        "A box on the second page",
        "two lines",
        "Four and five",
        "line=\"360\" lineRule=\"auto\"",
    ] {
        assert!(s.contains(tag), "{tag}：{s}");
    }
    // 一张在文字里，一张是摆在页面上的对象。
    assert_eq!(s.matches("<pic>").count(), 2);
    assert_eq!(s.matches("<tbl>").count(), 1);
    assert!(part(&p, "footnotes").contains("The text of the footnote."));
    assert!(part(&p, "endnotes").contains("The text of the endnote."));
    assert!(part(&p, "header").contains("PAGE"));
    // 空的页脚不要。
    assert!(!s.contains("footerReference"));
    // 第二页的框挂在换页以后的段落上。
    let turn = s.find("<pageBreakBefore/>").unwrap();
    assert!(s.find("A box on").unwrap() > turn);
}

/// 哪一截写坏了都不能出事。
#[test]
fn broken_files() {
    for b in [
        &include_bytes!("../samples/early.wps")[..],
        include_bytes!("../samples/early-dos.wps"),
        include_bytes!("../samples/later.wps"),
    ] {
        for i in (0..b.len()).step_by(7) {
            let mut b = b.to_vec();
            b[i] ^= 0xFF;
            let source = Arc::new(Source::from_vec("a.wps", b));
            if sniff(source.bytes()) {
                let _ = convert(&source);
            }
        }
    }
}
