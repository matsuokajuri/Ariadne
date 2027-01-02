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

#[cfg(windows)]
mod clear;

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

    use super::clear::{ABLE, CLASSES, LISTED, OWN, TYPES, clear};
    use super::*;
    use crate::registry::Key;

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

#[cfg(all(test, windows))]
mod tests {
    use std::path::Path;

    use super::clear::clear;
    use super::system::{behind, write};
    use super::*;
    use crate::registry::Key;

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
