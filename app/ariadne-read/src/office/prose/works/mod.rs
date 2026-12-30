//! Microsoft Works 的文字文档（`.wps`）：第 1 到 4 版（DOS 和 Windows）一种存法，第 5 到 9 版
//! 又一种。金山的 WPS 文字也叫 `.wps`，那是 Word 的存法，不在这里。

mod early;
mod later;

use std::sync::Arc;

use specular_cfb::Cfb;
use specular_core::Source;

use super::{Look, Rgb};
use crate::office::hwp::pictured;
use crate::office::old::{u16_at, u32_at};
use crate::office::xml::Package;

/// 第 5 版起，整份文档在这一条流里，开头写着这几个字；第一个是第 5 版（Works 2000）的。
const LATER: [&[u8]; 2] = [b"CHNKINK", b"CHNKWKS"];

/// 每英寸 914400 的长度换成磅。
fn emu(v: u32) -> f64 {
    f64::from(v as i32) / 12700.0
}

fn inside(b: &[u8]) -> Option<Cfb<'_>> {
    specular_cfb::sniff(b).then(|| Cfb::open(b).ok()).flatten()
}

fn stream(file: &Cfb<'_>) -> Option<(Vec<u8>, bool)> {
    for (name, later) in [("CONTENTS", true), ("MN0", false)] {
        if !file.exists(name) {
            continue;
        }
        let b = file.read(name).ok()?.into_owned();
        let whole = LATER.iter().any(|n| b.starts_with(n));
        if later && whole || !later && early::sniff(&b) {
            return Some((b, later));
        }
    }
    None
}

pub fn sniff(b: &[u8]) -> bool {
    early::sniff(b) || inside(b).is_some_and(|f| stream(&f).is_some())
}

pub fn convert(source: &Arc<Source>) -> Option<Package> {
    let b = source.bytes();
    if early::sniff(b) {
        return early::convert(source, b, None);
    }
    let file = inside(b)?;
    let (own, later) = stream(&file)?;
    if later {
        later::convert(&own, &file)
    } else {
        early::convert(source, &own, Some(&file))
    }
}

/// 嵌入对象存着的样子：对象在名字以编号结尾的文件夹里。
fn object(file: &Cfb<'_>, id: usize) -> Option<Vec<u8>> {
    let mine = |path: &str| {
        let dir = path.rsplit_once('/')?.0;
        let dir = dir.rsplit('/').next().unwrap_or(dir);
        let from = dir.trim_end_matches(|c: char| c.is_ascii_digit()).len();
        dir[from..].parse().ok()
    };
    let names: Vec<String> = file
        .list()
        .filter(|e| mine(e.0) == Some(id))
        .map(|e| e.0.to_owned())
        .collect();
    names.iter().find_map(|n| {
        let b = file.read(n).ok()?;
        match n.rsplit('/').next()? {
            last if last.starts_with("\u{2}OlePres") => pictured(&b),
            // 开头写着自己多长，后面是增强型图元文件。
            "CONTENTS" => {
                let from = u32_at(&b, 0)? as usize + 4;
                let rest = b.get(from..)?;
                (u32_at(rest, 0) == Some(1) && rest.get(40..44) == Some(b" EMF"))
                    .then(|| rest.to_vec())
            }
            _ => None,
        }
    })
}

/// 从 `at` 起的 `n` 个四字节数。
fn list(b: &[u8], at: usize, n: usize) -> Option<Vec<usize>> {
    (0..n)
        .map(|i| u32_at(b, at + i * 4).map(|v| v as usize))
        .collect()
}

/// 一段位置用什么样子。
#[derive(Clone, Copy)]
struct Span<'a> {
    from: usize,
    to: usize,
    look: &'a [u8],
}

/// 盖着 `from..to` 的几段，中间空着的补上没有说明的。
fn cover<'a>(all: &[Span<'a>], from: usize, to: usize) -> Vec<Span<'a>> {
    let mut out = Vec::new();
    let mut at = from;
    let blank = |from, to| Span {
        from,
        to,
        look: &[],
    };
    let first = all.partition_point(|s| s.to <= from);
    for s in &all[first..] {
        if s.from >= to {
            break;
        }
        if s.from > at {
            out.push(blank(at, s.from));
        }
        let (a, z) = (s.from.max(at), s.to.min(to));
        if z > a {
            out.push(Span {
                from: a,
                to: z,
                look: s.look,
            });
            at = z;
        }
    }
    if at < to {
        out.push(blank(at, to));
    }
    out
}

/// 排好次序，去掉倒着写的。
fn sorted(mut all: Vec<Span<'_>>) -> Vec<Span<'_>> {
    all.retain(|s| s.to > s.from);
    all.sort_by_key(|s| s.from);
    let mut end = 0;
    all.retain(|s| {
        let fine = s.from >= end;
        if fine {
            end = s.to;
        }
        fine
    });
    all
}

/// 底纹：前景色和背景色按几成混起来。
fn mixed(fore: Rgb, back: Rgb, share: f64) -> Rgb {
    std::array::from_fn(|i| {
        let (a, b) = (f64::from(fore[i]), f64::from(back[i]));
        (b + (a - b) * share).round() as u8
    })
}

/// 图片多大：文件里没说、说错了的，给一个看得见的。
fn sized(w: f64, h: f64) -> (f64, f64) {
    let fine = |v: f64| (1.0..=4000.0).contains(&v);
    if fine(w) && fine(h) {
        (w, h)
    } else {
        (144.0, 108.0)
    }
}

fn base(font: &str, size: f64) -> Look {
    Look {
        font: font.to_owned(),
        size,
        ..Look::default()
    }
}

/// 一段里写的编号：阿拉伯数字、字母或者罗马数字。
fn numeral(style: u16, n: u32) -> String {
    let letters = |n: u32| {
        let c = char::from(b'a' + ((n.max(1) - 1) % 26) as u8);
        c.to_string().repeat(((n.max(1) - 1) / 26 + 1) as usize)
    };
    match style {
        3 => letters(n),
        4 => letters(n).to_uppercase(),
        5 => super::abw::roman(n).to_lowercase(),
        6 => super::abw::roman(n).to_uppercase(),
        _ => n.to_string(),
    }
}

fn word(b: &[u8], at: usize) -> usize {
    u16_at(b, at).unwrap_or(0).into()
}

#[cfg(test)]
mod tests;
