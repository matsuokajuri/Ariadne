//! Stata 的数据（`.dta`）：第 102 版（Stata 1）到第 121 版。
//!
//! 每行一样长，要第几行就去第几行读。第 117 版起外面套着一层像 XML 的标记，长文字另放一处。

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use specular_core::Source;
use specular_decode::DecodeError;

use super::Made;
use super::coded::Charset;
use super::study::{
    self, Cut, Names, Rows, Show, Since, Stored, Upto, Variable, number_kind, text_kind,
};

pub fn is_dta(b: &[u8]) -> bool {
    b.starts_with(b"<stata_dta>")
        || matches!(b, [102..=115, 1 | 2, 1, _, ..]) && head(b).is_some_and(|h| h.fits(b.len()))
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Byte,
    Int,
    Long,
    Float,
    Double,
    Text(usize),
    /// 长文字，这里只写着它在哪儿。
    Strl,
}

impl Kind {
    fn size(self) -> usize {
        match self {
            Kind::Byte => 1,
            Kind::Int => 2,
            Kind::Long | Kind::Float => 4,
            Kind::Double | Kind::Strl => 8,
            Kind::Text(n) => n,
        }
    }

    fn name(self) -> String {
        match self {
            Kind::Text(n) => text_kind(n),
            Kind::Strl => t!("长文字").to_owned(),
            _ => number_kind(),
        }
    }
}

/// 各部分在哪儿。
struct Layout {
    version: u8,
    big: bool,
    count: u64,
    label: Vec<u8>,
    kinds: Vec<Kind>,
    names: Vec<Vec<u8>>,
    formats: Vec<Vec<u8>>,
    /// 每列用哪一组值标签。
    uses: Vec<Vec<u8>>,
    labels: Vec<Vec<u8>>,
    start: usize,
    wide: usize,
    /// 长文字、值标签从哪儿起。
    long: Option<usize>,
    coded: usize,
}

impl Layout {
    fn fits(&self, len: usize) -> bool {
        let used = self.names.iter().all(|n| {
            !n.is_empty() && (n.iter()).all(|c| c.is_ascii_alphanumeric() || *c == b'_' || *c > 127)
        });
        used && self.start <= len
    }
}

fn cut(b: &[u8]) -> Vec<u8> {
    b.split(|c| *c == 0).next().unwrap_or_default().to_vec()
}

fn kind_old(v: u8, version: u8) -> Option<Kind> {
    Some(if version >= 111 {
        match v {
            1..=244 => Kind::Text(usize::from(v)),
            251 => Kind::Byte,
            252 => Kind::Int,
            253 => Kind::Long,
            254 => Kind::Float,
            255 => Kind::Double,
            _ => return None,
        }
    } else {
        match v {
            b'b' => Kind::Byte,
            b'i' => Kind::Int,
            b'l' => Kind::Long,
            b'f' => Kind::Float,
            b'd' => Kind::Double,
            0x80.. => Kind::Text(usize::from(v - 0x7F)),
            _ => return None,
        }
    })
}

/// 第 102 到 115 版：一段接一段，长度都定死了。
fn head(b: &[u8]) -> Option<Layout> {
    let [version, big, ..] = *b else { return None };
    let big = big == 1;
    let mut c = Cut::new(b, 4, big);
    let vars = usize::from(c.u16()?);
    let count = if version == 102 {
        u64::from(c.u16()?)
    } else {
        u64::from(c.u32()?)
    };
    let label = cut(c.take(match version {
        ..=102 => 30,
        103..=107 => 32,
        _ => 81,
    })?);
    if version >= 105 {
        c.take(18)?;
    }
    let name = if version >= 110 { 33 } else { 9 };
    let kinds = c.take(vars)?.iter().map(|v| kind_old(*v, version));
    let kinds: Option<Vec<Kind>> = kinds.collect();
    let kinds = kinds?;
    let list = |c: &mut Cut, n: usize| -> Option<Vec<Vec<u8>>> {
        (0..vars).map(|_| c.take(n).map(cut)).collect()
    };
    let names = list(&mut c, name)?;
    c.take(2 * (vars + 1))?;
    let formats = list(
        &mut c,
        match version {
            ..=104 => 7,
            105..=113 => 12,
            _ => 49,
        },
    )?;
    let uses = list(&mut c, name)?;
    let labels = list(&mut c, if version >= 108 { 81 } else { 32 })?;
    if version >= 105 {
        loop {
            let kind = c.u8()?;
            let n = if version >= 110 {
                c.u32()? as usize
            } else {
                usize::from(c.u16()?)
            };
            if kind == 0 && n == 0 {
                break;
            }
            c.take(n)?;
        }
    }
    let wide = kinds.iter().map(|k| k.size()).sum::<usize>();
    let all = usize::try_from(count).ok()?.checked_mul(wide)?;
    (vars > 0).then_some(Layout {
        version,
        big,
        count,
        label,
        kinds,
        names,
        formats,
        uses,
        labels,
        start: c.at,
        wide,
        long: None,
        coded: c.at.checked_add(all)?,
    })
}

/// 第 117 版起。
fn marked(b: &[u8]) -> Option<Layout> {
    let find = |w: &[u8]| Some(memchr::memmem::find(&b[..b.len().min(4096)], w)? + w.len());
    let at = find(b"<release>")?;
    let version: u8 = std::str::from_utf8(b.get(at..at + 3)?).ok()?.parse().ok()?;
    let big = b.get(find(b"<byteorder>")?..)?.starts_with(b"MSF");
    let at = |i| Cut::new(b, i, big);
    // 119 版和 121 版的列数写四个字节。
    let many = matches!(version, 119 | 121);
    let vars = {
        let mut c = at(find(b"<K>")?);
        if many {
            c.u32()? as usize
        } else {
            usize::from(c.u16()?)
        }
    };
    let count = {
        let mut c = at(find(b"<N>")?);
        if version >= 118 {
            c.u64()?
        } else {
            u64::from(c.u32()?)
        }
    };
    let label = {
        let mut c = at(find(b"<label>")?);
        let n = if version >= 118 {
            usize::from(c.u16()?)
        } else {
            usize::from(c.u8()?)
        };
        c.take(n)?.to_vec()
    };
    let mut c = at(find(b"<map>")?);
    let mut map = [0usize; 14];
    for m in &mut map {
        *m = usize::try_from(c.u64()?).ok()?;
    }
    if vars == 0 || vars > b.len() {
        return None;
    }
    // 每部分前面都有一个标记，跳过去。Stata 13 有时把变量说明的位置写成 0，就从前一部分往后找。
    let part = |i: usize, tag: &str| {
        let mut from = map[i];
        if from == 0 {
            let before = map[i - 1];
            from = before + memchr::memmem::find(b.get(before..)?, tag.as_bytes())?;
        }
        b.get(from..)?.starts_with(tag.as_bytes()).then_some(())?;
        Some(at(from + tag.len()))
    };
    let mut c = part(2, "<variable_types>")?;
    let mut kinds = Vec::with_capacity(vars);
    for _ in 0..vars {
        kinds.push(match c.u16()? {
            n @ 1..=2045 => Kind::Text(usize::from(n)),
            32_768 => Kind::Strl,
            65_526 => Kind::Double,
            65_527 => Kind::Float,
            65_528 => Kind::Long,
            65_529 => Kind::Int,
            65_530 => Kind::Byte,
            _ => return None,
        });
    }
    let new = version >= 118;
    let list = |i, tag: &str, n: usize| -> Option<Vec<Vec<u8>>> {
        let mut c = part(i, tag)?;
        (0..vars).map(|_| c.take(n).map(cut)).collect()
    };
    let name = if new { 129 } else { 33 };
    let names = list(3, "<varnames>", name)?;
    let formats = list(5, "<formats>", if new { 57 } else { 49 })?;
    let uses = list(6, "<value_label_names>", name)?;
    let labels = list(7, "<variable_labels>", if new { 321 } else { 81 })?;
    Some(Layout {
        version,
        big,
        count,
        label,
        start: part(9, "<data>")?.at,
        wide: kinds.iter().map(|k| k.size()).sum(),
        kinds,
        names,
        formats,
        uses,
        labels,
        long: part(10, "<strls>").map(|c| c.at),
        coded: part(11, "<value_labels>").map_or(b.len(), |c| c.at),
    })
}

/// 一段长文字：从哪儿起、多长、是不是文字。
type Longs = HashMap<(u32, u64), (usize, usize, bool)>;

fn longs(b: &[u8], l: &Layout) -> Longs {
    let mut out = HashMap::new();
    let Some(at) = l.long else { return out };
    let mut c = Cut::new(b, at, l.big);
    while c.b.get(c.at..).is_some_and(|b| b.starts_with(b"GSO")) {
        c.at += 3;
        let one = (|| {
            let v = c.u32()?;
            let o = if l.version >= 118 {
                c.u64()?
            } else {
                u64::from(c.u32()?)
            };
            let text = c.u8()? == 130;
            let n = c.u32()? as usize;
            let at = c.at;
            c.take(n)?;
            Some(((v, o), (at, n, text)))
        })();
        let Some((k, v)) = one else { break };
        out.insert(k, v);
    }
    out
}

struct Dta {
    source: Arc<Source>,
    version: u8,
    big: bool,
    count: u64,
    start: usize,
    wide: usize,
    fields: Vec<(usize, Kind)>,
    longs: Longs,
    charset: Charset,
}

/// 缺失值：`.` 之外还有 `.a` 到 `.z`。
fn lost(n: i64) -> Stored {
    Stored::Gone(match n {
        1..=26 => (b'a' + n as u8 - 1) as char,
        _ => '.',
    })
}

impl Dta {
    fn value(&self, row: &[u8], (at, kind): (usize, Kind)) -> Stored {
        let mut c = Cut::new(row, at, self.big);
        let new = self.version >= 113;
        let whole = |v: i64, most: i64| {
            if v > most {
                lost(v - most - 1)
            } else {
                Stored::Number(v as f64)
            }
        };
        let read = || {
            Some(match kind {
                Kind::Byte => whole(i64::from(c.u8()? as i8), if new { 100 } else { 126 }),
                Kind::Int => whole(
                    i64::from(c.u16()? as i16),
                    if new { 32_740 } else { 32_766 },
                ),
                Kind::Long => whole(
                    i64::from(c.i32()?),
                    if new { 2_147_483_620 } else { 2_147_483_646 },
                ),
                Kind::Float => {
                    let n = c.u32()?;
                    let v = f32::from_bits(n);
                    if n & 0xFF00_0000 == 0x7F00_0000 {
                        lost(i64::from((n & 0xFF_FFFF) >> 11))
                    } else {
                        // 照单精度的位数写，0.1 不写成 0.10000000149。
                        Stored::Number(v.to_string().parse().unwrap_or(f64::from(v)))
                    }
                }
                Kind::Double => {
                    let n = c.u64()?;
                    if n >> 52 == 0x7FE {
                        lost(((n & 0xF_FFFF_FFFF_FFFF) >> 40) as i64)
                    } else {
                        Stored::Number(f64::from_bits(n))
                    }
                }
                Kind::Text(n) => Stored::Text(self.charset.text(c.take(n)?)),
                Kind::Strl => return self.long(&mut c),
            })
        };
        let mut read = read;
        read().unwrap_or(Stored::Gone('.'))
    }

    fn long(&self, c: &mut Cut) -> Option<Stored> {
        let key = if self.version == 117 {
            (c.u32()?, u64::from(c.u32()?))
        } else {
            // 列号两个字节（列很多的三个），剩下的是行号。
            let b = c.take(8)?;
            let n = if matches!(self.version, 119 | 121) {
                3
            } else {
                2
            };
            let (v, o) = b.split_at(n);
            let number = |b: &[u8]| {
                let add = |n: u64, c: &u8| n << 8 | u64::from(*c);
                if self.big {
                    b.iter().fold(0, add)
                } else {
                    b.iter().rev().fold(0, add)
                }
            };
            (number(v) as u32, number(o))
        };
        if key == (0, 0) {
            return Some(Stored::Text(String::new()));
        }
        let (at, n, text) = *self.longs.get(&key)?;
        let b = &self.source.bytes()[at..at + n];
        Some(if text {
            Stored::Text(self.charset.text(b))
        } else {
            Stored::Bytes(b[..n.min(8)].to_vec(), n as u64)
        })
    }
}

impl Rows for Dta {
    fn count(&self) -> u64 {
        self.count
    }

    fn read(&self, from: u64, n: usize, cols: Range<usize>) -> Vec<Vec<Stored>> {
        let b = self.source.bytes();
        let to = self.count.min(from.saturating_add(n as u64));
        (from..to)
            .map_while(|i| {
                let at = self.start + i as usize * self.wide;
                let row = b.get(at..at + self.wide)?;
                let f = self.fields[cols.clone()].iter();
                Some(f.map(|f| self.value(row, *f)).collect())
            })
            .collect()
    }
}

fn show(form: &str) -> Show {
    let f = form.trim_start_matches(['%', '-']);
    let since = |per, upto| Show::Date(Since::new((1960, 1, 1), per), upto);
    if let Some(t) = f.strip_prefix('t') {
        return match t.chars().next() {
            Some('c' | 'C') => since(86_400_000.0, Upto::Second),
            Some('d') => since(1.0, Upto::Day),
            Some('w') => Show::Count(Upto::Week),
            Some('m') => Show::Count(Upto::Month),
            Some('q') => Show::Count(Upto::Quarter),
            Some('h') => Show::Count(Upto::Half),
            _ => Show::Plain,
        };
    }
    if f.starts_with('d') {
        return since(1.0, Upto::Day);
    }
    // `%9.2f`、`%12.0fc`、`%8.0g`；欧洲的写法用逗号。
    let comma = f.ends_with('c');
    let f = f.trim_end_matches('c');
    let Some((places, dot)) = (f.strip_suffix('f')).and_then(|f| {
        f.split_once('.')
            .map(|f| (f.1, true))
            .or(f.split_once(',').map(|f| (f.1, false)))
    }) else {
        return Show::Plain;
    };
    match (places.parse(), comma, dot) {
        (Ok(n), true, true) => Show::Comma(n),
        (Ok(n), true, false) => Show::Dot(n),
        (Ok(n), false, _) => Show::Fixed(n),
        _ => Show::Plain,
    }
}

/// 一组组值标签。
fn coded(b: &[u8], l: &Layout, charset: &Charset) -> HashMap<Vec<u8>, Arc<Names>> {
    let mut out = HashMap::new();
    let mut c = Cut::new(b, l.coded, l.big);
    let marked = l.version >= 117;
    let number = |v: i32| match i64::from(v) - 2_147_483_621 {
        n @ 0.. if l.version >= 113 => lost(n),
        _ => Stored::Number(f64::from(v)),
    };
    loop {
        if marked && c.take(5) != Some(b"<lbl>") {
            return out;
        }
        let one = (|| {
            if l.version <= 107 {
                // 早先的：几个数，后面各跟八个字。
                let n = usize::from(c.u16()?);
                let name = cut(c.take(9)?);
                c.u8()?;
                let mut values = Vec::new();
                for _ in 0..n {
                    values.push(f64::from(c.u16()? as i16));
                }
                let mut list = Vec::new();
                for v in values {
                    list.push((Stored::Number(v), charset.text(c.take(8)?)));
                }
                return Some((name, list));
            }
            let long = c.u32()? as usize;
            let name = cut(c.take(match l.version {
                118.. => 129,
                110.. => 33,
                _ => 9,
            })?);
            c.take(3)?;
            let mut t = Cut::new(c.take(long)?, 0, l.big);
            let (n, text) = (t.u32()? as usize, t.u32()? as usize);
            let offs: Option<Vec<u32>> = (0..n).map(|_| t.u32()).collect();
            let values: Option<Vec<i32>> = (0..n).map(|_| t.i32()).collect();
            let text = t.take(text)?;
            let list = offs?
                .into_iter()
                .zip(values?)
                .filter_map(|(o, v)| Some((number(v), charset.text(text.get(o as usize..)?))));
            Some((name, list.collect()))
        })();
        let Some((name, mut list)) = one else {
            return out;
        };
        list.retain(|(_, t): &(Stored, String)| !t.is_empty());
        out.insert(name, Arc::new(Names::new(list)));
        if marked && c.take(6) != Some(b"</lbl>") {
            return out;
        }
    }
}

pub fn open(source: &Arc<Source>, stem: String) -> Made {
    let b = source.bytes();
    let l = if b.starts_with(b"<") {
        marked(b)
    } else {
        head(b)
    };
    let l = l.ok_or_else(|| DecodeError::Malformed("Stata header".into()))?;
    let have = b.len().saturating_sub(l.start) / l.wide.max(1);
    let count = l.count.min(have as u64);
    let sample = || {
        let mut all = Vec::new();
        for s in l.labels.iter().chain([&l.label]) {
            all.extend_from_slice(s);
            all.push(b'\n');
        }
        for at in [l.start, l.coded.min(b.len())] {
            all.extend_from_slice(&b[at..b.len().min(at + (1 << 16))]);
            all.push(b'\n');
        }
        all
    };
    let name = if l.version >= 118 { "utf-8" } else { "" };
    let charset = Charset::find(source, name, 0, sample);
    let coded = coded(b, &l, &charset);
    let (mut columns, mut fields, mut at) = (Vec::new(), Vec::new(), 0);
    for (i, kind) in l.kinds.iter().enumerate() {
        let form = charset.text(&l.formats[i]);
        columns.push(Variable {
            name: charset.text(&l.names[i]),
            label: charset.text(&l.labels[i]),
            kind: kind.name(),
            show: match kind {
                Kind::Text(_) | Kind::Strl => Show::Plain,
                _ => show(&form),
            },
            form,
            names: coded.get(&l.uses[i]).cloned(),
            missing: String::new(),
        });
        fields.push((at, *kind));
        at += kind.size();
    }
    let what = [
        super::extent("Stata", count, columns.len()),
        charset.text(&l.label),
    ];
    let what: Vec<String> = what.into_iter().filter(|s| !s.is_empty()).collect();
    let dta = Dta {
        source: Arc::clone(source),
        version: l.version,
        big: l.big,
        count,
        start: l.start,
        wide: l.wide,
        fields,
        longs: longs(b, &l),
        charset,
    };
    let torn = (count < l.count).then(|| crate::ended().to_owned());
    Ok((
        ariadne_lang::clauses(&what),
        study::sheets(stem, Arc::new(dta), columns),
        torn.into_iter().collect(),
    ))
}
