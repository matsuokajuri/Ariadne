use std::sync::Arc;

use specular_core::{CancelToken, Source};
use specular_decode::DecodeRequest;
use specular_office::fixture::zip;

use super::parts::{Cut, Page};
use super::words::Words;

fn mask(bits: &[u32]) -> Vec<u8> {
    let v: u32 = bits.iter().map(|b| 1 << b).sum();
    [&[4], &v.to_le_bytes()[..]].concat()
}

fn word(s: &str) -> Vec<u8> {
    let u: Vec<u16> = s.encode_utf16().collect();
    let mut b = (u.len() as u16).to_le_bytes().to_vec();
    b.extend(u.iter().flat_map(|u| u.to_le_bytes()));
    b
}

fn sized(b: &[u8]) -> Vec<u8> {
    [&(b.len() as u32).to_le_bytes()[..], b].concat()
}

fn doubles(v: &[f64]) -> Vec<u8> {
    v.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn frame(kind: u16, set: &[u32], has: &[u32], fixed: &[u8], more: &[u8]) -> Vec<u8> {
    let (set, has) = (mask(set), mask(has));
    let head = 10 + set.len() + has.len();
    let at = head + fixed.len();
    let mut b = ((at + more.len()) as u32).to_le_bytes().to_vec();
    b.extend(kind.to_le_bytes());
    b.extend((if more.is_empty() { 0 } else { at as u32 }).to_le_bytes());
    [b, set, has, fixed.to_vec(), more.to_vec()].concat()
}

fn base(place: [f64; 4]) -> Vec<u8> {
    let mut b = vec![0; 4];
    b.extend(4_u16.to_le_bytes());
    b.extend(b"id-1");
    b.extend([0; 8]);
    b.extend(doubles(&place));
    b.extend([0; 5]);
    frame(0, &[3], &[], &b, &[])
}

fn object(kind: u8, frames: &[Vec<u8>]) -> Vec<u8> {
    let body = frames.concat();
    let mut b = vec![kind, 0, 0];
    b.extend((body.len() as u32 + 32).to_le_bytes());
    b.extend(body);
    b.extend([7; 32]);
    b
}

/// 一笔：从 `at` 出发，每步 `(dx, dy)`，三十二分之一个单位。
fn stroke(at: [f64; 2], steps: &[(i32, i32)], color: u32, size: f32, pen: i32) -> Vec<u8> {
    let step = |v: i32| (v.unsigned_abs() as u16 | u16::from(v < 0) << 15).to_le_bytes();
    let n = steps.len();
    let mut b = (n as u16 + 1).to_le_bytes().to_vec();
    b.extend(doubles(&at));
    for s in steps {
        b.extend(step(s.0));
        b.extend(step(s.1));
    }
    b.extend(0.5_f32.to_le_bytes());
    b.extend(vec![0; n * 2]);
    b.extend([0; 4]);
    b.extend(vec![0; n * 2]);
    b.extend(2_u16.to_le_bytes());
    let mut more = color.to_le_bytes().to_vec();
    more.extend(size.to_le_bytes());
    more.extend(pen.to_le_bytes());
    let ink = frame(1, &[0], &[2, 3, 7], &b, &more);
    object(1, &[base([0.0; 4]), ink])
}

fn text(
    s: &str,
    spans: &[(u32, u32, u32, Vec<u8>)],
    paras: &[(u32, u32, u32, Vec<u8>)],
) -> Vec<u8> {
    let u: Vec<u16> = s.encode_utf16().collect();
    let mut b = (u.len() as u32).to_le_bytes().to_vec();
    b.extend(u.iter().flat_map(|u| u.to_le_bytes()));
    for (list, gap) in [(spans, 4), (paras, 0)] {
        b.extend((list.len() as u32).to_le_bytes());
        for (kind, from, to, own) in list {
            b.extend((12 + gap as u16 + own.len() as u16).to_le_bytes());
            b.extend([*kind, *from, *to].iter().flat_map(|v| v.to_le_bytes()));
            b.extend(vec![0; gap]);
            b.extend(own);
        }
    }
    b.extend([0; 17]);
    b.extend([0; 10]);
    b
}

fn shape(place: [f64; 4], path: &[u8], has: &[u32], more: &[u8]) -> Vec<u8> {
    let mut b = vec![0; 4];
    b.extend(doubles(&place));
    b.extend([0; 4]);
    b.extend(sized(path));
    b.push(0);
    b.extend(doubles(&place));
    frame(7, &[], has, &b, more)
}

fn typed(place: [f64; 4], t: &[u8]) -> Vec<Vec<u8>> {
    let style = frame(6, &[], &[], &[0, 0, 0, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0], &[]);
    vec![base(place), style, shape(place, &[], &[0], &sized(t))]
}

fn page(objects: &[Vec<u8>], color: u32) -> Vec<u8> {
    let mut b = vec![0; 8];
    b.extend(mask(&[]));
    b.extend(mask(&[5]));
    for v in [0_u32, 800, 1000, 0, 0] {
        b.extend(v.to_le_bytes());
    }
    b.extend(word("p-1"));
    b.extend([0; 8]);
    b.extend(4000_u32.to_le_bytes());
    b.extend([0; 4]);
    let more = b.len() as u32;
    b.extend(color.to_le_bytes());
    let layers = b.len() as u32;
    b[0..4].copy_from_slice(&layers.to_le_bytes());
    b[4..8].copy_from_slice(&more.to_le_bytes());
    // 两层，前一层是隐藏的。
    b.extend([2, 0, 0, 0]);
    for hidden in [true, false] {
        let set = if hidden { mask(&[0]) } else { mask(&[]) };
        let head = 4 + 4 + set.len() + 5 + 4;
        b.extend((head as u32).to_le_bytes());
        b.extend([0; 4]);
        b.extend(&set);
        b.extend(mask(&[]));
        b.extend([0; 4]);
        let own: &[Vec<u8>] = if hidden {
            &[stroke([10.0, 900.0], &[(9000, 0)], 0xFFFF_0000, 40.0, -1)]
        } else {
            objects
        };
        b.extend((own.len() as u32).to_le_bytes());
        b.extend(own.concat());
        b.extend([7; 32]);
    }
    b.extend(b"Page for SAMSUNG S-Pen SDK");
    b
}

fn note(title: &str, body: &[u8]) -> Vec<u8> {
    let mut b = vec![0; 4];
    b.extend(mask(&[]));
    b.extend(mask(&[]));
    b.extend([0; 4]);
    b.extend(word("n-1"));
    b.extend([0; 20]);
    for v in [800_u32, 1000, 40, 40, 0] {
        b.extend(v.to_le_bytes());
    }
    b.extend(sized(&typed([0.0; 4], &text(title, &[], &[])).concat()));
    b.extend(sized(&typed([0.0; 4], body).concat()));
    b.extend(5_i32.to_le_bytes());
    b.extend(word(
        "com.samsung.android.sdk.pen.pen.preload.StraightHighlighter",
    ));
    b
}

fn media(names: &[(i32, &str)]) -> Vec<u8> {
    let mut b = 4000_u32.to_le_bytes().to_vec();
    b.extend((names.len() as u16).to_le_bytes());
    for (id, name) in names {
        let own = [&id.to_le_bytes()[..], &word(name), &[0; 13]].concat();
        b.extend(sized(&own));
    }
    b.extend(b"EOFX");
    b
}

fn sample(pages: &[Vec<u8>], note: &[u8]) -> Vec<u8> {
    let mut ids = vec![0; 32];
    ids.extend((pages.len() as u16).to_le_bytes());
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    for (i, p) in pages.iter().enumerate() {
        // 文件名的先后和页的先后相反。
        let name = format!("{}", 9 - i);
        ids.extend(word(&name));
        ids.extend([0; 32]);
        files.push((format!("{name}.page"), p.clone()));
    }
    let red = crate::pixels::Rgba {
        w: 2,
        h: 1,
        data: vec![255, 0, 0, 255, 0, 0, 255, 255],
    };
    let red = crate::office::draw::png(&red).unwrap();
    files.push(("media/red.png".into(), red));
    files.push(("media/mediaInfo.dat".into(), media(&[(3, "red.png")])));
    files.push(("pageIdInfo.dat".into(), ids));
    files.push(("note.note".into(), note.to_vec()));
    let files: Vec<(&str, &[u8])> = files.iter().map(|f| (f.0.as_str(), &f.1[..])).collect();
    zip(&files)
}

/// 每页的文字，和按八百宽看的颜色。
struct Seen {
    texts: Vec<String>,
    sheets: Vec<(usize, usize, Vec<u8>)>,
    told: Vec<String>,
}

fn see(b: Vec<u8>) -> Seen {
    let s = super::open(&Arc::new(Source::from_vec("a.sdocx", b)));
    let s = s.expect("三星笔记").expect("能打开");
    let none = CancelToken::new();
    let mut out = Seen {
        texts: Vec::new(),
        sheets: Vec::new(),
        told: crate::remarks::of(&*s),
    };
    for i in 0..s.page_count() {
        let page = if i > 0 {
            s.open_page(i).unwrap()
        } else {
            Arc::clone(&s)
        };
        let t = page.page_text(&none).unwrap();
        out.texts
            .push(t.map_or(String::new(), |t| t.chars.iter().collect()));
        let d = page.decode(&DecodeRequest::full(4), &none).unwrap();
        let p = &d.planes[0];
        let (w, h) = (d.width as usize, d.height as usize);
        // 一行可能比画面宽，多出来的不要。
        let rows = p.data.chunks(p.stride).take(h);
        let data = rows.flat_map(|r| &r[..p.stride.min(w * (p.stride / w))]);
        out.sheets.push((w, h, data.copied().collect()));
    }
    out
}

impl Seen {
    fn at(&self, page: usize, x: f64, y: f64) -> [u8; 3] {
        let (w, h, d) = &self.sheets[page];
        let (x, y) = (
            (x / 800.0 * *w as f64) as usize,
            (y / 1000.0 * *h as f64) as usize,
        );
        let n = d.len() / (w * h);
        let at = (y.min(h - 1) * w + x.min(w - 1)) * n;
        [d[at], d[at + 1], d[at + 2]]
    }
}

#[test]
fn ink_pictures_shapes_and_boxes() {
    let blue = stroke(
        [100.0, 100.0],
        &[(3200, 0), (3200, 0)],
        0xFF00_00FF,
        20.0,
        -1,
    );
    let mark = stroke([100.0, 200.0], &[(6400, 0)], 0x80FF_FF00, 40.0, 5);
    let place = [100.0, 300.0, 300.0, 400.0];
    let fill = [&[2_u8, 0][..], &3_i32.to_le_bytes(), &[0; 36]].concat();
    let picture = object(3, &[base(place), shape(place, &[], &[5], &sized(&fill))]);
    // 一个绿底、红边的方块。
    let place = [400.0, 300.0, 600.0, 400.0];
    let mut path = 5_u32.to_le_bytes().to_vec();
    for (verb, x, y) in [
        (1, 400.0, 300.0),
        (2, 600.0, 300.0),
        (2, 600.0, 400.0),
        (2, 400.0, 400.0),
    ] {
        path.push(verb);
        path.extend(doubles(&[x, y]));
    }
    path.push(6);
    let plain = |c: u32| [&[1, 0][..], &c.to_le_bytes(), &[0; 12]].concat();
    let green = [&[1][..], &plain(0xFF00_FF00)].concat();
    let line = |c: u32| [&[1, 0, 0][..], &c.to_le_bytes(), &[0; 12]].concat();
    let style = |c: u32| {
        let look = [&16_f32.to_le_bytes()[..], &[0; 8]].concat();
        let more = [sized(&line(c)), sized(&look)].concat();
        frame(
            6,
            &[],
            &[2, 3],
            &[0, 0, 0, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0],
            &more,
        )
    };
    let square = object(
        7,
        &[
            base(place),
            style(0xFFFF_0000),
            shape(place, &path, &[5], &sized(&green)),
        ],
    );
    let mut own = vec![0, 0, 0];
    own.extend(doubles(&[100.0, 500.0, 600.0, 500.0]));
    own.extend([0; 68]);
    let rule = object(
        8,
        &[
            base([0.0; 4]),
            style(0xFF00_00FF),
            frame(8, &[], &[], &own, &[]),
        ],
    );
    let boxed = object(
        2,
        &typed([100.0, 600.0, 700.0, 700.0], &text("在框里 box", &[], &[])),
    );
    let page = page(&[blue, mark, picture, square, rule, boxed], 0xFFFF_F0E0);
    let got = see(sample(&[page], &note("题目", &text("", &[], &[]))));
    assert_eq!(got.sheets.len(), 1);
    assert_eq!(got.at(0, 700.0, 50.0), [255, 240, 224]);
    assert_eq!(got.at(0, 200.0, 100.0), [0, 0, 255]);
    // 荧光笔下面的底色透得出来。
    let [r, g, b] = got.at(0, 200.0, 200.0);
    assert!(r > 240 && g > 230 && b < 130, "{r} {g} {b}");
    assert!(got.at(0, 120.0, 350.0)[0] > 200 && got.at(0, 280.0, 350.0)[2] > 200);
    assert_eq!(got.at(0, 500.0, 350.0), [0, 255, 0]);
    assert_eq!(got.at(0, 500.0, 303.0), [255, 0, 0]);
    assert_eq!(got.at(0, 300.0, 500.0), [0, 0, 255]);
    // 隐藏的那层不画。
    assert_eq!(got.at(0, 100.0, 900.0), [255, 240, 224]);
    assert!(got.texts[0].contains("在框里 box"), "{}", got.texts[0]);
    assert!(got.told.is_empty(), "{:?}", got.told);
}

#[test]
fn typed_words_run_over_the_pages() {
    let long = "很长的一段字。".repeat(60);
    let s = format!("标题\n第一项\n第二项\n{long}\n{long}\n末尾");
    let spans = [
        (1, 0, 2, 0xFFFF_0000_u32.to_le_bytes().to_vec()),
        (3, 0, 2, 40_f32.to_le_bytes().to_vec()),
        (5, 0, 2, vec![1, 0]),
    ];
    let numbered = [4_u32, 0, 0, 0]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect::<Vec<u8>>();
    let paras = [(5, 1, 3, numbered)];
    let first = page(&[], 0xFFFF_FFFF);
    let blank = page(&[], 0xFFFF_FFFF);
    let got = see(sample(
        &[first, blank],
        &note("", &text(&s, &spans, &paras)),
    ));
    assert!(got.sheets.len() >= 2, "{}", got.sheets.len());
    let all = got.texts.join("\n");
    let flat: String = all.chars().filter(|c| !c.is_whitespace()).collect();
    assert!(flat.starts_with("标题1.第一项2.第二项很长"), "{all}");
    assert!(flat.ends_with("末尾"), "{all}");
    assert_eq!(flat.matches("很长的一段字。").count(), 120);
    assert_eq!(got.told, ["文字按近似的位置排列"]);
}

#[test]
fn tables_and_things_that_cannot_be_shown() {
    let rec = |set: &[u32], has: &[u32], fixed: &[u8], more: &[u8]| {
        let (s, h) = (mask(set), mask(has));
        let at = 4 + s.len() + h.len() + fixed.len();
        [&(at as u32).to_le_bytes()[..], &s, &h, fixed, more].concat()
    };
    let cell = |n: u32, s: &str, back: u32| {
        let mut b: Vec<u8> = [n, 1, 1, back]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        b.extend([0; 33]);
        b.extend(sized(&typed([0.0; 4], &text(s, &[], &[])).concat()));
        rec(&[0], &[], &b, &[])
    };
    let mut row = 50_f32.to_le_bytes().to_vec();
    row.extend([0; 4]);
    row.extend(2_u32.to_le_bytes());
    row.extend(sized(&cell(0, "左格", 0xFF00_FF00)));
    row.extend(sized(&cell(1, "右格", 0xFFFF_FF00)));
    let row = rec(&[], &[], &row, &[]);
    let mut more = 2_u32.to_le_bytes().to_vec();
    more.extend([100_f32, 300.0].iter().flat_map(|v| v.to_le_bytes()));
    more.extend(1_u32.to_le_bytes());
    more.extend(sized(&row));
    let place = [100.0, 100.0, 500.0, 200.0];
    let table = object(22, &[base(place), frame(22, &[], &[2, 3], &[], &more)]);
    let voice = object(10, &[base(place)]);
    let mut cut = page(&[table, voice], 0);
    let whole = see(sample(&[cut.clone()], &note("", &text("", &[], &[]))));
    assert_eq!(whole.at(0, 195.0, 195.0), [0, 255, 0]);
    assert_eq!(whole.at(0, 490.0, 195.0), [255, 255, 0]);
    assert!(whole.texts[0].contains("左格") && whole.texts[0].contains("右格"));
    assert_eq!(whole.told, ["1 个嵌入对象未显示"]);
    // 后面断掉的，前面的照样画。
    cut.truncate(cut.len() - 80);
    let part = see(sample(&[cut], &note("", &text("", &[], &[]))));
    assert_eq!(part.at(0, 195.0, 195.0), [0, 255, 0]);
    assert!(
        part.told.contains(&"文件不完整，末尾数据缺失".to_owned()),
        "{:?}",
        part.told
    );
}

#[test]
fn cut_anywhere_never_panics() {
    let p = page(&[stroke([1.0, 1.0], &[(5, 5)], 0xFF00_0000, 2.0, -1)], 0);
    for n in 0..p.len() {
        let _ = Page::read(&p[..n]);
    }
    let t = text(
        "a\n😀b",
        &[(1, 0, 9, vec![0; 4]), (3, 2, 4, vec![0; 4])],
        &[(2, 0, 9, vec![1; 8])],
    );
    for n in 0..t.len() {
        let _ = Words::read(&t[..n]);
    }
    assert_eq!(Words::read(&t).unwrap().text(), "a\n😀b");
    assert!(Cut::new(&[1, 2]).u32().is_none());
    let other = Arc::new(Source::from_vec("a.sdocx", zip(&[("a.txt", b"x")])));
    assert!(super::open(&other).is_none());
}
