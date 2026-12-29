//! 按列存的数据：Parquet，Arrow（Feather）。

use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, Mutex, PoisonError};

use rayon::prelude::*;
use specular_core::Source;
use specular_decode::DecodeError;
use specular_gis::arrow::{self, Arr, Field, Type, date_text, timestamp_text};
use specular_gis::model::Value;
use specular_gis::parquet::{self, Column, File, Leaf, Logical, Physical, Repetition, Values};

use super::{Datum, Made, Records};

/// 解开以后最多占这么多内存，再大的不开。
pub(super) const MOST: usize = 2 << 30;
/// 留着多少解开了的列。
const KEEP: usize = 512 << 20;

pub fn is_parquet(b: &[u8]) -> bool {
    parquet::sniff(b)
}

pub fn is_arrow(b: &[u8]) -> bool {
    arrow::sniff_file(b)
}

/// 定点小数：逐位写，不经过浮点数。
pub(super) fn decimal(v: i128, scale: i32) -> Datum {
    let digits = v.unsigned_abs().to_string();
    let k = usize::try_from(scale).unwrap_or(0).min(80);
    let digits = format!("{digits:0>w$}", w = k + 1);
    let (a, b) = digits.split_at(digits.len() - k);
    let zeros = "0".repeat(usize::try_from(-scale).unwrap_or(0).min(80));
    let text = format!(
        "{}{a}{zeros}{}{b}",
        if v < 0 { "-" } else { "" },
        if k > 0 { "." } else { "" }
    );
    Datum {
        kind: super::Kind::Number(text.parse().unwrap_or(v as f64)),
        text,
    }
}

/// 高位在前的补码。
pub(super) fn big(b: &[u8]) -> Option<i128> {
    let skip = b.len().saturating_sub(16);
    let fill = if b.first()? & 0x80 != 0 { 0xFF } else { 0 };
    // 比 128 位还宽的，前面得全是符号位。
    if b[..skip].iter().any(|x| *x != fill) {
        return None;
    }
    let mut all = [fill; 16];
    let tail = &b[skip..];
    all[16 - tail.len()..].copy_from_slice(tail);
    Some(i128::from_be_bytes(all))
}

fn time(v: i64, per: u32) -> String {
    let s = timestamp_text(v, per);
    s.split_once('T')
        .map_or_else(|| s.clone(), |(_, t)| t.to_owned())
}

fn moment(v: i64, per: u32) -> Datum {
    Datum::text(timestamp_text(v, per).replace('T', " "))
}

// ---------------------------------------------------------------- Parquet

struct Parquet {
    source: Arc<Source>,
    /// 开头解析出来的结构；`data` 换成每次现取。
    leaves: Vec<Leaf>,
    /// 每一处重复要到第几层才算有内容。
    opens: Vec<Vec<u16>>,
    heads: Vec<String>,
    /// 每组从第几行起；最后多一个。
    groups: Vec<u64>,
    kept: Kept<Block>,
}

/// 解开过的列，按第几组、第几列找；太多了先丢最久没用的。
pub(super) struct Kept<T>(Mutex<Cache<T>>);

struct Cache<T> {
    /// 内容、多大、什么时候用过。
    held: HashMap<(usize, usize), (Arc<T>, usize, u64)>,
    size: usize,
    clock: u64,
}

impl<T> Default for Kept<T> {
    fn default() -> Kept<T> {
        Kept(Mutex::new(Cache {
            held: HashMap::new(),
            size: 0,
            clock: 0,
        }))
    }
}

impl<T> Kept<T> {
    pub(super) fn get(&self, key: (usize, usize)) -> Option<Arc<T>> {
        let mut c = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        c.clock += 1;
        let now = c.clock;
        let (b, _, used) = c.held.get_mut(&key)?;
        *used = now;
        Some(Arc::clone(b))
    }

    pub(super) fn put(&self, key: (usize, usize), one: T, size: usize) -> Arc<T> {
        let one = Arc::new(one);
        let mut c = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        c.size += size;
        let now = c.clock;
        if let Some((_, old, _)) = c.held.insert(key, (Arc::clone(&one), size, now)) {
            c.size -= old;
        }
        while c.size > KEEP && c.held.len() > 1 {
            let oldest = c.held.iter().min_by_key(|(_, v)| v.2).map(|(k, _)| *k);
            let Some((_, size, _)) = oldest.and_then(|k| c.held.remove(&k)) else {
                break;
            };
            c.size -= size;
        }
        one
    }
}

/// 一组里的一列，和每行从第几项起。
struct Block {
    column: Column,
    /// 有重复的列才有。
    rows: Vec<u32>,
    /// 每一项的值排第几；没有空值的列不记。
    order: Vec<u32>,
    size: usize,
}

pub fn parquet(source: &Arc<Source>, name: String) -> Made {
    let f = File::open(source.bytes()).map_err(|e| {
        // 目录在最后面，没有它就是没下载完。
        if source.bytes().ends_with(b"PAR1") || source.bytes().ends_with(b"PARE") {
            DecodeError::Unsupported(e)
        } else {
            DecodeError::Truncated("Parquet".into())
        }
    })?;
    let mut groups = vec![0];
    for g in &f.row_groups {
        groups.push(groups[groups.len() - 1] + g.rows);
    }
    let heads = f
        .leaves
        .iter()
        .map(|l| {
            // 列表外面套的两层名字（list、element）不用写出来。
            let mut v: Vec<&str> = Vec::new();
            for (p, n) in l.path.iter().zip(&l.nodes) {
                let node = &f.nodes[*n];
                let wrap = node.repetition == Repetition::Repeated
                    && matches!(p.as_str(), "list" | "bag" | "array" | "key_value" | "map");
                if !wrap && !matches!(p.as_str(), "element" | "array_element" | "item") {
                    v.push(p);
                }
            }
            v.join(".")
        })
        .collect::<Vec<_>>();
    let opens = f
        .leaves
        .iter()
        .map(|l| {
            let (mut d, mut v) = (0, Vec::new());
            for n in &l.nodes {
                match f.nodes[*n].repetition {
                    Repetition::Required => {}
                    Repetition::Optional => d += 1,
                    Repetition::Repeated => {
                        d += 1;
                        v.push(d);
                    }
                }
            }
            v
        })
        .collect();
    let by = f
        .created_by
        .as_deref()
        .and_then(|s| s.split([' ', '/']).next())
        .filter(|s| !s.is_empty())
        .map(|app| tf!("由 {app} 写出", app));
    let size = super::extent("Parquet", groups[groups.len() - 1], heads.len());
    let what = ariadne_lang::clauses(&[size].into_iter().chain(by).collect::<Vec<_>>());
    let table = Parquet {
        source: Arc::clone(source),
        leaves: f.leaves.clone(),
        opens,
        heads,
        groups,
        kept: Kept::default(),
    };
    Ok((
        what,
        vec![(name, Box::new(table) as Box<dyn Records>)],
        Vec::new(),
    ))
}

impl Parquet {
    /// 第 `g` 组里的这几列，没解开过的一起解。
    fn blocks(&self, g: usize, cols: Range<usize>) -> Vec<Result<Arc<Block>, String>> {
        let mut out: Vec<Result<Arc<Block>, String>> = cols
            .clone()
            .map(|c| self.kept.get((g, c)).ok_or_else(String::new))
            .collect();
        if out.iter().any(Result::is_err) {
            match File::open(self.source.bytes()) {
                Ok(f) => out
                    .par_iter_mut()
                    .zip(cols)
                    .filter(|(b, _)| b.is_err())
                    .for_each(|(b, c)| *b = self.undo(&f, g, c)),
                Err(e) => {
                    for b in out.iter_mut().filter(|b| b.is_err()) {
                        *b = Err(e.clone());
                    }
                }
            }
        }
        out
    }

    fn undo(&self, f: &File<'_>, g: usize, c: usize) -> Result<Arc<Block>, String> {
        let block = Block::new(&self.leaves[c], f.column(g, c, MOST)?);
        let size = block.size;
        Ok(self.kept.put((g, c), block, size))
    }

    fn cell(&self, b: &Block, c: usize, row: usize) -> Datum {
        let l = &self.leaves[c];
        let col = &b.column;
        let at = |entry: usize| -> Datum {
            let full = col.def.is_empty() || col.def.get(entry).is_some_and(|d| *d == l.max_def);
            if !full {
                return Datum::null();
            }
            let i = b.order.get(entry).map_or(entry, |i| *i as usize);
            one(&col.values, i, l)
        };
        if l.max_rep == 0 {
            return at(row);
        }
        let (Some(from), Some(to)) = (b.rows.get(row), b.rows.get(row + 1)) else {
            return Datum::null();
        };
        let opens = &self.opens[c];
        let def = |e: usize| col.def.get(e).copied().unwrap_or(l.max_def);
        let mut s = String::new();
        // 现在开着几层括号。
        let mut open = 0;
        for e in *from as usize..*to as usize {
            let rep = usize::from(col.rep.get(e).copied().unwrap_or(0));
            if e == *from as usize {
                // 整个是空的，不是空列表。
                if opens.first().is_some_and(|o| def(e) + 1 < *o) {
                    return Datum::null();
                }
                s.push('[');
                open = 1;
            } else {
                while open > rep.max(1) {
                    s.push(']');
                    open -= 1;
                }
                s.push_str(", ");
            }
            // 往里开到有内容的那一层。
            while open < opens.len() && def(e) >= opens[open - 1] {
                s.push('[');
                open += 1;
            }
            if def(e) >= opens[open - 1] {
                s.push_str(&at(e).text);
            }
            if s.len() > 100_000 {
                s.push('…');
                break;
            }
        }
        s.extend(std::iter::repeat_n(']', open));
        Datum::text(s)
    }
}

impl Block {
    fn new(l: &Leaf, column: Column) -> Block {
        let mut rows = Vec::new();
        if l.max_rep > 0 {
            let starts = column.rep.iter().enumerate().filter(|(_, r)| **r == 0);
            rows.extend(starts.map(|(i, _)| i as u32));
            rows.push(column.entries as u32);
        }
        let mut order = Vec::new();
        if column.values.len() < column.entries {
            let mut n = 0;
            for d in &column.def {
                order.push(n);
                n += u32::from(*d == l.max_def);
            }
        }
        let size = match &column.values {
            Values::Bool(v) => v.len(),
            Values::I32(v) => v.len() * 4,
            Values::I64(v) => v.len() * 8,
            Values::I96(v) => v.len() * 16,
            Values::F32(v) => v.len() * 4,
            Values::F64(v) => v.len() * 8,
            Values::Bytes(b, e) => b.len() + e.len() * 8,
        } + (rows.len() + order.len() + column.def.len()) * 4;
        Block {
            column,
            rows,
            order,
            size,
        }
    }
}

fn one(v: &Values, i: usize, l: &Leaf) -> Datum {
    let whole = |n: i64| match l.logical {
        Logical::Date => Datum::text(date_text(n)),
        Logical::Timestamp(per) => moment(n, per),
        Logical::Time(per) => Datum::text(time(n, per)),
        Logical::Decimal(scale) => decimal(n.into(), scale),
        Logical::Unsigned if l.physical == Physical::Int32 => Datum::int(n as u32),
        Logical::Unsigned => Datum::int(n as u64),
        _ => Datum::int(n),
    };
    let got = match v {
        Values::Bool(v) => v.get(i).map(|b| Datum::yes(*b)),
        Values::I32(v) => v.get(i).map(|n| whole((*n).into())),
        Values::I64(v) => v.get(i).map(|n| whole(*n)),
        Values::I96(v) => v.get(i).map(|(ns, day)| {
            let days = i64::from(*day) - 2_440_588;
            let nanos = days * 86_400_000_000_000 + *ns as i64;
            moment(nanos, 1_000_000_000)
        }),
        // 单精度的按单精度写，不拖一串尾巴。
        Values::F32(v) => v.get(i).map(|f| Datum {
            text: format!("{f:?}"),
            kind: super::Kind::Number((*f).into()),
        }),
        Values::F64(v) => v.get(i).map(|f| Datum::real(*f)),
        Values::Bytes(..) => v.bytes(i).map(|b| match l.logical {
            Logical::Decimal(scale) => big(b).map_or_else(
                || Datum::real(arrow::decimal_be(b, scale)),
                |n| decimal(n, scale),
            ),
            Logical::String | Logical::Json => Datum::text(String::from_utf8_lossy(b)),
            // 早年的写法不标明是文字。
            _ if l.physical == Physical::ByteArray => match std::str::from_utf8(b) {
                Ok(s) if !s.contains('\0') => Datum::text(s),
                _ => Datum::bytes(b, b.len() as u64),
            },
            _ => Datum::bytes(b, b.len() as u64),
        }),
    };
    got.unwrap_or_else(Datum::null)
}

impl Records for Parquet {
    fn heads(&self) -> &[String] {
        &self.heads
    }

    fn count(&self) -> u64 {
        self.groups[self.groups.len() - 1]
    }

    fn quick(&self) -> bool {
        // 每到一处就要解开一整组。
        self.count().saturating_mul(self.heads.len() as u64) < 5_000_000
    }

    fn read(&self, from: u64, n: usize, cols: Range<usize>, _: bool) -> Vec<Vec<Datum>> {
        let end = (from + n as u64).min(self.count());
        let mut out = Vec::new();
        let mut at = from;
        while at < end {
            let g = self.groups.partition_point(|s| *s <= at) - 1;
            let to = end.min(self.groups[g + 1]);
            let mut part: Vec<Vec<Datum>> = vec![Vec::new(); (to - at) as usize];
            for (block, c) in self.blocks(g, cols.clone()).iter().zip(cols.clone()) {
                for (i, row) in part.iter_mut().enumerate() {
                    row.push(match block {
                        Ok(b) => self.cell(b, c, (at - self.groups[g]) as usize + i),
                        Err(e) => Datum::faint(tf!("无法读取：{why}", why = e)),
                    });
                }
            }
            out.append(&mut part);
            at = to;
        }
        out
    }
}

// ------------------------------------------------------------------ Arrow

struct Arrow {
    fields: Vec<Field>,
    heads: Vec<String>,
    batches: Vec<Vec<Arr>>,
    starts: Vec<u64>,
}

pub fn arrow(source: &Arc<Source>, name: String) -> Made {
    let ipc = arrow::read_ipc(source.bytes(), MOST).map_err(DecodeError::Unsupported)?;
    let mut starts = vec![0];
    for b in &ipc.batches {
        let n = b.first().map_or(0, Arr::len) as u64;
        starts.push(starts[starts.len() - 1] + n);
    }
    let what = super::extent("Arrow", starts[starts.len() - 1], ipc.schema.fields.len());
    let table = Arrow {
        heads: ipc.schema.fields.iter().map(|f| f.name.clone()).collect(),
        fields: ipc.schema.fields,
        batches: ipc.batches,
        starts,
    };
    Ok((
        what,
        vec![(name, Box::new(table) as Box<dyn Records>)],
        Vec::new(),
    ))
}

fn item(a: &Arr, f: &Field, i: usize) -> Datum {
    if !a.is_valid(i) {
        return Datum::null();
    }
    let list = |child: &Arr, r: Range<usize>| {
        let mut s = String::from("[");
        for (k, i) in r.enumerate() {
            if k > 0 {
                s.push_str(", ");
            }
            if s.len() > 100_000 {
                s.push('…');
                break;
            }
            s += &f
                .children
                .first()
                .map_or_else(String::new, |c| item(child, c, i).text);
        }
        s.push(']');
        Datum::text(s)
    };
    match a {
        Arr::List { offsets, child, .. } => {
            let at = |i: usize| usize::try_from(offsets[i]).unwrap_or(0);
            return list(child, at(i)..at(i + 1).min(child.len()));
        }
        Arr::FixedList { size, child, .. } => {
            return list(child, i * size..((i + 1) * size).min(child.len()));
        }
        Arr::Struct { children, .. } => {
            let parts: Vec<String> = children
                .iter()
                .zip(&f.children)
                .map(|(a, f)| format!("{}: {}", f.name, item(a, f, i).text))
                .collect();
            return Datum::text(format!("{{{}}}", parts.join(", ")));
        }
        Arr::Dict { indices, dict } => {
            return match indices.int(i).and_then(|k| usize::try_from(k).ok()) {
                Some(k) => item(dict, f, k),
                None => Datum::null(),
            };
        }
        _ => {}
    }
    match &f.ty {
        Type::Int {
            bits: 64,
            signed: false,
        } => a.uint(i).map_or_else(Datum::null, Datum::int),
        Type::Decimal { scale, .. } => a.bytes(i).map_or_else(Datum::null, |b| {
            let back: Vec<u8> = b.iter().rev().copied().collect();
            big(&back).map_or_else(|| Datum::faint(t!("[数值过大]")), |n| decimal(n, *scale))
        }),
        Type::Float(32) => a.f64(i).map_or_else(Datum::null, |v| Datum {
            text: format!("{:?}", v as f32),
            kind: super::Kind::Number(v),
        }),
        Type::Other(what) => Datum::faint(tf!("[{what}，无法读取]", what)),
        ty => match arrow::value(a, ty, i) {
            Value::Null => Datum::null(),
            Value::Bool(b) => Datum::yes(b),
            Value::Int(n) => Datum::int(n),
            Value::Float(v) => Datum::real(v),
            Value::Text(s) => Datum::text(s),
            Value::Date(s) => Datum::text(s.replace('T', " ")),
            Value::Blob(n) => Datum::bytes(a.bytes(i).unwrap_or_default(), n as u64),
        },
    }
}

impl Records for Arrow {
    fn heads(&self) -> &[String] {
        &self.heads
    }

    fn count(&self) -> u64 {
        self.starts[self.starts.len() - 1]
    }

    fn read(&self, from: u64, n: usize, cols: Range<usize>, _: bool) -> Vec<Vec<Datum>> {
        let end = (from + n as u64).min(self.count());
        (from..end)
            .map(|r| {
                let b = self.starts.partition_point(|s| *s <= r) - 1;
                let i = (r - self.starts[b]) as usize;
                let one = |c: usize| item(&self.batches[b][c], &self.fields[c], i);
                cols.clone().map(one).collect()
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimals_are_exact() {
        assert_eq!(decimal(12345, 2).text, "123.45");
        assert_eq!(decimal(-5, 3).text, "-0.005");
        assert_eq!(decimal(7, 0).text, "7");
        assert_eq!(decimal(7, -2).text, "700");
        assert_eq!(decimal(i128::MIN, 1).text.len(), 41);
        assert_eq!(big(&[0xFF, 0x00]), Some(-256));
        assert_eq!(big(&[0; 20]), Some(0));
        let mut wide = [0; 20];
        wide[0] = 1;
        assert_eq!(big(&wide), None);
    }
}
