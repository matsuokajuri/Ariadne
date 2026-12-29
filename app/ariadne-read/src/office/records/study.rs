//! 统计软件的数据：SPSS、Stata、SAS、R。一份数据排成几张表：给人看的（编码换成它代表的字）、
//! 照文件里存的，和每个变量是什么。

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use super::{Datum, Kind, Records};
use crate::office::format::{days, full};

/// 从 `at` 起一段段读；不够了返回空。
#[derive(Clone)]
pub(super) struct Cut<'a> {
    pub b: &'a [u8],
    pub at: usize,
    pub big: bool,
}

impl<'a> Cut<'a> {
    pub fn new(b: &'a [u8], at: usize, big: bool) -> Cut<'a> {
        Cut { b, at, big }
    }

    pub fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let s = self.b.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(s)
    }

    fn some<const N: usize>(&mut self) -> Option<[u8; N]> {
        let mut s: [u8; N] = self.take(N)?.try_into().ok()?;
        if self.big {
            s.reverse();
        }
        Some(s)
    }

    pub fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    pub fn u16(&mut self) -> Option<u16> {
        self.some().map(u16::from_le_bytes)
    }
    pub fn u32(&mut self) -> Option<u32> {
        self.some().map(u32::from_le_bytes)
    }
    pub fn i32(&mut self) -> Option<i32> {
        self.some().map(i32::from_le_bytes)
    }
    pub fn u64(&mut self) -> Option<u64> {
        self.some().map(u64::from_le_bytes)
    }
    pub fn f64(&mut self) -> Option<f64> {
        self.some().map(f64::from_le_bytes)
    }
}

/// 一格里存着的。
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Stored {
    Number(f64),
    /// 缺失值；有的软件分好几种，`.a` 到 `.z`。
    Gone(char),
    Text(String),
    Bytes(Vec<u8>, u64),
    /// 不是一个值，只说它是什么。
    Told(String),
}

/// 一行行的数据从哪儿来。
pub(super) trait Rows: Send + Sync {
    fn count(&self) -> u64;
    fn read(&self, from: u64, n: usize, cols: Range<usize>) -> Vec<Vec<Stored>>;
}

/// 数字按什么样子写。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Show {
    #[default]
    Plain,
    /// 几位小数。
    Fixed(u8),
    Comma(u8),
    /// 千位用点、小数用逗号。
    Dot(u8),
    Money(u8),
    /// 存着的已经是百分数（SPSS），或者要乘一百（SAS）。
    Percent(u8, bool),
    /// 从某一天数起，一天多少个单位；写到哪一级。
    Date(Since, Upto),
    /// 一秒多少个单位的时长。
    Time(f64),
    /// Stata 从 1960 年数起的第几个月、季度、半年、星期。
    Count(Upto),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Since {
    /// 从 1970 年 1 月 1 日起的第几天。
    pub day: i64,
    /// 一天多少个单位。
    pub per: f64,
}

impl Since {
    pub fn new((y, m, d): (i64, u32, u32), per: f64) -> Since {
        Since {
            day: days(y, m, d),
            per,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Upto {
    Second,
    Day,
    Week,
    Month,
    Quarter,
    Half,
}

fn grouped(v: f64, places: u8, thousand: char, point: char) -> String {
    let s = format!("{:.*}", usize::from(places), v.abs());
    let (whole, rest) = s.split_once('.').unwrap_or((&s, ""));
    let mut out = String::new();
    if v < 0.0 && s.bytes().any(|b| (b'1'..=b'9').contains(&b)) {
        out.push('-');
    }
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            out.push(thousand);
        }
        out.push(c);
    }
    if !rest.is_empty() {
        out.push(point);
        out.push_str(rest);
    }
    out
}

/// 一天里的第几秒，零头写到毫秒。
fn clock(s: f64) -> String {
    let ms = (s * 1000.0).round() as i64;
    let (s, ms) = (ms / 1000, ms % 1000);
    let mut out = format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60);
    if ms > 0 {
        out.push_str(format!(".{ms:03}").trim_end_matches('0'));
    }
    out
}

impl Show {
    /// 是不是日期、时间：写出来是字，不当数字加。
    fn is_date(self) -> bool {
        matches!(self, Show::Date(..) | Show::Time(_) | Show::Count(_))
    }

    fn write(self, v: f64) -> String {
        if !v.is_finite() || v.abs() > 1e15 {
            return full(v);
        }
        match self {
            Show::Plain => full(v),
            Show::Fixed(n) => format!("{v:.*}", usize::from(n)),
            Show::Comma(n) => grouped(v, n, ',', '.'),
            Show::Dot(n) => grouped(v, n, '.', ','),
            Show::Money(n) => {
                let s = grouped(v.abs(), n, ',', '.');
                format!("{}${s}", if v < 0.0 { "-" } else { "" })
            }
            Show::Percent(n, times) => {
                let v = if times { v * 100.0 } else { v };
                format!("{v:.*}%", usize::from(n))
            }
            Show::Date(since, upto) => {
                let at = v / since.per;
                if at.abs() > 4e6 {
                    return full(v);
                }
                let day = at.floor();
                let date = day as i64 + since.day;
                let (y, m, d) = crate::office::format::civil(date);
                match upto {
                    Upto::Second => {
                        let s = (v - day * since.per) * 86_400.0 / since.per;
                        format!("{y:04}-{m:02}-{d:02} {}", clock(s.min(86_399.999)))
                    }
                    Upto::Day => format!("{y:04}-{m:02}-{d:02}"),
                    Upto::Month => format!("{y:04}-{m:02}"),
                    Upto::Quarter => format!("{y:04} Q{}", (m - 1) / 3 + 1),
                    Upto::Half => format!("{y:04} H{}", (m - 1) / 6 + 1),
                    // 这几个软件都从一月一日起，七天一周。
                    Upto::Week => format!("{y:04} W{:02}", (date - days(y, 1, 1)) / 7 + 1),
                }
            }
            Show::Time(per) => {
                let s = v / per;
                format!("{}{}", if s < 0.0 { "-" } else { "" }, clock(s.abs()))
            }
            Show::Count(upto) => {
                let v = v.floor() as i64;
                let year = |n: i64| (1960 + v.div_euclid(n), v.rem_euclid(n) + 1);
                match upto {
                    Upto::Week => {
                        let (y, n) = year(52);
                        format!("{y:04} W{n:02}")
                    }
                    Upto::Quarter => {
                        let (y, n) = year(4);
                        format!("{y:04} Q{n}")
                    }
                    Upto::Half => {
                        let (y, n) = year(2);
                        format!("{y:04} H{n}")
                    }
                    _ => {
                        let (y, n) = year(12);
                        format!("{y:04}-{n:02}")
                    }
                }
            }
        }
    }
}

/// 编码代表什么：1 是男，2 是女。
#[derive(Debug, Default)]
pub(super) struct Names {
    pub list: Vec<(Stored, String)>,
    numbers: HashMap<u64, usize>,
    texts: HashMap<String, usize>,
    gone: HashMap<char, usize>,
}

/// 0 和 -0 是一个数。
fn bits(v: f64) -> u64 {
    (v + 0.0).to_bits()
}

impl Names {
    pub fn new(list: Vec<(Stored, String)>) -> Names {
        let mut n = Names::default();
        for (i, (v, _)) in list.iter().enumerate() {
            match v {
                Stored::Number(v) => n.numbers.insert(bits(*v), i),
                Stored::Text(t) => n.texts.insert(t.clone(), i),
                Stored::Gone(c) => n.gone.insert(*c, i),
                _ => None,
            };
        }
        n.list = list;
        n
    }

    pub fn get(&self, v: &Stored) -> Option<&str> {
        let i = match v {
            Stored::Number(v) => self.numbers.get(&bits(*v)),
            Stored::Text(t) => self.texts.get(t),
            Stored::Gone(c) => self.gone.get(c),
            _ => None,
        }?;
        Some(&self.list[*i].1)
    }
}

/// 一列。
#[derive(Clone, Debug, Default)]
pub(super) struct Variable {
    pub name: String,
    /// 说明：问卷里的题目。
    pub label: String,
    pub kind: String,
    /// 文件里写的格式。
    pub form: String,
    pub show: Show,
    pub names: Option<Arc<Names>>,
    /// 哪些值算没有回答。
    pub missing: String,
}

pub(super) fn number_kind() -> String {
    t!("数字").to_owned()
}

/// 文字，最多多少字节。
pub(super) fn text_kind(len: usize) -> String {
    tf!("文字（{n}）", n = len)
}

fn gone(c: char) -> Datum {
    Datum::faint(if c == '.' {
        ".".to_owned()
    } else if c == 'N' {
        // R 的缺失值。
        "NA".to_owned()
    } else {
        format!(".{c}")
    })
}

/// `whole` 是给内容栏、查找和复制的：小数不按格式舍去。
fn datum(v: Stored, show: Show, whole: bool) -> Datum {
    match v {
        Stored::Number(n) => {
            let text = show.write(n);
            if show.is_date() {
                return Datum::text(text);
            }
            let kept = match show {
                Show::Fixed(d) => format!("{n:.*}", usize::from(d)).parse() == Ok(n),
                _ => true,
            };
            Datum {
                text: if whole && !kept { full(n) } else { text },
                kind: Kind::Number(n),
            }
        }
        Stored::Gone(c) => gone(c),
        Stored::Text(t) => Datum::text(t),
        Stored::Bytes(head, len) => Datum::bytes(&head, len),
        Stored::Told(t) => Datum::faint(t),
    }
}

/// 一个值写出来是什么。
pub(super) fn told(v: Stored, show: Show) -> String {
    datum(v, show, true).text
}

/// 数据那一张：`named` 时编码换成它代表的字。
struct Data {
    rows: Arc<dyn Rows>,
    heads: Vec<String>,
    columns: Arc<[Variable]>,
    named: bool,
}

impl Records for Data {
    fn heads(&self) -> &[String] {
        &self.heads
    }

    fn count(&self) -> u64 {
        self.rows.count()
    }

    fn read(&self, from: u64, n: usize, cols: Range<usize>, brief: bool) -> Vec<Vec<Datum>> {
        let columns = &self.columns[cols.clone()];
        let rows = self.rows.read(from, n, cols).into_iter();
        rows.map(|r| {
            let cells = r.into_iter().zip(columns);
            cells
                .map(|(v, c)| {
                    let name = c.names.as_ref().filter(|_| self.named);
                    match name.and_then(|n| n.get(&v)) {
                        Some(t) => Datum::text(t),
                        None => datum(v, c.show, !brief),
                    }
                })
                .collect()
        })
        .collect()
    }
}

/// 都在内存里的一张小表。
pub(super) struct Listed {
    pub heads: Vec<String>,
    pub rows: Vec<Vec<Datum>>,
}

impl Records for Listed {
    fn heads(&self) -> &[String] {
        &self.heads
    }
    fn count(&self) -> u64 {
        self.rows.len() as u64
    }
    fn read(&self, from: u64, n: usize, cols: Range<usize>, _: bool) -> Vec<Vec<Datum>> {
        let from = (from as usize).min(self.rows.len());
        let rows = self.rows[from..].iter().take(n);
        rows.map(|r| r[cols.clone()].to_vec()).collect()
    }
}

/// 一格里最多写这么多个编码的意思。
const MANY: usize = 200;

/// 每个变量是什么。
fn about(columns: &[Variable]) -> Listed {
    let codes = |c: &Variable| {
        let Some(n) = &c.names else {
            return String::new();
        };
        let mut all: Vec<String> = (n.list.iter().take(MANY))
            .map(|(v, t)| format!("{} = {t}", datum(v.clone(), Show::Plain, true).text))
            .collect();
        if n.list.len() > MANY {
            all.push("…".into());
        }
        all.join("; ")
    };
    let every: Vec<[String; 6]> = (columns.iter())
        .map(|c| {
            [
                c.name.clone(),
                c.label.clone(),
                c.kind.clone(),
                c.form.clone(),
                codes(c),
                c.missing.clone(),
            ]
        })
        .collect();
    let heads = [
        t!("名称"),
        t!("说明"),
        t!("类型"),
        t!("格式"),
        t!("值标签"),
        t!("缺失值"),
    ];
    // 哪一列都没写的不列；名称和类型总有。
    let keep: Vec<usize> = (0..heads.len())
        .filter(|i| every.iter().any(|r| !r[*i].is_empty()))
        .collect();
    Listed {
        heads: keep.iter().map(|i| heads[*i].to_owned()).collect(),
        rows: (every.iter())
            .map(|r| keep.iter().map(|i| Datum::text(&*r[*i])).collect())
            .collect(),
    }
}

pub(super) type Sheets = Vec<(String, Box<dyn Records>)>;

/// 一份数据的几张表。`name` 是数据那一张的名字。
pub(super) fn sheets(name: String, rows: Arc<dyn Rows>, columns: Vec<Variable>) -> Sheets {
    let columns: Arc<[Variable]> = columns.into();
    let heads: Vec<String> = columns.iter().map(|c| c.name.clone()).collect();
    let data = |named| Data {
        rows: Arc::clone(&rows),
        heads: heads.clone(),
        columns: Arc::clone(&columns),
        named,
    };
    let mut out: Sheets = vec![(name, Box::new(data(true)))];
    if columns.iter().any(|c| c.names.is_some()) {
        out.push((t!("原始值").into(), Box::new(data(false))));
    }
    out.push((t!("变量").into(), Box::new(about(&columns))));
    out
}

/// 一列列读进内存的数据。
pub(super) struct Held {
    pub columns: Vec<Vec<Stored>>,
}

impl Rows for Held {
    fn count(&self) -> u64 {
        self.columns.iter().map(Vec::len).max().unwrap_or(0) as u64
    }

    fn read(&self, from: u64, n: usize, cols: Range<usize>) -> Vec<Vec<Stored>> {
        let to = self.count().min(from.saturating_add(n as u64));
        let cols = &self.columns[cols];
        let one = |c: &Vec<Stored>, i: u64| c.get(i as usize).cloned();
        (from..to)
            .map(|i| {
                let row = cols.iter().map(|c| one(c, i));
                row.map(|v| v.unwrap_or(Stored::Text(String::new())))
                    .collect()
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
