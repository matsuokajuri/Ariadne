//! CMX：Corel 各个软件之间交换图形的格式，CorelDRAW 的矢量图案也用它。
//!
//! 前面有一张目录，写着颜色、画笔、图片和每一页在哪儿；一页是一条条命令，先画的在下面。

use std::collections::HashMap;

use specular_drawpage::kurbo::{Affine, Point, Rect, Vec2};

use super::chunks::Bytes;
use super::paint::{Blend, Color, Dots, Fill, Line, Picture, Raw, Tile};
use super::shapes::{Shape, corner_box, curve, oval};
use super::tree::{Doc, Node, Page, Thing};

/// 一份文件最多多少条命令、跳几回。
const MOST: usize = 4_000_000;
const JUMPS: usize = 4096;
/// 铺满用的小图另外从这儿编号，免得和插图弄混。
const SMALL: u32 = 0x1_0000;

struct Read<'a> {
    b: &'a [u8],
    /// 数的长短：500 是短的，700 是长的，后者每一项前面还有标记。
    v: u16,
    doc: Doc,
    colors: Vec<Color>,
    dashes: Vec<Vec<f64>>,
    /// 线的种类、两头和拐角。
    styles: Vec<(u16, u16, u16)>,
    pens: Vec<f64>,
    /// 轮廓用的线、颜色、画笔、虚线，都是第几个。
    outlines: Vec<[u16; 6]>,
    lines: HashMap<u16, u32>,
    commands: usize,
}

/// 用什么颜色画。
#[derive(Default)]
struct Dress {
    fill: Option<u32>,
    line: Option<u32>,
    alpha: f64,
}

/// `None`：不是，或者读不了。
pub fn read(b: &[u8]) -> Option<Doc> {
    if !b.starts_with(b"RIFF") || !b.get(8..11)?.eq_ignore_ascii_case(b"CMX") {
        return None;
    }
    let head = find(b.get(12..)?, *b"cont")?;
    // 倒着写数的（苹果电脑上做的）没有见过。
    if head.get(48) == Some(&b'4') {
        return None;
    }
    let v = match head.get(52)? {
        b'2' => 500,
        b'4' => 700,
        _ => return None,
    };
    let index = u32::from_le_bytes(head.get(84..88)?.try_into().ok()?) as usize;
    let mut r = Read {
        b,
        v,
        doc: Doc::new(v),
        colors: Vec::new(),
        dashes: Vec::new(),
        styles: Vec::new(),
        pens: Vec::new(),
        outlines: Vec::new(),
        lines: HashMap::new(),
        commands: 0,
    };
    r.doc.backwards = false;
    r.index(index)?;
    let mut doc = r.doc;
    doc.settle();
    (!doc.pages.is_empty()).then_some(doc)
}

/// 一层里的某一块。
fn find(mut b: &[u8], want: [u8; 4]) -> Option<&[u8]> {
    loop {
        while let [0, rest @ ..] = b {
            b = rest;
        }
        let len = u32::from_le_bytes(b.get(4..8)?.try_into().ok()?) as usize;
        let body = b.get(8..)?;
        let (one, rest) = body.split_at(len.min(body.len()));
        if b.starts_with(&want) {
            return Some(one);
        }
        b = rest;
    }
}

/// 带标记的几项，到 255 为止。
fn tags<'a>(r: &mut Bytes<'a>) -> Vec<(u8, Bytes<'a>)> {
    let mut all = Vec::new();
    while let Some(id) = r.u8().filter(|id| *id != 255) {
        let Some(len) = r.u16() else {
            break;
        };
        let len = usize::from(len).saturating_sub(3).min(r.left());
        let Some(b) = r.take(len) else {
            break;
        };
        all.push((id, Bytes::new(b, r.v)));
    }
    all
}

/// 一条记录里的第几项；短的没有标记，就是接着读。
fn part<'a>(r: &mut Bytes<'a>, want: u8) -> Option<Bytes<'a>> {
    if r.short() {
        return Some(r.clone());
    }
    let all = tags(r);
    all.into_iter().find(|t| t.0 == want).map(|t| t.1)
}

fn color(r: &mut Bytes, model: u8) -> Option<Color> {
    let (model, value) = match model {
        1 => (0x19, r.four()?),
        2 | 3 => (model.into(), r.four()?),
        4 => (4, [r.u8()?, r.u8()?, r.u8()?, 0]),
        5 => {
            let (red, green, blue) = (r.u8()?, r.u8()?, r.u8()?);
            (5, [blue, green, red, 0])
        }
        6 | 7 => (model.into(), r.four()?),
        8 | 9 => (model.into(), [r.u8()?, 0, 0, 0]),
        10 => (0xB, [r.u8()?, r.u8()?, r.u8()?, 0]),
        11 | 12 => (0x12, [r.u8()?, r.u8()?, r.u8()?, 0]),
        0xFF => {
            r.skip(4)?;
            (9, [0; 4])
        }
        _ => (9, [0; 4]),
    };
    Some(Color {
        model,
        palette: 0,
        value,
    })
}

fn rect(r: &mut Bytes) -> Option<Rect> {
    Some(Rect::new(r.coord()?, r.coord()?, r.coord()?, r.coord()?).abs())
}

/// 变换；写着“没有”的就是不变。
fn matrix(r: &mut Bytes) -> Option<Affine> {
    if r.u16()? <= 1 {
        return Some(Affine::IDENTITY);
    }
    let mut v = [0.0; 6];
    for v in &mut v {
        *v = r.f64()?;
    }
    let per = if r.short() { 1000.0 } else { 254_000.0 };
    v[4] /= per;
    v[5] /= per;
    Some(Affine::new(v))
}

impl<'a> Read<'a> {
    fn from(&self, at: usize) -> Option<Bytes<'a>> {
        self.b.get(at..).map(|b| Bytes::new(b, self.v))
    }

    fn index(&mut self, at: usize) -> Option<()> {
        let mut r = self.from(at)?;
        if &r.four()? != b"ixmr" {
            return None;
        }
        r.skip(4 + 2 + 2)?;
        let n = r.u16()?;
        let mut pages = Vec::new();
        for _ in 0..n {
            r.skip(2)?;
            let Some(mut t) = self.from(r.u32()? as usize) else {
                continue;
            };
            // 目录里的编号没有公开说明，看那一处自己写着是什么。
            let Some(kind) = t.four() else {
                continue;
            };
            let _ = t.skip(4);
            if &kind == b"ixpg" {
                pages.push(t);
            } else {
                // 一张表读到一半坏了，前面的照样用。
                let _ = self.table(kind, &mut t);
            }
        }
        // 页面用到的颜色都读完了才画。
        for mut t in pages {
            let _ = self.pages(&mut t);
        }
        Some(())
    }

    fn table(&mut self, kind: [u8; 4], r: &mut Bytes<'a>) -> Option<()> {
        let short = r.short();
        let n = r.u16()?;
        match &kind {
            b"rclr" => {
                for _ in 0..n {
                    let one = if short {
                        let model = r.u8()?;
                        r.skip(1)?;
                        color(r, model)
                    } else {
                        let mut model = 0;
                        let mut got = None;
                        for (id, mut t) in tags(r) {
                            match id {
                                1 => model = t.u8()?,
                                2 => got = color(&mut t, model),
                                _ => {}
                            }
                        }
                        got
                    };
                    self.colors.push(one.unwrap_or(Color::BLACK));
                }
            }
            b"rdot" => {
                for _ in 0..n {
                    let mut t = part(r, 1)?;
                    let n = t.u16()?;
                    let all = (0..n)
                        .map(|_| t.u16().map(f64::from))
                        .collect::<Option<_>>();
                    self.dashes.push(all?);
                    if short {
                        r.at = t.at;
                    }
                }
            }
            b"rott" => {
                for _ in 0..n {
                    let mut t = part(r, 1)?;
                    let (kind, ends) = (t.u8()?, t.u8()?);
                    let (cap, join) = (ends & 15, ends >> 4);
                    self.styles.push((kind.into(), cap.into(), join.into()));
                    if short {
                        r.at = t.at;
                    }
                }
            }
            b"rotl" => {
                for _ in 0..n {
                    let mut t = part(r, 1)?;
                    let mut all = [0; 6];
                    for v in &mut all {
                        *v = t.u16()?;
                    }
                    self.outlines.push(all);
                    if short {
                        r.at = t.at;
                    }
                }
            }
            b"rpen" => {
                for _ in 0..n {
                    let mut t = part(r, 1)?;
                    let wide = t.coord()?;
                    self.pens.push(wide);
                    if short {
                        t.skip(2 + 2 + 2)?;
                        matrix(&mut t)?;
                        r.at = t.at;
                    }
                }
            }
            b"ixtl" => {
                let size = if short {
                    4
                } else {
                    usize::from(r.u16()?).max(4)
                };
                let kind = r.u16()?;
                for i in 1..=u32::from(n) {
                    let at = r.u32()? as usize;
                    r.skip(size - 4)?;
                    if kind == 5 {
                        self.picture(at, SMALL + i);
                    }
                }
            }
            b"ixef" => {
                for i in 1..=u32::from(n) {
                    let size = if short {
                        6
                    } else {
                        usize::from(r.u16()?).max(6)
                    };
                    let (at, kind) = (r.u32()? as usize, r.u16()?);
                    r.skip(size - 6)?;
                    if kind == 0x11 {
                        self.picture(at, i);
                    }
                }
            }
            _ => {}
        }
        Some(())
    }

    /// 写在 `at` 的一张图片。
    fn picture(&mut self, at: usize, id: u32) -> Option<()> {
        let mut r = self.from(at)?;
        if &r.four()? != b"LIST" {
            return None;
        }
        let len = r.u32()? as usize;
        let b = r.take(len.min(r.left()))?.strip_prefix(b"imag")?;
        let info = find(b, *b"info")?;
        let mut info = Bytes::new(info, self.v);
        let kind = part(&mut info, 1)?.u16()?;
        let mut data = Bytes::new(find(b, *b"data")?, self.v);
        if !data.short() && kind == 0x10 {
            // 只有这一处，标记后面的长度是四个字节。
            data.skip(1 + 4)?;
        }
        let start = data.at;
        match data.take(2)? {
            b"BM" => {
                let size = data.u32()? as usize;
                data.skip(8)?;
                let rest = data.take(size.saturating_sub(14).min(data.left()))?;
                if let Some(d) = Dots::read(&mut Bytes::new(rest, self.v)) {
                    self.doc.dots.insert(id, d);
                } else {
                    let whole = data.b.get(start..data.at)?.to_vec();
                    self.doc.pictures.insert(id, Picture::File(whole));
                }
            }
            b"RI" => {
                data.skip(12)?;
                let raw = Raw::read(&mut data)?;
                self.doc.pictures.insert(id, Picture::Raw(raw));
            }
            _ => {}
        }
        Some(())
    }

    fn pages(&mut self, r: &mut Bytes<'a>) -> Option<()> {
        for _ in 0..r.u16()? {
            let size = if r.short() {
                16
            } else {
                usize::from(r.u16()?).max(16)
            };
            let at = r.u32()? as usize;
            r.skip(size - 4)?;
            let mut p = self.from(at)?;
            if &p.four()? != b"page" {
                continue;
            }
            let len = p.u32()? as usize;
            let mut page = Page {
                size: Rect::new(0.0, 0.0, 8.5, 11.0),
                body: Vec::new(),
            };
            let end = (at + 8).saturating_add(len).min(self.b.len());
            let _ = self.commands(at + 8, end, &mut page);
            self.doc.pages.push(page);
        }
        Some(())
    }

    fn commands(&mut self, mut at: usize, end: usize, page: &mut Page) -> Option<()> {
        let mut jumps = 0;
        while at < end {
            self.commands += 1;
            if self.commands > MOST {
                return None;
            }
            let mut r = self.from(at)?;
            let mut size = i32::from(r.i16()?);
            if size < 0 {
                size = r.i32()?;
            }
            let code = r.i16()?.unsigned_abs();
            let size = usize::try_from(size).ok()?.max(r.at);
            let len = (size - r.at).min(r.left());
            let mut body = Bytes::new(r.take(len)?, self.v);
            at += size;
            match code {
                9 => {
                    let mut t = part(&mut body, 1)?;
                    t.skip(2 + 4)?;
                    let size = rect(&mut t)?;
                    if size.width() > 0.01 && size.height() > 0.01 {
                        page.size = size;
                    }
                }
                10 => return Some(()),
                66..=69 => {
                    let thing = self.thing(code, &mut body);
                    match thing {
                        Some(t) => page.body.push(Node::Thing(Box::new(t))),
                        None => self.doc.missing.others += 1,
                    }
                }
                // 文字；字形不在文件里，写法也没有公开。
                65 | 70 | 72 => self.doc.missing.words += 1,
                111 => {
                    jumps += 1;
                    if jumps > JUMPS {
                        return None;
                    }
                    at = part(&mut body, 1)?.u32()? as usize;
                }
                _ => {}
            }
        }
        Some(())
    }

    fn thing(&mut self, code: u16, r: &mut Bytes) -> Option<Thing> {
        let short = r.short();
        // 长的：第一项是颜色，第二项是形状。
        let (dress, mut r) = if short {
            (self.dress(r)?, r.clone())
        } else {
            let mut dress = Dress {
                alpha: 1.0,
                ..Dress::default()
            };
            let mut shape = None;
            for (id, mut t) in tags(r) {
                match id {
                    1 => dress = self.dress(&mut t)?,
                    2 => shape = Some(t),
                    _ => {}
                }
            }
            (dress, shape?)
        };
        let r = &mut r;
        let mut place = Affine::IDENTITY;
        let shape = match code {
            67 => {
                let n = usize::from(r.u16()?);
                let mut dots = Vec::with_capacity(n);
                for _ in 0..n {
                    dots.push([r.coord()?, r.coord()?]);
                }
                Shape::Path(curve(&dots, r.take(n)?))
            }
            66 => {
                let c = Vec2::new(r.coord()?, r.coord()?);
                let (w, h) = (r.coord()?.abs(), r.coord()?.abs());
                let (from, to, turn) = (r.angle()?, r.angle()?, r.angle()?);
                let pie = r.u8()? != 0;
                place = Affine::translate(c) * Affine::rotate(turn) * Affine::FLIP_Y;
                let oval = oval(Point::ORIGIN, w / 2.0, h / 2.0, from, to, pie);
                Shape::Path(oval)
            }
            68 => {
                let c = Vec2::new(r.coord()?, r.coord()?);
                let (w, h) = (r.coord()?.abs(), r.coord()?.abs());
                let (radius, turn) = (r.coord()?.abs(), r.angle()?);
                place = Affine::translate(c)
                    * Affine::rotate(turn)
                    * Affine::translate((-w / 2.0, -h / 2.0));
                Shape::Path(corner_box([w, h], [([radius; 2], 0); 4]))
            }
            _ => {
                let at = rect(r)?;
                rect(r)?;
                place = matrix(r)?;
                r.u16()?;
                let id = u32::from(r.u16()?);
                let known = self.doc.pictures.contains_key(&id);
                Shape::Picture(if known { id } else { SMALL + id }, at, None)
            }
        };
        Some(Thing {
            id: 0,
            shape,
            fill: dress.fill,
            line: dress.line,
            style: 0,
            place,
            alpha: dress.alpha,
        })
    }

    /// 用什么填、用什么描、多透明。
    fn dress(&mut self, r: &mut Bytes) -> Option<Dress> {
        let mut d = Dress {
            alpha: 1.0,
            ..Dress::default()
        };
        let mask = r.u8()?;
        let short = r.short();
        if mask & 1 != 0 {
            let fill = if short {
                Some(self.fill(r)?)
            } else {
                part(r, 1).and_then(|mut t| self.fill(&mut t))
            };
            d.fill = fill.map(|f| self.doc.own_fill(f));
        }
        if mask & 2 != 0 {
            let id = if short {
                r.u16()
            } else {
                part(r, 1).and_then(|mut t| t.u16())
            };
            d.line = id.and_then(|id| self.line(id));
        }
        if mask & 4 != 0 {
            let mut t = if short { r.clone() } else { part(r, 1)? };
            // 透明的一种：不问方法就是整块一样透明。
            match t.u8()? {
                1 => {
                    let (how, rate) = (t.u8()?, t.u16()?);
                    if how == 0 {
                        d.alpha = (f64::from(rate) / 1000.0).clamp(0.0, 1.0);
                    }
                    t.skip(4)?;
                }
                2 | 3 => t.skip(4)?,
                4 => t.skip(1 + 2 + 1 + 2 + 2)?,
                _ if short => return None,
                _ => {}
            }
            if short {
                r.at = t.at;
            }
        }
        (!short || mask & 0x18 == 0).then_some(d)
    }

    fn color(&self, n: u16) -> Color {
        let i = usize::from(n).wrapping_sub(1);
        self.colors.get(i).copied().unwrap_or(Color::BLACK)
    }

    fn line(&mut self, id: u16) -> Option<u32> {
        if let Some(known) = self.lines.get(&id) {
            return Some(*known);
        }
        fn at<T>(all: &[T], n: u16) -> Option<&T> {
            all.get(usize::from(n).checked_sub(1)?)
        }
        let [style, _, color, _, pen, dash] = *at(&self.outlines, id)?;
        let (kind, cap, join) = at(&self.styles, style).copied().unwrap_or((2, 0, 0));
        let line = Line {
            kind,
            cap,
            join,
            width: at(&self.pens, pen).copied().unwrap_or(0.0),
            stretch: 1.0,
            color: self.color(color),
            dashes: at(&self.dashes, dash).cloned().unwrap_or_default(),
            arrows: [0; 2],
        };
        let own = self.doc.own_line(line);
        self.lines.insert(id, own);
        Some(own)
    }

    fn fill(&mut self, r: &mut Bytes) -> Option<Fill> {
        let short = r.short();
        Some(match r.u16()? {
            1 => {
                let mut t = part(r, 1)?;
                let c = self.color(t.u16()?);
                t.skip(2)?;
                if short {
                    r.at = t.at;
                }
                Fill::Solid(c)
            }
            2 => Fill::Blend(self.blend(r)?),
            6 if short => {
                r.skip(4)?;
                let n = usize::from(r.u16()?);
                r.skip(n * 2)?;
                let n = usize::from(r.u16()?);
                r.skip(n)?;
                Fill::None
            }
            7 | 8 => {
                let mut t = part(r, 1)?;
                let (id, tile) = tiled(&mut t)?;
                if !short {
                    t.skip(1)?;
                }
                let (ink, paper) = (self.color(t.u16()?), self.color(t.u16()?));
                t.skip(2)?;
                if short {
                    r.at = t.at;
                }
                Fill::Dots {
                    id: SMALL + id,
                    tile,
                    ink,
                    paper,
                }
            }
            kind @ 9..=11 => {
                let mut t = part(r, 1)?;
                if kind == 11 && !short {
                    t = part(&mut t, 1)?;
                }
                let (id, tile) = tiled(&mut t)?;
                if short {
                    rect(&mut t)?;
                    if kind == 11 {
                        t.skip(1 + 4 + 2)?;
                        for _ in 0..3 {
                            let n = usize::from(t.u16()?);
                            t.skip(n)?;
                        }
                        let n = usize::from(t.u16()?);
                        t.skip(n * 8)?;
                    }
                    r.at = t.at;
                }
                Fill::Picture {
                    id: SMALL + id,
                    tile,
                }
            }
            0 => Fill::None,
            _ if short => return None,
            _ => Fill::None,
        })
    }

    fn blend(&self, r: &mut Bytes) -> Option<Blend> {
        let short = r.short();
        let (mut t, more) = if short {
            (r.clone(), None)
        } else {
            let mut all = tags(r).into_iter();
            let first = all.find(|t| t.0 == 1)?.1;
            (first, all.find(|t| t.0 == 2).map(|t| t.1))
        };
        let kind = (t.u16()? as u8).wrapping_add(1);
        t.skip(2)?;
        let edge = f64::from(t.u16()?);
        let angle = t.angle()?;
        let off = if short {
            t.skip(2)?;
            [f64::from(t.i16()?), f64::from(t.i16()?)]
        } else {
            [f64::from(t.i32()?), f64::from(t.i32()?)]
        };
        t.skip(8)?;
        let mut list = more.unwrap_or_else(|| t.clone());
        let mut stops = Vec::new();
        for _ in 0..list.u16()? {
            let c = self.color(list.u16()?);
            stops.push(((f64::from(list.u16()?) / 100.0).clamp(0.0, 1.0), c));
        }
        if short {
            r.at = list.at;
        }
        Some(Blend {
            kind,
            edge,
            angle,
            turns: false,
            off: off.map(|v| v / 100.0),
            stops,
            middle: 0.5,
        })
    }
}

/// 铺满用第几张小图，一格多大。
fn tiled(t: &mut Bytes) -> Option<(u32, Tile)> {
    let id = u32::from(t.u16()?);
    let size = if t.short() {
        [t.u16()?, t.u16()?].map(f64::from)
    } else {
        t.skip(3)?;
        [t.i32()?, t.i32()?].map(f64::from)
    };
    let off = [t.u16()?, t.u16()?].map(|v| f64::from(v) / 100.0);
    t.skip(2)?;
    let relative = t.u16()? & 4 != 0;
    let per = if relative {
        100.0
    } else if t.short() {
        1000.0
    } else {
        254_000.0
    };
    let tile = Tile {
        size: size.map(|v| v / per),
        relative,
        off,
    };
    Some((id, tile))
}
