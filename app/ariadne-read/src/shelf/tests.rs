use super::*;

const NOVEL: &[u8] = include_bytes!("samples/novel.umd");
const COMIC: &[u8] = include_bytes!("samples/comic.umd");
const SNB: &[u8] = include_bytes!("samples/book.snb");
const TCR: &[u8] = include_bytes!("samples/story.tcr");
const FB3: &[u8] = include_bytes!("samples/book.fb3");
const ZTXT: &[u8] = include_bytes!("samples/ztxt.palm");
const PEANUT: &[u8] = include_bytes!("samples/peanut.palm");
const PLUCKER: &[u8] = include_bytes!("samples/plucker.palm");

fn doc(b: &[u8]) -> HtmlDoc {
    convert(&Arc::new(Source::from_vec("a.x", b.to_vec())))
        .expect("认得出来")
        .expect("读得出来")
}

fn heads(d: &HtmlDoc) -> Vec<&str> {
    let all = d.sections.iter().flat_map(|s| &s.headings);
    all.map(|h| h.0.as_str()).collect()
}

/// 每一章都要是写得对的 XHTML，不然排不出来。
fn sound(d: &HtmlDoc) {
    for s in &d.sections {
        let x = format!("<x>{}</x>", s.body);
        if let Err(e) = roxmltree::Document::parse(&x) {
            panic!("{e}: {x}");
        }
    }
}

#[test]
fn phone_novels_and_comics() {
    let d = doc(NOVEL);
    assert_eq!(d.title, "\u{624B}\u{673A}\u{5C0F}\u{8BF4}");
    assert_eq!(d.authors.len(), 1);
    assert_eq!(
        (heads(&d).len(), d.sections.len(), d.pictures.len()),
        (3, 4, 1)
    );
    // 正文开头又写了一遍的章名不重复。
    assert_eq!(d.sections[1].body.matches("<p>").count(), 3);
    sound(&d);
    let d = doc(COMIC);
    assert_eq!((d.pictures.len(), d.sections.len()), (3, 3));
    assert_eq!(d.sections[2].headings.len(), 1);
}

#[test]
fn bambook() {
    let d = doc(SNB);
    assert_eq!((heads(&d).len(), d.pictures.len()), (2, 2));
    assert_eq!(d.sections[2].body.matches("<p>").count(), 400);
    assert!(d.sections[1].body.contains("images/pic.png"));
    assert!(d.pictures.iter().all(|p| p.1.starts_with(b"\x89PNG")));
    sound(&d);
}

#[test]
fn third_fictionbook() {
    let d = doc(FB3);
    assert_eq!(heads(&d).len(), 3);
    assert_eq!(d.authors.len(), 1);
    assert_eq!(d.pictures.len(), 2);
    let all: String = d.sections.iter().map(|s| s.body.as_str()).collect();
    for w in [
        "<a href=\"#n1\"><sup>[1]</sup></a>",
        "<div id=\"n1\">",
        "H<sub>2</sub>O",
        "<td><p>",
        "class=\"epi\"",
    ] {
        assert!(all.contains(w), "{w}: {all}");
    }
    sound(&d);
}

#[test]
fn palm_books() {
    let d = doc(TCR);
    assert!(
        d.sections[0]
            .body
            .contains("a dark and stormy night; the rain fell")
    );
    let d = doc(ZTXT);
    assert_eq!(heads(&d), ["Part one", "Part two"]);
    let d = doc(PEANUT);
    sound(&d);
    assert_eq!(heads(&d), ["Cover", "Chapter One", "Chapter Two"]);
    let s = &d.sections[1].body;
    assert!(
        s.contains("<b>bold</b>") && s.contains("na\u{ef}ve \u{2014} text"),
        "{s}"
    );
    assert!(s.contains("2<sup>10</sup>") && s.contains("href=\"#later\""));
    // 交错的标记要拆开。
    assert!(
        d.sections[2]
            .body
            .contains("<i><b>later</b></i><b> place</b>")
    );
    assert!(!d.sections[2].body.contains("hidden"));
    assert!(d.sections[3].body.contains("<div id=\"fn1\">"));
    let d = doc(PLUCKER);
    sound(&d);
    assert!(d.sections[0].body.contains("<a href=\"#r3\">link</a>"));
    assert!(d.sections[0].body.contains("and \u{2014}dash."));
    assert_eq!(d.pictures.len(), 1);
}

#[test]
fn locked_books_are_told() {
    let mut b = PEANUT.to_vec();
    let at = u32::from_be_bytes(b[78..82].try_into().unwrap()) as usize;
    b[at..at + 2].copy_from_slice(&[1, 4]);
    let s = Arc::new(Source::from_vec("a.pdb", b));
    assert!(convert(&s).unwrap().is_err());
}

#[test]
fn bzip_blocks() {
    // “hello hello hello …” 二十遍，后面接着一长串一样的。
    let b = include_bytes!("samples/runs.bz2");
    let mut want = b"hello ".repeat(20);
    want.extend([b'x'; 1000]);
    assert_eq!(bzip::unpack(b, 1 << 20), want);
    assert_eq!(bzip::unpack(b, 10), want[..10]);
}

#[test]
fn torn_books() {
    for b in [NOVEL, COMIC, SNB, TCR, FB3, ZTXT, PEANUT, PLUCKER] {
        let step = (b.len() / 150).max(1);
        for n in (0..b.len()).step_by(step) {
            let _ = convert(&Arc::new(Source::from_vec("a.x", b[..n].to_vec())));
            let mut v = b.to_vec();
            v[n] ^= 0xFF;
            let _ = convert(&Arc::new(Source::from_vec("a.x", v)));
        }
    }
}

/// 三条正文记录，第二条压缩过也读得出来。
#[test]
fn print_replica() {
    let pdf = format!(
        "%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n\
         2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n\
         3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 200]/Contents 4 0 R>>endobj\n\
         4 0 obj<</Length 1500>>stream\n{}\nendstream endobj\ntrailer<</Root 1 0 R>>",
        " ".repeat(1500)
    );
    let pdf = pdf.into_bytes();
    let mut text = b"%MOP\0\0\0\x01\0\0\0\x02".to_vec();
    let end = 28 + pdf.len();
    for n in [28, pdf.len(), end, 4] {
        text.extend((n as u32).to_be_bytes());
    }
    text.extend(&pdf);
    text.extend(b"more");
    let parts: Vec<Vec<u8>> = text
        .chunks(700)
        .map(|c| [c, &[0][..], &[0x55, 0x82][..]].concat())
        .collect();
    let mut head = vec![0; 244];
    head[1] = 1;
    head[8..10].copy_from_slice(&(parts.len() as u16).to_be_bytes());
    head[23] = 0xE4;
    // 末尾添了一段（长两个字节，算上写长短的），还有多字节的一段。
    head[243] = 3;
    let all: Vec<Vec<u8>> = [vec![head], parts].concat();
    let mut b = vec![0; 78 + 8 * all.len() + 2];
    b[60..68].copy_from_slice(b"BOOKMOBI");
    b[76..78].copy_from_slice(&(all.len() as u16).to_be_bytes());
    for (i, r) in all.iter().enumerate() {
        let at = (b.len() as u32).to_be_bytes();
        b[78 + 8 * i..82 + 8 * i].copy_from_slice(&at);
        b.extend(r);
    }
    let s = crate::open(Arc::new(Source::from_vec("a.azw4", b.clone()))).unwrap();
    assert_eq!(s.page_count(), 1);
    b[78 + 8 * all.len() + 2 + 13] = 2;
    let s = crate::open(Arc::new(Source::from_vec("a.azw4", b)));
    assert!(s.is_err());
}

/// LRF 里的一个记号。
fn mark(id: u8, own: &[u8]) -> Vec<u8> {
    [&[id, 0xF5], own].concat()
}

fn long(s: &str) -> Vec<u8> {
    let s: Vec<u8> = s.encode_utf16().flat_map(u16::to_le_bytes).collect();
    [&(s.len() as u16).to_le_bytes()[..], &s].concat()
}

/// 一个对象；`stream` 压缩过，还盖了一层。
fn thing(id: u32, kind: u16, tags: &[Vec<u8>], stream: Option<&[u8]>, key: u8) -> Vec<u8> {
    use std::io::Write;
    let mut b = mark(0, &[&id.to_le_bytes()[..], &kind.to_le_bytes()].concat());
    b.extend(tags.concat());
    if let Some(d) = stream {
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        z.write_all(d).unwrap();
        let mut d = [&(d.len() as u32).to_le_bytes()[..], &z.finish().unwrap()].concat();
        let with = (d.len() % usize::from(key)) as u8 + 0x0F;
        let most = if kind == 0x11 { 0x400 } else { usize::MAX };
        d.iter_mut().take(most).for_each(|v| *v ^= with);
        b.extend(mark(0x54, &0x311u16.to_le_bytes()));
        b.extend(mark(4, &(d.len() as u32).to_le_bytes()));
        b.extend(mark(5, &[]));
        b.extend(d);
        b.extend(mark(6, &[]));
    }
    b.extend(mark(1, &[]));
    b
}

#[test]
fn sony_books() {
    let id = |v: u32| v.to_le_bytes().to_vec();
    let word = |v: u16| v.to_le_bytes().to_vec();
    let to = |v: u32| mark(3, &id(v));
    let said = |s: &str| mark(0xCC, &long(s));
    let bare = |s: &str| long(s)[2..].to_vec();
    let pic = crate::office::draw::png(&crate::pixels::Rgba {
        w: 40,
        h: 40,
        data: vec![9; 4 * 40 * 40],
    });
    let pic = pic.unwrap();
    let first = [
        mark(0xA1, &id(0)),
        bare("One "),
        mark(0x15, &word(700)),
        said("bold & <big>"),
        mark(0x15, &word(400)),
        mark(0x81, &[]),
        said("slanted"),
        mark(0x82, &[]),
        mark(0xB7, &[]),
        said("2"),
        mark(0xB8, &[]),
        mark(0xD2, &[]),
        mark(0xA7, &id(30)),
        said("go"),
        mark(0xA8, &[]),
        mark(0xA9, &[]),
        said("\u{6F22}"),
        mark(0xAD, &[]),
        said("kan"),
        mark(0xAE, &[]),
        mark(0xAA, &[]),
        mark(0xD1, &[word(100), word(100), id(40), id(3)].concat()),
        mark(0xA2, &[]),
        mark(0xA1, &id(0)),
        mark(0xA2, &[]),
    ]
    .concat();
    let second = [mark(0x3C, &word(4)), said("Two")].concat();
    let toc = {
        let one = |page, block, s: &str| [id(page), id(block), long(s)].concat();
        let (a, b) = (one(10, 11, "First"), one(20, 21, "Second"));
        [id(2), id(0), id(a.len() as u32), a, b].concat()
    };
    let key = 0x32;
    let all: Vec<(u32, Vec<u8>)> = vec![
        (
            1,
            thing(
                1,
                1,
                &[mark(0x5C, &[word(2), id(10), id(20)].concat())],
                None,
                key,
            ),
        ),
        (20, thing(20, 2, &[], Some(&to(21)), key)),
        (10, thing(10, 2, &[], Some(&[to(11), to(41)].concat()), key)),
        (11, thing(11, 6, &[], Some(&to(12)), key)),
        (12, thing(12, 0x0A, &[to(50)], Some(&first), key)),
        (21, thing(21, 6, &[], Some(&to(22)), key)),
        (22, thing(22, 0x0A, &[to(50)], Some(&second), key)),
        (
            30,
            thing(
                30,
                0x13,
                &[mark(0x6C, &[id(20), id(21)].concat())],
                None,
                key,
            ),
        ),
        (
            40,
            thing(
                40,
                0x0C,
                &[mark(0x4B, &[40, 0, 40, 0]), mark(0x4C, &id(42))],
                None,
                key,
            ),
        ),
        (41, thing(41, 6, &[to(51)], Some(&to(40)), key)),
        (42, thing(42, 0x11, &[], Some(&pic), key)),
        (
            50,
            thing(
                50,
                0x0B,
                &[mark(0x11, &word(90)), mark(0x1D, &word(180))],
                None,
                key,
            ),
        ),
        (51, thing(51, 7, &[mark(0x34, &[0, 1, 2, 3])], None, key)),
        (60, thing(60, 0x1E, &[], Some(&toc), key)),
    ];
    let info = "<Info><BookInfo><Title>Title</Title><Author>Someone</Author></BookInfo>\
<DocInfo><Language>en</Language></DocInfo></Info>";
    let info: Vec<u8> = info.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    std::io::Write::write_all(&mut z, &info).unwrap();
    let info = z.finish().unwrap();
    let mut b = vec![0u8; 0x58];
    b[..6].copy_from_slice(b"L\0R\0F\0");
    b[8..10].copy_from_slice(&1000u16.to_le_bytes());
    b[10] = key;
    b[0x10] = all.len() as u8;
    b[0x26..0x28].copy_from_slice(&1660u16.to_le_bytes());
    b[0x4C..0x4E].copy_from_slice(&(info.len() as u16 + 4).to_le_bytes());
    b.extend(info);
    let mut list = Vec::new();
    for (n, d) in &all {
        list.extend([id(*n), id(b.len() as u32), id(d.len() as u32), id(0)].concat());
        b.extend(d);
    }
    let from = b.len() as u32;
    b[0x18..0x1C].copy_from_slice(&from.to_le_bytes());
    b.extend(list);

    let d = doc(&b);
    sound(&d);
    assert_eq!((&*d.title, &*d.authors[0]), ("Title", "Someone"));
    assert_eq!(d.language.as_deref(), Some("en"));
    assert_eq!(heads(&d), ["First", "Second"]);
    assert_eq!(d.sections[1].headings[0].1, "o21");
    assert_eq!(d.pictures.len(), 1);
    assert!(d.pictures[0].1.starts_with(b"\x89PNG"));
    let one = &d.sections[0].body;
    for part in [
        "<p style=\"text-indent:2.00em\">One <span style=\"font-weight:bold;\">bold &amp; &lt;big&gt;</span>",
        "<span style=\"font-style:italic;\">slanted</span><sup>2</sup><br/>",
        "<a href=\"s1.xhtml#o21\">go</a><ruby>\u{6F22}<rt>kan</rt></ruby>",
        "<img src=\"images/p42.png\" alt=\"\" style=\"width:1.111em\"/></p>",
        "&#160;</p>",
        "<div style=\"background:#010203;\"><div class=\"pic\">",
    ] {
        assert!(one.contains(part), "{part}\n{one}");
    }
    let two = &d.sections[1].body;
    assert!(two.contains("<a id=\"o21\"></a>") && two.contains("text-align:center"));
    // 断在哪儿都不能出事。
    for n in (0..b.len()).step_by(61) {
        let _ = convert(&Arc::new(Source::from_vec("a.lrf", b[..n].to_vec())));
    }
}
