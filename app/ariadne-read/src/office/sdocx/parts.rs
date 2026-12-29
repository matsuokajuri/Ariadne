//! 拆开里面的字节：笔记、页面、图层、对象，和图片、笔的名单。数都是小端的。

use std::collections::HashMap;

use super::Package;

/// 对象里再套对象，最多这么多层。
const DEEPEST: u8 = 16;
/// 图层和对象后面跟着的校验。
const HASH: usize = 32;

/// 从头往后读。读过了头就是 `None`。
#[derive(Clone)]
pub struct Cut<'a> {
    pub b: &'a [u8],
    pub at: usize,
}

impl<'a> Cut<'a> {
    pub fn new(b: &'a [u8]) -> Cut<'a> {
        Cut { b, at: 0 }
    }

    pub fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let got = self.b.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(got)
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    pub fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }

    pub fn u16(&mut self) -> Option<u16> {
        self.array().map(u16::from_le_bytes)
    }

    pub fn u32(&mut self) -> Option<u32> {
        self.array().map(u32::from_le_bytes)
    }

    pub fn i32(&mut self) -> Option<i32> {
        self.array().map(i32::from_le_bytes)
    }

    /// 坏掉的数当作 0。
    pub fn f32(&mut self) -> Option<f64> {
        let v = f64::from(self.array().map(f32::from_le_bytes)?);
        Some(if v.is_finite() { v } else { 0.0 })
    }

    pub fn f64(&mut self) -> Option<f64> {
        let v = self.array().map(f64::from_le_bytes)?;
        Some(if v.is_finite() { v } else { 0.0 })
    }

    pub fn len(&mut self) -> Option<usize> {
        usize::try_from(self.u32()?).ok()
    }

    /// `n` 个字的 UTF-16。
    pub fn units(&mut self, n: usize) -> Option<Vec<u16>> {
        let b = self.take(n.checked_mul(2)?)?;
        let two = |p: &[u8]| u16::from_le_bytes([p[0], p[1]]);
        Some(b.chunks(2).map(two).collect())
    }

    /// 前面两个字节写着多长的文字。
    pub fn word(&mut self) -> Option<String> {
        let n = usize::from(self.u16()?);
        Some(String::from_utf16_lossy(&self.units(n)?))
    }

    pub fn mask(&mut self) -> Option<Mask<'a>> {
        let n = usize::from(self.u8()?);
        self.take(n).map(Mask)
    }
}

/// 哪些项写了：一位一项。
#[derive(Clone, Copy)]
pub struct Mask<'a>(&'a [u8]);

impl Mask<'_> {
    pub fn has(&self, bit: usize) -> bool {
        self.0.get(bit / 8).is_some_and(|b| b >> (bit % 8) & 1 == 1)
    }
}

/// 对象里的一段：必有的在 `fixed`，写了才有的按位的顺序在 `more`。
pub struct Frame<'a> {
    pub kind: u16,
    pub set: Mask<'a>,
    pub has: Mask<'a>,
    pub fixed: Cut<'a>,
    pub more: Cut<'a>,
}

/// 一个对象由几段接成。
pub fn frames(b: &[u8]) -> Vec<Frame<'_>> {
    let mut out = Vec::new();
    let mut c = Cut::new(b);
    let mut one = || {
        let from = c.at;
        let size = c.len()?;
        let whole = b.get(from..from.checked_add(size)?)?;
        let kind = c.u16()?;
        let more = c.len()?;
        let (set, has) = (c.mask()?, c.mask()?);
        let head = c.at - from;
        c.at = from + size.max(head);
        // 一项也没有的时候，这个数可能是 0。
        let more = if (head..=size).contains(&more) {
            more
        } else {
            size
        };
        Some(Frame {
            kind,
            set,
            has,
            fixed: Cut::new(whole.get(head..more)?),
            more: Cut::new(whole.get(more..)?),
        })
    };
    while let Some(f) = one() {
        out.push(f);
        if out.len() > 16 {
            break;
        }
    }
    out
}

/// 每个对象开头都有的那段。
pub struct Base {
    /// 左、上、右、下。
    pub place: [f64; 4],
    /// 顺时针转多少度。
    pub turn: f64,
    pub shown: bool,
}

pub fn base(f: &Frame<'_>) -> Option<Base> {
    let mut c = f.fixed.clone();
    c.u32()?;
    let id = usize::from(c.u16()?);
    c.take(id + 8)?;
    let place = [c.f64()?, c.f64()?, c.f64()?, c.f64()?];
    let turn = f.has.has(0).then(|| f.more.clone().f32()).flatten();
    Some(Base {
        place,
        turn: turn.unwrap_or(0.0),
        shown: f.set.has(3),
    })
}

/// 一个对象占的地方。
pub fn place(b: &[u8]) -> Option<[f64; 4]> {
    let all = frames(b);
    Some(base(all.first()?)?.place)
}

#[derive(Default)]
pub struct Object {
    pub kind: u8,
    pub body: Vec<u8>,
    pub kids: Vec<Object>,
}

/// 铺在下面的 PDF：文件的编号、第几页、占的地方。
pub type Under = (i32, usize, [f64; 4]);

#[derive(Default)]
pub struct Page {
    pub size: [f64; 2],
    /// 底色，`0xAARRGGBB`。
    pub color: Option<u32>,
    /// 作底的图片。
    pub picture: Option<i32>,
    pub under: Vec<Under>,
    pub objects: Vec<Object>,
    /// 后面的读不出来。
    pub torn: bool,
}

impl Page {
    /// 没写过东西的。
    pub fn is_blank(&self) -> bool {
        self.objects.is_empty() && self.under.is_empty() && self.picture.is_none() && !self.torn
    }

    pub fn read(b: &[u8]) -> Option<Page> {
        let mut c = Cut::new(b);
        let (layers, more) = (c.len()?, c.len()?);
        c.mask()?;
        let has = c.mask()?;
        c.u32()?;
        let side = |v: u32| Some(f64::from(v)).filter(|v| (1.0..1e6).contains(v));
        let size = [side(c.u32()?)?, side(c.u32()?)?];
        c.take(8)?;
        c.word()?;
        c.take(8)?;
        let version = c.u32()?;
        let mut page = Page {
            size,
            ..Page::default()
        };
        if more > 0 {
            c.at = more;
            page.looks(&mut c, has, version);
        }
        c.at = layers;
        page.torn = page.layers(&mut c).is_none();
        Some(page)
    }

    /// 读到不认识的为止。
    fn looks(&mut self, c: &mut Cut<'_>, has: Mask<'_>, version: u32) -> Option<()> {
        for bit in 0..=8 {
            if !has.has(bit) {
                continue;
            }
            match bit {
                0 => _ = c.take(32)?,
                1 => {
                    for _ in 0..c.u16()? {
                        c.word()?;
                    }
                }
                2 => _ = c.word()?,
                3 => self.picture = Some(c.i32()?).filter(|n| *n >= 0),
                5 => self.color = Some(c.u32()?),
                8 => {
                    for _ in 0..c.u16()? {
                        let (file, page) = (c.i32()?, c.i32()?);
                        let mut at = [0.0; 4];
                        for v in &mut at {
                            // 新的写整数，旧的写小数。
                            *v = if version >= 2034 {
                                f64::from(c.i32()?)
                            } else {
                                c.f32()?
                            };
                        }
                        self.under
                            .push((file, usize::try_from(page).unwrap_or(0), at));
                    }
                }
                _ => _ = c.u32()?,
            }
        }
        Some(())
    }

    fn layers(&mut self, c: &mut Cut<'_>) -> Option<()> {
        let n = c.u16()?;
        c.u16()?;
        for _ in 0..n {
            let from = c.at;
            let head = c.len()?;
            c.len()?;
            let hidden = c.mask()?.has(0);
            c.at = from.checked_add(head)?;
            let count = c.u32()?;
            let mut list = Vec::new();
            let read = objects(c, count, 0, &mut list);
            if !hidden {
                self.objects.append(&mut list);
            }
            read?;
            c.take(HASH)?;
        }
        Some(())
    }
}

fn objects(c: &mut Cut<'_>, count: u32, deep: u8, out: &mut Vec<Object>) -> Option<()> {
    if deep > DEEPEST {
        return None;
    }
    for _ in 0..count {
        let (kind, inside) = (c.u8()?, c.u16()?);
        let size = c.len()?;
        let body = c.take(size.checked_sub(HASH)?)?.to_vec();
        c.take(HASH)?;
        let mut kids = Vec::new();
        let read = objects(c, u32::from(inside), deep + 1, &mut kids);
        out.push(Object { kind, body, kids });
        read?;
    }
    Some(())
}

/// `note.note`：标题和正文，都是和文本框一样的对象。
#[derive(Default)]
pub struct Note {
    pub size: [f64; 2],
    /// 左右、上下留的边。
    pub pad: [f64; 2],
    pub title: Vec<u8>,
    pub body: Vec<u8>,
}

pub fn note(b: &[u8]) -> Option<Note> {
    let mut c = Cut::new(b);
    c.u32()?;
    c.mask()?;
    c.mask()?;
    c.u32()?;
    c.word()?;
    c.take(4 + 8 + 8)?;
    let mut n = || c.u32().map(f64::from);
    let (size, pad) = ([n()?, n()?], [n()?, n()?]);
    c.u32()?;
    let n = c.len()?;
    let title = c.take(n)?.to_vec();
    let n = c.len()?;
    let body = c.take(n)?.to_vec();
    Some(Note {
        size,
        pad,
        title,
        body,
    })
}

/// 笔的名字和它的编号。这张表前面的内容各版本不一样，所以直接按名字找。
pub fn pens(note: &[u8]) -> HashMap<i32, String> {
    let sign: Vec<u8> = "com.samsung.android.sdk.pen.pen."
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    memchr::memmem::find_iter(note, &sign)
        .filter_map(|at| {
            let mut c = Cut::new(note);
            c.at = at.checked_sub(6)?;
            Some((c.i32()?, c.word()?.rsplit('.').next()?.to_owned()))
        })
        .collect()
}

/// 图片这些的编号是哪个文件。
pub fn media(pkg: &Package) -> HashMap<i32, String> {
    let mut out = HashMap::new();
    // 名字前面多半也写着编号。
    for n in pkg.files() {
        let own = n.strip_prefix("media/").and_then(|m| m.split_once('@'));
        if let Some(id) = own.and_then(|o| o.0.parse().ok()) {
            out.insert(id, n.to_owned());
        }
    }
    let list = pkg.read("media/mediaInfo.dat").unwrap_or_default();
    let mut c = Cut::new(&list);
    let mut read = || {
        // 旧的没有版本，一条紧接一条。
        let framed = list.ends_with(b"EOFX") || c.u32()? > 3001;
        c.at = if framed { 4 } else { 0 };
        for _ in 0..c.u16()? {
            let size = if framed { c.len()? } else { 0 };
            let from = c.at;
            let (id, name) = (c.i32()?, c.word()?);
            out.insert(id, format!("media/{name}"));
            match framed {
                true => c.at = from.checked_add(size)?,
                false => _ = c.take(64 + 2 + 8)?,
            }
        }
        Some(())
    };
    read();
    out
}

/// 页面的文件名，按先后。
pub fn order(pkg: &Package) -> Vec<String> {
    let mut all: Vec<String> = pkg
        .files()
        .filter(|n| n.ends_with(".page"))
        .map(str::to_owned)
        .collect();
    all.sort();
    let list = pkg.read("pageIdInfo.dat").unwrap_or_default();
    let mut c = Cut::new(&list);
    let mut first = Vec::new();
    let mut read = || {
        c.take(HASH)?;
        for _ in 0..c.u16()? {
            let name = format!("{}.page", c.word()?);
            c.take(HASH)?;
            if let Some(i) = all.iter().position(|n| *n == name) {
                first.push(all.remove(i));
            }
        }
        Some(())
    };
    read();
    first.append(&mut all);
    first
}
