//! reMarkable 的手写笔记：单独一页的 `.rm`（第三、五、六版），和一整本的 `.rmdoc`（ZIP）。
//! 笔迹照每种笔的样子算粗细，写进 PDF；给 PDF 写的批注，把那份 PDF 的页铺在下面。
//!
//! 坐标的单位是屏幕上的一格（一英寸 226 格）。第六版横着从页面正中数，页面可以往下接着长。

use std::fmt::Write as _;
use std::sync::Arc;

use serde_json::Value;
use specular_core::Source;
use specular_decode::{Format, Result, Session};

use super::leaves::{Leaves, Under};
use super::ofd::Font;
use super::pdf::{num, nums};
use super::xml::Package;

mod tree;

/// 一页多宽多高，几格，和一格在纸上多大。
const PAGE: [f64; 2] = [1404.0, 1872.0];
const SCALE: f64 = 72.0 / 226.0;
const MOST: usize = 5_000;

pub fn is_page(b: &[u8]) -> bool {
    b.starts_with(b"reMarkable .lines file, version=")
}

/// `None`：不是这种文件。
pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let b = source.bytes();
    let mut book = Book::default();
    let mut leaves = Leaves::new();
    let mut title = String::new();
    if is_page(b) {
        match tree::read(b) {
            Some(p) => book.page(&mut leaves, &p, None),
            None => return Some(Err(crate::broken())),
        }
    } else {
        let p = Package::open(b.to_vec())?;
        title = book.whole(&mut leaves, &p)?;
    }
    if book.count == 0 {
        return Some(Err(crate::told(t!("文件不包含任何页面"))));
    }
    let mut told = Vec::new();
    if book.torn {
        told.push(t!("文件不完整，末尾数据缺失").to_owned());
    }
    if book.lost > 0 {
        told.push(tf!("无法读取的页面：{n}", n = book.lost));
    }
    let made = source.path().with_extension("pdf");
    let made = Arc::new(Source::from_vec(made, leaves.finish("reMarkable", &title)));
    crate::remarks::put(&made, told);
    Some(crate::registry().open_as(made, Format::Pdf))
}

/// 一笔上的一点。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Dot {
    x: f64,
    y: f64,
    speed: f64,
    /// 笔歪向哪里，弧度。
    lean: f64,
    width: f64,
    /// 0 到 1。
    press: f64,
}

#[derive(Clone, Debug, Default)]
struct Stroke {
    tool: u32,
    color: u32,
    /// 第六版荧光笔自己写明的颜色。
    own: Option<[u8; 4]>,
    size: f64,
    dots: Vec<Dot>,
    /// 跟着的那一段文字挪了多少。
    at: [f64; 2],
}

/// 一段打出来的字：什么样式、写了什么。
#[derive(Clone, Debug, Default, PartialEq)]
struct Para {
    style: u8,
    text: String,
}

#[derive(Default)]
struct Page {
    strokes: Vec<Stroke>,
    /// 在 PDF 上标的一块块：左、上、宽、高，和颜色。
    marks: Vec<([f64; 4], [u8; 4])>,
    text: Vec<Para>,
    text_at: [f64; 2],
    text_wide: f64,
    /// 横着从正中数。
    middle: bool,
    torn: bool,
}

/// 文字的样式：多大的字、一行多高、前面空多少、粗不粗。
fn shape(style: u8) -> (f64, f64, f64, bool) {
    match style {
        2 => (56.0, 100.0, 0.0, false),
        3 => (32.0, 70.0, 0.0, true),
        4 | 6 | 7 => (32.0, 50.0, 50.0, false),
        5 => (32.0, 50.0, 100.0, false),
        _ => (32.0, 70.0, 0.0, false),
    }
}

fn paint(color: u32) -> [u8; 3] {
    match color {
        1 => [144, 144, 144],
        2 => [255, 255, 255],
        3 => [251, 247, 25],
        4 => [0, 255, 0],
        5 => [255, 192, 203],
        6 => [78, 105, 201],
        7 => [179, 62, 57],
        8 => [125, 125, 125],
        10 => [161, 216, 125],
        11 => [139, 208, 229],
        12 => [183, 130, 205],
        13 => [247, 232, 81],
        9 => [255, 237, 117],
        _ => [0, 0, 0],
    }
}

/// 笔画的一小节：多粗、什么颜色、多透明。
struct Look {
    wide: f64,
    color: [u8; 3],
    alpha: f64,
}

impl Stroke {
    /// 橡皮在文件里也是一笔，擦掉的笔迹已经不在了。
    fn hidden(&self) -> bool {
        matches!(self.tool, 6 | 8)
    }

    fn marker(&self) -> bool {
        matches!(self.tool, 5 | 18 | 23)
    }

    /// 每隔几点换一次粗细。
    fn step(&self) -> usize {
        match self.tool {
            2 | 15 => 5,
            3 | 16 => 3,
            0 | 1 | 12 | 14 | 21 => 2,
            _ => usize::MAX,
        }
    }

    fn look(&self, d: Dot, last: f64) -> Look {
        let base = paint(self.color);
        let base = self.own.map_or(base, |c| [c[0], c[1], c[2]]);
        let (p, w, s, t) = (d.press, d.width, d.speed, d.lean);
        let mut l = Look {
            wide: w,
            color: base,
            alpha: 1.0,
        };
        // 照深浅把颜色往白里调。
        let faded = |k: f64, most: f64| {
            base.map(|c| {
                let lost = (1.0 - k.clamp(0.0, 1.0)) * (255.0 - f64::from(c));
                (f64::from(c) + lost.min(most)) as u8
            })
        };
        match self.tool {
            4 | 17 => l.wide = self.size * 1.8,
            7 | 13 => {
                l.wide = self.size * self.size;
                l.alpha = 0.7;
            }
            2 | 15 => {
                l.wide = 0.5 + p + w - 0.5 * (s / 50.0);
                l.color = faded(-0.1 * (s / 35.0) + 1.2 * p + 0.5, 60.0);
            }
            3 | 16 => l.wide = 0.9 * (w - 0.4 * t) + 0.1 * last,
            1 | 14 => {
                let own = (0.8 * self.size + 0.5 * p) * w - 0.25 * t.abs().powf(1.8);
                l.wide = (0.7 * (own - 0.6 * s / 50.0)).min(self.size * 10.0);
                l.alpha = (0.1 * -(s / 35.0) + p).clamp(0.0, 1.0) - 0.1;
            }
            0 | 12 => {
                l.wide = 0.7 * ((1.0 + 1.4 * p) * w - 0.5 * t - s / 50.0);
                l.color = faded((p.powf(1.5) - 0.2 * (s / 50.0)) * 1.5, 255.0);
            }
            21 => l.wide = 0.9 * ((1.0 + p) * w - 0.3 * t) + 0.1 * last,
            5 | 18 => {
                l.wide = if w > 1.0 { w } else { 15.0 };
                l.alpha = self.own.map_or(0.4, |c| match c[3] {
                    0 | 255 => 1.0,
                    a => f64::from(a) / 255.0,
                });
            }
            23 => {
                l.wide = if w > 1.0 { w } else { 12.0 };
                l.alpha = 0.1;
            }
            _ => {}
        }
        l.wide = l.wide.clamp(0.6, 400.0);
        l.alpha = l.alpha.clamp(0.08, 1.0);
        l
    }

    fn draw(&self, leaves: &mut Leaves, [x, y]: [f64; 2], o: &mut String) {
        if self.hidden() || self.dots.is_empty() {
            return;
        }
        let at = |d: &Dot| [d.x + self.at[0] + x, d.y + self.at[1] + y];
        o.push_str(if self.marker() { "q 0 J " } else { "q " });
        let mut last = 0.0;
        let mut i = 0;
        loop {
            let look = self.look(self.dots[i], last);
            last = look.wide;
            let g = leaves.state((look.alpha * 255.0) as u8, self.marker());
            let c = look.color.map(|c| f64::from(c) / 255.0);
            let [px, py] = at(&self.dots[i]);
            let _ = write!(
                o,
                "/G{g} gs {} RG {} w {} {} m ",
                nums(&c),
                num(look.wide),
                num(px),
                num(py)
            );
            let to = i.saturating_add(self.step()).min(self.dots.len() - 1);
            for d in &self.dots[i + 1..=to.max(i)] {
                let [px, py] = at(d);
                let _ = write!(o, "{} {} l ", num(px), num(py));
            }
            // 只点了一下的。
            if to == i {
                let _ = write!(o, "{} {} l ", num(px + 0.1), num(py));
            }
            o.push_str("S ");
            i = to;
            if i + 1 >= self.dots.len() {
                break;
            }
        }
        o.push_str("Q\n");
    }
}

#[derive(Default)]
struct Book {
    count: usize,
    lost: usize,
    torn: bool,
}

/// 哪一页铺在下面：对象，和它原来多大。
type Below = Option<Under>;

impl Book {
    /// 整本的：返回名字。`None` 是认不出来。
    fn whole(&mut self, leaves: &mut Leaves, p: &Package) -> Option<String> {
        let list = p.names().find(|n| n.ends_with(".content"))?.to_owned();
        let id = list.strip_suffix(".content")?;
        let json = |name: &str| serde_json::from_slice::<Value>(&p.read(name)?).ok();
        let about = json(&list)?;
        let title = json(&format!("{id}.metadata"));
        let title = title.and_then(|t| t["visibleName"].as_str().map(str::to_owned));
        self.torn = p.torn();
        // 新的一项项写着页面，删掉的也留着；旧的只有编号。
        let mut pages: Vec<(String, Option<usize>)> = Vec::new();
        if let Some(all) = about["cPages"]["pages"].as_array() {
            let mut all: Vec<&Value> = all
                .iter()
                .filter(|p| p["deleted"]["value"].as_u64().unwrap_or(0) == 0)
                .collect();
            all.sort_by_key(|p| p["idx"]["value"].as_str().unwrap_or_default());
            pages.extend(all.iter().map(|p| {
                let below = p["redir"]["value"].as_u64().map(|n| n as usize);
                (p["id"].as_str().unwrap_or_default().to_owned(), below)
            }));
        } else {
            let map = &about["redirectionPageMap"];
            for (i, own) in about["pages"].as_array()?.iter().enumerate() {
                let below = match map.get(i).and_then(Value::as_i64) {
                    Some(n) => usize::try_from(n).ok(),
                    None => Some(i),
                };
                pages.push((own.as_str().unwrap_or_default().to_owned(), below));
            }
        }
        pages.truncate(MOST);
        let under = p.read(&format!("{id}.pdf"));
        let which: Vec<usize> = pages.iter().filter_map(|p| p.1).collect();
        let taken = under.and_then(|b| leaves.taken(&b, &which));
        let mut below = taken.unwrap_or_default().into_iter();
        for (page, own) in pages {
            let below = own.and_then(|_| below.next().flatten());
            let b = p.read(&format!("{id}/{page}.rm"));
            let read = b.as_deref().map(tree::read);
            if matches!(read, Some(None)) {
                self.lost += 1;
            }
            // 没写过字的页没有文件。
            let read = read.flatten().unwrap_or_default();
            self.page(leaves, &read, below);
        }
        Some(title.unwrap_or_default())
    }

    fn page(&mut self, leaves: &mut Leaves, p: &Page, below: Below) {
        self.torn |= p.torn;
        self.count += 1;
        let middle = if p.middle { PAGE[0] / 2.0 } else { 0.0 };
        let mut lines = String::new();
        let bottom = words(leaves, p, middle, &mut lines);
        // 写到页面外面去的，把页面放大。
        let mut room = [0.0, 0.0, PAGE[0], PAGE[1].max(bottom + 60.0)];
        for s in p.strokes.iter().filter(|s| !s.hidden()) {
            for d in &s.dots {
                let (x, y) = (d.x + s.at[0] + middle, d.y + s.at[1]);
                if x.abs() < 1e5 && y.abs() < 1e6 {
                    room[0] = f64::min(room[0], x - 20.0);
                    room[1] = f64::min(room[1], y - 20.0);
                    room[2] = f64::max(room[2], x + 20.0);
                    room[3] = f64::max(room[3], y + 20.0);
                }
            }
        }
        let mut o = format!("q 1 0 0 1 {} cm ", nums(&[-room[0], -room[1]]));
        if let Some(under) = below {
            let [w, h] = under.1;
            let k = (PAGE[0] / w).min(PAGE[1] / h);
            let x = (PAGE[0] - w * k) / 2.0;
            leaves.place(under, [x, 0.0, x + w * k, h * k], &mut o);
        }
        for ([x, y, w, h], c) in &p.marks {
            let g = leaves.state(if c[3] == 0 { 255 } else { c[3] }, true);
            let c = [c[0], c[1], c[2]].map(|c| f64::from(c) / 255.0);
            let at = nums(&[x + middle, *y, *w, *h]);
            let _ = write!(o, "q /G{g} gs {} rg {at} re f Q ", nums(&c));
        }
        o.push_str(&lines);
        for s in &p.strokes {
            s.draw(leaves, [middle, 0.0], &mut o);
        }
        o.push('Q');
        leaves.page([room[2] - room[0], room[3] - room[1]], SCALE, &o);
    }
}

/// 打出来的字，排到宽度就换行；返回写到了哪里。
fn words(leaves: &mut Leaves, p: &Page, middle: f64, o: &mut String) -> f64 {
    if p.text.iter().all(|t| t.text.is_empty()) {
        return 0.0;
    }
    let mut top = p.text_at[1];
    let g = leaves.state(255, false);
    let _ = write!(o, "q /G{g} gs 0 0 0 rg 0 0 0 RG BT ");
    for t in &p.text {
        let (size, tall, before, bold) = shape(t.style);
        let f = leaves.font(if bold { "bold" } else { "plain" }, || {
            Font::new(None, "Segoe UI", "Microsoft YaHei", bold, false)
        });
        let left = p.text_at[0] + middle + before;
        let room = (p.text_wide - before).max(size * 4.0);
        let mark = match t.style {
            4 | 5 => "\u{2022}",
            6 => "\u{2610}",
            7 => "\u{2611}",
            _ => "",
        };
        for c in mark.chars() {
            leaves.letter(f, c, size, [left - 40.0, top + tall * 0.7], o);
        }
        // 一行装不下，从最近的空格断开；没有空格的随处断。
        let mut line: Vec<char> = Vec::new();
        let mut wide = 0.0;
        let mut put = |leaves: &mut Leaves, line: &[char], top: &mut f64| {
            let mut x = left;
            for c in line {
                x += leaves.letter(f, *c, size, [x, *top + tall * 0.7], o);
            }
            *top += tall;
        };
        for c in t.text.chars().filter(|c| !c.is_control()) {
            wide += leaves.wide(f, c) * size;
            if wide > room && !line.is_empty() && c != ' ' {
                let cut = line.iter().rposition(|c| *c == ' ' || (*c as u32) > 0x2E80);
                let rest = line.split_off(cut.map_or(line.len(), |i| i + 1));
                put(leaves, &line, &mut top);
                line = rest;
                let own = line.iter().copied().chain([c]);
                wide = own.map(|c| leaves.wide(f, c) * size).sum();
            }
            line.push(c);
        }
        put(leaves, &line, &mut top);
    }
    o.push_str("ET Q\n");
    top
}

/// 荧光笔和标注的颜色写成蓝、绿、红、透明度。
fn tint(v: u32) -> [u8; 4] {
    let [b, g, r, a] = v.to_le_bytes();
    [r, g, b, a]
}

/// 每一段字在哪个高度，给跟着文字走的笔迹用。
fn heights(text: &[Para], top: f64) -> Vec<f64> {
    let mut y = top;
    let own = text.iter().map(|t| {
        let now = y;
        y += shape(t.style).1;
        now
    });
    own.collect()
}

#[cfg(test)]
mod tests;
