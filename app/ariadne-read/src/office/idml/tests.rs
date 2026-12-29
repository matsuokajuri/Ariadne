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

/// Scribus 的：两页并排，文章流过三个框，有组、表格、转过的、带在文件里的图片。
const PIER: &str = include_str!("sample.sla");

#[test]
fn scribus_pages() {
    if !crate::web::ready() {
        return;
    }
    let source = Arc::new(Source::from_vec("a.sla", PIER.as_bytes().to_vec()));
    let s = scribus::open(&source).unwrap().unwrap();
    assert_eq!(s.page_count(), 2);
    let none = specular_core::CancelToken::new();
    let text = |s: &dyn Session| {
        let t = s.page_text(&none).unwrap().unwrap();
        t.chars.iter().collect::<String>()
    };
    let (one, two) = (text(&*s), text(&*s.open_page(1).unwrap()));
    assert!(
        one.contains("Notes from the pier") && one.contains("Second stop"),
        "{one}"
    );
    assert!(
        one.contains("Harbour iv") && two.contains("Harbour v"),
        "{one}\n{two}"
    );
    assert!(one.contains("a1") && one.contains("b2"), "{one}");
    assert!(!one.contains("not to be seen"));
    assert!(two.contains("The end."), "{two}");
    let d = s
        .decode(&specular_decode::DecodeRequest::full(4), &none)
        .unwrap();
    let (w, h, p) = (d.width as usize, d.height as usize, &d.planes[0]);
    let at = |x: f64, y: f64| {
        let (x, y) = (
            (x / 300.0 * w as f64) as usize,
            (y / 400.0 * h as f64) as usize,
        );
        let i = y * p.stride + x * (p.stride / w);
        [p.data[i], p.data[i + 1], p.data[i + 2]]
    };
    let (red, green, blue) = ([255, 0, 0], [0, 255, 0], [0, 0, 255]);
    assert_eq!(at(50.0, 40.0), red);
    assert_eq!(at(20.5, 40.0), blue);
    // 绕左上角顺时针转了九十度。
    assert_eq!(at(135.0, 50.0), green);
    assert_eq!(at(155.0, 25.0), [255; 3]);
    let [from, to] = [at(165.0, 40.0), at(215.0, 40.0)];
    assert!(from[0] > 200 && to[2] > 200, "{from:?} {to:?}");
    // 图片放大两倍，往右下挪了十磅。
    assert_eq!(at(235.0, 40.0), [255; 3]);
    assert_eq!([at(250.0, 40.0), at(265.0, 40.0)], [red, blue]);
    // 组放大了两倍。
    assert_eq!(at(170.0, 100.0), blue);
    assert_eq!(at(145.0, 75.0), [255; 3]);
    assert_eq!(at(270.0, 112.0), green);
    assert!(
        crate::missing(&*s, false).is_empty(),
        "{:?}",
        crate::missing(&*s, false)
    );
}

/// 旧版本：分段是控制字符，框按先后相连，路径是一串点。
#[test]
fn old_scribus() {
    let old = r##"<SCRIBUSUTF8NEW Version="1.3.3"><DOCUMENT>
<COLOR NAME="Ink" CMYK="#ff000000"/>
<PAGE NUM="0" MNAM="N" PAGEXPOS="0" PAGEYPOS="0" PAGEWITH="200" PAGEHEIGHT="100"/>
<PAGEOBJECT PTYPE="4" XPOS="10" YPOS="10" WIDTH="80" HEIGHT="40" OwnPage="0" NEXTITEM="1">
<ITEXT CH="one&#x5;two&#28;three" FCOLOR="Ink" CSTYLE="8" CSIZE="9"/></PAGEOBJECT>
<PAGEOBJECT PTYPE="4" XPOS="110" YPOS="10" WIDTH="80" HEIGHT="40" OwnPage="0" NEXTITEM="-1"/>
<PAGEOBJECT PTYPE="6" XPOS="0" YPOS="0" WIDTH="9" HEIGHT="9" OwnPage="0" PCOLOR="Ink" NUMPO="8"
 POCOOR="0 0 0 0 9 0 9 0 9 0 9 0 9 9 9 9 9 9 9 9 0 0 0 0"/>
</DOCUMENT></SCRIBUSUTF8NEW>"##;
    let (made, told) = scribus::idml(&parse(&scribus::held(old)).unwrap(), &beside_none);
    assert!(told.is_empty(), "{told:?}");
    let mut desk = desk(&beside_none);
    let doc = read(&made, &|_| None, &mut desk);
    let sheets = sheets(&doc, &mut desk);
    let html = &sheets[0].html;
    assert_eq!(sheets.len(), 1);
    assert_eq!(
        html.matches("<p").count() - html.matches("<path").count(),
        2,
        "{html}"
    );
    assert!(
        html.contains("two<br>three") || html.contains("two\u{2028}three"),
        "{html}"
    );
    assert!(
        html.contains("underline") && html.contains("data-frames=\"u0 u1\"")
            || html.contains("data-frames=\"0 1\""),
        "{html}"
    );
    assert!(scribus::open(&Arc::new(Source::from_vec("a.sla", b"PK".to_vec()))).is_none());
    let early = b"<SCRIBUS><DOCUMENT/></SCRIBUS>".to_vec();
    assert!(
        scribus::open(&Arc::new(Source::from_vec("a.sla", early)))
            .unwrap()
            .is_err()
    );
}
