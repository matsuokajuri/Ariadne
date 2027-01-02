//! 窗口本身：圆角、背景和拖动都和 Ariadne 的一样，只是大小不变，也不能最大化。

#[path = "../../ariadne/src/frame/corner.rs"]
mod corner;
#[path = "../../ariadne/src/frame/snap.rs"]
mod snap;

/// `snap` 要用，这里没有全屏。
mod place {
    pub fn cover(_: windows::Win32::Foundation::HWND) {}
}

fn is_full() -> bool {
    false
}

use slint::winit_030::WinitWindowAccessor;
use slint::winit_030::winit::dpi::PhysicalPosition;
use slint::winit_030::winit::platform::windows::{
    BackdropType, Color, CornerPreference, IconExtWindows, WindowAttributesExtWindows,
    WindowExtWindows,
};
use slint::winit_030::winit::window::{Icon, Theme, Window, WindowAttributes, WindowButtons};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SM_CXICON, SM_CXSMICON, SYSTEM_METRICS_INDEX,
};

pub use snap::{ask_menu, install as listen};

/// 窗口能不能铺云母背景（Windows 11 22H2 起）。
pub fn mica() -> bool {
    sysinfo::System::kernel_version()
        .and_then(|v| v.parse::<u32>().ok())
        .is_some_and(|build| build >= 22_621)
}

/// `own` 是圆角和背景自己来，`mica` 是背景用云母。
pub fn attributes(a: WindowAttributes, own: bool, mica: bool) -> WindowAttributes {
    let light = crate::settings::now().light();
    let a = a
        .with_class_name(if cfg!(feature = "script") {
            "AriadneScript"
        } else {
            "AriadneSetup"
        })
        .with_theme(light.map(|on| if on { Theme::Light } else { Theme::Dark }))
        .with_enabled_buttons(WindowButtons::CLOSE | WindowButtons::MINIMIZE)
        .with_corner_preference(CornerPreference::Round)
        .with_window_icon(icon(SM_CXSMICON))
        .with_taskbar_icon(icon(SM_CXICON));
    // 自动检查不打扰正在用电脑的人。
    #[cfg(feature = "script")]
    let a = a
        .with_active(false)
        .with_skip_taskbar(true)
        .with_position(PhysicalPosition::new(-20_000, -20_000));
    if own {
        a.with_transparent(mica)
            .with_no_redirection_bitmap(true)
            .with_border_color(None)
    } else {
        a
    }
}

/// 窗口刚建好，还没有露面：放到屏幕正中，接上自己的圆角和背景。做不到就用系统的。
pub fn outfit(w: &Window, own: bool, mica: bool) {
    if cfg!(not(feature = "script"))
        && let Some(m) = w.current_monitor()
    {
        let (at, all, size) = (m.position(), m.size(), w.outer_size());
        let middle = |at: i32, all: u32, size: u32| at + (all as i32 - size as i32) / 2;
        w.set_outer_position(PhysicalPosition::new(
            middle(at.x, all.width, size.width),
            middle(at.y, all.height, size.height),
        ));
    }
    let Some(h) = snap::handle(w).filter(|_| own) else {
        return;
    };
    if !corner::install(h, mica, w.theme() != Some(Theme::Light)) {
        w.set_border_color(Some(Color::SYSTEM_DEFAULT));
        if mica {
            w.set_system_backdrop(BackdropType::MainWindow);
        }
    }
}

/// 系统换了深浅。
pub fn dark(on: bool) {
    corner::dark(on);
}

fn handle(w: &slint::Window) -> Option<isize> {
    w.with_winit_window(snap::handle).flatten()
}

/// 窗口现在的轮廓：四周要不要画细线，圆角多大。
pub fn outline(w: &slint::Window) -> (bool, f32) {
    handle(w).map_or((false, 0.0), |h| {
        corner::follow(windows::Win32::Foundation::HWND(h as *mut _))
    })
}

/// 程序文件里的图标（见 `build.rs`），取系统在这个用途上要的尺寸。
#[allow(unsafe_code)]
fn icon(metric: SYSTEM_METRICS_INDEX) -> Option<Icon> {
    // SAFETY: 只读系统的一个数字，没有别的要求。
    let side = unsafe { GetSystemMetrics(metric) };
    let side = u32::try_from(side).ok().filter(|s| *s > 0)?;
    Icon::from_resource(1, Some((side, side).into())).ok()
}
