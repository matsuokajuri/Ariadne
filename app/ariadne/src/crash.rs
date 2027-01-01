//! 出了意外时留个记录，并告诉用户：启动不了是为什么，用着用着关掉了记在哪里。
//!
//! 记录只写在 Ariadne 自己的数据文件夹里，哪儿也不发；里面不写正在看的文件叫什么，只写是哪种格式。

use std::any::Any;
use std::panic::{AssertUnwindSafe, PanicHookInfo, catch_unwind};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::ThreadId;
use std::time::{SystemTime, UNIX_EPOCH};

/// 最多留几份，再多就删掉最早的。
const KEEP: usize = 10;

/// 正在看的是哪种格式。
static KIND: Mutex<String> = Mutex::new(String::new());
/// 刚写下的那一份。
static LAST: Mutex<Option<PathBuf>> = Mutex::new(None);

/// 换了文件。
pub fn viewing(path: &Path) {
    let kind = path.extension().unwrap_or_default().to_string_lossy();
    if let Ok(mut k) = KIND.lock() {
        *k = kind.to_lowercase();
    }
}

pub fn folder() -> Option<PathBuf> {
    Some(crate::settings::folder()?.join("crashes"))
}

/// 留着几份记录。
pub fn count() -> usize {
    folder().and_then(|d| kept(&d).ok()).map_or(0, |k| k.len())
}

/// 留着的记录，早的在前面。
fn kept(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut all: Vec<PathBuf> = std::fs::read_dir(dir)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let name = p.file_name().unwrap_or_default().to_string_lossy();
            name.starts_with("crash-") && name.ends_with(".txt")
        })
        .collect();
    all.sort();
    Ok(all)
}

/// 跑整个程序。没启动成、中途出错都要让用户知道。
pub fn guarded(run: impl FnOnce() -> Result<(), Box<dyn std::error::Error>>) -> ExitCode {
    match catch_unwind(AssertUnwindSafe(run)) {
        Ok(Ok(())) => return ExitCode::SUCCESS,
        Ok(Err(e)) if crate::anew::lost() => tell(&e.to_string()),
        Ok(Err(e)) => tell(&tf!("Ariadne 无法启动。\n\n{why}", why = e)),
        Err(_) if crate::anew::lost() && crate::anew::start() => return ExitCode::SUCCESS,
        Err(_) => tell(&closed()),
    }
    ExitCode::FAILURE
}

/// 界面准备好以前出的错，多半是显卡的事。
pub fn no_screen(why: impl std::fmt::Display) -> Box<dyn std::error::Error> {
    let advice = t!("请更新显卡驱动程序后重试。");
    format!("{why}\n\n{advice}").into()
}

fn closed() -> String {
    let sorry = t!("Ariadne 遇到问题，已停止运行。");
    let last = LAST.try_lock().ok().and_then(|l| l.clone());
    match last {
        Some(p) => {
            let place = p.display().to_string();
            let saved = tf!("崩溃记录已保存在本机：\n{place}", place = place);
            let next = t!("如需反馈，请打开“设置 → 关于 → 反馈问题”。");
            format!("{sorry}\n\n{saved}\n\n{next}")
        }
        None => sorry.to_owned(),
    }
}

/// 从现在起，出了意外就记下来。在界面的线程上叫。
pub fn watch() {
    let ui = std::thread::current().id();
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        before(info);
        if ends(info, ui) {
            record(&panicked(info));
            #[cfg(windows)]
            fault::nudge();
        }
    }));
    #[cfg(windows)]
    fault::watch();
}

/// 别的线程出错只丢掉那一件事，程序照常用，不记；收不了场的除外。显卡设备没了引出来的不算。
fn ends(info: &PanicHookInfo, ui: ThreadId) -> bool {
    if crate::anew::lost() {
        return false;
    }
    std::thread::current().id() == ui || message(info.payload()).contains("cannot unwind")
}

fn message(payload: &dyn Any) -> &str {
    let owned = payload.downcast_ref::<String>().map(String::as_str);
    let text = payload.downcast_ref::<&str>().copied();
    owned.or(text).unwrap_or("?")
}

fn panicked(info: &PanicHookInfo) -> String {
    let place = info.location().map(ToString::to_string);
    format!(
        "panic: {}\nat: {}\nthread: {}\n\n{}",
        message(info.payload()),
        place.unwrap_or_default(),
        std::thread::current().name().unwrap_or("?"),
        trace()
    )
}

/// 一路是谁叫谁的。正式的程序里没有函数名，只写在哪个文件的哪儿，照着调试信息能查出来；
/// 有名字的也写上。
fn trace() -> String {
    #[cfg(windows)]
    let mut s = fault::frames();
    #[cfg(not(windows))]
    let mut s = String::new();
    let named = std::backtrace::Backtrace::force_capture().to_string();
    if named.contains("ariadne::") {
        s += "\n";
        s += &named;
    }
    s
}

/// 同时出的好几个错，只记头一个。
fn record(what: &str) {
    static ONCE: AtomicBool = AtomicBool::new(false);
    if ONCE.swap(true, Ordering::Relaxed) {
        return;
    }
    let Some(dir) = folder() else { return };
    let now = SystemTime::now();
    let now = now.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    match write(&dir, now, what) {
        Ok(p) => {
            if let Ok(mut l) = LAST.try_lock() {
                *l = Some(p);
            }
        }
        Err(e) => eprintln!("无法保存崩溃记录：{e}"),
    }
}

fn write(dir: &Path, now: u64, what: &str) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let kind = KIND.try_lock().map(|k| k.clone()).unwrap_or_default();
    // 秒数排得出先后，也和系统的语言、时区无关。
    let path = dir.join(format!("crash-{now}.txt"));
    let (own, system) = (crate::update::named(), crate::update::system());
    let text = format!(
        "Ariadne {own}\nsystem: {system}\ntime: {now} (UTC, seconds since 1970)\nformat: {kind}\n\n{what}\n"
    );
    std::fs::write(&path, text)?;
    let all = kept(dir)?;
    for old in &all[..all.len().saturating_sub(KEEP)] {
        let _ = std::fs::remove_file(old);
    }
    Ok(path)
}

/// 自动检查时只写在命令行里，不弹窗口。
fn tell(text: &str) {
    eprintln!("{text}");
    #[cfg(all(windows, not(feature = "script")))]
    fault::show(text);
}

/// 解码器、显卡驱动这些不是 Rust 写的地方出的错。
#[cfg(windows)]
mod fault {
    use windows::Win32::Foundation::{EXCEPTION_STACK_OVERFLOW, HMODULE};
    use windows::Win32::System::Diagnostics::Debug::{
        EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS, RtlCaptureStackBackTrace,
        SetUnhandledExceptionFilter,
    };
    use windows::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
        GetModuleFileNameW, GetModuleHandleExW,
    };
    use windows::core::PCWSTR;

    #[allow(unsafe_code)]
    pub fn watch() {
        // SAFETY: `on_fault` 的写法照系统的要求，一直都在。
        unsafe { SetUnhandledExceptionFilter(Some(on_fault)) };
    }

    /// 出错以后窗口系统要收到下一条消息才会退出来。鼠标不动就没有消息，窗口一直僵在那儿，
    /// 所以自己给自己留一条空的。
    #[allow(unsafe_code)]
    pub fn nudge() {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::System::Threading::GetCurrentThreadId;
        use windows::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_NULL};
        // SAFETY: 没有参数，只返回一个数。
        let own = unsafe { GetCurrentThreadId() };
        // SAFETY: 给自己这个线程的一条空消息，不带指针。
        let _ = unsafe { PostThreadMessageW(own, WM_NULL, WPARAM(0), LPARAM(0)) };
    }

    #[allow(unsafe_code)]
    // SAFETY：只由系统来叫，给的指针在这期间有效。
    unsafe extern "system" fn on_fault(info: *const EXCEPTION_POINTERS) -> i32 {
        // SAFETY: 见上。
        let info = unsafe { &*info };
        // SAFETY: 它指着的那份记录也一样。
        let r = unsafe { &*info.ExceptionRecord };
        let (code, at) = (r.ExceptionCode, r.ExceptionAddress as usize);
        let thread = std::thread::current().name().unwrap_or("?").to_owned();
        // 栈用完了就没地方再去数调用了谁。
        let trace = if code == EXCEPTION_STACK_OVERFLOW {
            String::new()
        } else {
            super::trace()
        };
        let what = format!(
            "exception: {:#010x}\nat: {}\nthread: {thread}\n\n{trace}",
            code.0,
            place(at)
        );
        // 出错的线程不一定还能写文件、弹窗口，换一个来做。
        let t = specular_thread::spawn("ariadne-crash", move || {
            super::record(&what);
            super::tell(&super::closed());
        });
        let _ = t.join();
        EXCEPTION_CONTINUE_SEARCH
    }

    #[allow(unsafe_code)]
    pub fn frames() -> String {
        let mut at = [std::ptr::null_mut(); 62];
        // SAFETY: 只往 `at` 里写，长度由它自己定。
        let n = unsafe { RtlCaptureStackBackTrace(1, &mut at, None) };
        let all = &at[..usize::from(n)];
        let lines: Vec<_> = all.iter().map(|a| place(*a as usize)).collect();
        lines.join("\n") + "\n"
    }

    /// 地址落在哪个文件的哪儿；只写文件名，不写它在哪个文件夹。
    #[allow(unsafe_code)]
    fn place(at: usize) -> String {
        let mut module = HMODULE::default();
        let mut name = [0u16; 512];
        let how =
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
        // SAFETY: `at` 只当作地址去查，不去读。
        let found = unsafe { GetModuleHandleExW(how, PCWSTR(at as *const u16), &mut module) };
        let n = match found {
            // SAFETY: 模块还在；`name` 的长度一起给了出去。
            Ok(()) => unsafe { GetModuleFileNameW(Some(module), &mut name) as usize },
            Err(_) => 0,
        };
        let path = String::from_utf16_lossy(&name[..n.min(name.len())]);
        let file = path.rsplit('\\').next().unwrap_or_default();
        format!("{file}+{:#x}", at.wrapping_sub(module.0 as usize))
    }

    /// 这时没有自己的窗口可用，用系统的。
    #[cfg(not(feature = "script"))]
    #[allow(unsafe_code)]
    pub fn show(text: &str) {
        use windows::Win32::UI::WindowsAndMessaging::{
            MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MB_TOPMOST, MessageBoxW,
        };
        use windows::core::{HSTRING, w};
        // SAFETY: 两段文字在它返回以前都在；没有父窗口。
        unsafe {
            MessageBoxW(
                None,
                &HSTRING::from(text),
                w!("Ariadne"),
                MB_OK | MB_ICONERROR | MB_SETFOREGROUND | MB_TOPMOST,
            )
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_newest_records_stay() {
        let dir = std::env::temp_dir().join(format!("ariadne-crash-{}", std::process::id()));
        viewing(Path::new("私人的名字.MKV"));
        for i in 0..14 {
            write(&dir, 1_800_000_000 + i, "出错了").unwrap();
        }
        std::fs::write(dir.join("别的.txt"), "").unwrap();
        write(&dir, 1_800_000_020, "最后一次").unwrap();
        let mut all: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        all.sort();
        assert_eq!(all.len(), KEEP + 1);
        assert_eq!(all[0], "crash-1800000005.txt");
        let last = std::fs::read_to_string(dir.join("crash-1800000020.txt")).unwrap();
        assert!(last.contains("format: mkv") && last.contains("最后一次"));
        assert!(!last.contains("私人的名字"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_panic_says_what_it_was() {
        assert_eq!(message(&"一"), "一");
        assert_eq!(message(&String::from("二")), "二");
        assert_eq!(message(&3), "?");
    }
}
