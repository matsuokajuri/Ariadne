//! 看表格：整张连着看，不分页。露出来的部分切成小块在后台画，冻结的行列单独一块不跟着滚。

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::Instant;

use ariadne_read::words::{How, Needle};
use ariadne_read::{Jump, Lines, Plan, Table, Tally};
use slint::{Color, ComponentHandle, Image, ModelRc, SharedPixelBuffer, VecModel};
use specular_anim::Waker;
use specular_core::CancelToken;

use crate::glide::Glide;
use crate::press::Press;
use crate::seek::{self, Finding, Spot};
use crate::slots::{Slots, sync};
use crate::{AppWindow, Cells, Head, Leaf, Side};

/// 一小块有多少物理像素。
const TILE: (u32, u32) = (640, 320);
const PER_PT: f64 = 96.0 / 72.0;
pub const LEAST: f32 = 0.25;
pub const MOST: f32 = 6.0;
/// 查找时几行算一段。
const PART: u64 = 4000;
/// 列号不会比这大；一格排在一张表的第几个，就是行号乘它加列号。
const WIDE: usize = 1 << 15;
/// 找到的格子要避开右上角的查找框，它这么大（逻辑像素）。
const FIND_BAR: (f64, f64) = (468.0, 56.0);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Tile {
    tab: usize,
    /// 一点有几个像素（`f64` 的二进制）。
    k: u64,
    x: u32,
    y: u32,
    /// 列宽改到第几版。
    look: u32,
}

/// 每张表拖过以后的列宽：每一列从哪儿起。
type Wide = Arc<Mutex<Vec<Option<Arc<[f64]>>>>>;

/// 按在列标上以后。
#[derive(Clone, Copy)]
enum Held {
    /// 拖着第几列的右边；现在拖到哪儿（逻辑像素）。
    Edge(u64, f32),
    /// 选着整列。
    Column,
}

/// 离两列的分界多近算指着它（逻辑像素）。
const NEAR: f32 = 5.0;
/// 列宽最窄、最宽（点）。
const WIDTHS: (f64, f64) = (8.0, 3000.0);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Key {
    Tile(Tile),
    Tally(usize, [u64; 4]),
}

enum Got {
    Tile(Tile, Option<SharedPixelBuffer<slint::Rgba8Pixel>>),
    Tally(usize, [u64; 4], Tally),
    /// 这一件中途出错了。
    Broken(Key),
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

/// 找到的一格。
#[derive(Clone, Copy)]
struct Found {
    row: u64,
    column: u64,
}

impl seek::Hit for Found {
    fn at(&self) -> usize {
        order(self.row, self.column)
    }
}

fn order(row: u64, column: u64) -> usize {
    (row as usize).saturating_mul(WIDE) + column as usize
}

/// 后台取齐了的、要复制的字。
pub struct Copied {
    /// 太多了放不下的是 `None`。
    pub text: Option<String>,
    /// 几行几列；只有一格的是空的。
    pub size: String,
}

/// 露着的一行，给屏幕阅读器。
pub struct Row {
    pub row: u64,
    /// 离窗口上边多远、多高（逻辑像素）。
    pub y: f32,
    pub h: f32,
    pub cells: Vec<Cell>,
}

/// 其中的一格：占着哪些格子，横着从哪儿到哪儿，多高。
pub struct Cell {
    pub area: [u64; 4],
    pub x: (f32, f32),
    pub h: f32,
}

/// 屏幕阅读器那边最多同时有几列、一共多少格。
const HEARD: (usize, usize) = (40, 1200);

/// 露出整张里的哪一段：起点和长度，先横着后竖着。
type Pane = ((f64, f64), (f64, f64));
type Panes = [Pane; 4];

pub struct Grid {
    table: Arc<dyn Table>,
    /// 每张工作表的样子；列宽拖过的改在这里，文件不动。
    plans: Vec<Plan>,
    wide: Wide,
    /// 每张表的列宽改到第几版。
    looks: Vec<u32>,
    held: Option<Held>,
    pub tab: usize,
    pub zoom: f32,
    stands: Vec<Stand>,
    press: Press<Key>,
    rx: mpsc::Receiver<Got>,
    /// 有的地方没画成。
    pub broken: bool,
    tiles: HashMap<Tile, (u64, Option<Image>)>,
    version: u64,
    /// 正显示的是照哪个倍数画的；新的倍数全画好了才换过去，中间不闪白。
    shown: (u64, u32),
    panes: [Slots<Tile>; 4],
    tally: Option<(usize, [u64; 4], Tally)>,
    columns: Rc<VecModel<Head>>,
    rows: Rc<VecModel<Head>>,
    areas: Rc<VecModel<Leaf>>,
    cursors: Rc<VecModel<Leaf>>,
    glide: Glide,
    ready: bool,
    finding: Option<Finding<Found>>,
    /// 查找分成的段里，每张表从第几段起；末尾是一共几段。
    starts: Arc<[u32]>,
    found: Rc<VecModel<Leaf>>,
    /// 点链接以前在哪张表的哪儿。
    trail: Vec<(usize, Stand)>,
    copying: CancelToken,
    copied: (mpsc::Sender<Copied>, mpsc::Receiver<Copied>),
    /// 鼠标停在哪格有批注的上面。
    over: Option<(u64, u64)>,
    /// 点着的文本框：里面的字，在整张里占着哪一块（点）。
    label: Option<(String, [f64; 4])>,
    wake: Waker,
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
        let wide = Wide::default();
        let xs = Arc::clone(&wide);
        let ring = Arc::clone(&wake);
        let broke = {
            let (tx, ring) = (tx.clone(), Arc::clone(&wake));
            move |k| {
                let _ = tx.send(Got::Broken(k));
                ring();
            }
        };
        let draw = move |k, cancel: &CancelToken| {
            let got = work(&*t, &xs, k, cancel);
            if !cancel.is_cancelled() {
                let _ = tx.send(got);
                ring();
            }
        };
        let press = Press::new("ariadne-table", 3, draw, broke);
        let n = table.tabs().len();
        let mut parts = 0u32;
        let starts = std::iter::once(0)
            .chain(table.tabs().iter().map(|p| {
                let n = if p.chart.is_some() { 0 } else { p.used.0 };
                parts = parts.saturating_add(u32::try_from(n.div_ceil(PART)).unwrap_or(u32::MAX));
                parts
            }))
            .collect();
        let g = Grid {
            tab: 0,
            zoom: 1.0,
            stands: vec![Stand::default(); n.max(1)],
            press,
            rx,
            broken: false,
            tiles: HashMap::new(),
            version: 0,
            shown: (0, 0),
            panes: Default::default(),
            tally: None,
            columns: Rc::default(),
            rows: Rc::default(),
            areas: Rc::default(),
            cursors: Rc::default(),
            glide: Glide::default(),
            ready: false,
            finding: None,
            starts,
            found: Rc::default(),
            trail: Vec::new(),
            copying: CancelToken::new(),
            copied: mpsc::channel(),
            over: None,
            label: None,
            wake,
            plans: table.tabs().to_vec(),
            wide,
            looks: vec![0; n.max(1)],
            held: None,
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
        c.set_found(ModelRc::from(Rc::clone(&g.found)));
        c.set_address(slint::SharedString::default());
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
        let ink = |p: &Plan| {
            p.tint
                .map_or_else(Color::default, |[r, g, b]| Color::from_rgb_u8(r, g, b))
        };
        side.set_tab_inks(ModelRc::new(VecModel::from_iter(g.plans.iter().map(ink))));
        c.set_guiding(false);
        g
    }

    fn plan(&self) -> &Plan {
        &self.plans[self.tab]
    }

    /// 拖过列宽的，每一列从哪儿起。
    fn xs(&self) -> Option<&[f64]> {
        match &self.plan().columns {
            Lines::Each(v) if self.looks[self.tab] > 0 => Some(v),
            _ => None,
        }
    }

    // --- 列标 ---

    /// 列标上的 `x`（从第一列那一边量，逻辑像素）指着哪一列的右边。
    fn edge(&self, r: &Room, x: f32) -> Option<u64> {
        let p = self.plan();
        if p.chart.is_some() {
            return None;
        }
        let v = f64::from(x) * r.unit;
        let end = |i: u64| {
            let at = (p.columns.at(i + 1) * r.k).round();
            (at - if i < p.frozen.1 { 0.0 } else { r.off.0 }) / r.unit
        };
        let at = p
            .columns
            .find(if v < r.hold.0 { v } else { v + r.off.0 } / r.k);
        // 左边那一列的右边，跳过藏起来的。
        let open = |i: &u64| p.columns.at(i + 1) > p.columns.at(*i);
        let before = (0..at).rev().find(open);
        let near = |i: &u64| (end(*i) - f64::from(x)).abs() <= f64::from(NEAR);
        let i = [Some(at), before].into_iter().flatten().find(near)?;
        // 分界往后一点是藏起来的那一列：往右拖把它拉出来。
        let hidden = i + 1 < p.columns.count() && !open(&(i + 1));
        if hidden && f64::from(x) > end(i) + 0.5 {
            let last = (i + 1..p.columns.count()).take_while(|n| !open(n)).last();
            return last;
        }
        Some(i)
    }

    pub fn edge_hover(&mut self, ui: &AppWindow, x: f32) {
        let r = self.room(ui);
        let on = self.edge(&r, self.turn(&r, x)).is_some();
        ui.global::<Cells>().set_edge(on);
    }

    pub fn edge_press(&mut self, ui: &AppWindow, x: f32, more: bool) {
        self.glide.stop();
        let r = self.room(ui);
        let at = self.turn(&r, x);
        if let Some(i) = self.edge(&r, at).filter(|_| !more) {
            self.held = Some(Held::Edge(i, at));
        } else if self.plan().chart.is_none() {
            self.held = Some(Held::Column);
            let (_, column) = self.under(ui, x, 0.0);
            self.pick_line(false, column, more);
        }
    }

    pub fn edge_drag(&mut self, ui: &AppWindow, x: f32) {
        let r = self.room(ui);
        let at = self.turn(&r, x);
        match self.held {
            Some(Held::Edge(i, _)) => {
                let end = ((r.hold.0 + r.body.0) / r.unit) as f32;
                let at = at.clamp(self.left(&r, i) + (WIDTHS.0 * r.k / r.unit) as f32, end);
                self.held = Some(Held::Edge(i, at));
                let c = ui.global::<Cells>();
                c.set_guide(at);
                c.set_guiding(true);
            }
            Some(Held::Column) => {
                let end = ((r.hold.0 + r.body.0 - 1.0) / r.unit) as f32;
                let (_, column) = self.under(ui, self.turn(&r, at.clamp(0.0, end)), 0.0);
                self.pick_line(false, column, true);
            }
            None => {}
        }
    }

    pub fn edge_drop(&mut self, ui: &AppWindow) {
        let c = ui.global::<Cells>();
        let moved = c.get_guiding();
        c.set_guiding(false);
        if let Some(Held::Edge(i, at)) = self.held.take()
            && moved
        {
            let r = self.room(ui);
            let width = f64::from(at - self.left(&r, i)) * r.unit / r.k;
            self.widen(i, width);
        }
    }

    /// 双击分界：放得下这一列里的字；本来藏着的拉出来。
    pub fn edge_fit(&mut self, ui: &AppWindow, x: f32) {
        self.held = None;
        ui.global::<Cells>().set_guiding(false);
        let r = self.room(ui);
        let Some(i) = self.edge(&r, self.turn(&r, x)) else {
            return;
        };
        let p = self.plan();
        let first = p.rows.find((r.hold.1 + r.off.1) / r.k);
        let need = self.table.fit(self.tab, i, first..first + 500);
        self.widen(i, need.max(24.0));
    }

    pub fn row_press(&mut self, ui: &AppWindow, y: f32, more: bool) {
        self.glide.stop();
        if self.plan().chart.is_some() {
            return;
        }
        let r = self.room(ui);
        let end = ((r.hold.1 + r.body.1 - 1.0) / r.unit) as f32;
        let (row, _) = self.under(ui, 0.0, y.clamp(0.0, end));
        self.pick_line(true, row, more);
    }

    /// 选中一整行（列）里有内容的部分；`more` 是从上次选的那一行（列）连到这里。
    fn pick_line(&mut self, row: bool, i: u64, more: bool) {
        self.label = None;
        let used = self.plan().used;
        let s = self.here();
        if row {
            s.cursor = (i, 0);
            s.from = (if more { s.from.0 } else { i }, used.1.saturating_sub(1));
        } else {
            s.cursor = (0, i);
            s.from = (used.0.saturating_sub(1), if more { s.from.1 } else { i });
        }
    }

    /// 第 `i` 列的左边在列标上的哪儿（逻辑像素）。
    fn left(&self, r: &Room, i: u64) -> f32 {
        let p = self.plan();
        let at = (p.columns.at(i) * r.k).round();
        ((at - if i < p.frozen.1 { 0.0 } else { r.off.0 }) / r.unit) as f32
    }

    /// 只改看的样子，不动文件。
    fn widen(&mut self, i: u64, width: f64) {
        let xs = self.plans[self.tab].widen(i, width.clamp(WIDTHS.0, WIDTHS.1));
        self.set_wide(self.tab, xs);
    }

    fn set_wide(&mut self, tab: usize, xs: Arc<[f64]>) {
        let mut w = self.wide.lock().unwrap_or_else(PoisonError::into_inner);
        if w.len() <= tab {
            w.resize(tab + 1, None);
        }
        w[tab] = Some(xs);
        self.looks[tab] += 1;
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

    /// 收下后台交回来的；要复制的字取齐了就给出去。
    pub fn take(&mut self, ui: &AppWindow) -> Option<Copied> {
        if self.finding.as_mut().is_some_and(Finding::take) {
            self.land(ui);
        }
        while let Ok(g) = self.rx.try_recv() {
            self.version += 1;
            match g {
                Got::Tile(t, p) => {
                    let image = p.map(Image::from_rgba8);
                    self.tiles.insert(t, (self.version, image));
                }
                Got::Tally(tab, area, t) => self.tally = Some((tab, area, t)),
                Got::Broken(k) => {
                    self.broken = true;
                    if let Key::Tile(t) = k {
                        self.tiles.insert(t, (self.version, None));
                    }
                }
            }
        }
        self.copied.1.try_iter().last()
    }

    /// 摆好四块，把还缺的交给后台。
    pub fn layout(&mut self, ui: &AppWindow) {
        self.clamp(ui);
        let r = self.room(ui);
        let bits = (r.k.to_bits(), self.looks[self.tab]);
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
                && ((t.k, t.look) == shown && shown != bits
                    || near.iter().any(|n| {
                        (n.k, n.look) == (t.k, t.look)
                            && n.x.abs_diff(t.x) <= slack
                            && n.y.abs_diff(t.y) <= slack
                    }))
        });

        // 正显示的倍数和现在的不一样时，拉大缩小先顶着。
        let old = f64::from_bits(shown.0);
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
    fn cover(&self, (k, look): (u64, u32), x: (f64, f64), y: (f64, f64), more: f64) -> Vec<Tile> {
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
                    look,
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

    /// 这片格子在四块里各露出哪一截，从表格的左上角量（逻辑像素）。
    fn seen(&self, r: &Room, panes: &Panes, area: [u64; 4]) -> Vec<Leaf> {
        let p = self.plan();
        let clip = |lines: &Lines, from: u64, to: u64, (at, long): (f64, f64), start: f64| {
            let a = ((lines.at(from) * r.k).round() - at).clamp(0.0, long);
            let b = ((lines.at(to + 1) * r.k).round() - at).clamp(0.0, long);
            (((start + a) / r.unit) as f32, ((b - a) / r.unit) as f32)
        };
        let one = |(i, (x, y)): (usize, &Pane)| {
            // 头两块在右边，第一、第三块在下边。
            let left = r.edge.0 + if i < 2 { r.hold.0 } else { 0.0 };
            let top = r.edge.1 + if i % 2 == 0 { r.hold.1 } else { 0.0 };
            let (x, w) = clip(&p.columns, area[1], area[3], *x, left);
            let (y, h) = clip(&p.rows, area[0], area[2], *y, top);
            (w > 0.0 && h > 0.0).then_some(Leaf {
                x,
                y,
                w,
                h,
                shown: true,
            })
        };
        panes.iter().enumerate().filter_map(one).collect()
    }

    /// 光标正停在找到的那一处。
    fn on_hit(&self) -> bool {
        let stop = self.finding.as_ref().and_then(Finding::stop);
        stop.is_some_and(|(n, c)| {
            let a = self.table.area(self.tab, c.row, c.column);
            self.part(self.tab, c.row) == n && self.stands[self.tab].cursor == (a[0], a[1])
        })
    }

    /// 露着的几格里，找到的在哪儿；光标停着的那处另画，不算。
    fn marks(&self, r: &Room, panes: &Panes) -> Vec<Leaf> {
        let Some(f) = self
            .finding
            .as_ref()
            .filter(|_| self.plan().chart.is_none())
        else {
            return Vec::new();
        };
        let p = self.plan();
        let stop = f.stop().filter(|_| self.on_hit());
        let stop = stop.map(|(n, c)| (n, seek::Hit::at(c)));
        let mut cells = std::collections::BTreeSet::new();
        // 冻结的和没冻结的行各看一遍；左右两块一起算。
        for y in [panes[0].1, panes[1].1] {
            if y.1 <= 0.0 {
                continue;
            }
            let (a, b) = (p.rows.find(y.0 / r.k), p.rows.find((y.0 + y.1) / r.k));
            for n in self.part(self.tab, a)..=self.part(self.tab, b) {
                for c in f.on(n) {
                    if (a..=b).contains(&c.row) && stop != Some((n, seek::Hit::at(c))) {
                        cells.insert(self.table.area(self.tab, c.row, c.column));
                    }
                }
            }
        }
        let seen = cells.into_iter().flat_map(|a| self.seen(r, panes, a));
        seen.collect()
    }

    fn tell(&self, ui: &AppWindow, r: &Room, panes: Panes) {
        let c = ui.global::<Cells>();
        let p = self.plan();
        let px = |v: f64| (v / r.unit) as f32;
        c.set_chart(p.chart.is_some());
        c.set_turned(p.rtl);
        c.set_gutter(px(r.edge.0));
        c.set_strip(px(r.edge.1));
        c.set_hold_w(px(r.hold.0));
        c.set_hold_h(px(r.hold.1));
        c.set_moved_x(r.off.0 > 0.0);
        c.set_moved_y(r.off.1 > 0.0);
        let area = self.area();
        // 筛选留下的行；头一行是标题，不算。
        let sifted = |i: u64| p.sieves.iter().any(|(a, b)| i > *a && i <= *b);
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
                        gap: i > 0 && lines.at(i) <= lines.at(i - 1),
                        sifted: side == 1 && sifted(i),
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
        let spread = |[x0, y0, x1, y1]: [f64; 4], shown: bool| {
            panes
                .iter()
                .map(|(x, y)| {
                    let side = |from: f64, to: f64, (at, long): (f64, f64)| {
                        // 整列选中有几千万像素长，露不出来的就不算了。
                        let a = ((from * r.k).round() - at).clamp(-20.0, long + 20.0);
                        let b = ((to * r.k).round() - at).clamp(-20.0, long + 20.0);
                        (px(a), px(b - a))
                    };
                    let (x, w) = side(x0, x1, *x);
                    let (y, h) = side(y0, y1, *y);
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
        let boxes = |a: [u64; 4], shown: bool| {
            let (x0, x1) = (p.columns.at(a[1]), p.columns.at(a[3] + 1));
            let (y0, y1) = (p.rows.at(a[0]), p.rows.at(a[2] + 1));
            spread([x0, y0, x1, y1], shown)
        };
        let cells = p.chart.is_none();
        sync(&self.found, self.marks(r, &panes));
        c.set_hit(self.on_hit());
        // 批注：鼠标指着的那格，不然是选中的那格。
        let noted = self.over.unwrap_or((spot.area[0], spot.area[1]));
        let note = self.table.note(self.tab, noted).filter(|_| cells);
        let by = note.and_then(|_| {
            let area = self.table.area(self.tab, noted.0, noted.1);
            self.seen(r, &panes, area).into_iter().next()
        });
        c.set_note(note.filter(|_| by.is_some()).unwrap_or_default().into());
        c.set_note_by(by.unwrap_or_default());
        sync(&self.areas, boxes(area, cells && many));
        let label = self.label.as_ref().filter(|_| cells);
        let cursor = label.map(|l| spread(l.1, true));
        sync(
            &self.cursors,
            cursor.unwrap_or_else(|| boxes(spot.area, cells)),
        );
        c.set_spot(
            if label.is_some() {
                t!("文本框").into()
            } else if many {
                format!("{} × {}", area[2] - area[0] + 1, area[3] - area[1] + 1)
            } else {
                spot.name
            }
            .into(),
        );
        let text = label.map(|l| l.0.clone());
        let formula = spot.formula.filter(|_| label.is_none());
        c.set_content(
            text.unwrap_or(if cells { spot.text } else { p.name.clone() })
                .into(),
        );
        c.set_formula(formula.unwrap_or_default().into());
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
        c.set_hint(tf!("第 {row} 行", row = first).into());
        ui.set_zoom(format!("{:.0}%", self.zoom * 100.0).into());
    }

    /// 底下的一句：选了一片就是合计，不然是整张有多大。
    fn note(&self, area: [u64; 4], many: bool) -> String {
        let p = self.plan();
        if p.chart.is_some() {
            return String::new();
        }
        if !many {
            return p.extent();
        }
        match &self.tally {
            Some((tab, a, t)) if (*tab, *a) == (self.tab, area) => {
                let count = tf!("计数 {value}", value = t.filled);
                if t.numbers == 0 {
                    return count;
                }
                let mean = t.sum / t.numbers as f64;
                [
                    tf!("平均 {value}", value = number(mean)),
                    count,
                    tf!("最小 {value}", value = number(t.least)),
                    tf!("最大 {value}", value = number(t.most)),
                    tf!("求和 {value}", value = number(t.sum)),
                ]
                .join("    ")
            }
            _ => t!("正在计算…").into(),
        }
    }

    // --- 走动 ---

    pub fn scroll(&mut self, ui: &AppWindow, dx: f32, dy: f32) -> bool {
        // 从右往左的表，往左才是往后。
        self.shift(ui, if self.plan().rtl { -dx } else { dx }, dy)
    }

    fn shift(&mut self, ui: &AppWindow, dx: f32, dy: f32) -> bool {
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

    /// 手指松开时走得这么快（一秒多少逻辑像素），接着滑一段。
    pub fn fling(&mut self, speed: f32) {
        self.glide.fling(speed);
    }

    pub fn stop(&mut self) {
        self.glide.stop();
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

    /// 从右往左的表：窗口里的横坐标，换成从第一列那一边量的。
    fn turn(&self, r: &Room, x: f32) -> f32 {
        if self.plan().rtl {
            ((r.hold.0 + r.body.0) / r.unit) as f32 - x
        } else {
            x
        }
    }

    /// 窗口里的一点（从左上角那格算起，逻辑像素）是哪一格。
    fn under(&self, ui: &AppWindow, x: f32, y: f32) -> (u64, u64) {
        let r = self.room(ui);
        let p = self.plan();
        let x = self.turn(&r, x);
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
        // 点在文本框上，要看的是它。
        let spot = self.point(ui, x, y);
        let label = self
            .table
            .label(self.tab, spot, self.xs())
            .filter(|_| !more);
        self.label = label.map(|(text, at)| (text.to_owned(), at));
    }

    fn choose(&mut self, at: (u64, u64), more: bool) {
        self.label = None;
        // 点在合并的格子里，就是它的左上角。
        let a = self.table.area(self.tab, at.0, at.1);
        let s = self.here();
        s.cursor = if more { at } else { (a[0], a[1]) };
        if !more {
            s.from = s.cursor;
        }
    }

    /// 按着拖：连着选；拖出边就跟着滚。
    pub fn stretch(&mut self, ui: &AppWindow, x: f32, y: f32) {
        let r = self.room(ui);
        let x = self.turn(&r, x);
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
            self.shift(ui, dx, dy);
        }
        let inside = |v: f32, long: f64| v.clamp(0.0, ((long - 1.0) / r.unit) as f32);
        let at = self.under(
            ui,
            self.turn(&r, inside(x, r.hold.0 + r.body.0)),
            inside(y, r.hold.1 + r.body.1),
        );
        self.choose(at, true);
    }

    /// 方向键：走一格，藏起来的行列跳过。
    pub fn step(&mut self, ui: &AppWindow, dx: i8, dy: i8, more: bool) {
        self.label = None;
        let s = self.stands[self.tab];
        let a = if more {
            [s.cursor.0, s.cursor.1, s.cursor.0, s.cursor.1]
        } else {
            self.table.area(self.tab, s.cursor.0, s.cursor.1)
        };
        let p = self.plan();
        let dx = if p.rtl { -dx } else { dx };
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

    // --- 给屏幕阅读器 ---

    pub fn cursor(&self) -> (u64, u64) {
        self.stands[self.tab].cursor
    }

    pub fn spot(&self, row: u64, column: u64) -> ariadne_read::Spot {
        self.table.spot(self.tab, row, column)
    }

    pub fn note_of(&self, cell: (u64, u64)) -> Option<&str> {
        self.table.note(self.tab, cell)
    }

    /// 正看的这一张：叫什么，有多大，是不是整张一幅图表。
    pub fn sheet(&self) -> (&str, String, bool) {
        let p = self.plan();
        (&p.name, p.extent(), p.chart.is_some())
    }

    /// 点着的文本框里的字。
    pub fn boxed(&self) -> Option<&str> {
        self.label.as_ref().map(|l| l.0.as_str())
    }

    /// 选中的一片从哪格到哪格；只有一格的是 `None`。
    pub fn range(&self) -> Option<[u64; 4]> {
        let a = self.area();
        let one = self.table.area(self.tab, a[0], a[1]);
        (a != one && a[..2] != a[2..]).then_some(a)
    }

    /// 光标所在的列、所在的行叫什么：冻结住的最后一行、最后一列写着的。
    pub fn heads(&self) -> (String, String) {
        let p = self.plan();
        let (row, column) = self.cursor();
        let top = if p.named {
            Some(0)
        } else {
            p.frozen.0.checked_sub(1)
        };
        let side = p.frozen.1.checked_sub(1);
        let of =
            |at: Option<(u64, u64)>| at.map_or_else(String::new, |(r, c)| self.spot(r, c).text);
        (
            of(top.filter(|t| row > *t).map(|t| (t, column))),
            of(side.filter(|s| column > *s).map(|s| (row, s))),
        )
    }

    pub fn choose_cell(&mut self, ui: &AppWindow, at: (u64, u64)) {
        self.choose(at, false);
        self.reveal(ui);
    }

    /// 光标那格的中间在哪儿，先让它露出来；整张图表的没有。
    pub fn beside(&mut self, ui: &AppWindow) -> Option<(f32, f32)> {
        self.reveal(ui);
        let at = self.cursor();
        let rows = self.heard(ui);
        let l = rows.iter().find(|l| l.row == at.0)?;
        let c = l.cells.iter().find(|c| c.area[1] == at.1)?;
        let middle = (
            c.x.0 + (c.x.1 - c.x.0).min(80.0) / 2.0,
            l.y + c.h.min(40.0) / 2.0,
        );
        Some(middle)
    }

    /// 露着的每一格，后面为了好看补上的空格子不算；光标那一格总在里面。
    pub fn heard(&self, ui: &AppWindow) -> Vec<Row> {
        let p = self.plan();
        if p.chart.is_some() {
            return Vec::new();
        }
        let r = self.room(ui);
        // 第 `a` 到第 `b` 行（列）从哪儿到哪儿；冻结住的不跟着滚。
        let span = |lines: &Lines, frozen: u64, edge: f64, off: f64, a: u64, b: u64| {
            let moved = if a < frozen { 0.0 } else { off };
            let at = |i: u64| ((edge + (lines.at(i) * r.k).round() - moved) / r.unit) as f32;
            (at(a), at(b + 1))
        };
        let across = |a, b| {
            let (x0, x1) = span(&p.columns, p.frozen.1, r.edge.0, r.off.0, a, b);
            if p.rtl {
                let whole = ((r.edge.0 + r.hold.0 + r.body.0) / r.unit) as f32;
                (whole - x1, whole - x0)
            } else {
                (x0, x1)
            }
        };
        let down = |a, b| span(&p.rows, p.frozen.0, r.edge.1, r.off.1, a, b);
        // 哪几行（列）露着，藏起来的不算。
        let shown = |lines: &Lines, frozen: u64, hold: f64, body: f64, off: f64| -> Vec<u64> {
            let from = lines.find((hold + off) / r.k + 1e-6).max(frozen);
            let end = off + hold + body;
            let rest = (from..lines.count()).take_while(|i| lines.at(*i) * r.k < end);
            let all = (0..frozen).chain(rest);
            let all = all.filter(|i| lines.at(i + 1) > lines.at(*i));
            all.take(400).collect()
        };
        let mut columns = shown(&p.columns, p.frozen.1, r.hold.0, r.body.0, r.off.0);
        let mut rows = shown(&p.rows, p.frozen.0, r.hold.1, r.body.1, r.off.1);
        columns.retain(|c| *c < p.used.1);
        rows.retain(|r| *r < p.used.0);
        columns.truncate(HEARD.0);
        rows.truncate((HEARD.1 / columns.len().max(1)).max(8));
        let mut had = std::collections::HashSet::new();
        let cell = |a: [u64; 4]| {
            let (top, bottom) = down(a[0], a[2]);
            Cell {
                area: a,
                x: across(a[1], a[3]),
                h: bottom - top,
            }
        };
        let mut out: Vec<Row> = rows
            .into_iter()
            .map(|row| {
                let areas = columns.iter().map(|c| self.table.area(self.tab, row, *c));
                let own: Vec<Cell> = areas
                    .filter(|a| had.insert((a[0], a[1])))
                    .map(&cell)
                    .collect();
                let (y, end) = down(row, row);
                Row {
                    row,
                    y,
                    h: end - y,
                    cells: own,
                }
            })
            .collect();
        let at = self.cursor();
        if had.contains(&at) {
            return out;
        }
        // 滚远了、隔着看不见的几列：把它放进该在的那一行。
        let own = cell(self.table.area(self.tab, at.0, at.1));
        let i = out.partition_point(|r| r.row < at.0);
        if let Some(r) = out.get_mut(i).filter(|r| r.row == at.0) {
            let i = r.cells.partition_point(|c| c.area[1] < at.1);
            r.cells.insert(i, own);
        } else {
            let (y, end) = down(at.0, at.0);
            let new = Row {
                row: at.0,
                y,
                h: end - y,
                cells: vec![own],
            };
            out.insert(i, new);
        }
        out
    }

    /// 光标那一格露出来。
    fn reveal(&mut self, ui: &AppWindow) {
        self.glide.stop();
        let r = self.room(ui);
        let s = self.stands[self.tab];
        let a = self.table.area(self.tab, s.cursor.0, s.cursor.1);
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
        let mut p = at.unwrap_or_default();
        if self.plan().rtl && at.is_some() {
            p.0 = ((r.edge.0 + r.hold.0 + r.body.0) / r.unit) as f32 - p.0;
        }
        let hold = (r.hold.0 / r.unit, r.hold.1 / r.unit);
        let side = |v: f32, edge: f64, hold: f64| (f64::from(v) - edge / r.unit - hold).max(0.0);
        let (px, py) = (side(p.0, r.edge.0, hold.0), side(p.1, r.edge.1, hold.1));
        let off = &mut self.here().off;
        off.0 += px / old - px / new;
        off.1 += py / old - py / new;
        self.clamp(ui);
    }

    /// 同一个文件改过以后重新读的：名字一样的表，还停在原来的地方。
    pub fn take_over(&mut self, ui: &AppWindow, old: &Grid) {
        self.zoom = old.zoom;
        let was = old.table.tabs();
        let mut kept = Vec::new();
        for (i, t) in self.table.tabs().iter().enumerate() {
            if let Some(n) = was.iter().position(|o| o.name == t.name) {
                self.stands[i] = old.stands[n];
                // 拖过的列宽也留着。
                if old.looks[n] > 0 && old.plans[n].columns.count() == t.columns.count() {
                    kept.push((i, n));
                }
                if n == old.tab {
                    self.tab = i;
                }
            }
        }
        for (i, n) in kept {
            if let Lines::Each(xs) = &old.plans[n].columns {
                self.plans[i].columns = old.plans[n].columns.clone();
                self.plans[i].hidden.1 = old.plans[n].hidden.1;
                self.set_wide(i, Arc::clone(xs));
            }
        }
        ui.global::<Side>().set_tab_at(self.tab as i32);
        self.clamp(ui);
    }

    pub fn pick_tab(&mut self, ui: &AppWindow, i: usize) {
        if i < self.table.tabs().len() {
            self.tab = i;
            self.over = None;
            self.label = None;
            self.glide.stop();
            self.shown = (0, 0);
            ui.global::<Side>().set_tab_at(i as i32);
        }
    }

    // --- 链接 ---

    /// 指着的地方点下去去哪儿。
    /// 窗口里的这一点，在整张表的哪儿（点）。
    fn point(&self, ui: &AppWindow, x: f32, y: f32) -> (f64, f64) {
        let r = self.room(ui);
        let x = self.turn(&r, x);
        let side = |v: f32, hold: f64, off: f64| {
            let v = f64::from(v) * r.unit;
            (if v < hold { v } else { v + off }) / r.k
        };
        (side(x, r.hold.0, r.off.0), side(y, r.hold.1, r.off.1))
    }

    pub fn jump(&self, ui: &AppWindow, x: f32, y: f32) -> Option<Jump> {
        let at = self.point(ui, x, y);
        let (row, column) = self.under(ui, x, y);
        let a = self.table.area(self.tab, row, column);
        self.table.jump(self.tab, (a[0], a[1]), at, self.xs())
    }

    /// 跳到自己里面的几格，记着从哪儿来的。
    pub fn go(&mut self, ui: &AppWindow, tab: usize, area: [u64; 4]) {
        self.trail.push((self.tab, self.stands[self.tab]));
        if tab != self.tab {
            self.pick_tab(ui, tab);
        }
        self.label = None;
        let s = self.here();
        (s.from, s.cursor) = ((area[2], area[3]), (area[0], area[1]));
        self.reveal(ui);
    }

    pub fn go_back(&mut self, ui: &AppWindow) -> bool {
        let Some((tab, stand)) = self.trail.pop() else {
            return false;
        };
        self.pick_tab(ui, tab);
        *self.here() = stand;
        true
    }

    /// 鼠标停在哪儿：返回点下去去哪儿。
    pub fn hover(&mut self, ui: &AppWindow, x: f32, y: f32) -> Option<Jump> {
        let (row, column) = self.under(ui, x, y);
        let a = self.table.area(self.tab, row, column);
        let cell = (a[0], a[1]);
        let over = self.table.note(self.tab, cell).map(|_| cell);
        if over != self.over {
            self.over = over;
            self.layout(ui);
        }
        self.jump(ui, x, y)
    }

    /// 哪张表的哪一格，说给人听。
    pub fn called(&self, tab: usize, area: [u64; 4]) -> String {
        let cell = self.table.spot(tab, area[0], area[1]).name;
        match self.table.tabs() {
            [_] => cell,
            tabs => tf!(
                "“{sheet}”的 {cell}",
                sheet = tabs.get(tab).map_or("", |p| &p.name),
                cell
            ),
        }
    }

    /// 指着的格子在不在选中的一片里。
    pub fn holds(&self, ui: &AppWindow, x: f32, y: f32) -> bool {
        let (row, column) = self.under(ui, x, y);
        let a = self.area();
        (a[0]..=a[2]).contains(&row) && (a[1]..=a[3]).contains(&column)
    }

    /// 光标那格写着什么。
    pub fn content(&self) -> String {
        if let Some((text, _)) = &self.label {
            return text.clone();
        }
        let s = self.stands[self.tab];
        self.table.spot(self.tab, s.cursor.0, s.cursor.1).text
    }

    // --- 复制 ---

    /// 整张表里写了东西的都选上；图表没有格子可选，返回 `false`。
    pub fn choose_all(&mut self) -> bool {
        let p = self.plan();
        if p.chart.is_some() {
            return false;
        }
        let end = (p.used.0.saturating_sub(1), p.used.1.saturating_sub(1));
        self.label = None;
        let s = self.here();
        (s.from, s.cursor) = (end, (0, 0));
        true
    }

    /// 选中的格子在后台取成文字；图表没有格子，返回 `false`。
    pub fn copy(&mut self) -> bool {
        if self.plan().chart.is_some() {
            return false;
        }
        if let Some((text, _)) = &self.label {
            let _ = self.copied.0.send(Copied {
                text: Some(text.clone()),
                size: String::new(),
            });
            (self.wake)();
            return true;
        }
        let (tab, area) = (self.tab, self.area());
        self.copying.cancel();
        self.copying = CancelToken::new();
        let (table, cancel) = (Arc::clone(&self.table), self.copying.clone());
        let (tx, wake) = (self.copied.0.clone(), Arc::clone(&self.wake));
        let many = area[0] != area[2] || area[1] != area[3];
        let size = if many {
            tf!(
                "{rows} 行 × {columns} 列",
                rows = area[2] - area[0] + 1,
                columns = area[3] - area[1] + 1
            )
        } else {
            String::new()
        };
        specular_thread::spawn("ariadne-copy", move || {
            let text = table.text(tab, area, &cancel);
            if !cancel.is_cancelled() {
                let _ = tx.send(Copied { text, size });
                wake();
            }
        });
        true
    }

    // --- 查找 ---

    /// 这一行在查找的第几段。
    fn part(&self, tab: usize, row: u64) -> u32 {
        let (a, b) = (self.starts[tab], self.starts[tab + 1]);
        a + ((row / PART) as u32).min((b - a).saturating_sub(1))
    }

    /// 换了要找的字：整个文件一起找，从光标那格往后停。
    pub fn find(&mut self, text: &str, how: How) {
        let same = |f: &Finding<Found>| f.text == text && f.how == how;
        if self.finding.as_ref().is_some_and(same) {
            return;
        }
        let (row, column) = self.stands[self.tab].cursor;
        let from = match self.finding.take() {
            Some(f) => f.resume(),
            None => Spot {
                page: self.part(self.tab, row),
                at: order(row, column),
            },
        };
        let (table, starts) = (Arc::clone(&self.table), Arc::clone(&self.starts));
        let seek = move |part: u32, what: &Needle, cancel: &CancelToken| {
            let tab = starts.partition_point(|s| *s <= part) - 1;
            let row = u64::from(part - starts[tab]) * PART;
            let (hits, letters) = table.find(tab, row..row + PART, what, cancel)?;
            let hits = hits.into_iter();
            let hits = hits.map(|(row, column)| Found { row, column });
            Some((hits.collect(), letters))
        };
        let parts = self.starts.last().copied().unwrap_or(0);
        self.finding = Finding::start(text, how, from, parts, &self.wake, seek);
    }

    pub fn stop_finding(&mut self) {
        self.finding = None;
    }

    /// 去下一处、上一处；返回是不是绕过了头。
    pub fn find_step(&mut self, ui: &AppWindow, forward: bool) -> Option<bool> {
        let round = self.finding.as_mut()?.step(forward)?;
        self.land(ui);
        Some(round)
    }

    pub fn said(&self) -> (String, bool) {
        self.finding
            .as_ref()
            .map_or_else(Default::default, |f| (f.said(), f.now().is_some()))
    }

    /// 光标放到停着的那一处，露出来，不让查找框压着。
    fn land(&mut self, ui: &AppWindow) {
        let Some((part, c)) = self.finding.as_ref().and_then(Finding::stop) else {
            return;
        };
        let c = *c;
        let tab = self.starts.partition_point(|s| *s <= part) - 1;
        if tab != self.tab {
            self.pick_tab(ui, tab);
        }
        self.choose((c.row, c.column), false);
        // 字在文本框里的，框住整个文本框。
        let what = self
            .finding
            .as_ref()
            .and_then(|f| Needle::with(&f.text, f.how));
        let cell = self.table.spot(tab, c.row, c.column).text;
        if let Some(what) = what.filter(|w| !w.within(&cell)) {
            let label = self
                .table
                .labelled(tab, (c.row, c.column), &what, self.xs());
            self.label = label.map(|(text, at)| (text.to_owned(), at));
        }
        let old = self.here().off.1;
        self.reveal(ui);
        let r = self.room(ui);
        // 要滚过去的，放在中间偏上，前后几行都看得见。
        if self.here().off.1 != old {
            let row = self.plan().rows.at(c.row);
            self.here().off.1 = row - (r.hold.1 + r.body.1 * 0.4) / r.k;
            self.clamp(ui);
        }
        let r = self.room(ui);
        let p = self.plan();
        let side = |lines: &Lines, i: u64, off: f64| lines.at(i) * r.k - off;
        let right = if p.rtl {
            r.hold.0 + r.body.0 - side(&p.columns, c.column, r.off.0)
        } else {
            side(&p.columns, c.column + 1, r.off.0) + r.edge.0
        };
        let top = side(&p.rows, c.row, r.off.1) + r.edge.1;
        let over = FIND_BAR.1 * r.unit - top;
        let width = r.edge.0 + r.hold.0 + r.body.0;
        if c.row >= p.frozen.0 && over > 0.0 && right > width - FIND_BAR.0 * r.unit {
            self.here().off.1 -= over / r.k;
            self.clamp(ui);
        }
    }

    #[cfg(feature = "script")]
    pub fn settled(&self) -> bool {
        self.ready && !self.glide.moving() && self.finding.as_ref().is_none_or(|f| !f.busy())
    }

    #[cfg(feature = "script")]
    pub fn describe(&self) -> String {
        let s = self.stands[self.tab];
        format!(
            "表 {}/{} 格 {:?} 滚过 {:.0},{:.0} 小块 {} 找到 {} 块 {}",
            self.tab + 1,
            self.table.tabs().len(),
            s.cursor,
            s.off.0,
            s.off.1,
            self.tiles.len(),
            slint::Model::row_count(&*self.found),
            self.said().0,
        )
    }
}

impl Drop for Grid {
    fn drop(&mut self) {
        self.copying.cancel();
    }
}

fn work(t: &dyn Table, wide: &Wide, k: Key, cancel: &CancelToken) -> Got {
    match k {
        Key::Tile(i) => {
            let k = f64::from_bits(i.k);
            let at = (
                f64::from(i.x) * f64::from(TILE.0) / k,
                f64::from(i.y) * f64::from(TILE.1) / k,
            );
            let own = wide.lock().unwrap_or_else(PoisonError::into_inner);
            let xs = own.get(i.tab).cloned().flatten();
            drop(own);
            let r = t.piece(i.tab, at, k, TILE, xs.as_deref(), cancel);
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
