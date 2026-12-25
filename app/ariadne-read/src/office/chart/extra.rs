//! 复合饼图，和 Office 2016 起的新种类：瀑布、直方、排列、箱形、漏斗、树状、旭日。
//!
//! 新种类的文件是另一套写法（`chartex`），先换成老图表的写法，
//! 标题、图例、坐标轴就都用同一套画法。

use std::fmt::Write;

use super::super::draw::{Color, Fill, Found, Line, Lookup, r2};
use super::super::xml::{El, Node, number, parse};
use super::{Area, Canvas, Ground, Plot, Type, solid, width};

fn node(name: &str, attrs: &[(&str, &str)], kids: Vec<El>) -> El {
    El::new(Node {
        name: name.into(),
        attrs: attrs.iter().map(|a| (a.0.into(), a.1.into())).collect(),
        kids,
        text: String::new(),
    })
}

fn val(name: &str, v: &str) -> El {
    node(name, &[("val", v)], Vec::new())
}

fn words(name: &str, text: &str) -> El {
    El::new(Node {
        name: name.into(),
        text: text.to_owned(),
        ..Node::default()
    })
}

/// 存着的一串点。
fn cache(name: &str, inner: &str, list: &[Option<String>], code: &str) -> El {
    let mut kids = vec![
        words("formatCode", code),
        val("ptCount", &list.len().to_string()),
    ];
    kids.extend(list.iter().enumerate().filter_map(|(i, v)| {
        let v = words("v", v.as_deref()?);
        Some(node("pt", &[("idx", &i.to_string())], vec![v]))
    }));
    node(name, &[], vec![node(inner, &[], kids)])
}

fn figures(name: &str, v: &[f64], code: &str) -> El {
    let v: Vec<Option<String>> = v.iter().map(|v| Some(v.to_string())).collect();
    node(name, &[], vec![cache("numRef", "numCache", &v, code)])
}

fn names(v: &[String]) -> El {
    let v: Vec<Option<String>> = v.iter().cloned().map(Some).collect();
    node("cat", &[], vec![cache("strRef", "strCache", &v, "")])
}

/// 灰字、小号，新图表没写字体时的样子。
fn type_of(size: u32, color: &str) -> El {
    parse(&format!(
        r#"<txPr><p><pPr><defRPr sz="{size}" b="0"><solidFill>{color}</solidFill></defRPr></pPr></p></txPr>"#
    ))
    .unwrap_or_default()
}

const GRAY: &str = r#"<schemeClr val="tx1"><lumMod val="65000"/><lumOff val="35000"/></schemeClr>"#;
const WHITE: &str = r#"<schemeClr val="bg1"/>"#;

fn paint(accent: usize) -> El {
    parse(&format!(
        r#"<spPr><solidFill><schemeClr val="accent{}"/></solidFill></spPr>"#,
        accent % 6 + 1
    ))
    .unwrap_or_default()
}

/// 淡淡的一条线，网格和轴用。
fn hair(name: &str, on: bool) -> El {
    let fill = if on {
        r#"<solidFill><schemeClr val="tx1"><lumMod val="15000"/><lumOff val="85000"/></schemeClr></solidFill>"#
    } else {
        "<noFill/>"
    };
    let e = parse(&format!(r#"<spPr><ln w="9525">{fill}</ln></spPr>"#)).unwrap_or_default();
    if name.is_empty() {
        e
    } else {
        node(name, &[], vec![e])
    }
}

/// 一份数据：由里到外的几层分类，和数值。
#[derive(Default)]
struct Data {
    levels: Vec<Vec<Option<String>>>,
    values: Vec<Option<f64>>,
    code: String,
}

impl Data {
    fn read(d: &El, cells: Option<&Lookup>) -> Data {
        let list = |e: &El| -> Vec<Option<String>> {
            let n = e.num("ptCount").unwrap_or(0.0).min(100_000.0) as usize;
            let mut v = vec![None; n];
            for p in e.all("pt") {
                if let Some(i) = p.num("idx").map(|i| i as usize).filter(|i| *i < n) {
                    v[i] = Some(p.words()).filter(|t| !t.is_empty());
                }
            }
            v
        };
        let look = |e: &El| -> Found {
            match (e.kid("f"), cells) {
                (Some(f), Some(c)) => c(&f.words()),
                _ => Found::default(),
            }
        };
        let mut out = Data::default();
        for e in &d.kids {
            let kept: Vec<_> = e.all("lvl").map(&list).filter(|l| !l.is_empty()).collect();
            if e.is("strDim") {
                out.levels = if kept.is_empty() {
                    let f = look(e);
                    if f.levels.is_empty() {
                        vec![f.list]
                    } else {
                        f.levels
                    }
                } else {
                    kept
                };
            } else if e.is("numDim") && matches!(e.at("type"), Some("val" | "size" | "colorVal")) {
                if !out.values.is_empty() {
                    continue;
                }
                let (v, code) = match kept.into_iter().next() {
                    Some(v) => (
                        v,
                        e.kid("lvl")
                            .and_then(|l| l.at("formatCode"))
                            .unwrap_or("")
                            .to_owned(),
                    ),
                    None => {
                        let f = look(e);
                        (f.list, f.code)
                    }
                };
                out.values = v.iter().map(|v| number(v.as_deref()?)).collect();
                out.code = code;
            }
        }
        out
    }

    fn cats(&self) -> Vec<String> {
        let first = self.levels.first();
        (0..self.values.len())
            .map(|i| {
                first
                    .and_then(|l| l.get(i).cloned().flatten())
                    .unwrap_or_else(|| (i + 1).to_string())
            })
            .collect()
    }
}

/// 直方图的箱子：每箱从哪到哪，左右哪边含端点。
fn bins(v: &[f64], e: Option<&El>) -> Vec<(String, f64)> {
    let real = |n: &str| {
        e.and_then(|e| e.kid(n))
            .and_then(|k| k.num("val").or(number(&k.text)))
    };
    let edge = |n: &str| e.and_then(|e| e.num(n));
    let (lo, hi) = v
        .iter()
        .fold((f64::MAX, f64::MIN), |(l, h), x| (l.min(*x), h.max(*x)));
    if v.is_empty() {
        return Vec::new();
    }
    let n = v.len() as f64;
    let mean = v.iter().sum::<f64>() / n;
    let sd = (v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1.0).max(1.0)).sqrt();
    let from = edge("underflow").unwrap_or(lo);
    let to = edge("overflow").unwrap_or(hi);
    // 自动的宽度是斯科特法则，留两位有效数字。
    let auto = || {
        let w = 3.49 * sd / n.cbrt();
        if w <= 0.0 {
            return 1.0;
        }
        let p = 10f64.powf(w.log10().floor() - 1.0);
        (w / p).round() * p
    };
    let wide = real("binSize")
        .filter(|w| *w > 0.0)
        .or_else(|| real("binCount").map(|n| (to - from) / n.max(1.0)))
        .unwrap_or_else(auto)
        .max((to - from) / 1000.0)
        .max(1e-300);
    let count = (((to - from) / wide - 1e-9).ceil().max(1.0) as usize).min(1000);
    let left = e.and_then(|e| e.at("intervalClosed")) == Some("l");
    let show = |v: f64| super::super::format::general((v * 1e9 / 1e9 * 1e6).round() / 1e6);
    let mut out = Vec::new();
    if edge("underflow").is_some() {
        let k = v
            .iter()
            .filter(|x| if left { **x < from } else { **x <= from })
            .count();
        out.push((
            format!("{} {}", if left { '<' } else { '≤' }, show(from)),
            k as f64,
        ));
    }
    for i in 0..count {
        let (a, b) = (from + wide * i as f64, from + wide * (i + 1) as f64);
        let open = edge("underflow").is_some() || i > 0;
        let last = i + 1 == count && edge("overflow").is_none();
        let inside = |x: f64| {
            if left {
                x >= a - 1e-12 && (x < b || (last && x <= b + 1e-9))
            } else {
                (x > a || (!open && x >= a - 1e-9)) && x <= b + 1e-12
            }
        };
        let k = v.iter().filter(|x| inside(**x)).count();
        let name = if left {
            format!("[{}, {}{}", show(a), show(b), if last { ']' } else { ')' })
        } else {
            format!("{}{}, {}]", if open { '(' } else { '[' }, show(a), show(b))
        };
        out.push((name, k as f64));
    }
    if edge("overflow").is_some() {
        let k = v
            .iter()
            .filter(|x| if left { **x >= to } else { **x > to })
            .count();
        out.push((
            format!("{} {}", if left { '≥' } else { '>' }, show(to)),
            k as f64,
        ));
    }
    out
}

/// 同名的加在一起，次序是第一次出现的次序。
fn gather(cats: &[String], values: &[Option<f64>]) -> Vec<(String, f64)> {
    let mut out: Vec<(String, f64)> = Vec::new();
    for (c, v) in cats.iter().zip(values) {
        let v = v.unwrap_or(0.0);
        match out.iter_mut().find(|o| o.0 == *c) {
            Some(o) => o.1 += v,
            None => out.push((c.clone(), v)),
        }
    }
    out
}

/// 数据标签换成老写法。
fn tags(s: &El, default: &str, color: &str) -> Option<El> {
    let d = s.kid("dataLabels")?;
    let v = d.kid("visibility");
    let on = |n: &str| {
        if v.and_then(|v| v.flag(n)) == Some(true) {
            "1"
        } else {
            "0"
        }
    };
    let mut kids: Vec<El> = d
        .all("dataLabelHidden")
        .filter_map(|h| {
            let i = val("idx", h.at("idx")?);
            Some(node("dLbl", &[], vec![i, val("delete", "1")]))
        })
        .collect();
    kids.extend([
        val("showVal", on("value")),
        val("showCatName", on("categoryName")),
        val("showSerName", on("seriesName")),
        val("dLblPos", d.at("pos").unwrap_or(default)),
        d.kid("txPr")
            .cloned()
            .unwrap_or_else(|| type_of(900, color)),
    ]);
    if let Some(f) = d.kid("numFmt") {
        let code = f.at("formatCode").unwrap_or("General");
        kids.push(node(
            "numFmt",
            &[("formatCode", code), ("sourceLinked", "0")],
            Vec::new(),
        ));
    }
    kids.push(words(
        "separator",
        &d.kid("separator").map_or(", ".into(), |s| s.words()),
    ));
    Some(node("dLbls", &[], kids))
}

/// 换成老图表的写法；画不出来的（地图）给空。
pub fn classic(x: &El, cells: Option<&Lookup>) -> Option<El> {
    let chart = x.kid("chart")?;
    let area = chart.kid("plotArea")?;
    let region = area.kid("plotAreaRegion")?;
    let all: Vec<&El> = region
        .all("series")
        .filter(|s| s.flag("hidden") != Some(true))
        .collect();
    let first = *all.first()?;
    let data = |s: &El| -> Data {
        let id = s.val("dataId").unwrap_or("0");
        x.kid("chartData")
            .and_then(|c| c.all("data").find(|d| d.at("id") == Some(id)))
            .map(|d| Data::read(d, cells))
            .unwrap_or_default()
    };
    let called = |s: &El, i: usize| -> String {
        let t = s.down("tx/txData");
        let v = t.and_then(|t| t.kid("v")).map(|v| v.words());
        let f = t.and_then(|t| t.kid("f")).zip(cells);
        v.filter(|v| !v.is_empty())
            .or_else(|| f.and_then(|(f, c)| c(&f.words()).list.into_iter().flatten().next()))
            .unwrap_or_else(|| tf!("系列{n}", n = i + 1))
    };
    let axes: Vec<&El> = area.all("axis").collect();
    let gap = axes
        .iter()
        .find_map(|a| a.kid("catScaling")?.num("gapWidth"))
        .unwrap_or(1.0);
    let gap = val("gapWidth", &(gap * 100.0).to_string());
    let own = |s: &El| s.kid("spPr").cloned();
    // 某几个点另写了样子。
    let points = |s: &El| -> Vec<El> {
        s.all("dataPt")
            .filter_map(|d| {
                Some(node(
                    "dPt",
                    &[],
                    vec![val("idx", d.at("idx")?), d.kid("spPr")?.clone()],
                ))
            })
            .collect()
    };
    let head = |s: &El, i: usize| -> Vec<El> {
        let name = node("tx", &[], vec![words("v", &called(s, i))]);
        let mut v = vec![val("idx", &i.to_string()), name];
        v.extend(own(s));
        v.extend(points(s));
        v
    };
    let d = data(first);
    let kind = first.at("layoutId")?;
    let layout = first.kid("layoutPr");
    let ids = [val("axId", "1"), val("axId", "2")];
    let mut plots = Vec::new();
    let mut second = false;
    let mut funnel = None;
    let mut whole = false;
    match kind {
        "waterfall" => {
            let totals: Vec<usize> = layout
                .and_then(|l| l.kid("subtotals"))
                .map(|t| {
                    t.all("idx")
                        .filter_map(|i| Some(i.num("val")? as usize))
                        .collect()
                })
                .unwrap_or_default();
            let v: Vec<f64> = d.values.iter().map(|v| v.unwrap_or(0.0)).collect();
            let (mut run, mut from) = (0.0, Vec::new());
            let mut ser = head(first, 0);
            for (i, v) in v.iter().enumerate() {
                let total = totals.contains(&i);
                from.push(if total { 0.0 } else { run });
                run = if total { *v } else { run + v };
                let class = if total { 2 } else { usize::from(*v < 0.0) };
                ser.push(node(
                    "dPt",
                    &[],
                    vec![val("idx", &i.to_string()), paint(class)],
                ));
            }
            ser.extend(tags(first, "outEnd", GRAY));
            ser.extend([
                names(&d.cats()),
                figures("val", &v, &d.code),
                figures("from", &from, ""),
            ]);
            let key = |n: &str, i: usize| node("key", &[("name", n)], vec![paint(i)]);
            let keys = vec![key(t!("增加"), 0), key(t!("减少"), 1), key(t!("汇总"), 2)];
            let mut kids = vec![node("ser", &[], ser), gap, node("keys", &[], keys)];
            let joined = layout.and_then(|l| l.kid("visibility"));
            if joined.and_then(|v| v.flag("connectorLines")) != Some(false) {
                kids.push(hair("connect", true));
            }
            kids.extend(ids);
            plots.push(node("barChart", &[], kids));
        }
        "clusteredColumn" => {
            let binning = layout.and_then(|l| l.kid("binning"));
            let line = all.iter().find(|s| s.at("layoutId") == Some("paretoLine"));
            let mut list = match binning {
                Some(b) => {
                    whole = true;
                    let v: Vec<f64> = d.values.iter().flatten().copied().collect();
                    bins(&v, Some(b))
                }
                None => gather(&d.cats(), &d.values),
            };
            if line.is_some() {
                list.sort_by(|a, b| b.1.total_cmp(&a.1));
            }
            let (cats, v): (Vec<String>, Vec<f64>) = list.into_iter().unzip();
            let mut ser = head(first, 0);
            ser.extend(tags(first, "outEnd", GRAY));
            let code = if binning.is_some() { "" } else { &d.code };
            ser.extend([names(&cats), figures("val", &v, code)]);
            let mut kids = vec![node("ser", &[], ser), gap, hair("rim", true)];
            kids.extend(ids);
            plots.push(node("barChart", &[], kids));
            if let Some(l) = line {
                second = true;
                let sum: f64 = v.iter().sum::<f64>().max(1e-300);
                let mut run = 0.0;
                let share: Vec<f64> = v
                    .iter()
                    .map(|v| {
                        run += v;
                        run / sum
                    })
                    .collect();
                let mut ser = head(l, 1);
                ser.extend([names(&cats), figures("val", &share, "0%")]);
                let kids = vec![node("ser", &[], ser), val("axId", "3"), val("axId", "4")];
                plots.push(node("lineChart", &[], kids));
            }
        }
        "boxWhisker" => {
            let sets: Vec<Data> = all.iter().map(|s| data(s)).collect();
            let mut cats: Vec<String> = Vec::new();
            for s in &sets {
                for c in s.levels.first().into_iter().flatten().flatten() {
                    if !cats.contains(c) {
                        cats.push(c.clone());
                    }
                }
            }
            if cats.is_empty() {
                cats.push("1".into());
            }
            let mut kids: Vec<El> = Vec::new();
            for (i, (s, d)) in all.iter().zip(&sets).enumerate() {
                let mut ser = head(s, i);
                let at: Vec<f64> = (0..d.values.len())
                    .map(|k| {
                        let c = d.levels.first().and_then(|l| l.get(k).cloned().flatten());
                        c.and_then(|c| cats.iter().position(|x| *x == c))
                            .unwrap_or(0) as f64
                    })
                    .collect();
                let v: Vec<Option<String>> = d
                    .values
                    .iter()
                    .map(|v| Some(v.as_ref()?.to_string()))
                    .collect();
                let v = node("val", &[], vec![cache("numRef", "numCache", &v, &d.code)]);
                ser.extend([names(&cats), v, figures("bubbleSize", &at, "")]);
                ser.extend(s.kid("layoutPr").cloned());
                kids.push(node("ser", &[], ser));
            }
            kids.push(gap);
            kids.extend(ids);
            plots.push(node("boxChart", &[], kids));
        }
        "funnel" => {
            let v: Vec<f64> = d.values.iter().map(|v| v.unwrap_or(0.0)).collect();
            let most = v.iter().copied().fold(0.0, f64::max).max(1e-300);
            let from: Vec<f64> = v.iter().map(|v| (most - v) / 2.0).collect();
            let mut ser = head(first, 0);
            ser.extend(tags(first, "ctr", WHITE));
            ser.extend([
                names(&d.cats()),
                figures("val", &v, &d.code),
                figures("from", &from, ""),
            ]);
            let mut kids = vec![val("barDir", "bar"), node("ser", &[], ser), gap];
            kids.extend(ids);
            plots.push(node("barChart", &[], kids));
            funnel = Some(most);
        }
        "treemap" | "sunburst" => {
            let mut ser = head(first, 0);
            let deep = d.levels.len().max(1);
            // 每个点一条路：由外到里。外层空着的跟着上一行。
            let mut lvls = Vec::new();
            for (k, l) in d.levels.iter().enumerate() {
                let mut last: Option<String> = None;
                let list: Vec<Option<String>> = (0..d.values.len())
                    .map(|i| {
                        let v = l.get(i).cloned().flatten();
                        if k + 1 == deep && deep > 1 {
                            last = v.or(last.take());
                            last.clone()
                        } else {
                            v
                        }
                    })
                    .collect();
                lvls.push(cache("strRef", "strCache", &list, ""));
            }
            let v: Vec<f64> = d.values.iter().map(|v| v.unwrap_or(0.0).max(0.0)).collect();
            let mut tops: Vec<Option<String>> = Vec::new();
            for i in 0..v.len() {
                let t = lvls.last().map(|_| {
                    d.levels
                        .last()
                        .and_then(|l| {
                            l[..=i.min(l.len().saturating_sub(1))]
                                .iter()
                                .rev()
                                .flatten()
                                .next()
                        })
                        .cloned()
                });
                if let Some(t) = t.filter(|t| !tops.contains(t)) {
                    tops.push(t);
                }
            }
            ser.extend(tags(
                first,
                if kind == "treemap" { "inEnd" } else { "ctr" },
                WHITE,
            ));
            ser.extend([figures("val", &v, &d.code), node("paths", &[], lvls)]);
            ser.extend(layout.cloned());
            let keys = tops
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    let name = t.clone().unwrap_or_default();
                    node("key", &[("name", &name), ("i", &i.to_string())], Vec::new())
                })
                .collect();
            let name = if kind == "treemap" {
                "treeChart"
            } else {
                "sunChart"
            };
            plots.push(node(
                name,
                &[],
                vec![node("ser", &[], ser), node("keys", &[], keys)],
            ));
        }
        _ => return None,
    }
    let mut parts: Vec<El> = plots;
    if !matches!(kind, "treemap" | "sunburst") {
        // 坐标轴：类别、数值，排列图还有一根百分比。
        let mut make = |e: Option<&&El>, name: &str, id: &str, other: &str, pos: &str| {
            let mut kids = vec![val("axId", id), val("crossAx", other), val("axPos", pos)];
            let value = name == "valAx";
            let scaling = e.and_then(|e| e.kid("valScaling"));
            let mut limits = Vec::new();
            let mut limit = |n: &str| {
                if let Some(v) = scaling.and_then(|s| s.at(n)).filter(|v| *v != "auto") {
                    limits.push(val(n, v));
                }
            };
            limit("min");
            limit("max");
            for n in ["majorUnit", "minorUnit"] {
                if let Some(v) = scaling.and_then(|s| s.at(n)).filter(|v| *v != "auto") {
                    kids.push(val(n, v));
                }
            }
            if let (Some(m), true) = (funnel, value) {
                limits = vec![val("min", "0"), val("max", &m.to_string())];
            }
            if !value && funnel.is_some() {
                limits.push(val("orientation", "maxMin"));
            }
            kids.push(node("scaling", &[], limits));
            let gone = e.is_none_or(|e| e.flag("hidden") == Some(true));
            kids.push(val("delete", if gone { "1" } else { "0" }));
            if let Some(e) = e {
                // 有负数时，类别的名字也在最下面。
                let at = if e.kid("tickLabels").is_none() {
                    "none"
                } else {
                    "low"
                };
                if at == "none" || !value {
                    kids.push(val("tickLblPos", at));
                }
                for n in ["majorGridlines", "minorGridlines"] {
                    if let Some(g) = e.kid(n) {
                        kids.push(if g.kid("spPr").is_some() {
                            g.clone()
                        } else {
                            hair(n, true)
                        });
                    }
                }
                if let Some(f) = e.kid("numFmt") {
                    let code = f.at("formatCode").unwrap_or("General");
                    let linked = f.at("sourceLinked").unwrap_or("0");
                    let at = [("formatCode", code), ("sourceLinked", linked)];
                    kids.push(node("numFmt", &at, Vec::new()));
                }
                kids.push(e.kid("txPr").cloned().unwrap_or_else(|| type_of(900, GRAY)));
                kids.push(e.kid("spPr").cloned().unwrap_or_else(|| hair("", !value)));
                if let Some(t) = e.kid("title") {
                    kids.push(title(t, 900, t!("坐标轴标题")));
                }
                let marks = e.kid("majorTickMarks").and_then(|m| m.at("type"));
                kids.push(val("majorTickMark", marks.unwrap_or("none")));
            }
            if id == "4" {
                kids.push(val("crosses", "max"));
            }
            if whole && id == "2" {
                kids.push(val("whole", "1"));
            }
            parts.push(node(name, &[], kids));
        };
        let cat = axes.iter().find(|a| a.kid("catScaling").is_some());
        let mut vals = axes.iter().filter(|a| a.kid("valScaling").is_some());
        make(cat, "catAx", "1", "2", "b");
        make(vals.next(), "valAx", "2", "1", "l");
        if second {
            make(None, "catAx", "3", "4", "b");
            make(vals.next(), "valAx", "4", "3", "r");
        }
    }
    parts.extend(area.kid("spPr").cloned());
    parts.extend(
        region
            .kid("plotSurface")
            .and_then(|s| s.kid("spPr"))
            .cloned(),
    );
    let mut top = vec![node("plotArea", &[], parts), val("autoTitleDeleted", "1")];
    if let Some(t) = chart.kid("title") {
        top.push(title(t, 1400, t!("图表标题")));
    }
    if let Some(l) = chart.kid("legend") {
        let overlay = l.at("overlay").unwrap_or("0");
        let own = l.kid("txPr").cloned().unwrap_or_else(|| type_of(900, GRAY));
        let pos = val("legendPos", l.at("pos").unwrap_or("r"));
        top.push(node("legend", &[], vec![pos, val("overlay", overlay), own]));
    }
    let mut root = vec![node("chart", &[], top)];
    root.push(x.kid("spPr").cloned().unwrap_or_else(|| {
        parse(
            r#"<spPr><solidFill><schemeClr val="bg1"/></solidFill><ln w="9525"><solidFill><schemeClr val="tx1"><lumMod val="15000"/><lumOff val="85000"/></schemeClr></solidFill></ln></spPr>"#,
        )
        .unwrap_or_default()
    }));
    root.extend(x.kid("txPr").cloned());
    root.push(val("fresh", "1"));
    Some(node("chartSpace", &[], root))
}

fn title(t: &El, size: u32, default: &str) -> El {
    let rich = t.down("tx/rich");
    let text = rich
        .map(super::rich)
        .or_else(|| t.down("tx/txData/v").map(|v| v.words()))
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| default.to_owned());
    let mut kids = vec![val("overlay", t.at("overlay").unwrap_or("0"))];
    let styled = rich.is_some_and(|r| r.find("rPr").is_some() || r.find("defRPr").is_some());
    if let (Some(r), true) = (rich, styled) {
        kids.push(node("tx", &[], vec![r.clone()]));
    } else {
        let base = t
            .kid("txPr")
            .cloned()
            .unwrap_or_else(|| type_of(size, GRAY));
        // 字和字的样子拼成一段。
        let p = base.kid("p").cloned().unwrap_or_default();
        let run = node("r", &[], vec![words("t", &text)]);
        let mut inner: Vec<El> = p.kids.iter().filter(|k| k.is("pPr")).cloned().collect();
        inner.push(run);
        let r = node("rich", &[], vec![node("p", &[], inner)]);
        kids.push(node("tx", &[], vec![r]));
    }
    node("title", &[], kids)
}

/// 分位数。
fn quartile(v: &[f64], q: f64, inclusive: bool) -> f64 {
    let n = v.len() as f64;
    let at = if inclusive {
        (n - 1.0) * q
    } else {
        ((n + 1.0) * q - 1.0).clamp(0.0, n - 1.0)
    };
    let i = at.floor() as usize;
    let j = (i + 1).min(v.len() - 1);
    v[i] + (v[j] - v[i]) * (at - i as f64)
}

/// 箱形图：四分位的箱子、中位数、平均数、须和离群的点。
pub fn boxes(c: &mut Canvas<'_, '_>, p: &Plot, g: &Ground<'_>) {
    let n = g.slots.n.max(1);
    let slot = g.a.w / n as f64;
    let gap = p.e.val_num("gapWidth").unwrap_or(100.0) / 100.0;
    let m = p.series.len().max(1) as f64;
    let wide = slot / (1.0 + gap) / m;
    for (k, s) in p.series.iter().enumerate() {
        let fill = c.fill(s, None, false);
        let dark = solid(&fill).shade(-0.25);
        let line = c
            .stroke(s.e.kid("spPr").cloned().as_ref(), None)
            .unwrap_or_else(|| Line::plain(dark, 0.75));
        let layout = s.e.kid("layoutPr");
        let see = |n: &str, d: bool| {
            layout
                .and_then(|l| l.kid("visibility"))
                .and_then(|v| v.flag(n))
                .unwrap_or(d)
        };
        let inclusive = layout
            .and_then(|l| l.kid("statistics"))
            .and_then(|q| q.at("quartileMethod"))
            == Some("inclusive");
        let mut means = Vec::new();
        for i in 0..n {
            let mut v: Vec<f64> = s
                .values
                .iter()
                .zip(&s.sizes)
                .filter(|(_, at)| **at == Some(i as f64))
                .filter_map(|(v, _)| *v)
                .collect();
            if v.is_empty() {
                continue;
            }
            v.sort_by(f64::total_cmp);
            let q = |k: f64| quartile(&v, k, inclusive);
            let (q1, q2, q3) = (q(0.25), q(0.5), q(0.75));
            let far = (q3 - q1) * 1.5;
            let inside = |x: &&f64| **x >= q1 - far && **x <= q3 + far;
            let lo = v.iter().find(inside).copied().unwrap_or(q1).min(q1);
            let hi = v.iter().rev().find(inside).copied().unwrap_or(q3).max(q3);
            let mid = g.a.x + g.a.w * g.slots.point(i) + (k as f64 + 0.5 - m / 2.0) * wide;
            let half = wide * 0.45;
            let r = Area {
                x: mid - half,
                y: g.y(q3),
                w: half * 2.0,
                h: (g.y(q1) - g.y(q3)).max(0.5),
            };
            for (a, b) in [(q3, hi), (q1, lo)] {
                c.line((mid, g.y(a)), (mid, g.y(b)), &line);
                c.line(
                    (mid - half * 0.28, g.y(b)),
                    (mid + half * 0.28, g.y(b)),
                    &line,
                );
            }
            c.rect(r, &fill, Some(&line));
            c.line((r.x, g.y(q2)), (r.x + r.w, g.y(q2)), &line);
            let mean = v.iter().sum::<f64>() / v.len() as f64;
            means.push((mid, g.y(mean)));
            if see("meanMarker", true) {
                let (x, y) = (mid, g.y(mean));
                c.line((x - 3.0, y - 3.0), (x + 3.0, y + 3.0), &line);
                c.line((x - 3.0, y + 3.0), (x + 3.0, y - 3.0), &line);
            }
            let dot = |c: &mut Canvas<'_, '_>, v: f64| {
                let _ = write!(
                    c.out,
                    r#"<circle cx="{}" cy="{}" r="2" fill="{}"/>"#,
                    r2(mid),
                    r2(g.y(v)),
                    solid(&fill).css()
                );
            };
            for x in &v {
                let out = !inside(&x);
                if (out && see("outliers", true)) || (!out && see("nonoutliers", false)) {
                    dot(c, *x);
                }
            }
        }
        if see("meanLine", false) {
            for w in means.windows(2) {
                c.line(w[0], w[1], &line);
            }
        }
    }
}

/// 树状图和旭日图的一枝。
#[derive(Default)]
struct Branch {
    name: String,
    size: f64,
    /// 第几个最外层的分类，颜色按它。
    top: usize,
    /// 数据里的第几个点（只有叶子有）。
    point: Option<usize>,
    kids: Vec<Branch>,
}

fn grow(p: &Plot) -> Branch {
    let mut root = Branch::default();
    let Some(s) = p.series.first() else {
        return root;
    };
    let levels: Vec<Vec<Option<String>>> =
        s.e.kid("paths")
            .map(|l| {
                l.all("strRef")
                    .filter_map(|r| Some(super::spread(r.kid("strCache")?, 0)))
                    .collect()
            })
            .unwrap_or_default();
    for (i, v) in s.values.iter().enumerate() {
        let v = v.unwrap_or(0.0);
        if v <= 0.0 {
            continue;
        }
        let mut path: Vec<String> = levels
            .iter()
            .rev()
            .filter_map(|l| l.get(i).cloned().flatten())
            .collect();
        if path.is_empty() {
            path.push((i + 1).to_string());
        }
        root.size += v;
        let mut at = &mut root;
        let mut top = None;
        let last = path.len() - 1;
        for (k, name) in path.into_iter().enumerate() {
            let j = at
                .kids
                .iter()
                .position(|b| b.name == name && (k < last || b.point.is_none()));
            let j = j.unwrap_or_else(|| {
                at.kids.push(Branch {
                    name,
                    ..Branch::default()
                });
                at.kids.len() - 1
            });
            let t = *top.get_or_insert(j);
            at = &mut at.kids[j];
            at.size += v;
            at.top = t;
            if k == last {
                at.point = Some(i);
            }
        }
    }
    fn sort(b: &mut Branch) {
        b.kids.sort_by(|a, b| b.size.total_cmp(&a.size));
        b.kids.iter_mut().for_each(sort);
    }
    sort(&mut root);
    root
}

/// 一块地按大小分给几家：对半分，长边切开，再各自往下分（Excel 就是这么摆的）。
fn squares(sizes: &[f64], a: Area) -> Vec<Area> {
    let mut out = Vec::with_capacity(sizes.len());
    halve(sizes, a, &mut out);
    out
}

fn halve(sizes: &[f64], a: Area, out: &mut Vec<Area>) {
    if sizes.len() < 2 {
        out.extend(sizes.iter().map(|_| a));
        return;
    }
    let total = sizes.iter().sum::<f64>().max(1e-300);
    let mut run = 0.0;
    let mut best = (f64::MAX, 1, 0.5);
    for (i, s) in sizes[..sizes.len() - 1].iter().enumerate() {
        run += s;
        let miss = (total - 2.0 * run).abs();
        if miss < best.0 {
            best = (miss, i + 1, run / total);
        }
    }
    let (_, n, k) = best;
    let (one, two) = if a.w >= a.h * 0.9 {
        let w = a.w * k;
        (
            Area { w, ..a },
            Area {
                x: a.x + w,
                w: a.w - w,
                ..a
            },
        )
    } else {
        let h = a.h * k;
        (
            Area { h, ..a },
            Area {
                y: a.y + h,
                h: a.h - h,
                ..a
            },
        )
    };
    halve(&sizes[..n], one, out);
    halve(&sizes[n..], two, out);
}

/// 一块上写什么：名字和数值。
struct Tags {
    ty: Type,
    name: bool,
    value: bool,
    code: String,
}

impl Tags {
    fn read(c: &mut Canvas<'_, '_>, p: &Plot) -> Option<Tags> {
        let s = p.series.first()?;
        let d = s.e.kid("dLbls")?.clone();
        let code = d
            .kid("numFmt")
            .and_then(|f| f.at("formatCode"))
            .unwrap_or(&s.code);
        Some(Tags {
            ty: c.font(d.kid("txPr"), 9.0, false),
            name: d.on("showCatName") == Some(true),
            value: d.on("showVal") == Some(true),
            code: code.to_owned(),
        })
    }

    fn of(&self, b: &Branch) -> String {
        let v = || super::format::show(b.size, &self.code, false).text;
        match (self.name, self.value) {
            (true, true) => format!("{}, {}", b.name, v()),
            (true, false) => b.name.clone(),
            (false, true) => v(),
            _ => String::new(),
        }
    }
}

fn tint(c: &mut Canvas<'_, '_>, p: &Plot, b: &Branch) -> Color {
    let s = &p.series[0];
    let own = b.point.and_then(|i| {
        s.e.all("dPt")
            .find(|d| d.val_num("idx") == Some(i as f64))
            .and_then(|d| d.kid("spPr"))
    });
    own.and_then(|e| c.look.fill(e, c.kit))
        .map_or_else(|| c.tone(b.top, c.total.1.max(b.top + 1)), |f| solid(&f))
}

pub fn tree(c: &mut Canvas<'_, '_>, p: &Plot, a: Area) {
    let root = grow(p);
    let tags = Tags::read(c, p);
    let banner = p
        .series
        .first()
        .and_then(|s| s.e.down("layoutPr/parentLabelLayout"))
        .and_then(|l| l.at("val"))
        .unwrap_or("overlapping")
        .to_owned();
    tiles(c, p, &root, a, 0, tags.as_ref(), &banner);
}

fn tiles(
    c: &mut Canvas<'_, '_>,
    p: &Plot,
    b: &Branch,
    a: Area,
    deep: usize,
    tags: Option<&Tags>,
    banner: &str,
) {
    let sizes: Vec<f64> = b.kids.iter().map(|k| k.size).collect();
    let white = Line::plain(Color::WHITE, if deep == 0 { 1.5 } else { 0.75 });
    for (k, r) in b.kids.iter().zip(squares(&sizes, a)) {
        let color = tint(c, p, k);
        c.rect(r, &Fill::Solid(color), Some(&white));
        if k.kids.is_empty() {
            let Some(t) = tags else { continue };
            let text = t.of(k);
            let size = t.ty.size;
            if !text.is_empty() && r.h > size * 1.3 && r.w > size * 1.5 {
                let text = clip(&text, r.w - 6.0, size);
                c.text(r.x + 4.0, r.y + r.h - 5.0, "start", &t.ty, &text);
            }
            continue;
        }
        let head = tags.map_or(9.0, |t| t.ty.size) * 1.25;
        let mut inner = r;
        if banner == "banner" && deep == 0 && r.h > head * 3.0 {
            inner.y += head * 1.5;
            inner.h -= head * 1.5;
        }
        tiles(c, p, k, inner, deep + 1, tags, banner);
        if deep == 0 {
            c.rect(r, &Fill::None, Some(&white));
            if let Some(t) = tags.filter(|_| banner != "none") {
                let ty = Type {
                    size: head,
                    ..t.ty.clone()
                };
                if r.h > head * 1.6 {
                    let text = clip(&k.name, r.w - 6.0, head);
                    c.text(r.x + 4.0, r.y + head * 1.1, "start", &ty, &text);
                }
            }
        }
    }
}

/// 写不下就截短，末尾加省略号。
fn clip(s: &str, room: f64, size: f64) -> String {
    if width(s, size) <= room {
        return s.to_owned();
    }
    let mut out = String::new();
    for ch in s.chars() {
        if width(&out, size) + width(&ch.to_string(), size) + size > room {
            break;
        }
        out.push(ch);
    }
    if out.is_empty() { out } else { out + "…" }
}

fn depth(b: &Branch) -> usize {
    b.kids.iter().map(|k| 1 + depth(k)).max().unwrap_or(0)
}

pub fn sun(c: &mut Canvas<'_, '_>, p: &Plot, a: Area) {
    let root = grow(p);
    let tags = Tags::read(c, p);
    let r = a.w.min(a.h) / 2.0;
    let ring = r / (depth(&root) + 1) as f64;
    let center = (a.x + a.w / 2.0, a.y + a.h / 2.0);
    rays(
        c,
        p,
        &root,
        center,
        (0.0, 360.0),
        (ring, ring),
        tags.as_ref(),
    );
}

fn rays(
    c: &mut Canvas<'_, '_>,
    p: &Plot,
    b: &Branch,
    at: (f64, f64),
    (from, sweep): (f64, f64),
    (inner, ring): (f64, f64),
    tags: Option<&Tags>,
) {
    let white = Line::plain(Color::WHITE, 1.0);
    let mut start = from;
    for k in &b.kids {
        let s = sweep * k.size / b.size.max(1e-300);
        let d = slice(at, inner, inner + ring, start, s);
        let color = tint(c, p, k);
        let whole = Area {
            x: 0.0,
            y: 0.0,
            w: 1.0,
            h: 1.0,
        };
        c.shape(&d, &Fill::Solid(color), Some(&white), whole);
        let mid = start + s / 2.0;
        if let Some(t) = tags {
            let r = inner + ring / 2.0;
            let size = t.ty.size;
            // 字顺着半径写，两边够宽才写。
            if s.to_radians() * r > size * 1.1 {
                let text = clip(&t.of(k), ring - 4.0, size);
                let turn = if mid < 180.0 { mid - 90.0 } else { mid - 270.0 };
                let q = (mid - 90.0).to_radians();
                let _ = write!(
                    c.out,
                    r#"<g transform="translate({} {}) rotate({})">"#,
                    r2(at.0 + r * q.cos()),
                    r2(at.1 + r * q.sin()),
                    r2(turn)
                );
                c.text(0.0, size * 0.35, "middle", &t.ty, &text);
                c.out.push_str("</g>");
            }
        }
        rays(c, p, k, at, (start, s), (inner + ring, ring), tags);
        start += s;
    }
}

/// 环上的一段（`r0` 是 0 时是扇形），角度从正上方顺时针数。
fn slice(at: (f64, f64), r0: f64, r1: f64, from: f64, sweep: f64) -> String {
    let sweep = sweep.min(359.99);
    let q = |r: f64, deg: f64| {
        let t = (deg - 90.0).to_radians();
        format!("{} {}", r2(at.0 + r * t.cos()), r2(at.1 + r * t.sin()))
    };
    let big = i32::from(sweep > 180.0);
    let (r0s, r1s) = (r2(r0), r2(r1));
    let outer = format!(
        "{}A{r1s} {r1s} 0 {big} 1 {}",
        q(r1, from),
        q(r1, from + sweep)
    );
    if r0 > 0.0 {
        format!(
            "M{outer}L{}A{r0s} {r0s} 0 {big} 0 {}Z",
            q(r0, from + sweep),
            q(r0, from)
        )
    } else {
        format!("M{} {}L{outer}Z", r2(at.0), r2(at.1))
    }
}

/// 复合饼图：小的几块合成一块“其他”，在旁边另画一个饼或一根柱子。
pub fn split_pie(c: &mut Canvas<'_, '_>, p: &Plot, a: Area) {
    let Some(s) = p.series.first() else { return };
    let v: Vec<f64> = s.values.iter().map(|v| v.unwrap_or(0.0).abs()).collect();
    let n = v.len();
    let total: f64 = v.iter().sum();
    if total <= 0.0 {
        return;
    }
    let at = p.e.val_num("splitPos");
    let apart: Vec<bool> = match p.e.val("splitType").unwrap_or("auto") {
        "val" => v.iter().map(|v| *v < at.unwrap_or(0.0)).collect(),
        "percent" => v
            .iter()
            .map(|v| v / total * 100.0 < at.unwrap_or(10.0))
            .collect(),
        "cust" => {
            let list: Vec<usize> =
                p.e.kid("custSplit")
                    .map(|c| {
                        c.all("secondPiePt")
                            .filter_map(|p| Some(p.num("val")? as usize))
                            .collect()
                    })
                    .unwrap_or_default();
            (0..n).map(|i| list.contains(&i)).collect()
        }
        kind => {
            // 自动时，最后三分之一到旁边去。
            let k = match at {
                Some(k) if kind == "pos" => k as usize,
                _ => n.div_ceil(3),
            };
            (0..n).map(|i| i + k.min(n) >= n).collect()
        }
    };
    let rest: f64 = v.iter().zip(&apart).filter(|p| *p.1).map(|p| p.0).sum();
    let bar = p.e.val("ofPieType") == Some("bar");
    let k = p.e.val_num("secondPieSize").unwrap_or(75.0) / 100.0;
    let gap = p.e.val_num("gapWidth").unwrap_or(100.0) / 100.0;
    // 都用大饼的半径作单位：旁边那个多宽、隔多远。
    let wide = if bar { k } else { 2.0 * k };
    let space = 0.68 * wide * gap;
    let r = (a.w / (2.0 + space + wide)).min(a.h / 2.0 * 0.92);
    let left = a.x + (a.w - r * (2.0 + space + wide)) / 2.0;
    let mid = a.y + a.h / 2.0;
    let one = (left + r, mid);
    let two = (left + r * (2.0 + space + wide / 2.0), mid);
    let sweep = rest / total * 360.0;
    // “其他”朝着旁边那个。
    let start = 90.0 + sweep / 2.0;
    if let Some(e) = p.e.kid("serLines")
        && sweep > 0.0
        && let Some(l) = c.stroke(e.kid("spPr"), Some(Line::plain(Color::BLACK, 0.75)))
    {
        for up in [-1.0, 1.0] {
            let t = (90.0 + up * (sweep / 2.0).min(90.0) - 90.0).to_radians();
            let to = if bar {
                (two.0 - r * wide / 2.0, mid + up * r * k)
            } else {
                (two.0, mid + up * r * k)
            };
            c.line((one.0 + r * t.cos(), one.1 + r * t.sin()), to, &l);
        }
    }
    let vary = p.e.on("varyColors").unwrap_or(true);
    let mut labels = Vec::new();
    let mut angles = (start, start);
    let mut down = mid - r * k;
    for i in 0..n {
        if v[i] <= 0.0 {
            continue;
        }
        let fill = c.fill(s, Some(i), vary);
        let own = s.e.all("dPt").find(|d| d.val_num("idx") == Some(i as f64));
        let props = own
            .and_then(|d| d.kid("spPr"))
            .or_else(|| s.e.kid("spPr"))
            .cloned();
        let line = c.stroke(props.as_ref(), None);
        let mut label = c.point_label(&p.e, s, i, Some(v[i] / total));
        if apart[i] && bar {
            let tall = v[i] / rest * 2.0 * r * k;
            let b = Area {
                x: two.0 - r * wide / 2.0,
                y: down,
                w: r * wide,
                h: tall,
            };
            down += tall;
            c.rect(b, &fill, line.as_ref());
            if let Some((t, ty, _)) = label {
                labels.push((b.x + b.w / 2.0, b.y + b.h / 2.0, ty, t));
            }
            continue;
        }
        let (at, r, whole, angle) = if apart[i] {
            (two, r * k, rest, &mut angles.1)
        } else {
            (one, r, total, &mut angles.0)
        };
        let sweep = v[i] / whole * 360.0;
        let d = slice(at, 0.0, r, *angle, sweep);
        c.shape(&d, &Fill::Solid(solid(&fill)), line.as_ref(), a);
        if let Some((t, mut ty, pos)) = label.take() {
            let q = (*angle + sweep / 2.0 - 90.0).to_radians();
            if let Some(g) = &mut ty.tag {
                g.root = Some((at.0 + r * q.cos(), at.1 + r * q.sin()));
            }
            let out = pos == "outEnd";
            let rr = if out { r + 4.0 } else { r * 0.7 };
            let mut spot = (at.0 + rr * q.cos(), at.1 + rr * q.sin());
            if out {
                spot = super::beyond(spot, (q.cos(), q.sin()), &t, ty.size);
            }
            labels.push((spot.0, spot.1, ty, t));
        }
        *angle += sweep;
    }
    if sweep > 0.0 {
        let color = c.tone(n, c.total.1.max(n + 1));
        let line = c.stroke(s.e.kid("spPr").cloned().as_ref(), None);
        let own = s.e.all("dPt").find(|d| d.val_num("idx") == Some(n as f64));
        let fill = own
            .and_then(|d| d.kid("spPr"))
            .and_then(|e| c.look.fill(e, c.kit))
            .map_or(color, |f| solid(&f));
        let d = slice(one, 0.0, r, 90.0 - sweep / 2.0, sweep);
        c.shape(&d, &Fill::Solid(fill), line.as_ref(), a);
        // “其他”这一块的名字和份额。
        let mut other = s.clone();
        other.cats.resize(n, String::new());
        other.cats.push(t!("其他").into());
        other.values.push(Some(rest));
        if let Some((t, ty, _)) = c.point_label(&p.e, &other, n, Some(rest / total)) {
            labels.push((one.0 + r * 0.6, one.1, ty, t));
        }
    }
    for (x, y, ty, t) in labels {
        c.lines(x, y, "middle", &ty, &t);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 和 Excel 分的箱一样。
    #[test]
    fn bins_like_excel() {
        let v = [12.0, 18.0, 15.0, 22.0, 27.0, 34.0, 45.0];
        assert_eq!(
            bins(&v, None),
            [("[12, 33]".to_owned(), 5.0), ("(33, 54]".to_owned(), 2.0)]
        );
        let e = parse(r#"<binning intervalClosed="l" overflow="30"><binSize val="10"/></binning>"#);
        let b = bins(&v, e.as_ref());
        assert_eq!(b[0], ("[12, 22)".to_owned(), 3.0));
        assert_eq!(b.last().unwrap(), &("≥ 30".to_owned(), 2.0));
    }

    #[test]
    fn quartiles() {
        let v = [12.0, 15.0, 18.0, 22.0, 27.0, 34.0, 45.0];
        assert_eq!(quartile(&v, 0.25, false), 15.0);
        assert_eq!(quartile(&v, 0.75, false), 34.0);
        assert_eq!(quartile(&v, 0.25, true), 16.5);
    }

    /// 每块的面积和数值成比例，都在给的地方里面。
    #[test]
    fn squares_share_the_area() {
        let a = Area {
            x: 0.0,
            y: 0.0,
            w: 353.0,
            h: 158.0,
        };
        let v = [45.0, 34.0, 27.0, 22.0, 18.0, 15.0, 12.0];
        let r = squares(&v, a);
        let k = 353.0 * 158.0 / 173.0;
        for (v, r) in v.iter().zip(&r) {
            assert!((r.w * r.h - v * k).abs() < 1e-6);
            assert!(r.x >= -1e-9 && r.x + r.w <= 353.0 + 1e-6 && r.y + r.h <= 158.0 + 1e-6);
        }
    }
}
