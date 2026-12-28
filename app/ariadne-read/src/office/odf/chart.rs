//! 图表：换成 Office 的图表零件。

use std::fmt::Write;

use super::super::grid::Area;
use super::super::xml::{El, escape, number};
use super::{BODY, Kind, MASTER, Maker, Odf, Props, draw, formula, length, percent, sheet};

/// 图表自己带的那张数据表。
#[derive(Default)]
struct Local {
    rows: Vec<Vec<(Option<f64>, String)>>,
    /// 一共占了多少内存。
    size: usize,
}

/// 图表的数据表最多占多少内存；几十字节就能写出“重复几千遍的几千遍”。
const MOST: usize = 64 << 20;

impl Local {
    fn read(t: Option<&El>) -> Local {
        let mut out = Local::default();
        if let Some(t) = t {
            out.take(t);
        }
        out
    }

    fn take(&mut self, t: &El) {
        for k in &t.kids {
            match &*k.name {
                "table-row" => {
                    let mut row = Vec::new();
                    let mut size = 0;
                    for c in k.kids.iter().filter(|c| c.name.ends_with("table-cell")) {
                        let v = c
                            .num("value")
                            .filter(|_| c.at("value-type") != Some("string"));
                        let n = c
                            .num("number-columns-repeated")
                            .unwrap_or(1.0)
                            .clamp(1.0, 4096.0) as usize;
                        let words = c.kid("p").map(|p| p.words()).unwrap_or_default();
                        let one = 48 + words.len();
                        let n = n.min((MOST - size) / one);
                        size += one * n;
                        let one = (v.filter(|v| v.is_finite()), words);
                        row.extend(std::iter::repeat_n(one, n));
                    }
                    let size = size + 48;
                    let n = k
                        .num("number-rows-repeated")
                        .unwrap_or(1.0)
                        .clamp(1.0, 4096.0) as usize;
                    let n = n.min((MOST - self.size) / size);
                    self.size += size * n;
                    self.rows.extend(std::iter::repeat_n(row, n));
                }
                "table-rows" | "table-header-rows" | "table-row-group" => self.take(k),
                _ => {}
            }
        }
    }

    fn cells(&self, a: &Area) -> Vec<(Option<f64>, String)> {
        let mut out = Vec::new();
        for r in a.r0..=a.r1.min(a.r0 + 65535) {
            for c in a.c0..=a.c1.min(a.c0 + 255) {
                out.push(
                    self.rows
                        .get(r as usize)
                        .and_then(|x| x.get(c as usize))
                        .cloned()
                        .unwrap_or_default(),
                );
            }
        }
        out
    }
}

struct Chart<'a> {
    m: Maker<'a>,
    local: Local,
    /// 数据都在自己的表里，不去文档的格子里找。
    alone: bool,
    base: Props,
    size: (f64, f64),
}

/// `root` 是图表的文档，`styles` 是它的 styles.xml。
pub fn convert(doc: &Odf, root: &El, styles: Option<&El>, chart: &El) -> String {
    let mut own = Odf::default();
    if let Some(s) = styles {
        own.learn(s, MASTER);
    }
    own.learn(root, BODY);
    if own.fonts.is_empty() {
        own.fonts.clone_from(&doc.fonts);
    }
    let look = own.chain(BODY, "chart", chart.at("style-name").unwrap_or(""));
    let c = Chart {
        m: Maker::new(&own, Kind::Slides),
        local: Local::read(chart.kid("table")),
        alone: doc.kind != Kind::Sheet,
        base: Props::of(&look, "text-properties"),
        size: (
            chart.at("width").and_then(length).unwrap_or(0.0),
            chart.at("height").and_then(length).unwrap_or(0.0),
        ),
    };
    c.run(doc.microsoft, chart, &look)
}

/// 画在一起的一组：同一种图、同一条数值轴。
struct Group {
    class: String,
    second: bool,
    series: Vec<(usize, El)>,
}

impl Chart<'_> {
    fn look(&self, e: &El) -> Vec<El> {
        self.m
            .o
            .chain(BODY, "chart", e.at("style-name").unwrap_or(""))
    }

    fn run(mut self, microsoft: bool, chart: &El, look: &[El]) -> String {
        let whole = Props::of(look, "chart-properties");
        let area = chart.kid("plot-area").cloned().unwrap_or_default();
        // 有的写在整张图上，有的写在绘图区上。
        let mut plot = Props::of(&self.look(&area), "chart-properties");
        plot.0.extend(whole.0.iter().cloned());
        let main = class(chart.at("class").unwrap_or(""));

        let mut groups: Vec<Group> = Vec::new();
        for (i, s) in area.all("series").enumerate() {
            let mut kind = s.at("class").map_or(main.clone(), class);
            // 环形图的每一圈，类型写的都是“饼”。
            if main == "stock" || main == "ring" {
                kind.clone_from(&main);
            }
            let second = s
                .at("attached-axis")
                .is_some_and(|a| a.starts_with("secondary"));
            match groups
                .iter_mut()
                .find(|g| g.class == kind && g.second == second)
            {
                Some(g) => g.series.push((i, s.clone())),
                None => groups.push(Group {
                    class: kind,
                    second,
                    series: vec![(i, s.clone())],
                }),
            }
        }
        // 线画在柱子上面。
        groups.sort_by_key(|g| (matches!(g.class.as_str(), "line" | "scatter"), g.second));

        let axis = |dim: &str, second: bool| {
            area.all("axis")
                .filter(|a| a.at("dimension") == Some(dim))
                .find(|a| a.at("name").is_some_and(|n| n.starts_with("secondary")) == second)
                .cloned()
        };
        let cats = area
            .all("axis")
            .find_map(|a| a.kid("categories"))
            .and_then(|c| c.at("cell-range-address"))
            .map(str::to_owned);
        let mut out = String::new();
        if let Some(t) = chart.kid("title") {
            let mut t = t.clone();
            if let Some(more) = chart.kid("subtitle") {
                let mut n = (*t).clone();
                n.kids.extend(more.kids.iter().cloned());
                t = n.into();
            }
            let _ = write!(
                out,
                "<title>{}{}<overlay val=\"0\"/></title>",
                self.rich(&t, 13.0),
                self.place(&t, false)
            );
        }
        if chart.kid("title").is_none() {
            out.push_str("<autoTitleDeleted val=\"1\"/>");
        }
        out.push_str("<plotArea>");
        let region = area.kid("coordinate-region");
        // 就算写着“自动”，记下来的也是排好以后的位置。
        out.push_str(&region.map_or_else(|| self.place(&area, false), |r| self.place(r, true)));
        let flat = plot.on("vertical");
        for g in &groups {
            let x = self.group(g, &plot, flat, microsoft, &area, cats.as_deref());
            out.push_str(&x);
        }
        let round = matches!(main.as_str(), "circle" | "ring");
        if !round {
            let scatter = matches!(main.as_str(), "scatter" | "bubble");
            for second in [false, true] {
                if !groups.iter().any(|g| g.second == second) {
                    continue;
                }
                let base = if second { 3 } else { 1 };
                let x = self.axis(
                    axis("x", second).as_ref(),
                    scatter,
                    base,
                    base + 1,
                    if flat { "l" } else { "b" },
                    second && axis("x", true).is_none(),
                );
                out.push_str(&x);
                let y = self.axis(
                    axis("y", second).as_ref(),
                    true,
                    base + 1,
                    base,
                    if flat { "b" } else { "l" },
                    false,
                );
                let y = if second {
                    y.replace("<crosses val=\"autoZero\"/>", "<crosses val=\"max\"/>")
                } else {
                    y
                };
                out.push_str(&y);
            }
        }
        // 平面图的底是墙，三维的才有地板。
        if let Some(w) = area.kid("wall") {
            let p = Props::of(&self.look(w), "graphic-properties");
            out.push_str(&self.paint(&p, false, false));
        }
        out.push_str("</plotArea>");
        if let Some(l) = chart.kid("legend") {
            let pos = match l.at("legend-position").unwrap_or("end") {
                "start" => "l",
                "top" => "t",
                "bottom" => "b",
                p if p.starts_with("top") => "tr",
                _ => "r",
            };
            let _ = write!(
                out,
                "<legend><legendPos val=\"{pos}\"/>{}{}</legend>",
                self.place(l, false),
                self.font(l, 10.0)
            );
        }
        let p = Props::of(look, "graphic-properties");
        let paint = self.paint(&p, false, true);
        let base = format!(
            "<txPr><p><pPr>{}</pPr></p></txPr>",
            self.m.o.face(&self.base, false, 10.0).slide("defRPr")
        );
        format!(
            "<chartSpace><style val=\"2\"/><loose val=\"{}\"/><chart>{out}</chart>{paint}{base}</chartSpace>",
            u8::from(!microsoft)
        )
    }

    fn group(
        &mut self,
        g: &Group,
        plot: &Props,
        flat: bool,
        microsoft: bool,
        area: &El,
        cats: Option<&str>,
    ) -> String {
        let tag = match g.class.as_str() {
            "bar" | "gantt" => "barChart",
            "area" => "areaChart",
            "circle" => "pieChart",
            "ring" => "doughnutChart",
            "scatter" => "scatterChart",
            "bubble" => "bubbleChart",
            "radar" | "filled-radar" => "radarChart",
            "stock" => "stockChart",
            "surface" => "surfaceChart",
            _ => "lineChart",
        };
        let mut o = format!("<{tag}>");
        let first = g
            .series
            .first()
            .map(|s| Props::of(&self.look(&s.1), "chart-properties"))
            .unwrap_or_default();
        let on = |n: &str| plot.on(n) || first.on(n);
        // 微软没有“填满的雷达图”这一类，只看得出有填充、没有线。
        let ink = g
            .series
            .first()
            .map(|s| Props::of(&self.look(&s.1), "graphic-properties"))
            .unwrap_or_default();
        let filled = g.class == "filled-radar"
            || g.class == "radar"
                && ink.at("fill") == Some("solid")
                && ink.at("stroke") == Some("none");
        let grouping = if on("percentage") {
            "percentStacked"
        } else if on("stacked") {
            "stacked"
        } else if tag == "barChart" {
            "clustered"
        } else {
            "standard"
        };
        let _ = write!(
            o,
            "<barDir val=\"{}\"/><grouping val=\"{grouping}\"/><varyColors val=\"{}\"/>",
            if flat { "bar" } else { "col" },
            u8::from(matches!(tag, "pieChart" | "doughnutChart"))
        );
        if tag == "radarChart" {
            let _ = write!(
                o,
                "<radarStyle val=\"{}\"/>",
                if filled { "filled" } else { "marker" }
            );
        }
        let domains = |s: &El| -> Vec<String> {
            s.all("domain")
                .filter_map(|d| d.at("cell-range-address"))
                .map(str::to_owned)
                .collect()
        };
        // 没写横坐标的，用第一组的。
        let shared = g
            .series
            .iter()
            .map(|s| domains(&s.1))
            .find(|d| !d.is_empty())
            .unwrap_or_default();
        let mut list: Vec<&(usize, El)> = g.series.iter().collect();
        if microsoft && tag == "areaChart" && grouping == "standard" {
            // 微软把前后的次序倒过来存。
            list.reverse();
        }
        if tag == "stockChart" {
            // 开放文档里是开、低、高、收，这边是开、高、低、收。
            match list.len() {
                4 => list.swap(1, 2),
                3 => list.swap(0, 1),
                _ => {}
            }
        }
        for (i, s) in list {
            let look = self.look(s);
            let (p, paint) = (
                Props::of(&look, "chart-properties"),
                Props::of(&look, "graphic-properties"),
            );
            let _ = write!(o, "<ser><idx val=\"{i}\"/>");
            if let Some(a) = s.at("label-cell-address") {
                let _ = write!(o, "<tx>{}</tx>", self.refer(a, false));
            } else if let Some(t) = s.at("label-string") {
                let _ = write!(o, "<tx><v>{}</v></tx>", escape(t.trim_matches('"')));
            }
            let lines = matches!(tag, "lineChart" | "scatterChart" | "radarChart") && !filled;
            let inked = paint.at("stroke").is_some()
                || !microsoft
                    && (paint.at("stroke-color").is_some() || paint.at("stroke-width").is_some());
            let drawn = !matches!(tag, "scatterChart") || inked || on("lines") || p.on("lines");
            if lines {
                let solid = paint.at("stroke") != Some("none") && drawn;
                let line = if !solid {
                    "<ln><noFill/></ln>".into()
                } else if paint.at("stroke-color").is_some() || paint.at("stroke").is_some() {
                    draw::stroke(&self.m, &paint, true)
                } else {
                    String::new()
                };
                if !line.is_empty() {
                    let _ = write!(o, "<spPr>{line}</spPr>");
                }
                let mut marks = p.0.clone();
                marks.extend(plot.0.iter().cloned());
                o.push_str(&self.marker(&Props(marks), &paint, *i));
            } else {
                o.push_str(&self.paint(&paint, true, true));
            }
            if let Some(v) = p.at("pie-offset").and_then(number).filter(|v| *v > 0.0) {
                let _ = write!(o, "<explosion val=\"{v}\"/>");
            }
            let mut at = 0;
            let mut labels = String::new();
            for d in s.all("data-point") {
                let n = d.num("repeated").unwrap_or(1.0).clamp(1.0, 65536.0) as usize;
                let own = self.look(d);
                let (dp, dg) = (
                    Props::of(&own, "chart-properties"),
                    Props::of(&own, "graphic-properties"),
                );
                let mut paint = self.paint(&dg, true, true);
                if lines {
                    paint.clear();
                }
                let out = dp.at("pie-offset").and_then(number);
                let mut said = dp.clone();
                let l = d
                    .kid("data-label")
                    .map(|l| self.look(l))
                    .unwrap_or_default();
                said.0.extend(Props::of(&l, "chart-properties").0);
                let mut words = Props::of(&own, "text-properties");
                words.0.extend(Props::of(&l, "text-properties").0);
                if (paint.is_empty() && out.is_none() && said.at("data-label-number").is_none())
                    || n > 4096
                {
                    at += n;
                    continue;
                }
                for k in at..at + n {
                    let _ = write!(o, "<dPt><idx val=\"{k}\"/>{paint}");
                    if let Some(v) = out {
                        let _ = write!(o, "<explosion val=\"{v}\"/>");
                    }
                    o.push_str("</dPt>");
                    if said.at("data-label-number").is_some() {
                        let _ = write!(
                            labels,
                            "<dLbl><idx val=\"{k}\"/>{}</dLbl>",
                            self.label(&said, &words, &g.class)
                                .unwrap_or_else(|| "<delete val=\"1\"/>".into())
                        );
                    }
                }
                at += n;
            }
            let l = s
                .kid("data-label")
                .map(|l| self.look(l))
                .unwrap_or_default();
            let mut said = p.clone();
            said.0.extend(Props::of(&l, "chart-properties").0);
            said.0.extend(plot.0.iter().cloned());
            let mut words = Props::of(&look, "text-properties");
            words.0.extend(Props::of(&l, "text-properties").0);
            let all = self.label(&said, &words, &g.class);
            if all.is_some() || !labels.is_empty() {
                let none = "<showVal val=\"0\"/><showCatName val=\"0\"/><showSerName val=\"0\"/><showPercent val=\"0\"/>".to_owned();
                let _ = write!(o, "<dLbls>{labels}{}</dLbls>", all.unwrap_or(none));
            }
            for c in s.all("regression-curve") {
                let look = self.look(c);
                let q = Props::of(&look, "chart-properties");
                let kind = match q.at("regression-type") {
                    Some("linear") => "linear",
                    Some("logarithmic") => "log",
                    Some("exponential") => "exp",
                    Some("power") => "power",
                    Some("polynomial") => "poly",
                    Some("moving-average") => "movingAvg",
                    _ => continue,
                };
                let line = draw::stroke(&self.m, &Props::of(&look, "graphic-properties"), true);
                let _ = write!(
                    o,
                    "<trendline><spPr>{line}</spPr><trendlineType val=\"{kind}\"/>"
                );
                for (name, tag) in [
                    ("regression-max-degree", "order"),
                    ("regression-period", "period"),
                    ("regression-extrapolate-forward", "forward"),
                    ("regression-extrapolate-backward", "backward"),
                ] {
                    if let Some(v) = q.at(name).and_then(number) {
                        let _ = write!(o, "<{tag} val=\"{v}\"/>");
                    }
                }
                if q.on("regression-force-intercept") {
                    let v = q.at("regression-intercept-value").and_then(number);
                    let _ = write!(o, "<intercept val=\"{}\"/>", v.unwrap_or(0.0));
                }
                if let Some(e) = c.kid("equation") {
                    for (name, tag) in [
                        ("display-equation", "dispEq"),
                        ("display-r-square", "dispRSqr"),
                    ] {
                        let on = u8::from(e.at(name) == Some("true"));
                        let _ = write!(o, "<{tag} val=\"{on}\"/>");
                    }
                }
                o.push_str("</trendline>");
            }
            for e in s.all("error-indicator") {
                let look = self.look(e);
                let q = Props::of(&look, "chart-properties");
                let (up, down) = (q.on("error-upper-indicator"), q.on("error-lower-indicator"));
                let get = |n: &str| q.at(n).and_then(number).unwrap_or(0.0);
                let kind = match q.at("error-category") {
                    Some("percentage") => {
                        let v = q.at("error-percentage");
                        let v = v.and_then(|v| percent(v).map(|p| p * 100.0).or(number(v)));
                        format!("percentage|<val val=\"{}\"/>", v.unwrap_or(0.0))
                    }
                    Some("error-margin") => {
                        format!("percentage|<val val=\"{}\"/>", get("error-margin"))
                    }
                    Some("constant") => {
                        let one =
                            |v: f64| format!("<numLit><pt idx=\"0\"><v>{v}</v></pt></numLit>");
                        let (u, d) = (get("error-upper-limit"), get("error-lower-limit"));
                        if (u - d).abs() < 1e-12 || !up || !down {
                            let v = if up { u } else { d };
                            format!("fixedVal|<val val=\"{v}\"/>")
                        } else {
                            format!("cust|<plus>{}</plus><minus>{}</minus>", one(u), one(d))
                        }
                    }
                    Some("standard-deviation") => "stdDev|<val val=\"1\"/>".into(),
                    Some("standard-error") => "stdErr|".into(),
                    Some("cell-range") => format!(
                        "cust|<plus>{}</plus><minus>{}</minus>",
                        self.refer(q.at("error-upper-range").unwrap_or(""), true),
                        self.refer(q.at("error-lower-range").unwrap_or(""), true)
                    ),
                    _ => continue,
                };
                let ends = match (up, down) {
                    (true, true) => "both",
                    (true, _) => "plus",
                    (_, true) => "minus",
                    _ => continue,
                };
                let (kind, how) = kind.split_once('|').unwrap_or((&kind, ""));
                let line = draw::stroke(&self.m, &Props::of(&look, "graphic-properties"), true);
                let _ = write!(
                    o,
                    "<errBars><errDir val=\"{}\"/><errBarType val=\"{ends}\"/><errValType val=\"{kind}\"/>{how}<spPr>{line}</spPr></errBars>",
                    if e.at("dimension") == Some("x") {
                        "x"
                    } else {
                        "y"
                    }
                );
            }
            let own = domains(s);
            let own = if own.is_empty() { &shared } else { &own };
            let values = s.at("values-cell-range-address").unwrap_or("");
            match tag {
                "scatterChart" => {
                    if let Some(x) = own.first() {
                        let _ = write!(o, "<xVal>{}</xVal>", self.refer(x, true));
                    }
                    let _ = write!(o, "<yVal>{}</yVal>", self.refer(values, true));
                }
                "bubbleChart" => {
                    // 先写纵坐标，再写横坐标，值是大小；微软写反了。
                    let (x, y) = if microsoft {
                        (own.first(), own.get(1))
                    } else {
                        (own.get(1), own.first())
                    };
                    if let Some(x) = x {
                        let _ = write!(o, "<xVal>{}</xVal>", self.refer(x, true));
                    }
                    if let Some(y) = y {
                        let _ = write!(o, "<yVal>{}</yVal>", self.refer(y, true));
                    }
                    let _ = write!(o, "<bubbleSize>{}</bubbleSize>", self.refer(values, true));
                }
                _ => {
                    if let Some(c) = cats {
                        let _ = write!(o, "<cat>{}</cat>", self.refer(c, false));
                    }
                    let _ = write!(o, "<val>{}</val>", self.refer(values, true));
                }
            }
            if p.at("interpolation")
                .or_else(|| plot.at("interpolation"))
                .is_some_and(|i| i.contains("spline"))
            {
                o.push_str("<smooth val=\"1\"/>");
            } else {
                o.push_str("<smooth val=\"0\"/>");
            }
            o.push_str("</ser>");
        }
        match tag {
            "barChart" => {
                // 柱子的宽窄写在数值轴上。
                let y = area
                    .all("axis")
                    .filter(|a| a.at("dimension") == Some("y"))
                    .find(|a| a.at("name").is_some_and(|n| n.starts_with("secondary")) == g.second);
                let p = y
                    .map(|y| Props::of(&self.look(y), "chart-properties"))
                    .unwrap_or_default();
                let get = |n: &str| p.at(n).and_then(number);
                let _ = write!(
                    o,
                    "<gapWidth val=\"{}\"/><overlap val=\"{}\"/>",
                    get("gap-width").unwrap_or(100.0),
                    get("overlap").unwrap_or(if grouping == "clustered" { 0.0 } else { 100.0 })
                );
            }
            "pieChart" | "doughnutChart" => {
                let v = plot.at("angle-offset").and_then(number);
                // Office 从正上方起顺时针数；LibreOffice 从右边起逆时针数，扇形也默认逆时针排。
                if microsoft {
                    let _ = write!(o, "<firstSliceAng val=\"{}\"/>", v.unwrap_or(0.0));
                } else {
                    let turned = area.all("axis").any(|a| {
                        Props::of(&self.look(a), "chart-properties").on("reverse-direction")
                    });
                    let _ = write!(
                        o,
                        "<firstSliceAng val=\"{}\"/><counter val=\"{}\"/>",
                        (90.0 - v.unwrap_or(90.0)).rem_euclid(360.0),
                        u8::from(!turned)
                    );
                }
                // LibreOffice 的圈都一样宽，中间空出一圈。
                let hole = if microsoft {
                    50.0
                } else {
                    100.0 / (g.series.len() + 1) as f64
                };
                let _ = write!(o, "<holeSize val=\"{hole}\"/>");
            }
            "scatterChart" => o.push_str("<scatterStyle val=\"lineMarker\"/>"),
            "stockChart" => o.push_str("<hiLowLines/>"),
            _ => {}
        }
        let base = if g.second { 3 } else { 1 };
        let _ = write!(
            o,
            "<axId val=\"{base}\"/><axId val=\"{}\"/></{tag}>",
            base + 1
        );
        o
    }

    /// 引用的格子，连同值。
    fn refer(&self, address: &str, numeric: bool) -> String {
        let f = areas(address)
            .iter()
            .map(|a| formula::reference(a))
            .collect::<Vec<_>>()
            .join(",");
        let mut o = format!("<f>{}</f>", escape(&f));
        let own = self.alone || f.contains("local-table");
        let mut list = Vec::new();
        for a in f.split(',').filter(|_| own) {
            if let Some(a) = Area::parse(&a.rsplit('!').next().unwrap_or("").replace('$', "")) {
                list.extend(self.local.cells(&a));
            }
        }
        let tag = if numeric { "num" } else { "str" };
        if own {
            let _ = write!(o, "<{tag}Cache><ptCount val=\"{}\"/>", list.len());
            for (i, (v, t)) in list.iter().enumerate() {
                let v = if numeric {
                    v.map(|v| v.to_string())
                } else if t.is_empty() {
                    v.map(|v| v.to_string())
                } else {
                    Some(escape(t))
                };
                if let Some(v) = v {
                    let _ = write!(o, "<pt idx=\"{i}\"><v>{v}</v></pt>");
                }
            }
            let _ = write!(o, "</{tag}Cache>");
        }
        format!("<{tag}Ref>{o}</{tag}Ref>")
    }

    fn paint(&mut self, p: &Props, bare: bool, solid: bool) -> String {
        // 没说颜色的，用默认的一套。
        if p.at("fill").is_none() && p.at("fill-color").is_none() && p.at("stroke").is_none() {
            return if bare {
                String::new()
            } else {
                "<spPr><noFill/><ln><noFill/></ln></spPr>".into()
            };
        }
        let fill = if p.at("fill").is_none() && p.at("fill-color").is_none() && bare {
            String::new()
        } else {
            self.m.fill(p, solid)
        };
        // 图片在另一个零件里，带不过来。
        let fill = if fill.contains("<blip") {
            "<solidFill><srgbClr val=\"BFBFBF\"/></solidFill>".into()
        } else {
            fill
        };
        let line = draw::stroke(&self.m, p, false);
        format!("<spPr>{fill}{line}</spPr>")
    }

    fn marker(&mut self, p: &Props, paint: &Props, i: usize) -> String {
        let kind = match (
            p.at("symbol-type").unwrap_or("none"),
            p.at("symbol-name").unwrap_or(""),
        ) {
            ("none", _) => return "<marker><symbol val=\"none\"/></marker>".into(),
            ("named-symbol", n) => match n {
                "square" => "square",
                "circle" => "circle",
                "star" => "star",
                "x" => "x",
                "plus" => "plus",
                "asterisk" => "star",
                "horizontal-bar" => "dash",
                "vertical-bar" => "dot",
                n if n.starts_with("arrow") => "triangle",
                _ => "diamond",
            },
            _ => [
                "square", "diamond", "triangle", "x", "star", "circle", "plus",
            ][i % 7],
        };
        let size = p.len("symbol-width").unwrap_or(7.0).clamp(2.0, 72.0);
        let color = paint
            .at("fill-color")
            .or_else(|| paint.at("stroke-color"))
            .and_then(super::ink);
        let color = color.map(|c| format!("<spPr><solidFill><srgbClr val=\"{c}\"/></solidFill><ln w=\"9525\"><solidFill><srgbClr val=\"{c}\"/></solidFill></ln></spPr>")).unwrap_or_default();
        format!("<marker><symbol val=\"{kind}\"/><size val=\"{size}\"/>{color}</marker>")
    }

    /// 数据标签；什么都不显示是 `None`。
    fn label(&self, p: &Props, words: &Props, class: &str) -> Option<String> {
        let number = p.at("data-label-number").unwrap_or("none");
        let (value, share) = (number.starts_with("value"), number.contains("percentage"));
        let (text, series) = (p.on("data-label-text"), p.on("data-label-series"));
        if !(value || share || text || series) {
            return None;
        }
        let round = matches!(class, "circle" | "ring");
        let pos = match p.at("label-position").unwrap_or("") {
            "center" => "ctr",
            "inside" => "inEnd",
            "near-origin" => "inBase",
            "avoid-overlap" if round => "bestFit",
            "outside" | "avoid-overlap" => "outEnd",
            "top" | "top-left" | "top-right" => {
                if class == "bar" {
                    "outEnd"
                } else {
                    "t"
                }
            }
            "bottom" | "bottom-left" | "bottom-right" => "b",
            "left" => "l",
            "right" => "r",
            _ if round => "bestFit",
            _ if class == "bar" => "outEnd",
            _ => "t",
        };
        let mut words = words.clone();
        words.0.extend(self.base.0.iter().cloned());
        let sep = p
            .kid("label-separator")
            .map(|s| {
                if s.find("line-break").is_some() {
                    "\n".into()
                } else {
                    s.words()
                }
            })
            .unwrap_or_else(|| " ".into());
        let bit = |b: bool| u8::from(b);
        Some(format!(
            "<txPr><p><pPr>{}</pPr></p></txPr><dLblPos val=\"{pos}\"/><showVal val=\"{}\"/><showCatName val=\"{}\"/><showSerName val=\"{}\"/><showPercent val=\"{}\"/><separator>{}</separator>",
            self.m.o.face(&words, false, 10.0).slide("defRPr"),
            bit(value),
            bit(text),
            bit(series),
            bit(share),
            escape(&sep)
        ))
    }

    fn axis(
        &mut self,
        a: Option<&El>,
        value: bool,
        id: u32,
        other: u32,
        pos: &str,
        hidden: bool,
    ) -> String {
        let tag = if value { "valAx" } else { "catAx" };
        let e = a.cloned().unwrap_or_default();
        let look = self.look(&e);
        let p = Props::of(&look, "chart-properties");
        let get = |n: &str| p.at(n).and_then(number);
        let mut o = format!("<{tag}><axId val=\"{id}\"/><scaling>");
        if p.on("logarithmic") {
            o.push_str("<logBase val=\"10\"/>");
        }
        let _ = write!(
            o,
            "<orientation val=\"{}\"/>",
            if p.on("reverse-direction") {
                "maxMin"
            } else {
                "minMax"
            }
        );
        for (n, t) in [("maximum", "max"), ("minimum", "min")] {
            if let Some(v) = get(n).filter(|_| value) {
                let _ = write!(o, "<{t} val=\"{v}\"/>");
            }
        }
        let gone = hidden
            || a.is_none()
            || p.at("visible") == Some("false") && p.at("display-label") == Some("false")
            || p.at("visible") == Some("false")
                && self
                    .m
                    .o
                    .style(BODY, "chart", e.at("style-name").unwrap_or(""))
                    .is_some();
        let _ = write!(
            o,
            "</scaling><delete val=\"{}\"/><axPos val=\"{pos}\"/>",
            u8::from(gone)
        );
        for g in e.all("grid") {
            let line = draw::stroke(
                &self.m,
                &Props::of(&self.look(g), "graphic-properties"),
                true,
            );
            let class = if g.at("class") == Some("minor") {
                "minor"
            } else {
                "major"
            };
            let _ = write!(
                o,
                "<{class}Gridlines><spPr>{line}</spPr></{class}Gridlines>"
            );
        }
        if let Some(t) = e.kid("title") {
            let _ = write!(
                o,
                "<title>{}{}</title>",
                self.rich(t, 9.0),
                self.place(t, false)
            );
        }
        let code = look
            .iter()
            .find_map(|s| s.at("data-style-name"))
            .map(|n| sheet::code(self.m.o, BODY, n, 0))
            .filter(|c| !c.is_empty());
        if let Some(c) = code {
            let _ = write!(
                o,
                "<numFmt formatCode=\"{}\" sourceLinked=\"{}\"/>",
                escape(&c),
                u8::from(p.on("link-data-style-to-source"))
            );
        }
        let labels = match (p.at("display-label"), p.at("axis-label-position")) {
            (Some("false"), _) => "none",
            (_, Some("outside-start")) => "low",
            (_, Some("outside-end")) => "high",
            _ => "nextTo",
        };
        let _ = write!(o, "<tickLblPos val=\"{labels}\"/>");
        let line = Props::of(&look, "graphic-properties");
        let _ = write!(
            o,
            "<spPr>{}</spPr>{}",
            draw::stroke(&self.m, &line, true),
            self.font(&e, 10.0)
        );
        let _ = write!(o, "<crossAx val=\"{other}\"/>");
        let _ = match p.at("axis-position").unwrap_or("start") {
            "end" => write!(o, "<crosses val=\"max\"/>"),
            v => match number(v).filter(|v| *v != 0.0) {
                Some(v) => write!(o, "<crossesAt val=\"{v}\"/>"),
                None => write!(o, "<crosses val=\"autoZero\"/>"),
            },
        };
        if let Some(v) = get("interval-major").filter(|v| *v > 0.0 && value) {
            let _ = write!(o, "<majorUnit val=\"{v}\"/>");
            if let Some(n) = get("interval-minor-divisor").filter(|n| *n >= 1.0) {
                let _ = write!(o, "<minorUnit val=\"{}\"/>", v / n);
            }
        }
        let _ = write!(o, "</{tag}>");
        o
    }

    fn font(&self, e: &El, size: f64) -> String {
        let look = self.look(e);
        let mut t = Props::of(&look, "text-properties");
        t.0.extend(self.base.0.iter().cloned());
        format!(
            "<txPr>{}<p><pPr>{}</pPr></p></txPr>",
            turned(&Props::of(&look, "chart-properties")),
            self.m.o.face(&t, false, size).slide("defRPr")
        )
    }

    fn rich(&self, e: &El, size: f64) -> String {
        let look = self.look(e);
        let mut o = format!(
            "<tx><rich>{}",
            turned(&Props::of(&look, "chart-properties"))
        );
        for p in e.all("p") {
            // 字的样子可能写在里面的一截上。
            let span = p
                .kid("span")
                .and_then(|s| s.at("style-name"))
                .map(|n| self.m.o.chain(BODY, "text", n))
                .unwrap_or_default();
            let mut t = Props::of(&span, "text-properties");
            t.0.extend(Props::of(&look, "text-properties").0);
            t.0.extend(self.base.0.iter().cloned());
            let f = self.m.o.face(&t, false, size);
            let _ = write!(
                o,
                "<p><pPr>{}</pPr><r>{}<t>{}</t></r></p>",
                f.slide("defRPr"),
                f.slide("rPr"),
                escape(&p.words())
            );
        }
        o.push_str("</rich></tx>");
        o
    }

    /// 写明了的位置。`inner` 是不含坐标轴文字的绘图区。
    fn place(&self, e: &El, inner: bool) -> String {
        let get = |n: &str| e.at(n).and_then(length);
        let (Some(x), Some(y)) = (get("x"), get("y")) else {
            return String::new();
        };
        if self.size.0 < 1.0 || self.size.1 < 1.0 {
            return String::new();
        }
        let mut o = String::from("<layout><manualLayout>");
        if inner {
            o.push_str("<layoutTarget val=\"inner\"/>");
        }
        let _ = write!(
            o,
            "<xMode val=\"edge\"/><yMode val=\"edge\"/><x val=\"{}\"/><y val=\"{}\"/>",
            x / self.size.0,
            y / self.size.1
        );
        if let (Some(w), Some(h)) = (get("width"), get("height")) {
            let _ = write!(
                o,
                "<w val=\"{}\"/><h val=\"{}\"/>",
                w / self.size.0,
                h / self.size.1
            );
        }
        o.push_str("</manualLayout></layout>");
        o
    }
}

fn class(s: &str) -> String {
    s.rsplit(':').next().unwrap_or("").to_owned()
}

fn turned(p: &Props) -> String {
    let a = p
        .at("rotation-angle")
        .and_then(|a| number(a.trim_end_matches("deg")))
        .unwrap_or(0.0)
        .rem_euclid(360.0);
    let a = if a > 180.0 { a - 360.0 } else { a };
    if a == 0.0 {
        String::new()
    } else {
        format!("<bodyPr rot=\"{}\"/>", (-a * 60000.0).round())
    }
}

/// 几块区域，空格隔开；表名里也可能有空格。
fn areas(s: &str) -> Vec<&str> {
    let mut quoted = false;
    s.split(move |c| {
        if c == '\'' {
            quoted = !quoted;
        }
        c == ' ' && !quoted
    })
    .filter(|a| !a.is_empty())
    .collect()
}
