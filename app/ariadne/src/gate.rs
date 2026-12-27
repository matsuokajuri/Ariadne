//! 刚启动的程序把文件交给已经在运行的那个。
//!
//! 在资源管理器里选中好几个文件再打开，系统是给每个文件各启动一个程序。它们得认出彼此是一起的：
//! 最先的那个留下来开窗口，别的把文件交给它就退出。设置里选了“使用现有窗口”，也是这样交过去的。
//!
//! 每个在运行的 Ariadne 都有一扇“门”：一个看不见的窗口，在自己的线程上收消息，所以主窗口还没画
//! 出来的时候也收得下。是不是一起打开的，看两个程序启动的时间隔了多久。

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

/// 启动时间隔得比这个短，就是一起打开的。单位和系统记的启动时间一样，一百纳秒。
const TOGETHER: u64 = 600 * 10_000;

/// 交过来要打开的文件。
#[derive(Debug, PartialEq, Eq)]
pub struct Handed {
    pub files: Vec<PathBuf>,
    /// 和前面交过来的（或者启动时要打开的）是一起的。
    pub more: bool,
}

struct Hall {
    /// 正在退出就不收了，让新启动的自己开窗口。
    open: bool,
    /// 上一个文件是几点启动的程序带来的；启动时没有带文件的是空的。
    last: Option<u64>,
    /// 收下了，等界面来取。
    got: Vec<Handed>,
}

static HALL: Mutex<Hall> = Mutex::new(Hall {
    open: true,
    last: None,
    got: Vec::new(),
});
static WAKE: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

fn hall() -> MutexGuard<'static, Hall> {
    HALL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 有文件交过来时怎么叫醒界面。
pub fn when_handed(wake: impl Fn() + Send + Sync + 'static) {
    let _ = WAKE.set(Box::new(wake));
    // 界面准备好以前就到了的。
    if !hall().got.is_empty() {
        call();
    }
}

fn call() {
    if let Some(wake) = WAKE.get() {
        wake();
    }
}

pub fn handed() -> Vec<Handed> {
    std::mem::take(&mut hall().got)
}

/// 窗口关了，不再收。
pub fn close() {
    hall().open = false;
}

/// 交过去的一次。
#[derive(Clone, Debug, PartialEq, Eq)]
struct Call {
    /// 这个程序是几点启动的。
    born: u64,
    /// 不是一起打开的也交（“使用现有窗口”）。
    any: bool,
    files: Vec<PathBuf>,
}

impl Hall {
    fn together(&self, c: &Call) -> bool {
        self.last.is_some_and(|l| l.abs_diff(c.born) <= TOGETHER)
    }

    /// 收不收。
    fn takes(&self, c: &Call) -> bool {
        self.open && (c.any || self.together(c))
    }

    fn take(&mut self, c: Call) -> bool {
        if !self.takes(&c) {
            return false;
        }
        let more = self.together(&c);
        self.last = Some(self.last.map_or(c.born, |l| l.max(c.born)));
        self.got.push(Handed {
            files: c.files,
            more,
        });
        true
    }
}

#[cfg(not(windows))]
pub fn pass(_files: &[PathBuf], _any: bool) -> bool {
    false
}

#[cfg(windows)]
pub use door::{main_window, pass};

#[cfg(windows)]
#[allow(unsafe_code)]
mod door {
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicIsize, Ordering};
    use std::sync::mpsc;
    use std::time::Duration;

    use windows::Win32::Foundation::{
        CloseHandle, FILETIME, HANDLE, HWND, LPARAM, LRESULT, WPARAM,
    };
    use windows::Win32::System::DataExchange::COPYDATASTRUCT;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Threading::{
        CreateMutexW, GetCurrentProcess, GetProcessTimes, ReleaseMutex, WaitForSingleObject,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, CreateWindowExW, DefWindowProcW, DispatchMessageW, FindWindowExW,
        FindWindowW, GetMessageW, GetWindowThreadProcessId, HWND_MESSAGE, IsIconic, MSG,
        RegisterClassW, SMTO_ABORTIFHUNG, SW_RESTORE, SendMessageTimeoutW, SetForegroundWindow,
        ShowWindow, WINDOW_EX_STYLE, WINDOW_STYLE, WM_COPYDATA, WM_NULL, WNDCLASSW,
    };
    use windows::core::{HSTRING, PCWSTR};

    use super::{Call, call, hall};
    use crate::frame;

    /// 主窗口的句柄；还没有就是 0。
    static MAIN: AtomicIsize = AtomicIsize::new(0);

    pub fn main_window(h: isize) {
        MAIN.store(h, Ordering::Relaxed);
    }

    /// 交过来的东西前面的记号，免得把别的程序发来的当成路径。
    const MARK: usize = 0x4172_6962;
    /// 最多收这么多字节；选中几万个文件也用不到。
    const MOST: usize = 8 << 20;

    /// 门叫什么名字。自动检查的不去打扰真的在用的；不是专门查这个的，彼此也不来往。
    fn name() -> Option<String> {
        #[cfg(feature = "script")]
        return std::env::var("ARIADNE_GATE")
            .ok()
            .map(|own| format!("AriadneScriptGate-{own}"));
        #[cfg(not(feature = "script"))]
        Some("AriadneGate".to_owned())
    }

    /// 把要打开的文件交给已经在运行的那个；交出去了就返回 `true`，这个程序不用再往下走。
    ///
    /// `any`：不是一起打开的也交。没有人收，就留下来，给后面的开门。
    pub fn pass(files: &[PathBuf], any: bool) -> bool {
        let Some(name) = name() else { return false };
        // 一个个来：两个同时启动的，都找不到对方，就会各开一个窗口。
        let _turn = Turn::wait(&name);
        let born = born();
        if !files.is_empty() {
            let files = files.iter().filter_map(|f| std::path::absolute(f).ok());
            let call = Call {
                born,
                any,
                files: files.collect(),
            };
            if knock(&name, &call) {
                return true;
            }
            hall().last = Some(born);
        }
        open(name);
        false
    }

    /// 轮到了；放下就轮到下一个。
    struct Turn(Option<HANDLE>);

    impl Turn {
        fn wait(name: &str) -> Turn {
            let name = HSTRING::from(format!(r"Local\{name}"));
            // SAFETY: 名字以零结尾，调用期间一直在；用默认的权限。
            let Ok(h) = (unsafe { CreateMutexW(None, false, &name) }) else {
                return Turn(None);
            };
            // 前一个出错退出了，系统会当作它让出来了；等太久就不等了，最多多开一个窗口。
            // SAFETY: 刚得到的句柄，还开着。
            unsafe { WaitForSingleObject(h, 5000) };
            Turn(Some(h))
        }
    }

    impl Drop for Turn {
        fn drop(&mut self) {
            if let Some(h) = self.0 {
                // SAFETY: `wait` 得到的句柄，只在这里用完关掉；没等到的话让不出来，也没有坏处。
                let _ = unsafe { ReleaseMutex(h) };
                // SAFETY: 同上。
                let _ = unsafe { CloseHandle(h) };
            }
        }
    }

    /// 这个程序是几点启动的。
    fn born() -> u64 {
        let mut t = [FILETIME::default(); 4];
        let [made, gone, kernel, user] = &mut t;
        // SAFETY: 没有别的前提；得到的只是一个记号，不用关。
        let own = unsafe { GetCurrentProcess() };
        // SAFETY: 四个时间都写在自己的地方。
        let _ = unsafe { GetProcessTimes(own, made, gone, kernel, user) };
        u64::from(t[0].dwHighDateTime) << 32 | u64::from(t[0].dwLowDateTime)
    }

    fn owner(h: HWND) -> u32 {
        let mut pid = 0;
        // SAFETY: 只往 `pid` 里写；窗口刚好没了就写不成，还是 0。
        unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
        pid
    }

    /// 所有的门和各是哪个程序的，窗口在最前面的那个先问。
    fn doors(name: &str) -> Vec<(HWND, u32)> {
        let name = HSTRING::from(name);
        let mut all = Vec::new();
        let mut last = None;
        // SAFETY: 名字以零结尾，调用期间一直在；找不到就是出错，循环结束。
        while let Ok(h) = unsafe { FindWindowExW(Some(HWND_MESSAGE), last, &name, PCWSTR::null()) }
        {
            all.push((h, owner(h)));
            last = Some(h);
        }
        let class = HSTRING::from(frame::CLASS);
        // SAFETY: 同上。
        let top = unsafe { FindWindowW(&class, PCWSTR::null()) };
        let top = top.map_or(0, owner);
        all.sort_by_key(|(_, pid)| *pid != top);
        all
    }

    /// 挨个问，有一个收下了就好。
    fn knock(name: &str, call: &Call) -> bool {
        let data = pack(call);
        let let_front = |pid| {
            // 刚被双击的是这个程序，只有它能把“到前面来”的权利让给那一个。
            // SAFETY: 只传一个数。
            let _ = unsafe { AllowSetForegroundWindow(pid) };
        };
        for (h, pid) in doors(name) {
            if call.any {
                let_front(pid);
            }
            if send(h, &data) {
                let_front(pid);
                return true;
            }
        }
        false
    }

    fn send(h: HWND, bytes: &[u8]) -> bool {
        let data = COPYDATASTRUCT {
            dwData: MARK,
            cbData: bytes.len() as u32,
            lpData: bytes.as_ptr() as *mut _,
        };
        let mut said = 0;
        // SAFETY: `data` 和它指着的字节在对方答复以前一直在；系统把它们抄一份给那边，不会改。
        let sent = unsafe {
            SendMessageTimeoutW(
                h,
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

    pub(super) fn pack(c: &Call) -> Vec<u8> {
        let mut out = c.born.to_le_bytes().to_vec();
        out.push(u8::from(c.any));
        for f in &c.files {
            out.extend(f.as_os_str().encode_wide().flat_map(u16::to_le_bytes));
            out.extend([0, 0]);
        }
        out
    }

    pub(super) fn unpack(b: &[u8]) -> Option<Call> {
        let (born, rest) = b.split_first_chunk::<8>()?;
        let (any, rest) = rest.split_first()?;
        let text: Vec<u16> = rest
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let files: Vec<PathBuf> = text
            .split(|c| *c == 0)
            .filter(|f| !f.is_empty())
            .map(|f| OsString::from_wide(f).into())
            .collect();
        (!files.is_empty()).then_some(Call {
            born: u64::from_le_bytes(*born),
            any: *any == 1,
            files,
        })
    }

    /// 开门，直到程序退出。
    fn open(name: String) {
        let (tx, rx) = mpsc::channel();
        specular_thread::spawn("ariadne-gate", move || {
            let class = HSTRING::from(name);
            // SAFETY: 问的是程序自己，一直在。
            let own = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
            let kind = WNDCLASSW {
                lpfnWndProc: Some(answer),
                hInstance: own.into(),
                lpszClassName: PCWSTR(class.as_ptr()),
                ..Default::default()
            };
            // SAFETY: 名字以零结尾，和 `kind` 一起在调用期间一直在；`answer` 是这个程序里的函数。
            unsafe { RegisterClassW(&kind) };
            // SAFETY: 名字刚登记过；挂在 `HWND_MESSAGE` 下的窗口只收消息，屏幕上没有它。
            let made = unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    &class,
                    PCWSTR::null(),
                    WINDOW_STYLE(0),
                    0,
                    0,
                    0,
                    0,
                    Some(HWND_MESSAGE),
                    None,
                    Some(own.into()),
                    None,
                )
            };
            let _ = tx.send(());
            if made.is_err() {
                return;
            }
            let mut m = MSG::default();
            // SAFETY: `m` 一直在；只收这个线程自己的消息，收到什么就交给上面的窗口。
            while unsafe { GetMessageW(&mut m, None, 0, 0) }.0 > 0 {
                // SAFETY: 同上。
                unsafe { DispatchMessageW(&m) };
            }
        });
        // 开好了才让下一个来问。
        let _ = rx.recv_timeout(Duration::from_secs(1));
    }

    unsafe extern "system" fn answer(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        if msg == WM_COPYDATA {
            // SAFETY: 这条消息的参数总是指着一个 COPYDATASTRUCT，系统保证处理完以前都能读。
            let data = unsafe { (l.0 as *const COPYDATASTRUCT).as_ref() };
            return LRESULT(isize::from(data.is_some_and(receive)));
        }
        // SAFETY: 别的消息照系统平常的办法处理。
        unsafe { DefWindowProcW(h, msg, w, l) }
    }

    fn receive(d: &COPYDATASTRUCT) -> bool {
        let n = d.cbData as usize;
        if d.dwData != MARK || n == 0 || n > MOST || d.lpData.is_null() {
            return false;
        }
        // SAFETY: 系统抄过来的正好有 `cbData` 个字节，处理完以前一直在。
        let bytes = unsafe { std::slice::from_raw_parts(d.lpData.cast::<u8>(), n) };
        let Some(c) = unpack(bytes) else { return false };
        let more = hall().together(&c);
        if !hall().takes(&c) || !(more || lively()) || !hall().take(c) {
            return false;
        }
        call();
        if !more {
            bring_front();
        }
        true
    }

    /// 主窗口还应不应声；卡住了的，收下了也打不开。
    fn lively() -> bool {
        let main = HWND(MAIN.load(Ordering::Relaxed) as *mut _);
        if main.is_invalid() {
            return true;
        }
        // SAFETY: 句柄只当号码用，这条消息什么也不做；窗口没了就是出错。
        let r = unsafe {
            SendMessageTimeoutW(
                main,
                WM_NULL,
                WPARAM(0),
                LPARAM(0),
                SMTO_ABORTIFHUNG,
                1500,
                None,
            )
        };
        r.0 != 0
    }

    fn bring_front() {
        let main = HWND(MAIN.load(Ordering::Relaxed) as *mut _);
        #[cfg(feature = "script")]
        if frame::quiet() {
            return;
        }
        if main.is_invalid() {
            return;
        }
        // SAFETY: 只问一句它是不是最小化了；窗口没了就是“不是”。
        if unsafe { IsIconic(main) }.as_bool() {
            // SAFETY: 同上，只动它的显示状态。
            let _ = unsafe { ShowWindow(main, SW_RESTORE) };
        }
        // SAFETY: 同上。
        let _ = unsafe { SetForegroundWindow(main) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 10_000;

    fn hall(last: Option<u64>) -> Hall {
        Hall {
            open: true,
            last: last.map(|t| t * MS),
            got: Vec::new(),
        }
    }

    fn call(born: u64, any: bool, name: &str) -> Call {
        Call {
            born: born * MS,
            any,
            files: vec![name.into()],
        }
    }

    #[test]
    fn files_opened_together_share_a_window() {
        let mut h = hall(Some(10_000));
        // 一个接一个，后来的都算这一次的，隔得再久也行，只要中间没有断。
        for (n, t) in [10_050, 10_400, 10_900, 11_450].into_iter().enumerate() {
            assert!(h.take(call(t, false, &n.to_string())), "{t}");
        }
        assert!(h.got.iter().all(|g| g.more));
        // 先启动的后来才轮到。
        assert!(h.take(call(11_300, false, "x")));
        // 过了一会儿再打开的，自己开窗口。
        assert!(!h.take(call(12_100, false, "y")));
        assert_eq!(h.got.len(), 5);
    }

    #[test]
    fn an_open_window_takes_everything_when_asked_to() {
        // 启动时没有带文件的，不和谁一起。
        let mut h = hall(None);
        assert!(!h.take(call(10_000, false, "a")));
        assert!(h.take(call(20_000, true, "a")));
        assert!(h.take(call(20_100, true, "b")));
        assert!(h.take(call(30_000, true, "c")));
        let more: Vec<bool> = h.got.iter().map(|g| g.more).collect();
        assert_eq!(more, [false, true, false]);
        // 正在退出。
        h.open = false;
        assert!(!h.take(call(30_100, true, "d")));
    }

    #[cfg(windows)]
    #[test]
    fn calls_survive_the_trip() {
        let c = Call {
            born: 134_567_890_123_456_789,
            any: true,
            files: vec![r"C:\图 片\a b.png".into(), r"\\nas\share\é.mp3".into()],
        };
        assert_eq!(door::unpack(&door::pack(&c)), Some(c.clone()));
        // 别的程序发来的乱七八糟的。
        for b in [&[][..], &[0; 8], &[0; 9], &[1; 9], &[0; 13]] {
            assert_eq!(door::unpack(b), None);
        }
        let odd = [&door::pack(&c)[..], &[65]].concat();
        assert_eq!(door::unpack(&odd), Some(c));
    }
}
