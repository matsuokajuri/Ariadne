//! Publisher 出版物：每页的形状和文字换成网页，文字怎样接着流到下一个文本框由脚本排。

use std::sync::Arc;

use specular_core::Source;
use specular_decode::{DecodeError, Result, Session};
use specular_publisher::{FLOW, Missing, sniff};

use super::sheaf::{Lacks, Press, Sheaf, Sheet};

/// 不是 Publisher 的文件返回 `None`：公钥也常叫作 `.pub`。
pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    sniff(source.bytes()).then(|| {
        let press = Press::start();
        let all = specular_publisher::open(source.bytes())
            .map_err(|e| DecodeError::Malformed(e.to_string()))?;
        let script = format!("{FLOW}\nconst flow = () => pubFlow();");
        let one = all.pages.len() == 1;
        let sheets = all.pages.into_iter().enumerate().map(|(i, p)| Sheet {
            title: match p.name.trim() {
                "" if one => String::new(),
                "" => tf!("第 {n} 页", n = i + 1),
                name => name.to_owned(),
            },
            depth: 0,
            over: Vec::new(),
            html: p.html,
            size: p.size,
        });
        let sheaf = Sheaf {
            sheets: sheets.collect(),
            pictures: all.pictures.iter().map(|p| p.data.as_slice()).collect(),
            css: &all.css,
            script: &script,
            grow: false,
        };
        press.bind(source, sheaf, lacks(&all.missing, all.truncated))
    })
}

fn lacks(m: &Missing, truncated: bool) -> Lacks {
    let mut told = Vec::new();
    if truncated {
        told.push(t!("文件不完整，末尾数据缺失").to_owned());
    }
    if m.stories > 0 {
        told.push(tf!("{n} 个文本框的内容无法读取", n = m.stories));
    }
    if m.objects > 0 {
        told.push(tf!("{n} 个嵌入对象未显示", n = m.objects));
    }
    let rough = m.border_art
        + m.cell_formats
        + m.effects
        + m.fields
        + m.fills
        + m.paragraphs
        + m.shapes
        + m.tabs
        + m.word_art
        + m.wraps;
    if rough > 0 {
        told.push(tf!("{n} 处格式以近似效果显示", n = rough));
    }
    if m.fonts > 0 {
        told.push(tf!("{n} 种嵌入字体未使用，以系统字体代替", n = m.fonts));
    }
    Lacks {
        pictures: m.pictures as usize,
        told,
        over: Some(|n| tf!("{n} 篇文字超出文本框，超出部分未显示", n = n)),
    }
}
