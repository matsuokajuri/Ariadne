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
    heads: Vec<String>,
    /// 编号那一列叫什么。
    id: &'static str,
    len: u64,
    order: Order,
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

fn wrong(e: &specular_sandbox::Error) -> DecodeError {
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
            "SELECT name, type, lower(substr(ltrim(sql), 1, 20)) FROM sqlite_master \
             WHERE type IN ('table', 'view') AND substr(name, 1, 7) != 'sqlite_' \
             ORDER BY type, name",
            &[],
            10_000,
        )
        .map_err(|e| wrong(&e))?;
    let begun = Instant::now();
    let (mut out, mut tables, mut views, mut lost) = (Vec::new(), 0, 0, 0);
    let mut rough = false;
    for r in list.rows() {
        let (Some(name), Some(kind)) = (r[0].as_str(), r[1].as_str()) else {
            continue;
        };
        if r[2].as_str() == Some("create virtual table") {
            lost += 1;
            continue;
        }
        let quick = begun.elapsed() < COUNTING.1;
        match Shelf::new(&db, name, kind == "view", quick) {
            Some((s, sure)) => {
                rough |= !sure;
                if kind == "view" {
                    views += 1
                } else {
                    tables += 1
                }
                out.push((name.to_owned(), Box::new(s) as Box<dyn Records>));
            }
            None => lost += 1,
        }
    }
    if out.is_empty() {
        return Err(crate::told(if lost > 0 {
            t!("数据库仅包含无法读取的虚拟表（如全文索引）")
        } else {
            t!("数据库不包含任何表")
        }));
    }
    let mut what = vec![t!("SQLite 数据库").to_owned(), tf!("{n} 张表", n = tables)];
    if views > 0 {
        what.push(tf!("{n} 个视图", n = views));
    }
    if lost > 0 {
        what.push(tf!("{n} 个虚拟表无法读取", n = lost));
    }
    if rough {
        what.push(t!("行数为估计值").into());
    }
    Ok((ariadne_lang::clauses(&what), out))
}

impl Shelf {
    /// 第二个是行数准不准。
    fn new(db: &Arc<Db>, name: &str, view: bool, quick: bool) -> Option<(Shelf, bool)> {
        let table = quote(name);
        let heads: Vec<String> = db
            .ask(&format!("PRAGMA table_info({table})"), &[], 5000)
            .ok()?
            .rows()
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
            heads,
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
        for c in &self.heads[cols] {
            let c = quote(c);
            // 图片这类大块的数据只要个开头和大小。
            let text = if brief {
                format!("iif(typeof({c})='text',substr({c},1,{}),{c})", super::BRIEF)
            } else {
                c.clone()
            };
            s += &format!(
                "iif(typeof({c})='blob',substr({c},1,8),{text}),iif(typeof({c})='blob',length({c}),0),"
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
        &self.heads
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
