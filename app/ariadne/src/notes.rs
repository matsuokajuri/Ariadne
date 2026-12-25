//! 批注和修订：左边那一栏里的一条条，页面上的记号，鼠标停上去时说的话。

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use ariadne_read::words::{self, Area};
use slint::{Color, ComponentHandle, ModelRc, VecModel};
use specular_core::CancelToken;
use specular_decode::remark::{Mark, Remark, Verdict};

use crate::numbers::Numbers;
use crate::slots::sync;
use crate::strip::Placed;
use crate::words::Texts;
use crate::{AppWindow, Leaf, NoteRow, NoteSpot, Remarks as Board};

/// 没有占着字的批注，页面上放这么大一个小图标（逻辑像素）。
const PIN: f32 = 20.0;
/// 离这么近也算停在上面。
const NEAR: f32 = 2.0;
/// 从页面上取的原文，最多这么多个字。
const QUOTE: usize = 200;

/// 给第几条补上它说的是哪些字。
pub type Quotes = Vec<(usize, Arc<str>)>;

/// 露着的一处：第几条，在窗口里的哪几块，是不是一个小图标。
struct Seen {
    at: usize,
    boxes: Vec<Leaf>,
    pin: bool,
}

pub struct Notes {
    all: Vec<Remark>,
    /// 页面上自己画着（PDF），不用再画记号。
    drawn: bool,
    /// 有改动的文档：改动是不是在页面上标出来了。
    changes: Option<bool>,
    /// 每一页上有哪几条。
    pages: HashMap<u32, Vec<usize>>,
    /// 在栏里点了哪一条。
    at: Option<usize>,
    /// 鼠标停在哪一条上，那时页面是怎么摆的。
    over: Option<(usize, Vec<Placed>)>,
    numbers: Numbers,
    rows: Rc<VecModel<NoteRow>>,
    spots: Rc<VecModel<NoteSpot>>,
    said: Rc<VecModel<NoteRow>>,
}

impl Notes {
    pub fn new(
        ui: &AppWindow,
        all: &[Remark],
        numbers: &Numbers,
        drawn: bool,
        changes: Option<bool>,
    ) -> Notes {
        let mut pages: HashMap<u32, Vec<usize>> = HashMap::new();
        for (i, r) in all.iter().enumerate() {
            if let Some(p) = r.page.filter(|_| r.depth == 0 && !r.areas.is_empty()) {
                pages.entry(p).or_default().push(i);
            }
        }
        let n = Notes {
            all: all.to_vec(),
            drawn,
            changes,
            pages,
            at: None,
            over: None,
            rows: Rc::default(),
            numbers: numbers.clone(),
            spots: Rc::default(),
            said: Rc::default(),
        };
        n.fill();
        let b = ui.global::<Board>();
        b.set_rows(ModelRc::from(Rc::clone(&n.rows)));
        b.set_spots(ModelRc::from(Rc::clone(&n.spots)));
        b.set_said(ModelRc::from(Rc::clone(&n.said)));
        b.set_at(-1);
        b.set_changes(changes.map_or(0, |on| 1 + i32::from(on)));
        n
    }

    /// 栏里有没有东西可看。
    pub fn any(&self) -> bool {
        !self.all.is_empty() || self.changes.is_some()
    }

    /// PDF 的荧光笔、下划线只说了画在哪儿，画的是哪些字要从页面上找。
    pub fn unquoted(&self) -> Vec<(usize, u32, Vec<Area>)> {
        let wants = |m: Mark| {
            matches!(
                m,
                Mark::Highlight | Mark::Underline | Mark::StrikeOut | Mark::Replace
            )
        };
        let list = self.all.iter().enumerate();
        list.filter(|(_, r)| wants(r.mark) && r.quote.is_empty() && !r.areas.is_empty())
            .filter_map(|(i, r)| Some((i, r.page?, r.areas.clone())))
            .collect()
    }

    pub fn quoted(&mut self, quotes: Quotes) {
        for (i, q) in quotes {
            if let Some(r) = self.all.get_mut(i) {
                r.quote = q;
            }
        }
        self.fill();
    }

    fn fill(&self) {
        let row = |r| row(r, &self.numbers);
        sync(&self.rows, self.all.iter().map(row).collect());
    }

    /// 一条批注连同它的回复。
    fn thread(&self, i: usize) -> Range<usize> {
        let rest = self.all[i + 1..].iter();
        i..i + 1 + rest.take_while(|r| r.depth > 0).count()
    }

    /// 点了第 `i` 条：去哪一页的哪一块。回复去它回的那一条那儿。
    pub fn pick(&mut self, ui: &AppWindow, i: usize) -> Option<(u32, Option<Area>)> {
        let own = (0..=i).rev().find(|k| self.all[*k].depth == 0)?;
        self.at = Some(own);
        ui.global::<Board>().set_at(i as i32);
        let r = &self.all[own];
        Some((r.page?, r.areas.first().copied()))
    }

    /// 在页面上点了一下：点着一条，栏里就停在那一条；点在别处，刚才停着的就算看过了。
    pub fn click(&mut self, ui: &AppWindow, seen: &[Placed], at: (f32, f32)) -> bool {
        let new = self.under(seen, at);
        if new == self.at {
            return false;
        }
        self.at = new;
        let b = ui.global::<Board>();
        b.set_at(new.map_or(-1, |i| i as i32));
        true
    }

    /// 要复制的字：原文、说的话和回复，一人一行。
    pub fn copy(&self, i: usize) -> Option<String> {
        let own = (0..=i).rev().find(|k| self.all[*k].depth == 0)?;
        let mut s = String::new();
        for r in &self.all[self.thread(own)] {
            let who = [&*r.author, kind(r.mark), &*r.date];
            let head: Vec<_> = who.into_iter().filter(|w| !w.is_empty()).collect();
            s += &"\t".repeat(r.depth as usize);
            let mut line = head.join(" ");
            if !r.quote.is_empty() {
                line += &tf!("“{quote}”", quote = r.quote);
            }
            if !r.text.is_empty() {
                line = ariadne_lang::pair(&line, &r.text);
            }
            s += &line;
            s.push('\n');
        }
        s.pop();
        Some(s)
    }

    /// 这一条在页面上有没有自己的记号，鼠标停上去有没有话说。
    fn shown(&self, r: &Remark) -> bool {
        !r.mark.is_change() || self.changes == Some(true)
    }

    /// 露着的这几页上有哪几处。
    fn seen(&self, seen: &[Placed]) -> Vec<Seen> {
        let mut out: Vec<Seen> = Vec::new();
        for p in seen {
            for &i in self.pages.get(&p.page).into_iter().flatten() {
                let r = &self.all[i];
                let place = |a: &Area| Leaf {
                    x: p.x + a[0] * p.w,
                    y: p.y + a[1] * p.h,
                    w: (a[2] - a[0]) * p.w,
                    h: (a[3] - a[1]) * p.h,
                    shown: true,
                };
                let mut boxes: Vec<Leaf> = r.areas.iter().map(place).collect();
                let pin = !self.drawn && !r.mark.is_change() && boxes.iter().all(|b| b.w < 1.0);
                if pin {
                    let b = &mut boxes[0];
                    // 有高度的是两个字中间的一点，图标放在它上面，不压着字。
                    b.y = if b.h > 0.0 { b.y - PIN } else { b.y };
                    b.x = b.x.clamp(p.x, (p.x + p.w - PIN).max(p.x));
                    b.y = b.y.clamp(p.y, (p.y + p.h - PIN).max(p.y));
                    (b.w, b.h) = (PIN, PIN);
                    // 同一处有好几条的，一个挨一个排开。
                    while let Some(o) = out.iter().filter(|o| o.pin).find(|o| {
                        let o = &o.boxes[0];
                        (o.x - b.x).abs() < PIN && (o.y - b.y).abs() < PIN
                    }) {
                        b.x = o.boxes[0].x + PIN + 2.0;
                    }
                    boxes.truncate(1);
                }
                out.push(Seen { at: i, boxes, pin });
            }
        }
        out
    }

    /// 鼠标下面是哪一条；几条叠着的，认最小的。
    fn under(&self, seen: &[Placed], at: (f32, f32)) -> Option<usize> {
        let inside = |b: &Leaf| {
            (b.x - NEAR..=b.x + b.w + NEAR).contains(&at.0)
                && (b.y - NEAR..=b.y + b.h + NEAR).contains(&at.1)
        };
        let size = |s: &Seen| s.boxes.iter().map(|b| b.w * b.h).sum::<f32>();
        let all = self.seen(seen);
        all.iter()
            .filter(|s| self.shown(&self.all[s.at]) && s.boxes.iter().any(inside))
            .min_by(|a, b| size(a).total_cmp(&size(b)))
            .map(|s| s.at)
    }

    /// 鼠标停在 `at`；`None` 是走开了。
    pub fn hover(&mut self, ui: &AppWindow, seen: &[Placed], at: Option<(f32, f32)>) {
        let says = |i: &usize| {
            let r = &self.all[*i];
            // 只画了一笔、什么也没说的，不用出来说话。
            r.mark.is_change() || self.all[self.thread(*i)].iter().any(|r| !r.text.is_empty())
        };
        let new = at.and_then(|at| self.under(seen, at)).filter(says);
        if new == self.over.as_ref().map(|o| o.0) {
            return;
        }
        self.over = new.map(|i| (i, seen.to_vec()));
        self.tell(ui, seen);
    }

    /// 气泡里写什么，贴着哪儿。
    fn tell(&self, ui: &AppWindow, seen: &[Placed]) {
        let Some((i, _)) = &self.over else {
            return sync(&self.said, Vec::new());
        };
        let place = self.seen(seen).into_iter().find(|s| s.at == *i);
        let Some(by) = place.and_then(|s| s.boxes.into_iter().next_back()) else {
            return sync(&self.said, Vec::new());
        };
        ui.global::<Board>().set_said_by(by);
        let said = self.all[self.thread(*i)].iter();
        sync(
            &self.said,
            said.map(|r| NoteRow {
                quote: slint::SharedString::default(),
                page: slint::SharedString::default(),
                ..row(r, &self.numbers)
            })
            .collect(),
        );
    }

    /// 摆好页面以后，把记号摆上去；`quiet` 时（放映）只看页面。
    pub fn show(&mut self, ui: &AppWindow, seen: &[Placed], quiet: bool) {
        // 页面动了，鼠标底下已经不是那一条了。
        if self.over.as_ref().is_some_and(|o| quiet || o.1 != seen) {
            self.over = None;
            self.tell(ui, seen);
        }
        let mut out = Vec::new();
        for s in self.seen(seen).into_iter().filter(|_| !quiet) {
            let r = &self.all[s.at];
            let now = self.at == Some(s.at);
            let marks = !self.drawn && !r.mark.is_change();
            if !now && !marks {
                continue;
            }
            out.extend(s.boxes.into_iter().map(|at| NoteSpot {
                at,
                tint: tint(r),
                now,
                pin: s.pin,
                fill: marks,
            }));
        }
        sync(&self.spots, out);
    }

    #[cfg(feature = "script")]
    pub fn describe(&self) -> String {
        use slint::Model;
        format!(
            "批注 {} 条 改动 {:?} 记号 {} 停在 {:?} 说 {}",
            self.rows.row_count(),
            self.changes,
            self.spots.row_count(),
            self.at,
            self.said.row_count(),
        )
    }
}

/// 一页一页把 [`Notes::unquoted`] 要的字找出来，一批批交给 `give`。
pub fn quote(
    texts: &Texts,
    want: Vec<(usize, u32, Vec<Area>)>,
    cancel: &CancelToken,
    mut give: impl FnMut(Quotes),
) {
    let mut got = Quotes::new();
    let mut since = std::time::Instant::now();
    for (i, page, areas) in want {
        let Some(t) = texts.read(page, false, cancel) else {
            return;
        };
        let q = words::under(&t, &areas, QUOTE);
        if !q.trim().is_empty() {
            got.push((i, q.trim().into()));
        }
        if since.elapsed().as_millis() > 300 && !got.is_empty() {
            give(std::mem::take(&mut got));
            since = std::time::Instant::now();
        }
    }
    if !got.is_empty() {
        give(got);
    }
}

/// 做了什么；一般的批注不用说。
fn kind(m: Mark) -> &'static str {
    match m {
        Mark::Note => "",
        Mark::Text => t!("文本框"),
        Mark::Highlight => t!("高亮"),
        Mark::Underline => t!("下划线"),
        Mark::StrikeOut => t!("删除线"),
        Mark::Insert => t!("建议插入"),
        Mark::Replace => t!("建议替换"),
        Mark::Drawing => t!("绘图"),
        Mark::Stamp => t!("图章"),
        Mark::File => t!("附件"),
        Mark::Added => t!("插入"),
        Mark::Removed => t!("删除"),
        Mark::MovedHere => t!("移入"),
        Mark::MovedAway => t!("移出"),
        Mark::Restyled => t!("格式更改"),
    }
}

fn tint(r: &Remark) -> Color {
    let [red, green, blue] = r.color.unwrap_or([0xff, 0xc6, 0x2e]);
    // 太淡的（白的便签）在界面上看不出来。
    let light = u32::from(red) * 2 + u32::from(green) * 5 + u32::from(blue) > 8 * 240;
    if light {
        Color::from_rgb_u8(0xb0, 0xb4, 0xbc)
    } else {
        Color::from_rgb_u8(red, green, blue)
    }
}

fn row(r: &Remark, numbers: &Numbers) -> NoteRow {
    NoteRow {
        who: (&*r.author).into(),
        kind: kind(r.mark).into(),
        when: (&*r.date).into(),
        page: r
            .page
            .filter(|_| r.depth == 0)
            .map(|p| numbers.called(p).into())
            .unwrap_or_default(),
        quote: (&*r.quote).into(),
        text: (&*r.text).into(),
        verdict: match r.verdict {
            None => "",
            Some(Verdict::Accepted) => t!("已接受"),
            Some(Verdict::Rejected) => t!("已拒绝"),
            Some(Verdict::Cancelled) => t!("已取消"),
            Some(Verdict::Completed) => t!("已完成"),
        }
        .into(),
        depth: r.depth.min(4) as i32,
        tint: tint(r),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(mark: Mark, page: u32, depth: u32, areas: Vec<Area>) -> Remark {
        Remark {
            page: Some(page),
            areas,
            mark,
            author: "甲".into(),
            date: "2024-05-01".into(),
            text: "话".into(),
            quote: "字".into(),
            color: None,
            verdict: None,
            depth,
        }
    }

    fn some(all: Vec<Remark>, drawn: bool, changes: Option<bool>) -> Notes {
        let mut pages: HashMap<u32, Vec<usize>> = HashMap::new();
        for (i, r) in all.iter().enumerate().filter(|(_, r)| r.depth == 0) {
            pages.entry(r.page.unwrap()).or_default().push(i);
        }
        Notes {
            all,
            drawn,
            changes,
            pages,
            at: None,
            over: None,
            numbers: Numbers::default(),
            rows: Rc::default(),
            spots: Rc::default(),
            said: Rc::default(),
        }
    }

    const PAGE: Placed = Placed {
        page: 0,
        x: 100.0,
        y: 0.0,
        w: 1000.0,
        h: 1000.0,
    };

    #[test]
    fn a_remark_goes_with_its_answers() {
        let at = [0.1, 0.1, 0.2, 0.2];
        let n = some(
            vec![
                note(Mark::Note, 0, 0, vec![at]),
                note(Mark::Note, 0, 1, vec![]),
                note(Mark::Note, 0, 2, vec![]),
                note(Mark::Added, 0, 0, vec![]),
            ],
            false,
            Some(false),
        );
        assert_eq!(n.thread(0), 0..3);
        assert_eq!(n.thread(3), 3..4);
        assert_eq!(
            n.copy(1).unwrap(),
            "甲 2024-05-01“字”：话\n\t甲 2024-05-01“字”：话\n\t\t甲 2024-05-01“字”：话"
        );
        assert_eq!(n.copy(3).unwrap(), "甲 插入 2024-05-01“字”：话");
    }

    #[test]
    fn points_become_pins_side_by_side() {
        let point = || vec![[0.5, 0.5, 0.5, 0.5]];
        let n = some(
            vec![
                note(Mark::Note, 0, 0, point()),
                note(Mark::Note, 0, 0, point()),
            ],
            false,
            None,
        );
        let s = n.seen(&[PAGE]);
        assert!(s.iter().all(|s| s.pin));
        assert_eq!(s[0].boxes[0].x, 600.0);
        assert_eq!(s[1].boxes[0].x, 600.0 + PIN + 2.0);
        assert_eq!(n.under(&[PAGE], (605.0, 505.0)), Some(0));
        assert_eq!(n.under(&[PAGE], (630.0, 505.0)), Some(1));
        assert_eq!(n.under(&[PAGE], (700.0, 505.0)), None);
    }

    #[test]
    fn unmarked_changes_say_nothing_on_the_page() {
        let all = || {
            vec![
                note(Mark::Added, 0, 0, vec![[0.1, 0.1, 0.2, 0.2]]),
                note(Mark::Note, 0, 0, vec![[0.0, 0.0, 0.9, 0.9]]),
            ]
        };
        let at = (250.0, 150.0);
        assert_eq!(some(all(), false, Some(false)).under(&[PAGE], at), Some(1));
        assert_eq!(some(all(), false, Some(true)).under(&[PAGE], at), Some(0));
    }
}
