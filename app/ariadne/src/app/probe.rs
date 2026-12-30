//! 图片和扫描片上指着的地方：坐标、颜色和数值，两点之间多远；还有信息面板里的直方图。

use ariadne_read::bearings::{self, Over, Step};
use ariadne_read::{Values, trim};
use slint::{Rgba8Pixel, SharedPixelBuffer};
use specular_decode::Session;

use super::look::neat;
use super::*;

/// 直方图画多大。
const GRAPH: (u32, u32) = (512, 144);

/// 这一幅的原始数值。
#[derive(Default)]
pub(super) struct Probe {
    /// 是哪一幅的；读着的时候就记下了。
    of: Option<Arc<dyn Session>>,
    values: Option<Values>,
    /// `values` 就是 `of` 的，不是上一层留下的。
    fresh: bool,
    /// 指针最后停在画面的哪儿（几分之几）。
    last: Option<(f64, f64)>,
    /// 正在读谱线的像素；读完以前不读别的。
    reading: Option<(u32, u32)>,
    /// 指着的像素，和它的谱线已经画上的那个。
    aimed: Option<(u32, u32)>,
    curved: Option<(u32, u32)>,
}

/// 盖在图像上面的东西：标注、坐标网格、坐标轴、比例尺。
#[derive(Default)]
pub(super) struct Overs {
    /// 是哪一幅的。
    of: Option<Arc<dyn Session>>,
    /// 能画哪几种，画不画。
    pub all: Vec<(Over, bool)>,
    /// 用户自己改过的；有的层没有标注，翻回来时还照着办。
    chosen: Vec<(Over, bool)>,
    /// 整幅就是一张坐标图的。
    pub frame: Option<bearings::Frame>,
    pub hide_axes: bool,
    step: Option<Step>,
    /// 上回画线时画面的样子，没变就不重画。
    drawn: Option<[f64; 7]>,
}

/// 一次最多写这么多个名字。
const NAMES: usize = 60;
/// 比例尺最长多少个逻辑像素。
const BAR: f64 = 140.0;

impl App {
    /// 能测量的画面。
    pub(super) fn measures(&self) -> bool {
        match self.desk() {
            Desk::Drawing | Desk::Map => true,
            Desk::Picture | Desk::Scan => self.item.as_ref().is_some_and(|i| i.scene.is_none()),
            _ => false,
        }
    }

    /// 图片和扫描片，不是图纸。
    pub(super) fn probes(&self) -> bool {
        matches!(self.desk(), Desk::Picture | Desk::Scan)
    }

    /// 有原始数值的，在后台读出来；换了一层就重新读。
    pub(super) fn ask_values(&mut self) {
        let Some(s) = self.item.as_ref().map(|i| Arc::clone(&i.session)) else {
            return;
        };
        if self.probe.of.as_ref().is_some_and(|o| Arc::ptr_eq(o, &s)) {
            return;
        }
        // 旧的先留着：同一套扫描方向和比例都一样，免得一层层翻时闪。
        self.probe.of = Some(Arc::clone(&s));
        self.probe.fresh = false;
        let visit = self.visit;
        self.work("ariadne-values", move || {
            let v = ariadne_read::values(&*s, &specular_core::CancelToken::new());
            Some(Reply::Values(visit, s, v))
        });
    }

    pub(super) fn values_read(&mut self, of: &Arc<dyn Session>, v: Option<Values>) {
        if self.probe.of.as_ref().is_some_and(|o| Arc::ptr_eq(o, of)) {
            self.probe.values = v;
            self.probe.fresh = true;
            self.show_ruler();
            self.show_overs();
            if let Some(at) = self.probe.last {
                self.probe_at(at);
            }
        }
    }

    /// 每个像素都带着一条谱线的，在后台读指着的那一条；指针动得快，中间的就跳过。
    fn ask_curve(&mut self) {
        let (Some(at), None) = (self.probe.aimed, self.probe.reading) else {
            return;
        };
        let own = self.item.as_ref().filter(|_| self.playing.is_none());
        let own = own.filter(|i| ariadne_read::has_curves(&*i.session));
        let Some(s) = own.map(|i| Arc::clone(&i.session)) else {
            return self.show_curve(None);
        };
        if self.probe.curved == Some(at) {
            return;
        }
        self.probe.reading = Some(at);
        let visit = self.visit;
        self.work("ariadne-curve", move || {
            let c = ariadne_read::curve(&*s, at.0, at.1);
            Some(Reply::Curve(visit, s, c))
        });
    }

    pub(super) fn curve_read(&mut self, of: &Arc<dyn Session>, c: Option<ariadne_read::Curve>) {
        let own = self
            .item
            .as_ref()
            .is_some_and(|i| Arc::ptr_eq(&i.session, of));
        let Some(at) = self.probe.reading.take() else {
            return;
        };
        if own && self.probe.aimed.is_some() {
            self.probe.curved = Some(at);
            self.show_curve(c);
        }
        self.ask_curve();
    }

    fn show_curve(&mut self, c: Option<ariadne_read::Curve>) {
        if c.is_none() && self.probe.aimed.is_none() {
            self.probe.curved = None;
        }
        let c = c.map(|c| crate::Curve {
            way: c.way.into(),
            name: c.name.into(),
            from: c.ends[0].as_str().into(),
            to: c.ends[1].as_str().into(),
            low: c.range[0].as_str().into(),
            high: c.range[1].as_str().into(),
        });
        self.ui().global::<Side>().set_curve(c.unwrap_or_default());
    }

    pub(super) fn drop_probe(&mut self) {
        self.probe = Probe::default();
        self.show_curve(None);
        self.probe_text("", None);
    }

    /// 画面（转过来看的，先转回去）的几分之几处，是图上的第几个像素；连同图有多大。
    fn pixel(&self, at: (f64, f64)) -> Option<((f64, f64), (f64, f64))> {
        let i = self.item.as_ref()?.session.info();
        let (w, h) = i.orientation.display_size(i.width, i.height);
        let (w, h) = (f64::from(w), f64::from(h));
        let (u, v) = turned_back(at, self.turns);
        Some(((u * w, v * h), (w, h)))
    }

    /// 指着的地方是什么颜色、什么数值。
    pub(super) fn probe_at(&mut self, at: (f64, f64)) {
        self.probe.last = Some(at);
        self.ask_values();
        let inside = (0.0..1.0).contains(&at.0) && (0.0..1.0).contains(&at.1);
        let Some(((x, y), (w, h))) = self.pixel(at).filter(|_| inside) else {
            self.probe.aimed = None;
            self.show_curve(None);
            return self.probe_text("", None);
        };
        self.probe.aimed = Some((x as u32, y as u32));
        self.ask_curve();
        let place = format!("{}, {}", x.floor(), y.floor());
        // 正动着的，画面不在这里。
        let still = self.item.as_ref().filter(|_| self.playing.is_none());
        let colour = still.and_then(|i| i.levels.first()).and_then(|l| {
            let (lw, lh) = (l.width(), l.height());
            let of = |v: f64, long: f64, n: u32| ((v / long * f64::from(n)) as u32).min(n - 1);
            let k = of(y, h, lh) as usize * lw as usize + of(x, w, lw) as usize;
            l.as_slice().get(k).copied()
        });
        let value = self.probe.values.as_ref().filter(|_| self.probe.fresh);
        let value = value.and_then(|v| v.at(x as u32, y as u32));
        let site = still.and_then(|i| bearings::place(&*i.session, x, y));
        let mut parts = vec![place];
        match (value, colour) {
            (Some(v), _) => parts.push(v),
            (None, Some(c)) => {
                parts.push(hex(c));
                parts.push(format!("{}, {}, {}", c.r, c.g, c.b));
            }
            (None, None) => {}
        }
        parts.extend(site);
        self.probe_text(&parts.join("    "), colour);
    }

    fn probe_text(&self, text: &str, colour: Option<Rgba8Pixel>) {
        let ui = self.ui();
        let side = ui.global::<Side>();
        side.set_readout(text.into());
        side.set_swatch(colour.map_or(slint::Color::default(), |c| {
            slint::Color::from_argb_u8(c.a, c.r, c.g, c.b)
        }));
        side.set_swatch_text(colour.map(hex).unwrap_or_default().into());
    }

    /// 图片和扫描片上两点之间有多远：写着实际大小的说实际大小，别的说像素。
    pub(super) fn apart(&self, a: (f64, f64), b: (f64, f64)) -> Option<String> {
        let ((a, _), (b, _)) = (self.pixel(a)?, self.pixel(b)?);
        if let Some((d, unit, rough)) = self.probe.values.as_ref().and_then(|v| v.distance(a, b)) {
            let about = if rough { "≈ " } else { "" };
            return Some(format!("{about}{} {unit}", neat(d)));
        }
        let own = self.item.as_ref().map(|i| &*i.session);
        let own = own.and_then(|s| bearings::apart(s, a, b));
        let (w, h) = ((a.0 - b.0).abs(), (a.1 - b.1).abs());
        if let Some(own) = own {
            return Some(format!("{own}    {} × {}", trim(w, 0), trim(h, 0)));
        }
        let far = tf!("{n} 像素", n = trim(w.hypot(h), 0));
        Some(format!("{far}    {} × {}", trim(w, 0), trim(h, 0)))
    }

    pub(super) fn drop_overs(&mut self) {
        self.overs = Overs::default();
        let ui = self.ui();
        let side = ui.global::<Side>();
        side.set_strokes(ModelRc::default());
        side.set_stroke_names(ModelRc::default());
        side.set_sides(ModelRc::default());
        side.set_has_light(false);
    }

    /// 换了一幅：能画什么重新问，开着的还开着。
    pub(super) fn ask_overs(&mut self) {
        let still = self.probes() && self.playing.is_none();
        let s = self.item.as_ref().filter(|i| still && i.scene.is_none());
        let Some(s) = s.map(|i| Arc::clone(&i.session)) else {
            return;
        };
        if self.overs.of.as_ref().is_some_and(|o| Arc::ptr_eq(o, &s)) {
            return;
        }
        let old = std::mem::take(&mut self.overs);
        let mut all = bearings::overs(&*s);
        for (what, on) in &mut all {
            if let Some((_, was)) = old.chosen.iter().find(|o| o.0 == *what) {
                *on = *was;
            }
        }
        self.overs = Overs {
            all,
            chosen: old.chosen,
            frame: bearings::frame(&*s),
            hide_axes: old.hide_axes,
            step: bearings::step(&*s),
            of: Some(s),
            drawn: None,
        };
    }

    pub(super) fn pick_over(&mut self, what: Option<Over>) {
        match what {
            Some(o) => {
                if let Some((_, on)) = self.overs.all.iter_mut().find(|a| a.0 == o) {
                    *on = !*on;
                    self.overs.chosen.retain(|c| c.0 != o);
                    self.overs.chosen.push((o, *on));
                }
            }
            None => self.overs.hide_axes ^= true,
        }
        self.overs.drawn = None;
    }

    /// 图上的像素画在窗口的哪儿。
    fn spot(&self) -> Option<impl Fn((f64, f64)) -> (f64, f64) + use<>> {
        let (_, (w, h)) = self.pixel((0.0, 0.0))?;
        let r = self.view.rect(self.space());
        let turns = self.turns;
        let [x, y, rw, rh] = [r.x, r.y, r.w, r.h].map(f64::from);
        Some(move |p: (f64, f64)| {
            let (u, v) = turned((p.0 / w.max(1.0), p.1 / h.max(1.0)), turns);
            (x + u * rw, y + v * rh)
        })
    }

    /// 标注、网格、病人的方向和比例尺，跟着画面挪动。
    pub(super) fn show_overs(&mut self) {
        if !self.probes() {
            return;
        }
        self.ask_overs();
        let still = self.item.as_ref().filter(|i| i.scene.is_none());
        let medical = still.is_some_and(|i| i.session.medical().is_some());
        // 一层层放着的时候不读，停下来再说。
        if medical && !self.cine && self.playing.is_none() {
            self.ask_values();
        }
        self.show_light();
        self.show_sides(medical);
        self.show_strokes();
        self.show_bar();
    }

    /// 病人的左右前后写在画面四边的中间。
    fn show_sides(&self, medical: bool) {
        let ui = self.ui();
        let side = ui.global::<Side>();
        let own = || {
            let v = self.probe.values.as_ref().filter(|_| medical)?;
            let r = self.view.rect(self.space());
            let (win_w, win_h) = self.space().win;
            let (x0, y0) = (r.x.max(0.0), r.y.max(0.0));
            let (x1, y1) = ((r.x + r.w).min(win_w), (r.y + r.h).min(win_h));
            if x1 - x0 < 80.0 || y1 - y0 < 80.0 {
                return None;
            }
            let at = |u, v| self.pixel((u, v)).map(|p| p.0);
            let (o, a, b) = (at(0.0, 0.0)?, at(1.0, 0.0)?, at(0.0, 1.0)?);
            let (right, down) = ((a.0 - o.0, a.1 - o.1), (b.0 - o.0, b.1 - o.1));
            let unit = |(x, y): (f64, f64)| {
                let long = x.hypot(y).max(1e-9);
                (x / long, y / long)
            };
            let (right, down) = (unit(right), unit(down));
            let (mx, my) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
            let all = [
                ((-right.0, -right.1), (x0 + 18.0, my)),
                (right, (x1 - 18.0, my)),
                ((-down.0, -down.1), (mx, y0 + 18.0)),
                (down, (mx, y1 - 18.0)),
            ];
            let all = all.into_iter().filter_map(|((dx, dy), (x, y))| {
                let text = v.toward(dx, dy)?.into();
                Some(crate::Tick { x, y, text })
            });
            Some(all.collect::<Vec<_>>())
        };
        let all = own().unwrap_or_default();
        if !all.is_empty() || side.get_sides().row_count() > 0 {
            side.set_sides(ModelRc::new(VecModel::from(all)));
        }
    }

    fn show_strokes(&mut self) {
        let ui = self.ui();
        let side = ui.global::<Side>();
        let on: Vec<Over> = (self.overs.all.iter().filter(|a| a.1).map(|a| a.0)).collect();
        let own = self.overs.of.clone().filter(|_| !on.is_empty());
        let (Some(s), Some(to)) = (own, self.spot()) else {
            if side.get_strokes().row_count() + side.get_stroke_names().row_count() > 0 {
                side.set_strokes(ModelRc::default());
                side.set_stroke_names(ModelRc::default());
            }
            self.overs.drawn = None;
            return;
        };
        let space = self.space();
        let r = self.view.rect(space);
        let now = [
            r.x,
            r.y,
            r.w,
            r.h,
            space.win.0,
            space.win.1,
            f32::from(self.turns),
        ];
        let now = now.map(f64::from);
        if self.overs.drawn == Some(now) {
            return;
        }
        self.overs.drawn = Some(now);
        // 窗口里看得见的是哪一块。
        let (ww, wh) = (f64::from(space.win.0), f64::from(space.win.1));
        let back = |x: f64, y: f64| {
            let (u, v) = (
                (x - now[0]) / now[2].max(1.0),
                (y - now[1]) / now[3].max(1.0),
            );
            self.pixel((u, v)).map(|p| p.0).unwrap_or_default()
        };
        let (a, b) = (back(0.0, 0.0), back(ww, wh));
        let area = [a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1)];
        let fine = (area[2] - area[0]) / if self.turns % 2 == 1 { wh } else { ww }.max(1.0);
        // 同一种颜色的合成一条路径。
        let mut ways: Vec<([u8; 3], String)> = Vec::new();
        let mut names: Vec<crate::Tick> = Vec::new();
        for l in on
            .iter()
            .flat_map(|o| bearings::strokes(&*s, *o, area, fine))
        {
            let way = match ways.iter().position(|w| w.0 == l.color) {
                Some(i) => &mut ways[i].1,
                None => {
                    ways.push((l.color, String::new()));
                    &mut ways.last_mut().expect("just pushed").1
                }
            };
            for (i, p) in l.points.iter().enumerate() {
                use std::fmt::Write as _;
                let (x, y) = to(*p);
                // 差得太远的数会让描线出错。
                let (x, y) = (x.clamp(-1e4, 3e4), y.clamp(-1e4, 3e4));
                let step = if i == 0 { 'M' } else { 'L' };
                let _ = write!(way, "{step}{x:.1} {y:.1}");
            }
            if l.closed {
                way.push('Z');
            }
            if l.label.trim().is_empty() || names.len() >= NAMES {
                continue;
            }
            // 名字写在看得见的第一个点旁边。
            let seen = l
                .points
                .iter()
                .map(|p| to(*p))
                .find(|(x, y)| (4.0..ww - 24.0).contains(x) && (4.0..wh - 20.0).contains(y));
            let clash = |x: f64, y: f64| {
                let near = |n: &crate::Tick| {
                    (f64::from(n.x) - x).abs() < 60.0 && (f64::from(n.y) - y).abs() < 18.0
                };
                names.iter().any(near)
            };
            if let Some((x, y)) = seen.filter(|(x, y)| !clash(*x, *y)) {
                names.push(crate::Tick {
                    x: x as f32,
                    y: y as f32,
                    text: l.label.trim().into(),
                });
            }
        }
        let ways = ways.into_iter().map(|([r, g, b], way)| crate::Trail {
            way: way.into(),
            ink: slint::Color::from_rgb_u8(r, g, b),
        });
        side.set_strokes(ModelRc::new(VecModel::from_iter(ways)));
        side.set_stroke_names(ModelRc::new(VecModel::from(names)));
    }

    /// 左下角的比例尺。
    fn show_bar(&self) {
        let ui = self.ui();
        let side = ui.global::<Side>();
        let own = || {
            let r = self.view.rect(self.space());
            let (_, (w, h)) = self.pixel((0.0, 0.0))?;
            // 横着的一个逻辑像素是图上的几个像素。
            let long = if self.turns % 2 == 1 { h } else { w };
            let per = long / f64::from(r.w.max(1.0));
            let (px, text) = match &self.overs.step {
                Some(s) => s.bar(BAR * per)?,
                None => {
                    let v = self.probe.values.as_ref()?;
                    let (mm, unit, rough) = v.distance((0.0, 0.0), (1.0, 0.0))?;
                    let step = match unit {
                        "mm" => Step::Metres(mm / 1000.0),
                        "cm" => Step::Metres(mm / 100.0),
                        _ => return None,
                    };
                    let (px, text) = step.bar(BAR * per)?;
                    (px, if rough { format!("≈ {text}") } else { text })
                }
            };
            Some(((px / per) as f32, text))
        };
        let (long, text) = own().filter(|b| b.0 >= 8.0).unwrap_or_default();
        side.set_scale_w(long);
        side.set_scale_text(text.into());
    }

    /// 信息面板里的直方图；没有静止画面的就不要。
    pub(super) fn show_histogram(&self) {
        let still = self.item.as_ref().filter(|_| self.probes());
        let still = still.filter(|i| self.playing.is_none() && i.scene.is_none());
        // 缩小过的一级数起来快，分布几乎一样。
        let level = still.and_then(|i| {
            let big = |l: &&SharedPixelBuffer<Rgba8Pixel>| l.as_slice().len() >= 250_000;
            i.levels.iter().rfind(big).or(i.levels.first())
        });
        let graph = level.and_then(|l| graph(&count(l.as_slice())));
        self.ui()
            .global::<Side>()
            .set_histogram(graph.map(Image::from_rgba8).unwrap_or_default());
    }
}

/// 转过 `turns` 个直角以后的几分之几处，原来在哪儿。
fn turned_back((u, v): (f64, f64), turns: u8) -> (f64, f64) {
    match turns % 4 {
        1 => (v, 1.0 - u),
        2 => (1.0 - u, 1.0 - v),
        3 => (1.0 - v, u),
        _ => (u, v),
    }
}

/// 原来的几分之几处，转过 `turns` 个直角以后在哪儿。
fn turned((u, v): (f64, f64), turns: u8) -> (f64, f64) {
    match turns % 4 {
        1 => (1.0 - v, u),
        2 => (1.0 - u, 1.0 - v),
        3 => (v, 1.0 - u),
        _ => (u, v),
    }
}

/// 网页上的写法；不透明的不写最后两位。
fn hex(c: Rgba8Pixel) -> String {
    let own = format!("#{:02X}{:02X}{:02X}", c.r, c.g, c.b);
    if c.a == 255 {
        own
    } else {
        format!("{own}{:02X}", c.a)
    }
}

/// 红、绿、蓝每一级亮度各有多少像素；透明的不算。
fn count(px: &[Rgba8Pixel]) -> [[u32; 256]; 3] {
    let mut n = [[0; 256]; 3];
    for p in px.iter().filter(|p| p.a > 0) {
        n[0][usize::from(p.r)] += 1;
        n[1][usize::from(p.g)] += 1;
        n[2][usize::from(p.b)] += 1;
    }
    n
}

/// 画出来：三种颜色叠在一起，重合的地方是灰的。
fn graph(n: &[[u32; 256]; 3]) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
    // 全黑和全白的常常特别多（黑边、过曝的天空），高矮按中间的来。
    let mid = n.iter().flat_map(|c| &c[1..255]).copied().max()?;
    let most = match mid {
        0 => n.iter().flatten().copied().max().filter(|m| *m > 0)?,
        m => m,
    };
    let (w, h) = GRAPH;
    let mut out = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
    let tall = |c: &[u32; 256], x: u32| {
        // 两级之间连着画，不要一格一格的。
        let at = f64::from(x) / f64::from(w - 1) * 255.0;
        let (k, part) = (at as usize, at.fract());
        let of = |k: usize| f64::from(c[k.min(255)]);
        let v = of(k) * (1.0 - part) + of(k + 1) * part;
        ((v / f64::from(most)).min(1.0) * f64::from(h)).ceil() as u32
    };
    let px = out.make_mut_slice();
    for x in 0..w {
        let up = [tall(&n[0], x), tall(&n[1], x), tall(&n[2], x)];
        for y in 0..h {
            let has = up.map(|u| h - y <= u);
            let [r, g, b] = match has {
                [false, false, false] => continue,
                [true, true, true] => [0x8E, 0x8E, 0x93],
                [true, true, false] => [0xC9, 0xA2, 0x27],
                [true, false, true] => [0xB0, 0x5A, 0xC8],
                [false, true, true] => [0x2B, 0xA3, 0xB0],
                [true, false, false] => [0xE0, 0x4F, 0x4F],
                [false, true, false] => [0x4C, 0xA8, 0x5A],
                [false, false, true] => [0x3D, 0x7D, 0xE0],
            };
            px[(y * w + x) as usize] = Rgba8Pixel { r, g, b, a: 255 };
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(r: u8, g: u8, b: u8, a: u8) -> Rgba8Pixel {
        Rgba8Pixel { r, g, b, a }
    }

    #[test]
    fn turning_there_and_back() {
        for turns in 0..4 {
            let (u, v) = turned(turned_back((0.2, 0.7), turns), turns);
            assert!((u - 0.2).abs() < 1e-9 && (v - 0.7).abs() < 1e-9, "{turns}");
        }
    }

    #[test]
    fn points_go_back_to_where_they_were() {
        // 顺时针转一次，左上角到了右上角。
        assert_eq!(turned_back((1.0, 0.0), 1), (0.0, 0.0));
        assert_eq!(turned_back((1.0, 1.0), 2), (0.0, 0.0));
        assert_eq!(turned_back((0.0, 1.0), 3), (0.0, 0.0));
        assert_eq!(turned_back((0.25, 0.5), 4), (0.25, 0.5));
    }

    #[test]
    fn colours_are_written_as_on_the_web() {
        assert_eq!(hex(px(58, 123, 213, 255)), "#3A7BD5");
        assert_eq!(hex(px(0, 0, 0, 128)), "#00000080");
    }

    #[test]
    fn the_graph_stands_on_the_counts() {
        let n = count(&[px(0, 9, 255, 255), px(0, 9, 200, 255), px(7, 7, 7, 0)]);
        assert_eq!(
            (n[0][0], n[1][9], n[2][255], n[2][200], n[0][7]),
            (2, 2, 1, 1, 0)
        );
        let g = graph(&n).unwrap();
        let at = |x: u32, y: u32| g.as_slice()[(y * GRAPH.0 + x) as usize];
        assert_eq!(at(0, 0).a, 255, "全是黑的那一列顶到了头");
        assert_eq!(at(256, 0).a, 0);
        assert!(graph(&count(&[])).is_none(), "什么都没有就不画");
        assert!(graph(&count(&[px(0, 0, 0, 255)])).is_some(), "全黑的也有");
    }
}
