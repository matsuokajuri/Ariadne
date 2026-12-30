//! Python 存下来的数据：pickle、joblib，和用它写的 PyTorch 模型。pandas 的表格照表格看，
//! 张量列出类型和形状，别的一项一行。文件里要求调用的函数一概不执行。

mod array;
mod frame;
mod machine;

use std::collections::HashSet;
use std::io::{Cursor, Read};
use std::sync::Arc;

use ariadne_lang::t;
use specular_core::Source;

use self::array::Array;
use self::frame::Frame;
use self::machine::{Base, Heap, Id, Node};
use super::weights::{Tensor, shape, weights};
use super::{Datum, Made, Records, extent};
use crate::office::civil;

/// 最多列出这么多项。
const ROWS: usize = 500_000;
const DEEPEST: usize = 60;
/// 一串简单的值，这么多以内写在一格里。
const INLINE: usize = 32;

/// 早期的 PyTorch 文件开头的一个数。
const TORCH: [u8; 10] = [0x6c, 0xfc, 0x9c, 0x46, 0xf9, 0x20, 0x6a, 0xa8, 0x50, 0x19];

pub fn is(ext: &str) -> bool {
    matches!(ext, "pkl" | "pickle" | "pt" | "pth" | "ckpt" | "joblib")
}

pub fn open(source: &Arc<Source>, stem: String) -> Option<Made> {
    let b = source.bytes();
    if b.starts_with(b"PK\x03\x04") {
        let own = packed(b)?;
        return Some(shown(Heap::new(Base::Own(own)), 0, stem, true));
    }
    // 整份压缩过的 joblib。
    if matches!(b, [0x78, 0x01 | 0x5e | 0x9c | 0xda, ..]) {
        let own = specular_gis::codec::inflate(b, 1 << 30).ok()?;
        return Some(shown(Heap::new(Base::Own(own)), 0, stem, false));
    }
    // 第二版以后开头写着版本；更早的是一行行的字，只在扩展名对得上时才认。
    let marked = matches!(b, [0x80, 2..=5, ..]);
    let plain = matches!(b, [b'(' | b']' | b'}' | b'c', ..]);
    if !marked && !plain {
        return None;
    }
    let mut at = 0;
    let old = b.get(4..14) == Some(&TORCH[..]);
    let heap = Heap::new(Base::File(Arc::clone(source)));
    if old {
        // 记号、版本、写它的电脑，第四份才是内容。
        let mut own = Heap::new(Base::File(Arc::clone(source)));
        for _ in 0..3 {
            at = machine::run(&mut own, at)?.1;
        }
    }
    Some(shown(heap, at, stem, old))
}

/// PyTorch 的容器里的 `data.pkl`。
fn packed(b: &[u8]) -> Option<Vec<u8>> {
    let mut zip = zip::ZipArchive::new(Cursor::new(b)).ok()?;
    let name = zip
        .file_names()
        .filter_map(|n| Some(n.ok()?.into_owned()))
        .find(|n| n == "data.pkl" || n.ends_with("/data.pkl"))?;
    let part = zip.by_name(&name).ok()?;
    let mut out = Vec::new();
    part.take(512 << 20).read_to_end(&mut out).ok()?;
    Some(out)
}

fn shown(mut heap: Heap, at: usize, stem: String, torch: bool) -> Made {
    let Some((root, _)) = machine::run(&mut heap, at) else {
        return Err(match heap.full {
            true => crate::told(t!("文件内容过多，无法全部列出")),
            false => crate::broken(),
        });
    };
    let heap = Arc::new(heap);
    let mut walk = Walk {
        heap: &heap,
        tensors: Vec::new(),
        frames: Vec::new(),
        rows: Vec::new(),
        open: HashSet::new(),
        more: false,
    };
    walk.item(root, String::new(), 0);
    let Walk {
        tensors,
        frames,
        rows,
        more,
        ..
    } = walk;
    let mut sheets: Vec<(String, Box<dyn Records>)> = Vec::new();
    let mut told = Vec::new();
    let mut size = (rows.len(), 3);
    let lost: usize = frames.iter().map(|f| f.1.lost).sum();
    if lost > 0 {
        told.push(tf!("{n} 列数据的类型不受支持，未显示", n = lost));
    }
    if more {
        told.push(t!("文件内容过多，未全部列出").to_owned());
    }
    for (i, (name, f)) in frames.into_iter().enumerate() {
        if i == 0 {
            size = f.size();
        }
        let name = if name.is_empty() { stem.clone() } else { name };
        sheets.push((name, Box::new(f)));
    }
    if !tensors.is_empty() {
        if sheets.is_empty() {
            size = (tensors.len(), 5);
        }
        sheets.push(weights(&tensors));
    }
    if !rows.is_empty() || sheets.is_empty() {
        let heads = [t!("名称"), t!("数据类型"), t!("内容")];
        let heads = heads.into_iter().map(str::to_owned).collect();
        let own = super::pairs::Flat { heads, rows };
        let name = if sheets.is_empty() {
            stem
        } else {
            t!("其他内容").to_owned()
        };
        sheets.push((name, Box::new(own)));
    }
    let kind = if torch { "PyTorch" } else { "Python pickle" };
    Ok((extent(kind, size.0, size.1), sheets, told))
}

struct Walk<'h> {
    heap: &'h Arc<Heap>,
    tensors: Vec<Tensor>,
    frames: Vec<(String, Frame)>,
    rows: Vec<Vec<Datum>>,
    /// 正在往下看的，自己套着自己的不再进去。
    open: HashSet<Id>,
    more: bool,
}

impl Walk<'_> {
    fn row(&mut self, name: String, kind: &str, value: Datum) {
        if self.rows.len() >= ROWS {
            self.more = true;
            return;
        }
        self.rows
            .push(vec![Datum::text(name), Datum::faint(kind), value]);
    }

    fn item(&mut self, id: Id, name: String, deep: usize) {
        let heap = Arc::clone(self.heap);
        let heap = &*heap;
        if deep > DEEPEST || !self.open.insert(id) {
            self.row(name, &class(heap, id), Datum::faint("…"));
            return;
        }
        if self.rows.len() < ROWS {
            self.inner(heap, id, name, deep);
        } else {
            self.more = true;
        }
        self.open.remove(&id);
    }

    fn inner(&mut self, heap: &Heap, id: Id, name: String, deep: usize) {
        if let Some(t) = tensor(heap, id, 0) {
            self.tensors.push(Tensor { name, ..t });
            return;
        }
        if let Some(a) = Array::of(heap, id) {
            // 小的写出来，大的当作张量列着。
            if a.len() <= INLINE {
                let kind = format!("ndarray[{}]", a.dtype.name());
                let all: Vec<String> = (0..a.len()).map(|i| a.show(heap, i).text).collect();
                let mut value = all.join(", ");
                if a.dims.len() > 1 {
                    let dims: Vec<u64> = a.dims.iter().map(|d| *d as u64).collect();
                    value = format!("({}) {value}", shape(&dims));
                }
                self.row(name, &kind, Datum::text(value));
            } else {
                self.tensors.push(Tensor {
                    name,
                    kind: a.dtype.name(),
                    dims: a.dims.iter().map(|d| *d as u64).collect(),
                    size: Some(a.size()),
                });
            }
            return;
        }
        if self.frames.len() < 200
            && let Some(f) = Frame::of(self.heap, id)
        {
            self.frames.push((name, f));
            return;
        }
        let under = |k: &str| match (name.is_empty(), k.starts_with('[')) {
            (true, _) => k.to_owned(),
            (_, true) => format!("{name}{k}"),
            _ => format!("{name}.{k}"),
        };
        match heap.get(id) {
            Node::List(v) | Node::Tuple(v) | Node::Set(v)
                if v.len() > INLINE || v.iter().any(|i| !simple(heap, *i)) =>
            {
                for (n, i) in v.iter().enumerate() {
                    self.item(*i, under(&format!("[{n}]")), deep + 1);
                }
            }
            Node::Dict(p) if !p.is_empty() => {
                for (k, v) in p {
                    self.item(*v, under(&brief(heap, *k).text), deep + 1);
                }
            }
            Node::Made {
                args,
                state,
                list,
                pairs,
                ..
            } if value(heap, id).is_none()
                && (state.is_some() || !list.is_empty() || !pairs.is_empty()) =>
            {
                let kind = class(heap, id);
                // 字典、列表的变种只看里面的东西；别的对象先写明是什么。
                if state.is_some() || !kind.ends_with("Dict") && !kind.ends_with("dict") {
                    self.row(name.clone(), &kind, Datum::default());
                }
                let args = heap.items(*args);
                if state.is_none()
                    || args
                        .iter()
                        .any(|a| !matches!(heap.get(*a), Node::Name(_) | Node::None))
                {
                    for (n, a) in args.iter().enumerate() {
                        if !matches!(heap.get(*a), Node::Name(_)) {
                            self.item(*a, under(&format!("[{n}]")), deep + 1);
                        }
                    }
                }
                for (n, i) in list.iter().enumerate() {
                    self.item(*i, under(&format!("[{n}]")), deep + 1);
                }
                for (k, v) in pairs {
                    self.item(*v, under(&brief(heap, *k).text), deep + 1);
                }
                self.fields(heap, *state, &name, deep);
            }
            _ => {
                let kind = class(heap, id);
                self.row(name, &kind, brief(heap, id));
            }
        }
    }

    /// 对象的各个字段。
    fn fields(&mut self, heap: &Heap, state: Option<Id>, name: &str, deep: usize) {
        let Some(state) = state else {
            return;
        };
        let at = |k: &str| match name.is_empty() {
            true => k.to_owned(),
            false => format!("{name}.{k}"),
        };
        match heap.get(state) {
            Node::Dict(p) => {
                for (k, v) in p {
                    let key = brief(heap, *k).text;
                    // PyTorch 的模块：参数和下一层写在这三项里面，名字里不写。
                    if matches!(&*key, "_parameters" | "_buffers" | "_modules") {
                        let inner = match heap.get(*v) {
                            Node::Dict(p) | Node::Made { pairs: p, .. } => p.as_slice(),
                            _ => &[],
                        };
                        for (k, v) in inner {
                            if !matches!(heap.get(*v), Node::None) {
                                self.item(*v, at(&brief(heap, *k).text), deep + 1);
                            }
                        }
                        continue;
                    }
                    self.item(*v, at(&key), deep + 1);
                }
            }
            // `(__dict__, __slots__)`。
            Node::Tuple(v) if v.len() == 2 && deep < DEEPEST => {
                for s in v {
                    if matches!(heap.get(*s), Node::Dict(_)) {
                        self.fields(heap, Some(*s), name, deep + 1);
                    }
                }
            }
            Node::None => {}
            _ => self.item(state, at("state"), deep + 1),
        }
    }
}

/// 一格写得下的。
fn simple(heap: &Heap, id: Id) -> bool {
    match heap.get(id) {
        Node::None | Node::Bool(_) | Node::Int(_) | Node::Float(_) | Node::Name(_) => true,
        Node::Text(t) => t.len() < 60,
        _ => value(heap, id).is_some(),
    }
}

/// 是什么类型。
fn class(heap: &Heap, id: Id) -> String {
    match heap.get(id) {
        Node::None => "None",
        Node::Bool(_) => "bool",
        Node::Int(_) | Node::Big(_) => "int",
        Node::Float(_) => "float",
        Node::Text(_) => "str",
        Node::Bytes(_) => "bytes",
        Node::List(_) => "list",
        Node::Tuple(_) => "tuple",
        Node::Set(_) => "set",
        Node::Dict(_) => "dict",
        Node::Name(_) => "type",
        Node::Away(_) => "storage",
        Node::Made { what, args, .. } => {
            let name = heap.name(*what);
            // `copyreg._reconstructor(类, object, None)`。
            let own = match name.rsplit('.').next() {
                Some("_reconstructor" | "__newobj__") => {
                    heap.items(*args).first().map_or("", |c| heap.name(*c))
                }
                _ => name,
            };
            for home in ["builtins.", "__builtin__."] {
                if let Some(n) = own.strip_prefix(home) {
                    return n.to_owned();
                }
            }
            own
        }
    }
    .to_owned()
}

/// 几种常见的对象，直接写出是什么值。
fn value(heap: &Heap, id: Id) -> Option<Datum> {
    let Node::Made {
        what, args, list, ..
    } = heap.get(id)
    else {
        return None;
    };
    let args = heap.items(*args);
    let raw = |i: usize| heap.raw(*args.get(i)?);
    let name = heap.name(*what);
    let tail = name.rsplit('.').next().unwrap_or("");
    Some(match (name.split('.').next().unwrap_or(""), tail) {
        ("datetime", "datetime") => {
            let b = raw(0)?;
            let [y1, y2, m, d, h, min, s, a, b, c] = *b.first_chunk::<10>()?;
            let y = u32::from(y1) << 8 | u32::from(y2);
            let mut out = format!("{y:04}-{:02}-{d:02} {h:02}:{min:02}:{s:02}", m & 0x7F);
            let micro = u32::from(a) << 16 | u32::from(b) << 8 | u32::from(c);
            if micro > 0 {
                out += &format!(".{micro:06}");
            }
            Datum::text(out)
        }
        ("datetime", "date") => {
            let [y1, y2, m, d] = *raw(0)?.first_chunk::<4>()?;
            let y = u32::from(y1) << 8 | u32::from(y2);
            Datum::text(format!("{y:04}-{m:02}-{d:02}"))
        }
        ("datetime", "time") => {
            let [h, m, s] = *raw(0)?.first_chunk::<3>()?;
            Datum::text(format!("{:02}:{m:02}:{s:02}", h & 0x7F))
        }
        ("datetime", "timedelta") => {
            let n = |i: usize| args.get(i).and_then(|v| heap.int(*v)).unwrap_or(0);
            let secs = n(1);
            Datum::text(format!(
                "{} d {:02}:{:02}:{:02}",
                n(0),
                secs / 3600,
                secs / 60 % 60,
                secs % 60
            ))
        }
        ("pandas", "_unpickle_timestamp") => {
            let v = heap.int(*args.first()?)?;
            let day = 86_400_000_000_000i64;
            let (y, m, d) = civil(v.div_euclid(day));
            let s = v.rem_euclid(day) / 1_000_000_000;
            Datum::text(format!(
                "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}",
                s / 3600,
                s / 60 % 60,
                s % 60
            ))
        }
        ("numpy", "scalar") => array::Dtype::of(heap, *args.first()?)?.show(&raw(1)?),
        ("numpy", "dtype") => Datum::text(array::Dtype::of(heap, id)?.name()),
        ("decimal", "Decimal") | ("fractions", "Fraction") | ("torch", "device") => {
            Datum::text(heap.text(*args.first()?)?)
        }
        ("pathlib", _) => {
            let all: Vec<&str> = args.iter().filter_map(|a| heap.text(*a)).collect();
            Datum::text(all.join("/").replace("//", "/"))
        }
        ("builtins" | "__builtin__", "set" | "frozenset") if list.is_empty() => {
            let own = args.first().map_or(&[][..], |a| heap.items(*a));
            if own.len() > INLINE {
                return None;
            }
            let all: Vec<String> = own.iter().map(|i| inline(heap, *i, 1).text).collect();
            Datum::text(format!("{{{}}}", all.join(", ")))
        }
        ("builtins" | "__builtin__", "bytearray") => brief(heap, *args.first()?),
        ("_codecs", "encode") => {
            let b = heap.raw(id)?;
            Datum::bytes(&b, b.len() as u64)
        }
        _ => return None,
    })
}

/// 写在一格里的样子。
fn brief(heap: &Heap, id: Id) -> Datum {
    inline(heap, id, 0)
}

fn inline(heap: &Heap, id: Id, deep: usize) -> Datum {
    let several = |v: &[Id], open: &str, close: &str| {
        if deep > 2 || v.len() > INLINE {
            return Datum::faint(format!("{open}… {}{close}", v.len()));
        }
        let all: Vec<String> = v.iter().map(|i| inline(heap, *i, deep + 1).text).collect();
        Datum::text(format!("{open}{}{close}", all.join(", ")))
    };
    match heap.get(id) {
        Node::None => Datum::faint("None"),
        Node::Bool(b) => Datum::yes(*b),
        Node::Int(v) => Datum::int(*v),
        Node::Big(s) => {
            let hex: String = heap
                .bytes(s)
                .iter()
                .rev()
                .map(|b| format!("{b:02x}"))
                .collect();
            Datum::text(format!("0x{}", hex.trim_start_matches('0')))
        }
        Node::Float(v) => Datum::real(*v),
        Node::Text(s) => Datum::text(s.clone()),
        Node::Bytes(s) => Datum::bytes(heap.bytes(s), s.len() as u64),
        Node::List(v) => several(v, "[", "]"),
        Node::Tuple(v) => several(v, "(", ")"),
        Node::Set(v) => several(v, "{", "}"),
        Node::Dict(p) => match p.is_empty() {
            true => Datum::text("{}"),
            false => Datum::faint(format!("{{… {}}}", p.len())),
        },
        Node::Name(n) => Datum::text(n.clone()),
        Node::Away(_) => Datum::faint("…"),
        Node::Made { args, .. } => value(heap, id).unwrap_or_else(|| {
            let own = heap.items(*args);
            let all: Vec<Id> = (own.iter().copied())
                .filter(|a| !matches!(heap.get(*a), Node::Name(_)))
                .collect();
            let mut d = several(&all, "(", ")");
            d.text = format!("{}{}", class(heap, id), d.text);
            d.kind = super::Kind::Faint;
            d
        }),
    }
}

/// PyTorch 的张量：数据另外存着，这里写着类型和形状。
fn tensor(heap: &Heap, id: Id, deep: usize) -> Option<Tensor> {
    let Node::Made { what, args, .. } = heap.get(id) else {
        return None;
    };
    let name = heap.name(*what);
    if !name.starts_with("torch.") || deep > 4 {
        return None;
    }
    let args = heap.items(*args);
    let call = name.rsplit('.').next().unwrap_or("");
    match call {
        "_rebuild_parameter" | "_rebuild_parameter_with_state" => {
            tensor(heap, *args.first()?, deep + 1)
        }
        "_rebuild_tensor" | "_rebuild_tensor_v2" | "_rebuild_tensor_v3" | "_rebuild_qtensor" => {
            let dims: Vec<u64> = heap
                .items(*args.get(2)?)
                .iter()
                .map(|d| u64::try_from(heap.int(*d)?).ok())
                .collect::<Option<_>>()?;
            let Node::Away(at) = heap.get(*args.first()?) else {
                return None;
            };
            let store = heap.items(*at).get(1).map_or("", |s| heap.name(*s));
            let (mut kind, mut each) = stored(store.rsplit('.').next().unwrap_or(""));
            if call == "_rebuild_tensor_v3"
                && let Some(d) = args.get(6)
            {
                (kind, each) = typed(heap.name(*d).rsplit('.').next().unwrap_or(""));
            }
            let n = dims.iter().fold(1u64, |a, b| a.saturating_mul(*b));
            Some(Tensor {
                name: String::new(),
                kind: kind.to_owned(),
                size: (each > 0).then(|| n.saturating_mul(each)),
                dims,
            })
        }
        _ => None,
    }
}

fn stored(name: &str) -> (&str, u64) {
    typed(match name.strip_suffix("Storage").unwrap_or(name) {
        "Double" => "float64",
        "Float" => "float32",
        "Half" => "float16",
        "BFloat16" => "bfloat16",
        "Long" => "int64",
        "Int" => "int32",
        "Short" => "int16",
        "Char" => "int8",
        "Byte" => "uint8",
        "Bool" => "bool",
        "ComplexFloat" => "complex64",
        "ComplexDouble" => "complex128",
        "QInt8" => "qint8",
        "QUInt8" => "quint8",
        "QInt32" => "qint32",
        n => n,
    })
}

fn typed(name: &str) -> (&str, u64) {
    let size = match name {
        "complex128" => 16,
        "float64" | "int64" | "uint64" | "complex64" => 8,
        "float32" | "int32" | "uint32" | "qint32" => 4,
        "float16" | "bfloat16" | "int16" | "uint16" => 2,
        "int8" | "uint8" | "bool" | "qint8" | "quint8" => 1,
        _ => 0,
    };
    (name, size)
}

#[cfg(test)]
mod tests;
