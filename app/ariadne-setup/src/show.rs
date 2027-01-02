//! 安装和卸载的窗口：画面怎么接上，按了什么做什么。

use std::cell::RefCell;
use std::error::Error;
use std::path::PathBuf;
use std::process::Command;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use slint::winit_030::WinitWindowAccessor;
use slint::winit_030::winit::dpi::PhysicalPosition;
use slint::winit_030::winit::event::{MouseButton, TouchPhase, WindowEvent};
use slint::winit_030::winit::window::Theme;
use slint::{CloseRequestResponse, ComponentHandle, RenderingState};

use ariadne_setup::pack::Package;
use ariadne_setup::system::{self, Lack};
use ariadne_setup::work::{self, EXE, Found, Plan, Trouble, World};

use crate::{Args, Flow, Job, Keys, P, Page, SetupWindow, T, calm, fallback, frame, glass, gpu};

/// 现在按下主要的那个按钮，做什么。
#[derive(Clone, Copy, Debug, PartialEq)]
enum Next {
    /// 回到开头，再看一遍。
    Again,
    Work,
    Open,
    Quit,
}

struct State {
    ui: slint::Weak<SetupWindow>,
    world: World,
    /// 要装的；卸载时没有。
    package: Option<Arc<Package>>,
    found: Option<Found>,
    plan: Plan,
    next: Next,
    /// 正在做的时候有：设成真，就是说不要了。
    stop: Option<Arc<AtomicBool>>,
    /// 停下以后关上窗口。
    closing: bool,
}

pub fn run(world: World, job: Job, args: &Args) -> Result<(), Box<dyn Error>> {
    // Slint 启动时会另外把所有显卡查两遍，`gpu::start` 已经查过了。
    skip_second_probe();
    let mica = frame::mica();
    let (config, own) = gpu::start(&gpu::Ask {
        glass: mica,
        // 安装程序不在电脑上留别的东西。
        kept: None,
        side: 8192,
    })?;
    if let slint::wgpu_30::WGPUConfiguration::Manual {
        adapter,
        device,
        queue,
        ..
    } = &config
    {
        glass::meet(&adapter.get_info(), device, queue);
        // 编译着色器要大半秒，趁着建窗口在后台先编。
        if glass::style() != glass::Style::Solid {
            glass::prepare_few(device);
        }
    }
    let see_through = own && settings().mica;
    // 和 Ariadne 一样：多留一份引用，设备就不会在 wgpu 已经不能工作的时候才释放。
    std::mem::forget(config.clone());
    slint::BackendSelector::new()
        .require_wgpu_30(config)
        .with_winit_window_attributes_hook(move |a| frame::attributes(a, own, see_through))
        .select()?;
    glass::install();
    let ui = SetupWindow::new()?;
    dress(&ui, see_through);
    draw(&ui, own, see_through)?;

    let plan = crate::plan(&world, args);
    let found = work::found(&world);
    let (package, leaving, broken) = match job {
        Job::Install(p) => (Some(Arc::new(p)), false, false),
        Job::Uninstall(_) => (None, true, false),
        Job::Broken => (None, false, true),
    };
    let plan = match &args.from {
        Some(dir) if leaving => Plan {
            dir: dir.clone(),
            ..plan
        },
        _ => plan,
    };
    ui.set_leaving(leaving);
    ui.set_movable(found.is_none());
    ui.set_menu(plan.menu);
    ui.set_desktop(plan.desktop);
    ui.set_wipe(args.wipe);
    let state = Rc::new(RefCell::new(State {
        ui: ui.as_weak(),
        world,
        package,
        found,
        plan,
        next: Next::Work,
        stop: None,
        closing: false,
    }));
    if broken {
        state.borrow_mut().failed(&Trouble::Broken);
    } else {
        state.borrow_mut().ready();
    }
    wire(&ui, &state);
    let glazed = slint::Timer::default();
    let weak = ui.as_weak();
    glazed.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(15),
        move || {
            if let Some(ui) = weak.upgrade().filter(|ui| !ui.get_glazed())
                && (!ui.global::<P>().get_liquid() || glass::few_made())
            {
                ui.set_glazed(true);
            }
        },
    );
    #[cfg(feature = "script")]
    script::listen(&ui);
    ui.run()?;
    glass::uninstall();
    Ok(())
}

fn settings() -> &'static crate::settings::Settings {
    crate::settings::now()
}

#[allow(unsafe_code)]
fn skip_second_probe() {
    // SAFETY: 这时还没有别的线程，不会有谁同时在读写环境变量。
    unsafe { std::env::set_var("SLINT_WGPU_CPU", "1") };
}

/// 语言、字体、深浅和材质。
fn dress(ui: &SetupWindow, see_through: bool) {
    let p = ui.global::<P>();
    p.set_glass(see_through);
    p.set_still(calm::still());
    p.set_hints(false);
    glass::dress(&p);
    glass::stage::wire(ui);
    if let Some(on) = settings().light() {
        ui.invoke_use_light(on);
    }
    let words = ui.global::<T>();
    words.on_look(|_, text| ariadne_lang::look(&text).into());
    words.on_fill(|text, value| ariadne_lang::fill_one(&text, &value).into());
    let now = ariadne_lang::current();
    ui.global::<Flow>().set_rtl(now.rtl);
    words.set_font(now.font.into());
    words.set_lang(ariadne_lang::index() as i32);
    fallback::use_fallbacks();
}

/// 窗口里的位置，从像素换成界面的单位。
fn on_page(w: &slint::Window, at: PhysicalPosition<f64>) -> [f64; 2] {
    let unit = f64::from(w.scale_factor().max(0.1));
    [at.x / unit, at.y / unit]
}

fn outline(ui: &slint::Weak<SetupWindow>) {
    if let Some(ui) = ui.upgrade() {
        let (rim, round) = frame::outline(ui.window());
        ui.set_rim(rim);
        ui.set_round(round);
    }
}

/// 玻璃每帧走一步，光跟着鼠标；窗口的圆角和背景接好。
fn draw(ui: &SetupWindow, own: bool, see_through: bool) -> Result<(), Box<dyn Error>> {
    let weak = ui.as_weak();
    ui.window().set_rendering_notifier(move |state, _| {
        let Some(ui) = weak.upgrade() else { return };
        #[cfg(feature = "script")]
        script::timed(&state);
        let p = ui.global::<P>();
        match state {
            // 画出第一帧要编译着色器，得几百毫秒。窗口的背景是系统画的，先亮出来。
            RenderingState::RenderingSetup if see_through => {
                ui.window().with_winit_window(|w| w.set_visible(true));
            }
            RenderingState::BeforeRendering if p.get_liquid() => {
                let unit = f64::from(ui.window().scale_factor().max(0.1));
                let size = ui.window().size();
                let size = [size.width, size.height].map(|v| f64::from(v) / unit);
                glass::stage::frame(unit, size, glass::look(&p), p.get_still());
            }
            // 玻璃还在动，接着画下一帧。
            RenderingState::AfterRendering if p.get_liquid() && glass::stage::again() => {
                ui.window().request_redraw();
            }
            _ => {}
        }
    })?;
    let weak = ui.as_weak();
    let mut pointer = (f64::MIN, f64::MIN);
    let mut fresh = true;
    ui.window().on_winit_window_event(move |w, e| {
        if std::mem::take(&mut fresh) {
            w.with_winit_window(|w| {
                frame::outfit(w, own, see_through);
                frame::listen(w);
            });
            outline(&weak);
        }
        match e {
            WindowEvent::Resized(_) | WindowEvent::Moved(_) => outline(&weak),
            WindowEvent::ThemeChanged(t) if settings().light().is_none() => {
                if let Some(ui) = weak.upgrade() {
                    ui.invoke_use_light(*t == Theme::Light);
                }
                frame::dark(*t != Theme::Light);
            }
            // Windows 会在鼠标没动时也报告位置。
            WindowEvent::CursorMoved { position, .. } if (position.x, position.y) != pointer => {
                pointer = (position.x, position.y);
                glass::stage::pointer(on_page(w, *position));
                w.request_redraw();
            }
            WindowEvent::CursorLeft { .. } => {
                glass::stage::pointer_gone();
                w.request_redraw();
            }
            WindowEvent::MouseInput { state, button, .. } if *button == MouseButton::Left => {
                if state.is_pressed() {
                    glass::stage::down(on_page(w, PhysicalPosition::from(pointer)));
                } else {
                    glass::stage::up();
                }
                w.request_redraw();
            }
            WindowEvent::Touch(t) => {
                let at = on_page(w, t.location);
                match t.phase {
                    TouchPhase::Started => glass::stage::down(at),
                    TouchPhase::Moved => glass::stage::pointer(at),
                    TouchPhase::Ended | TouchPhase::Cancelled => {
                        glass::stage::up();
                        glass::stage::pointer_gone();
                    }
                }
                w.request_redraw();
            }
            WindowEvent::KeyboardInput { event, .. } if event.state.is_pressed() => {
                glass::stage::struck();
            }
            _ => {}
        }
        slint::winit_030::EventResult::Propagate
    });
    Ok(())
}

/// 界面上的按钮接到 [`State`]。
fn wire(ui: &SetupWindow, state: &Rc<RefCell<State>>) {
    let hook = |f: fn(&mut State)| {
        let state = Rc::clone(state);
        move || f(&mut state.borrow_mut())
    };
    ui.on_go(hook(State::go));
    ui.on_back(hook(State::back));
    let me = Rc::clone(state);
    ui.on_pick(move || pick(&me));
    let weak = ui.as_weak();
    ui.on_minimize(move || {
        if let Some(ui) = weak.upgrade() {
            ui.window().set_minimized(true);
        }
    });
    let weak = ui.as_weak();
    ui.on_window_menu(move |x, y| frame::ask_menu(&weak, x, y));
    ui.on_shut(hook(State::shut));
    let shut = hook(State::shut);
    ui.window().on_close_requested(move || {
        shut();
        CloseRequestResponse::KeepWindowShown
    });
    let weak = ui.as_weak();
    ui.global::<Keys>().on_back(move || {
        if let Some(ui) = weak.upgrade() {
            ui.invoke_leave();
        }
    });
    // 做完了从后台的线程说一声。
    DONE.with_borrow_mut(|d| *d = Some(Rc::clone(state)));
}

thread_local! {
    /// 界面线程上的那一份，后台做完了靠它找回来。
    static DONE: RefCell<Option<Rc<RefCell<State>>>> = const { RefCell::new(None) };
}

/// 换一个文件夹。
fn pick(state: &Rc<RefCell<State>>) {
    #[cfg(feature = "script")]
    if let Some(p) = std::env::var_os("ARIADNE_SETUP_PICK") {
        state.borrow_mut().moved(&PathBuf::from(p));
        return;
    }
    let (Some(ui), at) = ({
        let s = state.borrow();
        (s.ui.upgrade(), s.plan.dir.clone())
    }) else {
        return;
    };
    let near = at.ancestors().find(|p| p.is_dir()).map(PathBuf::from);
    let mut dialog = rfd::AsyncFileDialog::new()
        .set_title(t!("选择安装位置"))
        .set_directory(near.unwrap_or_default());
    ui.window().with_winit_window(|w| {
        dialog = std::mem::take(&mut dialog).set_parent(w);
    });
    let state = Rc::clone(state);
    let _ = slint::spawn_local(async move {
        if let Some(d) = dialog.pick_folder().await {
            state.borrow_mut().moved(d.path());
        }
    });
}

impl State {
    fn ui(&self) -> Option<SetupWindow> {
        self.ui.upgrade()
    }

    fn say(&self, page: Page, head: &str, note: &str, act: &str, other: &str) {
        let Some(ui) = self.ui() else { return };
        ui.set_page(page);
        ui.set_head(head.into());
        ui.set_note(note.into());
        ui.set_act(act.into());
        ui.set_other(other.into());
        ui.window().request_redraw();
    }

    /// 开头的一页。
    fn ready(&mut self) {
        self.next = Next::Work;
        let Some(ui) = self.ui() else { return };
        ui.set_progress(0.0);
        ui.set_place(self.plan.dir.display().to_string().into());
        let had = self.found.as_ref().map(|f| f.version.as_deref());
        let Some(p) = &self.package else {
            let note = match had.flatten() {
                Some(v) => tf!("版本 {version}", version = v) + "\n",
                None => String::new(),
            };
            let note = format!("{note}{}", self.plan.dir.display());
            self.say(Page::Ready, t!("卸载 Ariadne"), &note, t!("卸载"), "");
            return;
        };
        if let Some(l) = system::lack() {
            return self.failed(&Trouble::Lacks(l));
        }
        let new = p.list.version.as_str();
        let (head, note, act) = match had {
            None => {
                let size = crate::megabytes(p.list.size());
                let note = tf!("版本 {version}，需要 {size} 磁盘空间", version = new, size);
                (t!("安装 Ariadne"), note, t!("安装"))
            }
            Some(None) => {
                let note = tf!("将更新至版本 {version}", version = new);
                (t!("更新 Ariadne"), note, t!("更新"))
            }
            Some(Some(old)) => match work::compare(new, old) {
                std::cmp::Ordering::Greater => {
                    let note = tf!("当前版本 {old}，将更新至 {new}", old, new);
                    (t!("更新 Ariadne"), note, t!("更新"))
                }
                std::cmp::Ordering::Equal => {
                    let note = tf!("已安装此版本：{version}", version = new);
                    (t!("重新安装 Ariadne"), note, t!("重新安装"))
                }
                std::cmp::Ordering::Less => {
                    let note = tf!("当前版本 {old}，将替换为较早的 {new}", old, new);
                    (t!("安装较早的版本"), note, t!("安装"))
                }
            },
        };
        self.say(Page::Ready, head, &note, act, "");
    }

    /// 是不是拿新的换旧的；重新安装、换成较早的不算。
    fn newer(&self) -> bool {
        let (Some(p), Some(f)) = (&self.package, &self.found) else {
            return false;
        };
        let than = |old: &String| work::compare(&p.list.version, old).is_gt();
        f.version.as_ref().is_none_or(than)
    }

    /// 挑了别的文件夹。
    fn moved(&mut self, to: &std::path::Path) {
        self.plan.dir = work::settle(to);
        self.ready();
    }

    /// 主要的那个按钮。
    fn go(&mut self) {
        if self.stop.is_some() {
            return;
        }
        match self.next {
            Next::Again => self.ready(),
            Next::Work => self.work(),
            Next::Open => {
                let exe = self.plan.dir.join(EXE);
                if cfg!(feature = "script") {
                    println!("打开 {}", exe.display());
                } else {
                    let _ = Command::new(&exe).current_dir(&self.plan.dir).spawn();
                }
                quit();
            }
            Next::Quit => quit(),
        }
    }

    /// 另一个按钮：正在装就是取消，出了错就是回到开头，别的时候是关闭。
    fn back(&mut self) {
        let page = self.ui().map(|ui| ui.get_page());
        match (&self.stop, page) {
            (Some(stop), _) => stop.store(true, Ordering::Relaxed),
            (None, Some(Page::Trouble)) => self.ready(),
            _ => quit(),
        }
    }

    /// 关窗口。正在装的先停下、收拾好；正在卸载的等它做完。
    fn shut(&mut self) {
        match &self.stop {
            Some(stop) => {
                stop.store(true, Ordering::Relaxed);
                self.closing = true;
            }
            None => quit(),
        }
    }

    fn work(&mut self) {
        let Some(ui) = self.ui() else { return };
        self.plan.menu = ui.get_menu();
        self.plan.desktop = ui.get_desktop();
        let wipe = ui.get_wipe();
        ui.set_progress(0.0);
        let head = match &self.package {
            None => t!("正在卸载…"),
            Some(_) if self.newer() => t!("正在更新…"),
            Some(_) => t!("正在安装…"),
        };
        let cancel = if self.package.is_some() {
            t!("取消")
        } else {
            ""
        };
        self.say(Page::Working, head, "0%", "", cancel);
        let stop = Arc::new(AtomicBool::new(false));
        self.stop = Some(Arc::clone(&stop));
        let (weak, plan, package) = (self.ui.clone(), self.plan.clone(), self.package.clone());
        specular_thread::spawn("ariadne-setup", move || {
            let mut last = -1;
            let mut tell = |k: f32| {
                let now = (k * 1000.0) as i32;
                if std::mem::replace(&mut last, now) != now {
                    let _ = weak.upgrade_in_event_loop(move |ui| {
                        ui.set_progress(k);
                        ui.set_note(format!("{}%", (k * 100.0) as i32).into());
                    });
                }
            };
            // 注册表的句柄不能跨线程，这里自己开一份。
            let done = World::real()
                .map_err(Trouble::Other)
                .and_then(|w| match &package {
                    Some(p) => work::install(&w, p, &plan, |k| {
                        tell(k);
                        !stop.load(Ordering::Relaxed)
                    })
                    .map(|()| false),
                    None => work::uninstall(&w, &plan.dir, wipe, tell),
                });
            let _ = weak.upgrade_in_event_loop(move |_| {
                let state = DONE.with_borrow(Clone::clone);
                if let Some(s) = state {
                    s.borrow_mut().finished(done);
                }
            });
        });
    }

    /// 做完了；`Ok` 里是文件夹还在不在。
    fn finished(&mut self, done: Result<bool, Trouble>) {
        self.stop = None;
        if self.closing {
            quit();
            return;
        }
        let left = match done {
            Ok(left) => left,
            Err(Trouble::Stopped) => return self.ready(),
            Err(t) => return self.failed(&t),
        };
        let close = t!("关闭");
        if let Some(p) = &self.package {
            self.next = Next::Open;
            let note = tf!("版本 {version}", version = p.list.version);
            let head = if self.newer() {
                t!("Ariadne 已更新")
            } else {
                t!("Ariadne 已安装")
            };
            self.say(Page::Done, head, &note, t!("打开 Ariadne"), close);
            return;
        }
        self.next = Next::Quit;
        let wiped = self.ui().is_some_and(|ui| ui.get_wipe());
        let note = if left {
            let place = self.plan.dir.display();
            tf!("文件夹中还有其他文件，已保留：\n{place}", place = place)
        } else if !wiped && self.world.data.exists() {
            t!("设置和历史记录已保留").into()
        } else {
            String::new()
        };
        self.say(Page::Done, t!("Ariadne 已卸载"), &note, close, "");
    }

    fn failed(&mut self, t: &Trouble) {
        let head = match &self.package {
            None if !matches!(t, Trouble::Broken) => t!("无法卸载 Ariadne"),
            _ => t!("无法安装 Ariadne"),
        };
        let why = crate::told(t);
        if matches!(t, Trouble::Broken | Trouble::Lacks(Lack::Processor)) {
            self.next = Next::Quit;
            self.say(Page::Trouble, head, &why, t!("关闭"), "");
            return;
        }
        if matches!(t, Trouble::Lacks(Lack::Media)) {
            self.next = Next::Again;
            self.say(Page::Trouble, head, &why, t!("重试"), "");
            return;
        }
        // 原来的那个文件夹不让写，就让用户换一个。
        if let (Trouble::Denied(_), Some(ui), Some(_)) = (t, self.ui(), &self.package) {
            ui.set_movable(true);
        }
        self.next = Next::Work;
        self.say(Page::Trouble, head, &why, t!("重试"), t!("返回"));
    }
}

fn quit() {
    let _ = slint::quit_event_loop();
}

/// 自动检查：从标准输入读命令，一行一个，做完了回一个点。
#[cfg(feature = "script")]
mod script {
    use super::*;
    use std::io::Write as _;

    /// 头几帧各是什么时候画好的，从进程开始算，毫秒。
    pub fn timed(state: &RenderingState) {
        use std::sync::atomic::AtomicU32;
        use std::time::Instant;
        static FRAMES: AtomicU32 = AtomicU32::new(0);
        static FROM: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        let from = FROM.get_or_init(Instant::now);
        let n = FRAMES.load(Ordering::Relaxed);
        if n < 5 {
            println!("{state:?} {}", from.elapsed().as_millis());
            if matches!(state, RenderingState::AfterRendering) {
                FRAMES.store(n + 1, Ordering::Relaxed);
            }
        }
    }

    pub fn listen(ui: &SetupWindow) {
        let weak = ui.as_weak();
        println!(".");
        specular_thread::spawn("ariadne-listen", move || {
            for line in std::io::stdin().lines().map_while(Result::ok) {
                let _ = weak.upgrade_in_event_loop(move |ui| {
                    step(&ui, line.trim());
                    println!(".");
                });
            }
            quit();
        });
    }

    fn step(ui: &SetupWindow, line: &str) {
        let (what, rest) = line.split_once(' ').unwrap_or((line, ""));
        match what {
            "state" => println!(
                "{:?} | {} | {} | {} | {} | {:.3} | {} {} {}",
                ui.get_page(),
                ui.get_head(),
                ui.get_note().replace('\n', "⏎"),
                ui.get_act(),
                ui.get_other(),
                ui.get_progress(),
                ui.get_menu(),
                ui.get_desktop(),
                ui.get_wipe(),
            ),
            "window" => {
                let w = ui.window();
                let size = w.size().to_logical(w.scale_factor());
                println!("{}x{} 缩放{}", size.width, size.height, w.scale_factor());
            }
            "light" => ui.invoke_use_light(rest == "1"),
            // 停在某一步看样子。
            "page" => ui.set_page(match rest {
                "working" => Page::Working,
                "done" => Page::Done,
                "trouble" => Page::Trouble,
                _ => Page::Ready,
            }),
            "progress" => ui.set_progress(rest.parse().unwrap_or(0.0)),
            "snap" => match ui.window().take_snapshot() {
                Ok(b) => {
                    let (w, h) = (b.width(), b.height());
                    let mut out = format!(
                        "P7\nWIDTH {w}\nHEIGHT {h}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n"
                    )
                    .into_bytes();
                    for p in b.as_slice() {
                        let _ = out.write_all(&[p.r, p.g, p.b, p.a]);
                    }
                    if let Err(e) = std::fs::write(rest, out) {
                        println!("没有写成：{e}");
                    }
                }
                Err(e) => println!("截图失败：{e}"),
            },
            "quit" => quit(),
            _ => println!("不认识 {line}"),
        }
    }
}
