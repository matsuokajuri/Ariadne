//! 光固化 3D 打印机用的切片：一层一张黑白图。摞起来做成立体的模型显示，和别的模型一样能转、能剖开。
//!
//! Chitubox 的 `.ctb`、`.cbddlp`、`.photon`，Elegoo 的 `.goo`，Anycubic 的 `.pw*`、`.pm*`，
//! Prusa 的 `.sl1`，和装在 ZIP 里的 `.cws`。

mod anycubic;
mod chitu;
mod goo;
mod shell;
mod zipped;

use std::sync::Arc;

use rayon::prelude::*;
use specular_core::Source;
use specular_decode::{DecodeError, Format, HeaderFacts, Result, Session};
use specular_mesh::{Bounds, Mesh, Part, Unit, Up};

pub fn is(ext: &str) -> bool {
    matches!(
        ext,
        "ctb" | "cbddlp" | "photon" | "goo" | "prz" | "sl1" | "sl1s" | "cws"
            // Anycubic 每出一种机器就换一个扩展名。
            | "pws" | "pw0" | "pwx" | "dlp" | "dl2p" | "pwmo" | "pwma" | "pwms" | "pwmx"
            | "pmx2" | "pwmb" | "pwsq" | "pmsq" | "pm3" | "pm3m" | "pm3r" | "pm3n" | "pm4n"
            | "pm5" | "pm5s" | "m5sp" | "pwc" | "px6s"
    )
}

/// 沿最长的一边分多少格。
const FINE: usize = 384;
/// 一张图最多多少像素。
const LARGEST: u64 = 400_000_000;

/// 一层图怎么取：把每一串同样颜色的像素从左上角起依次交给 [`Pen`]。
type Paint<'a> = Box<dyn Fn(usize, &mut Pen<'_>) -> Option<()> + Sync + 'a>;

/// 一份切片。
struct Stack<'a> {
    /// 每层多少像素。
    wide: usize,
    tall: usize,
    /// 每个像素多大，毫米。
    pixel: [f32; 2],
    /// 每一层的顶面有多高，毫米。
    heights: Vec<f32>,
    /// 图是左右反着存的。
    mirrored: bool,
    /// 预计打印多久，秒。
    seconds: u32,
    machine: String,
    layer: Paint<'a>,
}

/// 依次收下一串串像素，一行一行地交出去：第几行、从哪里到哪里、多亮。
struct Pen<'a> {
    wide: usize,
    total: usize,
    at: usize,
    put: &'a mut (dyn FnMut(usize, usize, usize, u8) + 'a),
}

impl Pen<'_> {
    /// 接着 `n` 个像素都是 `grey`；过了最后一个又从头开始（几遍叠在一起的）。
    fn run(&mut self, mut n: usize, grey: u8) {
        while n > 0 {
            let x = self.at % self.wide;
            let here = n.min(self.wide - x);
            if grey > 0 {
                (self.put)(self.at / self.wide, x, x + here, grey);
            }
            self.at += here;
            n -= here;
            if self.at == self.total {
                self.at = 0;
            }
        }
    }
}

pub fn open(source: &Arc<Source>, ext: &str) -> Option<Result<Arc<dyn Session>>> {
    let b = source.bytes();
    let stack = if b.starts_with(b"PK") {
        zipped::read(b)
    } else if goo::is(b) {
        goo::read(b)
    } else if anycubic::is(b) {
        anycubic::read(b, ext)
    } else if chitu::is(b) {
        chitu::read(b)
    } else {
        return None;
    };
    Some(stack.and_then(|s| show(source, &s)))
}

fn show(source: &Arc<Source>, s: &Stack<'_>) -> Result<Arc<dyn Session>> {
    let sane = s.pixel.iter().all(|p| (1e-4..10.0).contains(p));
    let total = s.wide as u64 * s.tall as u64;
    if s.heights.is_empty() || total == 0 || !sane {
        return Err(crate::broken());
    }
    if total > LARGEST {
        return Err(DecodeError::TooLarge);
    }
    let mesh = solid(s).ok_or_else(crate::broken)?;
    let top = s.heights.last().copied().unwrap_or(0.0);
    let mut fields = vec![
        (t!("打印层数").to_owned(), s.heights.len().to_string()),
        (
            t!("打印层高").to_owned(),
            format!("{:.3} mm", top / s.heights.len() as f32),
        ),
        (t!("分辨率").to_owned(), format!("{} × {}", s.wide, s.tall)),
    ];
    if s.seconds > 0 {
        let (h, m) = (s.seconds / 3600, s.seconds / 60 % 60);
        fields.push((t!("预计打印时间").to_owned(), format!("{h}:{m:02}")));
    }
    if !s.machine.is_empty() {
        fields.push((t!("打印机").to_owned(), s.machine.clone()));
    }
    let facts = HeaderFacts {
        fields,
        ..HeaderFacts::default()
    };
    Ok(specular_decode::mesh_session(
        Arc::clone(source),
        Format::Resin,
        mesh,
        Some(facts),
    ))
}

/// 图上有东西的范围：左上右下，不含右边和下边。
type Extent = [usize; 4];

fn extent(s: &Stack<'_>, i: usize) -> Option<Extent> {
    let mut e = [usize::MAX, usize::MAX, 0, 0];
    let mut put = |y: usize, from: usize, to: usize, _: u8| {
        e = [e[0].min(from), e[1].min(y), e[2].max(to), e[3].max(y + 1)];
    };
    paint(s, i, &mut put)?;
    Some(e)
}

fn paint(s: &Stack<'_>, i: usize, put: &mut dyn FnMut(usize, usize, usize, u8)) -> Option<()> {
    let mut pen = Pen {
        wide: s.wide,
        total: s.wide * s.tall,
        at: 0,
        put,
    };
    (s.layer)(i, &mut pen)
}

/// 摞起来的样子。坏了的那几层当作空的；一层也读不了的返回 `None`。
fn solid(s: &Stack<'_>) -> Option<Mesh> {
    // 比要的格子还多的层，隔几层取一层。
    let deep = s.heights.len().min(FINE);
    let pick = |k: usize| (2 * k + 1) * s.heights.len() / (2 * deep);
    let all: Vec<Option<Extent>> = (0..deep)
        .into_par_iter()
        .map(|k| extent(s, pick(k)))
        .collect();
    let good: Vec<bool> = all.iter().map(Option::is_some).collect();
    let lost = good.iter().filter(|g| !**g).count();
    if lost == deep {
        return None;
    }
    let e = all.into_iter().flatten().reduce(|a, b| {
        [
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ]
    })?;
    if e[0] >= e[2] {
        return None;
    }
    let size = [
        (e[2] - e[0]) as f32 * s.pixel[0],
        (e[3] - e[1]) as f32 * s.pixel[1],
    ];
    let top = s.heights.last().copied()?;
    // 一格几个像素，不少于一个。
    let step = size[0].max(size[1]).max(top) / FINE as f32;
    let per = [step / s.pixel[0], step / s.pixel[1]].map(|p| p.max(1.0));
    let (nx, ny) = (
        ((e[2] - e[0]) as f32 / per[0]).ceil() as usize,
        ((e[3] - e[1]) as f32 / per[1]).ceil() as usize,
    );
    let sheet = |k: usize| {
        // 坏了的那层画到一半，会画出上面量好的范围。
        if !good[k] {
            return vec![0; nx * ny];
        }
        let mut sum = vec![0.0f32; nx * ny];
        let mut put = |y: usize, from: usize, to: usize, grey: u8| {
            let row = (((y - e[1]) as f32 + 0.5) / per[1]) as usize * nx;
            let (a, b) = ((from - e[0]) as f32 / per[0], (to - e[0]) as f32 / per[0]);
            let (first, last) = (a as usize, (b.ceil() as usize).min(nx));
            for (x, v) in sum[row + first..row + last].iter_mut().enumerate() {
                let x = (first + x) as f32;
                *v += (b.min(x + 1.0) - a.max(x)) * f32::from(grey);
            }
        };
        let whole = paint(s, pick(k), &mut put).is_some();
        // 行数不能整除时，每格摊到的行数不一样。
        let rows: Vec<f32> = (0..ny).map(|j| lines(j, per[1], e[3] - e[1])).collect();
        (sum.iter().enumerate())
            .map(|(i, v)| match whole {
                true => (v / rows[i / nx]).min(255.0) as u8,
                false => 0,
            })
            .collect::<Vec<u8>>()
    };
    let sheets: Vec<Vec<u8>> = (0..deep).into_par_iter().map(sheet).collect();
    let (mut at, indices) = shell::wrap(&sheets, nx, ny);
    if indices.is_empty() {
        return None;
    }
    let thick = top / deep as f32;
    let cell = [per[0] * s.pixel[0], per[1] * s.pixel[1]];
    let half = [size[0] / 2.0, size[1] / 2.0];
    for p in &mut at {
        let x = p[0] * cell[0] - half[0];
        *p = [
            if s.mirrored { -x } else { x },
            half[1] - p[1] * cell[1],
            p[2] * thick,
        ];
    }
    // 图是从上往下数行的，翻过来一次；左右也反着的，正好又翻回去。
    let indices: Vec<u32> = match s.mirrored {
        true => indices,
        false => (indices.as_chunks::<3>().0.iter())
            .flat_map(|t| [t[0], t[2], t[1]])
            .collect(),
    };
    shell::smooth(&mut at, &indices);
    let normals = shell::normals(&at, &indices);
    let mut bounds = Bounds::EMPTY;
    at.iter().for_each(|p| bounds.add(*p));
    let mut notes = Vec::new();
    if lost > 0 {
        notes.push(crate::partial::own(crate::torn().to_owned()));
    }
    Some(Mesh {
        parts: vec![Part {
            first: 0,
            count: (indices.len() / 3) as u32,
            material: None,
        }],
        positions: at,
        normals,
        indices,
        unit: Unit::Millimetre,
        up: Up::Z,
        bounds,
        file_normals: true,
        notes,
        ..Mesh::default()
    })
}

/// 第 `j` 格里有几行像素。
fn lines(j: usize, per: f32, all: usize) -> f32 {
    let row = |v: f32| ((v * per - 0.5).ceil().max(0.0) as usize).min(all);
    (row(j as f32 + 1.0) - row(j as f32)).max(1) as f32
}

fn u2(b: &[u8], at: usize) -> Option<u32> {
    let v = b.get(at..at.checked_add(2)?)?;
    Some(u32::from(u16::from_le_bytes([v[0], v[1]])))
}

fn u4(b: &[u8], at: usize) -> Option<u32> {
    let v = b.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([v[0], v[1], v[2], v[3]]))
}

fn f4(b: &[u8], at: usize) -> Option<f32> {
    u4(b, at).map(f32::from_bits)
}

/// 每层顶面的高度：文件里写了的、一层比一层高的照用，不然按层高算。
fn climbing(given: Vec<f32>, step: f32) -> Vec<f32> {
    let fine = given.first().is_some_and(|z| *z >= 0.0)
        && given.iter().all(|z| z.is_finite() && *z < 5000.0)
        && given.windows(2).all(|w| w[1] >= w[0])
        && given.last().is_some_and(|z| *z > 0.0);
    match fine {
        true => given,
        false => (1..=given.len()).map(|i| i as f32 * step).collect(),
    }
}

/// 开头到第一个零为止的文字。
fn name(b: &[u8]) -> String {
    let b = b.split(|c| *c == 0).next().unwrap_or(b);
    String::from_utf8_lossy(b).trim().to_owned()
}

#[cfg(test)]
mod tests;
