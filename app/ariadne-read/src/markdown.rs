//! Markdown 和 Jupyter 笔记本：转换交给上游，这里管编码，还有公式。
//!
//! 内置引擎不会排公式和 Mermaid 图表，有这些的请 Edge 来排；没有 Edge 就照原文写出来，
//! 并且说明白。

use std::sync::Arc;

use specular_core::Source;
use specular_decode::text_dec::{Page, markdown_page, open_markdown_text};
use specular_decode::{Format, Result, Session, notebook};
use specular_textdoc::TextFile;
use specular_textdoc::markdown::{Formulas, may_have_formulas};

use crate::markup::beside;
use crate::office::draw::picture_url;
use crate::office::link::percent;
use crate::office::xml::Package;
use crate::{book, mermaid, plain, quarto, registry, remarks, web};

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

/// R Markdown、Quarto：先换成普通的 Markdown。
pub fn open_quarto(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let file = plain::source_file(source, false).ok()?;
    if source.len() > MOST {
        return open(source);
    }
    let made = quarto::plain(&file.head_text(usize::MAX), &|rel| {
        beside(source.path(), rel)
    });
    let shown = match written(source, made.text)? {
        Ok(s) => s,
        Err(e) => return Some(Err(e)),
    };
    let mut told = remarks::of(&*shown);
    if made.chunks > 0 {
        told.push(tf!(
            "{n} 个代码块未运行，仅显示代码，不显示运行结果",
            n = made.chunks
        ));
    }
    if made.lost > 0 {
        told.push(tf!("{n} 个引入的文件未找到，内容未显示", n = made.lost));
    }
    remarks::put(source, told);
    Some(Ok(shown))
}

/// 改写过的 Markdown，不是文件里原样的那些字。
fn written(source: &Arc<Source>, text: String) -> Option<Result<Arc<dyn Session>>> {
    let formulas = may_have_formulas(&text) || text.contains("mermaid");
    let set = formulas
        .then(|| markdown_page(source, &text, Formulas::MathMl).ok())
        .flatten()
        .and_then(|page| set(page, source, Format::Markdown));
    if let Some(s) = set {
        return Some(Ok(s));
    }
    let file = TextFile::open(Arc::new(text.into_bytes()), false, &|| false).ok()?;
    Some(open_markdown_text(Arc::clone(source), file))
}

/// TextPack：正文和图片装在一个文件里，Bear、Ulysses、iA Writer 等用它互相搬文章。
pub fn open_pack(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let pack = Package::open(source.bytes().to_vec())?;
    let names: Vec<String> = pack.files().map(str::to_owned).collect();
    let body = names.iter().find(|n| {
        let own = n.rsplit('/').next().unwrap_or(n);
        !n.starts_with("__MACOSX") && own.starts_with("text.") && !own.ends_with(".html")
    })?;
    let folder = &body[..body.rfind('/').map_or(0, |i| i + 1)];
    let bytes = pack.read(body)?;
    let file = TextFile::open(Arc::new(bytes.to_vec()), false, &|| false).ok()?;
    let text = inlined(&file.head_text(MOST), &|name| {
        let part = pack.read(&format!("{folder}{name}"))?;
        Some(picture_url(&part))
    });
    written(source, text)
}

/// 正文里指着 `assets/` 里的图片，换成图片本身；找不到的留着。`find` 按名字找：外层是有没有，里层
/// 是能写在正文里的图片。
fn inlined(text: &str, find: &dyn Fn(&str) -> Option<Option<String>>) -> String {
    const HOME: &str = "assets/";
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find(HOME) {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        // 括号、引号里的，和写在后面的 `[1]: assets/…`。
        let close = match out.chars().next_back() {
            Some('(') => ')',
            Some('<') => '>',
            Some(q @ ('"' | '\'')) => q,
            _ if out.ends_with("]: ") => '\n',
            _ => {
                out.push_str(HOME);
                rest = &rest[HOME.len()..];
                continue;
            }
        };
        let whole = rest[..rest.find(close).unwrap_or(rest.len())].trim_end();
        // 名字里可能有空格，后面还可能跟着标题。
        let named = whole
            .find(['"', '\''])
            .map_or(whole, |i| whole[..i].trim_end());
        let short = whole.split_whitespace().next().unwrap_or(whole);
        let found = [whole, named, short]
            .into_iter()
            .find_map(|n| Some((n.len(), find(&percent(n))?)));
        let (n, new) = found.unwrap_or((HOME.len(), None));
        out.push_str(new.as_deref().unwrap_or(&rest[..n]));
        rest = &rest[n..];
    }
    out.push_str(rest);
    out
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
    use specular_decode::DecodeRequest;

    use super::*;

    fn text(s: &dyn Session) -> String {
        let page = s.page_text(&CancelToken::new()).unwrap().unwrap();
        page.chars.iter().collect()
    }

    #[test]
    fn a_pack_of_text_and_pictures() {
        let red = crate::pixels::Rgba {
            w: 40,
            h: 30,
            data: [255, 0, 0, 255].repeat(1200),
        };
        let red = crate::office::draw::png(&red).unwrap();
        let md = "# 周记\n\n![](assets/我%20的.png)\n\n![图](assets/我 的.png \"题\")\n\n<img src=\"assets/没有.png\">\n\n[附件](assets/a.txt) 和 assets/ 都照旧\n";
        let pack = specular_office::fixture::zip(&[
            ("周记.textbundle/info.json", b"{\"version\":2}"),
            ("周记.textbundle/text.md", md.as_bytes()),
            ("周记.textbundle/assets/我 的.png", &red),
            ("周记.textbundle/assets/a.txt", b"a"),
        ]);
        let s = crate::open(Arc::new(Source::from_vec("周记.textpack", pack))).unwrap();
        assert_eq!(&*s.contents().unwrap()[0].title, "周记");
        assert!(text(&*s).contains("都照旧"));
        assert_eq!(crate::missing(&*s, false), ["1 张图片未显示"]);
        let page = s
            .decode(&DecodeRequest::full(4), &CancelToken::new())
            .unwrap();
        let reds = page.planes[0]
            .data
            .chunks_exact(4)
            .filter(|p| p[0] > 200 && p[1] < 60 && p[2] < 60)
            .count();
        assert!(reds > 1200, "{reds}");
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
