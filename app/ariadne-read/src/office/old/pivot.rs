//! .xls 里的数据透视表：只要它的结构和样式名，写成新版本的样子，画的时候照着套。

use std::fmt::Write as _;

use super::xlsb::area;
use super::{i16_at, u8_at, u16_at};
use crate::office::xml::escape;

/// 一张表上的透视表，按出现的次序。
#[derive(Default)]
pub struct Pivots {
    all: Vec<Pivot>,
}

#[derive(Default)]
struct Pivot {
    /// 开头的标签，带着位置。
    head: String,
    /// 行、列各有几个字段，各有几行几列。
    fields: [usize; 2],
    lines: [usize; 2],
    /// 第几条行（列）字段、行（列）的内容。
    used: [String; 2],
    items: [String; 2],
    /// 每个字段：是不是大纲形式、是不是挤在一列里、每项后面空不空一行。
    shapes: Vec<(bool, bool, bool)>,
    /// 正在说第几个字段。
    now: usize,
    pages: usize,
    /// 几行、几组，是不是先横着排。
    page: (u16, u16, bool),
    /// 整张表的：大纲、挤在一列、有没有展开按钮。
    whole: (bool, bool, bool),
    style: String,
}

impl Pivots {
    pub fn learn(&mut self, id: u16, d: &[u8]) -> Option<()> {
        if id == 0xB0 {
            let n = |i: usize| u16_at(d, i).map(u32::from);
            let (r0, r1, c0, c1) = (n(0)?, n(2)?, n(4)?, n(6)?);
            let (head, data, label) = (n(8)?, n(10)?, n(12)?);
            self.all.push(Pivot {
                head: format!(
                    "ref=\"{}\" firstHeaderRow=\"{}\" firstDataRow=\"{}\" firstDataCol=\"{}\"",
                    area([r0, r1, c0, c1]),
                    head.checked_sub(r0)?,
                    data.checked_sub(r0)?,
                    label.checked_sub(c0)?
                ),
                fields: [n(24)? as usize, n(26)? as usize],
                lines: [n(32)? as usize, n(34)? as usize],
                whole: (false, false, true),
                ..Pivot::default()
            });
            return Some(());
        }
        let p = self.all.last_mut()?;
        match id {
            // 每个字段的补充说明。
            0x100 => {
                let f = u8_at(d, 2)?;
                p.shapes.push((f & 0x20 != 0, false, f & 0x40 != 0));
            }
            // 行字段，再是列字段。
            0xB4 => {
                let k = usize::from(!p.used[0].is_empty() || p.fields[0] == 0);
                for i in 0..d.len() / 2 {
                    let _ = write!(p.used[k], "<field x=\"{}\"/>", i16_at(d, i * 2)?);
                }
            }
            // 每一行，再是每一列。
            0xB5 => {
                let k = usize::from(!p.items[0].is_empty() || p.lines[0] == 0);
                let one = 8 + 2 * p.fields[k];
                for e in d.chunks_exact(one) {
                    let (same, kind, n) = (u16_at(e, 0)?, u16_at(e, 2)? & 0x7FFF, u16_at(e, 4)?);
                    let kind = match kind {
                        0 => "data",
                        13 => "grand",
                        14 => "blank",
                        _ => "default",
                    };
                    let _ = write!(p.items[k], "<i t=\"{kind}\" r=\"{same}\">");
                    for _ in 0..n.saturating_sub(same).min(256) {
                        p.items[k] += "<x/>";
                    }
                    p.items[k] += "</i>";
                }
            }
            0xB6 => p.pages = d.len() / 6,
            0xF1 => p.page = (u16_at(d, 10)?, u16_at(d, 12)?, u8_at(d, 14)? & 1 != 0),
            // 2007 起补的：整张表的、每个字段的、样式。
            0x864 => match (u8_at(d, 4)?, u8_at(d, 5)?) {
                (0, 0x19) => {
                    let f = u8_at(d, 6)?;
                    p.whole = (f & 4 != 0, f & 8 != 0, u8_at(d, 8)? & 0x10 == 0);
                }
                (0, 0x1E) => {
                    let (f, n) = (u16_at(d, 12)?, usize::from(u16_at(d, 14)?));
                    let name = super::wide(d.get(16..16 + n * 2)?);
                    let on = |i: u16| f >> i & 1;
                    p.style = format!(
                        "<pivotTableStyleInfo name=\"{}\" showLastColumn=\"{}\" showRowStripes=\"{}\" \
                         showColStripes=\"{}\" showRowHeaders=\"{}\" showColHeaders=\"{}\"/>",
                        escape(&name),
                        on(1),
                        on(2),
                        on(3),
                        on(4),
                        on(5)
                    );
                }
                (0x17, 0) => p.now += 1,
                (0x17, 0x19) => {
                    let f = u8_at(d, 6)?;
                    p.shapes.get_mut(p.now.checked_sub(1)?)?.1 = f & 8 != 0;
                }
                _ => {}
            },
            _ => {}
        }
        Some(())
    }

    /// 有样式的那些。老版本自己存的没有样式，样子都写在格子里。
    pub fn finish(self) -> impl Iterator<Item = String> {
        self.all
            .into_iter()
            .filter(|p| !p.style.is_empty())
            .map(|p| {
                let on = u8::from;
                let mut out = format!(
                    "<pivotTableDefinition outlineData=\"{}\" compactData=\"{}\" showDrill=\"{}\" pageOverThenDown=\"{}\">\
                     <location {} rowPageCount=\"{}\" colPageCount=\"{}\"/><pivotFields>",
                    on(p.whole.0),
                    on(p.whole.1),
                    on(p.whole.2),
                    on(p.page.2),
                    p.head,
                    p.page.0,
                    p.page.1
                );
                for (outline, compact, blank) in p.shapes {
                    let _ = write!(
                        out,
                        "<pivotField outline=\"{}\" compact=\"{}\" insertBlankRow=\"{}\"/>",
                        on(outline),
                        on(compact),
                        on(blank)
                    );
                }
                let [rows, cols] = p.used;
                let [down, across] = p.items;
                let _ = write!(
                    out,
                    "</pivotFields><rowFields>{rows}</rowFields><rowItems>{down}</rowItems>\
                     <colFields>{cols}</colFields><colItems>{across}</colItems><pageFields>{}</pageFields>{}</pivotTableDefinition>",
                    "<pageField/>".repeat(p.pages),
                    p.style
                );
                out
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_compact_table() {
        let words = |v: &[u16]| v.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>();
        let mut p = Pivots::default();
        // B4:I21，一个行字段。
        let mut view = vec![3, 20, 1, 8, 4, 6, 2, 0, 0, 0, 0, 0, 1, 0, 0, 0, 2, 0];
        view.resize(22, 0);
        p.learn(0xB0, &words(&view));
        p.learn(0x100, &[0x1E, 0x14, 0xA0, 0x0A]);
        p.learn(0xB4, &words(&[0]));
        p.learn(0xB5, &words(&[0, 0, 1, 0, 0, 0, 13, 1, 0, 0]));
        p.learn(0x864, &[0x64, 8, 0, 0, 0x17, 0, 1, 0]);
        p.learn(0x864, &[0x64, 8, 0, 0, 0x17, 0x19, 0x28, 0]);
        // 没有样式的不用管。
        let mut style = vec![0x64, 8, 0, 0, 0, 0x1E, 0, 0, 0, 0, 0, 0, 0x32, 0, 1, 0];
        style.extend(words(&[0x7532]));
        p.learn(0x864, &style);
        p.learn(0xB0, &words(&view));
        let all: Vec<String> = p.finish().collect();
        assert_eq!(all.len(), 1);
        let x = &all[0];
        for want in [
            "ref=\"B4:I21\"",
            "firstDataRow=\"3\"",
            "firstDataCol=\"1\"",
            "outline=\"1\" compact=\"1\" insertBlankRow=\"0\"",
            "<i t=\"grand\" r=\"0\">",
            "name=\"甲\"",
        ] {
            assert!(x.contains(want), "{want}\n{x}");
        }
        assert!(crate::office::xml::parse(x).is_some());
    }
}
