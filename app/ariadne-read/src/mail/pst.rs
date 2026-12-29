//! Outlook 的数据文件（.pst、.ost）：一整个邮箱。照微软公开的 MS-PST 写。
//!
//! 从下往上三层：文件里的块和两棵树（按编号找块、找节点）；节点里的小仓库（属性和表格都放在里面）；
//! 最上面是文件夹、信、收件人和附件。

use std::borrow::Cow;
use std::collections::HashMap;
use std::io::Read;

use super::mapi::{self, NAMED, Props, Raw};
use super::{Folder, Letter};
use crate::keys;

/// 一个节点的内容最多读多少。
const LARGEST: usize = 256 << 20;
/// 信里夹信最多多深。
const DEEPEST: usize = 12;

pub fn sniff(b: &[u8]) -> bool {
    b.starts_with(b"!BDN") && matches!(b.get(8..10), Some(b"SM" | b"SO"))
}

fn u2(b: &[u8], at: usize) -> usize {
    b.get(at..at + 2)
        .map_or(0, |v| usize::from(u16::from_le_bytes([v[0], v[1]])))
}

fn u4(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4)
        .map_or(0, |v| u32::from_le_bytes([v[0], v[1], v[2], v[3]]))
}

/// 一个节点：内容在哪个块，附带的小节点在哪个块。
#[derive(Clone, Copy)]
struct Node {
    data: u64,
    subs: u64,
}

struct File<'a> {
    b: &'a [u8],
    /// 编号和位置是 8 个字节的（2003 年以后的）。
    wide: bool,
    /// 一页 4096 字节、块可能压缩过的（2013 年以后的 .ost）。
    big: bool,
    crypt: u8,
    blocks: u64,
    nodes: HashMap<u32, Node>,
    kids: HashMap<u32, Vec<u32>>,
    /// 这份文件里自定义属性的编号 → 约定的编号。
    names: HashMap<u32, u32>,
}

/// 树的一页：里面的一条条，各多长，是不是最下面一层。
struct Leaf<'a> {
    all: std::slice::ChunksExact<'a, u8>,
    low: bool,
}

impl<'a> File<'a> {
    fn open(b: &'a [u8]) -> Option<Result<File<'a>, ()>> {
        if !sniff(b) {
            return None;
        }
        let version = u2(b, 10);
        let wide = version >= 23;
        let mut f = File {
            b,
            wide,
            big: version >= 36,
            crypt: *b.get(if wide { 513 } else { 461 })?,
            blocks: 0,
            nodes: HashMap::new(),
            kids: HashMap::new(),
            names: HashMap::new(),
        };
        if f.crypt > 2 {
            return Some(Err(()));
        }
        f.blocks = f.long(b, if wide { 240 } else { 196 });
        let nodes = f.long(b, if wide { 224 } else { 188 });
        f.walk(nodes, 0);
        f.names = f.known_names().unwrap_or_default();
        Some(Ok(f))
    }

    /// 编号或位置。
    fn long(&self, b: &[u8], at: usize) -> u64 {
        let low = u64::from(u4(b, at));
        if self.wide {
            low | u64::from(u4(b, at + 4)) << 32
        } else {
            low
        }
    }

    fn step(&self) -> usize {
        if self.wide { 8 } else { 4 }
    }

    fn page(&self, at: u64) -> Option<Leaf<'a>> {
        let at = usize::try_from(at).ok()?;
        let size = if self.big { 4096 } else { 512 };
        let p = self.b.get(at..at.checked_add(size)?)?;
        let (count, each, level) = match (self.big, self.wide) {
            (true, _) => (u2(p, 4056), p[4060], p[4061]),
            (_, true) => (p[488].into(), p[490], p[491]),
            _ => (p[496].into(), p[498], p[499]),
        };
        let each = usize::from(each);
        let all = p.get(..count * each).filter(|_| each >= 12)?;
        Some(Leaf {
            all: all.chunks_exact(each),
            low: level == 0,
        })
    }

    /// 把每个节点记下来，按上级分好。
    fn walk(&mut self, at: u64, depth: usize) {
        let Some(page) = self.page(at).filter(|_| depth < 10) else {
            return;
        };
        let n = self.step();
        for e in page.all {
            if !page.low {
                self.walk(self.long(e, 2 * n), depth + 1);
                continue;
            }
            let id = u4(e, 0);
            let node = Node {
                data: self.long(e, n),
                subs: self.long(e, 2 * n),
            };
            self.nodes.insert(id, node);
            self.kids.entry(u4(e, 3 * n)).or_default().push(id);
        }
    }

    fn block(&self, id: u64) -> Option<Cow<'a, [u8]>> {
        let (n, id) = (self.step(), id & !1);
        let mut at = self.blocks;
        for _ in 0..10 {
            let page = self.page(at)?;
            let mut all = page.all;
            if !page.low {
                at = all
                    .take_while(|e| self.long(e, 0) & !1 <= id)
                    .last()
                    .map(|e| self.long(e, 2 * n))?;
                continue;
            }
            let e = all.find(|e| self.long(e, 0) & !1 == id)?;
            let from = usize::try_from(self.long(e, n)).ok()?;
            let size = u2(e, 2 * n);
            let raw = self.b.get(from..from.checked_add(size)?)?;
            let whole = u2(e, 2 * n + 2);
            let mut data = Cow::Borrowed(raw);
            // 压缩过的，两个长度不同；很短的压缩了反而更长。
            if self.big && whole != size {
                let mut out = Vec::with_capacity(whole);
                let mut all = flate2::read::ZlibDecoder::new(raw).take(1 << 20);
                if all.read_to_end(&mut out).is_ok() || !out.is_empty() {
                    data = Cow::Owned(out);
                }
            }
            // 编号的这一位说这是目录块，目录块从不打乱。
            if id & 2 == 0 && self.crypt != 0 {
                unmix(data.to_mut(), self.crypt, id as u32);
            }
            return Some(data);
        }
        None
    }

    /// 一个节点的内容，一块一块的。
    fn data(&self, id: u64) -> Vec<Cow<'a, [u8]>> {
        let mut out = Vec::new();
        let mut size = 0;
        let mut todo = vec![(id, 0)];
        while let Some((id, depth)) = todo.pop() {
            if id == 0 || size > LARGEST {
                continue;
            }
            let Some(b) = self.block(id) else { continue };
            if id & 2 == 0 {
                size += b.len();
                out.push(b);
            } else if b.first() == Some(&1) && depth < 3 {
                let n = self.step();
                let all = b.get(8..).unwrap_or_default().chunks_exact(n);
                let all: Vec<u64> = all.take(u2(&b, 2)).map(|e| self.long(e, 0)).collect();
                todo.extend(all.into_iter().rev().map(|id| (id, depth + 1)));
            }
        }
        out
    }

    /// 节点自己的小节点。
    fn subs(&self, id: u64) -> HashMap<u32, Node> {
        let mut out = HashMap::new();
        let mut todo = vec![(id, 0)];
        while let Some((id, depth)) = todo.pop() {
            let Some(b) = self.block(id).filter(|_| id & 2 != 0) else {
                continue;
            };
            let n = self.step();
            let low = b.get(1) == Some(&0);
            let all = b.get(n..).unwrap_or_default();
            for e in all
                .chunks_exact(if low { 3 * n } else { 2 * n })
                .take(u2(&b, 2))
            {
                if low {
                    let node = Node {
                        data: self.long(e, n),
                        subs: self.long(e, 2 * n),
                    };
                    out.insert(u4(e, 0), node);
                } else if depth < 3 {
                    todo.push((self.long(e, n), depth + 1));
                }
            }
        }
        out
    }

    fn heap(&self, node: Node) -> Heap<'a, '_> {
        Heap {
            file: self,
            blocks: self.data(node.data),
            subs: self.subs(node.subs),
        }
    }

    /// 自定义属性的编号写在一个固定的节点里。
    fn known_names(&self) -> Option<HashMap<u32, u32>> {
        let heap = self.heap(*self.nodes.get(&0x61)?);
        let b = heap.value(heap.props()?.into_iter().find(|p| p.0 == 3)?)?;
        Some(mapi::named(&b.data))
    }
}

/// 节点里的小仓库：一格一格的，用格号取。
struct Heap<'a, 'f> {
    file: &'f File<'a>,
    blocks: Vec<Cow<'a, [u8]>>,
    subs: HashMap<u32, Node>,
}

/// 一个属性：编号、类型、值或者值在哪里。
type Prop = (u32, u16, u32);

impl Heap<'_, '_> {
    fn item(&self, id: u32) -> Option<&[u8]> {
        if id & 0x1F != 0 || id == 0 {
            return None;
        }
        let split = if self.file.big { 19 } else { 16 };
        let b = self.blocks.get((id >> split) as usize)?;
        let i = (id & ((1 << split) - 1)) as usize >> 5;
        let map = u2(b, 0);
        if i == 0 || i > u2(b, map) {
            return None;
        }
        b.get(u2(b, map + 2 + 2 * i)..u2(b, map + 4 + 2 * i))
    }

    /// 在格子里，或者大得要自己占一个小节点。
    fn find(&self, id: u32) -> Option<Cow<'_, [u8]>> {
        if id & 0x1F == 0 {
            return self.item(id).map(Cow::Borrowed);
        }
        Some(Cow::Owned(
            self.file.data(self.subs.get(&id)?.data).concat(),
        ))
    }

    /// 按键排好的一棵树，下面的每一条。
    fn tree(&self, id: u32) -> Vec<(u32, &[u8])> {
        let mut out = Vec::new();
        let Some(h) = self
            .item(id)
            .filter(|h| h.first() == Some(&0xB5) && h.len() >= 8)
        else {
            return out;
        };
        let (key, size) = (usize::from(h[1]), usize::from(h[2]));
        if !matches!(key, 2 | 4) {
            return out;
        }
        let mut todo = vec![(u4(h, 4), h[3])];
        while let Some((id, level)) = todo.pop() {
            let b = self.item(id).unwrap_or_default();
            if level > 8 || out.len() > 1 << 20 {
                break;
            }
            let each = if level == 0 { key + size } else { key + 4 };
            for e in b.chunks_exact(each) {
                if level == 0 {
                    let k = if key == 2 { u2(e, 0) as u32 } else { u4(e, 0) };
                    out.push((k, &e[key..]));
                } else {
                    todo.push((u4(e, key), level - 1));
                }
            }
        }
        out
    }

    fn root(&self) -> u32 {
        self.blocks.first().map_or(0, |b| u4(b, 4))
    }

    fn props(&self) -> Option<Vec<Prop>> {
        let b = self.blocks.first()?;
        (b.get(2) == Some(&0xEC) && b.get(3) == Some(&0xBC)).then_some(())?;
        let all = self.tree(self.root()).into_iter();
        let all = all.filter(|e| e.1.len() >= 6);
        Some(all.map(|(k, e)| (k, u2(e, 0) as u16, u4(e, 2))).collect())
    }

    fn value(&self, (id, kind, v): Prop) -> Option<Raw> {
        let id = match self.file.names.get(&id) {
            Some(n) if id >= 0x8000 => NAMED | n,
            _ => id,
        };
        let data = match kind {
            0x02 | 0x03 | 0x0B => v.to_le_bytes().to_vec(),
            0x14 | 0x40 | 0x1E | 0x1F | 0x102 => self.find(v)?.into_owned(),
            _ => return None,
        };
        Some(Raw { id, kind, data })
    }

    /// 表格：一行是一组属性。
    fn rows(&self) -> Vec<Vec<Raw>> {
        let Some(h) = self.item(self.root()).filter(|h| h.first() == Some(&0x7C)) else {
            return Vec::new();
        };
        let columns: Vec<(u32, usize, usize, usize)> = h
            .get(22..)
            .unwrap_or_default()
            .chunks_exact(8)
            .take(h[1].into())
            .map(|c| (u4(c, 0), u2(c, 4), c[6].into(), c[7].into()))
            .collect();
        let (bits, width) = (u2(h, 6), u2(h, 8));
        if width == 0 {
            return Vec::new();
        }
        let place = u4(h, 14);
        let blocks = match self.subs.get(&place) {
            Some(n) => self.file.data(n.data),
            None => self.item(place).map(Cow::Borrowed).into_iter().collect(),
        };
        // 一块里放整数行，剩下的空着。
        let each = blocks.first().map_or(0, |b| b.len() / width);
        let mut out = Vec::new();
        for (_, e) in self.tree(u4(h, 10)) {
            let i = if e.len() >= 4 {
                u4(e, 0) as usize
            } else {
                u2(e, 0)
            };
            let row = blocks
                .get(i / each.max(1))
                .and_then(|b| b.get(i % each.max(1) * width..)?.get(..width));
            let Some(row) = row else { continue };
            let there = |bit: usize| {
                let b = row.get(bits + bit / 8).copied().unwrap_or(0);
                b >> (7 - bit % 8) & 1 == 1
            };
            let mut one = Vec::new();
            for (tag, at, size, bit) in &columns {
                let (id, kind) = (tag >> 16, *tag as u16);
                let Some(b) = row.get(*at..at + size).filter(|_| there(*bit)) else {
                    continue;
                };
                if matches!(kind, 0x14 | 0x40) {
                    let data = b.to_vec();
                    one.push(Raw { id, kind, data });
                } else {
                    let mut v = [0; 4];
                    let n = b.len().min(4);
                    v[..n].copy_from_slice(&b[..n]);
                    one.extend(self.value((id, kind, u32::from_le_bytes(v))));
                }
            }
            out.push(one);
        }
        out
    }
}

/// 从节点读出整封信。
fn letter(file: &File<'_>, node: Node, depth: usize) -> Letter {
    let heap = file.heap(node);
    let raw = heap.props().unwrap_or_default();
    let own = Props::new(raw.into_iter().filter_map(|p| heap.value(p)).collect(), 0);
    let people: Vec<Props> = match heap.subs.get(&0x692) {
        Some(n) => file.heap(*n).rows(),
        None => Vec::new(),
    }
    .into_iter()
    .map(|r| Props::new(r, own.page()))
    .collect();
    let mut found: Vec<_> = heap.subs.iter().filter(|s| s.0 & 0x1F == 5).collect();
    found.sort_by_key(|s| *s.0);
    let mut files = Vec::new();
    for (_, n) in found {
        let heap = file.heap(*n);
        let mut raw = Vec::new();
        let mut inner = None;
        let mut size = 0;
        for p in heap.props().unwrap_or_default() {
            match p {
                // 夹在里面的信：指着一个小节点。
                (0x3701, 0x0D, at) => {
                    let to = heap.item(at).map(|b| u4(b, 0));
                    inner = to.and_then(|id| heap.subs.get(&id)).copied();
                }
                (0x0E20, 3, n) => size = n,
                _ => {}
            }
            // 只有图片要拿出来显示，别的附件只说名字和大小。
            if p.0 != 0x3701 {
                raw.extend(heap.value(p));
            }
        }
        let p = Props::new(raw, own.page());
        let kind = p.text(0x370E).unwrap_or("").to_ascii_lowercase();
        let name = [0x3707, 0x3704, 0x3001].iter().find_map(|id| p.text(*id));
        let ext = name.and_then(|n| n.rsplit_once('.'));
        let ext = ext.map_or(String::new(), |e| e.1.to_ascii_lowercase());
        let picture = kind.starts_with("image/")
            || p.text(0x3712).is_some()
            || matches!(
                ext.as_str(),
                "png"
                    | "jpg"
                    | "jpeg"
                    | "gif"
                    | "bmp"
                    | "webp"
                    | "tif"
                    | "tiff"
                    | "svg"
                    | "emf"
                    | "wmf"
            );
        let data = heap.props().unwrap_or_default();
        let data = data.into_iter().find(|p| p.0 == 0x3701 && p.1 == 0x102);
        let data = data.filter(|_| picture).and_then(|p| heap.value(p));
        let inside = inner
            .filter(|_| depth < DEEPEST)
            .map(|n| letter(file, n, depth + 1));
        files.push(mapi::Attached {
            props: p,
            data: data.map(|d| d.data).unwrap_or_default(),
            size: (size > 0).then_some(size.into()),
            letter: inside,
        });
    }
    mapi::letter(&own, &people, files)
}

/// 邮箱里的文件夹和信；`None`：不是。
pub fn read(b: &[u8], most: usize) -> Option<crate::Result<Vec<Folder>>> {
    let file = match File::open(b)? {
        Ok(f) => f,
        Err(()) => return Some(Err(keys::locked())),
    };
    if file.nodes.is_empty() {
        return Some(Err(crate::broken()));
    }
    let props = |id: u32, want: &[u32], page: u32| {
        let heap = file.heap(*file.nodes.get(&id)?);
        let named = |id: &u32| file.names.get(id).map_or(*id, |n| NAMED | n);
        let all = heap.props()?.into_iter();
        let all = all.filter(|p| want.contains(&named(&p.0)));
        Some(Props::new(
            all.filter_map(|p| heap.value(p)).collect(),
            page,
        ))
    };
    let store = props(0x21, &[0x35E0, 0x67FF], 0).unwrap_or_default();
    // Outlook 设了密码的：内容没有加密，但主人不想让人随便看，照样要密码。
    if let Some(want) = store.number(0x67FF).filter(|n| *n != 0)
        && !keys::used().iter().any(|p| opens(p, want as u32))
    {
        return Some(Err(keys::locked()));
    }
    // 从用户看得到的那一层开始；没有写的，从最上面开始。
    let top = store.bytes(0x35E0).map(|b| u4(b, 20));
    let top = top.filter(|t| file.nodes.contains_key(t)).unwrap_or(0x122);
    let mut folders = Vec::new();
    let mut found: Vec<Vec<u32>> = Vec::new();
    let mut ids = Vec::new();
    let mut todo = vec![(top, 0u32)];
    let mut seen = 0;
    while let Some((id, depth)) = todo.pop() {
        seen += 1;
        if depth > 100 || seen > 100_000 {
            continue;
        }
        let kids = file.kids.get(&id).map_or(&[][..], Vec::as_slice);
        let below = kids.iter().filter(|k| *k & 0x1F == 2 && **k != id);
        let mut below: Vec<(u32, u32)> = below.map(|k| (*k, depth + 1)).collect();
        below.reverse();
        todo.extend(below);
        let letters: Vec<u32> = kids.iter().copied().filter(|k| k & 0x1F == 4).collect();
        folders.push(Folder {
            depth: depth.saturating_sub(1),
            ..Folder::default()
        });
        found.push(letters);
        ids.push(id);
    }
    // 先看每封信的日期、主题和发件人。
    const BRIEF: &[u32] = &[
        0x001A,
        0x0037,
        0x0039,
        0x0042,
        0x0C1A,
        0x0E06,
        0x3008,
        0x3FDE,
        0x3FFD,
        // 日历和任务的时间。
        NAMED | 0x8104,
        NAMED | 0x8105,
        NAMED | 0x820D,
    ];
    let mut order = Vec::new();
    let mut pages: HashMap<u32, usize> = HashMap::new();
    for (i, ids) in found.iter().enumerate() {
        for id in ids {
            let p = props(*id, BRIEF, 0).unwrap_or_default();
            *pages.entry(p.page()).or_default() += 1;
            let l = mapi::letter(&p, &[], Vec::new());
            // 联系人这样没有日期的，看最后什么时候改过。
            let when = l.date.or_else(|| p.time(0x3008));
            order.push((when.unwrap_or(i64::MIN), i, *id));
            folders[i].list.push(l.brief());
        }
    }
    // 老格式里文件夹的名字没有写是哪种编码，多半和信的一样。
    pages.remove(&0);
    let page = pages.into_iter().max_by_key(|p| p.1).map_or(0, |p| p.0);
    for (f, id) in folders.iter_mut().zip(ids) {
        let name = props(id, &[0x3001], page).unwrap_or_default();
        name.text(0x3001).unwrap_or("").clone_into(&mut f.name);
    }
    // 太多时只排最新的那些。
    order.sort_by_key(|o| std::cmp::Reverse(o.0));
    order.truncate(most);
    for (_, i, id) in order {
        if let Some(n) = file.nodes.get(&id) {
            folders[i].letters.push(letter(&file, *n, 0));
        }
    }
    Some(Ok(folders))
}

/// 密码只存了它的校验和。
fn opens(password: &str, want: u32) -> bool {
    let sum = |b: &[u8]| {
        b.iter().fold(0u32, |c, b| {
            (0..8).fold(c ^ u32::from(*b), |c, _| {
                if c & 1 == 1 {
                    c >> 1 ^ 0xEDB8_8320
                } else {
                    c >> 1
                }
            })
        })
    };
    let sets = [
        encoding_rs::UTF_8,
        encoding_rs::GBK,
        encoding_rs::BIG5,
        encoding_rs::SHIFT_JIS,
        encoding_rs::EUC_KR,
        encoding_rs::WINDOWS_1252,
        encoding_rs::WINDOWS_1251,
    ];
    sets.iter().any(|s| sum(&s.encode(password).0) == want)
}

/// 把打乱的内容还原：一张表换来换去，第二种还和块的编号有关。
fn unmix(b: &mut [u8], how: u8, key: u32) {
    if how == 1 {
        for c in b {
            *c = BACK[usize::from(*c)];
        }
        return;
    }
    let mut w = (key ^ key >> 16) as u16;
    for c in b {
        let [low, high] = w.to_le_bytes();
        let v = OUT[usize::from(c.wrapping_add(low))].wrapping_add(high);
        let v = TURN[usize::from(v)].wrapping_sub(high);
        *c = BACK[usize::from(v)].wrapping_sub(low);
        w = w.wrapping_add(1);
    }
}

/// 三张换字表，照规范。
#[rustfmt::skip]
const OUT: [u8; 256] = [
    0x41, 0x36, 0x13, 0x62, 0xA8, 0x21, 0x6E, 0xBB, 0xF4, 0x16, 0xCC, 0x04, 0x7F, 0x64, 0xE8, 0x5D,
    0x1E, 0xF2, 0xCB, 0x2A, 0x74, 0xC5, 0x5E, 0x35, 0xD2, 0x95, 0x47, 0x9E, 0x96, 0x2D, 0x9A, 0x88,
    0x4C, 0x7D, 0x84, 0x3F, 0xDB, 0xAC, 0x31, 0xB6, 0x48, 0x5F, 0xF6, 0xC4, 0xD8, 0x39, 0x8B, 0xE7,
    0x23, 0x3B, 0x38, 0x8E, 0xC8, 0xC1, 0xDF, 0x25, 0xB1, 0x20, 0xA5, 0x46, 0x60, 0x4E, 0x9C, 0xFB,
    0xAA, 0xD3, 0x56, 0x51, 0x45, 0x7C, 0x55, 0x00, 0x07, 0xC9, 0x2B, 0x9D, 0x85, 0x9B, 0x09, 0xA0,
    0x8F, 0xAD, 0xB3, 0x0F, 0x63, 0xAB, 0x89, 0x4B, 0xD7, 0xA7, 0x15, 0x5A, 0x71, 0x66, 0x42, 0xBF,
    0x26, 0x4A, 0x6B, 0x98, 0xFA, 0xEA, 0x77, 0x53, 0xB2, 0x70, 0x05, 0x2C, 0xFD, 0x59, 0x3A, 0x86,
    0x7E, 0xCE, 0x06, 0xEB, 0x82, 0x78, 0x57, 0xC7, 0x8D, 0x43, 0xAF, 0xB4, 0x1C, 0xD4, 0x5B, 0xCD,
    0xE2, 0xE9, 0x27, 0x4F, 0xC3, 0x08, 0x72, 0x80, 0xCF, 0xB0, 0xEF, 0xF5, 0x28, 0x6D, 0xBE, 0x30,
    0x4D, 0x34, 0x92, 0xD5, 0x0E, 0x3C, 0x22, 0x32, 0xE5, 0xE4, 0xF9, 0x9F, 0xC2, 0xD1, 0x0A, 0x81,
    0x12, 0xE1, 0xEE, 0x91, 0x83, 0x76, 0xE3, 0x97, 0xE6, 0x61, 0x8A, 0x17, 0x79, 0xA4, 0xB7, 0xDC,
    0x90, 0x7A, 0x5C, 0x8C, 0x02, 0xA6, 0xCA, 0x69, 0xDE, 0x50, 0x1A, 0x11, 0x93, 0xB9, 0x52, 0x87,
    0x58, 0xFC, 0xED, 0x1D, 0x37, 0x49, 0x1B, 0x6A, 0xE0, 0x29, 0x33, 0x99, 0xBD, 0x6C, 0xD9, 0x94,
    0xF3, 0x40, 0x54, 0x6F, 0xF0, 0xC6, 0x73, 0xB8, 0xD6, 0x3E, 0x65, 0x18, 0x44, 0x1F, 0xDD, 0x67,
    0x10, 0xF1, 0x0C, 0x19, 0xEC, 0xAE, 0x03, 0xA1, 0x14, 0x7B, 0xA9, 0x0B, 0xFF, 0xF8, 0xA3, 0xC0,
    0xA2, 0x01, 0xF7, 0x2E, 0xBC, 0x24, 0x68, 0x75, 0x0D, 0xFE, 0xBA, 0x2F, 0xB5, 0xD0, 0xDA, 0x3D,
];

/// 换两次就回到原来。
#[rustfmt::skip]
const TURN: [u8; 256] = [
    0x14, 0x53, 0x0F, 0x56, 0xB3, 0xC8, 0x7A, 0x9C, 0xEB, 0x65, 0x48, 0x17, 0x16, 0x15, 0x9F, 0x02,
    0xCC, 0x54, 0x7C, 0x83, 0x00, 0x0D, 0x0C, 0x0B, 0xA2, 0x62, 0xA8, 0x76, 0xDB, 0xD9, 0xED, 0xC7,
    0xC5, 0xA4, 0xDC, 0xAC, 0x85, 0x74, 0xD6, 0xD0, 0xA7, 0x9B, 0xAE, 0x9A, 0x96, 0x71, 0x66, 0xC3,
    0x63, 0x99, 0xB8, 0xDD, 0x73, 0x92, 0x8E, 0x84, 0x7D, 0xA5, 0x5E, 0xD1, 0x5D, 0x93, 0xB1, 0x57,
    0x51, 0x50, 0x80, 0x89, 0x52, 0x94, 0x4F, 0x4E, 0x0A, 0x6B, 0xBC, 0x8D, 0x7F, 0x6E, 0x47, 0x46,
    0x41, 0x40, 0x44, 0x01, 0x11, 0xCB, 0x03, 0x3F, 0xF7, 0xF4, 0xE1, 0xA9, 0x8F, 0x3C, 0x3A, 0xF9,
    0xFB, 0xF0, 0x19, 0x30, 0x82, 0x09, 0x2E, 0xC9, 0x9D, 0xA0, 0x86, 0x49, 0xEE, 0x6F, 0x4D, 0x6D,
    0xC4, 0x2D, 0x81, 0x34, 0x25, 0x87, 0x1B, 0x88, 0xAA, 0xFC, 0x06, 0xA1, 0x12, 0x38, 0xFD, 0x4C,
    0x42, 0x72, 0x64, 0x13, 0x37, 0x24, 0x6A, 0x75, 0x77, 0x43, 0xFF, 0xE6, 0xB4, 0x4B, 0x36, 0x5C,
    0xE4, 0xD8, 0x35, 0x3D, 0x45, 0xB9, 0x2C, 0xEC, 0xB7, 0x31, 0x2B, 0x29, 0x07, 0x68, 0xA3, 0x0E,
    0x69, 0x7B, 0x18, 0x9E, 0x21, 0x39, 0xBE, 0x28, 0x1A, 0x5B, 0x78, 0xF5, 0x23, 0xCA, 0x2A, 0xB0,
    0xAF, 0x3E, 0xFE, 0x04, 0x8C, 0xE7, 0xE5, 0x98, 0x32, 0x95, 0xD3, 0xF6, 0x4A, 0xE8, 0xA6, 0xEA,
    0xE9, 0xF3, 0xD5, 0x2F, 0x70, 0x20, 0xF2, 0x1F, 0x05, 0x67, 0xAD, 0x55, 0x10, 0xCE, 0xCD, 0xE3,
    0x27, 0x3B, 0xDA, 0xBA, 0xD7, 0xC2, 0x26, 0xD4, 0x91, 0x1D, 0xD2, 0x1C, 0x22, 0x33, 0xF8, 0xFA,
    0xF1, 0x5A, 0xEF, 0xCF, 0x90, 0xB6, 0x8B, 0xB5, 0xBD, 0xC0, 0xBF, 0x08, 0x97, 0x1E, 0x6C, 0xE2,
    0x61, 0xE0, 0xC6, 0xC1, 0x59, 0xAB, 0xBB, 0x58, 0xDE, 0x5F, 0xDF, 0x60, 0x79, 0x7E, 0xB2, 0x8A,
];

/// 第一张的反面。
#[rustfmt::skip]
const BACK: [u8; 256] = [
    0x47, 0xF1, 0xB4, 0xE6, 0x0B, 0x6A, 0x72, 0x48, 0x85, 0x4E, 0x9E, 0xEB, 0xE2, 0xF8, 0x94, 0x53,
    0xE0, 0xBB, 0xA0, 0x02, 0xE8, 0x5A, 0x09, 0xAB, 0xDB, 0xE3, 0xBA, 0xC6, 0x7C, 0xC3, 0x10, 0xDD,
    0x39, 0x05, 0x96, 0x30, 0xF5, 0x37, 0x60, 0x82, 0x8C, 0xC9, 0x13, 0x4A, 0x6B, 0x1D, 0xF3, 0xFB,
    0x8F, 0x26, 0x97, 0xCA, 0x91, 0x17, 0x01, 0xC4, 0x32, 0x2D, 0x6E, 0x31, 0x95, 0xFF, 0xD9, 0x23,
    0xD1, 0x00, 0x5E, 0x79, 0xDC, 0x44, 0x3B, 0x1A, 0x28, 0xC5, 0x61, 0x57, 0x20, 0x90, 0x3D, 0x83,
    0xB9, 0x43, 0xBE, 0x67, 0xD2, 0x46, 0x42, 0x76, 0xC0, 0x6D, 0x5B, 0x7E, 0xB2, 0x0F, 0x16, 0x29,
    0x3C, 0xA9, 0x03, 0x54, 0x0D, 0xDA, 0x5D, 0xDF, 0xF6, 0xB7, 0xC7, 0x62, 0xCD, 0x8D, 0x06, 0xD3,
    0x69, 0x5C, 0x86, 0xD6, 0x14, 0xF7, 0xA5, 0x66, 0x75, 0xAC, 0xB1, 0xE9, 0x45, 0x21, 0x70, 0x0C,
    0x87, 0x9F, 0x74, 0xA4, 0x22, 0x4C, 0x6F, 0xBF, 0x1F, 0x56, 0xAA, 0x2E, 0xB3, 0x78, 0x33, 0x50,
    0xB0, 0xA3, 0x92, 0xBC, 0xCF, 0x19, 0x1C, 0xA7, 0x63, 0xCB, 0x1E, 0x4D, 0x3E, 0x4B, 0x1B, 0x9B,
    0x4F, 0xE7, 0xF0, 0xEE, 0xAD, 0x3A, 0xB5, 0x59, 0x04, 0xEA, 0x40, 0x55, 0x25, 0x51, 0xE5, 0x7A,
    0x89, 0x38, 0x68, 0x52, 0x7B, 0xFC, 0x27, 0xAE, 0xD7, 0xBD, 0xFA, 0x07, 0xF4, 0xCC, 0x8E, 0x5F,
    0xEF, 0x35, 0x9C, 0x84, 0x2B, 0x15, 0xD5, 0x77, 0x34, 0x49, 0xB6, 0x12, 0x0A, 0x7F, 0x71, 0x88,
    0xFD, 0x9D, 0x18, 0x41, 0x7D, 0x93, 0xD8, 0x58, 0x2C, 0xCE, 0xFE, 0x24, 0xAF, 0xDE, 0xB8, 0x36,
    0xC8, 0xA1, 0x80, 0xA6, 0x99, 0x98, 0xA8, 0x2F, 0x0E, 0x81, 0x65, 0x73, 0xE4, 0xC2, 0xA2, 0x8A,
    0xD4, 0xE1, 0x11, 0xD0, 0x08, 0x8B, 0x2A, 0xF2, 0xED, 0x9A, 0x64, 0x3F, 0xC1, 0x6C, 0xF9, 0xEC,
];
