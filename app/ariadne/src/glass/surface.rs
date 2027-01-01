//! 玻璃用的是哪种料：数值照搬 liquid-glass 的 glass-surface.tsx（其中 `FROSTED` 来自 unzoid 的 Liquid Glass，
//! 又以 ktiays 的 UiUi 和 IPR 为底，见 licenses/liquid-glass.txt）。

use super::spring::{lerp, unit};
use super::view::{Cast, Face, Frame, Rgb};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Surface {
    /// 透亮，边上弯得深。
    Liquid,
    /// 奶白的磨砂。
    Frosted,
    /// 磨砂，边上的光更亮，跟着鼠标走。
    #[default]
    Hybrid,
    /// 不糊、不染，只弯。
    Clear,
}

/// 磨砂的糊度。
pub const FROST: f64 = 10.0;

struct Tone {
    gamma: f64,
    lift: f64,
    gain: f64,
    curve: f64,
    saturation: f64,
    line: [f64; 4],
}

const LIGHT: Tone = Tone {
    gamma: 1.4,
    lift: 128.0 / 255.0,
    gain: 0.55,
    curve: 0.06,
    saturation: 1.2,
    line: [0.198, 0.099, 0.38, 0.3],
};
const DARK: Tone = Tone {
    gamma: 0.8,
    lift: 30.0 / 255.0,
    gain: 0.83,
    curve: 0.405,
    saturation: 1.3,
    line: [0.275, 0.0825, 0.46, 0.0],
};

const fn cast(y: f64, sigma: f64, alpha: f64) -> Cast {
    Cast { y, sigma, alpha }
}
const CONTROL: Cast = cast(7.0, 2.2, 0.012);
const PANEL: Cast = cast(8.0, 12.0, 0.06);
const FLOATING: Cast = cast(8.0, 24.0, 0.12);
const FLOATING_DARK: Cast = cast(8.0, 24.0, 0.18);

/// `Clear`：弯多宽、拉多远、颜色分多开，边上的光。
const BARE: [f64; 3] = [0.36, 1.3, 0.22];
const BARE_LIGHT: [f64; 4] = [0.165, 0.099, 0.34, 0.3];
const BARE_DARK: [f64; 4] = [0.22, 0.0825, 0.34, 0.0];

/// 暗色页面上打开的面板（菜单、对话框）铺的底色和浓度。
pub const PANEL_DARK: (Rgb, f64) = ([0.2, 0.2, 0.2], 0.7);

pub fn luminance([r, g, b]: Rgb) -> f64 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// 磨砂卡片的边线，给自己另有样子的玻璃用（对话框、下拉列表）。
pub fn frame(dark: bool, body: f64) -> Frame {
    let [shine, sheen, hairline, hairline_cap] = if dark { DARK.line } else { LIGHT.line };
    Frame {
        shine,
        sheen,
        hairline,
        hairline_cap,
        body,
    }
}

/// 这么大的一块玻璃的面。
pub fn face(kind: Surface, size: [f64; 2], dark: bool, floating: bool, amount: f64) -> Face {
    let tone = if dark { DARK } else { LIGHT };
    let shorter = size[0].min(size[1]).max(1.0);
    let panel = unit((shorter - 64.0) / 96.0);
    let hybrid = kind == Surface::Hybrid;
    let bare = kind == Surface::Clear;
    let more = if kind == Surface::Frosted {
        unit(amount) - 0.5
    } else {
        0.0
    };
    let range = 1.0 - (if dark { 0.3 } else { 0.5 }) * more;
    let [shine, sheen, hairline, hairline_cap] = match (bare, dark) {
        (true, true) => BARE_DARK,
        (true, false) => BARE_LIGHT,
        _ => tone.line,
    };
    let between = |a: f64, b: f64| lerp(a, b, panel);
    let mut made = Face {
        dark,
        gamma: tone.gamma,
        lift: if dark {
            tone.lift
        } else {
            unit(tone.lift * (1.0 + 0.5 * more))
        },
        gain: tone.gain * range,
        curve: tone.curve * range,
        saturation: tone.saturation * (1.0 - 0.4 * more),
        bezel: (shorter * if bare { BARE[0] } else { 0.25 }).min(20.0),
        pull: (120.0 / shorter).min(if bare { BARE[1] } else { 1.0 }),
        shine: if hybrid { shine * 1.5 } else { shine },
        sheen,
        hairline,
        hairline_cap,
        follow: f64::from(u8::from(hybrid && !dark)),
        kit_light: None,
        share: 1.0,
        spread: 3.0,
        frost: (more != 0.0).then_some(FROST * (1.0 + 0.8 * more)),
        split: 0.0,
        dim: 0.0,
        tint: None,
        squircle: false,
        shadow: match (floating, dark) {
            (true, true) => FLOATING_DARK,
            (true, false) => FLOATING,
            _ => cast(
                between(CONTROL.y, PANEL.y),
                between(CONTROL.sigma, PANEL.sigma),
                between(CONTROL.alpha, PANEL.alpha),
            ),
        },
    };
    if bare {
        made.frost = Some(0.0);
        (made.lift, made.gain, made.curve, made.saturation) = (0.0, 1.0, 0.0, 1.0);
        made.split = BARE[2];
    }
    if hybrid && dark {
        (made.gain, made.curve) = (0.62, 0.34);
        made.kit_light = Some(0.6);
        made.hairline = 0.0;
    }
    made
}
