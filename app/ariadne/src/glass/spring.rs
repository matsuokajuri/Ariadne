//! 弹簧、光、拉扯、相融这些动作的数值，照搬 liquid-glass 的 engine.ts（MIT，见 licenses/liquid-glass.txt）。
//! 数值一个不改：原版写明，好不好看就在这些数里。

/// 一个有阻尼的弹簧：位置和速度。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spring {
    pub x: f64,
    pub v: f64,
}

/// 弹簧的快慢（弧度每秒）和阻尼（小于 1 会弹过头再回来）。
#[derive(Clone, Copy, Debug)]
pub struct Tune {
    pub omega: f64,
    pub zeta: f64,
}

pub const fn tune(omega: f64, zeta: f64) -> Tune {
    Tune { omega, zeta }
}

impl Spring {
    pub const fn at(x: f64) -> Self {
        Self { x, v: 0.0 }
    }

    /// 走 `dt` 秒；还在动就是 `true`。
    pub fn step(&mut self, target: f64, Tune { omega, zeta }: Tune, dt: f64) -> bool {
        let d = self.x - target;
        if zeta > 0.9995 {
            let b = self.v + omega * d;
            let e = (-omega * dt).exp();
            self.x = target + (d + b * dt) * e;
            self.v = (self.v - omega * b * dt) * e;
        } else {
            let wd = omega * (1.0 - zeta * zeta).sqrt();
            let b = (self.v + zeta * omega * d) / wd;
            let e = (-zeta * omega * dt).exp();
            let (sin, cos) = (wd * dt).sin_cos();
            let x = (d * cos + b * sin) * e;
            self.x = target + x;
            self.v = e * wd * (b * cos - d * sin) - zeta * omega * x;
        }
        let scale = target.abs().max(1.0);
        let settled = (self.x - target).abs() < 5e-4 * scale && self.v.abs() < 0.005 * scale;
        if settled {
            *self = Self::at(target);
        }
        !settled
    }
}

pub fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// 0 到 1 之间。
pub fn unit(v: f64) -> f64 {
    v.clamp(0.0, 1.0)
}

/// GLSL 的 smoothstep。
pub fn smooth(a: f64, b: f64, v: f64) -> f64 {
    let t = unit((v - a) / (b - a));
    t * t * (3.0 - 2.0 * t)
}

/// 橡皮筋：拉一点几乎一比一，拉多了越来越接近 `limit`，到不了。
pub fn rubber_band(offset: f64, limit: f64, resistance: f64) -> f64 {
    if limit <= 0.0 || offset == 0.0 {
        return 0.0;
    }
    offset.signum() * limit * (1.0 - 1.0 / ((offset.abs() * resistance) / limit + 1.0))
}

/// 按钮被按的光（GLOW）。
#[derive(Clone, Copy, Debug)]
pub struct Glow {
    pub amount: f64,
    pub stack: f64,
    pub select: f64,
    pub select_reach: f64,
    pub select_spread: f64,
    pub select_leave: f64,
    pub reach: f64,
    pub spread: f64,
    pub hold: f64,
    pub rise_speed: f64,
    pub fade_speed: f64,
    pub spread_speed: f64,
    pub cover: f64,
    pub cover_until: f64,
    pub cover_fade_speed: f64,
    pub halo: f64,
}

pub const GLOW: Glow = Glow {
    amount: 3.55,
    stack: 3.0,
    select: 0.45,
    select_reach: 1.6,
    select_spread: 1.2,
    select_leave: 0.5,
    reach: 1.65,
    spread: 3.0,
    hold: 0.2,
    rise_speed: 60.0,
    fade_speed: 5.5,
    spread_speed: 5.0,
    cover: 0.9,
    cover_until: 0.1,
    cover_fade_speed: 10.0,
    halo: 0.35,
};
/// 小控件（一个图标、五个字母上下）的光：贴着按下的地方，亮得慢一点。
pub const GLOW_SMALL: Glow = Glow {
    reach: 0.7,
    spread: 0.7,
    rise_speed: 24.0,
    cover_until: 0.5,
    ..GLOW
};
/// 自己到位的玻璃闪一下（标签的镜片落下）。
pub const GLOW_BRIEF: [f64; 4] = [0.05, 90.0, 11.0, 10.0];
pub const MORPH_GLOW: Glow = Glow {
    stack: 3.5,
    hold: 0.5,
    ..GLOW
};
pub const MORPH_GLOW_SMALL: Glow = Glow {
    stack: 3.5,
    hold: 0.5,
    ..GLOW_SMALL
};

impl Glow {
    /// 两套之间按大小混着用。
    pub fn between(wide: Self, small: Self, t: f64) -> Self {
        if t <= 0.0 {
            return wide;
        }
        if t >= 1.0 {
            return small;
        }
        let m = |a: f64, b: f64| lerp(a, b, t);
        Self {
            amount: m(wide.amount, small.amount),
            stack: m(wide.stack, small.stack),
            select: m(wide.select, small.select),
            select_reach: m(wide.select_reach, small.select_reach),
            select_spread: m(wide.select_spread, small.select_spread),
            select_leave: m(wide.select_leave, small.select_leave),
            reach: m(wide.reach, small.reach),
            spread: m(wide.spread, small.spread),
            hold: m(wide.hold, small.hold),
            rise_speed: m(wide.rise_speed, small.rise_speed),
            fade_speed: m(wide.fade_speed, small.fade_speed),
            spread_speed: m(wide.spread_speed, small.spread_speed),
            cover: m(wide.cover, small.cover),
            cover_until: m(wide.cover_until, small.cover_until),
            cover_fade_speed: m(wide.cover_fade_speed, small.cover_fade_speed),
            halo: m(wide.halo, small.halo),
        }
    }

    pub fn brief(self) -> Self {
        let [hold, rise_speed, fade_speed, spread_speed] = GLOW_BRIEF;
        Self {
            hold,
            rise_speed,
            fade_speed,
            spread_speed,
            ..self
        }
    }
}

/// 边缘映出四周的颜色（MIRROR）。
pub mod mirror {
    pub const LINE: f64 = 1.0;
    pub const BAND: f64 = 0.7;
    pub const DEPTH: f64 = 0.58;
    pub const FALL: f64 = 1.0;
    pub const SOFT: f64 = 1.0;
    pub const GAIN: f64 = 1.8;
    pub const DIM: f64 = 0.65;
    pub const UNDER: f64 = 0.08;
    pub const UNDER_FULL: f64 = 0.24;
    pub const REACH: f64 = 0.55;
    pub const REACH_MIN: f64 = 24.0;
    pub const REACH_MAX: f64 = 96.0;
    pub const NEAR: f64 = 0.25;
    pub const MID: f64 = 0.35;
    pub const FAR: f64 = 0.4;
    pub const BOUNCE: f64 = 0.6;
    pub const TINT: f64 = 1.0;
}

/// 按住时玻璃里透出的光（LIGHT）。
pub mod light {
    pub const STRENGTH: f64 = 0.3;
    pub const STRENGTH_DARK: f64 = 0.16;
    pub const PRESS: f64 = 1.0;
    pub const SIZE: f64 = 0.9;
    pub const SIZE_MIN: f64 = 36.0;
    pub const SIZE_MAX: f64 = 180.0;
    pub const RISE: f64 = 0.24;
    pub const RISE_BOUNCE: f64 = 0.2;
    pub const FADE: f64 = 0.42;
}

/// 按钮悬停、按下，水滴分出去、收回来，镜片滑动（SPRINGS）。
pub mod springs {
    use super::{Tune, tune};
    pub const PRESS: Tune = tune(16.0, 0.6);
    pub const HOVER_X: Tune = tune(17.0, 0.42);
    pub const HOVER_Y: Tune = tune(12.0, 0.34);
    pub const DROPLET_OUT: Tune = tune(5.0, 0.72);
    pub const DROPLET_IN: Tune = tune(13.0, 0.7);
    pub const BUD_BODY: Tune = tune(9.0, 0.6);
    pub const BUD_OUT: Tune = tune(10.8, 0.75);
    pub const BUD_IN: Tune = tune(31.46, 1.0);
    pub const SLIDE: Tune = tune(14.0, 0.75);
    pub const DRAG: Tune = tune(40.0, 0.999);
}

/// 按住往外拖，玻璃跟着走一点、拉长，松手像果冻一样弹回（PULL）。
pub mod pull {
    pub const SMALL_UNTIL: f64 = 72.0;
    pub const SMALL_REACH: f64 = 4.0;
    pub const SMALL_REACH_PER_PX: f64 = 0.15;
    pub const REACH: f64 = 3.0;
    pub const REACH_PER_PX: f64 = 0.04;
    pub const REACH_MAX: f64 = 10.0;
    pub const RESISTANCE: f64 = 0.55;
    pub const FOLLOW: f64 = 0.18;
    pub const FOLLOW_PER_PX: f64 = 5e-4;
    pub const RELEASE: f64 = 0.5;
    pub const RELEASE_BOUNCE: f64 = 0.42;
    pub const STRETCH: f64 = 0.5;
    pub const STRETCH_PER_SPEED: f64 = 7e-5;
    pub const STRETCH_PER_DRIFT: f64 = 5e-5;
    pub const SMALL_STRETCH_MAX: f64 = 0.2;
    pub const STRETCH_MAX: f64 = 0.12;
    pub const DRIFT_IN: f64 = 12.0;
    pub const DRIFT_OUT: f64 = 10.0;
}

/// 挨近的按钮像两滴水一样融到一起（COHESION）。
pub mod cohesion {
    pub const REACH: f64 = 1.2;
    pub const REACH_MIN: f64 = 2.0;
    pub const REACH_MAX: f64 = 6.0;
    pub const LIGHT: f64 = 0.07;
    pub const LIGHT_FADE: f64 = 1.0;

    /// 高 `height` 的玻璃和不比它矮的玻璃之间，桥有多软。
    pub fn softness(height: f64) -> f64 {
        (REACH * height).clamp(REACH_MIN, REACH_MAX)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spring_lands_on_its_target_and_rests() {
        for t in [springs::PRESS, springs::HOVER_Y, tune(9.0, 1.0)] {
            let mut s = Spring::at(0.0);
            let steps = (0..2000).take_while(|_| s.step(1.0, t, 1.0 / 60.0)).count();
            assert!(steps < 200, "{t:?} 走了 {steps} 步");
            assert_eq!(s, Spring::at(1.0));
        }
    }

    /// 一步走完和分几步走，到的是同一个地方。
    #[test]
    fn a_spring_does_not_care_how_time_is_cut() {
        for t in [springs::HOVER_X, tune(11.0, 1.0)] {
            let (mut a, mut b) = (Spring { x: 0.2, v: 3.0 }, Spring { x: 0.2, v: 3.0 });
            a.step(1.0, t, 0.09);
            (0..9).for_each(|_| {
                b.step(1.0, t, 0.01);
            });
            assert!((a.x - b.x).abs() < 1e-9 && (a.v - b.v).abs() < 1e-7);
        }
    }

    #[test]
    fn a_rubber_band_never_reaches_its_limit() {
        assert_eq!(rubber_band(0.0, 10.0, 0.55), 0.0);
        assert!(rubber_band(1e6, 10.0, 0.55) < 10.0);
        assert!(rubber_band(-5.0, 10.0, 0.55) < 0.0);
    }
}
