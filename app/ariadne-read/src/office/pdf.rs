//! 在内存里拼一份 PDF。自己画页面的文档换成它，查找、复制、目录和链接就都和 PDF 一样。

use std::collections::HashMap;
use std::fmt::Write;
use std::io::Write as _;

use specular_drawpage::kurbo::{Affine, BezPath, PathEl};

/// 一个对象的编号。
pub type Id = usize;

#[derive(Default)]
pub struct Pdf(Vec<Vec<u8>>);

impl Pdf {
    /// 先要一个编号，内容以后再给。
    pub fn reserve(&mut self) -> Id {
        self.0.push(b"null".to_vec());
        self.0.len()
    }

    /// 下一个加进来的对象会是几号。
    pub fn next(&self) -> Id {
        self.0.len() + 1
    }

    pub fn put(&mut self, id: Id, body: impl Into<Vec<u8>>) {
        self.0[id - 1] = body.into();
    }

    pub fn add(&mut self, body: impl Into<Vec<u8>>) -> Id {
        self.0.push(body.into());
        self.0.len()
    }

    /// `data` 原样放进去，怎么压缩的写在 `dict` 里。
    pub fn raw(&mut self, dict: &str, data: &[u8]) -> Id {
        let mut b = format!("<<{dict}/Length {}>>stream\n", data.len()).into_bytes();
        b.extend_from_slice(data);
        b.extend_from_slice(b"\nendstream");
        self.add(b)
    }

    pub fn stream(&mut self, dict: &str, data: &[u8]) -> Id {
        let id = self.reserve();
        self.fill(id, dict, data);
        id
    }

    /// 给要好了编号的一个流填上内容。
    pub fn fill(&mut self, id: Id, dict: &str, data: &[u8]) {
        let level = flate2::Compression::fast();
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), level);
        // 写进内存，不会出错。
        let _ = z.write_all(data);
        let packed = z.finish().unwrap_or_default();
        let head = format!(
            "<<{dict}/Filter/FlateDecode/Length {}>>stream\n",
            packed.len()
        );
        self.put(id, [head.as_bytes(), &packed, b"\nendstream"].concat());
    }

    pub fn finish(self, root: Id, info: Id) -> Vec<u8> {
        let mut out = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
        let mut at = Vec::with_capacity(self.0.len());
        for (i, body) in self.0.iter().enumerate() {
            at.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
            out.extend_from_slice(body);
            out.extend_from_slice(b"\nendobj\n");
        }
        let xref = out.len();
        let mut end = format!("xref\n0 {}\n0000000000 65535 f \n", at.len() + 1);
        for a in &at {
            let _ = writeln!(end, "{a:010} 00000 n ");
        }
        let _ = write!(
            end,
            "trailer\n<</Size {}/Root {root} 0 R/Info {info} 0 R>>\nstartxref\n{xref}\n%%EOF\n",
            at.len() + 1
        );
        out.extend_from_slice(end.as_bytes());
        out
    }
}

/// 一段文字，写成 UTF-16。
pub fn string(s: &str) -> String {
    let mut o = String::from("<FEFF");
    for u in s.encode_utf16() {
        let _ = write!(o, "{u:04X}");
    }
    o.push('>');
    o
}

/// 数写短一点：最多四位小数，不带多余的零。
pub fn num(v: f64) -> String {
    let v = if v.is_finite() {
        v.clamp(-1e7, 1e7)
    } else {
        0.0
    };
    let mut s = format!("{v:.4}");
    while s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        s.pop();
    }
    if s == "-0" { "0".into() } else { s }
}

pub fn nums(v: &[f64]) -> String {
    let mut s = String::new();
    for (i, v) in v.iter().enumerate() {
        if i > 0 {
            s.push(' ');
        }
        s.push_str(&num(*v));
    }
    s
}

pub fn matrix(m: Affine) -> String {
    nums(&m.as_coeffs())
}

/// 路径，先照 `m` 变换。
pub fn path(p: &BezPath, m: Affine) -> String {
    let mut o = String::new();
    let mut last = specular_drawpage::kurbo::Point::ZERO;
    for e in p.elements() {
        match m * *e {
            PathEl::MoveTo(a) => {
                let _ = write!(o, "{} m ", nums(&[a.x, a.y]));
                last = a;
            }
            PathEl::LineTo(a) => {
                let _ = write!(o, "{} l ", nums(&[a.x, a.y]));
                last = a;
            }
            PathEl::QuadTo(a, b) => {
                let (c, d) = (last + (a - last) * (2.0 / 3.0), b + (a - b) * (2.0 / 3.0));
                let _ = write!(o, "{} c ", nums(&[c.x, c.y, d.x, d.y, b.x, b.y]));
                last = b;
            }
            PathEl::CurveTo(a, b, c) => {
                let _ = write!(o, "{} c ", nums(&[a.x, a.y, b.x, b.y, c.x, c.y]));
                last = c;
            }
            PathEl::ClosePath => o.push_str("h "),
        }
    }
    o
}

/// 一个字形：轮廓和宽都按一千分之一个字算，向上为正。
pub struct Glyph {
    pub path: BezPath,
    pub width: f64,
}

/// 用过的字形，写成 PDF 里“自己画每个字”的字体。原来的字体常常只留了用到的字，缺这缺那，
/// 直接放进 PDF 不一定认得；画好了的轮廓总是对的。
#[derive(Default)]
pub struct Letters {
    known: HashMap<(u64, Box<str>), usize>,
    all: Vec<(String, f64, Box<str>)>,
}

/// 一份字体最多编多少个字。
const EACH: usize = 256;

impl Letters {
    /// `id` 是哪个字形，代表的文字是 `text`；没见过的才叫 `make`。给出在第几份字体里、编号多少。
    pub fn code(&mut self, id: u64, text: &str, make: impl FnOnce() -> Glyph) -> (usize, u8) {
        let n = match self.known.get(&(id, text.into())) {
            Some(n) => *n,
            None => {
                let g = make();
                let n = self.all.len();
                self.all
                    .push((path(&g.path, Affine::IDENTITY), g.width, text.into()));
                self.known.insert((id, text.into()), n);
                n
            }
        };
        (n / EACH, (n % EACH) as u8)
    }

    /// 写进 `pdf`，每份字体一个编号。
    pub fn write(&self, pdf: &mut Pdf) -> Vec<Id> {
        let part = |glyphs: &[(String, f64, Box<str>)]| {
            let (mut procs, mut names, mut widths) = (String::new(), String::new(), String::new());
            let mut map = String::from(
                "/CIDInit/ProcSet findresource begin 12 dict begin begincmap/CMapName/A def\
                 /CMapType 2 def 1 begincodespacerange<00><FF>endcodespacerange\n",
            );
            for (i, (path, width, text)) in glyphs.iter().enumerate() {
                let w = num(*width);
                let body = format!("{w} 0 -1000 -1000 3000 3000 d1 {path}f");
                let id = pdf.stream("", body.as_bytes());
                let _ = write!(procs, "/g{i} {id} 0 R");
                let _ = write!(names, "/g{i}");
                let _ = write!(widths, "{w} ");
                let _ = write!(map, "1 beginbfchar<{i:02X}><");
                for u in text.encode_utf16() {
                    let _ = write!(map, "{u:04X}");
                }
                map.push_str(">endbfchar\n");
            }
            map.push_str("endcmap end end");
            let map = pdf.stream("", map.as_bytes());
            pdf.add(format!(
                "<</Type/Font/Subtype/Type3/FontMatrix[.001 0 0 .001 0 0]\
                 /FontBBox[0 -200 1000 900]/FirstChar 0/LastChar {}/Widths[{widths}]\
                 /Encoding<</Differences[0{names}]>>/CharProcs<<{procs}>>/Resources<<>>\
                 /ToUnicode {map} 0 R>>",
                glyphs.len() - 1
            ))
        };
        self.all.chunks(EACH).map(part).collect()
    }
}
