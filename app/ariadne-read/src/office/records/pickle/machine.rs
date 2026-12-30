//! Python 的 pickle：照着指令把数据搭出来。要调用的函数、要建的对象只记下名字和参数，
//! 一概不执行。

use std::borrow::Cow;
use std::sync::Arc;

use specular_core::Source;

/// 最多搭出多少个东西；写坏了的、存心使坏的停在这里。
const MOST: usize = 6_000_000;

pub(super) type Id = u32;
/// 字节在文件里的哪一段。
pub(super) type Span = std::ops::Range<usize>;

/// 搭出来的一个东西。
#[derive(Debug)]
pub(super) enum Node {
    None,
    Bool(bool),
    Int(i64),
    /// 八个字节放不下的整数，低位在前。
    Big(Span),
    Float(f64),
    Text(String),
    Bytes(Span),
    List(Vec<Id>),
    Tuple(Vec<Id>),
    Set(Vec<Id>),
    Dict(Vec<(Id, Id)>),
    /// 哪个模块里的什么。
    Name(String),
    /// 照名字和参数建的对象，后来又补上的状态、放进去的东西。
    Made {
        what: Id,
        args: Id,
        state: Option<Id>,
        list: Vec<Id>,
        pairs: Vec<(Id, Id)>,
    },
    /// 存在别处的数据，写着去哪儿找。
    Away(Id),
}

/// 装着字节的那份文件，或者从里面解出来的一份。
pub(super) enum Base {
    File(Arc<Source>),
    Own(Vec<u8>),
}

impl Base {
    pub fn bytes(&self) -> &[u8] {
        match self {
            Base::File(s) => s.bytes(),
            Base::Own(b) => b,
        }
    }
}

pub(super) struct Heap {
    pub base: Base,
    pub all: Vec<Node>,
    /// 东西太多，没有搭完。
    pub full: bool,
}

impl Heap {
    pub fn new(base: Base) -> Heap {
        Heap {
            base,
            all: Vec::new(),
            full: false,
        }
    }

    pub fn get(&self, i: Id) -> &Node {
        &self.all[i as usize]
    }

    pub fn bytes(&self, s: &Span) -> &[u8] {
        self.base.bytes().get(s.clone()).unwrap_or(&[])
    }

    fn put(&mut self, n: Node) -> Option<Id> {
        let id = self.all.len();
        if id >= MOST {
            self.full = true;
            return None;
        }
        self.all.push(n);
        Some(id as Id)
    }

    pub fn name(&self, i: Id) -> &str {
        match self.get(i) {
            Node::Name(n) => n,
            _ => "",
        }
    }

    /// 元组、列表里的几个。
    pub fn items(&self, i: Id) -> &[Id] {
        match self.get(i) {
            Node::List(v) | Node::Tuple(v) | Node::Set(v) => v,
            _ => &[],
        }
    }

    /// 一串字节。第三版以前的写法把它们当文字存，一个字一个字节。
    pub fn raw(&self, i: Id) -> Option<Cow<'_, [u8]>> {
        match self.get(i) {
            Node::Bytes(s) => Some(Cow::Borrowed(self.bytes(s))),
            Node::Text(t) => Some(Cow::Borrowed(t.as_bytes())),
            Node::Made { what, args, .. } if self.name(*what) == "_codecs.encode" => {
                let Node::Text(t) = self.get(*self.items(*args).first()?) else {
                    return None;
                };
                Some(Cow::Owned(t.chars().map(|c| c as u32 as u8).collect()))
            }
            _ => None,
        }
    }

    pub fn int(&self, i: Id) -> Option<i64> {
        match self.get(i) {
            Node::Int(v) => Some(*v),
            Node::Bool(b) => Some(i64::from(*b)),
            _ => None,
        }
    }

    pub fn text(&self, i: Id) -> Option<&str> {
        match self.get(i) {
            Node::Text(s) => Some(s),
            Node::Bytes(b) => std::str::from_utf8(self.bytes(b)).ok(),
            _ => None,
        }
    }

    /// 字典里名叫 `key` 的一项。
    pub fn at(&self, i: Id, key: &str) -> Option<Id> {
        let pairs = match self.get(i) {
            Node::Dict(p) | Node::Made { pairs: p, .. } => p,
            _ => return None,
        };
        let own = pairs.iter().find(|p| self.text(p.0) == Some(key))?;
        Some(own.1)
    }
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let s = self.b.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(s)
    }

    fn span(&mut self, n: usize) -> Option<Span> {
        let from = self.at;
        self.take(n)?;
        Some(from..self.at)
    }

    fn byte(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }

    fn u16(&mut self) -> Option<usize> {
        Some(usize::from(u16::from_le_bytes(
            self.take(2)?.try_into().ok()?,
        )))
    }

    fn u32(&mut self) -> Option<usize> {
        usize::try_from(u32::from_le_bytes(self.take(4)?.try_into().ok()?)).ok()
    }

    fn u64(&mut self) -> Option<usize> {
        usize::try_from(u64::from_le_bytes(self.take(8)?.try_into().ok()?)).ok()
    }

    fn line(&mut self) -> Option<&'a str> {
        let end = memchr::memchr(b'\n', self.b.get(self.at..)?)?;
        let s = self.take(end + 1)?;
        std::str::from_utf8(&s[..end])
            .ok()
            .map(|s| s.trim_end_matches('\r'))
    }
}

/// 第二版 Python 的字符串不分文字和字节。
fn old(b: &[u8], at: Span) -> Node {
    match std::str::from_utf8(b) {
        Ok(s) if !s.contains('\0') => Node::Text(s.to_owned()),
        _ => Node::Bytes(at),
    }
}

/// `'a\n\x41\u4e2d'`：引号里的转义。
fn unescaped(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut c = s.chars();
    while let Some(ch) = c.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match c.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('x') => out.extend(code_of(&mut c, 2)),
            Some('u') => out.extend(code_of(&mut c, 4)),
            Some('U') => out.extend(code_of(&mut c, 8)),
            Some(o) => out.push(o),
            None => {}
        }
    }
    out
}

fn long(b: &[u8], at: Span) -> Node {
    if b.len() > 8 {
        return Node::Big(at);
    }
    let below = b.last().is_some_and(|l| l & 0x80 != 0);
    let mut own = [if below { 0xFF } else { 0 }; 8];
    own[..b.len()].copy_from_slice(b);
    Node::Int(i64::from_le_bytes(own))
}

/// 从 `at` 起的一份数据：最后剩下的那个东西，和读到了哪里。
pub(super) fn run(heap: &mut Heap, at: usize) -> Option<(Id, usize)> {
    // 搭的时候要改 `heap`，字节先拿出来，读完放回去。
    let base = std::mem::replace(&mut heap.base, Base::Own(Vec::new()));
    let made = steps(heap, base.bytes(), at, 0);
    heap.base = base;
    made
}

fn steps(heap: &mut Heap, b: &[u8], at: usize, deep: usize) -> Option<(Id, usize)> {
    let mut r = Reader { b, at };
    let mut stack: Vec<Id> = Vec::new();
    let mut marks: Vec<usize> = Vec::new();
    let mut memo: std::collections::HashMap<usize, Id> = std::collections::HashMap::new();
    loop {
        let op = r.byte()?;
        // 记号以后放进来的几个。
        macro_rules! since {
            () => {{
                let from = marks.pop()?;
                if from > stack.len() {
                    return None;
                }
                stack.split_off(from)
            }};
        }
        let made = match op {
            b'.' => return Some((stack.pop()?, r.at)),
            b'(' => {
                marks.push(stack.len());
                continue;
            }
            b'0' => {
                if marks.last() == Some(&stack.len()) {
                    marks.pop();
                } else {
                    stack.pop()?;
                }
                continue;
            }
            b'1' => {
                let from = marks.pop()?;
                stack.truncate(from);
                continue;
            }
            b'2' => {
                stack.push(*stack.last()?);
                continue;
            }
            b'F' => Node::Float(r.line()?.trim().parse().ok()?),
            b'I' => match r.line()?.trim() {
                "00" => Node::Bool(false),
                "01" => Node::Bool(true),
                s => Node::Int(s.parse().ok()?),
            },
            b'L' => {
                let s = r.line()?.trim().trim_end_matches('L');
                match s.parse() {
                    Ok(v) => Node::Int(v),
                    Err(_) => Node::Text(s.to_owned()),
                }
            }
            b'J' => Node::Int(i64::from(i32::from_le_bytes(r.take(4)?.try_into().ok()?))),
            b'K' => Node::Int(i64::from(r.byte()?)),
            b'M' => Node::Int(r.u16()? as i64),
            b'N' => Node::None,
            b'G' => Node::Float(f64::from_be_bytes(r.take(8)?.try_into().ok()?)),
            0x88 => Node::Bool(true),
            0x89 => Node::Bool(false),
            0x8a => {
                let n = usize::from(r.byte()?);
                let at = r.span(n)?;
                long(&b[at.clone()], at)
            }
            0x8b => {
                let n = r.u32()?;
                let at = r.span(n)?;
                long(&b[at.clone()], at)
            }
            b'S' => {
                let s = r.line()?.trim();
                let inner = s.get(1..s.len().checked_sub(1)?)?;
                Node::Text(unescaped(inner))
            }
            b'T' => {
                let n = r.u32()?;
                let at = r.span(n)?;
                old(&b[at.clone()], at)
            }
            b'U' => {
                let n = usize::from(r.byte()?);
                let at = r.span(n)?;
                old(&b[at.clone()], at)
            }
            b'V' => Node::Text(unescaped(r.line()?)),
            b'X' | 0x8c | 0x8d => {
                let n = match op {
                    b'X' => r.u32()?,
                    0x8c => usize::from(r.byte()?),
                    _ => r.u64()?,
                };
                Node::Text(String::from_utf8_lossy(r.take(n)?).into_owned())
            }
            b'B' | b'C' | 0x8e | 0x96 => {
                let n = match op {
                    b'B' => r.u32()?,
                    b'C' => usize::from(r.byte()?),
                    _ => r.u64()?,
                };
                Node::Bytes(r.span(n)?)
            }
            // 数据在文件外面的，不会出现在单独一份文件里。
            0x97 => Node::Bytes(0..0),
            0x98 => continue,
            b'P' => {
                let id = heap.put(Node::Text(r.line()?.to_owned()))?;
                Node::Away(id)
            }
            b'Q' => Node::Away(stack.pop()?),
            b']' => Node::List(Vec::new()),
            b')' => Node::Tuple(Vec::new()),
            b'}' => Node::Dict(Vec::new()),
            0x8f => Node::Set(Vec::new()),
            b'l' => Node::List(since!()),
            b't' => Node::Tuple(since!()),
            0x91 => Node::Set(since!()),
            0x85..=0x87 => {
                let from = stack.len().checked_sub(usize::from(op - 0x84))?;
                Node::Tuple(stack.split_off(from))
            }
            b'd' => Node::Dict(pairs(since!())),
            b'a' => {
                let v = stack.pop()?;
                add(heap, *stack.last()?, vec![v])?;
                continue;
            }
            b'e' | 0x90 => {
                let all = since!();
                add(heap, *stack.last()?, all)?;
                continue;
            }
            b's' => {
                let v = stack.pop()?;
                let k = stack.pop()?;
                set(heap, *stack.last()?, vec![(k, v)])?;
                continue;
            }
            b'u' => {
                let all = pairs(since!());
                set(heap, *stack.last()?, all)?;
                continue;
            }
            b'c' => {
                let module = r.line()?;
                let own = r.line()?;
                Node::Name(format!("{module}.{own}"))
            }
            0x93 => {
                let own = stack.pop()?;
                let module = stack.pop()?;
                Node::Name(format!("{}.{}", heap.text(module)?, heap.text(own)?))
            }
            b'R' | 0x81 => {
                let args = stack.pop()?;
                let what = stack.pop()?;
                made(what, args)
            }
            0x92 => {
                // 按名字给的参数当作状态。
                let named = stack.pop()?;
                let args = stack.pop()?;
                let what = stack.pop()?;
                match made(what, args) {
                    Node::Made {
                        what,
                        args,
                        list,
                        pairs,
                        ..
                    } => Node::Made {
                        what,
                        args,
                        state: Some(named),
                        list,
                        pairs,
                    },
                    n => n,
                }
            }
            b'i' => {
                let module = r.line()?;
                let own = r.line()?;
                let what = heap.put(Node::Name(format!("{module}.{own}")))?;
                let args = heap.put(Node::Tuple(since!()))?;
                made(what, args)
            }
            b'o' => {
                let mut all = since!();
                if all.is_empty() {
                    return None;
                }
                let what = all.remove(0);
                let args = heap.put(Node::Tuple(all))?;
                made(what, args)
            }
            0x82..=0x84 => {
                let n = [1, 2, 4][usize::from(op - 0x82)];
                r.take(n)?;
                Node::Name("ext".into())
            }
            b'b' => {
                let v = stack.pop()?;
                let to = *stack.last()?;
                if let Node::Made { state, what, .. } = &mut heap.all[to as usize] {
                    *state = Some(v);
                    let what = *what;
                    if heap.name(what).ends_with("NumpyArrayWrapper") {
                        let data = beside(heap, b, &mut r, v, deep)?;
                        if let Node::Made { list, .. } = &mut heap.all[to as usize] {
                            list.push(data);
                        }
                    }
                }
                continue;
            }
            b'p' | b'q' | b'r' => {
                let k = match op {
                    b'p' => r.line()?.trim().parse().ok()?,
                    b'q' => usize::from(r.byte()?),
                    _ => r.u32()?,
                };
                memo.insert(k, *stack.last()?);
                continue;
            }
            0x94 => {
                memo.insert(memo.len(), *stack.last()?);
                continue;
            }
            b'g' | b'h' | b'j' => {
                let k = match op {
                    b'g' => r.line()?.trim().parse().ok()?,
                    b'h' => usize::from(r.byte()?),
                    _ => r.u32()?,
                };
                stack.push(*memo.get(&k)?);
                continue;
            }
            0x80 => {
                r.byte()?;
                continue;
            }
            0x95 => {
                r.take(8)?;
                continue;
            }
            _ => return None,
        };
        stack.push(heap.put(made)?);
    }
}

fn code_of(c: &mut std::str::Chars, n: usize) -> Option<char> {
    let hex: String = c.by_ref().take(n).collect();
    u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32)
}

/// joblib 把数组的字节直接写在说明它的那一条后面。
fn beside(heap: &mut Heap, b: &[u8], r: &mut Reader, state: Id, deep: usize) -> Option<Id> {
    let dtype = super::array::Dtype::of(heap, heap.at(state, "dtype")?)?;
    if dtype.kind == 'O' {
        if deep > 40 {
            return None;
        }
        let (id, at) = steps(heap, b, r.at, deep + 1)?;
        r.at = at;
        return Some(id);
    }
    if heap
        .at(state, "numpy_array_alignment_bytes")
        .and_then(|v| heap.int(v))
        .is_some()
    {
        let n = usize::from(r.byte()?);
        r.take(n)?;
    }
    let shape = heap.at(state, "shape")?;
    let count = heap.items(shape).iter().try_fold(1usize, |n, d| {
        n.checked_mul(usize::try_from(heap.int(*d)?).ok()?)
    })?;
    let span = r.span(count.checked_mul(dtype.size)?)?;
    heap.put(Node::Bytes(span))
}

fn made(what: Id, args: Id) -> Node {
    Node::Made {
        what,
        args,
        state: None,
        list: Vec::new(),
        pairs: Vec::new(),
    }
}

fn pairs(all: Vec<Id>) -> Vec<(Id, Id)> {
    all.as_chunks::<2>()
        .0
        .iter()
        .map(|p| (p[0], p[1]))
        .collect()
}

fn add(heap: &mut Heap, to: Id, all: Vec<Id>) -> Option<()> {
    match &mut heap.all[to as usize] {
        Node::List(v) | Node::Set(v) | Node::Made { list: v, .. } => v.extend(all),
        _ => return None,
    }
    Some(())
}

fn set(heap: &mut Heap, to: Id, all: Vec<(Id, Id)>) -> Option<()> {
    match &mut heap.all[to as usize] {
        Node::Dict(v) | Node::Made { pairs: v, .. } => v.extend(all),
        _ => return None,
    }
    Some(())
}
