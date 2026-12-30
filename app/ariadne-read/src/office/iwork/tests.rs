//! 自己拼的文件：两种存法、三种文档都有。

use std::io::Write;

use zip::write::SimpleFileOptions;

use super::super::xml::Package;
use super::iwa::Msg;
use super::model::*;
use super::*;

// ---- 拼文件 ----

/// 一条消息，一个字段一个字段往后加。
#[derive(Clone, Default)]
struct M(Vec<u8>);

fn varint(mut v: u64, o: &mut Vec<u8>) {
    while v >= 0x80 {
        o.push(v as u8 | 0x80);
        v >>= 7;
    }
    o.push(v as u8);
}

impl M {
    fn n(mut self, f: u32, v: u64) -> M {
        varint(u64::from(f) << 3, &mut self.0);
        varint(v, &mut self.0);
        self
    }

    fn f(mut self, f: u32, v: f32) -> M {
        varint(u64::from(f) << 3 | 5, &mut self.0);
        self.0.extend(v.to_le_bytes());
        self
    }

    fn d(mut self, f: u32, v: f64) -> M {
        varint(u64::from(f) << 3 | 1, &mut self.0);
        self.0.extend(v.to_le_bytes());
        self
    }

    fn b(mut self, f: u32, v: &[u8]) -> M {
        varint(u64::from(f) << 3 | 2, &mut self.0);
        varint(v.len() as u64, &mut self.0);
        self.0.extend(v);
        self
    }

    fn s(self, f: u32, v: &str) -> M {
        self.b(f, v.as_bytes())
    }

    fn m(self, f: u32, v: M) -> M {
        self.b(f, &v.0)
    }

    /// 指着一个对象。
    fn r(self, f: u32, id: u64) -> M {
        self.m(f, M::default().n(1, id))
    }

    /// `x y`、`w h`。
    fn p(self, f: u32, x: f32, y: f32) -> M {
        self.m(f, M::default().f(1, x).f(2, y))
    }
}

fn m() -> M {
    M::default()
}

/// 只用照抄的那一种压法。
fn snappy(b: &[u8]) -> Vec<u8> {
    let mut o = Vec::new();
    varint(b.len() as u64, &mut o);
    for c in b.chunks(60_000) {
        o.push(61 << 2);
        o.extend((c.len() as u16 - 1).to_le_bytes());
        o.extend(c);
    }
    o
}

fn iwa(all: &[(u64, u32, M)]) -> Vec<u8> {
    let mut b = Vec::new();
    for (id, kind, body) in all {
        let info = m().n(1, u64::from(*kind)).n(3, body.0.len() as u64);
        let head = m().n(1, *id).m(2, info);
        varint(head.0.len() as u64, &mut b);
        b.extend(head.0);
        b.extend(&body.0);
    }
    let packed = snappy(&b);
    let mut o = vec![0];
    o.extend(&(packed.len() as u32).to_le_bytes()[..3]);
    o.extend(packed);
    o
}

fn zipped(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (n, b) in files {
        z.start_file(*n, SimpleFileOptions::default()).unwrap();
        z.write_all(b).unwrap();
    }
    z.finish().unwrap().into_inner()
}

/// 1×1 的红点。
fn dot() -> Vec<u8> {
    super::super::draw::png(&crate::pixels::Rgba {
        w: 1,
        h: 1,
        data: vec![255, 0, 0, 255],
    })
    .unwrap()
}

fn rgb(r: f32, g: f32, b: f32) -> M {
    m().n(1, 1).f(3, r).f(4, g).f(5, b).f(6, 1.0)
}

fn style(name: &str, parent: u64) -> M {
    let s = m().s(1, name);
    if parent > 0 { s.r(3, parent) } else { s }
}

/// 从第几个字起用哪个对象。
fn track(all: &[(u64, u64)]) -> M {
    all.iter().fold(m(), |t, (at, id)| {
        let e = m().n(1, *at);
        t.m(1, if *id > 0 { e.r(2, *id) } else { e })
    })
}

fn levels(all: &[(u64, u64)]) -> M {
    all.iter()
        .fold(m(), |t, (at, v)| t.m(1, m().n(1, *at).n(2, *v).n(3, 0)))
}

fn doc(b: &[u8]) -> Doc {
    let f = Files::open(b).unwrap();
    if f.has("Index/Document.iwa") {
        newer::read(&f).unwrap()
    } else {
        nine::read(&f).unwrap()
    }
}

fn story(b: &[u8]) -> Doc {
    let d = doc(b);
    assert!(matches!(d.body, Body::Text { .. }), "{d:?}");
    d
}

fn said(p: &Para) -> String {
    nine::words(&vec![p.clone()])
}

// ---- 新的存法 ----

/// 一份 Pages：字、列表、链接、脚注、批注、表格、页眉、浮动的图片。
fn pages() -> Vec<u8> {
    let text = "Über alles\nBold 😀 link\nfirst\nsecond\nnote\u{E}\nx\u{FFFC}y\n\u{FFFC}\nEnde";
    let at = |what: &str| text[..text.find(what).unwrap()].encode_utf16().count() as u64;
    let body = m()
        .s(3, text)
        .m(5, track(&[(0, 20), (at("Bold"), 21)]))
        .m(6, levels(&[(0, 0)]))
        .m(7, track(&[(0, 31), (at("first"), 30), (at("note"), 31)]))
        .m(8, track(&[(0, 0), (at("Bold"), 22), (at(" 😀"), 0)]))
        .m(
            9,
            track(&[(at("\u{FFFC}y"), 40), (at("\u{FFFC}\nEnde"), 41)]),
        )
        .m(11, track(&[(0, 0), (at("link"), 50), (at("\nfirst"), 0)]))
        .m(16, track(&[(at("\u{E}"), 51)]))
        .m(17, track(&[(0, 60)]))
        .m(23, track(&[(at("Ende"), 53)]));
    let shape =
        |x: f32, y: f32, w: f32, h: f32| m().m(1, m().p(1, x, y).p(2, w, h).n(3, 3).f(4, 0.0));
    let all = vec![
        (
            1,
            10000,
            m().r(3, 2)
                .r(4, 3)
                .f(30, 500.0)
                .f(31, 700.0)
                .f(32, 50.0)
                .f(33, 60.0)
                .f(34, 70.0)
                .f(35, 80.0)
                .f(36, 20.0)
                .f(37, 25.0),
        ),
        (2, 10010, m().m(1, m().n(1, 0).m(3, m().r(1, 70)))),
        (3, 2001, body),
        (
            20,
            2022,
            m().m(1, style("Heading 1", 0))
                .m(
                    11,
                    m().f(3, 24.0)
                        .s(5, "HelveticaNeue-Bold")
                        .m(7, rgb(0.0, 0.0, 1.0)),
                )
                .m(12, m().n(1, 2).f(20, 6.0)),
        ),
        (
            21,
            2022,
            m().m(1, style("Body", 0))
                .m(11, m().f(3, 10.0))
                .m(12, m().m(13, m().n(1, 0).f(2, 1.5)).f(11, 5.0).f(7, 15.0)),
        ),
        (22, 2021, m().m(1, style("", 0)).m(11, m().n(1, 1))),
        (
            30,
            2023,
            m().m(1, style("Numbered", 0))
                .n(11, 3)
                .f(12, 1.5)
                .f(13, 18.0)
                .m(14, m().f(1, 1.0).f(2, 0.0).n(3, 1))
                .n(15, 14),
        ),
        (
            31,
            2023,
            m().m(1, style("None", 0)).n(11, 0).f(12, 0.0).f(13, 0.0),
        ),
        (40, 2003, m().r(1, 71)),
        (41, 2003, m().r(1, 80)),
        (50, 2032, m().m(1, m()).s(2, "https://example.com/")),
        (51, 2008, m().m(1, m()).r(2, 52)),
        (52, 2001, m().s(3, "at the foot").m(5, track(&[(0, 21)]))),
        (53, 2013, m().r(1, 54)),
        (54, 3056, m().s(1, "see here").r(3, 55)),
        (55, 212, m().s(1, "Ada")),
        (60, 10011, m().n(18, 1).r(23, 61).r(25, 62)),
        (61, 10143, m()),
        (62, 10143, m().r(1, 63).r(1, 64).r(1, 65).r(2, 66)),
        (63, 2001, m().s(3, "links")),
        (64, 2001, m().s(3, "")),
        (65, 2001, m().s(3, "\u{FFFC}").m(9, track(&[(0, 67)]))),
        (66, 2001, m().s(3, "unten")),
        (67, 2004, m().n(2, 0)),
        (
            70,
            3005,
            m().m(1, shape(100.0, 200.0, 80.0, 40.0)).r(5, 72).r(11, 90),
        ),
        (71, 3005, m().m(1, shape(0.0, 0.0, 20.0, 20.0)).r(11, 90)),
        (72, 3006, m().m(1, shape(20.0, 0.0, 40.0, 40.0))),
        (80, 6000, table_info(81)),
        (91, 11006, m().m(4, m().n(1, 90).s(3, "dot.png"))),
    ];
    zipped(&[
        ("Index/Document.iwa", iwa(&all)),
        ("Index/Tables/T.iwa", iwa(&table(81))),
        ("Data/dot.png", dot()),
    ])
}

fn table_info(model: u64) -> M {
    let g = m().p(1, 10.0, 20.0).p(2, 300.0, 100.0);
    m().m(1, m().m(1, g)).r(2, model)
}

/// 一格：先是十六个字节的头，再按次序写各项。
fn record(kind: u8, has: u32, body: &[u8]) -> Vec<u8> {
    let mut o = vec![5, kind, 0, 0, 0, 0, 0, 0];
    o.extend(has.to_le_bytes());
    o.extend(body);
    o
}

fn decimal(digits: u64, power: i32) -> [u8; 16] {
    let e = (power + 0x1820) as u128;
    (u128::from(digits) | e << 113).to_le_bytes()
}

/// 三行三列：一行标题；数、货币、日期、是非、有格式的字；下面并了两格。
fn table(id: u64) -> Vec<(u64, u32, M)> {
    let mut rows = Vec::new();
    let mut row = |n: u64, cells: Vec<Option<Vec<u8>>>| {
        let (mut data, mut at) = (Vec::new(), Vec::new());
        for c in cells {
            match c {
                Some(c) => {
                    at.extend((data.len() as u16 / 4).to_le_bytes());
                    data.extend(c);
                }
                None => at.extend([0xFF, 0xFF]),
            }
        }
        rows.push(
            m().n(1, n)
                .n(2, 1)
                .b(3, &[])
                .b(4, &[])
                .b(6, &data)
                .b(7, &at)
                .n(8, 1),
        );
    };
    let text = |n: u32| Some(record(3, 8, &n.to_le_bytes()));
    row(0, vec![text(1), text(2), text(3)]);
    let mut money = decimal(123_456, -2).to_vec();
    money.extend(7u32.to_le_bytes());
    let mut day = 0.0f64.to_le_bytes().to_vec();
    day.extend(8u32.to_le_bytes());
    row(
        1,
        vec![
            Some(record(10, 1 | 0x4000, &money)),
            Some(record(5, 4 | 0x8000, &day)),
            Some(record(6, 2, &1.0f64.to_le_bytes())),
        ],
    );
    let mut rich = 5u32.to_le_bytes().to_vec();
    rich.extend(6u32.to_le_bytes());
    row(2, vec![Some(record(9, 0x10 | 0x20, &rich)), None, None]);
    let tile = rows
        .into_iter()
        .fold(m().n(1, 3).n(2, 3).n(3, 7).n(4, 3), |t, r| t.m(5, r));
    let i = id * 100;
    let list = |kind: u64, all: Vec<M>| {
        all.into_iter()
            .fold(m().n(1, kind).n(2, 99), |l, e| l.m(3, e))
    };
    let entry = |k: u64| m().n(1, k).n(2, 1);
    let store = m()
        .m(1, m().n(1, 1).r(2, i + 1))
        .r(2, i + 2)
        .m(3, m().m(1, m().n(1, 0).r(2, i + 3)).n(2, 256))
        .r(4, i + 4)
        .r(5, i + 5)
        .r(17, i + 6)
        .r(22, i + 7)
        .r(13, i + 8);
    let black = |w: f32| m().m(1, rgb(0.0, 0.0, 0.0)).f(2, w).m(6, m().n(1, 1));
    vec![
        (
            id,
            6001,
            m().s(1, "x")
                .r(3, i + 9)
                .m(4, store)
                .n(6, 3)
                .n(7, 3)
                .s(8, "Table 1")
                .n(9, 1)
                .d(16, 20.0)
                .d(17, 90.0)
                .r(18, i + 10)
                .r(19, i + 11)
                .n(22, 1)
                .r(49, i + 15),
        ),
        (
            i + 1,
            6006,
            m().n(1, 1).m(2, m().n(1, 1).f(2, 33.0).n(3, 0).n(4, 3)),
        ),
        (
            i + 2,
            6006,
            m().n(1, 1).m(2, m().n(1, 0).f(2, 120.0).n(3, 0).n(4, 3)),
        ),
        (i + 3, 6002, tile),
        (
            i + 4,
            6005,
            list(
                1,
                vec![
                    entry(1).s(3, "Name"),
                    entry(2).s(3, "Datum"),
                    entry(3).s(3, "OK"),
                ],
            ),
        ),
        (i + 5, 6005, list(4, vec![entry(6).r(4, i + 12)])),
        (i + 6, 6005, list(8, vec![entry(5).r(9, i + 13)])),
        (
            i + 7,
            6005,
            list(
                2,
                vec![
                    entry(7).m(6, m().n(1, 257).n(2, 2).s(3, "EUR").n(4, 0).n(5, 1)),
                    entry(8).m(6, m().n(1, 261).s(14, "d. MMMM y")),
                ],
            ),
        ),
        (i + 8, 6144, m().m(1, m().r32(1, 2).r32(2, 3 << 16 | 1))),
        (
            i + 9,
            6003,
            m().m(1, style("Table", 0)).m(
                11,
                m().n(1, 1)
                    .m(2, m().m(1, rgb(0.9, 0.9, 0.9)))
                    .m(61, black(0.5))
                    .m(46, black(2.0)),
            ),
        ),
        (i + 10, 6004, m().m(1, style("", 0)).m(11, m().n(8, 1))),
        (
            i + 11,
            6004,
            m().m(1, style("", 0))
                .m(11, m().m(1, m().m(1, rgb(0.0, 0.5, 0.0)))),
        ),
        (
            i + 12,
            6004,
            m().m(1, style("", i + 10))
                .m(11, m().m(1, m().m(1, rgb(1.0, 1.0, 0.0)))),
        ),
        (i + 13, 6218, m().r(1, i + 14)),
        (
            i + 14,
            2001,
            m().s(3, "plain fat").m(8, track(&[(0, 0), (6, i + 16)])),
        ),
        (i + 15, 6305, m().n(1, 1).r(6, i + 17)),
        (i + 16, 2021, m().m(1, style("", 0)).m(11, m().n(1, 1))),
        // 第三行上面的线：中间一格换成红的粗线。
        (
            i + 17,
            6306,
            m().n(1, 2).m(
                2,
                m().n(1, 1)
                    .n(2, 1)
                    .m(3, m().m(1, rgb(1.0, 0.0, 0.0)).f(2, 3.0)),
            ),
        ),
    ]
}

impl M {
    /// `{1: 固定四字节}`。
    fn r32(self, f: u32, v: u32) -> M {
        let mut one = m();
        varint(1 << 3 | 5, &mut one.0);
        one.0.extend(v.to_le_bytes());
        self.m(f, one)
    }
}

#[test]
fn reads_messages_of_every_wire_type() {
    let b = m()
        .n(1, 300)
        .f(2, 1.5)
        .d(3, -2.25)
        .s(4, "字")
        .n(5, 1)
        .n(5, 2)
        .m(6, m().r(1, 9));
    let r = Msg::read(&b.0).unwrap();
    assert_eq!(r.whole(1), Some(300));
    assert_eq!(r.num(2), Some(1.5));
    assert_eq!(r.num(3), Some(-2.25));
    assert_eq!(r.text(4).as_deref(), Some("字"));
    assert_eq!(r.wholes(5), [1, 2]);
    assert_eq!(r.whole(5), Some(2));
    assert_eq!(r.msg(6).unwrap().to(1), Some(9));
    assert!(Msg::read(&b.0[..b.0.len() - 1]).is_none());
}

#[test]
fn reads_text_with_its_styles_lists_and_notes() {
    let d = story(&pages());
    let Body::Text {
        paper,
        sections,
        story,
        floats,
    } = &d.body
    else {
        unreachable!()
    };
    assert_eq!(paper.size, (500.0, 700.0));
    assert_eq!(paper.margin, [50.0, 70.0, 60.0, 80.0]);
    assert_eq!(paper.bands, (20.0, 25.0));
    let lines: Vec<String> = story.iter().map(said).collect();
    assert_eq!(
        lines,
        [
            "Über alles",
            "Bold 😀 link",
            "first",
            "second",
            "note",
            "xy",
            "",
            "Ende"
        ]
    );
    let head = &story[0];
    assert_eq!(head.level, Some(1));
    assert_eq!(head.form.way, Some(Way::Center));
    assert_eq!(head.look.size, Some(24.0));
    assert_eq!(head.look.ink.unwrap().rgb, [0, 0, 255]);
    assert_eq!(head.section, Some(0));
    // 表情占两个位置，后面的样式、链接还对得上。
    let Run::Text { text, look, .. } = &story[1].runs[0] else {
        panic!()
    };
    assert_eq!((text.as_str(), look.bold), ("Bold", Some(true)));
    let Run::Text { text, link, look } = &story[1].runs[2] else {
        panic!("{:?}", story[1].runs)
    };
    assert_eq!(text, "link");
    assert_eq!(link.as_deref(), Some("https://example.com/"));
    assert_eq!(look.bold, None);
    assert_eq!(story[1].form.lead, Some(Lead::Times(1.5)));
    // 小写字母加一个括号，标记离字的宽度跟着字号。
    let label = |i: usize| story[i].label.clone().unwrap();
    assert_eq!((label(2).text, label(3).text), ("a)".into(), "b)".into()));
    assert_eq!((label(2).at, label(2).words), (18.0, 33.0));
    assert!(story[4].label.is_none());
    let Run::Note {
        end: false,
        story: note,
    } = &story[4].runs[1]
    else {
        panic!()
    };
    assert_eq!(said(&note[0]), "at the foot");
    assert!(matches!(&story[5].runs[1], Run::Thing(f) if f.spot.w == 20.0));
    assert!(matches!(&story[6].runs[0], Run::Table(_)));
    let Run::Remark { who, text, .. } = &story[7].runs[0] else {
        panic!("{:?}", story[7].runs)
    };
    assert_eq!((who.as_str(), text.as_str()), ("Ada", "see here"));
    // 首页不同，首页的是空的。
    assert_eq!(sections.len(), 1);
    assert!(sections[0].heads[0].as_ref().unwrap().is_empty());
    let line = &sections[0].heads[2].as_ref().unwrap()[0];
    assert_eq!(said(line), "links\t\t");
    assert!(matches!(line.runs.last(), Some(Run::Number(_))));
    assert_eq!(line.form.stops.as_ref().unwrap()[1].at, 390.0);
    assert_eq!(said(&sections[0].feet[2].as_ref().unwrap()[0]), "unten");
    // 图片被蒙版裁掉左右各四分之一。
    let (0, f) = &floats[0] else { panic!() };
    assert_eq!((f.spot.x, f.spot.w), (120.0, 40.0));
    assert!(
        matches!(&f.thing, Thing::Image { crop: Some([l, _, r, _]), .. } if *l == 0.25 && *r == 0.25)
    );
}

#[test]
fn reads_cells_formats_and_borders() {
    let b = zipped(&[
        (
            "Index/Document.iwa",
            iwa(&[
                (1, 1, m().r(1, 2)),
                (2, 2, m().s(1, "Blatt").r(2, 80).r(2, 82)),
                (80, 6000, table_info(81)),
                (
                    82,
                    3004,
                    m().m(1, m().m(1, m().p(1, 0.0, 0.0).p(2, 9.0, 9.0))),
                ),
            ]),
        ),
        ("Index/Tables/T.iwa", iwa(&table(81))),
    ]);
    assert_eq!(is_sheet(&b), Some(true));
    let d = doc(&b);
    let Body::Sheets(all) = &d.body else {
        panic!("{d:?}")
    };
    let (name, g) = &all[0];
    assert_eq!((name.as_str(), g.name.as_str()), ("Blatt", "Table 1"));
    assert_eq!(g.columns, [120.0, 90.0, 90.0]);
    assert_eq!((g.rows[0].high, g.rows[1].high), (20.0, 33.0));
    let c = |r: u32, c: u32| &g.cells[&(r, c)];
    assert_eq!(c(0, 1).value, Value::Text("Datum".into()));
    assert_eq!(c(1, 0).value, Value::Number(1234.56));
    let shown = |r, k| code::shown(&c(r, k).value, c(r, k).code.as_deref());
    assert_eq!(shown(1, 0), "€1,234.56");
    assert_eq!(c(1, 1).value, Value::Date(36892.0));
    assert_eq!(shown(1, 1), "1. January 2001");
    assert_eq!(c(1, 2).value, Value::Bool(true));
    assert_eq!(c(2, 0).value, Value::Text("plain fat".into()));
    let Run::Text { look, .. } = &c(2, 0).story.as_ref().unwrap()[0].runs[1] else {
        panic!()
    };
    assert_eq!(look.bold, Some(true));
    assert_eq!(g.spans, [(2, 0, 1, 3)]);
    // 标题行自己的底色，隔行的底色，自己写了底色的。
    let ink = |r, k| match c(r, k).style.fill {
        Some(Fill::Plain(i)) => Some(i.rgb),
        _ => None,
    };
    assert_eq!(ink(0, 0), Some([0, 128, 0]));
    assert_eq!(ink(1, 0), None);
    assert_eq!(ink(2, 1), Some([229, 229, 229]));
    assert_eq!(ink(2, 0), Some([255, 255, 0]));
    assert_eq!(c(1, 0).style.up, Up::Middle);
    assert_eq!(c(2, 0).style.up, Up::Middle);
    // 标题下面的粗线，正文的细线，单独改红的一段。
    let top = |r, k| c(r, k).style.edges[1].map(|e| (e.wide, e.ink.rgb));
    assert_eq!(top(1, 0), Some((2.0, [0, 0, 0])));
    assert_eq!(top(2, 0), Some((0.5, [0, 0, 0])));
    assert_eq!(top(2, 1), Some((3.0, [255, 0, 0])));
    assert_eq!(c(1, 1).style.edges[3].map(|e| e.wide), Some(3.0));
    assert_eq!(d.lacks.len(), 1, "{:?}", d.lacks);
    let p = convert(&b).unwrap();
    let book = super::super::xlsx::read(p).unwrap();
    let _ = book.into_pages();
}

/// 早先的一格：数是普通的双精度，各项的次序不一样。
#[test]
fn reads_cells_of_the_first_versions() {
    let mut b = vec![3, 2, 0, 0, 0x22, 0, 0, 0, 0, 0, 0, 0];
    b.extend(9u32.to_le_bytes());
    b.extend(2.5f64.to_le_bytes());
    assert!(grid::cell(&b).is_none());
    let r = grid::early(&b).unwrap();
    assert_eq!((r.style, r.plain), (Some(9), Some(2.5)));
    assert_eq!(grid::decimal(decimal(15, -1)), 1.5);
    let mut low = decimal(7, 2);
    low[15] |= 0x80;
    assert_eq!(grid::decimal(low), -700.0);
}

/// 一份 Keynote：版式上的图形，标题、正文，没用上的占位框，页码，讲稿，图表，转过的一组。
fn show() -> Vec<u8> {
    let at = |x: f32, y: f32, w: f32, h: f32, turn: f32| {
        m().m(1, m().p(1, x, y).p(2, w, h).n(3, 3).f(4, turn))
    };
    let corners = [(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)];
    let square = corners.iter().enumerate().fold(m(), |p, (i, c)| {
        p.m(1, m().n(1, if i == 0 { 1 } else { 2 }).p(2, c.0, c.1))
    });
    let square = square.m(1, m().n(1, 5)).m(1, m().n(1, 1).p(2, 0.0, 0.0));
    let source = m().n(1, 0).n(2, 0).m(5, m().p(2, 200.0, 50.0).m(3, square));
    let shape = |g: M, look: u64, path: M| m().m(1, g).r(2, look).m(3, path);
    let held = |g: M, text: u64, kind: u64| {
        m().m(1, m().m(1, shape(g, 30, source.clone())).r(2, text))
            .n(2, kind)
    };
    let star = m().m(3, m().n(1, 100).p(2, 5.0, 0.5).p(3, 60.0, 60.0));
    let chart = m()
        .n(1, 1)
        .n(5, 2)
        .m(
            7,
            m().s(1, "Q1")
                .s(1, "Q2")
                .s(2, "Nord")
                .s(2, "Süd")
                .m(3, m().m(1, m().d(1, 1.0)).m(1, m().d(1, 2.0)))
                .m(3, m().m(1, m().d(1, 3.0)).m(1, m())),
        )
        .r(9, 61);
    let all = vec![
        (1, 1, m().r(2, 2).m(3, m())),
        (
            2,
            2,
            m().r(2, 99)
                .m(3, m().r(2, 3).r(2, 4))
                .p(4, 800.0, 600.0)
                .r(5, 98),
        ),
        (3, 4, m().r(2, 5).n(4, 0).n(18, 1)),
        (4, 4, m().r(2, 6).n(4, 1).n(18, 0)),
        (
            5,
            5,
            m().r(1, 20)
                .r(5, 10)
                .r(6, 11)
                .r(7, 10)
                .r(7, 14)
                .r(7, 15)
                .r(17, 7)
                .r(20, 12)
                .r(27, 40)
                .r(30, 13),
        ),
        (6, 5, m().r(1, 20).r(17, 7)),
        (7, 6, m().r(1, 21).r(5, 16).r(7, 16).r(7, 17)),
        (10, 7, held(at(100.0, 50.0, 200.0, 50.0, 0.0), 41, 2)),
        (11, 7, held(at(0.0, 0.0, 9.0, 9.0, 0.0), 42, 3)),
        (12, 7, held(at(400.0, 570.0, 0.0, 0.0, 0.0), 43, 1)),
        (13, 7, held(at(0.0, 0.0, 9.0, 9.0, 0.0), 42, 4)),
        (
            14,
            3008,
            m().m(1, at(300.0, 300.0, 100.0, 100.0, 90.0)).r(2, 18),
        ),
        (
            15,
            5021,
            m().m(1, at(10.0, 400.0, 300.0, 150.0, 0.0)).m(10000, chart),
        ),
        (16, 7, held(at(0.0, 0.0, 700.0, 90.0, 0.0), 42, 2)),
        (
            17,
            3004,
            shape(at(0.0, 580.0, 800.0, 20.0, 0.0), 31, source.clone()),
        ),
        (18, 3004, shape(at(0.0, 0.0, 60.0, 60.0, 0.0), 31, star)),
        (20, 9, m().m(1, style("", 0)).m(11, m())),
        (
            21,
            9,
            m().m(1, style("", 0)).m(
                11,
                m().m(
                    1,
                    m().m(
                        2,
                        m().n(1, 0)
                            .m(2, m().m(1, rgb(0.0, 0.0, 0.0)).f(2, 0.0))
                            .m(2, m().m(1, rgb(0.0, 0.0, 1.0)).f(2, 1.0))
                            .m(5, m().f(2, 4.712_389)),
                    ),
                ),
            ),
        ),
        (
            30,
            2025,
            m().m(1, m().m(1, style("", 0)).m(11, m().m(1, m()))).m(
                11,
                m().n(2, 1)
                    .m(6, m().f(1, 4.0).f(2, 5.0).f(3, 6.0).f(4, 7.0)),
            ),
        ),
        (
            31,
            3015,
            m().m(1, style("", 0)).m(
                11,
                m().m(1, m().m(1, rgb(1.0, 0.0, 0.0)))
                    .f(3, 0.5)
                    .m(4, m().f(2, 90.0).f(3, 4.0).n(4, 2).f(5, 0.5)),
            ),
        ),
        (
            35,
            2022,
            m().m(1, style("", 0))
                .m(11, m().f(3, 20.0))
                .m(12, m().n(1, 2)),
        ),
        (40, 15, m().r(1, 44)),
        (
            41,
            2001,
            m().s(3, "Hallo\u{2028}Welt").m(5, track(&[(0, 35)])),
        ),
        (42, 2001, m().s(3, "")),
        (
            43,
            2001,
            m().s(3, "\u{FFFC}")
                .m(5, track(&[(0, 35)]))
                .m(9, track(&[(0, 45)])),
        ),
        (44, 2001, m().s(3, "Say this")),
        (45, 22, m()),
        (
            61,
            5023,
            m().m(10000, m().n(20, 0).n(21, 1).s(23, "Umsatz")),
        ),
    ];
    zipped(&[
        ("Index/Document.iwa", iwa(&all[..2])),
        ("Index/Slide.iwa", iwa(&all[2..])),
    ])
}

#[test]
fn reads_slides_with_their_layout_and_notes() {
    let b = show();
    assert!(sniff(&b));
    assert_eq!(is_sheet(&b), Some(false));
    let d = doc(&b);
    let Body::Show {
        size,
        slides,
        drawing: false,
    } = &d.body
    else {
        panic!("{d:?}")
    };
    assert_eq!(*size, (800.0, 600.0));
    assert_eq!(slides.len(), 2);
    let s = &slides[0];
    assert_eq!((s.name.as_str(), s.hidden), ("Hallo Welt", false));
    assert!(slides[1].hidden);
    assert_eq!(said(&s.notes[0]), "Say this");
    // 从上往下变，用版式的。
    let Some(Fill::Ramp { angle, stops, .. }) = &s.back else {
        panic!("{:?}", s.back)
    };
    assert!((angle.rem_euclid(360.0) - 90.0).abs() < 0.01, "{angle}");
    assert_eq!(stops[1].1.rgb, [0, 0, 255]);
    // 版式上的长条、标题、一组、图表、页码；空的占位框不画。
    assert_eq!(s.things.len(), 5, "{:#?}", s.things);
    let Thing::Shape(bar) = &s.things[0].thing else {
        panic!()
    };
    assert!(bar.path.is_none(), "方框不用写路径");
    assert_eq!(s.things[0].clear, 0.5);
    let shade = s.things[0].shade.unwrap();
    assert!(shade.x.abs() < 1e-9 && (shade.y + 4.0).abs() < 1e-9);
    let Thing::Shape(title) = &s.things[1].thing else {
        panic!()
    };
    assert_eq!((title.pad, title.up), ([4.0, 5.0, 6.0, 7.0], Up::Middle));
    assert!(matches!(title.text[0].runs[1], Run::Line));
    // 整组逆时针转了 90 度：左上角的星转到左下角。
    let Thing::Group(kids) = &s.things[2].thing else {
        panic!()
    };
    let at = kids[0].spot;
    assert!(
        (at.x - 300.0).abs() < 1e-6 && (at.y - 340.0).abs() < 1e-6,
        "{at:?}"
    );
    assert_eq!(kids[0].turn, -90.0);
    let Thing::Shape(star) = &kids[0].thing else {
        panic!()
    };
    assert_eq!(star.path.as_ref().unwrap().segs.len(), 11);
    let Thing::Chart(c) = &s.things[3].thing else {
        panic!()
    };
    assert_eq!(c.groups, ["Q1", "Q2"]);
    assert_eq!(
        c.series[0],
        ("Nord".into(), vec![Some(1.0), Some(3.0)], None)
    );
    assert_eq!(c.series[1].1, [Some(2.0), None]);
    assert_eq!((c.title.as_deref(), c.legend), (Some("Umsatz"), false));
    // 页码的框没有大小，字居中，往两边长。
    let Thing::Shape(n) = &s.things[4].thing else {
        panic!()
    };
    assert_eq!(nine::words(&n.text), "1");
    let at = s.things[4].spot;
    assert!((at.x + at.w / 2.0 - 400.0).abs() < 1e-6);
    assert_eq!(slides[1].things.len(), 1);
    assert!(d.lacks.is_empty(), "{:?}", d.lacks);
}

// ---- 2009 版 ----

const NS9: &str = r#"xmlns:sfa="http://developer.apple.com/namespaces/sfa" xmlns:sf="http://developer.apple.com/namespaces/sf" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance""#;

fn nine_pages() -> String {
    format!(
        r#"<?xml version="1.0"?><sl:document {NS9} xmlns:sl="http://developer.apple.com/namespaces/sl"><sl:stylesheet sfa:ID="S0"><sf:styles>
<sf:paragraphstyle sfa:ID="P1" sf:name="Heading 1" sf:ident="h1"><sf:property-map><sf:fontSize><sf:number sfa:number="20" sfa:type="f"/></sf:fontSize><sf:bold><sf:number sfa:number="1" sfa:type="i"/></sf:bold><sf:fontColor><sf:color xsi:type="sfa:calibrated-rgb-color-type" sfa:r="1" sfa:g="0" sfa:b="0" sfa:a="1"/></sf:fontColor></sf:property-map></sf:paragraphstyle>
<sf:paragraphstyle sfa:ID="P2" sf:name="Body" sf:ident="b"><sf:property-map><sf:fontSize><sf:number sfa:number="11" sfa:type="f"/></sf:fontSize><sf:lineSpacing><sf:linespacing sfa:ID="L" sf:amt="1.2" sf:mode="relative"/></sf:lineSpacing></sf:property-map></sf:paragraphstyle>
<sf:characterstyle sfa:ID="C1"><sf:property-map><sf:italic><sf:number sfa:number="1" sfa:type="i"/></sf:italic></sf:property-map></sf:characterstyle>
<sf:liststyle sfa:ID="L1" sf:ident="l"><sf:property-map><sf:listLevels><sf:mutable-array sfa:ID="A"><sf:list-level sf:type="text" sf:label-pos="10" sf:text-pos="30"><sf:text-label sf:type="decimal" sf:format="%L." sf:first="3"/></sf:list-level><sf:list-level sf:type="text" sf:label-pos="30" sf:text-pos="50"><sf:text-label sf:type="lower-alpha" sf:format="%P%L)" sf:first="1"/></sf:list-level></sf:mutable-array></sf:listLevels></sf:property-map></sf:liststyle>
</sf:styles></sl:stylesheet><sl:slprint-info sl:page-width="600" sl:page-height="800"><sl:page-margins sl:left="40" sl:right="41" sl:top="42" sl:bottom="43" sl:header="10" sl:footer="11"/></sl:slprint-info><sf:text-storage sf:kind="body"><sf:text-body><sf:section><sf:layout><sf:p sf:style="P1">Titel<sf:br/></sf:p><sf:p sf:style="P2">eins <sf:span sf:style="C1">zwei</sf:span> <sf:link href="https://example.com/">drei</sf:link><sf:tab/>vier<sf:lnbr/>f<sf:br/></sf:p><sf:p sf:style="P2" sf:list-style="L1">x<sf:br/></sf:p><sf:p sf:style="P2" sf:list-style="L1" sf:list-level="2">y<sf:br/></sf:p><sf:p sf:style="P2" sf:list-style="L1">z</sf:p></sf:layout></sf:section></sf:text-body></sf:text-storage></sl:document>"#
    )
}

#[test]
fn reads_the_xml_of_2009() {
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gz.write_all(nine_pages().as_bytes()).unwrap();
    let b = zipped(&[
        ("a.pages/index.xml.gz", gz.finish().unwrap()),
        ("a.pages/buildVersionHistory.plist", Vec::new()),
    ]);
    assert!(sniff(&b));
    let d = story(&b);
    let Body::Text { paper, story, .. } = &d.body else {
        unreachable!()
    };
    assert_eq!(paper.margin, [40.0, 42.0, 41.0, 43.0]);
    let lines: Vec<String> = story.iter().map(said).collect();
    // 收尾的换行不算，两截字中间的空格要留着。
    assert_eq!(lines, ["Titel", "eins zwei drei\tvier\nf", "x", "y", "z"]);
    assert_eq!(story[0].level, Some(1));
    assert_eq!(story[0].look.ink.unwrap().rgb, [255, 0, 0]);
    assert_eq!(story[1].form.lead, Some(Lead::Times(1.2)));
    let Run::Text { text, look, .. } = &story[1].runs[1] else {
        panic!()
    };
    assert_eq!((text.as_str(), look.italic), ("zwei", Some(true)));
    let label = |i: usize| story[i].label.clone().unwrap().text;
    assert_eq!([label(2), label(3), label(4)], ["3.", "3.a)", "4."]);
}

#[test]
fn tells_iwork_from_other_packages() {
    let other = zipped(&[("index.xml", b"<html/>".to_vec())]);
    assert!(!sniff(&other));
    assert!(!sniff(b"-----BEGIN PRIVATE KEY-----"));
    let locked = zipped(&[(".iwpv2", vec![1]), ("Index.zip", vec![0])]);
    assert!(sniff(&locked));
    let why = convert(&locked).err().unwrap().to_string();
    assert!(why.contains("\u{5BC6}\u{7801}"), "{why}");
}

/// 断在哪里都不能崩。
#[test]
fn survives_damage() {
    for b in [pages(), show()] {
        let f = Files::open(&b).unwrap();
        for n in [
            "Index/Document.iwa",
            "Index/Slide.iwa",
            "Index/Tables/T.iwa",
        ] {
            let Some(whole) = f.read(n) else { continue };
            for k in (0..whole.len()).step_by(37) {
                let mut torn = whole.clone();
                torn[k] ^= 0x55;
                let z = zipped(&[(n, torn), ("Index/Document.iwa ", Vec::new())]);
                if let Some(f) = Files::open(&z) {
                    let _ = newer::read(&f);
                }
            }
        }
    }
}

/// 换成的零件，正文和幻灯片各有各的样子。
#[test]
fn converts_to_office_parts() {
    let text = |p: &Package, n: &str| p.text(n).unwrap_or_default();
    let p = convert(&pages()).unwrap();
    let w = text(&p, "word/document.xml");
    for want in ["Über alles", "😀", "at the foot", "Datum", "€1,234.56"] {
        let all = format!("{w}{}", text(&p, "word/footnotes.xml"));
        assert!(all.contains(want), "{want}: {all}");
    }
    let p = convert(&show()).unwrap();
    assert!(p.has("ppt/slides/slide1.xml") || p.names().any(|n| n.starts_with("ppt/slides/")));
}
