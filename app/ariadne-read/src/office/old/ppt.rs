//! PowerPoint 97–2003 的 .ppt 换成新格式的零件。
//!
//! 文件是一串记录；每次保存往后接着写，由“目录”说明各部分最新的在哪。
//! 字的格式分散在母版、占位符和文字自己三层，这里合并好了直接写在每一段上。

use std::collections::{HashMap, HashSet};

use specular_decode::DecodeError;

use super::escher::{self, Blip, Host, Props, Rec, Shape};
use super::{NS, Parts, hex, i16_at, i32_at, ppt4, ppt95, u8_at, u16_at, u32_at, wide};
use crate::office::xml::{Package, escape};
use crate::office::{crypt, link};

/// 一个坐标单位（1/576 英寸）是多少 EMU。
const UNIT: f64 = 1587.5;

/// 同时存成 95 和 97 两种格式的文件，97 的那份在这个文件夹里。
const DUAL: &str = "PP97_DUALSTORAGE/";

const SHOW: &str = "ppt/presentation.xml";

/// 一段的格式，没写的是 `None`。
#[derive(Clone, Debug, Default, PartialEq)]
struct Para {
    /// 项目符号的开关：有没有、用不用自己的字体、颜色、大小；后一个是哪些算数。
    flags: (u16, u16),
    mark: Option<u16>,
    font: Option<u16>,
    size: Option<i16>,
    color: Option<u32>,
    align: Option<u16>,
    line: Option<i16>,
    before: Option<i16>,
    after: Option<i16>,
    left: Option<i16>,
    first: Option<i16>,
    tab: Option<i16>,
    tabs: Option<Vec<(i16, u16)>>,
    right_to_left: Option<u16>,
}

/// 字的格式。
#[derive(Clone, Debug, Default, PartialEq)]
struct Run {
    flags: (u16, u16),
    font: Option<u16>,
    east: Option<u16>,
    symbol: Option<u16>,
    size: Option<u16>,
    color: Option<u32>,
    up: Option<i16>,
}

fn merge((v, own): (u16, u16), (base, theirs): (u16, u16)) -> (u16, u16) {
    (v & own | base & theirs & !own, own | theirs)
}

impl Para {
    fn over(self, b: &Para) -> Para {
        Para {
            flags: merge(self.flags, b.flags),
            mark: self.mark.or(b.mark),
            font: self.font.or(b.font),
            size: self.size.or(b.size),
            color: self.color.or(b.color),
            align: self.align.or(b.align),
            line: self.line.or(b.line),
            before: self.before.or(b.before),
            after: self.after.or(b.after),
            left: self.left.or(b.left),
            first: self.first.or(b.first),
            tab: self.tab.or(b.tab),
            tabs: self.tabs.or_else(|| b.tabs.clone()),
            right_to_left: self.right_to_left.or(b.right_to_left),
        }
    }

    fn read(d: &[u8], at: &mut usize) -> Option<Para> {
        let mask = u32_at(d, *at)?;
        *at += 4;
        let mut next = || {
            let v = u16_at(d, *at);
            *at += 2;
            v
        };
        let mut p = Para::default();
        let has = |bits: u32| mask & bits != 0;
        if has(0xF) {
            p.flags = (next()?, (mask & 0xF) as u16);
        }
        if has(0x80) {
            p.mark = next();
        }
        if has(0x10) {
            p.font = next();
        }
        if has(0x40) {
            p.size = next().map(|v| v as i16);
        }
        if has(0x20) {
            p.color = Some(u32::from(next()?) | u32::from(next()?) << 16);
        }
        if has(0x800) {
            p.align = next();
        }
        for (bit, to) in [
            (0x1000, &mut p.line),
            (0x2000, &mut p.before),
            (0x4000, &mut p.after),
            (0x100, &mut p.left),
            (0x400, &mut p.first),
            (0x8000, &mut p.tab),
        ] {
            if has(bit) {
                *to = next().map(|v| v as i16);
            }
        }
        if has(0x10_0000) {
            let n = next()?;
            p.tabs = Some(
                (0..n)
                    .map_while(|_| Some((next()? as i16, next()?)))
                    .collect(),
            );
        }
        if has(0x1_0000) {
            next();
        }
        if has(0xE_0000) {
            next();
        }
        if has(0x20_0000) {
            p.right_to_left = next();
        }
        Some(p)
    }
}

impl Run {
    fn over(self, b: &Run) -> Run {
        Run {
            flags: merge(self.flags, b.flags),
            font: self.font.or(b.font),
            // 自己换了字体、没提中文字体的，中文也跟着原来的。
            east: self.east.or(b.east),
            symbol: self.symbol.or(b.symbol),
            size: self.size.or(b.size),
            color: self.color.or(b.color),
            up: self.up.or(b.up),
        }
    }

    fn read(d: &[u8], at: &mut usize) -> Option<Run> {
        let mask = u32_at(d, *at)?;
        *at += 4;
        let mut next = || {
            let v = u16_at(d, *at);
            *at += 2;
            v
        };
        let has = |bits: u32| mask & bits != 0;
        let mut r = Run::default();
        if has(0xFFFF) {
            r.flags = (next()?, mask as u16);
        }
        if has(0x1_0000) {
            r.font = next();
        }
        if has(0x20_0000) {
            r.east = next();
        }
        if has(0x40_0000) {
            next();
        }
        if has(0x80_0000) {
            r.symbol = next();
        }
        if has(0x2_0000) {
            r.size = next();
        }
        if has(0x4_0000) {
            r.color = Some(u32::from(next()?) | u32::from(next()?) << 16);
        }
        if has(0x8_0000) {
            r.up = next().map(|v| v as i16);
        }
        Some(r)
    }
}

type Levels = Vec<(Para, Run)>;

/// 母版里一种文字的五级格式，每级没写的照上一级。
fn levels(r: &Rec<'_>) -> Levels {
    let d = r.data;
    let mut at = 2;
    let mut out: Levels = Vec::new();
    for _ in 0..u16_at(d, 0).unwrap_or(0).min(9) {
        if r.inst >= 5 {
            at += 2;
        }
        let (Some(p), Some(c)) = (Para::read(d, &mut at), Run::read(d, &mut at)) else {
            break;
        };
        out.push(match out.last() {
            Some((a, b)) => (p.over(a), c.over(b)),
            None => (p, c),
        });
    }
    out
}

/// 文字里的星号代表什么。
#[derive(Clone, Copy, Debug, PartialEq)]
enum Star {
    Number,
    Date,
    Header,
    Footer,
}

/// 一个框里的文字。
#[derive(Clone, Default)]
struct Text {
    kind: u16,
    text: Vec<u16>,
    style: Vec<u8>,
    stars: Vec<(usize, Star)>,
    /// 从第几个字到第几个字，点一下去哪。
    links: Vec<(usize, usize, Aim)>,
    ruler: Vec<u8>,
    /// 2000 版加的：自动编号。
    more: Vec<u8>,
}

/// 点一下去哪：第几号链接，或者往前、往后翻。
type Aim = (u32, u8);

/// 0x0FF2：点一下（不是指着）做什么。
fn aim(r: &Rec<'_>) -> Option<Aim> {
    let a = r.kid(0x0FF3).filter(|_| r.kind == 0x0FF2 && r.inst == 0)?;
    Some((u32_at(a.data, 4)?, u8_at(a.data, 10)?))
}

fn texts(list: &[Rec<'_>]) -> Vec<Text> {
    let mut out: Vec<Text> = Vec::new();
    let mut to = Aim::default();
    for r in list {
        if r.kind == 0x0F9F {
            out.push(Text {
                kind: u32_at(r.data, 0).unwrap_or(4) as u16,
                ..Text::default()
            });
            continue;
        }
        let Some(t) = out.last_mut() else { continue };
        let at = u32_at(r.data, 0).unwrap_or(0) as usize;
        match r.kind {
            0x0FA0 => {
                t.text = r
                    .data
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .collect()
            }
            0x0FA8 => t.text = r.data.iter().map(|b| u16::from(*b)).collect(),
            0x0FA1 => t.style = r.data.to_vec(),
            0x0FA6 => t.ruler = r.data.to_vec(),
            0x0FD8 => t.stars.push((at, Star::Number)),
            0x0FF7 | 0x0FF8 | 0x1015 => t.stars.push((at, Star::Date)),
            0x0FF9 => t.stars.push((at, Star::Header)),
            0x0FFA => t.stars.push((at, Star::Footer)),
            0x0FF2 => to = aim(r).unwrap_or_default(),
            0x0FDF => {
                let end = u32_at(r.data, 4).unwrap_or(0) as usize;
                t.links.push((at, end, std::mem::take(&mut to)));
            }
            _ => {}
        }
    }
    out
}

/// 标尺：每一级的缩进。
fn ruler(d: &[u8]) -> Vec<Para> {
    let mut out = vec![Para::default(); 5];
    let Some(mask) = u32_at(d, 0) else { return out };
    let mut at = 4;
    let mut next = || {
        let v = i16_at(d, at);
        at += 2;
        v
    };
    if mask & 2 != 0 {
        next();
    }
    let tab = if mask & 1 != 0 { next() } else { None };
    let tabs = (mask & 4 != 0).then(|| {
        let n = next().unwrap_or(0);
        (0..n)
            .map_while(|_| Some((next()?, next()? as u16)))
            .collect::<Vec<_>>()
    });
    for (n, p) in out.iter_mut().enumerate() {
        if mask >> (3 + n) & 1 != 0 {
            p.left = next();
        }
        if mask >> (8 + n) & 1 != 0 {
            p.first = next();
        }
        p.tab = tab;
        p.tabs.clone_from(&tabs);
    }
    out
}

/// 自动编号：每组的种类和从几起。
fn numbers(d: &[u8]) -> Vec<Option<(u16, u16)>> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(mask) = u32_at(d, at) {
        at += 4;
        let mut on = false;
        let mut kind = None;
        if mask & 0x80_0000 != 0 {
            at += 2;
        }
        if mask & 0x200_0000 != 0 {
            on = u16_at(d, at).unwrap_or(0) != 0;
            at += 2;
        }
        if mask & 0x100_0000 != 0 {
            kind = Some((u16_at(d, at).unwrap_or(3), u16_at(d, at + 2).unwrap_or(1)));
            at += 4;
        }
        out.push(on.then(|| kind.unwrap_or((3, 1))));
        let Some(run) = u32_at(d, at) else { break };
        at += if run & 0x10_0000 != 0 { 8 } else { 4 };
        let Some(rest) = u32_at(d, at) else { break };
        at += 4;
        at += [1u32, 2, 4, 0x40]
            .iter()
            .filter(|b| rest & **b != 0)
            .count()
            * 2;
        if rest & 0x20 != 0 {
            at += 4;
        }
        if rest & 0x200 != 0 {
            at += 4 + u32_at(d, at).unwrap_or(0) as usize * 4;
        }
    }
    out
}

const NUMBERS: [&str; 39] = [
    "alphaLcPeriod",
    "alphaUcPeriod",
    "arabicParenR",
    "arabicPeriod",
    "romanLcParenBoth",
    "romanLcParenR",
    "romanLcPeriod",
    "romanUcPeriod",
    "alphaLcParenBoth",
    "alphaLcParenR",
    "alphaUcParenBoth",
    "alphaUcParenR",
    "arabicParenBoth",
    "arabicPlain",
    "romanUcParenBoth",
    "romanUcParenR",
    "ea1ChsPlain",
    "ea1ChsPeriod",
    "circleNumDbPlain",
    "circleNumWdWhitePlain",
    "circleNumWdBlackPlain",
    "ea1ChtPlain",
    "ea1ChtPeriod",
    "arabic1Minus",
    "arabic2Minus",
    "hebrew2Minus",
    "ea1JpnKorPlain",
    "ea1JpnKorPeriod",
    "arabicDbPlain",
    "arabicDbPeriod",
    "thaiAlphaPeriod",
    "thaiAlphaParenR",
    "thaiAlphaParenBoth",
    "thaiNumPeriod",
    "thaiNumParenR",
    "thaiNumParenBoth",
    "hindiAlphaPeriod",
    "hindiNumPeriod",
    "ea1JpnChsDbPeriod",
];

/// 占位符的种类。
fn holder(s: &Shape<'_>) -> u8 {
    let d = s.data.unwrap_or(&[]);
    escher::records(d)
        .iter()
        .find(|r| r.kind == 0x0BC3)
        .and_then(|r| u8_at(r.data, 4))
        .unwrap_or(0)
}

/// 2000 版起的附加数据，藏在名叫 `___PPT9`、`___PPT10` 的标签里。
fn tagged<'a>(name: &str, list: &[Rec<'a>]) -> Vec<Rec<'a>> {
    let mut out = Vec::new();
    for t in list
        .iter()
        .filter(|r| r.kind == 0x1388)
        .flat_map(|r| r.all(0x138A))
    {
        if t.kid(0x0FBA)
            .is_some_and(|n| wide(n.data).trim_end_matches('\0') == name)
            && let Some(b) = t.kid(0x138B)
        {
            out.extend(escher::records(b.data));
        }
    }
    out
}

/// 母版，或者标题母版。
struct Master<'a> {
    e: Rec<'a>,
    /// 颜色方案。
    scheme: Option<Scheme>,
    styles: HashMap<u16, Levels>,
    shapes: Vec<Shape<'a>>,
    back: Option<Shape<'a>>,
    /// 标题母版跟着哪张母版。
    parent: Option<u32>,
    flags: u16,
}

type Scheme = [[u8; 3]; 8];

fn scheme(e: &Rec<'_>) -> Option<Scheme> {
    let d = e.all(0x07F0).find(|r| r.inst == 1)?.data;
    let mut out = [[0; 3]; 8];
    for (c, d) in out.iter_mut().zip(d.chunks_exact(4)) {
        c.copy_from_slice(&d[..3]);
    }
    Some(out)
}

struct Slide<'a> {
    e: Rec<'a>,
    id: u32,
    texts: Vec<Text>,
}

struct Show<'a> {
    fonts: HashMap<u16, String>,
    blips: Vec<Option<Blip>>,
    stored: HashMap<u32, Option<String>>,
    /// 写在属性里的图片有几张。
    inline: usize,
    parts: Parts,
    part: String,
    /// 没有母版管着的文字：文本框和形状里的。
    other: HashMap<u16, Levels>,
    basic: (Para, Run),
    defaults: Props<'a>,
    masters: HashMap<u32, Master<'a>>,
    /// 正文里的自动编号，按张和文字种类查。
    numbered: HashMap<(u32, u32), &'a [u8]>,
    /// 每号链接指着哪。
    urls: HashMap<u32, String>,
    // 下面是正在写的这一张的。
    scheme: Scheme,
    lead: Vec<u32>,
    texts: Vec<Text>,
    id: u32,
    number: u32,
    footers: [Option<String>; 3],
}

const PLAIN: Scheme = [
    [255; 3],
    [0; 3],
    [128; 3],
    [0; 3],
    [0xBB, 0xE0, 0xE3],
    [0x33, 0x33, 0x99],
    [0, 0x99, 0x99],
    [0x99, 0xCC, 0],
];

/// `at` 处的那条记录。
fn record(main: &[u8], at: usize) -> Option<Rec<'_>> {
    let len = u32_at(main, at + 4)? as usize;
    escher::records(main.get(at..(at + 8).saturating_add(len).min(main.len()))?)
        .into_iter()
        .next()
}

/// 目录：编号对应最新的位置。这一部分从不加密。
#[derive(Default)]
struct Directory {
    root: Option<u32>,
    places: HashMap<u32, usize>,
    /// 加了密码的，写着加密方式的对象。
    session: Option<u32>,
}

fn directory(main: &[u8], start: usize) -> Option<Directory> {
    let one = |at| record(main, at);
    let mut d = Directory::default();
    let mut edit = start;
    if one(edit).is_none_or(|r| r.kind != 0x0FF5) {
        edit = last_edit(main)?;
    }
    let mut seen = HashSet::new();
    while seen.insert(edit) {
        let Some(e) = one(edit).filter(|r| r.kind == 0x0FF5) else {
            break;
        };
        if e.data.len() >= 32 {
            let id = u32_at(e.data, 28).filter(|v| *v != 0);
            d.session = d.session.or(id);
        }
        d.root = d.root.or_else(|| u32_at(e.data, 16));
        if let Some(dir) = u32_at(e.data, 12)
            .and_then(|at| one(at as usize))
            .filter(|r| r.kind == 0x1772)
        {
            let mut at = 0;
            while let Some(v) = u32_at(dir.data, at) {
                at += 4;
                for i in 0..v >> 20 {
                    let Some(to) = u32_at(dir.data, at) else {
                        break;
                    };
                    d.places.entry((v & 0xF_FFFF) + i).or_insert(to as usize);
                    at += 4;
                }
            }
        }
        edit = u32_at(e.data, 8).unwrap_or(0) as usize;
        if edit == 0 {
            break;
        }
    }
    Some(d)
}

const SUMMARY: &str = "\u{5}SummaryInformation";

/// 文件属性里写明的代码页。
fn language(d: &[u8]) -> u16 {
    let found = || {
        let at = u32_at(d, 44)? as usize;
        let list = d.get(at.checked_add(8)?..)?.chunks_exact(8).take(100);
        let mut own = list.filter(|p| u32_at(p, 0) == Some(1));
        u16_at(d, at.checked_add(u32_at(own.next()?, 4)? as usize + 4)?)
    };
    found().unwrap_or(1252)
}

pub fn convert(file: &specular_cfb::Cfb<'_>) -> Result<Package, DecodeError> {
    let broken = || DecodeError::Malformed("not a PowerPoint document".into());
    let read = |name: &str| {
        file.read(&format!("{DUAL}{name}"))
            .or_else(|_| file.read(name))
    };
    let mut main = read("PowerPoint Document")
        .or_else(|_| file.read("PP40"))
        .map_err(|_| broken())?;
    let user = read("Current User").unwrap_or_default();
    let mut pictures = read("Pictures").unwrap_or_default();
    let mut start = u32_at(&user, 16).unwrap_or(0) as usize;
    let mut parts = Parts::default();
    let four = main.starts_with(&[0xED, 0xDE, 0xAD, 0x0B]);
    if main.starts_with(&[0x0B, 0xAD, 0xDE, 0xED]) {
        return Err(crate::told(t!(
            "不支持 Mac 版 PowerPoint 4.0 及更早版本的格式"
        )));
    }
    if four || ppt95::sniff(&main) {
        let page = language(&read(SUMMARY).unwrap_or_default());
        let lift = if four { ppt4::lift } else { ppt95::lift };
        let old = lift(&main, page).ok_or_else(broken)?;
        (parts.lacks, parts.skipped) = (old.lacks, old.skipped);
        start = old.start as usize;
        main = old.main.into();
    }
    let Directory {
        root,
        places,
        session,
    } = directory(&main, start).ok_or_else(broken)?;
    if let Some(id) = session {
        crypt::slides(main.to_mut(), pictures.to_mut(), &places, id)?;
    }
    let main: &[u8] = &main;
    let one = |at| record(main, at);
    let get = |id: u32| places.get(&id).and_then(|at| one(*at));
    let doc = root
        .and_then(get)
        .filter(|r| r.kind == 0x03E8)
        .ok_or_else(broken)?;
    let atom = doc.kid(0x03E9).ok_or_else(broken)?.data;
    let size = [0, 4].map(|i| f64::from(i32_at(atom, i).unwrap_or(0)) * UNIT);
    let first = u32::from(u16_at(atom, 32).unwrap_or(1));
    let bare_titles = u8_at(atom, 37) == Some(1);

    let env = doc.kid(0x03F2);
    let mut d = Show {
        fonts: HashMap::new(),
        blips: Vec::new(),
        stored: HashMap::new(),
        inline: 0,
        parts,
        part: String::new(),
        other: HashMap::new(),
        basic: Default::default(),
        defaults: Props::default(),
        masters: HashMap::new(),
        numbered: HashMap::new(),
        urls: HashMap::new(),
        scheme: PLAIN,
        lead: Vec::new(),
        texts: Vec::new(),
        id: 0,
        number: 0,
        footers: Default::default(),
    };
    for f in env
        .and_then(|e| e.kid(0x07D5))
        .iter()
        .flat_map(|c| c.all(0x0FB7))
    {
        let name = wide(f.data.get(..64).unwrap_or(f.data));
        d.fonts.insert(
            f.inst,
            name.split('\0')
                .next()
                .unwrap_or("")
                .trim_start_matches('@')
                .to_owned(),
        );
    }
    if let Some(e) = env {
        d.other = e.all(0x0FA3).map(|r| (r.inst, levels(r))).collect();
        let read = |kind| e.kid(kind).map(|r| r.data);
        d.basic = (
            read(0x0FA5)
                .and_then(|x| Para::read(x, &mut 0))
                .unwrap_or_default(),
            read(0x0FA4)
                .and_then(|x| Run::read(x, &mut 0))
                .unwrap_or_default(),
        );
    }
    if let Some(g) = doc.kid(0x040B).and_then(|g| g.kid(0xF000)) {
        if let Some(store) = g.kid(0xF001) {
            d.blips = escher::blips(store, &pictures);
        }
        if let Some(p) = g.kid(0xF00B) {
            d.defaults.read(p);
        }
    }
    let extra = tagged(
        "___PPT9",
        &doc.all(0x07D0)
            .flat_map(|l| l.kids.iter().cloned())
            .collect::<Vec<_>>(),
    );
    for r in extra.iter().filter(|r| r.kind == 0x0FAE) {
        for w in r
            .kids
            .windows(2)
            .filter(|w| w[0].kind == 0x0FAF && w[1].kind == 0x0FAC)
        {
            let v = |i| u32_at(w[0].data, i).unwrap_or(0);
            d.numbered.insert((v(0), v(4)), w[1].data);
        }
    }

    let list = |inst: u16| {
        let mut out: Vec<(u32, u32, Vec<Rec<'_>>)> = Vec::new();
        for r in doc
            .all(0x0FF0)
            .filter(|r| r.inst == inst)
            .flat_map(|r| &r.kids)
        {
            if r.kind == 0x03F3 {
                out.push((
                    u32_at(r.data, 0).unwrap_or(0),
                    u32_at(r.data, 12).unwrap_or(0),
                    Vec::new(),
                ));
            } else if let Some(s) = out.last_mut() {
                s.2.push(r.clone());
            }
        }
        out
    };
    let spoken: HashMap<u32, u32> = list(2).into_iter().map(|n| (n.1, n.0)).collect();
    let mut order = Vec::new();
    for (place, id, _) in list(1) {
        let Some(e) = get(place) else { continue };
        let atom = e.kid(0x03EF).map_or(&[][..], |a| a.data);
        let (shapes, back) = drawing(&e);
        let title = e.kind == 0x03EE;
        let m = Master {
            scheme: scheme(&e),
            styles: e.all(0x0FA3).map(|r| (r.inst, levels(r))).collect(),
            shapes,
            back,
            parent: title.then(|| u32_at(atom, 12)).flatten(),
            flags: u16_at(atom, 20).unwrap_or(7),
            e,
        };
        order.push(id);
        d.masters.insert(id, m);
    }
    let mut slides: Vec<Slide<'_>> = list(0)
        .into_iter()
        .filter_map(|(place, id, t)| {
            Some(Slide {
                e: get(place)?,
                id,
                texts: texts(&t),
            })
        })
        .collect();
    let template = slides.is_empty();
    if template {
        // 只有母版的模板：把母版当幻灯片看。
        slides = order
            .iter()
            .filter_map(|id| {
                Some(Slide {
                    e: d.masters.get(id)?.e.clone(),
                    id: *id,
                    texts: Vec::new(),
                })
            })
            .collect();
    }
    if slides.is_empty() {
        return Err(broken());
    }

    for x in doc.kid(0x0409).iter().flat_map(|l| l.all(0x0FD7)) {
        let say = |i: u16| x.all(0x0FBA).find(|r| r.inst == i).map(|r| wide(r.data));
        let at = say(3).unwrap_or_default();
        // “编号,第几张,标题”指着自己的一张。
        let own = at.split(',').next().and_then(|n| n.trim().parse().ok());
        let page = own.and_then(|n: u32| slides.iter().position(|s| s.id == n));
        let to = match page {
            Some(n) => Some(format!("#ppt/slides/slide{}.xml", n + 1)),
            None => link::join(&say(1).or(say(0)).unwrap_or_default(), Some(&at)),
        };
        if let (Some(n), Some(to)) = (x.kid(0x0FD3).and_then(|a| u32_at(a.data, 0)), to) {
            d.urls.insert(n, to);
        }
    }

    d.parts.link("", "officeDocument", SHOW);
    let mut layouts: HashMap<(u32, Scheme), String> = HashMap::new();
    let mut ids = String::new();
    let common = doc.all(0x0FD9).find(|r| r.inst == 3);
    for (n, s) in slides.into_iter().enumerate() {
        let atom = s.e.kid(0x03EF).map_or(&[][..], |a| a.data);
        let master = if template {
            s.id
        } else {
            u32_at(atom, 12).unwrap_or(0)
        };
        let master = if d.masters.contains_key(&master) {
            master
        } else {
            order.first().copied().unwrap_or(0)
        };
        let flags = if template {
            7
        } else {
            u16_at(atom, 20).unwrap_or(7)
        };
        // 标题母版自己没有的，看它跟着的那张母版。
        d.lead = vec![master];
        d.lead.extend(d.masters.get(&master).and_then(|m| m.parent));
        d.scheme = match (flags & 2 == 0).then(|| scheme(&s.e)).flatten() {
            Some(c) => c,
            None => {
                let own = |id: &u32| {
                    d.masters
                        .get(id)
                        .filter(|m| m.parent.is_none() || m.flags & 2 == 0)
                        .and_then(|m| m.scheme)
                };
                d.lead.iter().find_map(own).unwrap_or(PLAIN)
            }
        };
        let key = (master, d.scheme);
        let layout = match layouts.get(&key) {
            Some(l) => l.clone(),
            None => {
                let l = d.layout(layouts.len() + 1);
                layouts.insert(key, l.clone());
                l
            }
        };

        d.id = s.id;
        d.number = first + n as u32;
        d.texts = s.texts;
        let path = format!("ppt/slides/slide{}.xml", n + 1);
        d.part.clone_from(&path);
        d.parts.link(&path, "slideLayout", &layout);
        let remarks = comments(&s.e);
        if !remarks.is_empty() {
            let part = format!("ppt/comments/comment{}.xml", n + 1);
            d.parts.put(&part, format!("<cmLst>{remarks}</cmLst>"));
            d.parts.link(&path, "comments", &part);
        }
        let notes = u32_at(atom, 16).filter(|_| !template);
        if let Some(e) = notes.and_then(|n| get(*spoken.get(&n)?)) {
            d.speech(&e, n + 1);
        }
        let (mut shapes, back) = drawing(&s.e);
        let own: Vec<u8> = shapes.iter().map(holder).collect();
        let feet = s.e.kid(0x0FD9).or(common);
        let bits = feet
            .and_then(|f| f.kid(0x0FDA))
            .and_then(|a| u16_at(a.data, 2))
            .unwrap_or(0);
        let say = |i: u16| {
            feet.and_then(|f| f.all(0x0FBA).find(|r| r.inst == i))
                .map(|r| wide(r.data))
        };
        let date = if bits & 4 != 0 { say(0) } else { Some(today()) };
        d.footers = [date, say(1), say(2)];
        if !(template || bare_titles && u32_at(atom, 0) == Some(0)) {
            // 页脚、日期、页码画在母版上，每一张自己说要不要。
            for (kind, bit) in [(7, 1), (8, 8), (9, 0x20)] {
                if bits & bit != 0
                    && !own.contains(&kind)
                    && let Some(f) = d
                        .lead
                        .iter()
                        .filter_map(|m| d.masters.get(m))
                        .find_map(|m| m.shapes.iter().find(|s| holder(s) == kind))
                {
                    shapes.push(f.clone());
                }
            }
        }
        if !template {
            // 空着的占位符，放映时看不见。
            shapes.retain(|x| {
                x.kind == 75
                    || x.group.is_some()
                    || !(0x0D..=0x1A).contains(&holder(x))
                    || d.words(x).is_some_and(|t| t.text.iter().any(|c| *c > 32))
            });
        }
        let mut body = String::new();
        let back = if flags & 4 == 0 { back } else { None };
        let back = back.map(|b| d.background(b)).unwrap_or_default();
        for x in shapes {
            d.draw(x, &mut body);
        }
        let hidden =
            s.e.kid(0x03F9)
                .and_then(|r| u16_at(r.data, 10))
                .is_some_and(|f| f & 4 != 0);
        let attrs = format!(
            "{}{}",
            if hidden { " show=\"0\"" } else { "" },
            if flags & 1 == 0 {
                " showMasterSp=\"0\""
            } else {
                ""
            }
        );
        d.parts.put(
            &path,
            format!("<sld {NS}{attrs}><cSld>{back}<spTree>{body}</spTree></cSld></sld>"),
        );
        ids.push_str(&format!(
            "<sldId r:id=\"{}\"/>",
            d.parts.link(SHOW, "slide", &path)
        ));
    }
    d.parts.put(SHOW, format!("<presentation {NS} firstSlideNum=\"{first}\"><sldIdLst>{ids}</sldIdLst><sldSz cx=\"{:.0}\" cy=\"{:.0}\"/></presentation>", size[0], size[1]));
    Ok(d.parts.finish())
}

/// 这一张上的批注。
fn comments(slide: &Rec<'_>) -> String {
    let mut out = String::new();
    for c in tagged("___PPT10", &slide.kids) {
        let Some(a) = c.kid(0x2EE1).filter(|_| c.kind == 0x2EE0) else {
            continue;
        };
        let say = |i: u16| {
            let r = c.all(0x0FBA).find(|r| r.inst == i);
            escape(
                &r.map(|r| wide(r.data))
                    .unwrap_or_default()
                    .replace('\r', "\n"),
            )
        };
        let t = |i: usize| u16_at(a.data, 4 + i * 2).unwrap_or(0);
        let at = |i: usize| i32_at(a.data, 20 + i * 4).unwrap_or(0);
        // 年、月、星期、日、时、分。
        out.push_str(&format!(
            "<cm author=\"{}\" idx=\"{}\" dt=\"{:04}-{:02}-{:02}T{:02}:{:02}\"><pos x=\"{}\" y=\"{}\"/><text>{}</text></cm>",
            say(0),
            i32_at(a.data, 0).unwrap_or(0),
            t(0),
            t(1),
            t(3),
            t(4),
            t(5),
            at(0),
            at(1),
            say(1)
        ));
    }
    out
}

/// 没有“当前用户”时，从后往前找最后一次保存的记录。
fn last_edit(main: &[u8]) -> Option<usize> {
    let mut at = 0;
    let mut found = None;
    while let (Some(kind), Some(len)) = (u16_at(main, at + 2), u32_at(main, at + 4)) {
        if kind == 0x0FF5 {
            found = Some(at);
        }
        at = at.checked_add(8 + len as usize)?;
    }
    found
}

fn today() -> String {
    let day = crate::office::local_now().floor() as i64;
    let (y, m, d) = crate::office::format::civil(day - 25569);
    format!("{y}/{m}/{d}")
}

fn drawing<'a>(e: &Rec<'a>) -> (Vec<Shape<'a>>, Option<Shape<'a>>) {
    e.kid(0x040C)
        .and_then(|d| d.kid(0xF002))
        .map(escher::shapes)
        .unwrap_or_default()
}

/// 形状摆在哪：上、左、右、下。
fn place(d: Option<&[u8]>) -> Option<[f64; 4]> {
    let d = d?;
    let v = |i: usize| {
        if d.len() >= 16 {
            i32_at(d, i * 4)
        } else {
            i16_at(d, i * 2).map(i32::from)
        }
        .map(|v| f64::from(v) * UNIT)
    };
    let (t, l, r, b) = (v(0)?, v(1)?, v(2)?, v(3)?);
    Some([l.min(r), t.min(b), (r - l).abs(), (b - t).abs()])
}

impl<'a> Show<'a> {
    /// 一张母版（带着当前的配色）写成一对母版和版式，返回版式。
    fn layout(&mut self, n: usize) -> String {
        let (master, layout) = (
            format!("ppt/slideMasters/slideMaster{n}.xml"),
            format!("ppt/slideLayouts/slideLayout{n}.xml"),
        );
        let lead = self.lead.clone();
        for (path, id, tag) in [
            (&master, lead.last(), "sldMaster"),
            (
                &layout,
                lead.first().filter(|_| lead.len() > 1),
                "sldLayout",
            ),
        ] {
            self.part.clone_from(path);
            let (mut body, mut back, mut attrs) = (String::new(), String::new(), "");
            if let Some(m) = id.and_then(|id| self.masters.get(id)) {
                let shapes: Vec<_> = m
                    .shapes
                    .iter()
                    .filter(|s| holder(s) == 0)
                    .cloned()
                    .collect();
                let b = m
                    .back
                    .clone()
                    .filter(|_| tag == "sldMaster" || m.flags & 4 == 0);
                if tag == "sldLayout" && m.flags & 1 == 0 {
                    attrs = " showMasterSp=\"0\"";
                }
                back = b.map(|b| self.background(b)).unwrap_or_default();
                for s in shapes {
                    self.draw(s, &mut body);
                }
            }
            self.parts.put(
                path,
                format!("<{tag} {NS}{attrs}><cSld>{back}<spTree>{body}</spTree></cSld></{tag}>"),
            );
        }
        self.parts.link(&layout, "slideMaster", &master);
        layout
    }

    /// 演讲者备注。
    fn speech(&mut self, page: &Rec<'a>, n: usize) {
        let (shapes, _) = drawing(page);
        let text = shapes
            .iter()
            .filter(|s| holder(s) == 0x0C)
            .find_map(|s| self.words(s));
        let Some(t) = text.filter(|t| t.text.iter().any(|c| *c > 32)) else {
            return;
        };
        let part = format!("ppt/notesSlides/notesSlide{n}.xml");
        let body = format!(
            "<sp><nvSpPr><nvPr><ph type=\"body\"/></nvPr></nvSpPr><txBody>{}</txBody></sp>",
            self.paragraphs(&t)
        );
        self.parts.put(
            &part,
            format!("<notes {NS}><cSld><spTree>{body}</spTree></cSld></notes>"),
        );
        let slide = self.part.clone();
        self.parts.link(&slide, "notesSlide", &part);
    }

    fn background(&mut self, s: Shape<'a>) -> String {
        let p = s.props.over(&self.defaults);
        let fill = escher::fill(&p, self);
        format!("<bg><bgPr>{fill}</bgPr></bg>")
    }

    fn draw(&mut self, mut s: Shape<'a>, out: &mut String) {
        let from = self.dress(&mut s);
        let Some(at) = place(s.anchor).or_else(|| place(from)) else {
            return;
        };
        escher::draw(&s, at, self, out);
    }

    /// 补上母版里占位符的属性；返回占位符的位置。
    fn dress(&self, s: &mut Shape<'a>) -> Option<&'a [u8]> {
        let mut from = None;
        let kind = holder(s);
        let like: &[u8] = match kind {
            0x0D | 0x0F | 0x11 => &[3, 1],
            0x10 => &[4, 2],
            0x0E | 0x12..=0x1A => &[2, 4],
            7..=9 => &[kind],
            _ => &[],
        };
        let id = s.props.get(769);
        for m in self.lead.iter().filter_map(|m| self.masters.get(m)) {
            let base = id
                .and_then(|id| m.shapes.iter().find(|b| b.id == id))
                .or_else(|| {
                    like.iter()
                        .find_map(|k| m.shapes.iter().find(|b| holder(b) == *k))
                });
            if let Some(b) = base.filter(|b| {
                b.id != s.id || !std::ptr::eq(b.anchor.unwrap_or(&[]), s.anchor.unwrap_or(&[]))
            }) {
                s.props = s.props.over(&b.props);
                from = from.or(b.anchor);
            }
        }
        // 图片没写边框就是没有，不跟默认的线。
        if s.kind != 75 {
            s.props = s.props.over(&self.defaults);
        }
        if let Some(g) = &mut s.group {
            for k in &mut g.1 {
                self.dress(k);
            }
        }
        from
    }

    /// 表格存成一组方块和线，还原成行和列，好让行高跟着文字走。
    fn table(
        &mut self,
        frame: [i32; 4],
        kids: &[Shape<'_>],
        [x, y, w, h]: [f64; 4],
    ) -> Option<String> {
        let line = |s: &Shape<'_>| s.kind == 20;
        let cells: Vec<([i32; 4], &Shape<'_>)> = kids
            .iter()
            .filter(|k| !line(k))
            .filter_map(|k| Some((k.child?, k)))
            .collect();
        let lines: Vec<([i32; 4], &Shape<'_>)> = kids
            .iter()
            .filter(|k| line(k))
            .filter_map(|k| Some((k.child?, k)))
            .collect();
        let edges = |a: usize| {
            let mut v: Vec<i32> = cells.iter().flat_map(|c| [c.0[a], c.0[a + 2]]).collect();
            v.sort_unstable();
            v.dedup();
            v
        };
        let (xs, ys) = (edges(0), edges(1));
        if xs.len() < 2 || ys.len() < 2 || xs.len() > 200 || ys.len() > 2000 {
            return None;
        }
        let scale = [
            w / f64::from((frame[2] - frame[0]).max(1)),
            h / f64::from((frame[3] - frame[1]).max(1)),
        ];
        let find = |v: &[i32], n: i32| v.binary_search(&n).unwrap_or_else(|i| i);
        let mut grid: HashMap<(usize, usize), (usize, usize, &Shape<'_>)> = HashMap::new();
        for (r, s) in &cells {
            let (c, row) = (find(&xs, r[0]), find(&ys, r[1]));
            grid.insert(
                (row, c),
                (
                    (find(&xs, r[2]) - c).max(1),
                    (find(&ys, r[3]) - row).max(1),
                    *s,
                ),
            );
        }
        let mut covered = HashSet::new();
        let mut out = String::from("<tbl><tblPr/><tblGrid>");
        for c in xs.windows(2) {
            out.push_str(&format!(
                "<gridCol w=\"{:.0}\"/>",
                f64::from(c[1] - c[0]) * scale[0]
            ));
        }
        out.push_str("</tblGrid>");
        for (row, ry) in ys.windows(2).enumerate() {
            out.push_str(&format!(
                "<tr h=\"{:.0}\">",
                f64::from(ry[1] - ry[0]) * scale[1]
            ));
            for col in 0..xs.len() - 1 {
                let Some((cs, rs, s)) = grid.get(&(row, col)).copied() else {
                    out.push_str(if covered.contains(&(row, col)) {
                        "<tc hMerge=\"1\"/>"
                    } else {
                        "<tc/>"
                    });
                    continue;
                };
                for r in row..row + rs {
                    covered.extend((col..col + cs).map(|c| (r, c)));
                }
                let text = self.text(s).unwrap_or_default();
                let p = &s.props;
                let side = |id: u16, d: u32| p.get(id).unwrap_or(d) as i32;
                let anchor = match p.get(135).unwrap_or(0) {
                    1 | 4 => "ctr",
                    2 | 5 | 6 | 7 => "b",
                    _ => "t",
                };
                let mut own = String::new();
                let (l, t, r, b) = (
                    xs[col],
                    ys[row],
                    xs[(col + cs).min(xs.len() - 1)],
                    ys[(row + rs).min(ys.len() - 1)],
                );
                for (tag, from, to, upright) in [
                    ("lnL", l, (t, b), true),
                    ("lnR", r, (t, b), true),
                    ("lnT", t, (l, r), false),
                    ("lnB", b, (l, r), false),
                ] {
                    let hit = lines.iter().rev().find(|(q, _)| {
                        let (at, a, z, flat) = if upright {
                            (q[0], q[1], q[3], q[2] - q[0])
                        } else {
                            (q[1], q[0], q[2], q[3] - q[1])
                        };
                        flat.abs() <= 1
                            && (at - from).abs() <= 1
                            && a <= to.0 + 1
                            && z >= to.1 - 1
                            && z > a
                    });
                    if let Some((_, s)) = hit {
                        let l = escher::line(&s.props, true, self);
                        own.push_str(&format!(
                            "<{tag}{}{tag}>",
                            l.trim_start_matches("<ln").trim_end_matches("ln>")
                        ));
                    }
                }
                own.push_str(&escher::fill(p, self));
                out.push_str(&format!(
                    "<tc gridSpan=\"{cs}\" rowSpan=\"{rs}\"><txBody><bodyPr/>{text}</txBody><tcPr marL=\"{}\" marT=\"{}\" marR=\"{}\" marB=\"{}\" anchor=\"{anchor}\"{}>{own}</tcPr></tc>",
                    side(129, 91440),
                    side(130, 45720),
                    side(131, 91440),
                    side(132, 45720),
                    escher::upright(p)
                ));
            }
            out.push_str("</tr>");
        }
        out.push_str("</tbl>");
        Some(format!(
            "<graphicFrame><xfrm><off x=\"{x:.0}\" y=\"{y:.0}\"/><ext cx=\"{w:.0}\" cy=\"{h:.0}\"/></xfrm><graphic><graphicData>{out}</graphicData></graphic></graphicFrame>"
        ))
    }

    fn words(&self, s: &Shape<'_>) -> Option<Text> {
        let list = escher::records(s.words?);
        let more = tagged("___PPT9", &escher::records(s.data.unwrap_or(&[])));
        if let Some(r) = list.iter().find(|r| r.kind == 0x0F9E) {
            let mut t = self.texts.get(u32_at(r.data, 0)? as usize)?.clone();
            t.more = self
                .numbered
                .get(&(self.id, u32::from(t.kind)))
                .map_or_else(Vec::new, |d| d.to_vec());
            return Some(t);
        }
        let mut t = texts(&list).into_iter().next()?;
        if let Some(r) = more.iter().find(|r| r.kind == 0x0FAC) {
            t.more = r.data.to_vec();
        }
        Some(t)
    }

    /// 一种文字某一级的格式：母版的，再是文本框的，再是最基本的。
    fn level(&self, kind: u16, n: usize) -> (Para, Run) {
        let base = match kind {
            5 | 7 | 8 => 1,
            6 => 0,
            _ => kind,
        };
        let mut out = (Para::default(), Run::default());
        let kinds = [kind, base];
        let sheets = self
            .lead
            .iter()
            .filter_map(|m| self.masters.get(m))
            .map(|m| &m.styles)
            .chain([&self.other]);
        for s in sheets {
            for k in if kind == base {
                &kinds[..1]
            } else {
                &kinds[..]
            } {
                if let Some((p, r)) = s.get(k).and_then(|l| l.get(n).or(l.last())) {
                    out = (out.0.over(p), out.1.over(r));
                }
            }
        }
        (out.0.over(&self.basic.0), out.1.over(&self.basic.1))
    }

    /// 颜色；没定的是 `None`。
    fn ink(&self, v: u32) -> Option<String> {
        match v >> 24 {
            0xFE => Some(hex([v as u8, (v >> 8) as u8, (v >> 16) as u8])),
            n @ 0..=7 => Some(hex(self.scheme[n as usize])),
            _ => None,
        }
    }

    fn paragraphs(&self, t: &Text) -> String {
        let (paras, runs) = styles(&t.style, t.text.len());
        let rulers = ruler(&t.ruler);
        let auto = numbers(&t.more);
        let mut out = String::new();
        let mut from = 0;
        loop {
            let to = t.text[from..]
                .iter()
                .position(|c| *c == 13)
                .map_or(t.text.len(), |n| from + n);
            let (level, own) = paras
                .iter()
                .find(|p| p.0 > from)
                .map_or((0, Para::default()), |p| (p.1, p.2.clone()));
            let level = usize::from(level.min(4));
            let (base_para, base_run) = self.level(t.kind, level);
            let p = own.over(&rulers[level]).over(&base_para);
            let mut inner = String::new();
            let mut at = from;
            let mut lead = None;
            let mut i = runs.partition_point(|r| r.0 <= from);
            loop {
                let (end, r) = runs
                    .get(i)
                    .map_or((to, Run::default()), |r| (r.0.min(to), r.1.clone()));
                let r = r.over(&base_run);
                lead.get_or_insert_with(|| r.clone());
                self.run(t, at, end.max(at), &r, &mut inner);
                if end >= to {
                    break;
                }
                at = end.max(at);
                i += 1;
            }
            let lead = lead.unwrap_or_default();
            let number = auto
                .get(usize::from(lead.flags.0 >> 10 & 15))
                .copied()
                .flatten();
            out.push_str("<p>");
            self.para(&p, level, number, &mut out);
            out.push_str(&inner);
            out.push_str(&format!(
                "<endParaRPr{}</endParaRPr></p>",
                self.props(&lead, false)
            ));
            if to >= t.text.len() {
                break;
            }
            from = to + 1;
        }
        out
    }

    fn para(&self, p: &Para, level: usize, number: Option<(u16, u16)>, out: &mut String) {
        let emu = |v: i16| (f64::from(v) * UNIT).round();
        let left = p.left.unwrap_or(0);
        out.push_str(&format!(
            "<pPr lvl=\"{level}\" marL=\"{}\" indent=\"{}\"",
            emu(left),
            emu(p.first.unwrap_or(0).saturating_sub(left))
        ));
        let align = match p.align.unwrap_or(0) {
            1 => "ctr",
            2 => "r",
            3 | 6 => "just",
            4 | 5 => "dist",
            _ => "l",
        };
        out.push_str(&format!(" algn=\"{align}\""));
        if let Some(t) = p.tab.filter(|t| *t > 0) {
            out.push_str(&format!(" defTabSz=\"{}\"", emu(t)));
        }
        if p.right_to_left == Some(1) {
            out.push_str(" rtl=\"1\"");
        }
        out.push('>');
        for (tag, v) in [("lnSpc", p.line), ("spcBef", p.before), ("spcAft", p.after)] {
            match v {
                // 正数是行高的百分比，负数是固定的距离。
                Some(v @ 0..) => out.push_str(&format!(
                    "<{tag}><spcPct val=\"{}\"/></{tag}>",
                    i32::from(v) * 1000
                )),
                Some(v) => out.push_str(&format!(
                    "<{tag}><spcPts val=\"{:.0}\"/></{tag}>",
                    f64::from(-v) * 12.5
                )),
                None => {}
            }
        }
        let on = |bit: u16| p.flags.0 & bit != 0;
        if on(1) || number.is_some() {
            if let Some(c) = p.color.filter(|_| on(4)).and_then(|c| self.ink(c)) {
                out.push_str(&format!("<buClr><srgbClr val=\"{c}\"/></buClr>"));
            }
            match p.size.filter(|_| on(8)) {
                Some(v @ 1..) => {
                    out.push_str(&format!("<buSzPct val=\"{}\"/>", i32::from(v) * 1000))
                }
                Some(v) if v < 0 => {
                    out.push_str(&format!("<buSzPts val=\"{}\"/>", -i32::from(v) * 100))
                }
                _ => {}
            }
            if let Some(f) = p.font.filter(|_| on(2)).and_then(|f| self.fonts.get(&f)) {
                out.push_str(&format!("<buFont typeface=\"{}\"/>", escape(f)));
            }
            if let Some((kind, start)) = number {
                let k = NUMBERS.get(usize::from(kind)).unwrap_or(&"arabicPeriod");
                out.push_str(&format!("<buAutoNum type=\"{k}\" startAt=\"{start}\"/>"));
            } else {
                let c = char::from_u32(p.mark.unwrap_or(0x2022).into())
                    .filter(|c| *c >= ' ')
                    .unwrap_or('•');
                out.push_str(&format!("<buChar char=\"{}\"/>", escape(&c.to_string())));
            }
        } else {
            out.push_str("<buNone/>");
        }
        if let Some(tabs) = p.tabs.as_ref().filter(|t| !t.is_empty()) {
            out.push_str("<tabLst>");
            for (at, kind) in tabs {
                let k = ["l", "ctr", "r", "dec"]
                    .get(usize::from(*kind))
                    .unwrap_or(&"l");
                out.push_str(&format!("<tab pos=\"{}\" algn=\"{k}\"/>", emu(*at)));
            }
            out.push_str("</tabLst>");
        }
        out.push_str("</pPr>");
    }

    /// `rPr` 标签名后面的部分，一直到内容结束。
    fn click(&self, (id, jump): Aim) -> String {
        let to = match jump {
            1 => Some("+1"),
            2 => Some("-1"),
            3 => Some("first"),
            4 => Some("last"),
            5 => Some(crate::links::LAST_SEEN),
            6 => Some(crate::links::STOP),
            _ => self.urls.get(&id).map(String::as_str),
        };
        to.map(|t| format!("<hlinkClick href=\"{}\"/>", escape(t)))
            .unwrap_or_default()
    }

    fn props(&self, r: &Run, link: bool) -> String {
        let on = |bit: u16| r.flags.0 & bit != 0;
        let mut s = format!(" sz=\"{}\"", u32::from(r.size.unwrap_or(18)) * 100);
        for (bit, name) in [(1, "b"), (2, "i")] {
            s.push_str(&format!(" {name}=\"{}\"", u8::from(on(bit))));
        }
        if on(4) || link {
            s.push_str(" u=\"sng\"");
        }
        if let Some(up) = r.up.filter(|u| *u != 0) {
            s.push_str(&format!(" baseline=\"{}\"", i32::from(up) * 1000));
        }
        let name = |f: Option<u16>| f.and_then(|f| self.fonts.get(&f)).filter(|f| !f.is_empty());
        // 日文字体的反斜杠是“¥”，得让后面知道这是日文。
        let east = name(r.east).or_else(|| name(r.font));
        if east.is_some_and(|f| {
            [
                "JP",
                "ＭＳ",
                "Gothic",
                "ゴシック",
                "明朝",
                "Mincho",
                "Meiryo",
                "メイリオ",
            ]
            .iter()
            .any(|k| f.contains(k))
        }) {
            s.push_str(" lang=\"ja-JP\"");
        }
        let color = if link {
            hex(self.scheme[6])
        } else {
            r.color
                .and_then(|c| self.ink(c))
                .unwrap_or_else(|| hex(self.scheme[1]))
        };
        s.push_str(&format!(
            "><solidFill><srgbClr val=\"{color}\"/></solidFill>"
        ));
        if on(0x10) {
            s.push_str(&format!(
                "<effectLst><outerShdw blurRad=\"0\" dist=\"28398\" dir=\"2700000\"><srgbClr val=\"{}\"/></outerShdw></effectLst>",
                hex(self.scheme[2])
            ));
        }
        for (tag, f) in [
            ("latin", name(r.font)),
            ("ea", east),
            ("sym", name(r.symbol)),
        ] {
            if let Some(f) = f {
                s.push_str(&format!("<{tag} typeface=\"{}\"/>", escape(f)));
            }
        }
        s
    }

    fn run(&self, t: &Text, from: usize, to: usize, r: &Run, out: &mut String) {
        let linked = |i: usize| {
            let l = t.links.iter().find(|l| (l.0..l.1).contains(&i));
            l.map(|l| l.2)
        };
        let star = |i: usize| t.stars.iter().find(|s| s.0 == i).map(|s| s.1);
        let mut at = from;
        while at < to {
            let link = linked(at);
            let mut words = String::new();
            let mut held: Vec<u16> = Vec::new();
            let start = at;
            let put = |words: &mut String, out: &mut String| {
                if !words.is_empty() {
                    out.push_str(&format!(
                        "<r><rPr{}{}</rPr><t>{}</t></r>",
                        self.props(r, link.is_some()),
                        link.map(|l| self.click(l)).unwrap_or_default(),
                        escape(words)
                    ));
                    words.clear();
                }
            };
            while at < to && linked(at) == link && t.text[at] != 11 {
                if let Some(s) = star(at) {
                    words.push_str(&String::from_utf16_lossy(&std::mem::take(&mut held)));
                    match s {
                        // 母版上的页码每页不一样，写成字段，画的时候再填。
                        Star::Number => {
                            put(&mut words, out);
                            out.push_str(&format!(
                                "<fld type=\"slidenum\"><rPr{}{}</rPr><t>{}</t></fld>",
                                self.props(r, link.is_some()),
                                link.map(|l| self.click(l)).unwrap_or_default(),
                                self.number
                            ));
                        }
                        Star::Date => words.push_str(self.footers[0].as_deref().unwrap_or("")),
                        Star::Header => words.push_str(self.footers[1].as_deref().unwrap_or("")),
                        Star::Footer => words.push_str(self.footers[2].as_deref().unwrap_or("")),
                    }
                } else if t.text[at] >= 32 || t.text[at] == 9 {
                    held.push(t.text[at]);
                }
                at += 1;
            }
            words.push_str(&String::from_utf16_lossy(&held));
            put(&mut words, out);
            if at < to && t.text[at] == 11 {
                out.push_str(&format!("<br><rPr{}</rPr></br>", self.props(r, false)));
                at += 1;
            } else if at == start {
                at += 1;
            }
        }
    }
}

/// 哪几个字用哪种格式：每项的第一个数是到第几个字为止。
#[allow(clippy::type_complexity)]
fn styles(d: &[u8], len: usize) -> (Vec<(usize, u16, Para)>, Vec<(usize, Run)>) {
    let (mut paras, mut runs) = (Vec::new(), Vec::new());
    let (mut at, mut n) = (0, 0);
    while n <= len
        && let (Some(count), Some(level)) = (u32_at(d, at), u16_at(d, at + 4))
    {
        at += 6;
        let Some(p) = Para::read(d, &mut at).filter(|_| count > 0) else {
            break;
        };
        n += count as usize;
        paras.push((n, level, p));
    }
    n = 0;
    while n <= len
        && let Some(count) = u32_at(d, at).filter(|c| *c > 0)
    {
        at += 4;
        let Some(r) = Run::read(d, &mut at) else {
            break;
        };
        n += count as usize;
        runs.push((n, r));
    }
    (paras, runs)
}

impl Host for Show<'_> {
    fn color(&self, index: u32) -> [u8; 3] {
        self.scheme.get(index as usize).copied().unwrap_or([0; 3])
    }

    fn picture(&mut self, index: u32) -> Option<String> {
        let path = match self.stored.get(&index) {
            Some(p) => p.clone(),
            None => {
                let b = self
                    .blips
                    .get(index.checked_sub(1)? as usize)
                    .cloned()
                    .flatten();
                let p = b.map(|b| {
                    let p = format!("ppt/media/image{index}.{}", b.ext);
                    self.parts.put(&p, b.bytes);
                    p
                });
                self.stored.insert(index, p.clone());
                p
            }
        }?;
        Some(self.parts.link(&self.part, "image", &path))
    }

    fn embed(&mut self, b: escher::Blip) -> Option<String> {
        self.inline += 1;
        let path = format!("ppt/media/inline{}.{}", self.inline, b.ext);
        self.parts.put(&path, b.bytes);
        Some(self.parts.link(&self.part, "image", &path))
    }

    fn text(&mut self, s: &Shape<'_>) -> Option<String> {
        let t = self.words(s)?;
        t.text.iter().any(|c| *c != 13).then(|| self.paragraphs(&t))
    }

    fn object(&mut self, s: &Shape<'_>, at: [f64; 4], out: &mut String) -> bool {
        // 属性 927 的最低位：这一组是表格。
        let Some(g) = s
            .group
            .as_ref()
            .filter(|_| s.props.get(927).is_some_and(|v| v & 1 != 0))
        else {
            return false;
        };
        let Some(t) = self.table(g.0, &g.1, at) else {
            return false;
        };
        out.push_str(&t);
        true
    }

    fn mark(&self, s: &Shape<'_>) -> String {
        let to = escher::records(s.data.unwrap_or(&[]))
            .iter()
            .find_map(aim)
            .map(|a| self.click(a))
            .unwrap_or_default();
        if matches!(holder(s), 0x0D | 0x0F | 0x11) {
            format!("<ph type=\"title\"/>{to}")
        } else {
            to
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paragraph_and_run_styles() {
        // 一段：有项目符号、居中、行距 90%；字：加粗、24 点、方案颜色 2。
        let mut d = vec![4, 0, 0, 0, 1, 0];
        d.extend(0x1881u32.to_le_bytes());
        for v in [1u16, 0x2022, 1, 90] {
            d.extend(v.to_le_bytes());
        }
        d.extend(4u32.to_le_bytes());
        d.extend(0x6_0001u32.to_le_bytes());
        for v in [1u16, 24, 0, 0x0200] {
            d.extend(v.to_le_bytes());
        }
        let (p, r) = styles(&d, 3);
        assert_eq!((p[0].0, p[0].1), (4, 1));
        assert_eq!(
            (p[0].2.mark, p[0].2.align, p[0].2.line),
            (Some(0x2022), Some(1), Some(90))
        );
        assert_eq!(
            (r[0].1.flags, r[0].1.size, r[0].1.color),
            ((1, 1), Some(24), Some(0x0200_0000))
        );
    }

    #[test]
    fn switches_merge_bit_by_bit() {
        assert_eq!(merge((1, 1), (2, 3)), (3, 3));
        assert_eq!(merge((0, 1), (3, 3)), (2, 3));
    }

    #[test]
    fn automatic_numbers() {
        let mut d = Vec::new();
        d.extend(0x300_0000u32.to_le_bytes());
        for v in [1u16, 0x11, 1] {
            d.extend(v.to_le_bytes());
        }
        d.extend([0; 8]);
        assert_eq!(numbers(&d), [Some((0x11, 1))]);
        assert_eq!(NUMBERS[0x11], "ea1ChsPeriod");
    }
}
