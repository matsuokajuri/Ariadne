//! 和资源管理器一致的几件事：文件名怎么排、隐藏的显不显示、快捷方式指着哪里、文件在不在本机。

use std::cmp::Ordering;
use std::path::{Path, PathBuf};

/// 排先后用的，由名字算出来。先算好再比，排几万个文件也不慢。
#[derive(PartialEq, Eq)]
pub struct Place {
    key: Vec<u8>,
    name: String,
}

impl Place {
    pub fn of(name: &str) -> Place {
        Place {
            key: system::key(name),
            name: name.to_owned(),
        }
    }
}

impl Ord for Place {
    fn cmp(&self, other: &Self) -> Ordering {
        let order = if self.key.is_empty() || other.key.is_empty() {
            crate::files::by_digits(&self.name, &other.name)
        } else {
            self.key.cmp(&other.key)
        };
        order.then_with(|| self.name.cmp(&other.name))
    }
}

impl PartialOrd for Place {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// 资源管理器里隐藏的文件是不是也显示着。
pub fn shows_hidden() -> bool {
    let at = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
    system::number(at, "Hidden") == Some(1)
}

/// 快捷方式换成它指着的；不是快捷方式、指着的不是文件，原样还回去。
pub fn target(p: PathBuf) -> PathBuf {
    let link = p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk"));
    let to = link.then(|| system::target(&p)).flatten();
    to.filter(|t| t.is_absolute()).unwrap_or(p)
}

/// 内容还在网盘上，一读就要整个下载下来。只有正看着的值得等，旁边的不去读。
#[cfg(windows)]
pub fn is_away(p: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    /// 离线；一打开就取回来；一读就取回来。
    const AWAY: u32 = 0x1000 | 0x4_0000 | 0x40_0000;
    std::fs::metadata(p).is_ok_and(|m| m.file_attributes() & AWAY != 0)
}

#[cfg(not(windows))]
pub fn is_away(_: &Path) -> bool {
    false
}

/// 当前用户的注册表里的一个数。
pub fn number(at: &str, name: &str) -> Option<u32> {
    system::number(at, name)
}

#[cfg(not(windows))]
mod system {
    use super::*;

    pub fn key(_: &str) -> Vec<u8> {
        Vec::new()
    }

    pub fn number(_: &str, _: &str) -> Option<u32> {
        None
    }

    pub fn target(_: &Path) -> Option<PathBuf> {
        None
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod system {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;

    use windows::Win32::Foundation::LPARAM;
    use windows::Win32::Globalization::{
        LCMAP_SORTKEY, LCMapStringEx, NORM_IGNORECASE, SORT_DIGITSASNUMBERS,
    };
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize, IPersistFile, STGM_READ,
    };
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    use windows::core::{HSTRING, Interface, PCWSTR};

    use super::*;

    /// 资源管理器排名字的办法（`StrCmpLogicalW`）：照系统的语言，数字按大小比。
    /// 得到的几个字节直接比先后就行；算不出来是空的。
    pub fn key(name: &str) -> Vec<u8> {
        let text: Vec<u16> = name.encode_utf16().collect();
        if text.is_empty() {
            return Vec::new();
        }
        let how = LCMAP_SORTKEY | SORT_DIGITSASNUMBERS.0 | NORM_IGNORECASE.0;
        let ask = |to: Option<&mut [u16]>| {
            // SAFETY: 名字和装结果的地方都连长度一起给。要的是排序用的字节，写进去的个数
            // 不超过这个长度，而每一格有两个字节，写不出去。
            let n = unsafe { LCMapStringEx(PCWSTR::null(), how, &text, to, None, None, LPARAM(0)) };
            usize::try_from(n).unwrap_or(0)
        };
        let mut out = vec![0u16; ask(None)];
        if out.is_empty() {
            return Vec::new();
        }
        let n = ask(Some(&mut out));
        let mut bytes: Vec<u8> = out.into_iter().flat_map(u16::to_ne_bytes).collect();
        bytes.truncate(n);
        bytes
    }

    pub fn number(at: &str, name: &str) -> Option<u32> {
        let (mut value, mut size) = (0u32, size_of::<u32>() as u32);
        // SAFETY: 两个名字都以零结尾；只要四个字节的数，写进 `value`，`size` 说的就是它的大小。
        let r = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                &HSTRING::from(at),
                &HSTRING::from(name),
                RRF_RT_REG_DWORD,
                None,
                Some((&raw mut value).cast()),
                Some(&raw mut size),
            )
        };
        r.is_ok().then_some(value)
    }

    pub fn target(link: &Path) -> Option<PathBuf> {
        // SAFETY: 没有别的前提；成功了，下面关一次。
        let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
        let to = read(link);
        if com {
            // SAFETY: 和上面成功的那一次成对，在同一个线程上；`read` 里用的都已经放掉了。
            unsafe { CoUninitialize() };
        }
        to.ok().filter(|p| !p.as_os_str().is_empty())
    }

    /// 只读快捷方式里写着的，不去找挪走了的文件。
    fn read(link: &Path) -> windows::core::Result<PathBuf> {
        // SAFETY: 这个线程上的 COM 已经开着；类和接口是对得上的一对。
        let shell: IShellLinkW =
            unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }?;
        let file: IPersistFile = shell.cast()?;
        // SAFETY: 路径以零结尾，在调用期间一直在。
        unsafe { file.Load(&HSTRING::from(link), STGM_READ) }?;
        let mut path = [0u16; 1024];
        // SAFETY: 只往 `path` 里写，长度由它自己定；文件的属性不要。
        unsafe { shell.GetPath(&mut path, std::ptr::null_mut(), 0) }?;
        let n = path.iter().position(|c| *c == 0).unwrap_or(path.len());
        Ok(PathBuf::from(OsString::from_wide(&path[..n])))
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// 和资源管理器用的那个函数排得一样。
    #[test]
    #[allow(unsafe_code)]
    fn names_go_like_in_explorer() {
        use windows::Win32::UI::Shell::StrCmpLogicalW;
        use windows::core::HSTRING;
        let names = [
            "第1集.mkv",
            "第2集.mkv",
            "第10集.mkv",
            "阿.png",
            "波.png",
            "一.png",
            "二.png",
            "三.png",
            "a-b.png",
            "ab.png",
            "a b.png",
            "a_b.png",
            "aB.png",
            "a1.png",
            "a01.png",
            "a2.png",
            "a10.png",
            "(1).png",
            "1.png",
            "01.png",
            "10.png",
            "2.png",
            "_a.png",
            "é.png",
            "e.png",
            "f.png",
            "あ.png",
            "ア.png",
            "い.png",
            "x-1.png",
            "x-10.png",
            "x-2.png",
            "v1.10.txt",
            "v1.2.txt",
            "it's.png",
            "its.png",
            "文件 (2).png",
            "文件 (10).png",
            "文件.png",
            "a",
            "a.b.png",
            "日本.txt",
            "中文.txt",
        ];
        for a in names {
            for b in names {
                // SAFETY: 两个名字都以零结尾，在调用期间一直在。
                let there = unsafe { StrCmpLogicalW(&HSTRING::from(a), &HSTRING::from(b)) };
                let here = Place::of(a).cmp(&Place::of(b));
                // 它分不出先后的，这里照字面排，每次都一样。
                if there != 0 {
                    assert_eq!(here, there.cmp(&0), "{a} {b}");
                }
            }
        }
    }

    #[test]
    fn a_file_left_in_the_cloud() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = std::env::temp_dir().join(format!("ariadne-away-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (n, attributes) in [("在.mp3", 0x80), ("不在.mp3", 0x1000)] {
            let mut o = std::fs::OpenOptions::new();
            o.write(true).create(true).attributes(attributes);
            o.open(dir.join(n)).unwrap();
        }
        assert!(!is_away(&dir.join("在.mp3")) && is_away(&dir.join("不在.mp3")));
        assert!(!is_away(&dir.join("没有.mp3")));
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 自己做一个快捷方式，读出来的是它指着的文件。
    #[test]
    #[allow(unsafe_code)]
    fn a_shortcut_leads_to_its_file() {
        use windows::Win32::System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
            CoUninitialize, IPersistFile,
        };
        use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
        use windows::core::{HSTRING, Interface};
        let dir = std::env::temp_dir().join(format!("ariadne-link-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (file, link) = (dir.join("歌 1.mp3"), dir.join("歌.LNK"));
        std::fs::write(&file, "x").unwrap();
        // SAFETY: 和最后的 `CoUninitialize` 成对。
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
            .ok()
            .unwrap();
        // SAFETY: 这个线程刚初始化过 COM。
        let l: IShellLinkW =
            unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }.unwrap();
        // SAFETY: 路径以零结尾，在调用期间一直在。
        unsafe { l.SetPath(&HSTRING::from(&*file)) }.unwrap();
        let p: IPersistFile = l.cast().unwrap();
        // SAFETY: 同上。
        unsafe { p.Save(&HSTRING::from(&*link), true) }.unwrap();
        drop((l, p));
        // SAFETY: 和上面的初始化成对，用过的都放掉了。
        unsafe { CoUninitialize() };
        // 临时文件夹给的可能是短名，读出来的是长名，比的是不是同一个文件。
        let whole = |p: PathBuf| p.canonicalize().unwrap();
        assert_eq!(whole(target(link)), whole(file.clone()));
        assert_eq!(target(file.clone()), file);
        // 坏的快捷方式原样还回来。
        let bad = dir.join("坏.lnk");
        std::fs::write(&bad, "不是快捷方式").unwrap();
        assert_eq!(target(bad.clone()), bad);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
