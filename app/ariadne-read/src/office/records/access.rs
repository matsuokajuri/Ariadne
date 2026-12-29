//! Access 数据库：每张表一页，另有一页列出查询的 SQL，一页列出链接表的来源。

use std::ops::Range;
use std::sync::Arc;

use encoding_rs::{Encoding, WINDOWS_1252};
use specular_core::Source;
use specular_decode::DecodeError;
use specular_jet::{Column, Complex, ComplexKind, Database, DateTime, Error, ObjectKind, Table};
use specular_jet::{Value, Version};
use specular_textdoc::Charset;

use super::{BRIEF, Datum, Kind, Made, Records};
use crate::{coding, keys};

pub use specular_jet::sniff;

/// 一格最多读这么多字节：看样子的、复制和点开时要的、附件（只要个大小）。
const LIMITS: [usize; 3] = [BRIEF * 4, 1 << 24, 16];

/// 要看的字节随时从文件里取，不另抄一份。
struct Bytes(Arc<Source>);

impl AsRef<[u8]> for Bytes {
    fn as_ref(&self) -> &[u8] {
        self.0.bytes()
    }
}

type Db = Database<Bytes>;

struct Shelf {
    db: Arc<Db>,
    table: Table,
    heads: Vec<String>,
    /// 给人看的列；Access 自己留着用的不算。
    shown: Vec<usize>,
}

/// 几行现成的字。
struct List {
    heads: Vec<String>,
    rows: Vec<Vec<Datum>>,
}

pub fn open(source: &Arc<Source>) -> Made {
    let first = |page| -> Result<Db, Error> {
        let open = |p: Option<&str>| Database::open_as(Bytes(Arc::clone(source)), p, page);
        match open(None) {
            Err(Error::PasswordNeeded) => keys::used()
                .iter()
                .find_map(|p| open(Some(p)).ok())
                .ok_or(Error::PasswordNeeded),
            r => r,
        }
    };
    let mut db = first(None).map_err(|e| match e {
        Error::PasswordNeeded | Error::PasswordWrong => keys::locked(),
        Error::Unsupported(_) => DecodeError::Unsupported(e.to_string()),
        e => DecodeError::Malformed(e.to_string()),
    })?;
    // 旧格式的密码只是 Access 打开前问一声，没有用它加密。照样要问。
    if db.password_set() && !keys::used().iter().any(|p| db.is_password(p)) {
        return Err(keys::locked());
    }
    if db.version() == Version::Jet3 {
        db = in_words(source, db, first);
    }
    let db = Arc::new(db);
    let mut out: Vec<(String, Box<dyn Records>)> = Vec::new();
    let (mut away, mut lost, mut missing) = (Vec::new(), Vec::new(), 0);
    let mut short = Vec::new();
    let tables = db.objects().iter().filter(|o| o.kind == ObjectKind::Table);
    for o in tables.filter(|o| !o.system) {
        if o.hidden {
            // 名字以 ~ 开头的是删掉了还没清理的。
            if !o.name.starts_with('~') {
                away.push(o.name.clone());
            }
            continue;
        }
        match db.table(o) {
            Ok(mut t) => {
                db.index(&mut t, usize::MAX);
                missing += t.lost_pages;
                if t.rows() < t.declared_rows {
                    short.push(o.name.clone());
                }
                out.push((o.name.clone(), Box::new(Shelf::new(&db, t))));
            }
            Err(_) => lost.push(o.name.clone()),
        }
    }
    let tables = out.len();
    let queries: Vec<_> = db.queries().into_iter().filter(|q| !q.hidden).collect();
    let mut what = vec![t!("Access 数据库").to_owned(), tf!("{n} 张表", n = tables)];
    if !queries.is_empty() {
        what.push(tf!("{n} 个查询", n = queries.len()));
        let rows = queries.into_iter().map(|q| {
            let sql = q.sql.map_or_else(
                || Datum::faint(t!("[无法读取]")),
                |s| Datum::text(s.replace("\r\n", "\n")),
            );
            vec![Datum::text(q.name), sql]
        });
        let list = List {
            heads: vec![t!("名称").into(), "SQL".into()],
            rows: rows.collect(),
        };
        out.push((t!("查询").into(), Box::new(list)));
    }
    let links = db.objects().iter().filter(|o| !o.hidden);
    let links: Vec<_> = links
        .filter_map(|o| Some((&o.name, o.link.as_ref()?)))
        .map(|(name, l)| {
            [name, &l.path, &l.table, &l.connect]
                .map(Datum::text)
                .to_vec()
        })
        .collect();
    if !links.is_empty() {
        what.push(tf!("{n} 张链接表", n = links.len()));
        let heads = [t!("名称"), t!("来源文件"), t!("来源表"), t!("连接信息")];
        let list = List {
            heads: heads.map(str::to_owned).to_vec(),
            rows: links,
        };
        out.push((t!("链接表").into(), Box::new(list)));
    }
    if !away.is_empty() {
        what.push(tf!("隐藏的表：{names}", names = ariadne_lang::list(&away)));
    }
    let mut torn = Vec::new();
    if out.is_empty() && lost.is_empty() {
        return Err(crate::told(t!("数据库不包含任何表")));
    }
    if !lost.is_empty() {
        torn.push(tf!(
            "无法读取的表：{names}",
            names = ariadne_lang::list(&lost)
        ));
    }
    // 有一次改动没做完时，表里写着的数目也会多出来，所以只说可能。
    if !short.is_empty() {
        torn.push(tf!(
            "以下表可能缺少部分记录：{names}",
            names = ariadne_lang::list(&short)
        ));
    }
    if db.truncated() {
        torn.push(t!("文件不完整，末尾数据缺失").to_owned());
    } else if missing > 0 || db.lost_objects() > 0 {
        torn.push(t!("文件已损坏，仅显示可读取的部分").to_owned());
    }
    if out.is_empty() {
        return Err(crate::told(ariadne_lang::clauses(&torn)));
    }
    let others = db.objects().iter().filter(|o| {
        use ObjectKind::*;
        !o.hidden && !o.system && matches!(o.kind, Form | Report | Macro | Module | DataPage)
    });
    let others = others.count();
    if others > 0 {
        torn.push(tf!("{n} 个窗体、报表、宏或模块不支持显示", n = others));
    }
    Ok((ariadne_lang::clauses(&what), out, torn))
}

/// Access 97 的字没有写明编码：文件头说的多半是新建时的默认值，和里面的字对不上。
fn in_words(source: &Arc<Source>, db: Db, open: impl Fn(Option<u16>) -> Result<Db, Error>) -> Db {
    const PAGES: [u16; 14] = [
        874, 932, 936, 949, 950, 1250, 1251, 1252, 1253, 1254, 1255, 1256, 1257, 1258,
    ];
    let of = |e: &'static Encoding| {
        // 国标的新旧两种写法，数据库只分得出一种。
        let e = if e == encoding_rs::GB18030 {
            encoding_rs::GBK
        } else {
            e
        };
        PAGES.into_iter().find(|p| named(*p) == e)
    };
    let picked = match coding::picked(source) {
        Some(Charset::Legacy(e)) => of(e),
        _ => None,
    };
    let own = db.code_page();
    let page = picked.or_else(|| {
        // 按西文读出来的字能原样变回去。
        let plain = if own == 1252 {
            None
        } else {
            open(Some(1252)).ok()
        };
        let sample = words(plain.as_ref().unwrap_or(&db));
        let e = super::dbf::guess(&sample).filter(|_| super::dbf::enough(&sample));
        e.and_then(of)
    });
    let page = page.unwrap_or(own);
    let db = if page == own {
        db
    } else {
        open(Some(page)).unwrap_or(db)
    };
    coding::note(source, source, Charset::of(named(page)).name());
    db
}

/// 代码页的编码。
fn named(page: u16) -> &'static Encoding {
    use encoding_rs::*;
    match page {
        874 => WINDOWS_874,
        932 => SHIFT_JIS,
        936 => GBK,
        949 => EUC_KR,
        950 => BIG5,
        1250 => WINDOWS_1250,
        1251 => WINDOWS_1251,
        1253 => WINDOWS_1253,
        1254 => WINDOWS_1254,
        1255 => WINDOWS_1255,
        1256 => WINDOWS_1256,
        1257 => WINDOWS_1257,
        1258 => WINDOWS_1258,
        _ => WINDOWS_1252,
    }
}

/// 名字和开头一些行里不是英文的字，变回原来的字节。
fn words(db: &Db) -> Vec<u8> {
    let mut out = Vec::new();
    let mut add = |s: &str| {
        if !s.is_ascii() {
            out.extend_from_slice(&WINDOWS_1252.encode(s).0);
            out.push(b'\n');
        }
        out.len() < 1 << 16
    };
    for o in db.objects().iter().filter(|o| !o.system) {
        add(&o.name);
        let Ok(mut t) = db.table(o) else { continue };
        t.columns.iter().for_each(|c| {
            add(&c.name);
        });
        db.index(&mut t, 50);
        for row in (0..t.rows().min(500)).filter_map(|n| db.row(&t, n, 2000)) {
            for v in &row {
                if let Value::Text(s) | Value::Memo(s) = v
                    && !add(s)
                {
                    return out;
                }
            }
        }
    }
    out
}

impl Shelf {
    fn new(db: &Arc<Db>, table: Table) -> Shelf {
        let columns = table.columns.iter().enumerate();
        let shown: Vec<usize> = columns.filter(|(_, c)| !c.hidden).map(|c| c.0).collect();
        // 和 Access 一样，列另外起了标题的写标题。
        let head = |i: &usize| {
            let c = &table.columns[*i];
            let caption = c.properties.text("Caption").filter(|s| !s.is_empty());
            caption.unwrap_or(&c.name).to_owned()
        };
        Shelf {
            db: Arc::clone(db),
            heads: shown.iter().map(head).collect(),
            shown,
            table,
        }
    }
}

impl Records for Shelf {
    fn heads(&self) -> &[String] {
        &self.heads
    }

    fn count(&self) -> u64 {
        self.table.rows().into()
    }

    fn read(&self, from: u64, n: usize, cols: Range<usize>, brief: bool) -> Vec<Vec<Datum>> {
        let end = self.count().min(from.saturating_add(n as u64));
        (from.min(end)..end)
            .map(|row| {
                let one = |i: &usize| {
                    let c = &self.table.columns[*i];
                    let limit = match c.complex {
                        Some(ComplexKind::Attachments) => LIMITS[2],
                        _ => LIMITS[usize::from(!brief)],
                    };
                    let v = self.db.cell(&self.table, row as u32, *i, limit);
                    datum(&v.unwrap_or(Value::Damaged), c)
                };
                self.shown[cols.clone()].iter().map(one).collect()
            })
            .collect()
    }
}

impl Records for List {
    fn heads(&self) -> &[String] {
        &self.heads
    }

    fn count(&self) -> u64 {
        self.rows.len() as u64
    }

    fn read(&self, from: u64, n: usize, cols: Range<usize>, _: bool) -> Vec<Vec<Datum>> {
        let rows = self.rows.iter().skip(from as usize).take(n);
        rows.map(|r| r[cols.clone()].to_vec()).collect()
    }
}

fn number(text: String, v: f64) -> Datum {
    Datum {
        text,
        kind: Kind::Number(v),
    }
}

fn datum(v: &Value, c: &Column) -> Datum {
    match v {
        Value::Null => Datum::null(),
        Value::Bool(b) => Datum::yes(*b),
        Value::Int(n) => Datum::int(*n),
        Value::Real(f) => Datum::real(*f),
        Value::Single(f) => number(format!("{f:?}"), f64::from(*f)),
        Value::Money(n) => {
            let sign = if *n < 0 { "-" } else { "" };
            let (whole, part) = (n.unsigned_abs() / 10_000, n.unsigned_abs() % 10_000);
            number(format!("{sign}{whole}.{part:04}"), *n as f64 / 1e4)
        }
        Value::Decimal(d) => {
            let s = d.to_string();
            let v = s.parse().unwrap_or_default();
            number(s, v)
        }
        Value::Date(days) => match DateTime::from_days(*days) {
            Some(d) => Datum::text(moment(&d, days.trunc() == 0.0)),
            None => Datum::real(*days),
        },
        Value::DateExt(d) => Datum::text(moment(d, false)),
        Value::Text(s) if c.hyperlink => Datum::text(link(s)),
        Value::Memo(s) if c.hyperlink => Datum::text(link(s)),
        Value::Memo(s) if c.properties.int("TextFormat") == Some(1) => Datum::text(untagged(s)),
        Value::Text(s) | Value::Memo(s) => Datum::text(s.replace("\r\n", "\n")),
        Value::Guid(s) => Datum::text(s),
        Value::Bytes(b) => Datum::bytes(b, b.len() as u64),
        Value::Complex(Complex::Attachments(all)) => {
            Datum::text(row(all.iter().map(|a| a.name.clone())))
        }
        Value::Complex(Complex::Values(all)) => {
            Datum::text(row(all.iter().map(|v| datum(v, c).text)))
        }
        Value::Complex(Complex::Versions(all)) => {
            Datum::text(row(all.iter().map(|v| datum(&v.text, c).text)))
        }
        Value::Cut {
            start,
            size,
            damaged,
        } => match &**start {
            Value::Bytes(b) => Datum::bytes(b, (*size).into()),
            start => {
                let mut d = datum(start, c);
                if *damaged {
                    d.text.push('…');
                    d.text.push_str(t!("[后续内容无法读取]"));
                }
                d
            }
        },
        // 计算出错的列，照 Access 的写法。
        Value::Error(n) => Datum::faint(match n {
            6 => "#Num!",
            11 => "#Div/0!",
            13 => "#Type!",
            _ => "#Error",
        }),
        Value::Damaged | Value::Complex(Complex::Unknown) => Datum::faint(t!("[无法读取]")),
    }
}

fn row(all: impl Iterator<Item = String>) -> String {
    ariadne_lang::list(&all.collect::<Vec<_>>())
}

/// 零点整的只写日期；`clock` 是没有日期、只有钟点的。
fn moment(d: &DateTime, clock: bool) -> String {
    let day = format!("{:04}-{:02}-{:02}", d.year, d.month, d.day);
    let mut time = format!("{:02}:{:02}:{:02}", d.hour, d.minute, d.second);
    if d.fraction > 0 {
        let part = format!("{:07}", d.fraction);
        time = format!("{time}.{}", part.trim_end_matches('0'));
    }
    match (clock, time == "00:00:00") {
        (true, false) => time,
        (_, true) => day,
        _ => format!("{day} {time}"),
    }
}

/// 带格式的长文本是一段 HTML：只要字，一段一行。
pub(crate) fn untagged(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some((text, more)) = rest.split_once('<') {
        out.push_str(&text.replace(['\r', '\n'], ""));
        let Some((tag, more)) = more.split_once('>') else {
            rest = "";
            break;
        };
        let tag = tag.trim_end_matches('/').trim().to_ascii_lowercase();
        if matches!(tag.as_str(), "br" | "/div" | "/p" | "/li") {
            out.push('\n');
        }
        rest = more;
    }
    out.push_str(rest);
    specular_epub::unescape(out.trim_end())
}

/// 超链接：显示的字、地址、地址里的位置，用井号隔开。
fn link(s: &str) -> String {
    let mut parts = s.split('#');
    let shown = parts.next().unwrap_or_default().trim();
    let address = parts.next().unwrap_or_default().trim();
    let place = parts.next().unwrap_or_default().trim();
    let whole = match place {
        "" => address.to_owned(),
        p => format!("{address}#{p}"),
    };
    match (shown, whole.as_str()) {
        ("", w) => w.to_owned(),
        (s, "") => s.to_owned(),
        (s, w) if s == w => w.to_owned(),
        (s, w) => format!("{s} <{w}>"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_and_links_read_naturally() {
        let at = |days: f64| moment(&DateTime::from_days(days).unwrap(), days.trunc() == 0.0);
        assert_eq!(at(36526.0), "2000-01-01");
        assert_eq!(at(36526.75), "2000-01-01 18:00:00");
        assert_eq!(at(0.25), "06:00:00");
        assert_eq!(at(0.0), "1899-12-30");
        assert_eq!(
            link("主页#https://example.com/#"),
            "主页 <https://example.com/>"
        );
        assert_eq!(
            link("#https://example.com/#top"),
            "https://example.com/#top"
        );
        assert_eq!(link("只有字"), "只有字");
        let rich = "<div>一 &lt; <strong>二</strong></div>\r\n<div>三<br>四</div>";
        assert_eq!(untagged(rich), "一 < 二\n三\n四");
    }

    /// 样本放在哪儿由环境变量说；没有就不试。
    fn sample(name: &str) -> Option<Arc<Source>> {
        let p = std::path::PathBuf::from(std::env::var_os("ARIADNE_ACCESS")?).join(name);
        Some(Arc::new(Source::from_vec(
            p.clone(),
            std::fs::read(p).unwrap(),
        )))
    }

    #[test]
    fn real_files_read_like_a_sheet() {
        let Some(s) = sample("testV2010.accdb") else {
            return;
        };
        let (what, tables, torn) = open(&s).unwrap();
        assert!(torn.is_empty(), "{torn:?}");
        println!("{what}");
        for (name, t) in &tables {
            println!("{name} {:?} {}", t.heads(), t.count());
            for r in t.read(0, 5, 0..t.heads().len(), false) {
                println!("   {:?}", r.iter().map(|d| &d.text).collect::<Vec<_>>());
            }
        }
    }

    #[test]
    fn passwords_are_asked_for() {
        for name in ["j3pwd.mdb", "j4pwd.mdb"] {
            let Some(s) = sample(name) else { return };
            assert!(keys::is_locked(&open(&s).err().unwrap()), "{name}");
            keys::remember("secret");
            assert!(open(&s).is_ok(), "{name}");
            keys::forget("secret");
        }
    }
}
