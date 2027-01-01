//! 自动操作：按脚本发按键和鼠标事件、截图、打印状态，用来检查真实窗口里的操作。
//!
//! 每行一条：`open 路径`、`drop 路径`（拖进来）、`light on|off`（浅色界面）、`wait 毫秒`、`key 名字`、`ctrl 名字`、`shift 名字`、`alt 名字`（名字换成 `x y` 是按着点一下）、`type 一段字`、
//! `move x y`、`click x y`、`right x y`（右键点）、
//! `double x y`、`triple x y`、`down x y`、`up x y`、`wheel x y 距离`、`size 宽 高`、`state 说明`、`snap 文件`、`shine 文件`（HDR 上屏的数值，存成 PFM）、`quit`、
//! `set 编号 数`、`press 编号`、`restore 编号`（改一项设置，编号见 `settings.rs` 的表）、`away on|off`（当作最小化了）、
//! `hear on|off`（当作有、没有屏幕阅读器开着）、`panel on|off`（登记到系统的媒体控件里；平时检查不去碰它）、
//! `settle 说明`（等到画面换好，打印从上一条命令起用了多久）、`stall 说明`（打印从上一次问起，界面最长停了多久）。

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use crate::glass::stage;
use slint::platform::{Key, PointerEventButton as Button, WindowEvent as E};
use slint::{ComponentHandle, LogicalPosition, LogicalSize, SharedString, Timer, TimerMode};

use crate::AppWindow;
use crate::app::App;

thread_local! {
    /// 界面的线程上一次有空是什么时候，两次之间最长隔了多久。
    static IDLE: Cell<(Option<Instant>, Duration)> = const { Cell::new((None, Duration::ZERO)) };
    static PULSE: Timer = Timer::default();
}

/// 一直数着，好知道界面停过没有。
fn count_stalls() {
    PULSE.with(|t| {
        t.start(TimerMode::Repeated, Duration::from_millis(3), || {
            let now = Instant::now();
            IDLE.with(|i| {
                let (last, most) = i.get();
                let gap = last.map_or(Duration::ZERO, |l| now - l);
                i.set((Some(now), most.max(gap)));
            });
        });
    });
}

pub fn start(ui: &AppWindow, app: &Rc<RefCell<App>>, text: &str) {
    count_stalls();
    app.borrow_mut().be_silent();
    let lines: Vec<String> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect();
    step(ui.as_weak(), Rc::downgrade(app), Rc::new(lines), 0);
}

fn settle(
    ui: slint::Weak<AppWindow>,
    app: Weak<RefCell<App>>,
    lines: Rc<Vec<String>>,
    at: usize,
    from: Instant,
) {
    Timer::single_shot(Duration::from_millis(4), move || {
        let ms = from.elapsed().as_secs_f64() * 1e3;
        let Some(a) = app.upgrade() else { return };
        if a.borrow().settled() || ms > 15_000.0 {
            println!("{:<20} {ms:.0} ms", lines[at].trim_start_matches("settle "));
            step(ui, app, lines, at + 1);
        } else {
            settle(ui, app, lines, at, from);
        }
    });
}

fn step(ui: slint::Weak<AppWindow>, app: Weak<RefCell<App>>, lines: Rc<Vec<String>>, at: usize) {
    let Some(line) = lines.get(at).cloned() else {
        let _ = slint::quit_event_loop();
        return;
    };
    let (cmd, rest) = line.split_once(' ').unwrap_or((&line, ""));
    let wait = if cmd == "wait" {
        rest.parse().unwrap_or(0)
    } else {
        0
    };
    let done = Duration::from_millis(wait);
    if cmd == "settle" {
        return settle(ui, app, lines, at, Instant::now());
    }
    let rest = rest.to_owned();
    let cmd = cmd.to_owned();
    Timer::single_shot(done, move || {
        // 窗口关了就到此为止。
        let (Some(w), Some(a)) = (ui.upgrade(), app.upgrade()) else {
            return;
        };
        run(&w, &a, &cmd, &rest);
        step(ui, app, lines, at + 1);
    });
}

fn run(ui: &AppWindow, app: &Rc<RefCell<App>>, cmd: &str, rest: &str) {
    let n: Vec<f32> = rest
        .split_whitespace()
        .filter_map(|v| v.parse().ok())
        .collect();
    let p = || LogicalPosition::new(n[0], n[1]);
    let send = |e: E| ui.window().dispatch_event(e);
    let press = |text: SharedString| {
        stage::struck();
        crate::focus::keep(ui);
        crate::focus::check_soon(ui);
        send(E::KeyPressed { text: text.clone() });
        send(E::KeyReleased { text });
    };
    let button = Button::Left;
    // 真鼠标动、按的时候，main.rs 里也会告诉玻璃。
    let at = || [f64::from(n[0]), f64::from(n[1])];
    let down = || {
        stage::pointer(at());
        send(E::PointerMoved { position: p() });
        stage::down(at());
        send(E::PointerPressed {
            position: p(),
            button,
        });
        ui.window().request_redraw();
    };
    let up = || {
        stage::pointer(at());
        stage::up();
        send(E::PointerReleased {
            position: p(),
            button,
        });
        ui.window().request_redraw();
    };
    let click = || {
        crate::focus::pointed();
        down();
        up();
    };
    match cmd {
        "open" => app.borrow_mut().open(rest.as_ref()),
        // 一起拖进来的几个，用竖线隔开。
        "drop" => {
            for p in rest.split('|') {
                app.borrow_mut().dropped(p.as_ref());
            }
        }
        "light" => {
            use slint::winit_030::{WinitWindowAccessor, winit::window::Theme};
            let on = rest == "on";
            // 窗口后面的云母也跟着换。
            let theme = if on { Theme::Light } else { Theme::Dark };
            ui.window().with_winit_window(|w| w.set_theme(Some(theme)));
            ui.invoke_use_light(on);
        }
        // 当作有、没有屏幕阅读器开着。
        "hear" => {
            crate::aloud::who::pretend(rest == "on");
            app.borrow_mut().look_for_reader();
        }
        // 当作 Windows 的动画效果开着、关着。
        "moves" => {
            crate::calm::pretend(rest == "on");
            ui.global::<crate::P>().set_still(crate::calm::still());
        }
        // 当作拖着文件停在窗口上。
        "hover" => ui.set_hovering(rest == "on"),
        // 当作显卡驱动重置了。
        "reset" => crate::anew::lose(),
        // 量一量显卡；后面有数的，当作量出来只用得起 1 折射、2 毛玻璃、3 不透明。
        "weigh" => match n.first() {
            None => app.borrow().weigh_glass(),
            Some(style) => {
                crate::glass::pretend(*style as u8);
                app.borrow_mut().tick();
            }
        },
        // 之后的 down、move、up 当作手指（on）还是鼠标。
        "finger" => crate::touch::pretend(rest == "on"),
        "key" => press(key(rest)),
        "ctrl" | "shift" | "alt" => {
            let held = match cmd {
                "ctrl" => Key::Control,
                "shift" => Key::Shift,
                _ => Key::Alt,
            };
            let held = SharedString::from(char::from(held));
            send(E::KeyPressed { text: held.clone() });
            // 后面写着坐标的，是按着它点一下。
            if n.len() == 2 {
                click();
            } else {
                press(key(rest));
            }
            send(E::KeyReleased { text: held });
        }
        // 在有光标的地方写一段字。
        "type" => rest.chars().for_each(|c| press(c.into())),
        "move" => {
            // 真鼠标动的时候，main.rs 里也会叫这一声。
            app.borrow().stirred();
            stage::pointer(at());
            send(E::PointerMoved { position: p() });
            ui.window().request_redraw();
        }
        "click" => click(),
        "double" => {
            click();
            click();
        }
        "triple" => {
            click();
            click();
            click();
        }
        "right" => {
            let button = Button::Right;
            send(E::PointerPressed {
                position: p(),
                button,
            });
            send(E::PointerReleased {
                position: p(),
                button,
            });
        }
        "down" => down(),
        "up" => up(),
        "wheel" => send(E::PointerScrolled {
            position: p(),
            delta_x: 0.0,
            delta_y: n[2],
        }),
        "set" => {
            let (id, v) = rest.split_once(' ').unwrap_or((rest, "0"));
            if crate::settings::find(id).is_none() {
                println!("!! 没有这项设置：{id}");
            }
            app.borrow_mut().set_option(id, v.parse().unwrap_or(0));
        }
        // 拔掉选定的声音设备，再插回来。
        "unplug" | "plug" => {
            use crate::sound::{MISSING, UNPLUGGED};
            let out = cmd == "unplug";
            MISSING.store(out, std::sync::atomic::Ordering::Relaxed);
            UNPLUGGED.store(out, std::sync::atomic::Ordering::Relaxed);
        }
        // 界面的线程上出错，和不是 Rust 的地方出错。
        "panic" => panic!("检查用的出错"),
        "fault" => {
            #[allow(unsafe_code)]
            // SAFETY: 就是要它出错，好看看有没有留下记录。
            unsafe {
                std::ptr::null_mut::<u8>().write_volatile(1);
            }
        }
        "press" => app.borrow_mut().press_option(rest),
        "restore" => app.borrow_mut().restore_option(rest),
        "panel" => app.borrow_mut().bar_controls(rest != "on"),
        "away" => app.borrow_mut().window_sized(0.0, 0.0, false, rest == "on"),
        "size" => ui.window().set_size(LogicalSize::new(n[0], n[1])),
        "stall" => {
            let (last, most) = IDLE.with(|i| i.replace((Some(Instant::now()), Duration::ZERO)));
            let most = most.max(last.map_or(Duration::ZERO, |l| l.elapsed()));
            println!("{rest:<14} 界面最长停了 {:.0} ms", most.as_secs_f64() * 1e3);
        }
        "state" => println!("{rest:<14} {}", app.borrow().describe()),
        "snap" => match ui.window().take_snapshot() {
            Ok(b) => save(rest, &b),
            Err(e) => println!("截图失败：{e}"),
        },
        // 最后一步送给屏幕的数值（线性的光，1 是 80 尼特），存成 PFM。
        "shine" => {
            crate::shine::peek::ask(rest);
            ui.window().request_redraw();
        }
        "quit" => {
            let _ = slint::quit_event_loop();
        }
        _ => {}
    }
}

fn key(name: &str) -> SharedString {
    let k = match name {
        "right" => Key::RightArrow,
        "left" => Key::LeftArrow,
        "up" => Key::UpArrow,
        "down" => Key::DownArrow,
        "pagedown" => Key::PageDown,
        "pageup" => Key::PageUp,
        "home" => Key::Home,
        "end" => Key::End,
        "esc" => Key::Escape,
        "tab" => Key::Tab,
        "backtab" => Key::Backtab,
        "delete" => Key::Delete,
        "f3" => Key::F3,
        "f5" => Key::F5,
        "f7" => Key::F7,
        "f10" => Key::F10,
        "menu" => Key::Menu,
        "f11" => Key::F11,
        "enter" => Key::Return,
        "space" => return " ".into(),
        c => return c.into(),
    };
    char::from(k).into()
}

/// 存成 PAM，ffmpeg 能读。
pub fn save(path: &str, b: &slint::SharedPixelBuffer<slint::Rgba8Pixel>) {
    let mut out = format!(
        "P7\nWIDTH {}\nHEIGHT {}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n",
        b.width(),
        b.height()
    )
    .into_bytes();
    out.extend_from_slice(b.as_bytes());
    if let Err(e) = std::fs::write(path, out) {
        println!("存不了截图 {path}：{e}");
    }
}
