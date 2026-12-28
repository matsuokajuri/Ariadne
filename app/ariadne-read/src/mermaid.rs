//! Mermaid：用文字写成的流程图、时序图之类。画图的是它自己的程序（`components/`），
//! 在后台的 Edge 里跑，画好的是矢量图。单独的 `.mmd` 是一整页图，写在 Markdown 和笔记本里的
//! 由 [`markdown`](crate::markdown) 放回原来的位置。

use std::io::Read;
use std::sync::Arc;

use serde_json::{Value, json};
use specular_core::Source;
use specular_decode::text_dec::Page;
use specular_decode::{Format, Result, Session};

use crate::{plain, remarks, web};

const PROGRAM: &[u8] = include_bytes!("../components/mermaid.min.js.gz");
const DRAW: &str = include_str!("mermaid/draw.js");
/// 转换好的文档里，一段 Mermaid 从哪儿开始、到哪儿为止。
const OPEN: &str = "<pre><code class=\"language-mermaid\">";
const CLOSE: &str = "</code></pre>";

/// 一幅图：画好的 SVG，或者为什么画不了。
type Drawn = std::result::Result<String, Fault>;

/// 写错了：在第几行。说不出是第几行的没有。
struct Fault(Option<u64>);

/// 一份 `.mmd`；内容不是图的（这个扩展名也有别的程序在用）返回 `None`。
pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let text = plain::source_file(source, false)
        .ok()?
        .head_text(usize::MAX);
    if !is_chart(&text) {
        return None;
    }
    let as_text = |why: String| {
        remarks::put(source, vec![why]);
        crate::as_text(source)
    };
    let Some(setter) = web::typesetter() else {
        return as_text(t!("无法使用 Microsoft Edge 绘制图表，当前显示文件源代码").into());
    };
    let (pdf, seen) = match setter.typeset(&page(&[text], true), web::tagged()) {
        Ok(made) => made,
        Err(e) if crate::scratch::closing() => return Some(Err(e)),
        // 大得画不完的，至少原文还看得到。
        Err(e) => {
            specular_log::warn!(target: specular_log::DECODE, "Mermaid：{e}");
            return as_text(t!("图表过于复杂，无法绘制，当前显示文件源代码").into());
        }
    };
    match drawn(&seen[0]) {
        Ok(_) => {
            let name = source.path().with_extension("pdf");
            let pdf = Arc::new(Source::from_vec(name, pdf));
            web::printed(&pdf, web::tagged());
            Some(crate::registry().open_as(pdf, Format::Pdf))
        }
        Err(Fault(Some(n))) => as_text(tf!(
            "图表的第 {n} 行存在语法错误，当前显示文件源代码",
            n = n
        )),
        Err(Fault(None)) => as_text(t!("图表无法绘制，当前显示文件源代码").into()),
    }
}

/// 开头写明了是哪种图。
fn is_chart(text: &str) -> bool {
    let mut lines = text.trim_start_matches('\u{feff}').lines().map(str::trim);
    let mut l = lines.find(|l| !l.is_empty());
    // 开头可以有一段配置，夹在两行 `---` 中间。
    if l == Some("---") {
        lines.find(|l| *l == "---");
        l = lines.find(|l| !l.is_empty());
    }
    while let Some(note) = l.filter(|l| l.starts_with("%%")) {
        if note.starts_with("%%{") && !note.contains("}%%") {
            lines.find(|l| l.contains("}%%"));
        }
        l = lines.find(|l| !l.is_empty());
    }
    let l = l.unwrap_or("");
    let end = l.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'));
    let (word, rest) = l.split_at(end.unwrap_or(l.len()));
    let word = word.strip_suffix("-beta").unwrap_or(word);
    // 大小写也要对，它自己就是这么认的。
    match word {
        "sequenceDiagram" | "classDiagram" | "classDiagram-v2" | "stateDiagram"
        | "stateDiagram-v2" | "erDiagram" | "gitGraph" | "quadrantChart" | "requirementDiagram"
        | "C4Context" | "C4Container" | "C4Component" | "C4Dynamic" | "C4Deployment"
        | "treeView" | "flowchart-elk" | "xychart" | "eventmodeling" | "agentflow" | "railroad"
        | "railroad-ebnf" | "railroad-abnf" | "railroad-peg" | "zenuml" => true,
        // 这些也是平常的词：后面接着一句话的是文章，不是图。
        "graph" | "flowchart" | "swimlane" | "gantt" | "pie" | "journey" | "mindmap"
        | "timeline" | "requirement" | "sankey" | "block" | "packet" | "architecture"
        | "kanban" | "radar" | "treemap" | "venn" | "ishikawa" | "info" | "usecase" | "wardley"
        | "cynefin" => {
            let rest = rest.split([';', ':']).next().unwrap_or("");
            let mut words = rest.split_whitespace();
            let next = words.next().unwrap_or("");
            words.next().is_none()
                || matches!(next, "title" | "showData" | "showInfo")
                || matches!(next, "TB" | "TD" | "BT" | "RL" | "LR")
        }
        _ => false,
    }
}

/// 网页要从网上拿 Mermaid 的，给它自己带着的这一份。
pub(crate) fn program(url: &str) -> Option<(Vec<u8>, crate::site::Headers)> {
    let path = url.split_once("://")?.1.split(['?', '#']).next()?;
    let mut parts: Vec<&str> = path.split('/').skip(1).filter(|p| !p.is_empty()).collect();
    let merged = parts.last() == Some(&"+esm");
    if merged {
        parts.pop();
    }
    let name = parts.last()?.to_ascii_lowercase();
    // 只写了包的名字，可能还有版本号。
    let bare = name == "mermaid" || name.starts_with("mermaid@");
    let module = match name.as_str() {
        "mermaid.js" | "mermaid.min.js" => false,
        "mermaid.mjs"
        | "mermaid.min.mjs"
        | "mermaid.esm.mjs"
        | "mermaid.esm.min.mjs"
        | "mermaid.core.mjs" => true,
        _ if bare => merged || path.starts_with("esm.") || path.starts_with("cdn.skypack."),
        _ => return None,
    };
    let mut code = unpacked();
    if module {
        // 当模块用的，里面的名字外面看不到，也不会自己挂到窗口上。
        const OWN: &str = "var __esbuild_esm_mermaid_nm;";
        code = code.replacen(OWN, "globalThis.__esbuild_esm_mermaid_nm={};", 1);
        code += "\nexport default globalThis.mermaid;";
    }
    let headers = vec![
        ("Content-Type", "text/javascript; charset=utf-8".to_owned()),
        ("Access-Control-Allow-Origin", "*".to_owned()),
    ];
    Some((code.into_bytes(), headers))
}

fn unpacked() -> String {
    let mut program = String::new();
    // 自己带着的，不会坏。
    let _ = flate2::read::GzDecoder::new(PROGRAM).read_to_string(&mut program);
    program
}

/// 画图的网页。`alone`：整页就是这一幅图。
fn page(charts: &[String], alone: bool) -> String {
    let program = unpacked();
    // 写在网页里的，不能出现标签。
    let charts = json!(charts).to_string().replace('<', "\\u003c");
    format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><style>@page{{margin:0}}\
         html{{-webkit-print-color-adjust:exact;print-color-adjust:exact}}\
         body{{margin:0;width:1100px}}svg{{display:block}}</style></head><body>\
         <script>{program}</script>\
         <script>const CHARTS={charts},ALONE={alone};{DRAW}</script></body></html>"
    )
}

fn drawn(seen: &Value) -> Drawn {
    match seen["svg"].as_str() {
        Some(s) => Ok(s.to_owned()),
        None => Err(Fault(seen["line"].as_u64())),
    }
}

/// 文档里有几幅图。
pub fn count(page: &Page) -> usize {
    let all = page.doc.sections.iter();
    all.map(|s| s.body.matches(OPEN).count()).sum()
}

/// 把文档里的图画好，换掉原来的文字；画不了的留着原文。返回缺了什么。
pub fn fill(page: &mut Page) -> Vec<String> {
    let mut all = Vec::new();
    for s in &page.doc.sections {
        for part in s.body.split(OPEN).skip(1) {
            let code = part.split(CLOSE).next().unwrap_or("");
            all.push(specular_epub::unescape(code));
        }
    }
    let Some(setter) = web::typesetter() else {
        return vec![t!("无法使用 Microsoft Edge 排版，Mermaid 图表按原文显示").into()];
    };
    let seen = match setter.reckon(&self::page(&all, false)) {
        Ok(v) => v,
        Err(e) => {
            specular_log::warn!(target: specular_log::DECODE, "Mermaid：{e}");
            Value::Null
        }
    };
    let mut done = (0..all.len()).map(|i| drawn(&seen[i]));
    let mut wrong = 0;
    for s in &mut page.doc.sections {
        let mut parts = s.body.split(OPEN);
        let mut out = parts.next().unwrap_or("").to_owned();
        for part in parts {
            let (code, rest) = part.split_once(CLOSE).unwrap_or((part, ""));
            match done.next() {
                Some(Ok(svg)) => {
                    let name = format!("mermaid{}.svg", page.doc.pictures.len());
                    out += &format!("<p class=\"pic\"><img src=\"images/{name}\" alt=\"\"/></p>");
                    page.doc.pictures.push((name, svg.into_bytes()));
                }
                _ => {
                    wrong += 1;
                    out += OPEN;
                    out += code;
                    out += CLOSE;
                }
            }
            out += rest;
        }
        s.body = out;
    }
    if wrong == 0 {
        return Vec::new();
    }
    vec![tf!("{n} 个 Mermaid 图表无法绘制，按原文显示", n = wrong)]
}

#[cfg(test)]
mod tests {
    use specular_core::CancelToken;

    use super::*;

    #[test]
    fn charts_are_told_from_other_files() {
        for yes in [
            "graph TD; A-->B",
            "\u{feff}\n%% 说明\nsequenceDiagram\n A->>B: x",
            "---\ntitle: x\n---\n\nflowchart LR",
            "%%{init: {\n'theme': 'dark'\n}}%%\npie title x",
            "xychart-beta\n",
            "C4Context",
            "timeline",
            "graph LR; A --> B",
            "gitGraph LR:",
            "wardley-beta",
        ] {
            assert!(is_chart(yes), "{yes}");
        }
        for no in [
            "",
            "# 标题",
            "Title: x\n\ntext",
            "graphs are fun",
            "Timeline of the project\n\ntext",
            "block out some time for this",
        ] {
            assert!(!is_chart(no), "{no}");
        }
    }

    #[test]
    fn a_chart_of_its_own_is_one_page() {
        if !web::ready() {
            return;
        }
        let open = |text: &str| {
            let b = text.as_bytes().to_vec();
            crate::open(Arc::new(Source::from_vec("甲.mmd", b))).unwrap()
        };
        let text = |s: &dyn Session| -> String {
            let t = s.page_text(&CancelToken::new()).unwrap().unwrap();
            t.chars.iter().collect()
        };
        let s = open("flowchart LR\n A[开始<br>一] -->|是| B{判断 & 选择}\n");
        assert_eq!((s.info().format, s.page_count()), (Format::Pdf, 1));
        let (w, h) = s.info().display_size();
        assert!(w > 300 && h > 60, "{w}×{h}");
        let seen = text(&*s);
        for there in ["开始", "一", "是", "判断 & 选择"] {
            assert!(seen.contains(there), "{seen}");
        }
        assert!(crate::missing(&*s, false).is_empty());
        // 写错了的显示原文，说明错在哪一行。
        let s = open("graph TD\n A-->B\n A-->]\n C-->D\n");
        assert!(text(&*s).contains("A-->]"));
        assert_eq!(
            crate::missing(&*s, false),
            ["图表的第 3 行存在语法错误，当前显示文件源代码"]
        );
    }

    /// 说的行号是文件里的，不是去掉配置和注释以后的。
    #[test]
    fn a_mistake_is_found_in_the_file_itself() {
        let Some(setter) = web::typesetter().filter(|_| web::ready()) else {
            return;
        };
        const FLOW: &str = "flowchart TD\n A --> B\n A --> ]F\n C --> D\n";
        const SAID: &str = "sequenceDiagram\n A->>B: x\n A-->>>>B\n A->>B: y\n";
        const PIE: &str = "pie\n \"a\" : 1\n \"b\" : x\n \"c\" : 2\n";
        let before = [
            "",
            "\n\n",
            "---\ntitle: T\n---\n",
            "---\r\ntitle: T\r\n---\r\n\r\n",
            "%% 一\n\n  %% 二\n",
            "%%{init: {\n 'theme': 'dark'\n}}%%\n",
            "\n---\nconfig:\n  theme: dark\n---\n%% 一\n\n%%{init: {}}%%\n",
        ];
        let mut all = Vec::new();
        for b in before {
            for chart in [FLOW, SAID, PIE] {
                all.push((format!("{b}{chart}"), b.matches('\n').count() + 3));
            }
        }
        // 中间也有。
        let inside = SAID.replacen("\n A-", "\n%% 三\n\n %% 四\n A-", 1);
        all.push((inside, 6));
        all.push((FLOW.replacen("\n A", "\n%% 三\n\n A", 1), 5));
        let brace = "flowchart TD\n A{x}\n\n\n B{y} --> C\n A --> ]F\n";
        all.push((brace.into(), 6));
        // 不是语法的错，它没有说在哪一行。
        all.push(("---\ntitle: T\n---\nflowchart\n A@{ shape: x }\n".into(), 0));
        let texts: Vec<String> = all.iter().map(|a| a.0.clone()).collect();
        let seen = setter.reckon(&page(&texts, false)).unwrap();
        let wrong = |(i, (_, line)): &(usize, &(String, usize))| {
            seen[*i]["line"].as_u64().unwrap_or(0) != *line as u64
        };
        let wrong = all.iter().enumerate().filter(wrong);
        let wrong: Vec<_> = wrong.map(|(i, a)| (&seen[i]["line"], a)).collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }
}
