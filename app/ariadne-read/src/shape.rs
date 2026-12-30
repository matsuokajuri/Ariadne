//! 一份多页的文件该怎么摆出来看：一张张放映、一卷往下读、像书一样翻、像表格一样走格子。

use std::sync::Arc;

use specular_core::CancelToken;
use specular_decode::{Format, PageLabel, Session};

use crate::office::table::Table;
use crate::page::PageSession;
use crate::pixels::{MAX_SIDE, Rgba};
use crate::{is_paged, office, paper, slices};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// 一张画面，没有“页”。
    Whole,
    /// 一幅画的几个部分：图层、图标的几个尺寸、同一份数据里的几幅图。
    Parts,
    Slides,
    Paper,
    Book,
    /// 代码、日志：一行接一行，页和页之间没有缝。
    Text,
    Table,
    Font,
    /// 一层层的扫描。
    Scan,
}

pub fn shape(s: &dyn Session) -> Shape {
    if let Some(p) = own(s) {
        return p.shape();
    }
    if office::is_slides(s) {
        return Shape::Slides;
    }
    let format = s.info().format;
    if matches!(format, Format::Epub | Format::Mobi | Format::Fb2) {
        return Shape::Book;
    }
    if slices::is_stack(s) {
        return Shape::Scan;
    }
    if paper(s).is_some() {
        return Shape::Paper;
    }
    // 扫描成的文档，只有一页也是文档：可以查找、选字。
    if format == Format::Djvu {
        return Shape::Paper;
    }
    if s.page_count() < 2 {
        return Shape::Whole;
    }
    if !is_paged(s)
        || matches!(
            s.page_label(),
            Some(PageLabel::Slide(_) | PageLabel::Thermal { .. } | PageLabel::Stereo { .. })
        )
    {
        return Shape::Parts;
    }
    if s.medical().is_some() || s.science().is_some() {
        return Shape::Scan;
    }
    match format {
        // 扫描的文件也常存成这种。
        Format::Tiff => Shape::Paper,
        _ => Shape::Parts,
    }
}

fn own(s: &dyn Session) -> Option<&PageSession> {
    s.as_any()?.downcast_ref()
}

/// 横着的页面能不能当幻灯片放映：表格、波形、游戏地图这些自己画的不是一张张讲的。
pub fn presents(s: &dyn Session) -> bool {
    own(s).is_none()
}

/// 整份里有没有写过备注。
pub fn has_notes(s: &dyn Session) -> bool {
    office::has_notes(s)
}

/// 演讲者写在这一张下面的话。
pub fn notes(s: &dyn Session) -> Option<&str> {
    office::notes(s)
}

/// 这一页的原文，不用排版就能给的才给。
pub fn raw(s: &dyn Session) -> Option<String> {
    own(s)?.raw()
}

/// 文本文件一共几行；当成书看的没有。
pub fn lines(s: &dyn Session) -> Option<u64> {
    own(s)?.lines()
}

/// 文本文件的这一页从上到下各是第几行（从 0 起）；折行的一行有好几个。
pub fn rows(s: &dyn Session) -> Vec<u64> {
    own(s).map(PageSession::rows).unwrap_or_default()
}

/// 文本文件的第 `n` 行（从 0 起）在哪一页，占这一页从上到下的哪一截（0 到 1）。
pub fn line(s: &dyn Session, n: u64) -> Option<(u32, f32, f32)> {
    own(s)?.line(n)
}

/// 当表格看：不分页，要哪一块画哪一块。
pub fn table(s: &Arc<dyn Session>) -> Option<Arc<dyn Table>> {
    own(&**s)?.table()
}

/// 用正看的这个字体写一段字：`size` 点大，排在 `width` 点宽里，一点画 `k` 个像素。
/// 不是字体的返回 `None`。
pub fn write_with(
    s: &dyn Session,
    text: &str,
    size: f32,
    width: f32,
    k: f64,
    cancel: &CancelToken,
) -> Option<Rgba> {
    let page = own(s)?.write(text, size, width)?.finish();
    let side = |v: f64| ((v * k).ceil() as u32).clamp(1, MAX_SIDE);
    let (w, h) = (side(page.size.0), side(page.size.1));
    let request = specular_drawpage::RenderRequest {
        scale_x: k,
        scale_y: k,
        x: 0,
        y: 0,
        width: w,
        height: h,
    };
    let data = specular_drawpage::render(&page, request, &|| cancel.is_cancelled()).ok()?;
    Some(Rgba { w, h, data })
}
