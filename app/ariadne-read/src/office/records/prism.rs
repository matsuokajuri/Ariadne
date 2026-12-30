//! GraphPad Prism 的 `.pzfx`：一张数据表一张工作表，一组里有几次重复的分成几列，
//! 写明哪列是平均值、哪列是误差。图和分析结果文件里只有设置，没有画好的样子。

use std::sync::Arc;

use ariadne_lang::{aside, clauses, t, tf};
use roxmltree::{Document, Node, ParsingOptions};
use specular_core::Source;

use super::{Datum, Made, Records, extent};

type Table = (Vec<String>, Vec<Vec<Datum>>);

pub fn open(source: &Arc<Source>, stem: &str) -> Option<Made> {
    let text = crate::plain::source_file(source, false).ok()?;
    let text = text.head_text(usize::MAX);
    let set = ParsingOptions {
        allow_dtd: true,
        ..ParsingOptions::default()
    };
    let xml = Document::parse_with_options(&text, set).ok()?;
    let own = xml.root_element();
    if own.tag_name().name() != "GraphPadPrismFile" {
        return None;
    }
    let mut tables: Vec<(String, Box<dyn Records>)> = Vec::new();
    let mut size = None;
    // 先是数据，后是实验说明；都按文件里排好的先后。
    let kinds: [(&str, &[&str]); 2] = [
        ("TableSequence", &["Table", "HugeTable"]),
        ("InfoSequence", &["Info"]),
    ];
    for (sequence, kinds) in kinds {
        let all = own.children();
        let mut all: Vec<Node<'_, '_>> = all
            .filter(|k| kinds.contains(&k.tag_name().name()))
            .collect();
        let order: Vec<&str> = kid(own, sequence)
            .into_iter()
            .flat_map(|l| l.children())
            .filter_map(|r| r.attribute("ID"))
            .collect();
        all.sort_by_key(|t| {
            let id = t.attribute("ID").unwrap_or_default();
            order.iter().position(|o| *o == id).unwrap_or(usize::MAX)
        });
        for t in all {
            let title = title(t).unwrap_or_else(|| stem.to_owned());
            let made = match sequence {
                "InfoSequence" => about(t),
                _ => table(t),
            };
            let Some((heads, rows)) = made else { continue };
            size.get_or_insert((rows.len(), heads.len()));
            let heads: Vec<&str> = heads.iter().map(String::as_str).collect();
            tables.push((title, Box::new(super::pairs::flat(&heads, rows))));
        }
    }
    let (rows, columns) = size?;
    let what = match tables.len() {
        1 => extent("Prism", rows, columns),
        n => clauses(&["Prism", &tf!("{n} 张表", n = n)]),
    };
    Some(Ok((what, tables, Vec::new())))
}

fn kid<'a, 'b>(n: Node<'a, 'b>, name: &str) -> Option<Node<'a, 'b>> {
    n.children().find(|k| k.tag_name().name() == name)
}

/// 标题里可以有上标、斜体这些标记，字都要。
fn said(n: Node<'_, '_>) -> String {
    let all = n.descendants().filter(Node::is_text);
    let all: String = all.filter_map(|t| t.text()).collect();
    all.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn title(n: Node<'_, '_>) -> Option<String> {
    kid(n, "Title").map(said).filter(|s| !s.is_empty())
}

/// 一组里的几列各是什么。
fn parts(format: &str, n: usize) -> Option<Vec<&'static str>> {
    let mean = t!("平均值");
    Some(match (format, n) {
        ("error", 2) => vec!["", t!("误差")],
        ("SDN", 3) => vec![mean, "SD", "N"],
        ("SEN", 3) => vec![mean, "SEM", "N"],
        ("CVN", 3) => vec![mean, "%CV", "N"],
        ("SD", 2) => vec![mean, "SD"],
        ("SE", 2) => vec![mean, "SEM"],
        ("CV", 2) => vec![mean, "%CV"],
        ("low-high", 3) => vec![mean, t!("正误差"), t!("负误差")],
        ("upper-lower-limits", 3) => vec![mean, t!("上限"), t!("下限")],
        _ => return None,
    })
}

/// 一格：排除掉的数和 Prism 里一样带一个星号。
fn cell(d: Node<'_, '_>) -> Datum {
    let s = said(d);
    if d.attribute("Excluded") == Some("1") && !s.is_empty() {
        return Datum::text(format!("{s}*"));
    }
    match s.parse::<f64>() {
        Ok(v) if v.is_finite() => Datum {
            // 整数也写着小数点。
            text: s.strip_suffix('.').map_or_else(|| s.clone(), str::to_owned),
            kind: super::Kind::Number(v),
        },
        _ => Datum::text(s),
    }
}

fn table(t: Node<'_, '_>) -> Option<Table> {
    let mut heads = Vec::new();
    let mut columns: Vec<Vec<Datum>> = Vec::new();
    // 日期横坐标另有一列写着日期的样子，有它就不要一串数字的那列。
    let dated = kid(t, "XAdvancedColumn").is_some();
    let mut groups = 0;
    for c in t.children().filter(Node::is_element) {
        let (format, or) = match c.tag_name().name() {
            "RowTitlesColumn" => ("", t!("行标题").to_owned()),
            "XColumn" if dated => continue,
            "XColumn" | "XAdvancedColumn" => {
                (t.attribute("XFormat").unwrap_or_default(), "X".to_owned())
            }
            "YColumn" => {
                groups += 1;
                let or = tf!("第 {n} 组", n = groups);
                (t.attribute("YFormat").unwrap_or_default(), or)
            }
            _ => continue,
        };
        let name = title(c).unwrap_or(or);
        let subs = c.children().filter(|k| k.tag_name().name() == "Subcolumn");
        let subs: Vec<Node<'_, '_>> = subs.collect();
        let parts = parts(format, subs.len());
        for (i, s) in subs.iter().enumerate() {
            heads.push(match &parts {
                _ if subs.len() == 1 => name.clone(),
                Some(p) if p[i].is_empty() => name.clone(),
                Some(p) => aside(&name, p[i]),
                None => aside(&name, (i + 1).to_string()),
            });
            let own = s.children().filter(|k| k.tag_name().name() == "d");
            columns.push(own.map(cell).collect());
        }
    }
    let rows = columns.iter().map(Vec::len).max()?;
    let row = |r: usize| {
        let one = |c: &Vec<Datum>| c.get(r).cloned().unwrap_or_default();
        columns.iter().map(one).collect()
    };
    let rows: Vec<Vec<Datum>> = (0..rows).map(row).collect();
    let filled = rows.iter().flatten().any(|d| !d.text.is_empty());
    filled.then_some((heads, rows))
}

/// 实验说明：一项一行，最后是写下的话。
fn about(t: Node<'_, '_>) -> Option<Table> {
    let mut rows = Vec::new();
    for c in t.children().filter(|k| k.tag_name().name() == "Constant") {
        let part = |name: &str| kid(c, name).map(said).unwrap_or_default();
        let (name, value) = (part("Name"), part("Value"));
        if !value.is_empty() {
            rows.push(vec![Datum::text(name), Datum::text(value)]);
        }
    }
    if let Some(notes) = kid(t, "Notes") {
        let all = notes.descendants().filter(Node::is_text);
        let all: String = all.filter_map(|t| t.text()).collect();
        if !all.trim().is_empty() {
            let own = Datum::text(all.trim());
            rows.push(vec![Datum::text(t!("备注")), own]);
        }
    }
    let heads = [t!("名称"), t!("内容")].map(str::to_owned).to_vec();
    (!rows.is_empty()).then_some((heads, rows))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_in_their_order() {
        let x = r#"<?xml version="1.0" encoding="UTF-8"?>
<GraphPadPrismFile xmlns="http://graphpad.com/prism/Prism.htm" PrismXMLVersion="5.00">
<InfoSequence><Ref ID="Info0"/></InfoSequence>
<Info ID="Info0"><Title>Project</Title><Notes>two
lines</Notes><Constant><Name>Day</Name><Value>1</Value></Constant><Constant><Name>None</Name><Value/></Constant></Info>
<TableSequence><Ref ID="T1"/><Ref ID="T0"/></TableSequence>
<Table ID="T0" XFormat="numbers" YFormat="replicates" TableType="XY"><Title>Growth</Title>
<XColumn><Title>10<Sup>3</Sup> cells</Title><Subcolumn><d>1</d><d>2</d></Subcolumn></XColumn>
<YColumn><Title>Control</Title><Subcolumn><d>1.50</d><d/></Subcolumn><Subcolumn><d Excluded="1">2</d><d>3</d></Subcolumn></YColumn></Table>
<Table ID="T1" YFormat="SDN"><Title>Summary</Title>
<RowTitlesColumn><Subcolumn><d>a</d></Subcolumn></RowTitlesColumn>
<YColumn><Subcolumn><d>1</d></Subcolumn><Subcolumn><d>0.1</d></Subcolumn><Subcolumn><d>5</d></Subcolumn></YColumn></Table>
</GraphPadPrismFile>"#;
        let source = Arc::new(Source::from_vec("a.pzfx", x.into()));
        let (_, all, _) = open(&source, "a").unwrap().unwrap();
        let names: Vec<&str> = all.iter().map(|t| &*t.0).collect();
        assert_eq!(names, ["Summary", "Growth", "Project"]);
        let read = |i: usize| -> Vec<Vec<String>> {
            let r = &all[i].1;
            let rows = r.read(0, 9, 0..r.heads().len(), false);
            let one = |r: Vec<Datum>| r.into_iter().map(|d| d.text).collect();
            rows.into_iter().map(one).collect()
        };
        assert_eq!(all[1].1.heads()[0], "103 cells");
        assert_eq!(all[0].1.heads().len(), 4);
        assert_eq!(read(1), [["1", "1.50", "2*"], ["2", "", "3"]]);
        assert_eq!(read(0), [["a", "1", "0.1", "5"]]);
        assert_eq!(read(2)[1][1], "two\nlines");
        let other = Arc::new(Source::from_vec("a.pzfx", b"<a/>".to_vec()));
        assert!(open(&other, "a").is_none());
    }
}
