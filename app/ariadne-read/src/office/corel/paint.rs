//! CorelDRAW 的颜色、填充、轮廓和图片，按编号记着，画的时候再查。

use std::collections::HashMap;
use std::sync::Arc;

use specular_color::cmyk::CmykConverter;
use specular_drawpage::kurbo::BezPath;

use super::chunks::Bytes;

/// 一种颜色，照文件里写的：哪种颜色模式、四个字节、第几号色板。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub model: u16,
    pub palette: u16,
    pub value: [u8; 4],
}

impl Color {
    pub const BLACK: Color = Color {
        model: 9,
        palette: 0,
        value: [0; 4],
    };

    pub fn read(r: &mut Bytes) -> Option<Color> {
        let (model, palette, value) = match r.v {
            ..400 => (u16::from(r.u8()?), 0, r.four()?),
            400..500 => {
                let model = r.u16()?;
                let mut value = [0; 4];
                for v in &mut value {
                    *v = r.u16()? as u8;
                }
                r.skip(2)?;
                (model, 0, value)
            }
            _ => match r.u16()? {
                0x1E => (0x19, 0x1E, r.four()?),
                model => {
                    let palette = r.u16()?;
                    r.skip(4)?;
                    let model = if model == 1 && r.v >= 1300 {
                        0x19
                    } else {
                        model
                    };
                    (model, palette, r.four()?)
                }
            },
        };
        Some(Color {
            model,
            palette,
            value,
        })
    }

    /// 文字样式里写成一串的：颜色模式、色板、几个数，最后可以有不透明度。
    pub fn told(s: &str) -> Option<(Color, f64)> {
        let mut parts = s.split(',').map(str::trim);
        let model = match parts.next()? {
            "CMYK" | "CMYK100" => 2,
            "CMYK255" => 3,
            "RGB255" => 5,
            "HSB" => 6,
            "HLS" => 7,
            "GRAY255" => 9,
            "YIQ255" => 11,
            "LAB" => 12,
            "PANTONEHX" => 14,
            "LAB255" => 18,
            "REGCOLOR" => 20,
            "SPOT" => 25,
            _ => return None,
        };
        parts.next()?;
        let v: Vec<u32> = parts.map_while(|p| p.parse().ok()).collect();
        let low = |i: usize| v[i].min(255) as u8;
        let (value, alpha) = match v.len() {
            5 => ([low(0), low(1), low(2), low(3)], v[4]),
            4 if model == 5 => ([low(2), low(1), low(0), 0], v[3]),
            4 if matches!(model, 6 | 7) => {
                let h = (v[0] as u16).to_le_bytes();
                ([h[0], h[1], low(1), low(2)], v[3])
            }
            4 => ([low(0), low(1), low(2), 0], v[3]),
            2 if matches!(model, 14 | 25) => ((v[0] | v[1] << 16).to_le_bytes(), 100),
            2 => (v[0].to_le_bytes(), v[1]),
            _ => return None,
        };
        let color = Color {
            model,
            palette: 0,
            value,
        };
        Some((color, f64::from(alpha.min(100)) / 100.0))
    }
}

/// 把颜色换成屏幕上的。
pub struct Inks {
    cmyk: Arc<CmykConverter>,
    /// 文件自己定义的专色。
    pub spots: HashMap<u32, Color>,
    /// 没有颜色数据的专色：色板和编号。
    pub unknown: std::cell::RefCell<std::collections::HashSet<(u16, u16)>>,
}

impl Inks {
    pub fn new(profile: Option<&[u8]>) -> Inks {
        Inks {
            cmyk: specular_color::policy::cmyk_converter(profile),
            spots: HashMap::new(),
            unknown: std::cell::RefCell::default(),
        }
    }

    pub fn rgb(&self, c: &Color) -> [u8; 3] {
        let [a, b, x, d] = c.value;
        let hue = || f64::from(u16::from_le_bytes([a, b])) % 360.0;
        let part = |v: u8| f64::from(v) / 255.0;
        let eight = |v: [f64; 3]| v.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
        match c.model {
            1 | 2 | 0x15 => {
                let full = |v: u8| (u32::from(v.min(100)) * 255 / 100) as u8;
                self.cmyk.convert(c.value.map(full))
            }
            3 | 0x11 => self.cmyk.convert(c.value),
            4 => [255 - a, 255 - b, 255 - x],
            5 => [x, b, a],
            6 => {
                let (s, v) = (part(x), part(d));
                eight(wheel(hue()).map(|w| (1.0 - s + s * w) * v))
            }
            7 => {
                let (l, s) = (part(x), part(d));
                eight(wheel(hue()).map(|w| {
                    let t = 2.0 * s * w + 1.0 - s;
                    if l < 0.5 {
                        l * t
                    } else {
                        (1.0 - l) * t + 2.0 * l - 1.0
                    }
                }))
            }
            8 => [if a == 0 { 255 } else { 0 }; 3],
            9 => [a; 3],
            0xB => {
                let side = |v: u8| {
                    let v = f64::from(v) - 100.0;
                    if v < 0.0 { v / 100.0 } else { v / 155.0 }
                };
                let y = side(a) * 0.5 + 0.5;
                let (i, q) = (side(b) * 0.5957, side(x) * 0.5226);
                eight([
                    y + 0.9563 * i + 0.6210 * q,
                    y - 0.2127 * i - 0.6474 * q,
                    y - 1.1070 * i + 1.7046 * q,
                ])
            }
            0xC => lab(a, f64::from(b.cast_signed()), f64::from(x.cast_signed())),
            0x12 => lab(a, f64::from(b) - 128.0, f64::from(x) - 128.0),
            // 套版色：每一版都印，看上去是黑的。
            0x14 => {
                let v = 255 - (u32::from(a.min(100)) * 255 / 100) as u8;
                [v; 3]
            }
            _ => {
                let n = u16::from_le_bytes([a, b]);
                let tint = u16::from_le_bytes([x, d]).min(100);
                let own = self.spots.get(&u32::from(n));
                if let Some(own) = own.filter(|o| !matches!(o.model, 0 | 0xE | 0x19)) {
                    return self.rgb(own);
                }
                self.unknown.borrow_mut().insert((c.palette, n));
                let v = 255 - u32::from(tint) * 127 / 100;
                [v as u8; 3]
            }
        }
    }
}

/// 色环上的颜色，红在零度。
fn wheel(h: f64) -> [f64; 3] {
    let far = |to: f64| {
        let d = (h - to).rem_euclid(360.0);
        (2.0 - d.min(360.0 - d) / 60.0).clamp(0.0, 1.0)
    };
    [far(0.0), far(120.0), far(240.0)]
}

fn lab(l: u8, a: f64, b: f64) -> [u8; 3] {
    use specular_color::math::{bt709_to_pcs, lab_to_xyz, linear_to_srgb};
    let xyz = lab_to_xyz([f32::from(l) / 2.55, a as f32, b as f32]);
    let Some(back) = bt709_to_pcs().inverse() else {
        return [0; 3];
    };
    let rgb = back.apply64(xyz.map(f64::from));
    rgb.map(|v| (linear_to_srgb(v.clamp(0.0, 1.0) as f32) * 255.0).round() as u8)
}

#[derive(Clone, Debug, Default)]
pub enum Fill {
    #[default]
    None,
    Solid(Color),
    Blend(Blend),
    /// 两种颜色的小图案铺满。
    Dots {
        id: u32,
        tile: Tile,
        ink: Color,
        paper: Color,
    },
    /// 图片铺满。
    Picture {
        id: u32,
        tile: Tile,
    },
    /// 一张小图铺满，是矢量的。
    Drawing {
        id: u32,
        tile: Tile,
    },
}

/// 渐变。
#[derive(Clone, Debug)]
pub struct Blend {
    /// 1 直的，2 圆的，3 绕着转的，4 方的。
    pub kind: u8,
    /// 两头各有百分之几不变。
    pub edge: f64,
    pub angle: f64,
    /// 角度跟着东西一起转。
    pub turns: bool,
    /// 圆心偏离正中多少，按宽高的比例算。
    pub off: [f64; 2],
    pub stops: Vec<(f64, Color)>,
    /// 只有两种颜色时，正中间的颜色在哪儿。
    pub middle: f64,
}

/// 铺的时候，一格多大。
#[derive(Clone, Copy, Debug, Default)]
pub struct Tile {
    pub size: [f64; 2],
    /// 大小按东西本身的几分之几算。
    pub relative: bool,
    /// 错开多少，按一格的几分之几算。
    pub off: [f64; 2],
}

impl Fill {
    /// `fild`：先是编号。
    pub fn read(r: &mut Bytes) -> Option<(u32, Fill)> {
        let id = r.u32()?;
        let new = r.v >= 1300;
        if new {
            r.skip(8)?;
        }
        let fill = match r.u16()? {
            1 => {
                r.skip(if new { 13 } else { 2 })?;
                Fill::Solid(Color::read(r)?)
            }
            2 => Fill::Blend(Blend::read(r)?),
            7 => {
                r.skip(if new { 8 } else { 2 })?;
                let id = r.u32()?;
                let tile = Tile::read(r)?;
                r.skip(if new { 6 } else { 1 })?;
                let ink = Color::read(r)?;
                r.skip(match r.v {
                    1600.. => 31,
                    1300.. => 10,
                    _ => 0,
                })?;
                let paper = Color::read(r)?;
                Fill::Dots {
                    id,
                    tile,
                    ink,
                    paper,
                }
            }
            kind @ 9..=11 => {
                let kind = if r.short() { 10 } else { kind };
                if new {
                    options(r)?;
                } else {
                    r.skip(2)?;
                }
                let mut id = r.word()?;
                let mut tile = Tile::read(r)?;
                match (kind, r.v) {
                    (_, 1300..) => r.skip(17)?,
                    (10, 600..) => r.skip(1 + 16 + 4)?,
                    _ => r.skip(21)?,
                }
                if !r.short() {
                    // 纹理的外面又套着一层。
                    if kind == 11 {
                        r.u32()?;
                        tile = Tile::read(r)?;
                        r.skip(if new { 17 } else { 21 })?;
                    }
                    id = r.word()?;
                }
                if kind == 10 {
                    Fill::Drawing { id, tile }
                } else {
                    Fill::Picture { id, tile }
                }
            }
            _ => Fill::None,
        };
        Some((id, fill))
    }

    /// 早先的填充直接写在东西里。
    pub fn old(r: &mut Bytes) -> Option<Fill> {
        Some(match r.u8()? {
            1 => Fill::Solid(Color::read(r)?),
            kind @ (2 | 4) => {
                let angle = r.angle()?;
                let stops = vec![(0.0, Color::read(r)?), (1.0, Color::read(r)?)];
                let (mut edge, mut off) = (0.0, [0.0; 2]);
                if r.v >= 200 {
                    r.skip(7)?;
                    edge = f64::from(r.i16()?);
                    off = [r.int()?, r.int()?].map(|v| f64::from(v) / 100.0);
                }
                Fill::Blend(Blend {
                    kind: kind / 2,
                    edge,
                    angle,
                    turns: false,
                    off,
                    stops,
                    middle: 0.5,
                })
            }
            kind @ (7 | 10) => {
                let wide = kind == 7 && r.v >= 300;
                let id = if wide { r.u32()? } else { u32::from(r.u16()?) };
                let size = [r.coord()?, r.coord()?];
                let part = |v: u16| f64::from(v) / 100.0;
                let off = [part(r.u16()?), part(r.u16()?)];
                r.skip(2 + 1)?;
                let tile = Tile {
                    size,
                    relative: false,
                    off,
                };
                if kind == 10 {
                    return Some(Fill::Drawing { id, tile });
                }
                Fill::Dots {
                    id,
                    tile,
                    ink: Color::read(r)?,
                    paper: Color::read(r)?,
                }
            }
            _ => Fill::None,
        })
    }
}

/// 新的图片填充前面，插着几项不一定有的。
fn options(r: &mut Bytes) -> Option<()> {
    loop {
        match r.u32()? {
            0x640 => {
                let n = r.u32()? as usize;
                r.skip(n)?;
            }
            0x514 => r.skip(4)?,
            _ => {
                r.at -= 4;
                return Some(());
            }
        }
    }
}

impl Blend {
    fn read(r: &mut Bytes) -> Option<Blend> {
        let new = r.v >= 1300;
        r.skip(if new { 8 } else { 2 })?;
        let kind = r.u8()?;
        let edge = match r.v {
            1300.. => {
                r.skip(17)?;
                f64::from(r.i16()?)
            }
            600.. => {
                r.skip(19)?;
                f64::from(r.i32()?)
            }
            _ => {
                r.skip(11)?;
                f64::from(r.i16()?)
            }
        };
        let angle = r.angle()?;
        let off = [r.int()?, r.int()?].map(|v| f64::from(v) / 100.0);
        if !r.short() {
            r.skip(2)?;
        }
        r.word()?;
        let middle = f64::from(r.u8()?) / 100.0;
        r.skip(1)?;
        let n = r.word()? & 0xFFFF;
        if new {
            r.skip(3)?;
        }
        let mut stops = Vec::new();
        for _ in 0..n {
            let color = Color::read(r)?;
            r.skip(match r.v {
                1500.. => 26,
                1300.. => 5,
                _ => 0,
            })?;
            let at = f64::from(r.word()? & 0xFFFF) / 100.0;
            if new {
                r.skip(3)?;
            }
            stops.push((at.clamp(0.0, 1.0), color));
        }
        Some(Blend {
            kind,
            edge,
            angle,
            turns: !r.short(),
            off,
            stops,
            middle,
        })
    }
}

impl Tile {
    fn read(r: &mut Bytes) -> Option<Tile> {
        let size = [r.int()?, r.int()?].map(f64::from);
        let mut off = [0.0; 2];
        if r.v < 900 {
            off = [r.u16()?, r.u16()?].map(|v| f64::from(v) / 100.0);
        } else {
            r.skip(4)?;
        }
        r.skip(2)?;
        let relative = r.u8()? & 4 != 0 && r.v < 900;
        let per = if relative {
            100.0
        } else if r.short() {
            1000.0
        } else {
            254_000.0
        };
        Some(Tile {
            size: size.map(|v| v / per),
            relative,
            off,
        })
    }
}

/// 轮廓。
#[derive(Clone, Debug)]
pub struct Line {
    /// 第一位：没有轮廓；第三位：虚线；第六位：粗细跟着东西缩放。
    pub kind: u16,
    pub cap: u16,
    pub join: u16,
    /// 英寸。
    pub width: f64,
    pub stretch: f64,
    pub color: Color,
    /// 按粗细的倍数算。
    pub dashes: Vec<f64>,
    pub arrows: [u32; 2],
}

impl Line {
    /// `outl`：先是编号。
    pub fn read(r: &mut Bytes) -> Option<(u32, Line)> {
        let id = r.u32()?;
        if r.v >= 1300 {
            loop {
                let (kind, len) = (r.u32()?, r.u32()? as usize);
                if kind == 1 {
                    break;
                }
                r.skip(len)?;
            }
        }
        let (kind, cap, join) = (r.u16()?, r.u16()?, r.u16()?);
        if (600..1300).contains(&r.v) {
            r.skip(2)?;
        }
        let width = r.coord()?;
        let stretch = f64::from(r.u16()?) / 100.0;
        if !r.short() {
            r.skip(2)?;
        }
        r.angle()?;
        r.skip(match r.v {
            1300.. => 46,
            600.. => 52,
            _ => 0,
        })?;
        let color = Color::read(r)?;
        r.skip(if r.short() { 10 } else { 16 })?;
        let from = r.at;
        let n = usize::from(r.u16()?);
        let dashes = (0..n.min(r.left() / 2)).map_while(|_| r.u16().map(f64::from));
        let dashes = dashes.collect();
        r.at = from + if r.short() { 20 } else { 22 };
        let arrows = [r.u32().unwrap_or(0), r.u32().unwrap_or(0)];
        let line = Line {
            kind,
            cap,
            join,
            width,
            stretch,
            color,
            dashes,
            arrows,
        };
        Some((id, line))
    }

    /// 早先的直接写在东西里。
    pub fn old(r: &mut Bytes) -> Option<Line> {
        let kind = match r.u8()? {
            0 => 1,
            k => u16::from(k) << 1,
        };
        let width = r.coord()?;
        let stretch = f64::from(r.u16()?) / 100.0;
        r.angle()?;
        let color = Color::read(r)?;
        r.skip(7)?;
        let n = usize::from(r.u8()?);
        let from = r.at;
        let dashes = r.take(n)?.iter().map(|v| f64::from(*v)).collect();
        r.at = from + 10;
        let (join, cap) = (r.u16()?, r.u16()?);
        Some(Line {
            kind,
            cap,
            join,
            width,
            stretch,
            color,
            dashes,
            arrows: [r.u32().unwrap_or(0), r.u32().unwrap_or(0)],
        })
    }

    pub fn shown(&self) -> bool {
        self.kind & 1 == 0
    }
}

/// 箭头：一个单位是两倍线宽，尖朝上。
pub fn arrow(r: &mut Bytes) -> Option<(u32, BezPath)> {
    let id = r.u32()?;
    r.skip(if r.short() { 2 } else { 4 })?;
    let n = usize::from(r.u16()?);
    r.skip(4)?;
    let kinds = r.take(n)?;
    r.skip(1)?;
    let mut dots = Vec::with_capacity(n);
    for _ in 0..n {
        let (y, x) = (r.coord()?, r.coord()?);
        dots.push([x, y]);
    }
    Some((id, super::shapes::curve(&dots, kinds)))
}

/// 一张图片，还没换成颜色。
#[derive(Clone)]
pub enum Picture {
    /// 整个的 BMP 文件。
    File(Vec<u8>),
    Raw(Raw),
}

#[derive(Clone)]
pub struct Raw {
    model: u32,
    pub w: u32,
    pub h: u32,
    bpp: u32,
    palette: Vec<[u8; 4]>,
    data: Vec<u8>,
    /// 每个点多不透明，从最下面一行起。
    mask: Option<Vec<u8>>,
}

/// 图片最多多少个点。
const DOTS: u64 = 100_000_000;

impl Picture {
    /// `bmp `：先是编号。
    pub fn read(r: &mut Bytes) -> Option<(u32, Picture)> {
        let id = r.word()?;
        r.skip(match r.v {
            700.. => 50,
            600.. => 46,
            _ => 14,
        })?;
        Raw::read(r).map(|p| (id, Picture::Raw(p)))
    }
}

impl Raw {
    pub fn read(r: &mut Bytes) -> Option<Raw> {
        let model = r.u32()?;
        r.skip(4)?;
        let (w, h) = (r.u32()?, r.u32()?);
        r.skip(4)?;
        let bpp = r.u32()?;
        r.skip(4)?;
        let size = r.u32()? as usize;
        r.skip(32)?;
        let mut palette = Vec::new();
        if bpp < 24 && !matches!(model, 5 | 6) {
            r.skip(2)?;
            for _ in 0..r.u16()? {
                let b = r.take(3)?;
                palette.push([b[0], b[1], b[2], 0]);
            }
        }
        if w == 0 || h == 0 || u64::from(w) * u64::from(h) > DOTS {
            return None;
        }
        // 尾巴丢了的，有多少画多少。
        let data = r.take(size.min(r.left()))?.to_vec();
        let mut raw = Raw {
            model,
            w,
            h,
            bpp,
            palette,
            data,
            mask: None,
        };
        raw.mask = raw.veil(r);
        Some(raw)
    }

    /// 后面可以跟着一张同样大小的透明度。
    fn veil(&self, r: &mut Bytes) -> Option<Vec<u8>> {
        if r.take(2)? != b"RI" {
            return None;
        }
        r.skip(12 + 8)?;
        let (w, h) = (r.u32()?, r.u32()?);
        r.skip(4)?;
        let bpp = r.u32()?;
        r.skip(4)?;
        let size = r.u32()? as usize;
        r.skip(32)?;
        let data = r.take(size)?;
        let row = size / h.max(1) as usize;
        if bpp != 8 || (w, h) != (self.w, self.h) || row < w as usize {
            return None;
        }
        let rows = data.chunks_exact(row).take(h as usize);
        Some(rows.flat_map(|l| &l[..w as usize]).copied().collect())
    }

    /// 只有黑白两种，颜色由用它的东西定。
    pub fn plain(&self) -> bool {
        self.model == 6
    }

    /// 换成一行行从上往下的颜色。只有黑白两种的，黑用 `ink`，白用 `paper`（可以没有）。
    pub fn colors(
        &self,
        inks: &Inks,
        ink: [u8; 3],
        paper: Option<[u8; 3]>,
    ) -> Option<crate::pixels::Rgba> {
        let (w, h) = (self.w as usize, self.h as usize);
        let row = self.data.len() / h;
        let need = match (self.model, self.bpp) {
            (6, _) | (_, 1) => w.div_ceil(8),
            (5, _) => w,
            (_, 4) => w.div_ceil(2),
            (_, 24) => w * 3,
            (_, 32) => w * 4,
            _ => w,
        };
        if row < need {
            return None;
        }
        // 图片里写的颜色模式，编号和别处不同。
        let color = |value: [u8; 4]| {
            let model = match self.model {
                1 | 10 => 5,
                2 => 4,
                3 => 3,
                4 => 6,
                5 => 9,
                7 => 7,
                11 => 0x12,
                _ => 5,
            };
            inks.rgb(&Color {
                model,
                palette: 0,
                value,
            })
        };
        let palette: Vec<[u8; 3]> = self.palette.iter().map(|c| color(*c)).collect();
        let picked = |i: usize| {
            let last = palette.len().checked_sub(1);
            last.map_or([0; 3], |l| palette[i.min(l)])
        };
        let mut data = Vec::with_capacity(w * h * 4);
        for y in (0..h).rev() {
            let line = &self.data[y * row..][..row];
            for x in 0..w {
                let mut alpha = 255;
                let bit = || line[x / 8] >> (7 - x % 8) & 1;
                let c = match (self.model, self.bpp) {
                    (6, _) if bit() == 0 => ink,
                    (6, _) => paper.unwrap_or_else(|| {
                        alpha = 0;
                        [255; 3]
                    }),
                    (5, _) => [line[x]; 3],
                    (_, 1) if !palette.is_empty() => picked(bit().into()),
                    (_, 4) if !palette.is_empty() => {
                        picked((line[x / 2] >> (4 * (1 - x % 2)) & 15).into())
                    }
                    (_, 24) => color([line[x * 3], line[x * 3 + 1], line[x * 3 + 2], 0]),
                    (_, 32) => {
                        let p = &line[x * 4..][..4];
                        color([p[0], p[1], p[2], p[3]])
                    }
                    _ if !palette.is_empty() => picked(line[x].into()),
                    _ => return None,
                };
                if let Some(m) = &self.mask {
                    alpha = m[y * w + x];
                }
                data.extend([c[0], c[1], c[2], alpha]);
            }
        }
        Some(crate::pixels::Rgba {
            w: self.w,
            h: self.h,
            data,
        })
    }
}

/// 两种颜色的小图案：一个点一位，从最下面一行起。
#[derive(Clone)]
pub struct Dots {
    w: u32,
    h: u32,
    data: Vec<u8>,
}

impl Dots {
    /// 前面和 BMP 一样，点放在最后。
    pub fn read(r: &mut Bytes) -> Option<Dots> {
        if r.u32()? != 40 {
            return None;
        }
        let (w, h) = (r.u32()?, r.u32()?);
        r.skip(2)?;
        if r.u16()? != 1 || w == 0 || h == 0 || w > 4096 || h > 4096 {
            return None;
        }
        r.skip(4)?;
        let size = r.u32()? as usize;
        let data = r.b.get(r.b.len().checked_sub(size)?..)?.to_vec();
        (data.len() >= w.div_ceil(8) as usize * h as usize).then_some(Dots { w, h, data })
    }

    pub fn colors(&self, ink: [u8; 3], paper: [u8; 3]) -> crate::pixels::Rgba {
        let (w, h) = (self.w as usize, self.h as usize);
        let row = self.data.len() / h;
        let mut data = Vec::with_capacity(w * h * 4);
        for y in (0..h).rev() {
            for x in 0..w {
                let on = self.data[y * row + x / 8] >> (7 - x % 8) & 1 == 1;
                let [r, g, b] = if on { paper } else { ink };
                data.extend([r, g, b, 255]);
            }
        }
        crate::pixels::Rgba {
            w: self.w,
            h: self.h,
            data,
        }
    }
}
