//! Kindle, Mobipocket and FictionBook books through the registry (the fixtures of
//! specular-epub's tests/data): recognised by content, paged like EPUB, thumbnailed by their
//! cover; locked books refused in words.

#[path = "../../formats/specular-epub/tests/common/kfx.rs"]
mod kfx;

use std::path::PathBuf;
use std::sync::Arc;

use specular_core::{CancelToken, Source};
use specular_decode::remark::Unshown;
use specular_decode::{DecodeRequest, Format, Registry};

fn data(name: &str) -> Vec<u8> {
    std::fs::read(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../formats/specular-epub/tests/data")
            .join(name),
    )
    .unwrap()
}

fn source(name: &str, bytes: Vec<u8>) -> Arc<Source> {
    Arc::new(Source::from_vec(name, bytes))
}

#[test]
fn books_open_as_pages() {
    for (file, format) in [
        ("ebook-mobi6.mobi", Format::Mobi),
        ("ebook-joint.mobi", Format::Mobi),
        ("ebook-kf8.azw3", Format::Mobi),
        ("ebook.fb2", Format::Fb2),
        ("ebook-zip.fb2.zip", Format::Fb2),
    ] {
        // By content: the name says nothing.
        let s = Registry::default()
            .open(source("book.bin", data(file)))
            .unwrap_or_else(|e| panic!("{file}: {e}"));
        assert_eq!(s.info().format, format, "{file}");
        assert!(s.page_count() >= 4, "{file}: {}", s.page_count());
        let m = s.book().expect("book facts");
        assert_eq!(m.title.as_deref(), Some("The Lighthouse Keeper"), "{file}");
        assert_eq!(m.authors, ["Mara Quill"], "{file}");
        let toc = s.contents().unwrap();
        assert!(
            toc.iter().any(|e| &*e.title == "Storm" && e.page.is_some()),
            "{file}"
        );
        let r = s
            .decode(&DecodeRequest::full(8), &CancelToken::new())
            .unwrap();
        assert!(r.width > 0 && r.height > 0);
        // The thumbnail is the cover, without laying out pages.
        let t = Registry::default()
            .open_for_thumbnail(source(file, data(file)))
            .unwrap();
        assert_eq!((t.info().width, t.info().height), (120, 160), "{file}");
        assert!(
            t.info().coding.ends_with("cover"),
            "{file}: {}",
            t.info().coding
        );
    }
}

/// A KFX book of one section, with a cover and an entry in its contents.
fn kfx_book(drm: i64) -> Vec<u8> {
    use kfx::{V::*, s};
    let mut k = kfx::Kfx::new(kfx::FIRST);
    let words = Struct(vec![
        (159, Sym(269)),
        (155, Int(20)),
        (145, s("Storm at last")),
    ]);
    k.section("c1", "l1", vec![]);
    k.story("l1", vec![words]);
    k.order(&["c1"], vec![]);
    let said = [
        ("title", s("Harbour")),
        ("author", s("Mara Quill")),
        ("cover_image", s("e1")),
    ];
    let said = said.map(|(k, v)| Struct(vec![(492, s(k)), (307, v)]));
    let of = Struct(vec![
        (495, s("kindle_title_metadata")),
        (258, List(said.into())),
    ]);
    k.part(490, "", Struct(vec![(491, List(vec![of]))]));
    let to = Struct(vec![(155, Int(20)), (143, Int(0))]);
    let entry = Struct(vec![(241, Struct(vec![(244, s("Storm"))])), (246, to)]);
    let toc = Struct(vec![(235, Sym(212)), (247, List(vec![entry]))]);
    let nav = Struct(vec![(178, Sym(351)), (392, List(vec![toc]))]);
    k.part(389, "", List(vec![nav]));
    k.part(164, "e1", Struct(vec![(161, Sym(284)), (165, s("r1"))]));
    let name = k.own("r1");
    let grey = [90u8; 12 * 16 * 3];
    let png = specular_png::encode(12, 16, specular_png::ColorType::Rgb, &grey).unwrap();
    k.raw(417, name, 0, &png);
    k.finish(drm, kfx::FIRST - 10)
}

#[test]
fn kfx_books_open_as_pages() {
    let whole = kfx_book(0);
    let s = Registry::default()
        .open(source("book.bin", whole.clone()))
        .unwrap();
    assert_eq!(s.info().format, Format::Mobi);
    let m = s.book().unwrap();
    assert_eq!(m.title.as_deref(), Some("Harbour"));
    assert_eq!(m.authors, ["Mara Quill"]);
    // The cover is a page of its own.
    let toc = s.contents().unwrap();
    assert_eq!((&*toc[0].title, toc[0].page), ("Storm", Some(1)));
    let all_there = |u: &Unshown| *u == Unshown::Damaged(0);
    assert!(s.unshown().iter().all(all_there), "{:?}", s.unshown());
    let t = Registry::default()
        .open_for_thumbnail(source("book.kfx", whole.clone()))
        .unwrap();
    assert_eq!((t.info().width, t.info().height), (12, 16));

    // The picture at the end is cut: what came is shown, and said to be not all.
    let cut = whole[..whole.len() - 20].to_vec();
    let s = Registry::default().open(source("cut.kfx", cut)).unwrap();
    let said = s.unshown();
    let short = |u: &Unshown| matches!(u, Unshown::Pages { all: None, .. });
    assert!(said.iter().any(short), "{said:?}");
}

#[test]
fn locked_books_are_refused() {
    // The MOBI's encryption field (record 0, byte 12) set: Mobipocket DRM.
    let mut mobi = data("ebook-mobi6.mobi");
    let rec0 = u32::from_be_bytes(mobi[78..82].try_into().unwrap()) as usize;
    mobi[rec0 + 13] = 2;
    let whole = b"\xeaDRMION\xee\xe0\x01\x00\xea rest".to_vec();
    for (name, d) in [
        ("locked.azw", mobi),
        ("a.kfx", whole),
        ("b.kfx", kfx_book(1)),
    ] {
        let e = Registry::default().open(source(name, d)).err().unwrap();
        assert!(e.to_string().contains("Kindle DRM"), "{name}: {e}");
    }
}
