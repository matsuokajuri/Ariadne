//! 安装、更新、卸载真正做的事，和界面无关。
//!
//! 只装给当前用户：文件放进选的文件夹，“开始”菜单和桌面各一个快捷方式（都可以不要），“已安装的应用”里
//! 一条登记（[`GONE`]）。不碰默认打开方式，不联网。
//!
//! - 新文件先全部解到 [`STAGE`] 里，校验过了再换上去；换到一半不行了，把原来的换回来。
//! - 更新时 Ariadne 开着就不装，也不替用户关掉。
//! - 卸载照登记时留下的单子删，文件夹里有别的东西就留着；设置和历史记录要用户说了才删。

use std::cmp::Ordering;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::clear;
use crate::pack::{Package, plain};
use crate::registry::Key;
use crate::system;

const NAME: &str = "Ariadne";
pub const EXE: &str = "ariadne.exe";
/// 装好以后用来卸载的那一份。
pub const UNINSTALL: &str = "uninstall.exe";
/// 免安装版的设置放在程序旁边的这里（`app/ariadne/src/memory.rs`）。
const BESIDE: &str = "ariadne-data";
/// 装到一半的东西。
const STAGE: &str = ".ariadne-setup";
/// “已安装的应用”里的登记。
const GONE: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Ariadne";
const PAGE: &str = "https://github.com/matsuokajuri/Ariadne";

/// 会动到的几个地方。检查的时候全都换成一个临时文件夹里的，碰不到真的。
pub struct World {
    root: Key,
    menu: PathBuf,
    desktop: PathBuf,
    /// 没选过的时候装在哪里。
    pub usual: PathBuf,
    /// Ariadne 的设置和历史记录。
    pub data: PathBuf,
}

impl World {
    #[cfg(not(any(test, feature = "script")))]
    pub fn real() -> io::Result<World> {
        let lost = || io::Error::from(io::ErrorKind::NotFound);
        let local = system::local().ok_or_else(lost)?;
        Ok(World {
            root: Key::user(),
            menu: system::menu().ok_or_else(lost)?,
            desktop: system::desktop().ok_or_else(lost)?,
            usual: system::programs()
                .unwrap_or_else(|| local.join("Programs"))
                .join(NAME),
            data: local.join(NAME),
        })
    }

    /// 检查用的程序认不得真的那些地方，一定要说在哪个文件夹里。
    #[cfg(feature = "script")]
    pub fn real() -> io::Result<World> {
        let at = std::env::var_os("ARIADNE_SETUP_WORLD").ok_or(io::ErrorKind::NotFound)?;
        World::apart(Path::new(&at))
    }

    #[cfg(any(test, feature = "script"))]
    pub fn apart(at: &Path) -> io::Result<World> {
        let [menu, desktop, usual] = ["开始菜单", "桌面", "程序"].map(|n| at.join(n));
        for d in [&menu, &desktop, &usual] {
            fs::create_dir_all(d)?;
        }
        // 上一个进程刚退出时，这个文件还可能占着一小会儿。
        let root = stubborn(|| Key::file(&at.join("registry.dat")))?;
        Ok(World {
            root,
            menu,
            desktop,
            usual: usual.join(NAME),
            data: at.join("数据").join(NAME),
        })
    }

    fn links(&self) -> [PathBuf; 2] {
        [&self.menu, &self.desktop].map(|d| d.join(NAME).with_extension("lnk"))
    }
}

/// 装着的那一份。
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub dir: PathBuf,
    /// 手工放进去的没有登记，不知道是哪一版。
    pub version: Option<String>,
    pub menu: bool,
    pub desktop: bool,
}

/// 有没有装过：先看登记，没有登记就看“开始”菜单里的快捷方式指着哪里。
pub fn found(w: &World) -> Option<Found> {
    let key = w.root.open(GONE).ok().flatten();
    let noted = key.and_then(|k| Some((k.text("InstallLocation")?, k.text("DisplayVersion")?)));
    let links = w.links().map(|l| system::target(&l));
    let (dir, version) = match noted {
        Some((d, v)) => (PathBuf::from(d), Some(v)),
        None => {
            let to = links.iter().flatten().find(|t| t.ends_with(EXE))?;
            (to.parent()?.to_owned(), None)
        }
    };
    let exe = dir.join(EXE);
    let [menu, desktop] = links.map(|l| l.is_some_and(|l| same(&l, &exe)));
    exe.is_file().then_some(Found {
        dir,
        version,
        menu,
        desktop,
    })
}

/// 是不是同一个地方。不分大小写；写法不一样的（8.3 短名、正斜杠、映射的盘符）看真正在哪里。
fn same(a: &Path, b: &Path) -> bool {
    a.as_os_str().eq_ignore_ascii_case(b.as_os_str())
        || fs::canonicalize(a)
            .ok()
            .zip(fs::canonicalize(b).ok())
            .is_some_and(|(a, b)| a == b)
}

/// 两个版本号哪个新。写得不对的当作一样。
pub fn compare(a: &str, b: &str) -> Ordering {
    let parts = |v: &str| -> Option<[u32; 3]> {
        let mut n = v.split(['-', '+']).next()?.split('.').map(str::parse);
        let all = [n.next()?.ok()?, n.next()?.ok()?, n.next()?.ok()?];
        n.next().is_none().then_some(all)
    };
    parts(a)
        .zip(parts(b))
        .map_or(Ordering::Equal, |(a, b)| a.cmp(&b))
}

/// 用户挑了一个文件夹，装在它里面的哪里：里面什么也没有，或者本来就装着，就是它自己；有别的东西就再建
/// 一层，不和别人的混在一起。
pub fn settle(picked: &Path) -> PathBuf {
    let named = picked
        .file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case(NAME));
    let empty = || fs::read_dir(picked).is_ok_and(|mut d| d.next().is_none());
    if named || picked.join(EXE).is_file() || picked.parent().is_some() && empty() {
        picked.to_owned()
    } else {
        picked.join(NAME)
    }
}

/// 装成什么样。
#[derive(Clone, Debug)]
pub struct Plan {
    pub dir: PathBuf,
    pub menu: bool,
    pub desktop: bool,
}

/// 没有装成，或者没有卸载成。原来的都还在。
#[derive(Debug)]
pub enum Trouble {
    /// Ariadne 开着。
    Running,
    /// 这个文件夹不让写。
    Denied(PathBuf),
    /// 地方不够：要多少，有多少。
    Full(u64, u64),
    /// 这台电脑开不了 Ariadne。
    Lacks(system::Lack),
    /// 安装程序自己不完整。
    Broken,
    /// 用户说不装了。
    Stopped,
    Other(io::Error),
}

impl Trouble {
    fn of(e: io::Error, dir: &Path) -> Trouble {
        /// 正被别的程序用着；磁盘满了。
        const SHARING: i32 = 32;
        const FULL: [i32; 2] = [39, 112];
        match (e.kind(), e.raw_os_error()) {
            (_, Some(SHARING)) => Trouble::Running,
            (_, Some(n)) if FULL.contains(&n) => Trouble::Full(0, system::room(dir).unwrap_or(0)),
            (io::ErrorKind::PermissionDenied, _) => Trouble::Denied(dir.to_owned()),
            (io::ErrorKind::InvalidData, None) => Trouble::Broken,
            (io::ErrorKind::Interrupted, None) => Trouble::Stopped,
            _ => Trouble::Other(e),
        }
    }
}

/// 开着的程序文件，系统不让别人写。
fn busy(p: &Path) -> io::Result<()> {
    match fs::OpenOptions::new().write(true).open(p) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        r => r.map(drop),
    }
}

/// 刚关掉的程序，文件要过一会儿才放开；杀毒软件也会扫一下刚写好的文件。
fn stubborn<T>(f: impl Fn() -> io::Result<T>) -> io::Result<T> {
    let began = Instant::now();
    loop {
        match f() {
            Err(e)
                if matches!(e.raw_os_error(), Some(5 | 32))
                    && began.elapsed() < Duration::from_secs(3) =>
            {
                std::thread::sleep(Duration::from_millis(50));
            }
            r => return r,
        }
    }
}

/// 把 `from` 换到 `to`，原来的挪到 `old`。返回原来有没有。
fn swap(from: &Path, to: &Path, old: &Path) -> io::Result<bool> {
    let had = to.exists();
    if had {
        stubborn(|| fs::rename(to, old))?;
    }
    let done = stubborn(|| fs::rename(from, to));
    if done.is_err() && had {
        let _ = fs::rename(old, to);
    }
    done.map(|()| had)
}

/// 装上去。`tell` 随时知道装了几分，它说不要了就停下。
///
/// 不管哪一步不行，都和没有装过一样：已经换上去的换回来，新建的文件夹删掉。
pub fn install(
    w: &World,
    p: &Package,
    plan: &Plan,
    mut tell: impl FnMut(f32) -> bool,
) -> Result<(), Trouble> {
    if let Some(l) = system::lack() {
        return Err(Trouble::Lacks(l));
    }
    let dir = &plan.dir;
    let fail = |e| Trouble::of(e, dir);
    let names = || p.list.files.iter().map(|f| f.name.as_str());
    names()
        .chain([UNINSTALL])
        .try_for_each(|n| busy(&dir.join(n)))
        .map_err(fail)?;
    // 新的先放好，旧的才删，所以不算旧的能腾出来的。
    let need = p.list.size() + p.list.size() / 50;
    if let Some(have) = system::room(dir).filter(|have| *have < need) {
        return Err(Trouble::Full(need, have));
    }
    // 新建了哪些文件夹，里面的在前。
    let made: Vec<&Path> = dir.ancestors().take_while(|d| !d.exists()).collect();
    let stage = dir.join(STAGE);
    let old = stage.join("old");
    // 换上去了哪些：名字，原来有没有。
    let mut swapped: Vec<(String, bool)> = Vec::new();
    let mut work = || -> io::Result<()> {
        if stage.exists() {
            // 上次装到一半断了电。
            fs::remove_dir_all(&stage)?;
        }
        fs::create_dir_all(&old)?;
        let whole = p.list.size().max(1) as f32;
        p.unpack(&stage, |n| tell(n as f32 / whole))?;
        p.stub(&stage.join(UNINSTALL))?;
        for n in names().chain([UNINSTALL]) {
            let had = swap(&stage.join(n), &dir.join(n), &old.join(n))?;
            swapped.push((n.to_owned(), had));
        }
        note(w, p, plan)
    };
    if let Err(e) = work() {
        for (n, had) in swapped.iter().rev() {
            let to = dir.join(n);
            let _ = stubborn(|| fs::remove_file(&to));
            if *had {
                let _ = stubborn(|| fs::rename(old.join(n), &to));
            }
        }
        let _ = fs::remove_dir_all(&stage);
        for d in made {
            let _ = fs::remove_dir(d);
        }
        return Err(fail(e));
    }
    let _ = stubborn(|| fs::remove_dir_all(&stage));
    links(w, plan);
    Ok(())
}

/// 写进“已安装的应用”。上一版有、这一版没有的文件，这时候删掉。
fn note(w: &World, p: &Package, plan: &Plan) -> io::Result<()> {
    let dir = &plan.dir;
    let files: Vec<String> = p
        .list
        .files
        .iter()
        .map(|f| f.name.clone())
        .chain([UNINSTALL.into()])
        .collect();
    let before = w.root.open(GONE)?;
    let fresh = before.is_none();
    let before = before.filter(|k| {
        let at = k.text("InstallLocation");
        at.is_some_and(|d| same(Path::new(&d), dir))
    });
    let before = before.map(|k| k.list("Files")).unwrap_or_default();
    let write = || -> io::Result<()> {
        let key = w.root.make(GONE)?;
        let at = |n: &str| dir.join(n).display().to_string();
        let uninstall = format!(r#""{}" --uninstall"#, at(UNINSTALL));
        for (name, text) in [
            ("DisplayName", NAME),
            ("DisplayIcon", &format!("{},0", at(EXE))),
            ("Publisher", "MatsuokaJuri"),
            ("InstallLocation", &dir.display().to_string()),
            ("UninstallString", &uninstall),
            ("QuietUninstallString", &format!("{uninstall} --quiet")),
            ("URLInfoAbout", PAGE),
            ("HelpLink", &format!("{PAGE}/issues")),
        ] {
            key.set(name, text)?;
        }
        key.set_number("NoModify", 1)?;
        key.set_number("NoRepair", 1)?;
        let size = u32::try_from(p.list.size() / 1024).unwrap_or(u32::MAX);
        key.set_number("EstimatedSize", size)?;
        key.set_list("Files", &files)?;
        // 最后才写版本：前面哪一步不行，登记的还是原来那一版。
        key.set("DisplayVersion", &p.list.version)
    };
    let done = write();
    if done.is_err() && fresh {
        let _ = w.root.remove_all(GONE);
    }
    done?;
    for n in before.iter().filter(|n| plain(n) && !files.contains(n)) {
        let _ = fs::remove_file(dir.join(n));
    }
    Ok(())
}

/// 快捷方式照选的建、删。建不成不算没装好：程序已经能用了。
fn links(w: &World, plan: &Plan) {
    let exe = plan.dir.join(EXE);
    for (at, on) in w.links().into_iter().zip([plan.menu, plan.desktop]) {
        let to = system::target(&at);
        if on && to.as_deref() != Some(&exe) {
            let _ = system::link(&at, &exe, t!("多媒体播放器和查看器"));
        } else if !on && to.is_some_and(|t| same(&t, &exe)) {
            let _ = fs::remove_file(&at);
        }
    }
}

/// 删掉装进去的。`wipe` 是连设置和历史记录一起删。返回文件夹还在不在（里面有别的东西）。
pub fn uninstall(
    w: &World,
    dir: &Path,
    wipe: bool,
    mut tell: impl FnMut(f32),
) -> Result<bool, Trouble> {
    let fail = |e| Trouble::of(e, dir);
    let key = w.root.open(GONE).map_err(fail)?;
    let key = key.filter(|k| {
        let at = k.text("InstallLocation");
        at.is_some_and(|d| same(Path::new(&d), dir))
    });
    let mut files = key.as_ref().map(|k| k.list("Files")).unwrap_or_default();
    files.retain(|n| plain(n));
    if files.is_empty() {
        // 登记没有了：只删一定是自己的那两个。
        files = [EXE, UNINSTALL].map(str::to_owned).into();
    }
    // 先看程序是不是开着，再动手。自己刚从那里走开，卸载程序的文件要等一等。
    for n in files.iter().filter(|n| *n != UNINSTALL) {
        busy(&dir.join(n)).map_err(fail)?;
    }
    stubborn(|| busy(&dir.join(UNINSTALL))).map_err(fail)?;
    let exe = dir.join(EXE);
    // “打开方式”里登记的是这一份，才清掉。
    let own = w.root.open(clear::OWN).map_err(fail)?;
    if own.is_some_and(|k| k.text("Exe").is_some_and(|e| same(Path::new(&e), &exe))) {
        clear::clear(&w.root).map_err(fail)?;
        system::told();
    }
    for at in w.links() {
        if system::target(&at).is_some_and(|t| same(&t, &exe)) {
            fs::remove_file(&at).map_err(fail)?;
        }
    }
    let whole = files.len() as f32;
    for (i, n) in files.iter().enumerate() {
        match stubborn(|| fs::remove_file(dir.join(n))) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(fail(e)),
            _ => tell((i + 1) as f32 / whole),
        }
    }
    let _ = fs::remove_dir_all(dir.join(STAGE));
    if wipe {
        for d in [dir.join(BESIDE), w.data.clone()] {
            match fs::remove_dir_all(&d) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(fail(e)),
                _ => {}
            }
        }
    }
    if key.is_some() {
        drop(key);
        w.root.remove_all(GONE).map_err(fail)?;
    }
    // 只删空的。
    let _ = fs::remove_dir(dir);
    Ok(dir.exists())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack;

    /// 一个临时文件夹，里面什么都有；用完删掉，真的那些地方碰都不碰。
    struct Place(PathBuf);

    impl Place {
        fn new(name: &str) -> Place {
            // 临时文件夹给的可能是 8.3 短名，快捷方式里读出来的是长名。
            let temp = fs::canonicalize(std::env::temp_dir()).unwrap();
            let temp = PathBuf::from(temp.to_string_lossy().trim_start_matches(r"\\?\"));
            let at = temp.join(format!("安装 {name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&at);
            fs::create_dir_all(&at).unwrap();
            Place(at)
        }

        /// 打一包：文件名和内容。
        fn pack(&self, version: &str, files: &[(&str, &[u8])]) -> PathBuf {
            let from = self.0.join(format!("包 {version}"));
            fs::create_dir_all(&from).unwrap();
            let stub = self.0.join("stub.exe");
            fs::write(&stub, b"just the installer").unwrap();
            let all: Vec<PathBuf> = files
                .iter()
                .map(|(n, b)| {
                    fs::write(from.join(n), b).unwrap();
                    from.join(n)
                })
                .collect();
            let all: Vec<&Path> = all.iter().map(PathBuf::as_path).collect();
            let to = self.0.join(format!("setup-{version}.exe"));
            pack::pack(&stub, &all, version, 1, &to).unwrap();
            to
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// 一个文件夹里的全部文件和内容。
    fn all(at: &Path) -> Vec<(String, Vec<u8>)> {
        let mut out = Vec::new();
        let mut left = vec![at.to_owned()];
        while let Some(d) = left.pop() {
            for e in fs::read_dir(d).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    left.push(p);
                } else {
                    let name = p.strip_prefix(at).unwrap().display().to_string();
                    out.push((name, fs::read(&p).unwrap()));
                }
            }
        }
        out.sort();
        out
    }

    fn names(at: &Path) -> Vec<String> {
        all(at).into_iter().map(|(n, _)| n).collect()
    }

    fn open(p: &Path) -> Package {
        Package::open(p).unwrap().unwrap()
    }

    fn plan(w: &World, desktop: bool) -> Plan {
        Plan {
            dir: w.usual.clone(),
            menu: true,
            desktop,
        }
    }

    static BIG: [u8; 3_000_000] = [7; 3_000_000];

    #[test]
    fn it_comes_and_goes_without_a_trace() {
        let p = Place::new("来去");
        let w = World::apart(&p.0).unwrap();
        let one = p.pack("0.1.0", &[(EXE, &BIG), ("LICENSE", b"GPL"), ("empty", b"")]);
        assert_eq!(found(&w), None);
        let mut last = 0.0;
        install(&w, &open(&one), &plan(&w, true), |k| {
            assert!(k >= last);
            last = k;
            true
        })
        .unwrap();
        assert!((last - 1.0).abs() < 1e-6);
        assert_eq!(names(&w.usual), ["LICENSE", EXE, "empty", UNINSTALL]);
        assert_eq!(fs::read(w.usual.join(EXE)).unwrap(), BIG);
        let own = fs::read(w.usual.join(UNINSTALL)).unwrap();
        assert!(own.starts_with(b"just the installer") && own.len() == 24);
        let f = Found {
            dir: w.usual.clone(),
            version: Some("0.1.0".into()),
            menu: true,
            desktop: true,
        };
        assert_eq!(found(&w), Some(f));
        // 设置留着。
        fs::create_dir_all(&w.data).unwrap();
        fs::write(w.data.join("settings.json"), "{}").unwrap();
        assert!(!uninstall(&w, &w.usual, false, |_| {}).unwrap());
        assert!(!w.usual.exists() && w.data.exists());
        assert_eq!(names(&w.menu), [""; 0]);
        assert_eq!(names(&w.desktop), [""; 0]);
        assert!(w.root.open(GONE).unwrap().is_none());
        assert_eq!(found(&w), None);
    }

    #[test]
    fn another_spelling_is_the_same_folder() {
        let p = Place::new("写法");
        let w = World::apart(&p.0).unwrap();
        let one = p.pack("0.1.0", &[(EXE, b"one"), ("LICENSE", b"GPL")]);
        install(&w, &open(&one), &plan(&w, true), |_| true).unwrap();
        let other = PathBuf::from(w.usual.to_string_lossy().replace('\\', "/"));
        assert!(!uninstall(&w, &other, false, |_| {}).unwrap());
        assert!(!w.usual.exists() && found(&w).is_none());
        assert_eq!(names(&w.menu), [""; 0]);
    }

    #[test]
    fn an_update_takes_over_and_leaves_other_things_alone() {
        let p = Place::new("更新");
        let w = World::apart(&p.0).unwrap();
        let one = p.pack("0.1.0", &[(EXE, b"one"), ("gone.txt", b"old")]);
        let two = p.pack("0.2.0", &[(EXE, b"two"), ("new.txt", b"new")]);
        install(&w, &open(&one), &plan(&w, true), |_| true).unwrap();
        fs::write(w.usual.join("别人的.txt"), "x").unwrap();
        install(&w, &open(&two), &plan(&w, false), |_| true).unwrap();
        assert_eq!(names(&w.usual), [EXE, "new.txt", UNINSTALL, "别人的.txt"]);
        assert_eq!(fs::read(w.usual.join(EXE)).unwrap(), b"two");
        let f = found(&w).unwrap();
        assert_eq!(
            (f.version.as_deref(), f.menu, f.desktop),
            (Some("0.2.0"), true, false)
        );
        // 里面还有别人的东西，文件夹留着；设置一起删。
        fs::create_dir_all(&w.data).unwrap();
        assert!(uninstall(&w, &w.usual, true, |_| {}).unwrap());
        assert_eq!(names(&w.usual), ["别人的.txt"]);
        assert!(!w.data.exists());
    }

    #[test]
    fn whatever_goes_wrong_the_old_one_stays() {
        let p = Place::new("出错");
        let w = World::apart(&p.0).unwrap();
        let one = p.pack("0.1.0", &[(EXE, b"one"), ("a.txt", b"a")]);
        let two = p.pack("0.2.0", &[(EXE, &BIG), ("a.txt", b"b")]);
        // 新装的半路停下：什么也不留。
        let r = install(&w, &open(&two), &plan(&w, true), |k| k < 0.5);
        assert!(matches!(r, Err(Trouble::Stopped)), "{r:?}");
        assert!(!w.usual.exists() && found(&w).is_none());
        install(&w, &open(&one), &plan(&w, true), |_| true).unwrap();
        let (before, told) = (all(&w.usual), found(&w));
        let same = || assert_eq!((all(&w.usual), found(&w)), (before.clone(), told.clone()));
        let r = install(&w, &open(&two), &plan(&w, true), |k| k < 0.5);
        assert!(matches!(r, Err(Trouble::Stopped)), "{r:?}");
        same();
        // 内容坏了一个字节，下载不完整。
        let bytes = fs::read(&two).unwrap();
        let bad = p.0.join("bad.exe");
        for at in [40, 200, bytes.len() / 2] {
            let mut b = bytes.clone();
            b[at] ^= 0x55;
            fs::write(&bad, b).unwrap();
            let r = match Package::open(&bad) {
                Ok(Some(p)) => install(&w, &p, &plan(&w, true), |_| true),
                _ => Err(Trouble::Broken),
            };
            assert!(matches!(r, Err(Trouble::Broken)), "{at}：{r:?}");
            same();
        }
        fs::write(&bad, &bytes[..bytes.len() - 9]).unwrap();
        assert!(Package::open(&bad).unwrap().is_none());
        // 开着的不动它，卸载也一样。
        use std::os::windows::fs::OpenOptionsExt;
        for n in [EXE, "a.txt"] {
            let held = fs::OpenOptions::new()
                .read(true)
                .share_mode(1)
                .open(w.usual.join(n));
            let r = install(&w, &open(&two), &plan(&w, true), |_| true);
            assert!(matches!(r, Err(Trouble::Running)), "{n}：{r:?}");
            let r = uninstall(&w, &w.usual, true, |_| {});
            assert!(matches!(r, Err(Trouble::Running)), "{n}：{r:?}");
            drop(held);
            same();
        }
        // 换到最后一个才不行：名字被一个文件夹占着。
        uninstall(&w, &w.usual, false, |_| {}).unwrap();
        fs::create_dir_all(w.usual.join("a.txt").join("x")).unwrap();
        fs::write(w.usual.join(EXE), "手工放的").unwrap();
        let r = install(&w, &open(&two), &plan(&w, true), |_| true);
        assert!(r.is_err());
        assert_eq!(names(&w.usual), [EXE]);
        assert_eq!(fs::read(w.usual.join(EXE)).unwrap(), "手工放的".as_bytes());
        assert!(w.usual.join("a.txt").join("x").is_dir());
        assert!(w.root.open(GONE).unwrap().is_none());
    }

    #[test]
    fn file_types_go_only_with_the_copy_they_name() {
        let p = Place::new("类型");
        let w = World::apart(&p.0).unwrap();
        let one = p.pack("0.1.0", &[(EXE, b"one")]);
        let list = format!(r"{}\OpenWithProgids", r"Software\Classes\.mp4");
        let register = |exe: &Path| {
            let own = w.root.make(clear::OWN).unwrap();
            own.set("Exe", &exe.display().to_string()).unwrap();
            let made = [clear::OWN.into(), list.clone()];
            own.set_list("Made", &made).unwrap();
            w.root
                .make(clear::TYPES)
                .unwrap()
                .set(".mp4", "Ariadne.mp4")
                .unwrap();
            w.root.make(&list).unwrap().set("Ariadne.mp4", "").unwrap();
        };
        for (exe, stays) in [(w.usual.join(EXE), false), (p.0.join(EXE), true)] {
            install(&w, &open(&one), &plan(&w, true), |_| true).unwrap();
            register(&exe);
            uninstall(&w, &w.usual, false, |_| {}).unwrap();
            assert_eq!(w.root.open(clear::OWN).unwrap().is_some(), stays);
            assert_eq!(w.root.open(&list).unwrap().is_some(), stays);
        }
    }

    #[test]
    fn a_copy_put_there_by_hand_is_found_through_its_shortcut() {
        let p = Place::new("手工");
        let w = World::apart(&p.0).unwrap();
        let dir = p.0.join("别处").join("Ariadne");
        fs::create_dir_all(&dir).unwrap();
        system::link(&w.links()[0], &dir.join(EXE), "").unwrap();
        assert_eq!(found(&w), None);
        fs::write(dir.join(EXE), "x").unwrap();
        let f = found(&w).unwrap();
        assert_eq!((f.dir, f.version, f.menu), (dir, None, true));
    }

    #[test]
    fn a_folder_with_other_things_gets_one_of_its_own() {
        let p = Place::new("位置");
        let at = |n: &str| p.0.join(n);
        fs::create_dir_all(at("空的")).unwrap();
        fs::create_dir_all(at("有东西").join("x")).unwrap();
        fs::create_dir_all(at("装过")).unwrap();
        fs::write(at("装过").join(EXE), "").unwrap();
        assert_eq!(settle(&at("空的")), at("空的"));
        assert_eq!(settle(&at("有东西")), at("有东西").join("Ariadne"));
        assert_eq!(settle(&at("装过")), at("装过"));
        assert_eq!(settle(&at("ariadne")), at("ariadne"));
        assert_eq!(settle(Path::new(r"D:\")), Path::new(r"D:\Ariadne"));
    }

    #[test]
    fn a_full_disk_is_noticed_before_anything_is_written() {
        let p = Place::new("满了");
        let w = World::apart(&p.0).unwrap();
        let mut one = open(&p.pack("0.1.0", &[(EXE, b"one")]));
        one.list.files[0].size = 1 << 60;
        let r = install(&w, &one, &plan(&w, true), |_| true);
        assert!(matches!(r, Err(Trouble::Full(need, have)) if need > have && have > 0));
        assert!(!w.usual.exists() && found(&w).is_none());
    }

    #[test]
    fn versions_are_numbers() {
        assert_eq!(compare("0.10.0", "0.9.9"), Ordering::Greater);
        assert_eq!(compare("1.0.0", "1.0.0"), Ordering::Equal);
        assert_eq!(compare("0.1.0", "0.1.1"), Ordering::Less);
        assert_eq!(compare("0.1", "9.9.9"), Ordering::Equal);
    }
}
