//! 管颜色的文件：调色用的查找表（LUT），和屏幕、打印机的色彩配置（ICC）。
//!
//! 画成一张图：套用前后的样子、曲线、能显示的颜色范围，比一串数字看得明白。

mod icc;
mod look;
mod lut;

use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;

use base64::Engine as _;
use specular_core::Source;
use specular_decode::{Format, Result, Session};

use crate::office::xml::escape;

/// 查找表的扩展名。`.cube` 也可能是分子，`.look` 也可能是别的，内容对了才算。
const LUTS: &str = " cube 3dl csp spi1d spi3d vlt look cdl cc ccc clf ctf ";

pub fn is_tone(ext: &str) -> bool {
    matches!(ext, "icc" | "icm") || LUTS.split_whitespace().any(|t| t == ext)
}

/// `None`：只是扩展名一样。
pub fn open(source: &Arc<Source>, ext: &str) -> Option<Result<Arc<dyn Session>>> {
    let name = source.path().file_stem();
    let name = name.map(|n| n.to_string_lossy().into_owned());
    let name = name.unwrap_or_default();
    let mut told = Vec::new();
    let sheet = if matches!(ext, "icc" | "icm") {
        icc::draw(source.bytes(), &name)?
    } else {
        let looks = lut::read(source, ext, &mut told)?;
        look::draw(&looks, &name)?
    };
    let made = Path::new(source.path()).with_extension("svg");
    let made = Arc::new(Source::from_vec(made, sheet.done().into_bytes()));
    if !told.is_empty() {
        crate::remarks::put(&made, told);
    }
    Some(crate::registry().open_as(made, Format::Svg))
}

/// 纸宽，和四周留的边。
const WIDE: f64 = 1000.0;
const EDGE: f64 = 40.0;

/// 从上往下排的一张图。
struct Sheet {
    out: String,
    y: f64,
}

/// 图表里的一条线：颜色、点（横竖都是 0 到 1，竖的从下往上）。
struct Line {
    color: &'static str,
    points: Vec<[f64; 2]>,
}

const INKS: [&str; 3] = ["#d93025", "#1e8e3e", "#1a73e8"];
const GREY: &str = "#444";

impl Sheet {
    fn new(title: &str) -> Sheet {
        let mut s = Sheet {
            out: String::new(),
            y: EDGE + 24.0,
        };
        s.text(EDGE, s.y, 26.0, "#222", "font-weight=\"600\"", title);
        s.y += 22.0;
        s
    }

    fn text(&mut self, x: f64, y: f64, size: f64, color: &str, more: &str, text: &str) {
        let _ = write!(
            self.out,
            "<text x=\"{x:.1}\" y=\"{y:.1}\" font-size=\"{size}\" fill=\"{color}\" {more}>{}</text>",
            escape(text)
        );
    }

    /// 一行：说的是什么、是什么。太长的折行。
    fn row(&mut self, label: &str, value: &str) {
        /// 一行大约放得下多宽的字；中文一个算两份。
        const MOST: usize = 110;
        let value = value.trim();
        if value.is_empty() {
            return;
        }
        self.y += 24.0;
        self.text(EDGE, self.y, 15.0, "#777", "", label);
        let mut line = String::new();
        let mut wide = 0;
        for c in value.chars() {
            let w = if u32::from(c) > 0x2E80 { 2 } else { 1 };
            if c == '\n' || wide + w > MOST {
                let cut = line.rfind(' ').filter(|i| c != '\n' && *i > 40);
                let rest = cut.map_or(String::new(), |i| line.split_off(i + 1));
                self.text(EDGE + 190.0, self.y, 15.0, "#222", "", line.trim_end());
                self.y += 21.0;
                wide = rest.chars().count();
                line = rest;
                if c == '\n' {
                    continue;
                }
            }
            line.push(c);
            wide += w;
        }
        self.text(EDGE + 190.0, self.y, 15.0, "#222", "", &line);
    }

    fn head(&mut self, x: f64, y: f64, text: &str) {
        self.text(x, y, 15.0, "#555", "", text);
    }

    /// 一张图，左上角在 `(x, y)`。
    fn image(&mut self, at: [f64; 4], (w, h): (u32, u32), rgb: &[u8], more: &str) {
        let Some(png) = png(w, h, rgb) else { return };
        let png = base64::engine::general_purpose::STANDARD.encode(png);
        let [x, y, wide, high] = at;
        let _ = write!(
            self.out,
            "<image x=\"{x:.1}\" y=\"{y:.1}\" width=\"{wide:.1}\" height=\"{high:.1}\" \
             preserveAspectRatio=\"none\" {more} href=\"data:image/png;base64,{png}\"/>"
        );
    }

    /// 方格纸上的几条线。`straight`：画上“原样不变”的那条斜线作比较。
    fn chart(&mut self, [x, y, w, h]: [f64; 4], lines: &[Line], straight: bool) {
        let o = &mut self.out;
        let _ = write!(
            o,
            "<rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{w:.1}\" height=\"{h:.1}\" fill=\"#fafafa\"/>\
             <path fill=\"none\" stroke=\"#ddd\" d=\""
        );
        for i in 0..=4 {
            let (a, b) = (x + w * f64::from(i) / 4.0, y + h * f64::from(i) / 4.0);
            let _ = write!(o, "M{a:.1} {y:.1}V{:.1}M{x:.1} {b:.1}H{:.1}", y + h, x + w);
        }
        o.push_str("\"/>");
        if straight {
            let _ = write!(
                o,
                "<path stroke=\"#bbb\" stroke-dasharray=\"4 4\" d=\"M{x:.1} {:.1}L{:.1} {y:.1}\"/>",
                y + h,
                x + w
            );
        }
        for l in lines {
            let _ = write!(
                o,
                "<path fill=\"none\" stroke=\"{}\" stroke-width=\"2\" stroke-linejoin=\"round\" d=\"",
                l.color
            );
            for (i, p) in l.points.iter().enumerate() {
                let c = if i == 0 { 'M' } else { 'L' };
                let at = |v: f64| {
                    if v.is_finite() {
                        v.clamp(-0.02, 1.02)
                    } else {
                        0.0
                    }
                };
                let _ = write!(
                    o,
                    "{c}{:.2} {:.2}",
                    x + w * at(p[0]),
                    y + h * (1.0 - at(p[1]))
                );
            }
            o.push_str("\"/>");
        }
    }

    fn done(self) -> String {
        let high = self.y + EDGE;
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{WIDE}\" height=\"{high:.0}\" \
             viewBox=\"0 0 {WIDE} {high:.0}\" font-family=\"Segoe UI, Microsoft YaHei UI, sans-serif\">\
             <rect width=\"{WIDE}\" height=\"{high:.0}\" fill=\"#fff\"/>{}</svg>",
            self.out
        )
    }
}

fn png(w: u32, h: u32, rgb: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, w, h);
    e.set_color(png::ColorType::Rgb);
    let mut e = e.write_header().ok()?;
    e.write_image_data(rgb).ok()?;
    e.finish().ok()?;
    Some(out)
}

fn byte(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

#[cfg(test)]
mod tests;
