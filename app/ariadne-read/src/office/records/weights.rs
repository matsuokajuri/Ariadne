//! 机器学习的模型文件：safetensors、GGUF 和 ONNX。只列出里面有什么（每个张量的类型、形状、
//! 大小，写着的说明，ONNX 还有计算的步骤），不计算。

use std::sync::Arc;

use ariadne_lang::t;
use specular_core::Source;
use specular_decode::DecodeError;

use super::pairs::Flat;
use super::{Datum, Made, Records, extent};
use crate::facts::bytes;

/// 一串值（比如词表）最多列出这么多个。
const FIRST: usize = 32;
/// 套得再深就不往下读了。
const DEEPEST: usize = 16;

pub fn is(ext: &str) -> bool {
    matches!(ext, "safetensors" | "gguf" | "onnx")
}

pub fn open(source: &Arc<Source>, stem: String) -> Option<Made> {
    let b = source.bytes();
    let ext = crate::extension(source.path());
    if b.starts_with(b"GGUF") {
        return Some(gguf(b).unwrap_or_else(|| Err(crate::broken())));
    }
    match &*ext {
        "safetensors" => Some(tensors(b, stem).unwrap_or_else(|| Err(crate::broken()))),
        "onnx" => Some(onnx(b).unwrap_or_else(|| Err(crate::broken()))),
        _ => None,
    }
}

pub(super) fn shape(d: &[u64]) -> String {
    let d: Vec<String> = d.iter().map(u64::to_string).collect();
    d.join(" × ")
}

/// 一个张量。
pub(super) struct Tensor {
    pub name: String,
    pub kind: String,
    pub dims: Vec<u64>,
    pub size: Option<u64>,
}

pub(super) type Sheet = (String, Box<dyn Records>);

fn sheet(name: &str, heads: Vec<&str>, rows: Vec<Vec<Datum>>) -> Sheet {
    let heads = heads.into_iter().map(str::to_owned).collect();
    (name.to_owned(), Box::new(Flat { heads, rows }))
}

pub(super) fn weights(all: &[Tensor]) -> Sheet {
    let rows = all.iter().map(|t| {
        let n = t.dims.iter().fold(1u64, |a, b| a.saturating_mul(*b));
        vec![
            Datum::text(&*t.name),
            Datum::text(&*t.kind),
            Datum::text(shape(&t.dims)),
            Datum::int(n),
            t.size.map(|n| Datum::faint(bytes(n))).unwrap_or_default(),
        ]
    });
    let heads = vec![
        t!("名称"),
        t!("数据类型"),
        t!("形状"),
        t!("元素数"),
        t!("大小"),
    ];
    sheet(t!("张量"), heads, rows.collect())
}

fn notes(all: Vec<(String, Datum)>) -> Option<Sheet> {
    let rows: Vec<Vec<Datum>> = all
        .into_iter()
        .map(|(k, v)| vec![Datum::text(k), v])
        .collect();
    (!rows.is_empty()).then(|| sheet(t!("说明"), vec![t!("名称"), t!("内容")], rows))
}

fn tensors(b: &[u8], stem: String) -> Option<Made> {
    let n = u64::from_le_bytes(*b.first_chunk()?);
    let head = b.get(8..8usize.checked_add(usize::try_from(n).ok()?)?)?;
    let serde_json::Value::Object(all) = serde_json::from_slice(head).ok()? else {
        return None;
    };
    let mut own = Vec::new();
    let mut said = Vec::new();
    for (name, v) in all {
        if name == "__metadata__" {
            for (k, v) in v.as_object()? {
                said.push((k.clone(), Datum::text(v.as_str().unwrap_or_default())));
            }
            continue;
        }
        let list = |k: &str| -> Option<Vec<u64>> {
            v.get(k)?.as_array()?.iter().map(|v| v.as_u64()).collect()
        };
        let at = list("data_offsets")?;
        let [from, to] = *at.as_slice() else {
            return None;
        };
        let t = Tensor {
            name,
            kind: v.get("dtype")?.as_str()?.to_owned(),
            dims: list("shape")?,
            size: Some(to.checked_sub(from)?),
        };
        own.push((from, t));
    }
    own.sort_by_key(|t| t.0);
    let end = own.iter().map(|t| t.0 + t.1.size.unwrap_or(0)).max();
    let torn = (end.unwrap_or(0) > (b.len() - 8 - head.len()) as u64)
        .then(|| crate::ended().to_owned())
        .into_iter()
        .collect();
    let own: Vec<Tensor> = own.into_iter().map(|t| t.1).collect();
    let (_, records) = weights(&own);
    let mut list = vec![(stem, records)];
    list.extend(notes(said));
    Some(Ok((extent("safetensors", own.len(), 5), list, torn)))
}

struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
}

/// 每种类型几个数一块、一块多少字节。
fn ggml(kind: u32) -> Option<(&'static str, u64, u64)> {
    Some(match kind {
        0 => ("F32", 1, 4),
        1 => ("F16", 1, 2),
        2 => ("Q4_0", 32, 18),
        3 => ("Q4_1", 32, 20),
        6 => ("Q5_0", 32, 22),
        7 => ("Q5_1", 32, 24),
        8 => ("Q8_0", 32, 34),
        9 => ("Q8_1", 32, 36),
        10 => ("Q2_K", 256, 84),
        11 => ("Q3_K", 256, 110),
        12 => ("Q4_K", 256, 144),
        13 => ("Q5_K", 256, 176),
        14 => ("Q6_K", 256, 210),
        15 => ("Q8_K", 256, 292),
        16 => ("IQ2_XXS", 256, 66),
        17 => ("IQ2_XS", 256, 74),
        18 => ("IQ3_XXS", 256, 104),
        19 => ("IQ1_S", 256, 50),
        20 => ("IQ4_NL", 32, 18),
        21 => ("IQ3_S", 256, 110),
        22 => ("IQ2_S", 256, 82),
        23 => ("IQ2_M", 256, 82),
        24 => ("I8", 1, 1),
        25 => ("I16", 1, 2),
        26 => ("I32", 1, 4),
        27 => ("I64", 1, 8),
        28 => ("F64", 1, 8),
        29 => ("IQ1_M", 256, 56),
        30 => ("BF16", 1, 2),
        34 => ("TQ1_0", 256, 54),
        35 => ("TQ2_0", 256, 66),
        39 => ("MXFP4", 32, 17),
        _ => return None,
    })
}

struct Gguf<'a> {
    b: Bytes<'a>,
    /// 第一版的长度只有四个字节。
    old: bool,
}

impl Gguf<'_> {
    fn long(&mut self) -> Option<u64> {
        if self.old {
            self.b.u32().map(u64::from)
        } else {
            self.b.u64()
        }
    }

    fn text(&mut self) -> Option<String> {
        let n = usize::try_from(self.long()?).ok()?;
        Some(String::from_utf8_lossy(self.b.take(n)?).into_owned())
    }

    fn value(&mut self, kind: u32, deep: usize) -> Option<Datum> {
        Some(match kind {
            0 => Datum::int(self.b.take(1)?[0]),
            1 => Datum::int(self.b.take(1)?[0].cast_signed()),
            2 => Datum::int(u16::from_le_bytes(self.b.take(2)?.try_into().ok()?)),
            3 => Datum::int(i16::from_le_bytes(self.b.take(2)?.try_into().ok()?)),
            4 => Datum::int(self.b.u32()?),
            5 => Datum::int(self.b.u32()?.cast_signed()),
            6 => {
                let v = f32::from_bits(self.b.u32()?);
                Datum {
                    text: format!("{v:?}"),
                    kind: super::Kind::Number(f64::from(v)),
                }
            }
            7 => Datum::yes(self.b.take(1)?[0] != 0),
            8 => Datum::text(self.text()?),
            9 => {
                let kind = self.b.u32()?;
                let n = self.long()?;
                if deep > DEEPEST {
                    return None;
                }
                let mut own = Vec::new();
                for i in 0..n {
                    let v = self.value(kind, deep + 1)?;
                    if (i as usize) < FIRST {
                        own.push(v.text);
                    }
                }
                let own = own.join(", ");
                match n as usize > FIRST {
                    true => Datum::text(tf!("共 {n} 项：{own} …", n, own)),
                    false => Datum::text(own),
                }
            }
            10 => Datum::int(self.b.u64()?),
            11 => Datum::int(self.b.u64()?.cast_signed()),
            12 => Datum::real(f64::from_bits(self.b.u64()?)),
            _ => return None,
        })
    }
}

fn gguf(b: &[u8]) -> Option<Made> {
    let mut g = Gguf {
        b: Bytes(b.get(4..)?),
        old: false,
    };
    let version = g.b.u32()?;
    if !(1..=3).contains(&version) {
        let v = version.swap_bytes();
        let version = if v <= 3 { v } else { version };
        let what = tf!("不支持 GGUF 第 {version} 版", version);
        return Some(Err(DecodeError::Unsupported(what)));
    }
    g.old = version == 1;
    let (count, said) = (g.long()?, g.long()?);
    let mut all = vec![(t!("版本").to_owned(), Datum::int(version))];
    for _ in 0..said {
        let name = g.text()?;
        let kind = g.b.u32()?;
        all.push((name, g.value(kind, 0)?));
    }
    let mut own = Vec::new();
    let mut end = 0;
    for _ in 0..count {
        let name = g.text()?;
        let n = g.b.u32()?;
        if n > 8 {
            return None;
        }
        let dims: Option<Vec<u64>> = (0..n).map(|_| g.long()).collect();
        let (dims, kind, at) = (dims?, g.b.u32()?, g.b.u64()?);
        let n = dims.iter().fold(1u64, |a, b| a.saturating_mul(*b));
        let known = ggml(kind);
        let size = known.map(|(_, per, size)| n.div_ceil(per).saturating_mul(size));
        end = end.max(at.saturating_add(size.unwrap_or(0)));
        own.push(Tensor {
            name,
            kind: known.map_or_else(|| kind.to_string(), |k| k.0.to_owned()),
            dims,
            size,
        });
    }
    let torn = (end > g.b.0.len() as u64).then(|| crate::ended().to_owned());
    let mut list = vec![weights(&own)];
    list.extend(notes(all));
    Some(Ok((
        extent("GGUF", own.len(), 5),
        list,
        torn.into_iter().collect(),
    )))
}

/// Protocol Buffers 的一项。
enum Field<'a> {
    Int(u64),
    Real(f32),
    Bytes(&'a [u8]),
}

impl<'a> Field<'a> {
    fn bytes(&self) -> &'a [u8] {
        match self {
            Field::Bytes(b) => b,
            _ => &[],
        }
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(self.bytes()).into_owned()
    }

    fn int(&self) -> i64 {
        match self {
            Field::Int(n) => n.cast_signed(),
            _ => 0,
        }
    }

    /// 一串整数：挨着写的，或者一个一个写的。
    fn ints(&self) -> Vec<i64> {
        let mut b = Bytes(self.bytes());
        match self {
            Field::Int(n) => vec![n.cast_signed()],
            _ => std::iter::from_fn(|| varint(&mut b))
                .map(u64::cast_signed)
                .collect(),
        }
    }
}

fn varint(b: &mut Bytes<'_>) -> Option<u64> {
    let mut v = 0;
    for i in 0..10 {
        let c = b.take(1)?[0];
        v |= u64::from(c & 0x7F) << (7 * i);
        if c & 0x80 == 0 {
            return Some(v);
        }
    }
    None
}

/// 一条消息里的每一项；断在半截的，前面的照给。
fn fields(b: &[u8]) -> impl Iterator<Item = (u64, Field<'_>)> {
    let mut b = Bytes(b);
    std::iter::from_fn(move || {
        let key = varint(&mut b)?;
        let v = match key & 7 {
            0 => Field::Int(varint(&mut b)?),
            1 => Field::Int(b.u64()?),
            2 => {
                let n = usize::try_from(varint(&mut b)?).ok()?;
                Field::Bytes(b.take(n)?)
            }
            5 => Field::Real(f32::from_bits(b.u32()?)),
            _ => return None,
        };
        Some((key >> 3, v))
    })
}

fn onnx_kind(n: i64) -> String {
    const NAMES: [&str; 23] = [
        "FLOAT",
        "UINT8",
        "INT8",
        "UINT16",
        "INT16",
        "INT32",
        "INT64",
        "STRING",
        "BOOL",
        "FLOAT16",
        "DOUBLE",
        "UINT32",
        "UINT64",
        "COMPLEX64",
        "COMPLEX128",
        "BFLOAT16",
        "FLOAT8E4M3FN",
        "FLOAT8E4M3FNUZ",
        "FLOAT8E5M2",
        "FLOAT8E5M2FNUZ",
        "UINT4",
        "INT4",
        "FLOAT4E2M1",
    ];
    let name = usize::try_from(n - 1).ok().and_then(|n| NAMES.get(n));
    name.map_or_else(|| n.to_string(), |n| (*n).to_owned())
}

/// 一个张量每个数几个比特。
fn onnx_bits(n: i64) -> Option<u64> {
    Some(match n {
        2 | 3 | 9 | 17..=20 => 8,
        4 | 5 | 10 | 16 => 16,
        1 | 6 | 12 => 32,
        7 | 11 | 13 | 14 => 64,
        15 => 128,
        21..=23 => 4,
        _ => return None,
    })
}

fn onnx_tensor(b: &[u8]) -> Tensor {
    let (mut name, mut kind, mut dims) = (String::new(), 0, Vec::new());
    for (n, f) in fields(b) {
        match n {
            1 => dims.extend(f.ints().iter().map(|n| n.cast_unsigned())),
            2 => kind = f.int(),
            8 => name = f.text(),
            _ => {}
        }
    }
    let n = dims.iter().fold(1u64, |a, b| a.saturating_mul(*b));
    Tensor {
        name,
        kind: onnx_kind(kind),
        dims,
        size: onnx_bits(kind).map(|b| n.saturating_mul(b).div_ceil(8)),
    }
}

/// 输入或输出：名字、类型、形状（不定的那几维写着名字）。
fn onnx_value(what: &str, b: &[u8]) -> Vec<Datum> {
    let (mut name, mut kind, mut dims) = (String::new(), String::new(), Vec::new());
    for (n, f) in fields(b) {
        match n {
            1 => name = f.text(),
            2 => {
                for (_, t) in fields(f.bytes()).filter(|f| f.0 == 1) {
                    for (n, f) in fields(t.bytes()) {
                        match n {
                            1 => kind = onnx_kind(f.int()),
                            2 => dims.extend(fields(f.bytes()).map(|d| {
                                let d = fields(d.1.bytes()).next();
                                match d {
                                    Some((1, v)) => v.int().to_string(),
                                    Some((_, v)) => v.text(),
                                    None => "?".to_owned(),
                                }
                            })),
                            _ => {}
                        }
                    }
                }
            }
            _ => {}
        }
    }
    let (kind, dims) = (Datum::text(kind), Datum::text(dims.join(" × ")));
    vec![Datum::text(what), Datum::text(name), kind, dims]
}

fn listed(all: Vec<String>) -> String {
    let more = all.len() > FIRST;
    let mut s = all.into_iter().take(FIRST).collect::<Vec<_>>().join(", ");
    if more {
        s.push_str(" …");
    }
    s
}

fn attribute(b: &[u8]) -> String {
    let mut name = String::new();
    let mut v = Vec::new();
    for (n, f) in fields(b) {
        match (n, &f) {
            (1, _) => name = f.text(),
            (2 | 7, Field::Real(x)) => v.push(format!("{x:?}")),
            (7, Field::Bytes(b)) => v.extend(
                b.as_chunks::<4>()
                    .0
                    .iter()
                    .map(|c| format!("{:?}", f32::from_le_bytes(*c))),
            ),
            (3 | 8, _) => v.extend(f.ints().iter().map(i64::to_string)),
            (4 | 9, _) => v.push(f.text()),
            (5, _) => {
                let t = onnx_tensor(f.bytes());
                v.push(format!("{} [{}]", t.kind, shape(&t.dims)));
            }
            (6 | 11, _) => v.push(t!("子图").to_owned()),
            _ => {}
        }
    }
    format!("{name}={}", listed(v))
}

fn onnx(b: &[u8]) -> Option<Made> {
    let mut said = Vec::new();
    let mut graph: Option<&[u8]> = None;
    for (n, f) in fields(b) {
        let name = match n {
            1 => t!("格式版本"),
            2 => t!("生成软件"),
            3 => t!("软件版本"),
            4 => t!("所属域"),
            5 => t!("模型版本"),
            6 => t!("说明"),
            7 => {
                graph = Some(f.bytes());
                continue;
            }
            8 => {
                let (mut domain, mut version) = (String::new(), 0);
                for (n, f) in fields(f.bytes()) {
                    match n {
                        1 => domain = f.text(),
                        2 => version = f.int(),
                        _ => {}
                    }
                }
                let domain = if domain.is_empty() {
                    "ai.onnx"
                } else {
                    &domain
                };
                said.push((format!("{} {domain}", t!("算子集")), Datum::int(version)));
                continue;
            }
            14 => {
                let mut own = [String::new(), String::new()];
                for (n, f) in fields(f.bytes()) {
                    if let Some(o) = own.get_mut(n.wrapping_sub(1) as usize) {
                        *o = f.text();
                    }
                }
                let [k, v] = own;
                said.push((k, Datum::text(v)));
                continue;
            }
            _ => continue,
        };
        let v = match f {
            Field::Int(n) => Datum::int(n.cast_signed()),
            _ => Datum::text(f.text()),
        };
        if !v.text.is_empty() {
            said.push((name.to_owned(), v));
        }
    }
    let graph = graph?;
    let (mut steps, mut own, mut ends) = (Vec::new(), Vec::new(), Vec::new());
    for (n, f) in fields(graph) {
        match n {
            1 => {
                let (mut name, mut op) = (String::new(), String::new());
                let (mut from, mut to, mut with) = (Vec::new(), Vec::new(), Vec::new());
                for (n, f) in fields(f.bytes()) {
                    match n {
                        1 => from.push(f.text()),
                        2 => to.push(f.text()),
                        3 => name = f.text(),
                        4 => op = f.text(),
                        5 => with.push(attribute(f.bytes())),
                        _ => {}
                    }
                }
                steps.push(vec![
                    Datum::text(op),
                    Datum::text(name),
                    Datum::text(listed(from)),
                    Datum::text(listed(to)),
                    Datum::text(with.join("; ")),
                ]);
            }
            5 => own.push(onnx_tensor(f.bytes())),
            11 => ends.push(onnx_value(t!("输入"), f.bytes())),
            12 => ends.push(onnx_value(t!("输出"), f.bytes())),
            _ => {}
        }
    }
    let rows = steps.len();
    let heads = vec![t!("算子"), t!("名称"), t!("输入"), t!("输出"), t!("属性")];
    // 老的写法把权重也列在输入里。
    let names: std::collections::HashSet<&str> = own.iter().map(|t| &*t.name).collect();
    ends.retain(|e| !names.contains(&*e[1].text));
    let mut list = vec![sheet(t!("计算步骤"), heads, steps)];
    let heads = vec![t!("类别"), t!("名称"), t!("数据类型"), t!("形状")];
    list.push(sheet(t!("输入和输出"), heads, ends));
    if !own.is_empty() {
        list.push(weights(&own));
    }
    list.extend(notes(said));
    Some(Ok((extent("ONNX", rows, 5), list, Vec::new())))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(s: &Sheet) -> Vec<Vec<String>> {
        let r = &s.1;
        let all = r.read(0, 100, 0..r.heads().len(), false);
        let one = |r: Vec<Datum>| r.into_iter().map(|d| d.text).collect();
        all.into_iter().map(one).collect()
    }

    #[test]
    fn safetensors() {
        let head = br#"{"__metadata__":{"format":"pt"},"b":{"dtype":"F16","shape":[2,3],"data_offsets":[4,16]},"a":{"dtype":"I32","shape":[],"data_offsets":[0,4]}}"#;
        let mut b = (head.len() as u64).to_le_bytes().to_vec();
        b.extend(head);
        b.extend([0; 16]);
        let (_, list, torn) = tensors(&b, "model".into()).unwrap().unwrap();
        assert!(torn.is_empty());
        let own = show(&list[0]);
        assert_eq!(own[0][..4], ["a", "I32", "", "1"]);
        assert_eq!(own[1][..4], ["b", "F16", "2 × 3", "6"]);
        assert_eq!(show(&list[1]), [["format", "pt"]]);
        b.truncate(b.len() - 1);
        assert_eq!(tensors(&b, String::new()).unwrap().unwrap().2.len(), 1);
        assert!(tensors(&b[..40], String::new()).is_none());
    }

    #[test]
    fn gguf_values_and_tensors() {
        let mut b = b"GGUF".to_vec();
        let text = |b: &mut Vec<u8>, s: &str| {
            b.extend((s.len() as u64).to_le_bytes());
            b.extend(s.as_bytes());
        };
        b.extend(3u32.to_le_bytes());
        b.extend(1u64.to_le_bytes());
        b.extend(3u64.to_le_bytes());
        text(&mut b, "general.name");
        b.extend(8u32.to_le_bytes());
        text(&mut b, "Tiny");
        text(&mut b, "rope");
        b.extend(6u32.to_le_bytes());
        b.extend(0.1f32.to_le_bytes());
        text(&mut b, "tokens");
        b.extend(9u32.to_le_bytes());
        b.extend(8u32.to_le_bytes());
        b.extend(40u64.to_le_bytes());
        for i in 0..40 {
            text(&mut b, &format!("t{i}"));
        }
        text(&mut b, "blk.0.weight");
        b.extend(2u32.to_le_bytes());
        b.extend(64u64.to_le_bytes());
        b.extend(2u64.to_le_bytes());
        b.extend(2u32.to_le_bytes());
        b.extend(0u64.to_le_bytes());
        b.extend([0; 72]);
        let (_, list, torn) = gguf(&b).unwrap().unwrap();
        assert!(torn.is_empty());
        assert_eq!(
            show(&list[0])[0][..4],
            ["blk.0.weight", "Q4_0", "64 × 2", "128"]
        );
        let said = show(&list[1]);
        assert_eq!(said[1], ["general.name", "Tiny"]);
        assert_eq!(said[2], ["rope", "0.1"]);
        assert!(said[3][1].contains("40") && said[3][1].contains("t31 …"));
        for n in 0..b.len() - 72 {
            assert!(gguf(&b[..n]).is_none(), "{n}");
        }
    }

    #[test]
    fn onnx_graph() {
        // 编号、内容。
        fn put(n: u8, b: &[u8]) -> Vec<u8> {
            [&[n << 3 | 2, b.len() as u8], b].concat()
        }
        let dim = put(1, &[1 << 3, 5]);
        let name = put(1, &put(2, b"N"));
        let shape = put(2, &[dim, name].concat());
        let kind = put(2, &put(1, &[vec![1 << 3, 1], shape].concat()));
        let input = put(11, &[put(1, b"x"), kind].concat());
        let axis = put(5, &[put(1, b"axis"), vec![3 << 3, 1]].concat());
        let node = [
            put(1, b"x"),
            put(1, b"w"),
            put(2, b"y"),
            put(4, b"Gather"),
            axis,
        ];
        let node = put(1, &node.concat());
        let weight = [put(1, &[3, 4]), vec![2 << 3, 7], put(8, b"w")].concat();
        let weight = put(5, &weight);
        let old = put(11, &put(1, b"w"));
        let graph = put(7, &[node, weight, input, old].concat());
        let b = [vec![1 << 3, 8], put(2, b"maker"), graph].concat();
        let (_, list, _) = onnx(&b).unwrap().unwrap();
        assert_eq!(show(&list[0]), [["Gather", "", "x, w", "y", "axis=1"]]);
        let ends = show(&list[1]);
        assert_eq!(
            (ends.len(), &ends[0][1..]),
            (1, &["x", "FLOAT", "5 × N"].map(String::from)[..])
        );
        assert_eq!(show(&list[2])[0][..4], ["w", "INT64", "3 × 4", "12"]);
        assert_eq!(show(&list[3])[1][1], "maker");
        assert!(onnx(b"nothing").is_none());
    }
}
