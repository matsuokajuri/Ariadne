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
    // 跟着字走、又照单独一行的样子写的。
    let big = e.flag("big") == Some(true);
    let cx = Cx {
        display: block || big,
        small: false,
        deep: false,
    };
    let whole = |m: &&El| {
        match m.kid("mathml").and_then(|n| n.kids.first()) {
        Some(n) => native(n),
        None if block && numbered(m).is_some() => numbered(m)
            .map(|(l, r)| {
                let f = |e: &El| pieces(e, cx).concat();
                format!(
                    r#"<span class="tg"><span></span><math display="block"><mrow>{}</mrow></math><span class="tn"><math><mrow>{}</mrow></math></span></span>"#,
                    f(&l),
                    f(&r)
                )
            })
            .unwrap_or_default(),
        None if lines(m, cx).len() > 1 => {
            let v = lines(m, cx);
            if block {
                stacked(&v)
            } else {
                let one = |(v, _): &(Vec<String>, _)| {
                    format!("<math><mrow>{}</mrow></math>", v.concat())
                };
                v.iter().map(one).collect::<Vec<_>>().join("<br>")
            }
        }
        None if big => format!(
            r#"<math displaystyle="true"><mrow>{}</mrow></math>"#,
            pieces(m, cx).concat()
        ),
        // 一块一个，行末放不下的时候好断开；单独一行的放得下就不断，由脚本来看。
        None => {
            let v = pieces(m, cx);
            if block {
                let v = v.join(r#"</mrow><mrow class="bk">"#);
                format!(r#"<math display="block"><mrow>{v}</mrow></math>"#)
            } else {
                v.iter()
                    .map(|s| format!("<math><mrow>{s}</mrow></math>"))
                    .collect()
            }
        }
    }
    };
    all.iter().map(whole).collect()
}

/// 公式里手动换了行的，一行一份：可以断开的几块，写明和第一行第几个符号对齐的带着它。
fn lines(m: &El, cx: Cx) -> Vec<(Vec<String>, Option<usize>)> {
    let mut all: Vec<(Vec<El>, Option<usize>)> = vec![(Vec::new(), None)];
    for k in &m.kids {
        let brk = k
            .is("r")
            .then(|| k.all("rPr").find_map(|p| p.kid("brk")))
            .flatten();
        if let Some(b) = brk {
            all.push((Vec::new(), b.num("alnAt").map(|n| n as usize)));
        }
        if let Some(l) = all.last_mut() {
            l.0.push(k.clone());
        }
        if k.is("r") && k.kid("br").is_some() {
            all.push((Vec::new(), None));
        }
    }
    all.into_iter()
        .map(|(kids, at)| {
            let e = super::xml::Node {
                name: "e".into(),
                kids,
                ..Default::default()
            };
            (pieces(&e.into(), cx), at)
        })
        .filter(|l| l.0.iter().any(|p| !p.is_empty()))
        .collect()
}

/// 换了行的公式：整体居中，各行靠左；要对齐的垫上看不见的第一行的开头。
fn stacked(lines: &[(Vec<String>, Option<usize>)]) -> String {
    let rows: Vec<Vec<(String, String)>> = lines
        .iter()
        .enumerate()
        .map(|(i, (v, at))| {
            let n = at.filter(|_| i > 0).unwrap_or(0).min(lines[0].0.len() - 1);
            let mut s = v.concat();
            if n > 0 {
                s = format!(
                    "<mphantom><mrow>{}</mrow></mphantom>{s}",
                    lines[0].0[..n].concat()
                );
            }
            vec![("left".to_owned(), format!("<mrow>{s}</mrow>"))]
        })
        .collect();
    let t = table(&rows, 0.0).replacen("<mtable>", r#"<mtable displaystyle="true">"#, 1);
    format!(r#"<math display="block">{t}</math>"#)
}

/// 一行公式末尾的编号：`#` 前面是公式，后面是编号。
fn split(row: &El) -> Option<(El, El)> {
    let has = |k: &El| k.is("r") && k.all("t").any(|t| t.text.contains('#'));
    let at = row.kids.iter().rposition(has)?;
    let run = &row.kids[at];
    let text: String = run.all("t").map(|t| t.text.as_str()).collect();
    let (a, b) = text.rsplit_once('#')?;
    let part = |s: &str| -> El {
        let mut n = (**run).clone();
        n.kids.retain(|k| !k.is("t"));
        n.kids.push(
            super::xml::Node {
                name: "t".into(),
                text: s.to_owned(),
                ..Default::default()
            }
            .into(),
        );
        n.into()
    };
    let side = |kids: Vec<El>| -> El {
        super::xml::Node {
            name: "e".into(),
            kids,
            ..Default::default()
        }
        .into()
    };
    let mut left = row.kids[..at].to_vec();
    left.push(part(a));
    let mut right = vec![part(b)];
    right.extend(row.kids[at + 1..].iter().cloned());
    Some((side(left), side(right)))
}

/// 单独一行、带编号的公式。
fn numbered(m: &El) -> Option<(El, El)> {
    let mut own = m.kids.iter().filter(|k| !k.name.ends_with("Pr"));
    let first = own.next()?;
    if first.is("eqArr") && own.next().is_none() {
        let mut rows = first.all("e");
        let row = rows.next()?;
        return split(row).filter(|_| rows.next().is_none());
    }
    // 没有编好的，后面整个是括号里的才算。
    split(m).filter(|(_, r)| {
        let t = r.words();
        t.starts_with('(') && t.ends_with(')')
    })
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
fn row(e: &El, cx: Cx) -> String {
    format!("<mrow>{}</mrow>", inside(e, cx))
}

fn part(e: &El, name: &str, cx: Cx) -> String {
    e.kid(name)
        .map_or_else(|| "<mrow></mrow>".into(), |k| row(k, cx))
}

fn inside(e: &El, cx: Cx) -> String {
    spaced(&atoms(e, cx), cx)
        .into_iter()
        .map(|(_, s)| s)
        .collect()
}

/// 排到哪一层了：单独一行的大公式，还是跟着字走的；是不是在上下标里。
#[derive(Clone, Copy)]
struct Cx {
    display: bool,
    small: bool,
    /// 在分数里面。
    deep: bool,
}

impl Cx {
    fn script(self) -> Cx {
        Cx {
            display: false,
            small: true,
            deep: false,
        }
    }
    fn inline(self) -> Cx {
        Cx {
            display: false,
            ..self
        }
    }
}

/// 一个符号在式子里算什么，前后空多少由它定。
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Plain,
    /// 求和号、积分号、函数名。
    Big,
    /// 加减乘除。
    Binary,
    /// 等号、大于小于、箭头。
    Relation,
    Open,
    Close,
    Comma,
    /// 打出来的空格。
    Blank,
    /// 多行公式里的对齐记号 `&`。
    Mark,
}

struct Atom {
    kind: Kind,
    html: String,
}

fn atom(kind: Kind, html: String) -> Atom {
    Atom { kind, html }
}

fn kind(c: char) -> Kind {
    match c {
        '(' | '[' | '{' | '⟨' | '⌊' | '⌈' => Kind::Open,
        ')' | ']' | '}' | '⟩' | '⌋' | '⌉' | '!' => Kind::Close,
        ',' | ';' => Kind::Comma,
        '+' | '−' | '±' | '∓' | '×' | '÷' | '*' | '∗' | '∘' | '∙' | '·' | '⋅' | '⋆' | '∖' => {
            Kind::Binary
        }
        '\u{2227}'..='\u{222A}' | '\u{228C}'..='\u{228E}' | '\u{2293}'..='\u{22A1}' => Kind::Binary,
        '=' | '<' | '>' | ':' | '∝' | '∣' | '∤' | '∥' | '∦' => Kind::Relation,
        '\u{2190}'..='\u{21FF}'
        | '\u{27F5}'..='\u{27FF}'
        | '\u{2208}'..='\u{220D}'
        | '\u{2234}'..='\u{228B}'
        | '\u{228F}'..='\u{2292}'
        | '\u{22A2}'..='\u{22AF}'
        | '\u{22C8}'..='\u{22CD}'
        | '\u{22D0}'..='\u{22ED}'
        | '\u{2A7D}'..='\u{2ABF}' => Kind::Relation,
        _ => Kind::Plain,
    }
}

/// 该空的地方空出来。上下标里只有大算符旁边留空。
fn spaced(list: &[Atom], cx: Cx) -> Vec<(Kind, String)> {
    let mut kinds: Vec<Kind> = list.iter().map(|a| a.kind).collect();
    let solid = |k: &Kind| !matches!(k, Kind::Blank | Kind::Mark);
    // 前面没有东西可加可减的，是正负号，不是加减号。
    for i in 0..kinds.len() {
        if kinds[i] == Kind::Binary {
            let before = kinds[..i].iter().rev().find(|k| solid(k));
            let after = kinds[i + 1..].iter().find(|k| solid(k));
            let alone = |k: Option<&Kind>, ends: &[Kind]| k.is_none_or(|k| ends.contains(k));
            if alone(
                before,
                &[
                    Kind::Big,
                    Kind::Binary,
                    Kind::Relation,
                    Kind::Open,
                    Kind::Comma,
                ],
            ) || alone(after, &[Kind::Relation, Kind::Close, Kind::Comma])
            {
                kinds[i] = Kind::Plain;
            }
        }
    }
    const THIN: f64 = 0.167;
    let gap = |a: Kind, b: Kind| match (a, b) {
        (Kind::Big, Kind::Plain | Kind::Big) | (Kind::Plain | Kind::Close, Kind::Big) => THIN,
        _ if cx.small => 0.0,
        (Kind::Open, _) | (_, Kind::Close) => 0.0,
        (Kind::Relation, Kind::Relation) => 0.0,
        (Kind::Relation, _) if b != Kind::Comma => 0.278,
        (Kind::Comma, _) => THIN,
        (_, Kind::Relation) => 0.278,
        (Kind::Binary, _) if b != Kind::Comma => 0.222,
        (_, Kind::Binary) => 0.222,
        _ => 0.0,
    };
    let mut out = Vec::new();
    let mut last: Option<Kind> = None;
    let mut wide = false;
    for (a, &k) in list.iter().zip(&kinds) {
        if k == Kind::Blank {
            // 单独一行的公式里，逗号后面的空格宽得多。
            let w = if cx.display && (wide || last == Some(Kind::Comma)) {
                0.92
            } else {
                0.28
            };
            wide = w > 0.5;
            out.push((k, format!(r#"<mspace width="{w}em"/>"#)));
            continue;
        }
        wide = false;
        if k == Kind::Mark {
            out.push((k, String::new()));
            continue;
        }
        let w = last.map_or(0.0, |l| gap(l, k));
        let space = if w > 0.0 {
            format!(r#"<mspace width="{w}em"/>"#)
        } else {
            String::new()
        };
        out.push((k, format!("{space}{}", a.html)));
        last = Some(k);
    }
    out
}

/// 括号：跟着里面的东西长高。
fn op(s: &str) -> String {
    format!(
        r#"<mo stretchy="true" lspace="0" rspace="0">{}</mo>"#,
        escape(s)
    )
}

fn sign(c: char) -> String {
    format!(
        r#"<mo stretchy="false" lspace="0" rspace="0">{}</mo>"#,
        escape(&c.to_string())
    )
}

/// 一行公式从哪儿可以断开：加减号、等号的前面，不在括号里。
fn pieces(e: &El, cx: Cx) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut depth = 0;
    for (k, s) in spaced(&atoms(e, cx), cx) {
        match k {
            Kind::Open => depth += 1,
            Kind::Close => depth -= 1,
            Kind::Relation | Kind::Binary if depth <= 0 && !out[out.len() - 1].is_empty() => {
                out.push(String::new());
            }
            _ => {}
        }
        if let Some(l) = out.last_mut() {
            l.push_str(&s);
        }
    }
    out
}

fn atoms(e: &El, cx: Cx) -> Vec<Atom> {
    let mut out = Vec::new();
    for k in &e.kids {
        match &*k.name {
            "r" => run(k, &mut out),
            "func" => {
                out.push(atom(Kind::Big, part(k, "fName", cx)));
                let first = k.kid("e").and_then(|e| e.kids.first());
                let tight = first.is_some_and(|f| f.is("d"));
                let kind = if tight { Kind::Open } else { Kind::Plain };
                out.push(atom(kind, part(k, "e", cx)));
                // 参数后面的符号照常留空。
                if tight {
                    out.push(atom(Kind::Close, String::new()));
                }
            }
            "nary" => {
                out.push(atom(Kind::Big, nary(k, cx)));
                out.push(atom(Kind::Plain, part(k, "e", cx)));
            }
            "box" | "e" | "oMath" | "ins" | "sdt" | "sdtContent" | "smartTag" => {
                out.extend(atoms(k, cx));
            }
            _ => {
                let s = one(k, cx);
                if !s.is_empty() {
                    out.push(atom(Kind::Plain, s));
                }
            }
        }
    }
    out
}

/// 积分号、求和号，带着上下限。
fn nary(e: &El, cx: Cx) -> String {
    let props = e.kid("naryPr");
    let sign = props.and_then(|f| f.val("chr")).unwrap_or("∫");
    let on = |k: &str| props.and_then(|f| f.on(k)) == Some(true);
    let mo = format!(
        r#"<mo largeop="true" movablelimits="false" lspace="0" rspace="0">{}</mo>"#,
        escape(sign)
    );
    // 跟着字走的都写在右边；单独一行的，没写就是积分号在右边，求和、连乘在上下。
    let under = cx.display
        && match props.and_then(|f| f.val("limLoc")) {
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
    let p = |on: bool, n: &str| {
        let v = if on {
            part(e, n, cx.script())
        } else {
            String::new()
        };
        // 单独一行的，上下限离符号远一点点。
        let room = match (cx.display, n) {
            (false, _) => return v,
            (_, "sub") => "padding:.07em 0 .35em",
            _ => "padding:0 0 .07em",
        };
        v.replacen("<mrow", &format!(r#"<mrow style="{room}""#), 1)
    };
    format!("<{tag}>{mo}{}{}</{tag}>", p(lo, "sub"), p(hi, "sup"))
}

fn one(e: &El, cx: Cx) -> String {
    let small = cx.script();
    let p = |n: &str| part(e, n, cx);
    let s = |n: &str| part(e, n, small);
    let props = e.kids.first().filter(|f| f.name.ends_with("Pr"));
    let prop = |k: &str| props.and_then(|f| f.val(k)).map(str::to_owned);
    let on = |k: &str| props.and_then(|f| f.on(k)) == Some(true);
    match &*e.name {
        "f" => {
            // 单独一行的，分子分母里再有分数也不缩小。
            let inner = if cx.display {
                Cx { deep: true, ..cx }
            } else {
                small
            };
            let q = |n: &str| {
                let v = part(e, n, inner);
                if cx.display {
                    v.replacen("<mrow", r#"<mrow displaystyle="true" scriptlevel="0""#, 1)
                } else {
                    v
                }
            };
            // 里层的分数字不缩小，但是挤得紧一些。
            let tight = if cx.deep {
                r#" displaystyle="false""#
            } else {
                ""
            };
            match prop("type").as_deref() {
                Some("lin") => format!("<mrow>{}{}{}</mrow>", p("num"), sign('/'), p("den")),
                Some("skw") => format!(
                    concat!(
                        r#"<mrow><mpadded voffset=".3em"><mstyle style="font-size:80%">{}</mstyle></mpadded>{}"#,
                        r#"<mpadded voffset="-.2em"><mstyle style="font-size:80%">{}</mstyle></mpadded></mrow>"#
                    ),
                    s("num"),
                    sign('∕'),
                    s("den")
                ),
                Some("noBar") => {
                    format!(
                        r#"<mfrac{tight} linethickness="0">{}{}</mfrac>"#,
                        q("num"),
                        q("den")
                    )
                }
                _ => format!("<mfrac{tight}>{}{}</mfrac>", q("num"), q("den")),
            }
        }
        // 一撇本来就在上面，不用再抬高缩小。
        "sSup"
            if e.kid("sup").is_some_and(|s| {
                let w = s.words();
                !w.is_empty() && w.chars().all(|c| matches!(c, '\'' | '′'))
            }) =>
        {
            format!("<mrow>{}{}</mrow>", p("e"), p("sup"))
        }
        "sSup" => format!("<msup>{}{}</msup>", p("e"), s("sup")),
        "sSub" => format!("<msub>{}{}</msub>", p("e"), s("sub")),
        "sSubSup" => format!("<msubsup>{}{}{}</msubsup>", p("e"), s("sub"), s("sup")),
        "sPre" => format!(
            "<mmultiscripts>{}<mprescripts/>{}{}</mmultiscripts>",
            p("e"),
            s("sub"),
            s("sup")
        ),
        "rad" => {
            // 大公式里的根号，浏览器会留得太高；里面没有高东西的，让根号按小的来。
            let high = tall(e, cx) || e.kid("e").is_some_and(|k| k.find("rad").is_some());
            let (plain, inner) = if cx.display && !high {
                (
                    r#" displaystyle="false""#,
                    p("e").replacen("<mrow", r#"<mrow displaystyle="true""#, 1),
                )
            } else {
                ("", p("e"))
            };
            if on("degHide") || e.kid("deg").is_none_or(|d| d.words().is_empty()) {
                format!("<msqrt{plain}>{inner}</msqrt>")
            } else {
                format!("<mroot{plain}>{inner}{}</mroot>", s("deg"))
            }
        }
        "nary" => format!("<mrow>{}{}</mrow>", nary(e, cx), p("e")),
        "d" => {
            let (a, b) = (
                prop("begChr").unwrap_or_else(|| "(".into()),
                prop("endChr").unwrap_or_else(|| ")".into()),
            );
            let sep = prop("sepChr").unwrap_or_else(|| "|".into());
            let v: Vec<String> = e.all("e").map(|k| row(k, cx)).collect();
            let sep = match sep.chars().next() {
                Some(c) if kind(c) == Kind::Comma => {
                    format!(r#"{}<mspace width=".167em"/>"#, sign(c))
                }
                Some(c) if !tall(e, cx) => sign(c),
                _ => op(&sep),
            };
            // 里面没有比字高的东西，括号就用平常大小的。
            let high = tall(e, cx);
            let side = |c: &str| match c.chars().next() {
                None => String::new(),
                Some(c) if !high => sign(c),
                _ => op(c),
            };
            format!("<mrow>{}{}{}</mrow>", side(&a), v.join(&sep), side(&b))
        }
        "m" => {
            // 每列怎么对齐。
            let mut sides = Vec::new();
            for c in e
                .kid("mPr")
                .and_then(|m| m.kid("mcs"))
                .iter()
                .flat_map(|m| m.all("mc"))
            {
                let c = c.kid("mcPr");
                let n = c.and_then(|c| c.val_num("count")).unwrap_or(1.0) as usize;
                let side = c.and_then(|c| c.val("mcJc")).unwrap_or("center");
                sides.extend(std::iter::repeat_n(side.to_owned(), n.min(64)));
            }
            let rows: Vec<Vec<(String, String)>> = e
                .all("mr")
                .map(|r| {
                    r.all("e")
                        .enumerate()
                        .map(|(i, c)| {
                            let side = sides.get(i).map_or("center", |s| s);
                            (side.to_owned(), inside(c, cx.inline()))
                        })
                        .collect()
                })
                .collect();
            table(&rows, 0.5)
        }
        "eqArr" => {
            let rows: Vec<Vec<(String, String)>> = e
                .all("e")
                .map(|r| {
                    let cut = split(r);
                    let r = cut.as_ref().map_or(r, |c| &c.0);
                    let mut cells = vec![String::new()];
                    for (k, s) in spaced(&atoms(r, cx), cx) {
                        if k == Kind::Mark {
                            cells.push(String::new());
                        } else if let Some(c) = cells.last_mut() {
                            c.push_str(&s);
                        }
                    }
                    // `&` 前面的靠右，后面的靠左，这样一对一对地来；没有 `&` 的居中。
                    let alone = cells.len() == 1;
                    let side = |i: usize| match i % 2 {
                        _ if alone => "center",
                        0 => "right",
                        _ => "left",
                    };
                    let mut cells: Vec<(String, String)> = cells
                        .into_iter()
                        .enumerate()
                        .map(|(i, c)| (side(i).to_owned(), c))
                        .collect();
                    if let Some((_, tag)) = &cut {
                        let tag = format!(r#"<mspace width="2em"/>{}"#, inside(tag, cx));
                        cells.push(("right".into(), tag));
                    }
                    cells
                })
                .collect();
            table(&rows, 0.0)
        }
        "func" => format!("<mrow>{}{}</mrow>", p("fName"), p("e")),
        "acc" => {
            let c = prop("chr").unwrap_or_else(|| "\u{302}".into());
            // 横线画出来的才能跟着下面的字变长。
            if matches!(c.as_str(), "\u{304}" | "\u{305}" | "¯" | "‾") {
                return line(&p("e"), true);
            }
            let many = e.kid("e").is_some_and(|b| b.words().chars().count() > 1);
            // 组合用的附加符号换成能单独显示的。
            let c = match c.as_str() {
                "\u{302}" if many => "^",
                "\u{303}" if many => "~",
                "\u{302}" => "ˆ",
                "\u{303}" => "˜",
                "\u{307}" => "˙",
                "\u{308}" => "¨",
                "\u{30C}" => "ˇ",
                "\u{306}" => "˘",
                "\u{300}" => "`",
                "\u{301}" => "´",
                "\u{20DB}" => "⃛",
                "\u{20D7}" | "\u{20D1}" => "→",
                "\u{20D6}" | "\u{20D0}" => "←",
                "\u{20E1}" => "↔",
                c => c,
            };
            let mark = if many {
                op(c)
            } else if matches!(c, "→" | "←" | "↔") {
                op(c)
                    .replacen("<mo", r#"<mo style="font-size:75%""#, 1)
                    .replacen(r#"stretchy="true""#, r#"stretchy="false""#, 1)
            } else {
                op(c).replacen(r#"stretchy="true""#, r#"stretchy="false""#, 1)
            };
            format!(r#"<mover accent="true">{}{mark}</mover>"#, p("e"))
        }
        "bar" => line(&p("e"), prop("pos").as_deref() == Some("top")),
        "groupChr" => {
            let c = prop("chr").unwrap_or_else(|| "⏟".into());
            if prop("pos").as_deref() == Some("top") {
                format!("<mover>{}{}</mover>", p("e"), op(&c))
            } else {
                format!("<munder>{}{}</munder>", p("e"), op(&c))
            }
        }
        "limLow" => format!("<munder>{}{}</munder>", p("e"), s("lim")),
        "limUpp" => format!("<mover>{}{}</mover>", p("e"), s("lim")),
        "borderBox" => {
            let mut css = String::from("padding:2pt 2pt 1.5pt");
            for (hide, side) in [
                ("hideTop", "top"),
                ("hideBot", "bottom"),
                ("hideLeft", "left"),
                ("hideRight", "right"),
            ] {
                if !on(hide) {
                    css.push_str(&format!(";border-{side}:.6pt solid"));
                }
            }
            let strike = |a: &str| {
                format!(
                    "linear-gradient({a},transparent calc(50% - .4pt),currentcolor calc(50% - .3pt) calc(50% + .3pt),transparent calc(50% + .4pt))"
                )
            };
            let lines: Vec<String> = [
                ("strikeBLTR", "to bottom right"),
                ("strikeTLBR", "to top right"),
                ("strikeH", "to bottom"),
                ("strikeV", "to right"),
            ]
            .iter()
            .filter(|(k, _)| on(k))
            .map(|(_, a)| strike(a))
            .collect();
            if !lines.is_empty() {
                css.push_str(&format!(";background:{}", lines.join(",")));
            }
            format!(r#"<mrow style="{css}">{}</mrow>"#, p("e"))
        }
        // 占位的，写明了不显示才藏起来。
        "phant" if props.and_then(|f| f.on("show")) == Some(false) => {
            format!("<mphantom>{}</mphantom>", p("e"))
        }
        "phant" => p("e"),
        _ => String::new(),
    }
}

fn tall(e: &El, cx: Cx) -> bool {
    e.kids.iter().any(|k| match &*k.name {
        "f" | "m" | "eqArr" | "limLow" | "limUpp" | "groupChr" | "borderBox" => true,
        "nary" => cx.display || tall(k, cx),
        "sup" | "sub" | "sPre" => false,
        _ => tall(k, cx),
    })
}

fn line(inner: &str, top: bool) -> String {
    let side = if top { "top" } else { "bottom" };
    format!(r#"<mrow style="border-{side}:.055em solid;padding-{side}:.1em">{inner}</mrow>"#)
}

fn table(rows: &[Vec<(String, String)>], gap: f64) -> String {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let mut s = String::from("<mtable>");
    for (y, r) in rows.iter().enumerate() {
        s.push_str("<mtr>");
        for (i, (side, c)) in r.iter().enumerate() {
            let pad = |on: bool, v: f64| if on { v } else { 0.0 };
            // 一行里只有一格的，横跨所有列。
            let span = if r.len() == 1 && columns > 1 {
                format!(r#" columnspan="{columns}""#)
            } else {
                String::new()
            };
            s.push_str(&format!(
                r#"<mtd{span} style="text-align:{side};text-align:-webkit-{side};padding:{}em {}em {}em {}em">{c}</mtd>"#,
                pad(y > 0, 0.16),
                pad(i + 1 < columns && r.len() > 1, gap),
                pad(y + 1 < rows.len(), 0.16),
                pad(i > 0, gap),
            ));
        }
        s.push_str("</mtr>");
    }
    s.push_str("</mtable>");
    s
}

/// 花体、双线体这些，在统一码里有自己的位置。
fn styled(c: char, script: &str, bold: bool, italic: bool) -> char {
    let (upper, lower, digit) = match (script, bold, italic) {
        ("double-struck", ..) => (0x1D538, 0x1D552, 0x1D7D8),
        ("script", false, _) => (0x1D49C, 0x1D4B6, 0),
        ("script", ..) => (0x1D4D0, 0x1D4EA, 0x1D7CE),
        ("fraktur", false, _) => (0x1D504, 0x1D51E, 0),
        ("fraktur", ..) => (0x1D56C, 0x1D586, 0x1D7CE),
        ("sans-serif", false, false) => (0x1D5A0, 0x1D5BA, 0x1D7E2),
        ("sans-serif", true, false) => (0x1D5D4, 0x1D5EE, 0x1D7EC),
        ("sans-serif", false, true) => (0x1D608, 0x1D622, 0x1D7E2),
        ("sans-serif", ..) => (0x1D63C, 0x1D656, 0x1D7EC),
        ("monospace", ..) => (0x1D670, 0x1D68A, 0x1D7F6),
        (_, true, false) => (0x1D400, 0x1D41A, 0x1D7CE),
        (_, true, true) => (0x1D468, 0x1D482, 0x1D7CE),
        _ => return c,
    };
    // 早先就有的那些字，不在成片的位置里。
    let odd = match (upper, c) {
        (0x1D538, 'C') => 'ℂ',
        (0x1D538, 'H') => 'ℍ',
        (0x1D538, 'N') => 'ℕ',
        (0x1D538, 'P') => 'ℙ',
        (0x1D538, 'Q') => 'ℚ',
        (0x1D538, 'R') => 'ℝ',
        (0x1D538, 'Z') => 'ℤ',
        (0x1D49C, 'B') => 'ℬ',
        (0x1D49C, 'E') => 'ℰ',
        (0x1D49C, 'F') => 'ℱ',
        (0x1D49C, 'H') => 'ℋ',
        (0x1D49C, 'I') => 'ℐ',
        (0x1D49C, 'L') => 'ℒ',
        (0x1D49C, 'M') => 'ℳ',
        (0x1D49C, 'R') => 'ℛ',
        (0x1D49C, 'e') => 'ℯ',
        (0x1D49C, 'g') => 'ℊ',
        (0x1D49C, 'o') => 'ℴ',
        (0x1D504, 'C') => 'ℭ',
        (0x1D504, 'H') => 'ℌ',
        (0x1D504, 'I') => 'ℑ',
        (0x1D504, 'R') => 'ℜ',
        (0x1D504, 'Z') => 'ℨ',
        _ => c,
    };
    if odd != c {
        return odd;
    }
    let greek = match (bold, italic) {
        (true, false) => 0x1D6A8,
        (true, true) => 0x1D71C,
        _ => 0,
    };
    let n = c as u32;
    let to = match c {
        'A'..='Z' => upper + n - 'A' as u32,
        'a'..='z' => lower + n - 'a' as u32,
        '0'..='9' if digit > 0 => digit + n - '0' as u32,
        'Α'..='Ω' if greek > 0 => greek + n - 'Α' as u32,
        'α'..='ω' if greek > 0 => greek + 26 + n - 'α' as u32,
        _ => return c,
    };
    char::from_u32(to).unwrap_or(c)
}

fn run(e: &El, out: &mut Vec<Atom>) {
    let mut props = None;
    let mut look = None;
    for p in e.all("rPr") {
        // 公式自己的属性和文字的属性重名，看里面写了什么。
        if ["sty", "scr", "nor", "lit", "brk", "aln"]
            .iter()
            .any(|k| p.kid(k).is_some())
        {
            props = Some(p);
        } else {
            look = Some(p);
        }
    }
    let sty = props.and_then(|p| p.val("sty")).unwrap_or("i");
    let script = props.and_then(|p| p.val("scr")).unwrap_or("roman");
    let bold = matches!(sty, "b" | "bi");
    let italic = matches!(sty, "i" | "bi") && matches!(script, "roman" | "sans-serif");
    let changed = bold || script != "roman";
    let mut style = String::new();
    if let Some(c) = look
        .and_then(|l| l.val("color"))
        .filter(|c| c.len() == 6 && c.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        style = format!(r##" style="color:#{c}""##);
    }
    let text: String = e.all("t").map(|t| t.text.as_str()).collect();
    if props.is_some_and(|p| p.on("nor") == Some(true)) {
        // 普通文字的空格，放在公式里会被折掉。
        let text = escape(&text).replace(' ', "\u{a0}");
        out.push(atom(Kind::Plain, format!("<mtext{style}>{text}</mtext>")));
        return;
    }
    let colour = |s: String, tag: &str| {
        if style.is_empty() {
            s
        } else {
            s.replacen(tag, &format!("{tag}{style}"), 1)
        }
    };
    let all: Vec<char> = text.chars().collect();
    let mut i = 0;
    while let Some(&c) = all.get(i) {
        let mut end = i + 1;
        let next = all.get(i + 1).copied();
        if c.is_ascii_digit() || (c == '.' && next.is_some_and(|n| n.is_ascii_digit())) {
            // 数字连成一个，1,000 里的逗号也算在内。
            while all.get(end).is_some_and(|d| {
                d.is_ascii_digit()
                    || (matches!(d, '.' | ',')
                        && all.get(end + 1).is_some_and(char::is_ascii_digit))
            }) {
                end += 1;
            }
            let s: String = all[i..end]
                .iter()
                .map(|c| {
                    if changed {
                        styled(*c, script, bold, false)
                    } else {
                        *c
                    }
                })
                .collect();
            out.push(atom(
                Kind::Plain,
                colour(format!("<mn>{}</mn>", escape(&s)), "<mn"),
            ));
        } else if c.is_alphabetic() || matches!(c, '∞' | '∂' | '∅' | '∇') {
            let s = if changed {
                format!(
                    r#"<mi mathvariant="normal">{}</mi>"#,
                    escape(&styled(c, script, bold, italic).to_string())
                )
            } else if sty == "p" {
                while all.get(end).is_some_and(|c| c.is_alphabetic()) {
                    end += 1;
                }
                let s: String = all[i..end].iter().collect();
                format!(r#"<mi mathvariant="normal">{}</mi>"#, escape(&s))
            } else {
                format!("<mi>{}</mi>", escape(&c.to_string()))
            };
            out.push(atom(Kind::Plain, colour(s, "<mi")));
        } else if c == '&' {
            out.push(atom(Kind::Mark, String::new()));
        } else if c.is_whitespace() {
            out.push(atom(Kind::Blank, String::new()));
        } else if c == '\'' || c == '′' {
            // 一撇：连着的几撇合成一个。
            while all.get(end).is_some_and(|d| *d == c) {
                end += 1;
            }
            let s = match end - i {
                1 => "′",
                2 => "″",
                _ => "‴",
            };
            out.push(atom(Kind::Plain, colour(sign('′').replace('′', s), "<mo")));
        } else if !matches!(c, '\u{200b}' | '\u{2061}'..='\u{2064}') {
            let c = if c == '-' { '−' } else { c };
            out.push(atom(kind(c), colour(sign(c), "<mo")));
        }
        i = end;
    }
}

#[cfg(test)]
mod tests {
    fn html(s: &str) -> String {
        super::to_html(&super::super::xml::parse(s).unwrap())
    }

    #[test]
    fn fraction_in_a_root() {
        let s = html(
            "<oMath><rad><radPr><degHide/></radPr><deg/><e><f><num><r><t>x-12</t></r></num><den><r><t>2</t></r></den></f></e></rad></oMath>",
        );
        assert!(s.contains("<msqrt>") && s.contains("<mfrac>"), "{s}");
        assert!(s.contains("−") && s.contains("<mn>12</mn>"), "{s}");
        // 跟着字走的分数是小字，加减号两边不留空。
        assert!(!s.contains("mspace"), "{s}");
    }

    #[test]
    fn signs_and_spaces() {
        let s = html("<oMathPara><oMath><r><t>y=-x+1</t></r></oMath></oMathPara>");
        // 负号不留空，加号留。
        assert_eq!(s.matches("0.278em").count(), 2, "{s}");
        assert_eq!(s.matches("0.222em").count(), 2, "{s}");
    }

    #[test]
    fn aligned_rows() {
        let s = html(
            "<oMath><eqArr><e><r><t>x&amp;=1</t></r></e><e><r><t>2y&amp;=3</t></r></e></eqArr></oMath>",
        );
        assert_eq!(s.matches("<mtd").count(), 4, "{s}");
        assert!(!s.contains("&amp;"), "{s}");
    }

    #[test]
    fn lines_broken_by_hand() {
        let s = html(
            "<oMathPara><oMath><r><t>a=b</t></r><r><rPr><brk alnAt=\"1\"/></rPr><t>=c</t></r><r><br/></r></oMath></oMathPara>",
        );
        assert_eq!(s.matches("<mtr>").count(), 2, "{s}");
        // 第二行的等号和第一行的对齐。
        assert!(s.contains("<mphantom><mrow><mi>a</mi>"), "{s}");
        let s = html("<oMath><r><t>a</t></r><r><br/></r><r><t>b</t></r></oMath>");
        assert_eq!(s.matches("<br>").count(), 1, "{s}");
    }

    #[test]
    fn numbered_equations() {
        let s = html(
            "<oMathPara><oMath><eqArr><e><r><t>E=m#</t></r><d><e><r><t>1</t></r></e></d></e></eqArr></oMath></oMathPara>",
        );
        assert!(s.contains("class=\"tn\"") && !s.contains('#'), "{s}");
        // 不是编号的井号照写。
        let s = html("<oMathPara><oMath><r><t>#A=5</t></r></oMath></oMathPara>");
        assert!(s.contains('#') && !s.contains("tg"), "{s}");
    }

    #[test]
    fn letters() {
        assert_eq!(super::styled('R', "double-struck", false, false), 'ℝ');
        assert_eq!(super::styled('A', "script", false, false), '𝒜');
        assert_eq!(super::styled('x', "roman", true, true), '𝒙');
        assert_eq!(super::styled('α', "roman", true, false), '𝛂');
    }
}
