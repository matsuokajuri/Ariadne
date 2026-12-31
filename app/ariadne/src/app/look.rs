//! 图片、三维模型、图纸、地图、断层扫描：缩放、挪动、换个样子看、量一量。

use ariadne_read::lights::{self, Light};
use ariadne_read::{Window, lonlat, trim};
use specular_decode::Session;
use specular_decode::drawing::specular_measure::P;
use specular_decode::geo::GeoRef;

use super::*;
use crate::app::play::fine;
use crate::scene::Scene;

/// 转台一秒转多少弧度：四十秒一圈，看得清又不晕。
const SPIN: f64 = std::f64::consts::TAU / 40.0;
/// 一层层放时，一层停多久；文件自己说了就听它的。
const LAYER: Duration = Duration::from_millis(80);
/// 名字最多读多少个：几百张图纸的，后面的就只有编号。
const NAMES: u32 = 400;

/// CT 片常看的几种窗口：窗位、窗宽。
const CT: [(ariadne_lang::Key, f64, f64); 5] = [
    (key!("肺窗"), -600.0, 1500.0),
    (key!("纵隔窗"), 40.0, 350.0),
    (key!("腹部窗"), 40.0, 400.0),
    (key!("骨窗"), 300.0, 1500.0),
    (key!("脑窗"), 40.0, 80.0),
];

impl App {
    // --- 刚打开 ---

    /// `fresh`：不是同一个文件重新读的，缩放照设置里说的来。
    pub(super) fn open_picture(&mut self, fresh: bool) {
        let Some(item) = &self.item else { return };
        let ui = self.ui();
        // 会动的图片。
        if item.desk == Desk::Picture && item.session.animation().is_some() {
            match Playing::new(&item.session, false, false, None, None, None, self.waker()) {
                Ok(p) => self.playing = p,
                Err(e) => self.toast(&ariadne_read::reason(&e.to_string())),
            }
            ui.set_can_play(self.playing.is_some());
        } else if item.desk == Desk::Scan {
            ui.set_can_play(item.pages > 1);
        } else if item.clip.is_some() {
            ui.set_can_play(true);
        }
        self.show_windows();
        let set = settings::now();
        self.start_long(fresh);
        if self.desk() == Desk::Picture && set.photo_fit == 1 && self.show.is_none() && fresh {
            let s = self.space();
            if (self.view.is_fit() || self.view.is_wide()) && s.fit() < 1.0 {
                let top = if s.is_long() { 0.0 } else { s.win.1 / 2.0 };
                self.view.zoom_to(1.0, (s.win.0 / 2.0, top), s);
            }
        }
        if self.desk() == Desk::Model && set.spin && self.spinning.is_none() {
            self.toggle_spin();
        }
    }

    /// 能不能当长图看：从顶上开始，按宽度看。
    fn can_be_long(&self) -> bool {
        self.desk() == Desk::Picture
            && self.show.is_none()
            && settings::now().photo_long
            && self.space().is_long()
    }

    /// 换了内容：是长图就从顶上开始看。`fresh`：缩放还没有定下来。
    pub(super) fn start_long(&mut self, fresh: bool) {
        let can = self.can_be_long();
        if can && fresh && self.view.is_fit() {
            self.view.set_wide(self.space());
        } else if !can && self.view.is_wide() {
            self.view.set_fit();
        }
        self.long = can && !self.view.is_fit();
        self.slide.stop();
    }

    /// 同一份里换了一页（一层、一张图纸、图标的另一个尺寸）：视角、缩放、图层都留着。
    pub(super) fn turned(&mut self, mut l: Loaded) {
        if let Some(old) = self.item.take() {
            self.stale |= l.sheet.is_some();
            l.like(&old);
            l.shade = old.shade;
            l.note = old.note;
            l.lacks = old.lacks;
        }
        if l.torn && l.lacks.is_empty() {
            l.lacks.push(ariadne_read::torn().to_owned());
            self.ui().set_lacks(l.lacks.join("\n").into());
        }
        self.drop_detail();
        self.level = None;
        self.plain = l.scene.is_some();
        self.ui().set_backdrop(l.alpha);
        self.lay_under(l.light);
        self.item = Some(l);
        if self.view.is_wide() {
            self.view.set_fit();
        }
        self.start_long(true);
        self.show_page();
        self.show_ways();
        self.layout();
        self.arrive_spot();
    }

    /// 第几页、这一页叫什么。
    pub(super) fn show_page(&self) {
        let Some(l) = &self.item else { return };
        let ui = self.ui();
        ui.set_page_at(l.page as i32);
        ui.set_page_count(l.pages as i32);
        ui.set_page_name(l.label.as_str().into());
        ui.global::<Side>().set_tab_at(l.page as i32);
        if desk::reads(l.desk) || desk::plays(l.desk) {
            return;
        }
        let at = self.chapters.iter().rposition(|&p| p <= l.page);
        ui.set_chapter_at(at.map_or(-1, |i| i as i32));
        ui.invoke_reveal_page();
    }

    /// 几个部分各叫什么、多大：图层和尺寸列在右边，图纸和数据排在底下。
    pub(super) fn name_parts(&mut self) {
        let Some(l) = self.item.as_ref().filter(|l| {
            l.pages > 1
                && matches!(
                    l.desk,
                    Desk::Picture | Desk::Model | Desk::Drawing | Desk::Map
                )
        }) else {
            return;
        };
        let Some(doc) = l.doc.clone() else { return };
        let count = l.pages;
        // 名字要一份份打开才知道，先用编号顶着。
        self.parts_named((0..count).map(|n| (numbered(n), String::new())).collect());
        let (visit, cancel) = (self.visit, self.visiting.clone());
        self.work("ariadne-parts", move || {
            let mut v = Vec::new();
            for n in 0..count {
                if cancel.is_cancelled() {
                    return None;
                }
                let leaf = (n < NAMES).then(|| loader::leaf(&doc, n).ok()).flatten();
                v.push(leaf.map_or_else(|| (numbered(n), String::new()), |s| named(&*s, n)));
            }
            Some(Reply::Parts(visit, v))
        });
    }

    pub(super) fn parts_named(&mut self, names: Vec<(String, String)>) {
        let ui = self.ui();
        if self.desk() == Desk::Picture {
            ui.set_parts(choices(names.into_iter().map(|(name, size)| Choice {
                text: name.into(),
                note: size.into(),
                ..Choice::default()
            })));
        } else {
            let names = names.into_iter().map(|(n, _)| n.into());
            ui.global::<Side>()
                .set_tabs(ModelRc::new(VecModel::from_iter(names)));
        }
    }

    // --- 换一页 ---

    /// 去第 `n` 页。拖着走时一路上要去很多页：解完一页再去最新要的那页，画面跟着手走。
    pub(super) fn go_page(&mut self, n: u32) {
        if let Some(r) = &mut self.reader {
            r.stop();
            r.strip.go(n);
            r.words.head_for(crate::words::Due::Head(n), false);
            return self.layout();
        }
        self.fetch(n, false);
    }

    pub(super) fn fetch(&mut self, n: u32, again: bool) {
        let Some((doc, page)) = self
            .item
            .as_ref()
            .and_then(|i| Some((i.doc.clone()?, i.page)))
        else {
            return;
        };
        if self.loading {
            // 正在打开别的文件时不算。
            if self.going.is_some() {
                self.want = Some(n);
                self.going = Some(n);
            }
        // 解上一次的时候，明暗又调过的，也要重来。
        } else if n != page || again || self.shade != self.drawn {
            self.going = Some(n);
            self.drawn = self.shade;
            self.start(Job::Page(doc, n, self.shade));
        }
    }

    /// 一层层往下、往上走。
    pub(super) fn step_slices(&mut self, d: i64) {
        let Some(i) = self.item.as_ref().filter(|i| i.pages > 1) else {
            return;
        };
        let at = i64::from(self.going.unwrap_or(i.page));
        let to = (at + d).clamp(0, i64::from(i.pages) - 1);
        if to == at {
            return self.toast(if d > 0 {
                t!("已经是最后一层")
            } else {
                t!("已经是第一层")
            });
        }
        self.go_page(to as u32);
    }

    /// 自己一层层放，到头再从头来。
    pub(super) fn toggle_cine(&mut self) {
        self.cine = !self.cine;
        self.ui().set_playing(self.cine);
        if self.cine {
            self.step_cine();
        } else {
            self.step_timer.stop();
        }
    }

    fn step_cine(&mut self) {
        let Some(i) = self.item.as_ref().filter(|_| self.cine) else {
            return;
        };
        let (page, pages) = (i.page, i.pages);
        let own = i.doc.as_ref().and_then(|d| {
            let t = d.cine_timing()?;
            t.get(page as usize % t.len().max(1)).copied()
        });
        let wait = own.filter(|d| !d.is_zero()).unwrap_or(LAYER);
        if !self.loading {
            self.go_page((page + 1) % pages);
        }
        self.after(&self.step_timer, wait, App::step_cine);
    }

    // --- 明暗窗口 ---

    fn shade_range(&self) -> Option<(Window, (f64, f64))> {
        let (own, range) = self.item.as_ref()?.shade?;
        match self.shade {
            Some(Shade::Window(w)) => Some((w, range)),
            _ => Some((own, range)),
        }
    }

    /// 常用的几种：片子自己的（没写的自动定）、全部范围，CT 还有各部位的。
    fn windows(&self) -> Vec<(&'static str, Option<Window>)> {
        let Some((_, (low, high))) = self.item.as_ref().and_then(|i| i.shade) else {
            return Vec::new();
        };
        let medical = self.item.as_ref().and_then(|i| i.session.medical());
        let named = medical.is_some_and(|m| m.modality.is_some());
        let mut v = vec![
            (
                if named {
                    t!("文件默认")
                } else {
                    t!("自动")
                },
                None,
            ),
            (
                t!("全部范围"),
                Some(Window {
                    center: (low + high) / 2.0,
                    width: (high - low).max(1.0),
                }),
            ),
        ];
        // 研究用的格式不写是哪种片子；从空气的 -1000 到骨头的几百，只有 CT 是这样。
        let ct = match medical.and_then(|m| m.modality.as_deref()) {
            Some(m) => m == "CT",
            None => low <= -900.0 && high >= 600.0,
        };
        if ct {
            let ct = |(name, center, width): (ariadne_lang::Key, _, _)| {
                (name.text(), Some(Window { center, width }))
            };
            v.extend(CT.map(ct));
        }
        v
    }

    pub(super) fn show_windows(&self) {
        let ui = self.ui();
        let side = ui.global::<Side>();
        let Some((w, (low, high))) = self.shade_range() else {
            side.set_has_window(false);
            side.set_window_text(slint::SharedString::default());
            return;
        };
        let long = (high - low).max(1.0);
        side.set_has_window(true);
        side.set_window_center(((w.center - low) / long) as f32);
        side.set_window_width((w.width / long) as f32);
        side.set_window_text(
            format!(
                "{}  {}",
                tf!("窗位 {value}", value = trim(w.center, 0)),
                tf!("窗宽 {value}", value = trim(w.width, 0))
            )
            .into(),
        );
        side.set_windows(choices(self.windows().into_iter().map(|(name, to)| {
            Choice {
                text: name.into(),
                note: to
                    .map_or_else(String::new, |w| {
                        format!("{} / {}", trim(w.center, 0), trim(w.width, 0))
                    })
                    .into(),
                on: self.shade == to.map(Shade::Window),
                ..Choice::default()
            }
        })));
    }

    fn reshade(&mut self, to: Option<Shade>) {
        self.shade = to;
        self.show_windows();
        self.show_light();
        if let Some(i) = &self.item {
            self.fetch(self.going.unwrap_or(i.page), true);
        }
    }

    pub fn pick_window(&mut self, row: i32) {
        let to = usize::try_from(row)
            .ok()
            .and_then(|i| self.windows().get(i).copied());
        if let Some((_, to)) = to {
            self.reshade(to.map(Shade::Window));
        }
    }

    /// 拖滑块：窗位、窗宽各是整个范围的几分之几。
    pub fn set_window(&mut self, center: f32, width: f32) {
        if let Some((_, (low, high))) = self.shade_range() {
            let long = (high - low).max(1.0);
            self.reshade(Some(Shade::Window(Window {
                center: low + f64::from(center) * long,
                width: (f64::from(width) * long).max(1.0),
            })));
        }
    }

    // --- 换个方向的光 ---

    pub(super) fn has_light(&self) -> bool {
        let still = self.item.as_ref().filter(|i| i.scene.is_none());
        still.is_some_and(|i| lights::has(&*i.session))
    }

    fn light(&self) -> Light {
        match self.shade {
            Some(Shade::Light(l)) => l,
            _ => Light::default(),
        }
    }

    pub(super) fn show_light(&self) {
        let ui = self.ui();
        let side = ui.global::<Side>();
        let has = self.has_light();
        if has != side.get_has_light() {
            side.set_has_light(has);
        }
        if !has {
            return;
        }
        // 图转过来看，灯也跟着转。
        let own = self.light();
        let seen = Light {
            azimuth: (own.azimuth + 90.0 * f32::from(self.turns)).rem_euclid(360.0),
            ..own
        };
        let (x, y) = seen.at();
        side.set_light_x(x);
        side.set_light_y(y);
        side.set_light_azimuth(seen.azimuth / 360.0);
        side.set_light_height(seen.height / 90.0);
        let told = |v: f32| slint::format!("{}°", v.round());
        side.set_light_azimuth_text(told(seen.azimuth));
        side.set_light_height_text(told(seen.height));
        let all = lights::WAYS.iter().enumerate();
        side.set_lights(choices(
            all.map(|(i, (_, name))| choice(name.text(), i == own.way, None)),
        ));
    }

    pub fn pick_light(&mut self, way: i32) {
        if let Some(way) = usize::try_from(way).ok().filter(|_| self.has_light()) {
            let own = self.light();
            self.reshade(Some(Shade::Light(Light { way, ..own })));
        }
    }

    /// 灯挪到圆盘的这儿；`polar` 说的是方位和高度各是全程的几分之几。
    pub fn set_light(&mut self, a: f32, b: f32, polar: bool) {
        if !self.has_light() {
            return;
        }
        let mut own = self.light();
        own.azimuth += 90.0 * f32::from(self.turns);
        if polar {
            (own.azimuth, own.height) = (a * 360.0, (b * 90.0).clamp(0.0, 90.0));
        } else {
            own.put(a, b);
        }
        own.azimuth = (own.azimuth - 90.0 * f32::from(self.turns)).rem_euclid(360.0);
        self.reshade(Some(Shade::Light(own)));
    }

    // --- 换个样子看 ---

    pub(super) fn show_ways(&mut self) {
        self.show_cut();
        let mut rows: Vec<(Option<Pick>, Choice)> = Vec::new();
        let line = || (None, Choice::default());
        let item = self.item.as_ref();
        if let Some(s) = item.and_then(|i| i.scene.as_ref()) {
            rows.extend(s.ways().into_iter().map(|w| match w {
                Some(r) => (Some(Pick::Way(r.way)), choice(&r.name, r.on, r.ink)),
                None => line(),
            }));
        } else if let Some(s) = item.and_then(|i| i.sheet.as_ref()) {
            if let Some(on) = s.thick() {
                rows.push((Some(Pick::Thick), choice(t!("显示线宽"), on, None)));
            }
            let layers = s.layers();
            // 只有一层就没什么可选的。
            if layers.len() > 1 {
                if !rows.is_empty() {
                    rows.push(line());
                }
                let all = layers.iter().all(|l| l.shown);
                rows.push((Some(Pick::AllLayers), choice(t!("全部图层"), all, None)));
                rows.push(line());
                rows.extend(layers.iter().map(|l| {
                    (
                        Some(Pick::Layer(l.index)),
                        choice(&l.name, l.shown, Some(l.color)),
                    )
                }));
            }
        } else if self.probes() {
            self.ask_overs();
            if self.overs.frame.is_some() {
                let on = !self.overs.hide_axes;
                rows.push((Some(Pick::Axes), choice(t!("坐标轴"), on, None)));
            }
            let all = self.overs.all.iter();
            rows.extend(all.map(|(o, on)| (Some(Pick::Over(*o)), choice(o.name(), *on, None))));
        } else if let Some(r) = self.roll().filter(|r| r.voices.len() > 1) {
            let on = |channel: u8| self.faded >> channel & 1 == 0;
            let all = r.voices.iter().all(|v| on(v.channel));
            rows.push((Some(Pick::AllLayers), choice(t!("全部声部"), all, None)));
            rows.push(line());
            rows.extend(r.voices.iter().map(|v| {
                let mut c = choice(v.name, on(v.channel), Some(v.color));
                c.note = tf!("{n} 个音", n = v.notes).into();
                (Some(Pick::Channel(v.channel)), c)
            }));
        }
        let (ways, rows): (Vec<_>, Vec<_>) = rows.into_iter().unzip();
        let ui = self.ui();
        // 原地改勾选，长列表滚到哪儿就停在哪儿。
        let old = ui.get_ways();
        if old.row_count() == rows.len() && !rows.is_empty() {
            for (i, r) in rows.into_iter().enumerate() {
                if old.row_data(i).as_ref() != Some(&r) {
                    old.set_row_data(i, r);
                }
            }
        } else {
            ui.set_ways(choices(rows.into_iter()));
        }
        self.ways = ways;
    }

    pub fn pick_way(&mut self, row: i32) {
        let way = usize::try_from(row)
            .ok()
            .and_then(|i| self.ways.get(i).copied().flatten());
        let (Some(way), Some(item)) = (way, &mut self.item) else {
            return;
        };
        match (way, &mut item.scene, &mut item.sheet) {
            (Pick::Way(w), Some(s), _) => s.pick(w),
            (Pick::Layer(i), _, Some(s)) => s.toggle(i),
            (Pick::AllLayers, _, Some(s)) => s.toggle_all(),
            (Pick::Thick, _, Some(s)) => s.toggle_thick(),
            (Pick::Channel(c), ..) => self.faded ^= 1 << c,
            (Pick::Over(o), ..) => self.pick_over(Some(o)),
            (Pick::Axes, ..) => self.pick_over(None),
            (Pick::AllLayers, ..) => self.faded = if self.faded == 0 { u16::MAX } else { 0 },
            _ => return,
        }
        if self.item.as_ref().is_some_and(|i| i.sheet.is_some()) {
            self.stale = true;
            self.sharpen();
            self.find_again();
        }
        self.show_ways();
        self.layout();
    }

    /// 剖切的滑杆：几格、停在哪儿。
    pub(super) fn show_cut(&self) {
        let scene = self.item.as_ref().and_then(|i| i.scene.as_ref());
        let (all, at, text) = scene.and_then(Scene::cut).unwrap_or_default();
        let ui = self.ui();
        let side = ui.global::<Side>();
        side.set_cut_count(all as i32);
        side.set_cut_at(at as i32);
        side.set_cut_text(text.into());
    }

    /// 剖切挪几格。
    pub(super) fn step_cut(&mut self, d: i64) {
        let Some((all, at, _)) = self.scene().and_then(|s| s.cut()) else {
            return;
        };
        self.cut_to((i64::from(at) + d) as f32 / (all - 1).max(1) as f32, d);
    }

    /// 滑杆拖到了几分之几处；`way` 不是 0 时是按键挪的，到头了说一声。
    pub fn cut_to(&mut self, f: f32, way: i64) {
        let Some(s) = self.scene() else { return };
        let all = s.cut().map_or(1, |c| c.0);
        let moved = s.cut_to((f * (all - 1) as f32).round() as i64);
        if !moved && way != 0 {
            let told = s.at_the_end();
            return self.toast(told);
        }
        self.show_cut();
        self.ui().window().request_redraw();
    }

    pub(super) fn is_cut(&self) -> bool {
        let scene = self.item.as_ref().and_then(|i| i.scene.as_ref());
        scene.is_some_and(|s| s.cut().is_some())
    }

    /// 模型自带的动画放到哪儿了。
    pub(super) fn show_act(&self) {
        let scene = self.item.as_ref().and_then(|i| i.scene.as_ref());
        let ui = self.ui();
        let side = ui.global::<Side>();
        let Some((s, (at, all))) = scene.and_then(|s| Some((s, s.act_at()?))) else {
            side.set_acts(false);
            return;
        };
        side.set_acts(true);
        side.set_acting(s.acts() == Some(true));
        side.set_act_at((at.as_secs_f64() / all.as_secs_f64().max(1e-6)) as f32);
        side.set_act_now(fine(at, all).into());
        side.set_act_all(fine(all, all).into());
    }

    pub fn act_to(&mut self, f: f32) {
        let Some(s) = self.scene() else { return };
        s.act_to(f64::from(f));
        self.ui().window().request_redraw();
    }

    /// 模型自带的动画：停住、接着放。没有动画的返回假。
    pub(super) fn toggle_act(&mut self) -> bool {
        let Some(on) = self.scene().and_then(|s| s.acts()) else {
            return false;
        };
        if let Some(s) = self.scene() {
            s.act_on(!on);
        }
        self.show_act();
        self.ui().window().request_redraw();
        true
    }

    /// 转台：模型自己慢慢转，再按一下停住。
    pub(super) fn toggle_spin(&mut self) {
        let on = self.spinning.is_none();
        self.spinning = on.then(Instant::now);
        self.ui().global::<Side>().set_spinning(on);
        self.show_ways();
        self.ui().window().request_redraw();
    }

    /// 转个直角看，只是显示，文件不动。
    pub(super) fn rotate(&mut self) {
        let Some(item) = &self.item else { return };
        if desk::reads(item.desk) {
            // PDF 整份转过来重新排，还停在这一页。
            if ariadne_read::can_turn(&*item.session)
                && let Some(path) = self.path().cloned()
            {
                ariadne_read::turn(&path, ariadne_read::turns(&path) + 1);
                self.reflow();
            }
            return;
        }
        self.turns = (self.turns + 1) % 4;
        self.ui().set_turns(self.turns.into());
        self.ruler = None;
        self.drop_detail();
        self.level = None;
        self.view.set_fit();
        self.start_long(true);
        self.layout();
    }

    // --- 摆画面 ---

    pub(super) fn space(&self) -> Space {
        let ui = self.ui();
        let set = settings::now();
        let sf = ui.window().scale_factor().max(0.1);
        let (size, grow) = self.item.as_ref().map_or(((1.0, 1.0), false), |i| {
            let k = if i.paper { 1.0 } else { 1.0 / sf };
            // 放映时小图也放大一些，但不放到糊。
            let show = self.show.is_some() && i.size.0 * 3.0 >= ui.get_area_w() * sf;
            let own = i.desk == Desk::Picture && set.photo_grow == 1;
            ((i.size.0 * k, i.size.1 * k), i.grow || show || own)
        });
        let deep = self.item.as_ref().is_some_and(|i| i.sheet.is_some());
        Space {
            content: if self.turns % 2 == 1 {
                (size.1, size.0)
            } else {
                size
            },
            win: (ui.get_area_w().max(1.0), ui.get_area_h().max(1.0)),
            grow,
            over: self.desk() == Desk::Video && set.fill == 1,
            max: if deep { MAX_DEEP } else { MAX_ZOOM },
        }
    }

    /// 按当前缩放摆好画面，并换上清晰度合适的一级。
    pub(super) fn lay_picture(&mut self, ui: &AppWindow) {
        let (w, h) = self.space().win;
        if let Some(scene) = self.scene() {
            // 三维画面铺满整个区域，由 `paint` 按镜头画。
            scene.refit((w, h));
            ui.set_pic_x(0.0);
            ui.set_pic_y(0.0);
            ui.set_pic_w(w);
            ui.set_pic_h(h);
            ui.set_zoom(format!("{:.0}%", scene.zoom() * 100.0).into());
            ui.window().request_redraw();
            return;
        }
        if self.item.is_none() {
            return;
        }
        let s = self.space();
        let r = self.view.rect(s);
        ui.set_pic_x(r.x);
        ui.set_pic_y(r.y);
        ui.set_pic_w(r.w);
        ui.set_pic_h(r.h);
        ui.set_zoom(format!("{:.0}%", self.percent(s)).into());
        self.show_slide(ui, s);
        self.watch_detail();
        self.show_ruler();
        self.show_spots();
        self.show_overs();
        self.show_axes();
        self.show_scale();
        self.follow_size();
        // 停着的视频，字幕自己跟着画面走；在放的下一帧就跟上了。
        if self.playing.as_ref().is_some_and(|p| !p.is_playing()) {
            self.follow_subs(Instant::now(), None);
        }
        let Some(item) = &self.item else { return };
        // 视频和动图由播放器给画面，Flash 动画放起来以后也是。
        if self.flash.is_some() {
            self.fit_flash();
        }
        let live = self.flash.as_ref().is_some_and(|f| f.last.is_some());
        if item.levels.is_empty() || self.playing.is_some() || live {
            return;
        }
        let need = self.across(r.w, r.h) * ui.window().scale_factor();
        let level = item
            .levels
            .iter()
            .rposition(|l| l.width() as f32 >= need * 0.999)
            .unwrap_or(0);
        if self.level != Some(level) {
            self.level = Some(level);
            // 开着 HDR 就用留着高光的那张。
            let glow = item.glow.get(level).filter(|_| shine::wide());
            self.lit = glow
                .zip(self.gpu.as_ref())
                .map(|(g, gpu)| gpu.upload_glow(g));
            shine::look(glow.filter(|_| self.lit.is_some()).map(|g| g.most));
            let lit = self.lit.as_ref().map(|l| Image::try_from(l.texture()));
            ui.set_picture(match lit {
                Some(Ok(i)) => i,
                _ => loader::image(item.levels[level].clone()),
            });
            ui.set_has_picture(true);
        }
    }

    /// 长图右边的滚动条，和右键菜单里“1”那个键会做什么。
    fn show_slide(&self, ui: &AppWindow, s: Space) {
        ui.set_long(self.long);
        ui.set_goes_wide(self.can_be_long() && !self.view.is_wide() && s.wide() < 1.0);
        if self.long {
            let (hidden, at) = self.view.rest(s);
            let doc = ui.global::<Doc>();
            doc.set_value(at);
            doc.set_portion(s.win.1 / (s.win.1 + hidden));
            doc.set_hint(slint::SharedString::default());
        }
    }

    /// 画面没转以前的宽。
    fn across(&self, w: f32, h: f32) -> f32 {
        if self.turns % 2 == 1 { h } else { w }
    }

    /// 此刻放大到百分之几。
    fn percent(&self, s: Space) -> f32 {
        let free = self.item.as_ref().is_some_and(|i| i.free);
        self.view.zoom(s) / if free { s.fit() } else { 1.0 } * 100.0
    }

    /// 看得见的那一块（物理像素），左右、上下各多出窗口的几分之几。
    fn place(&self, spare: (f64, f64)) -> Option<Part> {
        let s = self.space();
        let r = self.view.rect(s);
        let unit = f64::from(self.ui().window().scale_factor().max(0.1));
        let px = |v: f32| f64::from(v) * unit;
        // 从标题栏、侧栏这些玻璃底下过的也看得见。
        let [left, top, right, bottom] = crate::reader::past(&self.ui());
        let win = (s.win.0 + left + right, s.win.1 + top + bottom);
        // 一张贴图放得下多少就多画多少。
        let most = |win: f32| ((f64::from(pixels::MAX_SIDE) / px(win) - 1.0) / 2.0).max(0.0);
        Part::seen(
            (px(r.w), px(r.h)),
            (px(r.x + left), px(r.y + top)),
            (px(win.0), px(win.1)),
            (spare.0.min(most(win.0)), spare.1.min(most(win.1))),
        )
    }

    /// 显示着的是缩小过的图片，文件里的像素更多。会动的不算，一帧帧都是另外解的。
    pub(super) fn reduced(&self) -> bool {
        self.playing.is_none()
            && self.item.as_ref().is_some_and(|i| {
                let own = i.session.info().display_size().0;
                let have = i.levels.first().map_or(own, |l| l.width());
                matches!(i.desk, Desk::Picture | Desk::Map) && i.sheet.is_none() && have < own
            })
    }

    /// 叠着的那一块跟着画面走；现有的像素不够清楚就去重画。
    fn watch_detail(&mut self) {
        let ui = self.ui();
        let r = self.view.rect(self.space());
        if let Some(p) = &self.detail {
            let (kx, ky) = (f64::from(r.w) / p.full.0, f64::from(r.h) / p.full.1);
            ui.set_detail_x(r.x + (f64::from(p.x) * kx) as f32);
            ui.set_detail_y(r.y + (f64::from(p.y) * ky) as f32);
            ui.set_detail_w((f64::from(p.w) * kx) as f32);
            ui.set_detail_h((f64::from(p.h) * ky) as f32);
        }
        let Some(item) = &self.item else { return };
        let Some(have) = item.levels.first().filter(|_| !self.plain) else {
            return;
        };
        let need = f64::from(self.across(r.w, r.h) * ui.window().scale_factor());
        if item.sheet.is_none() && need <= f64::from(have.width()) * 1.05 {
            return self.drop_detail();
        }
        let reduced = self.reduced();
        let Some(seen) = self.place((0.0, 0.0)) else {
            return;
        };
        let covers = |p: &Option<Part>, part: &Part| p.is_some_and(|p| p.covers(part));
        // 透明的图片，下面缩小过的那张不能再透出来。
        ui.set_detail_alone(reduced && item.alpha && covers(&self.detail, &seen));
        if reduced {
            // 图片的像素现成就有，一块接一块地取，滚动的时候也不停；快看到头了就去取下一块。
            let near = if self.long { (0.0, 0.4) } else { (0.0, 0.0) };
            let near = self.place(near).unwrap_or(seen);
            let next = self.place(self.spare());
            if self.asked.is_none() && !covers(&self.detail, &near) && self.tried != next {
                self.tried = next;
                self.sharpen();
            }
            return;
        }
        if covers(&self.detail, &seen) || covers(&self.asked, &seen) {
            return;
        }
        self.after(&self.sharp_timer, Duration::from_millis(40), App::sharpen);
    }

    pub(super) fn drop_detail(&mut self) {
        self.sharp_seq += 1;
        self.sharp_cancel.cancel();
        self.sharp_timer.stop();
        self.asked = None;
        self.tried = None;
        if self.detail.take().is_some() {
            let ui = self.ui();
            ui.set_has_detail(false);
            ui.set_detail_alone(false);
            ui.set_detail(Image::default());
        }
    }

    /// 看得见的以外多取多少：长图只上下滚，左右不用。
    fn spare(&self) -> (f64, f64) {
        if self.long { (0.0, 1.0) } else { (0.25, 0.25) }
    }

    pub(super) fn sharpen(&mut self) {
        let part = self.place(self.spare());
        let reduced = self.reduced();
        let Some(item) = &self.item else { return };
        let ask = Ask {
            session: Arc::clone(&item.session),
            sheet: item.sheet.clone(),
            part,
            unit: f64::from(self.ui().window().scale_factor()),
            whole: self.stale,
            turns: self.turns,
            reduced,
        };
        self.asked = part;
        self.sharp_seq += 1;
        self.sharp_cancel.cancel();
        self.sharp_cancel = CancelToken::new();
        let (tx, seq, wake) = (self.tx.clone(), self.sharp_seq, self.waker());
        sharp::run(ask, self.sharp_cancel.clone(), move |got| {
            let _ = tx.send(Reply::Sharp(seq, got));
            wake();
        });
    }

    pub(super) fn sharpened(&mut self, got: Got) {
        self.asked = None;
        let Some(item) = &mut self.item else { return };
        if let Some(w) = got.whole {
            item.levels = w;
            self.level = None;
            self.stale = false;
        }
        match got.detail {
            Some((part, pixels)) => {
                let ui = self.ui();
                ui.set_detail(loader::image(pixels));
                ui.set_has_detail(true);
                self.detail = Some(part);
            }
            None => {
                self.plain = item.sheet.is_none();
                if self.reduced() {
                    self.lack(t!("放大后无法显示图片的全部细节"));
                }
            }
        }
        self.layout();
    }

    /// 三维画面按镜头重画；还在读的边读边画。
    pub(super) fn paint_scene(&mut self) {
        let ui = self.ui();
        let unit = ui.window().scale_factor().max(0.1);
        let side = |v: f32| (v * unit).round().clamp(1.0, pixels::MAX_SIDE as f32) as u32;
        let size = (side(ui.get_area_w()), side(ui.get_area_h()));
        let Some(scene) = self.item.as_mut().and_then(|i| i.scene.as_mut()) else {
            return;
        };
        if let Some(last) = &mut self.spinning {
            let now = Instant::now();
            // 窗口挡住一阵子再回来，不猛地转过去。
            let t = now.duration_since(*last).as_secs_f64().min(0.1);
            *last = now;
            scene.spin(t * SPIN);
            ui.window().request_redraw();
        }
        if scene.acts() == Some(true) {
            ui.window().request_redraw();
        }
        let more = match scene.paint(size, unit) {
            Paint::Same => false,
            Paint::Later => true,
            Paint::New(t, more) => {
                match Image::try_from(t) {
                    Ok(i) => {
                        ui.set_picture(i);
                        ui.set_has_picture(true);
                    }
                    Err(e) => eprintln!("无法渲染三维画面：{e}"),
                }
                more
            }
        };
        if scene.lost() {
            self.lack(t!("部分内容无法显示"));
        }
        self.show_act();
        if more {
            self.after(&self.scene_timer, Duration::from_millis(15), |a| {
                a.ui().window().request_redraw();
            });
        }
    }

    // --- 缩放和挪动 ---

    pub(super) fn scene(&mut self) -> Option<&mut Scene> {
        self.item.as_mut()?.scene.as_mut()
    }

    pub(super) fn zoom_picture(&mut self, factor: f32, at: Option<(f32, f32)>) {
        if self.item.is_none() {
            return;
        }
        let s = self.space();
        let at = at.unwrap_or((s.win.0 / 2.0, s.win.1 / 2.0));
        if let Some(scene) = self.scene() {
            scene.zoom_by(factor, at, s.win);
        } else {
            self.view.zoom_by(factor, at, s);
            // 缩小到看得到全部，就和别的图片一样了。
            self.slide.stop();
            self.long &= self.view.rest(s).0 > 0.0;
        }
        self.zoomed(s);
    }

    pub(super) fn fit_picture(&mut self, all: bool) {
        if self.item.is_none() {
            return;
        }
        let s = self.space();
        if let Some(scene) = self.scene() {
            // 模型没有“原始大小”，1 就是回到刚打开的角度。
            if all {
                scene.fit();
            } else {
                scene.reset();
            }
            self.zoomed(s);
            return self.show_ways();
        }
        self.slide.stop();
        // 地图和芯片也没有原始大小。
        if all || self.item.as_ref().is_some_and(|i| i.free) {
            self.view.set_fit();
            self.long = false;
        } else if self.can_be_long() {
            // 长图先适合宽度，再按才是原始大小。
            self.long = true;
            if self.view.is_wide() {
                self.view.zoom_to(1.0, (s.win.0 / 2.0, 0.0), s);
            } else {
                self.view.set_wide(s);
            }
        } else {
            let top = self.view.is_fit() && s.is_long();
            let y = if top { 0.0 } else { s.win.1 / 2.0 };
            self.view.zoom_to(1.0, (s.win.0 / 2.0, y), s);
        }
        self.zoomed(s);
    }

    fn zoomed(&mut self, s: Space) {
        self.layout();
        let fit = (self.view.is_fit(), self.percent(s));
        let (fit, zoom) = self.scene().map_or(fit, |c| (c.is_fit(), c.zoom() * 100.0));
        self.toast(&if fit {
            t!("适应窗口").to_owned()
        } else if self.view.is_wide() && s.wide() < 1.0 {
            t!("适合宽度").to_owned()
        } else {
            format!("{zoom:.0}%")
        });
    }

    // --- 长图 ---

    /// 正当长图看着，而且上下还有看不到的。
    pub(super) fn rolls(&self) -> bool {
        self.long && self.view.rest(self.space()).0 > 0.0
    }

    /// 滚轮、上下键：平顺地走。
    pub(super) fn slide_by(&mut self, dx: f32, dy: f32) {
        if self.slide.push(dy, NOTCH) {
            self.ui().window().request_redraw();
            if dx == 0.0 {
                return;
            }
        } else {
            self.slide.stop();
        }
        let dy = if self.slide.moving() { 0.0 } else { dy };
        self.slide_to(|v, s| v.pan(dx, dy, s));
    }

    /// 直接到那儿；返回是否真的动了。
    pub(super) fn slide_to(&mut self, go: impl FnOnce(&mut View, Space) -> bool) -> bool {
        let s = self.space();
        let moved = go(&mut self.view, s);
        self.layout();
        moved
    }

    /// 往下（往上）看一屏；到头了就换下一个（上一个）文件。
    pub(super) fn slide_screen(&mut self, down: bool) {
        self.slide.stop();
        let step = self.space().win.1 * if down { -0.9 } else { 0.9 };
        if !self.slide_to(|v, s| v.pan(0.0, step, s)) {
            self.step_file(down);
        }
    }

    /// 平顺地走着的，走一小步；返回是否还在动。
    pub(super) fn slide_on(&mut self, now: Instant) -> bool {
        if !self.slide.moving() {
            return false;
        }
        let d = self.slide.step(now);
        self.slide_to(|v, s| v.pan(0.0, d, s));
        true
    }

    /// 再往这边滚已经走不动了。
    pub(super) fn slid_out(&self, up: bool) -> bool {
        let (hidden, at) = self.view.rest(self.space());
        let left = if up { at } else { 1.0 - at };
        !self.slide.moving() && left * hidden < 0.5
    }

    pub(super) fn drag_picture(&mut self, dx: f32, dy: f32, slide: bool) {
        self.slide.stop();
        let s = self.space();
        if self.ui().global::<Side>().get_ruler() && !slide {
            let (from, gone) = self.ruling.unwrap_or((self.pressed, (0.0, 0.0)));
            let gone = (gone.0 + dx, gone.1 + dy);
            self.ruling = Some((from, gone));
            let r = self.view.rect(s);
            let of = |x: f32, y: f32| {
                let (x, y) = ((x - r.x) / r.w.max(1.0), (y - r.y) / r.h.max(1.0));
                (f64::from(x), f64::from(y))
            };
            self.ruler = Some([of(from.0, from.1), of(from.0 + gone.0, from.1 + gone.1)]);
            return self.show_ruler();
        }
        if let Some(scene) = self.scene() {
            if slide {
                scene.slide(dx, dy, s.win);
            } else {
                scene.turn(dx, dy);
            }
            return self.layout();
        }
        if self.item.is_some() && self.view.pan(dx, dy, s) {
            self.layout();
        }
    }

    // --- 量和坐标 ---

    pub(super) fn toggle_ruler(&mut self) {
        if !self.measures() {
            return;
        }
        let ui = self.ui();
        let side = ui.global::<Side>();
        let on = !side.get_ruler();
        side.set_ruler(on);
        self.ruler = None;
        self.show_ruler();
        if self.probes() {
            self.drop_probe();
            if on {
                self.ask_values();
            }
        }
        self.toast(if on && self.probes() {
            t!("拖动以测量距离，移动指针以查看颜色和数值")
        } else if on {
            t!("拖动以测量距离")
        } else {
            t!("已退出测量")
        });
    }

    pub(super) fn show_ruler(&self) {
        let ui = self.ui();
        let side = ui.global::<Side>();
        let Some([a, b]) = self.ruler else {
            return side.set_ruler_shown(false);
        };
        let r = self.view.rect(self.space());
        let at = |p: (f64, f64)| (r.x + p.0 as f32 * r.w, r.y + p.1 as f32 * r.h);
        let ((x, y), (w, h)) = (at(a), at(b));
        side.set_ruler_line(crate::Leaf {
            x,
            y,
            w,
            h,
            shown: true,
        });
        side.set_ruler_text(self.distance(a, b).into());
        side.set_ruler_shown(true);
    }

    /// 两点（按画面的几分之几）之间有多远。
    fn distance(&self, a: (f64, f64), b: (f64, f64)) -> String {
        if self.probes() {
            return self.apart(a, b).unwrap_or_default();
        }
        let Some(s) = self.item.as_ref().map(|i| &i.session) else {
            return String::new();
        };
        if let Some(t) = self.axes_apart(a, b) {
            return t;
        }
        let (a, b) = (stored(&**s, a), stored(&**s, b));
        if let Some(g) = s.geo() {
            return ground(&g, a, b).unwrap_or_else(|| {
                let (p, q) = (g.map_at(a.0, a.1), g.map_at(b.0, b.1));
                trim((p.0 - q.0).hypot(p.1 - q.1), 3)
            });
        }
        let scale = s.drawing_scale();
        if let Some(r) = scale
            .as_ref()
            .and_then(|d| d.regions.get(d.region_at(a.0, a.1)?))
        {
            let d = r.cal.distance(P::new(a.0, a.1), P::new(b.0, b.1));
            return format!("{} {}", neat(d), r.cal.unit.symbol());
        }
        // 没有自己的尺寸，就说印在纸上有多长。
        let (dx, dy) = (a.0 - b.0, a.1 - b.1);
        match scale.and_then(|d| d.paper_mm_per_px) {
            Some(mm) => format!("{} mm", neat(dx.hypot(dy) * mm)),
            None => tf!("{n} 像素", n = trim(dx.hypot(dy), 0)),
        }
    }

    /// 鼠标停在内容的哪儿：图纸和地图报坐标，文档看是字还是链接。
    pub fn hovered(&mut self, x: f32, y: f32) {
        if self.reader.is_some() {
            return self.hover_page((x, y));
        }
        if self.flash.is_some() {
            return self.point_flash((x, y));
        }
        if !self.measures() {
            return;
        }
        let r = self.view.rect(self.space());
        let at = (
            f64::from((x - r.x) / r.w.max(1.0)),
            f64::from((y - r.y) / r.h.max(1.0)),
        );
        if self.probes() {
            if self.ui().global::<Side>().get_ruler() {
                self.probe_at(at);
            }
            return;
        }
        let Some(item) = &self.item else { return };
        let inside = (0.0..=1.0).contains(&at.0) && (0.0..=1.0).contains(&at.1);
        let link = self.hover_plan((x, y));
        let chart = item.sheet.as_ref().is_some_and(|s| s.chart().is_some());
        let text = match chart {
            true => self.read_axes(at),
            false => link.or_else(|| inside.then(|| spot(&*item.session, at)).flatten()),
        };
        self.ui()
            .global::<Side>()
            .set_readout(text.unwrap_or_default().into());
    }

    /// 地图左下角的比例尺。
    fn show_scale(&self) {
        let Some(item) = self.item.as_ref().filter(|i| i.desk == Desk::Map) else {
            return;
        };
        let ui = self.ui();
        let side = ui.global::<Side>();
        let r = self.view.rect(self.space());
        let s = &*item.session;
        // 看着的中间那儿，屏幕上一个逻辑像素是多少米。
        let (w, h) = self.space().win;
        let at = |v: f32, from: f32, long: f32| f64::from((v / 2.0 - from) / long.max(1.0));
        let (x, y) = stored(s, (at(w, r.x, r.w), at(h, r.y, r.h)));
        let metres = s.geo().and_then(|g| g.metres_per_pixel(x, y));
        let Some(per) = metres
            .map(|m| m * f64::from(s.info().width) / f64::from(r.w.max(1.0)))
            .filter(|m| m.is_finite() && *m > 0.0)
        else {
            return side.set_scale_w(0.0);
        };
        let long = round_down(per * 140.0);
        side.set_scale_w((long / per) as f32);
        side.set_scale_text(metric(long).into());
    }
}

fn numbered(n: u32) -> String {
    tf!("第 {n} 幅", n = n + 1)
}

fn named(s: &dyn Session, n: u32) -> (String, String) {
    let i = s.info();
    let size = format!("{} × {}", i.width, i.height);
    let name = s
        .page_label()
        .and_then(|l| ariadne_read::page_name(&l))
        .filter(|t| !t.trim().is_empty());
    match name {
        Some(name) => (name, size),
        // 图标的几个尺寸没有名字，大小就是名字。
        None if s.mesh().is_none() && s.drawing().is_none() => (size, String::new()),
        None => (numbered(n), size),
    }
}

fn choice(name: &str, on: bool, color: Option<[u8; 3]>) -> Choice {
    Choice {
        text: name.into(),
        on,
        swatch: color
            .map(|[r, g, b]| slint::Color::from_rgb_u8(r, g, b))
            .unwrap_or_default(),
        ..Choice::default()
    }
}

/// 画面的几分之几处，是存着的画面的哪一点。
fn stored(s: &dyn Session, p: (f64, f64)) -> (f64, f64) {
    let i = s.info();
    (p.0 * f64::from(i.width), p.1 * f64::from(i.height))
}

/// 这一点的坐标。
fn spot(s: &dyn Session, at: (f64, f64)) -> Option<String> {
    let (x, y) = stored(s, at);
    if let Some(g) = s.geo() {
        let (mx, my) = g.map_at(x, y);
        let world = g.crs.as_ref().and_then(|c| c.to_wgs84(mx, my));
        return Some(match world {
            Some(p) => lonlat(p),
            // 有的语言小数点写成逗号，两个数之间用空格隔开。
            None => format!("{}  {}", trim(mx, 3), trim(my, 3)),
        });
    }
    let Some(scale) = s.drawing_scale() else {
        // 没写单位的图纸，只报数。
        let at = |x| s.drawing()?.coordinates(None, x, y);
        let ((x0, y0), (x1, y1)) = (at(x)?, at(x + 1.0)?);
        return Some(place(x0, y0, digits((x1 - x0).hypot(y1 - y0)), ""));
    };
    let r = scale.regions.get(scale.region_at(x, y)?)?;
    let side = |a: P, b: P| r.cal.distance(a, b);
    // 图纸自己的坐标，和在 CAD 软件里看到的一样；没有的（PDF 图纸）从左下角量起。
    let own = s.drawing().and_then(|d| d.coordinates(r.viewport, x, y));
    let (across, up) = own.unwrap_or_else(|| {
        let [x0, _, _, y1] = r
            .bounds
            .unwrap_or([0.0, 0.0, 0.0, f64::from(s.info().height)]);
        let across = side(P::new(x0, y), P::new(x, y));
        (across, side(P::new(x, y1), P::new(x, y)))
    });
    let fine = digits(side(P::new(x, y), P::new(x + 1.0, y)));
    let mut t = place(across, up, fine, r.cal.unit.symbol());
    if let Some(ratio) = &r.ratio {
        t += "  ";
        t += &tf!("比例 {ratio}", ratio);
    }
    Some(t)
}

/// 写成坐标，不要写成“宽 × 高”，那像是在说有多大。
fn place(x: f64, y: f64, digits: usize, unit: &str) -> String {
    let n = |v: f64| match trim(v, digits) {
        zero if zero == "-0" => "0".to_owned(),
        n => n,
    };
    let t = format!("X {}  Y {} {unit}", n(x), n(y));
    t.trim_end().to_owned()
}

/// 存着的画面的一个像素是 `per` 这么长时，坐标留几位小数：比它再细一位。
fn digits(per: f64) -> usize {
    (1.0 - per.log10().floor()).clamp(0.0, 6.0) as usize
}

/// 地面上的距离。
fn ground(g: &GeoRef, a: (f64, f64), b: (f64, f64)) -> Option<String> {
    let crs = g.crs.as_ref()?;
    let on = |p: (f64, f64)| {
        let (x, y) = g.map_at(p.0, p.1);
        crs.to_wgs84(x, y)
    };
    Some(metric(sphere(on(a)?, on(b)?)))
}

/// 地球表面两点（经度、纬度）之间最近的路，米。
fn sphere(a: (f64, f64), b: (f64, f64)) -> f64 {
    const R: f64 = 6_371_008.8;
    let (la, lb) = (a.1.to_radians(), b.1.to_radians());
    let (dy, dx) = ((lb - la) / 2.0, (b.0 - a.0).to_radians() / 2.0);
    let h = dy.sin().powi(2) + la.cos() * lb.cos() * dx.sin().powi(2);
    2.0 * R * h.sqrt().clamp(0.0, 1.0).asin()
}

fn metric(m: f64) -> String {
    if m >= 1000.0 {
        tf!("{n} 公里", n = neat(m / 1000.0))
    } else {
        tf!("{n} 米", n = neat(m))
    }
}

/// 大数不带小数，小数留够用的几位。
pub(super) fn neat(v: f64) -> String {
    let digits = match v.abs() {
        a if a >= 1000.0 => 0,
        a if a >= 100.0 => 1,
        a if a >= 1.0 => 2,
        a if a >= 0.01 => 4,
        _ => 6,
    };
    trim(v, digits)
}

/// 不超过 `v` 的 1、2、5 乘十的几次方。
fn round_down(v: f64) -> f64 {
    let ten = 10f64.powf(v.log10().floor());
    let k = v / ten;
    ten * if k >= 5.0 {
        5.0
    } else if k >= 2.0 {
        2.0
    } else {
        1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_bars_use_round_numbers() {
        for (v, want) in [(7.3, 5.0), (4.9, 2.0), (1.0, 1.0), (0.0312, 0.02)] {
            assert!((round_down(v) - want).abs() < 1e-9, "{v}");
        }
        assert_eq!(metric(2000.0), "2 公里");
        assert_eq!(metric(50.0), "50 米");
    }

    /// 北京到上海一千多公里。
    #[test]
    fn the_ground_is_round() {
        let d = sphere((116.40, 39.90), (121.47, 31.23)) / 1000.0;
        assert!((1060.0..1075.0).contains(&d), "{d}");
        assert_eq!(sphere((10.0, 10.0), (10.0, 10.0)), 0.0);
    }

    #[test]
    fn a_place_is_not_a_size() {
        // 差一点点到零的，不写成“-0”。
        assert_eq!(place(7438.24, -0.004, 1, "mm"), "X 7438.2  Y 0 mm");
        assert_eq!(place(1.5, -20.25, 3, ""), "X 1.5  Y -20.25");
        let fine = [2.4, 0.02, 130.0, 1e-9].map(digits);
        assert_eq!(fine, [1, 3, 0, 6]);
    }

    #[test]
    fn numbers_keep_what_matters() {
        assert_eq!(neat(12345.678), "12346");
        assert_eq!(neat(12.345), "12.35");
        assert_eq!(neat(0.01234), "0.0123");
    }
}
