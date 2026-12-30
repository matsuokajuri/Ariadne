//! `.iwa`：一块一块用 Snappy 压过的，里面是一个个带编号的对象，每个对象是一条 protobuf 消息。

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use specular_gis::codec::snappy;

use super::{App, Files, MOST};

/// 一条消息的各个字段，按写着的顺序。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Msg(Vec<(u32, Val)>);

#[derive(Clone, Debug, PartialEq)]
enum Val {
    Whole(u64),
    Eight(u64),
    Four(u32),
    Bytes(Rc<[u8]>),
}

fn varint(b: &[u8], i: &mut usize) -> Option<u64> {
    let mut n = 0u64;
    for s in (0..70).step_by(7) {
        let c = *b.get(*i)?;
        *i += 1;
        if s < 64 {
            n |= u64::from(c & 0x7F) << s;
        }
        if c < 0x80 {
            return Some(n);
        }
    }
    None
}

impl Msg {
    pub fn read(b: &[u8]) -> Option<Msg> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < b.len() {
            let k = varint(b, &mut i)?;
            let f = u32::try_from(k >> 3).ok().filter(|f| *f > 0)?;
            let v = match k & 7 {
                0 => Val::Whole(varint(b, &mut i)?),
                1 => {
                    let v = b.get(i..i + 8)?.try_into().ok()?;
                    i += 8;
                    Val::Eight(u64::from_le_bytes(v))
                }
                5 => {
                    let v = b.get(i..i + 4)?.try_into().ok()?;
                    i += 4;
                    Val::Four(u32::from_le_bytes(v))
                }
                2 => {
                    let n = usize::try_from(varint(b, &mut i)?).ok()?;
                    let v = b.get(i..i.checked_add(n)?)?;
                    i += n;
                    Val::Bytes(v.into())
                }
                _ => return None,
            };
            out.push((f, v));
        }
        Some(Msg(out))
    }

    fn all(&self, f: u32) -> impl Iterator<Item = &Val> {
        self.0.iter().filter(move |v| v.0 == f).map(|v| &v.1)
    }

    /// 写了好几次的，以最后一次为准。
    fn last(&self, f: u32) -> Option<&Val> {
        self.0.iter().rfind(|v| v.0 == f).map(|v| &v.1)
    }

    pub fn has(&self, f: u32) -> bool {
        self.last(f).is_some()
    }

    pub fn whole(&self, f: u32) -> Option<u64> {
        match self.last(f)? {
            Val::Whole(v) => Some(*v),
            Val::Four(v) => Some(u64::from(*v)),
            _ => None,
        }
    }

    pub fn flag(&self, f: u32) -> Option<bool> {
        self.whole(f).map(|v| v != 0)
    }

    /// 单精度、双精度的都有。
    pub fn num(&self, f: u32) -> Option<f64> {
        match self.last(f)? {
            Val::Four(v) => Some(f64::from(f32::from_bits(*v))),
            Val::Eight(v) => Some(f64::from_bits(*v)),
            Val::Whole(v) => Some(*v as f64),
            Val::Bytes(_) => None,
        }
        .filter(|v| v.is_finite())
    }

    /// 一串数：一个字段一个，或者挤在一起。
    pub fn nums(&self, f: u32) -> Vec<f64> {
        let mut out = Vec::new();
        for v in self.all(f) {
            match v {
                Val::Four(v) => out.push(f64::from(f32::from_bits(*v))),
                Val::Eight(v) => out.push(f64::from_bits(*v)),
                Val::Whole(v) => out.push(*v as f64),
                Val::Bytes(b) => out.extend(
                    b.as_chunks::<4>()
                        .0
                        .iter()
                        .map(|c| f64::from(f32::from_le_bytes(*c))),
                ),
            }
        }
        out
    }

    pub fn wholes(&self, f: u32) -> Vec<u64> {
        let mut out = Vec::new();
        for v in self.all(f) {
            match v {
                Val::Whole(v) => out.push(*v),
                Val::Four(v) => out.push(u64::from(*v)),
                Val::Eight(v) => out.push(*v),
                Val::Bytes(b) => {
                    let mut i = 0;
                    while i < b.len() {
                        let Some(v) = varint(b, &mut i) else { break };
                        out.push(v);
                    }
                }
            }
        }
        out
    }

    pub fn bytes(&self, f: u32) -> Option<&[u8]> {
        match self.last(f)? {
            Val::Bytes(b) => Some(b),
            _ => None,
        }
    }

    pub fn text(&self, f: u32) -> Option<String> {
        self.bytes(f)
            .map(|b| String::from_utf8_lossy(b).into_owned())
    }

    pub fn texts(&self, f: u32) -> Vec<String> {
        self.all(f)
            .filter_map(|v| match v {
                Val::Bytes(b) => Some(String::from_utf8_lossy(b).into_owned()),
                _ => None,
            })
            .collect()
    }

    pub fn msg(&self, f: u32) -> Option<Msg> {
        Msg::read(self.bytes(f)?)
    }

    pub fn msgs(&self, f: u32) -> Vec<Msg> {
        self.all(f)
            .filter_map(|v| match v {
                Val::Bytes(b) => Msg::read(b),
                _ => None,
            })
            .collect()
    }

    /// 指着的对象的编号。
    pub fn to(&self, f: u32) -> Option<u64> {
        self.msg(f)?.whole(1)
    }

    pub fn tos(&self, f: u32) -> Vec<u64> {
        self.msgs(f).iter().filter_map(|m| m.whole(1)).collect()
    }

    /// `x y`、`w h`。
    pub fn pair(&self, f: u32) -> Option<(f64, f64)> {
        let m = self.msg(f)?;
        Some((m.num(1)?, m.num(2)?))
    }

    /// 只有这几个字段，而且不是空的。
    pub fn only(&self, all: &[u32]) -> bool {
        !self.0.is_empty() && self.0.iter().all(|v| all.contains(&v.0))
    }

    /// 里面套着的消息；字和数据碰巧读得通的也算。
    pub fn inner(&self) -> Vec<Msg> {
        self.0
            .iter()
            .filter_map(|v| match &v.1 {
                Val::Bytes(b) if !b.is_empty() => Msg::read(b),
                _ => None,
            })
            .collect()
    }

    /// 自己的字段里指着的对象。
    pub fn refs(&self) -> Vec<u64> {
        let all = self.inner();
        let all = all.iter().filter(|m| m.only(&[1, 2, 3]));
        all.filter_map(|m| m.whole(1)).collect()
    }

    /// 一层层往里找。
    pub fn down(&self, path: &[u32]) -> Option<Msg> {
        let (first, rest) = path.split_first()?;
        let m = self.msg(*first)?;
        if rest.is_empty() {
            Some(m)
        } else {
            m.down(rest)
        }
    }
}

/// 一个 `.iwa` 解开以后的字节。
fn unpack(b: &[u8], most: &mut usize) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 4 <= b.len() {
        let n = usize::from(b[i + 1]) | usize::from(b[i + 2]) << 8 | usize::from(b[i + 3]) << 16;
        // 断在半路的，前面的照样用。
        let Some(piece) = b.get(i + 4..i + 4 + n) else {
            break;
        };
        i += 4 + n;
        if b[i - n - 4] != 0 {
            return None;
        }
        let size = varint(piece, &mut 0)? as usize;
        *most = most.checked_sub(size)?;
        out.extend(snappy(piece, size).ok()?);
    }
    Some(out)
}

/// 里面的对象：编号、种类、内容。
fn objects(b: &[u8], mut each: impl FnMut(u64, u32, &[u8])) -> Option<()> {
    let mut i = 0;
    while i < b.len() {
        let n = usize::try_from(varint(b, &mut i)?).ok()?;
        let head = Msg::read(b.get(i..i.checked_add(n)?)?)?;
        i += n;
        let id = head.whole(1)?;
        for m in head.msgs(2) {
            let n = usize::try_from(m.whole(3)?).ok()?;
            let body = b.get(i..i.checked_add(n)?)?;
            i += n;
            each(id, m.whole(1)? as u32, body);
        }
    }
    Some(())
}

/// 文档里的所有对象。
pub struct Pool {
    all: HashMap<u64, (u32, Vec<u8>)>,
    made: RefCell<HashMap<u64, Rc<Msg>>>,
    /// 包里数据文件的编号 → 文件名。
    data: HashMap<u64, String>,
    /// 有的部件读不出来。
    pub torn: bool,
}

impl Pool {
    pub fn open(f: &Files) -> Option<Pool> {
        let mut names: Vec<&str> = f.names().filter(|n| n.ends_with(".iwa")).collect();
        names.sort_unstable();
        names.dedup();
        let mut p = Pool {
            all: HashMap::new(),
            made: RefCell::default(),
            data: HashMap::new(),
            torn: false,
        };
        let mut most = MOST as usize;
        for n in names {
            let read = f.read(n).and_then(|b| unpack(&b, &mut most)).and_then(|b| {
                objects(&b, |id, kind, body| {
                    p.all.entry(id).or_insert_with(|| (kind, body.to_vec()));
                })
            });
            p.torn |= read.is_none();
        }
        let package = p.all.values().find(|o| o.0 == 11006);
        for d in package
            .and_then(|o| Msg::read(&o.1))
            .map(|m| m.msgs(4))
            .unwrap_or_default()
        {
            let name = d.text(4).or_else(|| d.text(3));
            if let (Some(id), Some(n)) = (d.whole(1), name) {
                p.data.insert(id, n);
            }
        }
        (!p.all.is_empty()).then_some(p)
    }

    pub fn kind(&self, id: u64) -> Option<u32> {
        self.all.get(&id).map(|o| o.0)
    }

    pub fn get(&self, id: u64) -> Option<Rc<Msg>> {
        if let Some(m) = self.made.borrow().get(&id) {
            return Some(Rc::clone(m));
        }
        let m = Rc::new(Msg::read(&self.all.get(&id)?.1)?);
        self.made.borrow_mut().insert(id, Rc::clone(&m));
        Some(m)
    }

    /// `m` 的字段 `f` 指着的对象。
    pub fn at(&self, m: &Msg, f: u32) -> Option<Rc<Msg>> {
        self.get(m.to(f)?)
    }

    /// 第一个这种的。
    pub fn first(&self, kind: u32) -> Option<Rc<Msg>> {
        let id = self
            .all
            .iter()
            .filter(|o| o.1.0 == kind)
            .map(|o| *o.0)
            .min()?;
        self.get(id)
    }

    pub fn file(&self, data: u64) -> Option<&str> {
        self.data.get(&data).map(String::as_str)
    }

    /// 样式和它的祖先，近的在前。
    pub fn chain(&self, id: u64) -> Vec<Rc<Msg>> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let mut now = Some(id);
        while let Some(i) = now {
            if !seen.insert(i) || out.len() > 40 {
                break;
            }
            let Some(m) = self.get(i) else { break };
            now = self.base(i, &m).and_then(|s| s.to(3));
            out.push(m);
        }
        out
    }

    /// 样式都有的那一层：名字、上一级。能装字的图形外面多包一层。
    fn base(&self, id: u64, m: &Msg) -> Option<Msg> {
        let s = m.msg(1)?;
        if self.kind(id) == Some(2025) {
            s.msg(1)
        } else {
            Some(s)
        }
    }

    /// 样式和它的祖先叫什么。
    pub fn names(&self, id: u64) -> Vec<String> {
        let mut out = Vec::new();
        for m in self.chain(id) {
            out.extend(self.base(id, &m).and_then(|s| s.text(1)));
        }
        out
    }
}

/// Pages 和 Numbers 的根对象种类不一样。
pub fn app(b: &[u8]) -> Option<App> {
    let mut most = MOST as usize;
    let b = unpack(b, &mut most)?;
    let mut found = None;
    objects(&b, |_, kind, body| {
        if found.is_none() {
            found = match kind {
                10000 => Some(App::Pages),
                // Keynote 的第二个字段指着放映，Numbers 的第一个字段指着各张表。
                1 => Msg::read(body).map(|m| if m.has(1) { App::Numbers } else { App::Keynote }),
                _ => None,
            };
        }
    });
    found
}
