//! 玻璃的材质：弯多少、多模糊、怎样调色、边上什么光，和一块玻璃交给着色器的数。
//!
//! 数值和换算照搬 rust-glass 0.5.1 的 `material.rs`、`paint.rs` 和各个控件
//! （<https://github.com/MasterKPG/rust-glass>，MIT，全文见 `licenses/rust-glass.txt`）。它的“通透
//! 程度”这里固定用默认的一档，用不到的几项（中间鼓起、放大、横着弯）没有搬。
//!
//! 除了注明的，长度都是逻辑像素。

/// 一种玻璃。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    /// 边上往里弯多远，弯的一圈多宽。
    pub refraction: f32,
    pub depth: f32,
    /// 最外面一条往外弯多远，多宽。
    pub outer_refraction: f32,
    pub outer_depth: f32,
    /// 颜色分开几分之几。
    pub dispersion: f32,
    pub blur: f32,
    /// 一层很宽的雾：占几分之几，多宽。
    pub haze: f32,
    pub haze_radius: f32,
    /// 黑和白各变成多亮，浅色和深色的玻璃；从黑起亮得多快，0 是一路均匀。
    pub light_range: [f32; 2],
    pub dark_range: [f32; 2],
    pub range_slope: [f32; 2],
    pub saturation: f32,
    /// 边上一条光：多亮、多宽、不管光从哪边来的占几分之几。
    pub rim: f32,
    pub rim_width: f32,
    pub rim_base: f32,
    /// 边上一条暗线；1 是在外面，左右两边最深。
    pub dark_edge: f32,
    pub edge_sides: f32,
    /// 周围的颜色映到边上来多少。
    pub light_spill: f32,
    pub inner_glow: f32,
    pub inner_shadow: f32,
    /// 影子：多浓、多软、往下多远、带多少后面的颜色；1 是只有边投下影子。
    pub shadow: f32,
    pub shadow_radius: f32,
    pub shadow_y: f32,
    pub shadow_tint: f32,
    pub shadow_hollow: f32,
    /// 染的颜色和多浓；跟着后面的明暗变多少。
    pub tint: [f32; 4],
    pub tint_follow: f32,
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

pub fn smoothstep(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// 没有染色。
const CLEAR: [f32; 4] = [1.0, 1.0, 1.0, 0.0];

impl Material {
    /// 按钮和工具。
    pub const REGULAR: Material = Material {
        refraction: 31.0,
        depth: 14.0,
        outer_refraction: 3.0,
        outer_depth: 4.0,
        dispersion: 0.0,
        blur: 0.6,
        haze: 0.7,
        haze_radius: 20.0,
        light_range: [0.49, 0.992],
        dark_range: [0.114, 0.585],
        range_slope: [0.34, 0.92],
        saturation: 1.12,
        rim: 0.42,
        rim_width: 0.8,
        rim_base: 0.34,
        dark_edge: 0.74,
        edge_sides: 1.0,
        light_spill: 0.0,
        inner_glow: 0.4,
        inner_shadow: 0.024,
        shadow: 0.013,
        shadow_radius: 5.8,
        shadow_y: 6.5,
        shadow_tint: 0.0,
        shadow_hollow: 0.0,
        tint: CLEAR,
        tint_follow: 1.0,
    };

    /// 菜单、面板、弹出的窗口：厚一些，弯得和磨得都多。
    pub const THICK: Material = Material {
        refraction: 34.0,
        depth: 26.0,
        outer_refraction: 4.0,
        outer_depth: 5.0,
        dispersion: 0.1,
        blur: 11.0,
        haze: 0.0,
        dark_range: [0.114, 0.44],
        saturation: 1.2,
        shadow: 0.126,
        shadow_radius: 24.0,
        shadow_y: 7.0,
        shadow_tint: 0.35,
        ..Material::REGULAR
    };

    /// 按着的滑块变成的镜片。
    pub const LENS: Material = Material {
        refraction: 17.4,
        depth: 7.4,
        outer_refraction: 6.0,
        outer_depth: 1.6,
        dispersion: 0.0,
        blur: 0.0,
        haze: 0.0,
        light_range: [0.09, 1.0],
        dark_range: [0.083, 1.0],
        range_slope: [0.0, 0.0],
        saturation: 1.0,
        rim: 0.35,
        rim_width: 0.75,
        rim_base: 0.06,
        dark_edge: 0.8,
        light_spill: 0.0,
        inner_glow: 0.14,
        inner_shadow: 0.0,
        shadow: 0.1,
        shadow_radius: 8.3,
        shadow_y: 7.7,
        shadow_tint: 0.0,
        shadow_hollow: 1.0,
        ..Material::REGULAR
    };

    /// 只磨砂，没有边、光和影子。
    pub fn blurred(radius: f32) -> Material {
        Material {
            blur: radius,
            haze: 0.0,
            light_range: [0.0, 1.0],
            dark_range: [0.0, 1.0],
            range_slope: [0.0, 0.0],
            saturation: 1.0,
            rim: 0.0,
            rim_base: 0.0,
            dark_edge: 0.0,
            edge_sides: 0.0,
            inner_glow: 0.0,
            inner_shadow: 0.0,
            shadow: 0.0,
            ..Material::REGULAR
        }
        .flat()
    }

    /// 不弯。
    pub fn flat(self) -> Material {
        Material {
            refraction: 0.0,
            depth: 0.1,
            outer_refraction: 0.0,
            outer_depth: 0.1,
            dispersion: 0.0,
            ..self
        }
    }

    /// 普通的毛玻璃：不弯，雾换成整个模糊，显卡省得多。
    pub fn frosted(self) -> Material {
        Material {
            blur: self.blur.max(12.0),
            haze: 0.0,
            shadow_tint: 0.0,
            ..self.flat()
        }
    }

    /// 不那么透：黑白之间收窄，颜色也淡，`by` 是几分。1 是它“最不透”的一档。
    pub fn muted(self, by: f32) -> Material {
        let range = |a: [f32; 2], b: [f32; 2]| [lerp(a[0], b[0], by), lerp(a[1], b[1], by)];
        Material {
            light_range: range(self.light_range, [0.689, 0.998]),
            dark_range: range(self.dark_range, [0.145, 0.42]),
            range_slope: self.range_slope.map(|s| s * (1.0 - by)),
            saturation: self.saturation * lerp(1.0, 0.49, by),
            ..self
        }
    }

    /// 染了颜色的按钮。
    pub fn tinted(self, [r, g, b]: [f32; 3]) -> Material {
        Material {
            tint: [r, g, b, 0.86],
            inner_glow: 0.15,
            rim: 0.8,
            shadow_tint: 0.7,
            ..self
        }
    }

    /// 放大几倍还是同一个样子。
    pub fn scaled(self, k: f32) -> Material {
        Material {
            refraction: self.refraction * k,
            depth: self.depth * k,
            outer_refraction: self.outer_refraction * k,
            outer_depth: self.outer_depth * k,
            rim_width: self.rim_width * k.max(1.0).sqrt(),
            shadow_radius: self.shadow_radius * k,
            shadow_y: self.shadow_y * k,
            ..self
        }
    }

    /// 滑块提起来 `lift`，从白的一颗变成透明的镜片。`k` 是控件放大几倍。
    pub fn thumb(k: f32, lift: f32) -> Material {
        let lens = Material::LENS.scaled(k);
        let knob = |alpha: f32| [1.0, 1.0, 1.0, alpha];
        let rest = Material {
            refraction: 0.0,
            outer_refraction: 0.0,
            blur: 9.0,
            inner_glow: 0.0,
            dark_edge: 0.0,
            edge_sides: 0.0,
            rim: 1.0,
            rim_base: 0.3,
            rim_width: 0.6 * k.max(1.0).sqrt(),
            shadow: 0.15,
            shadow_radius: 9.0 * k,
            shadow_y: 2.5 * k,
            shadow_hollow: 0.0,
            tint: knob(1.0),
            tint_follow: 0.0,
            ..lens
        };
        let t = lift.clamp(0.0, 1.0);
        Material {
            // 先透明，再接着变大
            tint: knob((1.0 - t * 1.35).max(0.0).powf(1.2)),
            tint_follow: 0.0,
            blur: lerp(9.0, lens.blur, (t * 1.1).min(1.0)),
            ..rest.lerp(lens, t)
        }
    }

    /// 几选一里选中的那一块提起来：字在它底下，从边上看是弯的。
    pub fn segment(k: f32, lift: f32) -> Material {
        let t = lift.clamp(0.0, 1.0);
        let m = Material::thumb(k, lift);
        Material {
            tint: CLEAR,
            blur: 0.0,
            refraction: m.refraction * 0.83,
            depth: m.depth * 0.7,
            dispersion: 0.01 * t,
            rim: 1.0,
            edge_sides: 0.0,
            dark_edge: m.dark_edge * 0.115,
            inner_glow: m.inner_glow * 2.7,
            inner_shadow: 0.09 * t,
            shadow: m.shadow * lerp(0.17, 0.54, t),
            shadow_radius: m.shadow_radius * (1.0 + 0.84 * t),
            shadow_y: m.shadow_y * (1.0 + 0.23 * t),
            shadow_tint: 0.285 * t,
            shadow_hollow: 0.0,
            saturation: 1.0,
            light_range: [0.0, m.light_range[1]],
            dark_range: [0.0, m.dark_range[1]],
            ..m
        }
    }

    /// 从一种变成另一种，走了 `t`。
    pub fn lerp(self, to: Material, t: f32) -> Material {
        let l = |a: f32, b: f32| lerp(a, b, t);
        let pair = |a: [f32; 2], b: [f32; 2]| [l(a[0], b[0]), l(a[1], b[1])];
        // 0 说的是一路均匀，混的时候就按均匀的快慢算
        let slope = |i: usize, a_range: [f32; 2], b_range: [f32; 2]| {
            let (a, b) = (self.range_slope[i], to.range_slope[i]);
            match (a == 0.0, b == 0.0) {
                (true, false) if t > 0.0 => l(a_range[1] - a_range[0], b),
                (false, true) if t < 1.0 => l(a, b_range[1] - b_range[0]),
                _ => l(a, b),
            }
        };
        let (a, b) = (self.tint, to.tint);
        // 没染色的那一边不带颜色过来
        let hue = |i: usize| match (a[3] > 0.0, b[3] > 0.0) {
            (true, false) => a[i],
            (false, true) => b[i],
            _ => l(a[i], b[i]),
        };
        Material {
            refraction: l(self.refraction, to.refraction),
            depth: l(self.depth, to.depth),
            outer_refraction: l(self.outer_refraction, to.outer_refraction),
            outer_depth: l(self.outer_depth, to.outer_depth),
            dispersion: l(self.dispersion, to.dispersion),
            blur: l(self.blur, to.blur),
            haze: l(self.haze, to.haze),
            haze_radius: l(self.haze_radius, to.haze_radius),
            light_range: pair(self.light_range, to.light_range),
            dark_range: pair(self.dark_range, to.dark_range),
            range_slope: [
                slope(0, self.light_range, to.light_range),
                slope(1, self.dark_range, to.dark_range),
            ],
            saturation: l(self.saturation, to.saturation),
            rim: l(self.rim, to.rim),
            rim_width: l(self.rim_width, to.rim_width),
            rim_base: l(self.rim_base, to.rim_base),
            dark_edge: l(self.dark_edge, to.dark_edge),
            edge_sides: l(self.edge_sides, to.edge_sides),
            light_spill: l(self.light_spill, to.light_spill),
            inner_glow: l(self.inner_glow, to.inner_glow),
            inner_shadow: l(self.inner_shadow, to.inner_shadow),
            shadow: l(self.shadow, to.shadow),
            shadow_radius: l(self.shadow_radius, to.shadow_radius),
            shadow_y: l(self.shadow_y, to.shadow_y),
            shadow_tint: l(self.shadow_tint, to.shadow_tint),
            shadow_hollow: l(self.shadow_hollow, to.shadow_hollow),
            tint: [hue(0), hue(1), hue(2), l(a[3], b[3])],
            tint_follow: l(self.tint_follow, to.tint_follow),
        }
    }
}

/// 和 `rust-glass.wgsl` 里的 `Glass` 一样，长度是像素。
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Glass {
    bounds: [f32; 4],
    clip: [f32; 4],
    pub tint: [f32; 4],
    shape_start: u32,
    pub shape_count: u32,
    mask: u32,
    pub fuse: f32,
    pub inner_amount: f32,
    pub inner_height: f32,
    pub outer_amount: f32,
    pub outer_height: f32,
    pub dispersion: f32,
    pub blur: f32,
    magnify: f32,
    pub opacity: f32,
    face_lo: f32,
    face_hi: f32,
    saturation: f32,
    light_bend: f32,
    rim: f32,
    rim_width: f32,
    dark_edge: f32,
    light_spill: f32,
    inner_glow: f32,
    inner_shadow: f32,
    brightness: f32,
    rim_base: f32,
    pinch: f32,
    pinch_width: f32,
    origin: [f32; 2],
    pub shadow: f32,
    shadow_radius: f32,
    shadow_y: f32,
    shadow_tint: f32,
    glow_pos: [f32; 2],
    pub glow: f32,
    glow_radius: f32,
    edge_sides: f32,
    face_slope: f32,
    across: f32,
    shadow_hollow: f32,
    interior: [f32; 4],
    haze: f32,
    haze_radius: f32,
    pad: [f32; 2],
}

/// 和 `rust-glass.wgsl` 里的 `GShape` 一样：一块玻璃可以由挨着的几块并成。
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Shape {
    pub center: [f32; 2],
    pub half: [f32; 2],
    radius: [f32; 2],
    power: f32,
    corners: u32,
    tint: [f32; 4],
    fuse: f32,
    pub refraction: f32,
    pub shadow: f32,
    pub brightness: f32,
    pub glow_pos: [f32; 2],
    pub glow: f32,
    pad: f32,
}

/// 这一块玻璃此刻的样子，位置和大小是像素。
#[derive(Clone, Copy, Debug)]
pub struct Now {
    /// 左、上、宽、高
    pub place: [f32; 4],
    pub radius: f32,
    /// 一个逻辑像素有几个像素
    pub ppp: f32,
    /// 0 是浅色的玻璃，1 是深色的
    pub dark: f32,
    pub opacity: f32,
    /// 按着多少
    pub press: f32,
    /// 按下的光：在哪儿、多亮
    pub glow: ([f32; 2], f32),
    /// 光转过去多少，弧度
    pub bend: f32,
}

/// 圆角在两个方向上各伸多远，弯得多方。`radius` 是对角线上碰到的那个圆；两头是半圆的，稍微
/// 往长的一边伸。
fn corner(radius: f32, [w, h]: [f32; 2]) -> ([f32; 2], f32) {
    let half = w.min(h) * 0.5;
    let r = radius.clamp(0.0, half);
    let want = r * 1.35;
    let k = ((half - r) / (want - r).max(0.01)).clamp(0.0, 1.0);
    let (round, power) = (lerp(r, want, k).max(0.01), lerp(2.0, 2.83, k));
    // 两头是半圆的
    let long = ((w.max(h) / w.min(h).max(0.1) - 1.0) / 0.3).clamp(0.0, 1.0);
    let end = [w, h].map(|side| lerp(half, (half * 1.16).min(side * 0.5), long));
    let cap = ((r / half.max(0.01) - 0.9) / 0.1).clamp(0.0, 1.0);
    (
        end.map(|e| lerp(round, e, cap)),
        lerp(power, lerp(2.0, 2.18, long), cap),
    )
}

/// 一块玻璃，和它的一块形状。
pub fn made(m: &Material, now: &Now) -> (Glass, Shape) {
    let s = now.ppp;
    let d = now.dark;
    let presence = now.opacity.clamp(0.0, 1.0);
    let press = now.press.max(0.0);
    let [x, y, w, h] = now.place;
    let size = [w.max(0.5), h.max(0.5)];
    let center = [x + w * 0.5, y + h * 0.5];
    let (radius, power) = corner(now.radius, size);
    // 按下的光盖住小的，在长条上只是淡淡的一处
    let (at, glow) = now.glow;
    let glow = glow * 1.7 * (115.0 * s / w.max(h).max(1.0)).min(1.0) * presence;
    let brightness = 0.02 * press;
    let shape = Shape {
        center,
        half: size.map(|v| v * 0.5),
        radius,
        power,
        tint: m.tint,
        fuse: 1.0,
        refraction: 1.0,
        shadow: 1.0,
        brightness,
        glow_pos: at,
        glow,
        ..Default::default()
    };
    // 弯的一圈宽不过它自己的一半，弯多远也跟着小
    let most = w.min(h) / s * 0.5 * 0.98;
    let k = (most / m.depth.max(0.1)).min(1.0);
    let refraction = m.refraction * (1.0 + 0.25 * press) * k.max(0.35) * presence;

    let lo = lerp(m.light_range[0], m.dark_range[0], d);
    let hi = lerp(m.light_range[1], m.dark_range[1], d);
    let slope = lerp(m.range_slope[0], m.range_slope[1], d);
    let range = hi - lo;
    let slope = if slope > 0.0 && slope < range {
        lerp(slope, range, smoothstep(0.7, 1.0, slope / range.max(0.001)))
    } else {
        slope.max(range)
    };
    let glass = Glass {
        tint: [0.0, 0.0, d, m.tint_follow],
        shape_count: 1,
        inner_amount: refraction * s,
        inner_height: m.depth * k * s,
        outer_amount: m.outer_refraction * k * presence * s,
        outer_height: m.outer_depth * k * s,
        dispersion: m.dispersion,
        blur: m.blur * s * presence.sqrt(),
        magnify: 1.0,
        opacity: presence,
        face_lo: lo,
        face_hi: hi,
        saturation: m.saturation,
        light_bend: now.bend,
        rim: (m.rim * lerp(1.0, 0.72, d)).min(1.0),
        rim_width: m.rim_width * s.max(1.0),
        dark_edge: m.dark_edge.min(0.9),
        light_spill: m.light_spill * presence,
        inner_glow: m.inner_glow * lerp(1.0, 0.6, d),
        inner_shadow: m.inner_shadow,
        brightness,
        rim_base: m.rim_base,
        origin: center,
        shadow: (m.shadow * (1.0 + 0.35 * press)).min(0.6) * presence,
        shadow_radius: m.shadow_radius * s,
        shadow_y: m.shadow_y * s,
        shadow_tint: m.shadow_tint,
        glow_pos: at,
        glow,
        glow_radius: 73.0 * s,
        edge_sides: m.edge_sides,
        face_slope: slope,
        shadow_hollow: m.shadow_hollow,
        haze: m.haze * presence,
        haze_radius: m.haze_radius * s,
        ..Default::default()
    };
    (glass, shape)
}

/// 模糊有几层：0 是原来的画面。
pub const LEVELS: u32 = 6;
/// 雾的四处各离中间多远、各多宽，和 `rust-glass.wgsl` 里的一样。
const HAZE_STEP: f32 = 0.6;
const HAZE_BLUR: f32 = 0.8;

impl Glass {
    /// 要用到第几层模糊，和周围要取多远的画面，像素。`short` 是最窄的一边。
    pub fn reads(&self, short: f32, ppp: f32) -> (u32, f32) {
        let half = short * 0.5;
        let bend = (self.outer_amount + self.inner_amount) * (1.0 + self.dispersion);
        let mut r = self.blur;
        if self.haze > 0.0 {
            r = r.max(HAZE_BLUR * self.haze_radius);
        }
        if bend > 0.0 {
            r = r.max(6.0);
        }
        if self.light_spill > 0.0 {
            r = r.max(14.0 * ppp);
        }
        if self.shadow > 0.0 && self.shadow_tint > 0.0 {
            r = r.max((half * 1.6).max(10.0 * ppp));
        }
        if self.dark_edge > 0.0 && self.edge_sides < 1.0 {
            r = r.max((half * 0.85).max(6.0 * ppp));
        }
        let lod = (1.0 + r * 0.75)
            .log2()
            .ceil()
            .clamp(0.0, (LEVELS - 1) as f32) as u32;
        let haze = if self.haze > 0.0 {
            HAZE_STEP * self.haze_radius
        } else {
            0.0
        };
        let sharp = 4.0 + self.inner_height * 0.8 + bend + 6.0 * ppp;
        (lod, sharp + 4.0 * (1 << lod) as f32 + haze)
    }

    /// 影子和暗线伸到外面多远，像素；影子还要往下 `shadow_y`。
    pub fn spreads(&self, ppp: f32) -> f32 {
        // 再淡就看不出了
        const UNSEEN: f32 = 0.5 / 1023.0;
        let r = self.shadow_radius;
        let soft = 0.38
            * r
            * (self.shadow * (1.0 - self.shadow_hollow) / UNSEEN)
                .max(1.0)
                .ln();
        let ring = (self.shadow * self.shadow_hollow * 1.6 / UNSEEN)
            .max(1.0)
            .ln();
        let ring = if ring > 0.0 {
            r * (0.44 * (2.0 * ring).sqrt() - 0.2)
        } else {
            0.0
        };
        let line = if self.edge_sides < 1.0 { 6.5 } else { 3.0 };
        soft.max(ring).max(line * ppp)
    }

    pub fn falls(&self) -> f32 {
        self.shadow_y
    }

    /// 离边多远就只剩磨砂、调色和按下的光；没有这样一块的是 `None`。
    pub fn calm(&self, shape: &Shape, radius: f32, ppp: f32) -> Option<f32> {
        let curve = self.inner_height.max(self.outer_height).max(2.0 * ppp);
        let plain = self.shape_count == 1 && self.shadow_hollow <= 0.0 && self.light_spill <= 0.0;
        // 暗线在里面的，明暗一直铺到中间
        let edged = self.edge_sides >= 1.0 || self.rim <= 0.0;
        (plain && edged && shape.tint[3] <= 0.0)
            .then(|| curve + 8.0 * self.rim_width.max(0.9) + 4.0 * ppp + 0.41 * radius)
    }
}
