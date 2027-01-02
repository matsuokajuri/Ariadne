//! 窗口本身：云母背景（会透出桌面的颜色）和圆角、最大化按钮上弹出的分屏布局、放着的时候不熄屏。

#[cfg(windows)]
mod corner;
#[cfg(windows)]
mod drag;
#[cfg(windows)]
mod place;
#[cfg(windows)]
mod snap;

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
