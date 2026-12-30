//! 标文通（UOF 1.x，中文办公软件的国家标准格式 GB/T 20916）：整份文档写在一个 XML 里，元素名都是中文。
//!
//! 文字和演示换写成不打包的 OpenDocument，表格直接写成 Excel 的零件，后面的排版都用现成的。

mod cells;
mod flat;

pub(super) use flat::text as spaced;

use std::collections::HashMap;
use std::fmt::Write;

use specular_decode::DecodeError;

use super::old::xml_text;
use super::xml::{El, Node, Package, escape, parse, truth};

/// 名字空间里都有的一段。
const OURS: &str = "schemas.uof.org/cn/";

pub fn sniff(b: &[u8]) -> bool {
    if b.starts_with(b"PK") {
        return packed(b);
    }
    b.iter().take(64).any(|c| *c == b'<') && xml_text(&b[..b.len().min(8192)]).contains(OURS)
}

/// 2.0 版改成了压缩包，元素名后面都带编号。
fn packed(b: &[u8]) -> bool {
    let tail = &b[b.len().saturating_sub(4 << 20)..];
    memchr::memmem::find(tail, b"uof.xml").is_some()
        && Package::open(b.to_vec()).is_some_and(|p| p.has("uof.xml") && p.has("content.xml"))
}

pub fn is_sheet(b: &[u8]) -> bool {
    if b.starts_with(b"PK") {
        return false;
    }
    // 三种正文只会有一种，开头的几百个字节里写着是哪种；没写的要找正文。
    let head = xml_text(&b[..b.len().min(8192)]);
    match head.split_once("vnd.uof.") {
        Some((_, k)) => k.starts_with("spreadsheet"),
        None => memchr::memmem::find(b, ":电子表格".as_bytes()).is_some(),
    }
}

pub fn convert(b: &[u8]) -> Result<Package, DecodeError> {
    if b.starts_with(b"PK") {
        return Err(crate::told(t!("暂不支持标文通 2.0 格式")));
    }
    let root = parse(&xml_text(b)).ok_or_else(super::broken)?;
    let u = Uof::new(&root);
    if let Some(e) = root.kid("电子表格") {
        return cells::convert(&u, e).ok_or_else(super::broken);
    }
    let (text, lacks) = flat::write(&u).ok_or_else(super::broken)?;
    let mut pkg = super::odf::convert(text.as_bytes())?;
    pkg.lacks.extend(lacks);
    Ok(pkg)
}

/// 一段文字指向哪里。
struct Link {
    to: String,
    tip: String,
}

/// 全文公用的东西。
struct Uof<'a> {
    root: &'a El,
    /// 长度的单位是多少点。
    unit: f64,
    /// 字体的代号 → 名字。
    fonts: HashMap<&'a str, &'a str>,
    /// 没写字体时用的：西文、中文。
    faces: [Option<&'a str>; 2],
    links: HashMap<&'a str, Link>,
    shapes: HashMap<&'a str, &'a El>,
    /// 图片这些外来的东西。
    things: HashMap<&'a str, &'a El>,
}

impl<'a> Uof<'a> {
    fn new(root: &'a El) -> Uof<'a> {
        let rules = ["文字处理", "电子表格", "演示文稿"]
            .iter()
            .find_map(|k| Some((*k, root.kid(k)?)));
        let said = rules.and_then(|(_, e)| {
            let e = e.kid("公用处理规则")?;
            let own = e.kid("度量单位").or_else(|| e.down("文档设置/度量单位"));
            Some(own?.words())
        });
        let unit = match said.as_deref().map(str::trim) {
            Some("mm") => 72.0 / 25.4,
            Some("inch" | "in") => 72.0,
            Some("pt") => 1.0,
            Some("pica" | "pc") => 12.0,
            Some("cm") => 72.0 / 2.54,
            _ if rules.is_some_and(|r| r.0 == "演示文稿") => 1.0,
            _ => 72.0 / 2.54,
        };
        let styles = root.kid("式样集");
        let kept = styles.and_then(|s| s.kid("字体集"));
        let fonts = kept
            .iter()
            .flat_map(|k| k.all("字体声明"))
            .filter_map(|f| Some((f.at("标识符")?, f.at("名称")?)))
            .collect::<HashMap<_, _>>();
        let usual = kept.and_then(|k| k.kid("默认字体"));
        let face = |n: &str| {
            let name = usual?.at(n)?;
            Some(fonts.get(name).copied().unwrap_or(name))
        };
        let faces = [face("ascii"), face("fareast")];
        let mut links = HashMap::new();
        for l in root.kid("链接集").iter().flat_map(|l| l.all("超级链接")) {
            let to = match (l.at("目标"), l.at("书签")) {
                (Some(t), _) if !t.is_empty() => t.to_owned(),
                (_, Some(b)) => format!("#{b}"),
                _ => continue,
            };
            let tip = l.at("提示").unwrap_or("").to_owned();
            // 文字按“链源”找，格子按“标识符”找。
            for k in ["标识符", "链源"] {
                if let Some(id) = l.at(k) {
                    let (to, tip) = (to.clone(), tip.clone());
                    links.insert(id, Link { to, tip });
                }
            }
        }
        let (mut shapes, mut things) = (HashMap::new(), HashMap::new());
        for k in root.kid("对象集").iter().flat_map(|o| &o.kids) {
            if let Some(id) = k.at("标识符") {
                match &*k.name {
                    "图形" => drop(shapes.insert(id, k)),
                    "其他对象" => drop(things.insert(id, k)),
                    _ => {}
                }
            }
        }
        Uof {
            root,
            unit,
            fonts,
            faces,
            links,
            shapes,
            things,
        }
    }

    /// 文字里的一个数，换成点。
    fn length(&self, s: &str) -> Option<f64> {
        let s = s.trim();
        let v: f64 = s.parse().ok()?;
        (v.is_finite() && v.abs() < 1e7).then_some(v * self.unit)
    }

    fn at(&self, e: &Node, name: &str) -> Option<f64> {
        self.length(e.at(name)?)
    }

    /// 子元素里写的长度。
    fn inside(&self, e: &Node, name: &str) -> Option<f64> {
        self.length(&e.kid(name)?.words())
    }

    fn font(&self, id: &str) -> String {
        match self.fonts.get(id) {
            Some(n) => (*n).to_owned(),
            // 代号不能有空格，没有声明的，下划线就是空格。
            None => id.replace('_', " "),
        }
    }

    /// 外来的东西：内容，和写明的类型。
    fn thing(&self, id: &str) -> Option<(Vec<u8>, &'a str)> {
        use base64::Engine;
        let t = self.things.get(id)?;
        let s: String = t.kid("数据")?.words().split_whitespace().collect();
        let b = base64::engine::general_purpose::STANDARD.decode(s).ok()?;
        let kind = t.at("公共类型").or_else(|| t.at("私有类型")).unwrap_or("");
        Some((b, kind))
    }

    /// 类型叫 `kind` 的各种式样。
    fn styles(&self, kind: &'a str) -> impl Iterator<Item = &'a El> + use<'a> {
        let s = self.root.kid("式样集");
        s.into_iter().flat_map(move |s| s.all(kind))
    }
}

/// 颜色：`#rrggbb`；`auto` 和写错的没有。
fn ink(s: &str) -> Option<String> {
    let h = s.trim();
    let h = h.strip_prefix('#').unwrap_or(h);
    (h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit())).then(|| h.to_ascii_uppercase())
}

/// 开关：子元素的“值”，没写值的算开。
fn on(e: &Node, name: &str) -> Option<bool> {
    let k = e.kid(name)?;
    Some(k.at("值").is_none_or(truth))
}

/// 一条线：线型和粗细（点）、颜色。写明没有的是 `Some(None)`。
struct Rule {
    kind: &'static str,
    wide: f64,
    ink: String,
}

fn rule(u: &Uof<'_>, e: &Node) -> Option<Rule> {
    let said = e.at("类型").unwrap_or("single");
    let kind = match said {
        "none" => return None,
        s if s.starts_with("double") || s.contains("thin-thick") || s.contains("thick-thin") => {
            "double"
        }
        s if s.starts_with("dotted") => "dotted",
        s if s.starts_with("dash-dot-dot") || s.starts_with("dot-dot-dash") => "dash-dot-dot",
        s if s.starts_with("dash-dot") || s.starts_with("dot-dash") => "dash-dot",
        s if s.starts_with("dash") => "dashed",
        _ => "solid",
    };
    // 粗细有人写成点，有人写成文档的单位；大到不像话的是前一种。
    let raw = e.num("宽度").unwrap_or(0.0).abs();
    let wide = raw * u.unit;
    let wide = if wide > 12.0 { raw } else { wide };
    Some(Rule {
        kind,
        wide: if wide <= 0.0 { 0.5 } else { wide.min(12.0) },
        ink: e
            .at("颜色")
            .and_then(ink)
            .unwrap_or_else(|| "000000".into()),
    })
}

/// 填充里的单色，或者图案的前景和背景色。
enum Fill<'a> {
    Plain(String),
    /// 图案名、前景、背景。
    Pattern(String, Option<String>),
    Ramp(&'a El),
    Picture(&'a El),
}

fn fill(e: &El) -> Option<Fill<'_>> {
    for k in &e.kids {
        match &*k.name {
            "颜色" => return ink(&k.words()).map(Fill::Plain),
            "图案" => {
                let c = |n: &str| k.at(n).and_then(ink);
                let front = c("前景色").unwrap_or_else(|| "000000".into());
                return Some(match k.at("类型").unwrap_or("") {
                    "" | "ptn001" => Fill::Plain(c("背景色")?),
                    _ => Fill::Pattern(front, c("背景色")),
                });
            }
            "渐变" => return Some(Fill::Ramp(k)),
            "图片" => return Some(Fill::Picture(k)),
            _ => {}
        }
    }
    None
}

/// 往 `out` 里加一个属性。
fn attr(out: &mut String, name: &str, value: &str) {
    let _ = write!(out, " {name}=\"{}\"", escape(value));
}

#[cfg(test)]
mod tests;
