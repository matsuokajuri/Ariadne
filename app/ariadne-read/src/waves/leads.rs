//! 说明和数据分开放的两种记录：PhysioNet 的 `.hea`（心电为主，旁边的 `.atr` 写着每一次心跳是什么）
//! 和 BrainVision 的 `.vhdr`（脑电，旁边的 `.vmrk` 写着什么时候发生了什么）。

use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use ariadne_lang::{grouped, list, t, tf};
use specular_core::Source;
use specular_decode::{Format, Result, Session};

use super::quake::rate;
use super::strip::{Event, Lead, Record, Run, Signals, clock, date, moment, round};
use crate::facts::{self, Facts};
use crate::remarks;

const SPAN: f64 = 10.0;

/// 数据在文件里怎么放。
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    I16 {
        big: bool,
    },
    /// 减去 0x8000 才是真的数。
    Offset16,
    Offset8,
    I24,
    I32,
    F32,
    /// 三个字节里两个十二位的数。
    Pair,
    /// 四个字节里三个十位的数，两种排法。
    Three {
        packed: bool,
    },
    /// 按 FLAC 压缩的，一个数几位；解开以后照 `I32` 取。
    Flac(u8),
}

impl Kind {
    /// 第几个数。
    fn at(self, b: &[u8], i: usize) -> Option<f64> {
        fn some<const N: usize>(b: &[u8], at: usize) -> Option<[u8; N]> {
            b.get(at..)?.first_chunk().copied()
        }
        // 位数不满的：把最高一位当正负号，最小的那个数是“没有记下来”。
        let short = |v: u32, bits: u32| {
            let v = (v << (32 - bits)).cast_signed() >> (32 - bits);
            (v != -1 << (bits - 1)).then_some(f64::from(v))
        };
        let lost = Some(f64::NAN);
        match self {
            Self::I16 { big } => {
                let own = some(b, i * 2)?;
                let v = if big {
                    i16::from_be_bytes(own)
                } else {
                    i16::from_le_bytes(own)
                };
                Some(f64::from(v))
            }
            Self::Offset16 => Some(f64::from(u16::from_le_bytes(some(b, i * 2)?)) - 32768.0),
            Self::Offset8 => Some(f64::from(*b.get(i)?) - 128.0),
            Self::I24 => {
                let [x, y, z] = some(b, i * 3)?;
                Some(f64::from(i32::from_le_bytes([0, x, y, z]) >> 8))
            }
            Self::I32 | Self::Flac(_) => Some(f64::from(i32::from_le_bytes(some(b, i * 4)?))),
            Self::F32 => Some(f64::from(f32::from_le_bytes(some(b, i * 4)?))),
            Self::Pair => {
                let [x, y, z] = some(b, i / 2 * 3)?.map(u32::from);
                let v = match i % 2 {
                    0 => x | (y & 0x0F) << 8,
                    _ => z | (y & 0xF0) << 4,
                };
                short(v, 12).or(lost)
            }
            Self::Three { packed } => {
                let v = u32::from_le_bytes(some(b, i / 3 * 4)?);
                let v = match (packed, i % 3) {
                    (true, k) => v >> (10 * k),
                    (false, 0) => v >> 1,
                    (false, 1) => v >> 17,
                    // 第三个拆在两半的最高五位里。
                    (false, _) => v >> 11 & 0x1F | v >> 22 & 0x3E0,
                };
                short(v & 0x3FF, 10).or(lost)
            }
        }
    }
}

/// 一段里一个通道的数怎么取。
struct Way {
    file: Option<Arc<Source>>,
    kind: Kind,
    /// 前面跳过几个字节；第 `n` 个数在第 `first + n / each * step + n % each` 个位置。
    skip: usize,
    first: usize,
    each: usize,
    step: usize,
    scale: f64,
    base: f64,
    /// 表示没有记下来的那个数。
    void: Option<f64>,
}

struct Files {
    /// 每个通道的几段，和每段怎么取。
    all: Vec<(Vec<Run>, Vec<Way>)>,
}

impl Signals for Files {
    fn runs(&self, lead: usize) -> &[Run] {
        &self.all[lead].0
    }

    fn values(&self, lead: usize, run: usize, part: Range<usize>) -> Vec<f64> {
        let w = &self.all[lead].1[run];
        let b = w.file.as_ref().map_or(&[][..], |f| f.bytes());
        let b = b.get(w.skip..).unwrap_or_default();
        let one = |n: usize| {
            let v = w.kind.at(b, w.first + n / w.each * w.step + n % w.each);
            let v = v.filter(|v| Some(*v) != w.void).unwrap_or(f64::NAN);
            (v - w.base) * w.scale
        };
        part.map(one).collect()
    }
}

/// 旁边的文件；只认同一个文件夹里的。
fn beside(own: &Path, name: &str) -> Option<Arc<Source>> {
    let bad = name.is_empty() || name.contains(['/', '\\', ':', '\0']) || crate::site::device(name);
    let path = own.parent().filter(|_| !bad)?.join(name);
    path.is_file()
        .then(|| Source::open(path).ok().map(Arc::new))?
}

/// 打开的是数据或者标注：说明在旁边的 `.hea`、`.vhdr` 里，多半同名，不同名的看它写没写着这个
/// 文件。
pub fn described(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let own = source.path();
    let name = own.file_name()?.to_str()?;
    let stem = own.file_stem()?.to_str()?;
    let open = |head: Arc<Source>| match crate::extension(head.path()) == "hea" {
        true => physio(&head),
        false => brain(&head),
    };
    let same = ["hea", "vhdr"].map(|e| beside(own, &format!("{stem}.{e}")));
    if let Some(head) = same.into_iter().flatten().next() {
        return open(head);
    }
    let near = std::fs::read_dir(own.parent()?).ok()?.take(2000).flatten();
    let near = near.filter(|f| {
        let ext = crate::extension(&f.path());
        matches!(ext.as_str(), "hea" | "vhdr")
            && f.metadata().is_ok_and(|m| m.is_file() && m.len() < 1 << 20)
    });
    let says = |t: &str| {
        t.lines().any(|l| {
            let own = l.trim().strip_prefix("DataFile=").unwrap_or(l);
            own.trim() == name || own.split_whitespace().next() == Some(name)
        })
    };
    let head = near
        .take(500)
        .filter_map(|f| Source::open(f.path()).ok().map(Arc::new))
        .find(|h| says(&text(h)))?;
    open(head)
}

/// 说明里要的、旁边没有的文件。
#[derive(Default)]
struct Lost {
    files: Vec<String>,
    kinds: usize,
    torn: bool,
}

impl Lost {
    fn told(self) -> Vec<String> {
        let mut out = Vec::new();
        if !self.files.is_empty() {
            out.push(tf!("缺少配套文件 {file}", file = list(&self.files)));
        }
        if self.kinds > 0 {
            let n = self.kinds;
            out.push(tf!("{n} 个通道的存储格式暂不支持，未显示", n = n));
        }
        if self.torn {
            out.push(crate::ended().to_owned());
        }
        out
    }
}

/// `.hea` 的一行信号。
#[derive(Clone, Debug)]
pub(super) struct Signal {
    file: String,
    kind: Option<Kind>,
    each: usize,
    skip: usize,
    gain: f64,
    base: f64,
    unit: String,
    name: String,
}

pub(super) struct Head {
    /// 分成几段的：每段叫什么、多长。
    parts: Vec<(String, usize)>,
    rate: f64,
    count: usize,
    start: Option<f64>,
    pub(super) signals: Vec<Signal>,
    notes: Vec<String>,
}

/// 开头是数字的那一截，和剩下的。
fn number(s: &str) -> (Option<f64>, &str) {
    let end = s.find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E')));
    let (head, rest) = s.split_at(end.unwrap_or(s.len()));
    (head.parse().ok(), rest)
}

pub(super) fn head(text: &str) -> Option<Head> {
    let lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let (notes, own): (Vec<&str>, Vec<&str>) = lines.partition(|l| l.starts_with('#'));
    let mut own = own.into_iter();
    let first: Vec<&str> = own.next()?.split_whitespace().collect();
    let count: usize = first.get(1)?.parse().ok()?;
    let (rate, _) = number(first.get(2).copied().unwrap_or("250"));
    let rate = rate.filter(|r| *r > 0.0 && r.is_finite())?;
    let start = || {
        let mut t = first.get(4)?.split(':').rev().map(|v| {
            let v: f64 = v.parse().unwrap_or(0.0);
            v as u32
        });
        let (s, m, h) = (t.next()?, t.next().unwrap_or(0), t.next().unwrap_or(0));
        let mut d = first.get(5)?.split('/').map(|v| v.parse::<u32>().ok());
        let (day, month, year) = (d.next()??, d.next()??, d.next()??);
        let good = (1..=12).contains(&month) && (1..=31).contains(&day) && h < 24 && m < 60;
        good.then(|| moment((i64::from(year), month, day), [h, m, s]))
    };
    let mut out = Head {
        parts: Vec::new(),
        rate,
        count: first.get(3).and_then(|v| v.parse().ok()).unwrap_or(0),
        start: start(),
        signals: Vec::new(),
        notes: (notes.iter())
            .map(|n| n.trim_start_matches('#').trim().to_owned())
            .filter(|n| !n.is_empty())
            .collect(),
    };
    if first[0].contains('/') {
        for l in own {
            let mut w = l.split_whitespace();
            let (name, n) = (w.next()?.to_owned(), w.next()?.parse().ok()?);
            out.parts.push((name, n));
        }
        return Some(out);
    }
    for l in own.take(count) {
        let w: Vec<&str> = l.split_whitespace().collect();
        let (kind, rest) = number(w.get(1)?);
        let kind = match kind? as u32 {
            16 => Some(Kind::I16 { big: false }),
            61 => Some(Kind::I16 { big: true }),
            160 => Some(Kind::Offset16),
            80 => Some(Kind::Offset8),
            24 => Some(Kind::I24),
            32 => Some(Kind::I32),
            212 => Some(Kind::Pair),
            310 => Some(Kind::Three { packed: false }),
            311 => Some(Kind::Three { packed: true }),
            508 => Some(Kind::Flac(8)),
            516 => Some(Kind::Flac(16)),
            524 => Some(Kind::Flac(24)),
            _ => None,
        };
        // `x2` 一帧里有两个数、`+128` 前面跳过几个字节。
        let after = |mark: char| {
            let own = rest.split_once(mark)?.1;
            number(own.trim_start_matches('+')).0
        };
        let (gain, rest) = number(w.get(2).copied().unwrap_or_default());
        let zero = w.get(4).and_then(|v| v.parse().ok()).unwrap_or(0.0);
        let base = rest.strip_prefix('(').and_then(|r| number(r).0);
        let gain = gain.filter(|g| *g != 0.0 && g.is_finite());
        let unit = rest.split_once('/').map_or("mV", |r| r.1);
        out.signals.push(Signal {
            file: w[0].to_owned(),
            kind,
            each: after('x').map_or(1, |v| v as usize).clamp(1, 1 << 16),
            skip: after('+').map_or(0, |v| v.max(0.0) as usize),
            gain: gain.unwrap_or(200.0),
            base: base.unwrap_or(zero),
            unit: if w.len() > 2 { unit } else { "mV" }.replace('_', " "),
            name: w.get(8..).unwrap_or_default().join(" "),
        });
    }
    (!out.signals.is_empty()).then_some(out)
}

/// 一段信号：几个通道同一个文件的，一帧一帧挨着放。
fn ways(own: &Path, h: &Head, lost: &mut Lost) -> Vec<(usize, Way)> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < h.signals.len() {
        let name = &h.signals[at].file;
        let long = h.signals[at..].iter().take_while(|s| s.file == *name);
        let group = &h.signals[at..at + long.count()];
        let step: usize = group.iter().map(|s| s.each).sum();
        // 数据写在说明自己后面的叫 `-`，没有数据的通道叫 `~`。
        if name == "~" {
            at += group.len();
            continue;
        }
        let mut file = beside(own, name);
        if file.is_none() && !lost.files.contains(name) {
            lost.files.push(name.clone());
        }
        if matches!(group[0].kind, Some(Kind::Flac(_)))
            && let Some(f) = &mut file
        {
            let (data, whole) = unpacked(f.bytes(), group);
            lost.torn |= !whole;
            *f = Arc::new(Source::from_vec(f.path(), data));
        }
        let mut first = 0;
        for (i, s) in group.iter().enumerate() {
            if let (Some(kind), Some(f)) = (s.kind, &file) {
                out.push((
                    at + i,
                    Way {
                        file: Some(Arc::clone(f)),
                        kind,
                        skip: s.skip,
                        first,
                        each: s.each,
                        step,
                        scale: 1.0 / s.gain,
                        base: s.base,
                        void: match kind {
                            Kind::I16 { .. } | Kind::Offset16 => Some(-32768.0),
                            Kind::I24 => Some(-8_388_608.0),
                            Kind::I32 => Some(-2_147_483_648.0),
                            Kind::Flac(bits) => Some(-f64::from(1u32 << (bits - 1))),
                            _ => None,
                        },
                    },
                ));
            } else if s.kind.is_none() {
                lost.kinds += 1;
            }
            first += s.each;
        }
        at += group.len();
    }
    out
}

/// 解开 FLAC：里面每个通道一条，换成一帧一帧挨着放。第二个值：是不是完整。
pub(super) fn unpacked(b: &[u8], group: &[Signal]) -> (Vec<u8>, bool) {
    /// 解开以后最多这么多个数。
    const LARGE: usize = 1 << 27;
    let (count, each) = (group.len(), group[0].each);
    let blocks = b.strip_prefix(b"fLaC").unwrap_or(b);
    let mut at = 0;
    // 前面几块写的是采样率、备注一类；最后一块的最高位是 1。
    while let Some(&[kind, x, y, z]) = blocks.get(at..).and_then(|b| b.first_chunk()) {
        at += 4 + u32::from_be_bytes([0, x, y, z]) as usize;
        if kind & 0x80 != 0 {
            break;
        }
    }
    let info = specular_flac::StreamInfo::from_config(b).ok();
    let mut d = specular_flac::Decoder::new(info);
    let mut all: Vec<i32> = Vec::new();
    let mut whole = info.is_some_and(|i| usize::from(i.channels) == count);
    for f in specular_flac::frames(blocks.get(at..).unwrap_or_default()) {
        if !whole || all.len() > LARGE {
            whole = false;
            break;
        }
        whole = d.decode_i32(f, &mut all).is_ok();
    }
    let mut out = Vec::with_capacity(all.len() * 4);
    for frame in all.chunks_exact(count * each) {
        for signal in 0..count {
            for k in 0..each {
                out.extend(frame[k * count + signal].to_le_bytes());
            }
        }
    }
    (out, whole)
}

/// 一次心跳或者别的事用什么字母写。
fn letter(code: u16) -> Option<&'static str> {
    const ALL: [&str; 42] = [
        "", "N", "L", "R", "a", "V", "F", "J", "A", "S", "E", "j", "/", "Q", "~", "", "|", "", "s",
        "T", "*", "D", "\u{22}", "=", "p", "B", "^", "t", "+", "u", "?", "!", "[", "]", "e", "n",
        "@", "x", "f", "(", ")", "r",
    ];
    let own = ALL.get(usize::from(code)).copied();
    own.filter(|l| !l.is_empty())
}

/// 旁边的 `.atr`：每两个字节一件事，高六位是哪种，低十位是离上一件多少个采样点。
fn marks(b: &[u8], rate: f64) -> Vec<Event> {
    let mut out: Vec<Event> = Vec::new();
    let mut time = 0i64;
    let mut at = 0;
    while let Some(own) = b.get(at..at + 2) {
        let v = u16::from_le_bytes([own[0], own[1]]);
        at += 2;
        let (code, more) = (v >> 10, v & 0x3FF);
        match code {
            0 if more == 0 => break,
            // 离得太远的，后面四个字节写多远（高的一半在前）。
            59 => {
                let Some(&[a, b, c, d]) = b.get(at..).and_then(|b| b.first_chunk()) else {
                    break;
                };
                time += i64::from(i32::from_le_bytes([c, d, a, b]));
                at += 4;
            }
            60..=62 => {}
            // 上一件事还写了几个字。
            63 => {
                let n = usize::from(more);
                let says = b.get(at..at + n).unwrap_or_default();
                let says = String::from_utf8_lossy(says);
                let says = says.trim_matches(['\0', ' ']);
                if let Some(last) = out.last_mut().filter(|_| !says.is_empty()) {
                    last.says = format!("{} {says}", last.says);
                    last.beat = false;
                }
                at += n + n % 2;
            }
            _ => {
                time += i64::from(more);
                if let Some(says) = letter(code) {
                    out.push(Event {
                        at: time as f64 / rate,
                        says: says.to_owned(),
                        // 正常的、左右束支传导阻滞的、起搏的，一次接一次，不必一一列出。
                        beat: matches!(code, 1..=3 | 12 | 38),
                    });
                }
            }
        }
    }
    out.sort_by(|a, b| a.at.total_cmp(&b.at));
    out
}

fn text(source: &Source) -> String {
    let b = source.bytes();
    let b = &b[..b.len().min(1 << 22)];
    match std::str::from_utf8(b) {
        Ok(s) => s.to_owned(),
        Err(_) => b.iter().map(|c| char::from(*c)).collect(),
    }
}

fn show(
    source: &Arc<Source>,
    own: Record,
    more: Vec<(&str, String)>,
    lost: Lost,
) -> Result<Arc<dyn Session>> {
    let fast = (0..own.leads.len()).filter_map(|i| own.data.runs(i).first());
    let fast = fast.map(|r| 1.0 / r.gap).fold(0.0, f64::max);
    let mut about = Facts {
        title: t!("波形记录").to_owned(),
        rows: Vec::new(),
    };
    let mut add = |label: &str, v: String| about.rows.push((label.to_owned(), v));
    if let Some(s) = own.start {
        add(t!("开始时间"), date(s));
    }
    add(t!("时长"), clock(own.whole));
    add(t!("导联数量"), grouped(own.leads.len() as u64));
    add(t!("采样率"), rate(fast));
    for (label, v) in more.into_iter().filter(|m| !m.1.is_empty()) {
        add(label, v);
    }
    facts::put(source, about);
    remarks::put(source, lost.told());
    super::strip::open(source, own)
}

/// PhysioNet 的记录；不是的返回空，照文本看。
pub fn physio(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let main = head(&text(source))?;
    let mut lost = Lost::default();
    let mut leads: Vec<Lead> = Vec::new();
    let mut all: Vec<(Vec<Run>, Vec<Way>)> = Vec::new();
    let mut from = 0;
    let own = source.path();
    let mut put = |h: &Head, count: usize, from: usize, lost: &mut Lost| {
        for (i, w) in ways(own, h, lost) {
            let s = &h.signals[i];
            let name = match s.name.is_empty() {
                true => tf!("通道 {n}", n = i + 1),
                false => s.name.clone(),
            };
            let held = w.file.as_ref().map_or(0, |f| f.bytes().len());
            // 文件里真有几帧（按最省地方的存法粗略估一下，读的时候超出的当没有）。
            let bits = match w.kind {
                Kind::Offset8 => 8,
                Kind::Three { .. } => 11,
                Kind::Pair => 12,
                Kind::I24 => 24,
                Kind::I32 | Kind::F32 | Kind::Flac(_) => 32,
                _ => 16,
            };
            let frames = held.saturating_sub(w.skip) * 8 / (bits * w.step);
            let count = if count == 0 { frames } else { count };
            lost.torn |= frames + 1 < count;
            let run = Run {
                at: from as f64 / h.rate,
                gap: 1.0 / h.rate / w.each as f64,
                count: count.min(frames + 1) * w.each,
            };
            // 分成几段的，名字一样的接在同一行。
            let same = leads.iter().position(|l| l.name == name);
            let k = match same
                .filter(|k| from > 0 && all[*k].0.last().is_some_and(|r| r.at < run.at))
            {
                Some(k) => k,
                None => {
                    leads.push(Lead {
                        name,
                        unit: s.unit.clone(),
                    });
                    all.push((Vec::new(), Vec::new()));
                    all.len() - 1
                }
            };
            all[k].0.push(run);
            all[k].1.push(w);
        }
    };
    if main.parts.is_empty() {
        put(&main, main.count, 0, &mut lost);
    } else {
        for (name, n) in &main.parts {
            // 长度是零的一段只列出有哪些通道，`~` 是中断。
            if *n > 0 && name != "~" {
                let part = beside(own, &format!("{name}.hea")).and_then(|s| head(&text(&s)));
                match part {
                    Some(h) => put(&h, *n, from, &mut lost),
                    None => lost.files.push(format!("{name}.hea")),
                }
            }
            from += n;
        }
    }
    if leads.is_empty() && !lost.files.is_empty() {
        let all = lost.told().swap_remove(0);
        return Some(Err(crate::told(&all)));
    }
    if leads.is_empty() && lost.kinds == 0 {
        // 分段的记录里，第一段只列出有哪些通道。
        return Some(Err(crate::told(t!("文件只列出了通道，没有波形数据"))));
    }
    let ends = all.iter().flat_map(|a| a.0.last());
    let whole = ends
        .map(|r| r.at + r.gap * r.count as f64)
        .fold(0.0, f64::max);
    let stem = own.file_stem().unwrap_or_default().to_string_lossy();
    let mut events = ["atr", "qrs"].into_iter();
    let events = events.find_map(|e| beside(own, &format!("{stem}.{e}")));
    let events = events
        .map(|s| marks(s.bytes(), main.rate))
        .unwrap_or_default();
    let beats = events.iter().filter(|e| e.beat).count() as u64;
    let more = vec![
        (t!("备注"), main.notes.join("\n")),
        (
            t!("正常心搏"),
            if beats > 0 {
                grouped(beats)
            } else {
                String::new()
            },
        ),
    ];
    let fast = all.iter().flat_map(|a| a.0.first());
    let fast = fast.map(|r| 1.0 / r.gap).fold(0.0, f64::max);
    let record = Record {
        leads,
        data: Box::new(Files { all }),
        whole,
        start: main.start,
        events,
        span: if fast >= 40.0 {
            SPAN
        } else {
            round(500.0 / fast.max(1e-6))
        },
        fit: false,
        format: Format::Jcamp,
    };
    Some(show(source, record, more, lost))
}

/// `[段]` 下面一行行 `名字=内容`。
fn settings(text: &str) -> Vec<(String, String, String)> {
    let mut part = String::new();
    let mut out = Vec::new();
    for l in text.lines().map(str::trim) {
        if let Some(name) = l.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            part = name.trim().to_ascii_lowercase();
        } else if !l.starts_with(';')
            && let Some((k, v)) = l.split_once('=')
        {
            out.push((
                part.clone(),
                k.trim().to_ascii_lowercase(),
                v.trim().to_owned(),
            ));
        }
    }
    out
}

/// BrainVision 的脑电；不是的返回空，照文本看。
pub fn brain(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let words = text(source);
    if !words.lines().next()?.to_ascii_lowercase().contains("brain") {
        return None;
    }
    let all = settings(&words);
    let get = |part: &str, key: &str| {
        let own = all.iter().find(|(p, k, _)| p == part && k == key);
        own.map(|o| o.2.as_str())
    };
    let own = source.path();
    let stem = own.file_stem().unwrap_or_default().to_string_lossy();
    let file = |key: &str| {
        let name = get("common infos", key)?.replace("$b", &stem);
        (!name.is_empty()).then_some(name)
    };
    let count: usize = get("common infos", "numberofchannels")?.parse().ok()?;
    let step: f64 = get("common infos", "samplinginterval")?.parse().ok()?;
    if count == 0 || count > 4096 || !(step > 0.0 && step.is_finite()) {
        return None;
    }
    let gap = step * 1e-6;
    let mut lost = Lost::default();
    let name = file("datafile")?;
    let Some(data) = beside(own, &name) else {
        lost.files.push(name);
        return Some(Err(crate::told(&lost.told()[0])));
    };
    let kind = match get("binary infos", "binaryformat").unwrap_or("INT_16") {
        "INT_16" => Kind::I16 { big: false },
        "UINT_16" => Kind::Offset16,
        "INT_32" => Kind::I32,
        "IEEE_FLOAT_32" => Kind::F32,
        _ => return Some(Err(crate::told(t!("暂不支持此文件的数据编码")))),
    };
    let ascii = |s: &str| s.eq_ignore_ascii_case("ascii");
    if get("common infos", "dataformat").is_some_and(ascii) {
        return Some(Err(crate::told(t!("暂不支持此文件的数据编码"))));
    }
    let wide = if matches!(kind, Kind::I32 | Kind::F32) {
        4
    } else {
        2
    };
    let samples = data.bytes().len() / wide / count;
    let aside = get("common infos", "dataorientation").unwrap_or_default();
    let aside = aside.eq_ignore_ascii_case("vectorized");
    let (mut leads, mut ways) = (Vec::new(), Vec::new());
    for i in 0..count {
        let own = get("channel infos", &format!("ch{}", i + 1)).unwrap_or_default();
        // 名字、参考电极、一格是多少、单位；名字里的逗号写成 `\1`。
        let mut w = own.split(',').map(|s| s.trim().replace("\\1", ","));
        let name = w.next().filter(|n| !n.is_empty());
        let scale = w.nth(1).and_then(|v| v.parse().ok()).unwrap_or(1.0);
        let unit = w.next().filter(|u| !u.is_empty());
        leads.push(Lead {
            name: name.unwrap_or_else(|| tf!("通道 {n}", n = i + 1)),
            unit: unit.unwrap_or_else(|| "µV".to_owned()),
        });
        let run = Run {
            at: 0.0,
            gap,
            count: samples,
        };
        let way = Way {
            file: Some(Arc::clone(&data)),
            kind,
            skip: 0,
            first: if aside { i * samples } else { i },
            each: 1,
            step: if aside { 1 } else { count },
            scale,
            base: if kind == Kind::Offset16 {
                -32768.0
            } else {
                0.0
            },
            void: None,
        };
        ways.push((vec![run], vec![way]));
    }
    let mut start = None;
    let mut events = Vec::new();
    let notes = file("markerfile").and_then(|n| beside(own, &n));
    let notes = notes.map(|s| settings(&text(&s))).unwrap_or_default();
    for (_, _, v) in notes.iter().filter(|n| n.0 == "marker infos") {
        // 哪种、说了什么、第几个采样点（从一数起）、多长、哪个通道、什么时候。
        let w: Vec<String> = v.split(',').map(|s| s.trim().replace("\\1", ",")).collect();
        let Some(at) = w.get(2).and_then(|v| v.parse::<f64>().ok()) else {
            continue;
        };
        let at = (at - 1.0).max(0.0) * gap;
        if w[0] == "New Segment" {
            let when = w.get(5).filter(|d| d.len() >= 14 && d.is_ascii());
            let part = |a: usize, z: usize| when?[a..z].parse::<u32>().ok();
            let when = || {
                let (y, m, d) = (part(0, 4)?, part(4, 6)?, part(6, 8)?);
                let t = [part(8, 10)?, part(10, 12)?, part(12, 14)?];
                (y > 0 && m > 0 && d > 0).then(|| moment((i64::from(y), m, d), t))
            };
            if start.is_none() {
                start = when().map(|s| s - at);
            }
            if at == 0.0 {
                continue;
            }
        }
        let says = w[1].split_whitespace().collect::<Vec<_>>().join(" ");
        events.push(Event {
            at,
            says: if says.is_empty() { w[0].clone() } else { says },
            beat: false,
        });
    }
    events.sort_by(|a, b| a.at.total_cmp(&b.at));
    let record = Record {
        leads,
        data: Box::new(Files { all: ways }),
        whole: samples as f64 * gap,
        start,
        events,
        span: if gap <= 0.025 {
            SPAN
        } else {
            round(500.0 * gap)
        },
        fit: false,
        format: Format::Jcamp,
    };
    Some(show(source, record, Vec::new(), lost))
}
