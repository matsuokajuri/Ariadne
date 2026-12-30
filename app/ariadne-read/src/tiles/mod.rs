//! 游戏地图：LDtk 的 `.ldtk`，Tiled 的 `.tmx`、`.tmj`。一关一页，图块从旁边的图里一块一块剪出来
//! 铺上，图块之间的图形和名字照编辑器里的样子画。

mod ldtk;
mod tiled;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use ariadne_lang::{grouped, list, t, tf};
use rayon::prelude::*;
use specular_core::{CancelToken, Source};
use specular_decode::{ContentsEntry, Format, Result, Session};
use specular_drawpage::kurbo::{Affine, BezPath, Stroke};
use specular_drawpage::{Image, Op, Paint};

use crate::facts::{self, Facts};
use crate::page::{Mark, Pages, Rgba as Color, Sheet, session, shifted};
use crate::pixels::Rgba;
use crate::typeset::{Look, setter};

/// 合成的画面长边最多这么多像素；小的地图放大几倍再铺，一格一格才清楚。
const LONG: f64 = 6144.0;
const FINE: f64 = 3072.0;
/// 旁边的文件最多读这么大。
const LARGE: u64 = 256 << 20;

pub fn is_tiled(b: &[u8]) -> bool {
    tiled::sniff(b)
}

pub fn open(source: &Arc<Source>) -> Result<Arc<dyn Session>> {
    let own = match crate::extension(source.path()).as_str() {
        "ldtk" => ldtk::read(source),
        _ => tiled::read(source),
    };
    let own = own.ok_or_else(crate::broken)?;
    if own.levels.is_empty() {
        return Err(crate::told(t!("地图中没有内容")));
    }
    let title = t!("游戏地图").to_owned();
    let rows = own.about.iter().filter(|r| !r.1.is_empty());
    let rows = rows.map(|(k, v)| ((*k).to_owned(), v.clone())).collect();
    facts::put(source, Facts { title, rows });
    session(Arc::new(own), Arc::clone(source), Format::Jcamp)
}

/// 旁边的文件：只认写成相对路径的，网上的、别的电脑上的不去读。
fn near(own: &Path, rel: &str) -> Option<PathBuf> {
    if rel.is_empty() || rel.contains([':', '\0']) || rel.starts_with(['/', '\\']) {
        return None;
    }
    let path = own.parent()?.join(rel);
    let last = path.file_name()?.to_string_lossy();
    (!crate::site::device(&last)).then_some(path)
}

fn bytes(path: &Path) -> Option<Vec<u8>> {
    let meta = std::fs::metadata(path).ok()?;
    let good = meta.is_file() && meta.len() <= LARGE;
    good.then(|| std::fs::read(path).ok())?
}

/// 用到的图，用到时才解开。
#[derive(Default)]
struct Pictures {
    all: Vec<Picture>,
    known: HashMap<PathBuf, usize>,
}

struct Picture {
    path: PathBuf,
    /// 当成透明的颜色。
    clear: Option<[u8; 3]>,
    held: OnceLock<Option<Rgba>>,
}

impl Pictures {
    fn add(&mut self, path: PathBuf, clear: Option<[u8; 3]>) -> usize {
        *self.known.entry(path).or_insert_with_key(|path| {
            self.all.push(Picture {
                path: path.clone(),
                clear,
                held: OnceLock::new(),
            });
            self.all.len() - 1
        })
    }

    fn get(&self, n: usize) -> Option<&Rgba> {
        let own = self.all.get(n)?;
        let made = own.held.get_or_init(|| {
            let name = own.path.file_name()?.to_string_lossy();
            let mut p = crate::pixels::decode_rgba(&name, &bytes(&own.path)?)?;
            if let Some(clear) = own.clear {
                for c in p.data.as_chunks_mut::<4>().0 {
                    if c[..3] == clear {
                        c[3] = 0;
                    }
                }
            }
            Some(p)
        });
        made.as_ref()
    }

    fn lost(&self) -> Vec<String> {
        let gone = self.all.iter().filter(|p| !p.path.is_file());
        let name = |p: &Picture| p.path.file_name().map(|n| n.to_string_lossy().into_owned());
        gone.filter_map(name).collect()
    }
}

/// 图块怎么翻：左右、上下、沿对角线。
const ACROSS: u8 = 1;
const DOWN: u8 = 2;
const TURN: u8 = 4;

/// 一块图：哪张图的哪一块，放在哪、多大。
#[derive(Clone, Copy, Debug, PartialEq)]
struct Tile {
    set: usize,
    from: [i32; 4],
    to: [f64; 4],
    flip: u8,
    opacity: f32,
}

/// 从下往上画的东西。
#[derive(Clone)]
enum Thing {
    Tile(Tile),
    Mark(Mark),
}

#[derive(Default)]
struct Level {
    name: String,
    size: (f64, f64),
    back: Option<Color>,
    things: Vec<Thing>,
}

#[derive(Default)]
struct Maps {
    levels: Vec<Level>,
    pictures: Pictures,
    about: Vec<(&'static str, String)>,
    /// 没有找到的别的文件。
    lost: Vec<String>,
}

/// `#RRGGBB`、`#AARRGGBB`，前面的井号可以没有。
fn color(s: &str) -> Option<Color> {
    let s = s.trim().trim_start_matches('#');
    let v = u32::from_str_radix(s, 16).ok()?;
    let [a, r, g, b] = v.to_be_bytes();
    match s.len() {
        6 => Some([r, g, b, 255]),
        8 => Some([r, g, b, a]),
        _ => None,
    }
}

fn faint(c: Color, k: f64) -> Color {
    [c[0], c[1], c[2], (f64::from(c[3]) * k) as u8]
}

/// 一个图形：淡淡地填上，描一圈边。
fn shape(path: BezPath, c: Color, filled: bool, out: &mut Vec<Thing>) {
    if filled {
        out.push(Thing::Mark(Mark::Op(Op::Fill {
            path: path.clone(),
            even_odd: false,
            paint: Paint::Solid(faint(c, 0.25)),
        })));
    }
    out.push(Thing::Mark(Mark::Op(Op::Stroke {
        path,
        stroke: Stroke::new(1.0),
        paint: Paint::Solid(c),
    })));
}

/// 图形的名字，写在左上角的上面。
fn label(text: &str, (x, y): (f64, f64), size: f32, c: Color, out: &mut Vec<Thing>) {
    if text.is_empty() {
        return;
    }
    // 深浅不一的画面上都看得清：先写一遍黑的垫在下面。
    for (d, c) in [(0.5, [0, 0, 0, 200]), (0.0, c)] {
        let l = setter().plain(text, &Look::new(size).color(c));
        let marks = shifted(l.marks, x as f32 + d, y as f32 + d);
        out.extend(marks.into_iter().map(Thing::Mark));
    }
}

/// 一块图贴到画面的 `band` 这几行里；缩小的取平均，放大的一格还是一格。
fn stamp(band: &mut [u8], wide: usize, top: i64, p: &Rgba, t: &Tile, scale: f64) {
    let [sx, sy, sw, sh] = t.from.map(i64::from);
    let high = (band.len() / 4 / wide.max(1)) as i64;
    let (x0, y0) = (t.to[0] * scale, t.to[1] * scale);
    let (x1, y1) = (x0 + t.to[2] * scale, y0 + t.to[3] * scale);
    let [x0, y0, x1, y1] = [x0, y0, x1, y1].map(|v| v.round() as i64);
    let (w, h) = (x1 - x0, y1 - y0);
    if w <= 0 || h <= 0 || sw <= 0 || sh <= 0 {
        return;
    }
    // 画面上从左往右、从上往下数第几份，对着图里的哪几个像素。
    let part = |i: i64, n: i64, long: i64| {
        let a = i * long / n;
        (a, ((i + 1) * long / n).max(a + 1))
    };
    for y in y0.max(top)..y1.min(top + high) {
        for x in x0.max(0)..x1.min(wide as i64) {
            let (mut i, mut j) = (x - x0, y - y0);
            if t.flip & ACROSS != 0 {
                i = w - 1 - i;
            }
            if t.flip & DOWN != 0 {
                j = h - 1 - j;
            }
            let ((a, b), (c, d)) = match t.flip & TURN != 0 {
                true => (part(j, h, sw), part(i, w, sh)),
                false => (part(i, w, sw), part(j, h, sh)),
            };
            let (mut sum, mut n) = ([0u32; 4], 0u32);
            for v in c..d {
                for u in a..b {
                    let (px, py) = (sx + u, sy + v);
                    n += 1;
                    if px < 0 || py < 0 || px >= i64::from(p.w) || py >= i64::from(p.h) {
                        continue;
                    }
                    let at = (py as usize * p.w as usize + px as usize) * 4;
                    let s = &p.data[at..at + 4];
                    let alpha = u32::from(s[3]);
                    for k in 0..3 {
                        sum[k] += u32::from(s[k]) * alpha;
                    }
                    sum[3] += alpha;
                }
            }
            if sum[3] == 0 {
                continue;
            }
            let alpha = sum[3] as f32 / n as f32 / 255.0 * t.opacity;
            let at = ((y - top) as usize * wide + x as usize) * 4;
            let to = &mut band[at..at + 4];
            let under = f32::from(to[3]) / 255.0;
            let whole = alpha + under * (1.0 - alpha);
            for k in 0..3 {
                let own = sum[k] as f32 / sum[3] as f32;
                let old = f32::from(to[k]) * under * (1.0 - alpha);
                to[k] = ((own * alpha + old) / whole).round() as u8;
            }
            to[3] = (whole * 255.0).round() as u8;
        }
    }
}

impl Maps {
    /// 接连的几块图合成一张。
    fn together(&self, level: &Level, tiles: &[Tile], cancel: &CancelToken) -> Option<Mark> {
        let long = level.size.0.max(level.size.1);
        let scale = match long > LONG {
            true => LONG / long,
            false => (FINE / long).floor().clamp(1.0, 4.0),
        };
        let wide = (level.size.0 * scale).ceil().max(1.0) as usize;
        let high = (level.size.1 * scale).ceil().max(1.0) as usize;
        let mut data = vec![0u8; wide * high * 4];
        let rows = high.div_ceil(rayon::current_num_threads().max(1)).max(16);
        let bands = data.par_chunks_mut(rows * wide * 4).enumerate();
        bands.for_each(|(i, band)| {
            for t in tiles {
                if cancel.is_cancelled() {
                    return;
                }
                if let Some(p) = self.pictures.get(t.set) {
                    stamp(band, wide, (i * rows) as i64, p, t, scale);
                }
            }
        });
        let image = Image::from_rgba(wide as u32, high as u32, data)?;
        Some(Mark::Op(Op::Image {
            image: Arc::new(image),
            transform: Affine::scale(1.0 / scale),
            opacity: 1.0,
        }))
    }
}

impl Pages for Maps {
    fn count(&self) -> u32 {
        self.levels.len() as u32
    }

    fn size(&self, n: u32) -> (f32, f32) {
        let own = self.levels[n as usize].size;
        (own.0 as f32, own.1 as f32)
    }

    fn contents(&self) -> Vec<ContentsEntry> {
        if self.levels.len() < 2 {
            return Vec::new();
        }
        let all = self.levels.iter().enumerate();
        all.map(|(i, l)| ContentsEntry {
            title: l.name.as_str().into(),
            depth: 0,
            page: Some(i as u32),
        })
        .collect()
    }

    fn name(&self, n: u32) -> Option<String> {
        let own = &self.levels[n as usize].name;
        (!own.is_empty()).then(|| own.clone())
    }

    fn has_text(&self) -> bool {
        true
    }

    fn describe(&self) -> String {
        tf!("游戏地图，{n} 张", n = self.levels.len())
    }

    fn torn(&self) -> Vec<String> {
        let mut lost = self.pictures.lost();
        lost.extend(self.lost.iter().cloned());
        lost.sort();
        lost.dedup();
        if lost.is_empty() {
            return Vec::new();
        }
        vec![tf!("缺少贴图：{files}", files = list(&lost))]
    }

    fn draw(&self, n: u32, cancel: &CancelToken) -> Result<Sheet> {
        let level = &self.levels[n as usize];
        let mut s = Sheet::new(self.size(n));
        s.back = level.back.unwrap_or([255, 255, 255, 255]);
        let mut tiles = Vec::new();
        for t in &level.things {
            match t {
                Thing::Tile(t) => tiles.push(*t),
                Thing::Mark(m) => {
                    if !tiles.is_empty() {
                        s.marks.extend(self.together(level, &tiles, cancel));
                        tiles.clear();
                    }
                    s.marks.push(m.clone());
                }
            }
        }
        if !tiles.is_empty() {
            s.marks.extend(self.together(level, &tiles, cancel));
        }
        Ok(s)
    }
}

fn count(n: usize) -> String {
    grouped(n as u64)
}

#[cfg(test)]
mod tests;
