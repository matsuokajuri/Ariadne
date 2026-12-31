//! 界面要不要动画：设置里关了不要，Windows 的“动画效果”关了也不要。

use std::sync::atomic::{AtomicU8, Ordering};

/// 自动检查时说要（1）、说不要（2），不管电脑上是怎么设的。
static SAID: AtomicU8 = AtomicU8::new(0);

#[cfg(feature = "script")]
pub fn pretend(moves: bool) {
    SAID.store(2 - u8::from(moves), Ordering::Relaxed);
}

/// 不要动画。
pub fn still() -> bool {
    let off = match SAID.load(Ordering::Relaxed) {
        0 => cfg!(not(feature = "script")) && !system(),
        n => n == 2,
    };
    off || !crate::settings::now().moves
}

#[cfg(not(windows))]
fn system() -> bool {
    true
}

/// Windows 的“动画效果”开着没有。问不出来当作开着。
#[cfg(windows)]
#[allow(unsafe_code)]
fn system() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
    };
    use windows::core::BOOL;

    let mut on = BOOL::from(true);
    let how = SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS::default();
    let what = SPI_GETCLIENTAREAANIMATION;
    // SAFETY: 这一项往 `on` 里写一个 BOOL，它在调用期间一直在。
    let asked = unsafe { SystemParametersInfoW(what, 0, Some((&raw mut on).cast()), how) };
    asked.is_err() || on.as_bool()
}
