//! SQLite 数据库。SQLite 自己在单独的、关起来的进程里读文件，这里只问它要一段一段的行。

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use specular_core::Source;
use specular_decode::DecodeError;
use specular_sandbox::{Host, SqlLimits, SqlRows, SqlSource, SqlValue};

use super::{Datum, Made, Records};

pub const MAGIC: &[u8] = b"SQLite format 3\0";

/// 数行数最多花多久：一张表、所有的表。再多的用编号估计。
const COUNTING: (u32, Duration) = (1500, Duration::from_secs(4));

struct Db(SqlSource);

impl Db {
    fn ask(
        &self,
        sql: &str,
        params: &[SqlValue],
        millis: u32,
    ) -> specular_sandbox::Result<SqlRows> {
        let limits = SqlLimits {
            allow_views: true,
            millis,
            ..SqlLimits::default()
        };
        Host::global().sql_query(&self.0, sql, params, limits)
    }

    fn number(&self, sql: &str, millis: u32) -> Option<i64> {
        self.ask(sql, &[], millis).ok()?.values.first()?.as_i64()
    }
}

/// 第几行在哪儿。
enum Order {
    /// 编号一个不缺：从这个号起。
    Dense(i64),
    /// 编号有缺的：记着走过的地方，从最近的一处接着数。
    Sparse {
        first: i64,
        seen: Mutex<BTreeMap<u64, i64>>,
    },
    /// 没有编号（视图、`WITHOUT ROWID` 的表）：只能从头数。
    Plain,
}

struct Shelf {
    db: Arc<Db>,
    /// 加好引号的表名。
    table: String,
    /// 表里真正的列名。
    inner: Vec<String>,
    /// 给人看的列名，不写就和上面一样。
    shown: Vec<String>,
    /// 编号那一列叫什么。
    id: &'static str,
    len: u64,
    order: Order,
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

pub(crate) fn wrong(e: &specular_sandbox::Error) -> DecodeError {
    use specular_sandbox::{Error, ErrorKind};
    match e {
        Error::Remote {
            kind: ErrorKind::Malformed,
            message,
        } => DecodeError::Malformed(message.clone()),
        Error::Remote { message, .. } => DecodeError::Unsupported(message.clone()),
        e => crate::told(tf!("无法启动数据库读取进程（{why}）", why = e)),
    }
}

pub fn open(source: &Arc<Source>) -> Made {
    let file = if specular_decode::geo::on_disk_path(source) {
        SqlSource::open(source.path())
    } else {
        SqlSource::from_bytes(source.bytes())
    };
    let db = Arc::new(Db(file.map_err(|e| wrong(&e))?));
    let list = db
        .ask(
            "SELECT name, type, lower(substr(ltrim(sql), 1, 20)), substr(sql, 1, 20000) \
             FROM sqlite_master WHERE type IN ('table', 'view') AND substr(name, 1, 7) != 'sqlite_' \
             ORDER BY type, name",
            &[],
            10_000,
        )
        .map_err(|e| wrong(&e))?;
    let begun = Instant::now();
    let (mut out, mut tables, mut views) = (Vec::new(), 0, 0);
    let mut lost: [Vec<String>; 2] = Default::default();
    let mut rough = false;
    let named: Vec<&str> = list.rows().filter_map(|r| r[0].as_str()).collect();
    let made = |r: &[SqlValue]| r[2].as_str() == Some("create virtual table");
    // 全文索引这类虚拟表，字存在它自己的几张内部表里：内部表不列出来。
    let inner: Vec<String> = list
        .rows()
        .filter(|r| made(r))
        .filter_map(|r| r[0].as_str())
        .flat_map(|n| INNER.iter().map(move |k| format!("{n}_{k}")))
        .collect();
    for r in list.rows() {
        let (Some(name), Some(kind)) = (r[0].as_str(), r[1].as_str()) else {
            continue;
        };
        if inner.iter().any(|n| n == name) {
            continue;
        }
        let quick = begun.elapsed() < COUNTING.1;
        let shelf = if made(r) {
            let store = format!("{name}_content");
            named
                .contains(&store.as_str())
                .then(|| Shelf::new(&db, &store, false, quick))
                .flatten()
                .map(|(mut s, sure)| {
                    s.shown = columns(r[3].as_str().unwrap_or(""), &s.inner);
                    (s, sure)
                })
        } else {
            Shelf::new(&db, name, kind == "view", quick)
        };
        match shelf {
            Some((s, sure)) => {
                rough |= !sure;
                if kind == "view" {
                    views += 1
                } else {
                    tables += 1
                }
                out.push((name.to_owned(), Box::new(s) as Box<dyn Records>));
            }
            None => lost[usize::from(kind == "view")].push(name.to_owned()),
        }
    }
    if out.is_empty() {
        return Err(crate::told(if !lost[0].is_empty() {
            t!("数据库仅包含无法读取的虚拟表（如全文索引）")
        } else {
            t!("数据库不包含任何表")
        }));
    }
    let mut what = vec![t!("SQLite 数据库").to_owned(), tf!("{n} 张表", n = tables)];
    if views > 0 {
        what.push(tf!("{n} 个视图", n = views));
    }
    let torn = [
        (!lost[0].is_empty()).then(|| {
            tf!(
                "无法读取的虚拟表：{names}",
                names = ariadne_lang::list(&lost[0])
            )
        }),
        (!lost[1].is_empty()).then(|| {
            tf!(
                "无法读取的视图：{names}",
                names = ariadne_lang::list(&lost[1])
            )
        }),
    ];
    if rough {
        what.push(t!("行数为估计值").into());
    }
    let torn = torn.into_iter().flatten().collect();
    Ok((ariadne_lang::clauses(&what), out, torn))
}

/// 虚拟表的内部表，名字接在它后面。
const INNER: [&str; 11] = [
    "content", "data", "idx", "docsize", "config", "segments", "segdir", "stat", "node", "parent",
    "rowid",
];

/// 全文索引存字的表，列名是 `c0`、`c1` 或者 `c0标题`：换回建表时写的名字。
fn columns(sql: &str, heads: &[String]) -> Vec<String> {
    let inside = sql
        .split_once('(')
        .and_then(|(_, s)| s.rsplit_once(')'))
        .map_or("", |s| s.0);
    let named: Vec<&str> = inside
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.contains('='))
        .map(|s| {
            let word = s.split_whitespace().next().unwrap_or(s);
            word.trim_matches(['"', '\'', '`', '[', ']'])
        })
        .collect();
    heads
        .iter()
        .map(|h| {
            let Some(rest) = h.strip_prefix('c') else {
                return h.clone();
            };
            let n = rest.bytes().take_while(u8::is_ascii_digit).count();
            let (at, own) = rest.split_at(n);
            match (at.parse::<usize>(), own) {
                (Ok(i), "") => named.get(i).map_or_else(|| h.clone(), |s| (*s).to_owned()),
                (Ok(_), own) => own.to_owned(),
                _ => h.clone(),
            }
        })
        .collect()
}

/// 整个加了密的数据库开头是随机的字节，页的大小还是对的。
pub fn locked(b: &[u8]) -> bool {
    let head = &b[..b.len().min(1024)];
    let mut seen = [false; 256];
    head.iter().for_each(|c| seen[usize::from(*c)] = true);
    b.len() >= 1024 && b.len().is_multiple_of(512) && seen.iter().filter(|s| **s).count() > 200
}

impl Shelf {
    /// 第二个是行数准不准。
    fn new(db: &Arc<Db>, name: &str, view: bool, quick: bool) -> Option<(Shelf, bool)> {
        let table = quote(name);
        let heads: Vec<String> = db
            // `table_info` 不说生成列。
            .ask(&format!("PRAGMA table_xinfo({table})"), &[], 5000)
            .ok()?
            .rows()
            .filter(|r| r.get(6).and_then(|h| h.as_i64()) != Some(1))
            .filter_map(|r| r.get(1)?.to_text())
            .collect();
        if heads.is_empty() {
            return None;
        }
        // 自己有一列叫 rowid 的，编号换个叫法。
        let id = ["rowid", "_rowid_", "oid"]
            .into_iter()
            .find(|n| !heads.iter().any(|h| h.eq_ignore_ascii_case(n)))?;
        let end = |f: &str| db.number(&format!("SELECT {f}({id}) FROM {table}"), 1000);
        let ends = if view {
            None
        } else {
            end("min").zip(end("max"))
        };
        let count = quick
            .then(|| db.number(&format!("SELECT count(*) FROM {table}"), COUNTING.0))
            .flatten()
            .and_then(|n| u64::try_from(n).ok());
        let span = ends.map(|(a, b)| b.abs_diff(a).saturating_add(1));
        let len = match (count, span) {
            (Some(n), _) => n,
            (None, Some(n)) => n,
            // 没有编号、数起来又太慢的：先数到一百万。
            (None, None) => db
                .number(
                    &format!("SELECT count(*) FROM (SELECT 1 FROM {table} LIMIT 1000000)"),
                    5000,
                )
                .and_then(|n| u64::try_from(n).ok())
                .unwrap_or(1000),
        };
        let order = match ends {
            Some((first, _)) if span == Some(len) => Order::Dense(first),
            Some((first, _)) => Order::Sparse {
                first,
                seen: Mutex::default(),
            },
            None => Order::Plain,
        };
        let shelf = Shelf {
            db: Arc::clone(db),
            table,
            shown: heads.clone(),
            inner: heads,
            id,
            len,
            order,
        };
        Some((shelf, count.is_some()))
    }

    fn select(
        &self,
        from: u64,
        n: usize,
        cols: Range<usize>,
        brief: bool,
    ) -> (String, Option<i64>) {
        let mut s = String::from("SELECT ");
        for c in &self.inner[cols] {
            let c = quote(c);
            // 图片这类大块的数据只要个开头和大小。
            let text = if brief {
                format!("iif(typeof({c})='text',substr({c},1,{}),{c})", super::BRIEF)
            } else {
                c.clone()
            };
            s += &format!(
                "iif(typeof({c})='blob',substr({c},1,8),{text}),iif(typeof({c})='blob',length({c}),-1),"
            );
        }
        let (id, table) = (self.id, &self.table);
        let from = i64::try_from(from).unwrap_or(i64::MAX);
        match &self.order {
            Order::Dense(first) => (
                format!("{s}{id} FROM {table} WHERE {id}>=? ORDER BY {id} LIMIT {n}"),
                Some(first.saturating_add(from)),
            ),
            Order::Sparse { first, seen } => {
                let seen = seen.lock().unwrap_or_else(PoisonError::into_inner);
                let (at, start) = seen
                    .range(..=from as u64)
                    .next_back()
                    .map_or((0, *first), |(a, b)| (*a, *b));
                let skip = from as u64 - at;
                (
                    format!(
                        "{s}{id} FROM {table} WHERE {id}>=? ORDER BY {id} LIMIT {n} OFFSET {skip}"
                    ),
                    Some(start),
                )
            }
            Order::Plain => (format!("{s}0 FROM {table} LIMIT {n} OFFSET {from}"), None),
        }
    }
}

impl Records for Shelf {
    fn heads(&self) -> &[String] {
        &self.shown
    }

    fn count(&self) -> u64 {
        self.len
    }

    fn quick(&self) -> bool {
        match self.order {
            Order::Dense(_) => true,
            _ => self.len < 100_000,
        }
    }

    fn read(&self, from: u64, n: usize, cols: Range<usize>, brief: bool) -> Vec<Vec<Datum>> {
        if from >= self.len || n == 0 || cols.is_empty() {
            return Vec::new();
        }
        // 一次问得太宽数据库不答应，分几次拼起来。
        const MOST: usize = 500;
        if cols.len() > MOST {
            let mut out: Vec<Vec<Datum>> = Vec::new();
            for a in cols.clone().step_by(MOST) {
                let part = self.read(from, n, a..(a + MOST).min(cols.end), brief);
                out.resize_with(out.len().max(part.len()), Vec::new);
                for (r, p) in out.iter_mut().zip(part) {
                    r.extend(p);
                }
            }
            return out;
        }
        let (sql, start) = self.select(from, n, cols.clone(), brief);
        let params: Vec<SqlValue> = start.into_iter().map(SqlValue::Int).collect();
        let rows = match self.db.ask(&sql, &params, 30_000) {
            Ok(r) => r.into_rows(),
            // 有的行特别大，一次拿不了这么多。
            Err(e) if n > 1 && e.to_string().contains("exceed") => {
                let half = n / 2;
                let mut out = self.read(from, half, cols.clone(), brief);
                out.extend(self.read(from + half as u64, n - half, cols, brief));
                return out;
            }
            Err(e) => return vec![vec![Datum::faint(tf!("无法读取：{why}", why = e))]],
        };
        if let (Order::Sparse { seen, .. }, Some(SqlValue::Int(id))) =
            (&self.order, rows.first().and_then(|r| r.last()))
        {
            let mut seen = seen.lock().unwrap_or_else(PoisonError::into_inner);
            // 隔一段记一处就够。
            if seen
                .range(..=from)
                .next_back()
                .map_or(from, |(a, _)| from - a)
                > 500
            {
                seen.insert(from, *id);
            }
        }
        rows.into_iter()
            .map(|mut r| {
                r.pop();
                let mut v = Vec::with_capacity(r.len() / 2);
                let mut it = r.into_iter();
                while let (Some(d), Some(size)) = (it.next(), it.next()) {
                    v.push(match d {
                        // 空的二进制数据不是没有数据。
                        _ if size.as_i64() == Some(0) => Datum::bytes(&[], 0),
                        SqlValue::Null => Datum::null(),
                        SqlValue::Int(i) => Datum::int(i),
                        SqlValue::Real(f) => Datum::real(f),
                        SqlValue::Text(s) => Datum::text(s),
                        SqlValue::Blob(b) => {
                            Datum::bytes(&b, size.as_i64().unwrap_or(0).unsigned_abs())
                        }
                    });
                }
                v
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_text_columns_get_their_names_back() {
        let heads = ["id", "c0", "c1"].map(str::to_owned);
        let sql =
            "CREATE VIRTUAL TABLE 笔记 USING fts5(标题, \"正文\" UNINDEXED, tokenize='trigram')";
        assert_eq!(columns(sql, &heads), ["id", "标题", "正文"]);
        // 更早的版本把名字接在后面。
        let heads = ["docid", "c0title", "c1body"].map(str::to_owned);
        assert_eq!(columns("", &heads), ["docid", "title", "body"]);
        assert_eq!(columns("", &["color".to_owned()]), ["color"]);
    }

    #[test]
    fn random_pages_are_locked_ones() {
        let mut n = 1u32;
        let noise: Vec<u8> = (0..4096)
            .map(|_| {
                n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (n >> 24) as u8
            })
            .collect();
        assert!(locked(&noise));
        assert!(!locked(&noise[..4095]));
        assert!(!locked(&b"plain words ".repeat(1024)));
    }
}
