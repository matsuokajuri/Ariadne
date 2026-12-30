//! 绘图软件的预设，一格一个摆在样张上：笔刷（Photoshop 的 `.abr`，Procreate 的 `.brush`、
//! `.brushset`，Krita 的 `.bundle`）、形状（`.csh`）、渐变（`.grd`）。
//! 色卡（`.acb`、Procreate 的 `.swatches`、Paint Shop Pro 和 Windows 的 `.pal`）换成上游认识的写法，交给它显示。

mod brushes;
mod colours;
mod gradients;
mod shapes;

use std::sync::Arc;

use ariadne_lang::{grouped, t, tf};
use specular_core::{CancelToken, Source};
use specular_decode::{Format, Result, Session};
use specular_drawpage::kurbo::{Affine, BezPath, Rect, Shape as _};
use specular_drawpage::{Image, Op, Paint, Point, Stop};

use crate::facts::{self, Facts};
use crate::page::{Mark, Pages, Rgba, Sheet, picture, session, shifted};
use crate::typeset::{Look, setter};

const SIZE: (f32, f32) = (900.0, 640.0);
const EDGE: f32 = 36.0;
const INK: Rgba = [30, 34, 42, 255];
const SOFT: Rgba = [118, 124, 136, 255];
const RULE: Rgba = [228, 231, 236, 255];
/// 图片最多用这么多像素的边，再放大也看不出更多。
const SHARP: u32 = 640;

/// 一格里画什么。
enum Own {
    /// 一张图片，底下衬什么颜色。
    Picture(Vec<u8>, Option<Rgba>),
    /// Photoshop 的笔尖：深的地方颜色浓。
    Tip(brushes::Tip),
    /// 圆的笔尖：多硬（0 到 1）、扁成几分之几、转了几度。
    Round([f64; 3]),
    Shape(BezPath),
    Ramp(Vec<Stop>),
    /// 画不出来的，只写名字。
    None,
}

struct Tile {
    name: String,
    note: String,
    own: Own,
}

struct Tiles {
    all: Vec<Tile>,
    source: Arc<Source>,
    /// 一行几格，一格里图有多高。
    columns: usize,
    high: f32,
}

/// 是不是这里管的。
pub fn is(b: &[u8], ext: &str) -> bool {
    match ext {
        "abr" => brushes::is_adobe(b),
        "grd" => b.starts_with(b"8BGR"),
        "csh" => b.starts_with(b"cush"),
        "acb" => b.starts_with(b"8BCB"),
        "pal" => colours::is_table(b),
        "brush" | "brushset" | "swatches" | "bundle" => b.starts_with(b"PK"),
        _ => false,
    }
}

pub fn open(source: &Arc<Source>, ext: &str) -> Result<Arc<dyn Session>> {
    let b = source.bytes();
    if matches!(ext, "acb" | "swatches" | "pal") {
        let own = match ext {
            "acb" => colours::adobe(b),
            "pal" => colours::table(b),
            _ => colours::procreate(b),
        };
        let own = own.ok_or_else(crate::broken)?;
        let own = Source::from_vec(source.path().with_extension("aco"), own);
        return crate::registry().open_as(Arc::new(own), Format::PhotoshopSwatches);
    }
    let mut told = Vec::new();
    let all = match ext {
        "abr" => brushes::adobe(b),
        "grd" => gradients::read(b, &mut told)?,
        "csh" => shapes::read(b),
        "bundle" => brushes::krita(b),
        _ => brushes::procreate(b),
    };
    let all = all.ok_or_else(crate::broken)?;
    if all.is_empty() {
        return Err(crate::told(t!("文件中没有可显示的预设")));
    }
    facts::put(
        source,
        Facts {
            title: t!("预设").to_owned(),
            rows: vec![(t!("预设数量").to_owned(), grouped(all.len() as u64))],
        },
    );
    crate::remarks::put(source, told);
    let (columns, high) = if ext == "grd" { (3, 60.0) } else { (6, 104.0) };
    let tiles = Tiles {
        all,
        source: Arc::clone(source),
        columns,
        high,
    };
    session(
        Arc::new(tiles),
        Arc::clone(source),
        Format::PhotoshopSwatches,
    )
}

impl Tiles {
    /// 一格占多大。
    fn cell(&self) -> (f32, f32) {
        let wide = (SIZE.0 - 2.0 * EDGE) / self.columns as f32;
        (wide, self.high + 42.0)
    }

    fn rows(&self) -> usize {
        ((SIZE.1 - 2.0 * EDGE) / self.cell().1) as usize
    }

    fn page(&self) -> usize {
        self.columns * self.rows()
    }
}

/// 写一行字，放不下的截断；`x` 是中间。
fn write(s: &mut Sheet, text: &str, look: &Look, (x, y): (f32, f32), wide: f32) {
    let mut chars: Vec<char> = text.chars().take(200).collect();
    let mut l = setter().plain(&chars.iter().collect::<String>(), look);
    while l.width > wide && chars.len() > 1 {
        let keep = (chars.len() as f32 * wide / l.width) as usize;
        chars.truncate(keep.min(chars.len() - 1).max(1));
        let short: String = chars.iter().chain(&['…']).collect();
        l = setter().plain(&short, look);
    }
    let left = x - l.width / 2.0;
    s.marks.extend(shifted(l.marks, left, y));
}

impl Pages for Tiles {
    fn count(&self) -> u32 {
        self.all.len().div_ceil(self.page()) as u32
    }

    fn size(&self, _: u32) -> (f32, f32) {
        SIZE
    }

    fn has_text(&self) -> bool {
        true
    }

    fn describe(&self) -> String {
        tf!("预设数量：{n}", n = self.all.len())
    }

    fn raw(&self, n: u32) -> Option<String> {
        let own = self.all.iter().skip(n as usize * self.page());
        let own = own.take(self.page()).map(|t| &*t.name);
        Some(own.collect::<Vec<_>>().join("\n"))
    }

    fn draw(&self, n: u32, cancel: &CancelToken) -> Result<Sheet> {
        let mut s = Sheet::new(SIZE);
        let name = Look::new(11.0).color(INK);
        let small = Look::new(9.0).color(SOFT);
        let (wide, tall) = self.cell();
        let own = self.all.iter().skip(n as usize * self.page());
        for (i, t) in own.take(self.page()).enumerate() {
            if cancel.is_cancelled() {
                break;
            }
            let x = EDGE + (i % self.columns) as f32 * wide;
            let y = EDGE + (i / self.columns) as f32 * tall;
            let room = Rect::new(
                f64::from(x + 6.0),
                f64::from(y),
                f64::from(x + wide - 6.0),
                f64::from(y + self.high),
            );
            self.put(&mut s, &t.own, room);
            let middle = x + wide / 2.0;
            write(
                &mut s,
                &t.name,
                &name,
                (middle, y + self.high + 16.0),
                wide - 10.0,
            );
            write(
                &mut s,
                &t.note,
                &small,
                (middle, y + self.high + 29.0),
                wide - 10.0,
            );
        }
        Ok(s)
    }
}

/// 图片放在框的正中，不放大过头。
fn placed(s: &mut Sheet, image: Image, room: Rect, most: f64) {
    let (w, h) = (f64::from(image.width), f64::from(image.height));
    let k = (room.width() / w).min(room.height() / h).min(most);
    let (w, h) = (w * k, h * k);
    let c = room.center();
    s.marks.push(picture(
        &Arc::new(image),
        (c.x - w / 2.0) as f32,
        (c.y - h / 2.0) as f32,
        w as f32,
        h as f32,
    ));
}

fn filled(path: BezPath, paint: Paint) -> Mark {
    Mark::Op(Op::Fill {
        path,
        even_odd: true,
        paint,
    })
}

impl Tiles {
    fn put(&self, s: &mut Sheet, own: &Own, room: Rect) {
        match own {
            Own::Picture(b, back) => {
                if let Some(c) = back {
                    let path = room.to_rounded_rect(6.0).to_path(0.1);
                    s.marks.push(filled(path, Paint::Solid(*c)));
                }
                if let Some(p) = crate::pixels::decode(b) {
                    placed(s, p, room.inset(-4.0), 1.0);
                }
            }
            Own::Tip(t) => {
                if let Some(p) = t.image(self.source.bytes()) {
                    placed(s, p, room.inset(-4.0), 1.0);
                }
            }
            Own::Round([hard, flat, angle]) => {
                let r = room.height() * 0.4;
                let at = Affine::translate(room.center().to_vec2())
                    * Affine::rotate(-angle.to_radians())
                    * Affine::scale_non_uniform(r, r * flat.clamp(0.02, 1.0));
                let dot = |offset: f64, a: u8| Stop {
                    offset: offset as f32,
                    color: [20, 20, 22, a],
                };
                let path =
                    at * specular_drawpage::kurbo::Circle::new((0.0, 0.0), 1.0).to_path(1e-3);
                let stops = vec![dot(0.0, 255), dot(hard.clamp(0.0, 0.98), 255), dot(1.0, 0)];
                s.marks.push(filled(
                    path,
                    Paint::Radial {
                        transform: at,
                        stops,
                    },
                ));
            }
            Own::Shape(path) => {
                let b = path.bounding_box();
                let k = (room.width() / b.width()).min(room.height() / b.height());
                if k.is_finite() {
                    let k = k * 0.92;
                    let at = Affine::translate(room.center().to_vec2())
                        * Affine::scale(k)
                        * Affine::translate(-b.center().to_vec2());
                    s.marks
                        .push(filled(at * path.clone(), Paint::Solid([44, 50, 62, 255])));
                }
            }
            Own::Ramp(stops) => {
                // 透明的地方露出棋盘格。
                let mut board = BezPath::new();
                let (across, down) = (
                    (room.width() / 8.0) as usize,
                    (room.height() / 8.0) as usize,
                );
                for i in 0..=across * (down + 1) {
                    let (c, r) = (i % (across + 1), i / (across + 1));
                    if (c + r) % 2 == 0 {
                        let (x, y) = (room.x0 + c as f64 * 8.0, room.y0 + r as f64 * 8.0);
                        let own = Rect::new(x, y, x + 8.0, y + 8.0).intersect(room);
                        board.extend(own.to_path(0.1));
                    }
                }
                s.marks
                    .push(filled(board, Paint::Solid([214, 217, 222, 255])));
                s.marks.push(filled(
                    room.to_path(0.1),
                    Paint::Linear {
                        start: Point::new(room.x0, 0.0),
                        end: Point::new(room.x1, 0.0),
                        stops: stops.clone(),
                    },
                ));
            }
            Own::None => {
                let (x, y) = (room.x0 as f32, room.center().y as f32);
                let to = (room.x1 as f32, y);
                s.marks.push(crate::page::line((x, y), to, 0.6, &[], RULE));
            }
        }
    }
}

/// 大端的数。
struct Take<'a>(&'a [u8]);

impl<'a> Take<'a> {
    fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let (own, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(own)
    }

    fn short(&mut self) -> Option<u16> {
        Some(u16::from_be_bytes(*self.bytes(2)?.first_chunk()?))
    }

    fn long(&mut self) -> Option<u32> {
        Some(u32::from_be_bytes(*self.bytes(4)?.first_chunk()?))
    }

    fn size(&mut self) -> Option<usize> {
        usize::try_from(self.long()?).ok()
    }

    /// 先写着有几个字的 UTF-16。
    fn text(&mut self) -> Option<String> {
        let n = self.size()?.checked_mul(2)?;
        let own = self.bytes(n)?.as_chunks::<2>().0.iter();
        let own: Vec<u16> = own.map(|c| u16::from_be_bytes(*c)).collect();
        Some(String::from_utf16_lossy(&own).trim_matches('\0').to_owned())
    }
}

/// 有的名字写成 `$$$/编号=名字`，译成各种语言用的。
fn named(s: &str) -> String {
    let own = s.strip_prefix("$$$").and_then(|s| s.split_once('='));
    own.map_or(s, |s| s.1).trim().to_owned()
}

#[cfg(test)]
mod tests;
