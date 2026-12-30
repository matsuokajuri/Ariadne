//! 盒子：笔记本里排版好的式子。换成一行字、MathML，或者带图、带表格的 HTML。

use std::borrow::Cow;
use std::fmt::Write as _;

use super::expr::{Ex, option, rule};
use super::{chars, plot, space};
use crate::office::xml::escape;

/// 模板套模板，展开出来的最多这么多。
const MOST: usize = 2_000_000;

/// 只是套在外面的盒子，里面才是内容。
fn inside(e: &Ex) -> Option<&Ex> {
    let Ex::Call(name, a) = e else { return None };
    match &**name {
        "InterpretationBox"
        | "TagBox"
        | "StyleBox"
        | "FormBox"
        | "PaneBox"
        | "PanelBox"
        | "ItemBox"
        | "AdjustmentBox"
        | "TooltipBox"
        | "MouseoverBox"
        | "ButtonBox"
        | "ErrorBox"
        | "FrameBox"
        | "BoxData"
        | "HighlightBox"
        | "RotationBox"
        | "EventHandlerBox"
        | "Cell"
        | "Deploy"
        | "ActionMenuBox"
        | "PopupMenuBox"
        | "GeometricTransformationBox"
        | "AttachmentBox"
        | "TextData"
        | "ExpressionCell" => a.first(),
        "DynamicModuleBox" => a.get(1),
        "PaneSelectorBox" => {
            let rules = a.first()?.args();
            let small = rules
                .iter()
                .filter_map(rule)
                .find(|(k, _)| k.name() == "False");
            small.or_else(|| rules.iter().find_map(rule)).map(|r| r.1)
        }
        "OverlayBox" => a.first()?.args().first(),
        "OpenerBox" | "CheckboxBox" => None,
        _ => None,
    }
}

/// 剥掉外面几层，模板换成它要显示的样子。
pub fn shown(e: &Ex) -> Cow<'_, Ex> {
    let mut e = Cow::Borrowed(e);
    for _ in 0..64 {
        let next = match &e {
            Cow::Borrowed(b) => match inside(b) {
                Some(i) => Cow::Borrowed(i),
                None => match filled(b) {
                    Some(i) => Cow::Owned(i),
                    None => break,
                },
            },
            Cow::Owned(o) => match inside(o).cloned().or_else(|| filled(o)) {
                Some(i) => Cow::Owned(i),
                None => break,
            },
        };
        e = next;
    }
    e
}

/// 模板盒子照它自己带的样子展开；没带的认几种常见的。
fn filled(e: &Ex) -> Option<Ex> {
    if !e.is("TemplateBox") {
        return None;
    }
    let all = e.args();
    let args = match all.first()? {
        Ex::Call(n, a) if &**n == "Association" => {
            let values = a.iter().filter_map(rule);
            values.map(|(_, v)| v.clone()).collect()
        }
        a => a.args().to_vec(),
    };
    let tag = all.get(1).and_then(Ex::str).unwrap_or_default();
    if let Some(Ex::Call(f, body)) = option(all, "DisplayFunction")
        && &**f == "Function"
        && let Some(body) = body.last()
    {
        let mut room = MOST;
        return fill(body, &args, all.first()?, &mut room);
    }
    let text = |s: &str| Ex::Str(s.into());
    let row = |v: Vec<Ex>| Ex::call("RowBox", vec![Ex::List(v)]);
    let first = || args.first().cloned().unwrap_or_else(|| text(""));
    let around = |a: &str, b: &str| row(vec![text(a), first(), text(b)]);
    let grid = |rows: Vec<Ex>| {
        let rows = rows.into_iter().map(|e| Ex::List(vec![e])).collect();
        Ex::call("GridBox", vec![Ex::List(rows)])
    };
    Some(match tag {
        "RowDefault" | "RowNoSeparators" => row(args),
        "RowWithSeparators" | "RowWithSeparator" => {
            let mut out = Vec::new();
            for (i, a) in args.iter().skip(1).enumerate() {
                if i > 0 {
                    out.push(args[0].clone());
                }
                out.push(a.clone());
            }
            row(out)
        }
        "Abs" | "Det" => around("|", "|"),
        "Norm" => around("‖", "‖"),
        "Floor" => around("⌊", "⌋"),
        "Ceiling" => around("⌈", "⌉"),
        "Conjugate" => Ex::call("SuperscriptBox", vec![first(), text("*")]),
        "Transpose" => Ex::call("SuperscriptBox", vec![first(), text("ᵀ")]),
        "Factorial" => around("", "!"),
        "Binomial" => row(vec![text("("), grid(args), text(")")]),
        "Superscript" if args.len() == 2 => Ex::call("SuperscriptBox", args),
        "Subscript" if args.len() == 2 => Ex::call("SubscriptBox", args),
        "Legended" => row(args),
        "Quantity" | "QuantityPostfix" if args.len() >= 2 => {
            row(vec![args[0].clone(), text("\u{2009}"), args[1].clone()])
        }
        "MessageTemplate" | "MessageTemplate2" if args.len() >= 3 => {
            let name = |i: usize| linear(&args[i], &TEXT);
            row(vec![
                text(&format!("{}::{}: ", name(0), name(1))),
                args[2].clone(),
            ])
        }
        "LineLegend" | "PointLegend" | "SwatchLegend" | "BarLegend" => grid(args),
        "Entity" | "EntityClass" | "EntityProperty" | "DateObject" | "TimeObject" | "Hyperlink"
        | "HyperlinkDefault" | "HyperlinkURL" | "RefLink" | "RefLinkPlain" | "IconizedObject"
        | "GeoPosition" | "Key0" | "OrangeLink" | "WebLink" => first(),
        "Spacer1" | "Spacer" => text(" "),
        _ => {
            let mut out = vec![text(tag), text("(")];
            for (i, a) in args.iter().enumerate() {
                if i > 0 {
                    out.push(text(", "));
                }
                out.push(a.clone());
            }
            out.push(text(")"));
            row(out)
        }
    })
}

/// 把 `#1`、`#2` 换成给的东西。
fn fill(e: &Ex, args: &[Ex], named: &Ex, room: &mut usize) -> Option<Ex> {
    *room = room.checked_sub(1)?;
    let blank = || Ex::Str("".into());
    let kids = |a: &[Ex], room: &mut usize| -> Option<Vec<Ex>> {
        let mut out = Vec::with_capacity(a.len());
        for k in a {
            match k {
                Ex::Call(n, s) if matches!(&**n, "SlotSequence" | "TemplateSlotSequence") => {
                    let from = match s.first() {
                        Some(Ex::Int(v)) => (*v).max(1) as usize - 1,
                        _ => 0,
                    };
                    for (i, a) in args.iter().skip(from).enumerate() {
                        if let (true, Some(between)) = (i > 0, s.get(1)) {
                            out.push(between.clone());
                        }
                        out.push(a.clone());
                    }
                }
                k => out.push(fill(k, args, named, room)?),
            }
        }
        Some(out)
    };
    Some(match e {
        Ex::Call(n, a) if matches!(&**n, "Slot" | "TemplateSlot") => match a.first() {
            Some(Ex::Int(i)) => {
                let one = usize::try_from(i - 1).ok().and_then(|i| args.get(i));
                *room = room.checked_sub(one.map_or(0, weight))?;
                one.cloned().unwrap_or_else(blank)
            }
            Some(Ex::Str(k)) => option(named.args(), k).cloned().unwrap_or_else(blank),
            _ => blank(),
        },
        Ex::Call(n, a) => Ex::Call(n.clone(), kids(a, room)?),
        Ex::List(a) => Ex::List(kids(a, room)?),
        e => e.clone(),
    })
}

fn weight(e: &Ex) -> usize {
    1 + e.args().iter().map(weight).sum::<usize>()
}

/// 换成一行字时的写法。
pub struct How {
    /// 代码：字符串带引号，运算符两边空一格，上标写成 `^`。
    pub code: bool,
}

pub const CODE: How = How { code: true };
pub const TEXT: How = How { code: false };

/// 换成一行字（代码里的换行照旧，缩进照括号补上）。
pub fn linear(e: &Ex, how: &How) -> String {
    let mut out = String::new();
    write_line(e, how, &mut out, 0);
    if how.code && out.contains('\n') {
        return indented(&out);
    }
    out
}

/// 前后要空一格的运算符。
fn spaced(s: &str) -> bool {
    matches!(
        s,
        "=" | ":="
            | "->"
            | "→"
            | ":>"
            | "⧴"
            | "=="
            | "⩵"
            | "!="
            | "≠"
            | "<="
            | ">="
            | "≤"
            | "≥"
            | "<"
            | ">"
            | "+"
            | "-"
            | "*"
            | "/."
            | "//."
            | "/;"
            | "//"
            | "&&"
            | "||"
            | "∧"
            | "∨"
            | "<>"
            | "==="
            | "=!="
            | "/@"
            | "@@"
            | "∈"
            | "|"
            | "^="
            | "+="
            | "-="
            | "~"
            | "↔"
            | "<->"
    )
}

fn write_line(e: &Ex, how: &How, out: &mut String, deep: usize) {
    if deep > 300 {
        return;
    }
    let e = shown(e);
    match &*e {
        Ex::Str(s) => {
            let s = chars::plain(s);
            match s.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
                Some(inner) if !how.code => out.push_str(inner),
                _ => out.push_str(&s),
            }
        }
        Ex::Int(v) => _ = write!(out, "{v}"),
        Ex::Real(v) => _ = write!(out, "{v}"),
        Ex::Long(s) | Ex::Sym(s) => out.push_str(s),
        Ex::List(all) => {
            for a in all {
                write_line(a, how, out, deep + 1);
            }
        }
        Ex::Apply(_) => {}
        Ex::Call(name, a) => {
            let one = |i: usize| {
                let mut s = String::new();
                if let Some(a) = a.get(i) {
                    write_line(a, how, &mut s, deep + 1);
                }
                s
            };
            // 不止一个词的加上括号。
            let tight = |i: usize| {
                let s = one(i);
                let bare = s
                    .chars()
                    .all(|c| c.is_alphanumeric() || "._′\"'*†".contains(c));
                if bare { s } else { format!("({s})") }
            };
            match &**name {
                "RowBox" => row(a, how, out, deep),
                "SuperscriptBox" => {
                    let up = one(1);
                    match up.trim() {
                        "′" => *out += &format!("{}'", one(0)),
                        "″" | "′′" => *out += &format!("{}''", one(0)),
                        _ => *out += &format!("{}^{}", tight(0), tight(1)),
                    }
                }
                "SubscriptBox" if how.code => {
                    *out += &format!("Subscript[{}, {}]", one(0), one(1));
                }
                "SubscriptBox" => *out += &format!("{}_{}", one(0), tight(1)),
                "SubsuperscriptBox" if how.code => {
                    *out += &format!("Subsuperscript[{}, {}, {}]", one(0), one(1), one(2));
                }
                "SubsuperscriptBox" | "UnderoverscriptBox" => {
                    *out += &format!("{}_{}^{}", one(0), tight(1), tight(2));
                }
                "OverscriptBox" if how.code => {
                    *out += &format!("Overscript[{}, {}]", one(0), one(1));
                }
                "OverscriptBox" => *out += &format!("{}{}", one(0), one(1)),
                "UnderscriptBox" if how.code => {
                    *out += &format!("Underscript[{}, {}]", one(0), one(1));
                }
                "UnderscriptBox" => *out += &format!("{}_{}", one(0), tight(1)),
                "FractionBox" => *out += &format!("{}/{}", tight(0), tight(1)),
                "SqrtBox" if how.code => *out += &format!("Sqrt[{}]", one(0)),
                "SqrtBox" => *out += &format!("√{}", tight(0)),
                "RadicalBox" if how.code => *out += &format!("Surd[{}, {}]", one(0), one(1)),
                "RadicalBox" => *out += &format!("{}^(1/{})", tight(0), one(1)),
                "GridBox" => {
                    let rows = a.first().map(Ex::args).unwrap_or_default();
                    for (i, r) in rows.iter().enumerate() {
                        if i > 0 {
                            out.push('\n');
                        }
                        for (j, c) in r.args().iter().enumerate() {
                            if j > 0 {
                                out.push('\t');
                            }
                            write_line(c, how, out, deep + 1);
                        }
                    }
                }
                "GraphicsBox" | "RasterBox" => out.push_str("-Graphics-"),
                "Graphics3DBox" => out.push_str("-Graphics3D-"),
                "CheckboxBox" => out.push_str(match a.first().map(Ex::name) {
                    Some("True") => "☑",
                    _ => "☐",
                }),
                _ => {}
            }
        }
    }
}

fn row(a: &[Ex], how: &How, out: &mut String, deep: usize) {
    let kids = match a.first() {
        Some(Ex::List(k)) => &k[..],
        _ => a,
    };
    for (i, k) in kids.iter().enumerate() {
        let sign = k.str().map(chars::plain).unwrap_or_default();
        let next = kids.get(i + 1).and_then(Ex::str).unwrap_or("x");
        let next = chars::plain(next);
        let open = next.starts_with(char::is_whitespace);
        if how.code && i > 0 && i + 1 < kids.len() && spaced(&sign) {
            if !out.ends_with(char::is_whitespace) {
                out.push(' ');
            }
            out.push_str(&sign);
            if !open {
                out.push(' ');
            }
            continue;
        }
        write_line(k, how, out, deep + 1);
        if matches!(&*sign, "," | ";") && i + 1 < kids.len() && !open {
            out.push(' ');
        }
    }
}

/// 换行后面照括号的层数缩进。
fn indented(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 5 / 4);
    let (mut deep, mut quoted) = (0usize, false);
    for (i, line) in s.split('\n').enumerate() {
        let line = if quoted { line } else { line.trim_matches(' ') };
        if i > 0 {
            out.push('\n');
            if !quoted && !line.is_empty() {
                let closes = line.starts_with([']', '}', ')', '⟧']) || line.starts_with("|>");
                out.extend(std::iter::repeat_n(
                    "  ",
                    (deep - usize::from(closes && deep > 0)).min(40),
                ));
            }
        }
        out.push_str(line);
        let mut skip = false;
        for c in line.chars() {
            match c {
                _ if skip => skip = false,
                '\\' if quoted => skip = true,
                '"' => quoted = !quoted,
                _ if quoted => {}
                '[' | '{' | '(' | '⟦' => deep += 1,
                ']' | '}' | ')' | '⟧' => deep = deep.saturating_sub(1),
                _ => {}
            }
        }
    }
    out
}

/// 里面只有一行行的字，没有上下标、分数一类要排的。
pub fn is_flat(e: &Ex) -> bool {
    let e = shown(e);
    match &*e {
        Ex::Call(n, a) if &**n == "RowBox" => {
            let kids = a.first().map(Ex::args).unwrap_or_default();
            kids.iter().all(is_flat)
        }
        Ex::List(a) => a.iter().all(is_flat),
        Ex::Call(..) | Ex::Apply(_) => false,
        _ => true,
    }
}

/// 里面有没有图。
pub fn has_picture(e: &Ex) -> bool {
    let e = shown(e);
    match &*e {
        Ex::Call(n, _) if matches!(&**n, "GraphicsBox" | "Graphics3DBox" | "RasterBox") => true,
        e => e.args().iter().any(has_picture),
    }
}

/// 写成 MathML 的里面一段。
fn math(e: &Ex, out: &mut String, deep: usize) {
    if deep > 200 {
        return;
    }
    // 颜色、粗体留着。
    if let Ex::Call(n, a) = e
        && &**n == "StyleBox"
        && let Some(color) = super::plot::color_of(a)
    {
        *out += &format!("<mstyle mathcolor=\"{color}\">");
        if let Some(a) = a.first() {
            math(a, out, deep + 1);
        }
        return out.push_str("</mstyle>");
    }
    let e = shown(e);
    let put = |tag: &str, a: &[Ex], order: &[usize], out: &mut String| {
        *out += &format!("<{tag}>");
        for i in order {
            out.push_str("<mrow>");
            if let Some(a) = a.get(*i) {
                math(a, out, deep + 1);
            }
            out.push_str("</mrow>");
        }
        *out += &format!("</{tag}>");
    };
    match &*e {
        Ex::Str(s) => word(&chars::plain(s), out),
        Ex::List(a) => a.iter().for_each(|a| math(a, out, deep + 1)),
        Ex::Call(n, a) => match &**n {
            "RowBox" => {
                out.push_str("<mrow>");
                let kids = a.first().map(Ex::args).unwrap_or_default();
                let cases = kids.first().and_then(Ex::str);
                let cases = cases.is_some_and(|s| chars::plain(s) == "{") && kids.len() == 2;
                for k in kids {
                    match cases && shown(k).is("GridBox") {
                        true => grid(&shown(k), " columnalign=\"left\"", out, deep),
                        false => math(k, out, deep + 1),
                    }
                }
                out.push_str("</mrow>");
            }
            "SuperscriptBox" => put("msup", a, &[0, 1], out),
            "SubscriptBox" => put("msub", a, &[0, 1], out),
            "SubsuperscriptBox" => put("msubsup", a, &[0, 1, 2], out),
            "OverscriptBox" => put("mover", a, &[0, 1], out),
            "UnderscriptBox" => put("munder", a, &[0, 1], out),
            "UnderoverscriptBox" => put("munderover", a, &[0, 1, 2], out),
            "FractionBox" => put("mfrac", a, &[0, 1], out),
            "SqrtBox" => put("msqrt", a, &[0], out),
            "RadicalBox" => put("mroot", a, &[0, 1], out),
            "GridBox" => grid(&e, "", out, deep),
            _ => {
                let s = linear(&e, &TEXT);
                if !s.is_empty() {
                    *out += &format!("<mtext>{}</mtext>", escape(&s));
                }
            }
        },
        e => {
            let s = linear(e, &TEXT);
            word(&s, out);
        }
    }
}

fn grid(e: &Ex, attrs: &str, out: &mut String, deep: usize) {
    *out += &format!("<mtable{attrs}>");
    for r in e.args().first().map(Ex::args).unwrap_or_default() {
        out.push_str("<mtr>");
        for c in r.args() {
            out.push_str("<mtd>");
            math(c, out, deep + 1);
            out.push_str("</mtd>");
        }
        out.push_str("</mtr>");
    }
    out.push_str("</mtable>");
}

/// 一个词：数、名字、符号还是文字。
fn word(s: &str, out: &mut String) {
    if let Some(t) = s.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        *out += &format!("<mtext>{}</mtext>", escape(t));
        return;
    }
    let t = s.trim();
    if t.is_empty() {
        if !s.is_empty() {
            out.push_str("<mspace width=\"0.25em\"/>");
        }
        return;
    }
    let tag = if t.starts_with(|c: char| c.is_ascii_digit()) || t.starts_with('.') && t.len() > 1 {
        "mn"
    } else if t.contains(char::is_whitespace) {
        "mtext"
    } else if t.starts_with(char::is_alphabetic) || t == "∞" {
        "mi"
    } else {
        "mo"
    };
    *out += &format!("<{tag}>{}</{tag}>", escape(t));
}

/// 一个完整的 `<math>`。
pub fn formula(e: &Ex, display: bool) -> String {
    let mut out = String::from("<math xmlns=\"http://www.w3.org/1998/Math/MathML\"");
    if display {
        out.push_str(" display=\"block\"");
    }
    out.push_str("><mrow>");
    math(e, &mut out, 0);
    out.push_str("</mrow></math>");
    out
}

/// 混着图、表格和式子的：写成 HTML。`lost` 是画不出来的数量。
pub fn html(e: &Ex, lost: &mut usize, deep: usize) -> String {
    if deep > 60 {
        return String::new();
    }
    let e = shown(e);
    match &*e {
        Ex::Call(n, _) if matches!(&**n, "GraphicsBox" | "Graphics3DBox") => {
            match picture(&e, lost) {
                Some(svg) => svg,
                None => {
                    *lost += 1;
                    String::new()
                }
            }
        }
        Ex::Call(n, a) if &**n == "GridBox" => {
            let mut out = String::from("<table>");
            for r in a.first().map(Ex::args).unwrap_or_default() {
                out.push_str("<tr>");
                for c in r.args() {
                    out.push_str("<td>");
                    out += &html(c, lost, deep + 1);
                    out.push_str("</td>");
                }
                out.push_str("</tr>");
            }
            out + "</table>"
        }
        Ex::Call(n, a) if &**n == "RowBox" && has_picture(&e) => {
            let kids = a.first().map(Ex::args).unwrap_or_default();
            kids.iter().map(|k| html(k, lost, deep + 1)).collect()
        }
        Ex::List(a) if has_picture(&e) => a.iter().map(|k| html(k, lost, deep + 1)).collect(),
        Ex::Call(n, _) if &**n == "DynamicBox" => {
            *lost += 1;
            String::new()
        }
        e if is_flat(e) => {
            let s = linear(e, &TEXT);
            escape(&s).replace('\n', "<br/>")
        }
        e => formula(e, false),
    }
}

/// 一张图：SVG。
pub fn picture(e: &Ex, lost: &mut usize) -> Option<String> {
    match e.name() {
        "GraphicsBox" => plot::svg(e, lost),
        "Graphics3DBox" => space::svg(e, lost),
        _ => None,
    }
}
