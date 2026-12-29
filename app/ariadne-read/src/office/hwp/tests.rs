//! 自己拼的样本。

use std::io::{Cursor, Write};

use super::*;
use crate::mail::tests::compound;

/// 一条记录：标记、层次、内容。
fn rec(tag: u32, level: u32, d: &[u8]) -> Vec<u8> {
    let n = d.len() as u32;
    let mut out = (tag | level << 10 | n.min(0xFFF) << 20)
        .to_le_bytes()
        .to_vec();
    if n >= 0xFFF {
        out.extend(n.to_le_bytes());
    }
    out.extend(d);
    out
}

fn pack(v: &[i32]) -> Vec<u8> {
    v.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn half(v: &[i32]) -> Vec<u8> {
    v.iter().flat_map(|v| (*v as u16).to_le_bytes()).collect()
}

fn wide(s: &str) -> Vec<u8> {
    let v: Vec<u16> = s.encode_utf16().collect();
    let mut out = (v.len() as u16).to_le_bytes().to_vec();
    out.extend(v.iter().flat_map(|u| u.to_le_bytes()));
    out
}

fn squeeze(d: &[u8]) -> Vec<u8> {
    let mut e = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
    e.write_all(d).unwrap();
    e.finish().unwrap()
}

/// 控制字符占八格：字符、名字、空着、再写一遍字符。
fn mark(c: u16, id: &[u8; 4]) -> Vec<u16> {
    let mut v = vec![c];
    let mut n = *id;
    n.reverse();
    v.extend([
        u16::from_le_bytes([n[0], n[1]]),
        u16::from_le_bytes([n[2], n[3]]),
    ]);
    v.extend([0; 4]);
    v.push(c);
    v
}

fn named(id: &[u8; 4], d: &[u8]) -> Vec<u8> {
    let mut n = id.to_vec();
    n.reverse();
    n.extend(d);
    n
}

/// 一段：文字（可以夹着控制字符）、段落的样子、从哪儿换文字的样子。
fn para(level: u32, text: &[u16], look: u16, breaks: u8, shapes: &[(i32, i32)]) -> Vec<u8> {
    let mut head = pack(&[text.len() as i32 + 1, 0]);
    head.extend(look.to_le_bytes());
    head.extend([0, breaks]);
    head.extend(half(&[shapes.len() as i32, 0, 0]));
    head.extend([0; 4]);
    let mut out = rec(0x42, level, &head);
    let mut t: Vec<u8> = text.iter().flat_map(|u| u.to_le_bytes()).collect();
    t.extend([13, 0]);
    out.extend(rec(0x43, level + 1, &t));
    let s: Vec<i32> = shapes.iter().flat_map(|s| [s.0, s.1]).collect();
    out.extend(rec(0x44, level + 1, &pack(&s)));
    out
}

fn letters(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn char_shape(size: i32, flags: i32, color: [u8; 3]) -> Vec<u8> {
    let mut d = half(&[0; 7]);
    d.extend([100; 7]);
    d.extend([0; 7]);
    d.extend([100; 7]);
    d.extend([0; 7]);
    d.extend(pack(&[size, flags]));
    d.extend([0, 0, color[0], color[1], color[2], 0]);
    d.extend(pack(&[0xFF, -1, 0]));
    d.extend(half(&[1]));
    d
}

fn para_shape(flags: i32, left: i32, indent: i32, list: i32, line: (i32, i32)) -> Vec<u8> {
    let mut d = pack(&[flags, left * 2, 0, indent * 2, 0, 0, 160]);
    d.extend(half(&[0, list, 1, 0, 0, 0, 0]));
    d.extend(pack(&[0, line.0, line.1]));
    d
}

fn border(kinds: [u8; 4], fill: Option<[u8; 3]>) -> Vec<u8> {
    let mut d = vec![0, 0];
    for k in kinds {
        d.extend([k, 7, 0, 0, 0, 0]);
    }
    d.extend([1, 0, 0, 0, 0, 0]);
    match fill {
        Some(c) => {
            d.extend(pack(&[1]));
            d.extend([c[0], c[1], c[2], 0, 0, 0, 0, 0]);
            d.extend(pack(&[-1, 0]));
        }
        None => d.extend(pack(&[0, 0])),
    }
    d
}

/// 对象共有的部分：属性、偏移、大小、外边距、说明。
fn object(id: &[u8; 4], attr: i32, (x, y, w, h): (i32, i32, i32, i32), said: &str) -> Vec<u8> {
    let mut d = pack(&[attr, y, x, w, h, 0]);
    d.extend(half(&[0; 4]));
    d.extend(pack(&[1, 0]));
    d.extend(wide(said));
    named(id, &d)
}

fn info() -> Vec<u8> {
    let mut d = rec(0x10, 0, &half(&[1; 13]));
    d.extend(rec(
        0x11,
        0,
        &pack(&[1, 1, 1, 0, 0, 0, 0, 0, 3, 3, 1, 1, 1, 6, 0]),
    ));
    let mut bin = half(&[1, 1]);
    bin.extend(wide("png"));
    d.extend(rec(0x12, 1, &bin));
    for f in ["함초롬바탕", "Times New Roman"] {
        let mut b = vec![0];
        b.extend(wide(f));
        d.extend(rec(0x13, 1, &b));
    }
    d.extend(rec(0x14, 1, &border([0; 4], None)));
    d.extend(rec(0x14, 1, &border([1; 4], None)));
    d.extend(rec(0x14, 1, &border([8, 1, 1, 1], Some([221, 238, 255]))));
    d.extend(rec(0x15, 1, &char_shape(1000, 0, [0; 3])));
    d.extend(rec(0x15, 1, &char_shape(1600, 2, [31, 78, 121])));
    // 斜体、红色下划线、上标。
    d.extend(rec(
        0x15,
        1,
        &char_shape(1000, 1 | 1 << 2 | 1 << 15, [0; 3]),
    ));
    d.extend(rec(0x16, 1, &{
        let mut t = pack(&[0, 1, 30_000]);
        t.extend([1, 3, 0, 0]);
        t
    }));
    let mut n = Vec::new();
    for (i, text) in ["^1.", "^2)", "(^3)", "", "", "", ""].iter().enumerate() {
        n.extend(pack(&[if i == 1 { 8 << 5 } else { 0 }]));
        n.extend(half(&[0, 50]));
        n.extend(pack(&[-1]));
        n.extend(wide(text));
    }
    n.extend(half(&[0]));
    n.extend(pack(&[1; 7]));
    d.extend(rec(0x17, 1, &n));
    let mut b = pack(&[0, 50, -1]);
    b.extend(half(&['◆' as i32]));
    b.extend(pack(&[0]));
    d.extend(rec(0x18, 1, &b));
    for p in [
        para_shape(0, 0, 0, 0, (0, 160)),
        para_shape(3 << 2, 0, 0, 0, (0, 160)),
        para_shape(2 << 23, 1000, 0, 1, (0, 160)),
        para_shape(2 << 23 | 1 << 25, 2000, 0, 1, (0, 160)),
        para_shape(0, 0, -2000, 0, (1, 3600)),
        para_shape(3 << 23, 1000, 0, 1, (0, 130)),
    ] {
        d.extend(rec(0x19, 1, &p));
    }
    d
}

fn section() -> Vec<u8> {
    let mut out = Vec::new();
    // 头一段：节的规矩、页眉、页码。
    let mut t = mark(2, b"secd");
    t.extend(mark(2, b"cold"));
    t.extend(mark(16, b"head"));
    t.extend(mark(21, b"pgnp"));
    t.extend(letters("제목"));
    let n = t.len() as i32 - 2;
    out.extend(para(0, &t, 1, 3, &[(0, 0), (n, 1)]));
    let mut d = pack(&[0]);
    d.extend(half(&[1134, 0, 0]));
    d.extend(pack(&[8000]));
    d.extend(half(&[1, 0, 0, 0, 0]));
    out.extend(rec(0x47, 1, &named(b"secd", &d)));
    out.extend(rec(
        0x49,
        2,
        &pack(&[59528, 84188, 8504, 8504, 5668, 4252, 4252, 4252, 0, 0]),
    ));
    let mut d = half(&[1 << 2 | 0x1000, 0]);
    d.extend([0; 8]);
    out.extend(rec(0x47, 1, &named(b"cold", &d)));
    out.extend(rec(0x47, 1, &named(b"head", &pack(&[0, 1]))));
    out.extend(rec(0x48, 2, &pack(&[1, 0, 42520, 4252])));
    out.extend(para(2, &letters("머리말"), 0, 0, &[(0, 0)]));
    let mut d = pack(&[5 << 8, 0]);
    d.extend(half(&[0, 0, '-' as i32]));
    out.extend(rec(0x47, 1, &named(b"pgnp", &d)));
    // 换样子的文字、脚注。
    let mut t = letters("본문 abc 漢字");
    t.extend(mark(17, b"fn  "));
    out.extend(para(0, &t, 0, 0, &[(0, 0), (3, 2), (6, 0)]));
    out.extend(rec(0x47, 1, &named(b"fn  ", &pack(&[1, 0]))));
    out.extend(rec(0x48, 2, &pack(&[1, 0, 0, 0])));
    let mut t = mark(18, b"atno");
    t.extend(letters(" 각주"));
    out.extend(para(2, &t, 0, 0, &[(0, 0)]));
    let mut d = pack(&[1]);
    d.extend(half(&[1, 0, 0, ')' as i32]));
    out.extend(rec(0x47, 3, &named(b"atno", &d)));
    for (s, look) in [
        ("하나", 2),
        ("둘", 3),
        ("셋", 2),
        ("점", 5),
        ("내어쓰기", 4),
    ] {
        out.extend(para(0, &letters(s), look, 0, &[(0, 0)]));
    }
    // 两行两列的表格，左边一格跨两行，带说明。
    out.extend(para(0, &mark(11, b"tbl "), 0, 0, &[(0, 0)]));
    out.extend(rec(
        0x47,
        1,
        &object(b"tbl ", 1, (0, 0, 40000, 4000), "표입니다"),
    ));
    let mut d = pack(&[1, 0, 3, 8504]);
    d.extend(half(&[850]));
    d.extend(pack(&[40000]));
    out.extend(rec(0x48, 2, &d));
    out.extend(para(2, &letters("표 설명"), 1, 0, &[(0, 0)]));
    let mut d = pack(&[6]);
    d.extend(half(&[2, 2, 0, 510, 510, 141, 141, 2, 1, 2, 0]));
    out.extend(rec(0x4D, 2, &d));
    for (col, row, down, w, frame, s) in [
        (0, 0, 2, 10000, 3, "가"),
        (1, 0, 1, 30000, 2, "나"),
        (1, 1, 1, 30000, 2, "다"),
    ] {
        let mut d = pack(&[1, 1 << 5]);
        d.extend(half(&[col, row, 1, down]));
        d.extend(pack(&[w, 2000]));
        d.extend(half(&[0, 0, 0, 0, frame]));
        out.extend(rec(0x48, 2, &d));
        out.extend(para(2, &letters(s), 0, 0, &[(0, 0)]));
    }
    // 公式、图片、浮动的方框。
    let mut t = letters("식 ");
    t.extend(mark(11, b"eqed"));
    t.extend(mark(11, b"gso "));
    t.extend(mark(11, b"gso "));
    out.extend(para(0, &t, 0, 0, &[(0, 0)]));
    out.extend(rec(0x47, 1, &object(b"eqed", 1, (0, 0, 3000, 1500), "")));
    let mut d = pack(&[0]);
    d.extend(wide("a over b"));
    d.extend(pack(&[1200, 0]));
    out.extend(rec(0x58, 2, &d));
    let component = |id: &[u8; 4], w: i32, h: i32| {
        let mut d = named(id, &named(id, &[]));
        d.extend(pack(&[0, 0, 0, w, h, w, h, 0]));
        d.extend(half(&[0]));
        d.extend(pack(&[0, 0]));
        d.extend(half(&[1]));
        d.extend([0; 48 + 96]);
        d
    };
    out.extend(rec(
        0x47,
        1,
        &object(b"gso ", 1, (0, 0, 3000, 1500), "그림"),
    ));
    out.extend(rec(0x4C, 2, &component(b"$pic", 3000, 1500)));
    let mut d = pack(&[0, 0, 0]);
    d.extend([0; 32]);
    d.extend(pack(&[0, 0, 150, 150]));
    d.extend([0; 8]);
    d.extend([0, 0, 0, 1, 0, 0]);
    out.extend(rec(0x55, 3, &d));
    // 离版心左边 10 毫米，写在字的上面。
    out.extend(rec(
        0x47,
        1,
        &object(
            b"gso ",
            1 << 8 | 2 << 3 | 3 << 21,
            (2835, 1000, 8000, 3000),
            "",
        ),
    ));
    let mut d = component(b"$rec", 8000, 3000);
    d.extend([255, 0, 0, 0]);
    d.extend(pack(&[100, 1]));
    d.push(0);
    d.extend(pack(&[1]));
    d.extend([0, 255, 0, 0, 0, 0, 0, 0]);
    d.extend(pack(&[-1, 0]));
    out.extend(rec(0x4C, 2, &d));
    let mut d = pack(&[1, 1 << 5]);
    d.extend(half(&[283; 4]));
    d.extend(pack(&[8000]));
    out.extend(rec(0x48, 3, &d));
    out.extend(para(3, &letters("글상자"), 1, 0, &[(0, 0)]));
    let mut d = vec![20];
    d.extend([0; 32]);
    out.extend(rec(0x4F, 3, &d));
    out
}

fn picture() -> Vec<u8> {
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, 4, 4);
    e.set_color(png::ColorType::Grayscale);
    e.write_header()
        .unwrap()
        .write_image_data(&[128; 16])
        .unwrap();
    out
}

/// 整份 .hwp；`lock` 是“发布用文档”的限制。
fn whole(flags: u32, lock: Option<u16>) -> Vec<u8> {
    let mut head = b"HWP Document File".to_vec();
    head.resize(32, 0);
    head.extend([0, 1, 0, 5]);
    head.extend((flags | 1).to_le_bytes());
    head.resize(256, 0);
    let text = squeeze(&section());
    let (name, text) = match lock {
        Some(rules) => (
            "ViewText/Section0",
            five::scramble(0x1234_5678, rules, &text),
        ),
        None => ("BodyText/Section0", text),
    };
    compound(&[
        ("FileHeader".into(), head),
        ("DocInfo".into(), squeeze(&info())),
        (name.into(), text),
        ("BinData/BIN0001.png".into(), squeeze(&picture())),
    ])
}

fn text(v: &[Para]) -> Vec<String> {
    v.iter()
        .map(|p| {
            p.bits
                .iter()
                .filter_map(|b| match &b.what {
                    What::Text(t) => Some(t.as_str()),
                    _ => None,
                })
                .collect()
        })
        .collect()
}

#[test]
fn binary_document() {
    let b = whole(0, None);
    if let Ok(out) = std::env::var("ARIADNE_HWP_OUT") {
        std::fs::write(out, &b).unwrap();
    }
    assert!(sniff(&b));
    let d = five::read(&b).unwrap();
    let v = &d.sections[0];
    assert_eq!(
        text(v),
        [
            "제목",
            "본문 abc 漢字",
            "하나",
            "둘",
            "셋",
            "점",
            "내어쓰기",
            "",
            "식 "
        ]
    );
    let page = v[0].bits.iter().find_map(|b| match &b.what {
        What::Page(p) => Some(p),
        _ => None,
    });
    let page = page.unwrap();
    assert_eq!(
        (page.width, page.height, page.left, page.head, page.outline),
        (595.28, 841.88, 85.04, 42.52, 1)
    );
    assert!(
        v[0].bits
            .iter()
            .any(|b| matches!(&b.what, What::Head(false, 0, 0, v) if text(v) == ["머리말"]))
    );
    assert!(
        v[0].bits
            .iter()
            .any(|b| matches!(&b.what, What::PageNumber(n) if n.at == 5 && n.side == "-"))
    );
    // 第二段中间换了样子。
    let looks: Vec<usize> = v[1].bits.iter().map(|b| b.look).collect();
    assert_eq!(looks, [0, 2, 0, 0]);
    let c = &d.chars[2];
    assert!(c.italic && c.raise == 1 && c.under == Some((false, "single", [255, 0, 0])));
    assert_eq!((d.chars[1].size, d.chars[1].bold), (16.0, true));
    assert_eq!(d.faces[0], ["함초롬바탕"]);
    assert_eq!(d.faces[1], ["Times New Roman"]);
    let p = &d.paras[4];
    assert_eq!((p.indent, p.line), (-20.0, Line::Fixed(18.0)));
    assert_eq!(d.numbers[0][1].format, "ganada");
    assert_eq!(d.bullets[0].mark, "◆");
    let t = v[7].bits.iter().find_map(|b| match &b.what {
        What::Object(o) => Some(o),
        _ => None,
    });
    let t = t.unwrap();
    assert_eq!((t.said.as_str(), t.w, t.inline), ("표입니다", 400.0, true));
    assert!(matches!(&t.caption, Some((3, gap, _, v)) if *gap == 8.5 && text(v) == ["표 설명"]));
    let Thing::Table(t) = &t.what else { panic!() };
    assert_eq!((t.cells.len(), t.split, t.header), (3, 2, true));
    assert_eq!(
        (t.cells[0].rows, t.cells[0].vert, t.cells[0].frame),
        (2, 1, 3)
    );
    let objects: Vec<&Object> = v[8]
        .bits
        .iter()
        .filter_map(|b| match &b.what {
            What::Object(o) => Some(&**o),
            _ => None,
        })
        .collect();
    assert!(
        matches!(&objects[0].what, Thing::Formula { script, size, .. } if script == "a over b" && *size == 12.0)
    );
    let Thing::Shape(s) = &objects[1].what else {
        panic!()
    };
    // 四个像素裁剩两个。
    assert!(matches!(&s.form, Form::Picture(i, c) if i.bin == 0 && *c == [0.0, 0.0, 0.5, 0.5]));
    let Thing::Shape(s) = &objects[2].what else {
        panic!()
    };
    assert!(matches!(s.form, Form::Rect(k) if (k - 0.4).abs() < 1e-9));
    assert_eq!(s.fill, Paint::Solid([0, 255, 0], 1.0));
    assert_eq!(text(&s.text.as_ref().unwrap().paras), ["글상자"]);
    assert_eq!(
        (objects[2].wrap, objects[2].x.off, objects[2].x.from),
        (3, 28.35, 1)
    );
}

#[test]
fn locked_documents() {
    let old = [
        b"HWP Document File V3.00 \x1a\x01\x02\x03\x04\x05",
        &[0u8; 128][..],
    ]
    .concat();
    assert!(super::sniff(&old));
    assert!(super::convert(&old).is_err_and(|e| e.to_string().contains("HWP 3.0")));
    let plain = whole(0, None);
    assert!(!forbids_copying(&plain));
    for (rules, shut) in [(1, true), (2, false), (0, false)] {
        let b = whole(4, Some(rules));
        assert_eq!(forbids_copying(&b), shut);
        assert_eq!(five::read(&b).unwrap().sections[0].len(), 9);
    }
    for flag in [2, 0x10, 0x100] {
        assert!(five::read(&whole(flag, None)).is_err());
    }
    // 只剩一截的，不能出错退出。
    for n in (0..plain.len()).step_by(97) {
        let _ = convert(&plain[..n]);
    }
    let s = section();
    for n in (0..s.len()).step_by(3) {
        let mut b = s.clone();
        b[n] ^= 0x5A;
        let file = compound(&[
            ("FileHeader".into(), {
                let mut h = b"HWP Document File".to_vec();
                h.resize(256, 0);
                h
            }),
            ("DocInfo".into(), info()),
            ("BodyText/Section0".into(), b),
        ]);
        let _ = convert(&file);
    }
}

fn zipped(files: &[(&str, &str)]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let how =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (n, d) in files {
        z.start_file(*n, how).unwrap();
        z.write_all(d.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

const P: &str = "http://www.hancom.co.kr/hwpml/2011/paragraph";

fn xml(body: &str, head: &str) -> Vec<u8> {
    zipped(&[
        ("mimetype", "application/hwp+zip"),
        (
            "Contents/content.hpf",
            r#"<package><manifest><item id="a" href="Contents/section0.xml" media-type="application/xml"/></manifest><spine><itemref idref="a"/></spine></package>"#,
        ),
        (
            "Contents/header.xml",
            &format!(r#"<head xmlns:hp="{P}"><refList>{head}</refList></head>"#),
        ),
        (
            "Contents/section0.xml",
            &format!(r#"<hs:sec xmlns:hs="s" xmlns:hp="{P}">{body}</hs:sec>"#),
        ),
    ])
}

#[test]
fn xml_document() {
    let head = r##"<charPr id="0" height="1000" textColor="#000000"/><charPr id="1" height="1200" textColor="#FF0000"><bold/><strikeout shape="3D"/></charPr>
        <paraPr id="0"><align horizontal="CENTER"/><hp:switch><hp:case><margin><left value="1000"/><intent value="-500"/></margin><lineSpacing type="FIXED" value="1800"/></hp:case><hp:default><margin><left value="2000"/></margin></hp:default></hp:switch></paraPr>
        <paraPr id="1"><margin><left value="2000"/></margin></paraPr>"##;
    let body = r##"<hp:p paraPrIDRef="0" pageBreak="1"><hp:run charPrIDRef="1"><hp:t>가 <hp:tab/> 나<hp:markpenBegin color="#FFFF00"/>다<hp:markpenEnd/><hp:lineBreak/>라<hp:nbSpace/>마</hp:t></hp:run></hp:p>
        <hp:p paraPrIDRef="1"><hp:run charPrIDRef="0"><hp:equation baseUnit="1100"><hp:sz width="1000" height="1000"/><hp:pos treatAsChar="1"/><hp:script>x^2</hp:script></hp:equation></hp:run></hp:p>"##;
    let b = xml(body, head);
    assert!(sniff(&b) && !forbids_copying(&b));
    let d = hwpx::read(&b).unwrap();
    let v = &d.sections[0];
    assert_eq!(v[0].breaks, 4);
    let bits: Vec<String> = v[0]
        .bits
        .iter()
        .map(|b| match &b.what {
            What::Text(t) => format!("{t}{}", if b.mark.is_some() { "*" } else { "" }),
            What::Tab => "→".into(),
            What::Break => "↵".into(),
            _ => "?".into(),
        })
        .collect();
    // 制表符两边的空格也留着。
    assert_eq!(bits, ["가 ", "→", " 나", "다*", "↵", "라\u{A0}마"]);
    assert_eq!((d.chars[1].bold, d.chars[1].strike), (true, None));
    let p = &d.paras[0];
    assert_eq!((p.left, p.indent, p.line), (10.0, -5.0, Line::Fixed(18.0)));
    // 老的写法是两倍。
    assert_eq!(d.paras[1].left, 10.0);
    assert!(hwpx::read(&zipped(&[("mimetype", "application/hwp+zip")])).is_err());
}

fn part(p: &Package, name: &str) -> String {
    String::from_utf8(p.read(name).unwrap()).unwrap()
}

#[test]
fn becomes_word() {
    let p = convert(&whole(0, None)).unwrap();
    let d = part(&p, "word/document.xml");
    for want in [
        "lineRule=\"times\"",
        "<footnoteReference",
        "<vMerge val=\"restart\"/>",
        "<oMath big=\"1\">",
        "srcRect l=\"0\" t=\"0\" r=\"50000\" b=\"50000\"",
        "roundRect",
        "w=\"11906\" h=\"16838\"",
    ] {
        assert!(d.contains(want), "{want}: {d}");
    }
    // 上边距到页眉为止，正文从页眉的下面开始。
    assert!(d.contains("top=\"1984\""), "{d}");
    let n = part(&p, "word/numbering.xml");
    assert!(n.contains("lvlText val=\"%1.\u{2002}\""), "{n}");
    assert!(part(&p, "word/header1.xml").contains("머리말"));
    assert!(part(&p, "word/footnotes.xml").contains("각주"));
}

#[test]
fn equations() {
    let of = |s: &str| {
        let all = eq::convert(s);
        // 只看结构：去掉字的样子。
        let mut out = String::new();
        let mut rest = all.as_str();
        while let Some(i) = rest.find("<r><rPr>") {
            out.push_str(&rest[..i]);
            let from = rest[i..].find("<t>").unwrap() + i + 3;
            let to = rest[from..].find("</t></r>").unwrap() + from;
            out.push_str(&rest[from..to]);
            rest = &rest[to + 8..];
        }
        out + rest
    };
    assert_eq!(
        of("{a+b} over 2"),
        "<f><fPr><type val=\"bar\"/></fPr><num>a+b</num><den>2</den></f>"
    );
    assert_eq!(
        of("sqrt x"),
        "<rad><radPr><degHide val=\"1\"/></radPr><deg/><e>x</e></rad>"
    );
    assert_eq!(
        of("root 3 of {x^2}"),
        "<rad><radPr/><deg>3</deg><e><sSup><e>x</e><sup>2</sup></sSup></e></rad>"
    );
    assert_eq!(
        of("x_1 ^2"),
        "<sSubSup><e>x</e><sub>1</sub><sup>2</sup></sSubSup>"
    );
    assert_eq!(of("alpha ALPHA Alpha <= INF"), "αΑΑ≤∞");
    assert!(
        of("left ( matrix {a & b # c & d} right )")
            .contains("<mr><e>a</e><e>b</e></mr><mr><e>c</e><e>d</e></mr></m></e></d>")
    );
    assert!(of("sum _{k=1} ^n k").starts_with("<nary><naryPr><chr val=\"∑\"/>"));
    assert!(of("lim _{x -> 0} f").contains("<lim>x→0</lim>"));
    assert_eq!(of("1,000. a"), "1,000.a");
    // 残缺的、套得太深的都不能出错。
    for s in [
        "{",
        "}",
        "over",
        "sqrt",
        "left",
        "left (",
        "root 3 of",
        "matrix {",
        "^",
        "_ _",
        "\"abc",
        "a over",
        "}}}} a",
        "# # &",
    ] {
        eq::convert(s);
    }
    eq::convert(&"{".repeat(100_000));
    eq::convert(&"sqrt ".repeat(100_000));
}
