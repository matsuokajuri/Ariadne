//! Ariadne，聚合播放器，后端用 Specular 的解码和播放引擎。
// 自动检查要在命令行里打印结果，平时不带黑窗口。
#![cfg_attr(not(feature = "script"), windows_subsystem = "windows")]
#![feature(alloc_error_hook)]

#[macro_use]
extern crate ariadne_lang;

mod aloud;
mod anew;
mod app;
mod axes;
mod calm;
mod cells;
mod crash;
mod cue;
mod desk;
mod disc;
mod editors;
mod faces;
mod files;
mod films;
mod focus;
mod frame;
mod gate;
mod glass;
mod glide;
mod gpu;
mod hls;
mod input;
mod keys;
#[cfg(feature = "script")]
mod lab;
mod loader;
mod lyrics;
mod media;
mod memory;
mod motion;
mod notes;
mod numbers;
mod opens;
mod plan;
mod playing;
mod press;
mod reader;
mod roll;
mod room;
mod scene;
#[cfg(feature = "script")]
mod script;
mod seek;
mod settings;
mod sharp;
mod shell;
mod shine;
mod signs;
mod sleeve;
mod slots;
mod sound;
mod strip;
mod subs;
mod text;
mod tone;
mod touch;
mod tracks;
mod update;
mod upscale;
mod view;
mod voices;
mod words;

use ariadne_read::pixels;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use slint::winit_030::winit::dpi::PhysicalPosition;
use slint::winit_030::winit::event::{MouseButton, TouchPhase, WindowEvent};
use slint::winit_030::winit::window::Theme;
use slint::winit_030::{EventResult, WinitWindowAccessor};
use slint::{ComponentHandle, GraphicsAPI, RenderingState};

slint::include_modules!();

/// Slint 启动时会另外把所有显卡查两遍，看是不是只有软件模拟的；有的驱动查一遍就要一百多毫秒。
/// `gpu::start` 已经查过，用它自己的开关跳过。
#[allow(unsafe_code)]
fn skip_second_probe() {
    // SAFETY: `main` 一开头就调用，这时没有别的线程，不会有谁同时在读写环境变量。
    unsafe { std::env::set_var("SLINT_WGPU_CPU", "1") };
}

/// 启动时要打开的文件，可能有好几个；自动检查时写在脚本后面。
fn given() -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    if cfg!(feature = "script") && all.first().is_some_and(|a| a.as_os_str() == "--script") {
        all.drain(..all.len().min(2));
    }
    all
}

/// 谁都不认识的文件，看 ffmpeg 认不认识。
fn other(
    source: &Arc<specular_core::Source>,
    how: ariadne_read::Guess,
) -> Option<specular_decode::Result<Arc<dyn specular_decode::Session>>> {
    use ariadne_codecs::any;
    use ariadne_read::Guess;
    // 天文数据没有画面时，它会给出一张 1×1 的空图。
    if source.bytes().starts_with(b"SIMPLE  =") {
        return None;
    }
    let fits = match how {
        // 源代码、配置文件的头几个字，碰巧像它认识的格式（`#define` 像 XBM）。
        Guess::Sure => !is_words(source) && any::recognises(source, true),
        Guess::Maybe => any::recognises(source, false),
        Guess::Film => any::has_picture(source),
    };
    if fits { any::open(source) } else { None }
}

/// 内容是普通的文字，不是用文字写的图。
fn is_words(source: &specular_core::Source) -> bool {
    use specular_subs::charset::{is_stray, mostly_utf8};
    let b = source.bytes();
    let head = &b[..b.len().min(4096)];
    // 不从一个字的中间断开。
    let line = head.iter().rposition(|b| *b == b'\n');
    let head = line.map_or(head, |n| &head[..=n]);
    if head.iter().any(|b| is_stray(*b)) {
        return false;
    }
    if !mostly_utf8(head) && !ariadne_read::is_code(source.path()) {
        return false;
    }
    let text = String::from_utf8_lossy(head);
    let text = text.trim_start_matches('\u{feff}').trim_start();
    // XBM：先写宽和高，再写每个点。
    let xbm = || {
        let mut names = text
            .lines()
            .filter_map(|l| l.trim().strip_prefix("#define"));
        let mut size = |end| {
            let line = names.next().unwrap_or_default();
            let mut w = line.split_whitespace();
            w.next().is_some_and(|n| n.ends_with(end))
                && w.next().is_some_and(|n| n.parse::<u32>().is_ok())
        };
        size("width") && size("height") && text.contains("_bits")
    };
    let picture = text.starts_with("/* XPM")
        || text.starts_with("! XPM")
        || text.starts_with("YUV4MPEG2")
        || matches!(
            text.as_bytes(),
            [b'P', b'1'..=b'3', b' ' | b'\t' | b'\r' | b'\n', ..]
        );
    !picture && !xbm()
}

/// 没改过的窗口多大，和 `app.slint` 里的一致。
const USUAL: (f32, f32) = (1180.0, 780.0);

/// 视频能不能交给显卡解码：环境变量说了不行就不行，再看设置。
fn hardware() -> bool {
    std::env::var_os("ARIADNE_SOFTWARE_DECODE").is_none() && settings::now().gpu
}

/// MIDI 用设置里选的音色库；没有选、文件又不在，就用曲子旁边的，再没有就用自带的。
fn use_soundfont() {
    // 四十兆放在程序文件里，用到哪一段系统才读哪一段。许可证在同一个文件夹。
    let own_sounds = include_bytes!("../sounds/MuseScore_General.sf3");
    specular_video::synth_sound::set_own_soundfont("MuseScore General", own_sounds);
    let own = PathBuf::from(&settings::now().soundfont);
    specular_video::synth_sound::set_soundfont(Some(own).filter(|p| p.is_file()));
}

/// 界面里写着的文字换成现在的语言，连同字体。
fn wear_words(ui: &AppWindow) {
    let words = ui.global::<T>();
    ui.global::<Flow>().set_rtl(ariadne_lang::current().rtl);
    words.set_font(ariadne_lang::current().font.into());
    words.set_lang(ariadne_lang::index() as i32);
    use_fallbacks();
}

/// 界面字体里没有的汉字、假名和谚文用哪些字体，前面的优先。
///
/// 不指定的话，系统只给一个字体，而且按 Windows 的语言给：日文字体里没有的简体字会显示成方框。
fn use_fallbacks() {
    use slint::fontique_012::{fontique, shared_collection};
    // 雅黑里简体、繁体和日文汉字都有，一行字不会一半一个样子。
    let han = [
        "Microsoft YaHei UI",
        "Microsoft JhengHei UI",
        "Yu Gothic UI",
        "Malgun Gothic",
        "SimSun-ExtB",
        "MingLiU-ExtB",
    ];
    let kana = ["Yu Gothic UI", "Microsoft YaHei UI"];
    let mut fonts = shared_collection();
    for (script, names) in [
        (b"Hani", &han[..]),
        (b"Hira", &kana),
        (b"Kana", &kana),
        (b"Hang", &["Malgun Gothic"]),
    ] {
        let ids: Vec<_> = names.iter().filter_map(|n| fonts.family_id(n)).collect();
        let script = fontique::Script::from_bytes(*script);
        fonts.set_fallbacks(fontique::FallbackKey::new(script, None), ids.into_iter());
    }
}

/// 拖着文件来了、走了、松手了。系统说这些的时候界面可能正忙着，等它空下来再动。
#[cfg(windows)]
fn drags(
    ui: &slint::Weak<AppWindow>,
    app: &std::rc::Weak<std::cell::RefCell<app::App>>,
    what: frame::Drag,
) {
    let (ui, app) = (ui.clone(), app.clone());
    let _ = slint::spawn_local(async move {
        let (Some(ui), Some(app)) = (ui.upgrade(), app.upgrade()) else {
            return;
        };
        ui.set_hovering(matches!(what, frame::Drag::Over));
        if let frame::Drag::Dropped(files) = what {
            let mut a = app.borrow_mut();
            files.iter().for_each(|f| a.dropped(f));
        }
    });
}

/// 窗口四周的细线和圆角，跟着它是不是占满屏幕或者贴着边。
fn outline(ui: &slint::Weak<AppWindow>) {
    if let Some(ui) = ui.upgrade() {
        let (rim, round) = frame::outline(ui.window());
        ui.set_rim(rim);
        ui.set_round(round);
    }
}

/// 窗口里的位置，从像素换成界面的单位。
fn on_page(w: &slint::Window, at: PhysicalPosition<f64>) -> [f64; 2] {
    let unit = f64::from(w.scale_factor().max(0.1));
    [at.x / unit, at.y / unit]
}

/// 画之前让玻璃走一步。
fn step_glass(ui: &AppWindow) {
    let p = ui.global::<P>();
    if p.get_liquid() {
        let unit = f64::from(ui.window().scale_factor().max(0.1));
        let size = ui.window().size();
        let size = [size.width, size.height].map(|v| f64::from(v) / unit);
        glass::stage::frame(unit, size, glass::look(&p), p.get_still());
    }
}

fn main() -> std::process::ExitCode {
    settings::load();
    ariadne_lang::set(settings::now().language());
    crash::guarded(run)
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let set = settings::now();
    // 解码的子进程到这里就不再往下走；它出错由这边善后，不算程序出错。
    ariadne_read::host();
    ariadne_codecs::host();
    anew::begin();
    let given = given();
    #[cfg(feature = "script")]
    {
        let args: Vec<String> = std::env::args().skip(1).collect();
        if args.first().is_some_and(|a| a == "--lab") {
            return lab::run(&args[1..]);
        }
    }
    // 显卡驱动重置后重新启动的，原来的那个正在退出，不交给它。
    if !anew::again() && gate::pass(&given, set.single == 1) {
        return Ok(());
    }
    skip_second_probe();
    crash::watch();
    room::watch();
    specular_video::install();
    ariadne_read::install();
    ariadne_codecs::install();
    ariadne_read::also(other);
    // 视频交给显卡的解码器：省 CPU，也省内存。它不认识的编码会自动退回软件解码。
    specular_hwdec::set_enabled(hardware());
    ariadne_read::set_taste(set.setting());
    use_soundfont();
    ariadne_read::review::set_markup(set.changes == 1);
    // 好几个的话，从名字最靠前的开始看。
    let first = given
        .iter()
        .min_by(|a, b| files::natural(&files::name(a), &files::name(b)));
    if let Some(p) = first {
        loader::ahead(p);
    }
    // 找显卡解码器要一百毫秒，趁准备窗口时在后台做，第一个视频就不用等。
    let probe = || {
        specular_thread::spawn("ariadne-hwdec", || {
            specular_hwdec::probe();
        });
    };
    // 界面也用 DX12 时放在开显卡之后：两边同时初始化同一个驱动，反而互相等。
    let mica = frame::mica();
    if !mica {
        probe();
    }
    // 超分要和 D3D11 共用贴图，界面得走 DX12。
    let (config, glass) = gpu::start(mica || set.vsr).map_err(crash::no_screen)?;
    if mica {
        probe();
    }
    // 设置里关掉云母，只是窗口不透；显卡还走同一条路，换成 Vulkan 就问不到显示器的 HDR 了。
    let own = glass && mica;
    let glass = own && set.mica;
    let kept = memory::Memory::load(memory::Memory::place());
    let at = kept.spot().filter(|_| set.window == 0);
    let kept = kept.window().filter(|_| set.window == 0);
    let big = kept.is_some_and(|k| k.2);
    // Slint 把设备存在线程局部变量里，退出时才释放，而 wgpu 那时已不能工作，会崩溃。
    // 多留一份引用，设备就不会在那时释放，随进程一起由系统回收。
    std::mem::forget(config.clone());
    slint::BackendSelector::new()
        .require_wgpu_30(config)
        .with_winit_window_attributes_hook(move |a| frame::attributes(a, own, glass, big, at))
        .select()
        .map_err(crash::no_screen)?;
    shine::install();
    glass::install();
    let ui = AppWindow::new().map_err(crash::no_screen)?;
    ariadne_read::sweep();
    specular_thread::spawn("ariadne-opens", || {
        if let Err(e) = opens::follow() {
            eprintln!("无法更新文件关联：{e}");
        }
    });
    ui.global::<P>().set_glass(glass);
    glass::stage::wire(&ui);
    if let Some((w, h, _)) = kept {
        ui.window().set_size(slint::LogicalSize::new(w, h));
    }
    if let Some(on) = set.light() {
        ui.invoke_use_light(on);
    }
    let weak = ui.as_weak();
    ui.global::<Keys>()
        .on_now(move |text, _| match weak.upgrade() {
            Some(ui) => keys::now(ui.get_desk(), &text).into(),
            None => text,
        });
    ui.global::<Keys>().on_told(|text| keys::told(&text).into());
    let words = ui.global::<T>();
    words.on_look(|_, text| ariadne_lang::look(&text).into());
    words.on_fill(|text, value| ariadne_lang::fill_one(&text, &value).into());
    wear_words(&ui);
    let app = app::App::new(&ui);

    macro_rules! on {
        ($hook:ident, |$a:ident $(, $arg:ident)*| $body:expr) => {
            on!(@ ui, $hook, $a, ($($arg),*), $body)
        };
        ($part:ident . $hook:ident, |$a:ident $(, $arg:ident)*| $body:expr) => {
            on!(@ ui.global::<$part>(), $hook, $a, ($($arg),*), $body)
        };
        (@ $on:expr, $hook:ident, $a:ident, ($($arg:ident),*), $body:expr) => {{
            let app = Rc::clone(&app);
            $on.$hook(move |$($arg),*| {
                let mut $a = app.borrow_mut();
                $body
            });
        }};
    }
    on!(on_act, |a, name| a.button(&name));
    on!(on_key, |a, text, ctrl, alt, shift| a
        .key(&text, ctrl, alt, shift));
    on!(on_key_up, |a, text| a.key_up(&text));
    on!(Keys.on_pressed, |a, text, ctrl, alt, shift| a
        .key(&text, ctrl, alt, shift));
    let weak = ui.as_weak();
    ui.global::<Keys>().on_back(move || {
        if let Some(ui) = weak.upgrade() {
            ui.invoke_back_to_keys();
        }
    });
    let weak = ui.as_weak();
    ui.global::<Keys>().on_walk(move |by| {
        if let Some(ui) = weak.upgrade() {
            focus::walk(&ui, by);
        }
    });
    let weak = ui.as_weak();
    ui.global::<Keys>().on_turned(move |menu| {
        if let Some(ui) = weak.upgrade() {
            focus::turned(&ui, menu);
        }
    });
    let stirred = Rc::clone(&app);
    ui.on_stirred(move || stirred.borrow().stirred());
    let weak = ui.as_weak();
    ui.on_hide_pointer(move |away| {
        if let Some(ui) = weak.upgrade() {
            frame::hide_pointer(ui.window(), away);
        }
    });
    let weak = ui.as_weak();
    ui.on_window_menu(move |x, y| frame::ask_menu(&weak, x, y));
    on!(on_wheel, |a, dx, dy, x, y, ctrl| a.wheel(
        dx,
        dy,
        (x, y),
        ctrl
    ));
    on!(on_press, |a, x, y, right, more| a.press(x, y, right, more));
    on!(on_drag, |a, dx, dy, slide| a.drag(dx, dy, slide));
    on!(on_release, |a| a.release());
    on!(on_pinch, |a, by, dx, dy, x, y| a.pinch(by, dx, dy, (x, y)));
    on!(on_click, |a, x, y, right| a.click(x, y, right));
    on!(on_double_click, |a| a.double_click());
    on!(on_resized, |a| a.resized());
    on!(on_play_track, |a, row| a.play_track(row));
    on!(on_hover_time, |a, f| a.hover_time(f));
    on!(on_scrub, |a, f| a.scrub(f));
    on!(on_seek, |a, f| a.seek(f));
    on!(on_set_volume, |a, v| a.set_volume(v));
    on!(on_pick_speed, |a, i| a.pick_speed(i));
    on!(on_pick_sub, |a, i| a.pick_sub(i));
    on!(on_pick_voice, |a, i| a.pick_voice(i));
    on!(on_pick_lyric, |a, i| a.pick_lyric(i));
    on!(on_pick_chapter, |a, i| a.pick_chapter(i));
    on!(on_pick_part, |a, i| a.pick_tab(i));
    on!(on_pick_way, |a, i| a.pick_way(i));

    on!(Doc.on_set_flow, |a, i| a.set_flow(i));
    on!(Doc.on_set_fit, |a, i| a.set_fit(i));
    on!(Doc.on_set_tone, |a, i| a.set_tone(i));
    on!(Doc.on_set_letters, |a, i| a.set_letters(i));
    on!(Doc.on_go, |a, text| a.go_typed(&text));
    on!(Doc.on_go_page, |a, n| a.go_thumb(n));
    on!(Doc.on_scroll_to, |a, f| a.scroll_to(f));
    on!(Doc.on_try_out, |a| a.try_out());

    on!(Find.on_typed, |a, text| a.find_typed(&text));
    on!(Find.on_step, |a, forward| a.find_step(forward));
    on!(Find.on_close, |a| a.close_find());
    on!(Find.on_picked, |a, what| a.page_does(&what));
    on!(Lock.on_go, |a, text| a.unlock(&text));
    on!(Coding.on_pick, |a, i| a.pick_coding(i));
    on!(Edit.on_pick, |a, i| a.pick_editor(i));
    on!(Edit.on_other, |a| a.other_editor());
    on!(Edit.on_usual, |a| a.usual_editor());
    on!(Tune.on_set, |a, what, by| a.tune(&what, by));
    on!(Tune.on_act, |a, name| a.button(&name));

    on!(Cells.on_press, |a, x, y, more| a.press_cell((x, y), more));
    on!(Cells.on_release, |a, x, y| a.release_cell((x, y)));
    on!(Cells.on_hover, |a, x, y| a.hover_cell((x, y)));
    on!(Cells.on_menu, |a, x, y| a.cell_menu((x, y)));
    on!(Cells.on_stretch, |a, x, y| a.stretch_cells((x, y)));
    on!(Cells.on_edge_hover, |a, x| a
        .on_table(|g, ui| g.edge_hover(ui, x)));
    on!(Cells.on_edge_press, |a, x, more| a
        .on_table(|g, ui| g.edge_press(ui, x, more)));
    on!(Cells.on_edge_drag, |a, x| a
        .on_table(|g, ui| g.edge_drag(ui, x)));
    on!(Cells.on_edge_drop, |a| a.on_table(|g, ui| g.edge_drop(ui)));
    on!(Cells.on_edge_fit, |a, x| a
        .on_table(|g, ui| g.edge_fit(ui, x)));
    on!(Cells.on_row_press, |a, y, more| a
        .on_table(|g, ui| g.row_press(ui, y, more)));
    on!(Cells.on_row_drag, |a, y| a
        .on_table(|g, ui| g.row_press(ui, y, true)));
    on!(Cells.on_scroll_x, |a, f| a
        .on_table(|g, ui| g.bar(ui, f, false)));
    on!(Cells.on_scroll_y, |a, f| a
        .on_table(|g, ui| g.bar(ui, f, true)));

    on!(Remarks.on_pick, |a, i| a.pick_note(i));
    on!(Remarks.on_copy, |a, i| a.copy_note(i));
    on!(Remarks.on_show_changes, |a, on| a.show_changes(on));

    on!(Side.on_toggle_rail, |a| a.toggle_rail());
    on!(Side.on_pick_rail, |a, i| a.pick_rail(i));
    on!(Side.on_toggle_panel, |a, i| a.toggle_panel(i));
    on!(Side.on_pick_tab, |a, i| a.pick_tab(i));
    on!(Side.on_cut_to, |a, f| a.cut_to(f, 0));
    on!(Side.on_act_to, |a, f| a.act_to(f));
    on!(Side.on_pick_film, |a, i| a.pick_film(i));
    on!(Side.on_film_wheel, |a, d| a.film_wheel(d));
    on!(Side.on_set_window, |a, c, w| a.set_window(c, w));
    on!(Side.on_pick_window, |a, i| a.pick_window(i));
    on!(Side.on_pick_light, |a, i| a.pick_light(i));
    on!(Side.on_set_light, |a, x, y| a.set_light(x, y, false));
    on!(Side.on_set_lamp, |a, x, y| a.set_light(x, y, true));
    on!(Side.on_hovered, |a, x, y| a.hovered(x, y));

    // 用鼠标改的，键盘停着的框就收起来。
    macro_rules! by_hand {
        ($on:ident, |$a:ident $(, $x:ident)*| $e:expr) => {
            on!(Options.$on, |$a $(, $x)*| {
                $a.let_go();
                $e
            });
        };
    }
    by_hand!(on_pick_tab, |a, i| a.pick_options(i));
    on!(Options.on_dive, |a| a.aim_first());
    on!(Options.on_typed, |a| a.search_options());
    by_hand!(on_set, |a, id, v| a.set_option(&id, v));
    by_hand!(on_step, |a, id, by| a.step_option(&id, by));
    by_hand!(on_press, |a, id| a.press_option(&id));
    by_hand!(on_restore, |a, id| a.restore_option(&id));
    by_hand!(on_tune, |a, i, v| a.tune_band(i, v));
    on!(Options.on_close, |a| a.back_options());
    on!(Options.on_land, |a, id, part| a.land(&id, part));

    let weak = ui.as_weak();
    gate::when_handed(move || {
        let _ = weak.upgrade_in_event_loop(|ui| ui.invoke_wake());
    });

    sharp::set_dark(ui.get_dark_ui());
    on!(on_theme_changed, |a| a.themed());
    on!(on_wake, |a| a.tick());

    // 显卡设备在第一次绘制前才有；之后每次绘制前更新卷帘和三维画面。
    let hook = Rc::clone(&app);
    let weak = ui.as_weak();
    ui.window().set_rendering_notifier(move |state, api| {
        let Ok(mut a) = hook.try_borrow_mut() else {
            return;
        };
        match (state, api) {
            (RenderingState::RenderingSetup, GraphicsAPI::WGPU30 { device, queue, .. }) => {
                // 画出第一帧要编译界面的着色器，得几百毫秒。窗口的背景是系统画的，先亮出来。
                if let Some(ui) = weak.upgrade().filter(|_| glass) {
                    ui.window().with_winit_window(|w| w.set_visible(true));
                }
                if let Some(ui) = weak.upgrade() {
                    let p = ui.global::<P>();
                    if p.get_liquid() {
                        glass::prepare(device, p.get_bends());
                    }
                }
                a.gpu = Some(gpu::Gpu::new(device.clone(), queue.clone()));
            }
            (RenderingState::BeforeRendering, _) => {
                if let Some(ui) = weak.upgrade() {
                    step_glass(&ui);
                }
                a.paint();
            }
            // 玻璃还在动，接着画下一帧。
            (RenderingState::AfterRendering, _) => {
                if let Some(ui) = weak.upgrade()
                    && ui.global::<P>().get_liquid()
                    && glass::stage::again()
                {
                    ui.window().request_redraw();
                }
            }
            _ => {}
        }
    })?;

    // 拖文件进来；鼠标在窗口里任何地方动，全屏的控件都出来。
    let hook = Rc::clone(&app);
    let mut pointer = (f64::MIN, f64::MIN);
    let weak = ui.as_weak();
    let mut fresh = true;
    let mut was_big = false;
    ui.window().on_winit_window_event(move |w, e| {
        if std::mem::take(&mut fresh) {
            w.with_winit_window(|w| {
                #[cfg(windows)]
                if own {
                    frame::outfit(w, glass);
                }
                frame::snap_layouts(w);
                #[cfg(windows)]
                frame::watch_drags(w, {
                    let (weak, app) = (weak.clone(), Rc::downgrade(&hook));
                    move |d| drags(&weak, &app, d)
                });
                frame::fit_screen(w);
            });
            outline(&weak);
        }
        if matches!(e, WindowEvent::Moved(_))
            && let Ok(mut a) = hook.try_borrow_mut()
        {
            a.window_moved(frame::spot(w));
        }
        if matches!(e, WindowEvent::Resized(_) | WindowEvent::Moved(_)) {
            outline(&weak);
            // 贴到屏幕边上时，系统要等这条消息走完才算它贴上了，过后再看一次。
            let weak = weak.clone();
            let _ = slint::invoke_from_event_loop(move || outline(&weak));
        }
        match e {
            // Windows 上由 `frame/drag.rs` 接。
            WindowEvent::DroppedFile(p) => {
                if let Some(ui) = weak.upgrade() {
                    ui.set_hovering(false);
                }
                hook.borrow_mut().dropped(p);
            }
            // 几个文件一起拖着，每个都报一次。
            WindowEvent::HoveredFile(_) | WindowEvent::HoveredFileCancelled => {
                if let Some(ui) = weak.upgrade() {
                    ui.set_hovering(matches!(e, WindowEvent::HoveredFile(_)));
                }
            }
            WindowEvent::Resized(s) => {
                // 要问系统的窗口：界面库自己记的那份，要等这里走完才更新，还是上一次的。
                let (big, away) = w
                    .with_winit_window(|w| (w.is_maximized(), w.is_minimized() == Some(true)))
                    .unwrap_or_default();
                if !away {
                    if let Some(ui) = weak.upgrade() {
                        ui.set_fills_screen(big);
                    }
                    if std::mem::replace(&mut was_big, big) && !big {
                        w.with_winit_window(frame::fit_screen);
                    }
                }
                if let Ok(mut a) = hook.try_borrow_mut() {
                    let unit = w.scale_factor().max(0.1);
                    let size = (s.width as f32 / unit, s.height as f32 / unit);
                    a.window_sized(size.0, size.1, big, away || s.width == 0);
                    a.window_moved(frame::spot(w));
                }
            }
            // 系统换了深浅，界面说了跟着它才跟着。
            WindowEvent::ThemeChanged(t) if settings::now().theme == 0 => {
                if let Some(ui) = weak.upgrade() {
                    ui.invoke_use_light(*t == Theme::Light);
                }
            }
            // Windows 会在鼠标没动时也报告位置。
            WindowEvent::CursorMoved { position, .. } if (position.x, position.y) != pointer => {
                pointer = (position.x, position.y);
                hook.borrow().stirred();
                // 玻璃边上的光跟着鼠标走。
                glass::stage::pointer(on_page(w, *position));
                w.request_redraw();
            }
            WindowEvent::CursorLeft { .. } => {
                glass::stage::pointer_gone();
                w.request_redraw();
            }
            WindowEvent::ModifiersChanged(m) => {
                let m = m.state();
                input::hold(m.control_key(), m.alt_key(), m.shift_key());
            }
            WindowEvent::Focused(false) => {
                if let Some(ui) = weak.upgrade() {
                    ui.set_active(false);
                    // 切到别的窗口去了，弹出的菜单不留着。
                    ui.set_menu(0);
                }
                if let Ok(mut a) = hook.try_borrow_mut() {
                    a.let_flash_go();
                }
            }
            WindowEvent::Focused(true) => {
                if let Some(ui) = weak.upgrade() {
                    ui.set_active(true);
                    // 可能刚去系统设置里换过。
                    ui.global::<P>().set_still(calm::still());
                    glass::dress(&ui.global::<P>());
                }
                if let Ok(mut a) = hook.try_borrow_mut() {
                    a.look_for_reader();
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                touch::mouse();
                focus::pointed();
                if *button == MouseButton::Left {
                    if state.is_pressed() {
                        glass::stage::down(on_page(w, PhysicalPosition::from(pointer)));
                    } else {
                        glass::stage::up();
                    }
                    w.request_redraw();
                }
                let side = matches!(button, MouseButton::Back | MouseButton::Forward);
                if side
                    && state.is_pressed()
                    && let Ok(mut a) = hook.try_borrow_mut()
                {
                    a.side_button(*button == MouseButton::Back);
                }
            }
            WindowEvent::Touch(t) => {
                touch::finger(t);
                focus::pointed();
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
            WindowEvent::KeyboardInput { event, .. } => {
                let down = event.state.is_pressed();
                input::struck(event.physical_key, down, event.repeat);
                if down {
                    glass::stage::struck();
                }
                if let Some(ui) = weak.upgrade().filter(|_| down) {
                    focus::keep(&ui);
                    focus::check_soon(&ui);
                }
            }
            _ => {}
        }
        EventResult::Propagate
    });

    #[cfg(feature = "script")]
    if std::env::args_os().nth(1).as_deref() == Some("--script".as_ref()) {
        let file = std::env::args_os().nth(2);
        let file = file.ok_or(t!("--script 后面要有脚本文件"))?;
        script::start(&ui, &app, &std::fs::read_to_string(file)?);
    }
    app.borrow_mut().begin(given);
    app.borrow().await_update();
    #[cfg(not(feature = "script"))]
    {
        // 等第一个文件打开了再量显卡，不和它抢。
        let hook = Rc::clone(&app);
        slint::Timer::single_shot(std::time::Duration::from_secs(3), move || {
            hook.borrow_mut().weigh_glass();
        });
    }
    let done = ui.run();
    gate::close();
    shine::uninstall();
    glass::uninstall();
    // 用着用着画不出来了，也是显卡设备的事。
    let lost = anew::lost() || done.is_err() && app.borrow().gpu.is_some();
    if !lost {
        done?;
    }
    app.borrow_mut().quit();
    ariadne_read::tidy();
    if lost && !anew::start() {
        return Err(crash::no_screen(t!("显卡驱动程序已停止响应")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_is_no_picture() {
        let words =
            |name: &str, b: &[u8]| is_words(&specular_core::Source::from_vec(name, b.to_vec()));
        assert!(words(
            "a.c",
            b"#define _CRT_SECURE_NO_WARNINGS\n#include <stdio.h>\n"
        ));
        assert!(words("b.h", b"#define WIDTH 10\n#define HEIGHT 20\n"));
        assert!(words("c.c", b"#define A \"\xd6\xd0\xce\xc4\"\n"));
        let bits = b"#define a_width 8\n#define a_height 1\nstatic char a_bits[] = {0x01};\n";
        for (name, b) in [
            ("a.xbm", &bits[..]),
            ("a.xpm", b"/* XPM */\nstatic char *a[] = {"),
            ("a.ppm", b"P3\n1 1\n255\n1 2 3\n"),
            ("a.y4m", b"YUV4MPEG2 W2 H2 F1:1\nFRAME\nPPPPPP"),
            ("a.bin", b"\0\x01abc"),
        ] {
            assert!(!words(name, b), "{name}");
        }
    }
}
