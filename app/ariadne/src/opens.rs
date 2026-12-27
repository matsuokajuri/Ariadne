//! 让 Ariadne 出现在 Windows 的“打开方式”和“默认应用”里。
//!
//! 这是“只写自己的数据文件夹”的唯一例外（见 AGENTS.md）：Windows 只从注册表里认程序。所以平时一个字
//! 也不写，用户在设置里打开才写；只写这个用户自己的那一支，只添新的，不改别人写的；关掉就照登记时留下
//! 的单子一样样删，为登记新建的键也一起删。
//!
//! 哪个程序是默认的，只能由用户在 Windows 里选。这里不替他选，也不碰系统记着的选择。
//!
//! ```text
//! Software\Ariadne                       Exe：登记的是哪一份程序；Made：为登记新建的键
//! Software\Ariadne\Capabilities          名字、说明；FileAssociations 里每种类型一个值
//! Software\RegisteredApplications        Ariadne：上面那个键在哪儿
//! Software\Classes\Ariadne.mp4           这种类型叫什么、用什么图标、怎么打开；一次可以打开很多个
//! Software\Classes\.mp4\OpenWithProgids  Ariadne.mp4
//! ```

use std::io;
use std::path::PathBuf;

use crate::files::{self, Part};
use crate::settings::{Choice, Settings};

/// 设置里分开挑的一类文件；编号就是设置里那一行的。
pub struct Group {
    pub id: &'static str,
    parts: &'static [&'static [Part]],
    /// 没动过的时候怎么选，见 [`Choice::how`]。
    usual: u8,
}

const fn group(id: &'static str, parts: &'static [&'static [Part]], usual: u8) -> Group {
    Group { id, parts, usual }
}

pub const ALL: u8 = 0;
pub const NONE: u8 = 1;
pub const SOME: u8 = 2;

pub const GROUPS: [Group; 6] = [
    group("opens_video", &[files::VIDEO], ALL),
    group("opens_sound", &[files::SOUND, files::LISTS], ALL),
    group("opens_picture", &[files::PICTURE], ALL),
    group("opens_paper", &[files::PAPER], ALL),
    group("opens_text", &[files::TEXT], NONE),
    group("opens_special", &[files::SPECIAL], ALL),
];

pub fn find(id: &str) -> Option<&'static Group> {
    GROUPS.iter().find(|g| g.id == id)
}

impl Group {
    /// 分成的小组。
    pub fn parts(&self) -> impl Iterator<Item = &'static Part> {
        self.parts.iter().flat_map(|p| p.iter())
    }

    /// 所有的格式，不带点。
    pub fn all(&self) -> impl Iterator<Item = &'static str> {
        self.parts().flat_map(|p| p.list.split_whitespace())
    }

    pub fn how(&self, s: &Settings) -> u8 {
        s.opens.get(self.id).map_or(self.usual, |c| c.how)
    }

    /// 这种格式要不要。
    pub fn on(&self, s: &Settings, ext: &str) -> bool {
        match self.how(s) {
            ALL => true,
            NONE => false,
            _ => s.opens[self.id]
                .own
                .as_ref()
                .is_some_and(|o| o.contains(ext)),
        }
    }

    /// 要的有几种，一共几种。
    pub fn count(&self, s: &Settings) -> (usize, usize) {
        let on = self.all().filter(|e| self.on(s, e)).count();
        (on, self.all().count())
    }

    /// 全开、全关，还是自己选。换来换去，自己选过的还记着；头一次从现在的样子改起。
    pub fn set_how(&self, s: &mut Settings, how: u8) {
        let now = self.chosen(s);
        let c = s.opens.entry(self.id.to_owned()).or_default();
        if how == SOME && c.own.is_none() {
            c.own = Some(now);
        }
        c.how = how;
    }

    /// 改几种格式，从现在的样子改起。
    pub fn set(&self, s: &mut Settings, some: &[&str], on: bool) {
        let mut own = self.chosen(s);
        for e in some {
            if on {
                own.insert((*e).to_owned());
            } else {
                own.remove(*e);
            }
        }
        let own = Some(own);
        s.opens
            .insert(self.id.to_owned(), Choice { how: SOME, own });
    }

    fn chosen(&self, s: &Settings) -> std::collections::BTreeSet<String> {
        let on = self.all().filter(|e| self.on(s, e));
        on.map(str::to_owned).collect()
    }
}

/// 要登记的一种类型。
#[derive(Clone, Debug, PartialEq, Eq)]
struct Type {
    /// 带点的扩展名。
    ext: String,
    /// 在注册表里的名字。
    id: String,
    /// 给人看的名字，比如“MP4 视频”。
    name: String,
}

fn wanted(s: &Settings) -> Vec<Type> {
    let mut all: Vec<Type> = Vec::new();
    for g in &GROUPS {
        for p in g.parts() {
            for e in p.list.split_whitespace().filter(|e| g.on(s, e)) {
                all.push(Type {
                    ext: format!(".{e}"),
                    // 这种名字里只许有字母、数字和点。
                    id: format!("{NAME}.{}", e.replace('_', "")),
                    name: tf!(
                        "{ext} {kind}",
                        ext = e.to_ascii_uppercase(),
                        kind = p.kind.text()
                    ),
                });
            }
        }
    }
    all
}

const NAME: &str = "Ariadne";

/// 已经登记了的：是哪一份程序。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Known {
    pub exe: PathBuf,
}

impl Known {
    /// 登记的不是现在这一份。
    pub fn elsewhere(&self) -> bool {
        std::env::current_exe().is_ok_and(|own| own != self.exe)
    }
}

#[cfg(not(windows))]
mod system {
    use super::*;

    pub fn known() -> Option<Known> {
        None
    }

    pub fn register(_: &Settings) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn forget() -> io::Result<()> {
        Ok(())
    }

    pub fn follow() -> io::Result<()> {
        Ok(())
    }

    pub fn choose() -> bool {
        false
    }
}

#[cfg(windows)]
mod system {
    use std::path::Path;
    use std::sync::{Mutex, PoisonError};

    use super::*;
    use registry::Key;

    const OWN: &str = r"Software\Ariadne";
    const ABLE: &str = r"Software\Ariadne\Capabilities";
    const TYPES: &str = r"Software\Ariadne\Capabilities\FileAssociations";
    const LISTED: &str = r"Software\RegisteredApplications";
    const CLASSES: &str = r"Software\Classes";
    /// 选中了多少个文件都能一起打开；不写的话，超过十五个，右键菜单里就没有“打开”了。
    const MANY: &str = "MultiSelectModel";

    /// 一次只改一遍：启动时的核对在后台，可能正赶上用户在设置里点。
    static BUSY: Mutex<()> = Mutex::new(());

    /// 这个用户自己的那一支。自动检查时用当前文件夹里的一个文件代替，不碰真的。
    fn root() -> io::Result<Key> {
        #[cfg(any(test, feature = "script"))]
        return Key::file(Path::new("opens.dat"));
        #[cfg(not(any(test, feature = "script")))]
        Ok(Key::user())
    }

    pub fn known() -> Option<Known> {
        look(&root().ok()?)
    }

    fn look(root: &Key) -> Option<Known> {
        let exe = root.open(OWN).ok()??.text("Exe")?.into();
        Some(Known { exe })
    }

    /// 照设置里开着的几类登记；登记过的先清掉，再从头写。
    pub fn register(s: &Settings) -> io::Result<()> {
        let _one = BUSY.lock().unwrap_or_else(PoisonError::into_inner);
        let root = root()?;
        let done = write(&root, &std::env::current_exe()?, &wanted(s));
        tell();
        done
    }

    /// 都清掉。
    pub fn forget() -> io::Result<()> {
        let _one = BUSY.lock().unwrap_or_else(PoisonError::into_inner);
        let done = clear(&root()?);
        tell();
        done
    }

    /// 核对一次：设置里挑的变了，换了界面语言，程序挪了地方，或者新版本能打开的类型多了，登记的
    /// 跟着改。
    ///
    /// 没登记过就什么也不做。登记的那一份还在别处好好的，也不去抢。
    pub fn follow() -> io::Result<()> {
        let _one = BUSY.lock().unwrap_or_else(PoisonError::into_inner);
        let (root, own) = (root()?, std::env::current_exe()?);
        let want = wanted(&crate::settings::now());
        if !behind(&root, &own, &want) {
            return Ok(());
        }
        let done = write(&root, &own, &want);
        tell();
        done
    }

    pub(super) fn behind(root: &Key, own: &Path, want: &[Type]) -> bool {
        let Some(k) = look(root) else { return false };
        if k.exe != own {
            return !k.exe.exists();
        }
        // 换了界面语言，资源管理器里看到的名字也跟着换。
        let told = root.open(ABLE).ok().flatten();
        let told = told.and_then(|k| k.text("ApplicationDescription"));
        if told.as_deref() != Some(t!("多媒体播放器和查看器")) {
            return true;
        }
        let have = root.open(TYPES).ok().flatten();
        let mut have = have.and_then(|k| k.names().ok()).unwrap_or_default();
        // 早先的版本没有写这一条，看一种就知道。
        let many = want.first().is_none_or(|t| {
            let open = root.open(&format!(r"{CLASSES}\{}\shell\open", t.id));
            open.ok().flatten().and_then(|k| k.text(MANY)).is_some()
        });
        if !many {
            return true;
        }
        let mut want: Vec<&str> = want.iter().map(|t| t.ext.as_str()).collect();
        have.sort_unstable();
        want.sort_unstable();
        have != want
    }

    pub(super) fn write(root: &Key, exe: &Path, types: &[Type]) -> io::Result<()> {
        clear(root)?;
        let done = add(root, exe, types);
        if done.is_err() {
            // 写到一半不行了，不留半截；为什么不行，说第一次的。
            let _ = clear(root);
        }
        done
    }

    fn add(root: &Key, exe: &Path, types: &[Type]) -> io::Result<()> {
        // 先记下要新建哪些键、登记哪些类型，再动手：中途断了电，也知道该清掉什么。
        let mut made = Vec::new();
        for at in [OWN.into(), LISTED.into()]
            .into_iter()
            .chain(types.iter().flat_map(|t| {
                let at = format!(r"{CLASSES}\{}", t.ext);
                let with = format!(r"{at}\OpenWithProgids");
                [at, with]
            }))
        {
            if root.open(&at)?.is_none() {
                made.push(at);
            }
        }
        let exe = exe.display().to_string();
        let own = root.make(OWN)?;
        own.set_list("Made", &made)?;
        own.set("Exe", &exe)?;
        let able = root.make(ABLE)?;
        able.set("ApplicationName", NAME)?;
        able.set("ApplicationDescription", t!("多媒体播放器和查看器"))?;
        able.set("ApplicationIcon", &format!("{exe},0"))?;
        let list = root.make(TYPES)?;
        for t in types {
            list.set(&t.ext, &t.id)?;
        }
        for t in types {
            let class = root.make(&format!(r"{CLASSES}\{}", t.id))?;
            class.set("", &t.name)?;
            class.make("DefaultIcon")?.set("", &format!("{exe},0"))?;
            let open = class.make(r"shell\open")?;
            open.set(MANY, "Player")?;
            open.make("command")?.set("", &format!(r#""{exe}" "%1""#))?;
            root.make(&format!(r"{CLASSES}\{}\OpenWithProgids", t.ext))?
                .set(&t.id, "")?;
        }
        // 最后才让 Windows 看见。
        root.make(LISTED)?.set(NAME, ABLE)
    }

    /// 照单子清掉。有哪样没删成，单子就留着，下次还能接着清。
    pub(super) fn clear(root: &Key) -> io::Result<()> {
        let Some(own) = root.open(OWN)? else {
            return Ok(());
        };
        let mut bad = Ok(());
        let mut did = |r: io::Result<()>| {
            if bad.is_ok() {
                bad = r;
            }
        };
        if let Some(k) = root.open(LISTED)?
            && k.text(NAME).as_deref() == Some(ABLE)
        {
            did(k.unset(NAME));
        }
        if let Some(list) = root.open(TYPES)? {
            for ext in list.names()? {
                let Some(id) = list.text(&ext).filter(|id| ours(&ext, id)) else {
                    continue;
                };
                did(root
                    .open(&format!(r"{CLASSES}\{ext}\OpenWithProgids"))
                    .and_then(|k| k.map_or(Ok(()), |k| k.unset(&id))));
                did(root.remove_all(&format!(r"{CLASSES}\{id}")));
            }
        }
        // 里面的先删。别的程序后来也用上了的键不是空的，留着。
        let mut made = own.list("Made");
        made.sort_by_key(|k| std::cmp::Reverse(k.len()));
        let (mine, others): (Vec<_>, Vec<_>) = made.into_iter().partition(|k| k == OWN);
        for k in others.iter().filter(|k| known_place(k)) {
            did(root.remove_empty(k));
        }
        bad?;
        root.remove_all(ABLE)?;
        own.unset("Exe")?;
        own.unset("Made")?;
        drop(own);
        mine.iter().try_for_each(|k| root.remove_empty(k))
    }

    /// 单子存在注册表里，谁都能改；只认自己会写的那种，免得删到别的上面去。
    fn ours(ext: &str, id: &str) -> bool {
        let plain = |s: &str| !s.is_empty() && !s.contains(['\\', '/']);
        ext.starts_with('.') && plain(ext) && id.strip_prefix("Ariadne.").is_some_and(plain)
    }

    fn known_place(k: &str) -> bool {
        k == LISTED
            || k.strip_prefix(CLASSES)
                .is_some_and(|r| r.starts_with(r"\."))
    }

    /// 告诉资源管理器“打开方式”变了，图标和菜单马上换。
    #[allow(unsafe_code)]
    fn tell() {
        #[cfg(not(any(test, feature = "script")))]
        {
            use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
            // SAFETY: 这一种通知不带东西，两个指针都是空的。
            unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
        }
    }

    /// 打开 Windows 设置里 Ariadne 那一页；旧一点的系统只到“默认应用”，要自己找。
    pub fn choose() -> bool {
        // 自动检查时不弹出别的窗口。
        cfg!(any(test, feature = "script"))
            || crate::frame::browse(&format!("ms-settings:defaultapps?registeredAppUser={NAME}"))
    }
}

pub use system::{choose, follow, forget, known, register};

/// 用得到的几样注册表操作。
#[cfg(windows)]
#[allow(unsafe_code)]
mod registry {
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
}

#[cfg(all(test, windows))]
mod tests {
    use std::path::Path;

    use super::registry::Key;
    use super::system::{behind, clear, write};
    use super::*;

    /// 在临时文件夹里另开一份注册表，用完删掉；真的那份碰都不碰。
    fn apart(name: &str, f: impl FnOnce(&Key)) {
        let dir = std::env::temp_dir().join(format!("ariadne-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let root = Key::file(&dir.join("opens.dat")).unwrap();
        root.make(r"Software\Classes").unwrap();
        f(&root);
        drop(root);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 里面有什么，一行一样。
    fn all(k: &Key, at: &str, out: &mut Vec<String>) {
        out.push(at.to_owned());
        for n in k.names().unwrap() {
            let v = k.text(&n).unwrap_or_else(|| k.list(&n).join(" + "));
            out.push(format!("{at} : {n} = {v}"));
        }
        for n in k.keys().unwrap() {
            all(&k.open(&n).unwrap().unwrap(), &format!(r"{at}\{n}"), out);
        }
    }

    fn picture(root: &Key) -> Vec<String> {
        let mut v = Vec::new();
        all(root, "", &mut v);
        v
    }

    fn text(root: &Key, at: &str, name: &str) -> Option<String> {
        root.open(at).unwrap()?.text(name)
    }

    const EXE: &str = r"C:\放 程序的地方\ariadne.exe";

    #[test]
    fn everything_comes_and_goes() {
        apart("opens-all", |root| {
            // 别的程序先登记过的。
            let other = root.make(r"Software\Classes\.mp4\OpenWithProgids").unwrap();
            other.set("Other.mp4", "").unwrap();
            root.make(r"Software\Classes\.mp4")
                .unwrap()
                .set("", "Other.mp4")
                .unwrap();
            root.make(r"Software\Classes\.png").unwrap();
            let before = picture(root);

            let all = wanted(&every());
            let from = std::time::Instant::now();
            write(root, Path::new(EXE), &all).unwrap();
            let took = from.elapsed();
            assert_eq!(text(root, r"Software\Ariadne", "Exe").unwrap(), EXE);
            assert_eq!(
                text(root, r"Software\RegisteredApplications", "Ariadne").unwrap(),
                r"Software\Ariadne\Capabilities"
            );
            let able = r"Software\Ariadne\Capabilities";
            assert_eq!(text(root, able, "ApplicationName").unwrap(), "Ariadne");
            assert!(text(root, able, "ApplicationDescription").is_some());
            for t in &all {
                let types = format!(r"{able}\FileAssociations");
                assert_eq!(text(root, &types, &t.ext).unwrap(), t.id);
                let class = format!(r"Software\Classes\{}", t.id);
                assert_eq!(text(root, &class, "").unwrap(), t.name);
                assert_eq!(
                    text(root, &format!(r"{class}\shell\open\command"), "").unwrap(),
                    format!(r#""{EXE}" "%1""#)
                );
                let with = format!(r"Software\Classes\{}\OpenWithProgids", t.ext);
                assert!(text(root, &with, &t.id).is_some());
            }
            // 原来是谁打开的，还是谁。
            assert_eq!(
                text(root, r"Software\Classes\.mp4", "").unwrap(),
                "Other.mp4"
            );
            assert!(text(root, r"Software\Classes\.mp4\OpenWithProgids", "Other.mp4").is_some());

            // 再登记一遍（少几类），多出来的不留下。
            let few = wanted(&Settings::default());
            write(root, Path::new(EXE), &few).unwrap();
            assert!(
                root.open(r"Software\Classes\Ariadne.txt")
                    .unwrap()
                    .is_none()
            );
            assert!(root.open(r"Software\Classes\.txt").unwrap().is_none());

            clear(root).unwrap();
            assert_eq!(picture(root), before);
            // 没有登记过也能清，什么也不动。
            clear(root).unwrap();
            assert_eq!(picture(root), before);
            println!("{} 种，写一遍 {took:?}", all.len());
        });
    }

    /// 登记以后别的程序也用上了我们新建的键，清掉时它的还在。
    #[test]
    fn what_others_added_stays() {
        apart("opens-others", |root| {
            write(root, Path::new(EXE), &wanted(&Settings::default())).unwrap();
            let k = root.make(r"Software\Classes\.mkv\OpenWithProgids").unwrap();
            k.set("Later.mkv", "").unwrap();
            root.make(r"Software\RegisteredApplications")
                .unwrap()
                .set("Later", "x")
                .unwrap();
            clear(root).unwrap();
            let left: Vec<String> = picture(root)
                .into_iter()
                .filter(|l| l.contains(" : "))
                .collect();
            assert_eq!(
                left,
                [
                    r"\Software\Classes\.mkv\OpenWithProgids : Later.mkv = ",
                    r"\Software\RegisteredApplications : Later = x",
                ]
            );
            assert!(picture(root).iter().all(|l| !l.contains("Ariadne")));
        });
    }

    /// 单子被人改坏了，也不会照着它删到别处去。
    #[test]
    fn a_spoiled_list_harms_nothing() {
        apart("opens-spoiled", |root| {
            root.make(r"Software\Other\Empty").unwrap();
            root.make(r"Software\Classes\Other.mp4")
                .unwrap()
                .set("", t!("别人的"))
                .unwrap();
            root.make(r"Software\Classes\.zzz").unwrap();
            let before = picture(root);
            write(root, Path::new(EXE), &wanted(&Settings::default())).unwrap();
            let own = root.open(r"Software\Ariadne").unwrap().unwrap();
            let mut made = own.list("Made");
            made.extend([
                r"Software\Other\Empty".into(),
                r"Software\Classes".into(),
                "Software".into(),
            ]);
            own.set_list("Made", &made).unwrap();
            let types = root
                .make(r"Software\Ariadne\Capabilities\FileAssociations")
                .unwrap();
            types.set(".q1", "Other.mp4").unwrap();
            types.set(".q2", "Ariadne.").unwrap();
            types.set(".q3", r"Ariadne.x\..\Other.mp4").unwrap();
            types.set(r"..\Other", "Ariadne.mp4").unwrap();
            drop((own, types));
            clear(root).unwrap();
            assert_eq!(picture(root), before);
        });
    }

    #[test]
    fn it_follows_the_program() {
        apart("opens-follow", |root| {
            let here = std::env::current_exe().unwrap();
            let want = wanted(&Settings::default());
            // 没登记过，不会自己登记。
            assert!(!behind(root, &here, &want));
            write(root, &here, &want).unwrap();
            assert!(!behind(root, &here, &want));
            // 能打开的类型变了。
            assert!(behind(root, &here, &want[1..]));
            // 早先的版本登记的，一次打不开太多文件。
            let open = format!(r"Software\Classes\{}\shell\open", want[0].id);
            root.open(&open)
                .unwrap()
                .unwrap()
                .unset("MultiSelectModel")
                .unwrap();
            assert!(behind(root, &here, &want));
            write(root, &here, &want).unwrap();
            // 登记的那一份还在：另一份不抢。不在了：跟过来。
            assert!(!behind(root, Path::new(EXE), &want));
            write(root, Path::new(EXE), &want).unwrap();
            assert!(behind(root, &here, &want));
        });
    }

    /// 每一类都全开。
    fn every() -> Settings {
        let mut s = Settings::default();
        GROUPS.iter().for_each(|g| g.set_how(&mut s, ALL));
        s
    }

    #[test]
    fn types_are_sound() {
        let all = wanted(&every());
        let mut seen = std::collections::HashSet::new();
        for t in &all {
            assert!(seen.insert(t.ext.clone()), "{} 重复了", t.ext);
            assert!(seen.insert(t.id.clone()), "{} 重复了", t.id);
            assert!(t.id.len() <= 39 && t.ext.is_ascii());
            assert!(
                t.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '.'),
                "{}",
                t.id
            );
            // 双击就会运行的，不去当它的打开方式。
            for bad in
                "exe com bat cmd ps1 vbs js wsf scr msi lnk url reg hta cpl dll sys".split(' ')
            {
                assert_ne!(t.ext, format!(".{bad}"));
            }
        }
        assert_eq!(
            all.iter().find(|t| t.ext == ".mp4").unwrap().name,
            "MP4 视频"
        );
        assert_eq!(
            all.iter().find(|t| t.ext == ".mid").unwrap().name,
            "MID MIDI 音乐"
        );
    }

    #[test]
    fn each_kind_is_all_none_or_some() {
        let has = |s: &Settings, e: &str| wanted(s).iter().any(|t| t.ext == format!(".{e}"));
        let mut s = Settings::default();
        let (video, text) = (find("opens_video").unwrap(), find("opens_text").unwrap());
        let whole = video.all().count();
        assert_eq!(video.count(&s), (whole, whole));
        assert_eq!(text.count(&s).0, 0);

        // 全开着的时候关一种，就是自己选了，别的还开着。
        video.set(&mut s, &["mkv"], false);
        assert_eq!((video.how(&s), video.count(&s).0), (SOME, whole - 1));
        assert!(has(&s, "mp4") && !has(&s, "mkv") && has(&s, "mp3"));
        // 全关再回到自己选，选过的还在。
        video.set_how(&mut s, NONE);
        assert!(!has(&s, "mp4"));
        video.set_how(&mut s, SOME);
        assert!(has(&s, "mp4") && !has(&s, "mkv"));
        // 全关着的时候开一种，就只有这一种。
        video.set_how(&mut s, NONE);
        video.set(&mut s, &["avi"], true);
        assert_eq!(video.count(&s).0, 1);
        // 头一次改成自己选，还是原来的样子。
        text.set_how(&mut s, SOME);
        assert_eq!((text.how(&s), text.count(&s).0), (SOME, 0));

        // 存进去再读出来一样。
        let kept = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&kept).unwrap(), s);
    }
}
