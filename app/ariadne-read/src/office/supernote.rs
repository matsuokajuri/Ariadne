//! Supernote 的手写笔记（`.note`）：每页几个图层，各是一张压缩过的灰度图，叠起来就是一页。
//!
//! 文件最后四个字节指着目录，目录里写着每一页在哪里；说明都写成 `<名字:值>`。

use std::collections::HashMap;
use std::io::Read as _;
use std::sync::Arc;

use base64::Engine as _;
use serde_json::Value;
use specular_core::{CancelToken, Source};
use specular_decode::{DecodeError, Format, Result, Session};
use specular_drawpage::Image;

use crate::page::{Pages, Sheet, picture, session};

/// 一英寸 226 格的屏幕。
const SCALE: f32 = 72.0 / 226.0;
/// 没有画的地方。
const CLEAR: u8 = 0xFF;
const LAYERS: [&str; 5] = ["MAINLAYER", "LAYER1", "LAYER2", "LAYER3", "BGLAYER"];

pub fn sniff(b: &[u8]) -> bool {
    let new = b.get(4..).is_some_and(|b| b.starts_with(b"SN_FILE_VER_"));
    new || b.starts_with(b"SN_FILE_ASA_")
}

/// 一段说明：名字和值，同名的都留着。
#[derive(Clone, Debug, Default)]
struct Notes(Vec<(String, String)>);

impl Notes {
    fn get(&self, name: &str) -> Option<&str> {
        self.0.iter().find(|n| n.0 == name).map(|n| &*n.1)
    }

    fn at(&self, name: &str) -> Option<usize> {
        self.get(name)?.trim().parse().ok().filter(|v| *v > 0)
    }
}

/// `at` 处的一块：四个字节的长度，后面是内容。
fn block(b: &[u8], at: usize) -> Option<&[u8]> {
    let size = u32::from_le_bytes(*b.get(at..)?.first_chunk()?) as usize;
    b.get(at + 4..at.checked_add(4)?.checked_add(size)?)
}

fn notes(b: &[u8], at: usize) -> Option<Notes> {
    let text = String::from_utf8_lossy(block(b, at)?);
    let mut out = Vec::new();
    let mut s = &*text;
    while let Some((_, rest)) = s.split_once('<') {
        let Some((own, rest)) = rest.split_once('>') else {
            break;
        };
        if let Some((name, value)) = own.split_once(':') {
            out.push((name.to_owned(), value.to_owned()));
        }
        s = rest;
    }
    Some(Notes(out))
}

struct Book {
    source: Arc<Source>,
    pages: Vec<Notes>,
    size: [u32; 2],
    /// 后来的机器灰度写得更细。
    fine: bool,
}

pub fn open(source: &Arc<Source>) -> Result<Arc<dyn Session>> {
    let book = load(source)?;
    session(Arc::new(book), Arc::clone(source), Format::Jcamp)
}

fn load(source: &Arc<Source>) -> Result<Book> {
    let b = source.bytes();
    let from = if b.starts_with(b"SN_") { 12 } else { 16 };
    let version = b
        .get(from..from + 8)
        .and_then(|v| std::str::from_utf8(v).ok());
    let version: u32 = version.and_then(|v| v.parse().ok()).unwrap_or(0);
    let read = || {
        let last = u32::from_le_bytes(*b.last_chunk()?) as usize;
        let foot = notes(b, last)?;
        let head = foot.at("FILE_FEATURE").and_then(|at| notes(b, at));
        // 页的名字是 `PAGE1`、`PAGE2`……旧的都叫 `PAGE`。
        let mut at: Vec<(usize, usize)> = foot
            .0
            .iter()
            .filter_map(|(name, value)| {
                let n = name.strip_prefix("PAGE")?;
                let n = if n.is_empty() { 0 } else { n.parse().ok()? };
                Some((n, value.trim().parse().ok()?))
            })
            .collect();
        at.sort_by_key(|p| p.0);
        let pages = at.iter().filter_map(|p| notes(b, p.1));
        let kind = head.unwrap_or_default();
        Some((
            pages.collect::<Vec<_>>(),
            kind.get("APPLY_EQUIPMENT") == Some("N5"),
        ))
    };
    let (pages, large) = read().ok_or_else(crate::broken)?;
    if pages.is_empty() {
        return Err(crate::told(t!("文件不包含任何页面")));
    }
    Ok(Book {
        source: Arc::clone(source),
        pages,
        size: if large { [1920, 2560] } else { [1404, 1872] },
        fine: version >= 20_230_015,
    })
}

impl Book {
    /// 横着拿的，长宽换过来。
    fn room(&self, n: u32) -> [u32; 2] {
        let [w, h] = self.size;
        let turned = self
            .pages
            .get(n as usize)
            .and_then(|p| p.get("ORIENTATION"))
            .is_some_and(|o| matches!(o, "1090" | "1270"));
        if turned { [h, w] } else { [w, h] }
    }

    /// 一个图层的灰度，一点一个字节。
    fn layer(&self, at: usize, kind: &str, blank: bool, [w, h]: [u32; 2]) -> Option<Vec<u8>> {
        let own = block(self.source.bytes(), at)?;
        let many = w as usize * h as usize;
        match kind {
            "RATTA_RLE" => runs(own, many, self.fine, blank),
            "SN_ASA_COMPRESS" => packed(own),
            _ => None,
        }
    }

    /// 写了什么，和下面垫着的模板。
    fn compose(&self, n: u32, cancel: &CancelToken) -> Option<(Vec<u8>, Option<Image>)> {
        let page = self.pages.get(n as usize)?;
        let b = self.source.bytes();
        let [w, h] = self.room(n);
        let many = w as usize * h as usize;
        let mut out = vec![CLEAR; many];
        if let Some(at) = page.at("DATA") {
            let kind = page.get("PROTOCOL").unwrap_or("SN_ASA_COMPRESS");
            out = self.layer(at, kind, false, [w, h])?;
        }
        let order = page.get("LAYERSEQ").unwrap_or("MAINLAYER,BGLAYER");
        let shown = visible(page.get("LAYERINFO").unwrap_or_default());
        let mut below: Option<Image> = None;
        // 写在最前面的在最上面。
        for name in order.split(',').rev().map(str::trim) {
            if cancel.is_cancelled() {
                return None;
            }
            let Some(which) = LAYERS.iter().position(|l| *l == name) else {
                continue;
            };
            if shown.get(&which) == Some(&false) {
                continue;
            }
            let Some(own) = page.at(name).and_then(|at| notes(b, at)) else {
                continue;
            };
            let Some(at) = own.at("LAYERBITMAP") else {
                continue;
            };
            let style = page.get("PAGESTYLE").unwrap_or_default();
            if which == 4 && style.starts_with("user_") {
                // 自己放进去的模板是一张 PNG。
                below = block(b, at).and_then(crate::pixels::decode);
                continue;
            }
            let kind = own.get("LAYERPROTOCOL").unwrap_or("RATTA_RLE");
            let blank = which == 4 && style == "style_white";
            let Some(own) = self.layer(at, kind, blank, [w, h]) else {
                continue;
            };
            for (o, v) in out.iter_mut().zip(own) {
                if v != CLEAR {
                    *o = v;
                }
            }
        }
        Some((out, below))
    }
}

/// 哪些图层看得见；没有写到的都算看得见。
fn visible(s: &str) -> HashMap<usize, bool> {
    // 冒号会和 `<名字:值>` 混起来，写成了井号；也有整个用 base64 写的。
    let plain = s.replace('#', ":");
    let own = serde_json::from_str::<Value>(&plain).ok().or_else(|| {
        let b = base64::engine::general_purpose::STANDARD.decode(s.trim());
        serde_json::from_slice(&b.ok()?).ok()
    });
    let all = own.as_ref().and_then(Value::as_array);
    all.into_iter()
        .flatten()
        .filter_map(|l| {
            let back = l["isBackgroundLayer"].as_bool() == Some(true);
            let which = if back {
                4
            } else {
                usize::try_from(l["layerId"].as_u64()?).ok()?
            };
            Some((which, l["isVisible"].as_bool()?))
        })
        .collect()
}

/// 一种颜色是多深的灰。
fn grey(code: u8, fine: bool) -> u8 {
    match code {
        0x61 | 0x66 => 0,
        0x62 => CLEAR,
        0x65 => 0xFE,
        0x9D | 0x9E if fine => 0x9D,
        0xC9 | 0xCA if fine => 0xC9,
        0x63 if fine => 0x30,
        0x64 if fine => 0x50,
        0x63 | 0x67 => 0x9D,
        0x64 | 0x68 => 0xC9,
        v if fine => v,
        _ => CLEAR,
    }
}

/// 一对对的“颜色、多长”；长度最高一位是一的，和下一对接起来。
fn runs(b: &[u8], many: usize, fine: bool, blank: bool) -> Option<Vec<u8>> {
    let mut out: Vec<u8> = Vec::with_capacity(many);
    let mut held: Option<(u8, u8)> = None;
    let put = |out: &mut Vec<u8>, code: u8, n: usize| {
        let n = n.min(many - out.len());
        out.extend(std::iter::repeat_n(grey(code, fine), n));
    };
    let high = |v: u8| (usize::from(v & 0x7F) + 1) << 7;
    for &[code, n] in b.as_chunks::<2>().0 {
        if let Some((old, m)) = held.take() {
            if old == code {
                put(&mut out, code, 1 + usize::from(n) + high(m));
                continue;
            }
            put(&mut out, old, high(m));
        }
        match n {
            // 整页空白的，这个数短一些。
            0xFF => put(
                &mut out,
                code,
                if blank && b.len() == 0x140E {
                    0x400
                } else {
                    0x4000
                },
            ),
            0x80.. => held = Some((code, n)),
            _ => put(&mut out, code, usize::from(n) + 1),
        }
        if out.len() >= many {
            break;
        }
    }
    if let Some((code, m)) = held {
        let left = many - out.len();
        let fits = (0..8).rev().map(|k| (usize::from(m & 0x7F) + 1) << k);
        if let Some(n) = fits.into_iter().find(|n| *n <= left) {
            put(&mut out, code, n);
        }
    }
    // 差得太多的是坏了，差一点的补成空白。
    if out.len() < many / 2 {
        return None;
    }
    out.resize(many, CLEAR);
    Some(out)
}

/// 最早的 A5、A6：zlib 压缩的，一点两个字节，横着放。
fn packed(b: &[u8]) -> Option<Vec<u8>> {
    const W: usize = 1404;
    const H: usize = 1888;
    let mut all = Vec::new();
    let limit = (W * H * 2) as u64;
    flate2::read::ZlibDecoder::new(b)
        .take(limit)
        .read_to_end(&mut all)
        .ok()?;
    let dots = all.as_chunks::<2>().0;
    if dots.len() < W * H {
        return None;
    }
    let mut out = vec![CLEAR; W * 1872];
    for (y, row) in out.chunks_exact_mut(W).enumerate() {
        for (x, o) in row.iter_mut().enumerate() {
            // 顺时针转九十度：第几列来自倒数第几行。
            *o = match u16::from_le_bytes(dots[(W - 1 - x) * H + y]) {
                0 => 0,
                0x2104 => 0x9D,
                0xE1E2 => 0xC9,
                _ => CLEAR,
            };
        }
    }
    Some(out)
}

impl Pages for Book {
    fn count(&self) -> u32 {
        self.pages.len() as u32
    }

    fn size(&self, n: u32) -> (f32, f32) {
        let [w, h] = self.room(n);
        (w as f32 * SCALE, h as f32 * SCALE)
    }

    fn has_text(&self) -> bool {
        self.pages.iter().any(|p| p.at("RECOGNTEXT").is_some())
    }

    /// 机器认出来的字。
    fn raw(&self, n: u32) -> Option<String> {
        let at = self.pages.get(n as usize)?.at("RECOGNTEXT")?;
        let own = block(self.source.bytes(), at)?;
        let own = base64::engine::general_purpose::STANDARD.decode(own.trim_ascii());
        let v: Value = serde_json::from_slice(&own.ok()?).ok()?;
        let all = v["elements"].as_array()?.iter();
        let all = all.filter(|e| e["type"] == "Text");
        let all = all.filter_map(|e| e["label"].as_str());
        Some(all.collect::<Vec<_>>().join("\n"))
    }

    fn draw(&self, n: u32, cancel: &CancelToken) -> Result<Sheet> {
        let mut s = Sheet::new(self.size(n));
        let Some((ink, below)) = self.compose(n, cancel) else {
            return Err(match cancel.is_cancelled() {
                true => DecodeError::Cancelled,
                false => crate::broken(),
            });
        };
        let clear = below.is_some();
        let ink = ink.into_iter().flat_map(|v| {
            let a = if clear && v == CLEAR { 0 } else { 255 };
            [v, v, v, a]
        });
        let [across, down] = self.room(n);
        let ink = Image::from_rgba(across, down, ink.collect());
        let (w, h) = s.size;
        for p in below.into_iter().chain(ink) {
            s.marks.push(picture(&Arc::new(p), 0.0, 0.0, w, h));
        }
        Ok(s)
    }
}

#[cfg(test)]
mod tests;
