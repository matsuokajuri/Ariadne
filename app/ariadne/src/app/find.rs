//! 正文里选字、复制、查找、点链接；表格的复制和查找也从这里走。

use ariadne_read::Jump;
use ariadne_read::links::{self, Goes};
use ariadne_read::words::{How, LinkTarget, PageLink, safe};

use super::*;
use crate::words::Due;
use crate::{Cells, Find};

/// 双击以后再点一下是选整段；书上点了字，也等这么久，看是翻页还是要选词。
const TWICE: Duration = Duration::from_millis(500);
const TURN: Duration = Duration::from_millis(260);
/// 选中的字比这还长，就不当成要找的。
const SHORT: usize = 60;

impl App {
    // --- 鼠标 ---

    pub(super) fn press_page(&mut self, at: (f32, f32), right: bool, more: bool) {
        self.more = more;
        self.turn_timer.stop();
        // 手指是来拖着纸走的，不选字。
        let quiet = right || self.show.is_some() || self.hand.on;
        let Some(r) = &mut self.reader else { return };
        r.stop();
        if !quiet && r.words.press(&r.strip.seen(), at, more) && more {
            r.words.extend(&r.strip.seen());
            self.layout();
        }
    }

    /// 正选着字就接着选；不是的话返回 `false`，纸跟着手走。
    pub(super) fn drag_words(&mut self, dx: f32, dy: f32) -> bool {
        let ui = self.ui();
        let Some(r) = self.reader.as_mut().filter(|r| r.words.holding()) else {
            return false;
        };
        r.words.drag(&r.strip.seen(), dx, dy);
        // 拖出了窗口，纸得自己走起来。
        ui.window().request_redraw();
        self.layout();
        true
    }

    pub(super) fn click_page(&mut self, at: (f32, f32), right: bool) {
        if right {
            return self.page_menu(at);
        }
        let again = self
            .doubled
            .take()
            .filter(|(t, was)| t.elapsed() < TWICE && (was.0 - at.0).hypot(was.1 - at.1) < CLICK);
        let Some(r) = &mut self.reader else { return };
        let seen = r.strip.seen();
        if again.is_some() && r.words.pick(&seen, at, true) {
            return self.layout();
        }
        if self.more || self.follow_at(at) {
            return;
        }
        if let Some(n) = self.notes.as_mut().filter(|_| self.show.is_none())
            && n.click(&self.ui.unwrap(), &seen, at)
        {
            self.ui().invoke_reveal_page();
            self.layout();
        }
        let Some(r) = &mut self.reader else { return };
        let over = r.words.over(&seen, at);
        let had = r.words.drop();
        // 光标浏览开着时，点在字上是把光标放到那儿，不翻页。
        if r.words.browsing && over {
            r.words.touch(&seen, at);
            return self.layout();
        }
        if had {
            return self.layout();
        }
        if self.desk() != Desk::Book {
            return;
        }
        if over {
            // 也许是要双击选词，等一下再翻。
            return self.after(&self.turn_timer, TURN, move |a| a.click_book(at.0));
        }
        self.click_book(at.0);
    }

    /// 双击选一个词；没点在字上返回 `false`。
    pub(super) fn pick_word(&mut self) -> bool {
        self.turn_timer.stop();
        let at = self.pressed;
        let Some(r) = &mut self.reader else {
            return false;
        };
        if !r.words.pick(&r.strip.seen(), at, false) {
            return false;
        }
        self.doubled = Some((Instant::now(), at));
        self.layout();
        true
    }

    /// 鼠标停在纸上：在字上是选字的光标，在链接上是手，旁边写着它去哪儿。
    pub(super) fn hover_page(&mut self, at: (f32, f32)) {
        let ui = self.ui();
        let d = ui.global::<Doc>();
        let Some(r) = self.reader.as_ref().filter(|r| !r.words.holding()) else {
            return;
        };
        let seen = r.strip.seen();
        let link = r.words.link(&seen, at);
        let text = match link.as_ref().map(|l| &l.to) {
            Some(LinkTarget::Web(a)) => links::shown(a).into_owned(),
            Some(LinkTarget::Page(n, _)) => tf!("第 {page} 页", page = r.numbers.called(*n)),
            None => String::new(),
        };
        d.set_address(text.into());
        if let Some(n) = &mut self.notes {
            n.hover(&ui, &seen, self.show.is_none().then_some(at));
        }
        d.set_pointer(if link.is_some() {
            2
        } else {
            i32::from(self.show.is_none() && r.words.over(&seen, at))
        });
    }

    fn link_at(&self, at: (f32, f32)) -> Option<PageLink> {
        let r = self.reader.as_ref()?;
        r.words.link(&r.strip.seen(), at)
    }

    pub(super) fn follow_at(&mut self, at: (f32, f32)) -> bool {
        let Some(l) = self.link_at(at) else {
            return false;
        };
        if self.first_click() {
            self.follow(&l.to);
        }
        true
    }

    /// 习惯双击的人，也只算点了一次链接。
    fn first_click(&mut self) -> bool {
        let again = self.followed.replace(Instant::now());
        again.is_none_or(|t| t.elapsed() > TWICE)
    }

    fn follow(&mut self, to: &LinkTarget) {
        match to {
            LinkTarget::Page(n, down) => {
                let Some(r) = &mut self.reader else { return };
                r.leave_mark();
                r.stop();
                let n = (*n).min(r.strip.count().saturating_sub(1));
                let down = down.map_or(0.0, |d| f32::from(d) / 1000.0);
                r.strip.go_to(n, down);
                r.words.head_for(Due::Down(n, down), false);
                let called = r.numbers.called(n);
                self.layout();
                self.toast_with(&tf!("第 {page} 页", page = called), t!("返回"));
                self.offer.set(Offer::Back);
            }
            LinkTarget::Web(a) => self.visit_web(a),
        }
    }

    /// 用键盘、屏幕阅读器打开的链接，不用再按着 Ctrl。
    pub(super) fn follow_plainly(&mut self, to: &LinkTarget) {
        match to {
            LinkTarget::Web(a) => self.browse(a),
            LinkTarget::Page(..) => self.follow(to),
        }
    }

    /// 点了一个网址；设置里可以说要按着 Ctrl 点才算。
    pub(super) fn visit_web(&mut self, to: &str) {
        if settings::now().links == 1 && !self.ui().global::<Find>().get_ctrl_held() {
            return self.toast(t!("按住 Ctrl 并单击以打开链接"));
        }
        self.browse(to);
    }

    /// 网址交给浏览器，别的文件自己打开。
    pub(super) fn browse(&mut self, to: &str) {
        let Some(own) = self.path().cloned() else {
            return;
        };
        match links::goes(to, &own) {
            Goes::Web(a) => self.to_web(&a),
            Goes::File(p) if p == own => self.toast(t!("未找到链接指向的位置")),
            Goes::File(p) => {
                let name = p.file_name().unwrap_or(p.as_os_str());
                let name = name.to_string_lossy().into_owned();
                self.open(&p);
                self.trail.push((own, p));
                self.toast_with(&tf!("已打开“{name}”", name), t!("返回"));
                self.offer.set(Offer::Back);
            }
            Goes::Program(to) => self.toast(&tf!("不支持运行程序：{to}", to)),
            Goes::Missing(to) => self.toast(&tf!("未找到文件：{to}", to)),
            Goes::Away(to) => {
                self.toast(&tf!("出于安全考虑，不打开其他计算机上的文件：{to}", to));
            }
            // 不在放映的时候没有可结束的。
            Goes::Stop => match self.show {
                Some(_) => self.leave_show(),
                None => self.toast(t!("此按钮用于结束放映")),
            },
            Goes::LastSeen => match self.reader.as_ref().and_then(|r| r.before) {
                Some(n) => self.go_page(n),
                None => self.toast(t!("还没有查看过其他幻灯片")),
            },
            Goes::Unknown => self.toast(&tf!("不支持打开此类链接：{to}", to)),
        }
    }

    /// 从链接过来的，回到写着链接的那个文件。
    fn back_to_file(&mut self) -> bool {
        let here = self.path().cloned();
        while let Some((from, to)) = self.trail.pop() {
            if here.as_ref() == Some(&to) {
                self.open(&from);
                return true;
            }
        }
        false
    }

    pub(super) fn go_back(&mut self) {
        let has = self.grid.is_some() || self.reader.is_some();
        if !self.went_back() && has {
            self.toast(t!("没有可返回的位置"));
        }
    }

    /// 回到跟着链接走之前的地方；没有就返回 false。
    fn went_back(&mut self) -> bool {
        let ui = self.ui();
        if let Some(g) = &mut self.grid {
            if g.go_back(&ui) {
                g.layout(&ui);
                return true;
            }
        } else if let Some(r) = &mut self.reader
            && r.go_back()
        {
            self.caret_follows();
            self.layout();
            return true;
        }
        self.back_to_file()
    }

    /// 鼠标的侧键：靠后的那个先回到跟着链接走之前的地方，没有就是上一个文件；靠前的是下一个文件。
    /// 放映时是前后一张。
    pub fn side_button(&mut self, back: bool) {
        let ui = self.ui();
        ui.set_menu(0);
        if self.options.open {
            if back {
                self.back_options();
            }
        } else if self.show.is_some() {
            self.act(if back { Act::PrevPage } else { Act::NextPage });
        } else if !back {
            self.act(Act::NextFile);
        } else if !self.went_back() {
            self.act(Act::PrevFile);
        }
    }

    // --- 表格里的链接 ---

    pub fn press_cell(&mut self, at: (f32, f32), more: bool) {
        self.pressed = at;
        self.more = more;
        self.hand_down(true);
        if self.hand.on {
            return self.on_table(|g, _| g.stop());
        }
        self.on_table(|g, ui| g.press(ui, at.0, at.1, more));
    }

    /// 按着拖：鼠标是连着选，手指是滚动。
    pub fn stretch_cells(&mut self, at: (f32, f32)) {
        if !self.hand_drag_cells(at) {
            self.on_table(|g, ui| g.stretch(ui, at.0, at.1));
        }
    }

    /// 松开了：没有拖着选，就是点了一下。
    pub fn release_cell(&mut self, at: (f32, f32)) {
        self.hand_up();
        if self.hand_was_busy() {
            return;
        }
        let from = self.pressed;
        if self.more || (from.0 - at.0).hypot(from.1 - at.1) >= CLICK {
            return;
        }
        self.hand_tap_cell(at);
        let ui = self.ui();
        let to = self.grid.as_ref().and_then(|g| g.jump(&ui, at.0, at.1));
        let Some(to) = to.filter(|_| self.first_click()) else {
            return;
        };
        match to {
            Jump::Web(a) => self.visit_web(&a),
            Jump::Cells(tab, area) => {
                self.on_table(|g, ui| g.go(ui, tab, area));
                let Some(g) = &self.grid else { return };
                let to = g.called(tab, area);
                self.toast_with(&tf!("已跳转到 {to}", to), t!("返回"));
                self.offer.set(Offer::Back);
            }
        }
    }

    pub fn hover_cell(&mut self, at: (f32, f32)) {
        let ui = self.ui();
        let Some(g) = &mut self.grid else { return };
        let to = match g.hover(&ui, at.0, at.1) {
            Some(Jump::Web(a)) => links::shown(&a).into_owned(),
            Some(Jump::Cells(tab, area)) => tf!("跳转到 {to}", to = g.called(tab, area)),
            None => String::new(),
        };
        let c = ui.global::<Cells>();
        if c.get_address() != to {
            c.set_address(to.into());
        }
    }

    pub fn cell_menu(&mut self, at: (f32, f32)) {
        let ui = self.ui();
        self.on_table(|g, ui| {
            if !g.holds(ui, at.0, at.1) {
                g.press(ui, at.0, at.1, false);
            }
        });
        let Some(g) = &self.grid else { return };
        let web = match g.jump(&ui, at.0, at.1) {
            Some(Jump::Web(a)) => a.to_string(),
            Some(Jump::Cells(..)) => String::new(),
            // 没标成链接的，整格就是一个网址也能打开。
            None => safe(g.content().trim()).unwrap_or_default().to_owned(),
        };
        let c = ui.global::<Cells>();
        let f = ui.global::<Find>();
        f.set_menu_link(web.into());
        f.set_menu_chosen(!c.get_chart());
        // 从右往左的表，行号在右边。
        let left = if c.get_turned() { 0.0 } else { c.get_gutter() };
        ui.invoke_page_menu(at.0 + left, at.1 + c.get_strip());
    }

    // --- 右键菜单 ---

    fn page_menu(&mut self, at: (f32, f32)) {
        let ui = self.ui();
        let f = ui.global::<Find>();
        let web = match self.link_at(at).map(|l| l.to) {
            Some(LinkTarget::Web(a)) => a.to_string(),
            _ => String::new(),
        };
        f.set_menu_link(web.into());
        f.set_menu_chosen(self.reader.as_ref().is_some_and(|r| r.words.any()));
        ui.invoke_page_menu(at.0, at.1);
    }

    /// 右键菜单里的一项。
    pub fn page_does(&mut self, what: &str) {
        let link = self.ui().global::<Find>().get_menu_link();
        match what {
            "copy" => self.act(Act::Copy),
            "all" => self.act(Act::All),
            "find" => self.act(Act::Find),
            "copy-word" => {
                let text = self.ui().global::<Find>().get_menu_word();
                self.put(text.into(), "");
            }
            "link" => self.browse(&link),
            "copy-link" => {
                let a = links::shown(&link);
                self.put(a.strip_prefix("mailto:").unwrap_or(&a).to_owned(), "");
            }
            _ => {}
        }
    }

    // --- 复制 ---

    pub(super) fn copy(&mut self) {
        if let Some(g) = &mut self.grid {
            if !g.copy() {
                self.toast(t!("图表中没有可复制的单元格"));
            }
            return;
        }
        if self.reader.is_some() && self.forbidden() {
            return self.toast(t!("此 PDF 禁止复制文字"));
        }
        if let Some(r) = &mut self.reader
            && !r.words.copy()
        {
            self.toast(t!("请先选择要复制的文字"));
        }
        self.copy_picture();
    }

    /// 设置里说了听从 PDF 的“禁止复制”，而这份正好写了。
    fn forbidden(&self) -> bool {
        settings::now().obey_pdf
            && self.item.as_ref().is_some_and(|i| {
                i.session.info().format == specular_decode::Format::Pdf
                    && ariadne_read::forbids_copying(i.session.source().bytes())
            })
    }

    pub(super) fn choose_all(&mut self) {
        if self.grid.is_some() {
            return self.on_table(|g, _| {
                g.choose_all();
            });
        }
        if let Some(r) = &mut self.reader {
            let n = r.strip.count();
            r.words.choose_all(n);
            self.layout();
        }
    }

    /// 表格里选中的取齐了。
    pub(super) fn put_cells(&mut self, c: crate::cells::Copied) {
        match c.text {
            Some(t) => self.put(t, &c.size),
            None => self.toast(t!("所选内容超过 64 MB，请缩小选择范围")),
        }
    }

    /// 放进剪贴板；`size` 是表格的几行几列。
    pub(super) fn put(&mut self, text: String, size: &str) {
        if text.trim().is_empty() {
            return self.toast(t!("所选区域没有文字"));
        }
        let n = text.chars().filter(|c| !c.is_whitespace()).count();
        // 自动检查时不动用户的剪贴板。
        if self.silent {
            let some: String = text.chars().take(300).collect();
            println!("复制 {} 字节：{some}", text.len());
        } else if let Err(e) = arboard::Clipboard::new().and_then(|mut c| c.set_text(text)) {
            eprintln!("剪贴板：{e}");
            return self.toast(t!("剪贴板正被其他程序占用，请重试"));
        }
        self.toast(&if size.is_empty() {
            tf!("已复制 {n} 个字", n)
        } else {
            tf!("已复制 {size}", size)
        });
    }

    // --- 查找 ---

    pub(super) fn toggle_find(&mut self) {
        if self.ui().global::<Find>().get_open() {
            self.close_find();
        } else {
            self.open_find();
        }
    }

    pub(super) fn open_find(&mut self) {
        let ui = self.ui();
        if self.show.is_some() {
            return;
        }
        let r = self.reader.as_ref().filter(|_| self.desk() != Desk::Font);
        if r.is_none() && self.grid.is_none() && !self.has_plan() {
            return self.toast(t!("仅支持在文档、表格、图纸和地图中查找"));
        }
        let f = ui.global::<Find>();
        // 选中了几个字再按查找，就是要找它。
        let picked = r
            .and_then(|r| r.words.picked())
            .filter(|t| t.chars().count() <= SHORT && !t.contains('\n'));
        if let Some(t) = picked {
            f.set_text(t.into());
        }
        ui.set_menu(0);
        f.set_open(true);
        ui.invoke_take_find();
        let text = f.get_text();
        self.find_typed(&text);
    }

    pub fn find_typed(&mut self, text: &str) {
        let ui = self.ui();
        let f = ui.global::<Find>();
        let how = How {
            cased: f.get_cased(),
            whole: f.get_whole(),
        };
        if let Some(r) = &mut self.reader {
            let (page, pages) = (r.page(), r.strip.count());
            r.words.find(text, how, page, pages);
        } else if let Some(g) = &mut self.grid {
            g.find(text, how);
        } else {
            self.find_in_plan(text, how);
        }
        self.show_found();
        self.layout();
    }

    pub fn find_step(&mut self, forward: bool) {
        if !self.ui().global::<Find>().get_open() {
            return self.open_find();
        }
        let round = if let Some(r) = &mut self.reader {
            r.stop();
            r.words.step(forward).map(|(page, area, round)| {
                r.strip.reveal(page, area);
                round
            })
        } else {
            let ui = self.ui();
            match self.grid.as_mut() {
                Some(g) => g.find_step(&ui, forward),
                None => self.step_in_plan(forward),
            }
        };
        let Some(round) = round else { return };
        self.show_found();
        self.layout();
        if round {
            self.toast(if forward {
                t!("已到达末尾，从开头继续查找")
            } else {
                t!("已到达开头，从末尾继续查找")
            });
        }
    }

    pub fn close_find(&mut self) {
        let ui = self.ui();
        ui.global::<Find>().set_open(false);
        ui.invoke_back_to_keys();
        if let Some(r) = &mut self.reader {
            r.words.stop_finding();
        } else if let Some(g) = &mut self.grid {
            g.stop_finding();
        }
        self.plan = None;
        self.layout();
    }

    /// 查找框里的那行小字。
    pub(super) fn show_found(&self) {
        let (said, found) = match (&self.reader, &self.grid, &self.plan) {
            (Some(r), ..) => r.words.said(),
            (_, Some(g), _) => g.said(),
            (.., Some(p)) => p.said(),
            _ => return,
        };
        let ui = self.ui();
        let f = ui.global::<Find>();
        f.set_count(said.into());
        f.set_found(found);
    }

    /// 换了文件：上一份里选的、找的都不留。书重新排过，接着找同样的字。
    pub(super) fn fresh_words(&mut self, old: Option<Reader>, same: bool) {
        let ui = self.ui();
        let d = ui.global::<Doc>();
        d.set_pointer(0);
        d.set_address(slint::SharedString::default());
        self.plan = None;
        let f = ui.global::<Find>();
        if !same || self.reader.is_none() {
            if f.get_open() {
                f.set_open(false);
                ui.invoke_back_to_keys();
            }
            return;
        }
        let pages = self.reader.as_ref().map_or(1, |r| r.strip.count());
        let near = self.same_chapter(pages);
        if let (Some(old), Some(r)) = (old, &mut self.reader) {
            r.take_over(old, near, self.first.take());
        }
        if f.get_open() {
            let text = f.get_text();
            self.find_typed(&text);
        }
    }
}
