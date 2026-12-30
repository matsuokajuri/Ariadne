//! NumPy 的数组：类型、形状和一个个值。

use super::machine::{Heap, Id, Node, Span};
use crate::office::civil;
use crate::office::records::Datum;

/// 一种元素：`<f8` 是低位在前、八个字节的浮点数。
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Dtype {
    pub kind: char,
    pub size: usize,
    pub big: bool,
    /// 时间的单位：几个什么。
    unit: (i64, String),
    /// 一格里有好几个字段的。
    pub fields: Vec<(String, Dtype, usize)>,
}

impl Dtype {
    pub fn of(heap: &Heap, id: Id) -> Option<Dtype> {
        let Node::Made {
            what, args, state, ..
        } = heap.get(id)
        else {
            // `numpy.float64` 这样直接写类型的。
            return Dtype::named(heap.name(id).rsplit('.').next()?);
        };
        if !heap.name(*what).ends_with(".dtype") {
            return None;
        }
        let first = *heap.items(*args).first()?;
        let mut own = Dtype::named(heap.text(first)?)?;
        let state: &[Id] = state.map_or(&[], |s| heap.items(s));
        if let Some(order) = state.get(1).and_then(|o| heap.text(*o)) {
            own.big = order == ">";
        }
        if let (Some(names), Some(fields)) = (state.get(3), state.get(4)) {
            for n in heap.items(*names) {
                let name = heap.text(*n)?;
                let at = heap.items(heap.at(*fields, name)?);
                let inner = Dtype::of(heap, *at.first()?)?;
                let from = usize::try_from(heap.int(*at.get(1)?)?).ok()?;
                own.fields.push((name.to_owned(), inner, from));
            }
        }
        if own.kind == 'V'
            && let Some(size) = state.get(5).and_then(|v| heap.int(*v))
        {
            own.size = usize::try_from(size).unwrap_or(own.size);
        }
        // 时间的单位写在最后：`({}, (b'ns', 1, 1, 1))`。
        if matches!(own.kind, 'M' | 'm')
            && let Some(last) = state.get(8).and_then(|m| heap.items(*m).last())
        {
            let unit = heap.items(*last);
            let name = unit.first().and_then(|u| heap.raw(*u));
            let name = String::from_utf8_lossy(&name.unwrap_or_default()).into_owned();
            let n = unit.get(1).and_then(|n| heap.int(*n)).unwrap_or(1);
            own.unit = (n, name);
        }
        Some(own)
    }

    fn named(s: &str) -> Option<Dtype> {
        let long = match s {
            "float64" | "double" | "float" => "f8",
            "float32" => "f4",
            "float16" => "f2",
            "int64" | "int" | "longlong" => "i8",
            "int32" => "i4",
            "int16" => "i2",
            "int8" => "i1",
            "uint64" => "u8",
            "uint32" => "u4",
            "uint16" => "u2",
            "uint8" => "u1",
            "bool" | "bool_" => "b1",
            "complex128" => "c16",
            "complex64" => "c8",
            "object" | "object_" => "O8",
            "str" | "str_" => "U0",
            s => s,
        };
        let big = long.starts_with('>');
        let s = long.trim_start_matches(['<', '>', '=', '|']);
        let kind = s.chars().next()?;
        if !"fiubcOSUMmVa?".contains(kind) {
            return None;
        }
        let digits: String = s[1..].chars().take_while(char::is_ascii_digit).collect();
        let n: usize = digits.parse().unwrap_or(1);
        let mut unit = (1, String::new());
        if let Some(u) = s.split_once('[').and_then(|u| u.1.strip_suffix(']')) {
            let at = u.find(|c: char| !c.is_ascii_digit()).unwrap_or(0);
            unit = (u[..at].parse().unwrap_or(1), u[at..].to_owned());
        }
        Some(Dtype {
            kind: match kind {
                'a' => 'S',
                '?' => 'b',
                k => k,
            },
            size: if kind == 'U' { n * 4 } else { n },
            big,
            unit,
            fields: Vec::new(),
        })
    }

    pub fn name(&self) -> String {
        let bits = self.size * 8;
        match self.kind {
            'f' => format!("float{bits}"),
            'i' => format!("int{bits}"),
            'u' => format!("uint{bits}"),
            'c' => format!("complex{bits}"),
            'b' => "bool".into(),
            'O' => "object".into(),
            'U' => "str".into(),
            'S' => "bytes".into(),
            'M' => format!("datetime64[{}]", self.unit.1),
            'm' => format!("timedelta64[{}]", self.unit.1),
            _ => "void".into(),
        }
    }

    pub fn show(&self, b: &[u8]) -> Datum {
        let Some(b) = b.get(..self.size) else {
            return Datum::faint("?");
        };
        let whole = |b: &[u8]| {
            let mut v = [0u8; 8];
            let n = b.len().min(8);
            v[..n].copy_from_slice(&b[..n]);
            if self.big {
                v[..n].reverse();
            }
            u64::from_le_bytes(v)
        };
        let signed = |b: &[u8]| {
            let shift = 64 - 8 * b.len().clamp(1, 8) as u32;
            ((whole(b) << shift) as i64) >> shift
        };
        let real = |b: &[u8]| match b.len() {
            8 => Some(f64::from_bits(whole(b))),
            4 => Some(f64::from(f32::from_bits(whole(b) as u32))),
            2 => Some(half(whole(b) as u16)),
            _ => None,
        };
        // 单精度的照单精度的位数写，不带出一串零头。
        let shown = |b: &[u8]| match b.len() {
            4 => Datum {
                text: format!("{:?}", f32::from_bits(whole(b) as u32)),
                kind: crate::office::records::Kind::Number(real(b).unwrap_or(0.0)),
            },
            _ => real(b).map_or_else(|| Datum::faint("?"), Datum::real),
        };
        if !self.fields.is_empty() {
            let all: Vec<String> = self
                .fields
                .iter()
                .map(|(n, d, at)| format!("{n}: {}", d.show(b.get(*at..).unwrap_or(&[])).text))
                .collect();
            return Datum::text(all.join(", "));
        }
        match self.kind {
            'f' => shown(b),
            'i' => Datum::int(signed(b)),
            'u' => Datum::int(whole(b)),
            'b' => Datum::yes(b[0] != 0),
            'c' => {
                let (re, im) = b.split_at(b.len() / 2);
                let im = shown(im).text;
                let sign = if im.starts_with('-') { "" } else { "+" };
                Datum::text(format!("{}{sign}{im}j", shown(re).text))
            }
            'U' => {
                let all = b.as_chunks::<4>().0.iter().map(|c| whole(c) as u32);
                let all = all.take_while(|c| *c != 0).filter_map(char::from_u32);
                Datum::text(all.collect::<String>())
            }
            'S' => {
                let end = b.iter().rposition(|c| *c != 0).map_or(0, |i| i + 1);
                Datum::text(String::from_utf8_lossy(&b[..end]).into_owned())
            }
            'M' => moment(signed(b), &self.unit),
            'm' => {
                let v = signed(b);
                match v {
                    i64::MIN => Datum::null(),
                    _ => Datum::text(format!("{} {}", v.saturating_mul(self.unit.0), self.unit.1)),
                }
            }
            _ => Datum::bytes(b, b.len() as u64),
        }
    }
}

fn half(v: u16) -> f64 {
    let sign = if v & 0x8000 != 0 { -1.0 } else { 1.0 };
    let (e, m) = (i32::from(v >> 10 & 31), f64::from(v & 1023));
    sign * match e {
        0 => m * 2f64.powi(-24),
        31 if m == 0.0 => f64::INFINITY,
        31 => f64::NAN,
        _ => (1.0 + m / 1024.0) * 2f64.powi(e - 15),
    }
}

fn moment(v: i64, unit: &(i64, String)) -> Datum {
    if v == i64::MIN {
        return Datum::null();
    }
    let v = i128::from(v) * i128::from(unit.0);
    // 一天有几个这样的单位。
    let day: i128 = match &*unit.1 {
        "ns" => 86_400_000_000_000,
        "us" => 86_400_000_000,
        "ms" => 86_400_000,
        "s" => 86_400,
        "m" => 1440,
        "h" => 24,
        "D" => 1,
        "W" => {
            let (y, m, d) = civil((v * 7) as i64);
            return Datum::text(format!("{y:04}-{m:02}-{d:02}"));
        }
        "M" => {
            let y = 1970 + v.div_euclid(12);
            return Datum::text(format!("{y:04}-{:02}", v.rem_euclid(12) + 1));
        }
        "Y" => return Datum::text(format!("{:04}", 1970 + v)),
        _ => return Datum::int(v),
    };
    let (days, left) = (v.div_euclid(day), v.rem_euclid(day));
    let Ok(days) = i64::try_from(days) else {
        return Datum::int(v);
    };
    let (y, m, d) = civil(days);
    let mut out = format!("{y:04}-{m:02}-{d:02}");
    if left > 0 {
        let nano = left * (86_400_000_000_000 / day);
        let secs = nano / 1_000_000_000;
        out += &format!(" {:02}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60);
        let rest = nano % 1_000_000_000;
        if rest > 0 {
            out += format!(".{rest:09}").trim_end_matches('0');
        }
    }
    Datum::text(out)
}

pub(super) enum Data {
    Raw(Span),
    /// 换过写法的字节。
    Own(Vec<u8>),
    /// 装着 Python 自己的东西。
    Some(Vec<Id>),
}

pub(super) struct Array {
    pub dtype: Dtype,
    pub dims: Vec<usize>,
    /// 一列列存的。
    pub fortran: bool,
    pub data: Data,
}

impl Array {
    /// `id` 是不是一个 NumPy 数组。
    pub fn of(heap: &Heap, id: Id) -> Option<Array> {
        let Node::Made {
            what,
            args,
            state,
            list,
            ..
        } = heap.get(id)
        else {
            return None;
        };
        let name = heap.name(*what);
        let dims = |id: Id| -> Option<Vec<usize>> {
            let own = heap.items(id).iter();
            own.map(|d| usize::try_from(heap.int(*d)?).ok()).collect()
        };
        let data = |id: Id| match heap.get(id) {
            Node::Bytes(s) => Some(Data::Raw(s.clone())),
            Node::List(v) => Some(Data::Some(v.clone())),
            _ => heap.raw(id).map(|b| Data::Own(b.into_owned())),
        };
        let own = if name.ends_with("._reconstruct") {
            let s = heap.items((*state)?);
            let s = if s.len() == 5 { &s[1..] } else { s };
            let [shape, dtype, order, raw] = s else {
                return None;
            };
            Array {
                dtype: Dtype::of(heap, *dtype)?,
                dims: dims(*shape)?,
                fortran: heap.int(*order) == Some(1),
                data: data(*raw)?,
            }
        } else if name.ends_with("._frombuffer") {
            let [raw, dtype, shape, order, ..] = heap.items(*args) else {
                return None;
            };
            Array {
                dtype: Dtype::of(heap, *dtype)?,
                dims: dims(*shape)?,
                fortran: heap.text(*order) == Some("F"),
                data: data(*raw)?,
            }
        } else if name.ends_with("NumpyArrayWrapper") {
            let s = (*state)?;
            let own = *list.first()?;
            // 装着 Python 对象的，写在后面的是又一份数组。
            if let Some(inner) = Array::of(heap, own) {
                return Some(inner);
            }
            Array {
                dtype: Dtype::of(heap, heap.at(s, "dtype")?)?,
                dims: dims(heap.at(s, "shape")?)?,
                fortran: heap.at(s, "order").and_then(|o| heap.text(o)) == Some("F"),
                data: data(own)?,
            }
        } else {
            return None;
        };
        let count = own.dims.iter().try_fold(1usize, |a, b| a.checked_mul(*b))?;
        let there = match &own.data {
            Data::Raw(s) => s.len() / own.dtype.size.max(1),
            Data::Own(b) => b.len() / own.dtype.size.max(1),
            Data::Some(v) => v.len(),
        };
        (there >= count).then_some(own)
    }

    pub fn len(&self) -> usize {
        self.dims.iter().product()
    }

    pub fn size(&self) -> u64 {
        (self.len() as u64).saturating_mul(self.dtype.size as u64)
    }

    /// 存着的第 `i` 个。
    pub fn show(&self, heap: &Heap, i: usize) -> Datum {
        match &self.data {
            Data::Raw(s) => {
                let from = s.start + i * self.dtype.size;
                let b = heap.base.bytes();
                let to = s.end.min(b.len());
                self.dtype.show(b.get(from..to).unwrap_or(&[]))
            }
            Data::Own(b) => self.dtype.show(b.get(i * self.dtype.size..).unwrap_or(&[])),
            Data::Some(v) => v
                .get(i)
                .map_or_else(Datum::default, |id| super::brief(heap, *id)),
        }
    }

    pub fn whole(&self, i: usize, heap: &Heap) -> Option<i64> {
        match self.show(heap, i).kind {
            crate::office::records::Kind::Number(v) => Some(v as i64),
            _ => None,
        }
    }
}
