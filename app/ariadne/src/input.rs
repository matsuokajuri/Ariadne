//! 操作规则。整个程序的按键和滚轮只在这里决定，别处不许再判断按键。
//!
//! 换文件、全屏、缩放、信息对什么内容都是同一个键。“在内容里走”的键，意思也只有一个，
//! 走的是什么随内容变：
//!
//! - 左右键：在内容里前后走一步——视频是几秒，文档是一页，表格是一格，图片是一张；
//! - 上下键：和滚轮一样；
//! - 空格：继续——播放、往下看一屏、放映下一张。

use slint::platform::Key as K;
use slint::winit_030::winit::keyboard::{KeyCode, PhysicalKey};

use crate::Desk;
use crate::desk;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    NextFile,
    PrevFile,
    FirstFile,
    LastFile,
    NextPage,
    PrevPage,
    /// 底下的标签：工作表、图纸的几张图。
    NextTab,
    PrevTab,
    /// 去指定的页；文本文件是指定的行。
    GoTo,
    /// 往下看一屏。
    ScreenDown,
    ScreenUp,
    LineDown,
    LineUp,
    Start,
    End,
    SeekForward,
    SeekBack,
    /// 播放、停住；没有东西在动的内容，由 `App` 决定继续什么。
    PlayPause,
    Slower,
    Faster,
    /// 停住，往后（`true`）或往前走一帧。
    Frame(bool),
    /// 定下反复放的一段：头、尾、不再反复，三下一轮。
    Repeat,
    Subtitles,
    /// 字幕晚一点（`true`）或早一点出来。
    SubtitleLate(bool),
    NextVoice,
    VolumeUp,
    VolumeDown,
    Mute,
    /// 表格里走一格；`true` 是连着选。
    Move(i8, i8, bool),
    /// 表格里走到这一行的头（`true`）或尾；后一个是连着选。
    RowEdge(bool, bool),
    /// 键盘交给动画，或者收回来。
    Keyed,
    /// 放映。
    Show,
    /// 放映时先不让人看画面：黑屏，或者白屏（`true`）。
    Blank(bool),
    /// 左边一栏：缩略图、目录、胶片条。
    Rail,
    /// 右边这一类内容自己的面板。
    Panel,
    Info,
    Rotate,
    Ruler,
    Fullscreen,
    Leave,
    Fit,
    ActualSize,
    ZoomIn,
    ZoomOut,
    OpenDialog,
    /// 交给编辑软件。
    Edit,
    /// 设置页：打开、关上。
    Settings,
    /// 打开它所在的文件夹，选中它。
    Reveal,
    /// 复制选中的文字、单元格，或者正看着的图片。
    Copy,
    /// 正文和表格里：全选、查找、下一处（`true`）和上一处。
    All,
    Find,
    FindNext(bool),
    /// 点了链接以后回到原来看的地方。
    Back,
    /// 光标浏览：打开、关上。
    Caret,
    /// 光标往旁边、上下走一步；`true` 是连着选。
    Walk(i8, i8, bool),
    /// 连着选到后一个（`true`）、前一个词。
    WalkWord(bool),
    /// 光标到这一行的头（`true`）、尾，连着选不选。
    WalkEdge(bool, bool),
    /// 光标到全文的头（`true`）、尾，连着选不选。
    WalkEnd(bool, bool),
    /// 打开光标停着的链接。
    Follow,
    /// 快捷菜单，和单击右键一样。
    Menu,
}

impl Act {
    /// 按住不放时接着做：走动、翻页、缩放、快进这些。开关和打开别的东西的只认第一下，
    /// 不然按久一点就来回切，或者开出一串窗口。
    pub fn goes_on(self) -> bool {
        matches!(
            self,
            Act::NextFile
                | Act::PrevFile
                | Act::FirstFile
                | Act::LastFile
                | Act::NextPage
                | Act::PrevPage
                | Act::NextTab
                | Act::PrevTab
                | Act::ScreenDown
                | Act::ScreenUp
                | Act::LineDown
                | Act::LineUp
                | Act::Start
                | Act::End
                | Act::SeekForward
                | Act::SeekBack
                | Act::Slower
                | Act::Faster
                | Act::Frame(_)
                | Act::SubtitleLate(_)
                | Act::VolumeUp
                | Act::VolumeDown
                | Act::Move(..)
                | Act::RowEdge(..)
                | Act::ZoomIn
                | Act::ZoomOut
                | Act::FindNext(_)
                | Act::Walk(..)
                | Act::WalkWord(_)
                | Act::WalkEdge(..)
                | Act::WalkEnd(..)
        )
    }
}

thread_local! {
    /// 刚按下的键，在美式键盘上是哪个字。
    static STRUCK: std::cell::Cell<Option<char>> = const { std::cell::Cell::new(None) };
    /// 刚按下或者松开的键在哪个位置。
    static AT: std::cell::Cell<Option<PhysicalKey>> = const { std::cell::Cell::new(None) };
    /// 这一下是按住不放重复来的。
    static AGAIN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static HELD: std::cell::Cell<(bool, bool, bool)> = const { std::cell::Cell::new((false, false, false)) };
}

/// 按下或者松开了键盘上的一个键（在它变成字交过来以前）；`again` 是按住不放重复来的。
pub fn struck(k: PhysicalKey, down: bool, again: bool) {
    AT.set(Some(k));
    AGAIN.set(down && again);
    if down {
        STRUCK.set(match k {
            PhysicalKey::Code(c) => on_us_board(c),
            PhysicalKey::Unidentified(_) => None,
        });
    }
}

/// 正说着的这个键在键盘上的哪个位置；不是真从键盘上来的没有。
pub fn at() -> Option<PhysicalKey> {
    AT.get()
}

/// 正说着的这一下是不是按住不放重复来的。
pub fn again() -> bool {
    AGAIN.get()
}

/// Ctrl、Alt、Shift 有变。
pub fn hold(ctrl: bool, alt: bool, shift: bool) {
    HELD.set((ctrl, alt, shift));
}

/// 此刻按着的 Ctrl、Alt、Shift。
pub fn held() -> (bool, bool, bool) {
    HELD.get()
}

/// 俄文、希腊文、阿拉伯文这些键盘上打不出英文字母，快捷键就看按的是哪个位置的键。
pub fn plain(text: &str) -> String {
    let mut chars = text.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else {
        return text.to_owned();
    };
    // 方向键这些，界面用的是私人使用区的字。
    if c.is_ascii() || c.is_control() || ('\u{e000}'..='\u{f8ff}').contains(&c) {
        return text.to_owned();
    }
    match STRUCK.get() {
        Some(k) if c.is_uppercase() => k.to_ascii_uppercase().to_string(),
        Some(k) => k.to_string(),
        None => text.to_owned(),
    }
}

fn on_us_board(c: KeyCode) -> Option<char> {
    use KeyCode as C;
    const LETTERS: [KeyCode; 26] = [
        C::KeyA,
        C::KeyB,
        C::KeyC,
        C::KeyD,
        C::KeyE,
        C::KeyF,
        C::KeyG,
        C::KeyH,
        C::KeyI,
        C::KeyJ,
        C::KeyK,
        C::KeyL,
        C::KeyM,
        C::KeyN,
        C::KeyO,
        C::KeyP,
        C::KeyQ,
        C::KeyR,
        C::KeyS,
        C::KeyT,
        C::KeyU,
        C::KeyV,
        C::KeyW,
        C::KeyX,
        C::KeyY,
        C::KeyZ,
    ];
    const REST: [(KeyCode, char); 16] = [
        (C::Digit0, '0'),
        (C::Digit1, '1'),
        (C::Digit2, '2'),
        (C::Digit3, '3'),
        (C::Digit4, '4'),
        (C::Digit5, '5'),
        (C::Digit6, '6'),
        (C::Digit7, '7'),
        (C::Digit8, '8'),
        (C::Digit9, '9'),
        (C::BracketLeft, '['),
        (C::BracketRight, ']'),
        (C::Comma, ','),
        (C::Period, '.'),
        (C::Minus, '-'),
        (C::Equal, '='),
    ];
    let letter = LETTERS.iter().position(|k| *k == c);
    letter
        .map(|i| char::from(b'a' + i as u8))
        .or_else(|| REST.iter().find(|(k, _)| *k == c).map(|(_, c)| *c))
}

/// 按键对应的动作；`None` 表示不处理。`show` 是正在放映。
/// 界面从右往左的时候，换文件、换图的左右键跟着看到的方向走。文档翻页看文档自己怎么装订
/// （见 `App::backwards`），快进快退和表格里走动不变。
pub fn key(d: Desk, show: bool, text: &str, ctrl: bool, alt: bool, shift: bool) -> Option<Act> {
    let act = usual(d, show, text, ctrl, alt, shift)?;
    let side = |k: K| text == char::from(k).to_string();
    if !ariadne_lang::current().rtl || !(side(K::LeftArrow) || side(K::RightArrow)) {
        return Some(act);
    }
    Some(match act {
        Act::NextFile => Act::PrevFile,
        Act::PrevFile => Act::NextFile,
        Act::NextPage if looks(d) => Act::PrevPage,
        Act::PrevPage if looks(d) => Act::NextPage,
        a => a,
    })
}

/// 里面的几张、几层跟着界面的方向排的。
pub fn looks(d: Desk) -> bool {
    !desk::reads(d) && !matches!(d, Desk::Flash | Desk::Table)
}

/// 界面从左往右时，一个键做什么。
pub fn usual(d: Desk, show: bool, text: &str, ctrl: bool, alt: bool, shift: bool) -> Option<Act> {
    let mut chars = text.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else {
        return None;
    };
    let is = |k: K| c == char::from(k);
    if alt {
        return is(K::LeftArrow).then_some(Act::Back);
    }
    let low = c.to_ascii_lowercase();
    if ctrl {
        return match low {
            'o' => Some(Act::OpenDialog),
            'e' => Some(Act::Edit),
            _ if is(K::Return) => Some(Act::Reveal),
            ',' => Some(Act::Settings),
            'c' => Some(Act::Copy),
            'a' => Some(Act::All),
            'f' => Some(Act::Find),
            'g' if desk::reads(d) => Some(Act::GoTo),
            '0' => Some(Act::Fit),
            '+' | '=' => Some(Act::ZoomIn),
            '-' => Some(Act::ZoomOut),
            _ if is(K::RightArrow) => Some(Act::NextFile),
            _ if is(K::LeftArrow) => Some(Act::PrevFile),
            _ if is(K::PageDown) => Some(Act::NextTab),
            _ if is(K::PageUp) => Some(Act::PrevTab),
            _ if is(K::Home) => Some(Act::Start),
            _ if is(K::End) => Some(Act::End),
            _ => None,
        };
    }
    if show && let Some(a) = in_show(text, ctrl, alt) {
        return Some(a);
    }
    // 对所有内容都一样的。
    let same = match low {
        _ if is(K::Menu) || shift && is(K::F10) => Some(Act::Menu),
        _ if is(K::F7) => Some(Act::Caret),
        _ if is(K::F11) => Some(Act::Fullscreen),
        _ if is(K::F5) => Some(Act::Show),
        _ if is(K::F3) => Some(Act::FindNext(!shift)),
        _ if is(K::Escape) => Some(Act::Leave),
        'f' => Some(Act::Fullscreen),
        'i' => Some(Act::Info),
        '0' => Some(Act::Fit),
        '1' => Some(Act::ActualSize),
        '+' | '=' => Some(Act::ZoomIn),
        '-' => Some(Act::ZoomOut),
        'c' => Some(Act::Rail),
        'l' => Some(Act::Panel),
        '.' => Some(Act::Frame(true)),
        ',' => Some(Act::Frame(false)),
        _ => None,
    };
    if same.is_some() {
        return same;
    }
    if desk::plays(d) {
        return playing(d, c);
    }
    if d == Desk::Flash {
        return Some(match low {
            _ if is(K::UpArrow) => Act::VolumeUp,
            _ if is(K::DownArrow) => Act::VolumeDown,
            _ if is(K::RightArrow) => Act::NextPage,
            _ if is(K::LeftArrow) => Act::PrevPage,
            _ if is(K::PageDown) => Act::NextFile,
            _ if is(K::PageUp) => Act::PrevFile,
            _ if is(K::Home) => Act::Start,
            _ if is(K::End) => Act::LastFile,
            ' ' => Act::PlayPause,
            'm' => Act::Mute,
            'k' => Act::Keyed,
            _ => return None,
        });
    }
    match (low, d) {
        ('r', Desk::Picture | Desk::Paper | Desk::Slides) => return Some(Act::Rotate),
        ('d', Desk::Drawing | Desk::Map | Desk::Picture | Desk::Scan) => return Some(Act::Ruler),
        _ => {}
    }
    let pick = |yes: Act, no: Act, first: bool| Some(if first { yes } else { no });
    match d {
        _ if desk::reads(d) => match c {
            _ if is(K::RightArrow) => Some(Act::NextPage),
            _ if is(K::LeftArrow) => Some(Act::PrevPage),
            _ if is(K::DownArrow) => Some(Act::LineDown),
            _ if is(K::UpArrow) => Some(Act::LineUp),
            _ if is(K::PageDown) => Some(Act::ScreenDown),
            _ if is(K::PageUp) => Some(Act::ScreenUp),
            _ if is(K::Home) => Some(Act::Start),
            _ if is(K::End) => Some(Act::End),
            ' ' => pick(Act::ScreenUp, Act::ScreenDown, shift),
            _ => None,
        },
        Desk::Table => match c {
            _ if is(K::RightArrow) => Some(Act::Move(1, 0, shift)),
            _ if is(K::LeftArrow) => Some(Act::Move(-1, 0, shift)),
            _ if is(K::DownArrow) => Some(Act::Move(0, 1, shift)),
            _ if is(K::UpArrow) => Some(Act::Move(0, -1, shift)),
            _ if is(K::PageDown) => Some(Act::ScreenDown),
            _ if is(K::PageUp) => Some(Act::ScreenUp),
            _ if is(K::Home) => Some(Act::RowEdge(true, shift)),
            _ if is(K::End) => Some(Act::RowEdge(false, shift)),
            ' ' => pick(Act::ScreenUp, Act::ScreenDown, shift),
            _ => None,
        },
        Desk::Scan => match c {
            _ if is(K::RightArrow) || is(K::DownArrow) => Some(Act::NextPage),
            _ if is(K::LeftArrow) || is(K::UpArrow) => Some(Act::PrevPage),
            _ if is(K::PageDown) => Some(Act::ScreenDown),
            _ if is(K::PageUp) => Some(Act::ScreenUp),
            _ if is(K::Home) => Some(Act::Start),
            _ if is(K::End) => Some(Act::End),
            ' ' => Some(Act::PlayPause),
            _ => None,
        },
        // 模型的几组数据、图纸的几张图也是“里面”；只有一张时一步就是一个文件（见 `App`）。
        _ => match c {
            _ if is(K::RightArrow) => Some(Act::NextPage),
            _ if is(K::LeftArrow) => Some(Act::PrevPage),
            _ if is(K::UpArrow) => Some(Act::ZoomIn),
            _ if is(K::DownArrow) => Some(Act::ZoomOut),
            _ if is(K::PageDown) => Some(Act::NextFile),
            _ if is(K::PageUp) => Some(Act::PrevFile),
            _ if is(K::Home) => Some(Act::FirstFile),
            _ if is(K::End) => Some(Act::LastFile),
            ' ' => Some(Act::PlayPause),
            _ => None,
        },
    }
}

/// 光标浏览开着的时候，文档里走光标的键；别的键照常。
pub fn caret(text: &str, ctrl: bool, alt: bool, shift: bool) -> Option<Act> {
    let mut chars = text.chars();
    let (Some(c), None, false) = (chars.next(), chars.next(), alt) else {
        return None;
    };
    let is = |k: K| c == char::from(k);
    if ctrl {
        return match c {
            _ if is(K::Home) => Some(Act::WalkEnd(true, shift)),
            _ if is(K::End) => Some(Act::WalkEnd(false, shift)),
            // 不按 Shift 的是换文件，在哪儿都一样。
            _ if shift && is(K::RightArrow) => Some(Act::WalkWord(true)),
            _ if shift && is(K::LeftArrow) => Some(Act::WalkWord(false)),
            _ => None,
        };
    }
    match c {
        _ if is(K::RightArrow) => Some(Act::Walk(1, 0, shift)),
        _ if is(K::LeftArrow) => Some(Act::Walk(-1, 0, shift)),
        _ if is(K::DownArrow) => Some(Act::Walk(0, 1, shift)),
        _ if is(K::UpArrow) => Some(Act::Walk(0, -1, shift)),
        _ if is(K::Home) => Some(Act::WalkEdge(true, shift)),
        _ if is(K::End) => Some(Act::WalkEdge(false, shift)),
        _ if is(K::Return) => Some(Act::Follow),
        _ => None,
    }
}

/// 放映时固定不变的键：往前往后怎么按都行，翻页笔也是这几个。
pub fn in_show(text: &str, ctrl: bool, alt: bool) -> Option<Act> {
    let mut chars = text.chars();
    let (Some(c), None, false) = (chars.next(), chars.next(), ctrl || alt) else {
        return None;
    };
    let any = |keys: &[K]| keys.iter().any(|k| char::from(*k) == c);
    if any(&[K::RightArrow, K::DownArrow, K::PageDown, K::Return]) || c == ' ' {
        Some(Act::NextPage)
    } else if any(&[K::LeftArrow, K::UpArrow, K::PageUp, K::Backspace]) {
        Some(Act::PrevPage)
    } else if any(&[K::Home]) {
        Some(Act::Start)
    } else if any(&[K::End]) {
        Some(Act::End)
    } else {
        match c.to_ascii_lowercase() {
            'b' | '.' => Some(Act::Blank(false)),
            'w' | ',' => Some(Act::Blank(true)),
            _ => None,
        }
    }
}

fn playing(d: Desk, c: char) -> Option<Act> {
    let is = |k: K| c == char::from(k);
    Some(match c.to_ascii_lowercase() {
        _ if is(K::RightArrow) => Act::SeekForward,
        _ if is(K::LeftArrow) => Act::SeekBack,
        _ if is(K::UpArrow) => Act::VolumeUp,
        _ if is(K::DownArrow) => Act::VolumeDown,
        _ if is(K::PageDown) => Act::NextFile,
        _ if is(K::PageUp) => Act::PrevFile,
        _ if is(K::Home) => Act::Start,
        _ if is(K::End) => Act::LastFile,
        ' ' => Act::PlayPause,
        'm' => Act::Mute,
        'r' if d == Desk::Video => Act::Rotate,
        '[' => Act::Slower,
        ']' => Act::Faster,
        'b' => Act::Repeat,
        'v' => Act::Subtitles,
        'z' => Act::SubtitleLate(false),
        'x' => Act::SubtitleLate(true),
        'a' => Act::NextVoice,
        _ => return None,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wheel {
    Zoom,
    Scroll,
    Volume,
    /// 一层层、一张张走。
    Step,
}

/// 滚轮：看得见边的（图片、模型、图纸、地图）缩放，读的东西滚动，音视频调音量，
/// 断层一层层走，放映时换一张；按住 Ctrl 一律缩放。
pub fn wheel(d: Desk, show: bool, ctrl: bool) -> Wheel {
    match d {
        _ if show => Wheel::Step,
        _ if ctrl => Wheel::Zoom,
        Desk::Scan => Wheel::Step,
        Desk::Table => Wheel::Scroll,
        _ if desk::reads(d) => Wheel::Scroll,
        _ if desk::plays(d) || d == Desk::Flash => Wheel::Volume,
        _ => Wheel::Zoom,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn k(d: Desk, key: K) -> Option<Act> {
        super::key(d, false, &char::from(key).to_string(), false, false, false)
    }

    /// 和内容无关的键，在哪儿都是同一个动作。
    /// 按住不放，开关和打开东西的只算一次。
    #[test]
    fn only_moving_goes_on_while_held() {
        for a in [
            Act::PlayPause,
            Act::Fullscreen,
            Act::Mute,
            Act::Settings,
            Act::OpenDialog,
            Act::Edit,
            Act::Reveal,
            Act::Leave,
        ] {
            assert!(!a.goes_on(), "{a:?}");
        }
        assert!(Act::SeekForward.goes_on() && Act::NextFile.goes_on());
        struck(PhysicalKey::Code(KeyCode::KeyM), true, true);
        assert!(again());
        struck(PhysicalKey::Code(KeyCode::KeyM), false, false);
        assert!(!again());
    }

    /// 俄文键盘上“ш”的位置就是 I；英文和方向键照旧。
    #[test]
    fn letters_of_other_boards_count_by_their_place() {
        struck(PhysicalKey::Code(KeyCode::KeyI), true, false);
        assert_eq!(plain("ш"), "i");
        assert_eq!(plain("Ш"), "I");
        assert_eq!(plain("c"), "c");
        let left = slint::SharedString::from(K::LeftArrow);
        assert_eq!(plain(&left), left.as_str());
        struck(PhysicalKey::Code(KeyCode::BracketLeft), true, false);
        assert_eq!(plain("х"), "[");
        struck(PhysicalKey::Code(KeyCode::F5), true, false);
        // 松开别的键不影响。
        struck(PhysicalKey::Code(KeyCode::KeyQ), false, false);
        assert_eq!(plain("я"), "я");
        let shown = Desk::Picture;
        struck(PhysicalKey::Code(KeyCode::KeyI), true, false);
        let act = key(shown, false, &plain("ι"), false, false, false);
        assert_eq!(act, Some(Act::Info));
    }

    #[test]
    fn one_key_one_meaning() {
        let keys = [K::F5, K::F11, K::Escape]
            .map(|k| char::from(k).to_string())
            .into_iter()
            .chain(["f", "F", "0", "1", "+", "-", "i", "c", "l", ",", "."].map(String::from));
        for key in keys {
            let first = super::key(Desk::Picture, false, &key, false, false, false);
            assert!(first.is_some(), "{key:?} 没有绑定");
            for d in DESKS {
                let a = super::key(d, false, &key, false, false, false);
                assert_eq!(a, first, "{key:?} {d:?}");
            }
        }
    }

    /// 走光标的键不碰换文件、翻屏的键。
    #[test]
    fn the_caret_leaves_the_other_keys_alone() {
        let press = |k: K, ctrl, shift| {
            let text = char::from(k).to_string();
            super::caret(&text, ctrl, false, shift)
        };
        assert_eq!(
            press(K::DownArrow, false, false),
            Some(Act::Walk(0, 1, false))
        );
        assert_eq!(
            press(K::RightArrow, false, true),
            Some(Act::Walk(1, 0, true))
        );
        assert_eq!(press(K::RightArrow, true, true), Some(Act::WalkWord(true)));
        assert_eq!(press(K::RightArrow, true, false), None);
        assert_eq!(press(K::PageDown, false, false), None);
        assert_eq!(press(K::Home, true, false), Some(Act::WalkEnd(true, false)));
        assert_eq!(super::caret("c", false, false, false), None);
        assert_eq!(super::caret(" ", false, false, false), None);
    }

    #[test]
    fn arrows_step_inside_the_content() {
        assert_eq!(k(Desk::Video, K::RightArrow), Some(Act::SeekForward));
        assert_eq!(k(Desk::Video, K::LeftArrow), Some(Act::SeekBack));
        assert_eq!(k(Desk::Paper, K::RightArrow), Some(Act::NextPage));
        assert_eq!(k(Desk::Slides, K::LeftArrow), Some(Act::PrevPage));
        assert_eq!(k(Desk::Table, K::DownArrow), Some(Act::Move(0, 1, false)));
        assert_eq!(k(Desk::Scan, K::RightArrow), Some(Act::NextPage));
        assert_eq!(k(Desk::Table, K::Home), Some(Act::RowEdge(true, false)));
    }

    /// 底下有标签的，换标签都是同一个键。
    #[test]
    fn ctrl_page_down_switches_tabs() {
        let key = char::from(K::PageDown).to_string();
        for d in DESKS {
            let a = super::key(d, false, &key, true, false, false);
            assert_eq!(a, Some(Act::NextTab));
        }
    }

    /// 上下键和滚轮做的是同一件事。
    #[test]
    fn up_and_down_do_what_the_wheel_does() {
        for d in DESKS {
            let act = k(d, K::DownArrow).unwrap();
            let same = match wheel(d, false, false) {
                Wheel::Zoom => act == Act::ZoomOut,
                Wheel::Volume => act == Act::VolumeDown,
                Wheel::Step => act == Act::NextPage,
                Wheel::Scroll => matches!(act, Act::LineDown | Act::Move(0, 1, _)),
            };
            assert!(same, "{d:?} {act:?}");
        }
    }

    /// 无论停在什么内容上，换文件、继续的键永远有效。
    #[test]
    fn never_stuck() {
        let right = char::from(K::RightArrow).to_string();
        for d in DESKS {
            for show in [false, true] {
                let a = super::key(d, show, &right, true, false, false);
                assert_eq!(a, Some(Act::NextFile));
                assert!(super::key(d, show, " ", false, false, false).is_some());
                let esc = char::from(K::Escape).to_string();
                let a = super::key(d, show, &esc, false, false, false);
                assert_eq!(a, Some(Act::Leave));
            }
        }
    }

    #[test]
    fn a_show_turns_with_fixed_keys() {
        let on = |k: K| in_show(&char::from(k).to_string(), false, false);
        assert_eq!(in_show(" ", false, false), Some(Act::NextPage));
        assert_eq!(on(K::PageDown), Some(Act::NextPage));
        assert_eq!(on(K::PageUp), Some(Act::PrevPage));
        assert_eq!(on(K::Escape), None);
        let right = char::from(K::RightArrow).to_string();
        assert_eq!(in_show(&right, true, false), None);
        assert_eq!(in_show("g", false, false), None);
        assert_eq!(in_show("B", false, false), Some(Act::Blank(false)));
        assert_eq!(in_show("w", false, false), Some(Act::Blank(true)));
        assert_eq!(in_show("b", true, false), None);
    }

    #[test]
    fn ctrl_wheel_always_zooms() {
        for d in DESKS {
            assert_eq!(wheel(d, false, true), Wheel::Zoom);
        }
        assert_eq!(wheel(Desk::Music, false, false), Wheel::Volume);
        assert_eq!(wheel(Desk::Slides, true, false), Wheel::Step);
    }
}
