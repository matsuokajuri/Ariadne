use std::io::Write as _;

use specular_core::CancelToken;
use specular_decode::DecodeRequest;

use super::*;

/// 照某个版本的写法拼文件。
struct Make(u16);

impl Make {
    fn word(&self, v: u32) -> Vec<u8> {
        if self.0 < 600 {
            (v as u16).to_le_bytes().to_vec()
        } else {
            v.to_le_bytes().to_vec()
        }
    }

    /// 英寸。
    fn coord(&self, v: f64) -> Vec<u8> {
        if self.0 < 600 {
            ((v * 1000.0) as i16).to_le_bytes().to_vec()
        } else {
            ((v * 254_000.0) as i32).to_le_bytes().to_vec()
        }
    }

    fn coords(&self, v: &[f64]) -> Vec<u8> {
        v.iter().flat_map(|v| self.coord(*v)).collect()
    }

    fn color(&self, model: u16, v: [u8; 4]) -> Vec<u8> {
        match self.0 {
            ..400 => [&[model as u8][..], &v].concat(),
            400..500 => {
                let v = v.iter().flat_map(|v| u16::from(*v).to_le_bytes());
                let mut b = model.to_le_bytes().to_vec();
                b.extend(v);
                b.extend([0; 2]);
                b
            }
            _ => [&model.to_le_bytes()[..], &[0; 6], &v].concat(),
        }
    }

    fn solid(&self, id: u32, model: u16, v: [u8; 4]) -> Vec<u8> {
        let mut b = id.to_le_bytes().to_vec();
        if self.0 >= 1300 {
            b.extend([0; 8]);
        }
        b.extend(1u16.to_le_bytes());
        b.extend(vec![0; if self.0 >= 1300 { 13 } else { 2 }]);
        b.extend(self.color(model, v));
        chunk(b"fild", &b)
    }

    fn blend(&self, id: u32, kind: u8, angle: f64, stops: &[(u16, [u8; 4])]) -> Vec<u8> {
        let mut b = id.to_le_bytes().to_vec();
        b.extend(2u16.to_le_bytes());
        b.extend([0; 2]);
        b.push(kind);
        b.extend([0; 19]);
        b.extend(0i32.to_le_bytes());
        b.extend(((angle * 1e6) as i32).to_le_bytes());
        b.extend([0; 8]);
        b.extend([0; 2]);
        b.extend(self.word(0));
        b.extend([50, 0]);
        b.extend(self.word(stops.len() as u32));
        for (at, c) in stops {
            b.extend(self.color(5, *c));
            b.extend(self.word((*at).into()));
        }
        chunk(b"fild", &b)
    }

    fn line(&self, id: u32, kind: u16, width: f64, dashes: &[u16], arrow: u32) -> Vec<u8> {
        let mut b = id.to_le_bytes().to_vec();
        if self.0 >= 1300 {
            // 前面可以先有别的几项。
            b.extend([7, 0, 0, 0, 3, 0, 0, 0, 9, 9, 9]);
            b.extend([1, 0, 0, 0, 99, 0, 0, 0]);
        }
        for v in [kind, 1, 1] {
            b.extend(v.to_le_bytes());
        }
        if (600..1300).contains(&self.0) {
            b.extend([0; 2]);
        }
        b.extend(self.coord(width));
        b.extend(100u16.to_le_bytes());
        if self.0 >= 600 {
            b.extend([0; 2]);
        }
        b.extend(self.word(0));
        b.extend(vec![
            0;
            match self.0 {
                1300.. => 46,
                600.. => 52,
                _ => 0,
            }
        ]);
        b.extend(self.color(5, [255, 0, 0, 0]));
        b.extend(vec![0; if self.0 < 600 { 10 } else { 16 }]);
        let from = b.len();
        b.extend((dashes.len() as u16).to_le_bytes());
        b.extend(dashes.iter().flat_map(|d| d.to_le_bytes()));
        b.resize(from + if self.0 < 600 { 20 } else { 22 }, 0);
        b.extend(0u32.to_le_bytes());
        b.extend(arrow.to_le_bytes());
        chunk(b"outl", &b)
    }

    /// 一条 `loda`：是什么，有哪几项。
    fn loda(&self, what: u32, args: &[(u32, Vec<u8>)]) -> Vec<u8> {
        let one = self.word(0).len();
        let head = one * 5;
        let n = args.len();
        let mut data: Vec<u8> = Vec::new();
        let mut at = Vec::new();
        for (_, b) in args {
            at.extend(self.word((head + data.len()) as u32));
            data.extend(b);
        }
        let starts = head + data.len();
        let kinds: Vec<u8> = (args.iter().rev()).flat_map(|a| self.word(a.0)).collect();
        let all = starts + n * one * 2;
        let mut b: Vec<u8> = [all, n, starts, starts + n * one]
            .iter()
            .flat_map(|v| self.word(*v as u32))
            .collect();
        b.extend(self.word(what));
        b.extend(data);
        b.extend(at);
        b.extend(kinds);
        chunk(b"loda", &b)
    }

    fn place(&self, v: [f64; 6]) -> Vec<u8> {
        let one = self.word(0).len();
        let mut b = Vec::new();
        for v in [0, 1, one * 3] {
            b.extend(self.word(v as u32));
        }
        b.extend(self.word((one * 4) as u32));
        if self.0 >= 1300 {
            b.extend([0; 8]);
        }
        b.extend(8u16.to_le_bytes());
        if self.0 >= 600 {
            b.extend([0; 6]);
        }
        for (i, v) in v.iter().enumerate() {
            let per = if self.0 < 600 { 1000.0 } else { 254_000.0 };
            if self.0 >= 500 {
                let v = if i % 3 == 2 { v * per } else { *v };
                b.extend(v.to_le_bytes());
            } else {
                let v = if i % 3 == 2 { v * 1000.0 } else { v * 65536.0 };
                b.extend((v as i32).to_le_bytes());
            }
        }
        list(b"trfl", &[chunk(b"trfd", &b)])
    }

    fn object(&self, id: u32, what: u32, args: &[(u32, Vec<u8>)], at: [f64; 6]) -> Vec<u8> {
        let inner = [
            chunk(b"spnd", &self.word(id)),
            list(b"lgob", &[self.loda(what, args), self.place(at)]),
        ];
        list(b"obj ", &inner)
    }

    fn curve(&self, dots: &[([f64; 2], u8)]) -> Vec<u8> {
        let mut b = (dots.len() as u16).to_le_bytes().to_vec();
        b.extend([0; 2]);
        for (d, _) in dots {
            b.extend(self.coords(d));
        }
        b.extend(dots.iter().map(|d| d.1));
        b
    }

    fn size(&self, w: f64, h: f64) -> Vec<u8> {
        let mut b = vec![
            0;
            match self.0 {
                1300.. => 12,
                900.. => 4,
                600..700 => 0x1C,
                _ => 0,
            }
        ];
        if self.0 < 400 {
            b.extend([0; 2]);
            b.extend(self.coords(&[0.0, 0.0]));
        }
        b.extend(self.coords(&[w, h]));
        chunk(b"mcfg", &b)
    }

    fn file(&self, parts: &[Vec<u8>]) -> Vec<u8> {
        let letter = match self.0 / 100 {
            3 => b' ',
            n @ 4..=9 => b'0' + n as u8,
            n => b'A' + n as u8 - 10,
        };
        let mut all = vec![chunk(b"vrsn", &self.0.to_le_bytes())];
        all.extend_from_slice(parts);
        let body = [&[b'C', b'D', b'R', letter][..], &all.concat()].concat();
        chunk(b"RIFF", &body)
    }
}

const SAME: [f64; 6] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0];

fn chunk(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut b = kind.to_vec();
    b.extend((body.len() as u32).to_le_bytes());
    b.extend_from_slice(body);
    if b.len() % 2 == 1 {
        b.push(0);
    }
    b
}

fn list(kind: &[u8; 4], parts: &[Vec<u8>]) -> Vec<u8> {
    chunk(b"LIST", &[&kind[..], &parts.concat()].concat())
}

fn flags(v: u32) -> Vec<u8> {
    chunk(b"flgs", &v.to_le_bytes())
}

fn page(parts: &[Vec<u8>]) -> Vec<u8> {
    let layer = [&[flags(0x0001_0000)], parts].concat();
    list(b"page", &[flags(0), list(b"layr", &layer)])
}

fn id(v: u32) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}

fn shown(name: &str, b: Vec<u8>) -> Arc<dyn Session> {
    let source = Arc::new(Source::from_vec(name, b));
    open(&source).unwrap().unwrap()
}

/// 一页里横竖几分之几处的颜色。
fn seen(s: &dyn Session) -> impl Fn(f64, f64) -> [u8; 3] + use<> {
    let r = s.decode(&DecodeRequest::full(1), &CancelToken::new());
    let p = crate::pixels::shown(s, r.unwrap()).unwrap();
    move |x, y| {
        let (x, y) = (x * f64::from(p.w), y * f64::from(p.h));
        let i = (y as usize * p.w as usize + x as usize) * 4;
        [p.data[i], p.data[i + 1], p.data[i + 2]]
    }
}

fn near(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 6)
}

const RED: [u8; 4] = [0, 0, 255, 0];
const GREEN: [u8; 4] = [0, 255, 0, 0];
const BLUE: [u8; 4] = [255, 0, 0, 0];

#[test]
fn shapes_and_paints() {
    let m = Make(700);
    let square = m.coords(&[2.0, 2.0, 0.0]);
    let line = m.curve(&[([0.0, 0.0], 0), ([4.0, 0.0], 0x40)]);
    let arrow = {
        let mut b = id(5);
        b.extend([0; 4]);
        b.extend(3u16.to_le_bytes());
        b.extend([0; 4]);
        b.extend([0, 0x40, 0x48, 0]);
        // 先写竖的，再写横的。
        for d in [[0.0, -3.0], [6.0, 0.0], [0.0, 3.0]] {
            b.extend(m.coords(&d));
        }
        chunk(b"arrw", &b)
    };
    let picture = {
        let mut b = id(9);
        b.extend([0; 50]);
        // 左下角是红的，右上角是蓝的，别处是白的。
        b.extend(id(1));
        b.extend([0; 4]);
        b.extend([2, 0, 0, 0, 2, 0, 0, 0]);
        b.extend([0; 4]);
        b.extend(id(24));
        b.extend([0; 4]);
        b.extend(id(16));
        b.extend([0; 32]);
        b.extend([0, 0, 255, 255, 255, 255, 0, 0]);
        b.extend([255, 255, 255, 255, 0, 0, 0, 0]);
        chunk(b"bmp ", &b)
    };
    let held = {
        let mut b = m.coords(&[0.0, 0.0, 2.0, 2.0]);
        b.extend([0; 32]);
        b.extend(id(9));
        b.extend([0; 8]);
        b
    };
    let parts = [
        m.size(10.0, 10.0),
        m.solid(1, 5, RED),
        m.solid(2, 5, GREEN),
        m.blend(3, 1, 0.0, &[(0, RED), (100, BLUE)]),
        m.blend(4, 2, 0.0, &[(0, RED), (100, BLUE)]),
        m.blend(6, 3, 0.0, &[(0, RED), (100, BLUE)]),
        m.blend(7, 4, 0.0, &[(0, RED), (100, BLUE)]),
        m.line(1, 1, 0.1, &[], 0),
        m.line(2, 2, 0.2, &[], 5),
        arrow,
        picture,
        list(
            b"page",
            &[
                flags(0x0010_0000),
                list(
                    b"layr",
                    &[m.object(9, 1, &[(0x1E, square.clone()), (0x14, id(1))], SAME)],
                ),
            ],
        ),
        page(&[
            // 先写的在上面：绿的盖住红的。
            m.object(
                1,
                1,
                &[
                    (0x14, id(2)),
                    (0x1E, m.coords(&[1.0, 1.0, 0.0])),
                    (0x0A, id(1)),
                ],
                [1.0, 0.0, -5.0, 0.0, 1.0, 3.0],
            ),
            m.object(
                2,
                1,
                &[(0x14, id(1)), (0x1E, square.clone())],
                [1.0, 0.0, -5.0, 0.0, 1.0, 3.0],
            ),
            list(
                b"grp ",
                &[
                    m.object(
                        3,
                        1,
                        &[(0x14, id(3)), (0x1E, square.clone())],
                        [1.0, 0.0, -2.0, 0.0, 1.0, 3.0],
                    ),
                    m.object(
                        4,
                        1,
                        &[(0x14, id(4)), (0x1E, square.clone())],
                        [1.0, 0.0, 1.0, 0.0, 1.0, 3.0],
                    ),
                ],
            ),
            m.object(
                5,
                1,
                &[(0x14, id(6)), (0x1E, square.clone())],
                [1.0, 0.0, -5.0, 0.0, 1.0, 0.0],
            ),
            m.object(
                6,
                1,
                &[(0x14, id(7)), (0x1E, square.clone())],
                [1.0, 0.0, -2.0, 0.0, 1.0, 0.0],
            ),
            m.object(
                7,
                3,
                &[(0x0A, id(2)), (0x1E, line)],
                [1.0, 0.0, -4.0, 0.0, 1.0, -3.0],
            ),
            m.object(8, 5, &[(0x1E, held)], [1.0, 0.0, 1.0, 0.0, 1.0, 0.0]),
        ]),
        list(
            b"page",
            &[
                flags(0),
                // 藏起来的一层。
                list(
                    b"layr",
                    &[
                        flags(0x100),
                        m.object(20, 1, &[(0x1E, square), (0x14, id(1))], SAME),
                    ],
                ),
                list(
                    b"layr",
                    &[
                        flags(0x0001_0000),
                        m.object(
                            21,
                            2,
                            &[
                                (0x1E, [m.coords(&[4.0, 4.0]), vec![0; 12]].concat()),
                                (0x14, id(2)),
                                (0x1F40, [&[0; 10][..], &500u16.to_le_bytes()].concat()),
                            ],
                            [1.0, 0.0, -2.0, 0.0, 1.0, -2.0],
                        ),
                    ],
                ),
            ],
        ),
    ];
    let s = shown("a.cdr", m.file(&parts));
    assert_eq!(s.page_count(), 2);
    let at = seen(&*s);
    let (red, green, blue) = ([255, 0, 0], [0, 255, 0], [0, 0, 255]);
    // 页面正中是原点，往上是正的。
    let spot = |x: f64, y: f64| at((x + 5.0) / 10.0, (5.0 - y) / 10.0);
    assert!(near(spot(-4.5, 3.5), green), "{:?}", spot(-4.5, 3.5));
    assert!(near(spot(-3.5, 4.5), red));
    // 直的渐变从左到右。
    let (l, r) = (spot(-1.95, 4.0), spot(-0.05, 4.0));
    assert!(l[0] > 240 && r[2] > 240, "{l:?} {r:?}");
    // 圆的渐变，中间是后一种颜色。
    let (c, e) = (spot(2.0, 4.0), spot(1.05, 4.95));
    assert!(c[2] > 240 && e[0] > 240, "{c:?} {e:?}");
    // 绕着转的，朝右的一边是后一种颜色。
    let (r, l) = (spot(-3.1, 1.02), spot(-4.9, 1.02));
    assert!(r[2] > 230 && l[0] > 230, "{r:?} {l:?}");
    let (c, e) = (spot(-1.0, 1.0), spot(-1.95, 1.0));
    assert!(c[2] > 230 && e[0] > 230, "{c:?} {e:?}");
    // 线和箭头：线宽 0.2，箭头的尖在线的一头，单位是两倍线宽。
    assert!(near(spot(-3.0, -3.0), blue));
    assert_eq!(spot(-3.0, -3.3), [255; 3]);
    assert!(near(spot(-2.0, -3.3), blue), "{:?}", spot(-2.0, -3.3));
    assert_eq!(spot(-0.05, -3.2), [255; 3]);
    // 图片从最下面一行写起。
    assert!(near(spot(1.3, 0.3), red), "{:?}", spot(1.3, 0.3));
    assert!(near(spot(2.7, 1.7), blue));
    assert_eq!(spot(1.3, 1.7), [255; 3]);
    let two = s.open_page(1).unwrap();
    let at = seen(&*two);
    assert!(near(at(0.5, 0.5), [127, 255, 127]), "{:?}", at(0.5, 0.5));
    assert_eq!(at(0.32, 0.32), [255; 3]);
    let told = crate::missing(&*s, false);
    assert_eq!(told, ["文字排版和部分填充为近似效果"]);
}

/// 7 以后的样式表：一种字体、一种颜色、一种对齐。
fn sheet(m: &Make, font: u16) -> Vec<u8> {
    let new = m.0 >= 1300;
    let mut b = id(1);
    // 填充
    b.extend([id(1), id(7), id(0), id(2)].concat());
    b.extend(vec![0; if new { 48 } else { 0 }]);
    b.extend(id(0));
    // 字体
    b.extend([id(1), id(8)].concat());
    b.extend(vec![0; if m.0 < 1000 { 12 } else { 20 }]);
    b.extend(font.to_le_bytes());
    b.extend([0; 2]);
    b.extend([0; 8]);
    b.extend(m.coord(1.0));
    b.extend(vec![0; if m.0 >= 1000 { 8 } else { 0 }]);
    b.extend(id(0x1000));
    b.extend([0; 8]);
    // 对齐：居中
    b.extend([id(1), id(9), id(0), id(2)].concat());
    // 行距
    b.extend([id(1), id(10), id(0), id(0), id(0), id(0), id(0)].concat());
    b.extend([id(1_500_000), id(0), id(0), id(0), id(0), id(0), id(0)].concat());
    for _ in 0..3 {
        b.extend(id(0));
    }
    // 缩进、断字、首字下沉
    for _ in 0..3 {
        b.extend(id(0));
    }
    if m.0 > 800 {
        b.extend(id(0));
    }
    b.extend([id(2), id(30), id(0), id(0), id(0), id(2)].concat());
    b.extend(if m.0 >= 1200 {
        &b"a\0b\0"[..]
    } else {
        &b"ab"[..]
    });
    b.extend([id(7), id(0), id(8), id(9), id(10), id(0)].concat());
    if m.0 > 800 {
        b.extend(id(0));
    }
    // 末尾垫一点，凑够一条记录的长度。
    b.extend([0; 16]);
    list(b"stlt", &[b])
}

fn font(m: &Make, n: u16, name: &str) -> Vec<u8> {
    let mut b = n.to_le_bytes().to_vec();
    b.extend(0u16.to_le_bytes());
    b.extend([0; 14]);
    if m.0 >= 1200 {
        b.extend(name.encode_utf16().flat_map(u16::to_le_bytes));
        b.extend([0; 2]);
    } else {
        b.extend(name.as_bytes());
        b.push(0);
    }
    chunk(b"font", &b)
}

#[test]
fn words_with_styles() {
    let m = Make(1200);
    let story = {
        let mut b = id(0);
        b.extend([0; 32]);
        b.extend(id(1));
        b.extend(id(77));
        b.extend([0; 48]);
        b.extend(id(0));
        b.extend([0; 34]);
        b.extend(id(1));
        b.extend(id(30));
        b.push(0);
        // 第二种样子：小一半，绿的。
        b.extend(id(2));
        b.extend([0; 4]);
        b.extend([3, 0, 0x44, 0]);
        b.extend(m.coord(0.5));
        b.extend(id(3));
        let text = "Ab\r中文x";
        let marks = [0u64, 0, 0, 1, 1, 0x0002_0000];
        b.extend(id(6));
        b.extend(marks.iter().flat_map(|m| m.to_le_bytes()));
        let mut raw = Vec::new();
        for c in text.chars() {
            if c.is_ascii() {
                raw.push(c as u8);
            } else {
                raw.extend((c as u16).to_le_bytes());
            }
        }
        b.extend(id(raw.len() as u32));
        b.extend(raw);
        b.push(0);
        chunk(b"txsm", &b)
    };
    let inner = page(&[m.object(
        77,
        4,
        &[(0x1E, m.coords(&[0.0, 0.0])), (0xC8, id(30))],
        [1.0, 0.0, 0.0, 0.0, 1.0, 1.0],
    )]);
    // 整页压缩起来，长度另放一处。
    let packed = {
        let (mut flat, mut lengths) = (Vec::new(), Vec::new());
        squeeze(&inner, &mut flat, &mut lengths);
        let zip = |b: &[u8]| {
            let level = flate2::Compression::fast();
            let mut z = flate2::write::ZlibEncoder::new(Vec::new(), level);
            z.write_all(b).unwrap();
            z.finish().unwrap()
        };
        let first = zip(&flat);
        let lengths: Vec<u8> = lengths.into_iter().flat_map(u32::to_le_bytes).collect();
        let mut b = b"cmpr".to_vec();
        b.extend((first.len() as u32).to_le_bytes());
        b.extend([0; 12]);
        b.extend(b"CPng\x01\0\x04\0");
        b.extend(first);
        b.extend(zip(&lengths));
        chunk(b"LIST", &b)
    };
    let parts = [
        m.size(10.0, 10.0),
        font(&m, 4, "Arial"),
        m.solid(2, 2, [0, 0, 0, 100]),
        m.solid(3, 5, GREEN),
        sheet(&m, 4),
        story,
        packed,
    ];
    let s = shown("字.cdr", m.file(&parts));
    let text = s.page_text(&CancelToken::new()).unwrap().unwrap();
    let text: String = text.chars.iter().collect();
    assert_eq!(text.split_whitespace().collect::<Vec<_>>(), ["Ab", "中文x"]);
    let at = seen(&*s);
    let ink = |x: std::ops::Range<i32>, y: std::ops::Range<i32>| {
        let dots = y.flat_map(|y| x.clone().map(move |x| (x, y)));
        let mut all = dots.map(|(x, y)| at(f64::from(x) / 200.0, f64::from(y) / 200.0));
        let dark = all.clone().any(|c| c[0] < 80 && c[1] < 80);
        (dark, all.any(|c| c[1] > 200 && c[0] < 90))
    };
    // 居中：原点（正中、偏上一英寸）左右都有字。
    assert_eq!(ink(85..99, 64..80), (true, false));
    assert_eq!(ink(101..115, 64..80), (true, false));
    // 第二行低 1.8 英寸，末尾的字母是绿的。
    assert_eq!(ink(120..135, 100..118), (false, true));
}

/// 把一层层的块换成长度写在别处的写法。
fn squeeze(b: &[u8], out: &mut Vec<u8>, lengths: &mut Vec<u32>) {
    let mut at = 0;
    while at + 8 <= b.len() {
        let len = u32::from_le_bytes(b[at + 4..at + 8].try_into().unwrap()) as usize;
        let body = &b[at + 8..at + 8 + len];
        out.extend(&b[at..at + 4]);
        let slot = lengths.len();
        out.extend((slot as u32).to_le_bytes());
        lengths.push(0);
        let from = out.len();
        if &b[at..at + 4] == b"LIST" {
            out.extend(&body[..4]);
            squeeze(&body[4..], out, lengths);
        } else {
            out.extend(body);
        }
        lengths[slot] = (out.len() - from) as u32;
        at += 8 + len;
        while b.get(at) == Some(&0) {
            at += 1;
        }
    }
}

#[test]
fn a_package_with_parts_aside() {
    let m = Make(1700);
    let mut aside = Vec::new();
    // 大的块放到旁边去，只留下在哪儿。
    let mut away = |b: Vec<u8>| {
        let (kind, body) = (b[..4].to_vec(), b[8..].to_vec());
        let stub: Vec<u8> = [0u32, body.len() as u32, aside.len() as u32, 0]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect();
        aside.extend(body);
        chunk(kind.as_slice().try_into().unwrap(), &stub)
    };
    let square = {
        // 新的用双精度写，圆角按短边的一半算。
        let mut b: Vec<u8> = [4.0 * 254_000.0, 4.0 * 254_000.0, 1.0, 1.0]
            .iter()
            .flat_map(|v: &f64| v.to_le_bytes())
            .collect();
        b.extend([0; 8]);
        for r in [0.0f64, 0.0, 0.0, 1.0] {
            b.extend(r.to_le_bytes());
            b.extend([0; 16]);
        }
        b
    };
    let story = {
        let told = |s: &str| [&id(s.len() as u32)[..], s.as_bytes()].concat();
        let mut b = id(1);
        b.extend([0; 37]);
        b.extend(id(1));
        b.extend(id(42));
        b.extend([0; 48 + 4 + 8]);
        b.extend(id(1));
        b.extend(id(0));
        b.extend([0; 2]);
        b.extend(told(
            r#"{"character":{"latin":{"font":"Arial","size":"127000","weight":"4096"},
               "fill":{"type":"1","primaryColor":"RGB255,USER,0,0,255,100,0"}}}"#,
        ));
        b.extend(id(0));
        b.extend(id(2));
        b.extend([0; 16]);
        b.extend(told("Hi"));
        b.push(0);
        chunk(b"txsm", &b)
    };
    let own = m.object(
        1,
        1,
        &[(0x1E, square), (0x14, id(1))],
        [1.0, 0.0, -2.0, 0.0, 1.0, -2.0],
    );
    let frame = [&[0; 4][..], &m.coords(&[3.0, 2.0])].concat();
    let text = m.object(42, 6, &[(0x1E, frame)], [1.0, 0.0, -4.5, 0.0, 1.0, 4.5]);
    let parts = [
        m.size(10.0, 10.0),
        away(m.solid(1, 5, RED)),
        away(story),
        page(&[own, text]),
    ];
    let root = m.file(&parts);
    let zip = specular_office::fixture::zip(&[
        ("content/root.dat", &root),
        ("content/dataFileList.dat", b"data1.dat\n"),
        ("content/data/data1.dat", &aside),
    ]);
    let s = shown("新.cdr", zip);
    let at = seen(&*s);
    assert!(near(at(0.5, 0.5), [255, 0, 0]), "{:?}", at(0.5, 0.5));
    // 只有原点那个角（左下）是圆的。
    assert_eq!(at(0.31, 0.69), [255; 3]);
    assert!(near(at(0.69, 0.69), [255, 0, 0]));
    let text = s.page_text(&CancelToken::new()).unwrap().unwrap();
    assert_eq!(text.chars.iter().collect::<String>().trim(), "Hi");
}

#[test]
fn early_files_hold_everything_in_place() {
    let m = Make(300);
    let fill = [&[1u8][..], &m.color(4, [255, 0, 0, 0])].concat();
    let place = {
        let mut b = vec![0; 10];
        b.extend(12u16.to_le_bytes());
        for v in [65536, 0, 1000, 0, 65536, 1000] {
            b.extend(i32::to_le_bytes(v));
        }
        b
    };
    let inner = m.loda(
        0,
        &[
            (0x1E, m.coords(&[1.0, 1.0, 0.0])),
            (0x14, fill),
            (0x64, place),
        ],
    );
    let words = m.loda(3, &[(0x1E, m.coords(&[0.0, 0.0]))]);
    let parts = [
        m.size(4.0, 4.0),
        page(&[list(b"obj ", &[inner]), list(b"obj ", &[words])]),
    ];
    let s = shown("旧.cdr", m.file(&parts));
    let at = seen(&*s);
    assert!(
        near(at(0.875, 0.125), [0, 255, 255]),
        "{:?}",
        at(0.875, 0.125)
    );
    assert_eq!(at(0.6, 0.4), [255; 3]);
    let told = crate::missing(&*s, false);
    assert_eq!(told[0], "1 段文字未显示");
}

#[test]
fn an_exchange_file() {
    let m = Make(700);
    let tag = |id: u8, b: &[u8]| {
        let len = (b.len() as u16 + 3).to_le_bytes();
        [&[id][..], &len, b].concat()
    };
    let end = vec![255u8];
    let command = |code: i16, b: &[u8]| {
        let size = (b.len() as i16 + 4).to_le_bytes();
        [&size[..], &code.to_le_bytes(), b].concat()
    };
    let bounds = m.coords(&[0.0, 0.0, 4.0, 4.0]);
    let fill = [&1u16.to_le_bytes()[..], &tag(1, &[1, 0, 0, 0]), &end].concat();
    let paint = [&[1u8][..], &tag(1, &fill), &end].concat();
    let mut spec = m.coords(&[1.0, 1.0, 2.0, 2.0, 0.0]);
    spec.extend([0; 4]);
    let boxed = [tag(1, &paint), tag(2, &spec), end.clone()].concat();
    let body = [
        command(
            9,
            &[tag(1, &[&[0; 6][..], &bounds].concat()), end.clone()].concat(),
        ),
        command(68, &boxed),
        command(10, &[]),
    ]
    .concat();
    let mut head = vec![b' '; 48];
    head.extend(b"2   4 1   0   ");
    head.extend([0; 2 + 8 + 12]);
    let index_at = head.len();
    assert_eq!(index_at, 84);
    head.extend([0; 12]);
    head.extend(&bounds);
    // 前面 12 个字节是文件头，每块前面还有 8 个。
    let first = 12 + 8 + head.len();
    let page = chunk(b"page", &body);
    let colors = chunk(
        b"rclr",
        &[
            &1u16.to_le_bytes()[..],
            &tag(1, &[5, 0]),
            &tag(2, &[0, 0, 255]),
            &end,
        ]
        .concat(),
    );
    let colors_at = first + page.len();
    let pages_at = colors_at + colors.len();
    let pages = {
        let mut b = 1u16.to_le_bytes().to_vec();
        b.extend(16u16.to_le_bytes());
        b.extend((first as u32).to_le_bytes());
        b.extend([0; 12]);
        chunk(b"ixpg", &b)
    };
    let index_from = pages_at + pages.len();
    let index = {
        let mut b = vec![0; 4];
        b.extend(2u16.to_le_bytes());
        for at in [pages_at, colors_at] {
            b.extend([0; 2]);
            b.extend((at as u32).to_le_bytes());
        }
        chunk(b"ixmr", &b)
    };
    head[index_at..index_at + 4].copy_from_slice(&(index_from as u32).to_le_bytes());
    let body = [
        b"CMX1".to_vec(),
        chunk(b"cont", &head),
        page,
        colors,
        pages,
        index,
    ]
    .concat();
    let s = shown("a.cmx", chunk(b"RIFF", &body));
    let at = seen(&*s);
    assert!(near(at(0.25, 0.75), [0, 0, 255]), "{:?}", at(0.25, 0.75));
    assert_eq!(at(0.75, 0.25), [255; 3]);
}

#[test]
fn nothing_to_draw_is_left_to_the_preview() {
    let m = Make(900);
    let none = m.file(&[m.size(4.0, 4.0), page(&[])]);
    let source = Arc::new(Source::from_vec("空.cdr", none));
    assert!(open(&source).is_none());
    // 截断在哪儿都不能出错。
    let whole = m.file(&[
        m.size(4.0, 4.0),
        m.solid(1, 5, RED),
        page(&[m.object(1, 1, &[(0x1E, m.coords(&[1.0; 6])), (0x14, id(1))], SAME)]),
    ]);
    for n in 0..whole.len() {
        let _ = read(&whole[..n]);
    }
}

#[test]
fn curves_through_knots() {
    use shapes::{closed, curve, spline};
    let m = Make(900);
    let mut b = 5u16.to_le_bytes().to_vec();
    b.extend([0; 4]);
    for d in [[0.0, 0.0], [1.0, 1.0], [2.0, 1.0], [3.0, 1.0], [4.0, 0.0]] {
        b.extend(m.coords(&d));
    }
    b.extend([0; 16]);
    b.extend(id(1));
    let p = spline(&mut chunks::Bytes::new(&b, 900)).unwrap();
    // 五个点、三次：两段曲线，两头落在头尾的点上。
    assert_eq!(p.elements().len(), 3);
    let end = p.current_position().unwrap();
    assert!((end.x - 4.0).abs() < 1e-9 && end.y.abs() < 1e-9);
    // 正中间：四分之一、二分之一、四分之一。
    let specular_drawpage::kurbo::PathEl::CurveTo(_, _, mid) = p.elements()[1] else {
        panic!()
    };
    assert!((mid.x - 2.0).abs() < 1e-9 && (mid.y - 1.0).abs() < 1e-9);
    // 没有首尾相接的不填。
    let open = curve(&[[0.0; 2], [1.0, 0.0], [1.0, 1.0]], &[0, 0x40, 0x40]);
    assert!(closed(&open).is_empty());
    let shut = curve(&[[0.0; 2], [1.0, 0.0], [1.0, 1.0]], &[0, 0x40, 0x48]);
    assert!(!closed(&shut).is_empty());
}
