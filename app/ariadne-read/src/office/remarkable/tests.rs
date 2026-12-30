use specular_office::fixture::zip;

use super::*;

fn head(version: u8) -> Vec<u8> {
    let mut b = format!("reMarkable .lines file, version={version}").into_bytes();
    b.resize(43, b' ');
    b
}

fn dots(all: &[[f32; 6]]) -> Vec<u8> {
    all.iter().flatten().flat_map(|v| v.to_le_bytes()).collect()
}

#[test]
fn the_older_ones() {
    for version in [3, 5] {
        let mut b = head(version);
        // 一层，两笔：圆珠笔，和擦过的地方。
        for v in [1u32, 2, 15, 0, 0] {
            b.extend(v.to_le_bytes());
        }
        let line = |b: &mut Vec<u8>| {
            b.extend(2f32.to_le_bytes());
            if version == 5 {
                b.extend([0; 4]);
            }
            b.extend(2u32.to_le_bytes());
            b.extend(dots(&[
                [10.0, 20.0, 0.0, 0.0, 2.0, 0.5],
                [30.0, 40.0, 0.0, 0.0, 2.0, 0.5],
            ]));
        };
        line(&mut b);
        for v in [6u32, 0, 0] {
            b.extend(v.to_le_bytes());
        }
        line(&mut b);
        let p = tree::read(&b).unwrap();
        assert_eq!((p.strokes.len(), p.torn, p.middle), (2, false, false));
        assert_eq!((p.strokes[0].dots[1].x, p.strokes[0].size), (30.0, 2.0));
        assert!(p.strokes[1].hidden());
        assert!(tree::read(&b[..60]).unwrap().torn);
        let source = Arc::new(Source::from_vec("a.rm", b));
        let s = open(&source).unwrap().unwrap();
        assert_eq!(s.page_count(), 1);
    }
    assert!(tree::read(&head(4)).is_none());
}

// ---------------------------------------------------------------- 第六版

fn varint(mut v: u64) -> Vec<u8> {
    let mut out = Vec::new();
    while v >= 0x80 {
        out.push(v as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
    out
}

fn id(n: u64, (a, b): (u8, u64)) -> Vec<u8> {
    [varint(n << 4 | 0xF), vec![a], varint(b)].concat()
}

fn long(n: u64, v: u32) -> Vec<u8> {
    [varint(n << 4 | 4), v.to_le_bytes().to_vec()].concat()
}

fn part(n: u64, own: &[u8]) -> Vec<u8> {
    let size = (own.len() as u32).to_le_bytes().to_vec();
    [varint(n << 4 | 0xC), size, own.to_vec()].concat()
}

fn block(kind: u8, version: u8, own: &[Vec<u8>]) -> Vec<u8> {
    let own = own.concat();
    let size = (own.len() as u32).to_le_bytes().to_vec();
    [size, vec![0, 1, version, kind], own].concat()
}

fn latest(n: u64, value: Vec<u8>) -> Vec<u8> {
    part(n, &[id(1, (1, 1)), value].concat())
}

fn run(own: (u8, u64), after: (u8, u64), text: Option<&str>, gone: u32) -> Vec<u8> {
    let mut all = [id(2, own), id(3, after), id(4, (0, 0)), long(5, gone)].concat();
    if let Some(t) = text {
        let t = [varint(t.len() as u64), vec![1], t.as_bytes().to_vec()].concat();
        all.extend(part(6, &t));
    }
    part(0, &all)
}

fn sixth() -> Vec<u8> {
    let mut b = head(6);
    let layer = (0, 11);
    let group = (1, 20);
    b.extend(block(
        1,
        1,
        &[
            id(1, layer),
            id(2, layer),
            vec![0x31, 1],
            part(4, &id(1, (0, 1))),
        ],
    ));
    b.extend(block(2, 1, &[id(1, layer), latest(3, vec![0x21, 1])]));
    // 跟着第二段文字走的一组。
    b.extend(block(
        2,
        1,
        &[
            id(1, group),
            latest(3, vec![0x21, 1]),
            latest(7, id(2, (1, 104))),
            latest(10, long(2, 5f32.to_bits())),
        ],
    ));
    let value = [vec![2], id(2, group)].concat();
    b.extend(block(
        4,
        1,
        &[id(1, layer), id(2, (1, 30)), part(6, &value)],
    ));
    let line = |tool: u32| {
        let mut dots = Vec::new();
        for (x, y) in [(-100f32, 50f32), (100.0, 60.0)] {
            dots.extend(x.to_le_bytes());
            dots.extend(y.to_le_bytes());
            dots.extend([4, 0, 8, 0, 0, 255]);
        }
        let size = [varint(3 << 4 | 8), 2f64.to_le_bytes().to_vec()].concat();
        let tint = long(8, 0x80FF_0001);
        [
            vec![3],
            long(1, tool),
            long(2, 9),
            size,
            long(4, 0),
            part(5, &dots),
            tint,
        ]
        .concat()
    };
    for (up, tool) in [(layer, 17), (group, 18)] {
        b.extend(block(
            5,
            2,
            &[id(1, up), id(2, (1, 40)), part(6, &line(tool))],
        ));
    }
    // “ab\ncd”，中间后来插了一个“X”，又删掉了一段。
    let runs = [
        vec![3],
        run((1, 100), (0, 0), Some("ab\ncd"), 0),
        run((1, 110), (1, 100), Some("X"), 0),
        run((1, 120), (1, 101), None, 3),
    ];
    let style = [vec![1, 102], id(1, (1, 1)), part(2, &[17, 2])].concat();
    let looks = [vec![1], style].concat();
    let text = [part(1, &part(1, &runs.concat())), part(2, &part(1, &looks))];
    let mut at = Vec::new();
    at.extend((-468f64).to_le_bytes());
    at.extend(234f64.to_le_bytes());
    b.extend(block(
        7,
        1,
        &[
            id(1, (0, 0)),
            part(2, &text.concat()),
            part(3, &at),
            long(4, 936f32.to_bits()),
        ],
    ));
    b
}

#[test]
fn the_newest() {
    let b = sixth();
    let p = tree::read(&b).unwrap();
    let text: Vec<_> = p.text.iter().map(|t| (t.style, &*t.text)).collect();
    assert_eq!(text, [(1, "aXb"), (2, "cd")]);
    assert_eq!((p.strokes.len(), p.torn, p.text_wide), (2, false, 936.0));
    let s = &p.strokes[0];
    assert_eq!(
        (s.dots[0].width, s.dots[0].press, s.own),
        (2.0, 1.0, Some([255, 0, 1, 128]))
    );
    assert_eq!(s.at, [0.0, 0.0]);
    // 第二段比第一段低一行。
    assert_eq!(p.strokes[1].at, [5.0, 234.0 + 70.0]);
    for i in 0..b.len() {
        let mut b = b.clone();
        b[i] ^= 0xFF;
        tree::read(&b);
        tree::read(&b[..i]);
    }
}

#[test]
fn whole_notebooks() {
    let page = sixth();
    let list = br#"{"fileType":"notebook","cPages":{"pages":[
        {"id":"q","idx":{"value":"bb"}},{"id":"gone","deleted":{"value":1}},{"id":"p","idx":{"value":"ba"}}]}}"#;
    let b = zip(&[
        ("u.content", list),
        (
            "u.metadata",
            "{\"visibleName\":\"\u{672C}\u{5B50}\"}".as_bytes(),
        ),
        ("u/p.rm", &page),
    ]);
    let source = Arc::new(Source::from_vec("a.rmdoc", b));
    let s = open(&source).unwrap().unwrap();
    assert_eq!(s.page_count(), 2);
}
