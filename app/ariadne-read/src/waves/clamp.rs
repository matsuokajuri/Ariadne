//! 膜片钳的记录：Axon 的 `.abf`，Clampex 和 AxoScope 存的，新旧两版。文件头里写着每个通道怎么把
//! 采到的数换成真的电流电压；数据里各个通道的数轮流放。分次扫描的首尾相接，一次一页。

use std::sync::Arc;

use ariadne_lang::{grouped, t, tf};
use specular_core::Source;
use specular_decode::{Format, Result, Session};

use super::strip::{Event, Lead, Record, Run, Signals, clock, date, moment, tidy};
use crate::facts::{self, Facts};
use crate::remarks;

pub fn is(b: &[u8]) -> bool {
    b.len() > 512 && (b.starts_with(b"ABF ") || b.starts_with(b"ABF2"))
}

struct Bytes<'a>(&'a [u8]);

impl Bytes<'_> {
    fn low<const N: usize>(&self, at: usize) -> Option<[u8; N]> {
        self.0.get(at..at.checked_add(N)?)?.try_into().ok()
    }
    fn half(&self, at: usize) -> Option<i16> {
        self.low(at).map(i16::from_le_bytes)
    }
    fn int(&self, at: usize) -> Option<i32> {
        self.low(at).map(i32::from_le_bytes)
    }
    fn size(&self, at: usize) -> Option<usize> {
        usize::try_from(self.int(at)?).ok()
    }
    fn real(&self, at: usize) -> Option<f64> {
        self.low(at).map(|v| f64::from(f32::from_le_bytes(v)))
    }
    fn word(&self, at: usize, n: usize) -> Option<String> {
        self.0.get(at..at.checked_add(n)?).map(text)
    }
}

fn text(b: &[u8]) -> String {
    let own = b.split(|c| *c == 0).next().unwrap_or(b);
    let own = encoding_rs::WINDOWS_1252.decode(own).0;
    own.trim().to_owned()
}

/// 一个通道：存的数乘 `scale` 加 `base` 是真的值。
struct Channel {
    name: String,
    unit: String,
    scale: f64,
    base: f64,
}

struct Head {
    channels: Vec<Channel>,
    /// 数据从第几个字节起，一共几个数，是不是小数。
    from: usize,
    count: usize,
    real: bool,
    /// 同一个通道隔几秒一个数。
    gap: f64,
    /// 每次扫描每个通道几个数；连着记的只有一次。
    sweeps: Vec<usize>,
    /// 几秒的时候写的什么。
    tags: Vec<(f64, String)>,
    start: Option<f64>,
}

/// 采到的数换成真的值要除的那些。
struct Gain {
    instrument: f64,
    signal: f64,
    program: f64,
    telegraph: Option<f64>,
    offset: f64,
    range: f64,
    steps: f64,
}

impl Gain {
    fn channel(&self, name: String, unit: String, real: bool) -> Channel {
        let some = |v: f64| if v.is_finite() && v != 0.0 { v } else { 1.0 };
        let all = some(self.instrument)
            * some(self.signal)
            * some(self.program)
            * self.telegraph.map_or(1.0, some);
        let (scale, base) = match real {
            // 存的已经是真的值。
            true => (1.0, 0.0),
            false => (some(self.range) / some(self.steps) / all, self.offset),
        };
        Channel {
            name,
            unit,
            scale,
            base: if base.is_finite() { base } else { 0.0 },
        }
    }
}

fn day(date: usize, seconds: u32) -> Option<f64> {
    let (y, m, d) = (date / 10_000, date / 100 % 100, date % 100);
    // 早年只写两位年份。
    let y = if y < 100 { y + 1900 } else { y };
    ((1..=12).contains(&m) && (1..=31).contains(&d)).then(|| {
        let s = seconds.min(86_399);
        moment(
            (y as i64, m as u32, d as u32),
            [s / 3600, s / 60 % 60, s % 60],
        )
    })
}

/// 每次扫描多少个数：有一张表的照表，不然按说好的长度分。
fn split(count: usize, wide: usize, listed: &[usize], each: usize) -> Vec<usize> {
    let all = count / wide.max(1);
    let own: Vec<usize> = listed.iter().map(|n| n / wide.max(1)).collect();
    if own.len() > 1 && own.iter().sum::<usize>() <= all && own.iter().all(|n| *n > 0) {
        return own;
    }
    let each = each / wide.max(1);
    if each > 0 && each < all {
        return vec![each; all / each];
    }
    vec![all]
}

fn old(b: &Bytes) -> Option<Head> {
    let n = usize::try_from(b.half(120)?)
        .ok()
        .filter(|n| (1..=16).contains(n))?;
    let real = b.half(100)? == 1;
    let skip = usize::try_from(b.half(14)?).unwrap_or(0);
    let from = b.size(40)?.checked_mul(512)? + skip * if real { 4 } else { 2 };
    let unit = b.real(130)?;
    let gap = b.real(122)? * n as f64 * 1e-6;
    let mut channels = Vec::new();
    for k in 0..n {
        let i = usize::try_from(b.half(410 + k * 2)?)
            .ok()
            .filter(|i| *i < 16)?;
        let of = |at: usize| b.real(at + i * 4);
        let told = b.half(4512 + i * 2).is_some_and(|v| v != 0);
        let gain = Gain {
            instrument: of(922)?,
            signal: of(1050)?,
            program: of(730)?,
            telegraph: of(4576).filter(|_| told),
            offset: of(986)? - of(1114)?,
            range: b.real(244)?,
            steps: f64::from(b.int(252)?),
        };
        let (name, unit) = (b.word(442 + i * 10, 10)?, b.word(602 + i * 8, 8)?);
        channels.push(gain.channel(name, unit, real));
    }
    let count = b.size(10)?;
    let listed: Vec<usize> = match (b.size(92)?, b.size(96)?) {
        (0, _) | (_, 0) => Vec::new(),
        (at, many) => (0..many.min(1 << 20))
            .map_while(|i| b.size(at * 512 + i * 8 + 4))
            .collect(),
    };
    // 3 是连着记的。
    let sweeps = match b.half(8)? {
        3 => vec![count / n],
        _ => split(count, n, &listed, b.size(138)?),
    };
    let tags = tags(b, b.size(44)? * 512, b.size(48)?, unit, gap / n as f64);
    Some(Head {
        channels,
        from,
        count,
        real,
        gap,
        sweeps,
        tags,
        start: b
            .size(20)
            .zip(b.size(24))
            .and_then(|(d, s)| day(d, s as u32)),
    })
}

/// 一条 64 个字节：什么时候、写的话。
fn tags(b: &Bytes, from: usize, many: usize, unit: f64, gap: f64) -> Vec<(f64, String)> {
    let step = if unit > 0.0 { unit * 1e-6 } else { gap };
    let mut all: Vec<(f64, String)> = (0..many.min(100_000))
        .filter(|_| from > 0)
        .map_while(|i| {
            let at = from.checked_add(i * 64)?;
            Some((f64::from(b.int(at)?) * step, b.word(at + 4, 56)?))
        })
        .collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    all
}

fn new(b: &Bytes) -> Option<Head> {
    // 每段：从第几块起、一项多长、几项。
    let part = |i: usize| {
        let at = 76 + i * 16;
        Some((
            b.size(at)?.checked_mul(512)?,
            b.size(at + 4)?,
            b.size(at + 8)?,
        ))
    };
    let (protocol, ..) = part(0)?;
    let (adc, each, n) = part(1)?;
    let (from, wide, count) = part(10)?;
    if n == 0 || n > 64 || each < 82 {
        return None;
    }
    let names = {
        let (at, len, many) = part(9)?;
        let own = b.0.get(at..at.checked_add(len.checked_mul(many)?)?)?;
        // 前面 44 个字节说一共几句。
        let own = match own.strip_prefix(b"SSCH") {
            Some(rest) => rest.get(40..)?,
            None => own,
        };
        own.split(|c| *c == 0).map(text).collect::<Vec<_>>()
    };
    // 从一数起，零是没有。
    let word = |i: i32| {
        let i = usize::try_from(i).ok()?.checked_sub(1)?;
        names.get(i).cloned()
    };
    let real = b.half(30)? == 1;
    if wide != if real { 4 } else { 2 } {
        return None;
    }
    let mut channels = Vec::new();
    for i in 0..n {
        let at = adc + i * each;
        let of = |k: usize| b.real(at + k);
        let gain = Gain {
            instrument: of(40)?,
            signal: of(48)?,
            program: of(28)?,
            telegraph: of(6).filter(|_| b.half(at + 2).is_some_and(|v| v != 0)),
            offset: of(44)? - of(52)?,
            range: b.real(protocol + 110)?,
            steps: f64::from(b.int(protocol + 118)?),
        };
        let name = b.int(at + 74).and_then(word).unwrap_or_default();
        let unit = b.int(at + 78).and_then(word).unwrap_or_default();
        channels.push(gain.channel(name, unit, real));
    }
    let gap = b.real(protocol + 2)? * 1e-6;
    let (at, size, many) = part(15)?;
    let listed: Vec<usize> = (0..many.min(1 << 20))
        .filter(|_| at > 0 && size >= 8)
        .map_while(|i| b.size(at + i * size + 4))
        .collect();
    let sweeps = match b.half(protocol)? {
        3 => vec![count / n],
        _ => split(count, n, &listed, b.size(protocol + 22)?),
    };
    let (at, size, many) = part(11)?;
    let many = if size == 64 { many } else { 0 };
    let ms = b.size(20)? as u32;
    Some(Head {
        channels,
        from,
        count,
        real,
        gap,
        sweeps,
        tags: tags(b, at, many, b.real(protocol + 14)?, gap / n as f64),
        start: b.size(16).and_then(|d| day(d, ms / 1000)),
    })
}

struct Clamp {
    head: Head,
    source: Arc<Source>,
    runs: Vec<Run>,
    /// 每次扫描从每个通道的第几个数起。
    firsts: Vec<usize>,
}

impl Signals for Clamp {
    fn runs(&self, _: usize) -> &[Run] {
        &self.runs
    }

    fn values(&self, lead: usize, run: usize, part: std::ops::Range<usize>) -> Vec<f64> {
        let (b, h) = (Bytes(self.source.bytes()), &self.head);
        let (n, own) = (h.channels.len(), &h.channels[lead]);
        let first = self.firsts[run];
        part.map(|i| {
            let k = (first + i) * n + lead;
            let v = match h.real {
                true => b.real(h.from + k * 4),
                false => b.half(h.from + k * 2).map(f64::from),
            };
            v.map_or(f64::NAN, |v| v * own.scale + own.base)
        })
        .collect()
    }
}

pub fn open(source: &Arc<Source>) -> Result<Arc<dyn Session>> {
    let own = Bytes(source.bytes());
    let head = match source.bytes().starts_with(b"ABF2") {
        true => new(&own),
        false => old(&own),
    };
    let head = head
        .filter(|h| h.gap.is_finite() && h.gap > 0.0 && h.gap < 1e6)
        .ok_or_else(crate::broken)?;
    let mut told = Vec::new();
    let wide = if head.real { 4 } else { 2 };
    let held = source.bytes().len().saturating_sub(head.from) / wide;
    if held < head.count {
        told.push(crate::ended().to_owned());
    }
    let n = head.channels.len();
    let (mut runs, mut firsts, mut at) = (Vec::new(), Vec::new(), 0usize);
    for count in &head.sweeps {
        let count = (*count).min((held / n).saturating_sub(at));
        if count == 0 {
            break;
        }
        runs.push(Run {
            at: at as f64 * head.gap,
            gap: head.gap,
            count,
        });
        firsts.push(at);
        at += count;
    }
    let whole = at as f64 * head.gap;
    let several = runs.len() > 1;
    // 分次扫描的一次一页；连着记的一页放一万个数上下。
    let span = match runs.iter().map(|r| r.count).max() {
        Some(most) if several => most as f64 * head.gap,
        _ => tidy(10_000.0 * head.gap),
    };
    let mut events: Vec<Event> = Vec::new();
    if several {
        events.extend(runs.iter().enumerate().map(|(i, r)| Event {
            at: r.at,
            says: tf!("第 {n} 次扫描", n = i + 1),
            beat: false,
        }));
    } else {
        // 标记按实验的时间记，首尾相接以后对不上，只有连着记的才画。
        events.extend(head.tags.iter().map(|(at, says)| Event {
            at: *at,
            says: says.clone(),
            beat: false,
        }));
    }
    let mut about = Facts {
        title: t!("波形记录").to_owned(),
        rows: Vec::new(),
    };
    let mut add = |label: &str, v: String| {
        if !v.is_empty() {
            about.rows.push((label.to_owned(), v));
        }
    };
    add(t!("开始时间"), head.start.map(date).unwrap_or_default());
    add(t!("时长"), clock(whole));
    add(t!("导联数量"), grouped(n as u64));
    if several {
        add(t!("扫描次数"), grouped(runs.len() as u64));
    }
    let rate = (1000.0 / head.gap).round() / 1000.0;
    add(t!("采样率"), format!("{rate} Hz"));
    if several && !head.tags.is_empty() {
        let all: Vec<&str> = head.tags.iter().map(|t| &*t.1).collect();
        add(t!("标记"), all.join("; "));
    }
    facts::put(source, about);
    remarks::put(source, told);
    let leads = (head.channels.iter())
        .map(|c| Lead {
            name: c.name.clone(),
            unit: c.unit.clone(),
        })
        .collect();
    let start = head.start;
    let own = Record {
        leads,
        data: Box::new(Clamp {
            head,
            source: Arc::clone(source),
            runs,
            firsts,
        }),
        whole,
        start,
        events,
        span,
        fit: false,
        format: Format::Jcamp,
    };
    super::strip::open(source, own)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(b: &mut [u8], at: usize, v: &[u8]) {
        b[at..at + v.len()].copy_from_slice(v);
    }

    /// 两个通道、两次扫描，每次三个数。
    fn data() -> Vec<u8> {
        let all = [0i16, 16_384, 1, 0, 2, 0, 10, 8192, 11, 0, 12, 0];
        all.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    fn first() -> Vec<u8> {
        let mut b = vec![0; 6144];
        put(&mut b, 0, b"ABF ");
        for (at, v) in [(8, 5i16), (100, 0), (120, 2), (410, 1), (412, 0)] {
            put(&mut b, at, &v.to_le_bytes());
        }
        let date = [
            (10, 12i32),
            (20, 20_040_506),
            (24, 3661),
            (40, 12),
            (138, 6),
            (252, 32_768),
        ];
        for (at, v) in date {
            put(&mut b, at, &v.to_le_bytes());
        }
        for (at, v) in [(122, 50.0f32), (244, 10.0)] {
            put(&mut b, at, &v.to_le_bytes());
        }
        for i in 0..2 {
            for (at, v) in [(730, 1.0f32), (922, 0.5), (1050, 1.0)] {
                put(&mut b, at + i * 4, &v.to_le_bytes());
            }
        }
        put(&mut b, 442, b"Vm        Im        ");
        put(&mut b, 602, b"mV      pA      ");
        b.extend(data());
        b
    }

    fn second() -> Vec<u8> {
        let mut b = vec![0; 512 * 5];
        put(&mut b, 0, b"ABF2");
        put(&mut b, 16, &20_040_506i32.to_le_bytes());
        put(&mut b, 20, &3_661_000i32.to_le_bytes());
        for (i, v) in [
            (0, [1, 512, 1]),
            (1, [2, 128, 2]),
            (9, [3, 60, 1]),
            (10, [5, 2, 12]),
        ] {
            for (k, v) in v.iter().enumerate() {
                put(&mut b, 76 + i * 16 + k * 4, &i32::to_le_bytes(*v));
            }
        }
        put(&mut b, 512, &5i16.to_le_bytes());
        put(&mut b, 514, &100f32.to_le_bytes());
        put(&mut b, 512 + 22, &6i32.to_le_bytes());
        put(&mut b, 512 + 110, &10f32.to_le_bytes());
        put(&mut b, 512 + 118, &32_768i32.to_le_bytes());
        for (i, (name, unit)) in [(2, 3), (4, 5)].into_iter().enumerate() {
            let at = 1024 + i * 128;
            for (k, v) in [(28, 1.0f32), (40, 0.5), (48, 1.0)] {
                put(&mut b, at + k, &v.to_le_bytes());
            }
            put(&mut b, at + 74, &i32::to_le_bytes(name));
            put(&mut b, at + 78, &i32::to_le_bytes(unit));
        }
        put(&mut b, 1536, b"SSCH");
        put(&mut b, 1536 + 44, b"\0Im\0pA\0Vm\0mV\0");
        b.extend(data());
        b
    }

    #[test]
    fn sweeps_of_both_versions() {
        for (b, new_one) in [(first(), false), (second(), true)] {
            assert!(is(&b));
            let own = Bytes(&b);
            let head = if new_one { new(&own) } else { old(&own) }.unwrap();
            assert_eq!(head.sweeps, [3, 3]);
            assert!((head.gap - 1e-4).abs() < 1e-9);
            assert!(head.start.is_some());
            let names: Vec<&str> = head.channels.iter().map(|c| &*c.name).collect();
            assert_eq!(names, ["Im", "Vm"]);
            assert_eq!(head.channels[0].unit, "pA");
            let own = Clamp {
                source: Arc::new(Source::from_vec("a.abf", b.clone())),
                runs: Vec::new(),
                firsts: vec![0, 3],
                head,
            };
            // 满格十伏分成 32768 份，放大了一半。
            assert_eq!(own.values(1, 0, 0..2), [10.0, 0.0]);
            assert_eq!(own.values(1, 1, 0..1), [5.0]);
            assert_eq!(own.values(0, 1, 2..3), [12.0 * 20.0 / 32_768.0]);
            let source = Arc::new(Source::from_vec("a.abf", b.clone()));
            assert_eq!(open(&source).unwrap().page_count(), 2);
            // 坏了的不会出错。
            for i in (4..b.len()).step_by(3) {
                let mut b = b.clone();
                b[i] = 0xFF;
                let _ = open(&Arc::new(Source::from_vec("a.abf", b)));
            }
            for n in (0..b.len()).step_by(97) {
                let _ = open(&Arc::new(Source::from_vec("a.abf", b[..n].to_vec())));
            }
        }
    }
}
