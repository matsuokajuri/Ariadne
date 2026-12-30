//! R 存下来的数据：一个对象的 `.rds`，和一批对象的 `.RData`、`.rda`。
//!
//! 里面什么都可以有。数据框、矩阵、向量排成表；函数、模型这些没法排成表的，只在“对象”
//! 那一张里列出是什么。

use std::collections::HashMap;
use std::io::Read;
use std::sync::Arc;

use specular_core::Source;
use specular_decode::DecodeError;

use super::study::{
    self, Held, Listed, Names, Rows, Sheets, Show, Since, Stored, Upto, Variable, number_kind,
};
use super::{Datum, Made};

/// 解开以后最多这么大。
const MOST: u64 = 2 << 30;
/// 一层套一层，最多这么多层。
const DEEP: usize = 400;
/// 最多排成多少张表；对象另外都列着。
const SHEETS: usize = 100;

/// 文件是压缩过的，先看解开以后的开头。
pub fn is_r(b: &[u8]) -> bool {
    let packed =
        b.starts_with(&[0x1F, 0x8B]) || b.starts_with(b"BZh") || b.starts_with(b"\xFD7zXZ");
    is_plain(b) || packed && unpack(b, 16).is_some_and(|h| is_plain(&h))
}

fn is_plain(b: &[u8]) -> bool {
    let named = matches!(b, [b'R', b'D', b'X' | b'A' | b'B', b'2' | b'3', b'\n', ..]);
    let one = matches!(b, [b'X' | b'B', b'\n', _, _, _, _, ..])
        && b.get(2..6)
            .is_some_and(|v| matches!(v, [0, 0, 0, 2 | 3] | [2 | 3, 0, 0, 0]));
    named || one || b.starts_with(b"A\n2\n") || b.starts_with(b"A\n3\n")
}

/// 解开；`most` 小的时候只要开头。
fn unpack(b: &[u8], most: u64) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    if b.starts_with(&[0x1F, 0x8B]) {
        let d = flate2::read::MultiGzDecoder::new(b);
        // 没下完整的，前面的也要。
        let _ = d.take(most).read_to_end(&mut out);
        return (!out.is_empty()).then_some(out);
    }
    if b.starts_with(b"BZh") || b.starts_with(b"\xFD7zXZ") {
        let mut out = specular_archive::unpacked(b, MOST).ok()?;
        out.truncate(usize::try_from(most).unwrap_or(usize::MAX));
        return Some(out);
    }
    Some(b.to_vec())
}

#[derive(Clone, Debug)]
enum What {
    Nil,
    Symbol(Arc<str>),
    /// 逻辑、整数；最小的数是缺失值。
    Ints(Vec<i32>, bool),
    Reals(Vec<f64>),
    Complex(Vec<(f64, f64)>),
    Texts(Vec<Option<Arc<str>>>),
    List(Vec<Object>),
    /// 带名字的一串。
    Pairs(Vec<(Option<Arc<str>>, Object)>),
    Raw(Vec<u8>),
    Other(&'static str),
}

#[derive(Clone, Debug)]
struct Object {
    what: What,
    attributes: Vec<(Arc<str>, Object)>,
}

impl From<What> for Object {
    fn from(what: What) -> Object {
        Object {
            what,
            attributes: Vec::new(),
        }
    }
}

impl Object {
    fn attribute(&self, name: &str) -> Option<&Object> {
        let found = self.attributes.iter().find(|(n, _)| &**n == name);
        found.map(|(_, o)| o)
    }

    fn texts(&self) -> &[Option<Arc<str>>] {
        match &self.what {
            What::Texts(t) => t,
            _ => &[],
        }
    }

    fn is(&self, class: &str) -> bool {
        let all = self.attribute("class").map_or(&[][..], Object::texts);
        all.iter().flatten().any(|c| &**c == class)
    }

    fn names(&self) -> &[Option<Arc<str>>] {
        self.attribute("names").map_or(&[], Object::texts)
    }

    fn len(&self) -> usize {
        match &self.what {
            What::Ints(v, _) => v.len(),
            What::Reals(v) => v.len(),
            What::Complex(v) => v.len(),
            What::Texts(v) => v.len(),
            What::List(v) => v.len(),
            What::Pairs(v) => v.len(),
            What::Raw(v) => v.len(),
            _ => 0,
        }
    }

    /// 一个个值排成一列的那种。
    fn is_atomic(&self) -> bool {
        matches!(
            self.what,
            What::Ints(..) | What::Reals(_) | What::Complex(_) | What::Texts(_) | What::Raw(_)
        )
    }

    /// 它是什么，R 自己的叫法。
    fn kind(&self) -> String {
        let class = self.attribute("class").map_or(&[][..], Object::texts);
        if let Some(c) = class.iter().flatten().next() {
            return c.to_string();
        }
        if self.attribute("dim").is_some() {
            return "matrix".into();
        }
        match &self.what {
            What::Nil => "NULL",
            What::Symbol(_) => "symbol",
            What::Ints(_, true) => "logical",
            What::Ints(..) => "integer",
            What::Reals(_) => "numeric",
            What::Complex(_) => "complex",
            What::Texts(_) => "character",
            What::List(_) => "list",
            What::Pairs(_) => "pairlist",
            What::Raw(_) => "raw",
            What::Other(k) => k,
        }
        .into()
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Way {
    /// 高位在前。
    Xdr,
    Little,
    Words,
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
    way: Way,
    /// 用过的名字和环境，后面只写编号。
    seen: Vec<Object>,
    /// 本地编码，第 3 版写着。
    native: Option<&'static encoding_rs::Encoding>,
}

const NA: i32 = i32::MIN;
/// R 的“缺失”是一个特别的非数，低四个字节是 1954。
const NA_LOW: u32 = 1954;

type Got<T> = std::result::Result<T, &'static str>;
const SHORT: &str = "unexpected end";

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Got<&'a [u8]> {
        let end = self.at.checked_add(n).ok_or(SHORT)?;
        let s = self.b.get(self.at..end).ok_or(SHORT)?;
        self.at = end;
        Ok(s)
    }

    /// 文本的那种：空格、换行隔开的下一个词。
    fn word(&mut self) -> Got<&'a str> {
        let space = |c: &u8| c.is_ascii_whitespace();
        while self.b.get(self.at).is_some_and(space) {
            self.at += 1;
        }
        let rest = self.b.get(self.at..).ok_or(SHORT)?;
        let n = rest.iter().position(space).unwrap_or(rest.len());
        std::str::from_utf8(self.take(n)?).map_err(|_| "text")
    }

    fn int(&mut self) -> Got<i32> {
        if self.way == Way::Words {
            let w = self.word()?;
            return if w == "NA" {
                Ok(NA)
            } else {
                w.parse().map_err(|_| "number")
            };
        }
        let b = self.take(4)?.try_into().map_err(|_| SHORT)?;
        Ok(if self.way == Way::Xdr {
            i32::from_be_bytes(b)
        } else {
            i32::from_le_bytes(b)
        })
    }

    fn real(&mut self) -> Got<f64> {
        if self.way == Way::Words {
            return match self.word()? {
                "NA" => Ok(f64::from_bits(0x7FF0_0000_0000_0000 | u64::from(NA_LOW))),
                "NaN" => Ok(f64::NAN),
                "Inf" => Ok(f64::INFINITY),
                "-Inf" => Ok(f64::NEG_INFINITY),
                w => w.parse().map_err(|_| "number"),
            };
        }
        let b = self.take(8)?.try_into().map_err(|_| SHORT)?;
        Ok(if self.way == Way::Xdr {
            f64::from_be_bytes(b)
        } else {
            f64::from_le_bytes(b)
        })
    }

    /// 写错的长度不能把内存占满：剩下的字节里放不下的就不对。
    fn length(&mut self, each: usize) -> Got<usize> {
        let n = match self.int()? {
            -1 => {
                let high = self.int()? as u32;
                let low = self.int()? as u32;
                u64::from(high) << 32 | u64::from(low)
            }
            n => u64::try_from(n).map_err(|_| "length")?,
        };
        let left = (self.b.len() - self.at) as u64;
        let each = if self.way == Way::Words { 2 } else { each };
        if n.saturating_mul(each as u64) > left {
            return Err(SHORT);
        }
        Ok(n as usize)
    }

    fn text(&mut self, n: usize, flags: u32) -> Got<Arc<str>> {
        let b: std::borrow::Cow<[u8]> = if self.way == Way::Words {
            // 换行、引号和不是 ASCII 的字节写成反斜杠开头的。
            while self.b.get(self.at).is_some_and(|c| *c == b'\n') {
                self.at += 1;
            }
            let mut out = Vec::with_capacity(n);
            while out.len() < n {
                let c = self.take(1)?[0];
                out.push(if c == b'\\' { self.escape()? } else { c });
            }
            out.into()
        } else {
            self.take(n)?.into()
        };
        if let Ok(s) = std::str::from_utf8(&b) {
            return Ok(s.into());
        }
        let latin = flags >> 12 & 4 != 0;
        let way = self.native.filter(|_| !latin);
        let way = way.unwrap_or(encoding_rs::WINDOWS_1252);
        Ok(way.decode_without_bom_handling(&b).0.into())
    }

    fn escape(&mut self) -> Got<u8> {
        Ok(match self.take(1)?[0] {
            b'n' => b'\n',
            b't' => b'\t',
            b'v' => 0x0B,
            b'b' => 0x08,
            b'r' => b'\r',
            b'f' => 0x0C,
            b'a' => 0x07,
            c @ b'0'..=b'7' => {
                let mut v = u32::from(c - b'0');
                for _ in 0..2 {
                    match self.b.get(self.at) {
                        Some(c @ b'0'..=b'7') => {
                            v = v * 8 + u32::from(c - b'0');
                            self.at += 1;
                        }
                        _ => break,
                    }
                }
                v as u8
            }
            c => c,
        })
    }

    fn string(&mut self, flags: u32) -> Got<Option<Arc<str>>> {
        match self.int()? {
            -1 => Ok(None),
            n => {
                let n = usize::try_from(n).map_err(|_| "length")?;
                self.text(n, flags).map(Some)
            }
        }
    }

    fn keep(&mut self, o: Object) -> Object {
        self.seen.push(o.clone());
        o
    }

    fn item(&mut self, deep: usize) -> Got<Object> {
        let flags = self.int()? as u32;
        self.body(flags, deep)
    }

    fn body(&mut self, flags: u32, deep: usize) -> Got<Object> {
        if deep > DEEP {
            return Err("nested too deeply");
        }
        let deep = deep + 1;
        let (attributed, tagged) = (flags & 0x200 != 0, flags & 0x400 != 0);
        let other = |k| Ok(What::Other(k).into());
        let what = match flags & 0xFF {
            0 | 254 => return Ok(What::Nil.into()),
            241 | 242 | 250 | 253 => return other("environment"),
            251 | 252 => return Ok(What::Nil.into()),
            255 => {
                let n = match flags >> 8 {
                    0 => self.int()? as u32,
                    n => n,
                };
                let found = self.seen.get((n as usize).wrapping_sub(1));
                return found.cloned().ok_or("reference");
            }
            1 => {
                let flags = self.int()? as u32;
                let s = self.string(flags)?.unwrap_or_else(|| "NA".into());
                return Ok(self.keep(What::Symbol(s).into()));
            }
            247..=249 => {
                self.int()?;
                let n = self.length(4)?;
                for _ in 0..n {
                    self.item(deep)?;
                }
                return Ok(self.keep(What::Other("environment").into()));
            }
            4 => {
                self.int()?;
                let me = self.keep(What::Other("environment").into());
                for _ in 0..4 {
                    self.item(deep)?;
                }
                return Ok(me);
            }
            k @ (2 | 3 | 5 | 6 | 17 | 239 | 240) => {
                return self.pairs(k, flags, deep);
            }
            7 | 8 => {
                let n = self.length(1)?;
                self.text(n, 0)?;
                return other("function");
            }
            9 => What::Texts(vec![self.string(flags)?]),
            k @ (10 | 13) => {
                let n = self.length(4)?;
                let v: Got<Vec<i32>> = (0..n).map(|_| self.int()).collect();
                What::Ints(v?, k == 10)
            }
            14 => {
                let n = self.length(8)?;
                let v: Got<Vec<f64>> = (0..n).map(|_| self.real()).collect();
                What::Reals(v?)
            }
            15 => {
                let n = self.length(16)?;
                let one = |_| Ok((self.real()?, self.real()?));
                What::Complex((0..n).map(one).collect::<Got<_>>()?)
            }
            16 => {
                let n = self.length(8)?;
                let mut all = Vec::with_capacity(n);
                // 重复的字只留一份。
                let mut same: HashMap<Arc<str>, Arc<str>> = HashMap::new();
                for _ in 0..n {
                    let flags = self.int()? as u32;
                    let s = self.string(flags)?;
                    all.push(s.map(|s| Arc::clone(same.entry(Arc::clone(&s)).or_insert(s))));
                }
                What::Texts(all)
            }
            19 | 20 => {
                let n = self.length(4)?;
                let v: Got<Vec<Object>> = (0..n).map(|_| self.item(deep)).collect();
                What::List(v?)
            }
            21 => {
                self.length(0)?;
                self.code(deep)?;
                What::Other("bytecode")
            }
            k @ (22 | 23) => {
                self.keep(What::Other("pointer").into());
                if k == 22 {
                    self.item(deep)?;
                    self.item(deep)?;
                }
                What::Other("pointer")
            }
            24 => {
                let n = self.length(1)?;
                What::Raw(if self.way == Way::Words {
                    let one = |_| u8::from_str_radix(self.word()?, 16).map_err(|_| "number");
                    (0..n).map(one).collect::<Got<_>>()?
                } else {
                    self.take(n)?.to_vec()
                })
            }
            25 => What::Other("S4"),
            238 => return self.short(deep),
            _ => return Err("unknown type"),
        };
        let mut o = Object::from(what);
        if attributed {
            let a = self.item(deep)?;
            o.attributes = named(a);
        }
        // 字和它的说明不带进内存。
        let _ = tagged;
        Ok(o)
    }

    /// 一环扣一环的一串；函数、调用也这样存。
    fn pairs(&mut self, kind: u32, mut flags: u32, deep: usize) -> Got<Object> {
        let mut all = Vec::new();
        let mut attributes = Vec::new();
        loop {
            let k = flags & 0xFF;
            let has = flags & 0x200 != 0 || matches!(k, 239 | 240);
            if has {
                let a = self.item(deep)?;
                if all.is_empty() {
                    attributes = named(a);
                }
            }
            let tag = if flags & 0x400 != 0 {
                match self.item(deep)?.what {
                    What::Symbol(s) => Some(s),
                    _ => None,
                }
            } else {
                None
            };
            all.push((tag, self.item(deep)?));
            flags = self.int()? as u32;
            if !matches!(flags & 0xFF, 2 | 3 | 5 | 6 | 17 | 239 | 240) {
                self.body(flags, deep)?;
                break;
            }
        }
        let what = match kind {
            3 => What::Other("function"),
            5 => What::Other("promise"),
            6 | 240 => What::Other("call"),
            _ => What::Pairs(all),
        };
        Ok(Object { what, attributes })
    }

    /// 编译过的函数：不用，但要走完它，后面的才读得对。
    fn code(&mut self, deep: usize) -> Got<()> {
        if deep > DEEP {
            return Err("nested too deeply");
        }
        self.item(deep)?;
        let n = self.length(4)?;
        for _ in 0..n {
            match self.int()? as u32 {
                21 => self.code(deep + 1)?,
                k @ (2 | 6 | 239 | 240 | 243 | 244) => self.call(k, deep + 1)?,
                _ => {
                    self.item(deep)?;
                }
            }
        }
        Ok(())
    }

    fn call(&mut self, kind: u32, deep: usize) -> Got<()> {
        if deep > DEEP {
            return Err("nested too deeply");
        }
        match kind {
            243 => {
                self.int()?;
            }
            2 | 6 | 239 | 240 | 244 => {
                let mut kind = kind;
                if kind == 244 {
                    self.int()?;
                    kind = self.int()? as u32;
                }
                if matches!(kind, 239 | 240) {
                    self.item(deep)?;
                }
                self.item(deep)?;
                for _ in 0..2 {
                    let k = self.int()? as u32;
                    self.call(k, deep + 1)?;
                }
            }
            _ => {
                self.item(deep)?;
            }
        }
        Ok(())
    }

    /// 省地方的写法：1:1000 只写头尾，字晚一点再从数字换。
    fn short(&mut self, deep: usize) -> Got<Object> {
        let info = self.item(deep)?;
        let state = self.item(deep)?;
        let attributes = named(self.item(deep)?);
        let class = match &info.what {
            What::Pairs(p) => match p.first().map(|p| &p.1.what) {
                Some(What::Symbol(s)) => Arc::clone(s),
                _ => return Err("compact form"),
            },
            _ => return Err("compact form"),
        };
        let numbers = |o: &Object| match &o.what {
            What::Reals(v) => v.clone(),
            What::Ints(v, _) => v.iter().map(|v| f64::from(*v)).collect(),
            _ => Vec::new(),
        };
        let what = match &*class {
            c @ ("compact_intseq" | "compact_realseq") => {
                let [n, first, step] = numbers(&state)[..] else {
                    return Err("compact form");
                };
                if !(0.0..=1e9).contains(&n) {
                    return Err("length");
                }
                let all = (0..n as usize).map(|i| first + step * i as f64);
                if c == "compact_intseq" {
                    What::Ints(all.map(|v| v as i32).collect(), false)
                } else {
                    What::Reals(all.collect())
                }
            }
            "deferred_string" => {
                let What::Pairs(p) = &state.what else {
                    return Err("compact form");
                };
                let from = &p.first().ok_or("compact form")?.1;
                let text = |v: Stored| match v {
                    Stored::Number(v) => Some(crate::office::format::full(v).into()),
                    _ => None,
                };
                What::Texts((0..from.len()).map(|i| text(value(from, i))).collect())
            }
            c if c.starts_with("wrap_") => {
                let inner = match state.what {
                    What::List(v) => v.into_iter().next(),
                    What::Pairs(v) => v.into_iter().next().map(|p| p.1),
                    _ => None,
                };
                inner.ok_or("compact form")?.what
            }
            _ => What::Other("ALTREP"),
        };
        Ok(Object { what, attributes })
    }
}

/// 属性：一串带名字的。
fn named(o: Object) -> Vec<(Arc<str>, Object)> {
    match o.what {
        What::Pairs(p) => p.into_iter().filter_map(|(t, o)| Some((t?, o))).collect(),
        _ => Vec::new(),
    }
}

/// 读出来的一个个对象。读到一半坏了的，前面的照给。
fn read(b: &[u8]) -> Got<(Vec<(String, Object)>, bool)> {
    let many = b.starts_with(b"RD");
    let b = if many { &b[5..] } else { b };
    let way = match b.first() {
        Some(b'X') => Way::Xdr,
        Some(b'B') => Way::Little,
        Some(b'A') => Way::Words,
        _ => return Err("header"),
    };
    let mut r = Reader {
        b,
        at: 2,
        way,
        seen: Vec::new(),
        native: None,
    };
    let version = r.int()?;
    r.int()?;
    r.int()?;
    if version == 3 {
        let n = r.length(1)?;
        let name = r.text(n, 0)?;
        r.native = encoding_rs::Encoding::for_label(name.as_bytes());
    }
    if !many {
        return Ok((vec![(String::new(), r.item(0)?)], false));
    }
    // 一批对象是一串，一个个来，坏在哪儿就到哪儿。
    let mut out = Vec::new();
    loop {
        let one = (|| {
            let flags = r.int()? as u32;
            if flags & 0xFF != 2 {
                return Ok(None);
            }
            if flags & 0x200 != 0 {
                r.item(0)?;
            }
            let name = match flags & 0x400 {
                0 => String::new(),
                _ => match r.item(0)?.what {
                    What::Symbol(s) => s.to_string(),
                    _ => String::new(),
                },
            };
            Ok(Some((name, r.item(0)?)))
        })();
        match one {
            Ok(Some(o)) => out.push(o),
            Ok(None) => return Ok((out, false)),
            Err(e) if out.is_empty() => return Err(e),
            Err(_) => return Ok((out, true)),
        }
    }
}

/// 第 `i` 个值。
fn value(o: &Object, i: usize) -> Stored {
    let number = |v: f64| {
        if !v.is_nan() {
            Stored::Number(v)
        } else if v.to_bits() as u32 == NA_LOW {
            Stored::Gone('N')
        } else {
            Stored::Told("NaN".into())
        }
    };
    match &o.what {
        What::Ints(v, logical) => match v.get(i) {
            None => Stored::Text(String::new()),
            Some(&NA) => Stored::Gone('N'),
            Some(v) if *logical => Stored::Text(if *v != 0 { "TRUE" } else { "FALSE" }.into()),
            Some(v) => Stored::Number(f64::from(*v)),
        },
        What::Reals(v) => match v.get(i) {
            // 64 位整数借小数的地方放着。
            Some(v) if o.is("integer64") => match v.to_bits() as i64 {
                i64::MIN => Stored::Gone('N'),
                n => Stored::Text(n.to_string()),
            },
            Some(v) => number(*v),
            None => Stored::Text(String::new()),
        },
        What::Complex(v) => match v.get(i) {
            Some((a, b)) if a.is_nan() || b.is_nan() => Stored::Gone('N'),
            Some((a, b)) => {
                let f = crate::office::format::full;
                let plus = if *b < 0.0 { "" } else { "+" };
                Stored::Text(format!("{}{plus}{}i", f(*a), f(*b)))
            }
            None => Stored::Text(String::new()),
        },
        What::Texts(v) => match v.get(i) {
            Some(Some(s)) => Stored::Text(s.to_string()),
            Some(None) => Stored::Gone('N'),
            None => Stored::Text(String::new()),
        },
        What::Raw(v) => Stored::Text(v.get(i).map_or_else(String::new, |v| format!("{v:02x}"))),
        // 表里套着表、一格里好几个值的。
        What::List(v) => match v.get(i) {
            Some(o) => brief(o),
            None => Stored::Text(String::new()),
        },
        _ => Stored::Told(o.kind()),
    }
}

/// 一格里放着一整个对象：短的写出来，长的只说是什么。
fn brief(o: &Object) -> Stored {
    if matches!(o.what, What::Nil) {
        return Stored::Told("NULL".into());
    }
    let n = o.len();
    if !o.is_atomic() || n > 20 {
        return Stored::Told(format!("<{} [{n}]>", o.kind()));
    }
    let (_, column) = column("", o);
    let all: Vec<String> = (0..n)
        .map(|i| {
            let v = value(o, i);
            match column.names.as_ref().and_then(|n| n.get(&v)) {
                Some(t) => t.to_owned(),
                None => study::told(v, column.show),
            }
        })
        .collect();
    Stored::Text(all.join(", "))
}

/// 一列的数据和说明。
fn column(name: &str, o: &Object) -> (Vec<Stored>, Variable) {
    let mut v = Variable {
        name: name.to_owned(),
        kind: match &o.what {
            What::Ints(_, false) | What::Reals(_) => number_kind(),
            _ => o.kind(),
        },
        ..Variable::default()
    };
    if let Some(l) = o.attribute("label").and_then(|l| l.texts().first()) {
        v.label = l.as_deref().unwrap_or("").to_owned();
    }
    let since = |per, upto| Show::Date(Since::new((1970, 1, 1), per), upto);
    if o.is("factor") {
        let levels = o.attribute("levels").map_or(&[][..], Object::texts);
        let list = levels.iter().enumerate().map(|(i, l)| {
            let l = l.as_deref().unwrap_or("NA").to_owned();
            (Stored::Number(i as f64 + 1.0), l)
        });
        v.names = Some(Arc::new(Names::new(list.collect())));
        v.kind = "factor".into();
    } else if o.is("Date") {
        v.show = since(1.0, Upto::Day);
        v.kind = "Date".into();
    } else if o.is("POSIXct") {
        v.show = since(86_400.0, Upto::Second);
        let zone = o.attribute("tzone").and_then(|z| z.texts().first());
        let zone = zone.and_then(|z| z.as_deref()).filter(|z| !z.is_empty());
        v.kind = "POSIXct".into();
        // 存着的都是世界时，照它写。
        v.form = match zone {
            Some(z) if z != "UTC" && z != "GMT" => format!("UTC ({z})"),
            _ => "UTC".into(),
        };
    } else if o.is("difftime") || o.is("hms") {
        let unit = o.attribute("units").and_then(|z| z.texts().first());
        v.form = unit.and_then(|u| u.as_deref()).unwrap_or("").to_owned();
        if o.is("hms") {
            v.show = Show::Time(1.0);
        }
    } else if let Some(labels) = o.attribute("labels").filter(|l| !l.names().is_empty()) {
        let list = (0..labels.len()).map(|i| {
            let t = labels.names().get(i).cloned().flatten();
            (value(labels, i), t.as_deref().unwrap_or("").to_owned())
        });
        v.names = Some(Arc::new(Names::new(list.collect())));
    }
    ((0..o.len()).map(|i| value(o, i)).collect(), v)
}

/// 行名：没起名字的只记着有几行。
fn row_names(o: &Object) -> (Vec<Stored>, usize) {
    match o.attribute("row.names").map(|r| (&r.what, r)) {
        Some((What::Texts(t), r)) => ((0..t.len()).map(|i| value(r, i)).collect(), t.len()),
        Some((What::Ints(v, _), _)) => match v[..] {
            [NA, n] => (Vec::new(), n.unsigned_abs() as usize),
            _ => (Vec::new(), v.len()),
        },
        _ => (Vec::new(), 0),
    }
}

fn own_name() -> String {
    t!("名称").to_owned()
}

/// 数据框、矩阵、向量排成表。
fn table(o: &Object) -> Option<(Vec<Variable>, Held)> {
    let named = |i: usize, all: &[Option<Arc<str>>]| {
        let n = all.get(i).cloned().flatten();
        n.map_or_else(|| format!("V{}", i + 1), |n| n.to_string())
    };
    let plain = |name: String| Variable {
        name,
        kind: "character".into(),
        ..Variable::default()
    };
    let (mut columns, mut held) = (Vec::new(), Vec::new());
    if let (What::List(all), true) = (&o.what, o.is("data.frame")) {
        let (names, _) = row_names(o);
        if !names.is_empty() {
            columns.push(plain(own_name()));
            held.push(names);
        }
        for (i, c) in all.iter().enumerate() {
            let name = named(i, o.names());
            // 一列里又是一张表的，拆成几列。
            if let Some((more, data)) = nested(c) {
                for (mut v, d) in more.into_iter().zip(data.columns) {
                    v.name = format!("{name}.{}", v.name);
                    columns.push(v);
                    held.push(d);
                }
                continue;
            }
            let (d, v) = column(&name, c);
            columns.push(v);
            held.push(d);
        }
        return (!columns.is_empty()).then_some((columns, Held { columns: held }));
    }
    if !o.is_atomic() || o.len() == 0 {
        return None;
    }
    let dim = o.attribute("dim").map(|d| match &d.what {
        What::Ints(v, _) => v.clone(),
        _ => Vec::new(),
    });
    if let Some([rows, rest @ ..]) = dim.as_deref()
        && let Ok(rows @ 1..) = usize::try_from(*rows)
        && !rest.is_empty()
        && o.len().is_multiple_of(rows)
    {
        let names = o.attribute("dimnames");
        let side = |i: usize| match names.map(|n| &n.what) {
            Some(What::List(v)) => v.get(i).map_or(&[][..], Object::texts),
            _ => &[],
        };
        if !side(0).is_empty() {
            columns.push(plain(own_name()));
            held.push(
                side(0)
                    .iter()
                    .map(|s| Stored::Text(s.as_deref().unwrap_or("NA").into()))
                    .collect(),
            );
        }
        let (all, shape) = column("", o);
        let mut all = all.into_iter();
        for i in 0..o.len() / rows {
            // 三维以上的，列名写成 `[,2,3]`。
            let name = if rest.len() == 1 {
                named(i, side(1))
            } else {
                let mut n = i;
                let at = rest.iter().map(|d| {
                    let d = (*d).max(1) as usize;
                    let k = n % d + 1;
                    n /= d;
                    k.to_string()
                });
                format!("[,{}]", at.collect::<Vec<_>>().join(","))
            };
            columns.push(Variable {
                name,
                ..shape.clone()
            });
            held.push(all.by_ref().take(rows).collect());
        }
        return Some((columns, Held { columns: held }));
    }
    if !o.names().is_empty() {
        columns.push(plain(own_name()));
        let all = o.names().iter();
        held.push(
            all.map(|s| Stored::Text(s.as_deref().unwrap_or("NA").into()))
                .collect(),
        );
    }
    let (d, v) = column(t!("值"), o);
    columns.push(v);
    held.push(d);
    Some((columns, Held { columns: held }))
}

/// 数据框的一列本身又是数据框、矩阵。
fn nested(o: &Object) -> Option<(Vec<Variable>, Held)> {
    (o.is("data.frame") || o.attribute("dim").is_some())
        .then(|| table(o))
        .flatten()
}

/// 有多大：`150 × 5`。
fn size(o: &Object) -> String {
    if let (What::List(c), true) = (&o.what, o.is("data.frame")) {
        let rows = match row_names(o).1 {
            0 => c.first().map_or(0, Object::len),
            n => n,
        };
        return format!("{rows} × {}", c.len());
    }
    match o.attribute("dim").map(|d| &d.what) {
        Some(What::Ints(v, _)) => {
            (v.iter().map(ToString::to_string).collect::<Vec<_>>()).join(" × ")
        }
        _ if o.is_atomic() || matches!(o.what, What::List(_) | What::Pairs(_)) => {
            o.len().to_string()
        }
        _ => String::new(),
    }
}

struct Out {
    listed: Vec<Vec<Datum>>,
    sheets: Vec<(String, Vec<Variable>, Held)>,
    skipped: usize,
}

impl Out {
    fn add(&mut self, name: &str, o: &Object, deep: usize) {
        if deep > 6 || self.listed.len() > 20_000 {
            return;
        }
        self.listed.push(vec![
            Datum::text(name),
            Datum::text(o.kind()),
            Datum::text(size(o)),
        ]);
        if let Some((v, h)) = table(o) {
            // 列表里的一两个数，不单独占一张。
            if deep > 0 && o.is_atomic() && o.len() < 20 && o.attribute("dim").is_none() {
                if let (Some(l), Stored::Text(t)) = (self.listed.last_mut(), brief(o)) {
                    l[2] = Datum::text(t);
                }
            } else if self.sheets.len() < SHEETS {
                self.sheets.push((name.to_owned(), v, h));
            } else {
                self.skipped += 1;
            }
            return;
        }
        let inner = |i: usize, n: Option<&Arc<str>>| match n.filter(|n| !n.is_empty()) {
            Some(n) if name.is_empty() => n.to_string(),
            Some(n) => format!("{name}${n}"),
            None => format!("{name}[[{}]]", i + 1),
        };
        match &o.what {
            What::List(all) => {
                for (i, c) in all.iter().enumerate() {
                    let n = o.names().get(i).and_then(Option::as_ref);
                    self.add(&inner(i, n), c, deep + 1);
                }
            }
            What::Pairs(all) => {
                for (i, (n, c)) in all.iter().enumerate() {
                    self.add(&inner(i, n.as_ref()), c, deep + 1);
                }
            }
            _ => {}
        }
    }
}

pub fn open(source: &Arc<Source>, stem: String) -> Made {
    let bad = |e: &str| DecodeError::Malformed(format!("R data: {e}"));
    let b = unpack(source.bytes(), MOST).ok_or_else(|| bad("compression"))?;
    let (objects, cut) = read(&b).map_err(bad)?;
    drop(b);
    let alone = objects.len() == 1;
    let mut out = Out {
        listed: Vec::new(),
        sheets: Vec::new(),
        skipped: 0,
    };
    for (n, o) in &objects {
        let name = if n.is_empty() { &stem } else { n };
        out.add(name, o, 0);
    }
    if out.listed.is_empty() {
        return Err(crate::told(t!("文件为空")));
    }
    drop(objects);
    let mut sheets: Sheets = Vec::new();
    let mut what = tf!("R 数据，{n} 个对象", n = out.listed.len());
    if alone && out.sheets.len() == 1 && out.listed.len() == 1 {
        let (name, v, h) = out.sheets.remove(0);
        what = super::extent("R", h.count(), v.len());
        sheets = study::sheets(name, Arc::new(h), v);
    } else {
        sheets.push((
            t!("对象").into(),
            Box::new(Listed {
                heads: [t!("名称"), t!("类型"), t!("大小")].map(Into::into).into(),
                rows: out.listed,
            }),
        ));
        for (name, v, h) in out.sheets {
            let list = study::sheets(name, Arc::new(h), v);
            // 只要数据那一张，变量的说明有一百张也没人看。
            sheets.extend(list.into_iter().take(1));
        }
    }
    let mut torn = Vec::new();
    if cut {
        torn.push(crate::ended().to_owned());
    }
    if out.skipped > 0 {
        torn.push(tf!("{n} 个对象未显示为表格", n = out.skipped));
    }
    Ok((what, sheets, torn))
}
