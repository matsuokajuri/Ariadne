//! Windows XP 和更早的事件日志（`.evt`）：一条事件一段，长度写在头尾；写满了从头接着写。

use std::ops::Range;
use std::sync::Arc;

use ariadne_lang::t;
use specular_core::Source;

use super::events::{half, sid, wide, word};
use super::traces::stamp;
use super::{Datum, Made, Records, extent};

const MARK: &[u8; 4] = b"LfLe";
/// 文件头有多长，也是第一条最早能在的地方。
const HEAD: usize = 48;
/// 一条里最少的字节数。
const LEAST: usize = 56;

pub fn is_log(b: &[u8]) -> bool {
    word(b, 0) == Some(48) && b.get(4..8) == Some(MARK)
}

struct Log {
    source: Arc<Source>,
    heads: Vec<String>,
    /// 每条从哪儿起。
    all: Vec<usize>,
}

/// 从 `at` 起的 `n` 个字节；到了文件末尾就从头接上。
fn ring(b: &[u8], at: usize, n: usize) -> Option<Vec<u8>> {
    let first = b.get(at..b.len().min(at.checked_add(n)?))?;
    let mut own = first.to_vec();
    if own.len() < n {
        own.extend(b.get(HEAD..HEAD + n - own.len())?);
    }
    Some(own)
}

pub fn open(source: &Arc<Source>, stem: String) -> Made {
    let b = source.bytes();
    // 头里写的开头和结尾常常没来得及更新，所以逐个找记号；每条都从四的倍数开始。
    let mut all: Vec<(u32, usize)> = memchr::memmem::find_iter(b, MARK)
        .filter_map(|m| {
            let at = m.checked_sub(4).filter(|at| *at >= HEAD)?;
            let n = word(b, at)? as usize;
            let good = at % 4 == 0 && (LEAST..=0x1_0000).contains(&n);
            good.then_some((word(b, at + 8)?, at))
        })
        .collect();
    all.sort_unstable();
    // 日志叫什么，文件里没有写。
    let mut heads = super::events::heads();
    heads.remove(5);
    let own = Log {
        source: Arc::clone(source),
        heads,
        all: all.into_iter().map(|a| a.1).collect(),
    };
    let what = extent("EVT", own.all.len(), own.heads.len());
    let said = vec![t!("仅显示事件记录的数据，不含系统提供的说明文字").to_owned()];
    Ok((what, vec![(stem, Box::new(own) as Box<dyn Records>)], said))
}

fn event(b: &[u8], at: usize) -> Option<Vec<Datum>> {
    let own = ring(b, at, word(b, at)? as usize)?;
    let c = &own[..];
    let level = match half(c, 24)? {
        1 => t!("事件日志", "错误"),
        2 => t!("事件日志", "警告"),
        0 | 4 => t!("事件日志", "信息"),
        8 => t!("事件日志", "审核成功"),
        16 => t!("事件日志", "审核失败"),
        _ => "",
    };
    // 一个接一个、以零结尾的字。
    let words = |from: usize, n: usize| {
        let mut at = from;
        let mut all = Vec::new();
        for _ in 0..n {
            let from = at;
            while half(c, at).is_some_and(|v| v != 0) {
                at += 2;
            }
            all.push(wide(c.get(from..at).unwrap_or_default()));
            at += 2;
        }
        all
    };
    let mut names = words(LEAST, 2).into_iter();
    let says = words(word(c, 36)? as usize, usize::from(half(c, 26)?).min(256));
    let (long, from) = (word(c, 40)? as usize, word(c, 44)? as usize);
    let user = c
        .get(from..from.saturating_add(long))
        .filter(|b| b.len() >= 8)
        .and_then(sid);
    let when = i64::from(word(c, 12)?) * 1_000_000;
    Some(vec![
        Datum::text(stamp(when, 1_000_000)),
        Datum::text(level),
        Datum::text(names.next().unwrap_or_default()),
        // 高一半是记号，事件查看器里只看低一半。
        Datum::int(i64::from(word(c, 20)? & 0xFFFF)),
        Datum::text(says.join("; ")),
        Datum::text(names.next().unwrap_or_default()),
        Datum::text(user.unwrap_or_default()),
    ])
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
        let b = self.source.bytes();
        let one = |at: &usize| {
            let row = event(b, *at).unwrap_or_else(|| vec![Datum::faint(t!("文件不完整或已损坏"))]);
            let cell = |i| row.get(i).cloned().unwrap_or_default();
            cols.clone().map(cell).collect()
        };
        self.all.iter().skip(from).take(n).map(one).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(s: &str) -> Vec<u8> {
        s.encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect()
    }

    fn record(n: u32, kind: u16, says: &[&str]) -> Vec<u8> {
        let mut tail = [w("EventLog"), w("PC-1")].concat();
        let sid = [1u8, 1, 0, 0, 0, 0, 0, 5, 18, 0, 0, 0];
        tail.resize(tail.len().next_multiple_of(4), 0);
        let who = LEAST + tail.len();
        tail.extend(sid);
        let from = LEAST + tail.len();
        for s in says {
            tail.extend(w(s));
        }
        let data = LEAST + tail.len();
        tail.resize(tail.len().next_multiple_of(4), 0);
        let long = (LEAST + tail.len() + 4) as u32;
        let mut b = [long.to_le_bytes(), *MARK].concat();
        for v in [n, 1_100_000_000, 1_100_000_000, 0x8000_1771] {
            b.extend(v.to_le_bytes());
        }
        for v in [kind, says.len() as u16, 0, 0] {
            b.extend(v.to_le_bytes());
        }
        for v in [0, from as u32, 12, who as u32, 0, data as u32] {
            b.extend(v.to_le_bytes());
        }
        b.extend(tail);
        b.extend(long.to_le_bytes());
        b
    }

    #[test]
    fn records_that_go_round() {
        let mut head = [48u32.to_le_bytes(), *MARK].concat();
        head.resize(44, 0);
        head.extend(48u32.to_le_bytes());
        // 第三条写到末尾放不下，剩下的在开头。
        let (one, two, three) = (
            record(1, 4, &["6.00", "x"]),
            record(2, 1, &[]),
            record(3, 8, &["\u{4F60}\u{597D}", "last"]),
        );
        let cut = 60;
        let mut b = head;
        b.extend(&three[cut..]);
        b.extend(one);
        b.extend(two);
        b.extend(&three[..cut]);
        assert!(is_log(&b));
        let (what, sheets, _) = open(
            &Arc::new(Source::from_vec("a.evt", b.clone())),
            "a".to_owned(),
        )
        .unwrap();
        assert!(what.contains("3 行"), "{what}");
        let rows = sheets[0].1.read(0, 9, 0..7, true);
        let of = |r: usize, c: usize| rows[r][c].text.to_string();
        assert_eq!((of(0, 3), of(0, 4)), ("6001".into(), "6.00; x".into()));
        assert_eq!((of(0, 2), of(0, 5)), ("EventLog".into(), "PC-1".into()));
        assert_eq!((of(1, 1), of(1, 6)), ("错误".into(), "S-1-5-18".into()));
        assert_eq!(of(2, 4), "\u{4F60}\u{597D}; last");
        // 坏了的不会出错。
        for i in 48..b.len() {
            let mut b = b.clone();
            b[i] = 0xFF;
            let (_, s, _) = open(&Arc::new(Source::from_vec("a.evt", b)), String::new()).unwrap();
            s[0].1.read(0, 9, 0..7, true);
        }
    }
}
