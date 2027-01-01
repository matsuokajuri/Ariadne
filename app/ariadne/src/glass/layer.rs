//! 按钮、卡片、输入框这一类玻璃怎么动：悬停微微鼓起，按下陷进去变清，松手弹回，水滴分出去又融回来。
//! 逐行照搬 liquid-glass 的 glass-layer.tsx。

use super::press::Stretch;
use super::spring::{Spring, cohesion, lerp, pull, smooth, springs, unit};
use super::surface::{self, FROST, Surface};
use super::view::{Bezel, DESIGN_HEIGHT, Droplet, Lens, Refraction, Rgb, Tuning};

const PRESS_SCALE: f64 = 1.08;
const HOVER_SCALE: f64 = 1.04;
const HOVER_GROW: f64 = 0.08;
const MAX_GROW_PX: f64 = 6.0;
const DROPLET_GAP: f64 = 0.25;
/// 盖在文字上时铺得更实：颜色、糊度、来去的快慢。
const OVER_TEXT: [f64; 4] = [0.85, 3.0, 14.0, 7.0];

/// 一排水滴一颗颗分出去（BUD）。
mod bud {
    pub const WAIT: f64 = 0.117;
    pub const LEAD: f64 = 0.05;
    pub const STAGGER: f64 = 0.02;
    pub const FROM: f64 = 0.5;
    pub const SEED: f64 = 0.35;
    pub const GROWN: f64 = 0.55;
    pub const GROWN_STEP: f64 = 0.05;
    pub const OVERSHOOT: f64 = 0.06;
    pub const SOFTNESS: f64 = 0.26;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Drops {
    #[default]
    None,
    #[allow(dead_code)] // 原版有，界面暂时用不到
    Merged,
    Apart,
}

/// 一颗水滴停在哪：离玻璃正中多远，多大。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bud {
    pub x: f64,
    pub y: f64,
    pub r: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Bend {
    #[default]
    Edge,
    Radial,
    #[allow(dead_code)] // 原版有，界面暂时用不到
    Bezel,
}

/// 原项目的 `optics`：没写的用玻璃本来的。
#[derive(Clone, Debug, PartialEq)]
pub struct Optics {
    pub tune: Tuning,
    /// 暗色页面上的底色（亮色页面上是白）。
    pub dark_color: Rgb,
    pub border: Option<(Rgb, f64)>,
    pub border_width: f64,
    pub outline: Option<(Rgb, f64, f64)>,
    pub frost_mix: f64,
    pub clear_blur: f64,
    pub clear_blur_edge: f64,
    pub refraction: Option<f64>,
    pub bend: Bend,
    pub bend_depth: Option<f64>,
    pub dispersion: Option<f64>,
    pub magnify: f64,
    pub zoom: f64,
    pub frame: bool,
    pub rim_shine: f64,
    pub light: f64,
    pub bevel: f64,
    pub pointer_light: bool,
    pub cursor_light: bool,
    pub shadow: f64,
    pub shadow_softness: f64,
    pub shadow_offset: f64,
    pub shadow_flush: bool,
}

impl Default for Optics {
    fn default() -> Self {
        Self {
            tune: Tuning::default(),
            dark_color: [0.0; 3],
            border: None,
            border_width: 1.0,
            outline: None,
            frost_mix: 1.0,
            clear_blur: 0.35,
            clear_blur_edge: 2.2,
            refraction: None,
            bend: Bend::Edge,
            bend_depth: None,
            dispersion: None,
            magnify: 0.0,
            zoom: 1.0,
            frame: false,
            rim_shine: 0.0,
            light: 1.0,
            bevel: 1.0,
            pointer_light: true,
            cursor_light: true,
            shadow: 1.0,
            shadow_softness: 1.0,
            shadow_offset: 1.0,
            shadow_flush: false,
        }
    }
}

/// 这块玻璃是什么做的、会不会动。
#[derive(Clone, Debug, PartialEq)]
pub struct Make {
    pub surface: Surface,
    pub floating: bool,
    pub amount: f64,
    pub dye: Option<(Rgb, f64)>,
    /// 整块染成这个颜色，不透（`tinted`）。
    pub paint: Option<Rgb>,
    /// 用 [`Surface::Frosted`]、[`Surface::Clear`] 而且另外说了怎么做（卡片）：边角更圆顺。
    pub looked: bool,
    pub tint: f64,
    pub blur: f64,
    /// 盖在文字上要不要铺实。
    pub covers: bool,
    pub optics: Optics,
    pub rest_height: Option<f64>,
    /// 悬停、按下会鼓起来，也会和旁边的融在一起。
    pub swell: bool,
    pub slack: [f64; 2],
    /// 宽度从不变：旁边不留凑整的余地。
    pub fixed_width: bool,
}

impl Default for Make {
    fn default() -> Self {
        Self {
            surface: Surface::Hybrid,
            floating: false,
            amount: 0.5,
            dye: None,
            paint: None,
            looked: false,
            tint: 0.6,
            blur: 0.0,
            covers: false,
            optics: Optics::default(),
            rest_height: None,
            swell: true,
            slack: [0.0; 2],
            fixed_width: false,
        }
    }
}

/// 玻璃贴在谁身上：那个东西不动时在窗口里的位置、大小、四个圆角，和它背后的底色。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Host {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub corners: [f64; 4],
    pub surface: Rgb,
}

impl Host {
    pub fn middle(&self) -> [f64; 2] {
        [self.x + self.w / 2.0, self.y + self.h / 2.0]
    }
}

#[derive(Clone, Debug, Default)]
pub struct Layer {
    pub hovered: bool,
    pub pressed: bool,
    /// 被拖着。
    pub held: bool,
    /// 贴着窗口角的整条：指着、按着照样亮，但不放大。一放大两边多出 6 个像素，和窗口的圆角就不同心了。
    pub firm: bool,
    pub over_text: Option<bool>,
    pub drops: Drops,
    pub buds: Vec<Bud>,
    /// 单颗水滴在按钮上面或者旁边（不是一排）。
    pub side: Side,
    has_droplet: bool,
    cover: f64,
    press: Spring,
    grow_x: Spring,
    grow_y: Spring,
    scale: Option<Spring>,
    drop: Spring,
    bud_clock: f64,
    bud_springs: Vec<Spring>,
    closing: f64,
    size: [f64; 2],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Side {
    #[default]
    Row,
    #[allow(dead_code)] // 原版有，界面暂时用不到
    Above,
    #[allow(dead_code)] // 原版有，界面暂时用不到
    Beside,
}

impl Layer {
    fn scale(&self) -> Spring {
        self.scale.unwrap_or(Spring::at(1.0))
    }

    fn max_scale(&self) -> f64 {
        if self.firm {
            return 1.0;
        }
        1.0 + (2.0 * MAX_GROW_PX) / self.size[0].max(1.0)
    }

    /// 宿主整个放大多少（字也跟着放大）。
    pub fn grow(&self) -> f64 {
        self.scale().x
    }

    fn row(&self) -> bool {
        !self.buds.is_empty()
    }

    pub fn step(&mut self, make: &Make, host: &Host, dt: f64, still: bool, visible: bool) -> bool {
        // 放大的上限按上一次画时量到的宽度算；还没画过就不设限。
        let moving = self.walk(make, dt, still, visible);
        self.size = [host.w, host.h];
        moving
    }

    fn walk(&mut self, make: &Make, dt: f64, still: bool, visible: bool) -> bool {
        self.has_droplet = self.drops != Drops::None;
        let to = f64::from(u8::from(self.over_text == Some(true)));
        let veiling = self.cover != to;
        if veiling {
            let speed = if to > 0.0 { OVER_TEXT[2] } else { OVER_TEXT[3] };
            self.cover += (to - self.cover) * (dt * speed).min(1.0);
            if still || (to - self.cover).abs() < 0.004 {
                self.cover = to;
            }
        }
        if still {
            let apart = self.has_droplet && self.drops == Drops::Apart;
            (self.press, self.grow_x, self.grow_y) = Default::default();
            self.drop = Spring::at(f64::from(u8::from(apart)));
            self.bud_springs.fill(self.drop);
            self.closing = if apart { 0.0 } else { 1.0 };
            self.scale = None;
            return false;
        }
        let hov = f64::from(u8::from(self.hovered));
        let down = self.pressed || (make.swell && self.held);
        let target = if down {
            PRESS_SCALE.min(self.max_scale())
        } else if hov > 0.0 {
            HOVER_SCALE.min(self.max_scale())
        } else {
            1.0
        };
        let a = self
            .press
            .step(f64::from(u8::from(down)), springs::PRESS, dt);
        let b = self.grow_x.step(hov, springs::HOVER_X, dt);
        let c = self.grow_y.step(hov, springs::HOVER_Y, dt);
        let mut scale = self.scale();
        let d = scale.step(target, springs::PRESS, dt);
        self.scale = Some(scale);
        let apart = self.drops == Drops::Apart && visible && !self.pressed;
        let row = self.row();
        let gone = f64::from(u8::from(apart));
        let mut e = self.has_droplet && {
            let t = match (row, apart) {
                (true, true) => springs::BUD_BODY,
                (true, false) => springs::BUD_IN,
                (false, true) => springs::DROPLET_OUT,
                (false, false) => springs::DROPLET_IN,
            };
            self.drop.step(gone, t, dt)
        };
        self.bud_clock = if row && apart {
            self.bud_clock + dt
        } else {
            0.0
        };
        self.bud_springs.resize(self.buds.len(), Spring::default());
        for (i, s) in self.bud_springs.iter_mut().enumerate() {
            let after = if i == 0 {
                0.0
            } else {
                bud::LEAD + (i - 1) as f64 * bud::STAGGER
            };
            let out = apart && self.bud_clock >= bud::WAIT + after;
            let t = if out {
                springs::BUD_OUT
            } else {
                springs::BUD_IN
            };
            e |= s.step(f64::from(u8::from(out)), t, dt) || (apart && !out);
        }
        self.closing = unit(self.closing + (if apart { -1.0 } else { 1.0 }) * dt * 12.0);
        a || b || c || d || e || veiling
    }

    fn bud_at(&self, i: usize) -> (f64, f64, f64) {
        let b = self.buds[i];
        let d = self
            .bud_springs
            .get(i)
            .map_or(0.0, |s| s.x)
            .min(1.0 + bud::OVERSHOOT);
        let grown = (bud::GROWN + i as f64 * bud::GROWN_STEP).min(1.0);
        let size = lerp(bud::SEED, 1.0, smooth(0.0, grown, d));
        let x = lerp(lerp(self.buds[0].x, b.x, unit(bud::FROM)), b.x, d);
        (x, size, d)
    }

    /// 这一帧的镜片。`stretch` 是被拖成的样子。
    pub fn lens(&self, make: &Make, host: &Host, stretch: Stretch) -> Option<Lens> {
        let (w, h) = (host.w, host.h);
        if w < 2.0 || h < 2.0 {
            return None;
        }
        let o = &make.optics;
        let dark = surface::luminance(host.surface) <= 0.5;
        let painted = make.paint.is_some();
        let color = make
            .paint
            .unwrap_or(if dark { o.dark_color } else { [1.0; 3] });
        let shortest = w.min(h);
        let px_corner = host.corners[0];
        let corner = (px_corner < shortest / 2.0 - 0.5).then_some(px_corner);
        let uneven = host.corners.iter().any(|r| (r - px_corner).abs() > 0.01);
        let corners = (corner.is_some() && uneven).then_some(host.corners);

        let p = self.press.x.clamp(-0.12, 1.15);
        let s = self.scale().x.max(0.5);
        let k = lerp(1.0, PRESS_SCALE.min(self.max_scale()), p) / s;
        let grow = if self.firm { 0.0 } else { (h * HOVER_GROW) / s };
        let row = self.row();
        let t = if self.has_droplet {
            self.drop.x.clamp(0.0, if row { 1.2 } else { 1.06 })
        } else {
            0.0
        };
        let bud_pull = match self.buds[..] {
            [a, b, ..] if self.side == Side::Row => {
                (w / 2.0 - (a.x - a.r - (b.x - b.r - a.x - a.r).max(0.0))).max(0.0)
            }
            _ => 0.0,
        };
        let (mut bud_rise, mut bud_side) = (0.0, 0.0);
        if let Some(b) = self.buds.first() {
            match self.side {
                Side::Row => {}
                Side::Above => bud_rise = (-h / 2.0 - (b.y - b.r)).max(0.0),
                Side::Beside if b.x < 0.0 => bud_side = -(-w / 2.0 - (b.x - b.r)).max(0.0),
                Side::Beside => bud_side = (b.x + b.r - w / 2.0).max(0.0),
            }
        }
        let pulls = if row {
            bud_pull * t
        } else {
            h * (1.0 + DROPLET_GAP) * t
        };
        let rise = bud_rise * (1.0 - t);
        let aside = bud_side.abs() * (1.0 - t);
        let sideways = if bud_side == 0.0 {
            0.0
        } else {
            bud_side.signum()
        };
        let sh = make.rest_height.unwrap_or(h).max(1.0);
        let hy = (h / 2.0) * k + grow * self.grow_y.x;
        let drop_x = (w / 2.0 - h / 2.0) * k
            + grow
                * lerp(
                    self.grow_x.x - self.grow_y.x,
                    self.grow_x.x * 0.5,
                    smooth(0.0, 0.15, t),
                );
        let swing = match self.buds.last() {
            Some(b) => ((b.x - (w / 2.0 - bud_pull)) * bud::OVERSHOOT).ceil() + 2.0,
            None => 0.0,
        };
        let reach = ((w / 2.0) * k + grow * self.grow_x.x).max(if !row && t > 0.001 {
            drop_x + hy
        } else {
            0.0
        });
        let (px, py) = (stretch.sx, stretch.sy);
        let most = if px == 1.0 && py == 1.0 {
            0.0
        } else if w.max(h) <= pull::SMALL_UNTIL {
            pull::SMALL_STRETCH_MAX
        } else {
            pull::STRETCH_MAX
        };
        let melt = if make.swell {
            (cohesion::softness(h) / 4.0).ceil() + 3.0
        } else {
            0.0
        };
        let casts = o.shadow > 0.0;
        let softly =
            (if make.swell { 34.0 } else { 34.0 * 0.6 }) * o.shadow_softness.max(0.05) * 1.5;
        let below = ((if make.swell { 22.0 } else { 22.0 * 0.5 }) * o.shadow_offset.max(0.0) * 1.6
            + softly)
            / DESIGN_HEIGHT;
        let beside = if casts && o.shadow_softness > 1.0 {
            ((sh * softly) / DESIGN_HEIGHT).ceil() + 8.0
        } else {
            0.0
        };
        let bezel_width = match (o.bend, o.bend_depth) {
            (Bend::Bezel, None) => (0.3 * shortest).min(36.0),
            (Bend::Bezel, Some(d)) => unit(d) * shortest / 2.0,
            _ => 0.0,
        };
        let bezel = (bezel_width > 0.0).then(|| Bezel {
            depth: bezel_width,
            bend: o.refraction.unwrap_or(2.0) * 0.5 * bezel_width,
            zoom: o.zoom,
            split: 0.2 * o.dispersion.unwrap_or(0.6).max(0.0),
            shine: o.rim_shine,
        });
        let outward = match bezel {
            Some(b) if b.bend < 0.0 => (-b.bend).ceil() + 2.0,
            _ => 0.0,
        };
        let mut face = (make.surface != Surface::Liquid && !painted)
            .then(|| surface::face(make.surface, [w, sh], dark, make.floating, make.amount));
        if let Some(face) = &mut face
            && make.looked
        {
            face.squircle = true;
            face.tint = make.dye;
        }
        let face_room = face.as_ref().map_or(0.0, |x| {
            let far = FROST.max(x.frost.unwrap_or(0.0)).max(x.shadow.sigma);
            (2.5 * far).ceil() + 2.0
        });
        let frame = (face.is_none() && o.frame && !painted).then(|| surface::frame(dark, 1.0));
        let frame_room = match (&frame, make.fixed_width) {
            (None, _) => 0.0,
            (Some(_), true) => 14.0,
            (Some(_), false) => 26.0,
        };
        let beside_for = |stretch: f64| {
            [
                8.0,
                face_room,
                frame_room,
                (reach * (1.0 + stretch) - w / 2.0 + 2.0).ceil(),
                melt,
                swing,
                beside,
                outward,
                if bud_side == 0.0 {
                    0.0
                } else {
                    bud_side.abs().ceil() + 10.0
                },
            ]
            .into_iter()
            .fold(0.0, f64::max)
        };
        let above_for = |stretch: f64| {
            [
                10.0,
                face_room,
                frame_room,
                (hy * (1.0 + stretch) - h / 2.0 + 2.0).ceil(),
                melt,
                (beside / 3.0).ceil(),
                outward,
                if bud_rise == 0.0 {
                    0.0
                } else {
                    bud_rise.ceil() + 10.0
                },
            ]
            .into_iter()
            .fold(0.0, f64::max)
        };
        let pad_x = beside_for(most);
        let above = above_for(most);
        let pad_bottom = match &face {
            Some(x) => face_room + x.shadow.y,
            None if !casts => above,
            None => {
                (sh * (below + 0.08).max(0.8) + 4.0).round() + if beside > 0.0 { 8.0 } else { 0.0 }
            }
        }
        .max(outward);
        let slack = make.slack[0] > 0.0 || make.slack[1] > 0.0;
        let grain = 24.0;
        let pad_top = above
            + if slack {
                (grain - ((h.ceil() + above + pad_bottom) % grain)) % grain
            } else {
                0.0
            };
        let room = if most > 0.0 {
            [pad_x - beside_for(0.0), above - above_for(0.0)]
        } else {
            [0.0; 2]
        };
        let spare = if make.slack[0] > 0.0 && !make.fixed_width {
            (128.0 - ((w.ceil() + 2.0 * pad_x) % 128.0)) % 128.0
        } else {
            0.0
        };
        let pc = unit(self.press.x);
        let to = sh / DESIGN_HEIGHT;
        let bevel = lerp(DESIGN_HEIGHT * 0.42, 62.0, pc);
        let rounder = hy / (h / 2.0);
        let radius = corner.map_or(999.0, |c| c * rounder);
        let over = if make.covers || face.as_ref().is_some_and(|x| x.kit_light.is_some()) {
            self.cover
        } else {
            0.0
        };
        let own = unit(lerp(make.tint, make.tint.max(OVER_TEXT[0]), over));
        let blur = lerp(make.blur, make.blur.max(OVER_TEXT[1]), over);
        if let Some(x) = &mut face
            && x.kit_light.is_some()
        {
            x.kit_light = Some(own);
        }
        let strength = o.light.clamp(0.0, 3.0).max(1e-4);
        let bridge = h * 0.34 * py * smooth(0.0, 0.15, t) * (1.0 - smooth(0.8, 1.0, t));
        let dip = (hy * py).hypot((pulls * k * px) / 2.0) - hy * py;
        let droplets = (0..self.buds.len())
            .filter_map(|i| {
                let (x, size, d) = self.bud_at(i);
                let b = self.buds[i];
                (d > 0.001).then(|| {
                    let soft =
                        sh * bud::SOFTNESS * smooth(0.0, 0.15, d) * (1.0 - smooth(0.8, 1.0, d));
                    Droplet {
                        x,
                        y: b.y + rise / 2.0,
                        r: b.r * size,
                        k: soft * (1.0 - 0.6 * self.closing),
                    }
                })
            })
            .collect();
        let droplet = if !row && t > 0.001 {
            Droplet {
                x: drop_x * px,
                y: 0.0,
                r: hy * py,
                k: lerp(bridge, bridge.min(4.0 * dip), self.closing),
            }
        } else {
            Droplet::default()
        };
        let depth = o.bend_depth.unwrap_or(1.0).max(0.05);
        let has_frost = face.as_ref().map(|x| x.frost.unwrap_or(FROST));
        let middle = host.middle();
        let mut tuned = o.tune;
        tuned.bend_depth = o.bend_depth.unwrap_or(1.0);
        Some(Lens {
            left: -pad_x,
            top: -pad_top,
            width: w + 2.0 * pad_x + spare,
            height: h + pad_top + pad_bottom,
            room,
            unit: to,
            cx: pad_x + w / 2.0,
            cy: pad_top + h / 2.0 - rise / 2.0,
            hx: ((w / 2.0 - pulls / 2.0) * k + grow * self.grow_x.x) * px + aside / 2.0,
            hy: hy * py + rise / 2.0,
            radius,
            corners: corners.map(|c| c.map(|r| r * rounder)),
            body_x: (-pulls / 2.0) * k * px + (sideways * aside) / 2.0,
            droplet,
            droplets,
            blob: None,
            bevel: corner.map_or(bevel, |_| bevel.min((radius / to) * 1.2)) * o.bevel.max(0.05),
            band: if corner.is_none() || self.has_droplet {
                0.0
            } else {
                bevel * 0.35 * depth
            },
            shadow: (0.12 * lerp(0.55, 1.0, pc) * o.shadow.max(0.0)) / strength,
            shadow_softness: 34.0 * lerp(0.6, 1.0, pc) * o.shadow_softness.max(0.05),
            shadow_offset: 22.0 * lerp(0.5, 1.0, pc) * o.shadow_offset.max(0.0),
            shadow_flush: o.shadow_flush,
            strength,
            tune: tuned,
            color,
            border: o.border.map(|(c, _)| c),
            border_alpha: o.border.map_or(1.0, |(_, a)| unit(a)),
            border_width: o.border_width,
            outline: o.outline.filter(|_| !painted),
            surface: host.surface,
            edge_clear: 0.2,
            cursor_light: o.cursor_light,
            pointer_light: o.pointer_light,
            reflection: (!painted).then_some(sh),
            refraction: (!painted).then(|| Refraction {
                refract: lerp(44.0, 37.0, pc) * o.refraction.unwrap_or(1.0).max(0.0),
                magnify: o.magnify.max(0.0),
                dispersion: o.dispersion.unwrap_or(0.12).max(0.0),
                blur_center: o.clear_blur.max(0.0),
                blur_edge: o.clear_blur_edge.max(0.0),
                frost: if has_frost.is_some() { 0.0 } else { own },
                blur: has_frost.unwrap_or(blur),
                blur_mix: o.frost_mix,
                radial: if o.bend == Bend::Radial {
                    0.065 * o.refraction.unwrap_or(1.0).max(0.0)
                } else {
                    0.0
                },
                bezel,
                tab: None,
            }),
            face,
            frame,
            glow: None,
            screen: [middle[0] + stretch.x, middle[1] + stretch.y],
            scale: s,
        })
    }
}
