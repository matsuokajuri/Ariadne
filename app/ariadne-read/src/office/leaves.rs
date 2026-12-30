//! 手写笔记换成的 PDF：一页页的笔迹、文字、图片，和铺在下面的别的 PDF 的页。
//!
//! 页面上的坐标从左上角数起，往下是正的。

use std::fmt::Write as _;

use super::ofd::{Font, put_picture, put_pixels};
use super::pdf::{Id, Pdf, num, nums, string};
use crate::pixels::Rgba;

/// 铺在一页下面的一页 PDF 或者一张图：对象的编号，和它多宽多高（图片是零）。
pub type Under = (Id, [f64; 2]);

pub struct Leaves {
    pdf: Pdf,
    fonts: Vec<(String, Font)>,
    /// 每页用到的图片和别的页面，都放在一起。
    forms: Vec<Id>,
    /// 透明度，和是不是荧光笔。
    states: Vec<(u8, bool)>,
    /// 渐变和铺满的图案。
    patterns: Vec<Id>,
    shared: Id,
    tree: Id,
    kids: String,
    count: usize,
}

impl Leaves {
    pub fn new() -> Leaves {
        let mut pdf = Pdf::default();
        let (shared, tree) = (pdf.reserve(), pdf.reserve());
        Leaves {
            pdf,
            fonts: Vec::new(),
            forms: Vec::new(),
            states: Vec::new(),
            patterns: Vec::new(),
            shared,
            tree,
            kids: String::new(),
            count: 0,
        }
    }

    /// 一页：多宽多高，在纸上缩放多少，画了些什么。
    pub fn page(&mut self, [w, h]: [f64; 2], k: f64, body: &str) {
        let (shared, tree) = (self.shared, self.tree);
        let o = format!(
            "{} cm 1 J 1 j\n{body}",
            nums(&[k, 0.0, 0.0, -k, 0.0, h * k])
        );
        let body = self.pdf.stream("", o.as_bytes());
        let id = self.pdf.add(format!(
            "<</Type/Page/Parent {tree} 0 R/MediaBox[0 0 {} {}]/Resources {shared} 0 R\
             /Contents {body} 0 R>>",
            num(w * k),
            num(h * k)
        ));
        let _ = write!(self.kids, "{id} 0 R ");
        self.count += 1;
    }

    pub fn finish(mut self, maker: &str, title: &str) -> Vec<u8> {
        let (n, kids) = (self.count, &self.kids);
        let tree = format!("<</Type/Pages/Count {n}/Kids[{kids}]>>");
        self.pdf.put(self.tree, tree);
        let own = self.resources();
        self.pdf.put(self.shared, own);
        let title = match title {
            "" => String::new(),
            t => format!("/Title{}", string(t)),
        };
        let info = self
            .pdf
            .add(format!("<</Creator{}{title}>>", string(maker)));
        let tree = self.tree;
        let root = self.pdf.add(format!("<</Type/Catalog/Pages {tree} 0 R>>"));
        self.pdf.finish(root, info)
    }

    fn resources(&mut self) -> String {
        let mut o = String::from("<</Font<<");
        for (i, (_, f)) in self.fonts.iter().enumerate() {
            for (n, id) in f.letters.write(&mut self.pdf).into_iter().enumerate() {
                let _ = write!(o, "/F{i}_{n} {id} 0 R");
            }
        }
        o.push_str(">>/XObject<<");
        for (i, id) in self.forms.iter().enumerate() {
            let _ = write!(o, "/X{i} {id} 0 R");
        }
        o.push_str(">>/ExtGState<<");
        for (i, (alpha, marker)) in self.states.iter().enumerate() {
            let a = num(f64::from(*alpha) / 255.0);
            let mode = if *marker { "Multiply" } else { "Normal" };
            let _ = write!(o, "/G{i}<</ca {a}/CA {a}/BM/{mode}>>");
        }
        o.push_str(">>/Pattern<<");
        for (i, id) in self.patterns.iter().enumerate() {
            let _ = write!(o, "/P{i} {id} 0 R");
        }
        o + ">>>>"
    }

    /// 另外往里放东西。
    pub fn pdf(&mut self) -> &mut Pdf {
        &mut self.pdf
    }

    /// 所有页面共用的那份资源。
    pub fn shared(&self) -> Id {
        self.shared
    }

    pub fn pattern(&mut self, id: Id) -> usize {
        self.patterns.push(id);
        self.patterns.len() - 1
    }

    /// 解开了的一张图。
    pub fn pixels(&mut self, p: &Rgba) -> Id {
        put_pixels(&mut self.pdf, p, None)
    }

    /// 别的 PDF 里的几页。
    pub fn taken(&mut self, b: &[u8], pages: &[usize]) -> Option<Vec<Option<Under>>> {
        let got = specular_pdf::embed::take(b, pages, self.pdf.next())?;
        for o in got.objects {
            self.pdf.add(o);
        }
        Some(got.pages)
    }

    pub fn picture(&mut self, b: &[u8]) -> Option<Id> {
        put_picture(&mut self.pdf, b, None)
    }

    pub fn form(&mut self, id: Id) -> usize {
        let known = self.forms.iter().position(|f| *f == id);
        known.unwrap_or_else(|| {
            self.forms.push(id);
            self.forms.len() - 1
        })
    }

    /// 放一页 PDF 或者一张图，占这么大一块。
    pub fn place(&mut self, (id, [w, h]): Under, [l, t, r, b]: [f64; 4], o: &mut String) {
        let n = self.form(id);
        // 图片一格见方，PDF 的页按点算。
        let (w, h) = if w > 0.0 { (w, h) } else { (1.0, 1.0) };
        let to = nums(&[(r - l) / w, 0.0, 0.0, (t - b) / h, l, b]);
        let _ = writeln!(o, "q {to} cm /X{n} Do Q");
    }

    pub fn state(&mut self, alpha: u8, marker: bool) -> usize {
        let s = (alpha, marker);
        let known = self.states.iter().position(|o| *o == s);
        known.unwrap_or_else(|| {
            self.states.push(s);
            self.states.len() - 1
        })
    }

    /// 一种字体的编号。`name` 只用来认是不是同一种。
    pub fn font(&mut self, name: &str, make: impl FnOnce() -> Font) -> usize {
        let known = self.fonts.iter().position(|f| f.0 == name);
        known.unwrap_or_else(|| {
            self.fonts.push((name.to_owned(), make()));
            self.fonts.len() - 1
        })
    }

    /// 一个字占多宽，按一个字高算。
    pub fn wide(&mut self, font: usize, c: char) -> f64 {
        let l = self.fonts[font].1.letter(None, c.encode_utf8(&mut [0; 4]));
        l.width
    }

    /// 写一个字（在 `BT` 和 `ET` 之间），返回它占多宽。
    pub fn letter(
        &mut self,
        font: usize,
        c: char,
        size: f64,
        [x, base]: [f64; 2],
        o: &mut String,
    ) -> f64 {
        let l = self.fonts[font].1.letter(None, c.encode_utf8(&mut [0; 4]));
        let lean = if l.upright { size * 0.2 } else { 0.0 };
        // 找到的字体不够粗，描一圈边。
        let thick = if l.thin { "2 Tr 30 w" } else { "0 Tr" };
        let to = nums(&[size, 0.0, lean, -size, x, base]);
        let _ = write!(
            o,
            "/F{font}_{} 1 Tf {thick} {to} Tm <{:02X}> Tj ",
            l.set, l.code
        );
        l.width * size
    }
}
