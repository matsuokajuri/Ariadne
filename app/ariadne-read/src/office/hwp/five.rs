//! 二进制的 .hwp：复合文件里几条流，流里一条条记录，记录有层次。

use std::io::Read;

use aes::Aes128;
use aes::cipher::{Array, BlockCipherDecrypt, KeyInit};
use specular_cfb::Cfb;
use specular_decode::DecodeError;

use super::{
    Bin, Bit, Bullet, Cell, CharLook, Columns, Count, Counted, Doc, Edge, Form, Frame, Image,
    Level, Line, Listed, NoteLook, Object, Page, PageNumber, Paint, Para, ParaLook, Pen, Rgb,
    Shape, Spot, Step, Table, Tabs, Thing, Way, What, Words, counting, smooth, stroke, thick,
};

const SIGN: &[u8] = b"HWP Document File";
/// 解开以后最多这么大。
const MOST: u64 = 1 << 30;
/// 表格套表格最多几层。
const DEEPEST: usize = 40;

/// 一格一格往后读；读过头的都当作 0，残缺的记录也能认出前面的。
struct Cur<'a> {
    d: &'a [u8],
    at: usize,
}

impl<'a> Cur<'a> {
    fn new(d: &'a [u8]) -> Self {
        Cur { d, at: 0 }
    }
    fn take<const N: usize>(&mut self) -> [u8; N] {
        let v = self.d.get(self.at..self.at + N);
        self.at += N;
        v.and_then(|v| v.try_into().ok()).unwrap_or([0; N])
    }
    fn skip(&mut self, n: usize) {
        self.at = self.at.saturating_add(n);
    }
    fn left(&self) -> usize {
        self.d.len().saturating_sub(self.at)
    }
    fn u8(&mut self) -> u8 {
        self.take::<1>()[0]
    }
    fn i8(&mut self) -> i8 {
        self.u8() as i8
    }
    fn u16(&mut self) -> u16 {
        u16::from_le_bytes(self.take())
    }
    fn i16(&mut self) -> i16 {
        self.u16() as i16
    }
    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.take())
    }
    fn i32(&mut self) -> i32 {
        self.u32() as i32
    }
    /// 长度：文件里是七千二百分之一英寸。
    fn long(&mut self) -> f64 {
        f64::from(self.i32()) / 100.0
    }
    fn short(&mut self) -> f64 {
        f64::from(self.u16()) / 100.0
    }
    fn point(&mut self) -> (f64, f64) {
        (self.long(), self.long())
    }
    fn letter(&mut self) -> Option<char> {
        char::from_u32(self.u16().into()).filter(|c| *c != '\0')
    }
    fn text(&mut self) -> String {
        let n = usize::from(self.u16()).min(self.left() / 2);
        let v: Vec<u16> = (0..n).map(|_| self.u16()).collect();
        String::from_utf16_lossy(&v)
    }
    /// 颜色；最高一字节不是 0 的是“没有”。
    fn ink(&mut self) -> Option<Rgb> {
        let [r, g, b, x] = self.take();
        (x == 0).then_some([r, g, b])
    }
    fn rgb(&mut self) -> Rgb {
        let [r, g, b, _] = self.take();
        [r, g, b]
    }
    fn edge(&mut self) -> Edge {
        let (kind, width) = (self.u8(), self.u8());
        Edge {
            kind: stroke(kind.into()),
            width: thick(width),
            color: self.rgb(),
        }
    }
}

struct Rec<'a> {
    tag: u16,
    d: &'a [u8],
    kids: Vec<Rec<'a>>,
}

/// 一条流里的记录，按层次套好。
fn records(d: &[u8]) -> Vec<Rec<'_>> {
    let mut flat = Vec::new();
    let mut at = 0;
    while let Some(h) = d.get(at..at + 4) {
        let h = u32::from_le_bytes([h[0], h[1], h[2], h[3]]);
        at += 4;
        let mut n = (h >> 20) as usize;
        if n == 0xFFF {
            let Some(v) = d.get(at..at + 4) else { break };
            n = u32::from_le_bytes([v[0], v[1], v[2], v[3]]) as usize;
            at += 4;
        }
        let end = at.saturating_add(n).min(d.len());
        flat.push(((h & 0x3FF) as u16, (h >> 10 & 0x3FF) as usize, &d[at..end]));
        at = end;
    }
    let mut i = 0;
    nest(&flat, &mut i, 0, 0)
}

fn nest<'a>(
    flat: &[(u16, usize, &'a [u8])],
    i: &mut usize,
    level: usize,
    deep: usize,
) -> Vec<Rec<'a>> {
    let mut out: Vec<Rec<'a>> = Vec::new();
    while let Some(&(tag, at, d)) = flat.get(*i) {
        if at < level {
            break;
        }
        if at > level
            && deep < 200
            && let Some(last) = out.last_mut()
        {
            last.kids = nest(flat, i, at, deep + 1);
            continue;
        }
        *i += 1;
        out.push(Rec {
            tag,
            d,
            kids: Vec::new(),
        });
    }
    out
}

fn inflate(d: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    // 尾巴坏了的，留下已经解开的。
    let _ = flate2::read::DeflateDecoder::new(d)
        .take(MOST)
        .read_to_end(&mut out);
    out
}

pub fn sniff(b: &[u8]) -> bool {
    specular_cfb::sniff(b)
        && Cfb::open(b).is_ok_and(|f| f.read("FileHeader").is_ok_and(|h| h.starts_with(SIGN)))
}

/// 第一条记录里藏着钥匙：前四个字节是种子，后面按种子搅乱过。这个办法写在公开的格式说明里。
fn unwrap(d: &[u8]) -> Option<(u16, Vec<u8>)> {
    let head = u32::from_le_bytes(d.get(..4)?.try_into().ok()?);
    if head & 0x3FF != 0x1C || head >> 20 != 256 {
        return None;
    }
    let mut key: [u8; 256] = d.get(4..260)?.try_into().ok()?;
    let mut seed = u32::from_le_bytes([key[0], key[1], key[2], key[3]]);
    let from = 4 + (seed & 0xF) as usize;
    let mut roll = || {
        seed = seed.wrapping_mul(214_013).wrapping_add(2_531_011);
        seed >> 16 & 0x7FFF
    };
    let (mut mask, mut left) = (0, 0);
    for (i, b) in key.iter_mut().enumerate() {
        if left == 0 {
            mask = roll() as u8;
            left = (roll() & 0xF) + 1;
        }
        if i >= 4 {
            *b ^= mask;
        }
        left -= 1;
    }
    let rules = u16::from_le_bytes([key[from + 80], key[from + 81]]);
    let aes = Aes128::new_from_slice(&key[from..from + 16]).ok()?;
    let mut out = d[260..].to_vec();
    out.truncate(out.len() / 16 * 16);
    for b in out.as_chunks_mut::<16>().0 {
        let mut a = Array::from(*b);
        aes.decrypt_block(&mut a);
        b.copy_from_slice(&a);
    }
    Some((rules, out))
}

pub fn forbids_copying(b: &[u8]) -> bool {
    let Some(file) = specular_cfb::sniff(b).then(|| Cfb::open(b).ok()).flatten() else {
        return false;
    };
    let shut = file
        .read("FileHeader")
        .is_ok_and(|h| h.starts_with(SIGN) && h.get(36).is_some_and(|f| f & 4 != 0));
    shut && file
        .read("ViewText/Section0")
        .ok()
        .and_then(|d| unwrap(&d))
        .is_some_and(|(r, _)| r & 1 != 0)
}

pub fn read(b: &[u8]) -> Result<Doc, DecodeError> {
    let broken = || DecodeError::Malformed("not a Hangul document".into());
    let file = Cfb::open(b).map_err(|_| broken())?;
    let head = file.read("FileHeader").map_err(|_| broken())?;
    let flags = Cur {
        d: &head[..],
        at: 36,
    }
    .u32();
    // 打开密码，或者证书、版权保护。
    if flags & 0x2 != 0 {
        return Err(crate::told(t!(
            "此 HWP 文档设有打开密码，其加密方式未公开，无法打开"
        )));
    }
    if flags & (0x10 | 0x100 | 0x400) != 0 {
        return Err(crate::told(t!("此 HWP 文档受版权保护或证书加密，无法打开")));
    }
    let packed = flags & 1 != 0;
    let open = |d: &[u8]| {
        if packed { inflate(d) } else { d.to_vec() }
    };
    let info = file.read("DocInfo").map_err(|_| broken())?;
    let info = open(&info);
    let mut r = Reader {
        file: &file,
        packed,
        doc: Doc::default(),
        deep: 0,
    };
    r.info(&records(&info));
    for i in 0.. {
        let text = if flags & 4 != 0 {
            let Ok(d) = file.read(&format!("ViewText/Section{i}")) else {
                break;
            };
            let Some((_, d)) = unwrap(&d) else {
                return Err(broken());
            };
            open(&d)
        } else {
            let Ok(d) = file.read(&format!("BodyText/Section{i}")) else {
                break;
            };
            open(&d)
        };
        let paras = r.paras(&records(&text));
        r.doc.sections.push(paras);
    }
    if r.doc.sections.iter().all(Vec::is_empty) {
        return Err(broken());
    }
    Ok(r.doc)
}

struct Reader<'a> {
    file: &'a Cfb<'a>,
    packed: bool,
    doc: Doc,
    deep: usize,
}

/// 名字叫作 `secd` 的，文件里倒着放。
fn name(d: &[u8]) -> [u8; 4] {
    let mut n: [u8; 4] = Cur::new(d).take();
    n.reverse();
    n
}

/// 格子、文本框、页眉里的内容：一条说明，后面跟着几段。
fn lists<'a, 'b>(kids: &'b [Rec<'a>]) -> Vec<(&'b Rec<'a>, &'b [Rec<'a>])> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < kids.len() {
        i += 1;
        if kids[i - 1].tag != LIST {
            continue;
        }
        let from = i;
        while i < kids.len() && matches!(kids[i].tag, PARA) {
            i += 1;
        }
        out.push((&kids[from - 1], &kids[from..i]));
    }
    out
}

const PARA: u16 = 0x42;
const CTRL: u16 = 0x47;
const LIST: u16 = 0x48;
const COMPONENT: u16 = 0x4C;

fn align(n: u32) -> &'static str {
    match n {
        1 => "left",
        2 => "right",
        3 => "center",
        4 => "distribute",
        5 => "distributeSpace",
        _ => "both",
    }
}

/// 着重号。
fn dots(n: u32) -> &'static str {
    match n {
        0 => "",
        1 | 5 | 6 => "dot",
        2 => "circle",
        _ => "comma",
    }
}

/// 下划线的线型比边框的少一个“没有”。
fn under(n: u32) -> &'static str {
    match stroke(n + 1) {
        "thinThickSmallGap" | "thickThinSmallGap" | "thinThickThinSmallGap" => "double",
        "dashed" => "dash",
        s => s,
    }
}

impl Reader<'_> {
    fn info(&mut self, list: &[Rec<'_>]) {
        let mut counts = [0usize; 8];
        let mut faces = Vec::new();
        for r in flatten(list) {
            let mut c = Cur::new(r.d);
            match r.tag {
                0x10 => {
                    c.skip(2);
                    self.doc.start = c.u16().into();
                }
                0x11 => counts = std::array::from_fn(|_| c.u32() as usize),
                0x12 => {
                    let bin = self.bin(&mut c);
                    self.doc.bins.push(bin);
                }
                0x13 => {
                    c.skip(1);
                    faces.push(c.text());
                }
                0x14 => {
                    let f = self.frame(&mut c);
                    self.doc.frames.push(f);
                }
                0x15 => self.doc.chars.push(letters(&mut c)),
                0x16 => self.doc.tabs.push(tabs(&mut c)),
                0x17 => self.doc.numbers.push(levels(&mut c)),
                0x18 => self.doc.bullets.push(bullet(&mut c)),
                0x19 => self.doc.paras.push(paragraph(&mut c)),
                _ => {}
            }
        }
        let mut rest = faces.into_iter();
        for (i, f) in self.doc.faces.iter_mut().enumerate() {
            *f = rest.by_ref().take(counts[i + 1]).collect();
        }
    }

    fn bin(&self, c: &mut Cur<'_>) -> Bin {
        let attr = c.u16();
        if attr & 0xF == 0 {
            let (whole, near) = (c.text(), c.text());
            return Bin {
                data: Vec::new(),
                link: Some(if whole.is_empty() { near } else { whole }),
            };
        }
        let id = c.u16();
        let ext = if attr & 0xF == 1 {
            c.text()
        } else {
            "OLE".into()
        };
        let want = format!("BinData/BIN{id:04X}.{ext}");
        let raw = self
            .file
            .read(&want)
            .map(|d| d.into_owned())
            .unwrap_or_default();
        let packed = match attr >> 4 & 3 {
            1 => true,
            2 => false,
            _ => self.packed,
        };
        let data = if packed { inflate(&raw) } else { raw };
        // 嵌入对象前面有四个字节的长度。
        let data = match data.get(4..) {
            Some(d) if attr & 0xF == 2 && specular_cfb::sniff(d) => d.to_vec(),
            _ => data,
        };
        Bin { data, link: None }
    }

    fn frame(&self, c: &mut Cur<'_>) -> Frame {
        let attr = c.u16();
        let edges = std::array::from_fn(|_| c.edge());
        let slant = c.edge();
        Frame {
            edges,
            slash: attr >> 2 & 7 != 0,
            back: attr >> 5 & 7 != 0,
            slant,
            fill: paint(c),
        }
    }

    fn paras(&mut self, list: &[Rec<'_>]) -> Vec<Para> {
        if self.deep > DEEPEST {
            return Vec::new();
        }
        self.deep += 1;
        let v = list
            .iter()
            .filter(|r| r.tag == PARA)
            .map(|r| self.para(r))
            .collect();
        self.deep -= 1;
        v
    }

    fn para(&mut self, r: &Rec<'_>) -> Para {
        let mut c = Cur::new(r.d);
        c.skip(8);
        let look = usize::from(c.u16());
        c.skip(1);
        let breaks = c.u8();
        let of = |tag: u16| {
            r.kids
                .iter()
                .find(|k| k.tag == tag)
                .map_or(&[][..], |k| k.d)
        };
        // 从第几个字起换成哪种样子。
        let shapes: Vec<(usize, usize)> = of(0x44)
            .as_chunks::<8>()
            .0
            .iter()
            .map(|b| {
                let mut c = Cur::new(b);
                (c.u32() as usize, c.u32() as usize)
            })
            .collect();
        // 荧光笔盖着哪一段。
        let marks: Vec<(usize, usize, Rgb)> = of(0x46)
            .as_chunks::<12>()
            .0
            .iter()
            .filter(|b| b[11] == 2)
            .map(|b| {
                let mut c = Cur::new(b);
                (c.u32() as usize, c.u32() as usize, [b[8], b[9], b[10]])
            })
            .collect();
        let tall = {
            let d = of(0x45).as_chunks::<36>().0;
            d.first().zip(d.last()).map(|(a, b)| {
                let mut c = Cur { d: a, at: 4 };
                let top = c.long();
                let mut c = Cur { d: b, at: 4 };
                let (y, h) = (c.long(), c.long());
                c.skip(8);
                y + h + c.long() - top
            })
        };
        let units: Vec<u16> = of(0x43)
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| u16::from_le_bytes(*b))
            .collect();
        let mut ctrls = r.kids.iter().filter(|k| k.tag == CTRL);
        let look_at = |i: usize| {
            let k = shapes.partition_point(|s| s.0 <= i);
            shapes.get(k.saturating_sub(1)).map_or(0, |s| s.1)
        };
        let mark_at = |i: usize| marks.iter().find(|m| m.0 <= i && i < m.1).map(|m| m.2);
        let mut out = Para {
            look,
            breaks,
            tail: look_at(units.len().saturating_sub(1)),
            tall: tall.filter(|t| *t > 0.0 && *t < 1e5),
            ..Para::default()
        };
        let mut word: Vec<u16> = Vec::new();
        let mut from = 0;
        let flush = |word: &mut Vec<u16>, from: usize, out: &mut Para| {
            if !word.is_empty() {
                out.bits.push(Bit {
                    look: look_at(from),
                    what: What::Text(String::from_utf16_lossy(word)),
                    mark: mark_at(from),
                    change: None,
                });
                word.clear();
            }
        };
        let mut i = 0;
        while i < units.len() {
            let u = units[i];
            let plain = match u {
                24 => Some(0x2D),
                30 => Some(0xA0),
                31 => Some(0x2002),
                32.. => Some(u),
                _ => None,
            };
            if let Some(u) = plain {
                if !word.is_empty() && (look_at(i) != look_at(from) || mark_at(i) != mark_at(from))
                {
                    flush(&mut word, from, &mut out);
                }
                if word.is_empty() {
                    from = i;
                }
                word.push(u);
                i += 1;
                continue;
            }
            flush(&mut word, from, &mut out);
            let what = match u {
                9 => Some(What::Tab),
                10 => Some(What::Break),
                4 => Some(What::End),
                1..=3 | 11 | 12 | 14..=18 | 21..=23 => ctrls.next().and_then(|k| self.ctrl(k)),
                _ => None,
            };
            if let Some(what) = what {
                out.bits.push(Bit {
                    look: look_at(i),
                    what,
                    mark: None,
                    change: None,
                });
            }
            // 除了换行、换段这几个，控制字符都占八格。
            i += if matches!(u, 0 | 10 | 13 | 24..=31) {
                1
            } else {
                8
            };
        }
        flush(&mut word, from, &mut out);
        // 文字里没有标出来的，也不能丢。
        for k in ctrls {
            if let Some(what) = self.ctrl(k) {
                out.bits.push(Bit {
                    look: out.tail,
                    what,
                    mark: None,
                    change: None,
                });
            }
        }
        out
    }

    fn ctrl(&mut self, r: &Rec<'_>) -> Option<What> {
        let id = name(r.d);
        let mut c = Cur::new(r.d);
        c.skip(4);
        Some(match &id {
            b"secd" => What::Page(Box::new(self.page(&mut c, r))),
            b"cold" => What::Columns(columns(&mut c)),
            b"tbl " | b"gso " | b"eqed" => What::Object(Box::new(self.object(&mut c, r, &id)?)),
            b"head" | b"foot" => {
                let which = (c.u32() & 3) as u8;
                let vert = lists(&r.kids).first().map_or(0, |l| {
                    let mut c = Cur { d: l.0.d, at: 4 };
                    c.u32() >> 5 & 3
                });
                What::Head(&id == b"foot", which, vert as u8, self.inside(r))
            }
            b"fn  " | b"en  " => What::Note(&id == b"en  ", self.inside(r)),
            b"atno" => {
                let a = c.u32();
                let n = u32::from(c.u16());
                let own = c.letter();
                let mut side = || c.letter().map(String::from).unwrap_or_default();
                let (before, after) = (side(), side());
                What::Count(Count {
                    what: match a & 0xF {
                        0 => Counted::Page,
                        1 => Counted::Foot,
                        2 => Counted::End,
                        6 => Counted::Pages,
                        _ => Counted::Saved(n),
                    },
                    format: counting(a >> 4 & 0xFF),
                    own,
                    before,
                    after,
                    raise: a & 0x1000 != 0,
                })
            }
            b"nwno" => match c.u32() & 0xF {
                0 => What::Restart(c.u16().into()),
                _ => return None,
            },
            b"pghd" => What::Hide(c.u32()),
            b"pgnp" => {
                let a = c.u32();
                c.skip(4);
                let (b, d) = (c.letter(), c.letter());
                let dash = c.letter();
                What::PageNumber(PageNumber {
                    at: (a >> 8 & 0xF) as u8,
                    format: counting(a & 0xFF),
                    side: b.or(d).or(dash).map(String::from).unwrap_or_default(),
                })
            }
            b"bokm" => {
                // 名字存在参数里：一组一项，第一项是文字。
                let d = r.kids.iter().find(|k| k.tag == 0x57)?.d;
                let mut c = Cur { d, at: 10 };
                What::Mark(c.text())
            }
            b"tcps" => {
                let text = c.text();
                What::Ring(text, c.u8())
            }
            b"tdut" => What::Ruby(c.text(), c.text()),
            b"tcmt" => What::Remark(self.inside(r)),
            [b'%', kind @ ..] => {
                c.skip(5);
                let code = c.text();
                What::Begin(if kind == b"hlk" { target(&code) } else { None })
            }
            _ => return None,
        })
    }

    /// 头一条说明后面的那几段。
    fn inside(&mut self, r: &Rec<'_>) -> Vec<Para> {
        let list = lists(&r.kids);
        list.first().map(|l| self.paras(l.1)).unwrap_or_default()
    }

    fn page(&mut self, c: &mut Cur<'_>, r: &Rec<'_>) -> Page {
        let attr = c.u32();
        c.skip(6);
        let tab = c.long() / 2.0;
        let outline = usize::from(c.u16());
        let mut p = Page {
            // 位的先后和“这一页不显示”的一样。
            hide: attr & 0x3F,
            outline,
            tab,
            start: c.u16().into(),
            upright: attr >> 16 & 7 != 0,
            ..Page::default()
        };
        let mut borders = Vec::new();
        let mut notes = 0;
        for k in &r.kids {
            let mut c = Cur::new(k.d);
            match k.tag {
                0x49 => {
                    (p.width, p.height) = c.point();
                    (p.left, p.right) = c.point();
                    (p.top, p.bottom) = c.point();
                    (p.head, p.foot) = c.point();
                    p.gutter = c.long();
                    if c.u32() & 1 != 0 && p.width < p.height {
                        std::mem::swap(&mut p.width, &mut p.height);
                    }
                }
                0x4A if notes < 2 => {
                    p.notes[notes] = note(&mut c, notes);
                    notes += 1;
                }
                0x4B => {
                    let a = c.u32();
                    let pad = std::array::from_fn(|_| c.short());
                    borders.push((usize::from(c.u16()), a & 1 != 0, pad));
                }
                _ => {}
            }
        }
        // 依次是所有页、偶数页、奇数页；后两种一样的就不分。
        let same = borders.iter().all(|b| Some(b) == borders.first());
        p.borders = borders
            .into_iter()
            .take(if same { 1 } else { 3 })
            .enumerate()
            .map(|(i, b)| (i as u8, b.0, b.1, b.2))
            .collect();
        if p.borders.len() == 3 {
            p.borders.remove(0);
        }
        for (i, (_, paras)) in lists(&r.kids).into_iter().enumerate().take(3) {
            let v = self.paras(paras);
            p.masters.push((i as u8, v));
        }
        p
    }

    fn object(&mut self, c: &mut Cur<'_>, r: &Rec<'_>, id: &[u8; 4]) -> Option<Object> {
        let a = c.u32();
        let (y, x) = c.point();
        let (w, h) = c.point();
        let z = c.i32().into();
        let gap = std::array::from_fn(|_| c.short());
        c.skip(8);
        let spot = |from: u32, side: u32, off: f64| Spot {
            from: from as u8,
            side: side as u8,
            off,
        };
        let mut o = Object {
            inline: a & 1 != 0,
            x: spot(a >> 8 & 3, a >> 10 & 7, x),
            // 上下只能从纸、版心、段落量。
            y: spot(
                match a >> 3 & 3 {
                    2 => 3,
                    v => v,
                },
                a >> 5 & 7,
                y,
            ),
            w,
            h,
            z,
            gap,
            wrap: (a >> 21 & 7).min(3) as u8,
            flow: (a >> 24 & 3) as u8,
            caption: None,
            said: c.text(),
            what: Thing::Nothing,
        };
        // 说明文字排在表格、图形的前面。
        let main = r
            .kids
            .iter()
            .position(|k| matches!(k.tag, 0x4D | COMPONENT | 0x58))
            .unwrap_or(0);
        if let Some((l, paras)) = lists(&r.kids[..main]).first() {
            let mut c = Cur { d: l.d, at: 8 };
            let side = (c.u32() & 3) as u8;
            let wide = c.long();
            o.caption = Some((side, c.short(), wide, self.paras(paras)));
        }
        o.what = match id {
            b"tbl " => Thing::Table(self.table(&r.kids[main..])?),
            b"eqed" => {
                let d = r.kids.iter().find(|k| k.tag == 0x58)?.d;
                let mut c = Cur { d, at: 4 };
                Thing::Formula {
                    script: c.text(),
                    size: c.long(),
                    color: c.rgb(),
                }
            }
            _ => {
                let k = r.kids.iter().find(|k| k.tag == COMPONENT)?;
                let s = self.shape(k, 0)?;
                match s {
                    Err(chart) => Thing::Chart(chart),
                    Ok(s) => Thing::Shape(Box::new(s)),
                }
            }
        };
        Some(o)
    }

    fn table(&mut self, kids: &[Rec<'_>]) -> Option<Table> {
        let t = kids.iter().find(|k| k.tag == 0x4D)?;
        let mut c = Cur::new(t.d);
        let a = c.u32();
        let rows = usize::from(c.u16());
        c.skip(2);
        let gap = c.short();
        let pad = std::array::from_fn(|_| c.short());
        c.skip(rows * 2);
        let frame = usize::from(c.u16());
        let n = usize::from(c.u16()).min(c.left() / 10);
        let zones = (0..n)
            .map(|_| std::array::from_fn(|_| usize::from(c.u16())))
            .collect();
        let cells = lists(kids)
            .into_iter()
            .map(|(l, paras)| {
                let mut c = Cur { d: l.d, at: 4 };
                let a = c.u32();
                let (col, row) = (usize::from(c.u16()), usize::from(c.u16()));
                let (cols, down) = (usize::from(c.u16()), usize::from(c.u16()));
                let (w, h) = c.point();
                let pad = std::array::from_fn(|_| c.short());
                Cell {
                    row,
                    col,
                    rows: down.max(1),
                    cols: cols.max(1),
                    w,
                    h,
                    pad: (a & 0x1_0000 != 0).then_some(pad),
                    frame: c.u16().into(),
                    vert: (a >> 5 & 3) as u8,
                    turned: a & 7 != 0,
                    head: a & 0x4_0000 != 0,
                    paras: self.paras(paras),
                }
            })
            .collect();
        Some(Table {
            split: (a & 3) as u8,
            header: a & 4 != 0,
            gap,
            pad,
            frame,
            cells,
            zones,
        })
    }

    /// 一个图形；`Err` 是图表零件的序号。
    fn shape(&mut self, r: &Rec<'_>, deep: usize) -> Option<Result<Shape, usize>> {
        if deep > DEEPEST {
            return None;
        }
        let mut c = Cur::new(r.d);
        let id = name(r.d);
        c.skip(4);
        // 最外面的，名字写两遍。
        if deep == 0 && name(&r.d[4.min(r.d.len())..]) == id {
            c.skip(4);
        }
        let (x, y) = c.point();
        c.skip(4);
        let raw = c.point();
        let (w, h) = c.point();
        let flip = c.u32();
        let turn = f64::from(c.i16());
        c.skip(8);
        let steps = usize::from(c.u16());
        c.skip(48 + steps * 96);
        let mut s = Shape {
            x,
            y,
            w: if w > 0.0 { w } else { raw.0 },
            h: if h > 0.0 { h } else { raw.1 },
            raw,
            turn,
            flip: [flip & 1 != 0, flip & 2 != 0],
            ..Shape::default()
        };
        if !matches!(&id, b"$con" | b"$pic" | b"$ole") {
            s.line = pen(&mut c);
            s.fill = paint(&mut c);
            if c.left() >= 16 {
                let kind = c.u32();
                let color = c.rgb();
                let (x, y) = c.point();
                if (1..=32).contains(&kind) {
                    s.shadow = Some((color, x, y));
                }
            }
        }
        if let Some((l, paras)) = lists(&r.kids).first() {
            let mut c = Cur { d: l.d, at: 4 };
            let a = c.u32();
            s.text = Some(Words {
                pad: std::array::from_fn(|_| c.short()),
                vert: (a >> 5 & 3) as u8,
                turned: a & 7 != 0,
                paras: self.paras(paras),
            });
        }
        let own = |tag: u16| r.kids.iter().find(|k| k.tag == tag).map(|k| Cur::new(k.d));
        s.form = match &id {
            b"$rec" => Form::Rect(own(0x4F).map_or(0.0, |mut c| f64::from(c.u8()) / 50.0)),
            b"$lin" => {
                let mut c = own(0x4E)?;
                let (a, b) = (c.point(), c.point());
                Form::Path(vec![Step::Move(a.0, a.1), Step::Line(b.0, b.1)], false)
            }
            b"$ell" => {
                let mut c = own(0x50)?;
                let a = c.u32();
                let p: [(f64, f64); 5] = std::array::from_fn(|_| c.point());
                if a & 2 == 0 {
                    Form::Ellipse
                } else {
                    let radius = (raw.0 / 2.0, raw.1 / 2.0);
                    let angle = |q: (f64, f64)| {
                        ((q.1 - p[0].1) / radius.1.max(0.01))
                            .atan2((q.0 - p[0].0) / radius.0.max(0.01))
                    };
                    let kind = (a >> 2 & 0xFF).min(2) as u8;
                    super::arc(p[0], radius, angle(p[3]), angle(p[4]), kind)
                }
            }
            b"$arc" => {
                let mut c = own(0x51)?;
                let kind = if c.left() >= 28 {
                    c.u32()
                } else {
                    c.u8().into()
                };
                quarter(c.point(), c.point(), c.point(), kind)
            }
            b"$pol" => Form::Path(smooth(&points(&mut own(0x52)?), &[]), true),
            b"$cur" => {
                let mut c = own(0x53)?;
                let p = points(&mut c);
                let curved: Vec<bool> = (1..p.len()).map(|_| c.u8() == 1).collect();
                let shut = p.len() > 2 && p.first() == p.last();
                Form::Path(smooth(&p, &curved), shut)
            }
            b"$pic" => {
                let mut c = own(0x55)?;
                let color = c.rgb();
                let width = c.long();
                let a = c.u32();
                c.skip(32);
                let cut: [f64; 4] = std::array::from_fn(|_| c.long());
                c.skip(8);
                let image = image(&mut c);
                if width > 0.0 && a & 0x3F != 0 {
                    s.line = Some(Pen {
                        edge: Edge {
                            kind: stroke(a & 0x3F),
                            width,
                            color,
                        },
                        ..Pen::default()
                    });
                }
                let cut = self.crop(image.bin, cut);
                Form::Picture(image, cut)
            }
            b"$ole" => {
                let mut c = own(0x54)?;
                c.skip(12);
                let bin = usize::from(c.u16()).checked_sub(1)?;
                match object(&self.doc.bins.get(bin)?.data) {
                    Inner::Chart(x) => {
                        self.doc.charts.push(x);
                        return Some(Err(self.doc.charts.len() - 1));
                    }
                    Inner::Picture(p) => {
                        self.doc.bins.push(Bin {
                            data: p,
                            link: None,
                        });
                        let image = Image {
                            bin: self.doc.bins.len() - 1,
                            alpha: 1.0,
                            ..Image::default()
                        };
                        Form::Picture(image, [0.0; 4])
                    }
                    Inner::Nothing => Form::Lost(t!("嵌入对象，不支持显示")),
                }
            }
            b"$con" => Form::Group(
                r.kids
                    .iter()
                    .filter(|k| k.tag == COMPONENT)
                    .filter_map(|k| self.shape(k, deep + 1)?.ok())
                    .collect(),
            ),
            b"$tat" => art(&mut own(0x5A)?),
            b"$vid" => Form::Lost(t!("视频，不支持播放")),
            _ => Form::Nothing,
        };
        Some(Ok(s))
    }

    /// 裁剪按原图的大小写，原图一个像素合 0.75 磅。
    fn crop(&self, bin: usize, [l, t, r, b]: [f64; 4]) -> [f64; 4] {
        let whole = self
            .doc
            .bins
            .get(bin)
            .and_then(|b| super::super::draw::measure(&b.data));
        cut([l, t, r, b], whole)
    }
}

/// 裁剪框换成四边各裁掉几成。
pub fn cut([l, t, r, b]: [f64; 4], whole: Option<(f64, f64)>) -> [f64; 4] {
    let Some((w, h)) = whole.map(|w| (w.0 * 0.75, w.1 * 0.75)) else {
        return [0.0; 4];
    };
    if r <= l || b <= t || w <= 0.0 || h <= 0.0 {
        return [0.0; 4];
    }
    // 从头起、比原图还大的，是按别的分辨率写的，等于没有裁。
    if l == 0.0 && t == 0.0 && (r >= w * 0.995 && b >= h * 0.995) {
        return [0.0; 4];
    }
    let side = |v: f64| {
        if v.abs() < 0.002 {
            0.0
        } else {
            v.clamp(0.0, 0.99)
        }
    };
    [
        side(l / w),
        side(t / h),
        side(1.0 - r / w),
        side(1.0 - b / h),
    ]
}

fn flatten<'a, 'b>(list: &'b [Rec<'a>]) -> Vec<&'b Rec<'a>> {
    let mut out = Vec::new();
    let mut todo: Vec<&Rec<'_>> = list.iter().rev().collect();
    while let Some(r) = todo.pop() {
        out.push(r);
        todo.extend(r.kids.iter().rev());
    }
    out
}

fn image(c: &mut Cur<'_>) -> Image {
    Image {
        light: f64::from(c.i8()) / 100.0,
        contrast: f64::from(c.i8()) / 100.0,
        effect: c.u8(),
        bin: usize::from(c.u16()).wrapping_sub(1),
        alpha: 1.0,
    }
}

fn pen(c: &mut Cur<'_>) -> Option<Pen> {
    let color = c.rgb();
    let width = c.long();
    let a = c.u32();
    c.skip(1);
    let kind = stroke(a & 0x3F);
    if kind.is_empty() {
        return None;
    }
    let tip = |n: u32| match n {
        0 => "",
        1 => "triangle",
        2 => "arrow",
        3 => "stealth",
        5 => "oval",
        _ => "diamond",
    };
    Some(Pen {
        edge: Edge {
            kind,
            width: width.max(0.1),
            color,
        },
        ends: [
            (tip(a >> 10 & 0x3F), (a >> 22 & 0xF) as u8),
            (tip(a >> 16 & 0x3F), (a >> 26 & 0xF) as u8),
        ],
    })
}

fn paint(c: &mut Cur<'_>) -> Paint {
    let kind = c.u32();
    if kind & 7 == 0 {
        c.skip(4);
        return Paint::None;
    }
    let mut out = Paint::None;
    if kind & 1 != 0 {
        let back = c.ink();
        let front = c.rgb();
        let hatch = hatch(c.i32());
        out = match back {
            _ if !hatch.is_empty() => Paint::Hatch(back, front, hatch),
            Some(b) => Paint::Solid(b, 1.0),
            None => Paint::None,
        };
    }
    if kind & 4 != 0 {
        let form = c.u8();
        let angle = f64::from(c.i32());
        let center = (f64::from(c.i32()) / 100.0, f64::from(c.i32()) / 100.0);
        c.skip(4);
        let n = (c.u32() as usize).min(c.left() / 4);
        let at: Vec<f64> = (0..if n > 2 { n } else { 0 })
            .map(|_| f64::from(c.i32()) / 255.0)
            .collect();
        let stops = (0..n)
            .map(|i| {
                let even = i as f64 / (n - 1).max(1) as f64;
                (at.get(i).copied().unwrap_or(even).clamp(0.0, 1.0), c.rgb())
            })
            .collect();
        out = Paint::Gradient {
            kind: form,
            angle,
            center,
            stops,
            alpha: 1.0,
        };
    }
    if kind & 2 != 0 {
        let way = way(c.u8());
        out = Paint::Picture {
            image: image(c),
            way,
        };
    }
    // 后面是附加的数据，再后面是不透明的程度。
    let more = c.u32() as usize;
    c.skip(more.min(c.left()));
    if c.left() > 0 {
        let v = c.u8();
        let see = 1.0 - f64::from(v) / 255.0;
        match &mut out {
            Paint::Solid(_, a) | Paint::Gradient { alpha: a, .. } => *a = see,
            Paint::Picture { image, .. } => image.alpha = see,
            _ => {}
        }
    }
    out
}

pub fn hatch(n: i32) -> &'static str {
    match n {
        1 => "horz",
        2 => "vert",
        3 => "dnDiag",
        4 => "upDiag",
        5 => "cross",
        6 => "diagCross",
        _ => "",
    }
}

/// 图怎么铺，按文件里的顺序。
fn way(n: u8) -> Way {
    match n {
        0..=4 => Way::Tile,
        5 => Way::Fit,
        6 => Way::At("ctr"),
        7 => Way::At("t"),
        8 => Way::At("b"),
        9 => Way::At("l"),
        10 => Way::At("tl"),
        11 => Way::At("bl"),
        12 => Way::At("r"),
        13 => Way::At("tr"),
        14 => Way::At("br"),
        _ => Way::Fit,
    }
}

fn letters(c: &mut Cur<'_>) -> CharLook {
    let face = std::array::from_fn(|_| usize::from(c.u16()));
    let ratio = std::array::from_fn(|_| f64::from(c.u8()) / 100.0);
    let gap = std::array::from_fn(|_| f64::from(c.i8()) / 100.0);
    let scale = std::array::from_fn(|_| f64::from(c.u8()) / 100.0);
    let drop = std::array::from_fn(|_| f64::from(c.i8()) / 100.0);
    let size = c.long();
    let a = c.u32();
    c.skip(2);
    let color = c.rgb();
    let line = c.rgb();
    let shade = c.ink();
    c.skip(4);
    CharLook {
        face,
        ratio,
        scale,
        gap,
        drop,
        size: if size > 0.0 { size } else { 10.0 },
        italic: a & 1 != 0,
        bold: a & 2 != 0,
        under: match a >> 2 & 3 {
            0 => None,
            v => Some((v == 3, under(a >> 4 & 0xF), line)),
        },
        strike: match a >> 18 & 7 {
            0 => None,
            _ if under(a >> 26 & 0xF) == "double" => Some("double"),
            _ => Some("single"),
        },
        outline: a >> 8 & 7 != 0,
        shadow: a >> 11 & 3 != 0,
        emboss: a >> 13 & 1 != 0,
        engrave: a >> 14 & 1 != 0,
        raise: match a >> 15 & 3 {
            1 => 1,
            0 => 0,
            _ => -1,
        },
        dot: dots(a >> 21 & 0xF),
        color,
        shade: shade.filter(|s| *s != [255; 3]),
        frame: if c.left() >= 2 { c.u16().into() } else { 0 },
    }
}

fn paragraph(c: &mut Cur<'_>) -> ParaLook {
    let a = c.u32();
    // 边距都存成两倍。
    let mut half = || c.long() / 2.0;
    let (left, right, indent, before, after) = (half(), half(), half(), half(), half());
    let old = c.i32();
    let tabs = usize::from(c.u16());
    let list = usize::from(c.u16());
    let frame = usize::from(c.u16());
    let pad = std::array::from_fn(|_| f64::from(c.i16()) / 100.0);
    let b = c.u32();
    let kind = c.u32();
    let (kind, line) = if c.left() >= 4 {
        (kind & 0x1F, c.i32())
    } else {
        (a & 3, old)
    };
    let level = (a >> 25 & 7) as usize;
    ParaLook {
        align: align(a >> 2 & 7),
        left,
        right,
        indent,
        before,
        after,
        line: spacing(kind, f64::from(line)),
        tabs,
        list: match a >> 23 & 3 {
            1 => Listed::Outline(level),
            2 => Listed::Number(list, level),
            3 => Listed::Bullet(list, level),
            _ => Listed::No,
        },
        frame,
        pad,
        keep_next: a >> 17 & 1 != 0,
        keep_lines: a >> 18 & 1 != 0,
        widow: a >> 16 & 1 != 0,
        page_before: a >> 19 & 1 != 0,
        apart: b >> 4 & 3 != 0,
        loose: a >> 7 & 1 != 0,
    }
}

/// 行距：百分之几的直接写，长度存成两倍。
fn spacing(kind: u32, v: f64) -> Line {
    match kind {
        1 => Line::Fixed(v / 200.0),
        2 => Line::Between(v / 200.0),
        3 => Line::AtLeast(v / 200.0),
        _ => Line::Times(if v > 0.0 { v / 100.0 } else { 1.6 }),
    }
}

fn tabs(c: &mut Cur<'_>) -> Tabs {
    let a = c.u32();
    let n = (c.u32() as usize).min(c.left() / 8);
    Tabs {
        stops: (0..n)
            .map(|_| {
                let at = c.long() / 2.0;
                let kind = match c.u8() {
                    1 => "right",
                    2 => "center",
                    3 => "decimal",
                    _ => "left",
                };
                let lead = leader(c.u8().into());
                c.skip(2);
                (at, kind, lead)
            })
            .collect(),
        right: a & 2 != 0,
    }
}

/// 制表位前面填什么。
pub fn leader(n: u32) -> &'static str {
    match n {
        0 => "",
        3 | 7 => "dot",
        2 | 4..=6 => "hyphen",
        _ => "underscore",
    }
}

fn levels(c: &mut Cur<'_>) -> Vec<Level> {
    let one = |c: &mut Cur<'_>| {
        let a = c.u32();
        c.skip(2);
        let gap = f64::from(c.i16());
        let look = c.u32();
        let fixed = a & 0x10 != 0;
        Level {
            format: counting(a >> 5 & 0xF),
            text: c.text(),
            start: 1,
            look: (look != u32::MAX).then_some(look as usize),
            gap: gap / 100.0,
            fixed,
        }
    };
    let mut v: Vec<Level> = (0..7).map(|_| one(c)).collect();
    let first = u32::from(c.u16());
    for l in &mut v {
        l.start = if c.left() >= 4 { c.u32() } else { first };
    }
    // 后来加的第八到第十级。
    if c.left() >= 14 * 3 {
        let mut more: Vec<Level> = (0..3).map(|_| one(c)).collect();
        for l in &mut more {
            l.start = c.u32();
        }
        v.append(&mut more);
    }
    v
}

fn bullet(c: &mut Cur<'_>) -> Bullet {
    c.skip(8);
    let look = c.u32();
    let mark = c.letter();
    let picture = c.i32();
    Bullet {
        mark: mark.map(String::from).unwrap_or_default(),
        image: (picture != 0).then(|| image(c)),
        look: (look != u32::MAX).then_some(look as usize),
    }
}

fn columns(c: &mut Cur<'_>) -> Columns {
    let a = c.u16();
    let count = usize::from(a >> 2 & 0xFF);
    let mut out = Columns {
        count: count.max(1),
        level: a & 3 == 1,
        rtl: a >> 10 & 3 == 1,
        ..Columns::default()
    };
    if count < 2 || a & 0x1000 != 0 {
        out.gap = c.short();
        c.skip(2);
    } else {
        c.skip(2);
        out.each = (0..count).map(|_| (c.short(), c.short())).collect();
    }
    out.line = c.edge();
    out
}

fn note(c: &mut Cur<'_>, which: usize) -> NoteLook {
    let a = c.u32();
    c.skip(2);
    let mut side = || c.letter().map(String::from).unwrap_or_default();
    let (before, after) = (side(), side());
    NoteLook {
        format: counting(a & 0xFF),
        before,
        after,
        start: c.u16().into(),
        restart: (a >> 10 & 3) as u8,
        here: which == 1 && a >> 8 & 3 == 1,
    }
}

fn points(c: &mut Cur<'_>) -> Vec<(f64, f64)> {
    let n = c.u32() as usize;
    let n = if n <= c.left() / 8 {
        n
    } else {
        // 有的版本把个数写成两个字节。
        c.at = 2;
        (n & 0xFFFF).min(c.left() / 8)
    };
    (0..n).map(|_| c.point()).collect()
}

/// 四分之一个椭圆：圆心和两条半径的头。
pub fn quarter(o: (f64, f64), a: (f64, f64), b: (f64, f64), kind: u32) -> Form {
    const K: f64 = 0.552_284_75;
    let mut v = vec![
        Step::Move(a.0, a.1),
        Step::Curve([
            a.0 + K * (b.0 - o.0),
            a.1 + K * (b.1 - o.1),
            b.0 + K * (a.0 - o.0),
            b.1 + K * (a.1 - o.1),
            b.0,
            b.1,
        ]),
    ];
    if kind == 1 {
        v.push(Step::Line(o.0, o.1));
    }
    Form::Path(v, kind != 0)
}

fn art(c: &mut Cur<'_>) -> Form {
    c.skip(32);
    let (text, font, style) = (c.text(), c.text(), c.text());
    let shape = {
        c.skip(4);
        c.u32()
    };
    let style = style.to_lowercase();
    Form::Art {
        text,
        font,
        bold: style.contains("bold"),
        italic: style.contains("italic"),
        warp: warp(shape),
    }
}

/// 艺术字的形状，近似地换成 Word 里的。
fn warp(n: u32) -> &'static str {
    match n {
        1 => "textSlantUp",
        2 => "textSlantDown",
        3 | 4 => "textInflate",
        5 | 6 => "textDeflate",
        7 => "textArchUp",
        8 => "textArchDown",
        _ => "textPlain",
    }
}

/// 链接：`http\://…;1;0;0;`，分号前面是地址，反斜杠后面的照抄。
pub fn target(code: &str) -> Option<String> {
    let mut out = String::new();
    let mut it = code.chars();
    while let Some(c) = it.next() {
        match c {
            '\\' => out.extend(it.next()),
            ';' => break,
            c => out.push(c),
        }
    }
    // 指着书签的前面有一个问号。
    let out = match out.strip_prefix('?') {
        Some(mark) => format!("#{}", mark.trim_start_matches('#')),
        None => out,
    };
    (!out.is_empty()).then_some(out)
}

/// 嵌入对象存着的样子。
pub fn preview(d: &[u8]) -> Option<Vec<u8>> {
    match object(d) {
        Inner::Picture(p) => Some(p),
        _ => None,
    }
}

enum Inner {
    Chart(Vec<u8>),
    Picture(Vec<u8>),
    Nothing,
}

/// 嵌入对象：新版的图表存着 Office 的图表零件，别的用存着的样子。
fn object(d: &[u8]) -> Inner {
    let Some(file) = specular_cfb::sniff(d).then(|| Cfb::open(d).ok()).flatten() else {
        return if super::super::draw::web_kind(d).is_some() {
            Inner::Picture(d.to_vec())
        } else {
            Inner::Nothing
        };
    };
    if let Ok(x) = file.read("OOXMLChartContents")
        && let Some(i) = memchr::memmem::find(&x, b"<")
    {
        return Inner::Chart(x[i..].to_vec());
    }
    (0..4)
        .find_map(|i| pictured(&file.read(&format!("\u{2}OlePres{i:03}")).ok()?))
        .map_or(Inner::Nothing, Inner::Picture)
}

/// 对象存着的样子：剪贴板格式的编号、目标设备，然后是图元文件。
pub fn pictured(d: &[u8]) -> Option<Vec<u8>> {
    let mut c = Cur::new(d);
    let format = match c.i32() {
        -1 | -2 => c.u32(),
        _ => return None,
    };
    let device = c.u32() as usize;
    c.skip(device.saturating_sub(4));
    c.skip(24);
    let n = (c.u32() as usize).min(c.left());
    let data = d.get(c.at..c.at + n)?;
    match format {
        // 老的图元文件前面有八个字节的说明。
        3 if data.get(8..12).is_some_and(|b| b[..2] == [1, 0]) => Some(data[8..].to_vec()),
        3 | 14 => Some(data.to_vec()),
        _ => None,
    }
}

#[cfg(test)]
pub fn scramble(seed: u32, rules: u16, plain: &[u8]) -> Vec<u8> {
    use aes::cipher::BlockCipherEncrypt;
    // 按说明倒着做一遍：先写好种子和钥匙，再搅乱。
    let mut key = [0u8; 256];
    key[..4].copy_from_slice(&seed.to_le_bytes());
    let from = 4 + (seed & 0xF) as usize;
    for (i, b) in key[from..from + 16].iter_mut().enumerate() {
        *b = i as u8 * 7 + 1;
    }
    let aes = Aes128::new_from_slice(&key[from..from + 16]).unwrap();
    key[from + 80..from + 82].copy_from_slice(&rules.to_le_bytes());
    let mut s = seed;
    let mut roll = || {
        s = s.wrapping_mul(214_013).wrapping_add(2_531_011);
        s >> 16 & 0x7FFF
    };
    let (mut mask, mut left) = (0, 0);
    for (i, b) in key.iter_mut().enumerate() {
        if left == 0 {
            mask = roll() as u8;
            left = (roll() & 0xF) + 1;
        }
        if i >= 4 {
            *b ^= mask;
        }
        left -= 1;
    }
    let mut out = (0x1C | 256u32 << 20).to_le_bytes().to_vec();
    out.extend(key);
    let mut body = plain.to_vec();
    body.resize(body.len().div_ceil(16) * 16, 0);
    for b in body.as_chunks::<16>().0 {
        let mut a = Array::from(*b);
        aes.encrypt_block(&mut a);
        out.extend_from_slice(&a);
    }
    out
}
