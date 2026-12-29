//! Markdown 和 Jupyter 笔记本：转换交给上游，这里管编码，还有公式。
//!
//! 内置引擎不会排公式和 Mermaid 图表，有这些的请 Edge 来排；没有 Edge 就照原文写出来，
//! 并且说明白。

use std::sync::Arc;

use specular_core::Source;
use specular_decode::text_dec::{Page, markdown_page, open_markdown_text};
use specular_decode::{Format, Result, Session, notebook};
use specular_textdoc::markdown::{Formulas, may_have_formulas};

use crate::{book, mermaid, plain, registry, remarks, web};

/// 再大的不排版：排出来有几万页。
const MOST: usize = 64 << 20;

/// 不是文字的返回 `None`，让上游说原因。
pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let file = plain::source_file(source, false).ok()?;
    remarks::put(source, Vec::new());
    if source.len() > MOST {
        let name = source.path().file_name()?.to_string_lossy().into_owned();
        let kind = plain::Kind::Prose;
        let shown = plain::show(file, &name, kind, Arc::clone(source), Format::Markdown);
        if shown.is_ok() {
            remarks::put(source, vec![t!("文件过大，按纯文本显示").into()]);
        }
        return Some(shown);
    }
    let text = file.head_text(usize::MAX);
    let made = (may_have_formulas(&text) || text.contains("mermaid"))
        .then(|| markdown_page(source, &text, Formulas::MathMl).ok())
        .flatten()
        .and_then(|page| set(page, source, Format::Markdown));
    Some(made.map_or_else(|| open_markdown_text(Arc::clone(source), file), Ok))
}

pub fn open_notebook(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let page = notebook::notebook_page(source, Formulas::MathMl).ok()?;
    let set = set(page, source, Format::Notebook);
    Some(set.map_or_else(
        || registry().open_as(Arc::clone(source), Format::Notebook),
        Ok,
    ))
}

/// 有公式、有图表的排好；都没有、排不了的返回 `None`，由内置引擎来。
pub(crate) fn set(
    mut page: Page,
    source: &Arc<Source>,
    format: Format,
) -> Option<Arc<dyn Session>> {
    remarks::put(source, Vec::new());
    let charts = mermaid::count(&page);
    if page.formulas == 0 && charts == 0 {
        return None;
    }
    let mut told = Vec::new();
    if page.unset_formulas > 0 {
        let n = page.unset_formulas;
        told.push(tf!("{n} 个公式包含不支持的命令，按原文显示", n));
    }
    let pictures = page.doc.pictures.len();
    if charts > 0 && web::ready() {
        told.extend(mermaid::fill(&mut page));
    }
    // 一个也排不了的，用不着 Edge。
    if page.unset_formulas < page.formulas || page.doc.pictures.len() > pictures {
        let made = web::ready().then(|| book::print(&page.doc, source, format, page.not_shown > 0));
        match made {
            Some(Ok(s)) => {
                remarks::put(source, told);
                return Some(s);
            }
            Some(Err(e)) => {
                specular_log::warn!(target: specular_log::DECODE, "公式改按原文显示：{e}");
            }
            None => {}
        }
        told.clear();
        if page.formulas > 0 {
            told.push(t!("无法使用 Microsoft Edge 排版，公式按原文显示").into());
        }
    }
    if charts > 0 && told.is_empty() {
        told.push(t!("无法使用 Microsoft Edge 排版，Mermaid 图表按原文显示").into());
    }
    remarks::put(source, told);
    None
}

#[cfg(test)]
mod tests {
    use specular_core::CancelToken;

    use super::*;

    fn text(s: &dyn Session) -> String {
        let page = s.page_text(&CancelToken::new()).unwrap().unwrap();
        page.chars.iter().collect()
    }

    #[test]
    fn formulas_are_laid_out() {
        let md = "# 质能方程 $E=mc^2$\n\n价钱 $5。\n\n$$\\sum_{i=1}^n i$$\n\n见[^1]。\n\n$\\foo$\n\n[^1]: 脚注";
        let source = Arc::new(Source::from_vec("公式.md", md.as_bytes().to_vec()));
        let s = crate::open(Arc::clone(&source)).unwrap();
        assert_eq!(s.info().format, Format::Markdown);
        assert_eq!(&*s.contents().unwrap()[0].title, "质能方程 E=mc^2");
        let (t, told) = (text(&*s), crate::missing(&*s, false));
        if web::ready() {
            assert!(
                t.contains('∑') && t.contains("$5") && !t.contains("$$"),
                "{t}"
            );
            assert_eq!(told, ["1 个公式包含不支持的命令，按原文显示"]);
            let links = s.page_text(&CancelToken::new()).unwrap().unwrap();
            assert_eq!(links.links.len(), 2, "脚注去和回");
        } else {
            assert!(t.contains("sum_{i=1}^n i"), "{t}");
            assert_eq!(told, ["无法使用 Microsoft Edge 排版，公式按原文显示"]);
        }
        // 画得了的图画出来，写错了的留着原文，说一声。
        let chart = "- 一\n\n  ```mermaid\n  graph TD; A[\"甲 <b>\"]-->B\n  ```\n\n```mermaid\ngraph TD; A--[\n```\n\n```rust\nfn x() {}\n```\n";
        let s = crate::open(Arc::new(Source::from_vec("图.md", chart.into()))).unwrap();
        let seen = text(&*s);
        if web::ready() {
            assert!(!seen.contains("-->") && seen.contains("A--["), "{seen}");
            assert_eq!(
                crate::missing(&*s, false),
                ["1 个 Mermaid 图表无法绘制，按原文显示"]
            );
        } else {
            assert!(seen.contains("A--["));
            assert_eq!(
                crate::missing(&*s, false),
                ["无法使用 Microsoft Edge 排版，Mermaid 图表按原文显示"]
            );
        }
        // 太大的当纯文本看，说一声。
        let mut big = "# 日志\n\n".to_owned();
        while big.len() <= MOST {
            big.push_str(&"一行很长的日志。".repeat(800));
            big.push_str("\n\n");
        }
        let s = crate::open(Arc::new(Source::from_vec("大.md", big.into()))).unwrap();
        assert!(text(&*s).starts_with("# 日志"));
        assert_eq!(crate::missing(&*s, false), ["文件过大，按纯文本显示"]);
        // 没有公式的还是内置引擎排，也不留下上一次的话。
        let plain = Arc::new(Source::from_vec("甲.md", b"# A\n\n$5".to_vec()));
        let s = crate::open(plain).unwrap();
        assert!(s.book().is_none() && crate::missing(&*s, false).is_empty());
    }

    #[test]
    fn notebooks_have_formulas_too() {
        let nb = r#"{"cells":[{"cell_type":"markdown","metadata":{},"source":["$\\alpha^2$"]},
            {"cell_type":"code","execution_count":1,"metadata":{},"source":"x","outputs":[
            {"output_type":"execute_result","execution_count":1,"metadata":{},
             "data":{"text/plain":["beta"],"text/latex":["$\\displaystyle \\beta$"]}}]}],
            "metadata":{},"nbformat":4,"nbformat_minor":5}"#;
        let source = Arc::new(Source::from_vec("甲.ipynb", nb.as_bytes().to_vec()));
        let s = crate::open(source).unwrap();
        assert_eq!(s.info().format, Format::Notebook);
        let t = text(&*s);
        assert_eq!(!t.contains("beta"), web::ready(), "{t}");
    }
}
