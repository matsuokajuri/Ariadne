//! 用得到的几样注册表操作。安装程序（`app/ariadne-setup`）用的也是这个文件。

use std::io;

use windows::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, WIN32_ERROR,
};
use windows::Win32::System::Registry as reg;
use windows::core::{HSTRING, PWSTR};

pub struct Key(reg::HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        if self.0 != reg::HKEY_CURRENT_USER {
            // SAFETY: 这个句柄是打开时得到的，只在这里关一次。
            let _ = unsafe { reg::RegCloseKey(self.0) };
        }
    }
}

fn check(e: WIN32_ERROR) -> io::Result<()> {
    match e {
        ERROR_SUCCESS => Ok(()),
        e => Err(io::Error::from_raw_os_error(e.0 as i32)),
    }
}

/// 本来就没有的，删它也算删成了。
fn gone(e: WIN32_ERROR) -> io::Result<()> {
    if e == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    check(e)
}

fn wide(s: &str) -> impl Iterator<Item = u8> {
    s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes)
}

impl Key {
    #[cfg(not(any(test, feature = "script")))]
    pub fn user() -> Key {
        Key(reg::HKEY_CURRENT_USER)
    }

    /// 存在文件里的一份，只有打开它的程序看得见。
    #[cfg(any(test, feature = "script"))]
    pub fn file(p: &std::path::Path) -> io::Result<Key> {
        let p = HSTRING::from(std::path::absolute(p)?.as_path());
        let mut k = reg::HKEY::default();
        // SAFETY: 路径以零结尾；`k` 在调用期间一直在。
        check(unsafe { reg::RegLoadAppKeyW(&p, &mut k, reg::KEY_ALL_ACCESS.0, 0, None) })?;
        Ok(Key(k))
    }

    /// 没有这个键是 `None`。
    pub fn open(&self, at: &str) -> io::Result<Option<Key>> {
        let mut k = reg::HKEY::default();
        let how = reg::KEY_READ | reg::KEY_WRITE;
        let at = HSTRING::from(at);
        // SAFETY: 句柄还开着，名字以零结尾，`k` 在调用期间一直在。
        match unsafe { reg::RegOpenKeyExW(self.0, &at, None, how, &mut k) } {
            ERROR_FILE_NOT_FOUND => Ok(None),
            e => check(e).map(|()| Some(Key(k))),
        }
    }

    /// 打开，没有就建一个。
    pub fn make(&self, at: &str) -> io::Result<Key> {
        let mut k = reg::HKEY::default();
        let how = reg::KEY_READ | reg::KEY_WRITE;
        let at = HSTRING::from(at);
        // SAFETY: 句柄还开着，名字以零结尾，`k` 在调用期间一直在；别的都可以不给。
        check(unsafe {
            reg::RegCreateKeyExW(
                self.0,
                &at,
                None,
                None,
                reg::REG_OPTION_NON_VOLATILE,
                how,
                None,
                &mut k,
                None,
            )
        })?;
        Ok(Key(k))
    }

    fn put(&self, name: &str, kind: reg::REG_VALUE_TYPE, data: &[u8]) -> io::Result<()> {
        let name = HSTRING::from(name);
        // SAFETY: 句柄还开着，名字以零结尾，内容的长度由切片带着。
        check(unsafe { reg::RegSetValueExW(self.0, &name, None, kind, Some(data)) })
    }

    /// 名字是空的，就是这个键的默认值。
    pub fn set(&self, name: &str, text: &str) -> io::Result<()> {
        self.put(name, reg::REG_SZ, &wide(text).collect::<Vec<_>>())
    }

    /// 只有安装程序用。
    #[allow(dead_code)]
    pub fn set_number(&self, name: &str, n: u32) -> io::Result<()> {
        self.put(name, reg::REG_DWORD, &n.to_le_bytes())
    }

    pub fn set_list(&self, name: &str, all: &[String]) -> io::Result<()> {
        let data: Vec<u8> = all.iter().flat_map(|s| wide(s)).chain([0, 0]).collect();
        self.put(name, reg::REG_MULTI_SZ, &data)
    }

    fn get(&self, name: &str, want: reg::REG_VALUE_TYPE) -> Option<String> {
        let name = HSTRING::from(name);
        let mut kind = reg::REG_VALUE_TYPE::default();
        let mut size = 0;
        // SAFETY: 句柄还开着，名字以零结尾；只问多长，不取内容。
        let r = unsafe {
            reg::RegQueryValueExW(self.0, &name, None, Some(&mut kind), None, Some(&mut size))
        };
        if r != ERROR_SUCCESS || kind != want {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        // SAFETY: 同上；`size` 就是 `data` 的长度，不会写到外面。
        let r = unsafe {
            reg::RegQueryValueExW(
                self.0,
                &name,
                None,
                None,
                Some(data.as_mut_ptr()),
                Some(&mut size),
            )
        };
        check(r).ok()?;
        data.truncate(size as usize);
        let units = data
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]));
        Some(String::from_utf16_lossy(&units.collect::<Vec<_>>()))
    }

    pub fn text(&self, name: &str) -> Option<String> {
        let s = self.get(name, reg::REG_SZ)?;
        Some(s.trim_end_matches('\0').to_owned())
    }

    pub fn list(&self, name: &str) -> Vec<String> {
        let s = self.get(name, reg::REG_MULTI_SZ).unwrap_or_default();
        let all = s.split('\0').filter(|s| !s.is_empty());
        all.map(str::to_owned).collect()
    }

    /// 所有值的名字。
    pub fn names(&self) -> io::Result<Vec<String>> {
        let mut all = Vec::new();
        loop {
            // 值的名字最长 16383 个字。
            let mut name = vec![0u16; 16_384];
            let mut len = name.len() as u32;
            let at = all.len() as u32;
            // SAFETY: 句柄还开着；`len` 就是 `name` 的长度，不会写到外面。
            let r = unsafe {
                let out = Some(PWSTR(name.as_mut_ptr()));
                reg::RegEnumValueW(self.0, at, out, &mut len, None, None, None, None)
            };
            if r == ERROR_NO_MORE_ITEMS {
                return Ok(all);
            }
            check(r)?;
            all.push(String::from_utf16_lossy(&name[..len as usize]));
        }
    }

    /// 里面的键的名字。
    #[cfg(test)]
    #[allow(dead_code)]
    pub fn keys(&self) -> io::Result<Vec<String>> {
        let mut all = Vec::new();
        loop {
            // 键的名字最长 255 个字。
            let mut name = [0u16; 256];
            let mut len = 256;
            let at = all.len() as u32;
            // SAFETY: 句柄还开着；`len` 就是 `name` 的长度，不会写到外面。
            let r = unsafe {
                let out = Some(PWSTR(name.as_mut_ptr()));
                reg::RegEnumKeyExW(self.0, at, out, &mut len, None, None, None, None)
            };
            if r == ERROR_NO_MORE_ITEMS {
                return Ok(all);
            }
            check(r)?;
            all.push(String::from_utf16_lossy(&name[..len as usize]));
        }
    }

    pub fn unset(&self, name: &str) -> io::Result<()> {
        let name = HSTRING::from(name);
        // SAFETY: 句柄还开着，名字以零结尾。
        gone(unsafe { reg::RegDeleteValueW(self.0, &name) })
    }

    /// 连里面的一起删。
    pub fn remove_all(&self, at: &str) -> io::Result<()> {
        let at = HSTRING::from(at);
        // SAFETY: 句柄还开着，名字以零结尾，而且不是空的（空的会删掉整支）。
        gone(unsafe { reg::RegDeleteTreeW(self.0, &at) })
    }

    /// 只删空的；里面还有东西就留着。
    pub fn remove_empty(&self, at: &str) -> io::Result<()> {
        let Some(k) = self.open(at)? else {
            return Ok(());
        };
        let (mut keys, mut values) = (0, 0);
        // SAFETY: 句柄还开着，两个数在调用期间一直在；别的都可以不给。
        check(unsafe {
            reg::RegQueryInfoKeyW(
                k.0,
                None,
                None,
                None,
                Some(&mut keys),
                None,
                None,
                Some(&mut values),
                None,
                None,
                None,
                None,
            )
        })?;
        drop(k);
        if keys + values > 0 {
            return Ok(());
        }
        let at = HSTRING::from(at);
        // SAFETY: 句柄还开着，名字以零结尾。
        gone(unsafe { reg::RegDeleteKeyW(self.0, &at) })
    }
}

/// 当前用户的注册表里的一个数；只读，检查时也读真的。
pub fn number(at: &str, name: &str) -> Option<u32> {
    let (mut value, mut size) = (0u32, size_of::<u32>() as u32);
    // SAFETY: 两个名字都以零结尾；只要四个字节的数，写进 `value`，`size` 说的就是它的大小。
    let r = unsafe {
        reg::RegGetValueW(
            reg::HKEY_CURRENT_USER,
            &HSTRING::from(at),
            &HSTRING::from(name),
            reg::RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&raw mut size),
        )
    };
    r.is_ok().then_some(value)
}
