//! PowerPoint 95 的演示文稿：换成 97 版的记录，再由 `ppt.rs` 读。
//!
//! 记录头有 16 个字节：种类、三个用不上的数、长度、第几号；位置以幻灯片的中心为原点。
//! 每段、每段字的格式都写全了，不用从母版里找。
//!
//! 记录的种类和各项的含义，还有图案的点阵，参照 libmwaw 0.3.23 的 PowerPoint7*
//! （MPL-2.0 或 LGPL-2.1 以上，<https://sourceforge.net/projects/libmwaw/>）。

use std::collections::HashMap;

use encoding_rs::Encoding;

use super::escher::{Made, record};
use super::{codepage, i16_at, i32_at, u8_at, u16_at, u32_at, word6};

/// 换好的一份：97 版的主流、最后一次保存的记录在哪、没能换过来的。
#[derive(Default)]
pub struct Old {
    pub main: Vec<u8>,
    pub start: u32,
    pub lacks: Vec<String>,
    pub skipped: usize,
}

pub fn sniff(d: &[u8]) -> bool {
    u16_at(d, 0) == Some(3) && u16_at(d, 16) == Some(1000)
}

/// 一条记录。
struct Rec<'a> {
    kind: u16,
    /// 第几号，或者是哪一种。
    sub: u8,
    data: &'a [u8],
    kids: Vec<Rec<'a>>,
}

/// 里面装着别的记录的。
const BOXES: [u16; 32] = [
    3, 1000, 1006, 1008, 1010, 1012, 1016, 1027, 2000, 2005, 2006, 2027, 2028, 3000, 3001, 3008,
    3010, 3014, 3016, 3018, 4001, 4002, 4014, 4016, 4022, 4028, 4037, 4044, 4053, 4057, 4064, 4068,
];

/// `d` 里的记录；`cut` 记下有没有写到一半就断了的。
fn records<'a>(d: &'a [u8], deep: u32, cut: &mut bool) -> Vec<Rec<'a>> {
    let mut out = Vec::new();
    let mut at = 0;
    while let (Some(kind), Some(len), Some(sub)) =
        (u16_at(d, at), u32_at(d, at + 8), u8_at(d, at + 12))
    {
        let from = (at + 16).min(d.len());
        let end = from.saturating_add(len as usize).min(d.len());
        *cut |= end - from < len as usize;
        let data = &d[from..end];
        let kids = if (BOXES.contains(&kind) || kind == 4069) && deep < 40 {
            records(data, deep + 1, cut)
        } else {
            Vec::new()
        };
        out.push(Rec {
            kind,
            sub,
            data,
            kids,
        });
        at = end;
    }
    out
}

impl<'a> Rec<'a> {
    fn all(&self, kind: u16) -> impl Iterator<Item = &Rec<'a>> {
        self.kids.iter().filter(move |r| r.kind == kind)
    }
    fn kid(&self, kind: u16) -> Option<&Rec<'a>> {
        self.all(kind).next()
    }
    fn data(&self, kind: u16) -> &'a [u8] {
        self.kid(kind).map_or(&[], |r| r.data)
    }
    /// 不管多深。
    fn find(&self, kind: u16) -> Option<&Rec<'a>> {
        self.kids.iter().find_map(|k| {
            if k.kind == kind {
                Some(k)
            } else {
                k.find(kind)
            }
        })
    }

    /// 一张表：每一项后面跟着它的编号。编号只有一个字节，重了的是满 256 以后又从头数的。
    fn numbered(&self) -> Vec<(u32, &Rec<'a>)> {
        let mut out: Vec<(u32, &Rec<'a>)> = Vec::new();
        let mut last = None;
        let mut turns = 0;
        for r in &self.kids {
            match r.kind {
                2017 => {
                    if let Some(v) = last.take() {
                        let before = out.last().map_or(0, |v| v.0 & 0xFF);
                        if before > u32::from(r.sub) + 128 {
                            turns += 256;
                        }
                        out.push((turns + u32::from(r.sub), v));
                    }
                }
                4042 | 4043 | 2001 => {}
                _ => last = Some(r),
            }
        }
        out
    }
}

/// 正在写的 97 版文件；4.0 版的也用它。
#[derive(Default)]
pub struct Writer {
    /// 没写字符集的文字用的代码页。
    page: u16,
    /// 字体的名字和字符集。
    fonts: HashMap<u32, (String, u8)>,
    /// 写好的字体表。
    faces: Vec<u8>,
    /// 标尺，已经是 97 版的记录。
    pub rulers: HashMap<u32, Vec<u8>>,
    /// 日期、页码这些域是哪一种。
    fields: HashMap<u32, u16>,
    /// 图片：在文件里的编号对应图片库里的第几张。
    pub pictures: HashMap<u32, u32>,
    patterns: HashMap<u8, u32>,
    /// 图片库，每张一条记录。
    store: Vec<u8>,
    stored: u32,
    /// 左上角到坐标原点有多远。
    pub middle: [i32; 2],
    /// 上一个形状的编号。
    last: u32,
    pub out: Old,
    /// 各部分写在哪，编号从 1 起。
    places: Vec<u32>,
}

/// 换成 97 版的记录。`page` 是没写字符集的文字用的代码页。
pub fn lift(d: &[u8], page: u16) -> Option<Old> {
    let mut cut = false;
    let top = records(d, 0, &mut cut);
    let doc = top.first()?.kid(1000)?;
    let atom = doc.data(1001);
    let size = [i32_at(atom, 0)?, i32_at(atom, 4)?];
    let mut r = Writer::new(page, size.map(|v| v / 2));
    r.out.skipped = usize::from(cut);
    let env = doc.kid(1010);
    let list = |kind: u16| {
        let lists = env.into_iter().flat_map(move |e| e.all(kind));
        lists.flat_map(Rec::numbered)
    };
    for (id, f) in list(2005) {
        let d = f.data(4023);
        r.font(id, d.get(28..).unwrap_or(&[]), u8_at(d, 23).unwrap_or(0));
    }
    for (id, v) in list(4016) {
        let at = |i: usize| i32_at(v.data(4019), i * 4).unwrap_or(0);
        let tabs = v.data(4070).chunks_exact(8);
        let tabs = tabs.filter_map(|t| Some([i32_at(t, 0)?, i32_at(t, 4)?]));
        let levels = std::array::from_fn(at);
        r.rulers.insert(id, ruler(levels, at(11), tabs.collect()));
    }
    for (id, v) in list(2027) {
        r.fields.insert(id, u16_at(v.data, 0).unwrap_or(0));
    }
    for (id, p) in list(2006) {
        let blip = picture(p);
        let n = r.keep(&blip.unwrap_or_default());
        r.pictures.insert(id, n);
    }

    let lists = |sub: u8| doc.all(2000).filter(move |l| l.sub == sub);
    let (mut masters, mut slides, mut notes) = (Vec::new(), Vec::new(), Vec::new());
    for m in lists(11).flat_map(|l| &l.kids) {
        if matches!(m.kind, 1006 | 1016) {
            r.page(m, m.kind == 1016, 0, &mut masters);
        }
    }
    for l in lists(10) {
        let before = slides.len();
        for s in l.all(1006) {
            let mut note = 0;
            if let Some(n) = s.kid(1008).filter(|n| said(n)) {
                note = u32_at(s.data(1007), 0).unwrap_or(0) | 0x4000_0000;
                r.notes(n, note, &mut notes);
            }
            r.page(s, false, note, &mut slides);
        }
        let count = u32_at(l.data(2001), 0).unwrap_or(0) as usize;
        let read = (slides.len() - before) / PERSIST;
        // 说好有几张的，少了就是坏了。
        r.out.skipped += count.min(d.len() / 16).saturating_sub(read);
    }

    let first = u16_at(atom, 18).filter(|n| (1..10000).contains(n));
    Some(r.close(size, first.unwrap_or(1), [masters, slides, notes]))
}

/// 幻灯片登记表里的一条连头有多长。
const PERSIST: usize = 28;

/// 备注页里有没有写字。
fn said(page: &Rec<'_>) -> bool {
    page.kid(3000).is_some_and(|d| {
        d.all(3010)
            .filter(|h| u8_at(h.data(3011), 0) == Some(0x0E))
            .filter_map(|h| h.find(4064)?.kid(2030))
            .any(|t| t.sub == 53 && t.data.iter().any(|b| *b > 32))
    })
}

/// 标尺：各级的左边和首行、默认的制表位、另加的制表位和对齐。
pub fn ruler(levels: [i32; 10], default: i32, mut tabs: Vec<[i32; 2]>) -> Vec<u8> {
    let short = |v: i32| (v.clamp(-30000, 30000) as i16).to_le_bytes();
    tabs.truncate(100);
    let mut out = 0x1FFDu32.to_le_bytes().to_vec();
    out.extend(short(default));
    out.extend((tabs.len() as u16).to_le_bytes());
    for [at, kind] in tabs {
        out.extend(short(at));
        out.extend(short(3 - kind.clamp(0, 3)));
    }
    out.extend(levels.into_iter().flat_map(short));
    out
}

/// 一张图片，写成图片库的格式；没有认识的内容就是 `None`。
fn picture(p: &Rec<'_>) -> Option<Vec<u8>> {
    if let Some(dib) = p.find(2012) {
        return Some(bitmap(dib.data));
    }
    let frame = p.find(4038).map_or(&[][..], |f| f.data);
    let at = |i: usize| i64::from(i32_at(frame, 4 + i * 4).unwrap_or(0));
    Some(metafile(p.find(4033)?.data, [at(2) - at(0), at(3) - at(1)]))
}

/// 设备无关位图，写成图片库的格式。
pub fn bitmap(d: &[u8]) -> Vec<u8> {
    record(0x7A80, 0xF01F, &[&[0; 17], d].concat())
}

/// 图元文件，写成图片库的格式。
pub fn metafile(wmf: &[u8], size: [i64; 2]) -> Vec<u8> {
    let size = size.map(|v| (v.abs().clamp(1, 1 << 20) * 3175 / 2) as i32);
    let mut d = vec![0; 16 + 34];
    for (i, v) in size.into_iter().enumerate() {
        d[36 + i * 4..40 + i * 4].copy_from_slice(&v.to_le_bytes());
    }
    // 没有压缩。
    d[48..].fill(0xFE);
    d.extend(wmf);
    record(0x2160, 0xF01B, &d)
}

/// 占位符的种类换成 97 版的编号。
fn stand(kind: u8) -> u8 {
    match kind {
        n @ (0..=3 | 0x0F | 0x10) => n,
        n @ 4..=9 => n + 1,
        0x0A => 4,
        0x0C | 0x0D => kind + 1,
        0x0E => 0x0C,
        0x13 => 0x0B,
        // 图表、表格之类。
        _ => 0x13,
    }
}

/// 写明是哪一种占位符，97 版的编号。
pub fn holder(m: &mut Made, kind: u8) {
    if kind != 0 {
        let place = record(0, 0x0BC3, &[0, 0, 0, 0, kind, 0, 0, 0]);
        m.more.extend(record(15, 0xF011, &place));
    }
}

/// 颜色：写明的，或者配色方案里的第几种。
fn color(d: &[u8], at: usize) -> u32 {
    let v = u32_at(d, at).unwrap_or(0);
    match v >> 24 {
        n @ 0..=7 => 0x0800_0000 | n,
        _ => v & 0xFF_FFFF,
    }
}

fn percent(v: i32) -> i16 {
    // 正数是行高的百分之几；负数是几磅，97 版用八分之一磅写。
    if v < 0 { v.saturating_mul(8) } else { v }.clamp(-30000, 30000) as i16
}

impl Writer {
    pub fn new(page: u16, middle: [i32; 2]) -> Writer {
        Writer {
            page,
            middle,
            ..Writer::default()
        }
    }

    pub fn lack(&mut self) {
        let what = t!("文档中的部分内容不受支持，未显示");
        if !self.out.lacks.iter().any(|w| w == what) {
            self.out.lacks.push(what.to_owned());
        }
    }

    pub fn font(&mut self, id: u32, name: &[u8], set: u8) {
        let raw = name.split(|b| *b == 0).next().unwrap_or(&[]);
        let page = word6::page_of(set, "").unwrap_or(self.page);
        let name = codepage(page).decode_without_bom_handling(raw).0;
        let wide = name.encode_utf16().take(31).flat_map(u16::to_le_bytes);
        let mut wide: Vec<u8> = wide.collect();
        wide.resize(68, 0);
        let face = record((id as u16) << 4, 0x0FB7, &wide);
        self.faces.extend(face);
        self.fonts.insert(id, (name.into_owned(), set));
    }

    /// 写完：整份文件的记录，几份登记表，各部分的目录。
    pub fn close(mut self, size: [i32; 2], first: u16, lists: [Vec<u8>; 3]) -> Old {
        let mut head = size.map(i32::to_le_bytes).concat();
        head.resize(40, 0);
        head[32..34].copy_from_slice(&first.to_le_bytes());
        let mut body = record(1, 0x03E9, &head);
        body.extend(record(15, 0x03F2, &record(15, 0x07D5, &self.faces)));
        let store = record(15, 0xF000, &record(15, 0xF001, &self.store));
        body.extend(record(15, 0x040B, &store));
        for (inst, list) in [1, 0, 2].into_iter().zip(&lists) {
            body.extend(record(inst << 4 | 15, 0x0FF0, list));
        }
        let root = self.store_part(record(15, 0x03E8, &body));
        let mut places = Vec::new();
        for (i, some) in self.places.chunks(4000).enumerate() {
            places.extend(((some.len() as u32) << 20 | (i as u32 * 4000 + 1)).to_le_bytes());
            places.extend(some.iter().flat_map(|v| v.to_le_bytes()));
        }
        let mut out = self.out;
        let at = out.main.len() as u32;
        out.main.extend(record(0, 0x1772, &places));
        out.start = out.main.len() as u32;
        let edit = [0, 0, 0, at, root, 0, 0].map(u32::to_le_bytes).concat();
        out.main.extend(record(0, 0x0FF5, &edit));
        out
    }

    /// 往图片库里加一张，返回编号。
    pub fn keep(&mut self, blip: &[u8]) -> u32 {
        let entry = [&[0; 36], blip].concat();
        self.store.extend(record(2, 0xF007, &entry));
        self.stored += 1;
        self.stored
    }

    /// 图案的点阵，有色的点用前景色。
    pub fn pattern(&mut self, id: u8) -> Option<u32> {
        if let Some(n) = self.patterns.get(&id) {
            return Some(*n);
        }
        let bits = PATTERNS.get(usize::from(id))?.to_be_bytes();
        let mut dib: Vec<u8> = [40u32, 8, 8, 1 | 1 << 16, 0, 0, 0, 0, 0, 0, 0xFF_FFFF, 0]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect();
        dib.extend(bits.iter().rev().flat_map(|b| [*b, 0, 0, 0]));
        let n = self.keep(&bitmap(&dib));
        self.patterns.insert(id, n);
        Some(n)
    }

    /// 写下单独存放的一部分，返回编号。
    fn store_part(&mut self, part: Vec<u8>) -> u32 {
        self.places.push(self.out.main.len() as u32);
        self.out.main.extend(part);
        self.places.len() as u32
    }

    pub fn persist(&mut self, part: Vec<u8>, id: u32, list: &mut Vec<u8>) {
        let place = self.store_part(part);
        let atom = [place, 0, 0, id, 0].map(u32::to_le_bytes).concat();
        list.extend(record(0, 0x03F3, &atom));
    }

    /// 一张幻灯片，或者一张母版。
    fn page(&mut self, s: &Rec<'_>, master: bool, note: u32, list: &mut Vec<u8>) {
        let atom = s.data(1007);
        let id = u32_at(atom, 0).unwrap_or(0);
        let info = s.data(1005);
        // 配色总是自己的；母版上的东西显不显示、背景跟不跟母版，看各自的开关。
        let flags = u16::from(u8_at(info, 16) != Some(0))
            | u16::from(u8_at(info, 20) == Some(1) && !master) << 2;
        let mut body = self.drawing(s);
        if let Some(c) = s.kid(1012).and_then(|c| c.kid(2031))
            && let Some(c) = c.data.get(4..36)
        {
            body.extend(record(1 << 4, 0x07F0, c));
        }
        if let Some(f) = s.kid(4057) {
            body.extend(self.feet(f));
        }
        let from = if master {
            0
        } else {
            u32_at(atom, 4).unwrap_or(0)
        };
        self.slide(master, id, (from, note, flags), &body, list);
    }

    /// 写一张幻灯片：跟着哪张母版、备注是哪一页、跟着母版的有哪些。
    pub fn slide(
        &mut self,
        master: bool,
        id: u32,
        (from, note, flags): (u32, u32, u16),
        body: &[u8],
        list: &mut Vec<u8>,
    ) {
        let head = [0, 0, 0, from, note, flags.into()].map(u32::to_le_bytes);
        let body = [&record(2, 0x03EF, &head.concat()), body].concat();
        let kind = if master { 0x03F8 } else { 0x03EE };
        self.persist(record(15, kind, &body), id, list);
    }

    fn notes(&mut self, s: &Rec<'_>, id: u32, list: &mut Vec<u8>) {
        let part = record(15, 0x03F0, &self.drawing(s));
        self.persist(part, id, list);
    }

    /// 日期、页眉、页脚、页码要不要，写的什么。
    fn feet(&self, f: &Rec<'_>) -> Vec<u8> {
        let d = f.data(4058);
        let on = |i: usize| u16::from(d.get(i) == Some(&1));
        // 没写日期的，后面说明是哪种日期的几项没有意义。
        let date = on(0);
        let bits = date
            | (date & on(1)) << 1
            | (date & !on(1) & 1) << 2
            | on(5) << 3
            | on(6) << 4
            | on(7) << 5;
        let mut body = record(
            0,
            0x0FDA,
            &[0u16.to_le_bytes(), bits.to_le_bytes()].concat(),
        );
        for t in f.all(4026).filter(|t| (46..=48).contains(&t.sub)) {
            let words = codepage(self.page).decode_without_bom_handling(t.data).0;
            let wide: Vec<u8> = words.encode_utf16().flat_map(u16::to_le_bytes).collect();
            body.extend(record(u16::from(t.sub - 46) << 4, 0x0FBA, &wide));
        }
        record(15, 0x0FD9, &body)
    }

    /// 一页上画的：形状和背景。
    fn drawing(&mut self, s: &Rec<'_>) -> Vec<u8> {
        let mut shapes = Vec::new();
        if let Some(d) = s.kid(3000) {
            self.shapes(&d.kids, &mut shapes);
        }
        let back = s.kid(3008).map(|b| {
            let mut m = Made::new(1);
            self.style(b.data(3005), &mut m);
            m
        });
        self.board(&shapes, back)
    }

    /// 写好的形状和背景合成一页。
    pub fn board(&mut self, shapes: &[u8], back: Option<Made>) -> Vec<u8> {
        let first = record(15, 0xF004, &record(2, 0xF00A, &[0, 0, 0, 0, 5, 0, 0, 0]));
        let mut body = record(15, 0xF003, &[&first, shapes].concat());
        if let Some(mut m) = back {
            m.flags = 0xC00;
            body.extend(self.finish(m, None));
        }
        record(15, 0x040C, &record(15, 0xF002, &body))
    }

    /// 编上号，写出来。
    pub fn finish(&mut self, mut m: Made, at: Option<[i32; 4]>) -> Vec<u8> {
        if let Some([l, t, r, b]) = at {
            let [x, y] = self.middle;
            let frame = [
                t.saturating_add(y),
                l.saturating_add(x),
                r.saturating_add(x),
                b.saturating_add(y),
            ];
            m.more
                .extend(record(0, 0xF010, &frame.map(i32::to_le_bytes).concat()));
        }
        self.last += 1;
        m.write(self.last)
    }

    /// 组里的位置也是照整页写的，拆开就行。
    fn shapes(&mut self, list: &[Rec<'_>], out: &mut Vec<u8>) {
        for s in list {
            match s.kind {
                3001 => {
                    for g in s.all(2000) {
                        self.shapes(&g.kids, out);
                    }
                }
                3008 | 3010 | 3014 | 3016 | 3018 => {
                    if self.shape(s, out).is_none() {
                        self.out.skipped += 1;
                    }
                }
                // 个数、编号、动画。
                2001 | 2017 | 3002 | 3036 => {}
                _ => self.lack(),
            }
        }
    }

    fn shape(&mut self, s: &Rec<'_>, out: &mut Vec<u8>) -> Option<()> {
        let frame = |d: &[u8]| Some([i32_at(d, 0)?, i32_at(d, 4)?, i32_at(d, 8)?, i32_at(d, 12)?]);
        let mut m = Made::new(1);
        let style = s.data(3005);
        self.style(style, &mut m);
        for (i, id) in [464, 465].into_iter().enumerate() {
            match u8_at(s.data(3007), i) {
                Some(1 | 4) => m.set(id, 2),
                Some(2 | 3) => m.set(id, 4),
                _ => {}
            }
        }
        let mut turn = i16_at(style, 48).unwrap_or(0);
        let mut flips = u32::from(u8_at(style, 52).unwrap_or(0) & 3);
        let at = match s.kind {
            // 从哪点到哪点。
            3014 => {
                let [x, y, u, v] = frame(s.data(3015))?;
                (turn, flips) = (0, u32::from(u < x) | u32::from(v < y) << 1);
                m.kind = 20;
                [x.min(u), y.min(v), x.max(u), y.max(v)]
            }
            3016 => {
                let d = s.data(3035);
                let n = usize::from(u16_at(d, 0)?);
                m.points = (0..n)
                    .map_while(|i| Some([i32_at(d, 2 + i * 8)?, i32_at(d, 6 + i * 8)?]))
                    .collect();
                if u8_at(s.data(3017), 36).is_some_and(|v| v != 0) {
                    m.points.extend(m.points.first().copied());
                }
                // 顶点写的是转好、翻好的位置。
                (turn, flips) = (0, 0);
                m.fit()?
            }
            3018 => {
                let d = s.data(3019);
                let turn = i16_at(d, 24).unwrap_or(0);
                let part = [i32_at(d, 16)?, i32_at(d, 20)?];
                return self.arc(&m, frame(d)?, part, (turn, flips), out);
            }
            _ => {
                let d = s.data(3009);
                let kind = i16::from(*d.first()? as i8);
                let Some(known) = u16::try_from(kind + 4)
                    .ok()
                    .filter(|k| (1..=18).contains(k))
                else {
                    self.lack();
                    return Some(());
                };
                m.kind = known;
                // 能拖动的形状，把手的位置。
                let pull = i32::from(i16_at(d, 4)?);
                if matches!(m.kind, 2 | 5 | 7..=11 | 16) && (1..21600).contains(&pull) {
                    m.set(327, pull);
                }
                if turn == 0 {
                    turn = i16_at(d, 28)?;
                }
                if kind >= 0 && flips == 0 {
                    flips = match d.get(1).map(|v| v >> 5 & 3) {
                        Some(2) => 1,
                        Some(3) => 2,
                        _ => 0,
                    };
                }
                frame(d.get(12..)?)?
            }
        };
        m.flags |= flips << 6;
        // 先翻再逆时针转，框是没转的样子。97 版的角度顺时针算，只翻一边的反过来；横过来的，
        // 框也横过来写。
        let turn = i32::from(turn).rem_euclid(5760);
        let at = if (720..2160).contains(&turn) || (3600..5040).contains(&turn) {
            let [l, t, r, b] = at.map(i64::from);
            let turned = [l + r - b + t, t + b - r + l, l + r + b - t, t + b + r - l];
            turned.map(|v| (v / 2) as i32)
        } else {
            at
        };
        m.set(4, if matches!(flips, 1 | 2) { turn } else { -turn } * 4096);
        let kind = u8_at(s.data(3011), 0).map_or(0, stand);
        if let Some(p) = s.kid(4014) {
            // 备注页上幻灯片的样子。
            if kind == 0x0B || kind == 5 {
                return Some(());
            }
            m.kind = 75;
            let id = p.find(4036).and_then(|r| u32_at(r.data, 0));
            let n = id.and_then(|n| self.pictures.get(&n)).copied();
            m.set(260, n.map_or(0x7FFF_FFFF, |n| n as i32));
        }
        holder(&mut m, kind);
        if let Some(t) = s.kid(4001) {
            self.words(t, &mut m);
        }
        out.extend(self.finish(m, Some(at)));
        Some(())
    }

    /// 弧线：填充的是扇形，线只画弧。`at` 是整个椭圆；`part` 是从哪个角度起、转多少，单位和
    /// `turn` 一样是十六分之一度。
    pub fn arc(
        &mut self,
        m: &Made,
        at: [i32; 4],
        part: [i32; 2],
        (turn, flips): (i16, u32),
        out: &mut Vec<u8>,
    ) -> Option<()> {
        let [l, t, r, b] = at.map(f64::from);
        let [from, sweep] = part.map(|v| (f64::from(v) / 16.0).clamp(-360.0, 360.0));
        let ([x, y], [w, h]) = (
            [(l + r) / 2.0, (t + b) / 2.0],
            [(r - l) / 2.0, (b - t) / 2.0],
        );
        // 先翻再逆时针转，绕着椭圆的中心。
        let (sin, cos) = (f64::from(turn) / 16.0).to_radians().sin_cos();
        let [across, down] = [1, 2].map(|bit| if flips & bit != 0 { -1.0 } else { 1.0 });
        let line: Vec<[i32; 2]> = (0..=72)
            .map(|i| {
                let a = (from + sweep * f64::from(i) / 72.0).to_radians();
                let (u, v) = (across * w * a.cos(), down * -h * a.sin());
                [
                    (x + u * cos + v * sin).round() as i32,
                    (y - u * sin + v * cos).round() as i32,
                ]
            })
            .collect();
        let middle = [x as i32, y as i32];
        let mut pie = vec![middle];
        pie.extend(&line);
        pie.push(middle);
        let on = |id: u16| {
            let v = m.props.iter().find(|p| p.0 == id);
            v.is_some_and(|p| p.1 & 0x18 != 0)
        };
        for (points, id, off) in [(pie, 447, 511), (line, 511, 447)] {
            if !on(id) {
                continue;
            }
            let mut m = m.clone();
            m.points = points;
            m.set(off, if off == 511 { 0x8_0000 } else { 0x10_0000 });
            let at = m.fit()?;
            out.extend(self.finish(m, Some(at)));
        }
        Some(())
    }

    /// 线、填充和阴影。
    fn style(&mut self, d: &[u8], m: &mut Made) {
        let at = |i: usize| u8_at(d, i).unwrap_or(0);
        // 磅数，和复合线的种类。
        let (width, lines) = match at(3) {
            1 => (2, 0),
            2 => (3, 0),
            3 => (6, 0),
            4 => (8, 0),
            5 => (10, 0),
            6 => (3, 1),
            7 => (4, 3),
            8 => (4, 2),
            9 => (6, 4),
            _ => (1, 0),
        };
        m.set(
            511,
            if d.first() == Some(&0) {
                0x8_0008
            } else {
                0x8_0000
            },
        );
        m.set(448, color(d, 4) as i32);
        m.set(459, width * 12700);
        m.set(461, lines);
        m.set(
            462,
            [0, 2, 1, 6, 8]
                .get(usize::from(at(1)))
                .copied()
                .unwrap_or(0),
        );
        m.set(385, color(d, 20) as i32);
        m.set(387, color(d, 24) as i32);
        m.set(
            447,
            if d.get(12) == Some(&0) {
                0x10_0010
            } else {
                0x10_0000
            },
        );
        let id = at(16);
        match at(13) {
            2 => m.set(385, 0x0800_0000),
            3 => m.set(386, 0x8000),
            4 => {
                if let Some(n) = self.pattern(id) {
                    m.set(384, 1);
                    m.set(390, n as i32);
                }
            }
            5 => gradient(m, id, at(17), (at(19) == 2).then_some(at(18))),
            how @ (6 | 7) => {
                m.set(384, i32::from(how) - 4);
                match self.pictures.get(&u32::from(id)) {
                    Some(n) => m.set(390, *n as i32),
                    None => self.lack(),
                }
            }
            _ => {}
        }
        if d.get(28) == Some(&0) {
            m.set(575, 0x2_0002);
            m.set(513, color(d, 30) as i32);
            if at(29) == 2 {
                m.set(516, 0x8000);
            }
            for (id, i) in [(517, 36), (518, 40)] {
                let v = i32_at(d, i).unwrap_or(0).clamp(-10000, 10000);
                m.set(id, v * 3175 / 2);
            }
        }
    }

    fn words(&self, r: &Rec<'_>, m: &mut Made) {
        let atom = r.data(4000);
        let gap = |i: usize| i32_at(atom, i).unwrap_or(0).clamp(0, 10000) * 3175 / 2;
        for (id, at) in [(129, 0), (130, 4), (131, 0), (132, 4)] {
            m.set(id, gap(at));
        }
        let how = u8_at(atom, 8).unwrap_or(4);
        m.set(133, if how & 4 == 0 { 2 } else { 0 });
        m.set(191, if how & 1 == 0 { 0x2_0000 } else { 0x2_0002 });
        m.set(135, i32::from(u8_at(atom, 12).unwrap_or(0) >> 4 & 7));
        let Some(zone) = r.kid(4002).or_else(|| r.kid(4068)) else {
            return;
        };
        let Some(t) = zone.kid(4064) else { return };
        let part = |sub: u8| {
            let mut own = t.kids.iter().chain(t.all(2028).flat_map(|k| &k.kids));
            own.find(|k| k.kind == 2030 && k.sub == sub)
                .map_or(&[][..], |k| k.data)
        };
        let raw = part(53);
        if raw.is_empty() {
            return;
        }
        // 每一段字：到第几个字节为止，格式写在哪。没写的用默认的那一份。
        let runs = |sub: u8, size: usize, plain: u16| {
            let mut to = 0;
            let mut out: Vec<(usize, &[u8])> = Vec::new();
            for one in part(sub).chunks_exact(size) {
                to = raw.len().min(to + u32_at(one, 0).unwrap_or(0) as usize);
                out.push((to, &one[20..]));
            }
            if to < raw.len() {
                out.push((raw.len(), t.data(plain)));
            }
            out
        };
        let (letters, paras) = (runs(47, 44, 4066), runs(48, 72, 4067));

        let mut marks = Vec::new();
        let mut at = 0usize;
        for one in part(49).chunks_exact(24) {
            let id = u32_at(one, 20).unwrap_or(u32::MAX);
            if let Some(f) = self.fields.get(&id) {
                marks.push((at, *f));
            }
            at = at.saturating_add(u32_at(one, 0).unwrap_or(0) as usize);
        }
        let kind = u32_at(zone.data(4003), 0).filter(|k| *k < 9).unwrap_or(4);
        let ruler = u32_at(zone.data(4021), 0).unwrap_or(u32::MAX);
        self.text((kind, ruler), raw, [&letters, &paras], &marks, m);
    }

    /// 一段文字。`kind` 是正文、标题之类和用哪把标尺；`runs` 是每段字、每个段落到第几个字节为止，
    /// 格式写在哪；`marks` 是第几个字节换成哪一种域。
    pub fn text(
        &self,
        (kind, ruler): (u32, u32),
        raw: &[u8],
        runs: [&[(usize, &[u8])]; 2],
        marks: &[(usize, u16)],
        m: &mut Made,
    ) {
        let [letters, paras] = runs;
        let mut text: Vec<u16> = Vec::new();
        // 每个字节对应第几个字。
        let mut moved = Vec::with_capacity(raw.len() + 1);
        let mut style = Vec::new();
        let mut i = 0;
        let mut ends = Vec::new();
        for (to, d) in letters {
            let from = text.len();
            let id = u32::from(u16_at(d, 0).unwrap_or(0));
            let e = self.encoding(id);
            while i < *to {
                moved.push(text.len());
                let c = raw[i];
                match e {
                    _ if c < 32 => text.push(u16::from(c)),
                    None => text.push(0xF000 | u16::from(c)),
                    Some(e) => {
                        let (s, n) = word6::letter(&raw[i..], e);
                        moved.extend(std::iter::repeat_n(text.len(), n - 1));
                        text.extend(s.encode_utf16());
                        i += n - 1;
                    }
                }
                i += 1;
            }
            ends.push((text.len() - from, *d, e.is_none()));
        }
        moved.push(text.len());
        // 97 版的长度算上了最后没写出来的段落标记。
        let mut from = 0;
        for (i, (to, d)) in paras.iter().enumerate() {
            let to = moved.get(*to).copied().unwrap_or(text.len());
            let count = to.saturating_sub(from) + usize::from(i + 1 == paras.len());
            from = to;
            if count > 0 {
                self.para(d, count, &mut style);
            }
        }
        for (i, (count, d, symbol)) in ends.iter().enumerate() {
            let count = count + usize::from(i + 1 == ends.len());
            if count > 0 {
                run(d, count, *symbol, &mut style);
            }
        }

        let mut body = record(0, 0x0F9F, &kind.to_le_bytes());
        let wide: Vec<u8> = text.iter().flat_map(|c| c.to_le_bytes()).collect();
        body.extend(record(0, 0x0FA0, &wide));
        body.extend(record(0, 0x0FA1, &style));
        if let Some(r) = self.rulers.get(&ruler) {
            body.extend(record(0, 0x0FA6, r));
        }
        // 日期、页眉之类：占一个字的位置。
        for (at, kind) in marks {
            if let Some(pos) = moved.get(*at) {
                let kind = match kind {
                    0..=13 => 0x0FF7,
                    14 => 0x0FF9,
                    15 => 0x0FFA,
                    _ => 0x0FD8,
                };
                body.extend(record(0, kind, &(*pos as u32).to_le_bytes()));
            }
        }
        m.more.extend(record(15, 0xF00D, &body));
    }

    /// 这种字体的文字用什么编码；符号字体没有。
    fn encoding(&self, font: u32) -> Option<&'static Encoding> {
        let Some((name, set)) = self.fonts.get(&font) else {
            return Some(codepage(self.page));
        };
        (*set != 2).then(|| codepage(word6::page_of(*set, name).unwrap_or(self.page)))
    }

    fn para(&self, d: &[u8], count: usize, out: &mut Vec<u8>) {
        let v = |i: usize| u16_at(d, i).unwrap_or(0);
        let long = |i: usize| i32_at(d, i).unwrap_or(0);
        out.extend((count as u32).to_le_bytes());
        out.extend(u16::from(u8_at(d, 24).unwrap_or(0).min(4)).to_le_bytes());
        out.extend(0x78FFu32.to_le_bytes());
        // 有没有项目符号，用不用自己的字体、颜色、大小。
        let on = v(0);
        let flags = on & 1 | on >> 1 & 2 | on >> 2 & 4 | on >> 3 & 8;
        let font = if on & 4 != 0 {
            u32::from(v(8))
        } else {
            u32::MAX
        };
        let raw = [v(6) as u8];
        let mark = match self.encoding(font) {
            Some(e) => word6::letter(&raw, e).0.encode_utf16().next().unwrap_or(0),
            None => u16::from(raw[0]),
        };
        for x in [flags, mark, v(8), v(12), v(2), v(4), v(28)] {
            out.extend(x.to_le_bytes());
        }
        let line = if d.is_empty() { 100 } else { long(32) };
        for x in [line, long(36), long(40)] {
            out.extend(percent(x).to_le_bytes());
        }
    }
}

/// 一段字的格式。
fn run(d: &[u8], count: usize, symbol: bool, out: &mut Vec<u8>) {
    let v = |i: usize| u16_at(d, i).unwrap_or(0);
    out.extend((count as u32).to_le_bytes());
    // 粗体、斜体、下划线、阴影、浮雕。
    let mask = 0x0F_0217 | if symbol { 0x80_0000 } else { 0 };
    out.extend(u32::to_le_bytes(mask));
    out.extend((v(8) & 0x217).to_le_bytes());
    out.extend(v(0).to_le_bytes());
    if symbol {
        out.extend(v(0).to_le_bytes());
    }
    out.extend((if d.is_empty() { 18 } else { v(4) }).to_le_bytes());
    let ink = if d.is_empty() {
        0x0100_0000
    } else {
        u32_at(d, 10).unwrap_or(0)
    };
    out.extend(ink.to_le_bytes());
    out.extend((i32_at(d, 16).unwrap_or(0).clamp(-100, 100) as i16).to_le_bytes());
}

/// 渐变：第几种走向、哪一种变化、（现成的颜色）。
pub fn gradient(m: &mut Made, id: u8, way: u8, ready: Option<u8>) {
    let get = |m: &Made, id: u16| m.props.iter().find(|p| p.0 == id).map_or(0, |p| p.1);
    let mut stops: Vec<(u32, u32)> = match ready.and_then(|n| READY.get(usize::from(n))) {
        Some(list) => list
            .iter()
            .map(|(at, c)| (*at, c >> 16 | c & 0xFF00 | (c & 0xFF) << 16))
            .collect(),
        None => vec![(0, get(m, 385)), (100, get(m, 387))],
    };
    let turned = |list: &[(u32, u32)]| -> Vec<(u32, u32)> {
        list.iter().rev().map(|(at, c)| (100 - at, *c)).collect()
    };
    if (1..=4).contains(&id) {
        m.set(384, 7);
        m.set(395, [90, 0, 45, 315][usize::from(id) - 1] << 16);
        if way == 1 || way == 3 {
            stops = turned(&stops);
        }
        // 走到中间再折回来。
        if way >= 2 {
            let back = turned(&stops);
            stops = (stops.iter().map(|(at, c)| (at / 2, *c)))
                .chain(back.iter().map(|(at, c)| (50 + at / 2, *c)))
                .collect();
        }
    } else {
        m.set(384, 5);
        // 从角上，或者从中间散开。
        let [x, y] = if id == 5 {
            [i32::from(way & 1), i32::from(way >= 2)].map(|v| v << 16)
        } else {
            if way == 1 {
                stops = turned(&stops);
            }
            [0x8000; 2]
        };
        for (id, v) in [(397, x), (398, y), (399, x), (400, y)] {
            m.set(id, v);
        }
    }
    m.set(396, 100);
    let n = stops.len() as u16;
    let mut d = [n, n, 8].map(u16::to_le_bytes).concat();
    for (at, c) in stops {
        d.extend(c.to_le_bytes());
        d.extend((at * 65536 / 100).to_le_bytes());
    }
    m.extra.push((407, d));
}

/// 现成的渐变：在百分之几处是什么颜色。
const READY: [&[(u32, u32)]; 16] = [
    // 红日西斜、金乌坠地、暮霭沉沉、雨后初晴
    &[
        (0, 0x00_0082),
        (30, 0x66_008F),
        (65, 0xBA_0066),
        (90, 0xFF_0000),
        (100, 0xFF_8200),
    ],
    &[
        (0, 0x00_0000),
        (20, 0x00_0040),
        (50, 0x40_0040),
        (75, 0x8F_0040),
        (90, 0xF2_7300),
        (100, 0xFF_BF00),
    ],
    &[
        (0, 0x00_0000),
        (40, 0x0A_128C),
        (70, 0x18_1CC7),
        (88, 0x70_05D4),
        (100, 0x8C_3D91),
    ],
    &[
        (0, 0x5E_9EFF),
        (40, 0x85_C2FF),
        (70, 0xC4_D6EB),
        (100, 0xFF_EBFA),
    ],
    // 羊皮纸、红木、薄雾浓云、茵茵绿原
    &[(0, 0xFF_EFD1), (65, 0xF0_EBD5), (100, 0xD1_C39F)],
    &[
        (0, 0xD6_B19C),
        (30, 0xD4_9E6C),
        (70, 0xA6_5528),
        (100, 0x66_3012),
    ],
    &[
        (0, 0x84_88C4),
        (53, 0xD4_DEFF),
        (83, 0xD4_DEFF),
        (100, 0x96_AB94),
    ],
    &[(0, 0xDD_EBCF), (50, 0x9C_B86E), (100, 0x15_6B13)],
    // 碧海青天、熊熊火焰、彩虹出岫、金色年华
    &[
        (0, 0x03_D4A8),
        (25, 0x21_D6E0),
        (75, 0x00_87E6),
        (100, 0x00_5CBF),
    ],
    &[
        (0, 0xFF_F200),
        (45, 0xFF_7A00),
        (70, 0xFF_0300),
        (100, 0x4D_0808),
    ],
    &[
        (0, 0xA6_03AB),
        (21, 0x08_19FB),
        (35, 0x1A_8D48),
        (52, 0xFF_FF00),
        (73, 0xEE_3F17),
        (88, 0xE8_1766),
        (100, 0xA6_03AB),
    ],
    &[
        (0, 0xE6_DCAC),
        (12, 0xE6_D78A),
        (30, 0xC7_AC4C),
        (45, 0xE6_D78A),
        (77, 0xC7_AC4C),
        (100, 0xE6_DCAC),
    ],
    // 铜黄色、铬色、银波荡漾、宝石蓝
    &[
        (0, 0x82_5600),
        (13, 0xFF_A800),
        (28, 0x82_5600),
        (43, 0xFF_A800),
        (58, 0x82_5600),
        (72, 0xFF_A800),
        (87, 0x82_5600),
        (100, 0xFF_A800),
    ],
    &[
        (0, 0xFF_FFFF),
        (16, 0x1F_1F1F),
        (18, 0xFF_FFFF),
        (42, 0x63_6363),
        (53, 0xCF_CFCF),
        (66, 0xCF_CFCF),
        (76, 0x1F_1F1F),
        (79, 0xFF_FFFF),
        (100, 0x7F_7F7F),
    ],
    &[
        (0, 0xFF_FFFF),
        (7, 0xE6_E6E6),
        (32, 0x7D_8496),
        (47, 0xE6_E6E6),
        (85, 0x7D_8496),
        (100, 0xE6_E6E6),
    ],
    &[
        (0, 0x00_0082),
        (13, 0x00_47FF),
        (28, 0x00_0082),
        (43, 0x00_47FF),
        (58, 0x00_0082),
        (72, 0x00_47FF),
        (87, 0x00_0082),
        (100, 0x00_47FF),
    ],
];

/// 图案，8 × 8 点，每行一个字节。
const PATTERNS: [u64; 38] = [
    0xFFFF_FFFF_FFFF_FFFF,
    0x0000_0000_0000_0000,
    0xDDFF_77FF_DDFF_77FF,
    0x8000_0800_8000_0800,
    0xDD77_DD77_DD77_DD77,
    0x8800_2200_8800_2200,
    0xAA55_AA55_AA55_AA55,
    0x8822_8822_8822_8822,
    0x8844_2211_8844_2211,
    0x1122_4488_1122_4488,
    0xAAAA_AAAA_AAAA_AAAA,
    0xFF00_FF00_FF00_FF00,
    0x81C0_6030_180C_0603,
    0x8103_060C_1830_60C0,
    0x8888_8888_8888_8888,
    0xFF00_0000_FF00_0000,
    0xB130_031B_D8C0_0C8D,
    0x8010_0220_0108_4004,
    0xFF80_8080_8080_8080,
    0xFF88_8888_FF88_8888,
    0xFF80_8080_FF08_0808,
    0xEEDD_BB77_EEDD_BB77,
    0x7FFF_FFFF_F7FF_FFFF,
    0x0088_4422_1100_0000,
    0x0011_2244_8800_0000,
    0x8080_8080_0808_0808,
    0xF000_0000_0F00_0000,
    0x8142_2418_8142_2418,
    0x8000_2200_0800_2200,
    0x1038_7CFE_7C38_1000,
    0x0102_0408_1824_4281,
    0xC1E0_7038_1C0E_0783,
    0x8307_0E1C_3870_E0C1,
    0xCCCC_CCCC_CCCC_CCCC,
    0xFFFF_0000_FFFF_0000,
    0xF0F0_F0F0_0F0F_0F0F,
    0x6699_9966_6699_9966,
    0x8142_2418_1824_4281,
];

#[cfg(test)]
pub(super) mod tests {
    use super::super::{compound, convert};

    fn rec(kind: u16, sub: u8, d: &[u8]) -> Vec<u8> {
        let mut out = kind.to_le_bytes().to_vec();
        out.extend([0; 6]);
        out.extend((d.len() as u32).to_le_bytes());
        out.extend([sub, 0, 0, 0]);
        out.extend(d);
        out
    }

    fn ints(v: &[i32]) -> Vec<u8> {
        v.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    /// 细黑线、`fill` 填充。
    fn look(fill: &[u8], turn: i16, flips: u8) -> Vec<u8> {
        let mut d = vec![0; 56];
        d[1] = 3;
        d[7] = 1;
        d[12..12 + fill.len()].copy_from_slice(fill);
        d[20..28].copy_from_slice(&[255, 0, 0, 0xFE, 0, 0, 255, 0xFE]);
        d[28] = 1;
        d[48..50].copy_from_slice(&turn.to_le_bytes());
        d[52] = flips;
        rec(3005, 0, &d)
    }

    fn frame(shape: i8, at: [i32; 4]) -> Vec<u8> {
        let mut d = vec![shape as u8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        d.extend(ints(&at));
        d.extend([0; 12]);
        rec(3009, 0, &d)
    }

    /// 一段文字，分成几种字；整段是一种段落。
    fn words(text: &[u8], letters: &[(u32, u16, u16)], para: &[u8], marks: &[i32]) -> Vec<u8> {
        let mut runs = Vec::new();
        for (n, font, flags) in letters {
            let mut d = n.to_le_bytes().to_vec();
            d.resize(20, 0);
            d.extend([*font, 0, 24, 0, *flags].map(u16::to_le_bytes).concat());
            d.extend([0, 0, 0, 1]);
            d.resize(44, 0);
            runs.extend(d);
        }
        let mut paras = (text.len() as u32).to_le_bytes().to_vec();
        paras.resize(20, 0);
        paras.extend(para);
        paras.resize(72, 0);
        let mut fields = Vec::new();
        for v in marks.chunks_exact(2) {
            let mut d = v[0].to_le_bytes().to_vec();
            d.resize(20, 0);
            d.extend(v[1].to_le_bytes());
            fields.extend(d);
        }
        let parts = [
            rec(2030, 53, text),
            rec(2030, 47, &runs),
            rec(2030, 48, &paras),
            rec(2030, 49, &fields),
        ];
        let mut head = ints(&[58, 29]);
        head.extend([4, 0, 0, 0, 0x20, 0, 0, 0]);
        let zone = [
            rec(4003, 0, &ints(&[1])),
            rec(4021, 0, &ints(&[1])),
            rec(4064, 0, &parts.concat()),
        ];
        let body = [rec(4000, 0, &head), rec(4002, 0, &zone.concat())];
        rec(4001, 0, &body.concat())
    }

    fn page(id: i32, shapes: &[Vec<u8>], more: &[u8]) -> Vec<u8> {
        let mut info = vec![0; 24];
        (info[16], info[20]) = (1, 1);
        let scheme: Vec<u8> = (0..8).flat_map(|i| [i * 16, 0, 0, 0]).collect();
        let scheme = [ints(&[8]), scheme].concat();
        let body = [
            rec(1007, 0, &ints(&[id, i32::MIN])),
            rec(1005, 0, &info),
            rec(1012, 0, &rec(2031, 0, &scheme)),
            rec(3000, 0, &shapes.concat()),
            more.to_vec(),
        ];
        body.concat()
    }

    /// 一份什么都有一点的演示文稿。
    pub fn deck() -> Vec<u8> {
        let name = |name: &str, set: u8| {
            let mut d = vec![0; 28];
            d[23] = set;
            d.extend(name.as_bytes());
            d.resize(60, 0);
            rec(4022, 0, &rec(4023, 0, &d))
        };
        let item = |d: Vec<u8>, id: u8| [d, rec(2017, id, &[])].concat();
        let ruler = ints(&[0, 0, 216, -100, 0, 0, 0, 0, 0, 0, 3, 576, 1]);
        let ruler = [rec(4019, 0, &ruler), rec(4070, 0, &ints(&[900, 1]))].concat();
        let mut wmf = [1u16, 9, 0x300, 12, 0, 0, 3, 0, 0]
            .map(u16::to_le_bytes)
            .concat();
        wmf.extend([3, 0, 0, 0, 0, 0]);
        let shown = rec(4038, 0, &ints(&[0, 0, 0, 576, 288]));
        let shown = rec(
            4028,
            0,
            &rec(4037, 0, &[shown, rec(4033, 0, &wmf)].concat()),
        );
        let env = [
            rec(
                2005,
                25,
                &[item(name("Arial", 0), 0), item(name("Wingdings", 2), 1)].concat(),
            ),
            rec(2006, 0, &item(shown, 7)),
            rec(2027, 0, &item(rec(4056, 0, &[16, 0]), 1)),
            rec(4016, 0, &item(rec(4069, 0, &ruler), 1)),
        ];
        let solid = look(&[0, 1], 0, 0);
        // 有项目符号，用第二种字体，居中，行距 90%，段前 6 磅。
        let mut marked = vec![5, 0, 0, 0, 0, 0, b'n', 0, 1, 0, 0, 0, 100, 0];
        marked.resize(24, 0);
        marked.extend([1, 0, 0, 0, 1, 0, 0, 0]);
        marked.extend(ints(&[90, -6, 0]));
        let master = page(
            i32::MIN,
            &[rec(
                3008,
                0,
                &[frame(-3, [-2880, -2160, -2780, 2160]), solid.clone()].concat(),
            )],
            &rec(
                3008,
                28,
                &[frame(-3, [-2880, -2160, 2880, 2160]), solid.clone()].concat(),
            ),
        );
        let said = [
            rec(3011, 0, &[0x0E, 0, 0, 0, 0, 0, 0, 0]),
            frame(-3, [0, 0, 100, 100]),
            words(b"Say this", &[], &[], &[]),
        ];
        let notes = rec(1008, 0, &rec(3000, 0, &rec(3010, 0, &said.concat())));
        let title = [
            rec(3011, 0, &[0x0C, 0, 0, 0, 0, 0, 0, 0]),
            frame(-3, [-2000, -1800, 2000, -1200]),
            words(
                b"Caf\xE9 J\x95 *",
                &[(4, 0, 1), (2, 1, 0), (3, 0, 0)],
                &marked,
                &[8, -1, 1, 1],
            ),
        ];
        let polygon = [&[3, 0][..], &ints(&[0, 0, 200, 0, 200, 100])].concat();
        let shapes = [
            rec(3010, 0, &title.concat()),
            // 横过来的长方形。
            rec(
                3008,
                0,
                &[frame(-3, [0, 0, 400, 200]), look(&[1], 90 * 16, 0)].concat(),
            ),
            rec(
                3008,
                0,
                &[frame(1, [0, 0, 400, 200]), look(&[0, 5, 0, 0, 1, 2], 0, 0)].concat(),
            ),
            rec(
                3008,
                0,
                &[frame(0, [0, 0, 400, 200]), look(&[0, 4, 0, 0, 9], 0, 0)].concat(),
            ),
            rec(
                3001,
                0,
                &rec(
                    2000,
                    15,
                    &[
                        rec(2001, 0, &ints(&[2])),
                        rec(
                            3014,
                            0,
                            &[
                                rec(3015, 0, &ints(&[500, 0, 100, 300])),
                                solid.clone(),
                                rec(3007, 0, &[0, 4]),
                            ]
                            .concat(),
                        ),
                        rec(
                            3016,
                            0,
                            &[
                                rec(3017, 0, &[0; 40]),
                                rec(3035, 29, &polygon),
                                look(&[1], 270 * 16, 0),
                            ]
                            .concat(),
                        ),
                    ]
                    .concat(),
                ),
            ),
            rec(
                3018,
                0,
                &[
                    rec(3019, 0, &ints(&[0, 0, 1000, 1000, 0, 90 * 16, 0])),
                    solid,
                ]
                .concat(),
            ),
            rec(
                3008,
                0,
                &[
                    frame(-3, [0, 0, 600, 300]),
                    look(&[1], 0, 0),
                    rec(4014, 0, &rec(4053, 0, &rec(4036, 0, &ints(&[7])))),
                ]
                .concat(),
            ),
        ];
        let first = [page(256, &shapes, &notes)].concat();
        let feet = [
            rec(4058, 0, &[0, 0x51, 0, 0, 0x65, 0, 0, 1]),
            rec(4026, 48, b"The foot"),
        ];
        let second = page(257, &[], &rec(4057, 0, &feet.concat()));
        let slides = [
            rec(2001, 0, &ints(&[2])),
            rec(1006, 0, &first),
            rec(1006, 0, &second),
        ];
        let mut atom = ints(&[5760, 4320, 4320, 5760]);
        atom.resize(44, 0);
        atom[18] = 1;
        let doc = [
            rec(1001, 0, &atom),
            rec(1010, 0, &env.concat()),
            rec(2000, 11, &rec(1016, 0, &master)),
            rec(2000, 10, &slides.concat()),
        ];
        rec(3, 0, &rec(1000, 0, &doc.concat()))
    }

    #[test]
    fn reads_everything() {
        let file = compound("PowerPoint Document", &deck());
        let pkg = convert(&file).unwrap();
        assert_eq!((&pkg.lacks[..], pkg.skipped), (&[][..], 0));
        let one = pkg.text("ppt/slides/slide1.xml").unwrap();
        let shapes: Vec<&str> = one.split("<spPr>").skip(1).collect();
        for (n, want) in [
            // 标题：位置从幻灯片的中心算起，文字靠下。
            (
                0,
                "<off x=\"1397000\" y=\"571500\"/><ext cx=\"6350000\" cy=\"952500\"/>",
            ),
            (0, "anchor=\"b\""),
            (0, "algn=\"ctr\""),
            (
                0,
                "<spcPct val=\"90000\"/></lnSpc><spcBef><spcPts val=\"600\"/>",
            ),
            (
                0,
                "<buFont typeface=\"Wingdings\"/><buChar char=\"n\"/><tabLst><tab pos=\"1428750\" algn=\"r\"/>",
            ),
            (0, "sz=\"2400\" b=\"1\""),
            (0, "<t>Café</t>"),
            (
                0,
                "<sym typeface=\"Wingdings\"/></rPr><t>\u{f020}\u{f04a}</t>",
            ),
            (0, "<t>• </t>"),
            (0, "<fld type=\"slidenum\">"),
            // 逆时针转 90 度，框照没转的写。
            (
                1,
                "<xfrm rot=\"16200000\"><off x=\"4572000\" y=\"3429000\"/><ext cx=\"635000\" cy=\"317500\"/>",
            ),
            (
                1,
                "<noFill/><ln w=\"12700\"><solidFill><srgbClr val=\"100000\">",
            ),
            // 从左到右，走到中间再折回来。
            (2, "prst=\"triangle\""),
            (
                2,
                "<gs pos=\"0\"><srgbClr val=\"FF0000\"></srgbClr></gs><gs pos=\"50000\"><srgbClr val=\"0000FF\">",
            ),
            (
                3,
                "<duotone><srgbClr val=\"FF0000\"/><srgbClr val=\"0000FF\"/></duotone>",
            ),
            (4, "<xfrm flipH=\"1\"><off x=\"4730750\""),
            (4, "<tailEnd type=\"stealth\""),
            // 没有闭合的折线，顶点已经转好。
            (
                5,
                "<xfrm><off x=\"4572000\" y=\"3429000\"/><ext cx=\"317500\" cy=\"158750\"/>",
            ),
            (5, "<pt x=\"200\" y=\"100\"/></lnTo></path>"),
            (6, "<moveTo><pt x=\"0\" y=\"500\"/>"),
            (7, "<moveTo><pt x=\"500\" y=\"500\"/>"),
        ] {
            assert!(shapes[n].contains(want), "{n} {want}\n{}", shapes[n]);
        }
        assert!(one.contains("<pic>"), "{one}");
        let notes = pkg.text("ppt/notesSlides/notesSlide1.xml").unwrap();
        assert!(notes.contains("Say this"), "{notes}");
        let master = pkg.text("ppt/slideMasters/slideMaster1.xml").unwrap();
        assert!(
            master.contains("<bg>") && master.contains("srgbClr val=\"FF0000\""),
            "{master}"
        );
        assert!(pkg.has("ppt/slides/slide2.xml") && !pkg.has("ppt/slides/slide3.xml"));
    }

    #[test]
    fn tells_what_is_missing() {
        let d = deck();
        // 说有两张，只剩一张多一点。
        let pkg = convert(&compound("PowerPoint Document", &d[..d.len() - 600])).unwrap();
        assert!(pkg.skipped > 0);
        // 不认识的一种形状。
        let mut d = d;
        let at = d
            .windows(12)
            .position(|w| w[..2] == 3014u16.to_le_bytes() && w[2..8] == [0; 6]);
        d[at.unwrap()] = 0xFF;
        let pkg = convert(&compound("PowerPoint Document", &d)).unwrap();
        assert_eq!(pkg.lacks.len(), 1);
    }

    #[test]
    fn samples() {
        let Some(dir) = std::env::var_os("ARIADNE_OLD_SAMPLES") else {
            return;
        };
        let d = std::fs::read(std::path::Path::new(&dir).join("slideshow/PPT95.ppt")).unwrap();
        let pkg = convert(&d).unwrap();
        assert_eq!((&pkg.lacks[..], pkg.skipped), (&[][..], 0));
        assert!(pkg.has("ppt/slides/slide42.xml") && !pkg.has("ppt/slides/slide43.xml"));
        // 文件里另有一份只有文字的，应该和幻灯片上的一样。
        let file = specular_cfb::Cfb::open(&d).unwrap();
        let plain = file.read("Text_Content").unwrap();
        let plain = encoding_rs::WINDOWS_1252
            .decode_without_bom_handling(&plain)
            .0;
        // 有两处是符号字体的字。
        let plain = plain.replace('Ô', "\u{f0d4}").replace('º', "\u{f0ba}");
        let clean = |s: &str| s.split_whitespace().collect::<String>();
        let mut shown = String::new();
        for n in 1..=42 {
            let slide = pkg.xml(&format!("ppt/slides/slide{n}.xml")).unwrap();
            shown += &clean(&slide.words());
        }
        let lost: Vec<&str> = plain
            .split(['\r', '\n', '\0'])
            .filter(|l| !shown.contains(&clean(l)))
            .collect();
        assert!(lost.is_empty(), "{lost:?}");
    }
}
