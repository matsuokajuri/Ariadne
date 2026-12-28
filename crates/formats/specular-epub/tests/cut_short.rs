//! Books that end before they are over (a download cut short): the chapters and words that came
//! are shown, in their order, and nothing else is made up.

#[allow(unused_imports)]
mod common;

use std::sync::Arc;

use common::Stub;
use specular_epub::{Book, Error, Options, PageSetup};

fn data(name: &str) -> Vec<u8> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data");
    std::fs::read(dir.join(name)).unwrap()
}

/// The words of each chapter, markup dropped.
fn words(b: &Book) -> Vec<String> {
    let mut out = String::new();
    for p in b.spine() {
        let x = String::from_utf8_lossy(&b.read(p).unwrap().into_vec()).into_owned();
        let body = x.find("<body").map_or(&x[..], |i| &x[i..]);
        let mut tag = false;
        for c in body.chars() {
            match c {
                '<' => tag = true,
                '>' => {
                    tag = false;
                    out.push(' ');
                }
                c if !tag => out.push(c),
                _ => {}
            }
        }
        out.push(' ');
    }
    let all = out.split(|c: char| !c.is_alphanumeric());
    all.filter(|w| !w.is_empty()).map(str::to_owned).collect()
}

/// How many words `some` begins with that `all` has too, in the same order from its beginning.
fn shared(some: &[String], all: &[String]) -> usize {
    some.iter().zip(all).take_while(|(a, b)| a == b).count()
}

fn pages(b: &Book) -> usize {
    b.paginate(&PageSetup::default(), Arc::new(Stub), &|| false)
        .unwrap()
        .len()
}

/// Opens every tenth of `d`: how many of them show words, all of which have to be the whole
/// book's, from its beginning.
fn tenths(name: &str, d: &[u8], open: impl Fn(&[u8]) -> Result<Book, Error>) -> usize {
    let all = words(&open(d).unwrap());
    let mut shown = 0;
    for n in (1..10).map(|t| d.len() * t / 10) {
        let b = match open(&d[..n]) {
            Ok(b) => b,
            Err(e) => {
                let known = matches!(e, Error::Damaged(_) | Error::NoPages);
                assert!(known, "{name} at {n}: {e}");
                continue;
            }
        };
        let some = words(&b);
        let same = shared(&some, &all);
        // The last word may be a piece of one.
        assert!(
            same + 1 >= some.len(),
            "{name} at {n}: {same} of {}, then {:?} for {:?}",
            some.len(),
            some.get(same..(same + 5).min(some.len())),
            all.get(same..(same + 5).min(all.len())),
        );
        if same > 0 {
            shown += 1;
            assert!(pages(&b) > 0);
        }
    }
    shown
}

#[test]
fn kindle_books_keep_the_text_that_came() {
    for name in ["ebook-mobi6.mobi", "ebook-joint.mobi", "ebook-kf8.azw3"] {
        let open = |d: &[u8]| Book::open_mobi(d, &Options::default());
        assert!(tenths(name, &data(name), open) >= 5, "{name}");
    }
}

fn chapter(k: usize) -> String {
    let words: Vec<String> = (0..400).map(|i| format!("w{k}x{i}")).collect();
    format!("<h1>Chapter {k}</h1><p>{}</p>", words.join(" "))
}

/// A Palm database holding `text` in records of 4096 bytes, not compressed, then `rest`.
/// `version` 8 names the records after the first of `rest` as its two indexes.
fn kindle(text: &str, version: u32, rest: &[&[u8]]) -> Vec<u8> {
    let texts: Vec<&[u8]> = text.as_bytes().chunks(4096).collect();
    let mut first = vec![0; 16 + 264];
    let put = |r: &mut Vec<u8>, at: usize, v: u32| r[at..at + 4].copy_from_slice(&v.to_be_bytes());
    first[1] = 1;
    first[8..10].copy_from_slice(&(texts.len() as u16).to_be_bytes());
    first[16..20].copy_from_slice(b"MOBI");
    put(&mut first, 20, 264);
    put(&mut first, 28, 65001);
    put(&mut first, 36, version);
    for at in [108, 192, 244, 248, 252] {
        put(&mut first, at, u32::MAX);
    }
    if version == 8 {
        for (k, at) in [192, 248, 252].into_iter().enumerate() {
            put(&mut first, at, (texts.len() + 1 + k) as u32);
        }
    }
    let records: Vec<&[u8]> = [&first[..]]
        .into_iter()
        .chain(texts)
        .chain(rest.iter().copied())
        .collect();
    let mut out = vec![0; 76];
    out[60..68].copy_from_slice(b"BOOKMOBI");
    out.extend_from_slice(&(records.len() as u16).to_be_bytes());
    let mut at = 78 + 8 * records.len();
    for r in &records {
        out.extend_from_slice(&(at as u32).to_be_bytes());
        out.extend_from_slice(&[0; 4]);
        at += r.len();
    }
    for r in &records {
        out.extend_from_slice(r);
    }
    out
}

#[test]
fn mobi_is_cut_at_any_length() {
    let body: Vec<String> = (0..12).map(chapter).collect();
    let text = format!(
        "<html><body>{}</body></html>",
        body.join("<mbp:pagebreak/>")
    );
    let open = |d: &[u8]| Book::open_mobi(d, &Options::default());
    assert_eq!(tenths("mobi", &kindle(&text, 6, &[b"end"]), open), 9);
}

/// Without its indexes, which come last, a KF8 book's files are found by their beginnings.
#[test]
fn kf8_without_its_indexes() {
    let files: Vec<String> = (0..6)
        .map(|k| {
            format!(
                "<?xml version=\"1.0\"?><html><head><title>t</title></head>\
                 <body class=\"c\"></body></html>{}",
                chapter(k)
            )
        })
        .collect();
    let text = files.concat();
    let style = "p { margin: 0 }";
    let mut fdst = b"FDST\0\0\0\x0c\0\0\0\x02".to_vec();
    let (a, b) = (text.len() as u32, (text.len() + style.len()) as u32);
    for v in [0, a, a, b] {
        fdst.extend_from_slice(&v.to_be_bytes());
    }
    let d = kindle(
        &format!("{text}{style}"),
        8,
        &[&fdst, b"skeletons", b"pieces"],
    );
    let all: Vec<String> = (0..6)
        .flat_map(|k| {
            let own = (0..400).map(move |i| format!("w{k}x{i}"));
            ["Chapter".to_owned(), k.to_string()].into_iter().chain(own)
        })
        .collect();
    let ends = [
        // In the first index, in the table of flows, in the text.
        (d.len() - 10, 6),
        (d.len() - 16 - 20, 6),
        (d.len() / 2, 3),
    ];
    for (n, files) in ends {
        let b = Book::open_mobi(&d[..n], &Options::default()).unwrap();
        let some = words(&b);
        let same = shared(&some, &all);
        assert!(same + 1 >= some.len(), "at {n}: {same} of {}", some.len());
        assert!(same * 6 + 600 > all.len() * files, "at {n}: {same}");
        assert!(b.spine().len() >= files, "at {n}: {}", b.spine().len());
        assert!(pages(&b) > 0);
    }
}

const CONTAINER: &[u8] = b"<container><rootfiles><rootfile full-path=\"b/c.opf\" \
    media-type=\"application/oebps-package+xml\"/></rootfiles></container>";

/// The package file last, as some tools write it, or first.
fn epub(last: bool) -> Vec<u8> {
    let names = ["ten", "one", "two", "a10", "a9"];
    let mut opf =
        String::from("<package version=\"2.0\"><metadata><title>T</title></metadata><manifest>");
    let mut ncx = String::from("<ncx><navMap>");
    for n in names {
        opf.push_str(&format!(
            "<item id=\"{n}\" href=\"{n}.xhtml\" media-type=\"application/xhtml+xml\"/>"
        ));
        ncx.push_str(&format!(
            "<navPoint><navLabel><text>{n}</text></navLabel><content src=\"{n}.xhtml\"/></navPoint>"
        ));
    }
    opf.push_str(
        "<item id=\"ncx\" href=\"toc.ncx\" media-type=\"application/x-dtbncx+xml\"/></manifest>\
         <spine toc=\"ncx\">",
    );
    for n in names {
        opf.push_str(&format!("<itemref idref=\"{n}\"/>"));
    }
    opf.push_str("</spine></package>");
    ncx.push_str("</navMap></ncx>");
    let docs: Vec<(String, String)> = names
        .iter()
        .enumerate()
        .map(|(k, n)| {
            let x = format!("<html><body>{}</body></html>", chapter(k));
            (format!("b/{n}.xhtml"), x)
        })
        .collect();
    let mut files: Vec<(&str, &[u8])> = vec![
        ("mimetype", b"application/epub+zip"),
        ("META-INF/container.xml", CONTAINER),
        ("b/toc.ncx", ncx.as_bytes()),
    ];
    if !last {
        files.push(("b/c.opf", opf.as_bytes()));
    }
    files.extend(docs.iter().map(|(n, x)| (n.as_str(), x.as_bytes())));
    if last {
        files.push(("b/c.opf", opf.as_bytes()));
    }
    common::zip(&files)
}

#[test]
fn epub_is_cut_at_any_length() {
    let open = |d: &[u8]| Book::open(d.to_vec(), &Options::default());
    for last in [false, true] {
        assert_eq!(tenths("epub", &epub(last), open), 9);
    }
    // The contents name the chapters that came, and no others.
    let d = epub(false);
    let b = open(&d[..d.len() / 2]).unwrap();
    let toc: Vec<&str> = b.toc().iter().map(|t| t.title.as_str()).collect();
    assert_eq!(toc.len(), b.spine().len());
    assert_eq!(toc[..2], ["ten", "one"]);
    // Nothing but the wrapping.
    assert!(matches!(
        open(&d[..150]),
        Err(Error::NoPages | Error::NotEpub)
    ));
}
