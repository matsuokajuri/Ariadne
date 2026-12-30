//! 换文件、胶片条、放映，左边一栏和右边的面板。

use super::play::dice;
use super::*;

/// 右边面板的几种，和 `types.slint` 里的 `Side.panel` 一致。
const INFO: i32 = 1;
const WAYS: i32 = 2;
const PARTS: i32 = 3;
const SHADES: i32 = 4;
const LIGHTS: i32 = 5;

/// 左边那一栏的三页。
const THUMBS: i32 = 0;
const LIST: i32 = 1;
const NOTES: i32 = 2;

impl App {
    // --- 胶片条 ---

    pub(super) fn show_films(&mut self) {
        let Some(own) = self.path().cloned() else {
            return;
        };
        if self.desk() != Desk::Picture {
            return;
        }
        let ui = self.ui();
        if !self
            .films
            .as_ref()
            .is_some_and(|f| f.same(&self.files, &own))
        {
            self.films = Some(Films::new(&ui, &self.files, &own, self.waker()));
        }
        if let Some(f) = &mut self.films {
            ui.global::<Side>().set_has_strip(f.len() > 1);
            f.show(&ui, &own);
        }
    }

    pub(super) fn take_films(&mut self) {
        let ui = self.ui();
        if let Some(f) = &mut self.films
            && f.take()
        {
            f.layout(&ui);
        }
    }

    pub fn pick_film(&mut self, i: i32) {
        let to = usize::try_from(i)
            .ok()
            .and_then(|i| self.films.as_ref()?.path(i))
            .and_then(|p| self.files.iter().position(|f| f == p));
        if let Some(at) = to {
            self.go_file(at);
        }
    }

    pub fn film_wheel(&mut self, d: f32) {
        let ui = self.ui();
        if let Some(f) = &mut self.films {
            f.wheel(&ui, d);
        }
    }

    // --- 左边一栏 ---

    /// 缩略图、目录、章节：有就能打开，开没开着按类别记着。
    /// `same`：还是这个文件，只是重新排过。
    pub(super) fn show_rail(&mut self, same: bool) {
        let ui = self.ui();
        let side = ui.global::<Side>();
        let desk = self.desk();
        let pages = self.item.as_ref().map_or(0, |i| i.pages);
        let thumbs = matches!(desk, Desk::Slides | Desk::Paper) && pages > 1;
        let listed = ui.get_chapters().row_count() > 0;
        let noted = self.notes.is_some();
        side.set_has_thumbs(thumbs);
        side.set_has_rail(thumbs || listed || noted);
        let has = [(thumbs, THUMBS), (listed, LIST), (noted, NOTES)];
        let tabs: Vec<i32> = has.iter().filter(|h| h.0).map(|h| h.1).collect();
        let names: Vec<&str> = tabs
            .iter()
            .map(|t| match *t {
                THUMBS => t!("缩略图"),
                LIST => t!("目录"),
                _ => t!("批注"),
            })
            .collect();
        side.set_rail_tip(ariadne_lang::list(&names).into());
        let names = names.into_iter().map(slint::SharedString::from);
        side.set_rail_names(ModelRc::new(VecModel::from_iter(names)));
        // 有目录的先看目录；幻灯片认画面比认标题快。
        let first = if listed && (desk != Desk::Slides || !thumbs) {
            LIST
        } else {
            tabs.first().copied().unwrap_or(THUMBS)
        };
        if !same {
            side.set_rail_over(false);
        }
        let was = side.get_rail_tab();
        let tab = if same && tabs.contains(&was) {
            was
        } else {
            first
        };
        side.set_rail_tab(tab);
        side.set_rail_at(tabs.iter().position(|t| *t == tab).unwrap_or(0) as i32);
        self.tabs = tabs;
        let own = matches!(desk, Desk::Slides | Desk::Paper) || self.album.is_some();
        side.set_rail(self.memory.rail(desk::name(desk)).unwrap_or(own));
    }

    /// 左边一栏；看图时是底下的胶片条。
    pub fn toggle_rail(&mut self) {
        let ui = self.ui();
        let side = ui.global::<Side>();
        let desk = self.desk();
        if desk == Desk::Picture {
            let on = !side.get_strip();
            side.set_strip(on);
            self.memory.set_rail("picture", on);
        } else if side.get_has_rail() && ui.get_narrow() {
            return side.set_rail_over(!side.get_rail_over());
        } else if side.get_has_rail() {
            let on = !side.get_rail();
            side.set_rail(on);
            self.memory.set_rail(desk::name(desk), on);
        } else if self.searching {
            return self.toast(t!("正在读取目录…"));
        } else {
            return self.toast(t!("此文件没有目录"));
        }
        self.save_later();
    }

    pub fn pick_rail(&mut self, at: i32) {
        let tab = usize::try_from(at).ok().and_then(|i| self.tabs.get(i));
        let Some(&tab) = tab else { return };
        let ui = self.ui();
        let side = ui.global::<Side>();
        side.set_rail_at(at);
        side.set_rail_tab(tab);
        self.ui().invoke_reveal_page();
    }

    // --- 右边的面板 ---

    /// 按 L 打开哪一个：这一类内容自己的；没有的话，图像上叠加的内容也算。
    pub(super) fn own_panel(&self) -> i32 {
        let own = desk::panel(self.desk());
        if self.has_light() {
            LIGHTS
        } else if self.probes() && !self.has_panel(own) && self.has_panel(WAYS) {
            WAYS
        } else {
            own
        }
    }

    fn has_panel(&self, p: i32) -> bool {
        let ui = self.ui();
        match p {
            INFO => self.item.is_some(),
            WAYS => ui.get_ways().row_count() > 0,
            PARTS => ui.get_parts().row_count() > 1,
            SHADES => ui.global::<Side>().get_has_window(),
            LIGHTS => self.has_light(),
            _ => false,
        }
    }

    /// 换了文件：信息开着就还是信息，不然看这一类自己的面板上次开没开着。
    pub(super) fn show_panel(&mut self) {
        let light = self.has_light();
        let own = if light {
            LIGHTS
        } else {
            desk::panel(self.desk())
        };
        let parts = self.item.as_ref().is_some_and(|i| i.pages > 1);
        let has = match own {
            // 名字还没读出来，不过一定会有。
            PARTS => parts,
            SHADES => self.item.as_ref().is_some_and(|i| i.shade.is_some()),
            p => self.has_panel(p),
        };
        let open = |name: &str, usual| self.memory.rail(name).unwrap_or(usual);
        let p = if open("info", false) {
            INFO
        } else if light && open("light", true) {
            LIGHTS
        } else if has && !light && open(&panel_name(self.desk()), own == PARTS) {
            own
        } else {
            0
        };
        self.ui().global::<Side>().set_panel(p);
        if p == INFO {
            self.ask_facts();
        }
    }

    pub fn toggle_panel(&mut self, p: i32) {
        let ui = self.ui();
        let side = ui.global::<Side>();
        if p == 0 || !self.has_panel(p) {
            if self.item.is_some() {
                self.toast(t!("此文件没有可用的选项"));
            }
            return;
        }
        let on = side.get_panel() != p;
        side.set_panel(if on { p } else { 0 });
        if p == INFO {
            self.memory.set_rail("info", on);
        } else if p == LIGHTS {
            self.memory.set_rail("light", on);
            self.memory.set_rail("info", false);
        } else if p != desk::panel(self.desk()) {
            // 叠加的内容不是每幅图都有，不记着。
            self.memory.set_rail("info", false);
        } else {
            self.memory.set_rail(&panel_name(self.desk()), on);
            // 换成别的面板，就不再是一直开着信息。
            self.memory.set_rail("info", false);
        }
        self.save_later();
        if p == INFO && on {
            self.ask_facts();
        }
    }

    fn ask_facts(&mut self) {
        let (Some(item), Some(path)) = (&self.item, self.path().cloned()) else {
            return;
        };
        let session = Arc::clone(&item.session);
        let visit = self.visit;
        self.work("ariadne-facts", move || {
            Some(Reply::Facts(visit, ariadne_read::facts(&path, &*session)))
        });
    }

    /// 有一项变了，信息面板开着就重新列一遍。
    pub(super) fn recount_facts(&mut self) {
        if self.ui().global::<Side>().get_panel() == INFO {
            self.ask_facts();
        }
    }

    pub(super) fn show_facts(&self, all: &[Facts]) {
        self.show_histogram();
        let title = |t: &str| Fact {
            label: t.into(),
            value: slint::SharedString::default(),
        };
        // 没读全的地方说在最前面。
        let lacks = self.item.as_ref().map(|l| l.lacks.as_slice());
        let lacks = lacks.unwrap_or_default().iter().map(|t| {
            // 有的写成“名称：内容”，冒号每种语言不一样。
            let colon = ariadne_lang::pair("", "");
            let (label, value) = t.split_once(&colon).unwrap_or((t!("注意"), t));
            Fact {
                label: label.into(),
                value: value.into(),
            }
        });
        let first = lacks.len() > 0;
        let upscale = self.upscale_status().map(|s| {
            let now = Fact {
                label: t!("状态").into(),
                value: s.text().into(),
            };
            [title(t!("RTX 视频超分")), now]
        });
        let rows = all.iter().flat_map(|f| {
            std::iter::once(title(&f.title)).chain(f.rows.iter().map(|(k, v)| Fact {
                label: k.as_str().into(),
                value: v.as_str().into(),
            }))
        });
        self.ui()
            .global::<Side>()
            .set_facts(ModelRc::new(VecModel::from_iter(
                first
                    .then(|| title(t!("内容不完整")))
                    .into_iter()
                    .chain(lacks)
                    .chain(upscale.into_iter().flatten())
                    .chain(rows),
            )));
        self.ui().invoke_take_keys();
    }

    // --- 放映 ---

    pub(super) fn toggle_show(&mut self) {
        if self.show.is_some() {
            self.leave_show();
        } else {
            self.start_show();
        }
    }

    /// 幻灯片和文档从正看的这一张起，一张占满屏幕；图片一张张自己换。别的就是全屏。
    pub(super) fn start_show(&mut self) {
        if !matches!(self.desk(), Desk::Slides | Desk::Paper | Desk::Picture) {
            return self.act(Act::Fullscreen);
        }
        self.show = Some(Show {
            kept: None,
            run: true,
            over: false,
            full: self.full,
            deck: self.deck(),
            blank: 0,
            typed: String::new(),
        });
        self.ui().set_show(true);
        self.view.set_fit();
        self.start_long(true);
        if !self.full {
            self.set_full(true);
        }
        self.keep_showing();
        self.stirred();
        self.layout();
    }

    /// 放照片的顺序，从正看着的这张起；只在图里走。
    pub(super) fn deck(&self) -> Vec<PathBuf> {
        if self.desk() != Desk::Picture {
            return Vec::new();
        }
        let mut list: Vec<usize> = (0..self.files.len())
            .filter(|&i| i == self.at || files::is_picture(&self.files[i]))
            .collect();
        if settings::now().shuffle == 1 {
            // 洗牌：从后往前，每张和前面随便一张换。
            for i in (1..list.len()).rev() {
                list.swap(i, dice(i as u64 + 1) as usize);
            }
        }
        let here = list.iter().position(|&i| i == self.at).unwrap_or(0);
        if settings::now().shuffle == 1 {
            list.swap(0, here);
        }
        list.into_iter().map(|i| self.files[i].clone()).collect()
    }

    /// 放映时打开了一个文件：接着放。
    pub(super) fn keep_showing(&mut self) {
        // 放映时打开了别处的图片：顺序照新的文件夹重新排。
        let own = self.path();
        let strange = |s: &Show| !own.is_some_and(|p| s.deck.contains(p));
        if self.desk() == Desk::Picture && self.show.as_ref().is_some_and(strange) {
            let deck = self.deck();
            if let Some(s) = &mut self.show {
                s.deck = deck;
            }
        }
        let ui = self.ui();
        let Some(show) = &mut self.show else { return };
        show.over = false;
        ui.set_show_over(false);
        if let Some(r) = &mut self.reader {
            r.stop();
            let s = &mut r.strip;
            show.kept = Some((s.flow, s.fit, s.frame));
            let page = s.page();
            s.frame = Frame {
                gap: 0.0,
                pad: 0.0,
                gutter: 0.0,
                cap: f32::INFINITY,
                corner: false,
            };
            s.flow = Flow::Page;
            s.set_fit(Fit::Page);
            s.go(page);
            return self.layout();
        }
        ui.set_playing(show.run);
        if show.run {
            let hold = settings::now().hold();
            self.after(&self.step_timer, hold, |a| a.step_show(true));
        } else {
            self.step_timer.stop();
        }
    }

    pub(super) fn leave_show(&mut self) {
        let Some(show) = self.show.take() else { return };
        self.step_timer.stop();
        let ui = self.ui();
        ui.set_show(false);
        ui.set_show_blank(0);
        ui.set_show_over(false);
        ui.set_playing(self.playing.as_ref().is_some_and(Playing::is_playing));
        if let (Some((flow, fit, frame)), Some(r)) = (show.kept, &mut self.reader) {
            let page = r.page();
            r.strip.frame = frame;
            r.strip.flow = flow;
            r.strip.set_fit(fit);
            r.strip.go(page);
            // 放映时翻到了别的页，光标跟过来。
            if r.words.caret_page() != Some(page) {
                r.words.head_for(crate::words::Due::Head(page), false);
            }
        }
        if self.full != show.full {
            self.set_full(show.full);
        }
        self.start_long(true);
        self.stirred();
        self.layout();
    }

    /// 放映时往前、往后一张。最后一张再往后是结束的黑屏，再按一下回去。
    pub(super) fn step_show(&mut self, forward: bool) {
        let ui = self.ui();
        let Some(show) = &mut self.show else { return };
        let Some(r) = &mut self.reader else {
            return self.step_photo(forward);
        };
        if show.over {
            if forward {
                return self.leave_show();
            }
            show.over = false;
        } else if r.has_hidden() {
            match r.next_shown(forward) {
                Some(to) => r.strip.go(to),
                None => show.over = forward,
            }
        } else if !r.strip.turn(forward) {
            show.over = forward;
        }
        ui.set_show_over(show.over);
        self.layout();
    }

    /// 放照片：只在图里走，放完了从头再来；设置里说了放完就结束的，黑屏，再按一下回去。
    fn step_photo(&mut self, forward: bool) {
        let own = self.path().cloned();
        let Some(show) = &mut self.show else { return };
        if show.over {
            if forward {
                return self.leave_show();
            }
            return self.keep_showing();
        }
        let n = show.deck.len();
        let here = show.deck.iter().position(|p| Some(p) == own.as_ref());
        let Some(here) = here.filter(|_| n > 1) else {
            return self.keep_showing();
        };
        if forward && here + 1 == n && settings::now().show_end == 1 {
            show.over = true;
            self.step_timer.stop();
            return self.ui().set_show_over(true);
        }
        let to = &show.deck[if forward { here + 1 } else { here + n - 1 } % n];
        match self.files.iter().position(|p| p == to) {
            Some(at) if at != self.at => self.go_file(at),
            _ => self.keep_showing(),
        }
    }

    /// 放照片：去第一张、最后一张。
    fn edge_photo(&mut self, start: bool) {
        let Some(show) = &self.show else { return };
        let to = if start {
            show.deck.first()
        } else {
            show.deck.last()
        };
        match to.and_then(|p| self.files.iter().position(|f| f == p)) {
            Some(at) if at != self.at => self.go_file(at),
            _ => self.keep_showing(),
        }
    }

    /// 停在这张，或者接着换。
    pub(super) fn hold_show(&mut self) {
        if let Some(s) = &mut self.show {
            s.run = !s.run;
            self.keep_showing();
        }
    }

    /// 黑屏、白屏；再来一次，或者按别的键，接着看。
    fn blank(&mut self, how: i32) {
        let Some(s) = &mut self.show else { return };
        s.blank = if s.blank == how { 0 } else { how };
        let blank = s.blank;
        self.ui().set_show_blank(blank);
    }

    pub(super) fn unblank(&mut self) {
        let blank = self.show.as_ref().map_or(0, |s| s.blank);
        if blank != 0 {
            self.blank(blank);
        }
    }

    /// 放映时按数字：记下来，按 Enter 键去那一张。`true` 表示这个键用掉了。
    pub(super) fn type_in_show(&mut self, text: &str) -> bool {
        let digit = text.chars().next().filter(char::is_ascii_digit);
        let (Some(show), true) = (&mut self.show, self.reader.is_some()) else {
            return false;
        };
        if let Some(c) = digit.filter(|_| text.len() == 1) {
            if show.typed.len() < 6 {
                show.typed.push(c);
            }
            let page = show.typed.clone();
            self.toast(&tf!("第 {page} 页", page));
            return true;
        }
        let typed = std::mem::take(&mut show.typed);
        if typed.is_empty() || text != char::from(Key::Return).to_string() {
            return false;
        }
        if let (Some(r), Ok(n)) = (&self.reader, typed.parse::<u32>()) {
            let last = r.strip.count().max(1);
            show.over = false;
            self.ui().set_show_over(false);
            self.go_page(n.clamp(1, last) - 1);
        }
        true
    }

    /// 放映时按键的意思；没管的照平常处理。
    pub(super) fn act_in_show(&mut self, a: Act) -> bool {
        // 黑着、白着的时候，别的键只是接着看。
        let on = !matches!(a, Act::Blank(_) | Act::Leave | Act::Show | Act::Fullscreen);
        if on && self.show.as_ref().is_some_and(|s| s.blank != 0) {
            self.unblank();
            return true;
        }
        match a {
            Act::Blank(white) => self.blank(if white { 2 } else { 1 }),
            Act::NextPage | Act::ScreenDown => self.step_show(true),
            Act::PrevPage | Act::ScreenUp => self.step_show(false),
            Act::Leave | Act::Show | Act::Fullscreen => self.leave_show(),
            Act::PlayPause => self.hold_show(),
            Act::Start | Act::End => {
                if let Some(s) = &mut self.show {
                    s.over = false;
                }
                self.ui().set_show_over(false);
                if let Some(r) = self.reader.as_mut().filter(|r| r.has_hidden()) {
                    let to = r.edge_shown(a == Act::Start);
                    r.strip.go(to);
                    self.layout();
                } else if self.reader.is_some() {
                    self.go_edge(a == Act::Start);
                } else {
                    self.edge_photo(a == Act::Start);
                }
            }
            // 放映时没有这些。
            Act::Rail | Act::Panel | Act::Info | Act::Ruler | Act::Rotate => {}
            _ => return false,
        }
        true
    }
}

/// 这一类自己的面板开没开着，记在哪个名字下。
fn panel_name(d: Desk) -> String {
    format!("{}-panel", desk::name(d))
}
