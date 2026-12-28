//! 一页纸上画的东西，和“一叠纸”怎样变成播放器认识的会话。

use std::sync::{Arc, OnceLock};

use parley::FontData;
use skrifa::bitmap::{BitmapData, BitmapGlyph, Origin};
use skrifa::instance::{LocationRef, NormalizedCoord, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{GlyphId, MetadataProvider};
use specular_core::{CancelToken, Orientation, PixelLayout, Raster, RasterPlane, Source};
use specular_decode::page_text::PageText;
use specular_decode::{
    Alpha, ContentsEntry, DecodeError, DecodeRequest, Format, ImageInfo, PageLabel, Rect as Region,
    Result, Session,
};
use specular_drawpage::kurbo::{Affine, BezPath, Rect, Stroke};
pub use specular_drawpage::{Image, Op, Paint, Rgba};

use crate::office::table::Table;
use crate::shape::Shape;

pub const BLACK: Rgba = [0, 0, 0, 255];
pub const WHITE: Rgba = [255, 255, 255, 255];

/// 同一种字体、大小、颜色的一串字。
#[derive(Clone, Debug)]
pub struct Glyphs {
    pub font: FontData,
    pub size: f32,
    pub coords: Arc<[i16]>,
    pub color: Rgba,
    /// 字体没有斜体时，倾斜的角度（度）。
    pub skew: f32,
    /// 字体没有粗体时，把笔画描粗。
    pub bold: bool,
    /// 字形编号，基线上的位置（点，向下为正）。
    pub at: Vec<(u32, f32, f32)>,
}

#[derive(Clone, Debug)]
pub enum Mark {
    Glyphs(Glyphs),
    Rect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        color: Rgba,
    },
    /// 线条、形状、图片。
    Op(Op),
    /// 一行字说的是什么、每个字在哪，给选字和查找用；不画出来。
    Text(Letters),
}

/// 一行字：每个字和它左右两边的位置，按读的顺序。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Letters {
    pub chars: Vec<(char, f32, f32)>,
    pub top: f32,
    pub bottom: f32,
    /// 这一段在下一行接着写。
    pub wraps: bool,
    pub rtl: bool,
}

impl Mark {
    pub fn shift(&mut self, dx: f32, dy: f32) {
        match self {
            Mark::Glyphs(g) => {
                for p in &mut g.at {
                    p.1 += dx;
                    p.2 += dy;
                }
            }
            Mark::Rect { x, y, .. } => {
                *x += dx;
                *y += dy;
            }
            Mark::Op(op) => {
                specular_drawpage::translate_ops(
                    std::slice::from_mut(op),
                    (f64::from(dx), f64::from(dy)).into(),
                );
            }
            Mark::Text(t) => {
                for c in &mut t.chars {
                    c.1 += dx;
                    c.2 += dx;
                }
                t.top += dy;
                t.bottom += dy;
            }
        }
    }
}

pub fn shifted(
    marks: impl IntoIterator<Item = Mark>,
    dx: f32,
    dy: f32,
) -> impl Iterator<Item = Mark> {
    marks.into_iter().map(move |mut m| {
        m.shift(dx, dy);
        m
    })
}

/// 图片画进 `w` × `h` 的框里。
pub fn picture(image: &Arc<Image>, x: f32, y: f32, w: f32, h: f32) -> Mark {
    let k = (
        f64::from(w) / f64::from(image.width.max(1)),
        f64::from(h) / f64::from(image.height.max(1)),
    );
    Mark::Op(Op::Image {
        image: Arc::clone(image),
        transform: Affine::translate((f64::from(x), f64::from(y)))
            * Affine::scale_non_uniform(k.0, k.1),
        opacity: 1.0,
    })
}

/// 一条直线。
pub fn line(a: (f32, f32), b: (f32, f32), width: f32, dash: &[f64], color: Rgba) -> Mark {
    let mut path = BezPath::new();
    path.move_to((f64::from(a.0), f64::from(a.1)));
    path.line_to((f64::from(b.0), f64::from(b.1)));
    let mut stroke = Stroke::new(f64::from(width));
    if !dash.is_empty() {
        stroke = stroke.with_dashes(0.0, dash.iter().map(|d| d * f64::from(width).max(0.5)));
    }
    Mark::Op(Op::Stroke {
        path,
        stroke,
        paint: Paint::Solid(color),
    })
}

/// 一页：大小（点）、底色和内容。
#[derive(Clone, Debug)]
pub struct Sheet {
    pub size: (f32, f32),
    pub back: Rgba,
    pub marks: Vec<Mark>,
}

impl Sheet {
    pub fn new(size: (f32, f32)) -> Sheet {
        Sheet {
            size,
            back: WHITE,
            marks: Vec::new(),
        }
    }

    /// 页上写了什么。
    fn text(&self) -> PageText {
        let mut out = PageText::default();
        for m in &self.marks {
            if let Mark::Text(t) = m {
                let chars = t.chars.iter().copied();
                out.push_row(t.rtl, t.wraps, (t.top, t.bottom), chars, self.size);
            }
        }
        out
    }

    /// 变成绘图库的一页；字形在这时才取轮廓。
    pub fn finish(self) -> specular_drawpage::Page {
        let mut page =
            specular_drawpage::Page::new("", (f64::from(self.size.0), f64::from(self.size.1)));
        page.background = self.back;
        page.ops = marks_to_ops(self.marks);
        page
    }
}

pub fn marks_to_ops(marks: Vec<Mark>) -> Vec<Op> {
    let mut ops = Vec::with_capacity(marks.len());
    for m in marks {
        match m {
            Mark::Glyphs(g) => outline(&g, &mut ops),
            Mark::Rect { x, y, w, h, color } => {
                let (x, y) = (f64::from(x), f64::from(y));
                let r = Rect::new(x, y, x + f64::from(w), y + f64::from(h));
                ops.push(Op::Fill {
                    path: specular_drawpage::Shape::to_path(&r, 0.1),
                    even_odd: false,
                    paint: Paint::Solid(color),
                });
            }
            Mark::Op(op) => ops.push(op),
            Mark::Text(_) => {}
        }
    }
    ops
}

struct Pen<'a> {
    path: &'a mut BezPath,
    x: f64,
    y: f64,
    /// 斜体：越高越往右。
    slant: f64,
}

impl Pen<'_> {
    fn at(&self, x: f32, y: f32) -> (f64, f64) {
        let (x, y) = (f64::from(x), f64::from(y));
        (self.x + x + y * self.slant, self.y - y)
    }
}

impl OutlinePen for Pen<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.path.move_to(self.at(x, y));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.path.line_to(self.at(x, y));
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        self.path.quad_to(self.at(a, b), self.at(x, y));
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        self.path
            .curve_to(self.at(a, b), self.at(c, d), self.at(x, y));
    }
    fn close(&mut self) {
        self.path.close_path();
    }
}

/// 一次填充里最多的字数：太多时分几次，画局部时可以整段跳过。
const GLYPHS_PER_FILL: usize = 256;

/// 每个字形一条轮廓；没有轮廓的（表情、小图）不算。
pub(crate) fn outlines(g: &Glyphs) -> Vec<BezPath> {
    let Ok(font) = skrifa::FontRef::from_index(g.font.data.data(), g.font.index) else {
        return Vec::new();
    };
    let coords: Vec<NormalizedCoord> = (g.coords.iter())
        .map(|&c| NormalizedCoord::from_bits(c))
        .collect();
    let all = font.outline_glyphs();
    let of = |&(id, x, y): &(u32, f32, f32)| {
        let mut path = BezPath::new();
        let mut pen = Pen {
            path: &mut path,
            x: f64::from(x),
            y: f64::from(y),
            slant: f64::from(g.skew).to_radians().tan(),
        };
        let set = DrawSettings::unhinted(Size::new(g.size), LocationRef::new(&coords));
        all.get(GlyphId::new(id))?.draw(set, &mut pen).ok()?;
        Some(path)
    };
    g.at.iter().filter_map(of).collect()
}

fn outline(g: &Glyphs, ops: &mut Vec<Op>) {
    let Ok(font) = skrifa::FontRef::from_index(g.font.data.data(), g.font.index) else {
        return;
    };
    let outlines = font.outline_glyphs();
    let coords: Vec<NormalizedCoord> = g
        .coords
        .iter()
        .map(|&c| NormalizedCoord::from_bits(c))
        .collect();
    let location = LocationRef::new(&coords);
    let size = Size::new(g.size);
    let slant = f64::from(g.skew).to_radians().tan();
    let color = font.color_glyphs();
    let strikes = font.bitmap_strikes();
    for part in g.at.chunks(GLYPHS_PER_FILL) {
        let mut path = BezPath::new();
        for &(id, x, y) in part {
            let id = GlyphId::new(id);
            if let Some(c) = color.get(id) {
                crate::emoji::paint(
                    &font,
                    &c,
                    location,
                    (f64::from(x), f64::from(y)),
                    g.size,
                    g.color,
                    ops,
                );
                continue;
            }
            if let Some(o) = outlines.get(id) {
                let mut pen = Pen {
                    path: &mut path,
                    x: f64::from(x),
                    y: f64::from(y),
                    slant,
                };
                let _ = o.draw(DrawSettings::unhinted(size, location), &mut pen);
            } else if let Some(op) = strikes
                .glyph_for_size(size, id)
                .and_then(|b| stamp(&b, (x, y), g))
            {
                ops.push(op);
            }
        }
        if path.elements().is_empty() {
            continue;
        }
        if g.bold {
            ops.push(Op::Stroke {
                path: path.clone(),
                stroke: Stroke::new(f64::from(g.size) / 28.0),
                paint: Paint::Solid(g.color),
            });
        }
        ops.push(Op::Fill {
            path,
            even_odd: false,
            paint: Paint::Solid(g.color),
        });
    }
}

/// 只有小图、没有轮廓的字形。
fn stamp(b: &BitmapGlyph, (x, y): (f32, f32), g: &Glyphs) -> Option<Op> {
    let image = match &b.data {
        BitmapData::Png(d) => crate::pixels::decode(d)?,
        BitmapData::Bgra(d) => {
            let rgba = d.chunks_exact(4).flat_map(|p| {
                let a = u32::from(p[3]).max(1);
                let c = |v: u8| (u32::from(v) * 255 / a).min(255) as u8;
                [c(p[2]), c(p[1]), c(p[0]), p[3]]
            });
            Image::from_rgba(b.width, b.height, rgba.collect())?
        }
        BitmapData::Mask(m) => {
            let [r, gr, bl, _] = g.color;
            let rgba = m
                .decode(b.width, b.height)
                .ok()?
                .into_iter()
                .flat_map(|a| [r, gr, bl, a]);
            Image::from_rgba(b.width, b.height, rgba.collect())?
        }
    };
    let k = g.size / b.ppem_y.max(1.0);
    let top = match b.placement_origin {
        Origin::TopLeft => b.inner_bearing_y,
        Origin::BottomLeft => b.inner_bearing_y + image.height as f32,
    };
    let at = Affine::translate((f64::from(x + b.inner_bearing_x * k), f64::from(y - top * k)));
    Some(Op::Image {
        transform: at * Affine::scale(f64::from(k)),
        image: Arc::new(image),
        opacity: 1.0,
    })
}

/// 一份能翻页的文档。页面用到时才排。
pub trait Pages: Send + Sync {
    fn count(&self) -> u32;
    /// 第 `n` 页的大小，点。
    fn size(&self, n: u32) -> (f32, f32);
    fn draw(&self, n: u32, cancel: &CancelToken) -> Result<Sheet>;
    fn contents(&self) -> Vec<ContentsEntry> {
        Vec::new()
    }
    /// 页上有没有能选的字。
    fn has_text(&self) -> bool {
        false
    }
    /// 页上的原文，不用排版就能给的才给：查找时先筛掉没有的页。
    fn raw(&self, _: u32) -> Option<String> {
        None
    }
    /// 一共几行；不按行看的没有。
    fn lines(&self) -> Option<u64> {
        None
    }
    /// 第 `n` 页从上到下各是第几行；折行的一行有好几个。
    fn rows(&self, _n: u32) -> Vec<u64> {
        Vec::new()
    }
    /// 第 `n` 行（从 0 起）在哪一页，占这一页从上到下的哪一截（0 到 1）。
    fn line(&self, _n: u64) -> Option<(u32, f32, f32)> {
        None
    }
    /// 这一页自己的名字，写在页码旁边。
    fn name(&self, _: u32) -> Option<String> {
        None
    }
    /// 不当成一页纸，而是一整幅图（比如断层切片）时的说明；纸张没有。
    fn describe(&self) -> String {
        String::new()
    }
    fn shape(&self) -> Shape {
        Shape::Paper
    }
    /// 坏了、没读全的地方，给用户看的话。
    fn torn(&self) -> Vec<String> {
        Vec::new()
    }
    /// 当一整张表格看。
    fn table(self: Arc<Self>) -> Option<Arc<dyn Table>> {
        None
    }
    /// 用第 `n` 页的字体写一段字：字号和宽度是点。
    fn write(&self, _n: u32, _text: &str, _size: f32, _width: f32) -> Option<Sheet> {
        None
    }
}

struct Shared {
    pages: Arc<dyn Pages>,
    contents: Arc<[ContentsEntry]>,
    source: Arc<Source>,
    format: Format,
}

/// 文档的一页。
pub struct PageSession {
    shared: Arc<Shared>,
    n: u32,
    size: (f32, f32),
    info: ImageInfo,
    drawn: OnceLock<Option<Arc<specular_drawpage::Page>>>,
    text: OnceLock<Arc<PageText>>,
}

/// 解出来的画面长边多少像素：全屏看够清楚，再放大就重画。
const LONG_SIDE: f32 = 2200.0;

pub fn session(
    pages: Arc<dyn Pages>,
    source: Arc<Source>,
    format: Format,
) -> Result<Arc<dyn Session>> {
    if pages.count() == 0 {
        return Err(DecodeError::Malformed("the document has no pages".into()));
    }
    let contents = pages.contents().into();
    let shared = Shared {
        pages,
        contents,
        source,
        format,
    };
    Ok(Arc::new(PageSession::new(Arc::new(shared), 0)))
}

impl PageSession {
    fn new(shared: Arc<Shared>, n: u32) -> PageSession {
        let size = shared.pages.size(n);
        let size = (size.0.max(1.0), size.1.max(1.0));
        let k = LONG_SIDE / size.0.max(size.1);
        let px = |v: f32| ((v * k).round() as u32).max(1);
        let info = ImageInfo {
            format: shared.format,
            width: px(size.0),
            height: px(size.1),
            orientation: Orientation::NORMAL,
            icc_profile: None,
            has_alpha: false,
            bit_depth: 8,
            progressive: false,
            coding: shared.pages.describe(),
            embedded_preview: None,
            fast_regions: true,
            scales: &[1, 2, 4, 8],
        };
        PageSession {
            shared,
            n,
            size,
            info,
            drawn: OnceLock::new(),
            text: OnceLock::new(),
        }
    }

    pub fn torn(&self) -> Vec<String> {
        self.shared.pages.torn()
    }

    pub fn shape(&self) -> Shape {
        self.shared.pages.shape()
    }

    pub fn lines(&self) -> Option<u64> {
        self.shared.pages.lines()
    }

    pub fn rows(&self) -> Vec<u64> {
        self.shared.pages.rows(self.n)
    }

    pub fn line(&self, n: u64) -> Option<(u32, f32, f32)> {
        self.shared.pages.line(n)
    }

    pub fn raw(&self) -> Option<String> {
        self.shared.pages.raw(self.n)
    }

    pub fn table(&self) -> Option<Arc<dyn Table>> {
        Arc::clone(&self.shared.pages).table()
    }

    pub fn write(&self, text: &str, size: f32, width: f32) -> Option<Sheet> {
        self.shared.pages.write(self.n, text, size, width)
    }

    fn page(&self, cancel: &CancelToken) -> Result<Arc<specular_drawpage::Page>> {
        if let Some(p) = self.drawn.get() {
            return p.clone().ok_or(DecodeError::Cancelled);
        }
        let sheet = self.shared.pages.draw(self.n, cancel)?;
        if self.shared.pages.has_text() {
            let _ = self.text.set(Arc::new(sheet.text()));
        }
        let p = Arc::new(sheet.finish());
        let _ = self.drawn.set(Some(Arc::clone(&p)));
        Ok(p)
    }

    /// 任意放大倍数（每点多少像素）下的一块。
    fn render(
        &self,
        k: f64,
        at: (u32, u32),
        size: (u32, u32),
        cancel: &CancelToken,
    ) -> Result<Vec<u8>> {
        let page = self.page(cancel)?;
        let request = specular_drawpage::RenderRequest {
            scale_x: k,
            scale_y: k,
            x: at.0,
            y: at.1,
            width: size.0,
            height: size.1,
        };
        specular_drawpage::render(&page, request, &|| cancel.is_cancelled()).map_err(|e| match e {
            specular_drawpage::RenderError::Cancelled => DecodeError::Cancelled,
            specular_drawpage::RenderError::TooLarge(..) => DecodeError::TooLarge,
            e => DecodeError::Malformed(e.to_string()),
        })
    }
}

pub fn raster(data: Vec<u8>, at: (u32, u32), size: (u32, u32), scale: u32) -> Raster {
    Raster {
        width: size.0,
        height: size.1,
        origin: at,
        scale,
        layout: PixelLayout::Rgba,
        planes: vec![RasterPlane {
            width: size.0,
            height: size.1,
            stride: size.0 as usize * 4,
            data,
            h_div: 1,
            v_div: 1,
        }],
        truncated: false,
    }
}

impl Session for PageSession {
    fn info(&self) -> &ImageInfo {
        &self.info
    }
    fn alpha(&self) -> Option<Alpha> {
        None
    }
    fn source(&self) -> &Arc<Source> {
        &self.shared.source
    }
    fn decode_preview(&self) -> Option<Result<Raster>> {
        None
    }
    fn decode(&self, req: &DecodeRequest, cancel: &CancelToken) -> Result<Raster> {
        let scale = req.scale.clamp(1, 8);
        let (w, h) = (
            self.info.width.div_ceil(scale),
            self.info.height.div_ceil(scale),
        );
        let r = req.region.map_or(Region { x: 0, y: 0, w, h }, |r| {
            let (x, y) = (r.x.min(w), r.y.min(h));
            Region {
                x,
                y,
                w: r.w.min(w - x),
                h: r.h.min(h - y),
            }
        });
        let k = f64::from(w) / f64::from(self.size.0);
        let data = self.render(k, (r.x, r.y), (r.w, r.h), cancel)?;
        Ok(raster(data, (r.x, r.y), (r.w, r.h), scale))
    }
    fn decode_zoomed(&self, zoom: f64, r: Region, cancel: &CancelToken) -> Option<Result<Raster>> {
        let k = f64::from(self.info.width) / f64::from(self.size.0) * zoom;
        let data = self.render(k, (r.x, r.y), (r.w, r.h), cancel);
        Some(data.map(|d| raster(d, (r.x, r.y), (r.w, r.h), 1)))
    }
    fn page_count(&self) -> u32 {
        self.shared.pages.count()
    }
    fn page_index(&self) -> u32 {
        self.n
    }
    fn open_page(&self, page: u32) -> Result<Arc<dyn Session>> {
        if page >= self.page_count() {
            return Err(DecodeError::Unsupported(format!("no page {page}")));
        }
        Ok(Arc::new(PageSession::new(Arc::clone(&self.shared), page)))
    }
    fn page_label(&self) -> Option<PageLabel> {
        let name = self.shared.pages.name(self.n)?;
        Some(PageLabel::Sheet {
            name: name.into(),
            model: false,
        })
    }
    fn contents(&self) -> Option<Arc<[ContentsEntry]>> {
        (!self.shared.contents.is_empty()).then(|| Arc::clone(&self.shared.contents))
    }
    fn page_text(&self, cancel: &CancelToken) -> Option<Result<Arc<PageText>>> {
        if !self.shared.pages.has_text() {
            return None;
        }
        if let Some(t) = self.text.get() {
            return Some(Ok(Arc::clone(t)));
        }
        let sheet = self.shared.pages.draw(self.n, cancel);
        Some(sheet.map(|s| Arc::clone(self.text.get_or_init(|| Arc::new(s.text())))))
    }
    fn page_points(&self) -> Option<(f32, f32)> {
        Some(self.size)
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}
