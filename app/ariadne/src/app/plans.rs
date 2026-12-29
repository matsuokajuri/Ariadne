//! 图纸和地图上找字、复制一段字、点链接。

use ariadne_read::links;
use ariadne_read::words::How;

use super::*;
use crate::Find;
use crate::plan::{self, Area, Plan, Word};

/// 一次最多亮这么多处，再多就是一片。
const LIT: usize = 400;
/// 去看找到的字时，至少放大到字有这么高（逻辑像素）。
const TALL: f32 = 16.0;

impl App {
    fn sheet(&self) -> Option<&sharp::Sheet> {
        self.item.as_ref()?.sheet.as_ref()
    }

    /// 这里面能不能找字。
    pub(super) fn has_plan(&self) -> bool {
        self.sheet().is_some()
    }

    pub(super) fn find_in_plan(&mut self, text: &str, how: How) {
        let wake = self.waker();
        let Some(i) = &self.item else { return };
        let Some(sheet) = &i.sheet else { return };
        let p = (self.plan).get_or_insert_with(|| Plan::new(i.pages.max(1), wake));
        p.find(text, how, sheet, i.page);
    }

    pub(super) fn step_in_plan(&mut self, forward: bool) -> Option<bool> {
        let round = self.plan.as_mut()?.step(forward)?;
        self.see_spot();
        Some(round)
    }

    /// 后台找到了一些。
    pub(super) fn take_plan(&mut self) {
        let Some(p) = &mut self.plan else { return };
        if p.take() {
            self.see_spot();
        }
        self.show_found();
        self.show_spots();
    }

    /// 图层开关过：看得见的字不一样了，重新找。
    pub(super) fn find_again(&mut self) {
        let ui = self.ui();
        if self.plan.is_some() && ui.global::<Find>().get_open() {
            let text = ui.global::<Find>().get_text();
            self.find_typed(&text);
        }
    }

    /// 把停着的那一处摆到眼前；在别的一张上的，先翻过去，到了再摆。
    pub(super) fn see_spot(&mut self) {
        let Some((page, area)) = self.plan.as_ref().and_then(Plan::stop) else {
            return;
        };
        let Some(i) = &self.item else { return };
        if i.page != page {
            if let Some(p) = &mut self.plan {
                p.due = true;
            }
            return self.go_page(page);
        }
        let s = self.space();
        // 右上角有查找框压着。
        let bar = 64.0;
        self.view.show(area.map(|v| v as f32), TALL, bar, s);
        self.slide.stop();
        self.layout();
    }

    /// 翻到了找到字的那一张。
    pub(super) fn arrive_spot(&mut self) {
        if self
            .plan
            .as_mut()
            .is_some_and(|p| std::mem::take(&mut p.due))
        {
            self.see_spot();
        }
    }

    /// 找到的都亮起来，停着的那一处更亮。
    pub(super) fn show_spots(&self) {
        let ui = self.ui();
        let side = ui.global::<Side>();
        let (Some(p), Some(i)) = (&self.plan, &self.item) else {
            if side.get_spots().row_count() + side.get_spot_now().row_count() > 0 {
                side.set_spots(ModelRc::default());
                side.set_spot_now(ModelRc::default());
            }
            return;
        };
        let s = self.space();
        let r = self.view.rect(s);
        let leaf = |a: Area| {
            let [x0, y0, x1, y1] = a.map(|v| v as f32);
            let (w, h) = (((x1 - x0) * r.w).max(6.0), ((y1 - y0) * r.h).max(6.0));
            let (x, y) = (r.x + (x0 + x1) / 2.0 * r.w, r.y + (y0 + y1) / 2.0 * r.h);
            let (x, y) = (x - w / 2.0, y - h / 2.0);
            let shown = x < s.win.0 && y < s.win.1 && x + w > 0.0 && y + h > 0.0;
            crate::Leaf { x, y, w, h, shown }
        };
        let now = p.stop().filter(|(page, _)| *page == i.page).map(|(_, a)| a);
        let rest = p.on(i.page).filter(|a| Some(*a) != now).map(leaf);
        let rest = rest.filter(|l| l.shown).take(LIT);
        side.set_spots(ModelRc::new(VecModel::from_iter(rest)));
        side.set_spot_now(ModelRc::new(VecModel::from_iter(now.map(leaf))));
    }

    /// 窗口里的一点是画面的几分之几处。
    fn within(&self, at: (f32, f32)) -> (f64, f64) {
        let r = self.view.rect(self.space());
        let part = |v: f32, from: f32, long: f32| f64::from((v - from) / long.max(1.0));
        (part(at.0, r.x, r.w), part(at.1, r.y, r.h))
    }

    /// 指着的链接。
    pub(super) fn plan_link(&self, at: (f32, f32)) -> Option<String> {
        let all = self.sheet()?.links();
        if all.is_empty() {
            return None;
        }
        Some(plan::at(all.to_vec(), self.within(at))?.text)
    }

    /// 点在链接上就打开它。
    pub(super) fn click_plan(&mut self, at: (f32, f32)) {
        let Some(to) = self.plan_link(at) else { return };
        if let Some(n) = other_sheet(&to) {
            let last = self.item.as_ref().map_or(1, |i| i.pages).max(1);
            return self.go_page(n.clamp(1, last) - 1);
        }
        self.visit_web(&to);
    }

    /// 右键点着的字和链接。
    pub(super) fn plan_menu(&self, at: (f32, f32)) {
        let ui = self.ui();
        let f = ui.global::<Find>();
        let word = self.sheet().and_then(|s| {
            let page = self.item.as_ref()?.page;
            plan::at(s.words(page), self.within(at))
        });
        let text = word.map(|w: Word| w.text).unwrap_or_default();
        f.set_menu_word(text.trim().into());
        f.set_menu_link(self.plan_link(at).unwrap_or_default().into());
    }

    /// 指着链接时，底下写它去哪儿，光标变成手。
    pub(super) fn hover_plan(&self, at: (f32, f32)) -> Option<String> {
        let to = self.plan_link(at);
        self.ui().global::<Side>().set_pointing(to.is_some());
        to.map(|a| match other_sheet(&a) {
            Some(n) => tf!("第 {n} 页", n),
            None => links::shown(&a).into_owned(),
        })
    }
}

/// 发布出来的图纸里，指向另一张的写着第几张：`?docType=ePlot&page=2`。
fn other_sheet(to: &str) -> Option<u32> {
    let own = to.starts_with('?') || to.contains("docType=");
    let mut parts = to.split(['?', '&']).filter(|_| own);
    let n = parts.find_map(|p| p.strip_prefix("page="))?;
    n.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_to_another_sheet() {
        assert_eq!(other_sheet("?docType=ePlot&page=2"), Some(2));
        assert_eq!(other_sheet("?page=3"), Some(3));
        assert_eq!(other_sheet("https://example.com/?page=3"), None);
        assert_eq!(other_sheet("?docType=ePlot"), None);
    }
}
