//! 表格里浮着的图表、形状和文本框，画成矢量。
//!
//! 图表和形状的 SVG 与幻灯片用的是同一套；这里把它变成绘图指令，文字换成自己排的，
//! 不用请 Edge，也不用等系统字体库加载。

use std::sync::Arc;

use resvg::{tiny_skia, usvg};
use specular_drawpage::kurbo::{self, Affine, BezPath, Point, Rect, Shape, Stroke};
use specular_drawpage::{Image, Op, Paint, RenderRequest, Rgba, Stop};

use super::draw::{self, Color, EMU, Fill, Kit, Look, Place, Shadow};
use super::xml::{El, truth};
use crate::page::{Mark, marks_to_ops, shifted};
use crate::typeset::{Align, Line, Look as Ink, Setting, quoted, setter};

/// 画好的一组图：原来的大小和指令。
#[derive(Default)]
pub struct Art(Vec<(f64, f64, Vec<Op>)>);

impl Art {
    pub fn add(&mut self, w: f64, h: f64, ops: Vec<Op>) -> u32 {
        self.0.push((w, h, ops));
        self.0.len() as u32 - 1
    }

    pub fn draw(&self, i: u32, at: Rect, out: &mut Vec<Mark>) {
        let Some((w, h, ops)) = self.0.get(i as usize) else {
            return;
        };
        let k = |a: f64, b: f64| if b > 0.01 && a > 0.01 { a / b } else { 1.0 };
        let m = Affine::translate((at.x0, at.y0))
            * Affine::scale_non_uniform(k(at.width(), *w), k(at.height(), *h));
        out.extend(ops.iter().map(|o| Mark::Op(moved(o.clone(), m))));
    }
}

/// 一条指令整个挪动、伸缩、转动。
pub fn moved(mut op: Op, m: Affine) -> Op {
    let paint = |p: &mut Paint| match p {
        Paint::Solid(_) => {}
        Paint::Linear { start, end, .. } => {
            *start = m * *start;
            *end = m * *end;
        }
        Paint::Radial { transform, .. }
        | Paint::Focal { transform, .. }
        | Paint::Image { transform, .. } => *transform = m * *transform,
    };
    match &mut op {
        Op::Fill { path, paint: p, .. } => {
            path.apply_affine(m);
            paint(p);
        }
        Op::Stroke {
            path,
            stroke,
            paint: p,
        } => {
            path.apply_affine(m);
            let k = m.determinant().abs().sqrt();
            stroke.width *= k;
            stroke.dash_pattern.iter_mut().for_each(|d| *d *= k);
            stroke.dash_offset *= k;
            paint(p);
        }
        Op::Image { transform, .. } => *transform = m * *transform,
        Op::PushClip { path, .. } => path.apply_affine(m),
        Op::PushMask(own) => {
            for o in &mut own.ops {
                *o = moved(o.clone(), m);
            }
        }
        Op::PushFilter(f) => *f = f.clone().scaled(m.determinant().abs().sqrt()),
        Op::Text(_) | Op::PushOpacity(_) | Op::PushBlend(_) | Op::Pop => {}
    }
    op
}

// ---- SVG → 指令 ----

/// 从 SVG 里取出来的一行字。
struct Label {
    anchor: Align,
    look: Ink,
    text: String,
}

/// 我们自己写的 SVG（不是任意的 SVG）变成指令。
pub fn from_svg(svg: &str) -> Vec<Op> {
    let mut labels = Vec::new();
    let mut plain = String::with_capacity(svg.len() + 200);
    plain.push_str(r#"<svg xmlns="http://www.w3.org/2000/svg" width="4000" height="4000" viewBox="0 0 4000 4000">"#);
    let mut rest = svg;
    // 文字先换成带编号的小方块，位置、转角和前后次序都由它带着走。
    while let Some(i) = rest.find("<text ") {
        let Some(n) = rest[i..].find("</text>") else {
            break;
        };
        plain.push_str(&rest[..i]);
        let one = &rest[i..i + n + 7];
        rest = &rest[i + n + 7..];
        let Some(e) = super::xml::parse(one) else {
            continue;
        };
        let (x, y) = (e.num("x").unwrap_or(0.0), e.num("y").unwrap_or(0.0));
        let turn = e.at("transform").unwrap_or("");
        plain.push_str(&format!(
            r##"<g transform="{turn}"><path id="ariadne{}" transform="translate({x} {y})" d="M0 0h1v1z" fill="#000"/></g>"##,
            labels.len()
        ));
        labels.push(label(&e));
    }
    plain.push_str(rest);
    plain.push_str("</svg>");
    // 里面嵌着的 SVG 伸出边框的部分照样要画。
    let plain = plain
        .replace(r#"<svg class="g"#, r#"<svg overflow="visible" class="g"#)
        .replace("pt\"", "\"");
    let Ok(tree) = usvg::Tree::from_str(&plain, &usvg::Options::default()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    group(tree.root(), &labels, &mut out);
    out
}

fn label(e: &El) -> Label {
    let size = e.num("font-size").unwrap_or(10.0) as f32;
    let family: std::sync::Arc<str> = e.at("font-family").unwrap_or("").replace('\'', "\"").into();
    let color = e.at("fill").map_or([0, 0, 0, 255], css_color);
    let bold = e.at("font-weight") == Some("700") || e.at("stroke").is_some();
    let mut look = Ink::new(size).color(color);
    if !family.is_empty() {
        look.latin = Arc::clone(&family);
        look.east = family;
    }
    look.italic = e.at("font-style") == Some("italic");
    if bold {
        look = look.bold();
    }
    Label {
        anchor: match e.at("text-anchor") {
            Some("middle") => Align::Center,
            Some("end") => Align::Right,
            _ => Align::Left,
        },
        look,
        text: e.words(),
    }
}

fn css_color(s: &str) -> Rgba {
    if let Some(v) = s.strip_prefix("rgba(").and_then(|s| s.strip_suffix(')')) {
        let v: Vec<f32> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
        if let [r, g, b, a] = v[..] {
            return [r as u8, g as u8, b as u8, (a * 255.0).round() as u8];
        }
    }
    Color::hex(s).unwrap_or(Color::BLACK).to_bytes()
}

fn affine(t: usvg::Transform) -> Affine {
    Affine::new([t.sx, t.ky, t.kx, t.sy, t.tx, t.ty].map(f64::from))
}

fn group(g: &usvg::Group, labels: &[Label], out: &mut Vec<Op>) {
    let start = out.len();
    let mut open = 0;
    if g.opacity().get() < 0.999 {
        out.push(Op::PushOpacity(g.opacity().get()));
        open += 1;
    }
    if let Some(c) = g.clip_path() {
        let mut path = BezPath::new();
        let m = affine(g.abs_transform()) * affine(c.transform());
        let mut even_odd = false;
        clip_shape(c.root(), m, &mut path, &mut even_odd);
        out.push(Op::PushClip { path, even_odd });
        open += 1;
    }
    let inside = out.len();
    for n in g.children() {
        match n {
            usvg::Node::Group(g) => group(g, labels, out),
            usvg::Node::Path(p) => shape(p, labels, out),
            usvg::Node::Image(i) => image(i, out),
            usvg::Node::Text(_) => {}
        }
    }
    if out.len() == inside {
        out.truncate(start);
    } else {
        out.extend(std::iter::repeat_n(Op::Pop, open));
    }
}

fn clip_shape(g: &usvg::Group, m: Affine, path: &mut BezPath, even_odd: &mut bool) {
    for n in g.children() {
        match n {
            usvg::Node::Group(g) => clip_shape(g, m, path, even_odd),
            usvg::Node::Path(p) => {
                *even_odd |= p
                    .fill()
                    .is_some_and(|f| f.rule() == usvg::FillRule::EvenOdd);
                path.extend(bez(p.data(), m * affine(p.abs_transform())));
            }
            _ => {}
        }
    }
}

fn bez(p: &tiny_skia::Path, m: Affine) -> BezPath {
    use tiny_skia::PathSegment as S;
    let q = |p: tiny_skia::Point| m * Point::new(f64::from(p.x), f64::from(p.y));
    let mut out = BezPath::new();
    for s in p.segments() {
        match s {
            S::MoveTo(a) => out.move_to(q(a)),
            S::LineTo(a) => out.line_to(q(a)),
            S::QuadTo(a, b) => out.quad_to(q(a), q(b)),
            S::CubicTo(a, b, c) => out.curve_to(q(a), q(b), q(c)),
            S::Close => out.close_path(),
        }
    }
    out
}

fn shape(p: &usvg::Path, labels: &[Label], out: &mut Vec<Op>) {
    let m = affine(p.abs_transform());
    if let Some(l) = p
        .id()
        .strip_prefix("ariadne")
        .and_then(|n| labels.get(n.parse::<usize>().ok()?))
    {
        let line = setter().plain(&l.text, &l.look);
        let dx = match l.anchor {
            Align::Center => -line.width / 2.0,
            Align::Right => -line.width,
            _ => 0.0,
        };
        // 基线对着给的那一点。
        out.extend(
            marks_to_ops(shifted(line.marks, dx, 0.0).collect())
                .into_iter()
                .map(|o| moved(o, m)),
        );
        return;
    }
    let path = bez(p.data(), m);
    if let Some(f) = p.fill()
        && let Some(paint) = paint(f.paint(), f.opacity().get(), m, labels)
    {
        out.push(Op::Fill {
            path: path.clone(),
            even_odd: f.rule() == usvg::FillRule::EvenOdd,
            paint,
        });
    }
    if let Some(s) = p.stroke()
        && let Some(paint) = paint(s.paint(), s.opacity().get(), m, labels)
    {
        let k = m.determinant().abs().sqrt();
        let mut stroke = Stroke::new(f64::from(s.width().get()) * k)
            .with_caps(match s.linecap() {
                usvg::LineCap::Butt => kurbo::Cap::Butt,
                usvg::LineCap::Round => kurbo::Cap::Round,
                usvg::LineCap::Square => kurbo::Cap::Square,
            })
            .with_join(match s.linejoin() {
                usvg::LineJoin::Round => kurbo::Join::Round,
                usvg::LineJoin::Bevel => kurbo::Join::Bevel,
                _ => kurbo::Join::Miter,
            });
        if let Some(d) = s.dasharray() {
            stroke = stroke.with_dashes(
                f64::from(s.dashoffset()) * k,
                d.iter().map(|v| f64::from(*v) * k),
            );
        }
        out.push(Op::Stroke {
            path,
            stroke,
            paint,
        });
    }
}

fn paint(p: &usvg::Paint, opacity: f32, m: Affine, labels: &[Label]) -> Option<Paint> {
    let fade =
        |c: usvg::Color, o: f32| [c.red, c.green, c.blue, (o * opacity * 255.0).round() as u8];
    let stops = |g: &usvg::BaseGradient| -> Vec<Stop> {
        g.stops()
            .iter()
            .map(|s| Stop {
                offset: s.offset().get(),
                color: fade(s.color(), s.opacity().get()),
            })
            .collect()
    };
    Some(match p {
        usvg::Paint::Color(c) => Paint::Solid(fade(*c, 1.0)),
        usvg::Paint::LinearGradient(g) => {
            let m = m * affine(g.transform());
            let q = |x: f32, y: f32| m * Point::new(f64::from(x), f64::from(y));
            Paint::Linear {
                start: q(g.x1(), g.y1()),
                end: q(g.x2(), g.y2()),
                stops: stops(g),
            }
        }
        usvg::Paint::RadialGradient(g) => {
            let at = Affine::translate((f64::from(g.cx()), f64::from(g.cy())))
                * Affine::scale(f64::from(g.r().get()));
            Paint::Radial {
                transform: m * affine(g.transform()) * at,
                stops: stops(g),
            }
        }
        usvg::Paint::Pattern(t) => {
            // 一小块图案先画成图片，再铺开。
            const SHARP: f64 = 6.0;
            let r = t.rect();
            let (w, h) = (f64::from(r.width()), f64::from(r.height()));
            let mut ops = Vec::new();
            group(t.root(), labels, &mut ops);
            let back = Affine::translate((-f64::from(r.x()), -f64::from(r.y())))
                * affine(t.root().abs_transform()).inverse();
            let mut page = specular_drawpage::Page::new("", (w, h));
            page.background = [0, 0, 0, 0];
            page.ops = ops.into_iter().map(|o| moved(o, back)).collect();
            let image = still(&page, SHARP)?;
            let k = (w / f64::from(image.width), h / f64::from(image.height));
            let at = Affine::translate((f64::from(r.x()), f64::from(r.y())))
                * Affine::scale_non_uniform(k.0, k.1);
            Paint::Image {
                image: Arc::new(image),
                transform: m * affine(t.transform()) * at,
                repeat: true,
            }
        }
    })
}

/// 一页画成一张小图。
fn still(page: &specular_drawpage::Page, k: f64) -> Option<Image> {
    let (w, h) = (
        (page.size.0 * k).round().clamp(1.0, 2048.0) as u32,
        (page.size.1 * k).round().clamp(1.0, 2048.0) as u32,
    );
    let r = RenderRequest {
        scale_x: f64::from(w) / page.size.0,
        scale_y: f64::from(h) / page.size.1,
        x: 0,
        y: 0,
        width: w,
        height: h,
    };
    Image::from_rgba(w, h, specular_drawpage::render(page, r, &|| false).ok()?)
}

fn image(i: &usvg::Image, out: &mut Vec<Op>) {
    let bytes = match i.kind() {
        usvg::ImageKind::JPEG(b)
        | usvg::ImageKind::PNG(b)
        | usvg::ImageKind::GIF(b)
        | usvg::ImageKind::WEBP(b) => b,
        _ => return,
    };
    let Some(image) = crate::pixels::decode(bytes) else {
        return;
    };
    let k = Affine::scale_non_uniform(
        f64::from(i.size().width()) / f64::from(image.width),
        f64::from(i.size().height()) / f64::from(image.height),
    );
    out.push(Op::Image {
        image: Arc::new(image),
        transform: affine(i.abs_transform()) * k,
        opacity: 1.0,
    });
}

// ---- 形状 ----

/// 画图时用到的东西。
pub struct Studio<'a, 'b> {
    pub look: &'a Look<'b>,
    pub kit: &'a mut Kit,
}

impl Studio<'_, '_> {
    /// 一个图形对象（形状、图片、组合、图表），左上角在 (0, 0)，占 `w` × `h`。
    pub fn object(&mut self, e: &El, w: f64, h: f64) -> Vec<Op> {
        let mut out = Vec::new();
        let look = self.look.clone();
        self.one(e, None, Some((w, h)), &look, &mut out);
        out
    }

    fn one(
        &mut self,
        e: &El,
        within: Option<(&Place, &Place)>,
        size: Option<(f64, f64)>,
        look: &Look<'_>,
        out: &mut Vec<Op>,
    ) {
        if hidden(e) {
            return;
        }
        let empty = El::default();
        let props = e.kid("spPr").or_else(|| e.kid("grpSpPr")).unwrap_or(&empty);
        let xfrm = props.kid("xfrm").or_else(|| e.kid("xfrm"));
        let own = xfrm.and_then(Place::read).unwrap_or_default();
        // 最外层的位置和大小由格子决定，自己写的坐标不作数。
        let p = match (size, within) {
            (Some((w, h)), _) => Place {
                x: 0.0,
                y: 0.0,
                w,
                h,
                ..own
            },
            (None, Some((g, i))) => own.within(g, i),
            _ => own,
        };
        let c = (p.x + p.w / 2.0, p.y + p.h / 2.0);
        let spin = Affine::translate(c)
            * Affine::rotate(p.turn.to_radians())
            * Affine::translate((-p.w / 2.0, -p.h / 2.0));
        let mirror = Affine::translate((p.w / 2.0, p.h / 2.0))
            * Affine::scale_non_uniform(
                if p.flip_h { -1.0 } else { 1.0 },
                if p.flip_v { -1.0 } else { 1.0 },
            )
            * Affine::translate((-p.w / 2.0, -p.h / 2.0));
        let mut put = |ops: Vec<Op>, m: Affine| out.extend(ops.into_iter().map(|o| moved(o, m)));
        match &*e.name {
            "grpSp" => {
                let inner = xfrm.and_then(|x| {
                    let (o, s) = (x.kid("chOff")?, x.kid("chExt")?);
                    Some(Place {
                        x: o.num("x")? / EMU,
                        y: o.num("y")? / EMU,
                        w: s.num("cx")? / EMU,
                        h: s.num("cy")? / EMU,
                        ..Place::default()
                    })
                });
                let inner = inner
                    .filter(|i| i.w > 0.0 || i.h > 0.0)
                    .unwrap_or(Place { turn: 0.0, ..own });
                let mut look = look.clone();
                if let Some(f) = look.fill(props, self.kit) {
                    look.group = Some(f);
                }
                let mut ops = Vec::new();
                for k in &e.kids {
                    self.one(k, Some((&p, &inner)), None, &look, &mut ops);
                }
                put(ops, spin);
            }
            "sp" | "cxnSp" | "pic" => {
                let style = e.kid("style");
                let o = draw::outline(props, p.w, p.h);
                let fill = if e.is("pic") {
                    let holder = e.kid("blipFill").map(|b| {
                        let n = super::xml::Node {
                            name: "blipFill".into(),
                            ..(**b).clone()
                        };
                        El::from(super::xml::Node {
                            kids: vec![El::new(n)],
                            ..Default::default()
                        })
                    });
                    holder
                        .and_then(|h| look.fill(&h, self.kit))
                        .unwrap_or(Fill::None)
                } else {
                    look.shape_fill(props, style, self.kit)
                };
                let line = look.shape_line(props, style, self.kit);
                let flat = Place {
                    x: 0.0,
                    y: 0.0,
                    w: p.w,
                    h: p.h,
                    ..Place::default()
                };
                if let Some(s) = look
                    .shadow(props, style)
                    .filter(|_| !matches!(fill, Fill::None))
                {
                    put(shadow(&o, &s), spin * mirror);
                }
                let mut svg = draw::paint(&o, &flat, &fill, line.as_ref(), None, self.kit);
                for (i, (data, _)) in self.kit.pics.list.iter().enumerate() {
                    let mark = format!(r#"data-p="{i}""#);
                    if svg.contains(&mark) {
                        svg = svg.replace(&mark, &format!(r#"href="{data}""#));
                    }
                }
                put(from_svg(&svg), spin * mirror);
                if e.is("pic") && matches!(fill, Fill::None) && super::shapes::names_picture(e) {
                    put(missing(t!("图片未显示"), p.w, p.h), spin);
                }
                if let Some(t) = e.kid("txBody") {
                    let room = [o.text[0], o.text[1], o.text[2], o.text[3]];
                    let ops = words(t, style, p.w, p.h, room, look);
                    let turned = if p.flip_v {
                        Affine::rotate_about(std::f64::consts::PI, Point::new(p.w / 2.0, p.h / 2.0))
                    } else {
                        Affine::IDENTITY
                    };
                    put(ops, spin * turned);
                }
            }
            "graphicFrame" => {
                let Some(data) = e.down("graphic/graphicData") else {
                    return;
                };
                let chart = data
                    .kid("chart")
                    .and_then(|c| c.at("r:id"))
                    .and_then(|id| look.rels.target(id))
                    .map(str::to_owned);
                if let Some(path) = chart {
                    let svg = super::chart::from_part(&path, p.w, p.h, look, self.kit);
                    if svg.starts_with("<svg") {
                        put(from_svg(&svg), spin);
                    } else {
                        let note = super::xml::parse(&svg)
                            .map(|e| e.words())
                            .unwrap_or_default();
                        put(missing(&note, p.w, p.h), spin);
                    }
                } else if let Some(ids) = data.kid("relIds") {
                    self.smart_art(ids, &p, look, out, spin);
                }
            }
            _ => {}
        }
    }

    /// SmartArt：用 Office 存盘时画好的那一份。
    fn smart_art(&mut self, ids: &El, p: &Place, look: &Look<'_>, out: &mut Vec<Op>, spin: Affine) {
        let found = (|| {
            let pkg = self.kit.pkg.as_ref()?;
            let data = look.rels.target(ids.at("r:dm")?)?;
            let path = pkg
                .xml(data)
                .and_then(|x| {
                    look.rels
                        .target(x.find("dataModelExt")?.at("relId")?)
                        .map(str::to_owned)
                })
                .unwrap_or_else(|| data.replace("/data", "/drawing"));
            Some((pkg.xml(&path)?, pkg.rels(&path)))
        })();
        let Some((x, rels)) = found else {
            out.extend(
                missing(t!("SmartArt（文件不含预览图形）"), p.w, p.h)
                    .into_iter()
                    .map(|o| moved(o, spin)),
            );
            return;
        };
        let look = Look {
            rels: &rels,
            ..look.clone()
        };
        let mut ops = Vec::new();
        for k in x.kid("spTree").iter().flat_map(|t| &t.kids) {
            self.one(k, None, None, &look, &mut ops);
        }
        out.extend(ops.into_iter().map(|o| moved(o, spin)));
    }
}

fn hidden(e: &El) -> bool {
    e.kids
        .iter()
        .filter(|k| k.name.starts_with("nv"))
        .any(|n| n.kid("cNvPr").and_then(|c| c.flag("hidden")) == Some(true))
}

/// 画不出来的东西，留个框说明。
pub fn missing(note: &str, w: f64, h: f64) -> Vec<Op> {
    let gray = [140, 140, 140, 255];
    let r = Rect::new(0.4, 0.4, (w - 0.4).max(1.0), (h - 0.4).max(1.0));
    let mut out = vec![Op::Stroke {
        path: r.to_path(0.1),
        stroke: Stroke::new(0.75).with_dashes(0.0, [3.0, 2.0]),
        paint: Paint::Solid(gray),
    }];
    let l = setter().plain(note, &Ink::new(9.0).color(gray));
    let (x, y) = ((w as f32 - l.width) / 2.0, h as f32 / 2.0 + 3.0);
    out.extend(marks_to_ops(shifted(l.marks, x, y).collect()));
    out
}

/// 阴影：一圈圈描边叠出软边。
fn shadow(o: &super::geometry::Outline, s: &Shadow) -> Vec<Op> {
    const RINGS: usize = 6;
    let mut path = BezPath::new();
    for p in o.pieces.iter().take(1) {
        path.extend(BezPath::from_svg(&p.d).unwrap_or_default());
    }
    path.apply_affine(Affine::translate(s.at));
    let c = s.color.to_bytes();
    if s.blur < 0.3 {
        return vec![Op::Fill {
            path,
            even_odd: true,
            paint: Paint::Solid(c),
        }];
    }
    let faint = 1.0 - (1.0 - f64::from(c[3]) / 255.0).powf(1.0 / RINGS as f64);
    let ink = Paint::Solid([c[0], c[1], c[2], (faint * 255.0).round().max(1.0) as u8]);
    let mut out = Vec::new();
    for i in 0..RINGS {
        let w = s.blur * 2.4 * (i as f64 + 0.5) / RINGS as f64;
        out.push(Op::Stroke {
            path: path.clone(),
            stroke: Stroke::new(w).with_join(kurbo::Join::Round),
            paint: ink.clone(),
        });
    }
    out.push(Op::Fill {
        path,
        even_odd: true,
        paint: Paint::Solid(c),
    });
    out
}

// ---- 文字 ----

/// 形状里的文字：分段、对齐、项目符号、自动换行。
fn words(tx: &El, style: Option<&El>, w: f64, h: f64, shape: [f64; 4], look: &Look<'_>) -> Vec<Op> {
    if tx.words().trim().is_empty() {
        return Vec::new();
    }
    let empty = El::default();
    let body = tx.kid("bodyPr").unwrap_or(&empty);
    let inset = |k: &str, d: f64| body.num(k).unwrap_or(d) / EMU;
    let scale = body
        .kid("normAutofit")
        .and_then(|a| a.num("fontScale"))
        .map_or(1.0, |s| s / 100_000.0);
    let upright = body.at("vert").unwrap_or("horz");
    let turn = match upright {
        "vert" | "eaVert" | "wordArtVert" => 90.0,
        "vert270" => -90.0,
        _ => 0.0f64,
    };
    let (bw, bh) = if turn == 0.0 { (w, h) } else { (h, w) };
    let shape = if turn == 0.0 { shape } else { [0.0; 4] };
    let (l, t) = (
        shape[0] + inset("lIns", 91440.0),
        shape[1] + inset("tIns", 45720.0),
    );
    let (r, b) = (
        shape[2] + inset("rIns", 91440.0),
        shape[3] + inset("bIns", 45720.0),
    );
    let room = (bw - l - r).max(4.0);
    let wraps = body.at("wrap") != Some("none");
    let color = style
        .and_then(|s| s.kid("fontRef"))
        .and_then(|f| look.color_in(f));
    let major = style
        .and_then(|s| s.kid("fontRef"))
        .and_then(|f| f.at("idx"))
        == Some("major");
    let base = Base {
        list: tx.kid("lstStyle"),
        color,
        major,
        scale,
    };

    let mut set = setter();
    let mut lines: Vec<(Line, f64, f64)> = Vec::new();
    let mut y = 0.0;
    let mut count: [u32; 9] = [0; 9];
    let mut first = true;
    for p in tx.all("p") {
        let pp = p.kid("pPr");
        let level = pp.and_then(|p| p.num("lvl")).unwrap_or(0.0).clamp(0.0, 8.0) as usize;
        let chain: Vec<&El> = pp.into_iter().chain(base.level(level)).collect();
        let get = |k: &str| chain.iter().find_map(|c| c.at(k));
        let kid = |k: &str| chain.iter().find_map(|c| c.kid(k));
        let mut text = String::new();
        let mut spans: Vec<(std::ops::Range<usize>, Ink)> = Vec::new();
        for run in &p.kids {
            let s = match &*run.name {
                "r" | "fld" => run.kid("t").map(|t| t.words()).unwrap_or_default(),
                "br" => "\n".to_owned(),
                _ => continue,
            };
            let at = text.len();
            text.push_str(&s);
            spans.push((at..text.len(), base.ink(run.kid("rPr"), &chain, look)));
        }
        let end = base.ink(p.kid("endParaRPr"), &chain, look);
        let size = spans.first().map_or(end.size, |s| s.1.size);
        let gap = |k: &str| {
            kid(k).map_or(0.0, |g| {
                g.kid("spcPts")
                    .and_then(|p| p.num("val"))
                    .map(|v| v / 100.0)
                    .or_else(|| {
                        g.kid("spcPct")
                            .and_then(|p| p.num("val"))
                            .map(|v| v / 100_000.0 * f64::from(size) * 1.2)
                    })
                    .unwrap_or(0.0)
            })
        };
        if !first {
            y += gap("spcBef");
        }
        first = false;
        let tight = kid("lnSpc")
            .and_then(|s| s.kid("spcPct"))
            .and_then(|p| p.num("val"))
            .map(|v| v / 100_000.0);
        let exact = kid("lnSpc")
            .and_then(|s| s.kid("spcPts"))
            .and_then(|p| p.num("val"))
            .map(|v| v / 100.0);
        let num = |k: &str| get(k).and_then(super::xml::number).unwrap_or(0.0) / EMU;
        let (left, hang) = (num("marL"), num("indent"));
        let align = match get("algn") {
            Some("ctr") => Align::Center,
            Some("r") => Align::Right,
            Some("just" | "dist") => Align::Justify,
            _ => Align::Left,
        };
        // 项目符号。
        let mark = if text.trim().is_empty() {
            None
        } else if let Some(c) = kid("buChar") {
            c.at("char").map(str::to_owned)
        } else if let Some(n) = kid("buAutoNum") {
            count[level] += 1;
            Some(super::numbers::slide_count(
                i64::from(count[level]) - 1 + n.num("startAt").unwrap_or(1.0) as i64,
                n.at("type").unwrap_or("arabicPeriod"),
            ))
        } else {
            count[level] = 0;
            None
        };
        if text.is_empty() {
            text.push('\u{200b}');
            spans.push((0..text.len(), end));
        }
        let setting = Setting {
            width: wraps.then_some((room - left).max(4.0) as f32),
            first: if mark.is_none() { hang as f32 } else { 0.0 },
            align: if wraps { align } else { Align::Left },
            room: None,
            letters: false,
        };
        for (i, l) in set
            .lines(&text, &spans, &[], &setting)
            .into_iter()
            .enumerate()
        {
            let own = f64::from(l.ascent + l.descent + l.leading);
            let step = exact.unwrap_or(own * tight.unwrap_or(1.0));
            let x = left
                + match (wraps, align) {
                    (false, Align::Center) => (room - f64::from(l.width)) / 2.0,
                    (false, Align::Right) => room - f64::from(l.width),
                    _ => 0.0,
                };
            let base_y = y + (step - f64::from(l.ascent + l.descent)) / 2.0 + f64::from(l.ascent);
            if let (0, Some(m)) = (i, &mark) {
                let m = set.plain(m, &spans[0].1);
                lines.push((m, left + hang.min(0.0), base_y));
            }
            lines.push((l, x, base_y));
            y += step;
        }
        y += gap("spcAft");
    }
    drop(set);
    let free = bh - t - b - y;
    let top = t + match body.at("anchor") {
        Some("ctr") => free / 2.0,
        Some("b") => free,
        _ => 0.0,
    };
    let marks: Vec<Mark> = lines
        .into_iter()
        .flat_map(|(line, x, y)| shifted(line.marks, (l + x) as f32, (top + y) as f32))
        .collect();
    let ops = marks_to_ops(marks);
    if turn == 0.0 {
        return ops;
    }
    let m = Affine::translate((w / 2.0, h / 2.0))
        * Affine::rotate(turn.to_radians())
        * Affine::translate((-bw / 2.0, -bh / 2.0));
    ops.into_iter().map(|o| moved(o, m)).collect()
}

struct Base<'a> {
    list: Option<&'a El>,
    color: Option<Color>,
    major: bool,
    scale: f64,
}

impl<'a> Base<'a> {
    fn level(&self, n: usize) -> impl Iterator<Item = &'a El> {
        self.list
            .and_then(|l| l.kid(&format!("lvl{}pPr", n + 1)))
            .into_iter()
    }

    fn ink(&self, own: Option<&'a El>, para: &[&'a El], look: &Look<'_>) -> Ink {
        let chain: Vec<&El> = own
            .into_iter()
            .chain(para.iter().filter_map(|p| p.kid("defRPr")))
            .collect();
        let get = |k: &str| chain.iter().find_map(|c| c.at(k));
        let on = |k: &str| get(k).is_some_and(truth);
        let name = |k: &str| {
            let n = chain
                .iter()
                .find_map(|c| c.kid(k)?.at("typeface"))
                .unwrap_or("");
            let fonts = if self.major || n.starts_with("+mj") {
                &look.theme.major
            } else {
                &look.theme.minor
            };
            if n.is_empty() || n.starts_with('+') {
                if k == "ea" {
                    fonts.eastern("").to_owned()
                } else {
                    fonts.latin.clone()
                }
            } else {
                n.to_owned()
            }
        };
        let mut ink = Ink::new(
            (get("sz").and_then(super::xml::number).unwrap_or(1100.0) / 100.0 * self.scale) as f32,
        );
        let list = |n: String| -> Option<std::sync::Arc<str>> {
            (!n.is_empty()).then(|| {
                n.split(',')
                    .map(quoted)
                    .collect::<Vec<_>>()
                    .join(",")
                    .into()
            })
        };
        ink.latin = list(name("latin")).unwrap_or(ink.latin);
        ink.east = list(name("ea")).unwrap_or(ink.east);
        ink.italic = on("i");
        ink.weight = if on("b") { 700.0 } else { 400.0 };
        ink.underline = get("u").is_some_and(|u| u != "none");
        ink.strike = get("strike").is_some_and(|u| u != "noStrike");
        let shift = get("baseline").and_then(super::xml::number).unwrap_or(0.0) / 100_000.0;
        if shift != 0.0 {
            ink.shift = -(shift as f32) * ink.size;
            ink.size *= 0.66;
        }
        let own = chain.iter().find_map(|c| {
            c.kids
                .iter()
                .find(|k| k.is("solidFill"))
                .and_then(|f| look.color_in(f))
        });
        ink.color = own
            .or(self.color)
            .or_else(|| look.scheme("tx1"))
            .unwrap_or(Color::BLACK)
            .to_bytes();
        ink
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn svg_becomes_ops_with_text() {
        let svg = r##"<svg class="g ch" width="100pt" height="50pt" viewBox="0 0 100 50"><path d="M0 0H100V50H0Z" fill="#ff0000"/><text x="50" y="25" font-size="10" text-anchor="middle" fill="#0000ff" font-family="'Arial'">字 A</text></svg>"##;
        let ops = from_svg(svg);
        let Some(Op::Fill {
            path,
            paint: Paint::Solid(c),
            ..
        }) = ops.first()
        else {
            panic!("no fill")
        };
        assert_eq!((path.bounding_box().width(), *c), (100.0, [255, 0, 0, 255]));
        let text = ops.iter().skip(1).any(|o| matches!(o, Op::Fill { paint: Paint::Solid([0, 0, 255, 255]), path, .. } if (path.bounding_box().center().x - 50.0).abs() < 8.0));
        assert!(text);
    }
}
