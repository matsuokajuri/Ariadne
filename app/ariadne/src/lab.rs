//! 检查玻璃：`ariadne --lab 录像.json 底图.png 输出目录`。
//!
//! 录像是原来那个展示网站上录下来的（`检查资料/工具/look/gltrace.py`）：每块玻璃在哪，什么时候动了
//! 鼠标、按了键，每一帧是第几毫秒。这里在同样的地方放同样的玻璃，照着走一遍，把录像里拍了照的那
//! 几帧也拍下来，两边逐个像素比。

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use serde_json::Value;
use slint::winit_030::winit::dpi::PhysicalPosition;
use slint::winit_030::winit::platform::windows::WindowAttributesExtWindows;
use slint::{ComponentHandle, ModelRc, Timer, VecModel};

use crate::glass::stage::{self, Look};
use crate::glass::surface::Surface;
use crate::glass::tabs::Slot;
use crate::glass::{makes, view::Rgb};
use crate::{G, Lab, LabPane, Of};

type Any = Box<dyn std::error::Error>;

fn n(v: &Value) -> f64 {
    v.as_f64().unwrap_or(0.0)
}

fn all(v: &Value) -> Vec<f64> {
    v.as_array()
        .map(|a| a.iter().map(n).collect())
        .unwrap_or_default()
}

fn rgb(v: &Value) -> Rgb {
    [n(&v[0]), n(&v[1]), n(&v[2])]
}

struct Film {
    told: Value,
    out: PathBuf,
    /// 录像里的编号 → 这里的编号。
    ids: BTreeMap<u64, i32>,
    panes: Rc<VecModel<LabPane>>,
    /// 后来出现的，和录像里它们的编号。
    late: Rc<VecModel<LabPane>>,
    born: Vec<u64>,
    look: Look,
    dpr: f64,
    view: [f64; 2],
}

pub fn run(args: &[String]) -> Result<(), Any> {
    let [film, back, out] = args else {
        return Err("--lab film.json back.png folder".into());
    };
    let told: Value = serde_json::from_str(&std::fs::read_to_string(film)?)?;
    let (config, _) = crate::gpu::start(false)?;
    std::mem::forget(config.clone());
    slint::BackendSelector::new()
        .require_wgpu_30(config)
        .with_winit_window_attributes_hook(|a| {
            a.with_active(false)
                .with_skip_taskbar(true)
                .with_position(PhysicalPosition::new(-20_000, -20_000))
        })
        .select()?;
    stage::install();
    let ui = Lab::new()?;
    stage::wire(&ui);
    ui.global::<crate::P>().set_liquid(true);
    ui.global::<crate::P>().set_bends(true);
    ui.set_back(slint::Image::load_from_path(back.as_ref())?);
    let film = Rc::new(RefCell::new(Film::new(told, out.into())));
    let mut f = film.borrow_mut();
    let [w, h] = f.view;
    ui.window()
        .set_size(slint::LogicalSize::new(w as f32, h as f32));
    ui.set_panes(ModelRc::from(Rc::clone(&f.panes)));
    ui.set_late(ModelRc::from(Rc::clone(&f.late)));
    ui.invoke_paint(f.look.dark);
    f.set_up();
    drop(f);
    let weak = ui.as_weak();
    // 窗口出来、画过一次以后再开始。
    Timer::single_shot(Duration::from_millis(400), move || {
        if let Some(ui) = weak.upgrade()
            && let Err(e) = film.borrow_mut().play(&ui)
        {
            println!("!! {e}");
        }
        let _ = slint::quit_event_loop();
    });
    ui.run()?;
    stage::uninstall();
    Ok(())
}

impl Film {
    fn new(told: Value, out: PathBuf) -> Film {
        let dark = told["dark"].as_bool().unwrap_or(true);
        let view = all(&told["view"]);
        Film {
            dpr: n(&told["dpr"]),
            view: [view[0], view[1]],
            look: Look {
                dark,
                accent: [0x32, 0x91, 0xff].map(|v| f64::from(v) / 255.0),
                ..Look::default()
            },
            told,
            out,
            ids: BTreeMap::new(),
            panes: Rc::default(),
            late: Rc::default(),
            born: Vec::new(),
        }
    }

    /// 摆好玻璃，按录像里第一次画它们用的数决定是什么做的。
    fn set_up(&mut self) {
        let shapes = self.told["shapes"].as_array().cloned().unwrap_or_default();
        let how = self.told["opening"].as_i64().unwrap_or(2) as f32;
        let bottom = self.told["bottom"] == true;
        for (i, s) in (1..).zip(&shapes) {
            let g = |k: &str| n(&s[k]) as f32;
            let of = match s["of"].as_str().unwrap_or_default() {
                "card" => Of::Card,
                "dialog" => Of::Dialog,
                "toast" => Of::Toast,
                "track" => Of::Track,
                "tabs" => Of::Tabs,
                "trigger" => Of::Trigger,
                "slider" => Of::Slider,
                "switch" => Of::Switch,
                "check" => Of::Check,
                _ => Of::Button,
            };
            self.ids.insert(s["id"].as_u64().unwrap_or(0), i * 2);
            self.look.page = rgb(&s["surface"]);
            self.panes.push(LabPane {
                of,
                id: i * 2,
                x: g("x"),
                y: g("y"),
                w: g("w"),
                h: g("h"),
                radius: g("r"),
                a: if of == Of::Trigger { how } else { g("value") },
                b: if of == Of::Trigger && bottom {
                    1.0
                } else {
                    0.0
                },
                shown: 1.0,
                scale: 1.0,
            });
        }
    }

    /// 对话框、提示条后来才出现，这一刻在哪、多大、几分。
    fn come(&mut self, l: &Value) {
        let Some(id) = l[2].as_u64() else { return };
        let (at, size) = (all(&l[3]), all(&l[4]));
        let of = match self.told["late"].as_str() {
            Some("dialog") if size[1] > 90.0 => Of::Dialog,
            Some("toast") if size[1] > 40.0 => Of::Toast,
            _ => Of::Button,
        };
        let i = self.born.iter().position(|b| *b == id);
        let i = i.unwrap_or_else(|| {
            self.born.push(id);
            self.late.push(LabPane::default());
            self.born.len() - 1
        });
        let f = |v: f64| v as f32;
        use slint::Model;
        self.late.set_row_data(
            i,
            LabPane {
                of,
                id: 1000 + 2 * i as i32,
                x: f(at[0] + at[2] / 2.0 - size[0] / 2.0),
                y: f(at[1] + at[3] / 2.0 - size[1] / 2.0),
                w: f(size[0]),
                h: f(size[1]),
                radius: f(n(&l[6]).min(size[0] / 2.0).min(size[1] / 2.0)),
                a: 0.0,
                b: 0.0,
                shown: f(n(&l[5])),
                scale: f(at[2] / size[0].max(1.0)),
            },
        );
    }

    /// 窗口画过一次了，引擎里有了这些玻璃；照录像改成它们本来的材料。
    fn dress(&mut self) {
        let shapes = self.told["shapes"].as_array().cloned().unwrap_or_default();
        // 第一次画过，引擎里才有它们。
        self.frame(0.0);
        for s in &shapes {
            let Some(id) = self.ids.get(&s["id"].as_u64().unwrap_or(0)) else {
                continue;
            };
            let id = *id as u32;
            stage::reach(|e| {
                if let Some(v) = e.views.get_mut(&id) {
                    if let Some(tint) = s["tint"].as_f64() {
                        (v.make.surface, v.make.tint) = (Surface::Liquid, tint);
                    }
                    if s["of"] == "card" {
                        v.make = makes::card(0.5, self.look.dark);
                    }
                }
                if let Some(t) = e.tabs.get_mut(&id) {
                    t.slots = s["slots"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|s| {
                            let c = all(s);
                            Slot {
                                x: c[0],
                                y: c[1],
                                w: c[2],
                                h: c[3],
                                r: (c[4] < c[2].min(c[3]) / 2.0 - 0.5).then_some(c[4]),
                                off: false,
                            }
                        })
                        .collect();
                    t.vertical = t.slots.first().map(|s| s.y) != t.slots.last().map(|s| s.y);
                    t.color = rgb(&s["color"]);
                    t.surface = rgb(&s["surface"]);
                    t.kind = Surface::Hybrid;
                    t.select(s["pick"].as_u64().map(|v| v as usize), false);
                }
            });
        }
    }

    fn frame(&self, ms: f64) -> bool {
        stage::set_clock(Some(ms / 1e3));
        // 录像里的面板是按原网站的时刻来的，没有晚一帧。
        stage::reach(|e| {
            for (p, _) in e.popups.values_mut() {
                p.late = false;
            }
        });
        stage::frame(self.dpr, self.view, self.look, false)
    }

    fn play(&mut self, ui: &Lab) -> Result<(), Any> {
        let log = self.told["log"].as_array().cloned().unwrap_or_default();
        self.dress();
        let shots = all(&self.told["shots"]);
        let g = ui.global::<G>();
        let begun = log.first().map_or(0.0, |l| n(&l[0]));
        if let Some(l) = log.iter().find(|l| l[1] == "pointermove") {
            stage::pointer([n(&l[2]), n(&l[3])]);
        }
        for i in 0..400 {
            if !self.frame(begun - 5000.0 + f64::from(i) * 11.0) {
                break;
            }
        }
        let ids = self.ids.clone();
        let mine = |v: &Value| v.as_u64().and_then(|v| ids.get(&v)).copied();
        println!("对应 {ids:?}");
        let mut running = false;
        let mut panel = None;
        let mut grabbed = None;
        for (i, l) in log.iter().enumerate() {
            let t = n(&l[0]);
            stage::set_clock(Some(t / 1e3));
            if l[1]
                .as_str()
                .is_some_and(|k| k.starts_with("pointer") && k != "pointermove")
            {
                println!("{t:.0} {} {:?}", l[1], mine(&l[4]));
            }
            let at = [n(&l[2]), n(&l[3])];
            let host = mine(&l[4]);
            match l[1].as_str().unwrap_or_default() {
                "pointermove" => {
                    stage::pointer(at);
                    if let Some(id) = grabbed {
                        g.invoke_drag(id);
                    }
                    running = true;
                }
                "pointerenter" => {
                    if let Some(id) = host {
                        g.invoke_hover(id, true);
                    }
                    running = true;
                }
                "pointerleave" => {
                    if let Some(id) = host {
                        g.invoke_hover(id, false);
                    }
                    running = true;
                }
                "pointerdown" => {
                    // 松手时网页补发的那一下不算。
                    let again = log[..i]
                        .iter()
                        .rev()
                        .take_while(|x| x[1] != "tick")
                        .any(|x| x[1] == "pointerup");
                    if !again {
                        grabbed = self.under(at);
                        if let Some(id) = grabbed.filter(|_| host.is_none()) {
                            g.invoke_hover(id, true);
                        }
                        stage::down(at);
                        if let Some(id) = grabbed {
                            g.invoke_grab(id);
                        }
                        let on = |p: &LabPane| {
                            let (x, y) = (at[0] as f32, at[1] as f32);
                            x > p.x && x < p.x + p.w && y > p.y && y < p.y + p.h
                        };
                        if let Some((id, p)) = panel.as_ref().filter(|(_, p)| on(p)) {
                            g.invoke_choice(*id, p.w - 2.0 * p.a, 40.0);
                        }
                    }
                    running = true;
                }
                "pointerup" => {
                    if let Some(id) = grabbed.take() {
                        g.invoke_drop(id, true);
                        if host.is_none() {
                            g.invoke_hover(id, false);
                        }
                    }
                    stage::up();
                    running = true;
                }
                "pick" => {
                    if let Some(id) = mine(&l[2]) {
                        let i = l[3].as_i64().unwrap_or(-1) as i32;
                        g.invoke_pick(id, i, true);
                        running = true;
                    }
                }
                "value" => {
                    if let Some(id) = mine(&l[2]) {
                        g.invoke_value(id, n(&l[3]) as f32);
                        running = true;
                    }
                }
                "open" => {
                    let b = all(&l[4]["at"]);
                    if b[2] > 2.0 {
                        panel = self.open(ui, l, &b);
                    }
                    running = true;
                }
                "late" => {
                    self.come(l);
                    running = true;
                }
                "dim" => ui.set_dim(n(&l[2]) as f32),
                "tick" => {
                    if running {
                        running = self.frame(t);
                    }
                    if shots.iter().any(|s| (s - t).abs() < 0.01) {
                        let b = ui.window().take_snapshot()?;
                        let to = self.out.join(format!("{t:.0}.pam"));
                        crate::script::save(&to.to_string_lossy(), &b);
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// 这里有一个能拖的。
    fn under(&self, at: [f64; 2]) -> Option<i32> {
        let shapes = self.told["shapes"].as_array()?;
        let s = shapes.iter().rev().find(|s| {
            let g = |k: &str| n(&s[k]);
            let kind = s["of"].as_str().unwrap_or_default();
            matches!(kind, "slider" | "switch" | "check" | "tabs")
                && at[0] >= g("x")
                && at[0] <= g("x") + g("w")
                && at[1] >= g("y")
                && at[1] <= g("y") + g("h")
        })?;
        self.ids.get(&s["id"].as_u64()?).copied()
    }

    /// 面板开了、关了，或者挪了地方。
    fn open(&mut self, ui: &Lab, l: &Value, b: &[f64]) -> Option<(i32, LabPane)> {
        let shapes = self.told["shapes"].as_array()?;
        let main = shapes.iter().find(|s| s["main"] == true)?;
        let trigger = *self.ids.get(&main["id"].as_u64()?)?;
        let list = all(&l[4]["list"]);
        let g = ui.global::<G>();
        if l[3] == true {
            g.invoke_open(trigger);
        } else {
            g.invoke_shut(trigger);
        }
        let p = LabPane {
            of: Of::Panel,
            id: trigger + 1,
            x: b[0] as f32,
            y: b[1] as f32,
            w: b[2] as f32,
            h: b[3] as f32,
            radius: n(&l[4]["r"]) as f32,
            a: list.first().copied().unwrap_or(0.0) as f32,
            b: n(&l[4]["n"]) as f32,
            shown: 1.0,
            scale: 1.0,
        };
        use slint::Model;
        let last = self.panes.row_count() - 1;
        if self.panes.row_data(last).is_some_and(|q| q.of == Of::Panel) {
            self.panes.set_row_data(last, p.clone());
        } else {
            self.panes.push(p.clone());
        }
        // 画一次，面板才有位置。
        let _ = ui.window().take_snapshot();
        Some((trigger + 1, p))
    }
}
