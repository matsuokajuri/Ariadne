//! Windows 的事件日志（`.evtx`）：一条事件一行。事件写成二进制的 XML：照着模板填空，
//! 模板在同一块（64 KB）里只写一遍。

use std::ops::Range;
use std::sync::Arc;

use ariadne_lang::t;
use specular_core::Source;
use specular_gis::arrow::timestamp_text;

use super::traces::stamp;
use super::{Datum, Made, Records, extent};

const CHUNK: usize = 0x1_0000;
/// 套得再深就不往下读了。
const DEEPEST: usize = 32;

pub fn is_log(b: &[u8]) -> bool {
    b.starts_with(b"ElfFile\0")
}

struct Log {
    source: Arc<Source>,
    heads: Vec<String>,
    /// 每条在哪一块、块里的哪儿。
    all: Vec<(usize, usize)>,
}

pub fn open(source: &Arc<Source>, stem: String) -> Made {
    let b = source.bytes();
    let mut all = Vec::new();
    let mut at = b
        .get(40..42)
        .map_or(4096, |b| usize::from(b[1]) << 8 | usize::from(b[0]));
    if at < 128 {
        at = 4096;
    }
    let mut torn = false;
    while at < b.len() {
        let c = &b[at..b.len().min(at + CHUNK)];
        if c.starts_with(b"ElfChnk\0") {
            torn |= c.len() < CHUNK;
            let mut i = 0x200;
            while c.get(i..i + 4) == Some(b"**\0\0") {
                let Some(n) = word(c, i + 4).filter(|n| *n >= 28) else {
                    break;
                };
                let end = i + n as usize;
                if end > c.len() {
                    break;
                }
                let id = long(c, i + 8).unwrap_or(0);
                all.push((id, (at, i)));
                i = end;
            }
        }
        at += CHUNK;
    }
    // 写满了会从头再写，块的先后不是事件的先后。
    all.sort_unstable();
    let own = Log {
        source: Arc::clone(source),
        heads: heads(),
        all: all.into_iter().map(|a| a.1).collect(),
    };
    let what = extent("EVTX", own.all.len(), own.heads.len());
    let mut said = vec![t!("仅显示事件记录的数据，不含系统提供的说明文字").to_owned()];
    if torn {
        said.push(crate::ended().to_owned());
    }
    Ok((what, vec![(stem, Box::new(own) as Box<dyn Records>)], said))
}

/// 每列的名字。
pub(super) fn heads() -> Vec<String> {
    let all = [
        t!("时间"),
        t!("事件级别"),
        t!("事件来源"),
        t!("事件 ID"),
        t!("内容"),
        t!("日志名称"),
        t!("计算机"),
        t!("用户"),
    ];
    all.map(str::to_owned).to_vec()
}

impl Records for Log {
    fn heads(&self) -> &[String] {
        &self.heads
    }

    fn count(&self) -> u64 {
        self.all.len() as u64
    }

    fn read(&self, from: u64, n: usize, cols: Range<usize>, _: bool) -> Vec<Vec<Datum>> {
        let from = usize::try_from(from).unwrap_or(usize::MAX);
        let one = |(chunk, at): &(usize, usize)| {
            let b = self.source.bytes();
            let c = &b[*chunk..b.len().min(chunk + CHUNK)];
            let row = event(c, *at).unwrap_or_else(|| vec![Datum::faint(t!("文件不完整或已损坏"))]);
            let cell = |i| row.get(i).cloned().unwrap_or_default();
            cols.clone().map(cell).collect()
        };
        self.all.iter().skip(from).take(n).map(one).collect()
    }
}

pub(super) fn half(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(*b.get(at..)?.first_chunk()?))
}

pub(super) fn word(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*b.get(at..)?.first_chunk()?))
}

fn long(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(*b.get(at..)?.first_chunk()?))
}

/// 从 1601 年起，一百纳秒一格。
fn filetime(v: u64) -> i64 {
    (v / 10).cast_signed() - 11_644_473_600_000_000
}

fn event(c: &[u8], at: usize) -> Option<Vec<Datum>> {
    let n = word(c, at + 4)? as usize;
    let mut r = Reader {
        c,
        at: at + 24,
        end: at + n - 4,
    };
    let mut root = Node::default();
    r.fragment(&[], &mut root, 0);
    let e = root.down("Event")?;
    let sys = e.down("System")?;
    let text = |n: &str| sys.down(n).map(Node::words).unwrap_or_default();
    let on = |n: &str, a: &str| sys.down(n).and_then(|x| x.on(a)).unwrap_or_default();
    let level = match &*text("Level") {
        "1" => t!("事件日志", "严重"),
        "2" => t!("事件日志", "错误"),
        "3" => t!("事件日志", "警告"),
        "0" | "4" => t!("事件日志", "信息"),
        "5" => t!("事件日志", "详细"),
        _ => "",
    };
    let mut says = Vec::new();
    for part in e.kids.iter().filter(|k| k.name != "System") {
        part.leaves(&mut says);
    }
    let id = text("EventID");
    Some(vec![
        Datum::text(stamp(filetime(long(c, at + 16)?), 1_000_000)),
        Datum::text(level),
        Datum::text(on("Provider", "Name")),
        id.parse::<i64>()
            .map_or_else(|_| Datum::text(&*id), Datum::int),
        Datum::text(says.join("; ")),
        Datum::text(text("Channel")),
        Datum::text(text("Computer")),
        Datum::text(on("Security", "UserID")),
    ])
}

#[derive(Debug, Default)]
struct Node {
    name: String,
    attrs: Vec<(String, String)>,
    kids: Vec<Node>,
    text: String,
}

impl Node {
    fn down(&self, name: &str) -> Option<&Node> {
        self.kids.iter().find(|k| k.name == name)
    }

    fn on(&self, name: &str) -> Option<&str> {
        let own = self.attrs.iter().find(|a| a.0 == name)?;
        Some(&own.1)
    }

    fn words(&self) -> String {
        self.text.trim().to_owned()
    }

    /// 最里面的每一项：名字和值。
    fn leaves(&self, out: &mut Vec<String>) {
        for k in &self.kids {
            k.leaves(out);
        }
        let text = self.text.trim();
        if text.is_empty() {
            return;
        }
        match (self.on("Name"), &*self.name) {
            (Some(n), _) => out.push(format!("{n}: {text}")),
            (None, "Data" | "Binary") => out.push(text.to_owned()),
            (None, n) => out.push(format!("{n}: {text}")),
        }
    }
}

/// 填空用的值：什么类型、在块里从哪儿到哪儿。
type Blank = (u8, usize, usize);

struct Reader<'a> {
    c: &'a [u8],
    at: usize,
    end: usize,
}

impl Reader<'_> {
    fn byte(&mut self) -> Option<u8> {
        let b = *self.c.get(self.at).filter(|_| self.at < self.end)?;
        self.at += 1;
        Some(b)
    }

    fn half(&mut self) -> Option<u16> {
        let v = half(self.c, self.at)?;
        self.at += 2;
        Some(v)
    }

    fn word(&mut self) -> Option<u32> {
        let v = word(self.c, self.at)?;
        self.at += 4;
        Some(v)
    }

    /// 名字写在块里的哪儿；头一回用到的就写在这里。
    fn name(&mut self) -> Option<String> {
        let at = self.word()? as usize;
        let n = usize::from(half(self.c, at + 6)?);
        if at == self.at {
            self.at += 10 + 2 * n;
        }
        Some(wide(self.c.get(at + 8..at + 8 + 2 * n)?))
    }

    fn string(&mut self) -> Option<String> {
        let n = usize::from(self.half()?) * 2;
        let s = wide(self.c.get(self.at..self.at + n)?);
        self.at += n;
        Some(s)
    }

    /// 一段里的东西都放进 `out`，到这一层结束为止。
    fn fragment(&mut self, blanks: &[Blank], out: &mut Node, deep: usize) -> Option<()> {
        if deep > DEEPEST {
            return None;
        }
        loop {
            let sign = self.byte()?;
            match sign & 0x1F {
                0 | 4 => return Some(()),
                1 => {
                    let mut own = Node::default();
                    self.at += 6;
                    own.name = self.name()?;
                    if sign & 0x40 != 0 {
                        self.at += 4;
                    }
                    let done = self.element(blanks, &mut own, deep);
                    out.kids.push(own);
                    done?;
                }
                0xA => {
                    self.name()?;
                }
                0xB => {
                    self.string()?;
                }
                0xC => self.template(out, deep)?,
                0xF => self.at += 3,
                _ => {
                    self.at -= 1;
                    let mut s = String::new();
                    self.text(blanks, &mut s, Some(out), deep)?;
                    out.text.push_str(&s);
                }
            }
        }
    }

    fn element(&mut self, blanks: &[Blank], own: &mut Node, deep: usize) -> Option<()> {
        loop {
            match self.byte()? & 0x1F {
                6 => {
                    let name = self.name()?;
                    let mut v = String::new();
                    while matches!(self.c.get(self.at)? & 0x1F, 5 | 8 | 9 | 0xD | 0xE) {
                        self.text(blanks, &mut v, None, deep)?;
                    }
                    own.attrs.push((name, v));
                }
                2 => return self.fragment(blanks, own, deep + 1),
                3 => return Some(()),
                _ => return None,
            }
        }
    }

    /// 一截文字，或者一个空。空里填的可能是一整段。
    fn text(
        &mut self,
        blanks: &[Blank],
        s: &mut String,
        out: Option<&mut Node>,
        deep: usize,
    ) -> Option<()> {
        match self.byte()? & 0x1F {
            5 => {
                self.at += 1;
                s.push_str(&self.string()?);
            }
            7 => s.push_str(&self.string()?),
            8 => s.extend(char::from_u32(self.half()?.into())),
            9 => s.push_str(match &*self.name()? {
                "lt" => "<",
                "gt" => ">",
                "quot" => "\"",
                "apos" => "'",
                _ => "&",
            }),
            0xD | 0xE => {
                let which = usize::from(self.half()?);
                self.at += 1;
                let &(kind, from, to) = blanks.get(which)?;
                if kind == 0x21 {
                    let mut r = Reader {
                        c: self.c,
                        at: from,
                        end: to,
                    };
                    if let Some(out) = out {
                        r.fragment(&[], out, deep + 1);
                    }
                } else {
                    s.push_str(&value(kind, self.c.get(from..to)?));
                }
            }
            _ => return None,
        }
        Some(())
    }

    fn template(&mut self, out: &mut Node, deep: usize) -> Option<()> {
        self.at += 5;
        let own = self.word()? as usize;
        let long = word(self.c, own + 20)? as usize;
        if own == self.at {
            self.at += 24 + long;
        }
        let n = self.word()? as usize;
        let mut from = self.at + n * 4;
        let mut blanks = Vec::new();
        for i in 0..n {
            let size = usize::from(half(self.c, self.at + i * 4)?);
            blanks.push((*self.c.get(self.at + i * 4 + 2)?, from, from + size));
            from += size;
        }
        self.at = from;
        let mut r = Reader {
            c: self.c,
            at: own + 24,
            end: own + 24 + long,
        };
        r.fragment(&blanks, out, deep + 1)
    }
}

pub(super) fn wide(b: &[u8]) -> String {
    let units = b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c));
    let s: String = char::decode_utf16(units)
        .map(|c| c.unwrap_or('\u{FFFD}'))
        .collect();
    s.trim_end_matches('\0').to_owned()
}

fn hex(b: &[u8]) -> String {
    use std::fmt::Write as _;
    b.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02X}");
        s
    })
}

/// 账户的编号，写成 `S-1-5-18` 那样。
pub(super) fn sid(b: &[u8]) -> Option<String> {
    let top = (b.get(2..8)?.iter()).fold(0u64, |a, b| a << 8 | u64::from(*b));
    let mut s = format!("S-{}-{top}", b.first()?);
    for c in b.get(8..)?.as_chunks::<4>().0 {
        s.push_str(&format!("-{}", u32::from_le_bytes(*c)));
    }
    Some(s)
}

fn value(kind: u8, b: &[u8]) -> String {
    if kind & 0x80 != 0 {
        let kind = kind & 0x7F;
        let one = match kind {
            1 | 2 => {
                let all = match kind {
                    1 => wide(b),
                    _ => String::from_utf8_lossy(b).into_owned(),
                };
                let all: Vec<&str> = all.split('\0').filter(|s| !s.is_empty()).collect();
                return all.join(", ");
            }
            3 | 4 => 1,
            5 | 6 => 2,
            7 | 8 | 11 | 13 | 20 => 4,
            9 | 10 | 12 | 17 | 21 => 8,
            15 | 18 => 16,
            _ => return hex(b),
        };
        let all: Vec<String> = b.chunks_exact(one).map(|b| value(kind, b)).collect();
        return all.join(", ");
    }
    let number = || -> Option<String> {
        Some(match kind {
            0 => String::new(),
            1 => wide(b),
            2 => String::from_utf8_lossy(b).trim_end_matches('\0').to_owned(),
            3 => b.first()?.cast_signed().to_string(),
            4 => b.first()?.to_string(),
            5 => half(b, 0)?.cast_signed().to_string(),
            6 => half(b, 0)?.to_string(),
            7 => word(b, 0)?.cast_signed().to_string(),
            8 => word(b, 0)?.to_string(),
            9 => long(b, 0)?.cast_signed().to_string(),
            10 => long(b, 0)?.to_string(),
            11 => f32::from_bits(word(b, 0)?).to_string(),
            12 => f64::from_bits(long(b, 0)?).to_string(),
            13 => (word(b, 0)? != 0).to_string(),
            15 => {
                let (a, m, n) = (word(b, 0)?, half(b, 4)?, half(b, 6)?);
                let end = b.get(8..16)?;
                format!(
                    "{{{a:08X}-{m:04X}-{n:04X}-{}-{}}}",
                    hex(&end[..2]),
                    hex(&end[2..])
                )
            }
            16 | 21 if b.len() == 8 => format!("0x{:x}", long(b, 0)?),
            16 | 20 => format!("0x{:x}", word(b, 0)?),
            17 => format!("{}Z", timestamp_text(filetime(long(b, 0)?), 1_000_000)),
            18 => {
                let n = |i: usize| half(b, i * 2);
                let (y, m, d) = (n(0)?, n(1)?, n(3)?);
                format!(
                    "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}",
                    n(4)?,
                    n(5)?,
                    n(6)?
                )
            }
            19 => sid(b)?,
            _ => hex(b),
        })
    };
    number().unwrap_or_else(|| hex(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(s: &str) -> Vec<u8> {
        s.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    /// 一块：第一条里带着模板，第二条用同一个。
    fn chunk() -> Vec<u8> {
        let mut c = b"ElfChnk\0".to_vec();
        c.resize(0x200, 0);
        // 名字写在这里。
        fn name(c: &mut Vec<u8>, n: &str) {
            let at = c.len() as u32 + 4;
            c.extend(at.to_le_bytes());
            c.extend([0; 6]);
            c.extend((n.len() as u16).to_le_bytes());
            c.extend(w(n));
            c.extend([0; 2]);
        }
        fn open(c: &mut Vec<u8>, n: &str, more: bool) {
            c.push(if more { 0x41 } else { 1 });
            c.extend([0; 6]);
            name(c, n);
            if more {
                c.extend([0; 4]);
            }
        }
        let mut own = 0u32;
        for i in 0..2u8 {
            let start = c.len();
            c.extend(b"**\0\0");
            c.extend([0; 4]);
            c.extend((2 - u64::from(i)).to_le_bytes());
            c.extend((132_500_000_000_000_000u64 + 5_000_000).to_le_bytes());
            c.extend([0xF, 1, 1, 0, 0xC, 1, 0, 0, 0, 0]);
            if i == 0 {
                own = c.len() as u32 + 4;
            }
            c.extend(own.to_le_bytes());
            if i == 0 {
                let head = c.len();
                c.extend([0; 24]);
                c.extend([0xF, 1, 1, 0]);
                open(&mut c, "Event", false);
                c.push(2);
                open(&mut c, "System", false);
                c.push(2);
                open(&mut c, "Provider", true);
                c.push(6);
                name(&mut c, "Name");
                c.extend([5, 1, 4, 0]);
                c.extend(w("Test"));
                c.push(3);
                open(&mut c, "EventID", false);
                c.extend([2, 0xE, 0, 0, 6, 4]);
                open(&mut c, "Level", false);
                c.extend([2, 0xE, 1, 0, 4, 4, 4]);
                open(&mut c, "EventData", false);
                c.push(2);
                open(&mut c, "Data", true);
                c.push(6);
                name(&mut c, "Name");
                c.extend([5, 1, 3, 0]);
                c.extend(w("Who"));
                c.extend([2, 0xD, 2, 0, 1, 4]);
                open(&mut c, "Empty", false);
                c.extend([2, 0xE, 3, 0, 0, 4, 4, 4, 0]);
                let long = (c.len() - head - 24) as u32;
                c[head + 20..head + 24].copy_from_slice(&long.to_le_bytes());
            }
            let who = w(if i == 0 { "you" } else { "me" });
            c.extend(4u32.to_le_bytes());
            c.extend([2, 0, 6, 0, 1, 0, 4, 0, who.len() as u8, 0, 1, 0, 0, 0, 0, 0]);
            c.extend([7, 1, 2]);
            c.extend(who);
            c.push(0);
            let long = (c.len() + 4 - start) as u32;
            c.extend(long.to_le_bytes());
            c[start + 4..start + 8].copy_from_slice(&long.to_le_bytes());
        }
        c
    }

    #[test]
    fn events_from_templates() {
        let mut b = b"ElfFile\0".to_vec();
        b.resize(4096, 0);
        b[41] = 0x10;
        b.extend(chunk());
        b.resize(4096 + CHUNK, 0);
        let read = |b: &[u8]| {
            open(
                &Arc::new(Source::from_vec("a.evtx", b.to_vec())),
                "a".into(),
            )
        };
        let (_, list, said) = read(&b).unwrap();
        assert_eq!(said.len(), 1);
        let all = list[0].1.read(0, 9, 0..8, false);
        let all: Vec<Vec<&str>> = all
            .iter()
            .map(|r| r.iter().map(|d| &*d.text).collect())
            .collect();
        assert_eq!(all.len(), 2);
        assert!(all[0][0].ends_with(":20.5"), "{all:?}");
        assert_eq!(all[0][2..5], ["Test", "263", "Who: me"]);
        assert_eq!(all[1][4], "Who: you");
        for i in 0x1200..0x1500 {
            let mut b = b.clone();
            b[i] ^= 0x55;
            let (_, list, _) = read(&b).unwrap();
            list[0].1.read(0, 9, 0..8, false);
        }
    }

    #[test]
    fn values_as_text() {
        assert_eq!(value(0x81, &w("a\0b\0")), "a, b");
        assert_eq!(value(0x86, &[1, 0, 2, 0]), "1, 2");
        let sid = [1, 2, 0, 0, 0, 0, 0, 5, 32, 0, 0, 0, 32, 2, 0, 0];
        assert_eq!(value(19, &sid), "S-1-5-32-544");
        assert_eq!(value(21, &[255, 0, 0, 0, 0, 0, 0, 0]), "0xff");
        assert_eq!(value(7, &[1]), "01");
    }

    /// 本机的日志，自己导出来放在这里才测。
    #[test]
    #[ignore = "要有样本"]
    fn a_real_log() {
        let path = std::env::var("EVTX").unwrap();
        let s = Arc::new(Source::from_vec("a.evtx", std::fs::read(path).unwrap()));
        let (what, list, said) = open(&s, "a".into()).unwrap();
        let n = list[0].1.count();
        let all = list[0].1.read(0, n as usize, 0..8, false);
        let full = |c: usize| all.iter().filter(|r| !r[c].text.is_empty()).count();
        println!("{what} {said:?} {:?}", [0, 1, 2, 3, 4, 5, 6, 7].map(full));
        let bad = all
            .iter()
            .filter(|r| r[0].kind == super::super::Kind::Faint);
        println!("bad {}", bad.count());
    }
}
