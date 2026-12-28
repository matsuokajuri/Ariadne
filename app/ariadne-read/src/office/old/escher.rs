//! OfficeArt（Escher）：老文档里的形状和图片，换成 DrawingML。

use std::collections::HashMap;
use std::io::Read;

use super::{hex, i16_at, i32_at, u8_at, u16_at, u32_at, wide};
use crate::office::bend;
use crate::office::depth::{Extrusion, Lights};
use crate::office::xml::escape;

/// 1 点是多少 EMU。
pub const EMU: f64 = 12700.0;

/// 一条记录；容器的内容在 `kids` 里。
#[derive(Clone, Debug)]
pub struct Rec<'a> {
    pub ver: u8,
    pub inst: u16,
    pub kind: u16,
    pub data: &'a [u8],
    pub kids: Vec<Rec<'a>>,
}

pub fn records(d: &[u8]) -> Vec<Rec<'_>> {
    records_deep(d, 0)
}

fn records_deep(d: &[u8], deep: u32) -> Vec<Rec<'_>> {
    let mut out = Vec::new();
    let mut at = 0;
    while let (Some(h), Some(kind), Some(len)) =
        (u16_at(d, at), u16_at(d, at + 2), u32_at(d, at + 4))
    {
        let from = at + 8;
        let end = from.saturating_add(len as usize).min(d.len());
        let data = &d[from..end];
        let ver = (h & 15) as u8;
        let kids = if ver == 15 && deep < 40 {
            records_deep(data, deep + 1)
        } else {
            Vec::new()
        };
        out.push(Rec {
            ver,
            inst: h >> 4,
            kind,
            data,
            kids,
        });
        at = end;
    }
    out
}

impl<'a> Rec<'a> {
    pub fn kid(&self, kind: u16) -> Option<&Rec<'a>> {
        self.kids.iter().find(|k| k.kind == kind)
    }
    pub fn all(&self, kind: u16) -> impl Iterator<Item = &Rec<'a>> {
        self.kids.iter().filter(move |k| k.kind == kind)
    }
    pub fn find(&self, kind: u16) -> Option<&Rec<'a>> {
        self.kids.iter().find_map(|k| {
            if k.kind == kind {
                Some(k)
            } else {
                k.find(kind)
            }
        })
    }
}

/// 属性：值，和跟在后面的数据。
#[derive(Clone, Debug, Default)]
pub struct Props<'a>(HashMap<u16, (u32, &'a [u8])>);

impl<'a> Props<'a> {
    pub fn read(&mut self, r: &Rec<'a>) {
        let n = usize::from(r.inst);
        let mut at = n * 6;
        for i in 0..n {
            let (Some(id), Some(v)) = (u16_at(r.data, i * 6), u32_at(r.data, i * 6 + 2)) else {
                break;
            };
            let mut extra: &[u8] = &[];
            if id & 0x8000 != 0 {
                let mut len = v as usize;
                // 数组的长度有时没算上 6 字节的头。
                if let (Some(count), Some(size)) = (u16_at(r.data, at), u16_at(r.data, at + 4))
                    && matches!(id & 0x3FFF, 325 | 326 | 337..=343 | 407 | 899 | 928)
                {
                    let one = if size == 0xFFF0 { 4 } else { usize::from(size) };
                    if len == usize::from(count) * one {
                        len += 6;
                    }
                }
                let end = at.saturating_add(len).min(r.data.len());
                extra = r.data.get(at..end).unwrap_or(&[]);
                at = end;
            }
            let id = id & 0x3FFF;
            // 开关分在几张表里写的，合在一起算。
            let v = match self.0.get(&id) {
                Some(old) if id & 63 == 63 => mixed(v, old.0),
                _ => v,
            };
            self.0.insert(id, (v, extra));
        }
    }

    pub fn put(&mut self, id: u16, v: u32, extra: &'a [u8]) {
        self.0.insert(id, (v, extra));
    }

    pub fn get(&self, id: u16) -> Option<u32> {
        self.0.get(&id).map(|v| v.0)
    }
    pub fn data(&self, id: u16) -> Option<&'a [u8]> {
        self.0.get(&id).map(|v| v.1).filter(|d| !d.is_empty())
    }
    pub fn text(&self, id: u16) -> Option<String> {
        self.data(id)
            .map(|d| wide(d).trim_end_matches('\0').to_owned())
            .filter(|t| !t.is_empty())
    }
    /// 16.16 的小数。
    pub fn fixed(&self, id: u16) -> Option<f64> {
        self.get(id).map(|v| f64::from(v as i32) / 65536.0)
    }
    /// 开关：每组开关共用一个数，高 16 位说明低 16 位里哪些算数。
    pub fn flag(&self, id: u16, bit: u32) -> Option<bool> {
        let v = self.get(id)?;
        (v >> 16 & 1 << bit != 0).then_some(v & 1 << bit != 0)
    }
    /// 没写的从 `base` 里拿。
    pub fn over(&self, base: &Props<'a>) -> Props<'a> {
        let mut m = base.0.clone();
        for (k, v) in &self.0 {
            let merged = match m.get(k) {
                // 开关按位合并。
                Some(b) if k & 63 == 63 => (mixed(v.0, b.0), v.1),
                _ => *v,
            };
            m.insert(*k, merged);
        }
        Props(m)
    }
}

/// 两份开关合成一份：`own` 说了的听它的，其余照 `base`。
fn mixed(own: u32, base: u32) -> u32 {
    let said = own >> 16;
    (own & said | base & !said & 0xFFFF) | (own | base) & 0xFFFF_0000
}

/// 一个形状，或者一组。
#[derive(Clone, Debug, Default)]
pub struct Shape<'a> {
    pub kind: u16,
    pub id: u32,
    pub flags: u32,
    pub props: Props<'a>,
    /// 组里的位置。
    pub child: Option<[i32; 4]>,
    /// 各软件自己的位置、数据、文字。
    pub anchor: Option<&'a [u8]>,
    pub data: Option<&'a [u8]>,
    pub words: Option<&'a [u8]>,
    /// 这是整个画里第几份数据、第几份文字（Excel 靠次序对应）。
    pub nth: (usize, usize),
    pub group: Option<Box<([i32; 4], Vec<Shape<'a>>)>>,
}

impl Shape<'_> {
    pub fn turn(&self) -> f64 {
        self.props.fixed(4).unwrap_or(0.0).rem_euclid(360.0)
    }
    pub fn is_background(&self) -> bool {
        self.flags & 0x400 != 0
    }
    pub fn hidden(&self) -> bool {
        self.props.flag(959, 1).unwrap_or(false) || self.flags & 8 != 0
    }
}

fn rect(d: &[u8]) -> Option<[i32; 4]> {
    Some([i32_at(d, 0)?, i32_at(d, 4)?, i32_at(d, 8)?, i32_at(d, 12)?])
}

/// 一幅画（DgContainer）里的形状，最外层的组已经拆开；背景单独放。
pub fn shapes<'a>(dg: &Rec<'a>) -> (Vec<Shape<'a>>, Option<Shape<'a>>) {
    let mut n = (0, 0);
    let mut out = Vec::new();
    for g in dg.all(0xF003) {
        if let Some(s) = group(g, &mut n)
            && let Some(g) = s.group
        {
            out.extend(g.1);
        }
    }
    let back = dg
        .all(0xF004)
        .map(|s| one(s, &mut n))
        .find(Shape::is_background);
    (out, back)
}

fn group<'a>(g: &Rec<'a>, n: &mut (usize, usize)) -> Option<Shape<'a>> {
    let mut it = g.kids.iter();
    let head = it.next().filter(|r| r.kind == 0xF004)?;
    let mut s = one(head, n);
    let frame = head
        .kid(0xF009)
        .and_then(|r| rect(r.data))
        .unwrap_or([0; 4]);
    let mut kids = Vec::new();
    for k in it {
        match k.kind {
            0xF003 => kids.extend(group(k, n)),
            0xF004 => kids.push(one(k, n)),
            _ => {}
        }
    }
    s.group = Some(Box::new((frame, kids)));
    Some(s)
}

/// 单独的一个形状。
pub fn alone<'a>(r: &Rec<'a>) -> Shape<'a> {
    one(r, &mut (0, 0))
}

fn one<'a>(r: &Rec<'a>, n: &mut (usize, usize)) -> Shape<'a> {
    let mut s = Shape::default();
    for k in &r.kids {
        match k.kind {
            0xF00A => {
                s.kind = k.inst;
                s.id = u32_at(k.data, 0).unwrap_or(0);
                s.flags = u32_at(k.data, 4).unwrap_or(0);
            }
            0xF00B | 0xF121 | 0xF122 => s.props.read(k),
            0xF00F => s.child = rect(k.data),
            0xF010 => s.anchor = Some(k.data),
            0xF011 => {
                s.data = Some(k.data);
                s.nth.0 = n.0;
                n.0 += 1;
            }
            0xF00D => {
                s.words = Some(k.data);
                s.nth.1 = n.1;
                n.1 += 1;
            }
            _ => {}
        }
    }
    s
}

// ---- 图片 ----

/// 图片库里的一张：扩展名和内容。
#[derive(Clone, Debug)]
pub struct Blip {
    pub ext: &'static str,
    pub bytes: Vec<u8>,
}

/// 图片库；`rest` 是另外存放图片的流。
pub fn blips(store: &Rec<'_>, rest: &[u8]) -> Vec<Option<Blip>> {
    store
        .kids
        .iter()
        .map(|r| {
            if r.kind == 0xF007 {
                entry(r.data, rest)
            } else {
                blip(r)
            }
        })
        .collect()
}

/// 图片库的一条登记（FBSE）。
pub fn entry(d: &[u8], rest: &[u8]) -> Option<Blip> {
    let name = usize::from(u8_at(d, 33)?);
    if let Some(b) = d
        .get(36 + name..)
        .and_then(|b| records(b).first().and_then(blip))
    {
        return Some(b);
    }
    let at = u32_at(d, 28)? as usize;
    if at == u32::MAX as usize {
        return None;
    }
    let len = u32_at(rest, at + 4)? as usize;
    records(rest.get(at..(at + 8).saturating_add(len).min(rest.len()))?)
        .first()
        .and_then(blip)
}

pub fn blip(r: &Rec<'_>) -> Option<Blip> {
    let ids = if r.inst & 1 == 1 { 32 } else { 16 };
    match r.kind {
        0xF01A..=0xF01C => {
            let h = r.data.get(ids..ids + 34)?;
            let body = r.data.get(ids + 34..)?;
            let raw = if h[32] == 0 {
                let mut v = Vec::new();
                // 尾巴不完整的也尽量用。
                let _ = flate2::read::ZlibDecoder::new(body)
                    .take(256 << 20)
                    .read_to_end(&mut v);
                v
            } else {
                body.to_vec()
            };
            if raw.is_empty() {
                return None;
            }
            let (ext, bytes) = match r.kind {
                0xF01A => ("emf", raw),
                0xF01B => ("wmf", placeable(h, raw)),
                _ => ("pict", pict(raw)),
            };
            Some(Blip { ext, bytes })
        }
        0xF01D | 0xF02A => Some(Blip {
            ext: "jpeg",
            bytes: r.data.get(ids + 1..)?.to_vec(),
        }),
        0xF01E => Some(Blip {
            ext: "png",
            bytes: r.data.get(ids + 1..)?.to_vec(),
        }),
        0xF029 => Some(Blip {
            ext: "tiff",
            bytes: r.data.get(ids + 1..)?.to_vec(),
        }),
        0xF01F => bitmap(r.data.get(ids + 1..)?).map(|bytes| Blip { ext: "bmp", bytes }),
        _ => None,
    }
}

/// 补上 PICT 文件开头空着的一段。
pub fn pict(raw: Vec<u8>) -> Vec<u8> {
    if raw.len() > 522 && raw[522..].starts_with(&[0, 0x11, 2]) {
        return raw;
    }
    [vec![0; 512], raw].concat()
}

/// 补上 WMF 文件开头写尺寸的那一段。
fn placeable(h: &[u8], raw: Vec<u8>) -> Vec<u8> {
    if raw.starts_with(&[0xD7, 0xCD, 0xC6, 0x9A]) {
        return raw;
    }
    // 大小是 EMU，换成缇。
    let size = |i: usize| f64::from(i32_at(h, i).unwrap_or(0)) / 635.0;
    with_size(size(20), size(24), &raw)
}

/// 同上，大小直接用缇写。
pub fn with_size(w: f64, h: f64, raw: &[u8]) -> Vec<u8> {
    let k = |v: f64| (v / 1.44).round().clamp(1.0, 32000.0) as i16;
    let mut o: Vec<u8> = vec![0xD7, 0xCD, 0xC6, 0x9A, 0, 0, 0, 0, 0, 0];
    o.extend(k(w).to_le_bytes());
    o.extend(k(h).to_le_bytes());
    o.extend(1000u16.to_le_bytes());
    o.extend([0; 4]);
    let sum = o
        .chunks_exact(2)
        .fold(0u16, |s, c| s ^ u16::from_le_bytes([c[0], c[1]]));
    o.extend(sum.to_le_bytes());
    o.extend(raw);
    o
}

/// 没有文件头的位图。
pub fn bitmap(d: &[u8]) -> Option<Vec<u8>> {
    let head = u32_at(d, 0)? as usize;
    let (bits, used, coding) = if head == 12 {
        (u16_at(d, 10)?, 0, 0)
    } else {
        (u16_at(d, 14)?, u32_at(d, 32)?, u32_at(d, 16)?)
    };
    let colors = if bits <= 8 {
        if used == 0 { 1 << bits } else { used as usize }
    } else {
        0
    };
    let table =
        colors * if head == 12 { 3 } else { 4 } + if coding == 3 && head == 40 { 12 } else { 0 };
    let mut o = b"BM".to_vec();
    o.extend((d.len() as u32 + 14).to_le_bytes());
    o.extend([0; 4]);
    o.extend(((14 + head + table) as u32).to_le_bytes());
    o.extend(d);
    Some(o)
}

/// Windows 的旧式位图：`d` 是宽、高、每行几个字节、几层、每个点几位，`bits` 从上往下存。
pub fn raster(d: &[u8], bits: &[u8]) -> Option<Vec<u8>> {
    let n = |at: usize| u16_at(d, at).map(usize::from);
    let (w, h, step) = (n(2)?, n(4)?, n(6)?);
    let (layers, depth) = (usize::from(*d.get(8)?), usize::from(*d.get(9)?));
    let colors: Vec<u32> = match (layers, depth) {
        (1, 1) => vec![0, 0xFF_FFFF],
        (1, 4) | (4, 1) => vec![
            0, 0x80_0000, 0x00_8000, 0x80_8000, 0x00_0080, 0x80_0080, 0x00_8080, 0xC0_C0C0,
            0x80_8080, 0xFF_0000, 0x00_FF00, 0xFF_FF00, 0x00_00FF, 0xFF_00FF, 0x00_FFFF, 0xFF_FFFF,
        ],
        (1, 24) => Vec::new(),
        _ => return None,
    };
    if w == 0 || h == 0 || step * layers * h > bits.len() || step * 8 < w * depth {
        return None;
    }
    let depth = layers * depth;
    let wide = (w * depth).div_ceil(32) * 4;
    let mut o = 40u32.to_le_bytes().to_vec();
    o.extend((w as u32).to_le_bytes());
    o.extend((h as u32).to_le_bytes());
    o.extend([1, 0, depth as u8, 0]);
    o.extend([0; 24]);
    o.extend(colors.iter().flat_map(|c| c.to_le_bytes()));
    for row in bits.chunks_exact(step * layers).take(h).rev() {
        let mut line = vec![0; wide];
        if layers == 1 {
            let n = wide.min(step);
            line[..n].copy_from_slice(&row[..n]);
        } else {
            // 四层各存颜色编号的一位。
            for x in 0..w {
                let c = (0..4).fold(0, |c, k| {
                    c | (row[k * step + x / 8] >> (7 - x % 8) & 1) << k
                });
                line[x / 2] |= if x % 2 == 0 { c << 4 } else { c };
            }
        }
        o.extend(line);
    }
    bitmap(&o)
}

// ---- 写成记录 ----

/// 一条 97 版的记录。`head` 是版本和实例。
pub fn record(head: u16, kind: u16, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len() + 8);
    out.extend(head.to_le_bytes());
    out.extend(kind.to_le_bytes());
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(body);
    out
}

/// 从更早的版本里读出来的一个形状，写成 97 版的记录。
#[derive(Clone, Default)]
pub struct Made {
    pub kind: u16,
    pub flags: u32,
    pub props: Vec<(u16, u32)>,
    /// 内容跟在表后面的属性。
    pub extra: Vec<(u16, Vec<u8>)>,
    /// 多边形的顶点。
    pub points: Vec<[i32; 2]>,
    /// 接在后面的记录：位置、文字。
    pub more: Vec<u8>,
}

impl Made {
    pub fn new(kind: u16) -> Made {
        Made {
            kind,
            ..Made::default()
        }
    }

    /// 写过的换掉。
    pub fn set(&mut self, id: u16, v: i32) {
        self.props.retain(|p| p.0 != id);
        self.props.push((id, v as u32));
    }

    /// 画布正好装下多边形的顶点：左、上、右、下。
    pub fn fit(&mut self) -> Option<[i32; 4]> {
        let side = |i: usize| self.points.iter().map(move |p| p[i]);
        let at = [
            side(0).min()?,
            side(1).min()?,
            side(0).max()?,
            side(1).max()?,
        ];
        self.kind = 0;
        for (id, v) in (320..).zip(at) {
            self.set(id, v);
        }
        Some(at)
    }

    pub fn write(mut self, id: u32) -> Vec<u8> {
        if let [first, .., last] = &self.points[..] {
            // 头尾相接的才闭合。
            self.props.push((324, u32::from(first == last)));
            let n = self.points.len() as u16;
            let mut d = [n, n, 8].map(u16::to_le_bytes).concat();
            let points = self.points.iter().take(usize::from(n)).flatten();
            d.extend(points.flat_map(|v| v.to_le_bytes()));
            self.extra.push((325, d));
        }
        let long = self.extra.iter();
        self.props
            .extend(long.map(|(id, d)| (id | 0x8000, d.len() as u32)));
        self.props.sort_by_key(|p| p.0 & 0x3FFF);
        self.extra.sort_by_key(|p| p.0);
        let mut table = Vec::new();
        for (id, v) in &self.props {
            table.extend(id.to_le_bytes());
            table.extend(v.to_le_bytes());
        }
        table.extend(self.extra.iter().flat_map(|e| &e.1));
        let head = [id, self.flags].map(u32::to_le_bytes).concat();
        let mut body = record(self.kind << 4 | 2, 0xF00A, &head);
        body.extend(record((self.props.len() as u16) << 4 | 3, 0xF00B, &table));
        body.extend(self.more);
        record(15, 0xF004, &body)
    }
}

// ---- 换成 DrawingML ----

/// 每种文档自己的部分。
pub trait Host {
    /// 颜色编号是什么颜色。
    fn color(&self, index: u32) -> [u8; 3];
    /// 第几张图片（从 1 起）的引用编号。
    fn picture(&mut self, index: u32) -> Option<String>;
    /// 直接写在属性里、没进图片库的图片。
    fn embed(&mut self, _b: Blip) -> Option<String> {
        None
    }
    /// 形状里的文字：`<bodyPr>` 之后的部分。
    fn text(&mut self, s: &Shape<'_>) -> Option<String>;
    /// 图表、表格之类自己处理的；写了就返回 `true`。
    fn object(&mut self, _s: &Shape<'_>, _at: [f64; 4], _out: &mut String) -> bool {
        false
    }
    /// 形状的模板（占位符）里的属性。
    fn base<'a>(&self, s: &Shape<'a>) -> Props<'a> {
        s.props.clone()
    }
    /// 写在 `nvSpPr` 里的话。
    fn mark(&self, _s: &Shape<'_>) -> String {
        String::new()
    }
    /// 形状里的文字是不是 Word 的段落。
    fn word(&self) -> bool {
        false
    }
}

/// 一个颜色值；`fill` 是填充色，有些颜色是照着它变的。
fn color(v: u32, fill: u32, host: &dyn Host) -> [u8; 3] {
    let plain = [v as u8, (v >> 8) as u8, (v >> 16) as u8];
    match v >> 24 {
        0x08 | 0x01 => host.color(v & 0xFFFF),
        0x10 => {
            let c = match v & 0xFF {
                0xF0 | 0xF1 | 0xF4 | 0xF7 if fill >> 24 != 0x10 => color(fill, 0, host),
                n if n < 0x20 => system(n),
                _ => [128; 3],
            };
            let k = f64::from(v >> 16 & 0xFF) / 255.0;
            let f = |x: u8| {
                let x = f64::from(x);
                match v >> 8 & 15 {
                    1 => x * k,
                    2 => 255.0 - (255.0 - x) * k,
                    3 => x + k * 255.0,
                    4 => x - k * 255.0,
                    5 => k * 255.0 - x,
                    _ => x,
                }
                .round()
                .clamp(0.0, 255.0) as u8
            };
            c.map(f)
        }
        _ => plain,
    }
}

/// Windows 界面的颜色。
fn system(n: u32) -> [u8; 3] {
    match n {
        5 | 9 | 14 | 20 | 24 => [255; 3],
        6 | 7 | 8 | 18 | 21 | 23 => [0; 3],
        12 | 16 | 17 => [128; 3],
        13 => [0, 120, 215],
        _ => [240; 3],
    }
}

fn solid(c: [u8; 3], alpha: Option<f64>) -> String {
    let a = alpha
        .filter(|a| *a < 0.999)
        .map(|a| format!("<alpha val=\"{}\"/>", (a * 1e5) as u32))
        .unwrap_or_default();
    format!(
        "<solidFill><srgbClr val=\"{}\">{a}</srgbClr></solidFill>",
        hex(c)
    )
}

pub fn fill(p: &Props<'_>, host: &mut dyn Host) -> String {
    let picture = |host: &mut dyn Host| {
        if let Some(b) = p.data(390).and_then(|d| records(d).first().and_then(blip)) {
            return host.embed(b);
        }
        p.get(390).and_then(|i| host.picture(i))
    };
    if !p.flag(447, 4).unwrap_or(true) {
        return "<noFill/>".into();
    }
    let front = p.get(385).unwrap_or(0xFF_FFFF);
    let back = p.get(387).unwrap_or(0xFF_FFFF);
    let (a, b) = (color(front, 0, host), color(back, front, host));
    let (oa, ob) = (p.fixed(386), p.fixed(388));
    match p.get(384).unwrap_or(0) {
        1 => {
            // 图案是一小块黑白位图：黑的换成前景色，白的换成背景色，一格格铺开。
            let Some(id) = picture(host) else {
                let m = |i: usize| (u16::from(a[i]) / 2 + u16::from(b[i]) / 2) as u8;
                return solid([m(0), m(1), m(2)], oa);
            };
            let ink = |c| format!("<srgbClr val=\"{}\"/>", hex(c));
            format!(
                "<blipFill><blip r:embed=\"{id}\"><duotone>{}{}</duotone></blip><tile sx=\"100000\" sy=\"100000\"/></blipFill>",
                ink(a),
                ink(b)
            )
        }
        t @ (2 | 3) => {
            let Some(id) = picture(host) else {
                return solid(a, oa);
            };
            let how = if t == 2 {
                "<tile sx=\"100000\" sy=\"100000\"/>"
            } else {
                "<stretch><fillRect/></stretch>"
            };
            format!("<blipFill><blip r:embed=\"{id}\"/>{how}</blipFill>")
        }
        t @ 4..=8 => {
            let stop = |pos: f64, c: [u8; 3], o: Option<f64>| {
                let a = o
                    .filter(|a| *a < 0.999)
                    .map(|a| format!("<alpha val=\"{}\"/>", (a * 1e5) as u32))
                    .unwrap_or_default();
                format!(
                    "<gs pos=\"{}\"><srgbClr val=\"{}\">{a}</srgbClr></gs>",
                    (pos.clamp(0.0, 1.0) * 1e5) as u32,
                    hex(c)
                )
            };
            let focus = f64::from(p.get(396).unwrap_or(0) as i32) / 100.0;
            let mut list: Vec<(f64, [u8; 3], Option<f64>)> = Vec::new();
            if let Some(d) = p.data(407) {
                for i in 0..usize::from(u16_at(d, 0).unwrap_or(0)) {
                    if let (Some(c), Some(at)) = (u32_at(d, 6 + i * 8), i32_at(d, 10 + i * 8)) {
                        list.push((f64::from(at) / 65536.0, color(c, front, host), oa));
                    }
                }
            }
            if list.len() < 2 {
                list = vec![(0.0, a, oa), (1.0, b, ob)];
            }
            let round = matches!(t, 5 | 6);
            let turn = p.fixed(395).unwrap_or(0.0);
            // 焦点是渐变结束的位置；在中间的，走到头再折回来。焦点是 0 的，第二种颜色
            // 在开头，-100% 也一样；角度是负的，再反一次。
            if (focus <= 0.0) != (turn < 0.0 && !round) {
                list = list
                    .into_iter()
                    .rev()
                    .map(|(at, c, o)| (1.0 - at, c, o))
                    .collect();
            }
            let f = focus.abs();
            if f > 0.01 && f < 0.99 {
                let there = list.iter().map(|(at, c, o)| (at * f, *c, *o));
                let and_back = list
                    .iter()
                    .rev()
                    .map(|(at, c, o)| (1.0 - at * (1.0 - f), *c, *o));
                list = there.chain(and_back).collect();
            }
            // 跟不跟着形状转，不说就是不跟。
            let mut s = format!(
                "<gradFill rotWithShape=\"{}\"><gsLst>",
                u8::from(p.flag(447, 5) == Some(true))
            );
            for (at, c, o) in &list {
                s.push_str(&stop(*at, *c, *o));
            }
            if round {
                // 从角上或中间散开。中心落在形状外面的，是新软件里画的圆形渐变。
                let e = |i: u16| p.fixed(i).unwrap_or(0.0);
                let (l, u, r, d) = (e(397), e(398), e(399), e(400));
                let way = if [l, u, r, d].iter().all(|v| (-0.001..=1.001).contains(v)) {
                    "rect"
                } else {
                    "circle"
                };
                let k = |v: f64| (v.clamp(-10.0, 10.0) * 1e5) as i64;
                s.push_str(&format!(
                    "</gsLst><path path=\"{way}\"><fillToRect l=\"{}\" t=\"{}\" r=\"{}\" b=\"{}\"/></path></gradFill>",
                    k(l),
                    k(u),
                    k(1.0 - r),
                    k(1.0 - d)
                ));
                return s;
            }
            // 老格式的角度从正下方起、逆时针数。
            let angle = (90.0 - turn).rem_euclid(360.0);
            s.push_str(&format!(
                "</gsLst><lin ang=\"{}\" scaled=\"0\"/></gradFill>",
                (angle * 60000.0) as i64
            ));
            s
        }
        9 => "<noFill/>".into(),
        _ => solid(a, oa),
    }
}

pub fn line(p: &Props<'_>, on: bool, host: &dyn Host) -> String {
    if !p.flag(511, 3).unwrap_or(on) {
        return "<ln><noFill/></ln>".into();
    }
    let c = color(
        p.get(448).unwrap_or(0),
        p.get(385).unwrap_or(0xFF_FFFF),
        host,
    );
    let kind = match p.get(461).unwrap_or(0) {
        1 => " cmpd=\"dbl\"",
        2 => " cmpd=\"thickThin\"",
        3 => " cmpd=\"thinThick\"",
        4 => " cmpd=\"tri\"",
        _ => "",
    };
    let mut s = format!(
        "<ln w=\"{}\"{kind}>{}",
        p.get(459).unwrap_or(9525),
        solid(c, p.fixed(449))
    );
    let dash = [
        "",
        "sysDash",
        "sysDot",
        "sysDashDot",
        "sysDashDotDot",
        "dot",
        "dash",
        "lgDash",
        "dashDot",
        "lgDashDot",
        "lgDashDotDot",
    ];
    if let Some(d) = dash
        .get(p.get(462).unwrap_or(0) as usize)
        .filter(|d| !d.is_empty())
    {
        s.push_str(&format!("<prstDash val=\"{d}\"/>"));
    }
    if p.get(470) == Some(1) {
        s.push_str("<miter lim=\"800000\"/>");
    }
    for (name, kind, w, l) in [("headEnd", 464, 466, 467), ("tailEnd", 465, 468, 469)] {
        let k = ["", "triangle", "stealth", "diamond", "oval", "arrow"];
        if let Some(k) = k
            .get(p.get(kind).unwrap_or(0) as usize)
            .filter(|k| !k.is_empty())
        {
            let size = |id| ["sm", "med", "lg"][p.get(id).unwrap_or(1).min(2) as usize];
            s.push_str(&format!(
                "<{name} type=\"{k}\" w=\"{}\" len=\"{}\"/>",
                size(w),
                size(l)
            ));
        }
    }
    s.push_str("</ln>");
    s
}

pub fn shadow(p: &Props<'_>, host: &dyn Host) -> String {
    if !p.flag(575, 1).unwrap_or(false) {
        return String::new();
    }
    let (x, y) = (
        f64::from(p.get(517).unwrap_or(25400) as i32),
        f64::from(p.get(518).unwrap_or(25400) as i32),
    );
    let c = color(
        p.get(513).unwrap_or(0x80_8080),
        p.get(385).unwrap_or(0xFF_FFFF),
        host,
    );
    format!(
        "<effectLst><outerShdw blurRad=\"0\" dist=\"{}\" dir=\"{}\"><srgbClr val=\"{}\"><alpha val=\"{}\"/></srgbClr></outerShdw></effectLst>",
        x.hypot(y) as i64,
        (y.atan2(x).to_degrees().rem_euclid(360.0) * 60000.0) as i64,
        hex(c),
        (p.fixed(516).unwrap_or(1.0).clamp(0.0, 1.0) * 1e5) as u32
    )
}

/// 立体的样式，写成三维格式；`size` 是形状的大小。
fn extrusion(p: &Props<'_>, size: (f64, f64), host: &dyn Host) -> String {
    if p.flag(703, 3) != Some(true) {
        return String::new();
    }
    let usual = Extrusion::default();
    let long = |id: u16, d: f64| p.get(id).map_or(d, |v| f64::from(v as i32));
    Extrusion {
        depth: long(644, 0.0) + long(645, usual.depth),
        turn: (p.fixed(705).unwrap_or(0.0), p.fixed(704).unwrap_or(0.0)),
        parallel: p.flag(767, 2).unwrap_or(true),
        skew: (
            long(721, 50.0) / 100.0,
            p.fixed(720).unwrap_or(usual.skew.1),
        ),
        eye: [
            long(715, usual.eye[0]),
            long(716, usual.eye[1]),
            long(717, usual.eye[2]),
        ],
        origin: (
            p.fixed(718).unwrap_or(usual.origin.0),
            p.fixed(719).unwrap_or(usual.origin.1),
        ),
        color: (p.flag(703, 1) == Some(true)).then(|| {
            let fill = p.get(385).unwrap_or(0xFF_FFFF);
            hex(color(p.get(647).unwrap_or(fill), fill, host))
        }),
        lights: {
            let l = usual.lights;
            let lamp = |id: u16, (at, level, hard): ([f64; 3], f64, bool), bit| {
                (
                    [long(id, at[0]), long(id + 1, at[1]), long(id + 2, at[2])],
                    p.fixed(id + 3).unwrap_or(level),
                    p.flag(767, bit).unwrap_or(hard),
                )
            };
            let (key, fill) = (lamp(723, l.key, 1), lamp(727, l.fill, 0));
            // LibreOffice 把两盏灯都放在原点，等于没有灯光：照平常的来。
            let (around, key, fill) = if key.0 == [0.0; 3] && fill.0 == [0.0; 3] {
                (l.around, l.key, l.fill)
            } else {
                (p.fixed(722).unwrap_or(l.around), key, fill)
            };
            Lights {
                around,
                key,
                fill,
                shine: p.fixed(640).unwrap_or(0.0) > 0.05,
                metal: p.flag(703, 2) == Some(true),
            }
        },
    }
    .xml(size)
}

/// 影子和立体。
pub fn effects(p: &Props<'_>, size: (f64, f64), host: &dyn Host) -> String {
    format!("{}{}", shadow(p, host), extrusion(p, size, host))
}

/// 老的形状编号和新名字。
const NAMES: [&str; 203] = [
    "rect",
    "rect",
    "roundRect",
    "ellipse",
    "diamond",
    "triangle",
    "rtTriangle",
    "parallelogram",
    "oldTrapezoid",
    "hexagon",
    "octagon",
    "plus",
    "star5",
    "rightArrow",
    "rightArrow",
    "homePlate",
    "cube",
    "wedgeRoundRectCallout",
    "star16",
    "arc",
    "line",
    "plaque",
    "can",
    "donut",
    "rect",
    "rect",
    "rect",
    "rect",
    "rect",
    "rect",
    "rect",
    "rect",
    "straightConnector1",
    "bentConnector2",
    "bentConnector3",
    "bentConnector4",
    "bentConnector5",
    "curvedConnector2",
    "curvedConnector3",
    "curvedConnector4",
    "curvedConnector5",
    "callout1",
    "callout2",
    "callout3",
    "accentCallout1",
    "accentCallout2",
    "accentCallout3",
    "borderCallout1",
    "borderCallout2",
    "borderCallout3",
    "accentBorderCallout1",
    "accentBorderCallout2",
    "accentBorderCallout3",
    "ribbon",
    "ribbon2",
    "chevron",
    "pentagon",
    "noSmoking",
    "star8",
    "star16",
    "star32",
    "wedgeRectCallout",
    "wedgeRoundRectCallout",
    "wedgeEllipseCallout",
    "wave",
    "foldedCorner",
    "leftArrow",
    "downArrow",
    "upArrow",
    "leftRightArrow",
    "upDownArrow",
    "irregularSeal1",
    "irregularSeal2",
    "lightningBolt",
    "heart",
    "rect",
    "quadArrow",
    "leftArrowCallout",
    "rightArrowCallout",
    "upArrowCallout",
    "downArrowCallout",
    "leftRightArrowCallout",
    "upDownArrowCallout",
    "quadArrowCallout",
    "bevel",
    "leftBracket",
    "rightBracket",
    "leftBrace",
    "rightBrace",
    "leftUpArrow",
    "bentUpArrow",
    "bentArrow",
    "star24",
    "stripedRightArrow",
    "notchedRightArrow",
    "blockArc",
    "smileyFace",
    "verticalScroll",
    "horizontalScroll",
    "circularArrow",
    "circularArrow",
    "uturnArrow",
    "curvedRightArrow",
    "curvedLeftArrow",
    "curvedUpArrow",
    "curvedDownArrow",
    "cloudCallout",
    "ellipseRibbon",
    "ellipseRibbon2",
    "flowChartProcess",
    "flowChartDecision",
    "flowChartInputOutput",
    "flowChartPredefinedProcess",
    "flowChartInternalStorage",
    "flowChartDocument",
    "flowChartMultidocument",
    "flowChartTerminator",
    "flowChartPreparation",
    "flowChartManualInput",
    "flowChartManualOperation",
    "flowChartConnector",
    "flowChartPunchedCard",
    "flowChartPunchedTape",
    "flowChartSummingJunction",
    "flowChartOr",
    "flowChartCollate",
    "flowChartSort",
    "flowChartExtract",
    "flowChartMerge",
    "flowChartOfflineStorage",
    "flowChartOnlineStorage",
    "flowChartMagneticTape",
    "flowChartMagneticDisk",
    "flowChartMagneticDrum",
    "flowChartDisplay",
    "flowChartDelay",
    "rect",
    "rect",
    "rect",
    "rect",
    "rect",
    "rect",
    "rect",
    "rect",
    "rect",
    "rect",
    "rect",
    "rect",
    "rect",
    "rect",
    "rect",
    "rect",
    "rect",
    "rect",
    "rect",
    "rect",
    "rect",
    "rect",
    "rect",
    "rect",
    "rect",
    "rect",
    "rect",
    "rect",
    "rect",
    "rect",
    "rect",
    "rect",
    "rect",
    "rect",
    "rect",
    "rect",
    "rect",
    "rect",
    "rect",
    "rect",
    "flowChartAlternateProcess",
    "flowChartOffpageConnector",
    "callout1",
    "accentCallout1",
    "borderCallout1",
    "accentBorderCallout1",
    "leftRightUpArrow",
    "sun",
    "moon",
    "bracketPair",
    "bracePair",
    "star4",
    "doubleWave",
    "actionButtonBlank",
    "actionButtonHome",
    "actionButtonHelp",
    "actionButtonInformation",
    "actionButtonForwardNext",
    "actionButtonBackPrevious",
    "actionButtonEnd",
    "actionButtonBeginning",
    "actionButtonReturn",
    "actionButtonDocument",
    "actionButtonSound",
    "actionButtonMovie",
    "rect",
    "rect",
];

/// 编号对应的预设形状；太大的编号没有。
pub fn name(kind: u16) -> Option<&'static str> {
    NAMES.get(usize::from(kind)).copied()
}

/// 有编号的形状的轮廓，大小按 EMU 算。
pub fn outline(kind: u16, p: &Props<'_>, w: f64, h: f64) -> String {
    let name = name(kind).filter(|_| kind != 100).unwrap_or("rect");
    format!(
        "<prstGeom prst=\"{name}\"><avLst>{}</avLst></prstGeom>",
        adjust(kind, p, w, h)
    )
}

/// 调整的把手：老格式以 21600 为边长写坐标，新格式按各自的规则写比例。
fn adjust(kind: u16, p: &Props<'_>, w: f64, h: f64) -> String {
    let a = |i: u16| p.get(327 + i).map(|v| f64::from(v as i32));
    if (0..8).all(|i| a(i).is_none()) {
        return String::new();
    }
    let unit = |v: f64| v / 21600.0 * 1e5;
    let s = w.min(h).max(1.0);
    let v: Vec<f64> = match kind {
        2 | 9 | 10 | 11 | 16 | 21 | 23 | 65 | 84 | 176 | 184 | 185 | 186 => {
            let x = a(0).unwrap_or(match kind {
                2 | 176 | 185 => 3600.0,
                65 => 18900.0,
                84 => 2700.0,
                10 => 6326.0,
                184 => 10800.0,
                186 => 1800.0,
                _ => 5400.0,
            });
            match kind {
                9 => vec![unit(x) * w / s],
                65 => vec![unit(21600.0 - x)],
                _ => vec![unit(x)],
            }
        }
        5 => vec![unit(a(0).unwrap_or(10800.0))],
        7 | 8 => vec![unit(a(0).unwrap_or(5400.0)) * w / s],
        22 => vec![unit(a(0).unwrap_or(5400.0)) * h / s],
        15 | 55 => vec![unit(21600.0 - a(0).unwrap_or(16200.0)) * w / s],
        13 | 94 | 93 => vec![
            unit(2.0 * (10800.0 - a(1).unwrap_or(5400.0))),
            unit(21600.0 - a(0).unwrap_or(16200.0)) * w / s,
        ],
        66 => vec![
            unit(2.0 * (10800.0 - a(1).unwrap_or(5400.0))),
            unit(a(0).unwrap_or(5400.0)) * w / s,
        ],
        67 => vec![
            unit(2.0 * (10800.0 - a(1).unwrap_or(5400.0))),
            unit(21600.0 - a(0).unwrap_or(16200.0)) * h / s,
        ],
        68 => vec![
            unit(2.0 * (10800.0 - a(1).unwrap_or(5400.0))),
            unit(a(0).unwrap_or(5400.0)) * h / s,
        ],
        69 => vec![
            unit(2.0 * (10800.0 - a(1).unwrap_or(5400.0))),
            unit(a(0).unwrap_or(4320.0)) * w / s,
        ],
        70 => vec![
            unit(2.0 * (10800.0 - a(0).unwrap_or(5400.0))),
            unit(a(1).unwrap_or(4320.0)) * h / s,
        ],
        17 | 61 | 62 | 63 | 106 => {
            let mut v = vec![
                unit(a(0).unwrap_or(1350.0) - 10800.0),
                unit(a(1).unwrap_or(25920.0) - 10800.0),
            ];
            if matches!(kind, 17 | 62) {
                v.push(16667.0);
            }
            v
        }
        58 | 59 | 60 | 92 | 187 => vec![unit(10800.0 - a(0).unwrap_or(2700.0))],
        34 | 38 => vec![unit(a(0).unwrap_or(10800.0))],
        35 | 36 | 39 | 40 => (0..3).map_while(|i| a(i).map(unit)).collect(),
        // 两头、四面都有箭头的标注：方框的大小、箭头多长、半个箭头多宽、杆多粗。
        81..=83 => {
            let (box_, long) = (a(0).unwrap_or(10395.0), a(1));
            let (across, along) = match kind {
                81 => (h / s, w / s),
                82 => (w / s, h / s),
                _ => (1.0, 1.0),
            };
            let d = if kind == 83 { 3999.0 } else { 5400.0 };
            vec![
                unit(a(3).unwrap_or(d)) * across,
                unit(a(2).unwrap_or(d)) * across,
                unit(long.unwrap_or(d)) * along,
                unit(box_),
            ]
        }
        // 先是杆的粗细，再是半个箭头的宽，再是箭头的长。
        89 => vec![
            unit(a(2).unwrap_or(5400.0)),
            unit(a(1).unwrap_or(5400.0)),
            unit(a(0).unwrap_or(5400.0)),
        ],
        // 环形箭头：起止的角度和内圈的半径。
        99 => {
            let turn = |i: u16, d: f64| (a(i).unwrap_or(d) / 65536.0).rem_euclid(360.0) * 60000.0;
            let thick = unit(10800.0 - a(2).unwrap_or(5400.0));
            vec![
                thick,
                1_800_000.0,
                turn(1, 0.0),
                turn(0, -180.0 * 65536.0),
                thick.min(25000.0),
            ]
        }
        85 | 86 => vec![unit(a(0).unwrap_or(1800.0)) * h / s],
        87 | 88 => vec![
            unit(a(0).unwrap_or(1800.0)) * h / s,
            unit(a(1).unwrap_or(10800.0)),
        ],
        // 引线：起点和终点的 x、y，新格式先写 y。
        47 | 41 | 44 | 50 | 178..=181 => match (a(0), a(1), a(2), a(3)) {
            (Some(x1), Some(y1), Some(x0), Some(y0)) => {
                vec![unit(y0), unit(x0), unit(y1), unit(x1)]
            }
            _ => Vec::new(),
        },
        48 | 42 | 45 | 51 => match (a(0), a(1), a(2), a(3), a(4), a(5)) {
            (Some(x2), Some(y2), Some(x1), Some(y1), Some(x0), Some(y0)) => {
                vec![unit(y0), unit(x0), unit(y1), unit(x1), unit(y2), unit(x2)]
            }
            _ => Vec::new(),
        },
        19 => {
            // 弧线的角度，16.16，从右边起顺时针。
            let f = |i: u16, d: f64| {
                ((a(i).map_or(d, |v| v / 65536.0)).rem_euclid(360.0) * 60000.0).round()
            };
            vec![f(0, 270.0), f(1, 0.0)]
        }
        _ => Vec::new(),
    };
    let one = v.len() == 1;
    v.iter()
        .enumerate()
        .map(|(i, v)| {
            format!(
                "<gd name=\"adj{}\" fmla=\"val {}\"/>",
                if one {
                    String::new()
                } else {
                    (i + 1).to_string()
                },
                v.round() as i64
            )
        })
        .collect()
}

/// 公式表：每条是一种运算和三个数，数可以是别的公式的结果、调节点或者画布的边。
fn guides(p: &Props<'_>, [l, t, r, b]: [i32; 4], room: (f64, f64)) -> Vec<f64> {
    let Some(d) = p.data(342) else {
        return Vec::new();
    };
    let n = usize::from(u16_at(d, 0).unwrap_or(0));
    let mut out: Vec<f64> = Vec::with_capacity(n);
    for i in 0..n {
        let at = 6 + i * 8;
        let Some(f) = u16_at(d, at) else { break };
        let v = |k: u16| {
            let raw = u16_at(d, at + 2 + usize::from(k) * 2).unwrap_or(0);
            if f & (0x2000 << k) == 0 {
                return f64::from(raw as i16);
            }
            match raw {
                320 => f64::from(l),
                321 => f64::from(t),
                322 => f64::from(r),
                323 => f64::from(b),
                327..=336 => p.get(raw).map_or(0.0, |v| f64::from(v as i32)),
                0x400..=0x47F => out.get(usize::from(raw - 0x400)).copied().unwrap_or(0.0),
                1276 => room.0,
                1277 => room.1,
                1278 => room.0 / 2.0,
                1279 => room.1 / 2.0,
                _ => 0.0,
            }
        };
        let (x, y, z) = (v(0), v(1), v(2));
        let turn = |a: f64| (a / 65536.0).to_radians();
        let g = match f & 0x1FFF {
            0 => x + y - z,
            1 => x * y / if z == 0.0 { 1.0 } else { z },
            2 => f64::midpoint(x, y),
            3 => x.abs(),
            4 => x.min(y),
            5 => x.max(y),
            6 => {
                if x > 0.0 {
                    y
                } else {
                    z
                }
            }
            7 => (x * x + y * y + z * z).sqrt(),
            8 => y.atan2(x).to_degrees() * 65536.0,
            9 => x * turn(y).sin(),
            10 => x * turn(y).cos(),
            11 => x * z.atan2(y).cos(),
            12 => x * z.atan2(y).sin(),
            13 => x.max(0.0).sqrt(),
            14 => x + (y - z) * 65536.0,
            15 => {
                if y == 0.0 {
                    0.0
                } else {
                    z * (1.0 - (x / y).powi(2)).max(0.0).sqrt()
                }
            }
            16 => x * turn(y).tan(),
            _ => 0.0,
        };
        out.push(if g.is_finite() { g } else { 0.0 });
    }
    out
}

/// 往轮廓里添线段。
#[derive(Default)]
pub struct Pen {
    pub out: String,
    pub at: (f64, f64),
    open: bool,
}

impl Pen {
    fn put(&mut self, tag: &str, points: &[(f64, f64)]) {
        self.out.push_str(&format!("<{tag}>"));
        for (x, y) in points {
            self.out
                .push_str(&format!("<pt x=\"{x:.0}\" y=\"{y:.0}\"/>"));
        }
        self.out.push_str(&format!("</{tag}>"));
        self.at = points.last().copied().unwrap_or(self.at);
        self.open = true;
    }
    pub fn go(&mut self, p: (f64, f64)) {
        self.put("moveTo", &[p]);
    }
    pub fn line(&mut self, p: (f64, f64)) {
        self.put(if self.open { "lnTo" } else { "moveTo" }, &[p]);
    }
    pub fn curve(&mut self, a: (f64, f64), b: (f64, f64), c: (f64, f64)) {
        self.put("cubicBezTo", &[a, b, c]);
    }
    pub fn quarter(&mut self, q: (f64, f64), flat: bool) {
        const K: f64 = 0.552_284_75;
        let p = self.at;
        let (dx, dy) = ((q.0 - p.0) * K, (q.1 - p.1) * K);
        if flat {
            self.curve((p.0 + dx, p.1), (q.0, q.1 - dy), q);
        } else {
            self.curve((p.0, p.1 + dy), (q.0 - dx, q.1), q);
        }
    }
    /// 椭圆弧，角度顺时针；`fresh` 是另起一笔，不和前面连上。
    pub fn arc(&mut self, c: (f64, f64), r: (f64, f64), from: f64, sweep: f64, fresh: bool) {
        let at = |a: f64| (c.0 + r.0 * a.cos(), c.1 + r.1 * a.sin());
        let (from, sweep) = (from.to_radians(), sweep.clamp(-360.0, 360.0).to_radians());
        if fresh {
            self.go(at(from));
        } else {
            self.line(at(from));
        }
        let n = (sweep.abs() / std::f64::consts::FRAC_PI_2).ceil().max(1.0);
        let step = sweep / n;
        let k = 4.0 / 3.0 * (step / 4.0).tan();
        for i in 0..n as usize {
            let (a, b) = (from + step * i as f64, from + step * (i + 1) as f64);
            let (p, q) = (at(a), at(b));
            let one = (p.0 - k * r.0 * a.sin(), p.1 + k * r.1 * a.cos());
            let two = (q.0 + k * r.0 * b.sin(), q.1 - k * r.1 * b.cos());
            self.curve(one, two, q);
        }
    }
}

impl Pen {
    pub fn close(&mut self) {
        self.out.push_str("<close/>");
    }
    /// 椭圆弧：外框的两角、起点和终点的方向。
    pub fn sweep(&mut self, [a, b, p, q]: [(f64, f64); 4], clockwise: bool, fresh: bool) {
        let c = (f64::midpoint(a.0, b.0), f64::midpoint(a.1, b.1));
        let r = ((b.0 - a.0).abs() / 2.0, (b.1 - a.1).abs() / 2.0);
        let at = |p: (f64, f64)| ((p.1 - c.1) * r.0).atan2((p.0 - c.0) * r.1).to_degrees();
        let (from, to) = (at(p), at(q));
        let sweep = if clockwise {
            (to - from).rem_euclid(360.0)
        } else {
            -(from - to).rem_euclid(360.0)
        };
        self.arc(c, r, from, if sweep == 0.0 { 360.0 } else { sweep }, fresh);
    }
    /// 二次曲线。
    pub fn bend(&mut self, c: (f64, f64), q: (f64, f64)) {
        let p = self.at;
        let two = |a: f64, b: f64| a + (b - a) * 2.0 / 3.0;
        self.curve(
            (two(p.0, c.0), two(p.1, c.1)),
            (two(q.0, c.0), two(q.1, c.1)),
            q,
        );
    }
}

/// 自由画的轮廓。
fn freeform(p: &Props<'_>, room: (f64, f64)) -> Option<String> {
    let d = p.data(325)?;
    let n = usize::from(u16_at(d, 0)?);
    let size = u16_at(d, 4)?;
    let points: Vec<(i32, i32)> = (0..n)
        .map_while(|i| {
            if size == 8 {
                Some((i32_at(d, 6 + i * 8)?, i32_at(d, 10 + i * 8)?))
            } else {
                Some((i16_at(d, 6 + i * 4)?.into(), i16_at(d, 8 + i * 4)?.into()))
            }
        })
        .collect();
    let g = |i: u16, d: i32| p.get(i).map_or(d, |v| v as i32);
    let (l, t, r, b) = (g(320, 0), g(321, 0), g(322, 21600), g(323, 21600));
    let guides = guides(p, [l, t, r, b], room);
    // 写成 0x80000000 加编号的，值在公式表里。
    let real = |v: i32| {
        if size == 8 && v as u32 & 0xFFFF_0000 == 0x8000_0000 {
            guides.get((v & 0xFFFF) as usize).map_or(0, |g| *g as i32)
        } else {
            v
        }
    };
    let points: Vec<(i32, i32)> = points
        .into_iter()
        .map(|(x, y)| (real(x), real(y)))
        .collect();
    // 没说画布多大的，按点的范围来。
    let reach = |f: fn(&(i32, i32)) -> i32| points.iter().map(f).max().unwrap_or(0);
    let size = if r > l && b > t {
        (r.saturating_sub(l), b.saturating_sub(t))
    } else {
        let side = |to: i32, from: i32| to.saturating_sub(from).max(1);
        (side(reach(|p| p.0), l), side(reach(|p| p.1), t))
    };
    let mut path = Pen::default();
    let mut it = points
        .iter()
        .map(|(x, y)| (f64::from(x.wrapping_sub(l)), f64::from(y.wrapping_sub(t))));
    let (mut no_fill, mut no_line) = (false, false);
    let segments: Vec<u16> = match p.data(326) {
        Some(s) => (0..usize::from(u16_at(s, 0)?))
            .map_while(|i| u16_at(s, 6 + i * 2))
            .collect(),
        // 没写线段的，就是一条折线。
        None => std::iter::once(0x4000)
            .chain(std::iter::repeat_n(1, points.len().saturating_sub(1)))
            .chain(
                // 0 线、1 闭合的线、2 曲线、3 闭合的曲线。
                matches!(g(324, 1), 1 | 3).then_some(0x6000),
            )
            .collect(),
    };
    for s in segments {
        let count = usize::from(s & 0x1FFF).max(1);
        match s >> 13 {
            0 => {
                for _ in 0..count {
                    let Some(q) = it.next() else { break };
                    path.line(q);
                }
            }
            1 => {
                for _ in 0..count {
                    let (Some(a), Some(b), Some(c)) = (it.next(), it.next(), it.next()) else {
                        break;
                    };
                    path.curve(a, b, c);
                }
            }
            2 => {
                let Some(q) = it.next() else { break };
                path.go(q);
            }
            3 => path.close(),
            4 => {}
            5 => {
                let mut left = usize::from(s & 0xFF);
                match s >> 8 & 0x1F {
                    // 圆心、半径、起止角度。
                    k @ 1..=2 => {
                        while left >= 3
                            && let (Some(c), Some(r), Some(a)) = (it.next(), it.next(), it.next())
                        {
                            path.arc(
                                c,
                                r,
                                (a.0 + f64::from(l)) / 65536.0,
                                (a.1 + f64::from(t)) / 65536.0,
                                k == 2,
                            );
                            left -= 3;
                        }
                    }
                    // 外框的两角、起点和终点的方向。
                    k @ 3..=6 => {
                        while left >= 4
                            && let (Some(a), Some(b), Some(p), Some(q)) =
                                (it.next(), it.next(), it.next(), it.next())
                        {
                            path.sweep([a, b, p, q], k >= 5, k % 2 == 0);
                            left -= 4;
                        }
                    }
                    // 四分之一个椭圆，横着起步和竖着起步轮流来。
                    k @ 7..=8 => {
                        for i in 0..left {
                            let Some(q) = it.next() else { break };
                            path.quarter(q, (i % 2 == 0) == (k == 7));
                        }
                    }
                    9 => {
                        while left >= 2
                            && let (Some(c), Some(q)) = (it.next(), it.next())
                        {
                            path.bend(c, q);
                            left -= 2;
                        }
                    }
                    0x0A => no_fill = true,
                    0x0B => no_line = true,
                    _ => {
                        let _ = it.by_ref().take(left).count();
                    }
                }
            }
            _ => {}
        }
    }
    let path = path.out;
    if path.is_empty() {
        return None;
    }
    let a = format!(
        "{}{}",
        if no_fill { " fill=\"none\"" } else { "" },
        if no_line { " stroke=\"0\"" } else { "" }
    );
    Some(format!(
        "<custGeom><avLst/><gdLst/><pathLst><path w=\"{}\" h=\"{}\"{a}>{path}</path></pathLst></custGeom>",
        size.0, size.1
    ))
}

/// 放在哪、转多少、翻不翻。竖着转了 90 度左右的，写的是转完以后的框。
///
/// 老格式是先转再翻，新的写法是先翻再转：只往一个方向翻过的，角度要反过来。
pub fn xfrm(s: &Shape<'_>, [x, y, w, h]: [f64; 4]) -> (String, f64, f64) {
    let turn = s.turn();
    let on_side = (45.0..135.0).contains(&turn) || (225.0..315.0).contains(&turn);
    let (x, y, w, h) = if on_side {
        (x + (w - h) / 2.0, y + (h - w) / 2.0, h, w)
    } else {
        (x, y, w, h)
    };
    let once = (s.flags & 0x40 != 0) != (s.flags & 0x80 != 0);
    let turn = if once {
        (-turn).rem_euclid(360.0)
    } else {
        turn
    };
    let mut a = String::new();
    if turn != 0.0 {
        a.push_str(&format!(" rot=\"{}\"", (turn * 60000.0).round() as i64));
    }
    if s.flags & 0x40 != 0 {
        a.push_str(" flipH=\"1\"");
    }
    if s.flags & 0x80 != 0 {
        a.push_str(" flipV=\"1\"");
    }
    let t = format!(
        "<xfrm{a}><off x=\"{}\" y=\"{}\"/><ext cx=\"{}\" cy=\"{}\"/></xfrm>",
        x.round() as i64,
        y.round() as i64,
        w.round().max(0.0) as i64,
        h.round().max(0.0) as i64
    );
    (t, w, h)
}

/// 文字竖着排的写法。
pub fn upright(p: &Props<'_>) -> &'static str {
    match p.get(136).unwrap_or(0) {
        1 | 5 => " vert=\"eaVert\"",
        2 => " vert=\"vert270\"",
        3 => " vert=\"vert\"",
        _ => "",
    }
}

fn body(p: &Props<'_>) -> String {
    let side = |id: u16, d: u32| p.get(id).unwrap_or(d) as i32;
    let anchor = match p.get(135).unwrap_or(0) {
        1 => "ctr\" anchorCtr=\"0",
        2 | 6 => "b\" anchorCtr=\"0",
        3 => "t\" anchorCtr=\"1",
        4 => "ctr\" anchorCtr=\"1",
        5 | 7 => "b\" anchorCtr=\"1",
        _ => "t\" anchorCtr=\"0",
    };
    let vert = upright(p);
    format!(
        "<bodyPr lIns=\"{}\" tIns=\"{}\" rIns=\"{}\" bIns=\"{}\" anchor=\"{anchor}\" wrap=\"{}\"{vert}>{}</bodyPr>",
        side(129, 91440),
        side(130, 45720),
        side(131, 91440),
        side(132, 45720),
        if p.get(133) == Some(2) {
            "none"
        } else {
            "square"
        },
        if p.flag(191, 1).unwrap_or(false) {
            "<spAutoFit/>"
        } else {
            ""
        }
    )
}

/// 艺术字：字拉到占满整个框，按种类弯。
fn word_art(kind: u16, p: &Props<'_>, h: f64, host: &mut dyn Host) -> Option<String> {
    let t = p.text(192)?;
    let lines: Vec<&str> = t.split(['\r', '\n', '\u{b}']).collect();
    let size = (h / EMU / lines.len() as f64 / 1.25).clamp(1.0, 400.0);
    let font = p
        .text(197)
        .map(|f| {
            format!(
                "<latin typeface=\"{0}\"/><ea typeface=\"{0}\"/>",
                escape(&f)
            )
        })
        .unwrap_or_default();
    let on = |bit| p.flag(255, bit).unwrap_or(false);
    let paint = format!("{}{}", line(p, false, host), fill(p, host));
    let attrs = format!(
        "{}{}",
        if on(5) { " b=\"1\"" } else { "" },
        if on(4) { " i=\"1\"" } else { "" }
    );
    let adjust: Vec<Option<f64>> = (0..2)
        .map(|i| p.get(327 + i).map(|v| f64::from(v as i32)))
        .collect();
    let (name, list) = bend::old(kind, &adjust).unwrap_or(("textPlain", Vec::new()));
    let list: String = list
        .iter()
        .map(|(n, v)| format!("<gd name=\"{n}\" fmla=\"val {v}\"/>"))
        .collect();
    let warp = format!(
        "<bodyPr lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\" anchor=\"ctr\" wrap=\"none\"><prstTxWarp prst=\"{name}\" full=\"1\"><avLst>{list}</avLst></prstTxWarp></bodyPr>"
    );
    Some(
        std::iter::once(warp)
            .chain(lines
            .iter()
            .map(|l| format!("<p><pPr algn=\"ctr\"/><r><rPr sz=\"{}\"{attrs}>{paint}{font}</rPr><t>{}</t></r></p>", (size * 100.0) as i64, escape(l))))
            .collect(),
    )
}

/// 形状换成 `<sp>`、`<pic>`、`<grpSp>`。`at` 是位置和大小（EMU，或组里的单位）。
pub fn draw(s: &Shape<'_>, at: [f64; 4], host: &mut dyn Host, out: &mut String) {
    draw_deep(s, at, 1.0, host, out, 0);
}

/// `real` 是一个坐标单位合多少 EMU。
fn draw_deep(
    s: &Shape<'_>,
    at: [f64; 4],
    real: f64,
    host: &mut dyn Host,
    out: &mut String,
    deep: u32,
) {
    if s.hidden() || deep > 30 {
        return;
    }
    if host.object(s, at, out) {
        return;
    }
    let own = |n: u16| s.props.text(n).map(|n| escape(&n)).unwrap_or_default();
    // 名字和替代文字。
    let name = format!("name=\"{}\" descr=\"{}\"", own(896), own(897));
    let mark = host.mark(s);
    let (place, w, h) = xfrm(s, at);
    if let Some(g) = &s.group {
        let [l, t, r, b] = g.0.map(f64::from);
        let head = place.trim_end_matches("</xfrm>");
        out.push_str(&format!(
            "<grpSp><nvGrpSpPr><cNvPr id=\"{}\" {name}/><cNvGrpSpPr/><nvPr>{mark}</nvPr></nvGrpSpPr><grpSpPr>{head}<chOff x=\"{l}\" y=\"{t}\"/><chExt cx=\"{}\" cy=\"{}\"/></xfrm></grpSpPr>",
            s.id,
            (r - l).max(0.0),
            (b - t).max(0.0)
        ));
        let k = real * w / (r - l).max(1.0);
        for c in &g.1 {
            let Some([l, t, r, b]) = c.child.map(|c| c.map(f64::from)) else {
                continue;
            };
            draw_deep(
                c,
                [l.min(r), t.min(b), (r - l).abs(), (b - t).abs()],
                k,
                host,
                out,
                deep + 1,
            );
        }
        out.push_str("</grpSp>");
        return;
    }
    let p = host.base(s);
    let art = (24..=31).contains(&s.kind) || (136..=175).contains(&s.kind);
    let shape = if s.kind == 0 || p.data(325).is_some() {
        freeform(&p, (at[2], at[3]))
    } else {
        None
    };
    let shape = shape.unwrap_or_else(|| outline(s.kind, &p, w, h));
    if let (75, Some(i)) = (s.kind, p.get(260).filter(|i| *i > 0)) {
        // 图片读不出来的，写一个找不到的编号，画的时候会说明。
        let id = host.picture(i).unwrap_or_else(|| "lost".to_owned());
        let cut = |i: u16| (p.fixed(i).unwrap_or(0.0) * 1e5).round() as i64;
        let mut change = String::new();
        if let (c, b) = (p.fixed(264).unwrap_or(1.0), p.fixed(265).unwrap_or(0.0))
            && ((c - 1.0).abs() > 0.01 || b.abs() > 0.01)
        {
            let c = if c <= 1.0 { c - 1.0 } else { 1.0 - 1.0 / c };
            change = format!(
                "<lum bright=\"{}\" contrast=\"{}\"/>",
                (b * 2.0 * 1e5) as i64,
                (c * 1e5) as i64
            );
        }
        if p.flag(319, 1) == Some(true) {
            change.push_str("<biLevel thresh=\"50000\"/>");
        } else if p.flag(319, 2) == Some(true) {
            change.push_str("<grayscl/>");
        }
        if let Some(c) = p.get(263).filter(|c| c >> 24 == 0) {
            let c = hex([c as u8, (c >> 8) as u8, (c >> 16) as u8]);
            change.push_str(&format!("<clrChange><clrFrom><srgbClr val=\"{c}\"/></clrFrom><clrTo><srgbClr val=\"{c}\"><alpha val=\"0\"/></srgbClr></clrTo></clrChange>"));
        }
        let back = if p.flag(447, 4) == Some(true) {
            fill(&p, host)
        } else {
            String::new()
        };
        let edge = if p.flag(511, 3) == Some(true) {
            line(&p, false, host)
        } else {
            String::new()
        };
        out.push_str(&format!(
            "<pic><nvPicPr><cNvPr id=\"{}\" {name}/><cNvPicPr/><nvPr>{mark}</nvPr></nvPicPr><blipFill><blip r:embed=\"{id}\">{change}</blip><srcRect l=\"{}\" t=\"{}\" r=\"{}\" b=\"{}\"/><stretch><fillRect/></stretch></blipFill><spPr>{place}{shape}{back}{edge}{}</spPr></pic>",
            s.id,
            cut(258),
            cut(256),
            cut(259),
            cut(257),
            shadow(&p, host)
        ));
        return;
    }
    let is_line = matches!(s.kind, 20 | 32..=40);
    let words = if art {
        word_art(s.kind, &p, h * real, host)
    } else {
        host.text(s)
    };
    let (paint, edge) = match (art, s.kind) {
        (true, _) => ("<noFill/>".into(), "<ln><noFill/></ln>".into()),
        // 没有图片可画的图片框，不要露出一个白方块。
        (_, 75 | 201) => ("<noFill/>".to_owned(), line(&p, false, host)),
        _ if is_line => ("<noFill/>".to_owned(), line(&p, true, host)),
        _ => (fill(&p, host), line(&p, true, host)),
    };
    let tag = if is_line && words.is_none() {
        ("cxnSp", "nvCxnSpPr", "cNvCxnSpPr")
    } else {
        ("sp", "nvSpPr", "cNvSpPr")
    };
    out.push_str(&format!(
        "<{0}><{1}><cNvPr id=\"{2}\" {name}/><{3}/><nvPr>{mark}</nvPr></{1}><spPr>{place}{shape}{paint}{edge}{4}</spPr>",
        tag.0,
        tag.1,
        s.id,
        tag.2,
        effects(&p, (w, h), host)
    ));
    if let Some(t) = words {
        let b = if art { String::new() } else { body(&p) };
        out.push_str(&if host.word() && !art {
            format!("<txbx><txbxContent>{t}</txbxContent></txbx>{b}")
        } else {
            format!("<txBody>{b}{t}</txBody>")
        });
    }
    out.push_str(&format!("</{}>", tag.0));
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Plain;
    impl Host for Plain {
        fn color(&self, _: u32) -> [u8; 3] {
            [1, 2, 3]
        }
        fn picture(&mut self, _: u32) -> Option<String> {
            None
        }
        fn text(&mut self, _: &Shape<'_>) -> Option<String> {
            None
        }
    }

    #[test]
    fn colors() {
        assert_eq!(color(0x00FF_8040, 0, &Plain), [0x40, 0x80, 0xFF]);
        assert_eq!(color(0x0800_0009, 0, &Plain), [1, 2, 3]);
        // 填充色调暗一半。
        assert_eq!(color(0x1080_01F0, 0x00C8_C8C8, &Plain), [100, 100, 100]);
    }

    #[test]
    fn reads_a_shape() {
        let mut fsp = vec![0x32, 0x00, 0x0A, 0xF0, 8, 0, 0, 0];
        fsp.extend([1, 4, 0, 0, 0, 0x0A, 0, 0]);
        let mut opt = vec![0x13, 0x00, 0x0B, 0xF0, 6, 0, 0, 0];
        opt.extend(385u16.to_le_bytes());
        opt.extend(0x0000_00FFu32.to_le_bytes());
        let body = [fsp, opt].concat();
        let mut sp = vec![0x0F, 0, 4, 0xF0];
        sp.extend((body.len() as u32).to_le_bytes());
        sp.extend(body);
        let r = records(&sp);
        let s = one(&r[0], &mut (0, 0));
        assert_eq!((s.kind, s.id), (3, 1025));
        let mut out = String::new();
        draw(&s, [0.0, 0.0, 100.0, 50.0], &mut Plain, &mut out);
        assert!(
            out.contains("prst=\"ellipse\"") && out.contains("FF0000"),
            "{out}"
        );
        assert!(crate::office::xml::parse(&out).is_some());
    }

    /// 两盏灯都放在原点的，和没写灯光的一样；放在别处的照写的来。
    #[test]
    fn lamps_at_the_origin_are_none() {
        let of = |at: Option<u32>| {
            let mut p = Props::default();
            p.put(703, 0x000F_000C, &[]);
            if let Some(x) = at {
                for id in [722, 723, 724, 725, 727, 728, 729] {
                    p.put(id, if id == 723 { x } else { 0 }, &[]);
                }
            }
            extrusion(&p, (100.0, 100.0), &Plain)
        };
        assert!(of(None).contains("levels="));
        assert_eq!(of(None), of(Some(0)));
        assert_ne!(of(None), of(Some(5000)));
    }

    /// 渐变的起止颜色和方向。
    #[test]
    fn gradients_run_the_right_way() {
        let of = |kind: u32, angle: i32, focus: i32| {
            let mut p = Props::default();
            p.put(384, kind, &[]);
            p.put(385, 0x00_00FF, &[]);
            p.put(387, 0xFF_0000, &[]);
            p.put(395, (angle * 65536) as u32, &[]);
            p.put(396, focus as u32, &[]);
            let x = crate::office::xml::parse(&fill(&p, &mut Plain)).unwrap();
            let list: String = x
                .kid("gsLst")
                .unwrap()
                .all("gs")
                .map(|g| match g.kid("srgbClr").and_then(|c| c.at("val")) {
                    Some("FF0000") => 'a',
                    _ => 'b',
                })
                .collect();
            let way = x.kid("lin").and_then(|l| l.num("ang"));
            (list, way.map(|a| a / 60000.0))
        };
        // 焦点是 0，第二种颜色在上面；是 100，第一种在上面。
        assert_eq!(of(7, 0, 0), ("ba".into(), Some(90.0)));
        assert_eq!(of(7, 0, 100), ("ab".into(), Some(90.0)));
        // 负的角度：第一种颜色在左边（从右往左数）。
        assert_eq!(of(7, -90, 100), ("ba".into(), Some(180.0)));
        assert_eq!(of(7, 90, 0), ("ba".into(), Some(0.0)));
        // 焦点在中间，走到头再折回来。
        assert_eq!(of(7, 0, 50).0, "abba");
        assert_eq!(of(7, -90, 50).0, "baab");
        // 从中心散开的，第一站是中心，和角度无关。
        assert_eq!(of(6, 0, 0), ("ba".into(), None));
        assert_eq!(of(6, -90, 100), ("ab".into(), None));
    }

    /// 图片直接写在属性里的，也用得上；画立体的，写成三维格式。
    #[test]
    fn fills_and_solids_are_carried_over() {
        struct Keeps(Vec<Blip>);
        impl Host for Keeps {
            fn color(&self, _: u32) -> [u8; 3] {
                [0; 3]
            }
            fn picture(&mut self, _: u32) -> Option<String> {
                None
            }
            fn embed(&mut self, b: Blip) -> Option<String> {
                self.0.push(b);
                Some("own".into())
            }
            fn text(&mut self, _: &Shape<'_>) -> Option<String> {
                None
            }
        }
        let mut png = vec![0x00, 0x6E, 0x1E, 0xF0, 20, 0, 0, 0];
        png.extend([7; 17]);
        png.extend([1, 2, 3]);
        let mut p = Props::default();
        p.put(384, 3, &[]);
        p.put(390, png.len() as u32, &png);
        let mut host = Keeps(Vec::new());
        let s = fill(&p, &mut host);
        assert!(
            s.contains("r:embed=\"own\"") && s.contains("<stretch>"),
            "{s}"
        );
        assert_eq!(
            (host.0[0].ext, &host.0[0].bytes[..]),
            ("png", &[1, 2, 3][..])
        );

        assert_eq!(effects(&p, (1.0, 1.0), &Plain), "");
        p.put(703, 0xA_000A, &[]);
        p.put(647, 0x00_00C0, &[]);
        p.put(645, 25400, &[]);
        let s = effects(&p, (1.0, 1.0), &Plain);
        assert!(
            s.contains("extrusionH=\"25400\"") && s.contains("C00000"),
            "{s}"
        );
    }

    #[test]
    fn a_picture_that_cannot_be_read_still_has_a_place() {
        let mut s = Shape {
            kind: 75,
            ..Shape::default()
        };
        let mut opt = 260u16.to_le_bytes().to_vec();
        opt.extend(1u32.to_le_bytes());
        let mut rec = vec![0x13, 0x00, 0x0B, 0xF0, 6, 0, 0, 0];
        rec.extend(opt);
        s.props.read(&records(&rec)[0]);
        let mut out = String::new();
        draw(&s, [0.0, 0.0, 100.0, 50.0], &mut Plain, &mut out);
        let r = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
        let whole = format!("<g xmlns:r=\"{r}\">{out}</g>");
        let e = crate::office::xml::parse(&whole).unwrap();
        let pic = e.kid("pic").unwrap();
        assert!(crate::office::shapes::names_picture(pic), "{out}");
        // 没指定图片的空框，不算缺图。
        s.props = Default::default();
        let mut out = String::new();
        draw(&s, [0.0, 0.0, 100.0, 50.0], &mut Plain, &mut out);
        assert!(!out.contains("blipFill"), "{out}");
    }
}
