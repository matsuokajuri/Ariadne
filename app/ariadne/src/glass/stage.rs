//! 界面和玻璃之间的桥。
//!
//! 界面里每块玻璃（`ui/glass.slint` 的 `Glass`）向这里要一个编号，编号写在 `backdrop-blur` 里；画到
//! 它的时候渲染器把编号和位置交过来，这里照上一帧算好的样子画。鼠标按下、松开和悬停也报到这里，
//! 由 [`Engine`] 算出每块玻璃怎么动；字和图标该跟着挪多少、放大多少，写进 `G.moves`。

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Instant;

use i_slint_renderer_femtovg::glass::{self, Pane};
use slint::wgpu_30::wgpu;
use slint::{ComponentHandle, Model, ModelNotify, ModelRc, ModelTracker};

use super::draw::{Easel, Job, Mirror, Room, Shot, Under, around};
use super::engine::{Engine, Id, View};
use super::knob::{self, Knob};
use super::layer::{Host, Make};
use super::makes;
use super::popup::{Carry, Opening, Panel, Popup, Rect};
use super::surface::Surface;
use super::tabs::Slot;
use super::view::{AROUND_SCALE, Lens, Rgb};
use crate::{G, Moves};

/// 编号从这个数往上写进 `backdrop-blur`。
const FIRST: f32 = 1024.0;
/// 多少帧没画到，就当它不在了。
const FORGET: u64 = 600;

/// 哪一种玻璃，和 `ui/glass.slint` 的 `Of` 一样。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Button,
    Card,
    Clear,
    Dialog,
    Toast,
    /// 分段选择的底
    Track,
    /// 分段选择里滑动的那块
    Tabs,
    /// 会打开面板的按钮
    Trigger,
    /// 打开的面板；编号是它的按钮的加一
    Panel,
    Slider,
    Switch,
    Check,
    /// 只把底下变模糊
    Soft,
    /// 盖着整个窗口、最后画的：自己什么也没有，只说明都画完了
    Last,
    /// 盖着整个窗口、在压暗的那层前面画：留下这时候的画面，对话框的玻璃透出的是它
    Page,
    /// 菜单的下一层、右键菜单
    Sheet,
    /// 记下这时候的样子，后面的 `Soft` 只糊这以后画上去的
    Mark,
    /// 在分段选择的底和字之间：滑动的那块要知道没有字的时候底下是什么样
    Bare,
    /// 在整块一起淡的东西前面：留下画它以前的样子
    Before,
    /// 在它后面、一样的地方：按 `a` 把留下的盖回去几分
    Fade,
}

impl Kind {
    /// 自己不是玻璃，只说明画到了哪一步。
    fn note(self) -> bool {
        matches!(
            self,
            Kind::Soft
                | Kind::Mark
                | Kind::Last
                | Kind::Page
                | Kind::Bare
                | Kind::Before
                | Kind::Fade
        )
    }
}

const KINDS: [Kind; 20] = [
    Kind::Button,
    Kind::Card,
    Kind::Clear,
    Kind::Dialog,
    Kind::Toast,
    Kind::Track,
    Kind::Tabs,
    Kind::Trigger,
    Kind::Panel,
    Kind::Slider,
    Kind::Switch,
    Kind::Check,
    Kind::Soft,
    Kind::Last,
    Kind::Page,
    Kind::Sheet,
    Kind::Mark,
    Kind::Bare,
    Kind::Before,
    Kind::Fade,
];

/// 界面现在的样子。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub dark: bool,
    pub bends: bool,
    pub accent: Rgb,
    /// 玻璃底下的底色：深色时、浅色时（画面上透明的地方当作它）。
    pub page: Rgb,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            dark: true,
            bends: true,
            accent: [0.2, 0.5, 1.0],
            page: [0.07, 0.075, 0.082],
        }
    }
}

/// 从 `Pane` 里读出来的。
#[derive(Clone, Copy, Debug, PartialEq)]
struct Told {
    id: Id,
    kind: Kind,
    /// 不管主题，一律深色。
    over: bool,
    accent: bool,
    /// 各种玻璃自己的两个数。
    own: [f64; 2],
}

fn told(p: &Pane) -> Option<Told> {
    let n = p.more[0].round() as usize;
    Some(Told {
        id: (p.kind - FIRST).round().max(0.0) as Id,
        kind: *KINDS.get(n / 4)?,
        over: n & 1 != 0,
        accent: n & 2 != 0,
        own: [p.more[1], p.more[2]].map(f64::from),
    })
}

/// `G.moves`：第几行就是编号几；没有的是不动的样子。
#[derive(Default)]
struct Rows {
    all: RefCell<BTreeMap<usize, Moves>>,
    notify: ModelNotify,
}

fn at_rest() -> Moves {
    Moves {
        sx: 1.0,
        sy: 1.0,
        label: 1.0,
        zoom_x: 1.0,
        zoom_y: 1.0,
        lit: 1.0,
        ..Moves::default()
    }
}

impl Model for Rows {
    type Data = Moves;
    fn row_count(&self) -> usize {
        i32::MAX as usize
    }
    fn row_data(&self, row: usize) -> Option<Moves> {
        Some(self.all.borrow().get(&row).cloned().unwrap_or_else(at_rest))
    }
    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.notify
    }
}

impl Rows {
    fn put(&self, row: usize, to: Moves) {
        let old = self.all.borrow_mut().insert(row, to.clone());
        if old.unwrap_or_else(at_rest) != to {
            self.notify.row_changed(row);
        }
    }
    fn forget(&self, row: usize) {
        if self.all.borrow_mut().remove(&row).is_some() {
            self.notify.row_changed(row);
        }
    }
}

#[derive(Default)]
struct Stage {
    engine: Engine,
    knobs: BTreeMap<Id, Knob>,
    rows: Rc<Rows>,
    look: Look,
    /// 每块玻璃上次是什么、第几帧画的。
    seen: BTreeMap<Id, (Told, u64)>,
    frame: u64,
    /// 哪一帧把压暗以前的画面留下来了：对话框的玻璃透出的是没压暗的界面。
    held: u64,
    /// 最近两次真的画了的是第几帧。
    drawn: [u64; 2],
    moving: bool,
    /// 鼠标在哪几块上面：里面的滑块和外面的一条可以同时在。
    hovered: Vec<Id>,
    /// 被打开的菜单盖住了、鼠标其实还在上面的。
    lingering: Vec<Id>,
    /// 按下了，但还不知道按在谁身上（手指点的，悬停来得晚一点）。
    pressing: Option<[f64; 2]>,
    /// 刚按下的地方，还没说亮的是哪一块。
    struck: Option<[f64; 2]>,
    /// 最近一次按在哪儿、什么时候按下的。
    pressed: Option<([f64; 2], f64)>,
    /// 装东西的玻璃，按画的先后；有对话框开着的时候只有它和它上面的。
    surfaces: (u64, Vec<Id>),
    /// 正按着、拖着的滑块或者分段选择。
    grabbed: Option<Id>,
    /// 滑块、开关按着的那点光从鼠标那儿来。
    beam: Option<([f64; 2], Id)>,
    next: Id,
    last: Option<f64>,
    /// 上一次是用键盘按的：面板直接打开、合上，不要动画。
    by_key: bool,
    /// 画出了没见过的，或者挪了地方：字和图标下一帧才跟得上。
    fresh: bool,
    /// 记下来的那一块在哪，像素。
    marked: [f64; 4],
}

thread_local! {
    static STAGE: RefCell<Stage> = RefCell::default();
    static BEGUN: Instant = Instant::now();
    /// 检查的时候由脚本说现在是第几秒。
    static CLOCK: Cell<Option<f64>> = const { Cell::new(None) };
}

fn now() -> f64 {
    CLOCK
        .get()
        .unwrap_or_else(|| BEGUN.with(|b| b.elapsed().as_secs_f64()) / slow())
}

/// 逐帧拍下来看的时候，和界面上别的动画一起放慢几倍。
#[cfg(feature = "script")]
fn slow() -> f64 {
    thread_local!(static SLOW: f64 = std::env::var("SLINT_SLOW_ANIMATIONS")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(1.0));
    SLOW.with(|n| *n)
}

#[cfg(not(feature = "script"))]
fn slow() -> f64 {
    1.0
}

/// 之后的时间由脚本说了算。
#[cfg(feature = "script")]
pub fn set_clock(seconds: Option<f64>) {
    CLOCK.set(seconds);
}

/// 时间停住，再往前走这么多秒。
#[cfg(feature = "script")]
pub fn pass(seconds: f64) {
    CLOCK.set(Some(now() + seconds));
}

fn on<T>(f: impl FnOnce(&mut Stage) -> T) -> T {
    STAGE.with_borrow_mut(f)
}

/// 接到一个窗口上。
pub fn wire<C: ComponentHandle + 'static>(ui: &C)
where
    for<'a> G<'a>: slint::Global<'a, C>,
{
    let g = ui.global::<G>();
    g.set_moves(ModelRc::from(on(|s| Rc::clone(&s.rows))));
    g.on_next(|| {
        on(|s| {
            s.next += 2;
            s.next as i32
        })
    });
    g.on_hover(|id, over| on(|s| s.hover(id as Id, over)));
    g.on_key(|id, down| on(|s| s.key(id as Id, down)));
    g.on_open(|id| {
        on(|s| {
            let (id, by_key) = (id as Id, s.by_key);
            let made = || (Popup::default(), id + 1);
            let (p, _) = s.engine.popups.entry(id).or_insert_with(made);
            (p.wanted, p.gone, p.by_key) = (true, false, by_key);
        });
    });
    g.on_shut(|id| {
        on(|s| {
            let by_key = s.by_key;
            if let Some((p, _)) = s.engine.popups.get_mut(&(id as Id)) {
                (p.wanted, p.by_key) = (false, by_key);
            }
        });
    });
    g.on_host_at(|x, y| on(|s| s.host_at([x, y].map(f64::from)).map_or(0, |id| id as i32)));
    g.on_choice(|id, w, h| {
        on(|s| {
            let at = s.engine.pointing();
            s.engine
                .down(id as Id, at, Some([f64::from(w), f64::from(h)]));
        });
    });
    g.on_slot(|id, i, x, y, w, h| {
        on(|s| {
            let t = s.engine.tabs.entry(id as Id).or_default();
            let i = i.max(0) as usize;
            if t.slots.len() <= i {
                t.slots.resize(i + 1, Slot::default());
            }
            let [x, y, w, h] = [x, y, w, h].map(f64::from);
            let slot = &mut t.slots[i];
            let to = (x + w / 2.0, y + h / 2.0, w, h);
            // 界面重排的时候会再报一遍，没变就不算。
            if (slot.x, slot.y, slot.w, slot.h) == to {
                return;
            }
            (slot.x, slot.y, slot.w, slot.h) = to;
            t.vertical = t.slots.first().map(|s| s.y) != t.slots.last().map(|s| s.y);
            // 选中的那格挪了地方、改了大小，直接到位。
            if t.selected() == Some(i) {
                t.select(Some(i), false);
            }
        });
    });
    g.on_slots(|id, n| {
        on(|s| {
            let t = s.engine.tabs.entry(id as Id).or_default();
            t.slots.truncate(n.max(0) as usize);
        });
    });
    g.on_pick(|id, i, slide| {
        on(|s| {
            let t = s.engine.tabs.entry(id as Id).or_default();
            t.select(usize::try_from(i).ok(), slide);
        });
    });
    g.on_value(|id, v| {
        on(|s| {
            if let Some(k) = s.knobs.get_mut(&(id as Id)) {
                k.head_for(f64::from(v));
            }
        });
    });
    g.on_grab(|id| on(|s| s.grab(id as Id)).map_or(-1.0, |v| v as f32));
    g.on_drag(|id| on(|s| s.drag(id as Id)).map_or(-1.0, |v| v as f32));
    g.on_drop(|id, kept| on(|s| s.release(id as Id, kept)).map_or(-1.0, |v| v as f32));
}

/// 鼠标动到这里（窗口里的位置，界面的像素）。
pub fn pointer(at: [f64; 2]) {
    on(|s| {
        s.engine.pointer(at);
        s.left(Some(at));
        if let Some((beam, _)) = &mut s.beam {
            *beam = at;
        }
    });
}

/// 用键盘按了什么。
pub fn struck() {
    on(|s| s.by_key = true);
}

pub fn pointer_gone() {
    on(|s| {
        s.engine.pointer_gone();
        s.left(None);
    });
}

pub fn down(at: [f64; 2]) {
    on(|s| {
        s.by_key = false;
        s.struck = Some(at);
        s.pressed = Some((at, now()));
        s.engine.pointer(at);
        match s.topmost() {
            Some(id) => s.press(id, at),
            None => s.pressing = Some(at),
        }
    });
}

pub fn up() {
    on(|s| {
        s.engine.up();
        (s.pressing, s.beam, s.struck) = (None, None, None);
    });
}

/// 检查时直接改引擎里的东西。
#[cfg(feature = "script")]
pub fn reach<T>(f: impl FnOnce(&mut Engine) -> T) -> T {
    on(|s| f(&mut s.engine))
}

/// 每次画以前叫：走一步。还在动就返回 `true`，画完要再画。
pub fn frame(dpr: f64, window: [f64; 2], look: Look, still: bool) -> bool {
    on(|s| s.step(dpr, window, look, still))
}

/// 画完了，还要不要再画一次。
pub fn again() -> bool {
    on(|s| s.moving || s.fresh)
}

pub fn install() {
    glass::set(Some(Box::new(Glazier::default())));
}

pub fn uninstall() {
    glass::set(None);
}

impl Stage {
    fn hover(&mut self, id: Id, over: bool) {
        self.hovered.retain(|h| *h != id);
        self.lingering.retain(|h| *h != id);
        if over {
            self.hovered.push(id);
            self.engine.enter(id);
            if let Some(at) = self.pressing.take() {
                self.press(id, at);
            }
        } else if self.covered(id) {
            self.lingering.push(id);
        } else {
            self.engine.leave(id);
        }
    }

    /// 鼠标没动，是打开的菜单盖住了它：还算指着。
    fn covered(&self, id: Id) -> bool {
        let open = self
            .engine
            .popups
            .iter()
            .any(|(_, (p, panel))| *panel != id && !p.shut());
        open && self.engine.within(id, self.engine.pointing())
    }

    /// 鼠标挪到了 `at`（`None` 是离开了窗口）：挪出去的那几块不再算指着。
    fn left(&mut self, at: Option<[f64; 2]>) {
        let engine = &mut self.engine;
        self.lingering.retain(|id| {
            let on = at.is_some_and(|at| engine.within(*id, at));
            if !on {
                engine.leave(*id);
            }
            on
        });
    }

    /// 按在谁身上：一条玻璃上的滑块、分段选择自己管自己，外面那条不跟着动。
    fn topmost(&self) -> Option<Id> {
        let own = |id: &&Id| self.knobs.contains_key(id) || self.engine.tabs.contains_key(id);
        let last = self.hovered.last();
        self.hovered.iter().find(own).or(last).copied()
    }

    fn press(&mut self, id: Id, at: [f64; 2]) {
        if self.knobs.contains_key(&id) {
            self.beam = Some((at, id));
        } else {
            self.engine.down(id, at, None);
        }
    }

    fn key(&mut self, id: Id, down: bool) {
        match self.knobs.get_mut(&id) {
            Some(k) => k.key(down),
            None => self.engine.key(id, down),
        }
    }

    /// 滑块、开关、分段选择被抓住了。返回滑块的新位置。
    fn grab(&mut self, id: Id) -> Option<f64> {
        let at = self.engine.pointing();
        self.grabbed = Some(id);
        if let Some(k) = self.knobs.get_mut(&id) {
            return k.down(at[0] - k.at[0], now() * 1e3);
        }
        let now = now();
        let t = self.engine.tabs.get_mut(&id)?;
        let root = t.root?;
        t.down([at[0] - root.x, at[1] - root.y], now);
        self.engine.down(id, at, None);
        None
    }

    fn drag(&mut self, id: Id) -> Option<f64> {
        let at = self.engine.pointing();
        if let Some(k) = self.knobs.get_mut(&id) {
            return k.drag_to(at[0] - k.at[0], now() * 1e3);
        }
        let t = self.engine.tabs.get_mut(&id)?;
        let root = t.root?;
        t.drag_to([at[0] - root.x, at[1] - root.y]);
        None
    }

    /// 松手。滑块、开关返回该变成的值，分段选择返回选了第几格。
    fn release(&mut self, id: Id, kept: bool) -> Option<f64> {
        let at = self.engine.pointing();
        self.grabbed = None;
        if let Some(k) = self.knobs.get_mut(&id) {
            let x = kept.then(|| at[0] - k.at[0]);
            return k.up(x, now() * 1e3);
        }
        let now = now();
        let t = self.engine.tabs.get_mut(&id)?;
        t.up(now).map(|i| i as f64)
    }

    fn step(&mut self, dpr: f64, window: [f64; 2], look: Look, still: bool) -> bool {
        let now = now();
        self.frame += 1;
        self.fresh = false;
        (self.engine.dpr, self.engine.window) = (dpr, window);
        self.engine.still = still;
        if self.look != look {
            self.look = look;
            let all: Vec<Told> = self.seen.values().map(|v| v.0).collect();
            for t in all {
                self.dress(&t);
            }
        }
        self.sweep();
        self.notice();
        if let Some(at) = self.struck.take() {
            self.engine.around = self.surface_at(at).map(|id| (at, id));
        }
        let mut running = self.engine.frame(now);
        let dt = self.last.map_or(1.0 / 60.0, |l| (now - l).min(1.0 / 30.0));
        for (id, k) in &mut self.knobs {
            let beam = self.beam.filter(|b| b.1 == *id).map(|b| b.0);
            running |= k.step(dt, still, beam);
        }
        self.last = running.then_some(now);
        self.moving = running;
        self.tell();
        running
    }

    /// 这颗按钮的面板是从它那边长大的，正在动。
    fn grows(&self, id: Id) -> bool {
        let open = self.engine.popups.get(&id);
        open.is_some_and(|(p, _)| p.grows() && p.moving)
    }

    /// 上一次没画到的，不和别的融在一起；还开着就整个拿掉了的面板，算合上了。收好了才拿掉的只少了面板，
    /// 按钮还要轻轻涨一下、还被指着，照旧。
    fn notice(&mut self) {
        let last = self.drawn[0];
        let there = |seen: &BTreeMap<Id, (Told, u64)>, id: Id| {
            seen.get(&id).is_none_or(|(_, at)| *at >= last)
        };
        for (id, v) in &mut self.engine.views {
            v.visible = there(&self.seen, *id);
        }
        self.hovered.retain(|id| there(&self.seen, *id));
        let mut lost = Vec::new();
        for (id, (p, panel)) in &mut self.engine.popups {
            if p.panel.is_some() && !there(&self.seen, *panel) {
                let kept = p.shut() && there(&self.seen, *id);
                if kept {
                    p.panel = None;
                }
                lost.push((*id, *panel, kept));
            }
        }
        for (id, panel, kept) in lost {
            self.engine.views.remove(&panel);
            self.seen.remove(&panel);
            self.rows.forget(panel as usize);
            if kept {
                continue;
            }
            self.engine.popups.remove(&id);
            self.engine.carries.remove(&id);
            // 按钮自己还在的话，画到它的时候重新来。
            self.seen.remove(&id);
            self.engine.views.remove(&id);
            self.rows.forget(id as usize);
        }
    }

    /// 按在这儿，亮的是哪块装东西的玻璃。里面有自己会亮的（按钮、滑到这儿的那块）就没有；分段选择的
    /// 底自己不亮。滑块、开关另算，按它们的时候外面那块照样亮。
    fn surface_at(&self, at: [f64; 2]) -> Option<Id> {
        let within = |id: &Id| self.engine.within(*id, at);
        if self.hovered.iter().any(|id| self.knobs.contains_key(id)) {
            let bar = |id: &&Id| !self.knobs.contains_key(id) && within(id);
            if let Some(id) = self.hovered.iter().rfind(bar) {
                return Some(*id);
            }
        }
        let surface = self.surfaces.1.iter().rfind(|id| within(id)).copied()?;
        let lit = self.hovered.iter().any(|id| {
            *id != surface
                && match self.knobs.get(id) {
                    Some(_) => false,
                    None if self.engine.tabs.contains_key(id) => {
                        let lens = self.engine.views.get(id).and_then(|v| v.lens.as_ref());
                        lens.is_some() && within(id)
                    }
                    None => !self.surfaces.1.contains(id),
                }
        });
        (!lit).then_some(surface)
    }

    /// 这一点上会打开面板的按钮。
    fn host_at(&self, at: [f64; 2]) -> Option<Id> {
        let on = |id: &&Id| self.engine.within(**id, at);
        let now = self
            .seen
            .iter()
            .filter(|(_, (t, when))| t.kind == Kind::Trigger && *when >= self.drawn[0]);
        now.map(|(id, _)| id).rfind(on).copied()
    }

    /// 很久没画到的，忘掉。
    fn sweep(&mut self) {
        if !self.frame.is_multiple_of(FORGET) {
            return;
        }
        let gone: Vec<Id> = self
            .seen
            .iter()
            .filter(|(_, (_, at))| self.frame - at > FORGET)
            .map(|(id, _)| *id)
            .collect();
        for id in gone {
            self.seen.remove(&id);
            self.engine.views.remove(&id);
            self.engine.popups.remove(&id);
            self.engine.carries.remove(&id);
            self.knobs.remove(&id);
            self.rows.forget(id as usize);
        }
    }

    /// 字、图标、列表该怎么跟着动，告诉界面。
    fn tell(&self) {
        for (id, v) in &self.engine.views {
            let mut to = at_rest();
            let c = v.carried();
            (to.x, to.y, to.sx, to.sy) = (c.x as f32, c.y as f32, c.sx as f32, c.sy as f32);
            if let (Some((p, panel)), Some(k)) =
                (self.engine.popups.get(id), self.engine.carries.get(id))
            {
                let g = p.grow();
                to.x = c.x as f32;
                to.y = (c.y + k.sway[0]) as f32;
                to.sx = (g * c.sx * k.sway[1]) as f32;
                to.sy = (g * c.sy * k.sway[2]) as f32;
                (to.label, to.blur) = (k.label as f32, k.label_blur as f32);
                to.alive = true;
                self.rows.put(*panel as usize, carried(k, p));
            }
            if self.engine.popups.values().any(|(_, panel)| panel == id) {
                continue;
            }
            if let Some(t) = self.engine.tabs.get(id) {
                to.lit = t.highlight() as f32;
            }
            self.rows.put(*id as usize, to);
        }
        for (id, k) in &self.knobs {
            let [filled, lit] = k.filled();
            let to = Moves {
                filled: filled as f32,
                lit: lit as f32,
                alive: true,
                ..at_rest()
            };
            self.rows.put(*id as usize, to);
        }
    }

    /// 这块玻璃是什么做的。
    fn dress(&mut self, t: &Told) {
        let dark = t.over || self.look.dark;
        let surface = if self.look.bends {
            Surface::Hybrid
        } else {
            Surface::Frosted
        };
        if let Some((p, _)) = self.engine.popups.get_mut(&t.id) {
            p.kind = surface;
        }
        if let Some(k) = self.knobs.get_mut(&t.id) {
            (k.dark, k.surface) = (dark, self.look.page);
        }
        let Some(v) = self.engine.views.get_mut(&t.id) else {
            return;
        };
        v.make = match t.kind {
            _ if t.accent => makes::tinted(self.look.accent),
            // 只磨砂：浮着的几种都用毛玻璃卡片
            Kind::Card | Kind::Clear | Kind::Dialog | Kind::Toast | Kind::Sheet
                if !self.look.bends =>
            {
                makes::card(0.5, dark)
            }
            Kind::Card => makes::card(0.5, dark),
            Kind::Clear => makes::clear_card(dark),
            Kind::Dialog => makes::dialog(dark),
            Kind::Toast => makes::toast(dark),
            Kind::Sheet => makes::sheet(dark),
            _ => Make {
                surface,
                swell: t.kind == Kind::Button,
                ..Make::default()
            },
        };
        v.pull = v.make.swell;
        v.layer.firm = t.kind == Kind::Button && t.own[0] > 0.5;
        v.own = !matches!(t.kind, Kind::Trigger | Kind::Panel | Kind::Tabs);
    }

    /// 画到了一块玻璃：记下它在哪。没见过的、挪了地方的，马上重新算它的样子。
    fn place(&mut self, t: Told, p: &Pane) {
        let dpr = self.engine.dpr.max(0.1);
        // 跟着外面一起放大、缩小的时候，它自己还是原来那么大，画好了再放大（CSS 的 scale 也是这样）。
        let zoom = zoom(p, dpr);
        let [x, y, w, h] = p.place.map(|v| f64::from(v) / dpr);
        let (x, y) = (
            x + w / 2.0 * (1.0 - 1.0 / zoom),
            y + h / 2.0 * (1.0 - 1.0 / zoom),
        );
        let (w, h) = (w / zoom, h / zoom);
        let radius = f64::from(p.radius) / dpr / zoom;
        let page = if t.over && !self.look.dark {
            Look::default().page
        } else {
            self.look.page
        };
        if self.drawn[0] != self.frame {
            self.drawn = [self.frame, self.drawn[0]];
        }
        let old = self.seen.insert(t.id, (t, self.frame));
        let fresh = old.is_none_or(|(o, _)| o != t);
        if self.surfaces.0 != self.frame || t.kind == Kind::Page {
            self.surfaces = (self.frame, Vec::new());
        }
        if matches!(
            t.kind,
            Kind::Card | Kind::Clear | Kind::Dialog | Kind::Toast | Kind::Sheet
        ) {
            self.surfaces.1.push(t.id);
        }
        match t.kind {
            kind if kind.note() => {}
            Kind::Slider | Kind::Switch | Kind::Check => {
                let (kind, unit) = match t.kind {
                    Kind::Slider => (knob::Kind::Slider { length: w }, h / knob::slider::TRACK),
                    Kind::Switch => (knob::Kind::Switch, h / knob::switch::TRACK[1]),
                    _ => {
                        let radius = if radius * 2.2 > h { 50.0 } else { 30.0 };
                        (knob::Kind::Check { radius }, h / knob::check::BOX)
                    }
                };
                self.fresh |= !self.knobs.contains_key(&t.id);
                let k = self
                    .knobs
                    .entry(t.id)
                    .or_insert_with(|| Knob::new(kind, unit, t.own[0]));
                (k.kind, k.unit, k.at) = (kind, unit, [x, y]);
                k.flip = t.own[1] > 0.5;
                if fresh {
                    self.dress(&t);
                }
            }
            _ => {
                let host = Host {
                    x,
                    y,
                    w,
                    h,
                    corners: [radius; 4],
                    surface: page,
                };
                let new = !self.engine.views.contains_key(&t.id);
                self.fresh |= new;
                if new {
                    let mut v = View::new(Make::default());
                    v.visible = true;
                    self.engine.views.insert(t.id, v);
                }
                match t.kind {
                    Kind::Trigger => {
                        let made = || (Popup::default(), t.id + 1);
                        let (p, _) = self.engine.popups.entry(t.id).or_insert_with(made);
                        p.opening = match t.own[0].round() as i32 {
                            0 => Opening::Stretch,
                            1 => Opening::Morph,
                            _ => Opening::Grow,
                        };
                        p.from_bottom = t.own[1] > 0.5;
                    }
                    Kind::Panel => self.lay(t, Rect { x, y, w, h }, radius),
                    Kind::Tabs => {
                        let tabs = self.engine.tabs.entry(t.id).or_default();
                        tabs.root = Some(Rect { x, y, w, h });
                        (tabs.color, tabs.surface) = ([0.0; 3], page);
                    }
                    _ => {}
                }
                if fresh {
                    self.dress(&t);
                }
                let Some(v) = self.engine.views.get_mut(&t.id) else {
                    return;
                };
                let moved = v.host != Some(host) || !v.visible;
                (v.host, v.visible) = (Some(host), true);
                self.fresh |= moved;
                if v.own && (new || moved) {
                    v.lens = v.layer.lens(&v.make, &host, v.stretch);
                } else if t.kind == Kind::Trigger && (new || moved) {
                    self.engine.remeasure(t.id);
                    if let Some((at, since)) = self.pressed.filter(|_| new && !self.by_key)
                        && (x..x + w).contains(&at[0])
                        && (y..y + h).contains(&at[1])
                    {
                        self.engine.bud(t.id, at, (now() - since).min(0.25));
                        // 这一帧就要亮着、涨着
                        self.engine.remeasure(t.id);
                    }
                }
            }
        }
    }

    /// 面板停在哪。
    fn lay(&mut self, t: Told, at: Rect, radius: f64) {
        let trigger = t.id - 1;
        let Some((p, _)) = self.engine.popups.get_mut(&trigger) else {
            return;
        };
        let [pad, items] = t.own;
        let to = Panel {
            at,
            radius,
            list: Rect {
                x: at.x + pad,
                y: at.y + pad,
                w: at.w - 2.0 * pad,
                h: at.h - 2.0 * pad,
            },
            items: items.max(0.0) as usize,
        };
        if p.panel.is_none() {
            // 这一帧按钮已经按没有面板画了，面板从下一帧开始，不然会盖住按钮上的字。
            p.panel = Some(to);
            p.late = p.grows();
            self.fresh = true;
        } else if p.panel != Some(to) {
            p.panel = Some(to);
            self.engine.remeasure(trigger);
        }
    }

    /// 边上映出的四周有多远、多大，那里面还有哪几块玻璃。
    fn mirror(&self, id: Id, m: &Lens, at: [f64; 4], dpr: f64, grow: f64) -> Option<Mirror> {
        let reach = m.around()?;
        let side = |v: f64| ((v + 2.0 * reach) * AROUND_SCALE).ceil().max(2.0) as u32;
        let far = reach * dpr * grow;
        let zone = [
            at[0] - far,
            at[1] - far,
            at[0] + at[2] + far,
            at[1] + at[3] + far,
        ];
        // 按钮和它打开的面板是一对，互相不映；分段选择的底和上面滑动的那块也是。
        let mine = self.engine.views.get(&id).and_then(|v| v.host);
        let own = |other: Id| {
            let its = self.engine.views.get(&other).and_then(|v| v.host);
            its.zip(mine).is_some_and(|(a, b)| {
                (a.x - b.x).abs() < 1.0
                    && (a.y - b.y).abs() < 1.0
                    && (a.w - b.w).abs() < 1.0
                    && (a.h - b.h).abs() < 1.0
            })
        };
        let near = self
            .seen
            .iter()
            .filter(|(other, (t, when))| {
                **other / 2 != id / 2 && !own(**other) && !t.kind.note() && *when >= self.drawn[1]
            })
            .filter_map(|(other, _)| self.body(*other, dpr))
            .filter(|(r, _)| {
                f64::from(r[0]) < zone[2]
                    && f64::from(r[2]) > zone[0]
                    && f64::from(r[1]) < zone[3]
                    && f64::from(r[3]) > zone[1]
            })
            .take(8)
            .collect();
        Some(Mirror {
            reach: reach * dpr,
            size: [side(m.width), side(m.height)],
            one: dpr / AROUND_SCALE,
            near,
        })
    }

    /// 这一帧画了的玻璃都在哪。
    fn bodies(&self) -> Vec<Room> {
        let now = self.seen.iter().filter(|(_, (_, at))| *at == self.frame);
        now.filter_map(|(id, _)| self.body(*id, self.engine.dpr))
            .map(|b| b.0)
            .collect()
    }

    /// 一块玻璃不动的时候占哪儿，像素；和它的圆角。
    fn body(&self, id: Id, dpr: f64) -> Option<(Room, f32)> {
        let h = self.engine.views.get(&id).filter(|v| v.lens.is_some())?;
        let h = h.host?;
        let (x, y, w, h_) = (h.x, h.y, h.w, h.h);
        let radius = h.corners[0].min(w / 2.0).min(h_ / 2.0) * dpr;
        Some((room(Rect { x, y, w, h: h_ }, dpr), radius as f32))
    }

    /// 分段选择的镜片底下：选中那格的底色，镜片变清多少就淡多少。
    fn under(&self, t: Told, m: &Lens, from: [f64; 4], dpr: f64) -> Option<Under> {
        let left = 1.0 - m.strength;
        if t.kind != Kind::Tabs || left <= 0.0 {
            return None;
        }
        let [r, g, b, a] = PICKED[usize::from(t.over || self.look.dark)];
        Some(Under {
            at: [
                from[0] + m.cx * dpr,
                from[1] + m.cy * dpr,
                m.hx * dpr,
                m.hy * dpr,
            ],
            radius: m.radius * dpr,
            color: [r, g, b, a * left as f32],
            laid: false,
            bare: Some(t.id),
        })
    }

    /// 分段选择上滑的那块停着，什么也没有；`t` 是它，或者它的 `Bare`。
    fn still(&self, t: Told) -> bool {
        let id = match t.kind {
            Kind::Tabs => t.id,
            Kind::Bare => t.own[0] as Id,
            _ => return false,
        };
        let v = self.engine.views.get(&id);
        v.is_none_or(|v| v.lens.is_none())
    }

    /// 这块玻璃这一帧要画的。
    fn shots(&mut self, t: Told, p: &Pane, into: &mut Vec<Shot>) {
        let dpr = self.engine.dpr;
        let clip = p.clip;
        // 收在能画的范围里；`cut` 是只画、或者不画的一块。
        let rooms = |at: [f64; 4], cut: Option<(Rect, bool)>| -> Vec<Room> {
            let lo = |v: f64, c: f32| v.floor().max(f64::from(c).floor()).max(0.0) as u32;
            let hi = |v: f64, c: f32| v.ceil().min(f64::from(c).ceil()).max(0.0) as u32;
            let all = [
                lo(at[0], clip[0]),
                lo(at[1], clip[1]),
                hi(at[0] + at[2], clip[2]),
                hi(at[1] + at[3], clip[3]),
            ];
            if all[2] <= all[0] || all[3] <= all[1] {
                return Vec::new();
            }
            let Some((r, only)) = cut else {
                return vec![all];
            };
            let hole = room(r, dpr);
            if only {
                let in_ = [
                    all[0].max(hole[0]),
                    all[1].max(hole[1]),
                    all[2].min(hole[2]),
                    all[3].min(hole[3]),
                ];
                return vec![in_];
            }
            around(all, hole).to_vec()
        };
        let zoom = zoom(p, dpr);
        match t.kind {
            Kind::Last => {}
            Kind::Bare if self.still(t) => {}
            Kind::Page | Kind::Bare => {
                let job = if t.kind == Kind::Page {
                    self.held = self.frame;
                    Job::Look
                } else {
                    Job::Bare(t.own[0] as Id)
                };
                let at = p.place.map(f64::from);
                into.push(Shot {
                    job,
                    at,
                    page: [at[0], at[1]],
                    grow: 1.0,
                    shown: 0.0,
                    rooms: Vec::new(),
                    mirror: None,
                    reach: 0.0,
                    whole: false,
                    keep: None,
                    hold: None,
                    under: Vec::new(),
                    off: [0; 2],
                });
            }
            Kind::Before | Kind::Fade => {
                let at = p.place.map(f64::from);
                into.push(Shot {
                    job: if t.kind == Kind::Before {
                        Job::Before
                    } else {
                        Job::Fade(t.own[0].clamp(0.0, 1.0) as f32)
                    },
                    at,
                    page: [at[0], at[1]],
                    grow: 1.0,
                    shown: 1.0,
                    rooms: rooms(at, None),
                    mirror: None,
                    reach: 0.0,
                    whole: false,
                    keep: None,
                    hold: None,
                    under: Vec::new(),
                    off: [0; 2],
                });
            }
            Kind::Mark | Kind::Soft => {
                let sigma = t.own[0] * dpr;
                if sigma <= 0.0 {
                    return;
                }
                let job = if t.kind == Kind::Mark {
                    // 糊了会往外散开
                    let [x, y, w, h] = p.place.map(f64::from);
                    let out = 2.5 * sigma + 2.0;
                    self.marked = [x - out, y - out, w + 2.0 * out, h + 2.0 * out];
                    Job::Mark
                } else {
                    Job::Soft {
                        sigma: sigma as f32,
                        seen: p.place.map(f64::from),
                        radius: p.radius,
                    }
                };
                let at = self.marked;
                into.push(Shot {
                    job,
                    page: [at[0], at[1]],
                    at,
                    grow: 1.0,
                    shown: 1.0,
                    rooms: rooms(at, None),
                    mirror: None,
                    reach: 0.0,
                    whole: false,
                    keep: None,
                    hold: None,
                    under: Vec::new(),
                    off: [0; 2],
                });
            }
            Kind::Slider | Kind::Switch | Kind::Check => {
                let (at, mix) = (self.engine.pointing(), self.engine.leaning());
                let accent = self.look.accent;
                let Some(k) = self.knobs.get_mut(&t.id) else {
                    return;
                };
                let u = k.uniforms(dpr, at, mix);
                // 开关的槽，和上面越来越浓的颜色（Switch.tsx）。滑块的由界面画。
                let mut under = Vec::new();
                if t.kind == Kind::Switch {
                    let [x, y, w, h] = p.place.map(f64::from);
                    let lit = k.filled()[1] as f32;
                    let groove = |[r, g, b]: Rgb, a: f32| Under {
                        at: [x + w / 2.0, y + h / 2.0, w / 2.0, h / 2.0],
                        radius: h / 2.0,
                        color: [r as f32, g as f32, b as f32, a * p.opacity],
                        laid: true,
                        bare: None,
                    };
                    under.push(groove(GROOVE[usize::from(k.dark)], 1.0));
                    if lit > 0.0 {
                        under.push(groove(accent, lit));
                    }
                }
                let c = k.canvas().map(|v| v * dpr);
                let size = u.uSize.map(f64::from);
                // 槽、填色和它是一体的，位置不取整。
                let at = [c[0], c[1], size[0], size[1]];
                into.push(Shot {
                    job: Job::Knob(Box::new(u)),
                    page: [c[0], c[1]],
                    at,
                    grow: 1.0,
                    shown: p.opacity,
                    rooms: rooms(at, None),
                    mirror: None,
                    reach: 16.0,
                    whole: false,
                    keep: None,
                    hold: None,
                    under,
                    off: [0; 2],
                });
            }
            _ => {
                // 设置窗口透出的是没压暗的页面；它里面的控件透出自己坐着的地方，不然在白卡片上像挖了个洞，
                // 直接看到后面的图（原版的玻璃一律透页面，它的对话框里没有这样的卡片）。
                let whole = self.held == self.frame && t.kind == Kind::Dialog;
                let before = into.len();
                let mut keep = None;
                let cast: &[Fallen] = match t.kind {
                    Kind::Dialog => &STANDS,
                    Kind::Toast => &DRIFTS,
                    Kind::Sheet => &LIES,
                    _ => &[],
                };
                if !cast.is_empty() {
                    let at = p.place.map(f64::from);
                    let radius = f64::from(p.radius);
                    into.extend(shadows(
                        cast,
                        at,
                        radius,
                        dpr * zoom,
                        1.0,
                        p.opacity,
                        &rooms,
                    ));
                }
                if t.kind == Kind::Panel
                    && let Some(k) = self.engine.carries.get(&(t.id - 1))
                {
                    if let Some((r, radius, alpha)) = k.shadow {
                        let dark = t.over || self.look.dark;
                        let cast: &[Fallen] = if dark { &SHADE_DARK } else { &SHADE };
                        let at = [r.x, r.y, r.w, r.h].map(|v| v * dpr);
                        into.extend(shadows(
                            cast,
                            at,
                            radius * dpr,
                            dpr,
                            alpha,
                            p.opacity,
                            &rooms,
                        ));
                    }
                    let trigger = self.engine.views.get(&(t.id - 1));
                    keep = trigger
                        .and_then(|v| v.lens.as_ref())
                        .map(|m| canvas(m, dpr))
                        .filter(|_| !whole)
                        .map(|at| (t.id - 1, hole(at)));
                }
                // 影子跟着它的玻璃一起画。
                into[before..].iter_mut().for_each(|s| s.whole = whole);
                let Some(v) = self.engine.views.get(&t.id) else {
                    return;
                };
                let (Some(m), Some(u)) = (&v.lens, self.engine.uniforms(t.id)) else {
                    return;
                };
                let from = canvas(m, dpr);
                let open = self.engine.popups.get(&t.id);
                let hold = open
                    .filter(|(p, _)| p.panel.is_some() && !whole)
                    .map(|_| (t.id, hole(from)));
                let mut at = from;
                (at[2], at[3]) = (
                    f64::from(u.uSize[0]) * m.scale,
                    f64::from(u.uSize[1]) * m.scale,
                );
                // 和浏览器一样，画布不动的时候落在整个像素上，再从那里挪、放大。
                if let Some(h) = v.host.filter(|_| v.own) {
                    let middle = [h.x + h.w / 2.0, h.y + h.h / 2.0].map(|v| v * dpr);
                    let c = [m.cx * dpr, m.cy * dpr];
                    for i in 0..2 {
                        let rest = middle[i] - c[i];
                        let moved = from[i] - middle[i] - (rest - middle[i]) * m.scale;
                        at[i] = middle[i] + moved + (rest.round() - middle[i]) * m.scale;
                    }
                } else {
                    (at[0], at[1]) = (at[0].round(), at[1].round());
                }
                let mut page = [from[0], from[1]];
                if (zoom - 1.0).abs() > 1e-6
                    && let Some(h) = v.host
                {
                    let middle = [h.x + h.w / 2.0, h.y + h.h / 2.0].map(|v| v * dpr);
                    for i in 0..2 {
                        at[i] = middle[i] + (at[i] - middle[i]) * zoom;
                        page[i] = middle[i] + (page[i] - middle[i]) * zoom;
                        at[i + 2] *= zoom;
                    }
                }
                let grow = m.scale * zoom;
                let thrifty = !self.look.bends;
                let texel = m.frost_texel(dpr, thrifty);
                into.push(Shot {
                    job: Job::Lens {
                        u: Box::new(u),
                        parts: m.parts(!v.near.is_empty(), texel > 0.0),
                        texel,
                        thrifty,
                    },
                    page,
                    at,
                    grow,
                    shown: p.opacity,
                    rooms: rooms(at, v.cut),
                    mirror: self.mirror(t.id, m, at, dpr, grow).filter(|_| !thrifty),
                    reach: m.around().unwrap_or(0.0) * dpr * grow + 16.0,
                    whole,
                    keep,
                    hold,
                    under: self.under(t, m, from, dpr).into_iter().collect(),
                    off: [0; 2],
                });
            }
        }
    }
}

fn room(r: Rect, dpr: f64) -> Room {
    [r.x, r.y, r.x + r.w, r.y + r.h].map(|v| (v * dpr).round().max(0.0) as u32)
}

/// 画布在窗口里：左、上、宽、高，像素。
fn canvas(m: &Lens, dpr: f64) -> [f64; 4] {
    [
        (m.screen[0] - m.cx * m.scale) * dpr,
        (m.screen[1] - m.cy * m.scale) * dpr,
        m.width * m.scale * dpr,
        m.height * m.scale * dpr,
    ]
}

/// 画布占的整个像素。
fn hole([x, y, w, h]: [f64; 4]) -> Room {
    [x, y, x + w, y + h].map(|v| v.max(0.0).round() as u32)
}

/// 分段选择里选中那格的颜色，浅色和深色，和 `look.slint` 的 `picked` 一样。
/// 原版（glass-tabs.tsx 的 `highlight`）是盖一层黑，深色里几乎看不出选中了哪个，改成了比别的亮。
const PICKED: [[f32; 4]; 2] = [[1.0; 4], [1.0, 1.0, 1.0, 61.0 / 255.0]];

/// 开关的槽，浅色和深色：#c6c5c9、#34353b。
const GROOVE: [Rgb; 2] = [
    [198.0 / 255.0, 197.0 / 255.0, 201.0 / 255.0],
    [52.0 / 255.0, 53.0 / 255.0, 59.0 / 255.0],
];

/// 一层影子（CSS 的 box-shadow）：往下多少、模糊多少、多深。
type Fallen = [f64; 3];
/// 面板底下的（glass-popup.tsx 的 `data-glass-card-shadow`），浅色和深色。
const SHADE: [Fallen; 2] = [[20.0, 48.0, 0.105], [3.0, 10.0, 0.045]];
const SHADE_DARK: [Fallen; 1] = [[22.0, 55.0, 0.34]];
/// 对话框：前一层是它自己的（glass-dialog.tsx），后两层是卡片的（glass-card.tsx 的 `SHADOW`）。
const STANDS: [Fallen; 3] = [[28.0, 70.0, 0.16], [16.5, 36.0, 0.08], [26.4, 55.9, 0.08]];
/// 菜单的下一层、右键菜单、页面边上的板子：都是一张卡片，用的就是卡片的 `SHADOW`。
const LIES: [Fallen; 2] = [[16.5, 36.0, 0.08], [26.4, 55.9, 0.08]];
/// 提示条（glass-toast.tsx）。
const DRIFTS: [Fallen; 1] = [[10.0, 30.0, 0.1]];

/// `at` 和 `radius` 是像素，`dpr` 是影子的一个界面像素有几个像素。
fn shadows(
    all: &[Fallen],
    at: [f64; 4],
    radius: f64,
    dpr: f64,
    alpha: f64,
    shown: f32,
    rooms: &dyn Fn([f64; 4], Option<(Rect, bool)>) -> Vec<Room>,
) -> Vec<Shot> {
    all.iter()
        .filter(|_| alpha > 0.0)
        .map(|[down, blur, deep]| {
            // CSS 的模糊是标准差的两倍。
            let sigma = blur / 2.0 * dpr;
            let out = 3.0 * sigma + down * dpr;
            let wide = [
                at[0] - out,
                at[1] - out,
                at[2] + 2.0 * out,
                at[3] + 2.0 * out,
            ];
            Shot {
                job: Job::Cast {
                    sigma: sigma as f32,
                    radius: radius as f32,
                    down: (down * dpr) as f32,
                    alpha: (deep * alpha) as f32,
                },
                page: [at[0], at[1]],
                at,
                grow: 1.0,
                shown,
                rooms: rooms(wide, None),
                mirror: None,
                reach: 0.0,
                whole: false,
                keep: None,
                hold: None,
                under: Vec::new(),
                off: [0; 2],
            }
        })
        .collect()
}

/// 外面一层把它放大了几倍。
fn zoom(p: &Pane, dpr: f64) -> f64 {
    let k = f64::from(p.scale) / dpr;
    if (k - 1.0).abs() < 1e-4 || k < 1e-3 {
        1.0
    } else {
        k
    }
}

fn carried(k: &Carry, p: &Popup) -> Moves {
    let mut to = at_rest();
    let f = |v: f64| v as f32;
    (to.x, to.y) = (f(k.ride[0]), f(k.ride[1]));
    (to.zoom_x, to.zoom_y) = (f(k.zoom[0]), f(k.zoom[1]));
    (to.out, to.items, to.soft) = (f(k.out), f(k.items), f(k.soft));
    if let Some([t, r, b, l, round, _]) = k.clip {
        to.cut = true;
        (to.top, to.right, to.bottom, to.left) = (f(t), f(r), f(b), f(l));
        to.round = f(round);
    }
    to.alive = p.wanted || !p.gone;
    to
}

#[derive(Default)]
struct Glazier {
    easel: Easel,
}

impl glass::Glass for Glazier {
    fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        window: &wgpu::TextureView,
        target: &wgpu::TextureView,
        panes: &[Pane],
    ) -> Option<wgpu::CommandBuffer> {
        on(|s| {
            super::prepare(device, s.look.bends);
            paint(s, &mut self.easel, device, queue, [window, target], panes)
        })
    }

    /// 分段选择上滑的那块，停着的时候什么也没有：不用等底下的字画好，旁边的就能一起画。
    fn rests(&mut self, p: &Pane) -> bool {
        told(p).is_some_and(|t| on(|s| s.still(t)))
    }
}

fn paint(
    stage: &mut Stage,
    easel: &mut Easel,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    on: [&wgpu::TextureView; 2],
    panes: &[Pane],
) -> Option<wgpu::CommandBuffer> {
    let panes: Vec<(Told, Pane)> = panes.iter().filter_map(in_window).collect();
    let mut all: Vec<(Told, &Pane)> = panes.iter().map(|(t, p)| (*t, p)).collect();
    let mut enc = device.create_command_encoder(&Default::default());
    let mut any = false;
    // 叠在一起的分先后；别的都放在一起画，取画面、缩小只要做一遍。
    while !all.is_empty() {
        let mut now = Vec::new();
        let mut later: Vec<(Told, &Pane)> = Vec::new();
        for one in all {
            // 面板停下来的地方挨不着它的按钮，可是它从按钮里长出来，要看得到按钮上的光。
            let from = |u: &Told| {
                one.0.kind == Kind::Panel
                    && u.kind == Kind::Trigger
                    && u.id + 1 == one.0.id
                    && stage.grows(u.id)
            };
            let over =
                |under: &[(Told, &Pane)]| under.iter().any(|u| overlap(u.1, one.1) || from(&u.0));
            if over(&now) || over(&later) {
                later.push(one);
            } else {
                now.push(one);
            }
        }
        if now.iter().any(|(t, _)| t.kind == Kind::Last) {
            let bodies = stage.bodies();
            any |= easel
                .leave(&mut enc, on[0], !stage.moving, &bodies)
                .is_some();
        } else {
            for (t, p) in &now {
                stage.place(*t, p);
            }
            let mut shots = Vec::new();
            for (t, p) in &now {
                let before = shots.len();
                stage.shots(*t, p, &mut shots);
                if let Some(off) = p.layer.filter(|_| !inks(t.kind)) {
                    for s in &mut shots[before..] {
                        s.off = off.map(|v| v as i32);
                    }
                }
            }
            // 滚到外面去、一点也露不出来的不用画。
            shots.retain(|s| !s.rooms.is_empty() || s.hold.is_some() || s.job.noted());
            // 透出页面的和透出窗口的取的不是同一张画面，一批画完再画另一批。
            let (whole, now): (Vec<_>, Vec<_>) = shots.into_iter().partition(|s| s.whole);
            for shots in [whole, now].iter().filter(|s| !s.is_empty()) {
                any |= easel.draw(device, queue, &mut enc, on, shots).is_some();
            }
        }
        all = later;
    }
    any.then(|| enc.finish())
}

/// 只管画上去的字的那两种：不看底下的玻璃。
fn inks(kind: Kind) -> bool {
    matches!(kind, Kind::Mark | Kind::Soft)
}

/// 整个淡出来的、裁了圆角的东西先画在自己的一张图（图层）里，再盖到窗口上。里面的玻璃透出的是窗口上垫在
/// 下面的，所以按它在窗口的哪儿来算，画的时候再挪回图层里。
fn in_window(p: &Pane) -> Option<(Told, Pane)> {
    let (t, mut p) = (told(p)?, *p);
    if let Some(by) = &mut p.layer {
        // 滑着的那块看的是底下的字，字在图层里，取不到。
        if matches!(t.kind, Kind::Tabs | Kind::Bare | Kind::Before | Kind::Fade) {
            return None;
        }
        *by = by.map(f32::round);
        if !inks(t.kind) {
            let [x, y] = *by;
            let ([left, top, ..], [l, t, r, b]) = (&mut p.place, &mut p.clip);
            for v in [left, l, r] {
                *v += x;
            }
            for v in [top, t, b] {
                *v += y;
            }
        }
    }
    Some((t, p))
}

fn overlap(a: &Pane, b: &Pane) -> bool {
    let ([x, y, w, h], [left, top, wide, tall]) = (a.place, b.place);
    left < x + w && x < left + wide && top < y + h && y < top + tall
}

/// 另起的一套，和窗口里的互不相干：在后台量显卡、检查画得对不对时用。
pub struct Trial {
    stage: Stage,
    easel: Easel,
    dpr: f64,
    window: [f64; 2],
    look: Look,
}

impl Trial {
    pub fn new(size: (u32, u32), dpr: f64, look: Look) -> Trial {
        let window = [size.0, size.1].map(|v| f64::from(v) / dpr);
        Trial {
            stage: Stage::default(),
            easel: Easel::default(),
            dpr,
            window,
            look,
        }
    }

    /// 画一帧。`batches` 里每一批互相不重叠，后面的盖在前面的上面。
    pub fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &wgpu::TextureView,
        batches: &[&[Pane]],
    ) -> Vec<wgpu::CommandBuffer> {
        self.stage.step(self.dpr, self.window, self.look, true);
        let (stage, easel) = (&mut self.stage, &mut self.easel);
        batches
            .iter()
            .filter_map(|b| paint(stage, easel, device, queue, [target; 2], b))
            .collect()
    }
}

#[cfg(test)]
impl Trial {
    /// 画进图层，底下是 `on` 的前一张。
    pub fn lay(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        on: [&wgpu::TextureView; 2],
        panes: &[Pane],
    ) -> Option<wgpu::CommandBuffer> {
        self.stage.step(self.dpr, self.window, self.look, true);
        paint(&mut self.stage, &mut self.easel, device, queue, on, panes)
    }
}

/// 一块玻璃在 `Pane` 里怎么写，和 `ui/glass.slint` 的 `Glass` 一样。
#[derive(Clone, Copy, Debug)]
pub enum Sort {
    Button,
    #[cfg(test)]
    Card,
    Sheet,
}

/// `id` 要是偶数。
pub fn pane(id: u32, sort: Sort, place: [f32; 4], radius: f32, window: (u32, u32)) -> Pane {
    let kind = match sort {
        Sort::Button => Kind::Button,
        #[cfg(test)]
        Sort::Card => Kind::Card,
        Sort::Sheet => Kind::Sheet,
    };
    let n = KINDS.iter().position(|k| *k == kind).unwrap_or(0) * 4;
    Pane {
        kind: FIRST + id as f32,
        place,
        radius,
        more: [n as f32, 0.0, 0.0],
        scale: 1.0,
        opacity: 1.0,
        clip: [0.0, 0.0, window.0 as f32, window.1 as f32],
        layer: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(id: Id, kind: Kind) -> Told {
        Told {
            id,
            kind,
            over: false,
            accent: false,
            own: [0.0; 2],
        }
    }

    /// 面板收好、从界面上拿掉以后，按钮还在原来那块玻璃上：轻轻涨一下再停下来，还被指着的一直涨着。
    #[test]
    fn a_button_swells_once_its_panel_is_back() {
        let (button, list) = (told(2, Kind::Trigger), told(3, Kind::Panel));
        let at = |t: &Told| {
            let place = match t.kind {
                Kind::Panel => [100.0, 140.0, 200.0, 160.0],
                _ => [100.0, 100.0, 200.0, 32.0],
            };
            pane(t.id, Sort::Button, place, 16.0, (800, 600))
        };
        for pointed in [false, true] {
            let mut s = Stage::default();
            let mut clock = 0.0;
            let mut frame = |s: &mut Stage, shown: &[Told]| {
                clock += 1.0 / 60.0;
                CLOCK.set(Some(clock));
                s.step(1.0, [800.0, 600.0], Look::default(), false);
                for t in shown {
                    s.place(*t, &at(t));
                }
                let (p, _) = s.engine.popups.get(&button.id).expect("按钮在");
                (p.shut(), p.grow())
            };
            frame(&mut s, &[button]);
            if pointed {
                s.engine.enter(button.id);
            }
            let (p, _) = s.engine.popups.get_mut(&button.id).expect("按钮在");
            (p.wanted, p.gone) = (true, false);
            for _ in 0..90 {
                frame(&mut s, &[button, list]);
            }
            let (p, _) = s.engine.popups.get_mut(&button.id).expect("按钮在");
            p.wanted = false;
            let closed = (0..120).any(|_| frame(&mut s, &[button, list]).0);
            assert!(closed, "面板没有收好");
            let after: Vec<f64> = (0..120).map(|_| frame(&mut s, &[button]).1).collect();
            let most = after.iter().copied().fold(1.0, f64::max);
            assert!(most > 1.005, "没有涨：{most}");
            let last = after[119];
            assert_eq!(last > 1.005, pointed, "停在 {last}");
        }
        CLOCK.set(None);
    }

    /// 贴着窗口角的整条：指着也不放大，离窗口的边一直一样远。别的按钮照样涨。
    #[test]
    fn a_firm_bar_never_swells() {
        for firm in [false, true] {
            let mut bar = told(2, Kind::Button);
            bar.own[0] = f32::from(u8::from(firm)).into();
            let mut s = Stage::default();
            let mut most = 1.0_f64;
            for i in 0..90 {
                CLOCK.set(Some(f64::from(i) / 60.0));
                s.step(1.0, [800.0, 600.0], Look::default(), false);
                s.place(
                    bar,
                    &pane(
                        bar.id,
                        Sort::Button,
                        [8.0, 540.0, 784.0, 52.0],
                        16.0,
                        (800, 600),
                    ),
                );
                if i == 1 {
                    s.hover(bar.id, true);
                }
                most = most.max(s.engine.views[&bar.id].layer.grow());
            }
            assert_eq!(most > 1.005, !firm, "{most}");
        }
        CLOCK.set(None);
    }
}
