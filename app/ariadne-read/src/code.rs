//! 代码高亮。

use std::ops::Range;
use std::path::Path;
use std::sync::{LazyLock, Mutex};

use specular_textdoc::TextFile;
use syntect::highlighting::{
    FontStyle, HighlightState, Highlighter, RangedHighlightIterator, Theme,
};
use syntect::parsing::{ParseState, ScopeStack, SyntaxReference, SyntaxSet};

use crate::page::Rgba;

/// 每多少行存一次分析到哪了，往回翻时不用从头来。
const STEP: u64 = 256;

static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(two_face::syntax::extra_newlines);

static THEME: LazyLock<Theme> = LazyLock::new(|| {
    two_face::theme::extra()
        .get(two_face::theme::EmbeddedThemeName::Github)
        .clone()
});

/// 一段颜色：范围、颜色、斜体、粗体。
pub type Span = (Range<usize>, Rgba, bool, bool);

pub struct Paint {
    saved: Mutex<Saved>,
}

struct Saved {
    /// 第 `i * STEP` 行开头时的状态。
    marks: Vec<(ParseState, HighlightState)>,
    /// 最近分析过的一段：起始行和每行的颜色。
    block: Option<(u64, Vec<Vec<Span>>)>,
}

/// `name`（文件名或扩展名）是不是认识的代码。
pub fn known(path: &Path) -> bool {
    by_name(&path.file_name().unwrap_or_default().to_string_lossy()).is_some()
}

fn by_name(name: &str) -> Option<&'static SyntaxReference> {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    // 语法库里没有、但和别的语言写法一样的。
    let ext = match ext.as_deref() {
        Some(
            "jsonc" | "json5" | "jsonl" | "ndjson" | "webmanifest" | "ipynb" | "har" | "geojson"
            | "topojson" | "gltf",
        ) => "json",
        Some("mjs" | "cjs" | "jsx") => "js",
        Some("mts" | "cts") => "ts",
        Some(
            "xaml" | "csproj" | "vbproj" | "vcxproj" | "props" | "targets" | "nuspec" | "resx"
            | "plist" | "xsl" | "xsd" | "wsdl" | "config" | "ui" | "qrc" | "iml" | "axml",
        ) => "xml",
        Some("ino" | "pde" | "cu" | "cl" | "ipp" | "tcc" | "ixx" | "cppm") => "cpp",
        Some("pyw" | "pyi" | "pyx") => "py",
        Some("psm1" | "psd1") => "ps1",
        Some("cmd") => "bat",
        Some("htm" | "xhtml" | "shtml") => "html",
        Some("slint") => "rs",
        Some("editorconfig" | "gitconfig" | "desktop" | "service" | "cnf") => "ini",
        Some(e) => e,
        None => "",
    };
    [name, ext]
        .into_iter()
        .filter(|s| !s.is_empty())
        .find_map(|s| SYNTAXES.find_syntax_by_extension(s))
        .filter(|s| s.name != "Plain Text")
}

impl Paint {
    /// 按文件名认语言，认不出再看第一行（`#!/bin/sh`）。
    pub fn of(name: &str, file: &TextFile) -> Option<Paint> {
        let syntax = by_name(name).or_else(|| {
            let first = file.lines(0, 1).pop()?;
            SYNTAXES.find_syntax_by_first_line(&first)
        })?;
        let state = HighlightState::new(&Highlighter::new(&THEME), ScopeStack::new());
        Some(Paint {
            saved: Mutex::new(Saved {
                marks: vec![(ParseState::new(syntax), state)],
                block: None,
            }),
        })
    }

    /// 第 `n` 行的颜色；`read` 取从某行起的若干行。
    pub fn line(&self, n: u64, read: impl Fn(u64, u64) -> Vec<String>) -> Vec<Span> {
        let Ok(mut s) = self.saved.lock() else {
            return Vec::new();
        };
        let block = n / STEP;
        if s.block.as_ref().is_none_or(|b| b.0 != block * STEP) {
            // 从最近记下的地方接着分析。
            let mut at = (s.marks.len() as u64 - 1).min(block);
            loop {
                let Some((mut parse, mut style)) = s.marks.get(at as usize).cloned() else {
                    return Vec::new();
                };
                let lines = read(at * STEP, STEP);
                let spans = lines
                    .iter()
                    .map(|l| highlight(l, &mut parse, &mut style))
                    .collect();
                if s.marks.len() as u64 == at + 1 {
                    s.marks.push((parse, style));
                }
                if at == block {
                    s.block = Some((block * STEP, spans));
                    break;
                }
                at += 1;
            }
        }
        s.block
            .as_ref()
            .and_then(|(first, v)| v.get((n - first) as usize))
            .cloned()
            .unwrap_or_default()
    }
}

/// 太长的行（压缩过的脚本）不分析，只上正文的颜色。
const LONG: usize = 5000;

fn highlight(line: &str, parse: &mut ParseState, style: &mut HighlightState) -> Vec<Span> {
    let plain = || vec![(0..line.len(), ink(THEME.settings.foreground), false, false)];
    if line.len() > LONG {
        return plain();
    }
    let text = format!("{line}\n");
    let Ok(ops) = parse.parse_line(&text, &SYNTAXES) else {
        return plain();
    };
    let light = Highlighter::new(&THEME);
    RangedHighlightIterator::new(style, &ops, &text, &light)
        .map(|(s, _, r)| {
            let f = s.font_style;
            (
                r.start..r.end.min(line.len()),
                ink(Some(s.foreground)),
                f.contains(FontStyle::ITALIC),
                f.contains(FontStyle::BOLD),
            )
        })
        .filter(|s| !s.0.is_empty())
        .collect()
}

fn ink(c: Option<syntect::highlighting::Color>) -> Rgba {
    c.map_or([36, 41, 47, 255], |c| [c.r, c.g, c.b, 255])
}

/// 把挤成一行的 JSON 排开，只加空白，别的一个字都不动；本来就分行的原样返回空。
pub fn spread_json(s: &str) -> Option<String> {
    let lines = s.bytes().filter(|&b| b == b'\n').count();
    let s = s.trim();
    if s.len() / (lines + 1) < 400 || !s.starts_with(['{', '[']) {
        return None;
    }
    let mut out = String::with_capacity(s.len() * 2);
    let mut depth = 0_usize;
    let (mut quoted, mut escaped) = (false, false);
    let mut it = s.chars().peekable();
    let newline = |out: &mut String, depth: usize| {
        out.push('\n');
        out.extend(std::iter::repeat_n("  ", depth.min(100)));
    };
    while let Some(c) = it.next() {
        if quoted {
            out.push(c);
            quoted = escaped || c != '"';
            escaped = c == '\\' && !escaped;
            continue;
        }
        match c {
            '"' => {
                quoted = true;
                out.push(c);
            }
            '{' | '[' => {
                out.push(c);
                while it.next_if(|c| c.is_whitespace()).is_some() {}
                let close = if c == '{' { '}' } else { ']' };
                if let Some(c) = it.next_if_eq(&close) {
                    out.push(c);
                } else {
                    depth += 1;
                    newline(&mut out, depth);
                }
            }
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                newline(&mut out, depth);
                out.push(c);
            }
            ',' => {
                out.push(c);
                newline(&mut out, depth);
            }
            ':' => out.push_str(": "),
            c if c.is_whitespace() => {}
            c => out.push(c),
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_languages() {
        for n in [
            "a.rs",
            "b.py",
            "c.TS",
            "d.toml",
            "e.jsonc",
            "Dockerfile",
            "CMakeLists.txt",
            "f.kt",
            "g.vue",
            "h.csproj",
            "i.slint",
            "Makefile",
        ] {
            assert!(by_name(n).is_some(), "{n}");
        }
        assert!(by_name("readme.txt").is_none());
        assert!(by_name("noext").is_none());
    }

    #[test]
    fn colors_words_and_resumes() {
        let text = "/* 注释\n".to_owned() + &"x\n".repeat(600) + "*/\nfn main() {}\n";
        let file = crate::plain::text_file(std::sync::Arc::new(text.into_bytes()), false).unwrap();
        let p = Paint::of("a.rs", &file).unwrap();
        let read = |a: u64, n: u64| file.lines(a, n as usize);
        let code = p.line(602, read);
        assert_eq!(code[0].0, 0..2, "{code:?}");
        assert_ne!(code[0].1, ink(THEME.settings.foreground));
        // 往回翻：还在注释里。
        let inside = p.line(300, read);
        assert_eq!(inside.len(), 1);
        assert_eq!(p.line(602, read), code);
    }

    #[test]
    fn spreads_minified_json() {
        let long = format!(
            "{{\"a\":[1,2,{{}}],\"b\":\"x,\\\"y{{\",\"c\":\"{}\"}}",
            "z".repeat(400)
        );
        let s = spread_json(&long).unwrap();
        assert!(
            s.starts_with("{\n  \"a\": [\n    1,\n    2,\n    {}\n  ],\n  \"b\": \"x,\\\"y{\",\n"),
            "{s}"
        );
        assert!(spread_json("{\n \"a\": 1\n}").is_none());
    }
}
