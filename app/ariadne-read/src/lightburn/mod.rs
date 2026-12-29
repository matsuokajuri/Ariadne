//! LightBurn 的激光雕刻、切割文件（`.lbrn`、`.lbrn2`）：换成 SVG。
//!
//! 里面是 XML：每一层怎么加工，每个形状在哪一层。切割的层画线，雕刻的层填色，颜色照 LightBurn
//! 的调色板。

mod path;

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use specular_core::Source;
use specular_decode::{Format, Result, Session};

use crate::facts::{Facts, trim};
use crate::office::xml::{El, escape, number, parse};
use path::{Outline, Place, by, times};

/// 每一层什么颜色；最后两层是不加工的辅助线。
const COLOURS: [&str; 32] = [
    "#000000", "#0000FF", "#FF0000", "#00E000", "#D0D000", "#FF8000", "#00E0E0", "#FF00FF",
    "#B4B4B4", "#0000A0", "#A00000", "#00A000", "#A0A000", "#C08000", "#00A0FF", "#A000A0",
    "#808080", "#7D87B9", "#BB7784", "#4A6FE3", "#D33F6A", "#8CD78C", "#F0B98D", "#F6C4E1",
    "#FA9ED4", "#500A78", "#B45A00", "#004754", "#86FA88", "#FFDB66", "#F36926", "#0C96D9",
];
/// 组里套组，最多套多深。
const DEEPEST: usize = 60;

pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let text = crate::mail::plain_text(source.bytes());
    let root = parse(&text[text.find('<')?..]).filter(|r| r.is("LightBurnProject"));
    // 是 LightBurn 的，但断在半路。
    let Some(root) = root else {
        return text
            .contains("<LightBurnProject")
            .then(|| Err(crate::broken()));
    };
    let (svg, facts, told) = draw(&root);
    if svg.is_empty() {
        return Some(Err(crate::told(t!("文件不包含任何图形"))));
    }
    let name = source.path().with_extension("svg");
    let made = Arc::new(Source::from_vec(name, svg.into_bytes()));
    crate::facts::put(&made, facts);
    if !told.is_empty() {
        crate::remarks::put(&made, told);
    }
    Some(crate::registry().open_as(made, Format::Svg))
}

/// 一层怎么加工。
#[derive(Default)]
struct Layer {
    name: String,
    cut: bool,
    fill: bool,
    words: String,
}

struct Drawing<'a> {
    layers: BTreeMap<usize, Layer>,
    /// 顶点、线段的表，别的形状可以照着用。
    verts: HashMap<&'a str, &'a El>,
    prims: HashMap<&'a str, &'a El>,
    /// 每一层填色的部分：重叠的地方按奇偶算，所以合成一条。
    filled: BTreeMap<usize, String>,
    lines: String,
    pictures: String,
    words: String,
    /// 左上右下。
    extent: [f64; 4],
    lost: usize,
}

fn draw(root: &El) -> (String, Facts, Vec<String>) {
    let mut d = Drawing {
        layers: BTreeMap::new(),
        verts: HashMap::new(),
        prims: HashMap::new(),
        filled: BTreeMap::new(),
        lines: String::new(),
        pictures: String::new(),
        words: String::new(),
        extent: [f64::MAX, f64::MAX, f64::MIN, f64::MIN],
        lost: 0,
    };
    let settings = root
        .kids
        .iter()
        .filter(|k| k.name.starts_with("CutSetting"));
    settings.for_each(|c| d.layer(c));
    gather(root, &mut d, 0);
    // 平常 y 向上；原点在上面的机器，画的时候已经向下了。
    let on = |n: &str| root.flag(n) == Some(true);
    let sx = if on("MirrorX") { -1.0 } else { 1.0 };
    let sy = if on("MirrorY") { 1.0 } else { -1.0 };
    let all: Place = [sx, 0.0, 0.0, sy, 0.0, 0.0];
    root.all("Shape").for_each(|s| d.shape(s, all, all, 0));
    let e = d.extent;
    if e[0] > e[2] {
        return (
            String::new(),
            Facts {
                title: String::new(),
                rows: Vec::new(),
            },
            Vec::new(),
        );
    }
    let size = [e[2] - e[0], e[3] - e[1]];
    let edge = size[0].max(size[1]).max(1.0) * 0.02;
    let thick = size[0].max(size[1]).max(1.0) / 600.0;
    let mut o = String::new();
    let (w, h) = (size[0] + 2.0 * edge, size[1] + 2.0 * edge);
    let _ = write!(
        o,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w:.3}mm\" height=\"{h:.3}mm\" viewBox=\"{:.3} {:.3} {w:.3} {h:.3}\"><rect x=\"{:.3}\" y=\"{:.3}\" width=\"{w:.3}\" height=\"{h:.3}\" fill=\"#fff\"/>{}",
        e[0] - edge,
        e[1] - edge,
        e[0] - edge,
        e[1] - edge,
        d.pictures
    );
    for (i, p) in &d.filled {
        let c = COLOURS[i % COLOURS.len()];
        let _ = write!(o, "<path fill=\"{c}\" fill-rule=\"evenodd\" d=\"{p}\"/>");
    }
    let _ = write!(
        o,
        "<g fill=\"none\" stroke-width=\"{thick:.4}\" stroke-linejoin=\"round\" stroke-linecap=\"round\">{}</g>{}</svg>",
        d.lines, d.words
    );
    let mut rows = vec![(
        t!("尺寸").into(),
        format!("{} × {} mm", trim(size[0], 1), trim(size[1], 1)),
    )];
    let layers: Vec<String> = (d.layers.values())
        .map(|l| match l.words.as_str() {
            "" => l.name.clone(),
            w => format!("{} · {w}", l.name),
        })
        .collect();
    if !layers.is_empty() {
        rows.push((t!("图层").into(), layers.join("\n")));
    }
    let mut told = Vec::new();
    if d.lost > 0 {
        told.push(tf!("{n} 个图形未显示", n = d.lost));
    }
    let facts = Facts {
        title: "LightBurn".into(),
        rows,
    };
    (o, facts, told)
}

/// 先把所有的表找齐：用在前面的，表可能写在后面。
fn gather<'a>(e: &'a El, d: &mut Drawing<'a>, depth: usize) {
    if let (Some(id), Some(l)) = (e.at("VertID"), e.kid("VertList")) {
        d.verts.entry(id).or_insert(l);
    }
    if let (Some(id), Some(l)) = (e.at("PrimID"), e.kid("PrimList")) {
        d.prims.entry(id).or_insert(l);
    }
    if depth < DEEPEST {
        e.kids.iter().for_each(|k| gather(k, d, depth + 1));
    }
}

impl Drawing<'_> {
    fn layer(&mut self, c: &El) {
        let value = |n: &str| c.kid(n).and_then(|k| k.at("Value"));
        let Some(i) = value("index").and_then(|v| v.parse().ok()) else {
            return;
        };
        let kind = c.at("type").unwrap_or("Cut");
        let fill = kind.contains("Scan") || kind.contains("Offset") || kind.contains("Fill");
        let mut words = Vec::new();
        let num = |n: &str| value(n).and_then(number);
        if let Some(v) = num("speed") {
            words.push(format!("{} mm/s", trim(v, 1)));
        }
        if let Some(v) = num("maxPower") {
            words.push(format!("{}%", trim(v, 1)));
        }
        if let Some(v) = num("numPasses").filter(|v| *v > 1.0) {
            words.push(format!("× {}", trim(v, 0)));
        }
        let name = value("name").filter(|n| !n.is_empty());
        self.layers.insert(
            i,
            Layer {
                name: name.map_or_else(|| format!("C{i:02}"), str::to_owned),
                cut: !fill || kind.contains("Cut"),
                fill,
                words: words.join(" · "),
            },
        );
    }

    /// `all` 是整个画面的，`up` 是外面一层层组的。
    fn shape(&mut self, s: &El, up: Place, all: Place, depth: usize) {
        let own = s.kid("XForm").and_then(|x| path::place(&x.text));
        let at = times(up, own.unwrap_or(path::HOME));
        let num = |n: &str| s.num(n).unwrap_or(0.0);
        let layer = num("CutIndex").max(0.0) as usize;
        let mut o = Outline::default();
        match s.at("Type").unwrap_or("Path") {
            "Group" | "Component" => {
                if depth < DEEPEST {
                    let kids = s.all("Children").flat_map(|c| c.all("Shape"));
                    kids.for_each(|k| self.shape(k, at, all, depth + 1));
                }
                return;
            }
            "Rect" => o.rect(num("W"), num("H"), num("Cr")),
            "Ellipse" => o.ellipse(num("Rx"), num("Ry")),
            "Polygon" => o.polygon(num("N") as usize, num("R")),
            "Line" => {
                o.start((num("X0"), num("Y0")));
                o.line((num("X1"), num("Y1")));
            }
            "Path" => self.path(s, &mut o),
            "Text" => {
                // 字的轮廓存着的，已经在它该在的地方。
                if let Some(b) = s.kid("BackupPath") {
                    self.path(b, &mut o);
                    let own = b.kid("XForm").and_then(|x| path::place(&x.text));
                    self.put(layer, &o, times(all, own.unwrap_or(path::HOME)));
                } else {
                    self.text(s, layer, at);
                }
                return;
            }
            "Bitmap" => {
                self.picture(s, at);
                return;
            }
            _ => {
                self.lost += 1;
                return;
            }
        }
        self.put(layer, &o, at);
    }

    fn path(&self, s: &El, o: &mut Outline) {
        let shared = |list: &str, id: &str, all: &HashMap<&str, &El>| {
            let own = s.kid(list).map(|l| l.text.clone());
            own.or_else(|| all.get(s.at(id)?).map(|l| l.text.clone()))
        };
        let verts = match shared("VertList", "VertID", &self.verts) {
            Some(text) => path::verts(&text),
            None => s.all("V").map(path::vert).collect(),
        };
        let prims = match shared("PrimList", "PrimID", &self.prims) {
            Some(text) => path::prims(&text, verts.len()),
            None => s.all("P").filter_map(path::prim).collect(),
        };
        o.joined(&verts, &prims);
    }

    fn grow(&mut self, p: (f64, f64)) {
        let e = &mut self.extent;
        *e = [e[0].min(p.0), e[1].min(p.1), e[2].max(p.0), e[3].max(p.1)];
    }

    fn put(&mut self, layer: usize, o: &Outline, at: Place) {
        let (d, all) = o.written(at);
        if d.is_empty() {
            return;
        }
        all.into_iter().for_each(|p| self.grow(p));
        let own = self.layers.get(&layer);
        let (cut, fill) = own.map_or((true, false), |l| (l.cut, l.fill));
        if fill {
            self.filled.entry(layer).or_default().push_str(&d);
        }
        if cut {
            let c = COLOURS[layer % COLOURS.len()];
            let _ = write!(self.lines, "<path stroke=\"{c}\" d=\"{d}\"/>");
        }
    }

    /// 没有存轮廓的字：用这台电脑上的字体。
    fn text(&mut self, s: &El, layer: usize, at: Place) {
        let words = s.at("Str").unwrap_or("");
        let tall = s.num("H").filter(|h| *h > 0.0).unwrap_or(10.0);
        let family = s
            .at("Font")
            .and_then(|f| f.split(',').next())
            .unwrap_or("Arial");
        let lines: Vec<&str> = words.lines().collect();
        let across = |k: &str| s.num(k).unwrap_or(0.0);
        let anchor = ["start", "middle", "end"][(across("Ah") as usize).min(2)];
        // `H` 是大写字母的高度，字号约是它的 1.4 倍。
        let em = tall / 0.716;
        let high = em * 1.2 * lines.len().saturating_sub(1) as f64 + tall;
        let top = match across("Av") as usize {
            1 => tall - high / 2.0,
            2 => tall,
            _ => tall - high,
        };
        // 字是正着写的，y 向上的坐标里要翻过来。
        let m = times(at, [1.0, 0.0, 0.0, -1.0, 0.0, 0.0]);
        let c = COLOURS[layer % COLOURS.len()];
        let _ = write!(
            self.words,
            "<g transform=\"matrix({} {} {} {} {} {})\" fill=\"{c}\" font-family=\"{}\" font-size=\"{em:.3}\" text-anchor=\"{anchor}\">",
            m[0],
            m[1],
            m[2],
            m[3],
            m[4],
            m[5],
            escape(family).replace('"', "&quot;")
        );
        let wide = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0) as f64 * em * 0.6;
        let from = wide * [0.0, -0.5, -1.0][(across("Ah") as usize).min(2)];
        for (i, l) in lines.iter().enumerate() {
            let y = top + i as f64 * em * 1.2;
            let _ = write!(self.words, "<text y=\"{y:.3}\">{}</text>", escape(l));
        }
        self.words.push_str("</g>");
        for p in [(from, top - tall), (from + wide, top - tall + high)] {
            self.grow(by(m, p));
        }
    }

    fn picture(&mut self, s: &El, at: Place) {
        let data = s.at("Data").and_then(|d| STANDARD.decode(d.trim()).ok());
        let (w, h) = (s.num("W").unwrap_or(0.0), s.num("H").unwrap_or(0.0));
        let kind = data.as_deref().and_then(crate::office::draw::picture_url);
        let Some(url) = kind.filter(|_| w > 0.0 && h > 0.0) else {
            self.lost += 1;
            return;
        };
        let m = times(at, [1.0, 0.0, 0.0, -1.0, 0.0, 0.0]);
        let _ = write!(
            self.pictures,
            "<image transform=\"matrix({} {} {} {} {} {})\" x=\"{}\" y=\"{}\" width=\"{w}\" height=\"{h}\" preserveAspectRatio=\"none\" href=\"{url}\"/>",
            m[0],
            m[1],
            m[2],
            m[3],
            m[4],
            m[5],
            -w / 2.0,
            -h / 2.0
        );
        for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            self.grow(by(m, (x * w / 2.0, y * h / 2.0)));
        }
    }
}

#[cfg(test)]
mod tests;
