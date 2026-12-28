//! 打开的是哪一类内容，就用哪一类的版式和工具。

use ariadne_read::Shape;
use specular_decode::{Format, Session};

use crate::Desk;

/// 静止的内容按“该怎么看”分；三维、图纸、音视频在打开时另外认。
pub fn of(s: &dyn Session) -> Desk {
    if s.info().format == Format::Swf && ariadne_read::flash::ready() {
        return Desk::Flash;
    }
    match ariadne_read::shape(s) {
        Shape::Slides => Desk::Slides,
        Shape::Paper => Desk::Paper,
        Shape::Book => Desk::Book,
        Shape::Text => Desk::Text,
        Shape::Table => Desk::Table,
        Shape::Font => Desk::Font,
        Shape::Scan => Desk::Scan,
        // 单张的 X 光片也是黑底、能调明暗。
        Shape::Whole if s.medical().is_some() => Desk::Scan,
        Shape::Whole | Shape::Parts if s.geo().is_some() => Desk::Map,
        Shape::Whole | Shape::Parts => Desk::Picture,
    }
}

/// 一页页往下读的。
pub fn reads(d: Desk) -> bool {
    matches!(
        d,
        Desk::Slides | Desk::Paper | Desk::Book | Desk::Text | Desk::Font
    )
}

/// 有时间轴的。
pub fn plays(d: Desk) -> bool {
    matches!(d, Desk::Video | Desk::Music | Desk::Midi)
}

/// 放得起来的：有时间轴的，还有 Flash 动画。
pub fn moves(d: Desk) -> bool {
    plays(d) || d == Desk::Flash
}

/// 记在 `state.json` 里的名字，不能改。
pub fn name(d: Desk) -> &'static str {
    match d {
        Desk::Empty => "empty",
        Desk::Picture => "picture",
        Desk::Slides => "slides",
        Desk::Paper => "paper",
        Desk::Book => "book",
        Desk::Text => "text",
        Desk::Table => "table",
        Desk::Font => "font",
        Desk::Model => "model",
        Desk::Drawing => "drawing",
        Desk::Map => "map",
        Desk::Scan => "scan",
        Desk::Video => "video",
        Desk::Music => "music",
        Desk::Midi => "midi",
        Desk::Flash => "flash",
    }
}

/// 右边自己的面板是哪一种（见 `types.slint` 里的 `Side.panel`）；0 是没有。
pub fn panel(d: Desk) -> i32 {
    match d {
        Desk::Model | Desk::Drawing | Desk::Map | Desk::Midi => 2,
        Desk::Picture => 3,
        Desk::Scan => 4,
        _ => 0,
    }
}
