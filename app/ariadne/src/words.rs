//! 正文：每一页有什么字，选中了哪一段，要找的在哪几处。
//!
//! 字由后台从文档里取，露着的几页先取。位置都按页面的几分之几记，缩放、滚动时不用重算。

use std::collections::HashMap;
use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};

use ariadne_read::words::{self, Area, Flow, How, LinkTarget, Needle, PageLink, PageText, Walk};
use slint::{ComponentHandle, ModelRc, VecModel};
use specular_anim::Waker;
use specular_core::CancelToken;
use specular_decode::Session;

use crate::loader;
use crate::seek::{self, Finding, Spot};
use crate::slots::sync;
use crate::strip::Placed;
use crate::{AppWindow, Doc, Leaf};

/// 手边最多留着多少个字；一个字连同位置是二十个字节。
const KEEP: usize = 3_000_000;
/// 按着动不到这么远，还不算在选（逻辑像素）。
const START: f32 = 4.0;

/// 选中的一段：按下的地方不动，另一头跟着鼠标走。双击选词时，两头都是整个词。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Chosen {
    fixed: (Spot, Spot),
    moving: (Spot, Spot),
}

impl Chosen {
    fn span(&self) -> (Spot, Spot) {
        (
            self.fixed.0.min(self.moving.0),
            self.fixed.1.max(self.moving.1),
        )
    }

    /// 从哪儿选到哪儿：不动的一头，和跟着走的一头（光标在那儿）。
    fn ends(&self) -> (Spot, Spot) {
        if self.moving.0 < self.fixed.0 {
            (self.fixed.1, self.moving.0)
        } else {
            (self.fixed.0, self.moving.1)
        }
    }

    /// 这一页上选中了哪些字；一直选到页尾的，末尾是 `usize::MAX`。
    fn on(&self, page: u32) -> Option<Range<usize>> {
        let (a, b) = self.span();
        if !(a.page..=b.page).contains(&page) {
            return None;
        }
        let from = if page == a.page { a.at } else { 0 };
        let to = if page == b.page { b.at } else { usize::MAX };
        (from < to).then_some(from..to)
    }
}

/// 每一页的字，前台后台都从这里取。
pub struct Texts {
    doc: Arc<dyn Session>,
    shelf: Mutex<Shelf>,
}

#[derive(Default)]
struct Shelf {
    pages: HashMap<u32, Arc<PageText>>,
    chars: usize,
}

impl Texts {
    fn new(doc: Arc<dyn Session>) -> Texts {
        Texts {
            doc,
            shelf: Mutex::default(),
        }
    }

    fn shelf(&self) -> MutexGuard<'_, Shelf> {
        self.shelf.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// 手边已经有的。
    pub fn got(&self, n: u32) -> Option<Arc<PageText>> {
        self.shelf().pages.get(&n).cloned()
    }

    /// 第 `n` 页的字；没有字的（扫描件）、取不出来的是空的，半路取消的是 `None`。
    /// `near`：正看着的，一定留下，放不下就扔离它最远的。
    pub fn read(&self, n: u32, near: bool, cancel: &CancelToken) -> Option<Arc<PageText>> {
        if let Some(t) = self.got(n) {
            return Some(t);
        }
        let read = || {
            let s = loader::leaf(&self.doc, n).ok()?;
            s.page_text(cancel)?.ok()
        };
        let t = catch_unwind(AssertUnwindSafe(read)).ok().flatten();
        if t.is_none() && cancel.is_cancelled() {
            return None;
        }
        let t = t.unwrap_or_default();
        let mut s = self.shelf();
        if near {
            while s.chars + t.chars.len() > KEEP {
                let Some(far) = s.pages.keys().copied().max_by_key(|k| k.abs_diff(n)) else {
                    break;
                };
                s.chars -= s.pages.remove(&far).map_or(0, |t| t.chars.len());
            }
        } else if s.chars + t.chars.len() > KEEP {
            return Some(t);
        }
        if s.pages.insert(n, Arc::clone(&t)).is_none() {
            s.chars += t.chars.len();
        }
        Some(t)
    }

    /// 这一页上找到的几处，页上有没有字；半路取消的是 `None`。
    fn seek(&self, n: u32, what: &Needle, cancel: &CancelToken) -> Option<(Vec<Hit>, bool)> {
        if self.got(n).is_none() {
            // 不用排版就有原文的（几千页的日志），先看有没有，没有就不排了。
            let leaf = || loader::leaf(&self.doc, n).ok();
            let raw = leaf().and_then(|s| ariadne_read::raw(&*s));
            if let Some(raw) = raw.filter(|t| !what.within(t)) {
                return (!cancel.is_cancelled()).then(|| (Vec::new(), !raw.trim().is_empty()));
            }
        }
        let t = self.read(n, false, cancel)?;
        let hit = |range| Hit {
            areas: words::areas(&t, &range),
            range,
        };
        let hits = words::find(&t, what).into_iter().map(hit).collect();
        Some((hits, !t.is_empty()))
    }
}

/// 找到的一处。
struct Hit {
    range: Range<usize>,
    areas: Vec<Area>,
}

impl seek::Hit for Hit {
    fn at(&self) -> usize {
        self.range.start
    }
}

/// 后台交回来的，要前台接着做的事。
#[derive(Default)]
pub struct News {
    /// 要放进剪贴板的字。
    pub copied: Option<String>,
    /// 刚找到该停的那一处，去那儿。
    pub go: Option<(u32, Area)>,
}

/// 光标等着去哪儿：那一页的字还没取来。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Due {
    /// 露着的第一行。
    Top,
    /// 这一页的开头。
    Head(u32),
    /// 这一页从上往下这么多（几分之几）起的第一行。
    Down(u32, f32),
    /// 这一页的末尾。
    Tail(u32),
}

/// 走到了页的外面，往哪一页去。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Walked {
    /// 停在了新的地方。
    Here,
    /// 那一页的字还没取来。
    Wait,
    /// 到头了。
    End,
}

/// 按着鼠标：从哪儿按下的，此刻在哪儿，是不是已经在选了。
type Hold = (Spot, (f32, f32), (f32, f32), bool);

pub struct Words {
    pub texts: Arc<Texts>,
    chosen: Option<Chosen>,
    hold: Option<Hold>,
    finding: Option<Finding<Hit>>,
    copying: CancelToken,
    /// 后台取齐了的、要复制的字。
    copied: (mpsc::Sender<String>, mpsc::Receiver<String>),
    wake: Waker,
    marks: Rc<VecModel<Leaf>>,
    found: Rc<VecModel<Leaf>>,
    now: Rc<VecModel<Leaf>>,
    /// 光标浏览开着：选中的那一头总是画出来，用键盘走。
    pub browsing: bool,
    /// 正在放映，光标先不画。
    pub veiled: bool,
    /// 光标等着去哪儿，是不是连着选过去。
    due: Option<(Due, bool)>,
    /// 上下走的时候想停在的横的位置。
    goal: Option<f32>,
    bar: Rc<VecModel<Leaf>>,
}

impl Words {
    pub fn new(ui: &AppWindow, doc: Arc<dyn Session>, wake: Waker) -> Words {
        let w = Words {
            texts: Arc::new(Texts::new(doc)),
            chosen: None,
            hold: None,
            finding: None,
            copying: CancelToken::new(),
            copied: mpsc::channel(),
            wake,
            marks: Rc::default(),
            found: Rc::default(),
            now: Rc::default(),
            browsing: false,
            veiled: false,
            due: None,
            goal: None,
            bar: Rc::default(),
        };
        let d = ui.global::<Doc>();
        d.set_caret(ModelRc::from(Rc::clone(&w.bar)));
        d.set_chosen(ModelRc::from(Rc::clone(&w.marks)));
        d.set_found(ModelRc::from(Rc::clone(&w.found)));
        d.set_found_now(ModelRc::from(Rc::clone(&w.now)));
        w
    }

    // --- 鼠标在哪儿 ---

    /// 鼠标下面是哪一页、在页的几分之几处；不在页上的算最近的那页。
    fn under(&self, seen: &[Placed], at: (f32, f32)) -> Option<(Placed, (f32, f32))> {
        let far = |p: &Placed| {
            let x = (p.x - at.0).max(at.0 - p.x - p.w).max(0.0);
            let y = (p.y - at.1).max(at.1 - p.y - p.h).max(0.0);
            x.hypot(y)
        };
        let p = *seen.iter().min_by(|a, b| far(a).total_cmp(&far(b)))?;
        Some((p, ((at.0 - p.x) / p.w, (at.1 - p.y) / p.h)))
    }

    fn spot(&self, seen: &[Placed], at: (f32, f32)) -> Option<(Spot, Arc<PageText>, bool)> {
        let (p, f) = self.under(seen, at)?;
        let t = self.texts.got(p.page)?;
        let size = (p.w, p.h);
        let spot = Spot {
            page: p.page,
            at: words::caret(&t, f, size),
        };
        let over = words::over(&t, f, size);
        Some((spot, t, over))
    }

    /// 鼠标在不在字上。
    pub fn over(&self, seen: &[Placed], at: (f32, f32)) -> bool {
        self.under(seen, at).is_some_and(|(p, f)| {
            let t = self.texts.got(p.page);
            t.is_some_and(|t| words::over(&t, f, (p.w, p.h)))
        })
    }

    pub fn link(&self, seen: &[Placed], at: (f32, f32)) -> Option<PageLink> {
        let (p, f) = self.under(seen, at)?;
        words::link(&*self.texts.got(p.page)?, f)
    }

    // --- 重新排过以后接着看 ---

    /// 窗口里最上面那一行开头的几个字，和这一行在窗口里多高的地方。
    pub fn first(&self, seen: &[Placed]) -> Option<(String, f32)> {
        const ENOUGH: usize = 16;
        seen.iter().find_map(|p| {
            let t = self.texts.got(p.page)?;
            let top = -p.y / p.h;
            let l = t.lines.iter().find(|l| l.area[1] >= top - 0.002)?;
            // 一行不够就接着下一行；不出这一段。
            let mut to = l.chars.start;
            let end = words::paragraph(&t, to).end;
            to = (to + ENOUGH).min(end);
            let words = words::copy(&t, &(l.chars.start..to));
            Some((words, p.y + l.area[1] * p.h))
        })
    }

    /// 从第 `near` 页往两边找这几个字，返回在哪一页、多高的地方。
    pub fn locate(&self, text: &str, near: u32, pages: u32) -> Option<(u32, f32)> {
        let needle = Needle::new(text)?;
        let cancel = CancelToken::new();
        let look = |n: u32| {
            let (hits, _) = self.texts.seek(n, &needle, &cancel)?;
            Some((n, hits.first()?.areas.first()?[1]))
        };
        look(near).or_else(|| {
            (1..pages / 10 + 20).find_map(|d| {
                let after = near.checked_add(d).filter(|n| *n < pages);
                let before = near.checked_sub(d);
                [after, before].into_iter().flatten().find_map(look)
            })
        })
    }

    // --- 选字 ---

    /// 按下了。落在字上才是要选字；`more` 是接着原来的选。返回接不接手。
    pub fn press(&mut self, seen: &[Placed], at: (f32, f32), more: bool) -> bool {
        self.hold = None;
        let Some((spot, _, over)) = self.spot(seen, at) else {
            return false;
        };
        if let Some(c) = self.chosen.as_mut().filter(|_| more) {
            c.moving = (spot, spot);
            self.hold = Some((c.fixed.0, at, at, true));
            return true;
        }
        if over {
            self.hold = Some((spot, at, at, false));
        }
        over
    }

    pub fn holding(&self) -> bool {
        self.hold.is_some()
    }

    /// 正在选，鼠标出了窗口的上边（负的）或下边多远。
    pub fn beyond(&self, h: f32) -> f32 {
        match self.hold {
            Some((_, _, now, true)) => now.1.min(0.0) + (now.1 - h).max(0.0),
            _ => 0.0,
        }
    }

    /// 鼠标又动了这么多。
    pub fn drag(&mut self, seen: &[Placed], dx: f32, dy: f32) {
        if let Some((_, from, now, on)) = &mut self.hold {
            *now = (now.0 + dx, now.1 + dy);
            if !*on && (now.0 - from.0).hypot(now.1 - from.1) >= START {
                *on = true;
                self.chosen = None;
            }
        }
        self.extend(seen);
    }

    /// 选到鼠标那儿；纸在底下滚过去时也跟着变。
    pub fn extend(&mut self, seen: &[Placed]) {
        let Some((from, _, now, true)) = self.hold else {
            return;
        };
        let Some((to, ..)) = self.spot(seen, now) else {
            return;
        };
        let fixed = match self.chosen {
            Some(c) if c.fixed.0 == from => c.fixed,
            _ => (from, from),
        };
        self.chosen = Some(Chosen {
            fixed,
            moving: (to, to),
        });
    }

    pub fn release(&mut self) {
        self.hold = None;
    }

    /// 选一个词；`all` 是整段。没点在字上返回 `false`。
    pub fn pick(&mut self, seen: &[Placed], at: (f32, f32), all: bool) -> bool {
        let Some((p, f)) = self.under(seen, at) else {
            return false;
        };
        let Some(t) = self.texts.got(p.page) else {
            return false;
        };
        let Some(i) = words::letter(&t, f, (p.w, p.h)) else {
            return false;
        };
        let r = if all {
            words::paragraph(&t, i)
        } else {
            words::word(&t, i)
        };
        self.choose(p.page, r);
        true
    }

    fn choose(&mut self, page: u32, r: Range<usize>) {
        let spot = |at| Spot { page, at };
        let whole = (spot(r.start), spot(r.end));
        self.chosen = Some(Chosen {
            fixed: whole,
            moving: whole,
        });
    }

    pub fn choose_all(&mut self, pages: u32) {
        let spot = |page, at| Spot { page, at };
        let whole = (spot(0, 0), spot(pages.saturating_sub(1), usize::MAX));
        self.chosen = Some(Chosen {
            fixed: whole,
            moving: whole,
        });
    }

    /// 真的选了东西没有。
    pub fn any(&self) -> bool {
        self.chosen.is_some_and(|c| c.span().0 < c.span().1)
    }

    /// 选中的字，只看手边有的几页。
    pub fn picked(&self) -> Option<String> {
        let c = self.chosen.filter(|_| self.any())?;
        let (a, b) = c.span();
        let one = a.page == b.page;
        let t = self.texts.got(a.page).filter(|_| one)?;
        Some(words::copy(&t, &c.on(a.page)?)).filter(|s| !s.trim().is_empty())
    }

    /// 不选了；返回原来有没有选着。光标还留在原处。
    pub fn drop(&mut self) -> bool {
        let had = self.any();
        let at = self.caret().filter(|_| self.browsing);
        self.chosen = None;
        if let Some(at) = at {
            self.put(at, false);
        }
        had
    }

    // --- 光标浏览 ---

    /// 光标停在哪儿。
    pub fn caret(&self) -> Option<Spot> {
        self.chosen.map(|c| c.ends().1)
    }

    /// 从哪儿选到哪儿，后一个是光标。
    pub fn ends(&self) -> Option<(Spot, Spot)> {
        self.chosen.map(|c| c.ends())
    }

    /// 光标停到这儿；`more` 是连着选过来。
    pub fn put(&mut self, to: Spot, more: bool) {
        let from = self.chosen.filter(|_| more).map(|c| c.ends().0);
        self.select(from.unwrap_or(to), to);
    }

    pub fn select(&mut self, from: Spot, to: Spot) {
        self.chosen = Some(Chosen {
            fixed: (from, from),
            moving: (to, to),
        });
        self.due = None;
    }

    /// 点在这儿，光标就停在这儿。
    pub fn touch(&mut self, seen: &[Placed], at: (f32, f32)) {
        if let Some((to, ..)) = self.spot(seen, at).filter(|_| self.browsing) {
            self.goal = None;
            self.put(to, false);
        }
    }

    /// 光标走一步，能走到的就停过去。
    pub fn walk(&mut self, how: Walk, forward: bool, more: bool, pages: u32) -> Walked {
        let Some(at) = self.caret() else {
            return Walked::Wait;
        };
        let Some(t) = self.texts.got(at.page) else {
            return Walked::Wait;
        };
        if how == Walk::Line {
            let across = |b: Area, f| match f {
                Flow::Down | Flow::Up => b[1],
                _ => b[0],
            };
            let now = words::bar(&t, at.at).map(|b| across(b, words::flow(&t, at.at)));
            self.goal = self.goal.or(now);
        } else {
            self.goal = None;
        }
        // 选到了页尾的，算在最后一个字后面。
        let last = t.chars.len().saturating_sub(1);
        if let Some(to) = words::walk(&t, at.at.min(last), how, forward, self.goal) {
            self.put(Spot { at: to, ..at }, more);
            return Walked::Here;
        }
        let page = if forward {
            Some(at.page + 1).filter(|n| *n < pages)
        } else {
            at.page.checked_sub(1)
        };
        let Some(page) = page else {
            return Walked::End;
        };
        let due = if forward {
            Due::Head(page)
        } else {
            Due::Tail(page)
        };
        self.head_for(due, more);
        match self.end_of(due, &[]) {
            Some(to) => {
                self.put(to, more);
                Walked::Here
            }
            None => Walked::Wait,
        }
    }

    /// 光标要去这儿；那一页的字取来了才停过去。
    pub fn head_for(&mut self, due: Due, more: bool) {
        if self.browsing {
            self.due = Some((due, more));
        }
    }

    /// 等着去的、停着的是哪一页。
    pub fn caret_page(&self) -> Option<u32> {
        match self.due {
            Some((Due::Head(n) | Due::Down(n, _) | Due::Tail(n), _)) => Some(n),
            Some((Due::Top, _)) => None,
            None => self.caret().map(|c| c.page),
        }
    }

    /// 等着去的地方在哪儿；那一页的字还没取来是 `None`。
    fn end_of(&self, due: Due, seen: &[Placed]) -> Option<Spot> {
        match due {
            Due::Head(page) => {
                self.texts.got(page)?;
                Some(Spot { page, at: 0 })
            }
            Due::Down(page, y) => {
                let at = words::first_from(&*self.texts.got(page)?, y).unwrap_or(0);
                Some(Spot { page, at })
            }
            Due::Tail(page) => {
                let t = self.texts.got(page)?;
                let at = t.lines.last().map_or(0, |l| l.chars.end);
                Some(Spot { page, at })
            }
            Due::Top => {
                for p in seen {
                    let t = self.texts.got(p.page)?;
                    let top = -p.y / p.h - 0.002;
                    if let Some(l) = t.lines.iter().find(|l| l.area[1] >= top) {
                        return Some(Spot {
                            page: p.page,
                            at: l.chars.start,
                        });
                    }
                }
                Some(Spot {
                    page: seen.first()?.page,
                    at: 0,
                })
            }
        }
    }

    /// 光标等着的那一页的字取来了，就停过去；要把那儿露出来才返回 `true`。
    pub fn land(&mut self, seen: &[Placed]) -> bool {
        if !self.browsing || self.hold.is_some() || self.finding.is_some() {
            return false;
        }
        let none = self.chosen.is_none().then_some((Due::Top, false));
        let Some((due, more)) = self.due.or(none) else {
            return false;
        };
        let Some(to) = self.end_of(due, seen) else {
            return false;
        };
        self.put(to, more);
        due != Due::Top
    }

    /// 光标那儿的一块地方，露出来用。
    pub fn caret_area(&self) -> Option<(u32, Area)> {
        let at = self.caret()?;
        let t = self.texts.got(at.page)?;
        Some((at.page, words::bar(&t, at.at)?))
    }

    /// 光标那儿的字往哪边写。
    pub fn caret_flow(&self) -> Flow {
        let at = self.caret();
        let t = at.and_then(|c| Some((c.at, self.texts.got(c.page)?)));
        t.map_or(Flow::Right, |(at, t)| words::flow(&t, at))
    }

    /// 停着的那一处找到的：在哪一页，写着它的那一段。
    pub fn found_in(&self) -> Option<(u32, String)> {
        let (page, h) = self.finding.as_ref()?.stop()?;
        let t = self.texts.got(page)?;
        let r = words::paragraph(&t, h.range.start);
        Some((page, words::copy(&t, &r)))
    }

    /// 光标在链接上：去哪儿。
    pub fn caret_link(&self) -> Option<LinkTarget> {
        let at = self.caret()?;
        let t = self.texts.got(at.page)?;
        let on = words::linked(&t);
        on.into_iter()
            .find(|(r, _)| r.contains(&at.at))
            .map(|(_, to)| to)
    }

    /// 选中的字，或者正停着的那一处找到的字，取齐了交回来。
    pub fn copy(&mut self) -> bool {
        let now = self.finding.as_ref().and_then(|f| {
            let (page, h) = f.stop()?;
            let r = &h.range;
            let spot = |at| Spot { page, at };
            let whole = (spot(r.start), spot(r.end));
            Some(Chosen {
                fixed: whole,
                moving: whole,
            })
        });
        let Some(c) = self.chosen.filter(|_| self.any()).or(now) else {
            return false;
        };
        self.copying.cancel();
        self.copying = CancelToken::new();
        let (texts, tx) = (Arc::clone(&self.texts), self.copied.0.clone());
        let (cancel, wake) = (self.copying.clone(), Arc::clone(&self.wake));
        specular_thread::spawn("ariadne-copy", move || {
            let (a, b) = c.span();
            let mut out = String::new();
            for page in a.page..=b.page {
                let Some(t) = texts.read(page, false, &cancel) else {
                    return;
                };
                let Some(r) = c.on(page) else { continue };
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str(&words::copy(&t, &r));
            }
            let _ = tx.send(out);
            wake();
        });
        true
    }

    // --- 查找 ---

    /// 换了要找的字。从停着的那一处（没有就从 `page` 页）往后找，找着找着还停在原处。
    pub fn find(&mut self, text: &str, how: How, page: u32, pages: u32) {
        let same = |f: &Finding<Hit>| f.text == text && f.how == how;
        if self.finding.as_ref().is_some_and(same) {
            return;
        }
        let from = match self.finding.take() {
            Some(f) => f.resume(),
            None => match self.chosen.filter(|_| self.any() || self.browsing) {
                Some(c) => c.span().0,
                None => Spot { page, at: 0 },
            },
        };
        self.chosen = None;
        let texts = Arc::clone(&self.texts);
        let seek = move |page, what: &Needle, cancel: &CancelToken| texts.seek(page, what, cancel);
        self.finding = Finding::start(text, how, from, pages, &self.wake, seek);
    }

    /// 不找了；停着的那一处留作选中的。
    pub fn stop_finding(&mut self) {
        let Some(f) = self.finding.take() else { return };
        if let Some((page, h)) = f.stop() {
            self.choose(page, h.range.clone());
        }
    }

    /// 下一处、上一处在哪儿，是不是绕过了头。
    pub fn step(&mut self, forward: bool) -> Option<(u32, Area, bool)> {
        let round = self.finding.as_mut()?.step(forward)?;
        let (page, area) = self.stop()?;
        Some((page, area, round))
    }

    /// 停着的那一处。
    fn stop(&self) -> Option<(u32, Area)> {
        let f = self.finding.as_ref()?;
        let (page, h) = f.stop()?;
        Some((page, *h.areas.first()?))
    }

    /// 查找框里的那行小字，找着了没有。
    pub fn said(&self) -> (String, bool) {
        self.finding
            .as_ref()
            .map_or_else(Default::default, |f| (f.said(), f.now().is_some()))
    }

    /// 收下后台交回来的。
    pub fn take(&mut self) -> News {
        let stop = self.finding.as_mut().is_some_and(Finding::take);
        News {
            copied: self.copied.1.try_iter().last(),
            go: self.stop().filter(|_| stop),
        }
    }

    // --- 画出来 ---

    /// 选中的和找到的在窗口里是哪几块。
    pub fn show(&self, seen: &[Placed]) {
        let place = |p: &Placed, a: &Area| Leaf {
            x: p.x + a[0] * p.w,
            y: p.y + a[1] * p.h,
            w: (a[2] - a[0]) * p.w,
            h: (a[3] - a[1]) * p.h,
            shown: true,
        };
        let (mut marks, mut found, mut now) = (Vec::new(), Vec::new(), Vec::new());
        for p in seen {
            if let Some(r) = self.chosen.and_then(|c| c.on(p.page))
                && let Some(t) = self.texts.got(p.page)
            {
                marks.extend(words::areas(&t, &r).iter().map(|a| place(p, a)));
            }
            let Some(f) = &self.finding else { continue };
            for (i, h) in f.on(p.page).iter().enumerate() {
                let to = if f.now() == Some((p.page, i)) {
                    &mut now
                } else {
                    &mut found
                };
                to.extend(h.areas.iter().map(|a| place(p, a)));
            }
        }
        let bar = self.caret_area();
        let bar = bar.filter(|_| self.browsing && !self.veiled);
        let bar = bar.and_then(|(n, a)| {
            let p = seen.iter().find(|p| p.page == n)?;
            Some(place(p, &a))
        });
        sync(&self.bar, bar.into_iter().collect());
        sync(&self.marks, marks);
        sync(&self.found, found);
        sync(&self.now, now);
    }

    #[cfg(feature = "script")]
    pub fn busy(&self) -> bool {
        self.finding.as_ref().is_some_and(Finding::busy)
    }

    #[cfg(feature = "script")]
    pub fn describe(&self) -> String {
        use slint::Model;
        let (a, b) = self.chosen.map_or((None, None), |c| {
            let (a, b) = c.span();
            (Some((a.page, a.at)), Some((b.page, b.at)))
        });
        format!(
            "选 {a:?}–{b:?} {} 块 | 找到 {} 块 停在 {:?} {}",
            self.marks.row_count(),
            self.found.row_count(),
            self.finding.as_ref().and_then(Finding::now),
            self.said().0,
        )
    }
}

impl Drop for Words {
    fn drop(&mut self) {
        self.copying.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_runs_over_pages_both_ways() {
        let spot = |page, at| Spot { page, at };
        let back = Chosen {
            fixed: (spot(3, 5), spot(3, 9)),
            moving: (spot(1, 7), spot(1, 7)),
        };
        assert_eq!(back.span(), (spot(1, 7), spot(3, 9)));
        assert_eq!(back.on(0), None);
        assert_eq!(back.on(1), Some(7..usize::MAX));
        assert_eq!(back.on(2), Some(0..usize::MAX));
        assert_eq!(back.on(3), Some(0..9));
        assert_eq!(back.on(4), None);
    }
}
