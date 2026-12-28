//! 图表：按文件里存着的数据画成 SVG。

use std::fmt::Write;

use super::draw::{self, Color, ColorMap, Fill, Kit, Line, Look, Theme, label, r2};
use super::format;
use super::xml::{El, number};

mod extra;
mod fit;
mod solid;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Area {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

/// 一种文字：大小和其余的属性。
#[derive(Clone, Debug)]
struct Type {
    size: f64,
    css: String,
    turn: Option<f64>,
    tag: Option<Box<Tag>>,
}

/// 数据标签除了字以外的：挪开多少、底色、边框、图例的小方块、引线。
#[derive(Clone, Debug)]
struct Tag {
    by: (f64, f64),
    /// 绕着饼的圆心转了几度、往外多远。
    polar: (f64, f64),
    fill: Fill,
    edge: Option<Line>,
    key: Option<Fill>,
    lead: Option<Line>,
    /// 引线从哪里引出来；没写就从原来该放标签的地方。
    root: Option<(f64, f64)>,
}

#[derive(Clone, Debug, Default)]
struct Series {
    name: String,
    /// 名字是文件里写的，不是我们编的“系列 1”。
    named: bool,
    cats: Vec<String>,
    /// 多级分类外面的几层，由里到外：从第几个点起叫什么。
    outer: Vec<Vec<(usize, String)>>,
    /// 类别是数字时的值（散点图的横坐标）。
    xs: Vec<Option<f64>>,
    values: Vec<Option<f64>>,
    sizes: Vec<Option<f64>>,
    /// 悬空的条从哪里起（瀑布图、漏斗图）；空的就是从轴上起。
    from: Vec<Option<f64>>,
    code: String,
    index: usize,
    e: El,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Bar {
        flat: bool,
    },
    Line,
    Area,
    Pie {
        hole: f64,
    },
    Scatter {
        bubble: bool,
    },
    Radar {
        filled: bool,
    },
    Stock,
    Surface,
    /// 箱形图。
    Boxes,
    /// 树状图、旭日图。
    Tree {
        sun: bool,
    },
}

struct Plot {
    kind: Kind,
    /// 0 并排，1 堆积，2 百分比堆积。
    stack: u8,
    series: Vec<Series>,
    axes: Vec<String>,
    e: El,
}

#[derive(Clone, Debug)]
struct Scale {
    lo: f64,
    hi: f64,
    step: f64,
    log: Option<f64>,
    reversed: bool,
}

impl Scale {
    /// 两个刻度之间的细分，不含刻度自己。
    fn between(&self, unit: Option<f64>) -> Vec<f64> {
        let marks = self.ticks();
        let ends = marks
            .iter()
            .copied()
            .zip(marks.iter().copied().skip(1).chain([self.hi]));
        if let Some(b) = self.log {
            return ends
                .flat_map(|(a, z)| {
                    (2..b.clamp(2.0, 100.0) as usize)
                        .map(move |i| a * i as f64)
                        .filter(move |v| *v < z)
                })
                .collect();
        }
        let n = (self.step / unit.filter(|u| *u > 0.0).unwrap_or(self.step / 5.0))
            .round()
            .clamp(1.0, 50.0) as usize;
        let part = self.step / n as f64;
        ends.flat_map(|(a, z)| {
            (1..n)
                .map(move |i| a + part * i as f64)
                .filter(move |v| *v < z - part * 0.01)
        })
        .collect()
    }

    /// 0..1，从下往上。
    /// 在轴上的位置，0 到 1；超出去的停在头上。
    fn at(&self, v: f64) -> f64 {
        self.far(v).clamp(0.0, 1.0)
    }

    /// 在不在坐标轴的范围里。
    fn holds(&self, v: f64) -> bool {
        (-1e-9..=1.0 + 1e-9).contains(&self.far(v))
    }

    /// 同 `at`，超出去的照样算在外面。
    fn far(&self, v: f64) -> f64 {
        let k = match self.log {
            Some(_) => {
                let f = |v: f64| v.max(1e-300).log10();
                (f(v) - f(self.lo)) / (f(self.hi) - f(self.lo)).max(1e-12)
            }
            None => (v - self.lo) / (self.hi - self.lo).max(1e-300),
        };
        let k = k.clamp(-500.0, 500.0);
        if self.reversed { 1.0 - k } else { k }
    }

    fn ticks(&self) -> Vec<f64> {
        if let Some(b) = self.log {
            let b = b.max(1.1);
            let mut v = Vec::new();
            let mut t = self.lo;
            while t <= self.hi * 1.0001 && v.len() < 40 {
                v.push(t);
                t *= b;
            }
            return v;
        }
        let n = ((self.hi - self.lo) / self.step).round().clamp(0.0, 200.0) as usize;
        (0..=n)
            .map(|i| self.lo + self.step * i as f64)
            .filter(|t| *t <= self.hi + self.step * 1e-6)
            .map(|t| if t.abs() < self.step * 1e-9 { 0.0 } else { t })
            .collect()
    }
}

/// 一根轴有多长，上面能放下几格。
#[derive(Clone, Copy)]
enum Room {
    /// 竖着的轴：长度、字号。
    Up(f64, f64),
    /// 横着的轴。
    Along(f64, f64),
    /// 雷达图的半径。
    Ring(f64, f64),
    /// 立体图里竖着的轴。
    Solid(f64, f64),
    /// 转过去看的立体图，刻度稀一些。
    Turned(f64, f64),
    /// LibreOffice 的算法：长度、一个标签占多少、要不要从零开始。
    Loose(f64, f64, bool),
}

impl Room {
    /// 分成 `n` 格放不放得下。系数是量 Excel 在各种大小、字号下选的刻度得来的。
    fn fits(self, n: f64) -> bool {
        let line = |size: f64| 1.3 * size - 0.9;
        match self {
            Self::Up(len, size) | Self::Solid(len, size) => {
                n <= 10.0 && (n + 1.0) * line(size) <= len
            }
            Self::Turned(len, size) => n <= 10.0 && 1.85 * size * n - 6.0 <= len,
            Self::Along(len, size) => n <= 10.0 && 3.83 * size * n - 18.0 <= len,
            Self::Ring(len, size) => n <= 10.0 && (n - 1.0) * line(size) * 1.05 <= len,
            Self::Loose(len, one, _) => n <= (len / one).floor().clamp(2.0, 10.0),
        }
    }
}

/// 好看的刻度：1、2、5 乘十的幂。
///
/// `whole`：数个数的，刻度只能是整数。
fn scale(e: Option<&El>, mut lo: f64, mut hi: f64, room: Room, bars: bool) -> Scale {
    let s = e.and_then(|e| e.kid("scaling"));
    let given = |n: &str| s.and_then(|s| s.val_num(n));
    let whole = e.is_some_and(|e| e.on("whole") == Some(true));
    let log = s.and_then(|s| s.val_num("logBase"));
    let reversed = s.and_then(|s| s.val("orientation")) == Some("maxMin");
    if !(lo.is_finite() && hi.is_finite()) || lo > hi {
        (lo, hi) = (0.0, 1.0);
    }
    if let Some(b) = log {
        let f = |v: f64| v.max(1e-12).ln() / b.ln();
        return Scale {
            // 都比 1 大时，Excel 从 1 开始。
            lo: given("min").unwrap_or_else(|| b.powf(f(lo).floor().min(0.0))),
            hi: given("max").unwrap_or_else(|| b.powf(f(hi).ceil())),
            step: 1.0,
            log,
            reversed,
        };
    }
    let zero = !matches!(room, Room::Loose(.., false));
    let bars = bars && matches!(room, Room::Loose(..));
    let wide = (hi - lo).max(0.0);
    // 数据离零不太远时，从零开始；柱图也一样，Excel 不管它是不是柱。
    if zero && lo > 0.0 && (bars || wide <= 0.0 || wide > hi / 6.0) {
        lo = 0.0;
    }
    if zero && hi < 0.0 && (bars || wide <= 0.0 || wide > -lo / 6.0) {
        hi = 0.0;
    }
    if hi - lo < 1e-300 {
        hi = if hi == 0.0 { 1.0 } else { hi + hi.abs() * 0.2 };
    }
    let (top, bottom) = (given("max").unwrap_or(hi), given("min").unwrap_or(lo));
    // 数据顶到头时多留一点；雷达图和立体图不留。
    let pad = match room {
        Room::Ring(..) | Room::Solid(..) | Room::Turned(..) => 0.0,
        _ => (top - bottom) * 0.05,
    };
    // 不从零开始的那一头，多留半个跨度。
    let exact = matches!(room, Room::Loose(..));
    let (under, over) = (
        if lo > 0.0 && !exact { wide / 2.0 } else { pad },
        if hi < 0.0 && !exact { wide / 2.0 } else { pad },
    );
    let ends = |step: f64| {
        (
            given("min").unwrap_or_else(|| {
                if lo == 0.0 {
                    0.0
                } else {
                    ((lo - under) / step + 1e-9).floor() * step
                }
            }),
            given("max").unwrap_or_else(|| {
                if hi == 0.0 {
                    0.0
                } else {
                    ((hi + over) / step - 1e-9).ceil() * step
                }
            }),
        )
    };
    let step = e
        .and_then(|e| e.val_num("majorUnit"))
        .filter(|u| *u > 0.0)
        .unwrap_or_else(|| {
            let p = 10f64.powf(((top - bottom) / 40.0).max(1e-300).log10().floor());
            (0..15)
                .map(|i| [1.0, 2.0, 5.0][i % 3] * 10f64.powi((i / 3) as i32) * p)
                .filter(|s| !whole || *s >= 1.0)
                .find(|s| {
                    let (a, b) = ends(*s);
                    let n = ((b - a) / s - 1e-6).ceil();
                    // 再矮也得有一格。
                    n <= 1.0 || room.fits(n)
                })
                .unwrap_or(top - bottom)
        });
    let (lo, hi) = ends(step);
    Scale {
        lo,
        hi,
        step,
        log: None,
        reversed,
    }
}

/// 估一行字多宽。
fn width(s: &str, size: f64) -> f64 {
    s.chars()
        .map(|c| match c {
            _ if draw::eastern(c) == Some(true) => 1.0,
            'i' | 'l' | 'j' | '.' | ',' | ' ' | ':' | '\'' | '|' => 0.28,
            'A'..='Z' | 'm' | 'w' | '%' => 0.7,
            _ => 0.54,
        })
        .sum::<f64>()
        * size
}

/// 数据：`strRef`、`numRef`、`numLit`……里存着的点。
fn points(e: Option<&El>) -> (Vec<Option<String>>, String) {
    let Some(e) = e else {
        return Default::default();
    };
    if let Some(m) = e.down("multiLvlStrRef/multiLvlStrCache") {
        let n = m.val_num("ptCount").unwrap_or(0.0) as usize;
        return (
            m.kid("lvl").map(|l| spread(l, n)).unwrap_or_default(),
            String::new(),
        );
    }
    let cache = ["numRef/numCache", "strRef/strCache", "numLit", "strLit"]
        .iter()
        .find_map(|p| e.down(p));
    let Some(c) = cache else {
        return Default::default();
    };
    let n = c.val_num("ptCount").unwrap_or(0.0) as usize;
    (
        spread(c, n),
        c.kid("formatCode")
            .map(|f| f.text.clone())
            .unwrap_or_default(),
    )
}

fn spread(c: &El, n: usize) -> Vec<Option<String>> {
    let mut v = vec![None; n.min(100_000)];
    for p in c.all("pt") {
        let i = p.num("idx").unwrap_or(0.0) as usize;
        if i < 100_000 {
            if i >= v.len() {
                v.resize(i + 1, None);
            }
            v[i] = p.kid("v").map(|v| v.text.clone());
        }
    }
    v
}

fn numbers(e: Option<&El>) -> (Vec<Option<f64>>, String) {
    let (v, code) = points(e);
    (v.iter().map(|p| number(p.as_deref()?)).collect(), code)
}

fn series(e: &El, i: usize) -> Series {
    let cat = e.kid("cat").or(e.kid("xVal"));
    let (cats, code) = points(cat);
    let levels = cat.and_then(|c| c.down("multiLvlStrRef/multiLvlStrCache"));
    let outer = levels.map(|m| {
        let name = |(i, t): (usize, Option<String>)| Some((i, t.filter(|t| !t.is_empty())?));
        m.all("lvl")
            .skip(1)
            .map(|l| {
                spread(l, 0)
                    .into_iter()
                    .enumerate()
                    .filter_map(name)
                    .collect()
            })
            .collect()
    });
    let is_date = !code.is_empty() && format::is_date(&code);
    let numeric = cat.is_some_and(|c| c.kid("numRef").is_some() || c.kid("numLit").is_some());
    let xs = if numeric {
        cats.iter().map(|p| number(p.as_deref()?)).collect()
    } else {
        Vec::new()
    };
    let cats = cats
        .into_iter()
        .map(|c| {
            let c = c.unwrap_or_default();
            match number(&c) {
                Some(v) if numeric && (is_date || !code.is_empty()) => {
                    format::show(v, &code, false).text
                }
                _ => c,
            }
        })
        .collect();
    let (values, code) = numbers(e.kid("val").or(e.kid("yVal")));
    let name = e.kid("tx").map(|t| {
        t.down("strRef/strCache/pt/v")
            .or(t.kid("v"))
            .map(|v| v.text.clone())
            .unwrap_or_default()
    });
    Series {
        named: name.is_some(),
        name: name.unwrap_or_else(|| tf!("系列{n}", n = i + 1)),
        cats,
        outer: outer.unwrap_or_default(),
        xs,
        values,
        sizes: numbers(e.kid("bubbleSize")).0,
        from: numbers(e.kid("from")).0,
        code,
        index: e.val_num("idx").unwrap_or(i as f64) as usize,
        e: e.clone(),
    }
}

/// 有的软件不存图表的数据，只写引用了哪些格子：去格子里取。
fn filled(e: &El, cells: &draw::Lookup, many: bool) -> El {
    let make = |name: &str, kids: Vec<El>, attrs: &[(&str, &str)], text: &str| {
        El::new(super::xml::Node {
            name: name.into(),
            attrs: attrs.iter().map(|a| (a.0.into(), a.1.into())).collect(),
            kids,
            text: text.to_owned(),
        })
    };
    if matches!(&*e.name, "numRef" | "strRef" | "multiLvlStrRef") {
        // 有的存了，但每个点都是空的。
        let stored = e.kids.iter().any(|k| {
            k.kid("lvl").is_some()
                || k.all("pt")
                    .any(|p| p.kid("v").is_some_and(|v| !v.text.is_empty()))
        });
        let Some(f) = e.kid("f").filter(|_| !stored) else {
            return e.clone();
        };
        let found = cells(&f.words());
        if found.list.is_empty() {
            return e.clone();
        }
        let points = |list: &[Option<String>]| -> Vec<El> {
            let one = |(i, v): (usize, &Option<String>)| {
                let v = make("v", Vec::new(), &[], v.as_deref()?);
                Some(make("pt", vec![v], &[("idx", &i.to_string())], ""))
            };
            list.iter().enumerate().filter_map(one).collect()
        };
        let count = |n: usize| make("ptCount", Vec::new(), &[("val", &n.to_string())], "");
        if let (true, Some(first)) = (many, found.levels.first()) {
            let mut kids = vec![count(first.len())];
            kids.extend(found.levels.iter().map(|l| make("lvl", points(l), &[], "")));
            return make(
                "multiLvlStrRef",
                vec![f.clone(), make("multiLvlStrCache", kids, &[], "")],
                &[],
                "",
            );
        }
        let numeric = found.numeric;
        let mut kids = vec![count(found.list.len())];
        if numeric {
            kids.push(make("formatCode", Vec::new(), &[], &found.code));
        }
        kids.extend(points(&found.list));
        let (outer, inner) = if numeric {
            ("numRef", "numCache")
        } else {
            ("strRef", "strCache")
        };
        return make(outer, vec![f.clone(), make(inner, kids, &[], "")], &[], "");
    }
    if e.find("f").is_none() {
        return e.clone();
    }
    El::new(super::xml::Node {
        kids: e
            .kids
            .iter()
            .map(|k| filled(k, cells, e.is("cat")))
            .collect(),
        ..(**e).clone()
    })
}

/// 存着的 `m/d/yyyy` 其实是“系统的短日期”：跟着格子里的写法，没有格子就按系统的来。
fn days(e: &El, cells: Option<&draw::Lookup>) -> El {
    let coded = |k: &El| k.kid("formatCode").is_some_and(|f| f.text == "m/d/yyyy");
    if e.is("numRef") && e.kid("numCache").is_some_and(coded) {
        let live = cells.zip(e.kid("f")).map(|(c, f)| c(&f.words()).code);
        let code = live
            .filter(|c| !c.is_empty() && c != "General")
            .unwrap_or_else(|| format::builtin(14));
        let swap = |k: &El| {
            let mut n = (**k).clone();
            if k.is("formatCode") {
                n.text.clone_from(&code);
            }
            El::new(n)
        };
        let mut n = (**e).clone();
        for k in n.kids.iter_mut().filter(|k| k.is("numCache")) {
            let mut cache = (**k).clone();
            cache.kids = k.kids.iter().map(swap).collect();
            *k = El::new(cache);
        }
        return El::new(n);
    }
    if e.kids.is_empty() || e.find("formatCode").is_none() {
        return e.clone();
    }
    let mut n = (**e).clone();
    n.kids = e.kids.iter().map(|k| days(k, cells)).collect();
    El::new(n)
}

pub fn from_part(path: &str, w: f64, h: f64, look: &Look<'_>, kit: &mut Kit) -> String {
    let Some((x, rels)) = kit
        .pkg
        .as_ref()
        .and_then(|p| Some((p.xml(path)?, p.rels(path))))
    else {
        return super::shapes::note(t!("图表（缺少数据）"), w, h);
    };
    // 从别的文件粘贴来、保留了原来样子的图表，带着自己的主题。
    let theme = rels
        .of("themeOverride")
        .and_then(|p| kit.pkg.as_ref()?.xml(p))
        .map(|e| Theme::new(Some(&e)).over(look.theme));
    let map: Option<ColorMap> = x.kid("clrMapOvr").filter(|_| theme.is_some()).map(|m| {
        let pairs = m.attrs.iter();
        pairs.map(|(k, v)| (k.to_string(), v.to_string())).collect()
    });
    let look = Look {
        rels: &rels,
        theme: theme.as_ref().unwrap_or(look.theme),
        map: map.as_ref().unwrap_or(look.map),
        ..look.clone()
    };
    let x = kit
        .cells
        .as_ref()
        .map_or_else(|| x.clone(), |f| filled(&x, f, false));
    let x = days(&x, kit.cells.as_ref());
    // 2016 起的新种类另有一套写法。
    let x = if x.kid("chartData").is_some() {
        match extra::classic(&x, kit.cells.as_ref()) {
            Some(x) => x,
            None => return super::shapes::note(t!("地图图表需要联网数据，无法显示"), w, h),
        }
    } else {
        x
    };
    match draw_chart(&x, w, h, &look, kit) {
        Some(svg) => format!(
            r#"<svg class="g ch" width="{0}pt" height="{1}pt" viewBox="0 0 {0} {1}">{svg}</svg>"#,
            r2(w),
            r2(h)
        ),
        None => super::shapes::note(t!("暂不支持此类图表"), w, h),
    }
}

struct Canvas<'a, 'b> {
    look: &'a Look<'b>,
    kit: &'a mut Kit,
    out: String,
    base: Vec<El>,
    vary: bool,
    /// 图表的配色方案（1–48，每 8 个一轮：灰、彩色、六种单色）。
    style: u32,
    /// 一共几个系列、几个点，单色方案按这个分深浅。
    total: (usize, usize),
    /// LibreOffice 写的，刻度照它的算法。
    loose: bool,
    /// 2016 年起的新种类，颜色不够用时另有一套深浅。
    fresh: bool,
    /// 什么语言的，决定中日文用主题里的哪种字体。
    lang: String,
    /// 坐标轴用“万”“百万”作单位时，数据标签也跟着除。
    unit: f64,
    /// 空着的点怎么办。
    blank: Blank,
    /// 整张图多大。
    size: (f64, f64),
}

/// 折线上空着的点。
#[derive(Clone, Copy, Debug, PartialEq)]
enum Blank {
    Gap,
    Zero,
    Span,
}

impl Canvas<'_, '_> {
    /// `txPr` 或 `rich` 里的字体设置，盖在整张图的设置上。
    fn font(&mut self, e: Option<&El>, size: f64, bold: bool) -> Type {
        let mut chain: Vec<El> = Vec::new();
        let mut turn = None;
        for t in e.into_iter().cloned().chain(self.base.clone()) {
            turn = turn.or_else(|| {
                t.kid("bodyPr")
                    .and_then(|b| b.num("rot"))
                    .filter(|r| r.abs() <= 5_400_000.0)
            });
            if let Some(p) = t.kid("p") {
                chain.extend(p.kid("r").and_then(|r| r.kid("rPr")).cloned());
                chain.extend(p.down("pPr/defRPr").cloned());
            }
        }
        // 整张图的字号不管标题这类自己有默认大小的。
        let own = if e.is_some() { chain.len() } else { 0 };
        let get = |n: &str| chain.iter().find_map(|c| c.at(n)).map(str::to_owned);
        let size = chain
            .iter()
            .take(if size > 12.0 { own.min(2) } else { usize::MAX })
            .find_map(|c| c.num("sz"))
            .map_or(size, |s| s / 100.0);
        let color = chain
            .iter()
            .find_map(|c| self.look.fill(c, self.kit))
            .and_then(|f| match f {
                Fill::Solid(c) => Some(c),
                _ => None,
            });
        let color = color
            .or_else(|| {
                self.look
                    .scheme(if self.style > 40 { "bg1" } else { "tx1" })
            })
            .unwrap_or(Color::BLACK);
        let lang = chain
            .iter()
            .filter_map(|c| c.at("lang").filter(|l| !l.starts_with("en")))
            .next()
            .unwrap_or(&self.lang)
            .to_owned();
        let name = |k: &str, d: &str| {
            let n = chain
                .iter()
                .find_map(|c| c.kid(k)?.at("typeface"))
                .unwrap_or(d)
                .to_owned();
            match n.get(..3) {
                Some("+mj") if k == "ea" => self.look.theme.major.eastern(&lang).to_owned(),
                Some("+mn") if k == "ea" => self.look.theme.minor.eastern(&lang).to_owned(),
                Some("+mj") => self.look.theme.major.latin.clone(),
                Some("+mn") => self.look.theme.minor.latin.clone(),
                _ => n,
            }
        };
        let (latin, ea) = (name("latin", "+mn-lt"), name("ea", "+mn-ea"));
        let mut css = format!(
            r#"fill="{}" font-family="{}""#,
            color.css(),
            draw::family(&[&latin, &ea])
        );
        if get("b").map_or(bold, |b| super::xml::truth(&b)) {
            if self.kit.has_bold(&draw::family(&[&latin, &ea])) {
                css.push_str(r#" font-weight="700""#);
            } else {
                let _ = write!(css, r#" stroke="{}" stroke-width=".035em""#, color.css());
            }
        }
        if get("i").is_some_and(|b| super::xml::truth(&b)) {
            css.push_str(r#" font-style="italic""#);
        }
        Type {
            size,
            css,
            turn: turn.map(|t| t / 60000.0),
            tag: None,
        }
    }

    fn text(&mut self, x: f64, y: f64, anchor: &str, t: &Type, s: &str) {
        self.out.push_str(&label(x, y, t.size, anchor, &t.css, s));
    }

    fn accent(&self, i: usize) -> Color {
        self.tone(i, self.total.0)
    }

    fn tone(&self, i: usize, of: usize) -> Color {
        let scheme = (self.style.max(1) - 1) % 8;
        if scheme != 1 {
            let c = if scheme == 0 {
                Color::hex("696969").unwrap_or(Color::BLACK)
            } else {
                self.look
                    .scheme(&format!("accent{}", scheme - 1))
                    .unwrap_or(Color::BLACK)
            };
            return c.graded(-0.7 + 1.4 * (i + 1) as f64 / (of + 1) as f64);
        }
        let c = self
            .look
            .scheme(&format!("accent{}", i % 6 + 1))
            .unwrap_or(Color::BLACK);
        if self.fresh {
            return match i / 6 {
                0 => c,
                1 => c.shade(-0.4),
                2 => c.shade(0.4),
                _ => c.shade(-0.2),
            };
        }
        // 六种颜色不够用时，一轮比一轮浅。
        let rounds = of.max(i + 1).div_ceil(6);
        if rounds < 2 {
            return c;
        }
        c.graded(-0.7 + 1.4 * (i / 6 + 1) as f64 / (rounds + 1) as f64)
    }

    /// 系列（或其中一个点）的填充。
    fn fill(&mut self, s: &Series, point: Option<usize>, by_point: bool) -> Fill {
        let own = point.and_then(|p| {
            s.e.all("dPt")
                .find(|d| d.val_num("idx") == Some(p as f64))
                .and_then(|d| d.kid("spPr"))
        });
        let list = [own, s.e.kid("spPr")];
        for (i, e) in list.into_iter().enumerate() {
            if let Some(f) = e.and_then(|e| self.look.fill(e, self.kit))
                && !(i == 1 && by_point && own.is_none() && matches!(f, Fill::None))
            {
                return f;
            }
        }
        Fill::Solid(match point {
            Some(p) if by_point => self.tone(p, self.total.1),
            _ => self.accent(s.index),
        })
    }

    fn stroke(&mut self, e: Option<&El>, default: Option<Line>) -> Option<Line> {
        let Some(ln) = e.and_then(|e| e.kid("ln")) else {
            return default;
        };
        if ln.kids.iter().any(|k| k.name.ends_with("Fill")) {
            return self.look.line(Some((ln, self.look)), None, self.kit);
        }
        let mut l = default?;
        if let Some(w) = ln.num("w") {
            l.width = w / draw::EMU;
        }
        Some(l)
    }

    fn shape(&mut self, d: &str, fill: &Fill, line: Option<&Line>, area: Area) {
        // 渐变、图片按图形自己的框算。
        let o = super::geometry::Outline {
            pieces: vec![super::geometry::Piece {
                d: d.to_owned(),
                tone: super::geometry::Tone::Plain,
                stroke: true,
            }],
            text: [0.0; 4],
        };
        if matches!(fill, Fill::Solid(_) | Fill::None) {
            let f = match fill {
                Fill::Solid(c) => c.css(),
                _ => "none".into(),
            };
            let s = line.map(Line::attrs).unwrap_or_default();
            if f != "none" || !s.is_empty() {
                let _ = write!(
                    self.out,
                    r#"<path d="{d}" fill="{f}"{s} fill-rule="evenodd"/>"#
                );
            }
            return;
        }
        let place = draw::Place {
            w: area.w.max(0.01),
            h: area.h.max(0.01),
            ..Default::default()
        };
        let svg = draw::paint(&o, &place, fill, line, None, self.kit);
        let _ = write!(
            self.out,
            r#"<g transform="translate({} {})">{svg}</g>"#,
            r2(area.x),
            r2(area.y)
        );
    }

    fn rect(&mut self, a: Area, fill: &Fill, line: Option<&Line>) {
        if matches!(fill, Fill::Solid(_) | Fill::None) {
            let d = format!(
                "M{} {}h{}v{}h{}Z",
                r2(a.x),
                r2(a.y),
                r2(a.w),
                r2(a.h),
                r2(-a.w)
            );
            self.shape(&d, fill, line, a);
        } else {
            let d = format!("M0 0h{}v{}h{}Z", r2(a.w), r2(a.h), r2(-a.w));
            self.shape(&d, fill, line, a);
        }
    }

    fn line(&mut self, a: (f64, f64), b: (f64, f64), l: &Line) {
        let _ = write!(
            self.out,
            r#"<path d="M{} {}L{} {}" fill="none"{}/>"#,
            r2(a.0),
            r2(a.1),
            r2(b.0),
            r2(b.1),
            l.attrs()
        );
    }

    fn marker(&mut self, s: &Series, i: usize, x: f64, y: f64, always: bool, base: Color) {
        let point =
            s.e.all("dPt")
                .find(|d| d.val_num("idx") == Some(i as f64))
                .and_then(|d| d.kid("marker"))
                .cloned();
        let m = point.or_else(|| s.e.kid("marker").cloned());
        let kinds = ["diamond", "square", "triangle", "x", "star", "circle"];
        let symbol = m.as_ref().and_then(|m| m.val("symbol")).map(str::to_owned);
        let symbol = match symbol.as_deref() {
            None if !always => return,
            None | Some("auto") => kinds[s.index % 6].to_owned(),
            Some(k) => k.to_owned(),
        };
        let r = m.as_ref().and_then(|m| m.val_num("size")).unwrap_or(5.0) / 2.0;
        let props = m.as_ref().and_then(|m| m.kid("spPr")).cloned();
        let fill = props
            .as_ref()
            .and_then(|p| self.look.fill(p, self.kit))
            .unwrap_or(Fill::Solid(base));
        let line = self.stroke(props.as_ref(), Some(Line::plain(base, 0.75)));
        let p = |dx: f64, dy: f64| format!("{} {}", r2(x + dx * r), r2(y + dy * r));
        let d = match symbol.as_str() {
            "none" => return,
            "square" => format!(
                "M{}L{}L{}L{}Z",
                p(-1.0, -1.0),
                p(1.0, -1.0),
                p(1.0, 1.0),
                p(-1.0, 1.0)
            ),
            "diamond" => format!(
                "M{}L{}L{}L{}Z",
                p(0.0, -1.2),
                p(1.2, 0.0),
                p(0.0, 1.2),
                p(-1.2, 0.0)
            ),
            "triangle" => format!("M{}L{}L{}Z", p(0.0, -1.0), p(1.0, 1.0), p(-1.0, 1.0)),
            "x" | "star" | "plus" => {
                let l = line.unwrap_or_else(|| Line::plain(base, 0.75));
                let mut d = String::new();
                if symbol != "plus" {
                    let _ = write!(
                        d,
                        "M{}L{}M{}L{}",
                        p(-1.0, -1.0),
                        p(1.0, 1.0),
                        p(1.0, -1.0),
                        p(-1.0, 1.0)
                    );
                }
                if symbol != "x" {
                    let _ = write!(
                        d,
                        "M{}L{}M{}L{}",
                        p(0.0, -1.0),
                        p(0.0, 1.0),
                        p(-1.0, 0.0),
                        p(1.0, 0.0)
                    );
                }
                let _ = write!(self.out, r#"<path d="{d}" fill="none"{}/>"#, l.attrs());
                return;
            }
            "dash" | "dot" => format!(
                "M{}L{}L{}L{}Z",
                p(-1.0, -0.3),
                p(1.0, -0.3),
                p(1.0, 0.3),
                p(-1.0, 0.3)
            ),
            _ => format!(
                "M{0}A{r} {r} 0 1 1 {1}A{r} {r} 0 1 1 {0}Z",
                p(-1.0, 0.0),
                p(1.0, 0.0)
            ),
        };
        let a = Area {
            x: x - r,
            y: y - r,
            w: r * 2.0,
            h: r * 2.0,
        };
        let fill = if let Fill::Gradient { stops, .. } = &fill {
            Fill::Solid(stops[0].1)
        } else {
            fill
        };
        self.shape(&d, &fill, line.as_ref(), a);
    }

    /// 这个点旁边要写的字；`share` 是占总数的比例。
    fn point_label(
        &mut self,
        plot: &El,
        s: &Series,
        i: usize,
        share: Option<f64>,
    ) -> Option<(String, Type, String)> {
        let all =
            s.e.kid("dLbls")
                .cloned()
                .or_else(|| plot.kid("dLbls").cloned())?;
        let own = all
            .all("dLbl")
            .find(|d| d.val_num("idx") == Some(i as f64))
            .cloned();
        if own
            .as_ref()
            .or(Some(&all))
            .is_some_and(|d| d.on("delete") == Some(true))
        {
            return None;
        }
        let get = |n: &str| {
            own.as_ref()
                .and_then(|o| o.on(n))
                .or_else(|| all.on(n))
                .unwrap_or(false)
        };
        let mut parts = Vec::new();
        if let Some(t) = own.as_ref().and_then(|o| o.down("tx/rich")) {
            parts.push(t.words());
        } else {
            // “单元格中的值”：标签的字存在系列的扩展里。
            let picked = own
                .as_ref()
                .and_then(|o| o.find("showDataLabelsRange"))
                .or_else(|| {
                    all.kid("extLst")
                        .and_then(|x| x.find("showDataLabelsRange"))
                })
                .and_then(|x| x.flag("val"));
            if picked == Some(true)
                && let Some(list) =
                    s.e.kid("extLst")
                        .and_then(|x| x.find("dlblRangeCache"))
                        .map(|c| spread(c, 0))
                && let Some(t) = list.get(i).cloned().flatten()
            {
                parts.push(t);
            }
            if get("showSerName") {
                parts.push(s.name.clone());
            }
            if get("showCatName") {
                parts.push(s.cats.get(i).cloned().unwrap_or_default());
            }
            let code = own
                .as_ref()
                .and_then(|o| o.kid("numFmt"))
                .or_else(|| all.kid("numFmt"));
            let code = code
                .filter(|c| c.flag("sourceLinked") != Some(true))
                .and_then(|c| c.at("formatCode"));
            if get("showVal")
                && let Some(v) = s.values.get(i).copied().flatten()
            {
                parts.push(format::show(v / self.unit, code.unwrap_or(&s.code), false).text);
            }
            if get("showBubbleSize")
                && let Some(v) = s.sizes.get(i).copied().flatten()
            {
                parts.push(format::show(v, code.unwrap_or(&s.code), false).text);
            }
            if get("showPercent")
                && let Some(p) = share
            {
                let code = code.filter(|c| c.contains('%')).unwrap_or("0%");
                parts.push(format::show(p, code, false).text);
            }
        }
        if parts.is_empty() {
            return None;
        }
        let sep = all
            .kid("separator")
            .or_else(|| own.as_ref().and_then(|o| o.kid("separator")))
            .map_or_else(
                // 没写的话，只有名字和百分比时分两行，别的用逗号。
                || {
                    let split = get("showPercent") && !get("showVal") && !get("showSerName");
                    if split { "\n" } else { ", " }.to_owned()
                },
                |s| s.text.clone(),
            );
        // 单独改过字的标签只写了改掉的部分，其余的跟着大家。
        let mine = own
            .as_ref()
            .and_then(|o| o.kid("txPr").or_else(|| o.down("tx/rich")));
        let every = all.kid("txPr").cloned();
        self.base.splice(0..0, every.clone());
        let mut t = self.font(mine.or(every.as_ref()), 10.0, false);
        self.base.drain(0..every.iter().len());
        let key = get("showLegendKey").then(|| self.fill(s, Some(i), self.vary));
        self.tag(&mut t, own.as_ref(), Some(&all), key);
        let at = own
            .as_ref()
            .and_then(|o| o.val("dLblPos"))
            .or_else(|| all.val("dLblPos"))
            .unwrap_or("")
            .to_owned();
        let mut text = parts.join(&sep);
        let still = |e: Option<&El>| {
            e.and_then(|e| e.find("bodyPr"))
                .is_some_and(|b| b.at("wrap") == Some("none"))
        };
        if !self.loose && !still(mine) && !still(every.as_ref()) {
            // 2013 年起可以自己拉宽标签，写在扩展里。
            let own = own
                .as_ref()
                .and_then(|o| o.kid("extLst")?.find("manualLayout")?.val_num("w"));
            // 左右边距写着就按写的减。
            let body = mine.or(every.as_ref()).and_then(|e| e.find("bodyPr"));
            let side = |n: &str| {
                body.and_then(|b| b.at(n)?.parse::<f64>().ok())
                    .map_or(1.0, |v| v / 12700.0)
            };
            let room = own.unwrap_or(0.2) * self.size.0 - side("lIns") - side("rIns");
            text = narrow(&text, room.max(t.size), t.size);
        }
        Some((text, t, at))
    }

    /// 标签拖到了哪里、有没有底色和边框。
    fn tag(&mut self, t: &mut Type, own: Option<&El>, all: Option<&El>, key: Option<Fill>) {
        let by = own.and_then(|o| o.down("layout/manualLayout")).map(|m| {
            let f = |n: &str| m.val_num(n).filter(|v| v.abs() < 1.0).unwrap_or(0.0);
            (f("x") * self.size.0, f("y") * self.size.1)
        });
        let by = by.unwrap_or_default();
        let polar = own.and_then(|o| o.down("layout/manualLayout")).map(|m| {
            let f = |n: &str| m.val_num(n).unwrap_or(0.0);
            (f("turn"), f("out"))
        });
        let polar = polar.unwrap_or_default();
        let moved = by != (0.0, 0.0) || polar != (0.0, 0.0);
        let look = own
            .and_then(|o| o.kid("spPr"))
            .or_else(|| all.and_then(|a| a.kid("spPr")))
            .cloned();
        let fill = look
            .as_ref()
            .and_then(|e| self.look.fill(e, self.kit))
            .unwrap_or(Fill::None);
        let edge = self.stroke(look.as_ref(), None);
        // 饼图的引线写在正文里，别的图写在 2013 年起的扩展里。
        let lead = all.filter(|_| moved).and_then(|a| {
            (a.on("showLeaderLines") == Some(true)
                || a.kid("extLst")
                    .and_then(|x| x.find("showLeaderLines"))
                    .and_then(|x| x.flag("val"))
                    == Some(true))
            .then(|| a.find("leaderLines").and_then(|l| l.kid("spPr")).cloned())
        });
        let gray = Color::hex("a6a6a6").unwrap_or(Color::BLACK);
        let lead = lead.and_then(|l| self.stroke(l.as_ref(), Some(Line::plain(gray, 0.75))));
        let plain = matches!(fill, Fill::None) && edge.is_none() && key.is_none();
        if moved || !plain {
            t.tag = Some(Box::new(Tag {
                by,
                polar,
                fill,
                edge,
                key,
                lead,
                root: None,
            }));
        }
    }

    /// 可能有好几行的字，竖着居中在 `y`。
    fn lines(&mut self, x: f64, y: f64, anchor: &str, t: &Type, s: &str) {
        let v: Vec<&str> = s.split('\n').collect();
        let (mut x, mut y) = (x, y);
        if let Some(g) = &t.tag {
            let root = g.root.unwrap_or((x, y));
            x += g.by.0;
            y += g.by.1;
            let text = v.iter().map(|l| width(l, t.size)).fold(0.0, f64::max);
            let key = if g.key.is_some() { t.size * 0.8 } else { 0.0 };
            let (w, h) = (text + key + 6.0, v.len() as f64 * t.size * 1.2 + 3.0);
            let left = match anchor {
                "start" => x - 3.0,
                "end" => x - w + 3.0,
                _ => x - w / 2.0,
            };
            let b = Area {
                x: left,
                y: y - h / 2.0,
                w,
                h,
            };
            if let Some(l) = &g.lead {
                // 引到框上离得最近的一边的正中。
                let (cx, cy) = (b.x + w / 2.0, b.y + h / 2.0);
                let ends = [(b.x, cy), (b.x + w, cy), (cx, b.y), (cx, b.y + h)];
                let far = |p: &(f64, f64)| (p.0 - root.0).hypot(p.1 - root.1);
                let end = ends.into_iter().min_by(|a, b| far(a).total_cmp(&far(b)));
                if let Some(end) = end.filter(|e| far(e) > t.size) {
                    self.line(root, end, l);
                }
            }
            self.rect(b, &g.fill, g.edge.as_ref());
            if let Some(f) = &g.key {
                let k = t.size * 0.5;
                let q = Area {
                    x: left + 3.0,
                    y: y - k / 2.0,
                    w: k,
                    h: k,
                };
                self.rect(q, f, None);
            }
            // 有小方块时字往右让，不管原来怎么对齐。
            x = match anchor {
                "start" => x + key,
                "end" => x,
                _ => x + key / 2.0,
            };
        }
        for (i, l) in v.iter().enumerate() {
            let dy = (i as f64 - (v.len() as f64 - 1.0) / 2.0) * t.size * 1.2 + t.size * 0.35;
            self.text(x, y + dy, anchor, t, l);
        }
    }
}

impl Canvas<'_, '_> {
    /// `from` 以后画的，出了 `a` 的都裁掉。
    fn cut(&mut self, from: usize, a: Area) {
        let id = self.kit.id();
        let body = self.out.split_off(from);
        let _ = write!(
            self.out,
            r##"<clipPath id="cut{id}"><rect x="{}" y="{}" width="{}" height="{}"/></clipPath><g clip-path="url(#cut{id})">{body}</g>"##,
            r2(a.x),
            r2(a.y),
            r2(a.w),
            r2(a.h)
        );
    }
}

/// 有没有点落在 `a` 外面。
fn outside(v: &[(f64, f64)], a: Area) -> bool {
    v.iter().any(|q| {
        q.0 < a.x - 0.5 || q.0 > a.x + a.w + 0.5 || q.1 < a.y - 0.5 || q.1 > a.y + a.h + 0.5
    })
}

fn rich(e: &El) -> String {
    let e = e.kid("rich").unwrap_or(e);
    e.all("p")
        .map(|p| p.all("r").map(|r| r.words()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

fn manual(e: Option<&El>, w: f64, h: f64) -> Option<(Area, bool)> {
    let m = e?.down("layout/manualLayout")?;
    let f = |n: &str| m.val_num(n);
    // 宽、高可以写成右边、下边在哪里。
    let size = |n: &str, from: &str| {
        let v = f(n).unwrap_or(0.0);
        if m.val(&format!("{n}Mode")) == Some("edge") {
            (v - f(from).unwrap_or(0.0)).max(0.0)
        } else {
            v
        }
    };
    let a = Area {
        x: f("x")? * w,
        y: f("y")? * h,
        w: size("w", "x") * w,
        h: size("h", "y") * h,
    };
    Some((a, m.val("layoutTarget") == Some("inner")))
}

/// 标题拖到了哪里：`Ok` 是左上角，`Err` 是离原来的位置多远。
fn dragged(e: Option<&El>, w: f64, h: f64) -> Option<Result<(f64, f64), (f64, f64)>> {
    let edge = e?.down("layout/manualLayout")?.val("xMode") == Some("edge");
    let a = manual(e, w, h)?.0;
    Some(if edge {
        Ok((a.x, a.y))
    } else {
        Err((a.x, a.y))
    })
}

/// 数据标签的字太宽就折行：连边距不超过图宽的五分之一，一个词都放不下时从中间断开。
fn narrow(s: &str, room: f64, size: f64) -> String {
    let mut out: Vec<String> = Vec::new();
    for l in s.split('\n') {
        let mut line = String::new();
        for word in l.split_inclusive(' ') {
            if !line.is_empty() && width(&line, size) + width(word.trim_end(), size) > room {
                out.push(std::mem::take(&mut line).trim_end().to_owned());
            }
            if width(word.trim_end(), size) <= room {
                line.push_str(word);
                continue;
            }
            for c in word.chars() {
                if !line.is_empty()
                    && width(&line, size) + width(c.encode_utf8(&mut [0; 4]), size) > room
                {
                    out.push(std::mem::take(&mut line));
                }
                line.push(c);
            }
        }
        out.push(line.trim_end().to_owned());
    }
    out.join("\n")
}

fn draw_chart(x: &El, w: f64, h: f64, look: &Look<'_>, kit: &mut Kit) -> Option<String> {
    let chart = x.kid("chart")?;
    let area = chart.kid("plotArea")?;
    let mut plots = Vec::new();
    for e in &area.kids {
        let kind = match &*e.name {
            "barChart" | "bar3DChart" => Kind::Bar {
                flat: e.val("barDir") == Some("bar"),
            },
            "lineChart" | "line3DChart" => Kind::Line,
            "areaChart" | "area3DChart" => Kind::Area,
            "pieChart" | "pie3DChart" | "ofPieChart" => Kind::Pie { hole: 0.0 },
            "doughnutChart" => Kind::Pie {
                hole: e.val_num("holeSize").unwrap_or(50.0) / 100.0,
            },
            "scatterChart" => Kind::Scatter { bubble: false },
            "bubbleChart" => Kind::Scatter { bubble: true },
            "radarChart" => Kind::Radar {
                filled: e.val("radarStyle") == Some("filled"),
            },
            "stockChart" => Kind::Stock,
            "surfaceChart" | "surface3DChart" => Kind::Surface,
            "boxChart" => Kind::Boxes,
            "treeChart" => Kind::Tree { sun: false },
            "sunChart" => Kind::Tree { sun: true },
            _ => continue,
        };
        plots.push(Plot {
            kind,
            stack: match e.val("grouping") {
                Some("stacked") => 1,
                Some("percentStacked") => 2,
                _ => 0,
            },
            series: e
                .all("ser")
                .enumerate()
                .map(|(i, s)| series(s, i))
                .collect(),
            axes: e
                .all("axId")
                .filter_map(|a| a.at("val"))
                .map(str::to_owned)
                .collect(),
            e: e.clone(),
        });
    }
    if plots.is_empty() {
        return None;
    }
    // PowerPoint 总写着英语，得看整份文件是什么语言。
    let lang = if kit.lang.is_empty() {
        x.val("lang").unwrap_or("").to_owned()
    } else {
        kit.lang.clone()
    };
    let mut c = Canvas {
        look,
        kit,
        out: String::new(),
        base: x.kid("txPr").cloned().into_iter().collect(),
        vary: plots.len() == 1
            && plots[0].series.len() == 1
            && plots[0].e.on("varyColors").unwrap_or(false),
        style: x.val_num("style").map_or(2, |v| v as u32 % 100),
        total: (
            plots.iter().map(|p| p.series.len()).sum(),
            plots
                .iter()
                .flat_map(|p| p.series.iter().map(|s| s.values.len()))
                .max()
                .unwrap_or(1),
        ),
        loose: x.on("loose") == Some(true),
        fresh: x.on("fresh") == Some(true),
        lang,
        unit: 1.0,
        blank: match chart.val("dispBlanksAs") {
            Some("zero") => Blank::Zero,
            Some("span") => Blank::Span,
            _ => Blank::Gap,
        },
        size: (w, h),
    };
    // 底。
    let props = x.kid("spPr").cloned();
    // 什么都没写时，Excel 铺白底、画一圈边；PowerPoint 和 Word 里是空的，33 号以后的样式才有底，41 号以后是黑底。
    let framed = c.kit.cells.is_some() || c.style > 32;
    let paper = look
        .scheme(if c.style > 40 { "tx1" } else { "bg1" })
        .unwrap_or(Color::WHITE);
    let paper = if framed {
        Fill::Solid(paper)
    } else {
        Fill::None
    };
    let back = props
        .as_ref()
        .and_then(|p| look.fill(p, c.kit))
        .unwrap_or(paper);
    let edge = c.stroke(
        props.as_ref(),
        (props.is_none() && c.style <= 40 && framed)
            .then(|| Line::plain(Color::hex("888888").unwrap_or(Color::BLACK), 0.75)),
    );
    c.rect(
        Area {
            x: 0.0,
            y: 0.0,
            w,
            h,
        },
        &back,
        edge.as_ref(),
    );

    let mut room = Area {
        x: 6.0,
        y: 6.0,
        w: w - 12.0,
        h: h - 12.0,
    };
    // 标题。
    let single = plots.len() == 1 && plots[0].series.len() == 1;
    let deleted = chart.on("autoTitleDeleted") == Some(true);
    let title = chart
        .kid("title")
        .map(|t| t.kid("tx").map(rich).filter(|t| !t.is_empty()));
    // 我们自己写的，用界面的字体：文件里的字体可能缺字。
    let mut plain = false;
    let title = match title {
        Some(Some(t)) => Some(t),
        Some(None) if single && plots[0].series[0].named => Some(plots[0].series[0].name.clone()),
        Some(None) => {
            plain = true;
            Some(t!("图表标题").into())
        }
        None if single && !deleted && plots[0].series[0].named => {
            Some(plots[0].series[0].name.clone())
        }
        None => None,
    };
    if let Some(t) = title {
        let e = chart.kid("title");
        let holder = e.and_then(|e| e.down("tx/rich").or(e.kid("txPr"))).cloned();
        let mut ty = c.font(
            holder.as_ref(),
            18.0,
            e.is_none_or(|e| e.find("defRPr").is_none()),
        );
        if plain {
            ty.css = ty.css.replacen(
                "font-family=\"",
                &format!("font-family=\"'{}',", ariadne_lang::current().font),
                1,
            );
        }
        let n = t.split('\n').count() as f64;
        let tall = ty.size * 1.25 * n;
        let usual = (w / 2.0, room.y + ty.size * 0.28);
        let (tx, tyy) = match dragged(e, w, h) {
            None => usual,
            Some(Err((x, y))) => (usual.0 + x, usual.1 + y),
            Some(Ok((x, y))) => {
                let wide = t.split('\n').map(|l| width(l, ty.size)).fold(0.0, f64::max);
                (x + wide / 2.0, y)
            }
        };
        c.lines(tx, tyy + tall / 2.0, "middle", &ty, &t);
        if e.and_then(|e| e.on("overlay")) != Some(true) {
            room.y += tall + ty.size * 0.93;
            room.h -= tall + ty.size * 0.93;
        }
    }
    let bands = matches!(plots[0].kind, Kind::Surface)
        .then(|| solid::bands(&mut c, &plots, area, room.h * 0.42));
    legend(&mut c, chart, &plots, bands.as_ref(), &mut room, w, h);
    let laid = manual(Some(area), w, h).filter(|(a, _)| a.w > 1.0 && a.h > 1.0);
    let full = c.loose && laid.is_some_and(|l| l.1);
    let deep = plots[0].e.name.contains("3D") || bands.is_some();
    match plots[0].kind {
        Kind::Pie { .. } if deep => {
            solid::pie(&mut c, &plots[0], chart, laid.map_or(room, |l| l.0))
        }
        Kind::Pie { .. } if plots[0].e.is("ofPieChart") => {
            extra::split_pie(&mut c, &plots[0], laid.map_or(room, |l| l.0));
        }
        Kind::Tree { sun: false } => extra::tree(&mut c, &plots[0], laid.map_or(room, |l| l.0)),
        Kind::Tree { sun: true } => extra::sun(&mut c, &plots[0], laid.map_or(room, |l| l.0)),
        Kind::Radar { .. } | Kind::Pie { .. } => {}
        _ if deep => {
            solid::draw(
                &mut c,
                &plots,
                chart,
                area,
                laid.map_or(room, |l| l.0),
                bands.as_ref(),
            );
            return Some(c.out);
        }
        _ => {}
    }
    match plots[0].kind {
        Kind::Pie { .. } if deep || plots[0].e.is("ofPieChart") => {}
        Kind::Tree { .. } => {}
        Kind::Pie { .. } => pies(&mut c, &plots[0], laid.map_or(room, |l| l.0), full),
        Kind::Radar { .. } => radar(&mut c, &plots, area, laid.map_or(room, |l| l.0), full),
        _ => axes_and_plots(&mut c, &plots, area, room, laid),
    }
    Some(c.out)
}

fn legend(
    c: &mut Canvas<'_, '_>,
    chart: &El,
    plots: &[Plot],
    bands: Option<&solid::Bands>,
    room: &mut Area,
    w: f64,
    h: f64,
) {
    let Some(l) = chart.kid("legend") else { return };
    let ty = c.font(l.kid("txPr"), 10.0, false);
    let gone: Vec<usize> = l
        .all("legendEntry")
        .filter(|e| e.on("delete") == Some(true))
        .filter_map(|e| Some(e.val_num("idx")? as usize))
        .collect();
    // 每一项：样子和名字。
    let mut items: Vec<(Fill, Option<Line>, Kind, String, Series)> = Vec::new();
    for b in bands.into_iter().flat_map(|b| &b.list) {
        let fill = b.fill.map_or(Fill::None, Fill::Solid);
        items.push((
            fill,
            b.line.clone(),
            Kind::Surface,
            b.name.clone(),
            Series::default(),
        ));
    }
    for p in plots.iter().filter(|_| bands.is_none()) {
        // 按涨跌、按最外层分类的，图例自己写着。
        if let Some(keys) = p.e.kid("keys") {
            for (i, k) in keys.all("key").enumerate() {
                let own = k.kid("spPr").and_then(|e| c.look.fill(e, c.kit));
                let fill = own.unwrap_or_else(|| Fill::Solid(c.tone(i, c.total.1.max(i + 1))));
                let name = k.at("name").unwrap_or("").to_owned();
                items.push((fill, None, Kind::Surface, name, Series::default()));
            }
            continue;
        }
        let by_point = matches!(p.kind, Kind::Pie { .. }) || c.vary;
        if by_point {
            let Some(s) = p.series.first() else { continue };
            for i in 0..s.values.len() {
                let f = c.fill(s, Some(i), true);
                let name = s
                    .cats
                    .get(i)
                    .filter(|n| !n.is_empty())
                    .cloned()
                    .unwrap_or_else(|| (i + 1).to_string());
                items.push((f, None, p.kind, name, s.clone()));
            }
        } else {
            for s in &p.series {
                let f = c.fill(s, None, false);
                // 立体的折线是一条带子，图例里是方块。
                if p.e.is("line3DChart") {
                    items.push((f, None, Kind::Surface, s.name.clone(), s.clone()));
                    continue;
                }
                let line = match p.kind {
                    Kind::Line
                    | Kind::Stock
                    | Kind::Scatter { bubble: false }
                    | Kind::Radar { filled: false } => series_line(c, s, p),
                    _ => None,
                };
                items.push((f, line, p.kind, s.name.clone(), s.clone()));
            }
        }
    }
    // 趋势线排在所有系列后面；LibreOffice 排在自己的系列后面。
    let lines = plots
        .iter()
        .flat_map(|p| &p.series)
        .flat_map(|s| s.e.all("trendline").map(move |t| (s, t)));
    for (s, t) in lines {
        let kind = match t.val("trendlineType") {
            Some("linear") => t!("线性"),
            Some("exp") => t!("指数"),
            Some("log") => t!("对数"),
            Some("poly") => t!("多项式"),
            Some("power") => t!("乘幂"),
            _ => {
                let n = t.val_num("period").unwrap_or(2.0);
                &tf!("{n} 期移动平均", n)
            }
        };
        let name = t
            .kid("name")
            .map(|n| n.words())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| format!("{kind} ({})", s.name));
        let base = c.accent(s.index);
        let line = c.stroke(t.kid("spPr"), Some(Line::plain(base, 1.5)));
        let at = if c.loose {
            items
                .iter()
                .rposition(|i| i.4.index == s.index)
                .map_or(items.len(), |i| i + 1)
        } else {
            items.len()
        };
        items.insert(
            at,
            (
                Fill::None,
                line,
                Kind::Line,
                name,
                Series {
                    e: El::default(),
                    ..s.clone()
                },
            ),
        );
    }
    let mut n = 0;
    items.retain(|_| {
        n += 1;
        !gone.contains(&(n - 1))
    });
    if items.is_empty() {
        return;
    }
    let pos = l.val("legendPos").unwrap_or("r");
    let flat = matches!(pos, "t" | "b");
    // 竖着排时，堆起来的从上往下念，和图上的次序一样；并排的横条也是。
    let upward = plots.iter().any(|p| match p.kind {
        Kind::Bar { flat } => flat == (p.stack == 0),
        Kind::Area | Kind::Line => p.stack > 0,
        _ => false,
    });
    if !flat && upward && !c.vary {
        items.reverse();
    }
    let key = ty.size
        * if items.iter().any(|i| i.1.is_some() && i.2 != Kind::Surface) {
            2.4
        } else if flat {
            0.5
        } else {
            0.7
        };
    let mut row = ty.size * 1.5;
    let (gap, after) = if flat {
        (ty.size * 0.32, ty.size * 0.72)
    } else {
        (4.0, 10.0)
    };
    let mut widths: Vec<f64> = items
        .iter()
        .map(|i| key + gap + width(&i.3, ty.size) + after)
        .collect();
    let laid = manual(Some(l), w, h);
    let total: f64 = widths.iter().sum();
    let widest = widths.iter().copied().fold(0.0, f64::max).min(w * 0.45);
    let overlay = l.on("overlay") == Some(true);
    // 横排时一行放几个。
    let (mut rows, mut line, mut used) = (Vec::new(), Vec::new(), 0.0);
    let most = laid
        .as_ref()
        .map(|(a, _)| a.w)
        .filter(|v| *v > 1.0)
        .unwrap_or(if c.loose { room.w * 0.94 } else { w * 0.9 });
    // 自己拉过大小的，宽得下两列就分列，每一项在框里匀开。
    let broad = widths.iter().copied().fold(1.0, f64::max);
    let boxed = laid.as_ref().filter(|(a, _)| a.w > 1.0 && a.h > 1.0);
    let one_line = flat || boxed.is_some_and(|(a, _)| a.w > (broad * 2.0).min(total * 0.74));
    // 一行放不下时，Excel 按最宽的一项排成整齐的几列；列数在行数不变的前提下取最少的。
    let mut grid = 0.0;
    // 框只有一行高的，字算宽了一点也还是一行。
    let single = boxed.is_some_and(|(a, _)| a.h < row * 1.9 && total < a.w * 1.35);
    if one_line && !single && !c.loose && total > most + 1.0 && items.len() > 1 {
        let broad = broad.min(most);
        let n = items.len();
        let columns = ((most + 1.0) / broad).floor().max(1.0) as usize;
        let columns = n.div_ceil(n.div_ceil(columns));
        grid = broad * columns as f64;
        widths = vec![broad; n];
        rows = (0..n)
            .collect::<Vec<_>>()
            .chunks(columns)
            .map(<[usize]>::to_vec)
            .collect();
    } else if one_line {
        for (i, v) in widths.iter().enumerate() {
            if !single && used + v > most + 1.0 && !line.is_empty() {
                rows.push(std::mem::take(&mut line));
                used = 0.0;
            }
            used += v;
            line.push(i);
        }
        rows.push(line);
    } else {
        rows = (0..items.len()).map(|i| vec![i]).collect();
    }
    if let Some((a, _)) = boxed {
        row = row.max(a.h / rows.len() as f64);
    }
    let tall = row * rows.len() as f64;
    let (x, y) = match (&laid, pos) {
        (Some((a, _)), _) => (a.x, a.y + ((a.h - tall) / 2.0).max(0.0)),
        (_, "t") => (room.x, room.y),
        (_, "b") => (room.x, room.y + room.h - tall),
        (_, "l") => (room.x, room.y + (room.h - tall).max(0.0) / 2.0),
        (_, "tr") => (room.x + room.w - widest, room.y),
        _ => (
            room.x + room.w - widest,
            room.y + (room.h - tall).max(0.0) / 2.0,
        ),
    };
    for (r, line) in rows.iter().enumerate() {
        let own: f64 = line.iter().map(|&i| widths[i]).sum::<f64>().max(grid);
        let spare = (laid.as_ref().map_or(room.w, |(a, _)| a.w) - own).max(0.0);
        // 框比字宽出很多时，空隙匀到每一项之间。
        let apart = if boxed.is_some() && one_line && grid == 0.0 {
            spare / (line.len() + 1) as f64
        } else {
            0.0
        };
        let mut x = match (one_line, apart > 0.0) {
            (true, true) => x + apart,
            (true, false) => x + spare / 2.0,
            _ => x,
        };
        let cy = y + row * (r as f64 + 0.5);
        for &i in line {
            let (fill, stroke, kind, name, s) = items[i].clone();
            match kind {
                Kind::Line
                | Kind::Stock
                | Kind::Scatter { bubble: false }
                | Kind::Radar { filled: false } => {
                    let base = stroke.as_ref().map_or_else(|| solid(&fill), |l| l.color);
                    if let Some(l) = &stroke {
                        c.line((x, cy), (x + key, cy), l);
                    }
                    c.marker(
                        &s,
                        usize::MAX,
                        x + key / 2.0,
                        cy,
                        kind == Kind::Scatter { bubble: false } && stroke.is_none(),
                        base,
                    );
                }
                _ => {
                    let k = ty.size * if flat { 0.5 } else { 0.62 };
                    // 和线放在一起时，色块也拉到线那么长。
                    let wide = if key > ty.size { key } else { k };
                    c.rect(
                        Area {
                            x: x + (key - wide) / 2.0,
                            y: cy - k / 2.0,
                            w: wide,
                            h: k,
                        },
                        &fill,
                        stroke.as_ref(),
                    );
                }
            }
            c.text(x + key + gap, cy + ty.size * 0.35, "start", &ty, &name);
            x += widths[i] + apart;
        }
    }
    if laid.is_none() && !overlay {
        match pos {
            "t" => {
                room.y += tall + 4.0;
                room.h -= tall + 4.0;
            }
            "b" => room.h -= tall + 4.0,
            "l" => {
                room.x += widest + 4.0;
                room.w -= widest + 4.0;
            }
            _ => room.w -= widest + 4.0,
        }
    }
}

fn solid(f: &Fill) -> Color {
    match f {
        Fill::Solid(c) => *c,
        Fill::Gradient { stops, .. } => stops[0].1,
        Fill::Pattern { fore, .. } => *fore,
        _ => Color::BLACK,
    }
}

fn series_line(c: &mut Canvas<'_, '_>, s: &Series, p: &Plot) -> Option<Line> {
    let base = c.accent(s.index);
    // 线多粗跟着样式走。
    let thick = [3.0, 5.0, 5.0, 7.0, 5.0, 5.0][(c.style.clamp(1, 48) as usize - 1) / 8] * 0.75;
    let default = match p.kind {
        Kind::Stock => None,
        Kind::Scatter { .. }
            if p.e.val("scatterStyle") == Some("lineMarker") && s.e.kid("spPr").is_none() =>
        {
            Some(Line::plain(base, thick))
        }
        _ => Some(Line {
            cap: "round",
            join: "round",
            ..Line::plain(base, thick)
        }),
    };
    let e = s.e.kid("spPr").cloned();
    let mut l = c.stroke(e.as_ref(), default)?;
    l.join = "round";
    Some(l)
}

/// `full`：给的位置正好是图形的外框，不用再留字的地方。
fn pies(c: &mut Canvas<'_, '_>, p: &Plot, a: Area, full: bool) {
    let Kind::Pie { hole } = p.kind else { return };
    let rings: Vec<&Series> = if hole > 0.0 {
        p.series.iter().collect()
    } else {
        p.series.iter().take(1).collect()
    };
    let outside = rings.iter().any(|s| {
        s.e.kid("dLbls")
            .or_else(|| p.e.kid("dLbls"))
            .and_then(|d| d.val("dLblPos"))
            .is_none_or(|p| p == "outEnd" || p == "bestFit")
    });
    let any = p.e.kid("dLbls").is_some() || rings.iter().any(|s| s.e.kid("dLbls").is_some());
    let r = a.w.min(a.h) / 2.0
        * if full {
            1.0
        } else if outside && any {
            0.84
        } else {
            0.96
        };
    let burst = rings.iter().flat_map(|s| {
        s.e.all("dPt")
            .map(|d| d.val_num("explosion"))
            .chain([s.e.val_num("explosion")])
    });
    let burst = burst.flatten().fold(0.0, f64::max) / 100.0;
    let r = r / (1.0 + burst.min(1.0));
    let (cx, cy) = (a.x + a.w / 2.0, a.y + a.h / 2.0);
    let first = p.e.val_num("firstSliceAng").unwrap_or(0.0);
    let r = if hole > 0.0 || full {
        r
    } else {
        r.min(shrink(c, p, rings[0], a, first)).max(r * 0.5)
    };
    let ring = r * (1.0 - hole) / rings.len().max(1) as f64;
    for (k, s) in rings.iter().enumerate() {
        let (r1, r0) = if hole > 0.0 {
            (r * hole + ring * (k + 1) as f64, r * hole + ring * k as f64)
        } else {
            (r, 0.0)
        };
        let total: f64 = s.values.iter().flatten().map(|v| v.abs()).sum();
        let mut at = first;
        // LibreOffice 的饼默认逆时针排：从起点往回放。
        let back = p.e.on("counter") == Some(true);
        for (i, v) in s.values.iter().enumerate() {
            let share = v.unwrap_or(0.0).abs() / total.max(1e-300);
            let sweep = share * 360.0;
            if sweep <= 0.0 {
                continue;
            }
            if back {
                at -= sweep;
            }
            let own =
                s.e.all("dPt")
                    .find(|d| d.val_num("idx") == Some(i as f64))
                    .cloned();
            let out = own
                .as_ref()
                .and_then(|d| d.val_num("explosion"))
                .or_else(|| s.e.val_num("explosion"))
                .unwrap_or(0.0)
                / 100.0
                * r;
            let mid = (at + sweep / 2.0 - 90.0).to_radians();
            let (ox, oy) = (cx + out * mid.cos(), cy + out * mid.sin());
            let p2 = |rr: f64, deg: f64| {
                let t = (deg - 90.0).to_radians();
                (ox + rr * t.cos(), oy + rr * t.sin())
            };
            let fill = c.fill(s, Some(i), p.e.on("varyColors").unwrap_or(true));
            let props = own
                .as_ref()
                .and_then(|d| d.kid("spPr"))
                .or_else(|| s.e.kid("spPr"))
                .cloned();
            let line = c.stroke(props.as_ref(), None);
            // 整圆分两段画。
            let halves = if sweep > 359.9 {
                vec![(at, 180.0), (at + 180.0, 180.0)]
            } else {
                vec![(at, sweep)]
            };
            for (at, sweep) in halves {
                let (a1, b1, a0, b0) = (
                    p2(r1, at),
                    p2(r1, at + sweep),
                    p2(r0, at),
                    p2(r0, at + sweep),
                );
                let big = i32::from(sweep > 180.0);
                let d = if r0 > 0.0 {
                    format!(
                        "M{} {}A{r1} {r1} 0 {big} 1 {} {}L{} {}A{r0} {r0} 0 {big} 0 {} {}Z",
                        r2(a1.0),
                        r2(a1.1),
                        r2(b1.0),
                        r2(b1.1),
                        r2(b0.0),
                        r2(b0.1),
                        r2(a0.0),
                        r2(a0.1)
                    )
                } else {
                    format!(
                        "M{} {}L{} {}A{r1} {r1} 0 {big} 1 {} {}Z",
                        r2(ox),
                        r2(oy),
                        r2(a1.0),
                        r2(a1.1),
                        r2(b1.0),
                        r2(b1.1)
                    )
                };
                let f = if let Fill::Gradient { stops, .. } = &fill {
                    Fill::Solid(stops[stops.len() / 2].1)
                } else {
                    fill.clone()
                };
                c.shape(&d, &f, line.as_ref(), a);
            }
            if let Some((t, mut ty, pos)) = c.point_label(&p.e, s, i, Some(share)) {
                if let Some(g) = &mut ty.tag {
                    g.root = Some((ox + r1 * mid.cos(), oy + r1 * mid.sin()));
                }
                let inside = hole > 0.0
                    || matches!(pos.as_str(), "ctr" | "inEnd")
                    || (pos != "outEnd" && share > 0.08);
                let rr = match pos.as_str() {
                    _ if hole > 0.0 => (r0 + r1) / 2.0,
                    "ctr" => r1 * 0.6,
                    "inEnd" => r1 * 0.8,
                    _ if inside => r1 * 0.72,
                    _ => r1 + 4.0,
                };
                let u = (mid.cos(), mid.sin());
                let mut q = (ox + rr * u.0, oy + rr * u.1);
                if !inside {
                    q = beyond(q, u, &t, ty.size);
                    // 再放不下的，也不伸到图表外面去。
                    let (wide, tall) = block(&t, ty.size);
                    let keep = |v: f64, long: f64, all: f64| {
                        v.min(all - long / 2.0 - 2.0).max(long / 2.0 + 2.0)
                    };
                    if ty.tag.as_ref().is_none_or(|g| g.by == (0.0, 0.0)) {
                        q = (keep(q.0, wide, c.size.0), keep(q.1, tall, c.size.1));
                    }
                }
                if let Some(g) = &mut ty.tag {
                    g.swing((ox, oy), q);
                }
                c.lines(q.0, q.1, "middle", &ty, &t);
            }
            if !back {
                at += sweep;
            }
        }
    }
}

impl Tag {
    /// 老格式里饼图的标签绕着圆心记：转几度、往外多远。换成横竖各挪多少。
    fn swing(&mut self, center: (f64, f64), q: (f64, f64)) {
        let (dx, dy) = (q.0 - center.0, q.1 - center.1);
        if self.polar == (0.0, 0.0) {
            return;
        }
        let r = dx.hypot(dy) + self.polar.1;
        let t = dy.atan2(dx) + self.polar.0.to_radians();
        self.by = (r * t.cos() - dx, r * t.sin() - dy);
    }
}

/// 这几行字有多宽多高。
fn block(t: &str, size: f64) -> (f64, f64) {
    let wide = t.split('\n').map(|l| width(l, size)).fold(0.0, f64::max);
    (wide, t.split('\n').count() as f64 * size * 1.2)
}

/// 饼外面有标签时，饼最大多大才让标签都放得进 `a`。
fn shrink(c: &mut Canvas<'_, '_>, p: &Plot, s: &Series, a: Area, first: f64) -> f64 {
    let total: f64 = s.values.iter().flatten().map(|v| v.abs()).sum();
    let turn = if p.e.on("counter") == Some(true) {
        -1.0
    } else {
        1.0
    };
    let mut at = first;
    let mut out = f64::MAX;
    for (i, v) in s.values.iter().enumerate() {
        let share = v.unwrap_or(0.0).abs() / total.max(1e-300);
        let mid = (at + turn * share * 180.0 - 90.0).to_radians();
        at += turn * share * 360.0;
        let Some((t, ty, pos)) = c
            .point_label(&p.e, s, i, Some(share))
            .filter(|_| share > 0.0)
        else {
            continue;
        };
        let inside = matches!(pos.as_str(), "ctr" | "inEnd") || (pos != "outEnd" && share > 0.08);
        if inside || ty.tag.as_ref().is_some_and(|g| g.by != (0.0, 0.0)) {
            continue;
        }
        let u = (mid.cos(), mid.sin());
        let (wide, tall) = block(&t, ty.size);
        let far = beyond((0.0, 0.0), u, &t, ty.size);
        for (u, far, long, half) in [(u.0, far.0, wide, a.w / 2.0), (u.1, far.1, tall, a.h / 2.0)] {
            if u.abs() > 0.05 {
                out = out.min((half - far.abs() - long / 2.0) / u.abs() - 4.0);
            }
        }
    }
    out
}

/// 圆外面的标签：整块字都在 `q` 朝 `u` 那一边，返回正中在哪里。
fn beyond(q: (f64, f64), u: (f64, f64), t: &str, size: f64) -> (f64, f64) {
    let (wide, tall) = block(t, size);
    let k = |v: f64| (v * 2.0).clamp(-1.0, 1.0) / 2.0;
    (q.0 + wide * k(u.0), q.1 + tall * k(u.1))
}

fn radar(c: &mut Canvas<'_, '_>, plots: &[Plot], area: &El, a: Area, full: bool) {
    let p = &plots[0];
    let Kind::Radar { filled } = p.kind else {
        return;
    };
    let n = p.series.iter().map(|s| s.values.len()).max().unwrap_or(0);
    if n < 3 {
        return;
    }
    let all = || {
        p.series
            .iter()
            .flat_map(|s| s.values.iter().flatten().copied())
    };
    let axis = area.kid("valAx");
    let ty = c.font(area.kid("catAx").and_then(|x| x.kid("txPr")), 10.0, false);
    let r = a.w.min(a.h) / 2.0 - if full { 0.0 } else { ty.size * 1.8 };
    let s = scale(
        axis,
        all().fold(f64::MAX, f64::min),
        all().fold(f64::MIN, f64::max),
        if c.loose {
            Room::Loose(r, 12.0, true)
        } else {
            Room::Ring(r, ty.size)
        },
        true,
    );
    let (cx, cy) = (a.x + a.w / 2.0, a.y + a.h / 2.0);
    let at = |i: usize, k: f64| {
        let t = (360.0 * i as f64 / n as f64 - 90.0).to_radians();
        (cx + r * k * t.cos(), cy + r * k * t.sin())
    };
    let grid = Line::plain(Color::hex("bfbfbf").unwrap_or(Color::BLACK), 0.75);
    let grid_props = axis
        .and_then(|x| x.kid("majorGridlines"))
        .and_then(|g| g.kid("spPr"))
        .cloned();
    let grid = c.stroke(grid_props.as_ref(), Some(grid));
    let vt = c.font(axis.and_then(|x| x.kid("txPr")), 10.0, false);
    let ring = |k: f64| -> String {
        (0..n)
            .map(|i| at(i, k))
            .enumerate()
            .map(|(i, q)| format!("{}{} {}", if i == 0 { 'M' } else { 'L' }, r2(q.0), r2(q.1)))
            .collect::<String>()
            + "Z"
    };
    for t in s.ticks() {
        if let Some(l) = &grid {
            c.shape(&ring(s.at(t)), &Fill::None, Some(l), a);
        }
    }
    let cats = p
        .series
        .iter()
        .map(|s| &s.cats)
        .find(|c| !c.is_empty())
        .cloned()
        .unwrap_or_default();
    for i in 0..n {
        let q = at(i, 1.0 + ty.size / r.max(1.0));
        let anchor = if q.0 > cx + 2.0 {
            "start"
        } else if q.0 < cx - 2.0 {
            "end"
        } else {
            "middle"
        };
        c.text(
            q.0,
            q.1 + ty.size * 0.35,
            anchor,
            &ty,
            cats.get(i).map_or("", String::as_str),
        );
    }
    // LibreOffice 里填满的，第一个系列在最上面。
    let mut order: Vec<&Series> = p.series.iter().collect();
    if filled && c.loose {
        order.reverse();
    }
    for ser in order {
        let pts: Vec<(f64, f64)> = (0..n)
            .map(|i| {
                at(
                    i,
                    s.at(ser.values.get(i).copied().flatten().unwrap_or(s.lo)),
                )
            })
            .collect();
        let d: String = pts
            .iter()
            .enumerate()
            .map(|(i, q)| format!("{}{} {}", if i == 0 { 'M' } else { 'L' }, r2(q.0), r2(q.1)))
            .collect::<String>()
            + "Z";
        let line = series_line(c, ser, p);
        let fill = if filled {
            c.fill(ser, None, false)
        } else {
            Fill::None
        };
        c.shape(&d, &fill, if filled { None } else { line.as_ref() }, a);
        if !filled {
            let base = line
                .as_ref()
                .map_or_else(|| c.accent(ser.index), |l| l.color);
            let marked = p.e.val("radarStyle") == Some("marker") && ser.e.kid("marker").is_none();
            for (i, q) in pts.iter().enumerate() {
                c.marker(ser, i, q.0, q.1, marked, base);
            }
        }
    }
    // 刻度的字在最上面，不让填满的盖住。
    if axis.is_none_or(|x| x.on("delete") != Some(true)) {
        for t in s.ticks() {
            let q = at(0, s.at(t));
            c.text(
                q.0 - 3.0,
                q.1 + vt.size * 0.35,
                "end",
                &vt,
                &format::general(t),
            );
        }
    }
}

/// 类别轴上的格子：有几格，每个点在第几格，点在格子中间还是在格线上。
#[derive(Clone, Debug, Default)]
struct Slots {
    n: usize,
    /// 日期轴上每个点在第几格；空的就是挨着排。
    at: Vec<f64>,
    between: bool,
    backwards: bool,
}

impl Slots {
    /// 第几格落在 0..1 的哪里。
    fn place(&self, slot: f64) -> f64 {
        let n = self.n as f64;
        let k = if self.between {
            (slot + 0.5) / n
        } else {
            slot / (n - 1.0).max(1.0)
        };
        if self.backwards { 1.0 - k } else { k }
    }

    fn slot(&self, i: usize) -> f64 {
        self.at.get(i).copied().unwrap_or(i as f64)
    }

    fn point(&self, i: usize) -> f64 {
        self.place(self.slot(i))
    }
}

/// 日期轴按日子排：每天（月、年）一格。
#[derive(Clone, Debug)]
struct Dates {
    at: Vec<f64>,
    n: usize,
    /// 第一格是哪天；一格是 0 天、1 月、2 年。
    first: f64,
    unit: u8,
}

impl Dates {
    fn unit(v: Option<&str>) -> Option<u8> {
        match v? {
            "days" => Some(0),
            "months" => Some(1),
            "years" => Some(2),
            _ => None,
        }
    }

    fn cell(v: f64, unit: u8) -> f64 {
        let (y, m, _) = super::formula::ymd(v);
        match unit {
            0 => v.floor(),
            1 => (y * 12 + m - 1) as f64,
            _ => y as f64,
        }
    }

    fn new(e: &El, xs: &[Option<f64>]) -> Option<Dates> {
        let mut v: Vec<f64> = xs.iter().flatten().map(|v| v.floor()).collect();
        v.sort_by(f64::total_cmp);
        v.dedup();
        let (first, last) = (*v.first()?, *v.last()?);
        if first < 0.0 || last > 2_958_466.0 {
            return None;
        }
        let near = v.windows(2).map(|w| w[1] - w[0]).fold(f64::MAX, f64::min);
        let unit = Self::unit(e.val("baseTimeUnit")).unwrap_or(match near {
            n if n < 28.0 => 0,
            n if n < 365.0 => 1,
            f64::MAX => 0,
            _ => 2,
        });
        let from = Self::cell(first, unit);
        Some(Dates {
            at: xs
                .iter()
                .enumerate()
                .map(|(i, v)| v.map_or(i as f64, |v| Self::cell(v, unit) - from))
                .collect(),
            n: (Self::cell(last, unit) - from) as usize + 1,
            first,
            unit,
        })
    }

    /// 隔多少写一个日子：每个在第几格、是哪天。`need`：一个标签至少占几格。
    fn ticks(&self, e: &El, need: f64) -> Vec<(f64, f64)> {
        let given = e.val_num("majorUnit").filter(|u| *u >= 1.0);
        let (unit, step) = match given {
            Some(u) => (
                Self::unit(e.val("majorTimeUnit"))
                    .unwrap_or(self.unit)
                    .max(self.unit),
                u,
            ),
            None => {
                // 天数多了换成月，月多了换成年。
                let days = [30.4, 30.4, 365.25][self.unit as usize];
                let long = need
                    * match self.unit {
                        0 => 1.0,
                        _ => days,
                    };
                let nice = |v: f64, list: &[f64]| list.iter().copied().find(|s| *s >= v);
                let whole = [1.0, 2.0, 3.0, 4.0, 5.0, 7.0, 10.0, 14.0, 21.0];
                let years = [
                    1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0, 1000.0, 5000.0,
                ];
                match self.unit {
                    0 if long <= 21.0 => (0, nice(long, &whole).unwrap_or(21.0)),
                    0 | 1 if long <= 12.0 * 30.4 => (
                        1,
                        nice(long / 30.4, &[1.0, 2.0, 3.0, 4.0, 6.0, 12.0]).unwrap_or(12.0),
                    ),
                    _ => (2, nice(long / 365.25, &years).unwrap_or(5000.0)),
                }
            }
        };
        let (y, m, d) = super::formula::ymd(self.first);
        let from = Self::cell(self.first, self.unit);
        let mut out = Vec::new();
        for k in 0..2000 {
            let k = (f64::from(k) * step) as i64;
            let v = match unit {
                0 => self.first + k as f64,
                1 => super::formula::serial(y, m + k, d.min(28)),
                _ => super::formula::serial(y + k, m, d.min(28)),
            };
            let slot = Self::cell(v, self.unit) - from;
            if slot >= self.n as f64 {
                break;
            }
            out.push((slot, v));
        }
        out
    }
}

/// 一根轴：它的元素、刻度、归它管的图。
struct Axis<'a> {
    id: String,
    e: &'a El,
    scale: Option<Scale>,
    /// 数据的范围：最小、最大、有没有柱子、是不是百分比、横着放。
    span: Option<(f64, f64, bool, bool, bool)>,
    pos: String,
    font: Type,
    code: String,
    size: f64,
    outer: Vec<Vec<(usize, String)>>,
    /// 用什么作单位：除以几、写什么。
    unit: (f64, String),
    dates: Option<Dates>,
    slots: Slots,
}

impl Axis<'_> {
    fn show(&self, v: f64) -> String {
        format::show(v / self.unit.0, &self.code, false).text
    }

    fn backwards(&self) -> bool {
        self.e.down("scaling/orientation").and_then(|o| o.at("val")) == Some("maxMin")
    }

    /// 这根轴落在另一根轴的什么值上。
    fn crossing(&self, s: &Scale) -> f64 {
        match (self.e.val("crosses"), self.e.val_num("crossesAt")) {
            (_, Some(v)) => v.clamp(s.lo, s.hi),
            (Some("max"), _) => s.hi,
            (Some("min"), _) => s.lo,
            _ => 0f64.clamp(s.lo, s.hi),
        }
    }
}

/// 数值轴拿什么作单位。
fn display_unit(e: &El) -> (f64, String) {
    let Some(d) = e.kid("dispUnits") else {
        return (1.0, String::new());
    };
    let (k, name) = match d.val("builtInUnit") {
        Some("hundreds") => (1e2, t!("百")),
        Some("thousands") => (1e3, t!("千")),
        Some("tenThousands") => (1e4, t!("万")),
        Some("hundredThousands") => (1e5, t!("十万")),
        Some("millions") => (1e6, t!("百万")),
        Some("tenMillions") => (1e7, t!("千万")),
        Some("hundredMillions") => (1e8, t!("亿")),
        Some("billions") => (1e9, t!("十亿")),
        Some("trillions") => (1e12, t!("万亿")),
        _ => (d.val_num("custUnit").unwrap_or(1.0), ""),
    };
    let name = match d.kid("dispUnitsLbl") {
        None => String::new(),
        Some(l) => l
            .down("tx/rich")
            .map(rich)
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| {
                if name.is_empty() && k != 1.0 {
                    format!("× {}", format::general(k))
                } else {
                    name.to_owned()
                }
            }),
    };
    (if k > 0.0 { k } else { 1.0 }, name)
}

/// 这些图的数据从多少到多少，要不要从零开始，是不是百分比。
fn span(mine: &[&Plot], is_x: bool, count: usize, room: Area) -> (f64, f64, bool, bool) {
    let (mut lo, mut hi) = (f64::MAX, f64::MIN);
    let (mut bars, mut percent) = (false, false);
    let mut see = |v: f64| {
        if v.is_finite() {
            lo = lo.min(v);
            hi = hi.max(v);
        }
    };
    for p in mine {
        bars |= matches!(p.kind, Kind::Bar { .. } | Kind::Area);
        percent |= p.stack == 2;
        if p.stack > 0 && !is_x {
            for i in 0..count {
                let (up, down) = sums(p, i);
                let t = if p.stack == 2 {
                    (up - down).max(1e-300)
                } else {
                    1.0
                };
                see(up / t);
                see(down / t);
            }
            continue;
        }
        let scatter = matches!(p.kind, Kind::Scatter { .. });
        for s in &p.series {
            if is_x && s.xs.is_empty() {
                see(1.0);
                see(s.values.len() as f64);
            }
            let v = if is_x { &s.xs } else { &s.values };
            for (i, v) in v.iter().enumerate() {
                let Some(v) = v else { continue };
                match s.from.get(i).copied().flatten() {
                    Some(f) => {
                        see(f);
                        see(f + v);
                    }
                    None => see(*v),
                }
            }
            fit::reach(s, is_x, v).into_iter().for_each(&mut see);
            let pts = trend_points(s, scatter, None);
            for t in s.e.all("trendline") {
                if is_x {
                    let (a, b) = fit::stretch(t, &pts);
                    see(a);
                    see(b);
                } else if let Some((c, _)) = fit::fit(t, &pts) {
                    for q in fit::sample(&c, fit::stretch(t, &pts)) {
                        see(q.1);
                    }
                }
            }
        }
    }
    // 气泡也不能出界。
    if mine
        .iter()
        .any(|p| p.kind == Kind::Scatter { bubble: true })
        && hi > lo
    {
        let k = mine[0].e.val_num("bubbleScale").unwrap_or(100.0) / 100.0;
        let r = 0.125 * k * room.w.min(room.h) / if is_x { room.w } else { room.h };
        let r = r.min(0.3);
        let zero = lo > 0.0 && hi - lo > hi / 6.0;
        // 刻度那边还会再留百分之五。
        let d = (hi - if zero { 0.0 } else { lo }) * (0.01 + 0.8 * r / (1.0 - r));
        lo = if zero && lo > d { 0.0 } else { lo - d };
        hi += d;
    }
    (lo, hi, bars, percent)
}

/// 拟合趋势线用的点：散点图是真的横坐标，别的是第几个（日期轴是日子）。
fn trend_points(s: &Series, scatter: bool, dates: Option<&Dates>) -> Vec<(f64, f64)> {
    let days = dates.is_some_and(|d| d.unit == 0);
    s.values
        .iter()
        .enumerate()
        .filter_map(|(i, v)| {
            let x = if (scatter && !s.xs.is_empty()) || days {
                s.xs.get(i).copied().flatten()?
            } else {
                dates.map_or(i as f64, |d| d.at.get(i).copied().unwrap_or(i as f64)) + 1.0
            };
            Some((x, (*v)?))
        })
        .collect()
}

fn axes_and_plots(
    c: &mut Canvas<'_, '_>,
    plots: &[Plot],
    area: &El,
    room: Area,
    laid: Option<(Area, bool)>,
) {
    let flat = plots.iter().any(|p| p.kind == Kind::Bar { flat: true });
    let scatter = matches!(plots[0].kind, Kind::Scatter { .. });
    let count = plots
        .iter()
        .flat_map(|p| p.series.iter().map(move |s| (p.kind, s)))
        .map(|(k, s)| match k {
            // 箱形图一类里有好多个值。
            Kind::Boxes => s.cats.len(),
            _ => s.values.len().max(s.cats.len()),
        })
        .max()
        .unwrap_or(0)
        .max(1);
    let mut axes: Vec<Axis<'_>> = Vec::new();
    for e in area
        .kids
        .iter()
        .filter(|k| k.name.ends_with("Ax") && !k.is("serAx"))
    {
        let id = e.val("axId").unwrap_or("").to_owned();
        let mine: Vec<&Plot> = plots.iter().filter(|p| p.axes.contains(&id)).collect();
        if mine.is_empty() {
            continue;
        }
        let is_x = scatter && mine[0].axes.first() == Some(&id);
        let value = e.is("valAx");
        let span = value.then(|| {
            let (lo, hi, bars, percent) = span(&mine, is_x, count, room);
            (lo, hi, bars, percent, (flat && !scatter) || is_x)
        });
        let percent = span.is_some_and(|s| s.3);
        let dates = e.is("dateAx").then(|| {
            let mut all = mine.iter().flat_map(|p| &p.series);
            all.find(|s| s.xs.iter().any(Option::is_some))
                .and_then(|s| Dates::new(e, &s.xs))
        });
        let dates = dates.flatten();
        let fmt = e.kid("numFmt");
        let code = match fmt.and_then(|f| f.at("formatCode")) {
            Some(f) if fmt.and_then(|f| f.flag("sourceLinked")) != Some(true) => f.to_owned(),
            _ if percent => "0%".into(),
            // 日期轴的写法跟着类别，不跟着数值。
            f if dates.is_some() => mine
                .iter()
                .flat_map(|p| &p.series)
                .find_map(|s| Some(points(s.e.kid("cat")).1).filter(|c| format::is_date(c)))
                .or(f.map(str::to_owned))
                .unwrap_or_default(),
            f => mine
                .iter()
                .flat_map(|p| &p.series)
                .map(|s| s.code.clone())
                .find(|c| !c.is_empty() && c != "General")
                .or(f.map(str::to_owned))
                .unwrap_or_default(),
        };
        let font = c.font(e.kid("txPr"), 10.0, false);
        // 趋势线往后延长时，后面多出几格。
        let more = if value || scatter {
            0.0
        } else {
            mine.iter()
                .flat_map(|p| &p.series)
                .flat_map(|s| s.e.all("trendline"))
                .filter_map(|t| t.val_num("forward"))
                .fold(0.0, f64::max)
        };
        let has_bars = mine
            .iter()
            .any(|p| matches!(p.kind, Kind::Bar { .. } | Kind::Boxes));
        let across = |v: &El| v.is("valAx") && v.val("crossBetween") == Some("midCat");
        let between = has_bars
            || !area
                .kids
                .iter()
                .any(|k| across(k) && k.val("crossAx") == Some(&id));
        let more = (more - if between { 0.5 } else { 0.0 }).ceil().max(0.0) as usize;
        let slots = Slots {
            n: dates.as_ref().map_or(count, |d| d.n) + more.min(1000),
            at: dates.as_ref().map(|d| d.at.clone()).unwrap_or_default(),
            between,
            backwards: e.down("scaling/orientation").and_then(|o| o.at("val")) == Some("maxMin"),
        };
        axes.push(Axis {
            id,
            e,
            scale: None,
            span,
            pos: e.val("axPos").unwrap_or("b").to_owned(),
            font,
            code,
            size: 0.0,
            outer: Vec::new(),
            unit: display_unit(e),
            dates,
            slots,
        });
    }
    let mut cats: Vec<String> = plots
        .iter()
        .flat_map(|p| &p.series)
        .map(|s| &s.cats)
        .find(|c| c.iter().any(|x| !x.is_empty()))
        .cloned()
        .unwrap_or_else(|| (1..=count).map(|i| i.to_string()).collect());
    cats.resize(cats.len().max(count), String::new());
    let outer = plots
        .iter()
        .flat_map(|p| &p.series)
        .map(|s| &s.outer)
        .find(|o| !o.is_empty())
        .cloned()
        .unwrap_or_default();
    let loose = c.loose;
    let rescale = |axes: &mut Vec<Axis<'_>>, w: f64, h: f64| {
        for a in axes {
            let Some((mut lo, mut hi, bars, percent, along)) = a.span else {
                continue;
            };
            if percent {
                // 百分比到头就是 100%，不再往上留。
                (lo, hi) = (lo.max(-1.0 / 1.05), hi.min(1.0 / 1.05));
            }
            let len = if along { w } else { h };
            let fit = match (loose, along) {
                (true, true) => {
                    let one = [lo, hi]
                        .into_iter()
                        .filter(|v| v.is_finite())
                        .map(|v| width(&a.show(v.ceil()), a.font.size))
                        .fold(a.font.size, f64::max);
                    Room::Loose(len, one * 1.1, !scatter)
                }
                (true, false) => Room::Loose(len, a.font.size * 1.17, true),
                (false, true) => Room::Along(len, a.font.size),
                (false, false) => Room::Up(len, a.font.size),
            };
            let mut s = scale(Some(a.e), lo, hi, fit, bars);
            if percent && a.e.down("scaling/max").is_none() {
                s.hi = s.hi.min(1.0);
                s.lo = s.lo.max(-1.0);
            }
            a.scale = Some(s);
        }
    };
    // 数据表：图下面跟着一张表，代替类别的名字。
    let sheet = area.kid("dTable").filter(|_| !flat && !scatter).map(|e| {
        let ty = c.font(e.kid("txPr"), 10.0, false);
        let keys = e.on("showKeys") == Some(true);
        let widest = plots
            .iter()
            .flat_map(|p| &p.series)
            .map(|s| width(&s.name, ty.size))
            .fold(0.0, f64::max);
        let left = widest + 8.0 + if keys { ty.size * 0.5 + 5.0 } else { 0.0 };
        Sheet {
            e,
            row: ty.size * 1.95,
            ty,
            keys,
            left,
        }
    });
    let given = laid.filter(|l| l.1).map(|l| l.0);
    let under = axes
        .iter()
        .filter(|a| a.span.is_none())
        .map(|a| a.font.size * 1.5 + 10.0)
        .fold(5.0, f64::max);
    match given {
        Some(a) => rescale(&mut axes, a.w, a.h),
        None => rescale(
            &mut axes,
            room.w * 0.86,
            room.h - if flat { 5.0 } else { under },
        ),
    }
    // 位置放在哪边：和它交叉的轴倒过来了，或者说“放最大值那头”，就换边。
    let crossed: Vec<(bool, f64)> = axes
        .iter()
        .map(|a| {
            let other =
                a.e.val("crossAx")
                    .and_then(|id| axes.iter().find(|x| x.id == id));
            let back = other.is_some_and(Axis::backwards);
            let far = match a.e.val("tickLblPos") {
                Some("high") => !back,
                Some("low") => back,
                _ => (a.e.val("crosses") == Some("max")) != back,
            };
            // 轴线在图中间时，字也在图里，外面不用留地方。
            let inside = match other.and_then(|o| o.scale.as_ref()) {
                Some(s) if !matches!(a.e.val("tickLblPos"), Some("high" | "low")) => {
                    let k = s.at(a.crossing(s));
                    if far { 1.0 - k } else { k }
                }
                _ => 0.0,
            };
            (far, inside.clamp(0.0, 1.0))
        })
        .collect();
    for (a, (far, inside)) in axes.iter_mut().zip(crossed) {
        let upright = matches!(a.pos.as_str(), "l" | "r");
        // 横着的条形图，类别轴在左边。
        let upright = if scatter {
            upright
        } else if flat {
            a.scale.is_none()
        } else {
            a.scale.is_some()
        };
        a.pos = match (upright, far) {
            (true, false) => "l",
            (true, true) => "r",
            (false, false) => "b",
            (false, true) => "t",
        }
        .into();
        if a.e.on("delete") == Some(true) {
            continue;
        }
        if a.e.val("tickLblPos") != Some("none") {
            a.size = if upright {
                let widest = match &a.scale {
                    Some(s) => s
                        .ticks()
                        .iter()
                        .map(|t| width(&a.show(*t), a.font.size))
                        .fold(0.0, f64::max),
                    None => cats
                        .iter()
                        .map(|t| width(t, a.font.size))
                        .fold(0.0, f64::max)
                        .min(room.w * 0.35),
                };
                widest + 7.0
            } else if let (Some(d), None) = (&a.dates, &a.scale) {
                let widest = width(&a.show(d.first), a.font.size);
                let per = room.w * 0.86 / a.slots.n as f64;
                if widest + 4.0 > per && a.font.turn.is_none_or(|t| t.abs() > 1.0) {
                    widest + 10.0
                } else {
                    a.font.size * 1.5 + 5.0
                }
            } else {
                let per = room.w * 0.86 / a.slots.n.max(1) as f64;
                let widest = cats
                    .iter()
                    .map(|t| width(t, a.font.size))
                    .fold(0.0, f64::max);
                let turned = a.scale.is_none()
                    && cats.len() > 1
                    && (a.font.turn.is_some_and(|t| t.abs() > 1.0)
                        || (widest > per * 2.2 && cats.len() <= 60));
                if a.scale.is_none() {
                    a.outer = outer.clone();
                }
                let more = a.outer.len() as f64 * a.font.size * 1.45;
                more + if turned {
                    widest.min(room.h * 0.3) * 0.75 + a.font.size
                } else {
                    a.font.size * 1.5 + 5.0
                }
            };
            let len = if upright { room.w } else { room.h };
            a.size = (a.size - inside * len * 0.85).max(3.0);
        }
        if let (Some(t), None, false) = (&sheet, &a.scale, upright) {
            let rows = plots.iter().map(|p| p.series.len()).sum::<usize>();
            a.size = t.row * (rows as f64 + 0.95) + 2.0;
        }
        if !a.unit.1.is_empty() {
            a.size += a.font.size * 1.6;
        }
        if a.e.kid("title").is_some() {
            let e = a.e.kid("title");
            let ty = c.font(
                e.and_then(|t| t.down("tx/rich").or(t.kid("txPr"))),
                10.0,
                true,
            );
            let text = e.and_then(|t| t.kid("tx")).map(rich).unwrap_or_default();
            // 竖着的轴也可以把标题横着写。
            let level = upright && ty.turn == Some(0.0);
            a.size += if level {
                text.split('\n')
                    .map(|l| width(l, ty.size))
                    .fold(0.0, f64::max)
                    + 8.0
            } else {
                ty.size * (0.4 + 1.2 * text.split('\n').count() as f64)
            };
        }
    }
    let side = |p: &str| {
        axes.iter()
            .filter(|a| a.pos == p && a.e.on("delete") != Some(true))
            .map(|a| a.size)
            .fold(0.0, f64::max)
    };
    let inner = match laid {
        Some((a, true)) => a,
        other => {
            let o = other.map_or(room, |l| l.0);
            let left = sheet.as_ref().map_or(0.0, |s| s.left);
            let (l, r, t, b) = (
                side("l").max(left),
                side("r").max(6.0),
                side("t").max(5.0),
                side("b"),
            );
            Area {
                x: o.x + l,
                y: o.y + t,
                w: (o.w - l - r).max(10.0),
                h: (o.h - t - b).max(10.0),
            }
        }
    };
    // 排好版，轴多长就定了，按真的长度再算一遍刻度。
    // 字竖起来、下面带数据表时，Excel 是按字还横着的高度选的刻度。
    let more = match laid {
        Some((_, true)) => 0.0,
        _ if c.loose || scatter || flat => 0.0,
        _ if side("b") > under => side("b") - under + 5.0,
        _ => 0.0,
    };
    rescale(&mut axes, inner.w, inner.h + more);
    let props = area.kid("spPr").cloned();
    // 33 号以后的样式，绘图区有一层底色。
    let tint = match (c.style, &props) {
        (33 | 34, None) => Some(("tx1".to_owned(), 0.9)),
        (k @ 35..=40, None) => Some((format!("accent{}", k - 34), 0.8)),
        (41.., None) => Some(("tx1".to_owned(), 0.05)),
        _ => None,
    };
    let tint = tint
        .and_then(|(n, k)| Some(c.look.scheme(&n)?.graded(k)))
        .map_or(Fill::None, Fill::Solid);
    let fill = props
        .as_ref()
        .and_then(|p| c.look.fill(p, c.kit))
        .unwrap_or(tint);
    let line = c.stroke(props.as_ref(), None);
    c.rect(inner, &fill, line.as_ref());

    let gray = Line::plain(Color::hex("868686").unwrap_or(Color::BLACK), 0.75);
    // 格线在下，图在中间，轴在上。
    let grids = ["minorGridlines", "majorGridlines"]
        .iter()
        .flat_map(|n| axes.iter().map(move |a| (*n, a)));
    for (name, a) in grids {
        let Some(g) = a.e.kid(name) else { continue };
        let Some(l) = c.stroke(g.kid("spPr"), Some(gray.clone())) else {
            continue;
        };
        let upright = matches!(a.pos.as_str(), "l" | "r");
        let minor = name.starts_with("minor");
        let at: Vec<f64> = match &a.scale {
            Some(s) if minor => s
                .between(a.e.val_num("minorUnit"))
                .iter()
                .map(|t| s.at(*t))
                .collect(),
            Some(s) => s.ticks().iter().map(|t| s.at(*t)).collect(),
            None => {
                let n = a.slots.n.max(1);
                let step = a.e.val_num("tickMarkSkip").unwrap_or(1.0).max(1.0) as usize;
                let step = step.max(n / 400);
                let half = if minor { 0.5 } else { 0.0 };
                (0..=n)
                    .step_by(step)
                    .map(|i| (i as f64 + half) / n as f64)
                    .filter(|k| *k <= 1.0)
                    .collect()
            }
        };
        for k in at {
            if upright {
                let y = inner.y + inner.h * (1.0 - k);
                c.line((inner.x, y), (inner.x + inner.w, y), &l);
            } else {
                let x = inner.x + inner.w * k;
                c.line((x, inner.y), (x, inner.y + inner.h), &l);
            }
        }
    }
    let of = |p: &Plot, value: bool| {
        axes.iter()
            .find(|a| p.axes.contains(&a.id) && a.scale.is_some() == value)
    };
    let mut labels = Vec::new();
    // 面积在最下，线和点在最上。
    let order = |k: Kind| match k {
        Kind::Area => 0,
        Kind::Bar { .. } => 1,
        _ => 2,
    };
    let mut sorted: Vec<&Plot> = plots.iter().collect();
    sorted.sort_by_key(|p| order(p.kind));
    for p in sorted {
        if let Kind::Scatter { bubble } = p.kind {
            let v: Vec<&Axis<'_>> = p
                .axes
                .iter()
                .filter_map(|id| axes.iter().find(|a| a.id == *id))
                .collect();
            if let [x, y, ..] = v[..]
                && let (Some(sx), Some(sy)) = (&x.scale, &y.scale)
            {
                dots(c, p, inner, sx, sy, bubble, &mut labels);
            }
            continue;
        }
        let fallback = scale(None, 0.0, 1.0, Room::Up(inner.h, 10.0), true);
        let value = of(p, true);
        c.unit = value.map_or(1.0, |a| a.unit.0);
        let s = value.and_then(|a| a.scale.clone()).unwrap_or(fallback);
        let cat = of(p, false);
        // 柱子和面积从类别轴的位置长起；LibreOffice 总从零长起。
        let base = match cat {
            Some(a) if !c.loose => a.crossing(&s),
            _ => 0f64.clamp(s.lo, s.hi),
        };
        let slots = cat.map_or_else(
            || Slots {
                n: count,
                between: true,
                ..Slots::default()
            },
            |a| a.slots.clone(),
        );
        let ground = Ground {
            a: inner,
            s: &s,
            slots: &slots,
            base,
            dates: cat.and_then(|a| a.dates.as_ref()),
        };
        let threads = p.e.kid("hiLowLines").is_some() || p.e.kid("upDownBars").is_some();
        match p.kind {
            Kind::Bar { flat } => bars(c, p, &ground, flat, &mut labels),
            Kind::Area => areas(c, p, &ground),
            Kind::Stock if !threads => stock(c, p, &ground),
            Kind::Boxes => extra::boxes(c, p, &ground),
            _ => lines(c, p, &ground, &mut labels),
        }
    }
    c.unit = 1.0;
    for a in &axes {
        let table = sheet
            .as_ref()
            .filter(|_| a.scale.is_none() && matches!(a.pos.as_str(), "b" | "t"));
        draw_axis(c, a, &axes, inner, &cats, &gray, table.is_some());
        if let Some(t) = table {
            data_table(c, t, plots, inner, a, &cats);
        }
    }
    for (x, y, anchor, ty, t) in labels {
        c.lines(x, y, anchor, &ty, &t);
    }
}

/// 画一组数据时脚下的地：范围、刻度、格子、从哪里长起。
struct Ground<'a> {
    a: Area,
    s: &'a Scale,
    slots: &'a Slots,
    base: f64,
    dates: Option<&'a Dates>,
}

impl Ground<'_> {
    fn x(&self, i: usize) -> f64 {
        self.a.x + self.a.w * self.slots.point(i)
    }

    fn y(&self, v: f64) -> f64 {
        self.a.y + self.a.h * (1.0 - self.s.at(v))
    }

    /// 同 `y`，出了坐标范围的照样算在外面。
    fn far(&self, v: f64) -> f64 {
        self.a.y + self.a.h * (1.0 - self.s.far(v))
    }

    /// 第 `i` 个点画不画。
    fn holds(&self, i: usize, v: f64) -> bool {
        self.s.holds(v) && (-1e-9..=1.0 + 1e-9).contains(&self.slots.point(i))
    }

    /// 趋势线的横坐标落在哪一格。
    fn slot(&self, x: f64) -> f64 {
        match self.dates {
            Some(d) if d.unit == 0 => x - d.first,
            _ => x - 1.0,
        }
    }
}

/// 图下面的数据表。
struct Sheet<'a> {
    e: &'a El,
    row: f64,
    ty: Type,
    keys: bool,
    left: f64,
}

fn data_table(
    c: &mut Canvas<'_, '_>,
    t: &Sheet<'_>,
    plots: &[Plot],
    inner: Area,
    a: &Axis<'_>,
    cats: &[String],
) {
    let gray = Line::plain(Color::hex("868686").unwrap_or(Color::BLACK), 0.75);
    let line = c.stroke(t.e.kid("spPr"), Some(gray));
    let on = |n: &str| t.e.on(n) == Some(true);
    let list: Vec<(&Plot, &Series)> = plots
        .iter()
        .flat_map(|p| p.series.iter().map(move |s| (p, s)))
        .collect();
    let n = a.slots.n.max(1);
    let (top, head) = (inner.y + inner.h, t.row * 0.95);
    let y = |i: usize| top + head + t.row * i as f64;
    let (left, right) = (inner.x - t.left, inner.x + inner.w);
    let bottom = y(list.len());
    if let Some(l) = &line {
        for i in 0..=list.len() {
            let edge = i == 0 || i == list.len();
            if (edge && on("showOutline")) || (!edge && on("showHorzBorder")) {
                c.line((left, y(i)), (right, y(i)), l);
            }
        }
        for i in 0..=n {
            let edge = i == 0 || i == n;
            if (edge && on("showOutline")) || (!edge && on("showVertBorder")) {
                let x = inner.x + inner.w * i as f64 / n as f64;
                c.line((x, top), (x, bottom), l);
            }
        }
        if on("showOutline") {
            c.line((left, y(0)), (left, bottom), l);
        }
    }
    let per = inner.w / n as f64;
    let small = |s: &str, ty: &Type| {
        let k = ((per - 3.0) / width(s, ty.size).max(1.0)).clamp(0.5, 1.0);
        Type {
            size: ty.size * k,
            ..ty.clone()
        }
    };
    for (i, name) in cats.iter().enumerate() {
        let x = inner.x + inner.w * a.slots.point(i);
        let ty = small(name, &t.ty);
        c.text(x, top + head / 2.0 + ty.size * 0.35, "middle", &ty, name);
    }
    for (k, (p, s)) in list.iter().enumerate() {
        let mid = y(k) + t.row / 2.0;
        let mut x = left + 4.0;
        if t.keys {
            let r = t.ty.size * 0.5;
            let fill = if matches!(p.kind, Kind::Line | Kind::Stock) {
                let l = series_line(c, s, p);
                l.map_or(Fill::None, |l| Fill::Solid(l.color))
            } else {
                c.fill(s, None, false)
            };
            let key = Area {
                x,
                y: mid - r / 2.0,
                w: r,
                h: r,
            };
            c.rect(key, &fill, None);
            x += r + 4.0;
        }
        c.text(x, mid + t.ty.size * 0.35, "start", &t.ty, &s.name);
        for (i, v) in s.values.iter().enumerate() {
            let Some(v) = v else { continue };
            let text = format::show(*v, &s.code, false).text;
            let ty = small(&text, &t.ty);
            let x = inner.x + inner.w * a.slots.point(i);
            c.text(x, mid + ty.size * 0.35, "middle", &ty, &text);
        }
    }
}

fn draw_axis(
    c: &mut Canvas<'_, '_>,
    a: &Axis<'_>,
    axes: &[Axis<'_>],
    inner: Area,
    cats: &[String],
    gray: &Line,
    table: bool,
) {
    if a.e.on("delete") == Some(true) {
        return;
    }
    let upright = matches!(a.pos.as_str(), "l" | "r");
    let line = c.stroke(a.e.kid("spPr"), Some(gray.clone()));
    // 轴线落在另一根轴的零点上（或指定的位置）。
    let other =
        a.e.val("crossAx")
            .and_then(|id| axes.iter().find(|x| x.id == id));
    let cross = other
        .and_then(|o| o.scale.as_ref())
        .map(|s| s.at(a.crossing(s)))
        .or_else(|| {
            // 和类别轴交叉：在头上还是在尾上。
            let o = other?;
            let max = a.e.val("crosses") == Some("max");
            let slot = a.e.val_num("crossesAt").filter(|v| *v > 1.0);
            Some(match slot {
                Some(v) => {
                    let k = ((v - 1.0) / o.slots.n.max(1) as f64).min(1.0);
                    if o.backwards() { 1.0 - k } else { k }
                }
                None => f64::from(u8::from(max != o.backwards())),
            })
        });
    let far = matches!(a.pos.as_str(), "r" | "t");
    let edge = if far { 1.0 } else { 0.0 };
    let k = cross.unwrap_or(edge);
    let (from, to) = if upright {
        let x = inner.x + inner.w * k;
        ((x, inner.y), (x, inner.y + inner.h))
    } else {
        let y = inner.y + inner.h * (1.0 - k);
        ((inner.x, y), (inner.x + inner.w, y))
    };
    if let Some(l) = &line {
        c.line(from, to, l);
    }
    if table {
        return;
    }
    let place = a.e.val("tickLblPos").unwrap_or("nextTo");
    // 字的位置：挨着轴线，或者贴着图的边。
    let k = if matches!(place, "low" | "high") {
        edge
    } else {
        k
    };
    let ty = &a.font;
    let per = inner.w / a.slots.n.max(1) as f64;
    // 日期太挤就竖过来。
    let mut upright_text = false;
    let ticks: Vec<(f64, String)> = match (&a.scale, &a.dates) {
        (Some(s), _) => s.ticks().iter().map(|t| (s.at(*t), a.show(*t))).collect(),
        (None, Some(d)) => {
            let wide = width(&a.show(d.first), ty.size) + 4.0;
            let need = if upright {
                ty.size * 1.15 / (inner.h / a.slots.n.max(1) as f64)
            } else if wide <= per || ty.turn.is_some_and(|t| t.abs() < 1.0) {
                wide / per
            } else {
                upright_text = true;
                ty.size * 1.15 / per
            };
            d.ticks(a.e, need.max(1.0))
                .into_iter()
                .map(|(slot, v)| (a.slots.place(slot), a.show(v)))
                .collect()
        }
        _ => cats
            .iter()
            .enumerate()
            .map(|(i, t)| (a.slots.point(i), t.clone()))
            .collect(),
    };
    let marks = a.e.val("majorTickMark").unwrap_or("cross");
    if let Some(l) = line.as_ref().filter(|_| marks != "none") {
        let n = a.slots.n.max(1);
        let at: Vec<f64> = if a.scale.is_some() {
            ticks.iter().map(|t| t.0).collect()
        } else {
            let step = a.e.val_num("tickMarkSkip").unwrap_or(1.0).max(1.0) as usize;
            let ends = (0..=n).step_by(step);
            if n / step <= 60 {
                ends.map(|i| i as f64 / n as f64).collect()
            } else {
                Vec::new()
            }
        };
        let small = a.e.val("minorTickMark").unwrap_or("none");
        let fine: Vec<f64> = match &a.scale {
            Some(s) if small != "none" => s
                .between(a.e.val_num("minorUnit"))
                .iter()
                .map(|t| s.at(*t))
                .collect(),
            _ => Vec::new(),
        };
        for (at, marks, long) in [(at, marks, 3.0), (fine, small, 2.0)] {
            let side = long * if edge > 0.5 { -1.0 } else { 1.0 };
            let (a, b) = match marks {
                "in" => (0.0, -side),
                "cross" => (-side, side),
                _ => (0.0, side),
            };
            for t in at {
                if upright {
                    let y = inner.y + inner.h * (1.0 - t);
                    c.line((from.0 - a, y), (from.0 - b, y), l);
                } else {
                    let x = inner.x + inner.w * t;
                    c.line((x, from.1 + a), (x, from.1 + b), l);
                }
            }
        }
    }
    let mut taken = 0.0;
    let skip =
        a.e.val_num("tickLblSkip")
            .filter(|_| a.scale.is_none() && a.dates.is_none())
            .map(|s| s.max(1.0) as usize);
    if place != "none" {
        if upright {
            let x = inner.x + inner.w * k + if far { 5.0 } else { -5.0 };
            // 太密就隔几个写一个。
            let every = ((ty.size * 1.1) / (inner.h / ticks.len().max(1) as f64))
                .ceil()
                .max(1.0) as usize;
            let every = if a.scale.is_some() || a.dates.is_some() {
                1
            } else {
                skip.unwrap_or(every)
            };
            for (t, s) in ticks.iter().step_by(every) {
                taken = width(s, ty.size).max(taken);
                c.text(
                    x,
                    inner.y + inner.h * (1.0 - t) + ty.size * 0.35,
                    if far { "start" } else { "end" },
                    ty,
                    s,
                );
            }
        } else {
            let y = inner.y + inner.h * (1.0 - k);
            let per = inner.w / ticks.len().max(1) as f64;
            let widest = ticks
                .iter()
                .map(|t| width(&t.1, ty.size))
                .fold(0.0, f64::max);
            let turn = if upright_text {
                Some(-90.0)
            } else {
                ty.turn.filter(|t| t.abs() > 1.0)
            };
            let crowded = widest > per * skip.unwrap_or(1) as f64 * 2.2 && ticks.len() <= 60;
            let slanted = ticks.len() > 1
                && (turn.is_some() || (crowded && a.dates.is_none() && a.scale.is_none()));
            let y = if far { y - 6.0 } else { y + ty.size + 4.0 };
            if slanted {
                let deg = turn.unwrap_or(-45.0);
                let (dx, dy, anchor) = match (far, deg < 0.0) {
                    (false, true) => (0.0, -ty.size * 0.3, "end"),
                    (false, false) => (0.0, -ty.size * 0.3, "start"),
                    (true, true) => (0.0, 0.0, "start"),
                    (true, false) => (0.0, 0.0, "end"),
                };
                for (t, s) in ticks.iter().step_by(skip.unwrap_or(1)) {
                    let x = inner.x + inner.w * t;
                    let _ = write!(
                        c.out,
                        r#"<g transform="translate({} {}) rotate({})">"#,
                        r2(x + dx),
                        r2(y + dy),
                        r2(deg)
                    );
                    c.text(0.0, ty.size * 0.35, anchor, ty, s);
                    c.out.push_str("</g>");
                }
                taken = widest * if upright_text { 1.0 } else { 0.75 };
            } else {
                // 一格写不下就折行，还写不下就隔着写。
                let every = skip.unwrap_or(if widest > per * 2.2 {
                    ((widest + 4.0) / per).ceil().max(1.0) as usize
                } else {
                    1
                });
                for (t, s) in ticks.iter().step_by(every) {
                    let v = wrap(s, per * every as f64 - 2.0, ty.size);
                    let up = if far { v.len() as f64 - 1.0 } else { 0.0 };
                    for (i, l) in v.iter().enumerate() {
                        c.text(
                            inner.x + inner.w * t,
                            y + (i as f64 - up) * ty.size * 1.15,
                            "middle",
                            ty,
                            l,
                        );
                    }
                }
                taken = ty.size * 1.2;
            }
            // 外面几层：每段一个名字，居中，段与段之间画一道。
            let n = cats.len().max(1);
            for (i, l) in a.outer.iter().enumerate() {
                let top = y + taken - ty.size * 0.9 + i as f64 * ty.size * 1.45;
                for (k, (from, name)) in l.iter().enumerate() {
                    let to = l.get(k + 1).map_or(n, |e| e.0);
                    let (x0, x1) = (
                        inner.x + inner.w * *from as f64 / n as f64,
                        inner.x + inner.w * to as f64 / n as f64,
                    );
                    if let Some(line) = &line {
                        for x in [x0, x1] {
                            c.line((x, y - ty.size), (x, top + ty.size * 1.3), line);
                        }
                    }
                    // 放不下的缩小，不截断：截短的日期会看成另一个日期。
                    let size = ty.size * ((x1 - x0 - 1.0) / width(name, ty.size)).clamp(0.4, 1.0);
                    let ty = Type { size, ..ty.clone() };
                    c.text((x0 + x1) / 2.0, top + ty.size * 1.05, "middle", &ty, name);
                }
            }
            taken += a.outer.len() as f64 * ty.size * 1.45;
        }
    }
    // 单位写在轴的顶上，挨着数字。
    if !a.unit.1.is_empty() {
        let own = a.e.down("dispUnits/dispUnitsLbl").cloned();
        let holder = own
            .as_ref()
            .and_then(|l| l.kid("txPr").or_else(|| l.down("tx/rich")));
        let ut = c.font(holder, 10.0, false);
        let long = width(&a.unit.1, ut.size);
        if upright {
            let turned = ut.turn.is_none_or(|t| t.abs() > 45.0);
            let x = inner.x + inner.w * k + (taken + 6.0 + ut.size) * if far { 1.0 } else { -1.0 };
            let y = inner.y + long / 2.0 + 2.0;
            let _ = write!(
                c.out,
                r#"<g transform="translate({} {}) rotate({})">"#,
                r2(x),
                r2(y),
                if turned { -90 } else { 0 }
            );
            c.text(0.0, ut.size * 0.35, "middle", &ut, &a.unit.1);
            c.out.push_str("</g>");
        } else {
            let y = inner.y + inner.h + taken + ut.size + 5.0;
            c.text(inner.x + inner.w, y, "end", &ut, &a.unit.1);
        }
        taken += ut.size * 1.4;
    }
    let Some(title) = a.e.kid("title") else {
        return;
    };
    let text = title
        .kid("tx")
        .map(rich)
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| t!("坐标轴标题").into());
    let tt = c.font(title.down("tx/rich").or(title.kid("txPr")), 10.0, true);
    let rows = text.split('\n').count() as f64;
    let wide = text
        .split('\n')
        .map(|l| width(l, tt.size))
        .fold(0.0, f64::max);
    // 自己拖过位置的，写的是左上角在哪里。
    let placed = dragged(Some(title), c.size.0, c.size.1);
    if upright {
        let level = tt.turn == Some(0.0);
        // 几行字的正中。
        let half = if level {
            wide / 2.0
        } else {
            rows * tt.size * 0.6
        };
        let x = if far {
            inner.x + inner.w + taken + 10.0 + half
        } else {
            inner.x - taken - 10.0 - half
        };
        let y = inner.y + inner.h / 2.0;
        let (x, y) = match placed {
            None => (x, y),
            Some(Err(by)) => (x + by.0, y + by.1),
            Some(Ok(p)) => {
                let tall = if level { rows * tt.size * 1.2 } else { wide };
                (p.0 + half + 2.0, p.1 + tall / 2.0 + 2.0)
            }
        };
        let stacked = title
            .down("tx/rich/bodyPr")
            .and_then(|b| b.at("vert"))
            .is_some_and(|v| v.contains("ea") || v.contains("wordArt"));
        if stacked {
            let n = text.chars().count() as f64;
            for (i, ch) in text.chars().enumerate() {
                let y = y + (i as f64 - (n - 1.0) / 2.0) * tt.size * 1.15 + tt.size * 0.35;
                c.text(x, y, "middle", &tt, &ch.to_string());
            }
        } else {
            let turn = tt.turn.unwrap_or(-90.0);
            let _ = write!(
                c.out,
                r#"<g transform="translate({} {}) rotate({})">"#,
                r2(x),
                r2(y),
                r2(turn)
            );
            c.lines(0.0, 0.0, "middle", &tt, &text);
            c.out.push_str("</g>");
        }
    } else {
        let half = rows * tt.size * 0.6;
        let y = if far {
            inner.y - taken - 8.0 - half
        } else {
            inner.y + inner.h + taken + tt.size * 0.05 + 9.0 + half
        };
        let x = inner.x + inner.w / 2.0;
        let (x, y) = match placed {
            None => (x, y),
            Some(Err(by)) => (x + by.0, y + by.1),
            Some(Ok(p)) => (p.0 + wide / 2.0 + 2.0, p.1 + half + 2.0),
        };
        c.lines(x, y, "middle", &tt, &text);
    }
}

fn wrap(s: &str, room: f64, size: f64) -> Vec<String> {
    let mut v = vec![String::new()];
    if width(s, size) <= room {
        return vec![s.to_owned()];
    }
    for piece in s.split_inclusive(' ') {
        let units: Vec<String> = if piece.chars().any(|c| draw::eastern(c) == Some(true)) {
            piece.chars().map(String::from).collect()
        } else {
            vec![piece.to_owned()]
        };
        for u in units {
            let last = v.last().map_or("", String::as_str);
            if !last.is_empty() && width(last, size) + width(u.trim_end(), size) > room {
                v.push(String::new());
            }
            if let Some(l) = v.last_mut() {
                l.push_str(&u);
            }
        }
    }
    v.truncate(4);
    v
}

fn sums(p: &Plot, i: usize) -> (f64, f64) {
    let v = p
        .series
        .iter()
        .filter_map(|s| s.values.get(i).copied().flatten());
    v.fold(
        (0.0, 0.0),
        |(u, d), v| if v >= 0.0 { (u + v, d) } else { (u, d + v) },
    )
}

type Labels = Vec<(f64, f64, &'static str, Type, String)>;

fn bars(c: &mut Canvas<'_, '_>, p: &Plot, g: &Ground<'_>, flat: bool, labels: &mut Labels) {
    let (a, s) = (g.a, g.s);
    let n = g.slots.n.max(1);
    let backwards = g.slots.backwards;
    let count = p.series.iter().map(|s| s.values.len()).max().unwrap_or(0);
    let m = p.series.len().max(1) as f64;
    let gap = p.e.val_num("gapWidth").unwrap_or(150.0) / 100.0;
    let overlap =
        p.e.val_num("overlap")
            .unwrap_or(if p.stack > 0 { 100.0 } else { 0.0 })
            / 100.0;
    let slot = if flat { a.h } else { a.w } / n as f64;
    // 一组里几根条并排，重叠的部分只算一次。
    let units = if p.stack > 0 {
        1.0
    } else {
        m - (m - 1.0) * overlap
    };
    let thick = slot / (units + gap);
    let zero = s.at(g.base);
    // 第几个系列的第几根条，从格子的边上数起多远。
    let offset = |k: usize, i: usize| {
        let off = if p.stack > 0 {
            0.0
        } else {
            k as f64 * thick * (1.0 - overlap)
        };
        let i = g.slots.slot(i);
        if backwards {
            slot - gap * thick / 2.0 - thick - off + (n as f64 - 1.0 - i) * slot
        } else {
            gap * thick / 2.0 + off + i * slot
        }
    };
    // 每个系列每根条的外端，误差线和系列线要用。
    let mut tops = vec![vec![None; count]; p.series.len()];
    #[allow(
        clippy::needless_range_loop,
        reason = "先按类别再按系列，两层都要用到序号"
    )]
    for i in 0..count {
        let (up, down) = sums(p, i);
        let total = (up - down).max(1e-300);
        let (mut pos, mut neg) = (0.0, 0.0);
        for (k, ser) in p.series.iter().enumerate() {
            let Some(v) = ser.values.get(i).copied().flatten() else {
                continue;
            };
            let (from, to) = if p.stack > 0 {
                let v = if p.stack == 2 { v / total } else { v };
                let b = if v >= 0.0 { &mut pos } else { &mut neg };
                let f = *b;
                *b += v;
                tops[k][i] = Some(*b);
                (if f == 0.0 { zero } else { s.at(f) }, s.at(*b))
            } else if let Some(f) = ser.from.get(i).copied().flatten() {
                tops[k][i] = Some(f + v);
                (s.at(f), s.at(f + v))
            } else {
                tops[k][i] = Some(v);
                (zero, s.at(v))
            };
            let off = offset(k, i);
            let r = if flat {
                let (x0, x1) = (a.x + a.w * from.min(to), a.x + a.w * from.max(to));
                Area {
                    x: x0,
                    y: a.y + a.h - off - thick,
                    w: x1 - x0,
                    h: thick,
                }
            } else {
                let (y0, y1) = (
                    a.y + a.h * (1.0 - from.max(to)),
                    a.y + a.h * (1.0 - from.min(to)),
                );
                Area {
                    x: a.x + off,
                    y: y0,
                    w: thick,
                    h: y1 - y0,
                }
            };
            let mut fill = c.fill(ser, Some(i), c.vary);
            let mut edge = None;
            if v < 0.0
                && ser.e.on("invertIfNegative") == Some(true)
                && matches!(fill, Fill::Solid(_))
            {
                // 负的反过来：另写了颜色的用那个，没写的是白底黑边。
                let own = ser
                    .e
                    .kid("extLst")
                    .and_then(|x| x.find("invertSolidFillFmt")?.kid("spPr"))
                    .and_then(|p| c.look.fill(p, c.kit));
                edge = own.is_none().then(|| Line::plain(Color::BLACK, 0.75));
                fill = own.unwrap_or(Fill::Solid(Color::WHITE));
            }
            let props = ser
                .e
                .all("dPt")
                .find(|d| d.val_num("idx") == Some(i as f64))
                .and_then(|d| d.kid("spPr"))
                .or_else(|| ser.e.kid("spPr"))
                .cloned();
            let rim = || Some(Line::plain(Color::WHITE, 0.25));
            let rim = p.e.kid("rim").and_then(|_| rim());
            let line = c.stroke(props.as_ref(), rim).or(edge);
            c.rect(r, &fill, line.as_ref());
            if !tops[k][i].is_some_and(|v| s.holds(v)) {
                continue;
            }
            if let Some((t, ty, at)) = c.point_label(&p.e, ser, i, None) {
                let at = if at.is_empty() {
                    if p.stack > 0 { "ctr" } else { "outEnd" }
                } else {
                    at.as_str()
                };
                let up = v >= 0.0;
                // 字块的一半高，连同离柱子的空。
                let half = ty.size * (0.2 + 0.6 * t.split('\n').count() as f64);
                let q: (f64, f64, &'static str) = match (flat, at) {
                    (_, "ctr") => (r.x + r.w / 2.0, r.y + r.h / 2.0, "middle"),
                    (false, "inEnd") => (
                        r.x + r.w / 2.0,
                        if up { r.y + half } else { r.y + r.h - half },
                        "middle",
                    ),
                    (false, "inBase") => (
                        r.x + r.w / 2.0,
                        if up { r.y + r.h - half } else { r.y + half },
                        "middle",
                    ),
                    (false, _) => (
                        r.x + r.w / 2.0,
                        if up { r.y - half } else { r.y + r.h + half },
                        "middle",
                    ),
                    (true, "inEnd") => (
                        if up { r.x + r.w - 3.0 } else { r.x + 3.0 },
                        r.y + r.h / 2.0,
                        if up { "end" } else { "start" },
                    ),
                    (true, "inBase") => (
                        if up { r.x + 3.0 } else { r.x + r.w - 3.0 },
                        r.y + r.h / 2.0,
                        if up { "start" } else { "end" },
                    ),
                    (true, _) => (
                        if up { r.x + r.w + 3.0 } else { r.x - 3.0 },
                        r.y + r.h / 2.0,
                        if up { "start" } else { "end" },
                    ),
                };
                labels.push((q.0, q.1, q.2, ty, t));
            }
        }
    }
    // 从格子的位置和值到图上的点。
    let spot = |along: f64, v: f64| {
        if flat {
            (a.x + a.w * s.at(v), a.y + a.h - along)
        } else {
            (a.x + along, g.y(v))
        }
    };
    if p.stack > 0
        && let Some(e) = p.e.kid("serLines")
        && let Some(l) = c.stroke(e.kid("spPr"), Some(Line::plain(Color::BLACK, 0.75)))
    {
        for (k, tops) in tops.iter().enumerate() {
            for i in 1..count {
                if let (Some(a), Some(b)) = (tops[i - 1], tops[i]) {
                    let (from, to) = (offset(k, i - 1), offset(k, i));
                    let (from, to) = if from < to {
                        (from + thick, to)
                    } else {
                        (from, to + thick)
                    };
                    c.line(spot(from, a), spot(to, b), &l);
                }
            }
        }
    }
    // 瀑布图：一根的顶连到下一根的底。
    if let Some(l) =
        p.e.kid("connect")
            .and_then(|e| c.stroke(e.kid("spPr"), None))
    {
        for i in 1..count {
            if let Some(v) = tops.first().and_then(|t| t[i - 1]) {
                let (from, to) = (offset(0, i - 1) + thick, offset(0, i));
                c.line(spot(from, v), spot(to, v), &l);
            }
        }
    }
    for (k, ser) in p.series.iter().enumerate() {
        fit::bars(c, ser, false, &ser.values, &tops[k], &|i, v| {
            spot(offset(k, i) + thick / 2.0, v)
        });
        if p.stack == 0 {
            let pts = trend_points(ser, false, g.dates);
            let middle = offset(k, 0) - if backwards { (n - 1) as f64 } else { 0.0 } * slot;
            let middle = middle + thick / 2.0;
            fit::trends(
                c,
                ser,
                &pts,
                &|x, v| {
                    let i = g.slot(x);
                    let i = if backwards { (n - 1) as f64 - i } else { i };
                    let along = middle + i * slot;
                    if flat {
                        (a.x + a.w * s.far(v), a.y + a.h - along)
                    } else {
                        (a.x + along, g.far(v))
                    }
                },
                a,
                labels,
            );
        }
    }
}

/// 折线；`smooth` 时用三次曲线穿过各点。
fn path(v: &[(f64, f64)], smooth: bool) -> String {
    let mut d = String::new();
    for (i, q) in v.iter().enumerate() {
        if i == 0 {
            let _ = write!(d, "M{} {}", r2(q.0), r2(q.1));
        } else if smooth {
            let g = |k: isize| v[(i as isize + k).clamp(0, v.len() as isize - 1) as usize];
            let (a, b, e, f) = (g(-2), g(-1), g(0), g(1));
            let _ = write!(
                d,
                "C{} {} {} {} {} {}",
                r2(b.0 + (e.0 - a.0) / 6.0),
                r2(b.1 + (e.1 - a.1) / 6.0),
                r2(e.0 - (f.0 - b.0) / 6.0),
                r2(e.1 - (f.1 - b.1) / 6.0),
                r2(e.0),
                r2(e.1)
            );
        } else {
            let _ = write!(d, "L{} {}", r2(q.0), r2(q.1));
        }
    }
    d
}

/// 空着的点把线断开。
fn runs(v: impl Iterator<Item = Option<(f64, f64)>>) -> Vec<Vec<(f64, f64)>> {
    let mut out = vec![Vec::new()];
    for p in v {
        match p {
            Some(p) => out.last_mut().expect("至少有一段").push(p),
            None => out.push(Vec::new()),
        }
    }
    out.retain(|r| !r.is_empty());
    out
}

fn lines(c: &mut Canvas<'_, '_>, p: &Plot, g: &Ground<'_>, labels: &mut Labels) {
    let n = p.series.iter().map(|s| s.values.len()).max().unwrap_or(0);
    let mut base = vec![0.0; n];
    let totals: Vec<f64> = (0..n)
        .map(|i| {
            let (u, d) = sums(p, i);
            (u - d).max(1e-300)
        })
        .collect();
    let marked = p.e.on("marker").unwrap_or(false);
    // 空着的点：断开、当成零、连过去。
    let blank = c.blank;
    let tops: Vec<Vec<Option<f64>>> = p
        .series
        .iter()
        .map(|ser| {
            (0..n)
                .map(|i| {
                    let v = ser.values.get(i).copied().flatten();
                    let v = v.or((blank == Blank::Zero || p.stack > 0).then_some(0.0))?;
                    Some(match p.stack {
                        0 => v,
                        1 => {
                            base[i] += v;
                            base[i]
                        }
                        _ => {
                            base[i] += v / totals[i];
                            base[i]
                        }
                    })
                })
                .collect()
        })
        .collect();
    let ends = |i: usize| {
        let v = tops.iter().filter_map(|t| t[i]);
        v.fold(None, |s: Option<(f64, f64)>, v| {
            Some(s.map_or((v, v), |(l, h)| (l.min(v), h.max(v))))
        })
    };
    let black = Line::plain(Color::BLACK, 0.75);
    if let Some(e) = p.e.kid("dropLines")
        && let Some(l) = c.stroke(e.kid("spPr"), Some(black.clone()))
    {
        for i in 0..n {
            if let Some((_, hi)) = ends(i) {
                c.line((g.x(i), g.y(hi)), (g.x(i), g.y(g.base)), &l);
            }
        }
    }
    let mut spots = Vec::new();
    for (ser, tops) in p.series.iter().zip(&tops) {
        let pts: Vec<Option<(f64, f64)>> = tops
            .iter()
            .enumerate()
            .map(|(i, v)| Some((g.x(i), g.far((*v)?))))
            .collect();
        // 日期轴上的点按日子连，不按写的先后。
        let mut chain = pts.clone();
        if g.dates.is_some() {
            chain.sort_by(|a, b| match (a, b) {
                (Some(a), Some(b)) => a.0.total_cmp(&b.0),
                _ => std::cmp::Ordering::Equal,
            });
        }
        let line = series_line(c, ser, p);
        let color = line
            .as_ref()
            .map_or_else(|| c.accent(ser.index), |l| l.color);
        if let Some(l) = &line {
            let gaps = chain.iter().filter(|p| blank != Blank::Span || p.is_some());
            let from = c.out.len();
            let mut over = false;
            for r in runs(gaps.copied()) {
                over |= outside(&r, g.a);
                let _ = write!(
                    c.out,
                    r#"<path d="{}" fill="none"{}/>"#,
                    path(&r, ser.e.on("smooth") == Some(true)),
                    l.attrs()
                );
            }
            if over {
                c.cut(from, g.a);
            }
        }
        let pts: Vec<Option<(f64, f64)>> = pts
            .into_iter()
            .enumerate()
            .map(|(i, q)| q.filter(|_| tops[i].is_some_and(|v| g.holds(i, v))))
            .collect();
        spots.push((ser, pts, color));
    }
    if let Some(e) = p.e.kid("hiLowLines")
        && let Some(l) = c.stroke(e.kid("spPr"), Some(black.clone()))
    {
        for i in 0..n {
            if let Some((lo, hi)) = ends(i) {
                c.line((g.x(i), g.y(lo)), (g.x(i), g.y(hi)), &l);
            }
        }
    }
    if let (Some(e), [first, .., last]) = (p.e.kid("upDownBars"), &tops[..]) {
        let gap = e.val_num("gapWidth").unwrap_or(150.0) / 100.0;
        let wide = g.a.w / g.slots.n.max(1) as f64 / (1.0 + gap);
        for i in 0..n {
            let (Some(a), Some(b)) = (first[i], last[i]) else {
                continue;
            };
            let (name, plain) = if b >= a {
                ("upBars", Color::WHITE)
            } else {
                ("downBars", Color::hex("404040").unwrap_or(Color::BLACK))
            };
            let props = e.kid(name).and_then(|e| e.kid("spPr")).cloned();
            let fill = props.as_ref().and_then(|p| c.look.fill(p, c.kit));
            let line = c.stroke(props.as_ref(), Some(black.clone()));
            let r = Area {
                x: g.x(i) - wide / 2.0,
                y: g.y(a.max(b)),
                w: wide,
                h: (g.y(a.min(b)) - g.y(a.max(b))).max(0.5),
            };
            c.rect(r, &fill.unwrap_or(Fill::Solid(plain)), line.as_ref());
        }
    }
    for ((ser, pts, color), tops) in spots.into_iter().zip(&tops) {
        fit::bars(c, ser, false, &ser.values, tops, &|i, v| (g.x(i), g.y(v)));
        for (i, q) in pts.iter().enumerate() {
            let Some(q) = q else { continue };
            c.marker(
                ser,
                i,
                q.0,
                q.1,
                marked && ser.e.kid("marker").is_none(),
                color,
            );
            if let Some((t, ty, at)) = c.point_label(&p.e, ser, i, None) {
                labels.push(beside(*q, &at, "r", ty, t));
            }
        }
        if p.stack == 0 {
            let v = trend_points(ser, false, g.dates);
            let at = |x, v| (g.a.x + g.a.w * g.slots.place(g.slot(x)), g.far(v));
            fit::trends(c, ser, &v, &at, g.a, labels);
        }
    }
}

fn beside(
    q: (f64, f64),
    at: &str,
    default: &str,
    ty: Type,
    t: String,
) -> (f64, f64, &'static str, Type, String) {
    let half = ty.size * (0.4 + 0.6 * t.split('\n').count() as f64);
    match if at.is_empty() { default } else { at } {
        "t" => (q.0, q.1 - half, "middle", ty, t),
        "b" => (q.0, q.1 + half, "middle", ty, t),
        "l" => (q.0 - 6.0, q.1, "end", ty, t),
        "ctr" => (q.0, q.1, "middle", ty, t),
        _ => (q.0 + 6.0, q.1, "start", ty, t),
    }
}

fn areas(c: &mut Canvas<'_, '_>, p: &Plot, g: &Ground<'_>) {
    let (a, s) = (g.a, g.s);
    let n = p.series.iter().map(|s| s.values.len()).max().unwrap_or(0);
    let mut base = vec![0.0; n];
    let totals: Vec<f64> = (0..n)
        .map(|i| {
            let (u, d) = sums(p, i);
            (u - d).max(1e-300)
        })
        .collect();
    let (x, y) = (|i: usize| g.x(i), |v: f64| g.far(v));
    let mut shapes = Vec::new();
    for ser in &p.series {
        let low: Vec<f64> = if p.stack > 0 {
            base.clone()
        } else {
            vec![g.base.clamp(s.lo, s.hi); n]
        };
        let high: Vec<f64> = (0..n)
            .map(|i| {
                let v = ser.values.get(i).copied().flatten().unwrap_or(0.0);
                match p.stack {
                    0 => v,
                    1 => {
                        base[i] += v;
                        base[i]
                    }
                    _ => {
                        base[i] += v / totals[i];
                        base[i]
                    }
                }
            })
            .collect();
        let mut pts: Vec<(f64, f64)> = (0..n).map(|i| (x(i), y(high[i]))).collect();
        pts.extend((0..n).rev().map(|i| (x(i), y(low[i]))));
        shapes.push((path(&pts, false) + "Z", ser, outside(&pts, a)));
    }
    if c.loose && p.stack == 0 {
        shapes.reverse();
    }
    for (d, ser, over) in shapes {
        let from = c.out.len();
        let fill = match c.fill(ser, None, false) {
            Fill::Gradient { stops, .. } => Fill::Solid(stops[0].1),
            f => f,
        };
        let e = ser.e.kid("spPr").cloned();
        let line = c.stroke(e.as_ref(), None);
        c.shape(&d, &fill, line.as_ref(), a);
        if over {
            c.cut(from, a);
        }
    }
    let y = |v: f64| g.y(v);
    if let Some(e) = p.e.kid("dropLines")
        && let Some(l) = c.stroke(e.kid("spPr"), Some(Line::plain(Color::BLACK, 0.75)))
    {
        for i in 0..n {
            let v = p.series.iter().filter_map(|s| s.values.get(i).copied()?);
            let top = match p.stack {
                0 => v.fold(g.base, f64::max),
                1 => v.sum(),
                _ => 1.0,
            };
            c.line((x(i), y(top)), (x(i), y(g.base)), &l);
        }
    }
}

fn dots(
    c: &mut Canvas<'_, '_>,
    p: &Plot,
    a: Area,
    sx: &Scale,
    sy: &Scale,
    bubble: bool,
    labels: &mut Labels,
) {
    let biggest = p
        .series
        .iter()
        .flat_map(|s| s.sizes.iter().flatten().copied())
        .fold(0.0, f64::max)
        .max(1e-300);
    let k = p.e.val_num("bubbleScale").unwrap_or(100.0) / 100.0;
    for ser in &p.series {
        let pts: Vec<Option<(f64, f64)>> = (0..ser.values.len())
            .map(|i| {
                let x = if ser.xs.is_empty() {
                    i as f64 + 1.0
                } else {
                    ser.xs.get(i).copied().flatten()?
                };
                Some((
                    a.x + a.w * sx.far(x),
                    a.y + a.h * (1.0 - sy.far(ser.values[i]?)),
                ))
            })
            .collect();
        let line = if bubble { None } else { series_line(c, ser, p) };
        let line = line.filter(|_| p.e.val("scatterStyle") != Some("marker"));
        let color = c.accent(ser.index);
        let color = line.as_ref().map_or(color, |l| l.color);
        if let Some(l) = &line {
            let smooth = ser.e.on("smooth").unwrap_or(
                p.e.val("scatterStyle")
                    .is_some_and(|s| s.starts_with("smooth")),
            );
            let from = c.out.len();
            let mut over = false;
            for r in runs(pts.iter().copied()) {
                over |= outside(&r, a);
                let _ = write!(
                    c.out,
                    r#"<path d="{}" fill="none"{}/>"#,
                    path(&r, smooth),
                    l.attrs()
                );
            }
            if over {
                c.cut(from, a);
            }
        }
        for (i, q) in pts.iter().enumerate() {
            let Some(q) = q.filter(|q| !outside(&[*q], a)) else {
                continue;
            };
            if bubble {
                let size = ser
                    .sizes
                    .get(i)
                    .copied()
                    .flatten()
                    .unwrap_or(biggest)
                    .max(0.0);
                let r = (size / biggest).sqrt() * a.w.min(a.h) * 0.125 * k;
                let fill = match c.fill(ser, Some(i), c.vary) {
                    Fill::Solid(f) => Fill::Solid(f),
                    Fill::Gradient { stops, .. } => Fill::Solid(stops[0].1),
                    f => f,
                };
                let e = ser.e.kid("spPr").cloned();
                let line = c.stroke(e.as_ref(), None);
                let d = format!(
                    "M{0} {1}A{r} {r} 0 1 1 {2} {1}A{r} {r} 0 1 1 {0} {1}Z",
                    r2(q.0 - r),
                    r2(q.1),
                    r2(q.0 + r)
                );
                c.shape(&d, &fill, line.as_ref(), a);
            } else {
                c.marker(ser, i, q.0, q.1, ser.e.kid("marker").is_none(), color);
            }
            if let Some((t, ty, at)) = c.point_label(&p.e, ser, i, None) {
                labels.push(beside(q, &at, "r", ty, t));
            }
        }
        if !bubble || ser.e.kid("trendline").is_some() || ser.e.kid("errBars").is_some() {
            let xs: Vec<Option<f64>> = (0..ser.values.len())
                .map(|i| {
                    if ser.xs.is_empty() {
                        Some(i as f64 + 1.0)
                    } else {
                        ser.xs.get(i).copied().flatten()
                    }
                })
                .collect();
            let to = |x: f64, y: f64| (a.x + a.w * sx.at(x), a.y + a.h * (1.0 - sy.at(y)));
            let (x, y) = (
                |i: usize| xs.get(i).copied().flatten().unwrap_or(sx.lo),
                |i: usize| ser.values.get(i).copied().flatten().unwrap_or(sy.lo),
            );
            fit::bars(c, ser, false, &ser.values, &ser.values, &|i, v| to(x(i), v));
            fit::bars(c, ser, true, &xs, &xs, &|i, v| to(v, y(i)));
            let to = |x: f64, y: f64| (a.x + a.w * sx.far(x), a.y + a.h * (1.0 - sy.far(y)));
            fit::trends(c, ser, &trend_points(ser, true, None), &to, a, labels);
        }
    }
}

/// 股价图：最高最低连线，开盘收盘方块。
fn stock(c: &mut Canvas<'_, '_>, p: &Plot, g: &Ground<'_>) {
    let n = p.series.iter().map(|s| s.values.len()).max().unwrap_or(0);
    let y = |v: f64| g.y(v);
    let black = Line::plain(Color::BLACK, 0.75);
    let open_close = p.series.len() >= 4;
    for i in 0..n {
        let v: Vec<f64> = p
            .series
            .iter()
            .filter_map(|s| s.values.get(i).copied().flatten())
            .collect();
        let x = g.x(i);
        let (Some(lo), Some(hi)) = (
            v.iter().copied().reduce(f64::min),
            v.iter().copied().reduce(f64::max),
        ) else {
            continue;
        };
        c.line((x, y(lo)), (x, y(hi)), &black);
        if open_close && v.len() >= 4 {
            let (o, e) = (v[0], v[3]);
            let w = (g.a.w / g.slots.n.max(1) as f64 * 0.6).min(14.0);
            let fill = Fill::Solid(if e >= o {
                Color::WHITE
            } else {
                Color::hex("404040").unwrap_or(Color::BLACK)
            });
            let r = Area {
                x: x - w / 2.0,
                y: y(o.max(e)),
                w,
                h: (y(o.min(e)) - y(o.max(e))).max(0.5),
            };
            c.rect(r, &fill, Some(&black));
        } else if let Some(e) = v.last() {
            c.line((x, y(*e)), (x + 4.0, y(*e)), &black);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales_are_round() {
        let s = scale(None, 3.0, 97.0, Room::Up(100.0, 9.0), true);
        assert_eq!((s.lo, s.hi, s.step), (0.0, 120.0, 20.0));
        // 量过 Excel：九号字，同样的数据，轴越长刻度越密。
        for (len, step, top) in [
            (20.0, 50.0, 50.0),
            (40.0, 20.0, 40.0),
            (60.0, 10.0, 40.0),
            (91.0, 5.0, 35.0),
        ] {
            let s = scale(None, 9.0, 30.0, Room::Up(len, 9.0), true);
            assert_eq!((s.step, s.hi), (step, top), "{len}");
        }
        for (len, step) in [(41.0, 50.0), (56.0, 20.0), (121.0, 10.0), (226.0, 5.0)] {
            assert_eq!(
                scale(None, 9.0, 30.0, Room::Along(len, 9.0), true).step,
                step,
                "{len}"
            );
        }
        let s = scale(None, 98.0, 101.0, Room::Up(200.0, 10.0), false);
        assert!(s.lo > 90.0 && s.hi < 105.0 && s.ticks().len() > 3);
    }

    /// 次刻度：默认一格分五份，不和主刻度重合；对数轴是 2 到 9 倍。
    #[test]
    fn small_ticks_fall_between() {
        let s = Scale {
            lo: 0.0,
            hi: 20.0,
            step: 10.0,
            log: None,
            reversed: false,
        };
        assert_eq!(
            s.between(None),
            [2.0, 4.0, 6.0, 8.0, 12.0, 14.0, 16.0, 18.0]
        );
        assert_eq!(s.between(Some(5.0)), [5.0, 15.0]);
        let s = Scale {
            lo: 1.0,
            hi: 100.0,
            step: 1.0,
            log: Some(10.0),
            reversed: false,
        };
        assert_eq!(
            s.between(None)[..9],
            [2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 20.0]
        );
        assert_eq!(s.between(None).len(), 16);
    }
}
