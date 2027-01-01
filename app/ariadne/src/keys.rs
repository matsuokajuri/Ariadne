//! 自己定的快捷键。
//!
//! 平时哪个键做什么全由 `input.rs` 说了算；这里只管“换过的”：换了键的动作，原来的键就不再管用，
//! 让给别的动作去用。换过的键和别的设置存在一起。

use ariadne_lang::Key;
use slint::platform::Key as K;

use crate::Desk;
use crate::desk;
use crate::input::{self, Act};
use crate::settings;

/// 一下按键：哪个键，和一起按着的。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Press {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// 系统给的字；字母一律小写。
    key: char,
}

/// 有名字的键。
const NAMED: [(K, &str); 26] = [
    (K::RightArrow, "→"),
    (K::LeftArrow, "←"),
    (K::UpArrow, "↑"),
    (K::DownArrow, "↓"),
    (K::Space, "空格"),
    (K::PageUp, "PageUp"),
    (K::PageDown, "PageDown"),
    (K::Home, "Home"),
    (K::End, "End"),
    (K::Return, "Enter"),
    (K::Backspace, "Backspace"),
    (K::Delete, "Delete"),
    (K::Insert, "Insert"),
    (K::Tab, "Tab"),
    (K::F1, "F1"),
    (K::F2, "F2"),
    (K::F3, "F3"),
    (K::F4, "F4"),
    (K::F5, "F5"),
    (K::F6, "F6"),
    (K::F7, "F7"),
    (K::F8, "F8"),
    (K::F9, "F9"),
    (K::F10, "F10"),
    (K::F11, "F11"),
    (K::F12, "F12"),
];

impl Press {
    /// 只按着 Ctrl 这些的不算；空格以外看不见的字也不算。
    pub fn new(text: &str, ctrl: bool, alt: bool, shift: bool) -> Option<Press> {
        let mut chars = text.chars();
        let (Some(c), None) = (chars.next(), chars.next()) else {
            return None;
        };
        let named = NAMED.iter().any(|(k, _)| char::from(*k) == c);
        if !named && (c.is_control() || c.is_whitespace() || ('\u{e000}'..='\u{f8ff}').contains(&c))
        {
            return None;
        }
        let key = c.to_lowercase().next().unwrap_or(c);
        Some(Press {
            ctrl,
            alt,
            // “！”已经不是“1”了，不用再说按着 Shift。
            shift: shift && (named || key.is_alphabetic()),
            key,
        })
    }

    /// 写成 `Ctrl+Shift+F` 这样的；界面里用空格隔开的也认。
    pub fn read(mut s: &str) -> Option<Press> {
        let (mut ctrl, mut alt, mut shift) = (false, false, false);
        loop {
            let mut held = |name: &str, on: &mut bool| {
                let rest = s
                    .strip_prefix(name)
                    .and_then(|r| r.strip_prefix(['+', ' ']))
                    .filter(|r| !r.is_empty());
                if let Some(r) = rest {
                    (s, *on) = (r, true);
                }
                rest.is_some()
            };
            if !(held("Ctrl", &mut ctrl) || held("Alt", &mut alt) || held("Shift", &mut shift)) {
                break;
            }
        }
        // 界面里的减号画得长一些。
        let s = if s == "−" { "-" } else { s };
        let text = match NAMED.iter().find(|(_, n)| *n == s) {
            Some((k, _)) => char::from(*k).to_string(),
            None => s.to_owned(),
        };
        Press::new(&text, ctrl, alt, shift)
    }

    /// 交给 `input::key` 的样子。
    pub fn text(&self) -> String {
        self.key.to_string()
    }

    fn does(&self, d: Desk) -> Option<Act> {
        input::key(d, false, &self.text(), self.ctrl, self.alt, self.shift)
    }

    /// 左右 Ctrl 和 Alt 以外，什么都没按着的一个字；这种键在搜索框里要留给打字。
    #[cfg(test)]
    fn plain(&self) -> bool {
        !self.ctrl && !self.alt
    }
}

impl std::fmt::Display for Press {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        for (on, name) in [
            (self.ctrl, "Ctrl+"),
            (self.alt, "Alt+"),
            (self.shift, "Shift+"),
        ] {
            if on {
                f.write_str(name)?;
            }
        }
        match NAMED.iter().find(|(k, _)| char::from(*k) == self.key) {
            Some((_, n)) => f.write_str(n),
            None => write!(f, "{}", self.key.to_uppercase()),
        }
    }
}

/// 一个能换键的动作。
pub struct Command {
    pub id: &'static str,
    pub name: Key,
    act: Act,
    /// 在哪些内容里有用。
    on: fn(Desk) -> bool,
    /// 平时的键，第一个是最常用的。
    keys: &'static [&'static str],
}

const fn command(
    id: &'static str,
    name: Key,
    act: Act,
    on: fn(Desk) -> bool,
    keys: &'static [&'static str],
) -> Command {
    Command {
        id,
        name,
        act,
        on,
        keys,
    }
}

fn all(_: Desk) -> bool {
    true
}

fn film(d: Desk) -> bool {
    d == Desk::Video
}

/// 能一帧帧看的。
fn frames(d: Desk) -> bool {
    matches!(d, Desk::Video | Desk::Flash)
}

fn flash(d: Desk) -> bool {
    d == Desk::Flash
}

/// 可能有好几条音轨的。
fn hears(d: Desk) -> bool {
    matches!(d, Desk::Video | Desk::Music)
}

fn sees(d: Desk) -> bool {
    matches!(
        d,
        Desk::Picture | Desk::Model | Desk::Drawing | Desk::Map | Desk::Scan
    )
}

fn measures(d: Desk) -> bool {
    matches!(d, Desk::Drawing | Desk::Map | Desk::Picture | Desk::Scan)
}

fn turns(d: Desk) -> bool {
    matches!(d, Desk::Picture | Desk::Video | Desk::Paper | Desk::Slides)
}

fn sheets(d: Desk) -> bool {
    desk::reads(d) || d == Desk::Table
}

/// 能找字的。
fn finds(d: Desk) -> bool {
    sheets(d) || matches!(d, Desk::Drawing | Desk::Map)
}

/// 分成几组，顺序就是设置页里的顺序。
pub const GROUPS: &[(Key, &[Command])] = &[
    (
        key!("通用"),
        &[
            command(
                "k_next",
                key!("下一个文件"),
                Act::NextFile,
                all,
                &["Ctrl+→"],
            ),
            command(
                "k_prev",
                key!("上一个文件"),
                Act::PrevFile,
                all,
                &["Ctrl+←"],
            ),
            command(
                "k_open",
                key!("打开文件"),
                Act::OpenDialog,
                all,
                &["Ctrl+O"],
            ),
            command(
                "k_edit",
                key!("使用编辑软件打开"),
                Act::Edit,
                all,
                &["Ctrl+E"],
            ),
            command(
                "k_reveal",
                key!("打开文件所在位置"),
                Act::Reveal,
                all,
                &["Ctrl+Enter"],
            ),
            command("k_full", key!("全屏"), Act::Fullscreen, all, &["F", "F11"]),
            command("k_show", key!("放映"), Act::Show, all, &["F5"]),
            command("k_in", key!("放大"), Act::ZoomIn, all, &["+", "="]),
            command("k_out", key!("缩小"), Act::ZoomOut, all, &["-"]),
            command("k_fit", key!("适应窗口、适合整页"), Act::Fit, all, &["0"]),
            command(
                "k_actual",
                key!("原始大小、适合宽度"),
                Act::ActualSize,
                all,
                &["1"],
            ),
            command("k_info", key!("信息"), Act::Info, all, &["I"]),
            command(
                "k_rail",
                key!("缩略图、目录、胶片条"),
                Act::Rail,
                all,
                &["C"],
            ),
            command("k_panel", key!("图层、声部等面板"), Act::Panel, all, &["L"]),
            command("k_menu", key!("快捷菜单"), Act::Menu, all, &["Shift+F10"]),
            command("k_settings", key!("设置"), Act::Settings, all, &["Ctrl+,"]),
        ],
    ),
    (
        key!("视频和音乐"),
        &[
            command(
                "k_play",
                key!("播放/暂停"),
                Act::PlayPause,
                desk::moves,
                &["空格"],
            ),
            command(
                "k_seek",
                key!("快进"),
                Act::SeekForward,
                desk::plays,
                &["→"],
            ),
            command("k_back", key!("快退"), Act::SeekBack, desk::plays, &["←"]),
            command(
                "k_head",
                key!("从头播放"),
                Act::Start,
                desk::moves,
                &["Home"],
            ),
            command(
                "k_louder",
                key!("增大音量"),
                Act::VolumeUp,
                desk::moves,
                &["↑"],
            ),
            command(
                "k_softer",
                key!("减小音量"),
                Act::VolumeDown,
                desk::moves,
                &["↓"],
            ),
            command("k_mute", key!("静音"), Act::Mute, desk::moves, &["M"]),
            command(
                "k_faster",
                key!("加快播放"),
                Act::Faster,
                desk::plays,
                &["]"],
            ),
            command(
                "k_slower",
                key!("减慢播放"),
                Act::Slower,
                desk::plays,
                &["["],
            ),
            command(
                "k_repeat",
                key!("A-B 循环"),
                Act::Repeat,
                desk::plays,
                &["B"],
            ),
            command("k_keyed", key!("键盘操作动画"), Act::Keyed, flash, &["K"]),
            command("k_frame", key!("下一帧"), Act::Frame(true), frames, &["."]),
            command(
                "k_unframe",
                key!("上一帧"),
                Act::Frame(false),
                frames,
                &[","],
            ),
            command("k_subs", key!("字幕"), Act::Subtitles, film, &["V"]),
            command(
                "k_late",
                key!("字幕延后"),
                Act::SubtitleLate(true),
                film,
                &["X"],
            ),
            command(
                "k_early",
                key!("字幕提前"),
                Act::SubtitleLate(false),
                film,
                &["Z"],
            ),
            command("k_voice", key!("切换音轨"), Act::NextVoice, hears, &["A"]),
        ],
    ),
    (
        key!("图片、图纸和模型"),
        &[
            command(
                "k_picture",
                key!("下一张、下一层"),
                Act::NextPage,
                sees,
                &["→"],
            ),
            command(
                "k_unpicture",
                key!("上一张、上一层"),
                Act::PrevPage,
                sees,
                &["←"],
            ),
            command(
                "k_go",
                key!("播放/暂停动画"),
                Act::PlayPause,
                sees,
                &["空格"],
            ),
            command("k_rotate", key!("旋转 90 度"), Act::Rotate, turns, &["R"]),
            command("k_ruler", key!("测量"), Act::Ruler, measures, &["D"]),
        ],
    ),
    (
        key!("文档、电子书和表格"),
        &[
            command("k_page", key!("下一页"), Act::NextPage, desk::reads, &["→"]),
            command(
                "k_unpage",
                key!("上一页"),
                Act::PrevPage,
                desk::reads,
                &["←"],
            ),
            command(
                "k_screen",
                key!("向下滚动一屏"),
                Act::ScreenDown,
                sheets,
                &["空格", "PageDown"],
            ),
            command(
                "k_unscreen",
                key!("向上滚动一屏"),
                Act::ScreenUp,
                sheets,
                &["Shift+空格", "PageUp"],
            ),
            command(
                "k_goto",
                key!("转到指定的页或行"),
                Act::GoTo,
                desk::reads,
                &["Ctrl+G"],
            ),
            command("k_find", key!("查找"), Act::Find, finds, &["Ctrl+F"]),
            command(
                "k_match",
                key!("下一个匹配项"),
                Act::FindNext(true),
                finds,
                &["F3"],
            ),
            command(
                "k_unmatch",
                key!("上一个匹配项"),
                Act::FindNext(false),
                finds,
                &["Shift+F3"],
            ),
            command(
                "k_caret",
                key!("光标浏览"),
                Act::Caret,
                desk::reads,
                &["F7"],
            ),
            command(
                "k_return",
                key!("返回跳转前的位置"),
                Act::Back,
                sheets,
                &["Alt+←"],
            ),
            command(
                "k_tab",
                key!("下一张工作表"),
                Act::NextTab,
                sheets,
                &["Ctrl+PageDown"],
            ),
            command(
                "k_untab",
                key!("上一张工作表"),
                Act::PrevTab,
                sheets,
                &["Ctrl+PageUp"],
            ),
        ],
    ),
];

const DESKS: [Desk; 16] = [
    Desk::Empty,
    Desk::Picture,
    Desk::Slides,
    Desk::Paper,
    Desk::Book,
    Desk::Text,
    Desk::Table,
    Desk::Font,
    Desk::Model,
    Desk::Drawing,
    Desk::Map,
    Desk::Scan,
    Desk::Video,
    Desk::Music,
    Desk::Midi,
    Desk::Flash,
];

fn commands() -> impl Iterator<Item = &'static Command> {
    GROUPS.iter().flat_map(|(_, c)| c.iter())
}

pub fn find(id: &str) -> Option<&'static Command> {
    commands().find(|c| c.id == id)
}

type Own = std::collections::BTreeMap<String, String>;

impl Command {
    /// 换成了哪个键；没换过就没有。
    fn own(&self, own: &Own) -> Option<Press> {
        own.get(self.id).and_then(|k| Press::read(k))
    }

    pub fn moved(&self) -> bool {
        self.own(&settings::now().keys).is_some()
    }

    /// 现在的键，给人看的。
    pub fn shown(&self) -> Vec<String> {
        match self.own(&settings::now().keys) {
            Some(p) => vec![told(&p.to_string())],
            None => self.usual().map(|k| told(&k)).collect(),
        }
    }

    /// 平时的键。界面从右往左时，换文件、换图的左右键是反过来的。
    fn usual(&self) -> impl Iterator<Item = String> {
        let turned = ariadne_lang::current().rtl && self.turns();
        self.keys.iter().map(move |k| match turned {
            true => other_way(k),
            false => (*k).to_owned(),
        })
    }

    /// 左右键跟着界面的方向走，见 `input::key`。
    fn turns(&self) -> bool {
        match self.act {
            Act::NextFile | Act::PrevFile => true,
            Act::NextPage | Act::PrevPage => {
                DESKS.iter().any(|d| (self.on)(*d) && input::looks(*d))
            }
            _ => false,
        }
    }
}

/// 这一下按键，换过键以后怎么算。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    Does(Act),
    /// 原来管用，动作换了别的键，现在不管用了。
    Gone,
    /// 没动过，照平常的来。
    Usual,
}

pub fn act(d: Desk, p: &Press) -> Said {
    said(&settings::now().keys, d, p)
}

fn said(own: &Own, d: Desk, p: &Press) -> Said {
    if own.is_empty() {
        return Said::Usual;
    }
    let moved = || {
        commands()
            .filter(|c| (c.on)(d))
            .filter_map(|c| Some((c, c.own(own)?)))
    };
    if let Some((c, _)) = moved().find(|(_, k)| k == p) {
        return Said::Does(c.act);
    }
    let usual = p.does(d);
    if moved().any(|(c, _)| usual == Some(c.act)) {
        return Said::Gone;
    }
    Said::Usual
}

/// 给动作 `id` 换成 `p` 这个键；别的动作正用着就不换，说出是谁。
pub fn set(id: &str, p: &Press) -> Result<(), String> {
    let Some(c) = find(id) else { return Ok(()) };
    let mut own = settings::now().keys.clone();
    own.remove(id);
    if let Some(who) = taken(&own, c, p) {
        return Err(who);
    }
    // 换回了平时的键，就当没换过。
    if !c.usual().any(|k| Press::read(&k).as_ref() == Some(p)) {
        own.insert(id.to_owned(), p.to_string());
    }
    settings::change(|s| s.keys = own);
    Ok(())
}

pub fn restore(id: &str) -> Result<(), String> {
    match find(id).and_then(|c| Press::read(&c.usual().next()?)) {
        // 平时的键可能已经给了别的动作。
        Some(p) => set(id, &p),
        None => Ok(()),
    }
}

/// `c` 想用的键在它有用的地方是不是已经有别的用处。
fn taken(own: &Own, c: &Command, p: &Press) -> Option<String> {
    if [K::Escape].iter().any(|k| char::from(*k) == p.key) {
        return Some(t!("退出").into());
    }
    DESKS.iter().filter(|d| (c.on)(**d)).find_map(|&d| {
        let act = match said(own, d, p) {
            Said::Does(a) => Some(a),
            Said::Gone => None,
            Said::Usual => p.does(d),
        };
        let act = act.filter(|a| *a != c.act)?;
        let who = commands().find(|o| o.act == act && (o.on)(d));
        Some(who.map_or(t!("其他操作"), |o| o.name.text()).to_owned())
    })
}

fn other_way(keys: &str) -> String {
    let other = |c| match c {
        '←' => '→',
        '→' => '←',
        c => c,
    };
    keys.chars().map(other).collect()
}

/// 界面里写着的平时的键（照从左往右的说），换成现在的。认不出来的原样留着。
pub fn now(d: Desk, text: &str) -> String {
    // 欢迎页上写的播放、切换这些键，照视频的说。
    let d = if d == Desk::Empty { Desk::Video } else { d };
    let own = &settings::now().keys;
    let rtl = ariadne_lang::current().rtl;
    if own.is_empty() && !rtl {
        return told(text);
    }
    let one = |t: &str| {
        let p = Press::read(t)?;
        let a = input::usual(d, false, &p.text(), p.ctrl, p.alt, p.shift)?;
        let c = commands().find(|c| c.act == a && (c.on)(d))?;
        match c.own(own) {
            Some(p) => Some(p.to_string()),
            None => (rtl && c.turns()).then(|| other_way(t)),
        }
    };
    let all = text.split("  ");
    let all: Vec<_> = all
        .map(|t| one(t).unwrap_or_else(|| t.to_owned()))
        .collect();
    told(&all.join("  "))
}

/// 存着的键名换成给人看的：只有空格键的名字要翻译。
pub fn told(keys: &str) -> String {
    keys.replace("空格", t!("按键", "空格"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn press(s: &str) -> Press {
        Press::read(s).unwrap()
    }

    /// 表里说的平时的键，按下去真的是那个动作。
    #[test]
    fn the_table_tells_the_truth() {
        let mut seen = HashSet::new();
        for c in commands() {
            assert!(seen.insert(c.id), "{} 重复了", c.id);
            for k in c.keys {
                for d in DESKS.into_iter().filter(|d| (c.on)(*d)) {
                    assert_eq!(press(k).does(d), Some(c.act), "{} {k} {d:?}", c.name.0);
                }
            }
        }
    }

    #[test]
    fn names_go_there_and_back() {
        for s in [
            "Ctrl+→",
            "Shift+F3",
            "Ctrl+Alt+Shift+K",
            "+",
            "Ctrl++",
            "空格",
            "Ctrl+,",
            "[",
        ] {
            assert_eq!(press(s).to_string(), s);
        }
        assert_eq!(press("Ctrl ←"), press("Ctrl+←"));
        assert_eq!(press("−"), press("-"));
        assert_eq!(Press::new("F", false, false, true), Some(press("Shift+F")));
        assert!(press("F").plain());
        // 只按着 Ctrl、按了半个输入法，都不是一个键。
        let ctrl = char::from(K::Control).to_string();
        assert_eq!(Press::new(&ctrl, true, false, false), None);
        assert_eq!(Press::new("", false, false, false), None);
        assert_eq!(Press::new("ab", false, false, false), None);
    }

    #[test]
    fn a_moved_key_leaves_the_old_one_free() {
        let own = Own::from([("k_full".to_owned(), "G".to_owned())]);
        let on = |d, k: &str| said(&own, d, &press(k));
        assert_eq!(on(Desk::Picture, "G"), Said::Does(Act::Fullscreen));
        assert_eq!(on(Desk::Picture, "F"), Said::Gone);
        assert_eq!(on(Desk::Video, "F11"), Said::Gone);
        assert_eq!(on(Desk::Video, "M"), Said::Usual);
        // 只在图纸里换的，不影响听歌。
        let own = Own::from([("k_ruler".to_owned(), "K".to_owned())]);
        assert_eq!(said(&own, Desk::Map, &press("D")), Said::Gone);
        assert_eq!(said(&own, Desk::Music, &press("D")), Said::Usual);
        assert_eq!(said(&own, Desk::Music, &press("K")), Said::Usual);
    }

    #[test]
    fn two_things_cannot_share_a_key() {
        let none = Own::new();
        let want = |own: &Own, id: &str, k: &str| taken(own, find(id).unwrap(), &press(k));
        assert_eq!(want(&none, "k_mute", "F"), Some("全屏".into()));
        assert_eq!(want(&none, "k_full", "V"), Some("字幕".into()));
        // 没写进表里的也不能抢。
        assert_eq!(want(&none, "k_page", "↓"), Some("其他操作".into()));
        // 不会同时用到的可以一样。
        assert_eq!(want(&none, "k_ruler", "V"), None);
        assert_eq!(want(&none, "k_mute", "K"), Some("键盘操作动画".into()));
        assert_eq!(want(&none, "k_subs", "K"), None);
        // 让出来的键别人能用。
        let own = Own::from([("k_full".to_owned(), "G".to_owned())]);
        assert_eq!(want(&own, "k_mute", "F"), None);
        assert_eq!(want(&own, "k_mute", "G"), Some("全屏".into()));
    }
}
