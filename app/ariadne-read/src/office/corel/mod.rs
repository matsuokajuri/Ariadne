//! CorelDRAW 的图（`.cdr`、`.cdt`）和 CMX。
//!
//! 格式没有公开，这里照开源的 libcdr 弄清楚的写法读。每一页换成 PDF 的画法：曲线、文字都是矢量的，
//! 放大不糊，也能查找和复制。读不出图形的，还是显示文件里带着的预览图。

mod chunks;
mod cmx;
mod draw;
mod paint;
mod shapes;
mod tree;
mod words;

use std::sync::Arc;

use specular_core::Source;
use specular_decode::{Format, Result, Session};

use chunks::{Held, Walk};
use draw::Press;
use tree::Doc;

/// `None`：不是，或者读不出图形。
pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let (doc, maker) = read(source.bytes())?;
    let mut things = 0usize;
    for n in doc.pages.iter().flat_map(|p| &p.body) {
        n.walk(&mut |_| things += 1);
    }
    if things == 0 {
        return None;
    }
    let mut press = Press::new();
    let spots = press.pages(&doc);
    let lost = &press.missing;
    let own = &doc.missing;
    let mut told = Vec::new();
    let clips = own.clips + lost.clips;
    if clips > 0 {
        told.push(tf!("{n} 处图框精确剪裁的内容未显示", n = clips));
    }
    let words = own.words + lost.words;
    if words > 0 {
        told.push(tf!("{n} 段文字未显示", n = words));
    }
    let embedded = own.embedded + lost.embedded;
    if embedded > 0 {
        told.push(tf!("{n} 个嵌入对象未显示", n = embedded));
    }
    let others = own.others + lost.others;
    if others > 0 {
        told.push(tf!("{n} 个图形未显示", n = others));
    }
    if spots > 0 {
        told.push(tf!("{n} 种专色没有颜色数据，以灰色显示", n = spots));
    }
    told.push(t!("文字排版和部分填充为近似效果").to_owned());
    let pdf = press.leaves.finish(&maker, "");
    let made = Arc::new(Source::from_vec(source.path().with_extension("pdf"), pdf));
    crate::remarks::put(&made, told);
    Some(crate::registry().open_as(made, Format::Pdf))
}

/// 读出来的内容，和做它的软件。
fn read(b: &[u8]) -> Option<(Doc, String)> {
    let held = Held::open(b)?;
    if held.kind()?[1].eq_ignore_ascii_case(&b'M') {
        return Some((cmx::read(&held.main)?, "Corel CMX".to_owned()));
    }
    let mut doc = Doc::new(300);
    Walk::new(&held).run(&mut doc);
    doc.settle();
    let maker = maker(doc.version);
    Some((doc, maker))
}

fn maker(version: u16) -> String {
    let n = version / 100;
    let name = match n {
        13..=18 => format!("X{}", n - 10),
        19.. => (u32::from(n) + 1998).to_string(),
        _ => n.to_string(),
    };
    format!("CorelDRAW {name}")
}

#[cfg(test)]
mod tests;
