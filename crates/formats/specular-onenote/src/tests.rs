use crate::build::{Room, Set, V, desktop, numbers, package, text, toc};
use crate::names::{kind, prop};
use crate::*;

const PAGE_SERIES: u32 = 0x0006_0008;
const MANIFEST: u32 = 0x0006_0037;
const STYLE: u32 = 0x0012_004D;
const TAG: u32 = 0x0012_0043;
const PICTURE: u32 = 0x0008_0039;
const PNG: &[u8] = b"\x89PNG\r\n\x1A\nnot really";
const FILETIME_2020: u64 = 132_223_104_000_000_000;

/// A paragraph with its runs: where each ends, its style and data.
fn paragraph(page: &mut Room, s: &str, runs: Vec<(usize, Set, Set)>, more: Set) -> usize {
    let ends: Vec<u32> = runs.iter().map(|r| r.0 as u32).collect();
    let (mut styles, mut data) = (Vec::new(), Vec::new());
    for (_, set, d) in runs {
        styles.push(page.add(STYLE, set));
        data.push(d);
    }
    let mut set: Set = vec![(prop::TEXT, text(s))];
    if !styles.is_empty() {
        // The last run ends with the text and has no place of its own.
        let inner = &ends[..ends.len() - 1];
        set.push((prop::RUN_ENDS, numbers(inner)));
        set.push((prop::RUN_STYLES, V::Objects(styles)));
        set.push((prop::RUN_DATA, V::Sets(data)));
    }
    set.extend(more);
    page.add(kind::TEXT, set)
}

fn element(page: &mut Room, content: usize, children: Vec<usize>, more: Set) -> usize {
    let mut set: Set = vec![
        (prop::CHILD_LEVEL, V::U32(1)),
        (prop::CONTENT, V::Objects(vec![content])),
        (prop::CHILDREN, V::Objects(children)),
    ];
    set.extend(more);
    page.add(kind::ELEMENT, set)
}

fn plain(page: &mut Room, s: &str) -> usize {
    let t = paragraph(page, s, vec![], vec![]);
    element(page, t, vec![], vec![])
}

fn indents() -> (u32, V) {
    (
        prop::INDENTS,
        numbers(&[4, 0, 0, 0.75f32.to_bits(), 0.75f32.to_bits()]),
    )
}

fn outline(page: &mut Room, x: f32, y: f32, elements: Vec<usize>, more: Set) -> usize {
    let mut set: Set = vec![
        (prop::X, V::Real(x)),
        (prop::Y, V::Real(y)),
        indents(),
        (prop::CHILDREN, V::Objects(elements)),
    ];
    set.extend(more);
    page.add(kind::OUTLINE, set)
}

/// Puts the pieces of a page together.
fn finish(mut page: Room, title: Option<usize>, items: Vec<usize>, about: Set) -> Room {
    let mut set: Set = vec![
        (prop::PAGE_WIDTH, V::Real(17.0)),
        (prop::PAGE_HEIGHT, V::Real(22.0)),
        (prop::CHILDREN, V::Objects(items)),
    ];
    set.push((prop::STRUCTURE, V::Objects(title.into_iter().collect())));
    let node = page.add(kind::PAGE, set);
    let manifest = page.add(MANIFEST, vec![(prop::CONTENT, V::Objects(vec![node]))]);
    let about = page.add(kind::PAGE_METADATA, about);
    page.roots = vec![(1, manifest), (2, about)];
    page
}

fn section(pages: usize) -> Room {
    let mut s = Room::default();
    let about: Vec<usize> = (0..pages)
        .map(|i| {
            let title = text(&format!("listed {i}"));
            s.add(kind::PAGE_METADATA, vec![(prop::CACHED_TITLE, title)])
        })
        .collect();
    let series = s.add(
        PAGE_SERIES,
        vec![
            (prop::CHILD_SPACES, V::Spaces((1..=pages).collect())),
            (prop::METADATA, V::Objects(about)),
        ],
    );
    let node = s.add(
        kind::SECTION,
        vec![
            (prop::CHILDREN, V::Objects(vec![series])),
            (prop::SECTION_NAME, text("Trials")),
        ],
    );
    s.roots = vec![(1, node)];
    s
}

fn ends(parts: &[&str]) -> Vec<usize> {
    let mut at = 0;
    parts
        .iter()
        .map(|p| {
            at += p.encode_utf16().count();
            at
        })
        .collect()
}

/// A page with one of everything.
fn everything() -> Room {
    let mut p = Room::default();
    let mut items = Vec::new();

    let t = plain(&mut p, "A  title");
    let head = outline(
        &mut p,
        0.0,
        0.0,
        vec![t],
        vec![(prop::IS_TITLE, V::Flag(true))],
    );
    let (d, c) = (plain(&mut p, "1 January 2020"), plain(&mut p, "10:00"));
    let date = outline(&mut p, 0.0, 0.0, vec![d, c], vec![]);
    let title = p.add(
        kind::TITLE,
        vec![(prop::CHILDREN, V::Objects(vec![head, date]))],
    );

    // Runs, a link to the web, one to a file, a heading, right to left.
    let base = p.add(
        STYLE,
        vec![
            (prop::STYLE_NAME, text("h2")),
            (prop::FONT, text("Calibri")),
            (prop::FONT_SIZE, V::U16(28)),
            (prop::COLOUR, V::U32(0xFF00_0000)),
        ],
    );
    let marker = "\u{FDDF}HYPERLINK \"https://a.example/?x=1&y\"";
    let file = "\u{FDDF}HYPERLINK \"file:///C:/a\"";
    let parts = [
        "bold",
        " x",
        "2",
        marker,
        "web",
        " and ",
        file,
        "disk",
        "\u{B}end 風",
    ];
    let at = ends(&parts);
    let link = || (prop::LINK, V::Flag(true));
    let hidden = || vec![link(), (prop::HIDDEN, V::Flag(true))];
    let runs = vec![
        (at[0], vec![(prop::BOLD, V::Flag(true))], vec![]),
        (at[1], vec![(prop::ITALIC, V::Flag(true))], vec![]),
        (at[2], vec![(prop::SUPERSCRIPT, V::Flag(true))], vec![]),
        (at[3], hidden(), vec![]),
        (at[4], vec![link()], vec![]),
        (at[5], vec![(prop::HIGHLIGHT, V::U32(0x0000_FFFF))], vec![]),
        (at[6], hidden(), vec![]),
        (at[7], vec![link()], vec![]),
        (at[8], vec![(prop::LANGUAGE, V::U32(0x0411))], vec![]),
    ];
    let more = vec![
        (prop::STYLE, V::Objects(vec![base])),
        (prop::TEXT_LANGUAGE, V::U32(0x0409)),
        (prop::ALIGNMENT, V::U8(1)),
        (prop::SPACE_BEFORE, V::Real(0.25)),
        (prop::LINE_SPACING, V::Real(0.5)),
    ];
    let runs = paragraph(&mut p, &parts.concat(), runs, more);
    let runs = element(&mut p, runs, vec![], vec![]);
    let rtl = paragraph(
        &mut p,
        "שלום",
        vec![],
        vec![(prop::TEXT_RTL, V::Flag(true))],
    );
    let rtl = element(
        &mut p,
        rtl,
        vec![],
        vec![(prop::ELEMENT_RTL, V::Flag(true))],
    );
    let latin = p.add(
        kind::TEXT,
        vec![(prop::TEXT_ASCII, V::Raw(b"caf\xE9 \x80".to_vec()))],
    );
    let latin = element(&mut p, latin, vec![], vec![]);

    // Numbers, letters below them, a bullet.
    let listed = |p: &mut Room, s: &str, format: &[u16], children, more: Set| {
        let mut set: Set = vec![(
            prop::NUMBER_FORMAT,
            V::Raw(format.iter().flat_map(|u| u.to_le_bytes()).collect()),
        )];
        set.extend(more);
        let n = p.add(kind::NUMBER, set);
        let t = paragraph(p, s, vec![], vec![]);
        element(p, t, children, vec![(prop::NUMBERS, V::Objects(vec![n]))])
    };
    let dot = [3, 0xFFFD, 0, u16::from(b'.')];
    let letter = [3, 0xFFFD, 4, u16::from(b')')];
    let a = listed(&mut p, "sub one", &letter, vec![], vec![]);
    let b = listed(&mut p, "sub two", &letter, vec![], vec![]);
    let one = listed(
        &mut p,
        "first",
        &dot,
        vec![a, b],
        vec![(prop::NUMBER_FONT, text("Arial"))],
    );
    let two = listed(&mut p, "second", &dot, vec![], vec![]);
    let nine = listed(
        &mut p,
        "ninth",
        &dot,
        vec![],
        vec![(prop::NUMBER_RESTART, V::U32(9))],
    );
    let bullet = listed(&mut p, "point", &[1, 0x2022], vec![], vec![]);

    // Tags: one shared, one of its own.
    let todo = p.add(
        TAG,
        vec![
            (prop::TAG_SHAPE, V::U16(3)),
            (prop::TAG_LABEL, text("To Do")),
            (prop::TAG_COLOUR, V::U32(0xFF00_0000)),
        ],
    );
    let tags = vec![
        vec![
            (prop::TAG_DEFINITION, V::Objects(vec![todo])),
            (prop::TAG_STATUS, V::U16(1)),
        ],
        vec![
            (prop::TAG_SHAPE, V::U16(13)),
            (prop::TAG_HIGHLIGHT, V::U32(0x0080_FFFF)),
        ],
    ];
    let tagged = paragraph(&mut p, "tagged", vec![], vec![(prop::TAGS, V::Sets(tags))]);
    let tagged = element(&mut p, tagged, vec![], vec![]);

    // x = 1/2 in an equation.
    let parts = ["x=", "\u{FDD0}1\u{FDEE}2\u{FDEF}"];
    let at = ends(&parts);
    let math = || vec![(prop::MATH, V::Flag(true))];
    let runs2 = vec![
        (at[0], math(), vec![]),
        (at[1], math(), vec![(prop::MATH_KIND, V::U32(16))]),
    ];
    let equation = paragraph(&mut p, &parts.concat(), runs2, vec![]);
    let equation = element(&mut p, equation, vec![], vec![]);
    let user = vec![
        (prop::MAX_WIDTH, V::Real(10.0)),
        (prop::SIZED_BY_USER, V::Flag(true)),
    ];
    let elements = vec![runs, rtl, latin, one, two, nine, bullet, tagged, equation];
    items.push(outline(&mut p, 1.0, 2.4, elements, user));

    // A table with a picture and a file in it.
    let data = p.file(PICTURE, PNG);
    let picture = p.add(
        kind::IMAGE,
        vec![
            (prop::PICTURE, V::Objects(vec![data])),
            (prop::PICTURE_NAME, text("a.png")),
            (prop::ALT_TEXT, text("alt \"text\"")),
            (prop::MAX_WIDTH, V::Real(2.0)),
            (prop::MAX_HEIGHT, V::Real(1.0)),
        ],
    );
    let picture = element(&mut p, picture, vec![], vec![]);
    let data = p.file(0x0008_0036, &[7; 2048]);
    let attached = p.add(
        kind::FILE,
        vec![
            (prop::FILE_DATA, V::Objects(vec![data])),
            (prop::FILE_NAME, text("b.docx")),
        ],
    );
    let attached = element(&mut p, attached, vec![], vec![]);
    let words = plain(&mut p, "cell");
    let mut cells = Vec::new();
    for (content, shade) in [
        (words, 0x0000_FF00u32),
        (picture, 0x8000_00FF),
        (attached, 0xFF00_0000),
    ] {
        let set = vec![
            (prop::CHILDREN, V::Objects(vec![content])),
            (prop::SHADING, V::U32(shade)),
        ];
        cells.push(p.add(kind::CELL, set));
    }
    let row = p.add(kind::ROW, vec![(prop::CHILDREN, V::Objects(cells))]);
    let mut widths = vec![3];
    widths.extend([2.0f32, 2.5, 5.0].iter().flat_map(|w| w.to_le_bytes()));
    let table = p.add(
        kind::TABLE,
        vec![
            (prop::CHILDREN, V::Objects(vec![row])),
            (prop::COLUMN_WIDTHS, V::Raw(widths)),
        ],
    );
    let table = element(&mut p, table, vec![], vec![]);
    items.push(outline(&mut p, 1.0, 14.0, vec![table], vec![]));

    let strokes = drawing(&mut p);
    let ink = vec![
        (prop::INK_DATA, V::Objects(vec![strokes])),
        (prop::X, V::Real(20.0)),
        (prop::Y, V::Real(3.0)),
    ];
    items.push(p.add(kind::INK, ink));

    // A picture behind everything, the same data again; a recording; a film from the web.
    let data = p.file(PICTURE, PNG);
    let set = vec![
        (prop::WEB_PICTURE, V::Objects(vec![data])),
        (prop::BACKGROUND, V::Flag(true)),
        (prop::X, V::Real(0.0)),
        (prop::Y, V::Real(0.0)),
    ];
    items.push(p.add(kind::IMAGE, set));
    items.push(p.add(kind::FILE, vec![(prop::FILE_NAME, text("talk.WMA"))]));
    items.push(p.add(
        kind::FRAME,
        vec![(prop::FRAME_ADDRESS, text("https://film.example/1"))],
    ));
    items.push(p.add(0x0006_00FF, vec![]));
    let lost = vec![(prop::PICTURE_NAME, text("lost.png"))];
    items.push(p.add(kind::IMAGE, lost));

    let about = vec![
        (prop::PAGE_LEVEL, V::U32(2)),
        (prop::CREATED, V::U64(FILETIME_2020)),
        (prop::CACHED_TITLE, text("cached")),
    ];
    finish(p, Some(title), items, about)
}

/// A stroke from 0,0 to 2540,1270 hundredths of a millimetre, a tenth of one wide.
fn drawing(p: &mut Room) -> usize {
    let mut dimensions = Vec::new();
    for id in [crate::ink::X, crate::ink::Y] {
        dimensions.extend(id);
        dimensions.extend([0; 16]);
    }
    let pen = p.add(
        0x0012_0048,
        vec![
            (prop::PEN_DIMENSIONS, V::Raw(dimensions)),
            (prop::PEN_WIDTH, V::Real(100.0)),
            (prop::PEN_HEIGHT, V::Real(100.0)),
            (prop::PEN_COLOUR, V::U32(0x00FF_0000)),
        ],
    );
    let path = vec![4 << 1, 0, 0xD8, 0x27, 0, 0xEC, 0x13];
    let stroke = p.add(
        0x0002_0047,
        vec![
            (prop::PATH, V::Raw(path)),
            (prop::PEN, V::Objects(vec![pen])),
        ],
    );
    p.add(0x0002_003B, vec![(prop::STROKES, V::Objects(vec![stroke]))])
}

fn simple(words: &str, about: Set) -> Room {
    let mut p = Room::default();
    let e = plain(&mut p, words);
    let o = outline(&mut p, -1.0, 3.0, vec![e], vec![]);
    finish(p, None, vec![o], about)
}

fn trials() -> Vec<Room> {
    let mut conflict = simple("conflict", vec![]);
    let about = conflict.roots[1].1;
    conflict.things[about].kind = kind::CONFLICT_METADATA;
    vec![
        section(4),
        everything(),
        simple("other", vec![(prop::CACHED_TITLE, text(" cached title "))]),
        simple("gone", vec![(prop::DELETED, V::Flag(true))]),
        conflict,
    ]
}

/// The text of the HTML, with spaces between its parts.
fn words(html: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in html.chars() {
        match c {
            '<' => inside = true,
            '>' => {
                inside = false;
                out.push(' ');
            }
            c if !inside => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Every start tag has its end.
fn balanced(html: &str) {
    let mut open: Vec<&str> = Vec::new();
    for tag in html.split('<').skip(1) {
        let (tag, _) = tag.split_once('>').expect("an unfinished tag");
        assert_eq!(tag.matches('"').count() % 2, 0, "{tag}");
        if let Some(name) = tag.strip_prefix('/') {
            assert_eq!(open.pop(), Some(name), "in {html}");
        } else if !tag.ends_with('/') {
            let name = tag.split(' ').next().unwrap_or("");
            if !matches!(name, "br" | "img" | "mprescripts") {
                open.push(name);
            }
        }
    }
    assert!(open.is_empty(), "{open:?}");
}

#[test]
fn both_containers_give_the_same_pages() {
    let rooms = trials();
    let (a, b) = (desktop(&rooms), package(&rooms));
    let (a, b) = (open(&a).unwrap(), open(&b).unwrap());
    assert_eq!(a.section, "Trials");
    assert_eq!(b.section, "Trials");
    assert_eq!(a.missing, b.missing);
    assert_eq!(a.pages.len(), 2);
    for (a, b) in a.pages.iter().zip(&b.pages) {
        assert_eq!(a.html, b.html);
        assert_eq!((&a.title, a.size), (&b.title, b.size));
        balanced(&a.html);
    }
    for n in [&a, &b] {
        assert!(!n.truncated);
        assert_eq!(
            n.missing,
            Missing {
                deleted: 1,
                conflicts: 1,
                files: vec!["b.docx".into()],
                recordings: vec!["talk.WMA".into()],
                frames: vec!["https://film.example/1".into()],
                pictures: 1,
                unknown: vec![0x0006_00FF],
                ..Missing::default()
            }
        );
        let picture = |p: &Picture| (p.name.clone(), p.mime, p.data == PNG);
        let pictures: Vec<_> = n.pictures.iter().map(picture).collect();
        assert_eq!(
            pictures,
            [
                ("a.png".into(), "image/png", true),
                (String::new(), "image/png", true)
            ]
        );
    }
}

#[test]
fn a_page_with_one_of_everything() {
    let file = package(&trials());
    let n = open(&file).unwrap();
    let p = &n.pages[0];
    assert_eq!((p.title.as_str(), p.level), ("A title", 2));
    assert_eq!(p.created, Some(1_577_836_800));
    // The ink reaches from 20 half inches on for another two, and there is a margin.
    assert!((828.0..832.0).contains(&p.size.0), "{:?}", p.size);
    assert_eq!(p.size.1, 792.0);
    let html = &p.html;
    for part in [
        // The title above the date.
        "style=\"left:36pt;top:14.4pt\"><div class=\"on-head\">",
        "A  title</p></div></div><div class=\"on-date\">",
        "<div class=\"on-at\" style=\"left:36pt;top:86.4pt\"><div class=\"on-o\" style=\"width:360pt\">",
        // The paragraph and its runs.
        "<h2 lang=\"en-US\" style=\"font-family:'Calibri',sans-serif;font-size:14pt;\
         text-align:center;padding-top:9pt;line-height:max(1.22em,18pt);\">\
         <span style=\"font-weight:bold;\">bold</span><span style=\"font-style:italic;\"> x</span>\
         <sup>2</sup><a href=\"https://a.example/?x=1&amp;y\">web</a>\
         <span style=\"background:#ffff00;\"> and </span>\
         <span title=\"file:///C:/a\">disk</span><span lang=\"ja\"><br>end 風</span></h2>",
        "<div class=\"on-e\" dir=\"rtl\"><p>שלום</p></div>",
        "<p>café €</p>",
        // Lists.
        "margin-inline-start:18pt\"><div class=\"on-n\"><span style=\"font-family:'Arial',\
         sans-serif;padding-inline-end:7.2pt\">1.</span></div><div><p>first</p></div></div>",
        "margin-inline-start:45pt\"><div class=\"on-n\"><span style=\"padding-inline-end:7.2pt\">a)",
        // Tags and the colour they give.
        "<title>To Do</title>",
        "<p><span style=\"background:#ffff80;\">tagged</span></p>",
        "<math displaystyle=\"true\"><mi mathvariant=\"normal\">x</mi><mo>=</mo><mfrac>\
         <mrow><mn>1</mn></mrow><mrow><mn>2</mn></mrow></mfrac></math>",
        // The table.
        "<table class=\"on-t on-b\"><tr><td style=\"width:72pt;background:#00ff00ff\">",
        "<td style=\"width:90pt;background:#ff00007f\"><div class=\"on-e\"><img class=\"on-i\" \
         src=\"pic:0\" alt=\"alt &quot;text&quot;\" style=\"width:72pt;height:36pt;\"></div></td>",
        "<td style=\"width:180pt;\"><div class=\"on-e\"><div class=\"on-f\"><div>b.docx</div>\
         <div class=\"on-s\">2.0 KB</div></div></div></td>",
        // Ink: its place less half the width of the pen.
        "style=\"left:718.58pt;top:106.58pt\"><svg class=\"on-w\" viewBox=\"-50 -50 2640 1370\"",
        "<g stroke=\"#0000ff\"><path stroke-width=\"100\" d=\"M0 0L2540 1270\"/></g>",
        "<a href=\"https://film.example/1\">https://film.example/1</a>",
        "<div class=\"on-i on-lost\" title=\"\" style=\"\">lost.png</div>",
    ] {
        assert!(html.contains(part), "{part}\n\nnot in\n\n{html}");
    }
    // The picture in the background comes first.
    assert!(html.find("top:0\"><img").unwrap() < html.find("on-head").unwrap());
    let order = "first a) sub one b) sub two 2. second 9. ninth \u{2022} point To Do ";
    assert!(words(html).contains(order), "{}", words(html));

    // The second page has no title, and what lies left of it moves it to the right.
    let p = &n.pages[1];
    assert_eq!(
        (p.title.as_str(), p.level, p.created),
        ("cached title", 1, None)
    );
    assert!(p.html.contains("style=\"left:0;top:108pt\""), "{}", p.html);
}

#[test]
fn handwriting_in_a_line() {
    let mut p = Room::default();
    let drawings = vec![drawing(&mut p), drawing(&mut p)];
    let title = drawing(&mut p);
    let ink = |kind: Option<u32>| {
        let mut set: Set = vec![(prop::EMBEDDED, V::Flag(true))];
        set.extend(kind.map(|k| (prop::EMBEDDED_KIND, V::U32(k))));
        set
    };
    let part = vec![
        (prop::INK_START_X, V::Real(0.0)),
        (prop::INK_START_Y, V::Real(0.0)),
        (prop::INK_WIDTH, V::Real(3.0)),
        (prop::INK_HEIGHT, V::Real(1.0)),
    ];
    let runs = vec![
        (1, vec![], vec![]),
        (2, ink(None), vec![]),
        // Neither the space nor the end of the line has an object.
        (
            3,
            ink(Some(0x0002_0026)),
            vec![(prop::INK_SPACE_WIDTH, V::Real(1.0))],
        ),
        (4, ink(None), part),
        (5, ink(Some(0x0002_0027)), vec![]),
        (6, vec![], vec![]),
    ];
    let more = vec![(prop::RUN_OBJECTS, V::Objects(drawings))];
    let t = paragraph(&mut p, "a????b", runs, more);
    let e = element(&mut p, t, vec![], vec![]);
    let o = outline(&mut p, 1.0, 3.0, vec![e], vec![]);
    let more = vec![(prop::RUN_OBJECTS, V::Objects(vec![title]))];
    let t = paragraph(&mut p, "?", vec![(1, ink(None), vec![])], more);
    let e = element(&mut p, t, vec![], vec![]);
    let is_title = vec![(prop::IS_TITLE, V::Flag(true))];
    let head = outline(&mut p, 0.0, 0.0, vec![e], is_title);
    let title = p.add(kind::TITLE, vec![(prop::CHILDREN, V::Objects(vec![head]))]);
    let file = desktop(&[section(1), finish(p, Some(title), vec![o], vec![])]);
    let n = open(&file).unwrap();
    assert_eq!(n.missing, Missing::default());
    let stroke = "<g stroke=\"#0000ff\"><path stroke-width=\"100\" d=\"M0 0L2540 1270\"/></g>";
    let line = format!(
        "<p>a<span class=\"on-l\"><svg class=\"on-w\" viewBox=\"-50 -50 2640 1370\" \
         style=\"width:74.83pt;height:38.83pt\">{stroke}</svg></span>\
         <span style=\"display:inline-block;width:36pt\"></span>\
         <span class=\"on-l\"><svg class=\"on-w\" viewBox=\"0 0 3810 1270\" \
         style=\"width:108pt;height:36pt\">{stroke}</svg></span><br>b</p>"
    );
    assert!(n.pages[0].html.contains(&line), "{}", n.pages[0].html);
    let title = "<div class=\"on-head\"><div class=\"on-e\"><p><span class=\"on-l\"><svg";
    assert!(n.pages[0].html.contains(title), "{}", n.pages[0].html);
}

#[test]
fn a_section_of_deleted_pages_shows_them() {
    let deleted = || simple("gone", vec![(prop::DELETED, V::Flag(true))]);
    let file = desktop(&[section(2), deleted(), deleted()]);
    let n = open(&file).unwrap();
    assert_eq!(n.pages.len(), 2);
    assert_eq!(n.missing, Missing::default());
}

#[test]
fn a_lost_page_and_a_lost_list() {
    let mut rooms = vec![section(3), simple("one", vec![]), simple("two", vec![])];
    let file = package(&rooms);
    let n = open(&file).unwrap();
    assert_eq!(n.pages.len(), 2);
    assert_eq!(n.missing.pages, ["listed 2"]);
    // Without the section's root all pages are found, though in no particular order.
    rooms[0].roots.clear();
    for file in [package(&rooms), desktop(&rooms)] {
        let n = open(&file).unwrap();
        let mut all: Vec<String> = n.pages.iter().map(|p| words(&p.html)).collect();
        all.sort();
        assert_eq!(all, ["one", "two"]);
        assert_eq!(n.missing.damaged, 1);
    }
}

#[test]
fn numbers_of_cleared_pages_are_not_missing_pages() {
    let mut s = Room::default();
    let set = vec![(prop::CHILD_SPACES, V::Spaces(vec![1, 7, 8]))];
    let series = s.add(PAGE_SERIES, set);
    let node = s.add(
        kind::SECTION,
        vec![(prop::CHILDREN, V::Objects(vec![series]))],
    );
    s.roots = vec![(1, node)];
    let mut file = desktop(&[s, simple("one", vec![])]);
    let n = open(&file).unwrap();
    assert_eq!((n.pages.len(), n.missing.pages.len()), (1, 0));
    // Cut short, they may have been there.
    file.truncate(file.len() - 1);
    let n = open(&file).unwrap();
    assert_eq!((n.truncated, n.missing.pages.len()), (true, 2));
}

#[test]
fn objects_that_refer_to_each_other_end() {
    let mut p = Room::default();
    let t = paragraph(&mut p, "x", vec![], vec![]);
    let first = p.things.len();
    // Two elements inside each other, and a row of elements that all hold the next one twice.
    element(&mut p, t, vec![first + 1], vec![]);
    element(&mut p, t, vec![first], vec![]);
    for i in 2..150 {
        element(&mut p, t, vec![first + i + 1, first + i + 1], vec![]);
    }
    let last = plain(&mut p, "y");
    let o = outline(&mut p, 0.0, 0.0, vec![first, first + 2, last], vec![]);
    let file = package(&[section(1), finish(p, None, vec![o, o], vec![])]);
    let n = open(&file).unwrap();
    balanced(&n.pages[0].html);
    assert!(n.pages[0].html.len() < 20_000);
    assert!(n.missing.damaged > 0);
}

#[test]
fn other_files_are_refused() {
    assert_eq!(open(b"").err(), Some(Error::NotOneNote));
    assert_eq!(open(&[0; 2000]).err(), Some(Error::NotOneNote));
    let mut file = desktop(&trials());
    assert_eq!(contents(&file).err(), Some(Error::Unsupported));
    assert_eq!(open(&file[..60]).err(), Some(Error::Damaged));
    assert_eq!(open(&file[..1024]).err(), Some(Error::Damaged));
    file[48] ^= 1;
    assert_eq!(open(&file).err(), Some(Error::Unsupported));
}

#[test]
fn a_section_with_a_password_says_so() {
    // Role 3 is the key.
    let mut locked = simple("x", vec![]);
    locked.roots.push((3, 0));
    let file = package(&[section(1), locked]);
    assert_eq!(open(&file).err(), Some(Error::Encrypted));
}

#[test]
fn a_package_behind_the_header_of_the_desktop() {
    let inner = package(&trials());
    let mut file = desktop(&[section(0)]);
    let log = |at: usize, n: usize| {
        let b = &file[at..at + n];
        b.iter().rev().fold(0usize, |v, b| v << 8 | usize::from(*b))
    };
    let end = log(160, 8) + log(168, 4);
    file.truncate(end);
    file.extend(&inner);
    assert_eq!(open(&file).unwrap().pages.len(), 2);
}

#[test]
fn a_table_of_contents() {
    let mut r = Room::default();
    let mut children = Vec::new();
    for (name, order, colour) in [
        ("Group", 2, None),
        ("B^Mc.one", 1, Some(0x0033_2211)),
        ("A^J.ONE", 0, None),
    ] {
        let mut set = vec![
            (prop::TOC_NAME, text(name)),
            (prop::TOC_ORDER, V::U32(order)),
        ];
        set.extend(colour.map(|c| (prop::SECTION_COLOUR, V::U32(c))));
        children.push(r.add(kind::CONTENTS, set));
    }
    let root = r.add(
        kind::CONTENTS,
        vec![(prop::TOC_CHILDREN, V::Objects(children))],
    );
    r.roots = vec![(1, root)];
    let rooms = [r];
    for file in [desktop(&rooms), package(&rooms)] {
        let file = toc(file);
        assert_eq!(open(&file).err(), Some(Error::Contents));
        let toc = contents(&file).unwrap();
        let entry = |name: &str, is_section, colour| Entry {
            name: name.into(),
            is_section,
            colour,
        };
        assert_eq!(
            toc.entries,
            [
                entry("A,.ONE", true, None),
                entry("B+c.one", true, Some([0x11, 0x22, 0x33])),
                entry("Group", false, None),
            ]
        );
        assert_eq!((toc.damaged, toc.truncated), (0, false));
    }
}

fn sound(file: &[u8]) {
    if let Ok(n) = open(file) {
        for p in &n.pages {
            balanced(&p.html);
            assert!(p.size.0.is_finite() && p.size.1.is_finite());
            // Every picture named is there.
            for part in p.html.split("src=\"pic:").skip(1) {
                let i: usize = part.split('"').next().unwrap().parse().unwrap();
                assert!(i < n.pictures.len());
            }
        }
    }
    let _ = contents(file);
}

#[test]
fn a_long_title_that_is_listed_often() {
    const TIMES: usize = 5000;
    let long = "long ".repeat(50_000);
    let mut s = Room::default();
    let about = s.add(kind::PAGE_METADATA, vec![(prop::CACHED_TITLE, text(&long))]);
    let set = vec![
        (prop::CHILD_SPACES, V::Spaces(vec![1; TIMES])),
        (prop::METADATA, V::Objects(vec![about; TIMES])),
    ];
    let series = s.add(PAGE_SERIES, set);
    let node = s.add(
        kind::SECTION,
        vec![(prop::CHILDREN, V::Objects(vec![series]))],
    );
    s.roots = vec![(1, node)];
    let file = desktop(&[s, simple("one", vec![])]);
    let n = open(&file).unwrap();
    assert_eq!((n.pages.len(), n.missing.pages.len()), (1, TIMES - 1));
    // All are counted, but only some have their title.
    assert_eq!(n.missing.pages[0], long);
    let size: usize = n.missing.pages.iter().map(String::len).sum();
    assert!(size <= 1 << 20, "{size}");
}

#[test]
fn a_table_of_contents_with_repeated_entries() {
    let mut r = Room::default();
    let child = r.add(kind::CONTENTS, vec![(prop::TOC_NAME, text("A.one"))]);
    let children = V::Objects(vec![child; 1000]);
    let root = r.add(kind::CONTENTS, vec![(prop::TOC_CHILDREN, children)]);
    r.roots = vec![(1, root)];
    let toc = contents(&toc(desktop(&[r]))).unwrap();
    assert_eq!((toc.entries.len(), toc.damaged), (1, 999));
}

#[test]
fn a_line_break_before_the_first_run() {
    // Colours of the runs, the break first; some versions leave out that of the break.
    let colours = [0x11, 0x22, 0x33, 0x44];
    for skip in [0, 1] {
        let mut p = Room::default();
        let styles = colours[skip..].iter();
        let styles = styles.map(|c| p.add(STYLE, vec![(prop::COLOUR, V::U32(*c))]));
        let styles = styles.collect();
        let t = p.add(
            kind::TEXT,
            vec![
                (prop::TEXT, text("\u{B}onetwothree")),
                (prop::RUN_ENDS, numbers(&[1, 4, 7])),
                (prop::RUN_STYLES, V::Objects(styles)),
            ],
        );
        let e = element(&mut p, t, vec![], vec![]);
        let o = outline(&mut p, 1.0, 1.0, vec![e], vec![]);
        let page = finish(p, None, vec![o], vec![]);
        let file = desktop(&[section(1), page]);
        let n = open(&file).unwrap();
        let html = &n.pages[0].html;
        for (word, colour) in [("one", "220000"), ("two", "330000"), ("three", "440000")] {
            let run = html
                .split("<span")
                .find(|s| s.contains(&format!(">{word}<")));
            assert!(run.unwrap().contains(colour), "{skip} {html}");
        }
    }
}

/// Cuts a file off at many lengths and changes bytes in it.
fn torture(file: &[u8], cuts: usize, changes: usize) {
    for i in 0..cuts {
        sound(&file[..file.len() * i / cuts]);
    }
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut random = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed as usize
    };
    for _ in 0..changes {
        let mut bad = file.to_vec();
        for _ in 0..1 + random() % 8 {
            let at = random() % bad.len();
            bad[at] = match random() % 4 {
                0 => 0xFF,
                1 => 0,
                2 => bad[at] ^ 1 << (random() % 8),
                _ => random() as u8,
            };
        }
        sound(&bad);
    }
}

#[test]
fn damaged_files_do_no_harm() {
    let rooms = trials();
    torture(&desktop(&rooms), 700, 3000);
    torture(&package(&rooms), 700, 3000);
}

/// Real files, when `ONENOTE_SAMPLES` names a folder with some.
#[test]
fn samples() {
    let Some(folder) = std::env::var_os("ONENOTE_SAMPLES") else {
        return;
    };
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let ending = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        let file = std::fs::read(&path).unwrap();
        match ending {
            "one" => {
                let n = open(&file).unwrap_or_else(|e| panic!("{path:?}: {e}"));
                assert!(!n.pages.is_empty() && !n.truncated, "{path:?}");
                assert_eq!(n.missing.damaged, 0, "{path:?}");
                assert_eq!(n.missing.unknown, [], "{path:?}");
                assert!(n.pages.iter().all(|p| !p.title.is_empty()), "{path:?}");
            }
            "onetoc2" => assert!(!contents(&file).unwrap().entries.is_empty(), "{path:?}"),
            _ => continue,
        }
        torture(&file, 60, 60);
    }
}
