//! Office 共用的画图部分：主题颜色、填充、线条、图片和形状，写成 SVG。

use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};

use base64::Engine;

use super::geometry::{self, Outline, Tone};
use super::xml::{El, Package, Rels, escape, number};

/// EMU 换成点。
pub const EMU: f64 = 12700.0;

/// 保留两位小数，网页里的数字短一些。
pub fn r2(v: f64) -> f64 {
    let v = (v * 100.0).round() / 100.0;
    if v == 0.0 { 0.0 } else { v }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub rgb: [f64; 3],
    pub a: f64,
}

impl Color {
    pub const BLACK: Color = Color {
        rgb: [0.0; 3],
        a: 1.0,
    };
    pub const WHITE: Color = Color {
        rgb: [1.0; 3],
        a: 1.0,
    };

    pub fn hex(s: &str) -> Option<Color> {
        let s = s.trim_start_matches('#');
        let s = if s.len() == 8 { &s[2..] } else { s };
        if s.len() != 6 || !s.is_ascii() {
            return None;
        }
        let v = u32::from_str_radix(s, 16).ok()?;
        Some(Color::bytes([(v >> 16) as u8, (v >> 8) as u8, v as u8]))
    }

    pub fn bytes(b: [u8; 3]) -> Color {
        Color {
            rgb: b.map(|c| f64::from(c) / 255.0),
            a: 1.0,
        }
    }

    pub fn to_bytes(self) -> [u8; 4] {
        let f = |c: f64| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
        [f(self.rgb[0]), f(self.rgb[1]), f(self.rgb[2]), f(self.a)]
    }

    pub fn css(self) -> String {
        let [r, g, b, _] = self.to_bytes();
        if self.a >= 0.999 {
            format!("#{r:02x}{g:02x}{b:02x}")
        } else {
            format!("rgba({r},{g},{b},{})", r2(self.a))
        }
    }

    pub fn light(self) -> f64 {
        self.rgb[0] * 0.299 + self.rgb[1] * 0.587 + self.rgb[2] * 0.114
    }

    fn hsl(self) -> [f64; 3] {
        let [r, g, b] = self.rgb;
        let (hi, lo) = (r.max(g).max(b), r.min(g).min(b));
        let (l, d) = ((hi + lo) / 2.0, hi - lo);
        if d < 1e-9 {
            return [0.0, 0.0, l];
        }
        let s = d / (1.0 - (2.0 * l - 1.0).abs()).max(1e-9);
        let h = if hi == r {
            ((g - b) / d).rem_euclid(6.0)
        } else if hi == g {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        };
        [h / 6.0, s, l]
    }

    fn from_hsl([h, s, l]: [f64; 3], a: f64) -> Color {
        let (s, l) = (s.clamp(0.0, 1.0), l.clamp(0.0, 1.0));
        let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
        let h = h.rem_euclid(1.0) * 6.0;
        let x = c * (1.0 - (h % 2.0 - 1.0).abs());
        let (r, g, b) = match h as u32 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        let m = l - c / 2.0;
        Color {
            rgb: [r + m, g + m, b + m],
            a,
        }
    }

    /// 从 `a` 到 `b` 走 `k`，色相绕近的一边走。
    pub fn between(a: Color, b: Color, k: f64) -> Color {
        let ([h1, s1, l1], [h2, s2, l2]) = (a.hsl(), b.hsl());
        let turn = (h2 - h1 + 0.5).rem_euclid(1.0) - 0.5;
        let mix = |x: f64, y: f64| x + (y - x) * k;
        Color::from_hsl([h1 + turn * k, mix(s1, s2), mix(l1, l2)], mix(a.a, b.a))
    }

    /// 变亮（正）或变暗（负）。
    pub fn shade(self, k: f64) -> Color {
        let f = |c: f64| {
            if k >= 0.0 {
                c + (1.0 - c) * k
            } else {
                c * (1.0 + k)
            }
        };
        Color {
            rgb: self.rgb.map(f),
            a: self.a,
        }
    }

    /// 图表给系列配色时的深浅：在线性的光强里调。
    pub fn graded(self, k: f64) -> Color {
        let to = |c: f64| {
            if c <= 0.040_45 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        let back = |c: f64| {
            if c <= 0.003_130_8 {
                c * 12.92
            } else {
                1.055 * c.powf(1.0 / 2.4) - 0.055
            }
        };
        let lit = Color {
            rgb: self.rgb.map(to),
            a: self.a,
        }
        .shade(k);
        Color {
            rgb: lit.rgb.map(back),
            a: self.a,
        }
    }

    /// Excel、Word 的 tint：按亮度调。
    pub fn tinted(self, t: f64) -> Color {
        let [h, s, l] = self.hsl();
        let l = if t < 0.0 {
            l * (1.0 + t)
        } else {
            l * (1.0 - t) + t
        };
        Color::from_hsl([h, s, l], self.a)
    }

    fn changed(self, m: &El) -> Color {
        let v = m.num("val").unwrap_or(0.0) / 100_000.0;
        let linear = |f: &dyn Fn(f64) -> f64| {
            let to = |c: f64| {
                if c <= 0.040_45 {
                    c / 12.92
                } else {
                    ((c + 0.055) / 1.055).powf(2.4)
                }
            };
            let back = |c: f64| {
                if c <= 0.003_130_8 {
                    c * 12.92
                } else {
                    1.055 * c.powf(1.0 / 2.4) - 0.055
                }
            };
            Color {
                rgb: self.rgb.map(|c| back(f(to(c)).clamp(0.0, 1.0))),
                a: self.a,
            }
        };
        let hsl = |i: usize, f: &dyn Fn(f64) -> f64| {
            let mut h = self.hsl();
            h[i] = f(h[i]);
            Color::from_hsl(h, self.a)
        };
        let one = |i: usize, f: &dyn Fn(f64) -> f64| {
            let mut c = self;
            c.rgb[i] = f(c.rgb[i]).clamp(0.0, 1.0);
            c
        };
        match &*m.name {
            "alpha" => Color {
                a: v.clamp(0.0, 1.0),
                ..self
            },
            "alphaMod" => Color {
                a: (self.a * v).clamp(0.0, 1.0),
                ..self
            },
            "alphaOff" => Color {
                a: (self.a + v).clamp(0.0, 1.0),
                ..self
            },
            "tint" => linear(&|c| c * v + 1.0 - v),
            "shade" => linear(&|c| c * v),
            "lumMod" => hsl(2, &|l| l * v),
            "lumOff" => hsl(2, &|l| l + v),
            "lum" => hsl(2, &|_| v),
            "satMod" => hsl(1, &|s| s * v),
            "satOff" => hsl(1, &|s| s + v),
            "sat" => hsl(1, &|_| v),
            "hueMod" => hsl(0, &|h| h * v),
            "hueOff" => hsl(0, &|h| h + v / 216.0),
            "red" => one(0, &|_| v),
            "green" => one(1, &|_| v),
            "blue" => one(2, &|_| v),
            "redMod" => one(0, &|c| c * v),
            "greenMod" => one(1, &|c| c * v),
            "blueMod" => one(2, &|c| c * v),
            "gray" => Color {
                rgb: [self.light(); 3],
                a: self.a,
            },
            "inv" => Color {
                rgb: self.rgb.map(|c| 1.0 - c),
                a: self.a,
            },
            "comp" => hsl(0, &|h| h + 0.5),
            _ => self,
        }
    }
}

/// 网页上通用的一百四十个颜色名，Office 用的也是它们。
const COLORS: [(&str, u32); 139] = [
    ("aliceblue", 0xF0_F8FF),
    ("antiquewhite", 0xFA_EBD7),
    ("aqua", 0x00_FFFF),
    ("aquamarine", 0x7F_FFD4),
    ("azure", 0xF0_FFFF),
    ("beige", 0xF5_F5DC),
    ("bisque", 0xFF_E4C4),
    ("black", 0x00_0000),
    ("blanchedalmond", 0xFF_EBCD),
    ("blue", 0x00_00FF),
    ("blueviolet", 0x8A_2BE2),
    ("brown", 0xA5_2A2A),
    ("burlywood", 0xDE_B887),
    ("cadetblue", 0x5F_9EA0),
    ("chartreuse", 0x7F_FF00),
    ("chocolate", 0xD2_691E),
    ("coral", 0xFF_7F50),
    ("cornflowerblue", 0x64_95ED),
    ("cornsilk", 0xFF_F8DC),
    ("crimson", 0xDC_143C),
    ("cyan", 0x00_FFFF),
    ("darkcyan", 0x00_8B8B),
    ("darkgoldenrod", 0xB8_860B),
    ("darkgray", 0xA9_A9A9),
    ("darkgreen", 0x00_6400),
    ("darkkhaki", 0xBD_B76B),
    ("darkmagenta", 0x8B_008B),
    ("darkolivegreen", 0x55_6B2F),
    ("darkorange", 0xFF_8C00),
    ("darkorchid", 0x99_32CC),
    ("darkred", 0x8B_0000),
    ("darksalmon", 0xE9_967A),
    ("darkseagreen", 0x8F_BC8F),
    ("darkslateblue", 0x48_3D8B),
    ("darkslategray", 0x2F_4F4F),
    ("darkturquoise", 0x00_CED1),
    ("darkviolet", 0x94_00D3),
    ("deeppink", 0xFF_1493),
    ("deepskyblue", 0x00_BFFF),
    ("dimgray", 0x69_6969),
    ("dodgerblue", 0x1E_90FF),
    ("firebrick", 0xB2_2222),
    ("floralwhite", 0xFF_FAF0),
    ("forestgreen", 0x22_8B22),
    ("fuchsia", 0xFF_00FF),
    ("gainsboro", 0xDC_DCDC),
    ("ghostwhite", 0xF8_F8FF),
    ("gold", 0xFF_D700),
    ("goldenrod", 0xDA_A520),
    ("gray", 0x80_8080),
    ("green", 0x00_8000),
    ("greenyellow", 0xAD_FF2F),
    ("honeydew", 0xF0_FFF0),
    ("hotpink", 0xFF_69B4),
    ("indianred", 0xCD_5C5C),
    ("indigo", 0x4B_0082),
    ("ivory", 0xFF_FFF0),
    ("khaki", 0xF0_E68C),
    ("lavender", 0xE6_E6FA),
    ("lavenderblush", 0xFF_F0F5),
    ("lawngreen", 0x7C_FC00),
    ("lemonchiffon", 0xFF_FACD),
    ("lightblue", 0xAD_D8E6),
    ("lightcoral", 0xF0_8080),
    ("lightcyan", 0xE0_FFFF),
    ("lightgoldenrodyellow", 0xFA_FAD2),
    ("lightgray", 0xD3_D3D3),
    ("lightgreen", 0x90_EE90),
    ("lightpink", 0xFF_B6C1),
    ("lightsalmon", 0xFF_A07A),
    ("lightseagreen", 0x20_B2AA),
    ("lightskyblue", 0x87_CEFA),
    ("lightslategray", 0x77_8899),
    ("lightsteelblue", 0xB0_C4DE),
    ("lightyellow", 0xFF_FFE0),
    ("lime", 0x00_FF00),
    ("limegreen", 0x32_CD32),
    ("linen", 0xFA_F0E6),
    ("magenta", 0xFF_00FF),
    ("maroon", 0x80_0000),
    ("mediumaquamarine", 0x66_CDAA),
    ("mediumblue", 0x00_00CD),
    ("mediumorchid", 0xBA_55D3),
    ("mediumpurple", 0x93_70DB),
    ("mediumseagreen", 0x3C_B371),
    ("mediumslateblue", 0x7B_68EE),
    ("mediumspringgreen", 0x00_FA9A),
    ("mediumturquoise", 0x48_D1CC),
    ("mediumvioletred", 0xC7_1585),
    ("midnightblue", 0x19_1970),
    ("mintcream", 0xF5_FFFA),
    ("mistyrose", 0xFF_E4E1),
    ("moccasin", 0xFF_E4B5),
    ("navajowhite", 0xFF_DEAD),
    ("navy", 0x00_0080),
    ("oldlace", 0xFD_F5E6),
    ("olive", 0x80_8000),
    ("olivedrab", 0x6B_8E23),
    ("orange", 0xFF_A500),
    ("orangered", 0xFF_4500),
    ("orchid", 0xDA_70D6),
    ("palegoldenrod", 0xEE_E8AA),
    ("palegreen", 0x98_FB98),
    ("paleturquoise", 0xAF_EEEE),
    ("palevioletred", 0xDB_7093),
    ("papayawhip", 0xFF_EFD5),
    ("peachpuff", 0xFF_DAB9),
    ("peru", 0xCD_853F),
    ("pink", 0xFF_C0CB),
    ("plum", 0xDD_A0DD),
    ("powderblue", 0xB0_E0E6),
    ("purple", 0x80_0080),
    ("red", 0xFF_0000),
    ("rosybrown", 0xBC_8F8F),
    ("royalblue", 0x41_69E1),
    ("saddlebrown", 0x8B_4513),
    ("salmon", 0xFA_8072),
    ("sandybrown", 0xF4_A460),
    ("seagreen", 0x2E_8B57),
    ("seashell", 0xFF_F5EE),
    ("sienna", 0xA0_522D),
    ("silver", 0xC0_C0C0),
    ("skyblue", 0x87_CEEB),
    ("slateblue", 0x6A_5ACD),
    ("slategray", 0x70_8090),
    ("snow", 0xFF_FAFA),
    ("springgreen", 0x00_FF7F),
    ("steelblue", 0x46_82B4),
    ("tan", 0xD2_B48C),
    ("teal", 0x00_8080),
    ("thistle", 0xD8_BFD8),
    ("tomato", 0xFF_6347),
    ("turquoise", 0x40_E0D0),
    ("violet", 0xEE_82EE),
    ("wheat", 0xF5_DEB3),
    ("white", 0xFF_FFFF),
    ("whitesmoke", 0xF5_F5F5),
    ("yellow", 0xFF_FF00),
    ("yellowgreen", 0x9A_CD32),
];

/// 预定名字的颜色。
pub fn named(name: &str) -> Option<Color> {
    let long;
    let name = if let Some(r) = name.strip_prefix("dk") {
        long = format!("dark{r}");
        &long
    } else if let Some(r) = name.strip_prefix("lt") {
        long = format!("light{r}");
        &long
    } else if let Some(r) = name.strip_prefix("med").filter(|r| !r.starts_with("ium")) {
        long = format!("medium{r}");
        &long
    } else {
        name
    };
    let name = name.to_ascii_lowercase();
    // Word 高亮、旧式绘图里的几个，和网页的叫法不同。
    let v = match name.as_str() {
        "brightgreen" => 0x00_FF00,
        "darkblue" => 0x00_008B,
        "darkyellow" => 0x80_8000,
        n => {
            let n = n.replace("grey", "gray");
            COLORS.iter().find(|c| c.0 == n)?.1
        }
    };
    Some(Color::bytes([(v >> 16) as u8, (v >> 8) as u8, v as u8]))
}

#[derive(Clone, Debug, Default)]
pub struct Fonts {
    pub latin: String,
    pub ea: String,
    /// 阿拉伯文、希伯来文、泰文这些用的。
    pub cs: String,
    scripts: HashMap<String, String>,
}

impl Fonts {
    /// 中日韩文字用的字体；主题没指定时按语言找。
    pub fn eastern(&self, lang: &str) -> &str {
        if !self.ea.is_empty() {
            return &self.ea;
        }
        let script = match lang.get(..2).unwrap_or("") {
            "ja" => "Jpan",
            "ko" => "Hang",
            _ if lang.contains("TW") || lang.contains("HK") || lang.contains("Hant") => "Hant",
            _ => "Hans",
        };
        self.scripts.get(script).map_or("", String::as_str)
    }
}

/// 主题：一套颜色、标题和正文的字体、几种填充和线条。
#[derive(Clone, Debug, Default)]
pub struct Theme {
    pub colors: HashMap<String, Color>,
    pub major: Fonts,
    pub minor: Fonts,
    styles: El,
}

impl Theme {
    pub fn new(root: Option<&El>) -> Theme {
        let mut t = Theme::default();
        let Some(e) = root.and_then(|r| r.kid("themeElements").or(Some(r))) else {
            return t.filled();
        };
        for c in e.kid("clrScheme").iter().flat_map(|s| &s.kids) {
            if let Some(v) = c.kids.first().and_then(plain_color) {
                t.colors.insert(c.name.to_string(), v);
            }
        }
        let fonts = |k: &str| {
            let f = e.down(&format!("fontScheme/{k}"));
            let face = |n: &str| {
                f.and_then(|f| f.kid(n)?.at("typeface"))
                    .unwrap_or("")
                    .to_owned()
            };
            Fonts {
                latin: face("latin"),
                ea: face("ea"),
                cs: face("cs"),
                scripts: f
                    .iter()
                    .flat_map(|f| f.all("font"))
                    .filter_map(|x| {
                        Some((x.at("script")?.to_owned(), x.at("typeface")?.to_owned()))
                    })
                    .collect(),
            }
        };
        t.major = fonts("majorFont");
        t.minor = fonts("minorFont");
        t.styles = e.kid("fmtScheme").cloned().unwrap_or_default();
        t.filled()
    }

    /// 没有自己的字体、样式的，跟着 `base`。
    pub fn over(mut self, base: &Theme) -> Theme {
        if self.styles.kids.is_empty() {
            self.styles = base.styles.clone();
        }
        for (own, base) in [
            (&mut self.major, &base.major),
            (&mut self.minor, &base.minor),
        ] {
            if own.latin.is_empty() {
                *own = base.clone();
            }
        }
        self
    }

    /// 缺了的颜色用 Office 的默认值。
    fn filled(mut self) -> Theme {
        for (k, v) in [
            ("dk1", "000000"),
            ("lt1", "FFFFFF"),
            ("dk2", "44546A"),
            ("lt2", "E7E6E6"),
            ("accent1", "4472C4"),
            ("accent2", "ED7D31"),
            ("accent3", "A5A5A5"),
            ("accent4", "FFC000"),
            ("accent5", "5B9BD5"),
            ("accent6", "70AD47"),
            ("hlink", "0563C1"),
            ("folHlink", "954F72"),
        ] {
            if let (false, Some(c)) = (self.colors.contains_key(k), Color::hex(v)) {
                self.colors.insert(k.to_owned(), c);
            }
        }
        self
    }

    /// 样式表里第 `i` 个填充（1 起）；1001 起是背景用的。
    fn fill_style(&self, i: usize) -> Option<&El> {
        let (list, i) = if i > 1000 {
            ("bgFillStyleLst", i - 1000)
        } else {
            ("fillStyleLst", i)
        };
        self.styles.kid(list)?.kids.get(i.checked_sub(1)?)
    }

    fn line_style(&self, i: usize) -> Option<&El> {
        self.styles.kid("lnStyleLst")?.kids.get(i.checked_sub(1)?)
    }

    fn effect_style(&self, i: usize) -> Option<&El> {
        self.styles
            .kid("effectStyleLst")?
            .kids
            .get(i.checked_sub(1)?)
    }
}

/// 不依赖主题的颜色。
fn plain_color(c: &El) -> Option<Color> {
    let base = match &*c.name {
        "srgbClr" => Color::hex(c.at("val")?)?,
        "sysClr" => c
            .at("lastClr")
            .and_then(Color::hex)
            .unwrap_or(match c.at("val") {
                Some("window") => Color::WHITE,
                _ => Color::BLACK,
            }),
        "prstClr" => named(c.at("val")?)?,
        "scrgbClr" => {
            let f = |k: &str| {
                let v = c.num(k).unwrap_or(0.0) / 100_000.0;
                if v <= 0.003_130_8 {
                    v * 12.92
                } else {
                    1.055 * v.powf(1.0 / 2.4) - 0.055
                }
            };
            Color {
                rgb: [f("r"), f("g"), f("b")],
                a: 1.0,
            }
        }
        "hslClr" => Color::from_hsl(
            [
                c.num("hue").unwrap_or(0.0) / 21_600_000.0,
                c.num("sat").unwrap_or(0.0) / 100_000.0,
                c.num("lum").unwrap_or(0.0) / 100_000.0,
            ],
            1.0,
        ),
        _ => return None,
    };
    Some(c.kids.iter().fold(base, |v, m| v.changed(m)))
}

/// 颜色名字的对应关系（母版可以把“背景 1”换成深色）。
pub type ColorMap = HashMap<String, String>;

/// 看一个零件时要用到的东西。
#[derive(Clone)]
pub struct Look<'a> {
    pub theme: &'a Theme,
    pub map: &'a ColorMap,
    pub rels: &'a Rels,
    /// 样式里“用这个颜色”的占位。
    pub ph: Option<Color>,
    /// 组合的填充，给里面写着“跟组合一样”的形状。
    pub group: Option<Fill>,
    /// 组合的影子，由里面的形状各画各的。
    pub cast: Option<Shadow>,
}

impl Look<'_> {
    pub fn scheme(&self, name: &str) -> Option<Color> {
        if name == "phClr" {
            return self.ph;
        }
        let name = self.map.get(name).map_or(name, String::as_str);
        let name = match name {
            "bg1" | "light1" | "background1" => "lt1",
            "tx1" | "dark1" | "text1" => "dk1",
            "bg2" | "light2" | "background2" => "lt2",
            "tx2" | "dark2" | "text2" => "dk2",
            "hyperlink" => "hlink",
            "followedHyperlink" => "folHlink",
            n => n,
        };
        self.theme.colors.get(name).copied()
    }

    /// `e` 本身就是颜色元素。
    pub fn color(&self, e: &El) -> Option<Color> {
        if e.is("schemeClr") {
            let base = self.scheme(e.at("val")?)?;
            return Some(e.kids.iter().fold(base, |v, m| v.changed(m)));
        }
        plain_color(e)
    }

    /// `e` 里面的第一个颜色。
    pub fn color_in(&self, e: &El) -> Option<Color> {
        e.kids.iter().find_map(|k| self.color(k))
    }

    /// 占位颜色换成 `e` 里的那个。
    pub fn with_ph(&self, e: &El) -> Self {
        Look {
            ph: self.color_in(e).or(self.ph),
            ..self.clone()
        }
    }

    /// `e` 里写着的填充；没写返回 `None`。
    pub fn fill(&self, e: &El, kit: &mut Kit) -> Option<Fill> {
        e.kids.iter().find_map(|k| self.fill_of(k, kit))
    }

    fn fill_of(&self, k: &El, kit: &mut Kit) -> Option<Fill> {
        Some(match &*k.name {
            "noFill" => Fill::None,
            "solidFill" => Fill::Solid(self.color_in(k)?),
            "gradFill" => {
                let mut stops: Vec<(f64, Color)> = k
                    .kid("gsLst")
                    .iter()
                    .flat_map(|l| l.all("gs"))
                    .filter_map(|g| {
                        Some((g.num("pos").unwrap_or(0.0) / 100_000.0, self.color_in(g)?))
                    })
                    .collect();
                stops.sort_by(|a, b| a.0.total_cmp(&b.0));
                if stops.is_empty() {
                    return self.ph.map(Fill::Solid);
                }
                let round = k.kid("path").map(|p| {
                    let f = |n: &str| {
                        p.kid("fillToRect").and_then(|r| r.num(n)).unwrap_or(0.0) / 100_000.0
                    };
                    let kind = match p.at("path") {
                        Some("rect" | "shape") => Round::Rect,
                        Some("radial") => Round::Radial,
                        Some("ellipsoid") => Round::Ellipse,
                        _ => Round::Circle,
                    };
                    (
                        (f("l") + 1.0 - f("r")) / 2.0,
                        (f("t") + 1.0 - f("b")) / 2.0,
                        kind,
                    )
                });
                let lin = k.kid("lin");
                Fill::Gradient {
                    stops,
                    angle: lin.and_then(|l| l.num("ang")).unwrap_or(0.0) / 60000.0,
                    round,
                }
            }
            "blipFill" => {
                let p = kit.blip(k.kid("blip")?, self)?;
                let r = |e: Option<&El>| {
                    ["l", "t", "r", "b"]
                        .map(|n| e.and_then(|e| e.num(n)).unwrap_or(0.0) / 100_000.0)
                };
                let tile = k.kid("tile").map(|t| {
                    let f = |n: &str, d: f64| t.num(n).unwrap_or(d);
                    let (flip, at) = (t.at("flip").unwrap_or(""), t.at("algn").unwrap_or("tl"));
                    let near = |a: char, b: char| {
                        if at != "ctr" && at.contains(a) {
                            0.0
                        } else if at != "ctr" && at.contains(b) {
                            1.0
                        } else {
                            0.5
                        }
                    };
                    let size = t.num("w").zip(t.num("h"));
                    Tile {
                        at: (f("tx", 0.0) / EMU, f("ty", 0.0) / EMU),
                        scale: (
                            f("sx", 100_000.0) / 100_000.0,
                            f("sy", 100_000.0) / 100_000.0,
                        ),
                        size: size.map(|(w, h)| (w / EMU, h / EMU)),
                        flip: (flip.contains('x'), flip.contains('y')),
                        near: (near('l', 'r'), near('t', 'b')),
                        once: t.flag("once") == Some(true),
                    }
                });
                let alpha = k
                    .down("blip/alphaModFix")
                    .and_then(|a| a.num("amt"))
                    .unwrap_or(100_000.0)
                    / 100_000.0;
                Fill::Picture {
                    index: p,
                    crop: r(k.kid("srcRect")),
                    into: r(k.down("stretch/fillRect")),
                    tile,
                    alpha,
                }
            }
            "pattFill" => Fill::Pattern {
                fore: k
                    .kid("fgClr")
                    .and_then(|c| self.color_in(c))
                    .unwrap_or(Color::BLACK),
                back: k
                    .kid("bgClr")
                    .and_then(|c| self.color_in(c))
                    .unwrap_or(Color::WHITE),
                name: k.at("prst").unwrap_or("").to_owned(),
            },
            "grpFill" => self.group.clone().unwrap_or(Fill::None),
            _ => return None,
        })
    }

    /// 形状的填充：自己写的，或者样式里引用的。
    pub fn shape_fill(&self, props: &El, style: Option<&El>, kit: &mut Kit) -> Fill {
        let mut fill = self
            .fill(props, kit)
            .or_else(|| self.style_fill(style?.kid("fillRef")?, kit))
            .unwrap_or(Fill::None);
        // 不跟着形状转的渐变，先往回转，转完正好。
        if let Fill::Gradient { angle, .. } = &mut fill
            && let Some(g) = props.kid("gradFill")
            && g.flag("rotWithShape") == Some(false)
            && let Some(x) = props.kid("xfrm")
        {
            let on = |n: &str| x.flag(n) == Some(true);
            *angle -= x.num("rot").unwrap_or(0.0) / 60000.0;
            if on("flipH") {
                *angle = 180.0 - *angle;
            }
            if on("flipV") {
                *angle = -*angle;
            }
        }
        fill
    }

    pub fn style_fill(&self, r: &El, kit: &mut Kit) -> Option<Fill> {
        let i = r.num("idx")? as usize;
        self.with_ph(r).fill_of(self.theme.fill_style(i)?, kit)
    }

    pub fn shape_line(&self, props: &El, style: Option<&El>, kit: &mut Kit) -> Option<Line> {
        let own = props.kid("ln");
        let r = style.and_then(|s| s.kid("lnRef"));
        let base = r.and_then(|r| self.theme.line_style(r.num("idx")? as usize));
        let there = self.with_ph_of(r);
        let (own, base) = (own.map(|l| (l, self)), base.map(|l| (l, &there)));
        self.line(own, base, kit)
    }

    fn with_ph_of(&self, r: Option<&El>) -> Self {
        r.map_or_else(|| self.clone(), |r| self.with_ph(r))
    }

    /// 自己写的线条盖在样式的线条上。
    pub fn line(
        &self,
        own: Option<(&El, &Self)>,
        base: Option<(&El, &Self)>,
        kit: &mut Kit,
    ) -> Option<Line> {
        let both = [own, base];
        let mut fill = None;
        for (e, look) in both.into_iter().flatten() {
            fill = look.fill(e, kit);
            if fill.is_some() {
                break;
            }
        }
        let fill = fill?;
        let color = match &fill {
            Fill::None => return None,
            Fill::Solid(c) => *c,
            Fill::Gradient { stops, .. } => stops[stops.len() / 2].1,
            Fill::Pattern { fore, .. } => *fore,
            Fill::Picture { .. } => Color::BLACK,
        };
        let paint = matches!(fill, Fill::Gradient { .. } | Fill::Pattern { .. });
        let get = |k: &str| both.iter().flatten().find_map(|(e, _)| e.kid(k));
        let at = |k: &str| both.iter().flatten().find_map(|(e, _)| e.at(k));
        let width = at("w").and_then(super::xml::number).unwrap_or(9525.0) / EMU;
        let end = |k: &str| {
            get(k).and_then(|e| {
                let size = |n: &str| match e.at(n) {
                    Some("sm") => 2.0,
                    Some("lg") => 5.0,
                    _ => 3.0,
                };
                let kind = e.at("type").filter(|t| *t != "none")?;
                Some((kind.to_owned(), size("w"), size("len")))
            })
        };
        let dash = get("prstDash")
            .and_then(|d| d.at("val"))
            .map(dashes)
            .unwrap_or_default();
        Some(Line {
            color,
            width: if width <= 0.0 { 0.5 } else { width },
            dash: match get("custDash") {
                Some(d) => own_dashes(d),
                None => dash,
            },
            cap: match at("cap") {
                Some("rnd") => "round",
                Some("sq") => "square",
                _ => "butt",
            },
            join: if get("miter").is_some() || get("bevel").is_some() {
                "miter"
            } else {
                "round"
            },
            head: end("headEnd"),
            tail: end("tailEnd"),
            strands: match at("cmpd") {
                Some("dbl") => Strands::Double,
                Some("tri") => Strands::Triple,
                Some("thickThin") => Strands::ThickThin,
                Some("thinThick") => Strands::ThinThick,
                _ => Strands::One,
            },
            paint: paint.then(|| Box::new(fill)),
        })
    }

    /// 名叫 `name` 的效果；自己没写效果的，用主题里的。
    pub fn effect(&self, name: &str, props: &El, style: Option<&El>) -> Option<(El, Self)> {
        let own = props.kid("effectLst");
        let r = style.and_then(|s| s.kid("effectRef"));
        let base = r.and_then(|r| {
            self.theme
                .effect_style(r.num("idx")? as usize)?
                .kid("effectLst")
        });
        Some(match own {
            Some(e) => (e.kid(name)?.clone(), self.clone()),
            None => (base?.kid(name)?.clone(), self.with_ph_of(r)),
        })
    }

    /// 形状自己写的三维格式，没有的用主题里的。
    pub fn themed(&self, name: &str, props: &El, style: Option<&El>) -> Option<(El, Self)> {
        if let Some(e) = props.kid(name) {
            return Some((e.clone(), self.clone()));
        }
        let r = style.and_then(|s| s.kid("effectRef"))?;
        let base = self.theme.effect_style(r.num("idx")? as usize)?;
        Some((base.kid(name)?.clone(), self.with_ph_of(Some(r))))
    }

    pub fn shadow(&self, props: &El, style: Option<&El>) -> Option<Shadow> {
        let under = self.cast_shadow(props, style);
        // 发光就是四面都有的影子。
        let glow = self.effect("glow", props, style).and_then(|(g, look)| {
            let r = g.num("rad").unwrap_or(0.0) / EMU;
            Some(Shadow {
                color: look.color_in(&g)?,
                blur: r / 2.5,
                at: (0.0, 0.0),
                grow: r,
                warp: String::new(),
                under: under.clone().map(Box::new),
            })
        });
        glow.or(under)
    }

    fn cast_shadow(&self, props: &El, style: Option<&El>) -> Option<Shadow> {
        let (s, look) = self
            .effect("outerShdw", props, style)
            .or_else(|| self.effect("prstShdw", props, style))?;
        let (d, a) = (
            s.num("dist").unwrap_or(0.0) / EMU,
            (s.num("dir").unwrap_or(0.0) / 60000.0).to_radians(),
        );
        // 压扁、斜过去的影子，从哪一点开始缩。
        let (mut sx, mut sy) = (
            s.num("sx").unwrap_or(100_000.0) / 100_000.0,
            s.num("sy").unwrap_or(100_000.0) / 100_000.0,
        );
        let (mut kx, ky) = (
            s.num("kx").unwrap_or(0.0) / 60000.0,
            s.num("ky").unwrap_or(0.0) / 60000.0,
        );
        // 老版本留下的预设影子，倒在身后或身前的几种要压扁、斜过去。
        match s.at("prst") {
            Some("shdw3") => (sy, kx) = (0.5, 40.0),
            Some("shdw4") => (sy, kx) = (0.5, -40.0),
            Some("shdw7") => (sy, kx) = (-0.5, 40.0),
            Some("shdw8") => (sy, kx) = (-0.5, -40.0),
            Some("shdw11") => (sy, kx) = (0.8, 50.0),
            Some("shdw12") => (sy, kx) = (0.8, -50.0),
            Some("shdw15") => (sy, kx) = (-0.8, 50.0),
            Some("shdw16") => (sy, kx) = (-0.8, -50.0),
            Some("shdw19") => (sx, sy) = (1.0, 0.5),
            Some("shdw20") => (sx, sy) = (1.0, -0.5),
            _ => {}
        }
        let mut warp = String::new();
        if (sx, sy, kx, ky) != (1.0, 1.0, 0.0, 0.0) {
            let at = s.at("algn").unwrap_or("b");
            let x = if at.ends_with('l') {
                "0"
            } else if at.ends_with('r') && at != "ctr" {
                "100%"
            } else {
                "50%"
            };
            let y = if at.starts_with('t') {
                "0"
            } else if at.starts_with('b') {
                "100%"
            } else {
                "50%"
            };
            warp = format!(
                "transform-origin:{x} {y};transform:matrix({},{:.3},{:.3},{},0,0)",
                r2(sx),
                ky.to_radians().tan(),
                kx.to_radians().tan(),
                r2(sy)
            );
        }
        Some(Shadow {
            color: look.color_in(&s)?,
            blur: s.num("blurRad").unwrap_or(0.0) / EMU / 2.0,
            at: (d * a.cos(), d * a.sin()),
            grow: 0.0,
            warp,
            under: None,
        })
    }

    /// 倒影和柔化边缘，套在画好的形状外面。
    pub fn finish(
        &self,
        mut out: String,
        o: &Outline,
        p: &Place,
        props: &El,
        style: Option<&El>,
        kit: &mut Kit,
    ) -> String {
        if out.is_empty() {
            return out;
        }
        let soft = self
            .effect("softEdge", props, style)
            .and_then(|(e, _)| e.num("rad"))
            .unwrap_or(0.0)
            / EMU;
        if soft > 0.0
            && let Some(at) = out.rfind(r#"<svg class="g""#)
            && let (Some(open), Some(close)) = (
                out[at..].find('>').map(|i| at + i + 1),
                out[at..].find("</svg>").map(|i| at + i),
            )
        {
            let id = kit.id();
            let d: String = o
                .pieces
                .iter()
                .filter(|p| p.tone != Tone::Empty)
                .map(|p| p.d.as_str())
                .collect();
            out.insert_str(close, "</g>");
            out.insert_str(
                open,
                &format!(
                    r##"<defs><filter id="u{id}f" x="-.5" y="-.5" width="2" height="2"><feGaussianBlur stdDeviation="{}"/></filter><mask id="u{id}" maskUnits="userSpaceOnUse" x="0" y="0" width="{}" height="{}"><path d="{d}" fill="#fff" stroke="#000" stroke-width="{}" filter="url(#u{id}f)"/></mask></defs><g mask="url(#u{id})">"##,
                    r2(soft / 4.0), r2(p.w), r2(p.h), r2(soft)
                ),
            );
        }
        if let Some((e, _)) = self.effect("reflection", props, style) {
            let part = |n: &str, d: f64| e.num(n).map_or(d, |v| v / 100_000.0);
            let gap = e.num("dist").unwrap_or(0.0) / EMU;
            let fade = fade([
                part("stA", 1.0),
                part("stPos", 0.0) * 100.0,
                part("endA", 0.0),
                part("endPos", 1.0) * 100.0,
            ]);
            // 上下翻过来，离得越远越淡。
            let _ = write!(
                out,
                r#"<div class="s" aria-hidden="true" style="left:0;top:{}pt;width:{}pt;height:{}pt;transform:scaleY(-1);{fade}">{}</div>"#,
                r2(p.h + gap),
                r2(p.w),
                r2(p.h),
                out.clone()
            );
        }
        out
    }
}

/// 倒影越远越淡：从多浓、从哪儿起，到多淡、到哪儿止（百分比，倒过来以后从下往上）。
pub fn fade([a, from, b, to]: [f64; 4]) -> String {
    // 淡没了的那一截整个裁掉，不然印成 PDF 时边上留一条细线。
    let cut = if b < 0.005 { 100.0 - to } else { 0.0 };
    format!(
        "-webkit-mask-image:linear-gradient(to top,rgba(0,0,0,{}) {}%,rgba(0,0,0,{}) {}%);clip-path:inset({}% -50% 0);",
        r2(a),
        r2(from),
        r2(b),
        r2(to),
        r2(cut)
    )
}

pub fn dashes(name: &str) -> Vec<f64> {
    match name {
        "dash" => vec![4.0, 3.0],
        "dot" => vec![1.0, 3.0],
        "sysDot" => vec![1.0, 1.0],
        "sysDash" => vec![3.0, 1.0],
        "lgDash" => vec![8.0, 3.0],
        "dashDot" => vec![4.0, 3.0, 1.0, 3.0],
        "lgDashDot" => vec![8.0, 3.0, 1.0, 3.0],
        "lgDashDotDot" => vec![8.0, 3.0, 1.0, 3.0, 1.0, 3.0],
        "sysDashDot" => vec![3.0, 1.0, 1.0, 1.0],
        "sysDashDotDot" => vec![3.0, 1.0, 1.0, 1.0, 1.0, 1.0],
        _ => Vec::new(),
    }
}

/// 自己定的虚线：一对对的实、空，都是线宽的百分之几。
fn own_dashes(d: &El) -> Vec<f64> {
    let v: Vec<f64> = d
        .all("ds")
        .flat_map(|s| ["d", "sp"].map(|n| s.at(n).and_then(super::shapes::percent).unwrap_or(0.0)))
        .collect();
    if v.iter().sum::<f64>() > 0.0 {
        v
    } else {
        Vec::new()
    }
}

/// 图片怎么一格格地铺。
#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    /// 从对齐的地方再挪多少，磅。
    pub at: (f64, f64),
    pub scale: (f64, f64),
    /// 一格多大，磅；没说的照图片自己的大小。
    pub size: Option<(f64, f64)>,
    /// 横着、竖着相邻的两格互为镜像。
    pub flip: (bool, bool),
    /// 从形状的哪里铺起：0 是左上，1 是右下。
    pub near: (f64, f64),
    /// 只放一张，不重复。
    pub once: bool,
}

#[derive(Clone, Debug)]
pub struct Shadow {
    pub color: Color,
    pub blur: f64,
    pub at: (f64, f64),
    /// 比形状大出一圈多少。
    pub grow: f64,
    /// 变形，写成 CSS。
    pub warp: String,
    /// 垫在它下面的另一层：又发光又有影子的。
    pub under: Option<Box<Shadow>>,
}

/// 从中心往外的渐变是什么样的圈。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Round {
    /// PowerPoint 的圆：最远的角刚好到头。
    Circle,
    /// LibreOffice 的圆：直径是对角线。
    Radial,
    Ellipse,
    Rect,
}

#[derive(Clone, Debug)]
pub enum Fill {
    None,
    Solid(Color),
    Gradient {
        stops: Vec<(f64, Color)>,
        angle: f64,
        round: Option<(f64, f64, Round)>,
    },
    Picture {
        index: usize,
        crop: [f64; 4],
        into: [f64; 4],
        tile: Option<Tile>,
        alpha: f64,
    },
    Pattern {
        fore: Color,
        back: Color,
        name: String,
    },
}

/// 渐变写成 CSS。
fn ramp(fill: &Fill) -> Option<String> {
    let Fill::Gradient {
        stops,
        angle,
        round,
    } = fill
    else {
        return None;
    };
    let list: Vec<String> = stops
        .iter()
        .map(|(at, c)| format!("{} {}%", c.css(), r2(at * 100.0)))
        .collect();
    let list = list.join(",");
    Some(match round {
        Some((x, y, _)) => format!(
            "radial-gradient(at {}% {}%,{list})",
            r2(x * 100.0),
            r2(y * 100.0)
        ),
        None => format!("linear-gradient({}deg,{list})", r2(angle + 90.0)),
    })
}

/// 写在 CSS 里的一小张 SVG。
pub fn inline_svg(svg: &str) -> String {
    format!(
        "url(\"data:image/svg+xml,{}\")",
        svg.replace('%', "%25")
            .replace('#', "%23")
            .replace('<', "%3C")
            .replace('>', "%3E")
            .replace('"', "'")
    )
}

/// 字不是一种颜色填的（渐变、图案、图片），写成样式。
pub fn ink(fill: &Fill) -> Option<String> {
    let paint = match fill {
        // 底不铺到边：印成 PDF 时，框的边上会留下一圈淡淡的线。
        Fill::Gradient { .. } => format!(
            "{} center/calc(100% - 1.5px) calc(100% - 1.5px) no-repeat",
            ramp(fill)?
        ),
        Fill::Pattern { fore, back, name } => {
            let bits = bits(name)?;
            let svg = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8"><path d="M0 0H8V8H0Z" fill="{}"/><path d="{}" fill="{}"/></svg>"#,
                back.css(),
                dots(bits),
                fore.css()
            );
            format!("{} 0 0/6pt 6pt", inline_svg(&svg))
        }
        // 网址要等网页里的脚本来填；图片解不开的，脚本换成字自己的颜色。
        Fill::Picture {
            index, crop, tile, ..
        } => match tile {
            Some(_) => format!("var(--p{index}) 0 0/auto"),
            None => format!("var(--p{index}) {}", window(crop)),
        },
        _ => return None,
    };
    Some(format!(
        "background:{paint};-webkit-background-clip:text;-webkit-text-fill-color:transparent;"
    ))
}

/// 图片裁掉几边以后铺满整个框，写成 `background` 里的位置和大小。
fn window([l, t, r, b]: &[f64; 4]) -> String {
    let one = |near: f64, far: f64| {
        let all = near + far;
        let at = if all.abs() < 1e-6 { 0.0 } else { near / all };
        (r2(at * 100.0), r2(100.0 / (1.0 - all).max(1e-3)))
    };
    let ((x, w), (y, h)) = (one(*l, *r), one(*t, *b));
    format!("{x}% {y}%/{w}% {h}% no-repeat")
}

/// 单元格的底：样式，和垫在字下面的东西。
pub fn cell_back(fill: &Fill, kit: &mut Kit) -> (String, String) {
    let (css, html) = match fill {
        Fill::None => return Default::default(),
        Fill::Solid(c) => return (format!("background:{};", c.css()), String::new()),
        Fill::Gradient { .. } => {
            return (
                format!("background:{};", ramp(fill).unwrap_or_default()),
                String::new(),
            );
        }
        Fill::Picture {
            index,
            crop,
            into,
            tile: None,
            alpha,
        } => (
            String::new(),
            format!(
                r#"<div class="cf" style="left:{}%;top:{}%;width:{}%;height:{}%"><img data-p="{index}" style="position:absolute;left:{}%;top:{}%;width:{}%;height:{}%;opacity:{}"></div>"#,
                r2(into[0] * 100.0),
                r2(into[1] * 100.0),
                r2((1.0 - into[0] - into[2]) * 100.0),
                r2((1.0 - into[1] - into[3]) * 100.0),
                r2(-100.0 * crop[0] / (1.0 - crop[0] - crop[2]).max(1e-3)),
                r2(-100.0 * crop[1] / (1.0 - crop[1] - crop[3]).max(1e-3)),
                r2(100.0 / (1.0 - crop[0] - crop[2]).max(1e-3)),
                r2(100.0 / (1.0 - crop[1] - crop[3]).max(1e-3)),
                r2(*alpha)
            ),
        ),
        // 平铺的：格子多大都一样，不用知道单元格的大小。
        _ => {
            let (mut defs, mut body) = (String::new(), String::new());
            let empty = Outline::default();
            let ink = fill_attrs(fill, 0.0, 0.0, &mut defs, &mut body, &empty, kit);
            (
                String::new(),
                format!(
                    r#"<svg class="cf"><defs>{defs}</defs><rect width="100%" height="100%"{ink}/></svg>"#
                ),
            )
        }
    };
    (format!("{css}position:relative;z-index:0;"), html)
}

#[derive(Clone, Debug)]
pub struct Line {
    pub color: Color,
    pub width: f64,
    pub dash: Vec<f64>,
    pub cap: &'static str,
    pub join: &'static str,
    pub head: Option<(String, f64, f64)>,
    pub tail: Option<(String, f64, f64)>,
    pub strands: Strands,
    /// 不是一种颜色的线。
    pub paint: Option<Box<Fill>>,
}

/// 一条线由几股合成；粗细不同的，先说外侧（左侧）的。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Strands {
    #[default]
    One,
    Double,
    ThickThin,
    ThinThick,
    Triple,
}

impl Line {
    pub fn plain(color: Color, width: f64) -> Line {
        Line {
            color,
            width,
            dash: Vec::new(),
            cap: "butt",
            join: "miter",
            head: None,
            tail: None,
            strands: Strands::One,
            paint: None,
        }
    }

    /// 几股之间空着的地方写成蒙版，返回用它的属性。
    fn gaps(&self, d: &str, (w, h): (f64, f64), defs: &mut String, kit: &mut Kit) -> String {
        let room = self.width * 2.0 + 20.0;
        let stroke = |d: &str, k: f64, c: &str| {
            format!(
                r#"<path d="{d}" fill="none" stroke="{c}" stroke-width="{}" stroke-linejoin="{}"/>"#,
                r2(self.width * k),
                self.join
            )
        };
        let double = || stroke(d, 1.0 / 3.0, "#000");
        let thin_first = self.strands == Strands::ThinThick;
        let holes = match self.strands {
            Strands::One => return String::new(),
            Strands::Double => double(),
            Strands::Triple => stroke(d, 2.0 / 3.0, "#000") + &stroke(d, 1.0 / 3.0, "#fff"),
            // 空隙偏在一边：粗的在外，就在轮廓里侧。
            _ if d.contains('Z') => {
                let id = kit.id();
                let outside = if thin_first {
                    format!(
                        "M{0} {0}H{1}V{2}H{0}Z",
                        r2(-room),
                        r2(w + room),
                        r2(h + room)
                    )
                } else {
                    String::new()
                };
                let _ = write!(
                    defs,
                    r#"<clipPath id="u{id}"><path d="{outside}{d}" clip-rule="evenodd"/></clipPath>"#
                );
                format!(
                    r#"<g clip-path="url(#u{id})">{}{}</g>"#,
                    stroke(d, 0.6, "#000"),
                    stroke(d, 0.2, "#fff")
                )
            }
            _ => {
                let by = self.width * if thin_first { -0.2 } else { 0.2 };
                geometry::aside(d, by).map_or_else(double, |d| stroke(&d, 0.2, "#000"))
            }
        };
        let id = kit.id();
        let _ = write!(
            defs,
            r##"<mask id="u{id}" maskUnits="userSpaceOnUse" x="{0}" y="{0}" width="{1}" height="{2}"><path d="M{0} {0}h{1}v{2}H{0}Z" fill="#fff"/>{holes}</mask>"##,
            r2(-room),
            r2(w + room * 2.0),
            r2(h + room * 2.0)
        );
        format!(r#" mask="url(#u{id})""#)
    }

    /// SVG 里描边的属性。
    pub fn attrs(&self) -> String {
        self.attrs_in(&self.color.css())
    }

    /// 用 `ink` 描边。
    fn attrs_in(&self, ink: &str) -> String {
        let mut s = format!(
            r#" stroke="{ink}" stroke-width="{}" stroke-linejoin="{}""#,
            r2(self.width),
            self.join
        );
        if self.cap != "butt" {
            let _ = write!(s, r#" stroke-linecap="{}""#, self.cap);
        }
        if !self.dash.is_empty() {
            // 圆头、方头的线，两头各多出半个线宽，算在空隙里。
            let ends = if self.cap == "butt" { 0.0 } else { 1.0 };
            let v: Vec<String> = self
                .dash
                .iter()
                .enumerate()
                .map(|(i, d)| {
                    if i % 2 == 0 {
                        (d - ends).max(0.01)
                    } else {
                        d + ends
                    }
                })
                .map(|d| r2(d * self.width.max(0.5)).to_string())
                .collect();
            let _ = write!(s, r#" stroke-dasharray="{}""#, v.join(" "));
        }
        s
    }
}

fn family_of(css: &str) -> Option<&str> {
    Some(css.split_once("font-family:")?.1.split_once(';')?.0)
}

/// 做一份网页时攒下来的东西：图片、样式、编号。
pub struct Kit {
    pub pkg: Option<Package>,
    pub pics: Pictures,
    styles: HashMap<String, usize>,
    sheet: String,
    /// 一组字体里排在最前面的那个有没有粗体。
    bold: HashMap<String, bool>,
    /// 中日韩字体的行高：一组字体 → 倍数；哪些样式用了它。
    line: HashMap<String, Option<f32>>,
    /// 一组字体里排在最前面的那个，基线以上占多少。
    rise: HashMap<String, f64>,
    /// 按 LibreOffice 的规矩排行距；一组字体 → 上沿、下沿。
    pub open: bool,
    span: HashMap<String, (f32, f32)>,
    /// 没有斜体的字体：原名 → 换个名字再声明一遍。
    slant: HashMap<String, Option<String>>,
    pub tall: Vec<(usize, f32)>,
    /// 图表引用的格子里是什么；没有工作簿可查的时候是空的。
    pub cells: Option<Lookup>,
    /// 整份文件用什么语言，图表里没写语言的字按它挑字体。
    pub lang: String,
    next: usize,
    /// 引用着、但不在文件里的图片。
    outside: HashSet<String>,
    /// 别的没显示出来的东西，给用户看的话。
    lacks: Vec<String>,
}

/// 一块格子里的内容。
#[derive(Default)]
pub struct Found {
    /// 每格写着什么，数字写成最短的小数。
    pub list: Vec<Option<String>>,
    pub numeric: bool,
    /// 第一格的数字格式。
    pub code: String,
    /// 有几行又有几列的：多级的分类，里层在前。
    pub levels: Vec<Vec<Option<String>>>,
}

pub type Lookup = Box<dyn Fn(&str) -> Found>;

impl Kit {
    pub fn new(pkg: Option<Package>) -> Kit {
        Kit {
            pkg,
            pics: Pictures::default(),
            styles: HashMap::new(),
            sheet: String::new(),
            bold: HashMap::new(),
            line: HashMap::new(),
            slant: HashMap::new(),
            tall: Vec::new(),
            rise: HashMap::new(),
            open: false,
            span: HashMap::new(),
            cells: None,
            lang: String::new(),
            next: 0,
            outside: HashSet::new(),
            lacks: Vec::new(),
        }
    }

    pub fn id(&mut self) -> usize {
        self.next += 1;
        self.next
    }

    /// 同样的样式只写一份，返回类名。
    pub fn class(&mut self, css: &str) -> String {
        let css = self.embolden(css);
        let css = &*self.slanted(css);
        let n = self.styles.len();
        let i = *self.styles.entry(css.to_owned()).or_insert(n);
        if i == n {
            let _ = writeln!(self.sheet, ".y{i}{{{css}}}");
            if let Some(f) = family_of(css)
                && let Some(k) = self.word_line(f)
            {
                self.tall.push((i, k));
            }
        }
        format!("y{i}")
    }

    /// Edge 给没有粗体的字体（宋体、楷体……）凑的粗体，印成 PDF 就没了；自己描粗。
    fn embolden<'a>(&mut self, css: &'a str) -> std::borrow::Cow<'a, str> {
        match family_of(css) {
            Some(f)
                if css.contains(BOLD)
                    && !css.contains("-webkit-text-stroke")
                    && !self.has_bold(f) =>
            {
                css.replacen(BOLD, "-webkit-text-stroke:.035em currentcolor;", 1)
                    .into()
            }
            _ => css.into(),
        }
    }

    /// 斜体也一样会丢。换成 `@font-face` 引用同一个字体，Edge 就自己把字倾斜。
    fn slanted<'a>(&mut self, css: std::borrow::Cow<'a, str>) -> std::borrow::Cow<'a, str> {
        let Some(list) = family_of(&css).filter(|_| css.contains("font-style:italic")) else {
            return css;
        };
        let names = || list.split(',').map(|n| n.trim().trim_matches('\''));
        let mut setter = crate::typeset::setter();
        let Some(first) = names()
            .find(|n| setter.has_italic(n).is_some())
            .map(str::to_owned)
        else {
            return css;
        };
        let lacks = setter.has_italic(&first) == Some(false);
        drop(setter);
        let n = self.slant.len();
        let sheet = &mut self.sheet;
        let alias = self.slant.entry(first.clone()).or_insert_with(|| {
            lacks.then(|| {
                let _ = writeln!(sheet, "@font-face{{font-family:i{n};src:local('{first}')}}");
                format!("i{n}")
            })
        });
        match alias {
            Some(a) => css
                .replacen("font-family:", &format!("font-family:{a},"), 1)
                .into(),
            None => css,
        }
    }

    pub fn has_bold(&mut self, family: &str) -> bool {
        if let Some(b) = self.bold.get(family) {
            return *b;
        }
        let mut setter = crate::typeset::setter();
        let b = family
            .split(',')
            .find_map(|n| setter.has_bold(n.trim().trim_matches('\'')))
            .unwrap_or(true);
        self.bold.insert(family.to_owned(), b);
        b
    }

    /// PowerPoint 的一行不管什么字体都是字号的 1.2 倍，基线在哪看字体：各自摊到 1.2 倍，取最高的上半和
    /// 最深的下半，再摊一次。返回基线以上占几成。
    pub fn line_vars(&mut self, latin: &str, ea: &str, east: bool) -> String {
        let (latin, ea) = (family(&[latin]), family(&[ea]));
        if !self.open {
            let b = if east {
                self.rise(&[&latin, &ea])
            } else {
                self.rise(&[&latin])
            };
            return format!("--b:{};", (b * 1000.0).round() / 1000.0);
        }
        let f = if east { ea } else { latin };
        let (up, down) = *self.span.entry(f).or_insert_with_key(|f| {
            let mut setter = crate::typeset::setter();
            f.split(',')
                .find_map(|n| setter.span(n.trim().trim_matches('\'')))
                .unwrap_or((0.93, 0.24))
        });
        format!("--b:{:.3};--h:{:.3};", up / (up + down), up + down)
    }

    fn rise(&mut self, families: &[&str]) -> f64 {
        let (mut up, mut down) = (0.0f64, 0.0f64);
        for f in families {
            let k = if let Some(k) = self.rise.get(*f) {
                *k
            } else {
                let mut setter = crate::typeset::setter();
                let k = f
                    .split(',')
                    .find_map(|n| setter.rise(n.trim().trim_matches('\'')))
                    .map_or(0.8, f64::from);
                self.rise.insert((*f).to_owned(), k);
                k
            };
            (up, down) = (up.max(k), down.max(1.0 - k));
        }
        if up + down > 0.0 {
            up / (up + down)
        } else {
            0.8
        }
    }

    /// 排在最前面的、装了的那个字体说了算。
    fn word_line(&mut self, family: &str) -> Option<f32> {
        if let Some(k) = self.line.get(family) {
            return *k;
        }
        let mut setter = crate::typeset::setter();
        let first = family
            .split(',')
            .map(|n| n.trim().trim_matches('\''))
            .find(|n| setter.has_bold(n).is_some());
        let k = first.and_then(|n| setter.word_line(n));
        self.line.insert(family.to_owned(), k);
        k
    }

    pub fn css(&self) -> &str {
        &self.sheet
    }

    /// 坏了、没显示出来的，给用户看的话。`broken` 是浏览器解不开的图片数。
    pub fn torn(&self, broken: usize) -> Vec<String> {
        let bad = self.pkg.as_ref().map_or(0, Package::damaged);
        let lost = self.pics.known.values().filter(|i| i.is_none()).count();
        let others = bad.saturating_sub(lost);
        let lost = lost + broken;
        let pictures = tf!("{n} 张图片未显示", n = lost);
        let others = (others > 0).then(|| tf!("已跳过 {n} 处损坏的数据", n = others));
        let pictures = (lost > 0).then_some(pictures);
        let linked = self.outside.len();
        let linked = (linked > 0).then(|| tf!("{n} 张链接的外部图片未显示", n = linked));
        pictures
            .into_iter()
            .chain(linked)
            .chain(self.pkg.iter().flat_map(|p| p.lacks.iter().cloned()))
            .chain(self.lacks.iter().cloned())
            .chain(others)
            .collect()
    }

    /// 有东西没显示出来，说一声；同样的话只说一遍。
    pub fn lack(&mut self, what: &str) {
        if !self.lacks.iter().any(|l| l == what) {
            self.lacks.push(what.to_owned());
        }
    }

    /// `id` 引用的图片不在文件里：记下来，返回 `true`。
    pub fn is_outside(&mut self, rels: &Rels, id: &str) -> bool {
        let to = rels.outside(id).map(str::to_owned);
        let found = to.is_some();
        self.outside.extend(to);
        found
    }

    pub fn picture(&mut self, path: &str) -> Option<usize> {
        if let Some(&i) = self.pics.known.get(path) {
            return i;
        }
        let i = self
            .pkg
            .as_ref()
            .and_then(|p| p.read(path))
            .and_then(|b| self.pics.add(&b));
        self.pics.known.insert(path.to_owned(), i);
        i
    }

    /// 图片，照着老的 VML 里 `imagedata` 写明的办法重新着色。
    pub fn tinted(&mut self, path: &str, data: Option<&El>) -> Option<usize> {
        let changes = data.map(Recolor::vml).unwrap_or_default();
        if !changes.is_empty()
            && let Some(i) = self.recolored(path, &changes)
        {
            return i;
        }
        self.picture(path)
    }

    /// 重新着色的图片；外面一层是 `None` 的，这张图改不了。
    fn recolored(&mut self, path: &str, changes: &[Recolor]) -> Option<Option<usize>> {
        let key = format!("{path}{changes:?}");
        if let Some(&i) = self.pics.known.get(&key) {
            return Some(i);
        }
        let bytes = self.pkg.as_ref()?.read(path)?;
        let mut image = crate::pixels::decode_rgba("picture", &bytes)?;
        for px in image.data.chunks_exact_mut(4) {
            changes.iter().for_each(|c| c.apply(px));
        }
        let i = png(&image).and_then(|b| self.pics.add(&b));
        self.pics.known.insert(key, i);
        Some(i)
    }

    /// `blip` 引用的图片，照着写明的办法重新着色；有矢量版的用矢量版。
    pub fn blip(&mut self, blip: &El, look: &Look<'_>) -> Option<usize> {
        let rels = look.rels;
        let changes: Vec<Recolor> = blip
            .kids
            .iter()
            .filter_map(|k| Recolor::read(k, look))
            .collect();
        if !changes.is_empty()
            && let Some(p) = blip.at("r:embed").and_then(|id| rels.target(id))
            && let Some(i) = self.recolored(p, &changes)
        {
            return i;
        }
        let svg = blip.find("svgBlip").and_then(|s| s.at("r:embed"));
        let own = [svg, blip.at("r:embed")]
            .into_iter()
            .flatten()
            .find_map(|id| {
                rels.target(id)
                    .map(str::to_owned)
                    .and_then(|p| self.picture(&p))
            });
        if own.is_none() {
            for id in ["r:embed", "r:link"].iter().filter_map(|k| blip.at(k)) {
                self.is_outside(rels, id);
            }
        }
        own
    }
}

const BOLD: &str = "font-weight:700;";

/// 图片的重新着色。
#[derive(Debug)]
enum Recolor {
    Two(Color, Color),
    Light { bright: f64, contrast: f64 },
    Gray,
    Two256(f64),
    Clear(Color, Color),
}

impl Recolor {
    fn read(e: &El, look: &Look<'_>) -> Option<Recolor> {
        let v = |n: &str| e.num(n).unwrap_or(0.0) / 100_000.0;
        Some(match &*e.name {
            "duotone" => {
                let mut c = e.kids.iter().filter_map(|k| look.color(k));
                Recolor::Two(c.next()?, c.next()?)
            }
            "lum" if v("bright") != 0.0 || v("contrast") != 0.0 => Recolor::Light {
                bright: v("bright"),
                contrast: v("contrast"),
            },
            "grayscl" => Recolor::Gray,
            "biLevel" => Recolor::Two256(v("thresh")),
            "clrChange" => Recolor::Clear(
                look.color_in(e.kid("clrFrom")?)?,
                look.color_in(e.kid("clrTo")?)?,
            ),
            _ => return None,
        })
    }

    /// 老的 VML 的写法：对比度是倍数，亮度是加上去的数。
    fn vml(e: &El) -> Vec<Recolor> {
        let v = |n: &str, d: f64| {
            let v = e.at(n).map(str::trim);
            v.and_then(|v| match v.strip_suffix('f') {
                Some(f) => number(f).map(|f| f / 65536.0),
                None => number(v),
            })
            .unwrap_or(d)
        };
        let mut out = Vec::new();
        let (gain, black) = (v("gain", 1.0).max(0.0), v("blacklevel", 0.0));
        if (gain - 1.0).abs() > 0.01 || black.abs() > 0.01 {
            out.push(Recolor::Light {
                bright: black * 2.0,
                contrast: if gain <= 1.0 {
                    gain - 1.0
                } else {
                    1.0 - 1.0 / gain
                },
            });
        }
        if e.flag("bilevel") == Some(true) {
            out.push(Recolor::Two256(0.5));
        } else if e.flag("grayscale") == Some(true) {
            out.push(Recolor::Gray);
        }
        let clear = e
            .at("chromakey")
            .and_then(|c| Color::hex(c.split(' ').next().unwrap_or(c)));
        out.extend(clear.map(|c| Recolor::Clear(c, Color { a: 0.0, ..c })));
        out
    }

    fn apply(&self, px: &mut [u8]) {
        let rgb = [0, 1, 2].map(|i| f64::from(px[i]) / 255.0);
        let light = Color { rgb, a: 1.0 }.light();
        let (out, a) = match self {
            Recolor::Two(a, b) => (
                [0, 1, 2].map(|i| a.rgb[i] + (b.rgb[i] - a.rgb[i]) * light),
                1.0,
            ),
            Recolor::Light { bright, contrast } => {
                let k = if *contrast > 0.0 {
                    1.0 / (1.0 - contrast.min(0.99))
                } else {
                    1.0 + contrast
                };
                // 亮度一半加在调对比度之前，一半在后；全加在后面，“冲蚀”就成了一片白。
                let b = bright / 2.0;
                (rgb.map(|c| (c + b - 0.5) * k + 0.5 + b), 1.0)
            }
            Recolor::Gray => ([light; 3], 1.0),
            Recolor::Two256(t) => ([if light >= *t { 1.0 } else { 0.0 }; 3], 1.0),
            Recolor::Clear(from, to) => {
                if (0..3).any(|i| (from.rgb[i] - rgb[i]).abs() > 0.012) {
                    return;
                }
                (to.rgb, to.a)
            }
        };
        let c = Color { rgb: out, a }.to_bytes();
        px[..3].copy_from_slice(&c[..3]);
        px[3] = (f64::from(px[3]) * a) as u8;
    }
}

#[derive(Default)]
pub struct Pictures {
    /// `data:` 网址和像素大小。
    pub list: Vec<(String, (f64, f64))>,
    /// 哪几张带透明的地方。
    clear: HashSet<usize>,
    known: HashMap<String, Option<usize>>,
    /// 内容一样的只换算一次：长度和散列值。
    same: HashMap<(usize, u64), Option<usize>>,
}

impl Pictures {
    /// 照 `key` 画过的图片；外面一层是 `None` 的还没画过。
    pub fn made(&self, key: &str) -> Option<Option<usize>> {
        self.known.get(key).copied()
    }

    pub fn keep(&mut self, key: String, index: Option<usize>) {
        self.known.insert(key, index);
    }

    /// 在网页里把图片放进脚本的数组 `P`。一张一段脚本，跑完就拿掉：全写在一段里的，
    /// 图片合起来几百兆时浏览器装不下那么长的字。
    pub fn write<'a>(list: impl Iterator<Item = &'a str>, out: &mut String) {
        out.push_str(
            "<script>const P=[],put=d=>{P.push(d);document.currentScript.remove()}</script>",
        );
        for data in list {
            out.push_str("<script>put(\"");
            out.push_str(data);
            out.push_str("\")</script>");
        }
    }

    pub fn add(&mut self, b: &[u8]) -> Option<usize> {
        let key = (
            b.len(),
            BuildHasherDefault::<DefaultHasher>::new().hash_one(b),
        );
        if let Some(i) = self.same.get(&key) {
            return *i;
        }
        let i = self.convert(b);
        self.same.insert(key, i);
        i
    }

    fn convert(&mut self, b: &[u8]) -> Option<usize> {
        let head = &b[..b.len().min(400)];
        let kind = if b.starts_with(b"\x89PNG") {
            "image/png"
        } else if b.starts_with(b"\xFF\xD8") {
            "image/jpeg"
        } else if b.starts_with(b"GIF8") {
            "image/gif"
        } else if b.starts_with(b"RIFF") && b.get(8..12) == Some(b"WEBP") {
            "image/webp"
        } else if head.windows(4).any(|w| w == b"<svg") {
            "image/svg+xml"
        } else {
            ""
        };
        let (kind, data, size) = if kind.is_empty() {
            let image = crate::pixels::decode_rgba("picture", b)?;
            let size = (f64::from(image.w), f64::from(image.h));
            ("image/png", png(&image)?, size)
        } else {
            (kind, b.to_vec(), measure(b).unwrap_or((0.0, 0.0)))
        };
        // PNG 的第 25 个字节：颜色里有没有透明度；调色板的看有没有 tRNS。
        if data.get(25).is_some_and(|k| *k >= 4) && kind == "image/png"
            || data[..data.len().min(4096)]
                .windows(4)
                .any(|w| w == b"tRNS")
        {
            self.clear.insert(self.list.len());
        }
        let data = base64::engine::general_purpose::STANDARD.encode(data);
        self.list.push((format!("data:{kind};base64,{data}"), size));
        Some(self.list.len() - 1)
    }
}

/// PNG、JPEG 的像素大小，只看文件头。
pub fn measure(b: &[u8]) -> Option<(f64, f64)> {
    let be = |i: usize| {
        Some(f64::from(u32::from_be_bytes(
            b.get(i..i + 4)?.try_into().ok()?,
        )))
    };
    if b.starts_with(b"\x89PNG") {
        return Some((be(16)?, be(20)?));
    }
    let mut i = 2;
    while b.get(i) == Some(&0xFF) {
        let (m, len) = (
            *b.get(i + 1)?,
            usize::from(u16::from_be_bytes([*b.get(i + 2)?, *b.get(i + 3)?])),
        );
        if (0xC0..=0xCF).contains(&m) && !matches!(m, 0xC4 | 0xC8 | 0xCC) {
            let v = |k: usize| Some(f64::from(u16::from_be_bytes([*b.get(k)?, *b.get(k + 1)?])));
            return Some((v(i + 7)?, v(i + 5)?));
        }
        i += 2 + len;
    }
    None
}

/// 浏览器自己认得的图片是什么类型。
pub fn web_kind(b: &[u8]) -> Option<&'static str> {
    let head = &b[..b.len().min(400)];
    Some(match b {
        [0x89, b'P', b'N', b'G', ..] => "image/png",
        [0xFF, 0xD8, 0xFF, ..] => "image/jpeg",
        [b'G', b'I', b'F', b'8', ..] => "image/gif",
        [b'B', b'M', ..] => "image/bmp",
        _ if b.starts_with(b"RIFF") && b.get(8..12) == Some(b"WEBP") => "image/webp",
        _ if memchr::memmem::find(head, b"<svg").is_some() => "image/svg+xml",
        _ => return None,
    })
}

/// 图片写成 `data:` 网址；浏览器不认识的换成 PNG。
pub fn picture_url(b: &[u8]) -> Option<String> {
    let made;
    let (kind, b) = match web_kind(b) {
        Some(k) => (k, b),
        None => {
            made = png(&crate::pixels::decode_rgba("picture", b)?)?;
            ("image/png", &made[..])
        }
    };
    let data = base64::engine::general_purpose::STANDARD.encode(b);
    Some(format!("data:{kind};base64,{data}"))
}

pub fn png(image: &crate::pixels::Rgba) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, image.w, image.h);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.set_compression(png::Compression::Fast);
    e.write_header().ok()?.write_image_data(&image.data).ok()?;
    Some(out)
}

/// 形状摆在哪儿（点、度）。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Place {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub turn: f64,
    pub flip_h: bool,
    pub flip_v: bool,
}

impl Place {
    pub fn read(xfrm: &El) -> Option<Place> {
        let (off, ext) = (xfrm.kid("off")?, xfrm.kid("ext")?);
        Some(Place {
            x: off.num("x")? / EMU,
            y: off.num("y")? / EMU,
            w: ext.num("cx")? / EMU,
            h: ext.num("cy")? / EMU,
            turn: xfrm.num("rot").unwrap_or(0.0) / 60000.0,
            flip_h: xfrm.flag("flipH").unwrap_or(false),
            flip_v: xfrm.flag("flipV").unwrap_or(false),
        })
    }

    /// 组合里的坐标换到外面。
    pub fn within(self, group: &Place, inner: &Place) -> Place {
        let (kx, ky) = (
            if inner.w > 0.0 {
                group.w / inner.w
            } else {
                1.0
            },
            if inner.h > 0.0 {
                group.h / inner.h
            } else {
                1.0
            },
        );
        let mut p = self;
        // 转了 90 度左右的，宽和高各跟着另一个方向伸缩。
        let across = ((self.turn.rem_euclid(180.0)) - 90.0).abs() < 45.0;
        let (cx, cy) = (
            (self.x + self.w / 2.0 - inner.x) * kx,
            (self.y + self.h / 2.0 - inner.y) * ky,
        );
        (p.w, p.h) = if across {
            (self.w * ky, self.h * kx)
        } else {
            (self.w * kx, self.h * ky)
        };
        (p.x, p.y) = (cx - p.w / 2.0, cy - p.h / 2.0);
        if group.flip_h {
            p.x = group.w - p.x - p.w;
            p.flip_h = !p.flip_h;
            p.turn = -p.turn;
        }
        if group.flip_v {
            p.y = group.h - p.y - p.h;
            p.flip_v = !p.flip_v;
            p.turn = -p.turn;
        }
        p
    }

    pub fn css(&self) -> String {
        let mut s = format!(
            "left:{}pt;top:{}pt;width:{}pt;height:{}pt;",
            r2(self.x),
            r2(self.y),
            r2(self.w),
            r2(self.h)
        );
        if self.turn != 0.0 {
            let _ = write!(s, "transform:rotate({}deg);", r2(self.turn));
        }
        s
    }
}

/// 形状的轮廓。
pub fn outline(props: &El, w: f64, h: f64) -> Outline {
    if let Some(c) = props.kid("custGeom") {
        return geometry::custom(c, w, h);
    }
    let g = props.kid("prstGeom");
    let name = g.and_then(|g| g.at("prst")).unwrap_or("rect");
    geometry::preset(
        name,
        w,
        h,
        &geometry::adjustments(g.and_then(|g| g.kid("avLst"))),
    )
}

/// 把轮廓画成一张 SVG，左上角就是形状的左上角。
pub fn paint(
    o: &Outline,
    p: &Place,
    fill: &Fill,
    line: Option<&Line>,
    shadow: Option<&Shadow>,
    kit: &mut Kit,
) -> String {
    let (w, h) = (p.w, p.h);
    let mut defs = String::new();
    let mut body = String::new();
    let base = fill_attrs(fill, w, h, &mut defs, &mut body, o, kit);
    // 有透明处的图片，影子照着图片里的样子来。
    let cast = match (fill, shadow) {
        (Fill::Picture { index, .. }, Some(s))
            if kit.pics.clear.contains(index) && line.is_none() =>
        {
            let id = kit.id();
            let ([r, g, b], a) = (s.color.rgb, s.color.a);
            Some(format!(
                r#"<defs>{defs}<filter id="u{id}" x="0" y="0" width="1" height="1" color-interpolation-filters="sRGB"><feColorMatrix values="0 0 0 0 {r:.3} 0 0 0 0 {g:.3} 0 0 0 0 {b:.3} 0 0 0 {a:.3} 0"/></filter></defs><g filter="url(#u{id})">{body}</g>"#
            ))
        }
        _ => None,
    };
    // 渐变、图案画的线；横线竖线的框是扁的，至少按线宽铺。
    let ink = line.map(|l| match &l.paint {
        Some(f) => {
            let (w, h) = (w.max(l.width), h.max(l.width));
            let f = fill_attrs(f, w, h, &mut defs, &mut String::new(), o, kit);
            f.split('"').nth(1).unwrap_or("none").to_owned()
        }
        None => l.color.css(),
    });
    // 线头：写进描边的属性里；线本身要剪短多少，箭尖才露得出来。
    let mut ends = String::new();
    let mut cuts = [0.0; 2];
    if let Some(l) = line {
        for (i, e) in [&l.head, &l.tail].into_iter().enumerate() {
            if let Some((kind, ew, el)) = e {
                let id = kit.id();
                let a = Arrow::new(kind, *ew, *el, l.width);
                defs.push_str(&a.marker(id, l.color, i == 0));
                cuts[i] = a.cut;
                let which = if i == 0 { "start" } else { "end" };
                let _ = write!(ends, r#" marker-{which}="url(#u{id})""#);
            }
        }
    }
    for piece in &o.pieces {
        let f = match (piece.tone, fill) {
            (Tone::Empty, _) => r#" fill="none""#.to_owned(),
            (Tone::Shade(k), Fill::Solid(c)) => format!(r#" fill="{}""#, c.shade(k).css()),
            _ => base.clone(),
        };
        // 封口的没有线头。
        let open = !ends.is_empty() && !piece.d.contains('Z');
        let s = line
            .filter(|_| piece.stroke)
            .zip(ink.as_deref())
            .map(|(l, ink)| l.attrs_in(ink) + if open { &ends } else { "" })
            .unwrap_or_default();
        if s.is_empty() && f.contains("\"none\"") {
            continue;
        }
        let short = (open && !s.is_empty())
            .then(|| geometry::trim(&piece.d, cuts[0], cuts[1]))
            .flatten();
        let d = short.as_deref().unwrap_or(&piece.d);
        match line.filter(|l| l.strands != Strands::One && !s.is_empty()) {
            // 几股的线，中间透出下面的填充，所以两样分开画。
            Some(l) => {
                if !f.contains("\"none\"") {
                    let _ = write!(body, r#"<path d="{d}"{f} fill-rule="evenodd"/>"#);
                }
                let gaps = l.gaps(d, (w, h), &mut defs, kit);
                let _ = write!(body, r#"<path d="{d}" fill="none"{s}{gaps}/>"#);
            }
            None => {
                let _ = write!(body, r#"<path d="{d}"{f}{s} fill-rule="evenodd"/>"#);
            }
        }
        // 明暗不同的面，在图案、渐变上盖一层半透明的黑或白。
        if let (Tone::Shade(k), Fill::Gradient { .. } | Fill::Picture { .. }) = (piece.tone, fill) {
            let c = if k > 0.0 { "#fff" } else { "#000" };
            let _ = write!(
                body,
                r#"<path d="{}" fill="{c}" fill-opacity="{}"/>"#,
                piece.d,
                r2(k.abs())
            );
        }
    }
    if body.is_empty() {
        return String::new();
    }
    let flip = match (p.flip_h, p.flip_v) {
        (false, false) => "",
        (true, false) => "transform:scaleX(-1);",
        (false, true) => "transform:scaleY(-1);",
        (true, true) => "transform:scale(-1);",
    };
    // 太扁的 SVG，Edge 整个不画，横线竖线就没了。
    let size = format!(
        r#"width="{0}pt" height="{1}pt" viewBox="0 0 {0} {1}""#,
        r2(w.max(1.0)),
        r2(h.max(1.0))
    );
    let mut out = String::new();
    let below = shadow.and_then(|s| s.under.as_deref());
    for s in below.filter(|_| cast.is_none()).into_iter().chain(shadow) {
        let empty = matches!(fill, Fill::None);
        let _ = write!(
            out,
            r#"<svg class="g" {size} style="left:{}pt;top:{}pt;filter:blur({}pt);{}">"#,
            r2(s.at.0),
            r2(s.at.1),
            r2(s.blur),
            if s.warp.is_empty() { flip } else { &s.warp }
        );
        out.push_str(cast.as_deref().unwrap_or(""));
        for piece in o.pieces.iter().take(usize::from(cast.is_none())) {
            let css = s.color.css();
            let inside = if empty || piece.tone == Tone::Empty {
                "none"
            } else {
                &css
            };
            let _ = write!(
                out,
                r#"<path d="{}" fill="{inside}" stroke="{css}" stroke-width="{}"/>"#,
                piece.d,
                r2(line.map_or(0.0, |l| l.width) + s.grow * 2.0)
            );
        }
        out.push_str("</svg>");
    }
    let defs = if defs.is_empty() {
        defs
    } else {
        format!("<defs>{defs}</defs>")
    };
    let _ = write!(
        out,
        r#"<svg class="g" {size} style="{flip}">{defs}{body}</svg>"#
    );
    out
}

/// 一头的箭头，大小都是磅。
struct Arrow {
    kind: String,
    w: f64,
    l: f64,
    /// 线宽。
    line: f64,
    /// 线从这一头剪短多少。
    cut: f64,
}

impl Arrow {
    /// `w`、`l` 是线宽的几倍；细线按 2 磅算，不然看不见。
    fn new(kind: &str, w: f64, l: f64, line: f64) -> Arrow {
        let base = line.max(2.0);
        // 开口的箭头比实心的大半个线宽。
        let more = if kind == "arrow" { 0.5 } else { 0.0 };
        let (w, l) = ((w + more) * base, (l + more) * base);
        let cut = match kind {
            "diamond" | "oval" => 0.0,
            "arrow" => line.min(l * 0.8),
            // 线停在箭头里面：再往前，箭头就比线细了。
            "stealth" => l * 0.6,
            _ => l * 0.75,
        };
        Arrow {
            kind: kind.to_owned(),
            w,
            l,
            line,
            cut,
        }
    }

    fn marker(&self, id: usize, c: Color, start: bool) -> String {
        let (w, l) = (self.w, self.l);
        let (m, c) = (r2(w / 2.0), c.css());
        // 开口的箭头，两笔相接的尖角比交点还要靠前。
        let nose = (self.line / 2.0 * (w / 2.0).hypot(l) / (w / 2.0)).min(l / 2.0);
        let d = match &*self.kind {
            "arrow" => format!("M0 0L{} {m}L0 {}", r2(l - nose), r2(w)),
            "stealth" => format!("M0 0L{} {m}L0 {}L{} {m}Z", r2(l), r2(w), r2(l * 0.35)),
            "diamond" => format!("M0 {m}L{0} 0L{1} {m}L{0} {2}Z", r2(l / 2.0), r2(l), r2(w)),
            "oval" => format!(
                "M0 {m}A{0} {m} 0 1 1 {1} {m}A{0} {m} 0 1 1 0 {m}Z",
                r2(l / 2.0),
                r2(l)
            ),
            _ => format!("M0 0L{} {m}L0 {}Z", r2(l), r2(w)),
        };
        let at = match &*self.kind {
            "diamond" | "oval" => l / 2.0,
            _ => l - self.cut,
        };
        let paint = if self.kind == "arrow" {
            format!(
                r#"fill="none" stroke="{c}" stroke-width="{}""#,
                r2(self.line)
            )
        } else {
            format!(r#"fill="{c}""#)
        };
        let orient = if start { "auto-start-reverse" } else { "auto" };
        format!(
            r#"<marker id="u{id}" markerUnits="userSpaceOnUse" refX="{}" refY="{m}" markerWidth="{}" markerHeight="{}" orient="{orient}" overflow="visible"><path d="{d}" {paint}/></marker>"#,
            r2(at),
            r2(l),
            r2(w)
        )
    }
}

/// 一圈圈方框的渐变：SVG 没有，从中心到四边各铺一块直的。
fn rings(
    defs: &mut String,
    id: usize,
    (w, h): (f64, f64),
    (x, y): (f64, f64),
    list: &str,
    opaque: bool,
) {
    let mut ramps = String::new();
    let mut faces = String::new();
    let sides = [
        (
            "l",
            (0.0, y),
            format!("M{0} {1}L0 0V{2}Z", r2(x), r2(y), r2(h)),
            format!("M0 0H{}V{}H0Z", r2(x), r2(h)),
        ),
        (
            "r",
            (w, y),
            format!("M{0} {1}L{3} 0V{2}Z", r2(x), r2(y), r2(h), r2(w)),
            format!("M{0} 0H{1}V{2}H{0}Z", r2(x), r2(w), r2(h)),
        ),
        (
            "t",
            (x, 0.0),
            format!("M{} {}L0 0H{}Z", r2(x), r2(y), r2(w)),
            String::new(),
        ),
        (
            "b",
            (x, h),
            format!("M{} {}L0 {}H{}Z", r2(x), r2(y), r2(h), r2(w)),
            String::new(),
        ),
    ];
    for (n, to, wedge, half) in &sides {
        if (to.0 - x).abs().max((to.1 - y).abs()) < 0.01 {
            continue;
        }
        let _ = write!(
            ramps,
            r#"<linearGradient id="u{id}{n}" gradientUnits="userSpaceOnUse" x1="{}" y1="{}" x2="{}" y2="{}">{list}</linearGradient>"#,
            r2(x),
            r2(y),
            r2(to.0),
            r2(to.1)
        );
        // 不透明时左右两块先铺满，上下两块盖上去，接缝就看不出来；半透明的不能叠。
        let (d, crisp) = if opaque && !half.is_empty() {
            (half, "")
        } else {
            (
                wedge,
                if opaque {
                    ""
                } else {
                    r#" shape-rendering="crispEdges""#
                },
            )
        };
        let _ = write!(faces, r#"<path d="{d}" fill="url(#u{id}{n})"{crisp}/>"#);
    }
    let _ = write!(
        defs,
        r#"{ramps}<pattern id="u{id}" width="{}" height="{}" patternUnits="userSpaceOnUse">{faces}</pattern>"#,
        r2(w),
        r2(h)
    );
}

/// 填充写成属性；图片这类先往 `defs`、`body` 里放东西。
fn fill_attrs(
    fill: &Fill,
    w: f64,
    h: f64,
    defs: &mut String,
    body: &mut String,
    o: &Outline,
    kit: &mut Kit,
) -> String {
    match fill {
        Fill::None => r#" fill="none""#.into(),
        Fill::Solid(c) => format!(r#" fill="{}""#, c.css()),
        Fill::Gradient {
            stops,
            angle,
            round,
        } => {
            let id = kit.id();
            let list: String = stops
                .iter()
                .map(|(at, c)| {
                    let solid = Color { a: 1.0, ..*c }.css();
                    format!(
                        r#"<stop offset="{}" stop-color="{solid}" stop-opacity="{}"/>"#,
                        r2(*at),
                        r2(c.a)
                    )
                })
                .collect();
            if let Some((x, y, Round::Rect)) = round {
                rings(
                    defs,
                    id,
                    (w, h),
                    (w * x, h * y),
                    &list,
                    stops.iter().all(|s| s.1.a >= 1.0),
                );
            } else if let Some((x, y, kind)) = round {
                let (cx, cy) = (w * x, h * y);
                let (r, squash) = match kind {
                    Round::Radial => (w.hypot(h) / 2.0, String::new()),
                    Round::Ellipse => {
                        let k = h / w.max(1e-6);
                        (
                            w * std::f64::consts::FRAC_1_SQRT_2,
                            format!(
                                r#" gradientTransform="matrix(1 0 0 {k:.5} 0 {})""#,
                                r2(cy * (1.0 - k))
                            ),
                        )
                    }
                    _ => (
                        w.max(h) * (x.max(1.0 - x)).hypot(y.max(1.0 - y)),
                        String::new(),
                    ),
                };
                let _ = write!(
                    defs,
                    r#"<radialGradient id="u{id}" gradientUnits="userSpaceOnUse" cx="{}" cy="{}" r="{}"{squash}>{list}</radialGradient>"#,
                    r2(cx),
                    r2(cy),
                    r2(r)
                );
            } else {
                let a = angle.to_radians();
                let half = (w * a.cos().abs() + h * a.sin().abs()) / 2.0;
                let (dx, dy) = (a.cos() * half, a.sin() * half);
                let _ = write!(
                    defs,
                    r#"<linearGradient id="u{id}" gradientUnits="userSpaceOnUse" x1="{}" y1="{}" x2="{}" y2="{}">{list}</linearGradient>"#,
                    r2(w / 2.0 - dx),
                    r2(h / 2.0 - dy),
                    r2(w / 2.0 + dx),
                    r2(h / 2.0 + dy)
                );
            }
            format!(r#" fill="url(#u{id})""#)
        }
        Fill::Pattern { fore, back, name } => {
            let id = kit.id();
            let Some(bits) = bits(name) else {
                hatch(defs, id, name, *fore, *back);
                return format!(r#" fill="url(#u{id})""#);
            };
            let _ = write!(
                defs,
                r#"<pattern id="u{id}" width="8" height="8" patternUnits="userSpaceOnUse" patternTransform="scale(.75)"><path d="M0 0H8V8H0Z" fill="{}"/><path d="{}" fill="{}"/></pattern>"#,
                back.css(),
                dots(bits),
                fore.css()
            );
            format!(r#" fill="url(#u{id})""#)
        }
        Fill::Picture {
            index,
            crop,
            into,
            tile,
            alpha,
        } => {
            let fade = if *alpha < 0.999 {
                format!(r#" opacity="{}""#, r2(*alpha))
            } else {
                String::new()
            };
            if let Some(t) = tile {
                let id = kit.id();
                let (pw, ph) = kit.pics.list.get(*index).map_or((96.0, 96.0), |p| p.1);
                let (pw, ph) = t.size.unwrap_or((
                    pw.max(1.0) * 0.75 * t.scale.0,
                    ph.max(1.0) * 0.75 * t.scale.1,
                ));
                let (x, y) = (t.at.0 + (w - pw) * t.near.0, t.at.1 + (h - ph) * t.near.1);
                let (pw, ph) = (r2(pw.max(0.1)), r2(ph.max(0.1)));
                let one = format!(
                    r#"<image data-p="{index}" width="{pw}" height="{ph}" preserveAspectRatio="none"{fade}"#
                );
                // 镜像的，两格（四格）凑成一格来铺。
                let mut cell = format!("{one}/>");
                let turned = [
                    (t.flip.0, "-1 0 0 1", pw * 2.0, 0.0),
                    (t.flip.1, "1 0 0 -1", 0.0, ph * 2.0),
                    (t.flip.0 && t.flip.1, "-1 0 0 -1", pw * 2.0, ph * 2.0),
                ];
                for (_, m, x, y) in turned.iter().filter(|t| t.0) {
                    let _ = write!(
                        cell,
                        r#"{one} transform="matrix({m} {} {})"/>"#,
                        r2(*x),
                        r2(*y)
                    );
                }
                let many = |on: bool| match (t.once, on) {
                    (true, _) => 1000.0,
                    (_, true) => 2.0,
                    _ => 1.0,
                };
                let _ = write!(
                    defs,
                    r#"<pattern id="u{id}" x="{}" y="{}" width="{}" height="{}" patternUnits="userSpaceOnUse">{cell}</pattern>"#,
                    r2(x),
                    r2(y),
                    r2(pw * many(t.flip.0)),
                    r2(ph * many(t.flip.1))
                );
                return format!(r#" fill="url(#u{id})""#);
            }
            // 裁掉的边、往里收的边，都换算成整张图该摆多大。
            let (bx, by) = (w * into[0], h * into[1]);
            let (bw, bh) = (w * (1.0 - into[0] - into[2]), h * (1.0 - into[1] - into[3]));
            let (kx, ky) = (
                (1.0 - crop[0] - crop[2]).max(1e-3),
                (1.0 - crop[1] - crop[3]).max(1e-3),
            );
            let (iw, ih) = (bw / kx, bh / ky);
            let id = kit.id();
            let d: String = o
                .pieces
                .iter()
                .filter(|p| p.tone != Tone::Empty)
                .map(|p| p.d.as_str())
                .collect();
            let _ = write!(
                defs,
                r#"<clipPath id="u{id}"><path d="{d}" clip-rule="evenodd"/></clipPath>"#
            );
            let _ = write!(
                body,
                r#"<g clip-path="url(#u{id})"><image data-p="{index}" x="{}" y="{}" width="{}" height="{}" preserveAspectRatio="none"{fade}/></g>"#,
                r2(bx - iw * crop[0]),
                r2(by - ih * crop[1]),
                r2(iw),
                r2(ih)
            );
            r#" fill="none""#.into()
        }
    }
}

/// 图案填充：Windows 自带的 8 × 8 点阵，一行一个字节，高位在左。不认识的名字返回 `None`。
fn bits(name: &str) -> Option<u64> {
    Some(match name {
        "pct5" => 0x8000_0000_0800_0000,
        "pct10" => 0x8000_0800_8000_0800,
        "pct20" => 0x8800_2200_8800_2200,
        "pct25" => 0x8822_8822_8822_8822,
        "pct30" => 0xAA44_AA11_AA44_AA11,
        "pct40" => 0xAA55_AA51_AA55_AA15,
        "pct50" => 0xAA55_AA55_AA55_AA55,
        "pct60" => 0xEE55_BB55_EE55_BB55,
        "pct70" => 0x77DD_77DD_77DD_77DD,
        "pct75" => 0x77FF_DDFF_77FF_DDFF,
        "pct80" => 0xEFFF_FEFF_EFFF_FEFF,
        "pct90" => 0xFFFF_FFF7_FFFF_FF7F,
        "horz" => 0xFF00_0000_0000_0000,
        "vert" => 0x8080_8080_8080_8080,
        "ltHorz" => 0xFF00_0000_FF00_0000,
        "ltVert" => 0x8888_8888_8888_8888,
        "dkHorz" => 0xFFFF_0000_FFFF_0000,
        "dkVert" => 0xCCCC_CCCC_CCCC_CCCC,
        "narHorz" => 0xFF00_FF00_FF00_FF00,
        "narVert" => 0x5555_5555_5555_5555,
        "dashHorz" => 0xF000_0000_0F00_0000,
        "dashVert" => 0x8080_8080_0808_0808,
        "cross" => 0xFF80_8080_8080_8080,
        "dnDiag" => 0x8040_2010_0804_0201,
        "upDiag" => 0x0102_0408_1020_4080,
        "ltDnDiag" => 0x8844_2211_8844_2211,
        "ltUpDiag" => 0x1122_4488_1122_4488,
        "dkDnDiag" => 0xCC66_3399_CC66_3399,
        "dkUpDiag" => 0x3366_CC99_3366_CC99,
        "wdDnDiag" => 0xC1E0_7038_1C0E_0783,
        "wdUpDiag" => 0x8307_0E1C_3870_E0C1,
        "dashDnDiag" => 0x0000_8844_2211_0000,
        "dashUpDiag" => 0x0000_1122_4488_0000,
        "diagCross" => 0x8142_2418_1824_4281,
        "smCheck" => 0x9966_6699_9966_6699,
        "lgCheck" => 0xF0F0_F0F0_0F0F_0F0F,
        "smGrid" => 0xFF88_8888_FF88_8888,
        "lgGrid" => 0xFF80_8080_8080_8080,
        "dotGrid" => 0xAA00_8000_8000_8000,
        "smConfetti" => 0x8008_4002_1001_2004,
        "lgConfetti" => 0xB130_031B_D8C0_0C8D,
        "horzBrick" => 0xFF80_8080_FF08_0808,
        "diagBrick" => 0x0102_0408_1824_4281,
        "solidDmnd" => 0x1038_7CFE_7C38_1000,
        "openDmnd" => 0x8244_2810_2844_8201,
        "dotDmnd" => 0x8000_2200_0800_2200,
        "plaid" => 0xAA55_AA55_F0F0_F0F0,
        "sphere" => 0x7789_8F8F_7798_F8F8,
        "weave" => 0x8854_2245_8814_2251,
        "divot" => 0x0010_0810_0080_0180,
        "shingle" => 0x0384_4830_0C02_0101,
        "wave" => 0x0018_25C0_0018_25C0,
        "trellis" => 0xFF66_FF99_FF66_FF99,
        "zigZag" => 0x8142_2418_8142_2418,
        _ if name.starts_with("hatch:") => return None,
        _ => 0xAA55_AA55_AA55_AA55,
    })
}

/// 点阵写成路径：相邻的几行一样的合成一块，拼缝处才不会漏出底色。
fn dots(bits: u64) -> String {
    let rows = bits.to_be_bytes();
    let mut out = String::new();
    let mut y = 0;
    while y < 8 {
        let mut h = 1;
        while y + h < 8 && rows[y + h] == rows[y] {
            h += 1;
        }
        let mut x = 0;
        while x < 8 {
            let from = x;
            while x < 8 && rows[y] & (0x80 >> x) != 0 {
                x += 1;
            }
            if x > from {
                let w = x - from;
                let _ = write!(out, "M{from} {y}h{w}v{h}h-{w}z");
            }
            x += 1;
        }
        y += h;
    }
    out
}

/// 开放文档的阴影线：`hatch:间距:角度:几重`，间距是磅，角度逆时针。每个方向一组平行线。
fn hatch(defs: &mut String, id: usize, name: &str, fore: Color, back: Color) {
    let mut n = name.split(':').skip(1).map(|v| number(v).unwrap_or(0.0));
    let (gap, angle, fold) = (
        n.next().unwrap_or(3.0).clamp(0.5, 200.0),
        n.next().unwrap_or(0.0),
        n.next().unwrap_or(1.0) as usize,
    );
    // 线画在一格的中间：贴着边的，有一半会被裁掉。
    let (side, mut lines) = match fold {
        // 斜着的线和横竖的线间距一样时，七格里正好放得下五条，差百分之一。
        3.. => (gap * 7.0, String::new()),
        _ => (gap, String::new()),
    };
    for i in 0..if fold >= 3 { 7 } else { 1 } {
        let v = r2(gap * (f64::from(i) + 0.5));
        let _ = write!(lines, "M0 {v}H{0}", r2(side));
        if fold >= 2 {
            let _ = write!(lines, "M{v} 0V{0}", r2(side));
        }
    }
    if fold >= 3 {
        for i in 0..10 {
            let v = r2(side / 5.0 * (f64::from(i) + 0.5));
            let _ = write!(lines, "M{v} 0L0 {v}");
        }
    }
    let _ = write!(
        defs,
        r#"<pattern id="u{id}" width="{0}" height="{0}" patternUnits="userSpaceOnUse" patternTransform="rotate({1})"><path d="M0 0H{0}V{0}H0Z" fill="{2}"/><path d="{lines}" fill="none" stroke="{3}" stroke-width=".75"/></pattern>"#,
        r2(side),
        r2(-angle),
        back.css(),
        fore.css()
    );
}

/// Zapf Dingbats 和它的翻版 Monotype Sorts：新的 Windows 里没有，换成 Unicode 里同样的符号。
pub fn dingbats(font: &str, s: &str) -> String {
    // 名字里只有 Zapf 的（Zapf Chancery 之类）是普通的文字字体。
    if !font.contains("Monotype Sorts") && !font.contains("Dingbats") {
        return s.to_owned();
    }
    let one = |c: char| {
        let n = match u32::from(c) {
            n @ 0xF020..=0xF0FF => n - 0xF000,
            n => n,
        };
        let to = match n {
            0x25 => 0x260E,
            0x2A => 0x261B,
            0x2B => 0x261E,
            0x48 => 0x2605,
            0x6C => 0x25CF,
            0x6E => 0x25A0,
            0x73 => 0x25B2,
            0x74 => 0x25BC,
            0x75 => 0x25C6,
            0x77 => 0x25D7,
            0xA8 => 0x2663,
            0xA9 => 0x2666,
            0xAA => 0x2665,
            0xAB => 0x2660,
            0xAC..=0xB5 => 0x2460 + n - 0xAC,
            0xD5 => 0x2192,
            0xD6 => 0x2194,
            0xD7 => 0x2195,
            0x21..=0x7E => 0x26E0 + n,
            0xA1..=0xFE => 0x26C0 + n,
            _ => return c,
        };
        char::from_u32(to).unwrap_or(c)
    };
    s.chars().map(one).collect()
}

/// CSS 的字体列表；这台电脑上多半没有的，后面跟一个长得像的。
pub fn family(names: &[&str]) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut push = |n: &str| {
        let n = plain_name(n.trim_start_matches('@')).replace(['"', '\\', ';', '<', '>'], "");
        let n = format!("'{}'", n.replace('\'', "\\'"));
        if n.len() > 2 && !out.contains(&n) {
            out.push(n);
        }
    };
    for n in names {
        push(n);
        if let Some(t) = twin(n) {
            push(t);
        }
    }
    out.join(",")
}

/// 字体名字去掉老 Windows 加在后面的字符集：`Arial CE`、`Times New Roman Cyr`。没有叫这种
/// 名字的字体，说的就是前面那一个。
pub fn plain_name(n: &str) -> &str {
    let n = n.trim_end();
    const SETS: [&str; 10] = [
        " CE",
        " Cyr",
        " Greek",
        " Tur",
        " Baltic",
        " (Hebrew)",
        " (Arabic)",
        " (Vietnamese)",
        " (Thai)",
        " CYR",
    ];
    SETS.iter()
        .find_map(|s| n.strip_suffix(s))
        .filter(|n| !n.is_empty())
        .unwrap_or(n)
}

fn twin(n: &str) -> Option<&'static str> {
    let has = |k: &str| n.contains(k);
    Some(match n {
        _ if has("仿宋") || has("FangSong") => "FangSong",
        _ if has("楷") || has("KaiTi") || has("Kaiti") => "KaiTi",
        _ if has("小标宋") || has("大标宋") || has("宋") || has("Songti") || has("Song") => {
            "SimSun"
        }
        _ if has("苹方")
            || has("PingFang")
            || has("雅黑")
            || has("思源黑")
            || has("Noto Sans CJK")
            || has("Source Han Sans") =>
        {
            "Microsoft YaHei"
        }
        _ if has("黑体") || has("Heiti") || has("Hei") => "SimHei",
        _ if has("隶") => "LiSu",
        _ if has("幼圆") => "YouYuan",
        _ if has("明朝") || has("Mincho") => "Yu Mincho",
        _ if has("바탕") || has("명조") || has("Myungjo") || has("Myeongjo") => "Batang",
        _ if has("궁서") => "Gungsuh",
        _ if ["돋움", "고딕", "굴림", "Nanum", "Dotum", "Gulim"]
            .iter()
            .any(|k| has(k)) =>
        {
            "Malgun Gothic"
        }
        _ if has("ゴシック") || has("Gothic") || has("Hiragino") => "Yu Gothic",
        "Helvetica" | "Helvetica Neue" | "Liberation Sans" => "Arial",
        "Times" | "Liberation Serif" => "Times New Roman",
        "Courier" | "Liberation Mono" => "Courier New",
        "Carlito" => "Calibri",
        "Aptos" | "Aptos Display" | "Aptos Narrow" => "Segoe UI",
        _ => return None,
    })
}

/// 归东亚字体管的字。引号、破折号两边都用得着，看旁边是什么。
pub fn eastern(c: char) -> Option<bool> {
    match c as u32 {
        0x2018..=0x201F
        | 0x2014
        | 0x2015
        | 0x2026
        | 0x00B7
        | 0x2022
        | 0x2030
        | 0x2032
        | 0x2033
        | 0x203B
        | 0x2100..=0x214F
        | 0x2190..=0x21FF
        | 0x2200..=0x22FF
        | 0x2460..=0x24FF
        | 0x2500..=0x26FF => None,
        0x1100..=0x11FF
        | 0x2E80..=0x9FFF
        | 0xA960..=0xA97F
        | 0xAC00..=0xD7FF
        | 0xF900..=0xFAFF
        | 0xFE10..=0xFE6F
        | 0xFF00..=0xFFEF
        | 0x20000..=0x3FFFF => Some(true),
        _ => Some(false),
    }
}

/// 文字按“东亚 / 西文”切成几段；`hint` 是说两可的标点归东亚。
pub fn split_scripts(text: &str, hint: bool) -> Vec<(bool, String)> {
    let either = hint || text.chars().any(|c| eastern(c) == Some(true));
    let mut out: Vec<(bool, String)> = Vec::new();
    for c in text.chars() {
        // 空格跟着前一段，免得切得太碎。
        let e = match out.last() {
            Some((k, _)) if c == ' ' => *k,
            _ => eastern(c).unwrap_or(either),
        };
        match out.last_mut() {
            Some((k, s)) if *k == e => s.push(c),
            _ => out.push((e, c.to_string())),
        }
    }
    out
}

/// Word 的切法不看旁边是什么：两边都用得着的，标了 `hint` 才归东亚；空格永远是西文的。
pub fn split_word(text: &str, hint: bool) -> Vec<(bool, String)> {
    let shared = |c: char| {
        matches!(c as u32,
            0xA1 | 0xA4 | 0xA7..=0xA8 | 0xAA | 0xAD | 0xAF | 0xB0..=0xB4 | 0xB6..=0xBA
            | 0xBC..=0xBF | 0xD7 | 0xF7 | 0x2C7 | 0x2C9..=0x2CB | 0x2D9 | 0x370..=0x4FF
            | 0x2010..=0x2BFF | 0xE000..=0xF8FF)
    };
    let mut out: Vec<(bool, String)> = Vec::new();
    for c in text.chars() {
        let e = eastern(c) == Some(true) || (hint && shared(c));
        match out.last_mut() {
            Some((k, s)) if *k == e => s.push(c),
            _ => out.push((e, c.to_string())),
        }
    }
    out
}

/// 阿拉伯文、希伯来文、泰文、印度各种文字：Word 另有一套字号、粗细和字体给它们。
pub fn complex(c: char) -> bool {
    matches!(c as u32,
        0x590..=0x8FF | 0x900..=0xEFF | 0xF00..=0x109F | 0x1780..=0x17FF
        | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFE)
}

/// SVG 里的一行字。
pub fn label(x: f64, y: f64, size: f64, anchor: &str, extra: &str, text: &str) -> String {
    format!(
        r#"<text x="{}" y="{}" font-size="{}" text-anchor="{anchor}" {extra}>{}</text>"#,
        r2(x),
        r2(y),
        r2(size),
        escape(text)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colour_changes() {
        let x = |s: &str| super::super::xml::parse(s).unwrap();
        let c = plain_color(&x(
            r#"<srgbClr val="4472C4"><lumMod val="50000"/></srgbClr>"#,
        ))
        .unwrap();
        assert_eq!(c.css(), "#203864");
        let c = plain_color(&x(
            r#"<srgbClr val="4472C4"><lumMod val="40000"/><lumOff val="60000"/></srgbClr>"#,
        ))
        .unwrap();
        assert_eq!(c.css(), "#b4c7e7");
    }

    #[test]
    fn dingbats_become_unicode() {
        let sorts = "Monotype Sorts";
        assert_eq!(dingbats(sorts, "n\u{F06E}l4"), "■■●✔");
        assert_eq!(dingbats("ITC Zapf Dingbats", "\u{F0D4}\u{F0AC}"), "➔①");
        // 不是符号字体的不动。
        for font in ["Zapf Chancery", "Wingdings", ""] {
            assert_eq!(dingbats(font, "n4"), "n4");
        }
    }

    /// 预设的图案都认得；百分比越大，墨越多。
    #[test]
    fn patterns_get_denser() {
        let ink: Vec<u32> = [5, 10, 20, 25, 30, 40, 50, 60, 70, 75, 80, 90]
            .iter()
            .map(|n| bits(&format!("pct{n}")).unwrap().count_ones())
            .collect();
        assert!(ink.is_sorted(), "{ink:?}");
        assert_eq!(ink[6], 32);
        assert!(bits("hatch:3:45:1").is_none());
        // 每一格只画一次。
        let b = bits("ltUpDiag").unwrap();
        assert!(!dots(b).is_empty() && dots(0).is_empty());
    }

    /// 写着“不跟着形状转”的渐变，转过、翻过以后方向照旧。
    #[test]
    fn gradients_may_stay_put() {
        let (theme, map, rels) = Default::default();
        let look = Look {
            theme: &theme,
            map: &map,
            rels: &rels,
            ph: None,
            group: None,
            cast: None,
        };
        let angle = |xfrm: &str, with: &str| {
            let e = super::super::xml::parse(&format!(
                r#"<spPr><xfrm {xfrm}/><gradFill{with}><gsLst><gs pos="0"><srgbClr val="FF0000"/></gs><gs pos="100000"><srgbClr val="0000FF"/></gs></gsLst><lin ang="1800000"/></gradFill></spPr>"#
            ))
            .unwrap();
            match look.shape_fill(&e, None, &mut Kit::new(None)) {
                Fill::Gradient { angle, .. } => angle.rem_euclid(360.0).round(),
                _ => panic!(),
            }
        };
        let still = r#" rotWithShape="0""#;
        assert_eq!(angle(r#"rot="5400000""#, ""), 30.0);
        assert_eq!(angle(r#"rot="5400000""#, still), 300.0);
        assert_eq!(angle(r#"flipH="1""#, still), 150.0);
        assert_eq!(angle(r#"flipV="1""#, still), 330.0);
    }

    /// 双线、三线中间空着，填充照样在；自己定的虚线照写的来。
    #[test]
    fn lines_of_several_strands() {
        let (theme, map, rels) = Default::default();
        let look = Look {
            theme: &theme,
            map: &map,
            rels: &rels,
            ph: None,
            group: None,
            cast: None,
        };
        let ln = |s: &str| {
            let e = super::super::xml::parse(&format!(r#"<ln w="76200"{s}</ln>"#)).unwrap();
            look.line(Some((&e, &look)), None, &mut Kit::new(None))
                .unwrap()
        };
        let red = r#"<solidFill><srgbClr val="FF0000"/></solidFill>"#;
        let l = ln(&format!(
            r#" cmpd="thickThin">{red}<custDash><ds d="300000" sp="100000"/></custDash>"#
        ));
        assert_eq!(l.strands, Strands::ThickThin);
        assert_eq!(l.dash, [3.0, 1.0]);
        let p = Place {
            w: 40.0,
            h: 20.0,
            ..Place::default()
        };
        let draw = |shape: &str, l: &Line| {
            let e =
                super::super::xml::parse(&format!(r#"<spPr><prstGeom prst="{shape}"/></spPr>"#))
                    .unwrap();
            let (o, blue) = (
                outline(&e, 40.0, 20.0),
                Fill::Solid(Color::bytes([0, 0, 255])),
            );
            paint(&o, &p, &blue, Some(l), None, &mut Kit::new(None))
        };
        let s = draw("rect", &l);
        assert!(s.contains("<mask ") && s.contains("<clipPath "), "{s}");
        assert!(s.contains(r##"fill="#0000ff" fill-rule"##), "{s}");
        let s = draw("line", &ln(&format!(r#" cmpd="thinThick">{red}"#)));
        assert!(s.contains("<mask ") && !s.contains("<clipPath "), "{s}");
        // 渐变的线。
        let s = draw(
            "rect",
            &ln(
                r#"><gradFill><gsLst><gs pos="0"><srgbClr val="FF0000"/></gs><gs pos="100000"><srgbClr val="0000FF"/></gs></gsLst><lin ang="0"/></gradFill>"#,
            ),
        );
        assert!(s.contains(r#"stroke="url(#u"#), "{s}");
        assert_eq!(
            geometry::aside("M0 0L10 0L10 10", 2.0).unwrap(),
            "M0 2L8 2L8 10"
        );
    }

    #[test]
    fn scripts_and_quotes() {
        let v = split_scripts("他说“OK”了", false);
        assert_eq!(
            v,
            [
                (true, "他说“".into()),
                (false, "OK".into()),
                (true, "”了".into())
            ]
        );
        assert_eq!(split_scripts("“OK” now", false).len(), 1);
        let v = split_word("说“好 1”", false);
        let v: Vec<_> = v.iter().map(|(e, s)| (*e, s.as_str())).collect();
        assert_eq!(
            v,
            [(true, "说"), (false, "“"), (true, "好"), (false, " 1”")]
        );
        let v = split_word("说“好”α", true);
        assert_eq!(v.len(), 1);
    }
}
