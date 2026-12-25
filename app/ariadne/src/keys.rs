//! 自己定的快捷键。
//!
//! 平时哪个键做什么全由 `input.rs` 说了算；这里只管“换过的”：换了键的动作，原来的键就不再管用，
//! 让给别的动作去用。换过的键和别的设置存在一起。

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
    pub name: &'static str,
    act: Act,
    /// 在哪些内容里有用。
    on: fn(Desk) -> bool,
    /// 平时的键，第一个是最常用的。
    keys: &'static [&'static str],
}

const fn command(
    id: &'static str,
    name: &'static str,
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

fn sees(d: Desk) -> bool {
    matches!(
        d,
        Desk::Picture | Desk::Model | Desk::Drawing | Desk::Map | Desk::Scan
    )
}

fn draws(d: Desk) -> bool {
    matches!(d, Desk::Drawing | Desk::Map)
}

fn photo(d: Desk) -> bool {
    d == Desk::Picture
}

fn sheets(d: Desk) -> bool {
    desk::reads(d) || d == Desk::Table
}

/// 分成几组，顺序就是设置页里的顺序。
pub const GROUPS: &[(&str, &[Command])] = &[
    (
        "看什么都一样",
        &[
            command("k_next", "下一个文件", Act::NextFile, all, &["Ctrl+→"]),
            command("k_prev", "上一个文件", Act::PrevFile, all, &["Ctrl+←"]),
            command("k_open", "打开文件", Act::OpenDialog, all, &["Ctrl+O"]),
            command("k_full", "全屏", Act::Fullscreen, all, &["F", "F11"]),
            command("k_show", "放映", Act::Show, all, &["F5"]),
            command("k_in", "放大", Act::ZoomIn, all, &["+", "="]),
            command("k_out", "缩小", Act::ZoomOut, all, &["-"]),
            command("k_fit", "适应窗口、看到整页", Act::Fit, all, &["0"]),
            command(
                "k_actual",
                "原始大小、适合宽度",
                Act::ActualSize,
                all,
                &["1"],
            ),
            command("k_info", "信息", Act::Info, all, &["I"]),
            command("k_rail", "缩略图、目录、胶片条", Act::Rail, all, &["C"]),
            command("k_panel", "图层、声部等面板", Act::Panel, all, &["L"]),
            command("k_settings", "设置", Act::Settings, all, &["Ctrl+,"]),
        ],
    ),
    (
        "视频和音乐",
        &[
            command(
                "k_play",
                "播放、暂停",
                Act::PlayPause,
                desk::plays,
                &["空格"],
            ),
            command("k_seek", "前进", Act::SeekForward, desk::plays, &["→"]),
            command("k_back", "后退", Act::SeekBack, desk::plays, &["←"]),
            command("k_head", "从头放", Act::Start, desk::plays, &["Home"]),
            command("k_louder", "音量大一点", Act::VolumeUp, desk::plays, &["↑"]),
            command(
                "k_softer",
                "音量小一点",
                Act::VolumeDown,
                desk::plays,
                &["↓"],
            ),
            command("k_mute", "静音", Act::Mute, desk::plays, &["M"]),
            command("k_faster", "放快一点", Act::Faster, desk::plays, &["]"]),
            command("k_slower", "放慢一点", Act::Slower, desk::plays, &["["]),
            command("k_repeat", "反复放一段", Act::Repeat, desk::plays, &["B"]),
            command("k_frame", "下一帧", Act::Frame(true), film, &["."]),
            command("k_unframe", "上一帧", Act::Frame(false), film, &[","]),
            command("k_subs", "字幕", Act::Subtitles, film, &["V"]),
            command(
                "k_late",
                "字幕晚一点出来",
                Act::SubtitleLate(true),
                film,
                &["X"],
            ),
            command(
                "k_early",
                "字幕早一点出来",
                Act::SubtitleLate(false),
                film,
                &["Z"],
            ),
            command("k_voice", "换一条音轨", Act::NextVoice, film, &["A"]),
        ],
    ),
    (
        "图片、图纸和模型",
        &[
            command("k_picture", "下一张、下一层", Act::NextPage, sees, &["→"]),
            command("k_unpicture", "上一张、上一层", Act::PrevPage, sees, &["←"]),
            command("k_go", "动起来、停住", Act::PlayPause, sees, &["空格"]),
            command("k_rotate", "转过来看", Act::Rotate, photo, &["R"]),
            command("k_ruler", "量一量", Act::Ruler, draws, &["M"]),
        ],
    ),
    (
        "文档、书和表格",
        &[
            command("k_page", "下一页", Act::NextPage, desk::reads, &["→"]),
            command("k_unpage", "上一页", Act::PrevPage, desk::reads, &["←"]),
            command(
                "k_screen",
                "往下一屏",
                Act::ScreenDown,
                sheets,
                &["空格", "PageDown"],
            ),
            command(
                "k_unscreen",
                "往上一屏",
                Act::ScreenUp,
                sheets,
                &["Shift+空格", "PageUp"],
            ),
            command("k_find", "查找", Act::Find, sheets, &["Ctrl+F"]),
            command("k_match", "下一处", Act::FindNext(true), sheets, &["F3"]),
            command(
                "k_unmatch",
                "上一处",
                Act::FindNext(false),
                sheets,
                &["Shift+F3"],
            ),
            command(
                "k_return",
                "点了链接以后回到原处",
                Act::Back,
                sheets,
                &["Alt+←"],
            ),
            command(
                "k_tab",
                "下一张工作表",
                Act::NextTab,
                sheets,
                &["Ctrl+PageDown"],
            ),
            command(
                "k_untab",
                "上一张工作表",
                Act::PrevTab,
                sheets,
                &["Ctrl+PageUp"],
            ),
        ],
    ),
];

const DESKS: [Desk; 15] = [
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
            Some(p) => vec![p.to_string()],
            None => self.keys.iter().map(|k| (*k).to_owned()).collect(),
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
    if !c.keys.iter().any(|k| Press::read(k).as_ref() == Some(p)) {
        own.insert(id.to_owned(), p.to_string());
    }
    settings::change(|s| s.keys = own);
    Ok(())
}

pub fn restore(id: &str) -> Result<(), String> {
    match find(id).and_then(|c| Press::read(c.keys[0])) {
        // 平时的键可能已经给了别的动作。
        Some(p) => set(id, &p),
        None => Ok(()),
    }
}

/// `c` 想用的键在它有用的地方是不是已经有别的用处。
fn taken(own: &Own, c: &Command, p: &Press) -> Option<String> {
    if [K::Escape].iter().any(|k| char::from(*k) == p.key) {
        return Some("离开".into());
    }
    DESKS.iter().filter(|d| (c.on)(**d)).find_map(|&d| {
        let act = match said(own, d, p) {
            Said::Does(a) => Some(a),
            Said::Gone => None,
            Said::Usual => p.does(d),
        };
        let act = act.filter(|a| *a != c.act)?;
        let who = commands().find(|o| o.act == act && (o.on)(d));
        Some(who.map_or("别的操作", |o| o.name).to_owned())
    })
}

/// 界面里写着的平时的键，换成现在的。认不出来的原样留着。
pub fn now(d: Desk, text: &str) -> String {
    let own = &settings::now().keys;
    if own.is_empty() {
        return text.to_owned();
    }
    let one = |t: &str| {
        let p = Press::read(t)?;
        let a = p.does(d)?;
        let c = commands().find(|c| c.act == a && (c.on)(d))?;
        Some(c.own(own)?.to_string())
    };
    text.split("  ")
        .map(|t| one(t).unwrap_or_else(|| t.to_owned()))
        .collect::<Vec<_>>()
        .join("  ")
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
                    assert_eq!(press(k).does(d), Some(c.act), "{} {k} {d:?}", c.name);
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
        assert_eq!(said(&own, Desk::Map, &press("M")), Said::Gone);
        assert_eq!(said(&own, Desk::Music, &press("M")), Said::Usual);
        assert_eq!(said(&own, Desk::Music, &press("K")), Said::Usual);
    }

    #[test]
    fn two_things_cannot_share_a_key() {
        let none = Own::new();
        let want = |own: &Own, id: &str, k: &str| taken(own, find(id).unwrap(), &press(k));
        assert_eq!(want(&none, "k_mute", "F"), Some("全屏".into()));
        assert_eq!(want(&none, "k_full", "V"), Some("字幕".into()));
        // 没写进表里的也不能抢。
        assert_eq!(want(&none, "k_page", "↓"), Some("别的操作".into()));
        // 不会同时用到的可以一样。
        assert_eq!(want(&none, "k_ruler", "V"), None);
        assert_eq!(want(&none, "k_mute", "K"), None);
        // 让出来的键别人能用。
        let own = Own::from([("k_full".to_owned(), "G".to_owned())]);
        assert_eq!(want(&own, "k_mute", "F"), None);
        assert_eq!(want(&own, "k_mute", "G"), Some("全屏".into()));
    }
}
