//! DNA 测序的峰图：ABI 的 `.ab1` 和公开的 SCF。四种碱基各一条线，峰的上面写着读出来的碱基，
//! 再上面一条细柱是把握有多大。

use std::sync::Arc;

use ariadne_lang::{grouped, t, tf};
use specular_core::{CancelToken, Source};
use specular_decode::{Format, Result, Session};

use super::{INK, RULE, SOFT, Side, curve, write};
use crate::facts::{self, Facts};
use crate::page::{Letters, Mark, Pages, Rgba, Sheet, line, session};
use crate::typeset::Look;

const WIDE: f32 = 1100.0;
const EDGE: f32 = 30.0;
/// 一页几行、每行多高、一行多少个采样点。
const ROWS: usize = 4;
const HIGH: f32 = 178.0;
const ACROSS: usize = 850;

#[derive(Default)]
struct Trace {
    /// A、C、G、T。
    lines: [Vec<f32>; 4],
    /// 每个碱基：峰在哪个采样点、哪种、把握（没写的是零）。
    bases: Vec<(usize, char, u8)>,
    name: String,
    machine: String,
    top: f32,
}

fn be16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(*b.get(at..)?.first_chunk()?))
}

fn be32(b: &[u8], at: usize) -> Option<usize> {
    let v = u32::from_be_bytes(*b.get(at..)?.first_chunk()?);
    usize::try_from(v).ok()
}

/// ABIF：一本目录，每样东西有四个字母的名字和编号。
fn abif(b: &[u8]) -> Option<Trace> {
    let (count, dir) = (be32(b, 18)?, be32(b, 26)?);
    let find = |name: &[u8; 4], number: usize| -> Option<&[u8]> {
        for i in 0..count.min(1 << 16) {
            let e = b.get(dir + i * 28..dir + i * 28 + 28)?;
            if &e[..4] == name && be32(e, 4) == Some(number) {
                let size = be32(e, 16)?;
                // 四个字节放得下的，直接写在目录里。
                return match size <= 4 {
                    true => e.get(20..20 + size),
                    false => b.get(be32(e, 20)?..)?.get(..size),
                };
            }
        }
        None
    };
    let shorts = |b: &[u8]| -> Vec<i16> {
        let b = b.as_chunks::<2>().0;
        b.iter().map(|c| i16::from_be_bytes(*c)).collect()
    };
    let text = |b: &[u8]| {
        let s = String::from_utf8_lossy(b.get(1..).unwrap_or_default());
        s.trim_end_matches('\0').trim().to_owned()
    };
    let mut own = Trace::default();
    let order = find(b"FWO_", 1).unwrap_or(b"GATC");
    // 处理过的四条在 9 到 12，没处理过的只有 1 到 4。
    for (from, more) in [(9, true), (1, false)] {
        for (i, base) in order.iter().take(4).enumerate() {
            let which = b"ACGT".iter().position(|c| c == base)?;
            let data = find(b"DATA", from + i).map(shorts).unwrap_or_default();
            own.lines[which] = data.into_iter().map(|v| f32::from(v.max(0))).collect();
        }
        if own.lines.iter().any(|l| !l.is_empty()) {
            break;
        }
        if !more {
            return None;
        }
    }
    let one = |name: &[u8; 4]| find(name, 2).or_else(|| find(name, 1));
    let at = one(b"PLOC").map(shorts).unwrap_or_default();
    let sure = one(b"PCON").unwrap_or_default();
    let bases = one(b"PBAS").unwrap_or_default().iter().zip(&at).enumerate();
    own.bases = bases
        .map(|(i, (c, at))| {
            let sure = sure.get(i).copied().unwrap_or(0);
            (usize::from(at.cast_unsigned()), char::from(*c), sure)
        })
        .collect();
    own.name = find(b"SMPL", 1).map(text).unwrap_or_default();
    own.machine = find(b"MODL", 1)
        .map(|b| {
            String::from_utf8_lossy(b)
                .trim_matches(['\0', ' '])
                .to_owned()
        })
        .unwrap_or_default();
    Some(own)
}

fn scf(b: &[u8]) -> Option<Trace> {
    let n = be32(b, 4)?;
    let from = be32(b, 8)?;
    let (bases, at) = (be32(b, 12)?, be32(b, 24)?);
    let (long, said) = (be32(b, 28)?, be32(b, 32)?);
    let new = b.get(36)? >= &b'3';
    let wide = if be32(b, 40) == Some(2) { 2 } else { 1 };
    if n > b.len() || bases > b.len() {
        return None;
    }
    let value = |i: usize| -> Option<u16> {
        match wide {
            2 => be16(b, from + i * 2),
            _ => b.get(from + i).map(|v| u16::from(*v)),
        }
    };
    let mut own = Trace::default();
    for (k, out) in own.lines.iter_mut().enumerate() {
        if new {
            // 第三版存的是差的差。
            let mask = if wide == 2 { 0xFFFF } else { 0xFF };
            let (mut v, mut step) = (0u16, 0u16);
            for i in 0..n {
                step = step.wrapping_add(value(k * n + i)?);
                v = v.wrapping_add(step);
                out.push(f32::from(v & mask));
            }
        } else {
            let all: Option<Vec<f32>> = (0..n).map(|i| value(i * 4 + k).map(f32::from)).collect();
            *out = all?;
        }
    }
    for i in 0..bases {
        let (peak, sure, base) = if new {
            let sure = |k: usize| b.get(at + bases * (4 + k) + i).copied();
            let sure = [sure(0)?, sure(1)?, sure(2)?, sure(3)?];
            (be32(b, at + i * 4)?, sure, *b.get(at + bases * 8 + i)?)
        } else {
            let own = b.get(at + i * 12..at + i * 12 + 12)?;
            (be32(own, 0)?, [own[4], own[5], own[6], own[7]], own[8])
        };
        let sure = sure.into_iter().max().unwrap_or(0);
        own.bases.push((peak, char::from(base), sure));
    }
    let said = b.get(said..said.checked_add(long)?).unwrap_or_default();
    let said = String::from_utf8_lossy(said).into_owned();
    let get = |k: &str| {
        let own = said
            .lines()
            .find_map(|l| l.strip_prefix(k)?.strip_prefix('='));
        own.unwrap_or_default().trim().to_owned()
    };
    (own.name, own.machine) = (get("NAME"), get("MACH"));
    Some(own)
}

pub fn open(source: &Arc<Source>) -> Result<Arc<dyn Session>> {
    let own = read(source.bytes()).ok_or_else(crate::broken)?;
    let mut about = Facts {
        title: t!("测序结果").to_owned(),
        rows: Vec::new(),
    };
    if !own.name.is_empty() {
        about.rows.push((t!("样本").to_owned(), own.name.clone()));
    }
    if !own.machine.is_empty() {
        about
            .rows
            .push((t!("仪器").to_owned(), own.machine.clone()));
    }
    let count = grouped(own.bases.len() as u64);
    about.rows.push((t!("碱基数量").to_owned(), count));
    facts::put(source, about);
    session(Arc::new(own), Arc::clone(source), Format::Jcamp)
}

fn read(b: &[u8]) -> Option<Trace> {
    let mut own = if b.starts_with(b"ABIF") {
        abif(b)?
    } else {
        scf(b)?
    };
    own.bases.sort_by_key(|b| b.0);
    // 开头常有一团没用的强信号，按读出了碱基的那一段定高低。
    let from = own.bases.first().map_or(0, |b| b.0);
    let mut all: Vec<f32> = own
        .lines
        .iter()
        .flat_map(|l| l.iter().skip(from).copied())
        .collect();
    all.sort_by(f32::total_cmp);
    let at = (all.len() as f64 * 0.998) as usize;
    own.top = all.get(at).or(all.last()).copied()?.max(1.0);
    Some(own)
}

fn color(base: char) -> Rgba {
    match base.to_ascii_uppercase() {
        'A' => [32, 146, 62, 255],
        'C' => [34, 92, 200, 255],
        'G' => [28, 28, 30, 255],
        'T' | 'U' => [208, 52, 40, 255],
        _ => SOFT,
    }
}

impl Trace {
    fn long(&self) -> usize {
        self.lines.iter().map(Vec::len).max().unwrap_or(0)
    }

    fn rows(&self) -> usize {
        self.long().div_ceil(ACROSS).max(1)
    }
}

impl Pages for Trace {
    fn count(&self) -> u32 {
        self.rows().div_ceil(ROWS) as u32
    }

    fn size(&self, _: u32) -> (f32, f32) {
        (WIDE, HIGH * ROWS as f32 + 2.0 * EDGE)
    }

    fn has_text(&self) -> bool {
        true
    }

    fn describe(&self) -> String {
        tf!("测序峰图，{n} 个碱基", n = self.bases.len())
    }

    fn draw(&self, n: u32, cancel: &CancelToken) -> Result<Sheet> {
        let mut s = Sheet::new(self.size(n));
        let small = Look::new(9.0).color(SOFT);
        let first = n as usize * ROWS;
        for row in first..(first + ROWS).min(self.rows()) {
            if cancel.is_cancelled() {
                break;
            }
            let from = row * ACROSS;
            let top = EDGE + (row - first) as f32 * HIGH;
            let floor = top + HIGH - 26.0;
            let inside = WIDE - 2.0 * EDGE;
            let x = |at: usize| EDGE + (at - from) as f32 / ACROSS as f32 * inside;
            s.marks
                .push(line((EDGE, floor), (WIDE - EDGE, floor), 0.7, &[], RULE));
            for (l, base) in self.lines.iter().zip("ACGT".chars()) {
                let own = l.iter().enumerate().skip(from).take(ACROSS + 1);
                let y = |v: f32| floor - (v / self.top).min(1.15) * (HIGH - 78.0);
                let path = own.map(|(i, v)| (x(i), y(*v)));
                s.marks.extend(curve(path, 1.0, color(base)));
            }
            let start = self.bases.partition_point(|b| b.0 < from);
            let end = self.bases.partition_point(|b| b.0 < from + ACROSS);
            let mut said = Letters {
                top: top + 18.0,
                bottom: top + 34.0,
                wraps: end < self.bases.len(),
                ..Letters::default()
            };
            for (i, (at, base, sure)) in self.bases.iter().enumerate().take(end).skip(start) {
                let at = x(*at);
                let look = Look::new(12.0).bold().color(color(*base));
                let before = s.marks.len();
                write(
                    &mut s,
                    &base.to_string(),
                    &look,
                    (at, top + 31.0),
                    Side::Middle,
                    20.0,
                );
                // 选中、查找时，一行的碱基是连着的一串。
                let mut own = s.marks.split_off(before);
                own.retain(|m| !matches!(m, Mark::Text(_)));
                s.marks.append(&mut own);
                said.chars.push((*base, at - 5.0, at + 5.0));
                if *sure > 0 {
                    let h = f32::from((*sure).min(60)) / 60.0 * 14.0;
                    let ink = if *sure < 20 {
                        [226, 160, 70, 255]
                    } else {
                        [170, 200, 232, 255]
                    };
                    s.marks.push(Mark::Rect {
                        x: at - 3.0,
                        y: top + 16.0 - h,
                        w: 6.0,
                        h,
                        color: ink,
                    });
                }
                if (i + 1) % 10 == 0 {
                    let n = (i + 1).to_string();
                    let ink = small.clone().color(INK);
                    write(&mut s, &n, &ink, (at, floor + 13.0), Side::Middle, 60.0);
                }
            }
            if !said.chars.is_empty() {
                s.marks.push(Mark::Text(said));
            }
        }
        Ok(s)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// 四种碱基轮着来的一小段。
    pub fn sample() -> (Vec<Vec<u16>>, Vec<usize>) {
        let peaks: Vec<usize> = (0..200).map(|i| 6 + i * 10).collect();
        let mut lines = vec![vec![0; 2010]; 4];
        for (i, p) in peaks.iter().enumerate() {
            for (k, v) in [200, 700, 1000, 700, 200].into_iter().enumerate() {
                lines[i % 4][p + k - 2] += v;
            }
        }
        (lines, peaks)
    }

    #[test]
    fn both_kinds_say_the_same() {
        let (lines, peaks) = sample();
        // SCF 第三版。
        let n = lines[0].len();
        let mut b = b".scf".to_vec();
        let words = [n, 128, 200, 0, 0, 128 + n * 8, 13, 128 + n * 8 + 200 * 12];
        b.extend(words.iter().flat_map(|w| (*w as u32).to_be_bytes()));
        b.extend(b"3.00");
        b.extend(2u32.to_be_bytes());
        b.resize(128, 0);
        for l in &lines {
            let (mut last, mut step) = (0u16, 0u16);
            for v in l {
                let now = v.wrapping_sub(last);
                b.extend(now.wrapping_sub(step).to_be_bytes());
                (last, step) = (*v, now);
            }
        }
        b.extend(peaks.iter().flat_map(|p| (*p as u32).to_be_bytes()));
        b.extend([40; 200 * 4]);
        b.extend((0..200).map(|i| b"ACGT"[i % 4]));
        b.extend([0; 600]);
        b.extend(b"NAME=one\nX=2\0");
        let one = read(&b).unwrap();
        assert_eq!((one.name.as_str(), one.bases.len()), ("one", 200));
        assert_eq!(one.lines[1][16], 1000.0);
        assert_eq!(one.bases[3], (36, 'T', 40));
        let s = one.draw(0, &CancelToken::default()).unwrap();
        let text = s.marks.iter().filter_map(|m| match m {
            Mark::Text(t) if t.chars.len() > 20 => Some(t.chars.iter().map(|c| c.0).collect()),
            _ => None,
        });
        let text: Vec<String> = text.collect();
        assert_eq!(text.len(), 3);
        assert!(text[0].starts_with("ACGTACGT"));
        // ABIF。
        let mut parts: Vec<([u8; 4], usize, Vec<u8>)> = Vec::new();
        let order = [2, 0, 3, 1];
        for (i, which) in order.into_iter().enumerate() {
            let data = lines[which].iter().flat_map(|v| v.to_be_bytes()).collect();
            parts.push((*b"DATA", 9 + i, data));
        }
        parts.push((*b"FWO_", 1, b"GATC".to_vec()));
        let at = peaks
            .iter()
            .flat_map(|p| (*p as u16).to_be_bytes())
            .collect();
        parts.push((*b"PLOC", 2, at));
        parts.push((*b"PBAS", 2, (0..200).map(|i| b"ACGT"[i % 4]).collect()));
        parts.push((*b"PCON", 2, vec![40; 200]));
        parts.push((*b"SMPL", 1, b"\x03one".to_vec()));
        let mut b = b"ABIF\0\x65tdir\0\0\0\x01\x03\xFF\0\x1C".to_vec();
        b.extend((parts.len() as u32).to_be_bytes());
        b.extend((parts.len() as u32 * 28).to_be_bytes());
        b.extend([0; 4]);
        b.resize(128, 0);
        let mut dir = Vec::new();
        for (name, number, data) in parts {
            dir.extend(name);
            dir.extend((number as u32).to_be_bytes());
            dir.extend([0; 8]);
            dir.extend((data.len() as u32).to_be_bytes());
            if data.len() <= 4 {
                let mut d = data;
                d.resize(4, 0);
                dir.extend(d);
            } else {
                dir.extend((b.len() as u32).to_be_bytes());
                b.extend(data);
            }
            dir.extend([0; 4]);
        }
        let at = b.len() as u32;
        b[26..30].copy_from_slice(&at.to_be_bytes());
        b.extend(dir);
        let two = read(&b).unwrap();
        assert_eq!(
            (&two.lines, &two.bases, &two.name),
            (&one.lines, &one.bases, &one.name)
        );
        for i in 0..128 {
            let mut b = b.clone();
            b[i] ^= 0x7F;
            read(&b);
        }
    }
}
