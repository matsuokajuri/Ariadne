//! 文字和演示：换写成不打包的 OpenDocument。

pub mod art;
mod pages;

use std::collections::HashMap;
use std::fmt::Write;

use super::super::xml::{El, Node, escape};
use super::{Fill, Uof, attr, fill, ink, on, rule};

/// 中文文档一行的高度和一个字的宽度，按五号字算。
const LINE: f64 = 15.6;
const LETTER: f64 = 10.5;

const NAMES: [(&str, &str); 9] = [
    ("office", "office"),
    ("style", "style"),
    ("text", "text"),
    ("table", "table"),
    ("draw", "drawing"),
    ("presentation", "presentation"),
    ("fo", "xsl-fo-compatible"),
    ("svg", "svg-compatible"),
    ("number", "datastyle"),
];

/// 换写成 OpenDocument 的原文，和没能换过来、要告诉用户的。
pub fn write(u: &Uof<'_>) -> Option<(String, Vec<String>)> {
    let mut f = Flat::new(u);
    let (kind, body) = if let Some(e) = u.root.kid("文字处理") {
        f.gather(e);
        let mut out = String::new();
        f.blocks(&e.kid("主体")?.kids, &mut out);
        ("text", out)
    } else {
        f.show = true;
        ("presentation", f.slides(u.root.kid("演示文稿")?)?)
    };
    f.common();
    let mut s = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?><office:document");
    for (p, long) in NAMES {
        let _ = write!(
            s,
            " xmlns:{p}=\"urn:oasis:names:tc:opendocument:xmlns:{long}:1.0\""
        );
    }
    let _ = write!(
        s,
        " xmlns:xlink=\"http://www.w3.org/1999/xlink\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" office:mimetype=\"application/vnd.oasis.opendocument.{kind}\"><office:styles>{}</office:styles><office:automatic-styles>{}</office:automatic-styles><office:master-styles>{}</office:master-styles><office:body><office:{kind}>",
        f.named, f.auto, f.masters
    );
    if !f.changed.is_empty() {
        let _ = write!(
            s,
            "<text:tracked-changes>{}</text:tracked-changes>",
            f.changed
        );
    }
    let _ = write!(s, "{body}</office:{kind}></office:body></office:document>");
    let mut lacks = Vec::new();
    if f.mixed {
        lacks.push(t!("部分填充图案显示为纯色").to_owned());
    }
    if f.plain {
        lacks.push(t!("部分图形的形状无法识别，显示为矩形").to_owned());
    }
    if f.missed > 0 {
        let n = f.missed;
        lacks.push(tf!("{n} 个嵌入对象未显示", n));
    }
    Some((s, lacks))
}

/// 打开着的一处修订。
struct Change {
    id: String,
    gone: bool,
    /// 删去的字先放在这里。
    text: String,
}

/// 批注：谁、什么时候、写好的段落。
struct Remark<'a> {
    who: String,
    when: &'a str,
    body: &'a El,
}

struct Flat<'a, 'u> {
    u: &'u Uof<'a>,
    named: String,
    auto: String,
    masters: String,
    count: usize,
    /// 正在写演示文稿。
    show: bool,
    /// 同样的字只写一个样式。
    known: HashMap<String, String>,
    /// 编号的级别从 0 数起的。
    zero: HashMap<&'a str, bool>,
    people: HashMap<&'a str, &'a str>,
    remarks: HashMap<&'a str, Remark<'a>>,
    revisions: HashMap<&'a str, (&'a str, &'a str)>,
    /// 下一块要从哪张版面开始；下一段要另起一页、一栏。
    page: Option<String>,
    turn: Option<&'static str>,
    first: Option<f64>,
    /// 正在哪个链接、哪处修订、哪个域里面。
    link: Option<(String, String)>,
    change: Option<Change>,
    field: Option<bool>,
    changed: String,
    mixed: bool,
    plain: bool,
    missed: usize,
    depth: usize,
}

impl<'a, 'u> Flat<'a, 'u> {
    fn new(u: &'u Uof<'a>) -> Flat<'a, 'u> {
        Flat {
            u,
            named: String::new(),
            auto: String::new(),
            masters: String::new(),
            count: 0,
            show: false,
            known: HashMap::new(),
            zero: HashMap::new(),
            people: HashMap::new(),
            remarks: HashMap::new(),
            revisions: HashMap::new(),
            page: None,
            turn: None,
            first: None,
            link: None,
            change: None,
            field: None,
            changed: String::new(),
            mixed: false,
            plain: false,
            missed: 0,
            depth: 0,
        }
    }

    fn next(&mut self, kind: &str) -> String {
        self.count += 1;
        format!("{kind}{}", self.count)
    }

    /// 谁写的、批注和修订。
    fn gather(&mut self, e: &'a El) {
        let Some(rules) = e.kid("公用处理规则") else {
            return;
        };
        for k in rules.kid("用户集").iter().flat_map(|s| s.all("用户")) {
            if let (Some(id), Some(n)) = (k.at("标识符"), k.at("姓名")) {
                self.people.insert(id, n);
            }
        }
        let who = |m: &Self, e: &'a El| -> &'a str {
            let id = e.at("作者").unwrap_or("");
            m.people.get(id).copied().unwrap_or(id)
        };
        for k in rules.kid("批注集").iter().flat_map(|s| s.all("批注")) {
            if let Some(id) = k.at("区域引用") {
                let r = Remark {
                    who: who(self, k).to_owned(),
                    when: k.at("日期").unwrap_or(""),
                    body: k,
                };
                self.remarks.insert(id, r);
            }
        }
        for k in rules
            .kid("修订信息集")
            .iter()
            .flat_map(|s| s.all("修订信息"))
        {
            if let Some(id) = k.at("标识符") {
                let v = (who(self, k), k.at("日期").unwrap_or(""));
                self.revisions.insert(id, v);
            }
        }
    }

    // ---- 样式 ----

    /// 各种公用的式样，写在最后：演示文稿有的式样在别处。
    fn common(&mut self) {
        let u = self.u;
        let mut o =
            String::from("<style:default-style style:family=\"paragraph\"><style:text-properties");
        let size = if self.show { "18pt" } else { "10.5pt" };
        attr(&mut o, "fo:font-size", size);
        for (n, f) in ["fo:font-family", "style:font-family-asian"]
            .iter()
            .zip(u.faces)
        {
            if let Some(f) = f {
                attr(&mut o, n, f);
            }
        }
        o.push_str("/></style:default-style>");
        let mut paras = Vec::new();
        u.root.find_all("段落式样", &mut paras);
        for s in paras {
            let Some(id) = s.at("标识符") else {
                continue;
            };
            o.push_str("<style:style style:family=\"paragraph\"");
            attr(&mut o, "style:name", &format!("P-{id}"));
            if let Some(n) = s.at("名称") {
                attr(&mut o, "style:display-name", n);
            }
            if let Some(b) = s.at("基式样引用").filter(|b| *b != id) {
                attr(&mut o, "style:parent-style-name", &format!("P-{b}"));
            }
            let (para, text) = (self.para(s), self.own_letters(s));
            let _ = write!(o, ">{para}<style:text-properties{text}/></style:style>");
        }
        for s in u.styles("句式样") {
            let Some(id) = s.at("标识符") else {
                continue;
            };
            o.push_str("<style:style style:family=\"text\"");
            attr(&mut o, "style:name", &format!("T-{id}"));
            if let Some(b) = s.at("基式样引用").filter(|b| *b != id) {
                attr(&mut o, "style:parent-style-name", &format!("T-{b}"));
            }
            let text = self.letters(s);
            let _ = write!(o, "><style:text-properties{text}/></style:style>");
        }
        for k in u.styles("自动编号集").flat_map(|s| s.all("自动编号")) {
            if let Some(id) = k.at("标识符") {
                self.list(id, k, &mut o);
            }
        }
        self.named.push_str(&o);
    }

    /// 段落式样里写的字的属性：单独一层，或者直接写着。
    fn own_letters(&mut self, s: &El) -> String {
        match s.kid("句属性") {
            Some(k) => self.letters(k),
            None => self.letters(s),
        }
    }

    /// 字的属性。
    fn letters(&mut self, e: &Node) -> String {
        let mut o = String::new();
        if let Some(f) = e.kid("字体") {
            let size = f
                .num("字号")
                .filter(|s| *s > 0.0)
                .map(|s| format!("{s}pt"))
                .or_else(|| f.num("相对字号").map(|s| format!("{s}%")));
            if let Some(s) = size {
                attr(&mut o, "fo:font-size", &s);
            }
            match f.at("颜色") {
                Some("auto") => attr(&mut o, "style:use-window-font-color", "true"),
                Some(c) => {
                    if let Some(c) = ink(c) {
                        attr(&mut o, "fo:color", &format!("#{c}"));
                    }
                }
                None => {}
            }
            for (n, k) in [
                ("fo:font-family", "西文字体引用"),
                ("style:font-family-asian", "中文字体引用"),
                ("style:font-family-complex", "特殊字体引用"),
            ] {
                if let Some(id) = f.at(k).filter(|k| !k.is_empty()) {
                    attr(&mut o, n, &self.u.font(id));
                }
            }
        }
        for (k, n, yes, no) in [
            ("粗体", "fo:font-weight", "bold", "normal"),
            ("斜体", "fo:font-style", "italic", "normal"),
            ("隐藏文字", "text:display", "none", "true"),
            ("空心", "style:text-outline", "true", "false"),
            ("阴影", "fo:text-shadow", "1pt 1pt", "none"),
        ] {
            if let Some(v) = on(e, k) {
                attr(&mut o, n, if v { yes } else { no });
            }
        }
        if let Some(l) = e.kid("下划线") {
            underline(l, &mut o);
        }
        if let Some(l) = e.kid("删除线") {
            let kind = match l.at("类型").unwrap_or("single") {
                "none" => "none",
                "double" => "double",
                _ => "single",
            };
            let style = if kind == "none" { "none" } else { "solid" };
            attr(&mut o, "style:text-line-through-style", style);
            attr(&mut o, "style:text-line-through-type", kind);
        }
        if let Some(c) = e.kid("突出显示").and_then(|h| h.at("颜色")).and_then(ink) {
            attr(&mut o, "fo:background-color", &format!("#{c}"));
        } else if let Some(f) = e.kid("填充")
            && let Some(c) = self.flat_color(f)
        {
            attr(&mut o, "fo:background-color", &format!("#{c}"));
        }
        if let Some(p) = e.kid("位置").map(|p| p.words()) {
            let mut v = p.split_whitespace();
            let v = match (v.next(), v.next()) {
                (Some(k @ ("super" | "sub")), _) => format!("{k} 58%"),
                (Some(k), s) => match k.trim_end_matches('%').parse::<f64>() {
                    Ok(k) => {
                        let s = s.and_then(|s| s.trim_end_matches('%').parse::<f64>().ok());
                        format!("{k}% {}%", s.unwrap_or(100.0))
                    }
                    Err(_) => String::new(),
                },
                _ => String::new(),
            };
            if !v.is_empty() {
                attr(&mut o, "style:text-position", &v);
            }
        }
        match e.kid("醒目字体").and_then(|k| k.at("类型")) {
            Some("small-caps") => attr(&mut o, "fo:font-variant", "small-caps"),
            Some(k @ ("uppercase" | "lowercase")) => attr(&mut o, "fo:text-transform", k),
            Some("capital") => attr(&mut o, "fo:text-transform", "capitalize"),
            _ => {}
        }
        if let Some(v) = self.u.inside(e, "字符间距").filter(|v| v.abs() < 200.0) {
            attr(&mut o, "fo:letter-spacing", &format!("{v}pt"));
        }
        let wide = e
            .kid("缩放")
            .and_then(|s| s.words().trim().parse::<f64>().ok());
        if let Some(v) = wide.filter(|v| (1.0..=600.0).contains(v)) {
            attr(&mut o, "style:text-scale", &format!("{v}%"));
        }
        match e.kid("着重号").and_then(|k| k.at("类型")) {
            None | Some("none") => {}
            Some(k) if k.contains("circle") => {
                attr(&mut o, "style:text-emphasize", "circle above");
            }
            Some(k) if k.contains("comma") || k.contains("accent") => {
                attr(&mut o, "style:text-emphasize", "accent above");
            }
            Some(_) => attr(&mut o, "style:text-emphasize", "dot below"),
        }
        match e.kid("浮雕").and_then(|k| k.at("类型")) {
            Some("emboss") => attr(&mut o, "style:font-relief", "embossed"),
            Some("engrave") => attr(&mut o, "style:font-relief", "engraved"),
            _ => {}
        }
        // 字的边框四边一样。
        let edge = e.kid("边框").and_then(|b| {
            let side = b.kids.iter().find(|k| !k.name.is_empty());
            rule(self.u, side.unwrap_or(b))
        });
        if let Some(r) = edge {
            attr(&mut o, "fo:border", &line(&r));
        }
        o
    }

    /// 只能是一种颜色的地方：花纹取底色。
    fn flat_color(&mut self, e: &El) -> Option<String> {
        match fill(e)? {
            Fill::Plain(c) => Some(c),
            Fill::Pattern(front, back) => {
                self.mixed = true;
                Some(back.unwrap_or(front))
            }
            _ => None,
        }
    }

    /// 四边的线和线到字的距离。
    fn edges(&self, b: &Node, o: &mut String) {
        for (k, side) in [
            ("左", "left"),
            ("右", "right"),
            ("上", "top"),
            ("下", "bottom"),
        ] {
            let Some(e) = b.kid(k) else { continue };
            let v = rule(self.u, e).map_or_else(|| "none".to_owned(), |r| line(&r));
            attr(o, &format!("fo:border-{side}"), &v);
            if let Some(p) = self.u.at(e, "边距").filter(|p| (0.0..100.0).contains(p)) {
                attr(o, &format!("fo:padding-{side}"), &format!("{p}pt"));
            }
        }
    }

    /// 段落的属性，连同外面的元素。
    fn para(&mut self, e: &Node) -> String {
        let u = self.u;
        let mut o = String::from("<style:paragraph-properties");
        if let Some(a) = e.kid("对齐") {
            let way = match a.at("水平对齐").unwrap_or("") {
                "left" | "start" => "start",
                "right" | "end" => "end",
                "center" => "center",
                "justified" | "justify" => "justify",
                "distributed" => {
                    attr(&mut o, "fo:text-align-last", "justify");
                    "justify"
                }
                _ => "",
            };
            if !way.is_empty() {
                attr(&mut o, "fo:text-align", way);
            }
            let up = match a.at("文字对齐").unwrap_or("") {
                "base" => "baseline",
                "top" => "top",
                "center" => "middle",
                "bottom" => "bottom",
                _ => "",
            };
            if !up.is_empty() {
                attr(&mut o, "style:vertical-align", up);
            }
        }
        if let Some(i) = e.kid("缩进") {
            // “首行两字”的字，是这一段的字号。
            let letter = self.letter(e);
            for (k, n) in [
                ("左", "fo:margin-left"),
                ("右", "fo:margin-right"),
                ("首行", "fo:text-indent"),
            ] {
                if let Some(v) = i.kid(k).and_then(|k| self.either(k, letter)) {
                    attr(&mut o, n, &format!("{v}pt"));
                }
            }
        }
        if let Some(l) = e.kid("行距")
            && let Some(v) = l.num("值").filter(|v| *v > 0.0)
        {
            match l.at("类型").unwrap_or("") {
                "multi-lines" => attr(&mut o, "fo:line-height", &format!("{}%", v * 100.0)),
                "fixed" => attr(&mut o, "fo:line-height", &format!("{}pt", near(u, v))),
                "at-least" => {
                    let v = format!("{}pt", near(u, v));
                    attr(&mut o, "style:line-height-at-least", &v);
                }
                "line-space" => {
                    attr(&mut o, "style:line-spacing", &format!("{}pt", near(u, v)));
                }
                _ => {}
            }
        }
        if let Some(i) = e.kid("段间距") {
            for (k, n) in [("段前距", "fo:margin-top"), ("段后距", "fo:margin-bottom")] {
                if let Some(v) = i.kid(k).and_then(|k| self.either(k, LINE)) {
                    attr(&mut o, n, &format!("{v}pt"));
                }
            }
        }
        for (k, n, yes, no) in [
            ("段中不分页", "fo:keep-together", "always", "auto"),
            ("与下段同页", "fo:keep-with-next", "always", "auto"),
            ("段前分页", "fo:break-before", "page", "auto"),
        ] {
            if let Some(v) = on(e, k) {
                attr(&mut o, n, if v { yes } else { no });
            }
        }
        if let Some(b) = e.kid("边框") {
            self.edges(b, &mut o);
        }
        if let Some(c) = e.kid("填充").and_then(|f| self.flat_color(f)) {
            attr(&mut o, "fo:background-color", &format!("#{c}"));
        }
        o.push('>');
        let stops: Vec<&El> = e
            .kid("制表位设置")
            .iter()
            .flat_map(|t| t.all("制表位"))
            .collect();
        if !stops.is_empty() {
            o.push_str("<style:tab-stops>");
            for t in stops {
                let Some(at) = u.at(t, "位置") else {
                    continue;
                };
                o.push_str("<style:tab-stop");
                attr(&mut o, "style:position", &format!("{at}pt"));
                match t.at("类型") {
                    Some("decimal") => {
                        attr(&mut o, "style:type", "char");
                        attr(&mut o, "style:char", t.at("制表位字符").unwrap_or("."));
                    }
                    Some(k @ ("right" | "center")) => attr(&mut o, "style:type", k),
                    _ => {}
                }
                if let Some(c) = t.at("前导符").filter(|c| !c.trim().is_empty()) {
                    attr(&mut o, "style:leader-style", "solid");
                    attr(&mut o, "style:leader-text", c);
                }
                o.push_str("/>");
            }
            o.push_str("</style:tab-stops>");
        }
        if let Some(d) = e.kid("首字下沉")
            && let Some(n) = d.num("行数").filter(|n| *n > 1.0)
        {
            let _ = write!(
                o,
                "<style:drop-cap style:lines=\"{n}\" style:length=\"{}\" style:distance=\"{}pt\"/>",
                d.num("字符数").unwrap_or(1.0),
                u.at(d, "间距").unwrap_or(0.0)
            );
        }
        o.push_str("</style:paragraph-properties>");
        o
    }

    /// 一段的字号：自己写的、式样里的、默认式样的。
    fn letter(&self, e: &Node) -> f64 {
        let own = |s: &Node| s.down("句属性/字体")?.num("字号").filter(|v| *v > 0.0);
        if let Some(v) = own(e) {
            return v;
        }
        let find = |id: &str| {
            let hit = |s: &&El| s.at("标识符") == Some(id);
            self.u.styles("段落式样").find(hit)
        };
        let mut at = e.at("式样引用").or(e.at("基式样引用")).and_then(find);
        for _ in 0..20 {
            let Some(s) = at else { break };
            if let Some(v) = own(s) {
                return v;
            }
            at = s.at("基式样引用").and_then(find);
        }
        let usual = |s: &&El| s.at("类型") == Some("default");
        let usual = self.u.styles("段落式样").find(usual);
        usual.and_then(|s| own(s)).unwrap_or(LETTER)
    }

    /// 写成绝对的长度，或者几个字、几行。
    fn either(&self, e: &El, one: f64) -> Option<f64> {
        let get = |names: [&str; 2]| names.iter().find_map(|n| e.kid(n));
        let v = match get(["绝对", "绝对值"]) {
            Some(k) => self.u.at(k, "值"),
            None => get(["相对", "相对值"])?.num("值").map(|v| v * one),
        }?;
        (v.abs() < 3000.0).then_some(v)
    }

    /// 一种编号。
    fn list(&mut self, id: &'a str, e: &'a El, o: &mut String) {
        let zero = zero(e);
        let _ = write!(o, "<text:list-style");
        attr(o, "style:name", &format!("L-{id}"));
        o.push('>');
        for l in e.all("级别") {
            let level = l.num("级别值").unwrap_or(1.0) + if zero { 1.0 } else { 0.0 };
            let level = level.clamp(1.0, 10.0);
            let words = |n: &str| l.kid(n).map(|k| k.words());
            let sign = words("项目符号").filter(|s| !s.is_empty());
            let image = l
                .kid("图片符号引用")
                .and_then(|k| self.u.thing(k.words().trim()));
            let tag = match (&sign, &image) {
                (_, Some(_)) => "image",
                (Some(_), _) => "bullet",
                _ => "number",
            };
            let _ = write!(o, "<text:list-level-style-{tag} text:level=\"{level}\"");
            if let Some(s) = sign.as_ref().filter(|_| image.is_none()) {
                attr(o, "text:bullet-char", s);
            }
            if tag == "number" {
                let kind = words("编号格式").unwrap_or_default();
                attr(o, "style:num-format", count(kind.trim()));
                // `第%1章`、`%1.%2.`：用到了前面几级。
                let how = words("编号格式表示").unwrap_or_else(|| format!("%{level}."));
                let marks: Vec<usize> = how
                    .char_indices()
                    .filter(|(i, c)| {
                        *c == '%' && how[i + 1..].starts_with(|c: char| c.is_ascii_digit())
                    })
                    .map(|(i, _)| i)
                    .collect();
                if let (Some(a), Some(z)) = (marks.first(), marks.last()) {
                    attr(o, "style:num-prefix", &how[..*a]);
                    attr(o, "style:num-suffix", &how[z + 2..]);
                    attr(o, "text:display-levels", &marks.len().to_string());
                }
                if let Some(n) = words("起始编号").and_then(|s| s.trim().parse::<u32>().ok()) {
                    attr(o, "text:start-value", &n.to_string());
                }
            }
            o.push_str("><style:list-level-properties text:list-level-position-and-space-mode=\"label-alignment\"");
            if image.is_some() {
                attr(o, "fo:width", "12pt");
                attr(o, "fo:height", "12pt");
            }
            let get = |n: &str| l.kid("缩进")?.kid(n).and_then(|k| self.either(k, LETTER));
            let _ = write!(
                o,
                "><style:list-level-label-alignment text:label-followed-by=\"{}\" fo:margin-left=\"{}pt\" fo:text-indent=\"{}pt\"/></style:list-level-properties>",
                match l.at("尾随字符") {
                    Some("space") => "space",
                    Some("none") => "nothing",
                    _ => "listtab",
                },
                get("左").unwrap_or(21.0 * level),
                get("首行").unwrap_or(-21.0)
            );
            if let Some((b, _)) = &image {
                use base64::Engine;
                let b = base64::engine::general_purpose::STANDARD.encode(b);
                let _ = write!(o, "<office:binary-data>{b}</office:binary-data>");
            } else if let Some(f) = l.kid("符号字体") {
                let look = self.letters(&Node {
                    kids: match f.kid("字体") {
                        Some(_) => f.kids.clone(),
                        None => vec![
                            Node {
                                name: "字体".into(),
                                ..(**f).clone()
                            }
                            .into(),
                        ],
                    },
                    ..Node::default()
                });
                let _ = write!(o, "<style:text-properties{look}/>");
            }
            let _ = write!(o, "</text:list-level-style-{tag}>");
        }
        o.push_str("</text:list-style>");
    }

    // ---- 段落 ----

    fn blocks(&mut self, kids: &'a [El], out: &mut String) {
        if self.depth > 60 {
            return;
        }
        self.depth += 1;
        for k in kids {
            match &*k.name {
                "段落" => self.paragraph(k, out),
                "文字表" => self.table(k, out),
                "分节" => self.section(k),
                "逻辑章节" => self.blocks(&k.kids, out),
                _ => {}
            }
        }
        self.depth -= 1;
    }

    fn paragraph(&mut self, e: &'a El, out: &mut String) {
        let own = e.kid("段落属性");
        let base = own.and_then(|p| p.at("式样引用")).or_else(|| self.usual());
        let mut parts = vec![String::new()];
        self.pieces(&e.kids, &mut parts);
        // 最后面的分页符，管的是下一段。
        let mut after = None;
        if parts.len() > 1 && parts.last().is_some_and(String::is_empty) {
            parts.pop();
            after = Some("page");
        }
        let level = self.heading(own, base);
        let number = own.and_then(|p| p.kid("自动编号信息"));
        let many = parts.len();
        for (i, words) in parts.into_iter().enumerate() {
            let turn = if i > 0 {
                Some("page")
            } else {
                self.turn.take()
            };
            let name = self.para_style(own, base, turn, i + 1 < many);
            let tag = if level.is_some() { "h" } else { "p" };
            let mut p = format!("<text:{tag}");
            attr(&mut p, "text:style-name", &name);
            if let Some(l) = level {
                attr(&mut p, "text:outline-level", &l.to_string());
            }
            let _ = write!(p, ">{words}</text:{tag}>");
            match number.filter(|_| i == 0) {
                Some(n) => self.numbered(n, &p, out),
                None => out.push_str(&p),
            }
        }
        self.turn = after;
    }

    /// 没写式样的段落用的：默认的那个。
    fn usual(&self) -> Option<&'a str> {
        let mut all = self.u.styles("段落式样");
        all.find(|s| s.at("类型") == Some("default"))?.at("标识符")
    }

    /// 几级标题：式样的名字写着的，或者大纲级别。
    fn heading(&self, own: Option<&'a El>, base: Option<&'a str>) -> Option<u32> {
        if self.show {
            return None;
        }
        let mut chain: Vec<&El> = own.into_iter().collect();
        let mut id = base;
        while let Some(i) = id.filter(|_| chain.len() < 20) {
            let s = self
                .u
                .styles("段落式样")
                .find(|s| s.at("标识符") == Some(i));
            let Some(s) = s else { break };
            let name = s.at("名称").unwrap_or("").to_lowercase();
            let n = ["标题", "heading"]
                .iter()
                .find_map(|h| name.strip_prefix(h))
                .and_then(|n| n.trim().parse::<u32>().ok());
            if let Some(n) = n.filter(|n| (1..=9).contains(n)) {
                return Some(n);
            }
            chain.push(s);
            id = s.at("基式样引用");
        }
        let level = chain.iter().find_map(|e| e.kid("大纲级别"))?.words();
        // 9 级在 Word 那边的写法里是正文。
        level.trim().parse().ok().filter(|n| (1..=8).contains(n))
    }

    fn para_style(
        &mut self,
        own: Option<&'a El>,
        base: Option<&str>,
        turn: Option<&str>,
        cut: bool,
    ) -> String {
        let mut look = own.map_or_else(
            || "<style:paragraph-properties></style:paragraph-properties>".to_owned(),
            |p| self.para(p),
        );
        let mut more = String::new();
        if let Some(t) = turn {
            // 段落自己写的在前面，去掉。
            look = look.replace(" fo:break-before=\"auto\"", "");
            attr(&mut more, "fo:break-before", t);
        }
        if let Some(n) = self.first.take() {
            attr(&mut more, "style:page-number", &n.to_string());
        }
        if cut {
            attr(&mut more, "fo:margin-bottom", "0pt");
        }
        const TAG: usize = "<style:paragraph-properties".len();
        look.insert_str(TAG, &more);
        if let Some(k) = own.and_then(|p| p.kid("句属性")) {
            let t = self.letters(k);
            let _ = write!(look, "<style:text-properties{t}/>");
        }
        let page = self.page.take();
        let key = format!("{base:?}|{page:?}|{look}");
        if let Some(n) = self.known.get(&key) {
            return n.clone();
        }
        let name = self.next("p");
        let mut o = String::from("<style:style style:family=\"paragraph\"");
        attr(&mut o, "style:name", &name);
        if let Some(b) = base {
            attr(&mut o, "style:parent-style-name", &format!("P-{b}"));
        }
        if let Some(p) = page {
            attr(&mut o, "style:master-page-name", &p);
        }
        let _ = write!(o, ">{look}</style:style>");
        self.auto.push_str(&o);
        self.known.insert(key, name.clone());
        name
    }

    /// 带编号的一段。
    fn numbered(&mut self, n: &'a El, p: &str, out: &mut String) {
        let id = n.at("编号引用").unwrap_or("");
        let zero = *self.zero.entry(id).or_insert_with(|| {
            let mut all = self.u.styles("自动编号集").flat_map(|s| s.all("自动编号"));
            all.find(|k| k.at("标识符") == Some(id)).is_some_and(zero)
        });
        let level = n.num("编号级别").unwrap_or(1.0) + if zero { 1.0 } else { 0.0 };
        let level = level.clamp(1.0, 10.0) as usize;
        let style = format!("L-{id}");
        if !self.show {
            out.push_str("<text:numbered-paragraph");
            attr(out, "text:list-id", id);
            attr(out, "text:style-name", &style);
            let _ = write!(out, " text:level=\"{level}\">{p}</text:numbered-paragraph>");
            return;
        }
        out.push_str("<text:list");
        attr(out, "text:style-name", &style);
        out.push_str(" text:continue-numbering=\"true\">");
        out.push_str(&"<text:list-item><text:list>".repeat(level - 1));
        let _ = write!(out, "<text:list-item>{p}</text:list-item></text:list>");
        out.push_str(&"</text:list-item></text:list>".repeat(level - 1));
    }

    /// 段落里的一样样东西，写进最后一截；遇到分页符另起一截。
    fn pieces(&mut self, kids: &'a [El], out: &mut Vec<String>) {
        for k in kids {
            if &*k.name == "句" {
                self.sentence(k, out);
            } else {
                self.piece(k, None, out);
            }
        }
    }

    fn sentence(&mut self, e: &'a El, out: &mut Vec<String>) {
        let own = e.kid("句属性");
        let look = own.map(|p| self.letters(p)).unwrap_or_default();
        let base = own.and_then(|p| p.at("式样引用"));
        let mut style = None;
        if !look.is_empty() || base.is_some() {
            let key = format!("t{base:?}|{look}");
            let name = match self.known.get(&key) {
                Some(n) => n.clone(),
                None => {
                    let name = self.next("t");
                    let mut o = String::from("<style:style style:family=\"text\"");
                    attr(&mut o, "style:name", &name);
                    if let Some(b) = base {
                        attr(&mut o, "style:parent-style-name", &format!("T-{b}"));
                    }
                    let _ = write!(o, "><style:text-properties{look}/></style:style>");
                    self.auto.push_str(&o);
                    self.known.insert(key, name.clone());
                    name
                }
            };
            style = Some(name);
        }
        for k in &e.kids {
            self.piece(k, style.as_deref(), out);
        }
    }

    /// 往最后一截里加一点：套上字的样子和链接；正在删去的放到别处。
    fn add(&mut self, style: Option<&str>, what: &str, out: &mut [String]) {
        if self.field == Some(true) {
            return;
        }
        let mut s = String::new();
        if let Some((to, tip)) = &self.link {
            s.push_str("<text:a xlink:type=\"simple\"");
            attr(&mut s, "xlink:href", to);
            if !tip.is_empty() {
                attr(&mut s, "office:title", tip);
            }
            s.push('>');
        }
        if let Some(n) = style {
            let _ = write!(s, "<text:span text:style-name=\"{n}\">{what}</text:span>");
        } else {
            s.push_str(what);
        }
        if self.link.is_some() {
            s.push_str("</text:a>");
        }
        match &mut self.change {
            Some(c) if c.gone => c.text.push_str(&s),
            _ => {
                if let Some(last) = out.last_mut() {
                    last.push_str(&s);
                }
            }
        }
    }

    fn piece(&mut self, k: &'a El, style: Option<&str>, out: &mut Vec<String>) {
        match &*k.name {
            "文本串" => self.add(style, &text(&k.words()), out),
            "换行符" => self.add(style, "<text:line-break/>", out),
            "制表符" => self.add(style, "<text:tab/>", out),
            "空格符" => {
                let n = k.num("个数").unwrap_or(1.0).clamp(1.0, 2000.0);
                self.add(style, &format!("<text:s text:c=\"{n}\"/>"), out);
            }
            "分页符" if !self.show => out.push(String::new()),
            "区域开始" => self.region(k, out),
            "区域结束" => {
                let id = k.at("标识符引用").unwrap_or("");
                if self.u.links.contains_key(id) {
                    self.link = None;
                }
            }
            "域开始" => {
                let tag = match k.at("类型").unwrap_or("").to_lowercase().as_str() {
                    "page" | "pagenumber" => "page-number",
                    "numpages" | "pagecount" => "page-count",
                    // 别的照保存的结果显示。
                    _ => {
                        self.field = Some(false);
                        return;
                    }
                };
                self.add(style, &format!("<text:{tag}>1</text:{tag}>"), out);
                self.field = Some(true);
            }
            "域结束" => self.field = None,
            "脚注" | "尾注" => {
                let (page, link) = (self.page.take(), self.link.take());
                let mut body = String::new();
                self.blocks(&k.kids, &mut body);
                (self.page, self.link) = (page, link);
                let kind = if k.is("尾注") {
                    "endnote"
                } else {
                    "footnote"
                };
                let mut s = format!("<text:note text:note-class=\"{kind}\"");
                attr(&mut s, "text:id", &self.next("n"));
                s.push_str("><text:note-citation");
                if let Some(m) = k.at("引文体").filter(|m| !m.trim().is_empty()) {
                    attr(&mut s, "text:label", m);
                }
                let _ = write!(s, "/><text:note-body>{body}</text:note-body></text:note>");
                self.add(None, &s, out);
            }
            "锚点" => {
                let s = self.anchored(k);
                self.add(style, &s, out);
            }
            "修订开始" => self.revise(k, out),
            "修订结束" => self.revised(out),
            _ => {}
        }
    }

    /// 书签、链接、批注从这里开始。
    fn region(&mut self, k: &'a El, out: &mut [String]) {
        let id = k.at("标识符").unwrap_or("");
        if let Some(l) = self.u.links.get(id) {
            self.link = Some((l.to.clone(), l.tip.clone()));
            return;
        }
        let kind = k.at("类型").unwrap_or("bookmark");
        if let Some(r) = self.remarks.get(id) {
            let (who, when, body) = (r.who.clone(), r.when, r.body);
            let mut text = String::new();
            let kept = (self.page.take(), self.link.take());
            self.blocks(&body.kids, &mut text);
            (self.page, self.link) = kept;
            let s = format!(
                "<office:annotation><dc:creator>{}</dc:creator><dc:date>{}</dc:date>{text}</office:annotation>",
                escape(&who),
                escape(when)
            );
            self.add(None, &s, out);
        } else if kind == "bookmark"
            && let Some(n) = k.at("名称").or(Some(id)).filter(|n| !n.is_empty())
        {
            let mut s = String::from("<text:bookmark");
            attr(&mut s, "text:name", n);
            s.push_str("/>");
            self.add(None, &s, out);
        }
    }

    fn revise(&mut self, k: &El, out: &mut [String]) {
        let gone = match k.at("类型").unwrap_or("") {
            "delete" => true,
            "insert" => false,
            _ => return,
        };
        self.revised(out);
        let id = self.next("c");
        if !gone {
            self.add(
                None,
                &format!("<text:change-start text:change-id=\"{id}\"/>"),
                out,
            );
        }
        let by = k.at("修订信息引用").unwrap_or("");
        let (who, when) = self.revisions.get(by).copied().unwrap_or_default();
        let tag = if gone { "deletion" } else { "insertion" };
        let _ = write!(
            self.changed,
            "<text:changed-region text:id=\"{id}\"><text:{tag}><office:change-info><dc:creator>{}</dc:creator><dc:date>{}</dc:date></office:change-info>",
            escape(who),
            escape(when)
        );
        if !gone {
            self.changed
                .push_str("</text:insertion></text:changed-region>");
        }
        self.change = Some(Change {
            id,
            gone,
            text: String::new(),
        });
    }

    fn revised(&mut self, out: &mut [String]) {
        let Some(c) = self.change.take() else { return };
        let tag = if c.gone {
            let _ = write!(
                self.changed,
                "<text:p>{}</text:p></text:deletion></text:changed-region>",
                c.text
            );
            "change"
        } else {
            "change-end"
        };
        self.add(
            None,
            &format!("<text:{tag} text:change-id=\"{}\"/>", c.id),
            out,
        );
    }

    // ---- 表格 ----

    fn table(&mut self, e: &'a El, out: &mut String) {
        let u = self.u;
        let own = e.kid("文字表属性");
        // 自己写的在前，式样一级级往上。
        let mut looks: Vec<&'a El> = own.into_iter().collect();
        let mut id = own.and_then(|p| p.at("式样引用"));
        while let Some(i) = id.filter(|_| looks.len() < 20) {
            let s = u.styles("文字表式样").find(|s| s.at("标识符") == Some(i));
            let Some(s) = s else { break };
            looks.push(s.kid("文字表属性").unwrap_or(s));
            id = s.at("基式样引用");
        }
        let look = |n: &str| looks.iter().find_map(|l| l.kid(n));
        let rows: Vec<&'a El> = e.all("行").collect();
        let span = |c: &El| {
            let v = c.kid("单元格属性").and_then(|p| p.kid("跨列")?.num("值"));
            v.unwrap_or(1.0).clamp(1.0, 1000.0) as usize
        };
        let mut wide: Vec<f64> = look("列宽集")
            .iter()
            .flat_map(|c| c.all("列宽"))
            .filter_map(|c| u.length(&c.words()))
            .collect();
        let most = |r: &&&'a El| r.all("单元格").map(span).sum::<usize>();
        let many = rows.iter().map(|r| most(&r)).max().unwrap_or(0).min(2000);
        if wide.len() < many {
            // 没写列宽的，看格子最多的那一行。
            let row = rows.iter().max_by_key(most);
            let cells = row.iter().flat_map(|r| r.all("单元格"));
            wide = cells
                .flat_map(|c| {
                    let w = c.down("单元格属性/宽度");
                    let w = w.and_then(|w| u.at(w, "绝对值")).unwrap_or(0.0);
                    vec![w / span(c) as f64; span(c)]
                })
                .collect();
        }
        let whole = look("宽度").and_then(|w| u.at(w, "绝对宽度"));
        let part = look("宽度").and_then(|w| w.num("相对宽度"));
        let name = self.next("b");
        let mut s = format!("<style:style style:family=\"table\" style:name=\"{name}\"");
        if let Some(p) = self.page.take() {
            attr(&mut s, "style:master-page-name", &p);
        }
        s.push_str("><style:table-properties");
        let sum: f64 = wide.iter().sum();
        if let Some(w) = whole.or(Some(sum)).filter(|w| *w > 1.0) {
            attr(&mut s, "style:width", &format!("{w}pt"));
        }
        if let Some(p) = part.filter(|p| (1.0..=100.0).contains(p)) {
            attr(&mut s, "style:rel-width", &format!("{p}%"));
        }
        let way = look("对齐").map(|a| a.words()).unwrap_or_default();
        let way = match way.trim() {
            w @ ("center" | "right" | "left") => w,
            _ => "left",
        };
        attr(&mut s, "table:align", way);
        if let Some(l) = look("左缩进").and_then(|l| u.length(&l.words())) {
            attr(&mut s, "fo:margin-left", &format!("{l}pt"));
        }
        if self.turn.take().is_some() {
            attr(&mut s, "fo:break-before", "page");
        }
        if let Some(c) = look("填充").and_then(|f| self.flat_color(f)) {
            attr(&mut s, "fo:background-color", &format!("#{c}"));
        }
        s.push_str("/></style:style>");
        self.auto.push_str(&s);
        let _ = write!(out, "<table:table table:style-name=\"{name}\">");
        for w in &wide {
            if *w > 0.5 {
                let key = format!("k{w}");
                let known = self.known.get(&key).cloned();
                let n = known.unwrap_or_else(|| {
                    let n = self.next("k");
                    let _ = write!(self.auto, "<style:style style:family=\"table-column\" style:name=\"{n}\"><style:table-column-properties style:column-width=\"{w}pt\"/></style:style>");
                    self.known.insert(key, n.clone());
                    n
                });
                let _ = write!(out, "<table:table-column table:style-name=\"{n}\"/>");
            } else {
                out.push_str("<table:table-column/>");
            }
        }
        let head = rows
            .iter()
            .take_while(|r| {
                let p = r.kid("表行属性");
                p.and_then(|p| on(p, "表头行")) == Some(true)
            })
            .count();
        let frame = look("边框");
        let pad = look("默认单元格边距");
        // 上面跨下来的格子在每一列还占几行。
        let mut held = vec![0usize; many + 1];
        for (i, r) in rows.iter().enumerate() {
            if i == 0 && head > 0 {
                out.push_str("<table:table-header-rows>");
            }
            self.row(r, many, &mut held, (frame, pad), &span, out);
            if head > 0 && i + 1 == head {
                out.push_str("</table:table-header-rows>");
            }
        }
        out.push_str("</table:table>");
    }

    fn row(
        &mut self,
        r: &'a El,
        many: usize,
        held: &mut [usize],
        (frame, pad): (Option<&El>, Option<&El>),
        span: &dyn Fn(&El) -> usize,
        out: &mut String,
    ) {
        let u = self.u;
        let mut look = String::new();
        if let Some(p) = r.kid("表行属性") {
            if let Some(h) = p.kid("高度") {
                if let Some(v) = u.at(h, "固定值") {
                    attr(&mut look, "style:row-height", &format!("{v}pt"));
                } else if let Some(v) = u.at(h, "最小值") {
                    attr(&mut look, "style:min-row-height", &format!("{v}pt"));
                }
            }
            if on(p, "跨页") == Some(false) {
                attr(&mut look, "fo:keep-together", "always");
            }
        }
        out.push_str("<table:table-row");
        if !look.is_empty() {
            let n = self.next("r");
            let _ = write!(
                self.auto,
                "<style:style style:family=\"table-row\" style:name=\"{n}\"><style:table-row-properties{look}/></style:style>"
            );
            attr(out, "table:style-name", &n);
        }
        out.push('>');
        // 有的软件给被盖住的位置也写一个空格子。
        let cells: Vec<&'a El> = r.all("单元格").collect();
        let filled =
            cells.iter().map(|c| span(c)).sum::<usize>() >= many && held.iter().any(|h| *h > 0);
        let mut at = 0;
        let covered = "<table:covered-table-cell/>";
        for c in cells {
            let wide = span(c);
            if filled {
                if held.get(at).is_some_and(|h| *h > 0) {
                    for h in held.iter_mut().skip(at).take(wide) {
                        *h = h.saturating_sub(1);
                        out.push_str(covered);
                    }
                    at += wide;
                    continue;
                }
            } else {
                while held.get(at).is_some_and(|h| *h > 0) {
                    held[at] -= 1;
                    out.push_str(covered);
                    at += 1;
                }
            }
            let p = c.kid("单元格属性");
            let tall = p.and_then(|p| p.kid("跨行")?.num("值"));
            let tall = tall.unwrap_or(1.0).clamp(1.0, 10_000.0) as usize;
            for h in held.iter_mut().skip(at).take(wide) {
                *h = tall - 1;
            }
            at += wide;
            let mut look = String::new();
            let edges = p.and_then(|p| p.kid("边框")).or(frame);
            if let Some(b) = edges {
                self.edges(b, &mut look);
            }
            if let Some(m) = p.and_then(|p| p.kid("单元格边距")).or(pad) {
                for (k, side) in [
                    ("上", "top"),
                    ("左", "left"),
                    ("右", "right"),
                    ("下", "bottom"),
                ] {
                    if let Some(v) = u.at(m, k).filter(|v| (0.0..200.0).contains(v)) {
                        attr(&mut look, &format!("fo:padding-{side}"), &format!("{v}pt"));
                    }
                }
            }
            if let Some(c) = p
                .and_then(|p| p.kid("填充"))
                .and_then(|f| self.flat_color(f))
            {
                attr(&mut look, "fo:background-color", &format!("#{c}"));
            }
            let up = p.and_then(|p| p.kid("垂直对齐方式")).map(|v| v.words());
            match up.as_deref().map(str::trim) {
                Some("center") => attr(&mut look, "style:vertical-align", "middle"),
                Some(v @ ("bottom" | "top")) => attr(&mut look, "style:vertical-align", v),
                _ => {}
            }
            let key = format!("c{look}");
            let known = self.known.get(&key).cloned();
            let n = known.unwrap_or_else(|| {
                let n = self.next("e");
                let _ = write!(self.auto, "<style:style style:family=\"table-cell\" style:name=\"{n}\"><style:table-cell-properties{look}/></style:style>");
                self.known.insert(key, n.clone());
                n
            });
            let _ = write!(
                out,
                "<table:table-cell table:style-name=\"{n}\" table:number-columns-spanned=\"{wide}\" table:number-rows-spanned=\"{tall}\">"
            );
            let from = out.len();
            self.blocks(&c.kids, out);
            if out.len() == from {
                out.push_str("<text:p/>");
            }
            out.push_str("</table:table-cell>");
            out.push_str(&covered.repeat(wide - 1));
        }
        while !filled && held.get(at).is_some_and(|h| *h > 0) {
            held[at] -= 1;
            out.push_str(covered);
            at += 1;
        }
        out.push_str("</table:table-row>");
    }
}

/// 一条线，写成 `0.5pt solid #000000`。
fn line(r: &super::Rule) -> String {
    format!("{}pt {} #{}", r.wide, r.kind, r.ink)
}

/// 行距：有人写成点，有人写成文档的单位；一行高过二百点的是前一种。
fn near(u: &Uof<'_>, v: f64) -> f64 {
    let own = v * u.unit;
    if own > 200.0 { v } else { own }
}

/// 级别是不是从 0 数起。
fn zero(e: &El) -> bool {
    e.all("级别").any(|l| l.num("级别值") == Some(0.0))
}

fn underline(l: &El, o: &mut String) {
    let kind = l.at("类型").unwrap_or("single");
    let style = match kind {
        "none" => "none",
        k if k.starts_with("dotted") => "dotted",
        k if k.starts_with("dash-dot-dot") || k.starts_with("dot-dot") => "dot-dot-dash",
        k if k.starts_with("dash-dot") || k.starts_with("dot-dash") => "dot-dash",
        k if k.starts_with("dash-long") => "long-dash",
        k if k.starts_with("dash") => "dash",
        k if k.starts_with("wav") => "wave",
        _ => "solid",
    };
    attr(o, "style:text-underline-style", style);
    if kind.contains("double") {
        attr(o, "style:text-underline-type", "double");
    }
    if kind.contains("heav") || kind == "thick" {
        attr(o, "style:text-underline-width", "bold");
    }
    if let Some(c) = l.at("颜色").and_then(ink) {
        attr(o, "style:text-underline-color", &format!("#{c}"));
    }
}

/// 编号的写法在 OpenDocument 里的名字。
fn count(kind: &str) -> &'static str {
    match kind {
        "lower-letter" => "a",
        "upper-letter" => "A",
        "lower-roman" => "i",
        "upper-roman" => "I",
        "none" => "",
        "decimal-enclosed-circle" | "decimal-enclosed-circle-chinese" => "①, ②, ③, ...",
        "ideograph-traditional" => "甲, 乙, 丙, ...",
        "ideograph-zodiac" => "子, 丑, 寅, ...",
        "chinese-counting" | "chinese-counting-thousand" => "一, 二, 三, ...",
        "chinese-legal-simplified" => "壹, 贰, 叁, ...",
        _ => "1",
    }
}

/// 字里的空格：连着的、在两头的要写明，不然会并成一个。
pub fn text(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 8);
    let mut rest = s;
    while let Some(c) = rest.chars().next() {
        match c {
            ' ' => {
                let n = rest.len() - rest.trim_start_matches(' ').len();
                rest = &rest[n..];
                if n == 1 && !o.is_empty() && !rest.is_empty() {
                    o.push(' ');
                } else {
                    let _ = write!(o, "<text:s text:c=\"{n}\"/>");
                }
            }
            '\t' => {
                o.push_str("<text:tab/>");
                rest = &rest[1..];
            }
            _ => {
                let n = rest.find([' ', '\t']).unwrap_or(rest.len());
                o.push_str(&escape(&rest[..n]));
                rest = &rest[n..];
            }
        }
    }
    o
}
