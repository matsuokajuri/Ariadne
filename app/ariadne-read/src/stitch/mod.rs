//! 绣花文件（.dst、.pes、.jef……）：画出绣好的样子。
//!
//! 文件里只有一针一针怎么走，每一家的写法都不同；[`read`] 读成同一种，这里写成 SVG：
//! 一段线先画深色的底，再画浅一点的面，密密排在一起时能看出一根根线。

mod pack;
mod palette;
mod read;

use std::fmt::Write;
use std::path::Path;
use std::sync::Arc;

use ariadne_lang::{t, tf};
use specular_core::Source;
use specular_decode::{Format, Result, Session};

use crate::facts::{Facts, trim};

/// 认得的扩展名。
pub const TYPES: &str = " dst tap dsb dsz gt fxy exp pes pec jef sew vp3 xxx hus shv pcs pcd pcq pcm u01 \
ksm emd zhs 10o stx phb phc csd ";

/// 线有多粗，0.1 毫米。
const THICK: f64 = 4.0;
/// 没有写剪线的，挪得比这远（0.1 毫米）就当作剪断了：总是要剪掉的。
const LOOSE: f64 = 120.0;
/// 文件没有写颜色时用的。
const SAMPLE: [u32; 10] = [
    0x1F_4E8C, 0xC8_3C32, 0x3F_8F4F, 0xE0_A030, 0x7A_4A9C, 0x2A_9D9D, 0xD0_6A9A, 0x6B_4A32,
    0x90_A03C, 0x55_5A66,
];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Thread {
    rgb: [u8; 3],
    name: String,
}

/// 一步；没有说明的都是挪多远。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Sew(f64, f64),
    Jump(f64, f64),
    /// 缝到这里、挪到这里：从原点数起。
    To(f64, f64),
    Go(f64, f64),
    Cut,
    /// 换下一种线。
    Colour,
    /// 换到第几根针。
    Needle(usize),
    /// 停一下，还用原来的线。
    Stop,
}

#[derive(Default)]
pub struct Design {
    title: String,
    /// 依次用哪些线；空的是没有写。
    threads: Vec<Thread>,
    steps: Vec<Step>,
}

impl Design {
    /// 换线，同时可能还挪了一段。
    fn turn(&mut self, x: f64, y: f64) {
        self.steps.push(Step::Colour);
        if (x, y) != (0.0, 0.0) {
            self.steps.push(Step::Jump(x, y));
        }
    }

    fn needle(&mut self, n: usize) {
        self.steps.push(Step::Needle(n));
    }
}

/// 同一种线连着缝的一段。
#[derive(Default)]
struct Block {
    /// 第几种颜色。
    colour: usize,
    runs: Vec<Vec<(f64, f64)>>,
    count: usize,
}

fn blocks(d: &Design) -> Vec<Block> {
    let mut out = vec![Block::default()];
    let mut at = (0.0, 0.0);
    // 上一次落针以后：挪了几次、多远、有没有剪断。
    let (mut jumps, mut cut) = (0, true);
    let mut from = at;
    for s in &d.steps {
        let mut sew = false;
        match *s {
            Step::Sew(x, y) => {
                at = (at.0 + x, at.1 + y);
                sew = true;
            }
            Step::Jump(x, y) => at = (at.0 + x, at.1 + y),
            Step::To(x, y) => {
                at = (x, y);
                sew = true;
            }
            Step::Go(x, y) => at = (x, y),
            Step::Cut => cut = true,
            Step::Stop => {}
            Step::Colour | Step::Needle(_) => {
                let last = out.last().map_or(0, |b| b.colour);
                let sewn = out.last().is_some_and(|b| b.count > 0);
                let colour = match *s {
                    Step::Needle(n) => n,
                    _ => last + 1,
                };
                // 一开头就说用哪根针的，不算换过。
                if !sewn {
                    out.pop();
                }
                out.push(Block {
                    colour: if matches!(s, Step::Colour) && !sewn && out.is_empty() {
                        0
                    } else {
                        colour
                    },
                    ..Block::default()
                });
                cut = true;
            }
        }
        if !sew {
            jumps += usize::from(matches!(s, Step::Jump(..) | Step::Go(..)));
            continue;
        }
        let Some(b) = out.last_mut() else { continue };
        let far = (at.0 - from.0).hypot(at.1 - from.1);
        // 跳过去的，线还连着；跳了好几下或者很远的，会剪断。
        if cut || jumps > 2 || jumps > 0 && far > LOOSE || b.runs.is_empty() {
            b.runs.push(vec![]);
        }
        if let Some(r) = b.runs.last_mut() {
            r.push(at);
        }
        b.count += 1;
        (jumps, cut, from) = (0, false, at);
    }
    out.retain(|b| b.count > 0);
    out
}

/// `k`：比原来深（小于 1）还是浅。
fn shade(c: [u8; 3], k: f64) -> String {
    let one = |v: u8| {
        let v = f64::from(v);
        let v = if k < 1.0 {
            v * k
        } else {
            v + (255.0 - v) * (k - 1.0)
        };
        v.round().clamp(0.0, 255.0) as u8
    };
    let [r, g, b] = c.map(one);
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// 留一位小数；小数点总是点，和界面的语言无关。
fn short(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn draw(d: &Design) -> Option<(String, Facts)> {
    let blocks = blocks(d);
    let all = || blocks.iter().flat_map(|b| b.runs.iter().flatten());
    let (mut lo, mut hi) = ((f64::MAX, f64::MAX), (f64::MIN, f64::MIN));
    for p in all() {
        lo = (lo.0.min(p.0), lo.1.min(p.1));
        hi = (hi.0.max(p.0), hi.1.max(p.1));
    }
    let size = (hi.0 - lo.0, hi.1 - lo.1);
    // 一米多大的已经是最大的机器了，再大是读错了。
    if !(size.0 >= 0.0 && size.1 >= 0.0 && size.0.max(size.1) < 50_000.0) {
        return None;
    }
    let edge = (size.0.max(size.1) * 0.04).max(20.0);
    let (x, y) = (short(lo.0 - edge), short(lo.1 - edge));
    let (w, h) = (short(size.0 + 2.0 * edge), short(size.1 + 2.0 * edge));
    let mut o = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}mm\" height=\"{}mm\" viewBox=\"{x} {y} {w} {h}\">\
         <rect x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"{h}\" fill=\"#eceae4\"/>\
         <g fill=\"none\" stroke-linecap=\"round\" stroke-linejoin=\"round\">",
        w / 10.0,
        h / 10.0,
    );
    let mut rows: Vec<String> = Vec::new();
    for b in &blocks {
        let sample = || {
            let [_, r, g, b] = SAMPLE[b.colour % SAMPLE.len()].to_be_bytes();
            Thread {
                rgb: [r, g, b],
                name: String::new(),
            }
        };
        let own = d.threads.get(b.colour).cloned();
        let named = own.is_some();
        let t = own.unwrap_or_else(sample);
        let mut path = String::new();
        for r in &b.runs {
            let mut last = r[0];
            write!(path, "M{} {}", short(last.0), short(last.1)).ok()?;
            // 只落了一针的，画成一个点。
            if r.len() == 1 {
                path.push_str("h0");
            }
            for p in &r[1..] {
                if *p != last {
                    write!(path, "L{} {}", short(p.0), short(p.1)).ok()?;
                    last = *p;
                }
            }
        }
        for (k, wide) in [(0.68, THICK), (1.0, THICK * 0.62), (1.22, THICK * 0.2)] {
            let c = shade(t.rgb, k);
            write!(
                o,
                "<path d=\"{path}\" stroke=\"{c}\" stroke-width=\"{wide}\"/>"
            )
            .ok()?;
        }
        let mut row = tf!("{n} 针", n = b.count);
        if named {
            row = format!("{} {} · {row}", shade(t.rgb, 1.0).to_uppercase(), t.name);
        }
        rows.push(row.replace("  ", " "));
    }
    o.push_str("</g></svg>");
    let count: usize = blocks.iter().map(|b| b.count).sum();
    let size = format!("{} × {} mm", trim(size.0 / 10.0, 1), trim(size.1 / 10.0, 1));
    let mut facts = Facts {
        title: t!("绣花图案").into(),
        rows: vec![
            (t!("名称").into(), d.title.clone()),
            (t!("尺寸").into(), size),
            (t!("针数").into(), ariadne_lang::grouped(count as u64)),
            (t!("绣线").into(), rows.join("\n")),
        ],
    };
    facts.rows.retain(|r| !r.1.is_empty());
    Some((o, facts))
}

pub fn is_stitch(ext: &str) -> bool {
    TYPES.split_whitespace().any(|t| t == ext)
}

/// `None`：只是扩展名一样。
pub fn open(source: &Arc<Source>, ext: &str) -> Option<Result<Arc<dyn Session>>> {
    let d = read::read(source.bytes(), ext)?;
    let (svg, facts) = draw(&d)?;
    let name = Path::new(source.path()).with_extension("svg");
    let made = Arc::new(Source::from_vec(name, svg.into_bytes()));
    crate::facts::put(&made, facts);
    if d.threads.is_empty() {
        let told = t!("文件未记录绣线颜色，以示例颜色显示");
        crate::remarks::put(&made, vec![told.to_owned()]);
    }
    Some(crate::registry().open_as(made, Format::Svg))
}

#[cfg(test)]
mod tests;
