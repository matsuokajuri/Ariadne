use super::*;

const PAPER: &[u8] = include_bytes!("paper.caj");

#[test]
fn a_paper() {
    let s = crate::open(Arc::new(Source::from_vec("a.caj", PAPER.to_vec()))).unwrap();
    assert_eq!(s.page_count(), 6);
    let list = s.contents().unwrap();
    let names: Vec<_> = list
        .iter()
        .map(|c| (c.title.chars().count(), c.depth, c.page))
        .collect();
    assert_eq!(names.len(), 4, "{names:?}");
    assert_eq!((names[1].1, names[3].1), (1, 0));
    assert_eq!(names[3].2, Some(4));
}

#[test]
fn other_kinds_are_told() {
    for b in [&b"HN\0\0"[..], b"KDH 2.00", b"\xC8\0\0\0"] {
        let e = crate::open(Arc::new(Source::from_vec("a.caj", b.to_vec())));
        assert!(e.is_err());
    }
    // 本来就是 PDF 的，直接打开。
    let whole = mend(PAPER).unwrap();
    let s = crate::open(Arc::new(Source::from_vec("a.caj", whole))).unwrap();
    assert_eq!(s.page_count(), 6);
}

#[test]
fn torn_papers() {
    for n in (0..PAPER.len()).step_by(7) {
        let _ = mend(&PAPER[..n]);
        let mut v = PAPER.to_vec();
        v[n] ^= 0x1F;
        let _ = mend(&v);
    }
}
