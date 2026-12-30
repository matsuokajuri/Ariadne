//! SPSS 的数据：`.sav`、压缩过的 `.zsav`，和给别的机器搬运用的文本格式 `.por`。
//!
//! 数据按每 8 个字节一段存着，压缩的把小整数换成一个字节。压缩的没法直接跳到第几行，
//! 先整个数一遍，每隔一些行记下位置。

use std::collections::HashMap;
use std::io::Read;
use std::ops::Range;
use std::sync::{Arc, Mutex, PoisonError};

use specular_core::Source;
use specular_decode::DecodeError;

use super::Made;
use super::coded::Charset;
use super::study::{
    self, Cut, Held, Names, Rows, Show, Since, Stored, Upto, Variable, number_kind, text_kind,
};

pub fn is_sav(b: &[u8]) -> bool {
    b.starts_with(b"$FL2") || b.starts_with(b"$FL3")
}

/// 一段多少字节。
const SEG: usize = 8;
/// 很长的文字分几列存，每列真正用上的字节数。
const PIECE: usize = 255;

fn bad(what: &str) -> DecodeError {
    DecodeError::Malformed(format!("SPSS {what}"))
}

/// SPSS 的格式：编号、名字。
const FORMATS: &[(u32, &str)] = &[
    (1, "A"),
    (2, "AHEX"),
    (3, "COMMA"),
    (4, "DOLLAR"),
    (5, "F"),
    (6, "IB"),
    (7, "PIBHEX"),
    (8, "P"),
    (9, "PIB"),
    (10, "PK"),
    (11, "RB"),
    (12, "RBHEX"),
    (15, "Z"),
    (16, "N"),
    (17, "E"),
    (20, "DATE"),
    (21, "TIME"),
    (22, "DATETIME"),
    (23, "ADATE"),
    (24, "JDATE"),
    (25, "DTIME"),
    (26, "WKDAY"),
    (27, "MONTH"),
    (28, "MOYR"),
    (29, "QYR"),
    (30, "WKYR"),
    (31, "PCT"),
    (32, "DOT"),
    (33, "CCA"),
    (34, "CCB"),
    (35, "CCC"),
    (36, "CCD"),
    (37, "CCE"),
    (38, "EDATE"),
    (39, "SDATE"),
    (40, "MTIME"),
    (41, "YMDHMS"),
];

/// 格式的写法和画法。
fn format(kind: u32, wide: u32, places: u8) -> (String, Show) {
    let name = FORMATS.iter().find(|f| f.0 == kind).map_or("", |f| f.1);
    let form = match (name, places) {
        ("", _) => String::new(),
        (n, 0) => format!("{n}{wide}"),
        (n, d) => format!("{n}{wide}.{d}"),
    };
    let since = |upto| Show::Date(Since::new((1582, 10, 14), 86_400.0), upto);
    let show = match kind {
        3 => Show::Comma(places),
        4 => Show::Money(places),
        5 | 15 | 16 | 33..=37 => Show::Fixed(places),
        20 | 23 | 24 | 38 | 39 => since(Upto::Day),
        22 | 41 => since(Upto::Second),
        21 | 25 | 40 => Show::Time(1.0),
        28 => since(Upto::Month),
        29 => since(Upto::Quarter),
        30 => since(Upto::Week),
        31 => Show::Percent(places, false),
        32 => Show::Dot(places),
        _ => Show::Plain,
    };
    (form, show)
}

/// 字典里的一列，长文字的后几段也各算一列。
struct Field {
    /// 从第几段起。
    at: usize,
    /// 0 是数字。
    wide: usize,
    short: Vec<u8>,
    label: Vec<u8>,
    print: u32,
    /// 正数是几个值，负数是一段范围（-3 另外还有一个值）。
    lost: (i32, Vec<[u8; 8]>),
}

/// 数据在哪儿。
enum Store {
    Plain(Arc<Source>, u64),
    Zipped(Zipped),
}

/// 一块块压缩的：每块在解开以后的哪儿、在文件的哪儿。
struct Zipped {
    source: Arc<Source>,
    blocks: Vec<[u64; 4]>,
    last: Mutex<Vec<(usize, Arc<Vec<u8>>)>>,
}

impl Zipped {
    fn block(&self, i: usize) -> Option<Arc<Vec<u8>>> {
        let hold = || self.last.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, b)) = hold().iter().find(|(n, _)| *n == i) {
            return Some(Arc::clone(b));
        }
        let [_, at, long, packed] = *self.blocks.get(i)?;
        let b = self.source.bytes();
        let b = b.get(at as usize..(at + packed) as usize)?;
        let mut out = Vec::new();
        let d = flate2::read::ZlibDecoder::new(b);
        d.take(long).read_to_end(&mut out).ok()?;
        let out = Arc::new(out);
        let mut held = hold();
        if held.len() >= 4 {
            held.remove(0);
        }
        held.push((i, Arc::clone(&out)));
        Some(out)
    }
}

/// 从某处起一段段往下读。
struct Walk<'a> {
    store: &'a Store,
    pos: u64,
    block: Option<(usize, u64, Arc<Vec<u8>>)>,
}

impl Walk<'_> {
    fn seg(&mut self) -> Option<[u8; SEG]> {
        let s = match self.store {
            Store::Plain(s, _) => {
                let at = usize::try_from(self.pos).ok()?;
                s.bytes().get(at..at + SEG)?.try_into().ok()?
            }
            Store::Zipped(z) => {
                let mut out = [0; SEG];
                for (i, o) in out.iter_mut().enumerate() {
                    *o = self.byte(z, self.pos + i as u64)?;
                }
                out
            }
        };
        self.pos += SEG as u64;
        Some(s)
    }

    fn byte(&mut self, z: &Zipped, at: u64) -> Option<u8> {
        if let Some((_, from, b)) = &self.block
            && let Some(v) = at.checked_sub(*from).and_then(|i| b.get(i as usize))
        {
            return Some(*v);
        }
        let i = z.blocks.partition_point(|b| b[0] <= at).checked_sub(1)?;
        let b = z.block(i)?;
        let from = z.blocks[i][0];
        let v = b.get((at - from) as usize).copied();
        self.block = Some((i, from, b));
        v
    }
}

/// 压缩的数据读到哪儿了。
#[derive(Clone, Copy)]
struct Mark {
    pos: u64,
    codes: [u8; SEG],
    at: u8,
}

struct Sav {
    store: Store,
    big: bool,
    packed: bool,
    bias: f64,
    sysmis: f64,
    /// 每列在第几段、多宽。
    fields: Vec<(usize, usize)>,
    segs: usize,
    count: u64,
    /// 每 `every` 行记一处。
    marks: Vec<Mark>,
    every: u64,
    charset: Charset,
}

/// 压缩数据里的下一段。
fn unpack(w: &mut Walk, m: &mut Mark, bias: f64, sysmis: f64, big: bool) -> Option<[u8; SEG]> {
    let number = |v: f64| {
        if big {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    };
    loop {
        if m.at as usize >= SEG {
            m.codes = w.seg()?;
            m.at = 0;
        }
        let code = m.codes[m.at as usize];
        m.at += 1;
        return Some(match code {
            0 => continue,
            252 => {
                // 数据到此为止。
                m.at -= 1;
                return None;
            }
            253 => w.seg()?,
            254 => [b' '; SEG],
            255 => number(sysmis),
            c => number(f64::from(c) - bias),
        });
    }
}

impl Sav {
    /// 数一遍有几行，记下位置。
    fn index(&mut self, told: Option<u64>) {
        let Store::Plain(_, start) = &self.store else {
            let Store::Zipped(z) = &self.store else {
                return;
            };
            let start = z.blocks.first().map_or(0, |b| b[0]);
            return self.count_packed(start, told);
        };
        let start = *start;
        if self.packed {
            return self.count_packed(start, told);
        }
        let Store::Plain(s, _) = &self.store else {
            return;
        };
        let have = (s.bytes().len() as u64).saturating_sub(start) / (self.segs * SEG) as u64;
        self.count = told.map_or(have, |n| n.min(have));
    }

    fn count_packed(&mut self, start: u64, told: Option<u64>) {
        self.every = (65_536 / self.segs as u64).max(1);
        let mut m = Mark {
            pos: start,
            codes: [0; SEG],
            at: SEG as u8,
        };
        let mut w = Walk {
            store: &self.store,
            pos: start,
            block: None,
        };
        let (mut marks, mut n) = (Vec::new(), 0u64);
        let most = told.unwrap_or(u64::MAX);
        'all: while n < most {
            if n.is_multiple_of(self.every) {
                m.pos = w.pos;
                marks.push(m);
            }
            for _ in 0..self.segs {
                if unpack(&mut w, &mut m, self.bias, self.sysmis, self.big).is_none() {
                    break 'all;
                }
            }
            n += 1;
        }
        self.marks = marks;
        self.count = n;
    }

    fn value(&self, row: &[u8], (at, wide): (usize, usize)) -> Stored {
        let b = &row[(at * SEG).min(row.len())..];
        if wide == 0 {
            let v = Cut::new(b, 0, self.big).f64().unwrap_or(self.sysmis);
            return if v == self.sysmis || v.is_nan() {
                Stored::Gone('.')
            } else {
                Stored::Number(v)
            };
        }
        // 每 256 个字节里最后一个是空着的。
        let text: Vec<u8> = (b.chunks(PIECE + 1).flat_map(|c| c.iter().take(PIECE)))
            .take(wide)
            .copied()
            .collect();
        Stored::Text(self.charset.text(text.trim_ascii_end()))
    }
}

impl Rows for Sav {
    fn count(&self) -> u64 {
        self.count
    }

    fn read(&self, from: u64, n: usize, cols: Range<usize>) -> Vec<Vec<Stored>> {
        let to = self.count.min(from.saturating_add(n as u64));
        if from >= to {
            return Vec::new();
        }
        let long = self.segs * SEG;
        let line = |row: &[u8]| {
            let f = self.fields[cols.clone()].iter();
            f.map(|f| self.value(row, *f)).collect()
        };
        if let (Store::Plain(s, start), false) = (&self.store, self.packed) {
            let at = |i: u64| (start + i * long as u64) as usize;
            let row = |i| s.bytes().get(at(i)..at(i) + long);
            return (from..to).map_while(row).map(line).collect();
        }
        let Some(m) = self.marks.get((from / self.every) as usize) else {
            return Vec::new();
        };
        let mut m = *m;
        let mut w = Walk {
            store: &self.store,
            pos: m.pos,
            block: None,
        };
        let mut row = vec![0; long];
        let mut out = Vec::with_capacity((to - from) as usize);
        for i in from / self.every * self.every..to {
            for s in row.chunks_exact_mut(SEG) {
                match unpack(&mut w, &mut m, self.bias, self.sysmis, self.big) {
                    Some(v) => s.copy_from_slice(&v),
                    None => return out,
                }
            }
            if i >= from {
                out.push(line(&row));
            }
        }
        out
    }
}

/// 文件头后面那些可有可无的说明。
#[derive(Default)]
struct Extra {
    code_page: i32,
    encoding: String,
    sysmis: Option<f64>,
    long_names: Vec<u8>,
    very_long: Vec<u8>,
    cases: Option<u64>,
    /// 长文字的编码：哪一列、什么值、什么意思。
    long_labels: Vec<u8>,
}

/// 一组编码，和用它的几列（在第几段）。
type Labels = Vec<(Vec<([u8; 8], Vec<u8>)>, Vec<usize>)>;

struct Dictionary {
    fields: Vec<Field>,
    segs: usize,
    labels: Labels,
    extra: Extra,
}

fn dictionary(c: &mut Cut) -> Option<Dictionary> {
    let mut d = Dictionary {
        fields: Vec::new(),
        segs: 0,
        labels: Vec::new(),
        extra: Extra::default(),
    };
    loop {
        match c.i32()? {
            2 => {
                let wide = c.i32()?;
                let has_label = c.i32()? != 0;
                let lost = c.i32()?;
                let print = c.u32()?;
                c.u32()?;
                let short = c.take(8)?.trim_ascii_end().to_vec();
                let mut label = Vec::new();
                if has_label {
                    let n = c.u32()? as usize;
                    label = c.take(n)?.to_vec();
                    c.take(n.next_multiple_of(4) - n)?;
                }
                let mut values = Vec::new();
                for _ in 0..lost.unsigned_abs().min(3) {
                    values.push(c.take(8)?.try_into().ok()?);
                }
                if wide >= 0 {
                    d.fields.push(Field {
                        at: d.segs,
                        wide: wide as usize,
                        short,
                        label,
                        print,
                        lost: (lost, values),
                    });
                }
                d.segs += 1;
            }
            3 => {
                let n = c.u32()?;
                let mut list = Vec::new();
                for _ in 0..n {
                    let value = c.take(8)?.try_into().ok()?;
                    let long = usize::from(c.u8()?);
                    let label = c.take(long)?.to_vec();
                    c.take((long + 1).next_multiple_of(8) - long - 1)?;
                    list.push((value, label));
                }
                if c.i32()? != 4 {
                    return None;
                }
                let n = c.u32()?;
                let mut on = Vec::new();
                for _ in 0..n {
                    on.push((c.u32()? as usize).checked_sub(1)?);
                }
                d.labels.push((list, on));
            }
            6 => {
                let n = c.u32()? as usize;
                c.take(n.checked_mul(80)?)?;
            }
            7 => {
                let (kind, size, n) = (c.i32()?, c.u32()? as usize, c.u32()? as usize);
                let body = c.take(size.checked_mul(n)?)?;
                let mut b = Cut::new(body, 0, c.big);
                let e = &mut d.extra;
                match kind {
                    3 => {
                        b.at = 28;
                        e.code_page = b.i32().unwrap_or(0);
                    }
                    4 => e.sysmis = b.f64(),
                    13 => e.long_names = body.to_vec(),
                    14 => e.very_long = body.to_vec(),
                    16 => {
                        b.at = 8;
                        e.cases = b.u64().filter(|n| *n < 1 << 48);
                    }
                    20 => e.encoding = String::from_utf8_lossy(body).trim().to_owned(),
                    21 => e.long_labels = body.to_vec(),
                    _ => {}
                }
            }
            999 => {
                c.i32()?;
                return Some(d);
            }
            _ => return None,
        }
    }
}

/// `短名=值` 一条条，中间隔着制表符。
fn pairs(b: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    b.split(|c| *c == b'\t').filter_map(|p| {
        let p = p.strip_prefix(b"\0").unwrap_or(p);
        let at = p.iter().position(|c| *c == b'=')?;
        Some((&p[..at], p[at + 1..].split(|c| *c == 0).next()?))
    })
}

pub fn open(source: &Arc<Source>, stem: String) -> Made {
    let b = source.bytes();
    let big = match (Cut::new(b, 64, false).u32(), Cut::new(b, 64, true).u32()) {
        (Some(2 | 3), _) => false,
        (_, Some(2 | 3)) => true,
        _ => return Err(bad("header")),
    };
    let mut c = Cut::new(b, 72, big);
    let head = (|| Some((c.u32()?, c.u32()?, c.i32()?, c.f64()?)))();
    let (packing, _, cases, bias) = head.ok_or_else(|| bad("header"))?;
    let title = b.get(109..173).unwrap_or_default();
    c.at = 176;
    let d = dictionary(&mut c).ok_or_else(|| bad("dictionary"))?;
    if d.segs == 0 || d.fields.is_empty() {
        return Err(bad("dictionary"));
    }
    let sample = || {
        let mut all = Vec::new();
        for f in &d.fields {
            all.extend_from_slice(&f.label);
            all.push(b'\n');
        }
        for (list, _) in &d.labels {
            all.extend(
                list.iter()
                    .flat_map(|(_, l)| l.iter().copied().chain(*b"\n")),
            );
        }
        all.extend_from_slice(&d.extra.long_names);
        all.extend_from_slice(&b[c.at..b.len().min(c.at + (1 << 16))]);
        all
    };
    let charset = Charset::find(source, &d.extra.encoding, d.extra.code_page, sample);
    let sysmis = d.extra.sysmis.unwrap_or(-f64::MAX);
    let store = if packing == 2 {
        Store::Zipped(zipped(source, c).ok_or_else(|| bad("compressed data"))?)
    } else {
        Store::Plain(Arc::clone(source), c.at as u64)
    };
    let (columns, fields) = columns(&d, &charset, big);
    let mut sav = Sav {
        store,
        big,
        packed: packing != 0,
        bias,
        sysmis,
        fields,
        segs: d.segs,
        count: 0,
        marks: Vec::new(),
        every: 1,
        charset,
    };
    let told = d.extra.cases.or(u64::try_from(cases).ok());
    sav.index(told);
    let mut torn = Vec::new();
    if told.is_some_and(|n| n > sav.count) {
        torn.push(crate::ended().to_owned());
    }
    let what = [
        super::extent("SPSS", sav.count, columns.len()),
        sav.charset.text(title.trim_ascii()),
    ];
    Ok((
        ariadne_lang::clauses(
            &what
                .map(|s| s)
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>(),
        ),
        study::sheets(stem, Arc::new(sav), columns),
        torn,
    ))
}

fn zipped(source: &Arc<Source>, mut c: Cut) -> Option<Zipped> {
    let (_, at, _) = (c.u64()?, c.u64()?, c.u64()?);
    c.at = usize::try_from(at).ok()?;
    let (_, _, _, n) = (c.u64()?, c.u64()?, c.u32()?, c.u32()?);
    let mut blocks = Vec::new();
    for _ in 0..n {
        let (out, at) = (c.u64()?, c.u64()?);
        let (long, packed) = (c.u32()?, c.u32()?);
        blocks.push([out, at, u64::from(long), u64::from(packed)]);
    }
    let sorted = blocks.windows(2).all(|w| w[0][0] + w[0][2] == w[1][0]);
    (sorted && !blocks.is_empty()).then(|| Zipped {
        source: Arc::clone(source),
        blocks,
        last: Mutex::default(),
    })
}

/// 字典换成给人看的一列列，和每列在数据的哪儿。
fn columns(d: &Dictionary, charset: &Charset, big: bool) -> (Vec<Variable>, Vec<(usize, usize)>) {
    let upper = |b: &[u8]| b.to_ascii_uppercase();
    let long: HashMap<Vec<u8>, usize> = pairs(&d.extra.very_long)
        .filter_map(|(k, v)| {
            let v: usize = std::str::from_utf8(v).ok()?.trim().parse().ok()?;
            Some((upper(k), v))
        })
        .collect();
    let names: HashMap<Vec<u8>, &[u8]> = pairs(&d.extra.long_names)
        .map(|(k, v)| (upper(k), v))
        .collect();
    let mut coded: HashMap<usize, Arc<Names>> = HashMap::new();
    for (list, on) in &d.labels {
        let text = on
            .first()
            .and_then(|at| d.fields.iter().find(|f| f.at == *at))
            .is_some_and(|f| f.wide > 0);
        let list = list.iter().map(|(v, l)| {
            let v = if text {
                Stored::Text(charset.text(v.trim_ascii_end()))
            } else {
                Stored::Number(Cut::new(v, 0, big).f64().unwrap_or(0.0))
            };
            (v, charset.text(l.trim_ascii_end()))
        });
        let names = Arc::new(Names::new(list.collect()));
        coded.extend(on.iter().map(|at| (*at, Arc::clone(&names))));
    }
    let long_coded = long_labels(&d.extra.long_labels, big, charset).unwrap_or_default();
    let (mut out, mut places) = (Vec::new(), Vec::new());
    let mut skip = 0;
    for f in &d.fields {
        // 很长的文字，后面几段不单独成列。
        if skip > 0 {
            skip -= 1;
            continue;
        }
        let mut wide = f.wide;
        if let Some(n) = long.get(&upper(&f.short)).filter(|n| **n > PIECE) {
            wide = *n;
            skip = n.div_ceil(252) - 1;
        }
        let name = names.get(&upper(&f.short)).copied().unwrap_or(&f.short);
        let name = charset.text(name);
        let [places_, w, kind, _] = f.print.to_le_bytes();
        let (form, show) = format(u32::from(kind), u32::from(w), places_);
        let names = coded.get(&f.at).or_else(|| long_coded.get(&name));
        out.push(Variable {
            label: charset.text(f.label.trim_ascii()),
            kind: if wide == 0 {
                number_kind()
            } else {
                text_kind(wide)
            },
            form,
            show: if wide == 0 { show } else { Show::Plain },
            names: names.cloned(),
            missing: missing(f, charset, big),
            name,
        });
        places.push((f.at, wide));
    }
    (out, places)
}

/// 用户自己定的缺失值。
fn missing(f: &Field, charset: &Charset, big: bool) -> String {
    let one = |b: &[u8; 8]| {
        if f.wide > 0 {
            return charset.text(b.trim_ascii_end());
        }
        let v = Cut::new(b, 0, big).f64().unwrap_or(0.0);
        if v.abs() > 1e300 {
            String::new()
        } else {
            crate::office::format::full(v)
        }
    };
    let (n, values) = &f.lost;
    if *n < 0 && values.len() >= 2 {
        let mut s = format!("{}–{}", one(&values[0]), one(&values[1]));
        if let Some(v) = values.get(2) {
            s = format!("{s}; {}", one(v));
        }
        return s;
    }
    values.iter().map(one).collect::<Vec<_>>().join("; ")
}

fn long_labels(b: &[u8], big: bool, charset: &Charset) -> Option<HashMap<String, Arc<Names>>> {
    let mut c = Cut::new(b, 0, big);
    let mut out = HashMap::new();
    while c.at < b.len() {
        let n = c.u32()? as usize;
        let name = charset.text(c.take(n)?);
        c.u32()?;
        let n = c.u32()?;
        let mut list = Vec::new();
        for _ in 0..n {
            let n = c.u32()? as usize;
            let v = charset.text(c.take(n)?.trim_ascii_end());
            let n = c.u32()? as usize;
            list.push((Stored::Text(v), charset.text(c.take(n)?)));
        }
        out.insert(name, Arc::new(Names::new(list)));
    }
    Some(out)
}

// ---- 搬运用的文本格式 ----

/// 搬运格式里字符的顺序：文件自己带着一张对照表，按它换回来。
const PORTABLE: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz \
.<(+|&[]!$*);^-/|,%_>?`:#@'=\"";

pub fn is_por(b: &[u8]) -> bool {
    let head: Vec<u8> = (b.iter().take(700).copied())
        .filter(|c| !matches!(c, b'\r' | b'\n'))
        .collect();
    // 认的是换过编码的 `SPSSPORT`，先按原样写着的找。
    head.get(456..464) == Some(b"SPSSPORT") || head.windows(8).any(|w| w == b"SPSSPORT")
}

struct Text {
    b: Vec<u8>,
    at: usize,
}

impl Text {
    fn next(&mut self) -> Option<u8> {
        let c = *self.b.get(self.at)?;
        self.at += 1;
        Some(c)
    }

    /// 三十进制的数，`/` 结尾；`*.` 是缺失值。
    fn number(&mut self) -> Option<Option<f64>> {
        while self.b.get(self.at) == Some(&b' ') {
            self.at += 1;
        }
        if self.b.get(self.at) == Some(&b'*') {
            self.at += 2;
            return Some(None);
        }
        let end = self.at + self.b[self.at..].iter().position(|c| *c == b'/')?;
        let s = &self.b[self.at..end];
        self.at = end + 1;
        let digit = |c: u8| match c {
            b'0'..=b'9' => Some(f64::from(c - b'0')),
            b'A'..=b'T' => Some(f64::from(c - b'A') + 10.0),
            _ => None,
        };
        let less = s.first() == Some(&b'-');
        let s = &s[usize::from(less)..];
        let mark = s.iter().position(|c| matches!(c, b'+' | b'-'));
        let (body, power) = s.split_at(mark.unwrap_or(s.len()));
        let (mut v, mut places, mut after) = (0.0, 0i32, false);
        for c in body {
            if *c == b'.' {
                after = true;
                continue;
            }
            v = v * 30.0 + digit(*c)?;
            places -= i32::from(after);
        }
        if let Some((sign, p)) = power.split_first() {
            let p = p.iter().try_fold(0, |n: i32, c| {
                n.checked_mul(30)?.checked_add(digit(*c)? as i32)
            })?;
            places += if *sign == b'-' { -p } else { p };
        }
        // 分两步乘除，整数才不带零头。
        let v = if places < 0 {
            v / 30f64.powi(-places)
        } else {
            v * 30f64.powi(places)
        };
        Some(Some(if less { -v } else { v }))
    }

    fn int(&mut self) -> Option<i64> {
        self.number()?.map(|v| v as i64)
    }

    fn text(&mut self) -> Option<Vec<u8>> {
        let n = usize::try_from(self.int()?).ok()?;
        let s = self.b.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(s.to_vec())
    }
}

/// 每行补到八十个字，接成一串，再按文件带的对照表换字。
fn joined(b: &[u8]) -> Option<Text> {
    let mut all = Vec::with_capacity(b.len());
    for l in b.split(|c| *c == b'\n') {
        let l = l.strip_suffix(b"\r").unwrap_or(l);
        all.extend_from_slice(l);
        all.resize(all.len() + 80usize.saturating_sub(l.len()), b' ');
    }
    let table = all.get(200..456)?;
    let mut to: Vec<u8> = (0..=255).collect();
    for (i, c) in PORTABLE.iter().enumerate() {
        let from = table[64 + i];
        if from != b'0' || *c == b'0' {
            to[usize::from(from)] = *c;
        }
    }
    let b: Vec<u8> = all[456..].iter().map(|c| to[usize::from(*c)]).collect();
    b.starts_with(b"SPSSPORT").then_some(Text { b, at: 8 })
}

pub fn open_por(source: &Arc<Source>, stem: String) -> Made {
    let (columns, held) = por(source).ok_or_else(|| bad("portable file"))?;
    let rows = held.count();
    let what = super::extent("SPSS", rows, columns.len());
    Ok((
        what,
        study::sheets(stem, Arc::new(held), columns),
        Vec::new(),
    ))
}

fn por(source: &Arc<Source>) -> Option<(Vec<Variable>, Held)> {
    let mut t = joined(source.bytes())?;
    let charset = Charset::find(source, "", 0, || source.bytes().to_vec());
    let say = |b: &[u8]| charset.text(b.trim_ascii_end());
    // 版本、日期、时间。
    t.next()?;
    t.text()?;
    t.text()?;
    let mut columns: Vec<Variable> = Vec::new();
    let mut wide: Vec<usize> = Vec::new();
    loop {
        // 换记录前可能有补齐的空格。
        let tag = loop {
            let c = t.next()?;
            if c != b' ' {
                break c;
            }
        };
        let value = |t: &mut Text, text: bool| -> Option<Stored> {
            Some(if text {
                Stored::Text(say(&t.text()?))
            } else {
                t.number()?.map_or(Stored::Gone('.'), Stored::Number)
            })
        };
        let text = wide.last().is_some_and(|w| *w > 0);
        let told = |v: &Stored| match v {
            Stored::Number(v) => crate::office::format::full(*v),
            Stored::Text(t) => t.clone(),
            _ => String::new(),
        };
        let mut lose = |s: String| {
            if let Some(c) = columns.last_mut() {
                if !c.missing.is_empty() {
                    c.missing.push_str("; ");
                }
                c.missing.push_str(&s);
            }
        };
        match tag {
            b'1' | b'2' | b'3' | b'6' => {
                t.text()?;
            }
            b'4' | b'5' => {
                t.int()?;
            }
            b'7' => {
                let w = usize::try_from(t.int()?).ok()?;
                let name = say(&t.text()?);
                let mut f = [0; 6];
                for f in &mut f {
                    *f = t.int()? as i32;
                }
                let (form, show) = format(f[0] as u32, f[1] as u32, f[2].clamp(0, 40) as u8);
                wide.push(w);
                columns.push(Variable {
                    name,
                    kind: if w == 0 { number_kind() } else { text_kind(w) },
                    form,
                    show: if w == 0 { show } else { Show::Plain },
                    ..Variable::default()
                });
            }
            b'8' => lose(told(&value(&mut t, text)?)),
            b'9' => lose(format!("–{}", told(&value(&mut t, text)?))),
            b'A' => lose(format!("{}–", told(&value(&mut t, text)?))),
            b'B' => {
                let (a, b) = (value(&mut t, text)?, value(&mut t, text)?);
                lose(format!("{}–{}", told(&a), told(&b)));
            }
            b'C' => {
                let s = say(&t.text()?);
                columns.last_mut()?.label = s;
            }
            b'D' => {
                let n = t.int()?;
                let mut on = Vec::new();
                for _ in 0..n {
                    let name = say(&t.text()?);
                    on.extend(columns.iter().position(|c| c.name == name));
                }
                let text = on.first().is_some_and(|i| wide[*i] > 0);
                let mut list = Vec::new();
                for _ in 0..t.int()? {
                    let v = value(&mut t, text)?;
                    list.push((v, say(&t.text()?)));
                }
                let names = Arc::new(Names::new(list));
                for i in on {
                    columns[i].names = Some(Arc::clone(&names));
                }
            }
            b'E' => {
                for _ in 0..t.int()? {
                    t.text()?;
                }
            }
            b'F' => break,
            _ => return None,
        }
    }
    let mut held = vec![Vec::new(); columns.len()];
    if columns.is_empty() {
        return None;
    }
    // 后面用 `Z` 补满。
    while t.b.get(t.at).is_some_and(|c| *c != b'Z') {
        let row: Option<Vec<Stored>> = (wide.iter())
            .map(|w| {
                Some(if *w > 0 {
                    Stored::Text(say(&t.text()?))
                } else {
                    t.number()?.map_or(Stored::Gone('.'), Stored::Number)
                })
            })
            .collect();
        let Some(row) = row else { break };
        for (c, v) in held.iter_mut().zip(row) {
            c.push(v);
        }
    }
    Some((columns, Held { columns: held }))
}
