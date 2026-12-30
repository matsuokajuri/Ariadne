//! 把时间线画成图：上面是时间，下面一条轨道一行；清单另画一页。

use ariadne_lang::t;
use specular_decode::drawing::specular_vector::kurbo::{Affine, BezPath, Rect, Shape as _};
use specular_decode::drawing::specular_vector::{
    Color, FontSpec, HAlign, Item, Layer, Paragraph, Shape, Sheet, SheetKind, Span, TextBlock,
    VAlign, VectorScene, screen_weight,
};

use super::{Clip, Cut, Kind, What};
use crate::office::csv::rough;

/// 左边写轨道名字的一条有多宽。
const SIDE: f64 = 120.0;
/// 时间刻度有多高。
const RULER: f64 = 26.0;
const GAP: f64 = 4.0;
/// 时间线最窄、最宽画多少。
const WIDE: (f64, f64) = (900.0, 60_000.0);

/// 图层：时间、轨道底色、画面、标题、声音、转场、标记。
const LAYERS: usize = 7;
const TIME: u32 = 0;
const TRACK: u32 = 1;
const VIDEO: u32 = 2;
const TITLE: u32 = 3;
const SOUND: u32 = 4;
const BLEND: u32 = 5;
const MARK: u32 = 6;

/// 写成时间码；不知道每秒几帧就写毫秒。
pub fn clock(s: f64, rate: Option<f64>) -> String {
    let least = |s: u64| (s / 3600, s / 60 % 60, s % 60);
    match rate.filter(|r| (1.0..1000.0).contains(r)) {
        Some(r) => {
            let whole = r.round().max(1.0);
            // 29.97 一类的按整数帧数，不跳号。
            let frames = (s * r).round().max(0.0);
            let (h, m, sec) = least((frames / whole) as u64);
            format!("{h:02}:{m:02}:{sec:02}:{:02}", (frames % whole) as u64)
        }
        None => {
            let ms = (s * 1000.0).round().max(0.0) as u64;
            let (h, m, sec) = least(ms / 1000);
            format!("{h:02}:{m:02}:{sec:02}.{:03}", ms % 1000)
        }
    }
}

/// `s` 在字号 `size` 下大约多宽。
pub fn width(s: &str, size: f64) -> f64 {
    s.chars().map(rough).sum::<f64>() * size
}

/// 放得进 `room` 的前面几个字。
fn fit(s: &str, size: f64, room: f64) -> String {
    if width(s, size) <= room {
        return s.to_owned();
    }
    let mut left = room - size;
    let mut out = String::new();
    for c in s.chars() {
        left -= rough(c) * size;
        if left < 0.0 {
            break;
        }
        out.push(c);
    }
    if !out.is_empty() {
        out.push('…');
    }
    out
}

#[derive(Default)]
pub struct Ink {
    pub items: Vec<Item>,
}

impl Ink {
    fn put(&mut self, layer: u32, color: Color, shape: Shape) {
        self.items.push(Item {
            layer,
            outer: layer,
            color,
            shape,
        });
    }

    fn fill(&mut self, layer: u32, color: Color, r: Rect) {
        // 图纸的纵坐标往上是正的。
        let path = Rect::new(r.x0, -r.y1, r.x1, -r.y0).to_path(0.1);
        self.put(
            layer,
            color,
            Shape::Fill {
                path,
                even_odd: false,
            },
        );
    }

    pub fn line(&mut self, layer: u32, color: Color, dots: &[(f64, f64)]) {
        let mut path = BezPath::new();
        for (i, d) in dots.iter().enumerate() {
            match i {
                0 => path.move_to((d.0, -d.1)),
                _ => path.line_to((d.0, -d.1)),
            }
        }
        self.put(
            layer,
            color,
            Shape::Stroke {
                path,
                weight: screen_weight(1.0),
                dash: None,
            },
        );
    }

    pub fn text(&mut self, layer: u32, s: &str, (x, y): (f64, f64), size: f64, to: HAlign) {
        if s.trim().is_empty() {
            return;
        }
        let span = Span::new(s.replace(['\r', '\n', '\t'], " "), 0, size * 0.72);
        let block = TextBlock {
            transform: Affine::translate((x, -y)),
            halign: to,
            valign: VAlign::Middle,
            wrap: 0.0,
            fit: None,
            line_spacing: 1.0,
            paragraphs: vec![Paragraph {
                spans: vec![span],
                align: None,
            }],
        };
        self.put(layer, Color::Foreground, Shape::Text(Box::new(block)));
    }
}

/// 刻度隔几秒：画出来至少隔开 `room`。
fn step(per: f64, room: f64) -> f64 {
    const NICE: [f64; 16] = [
        0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0, 900.0, 1800.0,
        3600.0,
    ];
    let enough = |s: &f64| s * per >= room;
    NICE.into_iter()
        .find(enough)
        .unwrap_or_else(|| (room / per / 3600.0).ceil() * 3600.0)
}

fn color(kind: Kind, c: &Clip) -> (u32, [u8; 3]) {
    match (c.what, kind) {
        (What::Transition, _) => (BLEND, [236, 160, 64]),
        (What::Title, _) | (_, Kind::Words) => (TITLE, [170, 110, 220]),
        (_, Kind::Sound) => (SOUND, [70, 170, 110]),
        (What::Nested, _) => (VIDEO, [214, 120, 90]),
        _ => (VIDEO, [80, 140, 220]),
    }
}

fn line_page(cut: &Cut) -> Sheet {
    let long = cut.long().max(0.001);
    let mut longs: Vec<f64> = (cut.tracks.iter().flat_map(|t| &t.clips))
        .filter(|c| c.what != What::Transition)
        .map(|c| c.long)
        .collect();
    longs.sort_by(f64::total_cmp);
    // 一半的片段写得下名字。
    let middle = longs.get(longs.len() / 2).copied().unwrap_or(long);
    let per = (110.0 / middle.max(1e-3)).clamp(WIDE.0 / long, (WIDE.1 / long).max(WIDE.0 / long));
    let end = SIDE + long * per;
    let mut ink = Ink::default();
    let high = |k| if k == Kind::Video { 46.0 } else { 34.0 };
    let bottom = RULER + (cut.tracks.iter()).map(|t| high(t.kind) + GAP).sum::<f64>();
    // 时间
    let gap = step(per, 90.0);
    let soft = Color::Rgba(128, 128, 128, 110);
    let mut at = 0.0;
    while at <= long + 1e-6 {
        let x = SIDE + at * per;
        ink.line(TIME, soft, &[(x, RULER - 7.0), (x, bottom)]);
        let said = clock(cut.start + at, cut.rate);
        ink.text(TIME, &said, (x + 3.0, 9.0), 9.0, HAlign::Left);
        at += gap;
    }
    let mut y = RULER;
    for t in &cut.tracks {
        let h = high(t.kind);
        ink.fill(
            TRACK,
            Color::Rgba(128, 128, 128, 34),
            Rect::new(0.0, y, end, y + h),
        );
        let name = fit(&t.name, 11.0, SIDE - 16.0);
        ink.text(TRACK, &name, (8.0, y + h / 2.0), 11.0, HAlign::Left);
        // 转场盖在片段上面。
        let (over, under): (Vec<&Clip>, Vec<&Clip>) =
            (t.clips.iter()).partition(|c| c.what == What::Transition);
        for c in under.into_iter().chain(over.iter().copied()) {
            // 开头被转场盖住的，字往后让。
            let lead = (over.iter())
                .filter(|o| c.what != What::Transition && o.at <= c.at + 1e-6)
                .map(|o| (o.at + o.long - c.at).max(0.0) * per)
                .fold(0.0, f64::max);
            let area = [SIDE + c.at * per, y, c.long * per, h];
            clip(&mut ink, c, (t.kind, t.off), cut, (area, lead));
        }
        y += h + GAP;
    }
    for (at, said) in &cut.marks {
        let x = SIDE + at * per;
        let red = Color::Rgb(226, 74, 74);
        ink.line(MARK, red, &[(x, RULER - 9.0), (x, bottom)]);
        ink.text(MARK, said, (x + 3.0, RULER - 5.0), 8.0, HAlign::Left);
    }
    let mut s = Sheet::new(cut.title.clone(), SheetKind::Layout);
    s.items = ink.items;
    s.extents = Some(Rect::new(-10.0, -bottom - 10.0, end + 10.0, 10.0));
    s
}

fn clip(
    ink: &mut Ink,
    c: &Clip,
    (kind, off): (Kind, bool),
    cut: &Cut,
    ([x, y, w, h], lead): ([f64; 4], f64),
) {
    let (layer, [r, g, b]) = color(kind, c);
    let (r, g, b) = if c.off || off {
        (140, 140, 140)
    } else {
        (r, g, b)
    };
    let area = Rect::new(x, y + 1.0, x + w, y + h - 1.0);
    let across = c.what == What::Transition;
    ink.fill(
        layer,
        Color::Rgba(r, g, b, if across { 150 } else { 105 }),
        area,
    );
    let frame = [
        (area.x0, area.y0),
        (area.x1, area.y0),
        (area.x1, area.y1),
        (area.x0, area.y1),
        (area.x0, area.y0),
    ];
    ink.line(layer, Color::Rgb(r, g, b), &frame);
    if across {
        let slope = [(area.x0, area.y1), (area.x1, area.y0)];
        ink.line(layer, Color::Rgb(r, g, b), &slope);
    }
    let (x, w) = if lead < w * 0.7 {
        (x + lead, w - lead)
    } else {
        (x, w)
    };
    let room = w - 8.0;
    let mut name = match c.what {
        What::Transition if c.name.is_empty() => t!("转场").to_owned(),
        _ => c.name.clone(),
    };
    if (c.speed - 1.0).abs() > 1e-4 {
        name = format!("{name} × {}", crate::facts::trim(c.speed, 2));
    }
    // 太窄的把字写小，放大了再看。
    let size = (room / width(&name, 1.0).max(1.0))
        .max(room / 8.0)
        .min(11.0);
    if room > 0.0 && size > 0.05 {
        let said = fit(&name, size, room);
        ink.text(layer, &said, (x + 4.0, y + h * 0.32), size, HAlign::Left);
    }
    if across {
        return;
    }
    let from = c.from.map(|f| {
        let to = f + c.long * c.speed;
        format!("{} – {}", clock(f, cut.rate), clock(to, cut.rate))
    });
    let size = size.min(8.0);
    if let Some(s) = from.filter(|s| width(s, size) <= room) {
        ink.text(layer, &s, (x + 4.0, y + h * 0.72), size, HAlign::Left);
    }
}

/// 清单：一个片段一行。
fn list_page(cut: &Cut) -> Sheet {
    const HIGH: f64 = 17.0;
    const SIZE: f64 = 10.0;
    let heads = [
        t!("轨道"),
        t!("开始时间"),
        t!("结束时间"),
        t!("时长"),
        t!("名称"),
        t!("素材开始"),
        t!("素材结束"),
        t!("素材文件"),
    ];
    let mut rows: Vec<[String; 8]> = vec![heads.map(str::to_owned)];
    for t in &cut.tracks {
        for c in &t.clips {
            let time = |s| clock(s, cut.rate);
            let used = |f: f64| time(f + c.long * c.speed);
            let name = match c.what {
                What::Transition => ariadne_lang::pair(t!("转场"), &c.name),
                _ => c.name.clone(),
            };
            rows.push([
                t.name.clone(),
                time(cut.start + c.at),
                time(cut.start + c.at + c.long),
                time(c.long),
                name,
                c.from.map(time).unwrap_or_default(),
                c.from.map(used).unwrap_or_default(),
                c.media.clone(),
            ]);
        }
    }
    let mut wide = [0.0f64; 8];
    for r in &rows {
        for (w, s) in wide.iter_mut().zip(r) {
            *w = w.max(width(s, SIZE).min(600.0));
        }
    }
    let mut ink = Ink::default();
    let soft = Color::Rgba(128, 128, 128, 110);
    let all: f64 = wide.iter().filter(|w| **w > 0.0).map(|w| w + 18.0).sum();
    for (i, r) in rows.iter().enumerate() {
        let y = i as f64 * HIGH;
        if i == 0 {
            let head = Rect::new(0.0, 0.0, all, HIGH);
            ink.fill(TRACK, Color::Rgba(128, 128, 128, 60), head);
        }
        let mut x = 8.0;
        for (s, w) in r.iter().zip(wide).filter(|c| c.1 > 0.0) {
            let said = fit(s, SIZE, w + 4.0);
            ink.text(TRACK, &said, (x, y + HIGH / 2.0), SIZE, HAlign::Left);
            x += w + 18.0;
        }
        ink.line(TRACK, soft, &[(0.0, y + HIGH), (all, y + HIGH)]);
    }
    let high = rows.len() as f64 * HIGH;
    let name = ariadne_lang::aside(&cut.title, t!("片段清单"));
    let mut s = Sheet::new(name, SheetKind::Layout);
    s.items = ink.items;
    s.extents = Some(Rect::new(-10.0, -high - 10.0, all + 10.0, 10.0));
    s
}

pub(super) fn scene(what: &str, cuts: &[Cut]) -> VectorScene {
    let mut sheets = Vec::new();
    for (i, c) in cuts.iter().enumerate() {
        let mut c = c.clone();
        if c.title.trim().is_empty() {
            c.title = match cuts.len() {
                1 => t!("时间线").to_owned(),
                _ => ariadne_lang::pair(t!("时间线"), (i + 1).to_string()),
            };
        }
        sheets.push(line_page(&c));
        sheets.push(list_page(&c));
    }
    let names = [
        t!("时间"),
        t!("轨道"),
        t!("视频"),
        t!("标题"),
        t!("音频"),
        t!("转场"),
        t!("标记"),
    ];
    let mut count = [0u64; LAYERS];
    for i in sheets.iter().flat_map(|s: &Sheet| &s.items) {
        count[i.layer as usize] += 1;
    }
    let layers = names.into_iter().zip(count).map(|(name, items)| Layer {
        name: name.to_owned(),
        generated: None,
        color: Color::Foreground,
        linetype: None,
        lineweight: screen_weight(1.0),
        on: true,
        frozen: false,
        plot: true,
        items,
    });
    VectorScene {
        format: what.to_owned(),
        layers: layers.collect(),
        fonts: vec![FontSpec::default()],
        sheets,
        ..VectorScene::default()
    }
}
