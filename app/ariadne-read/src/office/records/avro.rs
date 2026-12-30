//! Avro（`.avro`）：一行一条记录，按文件开头的说明一个字段接一个字段地写；分成一块块，每块单独压缩。

use std::collections::HashMap;
use std::io::Read;
use std::ops::Range;
use std::sync::{Arc, Mutex};

use serde_json::Value;
use specular_core::Source;
use specular_decode::DecodeError;
use specular_gis::arrow::{date_text, timestamp_text};

use super::columns::{big, decimal};
use super::{Datum, Kind, Made, Records};

/// 一块解开以后最多多大。
const MOST: usize = 1 << 30;
/// 一层套一层，最多套多深。
const DEEPEST: usize = 40;
/// 同时留着几块解开的。
const KEPT: usize = 6;

pub fn is_avro(b: &[u8]) -> bool {
    b.starts_with(b"Obj\x01")
}

/// 一个字段是什么。
#[derive(Clone, Debug)]
enum Type {
    Null,
    Bool,
    Int,
    Float,
    Double,
    Bytes,
    Text,
    Fixed(usize),
    Enum(Vec<String>),
    Array(Box<Type>),
    Map(Box<Type>),
    Union(Vec<Type>),
    Record(Arc<Vec<(String, Type)>>),
    /// 前面说过的类型，只写了名字（可以套着自己）。
    Named(String),
    Date,
    /// 一天里的时间、日期和时间：每秒多少个。
    Time(u32),
    Stamp(u32),
    Decimal(i32),
}

/// 说过名字的类型。
type Names = HashMap<String, Type>;

fn typed(v: &Value, names: &mut Names, space: &str, depth: usize) -> Option<Type> {
    if depth > DEEPEST {
        return None;
    }
    match v {
        Value::String(s) => Some(match s.as_str() {
            "null" => Type::Null,
            "boolean" => Type::Bool,
            "int" | "long" => Type::Int,
            "float" => Type::Float,
            "double" => Type::Double,
            "bytes" => Type::Bytes,
            "string" => Type::Text,
            name => Type::Named(full(name, space)),
        }),
        Value::Array(all) => {
            let all = all.iter().map(|v| typed(v, names, space, depth + 1));
            Some(Type::Union(all.collect::<Option<_>>()?))
        }
        Value::Object(o) => {
            let word = |k: &str| o.get(k).and_then(Value::as_str);
            let space = word("namespace").unwrap_or(space).to_owned();
            let name = word("name").map(|n| full(n, &space)).unwrap_or_default();
            let logical = word("logicalType").unwrap_or("");
            let kind = match o.get("type")? {
                Value::String(s) => s.as_str(),
                more => return typed(more, names, &space, depth + 1),
            };
            let made = match (kind, logical) {
                ("int", "date") => Type::Date,
                ("int", "time-millis") => Type::Time(1000),
                ("long", "time-micros") => Type::Time(1_000_000),
                ("long", "timestamp-millis" | "local-timestamp-millis") => Type::Stamp(1000),
                ("long", "timestamp-micros" | "local-timestamp-micros") => Type::Stamp(1_000_000),
                ("long", "timestamp-nanos" | "local-timestamp-nanos") => Type::Stamp(1_000_000_000),
                ("bytes", "decimal") => {
                    Type::Decimal(o.get("scale").and_then(Value::as_i64).unwrap_or(0) as i32)
                }
                ("fixed", _) => {
                    let n = o.get("size").and_then(Value::as_u64)? as usize;
                    Type::Fixed(n)
                }
                ("enum", _) => {
                    let all = o.get("symbols")?.as_array()?.iter();
                    Type::Enum(all.map(|s| s.as_str().unwrap_or("").to_owned()).collect())
                }
                ("array", _) => {
                    Type::Array(Box::new(typed(o.get("items")?, names, &space, depth + 1)?))
                }
                ("map", _) => {
                    Type::Map(Box::new(typed(o.get("values")?, names, &space, depth + 1)?))
                }
                ("record" | "error", _) => {
                    let mut fields = Vec::new();
                    for f in o.get("fields")?.as_array()? {
                        let name = f.get("name")?.as_str()?.to_owned();
                        fields.push((name, typed(f.get("type")?, names, &space, depth + 1)?));
                    }
                    Type::Record(Arc::new(fields))
                }
                (s, _) => return typed(&Value::String(s.to_owned()), names, &space, depth + 1),
            };
            if matches!(made, Type::Fixed(_) | Type::Enum(_) | Type::Record(_)) {
                names.insert(name, made.clone());
            }
            Some(made)
        }
        _ => None,
    }
}

fn full(name: &str, space: &str) -> String {
    match name.contains('.') || space.is_empty() {
        true => name.to_owned(),
        false => format!("{space}.{name}"),
    }
}

struct Cur<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Cur<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let own = self.b.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(own)
    }

    /// 变长的整数，正负交替着编号。
    fn int(&mut self) -> Option<i64> {
        let mut v = 0u64;
        for i in 0..10 {
            let b = self.take(1)?[0];
            v |= u64::from(b & 0x7F) << (7 * i);
            if b & 0x80 == 0 {
                return Some((v >> 1) as i64 ^ -((v & 1) as i64));
            }
        }
        None
    }

    fn bytes(&mut self) -> Option<&'a [u8]> {
        let n = usize::try_from(self.int()?).ok()?;
        self.take(n)
    }

    /// 数组和映射：一段段写，每段前面是有几个；负的后面还有字节数。
    fn blocks(&mut self, mut one: impl FnMut(&mut Self) -> Option<()>) -> Option<()> {
        loop {
            let n = self.int()?;
            if n == 0 {
                return Some(());
            }
            if n < 0 {
                self.int()?;
            }
            for _ in 0..n.unsigned_abs() {
                let before = self.at;
                one(self)?;
                // 一个个都不占地方的，数目再大也没有意义。
                if self.at == before && n.unsigned_abs() > 1 << 20 {
                    return None;
                }
            }
        }
    }

    fn value(&mut self, t: &Type, names: &Names, depth: usize) -> Option<Datum> {
        if depth > DEEPEST {
            return None;
        }
        Some(match t {
            Type::Null => Datum::null(),
            Type::Bool => Datum::yes(self.take(1)?[0] != 0),
            Type::Int => Datum::int(self.int()?),
            Type::Float => {
                let v = f32::from_le_bytes(self.take(4)?.try_into().ok()?);
                Datum {
                    text: format!("{v:?}"),
                    kind: Kind::Number(f64::from(v)),
                }
            }
            Type::Double => Datum::real(f64::from_le_bytes(self.take(8)?.try_into().ok()?)),
            Type::Bytes => {
                let b = self.bytes()?;
                Datum::bytes(b, b.len() as u64)
            }
            Type::Text => Datum::text(String::from_utf8_lossy(self.bytes()?)),
            Type::Fixed(n) => {
                let b = self.take(*n)?;
                Datum::bytes(b, b.len() as u64)
            }
            Type::Enum(all) => {
                let i = usize::try_from(self.int()?).ok()?;
                Datum::text(all.get(i)?.clone())
            }
            Type::Union(all) => {
                let i = usize::try_from(self.int()?).ok()?;
                self.value(all.get(i)?, names, depth + 1)?
            }
            Type::Named(name) => self.value(names.get(name)?, names, depth + 1)?,
            Type::Date => Datum::text(date_text(self.int()?)),
            Type::Time(per) => {
                let s = timestamp_text(self.int()?, *per);
                Datum::text(s.split_once('T').map_or(s.as_str(), |t| t.1))
            }
            Type::Stamp(per) => Datum::text(timestamp_text(self.int()?, *per).replace('T', " ")),
            Type::Decimal(scale) => match big(self.bytes()?) {
                Some(n) => decimal(n, *scale),
                None => Datum::faint(t!("[数值过大]")),
            },
            Type::Array(of) => {
                let mut o = String::from("[");
                self.blocks(|c| {
                    let v = c.value(of, names, depth + 1)?;
                    push(&mut o, "", &v);
                    Some(())
                })?;
                o.push(']');
                Datum::text(o)
            }
            Type::Map(of) => {
                let mut o = String::from("{");
                self.blocks(|c| {
                    let key = String::from_utf8_lossy(c.bytes()?).into_owned();
                    let v = c.value(of, names, depth + 1)?;
                    push(&mut o, &key, &v);
                    Some(())
                })?;
                o.push('}');
                Datum::text(o)
            }
            Type::Record(fields) => {
                let mut o = String::from("{");
                for (name, t) in fields.iter() {
                    let v = self.value(t, names, depth + 1)?;
                    push(&mut o, name, &v);
                }
                o.push('}');
                Datum::text(o)
            }
        })
    }
}

/// 接上一项；太长的后面不写了。
fn push(o: &mut String, name: &str, v: &Datum) {
    if o.len() > 100_000 {
        if !o.ends_with('…') {
            o.push('…');
        }
        return;
    }
    if o.len() > 1 {
        o.push_str(", ");
    }
    if !name.is_empty() {
        o.push_str(name);
        o.push_str(": ");
    }
    o.push_str(&v.text);
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Codec {
    Plain,
    Deflate,
    Snappy,
    Zstd,
}

fn unpacked(codec: Codec, b: &[u8]) -> Option<Vec<u8>> {
    match codec {
        Codec::Plain => Some(b.to_vec()),
        Codec::Deflate => {
            let mut out = Vec::new();
            let mut all = flate2::read::DeflateDecoder::new(b).take(MOST as u64);
            all.read_to_end(&mut out).ok()?;
            Some(out)
        }
        // 末尾四个字节是校验。
        Codec::Snappy => specular_gis::codec::snappy(b.get(..b.len().checked_sub(4)?)?, MOST).ok(),
        Codec::Zstd => specular_gis::codec::zstd(b, MOST).ok(),
    }
}

/// 解开的一块：一行行，每行一个个字段。
type Decoded = Arc<Vec<Vec<Datum>>>;

struct Avro {
    source: Arc<Source>,
    heads: Vec<String>,
    types: Vec<Type>,
    names: Names,
    codec: Codec,
    /// 每块在文件里的哪一段；从第几行开始，最后是一共几行。
    blocks: Vec<Range<usize>>,
    starts: Vec<u64>,
    /// 最近解开的几块。
    kept: Mutex<Vec<(usize, Decoded)>>,
}

impl Avro {
    fn block(&self, i: usize) -> Decoded {
        let mut kept = self
            .kept
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(at) = kept.iter().position(|k| k.0 == i) {
            let own = kept.remove(at);
            let made = Arc::clone(&own.1);
            kept.push(own);
            return made;
        }
        let n = (self.starts[i + 1] - self.starts[i]) as usize;
        let mut rows = Vec::new();
        if let Some(data) = unpacked(self.codec, &self.source.bytes()[self.blocks[i].clone()]) {
            let mut c = Cur { b: &data, at: 0 };
            for _ in 0..n {
                let row = self.types.iter().map(|t| c.value(t, &self.names, 0));
                let Some(row) = row.collect::<Option<Vec<_>>>() else {
                    break;
                };
                rows.push(row);
            }
        }
        let made = Arc::new(rows);
        if kept.len() >= KEPT {
            kept.remove(0);
        }
        kept.push((i, Arc::clone(&made)));
        made
    }
}

impl Records for Avro {
    fn heads(&self) -> &[String] {
        &self.heads
    }

    fn count(&self) -> u64 {
        self.starts[self.starts.len() - 1]
    }

    fn read(&self, from: u64, n: usize, cols: Range<usize>, _: bool) -> Vec<Vec<Datum>> {
        let end = from.saturating_add(n as u64).min(self.count());
        let mut out = Vec::new();
        let mut at = from;
        while at < end {
            let b = self.starts.partition_point(|s| *s <= at) - 1;
            let own = self.block(b);
            let stop = self.starts[b + 1].min(end);
            for r in at..stop {
                let row = own.get((r - self.starts[b]) as usize);
                let one = |c: usize| match row.and_then(|r| r.get(c)) {
                    Some(d) => d.clone(),
                    None => Datum::faint("—"),
                };
                out.push(cols.clone().map(one).collect());
            }
            at = stop;
        }
        out
    }
}

pub fn open(source: &Arc<Source>, name: String) -> Made {
    let broken = || DecodeError::Malformed("Avro".into());
    let b = source.bytes();
    let mut c = Cur { b, at: 4 };
    let mut meta: HashMap<String, &[u8]> = HashMap::new();
    c.blocks(|c| {
        let key = String::from_utf8_lossy(c.bytes()?).into_owned();
        let value = c.bytes()?;
        meta.insert(key, value);
        Some(())
    })
    .ok_or_else(broken)?;
    let mark = c.take(16).ok_or_else(broken)?;
    let codec = match meta.get("avro.codec").copied().unwrap_or(b"null") {
        b"null" => Codec::Plain,
        b"deflate" => Codec::Deflate,
        b"snappy" => Codec::Snappy,
        b"zstandard" => Codec::Zstd,
        other => {
            let name = String::from_utf8_lossy(other);
            return Err(crate::told(tf!("不支持 {name} 压缩方式", name)));
        }
    };
    let schema: Value = (meta.get("avro.schema"))
        .and_then(|s| serde_json::from_slice(s).ok())
        .ok_or_else(broken)?;
    let mut names = Names::new();
    let all = typed(&schema, &mut names, "", 0).ok_or_else(broken)?;
    // 最外面多半是记录，每个字段一列；不是的就只有一列。
    let (heads, types): (Vec<String>, Vec<Type>) = match all {
        Type::Record(fields) => fields.iter().cloned().unzip(),
        one => (vec![name.clone()], vec![one]),
    };
    let mut blocks = Vec::new();
    let mut starts = vec![0u64];
    let mut torn = Vec::new();
    while c.at < b.len() {
        let next = |c: &mut Cur| {
            let n = u64::try_from(c.int()?).ok()?;
            let size = usize::try_from(c.int()?).ok()?;
            let from = c.at;
            c.take(size)?;
            (c.take(16)? == mark).then_some((n, from..from + size))
        };
        let Some((n, own)) = next(&mut c) else {
            torn.push(crate::ended().to_owned());
            break;
        };
        // 一行至少占一个字节；什么字段也没有的除外。
        blocks.push(own);
        starts.push(starts[starts.len() - 1].saturating_add(n.min(1 << 40)));
    }
    let what = super::extent("Avro", starts[starts.len() - 1], heads.len());
    let table = Avro {
        source: Arc::clone(source),
        heads,
        types,
        names,
        codec,
        blocks,
        starts,
        kept: Mutex::default(),
    };
    Ok((
        what,
        vec![(name, Box::new(table) as Box<dyn Records>)],
        torn,
    ))
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn int(v: i64) -> Vec<u8> {
        let mut v = ((v << 1) ^ (v >> 63)) as u64;
        let mut o = Vec::new();
        while v > 0x7F {
            o.push(v as u8 | 0x80);
            v >>= 7;
        }
        o.push(v as u8);
        o
    }

    fn words(s: &[u8]) -> Vec<u8> {
        [int(s.len() as i64), s.to_vec()].concat()
    }

    const SCHEMA: &str = r#"{"type":"record","name":"Row","namespace":"a.b","fields":[
{"name":"id","type":"long"},{"name":"名字","type":["null","string"]},{"name":"when","type":{"type":"long","logicalType":"timestamp-millis"}},
{"name":"cost","type":{"type":"bytes","logicalType":"decimal","precision":9,"scale":2}},
{"name":"kind","type":{"type":"enum","name":"Kind","symbols":["A","B"]}},
{"name":"list","type":{"type":"array","items":"int"}},{"name":"map","type":{"type":"map","values":"double"}},
{"name":"next","type":["null","Row"]}]}"#;

    fn row(i: i64, nested: bool) -> Vec<u8> {
        let mut o = int(i);
        if i % 2 == 0 {
            o.extend(int(0));
        } else {
            o.extend(int(1));
            o.extend(words("行".as_bytes()));
        }
        o.extend(int(1_000 * i));
        o.extend(words(&[0x04, 0xD2]));
        o.extend(int(i % 2));
        // 三个数，写成一段负的（带字节数）和一段正的。
        o.extend([int(-2), int(2), int(7), int(-8), int(1), int(9), int(0)].concat());
        o.extend([int(1), words(b"k"), 0.5f64.to_le_bytes().to_vec(), int(0)].concat());
        if nested {
            o.extend(int(1));
            o.extend(row(i + 1, false));
        } else {
            o.extend(int(0));
        }
        o
    }

    fn file(codec: &str, pack: impl Fn(&[u8]) -> Vec<u8>) -> Vec<u8> {
        let mut o = b"Obj\x01".to_vec();
        o.extend(int(2));
        o.extend(words(b"avro.schema"));
        o.extend(words(SCHEMA.as_bytes()));
        o.extend(words(b"avro.codec"));
        o.extend(words(codec.as_bytes()));
        o.extend(int(0));
        let mark = [7u8; 16];
        o.extend(mark);
        for part in [0..3, 3..5] {
            let n = part.end - part.start;
            let data: Vec<u8> = part.flat_map(|i| row(i, i == 1)).collect();
            let data = pack(&data);
            o.extend(int(n));
            o.extend(words(&data));
            o.extend(mark);
        }
        o
    }

    #[test]
    fn every_field() {
        let deflate = |b: &[u8]| {
            let mut e = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
            e.write_all(b).unwrap();
            e.finish().unwrap()
        };
        // Snappy：长度，然后全是原样写的。
        let snappy = |b: &[u8]| {
            let n = b.len();
            let mut o = vec![
                n as u8 | 0x80,
                (n >> 7) as u8,
                61 << 2,
                (n - 1) as u8,
                ((n - 1) >> 8) as u8,
            ];
            o.extend(b);
            o.extend([0; 4]);
            o
        };
        for b in [
            file("null", <[u8]>::to_vec),
            file("deflate", deflate),
            file("snappy", snappy),
        ] {
            let source = Arc::new(Source::from_vec("a.avro", b.clone()));
            let (_, tables, torn) = open(&source, "a".into()).unwrap();
            assert!(torn.is_empty());
            let t = &tables[0].1;
            assert_eq!((t.count(), t.heads().len()), (5, 8));
            let r = t.read(1, 4, 0..8, false);
            let row: Vec<&str> = r[0].iter().map(|d| d.text.as_str()).collect();
            assert_eq!(row[..5], ["1", "行", "1970-01-01 00:00:01", "12.34", "B"]);
            assert_eq!(row[5..7], ["[7, -8, 9]", "{k: 0.5}"]);
            assert!(
                row[7].starts_with("{id: 2, 名字: NULL, when: "),
                "{}",
                row[7]
            );
            assert_eq!((r[3][0].text.as_str(), r.len()), ("4", 4));
            for n in 4..b.len() {
                let source = Arc::new(Source::from_vec("a.avro", b[..n].to_vec()));
                if let Ok((_, t, _)) = open(&source, String::new()) {
                    t[0].1.read(0, 9, 0..8, false);
                }
            }
        }
    }
}
