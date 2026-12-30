//! 文字：照这台电脑上的字体排好，变成轮廓。

use specular_drawpage::kurbo::{Affine, BezPath, Shape as _};

use super::figure::{Edge, Figure, Fill, color, steps_of};
use crate::office::xml::El;
use crate::page::{Mark, outlines};
use crate::typeset::{Align, Look, Setting, Type, setter};

#[derive(Clone, Debug, PartialEq)]
struct Run {
    text: String,
    face: String,
    size: f32,
    color: [u8; 4],
    bold: bool,
    italic: bool,
    spacing: f32,
    align: Align,
    /// 行和行之间另外空多少。
    gap: f64,
    indent: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Words {
    runs: Vec<Run>,
    at: (f64, f64),
    width: Option<f32>,
    upright: bool,
}

impl Words {
    /// `<DOMStaticText>`、`<DOMDynamicText>`、`<DOMInputText>`。
    pub fn read(e: &El) -> Words {
        let secret = e.at("lineType") == Some("password");
        let mut runs = Vec::new();
        for r in e.kid("textRuns").iter().flat_map(|r| r.all("DOMTextRun")) {
            let text = r.kid("characters").map(|e| e.words()).unwrap_or_default();
            let text = if secret {
                "*".repeat(text.chars().count())
            } else {
                text.replace("\r\n", "\n").replace('\r', "\n")
            };
            let Some(a) = r.down("textAttrs/DOMTextAttrs") else {
                continue;
            };
            let n = |k: &str, or: f64| a.num(k).unwrap_or(or);
            runs.push(Run {
                text,
                face: a.at("face").unwrap_or("").to_owned(),
                size: n("size", 12.0).clamp(1.0, 2000.0) as f32,
                color: color(a.at("fillColor"), a.num("alpha")),
                bold: false,
                italic: false,
                spacing: n("letterSpacing", 0.0) as f32,
                align: match a.at("alignment") {
                    Some("center") => Align::Center,
                    Some("right") => Align::Right,
                    Some("justify") => Align::Justify,
                    _ => Align::Left,
                },
                gap: n("lineSpacing", 2.0),
                indent: n("indent", 0.0) as f32,
            });
        }
        Words {
            runs,
            at: (e.num("left").unwrap_or(0.0), e.num("top").unwrap_or(2.0)),
            width: e.num("width").map(|w| w as f32).filter(|w| *w > 1.0),
            upright: e
                .at("orientation")
                .is_some_and(|o| o.starts_with("vertical")),
        }
    }

    /// `<DOMTLFText>`：里面另有一份 XML 写着内容。
    pub fn flow(e: &El) -> Words {
        let mut out = Words {
            at: (2.0, 2.0),
            ..Words::default()
        };
        let inner = e.kid("markup").map(|e| e.words()).unwrap_or_default();
        let Some(root) = crate::office::xml::parse(&inner) else {
            return out;
        };
        let mut lines = Vec::new();
        root.find_all("p", &mut lines);
        for (i, p) in lines.iter().enumerate() {
            let mut spans = Vec::new();
            p.find_all("span", &mut spans);
            for (j, s) in spans.iter().enumerate() {
                let of = |k: &str| {
                    [*s, *p, &root]
                        .iter()
                        .find_map(|e| e.at(k).map(str::to_owned))
                };
                let n = |k: &str, or: f64| of(k).and_then(|v| v.parse().ok()).unwrap_or(or);
                out.runs.push(Run {
                    text: format!("{}{}", if i > 0 && j == 0 { "\n" } else { "" }, s.words()),
                    face: of("fontFamily").unwrap_or_default(),
                    size: n("fontSize", 12.0).clamp(1.0, 2000.0) as f32,
                    color: color(of("color").as_deref(), Some(n("textAlpha", 1.0))),
                    bold: of("fontWeight").as_deref() == Some("bold"),
                    italic: of("fontStyle").as_deref() == Some("italic"),
                    spacing: 0.0,
                    align: Align::Left,
                    gap: 2.0,
                    indent: 0.0,
                });
            }
        }
        out
    }

    pub fn figure(&self) -> Figure {
        let mut out = Figure {
            whole: true,
            ..Figure::default()
        };
        let mut t = setter();
        let looks: Vec<Look> = self.runs.iter().map(|r| look(&mut t, r)).collect();
        // 一段一段地排：每段是哪几截字。
        let mut parts: Vec<Vec<(usize, &str)>> = vec![Vec::new()];
        for (i, r) in self.runs.iter().enumerate() {
            for (j, s) in r.text.split('\n').enumerate() {
                if j > 0 {
                    parts.push(Vec::new());
                }
                if let Some(p) = parts.last_mut() {
                    p.push((i, s));
                }
            }
        }
        let (mut x, mut y) = self.at;
        for p in parts {
            let Some(&(first, _)) = p.first() else {
                continue;
            };
            let r = &self.runs[first];
            let text: String = p.iter().map(|s| s.1).collect();
            let high = |s: &(usize, &str)| f64::from(self.runs[s.0].size);
            let size = p.iter().map(high).fold(1.0, f64::max);
            if self.upright {
                // 竖着写：一段一列，从右往左。
                let mut down = y;
                for (i, s) in &p {
                    for c in s.chars() {
                        let l = t.plain(c.encode_utf8(&mut [0; 4]), &looks[*i]);
                        let left = x - (size + f64::from(l.width)) / 2.0;
                        put(&mut out, l.marks, (left, down + f64::from(l.ascent)));
                        down += f64::from(self.runs[*i].size + self.runs[*i].spacing);
                    }
                }
                x -= size + r.gap;
                continue;
            }
            if text.is_empty() {
                y += size * 1.2 + r.gap;
                continue;
            }
            let mut at = 0;
            let spans: Vec<_> = (p.iter())
                .map(|(i, s)| {
                    at += s.len();
                    (at - s.len()..at, looks[*i].clone())
                })
                .collect();
            let set = Setting {
                // 留一点余地：这台电脑上的字体不一定和原来的一样宽。
                width: self.width.map(|w| w + 1.0),
                first: r.indent,
                align: r.align,
                ..Setting::default()
            };
            for l in t.lines(&text, &spans, &[], &set) {
                y += f64::from(l.ascent);
                put(&mut out, l.marks, (x, y));
                y += f64::from(l.descent) + r.gap;
            }
        }
        out
    }
}

/// 字体名多半是 PostScript 的写法：`Arial-BoldMT`、`TimesNewRomanPSMT`。
fn look(t: &mut Type, r: &Run) -> Look {
    let (head, style) = r.face.split_once('-').unwrap_or((&r.face, ""));
    let low = style.to_lowercase();
    let has = |w: &[&str]| w.iter().any(|w| low.contains(w));
    let bold = r.bold || has(&["bold", "black", "heavy", "demi"]);
    let italic = r.italic || has(&["italic", "oblique"]);
    let bare = ["PSMT", "MT", "PS"]
        .iter()
        .find_map(|e| head.strip_suffix(e))
        .unwrap_or(head);
    let mut apart = String::new();
    let mut last = ' ';
    for c in bare.chars() {
        if c.is_uppercase() && last.is_lowercase() {
            apart.push(' ');
        }
        apart.push(c);
        last = c;
    }
    let own = match r.face.as_str() {
        "_sans" => "Arial",
        "_serif" => "Times New Roman",
        "_typewriter" => "Courier New",
        f => f,
    };
    let names = [own, head, bare, &apart];
    let found = names.iter().find(|n| t.has_bold(n).is_some());
    Look {
        weight: if bold { 700.0 } else { 400.0 },
        italic,
        spacing: r.spacing,
        ..Look::new(r.size)
            .family(found.unwrap_or(&own))
            .color(r.color)
    }
}

fn put(out: &mut Figure, marks: Vec<Mark>, at: (f64, f64)) {
    for m in marks {
        let (path, ink) = match m {
            Mark::Glyphs(g) => {
                let mut all = BezPath::new();
                for p in outlines(&g) {
                    all.extend(p.elements().iter().copied());
                }
                (all, g.color)
            }
            Mark::Rect { x, y, w, h, color } => {
                let r = specular_drawpage::kurbo::Rect::new(
                    f64::from(x),
                    f64::from(y),
                    f64::from(x + w),
                    f64::from(y + h),
                );
                (r.to_path(0.1), color)
            }
            Mark::Op(_) | Mark::Text(_) => continue,
        };
        if path.elements().is_empty() {
            continue;
        }
        let ink = Fill::Solid(ink);
        let which = out.fills.iter().position(|f| *f == ink).unwrap_or_else(|| {
            out.fills.push(ink);
            out.fills.len() - 1
        });
        out.edges.push(Edge {
            left: 0,
            right: which + 1,
            line: 0,
            steps: steps_of(&(Affine::translate(at) * path), 20.0),
        });
    }
}
