//! Xournal 和 Xournal++ 的手写笔记（`.xoj`、`.xopp`）：gzip 压缩的 XML，新的也可能是 ZIP。
//! 一页一页写进 PDF，笔迹、文字、图片、公式都是矢量的；给 PDF 写的批注，把那份 PDF 的页铺在下面。

use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::Read as _;
use std::path::PathBuf;
use std::sync::Arc;

use base64::Engine as _;
use specular_core::Source;
use specular_decode::{Format, Result, Session};

use super::ofd::{Font, put_picture};
use super::pdf::{Id, Pdf, num, nums, string};
use super::xml::{self, El, Package};

/// 解开以后最多读多少。
const MOST: u64 = 1 << 30;
const MOST_PAGES: usize = 10_000;

pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let b = source.bytes();
    let mut held = None;
    let mut torn = false;
    let text = if b.starts_with(b"PK") {
        let pkg = Package::open(b.to_vec())?;
        let text = pkg.text("content.xml")?;
        torn = pkg.torn();
        held = Some(pkg);
        text
    } else if b.starts_with(&[0x1F, 0x8B]) {
        let mut out = Vec::new();
        let all = flate2::read::GzDecoder::new(b)
            .take(MOST)
            .read_to_end(&mut out);
        torn = all.is_err();
        String::from_utf8_lossy(&out).into_owned()
    } else {
        String::from_utf8_lossy(b).into_owned()
    };
    let start = text.find("<xournal")?;
    let Some(root) = xml::parse(&text[start..]) else {
        return Some(Err(crate::broken()));
    };
    let mut book = Book::new(source, held);
    let Some(pdf) = book.write(&root) else {
        return Some(Err(crate::broken()));
    };
    let mut told = Vec::new();
    if torn {
        told.push(t!("文件不完整，末尾数据缺失").to_owned());
    }
    if !book.lost.is_empty() {
        let names = ariadne_lang::sentences(&book.lost);
        told.push(tf!("未找到作为背景的文件：{names}", names = names));
    }
    if book.pictures > 0 {
        told.push(tf!("{n} 张图片未显示", n = book.pictures));
    }
    let made = source.path().with_extension("pdf");
    let made = Arc::new(Source::from_vec(made, pdf));
    crate::remarks::put(&made, told);
    Some(crate::registry().open_as(made, Format::Pdf))
}

/// 铺在一页下面的一页 PDF 或者一张图：对象的编号，和它多宽多高。
type Under = (Id, [f64; 2]);

struct Book<'a> {
    source: &'a Source,
    held: Option<Package>,
    pdf: Pdf,
    fonts: Vec<(String, Font)>,
    /// 每页用到的图片和别的页面，都放在一起。
    forms: Vec<Id>,
    /// 透明度，和是不是荧光笔。
    states: Vec<(u8, bool)>,
    /// 没找到的背景文件。
    lost: Vec<String>,
    pictures: usize,
}

/// `#RRGGBBAA`，或者旧文件里的颜色名。
fn color(s: &str, paper: bool) -> ([f64; 3], u8) {
    let known = [
        ("black", 0x00_0000, 0x00_0000),
        ("blue", 0x33_33CC, 0xA0_E8FF),
        ("red", 0xFF_0000, 0xFF_0000),
        ("green", 0x00_8000, 0x80_FFC0),
        ("gray", 0x80_8080, 0x80_8080),
        ("lightblue", 0x00_C0FF, 0x00_C0FF),
        ("lightgreen", 0x00_FF00, 0x00_FF00),
        ("magenta", 0xFF_00FF, 0xFF_00FF),
        ("pink", 0xFF_C0D4, 0xFF_C0D4),
        ("orange", 0xFF_8000, 0xFF_C080),
        ("yellow", 0xFF_FF00, 0xFF_FF80),
        ("white", 0xFF_FFFF, 0xFF_FFFF),
    ];
    let s = s.trim();
    let hex = s
        .strip_prefix('#')
        .and_then(|h| Some((u32::from_str_radix(h, 16).ok()?, h.len())));
    let (rgb, a) = match hex {
        Some((v, 8)) => (v >> 8, v as u8),
        Some((v, _)) => (v & 0xFF_FFFF, 255),
        None => {
            let own = known.iter().find(|k| k.0 == s);
            let usual = if paper { 0xFF_FFFF } else { 0 };
            (own.map_or(usual, |k| if paper { k.2 } else { k.1 }), 255)
        }
    };
    let part = |shift: u32| f64::from(rgb >> shift & 255) / 255.0;
    ([part(16), part(8), part(0)], a)
}

/// 一串数。旧版的笔迹里可能有写坏的数，算 0。
fn numbers(s: &str) -> Vec<f64> {
    let one = |w: &str| w.parse().ok().filter(|v: &f64| v.is_finite());
    s.split_ascii_whitespace()
        .map(|w| one(w).unwrap_or(0.0))
        .collect()
}

/// 编号后面带着 `ll`。
fn count(s: Option<&str>) -> usize {
    let s = s.unwrap_or("").trim_end_matches('l').trim();
    s.parse().unwrap_or(0)
}

impl<'a> Book<'a> {
    fn new(source: &'a Source, held: Option<Package>) -> Book<'a> {
        Book {
            source,
            held,
            pdf: Pdf::default(),
            fonts: Vec::new(),
            forms: Vec::new(),
            states: Vec::new(),
            lost: Vec::new(),
            pictures: 0,
        }
    }

    fn write(&mut self, root: &El) -> Option<Vec<u8>> {
        let shared = self.pdf.reserve();
        let tree = self.pdf.reserve();
        let pages: Vec<&El> = root.all("page").take(MOST_PAGES).collect();
        if pages.is_empty() {
            return None;
        }
        let under = self.backgrounds(&pages);
        let mut kids = String::new();
        for (p, under) in pages.iter().zip(under) {
            let size = |k: &str| p.num(k).filter(|v| (1.0..1e6).contains(v)).unwrap_or(600.0);
            let (w, h) = (size("width"), size("height"));
            // 和文件里一样，从左上角数起。
            let mut o = format!("1 0 0 -1 0 {} cm 1 J 1 j\n", num(h));
            let paper = p.kid("background");
            self.paper(paper, under, [w, h], &mut o);
            for layer in p.all("layer") {
                for e in &layer.kids {
                    self.thing(e, &mut o);
                }
            }
            let body = self.pdf.stream("", o.as_bytes());
            let id = self.pdf.add(format!(
                "<</Type/Page/Parent {tree} 0 R/MediaBox[0 0 {} {}]/Resources {shared} 0 R\
                 /Contents {body} 0 R>>",
                num(w),
                num(h)
            ));
            let _ = write!(kids, "{id} 0 R ");
        }
        let n = pages.len();
        self.pdf
            .put(tree, format!("<</Type/Pages/Count {n}/Kids[{kids}]>>"));
        let own = self.resources();
        self.pdf.put(shared, own);
        let maker = root.at("creator").unwrap_or("Xournal");
        let info = self.pdf.add(format!("<</Creator{}>>", string(maker)));
        let root = self.pdf.add(format!("<</Type/Catalog/Pages {tree} 0 R>>"));
        Some(std::mem::take(&mut self.pdf).finish(root, info))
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
        o + ">>>>"
    }

    /// 旁边的，或者文件里写的地方的。别的电脑上的不去读。
    fn near(&self, name: &str, attached: bool) -> Option<Vec<u8>> {
        let own = self.source.path();
        if attached {
            if let Some(b) = self.held.as_ref().and_then(|p| p.read(name)) {
                return Some(b);
            }
            let mut beside = own.as_os_str().to_owned();
            beside.push(".");
            beside.push(name);
            return std::fs::read(PathBuf::from(beside)).ok();
        }
        let last = name.rsplit(['/', '\\']).next()?;
        if last.is_empty() || crate::site::device(last) {
            return None;
        }
        let folder = own.parent()?;
        let here = [folder.join(last), folder.join(format!("{last}.pdf"))];
        let net = name.starts_with("//") || name.starts_with("\\\\");
        let there = (!net && name.contains(':')).then(|| PathBuf::from(name));
        let all = here.into_iter().chain(there);
        all.into_iter()
            .filter(|p| p.is_file())
            .find_map(|p| std::fs::read(p).ok())
    }

    /// 每页下面铺什么：PDF 的页一次全取出来，字体和图片就不会一页放一份。
    fn backgrounds(&mut self, pages: &[&El]) -> Vec<Option<Under>> {
        let mut out: Vec<Option<Under>> = vec![None; pages.len()];
        // 文件名只写在第一次用它的那页上。
        let mut last: Option<(String, bool)> = None;
        // 哪个文件、是不是附在旁边的，和第几页要它的第几页。
        type Wanted = (String, bool, Vec<(usize, usize)>);
        let mut wanted: Vec<Wanted> = Vec::new();
        for (i, p) in pages.iter().enumerate() {
            let Some(b) = p.kid("background") else {
                continue;
            };
            let name = b.at("filename").map(str::to_owned);
            let domain = b.at("domain").unwrap_or("absolute");
            match b.at("type") {
                Some("pdf") => {
                    if let Some(name) = name {
                        last = Some((name, domain == "attach"));
                    }
                    let Some((name, held)) = &last else { continue };
                    let n = count(b.at("pageno")).max(1) - 1;
                    match wanted.iter_mut().find(|w| (&w.0, &w.1) == (name, held)) {
                        Some(w) => w.2.push((i, n)),
                        None => wanted.push((name.clone(), *held, vec![(i, n)])),
                    }
                }
                Some("pixmap") => {
                    out[i] = match (domain, name) {
                        // 和前面某一页的一样。
                        ("clone", Some(n)) => out.get(count(Some(&n))).copied().flatten(),
                        (_, Some(n)) => {
                            let b = self.near(&n, domain == "attach");
                            let own = b.and_then(|b| self.picture(&b));
                            if own.is_none() {
                                self.lost_one(&n);
                            }
                            own.map(|id| (id, [0.0; 2]))
                        }
                        _ => None,
                    };
                }
                _ => {}
            }
        }
        for (name, held, uses) in wanted {
            let pages: Vec<usize> = uses.iter().map(|u| u.1).collect();
            let got = self.near(&name, held).and_then(|b| self.taken(&b, &pages));
            let Some(got) = got else {
                self.lost_one(&name);
                continue;
            };
            for ((i, _), own) in uses.iter().zip(got) {
                out[*i] = own;
            }
        }
        out
    }

    fn lost_one(&mut self, name: &str) {
        let name = name.rsplit(['/', '\\']).next().unwrap_or(name).to_owned();
        if !self.lost.contains(&name) {
            self.lost.push(name);
        }
    }

    /// 别的 PDF 里的几页。
    fn taken(&mut self, b: &[u8], pages: &[usize]) -> Option<Vec<Option<Under>>> {
        let got = specular_pdf::embed::take(b, pages, self.pdf.next())?;
        for o in got.objects {
            self.pdf.add(o);
        }
        Some(got.pages)
    }

    fn picture(&mut self, b: &[u8]) -> Option<Id> {
        put_picture(&mut self.pdf, b, None)
    }

    fn form(&mut self, id: Id) -> usize {
        let known = self.forms.iter().position(|f| *f == id);
        known.unwrap_or_else(|| {
            self.forms.push(id);
            self.forms.len() - 1
        })
    }

    fn state(&mut self, alpha: u8, marker: bool) -> usize {
        let s = (alpha, marker);
        let known = self.states.iter().position(|o| *o == s);
        known.unwrap_or_else(|| {
            self.states.push(s);
            self.states.len() - 1
        })
    }

    /// 纸：底色和印好的线，或者下面的 PDF、图片。
    fn paper(&mut self, e: Option<&El>, under: Option<Under>, [w, h]: [f64; 2], o: &mut String) {
        if let Some((id, [pw, ph])) = under {
            let n = self.form(id);
            // 图片一格见方，PDF 的页按点算。
            let (kx, ky) = if pw > 0.0 { (w / pw, h / ph) } else { (w, h) };
            let to = nums(&[kx, 0.0, 0.0, -ky, 0.0, h]);
            let _ = writeln!(o, "q {to} cm /X{n} Do Q");
            return;
        }
        let Some(e) = e.filter(|e| e.at("type") == Some("solid")) else {
            return;
        };
        let (c, _) = color(e.at("color").unwrap_or("white"), true);
        let _ = writeln!(o, "q {} rg 0 0 {} re f", nums(&c), nums(&[w, h]));
        let own: HashMap<&str, &str> = e
            .at("config")
            .unwrap_or("")
            .split(',')
            .filter_map(|p| p.split_once('='))
            .collect();
        let set = |k: &str, usual: f64| {
            let v = own.get(k).and_then(|v| v.trim().parse::<f64>().ok());
            v.filter(|v| (0.05..1e5).contains(v)).unwrap_or(usual)
        };
        let ink = |k: &str, usual: [u8; 3]| match own.get(k) {
            Some(v) => color(&format!("#{}", v.trim_start_matches("0x")), true).0,
            None => usual.map(|v| f64::from(v) / 255.0),
        };
        const BLUE: [u8; 3] = [0x40, 0xA0, 0xFF];
        const GRAY: [u8; 3] = [0xBD; 3];
        let line = |o: &mut String, v: [f64; 4]| {
            let _ = write!(o, "{} m {} l ", nums(&v[..2]), nums(&v[2..]));
        };
        let steps = |from: f64, to: f64, by: f64| {
            let n = ((to - from) / by).clamp(0.0, 1e4) as usize;
            (0..=n).map(move |i| from + by * i as f64)
        };
        let style = e.at("style").unwrap_or("plain");
        match style {
            "lined" | "ruled" => {
                let _ = write!(
                    o,
                    "{} RG {} w ",
                    nums(&ink("f1", BLUE)),
                    num(set("lw", 0.5))
                );
                for y in steps(80.0, h - 1.0, set("r1", 24.0)) {
                    line(o, [0.0, y, w, y]);
                }
                o.push_str("S ");
                if style == "lined" {
                    let x = set("m1", 72.0);
                    let _ = write!(o, "{} RG ", nums(&ink("f2", [0xFF, 0, 0x80])));
                    line(o, [x, 0.0, x, h]);
                    o.push_str("S ");
                }
            }
            "graph" => {
                let by = set("r1", 14.17);
                let _ = write!(
                    o,
                    "{} RG {} w ",
                    nums(&ink("f1", GRAY)),
                    num(set("lw", 0.5))
                );
                steps(by, w, by).for_each(|x| line(o, [x, 0.0, x, h]));
                steps(by, h, by).for_each(|y| line(o, [0.0, y, w, y]));
                o.push_str("S ");
            }
            "dotted" => {
                let by = set("r1", 14.17);
                let _ = write!(
                    o,
                    "{} RG {} w ",
                    nums(&ink("f1", GRAY)),
                    num(set("lw", 1.5))
                );
                for y in steps(by, h, by) {
                    steps(by, w, by).for_each(|x| line(o, [x, y, x, y]));
                }
                o.push_str("S ");
            }
            "isodotted" | "isograph" => {
                // 三角形的边长，竖着排。
                let by = set("r1", 14.17);
                let across = by * 3f64.sqrt() / 2.0;
                let dots = style == "isodotted";
                let wide = set("lw", if dots { 1.5 } else { 0.5 });
                let _ = write!(o, "{} RG {} w ", nums(&ink("f1", GRAY)), num(wide));
                if dots {
                    for (i, x) in steps(across, w, across).enumerate() {
                        let from = if i.is_multiple_of(2) { by / 2.0 } else { by };
                        steps(from, h, by).for_each(|y| line(o, [x, y, x, y]));
                    }
                } else {
                    steps(across, w, across).for_each(|x| line(o, [x, 0.0, x, h]));
                    let rise = w / 3f64.sqrt();
                    for y in steps(-rise - rise % by, h + rise, by) {
                        line(o, [0.0, y, w, y + rise]);
                        line(o, [0.0, y + rise, w, y]);
                    }
                    let _ = write!(o, "0 0 {} re W ", nums(&[w, h]));
                }
                o.push_str("S ");
            }
            "staves" => {
                let _ = write!(
                    o,
                    "{} RG {} w ",
                    nums(&ink("f1", [0; 3])),
                    num(set("lw", 0.5))
                );
                for top in steps(80.0, h - 80.0, 60.0) {
                    (0..5).for_each(|i| {
                        let y = top + 5.0 * f64::from(i);
                        line(o, [50.0, y, w - 50.0, y]);
                    });
                }
                o.push_str("S ");
            }
            _ => {}
        }
        o.push_str("Q\n");
    }

    fn thing(&mut self, e: &El, o: &mut String) {
        match &*e.name {
            "stroke" => self.stroke(e, o),
            "text" => self.words(e, o),
            "image" | "teximage" => {
                let b = base64::engine::general_purpose::STANDARD_NO_PAD;
                let mut s = e.words();
                s.retain(|c| !c.is_ascii_whitespace() && c != '=');
                let own = b.decode(s).ok().and_then(|b| {
                    if b.starts_with(b"%PDF") {
                        self.taken(&b, &[0])?.pop()?
                    } else {
                        Some((self.picture(&b)?, [1.0; 2]))
                    }
                });
                let side = |k: &str| e.num(k).unwrap_or(0.0);
                let (l, t, r, b) = (side("left"), side("top"), side("right"), side("bottom"));
                let Some((id, [w, h])) = own else {
                    self.pictures += 1;
                    return;
                };
                let n = self.form(id);
                let to = nums(&[(r - l) / w, 0.0, 0.0, (t - b) / h, l, b]);
                let _ = writeln!(o, "q {to} cm /X{n} Do Q");
            }
            _ => {}
        }
    }

    fn stroke(&mut self, e: &El, o: &mut String) {
        let at = numbers(&e.words());
        let at: Vec<[f64; 2]> = at.chunks_exact(2).map(|p| [p[0], p[1]]).collect();
        let wide = numbers(e.at("width").unwrap_or("1.41"));
        let (Some(first), Some(usual)) = (at.first(), wide.first()) else {
            return;
        };
        let tool = e.at("tool").unwrap_or("pen");
        let (c, a) = color(e.at("color").unwrap_or("black"), false);
        let marker = tool == "highlighter";
        // 荧光笔自己没写透明度的，差不多一半。
        let a = if marker && a == 255 { 120 } else { a };
        let c = if tool == "eraser" { [1.0; 3] } else { c };
        let _ = write!(o, "q {0} RG {0} rg ", nums(&c));
        let fill = e.num("fill").filter(|f| *f > 0.0);
        if let Some(f) = fill {
            let n = self.state((f * f64::from(a) / 255.0) as u8, marker);
            let _ = write!(o, "/G{n} gs {} m ", nums(first));
            for p in &at[1..] {
                let _ = write!(o, "{} l ", nums(p));
            }
            o.push_str("h f ");
        }
        let n = self.state(a, marker);
        let _ = write!(o, "/G{n} gs ");
        match e.at("capStyle") {
            Some("butt") => o.push_str("0 J "),
            Some("square") => o.push_str("2 J "),
            _ => {}
        }
        let dash = match e.at("style") {
            Some("dash") => vec![6.0, 3.0],
            Some("dashdot") => vec![6.0, 3.0, 0.5, 3.0],
            Some("dot") => vec![0.5, 3.0],
            Some(s) => numbers(s.strip_prefix("cust:").unwrap_or("")),
            None => Vec::new(),
        };
        if dash.iter().any(|d| *d > 0.0) && dash.iter().all(|d| *d >= 0.0) {
            let _ = write!(o, "[{}] 0 d ", nums(&dash));
        }
        // 后面的每个数是一段的粗细；一样粗的连成一笔。
        let each = &wide[1..];
        let of = |i: usize| each.get(i).copied().unwrap_or(*usual);
        let mut now = None;
        for (i, p) in at.windows(2).enumerate() {
            let w = of(i);
            if now != Some(w) {
                if now.is_some() {
                    o.push_str("S ");
                }
                let _ = write!(o, "{} w {} m ", num(w), nums(&p[0]));
                now = Some(w);
            }
            let _ = write!(o, "{} l ", nums(&p[1]));
        }
        if at.len() == 1 {
            let _ = write!(o, "{} w {1} m {1} l ", num(*usual), nums(first));
        }
        o.push_str("S Q\n");
    }

    fn words(&mut self, e: &El, o: &mut String) {
        let name = e.at("font").unwrap_or("Sans").to_owned();
        let n = match self.fonts.iter().position(|f| f.0 == name) {
            Some(n) => n,
            None => {
                let has = |w: &str| name.split(' ').any(|p| p.eq_ignore_ascii_case(w));
                let bold = has("bold") || has("semi-bold") || has("heavy") || has("black");
                let italic = has("italic") || has("oblique");
                let plain = [
                    "bold",
                    "italic",
                    "oblique",
                    "regular",
                    "semi-bold",
                    "medium",
                ];
                let family: Vec<&str> = name
                    .split(' ')
                    .filter(|p| !plain.iter().any(|w| p.eq_ignore_ascii_case(w)))
                    .collect();
                // 没有指明的，各系统用自己的。
                let family = match family.join(" ").as_str() {
                    "Sans" | "" => "Segoe UI".to_owned(),
                    "Serif" => "Times New Roman".to_owned(),
                    "Monospace" => "Consolas".to_owned(),
                    other => other.to_owned(),
                };
                // 这个字体里没有的汉字：不是衬线体的，用黑体类的配。
                let low = family.to_lowercase();
                let song = ["times", "georgia", "garamond", "song", "ming", "mincho"];
                let serif = low.contains("serif") && !low.contains("sans")
                    || song.iter().any(|w| low.contains(w));
                let kin = if serif { "" } else { "Microsoft YaHei" };
                self.fonts
                    .push((name, Font::new(None, &family, kin, bold, italic)));
                self.fonts.len() - 1
            }
        };
        let size = e.num("size").unwrap_or(12.0);
        let (x, y) = (e.num("x").unwrap_or(0.0), e.num("y").unwrap_or(0.0));
        let (c, a) = color(e.at("color").unwrap_or("black"), false);
        let state = self.state(a, false);
        let _ = write!(o, "q /G{state} gs {0} rg {0} RG BT ", nums(&c));
        let text = e.words();
        for (i, line) in text.trim_end_matches('\n').split('\n').enumerate() {
            // 一行高和字冒出基线多少，照默认的字体。
            let base = y + size * (0.95 + 1.2 * i as f64);
            let mut at = x;
            for ch in line.chars().filter(|c| *c != '\r') {
                let f = &mut self.fonts[n].1;
                if ch == '\t' {
                    at += size * 2.0;
                    continue;
                }
                let l = f.letter(None, ch.encode_utf8(&mut [0; 4]));
                let lean = if l.upright { size * 0.2 } else { 0.0 };
                // 找到的字体不够粗，描一圈边。
                let thick = if l.thin { "2 Tr 30 w" } else { "0 Tr" };
                let to = nums(&[size, 0.0, lean, -size, at, base]);
                let _ = write!(
                    o,
                    "/F{n}_{} 1 Tf {thick} {to} Tm <{:02X}> Tj ",
                    l.set, l.code
                );
                at += l.width * size;
            }
        }
        o.push_str("ET Q\n");
    }
}

#[cfg(test)]
mod tests;
