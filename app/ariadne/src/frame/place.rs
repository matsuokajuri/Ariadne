//! 窗口摆在屏幕的哪里：记住、放回去，以及退出全屏以后重新摆好。

use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
    MonitorFromWindow,
};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetWindowPlacement, GetWindowRect, IsIconic, IsWindowArranged, IsZoomed,
    SM_CXPADDEDBORDER, SM_CXSIZEFRAME, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOZORDER,
    SetWindowPos, WINDOWPLACEMENT,
};
use windows::core::{HSTRING, PCWSTR};

/// 窗口平时在哪里：左、上、宽、高，屏幕的像素。
pub type Spot = [i32; 4];

/// 一块屏幕里放得下窗口的部分（任务栏除外），和整块屏幕。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Room {
    work: Spot,
    whole: Spot,
}

fn spot(r: RECT) -> Spot {
    [r.left, r.top, r.right - r.left, r.bottom - r.top]
}

#[allow(unsafe_code)]
fn room(m: HMONITOR) -> Option<Room> {
    let mut i = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `i` 填好了大小，调用期间一直在；屏幕刚好没了就问不到。
    let known = unsafe { GetMonitorInfoW(m, &mut i) }.as_bool();
    known.then(|| Room {
        work: spot(i.rcWork),
        whole: spot(i.rcMonitor),
    })
}

/// 离这一点最近的屏幕。
#[allow(unsafe_code)]
fn room_at(x: i32, y: i32) -> Option<Room> {
    // SAFETY: 只按坐标查屏幕。
    room(unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) })
}

#[allow(unsafe_code)]
fn rect(w: HWND) -> Option<Spot> {
    let mut r = RECT::default();
    // SAFETY: 只往 `r` 里写；窗口没了就问不到。
    unsafe { GetWindowRect(w, &mut r) }.ok()?;
    Some(spot(r))
}

/// 窗口平时的位置和大小；铺满屏幕、贴在一边的时候，是还原以后的。最小化时问不到。
#[allow(unsafe_code)]
pub fn usual(h: isize) -> Option<Spot> {
    let w = HWND(h as *mut _);
    // SAFETY: 这个和下面两个都只读窗口的状态；窗口没了就答不是。
    if unsafe { IsIconic(w) }.as_bool() {
        return None;
    }
    // SAFETY: 同上。
    let zoomed = unsafe { IsZoomed(w) }.as_bool();
    // SAFETY: 同上。
    let aside = unsafe { IsWindowArranged(w) }.as_bool();
    if !zoomed && !aside {
        return rect(w);
    }
    let mut p = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    // SAFETY: `p` 填好了大小，调用期间一直在。
    unsafe { GetWindowPlacement(w, &mut p) }.ok()?;
    // 这里的坐标是从屏幕上放得下窗口的地方算起的。
    // SAFETY: 只按窗口查屏幕。
    let r = room(unsafe { MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST) })?;
    let [x, y, wide, tall] = spot(p.rcNormalPosition);
    let (dx, dy) = (r.work[0] - r.whole[0], r.work[1] - r.whole[1]);
    (wide > 0 && tall > 0).then_some([x + dx, y + dy, wide, tall])
}

/// 放在那里还够不够得着：标题栏露出来一段，能抓住。
fn reachable([x, y, wide, _]: Spot, work: Spot) -> bool {
    /// 标题栏至少露出这么宽，这么高。
    const GRIP: (i32, i32) = (200, 40);
    let shown = (x + wide).min(work[0] + work[2]) - x.max(work[0]);
    shown >= GRIP.0.min(wide) && y >= work[1] && y + GRIP.1 <= work[1] + work[3]
}

/// 和已经开着的错开，不然正好盖住，看上去像没有打开。`others` 是它们的左上角。
fn beside(mut at: Spot, others: &[(i32, i32)], step: i32) -> Spot {
    let same = |a: i32, b: i32| (a - b).abs() < step / 2;
    for _ in 0..=others.len() {
        let [x, y, ..] = at;
        if !others.iter().any(|o| same(o.0, x) && same(o.1, y)) {
            break;
        }
        at[0] += step;
        at[1] += step;
    }
    at
}

/// 上次的位置现在还放不放得下；屏幕拔掉了、变小了，就让系统自己挑地方。
#[allow(unsafe_code)]
pub fn back(at: Spot) -> Option<(i32, i32)> {
    let class = HSTRING::from(super::CLASS);
    let (mut others, mut last) = (Vec::new(), None);
    // SAFETY: 名字以零结尾，调用期间一直在；找不到就是出错，循环结束。
    while let Ok(w) = unsafe { FindWindowExW(None, last, &class, PCWSTR::null()) } {
        // SAFETY: 只读窗口的状态。
        if !unsafe { IsIconic(w) }.as_bool()
            && let Some([x, y, ..]) = rect(w)
        {
            others.push((x, y));
        }
        last = Some(w);
    }
    let middle = at[0] + at[2] / 2;
    let fits = |at: Spot| room_at(middle, at[1]).is_some_and(|r| reachable(at, r.work));
    let apart = beside(at, &others, 40);
    (fits(at) && fits(apart)).then_some((apart[0], apart[1]))
}

/// 全屏的窗口盖住它所在的整块屏幕。
#[allow(unsafe_code)]
pub fn cover(w: HWND) {
    // SAFETY: 只按窗口查屏幕。
    let Some(r) = room(unsafe { MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST) }) else {
        return;
    };
    let [x, y, wide, tall] = r.whole;
    let how = SWP_NOZORDER | SWP_NOACTIVATE;
    // SAFETY: 只动自己的窗口，在它的线程上。
    let _ = unsafe { SetWindowPos(w, None, x, y, wide, tall, how) };
}

/// 最大化的窗口进了全屏再出来，系统和 winit 都以为它一直没动，仍盖着整块屏幕，连任务栏也盖住。
/// 按最大化重新摆一次：比放得下窗口的地方四面各多出一圈看不见的边框。
#[allow(unsafe_code)]
pub fn refit(h: isize) {
    let w = HWND(h as *mut _);
    // SAFETY: 只读窗口的状态。
    if !unsafe { IsZoomed(w) }.as_bool() {
        return;
    }
    // SAFETY: 只按窗口查屏幕。
    let Some(r) = room(unsafe { MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST) }) else {
        return;
    };
    // SAFETY: 只读窗口的状态。
    let dpi = unsafe { GetDpiForWindow(w) };
    let edge = [SM_CXSIZEFRAME, SM_CXPADDEDBORDER]
        .map(|m| {
            // SAFETY: 只读系统的一个数字。
            unsafe { GetSystemMetricsForDpi(m, dpi) }
        })
        .iter()
        .sum::<i32>();
    let [x, y, wide, tall] = r.work;
    let how = SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED;
    // SAFETY: 只动自己的窗口，在它的线程上。
    let _ = unsafe {
        SetWindowPos(
            w,
            None,
            x - edge,
            y - edge,
            wide + 2 * edge,
            tall + 2 * edge,
            how,
        )
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK: Spot = [0, 0, 1920, 1040];

    #[test]
    fn a_title_bar_in_sight_can_be_reached() {
        for at in [
            [0, 0, 1180, 780],
            [1700, 600, 1180, 780],
            [-900, 300, 1180, 780],
        ] {
            assert!(reachable(at, WORK), "{at:?}");
        }
        // 露得太少、顶到屏幕上面、落在任务栏后面、在拔掉的屏幕上。
        for at in [
            [1800, 600, 1180, 780],
            [0, -20, 1180, 780],
            [0, 1020, 1180, 780],
            [2500, 200, 1180, 780],
        ] {
            assert!(!reachable(at, WORK), "{at:?}");
        }
        // 左边的屏幕，坐标是负的。
        assert!(reachable([-1500, 200, 1180, 780], [-1920, 0, 1920, 1080]));
    }

    #[test]
    fn windows_do_not_cover_each_other_exactly() {
        let at = [100, 100, 800, 600];
        assert_eq!(beside(at, &[], 40), at);
        assert_eq!(beside(at, &[(300, 100)], 40), at);
        let both = [(140, 140), (100, 100)];
        assert_eq!(beside(at, &both, 40), [180, 180, 800, 600]);
    }
}
