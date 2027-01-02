//! 要问 Windows 的几件事：几个文件夹在哪里，快捷方式，磁盘还剩多少。

use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize, IPersistFile, STGM_READ,
};
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_LocalAppData, FOLDERID_Programs, FOLDERID_System,
    FOLDERID_UserProgramFiles, IShellLinkW, KF_FLAG_DEFAULT, SHCNE_ASSOCCHANGED, SHCNF_IDLIST,
    SHChangeNotify, SHGetKnownFolderPath, ShellLink,
};
use windows::core::{GUID, HSTRING, Interface};

fn known(id: &GUID) -> Option<PathBuf> {
    // SAFETY: 得到的字符串以零结尾，用完在下面还掉；没有成功就没有东西要还。
    let p = unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) }.ok()?;
    // SAFETY: 同上，还没有还掉。
    let path = OsString::from_wide(unsafe { p.as_wide() });
    // SAFETY: 上面那个函数给的，只在这里还一次。
    unsafe { CoTaskMemFree(Some(p.as_ptr().cast())) };
    Some(path.into())
}

/// “开始”菜单里这个用户自己的“程序”。
pub fn menu() -> Option<PathBuf> {
    known(&FOLDERID_Programs)
}

pub fn desktop() -> Option<PathBuf> {
    known(&FOLDERID_Desktop)
}

/// 只给这个用户用的程序装在哪里。
pub fn programs() -> Option<PathBuf> {
    known(&FOLDERID_UserProgramFiles)
}

pub fn local() -> Option<PathBuf> {
    known(&FOLDERID_LocalAppData)
}

/// 这台电脑少了什么，开不了 Ariadne。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lack {
    /// 处理器太旧：Ariadne 是按 x86-64-v3 编的（`.cargo/config.toml`）。
    Processor,
    /// Windows 的 N 版默认没有媒体功能，程序开头要加载的文件不在。
    Media,
}

pub fn lack() -> Option<Lack> {
    // 安装程序自己按最普通的处理器来编（`app/package.ps1`），在哪里都能说得出这句话。
    #[cfg(target_arch = "x86_64")]
    let fits = std::arch::is_x86_feature_detected!("avx2")
        && std::arch::is_x86_feature_detected!("bmi1")
        && std::arch::is_x86_feature_detected!("bmi2")
        && std::arch::is_x86_feature_detected!("f16c")
        && std::arch::is_x86_feature_detected!("fma")
        && std::arch::is_x86_feature_detected!("lzcnt")
        && std::arch::is_x86_feature_detected!("movbe");
    #[cfg(not(target_arch = "x86_64"))]
    let fits = true;
    let media = known(&FOLDERID_System).is_none_or(|d| d.join("mfplat.dll").is_file());
    match (fits, media) {
        (false, _) => Some(Lack::Processor),
        (true, false) => Some(Lack::Media),
        (true, true) => None,
    }
}

/// 这个用户在这个文件夹所在的磁盘上还能用多少字节。
pub fn room(at: &Path) -> Option<u64> {
    let at = at.ancestors().find(|p| p.is_dir())?;
    let mut free = 0;
    // SAFETY: 路径以零结尾，`free` 在调用期间一直在。
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(at), Some(&mut free), None, None) }.ok()?;
    Some(free)
}

/// 在这个线程上开着 COM 做一件事。
fn with_com<T>(f: impl FnOnce() -> windows::core::Result<T>) -> io::Result<T> {
    // SAFETY: 没有别的前提；成功了，下面关一次。
    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
    let r = f();
    if com {
        // SAFETY: 和上面成功的那一次成对，在同一个线程上；`f` 里用的都已经放掉了。
        unsafe { CoUninitialize() };
    }
    Ok(r?)
}

fn shell_link() -> windows::core::Result<IShellLinkW> {
    // SAFETY: 这个线程上的 COM 已经开着；类和接口是对得上的一对。
    unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }
}

/// 建一个快捷方式，已经有的换掉。
pub fn link(at: &Path, to: &Path, says: &str) -> io::Result<()> {
    with_com(|| {
        let l = shell_link()?;
        // SAFETY: 几个字符串都以零结尾，在调用期间一直在。
        unsafe { l.SetPath(&HSTRING::from(to)) }?;
        if let Some(d) = to.parent() {
            // SAFETY: 同上。
            unsafe { l.SetWorkingDirectory(&HSTRING::from(d)) }?;
        }
        // SAFETY: 同上。
        unsafe { l.SetDescription(&HSTRING::from(says)) }?;
        let file: IPersistFile = l.cast()?;
        // SAFETY: 同上。
        unsafe { file.Save(&HSTRING::from(at), true) }
    })
}

/// 快捷方式指着哪里；只读里面写着的，不去找挪走了的文件。
pub fn target(at: &Path) -> Option<PathBuf> {
    if !at.is_file() {
        return None;
    }
    let to = with_com(|| {
        let l = shell_link()?;
        let file: IPersistFile = l.cast()?;
        // SAFETY: 路径以零结尾，在调用期间一直在。
        unsafe { file.Load(&HSTRING::from(at), STGM_READ) }?;
        let mut path = [0u16; 1024];
        // SAFETY: 只往 `path` 里写，长度由它自己定；文件的属性不要。
        unsafe { l.GetPath(&mut path, std::ptr::null_mut(), 0) }?;
        let n = path.iter().position(|c| *c == 0).unwrap_or(path.len());
        Ok(PathBuf::from(OsString::from_wide(&path[..n])))
    });
    to.ok().filter(|p| p.is_absolute())
}

/// 告诉资源管理器“打开方式”变了，图标和菜单马上换。
pub fn told() {
    if cfg!(any(test, feature = "script")) {
        return;
    }
    // SAFETY: 这一种通知不带东西，两个指针都是空的。
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}
