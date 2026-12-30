//! LibreOffice / OpenOffice 的数据库（`.odb`）：里面带着 HSQLDB 1.8 的库。
//!
//! `database/script` 是一行行的 SQL：建表的语句、各表的索引从哪里开始，内存表连数据都写在
//! 里面；`database/data` 是其余的表的数据，照主键的索引树从小到大读。查询、窗体和报表的
//! 名字在 `content.xml` 里。

use std::ops::Range;
use std::sync::Arc;

use ariadne_lang::{clauses, t, tf};
use specular_core::Source;

use super::super::review;
use super::super::xml::{El, Package, parse};
use super::pairs::Flat;
use super::{Datum, Kind as Look, Made, Records};

/// 一张表最多这么多行。
const MOST: usize = 50_000_000;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Text,
    Short,
    Int,
    Long,
    Real,
    Decimal,
    Yes,
    Date,
    Time,
    Moment,
    Bytes,
    Other,
}

struct Sheet {
    name: String,
    heads: Vec<String>,
    kinds: Vec<Kind>,
    /// 各个索引的根；第一个是主键的。
    roots: Vec<i64>,
    /// 写在语句里的行。
    rows: Vec<Vec<Datum>>,
}

pub fn open(source: &Arc<Source>) -> Option<Made> {
    let p = Package::open(source.bytes().to_vec())?;
    let book = p.text("content.xml").and_then(|s| parse(&s));
    let script = p.read("database/script");
    if book.is_none() && script.is_none() {
        return None;
    }
    let (mut sheets, mut queries) = (Vec::new(), Vec::new());
    if let Some(script) = &script {
        read_script(&String::from_utf8_lossy(script), &mut sheets, &mut queries);
    }
    let data: Arc<[u8]> = p.read("database/data").unwrap_or_default().into();
    let scale = p.text("database/properties").and_then(|s| {
        let line = s
            .lines()
            .find_map(|l| l.strip_prefix("hsqldb.cache_file_scale="))?;
        line.trim().parse::<i64>().ok()
    });
    let mut what = vec![t!("LibreOffice 数据库").to_owned()];
    let mut torn = Vec::new();
    let (mut bad, mut cut) = (Vec::new(), Vec::new());
    let mut out: Vec<(String, Box<dyn Records>)> = Vec::new();
    for s in sheets {
        if s.roots.is_empty() {
            out.push((
                s.name,
                Box::new(Flat {
                    heads: s.heads,
                    rows: s.rows,
                }),
            ));
            continue;
        }
        let mut stored = Stored {
            heads: s.heads,
            kinds: s.kinds,
            // 行的大小，然后每个索引一个节点：平衡、左、右、上级。
            skip: 4 + 16 * s.roots.len(),
            rows: Vec::new(),
            data: Arc::clone(&data),
        };
        let (rows, whole) = walk(&data, s.roots[0], scale.unwrap_or(1).max(1));
        stored.rows = rows;
        // 有数据却一行也读不通的，多半是没见过的写法。
        let broken = stored
            .rows
            .iter()
            .take(20)
            .any(|r| stored.row(*r).is_none());
        match (whole, broken) {
            (_, true) => bad.push(s.name),
            (whole, _) => {
                if !whole {
                    cut.push(s.name.clone());
                }
                out.push((s.name, Box::new(stored)));
            }
        }
    }
    what.push(tf!("{n} 张表", n = out.len() + bad.len()));
    // 存着的查询：可以放在文件夹里。
    let mut others = 0;
    if let Some(book) = &book {
        gather(book, "", &mut queries);
        for kind in ["forms", "reports"] {
            let mut all = Vec::new();
            book.find_all(kind, &mut all);
            for f in all {
                let mut own = Vec::new();
                f.find_all("component", &mut own);
                others += own.len();
            }
        }
        if script.is_none() {
            let mut all = Vec::new();
            for name in [
                "connection-resource",
                "file-based-database",
                "server-database",
            ] {
                book.find_all(name, &mut all);
            }
            let link = all.iter().find_map(|e| e.at("href").or(e.at("hostname")));
            torn.push(match link {
                Some("sdbc:embedded:firebird") => {
                    t!("Firebird 数据库的内容暂不支持显示").to_owned()
                }
                Some(l) => tf!("数据保存在外部数据源中，未加载：{name}", name = l),
                None => t!("数据保存在外部数据源中，未加载").to_owned(),
            });
        }
    }
    if !queries.is_empty() {
        what.push(tf!("{n} 个查询", n = queries.len()));
        let rows = queries
            .into_iter()
            .map(|(n, s)| vec![Datum::text(n), Datum::text(s)]);
        out.push((
            t!("查询").into(),
            Box::new(Flat {
                heads: vec![t!("名称").into(), "SQL".into()],
                rows: rows.collect(),
            }),
        ));
    }
    if out.is_empty() {
        let why = torn.into_iter().next();
        return Some(Err(crate::told(
            why.unwrap_or_else(|| t!("数据库不包含任何表").to_owned()),
        )));
    }
    if !bad.is_empty() {
        torn.push(tf!(
            "无法读取的表：{names}",
            names = ariadne_lang::list(&bad)
        ));
    }
    if !cut.is_empty() {
        torn.push(tf!(
            "以下表可能缺少部分记录：{names}",
            names = ariadne_lang::list(&cut)
        ));
    }
    if others > 0 {
        torn.push(tf!("{n} 个窗体、报表、宏或模块不支持显示", n = others));
    }
    let what: Vec<&str> = what.iter().map(String::as_str).collect();
    Some(Ok((clauses(&what), out, torn)))
}

/// 查询的名字和语句；`under` 是所在的文件夹。
fn gather(e: &El, under: &str, out: &mut Vec<(String, String)>) {
    for k in &e.kids {
        let name = || format!("{under}{}", k.at("name").unwrap_or_default());
        match &*k.name {
            "query" => {
                if let Some(s) = k.at("command") {
                    out.push((name(), s.to_owned()));
                }
            }
            "query-collection" if k.at("name").is_some() => gather(k, &(name() + "/"), out),
            "forms" | "reports" | "table-representations" | "data-source" => {}
            _ => gather(k, under, out),
        }
    }
}

/// `\u4e2d` 换回来。
fn unescaped(line: &str) -> String {
    if !line.contains("\\u") {
        return line.to_owned();
    }
    let mut units: Vec<u16> = Vec::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = rest.find("\\u") {
        units.extend(rest[..at].encode_utf16());
        let code = rest
            .get(at + 2..at + 6)
            .and_then(|h| u16::from_str_radix(h, 16).ok());
        match code {
            Some(c) => units.push(c),
            None => units.extend("\\u".encode_utf16()),
        }
        rest = &rest[at + if code.is_some() { 6 } else { 2 }..];
    }
    units.extend(rest.encode_utf16());
    String::from_utf16_lossy(&units)
}

/// 语句拆成一个个词：带引号的名字、字符串各算一个，标点各算一个。
fn words(s: &str) -> Vec<Word> {
    let mut out = Vec::new();
    let mut it = s.char_indices().peekable();
    while let Some((at, c)) = it.next() {
        match c {
            c if c.is_whitespace() => {}
            '"' | '\'' => {
                let mut text = String::new();
                while let Some((_, k)) = it.next() {
                    if k == c {
                        // 两个连着的是一个引号。
                        match it.peek() {
                            Some((_, n)) if *n == c => {
                                it.next();
                            }
                            _ => break,
                        }
                    }
                    text.push(k);
                }
                out.push(if c == '"' {
                    Word::Name(text)
                } else {
                    Word::Str(text)
                });
            }
            '(' | ')' | ',' | '.' => out.push(Word::Sign(c)),
            _ => {
                let mut end = at + c.len_utf8();
                while let Some((i, k)) = it.peek().copied() {
                    let number = k == '.'
                        && s[at..end].starts_with(|c: char| c.is_ascii_digit() || c == '-');
                    if k.is_whitespace() || !number && "(),.\"'".contains(k) {
                        break;
                    }
                    end = i + k.len_utf8();
                    it.next();
                }
                out.push(Word::Bare(s[at..end].to_owned()));
            }
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
enum Word {
    Name(String),
    Str(String),
    Bare(String),
    Sign(char),
}

impl Word {
    fn is(&self, w: &str) -> bool {
        matches!(self, Word::Bare(s) if s.eq_ignore_ascii_case(w))
    }

    fn name(&self) -> Option<&str> {
        match self {
            Word::Name(s) | Word::Bare(s) => Some(s),
            _ => None,
        }
    }
}

/// 表名，前面可以有模式名；还有后面剩下的。
fn named(w: &[Word]) -> Option<(String, &[Word])> {
    let first = w.first()?.name()?;
    match w.get(1..) {
        Some([Word::Sign('.'), n, rest @ ..]) => Some((n.name()?.to_owned(), rest)),
        Some(rest) => Some((first.to_owned(), rest)),
        None => None,
    }
}

fn read_script(text: &str, sheets: &mut Vec<Sheet>, queries: &mut Vec<(String, String)>) {
    for line in text.lines() {
        let head = line.get(..12).unwrap_or(line).to_ascii_uppercase();
        if head.starts_with("INSERT INTO") {
            let line = unescaped(line);
            let w = words(&line);
            let Some((name, rest)) = named(&w[2.min(w.len())..]) else {
                continue;
            };
            // 多半还是刚才那张表。
            let near = sheets.iter().rposition(|s| s.name == name);
            if let Some(i) = near
                && let Some(row) = values(rest, &sheets[i].kinds)
            {
                sheets[i].rows.push(row);
            }
            continue;
        }
        if !head.starts_with("CREATE") && !head.starts_with("SET TABLE") {
            continue;
        }
        let line = unescaped(line);
        let w = words(&line);
        if w[0].is("SET") {
            let Some((name, [k, Word::Str(roots), ..])) = named(&w[2..]) else {
                continue;
            };
            if !k.is("INDEX") {
                continue;
            }
            let mut roots: Vec<i64> = roots
                .split_whitespace()
                .filter_map(|n| n.parse().ok())
                .collect();
            // 末尾一个是自动编号数到几了。
            roots.pop();
            if let Some(s) = sheets.iter_mut().find(|s| s.name == name) {
                s.roots = roots;
            }
            continue;
        }
        let kinds = ["CACHED", "MEMORY", "TEXT", "GLOBAL", "TEMP", "TEMPORARY"];
        let skip = w
            .iter()
            .skip(1)
            .take_while(|w| kinds.iter().any(|k| w.is(k)))
            .count();
        let Some(what) = w.get(1 + skip) else {
            continue;
        };
        let Some((name, rest)) = named(&w[(2 + skip).min(w.len())..]) else {
            continue;
        };
        if what.is("VIEW") {
            // `CREATE VIEW 名字 (列…) AS SELECT …`：语句照原样。
            let at = line.to_ascii_uppercase().find(" AS ");
            if let Some(at) = at.filter(|at| line.is_char_boundary(at + 4)) {
                queries.push((name, line[at + 4..].trim().to_owned()));
            }
        } else if what.is("TABLE") {
            let (mut heads, mut kinds) = (Vec::new(), Vec::new());
            for column in parts(rest) {
                let [first, kind, ..] = column else { continue };
                let made = ["PRIMARY", "CONSTRAINT", "FOREIGN", "UNIQUE", "CHECK"];
                if made.iter().any(|m| first.is(m)) {
                    continue;
                }
                let (Some(n), Word::Bare(k)) = (first.name(), kind) else {
                    continue;
                };
                heads.push(n.to_owned());
                kinds.push(sort(k));
            }
            if !heads.is_empty() {
                sheets.push(Sheet {
                    name,
                    heads,
                    kinds,
                    roots: Vec::new(),
                    rows: Vec::new(),
                });
            }
        }
    }
}

/// 最外面一层括号里，逗号隔开的几段。
fn parts(w: &[Word]) -> Vec<&[Word]> {
    let (mut out, mut deep, mut from) = (Vec::new(), 0, 0);
    for (i, k) in w.iter().enumerate() {
        match k {
            Word::Sign('(') => {
                deep += 1;
                if deep == 1 {
                    from = i + 1;
                }
            }
            Word::Sign(')') => {
                deep -= 1;
                if deep == 0 {
                    out.push(&w[from..i]);
                    return out;
                }
            }
            Word::Sign(',') if deep == 1 => {
                out.push(&w[from..i]);
                from = i + 1;
            }
            _ => {}
        }
    }
    out
}

fn sort(k: &str) -> Kind {
    match &*k.to_ascii_uppercase() {
        "TINYINT" | "SMALLINT" => Kind::Short,
        "INTEGER" | "INT" => Kind::Int,
        "BIGINT" => Kind::Long,
        "REAL" | "FLOAT" | "DOUBLE" => Kind::Real,
        "NUMERIC" | "DECIMAL" => Kind::Decimal,
        "BOOLEAN" | "BIT" => Kind::Yes,
        "DATE" => Kind::Date,
        "TIME" => Kind::Time,
        "TIMESTAMP" | "DATETIME" => Kind::Moment,
        "BINARY" | "VARBINARY" | "LONGVARBINARY" => Kind::Bytes,
        "OTHER" | "OBJECT" => Kind::Other,
        _ => Kind::Text,
    }
}

/// `VALUES(…)` 里的一行。
fn values(w: &[Word], kinds: &[Kind]) -> Option<Vec<Datum>> {
    if !w.first()?.is("VALUES") {
        return None;
    }
    let all = parts(w);
    let one = |v: &[Word], kind: &Kind| match v {
        [Word::Str(s)] if *kind == Kind::Bytes => {
            let head: Vec<u8> = (0..s.len().min(32) / 2)
                .filter_map(|i| u8::from_str_radix(s.get(2 * i..2 * i + 2)?, 16).ok())
                .collect();
            Datum::bytes(&head, s.len() as u64 / 2)
        }
        [Word::Str(s)] => Datum::text(match kind {
            Kind::Moment => s
                .strip_suffix(".0")
                .or(s.strip_suffix(".000000000"))
                .unwrap_or(s),
            _ => s,
        }),
        [w] if w.is("NULL") => Datum::null(),
        [w] if w.is("TRUE") => Datum::yes(true),
        [w] if w.is("FALSE") => Datum::yes(false),
        [Word::Bare(s)] => match s.parse::<f64>() {
            Ok(v) => Datum {
                text: s.clone(),
                kind: Look::Number(v),
            },
            Err(_) => Datum::text(s.clone()),
        },
        _ => Datum::null(),
    };
    Some(
        kinds
            .iter()
            .enumerate()
            .map(|(i, k)| one(all.get(i).copied().unwrap_or_default(), k))
            .collect(),
    )
}

fn int(d: &[u8], at: usize) -> Option<i32> {
    Some(i32::from_be_bytes(*d.get(at..)?.first_chunk()?))
}

/// 照第一个索引的树从小到大走一遍：每行在哪里，还有是不是都走到了。
fn walk(d: &[u8], root: i64, scale: i64) -> (Vec<u64>, bool) {
    let (mut out, mut whole) = (Vec::new(), true);
    let place = |v: i64| {
        usize::try_from(v * scale)
            .ok()
            .filter(|v| *v > 0 && *v < d.len())
    };
    let mut stack: Vec<usize> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut at = place(root);
    whole &= at.is_some() || root <= 0;
    loop {
        while let Some(p) = at {
            // 树里绕回去的：文件坏了。
            if !seen.insert(p) || seen.len() > MOST {
                whole = false;
                break;
            }
            stack.push(p);
            let left = int(d, p + 8).unwrap_or(0);
            at = place(left.into());
            whole &= at.is_some() || left <= 0;
        }
        let Some(p) = stack.pop() else { break };
        out.push(p as u64);
        let right = int(d, p + 12).unwrap_or(0);
        at = place(right.into());
        whole &= at.is_some() || right <= 0;
    }
    (out, whole)
}

struct Stored {
    heads: Vec<String>,
    kinds: Vec<Kind>,
    skip: usize,
    rows: Vec<u64>,
    data: Arc<[u8]>,
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }

    fn int(&mut self) -> Option<i32> {
        Some(i32::from_be_bytes(self.take(4)?.try_into().ok()?))
    }

    fn long(&mut self) -> Option<i64> {
        Some(i64::from_be_bytes(self.take(8)?.try_into().ok()?))
    }

    fn sized(&mut self) -> Option<&'a [u8]> {
        let n = usize::try_from(self.int()?).ok()?;
        self.take(n)
    }

    fn value(&mut self, kind: Kind) -> Option<Datum> {
        if self.take(1)?[0] == 0 {
            return Some(Datum::null());
        }
        Some(match kind {
            Kind::Text => Datum::text(modified(self.sized()?)),
            Kind::Short => Datum::int(i16::from_be_bytes(self.take(2)?.try_into().ok()?)),
            Kind::Int => Datum::int(self.int()?),
            Kind::Long => Datum::int(self.long()?),
            Kind::Real => Datum::real(f64::from_bits(self.long()? as u64)),
            Kind::Decimal => {
                let n = self.sized()?;
                let scale = usize::try_from(self.int()?).ok()?;
                decimal(n, scale)
            }
            Kind::Yes => Datum::yes(self.take(1)?[0] != 0),
            // 存的是当地零点的世界时间：取最近的一天。
            Kind::Date => {
                let day = (self.long()? + 43_200_000).div_euclid(86_400_000);
                let (y, m, d) = crate::office::civil(day);
                Datum::text(format!("{y:04}-{m:02}-{d:02}"))
            }
            Kind::Time => Datum::text(moment(self.long()?, 0).split_once(' ')?.1),
            Kind::Moment => {
                let ms = self.long()?;
                Datum::text(moment(ms, self.int()?))
            }
            Kind::Bytes => {
                let b = self.sized()?;
                Datum::bytes(b, b.len() as u64)
            }
            Kind::Other => return None,
        })
    }
}

/// 毫秒换成这里的日期和时间。
fn moment(ms: i64, nanos: i32) -> String {
    let (day, rest) = (ms.div_euclid(86_400_000), ms.rem_euclid(86_400_000));
    let (y, m, d) = crate::office::civil(day);
    let (s, part) = (rest / 1000, rest % 1000);
    let utc = format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}", s / 3600, s / 60 % 60);
    let mut out = format!("{}:{:02}", review::local(&utc).replace('T', " "), s % 60);
    let nanos = i64::from(nanos).max(part * 1_000_000);
    if nanos > 0 {
        out += format!(".{nanos:09}").trim_end_matches('0');
    }
    out
}

/// Java 的变形 UTF-8：超出基本平面的字写成两半。
fn modified(b: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(b) {
        return s.to_owned();
    }
    let mut units = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let next = |k: usize| u16::from(b.get(i + k).copied().unwrap_or(0) & 0x3f);
        let (unit, n) = match b[i] {
            c @ 0..0x80 => (c.into(), 1),
            c @ 0xc0..0xe0 => (u16::from(c & 0x1f) << 6 | next(1), 2),
            c => (u16::from(c & 0xf) << 12 | next(1) << 6 | next(2), 3),
        };
        units.push(unit);
        i += n;
    }
    String::from_utf16_lossy(&units)
}

/// 补码写的大整数，除以十的 `scale` 次方。
fn decimal(b: &[u8], scale: usize) -> Datum {
    let minus = b.first().is_some_and(|c| c & 0x80 != 0);
    let mut b: Vec<u8> = b.to_vec();
    if minus {
        let mut carry = true;
        for c in b.iter_mut().rev() {
            let (v, over) = (!*c).overflowing_add(u8::from(carry));
            (*c, carry) = (v, over);
        }
    }
    // 一次次除以十。
    let mut digits = Vec::new();
    while b.iter().any(|c| *c != 0) && digits.len() < 4000 {
        let mut rest = 0u32;
        for c in &mut b {
            let v = rest * 256 + u32::from(*c);
            *c = (v / 10) as u8;
            rest = v % 10;
        }
        digits.push(b'0' + rest as u8);
    }
    let scale = scale.min(4000);
    while digits.len() <= scale {
        digits.push(b'0');
    }
    digits.reverse();
    let mut s: String = digits.into_iter().map(char::from).collect();
    if scale > 0 {
        s.insert(s.len() - scale, '.');
    }
    if minus {
        s.insert(0, '-');
    }
    let v = s.parse().unwrap_or(0.0);
    Datum {
        text: s,
        kind: Look::Number(v),
    }
}

impl Stored {
    fn row(&self, at: u64) -> Option<Vec<Datum>> {
        let at = at as usize;
        let size = usize::try_from(int(&self.data, at)?).ok()?;
        let end = at.checked_add(size)?.min(self.data.len());
        let mut r = Reader(self.data.get(at + self.skip..end)?);
        self.kinds.iter().map(|k| r.value(*k)).collect()
    }
}

impl Records for Stored {
    fn heads(&self) -> &[String] {
        &self.heads
    }

    fn count(&self) -> u64 {
        self.rows.len() as u64
    }

    fn read(&self, from: u64, n: usize, cols: Range<usize>, _: bool) -> Vec<Vec<Datum>> {
        let from = (from as usize).min(self.rows.len());
        let end = from.saturating_add(n).min(self.rows.len());
        let lost = || vec![Datum::faint(t!("[无法读取]")); self.heads.len()];
        self.rows[from..end]
            .iter()
            .map(|at| {
                let row = self.row(*at).unwrap_or_else(lost);
                row.into_iter().skip(cols.start).take(cols.len()).collect()
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use specular_office::fixture::zip;

    use super::*;

    /// 一行：大小、一个索引的节点、各列。
    fn record(left: i32, right: i32, body: &[u8]) -> Vec<u8> {
        let mut b = (20 + body.len() as i32).to_be_bytes().to_vec();
        for v in [0, left, right, 0] {
            b.extend(v.to_be_bytes());
        }
        b.extend(body);
        b
    }

    fn body(id: i32, name: &str, price: &[u8], day: Option<i64>) -> Vec<u8> {
        let mut b = vec![1];
        b.extend(id.to_be_bytes());
        b.push(1);
        b.extend((name.len() as i32).to_be_bytes());
        b.extend(name.as_bytes());
        b.push(1);
        b.extend((price.len() as i32).to_be_bytes());
        b.extend(price);
        b.extend(2i32.to_be_bytes());
        match day {
            Some(d) => {
                b.push(1);
                b.extend(d.to_be_bytes());
            }
            None => b.push(0),
        }
        b
    }

    fn made(root: &str, data: &[u8], xml: &str) -> Arc<Source> {
        let script = format!(
            "SET DATABASE COLLATION \"Latin1_General\"\n\
             CREATE CACHED TABLE \"\\u8d27\\u7269\"(\"ID\" INTEGER GENERATED BY DEFAULT AS IDENTITY(START WITH 0) NOT NULL PRIMARY KEY,\"\\u540d,\\u79f0\" VARCHAR(50),\"\\u4ef7\" DECIMAL(10,2),\"\\u65e5\" DATE,CONSTRAINT \"C\" FOREIGN KEY(\"ID\") REFERENCES \"X\"(\"ID\"))\n\
             CREATE MEMORY TABLE PUBLIC.NOTES(ID INTEGER,\"T\" VARCHAR(9),OK BOOLEAN,AT TIMESTAMP)\n\
             CREATE VIEW \"V\" (\"ID\") AS SELECT \"ID\" FROM \"\\u8d27\\u7269\"\n\
             SET TABLE \"\\u8d27\\u7269\" INDEX'{root} 3'\n\
             CREATE USER SA PASSWORD \"\"\n\
             INSERT INTO NOTES VALUES(1,'it''s, (\\u4e2d)',TRUE,'2026-12-30 08:15:00.0')\n\
             INSERT INTO NOTES VALUES(-2,NULL,FALSE,NULL)\n"
        );
        let bytes = zip(&[
            ("mimetype", b"application/vnd.oasis.opendocument.base"),
            ("content.xml", xml.as_bytes()),
            ("database/script", script.as_bytes()),
            ("database/properties", b"version=1.8.0\n"),
            ("database/data", data),
        ]);
        Arc::new(Source::from_vec("库.odb", bytes))
    }

    const XML: &str = r#"<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:db="urn:oasis:names:tc:opendocument:xmlns:database:1.0" xmlns:xlink="http://www.w3.org/1999/xlink"><office:body><office:database><db:data-source><db:connection-data><db:connection-resource xlink:href="sdbc:embedded:hsqldb"/></db:connection-data></db:data-source><db:forms><db:component db:name="F" xlink:href="forms/Obj1"/></db:forms><db:queries><db:query db:name="贵的" db:command="SELECT * FROM &quot;货物&quot;"/></db:queries></office:database></office:body></office:document-content>"#;

    #[test]
    fn tables_in_both_places() {
        // 三行：中间的是根。
        let mut data = vec![0; 32];
        // 东八区 2020-01-02 的零点。
        let day = 18_263 * 86_400_000 - 8 * 3_600_000;
        let one = data.len();
        data.extend(record(0, 0, &body(1, "苹果", &[0x04, 0xd2], Some(day))));
        let three = data.len();
        data.extend(record(0, 0, &body(3, "梨", &[0xff], None)));
        let two = data.len();
        data.extend(record(
            one as i32,
            three as i32,
            &body(2, "b", &[5], Some(day)),
        ));
        let source = made(&two.to_string(), &data, XML);
        let (what, sheets, told) = open(&source).unwrap().unwrap();
        assert_eq!(what, "LibreOffice 数据库，2 张表，2 个查询");
        assert_eq!(told, ["1 个窗体、报表、宏或模块不支持显示"]);
        let names: Vec<&str> = sheets.iter().map(|s| &*s.0).collect();
        assert_eq!(names, ["货物", "NOTES", "查询"]);
        assert_eq!(sheets[0].1.heads(), ["ID", "名,称", "价", "日"]);
        let rows = |i: usize| -> Vec<Vec<String>> {
            let r = &sheets[i].1;
            let all = r.read(0, 10, 0..r.heads().len(), false);
            all.into_iter()
                .map(|r| r.into_iter().map(|d| d.text).collect())
                .collect()
        };
        assert_eq!(
            rows(0),
            [
                ["1", "苹果", "12.34", "2020-01-02"],
                ["2", "b", "0.05", "2020-01-02"],
                ["3", "梨", "-0.01", "NULL"],
            ]
        );
        assert_eq!(
            rows(1)[0],
            ["1", "it's, (中)", "true", "2026-12-30 08:15:00"]
        );
        assert_eq!(rows(1)[1], ["-2", "NULL", "false", "NULL"]);
        assert_eq!(rows(2)[0], ["V", "SELECT \"ID\" FROM \"货物\""]);
        assert_eq!(rows(2)[1][0], "贵的");
        // 只要中间两列。
        let part = sheets[0].1.read(1, 1, 1..3, true);
        assert_eq!(part[0].len(), 2);
    }

    #[test]
    fn broken_and_outside() {
        // 树绕回自己。
        let mut data = vec![0; 32];
        data.extend(record(32, 0, &body(1, "a", &[1], None)));
        let (_, sheets, told) = open(&made("32", &data, XML)).unwrap().unwrap();
        assert_eq!(sheets[0].1.count(), 1);
        assert_eq!(told[0], "以下表可能缺少部分记录：货物");
        // 数据在别处的。
        let xml = XML.replace("sdbc:embedded:hsqldb", "sdbc:mysql:jdbc:db.example/a");
        let bytes = zip(&[("content.xml", xml.as_bytes())]);
        let source = Arc::new(Source::from_vec("外.odb", bytes));
        let (_, sheets, told) = open(&source).unwrap().unwrap();
        assert_eq!(sheets.len(), 1);
        assert_eq!(
            told[0],
            "数据保存在外部数据源中，未加载：sdbc:mysql:jdbc:db.example/a"
        );
        assert!(decimal(&[0x80], 0).text == "-128" && decimal(&[], 3).text == "0.000");
    }
}
