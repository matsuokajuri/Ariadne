//! 三星笔记（`.sdocx`）：一个 ZIP，每页一个 `.page`，打出来的字在 `note.note` 里。
//!
//! 笔迹、图片、文本框和铺在下面的 PDF 写进一份 PDF。打出来的正文没有存每个字在哪，按行距和
//! 边距重新排，位置是近似的。

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::Arc;

use specular_core::Source;
use specular_decode::{Format, Result, Session};

use super::leaves::{Leaves, Under};
use super::pdf::{num, nums};
use super::xml::Package;

mod ink;
mod parts;
mod shapes;
mod words;

use ink::Stroke;
use parts::{Frame, Object, Page, base, frames};
use shapes::Fill;
use words::Words;

const MOST_PAGES: usize = 5_000;
/// 换成的 PDF 一页多宽（点）。
const PAPER: f64 = 595.0;
/// 一页有多少个文字单位宽。
const UNITS: f64 = 400.0;

/// `None`：不是这种文件。
pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let b = source.bytes();
    if !b.starts_with(b"PK") {
        return None;
    }
    let pkg = Package::open(b.to_vec())?;
    if !pkg.has("note.note") && !pkg.files().any(|n| n.ends_with(".page")) {
        return None;
    }
    let torn = pkg.torn();
    let mut book = Book::new(pkg);
    let Some(pdf) = book.write() else {
        return Some(Err(crate::broken()));
    };
    let mut told = Vec::new();
    if torn || book.torn {
        told.push(t!("文件不完整，末尾数据缺失").to_owned());
    }
    if book.typed {
        told.push(t!("文字按近似的位置排列").to_owned());
    }
    if book.pictures > 0 {
        told.push(tf!("{n} 张图片未显示", n = book.pictures));
    }
    if book.rough > 0 {
        told.push(tf!("{n} 处格式以近似效果显示", n = book.rough));
    }
    if book.others > 0 {
        told.push(tf!("{n} 个嵌入对象未显示", n = book.others));
    }
    let made = Arc::new(Source::from_vec(source.path().with_extension("pdf"), pdf));
    crate::remarks::put(&made, told);
    Some(crate::registry().open_as(made, Format::Pdf))
}

struct Book {
    pkg: Package,
    leaves: Leaves,
    /// 图片和 PDF 的编号对应哪个文件。
    media: HashMap<i32, String>,
    /// 放进来的图片，`None` 是读不出来的。
    placed: HashMap<i32, Option<Under>>,
    /// 铺在下面的 PDF 的页：哪个文件的第几页。
    sheets: HashMap<(i32, usize), Option<Under>>,
    /// 笔的名字，按编号。
    pens: HashMap<i32, String>,
    /// 一个文字单位有多高。
    dense: f64,
    torn: bool,
    pictures: usize,
    others: usize,
    rough: usize,
    typed: bool,
}

impl Book {
    fn new(pkg: Package) -> Book {
        Book {
            media: parts::media(&pkg),
            pkg,
            leaves: Leaves::new(),
            placed: HashMap::new(),
            sheets: HashMap::new(),
            pens: HashMap::new(),
            dense: 1.0,
            torn: false,
            pictures: 0,
            others: 0,
            rough: 0,
            typed: false,
        }
    }

    fn write(&mut self) -> Option<Vec<u8>> {
        let mut pages = Vec::new();
        for name in parts::order(&self.pkg).into_iter().take(MOST_PAGES) {
            match self.pkg.read(&name).and_then(|b| Page::read(&b)) {
                Some(p) => {
                    self.torn |= p.torn;
                    pages.push(p);
                }
                None => self.torn = true,
            }
        }
        let bytes = self.pkg.read("note.note").unwrap_or_default();
        self.pens = parts::pens(&bytes);
        let note = parts::note(&bytes).unwrap_or_default();
        let body = Words::of(&note.body).filter(|w| !w.is_empty());
        if pages.is_empty() && body.is_none() {
            return None;
        }
        let size = match pages.first() {
            Some(p) => p.size,
            None if note.size.iter().all(|v| (1.0..1e6).contains(v)) => note.size,
            None => [1440.0, 2037.0],
        };
        self.dense = size[0] / UNITS;
        let mut texts = match &body {
            Some(w) => self.body(w, &pages, size, note.pad),
            None => Vec::new(),
        };
        while texts.len() > pages.len() {
            pages.push(Page {
                size,
                ..Page::default()
            });
        }
        // 最后面空着的页不要。
        while pages.len() > texts.len().max(1) && pages.last().is_some_and(Page::is_blank) {
            pages.pop();
        }
        texts.resize(pages.len(), String::new());
        self.under(&pages);
        for (page, text) in pages.iter().zip(texts) {
            let mut o = String::new();
            self.paper(page, &mut o);
            o.push_str(&text);
            for e in &page.objects {
                self.thing(e, &mut o);
            }
            self.leaves.page(page.size, PAPER / page.size[0], &o);
        }
        let title = Words::of(&note.title).map(|t| t.text());
        let leaves = std::mem::replace(&mut self.leaves, Leaves::new());
        Some(leaves.finish("Samsung Notes", title.unwrap_or_default().trim()))
    }

    /// 打出来的正文，一页一段。
    fn body(&mut self, w: &Words, pages: &[Page], size: [f64; 2], pad: [f64; 2]) -> Vec<String> {
        self.typed = true;
        let dense = self.dense;
        let least = [16.0 * dense, 12.0 * dense];
        let side = |i: usize| {
            let own = Some(pad[i]).filter(|p| (0.0..size[i] / 4.0).contains(p));
            own.unwrap_or(0.0).max(least[i])
        };
        let (side, top) = (side(0), side(1));
        let wide = size[0] - side * 2.0;
        // 夹在字里的图片，比一行宽的缩小。
        let sizes: Vec<[f64; 2]> = w
            .things
            .iter()
            .map(|t| match parts::place(&t.2) {
                Some([l, t, r, b]) if r > l && b > t => {
                    let k = (wide / (r - l)).min(1.0);
                    [(r - l) * k, (b - t) * k]
                }
                _ => [0.0; 2],
            })
            .collect();
        let lines = words::lines(w, &mut self.leaves, wide, dense, |n| sizes[n][1]);
        let height = |n: usize| pages.get(n).map_or(size[1], |p| p.size[1]);
        let mut out = vec![String::new()];
        let mut y = top;
        for l in &lines {
            y += l.before;
            let page = out.len() - 1;
            if y + l.tall > height(page) - top && y > top && page + 1 < MOST_PAGES {
                out.push(String::new());
                y = top;
            }
            let mut o = String::new();
            if let Some(n) = l.thing {
                let [tw, th] = sizes[n];
                let (kind, body) = (w.things[n].1, &w.things[n].2);
                self.inline(kind, body, [side, y, side + tw, y + th], &mut o);
            }
            words::write(w, l, &mut self.leaves, [side, y], dense, &mut o);
            if let Some(last) = out.last_mut() {
                last.push_str(&o);
            }
            y += l.tall;
        }
        out
    }

    /// 夹在字里的一个对象。
    fn inline(&mut self, kind: u32, body: &[u8], at: [f64; 4], o: &mut String) {
        let all = frames(body);
        let table = all.iter().find(|f| kind == 22 && f.kind == 22);
        let own = (kind == 3).then(|| shapes::picture(&all)).flatten();
        let done = match (own, table) {
            _ if at[2] <= at[0] => None,
            (Some((id, crop)), _) => {
                self.cropped(id, crop, at, o);
                Some(())
            }
            (_, Some(f)) => shapes::table(f, at, &mut self.leaves, self.dense, o),
            _ => None,
        };
        if done.is_none() {
            self.others += 1;
        }
    }

    /// 铺在下面的 PDF 的页，同一份的一次取完。
    fn under(&mut self, pages: &[Page]) {
        let mut wanted: Vec<(i32, Vec<usize>)> = Vec::new();
        for &(file, page, _) in pages.iter().flat_map(|p| &p.under) {
            match wanted.iter_mut().find(|w| w.0 == file) {
                Some(w) if w.1.contains(&page) => {}
                Some(w) => w.1.push(page),
                None => wanted.push((file, vec![page])),
            }
        }
        for (file, list) in wanted {
            let b = self.media.get(&file).and_then(|n| self.pkg.read(n));
            let got = b.and_then(|b| self.leaves.taken(&b, &list));
            for (n, one) in list.iter().zip(got.unwrap_or_default()) {
                self.sheets.insert((file, *n), one);
            }
        }
    }

    /// 底色、作底的图片和 PDF。
    fn paper(&mut self, page: &Page, o: &mut String) {
        let [w, h] = page.size;
        if let Some(c) = page
            .color
            .filter(|c| c >> 24 != 0 && c & 0xFF_FFFF != 0xFF_FFFF)
        {
            let _ = writeln!(o, "{} rg 0 0 {} {} re f", words::rgb(c), num(w), num(h));
        }
        if let Some(id) = page.picture {
            self.picture(id, [0.0, 0.0, w, h], o);
        }
        for &(file, n, at) in &page.under {
            let at = if at[2] > at[0] && at[3] > at[1] {
                at
            } else {
                [0.0, 0.0, w, h]
            };
            match self.sheets.get(&(file, n)).copied().flatten() {
                Some(own) => self.leaves.place(own, at, o),
                None => self.pictures += 1,
            }
        }
    }

    fn picture(&mut self, id: i32, at: [f64; 4], o: &mut String) {
        let known = self.placed.get(&id).copied();
        let own = known.unwrap_or_else(|| {
            let b = self.media.get(&id).and_then(|n| self.pkg.read(n));
            let own = b
                .and_then(|b| self.leaves.picture(&b))
                .map(|p| (p, [0.0; 2]));
            self.placed.insert(id, own);
            own
        });
        match own {
            Some(own) => self.leaves.place(own, at, o),
            None => self.pictures += 1,
        }
    }

    /// 裁过的图片，只露出 `crop` 那一块。
    fn cropped(&mut self, id: i32, crop: Option<[f64; 4]>, at: [f64; 4], o: &mut String) {
        let whole = crop.and_then(|c| {
            let b = self.pkg.read(self.media.get(&id)?)?;
            let p = crate::pixels::decode_rgba("", &b)?;
            let (w, h) = (f64::from(p.w), f64::from(p.h));
            let sound = c[0] >= 0.0 && c[1] >= 0.0 && c[2] > c[0] && c[3] > c[1];
            let inside = sound && c[2] <= w && c[3] <= h && (c[2] - c[0] < w || c[3] - c[1] < h);
            let (kx, ky) = (
                (at[2] - at[0]) / (c[2] - c[0]),
                (at[3] - at[1]) / (c[3] - c[1]),
            );
            let (l, t) = (at[0] - c[0] * kx, at[1] - c[1] * ky);
            inside.then_some([l, t, l + w * kx, t + h * ky])
        });
        let Some(whole) = whole else {
            self.picture(id, at, o);
            return;
        };
        let _ = write!(
            o,
            "q {} re W n ",
            nums(&[at[0], at[1], at[2] - at[0], at[3] - at[1]])
        );
        self.picture(id, whole, o);
        o.push_str("Q\n");
    }

    /// 图形和它里面的字。
    fn shape(&mut self, all: &[Frame<'_>], body: &[u8], o: &mut String) -> Option<()> {
        let f = all.iter().find(|f| f.kind == 7)?;
        let form = shapes::outline(f)?;
        let fill = shapes::fill(f);
        let turned = form.turn != 0.0;
        if turned {
            let _ = write!(o, "q {} cm ", nums(&about(form.place, form.turn)));
        }
        if let Some(Fill::Picture(id)) = fill {
            self.picture(id, form.place, o);
        }
        let edge = shapes::edge(all);
        if form.write(fill.as_ref(), edge.as_ref(), &mut self.leaves, o) {
            self.rough += 1;
        }
        if let Some(w) = Words::of(body).filter(|w| !w.is_empty()) {
            words::boxed(&w, &mut self.leaves, form.place, self.dense, o);
        }
        if turned {
            o.push_str("Q\n");
        }
        Some(())
    }

    fn thing(&mut self, e: &Object, o: &mut String) {
        let all = frames(&e.body);
        let Some(b) = all.first().and_then(base) else {
            self.torn = true;
            return;
        };
        if !b.shown {
            return;
        }
        match e.kind {
            1 | 18 => {
                let ink = all.iter().find(|f| f.kind == 1);
                match ink.and_then(|f| Stroke::read(f, &self.pens)) {
                    Some(s) => s.write(&mut self.leaves, o),
                    None => self.others += 1,
                }
            }
            4 | 100 => {}
            7 if self.shape(&all, &e.body, o).is_some() => {}
            8 => {
                let f = all.iter().find(|f| f.kind == 8);
                let edge = shapes::edge(&all);
                // 没有颜色的线看不见，不算没显示。
                if let (Some(f), Some(e)) = (f, edge)
                    && shapes::line(f, &e, &mut self.leaves, o).is_none()
                {
                    self.others += 1;
                }
            }
            22 => {
                let f = all.iter().find(|f| f.kind == 22);
                let done =
                    f.and_then(|f| shapes::table(f, b.place, &mut self.leaves, self.dense, o));
                if done.is_none() {
                    self.others += 1;
                }
            }
            _ => {
                let turned = b.turn != 0.0;
                if turned {
                    let _ = write!(o, "q {} cm ", nums(&about(b.place, b.turn)));
                }
                match (e.kind, shapes::picture(&all)) {
                    (3, Some((id, crop))) => self.cropped(id, crop, b.place, o),
                    (2, _) => {}
                    _ => self.others += 1,
                }
                if let Some(w) = Words::of(&e.body).filter(|w| !w.is_empty()) {
                    words::boxed(&w, &mut self.leaves, b.place, self.dense, o);
                }
                if turned {
                    o.push_str("Q\n");
                }
            }
        }
        for k in &e.kids {
            self.thing(k, o);
        }
    }
}

/// 绕着中间顺时针转 `turn` 度。
fn about([l, t, r, b]: [f64; 4], turn: f64) -> [f64; 6] {
    let (x, y) = ((l + r) / 2.0, (t + b) / 2.0);
    let (s, c) = turn.to_radians().sin_cos();
    [c, s, -s, c, x - x * c + y * s, y - x * s - y * c]
}

#[cfg(test)]
mod tests;
