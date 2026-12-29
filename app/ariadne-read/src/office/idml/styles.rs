//! 颜色、字体和各种样式：一处写了哪些，没写的看用的样式，再看样式根据的样式。

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use super::super::xml::El;

/// 从近到远的一串：自己、自己用的样式、样式根据的样式。
#[derive(Clone, Default)]
pub struct Chain(pub Vec<El>);

/// `e` 上写的 `name`：属性，或者 `Properties` 里的一项。
pub fn own<'a>(e: &'a El, name: &str) -> Option<&'a str> {
    e.at(name)
        .or_else(|| Some(e.kid("Properties")?.kid(name)?.text.trim()))
}

impl Chain {
    pub fn at(&self, name: &str) -> Option<&str> {
        self.0.iter().find_map(|e| own(e, name))
    }

    pub fn num(&self, name: &str) -> Option<f64> {
        self.at(name)?.parse().ok().filter(|v: &f64| v.is_finite())
    }

    pub fn on(&self, name: &str) -> bool {
        self.at(name) == Some("true")
    }

    /// `Properties` 里里面还有东西的一项。
    pub fn list(&self, name: &str) -> Option<&El> {
        let one = |e: &'_ El| e.kid("Properties").and_then(|p| p.kid(name)).is_some();
        let e = self.0.iter().find(|e| one(e))?;
        e.kid("Properties")?.kid(name)
    }

    /// 里面的 `path` 那一套设置，也是一层层看。
    pub fn within(&self, path: &str) -> Chain {
        Chain(
            self.0
                .iter()
                .filter_map(|e| e.down(path).cloned())
                .collect(),
        )
    }

    /// 用的是哪个样式。
    pub fn first(&self) -> Option<&El> {
        self.0.first()
    }
}

/// 涂什么。
#[derive(Clone, Debug, PartialEq)]
pub enum Paint {
    None,
    Flat([u8; 3]),
    /// 是不是一圈圈的；每一档在哪儿（0 到 1）、什么颜色。
    Fade(bool, Vec<(f64, [u8; 3])>),
}

pub fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

impl Paint {
    /// 只能用一种颜色时用的那一种。
    pub fn flat(&self) -> Option<[u8; 3]> {
        match self {
            Paint::None => None,
            Paint::Flat(c) => Some(*c),
            Paint::Fade(_, all) => all.first().map(|s| s.1),
        }
    }
}

#[derive(Default)]
pub struct Styles {
    /// 颜色、样式、字体，按 `Self` 找。
    all: HashMap<String, El>,
    /// 什么都没说时的文字、段落。
    base: Vec<El>,
    chains: RefCell<HashMap<String, Rc<Vec<El>>>>,
    inks: RefCell<HashMap<[u8; 4], [u8; 3]>>,
}

const NAMED: [&str; 14] = [
    "Color",
    "Tint",
    "Gradient",
    "MixedInk",
    "Swatch",
    "ParagraphStyle",
    "CharacterStyle",
    "ObjectStyle",
    "CellStyle",
    "TableStyle",
    "NumberingList",
    "Layer",
    "Section",
    "HyperlinkURLDestination",
];

impl Styles {
    /// 收下 `e` 里（不管多深）叫得出名字的。
    pub fn take(&mut self, e: &El) {
        if NAMED.contains(&&*e.name)
            && let Some(id) = e.at("Self")
        {
            self.all.insert(id.to_owned(), e.clone());
        }
        if matches!(&*e.name, "TextDefault" | "TextPreference") {
            self.base.push(e.clone());
        }
        if !matches!(&*e.name, "Spread" | "MasterSpread" | "Story") {
            e.kids.iter().for_each(|k| self.take(k));
        }
    }

    /// 样式 `id` 和它根据的样式。
    fn chain(&self, id: &str) -> Rc<Vec<El>> {
        if let Some(c) = self.chains.borrow().get(id) {
            return Rc::clone(c);
        }
        let mut out = Vec::new();
        let mut at = id.to_owned();
        while let Some(e) = self.all.get(&at).filter(|_| out.len() < 40) {
            out.push(e.clone());
            let Some(up) = own(e, "BasedOn").filter(|u| !u.is_empty()) else {
                break;
            };
            at = match self.all.contains_key(up) {
                true => up.to_owned(),
                false => format!("{}/{up}", e.name),
            };
        }
        let out = Rc::new(out);
        self.chains
            .borrow_mut()
            .insert(id.to_owned(), Rc::clone(&out));
        out
    }

    /// `e` 自己写的，和它在属性 `by` 里用的样式。
    pub fn of(&self, e: &El, by: &str) -> Chain {
        let mut all = vec![e.clone()];
        if let Some(id) = e.at(by) {
            all.extend(self.chain(id).iter().cloned());
        }
        Chain(all)
    }

    pub fn named(&self, id: &str) -> Chain {
        Chain(self.chain(id).to_vec())
    }

    /// 接在最后的：文档的默认值。
    pub fn based(&self, mut c: Chain) -> Chain {
        c.0.extend(self.base.iter().cloned());
        c
    }

    fn ink(&self, v: &[f64]) -> [u8; 3] {
        let k = [0, 1, 2, 3].map(|i| {
            let v = v.get(i).copied().unwrap_or(0.0);
            (v.clamp(0.0, 100.0) * 2.55).round() as u8
        });
        // 只有黑墨的，屏幕上照纯黑到白排。
        if k[..3] == [0; 3] {
            return [255 - k[3]; 3];
        }
        *self.inks.borrow_mut().entry(k).or_insert_with(|| {
            let mut out = [0; 4];
            specular_color::policy::cmyk_converter(None).convert_row(&k, &mut out);
            [out[0], out[1], out[2]]
        })
    }

    fn color(&self, id: &str, depth: u32) -> Option<[u8; 3]> {
        let e = self.all.get(id)?;
        let part = |name: &str| -> Vec<f64> {
            let all = e.at(name).unwrap_or("").split_whitespace();
            all.filter_map(|v| v.parse().ok()).collect()
        };
        match &*e.name {
            "Tint" if depth < 4 => {
                let base = self.color(e.at("BaseColor")?, depth + 1)?;
                Some(thin(base, e.num("TintValue").unwrap_or(100.0)))
            }
            "MixedInk" => Some([128; 3]),
            "Color" => {
                let v = part("ColorValue");
                Some(match e.at("Space") {
                    Some("RGB") => [0, 1, 2].map(|i| {
                        let v = v.get(i).copied().unwrap_or(0.0);
                        v.round().clamp(0.0, 255.0) as u8
                    }),
                    Some("LAB") => lab([0, 1, 2].map(|i| v.get(i).copied().unwrap_or(0.0))),
                    _ => self.ink(&v),
                })
            }
            _ => None,
        }
    }

    /// 颜色、渐变或者没有；`tint` 是淡到百分之几，负数是没说。
    pub fn paint(&self, id: Option<&str>, tint: Option<f64>) -> Paint {
        let Some(id) = id.filter(|i| *i != "n" && !i.is_empty()) else {
            return Paint::None;
        };
        let tint = tint.filter(|t| *t >= 0.0).unwrap_or(100.0);
        if let Some(g) = self.all.get(id).filter(|g| g.is("Gradient")) {
            let stop = |s: &El| {
                let at = s.num("Location").unwrap_or(0.0) / 100.0;
                let c = self.color(s.at("StopColor")?, 0)?;
                Some((at.clamp(0.0, 1.0), thin(c, tint)))
            };
            let mut all: Vec<_> = g.all("GradientStop").filter_map(stop).collect();
            all.sort_by(|a, b| a.0.total_cmp(&b.0));
            return match all.len() {
                0 => Paint::None,
                _ => Paint::Fade(g.at("Type") == Some("Radial"), all),
            };
        }
        match self.color(id, 0) {
            Some(c) => Paint::Flat(thin(c, tint)),
            // 几样不写在颜色表里也有的。
            None if id.ends_with("/Black") || id.ends_with("/Registration") => {
                Paint::Flat(thin([0; 3], tint))
            }
            None if id.ends_with("/Paper") => Paint::Flat([255; 3]),
            None => Paint::None,
        }
    }
}

fn thin(c: [u8; 3], tint: f64) -> [u8; 3] {
    let t = (tint / 100.0).clamp(0.0, 1.0);
    c.map(|v| (255.0 - (255.0 - f64::from(v)) * t).round() as u8)
}

/// CIE L*a*b*（D50）换成 sRGB。
fn lab([l, a, b]: [f64; 3]) -> [u8; 3] {
    let y = (l + 16.0) / 116.0;
    let back = |t: f64| match t > 6.0 / 29.0 {
        true => t * t * t,
        false => 3.0 * (6.0f64 / 29.0).powi(2) * (t - 4.0 / 29.0),
    };
    let (x, y, z) = (
        0.964_22 * back(y + a / 500.0),
        back(y),
        0.825_21 * back(y - b / 200.0),
    );
    let light = [
        3.133_856 * x - 1.616_867 * y - 0.490_615 * z,
        -0.978_768 * x + 1.916_141 * y + 0.033_454 * z,
        0.071_945 * x - 0.228_991 * y + 1.405_243 * z,
    ];
    light.map(|v| {
        let v = v.clamp(0.0, 1.0);
        let v = match v <= 0.003_130_8 {
            true => v * 12.92,
            false => 1.055 * v.powf(1.0 / 2.4) - 0.055,
        };
        (v * 255.0).round() as u8
    })
}

/// 字体的样式名（`Semibold Italic`、`W6`、`Condensed Light`）说的粗细、斜不斜、宽窄。
pub fn face(style: &str) -> (u32, bool, Option<u32>) {
    let s = style.to_lowercase().replace(['-', ' '], "");
    let has = |all: &[&str]| all.iter().any(|w| s.contains(w));
    let heavy = match () {
        () if has(&["thin", "hairline"]) => 100,
        () if has(&["extralight", "ultralight"]) => 200,
        () if has(&["semibold", "demi"]) => 600,
        () if has(&["extrabold", "ultrabold", "extrabd"]) => 800,
        () if has(&["black", "heavy", "ultra"]) => 900,
        () if has(&["bold"]) => 700,
        () if has(&["light"]) => 300,
        () if has(&["medium"]) => 500,
        // 日文、中文字体的写法。
        () => match s.as_str() {
            "el" | "w1" => 200,
            "l" | "w2" | "w3" => 300,
            "m" | "w5" => 500,
            "db" | "sb" | "w6" => 600,
            "b" | "w7" => 700,
            "eb" | "w8" => 800,
            "h" | "u" | "w9" => 900,
            _ => 400,
        },
    };
    let wide = match () {
        () if has(&["extracond", "ultracond"]) => Some(62),
        () if has(&["semicond"]) => Some(87),
        () if has(&["cond", "compressed", "narrow"]) => Some(75),
        () if has(&["extended", "expanded"]) => Some(125),
        () => None,
    };
    (
        heavy,
        has(&["italic", "oblique", "slanted", "kursiv"]),
        wide,
    )
}

/// 这台电脑上没有这种字体时，用有衬线的还是没衬线的。
pub fn generic(family: &str) -> &'static str {
    let f = family.to_lowercase();
    let has = |all: &[&str]| all.iter().any(|w| f.contains(w));
    if has(&["sans", "gothic", "grotesk"]) {
        return "sans-serif";
    }
    if has(&["courier", "mono", "consol", "typewriter", " code"]) {
        return "monospace";
    }
    let serif = [
        "minion",
        "garamond",
        "caslon",
        "times",
        "baskerville",
        "palatino",
        "georgia",
        "serif",
        "roman",
        "jenson",
        "bembo",
        "sabon",
        "bodoni",
        "didot",
        "century",
        "goudy",
        "mincho",
        "ming",
        "song",
        "cambria",
        "bookman",
        "utopia",
        "warnock",
        "arno",
        "charter",
        "plantin",
        "clarendon",
        "rockwell",
        "slab",
        "trajan",
        "janson",
        "fournier",
        "electra",
        "fairfield",
        "concorde",
        "walbaum",
        "galliard",
        "lucida bright",
        "perpetua",
        "elephant",
        "\u{660E}\u{671D}",
        "\u{5B8B}",
        "myeongjo",
        "myungjo",
    ];
    if has(&serif) { "serif" } else { "sans-serif" }
}
