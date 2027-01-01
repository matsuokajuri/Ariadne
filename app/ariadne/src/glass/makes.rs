//! 卡片、对话框、提示条是什么做的。
//! 逐行照搬 liquid-glass 的 glass-card.tsx、glass-dialog.tsx、glass-toast.tsx 里的参数。

use super::layer::{Bend, Make, Optics};
use super::surface::{PANEL_DARK, Surface};
use super::view::{Rgb, Tuning};

/// 卡片（CARD_OPTICS）：不受光，不投影，影子是下面另外铺的。
fn plain() -> Optics {
    Optics {
        tune: Tuning {
            bend_curve: 12.0,
            saturation: 1.5,
            ..Tuning::default()
        },
        bend: Bend::Radial,
        border_width: 0.95,
        refraction: Some(1.0),
        bend_depth: Some(0.7),
        dispersion: Some(0.0),
        light: 0.0,
        cursor_light: false,
        shadow: 0.0,
        ..Optics::default()
    }
}

/// 毛玻璃卡片。`amount` 是染得多实，0.5 是平常的样子。
pub fn card(amount: f64, dark: bool) -> Make {
    Make {
        surface: Surface::Frosted,
        looked: true,
        amount,
        ..clear_card(dark)
    }
}

/// 透明的那种卡片（`liquid`）。
pub fn clear_card(dark: bool) -> Make {
    let mut optics = plain();
    if dark {
        optics.dark_color = [f64::from(0x28_u8) / 255.0; 3];
        optics.border = Some(([1.0; 3], 0.45));
        optics.outline = Some(([0.0; 3], 0.17, 0.1));
    } else {
        optics.outline = None;
    }
    Make {
        surface: Surface::Liquid,
        tint: if dark { 0.62 } else { 0.85 },
        blur: 3.0,
        swell: false,
        optics,
        ..Make::default()
    }
}

/// 对话框。
pub fn dialog(dark: bool) -> Make {
    let mut m = clear_card(dark);
    m.optics.border = None;
    pane(&mut m, dark);
    m
}

/// 提示条。
pub fn toast(dark: bool) -> Make {
    let mut m = clear_card(dark);
    m.optics.border = None;
    m.optics.border_width = 0.3;
    m.optics.outline = None;
    m.slack = [96.0, 240.0];
    m.fixed_width = true;
    pane(&mut m, dark);
    m
}

/// 浮在页面上的几种共有的。
fn pane(m: &mut Make, dark: bool) {
    let (color, tint): (Rgb, f64) = if dark { PANEL_DARK } else { ([1.0; 3], 0.6) };
    m.tint = tint;
    m.blur = 10.25;
    m.optics.dark_color = color;
    m.optics.frame = true;
    m.optics.frost_mix = 0.89;
    m.optics.tune.frost_edge = 1.15;
}

/// 菜单的下一层、右键菜单（`surfaceCard`）。
pub fn sheet(dark: bool) -> Make {
    let mut m = clear_card(dark);
    m.optics.border = None;
    m.optics.outline = None;
    pane(&mut m, dark);
    m
}

/// 染了颜色的按钮（`tinted`）。
pub fn tinted(paint: Rgb) -> Make {
    Make {
        paint: Some(paint),
        ..Make::default()
    }
}
