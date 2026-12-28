//! 显卡驱动重置了（更新驱动、显卡没有响应被系统重启、拔掉外接显卡）：原来的显卡设备再也不能用，
//! 窗口画不出来。记下看到哪里，重新启动一个，打开同一个文件接着看。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use slint::wgpu_30::wgpu;

/// 刚重新启动就又这样的，再来一遍也没有用。
const SETTLED: Duration = Duration::from_secs(20);
/// 重新启动的那个程序里有这个环境变量。
const MARK: &str = "ARIADNE_ANEW";

static LOST: AtomicBool = AtomicBool::new(false);
static HERE: Mutex<Option<PathBuf>> = Mutex::new(None);
static BORN: Mutex<Option<Instant>> = Mutex::new(None);

/// 程序开头调用：从这时起算运行了多久。
pub fn begin() {
    *BORN.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
}

/// 这个程序是不是因为显卡驱动重置才启动的。
pub fn again() -> bool {
    std::env::var_os(MARK).is_some()
}

/// 换了文件。
pub fn viewing(path: &Path) {
    if let Ok(mut h) = HERE.lock() {
        *h = Some(path.to_path_buf());
    }
}

pub fn lost() -> bool {
    LOST.load(Ordering::Relaxed)
}

/// 显卡设备不能用了：窗口收起来，由 [`start`] 接着做。哪个线程都可以叫。
pub fn lose() {
    if !LOST.swap(true, Ordering::Relaxed) {
        let _ = slint::invoke_from_event_loop(|| {
            let _ = slint::quit_event_loop();
        });
    }
}

/// 盯着这个设备。
pub fn watch(device: &wgpu::Device) {
    device.set_device_lost_callback(|why, what| {
        eprintln!("显卡设备丢失（{why:?}）：{what}");
        lose();
    });
    device.on_uncaptured_error(std::sync::Arc::new(|e: wgpu::Error| {
        // 设备没了以后，用它做什么都会出错。
        assert!(lost(), "wgpu error: {e}");
    }));
}

/// 重新启动一个，打开正看着的文件；做不到的返回 `false`。
pub fn start() -> bool {
    let born = *BORN.lock().unwrap_or_else(PoisonError::into_inner);
    if again() && born.is_none_or(|b| b.elapsed() < SETTLED) {
        return false;
    }
    let here = HERE.lock().unwrap_or_else(PoisonError::into_inner).clone();
    launch(here.as_deref())
}

/// 自动检查时只说会做什么，不真的再开一个窗口。
#[cfg(feature = "script")]
fn launch(file: Option<&Path>) -> bool {
    println!("重新启动 {}", file.unwrap_or(Path::new("")).display());
    true
}

#[cfg(not(feature = "script"))]
fn launch(file: Option<&Path>) -> bool {
    let Ok(own) = std::env::current_exe() else {
        return false;
    };
    let mut c = std::process::Command::new(own);
    c.args(file).env(MARK, "1");
    c.spawn().is_ok()
}
