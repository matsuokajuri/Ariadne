//! SAS 的数据：`.sas7bdat`，和给别的机器搬运用的 `.xpt`（第 5、8 版）。
//!
//! `.sas7bdat` 没有公开的说明，照大家琢磨出来的写。文件分成一页页，前几页（有时还有后面的）
//! 写着有哪些列，数据一行行放在后面的页里，或者一行行压缩了当作一条条说明放着。

use std::ops::Range;
use std::sync::Arc;

use specular_core::Source;
use specular_decode::DecodeError;

use super::coded::Charset;
use super::study::{self, Cut, Rows, Show, Since, Stored, Upto, Variable, number_kind, text_kind};
use super::{Made, extent};

const MAGIC: &[u8] = b"\0\0\0\0\0\0\0\0\0\0\0\0\xC2\xEA\x81\x60\xB3\x14\x11\xCF\xBD\x92\x08\0\x09\xC7\x31\x8C\x18\x1F\x10\x11";

pub fn is_table(b: &[u8]) -> bool {
    b.starts_with(MAGIC)
}

fn bad(what: &str) -> DecodeError {
    DecodeError::Malformed(format!("SAS {what}"))
}

/// SAS 的格式写成什么样子。
fn show(name: &str, places: u8) -> Show {
    let n = name.trim_start_matches('$').to_ascii_uppercase();
    let since = |per, upto| Show::Date(Since::new((1960, 1, 1), per), upto);
    let day = |upto| since(1.0, upto);
    let has = |all: &[&str]| all.iter().any(|w| n.starts_with(w));
    if has(&[
        "DATETIME", "DATEAMPM", "MDYAMPM", "E8601DT", "E8601DZ", "B8601DT", "NLDATM", "IS8601DT",
    ]) {
        return since(86_400.0, Upto::Second);
    }
    if has(&["DTDATE", "E8601DN", "B8601DN", "DTWKDATX"]) {
        return since(86_400.0, Upto::Day);
    }
    if has(&["DTMONYY", "DTYEAR"]) {
        return since(86_400.0, Upto::Month);
    }
    if has(&["MONYY", "YYMON", "MMYY", "NLDATEYM"])
        || n.starts_with("YYMM") && !n.starts_with("YYMMDD")
    {
        return day(Upto::Month);
    }
    if has(&["YYQ"]) {
        return day(Upto::Quarter);
    }
    if has(&[
        "DATE", "MMDDYY", "DDMMYY", "YYMMDD", "E8601DA", "B8601DA", "WEEKDATE", "WEEKDATX",
        "WORDDATE", "WORDDATX", "JULIAN", "NLDATE", "MINGUO", "NENGO", "EURDF", "IS8601DA",
    ]) {
        return day(Upto::Day);
    }
    if has(&[
        "TIME", "HHMM", "MMSS", "TOD", "E8601TM", "B8601TM", "NLTIM", "HOUR", "IS8601TM",
    ]) {
        return Show::Time(1.0);
    }
    match n.as_str() {
        "COMMA" => Show::Comma(places),
        "COMMAX" => Show::Dot(places),
        "DOLLAR" => Show::Money(places),
        "PERCENT" | "PERCENTN" => Show::Percent(places, true),
        "" | "F" | "Z" | "NUMX" if places > 0 => Show::Fixed(places),
        _ => Show::Plain,
    }
}

fn form(name: &str, wide: u32, places: u32) -> String {
    match (name.is_empty() && wide == 0, wide, places) {
        (true, ..) => String::new(),
        (_, 0, _) => format!("{name}."),
        (_, w, 0) => format!("{name}{w}."),
        (_, w, d) => format!("{name}{w}.{d}"),
    }
}

/// 一列在一行的哪儿。
#[derive(Clone, Copy, Default)]
struct Place {
    at: usize,
    len: usize,
    text: bool,
}

// ---- sas7bdat ----

/// 一条说明在页里的哪儿。
struct Entry {
    at: usize,
    len: usize,
    packing: u8,
}

/// 一页里的数据怎么放着。
#[derive(Clone, Copy)]
enum Lay {
    /// 一行接一行，从页里的哪儿起；后面可能记着哪些已经删掉。
    Even(usize, Option<usize>),
    /// 一条说明一行。
    Entries,
}

struct Page {
    /// 这一页之前有多少行。
    before: u64,
    /// 文件里从哪儿起。
    at: usize,
    count: u64,
    lay: Lay,
}

#[derive(Clone, Copy, PartialEq)]
enum Packing {
    None,
    Rle,
    Rdc,
}

/// 文件头里的，读每一页都用得上。
#[derive(Clone, Copy)]
struct Frame {
    big: bool,
    wide: bool,
    page: usize,
}

impl Frame {
    /// 地址写几个字节。
    fn word(self) -> usize {
        if self.wide { 8 } else { 4 }
    }
    /// 每页开头那一段多长。
    fn lead(self) -> usize {
        if self.wide { 32 } else { 16 }
    }
    fn step(self) -> usize {
        self.word() * 3
    }
    fn int(self, c: &mut Cut) -> Option<usize> {
        if self.wide {
            usize::try_from(c.u64()?).ok()
        } else {
            Some(c.u32()? as usize)
        }
    }
    /// 一页的类型、有几块、有几条说明。
    fn head(self, page: &[u8]) -> Option<(u16, usize, usize)> {
        let mut c = Cut::new(page, self.lead(), self.big);
        Some((c.u16()?, usize::from(c.u16()?), usize::from(c.u16()?)))
    }
    fn entry(self, page: &[u8], i: usize) -> Option<Entry> {
        let at = self.lead() + 8 + i * self.step();
        let mut c = Cut::new(page, at, self.big);
        let e = Entry {
            at: self.int(&mut c)?,
            len: self.int(&mut c)?,
            packing: c.u8()?,
        };
        let ok = e.at.checked_add(e.len).is_some_and(|end| end <= page.len());
        ok.then_some(e)
    }
    /// 说明的头四个字节写着它是哪一种。
    fn sign(self, body: &[u8]) -> Option<u32> {
        let at = if self.wide && self.big { 4 } else { 0 };
        Cut::new(body, at, self.big).u32()
    }
}

/// 说明里提到的字：第几段字、从哪儿起、多长。
#[derive(Clone, Copy, Default)]
struct Word(u16, u16, u16);

#[derive(Default)]
struct Told {
    row: usize,
    rows: u64,
    mixed: u64,
    columns: usize,
    texts: Vec<Vec<u8>>,
    names: Vec<Word>,
    places: Vec<Place>,
    /// 格式名、说明、宽、小数位。
    forms: Vec<(Word, Word, u16, u16)>,
}

const ROW_SIZE: u32 = 0xF7F7_F7F7;
const COLUMN_SIZE: u32 = 0xF6F6_F6F6;
const COLUMN_TEXT: u32 = 0xFFFF_FFFD;
const COLUMN_NAME: u32 = 0xFFFF_FFFF;
const COLUMN_PLACE: u32 = 0xFFFF_FFFC;
const COLUMN_FORM: u32 = 0xFFFF_FBFE;
const COUNTS: u32 = 0xFFFF_FC00;
const COLUMN_LIST: u32 = 0xFFFF_FFFE;

impl Told {
    /// 读一条说明；返回是不是认得的。
    fn read(&mut self, f: Frame, body: &[u8]) -> Option<bool> {
        let w = f.word();
        let at = |i: usize| Cut::new(body, i, f.big);
        let word = |i: usize| {
            let mut c = at(i);
            Some(Word(c.u16()?, c.u16()?, c.u16()?))
        };
        match f.sign(body)? {
            ROW_SIZE => {
                self.row = f.int(&mut at(5 * w))?;
                self.rows = f.int(&mut at(6 * w))? as u64;
                self.mixed = f.int(&mut at(15 * w))? as u64;
            }
            COLUMN_SIZE => self.columns = f.int(&mut at(w))?,
            COLUMN_TEXT => self.texts.push(body.get(w..)?.to_vec()),
            COLUMN_NAME => {
                for i in 0..body.len().saturating_sub(2 * w + 12) / 8 {
                    self.names.push(word(w + 8 * (i + 1))?);
                }
            }
            COLUMN_PLACE => {
                for i in 0..body.len().saturating_sub(2 * w + 12) / (w + 8) {
                    let mut c = at(w + 8 + i * (w + 8));
                    let from = f.int(&mut c)?;
                    let len = c.u32()? as usize;
                    c.take(2)?;
                    let text = c.u8()? == 2;
                    self.places.push(Place {
                        at: from,
                        len,
                        text,
                    });
                }
            }
            COLUMN_FORM => {
                let mut c = at(if f.wide { 24 } else { 12 });
                let (wide, places) = (c.u16()?, c.u16()?);
                self.forms
                    .push((word(22 + 3 * w)?, word(28 + 3 * w)?, wide, places));
            }
            COUNTS | COLUMN_LIST => {}
            _ => return Some(false),
        }
        Some(true)
    }

    fn word(&self, w: Word) -> &[u8] {
        let from = usize::from(w.1);
        let text = self.texts.get(usize::from(w.0));
        text.and_then(|t| t.get(from..from + usize::from(w.2)))
            .unwrap_or_default()
            .trim_ascii()
    }
}

struct Sas {
    source: Arc<Source>,
    frame: Frame,
    packing: Packing,
    row: usize,
    pages: Vec<Page>,
    count: u64,
    places: Vec<Place>,
    charset: Charset,
}

/// 编码的编号：SAS 自己的一套。
fn charset(n: u8) -> (&'static str, i32) {
    match n {
        20 | 28 => ("utf-8", 0),
        29 | 40 => ("", 1252),
        30 => ("iso-8859-2", 0),
        31 => ("iso-8859-3", 0),
        32 => ("iso-8859-4", 0),
        33 => ("iso-8859-5", 0),
        34 => ("iso-8859-6", 0),
        35 => ("iso-8859-7", 0),
        36 => ("iso-8859-8", 0),
        37 => ("iso-8859-9", 0),
        38 => ("iso-8859-10", 0),
        39 | 51 => ("", 874),
        41 => ("", 437),
        42 => ("", 850),
        43 => ("", 852),
        44 => ("", 857),
        45 => ("", 858),
        46 => ("", 862),
        47 => ("", 864),
        48 => ("", 865),
        49 => ("", 866),
        50 => ("", 869),
        55 => ("", 720),
        56 => ("", 737),
        57 => ("", 775),
        58 => ("", 860),
        59 => ("", 863),
        n @ 60..=68 => ("", 1250 + i32::from(n) - 60),
        118 => ("", 950),
        123 => ("big5", 0),
        125 | 126 => ("gbk", 0),
        134 => ("euc-jp", 0),
        136 | 138 => ("shift_jis", 0),
        140 | 141 => ("euc-kr", 0),
        205 => ("gb18030", 0),
        _ => ("", 0),
    }
}

/// 一页是数据、说明还是两样都有。
fn holds(kind: u16) -> (bool, bool) {
    match kind {
        // 压缩用的索引页。
        k if k & 0xF000 == 0x9000 => (false, false),
        k => match k & 0x0F00 {
            0x0000 | 0x0400 => (true, false),
            0x0100 => (false, true),
            0x0200 => (true, true),
            _ => (false, false),
        },
    }
}

/// 页上标着有删掉的行。
const DELETED: u16 = 0x80;

pub fn open(source: &Arc<Source>, stem: String) -> Made {
    let b = source.bytes();
    let made = (|| {
        let wide = *b.get(32)? == b'3';
        let shift = if wide { 4 } else { 0 };
        let big = *b.get(37)? == 0;
        let mut c = Cut::new(b, 196 + shift, big);
        let (lead, page) = (c.u32()? as usize, c.u32()? as usize);
        let frame = Frame { big, wide, page };
        (page >= 256 && lead <= b.len()).then_some((frame, lead, *b.get(70)?))
    })();
    let (frame, lead, code) = made.ok_or_else(|| bad("header"))?;
    let page = |i: usize| b.get(lead + i * frame.page..lead + (i + 1) * frame.page);
    let mut told = Told::default();
    // 数据页要等知道一行多长才数得清，先记着。
    let mut kept = Vec::new();
    let mut packing = Packing::None;
    for i in 0.. {
        let Some(p) = page(i) else { break };
        let Some((kind, blocks, entries)) = frame.head(p) else {
            continue;
        };
        let (says, data) = holds(kind);
        let mut own = 0;
        if says {
            for e in (0..entries).filter_map(|n| frame.entry(p, n)) {
                if e.len == 0 || e.packing == 1 {
                    continue;
                }
                let body = &p[e.at..e.at + e.len];
                let known = e.packing == 0 && told.read(frame, body) == Some(true);
                if !known && matches!(e.packing, 0 | 4) {
                    own += 1;
                } else if packing == Packing::None && told.texts.len() == 1 {
                    let has = |w: &[u8]| memchr::memmem::find(&told.texts[0], w).is_some();
                    if has(b"SASYZCRL") {
                        packing = Packing::Rle;
                    } else if has(b"SASYZCR2") {
                        packing = Packing::Rdc;
                    }
                }
            }
        }
        kept.push((i, kind, blocks, entries, own, data));
    }
    let row = told.row;
    if row == 0 || told.places.is_empty() {
        return Err(bad("column list"));
    }
    let mut pages = Vec::new();
    let mut count = 0u64;
    let mut gone = 0u64;
    let mut seen = 0u64;
    for (i, kind, blocks, entries, own, data) in kept {
        let at = lead + i * frame.page;
        if packing != Packing::None && own > 0 {
            pages.push(Page {
                before: count,
                at,
                count: own,
                lay: Lay::Entries,
            });
            count += own;
            seen += own;
        }
        if !data {
            continue;
        }
        let p = &b[at..at + frame.page];
        let entries = if holds(kind).0 { entries } else { 0 };
        let mut from = frame.lead() + 8 + entries * frame.step();
        let blank = |c: u8| {
            p.get(from..from + 4)
                .is_some_and(|b| b.iter().all(|v| *v == c))
        };
        if from % 8 == 4 && (entries > 0 || frame.wide) && (blank(0) || blank(b' ')) {
            from += 4;
        }
        let fits = (frame.page - from.min(frame.page)) / row;
        let mut n = blocks.saturating_sub(entries).min(fits) as u64;
        if entries > 0 {
            n = n.max(told.mixed.min(fits as u64)).min(fits as u64);
        }
        n = n.min(told.rows.saturating_sub(seen));
        seen += n;
        let mut map = None;
        if kind & DELETED != 0 {
            // 删掉的行在页尾一位一位记着。
            let base = frame.lead() + 8;
            let turn = (base + entries * frame.step()) % 8;
            let to = Cut::new(p, if frame.wide { 24 } else { 12 }, frame.big).u32();
            let to = base + turn + to.unwrap_or(0) as usize + entries * frame.step();
            let to = to + n as usize * row;
            if to + (n as usize).div_ceil(8) <= p.len() {
                map = Some(to);
            }
        }
        let lost = map.map_or(0, |m| (0..n as usize).filter(|i| dead(p, m, *i)).count()) as u64;
        gone += lost;
        pages.push(Page {
            before: count,
            at,
            count: n - lost,
            lay: Lay::Even(from, map),
        });
        count += n - lost;
    }
    let (name, code) = charset(code);
    let sample = || told.texts.concat();
    let charset = Charset::find(source, name, code, sample);
    let say = |w: Word| charset.text(told.word(w));
    let mut columns = Vec::new();
    for (i, p) in told.places.iter().enumerate() {
        let (f, l, wide, places) = told.forms.get(i).copied().unwrap_or_default();
        let name = say(f);
        columns.push(Variable {
            name: told.names.get(i).map_or_else(String::new, |w| say(*w)),
            label: say(l),
            kind: if p.text {
                text_kind(p.len)
            } else {
                number_kind()
            },
            form: form(&name, u32::from(wide), u32::from(places)),
            show: if p.text {
                Show::Plain
            } else {
                show(&name, places.min(30) as u8)
            },
            ..Variable::default()
        });
    }
    let mut what = vec![extent("SAS", count, columns.len())];
    if gone > 0 {
        what.push(tf!("另有 {n} 行已标为删除", n = gone));
    }
    let torn = (seen < told.rows).then(|| crate::ended().to_owned());
    let sas = Sas {
        source: Arc::clone(source),
        frame,
        packing,
        row,
        pages,
        count,
        places: told.places,
        charset,
    };
    Ok((
        ariadne_lang::clauses(&what),
        study::sheets(stem, Arc::new(sas), columns),
        torn.into_iter().collect(),
    ))
}

fn dead(page: &[u8], map: usize, i: usize) -> bool {
    page.get(map + i / 8)
        .is_some_and(|b| b << (i % 8) & 0x80 != 0)
}

impl Sas {
    fn page(&self, p: &Page) -> &[u8] {
        &self.source.bytes()[p.at..p.at + self.frame.page]
    }

    /// 这一页里从第 `from` 行起的几行。
    fn each(&self, p: &Page, from: u64, n: usize, mut f: impl FnMut(&[u8])) {
        let page = self.page(p);
        match p.lay {
            Lay::Even(at, map) => {
                let all = (0..).map(|i| (i, at + i * self.row));
                let all = all.take_while(|(_, a)| a + self.row <= page.len());
                let live = all.filter(|(i, _)| map.is_none_or(|m| !dead(page, m, *i)));
                for (_, a) in live.skip(from as usize).take(n) {
                    f(&page[a..a + self.row]);
                }
            }
            Lay::Entries => {
                let n_entries = self.frame.head(page).map_or(0, |h| h.2);
                let all = (0..n_entries).filter_map(|i| self.frame.entry(page, i));
                let own = all.filter(|e| {
                    let body = &page[e.at..e.at + e.len];
                    e.len > 0
                        && matches!(e.packing, 0 | 4)
                        && !(e.packing == 0 && Told::default().read(self.frame, body) == Some(true))
                });
                let mut row = Vec::new();
                for e in own.skip(from as usize).take(n) {
                    let body = &page[e.at..e.at + e.len];
                    if e.len >= self.row {
                        f(&body[..self.row]);
                        continue;
                    }
                    row.clear();
                    match self.packing {
                        Packing::Rle => unrle(body, &mut row, self.row),
                        Packing::Rdc => unrdc(body, &mut row, self.row),
                        Packing::None => row.extend_from_slice(body),
                    }
                    row.resize(self.row, 0);
                    f(&row);
                }
            }
        }
    }

    fn value(&self, row: &[u8], p: Place) -> Stored {
        let Some(b) = row.get(p.at..p.at + p.len) else {
            return Stored::Gone('.');
        };
        if p.text {
            return Stored::Text(self.charset.text(b.trim_ascii_end()));
        }
        // 短的数字省掉了低位。
        let mut v = [0u8; 8];
        for (i, c) in b.iter().take(8).enumerate() {
            let at = if self.frame.big {
                i
            } else {
                b.len().min(8) - 1 - i
            };
            v[at] = *c;
        }
        let n = u64::from_be_bytes(v);
        let f = f64::from_bits(n);
        if !f.is_nan() {
            return Stored::Number(f);
        }
        Stored::Gone(match !(n >> 40) as u8 {
            0 => '_',
            k @ 2..=27 => (b'A' + k - 2) as char,
            _ => '.',
        })
    }
}

impl Rows for Sas {
    fn count(&self) -> u64 {
        self.count
    }

    fn read(&self, from: u64, n: usize, cols: Range<usize>) -> Vec<Vec<Stored>> {
        let mut out = Vec::new();
        let first = self.pages.partition_point(|p| p.before + p.count <= from);
        for p in &self.pages[first..] {
            let left = n - out.len();
            if left == 0 {
                break;
            }
            let skip = from.saturating_sub(p.before);
            let left = left.min((p.count - skip) as usize);
            self.each(p, skip, left, |row| {
                let v = self.places[cols.clone()].iter();
                out.push(v.map(|p| self.value(row, *p)).collect());
            });
        }
        out
    }
}

/// 重复的字节合成一个。
fn unrle(b: &[u8], out: &mut Vec<u8>, most: usize) {
    let mut c = Cut::new(b, 0, false);
    while let Some(head) = c.u8() {
        if out.len() >= most {
            return;
        }
        let low = usize::from(head & 15);
        let (copy, n, fill) = match head >> 4 {
            k @ (0 | 1 | 4..=7) => {
                let Some(next) = c.u8() else { return };
                let n = low * 256 + usize::from(next);
                match k {
                    0 => (true, n + 64, 0),
                    1 => (true, n + 64 + 4096, 0),
                    4 => {
                        let Some(v) = c.u8() else { return };
                        (false, n + 18, v)
                    }
                    5 => (false, n + 17, b'@'),
                    6 => (false, n + 17, b' '),
                    _ => (false, n + 17, 0),
                }
            }
            2 => (true, low + 96, 0),
            8 => (true, low + 1, 0),
            9 => (true, low + 17, 0),
            10 => (true, low + 33, 0),
            11 => (true, low + 49, 0),
            12 => {
                let Some(v) = c.u8() else { return };
                (false, low + 3, v)
            }
            13 => (false, low + 2, b'@'),
            14 => (false, low + 2, b' '),
            15 => (false, low + 2, 0),
            _ => return,
        };
        let n = n.min(most - out.len());
        if copy {
            let n = n.min(b.len() - c.at);
            out.extend_from_slice(c.take(n).unwrap_or_default());
        } else {
            out.resize(out.len() + n, fill);
        }
    }
}

/// 另一种压缩：也照抄前面出现过的一段。
fn unrdc(b: &[u8], out: &mut Vec<u8>, most: usize) {
    let mut c = Cut::new(b, 0, true);
    let (mut bits, mut left) = (0u16, 0);
    let mut step = || -> Option<()> {
        if left == 0 {
            bits = c.u16()?;
            left = 16;
        }
        let packed = bits & 0x8000 != 0;
        bits <<= 1;
        left -= 1;
        let head = c.u8()?;
        if !packed {
            out.push(head);
            return Some(());
        }
        let low = usize::from(head & 15);
        let (back, n) = match head >> 4 {
            0 => {
                let v = c.u8()?;
                out.resize(out.len() + low + 3, v);
                return Some(());
            }
            1 => {
                let n = low + (usize::from(c.u8()?) << 4) + 19;
                let v = c.u8()?;
                out.resize(out.len() + n, v);
                return Some(());
            }
            2 => {
                let back = low + 3 + (usize::from(c.u8()?) << 4);
                (back, usize::from(c.u8()?) + 16)
            }
            n => (low + 3 + (usize::from(c.u8()?) << 4), usize::from(n)),
        };
        let from = out.len().checked_sub(back)?;
        for i in from..from + n {
            out.push(out[i]);
        }
        Some(())
    };
    while step().is_some() {}
    out.truncate(most);
}

// ---- 搬运用的 ----

pub fn is_transport(b: &[u8]) -> bool {
    b.starts_with(b"HEADER RECORD*******LIB")
}

/// 文件里的一张表。
struct Xpt {
    source: Arc<Source>,
    start: usize,
    row: usize,
    count: u64,
    places: Vec<Place>,
    charset: Charset,
}

/// IBM 大型机的小数：十六进制的指数。
fn ibm(b: &[u8]) -> Stored {
    let mut v = [0u8; 8];
    v[..b.len().min(8)].copy_from_slice(&b[..b.len().min(8)]);
    let rest = u64::from_be_bytes(v) & 0x00FF_FFFF_FFFF_FFFF;
    if rest == 0 {
        return match v[0] {
            c @ (b'.' | b'_' | b'A'..=b'Z') => Stored::Gone(c as char),
            _ => Stored::Number(0.0),
        };
    }
    let power = i32::from(v[0] & 0x7F) - 64;
    let f = rest as f64 * 2f64.powi(power * 4 - 56);
    Stored::Number(if v[0] & 0x80 != 0 { -f } else { f })
}

impl Rows for Xpt {
    fn count(&self) -> u64 {
        self.count
    }

    fn read(&self, from: u64, n: usize, cols: Range<usize>) -> Vec<Vec<Stored>> {
        let b = self.source.bytes();
        let to = self.count.min(from.saturating_add(n as u64));
        (from..to)
            .map_while(|i| {
                let at = self.start + i as usize * self.row;
                let row = b.get(at..at + self.row)?;
                let f = self.places[cols.clone()].iter();
                let one = |p: &Place| match row.get(p.at..p.at + p.len) {
                    Some(v) if p.text => Stored::Text(self.charset.text(v.trim_ascii_end())),
                    Some(v) => ibm(v),
                    None => Stored::Gone('.'),
                };
                Some(f.map(one).collect())
            })
            .collect()
    }
}

const RECORD: usize = 80;

pub fn open_transport(source: &Arc<Source>) -> Made {
    let b = source.bytes();
    let mark = |at: usize, name: &[u8]| {
        b.get(at..)
            .is_some_and(|b| b.starts_with(b"HEADER RECORD*******") && b[20..].starts_with(name))
    };
    let charset = Charset::find(source, "", 0, || b[..b.len().min(1 << 17)].to_vec());
    let next = |from: usize| {
        let mut at = from;
        while at + RECORD <= b.len() {
            if mark(at, b"MEMB") {
                return Some(at);
            }
            at += RECORD;
        }
        None
    };
    let mut sheets: study::Sheets = Vec::new();
    let mut what = Vec::new();
    let mut at = next(0);
    while let Some(from) = at {
        at = next(from + RECORD);
        let end = at.unwrap_or(b.len());
        let Some((name, label, xpt, columns)) = member(source, from, end, charset) else {
            if sheets.is_empty() {
                return Err(bad("transport file"));
            }
            break;
        };
        let size = extent("SAS", xpt.count, columns.len());
        what = vec![size, label];
        let named = |n: String| {
            if sheets.is_empty() {
                n
            } else {
                format!("{name} - {n}")
            }
        };
        let list = study::sheets(name.clone(), Arc::new(xpt), columns);
        let list: Vec<_> = (list.into_iter().enumerate())
            .map(|(i, (n, r))| (if i == 0 { n } else { named(n) }, r))
            .collect();
        sheets.extend(list);
    }
    if sheets.is_empty() {
        return Err(bad("transport file"));
    }
    let what: Vec<String> = what.into_iter().filter(|s| !s.is_empty()).collect();
    Ok((ariadne_lang::clauses(&what), sheets, Vec::new()))
}

fn member(
    source: &Arc<Source>,
    from: usize,
    end: usize,
    charset: Charset,
) -> Option<(String, String, Xpt, Vec<Variable>)> {
    let b = source.bytes().get(..end)?;
    let line = |at: usize| b.get(at..at + RECORD);
    let digits = |b: &[u8]| std::str::from_utf8(b).ok()?.trim().parse::<usize>().ok();
    let head = line(from)?;
    // 第 8 版的名字更长。
    let long = head[20..].starts_with(b"MEMBV8") || head[20..].starts_with(b"MEMBV9");
    let size = digits(&head[74..78])
        .filter(|n| (136..=140).contains(n))
        .unwrap_or(140);
    let first = line(from + 2 * RECORD)?;
    let second = line(from + 3 * RECORD)?;
    let name = charset.text(first[8..if long { 40 } else { 16 }].trim_ascii());
    let label = charset.text(second[32..72].trim_ascii());
    let names = line(from + 4 * RECORD)?;
    let vars =
        digits(&names[if long { 48..58 } else { 54..58 }]).or_else(|| digits(&names[54..58]))?;
    let mut c = Cut::new(b, from + 5 * RECORD, true);
    let (mut columns, mut places) = (Vec::new(), Vec::new());
    for _ in 0..vars {
        let one = c.take(size)?;
        let mut v = Cut::new(one, 0, true);
        let text = v.u16()? == 2;
        v.u16()?;
        let len = usize::from(v.u16()?);
        v.u16()?;
        let short = v.take(8)?.trim_ascii();
        let label = v.take(40)?.trim_ascii();
        let form_name = charset.text(v.take(8)?.trim_ascii());
        let (wide, digits) = (v.u16()?, v.u16()?);
        v.at = 84;
        let at = v.u32()? as usize;
        let full = one.get(88..120).map(<[u8]>::trim_ascii).unwrap_or_default();
        let name = if long && !full.is_empty() {
            full
        } else {
            short
        };
        columns.push(Variable {
            name: charset.text(name),
            label: charset.text(label),
            kind: if text { text_kind(len) } else { number_kind() },
            form: form(&form_name, u32::from(wide), u32::from(digits)),
            show: if text {
                Show::Plain
            } else {
                show(&form_name, digits.min(30) as u8)
            },
            ..Variable::default()
        });
        places.push(Place { at, len, text });
    }
    // 后面可能有很长的说明，再到数据。
    let mut at = c.at.next_multiple_of(RECORD) - from % RECORD;
    while !line(at)?.starts_with(b"HEADER RECORD*******OBS") {
        at += RECORD;
    }
    let start = at + RECORD;
    let row = places
        .iter()
        .map(|p| p.at + p.len)
        .max()
        .filter(|n| *n > 0)?;
    let mut count = (end - start) / row;
    // 末尾补齐用的空格不是数据。
    while count > 0 && row < RECORD {
        let last = start + (count - 1) * row;
        let blank = b[last..last + row].iter().all(|c| *c == b' ');
        if !blank || (end - last) > RECORD {
            break;
        }
        count -= 1;
    }
    let xpt = Xpt {
        source: Arc::clone(source),
        start,
        row,
        count: count as u64,
        places,
        charset,
    };
    Some((name, label, xpt, columns))
}
