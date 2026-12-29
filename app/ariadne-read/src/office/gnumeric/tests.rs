use super::super::grid::{Fill, Value};
use super::super::xlsx;
use super::*;

const SHEET: &str = include_str!("sample.xml");

fn packed(s: &str) -> Vec<u8> {
    use std::io::Write;
    let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    z.write_all(s.as_bytes()).unwrap();
    z.finish().unwrap()
}

#[test]
fn a_whole_book() {
    let b = packed(SHEET);
    assert!(sniff(&b) && sniff(SHEET.as_bytes()));
    let book = xlsx::read(convert(&b).unwrap()).unwrap();
    assert_eq!(book.tabs.len(), 1);
    assert_eq!(book.hidden.len(), 1);
    let t = &book.tabs[0];
    let cell = |r: u32, c: u32| {
        let row = t.rows.iter().find(|x| x.n == r).unwrap();
        row.cells.iter().find(|x| x.col == c).unwrap()
    };
    assert!(matches!(&cell(0, 0).value, Value::Text(t) if &*t.text == "Title"));
    let s = &book.styles[cell(0, 0).style as usize];
    assert!(s.face.bold && s.face.size == 14.0 && &*s.face.name == "Serif");
    assert!(matches!(s.fill, Some(Fill::Solid([255, 255, 0, 255]))));
    assert!(s.edges[3].is_some());
    assert_eq!(&*book.styles[cell(1, 1).style as usize].code, "0.00");
    // 用同一条公式的第二格，自己那一行的。
    let written: Vec<_> = t
        .formulas
        .iter()
        .map(|f| (f.at, &*f.text, f.home))
        .collect();
    assert_eq!(
        written,
        [((1, 2), "B2*2", (1, 2)), ((2, 2), "B2*2", (1, 2))]
    );
    assert!(matches!(cell(2, 2).value, Value::Formula(_)));
    assert_eq!(t.merges.len(), 1);
    assert_eq!(t.frozen, (1, 0));
    assert!(t.notes[0].text.starts_with("me") && t.notes[0].text.ends_with("look"));
    assert_eq!(t.things.len(), 1);
    assert!((t.xs[1] - 100.0).abs() < 0.01);
    assert!(book.torn.is_empty(), "{:?}", book.torn);
}
