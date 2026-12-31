//! 在一张单独的、看不见的桌面上启动程序。
//!
//! Edge 在后台排版时没有界面，但在 Windows 11 上，它开的每一页仍会让资源管理器建一个隐藏窗口
//! （`Windows.Internal.Shell.TabProxyWindow`，切换窗口时用来显示标签页），Edge 退出后也不收回。
//! 攒到两千个，资源管理器就一直占着一个核，拖动窗口都会卡。资源管理器只管它自己那张桌面，
//! 启动在别的桌面上就不会有。

use std::ffi::{OsStr, OsString, c_void};
use std::fs::File;
use std::io::{Error, Result};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::ExitStatusExt;
use std::path::Path;
use std::process::{Child, ExitStatus};
use std::sync::OnceLock;

use windows::Win32::Foundation::{
    GENERIC_ALL, HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::System::StationsAndDesktops::{CreateDesktopW, DESKTOP_CONTROL_FLAGS};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, InitializeProcThreadAttributeList,
    LPPROC_THREAD_ATTRIBUTE_LIST, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
    PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY, PROCESS_INFORMATION, STARTF_USESTDHANDLES,
    STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
};
use windows::core::{PCWSTR, PWSTR};

/// 借来帮忙的进程。
pub enum Guest {
    /// 平常启动的。
    Child(Child),
    /// 启动在另一张桌面上的。
    Aside(OwnedHandle),
}

impl Guest {
    /// 结束了没有；没结束就是 `None`。
    #[allow(unsafe_code)]
    pub fn try_wait(&mut self) -> Result<Option<ExitStatus>> {
        let h = match self {
            Guest::Child(c) => return c.try_wait(),
            Guest::Aside(h) => HANDLE(h.as_raw_handle()),
        };
        // SAFETY: 句柄归 `self` 所有，还开着；只看一眼，不等。
        match unsafe { WaitForSingleObject(h, 0) } {
            WAIT_OBJECT_0 => {}
            WAIT_TIMEOUT => return Ok(None),
            _ => return Err(Error::last_os_error()),
        }
        let mut code = 0;
        // SAFETY: 同一个句柄，结果写进 `code`。
        unsafe { GetExitCodeProcess(h, &raw mut code) }?;
        Ok(Some(ExitStatus::from_raw(code)))
    }

    #[allow(unsafe_code)]
    pub fn kill(&mut self) -> Result<()> {
        match self {
            Guest::Child(c) => c.kill(),
            Guest::Aside(h) => {
                let h = HANDLE(h.as_raw_handle());
                // SAFETY: 句柄归 `self` 所有，是自己启动的那个进程。
                unsafe { TerminateProcess(h, 1) }.map_err(Error::other)
            }
        }
    }
}

impl AsRawHandle for Guest {
    fn as_raw_handle(&self) -> std::os::windows::io::RawHandle {
        match self {
            Guest::Child(c) => c.as_raw_handle(),
            Guest::Aside(h) => h.as_raw_handle(),
        }
    }
}

/// 启动 `exe`：不要命令行窗口，标准输入输出都是空的，只把 `pipes` 传给它。
/// `env` 是另外要改的环境变量。
#[allow(unsafe_code)]
pub fn start(
    exe: &Path,
    args: &[OsString],
    env: &[(&str, &OsStr)],
    pipes: &[&dyn AsRawHandle],
) -> Result<Guest> {
    let null = File::options().read(true).write(true).open("NUL")?;
    let null_handle = HANDLE(null.as_raw_handle());
    let mut down: Vec<HANDLE> = pipes.iter().map(|p| HANDLE(p.as_raw_handle())).collect();
    down.push(null_handle);
    for h in &down {
        // SAFETY: 句柄都来自活着的管道和文件，只改“能否继承”的标志。
        unsafe { SetHandleInformation(*h, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT) }?;
    }
    let only = Only::new(&down)?;

    let mut how = STARTUPINFOEXW::default();
    how.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    how.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    how.StartupInfo.hStdInput = null_handle;
    how.StartupInfo.hStdOutput = null_handle;
    how.StartupInfo.hStdError = null_handle;
    how.lpAttributeList = only.list();
    // 建不了桌面的话还是照平常的启动：多一个残留的窗口，好过打不开文件。
    let mut desk = desktop().map(<[u16]>::to_vec);
    if let Some(d) = &mut desk {
        how.StartupInfo.lpDesktop = PWSTR(d.as_mut_ptr());
    }
    let exe_wide = wide(exe.as_os_str());
    let mut line = line(exe, args);
    let env = surroundings(env);
    let mut made = PROCESS_INFORMATION::default();
    // SAFETY: 几段文字都以 0 结尾（环境变量是两个 0），和 `how`、`only`、`down` 一样活到调用结束；
    // `line` 可以改写；标志和环境变量的编码、`how` 的大小相符；结果写进 `made`。
    unsafe {
        CreateProcessW(
            PCWSTR(exe_wide.as_ptr()),
            Some(PWSTR(line.as_mut_ptr())),
            None,
            None,
            true,
            CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT | EXTENDED_STARTUPINFO_PRESENT,
            Some(env.as_ptr().cast::<c_void>()),
            PCWSTR::null(),
            &raw const how.StartupInfo,
            &raw mut made,
        )
    }?;
    // SAFETY: 新句柄只归这里所有，收一次；用不着它，马上就关。
    drop(unsafe { OwnedHandle::from_raw_handle(made.hThread.0) });
    // SAFETY: 同上，收一次。
    let process = unsafe { OwnedHandle::from_raw_handle(made.hProcess.0) };
    Ok(Guest::Aside(process))
}

/// 那张桌面的名字（以 0 结尾）。整个程序共用一张，程序退出时系统收回。
#[allow(unsafe_code)]
fn desktop() -> Option<&'static [u16]> {
    static NAME: OnceLock<Option<Vec<u16>>> = OnceLock::new();
    NAME.get_or_init(|| {
        let name = wide(format!("ariadne-{}", std::process::id()).as_ref());
        // SAFETY: 名字以 0 结尾，活到调用结束；其余都是默认。句柄故意不关：关了桌面就没了。
        unsafe {
            CreateDesktopW(
                PCWSTR(name.as_ptr()),
                PCWSTR::null(),
                None,
                DESKTOP_CONTROL_FLAGS(0),
                GENERIC_ALL.0,
                None,
            )
        }
        .ok()
        .map(|_| name)
    })
    .as_deref()
}

/// 只许载入微软签名的组件（`PROCESS_CREATION_MITIGATION_POLICY_BLOCK_NON_MICROSOFT_BINARIES_ALWAYS_ON`）。
///
/// 新桌面上没有管输入法的程序，Edge 的主线程会自己把用户装的输入法载入一遍，每次白等近一秒；
/// 排版用不到它。这条只管新进程自己，不传给它启动的进程，显卡驱动照样能用。
static SIGNED: u64 = 1 << 44;

/// 只让新进程继承这几个句柄：同时启动的别的程序的管道不会混进去。再加上 [`SIGNED`]。
struct Only {
    room: Vec<usize>,
}

impl Only {
    #[allow(unsafe_code)]
    fn new(handles: &[HANDLE]) -> Result<Only> {
        let mut size = 0;
        // SAFETY: 没给地方，只问要多大；这样问总是报“地方不够”。
        let _ = unsafe { InitializeProcThreadAttributeList(None, 2, None, &raw mut size) };
        let mut room = vec![0_usize; size.div_ceil(size_of::<usize>()).max(1)];
        let list = LPPROC_THREAD_ATTRIBUTE_LIST(room.as_mut_ptr().cast());
        // SAFETY: `room` 至少有系统要的 `size` 个字节，按指针对齐。
        unsafe { InitializeProcThreadAttributeList(Some(list), 2, None, &raw mut size) }?;
        let only = Only { room };
        // SAFETY: 列表刚初始化好，放得下两项，这是第一项；`handles` 由调用者留到进程启动之后。
        unsafe {
            UpdateProcThreadAttribute(
                only.list(),
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                Some(handles.as_ptr().cast()),
                size_of_val(handles),
                None,
                None,
            )
        }?;
        // SAFETY: 第二项；`SIGNED` 一直都在。
        let kept = unsafe {
            UpdateProcThreadAttribute(
                only.list(),
                0,
                PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY as usize,
                Some((&raw const SIGNED).cast()),
                size_of_val(&SIGNED),
                None,
                None,
            )
        };
        // 不成也只是启动慢一些。
        drop(kept);
        Ok(only)
    }

    fn list(&self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        LPPROC_THREAD_ATTRIBUTE_LIST(self.room.as_ptr().cast_mut().cast())
    }
}

impl Drop for Only {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        // SAFETY: 只有初始化成功的才会成为 `Only`，这里收一次。
        unsafe { DeleteProcThreadAttributeList(self.list()) }
    }
}

fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain([0]).collect()
}

/// 拼成一条命令，空格和引号照 Windows 程序拆命令的规矩写。
fn line(exe: &Path, args: &[OsString]) -> Vec<u16> {
    let mut out = Vec::new();
    for a in std::iter::once(exe.as_os_str()).chain(args.iter().map(OsString::as_os_str)) {
        if !out.is_empty() {
            out.push(u16::from(b' '));
        }
        quote(a, &mut out);
    }
    out.push(0);
    out
}

fn quote(a: &OsStr, out: &mut Vec<u16>) {
    let (mark, slash) = (u16::from(b'"'), u16::from(b'\\'));
    let a: Vec<u16> = a.encode_wide().collect();
    if !a.is_empty() && !a.iter().any(|c| [0x20, 0x09, 0x0a, 0x0b, mark].contains(c)) {
        out.extend(a);
        return;
    }
    out.push(mark);
    // 紧挨着引号的反斜杠要写两遍，别处的照原样。
    let mut run = 0;
    for c in a {
        if c == mark {
            out.extend(std::iter::repeat_n(slash, run + 1));
        }
        run = if c == slash { run + 1 } else { 0 };
        out.push(c);
    }
    out.extend(std::iter::repeat_n(slash, run));
    out.push(mark);
}

/// 自己的环境变量，换掉其中几个：一项一个 0，最后再一个 0。
fn surroundings(change: &[(&str, &OsStr)]) -> Vec<u16> {
    let mut all: Vec<(OsString, OsString)> = std::env::vars_os()
        .filter(|(k, _)| !change.iter().any(|(n, _)| k.eq_ignore_ascii_case(n)))
        .chain(change.iter().map(|&(n, v)| (n.into(), v.to_owned())))
        .collect();
    all.sort_by_key(|(k, _)| k.to_ascii_uppercase());
    let mut out = Vec::new();
    for (k, v) in all {
        out.extend(k.encode_wide());
        out.push(u16::from(b'='));
        out.extend(v.encode_wide());
        out.push(0);
    }
    out.push(0);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn text(w: &[u16]) -> String {
        String::from_utf16(w).unwrap()
    }

    #[test]
    fn arguments_survive_spaces_quotes_and_slashes() {
        let args = [
            "--a=b",
            "--rules=MAP * ~X",
            "",
            r"C:\a b\",
            r#"say "hi\""#,
            r"C:\c\",
        ];
        let args: Vec<OsString> = args.iter().map(OsString::from).collect();
        let line = text(&line(Path::new(r"C:\Program Files\x.exe"), &args));
        let want = r#""C:\Program Files\x.exe" --a=b "--rules=MAP * ~X" "" "C:\a b\\" "say \"hi\\\"" C:\c\"#;
        assert_eq!(line, format!("{want}\0"));
    }

    #[test]
    fn helpers_start_with_their_own_environment_and_can_be_stopped() {
        let dir = crate::scratch::Scratch::new().unwrap();
        let cmd = std::env::var_os("ComSpec").unwrap();
        let run = |args: &[&str]| {
            let args: Vec<OsString> = args.iter().map(OsString::from).collect();
            start(
                Path::new(&cmd),
                &args,
                &[("TEMP", dir.dir.as_os_str())],
                &[],
            )
            .unwrap()
        };
        let end = |g: &mut Guest| {
            let from = Instant::now();
            loop {
                if let Some(s) = g.try_wait().unwrap() {
                    return s.code();
                }
                assert!(from.elapsed() < Duration::from_secs(20));
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        let mut g = run(&["/d", "/c", "echo", "on>%TEMP%\\seen.txt&exit", "7"]);
        assert_eq!(end(&mut g), Some(7));
        assert!(dir.dir.join("seen.txt").is_file());
        // 等着按键的，标准输入是空的也马上过去，所以用等时间的。
        let mut g = run(&["/d", "/c", "ping", "-n", "30", "127.0.0.1"]);
        assert!(g.try_wait().unwrap().is_none());
        g.kill().unwrap();
        assert_eq!(end(&mut g), Some(1));
    }
}
