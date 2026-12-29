//! 剧本：Fountain（`.fountain`、`.spmd`，装在 `.highland` 里的也是）、Final Draft（`.fdx`）、
//! Fade In 等用的 Open Screenplay Format（`.fadein`、`.osf`）、旧版 Celtx（`.celtx`）。
//!
//! 都读成一段一段，每段说明是场景标题、动作、人物、对白还是别的；再照剧本的规矩排：信纸、
//! 12 磅的打字机字体，人物和对白缩进多少英寸。在后台的 Edge 里排好，场景标题就是目录。

mod celtx;
mod final_draft;
mod fountain;
mod osf;

use std::fmt::Write as _;
use std::sync::Arc;

use serde_json::json;
use specular_core::Source;
use specular_decode::{Result, Session};

use crate::mail::{Page, plain_text, print_on};
use crate::office::xml::{Package, escape, parse};

const STYLE: &str = include_str!("screenplay.css");

pub fn is(ext: &str) -> bool {
    matches!(
        ext,
        "fountain" | "spmd" | "fdx" | "fdxt" | "highland" | "fadein" | "osf" | "celtx"
    )
}

/// 一段是什么。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    Scene,
    #[default]
    Action,
    Character,
    /// 对白中间括号里的。
    Aside,
    Dialogue,
    Transition,
    Shot,
    Lyrics,
    Centered,
    /// 幕、集的开头和结尾。
    Act,
    /// 大纲里的第几层。
    Section(u8),
    Synopsis,
    /// 作者自己的批注。
    Note,
    Break,
}

impl Kind {
    fn class(self) -> &'static str {
        match self {
            Kind::Scene => "scene",
            Kind::Action => "action",
            Kind::Character => "who",
            Kind::Aside => "aside",
            Kind::Dialogue => "says",
            Kind::Transition => "cut",
            Kind::Shot => "shot",
            Kind::Lyrics => "sung",
            Kind::Centered => "mid",
            Kind::Act => "act",
            Kind::Section(_) => "part",
            Kind::Synopsis => "gist",
            Kind::Note => "note",
            Kind::Break => "break",
        }
    }

    /// 各个软件给段落起的名字。
    fn named(name: &str) -> Kind {
        let plain: String = (name.chars())
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect();
        match plain.as_str() {
            "sceneheading" | "scene" | "slugline" => Kind::Scene,
            "character" | "charactername" => Kind::Character,
            "parenthetical" => Kind::Aside,
            "dialogue" | "dialog" => Kind::Dialogue,
            "transition" => Kind::Transition,
            "shot" => Kind::Shot,
            "singing" | "lyrics" | "lyric" => Kind::Lyrics,
            "newact" | "endofact" | "coldopening" | "act" => Kind::Act,
            _ => Kind::Action,
        }
    }
}

/// 一段；`words` 已经是网页的写法。
#[derive(Clone, Debug, Default)]
pub struct Para {
    kind: Kind,
    words: String,
    /// 场次。
    number: String,
    /// 和前一个人物同时说，排在右边。
    beside: bool,
    /// 文件里另外说明的样子。
    style: String,
}

impl Para {
    fn new(kind: Kind, words: String) -> Para {
        Para {
            kind,
            words,
            ..Para::default()
        }
    }
}

/// 一份剧本。
#[derive(Default)]
pub struct Script {
    /// 封面，已经是网页的写法。
    cover: String,
    paras: Vec<Para>,
    /// 纸多宽多高，英寸。
    paper: Option<(f64, f64)>,
}

/// 不是剧本、或者没有 Edge 的，照原文显示。
pub fn open(source: &Arc<Source>, ext: &str) -> Option<Result<Arc<dyn Session>>> {
    let made = read(source, ext).filter(|s| !s.paras.is_empty() || !s.cover.is_empty());
    if let Some(script) = made
        && crate::web::ready()
    {
        return Some(set(source, &script));
    }
    match source.bytes().starts_with(b"PK") {
        true => Some(Err(crate::broken())),
        false => crate::as_text(source),
    }
}

fn read(source: &Arc<Source>, ext: &str) -> Option<Script> {
    let b = source.bytes();
    if b.starts_with(b"PK") {
        let pkg = Package::open(b.to_vec())?;
        return match ext {
            "celtx" => celtx::read(&pkg),
            "fadein" | "osf" => osf::read(&pkg.xml("document.xml")?),
            _ => {
                let inner = |n: &&str| n.ends_with(".fountain") || n.ends_with(".md");
                let name = pkg.files().find(inner)?.to_owned();
                Some(fountain::read(&plain_text(&pkg.read(&name)?)))
            }
        };
    }
    let text = plain_text(b);
    match ext {
        "fountain" | "spmd" | "highland" => Some(fountain::read(&text)),
        "celtx" => None,
        _ => {
            let root = parse(&text[text.find('<')?..])?;
            if root.is("FinalDraft") {
                final_draft::read(&root)
            } else {
                osf::read(&root)
            }
        }
    }
}

/// 排成一页一页。封面单独一份，正文的页码才从 1 数起。
fn set(source: &Arc<Source>, script: &Script) -> Result<Arc<dyn Session>> {
    let (wide, tall) = script.paper.unwrap_or((8.5, 11.0));
    let body = body(&script.paras);
    // 汉字比字母高，行距要大些。
    let han = body.chars().take(20_000).any(|c| c >= '\u{2e80}');
    let page = |class: &str, inner: &str| {
        let line = if han { "16pt" } else { "12pt" };
        let html = format!(
            "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><style>@page{{size:{wide}in {tall}in}}\
             :root{{--line:{line};--wide:{wide}in;--tall:{tall}in}}{STYLE}</style></head><body class=\"{class}\">{inner}</body></html>"
        );
        Page {
            html,
            titles: Vec::new(),
            files: Vec::new(),
        }
    };
    let mut pages = Vec::new();
    if !script.cover.is_empty() {
        pages.push(page("cover", &script.cover));
    }
    if !script.paras.is_empty() {
        pages.push(page("script", &body));
    }
    let how = json!({
        "printBackground": true,
        "preferCSSPageSize": true,
        "generateTaggedPDF": true,
        "generateDocumentOutline": true,
    });
    print_on(source, &pages, Vec::new(), Some(how))
}

fn body(paras: &[Para]) -> String {
    let mut o = String::new();
    let mut i = 0;
    while i < paras.len() {
        let p = &paras[i];
        // 两个人同时说：左边一栏，右边一栏。
        if p.kind == Kind::Character {
            let n = speech(&paras[i..]);
            let next = &paras[i + n..];
            if next.first().is_some_and(|p| p.beside) {
                let m = speech(next);
                o.push_str("<div class=\"both\"><div>");
                paras[i..i + n].iter().for_each(|p| one(p, &mut o));
                o.push_str("</div><div>");
                next[..m].iter().for_each(|p| one(p, &mut o));
                o.push_str("</div></div>\n");
                i += n + m;
                continue;
            }
        }
        one(p, &mut o);
        i += 1;
    }
    o
}

/// 人物和跟着的对白一共几段。
fn speech(paras: &[Para]) -> usize {
    let said = |p: &&Para| matches!(p.kind, Kind::Aside | Kind::Dialogue | Kind::Lyrics);
    1 + paras[1..].iter().take_while(said).count()
}

fn one(p: &Para, o: &mut String) {
    let tag = match p.kind {
        Kind::Break => return o.push_str("<div class=\"break\"></div>"),
        Kind::Section(n) => ["h1", "h2", "h3", "h4", "h5"][usize::from(n.clamp(1, 5)) - 1],
        Kind::Act => "h1",
        Kind::Scene => "h2",
        _ => "p",
    };
    let style = match p.style.as_str() {
        "" => String::new(),
        s => format!(" style=\"{s}\""),
    };
    let n = escape(&p.number);
    // 右边的场次号写在标题外面：目录是从标题来的，不然一个号码出现两次。
    if !n.is_empty() {
        let _ = write!(o, "<div class=\"slug\"><i class=\"no end\">{n}</i>");
    }
    let _ = write!(o, "<{tag} class=\"{}\"{style}>", p.kind.class());
    if !n.is_empty() {
        let _ = write!(o, "<i class=\"no\">{n} </i>");
    }
    o.push_str(if p.words.is_empty() { "<br>" } else { &p.words });
    let _ = writeln!(o, "</{tag}>{}", if n.is_empty() { "" } else { "</div>" });
}

#[cfg(test)]
mod tests;
