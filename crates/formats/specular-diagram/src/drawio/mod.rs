//! draw.io / diagrams.net files: `<mxfile>` with one `<diagram>` a page (its model inline,
//! or compressed: base64 of raw DEFLATE of the URI-encoded XML), or a bare
//! `<mxGraphModel>`. Each `mxCell` is a vertex or an edge with a `style` string
//! (`name;key=value;…`) and an `mxGeometry`; a child's geometry is relative to its parent:
//! a vertex's corner, or a place along an edge.

mod canvas;
mod route;
mod script;
mod shapes;
mod stencil;
mod style;

use std::collections::HashMap;
use std::sync::Arc;

use specular_drawpage::kurbo::Vec2;
use specular_drawpage::xml::{self, roxmltree::Node};
use specular_drawpage::{
    Affine, BezPath, Cap, HAlign, Image, ImageDecoder, Join, Op, Paint, Point, Rect, Rgba, Shape,
    Stop, Stroke, TextBlock, VAlign,
};

use crate::{Diagram, EMPTY_BOUNDS, Error, MAX_ELEMENTS, colour, faded, grow, heads, page, rich};
use canvas::{Canvas, Pen, Room};
use route::{Border, Site, Way};
use shapes::{Figure, figure};
use style::Style;

const BLACK: Rgba = [0, 0, 0, 255];
const WHITE: Rgba = [255, 255, 255, 255];

/// Whether `d` is a draw.io file: an `mxfile` or `mxGraphModel` root near its start.
pub fn is_drawio(d: &[u8]) -> bool {
    let h = String::from_utf8_lossy(&d[..d.len().min(4096)]);
    let t = h.trim_start_matches('\u{feff}').trim_start();
    let t = if t.starts_with("<?xml") {
        t.split_once("?>").map_or("", |x| x.1).trim_start()
    } else {
        t
    };
    t.starts_with("<mxfile") || t.starts_with("<mxGraphModel")
}

/// The outline of one of draw.io's own shapes and the lines over it, `w` by `h` from the origin.
pub(crate) fn outline(name: &str, style: &str, w: f64, h: f64) -> Option<(BezPath, BezPath)> {
    let f = figure(name, &Style::parse(style, false), w, h)?;
    Some((f.body, f.lines))
}

/// An `mxGeometry`.
#[derive(Default)]
struct Geometry {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    relative: bool,
    source: Option<Point>,
    target: Option<Point>,
    offset: Vec2,
    points: Vec<Point>,
}

impl Geometry {
    fn read(cell: Node) -> Option<Geometry> {
        let g = cell.children().find(|n| n.has_tag_name("mxGeometry"))?;
        let f = |n: Node, k: &str| {
            n.attribute(k)
                .and_then(|v| v.trim().parse::<f64>().ok())
                .filter(|v| v.is_finite() && v.abs() < 1e9)
                .unwrap_or(0.0)
        };
        let point = |n: Node| Point::new(f(n, "x"), f(n, "y"));
        let named = |name: &str| {
            g.children()
                .find(|n| n.has_tag_name("mxPoint") && n.attribute("as") == Some(name))
                .map(point)
        };
        Some(Geometry {
            x: f(g, "x"),
            y: f(g, "y"),
            w: f(g, "width").max(0.0),
            h: f(g, "height").max(0.0),
            relative: g.attribute("relative") == Some("1"),
            source: named("sourcePoint"),
            target: named("targetPoint"),
            offset: named("offset").map_or(Vec2::ZERO, Point::to_vec2),
            points: g
                .children()
                .find(|n| n.has_tag_name("Array") && n.attribute("as") == Some("points"))
                .into_iter()
                .flat_map(|a| a.children())
                .filter(|n| n.has_tag_name("mxPoint"))
                .take(10_000)
                .map(point)
                .collect(),
        })
    }
}

struct Cell {
    id: String,
    parent: Option<usize>,
    kids: Vec<usize>,
    value: String,
    style: String,
    vertex: bool,
    edge: bool,
    source: Option<String>,
    target: Option<String>,
    visible: bool,
    collapsed: bool,
    geometry: Geometry,
    /// Attributes of the object around the cell, and whether its label uses them.
    data: Vec<(String, String)>,
    filled_in: bool,
}

/// Every diagram's model as XML text.
fn models(text: &str) -> Result<Vec<(String, String)>, Error> {
    let doc = xml::parse(text).map_err(|e| Error::Malformed(e.to_string()))?;
    let root = doc.root_element();
    if root.has_tag_name("mxGraphModel") {
        return Ok(vec![("Page-1".into(), text.to_owned())]);
    }
    if !root.has_tag_name("mxfile") {
        return Err(Error::Malformed("not an mxfile".into()));
    }
    let mut out = Vec::new();
    for d in root.children().filter(|n| n.has_tag_name("diagram")) {
        let name = d.attribute("name").unwrap_or("Page").to_owned();
        if let Some(m) = d.children().find(|n| n.has_tag_name("mxGraphModel")) {
            out.push((name, text[m.range()].to_owned()));
            continue;
        }
        let body: String = d.text().unwrap_or("").trim().to_owned();
        if body.is_empty() {
            continue;
        }
        let raw = crate::base64(&body).ok_or_else(|| Error::Malformed("diagram base64".into()))?;
        let inflated = specular_png::inflate_raw(&raw, 64 << 20)
            .map_err(|_| Error::Malformed("compressed diagram".into()))?;
        let xml = crate::percent_decode(&String::from_utf8_lossy(&inflated));
        out.push((name, xml));
    }
    Ok(out)
}

/// The cells of a model, with their parents and children found.
fn cells(model: Node) -> Vec<Cell> {
    let mut cells: Vec<Cell> = Vec::new();
    let mut parents: Vec<String> = Vec::new();
    let root = model.children().find(|n| n.has_tag_name("root"));
    for n in root
        .into_iter()
        .flat_map(|r| r.children())
        .filter(Node::is_element)
    {
        if cells.len() >= MAX_ELEMENTS {
            break;
        }
        // `<UserObject>`/`<object>` wrap a cell and carry its label.
        let (cell, label) = if n.has_tag_name("mxCell") {
            (n, n.attribute("value"))
        } else if let Some(c) = n.children().find(|c| c.has_tag_name("mxCell")) {
            (c, n.attribute("label"))
        } else {
            continue;
        };
        let own = |k: &str| cell.attribute(k).map(str::to_owned);
        parents.push(own("parent").unwrap_or_default());
        cells.push(Cell {
            id: n
                .attribute("id")
                .or(cell.attribute("id"))
                .unwrap_or("")
                .to_owned(),
            parent: None,
            kids: Vec::new(),
            value: label.unwrap_or("").to_owned(),
            style: own("style").unwrap_or_default(),
            vertex: cell.attribute("vertex") == Some("1"),
            edge: cell.attribute("edge") == Some("1"),
            source: own("source"),
            target: own("target"),
            visible: cell.attribute("visible") != Some("0"),
            collapsed: cell.attribute("collapsed") == Some("1"),
            geometry: Geometry::read(cell).unwrap_or_default(),
            data: if n == cell {
                Vec::new()
            } else {
                n.attributes()
                    .map(|a| (a.name().to_owned(), a.value().to_owned()))
                    .collect()
            },
            filled_in: n != cell && n.attribute("placeholders") == Some("1"),
        });
    }
    let index = ids(&cells);
    let found: Vec<Option<usize>> = parents
        .iter()
        .enumerate()
        .map(|(i, p)| index.get(p.as_str()).copied().filter(|&p| p != i))
        .collect();
    for (i, p) in found.into_iter().enumerate() {
        cells[i].parent = p;
        if let Some(p) = p {
            cells[p].kids.push(i);
        }
    }
    cells
}

fn ids(cells: &[Cell]) -> HashMap<String, usize> {
    let mut m = HashMap::with_capacity(cells.len());
    for (i, c) in cells.iter().enumerate() {
        m.entry(c.id.clone()).or_insert(i);
    }
    m
}

/// Reads a draw.io file's pages.
pub fn open_drawio(d: &[u8], images: Option<ImageDecoder>) -> Result<Diagram, Error> {
    let text = String::from_utf8_lossy(d);
    let text = text.trim_start_matches('\u{feff}');
    let mut out = Diagram {
        pages: Vec::new(),
        shapes: 0,
        connectors: 0,
        missing_pictures: 0,
        approximated: 0,
    };
    let room = Room::new();
    let models = models(text)?;
    let count = models.len();
    for (k, (name, model)) in models.into_iter().enumerate() {
        let doc = xml::parse(&model).map_err(|e| Error::Malformed(e.to_string()))?;
        let m = doc.root_element();
        let background = m.attribute("background").and_then(colour).unwrap_or(WHITE);
        let cells = cells(m);
        let mut draw = Draw {
            index: ids(&cells),
            styles: Vec::new(),
            boxes: vec![None; cells.len()],
            routes: vec![None; cells.len()],
            shown: vec![false; cells.len()],
            page: [
                ("page", name.clone()),
                ("pagenumber", (k + 1).to_string()),
                ("pagecount", count.to_string()),
            ],
            background,
            images: images.as_ref(),
            ops: Vec::new(),
            bounds: EMPTY_BOUNDS,
            out: &mut out,
            room: &room,
            cells: &cells,
        };
        draw.all();
        let (ops, bounds) = (draw.ops, draw.bounds);
        out.pages.push(page(name, bounds, ops, background));
    }
    if out.pages.is_empty() {
        return Err(Error::Malformed("no diagrams".into()));
    }
    Ok(out)
}

/// Where a label goes.
struct Place {
    /// The box it is laid out in.
    rect: Rect,
    /// Turned about this point, degrees.
    turn: (f64, Point),
    /// Written upwards.
    up: bool,
    /// Broken into lines at the box's width.
    wrap: bool,
    /// Cut off at the box.
    cut: bool,
}

/// One page being drawn.
struct Draw<'a> {
    cells: &'a [Cell],
    styles: Vec<Style<'a>>,
    index: HashMap<String, usize>,
    /// Whether a cell shows: neither it nor what it is in is hidden or folded.
    shown: Vec<bool>,
    boxes: Vec<Option<Rect>>,
    /// The points of the edges.
    routes: Vec<Option<Vec<Point>>>,
    page: [(&'static str, String); 3],
    background: Rgba,
    images: Option<&'a ImageDecoder>,
    ops: Vec<Op>,
    bounds: (f64, f64, f64, f64),
    out: &'a mut Diagram,
    room: &'a Room,
}

impl Draw<'_> {
    fn all(&mut self) {
        let cells = self.cells;
        self.styles = cells
            .iter()
            .map(|c| Style::parse(&c.style, c.edge))
            .collect();
        // Parents before children, children in their order: what comes later lies on top.
        let mut order = Vec::with_capacity(cells.len());
        let mut stack: Vec<usize> = (0..cells.len())
            .rev()
            .filter(|&i| cells[i].parent.is_none())
            .collect();
        while let Some(i) = stack.pop() {
            let c = &cells[i];
            self.shown[i] = c.visible
                && c.parent
                    .is_none_or(|p| self.shown[p] && !cells[p].collapsed);
            order.push(i);
            stack.extend(c.kids.iter().rev());
        }
        order.retain(|&i| self.shown[i]);
        // Shapes, then the lines between them, then what sits on the lines (and lines to
        // that), until nothing is left to place.
        for _ in 0..4 {
            let mut left = false;
            for &i in &order {
                if cells[i].vertex && self.boxes[i].is_none() {
                    self.boxes[i] = self.place(i);
                    left |= self.boxes[i].is_none();
                }
            }
            for &i in &order {
                if cells[i].edge && self.routes[i].is_none() {
                    self.routes[i] = self.way(i);
                    left |= self.routes[i].is_none();
                }
            }
            if !left {
                break;
            }
        }
        for i in order {
            if cells[i].vertex {
                self.vertex(i);
            } else if cells[i].edge {
                self.edge(i);
            }
        }
    }

    /// The box of a vertex; `None` when it sits on a line not placed yet.
    fn place(&self, i: usize) -> Option<Rect> {
        let c = &self.cells[i];
        let g = &c.geometry;
        let size = (g.w, g.h);
        let corner = match c.parent {
            Some(p) if self.cells[p].edge => {
                along(self.routes[p].as_deref()?, g.relative.then_some((g.x, g.y))) + g.offset
            }
            Some(p) if self.cells[p].vertex => {
                let r = self.boxes[p]?;
                if g.relative {
                    let at = Vec2::new(g.x * r.width(), g.y * r.height());
                    r.origin() + at + g.offset
                } else {
                    r.origin() + Vec2::new(g.x, g.y)
                }
            }
            _ => Point::new(g.x, g.y),
        };
        Some(Rect::from_origin_size(corner, size))
    }

    /// The shape an edge is joined to: the folded one around it if it does not show itself.
    fn joined(&self, id: Option<&String>) -> Result<Option<usize>, ()> {
        let Some(&i) = id.and_then(|id| self.index.get(id)) else {
            return Ok(None);
        };
        let mut at = Some(i);
        for _ in 0..self.cells.len() {
            match at {
                Some(k) if self.shown[k] => return Ok(Some(k)),
                Some(k) => at = self.cells[k].parent,
                None => break,
            }
        }
        // Hidden with its layer: so is the line.
        Err(())
    }

    fn site(&self, i: usize) -> Option<Site> {
        let rect = self.boxes[i]?;
        let st = &self.styles[i];
        let perimeter = st.get("perimeter").unwrap_or("");
        let border = match perimeter {
            "ellipsePerimeter" => Border::Ellipse,
            "none" => Border::None,
            p => shapes::border(p, st, rect.width(), rect.height())
                .map_or(Border::Box, Border::Corners),
        };
        Some(Site {
            rect,
            turn: st.num("rotation", 0.0).to_radians(),
            border,
        })
    }

    /// The points of an edge; `None` when it ends at one not placed yet, or nowhere.
    fn way(&self, i: usize) -> Option<Vec<Point>> {
        let c = &self.cells[i];
        let st = &self.styles[i];
        let g = &c.geometry;
        let origin = c
            .parent
            .and_then(|p| self.boxes[p])
            .map_or(Vec2::ZERO, |b| b.origin().to_vec2());
        let end = |id: Option<&String>, free: Option<Point>, out: &str| {
            let on = self.joined(id).ok()?;
            let mut e = route::End {
                on: None,
                at: free.map(|p| p + origin),
            };
            if let Some(k) = on {
                if self.cells[k].edge {
                    e.at = Some(along(self.routes[k].as_deref()?, None));
                } else {
                    let site = self.site(k)?;
                    let key = |k: &str| st.get(&format!("{out}{k}")).map(|_| ());
                    let num = |k: &str| st.num(&format!("{out}{k}"), 0.0);
                    e.at = key("X").and(key("Y")).map(|()| {
                        site.port(
                            (num("X"), num("Y")),
                            Vec2::new(num("Dx"), num("Dy")),
                            st.off(&format!("{out}Perimeter")),
                        )
                    });
                    e.on = Some(site);
                }
            }
            (e.on.is_some() || e.at.is_some()).then_some(e)
        };
        let s = end(c.source.as_ref(), g.source, "exit")?;
        let t = end(c.target.as_ref(), g.target, "entry")?;
        let hints: Vec<Point> = g.points.iter().map(|p| *p + origin).collect();
        if c.source.is_some()
            && c.source == c.target
            && hints.is_empty()
            && let Some(r) = s.on.as_ref().map(|s| s.rect)
        {
            // From a shape to itself: a loop at its right side.
            let (x, y) = (r.x1, r.center().y);
            let d = (r.height() / 4.0).min(10.0);
            return Some(
                [(x, y - d), (x + 20.0, y - d), (x + 20.0, y + d), (x, y + d)]
                    .map(Point::from)
                    .to_vec(),
            );
        }
        let jetty = |which: &str, arrow: &str, size: &str, default: &str| {
            let v = st.get(which).or(st.get("jettySize")).unwrap_or("10");
            v.parse::<f64>().unwrap_or_else(|_| {
                if st.get(arrow).unwrap_or(default) == "none" {
                    20.0
                } else {
                    ((st.num(size, 6.0) + 10.0) / 10.0).ceil().max(2.0) * 10.0
                }
            })
        };
        let way = match st.get("edgeStyle").unwrap_or("none") {
            "orthogonalEdgeStyle"
            | "segmentEdgeStyle"
            | "topToBottomEdgeStyle"
            | "sideToSideEdgeStyle" => Way::Square(
                jetty("sourceJettySize", "startArrow", "startSize", "none"),
                jetty("targetJettySize", "endArrow", "endSize", "classic"),
            ),
            "elbowEdgeStyle" => Way::Elbow(st.get("elbow") == Some("vertical")),
            "entityRelationEdgeStyle" => Way::Entity(st.num("segment", 30.0)),
            _ => Way::Straight,
        };
        route::route(way, &s, &t, &hints)
    }

    /// The label with the values it names filled in.
    fn value(&self, i: usize) -> String {
        let c = &self.cells[i];
        if !c.filled_in || !c.value.contains('%') {
            return c.value.clone();
        }
        let find = |key: &str| {
            let mut at = Some(i);
            for _ in 0..64 {
                let c = &self.cells[at?];
                if let Some(v) = c.data.iter().find(|d| d.0 == key && key != "label") {
                    return Some(v.1.clone());
                }
                at = c.parent;
            }
            None
        };
        let mut out = String::new();
        let mut rest = c.value.as_str();
        while let Some(a) = rest.find('%') {
            out.push_str(&rest[..a]);
            let tail = &rest[a + 1..];
            let key = tail.find('%').map(|b| &tail[..b]);
            let known = key.filter(|k| !k.is_empty()).and_then(|k| {
                find(k).or_else(|| {
                    let page = self.page.iter().find(|p| p.0 == k)?;
                    Some(page.1.clone())
                })
            });
            match (key, known) {
                (Some(k), Some(v)) => {
                    out.push_str(&v);
                    rest = &tail[k.len() + 1..];
                }
                _ => {
                    out.push('%');
                    rest = tail;
                }
            }
        }
        out.push_str(rest);
        out
    }

    /// A colour of cell `i`, which may be its parent's.
    fn colour(&self, i: usize, key: &str, default: Option<Rgba>) -> Option<Rgba> {
        let mut at = i;
        for _ in 0..64 {
            let st = &self.styles[at];
            match (st.get(key), self.cells[at].parent) {
                (Some("inherit" | "swimlane"), Some(p)) => at = p,
                _ => return st.colour(key, default),
            }
        }
        default
    }

    fn fill(&mut self, path: BezPath, paint: Paint) {
        self.ops.push(Op::Fill {
            path,
            even_odd: false,
            paint,
        });
    }

    fn grow(&mut self, r: Rect, by: Affine) {
        for (x, y) in [(r.x0, r.y0), (r.x1, r.y0), (r.x1, r.y1), (r.x0, r.y1)] {
            let p = by * Point::new(x, y);
            grow(&mut self.bounds, p.x, p.y);
        }
    }

    fn vertex(&mut self, i: usize) {
        let Some(r) = self.boxes[i] else { return };
        let on_line = self.cells[i].parent.is_some_and(|p| self.cells[p].edge);
        if !on_line {
            self.out.shapes += 1;
        }
        let shape = self.styles[i].shape();
        let turn = self.styles[i].num("rotation", 0.0);
        let rot = Affine::rotate_about(turn.to_radians(), r.center());
        let margin = if r.width() > 0.0 || r.height() > 0.0 {
            self.grow(r, rot);
            self.shape(i, shape, r, rot)
        } else {
            [0.0; 4]
        };
        if shape == "image" || self.styles[i].get("image").is_some() {
            self.picture(i, shape, r, rot);
        }
        let st = &self.styles[i];
        let mut rect = r;
        let lane = matches!(shape, "swimlane" | "table");
        let upright = st.off("horizontal");
        if lane {
            let head = st.num("startSize", if shape == "table" { 0.0 } else { 40.0 });
            if upright {
                rect.x1 = r.x0 + head.clamp(0.0, r.width());
            } else {
                rect.y1 = r.y0 + head.clamp(0.0, r.height());
            }
        } else {
            match st.get("labelPosition") {
                Some("left") => rect = rect - Vec2::new(r.width(), 0.0),
                Some("right") => rect = rect + Vec2::new(r.width(), 0.0),
                _ => {}
            }
            match st.get("verticalLabelPosition") {
                Some("top") => rect = rect - Vec2::new(0.0, r.height()),
                Some("bottom") => rect = rect + Vec2::new(0.0, r.height()),
                _ => {}
            }
            if st.flag("boundedLbl") || matches!(shape, "umlLifeline") {
                rect = Rect::new(
                    rect.x0 + margin[0],
                    rect.y0 + margin[1],
                    (rect.x1 - margin[2]).max(rect.x0 + margin[0]),
                    (rect.y1 - margin[3]).max(rect.y0 + margin[1]),
                );
            }
            if shape == "umlFrame" {
                rect.x1 = r.x0 + st.num("width", 60.0).min(r.width());
                rect.y1 = r.y0 + st.num("height", 30.0).min(r.height());
            }
        }
        let place = Place {
            rect,
            turn: (turn, r.center()),
            up: upright,
            wrap: st.get("whiteSpace") == Some("wrap") && rect.width() > 0.0,
            cut: st.get("overflow") == Some("hidden"),
        };
        self.label(i, &place);
    }

    /// Draws the figure of a vertex; the room its label leaves.
    fn shape(&mut self, i: usize, shape: &str, r: Rect, rot: Affine) -> [f64; 4] {
        let st = &self.styles[i];
        let opacity = st.num("opacity", 100.0) / 100.0;
        let fill = self
            .colour(i, "fillColor", Some(WHITE))
            .map(|f| faded(f, opacity * st.num("fillOpacity", 100.0) / 100.0));
        let stroke = self
            .colour(i, "strokeColor", Some(BLACK))
            .map(|s| faded(s, opacity * st.num("strokeOpacity", 100.0) / 100.0));
        let width = st.num("strokeWidth", 1.0).max(0.0);
        // Turned by quarters inside its box, and mirrored.
        let quarter = match st.get("direction") {
            Some("south") => 1,
            Some("west") => 2,
            Some("north") => 3,
            _ => 0,
        };
        let (w, h) = if quarter % 2 == 1 {
            (r.height(), r.width())
        } else {
            (r.width(), r.height())
        };
        let (mut fx, mut fy) = (st.flag("flipH"), st.flag("flipV"));
        if quarter % 2 == 1 {
            std::mem::swap(&mut fx, &mut fy);
        }
        let sign = |f: bool| if f { -1.0 } else { 1.0 };
        let into = rot
            * Affine::translate(r.center().to_vec2())
            * Affine::rotate(quarter as f64 * std::f64::consts::FRAC_PI_2)
            * Affine::scale_non_uniform(sign(fx), sign(fy))
            * Affine::translate((-w / 2.0, -h / 2.0));
        let name = match shape {
            "image" => {
                // Only a frame and a ground, when it has them.
                let ground = st.colour("imageBackground", None);
                let frame = st.colour("imageBorder", None);
                let path = into * Rect::new(0.0, 0.0, w, h).to_path(0.05);
                if let Some(c) = ground {
                    self.fill(path.clone(), Paint::Solid(faded(c, opacity)));
                }
                if let Some(c) = frame {
                    self.ops.push(Op::Stroke {
                        path,
                        stroke: Stroke::new(width),
                        paint: Paint::Solid(faded(c, opacity)),
                    });
                }
                return [0.0; 4];
            }
            s => s,
        };
        let gradient = self.colour(i, "gradientColor", None).zip(fill);
        let shadow = st.flag("shadow") && fill.is_some_and(|f| f[3] > 0);
        if let Some((ops, missed)) = self.library(i, name, (w, h), into, shadow) {
            self.ops.extend(ops);
            self.out.approximated += usize::from(missed);
            return [0.0; 4];
        }
        let found = figure(name, st, w, h);
        let known = found.is_some();
        let f: Figure = found
            .or_else(|| figure("rect", st, w, h))
            .unwrap_or_default();
        let paint = match gradient {
            Some((to, from)) => Some(shaded(
                r,
                rot,
                st.get("gradientDirection").unwrap_or("south"),
                from,
                faded(to, opacity * st.num("fillOpacity", 100.0) / 100.0),
            )),
            None => fill.map(Paint::Solid),
        };
        let dashes = dashed(Stroke::new(width), st, width);
        // The lane under a title.
        let lane = matches!(name, "swimlane" | "table")
            .then(|| {
                let c = st.colour("swimlaneFillColor", None)?;
                Some(faded(c, opacity))
            })
            .flatten();
        let grid = (name == "table").then(|| self.grid(i, rot));
        let margin = turned(f.margin, quarter);
        self.out.approximated += usize::from(!known);
        if let Some(c) = lane {
            let whole = into * Rect::new(0.0, 0.0, w, h).to_path(0.05);
            self.fill(whole, Paint::Solid(c));
        }
        let body = into * f.body;
        if !body.elements().is_empty() {
            if shadow {
                let dim = faded([128, 128, 128, 255], 0.5 * opacity);
                self.fill(
                    Affine::translate((2.0, 3.0)) * body.clone(),
                    Paint::Solid(dim),
                );
            }
            if let Some(p) = paint {
                self.fill(body.clone(), p);
                if !f.shade.elements().is_empty() {
                    self.fill(into * f.shade, Paint::Solid(faded(BLACK, 0.08 * opacity)));
                }
            }
        }
        if let Some(c) = stroke
            && width > 0.0
        {
            let mut lines = into * f.lines;
            if !f.bare {
                let mut all = body;
                all.extend(lines);
                lines = all;
            }
            lines.extend(grid.unwrap_or_default());
            if !lines.elements().is_empty() {
                self.ops.push(Op::Stroke {
                    path: lines,
                    stroke: dashes,
                    paint: Paint::Solid(c),
                });
            }
        }
        margin
    }

    /// A shape of draw.io's libraries, or a stencil in the style itself, and whether a part of it
    /// is missing. `None` if it is not known or there is no room left for it.
    fn library(
        &self,
        i: usize,
        name: &str,
        (w, h): (f64, f64),
        into: Affine,
        shadow: bool,
    ) -> Option<(Vec<Op>, bool)> {
        let done = |c: Canvas<'_>| (!c.full).then_some((c.ops, c.missed));
        let st = &self.styles[i];
        let share = |k: &str| (st.num(k, 100.0) / 100.0).clamp(0.0, 1.0);
        let pen = || Pen {
            fill: self.colour(i, "fillColor", Some(WHITE)),
            gradient: self.colour(i, "gradientColor", None).map(|to| {
                (
                    to,
                    st.get("gradientDirection").unwrap_or("south").to_owned(),
                )
            }),
            stroke: self.colour(i, "strokeColor", Some(BLACK)),
            width: st.num("strokeWidth", 1.0).max(0.0),
            dashed: st.flag("dashed"),
            dashes: st.get("dashPattern").map_or_else(
                || vec![3.0, 3.0],
                |p| {
                    p.split_whitespace()
                        .filter_map(|v| v.parse().ok())
                        .collect()
                },
            ),
            fixed: st.flag("fixDash"),
            join: Join::Miter,
            cap: Cap::Butt,
            miter: 10.0,
            alpha: share("opacity"),
            fill_alpha: share("fillOpacity"),
            stroke_alpha: share("strokeOpacity"),
            ink: self.colour(i, "fontColor", Some(BLACK)),
            size: st.num("fontSize", 12.0),
        };
        let all = Rect::new(0.0, 0.0, w, h);
        let packed = name
            .strip_prefix("stencil(")
            .and_then(|s| s.strip_suffix(')'));
        if let Some(packed) = packed {
            let mut c = Canvas::new(into, pen(), shadow, self.room);
            stencil::brought(packed, self.room)?.draw(&mut c, all);
            return done(c);
        }
        if !name.starts_with("mxgraph.") {
            return None;
        }
        if let Some(s) = stencil::named(name) {
            let mut c = Canvas::new(into, pen(), shadow, self.room);
            s.draw(&mut c, all);
            return done(c);
        }
        let script = stencil::script(name)?;
        let hex = |k: &str, default| {
            self.colour(i, k, default)
                .map(|c| format!("#{:02x}{:02x}{:02x}{:02x}", c[0], c[1], c[2], c[3]))
        };
        let mut c = Canvas::new(into, pen(), shadow, self.room);
        script.draw(&mut c, (w, h), &|k| match k {
            "fillColor" => Some(hex(k, Some(WHITE)).unwrap_or_else(|| "none".into())),
            "strokeColor" => Some(hex(k, Some(BLACK)).unwrap_or_else(|| "none".into())),
            "gradientColor" => hex(k, None),
            k => st.get(k).map(str::to_owned),
        });
        done(c)
    }

    /// The lines between a table's rows and columns.
    fn grid(&self, i: usize, rot: Affine) -> BezPath {
        let st = &self.styles[i];
        let mut p = BezPath::new();
        let rows: Vec<usize> = self.cells[i]
            .kids
            .iter()
            .copied()
            .filter(|&k| self.shown[k] && self.cells[k].vertex)
            .collect();
        for (n, &row) in rows.iter().enumerate() {
            let Some(r) = self.boxes[row] else { continue };
            if n + 1 < rows.len() && !st.off("rowLines") {
                p.move_to((r.x0, r.y1));
                p.line_to((r.x1, r.y1));
            }
            let cols: Vec<Rect> = self.cells[row]
                .kids
                .iter()
                .filter(|&&k| self.shown[k])
                .filter_map(|&k| self.boxes[k])
                .collect();
            if !st.off("columnLines") {
                for c in cols.iter().take(cols.len().saturating_sub(1)) {
                    p.move_to((c.x1, r.y0));
                    p.line_to((c.x1, r.y1));
                }
            }
        }
        rot * p
    }

    fn picture(&mut self, i: usize, shape: &str, r: Rect, rot: Affine) {
        let st = &self.styles[i];
        let src = st.get("image").unwrap_or("");
        // `data:image/png,<base64>` in draw.io's style (the `;base64` is dropped there).
        let bytes = src
            .strip_prefix("data:")
            .and_then(|r| r.split_once(','))
            .and_then(|(_, b)| {
                crate::base64(b).or_else(|| Some(crate::percent_decode(b).into_bytes()))
            });
        let image = match (bytes, self.images) {
            (Some(b), Some(dec)) => Image::decode(dec, &b),
            _ => None,
        };
        let Some(image) = image else {
            self.out.missing_pictures += 1;
            return;
        };
        let (iw, ih) = (f64::from(image.width), f64::from(image.height));
        // An image fills its shape; a labelled box has it at one side.
        let mut at = r;
        if shape != "image" {
            let (w, h) = (st.num("imageWidth", 24.0), st.num("imageHeight", 24.0));
            let gap = st.num("spacing", 2.0) + 5.0;
            let x = match st.get("imageAlign") {
                Some("center") => r.x0 + (r.width() - w) / 2.0,
                Some("right") => r.x1 - w - gap,
                _ => r.x0 + gap,
            };
            let y = match st.get("imageVerticalAlign") {
                Some("top") => r.y0 + gap,
                Some("bottom") => r.y1 - h - gap,
                _ => r.y0 + (r.height() - h) / 2.0,
            };
            at = Rect::new(x, y, x + w, y + h);
        }
        if !st.off("imageAspect") {
            let k = (at.width() / iw).min(at.height() / ih);
            at = Rect::from_center_size(at.center(), (iw * k, ih * k));
        }
        let sign = |k: &str| if st.flag(k) { -1.0 } else { 1.0 };
        let transform = rot
            * Affine::translate(at.center().to_vec2())
            * Affine::scale_non_uniform(
                sign("flipH") * at.width() / iw,
                sign("flipV") * at.height() / ih,
            )
            * Affine::translate((-iw / 2.0, -ih / 2.0));
        let opacity = (st.num("opacity", 100.0) / 100.0) as f32;
        self.ops.push(Op::Image {
            image: Arc::new(image),
            transform,
            opacity,
        });
    }

    /// Writes the label of cell `i`.
    fn label(&mut self, i: usize, place: &Place) {
        let value = self.value(i);
        let st = &self.styles[i];
        if value.is_empty() || st.flag("noLabel") {
            return;
        }
        let align = match st.get("align") {
            Some("left") => HAlign::Left,
            Some("right") => HAlign::Right,
            _ => HAlign::Centre,
        };
        let fs = st.num("fontStyle", 0.0) as u32;
        let ink = self.colour(i, "fontColor", Some(BLACK)).unwrap_or(BLACK);
        let look = rich::Look {
            family: st.get("fontFamily").unwrap_or("Helvetica").to_owned(),
            size: st.num("fontSize", 12.0),
            bold: fs & 1 != 0,
            italic: fs & 2 != 0,
            underline: fs & 4 != 0,
            strike: fs & 8 != 0,
            colour: faded(ink, st.num("textOpacity", 100.0) / 100.0),
            rise: 0.0,
        };
        let marked = st.get("html").map_or_else(
            || value.contains("</") || value.contains("<br"),
            |v| v == "1",
        );
        let paragraphs = if marked {
            rich::html(&value, &look, align)
        } else {
            rich::plain(&value, &look, align)
        };
        // The box inside the spacing.
        let gap = st.num("spacing", 2.0);
        let room = |k: &str| st.num(k, 0.0) + gap;
        let r = place.rect;
        let (w, h) = if place.up {
            (r.height(), r.width())
        } else {
            (r.width(), r.height())
        };
        let (left, top) = (room("spacingLeft"), room("spacingTop"));
        let (right, bottom) = (room("spacingRight"), room("spacingBottom"));
        let turn = Affine::rotate_about(place.turn.0.to_radians(), place.turn.1)
            * Affine::translate(r.center().to_vec2())
            * Affine::rotate(if place.up {
                -std::f64::consts::FRAC_PI_2
            } else {
                0.0
            })
            * Affine::translate((-w / 2.0, -h / 2.0));
        let mut b = TextBlock::new(
            turn * Affine::translate((left, top)),
            if place.wrap {
                (w - left - right).max(1.0)
            } else {
                w - left - right
            },
            h - top - bottom,
        );
        b.wrap = place.wrap;
        b.valign = match st.get("verticalAlign") {
            Some("top") => VAlign::Top,
            Some("bottom") => VAlign::Bottom,
            _ => VAlign::Middle,
        };
        b.paragraphs = paragraphs;
        let Some(extent) = b.extent() else { return };
        let ground = st.colour("labelBackgroundColor", None);
        let ground = match st.get("labelBackgroundColor") {
            Some("default") => Some(self.background),
            _ => ground,
        };
        let frame = st.colour("labelBorderColor", None);
        let inner = Rect::new(0.0, 0.0, b.width, b.height);
        let cut = place.cut
            && (extent.x0 < inner.x0 - 1.0
                || extent.y0 < inner.y0 - 1.0
                || extent.x1 > inner.x1 + 1.0
                || extent.y1 > inner.y1 + 1.0);
        let path = b.transform * extent.inflate(1.0, 0.0).to_path(0.05);
        if let Some(c) = ground {
            self.fill(path.clone(), Paint::Solid(c));
        }
        if let Some(c) = frame {
            self.ops.push(Op::Stroke {
                path,
                stroke: Stroke::new(1.0),
                paint: Paint::Solid(c),
            });
        }
        if cut {
            self.ops.push(Op::PushClip {
                path: turn * Rect::new(0.0, 0.0, w, h).to_path(0.05),
                even_odd: false,
            });
        } else {
            self.grow(extent, b.transform);
        }
        self.ops.push(Op::Text(Box::new(b)));
        if cut {
            self.ops.push(Op::Pop);
        }
    }

    fn edge(&mut self, i: usize) {
        let Some(pts) = self.routes[i].clone().filter(|p| p.len() > 1) else {
            return;
        };
        self.out.connectors += 1;
        for p in &pts {
            grow(&mut self.bounds, p.x, p.y);
        }
        let st = &self.styles[i];
        let opacity = st.num("opacity", 100.0) / 100.0;
        let width = st.num("strokeWidth", 1.0).max(0.0);
        let ink = self
            .colour(i, "strokeColor", Some(BLACK))
            .map(|c| faded(c, opacity));
        let inside = self.colour(i, "fillColor", None).map(|c| faded(c, opacity));
        let mut ops = Vec::new();
        if let Some(ink) = ink {
            let paint = Paint::Solid(ink);
            match st.shape() {
                "flexArrow" | "arrow" => ops.extend(thick(st, &pts, width, inside, &paint)),
                shape if shape.starts_with("mxgraph.arrows2.wedgeArrow") => {
                    ops.extend(wedge(st, &pts, width, inside, &paint));
                }
                shape => {
                    let tube = matches!(shape, "link" | "pipe" | "filledEdge");
                    line(&mut ops, st, &pts, width, tube.then_some(inside), &paint);
                }
            }
        }
        self.ops.append(&mut ops);
        let c = &self.cells[i];
        if !c.value.is_empty() {
            let g = &c.geometry;
            let at = along(&pts, g.relative.then_some((g.x, g.y))) + g.offset;
            let place = Place {
                rect: Rect::from_points(at, at),
                turn: (0.0, at),
                up: self.styles[i].off("horizontal"),
                wrap: false,
                cut: false,
            };
            self.label(i, &place);
        }
    }
}

/// A place on a line: from −1 at its start to 1 at its end, and so far off it.
fn along(pts: &[Point], at: Option<(f64, f64)>) -> Point {
    let (x, off) = at.unwrap_or_default();
    let long: f64 = pts.windows(2).map(|w| (w[1] - w[0]).hypot()).sum();
    let mut left = (x / 2.0 + 0.5) * long;
    let last = pts.len().saturating_sub(2);
    for (k, w) in pts.windows(2).enumerate() {
        let v = w[1] - w[0];
        let len = v.hypot();
        if left <= len || k == last {
            if len < 1e-9 {
                return w[0];
            }
            let u = v / len;
            return w[0] + u * left + Vec2::new(u.y, -u.x) * off;
        }
        left -= len;
    }
    pts.first().copied().unwrap_or_default()
}

/// The path through `pts`: bent through them, or with its corners cut round.
fn path(pts: &[Point], curved: bool, round: f64) -> BezPath {
    let mut p = BezPath::new();
    let [first, mid @ .., last] = pts else {
        return p;
    };
    p.move_to(*first);
    if curved && !mid.is_empty() {
        for (k, q) in mid.iter().enumerate() {
            let to = mid.get(k + 1).map_or(*last, |n| q.midpoint(*n));
            p.quad_to(*q, to);
        }
        return p;
    }
    let near = |a: Point, b: Point| {
        let v = b - a;
        let len = v.hypot().max(1e-9);
        a + v * (round.min(len / 2.0) / len)
    };
    for k in 1..pts.len() - 1 {
        if round > 0.0 {
            p.line_to(near(pts[k], pts[k - 1]));
            p.quad_to(pts[k], near(pts[k], pts[k + 1]));
        } else {
            p.line_to(pts[k]);
        }
    }
    p.line_to(*last);
    p
}

/// A plain line with its ends; `tube` for one drawn as two lines, filled between them.
fn line(
    ops: &mut Vec<Op>,
    st: &Style,
    pts: &[Point],
    width: f64,
    tube: Option<Option<Rgba>>,
    paint: &Paint,
) {
    let mut run = pts.to_vec();
    let mut ends = Vec::new();
    for (key, size, fill, default) in [
        ("endArrow", "endSize", "endFill", "classic"),
        ("startArrow", "startSize", "startFill", "none"),
    ] {
        // The last place the line comes from, not one on the tip itself.
        let tip = run[run.len() - 1];
        let from = run
            .iter()
            .rev()
            .copied()
            .find(|p| (*p - tip).hypot() > 1e-6)
            .unwrap_or(tip);
        let kind = st.get(key).unwrap_or(default);
        // How far a pointed end's own line sticks out.
        let sharp = match kind {
            "diamond" => std::f64::consts::FRAC_1_SQRT_2,
            "diamondThin" => 0.9862,
            k if k.contains("lassic") || k.contains("lock") || k.contains("pen") => 1.118,
            "async" => 1.118,
            _ => 0.0,
        };
        let extra = if kind.starts_with("ER") || matches!(kind, "dash" | "cross" | "box") {
            1.0
        } else {
            0.0
        };
        let long = match kind {
            "oval" | "circle" | "circlePlus" => st.num(size, 6.0),
            _ => st.num(size, 6.0) + width + extra,
        };
        let back = heads::draw(
            &mut ends,
            &heads::End {
                kind,
                tip,
                from,
                long,
                off: sharp * width,
                filled: !st.off(fill),
                paint,
                width,
            },
        );
        heads::shorten(&mut run, back);
        run.reverse();
    }
    let round = if st.flag("rounded") {
        st.num("arcSize", 20.0) / 2.0
    } else {
        0.0
    };
    let p = path(&run, st.flag("curved"), round);
    if let Some(inside) = tube {
        // The outline is what a wide line leaves around a narrower one.
        let gap = st
            .num("width", if st.shape() == "link" { 4.0 } else { 10.0 })
            .max(1.0);
        ops.push(Op::Stroke {
            path: p.clone(),
            stroke: Stroke::new(gap + width).with_caps(Cap::Butt),
            paint: paint.clone(),
        });
        ops.push(Op::Stroke {
            path: p,
            stroke: Stroke::new((gap - width).max(0.1)).with_caps(Cap::Butt),
            paint: Paint::Solid(inside.unwrap_or(WHITE)),
        });
    } else if width > 0.0 {
        ops.push(Op::Stroke {
            path: p,
            stroke: dashed(Stroke::new(width), st, width).with_caps(Cap::Butt),
            paint: paint.clone(),
        });
    }
    ops.append(&mut ends);
}

/// A bond that points out of the page, a filled wedge, or into it, a wedge of strokes.
fn wedge(st: &Style, pts: &[Point], width: f64, inside: Option<Rgba>, paint: &Paint) -> Vec<Op> {
    let (from, to) = (pts[0], pts[pts.len() - 1]);
    let along = to - from;
    let long = along.hypot();
    let wide = st.num("startWidth", 20.0).max(0.0);
    if long < 1e-6 {
        return Vec::new();
    }
    let side = Vec2::new(along.y, -along.x) * (wide / long);
    let mut path = BezPath::new();
    let mut ops = Vec::new();
    if st.shape() == "mxgraph.arrows2.wedgeArrow" {
        path.move_to(from + side);
        path.line_to(from - side);
        path.line_to(to);
        path.close_path();
        ops.extend(inside.map(|c| Op::Fill {
            path: path.clone(),
            paint: Paint::Solid(c),
            even_odd: false,
        }));
    } else {
        let n = if st.shape().ends_with('2') {
            (long / st.num("stepSize", 10.0).max(0.1))
                .floor()
                .clamp(1.0, 1000.0)
        } else {
            8.0
        };
        for i in 0..=n as u32 {
            let t = f64::from(i) / n;
            // The last one would be a point.
            let half = side * if t < 1.0 { 1.0 - t } else { 0.02 };
            path.move_to(from + along * t + half);
            path.line_to(from + along * t - half);
        }
    }
    if width > 0.0 {
        ops.push(Op::Stroke {
            path,
            stroke: dashed(Stroke::new(width), st, width),
            paint: paint.clone(),
        });
    }
    ops
}

/// A thick arrow: its outline around the line.
fn thick(st: &Style, pts: &[Point], width: f64, inside: Option<Rgba>, paint: &Paint) -> Vec<Op> {
    let (body, wide) = (
        st.num("width", 10.0).max(1.0) / 2.0,
        st.num("endWidth", 20.0) / 2.0,
    );
    let (body0, wide0) = (body, st.num("startWidth", 20.0) / 2.0);
    let mut run = pts.to_vec();
    run.dedup_by(|a, b| (*a - *b).hypot() < 1e-6);
    if run.len() < 2 {
        return Vec::new();
    }
    let long = |k: &str| st.num(k, 6.0) * 3.0;
    let ends = [
        (st.get("startArrow").unwrap_or("none") != "none").then(|| long("startSize")),
        (st.get("endArrow").unwrap_or("classic") != "none").then(|| long("endSize")),
    ];
    let tips = [run[0], run[run.len() - 1]];
    if let Some(l) = ends[1] {
        heads::shorten(&mut run, l);
    }
    run.reverse();
    if let Some(l) = ends[0] {
        heads::shorten(&mut run, l);
    }
    run.reverse();
    // One side there, the other side back.
    let n = run.len();
    let edge = |k: usize, sign: f64| {
        let unit = |a: Point, b: Point| {
            let v = b - a;
            let len = v.hypot();
            if len > 1e-9 { v / len } else { Vec2::ZERO }
        };
        let before = if k > 0 {
            unit(run[k - 1], run[k])
        } else {
            Vec2::ZERO
        };
        let after = if k + 1 < n {
            unit(run[k], run[k + 1])
        } else {
            Vec2::ZERO
        };
        let sum = before + after;
        let u = if sum.hypot() > 1e-6 {
            sum / sum.hypot()
        } else {
            before
        };
        // Wider at a corner, by as much as it bends.
        let c = if k > 0 && k + 1 < n {
            (before.dot(u)).max(0.3)
        } else {
            1.0
        };
        (Vec2::new(-u.y, u.x) * sign / c, u)
    };
    let mut there = Vec::new();
    let mut back = Vec::new();
    for (k, p) in run.iter().enumerate() {
        let (side, _) = edge(k, 1.0);
        there.push(*p + side * body);
        back.push(*p - side * body);
    }
    let mut out = Vec::new();
    if ends[0].is_some() {
        let (side, _) = edge(0, 1.0);
        out.extend([
            run[0] - side * (body0 + wide0),
            tips[0],
            run[0] + side * (body0 + wide0),
        ]);
    }
    out.extend(there);
    if ends[1].is_some() {
        let (side, _) = edge(n - 1, 1.0);
        let last = run[n - 1];
        out.extend([
            last + side * (body + wide),
            tips[1],
            last - side * (body + wide),
        ]);
    }
    out.extend(back.into_iter().rev());
    let mut p = BezPath::new();
    for (k, q) in out.into_iter().enumerate() {
        if k == 0 {
            p.move_to(q);
        } else {
            p.line_to(q);
        }
    }
    p.close_path();
    let mut ops = Vec::new();
    if let Some(c) = inside {
        ops.push(Op::Fill {
            path: p.clone(),
            even_odd: false,
            paint: Paint::Solid(c),
        });
    }
    ops.push(Op::Stroke {
        path: p,
        stroke: dashed(Stroke::new(width), st, width),
        paint: paint.clone(),
    });
    ops
}

/// A fill that runs from one colour to another.
fn shaded(r: Rect, rot: Affine, way: &str, from: Rgba, to: Rgba) -> Paint {
    let c = r.center();
    let stops = vec![
        Stop {
            offset: 0.0,
            color: from,
        },
        Stop {
            offset: 1.0,
            color: to,
        },
    ];
    let (a, b) = match way {
        "radial" => {
            return Paint::Radial {
                transform: rot
                    * Affine::translate(c.to_vec2())
                    * Affine::scale_non_uniform(r.width() / 2.0, r.height() / 2.0),
                stops,
            };
        }
        "north" => ((c.x, r.y1), (c.x, r.y0)),
        "east" => ((r.x0, c.y), (r.x1, c.y)),
        "west" => ((r.x1, c.y), (r.x0, c.y)),
        _ => ((c.x, r.y0), (c.x, r.y1)),
    };
    Paint::Linear {
        start: rot * Point::from(a),
        end: rot * Point::from(b),
        stops,
    }
}

/// Room left at the sides, after so many quarter turns to the right.
fn turned(m: [f64; 4], quarters: usize) -> [f64; 4] {
    // Left, top, right, bottom each become the next one.
    let mut out = m;
    out.rotate_right(quarters % 4);
    out
}

fn dashed(s: Stroke, st: &Style, width: f64) -> Stroke {
    if !st.flag("dashed") {
        return s;
    }
    let scale = if st.flag("fixDash") { 1.0 } else { width };
    let pattern: Vec<f64> = st
        .get("dashPattern")
        .map(|p| {
            p.split_whitespace()
                .filter_map(|v| v.parse::<f64>().ok())
                .map(|v| v * scale)
                .collect()
        })
        .filter(|v: &Vec<f64>| {
            !v.is_empty() && v.iter().all(|x| *x >= 0.0) && v.iter().sum::<f64>() > 0.01
        })
        .unwrap_or_else(|| vec![3.0 * scale, 3.0 * scale]);
    s.with_dashes(0.0, pattern)
}

#[cfg(test)]
mod tests;
