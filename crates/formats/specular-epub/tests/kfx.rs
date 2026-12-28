//! Kindle KFX books: small ones written here, and whole ones from the folder that
//! `SPECULAR_KFX` names (none are in the repository). `SPECULAR_KFX/NAME.kfx.txt` beside a
//! book has what another reader made of it, a line each: `text`, `toc`, `link` or `picture`,
//! a tab, and the words with `\n` for a new line.

#[allow(unused_imports)]
mod common;
#[path = "common/kfx.rs"]
mod writer;

use std::sync::Arc;

use common::Stub;
use specular_epub::{Book, Direction, DrmScheme, Error, Layout, Options, PageSetup, Side};
use writer::{FIRST, Kfx, V, V::*, s};

fn book(k: Kfx) -> Book {
    open(&k.finish(0, FIRST - 10)).unwrap()
}

fn open(d: &[u8]) -> Result<Book, Error> {
    Book::open_kfx(d, &Options::default())
}

/// The part of the page `n` that is in `<body>`.
fn body(b: &Book, n: usize) -> String {
    let x = file(b, b.spine()[n]);
    let from = x.find("<body").unwrap();
    let from = from + x[from..].find('>').unwrap() + 1;
    x[from..x.find("</body>").unwrap()].to_owned()
}

fn file(b: &Book, path: &str) -> String {
    String::from_utf8(b.read(path).unwrap().into_vec()).unwrap()
}

/// The declarations of the class the element with the words `before` in front of it has.
fn looks(b: &Book, page: &str, before: &str) -> String {
    let rest = page.split_once(before).unwrap().1;
    let class = rest.split_once("class=\"").unwrap().1;
    let class = class.split_once('"').unwrap().0;
    let css = file(b, "OEBPS/style.css");
    let rule = css.split_once(&format!(".{class}{{")).unwrap().1;
    rule.split_once('}').unwrap().0.to_owned()
}

fn len(n: i64, unit: u32) -> V {
    Struct(vec![(307, Milli(n)), (306, Sym(unit))])
}

fn text(t: &str, more: Vec<(u32, V)>) -> V {
    let mut v = vec![(159, Sym(269)), (145, s(t))];
    v.extend(more);
    Struct(v)
}

fn of(kind: u32, all: Vec<V>, more: Vec<(u32, V)>) -> V {
    let mut v = vec![(159, Sym(kind)), (146, List(all))];
    v.extend(more);
    Struct(v)
}

fn event(from: i64, len: i64, more: Vec<(u32, V)>) -> V {
    let mut v = vec![(143, Int(from)), (144, Int(len))];
    v.extend(more);
    Struct(v)
}

fn png(w: u32, h: u32) -> Vec<u8> {
    let px = vec![90u8; (w * h * 3) as usize];
    specular_png::encode(w, h, specular_png::ColorType::Rgb, &px).unwrap()
}

/// A book of one section with `all` in it, and what `more` adds.
fn one(all: Vec<V>, more: impl FnOnce(&mut Kfx)) -> Book {
    let mut k = Kfx::new(FIRST);
    k.section("c1", "l1", vec![]);
    k.story("l1", all);
    k.order(&["c1"], vec![]);
    more(&mut k);
    book(k)
}

#[test]
fn text_and_spans() {
    let events = List(vec![
        event(4, 9, vec![(157, Own("i"))]),
        event(8, 12, vec![(179, Own("out"))]),
        event(8, 5, vec![(157, Own("b"))]),
        // Nothing, and past the end.
        event(5, 0, vec![(157, Own("b"))]),
        event(21, 900, vec![(157, Own("b"))]),
    ]);
    let all = vec![
        text(
            "The bold & slanted man\nleft.",
            vec![(155, Int(7)), (142, events)],
        ),
        text("Up", vec![(790, Int(2))]),
        text("  two  spaces", vec![]),
        // Text in another fragment, and pictures between text.
        Struct(vec![
            (159, Sym(269)),
            (145, Struct(vec![(4, Own("t1")), (403, Int(1))])),
        ]),
        of(
            269,
            vec![
                s("a"),
                Struct(vec![
                    (159, Sym(271)),
                    (175, Own("e1")),
                    (584, s("a \"pen\"")),
                ]),
                s("bc"),
            ],
            vec![(142, List(vec![event(2, 1, vec![(157, Own("b"))])]))],
        ),
    ];
    let b = one(all, |k| {
        k.part(157, "i", Struct(vec![(173, Own("i")), (12, Sym(382))]));
        k.part(157, "b", Struct(vec![(173, Own("b")), (13, Sym(361))]));
        k.part(
            266,
            "out",
            Struct(vec![(180, Own("out")), (186, s("http://a.b/?c&d"))]),
        );
        k.part(
            145,
            "t1",
            Struct(vec![(4, Own("t1")), (146, List(vec![s("no"), s("yes")]))]),
        );
        k.part(
            164,
            "e1",
            Struct(vec![
                (175, Own("e1")),
                (161, Sym(284)),
                (165, s("resource/r1")),
            ]),
        );
        let name = k.own("resource/r1");
        k.raw(417, name, 0, &png(3, 2));
    });
    let x = body(&b, 0);
    let css = file(&b, "OEBPS/style.css");
    let class = |rule: &str| {
        let at = css.find(&format!("{{{rule}}}")).expect(rule);
        css[..at].rsplit_once('.').unwrap().1.to_owned()
    };
    let (i, bold) = (class("font-style:italic;"), class("font-weight:bold;"));
    let link = "<a href=\"http://a.b/?c&amp;d\">";
    let first = format!(
        "<p>The <span class=\"{i}\">bold{link}<span class=\"{bold}\"> &amp; sl</span></a></span>\
         {link}anted m</a>a<span class=\"{bold}\">n<br/>left.</span></p>"
    );
    assert!(x.contains(&first), "{x}");
    assert!(x.contains("<h2>Up</h2>"), "{x}");
    assert!(looks(&b, &x, "Up</h2><p").contains("pre-wrap"), "{x}");
    assert!(x.contains("<p>yes</p>"), "{x}");
    let pen = "<p>a<img src=\"img/0.png\" alt=\"a &quot;pen&quot;\"/>";
    assert!(
        x.contains(&format!("{pen}<span class=\"{bold}\">b</span>c</p>")),
        "{x}"
    );
    assert_eq!(b.unshown(), Default::default());
    let p = b
        .paginate(&PageSetup::default(), Arc::new(Stub), &|| false)
        .unwrap();
    assert_eq!((p.len(), p.lost_images()), (1, 0));
}

#[test]
fn looks_and_units() {
    let look = Struct(vec![
        (173, Own("st")),
        (158, Own("up")),
        (16, len(1500, 505)),
        (42, len(1000, 310)),
        (47, len(2500, 310)),
        (48, len(-7813, 314)),
        (49, len(450, 318)),
        (50, len(10000, 318)),
        (34, Sym(321)),
        (19, Int(0xFF10_20FF)),
        (70, Int(0x80FF_FFFF)),
        (11, s("Fancy Face, serif")),
        (23, Sym(328)),
        (27, Sym(328)),
        (583, Sym(369)),
        (89, Sym(328)),
        (94, len(450, 318)),
        (84, Int(0xFF00_0000)),
    ]);
    let all = vec![
        text("x", vec![(157, Own("st"))]),
        text(
            "y",
            vec![
                (580, Sym(320)),
                (56, len(75000, 314)),
                (88, Sym(330)),
                (10, s("fr")),
            ],
        ),
        text("Once upon", vec![(125, Int(3)), (126, Int(1))]),
    ];
    let b = one(all, |k| {
        k.part(157, "st", look);
        k.part(157, "up", Struct(vec![(127, Sym(383)), (34, Sym(320))]));
        let font = vec![(11, s("Fancy Face")), (12, Sym(382)), (165, s("font/f"))];
        k.part(262, "f", Struct(font));
        let name = k.own("font/f");
        k.raw(418, name, 0, b"\0\x01\0\0 not much of a font");
    });
    let x = body(&b, 0);
    let first = looks(&b, &x, "<p");
    for want in [
        "font-size:1.5rem;",
        "line-height:normal;",
        "margin-top:3em;",
        "margin-left:-7.813%;",
        "margin-bottom:1px;",
        "margin-right:10pt;",
        "text-align:justify;",
        "color:#1020ff;",
        "background-color:rgba(255,255,255,0.502);",
        "font-family:'Fancy Face',serif;",
        "text-decoration:underline line-through;",
        "font-variant:small-caps;",
        "border-top:1px solid #000000;",
        "hyphens:auto;",
    ] {
        assert!(first.contains(want), "{want} in {first}");
    }
    assert!(!first.contains("center"), "{first}");
    let second = looks(&b, &x, "x</p><p");
    assert!(second.contains("width:75%;"), "{second}");
    assert!(
        second.contains("margin-left:auto;margin-right:auto;"),
        "{second}"
    );
    assert!(second.contains("border:dashed;"), "{second}");
    assert!(x.contains(" xml:lang=\"fr\">y"), "{x}");
    let big = looks(&b, &x, "y</p><p>");
    assert!(big.starts_with("float:left;font-size:4.4"), "{big}");
    assert!(x.contains("\">O</span>nce upon</p>"), "{x}");
    let css = file(&b, "OEBPS/style.css");
    let face = "@font-face{font-family:'Fancy Face';font-style:italic;src:url(font/0.ttf)}";
    assert!(css.contains(face), "{css}");
    assert_eq!(b.font_paths(), ["OEBPS/font/0.ttf"]);
}

#[test]
fn lists_tables_and_the_rest() {
    let item = |t: &str| Struct(vec![(159, Sym(277)), (145, s(t))]);
    let cell = |t: &str, more| of(270, vec![text(t, vec![])], more);
    let row = |all| of(279, all, vec![]);
    let nested = of(276, vec![item("deep")], vec![(100, Sym(340))]);
    let all = vec![
        of(
            276,
            vec![
                item("one"),
                of(277, vec![text("two", vec![]), nested], vec![]),
            ],
            vec![(100, Sym(344)), (104, Int(3))],
        ),
        of(
            278,
            vec![
                of(
                    151,
                    vec![row(vec![cell("wide", vec![(148, Int(2))])])],
                    vec![],
                ),
                of(
                    454,
                    vec![row(vec![text("l", vec![]), cell("r", vec![])])],
                    vec![],
                ),
            ],
            vec![(
                152,
                List(vec![Struct(vec![(56, len(30000, 314))]), Struct(vec![])]),
            )],
        ),
        Struct(vec![(159, Sym(596))]),
        of(281, vec![text("a note", vec![])], vec![]),
        Struct(vec![(159, Sym(274)), (175, Own("film"))]),
        // A drawing: two shapes, one of a kind that isn't known.
        Struct(vec![
            (159, Sym(272)),
            (66, Int(100)),
            (67, Int(50)),
            (56, len(2000, 308)),
            (
                250,
                List(vec![
                    Struct(vec![
                        (159, Sym(273)),
                        (249, Struct(vec![(4, Own("p1")), (403, Int(0))])),
                        (98, List([1, 2, 3, 4, 5, 6].map(Int).to_vec())),
                    ]),
                    Struct(vec![(159, Sym(835))]),
                ]),
            ),
        ]),
        // Shown again from a fragment, and one that isn't there.
        Own("part"),
        Own("gone"),
    ];
    let b = one(all, |k| {
        k.part(608, "part", text("shared", vec![]));
        let path = [0, 1, 2, 2, 3, 4, 5, 6, 4].map(Int).to_vec();
        k.part(692, "p1", Struct(vec![(693, List(vec![List(path)]))]));
    });
    let x = body(&b, 0);
    assert!(
        x.contains(" start=\"3\"><li>one</li><li><p>two</p><ul"),
        "{x}"
    );
    assert!(looks(&b, &x, "<ol").contains("list-style-type:lower-roman"));
    assert!(
        x.contains("<td colspan=\"2\"><p>wide</p></td></tr></thead>"),
        "{x}"
    );
    assert!(
        x.contains("<tbody><tr><td>l</td><td><p>r</p></td></tr></tbody>"),
        "{x}"
    );
    assert!(x.contains("<colgroup><col class="), "{x}");
    assert!(
        x.contains("<hr/><aside><p>a note</p></aside><audio></audio>"),
        "{x}"
    );
    let path = "<path d=\"M1 2Q3 4 5 6Z\" transform=\"matrix(1 3 2 4 5 6)\"/></svg>";
    assert!(x.contains(path), "{x}");
    assert!(x.contains("<p>shared</p>"), "{x}");
    let lost = b.unshown();
    assert_eq!((lost.truncated, lost.parts), (false, 2));
    let p = b
        .paginate(&PageSetup::default(), Arc::new(Stub), &|| false)
        .unwrap();
    assert_eq!(p.media(), 1);
}

#[test]
fn links_and_contents() {
    let mut k = Kfx::new(FIRST);
    k.section("c1", "l1", vec![(155, Int(1))]);
    k.section("c2", "l2", vec![(155, Int(2))]);
    let link = |a| List(vec![event(0, 2, vec![(179, Own(a))])]);
    k.story(
        "l1",
        vec![
            text("to a word", vec![(155, Int(10)), (142, link("a1"))]),
            text("to the end", vec![(155, Int(11)), (142, link("a2"))]),
            text("to nowhere", vec![(155, Int(12)), (142, link("a3"))]),
            Struct(vec![
                (159, Sym(271)),
                (175, Own("none")),
                (155, Int(13)),
                (179, Own("a1")),
            ]),
        ],
    );
    k.story(
        "l2",
        vec![
            text("Second", vec![(155, Int(20))]),
            text("Every good word", vec![(155, Int(21))]),
        ],
    );
    let at = |id, n| Struct(vec![(155, Int(id)), (143, Int(n))]);
    for (name, id, n) in [("a1", 21, 6), ("a2", 21, 500), ("a3", 99, 0)] {
        k.part(266, name, Struct(vec![(180, Own(name)), (183, at(id, n))]));
    }
    let unit = |label: &str, id, n, more: Vec<(u32, V)>| {
        let mut v = vec![(241, Struct(vec![(244, s(label))])), (246, at(id, n))];
        v.extend(more);
        Struct(v)
    };
    let toc = List(vec![
        unit(
            "Start",
            1,
            0,
            vec![(247, List(vec![unit("Image", 13, 0, vec![])]))],
        ),
        unit("Second", 2, 0, vec![]),
        unit("Lost", 98, 0, vec![]),
    ]);
    let nav = |kind, entries| Struct(vec![(235, Sym(kind)), (247, entries)]);
    let head = List(vec![unit("heading-nav-unit", 20, 0, vec![(238, Sym(801))])]);
    k.part(391, "n1", nav(212, toc));
    let all = List(vec![
        Own("n1"),
        nav(237, List(vec![unit("ix", 10, 3, vec![])])),
        nav(798, head),
    ]);
    k.part(
        389,
        "",
        List(vec![Struct(vec![(178, Sym(351)), (392, all)])]),
    );
    let said = |key: &str, v| Struct(vec![(492, s(key)), (307, v)]);
    let said = List(vec![
        said("title", s("A <Book>")),
        said("author", s("Ann")),
        said("author", s("Bob")),
        said("language", s("en-GB")),
        said("publisher", s("House")),
        said("issue_date", s("2020-01-02")),
        said("ASIN", s("B000")),
        said("description", s("<p>About &amp; so on</p>")),
    ]);
    let said = Struct(vec![(495, s("kindle_title_metadata")), (258, said)]);
    k.part(490, "", Struct(vec![(491, List(vec![said]))]));
    // The order is not that of the file.
    k.order(&["c2", "c1"], vec![(192, Sym(375))]);
    let b = book(k);

    let (second, first) = (body(&b, 0), body(&b, 1));
    assert!(second.contains("<h3>Second</h3>"), "{second}");
    let word = "<p>Every <span id=\"e21-6\"></span>good word<span id=\"e21-500\"></span></p>";
    assert!(second.contains(word), "{second}");
    assert!(
        first.contains("<a href=\"p0.xhtml#e21-6\">to</a>"),
        "{first}"
    );
    assert!(
        first.contains("<a href=\"p0.xhtml#e21-500\">to</a>"),
        "{first}"
    );
    assert!(first.contains("<p>to nowhere</p>"), "{first}");
    assert!(
        first.contains("</a> <span id=\"e10-3\"></span>a word"),
        "{first}"
    );
    assert!(first.contains("<a href=\"p0.xhtml#e21-6\"><img"), "{first}");
    let toc: Vec<_> = b
        .toc()
        .iter()
        .map(|t| (t.title.as_str(), t.depth, t.spine, t.fragment.as_deref()))
        .collect();
    assert_eq!(
        toc,
        [
            ("Start", 0, Some(1), Some("e1")),
            ("Image", 1, Some(1), Some("e13")),
            ("Second", 0, Some(0), Some("e2")),
            ("Lost", 0, None, None),
        ]
    );
    let nav = file(&b, "OEBPS/nav.xhtml");
    let page = "<nav epub:type=\"page-list\"><ol>\n<li><a href=\"p1.xhtml#e10-3\">ix</a></li>";
    assert!(nav.contains(page), "{nav}");
    let m = b.metadata();
    assert_eq!(m.title.as_deref(), Some("A <Book>"));
    let names: Vec<_> = m.creators.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["Ann", "Bob"]);
    assert_eq!(m.languages, ["en-GB"]);
    assert_eq!(m.publisher.as_deref(), Some("House"));
    assert_eq!(m.date.as_deref(), Some("2020-01-02"));
    assert_eq!(m.identifier.as_deref(), Some("B000"));
    assert_eq!(m.description.as_deref(), Some("About & so on"));
    assert_eq!(
        (m.direction, m.layout),
        (Direction::Rtl, Layout::Reflowable)
    );
    // The picture that isn't there is counted when the page is made.
    let p = b
        .paginate(&PageSetup::default(), Arc::new(Stub), &|| false)
        .unwrap();
    assert_eq!(p.lost_images(), 1);
    assert_eq!(p.toc_page(2), Some(0));
}

#[test]
fn ruby_and_vertical_text() {
    let ids = List(vec![
        Struct(vec![(758, Int(1)), (143, Int(0)), (144, Int(1))]),
        Struct(vec![(758, Int(2)), (143, Int(1)), (144, Int(1))]),
    ]);
    let events = List(vec![
        event(0, 2, vec![(757, Own("r")), (759, ids)]),
        event(3, 1, vec![(757, Own("r")), (758, Int(1))]),
        event(4, 1, vec![(757, Own("r")), (758, Int(7))]),
    ]);
    let mut k = Kfx::new(FIRST);
    k.section("c1", "l1", vec![]);
    k.story("l1", vec![text("東京の東西", vec![(142, events)])]);
    k.order(&["c1"], vec![(560, Sym(559))]);
    let ruby = |id, t| Struct(vec![(758, Int(id)), (145, s(t))]);
    let all = List(vec![ruby(1, "とう"), ruby(2, "きょう")]);
    k.part(756, "r", Struct(vec![(757, Own("r")), (146, all)]));
    let b = book(k);
    let x = body(&b, 0);
    let first = "<p><ruby>東<rt>とう</rt></ruby><ruby>京<rt>きょう</rt></ruby>の<ruby>東<rt>";
    assert!(x.contains(first) && x.ends_with("西</p></div>"), "{x}");
    assert_eq!(b.unshown().parts, 1);
    assert!(file(&b, "OEBPS/style.css").contains("html{writing-mode:vertical-rl}"));
    assert_eq!(b.metadata().direction, Direction::Rtl);
}

/// Comics: a cover, then two pages side by side.
#[test]
fn fixed_pages() {
    let picture = |name| Struct(vec![(159, Sym(271)), (175, Own(name))]);
    let size = |w, h| vec![(159, Sym(270)), (156, Sym(326)), (66, Int(w)), (67, Int(h))];
    let page = |name| {
        let mut p = size(600, 800);
        let zoom = of(439, vec![picture("e2")], vec![]);
        p.push((146, List(vec![of(270, vec![picture(name), zoom], vec![])])));
        Struct(p)
    };
    for rtl in [false, true] {
        let mut k = Kfx::new(FIRST);
        k.section("c1", "l1", size(300, 400));
        k.story("l1", vec![picture("e1")]);
        k.section("c2", "l2", vec![(159, Sym(270)), (156, Sym(437))]);
        k.story("l2", vec![Own("s1"), page("e3")]);
        k.part(608, "s1", page("e2"));
        k.order(&["c1", "c2"], vec![(192, Sym(if rtl { 375 } else { 376 }))]);
        let said = Struct(vec![(492, s("cover_image")), (307, s("e1"))]);
        let said = Struct(vec![(258, List(vec![said]))]);
        k.part(490, "", Struct(vec![(491, List(vec![said]))]));
        for (name, file, w) in [
            ("e1", "r1", 30),
            ("e2", "r2", 60),
            ("e3", "r3", 60),
            ("hd", "r4", 90),
        ] {
            let mut v = vec![(165, s(file)), (422, Int(w)), (423, Int(80))];
            if name == "e3" {
                v.push((635, List(vec![Own("hd")])));
            }
            k.part(164, name, Struct(v));
            let id = k.own(file);
            k.raw(417, id, 0, &png(w as u32, 80));
        }
        let b = book(k);
        assert_eq!(b.metadata().layout, Layout::PrePaginated);
        let sides = [b.side(0), b.side(1), b.side(2)];
        let (one, two) = match rtl {
            true => (Side::Right, Side::Left),
            false => (Side::Left, Side::Right),
        };
        assert_eq!(sides, [None, Some(one), Some(two)]);
        assert_eq!(b.cover_path().as_deref(), Some("OEBPS/img/0.png"));
        assert!(file(&b, b.spine()[1]).contains("content=\"width=600, height=800\""));
        let p = b
            .paginate(&PageSetup::default(), Arc::new(Stub), &|| false)
            .unwrap();
        assert_eq!((p.len(), p.lost_images()), (3, 0));
        // The larger of two pictures of the same.
        let x = body(&b, 2);
        let src = x.split_once("src=\"").unwrap().1.split_once('"').unwrap().0;
        let d = b.read(&format!("OEBPS/{src}")).unwrap();
        assert_eq!(d[16..20], 90u32.to_be_bytes());
    }
}

/// A picture of a page among pages of text, and one in JPEG XR.
#[test]
fn full_page_and_jpeg_xr_pictures() {
    let mut k = Kfx::new(FIRST);
    let size = vec![
        (159, Sym(270)),
        (156, Sym(326)),
        (66, Int(300)),
        (67, Int(400)),
    ];
    let picture = |name| Struct(vec![(159, Sym(271)), (175, Own(name))]);
    k.section("c1", "l1", vec![]);
    k.story("l1", vec![text("words", vec![]), picture("e1")]);
    k.section("c2", "l2", size);
    k.story("l2", vec![picture("e1")]);
    k.order(&["c1", "c2"], vec![]);
    k.part(164, "e1", Struct(vec![(161, Sym(548)), (165, s("r1"))]));
    let name = k.own("r1");
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let jxr = std::fs::read(dir.join("../specular-jxr/tests/vectors/bgr24-q.jxr")).unwrap();
    k.raw(417, name, 0, &jxr);
    let b = book(k);
    assert_eq!(b.metadata().layout, Layout::Reflowable);
    assert_eq!((b.is_fixed(0), b.is_fixed(1)), (false, true));
    let d = b.read("OEBPS/img/0.png").unwrap();
    let read = specular_png::decode(&d, &Default::default()).unwrap();
    let was = specular_jxr::decode(&jxr, &Default::default()).unwrap();
    assert_eq!((read.width, read.height), (was.width, was.height));
    let specular_jxr::Pixels::U8(px) = &was.pixels else {
        panic!()
    };
    let rgb: Vec<u8> = read
        .to_rgba8()
        .chunks(4)
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect();
    assert!(rgb == *px);
    let p = b
        .paginate(&PageSetup::default(), Arc::new(Stub), &|| false)
        .unwrap();
    assert_eq!((p.len(), p.lost_images()), (2, 0));
}

#[test]
fn symbols_are_counted_two_ways() {
    // The shared table with Ion's nine symbols in its count, as some programs write it.
    let mut k = Kfx::new(852);
    k.section("c1", "l1", vec![]);
    k.story("l1", vec![text("found", vec![])]);
    k.order(&["c1"], vec![]);
    let b = open(&k.finish(0, 851)).unwrap();
    assert!(body(&b, 0).contains("found"));
}

#[test]
fn locked_books_are_refused() {
    let book = |lock: i64| {
        let mut k = Kfx::new(FIRST);
        k.section("c1", "l1", vec![]);
        k.story("l1", vec![text("x", vec![])]);
        k.order(&["c1"], vec![]);
        k.raw(417, 861, lock, b"x");
        k
    };
    let locked = Error::Drm(DrmScheme::Kindle);
    assert_eq!(open(b"\xeaDRMION\xee and more").unwrap_err(), locked);
    assert!(open(&book(0).finish(0, 851)).is_ok());
    assert_eq!(open(&book(0).finish(1, 851)).unwrap_err(), locked);
    assert_eq!(open(&book(1).finish(0, 851)).unwrap_err(), locked);
    let mut k = book(0);
    k.raw(259, 862, 0, b"\xeaDRMION\xee and more");
    assert_eq!(open(&k.finish(0, 851)).unwrap_err(), locked);
    assert_eq!(open(b"CONT\x03\0 newer").unwrap_err(), Error::NotEpub);
    assert!(matches!(open(b"CONT\x02\0 rest"), Err(Error::Damaged(_))));
}

/// What goes on for ever, or grows without end.
#[test]
fn books_that_never_end() {
    let mut k = Kfx::new(FIRST);
    k.section("c1", "l1", vec![]);
    let again = || Struct(vec![(159, Sym(270)), (176, Own("l1"))]);
    k.story("l1", vec![text("x", vec![]), again(), again()]);
    k.order(&["c1", "c1"], vec![]);
    let d = k.finish(0, 851);
    // As deep as it goes, with little room on the stack.
    let small = specular_thread::builder("test-kfx-deep").stack_size(512 << 10);
    let e = small
        .spawn(move || open(&d).unwrap_err())
        .unwrap()
        .join()
        .unwrap();
    assert!(matches!(e, Error::TooLarge(_)), "{e}");

    // One fragment named ten thousand times.
    let mut k = Kfx::new(FIRST);
    k.section("c1", "l1", vec![]);
    k.story("l1", vec![text(&"x".repeat(100_000), vec![])]);
    let last = k.index[24..].to_vec();
    (0..10_000).for_each(|_| k.index.extend(&last));
    assert!(matches!(open(&k.finish(0, 851)), Err(Error::Damaged(_))));

    // Thousands of spans that cross each other.
    let all = (0..20_000).map(|i| event(i, 30_000, vec![(157, Own("b"))]));
    let long = "word ".repeat(10_000);
    let b = one(vec![text(&long, vec![(142, List(all.collect()))])], |k| {
        k.part(157, "b", Struct(vec![(13, Sym(361))]));
    });
    assert!(body(&b, 0).len() < 20 << 20);
}

/// A few bytes that name something large, many times over.
#[test]
fn large_things_named_many_times() {
    let long = "w".repeat(1 << 20);
    let many = 20_000;

    // An address and a ruby text of many spans, which lie past the end of the text.
    let link = (0..many).map(|i| event(9 + i, 1, vec![(179, Own("a1"))]));
    let ruby = (0..many).map(|i| event(9 + i, 1, vec![(757, Own("r")), (758, Int(1))]));
    let all = List(link.chain(ruby).collect());
    let b = one(vec![text("words", vec![(142, all)])], |k| {
        k.part(266, "a1", Struct(vec![(186, s(&long))]));
        let one = Struct(vec![(758, Int(1)), (145, s(&long))]);
        k.part(756, "r", Struct(vec![(146, List(vec![one]))]));
    });
    assert_eq!(body(&b, 0), "<div><p>words</p></div>");

    // One list of contents, in the book's again and again.
    let mut k = Kfx::new(FIRST);
    k.section("c1", "l1", vec![(155, Int(1))]);
    k.story("l1", vec![text("words", vec![])]);
    let at = Struct(vec![(155, Int(1))]);
    let entry = Struct(vec![(241, Struct(vec![(244, s(&long))])), (246, at)]);
    let nav = vec![(235, Sym(212)), (247, List(vec![entry]))];
    k.part(391, "n1", Struct(nav));
    let all = (0..many).map(|_| Own("n1")).collect();
    k.part(389, "", Struct(vec![(392, List(all))]));
    let b = book(k);
    assert_eq!(b.toc().len(), 63);
    assert_eq!(b.unshown().parts, many as usize - 63);

    // A section that is there many times is one section.
    let mut k = Kfx::new(FIRST);
    (0..300).for_each(|_| k.section("c1", "l1", vec![]));
    k.story("l1", vec![text(&long, vec![])]);
    assert_eq!(book(k).spine().len(), 1);

    // An element of many fields, on many places of a page.
    let mut fields: Vec<_> = (0..200_000).map(|_| (900, Int(0))).collect();
    fields.extend([(159, Sym(269)), (145, s("x"))]);
    let mut k = Kfx::new(FIRST);
    k.section("c1", "l1", vec![]);
    k.story("l1", (0..many).map(|_| Own("e1")).collect());
    k.part(608, "e1", Struct(fields));
    let e = open(&k.finish(0, FIRST - 10)).unwrap_err();
    assert!(matches!(e, Error::TooLarge(_)), "{e}");
}

/// Looks that take up more than there is to say.
#[test]
fn a_style_sheet_has_an_end() {
    let far = |id| (id, len(i64::MAX, 308));
    let b = one(
        vec![text("x", vec![far(56), (57, len(-1500, 308))])],
        |_| {},
    );
    let css = looks(&b, &body(&b, 0), "<div>");
    assert_eq!(css, "width:1000000000em;height:-1.5em;");

    let font = vec!["f".repeat(90); 16].join(",");
    let all = (0..50_000).map(|n| text("x", vec![(157, Own("b")), (47, len(n, 308))]));
    let b = one(all.collect(), |k| {
        k.part(157, "b", Struct(vec![(11, s(&font))]));
    });
    let sheet = file(&b, "OEBPS/style.css").len();
    assert!((60 << 20..=64 << 20).contains(&sheet), "{sheet}");
    let with = body(&b, 0).matches("<p class=").count();
    assert_eq!(b.unshown().parts, 50_000 - with);
}

fn samples() -> Vec<(String, Vec<u8>)> {
    let Some(dir) = std::env::var_os("SPECULAR_KFX") else {
        return Vec::new();
    };
    let all = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path());
    let all = all.filter(|p| p.extension().is_some_and(|e| e == "kfx"));
    all.map(|p| (p.display().to_string(), std::fs::read(p).unwrap()))
        .collect()
}

/// The words of a page without its markup, `<br/>` as a new line, and every element that has
/// `attribute` with what it says.
fn plain(x: &str, attribute: &str) -> (String, Vec<String>) {
    let (mut words, mut said) = (String::new(), Vec::new());
    let mut rest = x;
    while let Some((before, more)) = rest.split_once('<') {
        words += &specular_epub::unescape(before);
        let (tag, after) = more.split_once('>').unwrap();
        if tag == "br/" {
            words.push('\n');
        }
        if let Some((_, v)) = tag.split_once(&format!(" {attribute}=\"")) {
            let v = v.split_once('"').unwrap().0;
            said.push(specular_epub::unescape(v).to_string());
        }
        rest = after;
    }
    (words + rest, said)
}

#[test]
fn whole_books_against_another_reader() {
    for (name, d) in samples() {
        let b = open(&d).unwrap();
        assert_eq!(b.unshown(), Default::default(), "{name}");
        let pages: Vec<String> = (0..b.spine().len()).map(|n| body(&b, n)).collect();
        let whole = pages.concat();
        let (words, links) = plain(&whole, "href");
        let known = std::fs::read_to_string(format!("{name}.txt")).unwrap();
        let known: Vec<(&str, String)> = known
            .lines()
            .map(|l| l.split_once('\t').unwrap())
            .map(|(k, v)| (k, v.replace("\\n", "\n")))
            .collect();
        let of = |kind: &str| -> Vec<&str> {
            let all = known.iter().filter(|k| k.0 == kind);
            all.map(|k| k.1.as_str()).collect()
        };
        // Every text, in order, and nothing else.
        assert_eq!(words, of("text").concat(), "{name}");
        // Pictures: as many, and all of them there.
        let shown = plain(&whole, "src").1;
        assert_eq!(shown.len(), of("picture").len(), "{name}");
        for (src, was) in shown.iter().zip(of("picture")) {
            let is = match b.read(&format!("OEBPS/{src}")) {
                Some(d) => format!("{} {:08x}", d.len(), crc32fast::hash(&d)),
                None => "missing".into(),
            };
            assert_eq!(is, was, "{name}");
        }
        let missing = of("picture").iter().filter(|p| **p == "missing").count();
        // Links lead to the text the other reader found there.
        let after = |href: &str| -> String {
            let (page, id) = href.split_once('#').unwrap();
            let n: usize = page[1..].split_once('.').unwrap().0.parse().unwrap();
            let id = format!(" id=\"{id}\"");
            assert_eq!(whole.matches(&id).count(), 1, "{name}: {href}");
            let at = pages[n].find(&id).unwrap_or_else(|| panic!("{href}"));
            let at = at + pages[n][at..].find('>').unwrap() + 1;
            plain(&pages[n][at..], "id").0.chars().take(24).collect()
        };
        let mine = links.iter().map(|l| match l.starts_with("http") {
            true => l.clone(),
            false => after(l),
        });
        let mine: Vec<String> = mine.collect();
        let theirs = of("link");
        assert_eq!(mine.len(), theirs.len(), "{name}");
        for (a, b) in mine.iter().zip(theirs) {
            assert_eq!(a, b, "{name}");
        }
        let toc: Vec<String> = b
            .toc()
            .iter()
            .map(|t| {
                let href = format!(
                    "p{}.xhtml#{}",
                    t.spine.unwrap(),
                    t.fragment.as_deref().unwrap()
                );
                format!("{} {} > {}", t.depth, t.title, after(&href))
            })
            .collect();
        assert_eq!(toc, of("toc"), "{name}");
        let p = b
            .paginate(&PageSetup::default(), Arc::new(Stub), &|| false)
            .unwrap();
        assert_eq!(p.lost_images(), missing, "{name}");
        let known_pages = (0..b.toc().len())
            .filter(|i| p.toc_page(*i).is_some())
            .count();
        assert_eq!(known_pages, b.toc().len(), "{name}");
        eprintln!(
            "{name}: {} pages, {} characters, {} pictures, {} links, {} contents",
            p.len(),
            words.chars().count(),
            shown.len(),
            links.len(),
            toc.len()
        );
        let m = b.metadata();
        eprintln!(
            "{:?} {:?} {:?} cover {:?}",
            m.title,
            m.creators,
            m.languages,
            b.cover_path()
        );
        assert!(b.cover().is_some(), "{name}");
    }
}

/// A small generator with a fixed start (SplitMix64).
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let z = (self.0 ^ self.0 >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let z = (z ^ z >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ z >> 31
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

fn small() -> Vec<u8> {
    let mut k = Kfx::new(FIRST);
    k.section("c1", "l1", vec![(155, Int(1))]);
    let events = List(vec![event(2, 5, vec![(157, Own("st")), (179, Own("a1"))])]);
    let cell = of(279, vec![text("cell", vec![])], vec![]);
    let all = vec![
        text("some words here", vec![(155, Int(2)), (142, events)]),
        of(278, vec![of(454, vec![cell], vec![])], vec![]),
        Struct(vec![(159, Sym(271)), (175, Own("e1"))]),
    ];
    k.story("l1", all);
    k.part(
        157,
        "st",
        Struct(vec![(16, len(1500, 505)), (19, Int(0xFF10_20FF))]),
    );
    let at = Struct(vec![(155, Int(2)), (143, Int(3))]);
    k.part(266, "a1", Struct(vec![(183, at)]));
    k.part(164, "e1", Struct(vec![(165, s("r1"))]));
    let id = k.own("r1");
    k.raw(417, id, 0, &png(4, 4));
    k.order(&["c1"], vec![]);
    k.finish(0, FIRST - 10)
}

/// Opens it, and lays it out: no panic, nothing that isn't well-formed.
fn try_it(d: &[u8], lay: bool) -> bool {
    let Ok(b) = open(d) else { return false };
    for p in b.spine() {
        let x = file(&b, p);
        let opened = x.matches('<').count();
        assert_eq!(opened, x.matches('>').count());
    }
    if lay {
        let _ = b.paginate(&PageSetup::default(), Arc::new(Stub), &|| false);
    }
    true
}

#[test]
fn cut_and_damaged_books() {
    let d = small();
    assert_eq!(open(&d).unwrap().unshown(), Default::default());
    for n in 0..d.len() {
        try_it(&d[..n], true);
        if let Ok(b) = open(&d[..n]) {
            assert!(b.unshown().truncated, "{n}");
        }
    }
    let mut dice = Dice(1);
    let mut opened = 0;
    for _ in 0..4000 {
        let mut e = d.clone();
        for _ in 0..1 + dice.below(4) {
            let at = dice.below(e.len());
            e[at] = dice.next() as u8;
        }
        opened += usize::from(try_it(&e, true));
    }
    assert!(opened > 1000, "{opened}");
    for (name, d) in samples() {
        for n in 0..60 {
            let cut = if n < 20 {
                10 + 40 * n
            } else {
                d.len() * (n - 19) / 41
            };
            if try_it(&d[..cut], n % 10 == 0) {
                assert!(open(&d[..cut]).unwrap().unshown().truncated, "{name} {cut}");
            }
        }
        let mut opened = 0;
        for i in 0..150 {
            let mut e = d.clone();
            for _ in 0..1 + dice.below(40) {
                // Half of them where the header, the symbols and the index are.
                let within = if dice.below(2) == 0 { 20_000 } else { e.len() };
                let at = dice.below(within.min(e.len()));
                e[at] = dice.next() as u8;
            }
            opened += usize::from(try_it(&e, i % 15 == 0));
        }
        eprintln!("{name}: {opened} of 150 damaged ones open");
    }
}
