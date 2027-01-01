//! 窗口本身：云母背景（会透出桌面的颜色）和圆角、最大化按钮上弹出的分屏布局、放着的时候不熄屏。

#[cfg(windows)]
mod corner;
#[cfg(windows)]
mod drag;
#[cfg(windows)]
mod place;

use slint::winit_030::WinitWindowAccessor;
use slint::winit_030::winit::window::{Theme, Window, WindowAttributes};

/// 窗口能不能铺云母背景（Windows 11 22H2 起）。
pub fn mica() -> bool {
    cfg!(windows)
        && std::env::var_os("ARIADNE_SOLID").is_none()
        && sysinfo::System::kernel_version()
            .and_then(|v| v.parse::<u32>().ok())
            .is_some_and(|build| build >= 22_621)
}

/// 拖着文件到了窗口上、离开、松手，都告诉界面。
#[cfg(windows)]
pub fn watch_drags(w: &Window, tell: impl Fn(Drag) + 'static) {
    if let Some(h) = snap::handle(w) {
        drag::listen(h, tell);
    }
}

#[cfg(windows)]
pub use drag::Drag;

/// 窗口平时在屏幕上的哪里：左、上、宽、高，像素。
pub fn spot(w: &slint::Window) -> Option<[i32; 4]> {
    #[cfg(windows)]
    return place::usual(handle(w)?);
    #[cfg(not(windows))]
    {
        let _ = w;
        None
    }
}

/// 标题栏自己画，但阴影仍由系统给。`own` 是圆角和背景自己来，`mica` 是背景用云母，`at` 是上次的位置。
///
/// 不要用 winit 的 `with_undecorated_shadow`：它把内容往下挪 1 像素，系统就以为有一条 1 像素高的
/// 标题栏，外壳发现鼠标不在那条线上的“最大化按钮”里，便不弹分屏布局。
#[cfg(windows)]
pub fn attributes(
    a: WindowAttributes,
    own: bool,
    mica: bool,
    big: bool,
    at: Option<[i32; 4]>,
) -> WindowAttributes {
    use slint::winit_030::winit::dpi::PhysicalPosition;
    use slint::winit_030::winit::platform::windows::{
        CornerPreference, WindowAttributesExtWindows,
    };
    use windows::Win32::UI::WindowsAndMessaging::{SM_CXICON, SM_CXSMICON};
    let a = a
        .with_class_name(CLASS)
        .with_theme(theme(crate::settings::now().light()))
        .with_corner_preference(CornerPreference::Round)
        .with_window_icon(icon(SM_CXSMICON))
        .with_taskbar_icon(icon(SM_CXICON));
    let a = match at.and_then(place::back) {
        Some((x, y)) => a.with_position(PhysicalPosition::new(x, y)),
        None => a,
    };
    // 自动检查不打扰正在用电脑的人：不抢焦点，不进任务栏，放在屏幕外面（或者指定的地方）。
    #[cfg(feature = "script")]
    let a = match (quiet(), shown_at()) {
        (false, None) => a.with_maximized(big),
        (_, at) => {
            let (x, y) = at.unwrap_or((-20_000, -20_000));
            a.with_active(false)
                .with_skip_taskbar(true)
                .with_position(PhysicalPosition::new(x, y))
        }
    };
    #[cfg(not(feature = "script"))]
    let a = a.with_maximized(big);
    // 圆角、背景和四周的细线自己来（`corner`），阴影还是系统的。
    if own {
        a.with_transparent(mica)
            .with_no_redirection_bitmap(true)
            .with_border_color(None)
    } else {
        a
    }
}

/// 窗口刚建好：接上自己的圆角和背景。做不到就用系统的。
#[cfg(windows)]
pub fn outfit(w: &Window, mica: bool) {
    use slint::winit_030::winit::platform::windows::{BackdropType, Color, WindowExtWindows};
    let Some(h) = snap::handle(w) else { return };
    if !corner::install(h, mica, w.theme() != Some(Theme::Light)) {
        w.set_border_color(Some(Color::SYSTEM_DEFAULT));
        if mica {
            w.set_system_backdrop(BackdropType::MainWindow);
        }
    }
}

/// 窗口现在的轮廓：四周要不要画细线，圆角多大。
pub fn outline(w: &slint::Window) -> (bool, f32) {
    #[cfg(windows)]
    if let Some(h) = handle(w) {
        return corner::follow(windows::Win32::Foundation::HWND(h as *mut _));
    }
    #[cfg(not(windows))]
    let _ = w;
    (false, 0.0)
}

/// 程序文件里的图标（见 `build.rs`），取系统在这个用途上要的尺寸。
///
/// 不说尺寸的话，小图标会由大的缩出来，专门给小尺寸画的那几张就用不上。
#[cfg(windows)]
#[allow(unsafe_code)]
fn icon(
    metric: windows::Win32::UI::WindowsAndMessaging::SYSTEM_METRICS_INDEX,
) -> Option<slint::winit_030::winit::window::Icon> {
    use slint::winit_030::winit::platform::windows::IconExtWindows;
    // SAFETY: 只读系统的一个数字，没有别的要求。
    let side = unsafe { windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(metric) };
    let side = u32::try_from(side).ok().filter(|s| *s > 0)?;
    slint::winit_030::winit::window::Icon::from_resource(1, Some((side, side).into())).ok()
}

/// 自动检查时只说会打开什么，不真的去启动别的程序、打开资源管理器。
pub fn rehearsed(what: &str, to: &std::path::Path) -> bool {
    if cfg!(feature = "script") {
        println!("{what} {}", to.display());
    }
    cfg!(feature = "script")
}

/// 交给系统默认的浏览器或邮件程序。`url` 要先经过 [`ariadne_read::words::safe`]：
/// 系统见了别的东西（程序、脚本）也会照样打开。
#[cfg(windows)]
#[allow(unsafe_code)]
pub fn browse(url: &str) -> bool {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, PCWSTR, w};
    if rehearsed("browse", url.as_ref()) {
        return true;
    }
    let url = HSTRING::from(url);
    // SAFETY: 两个字符串都以零结尾，在调用期间一直活着；别的参数可以为空。
    let r = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &url,
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    // 大于 32 才是成功，这是从 16 位系统留下来的规矩。
    r.0 as usize > 32
}

/// 在资源管理器里打开文件所在的文件夹，选中它。网络盘上可能要等，在后台调用。
#[cfg(windows)]
#[allow(unsafe_code)]
pub fn reveal(file: &std::path::Path) -> bool {
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
    use windows::Win32::UI::Shell::{ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems};
    use windows::core::HSTRING;
    if rehearsed("reveal", file) {
        return true;
    }
    // SAFETY: 没有别的前提；成功了，下面关一次。
    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
    // SAFETY: 路径以零结尾，在调用期间一直活着；得到的只在下面还一次。
    let item = unsafe { ILCreateFromPathW(&HSTRING::from(file)) };
    let done = !item.is_null() && {
        // SAFETY: 刚得到的文件位置，还没有还掉。不另外说里面的哪几个，就是选中它自己。
        let r = unsafe { SHOpenFolderAndSelectItems(item, None, 0) };
        // SAFETY: 上面的 `ILCreateFromPathW` 给的，用完了。
        unsafe { ILFree(Some(item)) };
        r.is_ok()
    };
    if com {
        // SAFETY: 和上面成功的那一次成对，在同一个线程上。
        unsafe { CoUninitialize() };
    }
    done
}

#[cfg(not(windows))]
pub fn reveal(file: &std::path::Path) -> bool {
    let folder = file.parent().unwrap_or(file);
    std::process::Command::new("xdg-open")
        .arg(folder)
        .spawn()
        .is_ok()
}

#[cfg(not(windows))]
pub fn browse(url: &str) -> bool {
    std::process::Command::new("xdg-open")
        .arg(url)
        .spawn()
        .is_ok()
}

#[cfg(not(windows))]
pub fn attributes(
    a: WindowAttributes,
    _own: bool,
    _mica: bool,
    big: bool,
    _at: Option<[i32; 4]>,
) -> WindowAttributes {
    a.with_maximized(big)
        .with_theme(theme(crate::settings::now().light()))
}

/// 这类窗口的名字，靠它找到已经开着的那个；自动检查用的另叫一个，不去打扰真的在用的。
#[cfg(windows)]
pub const CLASS: &str = if cfg!(feature = "script") {
    "AriadneScript"
} else {
    "Ariadne"
};

fn theme(light: Option<bool>) -> Option<Theme> {
    light.map(|on| if on { Theme::Light } else { Theme::Dark })
}

/// 窗口的边框和云母换成浅的、深的；`None` 是跟着系统。返回这时是不是浅色。
pub fn wear(w: &slint::Window, light: Option<bool>) -> bool {
    let now = w.with_winit_window(|w| {
        w.set_theme(theme(light));
        w.theme()
    });
    let light = light.unwrap_or(now.flatten() == Some(Theme::Light));
    #[cfg(windows)]
    corner::dark(!light);
    light
}

/// 上次记下的大小在这块屏幕上放不下，或者把屏幕占满了，就缩小一点。
pub fn fit_screen(w: &Window) {
    use slint::winit_030::winit::dpi::PhysicalSize;
    if w.is_maximized() || w.fullscreen().is_some() {
        return;
    }
    let Some(m) = w.current_monitor() else { return };
    let size = |s: PhysicalSize<u32>| (s.width, s.height);
    if let Some((x, y)) = shrunk(size(w.inner_size()), size(m.size())) {
        let _ = w.request_inner_size(PhysicalSize::new(x, y));
    }
}

/// 平时的窗口该缩到多大；不用缩就是 `None`。
///
/// 以前的版本会把最大化时的大小当成平时的记下来，还原之后还是占着整个屏幕（任务栏除外），
/// 看上去就像没有还原。
fn shrunk(now: (u32, u32), most: (u32, u32)) -> Option<(u32, u32)> {
    let side = |now: u32, most: u32| now.min(most * 9 / 10);
    let over = now.0 > most.0 || now.1 > most.1;
    let covers = now.0 >= most.0 && now.1 >= side(u32::MAX, most.1);
    (over || covers).then(|| (side(now.0, most.0), side(now.1, most.1)))
}

/// 放着的时候要电脑别做什么。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Need {
    #[default]
    Nothing,
    /// 别睡，屏幕可以熄。
    Running,
    /// 屏幕也别熄。
    Screen,
}

/// 只在变了的时候告诉系统。放完了、关掉了，系统自己会恢复原来的打算。
#[allow(unsafe_code)]
pub fn keep_awake(need: Need) {
    thread_local! {
        static NOW: std::cell::Cell<Need> = const { std::cell::Cell::new(Need::Nothing) };
    }
    if NOW.replace(need) == need {
        return;
    }
    #[cfg(feature = "script")]
    if quiet() {
        println!("不熄屏：{need:?}");
        return;
    }
    #[cfg(windows)]
    {
        use windows::Win32::System::Power::{
            ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
        };
        let state = match need {
            Need::Nothing => ES_CONTINUOUS,
            Need::Running => ES_CONTINUOUS | ES_SYSTEM_REQUIRED,
            Need::Screen => ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED,
        };
        // SAFETY: 只告诉系统这个线程（界面线程，一直在）需要什么，不碰内存。
        unsafe { SetThreadExecutionState(state) };
    }
}

#[cfg(not(windows))]
pub fn snap_layouts(_window: &Window) {}

/// 主窗口在系统里的句柄。
#[cfg(windows)]
pub fn handle(w: &slint::Window) -> Option<isize> {
    w.with_winit_window(snap::handle).flatten()
}

#[cfg(not(windows))]
pub fn handle(_w: &slint::Window) -> Option<isize> {
    None
}

#[cfg(all(windows, feature = "script"))]
pub use snap::rescaled;
#[cfg(windows)]
pub use snap::{ask_menu, install as snap_layouts};

/// 单击右键在标题栏上弹出的系统菜单：还原、移动、大小、关闭。
#[cfg(not(windows))]
pub fn ask_menu(_ui: &slint::Weak<crate::AppWindow>, _x: f32, _y: f32) {}

/// 鼠标停在最大化按钮上时，Windows 11 弹出分屏布局。
///
/// 系统靠“这里是最大化按钮”这个回答来决定弹不弹，winit 没有给出回答的办法，只能接在它前面
/// 处理窗口消息。这样回答之后，系统把那里的鼠标消息当成标题栏的发来，再原样换成普通的，
/// 按钮的悬停和点击就还是界面自己处理。
#[cfg(windows)]
mod snap {
    use super::Window;
    use slint::winit_030::WinitWindowAccessor;
    use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::cell::Cell;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::ScreenToClient;
    use windows::Win32::UI::Controls::WM_MOUSELEAVE;
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent,
    };
    use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_STYLE, GetClientRect, GetCursorPos, GetWindowLongW, HTBOTTOMRIGHT, HTCAPTION, HTLEFT,
        HTMAXBUTTON, IsZoomed, PostMessageW, WM_APP, WM_DISPLAYCHANGE, WM_EXITSIZEMOVE,
        WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEMOVE, WM_NCACTIVATE,
        WM_NCCALCSIZE, WM_NCDESTROY, WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WM_NCLBUTTONDOWN,
        WM_NCLBUTTONUP, WM_NCMOUSELEAVE, WM_NCMOUSEMOVE, WM_POWERBROADCAST, WM_RBUTTONDOWN,
        WM_RBUTTONUP, WM_SETTINGCHANGE, WM_WINDOWPOSCHANGED, WS_MAXIMIZEBOX, WindowFromPoint,
    };

    /// 界面里按钮的位置（见 `parts.slint` 的 `CaptionButton` 和 `app.slint` 的标题栏）：
    /// 从右往左第二个，宽 44；右边是关闭按钮，连同到窗口边的空隙宽 52。标题栏高 48；最上面 5 个像素用来拖动窗口边。
    /// 界面从右往左时，这些都从窗口的左边量起。
    const WIDTH: f32 = 44.0;
    const CLOSE: f32 = 52.0;
    const HEIGHT: f32 = 48.0;
    const EDGE: f32 = 5.0;
    const ID: usize = 0x706c_6179;

    /// 按钮占的范围：左、上、右、下。
    fn button(width: i32, scale: f32, zoomed: bool, rtl: bool) -> [i32; 4] {
        let px = |v: f32| (v * scale).round() as i32;
        let top = if zoomed { 0 } else { px(EDGE) };
        let (near, far) = (px(CLOSE), px(CLOSE + WIDTH));
        let (left, right) = if rtl {
            (near, far)
        } else {
            (width - far, width - near)
        };
        [left, top, right, px(HEIGHT)]
    }

    fn inside([l, t, r, b]: [i32; 4], x: i32, y: i32) -> bool {
        (l..r).contains(&x) && (t..b).contains(&y)
    }

    pub fn handle(window: &Window) -> Option<isize> {
        match window.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
            _ => None,
        }
    }

    #[allow(unsafe_code)]
    pub fn install(window: &Window) {
        let Some(h) = handle(window) else { return };
        crate::gate::main_window(h);
        // SAFETY: winit 只在创建窗口的线程上给出句柄，窗口此刻还在；`watch` 不用附带的数据，
        // 并在窗口的最后一条消息时把自己摘下来。
        let _ = unsafe { SetWindowSubclass(HWND(h as *mut _), Some(watch), ID, 0) };
    }

    fn point(l: LPARAM) -> POINT {
        POINT {
            x: i32::from(l.0 as u16 as i16),
            y: i32::from((l.0 >> 16) as u16 as i16),
        }
    }

    #[allow(unsafe_code)]
    fn cursor() -> POINT {
        let mut p = POINT::default();
        // SAFETY: 只往 `p` 里写。
        let _ = unsafe { GetCursorPos(&mut p) };
        p
    }

    /// 屏幕上的这一点是不是最大化按钮，和它在窗口里的位置。
    #[allow(unsafe_code)]
    fn on_button(hwnd: HWND, mut p: POINT) -> Option<POINT> {
        let mut r = RECT::default();
        // SAFETY: `hwnd` 是正在收消息的窗口，下面几个函数都只读它的状态；这个把结果写进 `p`。
        let moved = unsafe { ScreenToClient(hwnd, &mut p) }.as_bool();
        // SAFETY: 同上，结果写进 `r`。
        let known = moved && unsafe { GetClientRect(hwnd, &mut r) }.is_ok();
        // SAFETY: 同上。
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        // SAFETY: 同上。
        let zoomed = unsafe { IsZoomed(hwnd) }.as_bool();
        // SAFETY: 同上。
        let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
        let rtl = ariadne_lang::current().rtl;
        let area = button(r.right, dpi as f32 / 96.0, zoomed, rtl);
        // 全屏时没有这个按钮，winit 也去掉了窗口的这个样式。
        (known && style & WS_MAXIMIZEBOX.0 != 0 && !super::is_full() && inside(area, p.x, p.y))
            .then_some(p)
    }

    /// 鼠标键盘的消息是检查的程序发来的。
    #[cfg(feature = "script")]
    fn by_hand() -> bool {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ON.get_or_init(|| std::env::var_os("ARIADNE_HAND").is_some())
    }

    /// 当作窗口到了另一种缩放的屏幕上。系统不让别的程序发这条消息，检查时只好自己发给自己。
    #[cfg(feature = "script")]
    #[allow(unsafe_code)]
    pub fn rescaled(window: &slint::Window, dpi: u32) {
        use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_DPICHANGED};
        let Some(h) = super::handle(window) else {
            return;
        };
        let (at, size) = (window.position(), window.size());
        let new = |v: u32| (v as f32 * dpi as f32 / 96.0 / window.scale_factor()).round() as i32;
        let r = RECT {
            left: at.x,
            top: at.y,
            right: at.x + new(size.width),
            bottom: at.y + new(size.height),
        };
        let both = WPARAM((dpi << 16 | dpi) as usize);
        let place = LPARAM(&raw const r as isize);
        // SAFETY: 发给自己线程上的窗口，处理完才返回，`r` 一直在。
        unsafe { SendMessageW(HWND(h as *mut _), WM_DPICHANGED, Some(both), Some(place)) };
    }

    thread_local! {
        /// 请系统移动窗口或调整大小了，还没有听到结束。
        static MOVING: Cell<bool> = const { Cell::new(false) };
        /// 按着哪些键，和鼠标最后在哪里。
        static HELD: Cell<(Keys, isize)> = const { Cell::new((0, 0)) };
        /// 要在哪里弹出系统菜单。
        static MENU: Cell<Option<Box<dyn FnOnce()>>> = const { Cell::new(None) };
    }

    /// 左键、右键、中键，数值和消息里的 `MK_LBUTTON` 这几个一样。
    type Keys = usize;
    const LEFT: Keys = 1;
    const RIGHT: Keys = 2;
    const MIDDLE: Keys = 16;

    /// 记着按下、松开和移动。返回按着的键里，哪些其实已经松开了。
    ///
    /// 按着的时候锁了屏、弹出了权限提示，松开的那一下就到不了这里：界面以为还按着，
    /// 进度条、音量、图片从此跟着鼠标走。下一条移动消息里写着没有键按着，才知道。
    fn held(msg: u32, w: WPARAM, l: LPARAM) -> (Keys, isize) {
        let (keys, last) = HELD.get();
        let (now, lost) = match msg {
            WM_LBUTTONDOWN => (keys | LEFT, 0),
            WM_RBUTTONDOWN => (keys | RIGHT, 0),
            WM_MBUTTONDOWN => (keys | MIDDLE, 0),
            WM_LBUTTONUP => (keys & !LEFT, 0),
            WM_RBUTTONUP => (keys & !RIGHT, 0),
            WM_MBUTTONUP => (keys & !MIDDLE, 0),
            WM_MOUSEMOVE => (keys & w.0, keys & !w.0),
            _ => return (0, 0),
        };
        HELD.set((now, l.0));
        (lost, last)
    }

    /// 自己发给自己的：该弹出系统菜单了。
    const ASKED: u32 = WM_APP + 0x1d;

    /// 在窗口的这一点弹出系统菜单，和别的程序单击右键在标题栏上的一样。
    ///
    /// 菜单开着时系统一直不返回。从界面的处理里直接叫的话，界面要等它关上才动，正放着的视频会停住；
    /// 绕一圈由窗口消息来叫，就不耽误。
    #[allow(unsafe_code)]
    pub fn ask_menu(ui: &slint::Weak<crate::AppWindow>, x: f32, y: f32) {
        use slint::ComponentHandle;
        let Some(h) = ui.upgrade().and_then(|ui| super::handle(ui.window())) else {
            return;
        };
        let ui = ui.clone();
        MENU.set(Some(Box::new(move || {
            if let Some(ui) = ui.upgrade() {
                let at = slint::winit_030::winit::dpi::LogicalPosition::new(x, y);
                ui.window().with_winit_window(|w| w.show_window_menu(at));
            }
        })));
        // SAFETY: 发给自己的窗口，只带数字；窗口没了就发不出去。
        let _ = unsafe { PostMessageW(Some(HWND(h as *mut _)), ASKED, WPARAM(0), LPARAM(0)) };
    }

    #[allow(unsafe_code)]
    unsafe extern "system" fn watch(
        hwnd: HWND,
        msg: u32,
        w: WPARAM,
        l: LPARAM,
        id: usize,
        _data: usize,
    ) -> LRESULT {
        // SAFETY: `hwnd` 是系统传来的窗口；换过的消息和它本来会收到的普通鼠标消息一样，都只带数字。
        let pass = |msg, w, l| unsafe { DefSubclassProc(hwnd, msg, w, l) };
        let button = |msg: u32, keys: usize| {
            on_button(hwnd, point(l)).map(|p| {
                let at = (p.y as u16 as usize) << 16 | p.x as u16 as usize;
                let (w, l) = (WPARAM(keys), LPARAM(at as isize));
                held(msg, w, l);
                pass(msg, w, l)
            })
        };
        // 在最后待过的地方替它松开，再说鼠标去了哪里。
        let (lost, last) = held(msg, w, l);
        for (key, up) in [
            (LEFT, WM_LBUTTONUP),
            (RIGHT, WM_RBUTTONUP),
            (MIDDLE, WM_MBUTTONUP),
        ] {
            if lost & key != 0 {
                pass(up, w, LPARAM(last));
            }
        }
        let maximize = w.0 as u32 == HTMAXBUTTON;
        let done = match msg {
            // 最大化的窗口全屏时，winit 仍按不盖住任务栏来算内容的大小，会空出一条。
            WM_NCCALCSIZE if w.0 != 0 && super::is_full() => Some(LRESULT(0)),
            WM_NCHITTEST => on_button(hwnd, point(l)).map(|_| LRESULT(HTMAXBUTTON as isize)),
            WM_NCMOUSEMOVE if maximize => {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE | TME_NONCLIENT,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                // SAFETY: `track` 填好了大小和窗口，调用期间一直在。
                let _ = unsafe { TrackMouseEvent(&mut track) };
                button(WM_MOUSEMOVE, 0);
                // 原来的消息也要交给系统：分屏布局是它看到鼠标停住才弹的。
                None
            }
            WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if maximize => button(WM_LBUTTONDOWN, 1),
            WM_NCLBUTTONUP if maximize => button(WM_LBUTTONUP, 0),
            // winit 请系统移动窗口时记下“正在拖动”，听到结束才划掉，没划掉就不再理会下一次。
            // 甩一下就松手的话，系统见键已经松开，根本不开始，也就没有结束：窗口从此拖不动，
            // 也改不了大小。系统要等拖完才从这里回来，那时还没听到结束，就替它说一声。
            WM_NCLBUTTONDOWN if matches!(w.0 as u32, HTCAPTION | HTLEFT..=HTBOTTOMRIGHT) => {
                MOVING.set(true);
                let r = pass(msg, w, l);
                if MOVING.replace(false) {
                    pass(WM_EXITSIZEMOVE, WPARAM(0), LPARAM(0));
                }
                Some(r)
            }
            ASKED => {
                if let Some(menu) = MENU.take() {
                    menu();
                }
                Some(LRESULT(0))
            }
            WM_EXITSIZEMOVE => {
                MOVING.set(false);
                None
            }
            // 检查时消息是从外面发来的，真鼠标不在这里，系统总说它离开了；真要离开的那次另带一个数。
            #[cfg(feature = "script")]
            WM_MOUSELEAVE | WM_NCMOUSELEAVE if by_hand() && w.0 == 0 => Some(LRESULT(0)),
            // 对系统来说鼠标离开了内容，其实只是到了按钮上。
            WM_MOUSELEAVE => on_button(hwnd, cursor()).map(|_| LRESULT(0)),
            // 从按钮直接离开了窗口（回到窗口里的话，普通的移动消息会说）。
            WM_NCMOUSELEAVE => {
                // SAFETY: 只按坐标查窗口。
                let away = unsafe { WindowFromPoint(cursor()) } != hwnd;
                away.then(|| pass(WM_MOUSELEAVE, WPARAM(0), LPARAM(0)))
            }
            // 背景和圆角要和窗口同时变，不能等界面画下一帧。
            WM_WINDOWPOSCHANGED => {
                let r = pass(msg, w, l);
                super::corner::follow(hwnd);
                Some(r)
            }
            WM_NCACTIVATE => {
                super::corner::live(w.0 != 0);
                None
            }
            // 全屏的时候换了分辨率：系统不管，窗口还是原来那么大。
            WM_DISPLAYCHANGE if super::is_full() => {
                super::place::cover(hwnd);
                None
            }
            WM_SETTINGCHANGE | WM_POWERBROADCAST => {
                super::corner::again();
                None
            }
            WM_NCDESTROY => {
                // SAFETY: 摘掉 `install` 装上的同一个函数；这是窗口的最后一条消息。
                let _ = unsafe { RemoveWindowSubclass(hwnd, Some(watch), id) };
                None
            }
            _ => None,
        };
        done.unwrap_or_else(|| pass(msg, w, l))
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn a_release_nobody_saw_is_found_at_the_next_move() {
            use super::*;
            let send = |msg, w, l| held(msg, WPARAM(w), LPARAM(l));
            assert_eq!(send(WM_LBUTTONDOWN, LEFT, 10), (0, 0));
            assert_eq!(send(WM_MOUSEMOVE, LEFT, 11).0, 0);
            assert_eq!(send(WM_RBUTTONDOWN, LEFT | RIGHT, 12).0, 0);
            // 左键还按着，右键没了；在 12 那里松开的。
            assert_eq!(send(WM_MOUSEMOVE, LEFT, 13), (RIGHT, 12));
            assert_eq!(send(WM_MOUSEMOVE, 0, 14), (LEFT, 13));
            assert_eq!(send(WM_MOUSEMOVE, 0, 15).0, 0);
            // 好好松开的，不用补。
            send(WM_LBUTTONDOWN, LEFT, 16);
            send(WM_LBUTTONUP, 0, 16);
            assert_eq!(send(WM_MOUSEMOVE, 0, 17).0, 0);
        }

        use super::*;

        #[test]
        fn button_area_follows_scale_and_width() {
            // 1180 宽、1.5 倍缩放：按钮在界面坐标 1084–1128。
            let a = button(1770, 1.5, false, false);
            assert_eq!(a, [1626, 8, 1692, 72]);
            assert!(inside(a, 1666, 30));
            // 左右两个按钮、窗口上边都不算。
            assert!(!inside(a, 1625, 30) && !inside(a, 1692, 30) && !inside(a, 1666, 4));
            // 最大化之后贴着屏幕顶，最上面一行也算。
            assert!(inside(button(3440, 1.5, true, false), 3340, 0));
            // 界面从右往左时在另一头，和原来正好对称。
            assert_eq!(
                button(1770, 1.5, false, true),
                [1770 - a[2], 8, 1770 - a[0], 72]
            );
        }

        #[test]
        fn points_left_of_and_above_the_main_screen_are_negative() {
            let p = point(LPARAM((0xfff6_u32 << 16 | 0xff9c) as i32 as isize));
            assert_eq!((p.x, p.y), (-100, -10));
        }

        /// 收到的消息；`true` 时按下就当真的拖了一次，自己说结束。
        type Heard = (Cell<bool>, std::cell::RefCell<Vec<u32>>);
        thread_local! {
            static HEARD: Heard = Heard::default();
        }

        /// 代替 winit 的窗口过程。
        #[allow(unsafe_code)]
        unsafe extern "system" fn listen(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            use windows::Win32::UI::WindowsAndMessaging::{DefWindowProcW, SendMessageW};
            match msg {
                WM_NCLBUTTONDOWN | WM_EXITSIZEMOVE => {
                    HEARD.with(|x| x.1.borrow_mut().push(msg));
                    if msg == WM_NCLBUTTONDOWN && HEARD.with(|x| x.0.get()) {
                        // SAFETY: 发给自己，窗口正在收消息，一定还在。
                        unsafe { SendMessageW(h, WM_EXITSIZEMOVE, None, None) };
                    }
                    LRESULT(0)
                }
                // SAFETY: 原样交给系统的默认处理。
                _ => unsafe { DefWindowProcW(h, msg, w, l) },
            }
        }

        /// 系统没有开始移动，也要说一次结束；真的移动过，不多说。
        #[test]
        #[allow(unsafe_code)]
        fn a_move_that_never_began_still_ends() {
            use windows::Win32::UI::WindowsAndMessaging::{
                CreateWindowExW, DestroyWindow, HWND_MESSAGE, RegisterClassW, SendMessageW,
                WINDOW_EX_STYLE, WINDOW_STYLE, WNDCLASSW,
            };
            use windows::core::w;
            let name = w!("AriadneMoveTest");
            let class = WNDCLASSW {
                lpfnWndProc: Some(listen),
                lpszClassName: name,
                ..Default::default()
            };
            // SAFETY: 名字以零结尾，一直都在；窗口过程是上面的函数。
            assert_ne!(unsafe { RegisterClassW(&class) }, 0);
            let (ex, style) = (WINDOW_EX_STYLE(0), WINDOW_STYLE(0));
            // SAFETY: 类刚登记好；只收消息的窗口，不会显示出来。
            let h = unsafe {
                let up = Some(HWND_MESSAGE);
                CreateWindowExW(ex, name, name, style, 0, 0, 0, 0, up, None, None, None)
            }
            .unwrap();
            // SAFETY: 窗口是这个线程刚建的，还在。
            assert!(unsafe { SetWindowSubclass(h, Some(watch), ID, 0) }.as_bool());
            let press = |at: u32, moves: bool| {
                HEARD.with(|x| x.0.set(moves));
                // SAFETY: 同上；这条消息只带数字。
                unsafe { SendMessageW(h, WM_NCLBUTTONDOWN, Some(WPARAM(at as usize)), None) };
                HEARD.with(|x| std::mem::take(&mut *x.1.borrow_mut()))
            };
            for at in [HTCAPTION, HTLEFT, HTBOTTOMRIGHT] {
                for moves in [false, true] {
                    assert_eq!(press(at, moves), [WM_NCLBUTTONDOWN, WM_EXITSIZEMOVE]);
                }
            }
            // SAFETY: 同上，只关一次。
            unsafe { DestroyWindow(h) }.unwrap();
        }
    }
}

/// 自动检查时窗口在屏幕外面，要看真实窗口才设 `ARIADNE_SHOW`。
#[cfg(feature = "script")]
pub fn quiet() -> bool {
    std::env::var_os("ARIADNE_SHOW").is_none()
}

/// `ARIADNE_SHOW=左,上` 是放在屏幕上的这个位置，仍然不抢焦点。
#[cfg(feature = "script")]
fn shown_at() -> Option<(i32, i32)> {
    let at = std::env::var("ARIADNE_SHOW").ok()?;
    let (x, y) = at.split_once(',')?;
    Some((x.parse().ok()?, y.parse().ok()?))
}

/// 真的全屏或最大化会让窗口跳到屏幕上，检查时只在外面变大、变回来。
#[cfg(feature = "script")]
fn pretend(w: &slint::Window, on: bool) {
    static BEFORE: std::sync::Mutex<Option<slint::PhysicalSize>> = std::sync::Mutex::new(None);
    let Ok(mut before) = BEFORE.lock() else {
        return;
    };
    if on && before.is_none() {
        *before = Some(w.size());
        w.set_size(slint::PhysicalSize::new(3440, 1440));
    } else if !on && let Some(size) = before.take() {
        w.set_size(size);
    }
}

pub fn fullscreen(w: &slint::Window, on: bool) {
    set_full(on);
    #[cfg(feature = "script")]
    if quiet() {
        return pretend(w, on);
    }
    #[cfg(windows)]
    w.with_winit_window(|w| {
        edges(w, !on);
        // 最小化以后由别的程序恢复的，winit 还当它最小化着，样式一概不换：
        // 标题栏的样式留着，最大化的窗口全屏时就比屏幕四边各大一圈。先让它看清楚。
        if w.is_minimized() == Some(false) {
            w.set_minimized(false);
        }
    });
    w.set_fullscreen(on);
    #[cfg(windows)]
    if !on && let Some(h) = handle(w) {
        place::refit(h);
    }
}

/// 窗口四周的圆角和细边框要不要。全屏时留着的话，屏幕四边会露出一圈缝。
#[cfg(windows)]
fn edges(w: &Window, on: bool) {
    use slint::winit_030::winit::platform::windows::{Color, CornerPreference, WindowExtWindows};
    w.set_corner_preference(match on {
        true => CornerPreference::Round,
        false => CornerPreference::DoNotRound,
    });
    w.set_border_color((on && !corner::ours()).then_some(Color::SYSTEM_DEFAULT));
}

/// 鼠标箭头在这个窗口上看不看得见。
pub fn hide_pointer(w: &slint::Window, away: bool) {
    w.with_winit_window(|w| w.set_cursor_visible(!away));
}

/// 最大化，已经最大化就变回来。
pub fn maximize(w: &slint::Window) {
    #[cfg(feature = "script")]
    if quiet() {
        return pretend(w, w.size().width != 3440);
    }
    w.set_maximized(!w.is_maximized());
}

/// 全屏时标题栏的按钮收起来了。
static FULL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn set_full(on: bool) {
    FULL.store(on, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(windows)]
fn is_full() -> bool {
    FULL.load(std::sync::atomic::Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::shrunk;

    #[test]
    fn a_window_as_big_as_the_screen_is_made_smaller() {
        let screen = (3440, 1440);
        // 最大化时的大小：有任务栏和没有任务栏。
        assert_eq!(shrunk((3440, 1368), screen), Some((3096, 1296)));
        assert_eq!(shrunk((3440, 1440), screen), Some((3096, 1296)));
        // 换到了小一些的屏幕上。
        assert_eq!(shrunk((2000, 1000), (1920, 1080)), Some((1728, 972)));
        assert_eq!(shrunk((800, 1300), (1920, 1080)), Some((800, 972)));
    }

    #[test]
    fn ordinary_and_snapped_windows_keep_their_size() {
        let screen = (3440, 1440);
        for now in [(1770, 1170), (1720, 1368), (3440, 700), (3000, 1400)] {
            assert_eq!(shrunk(now, screen), None);
        }
    }
}
