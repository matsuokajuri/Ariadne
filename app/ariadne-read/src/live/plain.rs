//! 纯文本的实时脚本。写法照
//! <https://www.mathworks.com/help/matlab/matlab_prog/plain-text-file-format-for-live-scripts.html>。

use std::collections::HashMap;

use serde_json::Value;
use specular_decode::notebook::{Cell, Output};

use super::{cell, output, picture};

/// 有正文的记号，又有附录的，才是。
pub fn is(b: &[u8]) -> bool {
    let has = |w: &[u8]| memchr::memmem::find(b, w).is_some();
    has(b"%[appendix]{") && (has(b"%[text") || has(b"%[output:"))
}

pub fn read(text: &str) -> Vec<Cell> {
    let lines: Vec<&str> = text.trim_start_matches('\u{feff}').lines().collect();
    let end = lines.iter().position(|l| l.starts_with("%[appendix]"));
    let end = end.unwrap_or(lines.len());
    let stock = appendix(&lines[end..]);
    let mut out = Script {
        stock,
        cells: Vec::new(),
        words: String::new(),
        code: Vec::new(),
        due: Vec::new(),
    };
    let mut fence = false;
    for l in &lines[..end] {
        let l = l.trim_end();
        if let Some(rest) = l.strip_prefix("%[text") {
            out.flush();
            out.text(rest, &mut fence);
        } else if l == "%%" {
            out.flush();
            out.words.push_str("\n***\n\n");
        } else {
            out.line(l);
        }
    }
    out.flush();
    out.say();
    out.cells
}

struct Script {
    stock: HashMap<String, Value>,
    cells: Vec<Cell>,
    /// 攒着的文字，Markdown。
    words: String,
    /// 攒着的代码。
    code: Vec<String>,
    /// 这几行代码的结果，等到一段代码完了再放。
    due: Vec<String>,
}

impl Script {
    /// `%[text` 后面的：`]`、`:table]`、`:anchor:名字]`，可以再跟 `{…}`。
    fn text(&mut self, rest: &str, fence: &mut bool) {
        let Some((what, rest)) = rest.split_once(']') else {
            return;
        };
        let (own, rest) = braces(rest);
        let words = rest.strip_prefix(' ').unwrap_or(rest);
        if let Some(lang) = words.strip_prefix("```") {
            *fence = !*fence;
            let lang = lang.trim().replace("matlabCodeExample", "matlab");
            let gap = if *fence { "" } else { "\n" };
            self.words.push_str(&format!("```{lang}\n{gap}"));
            return;
        }
        if *fence {
            self.words.push_str(words);
            self.words.push('\n');
            return;
        }
        if what.starts_with(":tableOfContents") || what == ":table" && words.is_empty() {
            self.words.push('\n');
            return;
        }
        let mut line = prose(words);
        if let Some(name) = what.strip_prefix(":anchor:") {
            let n = line.chars().take_while(|c| *c == '#').count();
            let (marks, title) = line.split_at(n);
            line = format!("{marks} <a id=\"{name}\"></a>{}", title.trim_start());
        }
        let t = line.trim_start();
        let digits = t.chars().take_while(char::is_ascii_digit).count();
        let listed = t.starts_with("- ") || digits > 0 && t[digits..].starts_with(". ");
        if listed {
            // 最后一项的末尾有个反斜杠。
            match line.trim_end().strip_suffix('\\') {
                Some(l) => self.words.push_str(&format!("{}\n\n", l.trim_end())),
                None => self.words.push_str(&format!("{line}\n")),
            }
            return;
        }
        if t.starts_with('|') {
            self.words.push_str(&format!("{line}\n"));
            return;
        }
        let side = own.as_ref().and_then(|o| o.get("align")?.as_str());
        // 只有一个公式的一段，单独占一行。
        let whole = t.trim().strip_prefix('$').and_then(|t| t.strip_suffix('$'));
        let line = match whole.filter(|w| !w.contains('$') && !w.is_empty()) {
            Some(w) => format!("$$\n{w}\n$$"),
            None => line,
        };
        self.words.push_str(&match side {
            Some(s @ ("center" | "right")) => {
                format!("\n<div align=\"{s}\">\n\n{line}\n\n</div>\n\n")
            }
            _ => format!("\n{line}\n\n"),
        });
    }

    fn line(&mut self, l: &str) {
        let marks = ["%[output:", "%[control:", "%[task:"];
        let cut = marks.iter().filter_map(|m| l.find(m)).min();
        let (code, notes) = l.split_at(cut.unwrap_or(l.len()));
        let code = code.trim_end();
        if cut.is_some() && code.is_empty() && notes.starts_with("%[task") {
            return;
        }
        // 循环里的结果，到循环完了再放。
        let inner = ["end", "else", "elseif", "case", "otherwise", "catch"];
        let word = code
            .split(|c: char| !c.is_alphanumeric())
            .next()
            .unwrap_or("");
        let on = code.is_empty() || code.starts_with([' ', '\t']) || inner.contains(&word);
        if !on && !self.due.is_empty() {
            self.flush();
        }
        self.code.push(code.to_owned());
        for id in notes.split("%[output:").skip(1) {
            let id = id.split(']').next().unwrap_or("");
            // 一组结果的开头和末尾，没有自己的内容。
            if !id.starts_with("group:") {
                self.due.push(id.to_owned());
            }
        }
    }

    /// 攒着的代码写成一格，结果跟在后面。
    fn flush(&mut self) {
        let from = self.code.iter().position(|l| !l.trim().is_empty());
        let code = self.code.split_off(from.unwrap_or(self.code.len()));
        self.code.clear();
        if code.is_empty() && self.due.is_empty() {
            return;
        }
        self.say();
        let mut c = cell("code", code.join("\n"));
        for id in self.due.drain(..) {
            c.outputs
                .push(match self.stock.get(&format!("output:{id}")) {
                    Some(d) => {
                        let kind = d.get("dataType").and_then(Value::as_str).unwrap_or("");
                        output(kind, d.get("outputData").unwrap_or(&Value::Null))
                    }
                    None => Output::Other(id),
                });
        }
        self.cells.push(c);
    }

    /// 攒着的文字写成一格。
    fn say(&mut self) {
        let words = std::mem::take(&mut self.words);
        if words.trim().is_empty() {
            return;
        }
        let mut c = cell("markdown", words.replace("](text:image:", "](attachment:"));
        for part in words.split("](text:image:").skip(1) {
            let id = part.split(')').next().unwrap_or("");
            let Some((kind, data)) = self
                .stock
                .get(&format!("text:image:{id}"))
                .and_then(picture)
            else {
                continue;
            };
            c.outputs.push(Output::Data {
                count: None,
                bundle: vec![(format!("attachment:{id}"), format!("{kind};{data}"))],
            });
        }
        self.cells.push(c);
    }
}

/// 附录：`%[名字]` 一行，下面 `%   data: {…}`，到 `%---` 为止。
fn appendix(lines: &[&str]) -> HashMap<String, Value> {
    let mut all = HashMap::new();
    let mut name = "";
    let mut body = String::new();
    for l in lines {
        if let Some(n) = l.strip_prefix("%[").and_then(|l| l.split(']').next()) {
            name = n;
            body.clear();
        } else if l.starts_with("%---") {
            if let Ok(v) = serde_json::from_str(&body) {
                all.insert(name.to_owned(), v);
            }
        } else {
            let own = l.trim_start_matches('%').trim_start();
            body.push_str(own.strip_prefix("data:").unwrap_or(own));
        }
    }
    all
}

/// 开头的 `{…}`，和后面的。
fn braces(s: &str) -> (Option<Value>, &str) {
    let mut all = serde_json::Deserializer::from_str(s).into_iter::<Value>();
    if s.starts_with('{')
        && let Some(Ok(v)) = all.next()
    {
        let n = all.byte_offset();
        return (Some(v), &s[n..]);
    }
    (None, s)
}

/// 一段文字，换成平常的 Markdown：公式里的反斜杠写了两个，公式后面还有 `{"altText": …}`。
fn prose(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let s = s.replace("](internal:", "](#");
    let mut it = s.char_indices();
    let mut math = false;
    while let Some((i, c)) = it.next() {
        match c {
            '\\' => match it.next() {
                Some((_, '\\')) if math => out.push('\\'),
                Some((_, c)) if math && "_*[]~#<>`$".contains(c) => out.push(c),
                Some((_, c)) => out.extend(['\\', c]),
                None => out.push('\\'),
            },
            '$' => {
                out.push('$');
                math = !math;
                if !math {
                    let rest = &s[i + 1..];
                    let (own, after) = braces(rest);
                    if own.is_some_and(|o| o.get("altText").is_some()) {
                        for _ in rest[..rest.len() - after.len()].chars() {
                            it.next();
                        }
                    }
                }
            }
            c => out.push(c),
        }
    }
    out
}
