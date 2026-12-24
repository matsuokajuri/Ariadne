//! 看表格：整张连着看，不分页。露出来的部分切成小块在后台画，冻结的行列单独一块不跟着滚。

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, mpsc};
use std::time::Instant;

use ariadne_read::{Lines, Plan, Table, Tally};
use slint::{ComponentHandle, Image, ModelRc, SharedPixelBuffer, VecModel};
use specular_anim::Waker;
use specular_core::CancelToken;

use crate::glide::Glide;
use crate::press::Press;
use crate::slots::{Slots, sync};
use crate::{AppWindow, Cells, Head, Leaf, Side};

/// 一小块有多少物理像素。
const TILE: (u32, u32) = (640, 320);
const PER_PT: f64 = 96.0 / 72.0;
pub const LEAST: f32 = 0.25;
pub const MOST: f32 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Tile {
    tab: usize,
    /// 一点有几个像素（`f64` 的二进制）。
    k: u64,
    x: u32,
    y: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Key {
    Tile(Tile),
    Tally(usize, [u64; 4]),
}

enum Got {
    Tile(Tile, Option<SharedPixelBuffer<slint::Rgba8Pixel>>),
    Tally(usize, [u64; 4], Tally),
}

/// 每张工作表各自停在哪儿。
#[derive(Clone, Copy, Default)]
struct Stand {
    /// 滚过了多少（点），不算冻结的。
    off: (f64, f64),
    /// 光标在哪一行哪一列，从哪一格开始选的。
    cursor: (u64, u64),
    from: (u64, u64),
}

pub struct Grid {
    table: Arc<dyn Table>,
    pub tab: usize,
    pub zoom: f32,
    stands: Vec<Stand>,
    press: Press<Key>,
    rx: mpsc::Receiver<Got>,
    tiles: HashMap<Tile, (u64, Option<Image>)>,
    version: u64,
    /// 正显示的是照哪个倍数画的；新的倍数全画好了才换过去，中间不闪白。
    shown: u64,
    panes: [Slots<Tile>; 4],
    tally: Option<(usize, [u64; 4], Tally)>,
    columns: Rc<VecModel<Head>>,
    rows: Rc<VecModel<Head>>,
    areas: Rc<VecModel<Leaf>>,
    cursors: Rc<VecModel<Leaf>>,
    glide: Glide,
    ready: bool,
}

/// 此刻各块的大小，物理像素。
struct Room {
    unit: f64,
    /// 一点有几个像素。
    k: f64,
    /// 行号有多宽，列标有多高。
    edge: (f64, f64),
    /// 冻结的有多大。
    hold: (f64, f64),
    /// 能滚的那一块露出多大。
    body: (f64, f64),
    /// 滚过了多少。
    off: (f64, f64),
}

impl Grid {
    pub fn new(ui: &AppWindow, table: Arc<dyn Table>, wake: Waker) -> Grid {
        let (tx, rx) = mpsc::channel();
        let t = Arc::clone(&table);
        let press = Press::new("ariadne-table", 3, move |k, cancel| {
            let got = work(&*t, k, cancel);
            if !cancel.is_cancelled() {
                let _ = tx.send(got);
                wake();
            }
        });
        let n = table.tabs().len();
        let g = Grid {
            tab: 0,
            zoom: 1.0,
            stands: vec![Stand::default(); n.max(1)],
            press,
            rx,
            tiles: HashMap::new(),
            version: 0,
            shown: 0,
            panes: Default::default(),
            tally: None,
            columns: Rc::default(),
            rows: Rc::default(),
            areas: Rc::default(),
            cursors: Rc::default(),
            glide: Glide::default(),
            ready: false,
            table,
        };
        let c = ui.global::<Cells>();
        let [body, top, side, corner] = &g.panes;
        c.set_body(body.leaves());
        c.set_body_prints(body.prints());
        c.set_top(top.leaves());
        c.set_top_prints(top.prints());
        c.set_side(side.leaves());
        c.set_side_prints(side.prints());
        c.set_corner(corner.leaves());
        c.set_corner_prints(corner.prints());
        c.set_columns(ModelRc::from(Rc::clone(&g.columns)));
        c.set_rows(ModelRc::from(Rc::clone(&g.rows)));
        c.set_areas(ModelRc::from(Rc::clone(&g.areas)));
        c.set_cursors(ModelRc::from(Rc::clone(&g.cursors)));
        c.set_tall(false);
        // 只有一张就不用标签。
        let names = g.table.tabs().iter().map(|p| p.name.as_str().into());
        let side = ui.global::<Side>();
        side.set_tabs(if n > 1 {
            ModelRc::new(VecModel::from_iter(names))
        } else {
            ModelRc::default()
        });
        side.set_tab_at(0);
        g
    }

    fn plan(&self) -> &Plan {
        &self.table.tabs()[self.tab]
    }

    fn here(&mut self) -> &mut Stand {
        &mut self.stands[self.tab]
    }

    fn room(&self, ui: &AppWindow) -> Room {
        let p = self.plan();
        let unit = f64::from(ui.window().scale_factor().max(0.1));
        let k = f64::from(self.zoom) * PER_PT * unit;
        let win = (
            (f64::from(ui.get_area_w()) * unit).max(1.0),
            (f64::from(ui.get_area_h()) * unit).max(1.0),
        );
        let off = self.stands[self.tab].off;
        if p.chart.is_some() {
            return Room {
                unit,
                k,
                edge: (0.0, 0.0),
                hold: (0.0, 0.0),
                body: win,
                off: ((off.0 * k).round(), (off.1 * k).round()),
            };
        }
        let hold = (
            (p.columns.at(p.frozen.1) * k).round(),
            (p.rows.at(p.frozen.0) * k).round(),
        );
        // 行号的位数看滚到哪儿。
        let last = p.rows.find(p.rows.at(p.frozen.0) + off.1 + win.1 / k) + 1;
        let digits = last.to_string().len().max(3) as f64;
        let edge = (
            ((14.0 + digits * 7.0) * unit).round(),
            (24.0 * unit).round(),
        );
        Room {
            unit,
            k,
            edge,
            hold,
            body: (
                (win.0 - edge.0 - hold.0).max(1.0),
                (win.1 - edge.1 - hold.1).max(1.0),
            ),
            off: ((off.0 * k).round(), (off.1 * k).round()),
        }
    }

    /// 整张多大（点）。
    fn whole(&self) -> (f64, f64) {
        let p = self.plan();
        p.chart.unwrap_or((p.columns.end(), p.rows.end()))
    }

    /// 最多能滚多少（点）。
    fn limit(&self, r: &Room) -> (f64, f64) {
        let (w, h) = self.whole();
        (
            (w - (r.hold.0 + r.body.0) / r.k).max(0.0),
            (h - (r.hold.1 + r.body.1) / r.k).max(0.0),
        )
    }

    fn clamp(&mut self, ui: &AppWindow) {
        let lim = self.limit(&self.room(ui));
        let off = &mut self.here().off;
        *off = (off.0.clamp(0.0, lim.0), off.1.clamp(0.0, lim.1));
    }

    pub fn take(&mut self) {
        while let Ok(g) = self.rx.try_recv() {
            self.version += 1;
            match g {
                Got::Tile(t, p) => {
                    let image = p.map(Image::from_rgba8);
                    self.tiles.insert(t, (self.version, image));
                }
                Got::Tally(tab, area, t) => self.tally = Some((tab, area, t)),
            }
        }
    }

    /// 摆好四块，把还缺的交给后台。
    pub fn layout(&mut self, ui: &AppWindow) {
        self.clamp(ui);
        let r = self.room(ui);
        let bits = r.k.to_bits();
        // 四块各露出整张里的哪一段：起点、长度。
        let xs = [(r.hold.0 + r.off.0, r.body.0), (0.0, r.hold.0)];
        let ys = [(r.hold.1 + r.off.1, r.body.1), (0.0, r.hold.1)];
        let panes = [
            (xs[0], ys[0]),
            (xs[0], ys[1]),
            (xs[1], ys[0]),
            (xs[1], ys[1]),
        ];
        let mut list = Vec::new();
        let mut near = Vec::new();
        self.ready = true;
        for (x, y) in panes {
            for t in self.cover(bits, x, y, 0.0) {
                if !self.tiles.contains_key(&t) {
                    self.ready = false;
                    list.push((true, Key::Tile(t)));
                }
            }
            near.extend(self.cover(bits, x, y, 1.0));
        }
        if self.ready {
            self.shown = bits;
        }
        let missing = near.iter().filter(|t| !self.tiles.contains_key(*t));
        list.extend(missing.map(|t| (false, Key::Tile(*t))));
        let area = self.area();
        let many = area[0] != area[2] || area[1] != area[3];
        let known = matches!(&self.tally, Some((t, a, _)) if (*t, *a) == (self.tab, area));
        if many && !known {
            list.push((false, Key::Tally(self.tab, area)));
        }
        self.press.want(list);
        let shown = self.shown;
        let (tab, slack) = (self.tab, 3);
        self.tiles.retain(|t, _| {
            t.tab == tab
                && (t.k == shown && shown != bits
                    || near.iter().any(|n| {
                        n.k == t.k && n.x.abs_diff(t.x) <= slack && n.y.abs_diff(t.y) <= slack
                    }))
        });

        // 正显示的倍数和现在的不一样时，拉大缩小先顶着。
        let old = f64::from_bits(shown);
        let grow = if old > 0.0 { r.k / old } else { 1.0 };
        for (i, (x, y)) in panes.into_iter().enumerate() {
            let shrunk = |(a, l): (f64, f64)| (a / grow, l / grow);
            let items: Vec<_> = self
                .cover(shown, shrunk(x), shrunk(y), 0.0)
                .into_iter()
                .map(|t| {
                    let at = |n: u32, side: u32, from: f64| {
                        ((f64::from(n) * f64::from(side) * grow - from) / r.unit) as f32
                    };
                    let long = |side: u32| (f64::from(side) * grow / r.unit) as f32;
                    let leaf = Leaf {
                        x: at(t.x, TILE.0, x.0),
                        y: at(t.y, TILE.1, y.0),
                        w: long(TILE.0),
                        h: long(TILE.1),
                        shown: true,
                    };
                    (t, leaf)
                })
                .collect();
            let tiles = &self.tiles;
            self.panes[i].set(&items, |t| {
                let (v, image) = tiles.get(&t)?;
                Some((*v, image.clone()?))
            });
        }
        self.tell(ui, &r, panes);
    }

    /// 盖住整张里这一片的小块；`more` 是四边多要几分之几。
    fn cover(&self, k: u64, x: (f64, f64), y: (f64, f64), more: f64) -> Vec<Tile> {
        let kf = f64::from_bits(k);
        if x.1 <= 0.0 || y.1 <= 0.0 || kf <= 0.0 {
            return Vec::new();
        }
        let whole = self.whole();
        let span = |(a, l): (f64, f64), side: u32, end: f64| {
            let side = f64::from(side);
            let from = ((a - more * side).max(0.0) / side).floor() as u32;
            let to = ((a + l + more * side) / side)
                .ceil()
                .min((end * kf / side).ceil()) as u32;
            from..to
        };
        let mut v = Vec::new();
        for ty in span(y, TILE.1, whole.1) {
            for tx in span(x, TILE.0, whole.0) {
                v.push(Tile {
                    tab: self.tab,
                    k,
                    x: tx,
                    y: ty,
                });
            }
        }
        v
    }

    /// 选中的一片：上、左、下、右。
    fn area(&self) -> [u64; 4] {
        let s = self.stands[self.tab];
        let (a, b) = (s.from, s.cursor);
        [a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1)]
    }

    fn tell(&self, ui: &AppWindow, r: &Room, panes: [((f64, f64), (f64, f64)); 4]) {
        let c = ui.global::<Cells>();
        let p = self.plan();
        let px = |v: f64| (v / r.unit) as f32;
        c.set_chart(p.chart.is_some());
        c.set_gutter(px(r.edge.0));
        c.set_strip(px(r.edge.1));
        c.set_hold_w(px(r.hold.0));
        c.set_hold_h(px(r.hold.1));
        c.set_moved_x(r.off.0 > 0.0);
        c.set_moved_y(r.off.1 > 0.0);
        let area = self.area();
        let heads = |lines: &Lines, frozen: u64, side: usize, name: &dyn Fn(u64) -> String| {
            let (hold, body, off) = if side == 0 {
                (r.hold.0, r.body.0, r.off.0)
            } else {
                (r.hold.1, r.body.1, r.off.1)
            };
            let at = |i: u64| (lines.at(i) * r.k).round();
            let on = |i: u64| {
                let (a, b) = (area[1 - side], area[3 - side]);
                (a..=b).contains(&i)
            };
            let mut v = Vec::new();
            let mut put = |i: u64, a: f64, b: f64| {
                if b > a {
                    v.push(Head {
                        at: px(a),
                        size: px(b - a),
                        text: name(i).into(),
                        on: on(i),
                    });
                }
            };
            for i in 0..frozen {
                put(i, at(i), at(i + 1));
            }
            let mut i = lines.find((hold + off) / r.k + 1e-6).max(frozen);
            while i < lines.count() && at(i) - off < hold + body {
                // 半截被冻结的盖住：只写露出来的部分。
                put(i, (at(i) - off).max(hold), at(i + 1) - off);
                i += 1;
            }
            v
        };
        if p.chart.is_some() {
            sync(&self.columns, Vec::new());
            sync(&self.rows, Vec::new());
        } else {
            sync(&self.columns, heads(&p.columns, p.frozen.1, 0, &letters));
            sync(
                &self.rows,
                heads(&p.rows, p.frozen.0, 1, &|i| format!("{}", i + 1)),
            );
        }

        let s = self.stands[self.tab];
        let spot = self.table.spot(self.tab, s.cursor.0, s.cursor.1);
        let many = area[0] != area[2] || area[1] != area[3];
        let boxes = |a: [u64; 4], shown: bool| {
            panes
                .iter()
                .map(|(x, y)| {
                    let side = |lines: &Lines, from: u64, to: u64, (at, long): (f64, f64)| {
                        // 整列选中有几千万像素长，露不出来的就不算了。
                        let a = ((lines.at(from) * r.k).round() - at).clamp(-20.0, long + 20.0);
                        let b = ((lines.at(to + 1) * r.k).round() - at).clamp(-20.0, long + 20.0);
                        (px(a), px(b - a))
                    };
                    let (x, w) = side(&p.columns, a[1], a[3], *x);
                    let (y, h) = side(&p.rows, a[0], a[2], *y);
                    Leaf {
                        x,
                        y,
                        w,
                        h,
                        shown: shown && w > 0.0 && h > 0.0,
                    }
                })
                .collect::<Vec<_>>()
        };
        let cells = p.chart.is_none();
        sync(&self.areas, boxes(area, cells && many));
        sync(&self.cursors, boxes(spot.area, cells));
        c.set_spot(
            if many {
                format!("{} × {}", area[2] - area[0] + 1, area[3] - area[1] + 1)
            } else {
                spot.name
            }
            .into(),
        );
        c.set_content(if cells { spot.text } else { p.name.clone() }.into());
        c.set_formula(spot.formula.unwrap_or_default().into());
        c.set_tally(self.note(area, many).into());

        let lim = self.limit(r);
        let whole = self.whole();
        let bar = |off: f64, lim: f64, body: f64, hold: f64, whole: f64| {
            if lim <= 0.0 {
                return (0.0, 1.0);
            }
            let room = (whole * r.k - hold).max(1.0);
            ((off / lim) as f32, (body / room).clamp(0.0, 0.99) as f32)
        };
        let (v, q) = bar(s.off.0, lim.0, r.body.0, r.hold.0, whole.0);
        c.set_value_x(v);
        c.set_portion_x(q);
        let (v, q) = bar(s.off.1, lim.1, r.body.1, r.hold.1, whole.1);
        c.set_value_y(v);
        c.set_portion_y(q);
        let first = p.rows.find((r.hold.1 + r.off.1) / r.k + 1e-6) + 1;
        c.set_hint(format!("第 {first} 行").into());
        ui.set_zoom(format!("{:.0}%", self.zoom * 100.0).into());
    }

    /// 底下的一句：选了一片就是合计，不然是整张有多大。
    fn note(&self, area: [u64; 4], many: bool) -> String {
        let p = self.plan();
        if p.chart.is_some() {
            return String::new();
        }
        if !many {
            return format!("{} 行 × {} 列", p.used.0, p.used.1);
        }
        match &self.tally {
            Some((tab, a, t)) if (*tab, *a) == (self.tab, area) => {
                let mut s = format!("计数 {}", t.filled);
                if t.numbers > 0 {
                    let mean = t.sum / t.numbers as f64;
                    s = format!(
                        "平均 {}　　{s}　　最小 {}　　最大 {}　　求和 {}",
                        number(mean),
                        number(t.least),
                        number(t.most),
                        number(t.sum)
                    );
                }
                s
            }
            _ => "正在算…".into(),
        }
    }

    // --- 走动 ---

    pub fn scroll(&mut self, ui: &AppWindow, dx: f32, dy: f32) -> bool {
        let s = f64::from(self.zoom) * PER_PT;
        let before = self.here().off;
        let off = &mut self.here().off;
        off.0 -= f64::from(dx) / s;
        off.1 -= f64::from(dy) / s;
        self.clamp(ui);
        before != self.here().off
    }

    pub fn wheel(&mut self, ui: &AppWindow, dx: f32, dy: f32, notch: f32) {
        if dx == 0.0 && self.glide.push(dy, notch) {
            return;
        }
        self.scroll(ui, dx, dy);
    }

    pub fn glide(&mut self, ui: &AppWindow, now: Instant) -> bool {
        if !self.glide.moving() {
            return false;
        }
        let d = self.glide.step(now);
        if !self.scroll(ui, 0.0, d) {
            self.glide.stop();
        }
        true
    }

    pub fn bar(&mut self, ui: &AppWindow, f: f32, down: bool) {
        let lim = self.limit(&self.room(ui));
        let off = &mut self.here().off;
        if down {
            off.1 = lim.1 * f64::from(f);
        } else {
            off.0 = lim.0 * f64::from(f);
        }
    }

    /// 窗口里的一点（从左上角那格算起，逻辑像素）是哪一格。
    fn under(&self, ui: &AppWindow, x: f32, y: f32) -> (u64, u64) {
        let r = self.room(ui);
        let p = self.plan();
        let side = |v: f32, hold: f64, off: f64, lines: &Lines| {
            let v = f64::from(v) * r.unit;
            lines.find(if v < hold { v } else { v + off } / r.k)
        };
        (
            side(y, r.hold.1, r.off.1, &p.rows),
            side(x, r.hold.0, r.off.0, &p.columns),
        )
    }

    pub fn press(&mut self, ui: &AppWindow, x: f32, y: f32, more: bool) {
        self.glide.stop();
        let at = self.under(ui, x, y);
        self.choose(at, more);
    }

    fn choose(&mut self, at: (u64, u64), more: bool) {
        // 点在合并的格子里，就是它的左上角。
        let a = self.table.spot(self.tab, at.0, at.1).area;
        let s = self.here();
        s.cursor = if more { at } else { (a[0], a[1]) };
        if !more {
            s.from = s.cursor;
        }
    }

    /// 按着拖：连着选；拖出边就跟着滚。
    pub fn stretch(&mut self, ui: &AppWindow, x: f32, y: f32) {
        let r = self.room(ui);
        let past = |v: f32, hold: f64, body: f64| {
            let v = f64::from(v) * r.unit;
            let end = hold + body;
            if v > end {
                (end - v) / r.unit
            } else if v < 0.0 {
                -v / r.unit
            } else {
                0.0
            }
        };
        let (dx, dy) = (
            past(x, r.hold.0, r.body.0) as f32,
            past(y, r.hold.1, r.body.1) as f32,
        );
        if dx != 0.0 || dy != 0.0 {
            self.scroll(ui, dx, dy);
        }
        let inside = |v: f32, long: f64| v.clamp(0.0, ((long - 1.0) / r.unit) as f32);
        let at = self.under(
            ui,
            inside(x, r.hold.0 + r.body.0),
            inside(y, r.hold.1 + r.body.1),
        );
        self.choose(at, true);
    }

    /// 方向键：走一格，藏起来的行列跳过。
    pub fn step(&mut self, ui: &AppWindow, dx: i8, dy: i8, more: bool) {
        let s = self.stands[self.tab];
        let a = if more {
            [s.cursor.0, s.cursor.1, s.cursor.0, s.cursor.1]
        } else {
            self.table.spot(self.tab, s.cursor.0, s.cursor.1).area
        };
        let p = self.plan();
        let walk = |lines: &Lines, low: u64, high: u64, d: i8| {
            let mut i = if d > 0 { high } else { low };
            loop {
                i = match d {
                    0 => return low,
                    1.. => i + 1,
                    _ if i == 0 => return low,
                    _ => i - 1,
                };
                if i >= lines.count() {
                    return low;
                }
                if lines.at(i + 1) > lines.at(i) {
                    return i;
                }
            }
        };
        let at = (
            walk(&p.rows, a[0], a[2], dy),
            walk(&p.columns, a[1], a[3], dx),
        );
        self.choose(at, more);
        self.reveal(ui);
    }

    /// 光标那一格露出来。
    fn reveal(&mut self, ui: &AppWindow) {
        self.glide.stop();
        let r = self.room(ui);
        let s = self.stands[self.tab];
        let a = self.table.spot(self.tab, s.cursor.0, s.cursor.1).area;
        let p = self.plan();
        let side =
            |lines: &Lines, frozen: u64, from: u64, to: u64, off: f64, hold: f64, body: f64| {
                if from < frozen {
                    return off;
                }
                let (a, b) = (lines.at(from) - hold / r.k, lines.at(to + 1) - hold / r.k);
                let body = body / r.k;
                if a < off || b - a > body {
                    a
                } else if b > off + body {
                    b - body
                } else {
                    off
                }
            };
        let off = (
            side(
                &p.columns, p.frozen.1, a[1], a[3], s.off.0, r.hold.0, r.body.0,
            ),
            side(&p.rows, p.frozen.0, a[0], a[2], s.off.1, r.hold.1, r.body.1),
        );
        self.here().off = off;
    }

    /// 上下一屏，光标跟着走。
    pub fn screen(&mut self, ui: &AppWindow, down: bool) {
        self.glide.stop();
        let r = self.room(ui);
        let page = (r.body.1 / r.k * 0.94).max(1.0);
        let p = self.plan();
        let s = self.stands[self.tab];
        let y = p.rows.at(s.cursor.0) + if down { page } else { -page };
        let row = p
            .rows
            .find(y.max(0.0))
            .min(p.rows.count().saturating_sub(1));
        let here = self.here();
        here.off.1 += if down { page } else { -page };
        self.clamp(ui);
        self.choose((row, s.cursor.1), false);
        self.reveal(ui);
    }

    /// 这一行的第一格，或者写了东西的最后一列。
    pub fn row_edge(&mut self, ui: &AppWindow, start: bool, more: bool) {
        let last = self.plan().used.1.saturating_sub(1);
        let row = self.stands[self.tab].cursor.0;
        self.choose((row, if start { 0 } else { last }), more);
        self.reveal(ui);
    }

    pub fn corner(&mut self, ui: &AppWindow, start: bool) {
        let used = self.plan().used;
        let at = if start {
            (0, 0)
        } else {
            (used.0.saturating_sub(1), used.1.saturating_sub(1))
        };
        self.choose(at, false);
        self.reveal(ui);
        if start {
            // 第一格常常冻结着，本来就露在外面；要的是整张回到最上面。
            self.here().off = (0.0, 0.0);
        }
    }

    pub fn zoom_to(&mut self, ui: &AppWindow, z: f32, at: Option<(f32, f32)>) {
        let r = self.room(ui);
        let old = f64::from(self.zoom) * PER_PT;
        self.zoom = z.clamp(LEAST, MOST);
        let new = f64::from(self.zoom) * PER_PT;
        // 指着的那一格不动；没指着就是左上角不动。
        let p = at.unwrap_or_default();
        let hold = (r.hold.0 / r.unit, r.hold.1 / r.unit);
        let side = |v: f32, edge: f64, hold: f64| (f64::from(v) - edge / r.unit - hold).max(0.0);
        let (px, py) = (side(p.0, r.edge.0, hold.0), side(p.1, r.edge.1, hold.1));
        let off = &mut self.here().off;
        off.0 += px / old - px / new;
        off.1 += py / old - py / new;
        self.clamp(ui);
    }

    pub fn pick_tab(&mut self, ui: &AppWindow, i: usize) {
        if i < self.table.tabs().len() {
            self.tab = i;
            self.glide.stop();
            self.shown = 0;
            ui.global::<Side>().set_tab_at(i as i32);
        }
    }

    #[cfg(feature = "script")]
    pub fn settled(&self) -> bool {
        self.ready && !self.glide.moving()
    }

    #[cfg(feature = "script")]
    pub fn describe(&self) -> String {
        let s = self.stands[self.tab];
        format!(
            "表 {}/{} 格 {:?} 滚过 {:.0},{:.0} 小块 {}",
            self.tab + 1,
            self.table.tabs().len(),
            s.cursor,
            s.off.0,
            s.off.1,
            self.tiles.len()
        )
    }
}

fn work(t: &dyn Table, k: Key, cancel: &CancelToken) -> Got {
    match k {
        Key::Tile(i) => {
            let k = f64::from_bits(i.k);
            let at = (
                f64::from(i.x) * f64::from(TILE.0) / k,
                f64::from(i.y) * f64::from(TILE.1) / k,
            );
            let r = t.piece(i.tab, at, k, TILE, cancel);
            Got::Tile(
                i,
                r.map(|r| SharedPixelBuffer::clone_from_slice(&r.data, r.w, r.h)),
            )
        }
        Key::Tally(tab, area) => Got::Tally(tab, area, t.tally(tab, area, cancel)),
    }
}

/// 列标：A、B……Z、AA。
fn letters(mut i: u64) -> String {
    let mut s = Vec::new();
    loop {
        s.push(b'A' + (i % 26) as u8);
        if i < 26 {
            break;
        }
        i = i / 26 - 1;
    }
    s.reverse();
    String::from_utf8(s).unwrap_or_default()
}

/// 合计写成 `1,234.5`；太大太小的写成科学记数。
fn number(v: f64) -> String {
    if v != 0.0 && !(1e-4..1e15).contains(&v.abs()) {
        return format!("{v:.4e}");
    }
    let s = format!("{v:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    let (sign, s) = s.strip_prefix('-').map_or(("", s), |r| ("-", r));
    let (whole, rest) = s.split_once('.').map_or((s, ""), |(a, b)| (a, b));
    let mut out = String::from(sign);
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if !rest.is_empty() {
        out.push('.');
        out.push_str(rest);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn column_letters() {
        assert_eq!(
            [0, 25, 26, 701, 702].map(letters),
            ["A", "Z", "AA", "ZZ", "AAA"]
        );
    }

    #[test]
    fn totals_people_read() {
        assert_eq!(number(1234567.0), "1,234,567");
        assert_eq!(number(-0.1 - 0.2), "-0.3");
        assert_eq!(number(999.5), "999.5");
        assert_eq!(number(0.0), "0");
        assert_eq!(number(3e20), "3.0000e20");
    }
}
