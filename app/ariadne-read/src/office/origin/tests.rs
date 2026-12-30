use super::*;

/// 一块：长度、换行、内容、换行。
fn block(out: &mut Vec<u8>, b: &[u8]) {
    out.extend((b.len() as u32).to_le_bytes());
    out.push(b'\n');
    if !b.is_empty() {
        out.extend(b);
        out.push(b'\n');
    }
}

/// 一段定长的说明，几处写上东西。
fn head(len: usize, put: &[(usize, &[u8])]) -> Vec<u8> {
    let mut b = vec![0; len];
    for (at, v) in put {
        b[*at..at + v.len()].copy_from_slice(v);
    }
    b
}

fn halves(v: &[u16]) -> Vec<u8> {
    v.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn reals(v: &[f64]) -> Vec<u8> {
    v.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn set(out: &mut Vec<u8>, name: &str, kind: u16, size: u8, data: &[u8]) {
    let h = head(
        0x7B,
        &[
            (0x16, &kind.to_le_bytes()),
            (0x3D, &[size]),
            (0x58, name.as_bytes()),
        ],
    );
    block(out, &h);
    block(out, data);
    block(out, b"");
}

/// 一条曲线，或者工作表的一列。
fn curve(out: &mut Vec<u8>, put: &[(usize, &[u8])], more: &[u8]) {
    block(out, &head(0x1E7, put));
    block(out, more);
}

fn mark(out: &mut Vec<u8>, name: &str, area: [u16; 4], text: &str) {
    let h = head(0x70, &[(3, &halves(&area)), (0x46, name.as_bytes())]);
    block(out, &h);
    block(out, &head(8, &[(4, &[14])]));
    block(out, text.as_bytes());
    block(out, b"");
}

fn window(name: &str, title: &str) -> Vec<u8> {
    let page = halves(&[7920, 6120]);
    let dots = halves(&[720, 720]);
    head(
        0xE0,
        &[
            (2, name.as_bytes()),
            (0x23, &page),
            (0x57, &dots),
            (0xC3, title.as_bytes()),
        ],
    )
}

const NONE: f64 = -1.234_567_89E-300;

fn project() -> Vec<u8> {
    let mut o = b"CPYA 4.2673 552#\n".to_vec();
    block(&mut o, &head(0x23, &[(0x1B, &7.0f64.to_le_bytes())]));
    block(&mut o, b"");
    let day = 2_440_587.0 + 10_957.0;
    set(
        &mut o,
        "Data1_A",
        0x6001,
        8,
        &reals(&[day, day + 1.0, day + 2.0]),
    );
    set(&mut o, "Data1_B", 0x6001, 8, &reals(&[1.0, NONE, 100.0]));
    // 数字和文字混着的一列。
    let mut mixed = Vec::new();
    mixed.extend([0, 0]);
    mixed.extend(0.5f64.to_le_bytes());
    mixed.extend(b"\x01\0ab\0\0\0\0\0\0");
    set(&mut o, "Data1_C", 0x6121, 10, &mixed);
    let six: Vec<u8> = (1..=6i16).flat_map(i16::to_le_bytes).collect();
    set(&mut o, "MBook", 0x6803, 2, &six);
    set(&mut o, "F1", 0x6081, 8, b"sin(x)\0\0");
    block(&mut o, b"");

    // 工作表：三列，先后和数据里的不一样。
    block(&mut o, &window("Data1", "Growth@${more"));
    block(&mut o, &head(0x100, &[]));
    block(&mut o, b"");
    curve(
        &mut o,
        &[(4, &[1]), (0x11, &[3]), (0x1E, &[3, 0x80 + 9])],
        b"Day\0",
    );
    curve(&mut o, &[(4, &[3]), (0x11, &[2])], b"");
    curve(
        &mut o,
        &[(4, &[2]), (0x11, &[0]), (0x1E, &[0, 5]), (0x4A, &[120])],
        b"\\g(D) Mass\r\nm\\+(2)\r\nfirst\r\nrun\0",
    );
    for _ in 0..5 {
        block(&mut o, b"");
    }
    block(&mut o, b"");
    // 矩阵：两行三列。
    block(&mut o, &window("MBook", ""));
    block(&mut o, &head(0x100, &[(0x2B, &[3])]));
    for _ in 0..6 {
        block(&mut o, b"");
    }
    block(&mut o, b"");
    // 图：一条线，带误差，对数的竖轴。
    block(&mut o, &window("Graph1", ""));
    let area = halves(&[1000, 500, 6000, 5000]);
    let (x, y) = (reals(&[day, day + 2.0, 1.0]), reals(&[1.0, 1000.0, 1.0]));
    let layer = head(
        0x110,
        &[(0x0F, &x), (0x3A, &y), (0x63, &[1]), (0x71, &area)],
    );
    block(&mut o, &layer);
    mark(&mut o, "XB", [0; 4], "%(?X)");
    mark(&mut o, "YL", [0; 4], "\\i(%(?Y))");
    // 一组：里面的图例照样读得到。
    block(&mut o, &head(0x70, &[]));
    block(&mut o, &[0; 10]);
    o.extend([4, 0, 0, 0, b'\n']);
    mark(&mut o, "Legend", [0; 4], "\\l(1) Own %(1)");
    block(&mut o, b"");
    block(&mut o, b"");
    mark(&mut o, "Text", [2000, 1000, 3000, 1500], "Peak");
    block(&mut o, b"");
    let line = [
        (4, &[2u8][..]),
        (0x11, &[1]),
        (0x15, &[0xE8, 3]),
        (0x17, &[2]),
        (0x23, &[1]),
        (0x4C, &[202]),
        (0x16A, &[1, 0, 0, 0]),
    ];
    curve(&mut o, &line, b"");
    curve(&mut o, &[(4, &[3]), (0x4C, &[231])], b"");
    curve(&mut o, &[(4, &[2]), (0x4C, &[243])], b"");
    for _ in 0..5 {
        block(&mut o, b"");
    }
    // 图层到此为止，窗口也到此为止。
    block(&mut o, b"");
    block(&mut o, b"");

    o.extend(b"P1\n");
    o.extend(1.0f64.to_le_bytes());
    o.extend(b"\n\0\n");
    block(&mut o, b"");
    // 一篇笔记，一段结果日志。
    let size: Vec<u8> = [0u32, 0, 9, 9]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    block(&mut o, &head(0x40, &[(0, &size)]));
    block(&mut o, b"Notes\0");
    block(&mut o, b"one\r\ntwo\0");
    block(&mut o, &head(0x40, &[]));
    block(&mut o, b"ResultsLog\0");
    block(&mut o, b"fit\0");
    block(&mut o, b"");
    // 目录：一个文件夹，一个窗口。
    block(&mut o, &[0; 4]);
    block(&mut o, &[0; 16]);
    block(&mut o, &[0; 0x20]);
    block(&mut o, b"");
    block(&mut o, b"UNTITLED\0");
    o.extend([0, 0, 0, 0, b'\n']);
    block(&mut o, &[1, 0, 0, 0]);
    block(&mut o, b"");
    block(&mut o, &[0; 8]);
    block(&mut o, b"");
    block(&mut o, &[0; 4]);
    block(&mut o, b"");
    block(&mut o, &[0, 16, 0, 0, 2, 0, 0, 0]);
    o
}

#[test]
fn a_project() {
    let b = project();
    let f = file::read(&b);
    assert!(!f.torn);
    assert_eq!((f.sets.len(), f.windows.len(), f.notes.len()), (5, 3, 2));
    assert_eq!(f.enclosed, 2);
    assert_eq!(f.windows[2].layers[0].marks.len(), 4);

    let p = convert(&b).unwrap();
    let read = |n: &str| String::from_utf8(p.read(n).unwrap()).unwrap();
    let book = read(BOOK);
    let names: Vec<&str> = (book.split("<sheet name=\"").skip(1))
        .map(|s| s.split('"').next().unwrap())
        .collect();
    assert_eq!(names.len(), 5);
    assert!(names[0].starts_with("Data1") && names[0].contains("Growth"));
    assert_eq!(names[1..5], ["MBook", "Graph1", "Notes", "结果日志"][..]);

    let one = read("xl/worksheets/sheet1.xml");
    let cell = |at: &str| -> Option<String> {
        let from = one.split_once(&format!("<c r=\"{at}\""))?.1;
        Some(from.split_once("<v>")?.1.split("</v>").next()?.to_owned())
    };
    let has = |at: &str, v: &str| assert_eq!(cell(at).as_deref(), Some(v), "{at}");
    has("A1", "A(X)");
    has("A2", "Day");
    has("B1", "C(yEr\u{b1})");
    has("C1", "B(Y)");
    has("C2", "\u{394} Mass");
    has("C3", "m\u{b2}");
    // 说明占四行；2000 年 1 月 1 日是第 36526 天。
    has("A5", "36526");
    has("C5", "1");
    assert!(!one.contains("r=\"C6\""));
    has("B6", "ab");
    assert!(read("xl/styles.xml").contains("formatCode=\"0.00\""));
    let grid = read("xl/worksheets/sheet2.xml");
    assert!(grid.contains("<c r=\"C2\"><v>6</v></c>"), "{grid}");

    let chart = read("xl/charts/chart1.xml");
    for w in [
        "scatterChart",
        "<logBase val=\"10\"/>",
        "<max val=\"36528\"/>",
        "Own \u{394} Mass",
        "<t>Day</t>",
        "FF0000",
        "circle",
        "errBars",
        "!$C$5:$C$7</f>",
        "<w val=\"0.63131\"/>",
    ] {
        assert!(chart.contains(w), "{w}: {chart}");
    }
    assert!(read("xl/drawings/drawing3.xml").contains("<t>Peak</t>"));
    assert_eq!(p.lacks.len(), 2, "{:?}", p.lacks);
}

#[test]
fn a_project_is_shown() {
    let source = std::sync::Arc::new(specular_core::Source::from_vec("a.opj", project()));
    let s = crate::open(source).unwrap();
    assert_eq!(s.page_count(), 5);
}

#[test]
fn damage_and_the_new_kind() {
    let b = project();
    for n in (0..b.len()).step_by(97) {
        let _ = convert(&b[..n]);
    }
    let cut = convert(&b[..b.len() / 2]).unwrap();
    assert_eq!(cut.skipped, 1);
    let e = convert(b"CPYUA 4.3380 159#\n").err().unwrap();
    assert!(e.to_string().contains("OPJU"), "{e}");
}

#[test]
fn words_in_words() {
    let own = |w: &str| format!("<{w}>");
    assert_eq!(
        plain("\\b(x\\-(12)) 5% %(1)", &own),
        "x\u{2081}\u{2082} 5% <1>"
    );
    assert_eq!(plain("\\g(m)m \\f:Arial(a) \\(", &own), "\u{3bc}m a \\(");
    assert_eq!(plain("e\\+(-x)", &own), "e-x");
}
