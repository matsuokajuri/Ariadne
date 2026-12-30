//! ORC（`.orc`）：Hadoop 上按列存的数据表。目录在文件末尾，行分成一条条，每条里一列有几段：哪些行有值、
//! 数、文字的长度、字典……看到哪一条才解哪一条里要看的列。

use std::borrow::Cow;
use std::ops::Range;
use std::sync::Arc;

use rayon::prelude::*;
use specular_core::Source;
use specular_decode::DecodeError;
use specular_gis::arrow::{date_text, timestamp_text, tz_offset};
use specular_gis::codec;

use super::columns::{Kept, MOST, decimal};
use super::{Datum, Kind, Made, Records};

/// 一列一次最多解多少个值。
const MANY: usize = MOST / 8;
/// 套在里面的列最多几层。
const DEEP: usize = 32;
/// 2015 年元旦：时间从写文件那台电脑所在时区的这一刻算起。
const EPOCH: i64 = 1_420_070_400;

pub fn is_orc(b: &[u8]) -> bool {
    // 末尾是说明有多长，前面紧挨着的是说明里最后一项：标记。
    b.len() > 16 && b.starts_with(b"ORC") && (b[..b.len() - 1].ends_with(b"ORC") || is_unsigned(b))
}

/// 最早的写法说明里没有标记，只有几个数，头一个是页脚有多长。
fn is_unsigned(b: &[u8]) -> bool {
    let end = b.len() - 1;
    let from = end.saturating_sub(usize::from(b[end]));
    let (mut foot, mut how) = (0, 0);
    for item in Proto(&b[from..end]) {
        match item {
            (1, Item::Int(n)) => foot = n,
            (2, Item::Int(n)) => how = n,
            (3..=6, Item::Int(_)) => {}
            _ => return false,
        }
    }
    b[from] == 8 && foot > 0 && foot < from as u64 && how <= 6
}

/// 开头是，末尾不是：没下载完。
pub fn is_cut(b: &[u8]) -> bool {
    b.starts_with(b"ORC")
}

// ---------------------------------------------------------------- 目录

#[derive(Clone, Copy)]
pub(crate) enum Item<'a> {
    Int(u64),
    Bytes(&'a [u8]),
}

/// 一段 protobuf：一项项的编号和内容。读到坏的地方就停。
pub(crate) struct Proto<'a>(pub &'a [u8]);

fn varint(b: &mut &[u8]) -> Option<u64> {
    let mut v = 0u64;
    for k in 0..10 {
        let (x, rest) = b.split_first()?;
        *b = rest;
        v |= u64::from(x & 0x7F) << (7 * k);
        if x & 0x80 == 0 {
            return Some(v);
        }
    }
    None
}

fn cut<'a>(b: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
    let (own, rest) = b.split_at_checked(n)?;
    *b = rest;
    Some(own)
}

impl<'a> Iterator for Proto<'a> {
    type Item = (u64, Item<'a>);

    fn next(&mut self) -> Option<Self::Item> {
        let key = varint(&mut self.0)?;
        let item = match key & 7 {
            0 => Item::Int(varint(&mut self.0)?),
            1 => Item::Bytes(cut(&mut self.0, 8)?),
            2 => {
                let n = usize::try_from(varint(&mut self.0)?).ok()?;
                Item::Bytes(cut(&mut self.0, n)?)
            }
            5 => Item::Bytes(cut(&mut self.0, 4)?),
            _ => return None,
        };
        Some((key >> 3, item))
    }
}

/// 一串整数：可能一个一项，也可能合在一项里。
fn several(item: Item<'_>, to: &mut Vec<usize>) {
    match item {
        Item::Int(n) => to.push(n as usize),
        Item::Bytes(mut b) => {
            while let Some(n) = varint(&mut b) {
                to.push(n as usize);
            }
        }
    }
}

#[derive(Default)]
struct Type {
    kind: u64,
    kids: Vec<usize>,
    names: Vec<String>,
}

impl Type {
    fn read(b: &[u8]) -> Type {
        let mut t = Type::default();
        for item in Proto(b) {
            match item {
                (1, Item::Int(n)) => t.kind = n,
                (2, i) => several(i, &mut t.kids),
                (3, Item::Bytes(b)) => t.names.push(String::from_utf8_lossy(b).into_owned()),
                _ => {}
            }
        }
        t
    }
}

struct Stripe {
    /// 各段从哪里起、说明从哪里起、有多长。
    at: u64,
    foot: u64,
    len: u64,
    rows: u64,
}

impl Stripe {
    fn read(b: &[u8]) -> Stripe {
        let mut n = [0u64; 6];
        for item in Proto(b) {
            if let (k @ 1..=5, Item::Int(v)) = item {
                n[k as usize] = v;
            }
        }
        Stripe {
            at: n[1],
            foot: n[1].saturating_add(n[2]).saturating_add(n[3]),
            len: n[4],
            rows: n[5],
        }
    }
}

/// 一条里的各段在哪，每列怎么写的。
#[derive(Default)]
struct Plan {
    /// 哪一列、是什么、在文件里的位置。
    parts: Vec<(usize, u64, Range<usize>)>,
    /// 写法，和字典里有几个词。
    ways: Vec<(u64, usize)>,
    zone: String,
}

#[derive(Clone, Copy, PartialEq)]
enum Codec {
    Plain,
    Deflate,
    Snappy,
    Lz4,
    Zstd,
    Brotli,
}

/// 一块块压缩的，拼起来。
fn unpack(codec: Codec, chunk: usize, mut b: &[u8]) -> Result<Cow<'_, [u8]>, String> {
    if codec == Codec::Plain {
        return Ok(Cow::Borrowed(b));
    }
    let torn = || crate::broken().to_string();
    let mut out = Vec::new();
    while !b.is_empty() {
        let h = cut(&mut b, 3).ok_or_else(torn)?;
        let h = usize::from(h[0]) | usize::from(h[1]) << 8 | usize::from(h[2]) << 16;
        let own = cut(&mut b, h >> 1).ok_or_else(torn)?;
        // 压不小的照原样放着。
        if h & 1 == 1 {
            out.extend_from_slice(own);
        } else {
            let part = match codec {
                Codec::Deflate => {
                    use std::io::Read;
                    let mut part = Vec::new();
                    flate2::read::DeflateDecoder::new(own)
                        .take(chunk as u64)
                        .read_to_end(&mut part)
                        .map_err(|_| torn())?;
                    part
                }
                Codec::Snappy => codec::snappy(own, chunk)?,
                Codec::Zstd => codec::zstd(own, chunk)?,
                Codec::Brotli => specular_brotli::decompress(own, chunk).map_err(|_| torn())?,
                _ => {
                    let mut part = Vec::new();
                    codec::lz4_block_into(own, &mut part, chunk)?;
                    part
                }
            };
            out.extend(part);
        }
        if out.len() > MOST {
            return Err(crate::broken().to_string());
        }
    }
    Ok(Cow::Owned(out))
}

// ---------------------------------------------------------------- 一串数

/// 同一个字节连着的，和不同的：一段段。
fn runs(mut b: &[u8], n: usize) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    while out.len() < n {
        let h = usize::from(*b.split_off_first()?);
        if h < 128 {
            let v = *b.split_off_first()?;
            out.extend(std::iter::repeat_n(v, h + 3));
        } else {
            out.extend_from_slice(cut(&mut b, 256 - h)?);
        }
    }
    out.truncate(n);
    Some(out)
}

/// 是或否，八个一字节，高位在前。
fn flags(b: &[u8], n: usize) -> Option<Vec<bool>> {
    let bytes = runs(b, n.div_ceil(8))?;
    Some(
        (0..n)
            .map(|i| bytes[i / 8] >> (7 - i % 8) & 1 == 1)
            .collect(),
    )
}

fn signed(v: u64) -> i64 {
    (v >> 1) as i64 ^ -((v & 1) as i64)
}

/// 头里的五位说的是几位一个数。
fn bits(code: u8) -> u32 {
    match code {
        0..=23 => u32::from(code) + 1,
        24 => 26,
        25 => 28,
        26 => 30,
        27 => 32,
        28 => 40,
        29 => 48,
        30 => 56,
        _ => 64,
    }
}

/// 不小于它的、写得出来的位数。
fn fixed(n: u32) -> u32 {
    (0..32).map(bits).find(|w| *w >= n).unwrap_or(64)
}

/// `n` 个数，每个 `w` 位，高位在前，末尾凑满一字节。
fn packed(b: &mut &[u8], n: usize, w: u32) -> Option<Vec<u64>> {
    let own = cut(b, (n * w as usize).div_ceil(8))?;
    let mask = u64::MAX >> (64 - w);
    let (mut held, mut have, mut at) = (0u128, 0, 0);
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        while have < w {
            held = held << 8 | u128::from(own[at]);
            at += 1;
            have += 8;
        }
        have -= w;
        out.push((held >> have) as u64 & mask);
    }
    Some(out)
}

fn high(b: &mut &[u8], n: usize) -> Option<u64> {
    Some(cut(b, n)?.iter().fold(0, |v, x| v << 8 | u64::from(*x)))
}

/// 整数，头一种写法：等差的一段，或者一个个写。
fn first(b: &mut &[u8], sign: bool, out: &mut Vec<i64>) -> Option<()> {
    let one = |b: &mut &[u8]| varint(b).map(|v| if sign { signed(v) } else { v as i64 });
    let h = usize::from(*b.split_off_first()?);
    if h < 128 {
        let step = i64::from(*b.split_off_first()? as i8);
        let base = one(b)?;
        out.extend((0..h as i64 + 3).map(|k| base.wrapping_add(k * step)));
    } else {
        for _ in 0..256 - h {
            out.push(one(b)?);
        }
    }
    Some(())
}

/// 整数，第二种写法：四种各有用处。
fn second(b: &mut &[u8], sign: bool, out: &mut Vec<i64>) -> Option<()> {
    let kind = |v: u64| if sign { signed(v) } else { v as i64 };
    let h = *b.split_off_first()?;
    let code = h >> 1 & 31;
    if h >> 6 == 0 {
        let v = kind(high(b, usize::from(h >> 3 & 7) + 1)?);
        out.extend(std::iter::repeat_n(v, usize::from(h & 7) + 3));
        return Some(());
    }
    let n = (usize::from(h & 1) << 8 | usize::from(*b.split_off_first()?)) + 1;
    match h >> 6 {
        1 => out.extend(packed(b, n, bits(code))?.into_iter().map(kind)),
        // 大多数很小，少数几个大的另外补上高位。
        2 => {
            let (p, q) = (*b.split_off_first()?, *b.split_off_first()?);
            let (wide, extra) = (usize::from(p >> 5) + 1, bits(p & 31));
            let gap = u32::from(q >> 5) + 1;
            let base = high(b, wide)?;
            let top = 1u64 << (wide * 8 - 1);
            let base = match base & top {
                0 => base as i64,
                _ => ((base & (top - 1)) as i64).wrapping_neg(),
            };
            let w = bits(code);
            let mut v = packed(b, n, w)?;
            let mut at = 0;
            let entry = fixed(gap + extra);
            for e in packed(b, usize::from(q & 31), entry)? {
                at += (e >> extra.min(63)) as usize;
                let more = e & (u64::MAX >> (64 - extra));
                *v.get_mut(at)? |= more.checked_shl(w).unwrap_or(0);
            }
            out.extend(v.into_iter().map(|v| base.wrapping_add(v as i64)));
        }
        // 只写相邻两个差多少。
        _ => {
            let mut v = kind(varint(b)?);
            let step = signed(varint(b)?);
            out.push(v);
            if code == 0 {
                out.extend((1..n as i64).map(|k| v.wrapping_add(step.wrapping_mul(k))));
            } else if n > 1 {
                v = v.wrapping_add(step);
                out.push(v);
                for d in packed(b, n - 2, bits(code))? {
                    let d = d as i64;
                    v = v.wrapping_add(if step < 0 { d.wrapping_neg() } else { d });
                    out.push(v);
                }
            }
        }
    }
    Some(())
}

/// 一段里的 `n` 个整数；`way` 是这一列的写法。
fn ints(mut b: &[u8], n: usize, sign: bool, way: u64) -> Option<Vec<i64>> {
    let mut out = Vec::new();
    while out.len() < n {
        match way {
            0 | 1 => first(&mut b, sign, &mut out)?,
            _ => second(&mut b, sign, &mut out)?,
        }
    }
    out.truncate(n);
    Some(out)
}

// ---------------------------------------------------------------- 一列

struct Col {
    /// 每行的值排第几，空的是 `u32::MAX`；没有空值的不记。
    order: Option<Vec<u32>>,
    body: Body,
}

enum Body {
    Yes(Vec<bool>),
    Ints(Vec<i64>),
    Days(Vec<i64>),
    Singles(Vec<f32>),
    Reals(Vec<f64>),
    /// 一个个接着写的字，和每个到哪儿为止；用字典的另有每行是第几个词。
    Words(Vec<u8>, Vec<usize>, Option<Vec<i64>>, bool),
    Sums(Vec<i128>, Vec<i64>),
    Moments(Vec<i64>, Vec<u32>),
    /// 每行的几项到哪儿为止；两列的是一对对的。
    List(Vec<usize>, Vec<Col>),
    Struct(Vec<Col>),
    /// 每行是哪一种、在那一种里排第几。
    Either(Vec<u8>, Vec<u32>, Vec<Col>),
}

/// 一段段的长度，变成每段到哪儿为止。
fn ends(v: Vec<i64>) -> Option<Vec<usize>> {
    let mut at = 0usize;
    let add = |n: i64| {
        at = at.checked_add(usize::try_from(n).ok()?)?;
        Some(at)
    };
    v.into_iter().map(add).collect()
}

impl Col {
    fn size(&self) -> usize {
        let all = |v: &[Col]| v.iter().map(Col::size).sum::<usize>();
        self.order.as_ref().map_or(0, |o| o.len() * 4)
            + match &self.body {
                Body::Yes(v) => v.len(),
                Body::Ints(v) | Body::Days(v) => v.len() * 8,
                Body::Singles(v) => v.len() * 4,
                Body::Reals(v) => v.len() * 8,
                Body::Words(b, e, p, _) => b.len() + (e.len() + p.as_ref().map_or(0, Vec::len)) * 8,
                Body::Sums(v, _) => v.len() * 24,
                Body::Moments(v, _) => v.len() * 12,
                Body::List(e, v) => e.len() * 8 + all(v),
                Body::Struct(v) => all(v),
                Body::Either(t, _, v) => t.len() * 5 + all(v),
            }
            + 64
    }
}

/// 夏令时怎么算：一年里从什么时候到什么时候（世界时，秒）。
fn summer(zone: &str, year: i64) -> Option<Option<(i64, i64)>> {
    // 从 1970 年起的天数；`n` 是当月第几个星期天，0 是最后一个。
    let sunday = |month: i64, n: i64| {
        let y = if month <= 2 { year - 1 } else { year };
        let (era, yoe) = (y.div_euclid(400), y.rem_euclid(400));
        let doy = (153 * ((month + 9) % 12) + 2) / 5;
        let first = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
        // 1970 年元旦是星期四。
        let to = (3 - first).rem_euclid(7);
        match n {
            0 => {
                first
                    + to
                    + if to + 28 < 31 - i64::from(month == 4) {
                        28
                    } else {
                        21
                    }
            }
            _ => first + to + (n - 1) * 7,
        }
    };
    let american = |west: i64| {
        let (a, b) = match year {
            2007.. => (sunday(3, 2), sunday(11, 1)),
            1987.. => (sunday(4, 1), sunday(10, 0)),
            _ => (sunday(4, 0), sunday(10, 0)),
        };
        Some((
            a * 86_400 + (west + 2) * 3600,
            b * 86_400 + (west + 1) * 3600,
        ))
    };
    Some(match zone {
        "America/New_York" | "US/Eastern" | "America/Toronto" | "America/Detroit" | "EST5EDT" => {
            american(5)
        }
        "America/Chicago" | "US/Central" | "America/Winnipeg" | "CST6CDT" => american(6),
        "America/Denver" | "US/Mountain" | "America/Edmonton" | "MST7MDT" => american(7),
        "America/Los_Angeles" | "US/Pacific" | "America/Vancouver" | "PST8PDT" => american(8),
        "Europe/London" | "Europe/Dublin" | "Europe/Lisbon" | "Europe/Berlin" | "Europe/Paris"
        | "Europe/Madrid" | "Europe/Rome" | "Europe/Amsterdam" | "Europe/Brussels"
        | "Europe/Vienna" | "Europe/Zurich" | "Europe/Stockholm" | "Europe/Oslo"
        | "Europe/Copenhagen" | "Europe/Prague" | "Europe/Warsaw" | "Europe/Budapest"
        | "Europe/Athens" | "Europe/Helsinki" | "Europe/Bucharest" | "Europe/Sofia" | "CET"
        | "MET" | "EET" | "WET" => {
            let b = if year < 1996 {
                sunday(9, 0)
            } else {
                sunday(10, 0)
            };
            Some((sunday(3, 0) * 86_400 + 3600, b * 86_400 + 3600))
        }
        "Asia/Shanghai"
        | "PRC"
        | "CTT"
        | "Asia/Chongqing"
        | "Asia/Hong_Kong"
        | "Hongkong"
        | "Asia/Taipei"
        | "Asia/Tokyo"
        | "Japan"
        | "JST"
        | "Asia/Seoul"
        | "ROK"
        | "Asia/Singapore"
        | "Singapore"
        | "Asia/Kolkata"
        | "Asia/Calcutta"
        | "IST"
        | "Asia/Bangkok"
        | "Asia/Jakarta"
        | "Asia/Manila"
        | "Asia/Dubai"
        | "Asia/Ho_Chi_Minh"
        | "Asia/Karachi"
        | "Asia/Dhaka"
        | "America/Phoenix"
        | "MST"
        | "EST"
        | "HST"
        | "Pacific/Honolulu"
        | "Africa/Johannesburg"
        | "Africa/Lagos"
        | "Africa/Nairobi"
        | "UCT"
        | "Zulu"
        | "Universal"
        | "Etc/UCT"
        | "Etc/Universal"
        | "Etc/Zulu"
        | "Etc/Greenwich"
        | "Greenwich"
        | "" => None,
        z if tz_offset(z.trim_start_matches("GMT").trim_start_matches("UTC")).is_some() => None,
        z if tz_offset(z).is_some() || z.starts_with("Etc/GMT") => None,
        _ => return None,
    })
}

/// 那里的冬令时比世界时早几个小时；只有用夏令时的才要知道。
fn winter(zone: &str) -> i64 {
    match zone {
        "America/New_York" | "US/Eastern" | "America/Toronto" | "America/Detroit" | "EST5EDT" => -5,
        "America/Chicago" | "US/Central" | "America/Winnipeg" | "CST6CDT" => -6,
        "America/Denver" | "US/Mountain" | "America/Edmonton" | "MST7MDT" => -7,
        "America/Los_Angeles" | "US/Pacific" | "America/Vancouver" | "PST8PDT" => -8,
        "Europe/London" | "Europe/Dublin" | "Europe/Lisbon" | "WET" => 0,
        "Europe/Athens" | "Europe/Helsinki" | "Europe/Bucharest" | "Europe/Sofia" | "EET" => 2,
        _ => 1,
    }
}

/// 从 2015 年元旦算起的秒数，是当地钟上的几点（当作世界时来写）。
fn local(zone: &str, s: i64) -> i64 {
    let wall = EPOCH.saturating_add(s);
    let year = date_text(wall.div_euclid(86_400));
    let year = year.rsplitn(3, '-').nth(2).and_then(|y| y.parse().ok());
    let real = wall.saturating_sub(winter(zone) * 3600);
    match year.and_then(|y| summer(zone, y)).flatten() {
        Some((a, b)) if (a..b).contains(&real) => wall.saturating_add(3600),
        _ => wall,
    }
}

struct Orc {
    source: Arc<Source>,
    codec: Codec,
    chunk: usize,
    types: Vec<Type>,
    heads: Vec<String>,
    /// 每一列是哪种；最外面不是一组字段的，就只有它自己。
    tops: Vec<usize>,
    stripes: Vec<Stripe>,
    starts: Vec<u64>,
    kept: Kept<Col>,
}

fn slice(b: &[u8], at: u64, len: u64) -> Option<&[u8]> {
    let at = usize::try_from(at).ok()?;
    b.get(at..at.checked_add(usize::try_from(len).ok()?)?)
}

impl Orc {
    fn plan(&self, s: &Stripe) -> Option<Plan> {
        let foot = slice(self.source.bytes(), s.foot, s.len)?;
        let foot = unpack(self.codec, self.chunk, foot).ok()?;
        let mut plan = Plan::default();
        let mut at = usize::try_from(s.at).ok()?;
        for item in Proto(&foot) {
            match item {
                (1, Item::Bytes(b)) => {
                    let mut n = [0u64; 4];
                    for (k, i) in Proto(b) {
                        if let (1..=3, Item::Int(v)) = (k, i) {
                            n[k as usize] = v;
                        }
                    }
                    let end = at.checked_add(usize::try_from(n[3]).ok()?)?;
                    plan.parts.push((n[2] as usize, n[1], at..end));
                    at = end;
                }
                (2, Item::Bytes(b)) => {
                    let mut way = (0, 0);
                    for i in Proto(b) {
                        match i {
                            (1, Item::Int(n)) => way.0 = n,
                            (2, Item::Int(n)) => way.1 = n as usize,
                            _ => {}
                        }
                    }
                    plan.ways.push(way);
                }
                (3, Item::Bytes(b)) => plan.zone = String::from_utf8_lossy(b).into_owned(),
                _ => {}
            }
        }
        Some(plan)
    }

    fn part(&self, plan: &Plan, id: usize, kind: u64) -> Result<Option<Cow<'_, [u8]>>, String> {
        let Some((.., r)) = plan.parts.iter().find(|p| (p.0, p.1) == (id, kind)) else {
            return Ok(None);
        };
        let b = (self.source.bytes().get(r.clone())).ok_or_else(|| crate::ended().to_owned())?;
        unpack(self.codec, self.chunk, b).map(Some)
    }

    /// 第 `id` 种的一列，`n` 行。
    fn col(&self, plan: &Plan, id: usize, n: usize, deep: usize) -> Result<Col, String> {
        let bad = || crate::broken().to_string();
        let t = self.types.get(id).filter(|_| deep < DEEP).ok_or_else(bad)?;
        if n > MANY {
            return Err(bad());
        }
        let (mut order, mut count) = (None, n);
        if let Some(b) = self.part(plan, id, 0)? {
            let mut k = 0;
            let one = |has: bool| {
                k += u32::from(has);
                if has { k - 1 } else { u32::MAX }
            };
            let v: Vec<u32> = flags(&b, n).ok_or_else(bad)?.into_iter().map(one).collect();
            count = k as usize;
            order = (count < n).then_some(v);
        }
        let (way, words) = plan.ways.get(id).copied().unwrap_or_default();
        // 一个值也没有的，后面几段可能根本没写。
        let part = |kind| match self.part(plan, id, kind) {
            Ok(None) if count > 0 && kind != 1 => Err(bad()),
            r => r.map(Option::unwrap_or_default),
        };
        let ints = |b: &[u8], n, sign| ints(b, n, sign, way).ok_or_else(bad);
        let kid = |k: usize, n| match t.kids.get(k) {
            // 里面的总排在后面，绕不成圈。
            Some(c) if *c > id => self.col(plan, *c, n, deep + 1),
            _ => Err(bad()),
        };
        let body = match t.kind {
            0 => Body::Yes(flags(&part(1)?, count).ok_or_else(bad)?),
            1 => {
                let v = runs(&part(1)?, count).ok_or_else(bad)?;
                Body::Ints(v.into_iter().map(|v| i64::from(v as i8)).collect())
            }
            2..=4 => Body::Ints(ints(&part(1)?, count, true)?),
            15 => Body::Days(ints(&part(1)?, count, true)?),
            5 => {
                let b = part(1)?;
                let v = b.as_chunks::<4>().0.get(..count).ok_or_else(bad)?;
                Body::Singles(v.iter().map(|v| f32::from_le_bytes(*v)).collect())
            }
            6 => {
                let b = part(1)?;
                let v = b.as_chunks::<8>().0.get(..count).ok_or_else(bad)?;
                Body::Reals(v.iter().map(|v| f64::from_le_bytes(*v)).collect())
            }
            7 | 8 | 16 | 17 => {
                let (data, n, picks) = match way {
                    1 | 3 => (3, words, Some(ints(&part(1)?, count, false)?)),
                    _ => (1, count, None),
                };
                let data = match data {
                    3 => self.part(plan, id, 3)?.unwrap_or_default(),
                    _ => part(1)?,
                };
                if n > MANY {
                    return Err(bad());
                }
                let to = match n {
                    0 => Vec::new(),
                    _ => ends(ints(&part(2)?, n, false)?).ok_or_else(bad)?,
                };
                if to.last().is_some_and(|e| *e > data.len()) {
                    return Err(bad());
                }
                Body::Words(data.into_owned(), to, picks, t.kind == 8)
            }
            9 | 18 => {
                let s = ints(&part(1)?, count, true)?;
                let ns = ints(&part(5)?, count, false)?;
                let zone = if t.kind == 18 { "" } else { plan.zone.as_str() };
                // 末尾的零另外记着有几个。
                let ns: Vec<u32> = (ns.into_iter())
                    .map(|v| match (v as u64 >> 3, v & 7) {
                        (n, 0) => n as u32,
                        (n, z) => (n as u32).saturating_mul(10u32.pow(z as u32 + 1)),
                    })
                    .collect();
                let fixed = |(s, ns): (i64, &u32)| {
                    // 1970 年以前带零头的，写的时候往后进了一秒。
                    let back = s.saturating_add(EPOCH) < 0 && *ns > 999_999;
                    local(zone, s.saturating_sub(i64::from(back)))
                };
                let s = s.into_iter().zip(&ns).map(fixed).collect();
                Body::Moments(s, ns)
            }
            14 => {
                let b = part(1)?;
                let mut b = &b[..];
                let mut v = Vec::new();
                for _ in 0..count {
                    let (mut n, mut k) = (0u128, 0);
                    loop {
                        let x = *b.split_off_first().ok_or_else(bad)?;
                        n |= u128::from(x & 0x7F).checked_shl(k).unwrap_or(0);
                        k += 7;
                        if x & 0x80 == 0 {
                            break;
                        }
                    }
                    v.push((n >> 1) as i128 ^ -((n & 1) as i128));
                }
                Body::Sums(v, ints(&part(5)?, count, true)?)
            }
            10 | 11 => {
                let to = ends(ints(&part(2)?, count, false)?).ok_or_else(bad)?;
                let all = to.last().copied().unwrap_or(0);
                let kids = (0..t.kids.len().min(2)).map(|k| kid(k, all));
                Body::List(to, kids.collect::<Result<_, _>>()?)
            }
            12 => {
                let kids = (0..t.kids.len()).map(|k| kid(k, count));
                Body::Struct(kids.collect::<Result<_, _>>()?)
            }
            13 => {
                let tags = runs(&part(1)?, count).ok_or_else(bad)?;
                let mut seen = vec![0u32; t.kids.len()];
                let mut at = Vec::new();
                for t in &tags {
                    let n = seen.get_mut(usize::from(*t)).ok_or_else(bad)?;
                    at.push(*n);
                    *n += 1;
                }
                let kids = (seen.iter().enumerate()).map(|(k, n)| kid(k, *n as usize));
                Body::Either(tags, at, kids.collect::<Result<_, _>>()?)
            }
            _ => return Err(bad()),
        };
        Ok(Col { order, body })
    }

    fn cell(&self, id: usize, c: &Col, row: usize) -> Datum {
        let row = match &c.order {
            Some(o) => match o.get(row) {
                Some(i) if *i != u32::MAX => *i as usize,
                _ => return Datum::null(),
            },
            None => row,
        };
        let t = &self.types[id];
        let kid = |c: &Col, k: usize, row| self.cell(t.kids[k], c, row).text;
        let got = match &c.body {
            Body::Yes(v) => v.get(row).map(|v| Datum::yes(*v)),
            Body::Ints(v) => v.get(row).map(|v| Datum::int(*v)),
            Body::Days(v) => v.get(row).map(|v| Datum::text(date_text(*v))),
            Body::Singles(v) => v.get(row).map(|v| Datum {
                text: format!("{v:?}"),
                kind: Kind::Number((*v).into()),
            }),
            Body::Reals(v) => v.get(row).map(|v| Datum::real(*v)),
            Body::Words(b, ends, picks, raw) => {
                let i = match picks {
                    Some(p) => p.get(row).and_then(|p| usize::try_from(*p).ok()),
                    None => Some(row),
                };
                let of = |i: usize| {
                    let from = if i == 0 { 0 } else { *ends.get(i - 1)? };
                    b.get(from..*ends.get(i)?)
                };
                i.and_then(of).map(|s| match raw {
                    true => Datum::bytes(s, s.len() as u64),
                    false => Datum::text(String::from_utf8_lossy(s)),
                })
            }
            Body::Sums(v, scale) => (v.get(row).zip(scale.get(row)))
                .map(|(v, s)| decimal(*v, i32::try_from(*s).unwrap_or(0))),
            Body::Moments(s, ns) => s.get(row).zip(ns.get(row)).map(|(s, ns)| {
                let mut text = timestamp_text(*s, 1).replace('T', " ");
                if *ns > 0 {
                    text += format!(".{ns:09}").trim_end_matches('0');
                }
                Datum::text(text)
            }),
            Body::List(ends, kids) => ends.get(row).map(|end| {
                let from = if row == 0 { 0 } else { ends[row - 1] };
                let pairs = t.kind == 11;
                let mut s = String::from(if pairs { "{" } else { "[" });
                for i in from..*end {
                    if i > from {
                        s += ", ";
                    }
                    if s.len() > 100_000 {
                        s.push('…');
                        break;
                    }
                    for (k, c) in kids.iter().enumerate() {
                        s += if k > 0 { ": " } else { "" };
                        s += &kid(c, k, i);
                    }
                }
                s.push(if pairs { '}' } else { ']' });
                Datum::text(s)
            }),
            Body::Struct(kids) => {
                let one = |(k, c): (usize, &Col)| {
                    let name = t.names.get(k).map_or("", String::as_str);
                    format!("{name}: {}", kid(c, k, row))
                };
                let all: Vec<String> = kids.iter().enumerate().map(one).collect();
                Some(Datum::text(format!("{{{}}}", all.join(", "))))
            }
            Body::Either(tags, at, kids) => tags.get(row).zip(at.get(row)).map(|(k, i)| {
                let k = usize::from(*k);
                self.cell(t.kids[k], &kids[k], *i as usize)
            }),
        };
        got.unwrap_or_else(Datum::null)
    }

    /// 第 `g` 条里的这几列。
    fn cols(&self, g: usize, cols: Range<usize>) -> Vec<Result<Arc<Col>, String>> {
        let mut out: Vec<_> = (cols.clone())
            .map(|c| self.kept.get((g, c)).ok_or_else(String::new))
            .collect();
        if out.iter().any(Result::is_err) {
            let s = &self.stripes[g];
            let plan = self.plan(s);
            out.par_iter_mut()
                .zip(cols)
                .filter(|(o, _)| o.is_err())
                .for_each(|(o, c)| {
                    let rows = usize::try_from(s.rows).unwrap_or(usize::MAX);
                    *o = match &plan {
                        Some(p) => self.col(p, self.tops[c], rows, 0).map(|col| {
                            let size = col.size();
                            self.kept.put((g, c), col, size)
                        }),
                        None => Err(crate::broken().to_string()),
                    }
                });
        }
        out
    }
}

impl Records for Orc {
    fn heads(&self) -> &[String] {
        &self.heads
    }

    fn count(&self) -> u64 {
        self.starts[self.starts.len() - 1]
    }

    fn quick(&self) -> bool {
        self.count().saturating_mul(self.heads.len() as u64) < 5_000_000
    }

    fn read(&self, from: u64, n: usize, cols: Range<usize>, _: bool) -> Vec<Vec<Datum>> {
        let end = (from + n as u64).min(self.count());
        let mut out = Vec::new();
        let mut at = from;
        while at < end {
            let g = self.starts.partition_point(|s| *s <= at) - 1;
            let to = end.min(self.starts[g + 1]);
            let got = self.cols(g, cols.clone());
            for r in at..to {
                let one = |(col, c): (&Result<Arc<Col>, String>, usize)| match col {
                    Ok(col) => self.cell(self.tops[c], col, (r - self.starts[g]) as usize),
                    Err(e) => Datum::faint(tf!("无法读取：{why}", why = e)),
                };
                out.push(got.iter().zip(cols.clone()).map(one).collect());
            }
            at = to;
        }
        out
    }
}

pub fn open(source: &Arc<Source>, name: String) -> Made {
    let b = source.bytes();
    if !is_orc(b) {
        return Err(DecodeError::Truncated("ORC".into()));
    }
    let broken = || DecodeError::Malformed("ORC".into());
    let end = b.len() - 1;
    let script = (end.checked_sub(usize::from(b[end]))).ok_or_else(broken)?;
    let (mut foot, mut how, mut chunk) = (0u64, 0, 256u64 << 10);
    for item in Proto(&b[script..end]) {
        match item {
            (1, Item::Int(n)) => foot = n,
            (2, Item::Int(n)) => how = n,
            (3, Item::Int(n)) => chunk = n,
            _ => {}
        }
    }
    let codec = match how {
        0 => Codec::Plain,
        1 => Codec::Deflate,
        2 => Codec::Snappy,
        4 => Codec::Lz4,
        5 => Codec::Zstd,
        6 => Codec::Brotli,
        n => {
            let name = match n {
                3 => "LZO".to_owned(),
                _ => n.to_string(),
            };
            return Err(crate::told(tf!("不支持 {name} 压缩方式", name)));
        }
    };
    // 一块最多 8 MB（长度只有二十三位）。
    let chunk = chunk.clamp(1, 1 << 23) as usize;
    let foot = (script as u64)
        .checked_sub(foot)
        .and_then(|at| slice(b, at, foot));
    let foot = unpack(codec, chunk, foot.ok_or_else(broken)?).map_err(|_| broken())?;
    let (mut types, mut stripes) = (Vec::new(), Vec::new());
    for item in Proto(&foot) {
        match item {
            (3, Item::Bytes(b)) => stripes.push(Stripe::read(b)),
            (4, Item::Bytes(b)) => types.push(Type::read(b)),
            _ => {}
        }
    }
    let root = types.first().ok_or_else(broken)?;
    let (heads, tops) = match root.kind {
        12 => (root.names.clone(), root.kids.clone()),
        _ => (vec![name.clone()], vec![0]),
    };
    if heads.len() != tops.len() || tops.iter().any(|t| *t >= types.len()) {
        return Err(broken());
    }
    let mut starts = vec![0u64];
    let mut torn = Vec::new();
    stripes.retain(|s| s.rows > 0);
    for s in &stripes {
        starts.push(starts[starts.len() - 1].saturating_add(s.rows.min(1 << 40)));
    }
    let what = super::extent("ORC", starts[starts.len() - 1], heads.len());
    let timed = types.iter().any(|t| t.kind == 9);
    let table = Orc {
        source: Arc::clone(source),
        codec,
        chunk,
        types,
        heads,
        tops,
        stripes,
        starts,
        kept: Kept::default(),
    };
    let zone = table.stripes.first().filter(|_| timed);
    let zone = zone.and_then(|s| table.plan(s)).map(|p| p.zone);
    if let Some(zone) = zone.filter(|z| summer(z, 2020).is_none()) {
        torn.push(tf!(
            "时间未按时区 {zone} 的夏令时调整，可能相差一小时",
            zone
        ));
    }
    Ok((
        what,
        vec![(name, Box::new(table) as Box<dyn Records>)],
        torn,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 规范里给的例子。
    #[test]
    fn runs_of_numbers() {
        let v2 = |b: &[u8], n| ints(b, n, false, 2).unwrap();
        assert_eq!(v2(&[0x0A, 0x27, 0x10], 5), [10_000; 5]);
        let direct = [0x5E, 0x03, 0x5C, 0xA1, 0xAB, 0x1E, 0xDE, 0xAD, 0xBE, 0xEF];
        assert_eq!(v2(&direct, 4), [23_713, 43_806, 57_005, 48_879]);
        let patched = [
            0x8E, 0x13, 0x2B, 0x21, 0x07, 0xD0, 0x1E, 0x00, 0x14, 0x70, 0x28, 0x32, 0x3C, 0x46,
            0x50, 0x5A, 0x64, 0x6E, 0x78, 0x82, 0x8C, 0x96, 0xA0, 0xAA, 0xB4, 0xBE, 0xFC, 0xE8,
        ];
        let mut want = vec![2030, 2000, 2020, 1_000_000];
        want.extend((204..220).map(|v| v * 10));
        assert_eq!(v2(&patched, 20), want);
        let delta = [0xC6, 0x09, 0x02, 0x02, 0x22, 0x42, 0x42, 0x46];
        assert_eq!(v2(&delta, 10), [2, 3, 5, 7, 11, 13, 17, 19, 23, 29]);
        let v1 = |b: &[u8], n| ints(b, n, false, 0).unwrap();
        assert_eq!(v1(&[0x61, 0x00, 0x07], 100), [7; 100]);
        assert_eq!(v1(&[0x61, 0xFF, 0x64], 100)[..3], [100, 99, 98]);
        assert_eq!(v1(&[0xFB, 2, 3, 6, 7, 11], 5), [2, 3, 6, 7, 11]);
        assert_eq!(runs(&[0x61, 0x00], 100).unwrap(), [0; 100]);
        assert_eq!(runs(&[0xFE, 0x44, 0x45], 2).unwrap(), [0x44, 0x45]);
        assert_eq!(flags(&[0xFF, 0x80], 3).unwrap(), [true, false, false]);
        assert!(ints(&[0x5E, 0x03, 0x5C], 4, false, 2).is_none());
    }

    #[test]
    fn clocks_in_summer() {
        let at = |zone, s| timestamp_text(local(zone, s), 1);
        // 当地 2020 年 7 月 1 日零点，比元旦起整天数少一小时。
        let july = 2008 * 86_400;
        assert_eq!(at("UTC", july), "2020-07-01T00:00:00");
        assert_eq!(at("Asia/Shanghai", july), "2020-07-01T00:00:00");
        for zone in ["America/Los_Angeles", "Europe/Berlin", "Europe/London"] {
            assert_eq!(at(zone, july - 3600), "2020-07-01T00:00:00", "{zone}");
            assert_eq!(at(zone, 86_400), "2015-01-02T00:00:00", "{zone}");
        }
        // 2020 年 3 月 8 日两点跳到三点；10 月 25 日三点回到两点。
        let spring = 1893 * 86_400 + 2 * 3600;
        assert_eq!(at("America/New_York", spring - 1), "2020-03-08T01:59:59");
        assert_eq!(at("America/New_York", spring), "2020-03-08T03:00:00");
        let autumn = 2124 * 86_400 + 2 * 3600;
        assert_eq!(at("Europe/Paris", autumn - 1), "2020-10-25T02:59:59");
        assert_eq!(at("Europe/Paris", autumn), "2020-10-25T02:00:00");
        assert!(summer("Australia/Sydney", 2020).is_none());
        assert_eq!(summer("GMT+08:00", 2020), Some(None));
    }

    fn vi(mut v: u64) -> Vec<u8> {
        let mut o = Vec::new();
        while v > 0x7F {
            o.push(v as u8 | 0x80);
            v >>= 7;
        }
        o.push(v as u8);
        o
    }

    fn n(k: u64, v: u64) -> Vec<u8> {
        [vi(k << 3), vi(v)].concat()
    }

    fn s(k: u64, b: &[u8]) -> Vec<u8> {
        [vi(k << 3 | 2), vi(b.len() as u64), b.to_vec()].concat()
    }

    /// 一个个写的整数，头一种写法。
    fn list(v: &[i64]) -> Vec<u8> {
        let mut o = vec![(256 - v.len()) as u8];
        for v in v {
            o.extend(vi(((v << 1) ^ (v >> 63)) as u64));
        }
        o
    }

    fn plain(v: &[u64]) -> Vec<u8> {
        let mut o = vec![(256 - v.len()) as u8];
        o.extend(v.iter().flat_map(|v| vi(*v)));
        o
    }

    pub(crate) fn sample(pack: bool) -> Vec<u8> {
        let wrap = |b: &[u8]| {
            if !pack {
                return b.to_vec();
            }
            use std::io::Write;
            let mut o = Vec::new();
            for part in b.chunks(40) {
                let mut e =
                    flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
                e.write_all(part).unwrap();
                let z = e.finish().unwrap();
                let (z, raw) = match z.len() < part.len() {
                    true => (&z[..], 0),
                    false => (part, 1),
                };
                o.extend(&((z.len() as u32) << 1 | raw).to_le_bytes()[..3]);
                o.extend(z);
            }
            o
        };
        // 四行；第三行的名字、第二行的列表是空的。
        let ty = |kind, kids: &[u64], names: &[&str]| {
            let kids: Vec<u8> = kids.iter().flat_map(|k| vi(*k)).collect();
            let names: Vec<u8> = names.iter().flat_map(|x| s(3, x.as_bytes())).collect();
            s(4, &[n(1, kind), s(2, &kids), names].concat())
        };
        let names = [
            "id", "名字", "花色", "price", "when", "day", "ok", "tags", "at", "x",
        ];
        let types = [
            ty(12, &[1, 2, 3, 4, 5, 6, 7, 8, 10, 13], &names),
            ty(4, &[], &[]),
            ty(7, &[], &[]),
            ty(7, &[], &[]),
            ty(14, &[], &[]),
            ty(9, &[], &[]),
            ty(15, &[], &[]),
            ty(0, &[], &[]),
            ty(10, &[9], &[]),
            ty(3, &[], &[]),
            ty(11, &[11, 12], &[]),
            ty(7, &[], &[]),
            ty(6, &[], &[]),
            ty(5, &[], &[]),
        ]
        .concat();
        let reals = |v: &[f64]| v.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
        let singles = |v: &[f32]| v.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
        let parts: Vec<(u64, u64, Vec<u8>)> = vec![
            (1, 6, b"index".to_vec()),
            (1, 1, vec![0x01, 0x01, 0x02]),
            (2, 0, vec![0xFF, 0b1101_0000]),
            (2, 1, "苹果梨kiwi".into()),
            (2, 2, plain(&[6, 3, 4])),
            (3, 1, plain(&[1, 0, 1, 1])),
            (3, 2, plain(&[3, 5])),
            (3, 3, b"redgreen".to_vec()),
            (4, 1, [vi(24_690), vi(9), vi(0), vi(2_000_000)].concat()),
            (4, 5, list(&[2, 3, 0, 2])),
            (5, 1, list(&[0, 86_400, -1_420_070_401, 3_661])),
            (
                5,
                5,
                plain(&[0, 5 << 3 | 7, 500 << 3 | 5, 123_456_789 << 3]),
            ),
            (6, 1, list(&[0, -1, 16_436, 18_262])),
            (7, 1, vec![0xFF, 0b1010_0000]),
            (8, 0, vec![0xFF, 0b1011_0000]),
            (8, 2, plain(&[2, 0, 3])),
            (9, 1, list(&[5, -6, 7, 8, 9])),
            (10, 2, plain(&[1, 0, 2, 0])),
            (11, 1, b"abc".to_vec()),
            (11, 2, plain(&[1, 1, 1])),
            (12, 1, reals(&[0.5, -1.25, 1e300])),
            (13, 1, singles(&[0.1, 2.0, -3.5, 1e-9])),
        ];
        let mut out = b"ORC".to_vec();
        let (mut foot, mut index) = (Vec::new(), 0);
        for (col, kind, b) in &parts {
            let b = wrap(b);
            if *kind == 6 {
                index += b.len();
            }
            foot.extend(s(
                1,
                &[n(1, *kind), n(2, *col), n(3, b.len() as u64)].concat(),
            ));
            out.extend(b);
        }
        let data = out.len() - 3 - index;
        for k in 0..14 {
            foot.extend(s(
                2,
                &if k == 3 {
                    [n(1, 1), n(2, 2)].concat()
                } else {
                    n(1, 0)
                },
            ));
        }
        foot.extend(s(3, b"Asia/Shanghai"));
        let foot = wrap(&foot);
        out.extend(&foot);
        let at = |a| [n(1, a), n(2, index as u64), n(3, data as u64)].concat();
        let one = s(3, &[at(3), n(4, foot.len() as u64), n(5, 4)].concat());
        let end = wrap(&[n(1, 3), n(2, 9), one, types, n(6, 4)].concat());
        out.extend(&end);
        let how = if pack { 1 } else { 0 };
        let last = [n(1, end.len() as u64), n(2, how), n(3, 256 << 10)].concat();
        let last = [last, n(5, 0), n(6, 1), s(8000, b"ORC")].concat();
        out.extend(&last);
        out.push(last.len() as u8);
        out
    }

    #[test]
    fn a_table() {
        for pack in [false, true] {
            let b = sample(pack);
            let source = Arc::new(Source::from_vec("a.orc", b.clone()));
            let (what, list, torn) = open(&source, "a".into()).unwrap();
            assert!(what.contains("ORC") && torn.is_empty(), "{what} {torn:?}");
            let t = &list[0].1;
            assert_eq!((t.count(), t.heads().len()), (4, 10));
            let rows: Vec<String> = (t.read(0, 9, 0..10, false).iter())
                .map(|r| {
                    r.iter()
                        .map(|d| d.text.as_str())
                        .collect::<Vec<_>>()
                        .join("|")
                })
                .collect();
            let want = [
                "1|苹果|green|123.45|2015-01-01 00:00:00|1970-01-01|true|[5, -6]|{a: 0.5}|0.1",
                "2|梨|red|-0.005|2015-01-02 00:00:00.5|1969-12-31|false|NULL|{}|2.0",
                "3|NULL|green|0|1969-12-31 23:59:58.5|2015-01-01|true|[]|{b: -1.25, c: 1e300}|-3.5",
                "4|kiwi|green|10000.00|2015-01-01 01:01:01.123456789|2020-01-01|false|[7, 8, 9]|{}|1e-9",
            ];
            assert_eq!(rows, want);
            assert_eq!(t.read(3, 1, 1..2, false)[0][0].text, "kiwi");
            // 最早的写法，末尾没有标记。
            let old = [&b[..b.len() - 8], &[b[b.len() - 1] - 7]].concat();
            let old = open(&Arc::new(Source::from_vec("a.orc", old)), "a".into());
            assert_eq!(old.unwrap().1[0].1.count(), 4);
            // 坏了的、没下载完的，不出错退出。
            for k in (0..b.len()).step_by(3) {
                let mut bad = b.clone();
                bad[k] ^= 0x55;
                for b in [bad, b[..k].to_vec()] {
                    let source = Arc::new(Source::from_vec("a.orc", b));
                    if let Ok((_, list, _)) = open(&source, "a".into()) {
                        let t = &list[0].1;
                        let _ = t.read(0, 9, 0..t.heads().len(), false);
                    }
                }
            }
        }
        assert!(
            open(
                &Arc::new(Source::from_vec("a.orc", b"ORC12".to_vec())),
                "a".into()
            )
            .is_err()
        );
    }
}
