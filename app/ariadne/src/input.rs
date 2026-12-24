//! 操作规则。整个程序的按键和滚轮只在这里决定，别处不许再判断按键。
//!
//! 原则：**一个动作只有一个意思。** 换文件、全屏、缩放、静音对所有内容都一样；
//! 只有“在内容里前后走”和滚轮随内容类别变化，而且只分三类，不看具体格式。

use slint::platform::Key as K;

/// 打开的内容属于哪一类。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Empty,
    /// 一张画面：图片、SVG、动图。
    Image,
    /// 多页文档：PDF、电子书。
    Pages,
    /// 有时间轴：视频、音频、MIDI。
    Timeline,
    /// 能推近看：三维模型、点云、分子、图纸、地图。
    Solid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    NextFile,
    PrevFile,
    NextPage,
    PrevPage,
    FirstPage,
    LastPage,
    SeekForward,
    SeekBack,
    PlayPause,
    Slower,
    Faster,
    Subtitles,
    NextVoice,
    Contents,
    VolumeUp,
    VolumeDown,
    Mute,
    Fullscreen,
    LeaveFullscreen,
    Fit,
    ActualSize,
    ZoomIn,
    ZoomOut,
    OpenDialog,
}

/// 按键对应的动作；`None` 表示不处理。
pub fn key(kind: Kind, text: &str, ctrl: bool, alt: bool) -> Option<Act> {
    let mut chars = text.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else {
        return None;
    };
    if alt {
        return None;
    }
    let is = |k: K| c == char::from(k);
    if ctrl {
        return match c.to_ascii_lowercase() {
            'o' => Some(Act::OpenDialog),
            _ if is(K::RightArrow) => Some(Act::NextFile),
            _ if is(K::LeftArrow) => Some(Act::PrevFile),
            _ => None,
        };
    }
    // 对所有内容都一样的。
    let same = match c.to_ascii_lowercase() {
        _ if is(K::PageDown) => Some(Act::NextFile),
        _ if is(K::PageUp) => Some(Act::PrevFile),
        _ if is(K::F11) => Some(Act::Fullscreen),
        _ if is(K::Escape) => Some(Act::LeaveFullscreen),
        'f' => Some(Act::Fullscreen),
        '0' => Some(Act::Fit),
        '1' => Some(Act::ActualSize),
        '+' | '=' => Some(Act::ZoomIn),
        '-' => Some(Act::ZoomOut),
        ' ' => Some(Act::PlayPause),
        'm' => Some(Act::Mute),
        '[' => Some(Act::Slower),
        ']' => Some(Act::Faster),
        'v' => Some(Act::Subtitles),
        'a' => Some(Act::NextVoice),
        'c' => Some(Act::Contents),
        _ if is(K::UpArrow) => Some(Act::VolumeUp),
        _ if is(K::DownArrow) => Some(Act::VolumeDown),
        _ => None,
    };
    if same.is_some() {
        return same;
    }
    if matches!(kind, Kind::Pages | Kind::Solid) {
        if is(K::Home) {
            return Some(Act::FirstPage);
        }
        if is(K::End) {
            return Some(Act::LastPage);
        }
    }
    // 左右键：在内容里前后走一步；一张图片没有“里面”，一步就是一个文件。
    let forward = if is(K::RightArrow) {
        true
    } else if is(K::LeftArrow) {
        false
    } else {
        return None;
    };
    Some(match (kind, forward) {
        (Kind::Timeline, true) => Act::SeekForward,
        (Kind::Timeline, false) => Act::SeekBack,
        // 模型也可能有几组数据，一组算一页；只有一页时就是换文件（见 `App::turn_page`）。
        (Kind::Pages | Kind::Solid, true) => Act::NextPage,
        (Kind::Pages | Kind::Solid, false) => Act::PrevPage,
        (_, true) => Act::NextFile,
        (_, false) => Act::PrevFile,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wheel {
    Zoom,
    Scroll,
    Volume,
}

/// 滚轮：图片和模型缩放，文档滚动，音视频调音量；按住 Ctrl 一律缩放。
pub fn wheel(kind: Kind, ctrl: bool) -> Wheel {
    match kind {
        _ if ctrl => Wheel::Zoom,
        Kind::Pages => Wheel::Scroll,
        Kind::Timeline => Wheel::Volume,
        Kind::Image | Kind::Solid | Kind::Empty => Wheel::Zoom,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: [Kind; 5] = [
        Kind::Empty,
        Kind::Image,
        Kind::Pages,
        Kind::Timeline,
        Kind::Solid,
    ];

    fn k(kind: Kind, key: K) -> Option<Act> {
        self::key(kind, &char::from(key).to_string(), false, false)
    }

    /// 除左右键外，同一个键对每一类内容都是同一个动作。
    #[test]
    fn one_key_one_meaning() {
        let keys = [
            K::PageDown,
            K::PageUp,
            K::F11,
            K::Escape,
            K::UpArrow,
            K::DownArrow,
        ]
        .map(|k| char::from(k).to_string())
        .into_iter()
        .chain(
            [
                "f", "F", "0", "1", "+", "-", " ", "m", "[", "]", "v", "a", "c",
            ]
            .map(String::from),
        );
        for key in keys {
            let first = super::key(Kind::Image, &key, false, false);
            assert!(first.is_some(), "{key:?} 没有绑定");
            for kind in KINDS {
                assert_eq!(
                    super::key(kind, &key, false, false),
                    first,
                    "{key:?} {kind:?}"
                );
            }
        }
    }

    #[test]
    fn arrows_step_inside_the_content() {
        assert_eq!(k(Kind::Image, K::RightArrow), Some(Act::NextFile));
        assert_eq!(k(Kind::Pages, K::RightArrow), Some(Act::NextPage));
        assert_eq!(k(Kind::Timeline, K::RightArrow), Some(Act::SeekForward));
        assert_eq!(k(Kind::Timeline, K::LeftArrow), Some(Act::SeekBack));
    }

    /// 无论停在什么内容上，换文件的键永远有效。
    #[test]
    fn never_stuck_on_a_file() {
        let right = char::from(K::RightArrow).to_string();
        for kind in KINDS {
            assert_eq!(k(kind, K::PageDown), Some(Act::NextFile));
            assert_eq!(super::key(kind, &right, true, false), Some(Act::NextFile));
        }
    }

    #[test]
    fn ctrl_wheel_always_zooms() {
        for kind in KINDS {
            assert_eq!(wheel(kind, true), Wheel::Zoom);
        }
        assert_eq!(wheel(Kind::Timeline, false), Wheel::Volume);
    }
}
