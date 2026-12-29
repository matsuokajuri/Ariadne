//! MediBang Paint、FireAlpaca 的画（`.mdp`）：一份 XML 说明有哪些图层，后面是切成小块压缩的像素。
//! 自己把图层叠起来，换成一张 PNG。文件里还有一张软件存的缩略图，用来核对先后有没有弄反。

use std::collections::HashMap;
use std::io::Read;
use std::ops::Range;
use std::sync::Arc;

use rayon::prelude::*;
use specular_blend::{Mode, PorterDuff, composite};
use specular_core::Source;
use specular_decode::{DecodeError, Format, Result, Session};

use crate::facts::{self, Facts};
use crate::office::xml::{El, parse};
use crate::pixels::Rgba;

/// 一块多宽多高。
const TILE: usize = 128;
/// 最多多少像素。
const LARGEST: usize = 400_000_000;
const DEEPEST: usize = 40;
/// 和缩略图差得比这多，就试试反过来叠。
const APART: f32 = 12.0;

pub fn sniff(b: &[u8]) -> bool {
    b.starts_with(b"mdipack")
}

/// 一个像素：颜色（没有乘过透明度），和有多不透明。
type Dot = ([f32; 3], f32);
const CLEAR: Dot = ([0.0; 3], 0.0);

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// 每点四个字节：蓝、绿、红、透明。
    Full,
    /// 每点一个字节、一位：都是同一种颜色，只说有多浓。
    Grey([f32; 3]),
    Bit([f32; 3]),
    Folder,
}

struct Layer {
    id: i64,
    parent: i64,
    kind: Kind,
    at: [i64; 2],
    size: [usize; 2],
    alpha: f32,
    mode: Mode,
    /// 文件夹：里面的直接叠在下面的上面。
    through: bool,
    shown: bool,
    /// 只画在下面那层画过的地方。
    clipped: bool,
    /// 第几列第几行的小块：怎么压缩的，在哪里。
    tiles: Tiles,
}

struct Art<'a> {
    b: &'a [u8],
    size: [usize; 2],
    /// 没有图层的地方。
    back: Dot,
    layers: Vec<Layer>,
}

fn word(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// 后面那一堆数据：名字和在哪里。
fn chunks(b: &[u8], mut at: usize) -> HashMap<String, (u32, Range<usize>)> {
    let mut all = HashMap::new();
    while b.get(at..at + 4) == Some(b"PAC ") {
        let field = |k: usize| word(b, at + 4 + k * 4);
        let (Some(whole), Some(packed), Some(size)) = (field(0), field(1), field(2)) else {
            break;
        };
        let Some(name) = b.get(at + 68..at + 132) else {
            break;
        };
        let name = name.split(|c| *c == 0).next().unwrap_or_default();
        let from = at + 132;
        let end = from.saturating_add(size as usize).min(b.len());
        all.insert(
            String::from_utf8_lossy(name).into_owned(),
            (packed, from..end),
        );
        // 长度写错了也往前走。
        at += (whole as usize).max(132);
    }
    all
}

/// 第几列、第几行的一块：怎么压的、在哪里。
type Tiles = HashMap<(u32, u32), (u32, Range<usize>)>;

fn tiles(b: &[u8], own: Range<usize>) -> Option<Tiles> {
    let mut all = HashMap::new();
    let own_end = own.end;
    let count = word(b, own.start)?;
    let mut at = own.start + 8;
    for _ in 0..count {
        let head = [0, 1, 2, 3].map(|k| word(b, at + k * 4));
        let [Some(x), Some(y), Some(kind), Some(size)] = head else {
            break;
        };
        let from = at + 16;
        let end = from.checked_add(size as usize)?;
        if end > own_end {
            break;
        }
        all.insert((x, y), (kind, from..end));
        at = own.start + (end - own.start).next_multiple_of(4);
    }
    Some(all)
}

fn colour(v: Option<&str>) -> [f32; 3] {
    let v = u32::from_str_radix(v.unwrap_or("0").trim_start_matches('#'), 16).unwrap_or(0);
    [16, 8, 0].map(|s| (v >> s & 0xFF) as f32 / 255.0)
}

/// 混合模式；看不懂的返回 `None`。
fn mode(name: &str) -> Option<Mode> {
    let name: String = (name.chars())
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    Some(match name.as_str() {
        "" | "normal" | "through" | "passthrough" | "pass" => Mode::Normal,
        "multiply" | "mul" => Mode::Multiply,
        "add" | "addition" | "lineardodge" => Mode::LinearDodge,
        "screen" => Mode::Screen,
        "overlay" => Mode::Overlay,
        "lighten" => Mode::Lighten,
        "darken" => Mode::Darken,
        "difference" => Mode::Difference,
        "exclusion" => Mode::Exclusion,
        "dodge" | "colordodge" => Mode::ColorDodge,
        "burn" | "colorburn" => Mode::ColorBurn,
        "linearburn" => Mode::LinearBurn,
        "softlight" => Mode::SoftLight,
        "hardlight" => Mode::HardLight,
        "vividlight" => Mode::VividLight,
        "linearlight" => Mode::LinearLight,
        "pinlight" => Mode::PinLight,
        "subtract" => Mode::Subtract,
        "hue" => Mode::Hue,
        "saturation" => Mode::Saturation,
        "color" | "colour" => Mode::Color,
        "luminosity" | "luminance" | "brightness" => Mode::Luminosity,
        _ => return None,
    })
}

/// FastLZ：前三位说抄几个，后面说从多远的地方抄；第一个字节还说是哪一种写法。
fn fastlz(b: &[u8], most: usize) -> Option<Vec<u8>> {
    let mut out: Vec<u8> = Vec::with_capacity(most);
    let second = match b.first()? >> 5 {
        0 => false,
        1 => true,
        _ => return None,
    };
    let mut at = 1;
    let mut ctrl = usize::from(b[0] & 31);
    let mut next = || {
        let v = b.get(at).copied().map(usize::from);
        at += 1;
        v
    };
    loop {
        if ctrl < 32 {
            for _ in 0..=ctrl {
                out.push(next()? as u8);
            }
        } else {
            let mut n = (ctrl >> 5) + 2;
            let far = (ctrl & 31) << 8;
            if n == 9 {
                loop {
                    let more = next()?;
                    n += more;
                    if !second || more != 255 {
                        break;
                    }
                }
            }
            let low = next()?;
            let mut back = far + low + 1;
            if second && low == 255 && far == 31 << 8 {
                back = (next()? << 8) + next()? + 8192;
            }
            let from = out.len().checked_sub(back)?;
            for i in 0..n {
                out.push(out[from + i]);
            }
        }
        if out.len() > most {
            return None;
        }
        match next() {
            Some(v) => ctrl = v,
            None => return Some(out),
        }
    }
}

fn zlib(b: &[u8], most: usize) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut all = flate2::read::ZlibDecoder::new(b).take(most as u64);
    all.read_to_end(&mut out).ok()?;
    Some(out)
}

impl Art<'_> {
    /// 图层在画布第 `rows` 行里的样子，画到 `out` 上（原来是透明的）。
    fn strip(&self, l: &Layer, rows: &Range<usize>, out: &mut [Dot]) {
        let wide = self.size[0] as i64;
        let bytes = match l.kind {
            Kind::Full => TILE * TILE * 4,
            Kind::Grey(_) => TILE * TILE,
            Kind::Bit(_) => TILE * TILE / 8,
            Kind::Folder => return,
        };
        let top = (rows.start as i64 - l.at[1]).max(0);
        let end = (rows.end as i64 - l.at[1]).min(l.size[1] as i64);
        if top >= end {
            return;
        }
        let side = TILE as i64;
        for ty in top / side..=(end - 1) / side {
            for tx in 0..l.size[0].div_ceil(TILE) as i64 {
                let left = l.at[0] + tx * side;
                if left >= wide || left + side <= 0 {
                    continue;
                }
                let Some((how, at)) = l.tiles.get(&(tx as u32, ty as u32)) else {
                    continue;
                };
                let packed = &self.b[at.clone()];
                let data = match how {
                    0 => zlib(packed, bytes),
                    1 => specular_gis::codec::snappy(packed, bytes).ok(),
                    2 => fastlz(packed, bytes),
                    _ => None,
                };
                let Some(data) = data.filter(|d| d.len() == bytes) else {
                    continue;
                };
                for y in (ty * side).max(top)..((ty + 1) * side).min(end) {
                    let row = (y - ty * side) as usize * TILE;
                    let to = (y + l.at[1] - rows.start as i64) * wide;
                    for x in 0..side.min(l.size[0] as i64 - tx * side) {
                        let on = left + x;
                        if !(0..wide).contains(&on) {
                            continue;
                        }
                        let i = row + x as usize;
                        let v = |k: usize| f32::from(data[i * 4 + k]) / 255.0;
                        out[(to + on) as usize] = match l.kind {
                            Kind::Full => ([v(2), v(1), v(0)], v(3)),
                            Kind::Grey(c) => (c, f32::from(data[i]) / 255.0),
                            Kind::Bit(c) => (c, f32::from(data[i / 8] >> (7 - i % 8) & 1)),
                            Kind::Folder => CLEAR,
                        };
                    }
                }
            }
        }
    }

    /// 把 `parent` 里的图层从下往上叠到 `on` 上。
    fn stack(&self, parent: i64, rows: &Range<usize>, turned: bool, on: &mut [Dot], depth: usize) {
        let mut own: Vec<&Layer> = (self.layers.iter())
            .filter(|l| l.parent == parent)
            .collect();
        if turned {
            own.reverse();
        }
        let mut i = 0;
        while i < own.len() {
            let base = own[i];
            i += 1;
            // 跟着它的、只画在它上面的几层。
            let from = i;
            while own.get(i).is_some_and(|l| l.clipped) {
                i += 1;
            }
            if !base.shown {
                continue;
            }
            let clips = own[from..i].iter().filter(|l| l.shown);
            let clips: Vec<_> = clips.collect();
            let alone = clips.is_empty() && base.alpha >= 1.0;
            if base.kind == Kind::Folder && base.through && alone {
                if depth < DEEPEST {
                    self.stack(base.id, rows, turned, on, depth + 1);
                }
                continue;
            }
            let mut made = self.whole(base, rows, turned, on.len(), depth);
            for l in clips {
                let top = self.whole(l, rows, turned, on.len(), depth);
                for (to, d) in made.iter_mut().zip(&top) {
                    if to.1 > 0.0 && d.1 > 0.0 {
                        let a = d.1 * l.alpha;
                        *to = composite(l.mode, PorterDuff::SourceAtop, to.0, to.1, d.0, a);
                    }
                }
            }
            for (to, d) in on.iter_mut().zip(&made) {
                if d.1 > 0.0 {
                    let a = d.1 * base.alpha;
                    *to = composite(base.mode, PorterDuff::SourceOver, to.0, to.1, d.0, a);
                }
            }
        }
    }

    /// 一个图层，或者一个文件夹叠好的样子。
    fn whole(
        &self,
        l: &Layer,
        rows: &Range<usize>,
        turned: bool,
        n: usize,
        depth: usize,
    ) -> Vec<Dot> {
        let mut out = vec![CLEAR; n];
        match l.kind {
            Kind::Folder if depth < DEEPEST => {
                self.stack(l.id, rows, turned, &mut out, depth + 1);
            }
            _ => self.strip(l, rows, &mut out),
        }
        out
    }

    fn drawn(&self, turned: bool) -> Rgba {
        let [w, h] = self.size;
        let mut data = vec![0u8; w * h * 4];
        data.par_chunks_mut(w * 4 * TILE)
            .enumerate()
            .for_each(|(k, out)| {
                let rows = k * TILE..(k * TILE + out.len() / (w * 4));
                let mut on = vec![self.back; out.len() / 4];
                self.stack(-1, &rows, turned, &mut on, 0);
                for (to, (c, a)) in out.as_chunks_mut::<4>().0.iter_mut().zip(&on) {
                    let v = |v: f32| (v * 255.0).round().clamp(0.0, 255.0) as u8;
                    *to = [v(c[0]), v(c[1]), v(c[2]), v(*a)];
                }
            });
        let (w, h) = (w as u32, h as u32);
        Rgba { w, h, data }
    }
}

/// 和缩略图平均差多少，0 到 255。
fn apart(p: &Rgba, thumb: &Rgba) -> f32 {
    let (w, h) = (thumb.w as usize, thumb.h as usize);
    let (pw, ph) = (p.w as usize, p.h as usize);
    let mut sum = 0.0;
    for (i, t) in thumb.data.as_chunks::<4>().0.iter().enumerate() {
        let (x, y) = (i % w, i / w);
        let at = ((2 * y + 1) * ph / (2 * h) * pw + (2 * x + 1) * pw / (2 * w)) * 4;
        // 都放在白底上比。
        let on = |v: &[u8], k: usize| {
            let a = f32::from(v[3]) / 255.0;
            f32::from(v[k]) * a + 255.0 * (1.0 - a)
        };
        let own = &p.data[at..at + 4];
        // 缩略图是蓝、绿、红、透明。
        sum += (0..3)
            .map(|k| (on(own, k) - on(t, 2 - k)).abs())
            .sum::<f32>();
    }
    sum / (w * h * 3) as f32
}

fn layer(e: &El, b: &[u8], all: &HashMap<String, (u32, Range<usize>)>) -> Layer {
    let whole = |n: &str| e.num(n).unwrap_or(0.0) as i64;
    let yes = |n: &str| e.flag(n) == Some(true);
    let name = e.at("mode").unwrap_or("");
    let ink = colour(e.at("color"));
    let kind = match e.at("type") {
        Some("folder") => Kind::Folder,
        Some("8bpp") => Kind::Grey(ink),
        Some("1bpp") => Kind::Bit(ink),
        _ => Kind::Full,
    };
    let own = e.at("bin").and_then(|n| all.get(n));
    Layer {
        id: whole("id"),
        parent: e.num("parentId").map_or(-1, |v| v as i64),
        kind,
        at: [whole("ofsx"), whole("ofsy")],
        size: [whole("width"), whole("height")].map(|v| v.clamp(0, 1 << 20) as usize),
        alpha: (e.num("alpha").unwrap_or(255.0) / 255.0).clamp(0.0, 1.0) as f32,
        mode: mode(name).unwrap_or(Mode::Normal),
        through: matches!(name, "through" | "pass"),
        shown: e.flag("visible") != Some(false) && !yes("masking"),
        clipped: yes("clipping"),
        tiles: own.and_then(|o| tiles(b, o.1.clone())).unwrap_or_default(),
    }
}

/// `None`：不是这种画。
pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let b = source.bytes();
    sniff(b).then(|| draw(source, b))
}

fn draw(source: &Arc<Source>, b: &[u8]) -> Result<Arc<dyn Session>> {
    let long = word(b, 12).ok_or_else(crate::broken)? as usize;
    let end = 20usize.saturating_add(long);
    let text = b.get(20..end).ok_or_else(crate::broken)?;
    let root = parse(&String::from_utf8_lossy(text)).ok_or_else(crate::broken)?;
    let size = ["width", "height"].map(|n| root.num(n).unwrap_or(0.0).max(0.0) as usize);
    let list = root.kid("Layers").ok_or_else(crate::broken)?;
    if size.contains(&0) {
        return Err(crate::broken());
    }
    if size[0].saturating_mul(size[1]) > LARGEST {
        return Err(DecodeError::TooLarge);
    }
    let all = chunks(b, end);
    let layers: Vec<Layer> = list.all("Layer").map(|e| layer(e, b, &all)).collect();
    let ground = ["bgColorR", "bgColorG", "bgColorB"];
    let ground = ground.map(|n| root.num(n).unwrap_or(255.0) as f32 / 255.0);
    let art = Art {
        b,
        size,
        back: match root.flag("checkerBG") {
            Some(false) => (ground, 1.0),
            _ => CLEAR,
        },
        layers,
    };
    let mut made = art.drawn(false);
    let thumb = root.kid("Thumb").and_then(|t| {
        let size = ["width", "height"].map(|n| t.num(n).unwrap_or(0.0) as usize);
        let n = size[0].checked_mul(size[1]).filter(|n| *n > 0)? * 4;
        let (packed, at) = all.get(t.at("bin")?)?;
        let own = &b[at.clone()];
        let data = match packed {
            1 => zlib(own, n)?,
            _ => own.get(..n)?.to_vec(),
        };
        (data.len() == n).then_some(Rgba {
            w: size[0] as u32,
            h: size[1] as u32,
            data,
        })
    });
    if let Some(t) = &thumb {
        let off = apart(&made, t);
        if off > APART {
            let other = art.drawn(true);
            if apart(&other, t) < off * 0.7 {
                made = other;
            }
        }
    }
    let png = crate::office::draw::png(&made).ok_or_else(crate::broken)?;
    let made = Arc::new(Source::from_vec(source.path().with_extension("png"), png));
    let elements = || list.all("Layer");
    let real = elements()
        .filter(|e| e.at("type") != Some("folder"))
        .count();
    let mut rows = vec![(t!("图层").to_owned(), real.to_string())];
    if let Some(d) = root.num("dpi").filter(|d| *d > 0.0) {
        rows.push((t!("分辨率").to_owned(), format!("{d} dpi")));
    }
    facts::put(
        &made,
        Facts {
            title: t!("图层").to_owned(),
            rows,
        },
    );
    let mut told = Vec::new();
    if elements().any(|e| mode(e.at("mode").unwrap_or("")).is_none()) {
        told.push(t!("部分图层的混合模式不受支持，已按正常模式显示").to_owned());
    }
    if elements().any(|e| e.flag("masking") == Some(true)) {
        told.push(t!("图层效果未显示").to_owned());
    }
    let drawn = |e: &El| match e.at("type") {
        Some("folder") => true,
        _ => e.at("bin").is_some_and(|n| all.contains_key(n)),
    };
    if !elements().all(drawn) {
        told.push(t!("部分图层缺少数据").to_owned());
    }
    if !told.is_empty() {
        crate::remarks::put(&made, told);
    }
    crate::registry().open_as(made, Format::Png)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn packed(b: &[u8]) -> Vec<u8> {
        let mut e = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        e.write_all(b).unwrap();
        e.finish().unwrap()
    }

    /// FastLZ 第一种写法：全是原样的。
    fn plain_lz(b: &[u8]) -> Vec<u8> {
        let mut o = Vec::new();
        for c in b.chunks(32) {
            o.push(c.len() as u8 - 1);
            o.extend(c);
        }
        o
    }

    fn chunk(name: &str, data: &[u8]) -> Vec<u8> {
        let mut o = b"PAC ".to_vec();
        let n = data.len() as u32;
        for v in [n + 132, 0, n, n] {
            o.extend(v.to_le_bytes());
        }
        o.extend([0; 48]);
        let mut own = name.as_bytes().to_vec();
        own.resize(64, 0);
        o.extend(own);
        o.extend(data);
        o
    }

    fn one_tile(kind: u32, data: &[u8]) -> Vec<u8> {
        let mut o = Vec::new();
        for v in [1, 128, 0, 0, kind, data.len() as u32] {
            o.extend(u32::to_le_bytes(v));
        }
        o.extend(data);
        while o.len() % 4 > 0 {
            o.push(0);
        }
        o
    }

    fn file(layers: &str, thumb: [u8; 4]) -> Vec<u8> {
        let xml = format!(
            "<?xml version=\"1.0\"?><Mdiapp width=\"8\" height=\"4\" dpi=\"350\" checkerBG=\"true\"><Thumb width=\"2\" height=\"1\" bin=\"thumb\"/><Layers active=\"0\">{layers}</Layers></Mdiapp>"
        );
        let red = [0u8, 0, 255, 255].repeat(TILE * TILE);
        let blue = [255u8, 0, 0, 255].repeat(TILE * TILE);
        let half = vec![128u8; TILE * TILE];
        let bits = vec![0xF0u8; TILE * TILE / 8];
        let mut bin = chunk("red", &one_tile(0, &packed(&red)));
        bin.extend(chunk("blue", &one_tile(2, &plain_lz(&blue))));
        bin.extend(chunk("half", &one_tile(0, &packed(&half))));
        bin.extend(chunk("bits", &one_tile(0, &packed(&bits))));
        bin.extend(chunk("thumb", &thumb.repeat(2)));
        let mut o = b"mdipack \0\0\0\0".to_vec();
        o.extend((xml.len() as u32).to_le_bytes());
        o.extend((bin.len() as u32).to_le_bytes());
        o.extend(xml.as_bytes());
        o.extend(bin);
        o
    }

    fn seen(b: &[u8]) -> Vec<[u8; 4]> {
        let s = open(&Arc::new(Source::from_vec("a.mdp", b.to_vec())));
        let s = s.unwrap().unwrap();
        let p = crate::pixels::decode_rgba("a.png", s.source().bytes()).unwrap();
        assert_eq!((p.w, p.h), (8, 4));
        p.data.as_chunks::<4>().0.to_vec()
    }

    #[test]
    fn layers_on_layers() {
        let l = |bin: &str, more: &str| {
            format!(
                "<Layer width=\"8\" height=\"4\" alpha=\"255\" visible=\"true\" bin=\"{bin}\" id=\"1\" parentId=\"-1\" type=\"32bpp\" {more}/>"
            )
        };
        // 蓝的往右挪了两格；上面一层只画在蓝的上面，画了左边四格里的。
        let clip = "<Layer width=\"8\" height=\"4\" alpha=\"255\" visible=\"true\" clipping=\"true\" bin=\"bits\" color=\"FF00FF00\" parentId=\"-1\" type=\"1bpp\"/>";
        let text = l("red", "") + &l("blue", "ofsx=\"2\" mode=\"normal\"") + clip;
        let (r, g, u) = ([255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]);
        let p = seen(&file(&text, [255, 0, 0, 255]));
        assert_eq!(p[..8], [r, r, g, g, u, u, u, u]);
        // 缩略图说红的在上面：反过来叠。
        let p = seen(&file(&(l("red", "") + &l("blue", "")), [0, 0, 255, 255]));
        assert_eq!(p[0], r);
        // 文件夹里的一半浓的，正片叠底。
        let folder = "<Layer type=\"folder\" id=\"7\" parentId=\"-1\" visible=\"true\" mode=\"multiply\" alpha=\"255\"/><Layer type=\"8bpp\" width=\"8\" height=\"4\" bin=\"half\" color=\"FF000000\" id=\"8\" parentId=\"7\" visible=\"true\" alpha=\"255\"/>";
        let p = seen(&file(&(l("red", "") + folder), [0, 0, 127, 255]));
        assert_eq!(p[0], [127, 0, 0, 255]);
        // 看不见的、断在半路的。
        let hidden = l("red", "").replace("\"true\"", "\"false\"");
        assert_eq!(seen(&file(&hidden, [0; 4]))[0], [0; 4]);
        let whole = file(&text, [255, 0, 0, 255]);
        for n in 0..whole.len() / 8 {
            let _ = open(&Arc::new(Source::from_vec(
                "a.mdp",
                whole[..n * 8].to_vec(),
            )));
        }
    }

    #[test]
    fn repeats() {
        // 三个原样的，再往回数三个抄七个。
        assert_eq!(fastlz(b"\x02abc\xA0\x02", 99).unwrap(), b"abcabcabca");
        // 第二种写法：长度可以接着加。
        let long = fastlz(b"\x20a\xE0\xFF\x01\x00", 999).unwrap();
        assert_eq!(long.len(), 1 + 9 + 256);
        assert!(fastlz(b"\x00a\x20\x05", 99).is_none());
    }
}
