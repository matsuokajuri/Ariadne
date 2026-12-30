//! EDF、EDF+ 和 BDF：开头写着每个导联叫什么、什么单位、一秒几个数；后面一段一段，
//! 每段里各个导联的数挨着放。EDF+ 还有一个专门写事件的导联。

use std::sync::Arc;

use ariadne_lang::{grouped, t};
use specular_core::Source;
use specular_decode::{Format, Result, Session};

use super::strip::{Event, Lead, Record, Run, Signals, clock, date, moment, round};
use crate::facts::{self, Facts};
use crate::remarks;

/// 一页这么多秒。
const SPAN: f64 = 10.0;

pub fn sniff(b: &[u8]) -> bool {
    let known = b.starts_with(b"0       ") || b.starts_with(b"\xFFBIOSEMI");
    known && read(b).is_some()
}

/// 一个导联。
struct Channel {
    name: String,
    unit: String,
    /// 存的数乘 `scale` 加 `base` 是真的值。
    scale: f64,
    base: f64,
    /// 每段里从第几个字节起、有几个数。
    at: usize,
    count: usize,
}

struct Head {
    leads: Vec<Channel>,
    /// 写事件的导联：从第几个字节起、多长。
    notes: Vec<(usize, usize)>,
    /// 一个数几个字节：EDF 两个，BDF 三个。
    wide: usize,
    /// 数据从哪儿起、一段多少字节、几段、一段几秒。
    from: usize,
    size: usize,
    records: usize,
    seconds: f64,
    torn: bool,
    patient: String,
    about: String,
    start: Option<f64>,
    /// 中间断开过的（EDF+D）。
    broken: bool,
}

fn words(b: &[u8]) -> String {
    let s: String = b.iter().map(|c| char::from(*c)).collect();
    s.trim_matches(['\0', ' ']).to_owned()
}

fn read(b: &[u8]) -> Option<Head> {
    let part = |at: usize, n: usize| b.get(at..at + n).map(words);
    let wide = if b[0] == 0xFF { 3 } else { 2 };
    let from: usize = part(184, 8)?.parse().ok()?;
    let kind = part(192, 44)?;
    let records: i64 = part(236, 8)?.parse().ok()?;
    let seconds: f64 = part(244, 8)?.replace(',', ".").parse().ok()?;
    let n: usize = part(252, 4)?.parse().ok()?;
    if n == 0 || n > 4096 || from != 256 + n * 256 || !(0.0..1e6).contains(&seconds) {
        return None;
    }
    let mut at = 256;
    let mut column = |size: usize| -> Option<Vec<String>> {
        let own = (0..n).map(|i| part(at + i * size, size)).collect();
        at += n * size;
        own
    };
    let names = column(16)?;
    let _sensors = column(80)?;
    let units = column(8)?;
    let [low, high, first, last] = [column(8)?, column(8)?, column(8)?, column(8)?];
    let _filters = column(80)?;
    let counts = column(8)?;
    let number = |s: &str| s.replace(',', ".").parse::<f64>().ok();
    let (mut leads, mut notes, mut size) = (Vec::new(), Vec::new(), 0);
    for i in 0..n {
        let count: usize = counts[i].parse().ok()?;
        if matches!(&*names[i], "EDF Annotations" | "BDF Annotations") {
            notes.push((size, count * wide));
        } else {
            let (low, high) = (number(&low[i])?, number(&high[i])?);
            let (first, last) = (number(&first[i])?, number(&last[i])?);
            let scale = match last == first {
                true => 1.0,
                false => (high - low) / (last - first),
            };
            leads.push(Channel {
                name: names[i].clone(),
                unit: units[i].clone(),
                scale,
                base: low - first * scale,
                at: size,
                count,
            });
        }
        size += count.checked_mul(wide)?;
    }
    if size == 0 {
        return None;
    }
    let held = (b.len() - from.min(b.len())) / size;
    let said = usize::try_from(records).unwrap_or(held);
    let two = |r: std::ops::Range<usize>| part(168 + r.start, r.len())?.parse::<u32>().ok();
    let when = || {
        let (d, m, y) = (two(0..2)?, two(3..5)?, two(6..8)?);
        let (h, min, s) = (two(8..10)?, two(11..13)?, two(14..16)?);
        let y = if y < 85 { 2000 + y } else { 1900 + y };
        Some(moment((i64::from(y), m, d), [h, min, s]))
    };
    Some(Head {
        leads,
        notes,
        wide,
        from,
        size,
        records: said.min(held),
        seconds: if seconds > 0.0 { seconds } else { 1.0 },
        torn: held < said,
        patient: part(8, 80)?,
        about: part(88, 80)?,
        start: when(),
        broken: kind.starts_with("EDF+D") || kind.starts_with("BDF+D"),
    })
}

impl Head {
    fn value(&self, b: &[u8], record: usize, lead: &Channel, i: usize) -> f64 {
        let at = self.from + record * self.size + lead.at + i * self.wide;
        let v = match b.get(at..at + self.wide) {
            Some(&[a, b]) => i32::from(i16::from_le_bytes([a, b])),
            Some(&[a, b, c]) => i32::from_le_bytes([0, a, b, c]) >> 8,
            _ => 0,
        };
        f64::from(v) * lead.scale + lead.base
    }

    fn whole(&self) -> f64 {
        self.records as f64 * self.seconds
    }

    /// 写下来的事件：第几秒、说了什么。
    fn events(&self, b: &[u8]) -> Vec<(f64, String)> {
        let mut out = Vec::new();
        for r in 0..self.records {
            for (at, long) in &self.notes {
                let from = self.from + r * self.size + at;
                let Some(b) = b.get(from..from + long) else {
                    continue;
                };
                for one in b.split(|c| *c == 0).filter(|o| !o.is_empty()) {
                    let mut parts = one.split(|c| *c == 0x14);
                    let when = parts.next().unwrap_or_default();
                    let when = when.split(|c| *c == 0x15).next().unwrap_or_default();
                    let when = std::str::from_utf8(when).ok().and_then(|s| s.parse().ok());
                    let Some(when) = when else { continue };
                    for says in parts.filter(|p| !p.is_empty()) {
                        out.push((when, String::from_utf8_lossy(says).into_owned()));
                    }
                }
            }
        }
        out.sort_by(|a: &(f64, String), b| a.0.total_cmp(&b.0));
        out
    }
}

struct Leads {
    head: Head,
    source: Arc<Source>,
    runs: Vec<Run>,
}

impl Signals for Leads {
    fn runs(&self, lead: usize) -> &[Run] {
        &self.runs[lead..=lead]
    }

    fn values(&self, lead: usize, _: usize, part: std::ops::Range<usize>) -> Vec<f64> {
        let (b, own) = (self.source.bytes(), &self.head.leads[lead]);
        part.map(|i| self.head.value(b, i / own.count, own, i % own.count))
            .collect()
    }
}

pub fn open(source: &Arc<Source>) -> Result<Arc<dyn Session>> {
    let b = source.bytes();
    let head = read(b).ok_or_else(crate::broken)?;
    if head.leads.is_empty() || head.records == 0 {
        return Err(crate::told(t!("文件中没有波形数据")));
    }
    let events = head.events(b).into_iter().map(|(at, says)| Event {
        at,
        says,
        beat: false,
    });
    let events = events.collect();
    // 变化慢的（比如每分钟记一次体温），一页多放一些。
    let fast = head.leads.iter().map(|l| l.count as f64 / head.seconds);
    let fast = fast.fold(0.0, f64::max);
    let span = if fast >= 40.0 {
        SPAN
    } else {
        round(500.0 / fast.max(1e-6))
    };
    let whole = head.whole();
    let mut told = Vec::new();
    if head.torn {
        told.push(crate::ended().to_owned());
    }
    if head.broken {
        told.push(t!("记录不连续，各段首尾相接显示").to_owned());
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
    add(t!("受试者"), head.patient.clone());
    add(t!("记录信息"), head.about.clone());
    add(t!("开始时间"), head.start.map(date).unwrap_or_default());
    add(t!("时长"), clock(whole));
    add(t!("导联数量"), grouped(head.leads.len() as u64));
    let rate = format!("{} Hz", (fast * 1000.0).round() / 1000.0);
    add(t!("采样率"), rate);
    facts::put(source, about);
    remarks::put(source, told);
    let leads = head.leads.iter().map(|l| Lead {
        name: l.name.clone(),
        unit: l.unit.clone(),
    });
    let leads = leads.collect();
    let start = head.start;
    let runs = head.leads.iter().map(|l| Run {
        at: 0.0,
        gap: head.seconds / l.count.max(1) as f64,
        count: head.records * l.count,
    });
    let runs = runs.collect();
    let own = Record {
        leads,
        data: Box::new(Leads {
            head,
            source: Arc::clone(source),
            runs,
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
