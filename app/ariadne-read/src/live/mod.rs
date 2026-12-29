//! MATLAB 的实时脚本：`.mlx`（一个 ZIP，正文是 Word 的写法，运行结果另放一份 XML），
//! 和 R2025a 起写成纯文本的 `.m`（正文在 `%[text]` 注释里，运行结果在末尾的附录里）。
//!
//! 都换成笔记本：一格文字，一格代码，代码下面是文件里存着的结果。什么都不运行。

mod opc;
mod plain;

use std::fmt::Write as _;
use std::sync::Arc;

use serde_json::Value;
use specular_core::Source;
use specular_decode::notebook::{Cell, Notebook, Output, render};
use specular_decode::text_dec::{Page, open_page};
use specular_decode::{Format, Result, Session};
use specular_textdoc::TextFile;
use specular_textdoc::markdown::Formulas;

use crate::markdown;
use crate::office::xml::escape;

pub use plain::is as is_plain;

pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let b = source.bytes();
    let cells = if b.starts_with(b"PK") {
        match opc::read(b) {
            Some(cells) => cells,
            None => return Some(Err(crate::broken())),
        }
    } else {
        let file = crate::plain::source_file(source, false).ok()?;
        plain::read(&file.head_text(usize::MAX))
    };
    // 原文：只有代码。
    let codes = cells.iter().filter(|c| c.kind == "code");
    let codes: Vec<&str> = codes.map(|c| c.source.as_str()).collect();
    let code = Arc::new(codes.join("\n\n").into_bytes());
    let nb = Notebook {
        language: Some("matlab".into()),
        bare: true,
        cells,
        ..Notebook::default()
    };
    let name = source.path().file_name()?.to_string_lossy().into_owned();
    let page = |how| {
        let r = render(&nb, &name, how);
        Page {
            doc: r.doc,
            not_shown: r.missing + r.not_shown,
            formulas: r.formulas,
            unset_formulas: r.unset_formulas,
        }
    };
    if let Some(s) = markdown::set(page(Formulas::MathMl), source, Format::Markdown) {
        return Some(Ok(s));
    }
    let file = TextFile::open(code, false, &|| false).ok()?;
    let own = page(Formulas::Source);
    Some(open_page(Arc::clone(source), file, &own, "MATLAB"))
}

fn cell(kind: &str, source: String) -> Cell {
    Cell {
        kind: kind.to_owned(),
        source,
        count: None,
        outputs: Vec::new(),
    }
}

/// 存着的一份结果：`kind` 是哪一种，`d` 是里面的内容，两种文件的名字一样。
fn output(kind: &str, d: &Value) -> Output {
    let data = |all: Vec<(&str, String)>| Output::Data {
        count: None,
        bundle: all.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(),
    };
    if let Some(picture) = picture(d) {
        return data(vec![picture]);
    }
    let word = |k: &str| d.get(k).and_then(Value::as_str).unwrap_or_default();
    let stream = |name: &str, text: &str| Output::Stream {
        name: name.to_owned(),
        text: text.to_owned(),
    };
    let name = word("name");
    let value = word("value").trim_matches(['\n', '\r']);
    match kind {
        "error" | "warning" => stream("stderr", first(d, &["text", "message", "value"])),
        "text" => stream("stdout", word("text")),
        "symbolic" if value.trim_start().starts_with("<math") => {
            let math = format!("<p>{} =</p>{value}", escape(name));
            data(vec![("text/html", math)])
        }
        "symbolic" if !value.is_empty() => {
            let tex = value.trim().trim_matches('$');
            data(vec![(
                "text/markdown",
                format!("`{name}` =\n\n$$\n{tex}\n$$"),
            )])
        }
        _ => {
            if let Some(rows) = d.get("value").and_then(Value::as_array) {
                return data(vec![("text/html", table(name, d, rows))]);
            }
            let head = match first(d, &["header", "varSize"]) {
                "" => String::new(),
                h => format!(" {h}"),
            };
            if !value.is_empty() || !name.is_empty() {
                let words = match value.contains('\n') || !head.is_empty() {
                    true => format!("{name} ={head}\n{value}"),
                    false => format!("{name} = {}", value.trim()),
                };
                return stream("stdout", &words);
            }
            let mut words = Vec::new();
            strings(d, &mut words);
            match words.is_empty() {
                true => Output::Other(kind.to_owned()),
                false => stream("stdout", &words.join("\n")),
            }
        }
    }
}

fn first<'v>(d: &'v Value, names: &[&str]) -> &'v str {
    let mut all = names.iter().filter_map(|n| d.get(n)?.as_str());
    all.find(|s| !s.is_empty()).unwrap_or_default()
}

/// 不管叫什么名字，写成 `data:image/…` 的就是图片。
fn picture(d: &Value) -> Option<(&'static str, String)> {
    match d {
        Value::String(s) => {
            let (kind, data) = s.trim().strip_prefix("data:image/")?.split_once(',')?;
            let kind = kind.split(';').next()?;
            Some(match kind {
                "jpeg" | "jpg" => ("image/jpeg", data.to_owned()),
                "gif" => ("image/gif", data.to_owned()),
                "svg+xml" => {
                    let b = specular_textdoc::markdown::base64(data)?;
                    ("image/svg+xml", String::from_utf8(b).ok()?)
                }
                _ => ("image/png", data.to_owned()),
            })
        }
        Value::Array(a) => a.iter().find_map(picture),
        Value::Object(o) => o.values().find_map(picture),
        _ => None,
    }
}

fn strings(d: &Value, out: &mut Vec<String>) {
    match d {
        Value::String(s) if !s.trim().is_empty() => out.push(s.clone()),
        Value::Array(a) => a.iter().for_each(|v| strings(v, out)),
        Value::Object(o) => o.values().for_each(|v| strings(v, out)),
        _ => {}
    }
}

fn plainly(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        Value::Array(a) => a.iter().map(plainly).collect::<Vec<_>>().join(" "),
        v => v.to_string(),
    }
}

/// 矩阵和表格：上面是名字和大小，`columnNames` 是表头。
fn table(name: &str, d: &Value, rows: &[Value]) -> String {
    let head = first(d, &["header", "varSize"]);
    let mut o = format!(
        "<p><code>{} = {}</code></p>\n<table>",
        escape(name),
        escape(head)
    );
    let names = d.get("columnNames").and_then(Value::as_array);
    if let Some(names) = names.filter(|n| !n.is_empty()) {
        let cells: String = (names.iter())
            .map(|n| format!("<th>{}</th>", escape(&plainly(n))))
            .collect();
        let _ = writeln!(o, "<tr>{cells}</tr>");
    }
    for r in rows {
        o.push_str("<tr>");
        let cells = r.as_array().map_or(std::slice::from_ref(r), Vec::as_slice);
        for c in cells {
            let _ = write!(o, "<td>{}</td>", escape(&plainly(c)));
        }
        o.push_str("</tr>\n");
    }
    o.push_str("</table>");
    o
}

#[cfg(test)]
mod tests;
