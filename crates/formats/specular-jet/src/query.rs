//! Saved queries: the SQL that Access shows, put together from the parts that the system table
//! `MSysQueries` keeps of each.
//!
//! What the parts mean follows jetdb 0.4.0 (MIT OR Apache-2.0,
//! <https://github.com/dominion525/jetdb>); the form of the text was compared with that of the
//! engines themselves.

use crate::MAX_TEXTS;
use crate::pages::Pages;
use crate::table::Table;
use crate::value::Value;

/// A saved query.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Query {
    pub name: String,
    /// Not shown by default, such as the source of a form's list.
    pub hidden: bool,
    /// The SQL, on lines; `None` when a part of the query is damaged or not known.
    pub sql: Option<String>,
}

/// A part of a query.
#[derive(Default)]
pub(crate) struct Row {
    pub query: i32,
    order: Vec<u8>,
    /// What the part is.
    part: i64,
    flag: i64,
    extra: i64,
    name1: Option<String>,
    name2: Option<String>,
    expression: Option<String>,
    damaged: bool,
}

const TYPE: i64 = 1;
const PARAMETER: i64 = 2;
const OPTIONS: i64 = 3;
const SOURCE: i64 = 4;
const TABLE: i64 = 5;
const COLUMN: i64 = 6;
const JOIN: i64 = 7;
const WHERE: i64 = 8;
const GROUP: i64 = 9;
const HAVING: i64 = 10;
const ORDER: i64 = 11;
/// The parts that open and close a query say nothing, nor do the ones that lead to queries that
/// the engine made out of this one and back.
const FIRST: i64 = 0;
const DERIVED: i64 = 12;
const ORIGIN: i64 = 13;
const LAST: i64 = 255;

// Options.
const ALL_COLUMNS: i64 = 1;
const DISTINCT: i64 = 2;
const OWNER: i64 = 4;
const DISTINCT_ROW: i64 = 8;
const TOP: i64 = 16;
const PERCENT: i64 = 32;

/// Flag of a column of an `INSERT` that is a value.
const VALUE: i64 = 0x8000;

/// Joins nest; Access allows 32 tables.
const MOST_JOINS: usize = 128;

/// The parts of all queries, sorted by query; `None` when some can't be read, as it is not
/// known whose they are.
pub(crate) fn rows(p: Pages<'_>, t: &Table) -> Option<Vec<Row>> {
    let [query, part, flag] = ["ObjectId", "Attribute", "Flag"].map(|n| t.column(n));
    let [order, name1, name2, expression, extra] =
        ["Order", "Name1", "Name2", "Expression", "LvExtra"].map(|n| t.column(n));
    let mut all = Vec::new();
    let mut left = MAX_TEXTS;
    for n in 0..t.rows() {
        let row = t.row(p, n)?;
        let mut damaged = false;
        let mut value = |i: Option<usize>| {
            let mut v = i.map_or(Value::Null, |i| row.value(p, &t.columns[i], left));
            // What is too much is not read again for every part.
            let after = left.checked_sub(v.size());
            left = after.unwrap_or(0);
            if after.is_none() {
                v = Value::Damaged;
            }
            damaged |= matches!(v, Value::Damaged | Value::Cut { .. });
            v
        };
        let int = |v: Value| v.int().unwrap_or_default();
        let text = |v: Value| {
            let s = v.text()?.trim_end_matches('\0');
            (!s.is_empty()).then(|| s.to_owned())
        };
        all.push(Row {
            query: i32::try_from(value(query).int()?).ok()?,
            order: match value(order) {
                Value::Bytes(b) => b,
                _ => Vec::new(),
            },
            part: value(part).int()?,
            flag: int(value(flag)),
            extra: int(value(extra)),
            name1: text(value(name1)),
            name2: text(value(name2)),
            expression: text(value(expression)),
            damaged,
        });
    }
    all.sort_by(|a, b| (a.query, &a.order).cmp(&(b.query, &b.order)));
    Some(all)
}

/// The SQL of the query made of `parts`; `None` when not all of it can be told.
pub(crate) fn sql(parts: &[Row]) -> Option<String> {
    let q = Parts(parts);
    let kind = q.one(TYPE);
    let kind_flag = kind.map_or(1, |r| r.flag);
    let values = q.all(COLUMN).any(|r| r.flag & VALUE != 0);
    // What the text is made of: with any other part it would not be the whole query.
    let (used, options): (&[i64], _) = match kind_flag {
        3 if values => (&[PARAMETER, COLUMN, WHERE], OWNER),
        4 => (
            &[PARAMETER, SOURCE, TABLE, COLUMN, JOIN, WHERE],
            OWNER | DISTINCT_ROW,
        ),
        7 | 8 => (&[], 0),
        9 => (&[PARAMETER, TABLE, ORDER], OWNER | DISTINCT | ALL_COLUMNS),
        _ => (
            &[
                PARAMETER, SOURCE, TABLE, COLUMN, JOIN, WHERE, GROUP, HAVING, ORDER,
            ],
            OWNER | DISTINCT_ROW | DISTINCT | ALL_COLUMNS | TOP | PERCENT,
        ),
    };
    let known = |r: &Row| {
        !r.damaged
            && (matches!(r.part, FIRST | TYPE | OPTIONS | DERIVED | ORIGIN | LAST)
                || used.contains(&r.part))
    };
    if parts.is_empty() || !parts.iter().all(known) || q.options() & !options != 0 {
        return None;
    }
    if matches!(kind_flag, 7 | 8) {
        // Definitions of tables, and what a server is to be asked, are kept as they are.
        return kind?.expression.clone();
    }
    let mut lines = Vec::new();
    let parameters: Vec<_> = q.all(PARAMETER).map(parameter).collect::<Option<_>>()?;
    if !parameters.is_empty() {
        lines.push(format!("PARAMETERS {};", parameters.join(", ")));
    }
    // The table that rows go to.
    let target = || {
        let k = kind?;
        let name = quoted(k.name1.as_deref()?);
        Some(match (&k.name2, &k.expression) {
            (None, Some(source)) => format!("[{source}].{name}"),
            _ => name,
        })
    };
    // The file it is in.
    let target_file = || match kind.map(|k| (&k.name2, &k.expression)) {
        Some((Some(file), source)) => outside(Some(file), source.as_deref()),
        _ => String::new(),
    };
    let any = |_: &Row| true;
    match kind_flag {
        0 | 1 => q.select(&mut lines, "SELECT ", "", any)?,
        2 => {
            let into = format!(" INTO {}{}", target()?, target_file());
            q.select(&mut lines, "SELECT ", &into, any)?;
        }
        3 => {
            let names = q.all(COLUMN).filter_map(|r| r.name2.as_deref());
            let names: Vec<_> = names.map(column).collect();
            let names = match &names[..] {
                [] => String::new(),
                names => format!(" ( {} )", names.join(", ")),
            };
            lines.push(format!("INSERT INTO {}{names}{}", target()?, target_file()));
            if values {
                let values = q.all(COLUMN).map(|r| r.expression.as_deref());
                let values: Vec<_> = values.collect::<Option<_>>()?;
                lines.push(format!("VALUES ({})", values.join(", ")));
                q.clause(&mut lines, "WHERE", WHERE)?;
            } else {
                q.select(&mut lines, "SELECT ", "", any)?;
            }
        }
        4 => {
            let set = q.all(COLUMN).map(|r| {
                let name = column(r.name2.as_deref()?);
                Some(format!("{name} = {}", r.expression.as_deref()?))
            });
            let set: Vec<_> = set.collect::<Option<_>>()?;
            let distinct = if q.options() & DISTINCT_ROW != 0 {
                "DISTINCTROW "
            } else {
                ""
            };
            let set = set.join(", ");
            lines.push(format!("UPDATE {distinct}{} SET {set}", q.from()?));
            q.clause(&mut lines, "WHERE", WHERE)?;
        }
        5 => {
            let what = if q.all(COLUMN).next().is_none() && q.options() & ALL_COLUMNS == 0 {
                "DELETE *"
            } else {
                "DELETE "
            };
            q.select(&mut lines, what, "", any)?;
        }
        6 => {
            let part = |of: fn(i64) -> bool| q.all(COLUMN).find(move |r| of(r.flag));
            let value = part(|f| f & 3 == 0)?;
            lines.push(format!("TRANSFORM {}", named(value)?));
            q.select(&mut lines, "SELECT ", "", |r| r.flag & 2 != 0)?;
            let across = part(|f| f & 1 != 0)?.expression.as_deref()?;
            lines.push(format!("PIVOT {across}"));
        }
        9 => {
            let half = |name| {
                let mut tables = q.all(TABLE);
                let t = tables.find(|r| r.name2.as_deref() == Some(name))?;
                Some(t.expression.as_deref()?.trim())
            };
            // Here the option means that rows are not repeated.
            let all = if q.options() & DISTINCT == 0 {
                "ALL "
            } else {
                ""
            };
            lines.push(half("X7YZ_____1")?.into());
            lines.push(format!("UNION {all}{}", half("X7YZ_____2")?));
            q.order(&mut lines)?;
        }
        _ => return None,
    }
    if q.options() & OWNER != 0 {
        lines.push("WITH OWNERACCESS OPTION".into());
    }
    Some(lines.join("\n") + ";")
}

struct Parts<'a>(&'a [Row]);

impl<'a> Parts<'a> {
    fn all(&self, part: i64) -> impl Iterator<Item = &'a Row> + use<'a> {
        self.0.iter().filter(move |r| r.part == part)
    }

    fn one(&self, part: i64) -> Option<&'a Row> {
        self.all(part).next()
    }

    fn options(&self) -> i64 {
        self.one(OPTIONS).map_or(0, |r| r.flag)
    }

    /// The lines from `SELECT` to `ORDER BY`, with the columns and groups that `shown` picks.
    fn select(
        &self,
        lines: &mut Vec<String>,
        verb: &str,
        into: &str,
        shown: fn(&Row) -> bool,
    ) -> Option<()> {
        let options = self.options();
        let mut line = String::from(verb);
        if options & DISTINCT != 0 {
            line.push_str("DISTINCT ");
        }
        if options & DISTINCT_ROW != 0 {
            line.push_str("DISTINCTROW ");
        }
        if options & TOP != 0 {
            line.push_str("TOP ");
            line.push_str(self.one(OPTIONS)?.name1.as_deref()?);
            line.push_str(if options & PERCENT != 0 {
                " PERCENT "
            } else {
                " "
            });
        }
        let columns = self.all(COLUMN).filter(|r| shown(r)).map(named);
        let mut columns: Vec<_> = columns.collect::<Option<_>>()?;
        if options & ALL_COLUMNS != 0 {
            columns.push("*".into());
        }
        if columns.is_empty() && !verb.ends_with('*') {
            return None;
        }
        line.push_str(&columns.join(", "));
        line.push_str(into);
        lines.push(line);
        if self.one(TABLE).is_some() {
            lines.push(format!("FROM {}", self.from()?));
        }
        self.clause(lines, "WHERE", WHERE)?;
        let groups = self.all(GROUP).filter(|r| shown(r));
        let groups: Vec<_> = groups
            .map(|r| r.expression.as_deref())
            .collect::<Option<_>>()?;
        if !groups.is_empty() {
            lines.push(format!("GROUP BY {}", groups.join(", ")));
        }
        self.clause(lines, "HAVING", HAVING)?;
        self.order(lines)
    }

    fn clause(&self, lines: &mut Vec<String>, word: &str, part: i64) -> Option<()> {
        if let Some(r) = self.one(part) {
            lines.push(format!("{word} {}", r.expression.as_deref()?));
        }
        Some(())
    }

    fn order(&self, lines: &mut Vec<String>) -> Option<()> {
        let keys = self.all(ORDER).map(|r| {
            let down = r
                .name1
                .as_deref()
                .is_some_and(|n| n.starts_with(['d', 'D']));
            let down = if down { " DESC " } else { "" };
            Some(format!("{}{down}", r.expression.as_deref()?))
        });
        let keys: Vec<_> = keys.collect::<Option<_>>()?;
        if !keys.is_empty() {
            lines.push(format!("ORDER BY {}", keys.join(", ").trim_end()));
        }
        Some(())
    }

    /// The tables, how they are joined, and the file they are in.
    fn from(&self) -> Option<String> {
        let mut sources = Vec::new();
        for r in self.all(TABLE) {
            let alias = r.name2.as_deref();
            let sql = match (&r.name1, &r.expression) {
                (Some(name), None) => quoted(name),
                (Some(name), Some(file)) => format!("[{file}].{}", quoted(name)),
                (None, Some(query)) => format!("({})", query.trim().trim_end_matches(';')),
                (None, None) => return None,
            };
            sources.push(Tables::One {
                name: alias.or(r.name1.as_deref())?,
                sql: match alias {
                    Some(a) => format!("{sql} AS {}", quoted(a)),
                    None => sql,
                },
            });
        }
        if self.all(JOIN).count() > MOST_JOINS {
            return None;
        }
        for r in self.all(JOIN) {
            let (a, b) = (r.name1.as_deref()?, r.name2.as_deref()?);
            let on = r.expression.as_deref()?;
            let find = |s: &[Tables<'_>], name| s.iter().position(|t| t.has(name));
            let (i, j) = (find(&sources, a)?, find(&sources, b)?);
            if i == j {
                sources.get_mut(i)?.also(a, b, r.flag, on)?;
                continue;
            }
            // The place of the later one is taken by the join.
            let left = std::mem::replace(&mut sources[i], Tables::GONE);
            let right = std::mem::replace(&mut sources[j], Tables::GONE);
            sources[i.max(j)] = Tables::Joined {
                sides: Box::new([left, right]),
                kind: r.flag,
                on: vec![on],
            };
            sources.remove(i.min(j));
        }
        sources.sort_by_key(|t| matches!(t, Tables::Joined { .. }));
        let all = sources.iter().map(|t| t.sql(true));
        let all: Vec<_> = all.collect::<Option<_>>()?;
        let source = self.one(SOURCE).map(|r| {
            let (file, kind) = (r.name1.as_deref(), r.expression.as_deref());
            outside(file, kind)
        });
        Some(all.join(", ") + &source.unwrap_or_default())
    }
}

/// A table, or tables joined to one.
enum Tables<'a> {
    One {
        name: &'a str,
        sql: String,
    },
    Joined {
        sides: Box<[Tables<'a>; 2]>,
        kind: i64,
        on: Vec<&'a str>,
    },
}

impl<'a> Tables<'a> {
    const GONE: Self = Tables::One {
        name: "",
        sql: String::new(),
    };

    fn has(&self, table: &str) -> bool {
        match self {
            Tables::One { name, .. } => name.eq_ignore_ascii_case(table),
            Tables::Joined { sides, .. } => sides.iter().any(|s| s.has(table)),
        }
    }

    /// Adds a condition to the innermost join that has both tables.
    fn also(&mut self, a: &str, b: &str, kind: i64, condition: &'a str) -> Option<()> {
        let Tables::Joined {
            sides,
            kind: of,
            on,
        } = self
        else {
            return None;
        };
        if let Some(side) = sides.iter_mut().find(|s| s.has(a) && s.has(b)) {
            return side.also(a, b, kind, condition);
        }
        // The engine writes them in this order.
        on.insert(0, condition);
        (*of == kind).then_some(())
    }

    fn sql(&self, outermost: bool) -> Option<String> {
        let (sides, kind, on) = match self {
            Tables::One { sql, .. } => return Some(sql.clone()),
            Tables::Joined { sides, kind, on } => (sides, kind, on),
        };
        let word = match kind {
            1 => "INNER",
            2 => "LEFT",
            3 => "RIGHT",
            _ => return None,
        };
        let on = match &on[..] {
            [one] => (*one).into(),
            all => format!("({})", all.join(") AND (")),
        };
        let (left, right) = (sides[0].sql(false)?, sides[1].sql(false)?);
        let join = format!("{left} {word} JOIN {right} ON {on}");
        Some(if outermost { join } else { format!("({join})") })
    }
}

/// `expression AS name`.
fn named(r: &Row) -> Option<String> {
    let e = r.expression.as_deref()?;
    Some(match &r.name1 {
        Some(name) => format!("{e} AS {}", quoted(name)),
        None => e.into(),
    })
}

/// ` IN 'file' [kind]`, for tables in another file.
fn outside(file: Option<&str>, kind: Option<&str>) -> String {
    let file = file.unwrap_or_default();
    match kind {
        Some(kind) => format!(" IN '{file}' [{kind}]"),
        None => format!(" IN '{file}'"),
    }
}

fn parameter(r: &Row) -> Option<String> {
    let kind = match r.flag {
        0 => "Value",
        1 => "Bit",
        2 => "Byte",
        3 => "Short",
        4 => "Long",
        5 => "Currency",
        6 => "IEEESingle",
        7 => "IEEEDouble",
        8 => "DateTime",
        9 => "Binary",
        10 => "Text",
        11 => "LongBinary",
        12 => "LongText",
        15 => "Guid",
        _ => return None,
    };
    let size = match r.extra {
        _ if r.flag != 10 => String::new(),
        0 => " ( 255 )".into(),
        n => format!(" ( {n} )"),
    };
    Some(format!("{} {kind}{size}", quoted(r.name1.as_deref()?)))
}

/// A name in brackets, when it needs them.
fn quoted(name: &str) -> String {
    let odd = |c: char| c.is_ascii() && !c.is_ascii_alphanumeric() && c != '_';
    let mut words = RESERVED.split_ascii_whitespace();
    if name.starts_with('[') || !name.contains(odd) && !words.any(|w| w.eq_ignore_ascii_case(name))
    {
        name.into()
    } else {
        format!("[{name}]")
    }
}

/// `table.column`, each in brackets when it needs them.
fn column(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((table, column)) if !name.starts_with('[') => {
            format!("{}.{}", quoted(table), quoted(column))
        }
        _ => quoted(name),
    }
}

/// The words that the engine puts in brackets when they are names.
const RESERVED: &str = "\
ABSOLUTE ACTION ADD ADMINDB ALL ALLOCATE ALPHANUMERIC ALTER AND ANY ARE AS ASC ASSERTION AT \
AUTHORIZATION AUTOINCREMENT AVG BAND BEGIN BETWEEN BIGINT BINARY BIT BIT_LENGTH BNOT BOR BOTH \
BXOR BY BYTE CASCADE CASCADED CASE CAST CATALOG CHAR CHARACTER CHARACTER_LENGTH CHAR_LENGTH \
CHECK CLOSE CLUSTERED COALESCE COLLATE COLLATION COLUMN COMMIT COMP COMPRESSION CONNECT \
CONNECTION CONSTRAINT CONSTRAINTS CONTAINER CONTAINS CONTINUE CONVERT CORRESPONDING COUNT \
COUNTER CREATE CREATEDB CROSS CURRENCY CURRENT CURRENT_DATE CURRENT_TIME CURRENT_TIMESTAMP \
CURRENT_USER CURSOR DATABASE DATE DATETIME DATETIME2 DAY DEALLOCATE DEC DECIMAL DECLARE DEFAULT \
DEFERRABLE DEFERRED DELETE DESC DESCRIBE DESCRIPTOR DIAGNOSTICS DISALLOW DISCONNECT DISTINCT \
DISTINCTROW DOMAIN DOUBLE DROP ELSE END ESCAPE EXCEPT EXCEPTION EXCLUSIVECONNECT EXEC EXECUTE \
EXISTS EXTERNAL EXTRACT FALSE FETCH FIRST FLOAT FLOAT4 FLOAT8 FOR FOREIGN FOUND FROM FULL \
GENERAL GET GLOBAL GO GOTO GRANT GROUP GUID HAVING HOUR IDENTITY IEEEDOUBLE IEEESINGLE IGNORE \
IMAGE IMMEDIATE IN INDEX INDICATOR INHERITABLE INITIALLY INNER INPUT INSENSITIVE INSERT INT \
INTEGER INTEGER1 INTEGER2 INTEGER4 INTERSECT INTERVAL INTO IS ISOLATION JOIN KEY LANGUAGE LAST \
LEADING LEFT LEVEL LIKE LOCAL LOGICAL LOGICAL1 LONG LONGBINARY LONGCHAR LONGTEXT LOWER MATCH \
MAX MEMO MIN MINUTE MODULE MONEY MONTH NAMES NATIONAL NATURAL NCHAR NEXT NO NONCLUSTERED NOT \
NOTE NTEXT NULL NULLIF NUMBER NUMERIC NVARCHAR OBJECT OCTET_LENGTH OF OLEOBJECT ON ONLY OPEN \
OPTION OR ORDER OUTER OUTPUT OVERLAPS OWNERACCESS PAD PARAMETERS PARTIAL PASSWORD PERCENT PIVOT \
POSITION PRECISION PREPARE PRESERVE PRIMARY PRIOR PRIVILEGES PROC PROCEDURE PUBLIC READ REAL \
REFERENCES RELATIVE REPLICATION RESTRICT REVOKE RIGHT ROLLBACK ROWGUIDCOL ROWS SCHEMA SCROLL \
SECOND SECTION SELECT SELECTSCHEMA SELECTSECURITY SESSION SESSION_USER SET SHORT SINGLE SIZE \
SMALLDATETIME SMALLINT SMALLMONEY SOME SPACE SQL SQLCODE SQLERROR SQLSTATE STRING SUBSTRING SUM \
SYSNAME SYSTEM_USER TABLE TABLEID TEMPORARY TEXT THEN TIME TIMESTAMP TIMEZONE_HOUR \
TIMEZONE_MINUTE TINYINT TO TOP TRAILING TRANSACTION TRANSFORM TRANSLATE TRANSLATION TRIM TRUE \
UNION UNIQUE UNIQUEIDENTIFIER UNKNOWN UPDATE UPDATEIDENTITY UPDATEOWNER UPDATESECURITY UPPER \
USAGE USER USING VALUE VALUES VARBINARY VARCHAR VARYING VIEW WHEN WHENEVER WHERE WITH WORK \
WRITE YEAR YESNO ZONE";

#[cfg(test)]
mod tests {
    use super::*;

    fn part(part: i64, flag: i64, name1: &str, name2: &str, expression: &str) -> Row {
        let some = |s: &str| (!s.is_empty()).then(|| s.to_owned());
        Row {
            part,
            flag,
            name1: some(name1),
            name2: some(name2),
            expression: some(expression),
            ..Row::default()
        }
    }

    #[test]
    fn names() {
        assert_eq!(quoted("Type1"), "Type1");
        assert_eq!(quoted("\u{540d}\u{524d}"), "\u{540d}\u{524d}");
        assert_eq!(quoted("Order"), "[Order]");
        assert_eq!(quoted("two words"), "[two words]");
        assert_eq!(quoted("[Lowest id]"), "[Lowest id]");
        assert_eq!(column("My T.date"), "[My T].[date]");
        assert_eq!(column("[a].[b c]"), "[a].[b c]");
    }

    #[test]
    fn joins() {
        let on = |a: &str, b: &str, kind| part(JOIN, kind, a, b, &format!("{a}.x = {b}.x"));
        let tables = ["a", "b", "c", "d"].map(|n| part(TABLE, 0, "T", n, ""));
        let mut parts: Vec<_> = tables.into();
        parts.push(part(COLUMN, 0, "", "", "a.x"));
        parts.extend([
            on("a", "b", 1),
            on("c", "d", 2),
            on("b", "c", 1),
            on("a", "b", 1),
        ]);
        assert_eq!(
            sql(&parts).unwrap(),
            "SELECT a.x\nFROM (T AS a INNER JOIN T AS b ON (a.x = b.x) AND (a.x = b.x)) \
             INNER JOIN (T AS c LEFT JOIN T AS d ON c.x = d.x) ON b.x = c.x;"
        );
        // A join of a table that is not there.
        parts.push(on("a", "e", 1));
        assert_eq!(sql(&parts), None);
    }

    #[test]
    fn what_is_not_known() {
        let mut parts = vec![part(TABLE, 0, "T", "", ""), part(OPTIONS, 1, "", "", "")];
        assert_eq!(sql(&parts).unwrap(), "SELECT *\nFROM T;");
        parts.push(part(77, 0, "", "", ""));
        assert_eq!(sql(&parts), None);
        parts.pop();
        parts[0].damaged = true;
        assert_eq!(sql(&parts), None);
        assert_eq!(sql(&[]), None);
        // An unknown kind of query, and options that are not known.
        assert_eq!(sql(&[part(TYPE, 42, "", "", "")]), None);
        assert_eq!(
            sql(&[
                part(TABLE, 0, "T", "", ""),
                part(OPTIONS, 0x400, "", "", "")
            ]),
            None
        );
    }
}
