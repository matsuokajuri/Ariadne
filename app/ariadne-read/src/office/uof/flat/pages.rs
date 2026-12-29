//! 版面：文字的分节，和一张张幻灯片。

use std::collections::HashMap;
use std::fmt::Write;

use super::super::super::xml::{El, truth};
use super::super::{Uof, attr, ink, on};
use super::art::Spot;
use super::{Flat, count};

/// 纸有多大：写明的宽和高，和横放竖放。
fn paper(u: &Uof<'_>, e: &El, usual: (f64, f64)) -> (f64, f64) {
    let p = e.kid("纸张");
    let get = |n: &str| {
        let v = p.and_then(|p| u.at(p, n));
        v.filter(|v| (20.0..20_000.0).contains(v))
    };
    let (w, h) = (
        get("宽度").unwrap_or(usual.0),
        get("高度").unwrap_or(usual.1),
    );
    match e
        .kid("纸张方向")
        .map(|d| d.words())
        .as_deref()
        .map(str::trim)
    {
        Some("landscape") if w < h => (h, w),
        Some("portrait") if w > h => (h, w),
        _ => (w, h),
    }
}

impl<'a> Flat<'a, '_> {
    /// 从这里起换一种版面。
    pub fn section(&mut self, e: &'a El) {
        let u = self.u;
        let Some(p) = e.kid("节属性") else { return };
        let n = self.next("M");
        let (w, h) = paper(u, p, (595.3, 841.9));
        let edge = p.kid("页边距");
        let gap = |k: &str, d: f64| {
            let v = edge.and_then(|e| u.at(e, k));
            v.filter(|v| (0.0..2000.0).contains(v)).unwrap_or(d)
        };
        let (mut top, mut bottom) = (gap("上", 72.0), gap("下", 72.0));
        let (mut left, right) = (gap("左", 90.0), gap("右", 90.0));
        if let Some(g) = p.kid("装订线") {
            let v = u.at(g, "距边界").filter(|v| (0.0..300.0).contains(v));
            if g.at("位置") == Some("top") {
                top += v.unwrap_or(0.0);
            } else {
                left += v.unwrap_or(0.0);
            }
        }
        // 页边距是正文离纸边多远，页眉在它里面。
        let mut bands = String::new();
        let mut words = String::new();
        for (tag, k, side) in [
            ("header", "页眉", &mut top),
            ("footer", "页脚", &mut bottom),
        ] {
            let Some(b) = p.kid(k) else { continue };
            let kept = (self.page.take(), self.turn.take(), self.link.take());
            let mut text = |of: &str| -> Option<String> {
                let k = b.kid(&format!("{of}{k}"))?;
                let mut out = String::new();
                self.blocks(&k.kids, &mut out);
                Some(out)
            };
            let (first, odd, even) = (text("首页"), text("奇数页"), text("偶数页"));
            (self.page, self.turn, self.link) = kept;
            // 写明各页一样的，只看奇数页的。
            let split = |n: &str| on(p, n) != Some(false);
            let first = first.filter(|_| split("首页页眉页脚不同"));
            let even = even.filter(|_| split("奇偶页页眉页脚不同"));
            if first.is_none() && odd.is_none() && even.is_none() {
                continue;
            }
            let _ = write!(
                words,
                "<style:{tag}>{}</style:{tag}>",
                odd.unwrap_or_default()
            );
            if let Some(t) = even {
                let _ = write!(words, "<style:{tag}-left>{t}</style:{tag}-left>");
            }
            if let Some(t) = first {
                let _ = write!(words, "<style:{tag}-first>{t}</style:{tag}-first>");
            }
            let far = p.kid(&format!("{k}位置")).and_then(|l| u.at(l, "距边界"));
            let far = far.filter(|f| (0.0..*side - 1.0).contains(f));
            let _ = write!(
                bands,
                "<style:{tag}-style><style:header-footer-properties fo:min-height=\"{}pt\"/></style:{tag}-style>",
                far.map_or(0.0, |f| *side - f)
            );
            if let Some(f) = far {
                *side = f;
            }
        }
        let mut look = format!(
            " fo:page-width=\"{w}pt\" fo:page-height=\"{h}pt\" fo:margin-top=\"{top}pt\" fo:margin-bottom=\"{bottom}pt\" fo:margin-left=\"{left}pt\" fo:margin-right=\"{right}pt\""
        );
        if w > h {
            attr(&mut look, "style:print-orientation", "landscape");
        }
        let way = p.kid("文字排列方向").map(|d| d.words());
        if way.is_some_and(|d| d.trim().starts_with("vert-r2l")) {
            attr(&mut look, "style:writing-mode", "tb-rl");
        }
        if let Some(c) = p.kid("填充").and_then(|f| self.flat_color(f)) {
            attr(&mut look, "fo:background-color", &format!("#{c}"));
        }
        if let Some(b) = p.kid("边框") {
            self.edges(b, &mut look);
        }
        if let Some(s) = p.kid("页码设置") {
            if let Some(f) = s.at("格式") {
                attr(&mut look, "style:num-format", count(f));
            }
            self.first = s.num("起始编号").filter(|n| (0.0..1e6).contains(n));
        }
        let cols = p.kid("分栏").map(|c| columns(u, c)).unwrap_or_default();
        let _ = write!(
            self.auto,
            "<style:page-layout style:name=\"{n}\"><style:page-layout-properties{look}>{cols}</style:page-layout-properties>{bands}</style:page-layout>"
        );
        let _ = write!(
            self.masters,
            "<style:master-page style:name=\"{n}\" style:page-layout-name=\"{n}\">{words}</style:master-page>"
        );
        self.page = Some(n);
    }

    // ---- 幻灯片 ----

    pub fn slides(&mut self, e: &'a El) -> Option<String> {
        let u = self.u;
        let rules = e.kid("公用处理规则");
        let mut sizes: HashMap<&str, (f64, f64)> = HashMap::new();
        let mut usual = (720.0, 540.0);
        for (i, s) in rules
            .and_then(|r| r.kid("页面设置集"))
            .iter()
            .flat_map(|s| s.all("页面设置"))
            .enumerate()
        {
            // 横放竖放在这里是按写好的宽高算的，不再换。
            let p = s.kid("纸张");
            let get = |n: &str| {
                p.and_then(|p| u.at(p, n))
                    .filter(|v| (20.0..20_000.0).contains(v))
            };
            let size = (get("宽度").unwrap_or(720.0), get("高度").unwrap_or(540.0));
            if i == 0 {
                usual = size;
            }
            if let Some(id) = s.at("标识符") {
                sizes.insert(id, size);
            }
        }
        let body = e.kid("主体")?;
        let mut masters: HashMap<&str, String> = HashMap::new();
        for m in body.kid("母版集").iter().flat_map(|s| s.all("母版")) {
            if m.at("类型").is_some_and(|t| t != "slide") {
                continue;
            }
            let Some(id) = m.at("标识符") else {
                continue;
            };
            let size = m.at("页面设置引用").and_then(|p| sizes.get(p)).copied();
            let n = self.master(m, size.unwrap_or(usual));
            masters.insert(id, n);
        }
        let mut bare = None;
        let mut out = String::new();
        let list = body.kid("幻灯片集")?;
        for s in list.all("幻灯片") {
            let known = s.at("母版引用").and_then(|m| masters.get(m)).cloned();
            let master = match known {
                Some(n) => n,
                None => bare
                    .get_or_insert_with(|| {
                        let n = self.next("M");
                        self.sheet(&n, usual, "");
                        let _ = write!(
                            self.masters,
                            "<style:master-page style:name=\"{n}\" style:page-layout-name=\"{n}\"/>"
                        );
                        n
                    })
                    .clone(),
            };
            let shown = |n: &str| s.at(n).is_none_or(truth);
            let mut look = String::new();
            if let Some(b) = s.kid("背景") {
                self.fill(Some(b), &mut look);
            }
            if !shown("显示背景") {
                attr(&mut look, "presentation:background-visible", "false");
            }
            if !shown("显示背景对象") {
                attr(
                    &mut look,
                    "presentation:background-objects-visible",
                    "false",
                );
            }
            if !shown("显示") {
                attr(&mut look, "presentation:visibility", "hidden");
            }
            let style = self.backdrop(&look);
            out.push_str("<draw:page");
            attr(&mut out, "draw:name", s.at("名称").unwrap_or(""));
            let _ = write!(
                out,
                " draw:style-name=\"{style}\" draw:master-page-name=\"{master}\">"
            );
            self.placed(s, false, &mut out);
            if let Some(n) = s.kid("幻灯片备注") {
                let mut text = String::new();
                for a in n.all("锚点") {
                    let hold = a.at("占位符").unwrap_or("");
                    let g = a.at("图形引用").and_then(|i| u.shapes.get(i));
                    let words = g.and_then(|g| g.kid("文本内容"));
                    // 备注页上还有缩略图、页眉、页码这些。
                    if matches!(hold, "" | "notes" | "text" | "outline" | "subtitle")
                        && let Some(t) = words
                    {
                        self.blocks(&t.kids, &mut text);
                    }
                }
                if !text.is_empty() {
                    let _ = write!(
                        out,
                        "<presentation:notes><draw:frame presentation:class=\"notes\"><draw:text-box>{text}</draw:text-box></draw:frame></presentation:notes>"
                    );
                }
            }
            out.push_str("</draw:page>");
        }
        Some(out)
    }

    /// 一页纸的大小。
    fn sheet(&mut self, name: &str, (w, h): (f64, f64), more: &str) {
        let _ = write!(
            self.auto,
            "<style:page-layout style:name=\"{name}\"><style:page-layout-properties fo:page-width=\"{w}pt\" fo:page-height=\"{h}pt\" fo:margin=\"0pt\"{more}/></style:page-layout>"
        );
    }

    fn backdrop(&mut self, look: &str) -> String {
        let n = self.next("d");
        let _ = write!(
            self.auto,
            "<style:style style:family=\"drawing-page\" style:name=\"{n}\"><style:drawing-page-properties{look}/></style:style>"
        );
        n
    }

    fn master(&mut self, m: &'a El, size: (f64, f64)) -> String {
        let n = self.next("M");
        self.sheet(&n, size, "");
        let mut look = String::new();
        if let Some(b) = m.kid("背景") {
            self.fill(Some(b), &mut look);
        }
        let style = self.backdrop(&look);
        let mut out = String::new();
        self.placed(m, true, &mut out);
        let _ = write!(
            self.masters,
            "<style:master-page style:name=\"{n}\" style:page-layout-name=\"{n}\" draw:style-name=\"{style}\">{out}</style:master-page>"
        );
        n
    }

    /// 摆在一页上的图形。母版上的占位符只是样板，不要。
    fn placed(&mut self, page: &'a El, master: bool, out: &mut String) {
        for a in page.all("锚点") {
            if master && a.at("占位符").is_some_and(|p| !p.is_empty()) {
                continue;
            }
            let get = |n: &str| self.u.at(a, n).unwrap_or(0.0);
            let spot = Spot {
                x: get("x坐标"),
                y: get("y坐标"),
                w: get("宽度"),
                h: get("高度"),
            };
            if let Some(id) = a.at("图形引用") {
                let s = self.shape(id, spot, "", "", 0);
                out.push_str(&s);
            }
        }
    }
}

/// 分栏。
fn columns(u: &Uof<'_>, c: &El) -> String {
    let n = c.num("栏数").unwrap_or(1.0);
    if !(2.0..=45.0).contains(&n) {
        return String::new();
    }
    let all: Vec<(f64, f64)> = c
        .all("栏")
        .map(|k| {
            (
                u.at(k, "宽度").unwrap_or(0.0),
                u.at(k, "间距").unwrap_or(0.0),
            )
        })
        .collect();
    let gap = all.iter().map(|k| k.1).find(|g| *g > 0.0).unwrap_or(21.0);
    let mut s = format!("<style:columns fo:column-count=\"{n}\" fo:column-gap=\"{gap}pt\">");
    if c.at("等宽") == Some("false") {
        let last = all.len().saturating_sub(1);
        for (i, (w, _)) in all.iter().enumerate() {
            // 份数连两边各半个间距一起算。
            let before = if i > 0 { all[i - 1].1 / 2.0 } else { 0.0 };
            let after = if i < last { all[i].1 / 2.0 } else { 0.0 };
            let _ = write!(
                s,
                "<style:column style:rel-width=\"{}*\" fo:start-indent=\"{before}pt\" fo:end-indent=\"{after}pt\"/>",
                (w + before + after).round()
            );
        }
    }
    if let Some(w) = u.at(c, "分割线宽度").filter(|w| *w > 0.0) {
        let ink = c.at("分割线颜色").and_then(ink);
        let _ = write!(
            s,
            "<style:column-sep style:width=\"{}pt\" style:color=\"#{}\" style:height=\"100%\"/>",
            w.min(6.0),
            ink.unwrap_or_else(|| "000000".into())
        );
    }
    s.push_str("</style:columns>");
    s
}
