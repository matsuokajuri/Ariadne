//! 有没有屏幕阅读器开着。

use std::sync::atomic::{AtomicU8, Ordering};

/// 自动检查时说有（2）、说没有（1），不管电脑上到底有没有。
static SAID: AtomicU8 = AtomicU8::new(0);

#[cfg(feature = "script")]
pub fn pretend(on: bool) {
    SAID.store(1 + u8::from(on), Ordering::Relaxed);
}

pub fn listens() -> bool {
    match SAID.load(Ordering::Relaxed) {
        0 => cfg!(not(feature = "script")) && found(),
        n => n == 2,
    }
}

#[cfg(not(windows))]
fn found() -> bool {
    false
}

/// 大多数屏幕阅读器会在系统里留一个记号；Windows 自带的“讲述人”不留，它写在注册表里。
#[cfg(windows)]
#[allow(unsafe_code)]
fn found() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        SPI_GETSCREENREADER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
    };
    use windows::core::BOOL;

    let mut on = BOOL::default();
    let how = SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS::default();
    // SAFETY: 这一项往 `on` 里写一个 BOOL，它在调用期间一直在。
    let asked =
        unsafe { SystemParametersInfoW(SPI_GETSCREENREADER, 0, Some((&raw mut on).cast()), how) };
    if asked.is_ok() && on.as_bool() {
        return true;
    }
    let at = r"Software\Microsoft\Narrator\NoRoam";
    crate::shell::number(at, "RunningState") == Some(1)
}
