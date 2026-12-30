//! ChemDraw 的化学结构图：XML 的 `.cdxml` 和二进制的 `.cdx`。二进制的先换成同一棵树，再一起画。

mod cdx;
mod draw;

pub(crate) use draw::greek;

use std::path::Path;
use std::sync::Arc;

use ariadne_lang::t;
use specular_core::Source;
use specular_decode::{Format, Result, Session};

use crate::office::xml::parse;

/// `None`：不是 ChemDraw 的。
pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let b = source.bytes();
    let root = if cdx::sniff(b) {
        match cdx::read(b) {
            Some(r) => r,
            None => return Some(Err(crate::broken())),
        }
    } else {
        let text = crate::plain::source_file(source, false).ok()?;
        parse(&text.head_text(usize::MAX)).filter(|r| r.is("CDXML"))?
    };
    let art = draw::draw(&root);
    let Some(svg) = art.svg else {
        return Some(Err(crate::told(t!("文件中没有可显示的图形"))));
    };
    let name = Path::new(source.path()).with_extension("svg");
    let made = Arc::new(Source::from_vec(name, svg.into_bytes()));
    if art.lost {
        crate::remarks::put(&made, vec![t!("部分图形未显示").to_owned()]);
    }
    Some(crate::registry().open_as(made, Format::Svg))
}

#[cfg(test)]
mod tests;
