//! 文档、幻灯片、书、代码、字体和表格：翻页、滚动、版式、目录、试写。

use ariadne_read::{office, review};
use specular_decode::ContentsEntry;

use super::*;
use crate::numbers::Numbers;
use crate::reader::flow_of;
use crate::words::Due;

/// 书页离边多远、两页中间留多少，和 `reader.rs` 里书的边框一致。
const EDGE: f32 = 12.0;
/// 窗口有这么宽才摊开两页。
const WIDE: f32 = 1000.0;
const LETTERS: std::ops::RangeInclusive<f32> = 0.6..=2.6;

/// 书在这么大的地方排成多大的一页。
fn book(area: (f32, f32), flow: Flow) -> (f32, f32) {
    let (w, h) = (area.0 - 2.0 * EDGE, area.1 - 2.0 * EDGE);
    // 一行太长，眼睛找不到下一行。
    let w = match flow {
        Flow::Spread => w / 2.0,
        _ => w,
    }
    .clamp(320.0, 720.0)
    .floor();
    match flow {
        Flow::Scroll => (w, (w * std::f32::consts::SQRT_2).floor()),
        _ => (w, h.clamp(240.0, w * 1.7).floor()),
    }
}

impl App {
    // --- 刚打开 ---

    pub(super) fn open_reader(&mut self, again: Option<f64>) {
        let Some((desk, doc, size, start)) = self
            .item
            .as_ref()
            .and_then(|l| Some((l.desk, l.doc.clone()?, l.size, l.page)))
        else {
            return;
        };
        let ui = self.ui();
        let session = self.item.as_ref().map(|i| &i.session);
        let presents = session.is_none_or(|s| ariadne_read::presents(&**s));
        ui.global::<Doc>()
            .set_has_notes(session.is_some_and(|s| ariadne_read::has_notes(&**s)));
        self.style = self.style_of(desk);
        let left = self.recall();
        let place = again.or(left.place);
        let mut style = self.style;
        if desk == Desk::Book {
            style.flow = self.book_flow(&ui) as u8;
        }
        let mut r = Reader::new(
            &ui,
            desk,
            doc,
            size,
            style,
            place.unwrap_or(0.0),
            self.waker(),
        );
        if place.is_none() && start > 0 {
            r.strip.go(start);
        }
        if desk == Desk::Text && (self.style.letters - 1.0).abs() > 0.01 {
            r.strip.set_fit(Fit::Free(self.style.letters));
        }
        let d = ui.global::<Doc>();
        d.set_wide_pages(presents && r.wide());
        d.set_chapter(slint::SharedString::default());
        d.set_trial(slint::SharedString::default());
        d.set_trial_print(Image::default());
        if again.is_none() && r.page() > 0 && place.is_some() {
            let at = match desk {
                Desk::Book => format!("{:.0}%", r.strip.place_end() * 100.0),
                _ => tf!("第 {page} 页", page = r.numbers.called(r.page())),
            };
            self.toast_with(&tf!("从上次位置继续：{at}", at), t!("返回开头"));
        }
        self.reader = Some(r);
        self.follow_caret();
        self.ask_quotes();
        self.show_letters();
        // 栏杆、脚注这些摆好以后，地方和打开以前估的不一样大。
        self.reflow_if_moved(Duration::ZERO);
    }

    pub(super) fn open_table(&mut self) {
        let Some(table) = self.item.as_ref().and_then(|i| i.table.clone()) else {
            return;
        };
        let ui = self.ui();
        self.grid = Some(Grid::new(&ui, table, self.waker()));
    }

    pub(super) fn style_of(&self, desk: Desk) -> Style {
        let saved = self.memory.style(desk::name(desk));
        reader::style(desk, saved, self.ui().get_dark_ui())
    }

    fn save_style(&mut self) {
        let mut s = self.style;
        let desk = self.desk();
        // 没亲自选过纸色的，还是跟着界面的深浅走。
        let auto = reader::style(desk, None, self.ui().get_dark_ui()).tone;
        if s.tone == auto
            && self
                .memory
                .style(desk::name(desk))
                .is_none_or(|o| o.tone.is_none())
        {
            s.tone = None;
        }
        self.memory.set_style(desk::name(desk), s);
        self.save_later();
    }

    /// 后台画好了、量好了。
    pub(super) fn take_pages(&mut self) {
        let mut news = crate::words::News::default();
        let mut cells = None;
        let ui = self.ui();
        match (&mut self.reader, &mut self.grid) {
            (Some(r), _) => news = r.take(),
            (_, Some(g)) => cells = g.take(&ui),
            _ => return self.take_plan(),
        }
        if let Some(c) = cells {
            self.put_cells(c);
        }
        let (reader, grid) = (self.reader.as_ref(), self.grid.as_ref());
        let lacks = [
            (reader.is_some_and(|r| r.lost), ariadne_read::no_pictures()),
            (reader.is_some_and(|r| r.torn), ariadne_read::torn()),
            (
                reader.is_some_and(|r| !r.broken.is_empty()),
                t!("部分页面无法显示"),
            ),
            (grid.is_some_and(|g| g.broken), t!("部分内容无法显示")),
        ];
        for (_, told) in lacks.into_iter().filter(|(on, _)| *on) {
            self.lack(told);
        }
        if let Some(text) = news.copied {
            self.put(text, "");
        }
        self.show_found();
        self.layout();
    }

    /// 看着看着才知道有的地方显示不了。
    pub(super) fn lack(&mut self, told: &str) {
        let Some(l) = &mut self.item else { return };
        if !l.lacks.iter().any(|t| t == told) {
            l.lacks.push(told.to_owned());
            let all = l.lacks.join("\n");
            self.ui().set_lacks(all.into());
        }
    }

    pub(super) fn lay_reader(&mut self) {
        let ui = self.ui();
        let near = self.near_pages();
        let veiled = self.show.is_some();
        let Some(r) = &mut self.reader else { return };
        r.near = near;
        r.words.veiled = veiled;
        r.layout(&ui);
        if r.words.land(&r.strip.seen()) {
            if let Some((page, area)) = r.words.caret_area() {
                r.strip.reveal(page, area);
            }
            r.layout(&ui);
        }
        if let Some(n) = &mut self.notes {
            n.show(&ui, &r.strip.shown(), self.show.is_some());
        }
        let page = r.page();
        let d = ui.global::<Doc>();
        // 这一页上有好几节的，算第一节；没有新的一节，就还在前面那一节里。
        let at = self.chapters.iter().position(|&p| p == page);
        let at = at.or_else(|| self.chapters.iter().rposition(|&p| p < page));
        let at = at.map_or(-1, |i| i as i32);
        if ui.get_chapter_at() != at || d.get_chapter().is_empty() {
            let name = ui.get_chapters().row_data(at.max(0) as usize);
            d.set_chapter(
                name.filter(|_| at >= 0)
                    .map(|c| c.text.trim().into())
                    .unwrap_or_default(),
            );
            if ui.get_chapter_at() != at {
                ui.set_chapter_at(at);
                ui.invoke_reveal_page();
            }
        }
        let chapter = d.get_chapter();
        d.set_hint(if chapter.is_empty() {
            d.get_page_no()
        } else {
            format!("{}    {chapter}", d.get_page_no()).into()
        });
        if self.desk() == Desk::Text {
            d.set_letters(ui.get_zoom());
        }
    }

    // --- 书 ---

    /// 放得下才摊开两页。
    pub(super) fn book_flow(&self, ui: &AppWindow) -> Flow {
        match flow_of(self.style.flow) {
            Flow::Spread if ui.get_area_w() < WIDE => Flow::Page,
            f => f,
        }
    }

    /// 下一本书照此刻的地方排。
    pub(super) fn fit_book(&mut self, ui: &AppWindow) {
        if self.desk() != Desk::Book {
            self.style = self.style_of(Desk::Book);
        }
        let (w, h) = if self.desk() == Desk::Book {
            (ui.get_area_w(), ui.get_area_h())
        } else {
            // 还没换过去，照窗口减去标题栏和底下一条估。
            let unit = ui.window().scale_factor().max(0.1);
            let s = ui.window().size();
            (s.width as f32 / unit, s.height as f32 / unit - 76.0)
        };
        let mut flow = flow_of(self.style.flow);
        if flow == Flow::Spread && w < WIDE {
            flow = Flow::Page;
        }
        let size = book((w, h), flow);
        self.leaf = (size.0, size.1, self.style.letters);
        ariadne_read::set_leaf(ariadne_read::Leaf {
            size,
            margin: (size.0 * 0.09).clamp(24.0, 60.0) * settings::now().book_margin(),
            letters: self.style.letters,
        });
    }

    pub(super) fn reflow_if_moved(&mut self, wait: Duration) {
        if self.desk() != Desk::Book || self.reader.is_none() {
            return;
        }
        let ui = self.ui();
        let size = book((ui.get_area_w(), ui.get_area_h()), self.book_flow(&ui));
        let (w, h, letters) = self.leaf;
        let same = (size.0 - w).abs() < 2.0 && (size.1 - h).abs() < 2.0;
        if same && letters == self.style.letters && !self.retaste {
            return self.reflow_timer.stop();
        }
        if wait.is_zero() {
            self.reflow();
        } else {
            self.after(&self.reflow_timer, wait, App::reflow);
        }
    }

    /// 窗口大小变了：停手以后重新排。
    pub(super) fn reflow_later(&mut self) {
        self.reflow_if_moved(Duration::from_millis(400));
    }

    /// 重新排一遍，还停在原来那儿。
    pub(super) fn reflow(&mut self) {
        let (Some(r), Some(path)) = (&self.reader, self.path().cloned()) else {
            return;
        };
        // 上一次还没排完又变了：位置还是原来那个。
        if self.again.is_none() {
            self.again = Some(r.strip.place());
            self.first = r.first_words();
            let page = r.page();
            self.chapter = self.chapters.iter().rposition(|&p| p <= page).map(|i| {
                let (from, to) = self.chapter_span(i, r.strip.count());
                (i, (page - from) as f32 / (to - from) as f32)
            });
        }
        self.retaste = false;
        let ui = self.ui();
        self.fit_book(&ui);
        self.start(self.job(path));
    }

    /// 第 `i` 章从哪页到哪页（不含）。
    fn chapter_span(&self, i: usize, pages: u32) -> (u32, u32) {
        let from = self.chapters[i];
        let next = self.chapters[i..].iter().find(|&&p| p > from);
        (from, next.copied().unwrap_or(pages).max(from + 1))
    }

    /// 重新排过以后，原来看的地方大概在第几页。
    pub(super) fn same_chapter(&mut self, pages: u32) -> Option<u32> {
        let (i, part) = self.chapter.take()?;
        let (from, to) = (i < self.chapters.len()).then(|| self.chapter_span(i, pages))?;
        Some(from + ((to - from) as f32 * part).round() as u32)
    }

    // --- 文字编码 ---

    /// 上次给这个文件选过什么。
    pub(super) fn recall_coding(&mut self, path: &Path) {
        let key = settings::now()
            .remember
            .then(|| memory::key(path))
            .flatten();
        self.coding = key.and_then(|k| self.memory.get(&k).coding);
        ariadne_read::read_as(path, self.coding.as_deref());
    }

    /// 影碟上次看的是哪一部影片。
    pub(super) fn recall_title(&mut self, path: &Path) {
        if !settings::now().remember || !disc::maybe(path) || disc::picked(path).is_some() {
            return;
        }
        if let Some(n) = memory::key(path).and_then(|k| self.memory.get(&k).title) {
            disc::pick(path, n);
        }
    }

    /// 正看的文件按什么编码读的，写在下面和菜单里。
    pub(super) fn show_coding(&self) {
        let ui = self.ui();
        let c = ui.global::<crate::Coding>();
        let now = self.item.as_ref();
        let now = now.and_then(|i| ariadne_read::coding(&*i.session));
        c.set_shown(now.is_some());
        let Some(now) = now else { return };
        c.set_name(now.name.into());
        c.set_auto(now.picked.is_none());
        c.set_ways(choices(ariadne_read::ways().iter().map(|w| Choice {
            text: w.region.map_or(w.name, |r| r.text()).into(),
            note: w.region.map_or("", |_| w.name).into(),
            on: now.picked == Some(w.id),
            ..Choice::default()
        })));
    }

    /// 换一种编码重新读，还停在原来的地方；-1 是自己认。
    pub fn pick_coding(&mut self, i: i32) {
        let Some(path) = self.path().cloned() else {
            return;
        };
        let way = usize::try_from(i).ok();
        let way = way.and_then(|i| ariadne_read::ways().get(i));
        self.coding = way.map(|w| w.id.to_owned());
        ariadne_read::read_as(&path, self.coding.as_deref());
        if settings::now().remember
            && let Some(key) = memory::key(&path)
        {
            let mut left = self.memory.get(&key);
            left.coding.clone_from(&self.coding);
            self.memory.put(&key, left);
            self.save_later();
        }
        self.reload(false);
    }

    // --- 批注和修订 ---

    /// 有批注的文档，左边多一页。
    pub(super) fn open_notes(&mut self) {
        let ui = self.ui();
        let l = self.item.as_ref().filter(|l| desk::reads(l.desk));
        let n = l.map(|l| {
            Notes::new(
                &ui,
                &l.remarks,
                &Numbers::of(&*l.session),
                !office::bare(&*l.session),
                office::shows_changes(&*l.session),
            )
        });
        self.notes = n.filter(Notes::any);
        if self.notes.is_none() {
            ui.global::<crate::Remarks>().set_changes(0);
        }
    }

    /// 荧光笔画的是哪些字，在后台慢慢找。
    fn ask_quotes(&self) {
        let (Some(n), Some(r)) = (&self.notes, &self.reader) else {
            return;
        };
        let want = n.unquoted();
        if want.is_empty() {
            return;
        }
        let (texts, cancel) = (Arc::clone(&r.words.texts), self.visiting.clone());
        let (visit, tx, wake) = (self.visit, self.tx.clone(), self.waker());
        self.work("ariadne-quotes", move || {
            notes::quote(&texts, want, &cancel, |q| {
                let _ = tx.send(Reply::Quotes(visit, q));
                wake();
            });
            None
        });
    }

    pub fn pick_note(&mut self, i: i32) {
        let ui = self.ui();
        let (Ok(i), Some(n), Some(r)) = (usize::try_from(i), &mut self.notes, &mut self.reader)
        else {
            return;
        };
        let Some((page, area)) = n.pick(&ui, i) else {
            return self.toast(t!("此批注没有位置信息"));
        };
        r.leave_mark();
        r.stop();
        match area {
            Some(a) => {
                r.strip.reveal(page, a);
                r.words.head_for(Due::Down(page, a[1]), false);
            }
            None => {
                r.strip.go(page);
                r.words.head_for(Due::Head(page), false);
            }
        }
        self.layout();
    }

    pub fn copy_note(&mut self, i: i32) {
        let n = self.notes.as_ref();
        if let Some(t) = usize::try_from(i).ok().and_then(|i| n?.copy(i)) {
            self.put(t, t!("批注"));
        }
    }

    /// 看定稿，还是把改动标出来；要重新排一遍。
    pub fn show_changes(&mut self, on: bool) {
        review::set_markup(on);
        self.reflow();
    }

    // --- 目录和页码 ---

    pub(super) fn show_contents(&mut self, c: &[ContentsEntry]) {
        let numbers = self.item.as_ref().map(|l| Numbers::of(&*l.session));
        let numbers = numbers.unwrap_or_default();
        // 没有落点的条目（只是分组）去它下面第一条的那页。
        let mut next = 0;
        let mut pages: Vec<u32> = c
            .iter()
            .rev()
            .map(|e| {
                next = e.page.unwrap_or(next);
                next
            })
            .collect();
        pages.reverse();
        self.chapters = pages;
        self.ui()
            .set_chapters(choices(c.iter().zip(&self.chapters).map(|(e, p)| {
                Choice {
                    text: ("    ".repeat(e.depth.min(6) as usize) + e.title.trim()).into(),
                    note: numbers.called(*p).into(),
                    said: ariadne_lang::pair(
                        e.title.trim(),
                        &tf!("第 {page} 页", page = numbers.called(*p)),
                    )
                    .into(),
                    ..Choice::default()
                }
            })));
        self.ui().set_chapter_at(-1);
    }

    pub fn pick_chapter(&mut self, row: i32) {
        let Ok(mut i) = usize::try_from(row) else {
            return;
        };
        // 影碟：正放着的这部影片的章节列在它下面，前后是别的影片。
        if self.films_on_disc().is_some() {
            let n = self.marks.len();
            if i < self.lead {
                return self.pick_title(i);
            } else if i >= self.lead + n {
                return self.pick_title(i - n);
            }
            i -= self.lead;
        }
        if let Some(t) = self.marks.get(i)
            && let Some(p) = &mut self.playing
        {
            p.seek(Duration::from_secs_f64(*t));
            return self.tick();
        }
        if let Some(&n) = self.chapters.get(i) {
            if let Some(r) = &mut self.reader {
                r.leave_mark();
            }
            self.go_page(n);
        }
    }

    /// 换影碟里的另一部影片；正放着的就从头放。
    fn pick_title(&mut self, n: usize) {
        if self.films_on_disc().is_some_and(|t| t.at == n) {
            if let Some(p) = &mut self.playing {
                p.seek(Duration::ZERO);
            }
            return self.tick();
        }
        if let Some(path) = self.path() {
            disc::pick(path, n);
            self.load(false);
        }
    }

    /// 去页码框（文本文件是行号框）里写。
    pub(super) fn ask_page(&mut self) {
        if self.reader.is_none() {
            return;
        }
        if self.full {
            self.set_full(false);
        }
        let ui = self.ui();
        ui.set_menu(0);
        let d = ui.global::<Doc>();
        d.set_asked(d.get_asked().wrapping_add(1));
    }

    /// 在页码框里写的。
    pub fn go_typed(&mut self, text: &str) {
        if self.go_line(text) {
            return;
        }
        let Some(r) = &self.reader else { return };
        match r.numbers.find(text, r.strip.count()) {
            Some(n) => {
                if let Some(r) = &mut self.reader {
                    r.leave_mark();
                }
                self.go_page(n);
            }
            _ => {
                let all = r.strip.count();
                self.toast(&tf!("共 {n} 页", n = all));
                // 框里写的不算数，换回正看的那页。
                let now = r.numbers.called(r.page());
                let ui = self.ui();
                let d = ui.global::<Doc>();
                d.set_page_no(slint::SharedString::default());
                d.set_page_no(now.into());
            }
        }
    }

    /// 文本文件写的是第几行；不按行看的返回 false。
    fn go_line(&mut self, text: &str) -> bool {
        let Some(r) = &mut self.reader else {
            return false;
        };
        let Some(all) = r.lines() else { return false };
        let n = text.trim().parse::<u64>().ok();
        if let Some(n) = n.and_then(|n| n.checked_sub(1)).filter(|n| *n < all) {
            r.leave_mark();
            r.stop();
            r.go_line(n);
            self.caret_follows();
            self.layout();
        } else {
            self.toast(&tf!("共 {n} 行", n = all));
            let ui = self.ui();
            let d = ui.global::<Doc>();
            let now = d.get_page_no();
            d.set_page_no(slint::SharedString::default());
            d.set_page_no(now);
        }
        true
    }

    pub fn go_thumb(&mut self, n: i32) {
        if let Ok(n) = u32::try_from(n) {
            self.go_page(n);
        }
    }

    pub fn scroll_to(&mut self, f: f32) {
        if let Some(r) = &mut self.reader {
            r.stop();
            r.strip.bar_to(f);
            self.layout();
        } else if self.long {
            self.slide.stop();
            self.slide_to(|v, s| {
                v.go(f, s);
                true
            });
        }
    }

    // --- 走动 ---

    /// 左右键：前后一页；没有“里面”的，一步就是一个文件。
    pub(super) fn turn_page(&mut self, forward: bool) {
        if let Some(r) = &mut self.reader {
            r.stop();
            if r.strip.turn(forward) {
                self.caret_follows();
                return self.layout();
            }
            return self.toast(if forward {
                t!("已经是最后一页")
            } else {
                t!("已经是第一页")
            });
        }
        if self.is_cut() {
            let on = self.scene().map_or(1, |s| s.onward());
            return self.step_cut(if forward { on } else { -on });
        }
        let inside = self
            .item
            .as_ref()
            .filter(|i| i.pages > 1 && i.desk != Desk::Picture)
            .map(|i| (i.desk, self.going.unwrap_or(i.page), i.pages));
        match inside {
            None if self.desk() == Desk::Scan => {}
            None => self.step_file(forward),
            Some((Desk::Scan, ..)) => self.step_slices(if forward { 1 } else { -1 }),
            Some((_, p, all)) if forward && p + 1 >= all => self.toast(t!("已经是最后一张")),
            Some((_, 0, _)) if !forward => self.toast(t!("已经是第一张")),
            Some((_, p, _)) => self.go_page(if forward { p + 1 } else { p - 1 }),
        }
    }

    pub(super) fn screen(&mut self, down: bool) {
        let ui = self.ui();
        if self.long {
            return self.slide_screen(down);
        }
        if let Some(r) = &mut self.reader {
            r.stop();
            if r.strip.screen(down) {
                self.caret_follows();
            } else {
                self.toast(if down {
                    t!("已到达末尾")
                } else {
                    t!("已到达开头")
                });
            }
        } else if let Some(g) = &mut self.grid {
            g.screen(&ui, down);
        } else if self.desk() == Desk::Scan {
            return self.step_slices(if down { 10 } else { -10 });
        } else if self.is_cut() {
            return self.step_cut(if down { 10 } else { -10 });
        }
        self.layout();
    }

    pub(super) fn line(&mut self, down: bool) {
        if self.long && self.leaves_long(!down) {
            return self.turn_page(down);
        }
        self.roll_by(0.0, if down { -NOTCH } else { NOTCH });
    }

    pub(super) fn go_edge(&mut self, start: bool) {
        let ui = self.ui();
        if self.long {
            self.slide.stop();
            self.slide_to(|v, s| v.pan(0.0, if start { 1e9 } else { -1e9 }, s));
            return;
        }
        if let Some(r) = &mut self.reader {
            r.stop();
            if start {
                r.strip.go(0);
            } else {
                r.strip.go_end();
            }
        } else if let Some(g) = &mut self.grid {
            g.corner(&ui, start);
        } else if let Some(p) = &mut self.playing {
            if start {
                p.seek(Duration::ZERO);
            }
            return self.tick();
        } else if self.is_cut() {
            let on = self.scene().map_or(1, |s| s.onward());
            return self.cut_to(if start == (on > 0) { 0.0 } else { 1.0 }, 0);
        } else if let Some(i) = &self.item {
            return self.go_page(if start { 0 } else { i.pages - 1 });
        }
        self.layout();
    }

    /// 滚轮：往下滚的接着滚；一次一页的先在页里挪，到边了再翻。
    pub(super) fn roll_by(&mut self, dx: f32, dy: f32) {
        let ui = self.ui();
        if self.long {
            return self.slide_by(dx, dy);
        }
        if let Some(g) = &mut self.grid {
            g.wheel(&ui, dx, dy, NOTCH);
            ui.window().request_redraw();
            return self.layout();
        }
        let Some(r) = &mut self.reader else { return };
        if r.strip.flow == Flow::Scroll {
            r.wheel(dx, dy, NOTCH);
            ui.window().request_redraw();
            return self.layout();
        }
        if r.strip.scroll(dx, dy) {
            self.steps = 0.0;
            return self.layout();
        }
        self.steps -= dy / NOTCH;
        if self.steps.abs() < 1.0 {
            return;
        }
        let down = self.steps > 0.0;
        self.steps = 0.0;
        if r.strip.turn(down) {
            if !down {
                r.strip.go_tail();
            }
            self.layout();
        }
    }

    pub(super) fn push_paper(&mut self, dx: f32, dy: f32) {
        if let Some(r) = &mut self.reader
            && r.strip.scroll(dx, dy)
        {
            self.layout();
        }
    }

    /// 点书的左边往前翻，右边往后翻；从右往左翻的书反过来，和左右键一样。
    pub(super) fn click_book(&mut self, x: f32) {
        if self
            .reader
            .as_ref()
            .is_none_or(|r| r.strip.flow == Flow::Scroll)
        {
            return;
        }
        let part = x / self.ui().get_area_w().max(1.0);
        if !(0.33..0.67).contains(&part) {
            self.turn_page((part > 0.5) != self.leftward());
        }
    }

    /// 从右往左翻的书，左边才是下一页。
    /// 往左是不是往后：文档看它自己怎么装订，别的跟着界面的方向。
    pub(super) fn backwards(&self) -> bool {
        match &self.reader {
            Some(_) => self.leftward(),
            None => ariadne_lang::current().rtl,
        }
    }

    pub(super) fn leftward(&self) -> bool {
        self.reader.as_ref().is_some_and(|r| r.strip.leftward())
    }

    // --- 版式 ---

    pub fn set_flow(&mut self, i: i32) {
        self.style.flow = i.clamp(0, 2) as u8;
        self.save_style();
        let ui = self.ui();
        let flow = if self.desk() == Desk::Book {
            self.book_flow(&ui)
        } else {
            flow_of(self.style.flow)
        };
        if self.desk() == Desk::Book && flow != flow_of(self.style.flow) {
            self.toast(t!("窗口宽度不足，无法显示双页"));
        }
        if let Some(r) = &mut self.reader {
            r.stop();
            // 两页并排时看的是整页；一直往下滚的看宽度。
            let fit = match flow {
                Flow::Scroll => Fit::Width,
                _ => Fit::Page,
            };
            r.strip.set_flow(flow);
            r.strip.set_fit(fit);
            self.style.fit = u8::from(fit == Fit::Page);
        }
        self.save_style();
        self.layout();
        self.reflow_if_moved(Duration::ZERO);
    }

    pub fn set_fit(&mut self, i: i32) {
        self.style.fit = u8::from(i == 1);
        self.save_style();
        if let Some(r) = &mut self.reader {
            r.strip.set_fit(if i == 1 { Fit::Page } else { Fit::Width });
        }
        self.layout();
    }

    pub fn set_tone(&mut self, i: i32) {
        let ui = self.ui();
        self.style.tone = Some(i.clamp(0, 2) as u8);
        let desk = self.desk();
        self.memory.set_style(desk::name(desk), self.style);
        self.save_later();
        if let Some(r) = &mut self.reader {
            r.set_tone(&ui, i.clamp(0, 2) as u8);
        }
    }

    /// 设置页里改了这一类怎么摆：正开着的就照新的摆。
    pub(super) fn wear_style(&mut self, d: Desk) {
        let new = self.style_of(d);
        let old = std::mem::replace(&mut self.style, new);
        if self.desk() != d {
            self.style = old;
            return;
        }
        let ui = self.ui();
        let flow = if d == Desk::Book {
            self.book_flow(&ui)
        } else {
            flow_of(new.flow)
        };
        let moved = (old.flow, old.fit) != (new.flow, new.fit);
        if let Some(r) = &mut self.reader {
            if moved && d != Desk::Text {
                r.stop();
                r.strip.set_flow(flow);
                r.strip
                    .set_fit(if new.fit == 1 { Fit::Page } else { Fit::Width });
            }
            if old.tone != new.tone {
                r.set_tone(&ui, new.tone.unwrap_or(0));
            }
        }
        self.show_letters();
        self.layout();
        self.reflow_if_moved(Duration::from_millis(150));
    }

    /// 界面换了深浅：没选过纸色的跟着换。
    pub(super) fn retone(&mut self) {
        let ui = self.ui();
        let desk = self.desk();
        if self.reader.is_none() {
            return;
        }
        let tone = self.style_of(desk).tone;
        if tone != self.style.tone {
            self.style.tone = tone;
            if let Some(r) = &mut self.reader {
                r.set_tone(&ui, tone.unwrap_or(0));
            }
        }
    }

    /// 字大一点、小一点；0 是原来的大小。书重新排，代码直接放大。
    pub fn set_letters(&mut self, d: i32) {
        if self.desk() == Desk::Text {
            return match d {
                0 => self.fit_reader(false),
                d => self.zoom_reader(if d > 0 { 1.1 } else { 1.0 / 1.1 }, None),
            };
        }
        let to = match d {
            0 => 1.0,
            d => ((self.style.letters + 0.1 * d as f32) * 10.0).round() / 10.0,
        };
        self.style.letters = to.clamp(*LETTERS.start(), *LETTERS.end());
        self.show_letters();
        self.save_style();
        self.reflow_if_moved(Duration::from_millis(150));
    }

    pub(super) fn show_letters(&self) {
        if self.desk() != Desk::Text {
            self.ui()
                .global::<Doc>()
                .set_letters(format!("{:.0}%", self.style.letters * 100.0).into());
        }
    }

    pub(super) fn zoom_reader(&mut self, factor: f32, at: Option<(f32, f32)>) {
        // 书没有“放大一页”，只有字的大小。
        if self.desk() == Desk::Book {
            self.steps += factor.ln() / settings::now().zoom().ln();
            if self.steps.abs() >= 0.99 {
                let d = self.steps.signum() as i32;
                self.steps = 0.0;
                self.set_letters(d);
                self.toast(&tf!(
                    "字号 {n}%",
                    n = format!("{:.0}", self.style.letters * 100.0)
                ));
            }
            return;
        }
        let Some(r) = &mut self.reader else { return };
        r.stop();
        let (w, h) = r.strip.win;
        r.strip.zoom_by(factor, at.unwrap_or((w / 2.0, h / 2.0)));
        self.layout();
        self.keep_letters();
        self.toast(&self.ui().get_zoom());
    }

    /// 代码的字号记下来，下次还这么大。
    fn keep_letters(&mut self) {
        if self.desk() == Desk::Text
            && let Some(r) = &self.reader
        {
            self.style.letters = r.strip.zoom();
            self.save_style();
        }
    }

    pub(super) fn fit_reader(&mut self, all: bool) {
        match self.desk() {
            Desk::Book => {
                self.set_letters(0);
                return self.toast(t!("字号 100%"));
            }
            Desk::Text => {
                let Some(r) = &mut self.reader else { return };
                let room = r.strip.win.0 - 2.0 * r.strip.frame.pad;
                let whole = (room / r.strip.sizes[0].0).min(1.0);
                r.strip.set_fit(Fit::Free(if all { whole } else { 1.0 }));
                self.layout();
                self.keep_letters();
                return self.toast(&self.ui().get_zoom());
            }
            _ => {}
        }
        if self.show.is_none() {
            self.set_fit(i32::from(all));
            self.toast(if all {
                t!("适合整页")
            } else {
                t!("适合宽度")
            });
        }
    }

    // --- 表格 ---

    pub(super) fn zoom_table(&mut self, factor: f32, at: Option<(f32, f32)>) {
        let ui = self.ui();
        if let Some(g) = &mut self.grid {
            let to = g.zoom * factor;
            g.zoom_to(&ui, to, at);
            g.layout(&ui);
            self.toast(&ui.get_zoom());
        }
    }

    /// 对表格做一件事，再摆好。
    pub fn on_table(&mut self, f: impl FnOnce(&mut Grid, &AppWindow)) {
        let ui = self.ui();
        if let Some(g) = &mut self.grid {
            f(g, &ui);
            g.layout(&ui);
        }
    }

    pub(super) fn move_cell(&mut self, x: i8, y: i8, more: bool) {
        self.on_table(|g, ui| g.step(ui, x, y, more));
    }

    /// 底下的标签：工作表、图纸、几份数据。
    pub fn pick_tab(&mut self, i: i32) {
        if self.grid.is_some() {
            let i = usize::try_from(i).unwrap_or(0);
            return self.on_table(|g, ui| g.pick_tab(ui, i));
        }
        self.go_thumb(i);
    }

    /// 到头就停。
    pub(super) fn step_tab(&mut self, by: i32) {
        let ui = self.ui();
        let side = ui.global::<Side>();
        let to = side.get_tab_at() + by;
        if (0..side.get_tabs().row_count() as i32).contains(&to) {
            self.pick_tab(to);
        }
    }

    // --- 字体试写 ---

    pub fn try_out(&mut self) {
        self.after(
            &self.reflow_timer,
            Duration::from_millis(40),
            App::write_out,
        );
    }

    fn write_out(&mut self) {
        let ui = self.ui();
        let d = ui.global::<Doc>();
        let text = d.get_trial().to_string();
        let Some(session) = self.item.as_ref().map(|i| Arc::clone(&i.session)) else {
            return;
        };
        if text.trim().is_empty() {
            return;
        }
        // 12 到 200 像素，滑块上每一段放大的倍数一样。
        let px = 12.0 * (200.0f32 / 12.0).powf(d.get_trial_size().clamp(0.0, 1.0));
        let unit = f64::from(ui.window().scale_factor().max(0.1));
        let wide = (ui.get_area_w() - 64.0).max(100.0) * 0.75;
        let (visit, cancel) = (self.visit, self.visiting.clone());
        self.work("ariadne-trial", move || {
            let k = unit * 96.0 / 72.0;
            let r = ariadne_read::write_with(&*session, &text, px * 0.75, wide, k, &cancel)?;
            Some(Reply::Trial(
                visit,
                slint::SharedPixelBuffer::clone_from_slice(&r.data, r.w, r.h),
            ))
        });
    }

    pub(super) fn show_trial(&self, p: slint::SharedPixelBuffer<slint::Rgba8Pixel>) {
        let ui = self.ui();
        let d = ui.global::<Doc>();
        d.set_trial_h(p.height() as f32 / ui.window().scale_factor().max(0.1));
        d.set_trial_print(Image::from_rgba8(p));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn book_pages_fit_the_window() {
        // 摊开两页，各占一半。
        assert_eq!(book((1200.0, 700.0), Flow::Spread), (588.0, 676.0));
        // 再宽的窗口，一行也不会长过七百多。
        assert_eq!(book((3000.0, 1400.0), Flow::Spread).0, 720.0);
        assert_eq!(book((3000.0, 1400.0), Flow::Page).0, 720.0);
        // 又高又窄的屏幕不排成长条。
        let (w, h) = book((800.0, 3000.0), Flow::Page);
        assert!(h <= w * 1.7);
        // 往下滚的按纸的样子。
        let (w, h) = book((900.0, 500.0), Flow::Scroll);
        assert!((h / w - 1.414).abs() < 0.01);
    }
}
