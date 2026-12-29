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
