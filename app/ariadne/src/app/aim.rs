//! 设置页里用键盘：停在哪一项上，方向键、空格和回车各做什么。

use slint::platform::Key as K;
use specular_video::eq;

use super::*;
use crate::settings::TABS;
use crate::{Opt, OptKind, Options as Page};

/// 左边那列分类，在界面里叫这个名字。
const TABS_ID: &str = "#tabs";

/// 键盘停在哪里。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Aim {
    /// 左边的分类。
    Tabs,
    /// 一项，和这一项里的第几个：一片格式里 0 是“全部启用”，往后是每一种；
    /// 均衡器里是第几段频率。
    Row(String, usize),
}

/// 往哪边走。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    Left,
    Right,
    Up,
    Down,
}

/// 一片格式里从第 `at` 个往一边走；走出去了是 `None`。`count` 种，一行 `across` 个。
fn among(at: usize, count: usize, across: usize, way: Way) -> Option<usize> {
    let across = across.max(1);
    match (way, at) {
        (Way::Up, 0) => None,
        (Way::Left, 0) => Some(0),
        (Way::Right | Way::Down, 0) => Some(1.min(count)),
        (Way::Left, _) => Some((at - 1).max(1)),
        (Way::Right, _) => Some((at + 1).min(count)),
        (Way::Up, _) => Some(at.saturating_sub(across)),
        (Way::Down, _) if at + across <= count => Some(at + across),
        // 下面还有一行，只是没有这么长。
        (Way::Down, _) if (at - 1) / across < (count - 1) / across => Some(count),
        (Way::Down, _) => None,
    }
}

impl App {
    /// 停得上去的每一项，从上到下。
    fn aims(&self) -> Vec<Opt> {
        let rows = self.options.shown.iter().flat_map(|(_, r)| r.iter());
        rows.filter(|o| o.can && !matches!(o.kind, OptKind::Said | OptKind::Sample))
            .collect()
    }

    /// 停到 `to` 上；`None` 是收起来，用鼠标了。
    pub(super) fn aim(&mut self, to: Option<Aim>) {
        self.options.aim = to;
        self.show_aim();
    }

    /// 屏幕阅读器自己停到了一项上，不是一步步走过来的。
    pub fn land(&mut self, id: &str, part: i32) {
        if id == TABS_ID {
            if part != self.options.tab() as i32 {
                self.pick_options(part);
            }
            return self.aim(Some(Aim::Tabs));
        }
        self.aim(Some(Aim::Row(id.to_owned(), part.max(0) as usize)));
    }

    /// 动了鼠标：不再标出键盘停在哪里。
    pub fn let_go(&mut self) {
        if self.options.aim.is_some() {
            self.aim(None);
        }
    }

    /// 从搜索框下来，停到第一项。
    pub fn aim_first(&mut self) {
        let first = self.aims().first().map(|o| Aim::Row(o.id.to_string(), 0));
        self.aim(first);
    }

    /// 把停着的地方告诉界面；这一项已经不在了就算了。
    pub(super) fn show_aim(&mut self) {
        let gone = match &self.options.aim {
            Some(Aim::Row(id, _)) => !self.aims().iter().any(|o| o.id == id.as_str()),
            _ => false,
        };
        if gone {
            self.options.aim = None;
        }
        let page = self.ui();
        let page = page.global::<Page>();
        let (id, part) = match &self.options.aim {
            None => ("", 0),
            Some(Aim::Tabs) => (TABS_ID, 0),
            Some(Aim::Row(id, part)) => (id.as_str(), *part as i32),
        };
        page.set_part(part);
        page.set_aim(id.into());
    }

    /// 分类现在看得到、点得着：没在搜索，也没点进哪一页。
    fn tabs_there(&self) -> bool {
        let page = self.ui();
        page.global::<Page>().get_query().is_empty() && !self.options.within()
    }

    /// 键盘停着时的一个键；不归这里管的返回 `false`。
    pub(super) fn aim_key(&mut self, text: &str, shift: bool) -> bool {
        let is = |k: K| text == char::from(k).to_string();
        let back = is(K::Backtab) || is(K::Tab) && shift;
        let tab = is(K::Tab) && !back;
        let Some(aim) = self.options.aim.clone() else {
            if !tab && !back {
                return false;
            }
            match self.tabs_there() {
                true => self.aim(Some(Aim::Tabs)),
                false => self.aim_first(),
            }
            return true;
        };
        let way = [
            (K::LeftArrow, Way::Left),
            (K::RightArrow, Way::Right),
            (K::UpArrow, Way::Up),
            (K::DownArrow, Way::Down),
        ];
        let way = way.into_iter().find(|(k, _)| is(*k)).map(|(_, w)| w);
        // 界面从右往左时，往左就是往后。
        let way = way.map(|w| match w {
            Way::Left if ariadne_lang::current().rtl => Way::Right,
            Way::Right if ariadne_lang::current().rtl => Way::Left,
            w => w,
        });
        let enter = is(K::Return) || is(K::Space);
        match aim {
            Aim::Tabs => {
                let now = self.options.tab() as i32;
                let last = TABS.len() as i32 - 1;
                let to = match way {
                    Some(Way::Up) => now - 1,
                    Some(Way::Down) => now + 1,
                    _ if is(K::Home) => 0,
                    _ if is(K::End) => last,
                    _ if tab || enter || way == Some(Way::Right) => {
                        self.aim_first();
                        return true;
                    }
                    _ if back => {
                        self.aim(None);
                        self.ui().invoke_search_options();
                        return true;
                    }
                    _ => return way.is_some(),
                };
                if (0..=last).contains(&to) && to != now {
                    self.pick_options(to);
                }
                true
            }
            Aim::Row(id, part) => {
                let rows = self.aims();
                let Some(i) = rows.iter().position(|o| o.id == id.as_str()) else {
                    self.options.aim = None;
                    return self.aim_key(text, shift);
                };
                if tab || back {
                    self.aim_beside(&rows, i, tab, true);
                } else if is(K::Home) || is(K::End) {
                    let end = if is(K::Home) { 0 } else { rows.len() - 1 };
                    self.aim(Some(Aim::Row(rows[end].id.to_string(), 0)));
                } else if let Some(w) = way {
                    self.aim_way(&rows, i, part, w);
                } else if enter {
                    self.aim_do(&rows[i], part);
                } else if is(K::Delete) || is(K::Backspace) {
                    self.aim_undo(&rows[i], part);
                } else {
                    return false;
                }
                true
            }
        }
    }

    /// 停到上一项或下一项。到头了：`round` 就绕到分类那边去，不然留在原处。
    fn aim_beside(&mut self, rows: &[Opt], i: usize, down: bool, round: bool) {
        let to = if down { i + 1 } else { i.wrapping_sub(1) };
        let to = match rows.get(to) {
            // 往上走进一片格式，先到最下面。
            Some(o) if o.kind == OptKind::Chips && !down && !round => {
                Aim::Row(o.id.to_string(), o.names.row_count())
            }
            Some(o) => Aim::Row(o.id.to_string(), 0),
            None if !round => return,
            None if self.tabs_there() => Aim::Tabs,
            None => {
                let end = if down { 0 } else { rows.len() - 1 };
                Aim::Row(rows[end].id.to_string(), 0)
            }
        };
        self.aim(Some(to));
    }

    fn aim_way(&mut self, rows: &[Opt], i: usize, part: usize, way: Way) {
        let o = &rows[i];
        let by = match way {
            Way::Left | Way::Up => -1,
            Way::Right | Way::Down => 1,
        };
        let flat = matches!(way, Way::Left | Way::Right);
        match o.kind {
            OptKind::Chips => {
                let page = self.ui();
                let across = page.global::<Page>().get_across().max(1) as usize;
                match among(part, o.names.row_count(), across, way) {
                    Some(to) => self.aim(Some(Aim::Row(o.id.to_string(), to))),
                    None => self.aim_beside(rows, i, way == Way::Down, false),
                }
            }
            // 几条竖着的：左右换一条，上下调它。
            OptKind::Bands if flat => {
                // 频率总是从左往右排。
                let by = if ariadne_lang::current().rtl { -by } else { by };
                let to = part.saturating_add_signed(by as isize);
                let to = to.min(eq::BANDS.len() - 1);
                self.aim(Some(Aim::Row(o.id.to_string(), to)));
            }
            OptKind::Bands => {
                let now = settings::now().bands.get(part).copied().unwrap_or(0.0);
                self.tune_band(part as i32, (now - by as f32 * 0.5) / eq::MAX_DB);
            }
            _ if !flat => self.aim_beside(rows, i, way == Way::Down, false),
            OptKind::Toggle if o.on != (by > 0) => self.set_option(&o.id, i32::from(by > 0)),
            OptKind::Pick | OptKind::Ink => {
                let count = match o.kind {
                    OptKind::Pick => o.names.row_count(),
                    _ => o.inks.row_count(),
                };
                let to = o.at + by;
                if (0..count as i32).contains(&to) {
                    self.set_option(&o.id, to);
                }
            }
            OptKind::Step => self.step_option(&o.id, by),
            OptKind::Enter if by > 0 => self.aim_do(o, part),
            _ => {}
        }
    }

    /// 空格和回车：和点一下一样。
    fn aim_do(&mut self, o: &Opt, part: usize) {
        match o.kind {
            OptKind::Toggle => self.set_option(&o.id, i32::from(!o.on)),
            OptKind::Pick if self.ui().global::<Page>().get_folded() != o.id => {
                self.set_option(&o.id, (o.at + 1) % o.names.row_count().max(1) as i32)
            }
            OptKind::Ink => self.set_option(&o.id, (o.at + 1) % o.inks.row_count().max(1) as i32),
            OptKind::List | OptKind::Pick => {
                let ui = self.ui();
                let page = ui.global::<Page>();
                page.set_pull(page.get_pull() + 1);
            }
            OptKind::Chips if part > 0 => self.set_option(&o.id, part as i32 - 1),
            OptKind::Step | OptKind::Bands | OptKind::Said | OptKind::Sample => {}
            OptKind::Enter => {
                self.press_option(&o.id);
                self.aim_first();
            }
            _ => self.press_option(&o.id),
        }
    }

    /// 删除键：回到默认。
    fn aim_undo(&mut self, o: &Opt, part: usize) {
        match o.kind {
            OptKind::Step => self.step_option(&o.id, 0),
            OptKind::Bands => self.tune_band(part as i32, 0.0),
            OptKind::Key | OptKind::File if o.moved => self.restore_option(&o.id),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrows_walk_the_formats_as_they_are_laid_out() {
        // 七种，一行三个：1 2 3 / 4 5 6 / 7
        let go = |at, way| among(at, 7, 3, way);
        assert_eq!(go(0, Way::Down), Some(1));
        assert_eq!(go(0, Way::Up), None);
        assert_eq!(go(2, Way::Down), Some(5));
        assert_eq!(go(5, Way::Down), Some(7));
        assert_eq!(go(4, Way::Down), Some(7));
        assert_eq!(go(7, Way::Down), None);
        assert_eq!(go(5, Way::Up), Some(2));
        assert_eq!(go(2, Way::Up), Some(0));
        assert_eq!(go(1, Way::Left), Some(1));
        assert_eq!(go(3, Way::Right), Some(4));
        assert_eq!(go(7, Way::Right), Some(7));
        assert_eq!(among(0, 0, 3, Way::Down), Some(0));
    }
}
