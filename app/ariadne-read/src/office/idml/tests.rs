use super::*;

/// 手工写的一份：两个跨页，带母版、分栏、绕排、脚注、表格、渐变、沿路径的字。
const SAMPLE: &[u8] = include_bytes!("sample.idml");

fn beside_none(_: &str) -> Option<Vec<u8>> {
    None
}

fn pages(b: &[u8], near: &dyn Fn(&str) -> Option<Vec<u8>>) -> (Vec<Sheet>, usize, Vec<String>) {
    let pkg = Package::open(b.to_vec()).unwrap();
    let part = |name: &str| parse(&text::marked(&pkg.text(name)?));
    let mut desk = desk(near);
    let doc = read(&part("designmap.xml").unwrap(), &part, &mut desk);
    let sheets = sheets(&doc, &mut desk);
    (sheets, desk.pictures.len(), desk.lost.into_iter().collect())
}

#[test]
fn names_of_links() {
    assert_eq!(file_name("file:/C:/a/b%20c/%E4%B8%AD.tif"), "\u{4e2d}.tif");
    assert_eq!(file_name("file:Mac%20HD:Links:x.psd"), "x.psd");
    assert_eq!(file_name(r"C:\a\b.eps"), "b.eps");
    // 出了文档旁边的不读。
    for bad in ["", "..", "a/b", r"..\a", "C:a"] {
        assert!(beside(Path::new("C:/none/a.idml"), bad).is_none());
    }
}

#[test]
fn what_is_on_the_pages() {
    let near = |name: &str| (name == "linked photo.png").then(|| b"\x89PNG\r\n\x1a\n".to_vec());
    let (sheets, _, lost) = pages(SAMPLE, &near);
    assert_eq!(sheets.len(), 3);
    assert!(sheets.iter().all(|s| s.size == (400.0, 560.0)));
    // 只有一张图不在旁边（另一张给的是坏的，也算没有）。
    assert_eq!(lost, ["linked photo.png", "not here.tif"]);
    let all: String = sheets.iter().map(|s| s.html.as_str()).collect();
    // 关着的图层、不显示的条件文本不在里面。
    assert!(!all.contains("gone"));
    assert!(
        !sheets[2]
            .html
            .contains("width:400pt;height:560pt\"><div class=\"o all\"")
    );
    // 跨两页的底条，两页上都有。
    let bar = |s: &Sheet| s.html.matches("linearGradient id").count();
    assert_eq!([0, 1].map(|i| bar(&sheets[i])), [1, 1]);
    // 母版的页脚每页一份，正文按框前后的关系流过去。
    assert!(all.contains("data-frames=\"uMF1m0\"") && all.contains("data-frames=\"uMF1m2\""));
    assert!(all.contains("data-frames=\"uF1 uF2 uF3\""), "{all}");
    assert!(all.contains("href=\"https://example.org/\""));
    // 冒号前面的几个字套上了嵌套样式。
    let at = all.find("Weather").unwrap();
    let plain = "Weather:<span style=\"color:#000000;font-weight:400;\"> nested";
    assert!(all[at..].starts_with(plain));
    assert!(all.contains("<ruby>\u{6f22}\u{5b57}<rt>\u{304b}\u{3093}\u{3058}</rt></ruby>"));
}

#[test]
fn colours() {
    let mut s = Styles::default();
    s.take(
        &parse(
            "<a><Color Self='c' Space='CMYK' ColorValue='0 0 0 50'/><Color Self='r' Space='RGB' \
             ColorValue='10 20 30'/><Color Self='l' Space='LAB' ColorValue='100 0 0'/><Tint \
             Self='t' BaseColor='r' TintValue='50'/></a>",
        )
        .unwrap(),
    );
    let flat = |id, tint| s.paint(Some(id), tint).flat();
    assert_eq!(flat("c", None), Some([128; 3]));
    assert_eq!(flat("r", Some(-1.0)), Some([10, 20, 30]));
    assert_eq!(flat("t", None), Some([133, 138, 143]));
    assert!(flat("l", None).unwrap().iter().all(|v| *v >= 254));
    assert_eq!(flat("Swatch/None", None), None);
    assert_eq!(flat("Color/Black", Some(50.0)), Some([128; 3]));
}

#[test]
fn weights_of_faces() {
    for (name, want) in [
        ("Regular", (400, false, None)),
        ("Semibold Italic", (600, true, None)),
        ("Light Condensed", (300, false, Some(75))),
        ("W6", (600, false, None)),
        ("ExtraBold Oblique", (800, true, None)),
    ] {
        assert_eq!(styles::face(name), want, "{name}");
    }
}

/// 从头打开：文字都在，页码填上了，片段和 InCopy 的稿子也行。
#[test]
fn opened() {
    if !crate::web::ready() {
        return;
    }
    let open =
        |name: &str, b: &[u8]| crate::open(Arc::new(Source::from_vec(name, b.to_vec()))).unwrap();
    let s = open("a.idml", SAMPLE);
    assert_eq!(s.page_count(), 3);
    let text = |s: &Arc<dyn Session>| {
        s.page_text(&Default::default())
            .unwrap()
            .unwrap()
            .chars
            .iter()
            .collect::<String>()
    };
    assert!(
        text(&s).contains("Harbour Notes \u{2022} 2"),
        "{}",
        text(&s)
    );
    let last = text(&s.open_page(2).unwrap());
    assert!(
        last.contains("Harbour Notes \u{2022} 4") && last.contains("third page"),
        "{last}"
    );
    let told = crate::missing(&*s, false).join(" ");
    assert!(told.contains("not here.tif"), "{told}");
    let story = include_str!("sample.icml");
    let s = open("a.icml", story.as_bytes());
    assert!(s.page_count() > 1);
    assert!(text(&s).contains("What the tide leaves"));
}

/// 写坏的不能让程序出错。
#[test]
fn damage() {
    let story = include_str!("sample.icml");
    let near = beside_none;
    for i in 0..60 {
        let mut b = story.as_bytes().to_vec();
        let n = b.len();
        for k in 0..12 {
            let at = (i * 7919 + k * 104_729) % n;
            if b[at].is_ascii_digit() {
                b[at] = b"0987-. "[(i + k) % 7];
            } else if b[at] == b'"' && k % 5 == 0 {
                b[at] = b' ';
            }
        }
        let Some(root) = String::from_utf8(b)
            .ok()
            .and_then(|t| parse(&text::marked(&t)))
        else {
            continue;
        };
        let mut desk = desk(&near);
        let doc = read(&root, &|_| None, &mut desk);
        sheets(&doc, &mut desk);
    }
}
