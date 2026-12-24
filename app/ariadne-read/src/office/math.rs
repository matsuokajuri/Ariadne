//! Office 的公式（OMML）换成网页的公式（MathML）。

use super::xml::{El, escape};

pub fn to_html(e: &El) -> String {
    let mut all = Vec::new();
    if e.is("oMath") {
        all.push(e);
    } else {
        e.find_all("oMath", &mut all);
    }
    let block = e.is("oMathPara") || e.find("oMathPara").is_some();
    let mode = if block { r#" display="block""# } else { "" };
    let whole = |m: &&El| match m.kid("mathml").and_then(|n| n.kids.first()) {
        Some(n) => native(n),
        None => format!("<math{mode}>{}</math>", row(m)),
    };
    all.iter().map(whole).collect()
}

/// 本来就是 MathML 的（开放文档），包一层，和 Office 的公式走同一条路。
pub fn raw(math: &El) -> String {
    // 跟着字排，但按单独一行的大小画，LibreOffice 就是这样。
    let m = native(math).replacen(" display=\"block\"", "", 1).replacen(
        "<math",
        "<math displaystyle=\"true\"",
        1,
    );
    format!("<oMath><mathml>{m}</mathml></oMath>")
}

/// 照着写一遍，只留认识的元素和属性：文件里的东西不能原样放进网页。
fn native(e: &El) -> String {
    const TAGS: [&str; 26] = [
        "math",
        "mrow",
        "mi",
        "mn",
        "mo",
        "mtext",
        "ms",
        "mspace",
        "msup",
        "msub",
        "msubsup",
        "mfrac",
        "msqrt",
        "mroot",
        "munder",
        "mover",
        "munderover",
        "mtable",
        "mtr",
        "mtd",
        "mstyle",
        "mphantom",
        "mpadded",
        "merror",
        "mmultiscripts",
        "mprescripts",
    ];
    const ATTRS: [&str; 20] = [
        "display",
        "mathvariant",
        "stretchy",
        "fence",
        "separator",
        "form",
        "linethickness",
        "displaystyle",
        "accent",
        "accentunder",
        "columnalign",
        "columnspan",
        "rowspan",
        "width",
        "height",
        "depth",
        "largeop",
        "movablelimits",
        "lspace",
        "rspace",
    ];
    let inner = || {
        format!(
            "{}{}",
            escape(&e.text),
            e.kids.iter().map(native).collect::<String>()
        )
    };
    let n = &*e.name;
    if n.is_empty() {
        return escape(&e.text);
    }
    if n.starts_with("annotation") {
        return String::new();
    }
    if n == "mfenced" {
        // 浏览器不认这个了，拆成括号和内容。
        let op = |s: &str| format!("<mo stretchy=\"true\">{}</mo>", escape(s));
        let marks: Vec<char> = e
            .at("separators")
            .unwrap_or(",")
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        let mut o = op(e.at("open").unwrap_or("("));
        for (i, k) in e.kids.iter().enumerate() {
            if i > 0
                && let Some(m) = marks.get(i - 1).or(marks.last())
            {
                o.push_str(&format!("<mo>{}</mo>", escape(&m.to_string())));
            }
            o.push_str(&native(k));
        }
        return format!("<mrow>{o}{}</mrow>", op(e.at("close").unwrap_or(")")));
    }
    if !TAGS.contains(&n) {
        return format!("<mrow>{}</mrow>", inner());
    }
    let attrs: String = e
        .attrs
        .iter()
        .filter(|a| ATTRS.contains(&&*a.0))
        .map(|(k, v)| format!(" {k}=\"{}\"", escape(v)))
        .collect();
    format!("<{n}{attrs}>{}</{n}>", inner())
}

/// 一串内容，包成一个整体。
fn row(e: &El) -> String {
    format!("<mrow>{}</mrow>", inside(e))
}

fn part(e: &El, name: &str) -> String {
    e.kid(name).map_or_else(|| "<mrow></mrow>".into(), row)
}

fn inside(e: &El) -> String {
    e.kids.iter().map(one).collect()
}

fn op(s: &str) -> String {
    format!(r#"<mo stretchy="true">{}</mo>"#, escape(s))
}

fn one(e: &El) -> String {
    let p = |n: &str| part(e, n);
    let prop = |k: &str| {
        e.kids
            .first()
            .filter(|f| f.name.ends_with("Pr"))
            .and_then(|f| f.val(k))
            .map(str::to_owned)
    };
    let on = |k: &str| e.kids.first().and_then(|f| f.on(k)) == Some(true);
    match &*e.name {
        "r" => run(e),
        "f" => match prop("type").as_deref() {
            Some("lin") => format!("{}<mo>/</mo>{}", p("num"), p("den")),
            Some("noBar") => format!(
                r#"<mfrac linethickness="0">{}{}</mfrac>"#,
                p("num"),
                p("den")
            ),
            _ => format!("<mfrac>{}{}</mfrac>", p("num"), p("den")),
        },
        "sSup" => format!("<msup>{}{}</msup>", p("e"), p("sup")),
        "sSub" => format!("<msub>{}{}</msub>", p("e"), p("sub")),
        "sSubSup" => format!("<msubsup>{}{}{}</msubsup>", p("e"), p("sub"), p("sup")),
        "sPre" => format!(
            "<mmultiscripts>{}<mprescripts/>{}{}</mmultiscripts>",
            p("e"),
            p("sub"),
            p("sup")
        ),
        "rad" => {
            if on("degHide") || e.kid("deg").is_none_or(|d| d.words().is_empty()) {
                format!("<msqrt>{}</msqrt>", p("e"))
            } else {
                format!("<mroot>{}{}</mroot>", p("e"), p("deg"))
            }
        }
        "nary" => {
            let sign = prop("chr").unwrap_or_else(|| "∫".into());
            let sign = format!(
                r#"<mo largeop="true" movablelimits="false">{}</mo>"#,
                escape(&sign)
            );
            // 没写的话，积分号的上下限在右边，求和、连乘的在上下。
            let under = match prop("limLoc") {
                Some(l) => l == "undOvr",
                None => !sign.contains(|c| ('∫'..='∳').contains(&c)),
            };
            let (lo, hi) = (!on("subHide"), !on("supHide"));
            let tag = match (lo, hi, under) {
                (true, true, true) => "munderover",
                (true, false, true) => "munder",
                (false, true, true) => "mover",
                (true, true, false) => "msubsup",
                (true, false, false) => "msub",
                (false, true, false) => "msup",
                _ => "mrow",
            };
            let sub = if lo { p("sub") } else { String::new() };
            let sup = if hi { p("sup") } else { String::new() };
            format!("<{tag}>{sign}{sub}{sup}</{tag}>{}", p("e"))
        }
        "d" => {
            let (a, b) = (
                prop("begChr").unwrap_or_else(|| "(".into()),
                prop("endChr").unwrap_or_else(|| ")".into()),
            );
            let sep = prop("sepChr").unwrap_or_else(|| "|".into());
            let v: Vec<String> = e.all("e").map(row).collect();
            format!("<mrow>{}{}{}</mrow>", op(&a), v.join(&op(&sep)), op(&b))
        }
        "m" => {
            let rows: String = e
                .all("mr")
                .map(|r| {
                    format!(
                        "<mtr>{}</mtr>",
                        r.all("e")
                            .map(|c| format!("<mtd>{}</mtd>", inside(c)))
                            .collect::<String>()
                    )
                })
                .collect();
            format!("<mtable>{rows}</mtable>")
        }
        "eqArr" => {
            let rows: String = e
                .all("e")
                .map(|r| {
                    format!(
                        r#"<mtr><mtd style="text-align:left">{}</mtd></mtr>"#,
                        inside(r)
                    )
                })
                .collect();
            format!("<mtable>{rows}</mtable>")
        }
        "func" => format!("{}<mo>&#8289;</mo>{}", p("fName"), p("e")),
        "acc" => {
            let c = prop("chr").unwrap_or_else(|| "\u{302}".into());
            // 组合用的附加符号换成能单独显示的。
            let c = match c.as_str() {
                "\u{302}" => "^",
                "\u{303}" => "~",
                "\u{304}" | "\u{305}" => "¯",
                "\u{307}" => "˙",
                "\u{308}" => "¨",
                "\u{30C}" => "ˇ",
                "\u{20D7}" => "→",
                "\u{20D6}" => "←",
                c => c,
            };
            format!(r#"<mover accent="true">{}{}</mover>"#, p("e"), op(c))
        }
        "bar" => {
            if prop("pos").as_deref() == Some("top") {
                format!(r#"<mover>{}{}</mover>"#, p("e"), op("¯"))
            } else {
                format!(r#"<munder>{}{}</munder>"#, p("e"), op("_"))
            }
        }
        "groupChr" => {
            let c = prop("chr").unwrap_or_else(|| "⏟".into());
            if prop("pos").as_deref() == Some("top") {
                format!("<mover>{}{}</mover>", p("e"), op(&c))
            } else {
                format!("<munder>{}{}</munder>", p("e"), op(&c))
            }
        }
        "limLow" => format!("<munder>{}{}</munder>", p("e"), p("lim")),
        "limUpp" => format!("<mover>{}{}</mover>", p("e"), p("lim")),
        "borderBox" => format!(
            r#"<mrow style="border:.6pt solid;padding:2pt">{}</mrow>"#,
            p("e")
        ),
        "phant" => format!("<mphantom>{}</mphantom>", p("e")),
        "box" | "e" | "oMath" | "ins" => row(e),
        _ => String::new(),
    }
}

fn run(e: &El) -> String {
    let props = e.kid("rPr");
    let plain = props.is_some_and(|p| p.val("sty") == Some("p") || p.on("nor") == Some(true));
    let bold = props.is_some_and(|p| matches!(p.val("sty"), Some("b" | "bi")));
    let text: String = e.all("t").map(|t| t.text.as_str()).collect();
    let style = if bold {
        r#" style="font-weight:700""#
    } else {
        ""
    };
    let mut out = String::new();
    let mut digits = String::new();
    let mut words = String::new();
    let flush = |digits: &mut String, words: &mut String, out: &mut String| {
        if !digits.is_empty() {
            out.push_str(&format!("<mn{style}>{digits}</mn>"));
            digits.clear();
        }
        if !words.is_empty() {
            out.push_str(&format!(
                r#"<mi mathvariant="normal"{style}>{}</mi>"#,
                escape(words)
            ));
            words.clear();
        }
    };
    if props.is_some_and(|p| p.on("nor") == Some(true)) {
        return format!("<mtext{style}>{}</mtext>", escape(&text));
    }
    for c in text.chars() {
        if c.is_ascii_digit() || (c == '.' && !digits.is_empty()) {
            if !words.is_empty() {
                flush(&mut digits, &mut words, &mut out);
            }
            digits.push(c);
        } else if c.is_alphabetic() || c == '∞' || c == '∂' {
            if plain {
                if !digits.is_empty() {
                    flush(&mut digits, &mut words, &mut out);
                }
                words.push(c);
            } else {
                flush(&mut digits, &mut words, &mut out);
                out.push_str(&format!("<mi{style}>{}</mi>", escape(&c.to_string())));
            }
        } else {
            flush(&mut digits, &mut words, &mut out);
            if c.is_whitespace() {
                out.push_str(r#"<mspace width=".28em"/>"#);
            } else if c != '\u{200b}' {
                out.push_str(&format!("<mo>{}</mo>", escape(&c.to_string())));
            }
        }
    }
    flush(&mut digits, &mut words, &mut out);
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn fraction_in_a_root() {
        let x = super::super::xml::parse(
            "<oMath><rad><radPr><degHide/></radPr><deg/><e><f><num><r><t>x+12</t></r></num><den><r><t>2</t></r></den></f></e></rad></oMath>",
        )
        .unwrap();
        let s = super::to_html(&x);
        assert!(
            s.contains("<msqrt>") && s.contains("<mi>x</mi><mo>+</mo><mn>12</mn>"),
            "{s}"
        );
    }
}
