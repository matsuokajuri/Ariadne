//! WordPerfect 的图形（WPG）：一条条画线、填色、写字的记录，夹着位图。
//!
//! 有两个版本，记录的写法完全不同，都是照 libwpg（MPL 2.0 / LGPL 2.1+）认得的那些来读。
//! 读出来写成 SVG，单独打开和夹在文档里都用它。长度统一成 1/1200 英寸。

mod one;
mod palette;
mod two;

use std::fmt::Write;
use std::path::Path;
use std::sync::Arc;

use ariadne_lang::t;
use specular_core::Source;
use specular_decode::{Format, Result, Session};

use crate::office::draw::{picture_url, png, web_kind};
use crate::office::xml::escape;
use crate::pixels::Rgba;

type Rgb = [u8; 3];
type Point = (f64, f64);

/// 一幅图：SVG、多大（磅）、有没有画不出来的部分。
pub struct Art {
    pub svg: String,
    pub size: (f64, f64),
    pub lost: bool,
}

pub fn sniff(b: &[u8]) -> bool {
    b.starts_with(b"\xFFWPC") && b.get(8..10) == Some(&[1, 0x16]) && matches!(b[10..], [1 | 2, ..])
}

pub fn read(b: &[u8]) -> Option<Art> {
    if !sniff(b) || b.len() < 26 || b[12..14] != [0, 0] {
        return None;
    }
    let start = le4(b, 4);
    let mut body = b.get(start..)?;
    if b[10] == 1 {
        // 有的在外面多套了一层文件头。
        if sniff(body) {
            body = body.get(16..)?;
        }
        one::read(body)
    } else {
        two::read(body)
    }
}

/// 夹在文档里的：换成页面上能直接显示的内容，还有原来多大（磅）。
pub fn embed(b: &[u8]) -> Option<(Vec<u8>, (f64, f64))> {
    if let Some(a) = read(b) {
        return Some((a.svg.into_bytes(), a.size));
    }
    let p = crate::pixels::decode_rgba("picture", b)?;
    let size = (f64::from(p.w) * 0.75, f64::from(p.h) * 0.75);
    let bytes = if web_kind(b).is_some() {
        b.to_vec()
    } else {
        png(&p)?
    };
    Some((bytes, size))
}

pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let b = source.bytes();
    if !sniff(b) {
        return None;
    }
    if b.get(12..14) != Some(&[0, 0]) {
        return Some(Err(crate::told(t!("图形设置了密码，无法打开"))));
    }
    let Some(mut art) = read(b) else {
        return Some(Err(crate::broken()));
    };
    // 单独打开的，底下是一张白纸。
    if let Some(at) = art.svg.find('>') {
        art.svg.insert_str(
            at + 1,
            "<rect width=\"100%\" height=\"100%\" fill=\"#ffffff\"/>",
        );
    }
    let name = Path::new(source.path()).with_extension("svg");
    let made = Arc::new(Source::from_vec(name, art.svg.into_bytes()));
    if art.lost {
        crate::remarks::put(
            &made,
            vec![t!("图形中的 PostScript 等部分内容无法显示").to_owned()],
        );
    }
    Some(crate::registry().open_as(made, Format::Svg))
}

fn u1(b: &[u8], at: usize) -> usize {
    b.get(at).map_or(0, |v| usize::from(*v))
}

fn le2(b: &[u8], at: usize) -> usize {
    u1(b, at) | u1(b, at + 1) << 8
}

fn le4(b: &[u8], at: usize) -> usize {
    le2(b, at) | le2(b, at + 2) << 16
}

fn i2(b: &[u8], at: usize) -> f64 {
    f64::from(le2(b, at) as u16 as i16)
}

fn i4(b: &[u8], at: usize) -> f64 {
    f64::from(le4(b, at) as u32 as i32)
}

/// 不定长的数：1、3 或者 5 个字节。返回数和占了几个字节。
fn varied(b: &[u8], at: usize) -> (usize, usize) {
    match u1(b, at) {
        0xFF => {
            let w = le2(b, at + 1);
            if w & 0x8000 == 0 {
                (w, 3)
            } else {
                ((w & 0x7FFF) << 16 | le2(b, at + 3), 5)
            }
        }
        v => (v, 1),
    }
}

fn css(c: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

fn palette(table: &[u32; 256]) -> Vec<Rgb> {
    let one = |c: &u32| [(c >> 16) as u8, (c >> 8) as u8, *c as u8];
    table.iter().map(one).collect()
}

/// 画笔和刷子。
#[derive(Clone)]
struct Pen {
    line: Option<Rgb>,
    /// 1/1200 英寸。
    width: f64,
    dash: Vec<f64>,
    /// 刷子：颜色的写法和浓淡，空的是不填。
    fill: String,
    solid: f64,
    /// 不透明度。
    clear: [f64; 2],
}

impl Default for Pen {
    fn default() -> Self {
        Self {
            line: Some([0; 3]),
            width: 0.0,
            dash: Vec::new(),
            fill: "#000000".to_owned(),
            solid: 1.0,
            clear: [1.0; 2],
        }
    }
}

/// 一幅正在画的 SVG，坐标原点在左上角。
struct Canvas {
    out: String,
    w: f64,
    h: f64,
    marks: usize,
    lost: bool,
}

/// 写坐标：两位小数。
fn n(v: f64) -> f64 {
    let v = if v.is_finite() {
        v.clamp(-1e7, 1e7)
    } else {
        0.0
    };
    (v * 100.0).round() / 100.0 + 0.0
}

impl Canvas {
    fn new(w: f64, h: f64) -> Option<Canvas> {
        (w >= 1.0 && h >= 1.0 && w < 1e6 && h < 1e6).then(|| Canvas {
            out: String::new(),
            w,
            h,
            marks: 0,
            lost: false,
        })
    }

    fn style(pen: &Pen, framed: bool, filled: bool, winding: bool) -> String {
        let mut s = String::new();
        if filled && !pen.fill.is_empty() {
            let _ = write!(s, " fill=\"{}\"", pen.fill);
            let k = pen.solid * pen.clear[1];
            if k < 1.0 {
                let _ = write!(s, " fill-opacity=\"{}\"", n(k));
            }
            if !winding {
                s.push_str(" fill-rule=\"evenodd\"");
            }
        } else {
            s.push_str(" fill=\"none\"");
        }
        if let Some(c) = pen.line.filter(|_| framed) {
            // 最细的线也要看得见。
            let _ = write!(
                s,
                " stroke=\"{}\" stroke-width=\"{}\"",
                css(c),
                n(pen.width.max(4.0))
            );
            if pen.clear[0] < 1.0 {
                let _ = write!(s, " stroke-opacity=\"{}\"", n(pen.clear[0]));
            }
            if !pen.dash.is_empty() {
                let v: Vec<String> = pen.dash.iter().map(|v| n(*v).to_string()).collect();
                let _ = write!(s, " stroke-dasharray=\"{}\"", v.join(" "));
            }
        }
        s
    }

    fn path(&mut self, d: &str, style: &str) {
        if !d.is_empty() {
            let _ = write!(self.out, "<path d=\"{d}\"{style}/>");
            self.marks += 1;
        }
    }

    fn image(&mut self, url: &str, [x, y, w, h]: [f64; 4], more: &str) {
        let _ = write!(
            self.out,
            "<image x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" preserveAspectRatio=\"none\" href=\"{url}\"{more}/>",
            n(x),
            n(y),
            n(w),
            n(h)
        );
        self.marks += 1;
    }

    fn pixels(&mut self, p: &Rgba, at: [f64; 4], more: &str) {
        match png(p).and_then(|b| picture_url(&b)) {
            Some(url) => self.image(&url, at, more),
            None => self.lost = true,
        }
    }

    /// 写字：`more` 是另外的属性。
    fn words(&mut self, s: &str, (x, y): Point, size: f64, more: &str) {
        if s.trim().is_empty() {
            return;
        }
        let _ = write!(
            self.out,
            "<text x=\"{}\" y=\"{}\" font-size=\"{}\" xml:space=\"preserve\"{more}>{}</text>",
            n(x),
            n(y),
            n(size),
            escape(s)
        );
        self.marks += 1;
    }

    fn finish(self) -> Option<Art> {
        if self.marks == 0 && self.lost {
            return None;
        }
        // 1/1200 英寸换成磅。
        let size = (self.w * 0.06, self.h * 0.06);
        let svg = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}pt\" height=\"{}pt\" viewBox=\"0 0 {} {}\" font-family=\"Arial, Helvetica, sans-serif\">{}</svg>",
            n(size.0),
            n(size.1),
            n(self.w),
            n(self.h),
            self.out
        );
        Some(Art {
            svg,
            size,
            lost: self.lost,
        })
    }
}

fn polyline(list: &[Point], closed: bool) -> String {
    let mut d = String::new();
    for (i, (x, y)) in list.iter().enumerate() {
        let _ = write!(d, "{}{} {}", if i == 0 { 'M' } else { 'L' }, n(*x), n(*y));
    }
    if closed && !d.is_empty() {
        d.push('Z');
    }
    d
}

/// 按调色板把每个点几位的图展开；`depth` 是 1、2、4、8。
fn indexed(b: &[u8], w: usize, h: usize, depth: usize, colors: &[Rgb]) -> Option<Rgba> {
    let step = (w * depth).div_ceil(8);
    let mut data = Vec::with_capacity(w.checked_mul(h)?.checked_mul(4)?);
    for y in 0..h {
        for x in 0..w {
            let v = u1(b, y * step + x * depth / 8);
            let i = v >> (8 - depth - (x * depth) % 8) & ((1 << depth) - 1);
            data.extend(colors.get(i).copied().unwrap_or_default());
            data.push(0xFF);
        }
    }
    Some(Rgba {
        w: w as u32,
        h: h as u32,
        data,
    })
}

/// 图的点数在说得过去的范围里。
fn fits(w: usize, h: usize) -> bool {
    w > 0 && h > 0 && w * h <= 100_000_000
}

#[cfg(test)]
mod tests;
