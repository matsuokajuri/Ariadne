//! 设置页：把 `settings.rs` 里的表变成界面，把改的每一项用到正看着的东西上。

use std::collections::HashMap;

use ariadne_lang::Key;
use ariadne_read::review;
use slint::platform::Key as K;
use specular_video::eq;

use super::*;
use crate::editors::{self, Now as Set, Program, SORTS};
use crate::settings::{At, Kind, Row, Settings, TABS};
use crate::sound::Devices;
use crate::update::{self, Asked};
use crate::{Band, Keys, Look, Opt, OptGroup, OptKind, Options as Page, P, crash, frame, opens};

const HOME: &str = "https://github.com/matsuokajuri/Ariadne";

/// 均衡器预设的名字，和 [`eq::PRESETS`] 一一对应。
const PRESETS: [(&str, Key); 10] = [
    ("flat", key!("平直")),
    ("bass-boost", key!("低音增强")),
    ("treble-boost", key!("高音增强")),
    ("vocal", key!("人声")),
    ("classical", key!("古典")),
    ("rock", key!("摇滚")),
    ("pop", key!("流行")),
    ("jazz", key!("爵士")),
    ("loudness", key!("响度补偿")),
    ("spoken-word", key!("语音")),
];

/// 几段频率的名字，和 [`eq::BANDS`] 一一对应。
const BANDS: [&str; 10] = [
    "31", "63", "125", "250", "500", "1k", "2k", "4k", "8k", "16k",
];

/// 棋盘格的一小块，铺满就是透明的地方。
fn checks() -> slint::Image {
    const HALF: u32 = 12;
    let mut tile = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(HALF * 2, HALF * 2);
    for (i, p) in tile.make_mut_slice().iter_mut().enumerate() {
        let i = i as u32;
        let dark = (i % (HALF * 2) / HALF + i / (HALF * 2) / HALF) % 2 == 1;
        *p = [if dark { 0xcc } else { 0xff }; 3].into();
    }
    slint::Image::from_rgb8(tile)
}

/// 按一下还要再按一下才算的。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sure {
    Forget,
    Reset,
}

type Rows = Rc<VecModel<Opt>>;

/// 点进去的那一页。
#[derive(Clone, Copy)]
enum Inside {
    /// 一类文件要登记哪些格式。
    Formats(&'static opens::Group),
    /// 每一类用什么软件编辑。
    Editors,
}

fn inside(id: &str) -> Option<Inside> {
    match id {
        "editors" => Some(Inside::Editors),
        _ => opens::find(id).map(Inside::Formats),
    }
}

/// 编辑软件那一页，一行最后的“选择其他程序…”。
const OTHER: Key = key!("选择其他程序…");

/// 设置页开着时要记的。
#[derive(Default)]
pub struct Options {
    pub open: bool,
    tab: usize,
    /// 正等着给它按一个新键。
    waiting: Option<String>,
    sure: Option<Sure>,
    /// 声卡和字体；没问到以前是空的。
    devices: Option<Devices>,
    fonts: Option<Vec<String>>,
    asked: bool,
    /// 在 Windows 里登记了没有。
    known: Option<opens::Known>,
    inside: Option<Inside>,
    /// 键盘停在哪里；用鼠标的时候是空的。
    pub(super) aim: Option<super::aim::Aim>,
    /// 编辑软件那一页，每一行的单子里是哪些程序。
    programs: HashMap<usize, Vec<Program>>,
    /// 界面上现在摆着的。
    pub(super) shown: Vec<(String, Rows)>,
    /// 单子没变就不换新的，拉开着的不会跳。
    lists: HashMap<String, (Vec<String>, ModelRc<slint::SharedString>)>,
    /// 一片格式各开着没有；只改变了的，正点着的不会闪。
    flags: HashMap<String, Rc<VecModel<bool>>>,
}

impl Options {
    /// 看着第几个分类。
    pub(super) fn tab(&self) -> usize {
        self.tab
    }

    /// 点进了哪一页。
    pub(super) fn within(&self) -> bool {
        self.inside.is_some()
    }

    pub fn heard(&mut self, v: Devices) {
        self.devices = Some(v);
    }

    /// 现在有哪些声卡；还没问到就是空的。
    pub fn outlets(&self) -> Option<&Devices> {
        self.devices.as_ref()
    }

    fn cards(&self) -> &[(String, String)] {
        self.devices.as_ref().map_or(&[], |d| &d.list)
    }

    pub fn lettered(&mut self, v: Vec<(String, bool)>) {
        self.fonts = Some(v.into_iter().map(|(n, _)| n).collect());
    }

    fn list(&mut self, id: &str, names: Vec<String>) -> ModelRc<slint::SharedString> {
        match self.lists.get(id) {
            Some((old, m)) if *old == names => m.clone(),
            _ => {
                let m = ModelRc::new(VecModel::from_iter(names.iter().map(Into::into)));
                self.lists.insert(id.to_owned(), (names, m.clone()));
                m
            }
        }
    }

    fn flags(&mut self, id: &str, on: Vec<bool>) -> ModelRc<bool> {
        let m = match self.flags.get(id) {
            Some(m) if m.row_count() == on.len() => {
                for (i, v) in on.into_iter().enumerate() {
                    if m.row_data(i) != Some(v) {
                        m.set_row_data(i, v);
                    }
                }
                m
            }
            _ => self
                .flags
                .entry(id.to_owned())
                .insert_entry(Rc::new(VecModel::from(on)))
                .into_mut(),
        };
        ModelRc::from(Rc::clone(m))
    }

    /// 字体的单子，第一个是“不选”。
    fn fonts(&self, usual: &str, own: &str) -> (Vec<String>, usize) {
        let mut names = vec![usual.to_owned()];
        names.extend(self.fonts.iter().flatten().cloned());
        let at = pick(&mut names, own, || tf!("{name}（未安装）", name = own));
        (names, at)
    }

    /// 界面能用的语言，都用它自己写的名字；第一个是跟着系统。
    fn languages(s: &Settings) -> (Vec<String>, usize) {
        let own = ariadne_lang::system().name;
        let mut names = vec![ariadne_lang::aside(t!("跟随系统"), own)];
        names.extend(ariadne_lang::ALL.iter().map(|l| l.name.to_owned()));
        let at = ariadne_lang::ALL.iter().position(|l| l.tag == s.lang);
        (names, at.map_or(0, |i| i + 1))
    }

    fn voices(s: &Settings) -> (Vec<String>, usize) {
        let name = |code: &&str| match *code {
            "" => t!("文件默认").to_owned(),
            c => crate::voices::language(c),
        };
        let names: Vec<String> = settings::VOICES.iter().map(name).collect();
        let at = usize::from(s.voice).min(names.len() - 1);
        (names, at)
    }

    fn subtitles(s: &Settings) -> (Vec<String>, usize) {
        let name = |i: &u8| match settings::SUBTITLES[usize::from(*i)] {
            "own" => t!("跟随界面语言").to_owned(),
            "" => t!("文件默认").to_owned(),
            "hans" => t!("简体中文").to_owned(),
            "hant" => t!("繁体中文").to_owned(),
            c => crate::subs::language_name(c),
        };
        let shown = &settings::SUBTITLES_SHOWN;
        let at = shown.iter().position(|i| *i == s.sub_lang);
        (shown.iter().map(name).collect(), at.unwrap_or(0))
    }

    /// 声卡的单子，第一个是系统默认的。
    fn devices(&self, s: &Settings) -> (Vec<String>, usize) {
        let all = self.cards();
        let mut names = vec![t!("跟随系统").to_owned()];
        names.extend(all.iter().map(|(_, n)| n.clone()));
        if s.device.is_empty() {
            return (names, 0);
        }
        let at = all.iter().position(|(id, _)| *id == s.device);
        let at = at.map(|i| i + 1).unwrap_or_else(|| {
            names.push(if self.devices.is_some() {
                tf!("{name}（未连接）", name = s.device_name)
            } else {
                s.device_name.clone()
            });
            names.len() - 1
        });
        (names, at)
    }
}

/// `own` 是第几个；单子里没有就补在最后。空的是第一个。
fn pick(names: &mut Vec<String>, own: &str, missing: impl Fn() -> String) -> usize {
    if own.is_empty() {
        return 0;
    }
    let at = names.iter().skip(1).position(|n| n == own);
    at.map(|i| i + 1).unwrap_or_else(|| {
        names.push(missing());
        names.len() - 1
    })
}

fn preset_name(id: &str) -> &str {
    PRESETS
        .iter()
        .find(|p| p.0 == id)
        .map_or(id, |p| p.1.text())
}

/// 并排放得下的才并排，不然拉开一个单子。
fn side_by_side(names: &[String]) -> bool {
    // 汉字、假名和谚文占两格。
    let wide = |c: char| match c {
        '\u{1100}'..='\u{11ff}' | '\u{2e80}'..='\u{d7ff}' | '\u{f900}'..='\u{ffee}' => 2,
        _ => 1,
    };
    names.len() <= 4
        && names
            .iter()
            .flat_map(|n| n.chars())
            .map(wide)
            .sum::<usize>()
            <= 34
}

/// 别的项关着时用不上的。
fn usable(id: &str, s: &Settings) -> bool {
    match id {
        "preset" | "bands" => s.eq,
        "measure" => s.level > 0,
        "resume" => s.remember,
        _ => true,
    }
}

fn file_name(p: &str) -> String {
    let name = Path::new(p).file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

impl App {
    // --- 打开和关上 ---

    pub(super) fn toggle_options(&mut self) {
        if self.options.open {
            return self.close_options();
        }
        if self.show.is_some() {
            self.leave_show();
        }
        self.options.open = true;
        // 别的窗口可能刚改过。
        self.options.known = opens::known();
        let ui = self.ui();
        ui.set_menu(0);
        // 只有悬浮窗里的能停键盘；原来停在后面哪个按钮上，先收回来。
        ui.global::<crate::Keys>().set_sheet(true);
        ui.invoke_back_to_keys();
        let page = ui.global::<Page>();
        self.show_tabs();
        page.set_open(true);
        page.set_query(Default::default());
        self.ask_lists();
        self.pick_options(self.options.tab as i32);
    }

    fn show_tabs(&self) {
        let names = TABS.iter().map(|t| t.name.text().into());
        let names = ModelRc::new(VecModel::from_iter(names));
        self.ui().global::<Page>().set_tabs(names);
    }

    pub fn close_options(&mut self) {
        if !std::mem::take(&mut self.options.open) {
            return;
        }
        self.options.waiting = None;
        self.options.sure = None;
        self.step_out();
        self.options.aim = None;
        self.watch_devices();
        let ui = self.ui();
        ui.global::<Page>().set_open(false);
        ui.global::<crate::Keys>().set_sheet(false);
        ui.invoke_back_to_keys();
        self.layout();
    }

    /// 往回走一步：点进去的那一页先出来，再是关上设置。
    pub fn back_options(&mut self) {
        if self.step_out() {
            self.show_options();
        } else {
            self.close_options();
        }
    }

    /// 从点进去的那一页出来，还停在原来的地方。
    fn step_out(&mut self) -> bool {
        let was = self.options.inside.take();
        // 键盘停回进去的那一项上。
        if let (Some(p), Some(aim)) = (was, &mut self.options.aim) {
            let from = match p {
                Inside::Formats(g) => g.id,
                Inside::Editors => "editors",
            };
            *aim = super::aim::Aim::Row(from.to_owned(), 0);
        }
        let was = was.is_some();
        if was {
            let ui = self.ui();
            ui.global::<Page>().set_inside(Default::default());
            ui.invoke_enter_options(false);
        }
        was
    }

    /// 声卡和字体要问系统，慢，在后台问。声卡随时会插拔，开着设置页就一直看着。
    fn ask_lists(&mut self) {
        self.watch_devices();
        if !std::mem::replace(&mut self.options.asked, true) {
            self.work("ariadne-fonts", || {
                Some(Reply::Fonts(ariadne_read::families()))
            });
        }
    }

    pub fn pick_options(&mut self, tab: i32) {
        self.options.tab = usize::try_from(tab).unwrap_or(0).min(TABS.len() - 1);
        self.step_out();
        self.options.waiting = None;
        self.options.sure = None;
        let ui = self.ui();
        let page = ui.global::<Page>();
        page.set_tab(self.options.tab as i32);
        page.set_query(Default::default());
        page.set_turn(page.get_turn() + 1);
        self.show_options();
    }

    pub fn search_options(&mut self) {
        self.step_out();
        self.options.aim = None;
        self.options.waiting = None;
        self.options.sure = None;
        let ui = self.ui();
        let page = ui.global::<Page>();
        page.set_turn(page.get_turn() + 1);
        self.show_options();
    }

    /// 设置页开着时的按键：只管关上、翻动和播放，别的不动后面的内容。
    pub(super) fn option_key(
        &mut self,
        press: Option<&keys::Press>,
        text: &str,
        shift: bool,
    ) -> bool {
        let ui = self.ui();
        let is = |k: K| text == char::from(k).to_string();
        // 按住不放，只有走动的键接着算。等着按新的快捷键时一下也不算，不然点出它的回车还没松开，
        // 就被当成了新的键。
        let walks = [
            K::UpArrow,
            K::DownArrow,
            K::LeftArrow,
            K::RightArrow,
            K::PageUp,
            K::PageDown,
            K::Home,
            K::End,
            K::Tab,
            K::Backtab,
        ];
        if input::again() && (self.options.waiting.is_some() || !walks.into_iter().any(is)) {
            return true;
        }
        if let Some(id) = self.options.waiting.clone() {
            if is(K::Escape) {
                self.options.waiting = None;
            } else if let Some(p) = press {
                self.options.waiting = None;
                if let Err(who) = keys::set(&id, p) {
                    self.toast(&tf!("{keys} 已分配给“{action}”", keys = p, action = who));
                }
                self.rekey();
            }
            self.show_options();
            return true;
        }
        if is(K::Escape) {
            if !ui.invoke_fold_options() {
                self.back_options();
            }
            return true;
        }
        if (is(K::Return) || is(K::Space)) && self.choose_listed() {
            return true;
        }
        let page = ui.get_options_h() * 0.85;
        let plain = press.is_none_or(|p| !p.ctrl && !p.alt);
        // 拉开着单子就在单子里走；键盘停在哪一项上就从那一项走；都不是，滚页面。
        for (k, by, rows) in [
            (K::DownArrow, 64.0, 1),
            (K::UpArrow, -64.0, -1),
            (K::PageDown, page, 10),
            (K::PageUp, -page, -10),
            (K::Home, -1e6, -100_000),
            (K::End, 1e6, 100_000),
        ] {
            if is(k) {
                if !ui.invoke_walk_options(rows) && !(plain && self.aim_key(text, shift)) {
                    ui.invoke_scroll_options(by);
                }
                return true;
            }
        }
        if plain && self.aim_key(text, shift) {
            ui.invoke_fold_options();
            return true;
        }
        let Some(p) = press else { return false };
        let act = match keys::act(self.desk(), p) {
            keys::Said::Does(a) => Some(a),
            keys::Said::Gone => None,
            keys::Said::Usual => input::key(self.desk(), false, &p.text(), p.ctrl, p.alt, p.shift),
        };
        match act {
            Some(Act::Settings) => self.close_options(),
            Some(Act::Back) if self.options.inside.is_some() => self.back_options(),
            Some(Act::Find) => ui.invoke_search_options(),
            Some(a @ (Act::OpenDialog | Act::Mute)) => self.act(a),
            Some(a @ Act::PlayPause) if desk::moves(self.desk()) => self.act(a),
            // 表格和空窗口里没有 Ctrl+F，这里也要能找。
            _ if p.to_string() == "Ctrl+F" => ui.invoke_search_options(),
            _ => return false,
        }
        true
    }

    /// 拉开着单子，选定指着的那一个。
    fn choose_listed(&mut self) -> bool {
        let p = self.ui().invoke_choose_option();
        if p.id.is_empty() {
            return false;
        }
        self.set_option(&p.id, p.at);
        true
    }

    // --- 摆出来 ---

    /// 照现在的设置重新摆；只动变了的几行。
    pub(super) fn show_options(&mut self) {
        if !self.options.open {
            return;
        }
        let ui = self.ui();
        let page = ui.global::<Page>();
        let query = page.get_query().trim().to_lowercase();
        let mut s = Settings::clone(&settings::now());
        let mut want: Vec<(String, Vec<Opt>)> = Vec::new();
        match self.options.inside {
            Some(Inside::Formats(g)) => want = self.formats(g, &s),
            Some(Inside::Editors) => want = self.editors_page(&s),
            None => {}
        }
        let outside = want.is_empty();
        for (i, t) in TABS.iter().enumerate().filter(|_| outside) {
            if query.is_empty() && i != self.options.tab {
                continue;
            }
            let says = |parts: &[&str]| {
                query.is_empty() || parts.iter().any(|p| p.to_lowercase().contains(&query))
            };
            let title = |g: Key| match query.is_empty() {
                true => g.text().to_owned(),
                false => ariadne_lang::row(&[t.name.text(), g.text()], " · "),
            };
            for g in t.groups {
                let all = says(&[t.name.text(), g.name.text()]);
                let mut rows = Vec::new();
                for r in g.rows {
                    let names = match &r.kind {
                        Kind::Pick(n, _) => {
                            let n: Vec<&str> = n.iter().map(|k| k.text()).collect();
                            n.join(" ")
                        }
                        // 搜一种格式，就找到它在哪一类。
                        Kind::Enter => opens::find(r.id)
                            .map(|g| g.all().collect::<Vec<_>>().join(" "))
                            .unwrap_or_default(),
                        _ => String::new(),
                    };
                    let found = all || says(&[r.name.text(), r.note.text(), &names]);
                    // 预览只在自己那一页里；画面的预览要有画面。
                    let fits = !matches!(r.kind, Kind::Sample)
                        || query.is_empty() && (r.id == "sub_sample" || self.films());
                    let fits = fits && (cfg!(windows) || !r.id.starts_with("opens"));
                    if found && fits {
                        rows.push(self.option(r, &mut s));
                    }
                }
                want.push((title(g.name), rows));
            }
            if i == settings::KEYS {
                for (g, commands) in keys::GROUPS {
                    let all = says(&[t.name.text(), g.text()]);
                    let list = commands.iter().filter(|c| {
                        all || says(&[c.name.text()]) || c.shown().iter().any(|k| says(&[k]))
                    });
                    let rows = list.map(|c| self.key_option(c)).collect();
                    want.push((title(*g), rows));
                }
            }
        }
        want.retain(|(_, r)| !r.is_empty());
        let same = want.len() == self.options.shown.len()
            && want
                .iter()
                .zip(&self.options.shown)
                .all(|((_, a), (_, b))| {
                    a.len() == b.row_count() && a.iter().zip(b.iter()).all(|(a, b)| a.id == b.id)
                });
        // 换了语言，名字全变了，行还是那些行：原地改，正收起来的单子和它的按钮才接得上。
        if same {
            let groups = page.get_groups();
            let all = want.into_iter().zip(&mut self.options.shown).enumerate();
            for (at, ((name, new), (was, old))) in all {
                if *was != name {
                    let rows = ModelRc::from(Rc::clone(old));
                    groups.set_row_data(
                        at,
                        OptGroup {
                            name: (&name).into(),
                            rows,
                        },
                    );
                    *was = name;
                }
                for (i, o) in new.into_iter().enumerate() {
                    if old.row_data(i).as_ref() != Some(&o) {
                        old.set_row_data(i, o);
                    }
                }
            }
        } else {
            self.options.shown = want
                .into_iter()
                .map(|(n, r)| (n, Rc::new(VecModel::from(r))))
                .collect();
            let groups = self.options.shown.iter().map(|(n, r)| OptGroup {
                name: n.into(),
                rows: ModelRc::from(Rc::clone(r)),
            });
            page.set_groups(ModelRc::new(VecModel::from_iter(groups)));
        }
        let waiting = self.options.waiting.as_deref().unwrap_or_default();
        page.set_waiting(waiting.into());
        page.set_sample(ModelRc::new(VecModel::from(vec![subs::sample(
            self.memory.subtitle_size(),
        )])));
        self.show_bands(&page, &s);
        self.show_aim();
    }

    fn show_bands(&self, page: &Page, s: &Settings) {
        let band = |(name, db): (&str, f32)| Band {
            name: name.into(),
            at: db / eq::MAX_DB,
            text: match (db * 10.0).round() / 10.0 {
                0.0 => "0".into(),
                v if v > 0.0 => format!("+{v}").into(),
                v => format!("−{}", -v).into(),
            },
        };
        let new = BANDS.into_iter().zip(s.bands).map(band);
        let old = page.get_bands();
        if old.row_count() != BANDS.len() {
            return page.set_bands(ModelRc::new(VecModel::from_iter(new)));
        }
        for (i, b) in new.enumerate() {
            if old.row_data(i).as_ref() != Some(&b) {
                old.set_row_data(i, b);
            }
        }
    }

    /// 正看着视频，有画面可以当预览。
    fn films(&self) -> bool {
        self.desk() == Desk::Video && self.ui().get_has_picture()
    }

    fn key_option(&mut self, c: &'static keys::Command) -> Opt {
        Opt {
            id: c.id.into(),
            name: c.name.text().into(),
            kind: OptKind::Key,
            can: true,
            moved: c.moved(),
            names: self.options.list(c.id, c.shown()),
            ..Opt::default()
        }
    }

    /// 点进一类以后：全开、全关还是自己选，下面一片片列着每种格式。
    fn formats(&mut self, g: &'static opens::Group, s: &Settings) -> Vec<(String, Vec<Opt>)> {
        let (on, all) = g.count(s);
        let how = Opt {
            id: g.id.into(),
            name: t!("关联的格式").into(),
            note: if self.options.known.is_some() {
                tf!("已启用 {on} 种，共 {all} 种", on, all)
            } else {
                tf!(
                    "已启用 {on} 种，共 {all} 种。启用“注册文件关联”后生效",
                    on,
                    all
                )
            }
            .into(),
            kind: OptKind::Pick,
            can: true,
            at: g.how(s).into(),
            names: self.options.list(
                "opens_how",
                [t!("全部启用"), t!("全部停用"), t!("自定义")]
                    .map(String::from)
                    .into(),
            ),
            ..Opt::default()
        };
        let mut want = vec![(String::new(), vec![how])];
        for (i, p) in g.parts().enumerate() {
            let id = format!("{}#{i}", g.id);
            let names: Vec<String> = p.list.split_whitespace().map(String::from).collect();
            let ons: Vec<bool> = names.iter().map(|e| g.on(s, e)).collect();
            let chips = Opt {
                kind: OptKind::Chips,
                can: true,
                on: ons.iter().all(|v| *v),
                names: self.options.list(&id, names),
                ons: self.options.flags(&id, ons),
                id: id.into(),
                ..Opt::default()
            };
            want.push((p.name.text().to_owned(), vec![chips]));
        }
        want
    }

    // --- 编辑软件 ---

    /// 每一类用什么软件编辑。
    fn editors_page(&mut self, s: &Settings) -> Vec<(String, Vec<Opt>)> {
        let mut want: Vec<(String, Vec<Opt>)> = Vec::new();
        for (i, t) in SORTS.iter().enumerate() {
            let found = |e| self.editing.found.get(e);
            let best = t.exts().next().and_then(found).and_then(|f| f.best());
            let auto = match best {
                Some(p) => tf!("自动选择（{name}）", name = p.name),
                None => t!("编辑时询问").to_owned(),
            };
            // 能编辑的都在前，别的在后。
            let all = || t.asks().filter_map(found);
            let sure = all().flat_map(|f| &f.all[..f.sure]);
            let mut list: Vec<Program> = Vec::new();
            for p in sure.chain(all().flat_map(|f| &f.all[f.sure..])) {
                if !list.iter().any(|o| editors::same(o, p)) {
                    list.push(p.clone());
                }
            }
            let now = t.now(s);
            let at = match now {
                Set::Auto => Some(0),
                Set::Mixed => None,
                Set::One(p) => Some(
                    1 + list
                        .iter()
                        .position(|o| editors::same(o, p))
                        .unwrap_or_else(|| {
                            list.push(p.clone());
                            list.len() - 1
                        }),
                ),
            };
            let mut names = vec![auto];
            names.extend(list.iter().map(|p| p.name.clone()));
            names.push(OTHER.text().to_owned());
            let id = format!("edit:{i}");
            let some: Vec<&str> = t.exts().take(6).collect();
            let mut some = ariadne_lang::list(&some);
            if t.exts().nth(6).is_some() {
                some = tf!("{list} 等", list = some);
            }
            let row = Opt {
                name: t.name.text().into(),
                note: some.into(),
                kind: OptKind::List,
                can: true,
                at: at.map_or(-1, |i| i as i32),
                text: at.map_or(t!("按格式分别指定"), |i| &names[i]).into(),
                names: self.options.list(&id, names),
                id: id.into(),
                ..Opt::default()
            };
            self.options.programs.insert(i, list);
            match want.last_mut() {
                Some((g, rows)) if g == t.group.text() => rows.push(row),
                _ => want.push((t.group.text().to_owned(), vec![row])),
            }
        }
        want
    }

    /// 那一页要列的程序，在后台一行一行地问，问到一行就摆一行。
    fn ask_programs(&self) {
        let known = |e: &&str| self.editing.found.contains_key(*e);
        let want: Vec<Vec<&str>> = SORTS
            .iter()
            .map(|t| t.asks().filter(|e| !known(e)).collect())
            .filter(|v: &Vec<_>| !v.is_empty())
            .collect();
        let (tx, wake) = (self.tx.clone(), self.waker());
        specular_thread::spawn("ariadne-editors", move || {
            for row in want {
                let v = row.into_iter().map(|e| (e.to_owned(), editors::find(e)));
                if tx.send(Reply::Editors(v.collect())).is_err() {
                    return;
                }
                wake();
            }
        });
    }

    /// 给第 `i` 行挑了单子里的第 `n` 个。
    fn pick_program(&mut self, i: usize, n: usize) {
        let list = self.options.programs.get(&i);
        let p = match n.checked_sub(1) {
            None => None,
            Some(n) => match list.and_then(|l| l.get(n)) {
                Some(p) => Some(p.clone()),
                None => return self.ask_program(move |a, p| a.assign(i, Some(&p))),
            },
        };
        self.assign(i, p.as_ref());
    }

    fn assign(&mut self, i: usize, p: Option<&Program>) {
        if let Some(t) = SORTS.get(i) {
            settings::change(|s| t.set(s, p));
        }
        self.show_editor();
        self.options_changed();
    }

    /// 点了哪一片里的第几种；`None` 是整片一起开、一起关。
    fn flip_format(&mut self, id: &str, i: Option<usize>) -> bool {
        let Some((g, n)) = id.split_once('#') else {
            return false;
        };
        let part = n.parse().ok().and_then(|n| opens::find(g)?.parts().nth(n));
        let (Some(g), Some(part)) = (opens::find(g), part) else {
            return false;
        };
        let s = settings::now();
        let all: Vec<&str> = part.list.split_whitespace().collect();
        let some = match i {
            Some(i) => all.get(i..=i).unwrap_or_default(),
            None => &all,
        };
        let on = !some.iter().all(|e| g.on(&s, e));
        settings::change(|s| g.set(s, some, on));
        self.chosen_formats();
        true
    }

    /// 挑的格式变了：停手以后一起登记，不用点一下写一遍。
    fn chosen_formats(&mut self) {
        self.options_changed();
        self.follow_soon();
    }

    /// 停手一会儿，登记的跟着改。
    fn follow_soon(&mut self) {
        self.after(&self.enrol_timer, Duration::from_millis(700), |a| {
            a.work("ariadne-opens", || {
                Some(Reply::Enrolled(
                    opens::follow().err().map(|e| e.to_string()),
                ))
            });
        });
    }

    pub(super) fn enrolled(&mut self, bad: Option<String>) {
        self.options.known = opens::known();
        if let Some(e) = bad {
            self.toast(&tf!("无法更新文件关联：{why}", why = e));
        }
        self.show_options();
    }

    fn option(&mut self, r: &'static Row, s: &mut Settings) -> Opt {
        let mut o = Opt {
            id: r.id.into(),
            name: r.name.text().into(),
            note: self.note(r).into(),
            can: usable(r.id, s)
                && match r.id {
                    "opens_pick" => self.options.known.is_some(),
                    "update" => self.upkeep != Asked::Asking,
                    "crashes" => crash::count() > 0,
                    _ => true,
                },
            ..Opt::default()
        };
        let own = |a: &App| a.app_value(r.id);
        match &r.kind {
            Kind::Switch(at) => {
                o.kind = OptKind::Toggle;
                o.on = match at {
                    At::Own(f) => *f(s),
                    At::App => own(self) != 0,
                };
            }
            Kind::Pick(names, at) => {
                let names: Vec<String> = names.iter().map(|n| n.text().to_owned()).collect();
                let i = match at {
                    At::Own(f) => i32::from(*f(s)),
                    At::App => own(self),
                };
                o.kind = if side_by_side(&names) {
                    OptKind::Pick
                } else {
                    OptKind::List
                };
                o.at = i;
                o.text = names.get(i as usize).map(Into::into).unwrap_or_default();
                o.names = self.options.list(r.id, names);
            }
            Kind::Step(span, at) => {
                o.kind = OptKind::Step;
                o.at = match at {
                    At::Own(f) => *f(s),
                    At::App => own(self),
                };
                o.text = (span.say)(o.at).into();
            }
            Kind::Ink(list, at) => {
                o.kind = OptKind::Ink;
                o.at = match at {
                    At::Own(f) => i32::from(*f(s)),
                    At::App => own(self),
                };
                o.inks = inks(list);
            }
            Kind::List => {
                let (names, at) = match r.id {
                    "device" => self.options.devices(s),
                    "lang" => Options::languages(s),
                    "voice" => Options::voices(s),
                    "sub_lang" => Options::subtitles(s),
                    "preset" => {
                        let mut names: Vec<String> = eq::PRESETS
                            .iter()
                            .map(|(id, _)| preset_name(id).to_owned())
                            .collect();
                        names.push(t!("自定义").into());
                        (names, s.preset())
                    }
                    "sub_font" => self.options.fonts(t!("默认字体"), &s.sub_font),
                    _ => self.options.fonts(t!("书中指定的字体"), &s.book_font),
                };
                o.kind = OptKind::List;
                o.at = at as i32;
                o.text = names[at].as_str().into();
                o.names = self.options.list(r.id, names);
            }
            Kind::File => {
                o.kind = OptKind::File;
                o.moved = !s.soundfont.is_empty();
                o.text = if o.moved {
                    file_name(&s.soundfont).into()
                } else {
                    t!("选择文件…").into()
                };
            }
            Kind::Bands => o.kind = OptKind::Bands,
            Kind::Sample => {
                o.kind = OptKind::Sample;
                o.on = r.id == "sub_sample";
            }
            Kind::Button(text) => {
                o.kind = OptKind::Button;
                let sure = match self.options.sure {
                    Some(Sure::Forget) => r.id == "forget",
                    Some(Sure::Reset) => r.id == "reset",
                    None => false,
                };
                let newer = || matches!(self.update_state(), Asked::Newer(_));
                o.text = if sure {
                    t!("再次单击以清除")
                } else if r.id == "update" && newer() {
                    t!("查看")
                } else {
                    text.text()
                }
                .into();
                if sure && r.id == "reset" {
                    o.text = t!("再次单击以恢复").into();
                }
                o.can &= r.id != "forget" || self.memory.count() > 0;
            }
            Kind::Enter => {
                o.kind = OptKind::Enter;
                if r.id == "editors" {
                    o.text = match s.editors.len() {
                        0 => t!("自动选择").into(),
                        n => tf!("已指定 {n} 种格式", n).into(),
                    };
                } else if let Some(g) = opens::find(r.id) {
                    o.text = match g.count(s) {
                        (0, _) => t!("未启用").into(),
                        (on, all) if on == all => tf!("全部 {n} 种", n = all).into(),
                        (on, all) => tf!("{on} / {all} 种", on, all).into(),
                    };
                }
            }
            Kind::Said => {
                o.kind = OptKind::Said;
                o.text = update::named().into();
            }
        }
        o
    }

    fn note(&self, r: &Row) -> String {
        match r.id {
            "forget" => match self.memory.count() {
                0 => t!("暂无记录").into(),
                n => tf!("已保存 {n} 个文件的记录", n),
            },
            "update" => match self.update_state() {
                Asked::Not => String::new(),
                Asked::Asking => t!("正在检查…").into(),
                Asked::Newest => t!("已是最新版本").into(),
                Asked::Newer(v) => tf!("发现新版本 {version}", version = v),
                Asked::Failed => t!("无法检查更新，请检查网络连接").into(),
            },
            "crashes" => match crash::count() {
                0 => t!("暂无崩溃记录").into(),
                n => tf!("数量：{n}。仅保存在本机，不会自动发送", n),
            },
            "folder" => {
                let at = settings::folder().map(|p| p.display().to_string());
                let more = match self.options.known {
                    Some(_) => t!(
                        "设置和记录保存在此文件夹中，不包含其他数据。文件关联保存在 Windows 注册表中"
                    ),
                    None => r.note.text(),
                };
                format!("{}\n{more}", at.unwrap_or_default())
            }
            "opens" => match &self.options.known {
                Some(k) if k.elsewhere() => tf!(
                    "当前注册的是其他位置的 Ariadne：{exe}。关闭后重新启用，即可改为当前程序",
                    exe = k.exe.display()
                ),
                _ => r.note.text().into(),
            },
            // 自动选的是哪种，为什么。
            "panes" if settings::now().panes == 0 => {
                let name = settings::PANES[crate::glass::style() as usize].text();
                let why = if crate::glass::banned() {
                    tf!("Windows 的透明效果已关闭，当前为“{name}”", name)
                } else {
                    tf!("根据显卡性能自动选择，当前为“{name}”", name)
                };
                format!("{}\n{why}", r.note.text())
            }
            "soundfont"
                if !settings::now().soundfont.is_empty()
                    && !Path::new(&settings::now().soundfont).is_file() =>
            {
                t!("所选文件不存在，已改用自动选择的音色库").into()
            }
            // 界面换成了看不懂的语言，也能找到在哪里改回来。
            "lang" if ariadne_lang::current().tag == "en" => String::new(),
            _ => r.note.text().into(),
        }
    }

    // --- 改 ---

    pub fn set_option(&mut self, id: &str, v: i32) {
        if self.flip_format(id, Some(v.max(0) as usize)) {
            return;
        }
        if let Some(i) = id.strip_prefix("edit:").and_then(|i| i.parse().ok()) {
            return self.pick_program(i, v.max(0) as usize);
        }
        if let Some(g) = opens::find(id) {
            let how = u8::try_from(v).map_or(opens::ALL, |v| v.min(opens::SOME));
            settings::change(|s| g.set_how(s, how));
            return self.chosen_formats();
        }
        let Some(r) = settings::find(id) else { return };
        let small = u8::try_from(v.clamp(0, 255)).unwrap_or(0);
        match &r.kind {
            Kind::Switch(At::Own(f)) => settings::change(|s| *f(s) = v != 0),
            Kind::Pick(_, At::Own(f)) | Kind::Ink(_, At::Own(f)) => {
                settings::change(|s| *f(s) = small);
            }
            Kind::Step(_, At::Own(f)) => settings::change(|s| *f(s) = v),
            Kind::List => self.pick_listed(id, v.max(0) as usize),
            _ => return self.set_app_value(id, v),
        }
        self.apply_option(id);
        self.options_changed();
    }

    /// 往哪边走一步；0 是还原。
    pub fn step_option(&mut self, id: &str, by: i32) {
        let Some(Row {
            kind: Kind::Step(span, at),
            ..
        }) = settings::find(id)
        else {
            return;
        };
        let now = match at {
            At::Own(f) => *f(&mut Settings::clone(&settings::now())),
            At::App => self.app_value(id),
        };
        let to = match by.signum() {
            0 => span.usual,
            s => (now + s * span.by).clamp(span.from, span.to),
        };
        self.set_option(id, to);
    }

    fn pick_listed(&mut self, id: &str, i: usize) {
        match id {
            "device" => {
                let all = self.options.cards();
                let chosen = i.checked_sub(1).map(|i| all.get(i).cloned());
                // 单子最后那个“没有连接”的就是现在这个，不用动。
                let to = match chosen {
                    None => Default::default(),
                    Some(Some(d)) => d,
                    Some(None) => return,
                };
                settings::change(|s| (s.device, s.device_name) = to);
            }
            "lang" => {
                let lang = i.checked_sub(1).and_then(|i| ariadne_lang::ALL.get(i));
                settings::change(|s| s.lang = lang.map_or("", |l| l.tag).to_owned());
            }
            "voice" => settings::change(|s| s.voice = i.min(settings::VOICES.len() - 1) as u8),
            "sub_lang" => {
                if let Some(v) = settings::SUBTITLES_SHOWN.get(i) {
                    settings::change(|s| s.sub_lang = *v);
                }
            }
            "preset" => {
                if let Some((_, b)) = eq::PRESETS.get(i) {
                    settings::change(|s| s.bands = *b);
                }
            }
            _ => {
                let fonts = self.options.fonts.as_deref().unwrap_or_default();
                let name = match i.checked_sub(1).map(|i| fonts.get(i)) {
                    None => String::new(),
                    Some(Some(n)) => n.clone(),
                    Some(None) => return,
                };
                settings::change(|s| {
                    if id == "sub_font" {
                        s.sub_font = name;
                    } else {
                        s.book_font = name;
                    }
                });
            }
        }
    }

    pub fn tune_band(&mut self, i: i32, at: f32) {
        // 半分贝一格，零附近吸住。
        let db = (at.clamp(-1.0, 1.0) * eq::MAX_DB * 2.0).round() / 2.0;
        let i = usize::try_from(i).unwrap_or(usize::MAX);
        settings::change(|s| {
            if let Some(b) = s.bands.get_mut(i) {
                *b = db;
            }
        });
        self.apply_option("bands");
        self.options_changed();
    }

    pub fn press_option(&mut self, id: &str) {
        if self.flip_format(id, None) {
            return;
        }
        let was = self.options.sure.take();
        match id {
            "forget" if was == Some(Sure::Forget) => {
                self.memory.forget();
                self.mark = None;
                self.toast(t!("已清除记录"));
            }
            "forget" => self.options.sure = Some(Sure::Forget),
            "reset" if was == Some(Sure::Reset) => self.reset_options(),
            "reset" => self.options.sure = Some(Sure::Reset),
            "home" => self.to_web(HOME),
            "update" => match self.update_state() {
                Asked::Newer(_) => self.see_update(),
                _ => self.ask_update(true),
            },
            "report" => self.to_web(&update::report()),
            "crashes" => self.see_crashes(),
            // 许可证要跟着程序走，不联网也看得到：放进自己的数据文件夹，用自己打开。
            "sounds" => {
                let text = include_bytes!("../../sounds/MuseScore_General_License.md");
                let to = settings::folder().map(|d| d.join("MuseScore_General_License.md"));
                match to.filter(|p| std::fs::write(p, text).is_ok()) {
                    Some(p) => return self.open(&p),
                    None => self.toast(t!("无法写入数据文件夹")),
                }
            }
            "opens_pick" => {
                if self.options.known.is_none() {
                    self.toast(t!("请先启用“注册文件关联”"));
                } else if !opens::choose() {
                    self.toast(t!("无法打开 Windows 设置，请在“默认应用”中查找 Ariadne"));
                }
            }
            "folder" => {
                settings::save();
                if !settings::folder().is_some_and(|p| frame::browse(&p.to_string_lossy())) {
                    self.toast(t!("无法打开此文件夹"));
                }
            }
            "soundfont" => {
                let d = rfd::AsyncFileDialog::new()
                    .set_title(t!("选择音色库"))
                    .add_filter(t!("音色库"), &["sf2", "sf3"]);
                self.ask(d, |a, p| {
                    if !specular_video::synth_sound::is_soundfont(p) {
                        return a.toast(t!("无法读取此音色库，将继续使用原有音色库"));
                    }
                    settings::change(|s| s.soundfont = p.to_string_lossy().into_owned());
                    a.apply_option("soundfont");
                    a.options_changed();
                });
            }
            _ if inside(id).is_some() => {
                self.options.inside = inside(id);
                if id == "editors" {
                    self.ask_programs();
                }
                let name = settings::find(id).map_or("", |r| r.name.text());
                let ui = self.ui();
                let page = ui.global::<Page>();
                // 从搜到的里面点进去的，出来就回到那一类设置。
                if !page.get_query().is_empty() {
                    page.set_query(Default::default());
                    self.options.tab = 0;
                    page.set_tab(0);
                }
                page.set_inside(name.into());
                page.set_inside_of(
                    if id == "editors" {
                        t!("设置", "编辑")
                    } else {
                        t!("文件关联")
                    }
                    .into(),
                );
                ui.invoke_enter_options(true);
            }
            _ if keys::find(id).is_some() => {
                let again = self.options.waiting.as_deref() == Some(id);
                self.options.waiting = (!again).then(|| id.to_owned());
                self.ui().invoke_back_to_keys();
            }
            _ => {}
        }
        self.show_options();
    }

    /// 用回原来的：一个键、自己选的音色库。
    pub fn restore_option(&mut self, id: &str) {
        if id == "soundfont" {
            settings::change(|s| s.soundfont.clear());
            self.apply_option(id);
        } else if let Err(who) = keys::restore(id) {
            self.toast(&tf!(
                "默认快捷键已分配给“{action}”，请先更改该项",
                action = who
            ));
        }
        self.rekey();
        self.options_changed();
    }

    fn reset_options(&mut self) {
        // 没能清掉就留在那儿，开关还是开着的，说一声。
        let clean = self.options.known.is_none() || self.enrol(false);
        settings::change(|s| *s = Settings::default());
        for (id, v) in [("order", 0), ("subs", 1), ("sub_size", 100), ("strip", 1)] {
            self.set_app_value(id, v);
        }
        for d in [Desk::Paper, Desk::Book, Desk::Text] {
            self.memory.forget_style(desk::name(d));
        }
        for t in [
            "lang",
            "theme",
            "sort",
            "device",
            "sub_lang",
            "sub_ass",
            "volume_most",
            "changes",
            "caret",
            "hdr",
            "gpu",
            "vsr",
            "soundfont",
            // 书和代码的排版，几项一起换上。
            "book_font",
        ] {
            self.apply_option(t);
        }
        self.restyle_all();
        self.show_editor();
        self.rekey();
        self.dress();
        self.layout();
        if clean {
            self.toast(t!("已恢复默认设置"));
        }
        self.options_changed();
    }

    /// 改过以后：界面跟上，停手一会儿写到硬盘。
    pub(super) fn options_changed(&mut self) {
        self.show_options();
        self.after(&self.keep_timer, Duration::from_millis(600), |a| {
            a.save_options();
        });
    }

    pub(super) fn save_options(&mut self) {
        self.keep_timer.stop();
        settings::save();
    }

    /// 要退出了：还没存的、还没登记的，现在做完。
    pub(super) fn settle_options(&mut self) {
        self.save_options();
        if self.enrol_timer.running() {
            self.enrol_timer.stop();
            // 没做成也没有地方说了；下次启动还会核对一次。
            let _ = opens::follow();
        }
    }

    /// 界面里写着的按键跟着换。
    pub(super) fn rekey(&self) {
        let ui = self.ui();
        let k = ui.global::<Keys>();
        k.set_turn(k.get_turn() + 1);
    }

    // --- 存在 `memory.rs` 里的那几项 ---

    fn app_value(&self, id: &str) -> i32 {
        let style = |d: Desk| self.style_of(d);
        // 没亲自选过纸色的是“跟着界面”。
        let tone = |d: Desk| {
            let own = self.memory.style(desk::name(d)).and_then(|s| s.tone);
            own.map_or(0, |t| i32::from(t) + 1)
        };
        match id {
            "opens" => self.options.known.is_some().into(),
            "order" => self.memory.order().into(),
            "subs" => self.memory.subtitles().into(),
            "sub_size" => (self.memory.subtitle_size() * 100.0).round() as i32,
            "strip" => self.memory.rail("picture").unwrap_or(true).into(),
            "paper_flow" => style(Desk::Paper).flow.into(),
            "paper_fit" => style(Desk::Paper).fit.into(),
            "paper_tone" => style(Desk::Paper).tone.unwrap_or(0).into(),
            "book_flow" => style(Desk::Book).flow.into(),
            "book_letters" => (style(Desk::Book).letters * 100.0).round() as i32,
            "book_tone" => tone(Desk::Book),
            "text_tone" => tone(Desk::Text),
            _ => 0,
        }
    }

    fn set_app_value(&mut self, id: &str, v: i32) {
        let small = v.clamp(0, 255) as u8;
        match id {
            "opens" => {
                if self.enrol(v != 0) {
                    self.toast(if v != 0 {
                        t!("已注册。请在 Windows 设置中将 Ariadne 设为默认应用")
                    } else {
                        t!("已移除文件关联")
                    });
                }
            }
            "order" => self.set_order(small),
            "subs" => {
                self.memory.set_subtitles(v != 0);
                if v != 0 && self.subs.as_ref().is_some_and(|s| s.current().is_none()) {
                    self.toggle_subs();
                }
                self.read_sub();
                self.tick();
            }
            "sub_size" => self.subs_to(v),
            "strip" => {
                self.memory.set_rail("picture", v != 0);
                self.ui().global::<Side>().set_strip(v != 0);
                self.layout();
            }
            "paper_flow" => self.restyle(Desk::Paper, |s| {
                (s.flow, s.fit) = (small, u8::from(small != 0));
            }),
            "paper_fit" => self.restyle(Desk::Paper, |s| s.fit = small),
            "paper_tone" => self.restyle(Desk::Paper, |s| s.tone = Some(small)),
            "book_flow" => self.restyle(Desk::Book, |s| {
                (s.flow, s.fit) = (small, u8::from(small != 0));
            }),
            "book_letters" => self.restyle(Desk::Book, |s| s.letters = v as f32 / 100.0),
            "book_tone" => self.restyle(Desk::Book, |s| s.tone = small.checked_sub(1)),
            "text_tone" => self.restyle(Desk::Text, |s| s.tone = small.checked_sub(1)),
            _ => {}
        }
        self.save_later();
        self.options_changed();
    }

    /// 在 Windows 里登记，或者清掉。没做成就说为什么。
    fn enrol(&mut self, on: bool) -> bool {
        self.enrol_timer.stop();
        let done = if on {
            opens::register(&settings::now())
        } else {
            opens::forget()
        };
        self.options.known = opens::known();
        if let Err(e) = &done {
            let what = if on {
                t!("无法注册文件关联")
            } else {
                t!("未能完全移除文件关联")
            };
            self.toast(&ariadne_lang::pair(what, e));
        }
        done.is_ok()
    }

    /// 改一类文档的摆法；正开着这一类就马上照新的摆。
    fn restyle(&mut self, d: Desk, f: impl FnOnce(&mut memory::Style)) {
        let name = desk::name(d);
        let mut s = self.style_of(d);
        s.tone = self.memory.style(name).and_then(|o| o.tone);
        f(&mut s);
        self.memory.set_style(name, s);
        self.wear_style(d);
    }

    fn restyle_all(&mut self) {
        for d in [Desk::Paper, Desk::Book, Desk::Text] {
            self.wear_style(d);
        }
    }

    // --- 用起来 ---

    fn apply_option(&mut self, id: &str) {
        let set = settings::now();
        match id {
            "lang" => self.speak(),
            "theme" => self.wear_theme(),
            "sort" | "around" => self.relist(listing::WAIT),
            "remember" if !set.remember => self.mark = None,
            "keep_speed" => settings::change(|s| s.speed = self.speed),
            "hide" => self.stirred(),
            "panel" => self.tell_controls(),
            "fill" | "photo_grow" | "photo_fit" => self.layout(),
            "bright" | "contrast" | "vivid" | "vsr" => self.relight(),
            "hdr" => {
                crate::shine::again();
                self.ui().window().request_redraw();
            }
            "gpu" => specular_hwdec::set_enabled(crate::hardware()),
            "device" => self.reopen_sound(),
            "volume_most" => {
                self.volume = self.volume.min(set.volume_most());
                self.memory.set_volume(self.volume);
                if let Some(p) = &self.playing {
                    p.set_volume(self.volume, self.muted || self.silent);
                }
                self.loud_flash();
                self.show_volume();
            }
            "balance" | "mono" | "level" | "measure" | "speech" | "eq" | "preset" | "bands" => {
                if let Some(p) = &self.playing {
                    p.set_sound();
                }
            }
            "soundfont" => crate::use_soundfont(),
            "sub_lang" => {
                if let Some(s) = &mut self.subs {
                    s.repick();
                }
                self.read_sub();
                self.tick();
            }
            "sub_ass" => {
                if let Some(s) = &mut self.subs {
                    s.again();
                }
                self.read_sub();
                self.tick();
            }
            "sub_color" | "sub_margin" => {
                if let Some(s) = &mut self.subs {
                    s.refresh();
                }
                self.tick();
            }
            "changes" => {
                review::set_markup(set.changes == 1);
                if self.desk() == Desk::Paper && self.notes.is_some() {
                    self.show_changes(set.changes == 1);
                }
            }
            "caret" => self.follow_caret(),
            "book_font" | "book_line" | "book_margin" | "code_color" | "code_numbers"
            | "code_wrap" | "code_tab" => {
                ariadne_read::set_taste(set.setting());
                if matches!(self.desk(), Desk::Book | Desk::Text) {
                    self.retaste = true;
                    let wait = Duration::from_millis(150);
                    self.after(&self.reflow_timer, wait, App::reflow);
                }
            }
            _ => {}
        }
        self.dress();
        self.watch();
    }

    /// 换了语言：界面里写着的、已经生成好的，都换过来。
    fn speak(&mut self) {
        if !ariadne_lang::set(settings::now().language()) {
            return;
        }
        let ui = self.ui();
        crate::wear_words(&ui);
        ariadne_read::dress();
        self.rekey();
        self.show_tabs();
        self.show_speed();
        self.show_editor();
        // 文件信息、批注、字幕和音轨的名字是打开时生成的。
        self.reload(false);
        if self.options.known.is_some() {
            self.follow_soon();
        }
    }

    /// 量一量这块显卡用得起哪种玻璃。
    pub fn weigh_glass(&self) {
        use slint::winit_030::WinitWindowAccessor;

        let ui = self.ui();
        let window = ui.window();
        let screen = window.with_winit_window(|w| w.current_monitor().map(|m| m.size()));
        if let Some(s) = screen.flatten() {
            let wake = self.waker();
            let size = (s.width, s.height);
            crate::glass::weigh(
                self.memory.glass(),
                size,
                window.scale_factor(),
                move || wake(),
            );
        }
    }

    /// 量出来了就换上，记住下次一打开就用。
    pub(super) fn take_glass(&mut self) {
        let Some((key, style)) = crate::glass::found() else {
            return;
        };
        self.memory.set_glass((key, style as u8));
        self.dress();
        if self.ui().global::<crate::Options>().get_open() {
            self.show_options();
        }
    }

    /// 界面照设置打扮：提示、字幕和歌词的样子、图片底下垫的。
    pub(super) fn dress(&self) {
        let set = settings::now();
        let ui = self.ui();
        ui.global::<P>().set_hints(set.hints);
        ui.global::<P>().set_still(crate::calm::still());
        crate::glass::dress(&ui.global::<P>());
        let look = ui.global::<Look>();
        look.set_sub_font(set.sub_font.as_str().into());
        look.set_sub_weight(set.sub_weight());
        look.set_sub_edge(set.sub_edge());
        look.set_sub_back(slint::Color::from_argb_u8(
            [0, 140, 255][usize::from(set.sub_back.min(2))],
            0,
            0,
            0,
        ));
        look.set_sub_below(set.sub_place == 1);
        look.set_lyrics(set.lyric_scale());
        look.set_translate(set.lyric_more);
        look.set_pixels(set.pixels);
        look.set_checker(set.backdrop == settings::CHECKER);
        if look.get_checks().size().width == 0 {
            look.set_checks(checks());
        }
        self.lay_under(self.item.as_ref().and_then(|l| l.light));
    }

    /// 透明的地方垫的颜色，也看内容是深是浅。
    pub(super) fn lay_under(&self, light: Option<bool>) {
        let color = settings::under(settings::now().backdrop, light)
            .map(|c| slint::Color::from_argb_encoded(0xff00_0000 | c));
        let ui = self.ui();
        ui.global::<Look>().set_backdrop(color.unwrap_or_default());
    }

    /// 深浅色：跟着系统，或者固定一种。
    pub fn wear_theme(&mut self) {
        let light = settings::now().light();
        let ui = self.ui();
        let light = frame::wear(ui.window(), light);
        ui.invoke_use_light(light);
    }

    // --- 窗口和系统 ---

    /// 窗口变了大小。
    pub fn window_sized(&mut self, w: f32, h: f32, maximized: bool, minimized: bool) {
        if minimized != self.minimized {
            self.minimized = minimized;
            self.hidden(minimized);
        }
        if minimized || self.full || self.show.is_some() {
            return;
        }
        let old = self.sized.map(|(w, h, _)| (w, h));
        // 铺满屏幕时记的还是平时的大小。
        let (w, h) = if maximized {
            old.unwrap_or(crate::USUAL)
        } else {
            (w, h)
        };
        self.sized = Some((w, h, maximized));
    }

    /// 窗口挪了地方。全屏、放映时占着整块屏幕，不算。
    pub fn window_moved(&mut self, at: Option<[i32; 4]>) {
        if !self.minimized && !self.full && self.show.is_none() {
            self.spot = at.or(self.spot);
        }
    }

    /// 最小化时停住视频，回来接着放。
    fn hidden(&mut self, away: bool) {
        if settings::now().pause_hidden
            && let Some(f) = &self.flash
        {
            if away && f.playing() {
                self.play_flash(false);
                self.flash.iter_mut().for_each(|f| f.away = true);
            } else if !away && f.away {
                self.play_flash(true);
            }
        }
        let on = settings::now().pause_hidden && self.desk() == Desk::Video;
        let Some(p) = &mut self.playing else { return };
        if away && on && p.is_playing() {
            p.toggle(Instant::now());
            self.paused_away = true;
        } else if !away && std::mem::take(&mut self.paused_away) && !p.is_playing() {
            p.toggle(Instant::now());
        } else {
            return;
        }
        self.tick();
    }

    /// 总在最前面、不熄屏：随着是不是在放变。
    pub(super) fn watch(&mut self) {
        let set = settings::now();
        let playing = self.playing.as_ref().is_some_and(Playing::is_playing) || self.flash_plays();
        let film = matches!(self.desk(), Desk::Video | Desk::Flash);
        let top = set.top == 2 || set.top == 1 && film && playing;
        let ui = self.ui();
        if ui.get_top() != top {
            ui.set_top(top);
        }
        let showing = self.show.as_ref().is_some_and(|s| s.run && !s.over);
        let need = match () {
            () if !set.awake => frame::Need::Nothing,
            () if film && playing || showing => frame::Need::Screen,
            () if playing && desk::plays(self.desk()) => frame::Need::Running,
            () => frame::Need::Nothing,
        };
        frame::keep_awake(need);
    }
}

fn inks(list: &'static [u32]) -> ModelRc<slint::Color> {
    thread_local! {
        static MADE: std::cell::OnceCell<ModelRc<slint::Color>> = const { std::cell::OnceCell::new() };
    }
    // 只有字幕颜色这一排，做一次就够。
    MADE.with(|m| {
        m.get_or_init(|| {
            let color = |c: &u32| slint::Color::from_argb_encoded(0xff00_0000 | c);
            ModelRc::new(VecModel::from_iter(list.iter().map(color)))
        })
        .clone()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_and_band_has_a_name() {
        let ids: Vec<&str> = eq::PRESETS.iter().map(|p| p.0).collect();
        assert_eq!(ids, PRESETS.map(|p| p.0));
        assert_eq!(BANDS.len(), eq::BANDS.len());
    }

    #[test]
    fn a_lost_choice_is_still_shown() {
        let mut o = Options {
            fonts: Some(vec!["宋体".into(), "Arial".into()]),
            ..Options::default()
        };
        assert_eq!(o.fonts("平常", "").1, 0);
        assert_eq!(o.fonts("平常", "Arial").1, 2);
        let (names, at) = o.fonts("平常", "楷体");
        assert_eq!(names[at], "楷体（未安装）");
        let s = Settings {
            device: "id".into(),
            device_name: "耳机".into(),
            ..Settings::default()
        };
        // 还没问到有哪些，先不说它不在。
        assert_eq!(o.devices(&s).0, ["跟随系统", "耳机"]);
        o.devices = Some(Devices {
            list: vec![("别的".into(), "音箱".into())],
            usual: None,
        });
        assert_eq!(
            o.devices(&s),
            (
                vec!["跟随系统".into(), "音箱".into(), "耳机（未连接）".into()],
                2
            )
        );
        assert_eq!(o.devices(&Settings::default()).1, 0);
    }
}
