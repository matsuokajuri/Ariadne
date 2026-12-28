//! 图形、文本框、图片、组合、表格：幻灯片、Word 里的图形和 SmartArt 用的是同一套。

use std::fmt::Write;

use super::bend::{self, Flow, Guides, Row, Solid, Span};
use super::depth::Depth;
use super::draw::{self, Color, EMU, Fill, Kit, Line, Look, Place, Shadow, r2};
use super::geometry;
use super::link;
use super::numbers::slide_count;
use super::xml::{El, Rels, escape, number};

/// 文字的样式来源，越靠前越优先；每个都是装着 `lvl1pPr`… 的元素。
#[derive(Clone, Default)]
pub struct Levels(pub Vec<El>);

/// 形状里的文字从哪儿来、怎么写。
#[derive(Clone, Default)]
pub struct TextSetup {
    pub levels: Levels,
    /// 文本框属性，越靠前越优先。
    pub body: Vec<El>,
    /// 样式里给文字定的颜色和字体。
    pub color: Option<Color>,
    pub major: bool,
    pub bold: bool,
    pub italic: bool,
    pub page: Option<u32>,
}

/// 一层层找属性。
struct Chain<'a>(Vec<&'a El>);

impl<'a> Chain<'a> {
    fn at(&self, n: &str) -> Option<&'a str> {
        self.0.iter().find_map(|e| e.at(n))
    }
    fn num(&self, n: &str) -> Option<f64> {
        super::xml::number(self.at(n)?)
    }
    fn on(&self, n: &str) -> bool {
        self.at(n).is_some_and(super::xml::truth)
    }
    fn kid(&self, n: &str) -> Option<&'a El> {
        self.0.iter().find_map(|e| e.kid(n))
    }
}

/// 找字体：`+mj-lt` 这类是主题里的。
fn face<'a>(name: &'a str, look: &'a Look<'_>, lang: &str, east: bool) -> &'a str {
    let theme = match name.get(..3) {
        Some("+mj") => &look.theme.major,
        Some("+mn") => &look.theme.minor,
        _ => return name,
    };
    if east {
        theme.eastern(lang)
    } else {
        &theme.latin
    }
}

/// 西文和东亚文字各用什么字体。
fn faces<'a>(c: &Chain<'a>, setup: &TextSetup, look: &'a Look<'_>) -> (&'a str, &'a str) {
    let lang = c.at("lang").unwrap_or("");
    let lang = if lang.starts_with("en") {
        c.at("altLang").unwrap_or(lang)
    } else {
        lang
    };
    let theme = if setup.major {
        ("+mj-lt", "+mj-ea")
    } else {
        ("+mn-lt", "+mn-ea")
    };
    let name = |k: &str, d| {
        c.kid(k)
            .and_then(|f| f.at("typeface"))
            .filter(|f| !f.is_empty())
            .unwrap_or(d)
    };
    (
        face(name("latin", theme.0), look, lang, false),
        face(name("ea", theme.1), look, lang, true),
    )
}

/// 一段连续文字的样式（不含大小写和颜色的来源说明）。
fn run_css(
    c: &Chain<'_>,
    east: bool,
    setup: &TextSetup,
    look: &Look<'_>,
    kit: &mut Kit,
    scale: f64,
    link: bool,
) -> (String, f64) {
    let (latin, ea) = faces(c, setup, look);
    let family = if east {
        draw::family(&[ea, latin])
    } else {
        draw::family(&[latin, ea])
    };
    let vars = kit.line_vars(latin, ea, east);
    let mut size = c.num("sz").unwrap_or(1800.0) / 100.0 * scale;
    let full = size;
    let mut css = String::new();
    let up = c.num("baseline").unwrap_or(0.0) / 100_000.0;
    if up != 0.0 {
        size *= 0.66;
        let _ = write!(css, "vertical-align:{}pt;", r2(full * up));
    }
    let _ = write!(css, "font-family:{family};font-size:{}pt;{vars}", r2(size));
    if c.at("b").map_or(setup.bold, super::xml::truth) {
        css.push_str("font-weight:700;");
    }
    if c.at("i").map_or(setup.italic, super::xml::truth) {
        css.push_str("font-style:italic;");
    }
    let fill = c.0.iter().find_map(|e| look.fill(e, kit));
    let color = match &fill {
        Some(Fill::Solid(c)) => Some(*c),
        Some(Fill::Gradient { stops, .. }) => Some(stops[stops.len() / 2].1),
        Some(Fill::Pattern { fore, .. }) => Some(*fore),
        Some(Fill::None) => Some(Color {
            a: 0.0,
            ..Color::BLACK
        }),
        _ => setup.color,
    };
    // 链接一律用主题里链接的颜色，除非写明了照文字自己的。
    let own = c.kid("hlinkClick").and_then(|h| h.kid("extLst"));
    let own = own.is_some_and(|l| {
        l.all("ext")
            .filter_map(|e| e.kid("hlinkClr"))
            .any(|c| c.at("val") == Some("tx"))
    });
    let color = if link && !own {
        look.scheme("hlink").or(color)
    } else {
        color
    };
    let color = color.or_else(|| look.scheme("tx1")).unwrap_or(Color::BLACK);
    let _ = write!(css, "color:{};", color.css());
    let art = fill.as_ref().filter(|_| !link || own).and_then(draw::ink);
    if let Some(s) = &art {
        css.push_str(s);
    }
    let shades = shades(c, look);
    if !shades.is_empty() {
        // 渐变、图案是垫在底下透出来的，影子会盖在它上面；这时影子另写一份，画在下面一层。
        let to = if art.is_some() { "--sh" } else { "text-shadow" };
        let _ = write!(css, "{to}:{};", shades.join(","));
    }
    let mut deco = Vec::new();
    let u = c.at("u").unwrap_or(if link { "sng" } else { "none" });
    if u != "none" {
        deco.push("underline");
        let style = match u {
            "dbl" => "double",
            _ if u.starts_with("wavy") => "wavy",
            _ if u.starts_with("dotted") => "dotted",
            _ if u.contains("ash") || u.starts_with("dot") => "dashed",
            _ => "",
        };
        if !style.is_empty() {
            let _ = write!(css, "text-decoration-style:{style};");
        }
        if let Some(Fill::Solid(c)) = c.kid("uFill").and_then(|f| look.fill(f, kit)) {
            let _ = write!(css, "text-decoration-color:{};", c.css());
        }
    }
    if c.at("strike").is_some_and(|s| s != "noStrike") {
        deco.push("line-through");
    }
    if !deco.is_empty() {
        let _ = write!(css, "text-decoration-line:{};", deco.join(" "));
    }
    if let Some(s) = c.num("spc").filter(|s| *s != 0.0) {
        let _ = write!(css, "letter-spacing:{}pt;", r2(s / 100.0 * scale));
    }
    match c.at("cap") {
        Some("all") => css.push_str("text-transform:uppercase;"),
        Some("small") => css.push_str("font-variant-caps:small-caps;"),
        _ => {}
    }
    if let Some(h) = c.kid("highlight").and_then(|h| look.color_in(h)) {
        let _ = write!(css, "background:{};", h.css());
    }
    let ln = c
        .kid("ln")
        .and_then(|l| look.line(Some((l, look)), None, kit));
    if let Some(l) = ln {
        let _ = write!(
            css,
            "-webkit-text-stroke:{}pt {};",
            r2(l.width),
            l.color.css()
        );
    }
    (css, full)
}

/// 字的发光和影子，写成 `text-shadow` 的几项。
fn shades(c: &Chain<'_>, look: &Look<'_>) -> Vec<String> {
    let Some(all) = c.kid("effectLst") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Some(s) = all.kid("outerShdw").or_else(|| all.kid("prstShdw"))
        && let Some(c) = look.color_in(s)
    {
        let d = s.num("dist").unwrap_or(0.0) / EMU;
        let a = (s.num("dir").unwrap_or(0.0) / 60000.0).to_radians();
        out.push(format!(
            "{}pt {}pt {}pt {}",
            r2(d * a.cos()),
            r2(d * a.sin()),
            r2(s.num("blurRad").unwrap_or(0.0) / EMU),
            c.css()
        ));
    }
    if let Some(g) = all.kid("glow")
        && let Some(c) = look.color_in(g)
    {
        let r = g.num("rad").unwrap_or(0.0) / EMU;
        // 一层太淡，叠几层才像。
        for k in [0.4, 0.8, 1.0] {
            out.push(format!("0 0 {}pt {}", r2(r * k), c.css()));
        }
    }
    out
}

/// 字的倒影：开头多浓、到哪儿淡完、离开多远。
fn mirrored(c: &Chain<'_>) -> Option<String> {
    let r = c.kid("effectLst")?.kid("reflection")?;
    let part = |n: &str, d: f64| r.num(n).map_or(d, |v| v / 100_000.0);
    Some(format!(
        "{} {} {} {} {}",
        r2(part("stA", 1.0)),
        r2(part("stPos", 0.0) * 100.0),
        r2(part("endA", 0.0)),
        r2(part("endPos", 1.0) * 100.0),
        r2(r.num("dist").unwrap_or(0.0) / EMU)
    ))
}

/// 一段字要另外画一份的（垫在下面的影子、倒影），在标签上记下来。
fn marks(css: &str, c: &Chain<'_>) -> String {
    let sh = if css.contains("--sh:") { " sh" } else { "" };
    match mirrored(c) {
        Some(m) => format!(r#"{sh} rf" data-rf="{m}"#),
        None => sh.to_owned(),
    }
}

/// 倒影、垫在渐变下面的影子：把这一段再放一份，只露出要的那几个字。读屏和查找只认原来的那份。
fn echoes(inner: &str, size: f64) -> String {
    let mut out = String::new();
    let copy = |kind: &str, css: &str| {
        format!(r#"<span class="echo {kind}" aria-hidden="true"{css}>{inner}</span>"#)
    };
    if inner.contains(r#" sh""#) || inner.contains(r#" sh rf""#) {
        out.push_str(&copy("under", ""));
    }
    let data = inner
        .split_once("data-rf=\"")
        .and_then(|(_, r)| r.split_once('"'));
    if let Some((d, _)) = data
        && let [a, from, b, to, gap] = d.split(' ').collect::<Vec<_>>()[..]
    {
        // 倒过来以后，原来的下沿在上面；行里字的下面还空着一点，往上收。
        out.push_str(&copy(
            "back",
            &format!(
                r#" style="margin-top:{}pt;{}""#,
                r2(number(gap).unwrap_or(0.0) - size * 0.08),
                draw::fade([a, from, b, to].map(|v| number(v).unwrap_or(0.0)))
            ),
        ));
    }
    out
}

/// 装不下时缩小了多少：字缩到几成、行距收几成。
fn fitted(setup: &TextSetup) -> (f64, f64) {
    let fit = setup.body.iter().find_map(|b| {
        b.kid("normAutofit")
            .or(b.kid("noAutofit"))
            .or(b.kid("spAutoFit"))
    });
    let pick = |n: &str| fit.and_then(|f| f.num(n)).map(|v| v / 100_000.0);
    (
        pick("fontScale").unwrap_or(1.0),
        pick("lnSpcReduction").unwrap_or(0.0),
    )
}

/// 文本框里的段落。
pub fn paragraphs(tx: &El, setup: &TextSetup, look: &Look<'_>, kit: &mut Kit) -> String {
    let (scale, tighter) = fitted(setup);
    let own = tx.kid("lstStyle").cloned();
    let sources: Vec<&El> = own.iter().chain(&setup.levels.0).collect();
    let mut out = String::new();
    let mut counts = [0i64; 9];
    let mut kinds: [String; 9] = Default::default();
    let mut gap = 0.0;
    for (i, p) in tx.all("p").enumerate() {
        let direct = p.kid("pPr");
        let level = direct
            .and_then(|d| d.num("lvl"))
            .unwrap_or(0.0)
            .clamp(0.0, 8.0) as usize;
        let key = format!("lvl{}pPr", level + 1);
        let props = Chain(
            direct
                .into_iter()
                .chain(sources.iter().filter_map(|s| s.kid(&key)))
                .chain(sources.iter().filter_map(|s| s.kid("defPPr")))
                .collect(),
        );
        let base: Vec<&El> = props.0.iter().filter_map(|e| e.kid("defRPr")).collect();
        let chain = |r: Option<&'_ El>| -> Vec<El> {
            r.into_iter().chain(base.iter().copied()).cloned().collect()
        };
        let first = p
            .kids
            .iter()
            .find(|k| k.is("r") || k.is("fld"))
            .and_then(|r| r.kid("rPr"))
            .or(p.kid("endParaRPr"));
        let lead = chain(first);
        let lead = Chain(lead.iter().collect());
        let size = lead.num("sz").unwrap_or(1800.0) / 100.0 * scale;
        let empty = !p
            .kids
            .iter()
            .any(|k| k.is("r") || k.is("fld") || k.is("br") || k.is("m") || k.is("oMath"));

        let mut css = String::new();
        let space = |n: &str| {
            let e = props.kid(n);
            e.and_then(|s| s.kid("spcPts")?.num("val"))
                .map(|v| v / 100.0 * scale)
                .unwrap_or_else(|| {
                    let pct = e
                        .and_then(|s| s.kid("spcPct"))
                        .and_then(|s| percent(s.at("val")?))
                        .unwrap_or(0.0);
                    size * 1.2 * pct
                })
        };
        // 文本框里第一段的段前距不算。
        let before = if i == 0 { 0.0 } else { space("spcBef") + gap };
        gap = space("spcAft");
        if before > 0.0 {
            let _ = write!(css, "margin-top:{}pt;", r2(before));
        }
        let line = match props.kid("lnSpc") {
            Some(l) if l.kid("spcPts").is_some() => {
                format!(
                    "x{}",
                    r2(l.kid("spcPts").and_then(|s| s.num("val")).unwrap_or(1200.0) / 100.0)
                )
            }
            l => {
                let pct = l
                    .and_then(|l| percent(l.kid("spcPct")?.at("val")?))
                    .unwrap_or(1.0);
                format!("m{}", r2((pct - tighter).max(0.5)))
            }
        };
        let (left, indent) = (
            props.num("marL").unwrap_or(0.0) / EMU,
            props.num("indent").unwrap_or(0.0) / EMU,
        );
        // 从右往左写的，缩进、符号都在右边。
        let rtl = props.on("rtl");
        let (near, far) = if rtl {
            ("right", "left")
        } else {
            ("left", "right")
        };
        if left != 0.0 {
            let _ = write!(css, "padding-{near}:{}pt;", r2(left));
        }
        if let Some(r) = props.num("marR").filter(|r| *r != 0.0) {
            let _ = write!(css, "padding-{far}:{}pt;", r2(r / EMU));
        }
        if indent != 0.0 {
            let _ = write!(css, "text-indent:{}pt;", r2(indent));
        }
        let align = props.at("algn").unwrap_or("l");
        css.push_str(match align {
            "ctr" => "text-align:center;",
            "r" => "text-align:right;",
            "just" | "justLow" | "thaiDist" => "text-align:justify;",
            "dist" => "text-align:justify;text-align-last:justify;",
            _ if rtl => "text-align:left;",
            _ => "",
        });
        if rtl {
            css.push_str("direction:rtl;");
        }
        let mut html = String::new();
        // 项目符号。
        let bullet = props.0.iter().find_map(|e| {
            e.kids
                .iter()
                .find(|k| matches!(&*k.name, "buNone" | "buChar" | "buAutoNum" | "buBlip"))
        });
        for c in &mut counts[level + 1..] {
            *c = 0;
        }
        if let Some(b) = bullet.filter(|b| !b.is("buNone") && !empty) {
            let k = props
                .kid("buSzPct")
                .and_then(|s| percent(s.at("val")?))
                .unwrap_or(1.0);
            let bsize = props
                .kid("buSzPts")
                .and_then(|s| s.num("val"))
                .map_or(size * k, |v| v / 100.0 * scale);
            let color = props.kid("buClr").and_then(|c| look.color_in(c));
            let mut bcss = run_css(&lead, false, setup, look, kit, scale, false).0;
            let _ = write!(bcss, "font-size:{}pt;text-decoration:none;", r2(bsize));
            if let Some(c) = color {
                let _ = write!(bcss, "color:{};", c.css());
            }
            let mark = match &*b.name {
                "buAutoNum" => {
                    let kind = b.at("type").unwrap_or("arabicPeriod");
                    let start = b.num("startAt").unwrap_or(1.0) as i64;
                    // 别的格式里，前后两个编号一样的列表各数各的。
                    let anew = direct
                        .and_then(|d| d.kid("buAutoNum")?.flag("anew"))
                        .unwrap_or(false);
                    if counts[level] == 0 || kinds[level] != kind || anew {
                        counts[level] = start - 1;
                        kind.clone_into(&mut kinds[level]);
                    }
                    counts[level] += 1;
                    escape(&slide_count(counts[level], kind))
                }
                "buBlip" => b
                    .kid("blip")
                    .and_then(|x| kit.blip(x, look))
                    .map_or_else(String::new, |i| {
                        format!(r#"<img data-p="{i}" style="height:{}pt">"#, r2(bsize * 0.8))
                    }),
                _ => {
                    let font = props.kid("buFont").and_then(|f| f.at("typeface"));
                    if let Some(f) = font {
                        let _ = write!(
                            bcss,
                            "font-family:{};",
                            draw::family(&[face(f, look, "", false)])
                        );
                    }
                    // 写了好几个字的，PowerPoint 只认第一个。
                    let mark = b.at("char").and_then(|c| c.chars().next());
                    escape(&draw::dingbats(
                        font.unwrap_or(""),
                        &mark.unwrap_or('•').to_string(),
                    ))
                }
            };
            if !b.is("buAutoNum") {
                counts[level] = 0;
            }
            let class = kit.class(&bcss);
            // 悬挂缩进的宽度留给符号，写不下就往后顶。
            let room = if indent < 0.0 { -indent } else { bsize * 0.9 };
            let _ = write!(
                html,
                r#"<span class="mk" style="min-width:{}pt"><span class="t {class}">{mark}</span></span>"#,
                r2(room)
            );
        } else if !empty {
            counts[level] = 0;
        }
        for r in &p.kids {
            match &*r.name {
                "r" | "fld" => {
                    let from = html.len();
                    let c = chain(r.kid("rPr"));
                    let c = Chain(c.iter().collect());
                    let link = r
                        .down("rPr/hlinkClick")
                        .is_some_and(|h| h.at("r:id").is_some_and(|i| !i.is_empty()));
                    let mut text = r.kid("t").map(|t| t.text.clone()).unwrap_or_default();
                    if r.at("type") == Some("slidenum")
                        && let Some(n) = setup.page
                    {
                        text = n.to_string();
                    }
                    let hint = c
                        .at("lang")
                        .is_some_and(|l| l.starts_with("zh") || l.starts_with("ja"));
                    // 日文字体里反斜杠的位置画的是“¥”，钱数都这么写。
                    let yen =
                        c.at("lang").is_some_and(|l| l.starts_with("ja")) && text.contains('\\');
                    let text = if yen {
                        text.replace('\\', "\u{a5}")
                    } else {
                        text
                    };
                    let hint = hint && text.chars().any(|c| draw::eastern(c) == Some(true));
                    let sign = c.kid("sym").and_then(|s| s.at("typeface"));
                    for (signs, part) in split_signs(&text) {
                        // 插入的符号，字体写在 `sym` 里。
                        let own = sign.filter(|_| signs).and_then(|f| {
                            super::xml::parse(&format!(
                                "<rPr><latin typeface=\"{0}\"/><ea typeface=\"{0}\"/></rPr>",
                                escape(f)
                            ))
                        });
                        let part = &*draw::dingbats(sign.filter(|_| signs).unwrap_or(""), part);
                        let c = Chain(own.iter().chain(c.0.iter().copied()).collect());
                        for (east, s) in draw::split_scripts(part, hint) {
                            let css = run_css(&c, east, setup, look, kit, scale, link).0;
                            let class = kit.class(&css) + &marks(&css, &c);
                            let _ = write!(html, r#"<span class="t {class}">{}</span>"#, tabs(&s));
                        }
                    }
                    let to = r
                        .down("rPr/hlinkClick")
                        .and_then(|h| link::click(h, look.rels));
                    if let Some(to) = to {
                        let tied = link::tie(&html[from..], &to);
                        html.truncate(from);
                        html.push_str(&tied);
                    }
                }
                "br" => {
                    let c = chain(r.kid("rPr"));
                    let css = run_css(
                        &Chain(c.iter().collect()),
                        false,
                        setup,
                        look,
                        kit,
                        scale,
                        false,
                    )
                    .0;
                    let class = kit.class(&css);
                    let _ = write!(html, r#"<span class="t {class}">&#8203;<br></span>"#);
                }
                "m" | "oMathPara" | "oMath" => {
                    let css = run_css(&lead, false, setup, look, kit, scale, false).0;
                    let class = kit.class(&css);
                    let _ = write!(
                        html,
                        r#"<span class="t {class}">{}</span>"#,
                        super::math::to_html(r)
                    );
                }
                _ => {}
            }
        }
        if empty
            || p.kids
                .iter()
                .rfind(|k| !k.is("endParaRPr"))
                .is_some_and(|k| k.is("br"))
        {
            let c = chain(p.kid("endParaRPr"));
            let css = run_css(
                &Chain(c.iter().collect()),
                false,
                setup,
                look,
                kit,
                scale,
                false,
            )
            .0;
            let class = kit.class(&css);
            let _ = write!(html, r#"<span class="t {class}">&#8203;</span>"#);
        }
        let stops: Vec<String> = props
            .kid("tabLst")
            .iter()
            .flat_map(|t| t.all("tab"))
            .map(|t| {
                format!(
                    "[{},\"{}\",\"\"]",
                    r2(t.num("pos").unwrap_or(0.0) / EMU),
                    t.at("algn").unwrap_or("l")
                )
            })
            .collect();
        let default = props.num("defTabSz").unwrap_or(914_400.0) / EMU;
        let class = kit.class(&css);
        let _ = write!(out, r#"<p class="{class}" data-l="{line}""#);
        // 不换行的框按这个往外长。
        match align {
            "ctr" => out.push_str(r#" data-a="center""#),
            "r" => out.push_str(r#" data-a="flex-end""#),
            _ => {}
        }
        if html.contains("class=\"tab\"") {
            let _ = write!(
                out,
                r#" data-t='[{}]' data-d="{}""#,
                stops.join(","),
                r2(default)
            );
        }
        let _ = write!(out, ">{html}{}</p>", echoes(&html, size));
    }
    out
}

/// 百分数有两种写法：`90000` 和 `90%`。
pub fn percent(v: &str) -> Option<f64> {
    match v.strip_suffix('%') {
        Some(p) => super::xml::number(p).map(|p| p / 100.0),
        None => super::xml::number(v).map(|v| v / 100_000.0),
    }
}

/// 制表符换成标签，由网页里的脚本算宽度。
pub fn tabs(s: &str) -> String {
    escape(s)
        .replace('\t', r#"<span class="tab"></span>"#)
        .replace(['\u{b}', '\n'], "<br>")
}

/// 把符号字体的字符（私用区 F000～F0FF）和别的字分开。
fn split_signs(s: &str) -> Vec<(bool, &str)> {
    let sign = |c: char| ('\u{f000}'..='\u{f0ff}').contains(&c);
    let mut out = Vec::new();
    let mut from = 0;
    let mut last = None;
    for (i, c) in s.char_indices() {
        if last.is_some_and(|l| l != sign(c)) {
            out.push((!sign(c), &s[from..i]));
            from = i;
        }
        last = Some(sign(c));
    }
    if let Some(l) = last {
        out.push((l, &s[from..]));
    }
    out
}

/// 文本框：放在 `w` × `h` 的形状里，四边再让出 `room`。形状转了 `turned` 度；`flipped` 是上下翻过。
pub fn text_box(
    inner: &str,
    w: f64,
    h: f64,
    room: [f64; 4],
    body: &[El],
    (turned, flipped): (f64, bool),
    columns: bool,
) -> String {
    let c = Chain(body.iter().collect());
    // 不跟着形状转的：正着写。
    let upright = c.on("upright");
    let flipped = flipped && !upright;
    let inset = |n: &str, d: f64| c.num(n).map_or(d, |v| v / EMU);
    let mut pad = [
        inset("lIns", 7.2),
        inset("tIns", 3.6),
        inset("rIns", 7.2),
        inset("bIns", 3.6),
    ];
    if flipped {
        pad.rotate_left(2);
    }
    let (mut l, mut t) = (room[0] + pad[0], room[1] + pad[1]);
    let (r, b) = (room[2] + pad[2], room[3] + pad[3]);
    let (mut bw, mut bh) = ((w - l - r).max(1.0), (h - t - b).max(1.0));
    if upright && (turned.rem_euclid(180.0) - 90.0).abs() < 45.0 {
        // 形状横过来了，框的宽和高跟着换。
        (l, t) = (l + (bw - bh) / 2.0, t + (bh - bw) / 2.0);
        std::mem::swap(&mut bw, &mut bh);
    }
    let mut css = format!(
        "left:{}pt;top:{}pt;width:{}pt;height:{}pt;",
        r2(l),
        r2(t),
        r2(bw),
        r2(bh)
    );
    css.push_str(match c.at("anchor").unwrap_or("t") {
        "ctr" => "justify-content:center;",
        "b" => "justify-content:flex-end;",
        _ => "",
    });
    match c.at("vert").unwrap_or("horz") {
        "vert" => css.push_str("writing-mode:vertical-rl;text-orientation:sideways;"),
        "eaVert" => css.push_str("writing-mode:vertical-rl;"),
        // 蒙古文一列列从左往右排，堆起来的字也是；`Rtl` 才从右往左。
        "mongolianVert" => css.push_str("writing-mode:vertical-lr;"),
        "vert270" => css.push_str("writing-mode:sideways-lr;"),
        "wordArtVert" => {
            css.push_str("writing-mode:vertical-lr;text-orientation:upright;--wa:.75em;")
        }
        "wordArtVertRtl" => {
            css.push_str("writing-mode:vertical-rl;text-orientation:upright;--wa:.75em;")
        }
        _ => {}
    }
    let turn = c.num("rot").unwrap_or(0.0) / 60000.0
        + if flipped { 180.0 } else { 0.0 }
        + if upright { -turned } else { 0.0 };
    if turn != 0.0 {
        let _ = write!(css, "transform:rotate({}deg);", r2(turn));
    }
    // 装不下就裁掉的，裁到形状的边；自己会跟着文字变大的框不用裁。
    let cut = |n: &str| matches!(c.at(n), Some("clip" | "ellipsis"));
    if cut("vertOverflow") && !body.iter().any(|b| b.kid("spAutoFit").is_some()) {
        let side = |v: f64| if cut("horzOverflow") { v } else { 9999.0 };
        let _ = write!(
            css,
            "clip-path:inset({}pt {}pt {}pt {}pt);",
            r2(-pad[1]),
            r2(-side(pad[2])),
            r2(-pad[3]),
            r2(-side(pad[0]))
        );
    }
    let mut own = String::new();
    if c.at("wrap") == Some("none") {
        // 不换行的框，文字按第一段的对齐方式往外长。
        let first = inner.split_once("<p ").and_then(|p| p.1.split_once('>'));
        let side = first.and_then(|p| p.0.split_once("data-a=\"")?.1.split_once('"'));
        let _ = write!(css, "align-items:{};", side.map_or("flex-start", |s| s.0));
        own.push_str("white-space:pre;width:max-content;flex:none;");
    }
    if c.on("anchorCtr") {
        css.push_str("align-items:center;");
        own.push_str("width:max-content;max-width:100%;");
    }
    let n = c.num("numCol").unwrap_or(1.0);
    if columns && n > 1.0 {
        let _ = write!(
            own,
            "columns:{n};column-gap:{}pt;column-fill:auto;height:100%;",
            r2(c.num("spcCol").unwrap_or(0.0) / EMU)
        );
    }
    let fit = body.iter().find_map(|b| {
        b.kids
            .iter()
            .find(|k| k.name.ends_with("utofit") || k.is("spAutoFit"))
    });
    let fit = match fit {
        Some(f) if f.is("normAutofit") && f.at("fontScale").is_none() => " fit",
        // 高度跟着文字走的，横着排、没有转过来的才按量出来的加高。
        Some(f)
            if f.is("spAutoFit")
                && turned == 0.0
                && turn == 0.0
                && c.at("vert").is_none_or(|v| v == "horz") =>
        {
            " grow"
        }
        _ => "",
    };
    format!(
        r#"<div class="tx{fit}" style="{css}"><div class="in" style="{own}">{inner}</div></div>"#
    )
}

/// 不同文件里不一样的部分。
pub trait Host {
    /// 占位符从版式里继承的东西：位置、形状属性、文字设置。
    fn inherit(&self, _sp: &El) -> (Option<Place>, Vec<El>, TextSetup) {
        (None, Vec::new(), TextSetup::default())
    }
    /// 形状里的文字；`None` 是没有。
    fn text(
        &mut self,
        sp: &El,
        setup: &TextSetup,
        look: &Look<'_>,
        kit: &mut Kit,
    ) -> Option<String> {
        let tx = sp.kid("txBody")?;
        (!tx.words().is_empty() || tx.find("br").is_some())
            .then(|| paragraphs(tx, setup, look, kit))
    }
    fn skip(&self, _sp: &El) -> bool {
        false
    }
    /// 表格里的字默认什么样。
    fn cells(&self) -> Levels {
        default_levels()
    }
    /// 要弯的艺术字，一行行的；`None` 是照 `txBody` 自己找。
    fn bends(&mut self, _sp: &El, _look: &Look<'_>, _kit: &mut Kit) -> Option<Vec<Row>> {
        None
    }
    /// 最外面的形状不照存下来的大小画，按页面的百分比另算。
    fn size(&mut self) -> Option<(f64, f64)> {
        None
    }
}

/// 一棵形状树；`within` 是外面的组合（外框、里面的坐标系）。
pub fn tree(
    parent: &El,
    within: Option<(&Place, &Place)>,
    look: &Look<'_>,
    kit: &mut Kit,
    host: &mut dyn Host,
) -> String {
    let mut out = String::new();
    for e in &parent.kids {
        if hidden(e) || host.skip(e) {
            continue;
        }
        match &*e.name {
            "sp" | "wsp" | "cxnSp" | "pic" => out.push_str(&shape(e, within, look, kit, host)),
            "grpSp" | "wgp" | "lockedCanvas" => out.push_str(&group(e, within, look, kit, host)),
            "graphicFrame" => out.push_str(&frame(e, within, look, kit, host)),
            _ => {}
        }
    }
    out
}

fn hidden(e: &El) -> bool {
    e.kids
        .iter()
        .filter(|k| k.name.starts_with("nv") || k.is("cNvPr"))
        .any(|n| {
            n.flag("hidden") == Some(true)
                || n.kid("cNvPr").and_then(|c| c.flag("hidden")) == Some(true)
        })
}

fn placed(p: Place, within: Option<(&Place, &Place)>) -> Place {
    within.map_or(p, |(group, inner)| p.within(group, inner))
}

pub fn group(
    e: &El,
    within: Option<(&Place, &Place)>,
    look: &Look<'_>,
    kit: &mut Kit,
    host: &mut dyn Host,
) -> String {
    let props = e.kid("grpSpPr");
    let x = props.and_then(|p| p.kid("xfrm"));
    let mut whole = x.and_then(Place::read);
    if let (None, Some(p), Some((w, h))) = (within, &mut whole, host.size()) {
        (p.w, p.h) = (w, h);
    }
    let inner = x.and_then(|x| {
        let (o, s) = (x.kid("chOff")?, x.kid("chExt")?);
        Some(Place {
            x: o.num("x")? / EMU,
            y: o.num("y")? / EMU,
            w: s.num("cx")? / EMU,
            h: s.num("cy")? / EMU,
            ..Place::default()
        })
    });
    let mut look = look.clone();
    if let Some(f) = props.and_then(|p| look.fill(p, kit)) {
        look.group = Some(f);
    }
    // 组合的影子：里面的形状一个个画；压扁、斜过去的要照整个组合来，画不了。
    if let Some(s) = props.and_then(|p| look.shadow(p, None))
        && s.warp.is_empty()
    {
        look.cast = Some(s);
    }
    let Some(whole) = whole.filter(|w| w.w > 0.0 || w.h > 0.0) else {
        return tree(e, within, &look, kit, host);
    };
    let inner = inner
        .filter(|i| i.w > 0.0 || i.h > 0.0)
        .unwrap_or(Place { turn: 0.0, ..whole });
    let p = placed(whole, within);
    format!(
        r#"<div class="s" style="{}">{}</div>"#,
        p.css(),
        tree(e, Some((&p, &inner)), &look, kit, host)
    )
}

/// 作者给图片、图表写的替代文字。
pub fn said(p: &El) -> Option<&str> {
    let said = |n: &str| p.at(n).map(str::trim).filter(|s| !s.is_empty());
    said("descr").or_else(|| said("title"))
}

/// 把替代文字写在图形上：印成 PDF 以后，屏幕阅读器念的就是它。
pub fn tell(mut html: String, said: Option<&str>) -> String {
    const HEAD: &str = r#"<svg class=""#;
    // 影子画在前面，图形自己在最后。
    let Some((said, at)) = said.zip(html.rfind(HEAD)) else {
        return html;
    };
    let from = at + HEAD.len();
    if let Some(end) = html[from..].find('"') {
        let said = super::xml::escape(said);
        html.insert_str(
            from + end + 1,
            &format!(r#" role="img" aria-label="{said}""#),
        );
    }
    html
}

/// 图片、形状、连接线。
pub fn shape(
    e: &El,
    within: Option<(&Place, &Place)>,
    look: &Look<'_>,
    kit: &mut Kit,
    host: &mut dyn Host,
) -> String {
    let empty = El::default();
    let own = e.kid("spPr").unwrap_or(&empty);
    let (inherited, props, mut setup) = host.inherit(e);
    let Some(place) = own.kid("xfrm").and_then(Place::read).or(inherited) else {
        return String::new();
    };
    let place = match host.size() {
        Some((w, h)) if within.is_none() => Place { w, h, ..place },
        _ => place,
    };
    let p = placed(place, within);
    let style = e.kid("style");
    let from = |has: &dyn Fn(&El) -> bool| {
        std::iter::once(own)
            .chain(&props)
            .find(|x| has(x))
            .unwrap_or(own)
    };
    let shaped = from(&|x| x.kid("prstGeom").is_some() || x.kid("custGeom").is_some());
    let filled = from(&|x| x.kids.iter().any(|k| k.name.ends_with("Fill")));
    let lined = from(&|x| x.kid("ln").is_some());
    let shadowed = from(&|x| x.kid("effectLst").is_some());
    let solid = from(&|x| x.kid("scene3d").is_some() || x.kid("sp3d").is_some());
    let depth = Depth::read(look, solid, shadowed, style);
    let mut o = draw::outline(shaped, p.w, p.h);
    let fill = if e.is("pic") {
        e.kid("blipFill")
            .and_then(|b| {
                let mut b = (**b).clone();
                b.name = "blipFill".into();
                look.fill(&wrap(b), kit)
            })
            .unwrap_or(Fill::None)
    } else {
        look.shape_fill(filled, style, kit)
    };
    let fill = depth.thin(fill);
    if e.is("pic") && plays(e) {
        kit.lack(t!("不支持播放文档中的视频和音频"));
    }
    let line = look.shape_line(lined, style, kit);
    let shadow = look.shadow(shadowed, style).or_else(|| {
        // 组合的影子朝哪边，不跟着里面的形状转。
        let mut s = look.cast.clone()?;
        let (sin, cos) = (-p.turn).to_radians().sin_cos();
        s.at = (s.at.0 * cos - s.at.1 * sin, s.at.0 * sin + s.at.1 * cos);
        Some(s)
    });
    let mut out = match &line {
        // 图片的边框画在图片外面，不压住图片。
        Some(l) if e.is("pic") => {
            let q = Place {
                w: p.w + l.width,
                h: p.h + l.width,
                ..p
            };
            let frame = draw::outline(shaped, q.w, q.h);
            let at = -draw::r2(l.width / 2.0);
            format!(
                r#"<div class="s" style="left:{at}pt;top:{at}pt">{}</div>{}"#,
                // 有影子的，边框里先垫一张，影子才是实心的。
                draw::paint(
                    &frame,
                    &q,
                    if shadow.is_some() { &fill } else { &Fill::None },
                    Some(l),
                    shadow.as_ref(),
                    kit
                ),
                draw::paint(&o, &p, &fill, None, None, kit)
            )
        }
        _ => draw::paint(&o, &p, &fill, line.as_ref(), shadow.as_ref(), kit),
    };
    let own = e.kids.iter().find(|k| k.name.starts_with("nv"));
    let own = own.and_then(|n| n.kid("cNvPr")).or_else(|| e.kid("cNvPr"));
    out = tell(out, own.and_then(|p| said(p)));
    if !out.is_empty() {
        out.push_str(&depth.relief(&o, &p, &fill, kit));
    }
    out = look.finish(out, &o, &p, shadowed, style, kit);
    let sides = depth.sides(&o, &p, &fill, line.as_ref());
    if e.is("pic") && matches!(fill, Fill::None) && names_picture(e) {
        out.push_str(&no_picture(p.w, p.h));
    }
    if let Some(f) = style.and_then(|s| s.kid("fontRef")) {
        setup.color = look.color_in(f).or(setup.color);
        setup.major = f.at("idx") == Some("major");
    }
    if let Some(b) = e
        .kid("txBody")
        .and_then(|t| t.kid("bodyPr"))
        .or_else(|| e.kid("bodyPr"))
    {
        setup.body.insert(0, b.clone());
    }
    let mut beside = String::new();
    // 形状自己什么也没画的，影子是给字的。
    let bare = matches!(fill, Fill::None) && line.is_none();
    let words = Words {
        setup: &setup,
        p: &p,
        room: o.text,
        shadow: shadow.as_ref().filter(|_| bare),
        shape: &depth,
        depth: depth.of_text(&setup.body, look),
    };
    // 说好了留在外面、不跟着形状转的字。
    let still = setup.body.iter().any(|b| b.kid("flatTx").is_some());
    if let Some(art) = bent(e, &words, look, kit, host) {
        match art {
            Ok(solid) => beside = solid,
            Err(art) => out.push_str(&art),
        }
    } else if let Some(art) = raised(e, &words, look, kit) {
        beside = art;
    } else if let Some(t) = host.text(e, &setup, look, kit) {
        if p.flip_h {
            o.text.swap(0, 2);
        }
        if p.flip_v {
            o.text.swap(1, 3);
        }
        if let Some(at) = e.kid("txXfrm").and_then(Place::read) {
            // SmartArt 的文字框另有位置，自己转多少是在形状转过之后再加的。
            let mut q = placed(at, within);
            q.turn += p.turn;
            let text = text_box(&t, q.w, q.h, [0.0; 4], &setup.body, (q.turn, false), true);
            beside = match depth.frame(&p) {
                // 形状斜过去了，字绕着同一个中心一起斜。
                Some(frame) => {
                    (q.x, q.y) = (q.x - p.x, q.y - p.y);
                    format!(
                        r#"<div class="s" style="{frame}"><div class="s" style="{}">{text}</div></div>"#,
                        q.css()
                    )
                }
                None => format!(r#"<div class="s" style="{}">{text}</div>"#, q.css()),
            };
        } else {
            let pose = (p.turn, p.flip_v);
            let text = text_box(&t, p.w, p.h, o.text, &setup.body, pose, true);
            let own = words.depth.as_ref().and_then(|d| d.pose(&p));
            if still && depth.pose(&p).is_some() {
                beside = format!(r#"<div class="s" style="{}">{text}</div>"#, p.css());
            } else if let Some(own) = own.filter(|_| depth.pose(&p).is_none()) {
                // 形状没转，只有字转。
                beside = format!(r#"<div class="s" style="{own}">{text}</div>"#);
            } else {
                out.push_str(&text);
            }
        }
    }
    if let Some(to) = link::shape(e, look.rels) {
        out.push_str(&link::cover(&to));
    }
    if out.is_empty() {
        return beside;
    }
    let pose = depth.pose(&p).unwrap_or_else(|| p.css());
    format!(r#"{sides}<div class="s" style="{pose}">{out}</div>{beside}"#)
}

/// 照着轮廓画字要知道的。
struct Words<'a> {
    setup: &'a TextSetup,
    /// 形状在哪儿；文字离它四边多远。
    p: &'a Place,
    room: [f64; 4],
    shadow: Option<&'a Shadow>,
    /// 形状的三维格式，和文字自己的。
    shape: &'a Depth,
    depth: Option<Depth>,
}

/// 立体的字：有厚度、棱台、包边的，照着字的轮廓画。排法太复杂的返回 `None`，照平常的画。
fn raised(e: &El, words: &Words<'_>, look: &Look<'_>, kit: &mut Kit) -> Option<String> {
    let depth = words.depth.as_ref().filter(|d| d.solid())?;
    let (setup, p) = (words.setup, words.p);
    let body = Chain(setup.body.iter().collect());
    let tx = e.kid("txBody")?;
    if body.at("vert").is_some_and(|v| v != "horz")
        || body.num("rot").is_some_and(|r| r != 0.0)
        || body.num("numCol").is_some_and(|n| n > 1.0)
        || e.kid("txXfrm").is_some()
    {
        return None;
    }
    let inset = |n: &str, d: f64| body.num(n).map_or(d, |v| v / EMU);
    let [l, t, r, b] =
        [("lIns", 7.2), ("tIns", 3.6), ("rIns", 7.2), ("bIns", 3.6)].map(|(n, d)| inset(n, d));
    let (mut at, mut far) = (
        (words.room[0] + l, words.room[1] + t),
        (words.room[2] + r, words.room[3] + b),
    );
    if p.flip_v {
        std::mem::swap(&mut at, &mut far);
    }
    let size = ((p.w - at.0 - far.0).max(1.0), (p.h - at.1 - far.1).max(1.0));
    let rows = rows(tx, setup, None, true, look, kit)?;
    let long: usize = rows
        .iter()
        .flat_map(|r| &r.spans)
        .map(|s| s.text.chars().count())
        .sum();
    if long == 0 || long > 600 {
        return None;
    }
    let anchor = match body.at("anchor").unwrap_or("t") {
        "ctr" => 0.5,
        "b" => 1.0,
        _ => 0.0,
    };
    let place = Place {
        turn: p.turn + if p.flip_v { 180.0 } else { 0.0 },
        flip_h: false,
        flip_v: false,
        ..*p
    };
    let how = (body.at("wrap") != Some("none"), anchor);
    let solid = Solid { depth, place, at };
    bend::flat(&rows, size, how, words.shadow, &solid, kit)
}

/// 艺术字：框里的字照 `prstTxWarp` 弯。没有变形的返回 `None`；
/// 立体的（`Ok`）已经照镜头摆好，平的（`Err`）还要跟着形状转。
fn bent(
    e: &El,
    words: &Words<'_>,
    look: &Look<'_>,
    kit: &mut Kit,
    host: &mut dyn Host,
) -> Option<Result<String, String>> {
    let (setup, p, room, shadow) = (words.setup, words.p, words.room, words.shadow);
    let tx = e.kid("txBody");
    let warp = setup.body.iter().find_map(|b| b.kid("prstTxWarp"))?;
    let body = Chain(setup.body.iter().collect());
    if body.at("vert").is_some_and(|v| v != "horz") {
        return None;
    }
    // 旧格式的艺术字占满整个框，字的颜色和边线都跟着形状。
    let full = warp.flag("full") == Some(true);
    let inset = |n: &str, d: f64| body.num(n).map_or(d, |v| v / EMU);
    let [l, t, r, b] = if full {
        [0.0; 4]
    } else {
        [
            room[0] + inset("lIns", 7.2),
            room[1] + inset("tIns", 3.6),
            room[2] + inset("rIns", 7.2),
            room[3] + inset("bIns", 3.6),
        ]
    };
    let (w, h) = ((p.w - l - r).max(1.0), (p.h - t - b).max(1.0));
    let lines = match warp.at("d") {
        Some(d) => geometry::strokes(d, w, h),
        None => {
            let adjust = geometry::adjustments(warp.kid("avLst"));
            bend::preset(warp.at("prst")?, &adjust, w, h)?
        }
    };
    let over = look.fill(warp, kit).map(|f| {
        let l = warp.kid("ln");
        (f, l.and_then(|l| look.line(Some((l, look)), None, kit)))
    });
    let rows = match tx {
        Some(tx) => rows(tx, setup, over.as_ref(), false, look, kit)?,
        None => host.bends(e, look, kit)?,
    };
    // 旧格式的艺术字，立体的样式写在形状上。
    let own = if full {
        let mut own = words.shape.clone();
        own.glyphs = true;
        Some(own)
    } else {
        words.depth.clone()
    };
    let guides = Guides { lines, full };
    if let Some(depth) = own.filter(Depth::shows) {
        let solid = Solid {
            depth: &depth,
            place: Place {
                flip_h: false,
                flip_v: false,
                ..*p
            },
            at: (l, t),
        };
        return bend::draw(&rows, &guides, (w, h), shadow, Some(&solid), kit).map(Ok);
    }
    let art = bend::draw(&rows, &guides, (w, h), shadow, None, kit)?;
    Some(Err(format!(
        r#"<div class="s" style="left:{}pt;top:{}pt;width:{}pt;height:{}pt">{art}</div>"#,
        r2(l),
        r2(t),
        r2(w),
        r2(h)
    )))
}

/// 照轮廓画的字：一段段拆成样子相同的几截。`flat` 是不弯的，段落的缩进、间距也要；
/// 里面有项目符号、公式、链接这些画不了的，返回 `None`。
fn rows(
    tx: &El,
    setup: &TextSetup,
    over: Option<&(Fill, Option<Line>)>,
    flat: bool,
    look: &Look<'_>,
    kit: &mut Kit,
) -> Option<Vec<Row>> {
    let (scale, tighter) = if flat { fitted(setup) } else { (1.0, 0.0) };
    let own = tx.kid("lstStyle").cloned();
    let sources: Vec<&El> = own.iter().chain(&setup.levels.0).collect();
    let mut out = Vec::new();
    for p in tx.all("p") {
        let direct = p.kid("pPr");
        let level = direct.and_then(|d| d.num("lvl")).unwrap_or(0.0);
        let key = format!("lvl{}pPr", level.clamp(0.0, 8.0) as usize + 1);
        let props = Chain(
            direct
                .into_iter()
                .chain(sources.iter().filter_map(|s| s.kid(&key)))
                .chain(sources.iter().filter_map(|s| s.kid("defPPr")))
                .collect(),
        );
        let side = match props.at("algn") {
            Some("ctr") => 0.5,
            Some("r") => 1.0,
            _ => 0.0,
        };
        let flow = if flat {
            flow(p, &props, scale, tighter)?
        } else {
            Flow::default()
        };
        let mut row = Row {
            spans: Vec::new(),
            side,
            flow,
        };
        for r in &p.kids {
            if r.is("br") {
                let next = Row {
                    spans: Vec::new(),
                    side,
                    flow: Flow {
                        before: 0.0,
                        first: 0.0,
                        ..row.flow
                    },
                };
                row.flow.after = 0.0;
                out.push(std::mem::replace(&mut row, next));
                continue;
            }
            if !r.is("r") && !r.is("fld") {
                if flat && !matches!(&*r.name, "pPr" | "endParaRPr") {
                    return None;
                }
                continue;
            }
            let chain = Chain(
                r.kid("rPr")
                    .into_iter()
                    .chain(props.0.iter().filter_map(|e| e.kid("defRPr")))
                    .collect(),
            );
            let mut text = r.kid("t").map(|t| t.text.clone()).unwrap_or_default();
            if r.at("type") == Some("slidenum")
                && let Some(n) = setup.page
            {
                text = n.to_string();
            }
            if chain.at("cap") == Some("all") {
                text = text.to_uppercase();
            }
            let marked = |n: &str, none: &str| chain.at(n).is_some_and(|v| v != none);
            if flat
                && (marked("baseline", "0")
                    || chain.at("cap") == Some("small")
                    || chain.kid("highlight").is_some()
                    || chain.kid("hlinkClick").is_some()
                    || text.contains(['\t', '\u{b}', '\n']))
            {
                return None;
            }
            let (latin, ea) = faces(&chain, setup, look);
            let lit = chain.0.iter().find(|e| e.kid("effectLst").is_some());
            let shadow = lit.and_then(|e| look.shadow(e, None));
            let (fill, line) = match over {
                Some(o) => o.clone(),
                None => {
                    let c = setup.color.or_else(|| look.scheme("tx1"));
                    let fill = chain.0.iter().find_map(|e| look.fill(e, kit));
                    let line = chain.kid("ln");
                    (
                        fill.unwrap_or(Fill::Solid(c.unwrap_or(Color::BLACK))),
                        line.and_then(|l| look.line(Some((l, look)), None, kit)),
                    )
                }
            };
            for (east, s) in draw::split_scripts(&text, false) {
                let families = if east { [ea, latin] } else { [latin, ea] };
                row.spans.push(Span {
                    text: s,
                    families: families.map(str::to_owned).to_vec(),
                    bold: chain.at("b").map_or(setup.bold, super::xml::truth),
                    italic: chain.on("i"),
                    size: chain.num("sz").unwrap_or(1800.0) / 100.0 * scale,
                    spacing: chain.num("spc").unwrap_or(0.0) / 100.0 * scale,
                    fill: fill.clone(),
                    line: line.clone(),
                    shadow: shadow.clone(),
                    under: marked("u", "none"),
                    strike: marked("strike", "noStrike"),
                });
            }
        }
        out.push(row);
    }
    Some(out)
}

/// 段落的缩进和间距；有项目符号的、从右往左写的返回 `None`。
fn flow(p: &El, props: &Chain<'_>, scale: f64, tighter: f64) -> Option<Flow> {
    let mut signs = props.0.iter().flat_map(|e| &e.kids);
    let sign = signs.find(|k| matches!(&*k.name, "buNone" | "buChar" | "buAutoNum" | "buBlip"));
    if sign.is_some_and(|b| !b.is("buNone")) && p.kids.iter().any(|k| k.is("r") || k.is("fld"))
        || props.on("rtl")
        || matches!(
            props.at("algn"),
            Some("just" | "dist" | "justLow" | "thaiDist")
        )
    {
        return None;
    }
    let first = p.kids.iter().find(|k| k.is("r") || k.is("fld"));
    let lead = first.and_then(|r| r.kid("rPr")).or(p.kid("endParaRPr"));
    let lead = Chain(
        lead.into_iter()
            .chain(props.0.iter().filter_map(|e| e.kid("defRPr")))
            .collect(),
    );
    let size = lead.num("sz").unwrap_or(1800.0) / 100.0 * scale;
    let points = |e: &El| Some(e.kid("spcPts")?.num("val")? / 100.0);
    let share = |e: &El| percent(e.kid("spcPct")?.at("val")?);
    let space = |n: &str| {
        let Some(e) = props.kid(n) else { return 0.0 };
        let fixed = points(e).map(|v| v * scale);
        fixed.unwrap_or_else(|| size * 1.2 * share(e).unwrap_or(0.0))
    };
    let line = props.kid("lnSpc");
    Some(Flow {
        left: props.num("marL").unwrap_or(0.0) / EMU,
        right: props.num("marR").unwrap_or(0.0) / EMU,
        first: props.num("indent").unwrap_or(0.0) / EMU,
        before: space("spcBef"),
        after: space("spcAft"),
        line: match line.and_then(points) {
            Some(v) => -v.max(1.0),
            None => (line.and_then(share).unwrap_or(1.0) - tighter).max(0.5),
        },
        blank: size * 1.2,
    })
}

/// 这张图片其实是一段视频或声音的封面。
fn plays(pic: &El) -> bool {
    pic.down("nvPicPr/nvPr").is_some_and(|n| {
        n.kids.iter().any(|k| {
            matches!(
                &*k.name,
                "videoFile" | "audioFile" | "wavAudioFile" | "quickTimeFile" | "audioCd"
            )
        })
    })
}

/// 写明了用哪张图片。空着等人放图片的占位符不算。
pub fn names_picture(pic: &El) -> bool {
    pic.down("blipFill/blip").is_some_and(|b| {
        b.at("r:embed")
            .or(b.at("r:link"))
            .is_some_and(|id| !id.is_empty())
    })
}

/// 图片没有、解不开时留的框；太小的写不下字，只画框。
pub fn no_picture(w: f64, h: f64) -> String {
    let room = w >= 64.0 && h >= 24.0;
    note(if room { t!("图片未显示") } else { "" }, w, h)
}

fn wrap(n: super::xml::Node) -> El {
    super::xml::Node {
        kids: vec![El::new(n)],
        ..Default::default()
    }
    .into()
}

/// 表格、图表、SmartArt、嵌入的对象。
fn frame(
    e: &El,
    within: Option<(&Place, &Place)>,
    look: &Look<'_>,
    kit: &mut Kit,
    host: &mut dyn Host,
) -> String {
    let Some(p) = e
        .kid("xfrm")
        .and_then(Place::read)
        .or_else(|| host.inherit(e).0)
    else {
        return String::new();
    };
    let p = placed(p, within);
    let Some(data) = e.down("graphic/graphicData") else {
        return String::new();
    };
    let inner = if let Some(t) = data.kid("tbl") {
        table(t, look, kit, host)
    } else {
        let own = e.down("nvGraphicFramePr/cNvPr");
        tell(
            graphic(data, p.w, p.h, look, kit, host),
            own.and_then(|p| said(p)),
        )
    };
    format!(r#"<div class="s" style="{}">{inner}</div>"#, p.css())
}

/// 图表、SmartArt、对象的预览图；坐标从 (0, 0) 起，占 `w` × `h`。
pub fn graphic(
    data: &El,
    w: f64,
    h: f64,
    look: &Look<'_>,
    kit: &mut Kit,
    host: &mut dyn Host,
) -> String {
    if let Some(c) = data
        .kid("chart")
        .and_then(|c| c.at("r:id"))
        .and_then(|id| look.rels.target(id))
    {
        return super::chart::from_part(c, w, h, look, kit);
    }
    if let Some(r) = data.kid("relIds") {
        return smart_art(r, w, h, look, kit);
    }
    // 对象（公式、Excel 表……）带着一张最后看到的样子。
    if let Some(pic) = data.find("pic") {
        return shape(pic, None, look, kit, host).replacen(
            &place_of(pic),
            &Place {
                w,
                h,
                ..Place::default()
            }
            .css(),
            1,
        );
    }
    if data.find("oleObj").is_some() {
        return note(t!("嵌入对象，不支持显示"), w, h);
    }
    if data.kid("chart").is_some() {
        return note(t!("图表（缺少数据）"), w, h);
    }
    // 不认识的内容：不能什么都不说。
    if data.kids.is_empty() {
        return String::new();
    }
    kit.lack(t!("文档中的部分内容不受支持，未显示"));
    note(t!("暂不支持显示此内容"), w, h)
}

fn place_of(pic: &El) -> String {
    pic.down("spPr/xfrm")
        .and_then(Place::read)
        .map(|p| p.css())
        .unwrap_or_default()
}

struct Plain;
impl Host for Plain {}

/// SmartArt：Office 存盘时会把画好的样子另存一份，用那一份。
fn smart_art(ids: &El, w: f64, h: f64, look: &Look<'_>, kit: &mut Kit) -> String {
    let drawing = ids
        .at("r:dm")
        .and_then(|id| look.rels.target(id))
        .and_then(|data| {
            let pkg = kit.pkg.as_ref()?;
            let x = pkg.xml(data)?;
            let id = x.find("dataModelExt")?.at("relId")?.to_owned();
            look.rels.target(&id).map(str::to_owned)
        });
    let fallback = || -> Option<String> {
        // 老文件不写关系号，按名字对。
        let data = look.rels.target(ids.at("r:dm")?)?;
        let p = data.replace("/data", "/drawing");
        kit.pkg.as_ref()?.has(&p).then_some(p)
    };
    let Some(path) = drawing.or_else(fallback) else {
        return super::smart::draw(ids, w, h, look, kit);
    };
    let Some(x) = kit.pkg.as_ref().and_then(|p| p.xml(&path)) else {
        return String::new();
    };
    let rels: Rels = kit.pkg.as_ref().map(|p| p.rels(&path)).unwrap_or_default();
    let look = Look {
        rels: &rels,
        ..look.clone()
    };
    x.kid("spTree")
        .map(|t| tree(t, None, &look, kit, &mut Plain))
        .unwrap_or_default()
}

/// 画不出来的地方，明说缺了什么。
pub fn note(text: &str, w: f64, h: f64) -> String {
    format!(
        r#"<div class="miss" style="width:{}pt;height:{}pt">{}</div>"#,
        r2(w),
        r2(h),
        escape(text)
    )
}

/// 表格样式里适用于某一格的几块，越靠后越优先。
struct TableStyle<'a> {
    style: Option<&'a El>,
    flags: [bool; 6],
    rows: usize,
    columns: usize,
}

impl<'a> TableStyle<'a> {
    fn parts(&self, r: usize, c: usize) -> Vec<&'a El> {
        let Some(s) = self.style else {
            return Vec::new();
        };
        let [first_row, last_row, first_col, last_col, band_row, band_col] = self.flags;
        let mut v = vec!["wholeTbl"];
        let body_row = r - usize::from(first_row).min(r);
        let body_col = c - usize::from(first_col).min(c);
        if band_row && !(first_row && r == 0) && !(last_row && r + 1 == self.rows) {
            v.push(if body_row.is_multiple_of(2) {
                "band1H"
            } else {
                "band2H"
            });
        }
        if band_col && !(first_col && c == 0) && !(last_col && c + 1 == self.columns) {
            v.push(if body_col.is_multiple_of(2) {
                "band1V"
            } else {
                "band2V"
            });
        }
        if last_col && c + 1 == self.columns {
            v.push("lastCol");
        }
        if first_col && c == 0 {
            v.push("firstCol");
        }
        if last_row && r + 1 == self.rows {
            v.push("lastRow");
        }
        if first_row && r == 0 {
            v.push("firstRow");
        }
        let (top, bottom) = (first_row && r == 0, last_row && r + 1 == self.rows);
        let (left, right) = (first_col && c == 0, last_col && c + 1 == self.columns);
        for (name, on) in [
            ("nwCell", top && left),
            ("neCell", top && right),
            ("swCell", bottom && left),
            ("seCell", bottom && right),
        ] {
            if on {
                v.push(name);
            }
        }
        v.into_iter().filter_map(|n| s.kid(n)).collect()
    }
}

fn table(t: &El, look: &Look<'_>, kit: &mut Kit, host: &dyn Host) -> String {
    let props = t.kid("tblPr");
    let flag = |n: &str| props.and_then(|p| p.flag(n)).unwrap_or(false);
    let style = props
        .and_then(|p| p.kid("tableStyleId"))
        .map(|i| i.words())
        .and_then(|id| table_style(&id, kit));
    let widths: Vec<f64> = t
        .kid("tblGrid")
        .iter()
        .flat_map(|g| g.all("gridCol"))
        .map(|c| c.num("w").unwrap_or(0.0) / EMU)
        .collect();
    let rows: Vec<&El> = t.all("tr").collect();
    let ts = TableStyle {
        style: style.as_ref(),
        flags: [
            flag("firstRow"),
            flag("lastRow"),
            flag("firstCol"),
            flag("lastCol"),
            flag("bandRow"),
            flag("bandCol"),
        ],
        rows: rows.len(),
        columns: widths.len(),
    };
    // 整张表的底：自己写的，或者样式里的。
    let back = props.and_then(|p| look.fill(p, kit)).or_else(|| {
        let b = style.as_ref()?.kid("tblBg")?;
        b.kid("fill")
            .and_then(|f| look.fill(f, kit))
            .or_else(|| look.style_fill(b.kid("fillRef")?, kit))
    });
    let back = back.map_or_else(String::new, |f| draw::cell_back(&f, kit).0);
    // 从右往左的表，第一列在最右边。
    let rtl = flag("rtl");
    let mut out = format!(
        r#"<table{} style="width:{}pt;{back}"><colgroup>"#,
        if rtl { r#" dir="rtl""# } else { "" },
        r2(widths.iter().sum())
    );
    for w in &widths {
        let _ = write!(out, r#"<col style="width:{}pt">"#, r2(*w));
    }
    out.push_str("</colgroup>");
    for (r, row) in rows.iter().enumerate() {
        let _ = write!(
            out,
            r#"<tr style="height:{}pt">"#,
            r2(row.num("h").unwrap_or(0.0) / EMU)
        );
        for (c, cell) in row.all("tc").enumerate() {
            if cell.flag("hMerge") == Some(true) || cell.flag("vMerge") == Some(true) {
                continue;
            }
            let (cs, rs) = (
                cell.num("gridSpan").unwrap_or(1.0) as usize,
                cell.num("rowSpan").unwrap_or(1.0) as usize,
            );
            let parts = ts.parts(r, c);
            let own = cell.kid("tcPr");
            let mut css = String::new();
            if rtl {
                css.push_str("direction:ltr;");
            }
            let fill = own.and_then(|p| look.fill(p, kit)).or_else(|| {
                parts.iter().rev().find_map(|p| {
                    let s = p.kid("tcStyle")?;
                    s.kid("fill")
                        .and_then(|f| look.fill(f, kit))
                        .or_else(|| look.style_fill(s.kid("fillRef")?, kit))
                })
            });
            let (back, mut under) = draw::cell_back(&fill.unwrap_or(Fill::None), kit);
            css.push_str(&back);
            // 斜线表头。
            for (name, d) in [("lnTlToBr", "0 0L1 1"), ("lnBlToTr", "0 1L1 0")] {
                let line = own.and_then(|p| p.kid(name));
                if let Some(mut l) = line.and_then(|l| look.line(Some((l, look)), None, kit)) {
                    // 描边不跟着拉伸，单位是像素。
                    l.width /= 0.75;
                    let _ = write!(
                        under,
                        r#"<svg class="cf" viewBox="0 0 1 1" preserveAspectRatio="none"><path d="M{d}"{} vector-effect="non-scaling-stroke"/></svg>"#,
                        l.attrs()
                    );
                }
            }
            if !under.is_empty() && !css.contains("z-index:0") {
                css.push_str("position:relative;z-index:0;");
            }
            let (first, last) = (c == 0, c + cs >= widths.len());
            let (at_left, at_right) = if rtl { (last, first) } else { (first, last) };
            let edges = [
                ("left", "lnL", if at_left { "left" } else { "insideV" }),
                ("right", "lnR", if at_right { "right" } else { "insideV" }),
                ("top", "lnT", if r == 0 { "top" } else { "insideH" }),
                (
                    "bottom",
                    "lnB",
                    if r + rs >= rows.len() {
                        "bottom"
                    } else {
                        "insideH"
                    },
                ),
            ];
            for (side, own_name, style_name) in edges {
                let line = match own.and_then(|p| p.kid(own_name)) {
                    Some(l) if l.kids.iter().any(|k| k.name.ends_with("Fill")) => {
                        look.line(Some((l, look)), None, kit)
                    }
                    _ => parts
                        .iter()
                        .rev()
                        .find_map(|p| {
                            // 分区自己的上下边也可能写在 top、bottom 里。
                            let b = p.down("tcStyle/tcBdr")?;
                            let e = b
                                .kid(if p.is("wholeTbl") { style_name } else { side })
                                .or_else(|| b.kid(style_name))?;
                            match (e.kid("ln"), e.kid("lnRef")) {
                                (Some(l), _) => Some(look.line(Some((l, look)), None, kit)),
                                (_, Some(r)) => {
                                    let holder: El = super::xml::Node {
                                        kids: vec![r.clone()],
                                        ..Default::default()
                                    }
                                    .into();
                                    Some(look.shape_line(&El::default(), Some(&holder), kit))
                                }
                                _ => None,
                            }
                        })
                        .flatten(),
                };
                if let Some(l) = line {
                    let _ = write!(css, "border-{side}:{};", border(&l));
                }
            }
            let m = |n: &str, d: f64| own.and_then(|p| p.num(n)).map_or(d, |v| v / EMU);
            let _ = write!(
                css,
                "padding:{}pt {}pt {}pt {}pt;",
                r2(m("marT", 3.6)),
                r2(m("marR", 7.2)),
                r2(m("marB", 3.6)),
                r2(m("marL", 7.2))
            );
            css.push_str(match own.and_then(|p| p.at("anchor")) {
                Some("ctr") => "vertical-align:middle;",
                Some("b") => "vertical-align:bottom;",
                _ => "",
            });
            css.push_str(match own.and_then(|p| p.at("vert")) {
                Some("vert") => "writing-mode:vertical-rl;text-orientation:sideways;",
                Some("eaVert") => "writing-mode:vertical-rl;",
                Some("mongolianVert") => "writing-mode:vertical-lr;",
                Some("vert270") => "writing-mode:sideways-lr;",
                Some("wordArtVert") => {
                    "writing-mode:vertical-lr;text-orientation:upright;--wa:.75em;"
                }
                Some("wordArtVertRtl") => {
                    "writing-mode:vertical-rl;text-orientation:upright;--wa:.75em;"
                }
                _ => "",
            });
            let mut setup = TextSetup {
                levels: host.cells(),
                ..TextSetup::default()
            };
            let says = |n: &str| {
                let mut up = parts.iter().rev();
                up.find_map(|p| p.kid("tcTxStyle")?.at(n)) == Some("on")
            };
            (setup.bold, setup.italic) = (says("b"), says("i"));
            for p in parts.iter().rev() {
                if let Some(s) = p.kid("tcTxStyle") {
                    setup.color = setup
                        .color
                        .or_else(|| look.color_in(s))
                        .or_else(|| look.color_in(s.kid("fontRef")?));
                }
            }
            let text = cell
                .kid("txBody")
                .map(|b| paragraphs(b, &setup, look, kit))
                .unwrap_or_default();
            let class = kit.class(&css);
            let span = |n: &str, v: usize| {
                if v > 1 {
                    format!(r#" {n}="{v}""#)
                } else {
                    String::new()
                }
            };
            let _ = write!(
                out,
                r#"<td class="{class}"{}{}>{under}{text}</td>"#,
                span("colspan", cs),
                span("rowspan", rs)
            );
        }
        out.push_str("</tr>");
    }
    out.push_str("</table>");
    out
}

pub fn border(l: &Line) -> String {
    let style = if l.strands != draw::Strands::One {
        "double"
    } else if l.dash.is_empty() {
        "solid"
    } else if l.dash[0] <= 1.0 {
        "dotted"
    } else {
        "dashed"
    };
    format!("{}pt {style} {}", r2(l.width), l.color.css())
}

pub fn default_levels() -> Levels {
    Levels(
        super::xml::parse(r#"<x><defPPr><defRPr sz="1800"/></defPPr></x>"#)
            .into_iter()
            .collect(),
    )
}

/// 表格样式：文件里有就用文件里的，没有的认内置的。
fn table_style(id: &str, kit: &Kit) -> Option<El> {
    if let Some(s) = kit
        .pkg
        .as_ref()
        .and_then(|p| p.xml("ppt/tableStyles.xml"))
        .and_then(|x| {
            x.all("tblStyle")
                .find(|s| s.at("styleId") == Some(id))
                .cloned()
        })
    {
        return Some(s);
    }
    super::tablestyles::built_in(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_keep_what_they_say() {
        let of = |attrs: &str| crate::office::xml::parse(&format!("<cNvPr {attrs}/>")).unwrap();
        let p = of(r#"descr=" 湖 " title="标题""#);
        assert_eq!(said(&p), Some("湖"));
        assert_eq!(said(&of(r#"descr=" " title="标题""#)), Some("标题"));
        assert_eq!(said(&of(r#"name="图片 1""#)), None);

        let shadowed = r#"<svg class="g" a></svg><svg class="g" b><path/></svg>"#;
        assert_eq!(
            tell(shadowed.into(), Some("“湖” \"a\"<b>")),
            "<svg class=\"g\" a></svg><svg class=\"g\" role=\"img\" aria-label=\"“湖” &quot;a&quot;&lt;b&gt;\" b><path/></svg>"
        );
        assert_eq!(tell(shadowed.into(), None), shadowed);
        assert_eq!(tell("<p>字</p>".into(), Some("湖")), "<p>字</p>");
    }

    /// 上下翻过的形状，字转半圈、留白跟着换边；写着“保持正立”的，把形状转的转回来。
    #[test]
    fn text_turns_with_its_shape_unless_told_not_to() {
        let of = |body: &str, pose| {
            let b = crate::office::xml::parse(body).unwrap();
            text_box("字", 100.0, 50.0, [0.0; 4], &[b], pose, true)
        };
        let plain = r#"<bodyPr lIns="127000" tIns="0" rIns="0" bIns="0"/>"#;
        let up = r#"<bodyPr upright="1" lIns="0" tIns="0" rIns="0" bIns="0"/>"#;
        let s = of(plain, (30.0, false));
        assert!(s.contains("left:10pt;") && !s.contains("rotate"), "{s}");
        let s = of(plain, (0.0, true));
        assert!(
            s.contains("left:0pt;") && s.contains("rotate(180deg)"),
            "{s}"
        );
        let s = of(up, (30.0, true));
        assert!(
            s.contains("width:100pt") && s.contains("rotate(-30deg)"),
            "{s}"
        );
        let s = of(up, (90.0, false));
        assert!(
            s.contains("left:25pt;top:-25pt;width:50pt;height:100pt"),
            "{s}"
        );
    }
}
