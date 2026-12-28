//! Windows 版 PowerPoint 4.0 的演示文稿：换成 97 版的记录，再由 `ppt.rs` 读。
//!
//! 整个文件是一张表，列着每一块数据在哪；块和块之间用编号互相指。位置以幻灯片的中心为原点，
//! 每段、每段字的格式都写全了。
//!
//! 各块的含义参照 libmwaw 0.3.23 的 PowerPoint3Parser
//! （MPL-2.0 或 LGPL-2.1 以上，<https://sourceforge.net/projects/libmwaw/>）。

use std::collections::HashMap;

use super::escher::{Made, record};
use super::ppt95::{Old, Writer, bitmap, gradient, holder, metafile, ruler};
use super::{i16_at, u8_at, u16_at, u32_at};

/// 第几块。
type Id = u32;

struct Reader<'a> {
    d: &'a [u8],
    out: Writer,
    /// 配色方案：每种八个颜色，红绿蓝从低位往高位写。
    schemes: HashMap<u32, [u32; 8]>,
    /// 另外调出来的颜色。
    colors: HashMap<u32, u32>,
    /// 还能再读多少字节：坏文件会让很多编号指着同一块。
    left: usize,
}

/// 换成 97 版的记录。`page` 是文字的代码页。
pub fn lift(d: &[u8], page: u16) -> Option<Old> {
    if d.get(..8)? != [0xED, 0xDE, 0xAD, 0x0B, 4, 0, 0, 0] {
        return None;
    }
    let mut r = Reader {
        d,
        out: Writer::new(page, [0; 2]),
        schemes: HashMap::new(),
        colors: HashMap::new(),
        left: d.len().saturating_mul(4),
    };
    let info = r.zone(u16_at(d, 22)?.into()).filter(|z| z.len() == 146)?;
    let [l, t, r1, b1] = slide(info)?;
    r.out.middle = [-l, -t];
    let id = |at: usize| u32_at(info, at).unwrap_or(0);

    r.palette(id(86));
    for (n, s) in r.list(id(82)) {
        let one = |i: usize| rgb(s, 54 + i * 8);
        r.schemes.insert(n, std::array::from_fn(one));
    }
    // 字体直接写在表里，写法和 Windows 的 LOGFONT 一样。
    for (n, f) in r.items(id(98)) {
        let name = f.get(18..50).unwrap_or(&[]);
        r.out.font(n, name, u8_at(f, 13).unwrap_or(0));
    }
    for (n, z) in r.list(id(78)) {
        let at = |i: usize| i32::from(i16_at(z, i * 2).unwrap_or(0));
        let count = usize::from(u16_at(z, 24).unwrap_or(0));
        let tabs = z
            .get(26..)
            .unwrap_or(&[])
            .chunks_exact(4)
            .take(count.min(100));
        let tabs = tabs.map(|t| [0, 2].map(|i| i16_at(t, i).unwrap_or(0).into()));
        let levels = std::array::from_fn(at);
        r.out.rulers.insert(n, ruler(levels, 576, tabs.collect()));
    }
    let pictures = r.zone(id(74)).and_then(|z| u32_at(z, 0)).unwrap_or(0);
    // 几项指着同一份数据的，只取一次；总共不会比文件大。
    let mut room = d.len();
    let mut kept = HashMap::new();
    for (n, p) in r.list(pictures) {
        let found = r.picture(p);
        let one = *kept
            .entry(found.map(|(z, s)| (z.as_ptr(), s)))
            .or_insert_with(|| {
                let drawn = found.filter(|(z, _)| {
                    let left = room.checked_sub(z.len());
                    room = left.unwrap_or(room);
                    left.is_some()
                });
                let made = drawn.map(|(z, sides)| blip(z, sides));
                r.out.keep(&made.unwrap_or_default())
            });
        r.out.pictures.insert(n, one);
    }

    let (mut masters, mut slides, mut notes) = (Vec::new(), Vec::new(), Vec::new());
    if let Some(m) = r.zone(id(42)).and_then(|m| r.zone(u32_at(m, 8)?)) {
        r.page(m, Role::Master, (MASTER, 0), &mut masters);
    }
    let order = r.zone(id(34)).and_then(|z| r.zone(u32_at(z, 6)?))?;
    let count = usize::from(u16_at(order, 0)?);
    for n in 0..count {
        let head = u32_at(order, 28 + n * 16).and_then(|n| r.zone(n));
        let Some((head, body)) = head.and_then(|h| Some((h, r.zone(u32_at(h, 8)?)?))) else {
            r.out.out.skipped += 1;
            continue;
        };
        let id = n as u32 + 256;
        let note = u32_at(head, 12).filter(|n| *n != 0).and_then(|n| r.zone(n));
        if let Some(note) = note {
            r.page(note, Role::Notes, (id | NOTES, 0), &mut notes);
        }
        let note = note.map_or(0, |_| id | NOTES);
        r.page(body, Role::Slide, (id, note), &mut slides);
    }
    if slides.is_empty() {
        return None;
    }
    // 参照的资料里没有背景的填充、切换和动画写在哪。
    let what = t!("PowerPoint 4.0 演示文稿的背景填充效果不受支持，未显示");
    r.out.out.lacks.push(what.to_owned());
    let size = [r1 - l, b1 - t];
    Some(r.out.close(size, 1, [masters, slides, notes]))
}

const MASTER: u32 = 0x8000_0000;
const NOTES: u32 = 0x4000_0000;

#[derive(Clone, Copy, PartialEq)]
enum Role {
    Master,
    Slide,
    Notes,
}

/// 幻灯片在坐标里占的地方：左、上、右、下。写着两个框，小的是幻灯片，大的是纸。
fn slide(info: &[u8]) -> Option<[i32; 4]> {
    let get = |at: usize| Some([0, 2, 4, 6].map(|i| i16_at(info, at + i).unwrap_or(0).into()));
    let sides = |v: &[i32; 4]| [v[2] - v[0], v[3] - v[1]];
    [get(8)?, get(16)?]
        .into_iter()
        .filter(|v| sides(v).iter().all(|s| (576..=32256).contains(s)))
        .min_by_key(|v| sides(v).iter().sum::<i32>())
}

/// 红绿蓝，各两个字节，高的那个有用。
fn rgb(d: &[u8], at: usize) -> u32 {
    let one = |i: usize| u32::from(u8_at(d, at + 3 + i * 2).unwrap_or(0));
    one(0) | one(1) << 8 | one(2) << 16
}

/// 换成图片库里的写法。
fn blip(d: &[u8], sides: [i64; 2]) -> Vec<u8> {
    match d {
        [0x28, ..] => bitmap(d),
        [b'B', ..] => bitmap(d.get(14..).unwrap_or(&[])),
        _ => metafile(d, sides),
    }
}

impl<'a> Reader<'a> {
    fn zone(&self, id: Id) -> Option<&'a [u8]> {
        if id >= u32::from(u16_at(self.d, 12)?) {
            return None;
        }
        let at = (u32_at(self.d, 8)? as usize).checked_add(id as usize * 8)?;
        let len = (u32_at(self.d, at)? & 0x3FFF_FFFF) as usize;
        let from = u32_at(self.d, at.checked_add(4)?)? as usize;
        self.d
            .get(from..from.checked_add(len)?)
            .filter(|z| !z.is_empty())
    }

    /// 一张表：第几项，写着什么。空着的不算。
    fn items(&self, id: Id) -> Vec<(u32, &'a [u8])> {
        let z = self.zone(id).unwrap_or(&[]);
        let count = usize::from(u16_at(z, 6).unwrap_or(0));
        let size = usize::from(u16_at(z, 12).unwrap_or(0));
        let all = z.get(18..).unwrap_or(&[]).chunks_exact(size + 2);
        (0..)
            .zip(all.take(count))
            .filter(|(_, one)| one[..2] != [0, 0])
            .map(|(n, one)| (n, &one[2..]))
            .collect()
    }

    /// 每一项是另一块的编号的表。
    fn list(&self, id: Id) -> Vec<(u32, &'a [u8])> {
        let all = self.items(id).into_iter();
        all.filter_map(|(n, one)| Some((n, self.zone(u32_at(one, 0)?)?)))
            .collect()
    }

    fn spend(&mut self, n: usize) -> bool {
        let left = self.left.checked_sub(n);
        self.left = left.unwrap_or(0);
        left.is_some()
    }

    fn palette(&mut self, id: Id) {
        let z = self.zone(id).and_then(|z| self.zone(u32_at(z, 4)?));
        let all = z.and_then(|z| z.get(8..)).unwrap_or(&[]).chunks_exact(8);
        for (n, c) in (0..).zip(all) {
            if c[..2] != [0, 0] {
                self.colors.insert(n, rgb(c, 0));
            }
        }
    }

    /// 配色方案里的第几种，或者另外调的颜色。
    fn color(&self, id: u8, scheme: u32) -> [u32; 2] {
        let id = u32::from(id);
        let own = self.schemes.get(&scheme).and_then(|s| s.get(id as usize));
        match own {
            Some(c) => [0x0800_0000 | id, *c],
            None => [self.colors.get(&id).copied().unwrap_or(0); 2],
        }
    }

    /// 一张图片的数据，和它有多大：先是说明，再是数据，有时另有一份位图。
    fn picture(&self, p: &[u8]) -> Option<(&'a [u8], [i64; 2])> {
        let head = self.zone(u32_at(p, 20)?)?;
        let side = |i: usize| {
            let at = |i: usize| i64::from(i16_at(head, 10 + i * 2).unwrap_or(0));
            at(i + 2) - at(i)
        };
        [18, 20].into_iter().find_map(|at| {
            let d = self.zone(u16_at(head, at)?.into())?;
            let known = matches!(
                d,
                [0x28, 0, 0, 0, ..]
                    | [b'B', b'M', ..]
                    | [1 | 2, 0, 9, 0, ..]
                    | [0xD7, 0xCD, 0xC6, 0x9A, ..]
            );
            known.then(|| (d, [side(0), side(1)]))
        })
    }

    fn page(&mut self, d: &[u8], role: Role, (id, note): (u32, u32), list: &mut Vec<u8>) {
        let scheme = u16_at(d, 20).unwrap_or(0).into();
        let mut shapes = Vec::new();
        self.frames(d, scheme, role, &mut shapes);
        // 背景是配色方案里的第一种颜色。
        let mut back = Made::new(1);
        back.set(385, 0x0800_0000);
        back.set(447, 0x10_0010);
        let mut body = self.out.board(&shapes, Some(back));
        if let Some(c) = self.schemes.get(&scheme) {
            body.extend(record(1 << 4, 0x07F0, &c.map(u32::to_le_bytes).concat()));
        }
        if role == Role::Notes {
            self.out.persist(record(15, 0x03F0, &body), id, list);
            return;
        }
        let master = role == Role::Master;
        let flags = u16::from(d.get(18).is_some_and(|v| v & 1 != 0));
        let from = if master { 0 } else { MASTER };
        self.out.slide(master, id, (from, note, flags), &body, list);
    }

    fn frames(&mut self, d: &[u8], scheme: u32, role: Role, out: &mut Vec<u8>) {
        let part = |at: usize| u32_at(d, at).filter(|n| *n != 0);
        let part = |at: usize| part(at).and_then(|n| self.zone(n)).unwrap_or(&[]);
        let [texts, all, forms, points] = [0, 4, 30, 34].map(part);
        if !self.spend(texts.len() + all.len() + forms.len() + points.len()) {
            self.out.out.skipped += 1;
            return;
        }
        let texts = self::texts(texts);
        let mut forms = forms.chunks_exact(26);
        let mut polygons = polygons(points).into_iter();
        let main = [14, 16].map(|at| usize::try_from(i16_at(d, at)?).ok());
        // 标题和正文的文字排在最后，别的照形状的先后。
        let has = |n: &usize| all.get(n * 32 + 2).is_some_and(|v| v & 1 != 0);
        let own: Vec<usize> = main.into_iter().flatten().filter(has).collect();
        let first = texts.len().saturating_sub(own.len());
        let mut others = 0..first;
        for (n, f) in all.chunks_exact(32).enumerate() {
            let has = |bit: u8| f[2] & bit != 0;
            let form = has(4).then(|| forms.next()).flatten();
            let part = main.iter().position(|m| *m == Some(n));
            let text = match own.iter().position(|m| *m == n) {
                Some(i) => Some(first + i),
                None if has(1) => others.next(),
                None => None,
            };
            let text = text.and_then(|n| texts.get(n));
            // 说有文字，却没有找到。
            self.out.out.skipped += usize::from(has(1) && text.is_none());
            let mut m = Made::new(1);
            self.style(f, form, scheme, &mut m);
            let at = [4, 6, 8, 10].map(|i| i32::from(i16_at(f, i).unwrap_or(0)));
            let v = |i: usize| i16_at(f, 24 + i * 2).unwrap_or(0);
            let mut done = Some(());
            match f[0] & 7 {
                // 从哪点到哪点。
                0 => {
                    m.kind = 20;
                    m.flags = u32::from(at[2] < at[0]) << 6 | u32::from(at[3] < at[1]) << 7;
                }
                1 => done = shape(v(0), &mut m),
                2 => {
                    m.points = polygons.next().unwrap_or_default();
                    done = m.fit().map(|_| ());
                }
                3 => {
                    let part = [v(0).into(), v(1).into()];
                    done = self.out.arc(&m, at, part, (0, 0), out);
                    if done.is_some() {
                        continue;
                    }
                }
                // 组：成员也在这张表里，位置照整页写。
                4 => continue,
                _ => done = None,
            }
            if done.is_none() {
                self.out.lack();
                continue;
            }
            if has(2) {
                m.kind = 75;
                let n = self.out.pictures.get(&u32::from(v(2) as u16));
                m.set(260, n.map_or(0x7FFF_FFFF, |n| *n as i32));
            }
            let kind = match (part, role) {
                (Some(p), Role::Master) => p as u8 + 1,
                (Some(p), Role::Slide) => p as u8 + 0x0D,
                (Some(_), Role::Notes) => 0x0C,
                (None, _) => 0,
            };
            holder(&mut m, kind);
            if let Some(t) = text {
                self.words(t, scheme, (part, role), &mut m);
            }
            let [l, t, r, b] = at;
            let at = [l.min(r), t.min(b), l.max(r), t.max(b)];
            out.extend(self.out.finish(m, Some(at)));
        }
    }

    /// 线、填充、阴影，和文字怎么放。
    fn style(&mut self, f: &[u8], form: Option<&[u8]>, scheme: u32, m: &mut Made) {
        let kind = u16_at(f, 0).unwrap_or(0);
        let [ink, back] = [13, 14].map(|i| self.color(f[i], scheme));
        // 磅数，和复合线的种类。
        const LINES: [(i32, i32); 11] = [
            (0, 0),
            (1, 0),
            (2, 0),
            (3, 0),
            (6, 0),
            (12, 0),
            (16, 0),
            (3, 1),
            (4, 3),
            (4, 2),
            (6, 4),
        ];
        let dash = kind >> 6 & 7;
        let (width, lines) = LINES.get(usize::from(f[15])).copied().unwrap_or((1, 0));
        m.set(
            511,
            if dash != 0 && width != 0 {
                0x8_0008
            } else {
                0x8_0000
            },
        );
        m.set(448, self.color(f[17], scheme)[0] as i32);
        m.set(459, width * 12700);
        m.set(461, lines);
        m.set(462, [0, 0, 0, 2, 1, 6, 8, 0][usize::from(dash)]);
        let fill = kind >> 3 & 7;
        m.set(447, if fill == 0 { 0x10_0000 } else { 0x10_0010 });
        m.set(385, ink[0] as i32);
        m.set(387, back[0] as i32);
        let at = |i: usize| form.and_then(|f| i16_at(f, i)).map_or(0, i32::from);
        match fill {
            2 => m.set(385, 0x0800_0000),
            3 => {
                if let Some(n) = f[12].checked_sub(1).and_then(|n| self.out.pattern(n)) {
                    m.set(384, 1);
                    m.set(390, n as i32);
                }
            }
            4 => {
                // 另一头是同一种颜色，调暗或者调亮几成。
                let shift = at(10).clamp(-10, 10);
                let to = if shift < 0 { 0 } else { 255 };
                let mix = ink[1].to_le_bytes().map(|c| {
                    let c = i32::from(c);
                    (c + (to - c) * shift.abs() / 10) as u8
                });
                let mixed = u32::from_le_bytes([mix[0], mix[1], mix[2], 0]);
                m.set(387, mixed as i32);
                // 头两种走向和 95 版的编号对调。
                let way = [0, 2, 1].get(usize::from(f[12] >> 4)).copied();
                gradient(m, way.unwrap_or(f[12] >> 4), f[12] & 15, None);
            }
            _ => {}
        }
        match kind >> 10 & 3 {
            0 => {}
            1 => {
                m.set(575, 0x2_0002);
                m.set(513, self.color(f[19], scheme)[0] as i32);
                for (id, i) in [(517, 16), (518, 18)] {
                    let v = if form.is_some() { at(i) } else { 48 };
                    m.set(id, v * 3175 / 2);
                }
            }
            // 浮雕。
            _ => self.out.lack(),
        }
        for (id, bit) in [(464, 0x10), (465, 8)] {
            if f[2] & bit != 0 {
                m.set(id, 2);
            }
        }
        let gap = |i: usize, usual: i32| {
            let v = if form.is_some() { at(i) } else { usual };
            v.max(0) * 3175 / 2
        };
        for (id, v) in [(129, 12), (130, 14), (131, 12), (132, 14)] {
            m.set(id, gap(v, if v == 12 { 58 } else { 29 }));
        }
        m.set(133, if f[2] & 0x40 == 0 { 2 } else { 0 });
        m.set(191, if f[2] & 0x20 == 0 { 0x2_0000 } else { 0x2_0002 });
        // 上、中、下，和要不要左右居中。
        let middle = if f[3] & 2 == 0 { 3 } else { 0 };
        m.set(135, i32::from((f[3] >> 2 & 3).min(2)) + middle);
    }

    fn words(&self, t: &Text<'_>, scheme: u32, (part, role): (Option<usize>, Role), m: &mut Made) {
        if t.raw.is_empty() {
            return;
        }
        // 写成 95 版的样子。
        let ink = |c: u8| match self.color(c, scheme)[0] {
            v if v >> 24 == 8 => u32::from(c) << 24,
            v => v | 0xFE00_0000,
        };
        let letter = |d: &[u8]| {
            let v = |i: usize| u16_at(d, i).unwrap_or(0);
            // 粗体、斜体、下划线、阴影；浮雕换了位置。
            let flags = v(4) & 0x17 | (v(4) & 8) << 6;
            let mut out = [v(0), 0, v(2), 0, flags].map(u16::to_le_bytes).concat();
            out.extend(ink(v(6) as u8).to_le_bytes());
            out.extend([0; 2]);
            out.extend(i32::from(v(8) as i16).to_le_bytes());
            out
        };
        let para = |d: &[u8]| {
            let v = |i: usize| u16_at(d, i).unwrap_or(0);
            let at = |i: usize| u8_at(d, i).unwrap_or(0);
            let bit = |on: bool, bit: u16| if on { bit } else { 0 };
            // 没有写明的，照着文字来。
            let flags = bit(at(0) & 1 != 0 && at(2) != 255, 1)
                | bit(v(4) < 0x8000, 4)
                | bit(at(1) != 255, 0x10)
                | 0x40;
            let mut out = flags.to_le_bytes().to_vec();
            out.extend(ink(at(1)).to_le_bytes());
            let rest = [at(2).into(), v(4), 0, v(6), 0, 0, 0, 0, 0, v(12) & 0xFF, 0];
            out.extend(rest.map(u16::to_le_bytes).concat());
            out.extend(v(14).to_le_bytes());
            out.extend([0; 2]);
            for i in [16, 18, 20] {
                out.extend(i32::from(v(i) as i16).to_le_bytes());
            }
            out
        };
        let runs = |list: &[u8], size: usize, usual: &[u8], one: &dyn Fn(&[u8]) -> Vec<u8>| {
            let mut to = 0;
            let mut out: Vec<(usize, Vec<u8>)> = Vec::new();
            for r in list.chunks_exact(size) {
                to = t.raw.len().min(to + u32_at(r, 0).unwrap_or(0) as usize);
                out.push((to, one(&r[4..])));
            }
            if to < t.raw.len() {
                out.push((t.raw.len(), one(usual)));
            }
            out
        };
        let mut runs = [
            runs(t.letters, 16, t.usual.0, &letter),
            runs(t.paras, 28, t.usual.1, &para),
        ];
        let mut raw = Vec::with_capacity(t.raw.len());
        let mut marks = Vec::new();
        // 换掉的在原来的第几个字节。
        let mut spots: Vec<usize> = Vec::new();
        let mut rest = t.raw;
        while let [c, after @ ..] = rest {
            // 母版上连写两个的，是页码、日期和时间，换成一个星号。
            let kind = match rest {
                [b'#', b'#', ..] => 16,
                [b'/', b'/', ..] => 1,
                [b':', b':', ..] => 10,
                _ => 0,
            };
            if kind != 0 && role == Role::Master {
                spots.push(t.raw.len() - rest.len());
                marks.push((raw.len(), kind));
                raw.push(b'*');
                rest = &rest[2..];
            } else {
                raw.push(*c);
                rest = after;
            }
        }
        for (to, _) in runs.iter_mut().flatten() {
            *to -= spots.partition_point(|s| s < to);
        }
        let kind = match (part, role) {
            (Some(0), _) => 0,
            (Some(_), Role::Notes) => 2,
            (Some(_), _) => 1,
            _ => 4,
        };
        let views = runs.each_ref().map(|v| {
            let v = v.iter().map(|(to, d)| (*to, &d[..]));
            v.collect::<Vec<_>>()
        });
        let ruler = u32::from(t.ruler);
        self.out
            .text((kind, ruler), &raw, [&views[0], &views[1]], &marks, m);
    }
}

/// 形状：负数是几种基本的，别的低八位是种类，高四位是转几个直角、翻不翻。
fn shape(v: i16, m: &mut Made) -> Option<()> {
    match v {
        -1 => m.kind = 3,
        -2 => m.kind = 2,
        -3 => m.kind = 1,
        0.. if v & 0xFF < 15 => {
            m.kind = (v & 0xFF) as u16 + 4;
            m.set(4, i32::from(v >> 12 & 3) * -90 * 65536);
            m.flags = u32::from(v >> 12 & 4 != 0) << 6;
        }
        _ => return None,
    }
    Some(())
}

fn polygons(mut d: &[u8]) -> Vec<Vec<[i32; 2]>> {
    let mut out = Vec::new();
    while let (Some(n), Some(kind)) = (u16_at(d, 0), u16_at(d, 2)) {
        let len = 12 + usize::from(n) * 4;
        let Some(all) = d.get(12..len) else { break };
        let point = |p: &[u8]| [0, 2].map(|i| i32::from(i16_at(p, i).unwrap_or(0)));
        let mut points: Vec<[i32; 2]> = all.chunks_exact(4).map(point).collect();
        if kind == 1 {
            points.extend(points.first().copied());
        }
        out.push(points);
        d = &d[len..];
    }
    out
}

/// 一段文字和它的格式。
struct Text<'a> {
    ruler: u16,
    /// 没写格式的照这个：字的、段落的。
    usual: (&'a [u8], &'a [u8]),
    raw: &'a [u8],
    letters: &'a [u8],
    paras: &'a [u8],
}

fn texts(d: &[u8]) -> Vec<Text<'_>> {
    let mut out = Vec::new();
    let mut at = 14;
    let mut one = || {
        let head = d.get(at..at + 58)?;
        let len = u32_at(head, 54)? as usize;
        let from = at + 58;
        let raw = d.get(from..from.checked_add(len)?)?;
        at = from + len + (len & 1);
        let mut table = |usual: u16| {
            let (size, n) = (u16_at(d, at + 6)?, u32_at(d, at + 8)? as usize);
            let from = at + 12;
            let len = n.checked_mul(size.into())?;
            let all = d.get(from..from.checked_add(len)?)?;
            at = from + len;
            Some(if size == usual { all } else { &[] })
        };
        Some(Text {
            ruler: u16_at(head, 0)?,
            usual: (&head[16..28], &head[28..52]),
            raw,
            letters: table(16)?,
            paras: table(28)?,
        })
    };
    while let Some(t) = one() {
        out.push(t);
    }
    out
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::{compound, convert};

    /// 一块一块地放，最后写上表。
    #[derive(Default)]
    struct Made(Vec<Vec<u8>>);

    fn words(v: &[i16]) -> Vec<u8> {
        v.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    impl Made {
        fn put(&mut self, d: Vec<u8>) -> u32 {
            self.0.push(d);
            self.0.len() as u32 - 1
        }

        /// 第 0 项空着，从第 1 项起写。
        fn list(&mut self, size: usize, items: &[Vec<u8>]) -> u32 {
            let mut d = 0x8001u16.to_le_bytes().to_vec();
            d.extend([0; 4]);
            d.extend(
                [items.len() as u16 + 1, 0x7FFF, 0, size as u16]
                    .map(u16::to_le_bytes)
                    .concat(),
            );
            d.resize(18 + 2 + size, 0);
            for one in items {
                d.extend([1, 0]);
                d.extend(one);
            }
            self.put(d)
        }

        fn numbers(&mut self, items: &[u32]) -> u32 {
            let items: Vec<_> = items.iter().map(|v| v.to_le_bytes().to_vec()).collect();
            self.list(4, &items)
        }

        fn close(self, info: u32) -> Vec<u8> {
            let table = 24 + self.0.len() * 8;
            let size = table + self.0.iter().map(Vec::len).sum::<usize>();
            let mut out = vec![0xED, 0xDE, 0xAD, 0x0B, 4, 0, 0, 0, 24, 0, 0, 0];
            out.extend([self.0.len() as u16, 4].map(u16::to_le_bytes).concat());
            out.extend((size as u32).to_le_bytes());
            out.extend([0, info as u16].map(u16::to_le_bytes).concat());
            let mut at = table;
            for z in &self.0 {
                out.extend([z.len() as u32, at as u32].map(u32::to_le_bytes).concat());
                at += z.len();
            }
            out.extend(self.0.concat());
            out
        }
    }

    /// 一个形状：种类和填充、开关、位置、填充的图案和颜色，后面跟着各种类自己的。
    fn frame(kind: u16, bits: [u8; 2], at: [i16; 4], fill: [u8; 3], rest: &[i16]) -> Vec<u8> {
        let mut d = kind.to_le_bytes().to_vec();
        d.extend(bits);
        d.extend(words(&at));
        d.extend(fill);
        // 一磅的线，颜色是方案里的第二种。
        d.extend([1, 0, 1, 0, 2, 0, 0, 0, 0]);
        d.extend(words(rest));
        d.resize(32, 0);
        d
    }

    /// 几段文字：每段是一种字、一种段落。
    fn texts(list: &[(&[u8], [i16; 6], [i16; 12])]) -> Vec<u8> {
        let mut d = vec![0; 14];
        for (text, letter, para) in list {
            let len = text.len() as u32;
            d.extend(words(&[1, 0, 0, 0, 0, 0, 0, 0]));
            d.extend(words(letter));
            d.extend(words(para));
            d.extend([0; 2]);
            d.extend(len.to_le_bytes());
            d.extend(*text);
            d.resize(d.len() + text.len() % 2, 0);
            for (head, size, v) in [(12i16, 16u16, &letter[..]), (24, 28, &para[..])] {
                d.extend(head.to_le_bytes());
                d.extend(len.to_le_bytes());
                d.extend(size.to_le_bytes());
                d.extend(1u32.to_le_bytes());
                d.extend(len.to_le_bytes());
                d.extend(words(v));
            }
        }
        d
    }

    /// 一份什么都有一点的演示文稿。
    pub fn deck() -> Vec<u8> {
        let mut m = Made::default();
        let content = |m: &mut Made, text, frames: &[Vec<u8>], main: [i16; 2], more: [u32; 2]| {
            let (text, frames) = (m.put(text), m.put(frames.concat()));
            let mut d = [text, frames].map(u32::to_le_bytes).concat();
            d.extend(words(&[0, 0, -1, main[0], main[1]]));
            d.extend([1, 0, 1, 0]);
            d.resize(30, 0);
            d.extend(more.map(u32::to_le_bytes).concat());
            m.put(d)
        };
        let slide = |m: &mut Made, content: u32, notes: u32| {
            let mut d = [0, 0, content, notes].map(u32::to_le_bytes).concat();
            d.resize(34, 0);
            m.put(d)
        };
        // 第 0 块空着：编号 0 就是没有。
        m.put(Vec::new());
        let plain = [1, 24, 0, 1, 0, 0];
        let para = [0, 0, -1, 100, 0, 0, 0, 0, 90, 0, 0, 0];
        let master = [
            frame(
                0b001_001_001,
                [0x40, 2],
                [-2880, -2160, -2780, 2160],
                [0, 4, 0],
                &[-3],
            ),
            frame(1, [0x41, 2], [2000, 1900, 2800, 2100], [0; 3], &[-3]),
            frame(1, [0x41, 2], [-2000, -1800, 2000, -1200], [0; 3], &[-3]),
        ];
        let said = texts(&[(b"p. ##", plain, para), (b"Click", plain, para)]);
        let master = content(&mut m, said, &master, [2, -1], [0; 2]);
        let master = slide(&mut m, master, 0);

        let mut form = vec![0; 26];
        form[10..20].copy_from_slice(&words(&[-5, 80, 40, 24, 16]));
        let form = m.put(form);
        let mut polygon = words(&[3, 1, 0, 0, 80, 80]);
        polygon.extend(words(&[0, 0, 80, 0, 80, 80]));
        let polygon = m.put(polygon);
        let frames = [
            // 正文画在标题前面。
            frame(1, [0x41, 2], [-2000, -1000, 2000, 1500], [0; 3], &[-3]),
            frame(
                1,
                [0x41, 0b1010],
                [-2000, -1800, 2000, -1200],
                [0; 3],
                &[-3],
            ),
            // 渐变和阴影；文字左右居中。
            frame(
                0b010_001_100_001,
                [0x45, 0b0100],
                [0, 0, 400, 200],
                [0x20, 5, 0],
                &[-1],
            ),
            // 另外调的颜色画的图案，形状转了一个直角。
            frame(
                0b001_011_001,
                [0x40, 2],
                [0, 0, 400, 200],
                [10, 9, 0],
                &[0x1009],
            ),
            frame(0b001_000_000, [0x48, 2], [400, 0, 0, 300], [0; 3], &[]),
            frame(0b001_001_010, [0x40, 2], [0, 0, 160, 160], [0, 5, 0], &[]),
            frame(
                0b001_000_011,
                [0x40, 2],
                [0, 0, 800, 800],
                [0; 3],
                &[0, 90 * 16],
            ),
            frame(1, [0x42, 2], [0, 0, 600, 300], [0; 3], &[-3, 0, 1]),
        ];
        let bold = [1, 44, 1, 3, 0, 0];
        // 有项目符号：第三种颜色，第二种字体的“n”。
        let marked = [0x0201, b'n' as i16, 2, 75, 0, 0, 1, 1, 90, 20, -6, 0];
        let said = texts(&[
            (b"Round", plain, para),
            (b"Ti\xE9tle", bold, para),
            (b"Body\rMore", plain, marked),
        ]);
        let one = content(&mut m, said, &frames, [1, 0], [form, polygon]);
        let notes = [frame(1, [0x41, 2], [0, 0, 100, 100], [0; 3], &[-3])];
        let notes = content(
            &mut m,
            texts(&[(b"Say this", plain, para)]),
            &notes,
            [-1, 0],
            [0; 2],
        );
        let one = slide(&mut m, one, notes);

        let mut order = words(&[2, 10, 0, 1, 0, 0, 0, 0]);
        for id in [one, 9999] {
            order.extend([0; 12]);
            order.extend(id.to_le_bytes());
        }
        let order = m.put(order);
        let mut root = vec![0; 6];
        root.extend(order.to_le_bytes());
        root.resize(22, 0);
        let root = m.put(root);

        let mut wmf = words(&[1, 9, 0x300, 12, 0, 0, 3, 0, 0]);
        wmf.extend([3, 0, 0, 0, 0, 0]);
        let wmf = m.put(wmf);
        let mut head = words(&[0, 0, 0, 0, 0, 0, 0, 600, 300, wmf as i16, -1]);
        head.resize(60, 0);
        let head = m.put(head);
        let mut picture = vec![0; 20];
        picture.extend(head.to_le_bytes());
        let picture = m.put(picture);
        let pictures = m.numbers(&[picture]);
        let mut all = pictures.to_le_bytes().to_vec();
        all.resize(16, 0);
        let pictures = m.put(all);
        let mut ruler = words(&[0, 0, 216, -100, 0, 0, 0, 0, 0, 0, 1, 223, 1]);
        ruler.extend(words(&[900, 1]));
        let ruler = m.put(ruler);
        let rulers = m.numbers(&[ruler]);
        let mut scheme = vec![0; 54];
        for i in 0..8 {
            scheme.extend([0, 0, 0, 200 - i * 20, 0, i, 0, 0]);
        }
        let scheme = m.put(scheme);
        let schemes = m.numbers(&[scheme]);
        let mut colors = vec![0; 8 + 8 * 9];
        colors.extend([1, 0, 0, 0x12, 0, 0x34, 0, 0x56]);
        let colors = m.put(colors);
        let mut palette = vec![0; 4];
        palette.extend(colors.to_le_bytes());
        palette.resize(48, 0);
        let palette = m.put(palette);
        let face = |name: &[u8], set: u8| {
            let mut d = vec![0; 18];
            d[13] = set;
            d.extend(name);
            d.resize(64, 0);
            d
        };
        let fonts = m.list(64, &[face(b"Arial", 0), face(b"Wingdings", 2)]);

        let mut info = words(&[
            0, 0, 0, 0, -2880, -2160, 2880, 2160, -3168, -2448, 3168, 2448,
        ]);
        info.resize(146, 0);
        for (at, id) in [
            (34, root),
            (42, master),
            (74, pictures),
            (78, rulers),
            (82, schemes),
            (86, palette),
            (98, fonts),
        ] {
            info[at..at + 4].copy_from_slice(&id.to_le_bytes());
        }
        let info = m.put(info);
        m.close(info)
    }

    #[test]
    fn reads_everything() {
        let file = compound("PP40", &deck());
        let pkg = convert(&file).unwrap();
        // 有一张的编号是坏的；背景的填充读不了，总要说明。
        assert_eq!((pkg.lacks.len(), pkg.skipped), (1, 1), "{:?}", pkg.lacks);
        let one = pkg.text("ppt/slides/slide1.xml").unwrap();
        let shapes: Vec<&str> = one.split("<spPr>").skip(1).collect();
        assert_eq!(shapes.len(), 8);
        for (n, want) in [
            // 正文在前，文字却是最后一段；颜色是方案里的，项目符号用第三种。
            (0, "marL=\"342900\" indent=\"-501650\" algn=\"ctr\""),
            (
                0,
                "<spcPct val=\"90000\"/></lnSpc><spcBef><spcPct val=\"20000\"/></spcBef><spcAft><spcPts val=\"600\"/>",
            ),
            (
                0,
                "<buClr><srgbClr val=\"A00200\"/></buClr><buSzPct val=\"75000\"/><buFont typeface=\"Wingdings\"/><buChar char=\"n\"/>",
            ),
            (0, "<t>Body</t>"),
            (1, "anchor=\"b\" anchorCtr=\"0\""),
            (1, "sz=\"4400\" b=\"1\""),
            (1, "<t>Tiétle</t>"),
            // 渐变的另一头是调暗一半的；阴影离开多远、文字离开多远都是写明的。
            (2, "prst=\"ellipse\""),
            (
                2,
                "<gs pos=\"0\"><srgbClr val=\"640500\"></srgbClr></gs><gs pos=\"100000\"><srgbClr val=\"320300\">",
            ),
            (2, "<outerShdw"),
            (2, "lIns=\"127000\" tIns=\"63500\""),
            (2, "anchor=\"ctr\" anchorCtr=\"1\""),
            (2, "<t>Round</t>"),
            // 转过一个直角的箭头，框是转好以后的。
            (
                3,
                "<xfrm rot=\"16200000\"><off x=\"4730750\" y=\"3270250\"/><ext cx=\"317500\" cy=\"635000\"/>",
            ),
            (3, "<duotone><srgbClr val=\"123456\"/>"),
            (4, "<xfrm flipH=\"1\"><off x=\"4572000\""),
            (4, "<tailEnd type=\"stealth\""),
            (
                5,
                "<xfrm><off x=\"4572000\" y=\"3429000\"/><ext cx=\"254000\" cy=\"254000\"/>",
            ),
            (5, "<close/>"),
            (6, "<moveTo><pt x=\"400\" y=\"400\"/>"),
        ] {
            assert!(shapes[n].contains(want), "{n} {want}\n{}", shapes[n]);
        }
        assert!(one.contains("<pic>"), "{one}");
        assert!(
            one.contains("<bg><bgPr><solidFill><srgbClr val=\"C80000\">"),
            "{one}"
        );
        let notes = pkg.text("ppt/notesSlides/notesSlide1.xml").unwrap();
        assert!(notes.contains("Say this"), "{notes}");
        let master = pkg.text("ppt/slideMasters/slideMaster1.xml").unwrap();
        // 占位符不画；连写的两个井号是页码。
        assert!(
            master.contains("<t>p. </t></r><fld type=\"slidenum\">"),
            "{master}"
        );
        assert!(!master.contains("Click"));
    }
}
