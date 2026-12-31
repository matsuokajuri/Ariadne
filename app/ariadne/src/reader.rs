//! 看文档：幻灯片、PDF、书、代码、字体样张。
//!
//! 页面摆在哪儿由 [`Strip`] 算，画面由后台的 [`Press`] 画：先画露着的，再画前后各一两页，
//! 最后是缩略图和其余各页的大小。画好以前先用手边有的（上一次缩放的、缩略图）顶着。

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::Instant;

use ariadne_read::Side;
use ariadne_read::explain;
use slint::{
    ComponentHandle, Image, Model, ModelNotify, ModelRc, ModelTracker, SharedPixelBuffer, VecModel,
};
use specular_anim::Waker;
use specular_core::{CancelToken, Orientation};
use specular_decode::{Rect, Session};

use crate::glide::Glide;
use crate::loader;
use crate::memory::Style;
use crate::numbers::Numbers;
use crate::pixels::{self, Rgba};
use crate::press::Press;
use crate::slots::Slots;
use crate::strip::{Fit, Flow, Frame, Half, Pairs, Placed, Strip};
use crate::tone::{self, Area, Keep, tint};
use crate::words::{News, Texts, Words};
use crate::{AppWindow, Desk, Doc, Fault, Leaf, Thumb};

type Pixels = SharedPixelBuffer<slint::Rgba8Pixel>;

/// 一整页最多画这么多像素；再放大就只画看得见的那一块。
const MOST: f64 = 9e6;
/// 同时开着几页。
const OPEN: usize = 12;
/// 一次量几页的大小。
const CHUNK: u32 = 64;
/// 留着多少张缩略图。
const THUMBS: usize = 240;
/// 缩略图的框（逻辑像素），和 `reader.slint` 里最大的一致。
const THUMB: (f32, f32) = (156.0, 180.0);

const WHOLE: Area = [0.0, 0.0, 1.0, 1.0];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Key {
    Page {
        n: u32,
        w: u32,
        tone: u8,
    },
    Part {
        n: u32,
        part: Part,
        tone: u8,
    },
    Thumb {
        n: u32,
        tone: u8,
    },
    Sizes {
        from: u32,
    },
    /// 这一页的字。
    Text {
        n: u32,
    },
}

/// 一页放大到 `full` 像素宽时，其中的一块。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Part {
    full: u32,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
}

impl Part {
    fn covers(&self, o: &Part) -> bool {
        self.full == o.full
            && self.x <= o.x
            && self.y <= o.y
            && self.x + self.w >= o.x + o.w
            && self.y + self.h >= o.y + o.h
    }
}

enum Got {
    Page {
        n: u32,
        w: u32,
        tone: u8,
        print: Result<Print, String>,
        notes: String,
        /// 文本文件的这一页从上到下各是第几行。
        rows: Vec<u64>,
        /// 文档里有图片解不开。
        lost: bool,
        /// 这一页的画面缺了一截。
        torn: bool,
    },
    Part {
        n: u32,
        part: Part,
        tone: u8,
        pixels: Option<Pixels>,
    },
    Thumb {
        n: u32,
        tone: u8,
        pixels: Option<Pixels>,
    },
    Sizes {
        from: u32,
        sizes: Vec<(f32, f32)>,
    },
    /// 字已经放在 [`Words`] 那儿了。
    Text,
}

struct Print {
    pixels: Pixels,
    /// 已经是存着的全部像素，放大了也不会更清楚。
    whole: bool,
}

struct Have {
    /// 照多宽画的。
    w: u32,
    tone: u8,
    whole: bool,
    version: u64,
    image: Image,
}

/// 后台画画的一方：文档和它最近打开的几页。
struct Studio {
    doc: Arc<dyn Session>,
    texts: Arc<Texts>,
    open: Mutex<VecDeque<(u32, Arc<dyn Session>)>>,
    /// 每页里夜间也照原样的地方。
    keeps: Mutex<HashMap<u32, Arc<Keep>>>,
}

impl Studio {
    fn leaf(&self, n: u32) -> specular_decode::Result<Arc<dyn Session>> {
        let lock = || self.open.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, s)) = lock().iter().find(|(m, _)| *m == n) {
            return Ok(Arc::clone(s));
        }
        let s = loader::leaf(&self.doc, n)?;
        let mut open = lock();
        open.push_back((n, Arc::clone(&s)));
        if open.len() > OPEN {
            open.pop_front();
        }
        Ok(s)
    }

    /// 第 `n` 页换纸色时要绕开的照片；`page` 是已经画好的整页。
    fn keep(
        &self,
        n: u32,
        s: &dyn Session,
        page: Option<&Rgba>,
        cancel: &CancelToken,
    ) -> Arc<Keep> {
        let lock = || self.keeps.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(k) = lock().get(&n) {
            return Arc::clone(k);
        }
        let text = s.page_text(cancel).and_then(Result::ok);
        let pictures = text.map_or(Vec::new(), |t| t.pictures.clone());
        let small = page.is_none().then(|| draw(s, 400, cancel).ok()).flatten();
        let Some(page) = page.or(small.as_ref().map(|s| &s.0)) else {
            return Arc::default();
        };
        let keep = Arc::new(Keep::of(page, &pictures));
        if !cancel.is_cancelled() {
            lock().insert(n, Arc::clone(&keep));
        }
        keep
    }

    fn dye(
        &self,
        r: &mut Rgba,
        tone: u8,
        n: u32,
        s: &dyn Session,
        part: Option<Area>,
        cancel: &CancelToken,
    ) {
        let keep = if tone == 2 {
            self.keep(n, s, part.is_none().then_some(&*r), cancel)
        } else {
            Arc::default()
        };
        tint(r, tone, &keep, part.unwrap_or(WHOLE));
    }

    /// `k` 没做成，中途出错了。
    fn broke(&self, k: Key) -> Option<Got> {
        Some(match k {
            Key::Page { n, w, tone } => Got::Page {
                n,
                w,
                tone,
                print: Err(t!("解码时出错，文件可能已损坏").to_owned()),
                notes: String::new(),
                rows: Vec::new(),
                lost: false,
                torn: false,
            },
            Key::Part { n, part, tone } => Got::Part {
                n,
                part,
                tone,
                pixels: None,
            },
            Key::Thumb { n, tone } => Got::Thumb {
                n,
                tone,
                pixels: None,
            },
            // 量不出大小的，照第一页的样子。
            Key::Sizes { from } => {
                let to = (from + CHUNK).min(self.doc.page_count());
                Got::Sizes {
                    from,
                    sizes: vec![loader::leaf_size(&*self.doc); (to - from) as usize],
                }
            }
            Key::Text { .. } => return None,
        })
    }

    fn work(&self, k: Key, unit: f32, cancel: &CancelToken) -> Option<Got> {
        let hold = |r: Rgba| SharedPixelBuffer::clone_from_slice(&r.data, r.w, r.h);
        Some(match k {
            Key::Page { n, w, tone } => {
                let mut cut = false;
                let print = self.leaf(n).map_err(|e| explain(&e)).and_then(|s| {
                    let (mut r, whole, torn) = draw(&*s, w, cancel)?;
                    cut = torn;
                    self.dye(&mut r, tone, n, &*s, None, cancel);
                    Ok(Print {
                        pixels: hold(r),
                        whole,
                    })
                });
                let leaf = self.leaf(n).ok();
                Got::Page {
                    n,
                    w,
                    tone,
                    print,
                    lost: leaf
                        .as_ref()
                        .is_some_and(|s| ariadne_read::lost_pictures(&**s)),
                    torn: cut,
                    rows: leaf
                        .as_ref()
                        .map(|s| ariadne_read::rows(&**s))
                        .unwrap_or_default(),
                    notes: leaf
                        .and_then(|s| ariadne_read::notes(&*s).map(str::to_owned))
                        .unwrap_or_default(),
                }
            }
            Key::Part { n, part: p, tone } => {
                let Ok(s) = self.leaf(n) else {
                    return self.broke(k);
                };
                let k = f64::from(p.full) / f64::from(s.info().width.max(1));
                let area = Rect {
                    x: p.x,
                    y: p.y,
                    w: p.w,
                    h: p.h,
                };
                let r = s.decode_zoomed(k, area, cancel).and_then(Result::ok);
                Got::Part {
                    n,
                    part: p,
                    tone,
                    pixels: r
                        .and_then(|r| pixels::to_rgba(r, Orientation::NORMAL).ok())
                        .map(|mut r| {
                            flatten(&mut r.data);
                            let tall = k * f64::from(s.info().height.max(1));
                            let of = |v: u32, all: f64| (f64::from(v) / all) as f32;
                            let whole = (f64::from(p.full), tall);
                            let part = [
                                of(p.x, whole.0),
                                of(p.y, whole.1),
                                of(p.x + p.w, whole.0),
                                of(p.y + p.h, whole.1),
                            ];
                            self.dye(&mut r, tone, n, &*s, Some(part), cancel);
                            hold(r)
                        }),
                }
            }
            Key::Thumb { n, tone } => {
                let Ok(s) = self.leaf(n) else {
                    return self.broke(k);
                };
                let (w, h) = loader::leaf_size(&*s);
                let k = (THUMB.0 / w).min(THUMB.1 / h) * unit;
                let r = draw(&*s, ((w * k) as u32).max(1), cancel).ok();
                Got::Thumb {
                    n,
                    tone,
                    pixels: r.map(|(mut r, ..)| {
                        self.dye(&mut r, tone, n, &*s, None, cancel);
                        hold(r)
                    }),
                }
            }
            Key::Sizes { from } => {
                let to = (from + CHUNK).min(self.doc.page_count());
                let mut sizes = Vec::new();
                for n in from..to {
                    if cancel.is_cancelled() {
                        return None;
                    }
                    // 打不开的那页照第一页的样子留空。
                    let s = loader::leaf(&self.doc, n).unwrap_or_else(|_| Arc::clone(&self.doc));
                    sizes.push(loader::leaf_size(&*s));
                }
                Got::Sizes { from, sizes }
            }
            Key::Text { n } => {
                self.texts.read(n, true, cancel)?;
                Got::Text
            }
        })
    }
}

/// 画出 `w` 像素宽的一整页；只有像素的（扫描件）给不小于 `w` 的一级。还有它是不是存着的全部
/// 像素，是不是缺了一截。
fn draw(s: &dyn Session, w: u32, cancel: &CancelToken) -> Result<(Rgba, bool, bool), String> {
    let (r, whole, torn) = drawn(s, w, cancel)?;
    // 一点也没解出来，只剩一片底色。
    if torn && r.data.chunks_exact(4).all(|p| p == &r.data[..4]) {
        return Err(t!("文件不完整或已损坏").to_owned());
    }
    Ok((r, whole, torn))
}

fn drawn(s: &dyn Session, w: u32, cancel: &CancelToken) -> Result<(Rgba, bool, bool), String> {
    let info = s.info();
    let k = f64::from(w) / f64::from(info.width.max(1));
    let h = ((f64::from(info.height) * k).round() as u32).max(1);
    let all = Rect { x: 0, y: 0, w, h };
    if let Some(r) = s.decode_zoomed(k, all, cancel) {
        let r = r.map_err(|e| explain(&e))?;
        let torn = r.truncated;
        let mut r = pixels::to_rgba(r, Orientation::NORMAL)?;
        flatten(&mut r.data);
        return Ok((r, false, torn));
    }
    let (levels, torn) = loader::still(s, cancel)?;
    let at = levels.iter().rposition(|l| l.width() >= w).unwrap_or(0);
    let l = &levels[at];
    let mut r = Rgba {
        w: l.width(),
        h: l.height(),
        data: l.as_bytes().to_vec(),
    };
    if info.has_alpha {
        flatten(&mut r.data);
    }
    Ok((r, at == 0, torn))
}

/// 透明的地方是白纸。
fn flatten(data: &mut [u8]) {
    for p in data.chunks_exact_mut(4) {
        let a = u32::from(p[3]);
        if a < 255 {
            for c in &mut p[..3] {
                *c = ((u32::from(*c) * a + 255 * (255 - a)) / 255) as u8;
            }
            p[3] = 255;
        }
    }
}

/// 缩略图：列表滚到哪儿，才画哪儿的。
struct Thumbs {
    sizes: RefCell<Vec<(f32, f32)>>,
    have: RefCell<HashMap<u32, (u8, Image)>>,
    /// 画不出来的。
    broken: RefCell<HashSet<u32>>,
    /// 隐藏的幻灯片。
    hidden: Vec<u32>,
    /// 最近露过面的，先画最后要的。
    asked: RefCell<VecDeque<u32>>,
    tone: Cell<u8>,
    numbers: Numbers,
    notify: ModelNotify,
    wake: Waker,
}

impl Model for Thumbs {
    type Data = Thumb;

    fn row_count(&self) -> usize {
        self.sizes.borrow().len()
    }

    fn row_data(&self, row: usize) -> Option<Thumb> {
        let (w, h) = *self.sizes.borrow().get(row)?;
        let n = row as u32;
        let have = self.have.borrow();
        let print = have.get(&n);
        if print.is_none_or(|(tone, _)| *tone != self.tone.get()) {
            let mut asked = self.asked.borrow_mut();
            if !asked.contains(&n) {
                asked.push_back(n);
                if asked.len() > 40 {
                    asked.pop_front();
                }
                (self.wake)();
            }
        }
        Some(Thumb {
            print: print.map(|(_, i)| i.clone()).unwrap_or_default(),
            number: self.numbers.called(n).into(),
            name: slint::SharedString::default(),
            broken: self.broken.borrow().contains(&n),
            hidden: self.hidden.contains(&n),
            aspect: w / h.max(1.0),
        })
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.notify
    }
}

pub struct Reader {
    pub strip: Strip,
    pub words: Words,
    pub numbers: Numbers,
    press: Press<Key>,
    rx: mpsc::Receiver<Got>,
    pages: HashMap<u32, Have>,
    parts: HashMap<u32, (Part, u8, u64, Image)>,
    /// 没有更细的可画。
    plain: HashSet<u32>,
    /// 画不出来的页，和为什么。
    pub broken: HashMap<u32, String>,
    faults: Rc<VecModel<Fault>>,
    /// 画过的页上有图片解不开。
    pub lost: bool,
    /// 画过的页有的缺了一截。
    pub torn: bool,
    notes: HashMap<u32, String>,
    /// 文本文件一共几行，近处几页从上到下各是第几行。
    lines: Option<u64>,
    rows: HashMap<u32, Vec<u64>>,
    doc: Arc<dyn Session>,
    /// 还没量过大小的从哪一页起；`None` 是都量过了。
    unmeasured: Option<u32>,
    slots: Slots<u32>,
    details: Slots<u32>,
    thumbs: Rc<Thumbs>,
    tone: u8,
    version: u64,
    glide: Glide,
    /// 露着的都画好了。
    ready: bool,
    /// 露着的几页，字也都取来了。
    lettered: bool,
    /// 没露着、字也先取来的几页：光标要走过去，屏幕阅读器要接着念。
    pub near: Vec<u32>,
    /// 选字时拖出了窗口，纸自己往那边走；记着上一步是什么时候。
    pulled: Option<Instant>,
    /// 点链接、跳到别处以前看的地方，回去用。
    trail: Vec<f64>,
    page: u32,
    /// 翻到这一页以前看的是哪一页。
    pub before: Option<u32>,
}

/// 每一类的默认样子。
pub fn style(desk: Desk, saved: Option<Style>, dark: bool) -> Style {
    let own = match desk {
        Desk::Slides => (1, 1),
        Desk::Book => (2, 1),
        _ => (0, 0),
    };
    let auto = u8::from(dark && matches!(desk, Desk::Book | Desk::Text)) * 2;
    let s = saved.unwrap_or(Style {
        flow: own.0,
        fit: own.1,
        tone: None,
        letters: 1.0,
    });
    Style {
        tone: Some(s.tone.unwrap_or(auto)),
        flow: if desk == Desk::Slides { 1 } else { s.flow },
        ..s
    }
}

/// 内容区四边以外还看得见多少，逻辑像素：左、上、右、下。那里是标题栏、侧栏这些玻璃。
pub fn past(ui: &AppWindow) -> [f32; 4] {
    [
        ui.get_past_left(),
        ui.get_past_top(),
        ui.get_past_right(),
        ui.get_past_bottom(),
    ]
    .map(|v| v.max(0.0))
}

pub fn flow_of(i: u8) -> Flow {
    [Flow::Scroll, Flow::Page, Flow::Spread][usize::from(i.min(2))]
}

fn frame(desk: Desk) -> Frame {
    let paper = Frame {
        gap: 12.0,
        pad: 16.0,
        gutter: 8.0,
        cap: 1.35,
        corner: false,
    };
    match desk {
        Desk::Text => Frame {
            gap: 0.0,
            pad: 8.0,
            corner: true,
            ..paper
        },
        Desk::Book => Frame {
            gap: 0.0,
            pad: 12.0,
            gutter: 0.0,
            ..paper
        },
        Desk::Slides => Frame {
            pad: 24.0,
            cap: 4.0,
            ..paper
        },
        _ => paper,
    }
}

impl Reader {
    pub fn new(
        ui: &AppWindow,
        desk: Desk,
        doc: Arc<dyn Session>,
        size: (f32, f32),
        style: Style,
        place: f64,
        wake: Waker,
    ) -> Reader {
        let pages = doc.page_count().max(1);
        let fit = match (desk, style.fit) {
            // 代码按原来的大小；窗口窄时缩一点，再窄就左右挪着看，字不能小到看不清。
            (Desk::Text, _) => Fit::Free(1.0),
            (_, 1) => Fit::Page,
            _ => Fit::Width,
        };
        let mut sizes = vec![size; pages as usize];
        if desk == Desk::Text && pages > 1 {
            // 代码和日志只有最后一页可能矮一些。
            sizes[pages as usize - 1] =
                loader::leaf(&doc, pages - 1).map_or(size, |s| loader::leaf_size(&*s));
        }
        let (tx, rx) = mpsc::channel();
        let words = Words::new(ui, Arc::clone(&doc), Arc::clone(&wake));
        let studio = Arc::new(Studio {
            doc: Arc::clone(&doc),
            texts: Arc::clone(&words.texts),
            open: Mutex::default(),
            keeps: Mutex::default(),
        });
        let unit = ui.window().scale_factor().max(0.1);
        let ring = Arc::clone(&wake);
        let send = move |g| {
            let _ = tx.send(g);
            ring();
        };
        let (other, say) = (Arc::clone(&studio), send.clone());
        let work = move |k, cancel: &CancelToken| {
            let got = studio.work(k, unit, cancel);
            got.filter(|_| !cancel.is_cancelled()).map(&send);
        };
        let broke = move |k| {
            other.broke(k).map(&say);
        };
        let press = Press::new("ariadne-page", 3, work, broke);
        let mut strip = Strip::new(sizes.clone(), flow_of(style.flow), fit, frame(desk));
        if let Some(b) = ariadne_read::spread(&*doc) {
            let half = |s: &Side| match s {
                Side::Center => Half::Alone,
                // 从右往左的书，右边那页在前。
                s if (*s == Side::Right) == b.leftward => Half::First,
                _ => Half::Second,
            };
            strip.set_pairs(Pairs {
                leftward: b.leftward,
                by_book: b.by_book,
                halves: b.sides.iter().map(|s| s.as_ref().map(half)).collect(),
            });
        }
        strip.resize((ui.get_area_w().max(1.0), ui.get_area_h().max(1.0)), unit);
        if desk == Desk::Text {
            let room = strip.win.0 - 2.0 * strip.frame.pad;
            strip.set_fit(Fit::Free((room / size.0).clamp(0.85, 1.0)));
        }
        strip.set_place(place);
        let tone = style.tone.unwrap_or(0);
        let slots = Slots::default();
        let details = Slots::default();
        let d = ui.global::<Doc>();
        d.set_leaves(slots.leaves());
        d.set_prints(slots.prints());
        d.set_parts(details.leaves());
        d.set_part_prints(details.prints());
        let faults = Rc::new(VecModel::default());
        d.set_faults(ModelRc::from(Rc::clone(&faults)));
        d.set_thumb_aspect(size.1 / size.0.max(1.0));
        let numbers = Numbers::of(&*doc);
        let lines = ariadne_read::lines(&*doc).filter(|_| desk == Desk::Text);
        d.set_by_line(lines.is_some());
        let thumbs = Rc::new(Thumbs {
            sizes: RefCell::new(sizes),
            have: RefCell::default(),
            broken: RefCell::default(),
            hidden: ariadne_read::office::hidden(&*doc).to_vec(),
            asked: RefCell::default(),
            tone: Cell::new(tone),
            numbers: numbers.clone(),
            notify: ModelNotify::default(),
            wake,
        });
        d.set_thumbs(ModelRc::from(Rc::clone(&thumbs)));
        d.set_notes(slint::SharedString::default());
        // 代码、小说每页一样大。
        let same = desk == Desk::Text;
        let mut r = Reader {
            strip,
            words,
            numbers,
            press,
            rx,
            pages: HashMap::new(),
            parts: HashMap::new(),
            plain: HashSet::new(),
            broken: HashMap::new(),
            faults,
            lost: false,
            torn: false,
            notes: HashMap::new(),
            lines,
            rows: HashMap::new(),
            doc: Arc::clone(&doc),
            unmeasured: (!same && pages > 1).then_some(0),
            slots,
            details,
            thumbs,
            tone,
            version: 0,
            glide: Glide::default(),
            ready: false,
            lettered: false,
            near: Vec::new(),
            pulled: None,
            trail: Vec::new(),
            page: u32::MAX,
            before: None,
        };
        r.show_tone(ui);
        r
    }

    /// 放映时从现在这一张往前、往后，跳过隐藏的；没有了是 `None`。
    pub fn next_shown(&self, forward: bool) -> Option<u32> {
        let (here, n) = (self.strip.page(), self.strip.count());
        next_shown(&self.thumbs.hidden, here, n, forward)
    }

    /// 放映的第一张、最后一张。
    pub fn edge_shown(&self, start: bool) -> u32 {
        edge_shown(&self.thumbs.hidden, self.strip.count(), start)
    }

    pub fn has_hidden(&self) -> bool {
        !self.thumbs.hidden.is_empty()
    }

    fn show_tone(&mut self, ui: &AppWindow) {
        let c = |[r, g, b]: [u8; 3]| slint::Color::from_rgb_u8(r, g, b);
        let d = ui.global::<Doc>();
        let (paper, ink) = tone::colours(self.tone).unwrap_or(([255; 3], [0; 3]));
        d.set_paper(c(paper));
        d.set_paper_ink(c(ink));
        d.set_tone(self.tone.into());
    }

    pub fn set_tone(&mut self, ui: &AppWindow, tone: u8) {
        self.tone = tone;
        self.thumbs.tone.set(tone);
        self.show_tone(ui);
        self.thumbs.notify.reset();
        self.layout(ui);
    }

    /// 收下后台画好的；返回正文那边要接着做的事。
    pub fn take(&mut self) -> News {
        while let Ok(g) = self.rx.try_recv() {
            self.version += 1;
            let version = self.version;
            match g {
                Got::Page {
                    n,
                    w,
                    tone,
                    print,
                    notes,
                    rows,
                    lost,
                    torn,
                } => {
                    self.lost |= lost;
                    self.torn |= torn;
                    self.notes.insert(n, notes);
                    self.rows.insert(n, rows);
                    match print {
                        Ok(p) => {
                            self.broken.remove(&n);
                            self.pages.insert(
                                n,
                                Have {
                                    w,
                                    tone,
                                    whole: p.whole,
                                    version,
                                    image: loader::image(p.pixels),
                                },
                            );
                        }
                        Err(why) => {
                            self.broken.insert(n, why);
                        }
                    }
                }
                Got::Part {
                    n,
                    part,
                    tone,
                    pixels,
                } => match pixels {
                    Some(p) => {
                        let image = loader::image(p);
                        self.parts.insert(n, (part, tone, version, image));
                    }
                    None => {
                        self.plain.insert(n);
                    }
                },
                Got::Thumb { n, tone, pixels } => {
                    self.thumbs.asked.borrow_mut().retain(|a| *a != n);
                    let mut have = self.thumbs.have.borrow_mut();
                    if have.len() > THUMBS {
                        // 离得最远的先扔。
                        let far = have.keys().copied().max_by_key(|k| k.abs_diff(n));
                        far.map(|k| have.remove(&k));
                    }
                    if pixels.is_none() {
                        self.thumbs.broken.borrow_mut().insert(n);
                    }
                    let image = pixels.map(loader::image).unwrap_or_default();
                    have.insert(n, (tone, image));
                    drop(have);
                    self.thumbs.notify.row_changed(n as usize);
                }
                Got::Sizes { from, sizes } => {
                    self.strip.measured(from, &sizes);
                    let next = from + sizes.len() as u32;
                    self.unmeasured = (next < self.strip.count()).then_some(next);
                    let mut changed = Vec::new();
                    let mut all = self.thumbs.sizes.borrow_mut();
                    for (n, (old, new)) in all[from as usize..].iter_mut().zip(sizes).enumerate() {
                        if *old != new {
                            *old = new;
                            changed.push(from as usize + n);
                        }
                    }
                    // 界面收到通知当场就来取，先放开。
                    drop(all);
                    for n in changed {
                        self.thumbs.notify.row_changed(n);
                    }
                }
                Got::Text => {}
            }
        }
        let news = self.words.take();
        if let Some((page, area)) = news.go {
            self.strip.reveal(page, area);
        }
        news
    }

    /// 摆好页面，把还缺的交给后台。
    pub fn layout(&mut self, ui: &AppWindow) {
        let unit = ui.window().scale_factor().max(0.1);
        self.strip
            .resize((ui.get_area_w().max(1.0), ui.get_area_h().max(1.0)), unit);
        self.strip.past = past(ui);
        let shown = self.strip.shown();
        self.want(&shown, unit);
        self.show(ui, &shown);
        self.words.show(&shown);
        self.tell(ui, &self.strip.seen());
    }

    /// 一页该画多宽；太大的先画到上限，细处另画。
    fn width_for(&self, n: u32, unit: f32) -> (u32, u32, bool) {
        let (w, h) = self.strip.size(n);
        let (w, h) = (f64::from(w * unit), f64::from(h * unit));
        let full = (w.round() as u32).max(1);
        let k = (MOST / (w * h)).sqrt();
        if k < 1.0 {
            ((w * k) as u32, full, true)
        } else {
            (full, full, false)
        }
    }

    fn done(&self, n: u32, w: u32) -> bool {
        self.broken.contains_key(&n)
            || self
                .pages
                .get(&n)
                .is_some_and(|h| h.tone == self.tone && (h.w == w || h.whole && h.w <= w))
    }

    fn part_of(&self, p: &Placed, full: u32, unit: f32, spare: f32) -> Option<Part> {
        let side = |at: f32, long: f32, win: f32, before: f32, after: f32| {
            let a = (-at - before - win * spare).max(0.0);
            let b = (win + after - at + win * spare).min(long);
            (b > a).then_some(((a * unit).floor() as u32, ((b - a) * unit).ceil() as u32))
        };
        let [left, top, right, bottom] = self.strip.past;
        let (x, w) = side(p.x, p.w, self.strip.win.0, left, right)?;
        let (y, h) = side(p.y, p.h, self.strip.win.1, top, bottom)?;
        Some(Part { full, x, y, w, h })
    }

    fn want(&mut self, seen: &[Placed], unit: f32) {
        let tone = self.tone;
        let mut list = Vec::new();
        self.ready = true;
        for p in seen {
            let (w, full, big) = self.width_for(p.page, unit);
            if !self.done(p.page, w) {
                self.ready = false;
                list.push((true, Key::Page { n: p.page, w, tone }));
            }
            let sharp = big && !self.plain.contains(&p.page);
            let Some(now) = self.part_of(p, full, unit, 0.0).filter(|_| sharp) else {
                continue;
            };
            let have = self.parts.get(&p.page);
            if have.is_none_or(|(have, t, ..)| *t != tone || !have.covers(&now)) {
                self.ready = false;
                if let Some(part) = self.part_of(p, full, unit, 0.25) {
                    list.push((
                        true,
                        Key::Part {
                            n: p.page,
                            part,
                            tone,
                        },
                    ));
                }
            }
        }
        self.lettered = true;
        for p in seen {
            if self.words.texts.got(p.page).is_none() {
                self.lettered = false;
                list.push((false, Key::Text { n: p.page }));
            }
        }
        for n in &self.near {
            if self.words.texts.got(*n).is_none() {
                self.lettered = false;
                list.push((false, Key::Text { n: *n }));
            }
        }
        // 前后各备两页，翻过去就有。
        let (first, last) = match (seen.first(), seen.last()) {
            (Some(a), Some(b)) => (a.page, b.page),
            _ => return,
        };
        let n = self.strip.count();
        let near = [
            last.checked_add(1),
            last.checked_add(2),
            first.checked_sub(1),
            first.checked_sub(2),
        ];
        for p in near.into_iter().flatten().filter(|p| *p < n) {
            let (w, ..) = self.width_for(p, unit);
            if !self.done(p, w) {
                list.push((false, Key::Page { n: p, w, tone }));
            }
        }
        for t in self.thumbs.asked.borrow().iter().rev() {
            list.push((false, Key::Thumb { n: *t, tone }));
        }
        if let Some(from) = self.unmeasured {
            list.push((false, Key::Sizes { from }));
        }
        self.press.want(list);
        // 走远了的放掉。
        let near = first.saturating_sub(4)..=last.saturating_add(4);
        self.pages.retain(|p, _| near.contains(p));
        self.parts.retain(|p, _| near.contains(p));
        self.notes.retain(|p, _| near.contains(p));
        self.rows.retain(|p, _| near.contains(p));
    }

    fn show(&mut self, ui: &AppWindow, seen: &[Placed]) {
        let d = ui.global::<Doc>();
        let leaf = |p: &Placed| Leaf {
            x: p.x,
            y: p.y,
            w: p.w,
            h: p.h,
            shown: true,
        };
        let items: Vec<_> = seen.iter().map(|p| (p.page, leaf(p))).collect();
        let (pages, thumbs, tone) = (&self.pages, self.thumbs.have.borrow(), self.tone);
        self.slots.set(&items, |n| {
            let have = pages.get(&n).filter(|h| h.tone == tone);
            have.map(|h| (h.version, h.image.clone())).or_else(|| {
                // 没画好以前用缩略图顶着，糊一点也比白纸强。
                let (_, i) = thumbs.get(&n).filter(|(t, _)| *t == tone)?;
                Some((u64::MAX, i.clone()))
            })
        });
        let faults: Vec<Fault> = seen
            .iter()
            .filter_map(|p| {
                let why = self.broken.get(&p.page)?;
                Some(Fault {
                    at: leaf(p),
                    why: why.into(),
                })
            })
            .collect();
        if !faults.iter().eq(&self.faults.iter().collect::<Vec<_>>()) {
            self.faults.set_vec(faults);
        }
        let parts = &self.parts;
        let unit = self.strip.unit;
        let items: Vec<_> = seen
            .iter()
            .filter_map(|p| {
                let (part, t, ..) = parts.get(&p.page)?;
                let (_, _, big) = self.width_for(p.page, unit);
                // 放大到别的倍数时跟着变，挪动时跟着走。
                let k = p.w / part.full as f32;
                (big && *t == tone).then(|| {
                    let leaf = Leaf {
                        x: p.x + part.x as f32 * k,
                        y: p.y + part.y as f32 * k,
                        w: part.w as f32 * k,
                        h: part.h as f32 * k,
                        shown: true,
                    };
                    (p.page, leaf)
                })
            })
            .collect();
        self.details.set(&items, |n| {
            parts.get(&n).map(|(_, _, v, i)| (*v, i.clone()))
        });
        d.set_ready(self.ready);
    }

    /// 页码、进度、备注。
    fn tell(&mut self, ui: &AppWindow, seen: &[Placed]) {
        let d = ui.global::<Doc>();
        let n = self.strip.count();
        let page = self.strip.page();
        let (value, portion) = self.strip.bar();
        d.set_value(value);
        d.set_portion(portion);
        let fresh = page != self.page;
        if fresh && self.page < n {
            self.before = Some(self.page);
        }
        self.page = page;
        if fresh {
            if self.lines.is_none() {
                d.set_page_no(self.numbers.called(page).into());
            }
            let real = self.numbers.printed(page).map(|_| page + 1);
            d.set_page_real(real.map(|n| n.to_string()).unwrap_or_default().into());
            d.set_thumb_at(page as i32);
            ui.invoke_reveal_page();
        }
        match self.lines {
            // 文本文件说第几行，不说第几页。
            Some(all) => {
                if let Some(line) = self.top_line(seen) {
                    d.set_page_no((line + 1).to_string().into());
                }
                d.set_pages(all.to_string().into());
            }
            None => d.set_pages(n.to_string().into()),
        }
        d.set_percent(format!("{:.0}%", self.strip.place_end() * 100.0).into());
        // 正看的那页的备注；还没读到时先留着上一页的，画面不跳。
        if let Some(t) = self.notes.get(&page) {
            d.set_notes(t.as_str().into());
        }
        let zoom = seen.first().map_or(1.0, |p| {
            let row = self.strip.zoom_of(p.page);
            if row.is_finite() { row } else { 1.0 }
        });
        ui.set_zoom(format!("{:.0}%", zoom * 100.0).into());
        d.set_paired(!self.strip.alone());
        d.set_flow(match self.strip.flow {
            Flow::Scroll => 0,
            Flow::Page => 1,
            Flow::Spread => 2,
        });
        d.set_fit(match self.strip.fit {
            Fit::Width => 0,
            Fit::Page => 1,
            Fit::Free(_) => 2,
        });
    }

    /// 窗口最上面的是第几行。
    fn top_line(&self, seen: &[Placed]) -> Option<u64> {
        let p = seen.iter().find(|p| p.y + p.h > 1.0)?;
        let rows = self.rows.get(&p.page)?;
        let step = p.h / rows.len().max(1) as f32;
        // 露出不到一半的那行不算。
        let at = ((-p.y).max(0.0) / step + 0.5) as usize;
        rows.get(at.min(rows.len().checked_sub(1)?)).copied()
    }

    /// 文本文件一共几行；不按行看的没有。
    pub fn lines(&self) -> Option<u64> {
        self.lines
    }

    /// 让第 `n` 行（从 0 起）到最上面。
    pub fn go_line(&mut self, n: u64) {
        if let Some((page, top, _)) = ariadne_read::line(&*self.doc, n) {
            self.strip.go_to(page, top);
        }
    }

    pub fn page(&self) -> u32 {
        self.strip.page()
    }

    /// 横着的页，像是要放映的。
    pub fn wide(&self) -> bool {
        let (w, h) = self.strip.sizes[0];
        w > h * 1.15 && self.strip.count() > 1
    }

    pub fn wheel(&mut self, dx: f32, dy: f32, notch: f32) {
        if !self.glide.push(dy, notch) {
            self.strip.scroll(dx, dy);
        }
    }

    /// 滚轮拨过以后走一小步；还没走完返回 `true`。
    pub fn glide(&mut self, now: Instant) -> bool {
        if self.pull(now) {
            return true;
        }
        if !self.glide.moving() {
            return false;
        }
        let d = self.glide.step(now);
        // 到头了。
        if !self.strip.scroll(0.0, d) && d.abs() > 0.05 {
            self.glide.stop();
        }
        true
    }

    pub fn stop(&mut self) {
        self.glide.stop();
    }

    /// 手指松开时走得这么快（一秒多少逻辑像素），接着滑一段。
    pub fn fling(&mut self, speed: f32) {
        self.glide.fling(speed);
    }

    /// 选着字拖出了窗口的上边或下边：纸往那边走，离得越远走得越快。
    fn pull(&mut self, now: Instant) -> bool {
        let far = self.words.beyond(self.strip.win.1);
        if far == 0.0 {
            self.pulled = None;
            return false;
        }
        if let Some(t) = self.pulled.replace(now) {
            let dt = (now - t).as_secs_f32().min(0.1);
            let speed = (far * 12.0).clamp(-2400.0, 2400.0);
            self.strip.scroll(0.0, -speed * dt);
            self.words.extend(&self.strip.seen());
        }
        true
    }

    /// 要跳到别处了：记下此刻看的地方。
    pub fn leave_mark(&mut self) {
        let here = self.strip.place();
        if self.trail.last() != Some(&here) {
            self.trail.push(here);
        }
    }

    /// 窗口里最上面那一行开头的几个字和它的高低，重新排过以后靠它找回原处。
    pub fn first_words(&self) -> Option<(String, f32)> {
        self.words.first(&self.strip.seen())
    }

    /// 同一本书重新排过：停在原来那一行，回去的路也留着。
    /// `near` 是照章节估的页。
    pub fn take_over(&mut self, old: Reader, near: Option<u32>, first: Option<(String, f32)>) {
        self.trail = old.trail;
        let pages = self.strip.count();
        if let Some(n) = near {
            self.strip.go(n);
        }
        let near = near.unwrap_or_else(|| self.page());
        let found = first.and_then(|(t, y)| Some((self.words.locate(&t, near, pages)?, y)));
        if let Some(((page, down), y)) = found {
            match self.strip.flow {
                Flow::Scroll => {
                    self.strip.go_to(page, down);
                    let now = self.strip.seen().into_iter().find(|p| p.page == page);
                    if let Some(p) = now {
                        self.strip.scroll(0.0, y - (p.y + down * p.h));
                    }
                }
                _ => self.strip.go(page),
            }
        }
    }

    /// 回到上一次跳走以前的地方。
    pub fn go_back(&mut self) -> bool {
        let Some(place) = self.trail.pop() else {
            return false;
        };
        self.stop();
        self.strip.set_place(place);
        true
    }

    /// 露着的都画好了，也不在滚了。
    #[cfg(feature = "script")]
    pub fn settled(&self) -> bool {
        self.ready && self.lettered && !self.glide.moving() && !self.words.busy()
    }
}

fn next_shown(hidden: &[u32], here: u32, n: u32, forward: bool) -> Option<u32> {
    let shown = |p: &u32| !hidden.contains(p);
    if forward {
        (here + 1..n).find(shown)
    } else {
        (0..here).rev().find(shown)
    }
}

/// 全都隐藏了就还是头尾。
fn edge_shown(hidden: &[u32], n: u32, start: bool) -> u32 {
    let shown = |p: &u32| !hidden.contains(p);
    if start {
        (0..n).find(shown).unwrap_or(0)
    } else {
        (0..n).rev().find(shown).unwrap_or(n.saturating_sub(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_show_leaves_out_hidden_slides() {
        let hidden = [0, 2, 3, 5];
        assert_eq!(
            (edge_shown(&hidden, 6, true), edge_shown(&hidden, 6, false)),
            (1, 4)
        );
        assert_eq!(next_shown(&hidden, 1, 6, true), Some(4));
        assert_eq!(next_shown(&hidden, 4, 6, false), Some(1));
        assert_eq!(next_shown(&hidden, 4, 6, true), None);
        assert_eq!(next_shown(&hidden, 1, 6, false), None);
        // 从隐藏的那张开始放的。
        assert_eq!(next_shown(&hidden, 2, 6, true), Some(4));
        assert_eq!(
            (edge_shown(&[0, 1], 2, true), edge_shown(&[0, 1], 2, false)),
            (0, 1)
        );
    }

    #[test]
    fn see_through_pages_lie_on_white() {
        let mut d = vec![0, 0, 0, 0, 100, 100, 100, 255];
        flatten(&mut d);
        assert_eq!(d, [255, 255, 255, 255, 100, 100, 100, 255]);
    }

    #[test]
    fn a_part_is_enough_only_at_the_same_zoom() {
        let p = Part {
            full: 5000,
            x: 100,
            y: 100,
            w: 1000,
            h: 1000,
        };
        assert!(p.covers(&Part {
            x: 200,
            w: 900,
            ..p
        }));
        assert!(!p.covers(&Part {
            x: 200,
            w: 901,
            ..p
        }));
        assert!(!p.covers(&Part { full: 5001, ..p }));
    }
}
