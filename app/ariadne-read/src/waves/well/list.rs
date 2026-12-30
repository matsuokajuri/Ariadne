//! 画不成曲线的一组数据（岩心、分层、射孔、试油）：一页页的表格。

use specular_core::CancelToken;
use specular_decode::Result;

use super::super::{INK, RULE, SOFT, Side, write};
use super::read::Group;
use super::{EDGE, line};
use crate::page::{Pages, Sheet};
use crate::typeset::{Look, setter};

const ROW: f32 = 17.0;
const HEAD: f32 = 62.0;
const LINES: usize = 50;
/// 一栏最宽多少。
const WIDEST: f32 = 230.0;

pub struct List {
    group: Group,
    wide: Vec<f32>,
}

impl List {
    pub fn new(group: Group) -> Option<List> {
        let look = Look::new(9.0);
        let width = |s: &str| setter().plain(s, &look).width;
        let wide: Vec<f32> = (0..group.curves.len())
            .map(|i| {
                let e = &group.curves[i];
                let head = width(&e.name).max(width(&e.unit));
                // 看前面一些行就够估出多宽。
                let rows = group.rows.iter().take(400);
                let longest = rows.filter_map(|r| r.get(i)).max_by_key(|s| s.len());
                (head.max(longest.map_or(0.0, |s| width(s))) + 14.0).min(WIDEST)
            })
            .collect();
        (!group.rows.is_empty()).then_some(List { group, wide })
    }
}

impl Pages for List {
    fn count(&self) -> u32 {
        self.group.rows.len().div_ceil(LINES) as u32
    }

    fn size(&self, n: u32) -> (f32, f32) {
        let left = self.group.rows.len() - n as usize * LINES;
        // 只有一页的，有几行就多高。
        let rows = if self.count() == 1 { left } else { LINES };
        let wide = self.wide.iter().sum::<f32>().max(320.0);
        (wide + EDGE * 2.0, HEAD + rows as f32 * ROW + EDGE * 2.0)
    }

    fn draw(&self, n: u32, _: &CancelToken) -> Result<Sheet> {
        let mut s = Sheet {
            size: self.size(n),
            back: [255, 255, 255, 255],
            marks: Vec::new(),
        };
        let bold = |size| Look {
            weight: 600.0,
            ..Look::new(size).color(INK)
        };
        let small = Look::new(8.0).color(SOFT);
        let plain = Look::new(9.0).color(INK);
        let right = EDGE + self.wide.iter().sum::<f32>();
        let title = title(&self.group.name);
        let room = s.size.0 - EDGE * 2.0;
        let at = (EDGE, EDGE + 12.0);
        write(&mut s, &title, &bold(11.0), at, Side::Left, room);
        let top = EDGE + HEAD;
        let mut x = EDGE;
        let from = n as usize * LINES;
        let rows = self.group.rows.iter().skip(from).take(LINES);
        for (i, wide) in self.wide.iter().enumerate() {
            let e = &self.group.curves[i];
            write(
                &mut s,
                &e.name,
                &bold(9.0),
                (x, top - 22.0),
                Side::Left,
                wide - 8.0,
            );
            write(
                &mut s,
                &e.unit,
                &small,
                (x, top - 9.0),
                Side::Left,
                wide - 8.0,
            );
            for (k, r) in rows.clone().enumerate() {
                let Some(t) = r.get(i) else { continue };
                let y = top + (k as f32 + 0.72) * ROW;
                write(&mut s, t, &plain, (x, y), Side::Left, wide - 8.0);
            }
            x += wide;
        }
        for k in 0..=rows.len() {
            let y = top + k as f32 * ROW;
            let color = if k == 0 { SOFT } else { RULE };
            s.marks.push(line(EDGE, y, right, y, 0.6, color));
        }
        Ok(s)
    }

    fn torn(&self) -> Vec<String> {
        let more = self.group.dropped;
        let told = || ariadne_lang::tf!("表格较长，其余 {n} 行未显示", n = more);
        (more > 0).then(told).into_iter().collect()
    }
}

/// 组名照文件里写的，下划线换成空格。
pub fn title(name: &str) -> String {
    let own = name.replace('_', " ");
    let mut all = String::new();
    for (i, w) in own.split_whitespace().enumerate() {
        if i > 0 {
            all.push(' ');
        }
        let (first, rest) = w.split_at(w.chars().next().map_or(0, char::len_utf8));
        all.push_str(first);
        all.push_str(&rest.to_lowercase());
    }
    all
}
