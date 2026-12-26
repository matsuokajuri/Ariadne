//! 窗口本身：系统的云母背景（会透出桌面的颜色）、最大化按钮上弹出的分屏布局、放着的时候不熄屏，
//! 和把文件交给已经开着的窗口。

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock, PoisonError};

use slint::winit_030::WinitWindowAccessor;
use slint::winit_030::winit::window::{Theme, Window, WindowAttributes};

/// 系统能不能给窗口铺云母背景（Windows 11 22H2 起）。
///
/// 关掉了“透明效果”或者在省电时，系统会自己换成纯色，不用我们管。
pub fn mica() -> bool {
    cfg!(windows)
        && std::env::var_os("ARIADNE_SOLID").is_none()
        && sysinfo::System::kernel_version()
            .and_then(|v| v.parse::<u32>().ok())
            .is_some_and(|build| build >= 22_621)
}

/// 标题栏自己画，但阴影和圆角仍由系统给。
///
/// 不要用 winit 的 `with_undecorated_shadow`：它把内容往下挪 1 像素，系统就以为有一条 1 像素高的
/// 标题栏，外壳发现鼠标不在那条线上的“最大化按钮”里，便不弹分屏布局。
#[cfg(windows)]
pub fn attributes(a: WindowAttributes, mica: bool, big: bool) -> WindowAttributes {
    use slint::winit_030::winit::platform::windows::{
        BackdropType, CornerPreference, WindowAttributesExtWindows,
    };
    use windows::Win32::UI::WindowsAndMessaging::{SM_CXICON, SM_CXSMICON};
    let a = a
        .with_class_name(CLASS)
        .with_theme(theme(crate::settings::now().light()))
        .with_corner_preference(CornerPreference::Round)
        .with_window_icon(icon(SM_CXSMICON))
        .with_taskbar_icon(icon(SM_CXICON));
    // 自动检查不打扰正在用电脑的人：不抢焦点，不进任务栏，放在屏幕外面。
    #[cfg(feature = "script")]
    let a = if quiet() {
        use slint::winit_030::winit::dpi::PhysicalPosition;
        a.with_active(false)
            .with_skip_taskbar(true)
            .with_position(PhysicalPosition::new(-20_000, -20_000))
    } else {
        a.with_maximized(big)
    };
    #[cfg(not(feature = "script"))]
    let a = a.with_maximized(big);
    if mica {
        a.with_transparent(true)
            .with_no_redirection_bitmap(true)
            .with_system_backdrop(BackdropType::MainWindow)
    } else {
        a
    }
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

/// 交给系统默认的浏览器或邮件程序。`url` 要先经过 [`ariadne_read::words::safe`]：
/// 系统见了别的东西（程序、脚本）也会照样打开。
#[cfg(windows)]
#[allow(unsafe_code)]
pub fn browse(url: &str) -> bool {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, PCWSTR, w};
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

#[cfg(not(windows))]
pub fn browse(url: &str) -> bool {
    std::process::Command::new("xdg-open")
        .arg(url)
        .spawn()
        .is_ok()
}

#[cfg(not(windows))]
pub fn attributes(a: WindowAttributes, _mica: bool, big: bool) -> WindowAttributes {
    a.with_maximized(big)
        .with_theme(theme(crate::settings::now().light()))
}

/// 这类窗口的名字，靠它找到已经开着的那个；自动检查用的另叫一个，不去打扰真的在用的。
#[cfg(windows)]
const CLASS: &str = if cfg!(feature = "script") {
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
    light.unwrap_or(now.flatten() == Some(Theme::Light))
}

/// 上次记下的大小在这块屏幕上放不下，就缩到放得下。
pub fn fit_screen(w: &Window) {
    let Some(m) = w.current_monitor().filter(|_| !w.is_maximized()) else {
        return;
    };
    let (most, now) = (m.size(), w.inner_size());
    if now.width > most.width || now.height > most.height {
        let side = |now: u32, most: u32| now.min(most * 9 / 10);
        let _ = w.request_inner_size(slint::winit_030::winit::dpi::PhysicalSize::new(
            side(now.width, most.width),
            side(now.height, most.height),
        ));
    }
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

// --- 用已经开着的窗口 ---

/// 别的 Ariadne 交过来要打开的文件，等界面来取。
static HANDED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
static WAKE: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

/// 有文件交过来时怎么叫醒界面。
pub fn when_handed(wake: impl Fn() + Send + Sync + 'static) {
    let _ = WAKE.set(Box::new(wake));
}

pub fn handed() -> Vec<PathBuf> {
    std::mem::take(&mut HANDED.lock().unwrap_or_else(PoisonError::into_inner))
}

/// 交过来的东西前面的记号，免得把别的程序发来的当成路径。
#[cfg(windows)]
const MARK: usize = 0x4172_6961;

/// 已经有一个窗口开着的话，把文件交给它去开；没有、或者它没应声，就返回 `false`。
#[cfg(windows)]
#[allow(unsafe_code)]
pub fn hand_over(file: &std::path::Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::System::DataExchange::COPYDATASTRUCT;
    use windows::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, FindWindowW, GetWindowThreadProcessId, SMTO_ABORTIFHUNG,
        SendMessageTimeoutW, WM_COPYDATA,
    };
    use windows::core::{HSTRING, PCWSTR};
    let Ok(file) = std::path::absolute(file) else {
        return false;
    };
    let class = HSTRING::from(CLASS);
    // SAFETY: 名字以零结尾，调用期间一直在。
    let Ok(hwnd) = (unsafe { FindWindowW(&class, PCWSTR::null()) }) else {
        return false;
    };
    let mut pid = 0;
    // SAFETY: 只往 `pid` 里写；窗口刚好没了就写不成，还是 0。
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    // 刚被双击的是这个程序，只有它能把“到前面来”的权利让给那一个。
    // SAFETY: 只传一个数。
    let _ = unsafe { AllowSetForegroundWindow(pid) };
    let text: Vec<u16> = file.as_os_str().encode_wide().collect();
    let data = COPYDATASTRUCT {
        dwData: MARK,
        cbData: (text.len() * 2) as u32,
        lpData: text.as_ptr() as *mut _,
    };
    let mut said = 0;
    // SAFETY: `data` 和它指着的字在对方答复以前一直在；系统把它们抄一份给那边，不会改。
    let sent = unsafe {
        SendMessageTimeoutW(
            hwnd,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM(&raw const data as isize),
            SMTO_ABORTIFHUNG,
            3000,
            Some(&mut said),
        )
    };
    sent.0 != 0 && said == 1
}

#[cfg(not(windows))]
pub fn hand_over(_file: &std::path::Path) -> bool {
    false
}

/// 收下交过来的文件，把窗口带到前面。
#[cfg(windows)]
#[allow(unsafe_code)]
fn take_over(
    hwnd: windows::Win32::Foundation::HWND,
    l: windows::Win32::Foundation::LPARAM,
) -> bool {
    use std::os::windows::ffi::OsStringExt;
    use windows::Win32::System::DataExchange::COPYDATASTRUCT;
    use windows::Win32::UI::WindowsAndMessaging::{
        IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow,
    };
    // SAFETY: 这条消息的参数总是指着一个 COPYDATASTRUCT，系统保证处理完以前都能读。
    let Some(data) = (unsafe { (l.0 as *const COPYDATASTRUCT).as_ref() }) else {
        return false;
    };
    let n = data.cbData as usize / 2;
    if data.dwData != MARK || n == 0 || n > 32_768 || data.lpData.is_null() {
        return false;
    }
    let mut text = vec![0_u16; n];
    // SAFETY: 系统抄过来的正好有 `cbData` 个字节；按字节抄，不管它有没有对齐。
    unsafe {
        std::ptr::copy_nonoverlapping(data.lpData.cast::<u8>(), text.as_mut_ptr().cast(), n * 2);
    }
    let file = PathBuf::from(std::ffi::OsString::from_wide(&text));
    HANDED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(file);
    if let Some(wake) = WAKE.get() {
        wake();
    }
    #[cfg(feature = "script")]
    if quiet() {
        return true;
    }
    // SAFETY: `hwnd` 是正在收消息的窗口，只问一句它是不是最小化了。
    if unsafe { IsIconic(hwnd) }.as_bool() {
        // SAFETY: 同上，只动它的显示状态。
        let _ = unsafe { ShowWindow(hwnd, SW_RESTORE) };
    }
    // SAFETY: 同上。
    let _ = unsafe { SetForegroundWindow(hwnd) };
    true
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

#[cfg(windows)]
pub use snap::install as snap_layouts;

/// 鼠标停在最大化按钮上时，Windows 11 弹出分屏布局。
///
/// 系统靠“这里是最大化按钮”这个回答来决定弹不弹，winit 没有给出回答的办法，只能接在它前面
/// 处理窗口消息。这样回答之后，系统把那里的鼠标消息当成标题栏的发来，再原样换成普通的，
/// 按钮的悬停和点击就还是界面自己处理。
#[cfg(windows)]
mod snap {
    use super::Window;
    use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::ScreenToClient;
    use windows::Win32::UI::Controls::WM_MOUSELEAVE;
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent,
    };
    use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_STYLE, GetClientRect, GetCursorPos, GetWindowLongW, HTMAXBUTTON, IsZoomed, WM_COPYDATA,
        WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCDESTROY, WM_NCHITTEST, WM_NCLBUTTONDBLCLK,
        WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMOUSELEAVE, WM_NCMOUSEMOVE, WS_MAXIMIZEBOX,
        WindowFromPoint,
    };

    /// 界面里按钮的位置（见 `parts.slint` 的 `CaptionButton` 和 `app.slint` 的标题栏）：
    /// 从右往左第二个，宽 46，标题栏高 44；最上面 5 个像素用来拖动窗口边。
    const WIDTH: f32 = 46.0;
    const HEIGHT: f32 = 44.0;
    const EDGE: f32 = 5.0;
    const ID: usize = 0x706c_6179;

    /// 按钮占的范围：左、上、右、下。
    fn button(width: i32, scale: f32, zoomed: bool) -> [i32; 4] {
        let px = |v: f32| (v * scale).round() as i32;
        let top = if zoomed { 0 } else { px(EDGE) };
        [width - px(2.0 * WIDTH), top, width - px(WIDTH), px(HEIGHT)]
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
        let area = button(r.right, dpi as f32 / 96.0, zoomed);
        // 全屏时没有这个按钮，winit 也去掉了窗口的这个样式。
        (known && style & WS_MAXIMIZEBOX.0 != 0 && !super::is_full() && inside(area, p.x, p.y))
            .then_some(p)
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
                pass(msg, WPARAM(keys), LPARAM(at as isize))
            })
        };
        let maximize = w.0 as u32 == HTMAXBUTTON;
        let done = match msg {
            WM_COPYDATA if super::take_over(hwnd, l) => Some(LRESULT(1)),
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
            // 对系统来说鼠标离开了内容，其实只是到了按钮上。
            WM_MOUSELEAVE => on_button(hwnd, cursor()).map(|_| LRESULT(0)),
            // 从按钮直接离开了窗口（回到窗口里的话，普通的移动消息会说）。
            WM_NCMOUSELEAVE => {
                // SAFETY: 只按坐标查窗口。
                let away = unsafe { WindowFromPoint(cursor()) } != hwnd;
                away.then(|| pass(WM_MOUSELEAVE, WPARAM(0), LPARAM(0)))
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
        use super::*;

        #[test]
        fn button_area_follows_scale_and_width() {
            // 1180 宽、1.5 倍缩放：按钮在界面坐标 1088–1134。
            let a = button(1770, 1.5, false);
            assert_eq!(a, [1632, 8, 1701, 66]);
            assert!(inside(a, 1666, 30));
            // 左右两个按钮、窗口上边都不算。
            assert!(!inside(a, 1631, 30) && !inside(a, 1701, 30) && !inside(a, 1666, 4));
            // 最大化之后贴着屏幕顶，最上面一行也算。
            assert!(inside(button(3440, 1.5, true), 3340, 0));
        }

        #[test]
        fn points_left_of_and_above_the_main_screen_are_negative() {
            let p = point(LPARAM((0xfff6_u32 << 16 | 0xff9c) as i32 as isize));
            assert_eq!((p.x, p.y), (-100, -10));
        }
    }
}

/// 自动检查时窗口在屏幕外面，要看真实窗口才设 `ARIADNE_SHOW`。
#[cfg(feature = "script")]
fn quiet() -> bool {
    std::env::var_os("ARIADNE_SHOW").is_none()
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
    w.set_fullscreen(on);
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
