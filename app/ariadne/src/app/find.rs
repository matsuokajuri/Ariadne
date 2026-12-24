//! 正文里选字、复制、查找、点链接；表格的复制和查找也从这里走。

use ariadne_read::words::{LinkTarget, PageLink, safe};

use super::*;
use crate::{Find, frame};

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
        let quiet = right || self.show.is_some();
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
        let Some(r) = &mut self.reader else { return };
        if r.words.drop() {
            return self.layout();
        }
        let over = r.words.over(&seen, at);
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
            Some(LinkTarget::Web(a)) => a.to_string(),
            Some(LinkTarget::Page(n, _)) => format!("第 {} 页", n + 1),
            None => String::new(),
        };
        d.set_address(text.into());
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
        // 习惯双击的人，也只算点了一次。
        let again = self.followed.replace(Instant::now());
        if again.is_none_or(|t| t.elapsed() > TWICE) {
            self.follow(&l.to);
        }
        true
    }

    fn follow(&mut self, to: &LinkTarget) {
        match to {
            LinkTarget::Page(n, down) => {
                let Some(r) = &mut self.reader else { return };
                r.leave_mark();
                r.stop();
                let n = (*n).min(r.strip.count().saturating_sub(1));
                r.strip
                    .go_to(n, down.map_or(0.0, |d| f32::from(d) / 1000.0));
                self.layout();
                self.toast_with(&format!("第 {} 页", n + 1), "回去");
                self.offer_back.set(true);
            }
            LinkTarget::Web(a) => match safe(a) {
                Some(a) if self.silent => println!("打开网址：{a}"),
                Some(a) if frame::browse(a) => self.toast("交给浏览器打开了"),
                Some(_) => self.toast("系统没能打开这个网址"),
                None => self.toast(&format!("Ariadne 只打开网址和邮箱，不打开：{a}")),
            },
        }
    }

    pub(super) fn go_back(&mut self) {
        let Some(r) = &mut self.reader else { return };
        if r.go_back() {
            self.layout();
        } else {
            self.toast("没有要回去的地方");
        }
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
            "link" => self.follow(&LinkTarget::Web(link.as_str().into())),
            "copy-link" => {
                let a = link.as_str();
                self.put(a.strip_prefix("mailto:").unwrap_or(a).to_owned());
            }
            _ => {}
        }
    }

    // --- 复制 ---

    pub(super) fn copy(&mut self) {
        if let Some(r) = &mut self.reader
            && !r.words.copy()
        {
            self.toast("先选中要复制的字");
        }
    }

    pub(super) fn choose_all(&mut self) {
        if let Some(r) = &mut self.reader {
            let n = r.strip.count();
            r.words.choose_all(n);
            self.layout();
        }
    }

    /// 放进剪贴板。
    pub(super) fn put(&mut self, text: String) {
        if text.is_empty() {
            return self.toast("选中的地方没有字");
        }
        let n = text.chars().filter(|c| !c.is_whitespace()).count();
        // 自动检查时不动用户的剪贴板。
        if self.silent {
            println!("复制：{text}");
        } else if let Err(e) = arboard::Clipboard::new().and_then(|mut c| c.set_text(text)) {
            eprintln!("剪贴板：{e}");
            return self.toast("别的程序正占着剪贴板，再按一次试试");
        }
        self.toast(&format!("复制了 {n} 个字"));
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
        let Some(r) = self.reader.as_ref().filter(|_| self.desk() != Desk::Font) else {
            return self.toast("文档和表格里才能查找");
        };
        let f = ui.global::<Find>();
        // 选中了几个字再按查找，就是要找它。
        let picked = r
            .words
            .picked()
            .filter(|t| t.chars().count() <= SHORT && !t.contains('\n'));
        if let Some(t) = picked {
            f.set_text(t.into());
        }
        f.set_open(true);
        ui.invoke_take_find();
        let text = f.get_text();
        self.find_typed(&text);
    }

    pub fn find_typed(&mut self, text: &str) {
        if let Some(r) = &mut self.reader {
            let (page, pages) = (r.page(), r.strip.count());
            r.words.find(text, page, pages);
        }
        self.show_found();
        self.layout();
    }

    pub fn find_step(&mut self, forward: bool) {
        if !self.ui().global::<Find>().get_open() {
            return self.open_find();
        }
        let Some(r) = &mut self.reader else { return };
        r.stop();
        let Some((page, area, round)) = r.words.step(forward) else {
            return;
        };
        r.strip.reveal(page, area);
        self.show_found();
        self.layout();
        if round {
            self.toast(if forward {
                "找到末尾了，从头接着找"
            } else {
                "找到开头了，从末尾接着找"
            });
        }
    }

    pub fn close_find(&mut self) {
        let ui = self.ui();
        ui.global::<Find>().set_open(false);
        ui.invoke_back_to_keys();
        if let Some(r) = &mut self.reader {
            r.words.stop_finding();
        }
        self.layout();
    }

    /// 查找框里的那行小字。
    pub(super) fn show_found(&self) {
        let Some(r) = &self.reader else { return };
        let ui = self.ui();
        let f = ui.global::<Find>();
        let (said, found) = r.words.said();
        f.set_count(said.into());
        f.set_found(found);
    }

    /// 换了文件：上一份里选的、找的都不留。书重新排过，接着找同样的字。
    pub(super) fn fresh_words(&mut self, old: Option<Reader>, same: bool) {
        let ui = self.ui();
        let d = ui.global::<Doc>();
        d.set_pointer(0);
        d.set_address(slint::SharedString::default());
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
            r.take_over(old, near, self.first.take().as_deref());
        }
        if f.get_open() {
            let text = f.get_text();
            self.find_typed(&text);
        }
    }
}
