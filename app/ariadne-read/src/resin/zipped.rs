//! 装在 ZIP 里的：一层一张 PNG，另有几份文字说明屏幕多大、每层多高。
//! Prusa 的 `.sl1`、`.sl1s`，Creation Workshop 一类的 `.cws`。

use std::collections::HashMap;
use std::io::{Cursor, Read};

use specular_decode::Result;
use zip::ZipArchive;

use super::{Pen, Stack};

/// 说明文字最多读多少；G 代码只看开头。
const WORDS: u64 = 4 << 20;
/// 一张图压缩着的最多多大。
const PICTURE: u64 = 256 << 20;

pub fn read(b: &[u8]) -> Result<Stack<'_>> {
    head(b).ok_or_else(crate::broken)
}

fn head(b: &[u8]) -> Option<Stack<'_>> {
    let mut zip = ZipArchive::new(Cursor::new(b)).ok()?;
    let mut own: HashMap<String, String> = HashMap::new();
    let mut layers: Vec<(String, usize)> = Vec::new();
    for i in 0..zip.len() {
        let mut f = zip.by_index(i).ok()?;
        let path = f.name().ok()?.replace('\\', "/").to_lowercase();
        let file = path.rsplit('/').next().unwrap_or("");
        if path.starts_with("thumbnail") || path.starts_with("preview") {
            continue;
        }
        if file.ends_with(".png") {
            // 层号在名字的末尾。
            let stem = file.trim_end_matches(".png");
            if stem.ends_with(|c: char| c.is_ascii_digit()) {
                layers.push((path.clone(), i));
            }
            continue;
        }
        let words = [".ini", ".conf", ".gcode", ".slicing"];
        if words.iter().any(|w| file.ends_with(w)) {
            let mut text = Vec::new();
            (&mut f).take(WORDS).read_to_end(&mut text).ok()?;
            settings(&String::from_utf8_lossy(&text), &mut own);
        }
    }
    layers.sort_by_key(|l| natural(&l.0));
    let layers: Vec<usize> = layers.into_iter().map(|l| l.1).collect();
    let first = picture(&zip, *layers.first()?)?;
    let (wide, tall) = (first.0, first.1);
    let word = |names: &[&str]| names.iter().find_map(|n| own.get(*n));
    let num = |names: &[&str]| {
        let v = word(names)?.split([',', ';', ' ']).next()?.parse::<f32>();
        v.ok().filter(|v| *v > 0.0)
    };
    // 屏幕多宽多高；竖着放的，图也是竖着的。
    let across = num(&["display_width"]).zip(num(&["display_pixels_x"]));
    let down = num(&["display_height"]).zip(num(&["display_pixels_y"]));
    let pixel = match (across, down) {
        (Some((w, x)), Some((h, y))) if wide == x as usize => [w / x, h / y],
        (Some((w, x)), Some((h, y))) => [h / y, w / x],
        _ => [
            1.0 / num(&["xppm", "pix per mm x", "dotspermmx"])?,
            1.0 / num(&["yppm", "pix per mm y", "dotspermmy"])?,
        ],
    };
    let step = num(&[
        "layer_height",
        "layerheight",
        "thickness",
        "layer thickness",
    ])?;
    // 不写的时候，Prusa 的机器是左右反着的。
    let flip = |k: &str, or: bool| word(&[k]).map_or(or, |v| v == "1");
    let prusa = across.is_some();
    let mirrored = flip("display_mirror_x", prusa) != flip("display_mirror_y", false);
    let count = layers.len();
    Some(Stack {
        wide,
        tall,
        pixel,
        heights: (1..=count).map(|i| i as f32 * step).collect(),
        mirrored,
        seconds: num(&["printtime"]).unwrap_or(0.0) as u32,
        machine: word(&["printermodel"]).cloned().unwrap_or_default(),
        layer: Box::new(move |i, pen| {
            let p = picture(&zip, *layers.get(i)?)?;
            ((p.0, p.1) == (wide, tall)).then(|| runs(&p.2, pen))
        }),
    })
}

/// `名字 = 值`；G 代码的注释里是 `;(名字 = 值 单位)`。
fn settings(text: &str, own: &mut HashMap<String, String>) {
    for l in text.lines() {
        let l = l.trim().trim_start_matches([';', '(', ' ']);
        let pair = match (l.split_once('='), l.strip_prefix('<')) {
            (_, Some(l)) => l
                .split_once('>')
                .map(|(k, v)| (k, v.split('<').next().unwrap_or(""))),
            (p, _) => p,
        };
        if let Some((k, v)) = pair {
            let v = v.trim().trim_end_matches(')').trim();
            own.entry(k.trim().to_lowercase())
                .or_insert_with(|| v.to_owned());
        }
    }
}

/// 名字里的数按大小排。
fn natural(s: &str) -> (String, u64) {
    let stem = s.trim_end_matches(".png");
    let digits = stem.len() - stem.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    let (head, n) = stem.split_at(stem.len() - digits);
    (head.to_owned(), n.parse().unwrap_or(u64::MAX))
}

/// 一张图换成 8 位灰度：宽、高、像素。
fn picture(zip: &ZipArchive<Cursor<&[u8]>>, i: usize) -> Option<(usize, usize, Vec<u8>)> {
    // 复制的只是目录的引用，几层同时读不用互相等。
    let mut zip = zip.clone();
    let mut b = Vec::new();
    zip.by_index(i)
        .ok()?
        .take(PICTURE)
        .read_to_end(&mut b)
        .ok()?;
    let mut d = png::Decoder::new(Cursor::new(&b[..]));
    d.set_transformations(png::Transformations::normalize_to_color8());
    let mut r = d.read_info().ok()?;
    let mut out = vec![0; r.output_buffer_size().filter(|n| *n < 1 << 31)?];
    let info = r.next_frame(&mut out).ok()?;
    let (w, h) = (info.width as usize, info.height as usize);
    let step = info.color_type.samples();
    if step > 1 {
        out = out.chunks_exact(step).map(|p| p[0]).collect();
    }
    out.truncate(w * h);
    Some((w, h, out))
}

fn runs(p: &[u8], pen: &mut Pen<'_>) {
    for r in p.chunk_by(|a, b| a == b) {
        pen.run(r.len(), r[0]);
    }
}
