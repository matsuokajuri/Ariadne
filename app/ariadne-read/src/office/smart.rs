//! SmartArt 的排版。
//!
//! 2010 年以后的 Office 存盘时会把画好的样子另存一份，照画就行；2007 版只存文字、上下级和版式的名字，
//! 这里按版式属于哪一类，自己排：循环、流程、列表、层级、金字塔、方阵。

use super::draw::{Color, EMU, Kit, Look};
use super::shapes::{Host, note, tree};
use super::xml::{El, Node};
use std::collections::HashMap;

struct Plain;
impl Host for Plain {}

/// 一个条目。
struct Item {
    text: El,
    /// 用户拉过的高度，1 是没动过。
    tall: f64,
    kids: Vec<Item>,
}

impl Item {
    fn depth(&self) -> usize {
        1 + self.kids.iter().map(Item::depth).max().unwrap_or(0)
    }
    fn leaves(&self) -> f64 {
        if self.kids.is_empty() {
            1.0
        } else {
            self.kids.iter().map(Item::leaves).sum()
        }
    }
}

#[derive(Clone, Copy)]
struct Spot {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    turn: f64,
}

fn spot(x: f64, y: f64, w: f64, h: f64) -> Spot {
    Spot {
        x,
        y,
        w,
        h,
        turn: 0.0,
    }
}

pub fn draw(ids: &El, w: f64, h: f64, look: &Look<'_>, kit: &mut Kit) -> String {
    let part = |rel: &str| {
        ids.at(rel)
            .and_then(|id| look.rels.target(id))
            .and_then(|p| kit.pkg.as_ref()?.xml(p))
    };
    let Some(data) = part("r:dm") else {
        return note("SmartArt 图形（文件里缺了它的数据）", w, h);
    };
    let colors = part("r:cs").unwrap_or_default();
    let items = read(&data);
    if items.is_empty() {
        return String::new();
    }
    let kind = data
        .find("prSet")
        .and_then(|p| p.at("loTypeId"))
        .unwrap_or("")
        .to_lowercase();
    let kind = kind
        .rsplit('/')
        .next()
        .unwrap_or("")
        .split('#')
        .next()
        .unwrap_or("")
        .to_owned();
    let mut b = Board {
        w,
        h,
        look,
        colors,
        shapes: Vec::new(),
    };
    b.arrange(&kind, &items);
    let root = node("spTree", &[], std::mem::take(&mut b.shapes));
    format!(
        r#"<div class="s" style="left:0;top:0;width:{w:.2}pt;height:{h:.2}pt">{}</div>"#,
        tree(&root, None, look, kit, &mut Plain)
    )
}

/// 从“点”和“连线”拼出上下级。
fn read(data: &El) -> Vec<Item> {
    let mut kids: HashMap<&str, Vec<(f64, &str)>> = HashMap::new();
    for c in data.down("cxnLst").into_iter().flat_map(|l| l.all("cxn")) {
        if let (None | Some("parOf"), Some(a), Some(b)) =
            (c.at("type"), c.at("srcId"), c.at("destId"))
        {
            kids.entry(a)
                .or_default()
                .push((c.num("srcOrd").unwrap_or(0.0), b));
        }
    }
    kids.values_mut()
        .for_each(|v| v.sort_by(|a, b| a.0.total_cmp(&b.0)));
    let points: Vec<&El> = data
        .down("ptLst")
        .into_iter()
        .flat_map(|l| l.all("pt"))
        .collect();
    let by: HashMap<&str, &El> = points
        .iter()
        .filter_map(|p| Some((p.at("modelId")?, *p)))
        .collect();
    // 拉伸记在“排好的点”上，按它对应的条目找回来。
    let tall: HashMap<&str, f64> = points
        .iter()
        .filter_map(|p| p.kid("prSet"))
        .filter_map(|p| Some((p.at("presAssocID")?, p.num("custScaleY")? / 100_000.0)))
        .map(|(id, k)| (id, if k < 0.01 { k * 1000.0 } else { k }))
        .collect();
    fn grow(
        id: &str,
        kids: &HashMap<&str, Vec<(f64, &str)>>,
        by: &HashMap<&str, &El>,
        tall: &HashMap<&str, f64>,
        deep: usize,
    ) -> Vec<Item> {
        if deep > 12 {
            return Vec::new();
        }
        let list = kids.get(id).map_or(&[][..], Vec::as_slice);
        list.iter()
            .take(200)
            .map(|(_, k)| Item {
                text: by
                    .get(k)
                    .and_then(|p| p.kid("t"))
                    .cloned()
                    .unwrap_or_default(),
                tall: tall.get(k).copied().unwrap_or(1.0).clamp(0.05, 20.0),
                kids: grow(k, kids, by, tall, deep + 1),
            })
            .collect()
    }
    let root = points
        .iter()
        .find(|p| p.at("type") == Some("doc"))
        .and_then(|p| p.at("modelId"))
        .unwrap_or("");
    grow(root, &kids, &by, &tall, 0)
}

fn node(name: &str, attrs: &[(&str, String)], kids: Vec<El>) -> El {
    Node {
        name: name.into(),
        attrs: attrs
            .iter()
            .map(|(k, v)| ((*k).into(), v.as_str().into()))
            .collect(),
        kids,
        text: String::new(),
    }
    .into()
}

struct Board<'a, 'b> {
    w: f64,
    h: f64,
    look: &'a Look<'b>,
    colors: El,
    shapes: Vec<El>,
}

/// 框里写什么：标题在前，下级成了带点的条目。
struct Words<'a> {
    title: Option<&'a Item>,
    points: &'a [Item],
    size: f64,
    left: bool,
    dark: bool,
}

/// 估一段字按这个字号要几行。
fn lines(text: &str, size: f64, room: f64) -> f64 {
    let east = |c: char| super::draw::eastern(c) == Some(true);
    let mut n = 0.0;
    for l in text.lines() {
        let (mut x, mut word) = (0.0, 0.0);
        n += 1.0;
        for c in l.chars() {
            let w = if east(c) { size } else { size * 0.56 };
            // 中日文哪里都能断，别的只在空格处断。
            word = if east(c) || c == ' ' { w } else { word + w };
            if word > room && c != ' ' {
                return 1e6;
            }
            x += w;
            if x > room && c != ' ' {
                n += 1.0;
                x = word;
            }
        }
    }
    n
}

/// 这些框里都放得下的最大字号。
fn fitting(boxes: &[(String, f64, f64)], most: f64) -> f64 {
    let fits = |size: f64| {
        boxes.iter().all(|(t, w, h)| {
            lines(t, size, (w - size * 0.45).max(1.0)) * size * 1.1 <= (h - size * 0.3).max(size)
        })
    };
    let mut size = most;
    while size > 5.0 && !fits(size) {
        size -= 1.0;
    }
    size
}

fn all_words(items: &[Item]) -> String {
    items
        .iter()
        .map(|i| format!("• {}\n{}", i.text.words(), all_words(&i.kids)))
        .collect()
}

impl Board<'_, '_> {
    /// 配色方案里 `label` 这一类的第 `i` 个颜色。
    fn color(&self, label: &str, i: usize, n: usize) -> Color {
        let own = self
            .colors
            .all("styleLbl")
            .find(|l| l.at("name") == Some(label))
            .and_then(|l| l.kid("fillClrLst"));
        let list: Vec<Color> = own
            .iter()
            .flat_map(|l| &l.kids)
            .filter_map(|k| self.look.color(k))
            .collect();
        let accent = || self.look.scheme("accent1").unwrap_or(Color::BLACK);
        match (list.len(), own.and_then(|l| l.at("meth"))) {
            (0, _) => accent(),
            (1, _) => list[0],
            (k, Some("repeat")) => list[i % k],
            // 从头到尾慢慢变过去。
            (k, _) => {
                let t = i as f64 / (n.max(2) - 1) as f64 * (k - 1) as f64;
                let a = (t as usize).min(k - 2);
                Color::between(list[a], list[a + 1], t - a as f64)
            }
        }
    }

    fn put(
        &mut self,
        preset: &str,
        adjust: &[(&str, f64)],
        s: Spot,
        fill: Color,
        words: Option<Words<'_>>,
    ) {
        let emu = |v: f64| format!("{:.0}", v * EMU);
        let solid = |c: Color| {
            let [r, g, b, a] = c.to_bytes();
            let alpha = node(
                "alpha",
                &[("val", format!("{:.0}", f64::from(a) / 255.0 * 100_000.0))],
                Vec::new(),
            );
            node(
                "solidFill",
                &[],
                vec![node(
                    "srgbClr",
                    &[("val", format!("{r:02X}{g:02X}{b:02X}"))],
                    vec![alpha],
                )],
            )
        };
        let white = self.look.scheme("lt1").unwrap_or(Color::WHITE);
        let guides = adjust
            .iter()
            .map(|(n, v)| {
                node(
                    "gd",
                    &[("name", (*n).into()), ("fmla", format!("val {v:.0}"))],
                    Vec::new(),
                )
            })
            .collect();
        let shape = node(
            "spPr",
            &[],
            vec![
                node(
                    "xfrm",
                    &[("rot", format!("{:.0}", s.turn * 60000.0))],
                    vec![
                        node("off", &[("x", emu(s.x)), ("y", emu(s.y))], Vec::new()),
                        node(
                            "ext",
                            &[("cx", emu(s.w.max(0.1))), ("cy", emu(s.h.max(0.1)))],
                            Vec::new(),
                        ),
                    ],
                ),
                node(
                    "prstGeom",
                    &[("prst", preset.into())],
                    vec![node("avLst", &[], guides)],
                ),
                solid(fill),
                node("ln", &[("w", "19050".into())], vec![solid(white)]),
            ],
        );
        let mut kids = vec![shape];
        if let Some(t) = words {
            let mut ps = Vec::new();
            if let Some(i) = t.title {
                ps.extend(
                    i.text
                        .all("p")
                        .map(|p| dress(p, t.size, if t.left { "l" } else { "ctr" }, None)),
                );
            }
            bullets(
                t.points,
                t.size * if t.title.is_some() { 0.78 } else { 1.0 },
                0,
                &mut ps,
            );
            let inset = emu(t.size * 0.22);
            let body = node(
                "bodyPr",
                &[
                    ("anchor", "ctr".into()),
                    ("lIns", inset.clone()),
                    ("rIns", inset.clone()),
                    ("tIns", inset.clone()),
                    ("bIns", inset),
                ],
                Vec::new(),
            );
            ps.insert(0, body);
            let ink = if t.dark {
                self.look.scheme("dk1").unwrap_or(Color::BLACK)
            } else {
                white
            };
            let [r, g, b, _] = ink.to_bytes();
            let ink = node(
                "srgbClr",
                &[("val", format!("{r:02X}{g:02X}{b:02X}"))],
                Vec::new(),
            );
            kids.push(node(
                "style",
                &[],
                vec![node("fontRef", &[("idx", "minor".into())], vec![ink])],
            ));
            kids.push(node("txBody", &[], ps));
        }
        self.shapes.push(node("sp", &[], kids));
    }

    fn arrange(&mut self, kind: &str, items: &[Item]) {
        let has = |list: &[&str]| list.iter().any(|k| kind.contains(k));
        if has(&[
            "orgchart",
            "hierarchy1",
            "hierarchy2",
            "hierarchy5",
            "hierarchy6",
            "horizontalorg",
        ]) {
            self.tree(items);
        } else if has(&["hierarchy"]) {
            self.shelves(items);
        } else if has(&["cycle", "radial", "gear"]) {
            self.ring(items, has(&["radial"]));
        } else if has(&["pyramid"]) {
            self.pyramid(items, has(&["pyramid3"]));
        } else if has(&[
            "vlist",
            "list1",
            "vprocess",
            "chevron2",
            "vertical",
            "bulletlist",
            "process2",
            "process4",
        ]) {
            self.rows(items);
        } else if has(&["process", "chevron", "arrow", "step"]) {
            self.steps(items, has(&["chevron"]));
        } else if has(&["matrix"]) {
            self.grid(items, Some(2));
        } else if has(&["hlist", "lprocess"]) || items.iter().any(|i| i.depth() > 2) {
            self.columns(items);
        } else {
            self.grid(items, None);
        }
    }

    /// 一圈：圆形，中间箭头。放射状的，第一个在当中。
    fn ring(&mut self, items: &[Item], radial: bool) {
        let around: &[Item] = if radial && items.len() == 1 {
            &items[0].kids
        } else {
            items
        };
        let n = around.len().max(1);
        let all = self.w.min(self.h);
        let sin = if n < 2 {
            0.0
        } else {
            (std::f64::consts::PI / n as f64).sin()
        };
        let share = if radial { 0.85 } else { 0.68 };
        let d = if n < 2 {
            all
        } else {
            (all * share * sin / (1.0 + share * sin)).min(all * 0.4)
        };
        let r = (all - d) / 2.0;
        let (cx, cy) = (self.w / 2.0, self.h / 2.0);
        let at = |i: f64| {
            let t = (360.0 * i / n as f64 - 90.0).to_radians();
            (cx + r * t.cos(), cy + r * t.sin())
        };
        let side = d * 0.72;
        let mut boxes: Vec<(String, f64, f64)> = around
            .iter()
            .map(|i| (i.text.words() + "\n" + &all_words(&i.kids), side, side))
            .collect();
        if radial {
            boxes.extend(items.iter().take(1).map(|i| (i.text.words(), side, side)));
        }
        let size = fitting(&boxes, 65.0);
        for i in 0..n {
            if around.get(i).is_none() {
                break;
            }
            let c = self.color("node1", i, n);
            let link = self.color("sibTrans2D1", i, n);
            let (x, y) = at(i as f64);
            if radial {
                let len = (r - d).max(2.0);
                let turn = 360.0 * i as f64 / n as f64 - 90.0;
                let t = turn.to_radians();
                let (mx, my) = (cx + r / 2.0 * t.cos(), cy + r / 2.0 * t.sin());
                self.put(
                    "rect",
                    &[],
                    Spot {
                        x: mx - len / 2.0,
                        y: my - 0.75,
                        w: len,
                        h: 1.5,
                        turn,
                    },
                    link,
                    None,
                );
            } else if n > 1 {
                let (x2, y2) = at((i + 1) as f64);
                let gap = ((x2 - x).hypot(y2 - y) - d).max(0.0);
                let len = gap * 0.6;
                let turn = (y2 - y).atan2(x2 - x).to_degrees();
                let s = Spot {
                    x: f64::midpoint(x, x2) - len / 2.0,
                    y: f64::midpoint(y, y2) - d * 0.17,
                    w: len,
                    h: d * 0.34,
                    turn,
                };
                if n > 2 || i == 0 {
                    self.put(
                        "rightArrow",
                        &[("adj1", 60000.0), ("adj2", 50000.0)],
                        s,
                        link,
                        None,
                    );
                }
            }
            let words = Words {
                title: Some(&around[i]),
                points: &around[i].kids,
                size,
                left: false,
                dark: false,
            };
            self.put(
                "ellipse",
                &[],
                spot(x - d / 2.0, y - d / 2.0, d, d),
                c,
                Some(words),
            );
        }
        if let Some(mid) = items.first().filter(|_| radial) {
            let c = self.color("node0", 0, 1);
            self.put(
                "ellipse",
                &[],
                spot(cx - d / 2.0, cy - d / 2.0, d, d),
                c,
                Some(Words {
                    title: Some(mid),
                    points: &[],
                    size,
                    left: false,
                    dark: false,
                }),
            );
        }
    }

    fn pyramid(&mut self, items: &[Item], upside: bool) {
        let n = items.len() as f64;
        let (w, h) = (self.w.min(self.h * 1.6), self.h);
        let row = h / n;
        let boxes: Vec<_> = items
            .iter()
            .enumerate()
            .map(|(i, t)| {
                (
                    t.text.words(),
                    w * (i as f64 + 0.5) / n * if i == 0 { 1.2 } else { 0.9 },
                    row,
                )
            })
            .collect();
        let size = fitting(&boxes, 65.0);
        for (i, t) in items.iter().enumerate() {
            let level = if upside { n - 1.0 - i as f64 } else { i as f64 };
            let wide = w * (level + 1.0) / n;
            let y = row * i as f64;
            let slope = (w / 2.0 / n) / wide.min(row) * 100_000.0;
            let c = self.color("node1", i, items.len());
            let words = Words {
                title: Some(t),
                points: &t.kids,
                size,
                left: false,
                dark: false,
            };
            let s = spot((self.w - wide) / 2.0, y, wide, row);
            if upside {
                // 梯形倒过来，字单放一层。
                self.put(
                    "trapezoid",
                    &[("adj", slope)],
                    Spot { turn: 180.0, ..s },
                    c,
                    None,
                );
                self.put(
                    "rect",
                    &[],
                    Spot {
                        x: s.x + s.w * 0.1,
                        w: s.w * 0.8,
                        ..s
                    },
                    Color { a: 0.0, ..c },
                    Some(words),
                );
            } else {
                self.put("trapezoid", &[("adj", slope)], s, c, Some(words));
            }
        }
    }

    /// 一行一个：左边标题，右边内容。
    fn rows(&mut self, items: &[Item]) {
        let n = items.len() as f64;
        let row = self.h / (n + (n - 1.0) * 0.05);
        let split = items.iter().any(|i| !i.kids.is_empty());
        let left = if split { self.w * 0.36 } else { self.w };
        let heads: Vec<_> = items.iter().map(|i| (i.text.words(), left, row)).collect();
        let bodies: Vec<_> = items
            .iter()
            .map(|i| (all_words(&i.kids), self.w - left, row * 0.8))
            .collect();
        let (size, small) = (fitting(&heads, 65.0), fitting(&bodies, 65.0));
        for (i, t) in items.iter().enumerate() {
            let y = i as f64 * row * 1.05;
            let c = self.color("node1", i, items.len());
            if !t.kids.is_empty() {
                let words = Words {
                    title: None,
                    points: &t.kids,
                    size: small,
                    left: true,
                    dark: true,
                };
                self.put(
                    "rect",
                    &[],
                    spot(left, y + row * 0.1, self.w - left, row * 0.8),
                    c.shade(0.6),
                    Some(words),
                );
            }
            self.put(
                "roundRect",
                &[],
                spot(0.0, y, left, row),
                c,
                Some(Words {
                    title: Some(t),
                    points: &[],
                    size,
                    left: false,
                    dark: false,
                }),
            );
        }
    }

    /// 从左往右一步步。
    fn steps(&mut self, items: &[Item], chevron: bool) {
        let n = items.len();
        let gap = if chevron { -0.1 } else { 0.4 };
        let w = self.w / (n as f64 + (n as f64 - 1.0) * gap);
        let rich = items.iter().any(|i| !i.kids.is_empty());
        let h = (w * if chevron { 0.4 } else { 0.6 }).min(self.h);
        let h = if rich && !chevron {
            (w * 1.2).min(self.h)
        } else {
            h
        };
        let y = (self.h - h) / 2.0;
        let room = if chevron { w - h } else { w };
        let boxes: Vec<_> = items
            .iter()
            .map(|i| (i.text.words() + "\n" + &all_words(&i.kids), room, h))
            .collect();
        let size = fitting(&boxes, 65.0);
        for (i, t) in items.iter().enumerate() {
            let x = i as f64 * w * (1.0 + gap);
            let c = self.color("node1", i, n);
            let words = Words {
                title: Some(t),
                points: &t.kids,
                size,
                left: rich,
                dark: false,
            };
            let form = if chevron { "chevron" } else { "roundRect" };
            let adjust: &[(&str, f64)] = if chevron {
                &[("adj", 50000.0)]
            } else {
                &[("adj", 10000.0)]
            };
            self.put(form, adjust, spot(x, y, w, h), c, Some(words));
            if !chevron && i + 1 < n {
                let link = self.color("sibTrans2D1", i, n);
                let (aw, ah) = (w * 0.212, w * 0.248);
                self.put(
                    "rightArrow",
                    &[("adj1", 60000.0), ("adj2", 50000.0)],
                    spot(x + w * 1.2 - aw / 2.0, y + (h - ah) / 2.0, aw, ah),
                    link,
                    None,
                );
            }
        }
    }

    fn grid(&mut self, items: &[Item], across: Option<usize>) {
        let n = items.len();
        // 一格五比三，挑能放得最大的列数。
        let wide = |cols: usize| {
            let rows = n.div_ceil(cols) as f64;
            (self.w / (cols as f64 * 1.1 - 0.1)).min(self.h / (rows * 0.6 + (rows - 1.0) * 0.1))
        };
        let cols = across.unwrap_or_else(|| {
            (1..=n)
                .max_by(|a, b| wide(*a).total_cmp(&wide(*b)))
                .unwrap_or(1)
        });
        let rows = n.div_ceil(cols);
        let w = wide(cols);
        let h = w * 0.6;
        let boxes: Vec<_> = items
            .iter()
            .map(|i| (i.text.words() + "\n" + &all_words(&i.kids), w, h))
            .collect();
        let size = fitting(&boxes, 65.0);
        let top = (self.h - (rows as f64 * h + (rows - 1) as f64 * w * 0.1)) / 2.0;
        for (i, t) in items.iter().enumerate() {
            let (r, k) = (i / cols, i % cols);
            let here = if r + 1 == rows { n - r * cols } else { cols } as f64;
            let left = (self.w - here * w - (here - 1.0) * w * 0.1) / 2.0;
            let c = self.color("node1", i, n);
            let words = Words {
                title: Some(t),
                points: &t.kids,
                size,
                left: !t.kids.is_empty(),
                dark: false,
            };
            self.put(
                "rect",
                &[],
                spot(
                    left + k as f64 * w * 1.1,
                    top + r as f64 * (h + w * 0.1),
                    w,
                    h,
                ),
                c,
                Some(words),
            );
        }
    }

    /// 一列一个：上面标题，下面内容。
    fn columns(&mut self, items: &[Item]) {
        let n = items.len();
        let w = self.w / (n as f64 + (n as f64 - 1.0) * 0.14);
        let head = (w * 0.4).min(self.h * 0.3);
        let heads: Vec<_> = items.iter().map(|i| (i.text.words(), w, head)).collect();
        let bodies: Vec<_> = items
            .iter()
            .map(|i| (all_words(&i.kids), w, self.h - head))
            .collect();
        let (size, small) = (fitting(&heads, 65.0), fitting(&bodies, 65.0));
        let small = small.min(size);
        for (i, t) in items.iter().enumerate() {
            let x = i as f64 * w * 1.14;
            let c = self.color("node1", i, n);
            self.put(
                "rect",
                &[],
                spot(x, 0.0, w, head),
                c,
                Some(Words {
                    title: Some(t),
                    points: &[],
                    size,
                    left: false,
                    dark: false,
                }),
            );
            let words = Words {
                title: None,
                points: &t.kids,
                size: small,
                left: true,
                dark: true,
            };
            self.put(
                "rect",
                &[],
                spot(x, head, w, self.h - head),
                c.shade(0.6),
                Some(words),
            );
        }
    }

    /// 一层层的架子：上级横在下级上面，同级平分宽度。
    fn shelves(&mut self, items: &[Item]) {
        fn scan(items: &[Item], deep: usize, tall: &mut Vec<f64>, count: &mut Vec<usize>) {
            for i in items {
                if tall.len() <= deep {
                    tall.push(0.0);
                    count.push(0);
                }
                tall[deep] = tall[deep].max(i.tall);
                count[deep] += 1;
                scan(&i.kids, deep + 1, tall, count);
            }
        }
        let (mut tall, mut count) = (Vec::new(), Vec::new());
        scan(items, 0, &mut tall, &mut count);
        let (gap, beside) = (self.w * 0.033, self.w * 0.015);
        let unit =
            (self.h - gap * (tall.len() - 1) as f64).max(1.0) / tall.iter().sum::<f64>().max(0.01);
        let mut spots = Vec::new();
        fn place<'a>(
            items: &'a [Item],
            x: f64,
            y: f64,
            w: f64,
            deep: usize,
            m: (f64, f64, f64),
            out: &mut Vec<(&'a Item, Spot, usize)>,
        ) {
            let n = items.len() as f64;
            let each = ((w - m.1 * (n - 1.0)) / n).max(1.0);
            for (i, t) in items.iter().enumerate() {
                let s = spot(x + i as f64 * (each + m.1), y, each, t.tall * m.2);
                out.push((t, s, deep));
                place(&t.kids, s.x, y + s.h + m.0, each, deep + 1, m, out);
            }
        }
        place(items, 0.0, 0.0, self.w, 0, (gap, beside, unit), &mut spots);
        // 每层各用一个字号，下层不比上层大。
        let mut sizes = vec![65.0; tall.len()];
        for d in 0..sizes.len() {
            let boxes: Vec<_> = spots
                .iter()
                .filter(|s| s.2 == d)
                .map(|(t, s, _)| (t.text.words(), s.w, s.h))
                .collect();
            sizes[d] = fitting(&boxes, if d > 0 { sizes[d - 1] } else { 65.0 });
        }
        let mut seen = [0usize; 16];
        for (t, s, deep) in spots {
            let label = ["node0", "node2", "node3", "node4"][deep.min(3)];
            let c = self.color(label, seen[deep.min(15)], count[deep]);
            seen[deep.min(15)] += 1;
            self.put(
                "roundRect",
                &[("adj", 10000.0)],
                s,
                c,
                Some(Words {
                    title: Some(t),
                    points: &[],
                    size: sizes[deep],
                    left: false,
                    dark: false,
                }),
            );
        }
    }

    /// 组织结构图：方框加折线。
    fn tree(&mut self, items: &[Item]) {
        let levels = items.iter().map(Item::depth).max().unwrap_or(1) as f64;
        let wide: f64 = items.iter().map(Item::leaves).sum();
        let w =
            (self.w / (wide * 1.21 - 0.21)).min(self.h / (levels * 0.5 + (levels - 1.0) * 0.21));
        let (h, rise) = (w * 0.5, w * 0.21);
        let (left, top) = (
            (self.w - (wide * 1.21 - 0.21) * w) / 2.0,
            (self.h - (levels * h + (levels - 1.0) * rise)) / 2.0,
        );
        fn place<'a>(
            items: &'a [Item],
            x: f64,
            deep: usize,
            w: f64,
            up: Option<usize>,
            out: &mut Vec<(&'a Item, f64, usize, Option<usize>)>,
        ) {
            let mut x = x;
            for t in items {
                let room = (t.leaves() * 1.21 - 0.21) * w;
                let me = out.len();
                out.push((t, x + room / 2.0, deep, up));
                place(&t.kids, x, deep + 1, w, Some(me), out);
                x += room + w * 0.21;
            }
        }
        let mut spots = Vec::new();
        place(items, left, 0, w, None, &mut spots);
        let boxes: Vec<_> = spots.iter().map(|s| (s.0.text.words(), w, h)).collect();
        let size = fitting(&boxes, 65.0);
        let y = |deep: usize| top + deep as f64 * (h + rise);
        let link = self.color("parChTrans1D2", 0, 1);
        for (_, x, deep, up) in &spots {
            let Some(p) = up.map(|u| spots[u].1) else {
                continue;
            };
            let mid = y(*deep) - rise / 2.0;
            let t = 1.5;
            self.put(
                "rect",
                &[],
                spot(p - t / 2.0, mid - rise / 2.0, t, rise / 2.0),
                link,
                None,
            );
            self.put(
                "rect",
                &[],
                spot(p.min(*x) - t / 2.0, mid - t / 2.0, (p - x).abs() + t, t),
                link,
                None,
            );
            self.put(
                "rect",
                &[],
                spot(x - t / 2.0, mid, t, rise / 2.0),
                link,
                None,
            );
        }
        let n = spots.len();
        for (i, (t, x, deep, _)) in spots.iter().enumerate() {
            let label = ["node0", "node2", "node3", "node4"][(*deep).min(3)];
            let c = self.color(label, i, n);
            self.put(
                "rect",
                &[],
                spot(x - w / 2.0, y(*deep), w, h),
                c,
                Some(Words {
                    title: Some(t),
                    points: &[],
                    size,
                    left: false,
                    dark: false,
                }),
            );
        }
    }
}

/// 段落配上字号和对齐；自己写明了的不动。
fn dress(p: &El, size: f64, align: &str, level: Option<usize>) -> El {
    let sized = |r: Option<&El>| -> El {
        let mut n = r.map(|r| (**r).clone()).unwrap_or_default();
        n.name = "rPr".into();
        if n.at("sz").is_none() {
            n.attrs
                .push(("sz".into(), format!("{:.0}", size * 100.0).as_str().into()));
        }
        n.into()
    };
    let mut out = (**p).clone();
    let mut props = p.kid("pPr").map(|e| (**e).clone()).unwrap_or_default();
    props.name = "pPr".into();
    let mut set = |k: &str, v: String| {
        if props.at(k).is_none() {
            props.attrs.push((k.into(), v.as_str().into()));
        }
    };
    set("algn", align.into());
    if let Some(l) = level {
        set(
            "marL",
            format!("{:.0}", size * (l as f64 + 1.0) * 0.7 * EMU),
        );
        set("indent", format!("{:.0}", size * -0.7 * EMU));
        if props.kid("buChar").is_none() {
            props
                .kids
                .push(node("buChar", &[("char", "•".into())], Vec::new()));
        }
    }
    if props.kid("lnSpc").is_none() {
        props.kids.push(node(
            "lnSpc",
            &[],
            vec![node("spcPct", &[("val", "90000".into())], Vec::new())],
        ));
    }
    out.kids.retain(|k| !k.is("pPr"));
    for k in &mut out.kids {
        if k.is("r") || k.is("fld") {
            let mut r = (**k).clone();
            let own = sized(r.kid("rPr"));
            r.kids.retain(|k| !k.is("rPr"));
            r.kids.insert(0, own);
            *k = r.into();
        } else if k.is("endParaRPr") {
            let mut e = (*sized(Some(k))).clone();
            e.name = "endParaRPr".into();
            *k = e.into();
        }
    }
    out.kids.insert(0, props.into());
    out.into()
}

fn bullets(items: &[Item], size: f64, level: usize, out: &mut Vec<El>) {
    for i in items {
        out.extend(i.text.all("p").map(|p| dress(p, size, "l", Some(level))));
        bullets(&i.kids, size, level + 1, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn points_become_a_tree() {
        let x = super::super::xml::parse(
            r#"<dataModel><ptLst><pt modelId="0" type="doc"><prSet loTypeId="urn:x/layout/cycle2"/></pt><pt modelId="1"><t><p><r><t>甲</t></r></p></t></pt>
            <pt modelId="2"><t><p><r><t>乙</t></r></p></t></pt><pt modelId="3"><t><p><r><t>丙</t></r></p></t></pt>
            <pt modelId="9" type="pres"><prSet presAssocID="1" custScaleY="62925"/></pt></ptLst>
            <cxnLst><cxn srcId="0" destId="2" srcOrd="1"/><cxn srcId="0" destId="1" srcOrd="0"/><cxn srcId="1" destId="3" srcOrd="0"/><cxn type="presOf" srcId="1" destId="9"/></cxnLst></dataModel>"#,
        )
        .unwrap();
        let v = read(&x);
        assert_eq!(
            v.iter().map(|i| i.text.words()).collect::<Vec<_>>(),
            ["甲", "乙"]
        );
        assert_eq!((v[0].kids.len(), v[0].depth(), v[1].depth()), (1, 2, 1));
        assert!((v[0].tall - 0.62925).abs() < 1e-9);
    }

    #[test]
    fn text_shrinks_to_its_box() {
        let one = |t: &str, w, h| fitting(&[(t.to_owned(), w, h)], 65.0);
        assert!(one("顾客支援", 60.0, 60.0) < 30.0);
        assert!(one("顾客支援", 60.0, 60.0) > 15.0);
        assert!(one("短", 300.0, 100.0) > 60.0);
        // 单词不能从中间断开。
        assert!(one("Internationalization", 60.0, 300.0) < 8.0);
    }
}
