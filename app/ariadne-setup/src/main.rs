//! Ariadne 的安装程序：安装、更新、重新安装；装好以后留在文件夹里的那一份（`uninstall.exe`）管卸载。
//!
//! 命令行：
//! - `--quiet`：不出窗口，照默认的装；出错时退出码是 1。
//! - `--dir 文件夹`、`--desktop`、`--no-menu`：装在哪里，要不要桌面和“开始”菜单的快捷方式。
//! - `--uninstall`：卸载；`--wipe` 连设置和历史记录一起删。
//!
//! 程序开着的时候删不掉自己，所以卸载时先在临时文件夹里另起一份（`--from` 是它给那一份的）。

// 自动检查要在命令行里打印结果，平时不带黑窗口。
#![cfg_attr(not(feature = "script"), windows_subsystem = "windows")]

#[macro_use]
extern crate ariadne_lang;

#[path = "../../ariadne/src/calm.rs"]
#[allow(dead_code)]
mod calm;
#[path = "../../ariadne/src/fallback.rs"]
mod fallback;
#[allow(dead_code)]
mod frame;
#[path = "../../ariadne/src/glass/mod.rs"]
#[allow(dead_code)]
mod glass;
#[path = "../../ariadne/src/gpu/open.rs"]
mod gpu;
mod settings;
mod show;

/// 玻璃和窗口的代码里用到的。
mod shell {
    pub use ariadne_setup::registry::number;
}
mod gate {
    /// 只有 Ariadne 自己要记着。
    pub fn main_window(_: isize) {}
}

slint::include_modules!();
/// `frame/snap.rs` 里叫这个名字。
pub type AppWindow = SetupWindow;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use ariadne_setup::pack::Package;
use ariadne_setup::system::Lack;
use ariadne_setup::work::{self, Plan, Trouble, UNINSTALL, World};

/// 命令行里写了什么。
#[derive(Clone, Debug, Default)]
struct Args {
    uninstall: bool,
    quiet: bool,
    wipe: bool,
    desktop: bool,
    no_menu: bool,
    dir: Option<PathBuf>,
    from: Option<PathBuf>,
}

impl Args {
    fn read(all: impl Iterator<Item = OsString>) -> Args {
        let mut a = Args::default();
        let mut all = all.peekable();
        while let Some(arg) = all.next() {
            match arg.to_str().unwrap_or_default() {
                "--uninstall" => a.uninstall = true,
                "--quiet" => a.quiet = true,
                "--wipe" => a.wipe = true,
                "--desktop" => a.desktop = true,
                "--no-menu" => a.no_menu = true,
                "--dir" => a.dir = all.next().and_then(|p| std::path::absolute(p).ok()),
                "--from" => a.from = all.next().map(PathBuf::from),
                _ => {}
            }
        }
        a
    }
}

/// 这一次做什么。
enum Job {
    Install(Package),
    Uninstall(PathBuf),
    /// 后面该跟着的文件不见了，或者坏了。
    Broken,
}

/// 说给用户听的。
fn told(t: &Trouble) -> String {
    match t {
        Trouble::Running => t!("Ariadne 正在运行，请关闭后重试。").into(),
        Trouble::Denied(p) => {
            let place = p.display();
            tf!("没有写入此文件夹的权限：\n{place}", place = place)
        }
        Trouble::Full(0, _) => t!("磁盘空间不足。").into(),
        Trouble::Full(need, have) => tf!(
            "磁盘空间不足：需要 {need}，可用 {have}。",
            need = megabytes(*need),
            have = megabytes(*have)
        ),
        Trouble::Lacks(Lack::Processor) => {
            t!("此电脑的处理器不支持 AVX2 指令集，无法运行 Ariadne。").into()
        }
        Trouble::Lacks(Lack::Media) => t!(
            "此版本的 Windows 缺少媒体功能包，无法运行 Ariadne。请在 Windows 设置的“可选功能”中添加媒体功能包后重试。"
        )
        .into(),
        Trouble::Broken => t!("安装程序不完整或已损坏，请重新下载。").into(),
        Trouble::Stopped => t!("已取消安装。").into(),
        Trouble::Other(e) => e.to_string(),
    }
}

/// 和资源管理器一样，按 1024 算。
fn megabytes(n: u64) -> String {
    format!("{} MB", n.div_ceil(1 << 20))
}

fn main() -> ExitCode {
    let args = Args::read(std::env::args_os().skip(1));
    let world = match World::real() {
        Ok(w) => w,
        Err(e) => return refuse(&args, &e.to_string()),
    };
    settings::load(&world.data);
    ariadne_lang::set(settings::now().language());
    let exe = std::env::current_exe().unwrap_or_default();
    let package = Package::open(&exe);
    let named = exe.file_name().is_some_and(|n| n == UNINSTALL);
    let job = if args.uninstall || named && !matches!(package, Ok(Some(_))) {
        let Some(dir) = &args.from else {
            return match elsewhere(&exe, &args) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => refuse(&args, &e.to_string()),
            };
        };
        Job::Uninstall(dir.clone())
    } else {
        match package {
            Ok(Some(p)) => Job::Install(p),
            _ => Job::Broken,
        }
    };
    tidy();
    if args.quiet {
        return match quietly(&world, &job, &args) {
            Ok(()) => ExitCode::SUCCESS,
            Err(t) => refuse(&args, &told(&t)),
        };
    }
    let leaving = matches!(job, Job::Uninstall(_));
    match show::run(world, job, &args) {
        Ok(()) => ExitCode::SUCCESS,
        // 显卡出了问题，Ariadne 自己也开不了，装上也没有用；卸载不该因此做不成。
        Err(e)
            if leaving
                && ask(&tf!(
                    "无法显示界面：{why}\n\n是否继续卸载 Ariadne？",
                    why = e
                )) =>
        {
            let again = World::real().map_err(Trouble::Other);
            let dir = args.from.clone().unwrap_or_default();
            match again.and_then(|w| work::uninstall(&w, &dir, false, |_| {})) {
                Ok(_) => ExitCode::SUCCESS,
                Err(t) => refuse(&args, &told(&t)),
            }
        }
        Err(_) if leaving => ExitCode::FAILURE,
        Err(e) => {
            let advice = t!("请更新显卡驱动程序后重试。");
            refuse(&args, &format!("{e}\n\n{advice}"))
        }
    }
}

/// 不出窗口的那种。
fn quietly(w: &World, job: &Job, args: &Args) -> Result<(), Trouble> {
    match job {
        Job::Broken => Err(Trouble::Broken),
        Job::Uninstall(dir) => work::uninstall(w, dir, args.wipe, |_| {}).map(drop),
        Job::Install(p) => work::install(w, p, &plan(w, args), |_| true),
    }
}

/// 命令行说了的照命令行，没说的照上次装的，没装过就照默认的。
fn plan(w: &World, args: &Args) -> Plan {
    let found = work::found(w);
    Plan {
        menu: !args.no_menu && found.as_ref().is_none_or(|f| f.menu),
        desktop: args.desktop || found.as_ref().is_some_and(|f| f.desktop),
        dir: match (&args.dir, found) {
            (Some(d), _) => d.clone(),
            (None, Some(f)) => f.dir,
            (None, None) => w.usual.clone(),
        },
    }
}

const COPY: &str = "ariadne-uninstall-";

/// 以前卸载时在临时文件夹里另起的那些。它们删不掉正在运行的自己，每次运行时替上一次收拾；
/// 还在运行的删不掉，就留着。
fn tidy() {
    for e in std::fs::read_dir(std::env::temp_dir())
        .into_iter()
        .flatten()
        .flatten()
    {
        if e.file_name().to_string_lossy().starts_with(COPY) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

/// 在临时文件夹里另起一份，自己马上退出，卸载时就没有开着的文件了。
fn elsewhere(exe: &Path, args: &Args) -> std::io::Result<()> {
    let dir = exe.parent().ok_or(std::io::ErrorKind::NotFound)?;
    let at = std::env::temp_dir().join(format!("{COPY}{}", std::process::id()));
    std::fs::create_dir_all(&at)?;
    let copy = at.join(UNINSTALL);
    std::fs::copy(exe, &copy)?;
    let mut c = Command::new(&copy);
    c.args(["--uninstall".as_ref(), "--from".as_ref(), dir.as_os_str()]);
    for (on, arg) in [(args.quiet, "--quiet"), (args.wipe, "--wipe")] {
        if on {
            c.arg(arg);
        }
    }
    // 不站在要删的文件夹里。
    c.current_dir(std::env::temp_dir()).spawn().map(drop)
}

/// 做不成。没有窗口可用的时候，用系统的提示框说。
fn refuse(args: &Args, why: &str) -> ExitCode {
    eprintln!("{why}");
    if !args.quiet {
        message(why, false);
    }
    ExitCode::FAILURE
}

fn ask(what: &str) -> bool {
    message(what, true)
}

/// 系统的提示框。`choice` 是问“是”还是“否”，返回选没选“是”。
#[allow(unsafe_code)]
fn message(text: &str, choice: bool) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        IDYES, MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MB_YESNO, MessageBoxW,
    };
    use windows::core::{HSTRING, w};
    if cfg!(feature = "script") {
        println!("提示框 {text}");
        return false;
    }
    let kind = if choice { MB_YESNO } else { MB_OK };
    let how = kind | MB_ICONERROR | MB_SETFOREGROUND;
    // SAFETY: 两段文字在它返回以前都在；没有父窗口。
    unsafe { MessageBoxW(None, &HSTRING::from(text), w!("Ariadne"), how) == IDYES }
}
