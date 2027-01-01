//! 一帧里所有玻璃怎么走：先各自的弹簧，再拉扯，再光，最后看挨近的按钮要不要融在一起。
//! 照搬 liquid-glass 的 engine.ts（`frame`、`cohere`、指针和键盘的处理）。

use std::collections::BTreeMap;

use super::layer::{Host, Layer, Make};
use super::popup::{Carry, Popup, Rect};
use super::press::{Flash, Lit, Pulled, Stretch, Strike};
use super::spring::{cohesion, smooth, unit};
use super::tabs::Tabs;
use super::view::{Around, Lens, NEAR, Near, Pointer, Uniforms};

pub type Id = u32;

/// 一块玻璃：它是什么做的、贴在谁身上、现在动到哪了。
pub struct View {
    pub make: Make,
    pub host: Option<Host>,
    pub visible: bool,
    /// 自己管自己的样子；弹出面板和它的按钮归 [`Popup`] 管。
    pub own: bool,
    pub layer: Layer,
    pub flash: Flash,
    pub light: Lit,
    pub pulled: Pulled,
    pub stretch: Stretch,
    /// 能被拖着走一点。
    pub pull: bool,
    pub lens: Option<Lens>,
    pub near: Vec<Near>,
    /// 只画这一块（`true`），或者这一块不画（`false`）：按钮和它打开的面板在这儿接缝。
    pub cut: Option<(Rect, bool)>,
    /// 用谁的光：面板还连着按钮时，光是按钮的。
    pub light_of: Option<Id>,
}

impl View {
    pub fn new(make: Make) -> Self {
        Self {
            pull: make.swell,
            make,
            host: None,
            visible: false,
            own: true,
            layer: Layer::default(),
            flash: Flash::default(),
            light: Lit::default(),
            pulled: Pulled::default(),
            stretch: Stretch::default(),
            lens: None,
            near: Vec::new(),
            cut: None,
            light_of: None,
        }
    }

    /// 宿主整个要挪多少、放大多少（字和图标跟着走）。
    pub fn carried(&self) -> Stretch {
        let g = self.layer.grow();
        Stretch {
            sx: g * self.stretch.sx,
            sy: g * self.stretch.sy,
            ..self.stretch
        }
    }
}

#[derive(Default)]
pub struct Engine {
    pub views: BTreeMap<Id, View>,
    /// 打开的面板和它的按钮：键是按钮，值里记着面板是哪块玻璃。
    pub popups: BTreeMap<Id, (Popup, Id)>,
    /// 这一帧字和列表跟着玻璃怎么动。
    pub carries: BTreeMap<Id, Carry>,
    /// 分段选择里滑动的那块玻璃。
    pub tabs: BTreeMap<Id, Tabs>,
    pointer: Pointer,
    active: bool,
    /// 按着的鼠标：在哪、按在哪块玻璃上。
    beam: Option<([f64; 2], Option<Id>)>,
    /// 按的地方里面没有会亮的玻璃：亮的是装着它的那块（对话框、卡片）。
    pub around: Option<([f64; 2], Id)>,
    pub last: Option<f64>,
    /// 不要动画。
    pub still: bool,
    pub dpr: f64,
    pub window: [f64; 2],
}

impl Engine {
    pub fn pointer(&mut self, at: [f64; 2]) {
        (self.pointer.x, self.pointer.y) = (at[0], at[1]);
        self.active = true;
        for v in self.views.values_mut() {
            v.pulled.move_to(at);
        }
        if let Some((beam, _)) = &mut self.beam {
            *beam = at;
        }
    }

    /// 鼠标在哪。
    pub fn pointing(&self) -> [f64; 2] {
        [self.pointer.x, self.pointer.y]
    }

    /// 光有几成跟着鼠标。
    pub fn leaning(&self) -> f64 {
        self.pointer.mix
    }

    pub fn pointer_gone(&mut self) {
        self.active = false;
    }

    /// `at` 在不在这块玻璃原来的位置里。
    pub fn within(&self, id: Id, at: [f64; 2]) -> bool {
        let host = self.views.get(&id).and_then(|v| v.host);
        host.is_some_and(|h| (h.x..h.x + h.w).contains(&at[0]) && (h.y..h.y + h.h).contains(&at[1]))
    }

    pub fn enter(&mut self, id: Id) {
        if let Some((p, _)) = self.popups.get_mut(&id) {
            p.hovered = true;
        }
        if let Some(v) = self.views.get_mut(&id).filter(|v| v.make.swell) {
            v.layer.hovered = true;
        }
    }

    pub fn leave(&mut self, id: Id) {
        if let Some((p, _)) = self.popups.get_mut(&id) {
            (p.hovered, p.pressed) = (false, false);
        }
        if let Some(v) = self.views.get_mut(&id) {
            v.layer.hovered = false;
            v.layer.pressed = false;
        }
    }

    /// 在 `id` 上按下。`choice`：按的是玻璃里的一行，给它的大小。
    pub fn down(&mut self, id: Id, at: [f64; 2], choice: Option<[f64; 2]>) {
        self.pointer(at);
        self.beam = Some((at, Some(id)));
        let still = self.still;
        let Some(v) = self.views.get_mut(&id) else {
            return;
        };
        let Some(host) = v.host else { return };
        if let Some((p, _)) = self.popups.get_mut(&id) {
            p.by_key = false;
            let (g, c) = (p.grow(), v.stretch);
            let home = host.middle();
            p.press(
                [at[0] - home[0] - c.x, at[1] - home[1] - c.y],
                [host.w * g * c.sx, host.h * g * c.sy],
            );
        }
        let within = self.popups.values_mut().find(|(_, panel)| *panel == id);
        let choice = match (within, choice) {
            (Some((p, _)), Some(_)) if !p.grows() => {
                p.pick_at(at);
                None
            }
            _ => choice,
        };
        if v.make.swell {
            v.layer.pressed = true;
        }
        if v.pull && !still && choice.is_none() {
            v.pulled.hold(at, host.middle(), [host.w, host.h]);
            v.layer.held = true;
        }
        if v.make.swell || choice.is_some() {
            v.strike(Some(at), choice, false, false);
            v.flash.held = true;
        }
    }

    pub fn up(&mut self) {
        (self.beam, self.around) = (None, None);
        for (p, _) in self.popups.values_mut() {
            p.pressed = false;
        }
        for v in self.views.values_mut() {
            v.layer.pressed = false;
            v.layer.held = false;
            v.pulled.let_go();
            v.flash.held = false;
            v.light.press = false;
        }
    }

    /// 从一条玻璃上刚鼓出来的一滴，按下的时候还没有它：补上按着的那一小会儿（`held` 秒），再松开。
    pub fn bud(&mut self, id: Id, at: [f64; 2], held: f64) {
        let (Some((p, _)), Some(v)) = (self.popups.get_mut(&id), self.views.get_mut(&id)) else {
            return;
        };
        let (Some(host), Some(m)) = (v.host, v.lens.as_ref()) else {
            return;
        };
        let home = host.middle();
        p.press([at[0] - home[0], at[1] - home[1]], [host.w, host.h]);
        v.light.press_at(at, m);
        for _ in 0..(held * 60.0).round() as usize {
            p.step(1.0 / 60.0, self.still);
            v.light.step(1.0 / 60.0, self.still);
        }
        (p.pressed, v.light.press) = (false, false);
    }

    /// 用键盘按下或松开。
    pub fn key(&mut self, id: Id, down: bool) {
        let Some(v) = self.views.get_mut(&id) else {
            return;
        };
        if down && !v.light.press && !v.light.key {
            v.light.at = [v.lens.as_ref().map_or(0.0, |m| m.body_x), 0.0];
        }
        v.light.key = down;
        if down && v.make.swell {
            v.strike(None, None, false, false);
        }
        v.flash.held = down;
    }

    /// 走一帧；还有东西在动就是 `true`。`now` 是秒。
    pub fn frame(&mut self, now: f64) -> bool {
        let dt = self
            .last
            .map_or(1.0 / 60.0, |last| (now - last).min(1.0 / 30.0));
        self.last = Some(now);
        let still = self.still;
        let target = f64::from(u8::from(self.active && !still));
        self.pointer.mix += (target - self.pointer.mix) * (dt * 6.0).min(1.0);
        if (self.pointer.mix - target).abs() < 0.002 {
            self.pointer.mix = target;
        }
        let mut running = self.pointer.mix != target;
        let mut waiting = false;
        for (id, (p, _)) in &mut self.popups {
            let Some(v) = self.views.get_mut(id) else {
                continue;
            };
            (p.host, p.held) = (v.host, v.pulled.held());
            running |= p.step(dt, still);
            v.pull = p.shut();
            if !v.pull {
                v.pulled.let_go();
            }
        }
        for (id, t) in &mut self.tabs {
            let Some(v) = self.views.get_mut(id) else {
                continue;
            };
            let lit = v.flash.glow.x > 0.004 || v.light.glow.x > 0.004;
            let went = t.step(dt, still, now, lit);
            if went.landed {
                // 不是按钮的，自己亮一下按“选了一项”算：`select` 那么亮。
                let all = v.host.map(|h| [h.w, h.h]);
                v.strike(None, all, false, true);
            }
            running |= went.moving;
            waiting |= went.waiting;
        }
        for v in self.views.values_mut() {
            let Some(host) = v.host else { continue };
            if v.own {
                running |= v.layer.step(&v.make, &host, dt, still, v.visible);
            }
            let (stretch, moving) = v.pulled.step(dt, still, host.middle(), [host.w, host.h]);
            v.stretch = stretch;
            running |= moving | v.light.step(dt, still) | v.flash.step(dt, still);
        }
        for v in self.views.values_mut().filter(|v| v.own) {
            v.lens = v
                .host
                .filter(|_| v.visible)
                .and_then(|host| v.layer.lens(&v.make, &host, v.stretch));
        }
        let popups: Vec<Id> = self.popups.keys().copied().collect();
        for id in popups {
            self.remeasure(id);
        }
        for (id, t) in &mut self.tabs {
            if let Some(v) = self.views.get_mut(id) {
                v.lens = t.lens();
            }
        }
        for (id, v) in &mut self.views {
            let Some(m) = &v.lens else { continue };
            v.light.home = m.screen;
            if let Some((at, Some(over))) = self.beam
                && over == *id
                && v.light_of.is_none()
            {
                running |= v.light.press_at(at, m);
            }
            if let Some((at, over)) = self.around
                && over == *id
            {
                running |= v.light.press_at(at, m);
            }
        }
        self.cohere();
        if !running {
            self.last = None;
        }
        running || waiting
    }

    /// 面板和它的按钮现在是什么形状。位置变了也叫它。
    pub fn remeasure(&mut self, id: Id) {
        let Some((p, panel)) = self.popups.get_mut(&id) else {
            return;
        };
        let Some(v) = self.views.get_mut(&id) else {
            return;
        };
        p.host = v.host;
        let shape = p.measure(v.stretch);
        if let Some(s) = &shape {
            self.carries.insert(id, p.carry(s, self.dpr));
        }
        let drawn = shape.as_ref().and_then(|s| p.trigger(s, self.dpr));
        v.cut = drawn.as_ref().and_then(|(_, cut)| cut.map(|c| (c, true)));
        v.lens = drawn.map(|(m, _)| m);
        let Some(v) = self.views.get_mut(panel) else {
            return;
        };
        v.host = p.panel.zip(p.host).map(|(panel, host)| Host {
            x: panel.at.x,
            y: panel.at.y,
            w: panel.at.w,
            h: panel.at.h,
            corners: [panel.radius; 4],
            ..host
        });
        let drawn = shape.as_ref().and_then(|s| p.panel(s, self.dpr));
        v.cut = drawn.as_ref().and_then(|(_, cut)| cut.map(|c| (c, false)));
        v.light_of = shape.is_some_and(|s| s.together()).then_some(id);
        v.lens = drawn.map(|(m, _)| m);
    }

    /// 挨近的按钮像两滴水一样连起来。
    pub fn cohere(&mut self) {
        let pool: Vec<(Id, Melt)> = self
            .views
            .iter()
            .filter(|(_, v)| v.make.swell)
            .filter_map(|(id, v)| Some((*id, Melt::of(v)?)))
            .collect();
        let mut nears = Vec::new();
        for (i, (id, a)) in pool.iter().enumerate() {
            let mut found: Vec<(f64, usize, f64, f64)> = Vec::new();
            for (j, (_, b)) in pool.iter().enumerate() {
                let soft = cohesion::softness(a.rest.min(b.rest));
                let gap = ((b.x - a.x).abs() - a.hx - b.hx).max((b.y - a.y).abs() - a.hy - b.hy);
                if i == j || gap >= soft {
                    continue;
                }
                let k = soft * (1.0 - smooth(0.5, 1.0, gap / soft));
                if k > 0.05 {
                    let join = (1.0 - smooth(soft / 4.0, soft / 2.0, gap)) * unit(cohesion::LIGHT);
                    found.push((gap, j, k, join));
                }
            }
            found.sort_by(|p, q| p.0.total_cmp(&q.0));
            let near = found
                .iter()
                .take(NEAR)
                .map(|&(_, j, k, join)| self.near(a, *id, &pool[j].1, pool[j].0, k, join))
                .collect();
            nears.push((*id, near));
        }
        for v in self.views.values_mut() {
            v.near.clear();
        }
        for (id, near) in nears {
            if let Some(v) = self.views.get_mut(&id) {
                v.near = near;
            }
        }
    }

    fn near(&self, a: &Melt, ia: Id, b: &Melt, ib: Id, k: f64, join: f64) -> Near {
        let to = 1.0 / a.du;
        let (va, vb) = (&self.views[&ia], &self.views[&ib]);
        let (Some(ma), Some(m)) = (&va.lens, &vb.lens) else {
            return Near::default();
        };
        let r = m.refraction.as_ref();
        let width = if m.border.is_some() {
            m.border_width.max(0.0)
        } else {
            0.0
        };
        let line = m.border.unwrap_or(m.color);
        let [deep, reach, soft] = m.mirror_shape();
        let mine = ma.mirrors();
        let place = |x: f64, y: f64, r: f64| {
            [
                (b.sx + x * b.g - a.sx) * to,
                (b.sy + y * b.g - a.sy) * to,
                r * b.g * to,
            ]
        };
        let glow = m.glow.or_else(|| vb.flash.shown(vb.layer.grow()));
        let glow = glow.map_or([0.0, 0.0, 1.0, 0.0], |g| {
            let [x, y, r] = place(g.x, g.y, g.r);
            [x, y, r, g.amount.max(0.0)]
        });
        let lit = vb.light.shown(m).map_or([0.0, 0.0, 1.0, 0.0], |l| {
            let [x, y, r] = place(l[0], l[1], l[2]);
            [x, y, r, l[3]]
        });
        let mirrors = if mine > 0.0 { m.mirrors() / mine } else { 0.0 };
        Near(
            [
                [(b.x - a.sx) * to, (b.y - a.sy) * to, b.hx * to, b.hy * to],
                [
                    b.r * to,
                    b.fr * to,
                    (k * to).max(1e-3),
                    m.bevel.max(2.0) * b.du * to,
                ],
                with(m.color, r.map_or(0.0, |r| unit(r.frost))),
                with(
                    line,
                    if width > 0.0 {
                        unit(m.border_alpha)
                    } else {
                        0.0
                    },
                ),
                [
                    r.map_or(0.0, |r| r.refract) * b.du * to,
                    f64::from(u8::from(r.is_some())),
                    width * b.g * to,
                    m.aim(self.pointer).0,
                ],
                [
                    m.shadow * m.strength,
                    m.shadow_softness * b.du * to,
                    m.shadow_offset * b.du * to,
                    b.du * to,
                ],
                [deep * b.g * to, reach * b.g * to, soft * b.g * to, mirrors],
                glow,
                lit,
            ],
            [f64::from(u8::from(ib > ia)), join],
        )
    }

    /// 着色器这一帧的参数。
    pub fn uniforms(&self, id: Id) -> Option<Uniforms> {
        let v = self.views.get(&id)?;
        let m = v.lens.as_ref()?;
        let light = match v.light_of.and_then(|id| self.views.get(&id)) {
            Some(from) => {
                let mut light = from.light;
                for i in 0..2 {
                    light.at[i] += light.home[i] - m.screen[i];
                }
                light
            }
            None => v.light,
        };
        Some(m.uniforms(&Around {
            dpr: self.dpr,
            window: self.window,
            pointer: self.pointer,
            glow: v.flash.shown(v.layer.grow()),
            light: light.shown(m),
            near: &v.near,
        }))
    }
}

impl View {
    /// 亮一下。`at` 是窗口里的位置（`None` 是正中）。
    pub fn strike(
        &mut self,
        at: Option<[f64; 2]>,
        choice: Option<[f64; 2]>,
        halo: bool,
        brief: bool,
    ) {
        let Some(host) = self.host else { return };
        let c = self.carried();
        let middle = host.middle();
        let home = [middle[0] + c.x, middle[1] + c.y];
        self.flash.strike(Strike {
            at: at.map_or([0.0; 2], |at| [at[0] - home[0], at[1] - home[1]]),
            shown: [host.w * c.sx, host.h * c.sy],
            on: choice.unwrap_or([host.w, host.h]),
            choice: choice.is_some(),
            halo,
            brief,
            share: 1.0,
        });
    }
}

fn with([r, g, b]: [f64; 3], a: f64) -> [f64; 4] {
    [r, g, b, a]
}

/// 一块按钮玻璃在屏幕上的形状（融合时用）。
struct Melt {
    g: f64,
    sx: f64,
    sy: f64,
    x: f64,
    y: f64,
    hx: f64,
    hy: f64,
    r: f64,
    fr: f64,
    rest: f64,
    du: f64,
}

impl Melt {
    fn of(v: &View) -> Option<Self> {
        let m = v.lens.as_ref()?;
        let g = if m.scale > 0.0 { m.scale } else { 1.0 };
        let radius = m.radius.min(m.hx - 0.5).min(m.hy - 0.5).max(0.0);
        let band = if m.refraction.is_some() {
            m.band * m.unit
        } else {
            0.0
        };
        let most = (m.hx.min(m.hy) - 0.5).max(0.0);
        Some(Self {
            g,
            sx: m.screen[0],
            sy: m.screen[1],
            x: m.screen[0] + m.body_x * g,
            y: m.screen[1],
            hx: m.hx.max(0.5 * m.unit) * g,
            hy: m.hy.max(0.5 * m.unit) * g,
            r: radius * g,
            fr: radius.max(band).min(most) * g,
            rest: super::view::DESIGN_HEIGHT * m.unit * g,
            du: m.unit * g,
        })
    }
}
