//! Prism 10 起的 `.prism`：一个压缩包，说明是 JSON，数据是没有表头的 CSV。
//! 每张数据表、每张算好的结果表和实验说明各一张工作表；图是它自己的二进制，读不了。

use std::sync::Arc;

use ariadne_lang::{aside, clauses, t, tf};
use serde_json::Value;
use specular_core::Source;

use super::{Datum, Kind, Made, Records, extent};
use crate::office::xml::Package;

type Table = (Vec<String>, Vec<Vec<Datum>>);

pub fn open(source: &Arc<Source>, stem: &str) -> Option<Made> {
    let zip = Package::open(source.bytes().to_vec())?;
    let doc = json(&zip, "document.json")?;
    let lists = doc.get("sheets")?;
    let ids = |k: &str| -> Vec<&str> {
        let all = lists.get(k).and_then(Value::as_array);
        all.into_iter().flatten().filter_map(uid).collect()
    };
    let name = |id: &str, own: &Value| {
        let or = &doc["sheetAttributesMap"][id]["title"];
        said(&own["title"]).or_else(|| said(or))
    };
    let mut tables: Vec<(String, Table)> = Vec::new();
    for id in ids("data") {
        let Some(own) = json(&zip, &format!("data/sheets/{id}/sheet.json")) else {
            continue;
        };
        if let Some(t) = table(&zip, &own, false) {
            tables.push((name(id, &own).unwrap_or_else(|| stem.to_owned()), t));
        }
    }
    for id in ids("analyses") {
        let Some(own) = json(&zip, &format!("analyses/{id}/sheet.json")) else {
            continue;
        };
        let title = name(id, &own);
        for r in own["resultSheets"].as_array().into_iter().flatten() {
            let Some(v) = uid(r) else { continue };
            let Some(view) = json(&zip, &format!("analyses/{id}/result_sheets/{v}.json")) else {
                continue;
            };
            if view["isInternal"] == true || view["isVisible"] == false {
                continue;
            }
            let Some(sheet) = uid(&view["dataSheet"])
                .and_then(|d| json(&zip, &format!("data/sheets/{d}/sheet.json")))
            else {
                continue;
            };
            let part = said(&view["name"]).or_else(|| said(&r["title"]));
            if let Some(t) = table(&zip, &sheet, true) {
                let title = match (&title, part) {
                    (Some(a), Some(b)) => aside(a, &b),
                    (Some(a), None) => a.clone(),
                    (None, b) => b.unwrap_or_else(|| stem.to_owned()),
                };
                tables.push((title, t));
            }
        }
    }
    for id in ids("info") {
        if let Some(own) = json(&zip, &format!("info/{id}/sheet.json"))
            && let Some(t) = about(&own)
        {
            tables.push((name(id, &own).unwrap_or_else(|| stem.to_owned()), t));
        }
    }
    let (rows, columns) = tables.first().map(|t| (t.1.1.len(), t.1.0.len()))?;
    let what = match tables.len() {
        1 => extent("Prism", rows, columns),
        n => clauses(&["Prism", &tf!("{n} 张表", n = n)]),
    };
    let one = |(title, (heads, rows)): (String, Table)| {
        let heads: Vec<&str> = heads.iter().map(String::as_str).collect();
        let flat: Box<dyn Records> = Box::new(super::pairs::flat(&heads, rows));
        (title, flat)
    };
    let tables = tables.into_iter().map(one).collect();
    let mut told = Vec::new();
    let n = ids("graphs").len();
    if n > 0 {
        told.push(tf!("{n} 个图表未显示", n = n));
    }
    Some(Ok((what, tables, told)))
}

fn json(zip: &Package, path: &str) -> Option<Value> {
    serde_json::from_slice(&zip.read(path)?).ok()
}

/// 编号：有的直接写，有的放在 `uid` 里。
fn uid(v: &Value) -> Option<&str> {
    v.as_str().or_else(|| v.get("uid")?.as_str())
}

/// 文字：有的直接写，有的带着字体。
fn said(v: &Value) -> Option<String> {
    let s = v.as_str().or_else(|| v.get("string")?.as_str())?;
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    (!s.is_empty()).then_some(s)
}

/// 一组里的几列各是什么。
fn parts(format: &str, n: usize) -> Option<Vec<&'static str>> {
    let mean = t!("平均值");
    let all = match format {
        "y_sd_n" => vec![mean, "SD", "N"],
        "y_se_n" => vec![mean, "SEM", "N"],
        "y_cv_n" => vec![mean, "%CV", "N"],
        "y_sd" => vec![mean, "SD"],
        "y_se" => vec![mean, "SEM"],
        "y_cv" => vec![mean, "%CV"],
        "y_plus_minus" => vec![mean, t!("正误差"), t!("负误差")],
        "date_se" | "y_errorBar" => vec!["", t!("误差")],
        _ => return None,
    };
    (all.len() == n).then_some(all)
}

struct Column {
    head: String,
    /// 不在文件里、按起点和间隔算出来的横坐标。
    series: Option<(f64, f64)>,
    out: Vec<(usize, usize)>,
}

fn table(zip: &Package, sheet: &Value, result: bool) -> Option<Table> {
    let t = sheet.get("table")?;
    let raw = zip.read(&format!("data/tables/{}/data.csv", uid(t)?))?;
    let grid = split(&String::from_utf8_lossy(&raw));
    let mut columns: Vec<Column> = Vec::new();
    let mut add = |v: &Value, or: String| {
        let Some(id) = uid(v) else { return };
        let set = json(zip, &format!("data/sets/{id}.json")).unwrap_or_default();
        let name = said(&set["title"]).unwrap_or(or);
        let format = set["format"].as_str().unwrap_or_default();
        let own = set["replicates"].as_array();
        if format == "series" {
            let s = own.and_then(|r| r.first()).unwrap_or(&Value::Null);
            let of = |k: &str, or: f64| s[k].as_f64().unwrap_or(or);
            columns.push(Column {
                head: name,
                series: Some((of("startValue", 0.0), of("interval", 1.0))),
                out: Vec::new(),
            });
            return;
        }
        let ranges = set["replicate ranges"].as_array().into_iter().flatten();
        let wide = ranges.flat_map(spans).map(|r| r.1 + 1).max();
        let n = own.map(Vec::len).or(wide).unwrap_or(1).clamp(1, 4096);
        let parts = parts(format, n);
        for i in 0..n {
            let head = match &parts {
                _ if n == 1 => name.clone(),
                Some(p) if p[i].is_empty() => name.clone(),
                Some(p) => aside(&name, p[i]),
                None if name.is_empty() => name.clone(),
                None => aside(&name, (i + 1).to_string()),
            };
            let mut out = Vec::new();
            if let Some(r) = own.and_then(|r| r.get(i)) {
                excluded(&r["cellAttributes"], &mut out);
            }
            let series = None;
            columns.push(Column { head, series, out });
        }
    };
    let or = |s: &str| if result { String::new() } else { s.to_owned() };
    add(&t["rowTitlesDataSet"], or(t!("行标题")));
    add(&t["xDataSet"], or("X"));
    for (i, d) in t["dataSets"].as_array().into_iter().flatten().enumerate() {
        add(d, or(&tf!("第 {n} 组", n = i + 1)));
    }
    let stored = columns.iter().filter(|c| c.series.is_none()).count();
    // 说明和数据对不上的，多出来的列照样显示。
    let wide = grid.iter().map(Vec::len).max().unwrap_or(0);
    for _ in stored..wide {
        columns.push(Column {
            head: String::new(),
            series: None,
            out: Vec::new(),
        });
    }
    let mut rows = Vec::with_capacity(grid.len());
    for (r, line) in grid.into_iter().enumerate() {
        let mut line = line.into_iter();
        let one = |c: &Column| match c.series {
            Some((from, by)) => number(from + by * r as f64),
            None => {
                let out = c.out.iter().any(|(a, b)| (*a..=*b).contains(&r));
                cell(line.next().unwrap_or_default(), out)
            }
        };
        rows.push(columns.iter().map(one).collect::<Vec<Datum>>());
    }
    let filled = rows.iter().flatten().any(|d| !d.text.is_empty());
    let heads = columns.into_iter().map(|c| c.head).collect();
    filled.then_some((heads, rows))
}

fn number(v: f64) -> Datum {
    Datum {
        text: v.to_string(),
        kind: Kind::Number(v),
    }
}

/// 一格：数按最短的写法（文件里写满十八位）；排除掉的和 Prism 里一样带一个星号。
fn cell(s: String, out: bool) -> Datum {
    let read = s.trim().parse::<f64>().ok().filter(|v| v.is_finite());
    let own = match read {
        Some(v) if s.contains('.') || s.contains('e') => number(v),
        Some(v) => Datum {
            text: s,
            kind: Kind::Number(v),
        },
        None => Datum::text(s),
    };
    if out && !own.text.is_empty() {
        return Datum::text(format!("{}*", own.text));
    }
    own
}

/// `34` 或者 `0~1`。
fn spans(v: &Value) -> Option<(usize, usize)> {
    let all = v.as_object()?.values();
    all.filter_map(Value::as_str).find_map(|s| {
        let (a, b) = s.split_once('~').unwrap_or((s, s));
        Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
    })
}

/// 标着不算的那些行。
fn excluded(v: &Value, out: &mut Vec<(usize, usize)>) {
    match v {
        Value::Array(all) => all.iter().for_each(|v| excluded(v, out)),
        Value::Object(o) => {
            let marks = o.get("attributes").and_then(Value::as_array);
            if marks.is_some_and(|m| m.iter().any(|a| a == "EXCLUDED")) {
                let only = serde_json::json!({ "rows": o.get("rows") });
                out.extend(spans(&only));
            } else {
                o.values().for_each(|v| excluded(v, out));
            }
        }
        _ => {}
    }
}

/// 逗号分开的几行；引号里可以有逗号和换行。
fn split(s: &str) -> Vec<Vec<String>> {
    let mut all = Vec::new();
    let (mut line, mut cell, mut quoted) = (Vec::new(), String::new(), false);
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '"' if quoted && it.peek() == Some(&'"') => {
                it.next();
                cell.push('"');
            }
            '"' => quoted = !quoted,
            ',' if !quoted => line.push(std::mem::take(&mut cell)),
            '\n' if !quoted => {
                line.push(std::mem::take(&mut cell));
                all.push(std::mem::take(&mut line));
            }
            '\r' if it.peek() == Some(&'\n') => {}
            '\r' => cell.push('\n'),
            c => cell.push(c),
        }
    }
    if !cell.is_empty() || !line.is_empty() {
        line.push(cell);
        all.push(line);
    }
    all
}

/// 实验说明：一项一行，最后是写下的话。
fn about(own: &Value) -> Option<Table> {
    let mut rows = Vec::new();
    let mut add = |name: String, value: String| {
        if !value.trim().is_empty() {
            rows.push(vec![Datum::text(name), Datum::text(value.trim())]);
        }
    };
    let plain = |v: &Value| match v {
        Value::Number(n) => n.to_string(),
        v => said(v).unwrap_or_default(),
    };
    add(t!("日期").to_owned(), plain(&own["experimentDate"]));
    for c in own["constants"].as_array().into_iter().flatten() {
        add(plain(&c["name"]), plain(&c["value"]));
    }
    let notes = &own["notesText"];
    let notes = notes.as_str().or_else(|| notes.get("string")?.as_str());
    let notes = notes.unwrap_or_default().replace("\r\n", "\n");
    add(t!("备注").to_owned(), notes.replace('\r', "\n"));
    let heads = [t!("名称"), t!("内容")].map(str::to_owned).to_vec();
    (!rows.is_empty()).then_some((heads, rows))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_results_and_notes() {
        let doc = r#"{"@class":"Document","sheets":{"graphs":["G"],"analyses":["A"],"info":["I"],"data":["S"],"layouts":[]},
            "sheetAttributesMap":{"S":{"title":"生长"}}}"#;
        let sheet = r#"{"uid":"S","table":{"uid":"T","format":"xy","dataFormat":"y_replicates","xDataSet":"X","rowTitlesDataSet":"N","dataSets":["Y1","Y2"],"replicatesCount":2}}"#;
        let view = r#"{"title":"t","table":{"uid":"TR","format":"view","rowTitlesDataSet":"RN","dataSets":["RY"]}}"#;
        let b = specular_office::fixture::zip(&[
            ("document.json", doc.as_bytes()),
            ("data/sheets/S/sheet.json", sheet.as_bytes()),
            ("data/sheets/R/sheet.json", view.as_bytes()),
            (
                "data/tables/T/data.csv",
                b"\"a, b\",0.0263000000000000005,2,1.5,0.1,3\n,3.00000000000000008e-06,,\"x\"\"y\",,\n",
            ),
            ("data/tables/TR/data.csv", b"P value,0.0312\nStars,*\n"),
            ("data/sets/N.json", br#"{"format":"text","replicates":[{}]}"#),
            (
                "data/sets/X.json",
                br#"{"format":"series","title":{"string":"Time\r(h)"},"replicates":[{"startValue":5,"interval":0.5}]}"#,
            ),
            (
                "data/sets/Y1.json",
                br#"{"format":"y_replicates","title":"Control","replicates":[{"cellAttributes":{"ranges":[{"rows":"0~0","attributes":["EXCLUDED"]}]}},{}]}"#,
            ),
            (
                "data/sets/Y2.json",
                br#"{"format":"y_sd_n","replicates":[{},{},{}]}"#,
            ),
            ("data/sets/RN.json", br#"{"format":"text","replicates":[{}]}"#),
            ("data/sets/RY.json", br#"{"format":"text","title":"Growth","replicates":[{}]}"#),
            (
                "analyses/A/sheet.json",
                r#"{"title":"t 检验","resultSheets":[{"uid":"V","title":"x"},{"uid":"W"}]}"#.as_bytes(),
            ),
            (
                "analyses/A/result_sheets/V.json",
                br#"{"name":"Tabular results","dataSheet":"R","isVisible":true}"#,
            ),
            (
                "analyses/A/result_sheets/W.json",
                br#"{"name":"Hidden","dataSheet":"R","isInternal":true}"#,
            ),
            (
                "info/I/sheet.json",
                br#"{"title":"Project info 1","constants":[{"name":"Lot","value":"7"},{"name":"None","value":""}],"notesText":"one\rtwo"}"#,
            ),
        ]);
        let source = Arc::new(Source::from_vec("a.prism", b));
        let (_, all, told) = open(&source, "a").unwrap().unwrap();
        let names: Vec<&str> = all.iter().map(|t| &*t.0).collect();
        assert_eq!(
            names,
            ["生长", "t 检验（Tabular results）", "Project info 1"]
        );
        let read = |i: usize| -> Vec<Vec<String>> {
            let r = &all[i].1;
            let rows = r.read(0, 9, 0..r.heads().len(), false);
            let one = |r: Vec<Datum>| r.into_iter().map(|d| d.text).collect();
            rows.into_iter().map(one).collect()
        };
        assert_eq!(all[0].1.heads()[1], "Time (h)");
        assert_eq!(all[0].1.heads()[2..4], ["Control（1）", "Control（2）"]);
        assert_eq!(
            read(0),
            [
                ["a, b", "5", "0.0263*", "2", "1.5", "0.1", "3"],
                ["", "5.5", "0.000003", "", "x\"y", "", ""],
            ]
        );
        assert_eq!(read(1), [["P value", "0.0312"], ["Stars", "*"]]);
        assert_eq!(read(2), [["Lot", "7"], ["备注", "one\ntwo"]]);
        assert_eq!(told, ["1 个图表未显示"]);
        let zip = specular_office::fixture::zip(&[("a.txt", b"x")]);
        let other = Arc::new(Source::from_vec("a.prism", zip));
        assert!(open(&other, "a").is_none());
    }
}
