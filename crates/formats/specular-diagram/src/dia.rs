//! Dia's diagrams (`.dia`): XML, often in gzip. Layers of objects, each of a type with named
//! attributes; places and sizes in centimetres. Drawn: the standard shapes and lines, flow
//! charts, UML and entity diagrams; an object of another library is its box with its text, and
//! counted.

use std::borrow::Cow;
use std::sync::Arc;

use specular_drawpage::kurbo::Vec2;
use specular_drawpage::xml::{self, attr, roxmltree::Node};
use specular_drawpage::{Affine, HAlign, Image, ImageDecoder, Point, Rect, Rgba, Shape, VAlign};

use crate::pen::{Bend, Font, Ink, Pen, Tip, measure, middle};
use crate::{Diagram, Error, MAX_ELEMENTS, colour};

const BLACK: Rgba = [0, 0, 0, 255];
const WHITE: Rgba = [255, 255, 255, 255];
/// Points in a centimetre.
const CM: f64 = 72.0 / 2.54;
/// Letters are this much of the height a file gives them.
const LETTER: f64 = 0.8;
const MAX_XML: usize = 256 << 20;

/// The XML of a file that may be packed.
fn unpacked(d: &[u8], head: bool) -> Option<Cow<'_, [u8]>> {
    if !d.starts_with(&[0x1f, 0x8b]) {
        return Some(d.into());
    }
    let b = if head {
        specular_png::inflate_gzip_prefix(d, 1024)
    } else {
        specular_png::inflate_gzip(d, MAX_XML)
    };
    Some(b.ok()?.into())
}

pub fn is_dia(d: &[u8]) -> bool {
    let Some(b) = unpacked(d, true) else {
        return false;
    };
    let h = String::from_utf8_lossy(&b[..b.len().min(1024)]);
    h.contains("<dia:diagram") || h.contains("lysator.liu.se/~alla/dia")
}

/// Where a file shown beside its text is: `None` when it is not there.
pub type Beside<'a> = &'a dyn Fn(&str) -> Option<Vec<u8>>;

/// The pictures of a diagram: in it, or files in its folder.
struct Pictures<'a> {
    decoder: Option<ImageDecoder>,
    beside: Beside<'a>,
}

impl Pictures<'_> {
    fn of(&self, o: Of) -> Option<Arc<Image>> {
        let own = o.parts("pixbuf").next().map(|p| {
            let data = p.all("data").next().map(xml::all_text);
            crate::base64(&data.unwrap_or_default())
        });
        let bytes = own.flatten().or_else(|| {
            // Often written with the folder of another computer.
            let name = o.text("file");
            let name = name.rsplit(['/', '\\']).next().unwrap_or("").trim();
            (!name.is_empty()).then(|| (self.beside)(name)).flatten()
        })?;
        Image::decode(self.decoder.as_ref()?, &bytes).map(Arc::new)
    }
}

/// Reads one of Dia's files as one page; `beside` gives the bytes of a file in its folder.
pub fn open_dia(d: &[u8], images: Option<ImageDecoder>, beside: Beside) -> Result<Diagram, Error> {
    let bad = |s: &str| Error::Malformed(s.to_owned());
    let b = unpacked(d, false).ok_or_else(|| bad("its gzip data is damaged"))?;
    let text = xml::text_of(&b).ok_or_else(|| bad("not text"))?;
    let doc = xml::parse(&text).map_err(|e| bad(&e.to_string()))?;
    let root = doc.root_element();
    if root.tag_name().name() != "diagram" {
        return Err(bad("not a diagram"));
    }
    let mut out = Diagram {
        pages: Vec::new(),
        shapes: 0,
        connectors: 0,
        missing_pictures: 0,
        approximated: 0,
    };
    let mut pen = Pen::new();
    let mut left = MAX_ELEMENTS;
    let pictures = Pictures {
        decoder: images,
        beside,
    };
    for l in xml::children(root, "layer") {
        if attr(l, "visible") != Some("false") {
            group(&mut pen, l, &mut out, &pictures, (&mut left, 0));
        }
    }
    let of = xml::child(root, "diagramdata").and_then(|d| Of(d).colour("background"));
    out.pages.push(pen.page("", of.unwrap_or(WHITE)));
    Ok(out)
}

fn group(
    pen: &mut Pen,
    n: Node,
    out: &mut Diagram,
    pictures: &Pictures,
    (left, deep): (&mut usize, usize),
) {
    for o in n.children().filter(Node::is_element) {
        if *left == 0 {
            return;
        }
        match o.tag_name().name() {
            "group" if deep < 60 => group(pen, o, out, pictures, (left, deep + 1)),
            "object" => {
                *left -= 1;
                object(pen, Of(o), attr(o, "type").unwrap_or(""), out, pictures);
            }
            _ => {}
        }
    }
}

/// The attributes of an object or of a part of one.
#[derive(Clone, Copy)]
struct Of<'a, 'i>(Node<'a, 'i>);

fn numbers(s: &str) -> Vec<f64> {
    let all = s
        .split([',', ';'])
        .filter_map(|v| v.trim().parse::<f64>().ok());
    all.filter(|v| v.is_finite() && v.abs() < 1e6)
        .map(|v| v * CM)
        .collect()
}

impl<'a, 'i> Of<'a, 'i> {
    fn all(self, name: &str) -> impl Iterator<Item = Node<'a, 'i>> {
        let own = xml::children(self.0, "attribute").find(|a| attr(*a, "name") == Some(name));
        let kids = own.map(|a| a.children().filter(Node::is_element).collect::<Vec<_>>());
        kids.unwrap_or_default().into_iter()
    }

    fn val(self, name: &str) -> Option<&'a str> {
        let n = self.all(name).next()?;
        n.attributes()
            .find(|a| a.name() == "val")
            .map(|a| a.value())
    }

    /// Without its unit.
    fn plain(self, name: &str) -> Option<f64> {
        let v = self.val(name)?.trim().parse::<f64>().ok()?;
        (v.is_finite() && v.abs() < 1e6).then_some(v)
    }

    fn long(self, name: &str) -> Option<f64> {
        self.plain(name).map(|v| v * CM)
    }

    fn yes(self, name: &str) -> bool {
        self.val(name) == Some("true")
    }

    /// `#rrggbb` or `#rrggbbaa`.
    fn colour(self, name: &str) -> Option<Rgba> {
        colour(self.val(name)?)
    }

    fn points(self, name: &str) -> Vec<Point> {
        self.all(name)
            .filter_map(|p| attr(p, "val"))
            .flat_map(|v| {
                let n = numbers(v);
                n.chunks_exact(2)
                    .map(|p| Point::new(p[0], p[1]))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// Between its number signs.
    fn text(self, name: &str) -> String {
        let s = self.all(name).next().map(xml::all_text).unwrap_or_default();
        let s = s.trim();
        let s = s.strip_prefix('#').unwrap_or(s);
        s.strip_suffix('#').unwrap_or(s).to_owned()
    }

    fn parts(self, name: &str) -> impl Iterator<Item = Of<'a, 'i>> {
        self.all(name)
            .filter(|c| c.tag_name().name() == "composite")
            .map(Of)
    }

    fn font(self, name: &str, size: f64, colour: Rgba) -> Font {
        let own = self.all(name).next();
        let family = own.and_then(|f| attr(f, "name").or_else(|| attr(f, "family")));
        let family = match family.unwrap_or("sans") {
            "sans" => "Arial",
            "monospace" => "monospace",
            f => f,
        };
        let style = own
            .and_then(|f| attr(f, "style")?.parse::<u32>().ok())
            .unwrap_or(0);
        let mut f = Font::new(family, size * LETTER, colour);
        // The slant in bits two and three, the weight above them.
        f.italic = style & 12 != 0;
        f.bold = matches!(style >> 4 & 7, 4..=6);
        f
    }

    fn corner(self) -> Option<Rect> {
        let at = self.points("elem_corner").first().copied()?;
        let size = (self.long("elem_width")?, self.long("elem_height")?);
        Some(Rect::from_origin_size(
            at,
            (size.0.max(0.0), size.1.max(0.0)),
        ))
    }

    fn ink(self) -> Ink {
        let line = [
            "border_color",
            "line_color",
            "line_colour",
            "color",
            "fg_color",
        ];
        let line = line.iter().find_map(|k| self.colour(k)).unwrap_or(BLACK);
        let width = ["border_width", "line_width"]
            .iter()
            .find_map(|k| self.long(k));
        let width = width.unwrap_or(0.1 * CM).clamp(0.3, 500.0);
        let on = !matches!(self.val("show_background"), Some("false"));
        let fill = ["inner_color", "fill_color", "fill_colour"];
        let fill = fill.iter().find_map(|k| self.colour(k)).unwrap_or(WHITE);
        let ink = Ink::new(on.then_some(fill), line, width);
        self.dashed(ink)
    }

    fn dashed(self, ink: Ink) -> Ink {
        let l = ["dashlength", "dash_length"]
            .iter()
            .find_map(|k| self.long(k));
        // In newer files right behind the kind of line.
        let l = l.or_else(|| {
            let own = self.all("line_style").nth(1)?;
            Some(attr(own, "val")?.parse::<f64>().ok()? * CM)
        });
        let l = l.unwrap_or(CM).clamp(0.5, 1e4);
        let dot = l * 0.1;
        match self.plain("line_style").map(|v| v as i64) {
            Some(1) => ink.dashed(&[l, l]),
            Some(2) => ink.dashed(&[l, l * 0.45, dot, l * 0.45]),
            Some(3) => {
                let g = l * 0.8 / 3.0;
                ink.dashed(&[l, g, dot, g, dot, g])
            }
            Some(4) => ink.dashed(&[dot, dot]),
            _ => ink,
        }
    }

    fn tips(self) -> [Tip; 2] {
        ["start", "end"].map(|e| {
            let long = self.long(&format!("{e}_arrow_length")).unwrap_or(0.5 * CM);
            arrow(self.plain(&format!("{e}_arrow"))? as i64, long)
        })
    }
}

fn arrow(kind: i64, long: f64) -> Tip {
    let (name, long, full) = match kind {
        1 => ("open", long, true),
        2 | 12 | 23 => ("block", long, false),
        3 => ("block", long, true),
        4 => ("diamondThin", long * 1.4, false),
        5 | 25 => ("diamondThin", long * 1.4, true),
        6 => ("openAsync", long, true),
        7 | 18 => ("dash", long, true),
        8 | 13 | 27 => ("oval", long, true),
        9 | 15 => ("oval", long, false),
        10 => ("doubleBlock", long, false),
        11 => ("doubleBlock", long, true),
        14 => ("baseDash", long, true),
        16 => ("box", long, true),
        17 => ("box", long, false),
        20 => ("ERmany", long, true),
        21 => ("cross", long, true),
        22 => ("classic", long, true),
        24 | 26 => ("halfCircle", long / 2.0, true),
        28 => ("ERoneToMany", long, true),
        29 => ("ERzeroToMany", long * 0.7, true),
        30 => ("ERzeroToOne", long * 0.7, true),
        31 => ("ERmandOne", long, true),
        32 => ("dash", long, true),
        _ => return None,
    };
    Some((name, long, full))
}

/// Text kept as a part of an object: where its first line stands, and how.
fn lines(pen: &mut Pen, o: Of, name: &str) {
    let Some(t) = o.parts(name).next() else {
        return;
    };
    let text = t.text("string");
    let Some(at) = t.points("pos").first().copied() else {
        return;
    };
    let size = t.long("height").unwrap_or(0.8 * CM);
    let font = t.font("font", size, t.colour("color").unwrap_or(BLACK));
    for (i, l) in text.split('\n').enumerate() {
        // Its place is that of the foot of the letters.
        let y = at.y + i as f64 * size - size;
        let wide = measure(l, &font, 1e5).0 + 2.0;
        let (x, how) = match t.plain("alignment").map(|v| v as i64) {
            Some(1) => (at.x - wide / 2.0, HAlign::Centre),
            Some(2) => (at.x - wide, HAlign::Right),
            _ => (at.x, HAlign::Left),
        };
        let r = Rect::new(x, y, x + wide, y + size * 1.2);
        pen.text(l, r, &font, (how, VAlign::Bottom), Affine::IDENTITY, false);
    }
}

fn flow(name: &str) -> Option<(&'static str, &'static str)> {
    Some(match name {
        "Box" => ("rect", ""),
        "Diamond" | "Decision" => ("rhombus", ""),
        "Ellipse" | "On Page Connector" | "Connector" => ("ellipse", ""),
        "Parallelogram" => ("parallelogram", "size=0.2"),
        "Terminal" | "Terminal Interrupt" => ("terminator", ""),
        "Document" => ("document", "size=0.2"),
        "Display" => ("display", ""),
        "Delay" => ("delay", ""),
        "Magnetic Disk" | "Magnetic Drum" => ("cylinder3", "size=8"),
        "Preparation" => ("hexagon", "size=0.15"),
        "Manual Input" => ("manualInput", ""),
        "Manual Operation" => ("trapezoid", ""),
        "Off Page Connector" => ("offPageConnector", ""),
        "Or" => ("orEllipse", ""),
        "Summing Junction" => ("sumEllipse", ""),
        "Sort" => ("sortShape", ""),
        "Collate" => ("collate", ""),
        "Merge" => ("down", ""),
        "Extract" => ("up", ""),
        "Punched Card" => ("card", "size=12"),
        "Punched Tape" => ("tape", ""),
        "Predefined Process" => ("process", ""),
        "Internal Storage" => ("internalStorage", ""),
        "Data Source" => ("dataStorage", ""),
        _ => return None,
    })
}

fn object(pen: &mut Pen, o: Of, kind: &str, out: &mut Diagram, pictures: &Pictures) {
    let still = Affine::IDENTITY;
    let ink = o.ink();
    let ways = [
        "orth_points",
        "poly_points",
        "bez_points",
        "conn_endpoints",
        "endpoints",
    ];
    let way = ways
        .iter()
        .map(|k| (*k, o.points(k)))
        .find(|w| w.1.len() > 1);
    if let Some((key, pts)) = way {
        let shut = matches!(kind, "Standard - Polygon" | "Standard - Beziergon");
        if shut {
            out.shapes += 1;
            let mut run = pts;
            let bend = if key == "bez_points" {
                Bend::Cubic
            } else {
                Bend::Straight
            };
            if bend == Bend::Cubic && run.len() % 3 == 0 {
                run.push(run[0]);
            }
            if bend == Bend::Straight || run.len() % 3 == 1 {
                let mut p = crate::pen::way(&run, bend);
                p.close_path();
                pen.draw(p, &ink);
            }
            return;
        }
        out.connectors += 1;
        let round = o.long("corner_radius").filter(|r| *r > 0.0);
        let bend = match key {
            "bez_points" => Bend::Cubic,
            _ => round.map_or(Bend::Straight, Bend::Round),
        };
        let line = Ink { fill: None, ..ink };
        link(pen, o, kind, &pts, bend, &line);
        return;
    }
    let Some(r) = o.corner() else {
        // Words alone.
        if kind == "Standard - Text" {
            out.shapes += 1;
            lines(pen, o, "text");
        } else if let [a, b] = o.points("obj_bb")[..] {
            out.shapes += 1;
            out.approximated += 1;
            pen.rect(Rect::from_points(a, b), 0.0, &Ink { fill: None, ..ink });
            lines(pen, o, "text");
        }
        return;
    };
    out.shapes += 1;
    let (lib, name) = kind.split_once(" - ").unwrap_or(("", kind));
    let mut round = o.long("corner_radius").unwrap_or(0.0);
    match (lib, name) {
        ("Standard" | "Flowchart", "Box") => pen.rect(r, round, &ink),
        ("Standard", "Image") => {
            let turn = o.plain("angle").unwrap_or(0.0).to_radians();
            let turn = Affine::rotate_about(turn, r.center());
            match pictures.of(o) {
                Some(image) => {
                    pen.picture(&image, r, turn, 1.0);
                    if o.yes("draw_border") {
                        pen.draw(turn * r.to_path(0.1), &Ink { fill: None, ..ink });
                    }
                }
                None => {
                    out.missing_pictures += 1;
                    let ink = Ink::new(None, [160, 160, 160, 255], 0.75);
                    pen.rect(r, 0.0, &ink.dashed(&[4.0, 3.0]));
                }
            }
        }
        ("Standard", _) if name == "Ellipse" => {
            pen.known("ellipse", "", r, still, &ink);
        }
        ("Flowchart", _) if flow(name).is_some() => {
            let (shape, style) = flow(name).unwrap_or_default();
            pen.known(shape, style, r, still, &ink);
        }
        ("UML", "Class") => return class(pen, o, r, &ink),
        ("UML", "Note") => {
            pen.known("note", "size=14", r, still, &ink);
        }
        ("UML", "Usecase") => {
            pen.known("ellipse", "", r, still, &ink);
        }
        ("UML", "Actor") => {
            pen.known(
                "umlActor",
                "",
                r,
                still,
                &Ink {
                    fill: None,
                    ..ink.clone()
                },
            );
        }
        ("UML", "SmallPackage" | "LargePackage") => {
            pen.known(
                "folder",
                "tabWidth=40;tabHeight=14;tabPosition=left",
                r,
                still,
                &ink,
            );
            if name == "LargePackage" {
                let font = o.font("font", 0.8 * CM, BLACK);
                let at = Rect::new(r.x0 + 4.0, r.y0 + 16.0, r.x1, r.y0 + 17.0);
                let own = o.text("name");
                pen.text(&own, at, &font, (HAlign::Left, VAlign::Top), still, false);
            }
        }
        ("UML", "Component") => {
            pen.known("module", "", r, still, &ink);
        }
        ("UML", "Node") => {
            pen.known("cube", "size=10", r, still, &ink);
        }
        ("UML", "State" | "Activity") => pen.rect(r, 0.5 * CM, &ink),
        ("UML", "State Term") => {
            pen.known(
                "ellipse",
                "",
                r,
                still,
                &Ink {
                    fill: Some(ink.line.unwrap_or(BLACK)),
                    ..ink.clone()
                },
            );
            if o.yes("is_final") {
                let ring = Rect::from_center_size(r.center(), r.size() * 1.5);
                pen.known(
                    "ellipse",
                    "",
                    ring,
                    still,
                    &Ink {
                        fill: None,
                        ..ink.clone()
                    },
                );
            }
        }
        ("UML", "Branch") => {
            pen.known("rhombus", "", r, still, &ink);
        }
        ("UML", "Fork") => pen.rect(
            r,
            0.0,
            &Ink {
                fill: ink.line,
                ..ink.clone()
            },
        ),
        ("UML", "Objet" | "Object") => pen.rect(r, 0.0, &ink),
        ("ER", "Entity") => {
            pen.rect(r, 0.0, &ink);
            if o.yes("weak") {
                pen.rect(r.inset(-0.25 * CM), 0.0, &ink);
            }
        }
        ("ER", "Relationship") => {
            pen.known("rhombus", "", r, still, &ink);
        }
        ("ER", "Attribute") => {
            let ink = if o.yes("derived") {
                ink.clone().dashed(&[6.0, 6.0])
            } else {
                ink.clone()
            };
            pen.known("ellipse", "", r, still, &ink);
        }
        ("Database", "Table") => return table(pen, o, r, &ink),
        _ => {
            out.approximated += 1;
            round = round.min(6.0);
            pen.rect(r, round, &ink);
        }
    }
    // The text is a part with its own place, or only a name in the middle.
    if o.parts("text").next().is_some() {
        lines(pen, o, "text");
    } else if lib == "ER" {
        let size = o.long("font_height").unwrap_or(0.8 * CM);
        let mut font = o.font("font", size, BLACK);
        font.underline = o.yes("key") || o.yes("weak_key");
        let how = (HAlign::Centre, VAlign::Middle);
        pen.text(&o.text("name"), r, &font, how, still, false);
    }
}

/// A line of any kind, with what stands beside it.
fn link(pen: &mut Pen, o: Of, kind: &str, pts: &[Point], bend: Bend, ink: &Ink) {
    let big = 0.8 * CM;
    let mut tips = o.tips();
    let mut ink = ink.clone();
    match kind {
        "UML - Generalization" => tips = [Some(("block", big, false)), None],
        "UML - Realizes" => {
            tips = [Some(("block", big, false)), None];
            ink = ink.dashed(&[0.4 * CM, 0.4 * CM]);
        }
        "UML - Dependency" => {
            tips = [None, Some(("open", big * 0.7, true))];
            ink = ink.dashed(&[0.4 * CM, 0.4 * CM]);
        }
        "UML - Association" => {
            let ends: Vec<Of> = o.parts("ends").collect();
            let of = |e: usize| {
                let part = ends.get(e).copied();
                let points = part.is_some_and(|e| e.yes("arrow"));
                let kind = part.and_then(|e| e.plain("aggregate")).unwrap_or(0.0) as i64;
                // In newer files said once, for its first end or its second.
                let whole = o.plain("assoc_type").unwrap_or(0.0) as i64;
                let first = o.plain("direction").unwrap_or(0.0) as i64 != 2;
                let kind = if whole > 0 && first == (e == 0) {
                    whole
                } else {
                    kind
                };
                match kind {
                    1 => Some(("diamondThin", big * 1.5, false)),
                    2 => Some(("diamondThin", big * 1.5, true)),
                    _ => points.then_some(("open", big * 0.7, true)),
                }
            };
            tips = [of(0), of(1)];
        }
        "UML - Message" | "UML - Constraint" => tips[1] = Some(("open", big * 0.6, true)),
        "Database - Reference" => {}
        _ => {}
    }
    if kind == "Standard - Arc"
        && let ([a, b], Some(d)) = (pts, o.long("curve_distance"))
        && d.abs() > 0.01
    {
        // Through the point that far beside the middle.
        let v = *b - *a;
        let half = v.hypot() / 2.0;
        let side = Vec2::new(v.y, -v.x) / (half * 2.0).max(1e-9);
        let mid = a.midpoint(*b);
        let r = (half * half + d * d) / (2.0 * d);
        let c = mid + side * (d - r);
        let from = (*a - c).atan2();
        let to = (mid + side * d - c).atan2();
        let turn = (to - from + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU)
            - std::f64::consts::PI;
        let (n, rad) = (4, r.abs());
        let step = turn * 2.0 / f64::from(n);
        let k = 4.0 / 3.0 * (step / 4.0).tan() * rad;
        let at = |t: f64| c + Vec2::from_angle(t) * rad;
        let pull = |t: f64| Vec2::from_angle(t + std::f64::consts::FRAC_PI_2) * k;
        let mut run = vec![*a];
        for i in 0..n {
            let (s, e) = (from + step * f64::from(i), from + step * f64::from(i + 1));
            run.extend([at(s) + pull(s), at(e) - pull(e), at(e)]);
        }
        pen.line(&run, Bend::Cubic, &ink, tips);
        return;
    }
    pen.line(pts, bend, &ink, tips);
    let font = o.font(
        "text_font",
        0.8 * CM,
        o.colour("text_colour").unwrap_or(BLACK),
    );
    let name = ["name", "text"]
        .iter()
        .map(|k| o.text(k))
        .find(|t| !t.is_empty());
    let said = [o.text("stereotype")]
        .into_iter()
        .filter(|s| !s.is_empty())
        .map(|s| format!("\u{ab}{s}\u{bb}"))
        .chain(name)
        .collect::<Vec<_>>()
        .join("\n");
    let still = Affine::IDENTITY;
    if o.parts("text").next().is_some() {
        lines(pen, o, "text");
    } else if let Some((c, _)) = middle(pts).filter(|_| !said.is_empty()) {
        let size = measure(&said, &font, 1e5);
        let r = Rect::from_center_size((c.x, c.y - size.1 / 2.0 - 2.0), (size.0 + 2.0, size.1));
        pen.text(
            &said,
            r,
            &font,
            (HAlign::Centre, VAlign::Middle),
            still,
            false,
        );
    }
    // The roles and how many, at each end.
    let ends: Vec<Of> = o.parts("ends").collect();
    for (e, tag) in [(0, "a"), (1, "b")] {
        let (role, many) = match ends.get(e) {
            Some(p) => (p.text("role"), p.text("multiplicity")),
            None => (
                o.text(&format!("role_{tag}")),
                o.text(&format!("multipicity_{tag}")),
            ),
        };
        let words = [role, many]
            .into_iter()
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        if words.is_empty() {
            continue;
        }
        let (at, next) = if e == 0 {
            (pts[0], pts[1])
        } else {
            (pts[pts.len() - 1], pts[pts.len() - 2])
        };
        let size = measure(&words, &font, 1e5);
        let right = next.x >= at.x;
        let x = if right {
            at.x + 4.0
        } else {
            at.x - size.0 - 4.0
        };
        let y = if next.y > at.y + 0.01 {
            at.y + 2.0
        } else {
            at.y - size.1 - 2.0
        };
        let r = Rect::from_origin_size((x, y), (size.0 + 2.0, size.1));
        pen.text(&words, r, &font, (HAlign::Left, VAlign::Top), still, false);
    }
}

/// Parts of a box one below the other, each with a line above; `r` is what the file says of
/// its size, more when our letters need it.
fn sections(pen: &mut Pen, r: Rect, ink: &Ink, parts: &[(String, Font, HAlign)]) {
    const PAD: f64 = 3.0;
    let sizes: Vec<(f64, f64)> = parts.iter().map(|(t, f, _)| measure(t, f, 1e5)).collect();
    let high: f64 = sizes.iter().map(|s| s.1 + 2.0 * PAD).sum();
    let wide = sizes
        .iter()
        .map(|s| s.0 + 2.0 * PAD + 2.0)
        .fold(r.width(), f64::max);
    let all = Rect::from_origin_size(r.origin(), (wide, high.max(r.height())));
    pen.rect(all, 0.0, ink);
    let mut y = r.y0;
    for (i, ((t, f, h), s)) in parts.iter().zip(&sizes).enumerate() {
        if i > 0 {
            let line = [Point::new(all.x0, y), Point::new(all.x1, y)];
            pen.line(&line, Bend::Straight, ink, [None, None]);
        }
        let own = Rect::new(all.x0 + PAD, y + PAD, all.x1 - PAD, y + PAD + s.1);
        pen.text(t, own, f, (*h, VAlign::Top), Affine::IDENTITY, false);
        y += s.1 + 2.0 * PAD;
    }
}

fn class(pen: &mut Pen, o: Of, r: Rect, ink: &Ink) {
    let ink = Ink {
        width: ink.width.min(0.1 * CM),
        ..ink.clone()
    };
    let letters = o.colour("text_color").unwrap_or(BLACK);
    let font = |name: &str, usual: f64| {
        o.font(
            &format!("{name}_font"),
            o.long(&format!("{name}_font_height")).unwrap_or(usual * CM),
            letters,
        )
    };
    let mark = |p: Of| match p.plain("visibility").unwrap_or(0.0) as i64 {
        1 => '-',
        2 => '#',
        3 => ' ',
        _ => '+',
    };
    let mut name = o.text("name");
    let kind = o.text("stereotype");
    if !kind.is_empty() {
        name = format!("\u{ab}{kind}\u{bb}\n{name}");
    }
    let small = font("normal", 0.8);
    let mut parts = vec![(name, font("classname", 1.0), HAlign::Centre)];
    if o.val("visible_attributes") != Some("false") {
        let rows = o.parts("attributes").map(|a| {
            let mut s = format!("{}{}", mark(a), a.text("name"));
            for (k, sign) in [("type", ": "), ("value", " = ")] {
                let v = a.text(k);
                if !v.is_empty() {
                    s.push_str(sign);
                    s.push_str(&v);
                }
            }
            s
        });
        parts.push((
            rows.collect::<Vec<_>>().join("\n"),
            small.clone(),
            HAlign::Left,
        ));
    }
    if o.val("visible_operations") != Some("false") {
        let rows = o.parts("operations").map(|a| {
            let with = a.parts("parameters").map(|p| {
                let kind = p.text("type");
                if kind.is_empty() {
                    p.text("name")
                } else {
                    format!("{}: {kind}", p.text("name"))
                }
            });
            let with = with.collect::<Vec<_>>().join(", ");
            let back = a.text("type");
            let back = if back.is_empty() {
                back
            } else {
                format!(": {back}")
            };
            format!("{}{}({with}){back}", mark(a), a.text("name"))
        });
        parts.push((rows.collect::<Vec<_>>().join("\n"), small, HAlign::Left));
    }
    sections(pen, r, &ink, &parts);
}

fn table(pen: &mut Pen, o: Of, r: Rect, ink: &Ink) {
    let letters = o.colour("text_colour").unwrap_or(BLACK);
    let font = |name: &str, usual: f64| {
        o.font(
            &format!("{name}_font"),
            o.long(&format!("{name}_font_height")).unwrap_or(usual * CM),
            letters,
        )
    };
    let rows = o.parts("attributes").map(|a| {
        let sign = match (a.yes("primary_key"), a.yes("unique"), a.yes("nullable")) {
            (true, ..) => "# ",
            (_, true, _) => "~ ",
            (_, _, true) => "o ",
            _ => "* ",
        };
        format!("{sign}{}: {}", a.text("name"), a.text("type"))
    });
    let rows = rows.collect::<Vec<_>>().join("\n");
    let ink = Ink {
        width: ink.width.min(0.1 * CM),
        ..ink.clone()
    };
    let parts = [
        (o.text("name"), font("name", 0.7), HAlign::Centre),
        (rows, font("normal", 0.6), HAlign::Left),
    ];
    sections(pen, r, &ink, &parts);
}

#[cfg(test)]
mod tests {
    use super::*;
    use specular_drawpage::Op;

    #[test]
    fn pictures() {
        let one = |own: &str| {
            format!(
                r##"<dia:object type="Standard - Image"><dia:attribute name="elem_corner"><dia:point val="1,1"/></dia:attribute><dia:attribute name="elem_width"><dia:real val="2"/></dia:attribute><dia:attribute name="elem_height"><dia:real val="3"/></dia:attribute>{own}</dia:object>"##
            )
        };
        let file = |n: &str| {
            format!(
                r##"<dia:attribute name="file"><dia:string>#{n}#</dia:string></dia:attribute>"##
            )
        };
        // "hi" and "yo" stand for the bytes of pictures.
        let inside = r#"<dia:attribute name="pixbuf"><dia:composite type="pixbuf"><dia:attribute name="data"><dia:data>aG
k=</dia:data></dia:attribute></dia:composite></dia:attribute>"#;
        let x = format!(
            r#"<dia:diagram xmlns:dia="http://www.lysator.liu.se/~alla/dia/"><dia:layer name="a" visible="true">{}{}{}</dia:layer></dia:diagram>"#,
            one(&(file("") + inside)),
            one(&file("d:\\far\\there.png")),
            one(&file("gone.png")),
        );
        let decoder: ImageDecoder = Arc::new(|b| match b {
            b"hi" => Some((1, 1, vec![1; 4])),
            b"yo" => Some((1, 2, vec![2; 8])),
            _ => None,
        });
        let beside = |n: &str| (n == "there.png").then(|| b"yo".to_vec());
        let got = open_dia(x.as_bytes(), Some(decoder), &beside).unwrap();
        assert_eq!((got.shapes, got.missing_pictures), (3, 1));
        let sizes = got.pages[0].ops.iter().filter_map(|o| match o {
            Op::Image { image, .. } => Some((image.width, image.height)),
            _ => None,
        });
        assert_eq!(sizes.collect::<Vec<_>>(), [(1, 1), (1, 2)]);
    }

    #[test]
    fn a_diagram() {
        let d = include_bytes!("samples/bridge.dia");
        assert!(is_dia(d));
        let got = open_dia(d, None, &|_| None).unwrap();
        assert_eq!((got.shapes, got.connectors), (10, 5));
        // The router is of a library, the picture a file of its own.
        assert_eq!((got.approximated, got.missing_pictures), (1, 1));
        let words: Vec<&str> = got.pages[0]
            .ops
            .iter()
            .filter_map(|o| match o {
                Op::Text(t) => Some(&t.paragraphs),
                _ => None,
            })
            .flatten()
            .map(|p| &*p.runs[0].text)
            .collect();
        for t in [
            "Start",
            "here",
            "Good?",
            "\u{ab}thing\u{bb}",
            "Bridge",
            "-length: int = 0",
            "+cross(who: Person): bool",
            "spans",
            "way",
            "0..*",
            "River",
            "Under the bridge",
        ] {
            assert!(words.contains(&t), "{t} in {words:?}");
        }
        assert!(!words.contains(&"never"));
        // Eighteen centimetres or so.
        assert!(
            (500.0..650.0).contains(&got.pages[0].size.0),
            "{:?}",
            got.pages[0].size
        );
    }

    #[test]
    fn a_bow() {
        let x = "<dia:diagram xmlns:dia=\"http://www.lysator.liu.se/~alla/dia/\"><dia:layer>\
                 <dia:object type=\"Standard - Arc\"><dia:attribute name=\"conn_endpoints\">\
                 <dia:point val=\"0,0\"/><dia:point val=\"10,0\"/></dia:attribute>\
                 <dia:attribute name=\"curve_distance\"><dia:real val=\"2\"/></dia:attribute>\
                 </dia:object></dia:layer></dia:diagram>";
        let got = open_dia(x.as_bytes(), None, &|_| None).unwrap();
        let Op::Stroke { path, .. } = &got.pages[0].ops[0] else {
            panic!()
        };
        let b = path.bounding_box();
        assert!(
            (b.width() - 10.0 * CM).abs() < 0.5 && (b.height() - 2.0 * CM).abs() < 0.5,
            "{b:?}"
        );
        // Above, for it is to the left of the way.
        let end = path.elements()[0].end_point().unwrap();
        assert!((end.y - b.y1).abs() < 0.1);
    }

    #[test]
    fn odd_files_are_harmless() {
        let d = include_bytes!("samples/bridge.dia");
        let x = specular_png::inflate_gzip(d, 1 << 20).unwrap();
        for i in (0..x.len()).step_by(83) {
            let _ = open_dia(&x[..i], None, &|_| None);
            let mut b = x.clone();
            b[i] = b'9';
            let _ = open_dia(&b, None, &|_| None);
        }
        assert!(
            open_dia(&d[..200], None, &|_| None).is_err()
                && open_dia(b"", None, &|_| None).is_err()
                && !is_dia(b"<svg/>")
        );
    }
}
