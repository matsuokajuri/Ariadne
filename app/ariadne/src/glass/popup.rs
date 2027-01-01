//! 从按钮里长出来的面板：菜单、下拉、气泡。按钮的玻璃和面板是同一块，拉开、断开、合上都是它在动。
//! 逐行照搬 liquid-glass 的 glass-popup.tsx（三种开法：拉丝、变形、生长）。

use std::f64::consts::TAU;

use super::layer::Host;
use super::press::Stretch;
use super::spring::{
    GLOW, GLOW_SMALL, Glow, MORPH_GLOW, MORPH_GLOW_SMALL, Spring, Tune, lerp, smooth, springs,
    tune, unit,
};
use super::surface::{self, FROST, PANEL_DARK, Surface};
use super::view::{
    Blob, DESIGN_HEIGHT, Droplet, Glowing, Halo, Lens, Material, Refraction, Rgb, Tuning,
};

const TINT: f64 = 0.6;
/// 面板那种玻璃（CARD）。
mod card {
    pub const TINT: f64 = 0.6;
    pub const BLUR: f64 = 10.25;
    pub const FROST_MIX: f64 = 0.89;
    pub const FROST_EDGE: f64 = 1.15;
    pub const SATURATION: f64 = 1.5;
    pub const BEND_CURVE: f64 = 12.0;
    pub const BEND_DEPTH: f64 = 0.7;
}
const FACE_SPREAD: f64 = 56.0;
const TRIGGER_PAD: f64 = 16.0;
const SEAM_ROOM: f64 = 4.0;
const PAD: f64 = 28.0;
const PAD_BOTTOM: f64 = 56.0;
const LAST_STAGGERED_PLACE: f64 = 7.0;
const LIST_OUT: f64 = 0.07;
const ATTACH: Tune = tune(28.0, 1.0);
const LET_GO: Tune = tune(16.0, 1.0);
const NEAR_EDGE: f64 = 0.3;
const PRESS_SCALE: f64 = 1.08;
const HOVER_SCALE: f64 = 1.04;
const HOVER_GROW: f64 = 0.08;
const MAX_GROW_PX: f64 = 6.0;
const SETTLE: f64 = 0.16;
const MAX_STRETCH: f64 = 1.06;

/// 拉丝（GOOEY）。
mod gooey {
    pub const WEIGHT: f64 = 6.0;
    pub const OPEN_SPEED: f64 = 11.0;
    pub const OPEN_DAMPING: f64 = 1.0;
    pub const CLOSE_SPEED: f64 = 26.0;
    pub const DETACH_AT: f64 = 0.1;
    pub const SNAP_SPEED: f64 = 5.6;
    pub const NECK_SOFTNESS: f64 = 50.0;
    pub const NECK_PULL: f64 = 11.0;
    pub const KICK: f64 = 6.0;
    pub const RECOIL_SPEED: f64 = 4.0;
    pub const RECOIL_DAMPING: f64 = 1.0;
    pub const TRIGGER_JOLT: f64 = 0.0;
    pub const PANEL_JOLT: f64 = 0.0;
    pub const TRIGGER_SAG: f64 = 6.0;
    pub const ITEMS_AT: f64 = 0.85;
    pub const ITEMS_GAP: f64 = 0.06;
    pub const ITEMS_FADE: f64 = 0.22;
    pub const SMALL_NECK_SOFTNESS: f64 = 14.0;
    pub const SMALL_EDGE_FADE: f64 = 1.0;
    pub const SMALL_EDGE_REACH: f64 = 0.5;
    pub const SMALL_NECK: f64 = 0.6;
    pub const SMALL_NECK_WIDE: f64 = 1.2;
}

/// 变形（MORPH）。
mod morph {
    pub const OPEN_SPEED: f64 = 30.0;
    pub const OPEN_DAMPING: f64 = 1.0;
    pub const CROSS_SPEED: f64 = 16.0;
    pub const CROSS_DAMPING: f64 = 0.58;
    pub const CALM_SPEED: f64 = 12.0;
    pub const LABEL_OUT: f64 = 0.02;
    pub const CONTENT_FADE: f64 = 0.75;
    pub const CONTENT_BLUR: f64 = 5.5;
    pub const ZOOM: f64 = 1.0;
    pub const SEED: f64 = 1.0;
    pub const CORNERS_FROM: f64 = 0.3;
    pub const WEIGHT: f64 = 8.0;
    pub const KICK: f64 = 8.0;
    pub const SWING_SPEED: f64 = 17.5;
    pub const SWING_DAMPING: f64 = 0.6;
    pub const THROW: f64 = 80.0;
    pub const OPEN_DELAY: f64 = 0.1;
    pub const DROP: f64 = 60.0;
    pub const DROP_DELAY: f64 = 0.2;
    pub const DROP_SPEED: f64 = 9.0;
    pub const DROP_DAMPING: f64 = 1.0;
    pub const CLOSE_SPEED: f64 = 14.0;
    pub const CLOSE_FADE: f64 = 0.12;
    pub const CLOSE_GLOW_REACH: f64 = 1.0;
    pub const FROST_FROM: f64 = 0.0;
    pub const FROST_TO: f64 = 0.05;
}

/// 生长（MENU）。
mod menu {
    pub const OPEN: [f64; 2] = [0.94, 0.18];
    pub const CLOSE: [f64; 2] = [0.56, 0.1];
    pub const REACH: [f64; 2] = [0.43, 0.47];
    pub const SIZE: [f64; 2] = [0.33, 0.0];
    pub const REACH_ACROSS: [f64; 2] = [0.54, 0.28];
    pub const SIZE_ACROSS: [f64; 2] = [0.58, 0.2];
    pub const ROUND: f64 = 0.5;
    pub const ROUND_FROM: f64 = 0.55;
    pub const ROUND_UNTIL: f64 = 0.85;
    pub const LABEL_FROM: f64 = 0.01;
    pub const LABEL_TO: f64 = 0.12;
    pub const LABEL_BLUR: f64 = 3.0;
    pub const CONTENT_FROM: f64 = 0.3;
    pub const CONTENT_TO: f64 = 0.7;
    pub const CLOSE_FADE: f64 = 0.12;
    pub const CONTENT_BLUR: f64 = 8.0;
    pub const CONTENT_ZOOM: f64 = 0.22;
    pub const CONTENT_ZOOM_FROM: f64 = 0.45;
    pub const FROST_FROM: f64 = 0.0;
    pub const FROST_TO: f64 = 0.3;
}

/// 快档（QUICK）：开、合各快多少（生长那种是直接给时长）。
const QUICK_STRETCH: [f64; 2] = [2.12, 1.12];
const QUICK_MORPH: [f64; 2] = [3.4, 2.08];
const QUICK_MENU: [f64; 2] = [0.4, 0.27];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Opening {
    Stretch,
    Morph,
    #[default]
    Grow,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    fn right(&self) -> f64 {
        self.x + self.w
    }
    fn bottom(&self) -> f64 {
        self.y + self.h
    }
    fn mid(&self) -> [f64; 2] {
        [self.x + self.w / 2.0, self.y + self.h / 2.0]
    }
}

/// 打开的面板：停在哪、圆角多大、里面的列表在哪、有几行。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Panel {
    pub at: Rect,
    pub radius: f64,
    pub list: Rect,
    pub items: usize,
}

#[derive(Clone, Copy, Debug, Default)]
struct Moment {
    t: f64,
    open: f64,
    bridge: f64,
    rc: f64,
    reveal: f64,
    snapped: bool,
}

#[derive(Clone, Debug, Default)]
#[allow(clippy::struct_excessive_bools)]
pub struct Popup {
    pub opening: Opening,
    /// 变形时往下落还是往上起。
    pub from_bottom: bool,
    pub quick: bool,
    pub kind: Surface,
    pub host: Option<Host>,
    pub panel: Option<Panel>,
    /// 该开着。
    pub wanted: bool,
    pub hovered: bool,
    pub pressed: bool,
    pub held: bool,
    /// 用键盘开的：不要动画。
    pub by_key: bool,
    /// 晚了一帧才有面板：下一帧多走一步，和按下的那一帧就动的一样快。
    pub late: bool,

    open: Spring,
    bridge: Spring,
    recoil: Spring,
    cross: Spring,
    calm: Spring,
    edge_a: Spring,
    size_a: Spring,
    edge_x: Spring,
    size_x: Spring,
    waited: f64,
    drop: Spring,
    landed: bool,
    sw_press: Spring,
    sw_x: Spring,
    sw_y: Spring,
    sw_scale: Option<Spring>,
    glow: Spring,
    glow_spread: Spring,
    glow_at: [f64; 2],
    glow_hold: f64,
    glow_wide: bool,
    glow_list: bool,
    glow_level: f64,
    glow_small: f64,
    was_open: bool,
    settle: f64,
    not_shut: bool,
    pub moving: bool,
    joined: bool,
    was_joined: bool,
    pushed: bool,
    snapped: bool,
    rec: Vec<Moment>,
    rec_t: f64,
    rewind: Option<f64>,
    panel_drawn: bool,
    dir: f64,
    reveal: f64,
    out: f64,
    /// 合完了，可以把面板拿掉。
    pub gone: bool,
}

/// 面板里的字、按钮上的字该怎么跟着动。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Carry {
    /// 按钮上的字：上下晃多少、横竖缩放、多显、多糊。
    pub sway: [f64; 3],
    pub label: f64,
    pub label_blur: f64,
    /// 列表：挪多少、缩放、裁成什么框（上右下左和圆角，已换回列表自己的大小）、多糊、多显。
    pub ride: [f64; 2],
    pub zoom: [f64; 2],
    pub clip: Option<[f64; 6]>,
    pub soft: f64,
    pub out: f64,
    /// 一行行出来时走到第几秒。
    pub items: f64,
    /// 面板底下的影子：框和圆角、多深。
    pub shadow: Option<(Rect, f64, f64)>,
}

impl Default for Carry {
    fn default() -> Self {
        Self {
            sway: [0.0, 1.0, 1.0],
            label: 1.0,
            label_blur: 0.0,
            ride: [0.0; 2],
            zoom: [1.0; 2],
            clip: None,
            soft: 0.0,
            out: 0.0,
            items: 0.0,
            shadow: None,
        }
    }
}

/// 糊得不到这么多物理像素就不糊。
const SOFT_MIN: f64 = 2.0;

fn reveal_end(place: f64) -> f64 {
    place.min(LAST_STAGGERED_PLACE) * gooey::ITEMS_GAP + gooey::ITEMS_FADE
}

struct Body {
    cx: f64,
    cy: f64,
    hx: f64,
    hy: f64,
}

#[derive(Clone, Copy)]
struct Shaped {
    cx: f64,
    cy: f64,
    hx: f64,
    hy: f64,
    r: f64,
}

struct Lighting {
    x: f64,
    y: f64,
    r: f64,
    amount: f64,
    on_blob: bool,
    spill: f64,
}

/// 量好的一帧。
pub struct Shape {
    a: Rect,
    c: Option<Rect>,
    sc: f64,
    stretch: Stretch,
    body: Body,
    blob: Option<Blob>,
    t: f64,
    card: f64,
    out: f64,
    sway: [f64; 3],
    ride: f64,
    lit: Option<Lighting>,
    morph: Option<(Shaped, [f64; 2])>,
    grown: Option<(Shaped, bool, f64)>,
    parted: bool,
}

impl Shape {
    /// 面板还和按钮连着。
    pub fn together(&self) -> bool {
        !self.parted && self.morph.is_none()
    }
}

impl Popup {
    fn way(&self) -> f64 {
        if self.from_bottom { -1.0 } else { 1.0 }
    }

    fn sw_scale(&self) -> Spring {
        self.sw_scale.unwrap_or(Spring::at(1.0))
    }

    /// 按钮整个放大多少。
    pub fn grow(&self) -> f64 {
        self.sw_scale().x
    }

    /// 关好了，按钮就能像普通按钮那样被拖着走。
    pub fn shut(&self) -> bool {
        !self.wanted && self.open.x < 0.004
    }

    fn max_scale(&self) -> f64 {
        1.0 + (2.0 * MAX_GROW_PX) / self.host.map_or(1.0, |h| h.w).max(1.0)
    }

    fn morphs(&self) -> bool {
        self.opening == Opening::Morph
    }

    pub fn grows(&self) -> bool {
        self.opening == Opening::Grow
    }

    fn glow_tune(&self) -> Glow {
        if self.morphs() {
            Glow::between(MORPH_GLOW, MORPH_GLOW_SMALL, self.glow_small)
        } else {
            Glow::between(GLOW, GLOW_SMALL, self.glow_small)
        }
    }

    /// 亮一下。`at` 相对按钮此刻的正中；`shown` 是按钮此刻看上去的大小。
    fn light(&mut self, at: [f64; 2], gain: f64, in_list: bool, wide: bool) {
        let Some(host) = self.host else { return };
        if self.grows() && in_list {
            return;
        }
        if self.glow.x < 0.08 {
            self.glow_spread = Spring::at(0.0);
        }
        self.glow_at = at;
        self.glow_small = smallness(host.w, host.h);
        let t = self.glow_tune();
        let more = gain * if in_list { t.select } else { 1.0 };
        self.glow_level = (self.glow.x.max(0.0) + more).min(t.stack);
        self.glow_wide = wide && !self.grows();
        self.glow_list = in_list;
        self.glow_hold = t.hold;
    }

    /// 按在按钮上（`at` 相对按钮此刻的正中，`shown` 是它此刻的大小）。
    pub fn press(&mut self, at: [f64; 2], shown: [f64; 2]) {
        self.pressed = true;
        let at = [0, 1].map(|i| at[i].clamp(-shown[i] / 2.0, shown[i] / 2.0));
        let wide = !self.wanted;
        self.light(at, 1.0, false, wide);
    }

    /// 在面板里选了一行（`at` 是窗口里的位置）。
    pub fn pick_at(&mut self, at: [f64; 2]) {
        let Some([x, y]) = self.host.map(|h| h.middle()) else {
            return;
        };
        self.light([at[0] - x, at[1] - y], 1.0, true, false);
    }

    fn step_glow(&mut self, dt: f64) -> bool {
        let opening = self.glow_wide && self.wanted;
        let t = self.glow_tune();
        let on = if opening {
            self.open.x < t.cover_until
        } else {
            self.pressed || self.held || self.glow_hold > 0.0
        };
        self.glow_hold = (self.glow_hold - dt).max(0.0);
        let speed = match (on, opening) {
            (true, _) => t.rise_speed,
            (_, true) => t.cover_fade_speed,
            _ => t.fade_speed,
        };
        let to = if on { self.glow_level } else { 0.0 };
        let a = self.glow.step(to, tune(speed, 1.0), dt);
        let wide = f64::from(u8::from(on || self.glow.x > 0.004));
        let b = self.glow_spread.step(wide, tune(t.spread_speed, 1.0), dt);
        self.glow_hold > 0.0 || a || (b && self.glow.x > 0.004)
    }

    fn step_swell(&mut self, dt: f64, still: bool) -> bool {
        let shut = self.shut();
        if still {
            (self.sw_press, self.sw_x, self.sw_y) = Default::default();
            self.sw_scale = None;
            (self.glow, self.glow_spread) = Default::default();
            (self.glow_hold, self.settle) = (0.0, 0.0);
            self.not_shut = !shut;
            return false;
        }
        if shut && self.not_shut && !self.morphs() {
            self.settle = SETTLE;
        }
        self.not_shut = !shut;
        let greeting = self.settle > 0.0;
        self.settle = (self.settle - dt).max(0.0);
        let hov = f64::from(u8::from((self.hovered || greeting) && shut));
        let down = (self.pressed || self.held) && shut;
        let target = if down {
            PRESS_SCALE.min(self.max_scale())
        } else if hov > 0.0 {
            HOVER_SCALE.min(self.max_scale())
        } else {
            1.0
        };
        let a = self
            .sw_press
            .step(f64::from(u8::from(down)), springs::PRESS, dt);
        let b = self.sw_x.step(hov, springs::HOVER_X, dt);
        let c = self.sw_y.step(hov, springs::HOVER_Y, dt);
        let mut scale = self.sw_scale();
        let d = scale.step(target, springs::PRESS, dt);
        self.sw_scale = Some(scale);
        let e = self.step_glow(dt);
        a || b || c || d || e || greeting
    }

    fn step_items(&mut self, goal: bool, dt: f64, still: bool, fixed: Option<f64>) -> bool {
        let Some(panel) = self.panel else {
            return false;
        };
        let to = f64::from(u8::from(goal));
        if self.grows() || self.morphs() {
            let (from, until, x, fade) = if self.grows() {
                (
                    menu::CONTENT_FROM,
                    menu::CONTENT_TO,
                    self.open.x,
                    menu::CLOSE_FADE,
                )
            } else {
                (0.0, morph::CONTENT_FADE, self.calm.x, morph::CLOSE_FADE)
            };
            let follows = if still {
                to
            } else {
                smooth(from, until, unit(x))
            };
            self.out = if !still && !goal {
                follows.min((self.out - dt / fade).max(0.0))
            } else {
                follows
            };
            self.reveal = if self.out > 0.0 { 99.0 } else { 0.0 };
            return false;
        }
        if let Some(reveal) = fixed {
            self.reveal = reveal;
            self.out = (self.out - dt / LIST_OUT).max(0.0);
        } else if still {
            self.reveal = if goal { 99.0 } else { 0.0 };
            self.out = to;
        } else if goal {
            self.out = 1.0;
            if self.open.x > gooey::ITEMS_AT {
                self.reveal = (self.reveal + dt).min(99.0);
            }
        } else {
            self.out = (self.out - dt / LIST_OUT).max(0.0);
            if self.out == 0.0 {
                self.reveal = 0.0;
            }
        }
        if goal {
            self.reveal < reveal_end(panel.items as f64)
        } else {
            self.out > 0.0
        }
    }

    fn advance(&mut self, mut dt: f64, still: bool) -> bool {
        let goal = self.wanted;
        let to = f64::from(u8::from(goal));
        let live = self.panel.is_some();
        if still {
            for s in [
                &mut self.open,
                &mut self.cross,
                &mut self.calm,
                &mut self.drop,
                &mut self.edge_a,
                &mut self.size_a,
                &mut self.edge_x,
                &mut self.size_x,
            ] {
                *s = Spring::at(to);
            }
            (self.bridge, self.recoil) = Default::default();
            self.step_items(goal, dt, true, None);
            self.rec.clear();
            self.rewind = None;
            self.gone = !goal;
            self.moving = false;
            return false;
        }
        if goal {
            self.gone = false;
        }
        if goal && self.open.x == 0.0 && !self.pushed {
            if !self.pressed && self.glow_hold == 0.0 && self.glow.x < 0.08 {
                self.light([0.0; 2], 1.0, false, true);
            }
            self.rec.clear();
            self.rec_t = 0.0;
        }
        match self.opening {
            Opening::Grow => self.advance_grow(dt, goal, live),
            Opening::Morph => {
                if self.quick {
                    dt *= QUICK_MORPH[usize::from(!goal)];
                }
                self.advance_morph(dt, goal)
            }
            Opening::Stretch => {
                if self.quick {
                    dt *= QUICK_STRETCH[usize::from(!goal)];
                }
                self.advance_stretch(dt, goal, live)
            }
        }
    }

    fn advance_grow(&mut self, dt: f64, goal: bool, live: bool) -> bool {
        self.pushed = goal;
        let to = f64::from(u8::from(goal));
        if goal && !live {
            self.moving = true;
            return true;
        }
        let of = |period: f64, bounce: f64| tune(TAU / period.max(0.05), 1.0 - bounce);
        let spring = match (goal, self.quick) {
            (true, false) => of(menu::OPEN[0], menu::OPEN[1]),
            (true, true) => of(QUICK_MENU[0], menu::OPEN[1]),
            (false, false) => of(menu::CLOSE[0], menu::CLOSE[1]),
            (false, true) => of(QUICK_MENU[1], menu::CLOSE[1]),
        };
        let pace = if self.quick {
            QUICK_MENU[0] / menu::OPEN[0]
        } else {
            1.0
        };
        let own = |[period, bounce]: [f64; 2]| {
            if goal {
                of(period * pace, bounce)
            } else {
                spring
            }
        };
        self.moving = self.open.step(to, spring, dt)
            | self.edge_a.step(to, own(menu::REACH), dt)
            | self.size_a.step(to, own(menu::SIZE), dt)
            | self.edge_x.step(to, own(menu::REACH_ACROSS), dt)
            | self.size_x.step(to, own(menu::SIZE_ACROSS), dt);
        self.step_items(goal, dt, false, None);
        if !goal && self.open.x <= 0.012 && self.open.v.abs() <= 0.15 {
            (self.open, self.edge_a, self.size_a) = Default::default();
            (self.edge_x, self.size_x) = Default::default();
            if !self.landed {
                self.landed = true;
                self.step_items(false, dt, true, None);
                self.gone = true;
            }
            self.moving = false;
        } else {
            self.landed = false;
        }
        self.moving
    }

    fn advance_morph(&mut self, dt: f64, goal: bool) -> bool {
        let to = f64::from(u8::from(goal));
        let back = tune(morph::CLOSE_SPEED, 1.0);
        if goal && !self.pushed {
            self.pushed = true;
            if self.open.x > 0.02 {
                self.waited = morph::OPEN_DELAY.max(morph::DROP_DELAY);
            } else {
                self.waited = 0.0;
                self.recoil.v += morph::KICK / morph::WEIGHT;
            }
        }
        if !goal {
            self.pushed = false;
        }
        let held = goal && self.waited < morph::OPEN_DELAY;
        if goal {
            self.waited += dt;
        }
        let of = |omega: f64, zeta: f64| if goal { tune(omega, zeta) } else { back };
        let m1 = held
            || self
                .open
                .step(to, of(morph::OPEN_SPEED, morph::OPEN_DAMPING), dt);
        let m2 = held
            || self
                .cross
                .step(to, of(morph::CROSS_SPEED, morph::CROSS_DAMPING), dt);
        let m3 = held || self.calm.step(to, of(morph::CALM_SPEED, 1.0), dt);
        let falls = goal && self.waited >= morph::DROP_DELAY;
        let m5 = (goal && !falls)
            || self
                .drop
                .step(to, of(morph::DROP_SPEED, morph::DROP_DAMPING), dt);
        let swing = of(
            morph::SWING_SPEED / morph::WEIGHT.sqrt(),
            morph::SWING_DAMPING,
        );
        let mut m4 = self.recoil.step(0.0, swing, dt);
        if m4 && self.recoil.x.abs() < 0.006 && self.recoil.v.abs() < 0.02 {
            self.recoil = Spring::default();
            m4 = false;
        }
        self.step_items(goal, dt, false, None);
        if !goal && self.open.x.max(self.cross.x).max(self.calm.x) < 0.004 {
            (self.open, self.cross, self.calm, self.drop) = Default::default();
            if !m4 {
                self.recoil = Spring::default();
            }
            self.gone |= !self.landed;
            self.landed = true;
            self.moving = false;
            return false;
        }
        self.landed = false;
        self.moving = m1 || m2 || m3 || m4 || m5;
        self.moving
    }

    fn advance_stretch(&mut self, dt: f64, goal: bool, live: bool) -> bool {
        let to = f64::from(u8::from(goal));
        if !goal && self.rewind.is_none() && self.rec.len() > 1 && self.open.x > 0.004 {
            let shown = reveal_end(self.panel.map_or(0.0, |p| p.items as f64));
            let rested = |f: &Moment| f.open >= 0.995 && f.bridge <= 0.02 && f.reveal >= shown;
            let mut i = self.rec.len() - 1;
            while i > 0 && rested(&self.rec[i]) {
                i -= 1;
            }
            self.rewind = Some(self.rec[(i + 1).min(self.rec.len() - 1)].t);
        }
        if goal && let Some(at) = self.rewind.take() {
            self.rec.retain(|f| f.t <= at);
            self.rec_t = at;
            for s in [&mut self.open, &mut self.bridge, &mut self.recoil] {
                s.v = 0.0;
            }
            self.pushed = self.open.x > 0.02;
        }
        if let Some(at) = self.rewind {
            let at = at - dt * (gooey::CLOSE_SPEED / gooey::OPEN_SPEED);
            self.rewind = Some(at);
            if at <= 0.0 {
                self.rewind = None;
                self.rec.clear();
                (self.open, self.bridge, self.recoil) = Default::default();
                (self.pushed, self.snapped, self.was_joined) = (false, false, false);
                self.step_items(false, dt, true, None);
                self.gone = true;
                self.moving = false;
                return false;
            }
            let mut j = self.rec.len() - 2;
            while j > 0 && self.rec[j].t > at {
                j -= 1;
            }
            let (f0, f1) = (self.rec[j], self.rec[j + 1]);
            let u = unit((at - f0.t) / (f1.t - f0.t).max(1e-4));
            self.open = Spring::at(lerp(f0.open, f1.open, u));
            self.bridge = Spring::at(lerp(f0.bridge, f1.bridge, u));
            self.recoil = Spring::at(lerp(f0.rc, f1.rc, u));
            self.snapped = f0.snapped;
            self.was_joined = self.joined;
            self.step_items(false, dt, false, Some(lerp(f0.reveal, f1.reveal, u)));
            self.moving = true;
            return true;
        }
        let weight = gooey::WEIGHT;
        let kick = gooey::KICK / weight;
        let t = if goal {
            tune(gooey::OPEN_SPEED, gooey::OPEN_DAMPING)
        } else {
            tune(gooey::CLOSE_SPEED, 0.7)
        };
        let m1 = self.open.step(to, t, dt);
        let attached = live && (!goal || self.open.x < gooey::DETACH_AT);
        let t = if attached || !goal {
            ATTACH
        } else if self.snapped {
            LET_GO
        } else {
            tune(gooey::SNAP_SPEED, 1.0)
        };
        let m2 = self.bridge.step(f64::from(u8::from(attached)), t, dt);
        if goal && !self.pushed && self.open.x > 0.02 {
            self.pushed = true;
            self.recoil.v += kick * 0.5;
        }
        if !goal {
            (self.pushed, self.snapped) = (false, false);
        }
        if self.was_joined && !self.joined && goal && !self.snapped {
            self.snapped = true;
            self.recoil.v += kick;
        }
        if !self.was_joined && self.joined && !goal {
            self.recoil.v += kick * 0.5;
        }
        self.was_joined = self.joined;
        let t = tune(
            gooey::RECOIL_SPEED / weight.sqrt(),
            gooey::RECOIL_DAMPING.min(0.999),
        );
        let mut m3 = self.recoil.step(0.0, t, dt);
        if m3 && self.recoil.x.abs() < 0.006 && self.recoil.v.abs() < 0.02 {
            self.recoil = Spring::default();
            m3 = false;
        }
        let m4 = self.step_items(goal, dt, false, None);
        if !goal && self.open.x < 0.004 {
            self.gone = true;
        }
        self.moving = m1 || m2 || m3 || m4;
        if goal && self.moving && self.rec.len() < 1500 {
            self.rec_t += dt;
            self.rec.push(Moment {
                t: self.rec_t,
                open: self.open.x,
                bridge: self.bridge.x,
                rc: self.recoil.x,
                reveal: self.reveal,
                snapped: self.snapped,
            });
        }
        self.moving
    }

    /// 走一步；还在动就是 `true`。
    pub fn step(&mut self, dt: f64, still: bool) -> bool {
        let snap = still || (self.wanted != self.was_open && self.by_key);
        self.was_open = self.wanted;
        if std::mem::take(&mut self.late) {
            self.advance(1.0 / 60.0, snap);
        }
        let morphing = self.advance(dt, snap);
        self.step_swell(dt, snap) || morphing
    }

    fn material(&self, dark: bool) -> Material {
        let (color, frost) = panel_color(dark);
        Material {
            frost,
            blur: card::BLUR,
            bend_curve: card::BEND_CURVE,
            bend_depth: card::BEND_DEPTH,
            border_alpha: 0.0,
            border_width: 0.0,
            color: Some(color),
            saturation: Some(card::SATURATION),
            border_shade: 1.0,
        }
    }

    /// 量一帧：按钮和面板此刻各是什么形状。
    pub fn measure(&mut self, stretch: Stretch) -> Option<Shape> {
        let host = self.host?;
        let sc = ((self.sw_scale().x * 1e4).round() / 1e4).max(0.5);
        let a = Rect {
            x: host.x + stretch.x,
            y: host.y + stretch.y,
            w: host.w,
            h: host.h,
        };
        if a.w < 2.0 || a.h < 2.0 {
            return None;
        }
        let dark = surface::luminance(host.surface) <= 0.5;
        self.glow_small = smallness(a.w, a.h);
        let (morphs, grows) = (self.morphs(), self.grows());
        let sk = lerp(
            1.0,
            PRESS_SCALE.min(self.max_scale()),
            self.sw_press.x.clamp(-0.12, 1.15),
        );
        let grow = a.h * HOVER_GROW;
        let panel = self.panel.filter(|p| p.at.w > 2.0 && p.at.h > 2.0);
        let c = panel.map(|p| p.at);
        let b = self.bridge.x.clamp(0.0, 1.1);
        let thrown = (self.recoil.x * 128.0).round() / 128.0;
        let rc = if morphs { 0.0 } else { thrown };
        if self.dir == 0.0 {
            self.dir = 1.0;
        }
        if let Some(c) = c {
            self.dir = if c.y < a.y { -1.0 } else { 1.0 };
        }
        let dir = self.dir;
        let hold = if c.is_some() {
            b * smooth(0.0, 0.6, unit(self.open.x))
        } else {
            0.0
        };
        let way = self.way();
        let body = Body {
            cx: a.x + a.w / 2.0,
            cy: a.y
                + a.h / 2.0
                + dir * (gooey::TRIGGER_SAG * hold - gooey::TRIGGER_JOLT * rc)
                + if morphs {
                    way * morph::THROW * thrown
                } else {
                    0.0
                },
            hx: ((a.w / 2.0) * sk + grow * self.sw_x.x) * stretch.sx - 1.5 * hold + 3.2 * rc,
            hy: ((a.h / 2.0) * sk + grow * self.sw_y.x) * stretch.sy + hold - 2.0 * rc,
        };
        let mut s = Shape {
            a,
            c,
            sc,
            stretch,
            blob: None,
            t: unit(self.open.x),
            card: 0.0,
            out: 0.0,
            sway: [
                body.cy - (a.y + a.h / 2.0),
                1.0 + (3.2 * rc - 1.5 * hold) / (a.w / 2.0),
                1.0 + (hold - 2.0 * rc) / (a.h / 2.0),
            ],
            ride: if c.is_some() {
                0.75 * dir * gooey::PANEL_JOLT * rc * smooth(0.0, 0.35, unit(self.open.x))
            } else {
                0.0
            },
            lit: None,
            morph: None,
            grown: None,
            parted: false,
            body,
        };
        self.joined = false;
        if let (Some(c), Some(panel)) = (c, panel) {
            let material = Some(self.material(dark));
            match self.opening {
                Opening::Stretch => self.measure_stretch(&mut s, c, panel, b, rc, dir, material),
                Opening::Morph => self.measure_morph(&mut s, c, panel, material),
                Opening::Grow => self.measure_grow(&mut s, c, panel, material),
            }
            s.card = if grows {
                smooth(menu::FROST_FROM, menu::FROST_TO, s.t)
            } else if morphs {
                smooth(morph::FROST_FROM, morph::FROST_TO, unit(self.calm.x))
            } else {
                (1.0 - smooth(0.0, 0.35, unit(b))) * smooth(0.35, 0.8, s.t)
            };
        }
        s.parted = match self.opening {
            Opening::Grow => s.grown.is_some() && s.card >= 0.999 && s.t >= menu::LABEL_TO,
            Opening::Morph => s.blob.is_some() && s.card >= 0.999,
            Opening::Stretch => s.card > 0.0 && !self.joined,
        };
        s.lit = self.lighting(&s);
        Some(s)
    }

    #[allow(clippy::too_many_arguments)]
    fn measure_stretch(
        &mut self,
        s: &mut Shape,
        c: Rect,
        panel: Panel,
        b: f64,
        rc: f64,
        dir: f64,
        material: Option<Material>,
    ) {
        let (a, body) = (s.a, &s.body);
        let y = self.open.x.clamp(-0.04, 1.08);
        let t = unit(y);
        let up = dir < 0.0;
        let edge = if up { a.y } else { a.bottom() };
        let (panel_near, panel_far) = if up {
            (c.bottom(), c.y)
        } else {
            (c.y, c.bottom())
        };
        let jolt = dir * gooey::PANEL_JOLT * rc * smooth(0.0, 0.35, t);
        let near = lerp(
            edge - dir * 6.0,
            panel_near - dir * gooey::NECK_PULL * b,
            smooth(0.0, NEAR_EDGE, t),
        ) + jolt;
        let far = lerp(edge - dir, panel_far, y) + jolt * 0.5;
        let hx = lerp(a.w * 0.3, c.w / 2.0, y) * (1.0 - 0.012 * rc);
        let hy = ((far - near).abs() / 2.0).max(0.5);
        s.out = smooth(0.0, 48.0, dir * (far - edge));
        let small = 1.0 - smooth(2.0, 2.4, a.w / a.h);
        let k = (lerp(gooey::NECK_SOFTNESS, gooey::SMALL_NECK_SOFTNESS, small)
            * b
            * smooth(0.0, 90.0, dir * (far - edge)))
        .max(0.05);
        self.joined = k > 2.0 * (dir * (near - (body.cy + dir * body.hy))).max(0.0);
        let wide = (a.w * lerp(0.2, 0.6, unit(b)))
            .max(small * a.h * lerp(gooey::SMALL_NECK, gooey::SMALL_NECK_WIDE, unit(b)));
        s.blob = Some(Blob {
            x: lerp(body.cx, c.x + c.w / 2.0, t) - body.cx,
            y: (near + far) / 2.0 - body.cy,
            hx,
            hy,
            r: lerp(panel.radius, panel.radius * 1.8, b).min(hx).min(hy),
            k,
            neck: Some([0.0, wide]),
            fade: Some([gooey::SMALL_EDGE_FADE * small, gooey::SMALL_EDGE_REACH]),
            material,
        });
    }

    fn measure_morph(&self, s: &mut Shape, c: Rect, panel: Panel, material: Option<Material>) {
        let (a, body) = (s.a, &s.body);
        let tall = (c.h - a.h).abs() >= (c.w - a.w).abs();
        let (lead, follow) = (self.open.x, self.cross.x);
        let (across, down) = if tall { (follow, lead) } else { (lead, follow) };
        let seed = lerp(body.hx.min(body.hy), body.hx, morph::SEED);
        let hx = lerp(seed, c.w / 2.0, across).max(1.0);
        let hy = lerp(body.hy, c.h / 2.0, down).max(1.0);
        let cx = lerp(body.cx, c.x + c.w / 2.0, across);
        let cy = lerp(body.cy, c.y + c.h / 2.0, down)
            - self.way() * morph::DROP * (unit(lead) - self.drop.x.min(unit(lead)));
        let corners = smooth(morph::CORNERS_FROM, 1.0, unit(self.calm.x));
        let r = lerp(hx.min(hy), panel.radius, corners).min(hx).min(hy);
        s.out = smooth(0.0, 48.0, 2.0 * (hx - body.hx).max(hy - body.hy));
        s.blob = Some(Blob {
            x: cx - body.cx,
            y: cy - body.cy,
            hx,
            hy,
            r,
            k: 0.05,
            neck: None,
            fade: None,
            material,
        });
        let (fx, fy) = (hx / (c.w / 2.0), hy / (c.h / 2.0));
        let even = (fx * fy).sqrt();
        let zoom = [fx, fy].map(|f| {
            let own = even * (f / even).clamp(1.0 / MAX_STRETCH, MAX_STRETCH);
            lerp(1.0, own.clamp(0.1, 1.5), morph::ZOOM)
        });
        s.morph = Some((Shaped { cx, cy, hx, hy, r }, zoom));
    }

    fn measure_grow(&self, s: &mut Shape, c: Rect, panel: Panel, material: Option<Material>) {
        let (a, body) = (s.a, &s.body);
        let apart_y = c.y >= a.bottom() - 0.5 || c.bottom() <= a.y + 0.5;
        let apart_x = c.x >= a.right() - 0.5 || c.right() <= a.x + 0.5;
        let [mx, my] = c.mid();
        let off_x = (mx - body.cx).abs() / c.w.max(1.0);
        let off_y = (my - body.cy).abs() / c.h.max(1.0);
        let along_y = if apart_y == apart_x {
            off_y >= off_x
        } else {
            apart_y
        };
        let axis = |c0: f64, h0: f64, c1: f64, h1: f64, e: f64, s: f64| {
            let dh = h1 - h0;
            let w = unit((c1 - c0).abs() / dh.abs().max(1.0));
            let q = lerp(e, s, w);
            let way = if c1 == c0 { 0.0 } else { (c1 - c0).signum() };
            (
                (h0 + dh * q).max(0.5),
                c0 + (c1 - c0) * e + w * way * dh * (e - q),
            )
        };
        let (along, across) = (
            (self.edge_a.x, self.size_a.x),
            (self.edge_x.x, self.size_x.x),
        );
        let (x, y) = if along_y {
            (across, along)
        } else {
            (along, across)
        };
        let (hx, cx) = axis(body.cx, body.hx, mx, c.w / 2.0, x.0, x.1);
        let (hy, cy) = axis(body.cy, body.hy, my, c.h / 2.0, y.0, y.1);
        let half = hx.min(hy);
        let far = unit(self.open.x);
        let own = lerp(body.hx.min(body.hy), panel.radius.min(half), far);
        let round = half.min(own.max(2.0 * menu::ROUND * half));
        let settled = 1.0 - smooth(menu::ROUND_FROM, menu::ROUND_UNTIL, far);
        let r = half.min(lerp(own, round, settled));
        s.out = smooth(0.0, 48.0, 2.0 * (hx - body.hx).max(hy - body.hy));
        s.blob = Some(Blob {
            x: cx - body.cx,
            y: cy - body.cy,
            hx,
            hy,
            r,
            k: 0.05,
            neck: None,
            fade: None,
            material,
        });
        let off = if along_y { my - body.cy } else { mx - body.cx };
        let dir = if off < 0.0 { -1.0 } else { 1.0 };
        s.grown = Some((Shaped { cx, cy, hx, hy, r }, along_y, dir));
    }

    fn lighting(&self, s: &Shape) -> Option<Lighting> {
        if self.glow.x <= 0.004 {
            return None;
        }
        let t = self.glow_tune();
        let blob = s.blob.as_ref();
        let (bx, by) = blob.map_or((0.0, 0.0), |b| (b.x, b.y));
        let wide = if self.glow_wide && blob.is_some() && t.cover > 0.0 {
            smooth(0.0, 1.0, s.t)
        } else {
            0.0
        };
        let spreading = unit(self.glow_spread.x);
        let carried = self.morphs() && self.glow_list && !self.wanted;
        let home = if carried {
            1.0 - smooth(0.0, 1.0, s.t)
        } else {
            0.0
        };
        let tall = s.a.h * s.sc;
        let reach = tall
            * if self.glow_list {
                t.select_reach + t.select_spread * spreading
            } else {
                t.reach + t.spread * spreading
            };
        let span = blob.map_or(0.0, |b| b.hx.hypot(b.hy));
        Some(Lighting {
            x: lerp(lerp(self.glow_at[0], 0.0, home), bx, wide),
            y: lerp(lerp(self.glow_at[1] - s.sway[0], 0.0, home), by, wide),
            r: lerp(
                lerp(reach, reach.min(tall * morph::CLOSE_GLOW_REACH), home),
                reach.max(2.0 * t.cover * span),
                wide,
            ),
            amount: self.glow.x.max(0.0)
                * t.amount
                * if self.glow_list && !carried {
                    smooth(t.select_leave.min(0.99), 1.0, s.t)
                } else {
                    1.0
                },
            on_blob: self.glow_wide || self.glow_list,
            spill: t.halo,
        })
    }

    fn lens_for(&self, at: Rect, s: &Shape, card: f64) -> Lens {
        let host = self.host.expect("量过形状才有镜片");
        let dark = surface::luminance(host.surface) <= 0.5;
        let tint: Rgb = if dark { [0.0; 3] } else { [1.0; 3] };
        let (card_tint, card_cover) = panel_color(dark);
        let face = (self.kind != Surface::Liquid && card < 1.0).then(|| {
            let mut face = surface::face(self.kind, [s.a.w, s.a.h], dark, false, 0.5);
            face.share = (1.0 - card).min(0.9999);
            face.frost = Some(FROST);
            face.spread = lerp(FACE_SPREAD, 3.0, smooth(0.55, 0.95, s.t));
            if face.kit_light.is_some() {
                face.kit_light = Some(TINT);
            }
            face
        });
        let glow = s.lit.as_ref().map(|l| Glowing {
            x: l.x,
            y: l.y,
            r: l.r,
            amount: l.amount,
            blob: f64::from(u8::from(l.on_blob)),
            halo: (s.blob.is_some() && !s.parted && l.on_blob)
                .then_some(Halo::Blob(s.out * l.spill)),
        });
        Lens {
            left: at.x,
            top: at.y,
            width: at.w,
            height: at.h,
            room: [0.0; 2],
            unit: (s.a.h * s.sc) / DESIGN_HEIGHT,
            cx: s.body.cx - at.x,
            cy: s.body.cy - at.y,
            hx: s.body.hx,
            hy: s.body.hy,
            radius: 999.0,
            corners: None,
            body_x: 0.0,
            droplet: Droplet::default(),
            droplets: Vec::new(),
            blob: s.blob.clone(),
            bevel: DESIGN_HEIGHT * 0.42,
            band: 0.0,
            shadow: 0.12 * lerp(0.55, 1.0, s.t),
            shadow_softness: 34.0 * lerp(0.6, 1.0, s.t),
            shadow_offset: 22.0 * lerp(0.5, 1.0, s.t),
            shadow_flush: false,
            frame: (s.blob.is_some() || card > 0.0).then(|| surface::frame(dark, card)),
            strength: 1.0 - card,
            color: if card > 0.0 {
                [0, 1, 2].map(|i| lerp(tint[i], card_tint[i], card))
            } else {
                tint
            },
            surface: host.surface,
            edge_clear: 0.2,
            border: None,
            border_alpha: 1.0,
            border_width: 1.0,
            outline: None,
            refraction: Some(Refraction {
                refract: 44.0,
                magnify: 0.0,
                dispersion: lerp(0.12, 0.0, card),
                blur_center: 0.35,
                blur_edge: 2.2,
                frost: lerp(TINT, card_cover, card),
                blur: card::BLUR * card,
                blur_mix: card::FROST_MIX,
                radial: 0.0,
                bezel: None,
                tab: None,
            }),
            reflection: None,
            tune: Tuning {
                bend_curve: lerp(1.6, card::BEND_CURVE, card),
                bend_depth: lerp(1.0, card::BEND_DEPTH, card),
                saturation: lerp(1.0, card::SATURATION, card),
                frost_edge: card::FROST_EDGE,
                fresnel: 1.0 - card,
                ..Tuning::default()
            },
            cursor_light: card < 0.5,
            glow,
            pointer_light: true,
            screen: [s.body.cx, s.body.cy],
            scale: 1.0,
            face,
        }
    }

    /// 生长那种：按钮和面板始终是同一块。
    fn single(&self, m: &mut Lens, s: &Shape) {
        let (Some((g, ..)), Some(b)) = (s.grown, &s.blob) else {
            return;
        };
        (m.cx, m.cy) = (g.cx - m.left, g.cy - m.top);
        (m.hx, m.hy, m.radius) = (g.hx, g.hy, g.r);
        m.blob = None;
        m.glow = m.glow.map(|l| Glowing {
            x: l.x - b.x,
            y: l.y - b.y,
            halo: None,
            ..l
        });
        m.screen = [g.cx, g.cy];
    }

    /// 按钮那块玻璃；它已经跟着面板走了就是 `None`。第二个是只画哪一块（和面板接缝时）。
    pub fn trigger(&self, s: &Shape, dpr: f64) -> Option<(Lens, Option<Rect>)> {
        let on_panel = s.morph.is_some() && self.panel_drawn && (s.t >= 0.004 || self.wanted);
        if on_panel || (s.grown.is_some() && s.parted && self.panel_drawn) {
            return None;
        }
        let a = s.a;
        let thrown = if self.morphs() {
            ((morph::THROW * morph::KICK) / (morph::WEIGHT.sqrt() * morph::SWING_SPEED)).ceil()
        } else {
            0.0
        };
        let long_x = ((s.stretch.sx - 1.0).max(0.0) * a.w * 0.5).ceil();
        let long_y = ((s.stretch.sy - 1.0).max(0.0) * a.h * 0.5).ceil();
        let at = Rect {
            x: (a.x - TRIGGER_PAD - long_x).floor(),
            y: (a.y - TRIGGER_PAD - thrown - long_y).floor(),
            w: (a.w + 2.0 * (TRIGGER_PAD + long_x)).ceil() + 1.0,
            h: (a.h * 1.8 + 2.0 * (TRIGGER_PAD + long_y) + thrown).ceil() + 1.0,
        };
        let mut m = self.lens_for(at, s, if s.grown.is_some() { s.card } else { 0.0 });
        m.reflection = Some(a.h);
        if s.parted {
            m.blob = None;
        }
        self.single(&mut m, s);
        let cut = (s.c.is_some() && self.panel_drawn && !s.parted).then(|| self.seam(s, dpr));
        Some((m, cut))
    }

    /// 按钮和面板的接缝：缝里归按钮画，缝外归面板画。
    pub fn seam(&self, s: &Shape, dpr: f64) -> Rect {
        let snap = |v: f64| (v * dpr).round() / dpr;
        let (x, y) = (snap(s.a.x), snap(s.a.y));
        Rect {
            x,
            y,
            w: snap(s.a.right()) - x,
            h: snap(s.a.bottom()) - y,
        }
    }

    /// 面板那块玻璃。第二个是不画哪一块（归按钮画）。
    pub fn panel(&mut self, s: &Shape, dpr: f64) -> Option<(Lens, Option<Rect>)> {
        let Some(c) = s.c.filter(|_| s.t >= 0.004 || self.wanted) else {
            self.panel_drawn = false;
            return None;
        };
        let a = s.a;
        let carried = if self.morphs() {
            self.way() * morph::DROP
        } else {
            0.0
        };
        let x = (a.x.min(c.x) - PAD).floor();
        let y = (a.y.min(c.y) - PAD - carried.max(0.0)).floor();
        let mut at = Rect {
            x,
            y,
            w: (a.right().max(c.right()) + PAD - x).ceil(),
            h: (a.bottom().max(c.bottom()) + PAD_BOTTOM + (-carried).max(0.0) - y).ceil(),
        };
        // 很长的菜单往上弹出时会冲过头，原来留的边不够，顶上会缺一截：冲出去多少就再让出多少。
        if let Some((g, ..)) = &s.grown {
            let over = at.y - (g.cy - g.hy);
            if over > 0.0 {
                let more = (over + SEAM_ROOM).ceil();
                at.y -= more;
                at.h += more;
            }
            at.h = at.h.max((g.cy + g.hy - at.y).ceil());
        }
        let first = !self.panel_drawn;
        self.panel_drawn = true;
        if s.grown.is_some() {
            let mut m = self.lens_for(at, s, s.card);
            self.single(&mut m, s);
            m.reflection = (!s.parted).then_some(a.h);
            let cut = (!s.parted && !first).then(|| self.seam(s, dpr));
            return Some((m, cut));
        }
        let card = if s.parted {
            1.0
        } else if s.morph.is_some() {
            s.card
        } else {
            0.0
        };
        let mut m = self.lens_for(at, s, card);
        if let (true, Some(b)) = (s.parted, &s.blob) {
            m.screen = [s.body.cx + b.x, s.body.cy + b.y];
            (m.cx, m.cy) = (m.screen[0] - at.x, m.screen[1] - at.y);
            (m.hx, m.hy, m.radius) = (b.hx, b.hy, b.r);
            m.blob = None;
            m.glow = s.lit.as_ref().filter(|l| l.on_blob).map(|l| Glowing {
                x: l.x - b.x,
                y: l.y - b.y,
                r: l.r,
                amount: l.amount,
                blob: 1.0,
                halo: Some(Halo::Body(s.out * l.spill)),
            });
        }
        let cut = (!s.parted && s.morph.is_none()).then(|| self.seam(s, dpr));
        Some((m, cut))
    }

    /// 字该怎么跟着动。
    pub fn carry(&self, s: &Shape, dpr: f64) -> Carry {
        // 不到一点点的模糊看不出来，还要多画一遍，就不糊。
        let soft = |v: f64| if v * dpr >= SOFT_MIN { v } else { 0.0 };
        let shown = reveal_end(self.panel.map_or(0.0, |p| p.items as f64));
        let mut k = Carry {
            sway: s.sway,
            out: self.out,
            items: self.reveal.min(shown),
            ..Carry::default()
        };
        if let (Some(_), Some(b)) = (s.c, &s.blob) {
            let (cx, cy) = (s.body.cx + b.x, s.body.cy + b.y);
            let at = Rect {
                x: cx - b.hx,
                y: cy - b.hy,
                w: 2.0 * b.hx,
                h: 2.0 * b.hy,
            };
            k.shadow = Some((at, b.r, s.out));
        }
        let list = self.panel.map(|p| p.list);
        match self.opening {
            Opening::Stretch => k.ride[1] = s.ride,
            Opening::Grow => {
                let away = if s.grown.is_some() {
                    smooth(menu::LABEL_FROM, menu::LABEL_TO, s.t)
                } else {
                    0.0
                };
                k.label = 1.0 - away;
                k.label_blur = menu::LABEL_BLUR * away;
                let (Some((g, along_y, dir)), Some(l)) = (s.grown, list) else {
                    return k;
                };
                if self.out <= 0.0 {
                    return k;
                }
                let far = unit((s.t - menu::CONTENT_ZOOM_FROM) / (1.0 - menu::CONTENT_ZOOM_FROM));
                let z = 1.0 + menu::CONTENT_ZOOM * (1.0 - far).powf(1.5);
                let zoomed = (z - 1.0).abs() > 5e-4;
                let push = |length: f64| dir * (z - 1.0) * length / 2.0;
                if zoomed {
                    k.zoom = [z; 2];
                    if along_y {
                        k.ride[1] = push(l.h);
                    } else {
                        k.ride[0] = push(l.w);
                    }
                }
                let middle = [l.mid()[0] + k.ride[0], l.mid()[1] + k.ride[1]];
                // 只有玻璃比列表小的时候才裁。
                k.clip =
                    Some(clip(g, l, middle, [z; 2])).filter(|c| c[..4].iter().any(|v| *v > 0.5));
                if self.out < 1.0 {
                    k.soft = soft(menu::CONTENT_BLUR * (1.0 - self.out));
                }
            }
            Opening::Morph => {
                k.label = 1.0 - smooth(0.0, morph::LABEL_OUT, s.t);
                let done = (self.open.x - 1.0).abs() < 1e-3
                    && (self.cross.x - 1.0).abs() < 1e-3
                    && self.calm.x > 0.999
                    && self.drop.x > 0.9995;
                let (Some((g, zoom)), Some(l), Some(c)) = (s.morph, list, s.c) else {
                    return k;
                };
                if done {
                    return k;
                }
                let ([lx, ly], [mx, my]) = (l.mid(), c.mid());
                let fit = fit_in(
                    g,
                    [(lx - mx) * zoom[0], (ly - my) * zoom[1]],
                    [l.w / 2.0 * zoom[0], l.h / 2.0 * zoom[1]],
                );
                k.zoom = zoom.map(|z| z * fit);
                let middle = [g.cx + (lx - mx) * k.zoom[0], g.cy + (ly - my) * k.zoom[1]];
                k.ride = [middle[0] - lx, middle[1] - ly];
                k.clip = Some(clip(g, l, middle, k.zoom));
                k.soft = soft(morph::CONTENT_BLUR * (1.0 - smooth(0.0, 1.0, unit(self.calm.x))));
            }
        }
        k
    }
}

/// 列表露出玻璃的部分裁掉：上右下左各裁多少，圆角横竖各多大。
fn clip(g: Shaped, l: Rect, [x, y]: [f64; 2], [kx, ky]: [f64; 2]) -> [f64; 6] {
    [
        l.h / 2.0 + (g.cy - g.hy - y) / ky,
        l.w / 2.0 - (g.cx + g.hx - x) / kx,
        l.h / 2.0 - (g.cy + g.hy - y) / ky,
        l.w / 2.0 + (g.cx - g.hx - x) / kx,
        g.r / kx,
        g.r / ky,
    ]
}

/// 列表缩到多小才放得进这块玻璃。
fn fit_in(g: Shaped, [ox, oy]: [f64; 2], [w, h]: [f64; 2]) -> f64 {
    let r = g.r.min(g.hx).min(g.hy);
    let inside = |k: f64| {
        let (dx, dy) = ((ox * k).abs() + w * k, (oy * k).abs() + h * k);
        if dx > g.hx + 0.5 || dy > g.hy + 0.5 {
            return false;
        }
        let (qx, qy) = (dx - (g.hx - r), dy - (g.hy - r));
        qx <= 0.0 || qy <= 0.0 || qx * qx + qy * qy <= (r + 0.5) * (r + 0.5)
    };
    if inside(1.0) {
        return 1.0;
    }
    let (mut lo, mut hi) = (0.2, 1.0);
    for _ in 0..12 {
        let mid = f64::midpoint(lo, hi);
        if inside(mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    lo
}

fn smallness(w: f64, h: f64) -> f64 {
    1.0 - smooth(2.0, 2.4, w / h.max(1.0))
}

/// 面板的底色和浓度。
fn panel_color(dark: bool) -> (Rgb, f64) {
    if dark {
        PANEL_DARK
    } else {
        ([1.0; 3], card::TINT)
    }
}
