use super::*;

/// 一条记录。
fn rec(kind: u16, body: &[u8]) -> Vec<u8> {
    let mut v = kind.to_le_bytes().to_vec();
    v.extend((body.len() as u16).to_le_bytes());
    v.extend(body);
    v
}

/// 几段字节接起来。
macro_rules! b {
    ($($x:expr),* $(,)?) => {{
        let mut v: Vec<u8> = Vec::new();
        $(v.extend(&$x[..]);)*
        v
    }};
}

fn w(v: u16) -> [u8; 2] {
    v.to_le_bytes()
}

fn d(v: u32) -> [u8; 4] {
    v.to_le_bytes()
}

fn f(v: f64) -> [u8; 8] {
    v.to_le_bytes()
}

fn made(name: &str, b: Vec<u8>) -> Book {
    let source = Arc::new(Source::from_vec(name, b.clone()));
    assert!(sniff(&b));
    book(&source, &b).unwrap()
}

/// 一格显示成什么。
fn at(book: &Book, tab: usize, row: u32, col: u32) -> String {
    let Some(c) = cell(book, tab, row, col) else {
        return String::new();
    };
    match &c.value {
        Value::Text(t) => t.text.to_string(),
        Value::Number(v) => v.to_string(),
        Value::Error(e) => e.to_string(),
        Value::Formula(f) => format!("?{}", f.text),
        Value::Blank => "_".into(),
        Value::Bool(b) => b.to_string(),
    }
}

fn cell(book: &Book, tab: usize, row: u32, col: u32) -> Option<&Cell> {
    let r = book.tabs[tab].rows.iter().find(|r| r.n == row)?;
    r.cells.iter().find(|c| c.col == col)
}

fn style(book: &Book, tab: usize, row: u32, col: u32) -> &Style {
    let c = cell(book, tab, row, col).unwrap();
    &book.styles[c.style as usize]
}

fn formula(book: &Book, tab: usize, row: u32, col: u32) -> String {
    (book.tabs[tab].formulas.iter())
        .find(|f| f.at == (row, col))
        .map(|f| f.text.to_string())
        .unwrap_or_default()
}

/// 1-2-3 第 2 版的一格：格式、列、行。
fn old(code: u8, col: u16, row: u16) -> Vec<u8> {
    b!([code], w(col), w(row))
}

#[test]
fn release_two() {
    let sum = b!(
        [2],
        w(0x8000 | (0x4000 - 1) & 0x3FFF),
        w(0x8000 | (0x4000 - 2) & 0x3FFF),
        w(0x8000 | (0x4000 - 1) & 0x3FFF),
        w(0x8000 | (0x4000 - 1) & 0x3FFF),
        [0x50, 1, 5],
        w(2),
        [0x0B, 3],
    );
    let find = b!([6], b"b\0", [6], b"abc\0", [5], w(0), [0x4C, 3]);
    let book = made(
        "a.wk1",
        b!(
            rec(0, &w(0x0406)),
            rec(0x07, &b!([0; 4], [0x71, 0], w(9), [0; 20])),
            rec(0x08, &b!(w(1), [20])),
            rec(0x0F, &b!(old(0xFF, 0, 0), b"'Name\0")),
            rec(0x0F, &b!(old(0xFF, 1, 0), b"\"Caf\x82\0")),
            rec(0x0F, &b!(old(0xFF, 2, 0), b"|::\0")),
            rec(0x0D, &b!(old(0xFF, 0, 1), w(40))),
            rec(0x0E, &b!(old(0x22, 0, 2), f(2.5))),
            rec(
                0x10,
                &b!(old(0x02, 1, 3), f(85.0), w(sum.len() as u16), sum)
            ),
            rec(
                0x10,
                &b!(old(0xFF, 1, 4), f(f64::NAN), w(find.len() as u16), find)
            ),
            rec(0x33, &b!(old(0xFF, 1, 4), b"yes\0")),
            rec(0x0E, &b!(old(0xF9, 0, 5), f(34_000.0))),
            rec(1, &[]),
        ),
    );
    assert_eq!(at(&book, 0, 0, 0), "Name");
    assert_eq!(at(&book, 0, 0, 1), "Café");
    assert!(style(&book, 0, 0, 1).across == Across::Right);
    assert_eq!(at(&book, 0, 0, 2), "");
    assert_eq!(at(&book, 0, 1, 0), "40");
    assert_eq!(
        &*style(&book, 0, 2, 0).code,
        "\"$\"#,##0.00_);(\"$\"#,##0.00)"
    );
    assert_eq!(at(&book, 0, 3, 1), "85");
    assert_eq!(formula(&book, 0, 3, 1), "SUM(A2:A3)*2");
    assert_eq!(&*style(&book, 0, 3, 1).code, "0.00");
    assert_eq!(at(&book, 0, 4, 1), "yes");
    assert_eq!(formula(&book, 0, 4, 1), "(FIND(\"b\",\"abc\",1)-1)");
    assert_eq!(&*style(&book, 0, 5, 0).code, "mm/dd/yy");
    let t = &book.tabs[0];
    assert_eq!(t.name, "a");
    assert!((t.xs[2] - t.xs[1] - 145.5).abs() < 0.01);
    assert!(book.torn.is_empty());
}

/// 位置写成一个字节的列、表，两个字节的行，后面是样子。
fn new(col: u8, sheet: u8, row: u16, look: u16) -> Vec<u8> {
    b!([col, sheet], w(row), w(look))
}

#[test]
fn quattro_for_windows() {
    let mut font = b!(w(14), w(1), b"Times New Roman");
    font.resize(36, 0);
    // 样子：两位小数加千分号，居中，黄底红字，第一种字体，上边一条线。
    let looks = [0x52, 2, 0x93, 0x41, 1, 0b0100, 0, 0, 0, 0, 0, 0];
    // =B!A1+A1，引用列在记号后面。
    let tokens = [1, 1, 9, 3];
    let refs = b!(w(0), [0, 1], w(0), w(0), [0, 0], w(0xE000));
    let long = (tokens.len() + refs.len()) as u16;
    let sum = b!(w(8), w(long), w(tokens.len() as u16), tokens, refs);
    let book = made(
        "a.wb2",
        b!(
            rec(0, &w(0x1002)),
            rec(0xCF, &font),
            rec(0xCE, &looks),
            rec(0xCA, &[0]),
            rec(0xCC, b"Year 1\0"),
            rec(0xD8, &b!(w(0), w(0x8000 | 2000))),
            rec(0x0E, &b!(new(0, 0, 0, 1 << 3), f(1234.5))),
            rec(0x0F, &b!(new(1, 0, 0, 0), b"'text\0")),
            rec(0x10, &b!(new(0, 0, 1, 0), f(1235.5), sum)),
            rec(0xCB, &[]),
            rec(0xCA, &[1]),
            rec(0xCC, b"Second\0"),
            rec(0x0D, &b!(new(0, 1, 0, 0), w(1))),
            rec(0xCB, &[]),
            rec(1, &[]),
        ),
    );
    assert_eq!(book.tabs.len(), 2);
    assert_eq!(book.tabs[0].name, "Year 1");
    let s = style(&book, 0, 0, 0);
    assert_eq!(&*s.code, "#,##0.00_);(#,##0.00)");
    assert!(s.across == Across::Center && s.face.bold);
    assert_eq!(&*s.face.name, "Times New Roman");
    assert_eq!(s.face.size, 14.0);
    assert_eq!(s.face.color, [255, 0, 0, 255]);
    assert!(s.edges[1].is_some() && s.edges[0].is_none());
    assert_eq!(formula(&book, 0, 1, 0), "Second!$A$1+A2");
    let t = &book.tabs[0];
    assert!((t.xs[1] - t.xs[0] - 100.0).abs() < 0.01);
    assert_eq!(at(&book, 1, 0, 0), "1");
}

#[test]
fn works() {
    let mut font = b!([1, 0], b"Arial");
    font.resize(28, 0);
    font.extend(b!(w(0x20), w(24)));
    let short = (12.5f64.to_bits() >> 32) as u32 & !3;
    let book = made(
        "a.wks",
        b!(
            rec(0xFF, &w(0x0404)),
            rec(0x5456, &font),
            // 三位小数的百分数，靠右。
            rec(0x545A, &b!([0x63, 0x0C], w(0x0001), w(0), w(0), w(0))),
            rec(0x545B, &b!(new(0, 0, 0, 0), d(short))),
            rec(0x545B, &b!(new(1, 0, 0, 9), d(300 << 2 | 3))),
            rec(0x0F, &b!(new(0, 0, 1, 0), b"\"right\0")),
            rec(1, &[]),
        ),
    );
    assert_eq!(at(&book, 0, 0, 0), "12.5");
    assert_eq!(at(&book, 0, 0, 1), "3");
    let s = style(&book, 0, 0, 0);
    assert_eq!(&*s.code, "0.000%");
    assert!(s.across == Across::Right && s.edges[0].is_some());
    assert!(s.face.bold && s.face.size == 12.0);
    assert_eq!(at(&book, 0, 1, 0), "right");
}

/// Works 的数据库：字段名摆在第一行，报表里的不算。
#[test]
fn works_databases() {
    let field = |name: &[u8], col: u16| {
        let mut own = name.to_vec();
        own.resize(16, 0);
        rec(0x0B, &b!(own, w(col), w(0), w(col), w(0xFFF)))
    };
    let dos = b!(
        rec(0x5420, &w(0)),
        field(b"name", 0),
        field(b"date\0te:", 1),
        rec(0x5417, &[]),
        rec(0x0F, &b!(old(0xF1, 0, 0), b"'report\0")),
        rec(0x5418, &[]),
        rec(0x0F, &b!(old(0xF1, 0, 0), b"'toto\0")),
        rec(0x0D, &b!(old(0xF2, 1, 0), w(1462))),
        rec(0x5402, &[0xC1, 0]),
        rec(1, &[]),
    );
    let windows = b!(
        rec(0x54FF, &w(0)),
        rec(0x545A, &[6, 2, 0, 0, 0, 0, 0, 0x20, 0, 0]),
        field(b"name", 0),
        field(b"date", 1),
        // 十三个字宽。
        rec(0x08, &[1, 0, 13]),
        rec(0x546B, &b!(w(1), w(2070))),
        rec(0x0F, &b!(new(0, 0, 0, 9), b"toto\0")),
        rec(0x545B, &b!(new(1, 0, 0, 0), d(0x4096_D800))),
        rec(1, &[]),
    );
    for (b, code) in [(dos, "m/d/yy"), (windows, "m/d/yyyy")] {
        let book = made("a.wdb", b);
        assert_eq!(at(&book, 0, 0, 0), "name");
        assert_eq!(at(&book, 0, 0, 1), "date");
        assert_eq!(at(&book, 0, 1, 0), "toto");
        assert_eq!(at(&book, 0, 1, 1), "1462");
        assert_eq!(&*style(&book, 0, 1, 1).code, code);
        assert!(style(&book, 0, 0, 0).face.bold);
        let tab = &book.tabs[0];
        assert_eq!((tab.frozen, tab.rows.len()), ((1, 0), 2));
        if code == "m/d/yyyy" {
            let date = tab.columns.iter().find(|c| c.first == 1);
            assert_eq!(date.and_then(|c| c.width), Some(103.5));
        }
    }
}

/// 第 3 版起的一格：行、表、列。
fn three(row: u16, sheet: u8, col: u8) -> Vec<u8> {
    b!(w(row), [sheet, col])
}

/// 十个字节的数。
fn long(v: f64) -> [u8; 10] {
    let bits = v.to_bits();
    let e = ((bits >> 52) & 0x7FF) as u16 + 16_383 - 1023;
    let m = 1 << 63 | (bits & ((1 << 52) - 1)) << 11;
    let mut out = [0; 10];
    out[..8].copy_from_slice(&u64::to_le_bytes(m));
    out[8..].copy_from_slice(&w(e | if v < 0.0 { 0x8000 } else { 0 }));
    out
}

#[test]
fn release_three_and_after() {
    // 97 以后的一棵树：每个数四个字节。
    let node = |n: u32| rec(0x800, &d(n));
    let tree = |sizes: &[u32]| {
        let all: Vec<u8> = sizes.iter().flat_map(|n| d(*n)).collect();
        rec(0x804, &b!(w(0), w(sizes.len() as u16), all))
    };
    let mut head = b!(w(0x1005), [0; 14], [1]);
    head.resize(26, 0);
    let mut look = b!(w(0x0FD2), w(7), [0; 6]);
    look.extend(b!(
        w(426),
        w(129),
        w(0),
        w(3),
        w(3),
        [3, 1],
        w(0),
        w(0),
        w(50),
        [2]
    ));
    let name = b!(w(0x0FDC), w(7), [0; 6], b"Courier\0");
    let sum = b!(
        [1, 3],
        three(0, 0, 0),
        [1, 0],
        three(0, 1, 0),
        [0x0F, 5],
        d(5 << 6 | 0x11),
        [0x11, 3]
    );
    let book = made(
        "a.123",
        b!(
            rec(0, &head),
            rec(0x23, &b!(w(0x36B0), w(1), b"Data\0")),
            rec(
                0x16,
                &b!(three(0, 0, 1), b"^a\x05\xC0\x14\x4E\x2D\x01\x8E\0")
            ),
            rec(0x25, &b!(three(0, 0, 0), d(125 << 6 | 0x11))),
            rec(0x18, &b!(three(1, 0, 0), w(7 << 4 | 2 << 1 | 1))),
            rec(0x28, &b!(three(2, 0, 0), f(6.0), sum)),
            rec(0x27, &b!(three(0, 1, 0), f(-3.0))),
            rec(0x26, &b!(three(0, 0, 0), b"'note\0")),
            rec(0x1B, &look),
            rec(0x1B, &name),
            // 第一张表的 B 列到第 10 行为止用第 7 种样子；第二张用登记过的同一段。
            rec(0x284, &[]),
            tree(&[8192, 256, 2]),
            node(1),
            node(1),
            node(8192),
            rec(0x801, &[]),
            rec(0x802, &w(1)),
            node(1),
            node(10),
            rec(0x801, &w(7)),
            node(8182),
            rec(0x801, &[]),
            node(254),
            node(8192),
            rec(0x801, &[]),
            rec(0x284, &[]),
            rec(0x295, &[]),
            tree(&[256, 2]),
            node(2),
            node(1),
            rec(0x801, &b!(w(0), w(1), d(1740))),
            node(255),
            rec(0x801, &[]),
            rec(0x295, &[]),
            rec(1, &[]),
        ),
    );
    assert_eq!(at(&book, 0, 0, 0), "12.5");
    assert_eq!(at(&book, 0, 0, 1), "aА中Ä");
    assert_eq!(at(&book, 0, 1, 0), "0.35");
    assert_eq!(formula(&book, 0, 2, 0), "A1+Data!$A$1*0.5");
    assert_eq!(book.tabs[1].name, "Data");
    assert_eq!(at(&book, 1, 0, 0), "-3");
    assert_eq!(book.tabs[0].notes[0].text, "note");
    let s = style(&book, 0, 0, 1);
    assert_eq!(&*s.face.name, "Courier");
    assert!(s.face.bold && s.face.italic && s.face.size == 16.0);
    assert_eq!(s.face.color, [255, 0, 0, 255]);
    assert!(matches!(s.fill, Some(Fill::Solid([255, 255, 0, 255]))));
    assert!(s.across == Across::Center && s.down == Down::Top);
    assert!(!style(&book, 0, 0, 0).face.bold);
    let t = &book.tabs[0];
    assert!((t.xs[1] - t.xs[0] - 100.5).abs() < 0.1, "{}", t.xs[1]);
    assert!(book.torn.is_empty(), "{:?}", book.torn);
}

#[test]
fn long_numbers_and_strings_of_formulas() {
    let mut head = b!(w(0x1000), [0; 14], [1]);
    head.resize(26, 0);
    let mut none = long(1.0);
    none[8..].copy_from_slice(&[0xFF; 2]);
    let mut text = none;
    none[7] = 0xD0;
    text[7] = 0xE0;
    let book = made(
        "a.wk3",
        b!(
            rec(0, &head),
            rec(0x07, &b!([0, 0, 0, 0], [0, 30])),
            // 第一行：第一格两位小数，后面三格百分数。
            rec(0x13, &b!([0, 0], w(0), d(0x02), d(0x8000_0031), [2])),
            rec(0x17, &b!(three(0, 0, 0), long(-0.125))),
            rec(0x17, &b!(three(0, 0, 2), long(1024.0))),
            rec(0x19, &b!(three(1, 0, 0), none, [0x1F, 3])),
            rec(0x19, &b!(three(2, 0, 0), text, [6], b"x\0", [3])),
            rec(0x1A, &b!(three(2, 0, 0), b"x\0")),
            rec(
                0x19,
                &b!(
                    three(3, 0, 0),
                    long(4.0),
                    [0,],
                    long(8.0),
                    [5],
                    w(4),
                    [0x12, 3]
                )
            ),
            rec(1, &[]),
        ),
    );
    assert_eq!(at(&book, 0, 0, 0), "-0.125");
    assert_eq!(&*style(&book, 0, 0, 0).code, "0.00");
    assert_eq!(at(&book, 0, 0, 2), "1024");
    assert_eq!(&*style(&book, 0, 0, 2).code, "0.0%");
    assert_eq!(at(&book, 0, 1, 0), "#N/A");
    assert_eq!(at(&book, 0, 2, 0), "x");
    assert_eq!(formula(&book, 0, 3, 0), "8/2");
}

/// Quattro Pro 9 的一段字。
fn word(s: &[u8]) -> Vec<u8> {
    b!(w(s.len() as u16), [0], s)
}

#[test]
fn quattro_nine() {
    let look = |font: u16, code: u16, flags: u16| {
        b!(
            w(font),
            w(code),
            w(flags),
            w(0),
            w(0),
            w(4),
            [0],
            w(0),
            [1, 0, 0, 0, 0],
            [3; 5],
            [9, 3],
            [1],
            [0],
            [0]
        )
    };
    let tokens = [1, 5, 2, 0, 0x0B, 3];
    let refs = b!(w(0), w(0), w(0), w(0xFFFF), w(0xE000));
    let long = (tokens.len() + refs.len()) as u16;
    let one = b!(w(long), w(tokens.len() as u16), tokens, refs);
    let big = b!(w(5), [0], b"value");
    let words = b!(d(3), [0; 8], word(b"first"), word(b"second"), big);
    let mut long_words = w(0x8407).to_vec();
    long_words.extend(d(words.len() as u32));
    long_words.extend(words);
    let book = made(
        "a.qpw",
        b!(
            rec(1, &b!(b"QPW9", w(0), w(528), w(1), w(0), w(0))),
            rec(0x06, &b!(w(1), word(b"Garamond"))),
            rec(
                0x07,
                &b!(w(1), w(0), w(0), w(0), w(12), w(0), w(1), w(1), w(700))
            ),
            // 带千分号的两位小数，靠右。
            rec(0x0A, &b!(d(1), look(1, 3 << 5 | 2, 3))),
            long_words,
            rec(0x408, &b!(w(1), w(0), d(0), d(0), one)),
            rec(0x601, &b!(w(0), [0; 16], word(b"Budget"))),
            rec(0x632, &w(1440)),
            rec(0x636, &b!(d(0), d(0), w(2880))),
            rec(0xA01, &b!(w(0), d(0), d(8))),
            // 三个连着的字，一段每次加五的数，一个带样子的数，一条公式。
            rec(
                0xC01,
                &b!(
                    d(0),
                    d(8),
                    [0x67],
                    w(3),
                    d(1),
                    d(1),
                    [0x63],
                    w(3),
                    w(10),
                    w((-5i16) as u16),
                    [0x85],
                    w(1),
                    f(1234.5),
                    [8],
                    f(2469.0),
                    w(0),
                    d(1)
                )
            ),
            rec(0xA02, &[]),
            rec(0x61D, &b!(d(0), d(1), d(9), d(9))),
            rec(0x602, &[]),
            rec(2, &[]),
        ),
    );
    let all: Vec<String> = (0..8).map(|r| at(&book, 0, r, 0)).collect();
    assert_eq!(
        all,
        ["first", "second", "value", "10", "5", "0", "1234.5", "2469"]
    );
    assert_eq!(formula(&book, 0, 7, 0), "A7*2");
    let s = style(&book, 0, 6, 0);
    assert_eq!(&*s.code, "#,##0.00");
    assert_eq!(&*s.face.name, "Garamond");
    assert!(s.face.bold && s.face.italic && s.face.underline && s.face.size == 12.0);
    assert!(matches!(s.fill, Some(Fill::Solid([255, 255, 0, 255]))));
    assert!(s.edges[0].is_some() && s.across == Across::Right);
    let t = &book.tabs[0];
    assert_eq!(t.name, "Budget");
    assert_eq!([t.xs[1] - t.xs[0], t.xs[2] - t.xs[1]], [144.0, 72.0]);
    assert_eq!(
        t.merges[0],
        Area {
            r0: 9,
            c0: 0,
            r1: 9,
            c1: 1
        }
    );
}

/// 写坏了的不能崩，也不能占满内存。
#[test]
fn broken_files_are_harmless() {
    let mut all: Vec<Vec<u8>> = Vec::new();
    for (bof, kinds) in [
        (
            rec(0, &w(0x0406)),
            &[0x07u16, 0x08, 0x0D, 0x0E, 0x0F, 0x10, 0x33, 0x64][..],
        ),
        (rec(0, &w(0x5121)), &[0x0D, 0x0F, 0x10, 0x33]),
        (
            rec(0, &w(0x1002)),
            &[0xCA, 0xCC, 0xCE, 0xCF, 0xD8, 0x105, 0x0F, 0x10, 0x33, 0xE6],
        ),
        (
            rec(0xFF, &w(0x0404)),
            &[0x545A, 0x5456, 0x545B, 0x546B, 0x0F, 0x10],
        ),
        (
            rec(0, &b!(w(0x1005), [0; 24])),
            &[
                0x13, 0x16, 0x1B, 0x28, 0x284, 0x804, 0x800, 0x801, 0x802, 0x803, 0x295,
            ],
        ),
        (
            rec(1, &b!(b"QPW9", w(0), w(528), [0; 6])),
            &[
                0x06, 0x07, 0x08, 0x0A, 0x407, 0x408, 0x601, 0xA01, 0xC01, 0xC02, 0x636,
            ],
        ),
    ] {
        for fill in [0u8, 1, 3, 0x7F, 0x80, 0xFF] {
            for long in [0usize, 1, 5, 9, 40, 200] {
                let mut b = bof.clone();
                for k in kinds {
                    b.extend(rec(*k, &vec![fill; long]));
                }
                all.push(b);
            }
        }
    }
    for b in all {
        let source = Arc::new(Source::from_vec("x", b.clone()));
        let _ = book(&source, &b);
    }
}

#[test]
fn locked_files_say_so() {
    let b = b!(rec(0, &w(0x1002)), rec(0x4B, &[7; 20]), [9; 40]);
    let source = Arc::new(Source::from_vec("a.wb2", b.clone()));
    let e = book(&source, &b).err().unwrap();
    assert!(e.to_string().contains("文件受密码保护"), "{e}");
}
