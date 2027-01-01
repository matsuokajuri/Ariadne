//! 滑块、开关、勾选框上的那块小玻璃：平时是磨砂的，按住就涨大、变清，像放大镜一样看见底下的轨道。
//! 逐行照搬 liquid-glass 的 controls（RangeSlider.tsx、Switch.tsx、Checkbox.tsx、glass/physics.ts、glass/runtime.ts）。
//!
//! 长度都用原项目的设计单位，[`Knob::unit`] 是一个单位多少像素。

use bytemuck::{Pod, Zeroable};

use super::spring::{Spring, lerp, light, springs, tune, unit};
use super::view::Rgb;

#[derive(Clone, Copy, Debug)]
struct Optics {
    refraction: f64,
    rest_refraction: f64,
    bevel: f64,
    corner: f64,
    magnification: f64,
    dispersion: f64,
    blur_center: f64,
    blur_edge: f64,
    frost_blur: f64,
    rim: f64,
    top_reflection: f64,
    inner: f64,
    caustic: f64,
    shadow: f64,
    shadow_softness: f64,
    shadow_offset: f64,
}

const SLIDER: Optics = Optics {
    refraction: 37.0,
    rest_refraction: 6.0,
    bevel: 62.0,
    corner: 126.0,
    magnification: 0.0,
    dispersion: 0.12,
    blur_center: 0.35,
    blur_edge: 2.2,
    frost_blur: 4.0,
    rim: 0.55,
    top_reflection: 0.3,
    inner: 0.1,
    caustic: 0.08,
    shadow: 0.12,
    shadow_softness: 34.0,
    shadow_offset: 22.0,
};

impl Optics {
    fn scaled(self, k: f64) -> Self {
        Self {
            refraction: self.refraction * k,
            rest_refraction: self.rest_refraction * k,
            bevel: self.bevel * k,
            shadow_softness: self.shadow_softness * k,
            shadow_offset: self.shadow_offset * k,
            ..self
        }
    }
}

/// 一帧里那块玻璃的样子。
#[derive(Clone, Copy, Debug, Default)]
struct Shape {
    x: f64,
    y: f64,
    hx: f64,
    hy: f64,
    radius: f64,
    bevel: f64,
    refract: f64,
    mag: f64,
    disp: f64,
    blur_center: f64,
    blur_edge: f64,
    frost: f64,
    rim: f64,
    caustic: f64,
    inner: f64,
    top_refl: f64,
    shadow: f64,
    shadow_softness: f64,
    shadow_offset: f64,
    stretch: [f64; 2],
    shift: f64,
    /// 磨砂的颜色：正中和边上；`None` 用主题自己的。
    frosted: Option<[Rgb; 2]>,
}

/// 按下去 `press` 成时的样子：从 `rest` 涨到 `held`。
fn pressed(press: f64, rest: [f64; 2], held: [f64; 2], frost_at_rest: f64, o: &Optics) -> Shape {
    let p = press.clamp(-0.12, 1.15);
    let pc = unit(press);
    let hx = lerp(rest[0] / 2.0, held[0] / 2.0, p);
    let hy = lerp(rest[1] / 2.0, held[1] / 2.0, p);
    let frost = frost_at_rest * (1.0 - pc);
    let clear = 1.0 - frost;
    Shape {
        hx,
        hy,
        radius: lerp(rest[1] / 2.0, o.corner, pc).min(hx.min(hy) - 1.0),
        bevel: lerp(rest[1] * 0.42, o.bevel, pc).max(2.0),
        refract: lerp(o.rest_refraction, o.refraction, pc) * lerp(0.06, 1.0, clear),
        mag: o.magnification * pc,
        disp: o.dispersion * clear,
        blur_center: lerp(o.blur_center, o.frost_blur, frost),
        blur_edge: lerp(o.blur_edge, o.frost_blur, frost),
        frost,
        rim: o.rim * lerp(0.04, 1.0, clear),
        caustic: o.caustic * clear,
        inner: o.inner * clear,
        top_refl: o.top_reflection * clear,
        shadow: o.shadow * lerp(0.55, 1.0, pc) * clear,
        shadow_softness: o.shadow_softness * lerp(0.6, 1.0, pc),
        shadow_offset: o.shadow_offset * lerp(0.5, 1.0, pc),
        stretch: [1.0, 1.0],
        ..Shape::default()
    }
}

/// 滑块（RangeSlider.tsx）。
pub mod slider {
    pub const TRACK: f64 = 32.0;
    pub const LENS: [f64; 2] = [245.0, 120.0];
    pub const REST: [f64; 2] = [132.0, 68.0];
    pub const PRESS_LEAD: f64 = 22.0;
    /// 画布比轨道多出来的：左右、上、下。
    pub const MARGIN: [f64; 3] = [80.0, 80.0, 220.0];
    pub const MOTION_STRETCH: f64 = 3.0;
    pub const SMOOTHING: f64 = 30.0;
}

/// 开关（Switch.tsx）。
pub mod switch {
    pub const TRACK: [f64; 2] = [137.0, 60.0];
    pub const KNOB: [f64; 2] = [81.0, 51.0];
    pub const PAD: f64 = (TRACK[1] - KNOB[1]) / 2.0;
    pub const TRAVEL: f64 = TRACK[0] - KNOB[0] - PAD * 2.0;
    pub const MARGIN: [f64; 3] = [60.0, 50.0, 130.0];
    pub const LENS_SCALE: f64 = 1.55;
    pub const REFRACTION: f64 = 26.0;
    pub const BOUNCE: f64 = 0.3;
    /// 甩一下就过去：每毫秒多少像素，看最近多少毫秒。
    pub const FLICK: [f64; 2] = [0.11, 80.0];
}

/// 勾选框（Checkbox.tsx）。
pub mod check {
    pub const BOX: f64 = 100.0;
    pub const MARGIN: [f64; 3] = [40.0, 40.0, 120.0];
    pub const CAP: f64 = 1.2;
    pub const REST_BEND: f64 = 0.55;
    pub const SWELL: f64 = 1.18;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// 滑块：整条多长（像素）。
    Slider {
        length: f64,
    },
    Switch,
    /// 勾选框：圆角（盒子算 100；50 是圆的）。
    Check {
        radius: f64,
    },
}

/// 主题里的颜色（tokens.ts）。
#[derive(Clone, Copy, Debug)]
pub struct Tokens {
    pub surface: Rgb,
    pub frosted: [Rgb; 2],
}

const fn hex(c: u32) -> Rgb {
    [
        ((c >> 16) & 255) as f64 / 255.0,
        ((c >> 8) & 255) as f64 / 255.0,
        (c & 255) as f64 / 255.0,
    ]
}

pub const fn tokens(dark: bool) -> Tokens {
    if dark {
        Tokens {
            surface: hex(0x17_18_1c),
            frosted: [hex(0x2a_2c_31), hex(0x1c_1d_21)],
        }
    } else {
        Tokens {
            surface: hex(0xde_df_e2),
            frosted: [hex(0xf9_fa_fc), hex(0xe2_e4_e9)],
        }
    }
}

#[derive(Clone, Debug)]
struct Drag {
    from: f64,
    start: f64,
    before: f64,
    moved: bool,
    /// 最近经过的地方：`(x, 毫秒)`。
    trail: Vec<(f64, f64)>,
}

/// 一个控件。
#[derive(Clone, Debug)]
pub struct Knob {
    pub kind: Kind,
    /// 一个设计单位多少像素：滑块是轨道高 ÷ 32，开关是高 ÷ 60，勾选框是边长 ÷ 100。
    pub unit: f64,
    /// 控件的左上角在窗口里的哪儿：滑块是轨道的左上角。
    pub at: [f64; 2],
    /// 从右往左：界面左右翻转了。这里别处都按从左往右算，只有鼠标在哪儿、画在哪儿翻过来。
    pub flip: bool,
    pub dark: bool,
    pub surface: Rgb,
    pub off: bool,
    /// 现在该在哪：滑块是 0 到 1，开关、勾选框是 0 或 1。
    pub target: f64,
    value: Spring,
    press: Spring,
    stretch: f64,
    pressed: bool,
    dragged: Option<f64>,
    drag: Option<Drag>,
    glow: Spring,
    glow_at: [f64; 2],
    glow_held: bool,
    glow_key: bool,
    /// 上一帧画出来的玻璃：正中、半宽、半高（设计单位）。
    last: [f64; 4],
    aim: Option<i32>,
    light_dir: [f64; 2],
    light: [f64; 4],
}

impl Knob {
    pub fn new(kind: Kind, unit: f64, value: f64) -> Self {
        Self {
            kind,
            unit,
            at: [0.0; 2],
            flip: false,
            dark: false,
            surface: tokens(false).surface,
            off: false,
            target: value,
            value: Spring::at(value),
            press: Spring::default(),
            stretch: 0.0,
            pressed: false,
            dragged: None,
            drag: None,
            glow: Spring::default(),
            glow_at: [0.0; 2],
            glow_held: false,
            glow_key: false,
            last: [0.0; 4],
            aim: None,
            light_dir: [0.0, -1.0],
            light: [0.0, 0.0, 1.0, 0.0],
        }
    }

    /// 该到 `to` 去。差得不到一个像素的直接放过去：放着歌的时候一点点往前走，用不着一直动。
    pub fn head_for(&mut self, to: f64) {
        self.target = to;
        if let Kind::Slider { length } = self.kind
            && self.drag.is_none()
            && ((to - self.value.x) * length).abs() < 1.0
        {
            self.value = Spring::at(to);
        }
    }

    fn margin(&self) -> [f64; 3] {
        match self.kind {
            Kind::Slider { .. } => slider::MARGIN,
            Kind::Switch => switch::MARGIN,
            Kind::Check { .. } => check::MARGIN,
        }
    }

    /// 控件多宽（设计单位）。
    fn wide(&self) -> f64 {
        match self.kind {
            Kind::Slider { length } => length / self.unit,
            Kind::Switch => switch::TRACK[0],
            Kind::Check { .. } => check::BOX,
        }
    }

    /// 离控件左边 `x` 个像素的地方，从值是 0 的那一头量起是多少。
    fn along(&self, x: f64) -> f64 {
        if self.flip {
            self.wide() * self.unit - x
        } else {
            x
        }
    }

    /// 画布（玻璃和影子可能到的地方）的左上角和大小，在窗口里的像素。
    pub fn canvas(&self) -> [f64; 4] {
        let [x, top, bottom] = self.margin();
        let w = self.wide();
        let (h, down) = match self.kind {
            // 滑块的画布从轨道正中往上、往下算。
            Kind::Slider { .. } => (0.0, slider::TRACK / 2.0),
            Kind::Switch => (switch::TRACK[1], 0.0),
            Kind::Check { .. } => (check::BOX, 0.0),
        };
        [
            self.at[0] - x * self.unit,
            self.at[1] + (down - top) * self.unit,
            (w + x * 2.0) * self.unit,
            (h + top + bottom) * self.unit,
        ]
    }

    /// 轨道的颜色填到哪（离值是 0 的那一头多少像素）、填得多浓；勾选框是勾了几成。
    pub fn filled(&self) -> [f64; 2] {
        match self.kind {
            Kind::Slider { length } => [
                (self.value.x * length).max(slider::TRACK * self.unit),
                f64::from(u8::from(self.value.x > 0.0)),
            ],
            Kind::Switch => [switch::TRACK[0] * self.unit, unit(self.value.x)],
            Kind::Check { .. } => [unit(self.value.x); 2],
        }
    }

    fn slider_shape(&self, length: f64) -> Shape {
        let long = (length / self.unit).max(1.0);
        let mut s = pressed(self.press.x, slider::REST, slider::LENS, 1.0, &SLIDER);
        let pc = unit(self.press.x);
        let inset = s.hx * (1.0 - 0.44 * pc);
        let x = (self.value.x * long - slider::PRESS_LEAD * pc)
            .max(inset)
            .min(long - inset);
        s.x = slider::MARGIN[0] + x;
        s.y = slider::MARGIN[1];
        s.stretch = [1.0 + self.stretch.abs(), 1.0 - self.stretch.abs() * 0.45];
        s.shift = self.stretch * -60.0;
        s.frosted = Some([[1.0; 3], hex(0xe9_eb_ef)]);
        s
    }

    fn shape(&self) -> Shape {
        match self.kind {
            Kind::Slider { length } => self.slider_shape(length),
            Kind::Switch => {
                let k = (switch::KNOB[1] * switch::LENS_SCALE) / 120.0;
                let o = Optics {
                    refraction: switch::REFRACTION,
                    corner: 999.0,
                    ..SLIDER.scaled(k)
                };
                let held = switch::KNOB.map(|v| v * switch::LENS_SCALE);
                Shape {
                    x: switch::MARGIN[0]
                        + switch::PAD
                        + switch::KNOB[0] / 2.0
                        + self.value.x * switch::TRAVEL,
                    y: switch::MARGIN[1] + switch::TRACK[1] / 2.0,
                    frosted: Some([[1.0; 3], hex(0xe9_eb_ef)]),
                    ..pressed(self.press.x, switch::KNOB, held, 1.0, &o)
                }
            }
            Kind::Check { radius } => {
                let scaled = SLIDER.scaled((check::BOX * check::CAP * check::SWELL) / 120.0);
                let o = Optics {
                    rest_refraction: scaled.refraction * check::REST_BEND,
                    corner: radius * check::CAP * check::SWELL,
                    ..scaled
                };
                let rest = [check::BOX * check::CAP; 2];
                let held = rest.map(|v| v * check::SWELL);
                let s = pressed(self.press.x, rest, held, 0.0, &o);
                Shape {
                    radius: radius * (s.hy / (check::BOX / 2.0)),
                    x: check::MARGIN[0] + check::BOX / 2.0,
                    y: check::MARGIN[1] + check::BOX / 2.0,
                    ..s
                }
            }
        }
    }

    /// 按在 `x`（离控件左边多少像素）。滑块按在玻璃外面就直接过去：返回新的位置。
    pub fn down(&mut self, x: f64, ms: f64) -> Option<f64> {
        if self.off || self.drag.is_some() {
            return None;
        }
        let x = self.along(x);
        self.pressed = true;
        let mut start = self.target;
        let mut gone = None;
        if let Kind::Slider { length } = self.kind {
            let s = self.slider_shape(length);
            if (x / self.unit - (s.x - slider::MARGIN[0])).abs() > s.hx + 8.0 {
                start = x / length;
                gone = Some(unit(start));
            }
        }
        self.drag = Some(Drag {
            from: x,
            start,
            before: self.target,
            moved: false,
            trail: vec![(x, ms)],
        });
        gone
    }

    /// 按着移到 `x`。滑块返回新的位置。
    pub fn drag_to(&mut self, x: f64, ms: f64) -> Option<f64> {
        let x = self.along(x);
        let d = self.drag.as_mut()?;
        let dx = x - d.from;
        match self.kind {
            Kind::Slider { length } => {
                d.moved |= dx.abs() > 3.0;
                Some(unit(d.start + dx / length))
            }
            Kind::Switch => {
                d.trail.push((x, ms));
                while d.trail.len() > 2 && ms - d.trail[0].1 > switch::FLICK[1] {
                    d.trail.remove(0);
                }
                if d.moved || dx.abs() >= 3.0 {
                    d.moved = true;
                    self.dragged = Some(unit(d.start + dx / (switch::TRAVEL * self.unit)));
                }
                None
            }
            Kind::Check { .. } => None,
        }
    }

    /// 松手（`x` 是 `None` 就是被打断了）。返回该变成的值。
    pub fn up(&mut self, x: Option<f64>, ms: f64) -> Option<f64> {
        self.pressed = false;
        let at = self.dragged.take();
        let d = self.drag.take()?;
        let Some(x) = x.map(|x| self.along(x)) else {
            return (matches!(self.kind, Kind::Slider { .. }) && !d.moved).then_some(d.before);
        };
        if self.off || self.kind != Kind::Switch {
            return None;
        }
        let (from, when) = d.trail[0];
        let span = ms - when;
        let speed = if span > 0.0 && span <= switch::FLICK[1] * 2.0 {
            (x - from) / span
        } else {
            0.0
        };
        let on = if !d.moved {
            self.target < 0.5
        } else if speed.abs() >= switch::FLICK[0] {
            speed > 0.0
        } else {
            at.unwrap_or(0.0) > 0.5
        };
        Some(f64::from(u8::from(on)))
    }

    pub fn key(&mut self, down: bool) {
        if down && !self.glow_key && !self.glow_held {
            self.glow_at = [0.0; 2];
        }
        self.glow_key = down;
    }

    /// 走一步。`beam` 是按在这个控件上的鼠标（窗口里的位置）；没按着是 `None`。
    pub fn step(&mut self, dt: f64, still: bool, beam: Option<[f64; 2]>) -> bool {
        let to = self.dragged.unwrap_or(self.target);
        let down = f64::from(u8::from(self.pressed));
        let mut moving = false;
        if still {
            (self.value, self.press, self.stretch) = (Spring::at(to), Spring::at(down), 0.0);
        } else {
            moving = match self.kind {
                Kind::Slider { length } => {
                    let a = self.value.step(to, tune(slider::SMOOTHING, 1.0), dt);
                    let speed = self.value.v * (length / self.unit).max(1.0);
                    let stretch = (speed * 3e-5 * slider::MOTION_STRETCH).clamp(-0.04, 0.04);
                    self.stretch += (stretch - self.stretch) * (dt * 18.0).min(1.0);
                    let b = self.press.step(down, springs::PRESS, dt);
                    a || b || self.stretch.abs() > 1e-4
                }
                Kind::Switch => {
                    let held = self.dragged.is_some();
                    let travelling = !held && (self.value.x - to).abs() > 0.08;
                    let by = if held {
                        tune(40.0, 1.0)
                    } else {
                        tune(15.0, 1.0 - switch::BOUNCE)
                    };
                    let a = self.value.step(to, by, dt);
                    let down = if travelling { 1.0 } else { down };
                    self.press.step(down, springs::PRESS, dt) || a
                }
                Kind::Check { .. } => {
                    let a = self.value.step(to, tune(18.0, 1.0), dt);
                    self.press.step(down, springs::PRESS, dt) || a
                }
            };
        }
        moving | self.shine(dt, still, beam)
    }

    /// 按下去的那点光。
    fn shine(&mut self, dt: f64, still: bool, beam: Option<[f64; 2]>) -> bool {
        let [x, y, hx, hy] = self.last;
        let u = self.unit;
        match beam {
            None => self.glow_held = false,
            Some(at) if hx > 0.0 && !self.glow_held && !self.off => {
                let [left, top, ..] = self.canvas();
                let off = [at[0] - left - x * u, at[1] - top - y * u];
                if off[0].abs() <= hx * u && off[1].abs() <= hy * u {
                    (self.glow_held, self.glow_at) = (true, off);
                }
            }
            Some(_) => {}
        }
        let held = self.glow_held || self.glow_key;
        let target = if held { light::PRESS } else { 0.0 };
        let moving = if still {
            self.glow = Spring::at(target);
            false
        } else {
            let t = if held {
                tune(
                    std::f64::consts::TAU / light::RISE,
                    1.0 - light::RISE_BOUNCE,
                )
            } else {
                tune(std::f64::consts::TAU / light::FADE, 1.0)
            };
            self.glow.step(target, t, dt)
        };
        let shine = unit(self.glow.x);
        let strength = if self.dark {
            light::STRENGTH_DARK
        } else {
            light::STRENGTH
        };
        let span = (light::SIZE * 2.0 * hx.max(hy) * u).clamp(light::SIZE_MIN, light::SIZE_MAX);
        self.light = if shine > 0.0 {
            [
                self.glow_at[0] / u,
                self.glow_at[1] / u,
                span / u,
                shine * strength,
            ]
        } else {
            [0.0, 0.0, 1.0, 0.0]
        };
        moving
    }

    /// 着色器这一帧的参数。`pointer` 是鼠标在窗口里的位置，`mix` 是光跟着它几成。
    pub fn uniforms(&mut self, dpr: f64, pointer: [f64; 2], mix: f64) -> KnobUniforms {
        let mut s = self.shape();
        if self.flip {
            s.x = self.margin()[0] * 2.0 + self.wide() - s.x;
            s.shift = -s.shift;
        }
        self.last = [s.x, s.y, s.hx * s.stretch[0], s.hy * s.stretch[1]];
        let [left, top, w, h] = self.canvas();
        let d = [
            pointer[0] - left - s.x * self.unit,
            pointer[1] - top - s.y * self.unit,
        ];
        if d[0].hypot(d[1]) > 0.5 {
            // 光的方向按半度取整。
            let aim = (d[1].atan2(d[0]) * (360.0 / std::f64::consts::PI)).round();
            self.aim = Some(aim as i32);
            let a = aim * std::f64::consts::PI / 360.0;
            self.light_dir = [a.cos(), a.sin()];
        }
        let to = self.unit * dpr;
        let [center, edge] = s.frosted.unwrap_or(tokens(self.dark).frosted);
        let f = |v: f64| v as f32;
        KnobUniforms {
            uFrostCenter: center.map(f),
            uFrost: f(s.frost),
            uFrostEdge: edge.map(f),
            uInner: f(s.inner),
            uSurface: self.surface.map(f),
            uTopRefl: f(s.top_refl),
            uLight: self.light.map(f),
            uPage: [0.0, 0.0, 1.0, 1.0],
            uGrow: [1.0, 1.0, 1.0, 0.0],
            uSize: [f((w * dpr).round().max(2.0)), f((h * dpr).round().max(2.0))],
            uCenter: [f(s.x), f(s.y)],
            uStretch: s.stretch.map(f),
            uHalf: [f(s.hx.max(0.5)), f(s.hy.max(0.5))],
            uShift: [f(s.shift), 0.0],
            uLightDir: self.light_dir.map(f),
            uAt: [f(left * dpr), f(top * dpr)],
            uUnit: f(to),
            uDevicePx: f(1.0 / to),
            uRadius: f(s.radius.min(s.hx.min(s.hy) - 0.5).max(0.0)),
            uBevel: f(s.bevel.max(1.0)),
            uRefract: f(s.refract),
            uMag: f(s.mag),
            uDisp: f(s.disp),
            uBlurC: f(s.blur_center),
            uBlurE: f(s.blur_edge),
            // 原项目按一个设计单位 2.27 个物理像素调的糊度。
            uBlurShift: f((to / 2.27).max(1e-3).log2()),
            uLightMix: f(mix),
            uRim: f(s.rim),
            uCaustic: f(s.caustic),
            uLensOn: 1.0,
            uShSoft: f(s.shadow_softness),
            uShOff: f(s.shadow_offset),
            uShOp: f(s.shadow),
            uOver: 0.0,
        }
    }
}

/// 和 knob.wgsl 里的 `struct Lens` 一样的次序。
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
#[allow(non_snake_case)]
pub struct KnobUniforms {
    pub uFrostCenter: [f32; 3],
    pub uFrost: f32,
    pub uFrostEdge: [f32; 3],
    pub uInner: f32,
    pub uSurface: [f32; 3],
    pub uTopRefl: f32,
    pub uLight: [f32; 4],
    pub uPage: [f32; 4],
    pub uGrow: [f32; 4],
    pub uSize: [f32; 2],
    pub uCenter: [f32; 2],
    pub uStretch: [f32; 2],
    pub uHalf: [f32; 2],
    pub uShift: [f32; 2],
    pub uLightDir: [f32; 2],
    pub uAt: [f32; 2],
    pub uUnit: f32,
    pub uDevicePx: f32,
    pub uRadius: f32,
    pub uBevel: f32,
    pub uRefract: f32,
    pub uMag: f32,
    pub uDisp: f32,
    pub uBlurC: f32,
    pub uBlurE: f32,
    pub uBlurShift: f32,
    pub uLightMix: f32,
    pub uRim: f32,
    pub uCaustic: f32,
    pub uLensOn: f32,
    pub uShSoft: f32,
    pub uShOff: f32,
    pub uShOp: f32,
    pub uOver: f32,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 翻转了的和没翻转的，按在对称的地方，每一步都对称。
    #[test]
    fn a_flipped_knob_is_the_mirror_image() {
        for (kind, unit, wide) in [
            (Kind::Slider { length: 300.0 }, 0.25, 300.0),
            (Kind::Switch, 0.4, switch::TRACK[0] * 0.4),
        ] {
            let mut plain = Knob::new(kind, unit, 0.0);
            let mut flipped = Knob::new(kind, unit, 0.0);
            flipped.flip = true;
            let across = plain.margin()[0] * 2.0 + plain.wide();
            let mut pair = |x: f64, step: usize| {
                let ms = step as f64 * 16.0;
                let other = wide - x;
                let said = match step {
                    0 => [plain.down(x, ms), flipped.down(other, ms)],
                    1..40 => [plain.drag_to(x, ms), flipped.drag_to(other, ms)],
                    _ => [plain.up(Some(x), ms), flipped.up(Some(other), ms)],
                };
                match said {
                    [Some(a), Some(b)] => assert!((a - b).abs() < 1e-9, "{kind:?} {step}"),
                    [a, b] => assert_eq!(a, b),
                }
                for (k, to) in [(&mut plain, said[0]), (&mut flipped, said[1])] {
                    // 挪到了哪儿，由界面再告诉它。
                    if let Some(to) = to {
                        k.head_for(to);
                    }
                    k.step(1.0 / 60.0, false, None);
                }
                let [a, b] = [&mut plain, &mut flipped].map(|k| k.uniforms(1.0, [0.0; 2], 0.0));
                assert!((a.uCenter[0] as f64 + b.uCenter[0] as f64 - across).abs() < 1e-3);
                assert!((a.uCenter[1] - b.uCenter[1]).abs() < 1e-4);
                assert!((a.uShift[0] + b.uShift[0]).abs() < 1e-4);
                assert_eq!(a.uHalf, b.uHalf);
                a.uCenter[0]
            };
            let start = pair(10.0, 0);
            let mut last = start;
            for step in 1..=40 {
                last = pair(10.0 + step as f64 * wide / 50.0, step);
            }
            assert!(last > start + 20.0, "{kind:?} {start} {last}");
        }
    }
}
