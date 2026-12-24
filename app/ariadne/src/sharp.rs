//! 放大后仍然清楚：矢量内容（PDF、SVG、图纸、文字页）按屏幕像素重画看得见的那一块。
//!
//! 图纸还能开关图层；关掉以后整张也重画，缩小时看到的才是一样的。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};

use ariadne_read::{Names, Scale};
use slint::{Rgba8Pixel, SharedPixelBuffer};
use specular_core::{CancelToken, Orientation};
use specular_decode::drawing::specular_vector::draw::View;
use specular_decode::drawing::specular_vector::kurbo::Affine;
use specular_decode::drawing::specular_vector::{SheetKind, raster};
use specular_decode::drawing::{DrawingPage, paper_colour};
use specular_decode::{Rect, Session};

use crate::loader::{Levels, halved};
use crate::pixels::{self, Rgba};

/// 整张图纸先画多大（长边像素）：看全图用，放大了再细画。
const WHOLE: f64 = 2048.0;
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
            size: (s.info().width, s.info().height),
            shown: page
                .prepared
                .scene
                .layers
                .iter()
                .map(|l| l.visible())
                .collect(),
            page: page.clone(),
        })
    }

    fn dark(&self) -> bool {
        let sheets = &self.page.prepared.scene.sheets;
        let kind = sheets.get(self.page.sheet).map(|s| s.kind);
        DARK.load(Ordering::Relaxed) && kind == Some(SheetKind::Model)
    }

    /// 有内容的图层。
    pub fn layers(&self) -> Vec<Layer> {
        let all = &self.page.prepared.scene.layers;
        let dark = self.dark();
        all.iter()
            .enumerate()
            .filter(|(_, l)| l.items > 0)
            .map(|(index, l)| Layer {
                index,
                name: match &l.generated {
                    Some(g) => ariadne_read::made(g),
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
        if Arc::ptr_eq(&self.page.prepared, &old.page.prepared) {
            self.shown.clone_from(&old.shown);
        }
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
            lineweights: false,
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
    /// 页面左上角在窗口的 `at`（物理像素）时，看得见的那一块，四边各多画一些，挪动时不露馅。
    pub fn seen(full: (f64, f64), at: (f64, f64), win: (f64, f64), spare: f64) -> Option<Part> {
        let side = |full: f64, at: f64, win: f64| {
            let a = (-at - win * spare).max(0.0).floor();
            let b = (win - at + win * spare).min(full).ceil();
            (b > a).then_some((a as u32, (b - a) as u32))
        };
        let (x, w) = side(full.0, at.0, win.0)?;
        let (y, h) = side(full.1, at.1, win.1)?;
        Some(Part { full, x, y, w, h })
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
            got.detail = draw(&ask, p, &cancel)
                .map(|r| (p, SharedPixelBuffer::clone_from_slice(&r.data, r.w, r.h)));
        }
        if !cancel.is_cancelled() {
            reply(got);
        }
    });
}

fn draw(ask: &Ask, p: Part, cancel: &CancelToken) -> Option<Rgba> {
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
        return Some(s.named(r, k, part, ask.unit));
    }
    let raster = ask.session.decode_zoomed(k, part, cancel)?.ok()?;
    let mut r = pixels::to_rgba(raster, Orientation::NORMAL).ok()?;
    if info.has_alpha {
        paint_back(&mut r.data);
    }
    Some(r)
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
        let seen = Part::seen(full, (-2000.0, -100.0), win, 0.0).unwrap();
        assert_eq!((seen.x, seen.y, seen.w, seen.h), (2000, 100, 1000, 800));
        let drawn = Part::seen(full, (-2000.0, -100.0), win, 0.25).unwrap();
        assert_eq!((drawn.x, drawn.y), (1750, 0));
        assert!(drawn.covers(&seen));
        let moved = Part::seen(full, (-2200.0, -100.0), win, 0.0).unwrap();
        assert!(drawn.covers(&moved));
        let far = Part::seen(full, (-2600.0, -100.0), win, 0.0).unwrap();
        assert!(!drawn.covers(&far));
        assert!(Part::seen(full, (2000.0, 0.0), win, 0.25).is_none());
    }

    #[test]
    fn clear_pixels_become_the_backing() {
        let mut p = vec![0, 0, 0, 0, 10, 20, 30, 255];
        paint_back(&mut p);
        assert_eq!(p, [0xf2, 0xf2, 0xf2, 255, 10, 20, 30, 255]);
    }
}
