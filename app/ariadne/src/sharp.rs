//! 放大后仍然清楚：矢量内容（PDF、SVG、图纸、文字页）按屏幕像素重画看得见的那一块；特大的图片
//! 平时显示的是缩小过的，看得见的那一块用原来的像素。
//!
//! 图纸还能开关图层；关掉以后整张也重画，缩小时看到的才是一样的。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};

use ariadne_read::{Names, Scale};
use slint::{Rgba8Pixel, SharedPixelBuffer};
use specular_core::{CancelToken, Orientation};
use specular_decode::drawing::specular_vector::draw::View;
use specular_decode::drawing::specular_vector::kurbo::{self, Affine};
use specular_decode::drawing::specular_vector::{Chart, SheetKind, raster};
use specular_decode::drawing::{DrawingPage, paper_colour};
use specular_decode::{Rect, Session};

use crate::loader::{Levels, halved};
use crate::pixels::{self, Rgba};
use crate::plan::{self, Word};

/// 整张图纸先画多大（长边像素）：看全图用，放大了再细画。
const WHOLE: f64 = 2048.0;
/// 一张图纸上最多找这么多段字。
const WORDS: usize = 500_000;
/// 纸的边长在这个范围里才当真（毫米）：模型空间按一比一算，一栋楼就有几十米。
const PAPER: std::ops::RangeInclusive<f64> = 20.0..=3000.0;

/// 界面是深色的：图纸也用深底，黄线青线才看得清。印在纸上的那种还是白纸。
static DARK: AtomicBool = AtomicBool::new(true);

pub fn set_dark(on: bool) {
    DARK.store(on, Ordering::Relaxed);
}

type Lazy<T> = LazyLock<T, Box<dyn FnOnce() -> T + Send>>;

/// 一张图纸和它此刻显示的图层。
#[derive(Clone)]
pub struct Sheet {
    page: DrawingPage,
    /// 地图上的名字，画到时才收集。
    names: Arc<Lazy<Option<Names>>>,
    /// 存着的画面有多大，`page.to_stored` 按它算。
    size: (u32, u32),
    shown: Vec<bool>,
    /// 线条照自己的粗细画，不全画成细线；没有哪条线自己定过粗细的是 `None`。
    thick: Option<bool>,
    links: Arc<[Word]>,
}

/// 图纸坐标里的一块 → 画面的几分之几，`to` 换成存着的画面的像素。
fn parted(to: Affine, size: (u32, u32)) -> impl Fn(kurbo::Rect) -> plan::Area {
    let (w, h) = (f64::from(size.0.max(1)), f64::from(size.1.max(1)));
    move |r| {
        let r = to.transform_rect_bbox(r);
        [r.x0 / w, r.y0 / h, r.x1 / w, r.y1 / h]
    }
}

/// 图层菜单里的一行。
pub struct Layer {
    pub index: usize,
    pub name: String,
    pub color: [u8; 3],
    pub shown: bool,
}

impl Sheet {
    pub fn of(s: &Arc<dyn Session>) -> Option<Sheet> {
        let page = s.drawing()?;
        page.sheet()?;
        let session = Arc::clone(s);
        Some(Sheet {
            names: Arc::new(LazyLock::new(Box::new(move || Names::of(&*session)))),
            links: (page.prepared.scene.links_on(page.sheet).into_iter())
                .map(|(at, to)| Word {
                    text: to.to_owned(),
                    area: parted(page.to_stored, (s.info().width, s.info().height))(at),
                })
                .collect(),
            size: (s.info().width, s.info().height),
            shown: page
                .prepared
                .scene
                .layers
                .iter()
                .map(|l| l.visible())
                .collect(),
            thick: (page.sheet()?.has_lineweights())
                .then_some(page.prepared.scene.lineweight_display),
            page: page.clone(),
        })
    }

    fn dark(&self) -> bool {
        let sheets = &self.page.prepared.scene.sheets;
        let kind = sheets.get(self.page.sheet).map(|s| s.kind);
        DARK.load(Ordering::Relaxed) && kind == Some(SheetKind::Model)
    }

    /// 是一张曲线图：图里的坐标变成画面的几分之几。
    pub fn chart(&self) -> Option<(&Chart, Affine)> {
        let c = self.page.sheet()?.chart.as_deref()?;
        let (w, h) = (f64::from(self.size.0), f64::from(self.size.1));
        let part = Affine::scale_non_uniform(1.0 / w.max(1.0), 1.0 / h.max(1.0));
        Some((c, part * self.page.to_stored))
    }

    /// 有好几条线的曲线图，各是什么、什么颜色；关掉的不算。
    pub fn legend(&self) -> Vec<Layer> {
        let own = self.chart().map_or(&[][..], |(c, _)| &c.legend);
        let on = |l: &Layer| l.shown && own.contains(&(l.index as u32));
        self.layers().into_iter().filter(on).collect()
    }

    /// 有内容的图层。
    pub fn layers(&self) -> Vec<Layer> {
        let all = &self.page.prepared.scene.layers;
        let circuit = self.page.prepared.scene.pcb.is_some();
        let dark = self.dark();
        all.iter()
            .enumerate()
            .filter(|(_, l)| l.items > 0)
            .map(|(index, l)| Layer {
                index,
                name: match &l.generated {
                    Some(g) => ariadne_read::made(g),
                    None if self.chart().is_some() => ariadne_read::spectra::axis(l.name.trim()),
                    None if circuit => ariadne_read::circuit::layer(l.name.trim()),
                    None => l.name.trim().to_owned(),
                },
                color: l.color.on(dark, paper_colour(dark)),
                shown: self.shown[index],
            })
            .collect()
    }

    pub fn toggle(&mut self, layer: usize) {
        if let Some(on) = self.shown.get_mut(layer) {
            *on = !*on;
        }
    }

    /// 全都开着就全关掉，不然就全打开。
    pub fn toggle_all(&mut self) {
        let on = !self.layers().iter().all(|l| l.shown);
        self.shown.fill(on);
    }

    /// 同一份图纸的另一张：图层的开关跟过来。
    pub fn like(&mut self, old: &Sheet) {
        let names = |s: &Sheet| -> Vec<String> {
            let all = &s.page.prepared.scene.layers;
            all.iter().map(|l| l.name.clone()).collect()
        };
        // 文件改过以后重新读的，图层还是那几个，也跟过来。
        if Arc::ptr_eq(&self.page.prepared, &old.page.prepared) || names(self) == names(old) {
            self.shown.clone_from(&old.shown);
            self.thick = self.thick.map(|on| old.thick.unwrap_or(on));
        }
    }

    /// 线条照不照自己的粗细画；没得选的是 `None`。
    pub fn thick(&self) -> Option<bool> {
        self.thick
    }

    pub fn toggle_thick(&mut self) {
        self.thick = self.thick.map(|on| !on);
    }

    /// 第 `n` 张上看得见的字和名字，从上往下排。
    pub fn words(&self, n: u32) -> Vec<Word> {
        let n = n as usize;
        let all = &self.page.prepared;
        let mut out = Vec::new();
        if let Some(s) = all.sheets.get(n) {
            let (size, page) = DrawingPage::new(Arc::clone(all), n, 0.0);
            let area = parted(page.to_stored, size);
            let labels = s.labels(&self.shown, WORDS).into_iter();
            out.extend(labels.map(|(text, at)| Word {
                text: text.to_owned(),
                area: area(at),
            }));
        }
        if n == self.page.sheet
            && let Some(names) = &**self.names
        {
            let on = |l: usize| self.shown.get(l).copied().unwrap_or(true);
            let named = names.all().filter(|(_, _, layer)| on(*layer));
            let area = parted(Affine::IDENTITY, self.size);
            out.extend(named.map(|(text, [x0, y0, x1, y1], _)| Word {
                text: text.to_owned(),
                area: area(kurbo::Rect::new(x0, y0, x1, y1)),
            }));
        }
        plan::sorted(out)
    }

    /// 这一张上的链接。
    pub fn links(&self) -> &[Word] {
        &self.links
    }

    /// 印在纸上有多大，逻辑像素；没有“纸”的（地图、芯片）返回 `None`。
    pub fn paper(&self) -> Option<(f32, f32)> {
        let mm = self.page.drawing_scale()?.paper_mm_per_px?;
        let kind = self.page.prepared.scene.sheets.get(self.page.sheet)?.kind;
        let side = |px: u32| f64::from(px) * mm;
        let long = side(self.size.0.max(self.size.1));
        (kind != SheetKind::Model || PAPER.contains(&long)).then(|| {
            let px = |v: u32| (side(v) * 96.0 / 25.4) as f32;
            (px(self.size.0), px(self.size.1))
        })
    }

    /// 画出放大 `k` 倍（相对存着的画面）后的一块；`line` 是最细的线有几个像素宽。
    fn draw(&self, k: f64, part: Rect, line: f64) -> Option<Rgba> {
        let dark = self.dark();
        let view = View {
            transform: Affine::translate((-f64::from(part.x), -f64::from(part.y)))
                * Affine::scale(k)
                * self.page.to_stored,
            size: (part.w, part.h),
            dark,
            background: paper_colour(dark),
            lineweights: self.thick.unwrap_or(false),
            px_per_mm: self.page.paper_scale(k),
            dpi_scale: line,
            layers: &self.shown,
        };
        let (data, _) = raster::render(self.page.sheet()?, &view)?;
        Some(Rgba {
            w: part.w,
            h: part.h,
            data,
        })
    }

    /// 写上名字。
    fn named(&self, r: Rgba, k: f64, part: Rect, unit: f64) -> Rgba {
        let Some(names) = &**self.names else { return r };
        let dark = self.dark();
        let [pr, pg, pb] = paper_colour(dark);
        let ink = if dark { 225 } else { 40 };
        let data = names.write(
            r.data,
            &Scale {
                at: Affine::translate((-f64::from(part.x), -f64::from(part.y))) * Affine::scale(k),
                size: (r.w, r.h),
                unit,
                ink: [ink, ink, ink, 255],
                paper: [pr, pg, pb, 255],
                shown: &self.shown,
            },
        );
        Rgba { data, ..r }
    }

    pub fn whole(&self) -> Option<Levels> {
        let k = WHOLE / f64::from(self.size.0.max(self.size.1));
        let px = |v: u32| ((f64::from(v) * k).round() as u32).max(1);
        let part = Rect {
            x: 0,
            y: 0,
            w: px(self.size.0),
            h: px(self.size.1),
        };
        self.draw(k, part, 1.5).map(halved)
    }
}

/// 要画哪一块。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    /// 整页放大到多宽多高（物理像素）。
    pub full: (f64, f64),
    /// 其中的哪一块。
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl Part {
    /// 页面左上角在窗口的 `at`（物理像素）时，看得见的那一块；左右、上下各多画窗口的几分之几，
    /// 挪动时不露馅。
    pub fn seen(
        full: (f64, f64),
        at: (f64, f64),
        win: (f64, f64),
        spare: (f64, f64),
    ) -> Option<Part> {
        let side = |full: f64, at: f64, win: f64, spare: f64| {
            let a = (-at - win * spare).max(0.0).floor();
            let b = (win - at + win * spare).min(full).ceil();
            (b > a).then_some((a as u32, (b - a) as u32))
        };
        let (x, w) = side(full.0, at.0, win.0, spare.0)?;
        let (y, h) = side(full.1, at.1, win.1, spare.1)?;
        Some(Part { full, x, y, w, h })
    }

    /// 画面顺时针转 `turns` 个直角以前，这一块在哪儿。
    fn before(&self, turns: u8) -> Part {
        // `seen` 给的那一块最多到这儿。
        let (fw, fh) = (self.full.0.ceil() as u32, self.full.1.ceil() as u32);
        let far = |all: u32, a: u32, long: u32| all.saturating_sub(a + long);
        let (x, y) = match turns % 4 {
            0 => return *self,
            1 => (self.y, far(fw, self.x, self.w)),
            2 => (far(fw, self.x, self.w), far(fh, self.y, self.h)),
            _ => (far(fh, self.y, self.h), self.x),
        };
        let across = turns % 2 == 1;
        let swap = |a, b| if across { (b, a) } else { (a, b) };
        let (w, h) = swap(self.w, self.h);
        let full = if across {
            (self.full.1, self.full.0)
        } else {
            self.full
        };
        Part { full, x, y, w, h }
    }

    pub fn covers(&self, o: &Part) -> bool {
        (self.full.0 - o.full.0).abs() < 0.5
            && self.x <= o.x
            && self.y <= o.y
            && self.x + self.w >= o.x + o.w
            && self.y + self.h >= o.y + o.h
    }
}

pub struct Ask {
    pub session: Arc<dyn Session>,
    pub sheet: Option<Sheet>,
    pub part: Option<Part>,
    /// 一个逻辑像素有几个物理像素。
    pub unit: f64,
    /// 图层变了，整张也重画。
    pub whole: bool,
    /// 转过来看的：转了几个直角。`part` 是转过以后的那一块。
    pub turns: u8,
    /// 显示着的是缩小过的图片，原来的像素更多。
    pub reduced: bool,
}

#[derive(Default)]
pub struct Got {
    /// `None` 是这种内容放大了也没有更多细节。
    pub detail: Option<(Part, SharedPixelBuffer<Rgba8Pixel>)>,
    pub whole: Option<Levels>,
}

/// 在后台画，画好了调用 `reply`；中途取消就不调用。
pub fn run(ask: Ask, cancel: CancelToken, reply: impl FnOnce(Got) + Send + 'static) {
    specular_thread::spawn("ariadne-sharp", move || {
        let mut got = Got::default();
        if ask.whole {
            got.whole = ask.sheet.as_ref().and_then(Sheet::whole);
        }
        if let Some(p) = ask.part.filter(|_| !cancel.is_cancelled()) {
            got.detail = draw(&ask, p.before(ask.turns), &cancel).map(|(p, r)| {
                let r = turned(r, ask.turns);
                (
                    // 再转三个直角就是转回去。
                    p.before(4 - ask.turns % 4),
                    SharedPixelBuffer::clone_from_slice(&r.data, r.w, r.h),
                )
            });
        }
        if !cancel.is_cancelled() {
            reply(got);
        }
    });
}

/// 顺时针转 `turns` 个直角。
pub fn turned(r: Rgba, turns: u8) -> Rgba {
    let turns = turns % 4;
    if turns == 0 {
        return r;
    }
    let (w, h) = (r.w as usize, r.h as usize);
    let (nw, nh) = if turns == 2 { (w, h) } else { (h, w) };
    let mut data = vec![0; r.data.len()];
    for (i, p) in r.data.chunks_exact(4).enumerate() {
        let (x, y) = (i % w, i / w);
        let (nx, ny) = match turns {
            1 => (h - 1 - y, x),
            2 => (w - 1 - x, h - 1 - y),
            _ => (y, w - 1 - x),
        };
        let at = (ny * nw + nx) * 4;
        data[at..at + 4].copy_from_slice(p);
    }
    Rgba {
        w: nw as u32,
        h: nh as u32,
        data,
    }
}

/// 画出来的，和它是哪一块。
fn draw(ask: &Ask, p: Part, cancel: &CancelToken) -> Option<(Part, Rgba)> {
    if ask.reduced {
        return original(&*ask.session, p, cancel);
    }
    let info = ask.session.info();
    let k = p.full.0 / f64::from(info.width);
    let part = Rect {
        x: p.x,
        y: p.y,
        w: p.w,
        h: p.h,
    };
    if let Some(s) = &ask.sheet {
        let r = s.draw(k, part, ask.unit)?;
        return Some((p, s.named(r, k, part, ask.unit)));
    }
    let raster = ask.session.decode_zoomed(k, part, cancel)?.ok()?;
    let mut r = pixels::to_rgba(raster, Orientation::NORMAL).ok()?;
    if info.has_alpha {
        paint_back(&mut r.data);
    }
    Some((p, r))
}

/// 图片原来的像素；显示得比原来小，就按解码器的缩小倍数解。
fn original(s: &dyn Session, p: Part, cancel: &CancelToken) -> Option<(Part, Rgba)> {
    let info = s.info();
    let (w, h) = info.display_size();
    let k = p.full.0 / f64::from(w);
    let scale = [8, 4, 2]
        .into_iter()
        .find(|s| k * f64::from(*s) <= 1.001)
        .unwrap_or(1);
    // 这一级的一个像素，显示出来是几个。
    let kx = p.full.0 / f64::from(w.div_ceil(scale));
    let ky = p.full.1 / f64::from(h.div_ceil(scale));
    let span = |a: u32, long: u32, k: f64| {
        let from = (f64::from(a) / k).floor();
        (
            from as u32,
            ((f64::from(a + long) / k).ceil() - from) as u32,
        )
    };
    let ((x, w), (y, h)) = (span(p.x, p.w, kx), span(p.y, p.h, ky));
    let (got, r) = pixels::piece(s, scale, Rect { x, y, w, h }, cancel).ok()??;
    let side = |a: u32, long: u32, k: f64, full: f64| {
        let from = (f64::from(a) * k).round();
        let to = f64::from(a + long) * k;
        // 到了头，和 `seen` 说的头是同一处，不然总差着一个像素。
        let to = if to > full - 0.5 {
            full.ceil()
        } else {
            to.round()
        };
        (from as u32, (to - from) as u32)
    };
    let (x, w) = side(got.x, got.w, kx, p.full.0);
    let (y, h) = side(got.y, got.h, ky, p.full.1);
    let part = Part {
        full: p.full,
        x,
        y,
        w,
        h,
    };
    Some((part, pixels::within_limit(r)))
}

/// 透明的画面垫上底色（和 `app.slint` 里的一样），下面那张模糊的才不会从边缘透出来。
fn paint_back(data: &mut [u8]) {
    const BACK: u32 = 0xf2;
    for p in data.chunks_exact_mut(4) {
        let a = u32::from(p[3]);
        for c in &mut p[..3] {
            *c = ((u32::from(*c) * a + BACK * (255 - a)) / 255) as u8;
        }
        p[3] = 255;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 只画看得见的；挪一点点还在画好的范围里，就不用重画。
    #[test]
    fn asks_only_for_what_is_seen() {
        let full = (10_000.0, 5_000.0);
        let win = (1000.0, 800.0);
        let none = (0.0, 0.0);
        let seen = Part::seen(full, (-2000.0, -100.0), win, none).unwrap();
        assert_eq!((seen.x, seen.y, seen.w, seen.h), (2000, 100, 1000, 800));
        let drawn = Part::seen(full, (-2000.0, -100.0), win, (0.25, 0.25)).unwrap();
        assert_eq!((drawn.x, drawn.y), (1750, 0));
        assert!(drawn.covers(&seen));
        let moved = Part::seen(full, (-2200.0, -100.0), win, none).unwrap();
        assert!(drawn.covers(&moved));
        let far = Part::seen(full, (-2600.0, -100.0), win, none).unwrap();
        assert!(!drawn.covers(&far));
        assert!(Part::seen(full, (2000.0, 0.0), win, (0.25, 0.25)).is_none());
        // 从上往下看的，上下多画一些就好。
        let tall = Part::seen(full, (0.0, -900.0), win, (0.0, 1.0)).unwrap();
        assert_eq!((tall.x, tall.w, tall.y, tall.h), (0, 1000, 100, 2400));
    }

    /// 转过来看时，要的那一块画出来再转过去，正好是同一块。
    #[test]
    fn a_turned_piece_is_the_same_piece() {
        // 每个像素写着自己的位置，5 × 3。
        let whole = |w: u32, h: u32| Rgba {
            w,
            h,
            data: (0..h)
                .flat_map(|y| (0..w).flat_map(move |x| [x as u8, y as u8, 0, 255]))
                .collect(),
        };
        let cut = |r: &Rgba, p: &Part| Rgba {
            w: p.w,
            h: p.h,
            data: (p.y..p.y + p.h)
                .flat_map(|y| (p.x..p.x + p.w).map(move |x| (x, y)))
                .flat_map(|(x, y)| {
                    let i = ((y * r.w + x) * 4) as usize;
                    r.data[i..i + 4].to_vec()
                })
                .collect(),
        };
        for turns in 0..4 {
            let all = turned(whole(5, 3), turns);
            let part = Part {
                full: (all.w.into(), all.h.into()),
                x: 1,
                y: 0,
                w: 2,
                h: 2,
            };
            let own = turned(cut(&whole(5, 3), &part.before(turns)), turns);
            assert_eq!(own.data, cut(&all, &part).data, "{turns}");
        }
    }

    #[test]
    fn clear_pixels_become_the_backing() {
        let mut p = vec![0, 0, 0, 0, 10, 20, 30, 255];
        paint_back(&mut p);
        assert_eq!(p, [0xf2, 0xf2, 0xf2, 255, 10, 20, 30, 255]);
    }
}
