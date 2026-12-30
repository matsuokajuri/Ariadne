//! 各家绣花机的文件：一针一针挪多远，什么时候剪线、换线。照 pyembroidery（MIT）认得的来读。
//!
//! 长度统一成 0.1 毫米，纵向朝下。

use super::{Design, Step, Thread, pack, palette};
use Step::{Colour, Cut, Jump, Sew, Stop};

/// 一个文件最多这么多针，再多就是读错了。
const MOST: usize = 4_000_000;

struct Bin<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Bin<'a> {
    fn new(b: &'a [u8], at: usize) -> Bin<'a> {
        Bin { b, at }
    }

    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let v = self.b.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(v)
    }

    fn skip(&mut self, n: usize) -> Option<()> {
        self.take(n).map(|_| ())
    }

    fn u1(&mut self) -> Option<usize> {
        Some(usize::from(self.take(1)?[0]))
    }

    fn u2(&mut self) -> Option<usize> {
        let v = self.take(2)?;
        Some(usize::from(u16::from_le_bytes([v[0], v[1]])))
    }

    fn u4(&mut self) -> Option<usize> {
        let v = self.take(4)?;
        Some(u32::from_le_bytes([v[0], v[1], v[2], v[3]]) as usize)
    }

    fn big2(&mut self) -> Option<usize> {
        let v = self.take(2)?;
        Some(usize::from(u16::from_be_bytes([v[0], v[1]])))
    }

    fn big4(&mut self) -> Option<i32> {
        let v = self.take(4)?;
        Some(i32::from_be_bytes([v[0], v[1], v[2], v[3]]))
    }

    fn pair(&mut self) -> Option<(f64, f64)> {
        let v = self.take(2)?;
        Some((near(v[0]), near(v[1])))
    }

    /// 前面写着多长的一段字。
    fn text(&mut self) -> Option<String> {
        let n = self.u1()?;
        Some(words(self.take(n)?))
    }

    fn long_text(&mut self) -> Option<&'a [u8]> {
        let n = self.big2()?;
        self.take(n)
    }
}

fn near(b: u8) -> f64 {
    f64::from(b as i8)
}

fn words(b: &[u8]) -> String {
    let b = b.split(|c| *c == 0).next().unwrap_or_default();
    specular_subs::charset::name(b).trim().to_owned()
}

fn rgb(b: &[u8]) -> [u8; 3] {
    [b[0], b[1], b[2]]
}

fn kept(v: u32) -> Option<Thread> {
    let [_, r, g, b] = v.to_be_bytes();
    Some(Thread {
        rgb: [r, g, b],
        name: String::new(),
    })
}

fn listed(table: &[u32], i: usize) -> Option<Thread> {
    kept(*table.get(i)?)
}

/// 照扩展名读；不像这一种的是 `None`。
pub fn read(b: &[u8], ext: &str) -> Option<Design> {
    // 好几种没有任何标记；至少不会是文字。
    if !b.iter().take(4096).any(|c| *c < 9) {
        return None;
    }
    let mut d = Design::default();
    match ext {
        "dst" | "tap" | "dsb" | "dsz" => {
            title(b, &mut d)?;
            let from = b.get(512..)?;
            match ext {
                "dsb" => b_records(from, &mut d),
                "dsz" => z_records(from, &mut d),
                _ => dst(from, &mut d),
            }
        }
        "gt" => z_records(b.get(0x200..)?, &mut d),
        "fxy" => z_records(b.get(0x100..)?, &mut d),
        "exp" => exp(b, &mut d)?,
        "pes" => pes(b, &mut d)?,
        "pec" => pec(
            b,
            b.starts_with(b"#PEC0001").then_some(8)?,
            &mut d,
            Vec::new(),
        )?,
        "jef" => jef(b, &mut d)?,
        "sew" => sew(b, &mut d)?,
        "vp3" => vp3(b, &mut d)?,
        "xxx" => xxx(b, &mut d)?,
        "hus" => hus(b, &mut d)?,
        "shv" => shv(b, &mut d)?,
        "pcs" | "pcd" | "pcq" => pcs(b, &mut d, false)?,
        "pcm" => pcs(b, &mut d, true)?,
        "u01" => u01(b.get(0x100..)?, &mut d),
        "ksm" => ksm(b.get(0x200..)?, &mut d),
        "emd" => emd(b, &mut d)?,
        "zhs" => zhs(b, &mut d)?,
        "10o" if b.starts_with(&[0x8A, 0, 0]) => marked(b.as_chunks::<3>().0, &mut d),
        "stx" if b.starts_with(b"STX") => {
            let from = Bin::new(b.get(0x14..)?, 0).u4()?;
            exp(b.get(from..)?, &mut d)?;
        }
        "phb" => phb(b, &mut d)?,
        "phc" => phc(b, &mut d)?,
        "csd" => csd(b, &mut d)?,
        _ => return None,
    }
    let sewn = d
        .steps
        .iter()
        .filter(|s| matches!(s, Sew(..) | Step::To(..)))
        .count();
    (sewn > 1).then_some(d)
}

/// Tajima 的文件头：名字，有时还有线的颜色。
fn title(b: &[u8], d: &mut Design) -> Option<()> {
    let head = b.get(..512)?;
    if !head.starts_with(b"LA:") {
        return None;
    }
    for line in head.split(|c| matches!(c, b'\r' | b'\n' | 0x1a)) {
        let Some(value) = line.get(3..) else { continue };
        match &line[..2] {
            b"LA" => d.title = words(value),
            b"TC" => {
                let line = words(value);
                let mut parts = line.split(',').map(str::trim);
                let hex = parts.next().unwrap_or("").trim_start_matches('#');
                if let Some(v) = u32::from_str_radix(hex, 16).ok().filter(|_| hex.len() == 6)
                    && let Some(mut t) = kept(v)
                {
                    let rest: Vec<&str> = parts.filter(|p| !p.is_empty()).collect();
                    t.name = rest.join(" ");
                    d.threads.push(t);
                }
            }
            _ => {}
        }
    }
    Some(())
}

/// 三个字节一针，每一位代表挪 1、3、9、27、81。
fn dst(b: &[u8], d: &mut Design) {
    let mut sequins = false;
    for r in b.as_chunks::<3>().0.iter().take(MOST) {
        let bit = |b: u8, up: u8, down: u8, k: f64| {
            k * (f64::from(b >> up & 1) - f64::from(b >> down & 1))
        };
        let [p, q, c] = *r;
        let x = bit(c, 2, 3, 81.0)
            + bit(q, 2, 3, 27.0)
            + bit(p, 2, 3, 9.0)
            + bit(q, 0, 1, 3.0)
            + bit(p, 0, 1, 1.0);
        let y = bit(c, 5, 4, 81.0)
            + bit(q, 5, 4, 27.0)
            + bit(p, 5, 4, 9.0)
            + bit(q, 7, 6, 3.0)
            + bit(p, 7, 6, 1.0);
        let y = -y;
        if c & 0xF3 == 0xF3 {
            break;
        } else if c & 0xC3 == 0xC3 {
            d.turn(x, y);
        } else if c & 0x43 == 0x43 {
            sequins = !sequins;
        } else if c & 0x83 == 0x83 {
            // 亮片是缝住的，跳针不是。
            d.steps.push(if sequins { Sew(x, y) } else { Jump(x, y) });
        } else {
            d.steps.push(Sew(x, y));
        }
    }
}

fn z_records(b: &[u8], d: &mut Design) {
    for r in b.as_chunks::<3>().0.iter().take(MOST) {
        let (y, x) = turned(r[0], r[1], r[2] & 0x20 != 0, r[2] & 0x40 != 0);
        match r[2] {
            c if c & 0x1F == 0 => d.steps.push(Sew(x, y)),
            c if c & 0x1F == 1 => d.steps.push(Jump(x, y)),
            0x82 => d.steps.push(Stop),
            0x9B => d.steps.push(Cut),
            c @ 0x83..=0x9A => d.needle(usize::from(c - 0x83) >> 1),
            _ => break,
        }
    }
}

/// 没有正负号的一对，另有两位说朝哪边；纵向本来朝上。
fn turned(y: u8, x: u8, back_y: bool, back_x: bool) -> (f64, f64) {
    let one = |v: u8, back: bool| if back { -f64::from(v) } else { f64::from(v) };
    (one(y, !back_y), one(x, back_x))
}

fn b_records(b: &[u8], d: &mut Design) {
    for r in b.as_chunks::<3>().0.iter().take(MOST) {
        let (y, x) = turned(r[1], r[2], r[0] & 0x40 != 0, r[0] & 0x20 != 0);
        match r[0] {
            0xF8 => break,
            0xE7 => d.steps.push(Cut),
            0xE8 => d.steps.push(Stop),
            c @ 0xE9..0xF8 => d.needle(usize::from(c - 0xE9)),
            c if c & 0x1F == 0 => d.steps.push(Sew(x, y)),
            c if c & 0x1F == 1 => d.steps.push(Jump(x, y)),
            _ => break,
        }
    }
}

fn u01(b: &[u8], d: &mut Design) {
    for r in b.as_chunks::<3>().0.iter().take(MOST) {
        let (y, x) = turned(r[1], r[2], r[0] & 0x40 != 0, r[0] & 0x20 != 0);
        match r[0] & 0x1F {
            _ if r[0] == 0x2B => break,
            0 | 2 | 4 => d.steps.push(Sew(x, y)),
            1 | 3 | 5 => d.steps.push(Jump(x, y)),
            6 | 7 => d.steps.extend([Cut, Jump(x, y)]),
            8 => d.steps.extend([Stop, Jump(x, y)]),
            c @ 9..=0x17 => {
                d.needle(usize::from(c - 9));
                d.steps.push(Jump(x, y));
            }
            _ => break,
        }
    }
}

fn ksm(b: &[u8], d: &mut Design) {
    let (mut cut, mut sewn) = (false, false);
    for r in b.as_chunks::<3>().0.iter().take(MOST) {
        let (y, x) = turned(r[0], r[1], r[2] & 0x20 != 0, r[2] & 0x40 != 0);
        if (x, y) != (0.0, 0.0) {
            d.steps.push(if cut { Jump(x, y) } else { Sew(x, y) });
            sewn |= !cut;
        }
        match r[2] & 0x1F {
            0 => {}
            0x07 | 0x13 | 0x1D => {
                if sewn {
                    d.steps.push(Cut);
                }
                cut = true;
            }
            0x17..=0x19 | 0x1B => cut = false,
            c @ 0x0B..=0x12 => {
                d.needle(usize::from(c - 0x0B));
                cut = true;
            }
            0x05 => d.steps.push(Stop),
            _ => break,
        }
    }
}

/// 没有文件头，连名字也没有：每一条都要说得通才算。
fn exp(b: &[u8], d: &mut Design) -> Option<()> {
    let mut r = Bin::new(b, 0);
    while r.at + 1 < b.len() {
        let (p, q) = (b[r.at], b[r.at + 1]);
        r.at += 2;
        if p != 0x80 {
            d.steps.push(Sew(near(p), -near(q)));
            continue;
        }
        let Some((x, y)) = r.pair() else { break };
        match q {
            0x80 => d.steps.push(Cut),
            0x02 => d.steps.push(Sew(x, -y)),
            0x04 => d.steps.push(Jump(x, -y)),
            0x01 => d.turn(x, -y),
            // 后面剩下的不多，是写完了；还有很多，就不是这种文件。
            _ if b.len() - r.at < 16 && d.steps.len() > 8 => break,
            _ => return None,
        }
    }
    Some(())
}

fn emd(b: &[u8], d: &mut Design) -> Option<()> {
    if !b.starts_with(b"@EMD") {
        return None;
    }
    let mut r = Bin::new(b, 0x30);
    while let Some(v) = r.take(2) {
        if v[0] != 0x80 {
            d.steps.push(Sew(near(v[0]), -near(v[1])));
            continue;
        }
        match v[1] {
            0x80 => {
                let Some((x, y)) = r.pair() else { break };
                d.steps.push(Jump(x, -y));
            }
            0x2A => d.steps.push(Colour),
            0x7D => {}
            0xAD | 0x90 => d.steps.push(Cut),
            _ => break,
        }
    }
    Some(())
}

/// Brother 的：前面写线和说明，针都在后面那一段 PEC 里。
fn pes(b: &[u8], d: &mut Design) -> Option<()> {
    if b.starts_with(b"#PEC0001") {
        return pec(b, 8, d, Vec::new());
    }
    if !b.starts_with(b"#PES") {
        return None;
    }
    let at = Bin::new(b, 8).u4()?;
    let mut threads = Vec::new();
    // 前面读不通，针还是读得出来。
    let _ = pes_head(b, d, &mut threads);
    pec(b, at, d, threads)
}

fn pes_head(b: &[u8], d: &mut Design, threads: &mut Vec<Thread>) -> Option<()> {
    let version: u32 = std::str::from_utf8(b.get(4..8)?).ok()?.parse().ok()?;
    if version < 40 {
        return None;
    }
    let mut r = Bin::new(b, 16);
    d.title = r.text()?;
    for _ in 0..4 {
        r.text()?;
    }
    // 中间隔着多少、有几段字，每版都不同。
    let (hoop, first, last) = match version {
        50 | 55 | 56 => (None, 24, 24),
        60 | 70 => (None, 36, 24),
        80 => (None, 38, 26),
        90 => (Some(14), 30, 34),
        100 => (Some(14), 38, 34),
        _ => return None,
    };
    if let Some(n) = hoop {
        r.skip(n)?;
        r.text()?;
    }
    r.skip(first)?;
    r.text()?;
    r.skip(last)?;
    if (r.u2()?, r.u2()?, r.u2()?) != (0, 0, 0) {
        return None;
    }
    for _ in 0..r.u2()? {
        let number = r.text()?;
        let rgb = rgb(r.take(3)?);
        r.skip(5)?;
        let (name, brand) = (r.text()?, r.text()?);
        r.text()?;
        let words = [brand, number, name];
        let words: Vec<String> = words.into_iter().filter(|w| !w.is_empty()).collect();
        threads.push(Thread {
            rgb,
            name: words.join(" "),
        });
    }
    Some(())
}

fn pec(b: &[u8], at: usize, d: &mut Design, own: Vec<Thread>) -> Option<()> {
    let p = b.get(at..)?;
    if !p.starts_with(b"LA:") {
        return None;
    }
    if d.title.is_empty() {
        d.title = words(p.get(3..19)?);
    }
    let count = (usize::from(*p.get(48)?) + 1) % 256;
    let used = p.get(49..49 + count)?;
    let table = |i: u8| listed(&palette::PEC, (usize::from(i) % 65).checked_sub(1)?);
    if own.len() >= used.len() {
        d.threads = own;
    } else {
        // 写了的线不够：同一个号用同一种，轮到新的号才往下取。
        let mut known: Vec<(u8, Thread)> = Vec::new();
        let mut own = own.into_iter();
        for i in used {
            if !known.iter().any(|k| k.0 == *i) {
                known.push((*i, own.next().or_else(|| table(*i)).unwrap_or_default()));
            }
            let t = known.iter().find(|k| k.0 == *i).map(|k| k.1.clone());
            d.threads.extend(t);
        }
    }
    pec_steps(Bin::new(p, 0x210), d);
    Some(())
}

fn pec_steps(mut r: Bin<'_>, d: &mut Design) {
    // 一个数：短的一个字节七位，长的两个字节十二位，头上几位另有意思。
    let long = |a: usize, b: usize| {
        let v = (a << 8 | b) & 0xFFF;
        if v > 0x7FF {
            v as f64 - 4096.0
        } else {
            v as f64
        }
    };
    let short = |a: usize| if a > 63 { a as f64 - 128.0 } else { a as f64 };
    while d.steps.len() < MOST {
        let (Some(a), Some(mut c)) = (r.u1(), r.u1()) else {
            break;
        };
        if (a, c) == (0xFF, 0) {
            break;
        }
        if (a, c) == (0xFE, 0xB0) {
            r.skip(1);
            d.steps.push(Colour);
            continue;
        }
        let mut flags = 0;
        let x = if a & 0x80 != 0 {
            flags |= a;
            let x = long(a, c);
            let Some(next) = r.u1() else { break };
            c = next;
            x
        } else {
            short(a)
        };
        let y = if c & 0x80 != 0 {
            flags |= c;
            let Some(e) = r.u1() else { break };
            long(c, e)
        } else {
            short(c)
        };
        if flags & 0x20 != 0 {
            d.steps.push(Cut);
        }
        d.steps.push(if flags & 0x30 != 0 {
            Jump(x, y)
        } else {
            Sew(x, y)
        });
    }
}

/// 两种 Brother 机器自己的存法用的线：个数在 `at`，后面一个字节一种。
fn brother(b: &[u8], at: usize, d: &mut Design) -> Option<usize> {
    let mut r = Bin::new(b, 11);
    d.title = words(r.take(16)?);
    r.at = at;
    let count = r.u2()?;
    for i in r.take(count)? {
        let own = (usize::from(*i) % 65).checked_sub(1);
        d.threads.push(
            own.and_then(|i| listed(&palette::PEC, i))
                .unwrap_or_default(),
        );
    }
    Some(count)
}

fn phb(b: &[u8], d: &mut Design) -> Option<()> {
    if !b.starts_with(b"#PHB") {
        return None;
    }
    brother(b, 0x71, d)?;
    // 一段接一段，前一段写着后一段离得多远。
    let mut r = Bin::new(b, 0x54);
    r.at = 0x52 + r.u4()?;
    let from = r.at + 2;
    r.at = from + r.u4()?;
    let from = r.at;
    r.at = from + r.u4()?;
    r.skip(14)?;
    let more = r.u1()?;
    r.skip(more + 0x15)?;
    pec_steps(r, d);
    Some(())
}

fn phc(b: &[u8], d: &mut Design) -> Option<()> {
    if !b.starts_with(b"#PHC") {
        return None;
    }
    brother(b, 0x4D, d)?;
    // 从 0x2C 算起多远是第一段；每一段都写着自己多长、到文件末尾还有多少。
    let mut r = Bin::new(b, 0x30);
    r.at = 0x2E + r.u4()?;
    let from = r.at;
    let n = r.u4()?;
    if from + r.u4()? != b.len() {
        return None;
    }
    r.at = from + 2 + n;
    let n = r.u4()?;
    r.skip(n.checked_add(10)?)?;
    let n = r.u1()?;
    r.skip(n + 0x1D)?;
    pec_steps(r, d);
    Some(())
}

/// 三个字节一条：是什么、纵向、横向。
fn marked(all: &[[u8; 3]], d: &mut Design) {
    for r in all.iter().take(MOST) {
        let (y, x) = turned(r[1], r[2], r[0] & 0x40 != 0, r[0] & 0x20 != 0);
        match r[0] {
            0x8A => {}
            0x85 => d.steps.push(Colour),
            0x82 => d.steps.push(Stop),
            0x81 => d.steps.push(Cut),
            c if c & 0x1F == 0 => d.steps.push(Sew(x, y)),
            c if c & 0x1F == 0x10 => d.steps.push(Jump(x, y)),
            _ => break,
        }
    }
}

/// Singer 的：每个字节照所在的位置打乱过。先是 16 种颜色，再是依次用哪几种。
fn csd(b: &[u8], d: &mut Design) -> Option<()> {
    let first = *b.first()?;
    let plain = first == 0x7C || b.get(2) == Some(&0xC3);
    let mut seed: u32 = if plain { 12 } else { first.into() };
    let mut next = || {
        seed = seed.wrapping_mul(0x41C6_4E6D).wrapping_add(0x3039);
        (seed >> 16) as u8
    };
    let sub: Vec<u8> = (0..479).map(|_| next()).collect();
    let mix: Vec<u8> = (0..501).map(|_| next()).collect();
    let own: Vec<u8> = (b.iter().enumerate())
        .map(|(n, v)| {
            let n = if plain { n } else { moved(n) };
            (v ^ mix[n % 501]).wrapping_sub(sub[n % 479])
        })
        .collect();
    let colours: Vec<[u8; 3]> = own.get(8..56)?.chunks(3).map(rgb).collect();
    let steps = own.get(72..)?.as_chunks::<3>().0;
    // 头一条是开始，不是的就不是这种文件。
    if steps.first()?[0] != 0x8A {
        return None;
    }
    marked(steps, d);
    let changes = d.steps.iter().filter(|s| matches!(s, Colour)).count();
    for i in own[58..72].iter().cycle().take(changes + 1) {
        let own = colours.get(usize::from(*i)).copied();
        d.threads.push(Thread {
            rgb: own.unwrap_or_default(),
            name: String::new(),
        });
    }
    Some(())
}

/// 另一种打乱的办法里，这个位置的字节用哪个位置的数。
fn moved(n: usize) -> usize {
    let (low, high) = (n & 0xFF, n & !0xFF);
    let back = match high % 0x300 {
        0x100 => low < 2,
        0x200 => low == 0,
        _ => false,
    };
    let high = if back { high - 0x100 } else { high };
    usize::from(palette::MOVED[low]) | high
}

fn jef(b: &[u8], d: &mut Design) -> Option<()> {
    let from = Bin::new(b, 0).u4()?;
    let count = Bin::new(b, 24).u4().filter(|n| *n < 1000)?;
    if from < 0x74 + 4 * count || from >= b.len() {
        return None;
    }
    let mut r = Bin::new(b, 0x74);
    let mut table = Vec::new();
    for _ in 0..count {
        let i = (r.u4()? as u32 as i32).unsigned_abs() as usize % 79;
        // 零号不是线，是停一下。
        table.push(i.checked_sub(1).and_then(|i| listed(&palette::JEF, i)));
    }
    let mut r = Bin::new(b, from);
    let mut next = 1;
    while let Some(v) = r.take(2) {
        if v[0] != 0x80 {
            d.steps.push(Sew(near(v[0]), -near(v[1])));
            continue;
        }
        let Some((x, y)) = r.pair() else { break };
        match v[1] {
            0x02 => d.steps.push(Jump(x, -y)),
            0x01 => {
                if table.get(next).is_some_and(Option::is_none) {
                    table.remove(next);
                    d.steps.push(Stop);
                } else {
                    next += 1;
                    d.turn(x, -y);
                }
            }
            _ => break,
        }
    }
    d.threads = table.into_iter().flatten().collect();
    Some(())
}

fn sew(b: &[u8], d: &mut Design) -> Option<()> {
    let mut r = Bin::new(b, 0);
    let count = r.u2().filter(|n| *n < 1000)?;
    for _ in 0..count {
        d.threads.extend(listed(&palette::SEW, r.u2()? % 79));
    }
    let mut r = Bin::new(b, 0x1D78);
    while let Some(v) = r.take(2) {
        if v[0] != 0x80 {
            d.steps.push(Sew(near(v[0]), -near(v[1])));
            continue;
        }
        let Some((x, y)) = r.pair() else { break };
        match v[1] {
            c if c & 1 != 0 => d.steps.push(Colour),
            0x02 | 0x04 => d.steps.push(Jump(x, -y)),
            0x10 => d.steps.push(Sew(x, -y)),
            _ => break,
        }
    }
    Some(())
}

fn vp3(b: &[u8], d: &mut Design) -> Option<()> {
    if !b.starts_with(b"%vsm%\0") {
        return None;
    }
    let mut r = Bin::new(b, 6);
    r.long_text()?;
    r.skip(7)?;
    // 说明是两个字节一个字的。
    let note = r.long_text()?;
    let note: Vec<u16> = note
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_be_bytes(*c))
        .collect();
    d.title = String::from_utf16_lossy(&note)
        .trim()
        .lines()
        .next()
        .unwrap_or("")
        .to_owned();
    r.skip(32)?;
    let middle = (f64::from(r.big4()?) / 100.0, -f64::from(r.big4()?) / 100.0);
    r.skip(27)?;
    r.long_text()?;
    r.skip(24)?;
    r.long_text()?;
    let count = r.big2()?;
    for i in 0..count {
        if i > 0 {
            d.steps.push(Colour);
        }
        r.skip(3)?;
        let end = r.big4()? as u32 as usize;
        let end = (r.at + end).min(b.len());
        let x = f64::from(r.big4()?) / 100.0 + middle.0;
        let y = -f64::from(r.big4()?) / 100.0 + middle.1;
        d.steps.push(Step::Go(x, y));
        let n = r.u1()?;
        r.skip(1)?;
        let mut t = Thread::default();
        for _ in 0..n {
            t.rgb = rgb(r.take(3)?);
            r.skip(3)?;
        }
        r.skip(2)?;
        let (number, name, brand) = (r.long_text()?, r.long_text()?, r.long_text()?);
        let all = [brand, number, name].map(words);
        let all: Vec<String> = all.into_iter().filter(|w| !w.is_empty()).collect();
        t.name = all.join(" ");
        d.threads.push(t);
        r.skip(18)?;
        while r.at + 1 < end {
            let v = r.take(2)?;
            if v[0] != 0x80 {
                d.steps.push(Sew(near(v[0]), near(v[1])));
                continue;
            }
            match v[1] {
                0x01 => {
                    let (x, y) = (r.big2()? as u16 as i16, r.big2()? as u16 as i16);
                    d.steps.push(Sew(f64::from(x), f64::from(y)));
                    r.skip(2);
                }
                0x03 => d.steps.push(Cut),
                _ => {}
            }
        }
        r.at = end;
    }
    Some(())
}

fn xxx(b: &[u8], d: &mut Design) -> Option<()> {
    let count = Bin::new(b, 0x27).u2().filter(|n| *n < 1000)?;
    let mut r = Bin::new(b, 0x100);
    while let Some(v) = r.take(2) {
        match v[0] {
            0x7D | 0x7E => {
                r.at -= 1;
                let (x, y) = (r.u2()? as u16 as i16, r.u2()? as u16 as i16);
                d.steps.push(Jump(f64::from(x), -f64::from(y)));
            }
            0x7F => {
                let (x, y) = r.pair()?;
                match v[1] {
                    0x01 => d.steps.push(Jump(x, -y)),
                    0x03 => d.steps.extend([Cut, Jump(x, -y)]),
                    0x08 | 0x0A..=0x17 => d.steps.push(Colour),
                    0x7F | 0x18 => break,
                    _ => {}
                }
            }
            _ => d.steps.push(Sew(near(v[0]), -near(v[1]))),
        }
    }
    r.skip(2)?;
    for _ in 0..count {
        let v = r.big4()?;
        d.threads.extend(kept(v as u32));
    }
    Some(())
}

fn hus(b: &[u8], d: &mut Design) -> Option<()> {
    let mut r = Bin::new(b, 4);
    let (n, colours) = (r.u4()?, r.u4()?);
    let mut r = Bin::new(b, 0x14);
    let (a, x, y) = (r.u4()?, r.u4()?, r.u4()?);
    if n > MOST || colours > 1000 || !(a <= x && x <= y && y < b.len()) {
        return None;
    }
    let mut r = Bin::new(b, 0x2A);
    for _ in 0..colours {
        d.threads.extend(listed(&palette::HUS, r.u2()? % 29));
    }
    let [c, x, y] = [&b[a..x], &b[x..y], &b[y..]].map(|b| pack::expand(b, n));
    for ((c, x), y) in c.iter().zip(&x).zip(&y) {
        let (x, y) = (near(*x), -near(*y));
        match c {
            0x80 => d.steps.push(Sew(x, y)),
            0x81 => d.steps.push(Jump(x, y)),
            0x84 => d.turn(x, y),
            0x88 => d.steps.extend([Jump(x, y), Cut]),
            _ => break,
        }
    }
    Some(())
}

fn shv(b: &[u8], d: &mut Design) -> Option<()> {
    if !b.starts_with(b"Embroidery disk") {
        return None;
    }
    let mut r = Bin::new(b, 0x56);
    d.title = r.text()?;
    let (w, h) = (r.u1()?, r.u1()?);
    r.skip(h.div_ceil(2) * w + 4)?;
    let count = r.u1()?;
    r.skip(18)?;
    let mut each = Vec::new();
    for _ in 0..count {
        each.push(r.big4()? as u32 as usize);
        d.threads.extend(listed(&palette::SHV, r.u1()? % 43));
        r.skip(9)?;
    }
    r.at = r.at.checked_sub(2)?;
    let (mut jump, mut own, mut colour) = (false, 0, 0);
    while let Some(v) = r.take(2) {
        // 每种颜色几针，写在前面。
        if each.get(colour).is_some_and(|n| own >= *n) && colour + 1 < each.len() {
            d.steps.push(Colour);
            (own, colour) = (0, colour + 1);
        }
        if v[0] == 0x80 {
            match v[1] {
                3 => continue,
                2 => {
                    jump = false;
                    continue;
                }
                1 => {
                    let (Some(x), Some(y)) = (r.big2(), r.big2()) else {
                        break;
                    };
                    let one = |v: usize| f64::from(v as u16 as i16);
                    d.steps.push(Jump(one(x), one(y)));
                    jump = true;
                    own += 2;
                    continue;
                }
                _ => {}
            }
        }
        let (x, y) = (near(v[0]), near(v[1]));
        d.steps.push(if jump { Jump(x, y) } else { Sew(x, y) });
        own += 1;
    }
    Some(())
}

/// Pfaff 的几种：写的是在哪里，不是挪多远。
fn pcs(b: &[u8], d: &mut Design, big: bool) -> Option<()> {
    let mut r = Bin::new(b, 2);
    let count = if big { r.big2()? } else { r.u2()? };
    // 同名的还有点云、照片和声音：前面写的数目要和文件一样长。
    let head = 6 + count * if big { 2 } else { 4 };
    let mut n = Bin::new(b, head - 2);
    let n = if big { n.big2()? } else { n.u2()? };
    if count == 0 || count > 256 || n == 0 || head + 9 * n > b.len() {
        return None;
    }
    for _ in 0..count {
        if big {
            d.threads.extend(listed(&palette::PCM, r.big2()? % 16));
        } else {
            let v = r.take(4)?;
            d.threads.push(Thread {
                rgb: rgb(v),
                name: String::new(),
            });
        }
    }
    r.skip(2)?;
    let far = |a: u8, b: u8, c: u8| f64::from(i32::from_be_bytes([a, b, c, 0]) >> 8) * 5.0 / 3.0;
    while let Some(v) = r.take(9) {
        let (x, y) = if big {
            (far(v[0], v[1], v[2]), far(v[4], v[5], v[6]))
        } else {
            (far(v[3], v[2], v[1]), far(v[7], v[6], v[5]))
        };
        match v[8] {
            0 => d.steps.push(Step::To(x, -y)),
            c if c & 1 != 0 => d.steps.push(Colour),
            c if c & 4 != 0 => d.steps.push(Step::Go(x, -y)),
            _ => break,
        }
    }
    Some(())
}

fn zhs(b: &[u8], d: &mut Design) -> Option<()> {
    let mut r = Bin::new(b, 0x0F);
    let (from, head) = (r.u4()?, r.u4()?);
    let mut r = Bin::new(b, head);
    for _ in 0..r.u1()? {
        d.threads.push(Thread {
            rgb: rgb(r.take(3)?),
            name: String::new(),
        });
    }
    let (mut x, mut y) = (0.0, 0.0);
    for v in b.get(from..)?.as_chunks::<3>().0.iter().take(MOST) {
        let [c, p, q] = *v;
        if c == 0x10 {
            continue;
        }
        // 横竖两个数的位交错着放。
        let one = |a: u8| {
            let v = f64::from(a as i8);
            if v >= 63.0 {
                v + 1.0
            } else if v <= -63.0 {
                v - 1.0
            } else {
                v
            }
        };
        x += one(p & 0x55 | q & 0xAA);
        y -= one(q & 0x55 | p & 0xAA);
        match c {
            0x01 | 0x02 => {
                d.steps.push(if c == 2 { Sew(x, y) } else { Jump(x, y) });
                (x, y) = (0.0, 0.0);
            }
            0x04 => {
                d.steps.push(Colour);
                (x, y) = (0.0, 0.0);
            }
            0x80 => break,
            _ => {}
        }
    }
    Some(())
}
