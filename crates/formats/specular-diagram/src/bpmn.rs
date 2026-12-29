//! Business diagrams of the Object Management Group: processes (BPMN 2.0, `.bpmn`) and
//! decisions (DMN, `.dmn`). The drawing is kept beside the model: a `Shape` with its bounds
//! or an `Edge` with its way points names the element it stands for, whose kind decides how
//! it looks. Decision tables have no drawing; each is laid out as a page of its own.

use std::collections::HashMap;
use std::f64::consts::FRAC_PI_2;

use specular_drawpage::kurbo::{Circle, Vec2};
use specular_drawpage::xml::{self, attr, roxmltree::Node};
use specular_drawpage::{Affine, BezPath, HAlign, Page, Point, Rect, Rgba, Shape, VAlign};

use crate::pen::{Bend, Font, Ink, Pen, Tip, measure};
use crate::{Diagram, Error, MAX_ELEMENTS, colour};

const LINE: Rgba = [34, 36, 42, 255];
const WHITE: Rgba = [255, 255, 255, 255];
/// Widest column of a decision table.
const COLUMN: f64 = 230.0;

/// Whether `d` holds a model with a drawing of its own: BPMN or DMN.
pub fn is_bpmn(d: &[u8]) -> bool {
    let h = String::from_utf8_lossy(&d[..d.len().min(4096)]);
    h.contains("definitions") && (h.contains("/BPMN/") || h.contains("/DMN/"))
}

fn num(n: Node, k: &str) -> f64 {
    let v = attr(n, k).and_then(|v| v.trim().parse::<f64>().ok());
    v.filter(|v| v.is_finite() && v.abs() < 1e7).unwrap_or(0.0)
}

fn bounds(n: Node) -> Option<Rect> {
    let b = xml::child(n, "Bounds")?;
    let at = Point::new(num(b, "x"), num(b, "y"));
    let size = (num(b, "width").max(0.0), num(b, "height").max(0.0));
    Some(Rect::from_origin_size(at, size))
}

fn text_in(n: Node, name: &str) -> String {
    xml::child(n, name).map_or_else(String::new, |t| xml::all_text(t).trim().to_owned())
}

fn yes(n: Node, k: &str) -> Option<bool> {
    attr(n, k).map(|v| v == "true")
}

/// The part of a name after its prefix.
fn local(s: &str) -> &str {
    s.rsplit(':').next().unwrap_or(s)
}

/// Reads a BPMN or DMN model: a page for each drawing, then one for each decision table.
pub fn open_bpmn(d: &[u8]) -> Result<Diagram, Error> {
    let text = xml::text_of(d).ok_or_else(|| Error::Malformed("not text".into()))?;
    let doc = xml::parse(&text).map_err(|e| Error::Malformed(e.to_string()))?;
    let root = doc.root_element();
    if root.tag_name().name() != "definitions" {
        return Err(Error::Malformed("not a BPMN or DMN model".into()));
    }
    let mut ids: HashMap<&str, Node> = HashMap::new();
    let mut usual = Vec::new();
    for n in root.descendants().filter(Node::is_element) {
        // The drawing's own names come second.
        if let Some(id) = attr(n, "id") {
            ids.entry(id).or_insert(n);
        }
        usual.extend(attr(n, "default"));
    }
    let mut out = Diagram {
        pages: Vec::new(),
        shapes: 0,
        connectors: 0,
        missing_pictures: 0,
        approximated: 0,
    };
    let art = Art { ids, usual };
    for g in root.descendants().filter(Node::is_element) {
        let plane = match g.tag_name().name() {
            "BPMNDiagram" => xml::child(g, "BPMNPlane"),
            "DMNDiagram" => Some(g),
            _ => None,
        };
        if let Some(plane) = plane {
            let name = attr(g, "name").unwrap_or("");
            out.pages
                .extend(art.sheet(plane, name, &mut out.shapes, &mut out.connectors));
        }
    }
    for n in root
        .descendants()
        .filter(|n| n.has_tag_name_local("decision"))
    {
        out.pages.extend(decision(n));
    }
    if out.pages.is_empty() {
        return Err(Error::Unsupported("the model has no drawing".into()));
    }
    Ok(out)
}

trait Local {
    fn has_tag_name_local(&self, name: &str) -> bool;
}

impl Local for Node<'_, '_> {
    fn has_tag_name_local(&self, name: &str) -> bool {
        self.is_element() && self.tag_name().name() == name
    }
}

struct Art<'a, 'i> {
    ids: HashMap<&'a str, Node<'a, 'i>>,
    /// The flows taken when no condition holds.
    usual: Vec<&'a str>,
}

/// An event's definitions, a task's sign, a marker: SVG data in 24 by 24, and whether it is
/// solid by itself.
fn sign(kind: &str) -> Option<(&'static str, bool)> {
    Some(match kind {
        "message" => ("M3 6H21V18H3ZM3 6L12 13L21 6", false),
        "timer" => (
            "M3 12A9 9 0 0 1 21 12A9 9 0 0 1 3 12ZM12 3V5M12 19V21M3 12H5M19 12H21M12 6V12L16 13.5",
            false,
        ),
        "error" => ("M4 20L9 5L14 13L20 4L15 19L10 11Z", false),
        "escalation" => ("M12 3L19 21L12 14L5 21Z", false),
        "cancel" => (
            "M5 8L8 5L12 9L16 5L19 8L15 12L19 16L16 19L12 15L8 19L5 16L9 12Z",
            false,
        ),
        "compensate" => ("M12 6V18L3 12ZM21 6V18L12 12Z", false),
        "conditional" => ("M5 3H19V21H5ZM8 7H16M8 10.3H16M8 13.7H16M8 17H16", false),
        "link" => ("M3 9H13V5L21 12L13 19V15H3Z", false),
        "signal" => ("M12 3.5L21 19H3Z", false),
        "terminate" => ("M3 12A9 9 0 0 1 21 12A9 9 0 0 1 3 12Z", true),
        "multiple" => ("M12 3L21 9.8L17.6 20H6.4L3 9.8Z", false),
        "parallel" => ("M9.5 3H14.5V9.5H21V14.5H14.5V21H9.5V14.5H3V9.5H9.5Z", false),
        "userTask" => (
            "M8 7.5A4 4 0 0 1 16 7.5A4 4 0 0 1 8 7.5ZM3.5 21C3.5 15 7.5 12.5 12 12.5C16.5 12.5 \
             20.5 15 20.5 21ZM8 21V17.5M16 21V17.5",
            false,
        ),
        "serviceTask" => (
            "M10.3 3H13.7L14.2 5.6L16.4 6.5L18.6 5L21 7.4L19.5 9.6L20.4 11.8L23 12.3V15.7L20.4 \
             16.2L19.5 18.4L21 20.6L18.6 23L16.4 21.5L14.2 22.4L13.7 25H10.3L9.8 22.4L7.6 21.5L5.4 \
             23L3 20.6L4.5 18.4L3.6 16.2L1 15.7V12.3L3.6 11.8L4.5 9.6L3 7.4L5.4 5L7.6 6.5L9.8 \
             5.6ZM8 14A4 4 0 0 1 16 14A4 4 0 0 1 8 14Z",
            false,
        ),
        "scriptTask" => (
            "M7 3H20C16 7 16 8 18 12C20 16 20 17 17 21H4C8 17 8 16 6 12C4 8 4 7 7 3ZM8 7H15M8.5 \
             10.5H15.5M9.5 14H17M9 17.5H16",
            false,
        ),
        "businessRuleTask" => ("M2 5H22V19H2ZM2 9.5H22M2 14.2H22M8.5 9.5V19", false),
        "manualTask" => (
            "M3 12L10 5C11.5 4 13 5.5 12 7L10 9.5H19C21 9.5 21 12 19 12H13M19 12H20.5C22 12 22 \
             14.5 20.5 14.5H13M19.5 14.5C21 14.5 21 17 19.5 17H13M18 17C19.5 17 19.5 19.5 18 \
             19.5H9C5.5 19.5 3 17 3 14Z",
            false,
        ),
        "sendTask" => ("M2 6H22V19H2ZM2 6L12 13.5L22 6", true),
        "receiveTask" => ("M2 6H22V19H2ZM2 6L12 13.5L22 6", false),
        "loop" => ("M8.5 20A8.5 8.5 0 1 1 15.5 20M3.5 20.3H8.9V14.9", false),
        "side" => ("M7 4V20M12 4V20M17 4V20", false),
        "row" => ("M4 7H20M4 12H20M4 17H20", false),
        "wave" => ("M4 14C6 8 9 8 12 12C15 16 18 16 20 10", false),
        "open" => ("M4 4H20V20H4ZM12 7V17M7 12H17", false),
        _ => return None,
    })
}

struct Look {
    fill: Rgba,
    line: Rgba,
    font: Font,
}

impl<'a> Art<'a, '_> {
    fn of(&self, n: Node<'a, '_>) -> Option<Node<'a, '_>> {
        let at = ["bpmnElement", "dmnElementRef"]
            .iter()
            .find_map(|k| attr(n, k))?;
        self.ids
            .get(local(at))
            .or_else(|| self.ids.get(at))
            .copied()
    }

    fn sheet(
        &self,
        plane: Node<'a, '_>,
        name: &str,
        shapes: &mut usize,
        lines: &mut usize,
    ) -> Option<Page> {
        let mut pen = Pen::new();
        // What holds others goes below, the larger the deeper; then the lines.
        let mut below = Vec::new();
        let mut above = Vec::new();
        let mut edges = Vec::new();
        for n in plane.children().filter(Node::is_element).take(MAX_ELEMENTS) {
            match n.tag_name().name() {
                "BPMNShape" | "DMNShape" => {
                    let Some(r) = bounds(n) else { continue };
                    let of = self.of(n);
                    let kind = of.map_or("", |o| o.tag_name().name());
                    let open = yes(n, "isExpanded").unwrap_or(true);
                    let holds = matches!(kind, "participant" | "lane" | "decisionService")
                        || open && matches!(kind, "subProcess" | "transaction" | "adHocSubProcess");
                    if holds { &mut below } else { &mut above }.push((n, of, kind, r));
                }
                "BPMNEdge" | "DMNEdge" => edges.push(n),
                _ => {}
            }
        }
        *shapes += below.len() + above.len();
        *lines += edges.len();
        below.sort_by(|a, b| b.3.area().total_cmp(&a.3.area()));
        for (n, of, kind, r) in below {
            self.shape(&mut pen, n, of, kind, r);
        }
        for n in edges {
            self.edge(&mut pen, n);
        }
        // An event on the rim of a task stands before it.
        above.sort_by_key(|a| a.2 == "boundaryEvent");
        for (n, of, kind, r) in above {
            self.shape(&mut pen, n, of, kind, r);
        }
        let title = if name.is_empty() {
            self.of(plane).and_then(|o| attr(o, "name")).unwrap_or("")
        } else {
            name
        };
        (!pen.ops.is_empty()).then(|| pen.page(title, WHITE))
    }

    fn look(n: Node, r: Rect) -> Look {
        let of = |keys: &[&str]| keys.iter().find_map(|k| attr(n, k)).and_then(colour);
        let style = xml::child(n, "DMNStyle").or_else(|| xml::child(n, "Style"));
        let part = |name: &str| {
            let c = xml::child(style?, name)?;
            let v = |k| num(c, k).clamp(0.0, 255.0) as u8;
            Some([v("red"), v("green"), v("blue"), 255])
        };
        let fill = of(&["background-color", "fill"]).or_else(|| part("FillColor"));
        let line = of(&["border-color", "stroke"]).or_else(|| part("StrokeColor"));
        let line = line.unwrap_or(LINE);
        // Drawings are in pixels, letters twelve of them.
        let size = if r.width() > 0.0 { 12.0 } else { 11.0 };
        let mut font = Font::new("Arial", size, part("FontColor").unwrap_or(line));
        if let Some(s) = style {
            let given = num(s, "fontSize");
            font.size = if given > 0.0 { given } else { size };
            font.bold = yes(s, "fontBold") == Some(true);
            font.italic = yes(s, "fontItalic") == Some(true);
        }
        Look {
            fill: fill.unwrap_or(WHITE),
            line,
            font,
        }
    }

    fn shape(&self, pen: &mut Pen, n: Node, of: Option<Node>, kind: &str, r: Rect) {
        let look = Self::look(n, r);
        let ink = Ink::new(Some(look.fill), look.line, 2.0);
        let name = of.map_or_else(String::new, |o| {
            let own = match kind {
                "textAnnotation" => text_in(o, "text"),
                "group" => attr(o, "categoryValueRef")
                    .and_then(|c| self.ids.get(local(c)))
                    .and_then(|c| attr(*c, "value"))
                    .unwrap_or("")
                    .to_owned(),
                _ => attr(o, "name").unwrap_or("").to_owned(),
            };
            match xml::child(o, "dataState").and_then(|s| attr(s, "name")) {
                Some(s) => format!("{own}\n[{s}]"),
                None => own,
            }
        });
        let still = Affine::IDENTITY;
        let mid = (HAlign::Centre, VAlign::Middle);
        match kind {
            "participant" | "lane" => {
                let ink = Ink { width: 1.5, ..ink };
                pen.rect(r, 0.0, &ink);
                let side = yes(n, "isHorizontal").unwrap_or(r.width() >= r.height());
                let shut =
                    kind == "participant" && of.is_some_and(|o| attr(o, "processRef").is_none());
                if shut {
                    pen.text(&name, r.inset(-4.0), &look.font, mid, still, true);
                    return;
                }
                let band = 30.0f64.min(r.width()).min(r.height());
                if kind == "participant" {
                    let (a, b) = if side {
                        ((r.x0 + band, r.y0), (r.x0 + band, r.y1))
                    } else {
                        ((r.x0, r.y0 + band), (r.x1, r.y0 + band))
                    };
                    let way = [Point::from(a), Point::from(b)];
                    pen.line(&way, Bend::Straight, &ink, [None, None]);
                }
                if side {
                    let to = Affine::translate((r.x0, r.y1)) * Affine::rotate(-FRAC_PI_2);
                    let own = Rect::new(0.0, 0.0, r.height(), band);
                    pen.text(&name, own, &look.font, mid, to, true);
                } else {
                    let own = Rect::new(r.x0, r.y0, r.x1, r.y0 + band);
                    pen.text(&name, own, &look.font, mid, still, true);
                }
                return;
            }
            k if k.ends_with("Event") => event(pen, of, k, r, &ink),
            k if k.ends_with("Gateway") => gateway(pen, n, of, k, r, &ink),
            "dataObjectReference" | "dataObject" | "dataInput" | "dataOutput" => {
                pen.known("note", "size=10", r, still, &ink);
                let small = Rect::from_origin_size((r.x0 + 4.0, r.y0 + 4.0), (14.0, 14.0));
                match kind {
                    "dataInput" => pen.icon(
                        LINK,
                        small,
                        &Ink {
                            fill: None,
                            width: 1.0,
                            ..ink.clone()
                        },
                    ),
                    "dataOutput" => pen.icon(LINK, small, &solid(&ink)),
                    _ => {}
                }
                let many = of.is_some_and(|o| {
                    let own = attr(o, "dataObjectRef").and_then(|d| self.ids.get(local(d)));
                    yes(*own.unwrap_or(&o), "isCollection") == Some(true)
                });
                if many {
                    marks(pen, r, &["side"], &ink);
                }
            }
            "dataStoreReference" | "dataStore" => {
                pen.known("datastore", "", r, still, &ink);
            }
            "textAnnotation" => {
                let edge = 10.0f64.min(r.width() / 2.0);
                let way = [
                    (r.x0 + edge, r.y0),
                    (r.x0, r.y0),
                    (r.x0, r.y1),
                    (r.x0 + edge, r.y1),
                ]
                .map(Point::from);
                pen.room(r);
                pen.line(&way, Bend::Straight, &ink, [None, None]);
                let own = Rect::new(r.x0 + 6.0, r.y0 + 5.0, r.x1, r.y1);
                let at = (HAlign::Left, VAlign::Top);
                pen.text(&name, own, &look.font, at, still, true);
                return;
            }
            "group" => {
                let ink = Ink {
                    fill: None,
                    width: 1.5,
                    ..ink
                }
                .dashed(&[8.0, 5.0, 1.5, 5.0]);
                pen.rect(r, 10.0, &ink);
            }
            "decision" => pen.rect(r, 0.0, &ink),
            "inputData" => pen.rect(r, r.height() / 2.0, &ink),
            "decisionService" => pen.rect(r, 20.0, &ink),
            "businessKnowledgeModel" => {
                let c = 12.0f64.min(r.width() / 3.0).min(r.height() / 3.0);
                let mut p = BezPath::new();
                p.move_to((r.x0 + c, r.y0));
                for q in [
                    (r.x1, r.y0),
                    (r.x1, r.y1 - c),
                    (r.x1 - c, r.y1),
                    (r.x0, r.y1),
                    (r.x0, r.y0 + c),
                ] {
                    p.line_to(q);
                }
                p.close_path();
                pen.draw(p, &ink);
            }
            "knowledgeSource" => {
                pen.known("document", "size=0.2", r, still, &ink);
            }
            k if k == "conversation" || k == "subConversation" || k == "callConversation" => {
                pen.known("hexagon", "size=0.25", r, still, &ink);
            }
            // Tasks and sub-processes.
            _ => return activity(pen, n, of, kind, r, &ink, &name, &look.font),
        }
        // Beside its sign, or where the drawing says.
        let own = xml::child(n, "BPMNLabel").or_else(|| xml::child(n, "DMNLabel"));
        let own = own.and_then(bounds).filter(|r| r.width() > 0.0);
        let inside = matches!(
            kind,
            "decision" | "inputData" | "businessKnowledgeModel" | "knowledgeSource"
        );
        let (at, how) = match own {
            _ if inside => (r.inset(-4.0), mid),
            Some(at) => {
                // Our letters may be wider than those it was measured with.
                let wide = Vec2::new(at.width().max(24.0) * 0.15, 0.0);
                (
                    Rect::from_points(at.origin() - wide, Point::new(at.x1, at.y1) + wide),
                    (HAlign::Centre, VAlign::Top),
                )
            }
            None if matches!(kind, "group" | "decisionService") => (
                Rect::new(r.x0, r.y0 + 4.0, r.x1, r.y0 + 20.0),
                (HAlign::Centre, VAlign::Top),
            ),
            None => {
                let half = 45.0f64.max(r.width() / 2.0);
                let c = r.center().x;
                (
                    Rect::new(c - half, r.y1 + 4.0, c + half, r.y1 + 20.0),
                    (HAlign::Centre, VAlign::Top),
                )
            }
        };
        let font = Font {
            size: if inside {
                look.font.size
            } else {
                look.font.size - 1.0
            },
            ..look.font
        };
        pen.text(&name, at, &font, how, still, true);
    }

    fn edge(&self, pen: &mut Pen, n: Node<'a, '_>) {
        let pts: Vec<Point> = xml::children(n, "waypoint")
            .take(10_000)
            .map(|p| Point::new(num(p, "x"), num(p, "y")))
            .collect();
        let look = Self::look(n, Rect::ZERO);
        let ink = Ink::new(Some(WHITE), look.line, 1.5);
        let of = self.of(n);
        let kind = of.map_or("", |o| o.tag_name().name());
        let whole: Tip = Some(("block", 10.0, true));
        let open: Tip = Some(("open", 9.0, true));
        let (ink, tips) = match kind {
            "messageFlow" => (
                ink.dashed(&[8.0, 5.0]),
                [Some(("oval", 8.0, false)), Some(("block", 11.0, false))],
            ),
            "association" => {
                let way = of
                    .and_then(|o| attr(o, "associationDirection"))
                    .unwrap_or("None");
                (
                    ink.dashed(&[0.1, 4.0]),
                    [
                        open.filter(|_| way == "Both"),
                        open.filter(|_| way != "None"),
                    ],
                )
            }
            "dataInputAssociation" | "dataOutputAssociation" => {
                (ink.dashed(&[0.1, 4.0]), [None, open])
            }
            "conversationLink" => (Ink { width: 4.0, ..ink }, [None, None]),
            // The arrows of decisions.
            "knowledgeRequirement" => (ink.dashed(&[6.0, 4.0]), [None, open]),
            "authorityRequirement" => (ink.dashed(&[6.0, 4.0]), [None, Some(("oval", 8.0, true))]),
            "sequenceFlow" => {
                let of = of.filter(|o| xml::child(*o, "conditionExpression").is_some());
                let from = of
                    .and_then(|o| attr(o, "sourceRef"))
                    .and_then(|s| self.ids.get(local(s)));
                let asks = from.is_some_and(|f| !f.tag_name().name().ends_with("Gateway"));
                (ink, [asks.then_some(("diamondThin", 16.0, false)), whole])
            }
            _ => (ink, [None, whole]),
        };
        pen.line(&pts, Bend::Round(5.0), &ink, tips);
        // The way that is taken when no other is.
        let id = of.and_then(|o| attr(o, "id"));
        if id.is_some_and(|id| self.usual.contains(&id))
            && let [a, b, ..] = pts[..]
        {
            let u = (b - a).normalize();
            let c = a + u * 10.0;
            let v = (u + Vec2::new(-u.y, u.x)).normalize() * 6.0;
            pen.line(&[c - v, c + v], Bend::Straight, &ink, [None, None]);
        }
        if attr(n, "messageVisibleKind").is_some()
            && let Some((c, _)) = crate::pen::middle(&pts)
        {
            let r = Rect::from_center_size(c, (26.0, 26.0));
            pen.icon(
                "M2 5H22V19H2ZM2 5L12 13L22 5",
                r,
                &Ink {
                    dash: Vec::new(),
                    ..ink
                },
            );
        }
        let Some(name) = of.and_then(|o| attr(o, "name")) else {
            return;
        };
        let label = xml::child(n, "BPMNLabel").or_else(|| xml::child(n, "DMNLabel"));
        let at = label.and_then(bounds).filter(|r| r.width() > 0.0);
        let r = at.map(|r| r.inset((r.width().max(24.0) * 0.15, 0.0)));
        let r = r.or_else(|| {
            let (c, turn) = crate::pen::middle(&pts)?;
            // Above a level line, right of an upright one.
            let up = turn.sin().abs() > 0.7;
            let size = measure(name, &look.font, 90.0);
            Some(if up {
                Rect::from_origin_size((c.x + 5.0, c.y - size.1 / 2.0), (size.0 + 2.0, size.1))
            } else {
                Rect::from_origin_size((c.x - 45.0, c.y - size.1 - 4.0), (90.0, size.1))
            })
        });
        if let Some(r) = r {
            let how = (HAlign::Centre, VAlign::Top);
            pen.text(name, r, &look.font, how, Affine::IDENTITY, true);
        }
    }
}

const LINK: &str = "M3 9H13V5L21 12L13 19V15H3Z";

/// The same, filled with the colour of its line.
fn solid(ink: &Ink) -> Ink {
    Ink {
        fill: ink.line,
        width: 1.0,
        dash: Vec::new(),
        ..ink.clone()
    }
}

fn event(pen: &mut Pen, of: Option<Node>, kind: &str, r: Rect, ink: &Ink) {
    let c = r.center();
    let half = r.width().min(r.height()) / 2.0;
    let ring = |half: f64| Circle::new(c, half.max(0.5)).to_path(0.05);
    // One that lets the work go on is broken.
    let on = of.is_some_and(|o| {
        yes(o, "cancelActivity") == Some(false) || yes(o, "isInterrupting") == Some(false)
    });
    let dash: &[f64] = if on { &[5.0, 3.5] } else { &[] };
    let ends = kind == "endEvent";
    match kind {
        "startEvent" => pen.draw(ring(half - 1.0), &ink.clone().dashed(dash)),
        "endEvent" => pen.draw(
            ring(half - 2.0),
            &Ink {
                width: 4.0,
                ..ink.clone()
            },
        ),
        _ => {
            let thin = Ink {
                width: 1.5,
                ..ink.clone()
            }
            .dashed(dash);
            pen.draw(ring(half - 0.75), &thin);
            pen.draw(ring(half - 4.0), &thin);
        }
    }
    let kinds: Vec<&str> = of
        .into_iter()
        .flat_map(|o| o.children())
        .filter_map(|c| c.tag_name().name().strip_suffix("EventDefinition"))
        .collect();
    let all = of.is_some_and(|o| yes(o, "parallelMultiple") == Some(true));
    let name = match kinds[..] {
        [] => return,
        [one] => one,
        _ if all => "parallel",
        _ => "multiple",
    };
    let Some((data, full)) = sign(name) else {
        return;
    };
    let size = half * 1.15;
    let own = Rect::from_center_size(c, (size, size));
    // What it sends is filled, what it waits for is not.
    let throws = ends || kind == "intermediateThrowEvent";
    let ink = Ink {
        width: 1.2,
        ..ink.clone()
    };
    if throws && name == "message" {
        pen.icon("M3 6H21V18H3Z", own, &solid(&ink));
        let fold = Ink {
            fill: None,
            line: ink.fill,
            ..ink
        };
        pen.icon("M3 6L12 13L21 6", own, &fold);
    } else if full || throws && name != "timer" {
        pen.icon(data, own, &solid(&ink));
    } else {
        pen.icon(data, own, &ink);
    }
}

fn gateway(pen: &mut Pen, n: Node, of: Option<Node>, kind: &str, r: Rect, ink: &Ink) {
    pen.known("rhombus", "", r, Affine::IDENTITY, ink);
    let c = r.center();
    let size = r.width().min(r.height());
    let own = Rect::from_center_size(c, (size * 0.46, size * 0.46));
    let thick = Ink {
        fill: None,
        width: size * 0.075,
        ..ink.clone()
    };
    match kind {
        "exclusiveGateway" if yes(n, "isMarkerVisible") == Some(true) => {
            pen.icon("M4 3L20 21M20 3L4 21", own, &thick);
        }
        "parallelGateway" => pen.icon("M12 1V23M1 12H23", own, &thick),
        "inclusiveGateway" => pen.icon("M1 12A11 11 0 0 1 23 12A11 11 0 0 1 1 12Z", own, &thick),
        "complexGateway" => pen.icon(
            "M12 1V23M1 12H23M4.5 4.5L19.5 19.5M19.5 4.5L4.5 19.5",
            own,
            &thick,
        ),
        "eventBasedGateway" => {
            let thin = Ink {
                fill: None,
                width: 1.0,
                ..ink.clone()
            };
            let ring = |share: f64| Circle::new(c, size * share).to_path(0.05);
            pen.draw(ring(0.27), &thin);
            let starts = of.is_some_and(|o| yes(o, "instantiate") == Some(true));
            if !starts {
                pen.draw(ring(0.22), &thin);
            }
            let all = of.is_some_and(|o| attr(o, "eventGatewayType") == Some("Parallel"));
            let name = if all { "parallel" } else { "multiple" };
            if let Some((data, _)) = sign(name) {
                pen.icon(
                    data,
                    Rect::from_center_size(c, (size * 0.3, size * 0.3)),
                    &thin,
                );
            }
        }
        _ => {}
    }
}

/// The small signs in a row at the bottom of a box.
fn marks(pen: &mut Pen, r: Rect, names: &[&str], ink: &Ink) {
    const SIZE: f64 = 14.0;
    let ink = Ink {
        fill: None,
        width: 1.5,
        dash: Vec::new(),
        ..ink.clone()
    };
    let left = r.center().x - names.len() as f64 * (SIZE + 3.0) / 2.0 + 1.5;
    for (i, name) in names.iter().enumerate() {
        if let Some((data, _)) = sign(name) {
            let at = (left + i as f64 * (SIZE + 3.0), r.y1 - SIZE - 3.0);
            pen.icon(data, Rect::from_origin_size(at, (SIZE, SIZE)), &ink);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn activity(
    pen: &mut Pen,
    n: Node,
    of: Option<Node>,
    kind: &str,
    r: Rect,
    ink: &Ink,
    name: &str,
    font: &Font,
) {
    let whole = matches!(kind, "subProcess" | "transaction" | "adHocSubProcess");
    let open = whole && yes(n, "isExpanded").unwrap_or(true);
    let ink = match kind {
        "callActivity" => Ink {
            width: 4.0,
            ..ink.clone()
        },
        // One that starts by an event.
        "subProcess" if of.is_some_and(|o| yes(o, "triggeredByEvent") == Some(true)) => {
            ink.clone().dashed(&[1.0, 3.0])
        }
        _ => ink.clone(),
    };
    pen.rect(r, 10.0, &ink);
    if kind == "transaction" {
        let ink = Ink {
            fill: None,
            width: 1.0,
            ..ink.clone()
        };
        pen.rect(r.inset(-3.0), 8.0, &ink);
    }
    if let Some((data, full)) = sign(kind) {
        let own = Rect::from_origin_size((r.x0 + 5.0, r.y0 + 5.0), (18.0, 18.0));
        let thin = Ink {
            width: 1.0,
            ..ink.clone()
        };
        if full {
            pen.icon("M2 6H22V19H2Z", own, &solid(&thin));
            let fold = Ink {
                fill: None,
                line: thin.fill,
                ..thin
            };
            pen.icon("M2 6L12 13.5L22 6", own, &fold);
        } else {
            pen.icon(data, own, &thin);
        }
    }
    let has = |k: &str| of.and_then(|o| xml::child(o, k));
    let mut signs = Vec::new();
    if has("standardLoopCharacteristics").is_some() {
        signs.push("loop");
    }
    if let Some(m) = has("multiInstanceLoopCharacteristics") {
        let one_by_one = yes(m, "isSequential") == Some(true);
        signs.push(if one_by_one { "row" } else { "side" });
    }
    if of.is_some_and(|o| yes(o, "isForCompensation") == Some(true)) {
        signs.push("compensate");
    }
    if whole && !open {
        signs.push("open");
    }
    if kind == "adHocSubProcess" {
        signs.push("wave");
    }
    marks(pen, r, &signs, &ink);
    let low = if signs.is_empty() { 0.0 } else { 12.0 };
    let own = Rect::new(r.x0 + 5.0, r.y0 + 5.0, r.x1 - 5.0, r.y1 - 5.0 - low);
    let at = if open { VAlign::Top } else { VAlign::Middle };
    pen.text(
        name,
        own,
        font,
        (HAlign::Centre, at),
        Affine::IDENTITY,
        true,
    );
}

// ----- Decision tables -----------------------------------------------------------------------

/// What an expression says, on one or more lines.
fn said(n: Node) -> String {
    let name = n.tag_name().name();
    let kids = |k: &'static str| n.children().filter(move |c| c.has_tag_name_local(k));
    match name {
        "context" => kids("contextEntry")
            .map(|e| {
                let own = xml::child(e, "variable").and_then(|v| attr(v, "name"));
                let value = e
                    .children()
                    .find(|c| c.is_element() && !c.has_tag_name_local("variable"));
                let value = value.map(said).unwrap_or_default();
                match own {
                    Some(own) => format!("{own}: {value}"),
                    None => value,
                }
            })
            .collect::<Vec<_>>()
            .join("\n"),
        "invocation" => {
            let of = xml::child(n, "literalExpression")
                .map(said)
                .unwrap_or_default();
            let with = kids("binding").map(|b| {
                let own = xml::child(b, "parameter")
                    .and_then(|p| attr(p, "name"))
                    .unwrap_or("");
                let value = xml::child(b, "literalExpression")
                    .map(said)
                    .unwrap_or_default();
                format!("{own}: {value}")
            });
            [of].into_iter().chain(with).collect::<Vec<_>>().join("\n")
        }
        _ => match xml::child(n, "text") {
            Some(t) => xml::all_text(t).trim().to_owned(),
            None => xml::all_text(n)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" "),
        },
    }
}

fn decision(n: Node) -> Option<Page> {
    let title = attr(n, "name").unwrap_or("");
    let mut rows: Vec<Vec<String>> = Vec::new();
    // Under the names: how many columns are asked, and how many answer.
    let mut parts = (0, 0);
    if let Some(t) = xml::child(n, "decisionTable") {
        let label = |c: Node| {
            let own = ["label", "name"]
                .iter()
                .find_map(|k| attr(c, k).filter(|v| !v.is_empty()));
            let asked = xml::child(c, "inputExpression")
                .map(said)
                .unwrap_or_default();
            match own {
                Some(own) if !asked.is_empty() && asked != own => format!("{own}\n{asked}"),
                Some(own) => own.to_owned(),
                None => asked,
            }
        };
        let of = |k: &'static str| t.children().filter(move |c| c.has_tag_name_local(k));
        let rule = match attr(t, "hitPolicy").unwrap_or("UNIQUE") {
            "COLLECT" => match attr(t, "aggregation") {
                Some("SUM") => "C+",
                Some("MIN") => "C<",
                Some("MAX") => "C>",
                Some("COUNT") => "C#",
                _ => "C",
            },
            "UNIQUE" => "U",
            "ANY" => "A",
            "PRIORITY" => "P",
            "FIRST" => "F",
            "RULE ORDER" => "R",
            "OUTPUT ORDER" => "O",
            _ => "",
        };
        let mut head = vec![rule.to_owned()];
        head.extend(of("input").map(label));
        parts.0 = head.len() - 1;
        let single = of("output").count() == 1;
        head.extend(of("output").map(|o| {
            let own = label(o);
            if own.is_empty() && single {
                title.to_owned()
            } else {
                own
            }
        }));
        parts.1 = head.len() - 1 - parts.0;
        head.extend(of("annotation").map(label));
        let told = of("rule").any(|r| xml::child(r, "description").is_some());
        if told {
            head.push(String::new());
        }
        let wide = head.len();
        rows.push(head);
        // Values that are allowed, where they are given.
        let allowed: Vec<String> = [String::new()]
            .into_iter()
            .chain(of("input").map(|c| xml::child(c, "inputValues").map(said).unwrap_or_default()))
            .chain(
                of("output").map(|c| xml::child(c, "outputValues").map(said).unwrap_or_default()),
            )
            .collect();
        if allowed.iter().any(|a| !a.is_empty()) {
            rows.push(allowed);
        }
        for (i, r) in of("rule").take(20_000).enumerate() {
            let mut row = vec![(i + 1).to_string()];
            for k in ["inputEntry", "outputEntry", "annotationEntry"] {
                row.extend(r.children().filter(|c| c.has_tag_name_local(k)).map(said));
            }
            if told {
                row.resize(wide - 1, String::new());
                row.push(text_in(r, "description"));
            }
            rows.push(row);
        }
        rows.iter_mut().for_each(|r| r.resize(wide, String::new()));
    } else {
        let e = n.children().find(|c| {
            c.has_tag_name_local("literalExpression")
                || c.has_tag_name_local("context")
                || c.has_tag_name_local("invocation")
        })?;
        rows.push(vec![said(e)]);
    }
    Some(table(title, &rows, parts))
}

/// A page with a table: the first row are its names.
fn table(title: &str, rows: &[Vec<String>], parts: (usize, usize)) -> Page {
    const PAD: f64 = 6.0;
    let font = Font::new("Arial", 11.0, LINE);
    let bold = Font {
        bold: true,
        ..font.clone()
    };
    let mut pen = Pen::new();
    let head = Font {
        size: 15.0,
        ..bold.clone()
    };
    let how = (HAlign::Left, VAlign::Top);
    let still = Affine::IDENTITY;
    let wide = measure(title, &head, 2000.0);
    pen.text(
        title,
        Rect::from_origin_size((0.0, 0.0), (wide.0 + 4.0, wide.1)),
        &head,
        how,
        still,
        false,
    );
    let names = rows.len() > 1;
    let face = |i: usize| if i == 0 && names { &bold } else { &font };
    let count = rows.first().map_or(0, Vec::len);
    let most = if count == 1 { 560.0 } else { COLUMN };
    let columns: Vec<f64> = (0..count)
        .map(|c| {
            let own = rows.iter().enumerate();
            own.map(|(i, r)| measure(&r[c], face(i), most).0)
                .fold(18.0, f64::max)
                .ceil()
                + 1.0
        })
        .collect();
    let mut y = wide.1 + 12.0;
    let line = Ink::new(None, [150, 154, 162, 255], 0.75);
    for (i, r) in rows.iter().enumerate() {
        let high = r
            .iter()
            .zip(&columns)
            .map(|(t, w)| measure(t, face(i), *w).1);
        let high = high.fold(font.size * 1.2, f64::max) + 2.0 * PAD;
        let mut x = 0.0;
        for (c, (t, w)) in r.iter().zip(&columns).enumerate() {
            let own = Rect::new(x, y, x + w + 2.0 * PAD, y + high);
            let fill = match c {
                _ if i > 0 || !names => WHITE,
                0 => [235, 237, 241, 255],
                c if c <= parts.0 => [226, 236, 250, 255],
                c if c <= parts.0 + parts.1 => [253, 239, 219, 255],
                _ => [235, 237, 241, 255],
            };
            pen.rect(
                own,
                0.0,
                &Ink {
                    fill: Some(fill),
                    ..line.clone()
                },
            );
            pen.text(t, own.inset(-PAD), face(i), how, still, true);
            x = own.x1;
        }
        y += high;
    }
    pen.page(title, WHITE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use specular_drawpage::Op;

    fn words(p: &Page) -> Vec<String> {
        p.ops
            .iter()
            .filter_map(|o| match o {
                Op::Text(t) => Some(
                    t.paragraphs
                        .iter()
                        .flat_map(|p| &p.runs)
                        .map(|r| r.text.as_str())
                        .collect::<Vec<_>>()
                        .join("/"),
                ),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn every_sign_is_a_path() {
        for name in "message timer error escalation cancel compensate conditional link signal \
                     terminate multiple parallel userTask serviceTask scriptTask businessRuleTask \
                     manualTask sendTask receiveTask loop side row wave open"
            .split_whitespace()
        {
            let b = BezPath::from_svg(sign(name).unwrap().0)
                .unwrap()
                .bounding_box();
            assert!(
                b.x0 >= 0.0 && b.y0 >= 0.0 && b.x1 <= 25.0 && b.y1 <= 25.0,
                "{name} {b:?}"
            );
        }
    }

    #[test]
    fn a_process() {
        let d = include_bytes!("samples/order.bpmn");
        assert!(is_bpmn(d));
        let got = open_bpmn(d).unwrap();
        assert_eq!((got.pages.len(), got.shapes, got.connectors), (1, 22, 13));
        let w = words(&got.pages[0]);
        for t in [
            "Shop",
            "Customer",
            "Pack the\u{a0}box",
            "yes",
            "Order",
            "Mind the gap",
            "Paid?",
        ] {
            assert!(w.iter().any(|x| x == t), "{t} in {w:?}");
        }
        assert!(got.pages[0].size.0 > 900.0);
    }

    #[test]
    fn decisions_and_their_tables() {
        let d = include_bytes!("samples/season.dmn");
        assert!(is_bpmn(d));
        let got = open_bpmn(d).unwrap();
        assert_eq!((got.pages.len(), got.shapes, got.connectors), (3, 5, 4));
        let names: Vec<&str> = got.pages.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Dinner", "Dish", "Guests in all"]);
        let w = words(&got.pages[1]);
        assert_eq!(w[..5], ["Dish", "U", "Season/season", "Guests", "Dish"]);
        assert!(w.contains(&"\"Winter\"".to_owned()) && w.contains(&"<= 8".to_owned()));
        assert_eq!(words(&got.pages[2])[1], "sum(guests) + 1");
    }

    #[test]
    fn a_model_without_a_drawing() {
        let d = "<definitions xmlns=\"http://www.omg.org/spec/BPMN/20100524/MODEL\"><process/>\
                 </definitions>";
        assert!(matches!(
            open_bpmn(d.as_bytes()),
            Err(Error::Unsupported(_))
        ));
        assert!(open_bpmn(b"<a/>").is_err() && open_bpmn(b"").is_err());
    }
}
