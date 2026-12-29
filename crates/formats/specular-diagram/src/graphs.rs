//! Graphs whose nodes have places: GraphML as yEd and yFiles write it (`.graphml`), GML
//! (`graph [ node [ … ] ]`, by yEd, Gephi, igraph and others) and GEXF (Gephi). One that only
//! says what is joined to what has nothing to draw.

use std::collections::HashMap;
use std::sync::Arc;

use specular_drawpage::kurbo::{Line, Vec2};
use specular_drawpage::xml::{self, attr, roxmltree::Node};
use specular_drawpage::{
    Affine, BezPath, HAlign, Image, ImageDecoder, Point, Rect, Rgba, Shape, VAlign,
};

use crate::pen::{Bend, Font, Ink, Pen, Tip, measure, middle};
use crate::{Diagram, Error, MAX_ELEMENTS, base64, colour};

const BLACK: Rgba = [0, 0, 0, 255];
const WHITE: Rgba = [255, 255, 255, 255];

fn head(d: &[u8]) -> String {
    let h = String::from_utf8_lossy(&d[..d.len().min(4096)]).into_owned();
    h.trim_start_matches('\u{feff}').trim_start().to_owned()
}

/// Whether `d` is GraphML with a drawing, GEXF, or a graph in GML (not a map in GML).
pub fn is_graph(d: &[u8]) -> bool {
    let h = head(d);
    if h.starts_with('<') {
        return h.contains("<graphml") && h.contains("yworks.com") || h.contains("<gexf");
    }
    // Comments and what made it come first.
    h.lines().map(str::trim_start).any(|l| {
        let rest = l.strip_prefix("graph").map(str::trim_start);
        rest.is_some_and(|r| r.is_empty() || r.starts_with('['))
    }) && !h.contains('{')
}

#[derive(Clone, Default)]
struct Label {
    text: String,
    /// Its corner and size on the page; none is in the middle of its owner.
    at: Option<Rect>,
    font: Option<Font>,
    left: bool,
    back: Option<Rgba>,
    line: Option<Rgba>,
    turn: f64,
}

struct Spot {
    id: String,
    r: Rect,
    /// draw.io's name of its shape, and the settings of that.
    shape: (&'static str, &'static str),
    ink: Ink,
    labels: Vec<Label>,
    image: Option<Arc<Image>>,
    /// Sections of a UML class: attributes, then methods.
    parts: Vec<String>,
}

struct Tie {
    from: String,
    to: String,
    /// Where it leaves and arrives, from the middle of each node.
    offs: (Vec2, Vec2),
    points: Vec<Point>,
    ink: Ink,
    tips: [Tip; 2],
    bend: Bend,
    labels: Vec<Label>,
}

#[derive(Default)]
struct Graph {
    spots: Vec<Spot>,
    ties: Vec<Tie>,
    lost: usize,
    back: Option<Rgba>,
    /// The lines lie under the nodes.
    under: bool,
}

/// Reads a graph as one page; its nodes must have places.
pub fn open_graph(d: &[u8], images: Option<ImageDecoder>) -> Result<Diagram, Error> {
    let text = xml::text_of(d).unwrap_or_else(|| d.iter().map(|b| char::from(*b)).collect());
    let g = if text.trim_start().starts_with('<') {
        let doc = xml::parse(&text).map_err(|e| Error::Malformed(e.to_string()))?;
        let root = doc.root_element();
        match root.tag_name().name() {
            "graphml" => graphml(root, images.as_ref()),
            "gexf" => gexf(root),
            _ => return Err(Error::Malformed("not a graph".into())),
        }
    } else {
        gml(&text)?
    };
    if g.spots.is_empty() {
        return Err(Error::Unsupported("the graph has no layout".into()));
    }
    Ok(draw(g))
}

fn num(n: Node, k: &str) -> Option<f64> {
    let v = attr(n, k)?.trim().parse::<f64>().ok()?;
    (v.is_finite() && v.abs() < 1e8).then_some(v)
}

fn draw(g: Graph) -> Diagram {
    let mut pen = Pen::new();
    let mut found: HashMap<&str, usize> = HashMap::new();
    for (i, s) in g.spots.iter().enumerate() {
        found.entry(&s.id).or_insert(i);
    }
    if !g.under {
        g.spots.iter().for_each(|s| spot(&mut pen, s));
    }
    let mut ties = 0;
    for t in &g.ties {
        let (Some(&a), Some(&b)) = (found.get(&*t.from), found.get(&*t.to)) else {
            continue;
        };
        ties += 1;
        tie(&mut pen, t, &g.spots[a], &g.spots[b]);
    }
    if g.under {
        g.spots.iter().for_each(|s| spot(&mut pen, s));
    }
    Diagram {
        shapes: g.spots.len(),
        connectors: ties,
        missing_pictures: g.lost,
        approximated: 0,
        pages: vec![pen.page("", g.back.unwrap_or(WHITE))],
    }
}

fn spot(pen: &mut Pen, s: &Spot) {
    let still = Affine::IDENTITY;
    if let Some(i) = &s.image {
        pen.picture(i, s.r, still, 1.0);
    } else {
        pen.known(s.shape.0, s.shape.1, s.r, still, &s.ink);
    }
    for l in &s.labels {
        label(pen, l, s.r);
    }
    // Under the name of a class.
    let mut y = s
        .labels
        .iter()
        .filter_map(|l| l.at)
        .map(|r| r.y1)
        .fold(s.r.y0, f64::max)
        + 4.0;
    let font = Font::new("Dialog", 12.0, BLACK);
    for p in &s.parts {
        let line = [Point::new(s.r.x0, y), Point::new(s.r.x1, y)];
        pen.line(&line, Bend::Straight, &s.ink, [None, None]);
        let at = Rect::new(s.r.x0 + 4.0, y + 4.0, s.r.x1, y + 5.0);
        let how = (HAlign::Left, VAlign::Top);
        let seen = pen.text(p, at, &font, how, still, false);
        y = seen.map_or(y + 8.0, |r| r.y1 + 4.0);
    }
}

fn label(pen: &mut Pen, l: &Label, owner: Rect) {
    let usual = Font::new("Dialog", 12.0, BLACK);
    let font = l.font.as_ref().unwrap_or(&usual);
    let at = l.at.unwrap_or(owner);
    let turn = Affine::rotate_about(l.turn.to_radians(), at.center());
    if l.back.is_some() || l.line.is_some() {
        let ink = Ink {
            fill: l.back,
            line: l.line,
            width: 1.0,
            dash: Vec::new(),
        };
        pen.draw(turn * at.to_path(0.1), &ink);
    }
    let how = (
        if l.left { HAlign::Left } else { HAlign::Centre },
        VAlign::Middle,
    );
    pen.text(&l.text, at, font, how, turn, false);
}

/// Where the line from `inside` to `out` leaves the shape.
fn leaves(s: &Spot, inside: Point, out: Point) -> Point {
    let box_ = Rect::new(s.r.x0, s.r.y0, s.r.x1, s.r.y1);
    let (body, _) = crate::drawio::outline(s.shape.0, s.shape.1, box_.width(), box_.height())
        .filter(|_| s.image.is_none())
        .unwrap_or_else(|| {
            (
                Rect::from_origin_size(Point::ZERO, box_.size()).to_path(0.1),
                BezPath::new(),
            )
        });
    let to = Affine::translate(box_.origin().to_vec2());
    let line = Line::new(inside, out);
    // The furthest crossing on the way out.
    let cuts = (to * body)
        .segments()
        .flat_map(|p| p.intersect_line(line))
        .map(|c| c.line_t)
        .fold(None, |a: Option<f64>, t| Some(a.map_or(t, |a| a.max(t))));
    cuts.map_or(inside, |t| inside.lerp(out, t.clamp(0.0, 1.0)))
}

fn tie(pen: &mut Pen, t: &Tie, a: &Spot, b: &Spot) {
    let (from, to) = (a.r.center() + t.offs.0, b.r.center() + t.offs.1);
    let mut pts = vec![from];
    pts.extend(&t.points);
    pts.push(to);
    // Bends that lie inside a node do not show.
    while pts.len() > 2 && a.r.contains(pts[1]) {
        pts.remove(1);
    }
    while pts.len() > 2 && b.r.contains(pts[pts.len() - 2]) {
        pts.remove(pts.len() - 2);
    }
    let n = pts.len();
    if n == 2 && a.r.contains(from) && a.r.contains(to) {
        // To itself: a loop above the corner.
        let c = Point::new(a.r.x1, a.r.y0);
        let d = a.r.width().min(a.r.height()).max(8.0) * 0.6;
        let run = [
            c - Vec2::new(d * 0.6, 0.0),
            c + Vec2::new(-d * 0.6, -d * 1.4),
            c + Vec2::new(d * 1.4, d * 0.6),
            c + Vec2::new(0.0, d * 0.6),
        ];
        pen.line(&run, Bend::Cubic, &t.ink, t.tips);
        return;
    }
    pts[0] = leaves(a, pts[0], pts[1]);
    pts[n - 1] = leaves(b, pts[n - 1], pts[n - 2]);
    pen.line(&pts, t.bend, &t.ink, t.tips);
    for l in &t.labels {
        let size = measure(
            &l.text,
            l.font.as_ref().unwrap_or(&Font::new("Dialog", 12.0, BLACK)),
            1e4,
        );
        let at = match l.at {
            // From where the line leaves its first node.
            Some(r) => r + pts[0].to_vec2(),
            None => {
                let c = middle(&pts).map_or(from, |m| m.0);
                Rect::from_center_size(c, (size.0 + 2.0, size.1))
            }
        };
        let own = Label {
            at: Some(at),
            back: l.back.or(l.at.is_none().then_some([255, 255, 255, 200])),
            ..l.clone()
        };
        label(pen, &own, at);
    }
}

// ----- GraphML -------------------------------------------------------------------------------

fn shape_of(name: &str) -> (&'static str, &'static str) {
    match name {
        "roundrectangle" => ("rect", "rounded=1;arcSize=20"),
        "ellipse" => ("ellipse", ""),
        "diamond" => ("rhombus", ""),
        "hexagon" => ("hexagon", "size=0.1"),
        "octagon" => ("rect", "rounded=1;arcSize=30"),
        "parallelogram" => ("parallelogram", "size=0.1"),
        "triangle" => ("up", ""),
        "triangle2" => ("down", ""),
        "trapezoid" => ("trapezoid", "size=0.2"),
        "trapezoid2" => ("manualOperation", ""),
        "rectangle3d" => ("cube", "size=5"),
        "fatarrow" => ("step", "size=0.1"),
        _ => ("rect", ""),
    }
}

/// The nodes yEd has for flow charts and entity diagrams.
fn configured(name: &str) -> (&'static str, &'static str) {
    let name = name.trim_end_matches(".withShadow");
    match name.rsplit('.').next().unwrap_or(name) {
        "decision" | "relationship" | "weak_relationship" | "Gateway" => ("rhombus", ""),
        "start1" | "start2" | "onPageReference" | "attribute" | "Event" => ("ellipse", ""),
        "terminator" => ("terminator", ""),
        "cloud" => ("cloud", ""),
        "data" => ("parallelogram", "size=0.1"),
        "directData" | "dataBase" | "database" => ("cylinder3", "size=8"),
        "document" => ("document", "size=0.2"),
        "predefinedProcess" => ("process", ""),
        "storedData" => ("dataStorage", ""),
        "internalStorage" => ("internalStorage", ""),
        "sequentialData" => ("sumEllipse", ""),
        "manualInput" => ("manualInput", ""),
        "card" => ("card", "size=12"),
        "paperType" => ("tape", ""),
        "delay" => ("delay", ""),
        "display" => ("display", ""),
        "manualOperation" => ("trapezoid", ""),
        "preparation" => ("hexagon", ""),
        "loopLimit" => ("loopLimit", ""),
        "offPageReference" => ("offPageConnector", ""),
        "Activity" => ("rect", "rounded=1;arcSize=15"),
        "DataObject" | "UMLNote" => ("note", "size=12"),
        _ => ("rect", ""),
    }
}

fn tip(name: &str) -> Tip {
    Some(match name {
        "standard" | "delta" => ("block", 10.0, true),
        "white_delta" => ("block", 12.0, false),
        "short" => ("classic", 7.0, true),
        "concave" => ("classic", 10.0, true),
        "convex" => ("diamondThin", 12.0, true),
        "plain" => ("open", 9.0, true),
        "diamond" => ("diamondThin", 16.0, true),
        "white_diamond" => ("diamondThin", 16.0, false),
        "circle" => ("oval", 8.0, true),
        "transparent_circle" => ("oval", 8.0, false),
        "dash" | "t_shape" => ("baseDash", 12.0, true),
        "skewed_dash" => ("dash", 9.0, true),
        "cross" => ("cross", 9.0, true),
        "crows_foot_one" => ("ERone", 10.0, true),
        "crows_foot_many" => ("ERmany", 10.0, true),
        "crows_foot_one_mandatory" => ("ERmandOne", 10.0, true),
        "crows_foot_many_mandatory" => ("ERoneToMany", 10.0, true),
        "crows_foot_one_optional" => ("ERzeroToOne", 9.0, true),
        "crows_foot_many_optional" => ("ERzeroToMany", 9.0, true),
        _ => return None,
    })
}

fn line_of(e: Option<Node>, usual: Rgba) -> Ink {
    let mut ink = Ink::new(None, usual, 1.0);
    let Some(e) = e else { return ink };
    if let Some(c) = attr(e, "color").and_then(colour) {
        ink.line = Some(c);
    }
    ink.width = num(e, "width").unwrap_or(1.0).clamp(0.0, 500.0);
    if attr(e, "hasColor") == Some("false") {
        ink.line = None;
    }
    let w = ink.width.max(1.0);
    match attr(e, "type") {
        Some("dashed") => ink.dashed(&[6.0 * w, 4.0 * w]),
        Some("dotted") => ink.dashed(&[0.1, 3.0 * w]),
        Some("dashed_dotted") => ink.dashed(&[6.0 * w, 3.0 * w, 1.0 * w, 3.0 * w]),
        _ => ink,
    }
}

/// `y:NodeLabel` and `y:EdgeLabel`.
fn label_of(l: Node, from: Vec2) -> Option<Label> {
    let own = |n: Node| -> String {
        n.children()
            .filter_map(|c| c.is_text().then(|| c.text())?)
            .collect()
    };
    let text = own(l)
        .trim_end()
        .trim_start_matches(['\n', '\r'])
        .to_owned();
    if text.trim().is_empty() || attr(l, "visible") == Some("false") {
        return None;
    }
    let mut font = Font::new(
        attr(l, "fontFamily").unwrap_or("Dialog"),
        num(l, "fontSize").unwrap_or(12.0),
        attr(l, "textColor").and_then(colour).unwrap_or(BLACK),
    );
    let style = attr(l, "fontStyle").unwrap_or("");
    font.bold = style.starts_with("bold");
    font.italic = style.ends_with("italic");
    font.underline = attr(l, "underlinedText") == Some("true");
    let of = |has: &str, key: &str| {
        let on = attr(l, has) != Some("false");
        attr(l, key).filter(|_| on).and_then(colour)
    };
    let size = (num(l, "width"), num(l, "height"));
    let at = match (num(l, "x"), num(l, "y"), size) {
        (Some(x), Some(y), (Some(w), Some(h))) => Some(Rect::new(x, y, x + w, y + h) + from),
        _ => None,
    };
    Some(Label {
        text,
        at,
        font: Some(font),
        left: attr(l, "alignment") == Some("left"),
        back: of("hasBackgroundColor", "backgroundColor"),
        line: of("hasLineColor", "lineColor"),
        turn: num(l, "rotationAngle").unwrap_or(0.0),
    })
}

fn graphml(root: Node, images: Option<&ImageDecoder>) -> Graph {
    let mut g = Graph::default();
    let mut files: HashMap<&str, Node> = HashMap::new();
    for r in root
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "Resource")
    {
        if let Some(id) = attr(r, "id") {
            files.insert(id, r);
        }
    }
    for n in root
        .descendants()
        .filter(Node::is_element)
        .take(MAX_ELEMENTS * 20)
    {
        match n.tag_name().name() {
            "node" => {
                let id = attr(n, "id").unwrap_or("").to_owned();
                let Some(look) = drawn(n) else { continue };
                g.spots.extend(node(look, id, &files, images, &mut g.lost));
            }
            "edge" => {
                let of = |k| attr(n, k).unwrap_or("").to_owned();
                g.ties.push(edge(drawn(n), of("source"), of("target")));
            }
            _ => {}
        }
    }
    g
}

/// The drawing of a node or an edge: the first `y:…` with a place or a way in its data. Of
/// a group's two faces, the one that shows.
fn drawn<'a, 'i>(n: Node<'a, 'i>) -> Option<Node<'a, 'i>> {
    for d in xml::children(n, "data") {
        for e in d.children().filter(Node::is_element) {
            let name = e.tag_name().name();
            if name == "ProxyAutoBoundsNode" {
                let all = xml::child(e, "Realizers")?;
                let at = num(all, "active").unwrap_or(0.0) as usize;
                return all.children().filter(Node::is_element).nth(at);
            }
            if xml::child(e, "Geometry").is_some() || xml::child(e, "Path").is_some() {
                return Some(e);
            }
        }
    }
    None
}

fn node(
    e: Node,
    id: String,
    files: &HashMap<&str, Node>,
    images: Option<&ImageDecoder>,
    lost: &mut usize,
) -> Option<Spot> {
    let at = xml::child(e, "Geometry")?;
    let size = (num(at, "width")?.max(0.0), num(at, "height")?.max(0.0));
    let r = Rect::from_origin_size((num(at, "x")?, num(at, "y")?), size);
    let mut ink = line_of(xml::child(e, "BorderStyle"), BLACK);
    let fill = xml::child(e, "Fill").filter(|f| attr(*f, "hasColor") != Some("false"));
    ink.fill = fill.and_then(|f| colour(attr(f, "color")?));
    let kind = e.tag_name().name();
    let mut shape = match xml::child(e, "Shape").and_then(|s| attr(s, "type")) {
        Some(s) => shape_of(s),
        None => configured(attr(e, "configuration").unwrap_or("")),
    };
    if kind == "UMLNoteNode" {
        shape = ("note", "size=12");
    }
    let mut image = None;
    if matches!(kind, "SVGNode" | "ImageNode") {
        let model = xml::child(e, "SVGModel").unwrap_or(e);
        let of = ["SVGContent", "Image"]
            .iter()
            .find_map(|k| xml::child(model, k));
        let file = of.and_then(|c| attr(c, "refid")).and_then(|r| files.get(r));
        image = file.and_then(|f| {
            let text = xml::all_text(*f);
            let bytes = match text.contains('<') {
                true => text.trim().as_bytes().to_vec(),
                false => base64(&text)?,
            };
            Image::decode(images?, &bytes).map(Arc::new)
        });
        *lost += usize::from(image.is_none());
    }
    let mut labels: Vec<Label> = xml::children(e, "NodeLabel")
        .filter_map(|l| label_of(l, r.origin().to_vec2()))
        .collect();
    let mut parts = Vec::new();
    if let Some(u) = xml::child(e, "UML") {
        for k in ["AttributeLabel", "MethodLabel"] {
            let text = xml::child(u, k).map(xml::all_text).unwrap_or_default();
            parts.push(text.trim().to_owned());
        }
        if let Some(s) = attr(u, "stereotype").filter(|s| !s.is_empty())
            && let Some(l) = labels.first_mut()
        {
            l.text = format!("\u{ab}{s}\u{bb}\n{}", l.text);
        }
    }
    Some(Spot {
        id,
        r,
        shape,
        ink,
        labels,
        image,
        parts,
    })
}

fn edge(e: Option<Node>, from: String, to: String) -> Tie {
    let path = e.and_then(|e| xml::child(e, "Path"));
    let off = |x: &str, y: &str| {
        let of = |k| path.and_then(|p| num(p, k)).unwrap_or(0.0);
        Vec2::new(of(x), of(y))
    };
    let points = path
        .into_iter()
        .flat_map(|p| p.children().collect::<Vec<_>>());
    let points: Vec<Point> = points
        .filter(|p| p.is_element() && p.tag_name().name() == "Point")
        .filter_map(|p| Some(Point::new(num(p, "x")?, num(p, "y")?)))
        .take(10_000)
        .collect();
    let ends = e.and_then(|e| xml::child(e, "Arrows"));
    let end = |k| ends.and_then(|a| attr(a, k)).and_then(tip);
    let round = e
        .and_then(|e| xml::child(e, "BendStyle"))
        .and_then(|b| attr(b, "smoothed"));
    let kind = e.map_or("", |e| e.tag_name().name());
    let bend = match kind {
        "SplineEdge" | "ArcEdge" | "QuadCurveEdge" => Bend::Smooth,
        _ if round == Some("true") => Bend::Round(12.0),
        _ => Bend::Straight,
    };
    let labels = e
        .into_iter()
        .flat_map(|e| xml::children(e, "EdgeLabel").collect::<Vec<_>>());
    Tie {
        from,
        to,
        offs: (off("sx", "sy"), off("tx", "ty")),
        points,
        ink: line_of(e.and_then(|e| xml::child(e, "LineStyle")), BLACK),
        tips: [end("source"), end("target")],
        bend,
        labels: labels.filter_map(|l| label_of(l, Vec2::ZERO)).collect(),
    }
}

// ----- GML -----------------------------------------------------------------------------------

enum Value<'t> {
    Word(&'t str),
    List(Vec<(&'t str, Value<'t>)>),
}

type Pairs<'t> = Vec<(&'t str, Value<'t>)>;

fn pairs<'t>(s: &'t str, at: &mut usize, deep: usize, left: &mut usize) -> Pairs<'t> {
    let mut out = Vec::new();
    while let Some(k) = token(s, at) {
        if k == "]" || *left == 0 {
            break;
        }
        *left -= 1;
        match token(s, at) {
            Some("[") if deep < 40 => {
                out.push((k, Value::List(pairs(s, at, deep + 1, left))));
            }
            Some("]") | None => break,
            Some(v) => out.push((k, Value::Word(v))),
        }
    }
    out
}

/// A word, a number, a bracket or a text with its quotes; comments are left out.
fn token<'t>(s: &'t str, at: &mut usize) -> Option<&'t str> {
    let b = s.as_bytes();
    loop {
        while b.get(*at)?.is_ascii_whitespace() {
            *at += 1;
        }
        // Only at the start of a line.
        if b[*at] == b'#' && (*at == 0 || b[*at - 1] == b'\n') {
            *at += s[*at..].find('\n').unwrap_or(s.len() - *at);
            continue;
        }
        break;
    }
    let from = *at;
    match b[from] {
        b'[' | b']' => *at += 1,
        b'"' => *at += s[from + 1..].find('"').map_or(s.len() - from, |n| n + 2),
        _ => {
            let long = s[from..].find(|c: char| c.is_ascii_whitespace() || c == '[' || c == ']');
            *at += long.unwrap_or(s.len() - from);
        }
    }
    Some(&s[from..*at])
}

fn list<'a, 't>(l: &'a Pairs<'t>, k: &str) -> Option<&'a Pairs<'t>> {
    l.iter().find_map(|(n, v)| match v {
        Value::List(l) if *n == k => Some(l),
        _ => None,
    })
}

fn word(l: &Pairs, k: &str) -> Option<String> {
    let v = l.iter().find_map(|(n, v)| match v {
        Value::Word(w) if *n == k => Some(*w),
        _ => None,
    })?;
    Some(crate::entities(v.trim_matches('"')))
}

fn number(l: &Pairs, k: &str) -> Option<f64> {
    let v = word(l, k)?.parse::<f64>().ok()?;
    (v.is_finite() && v.abs() < 1e8).then_some(v)
}

fn gml(text: &str) -> Result<Graph, Error> {
    let mut left = MAX_ELEMENTS * 20;
    let all = pairs(text, &mut 0, 0, &mut left);
    let graph = list(&all, "graph").ok_or_else(|| Error::Malformed("no graph in it".into()))?;
    let mut g = Graph::default();
    let directed = word(graph, "directed").is_some_and(|d| d == "1");
    let kids = |k: &'static str| {
        graph.iter().filter_map(move |(n, v)| match v {
            Value::List(l) if *n == k => Some(l),
            _ => None,
        })
    };
    // The names of sizes and colours differ from program to program.
    for n in kids("node") {
        let id = word(n, "id").unwrap_or_default();
        let Some(at) = list(n, "graphics") else {
            continue;
        };
        let (Some(x), Some(y)) = (number(at, "x"), number(at, "y")) else {
            continue;
        };
        let w = number(at, "w").unwrap_or(30.0);
        let h = number(at, "h").unwrap_or(w);
        let own = |keys: &[&str]| {
            keys.iter()
                .find_map(|k| word(at, k))
                .and_then(|c| colour(&c))
        };
        let line = own(&["outline"]).unwrap_or(BLACK);
        let mut ink = Ink::new(
            own(&["fill"]),
            line,
            number(at, "outlineWidth").unwrap_or(1.0),
        );
        if word(at, "hasOutline").as_deref() == Some("0") {
            ink.line = None;
        }
        let text = list(n, "LabelGraphics");
        let mut font = Font::new("Dialog", 12.0, BLACK);
        if let Some(t) = text {
            font.size = number(t, "fontSize").unwrap_or(12.0);
            font.colour = word(t, "color").and_then(|c| colour(&c)).unwrap_or(BLACK);
            font.bold = word(t, "fontStyle").is_some_and(|s| s.starts_with("bold"));
        }
        let name = text
            .and_then(|t| word(t, "text"))
            .or_else(|| word(n, "label"));
        g.spots.push(Spot {
            id,
            r: Rect::from_center_size((x, y), (w.max(0.0), h.max(0.0))),
            shape: match word(at, "type").as_deref() {
                // Some programs say it in capitals or their own words.
                Some("oval" | "circle") => ("ellipse", ""),
                Some(s) => shape_of(s),
                None => ("rect", ""),
            },
            ink,
            labels: vec![Label {
                text: name.unwrap_or_default(),
                font: Some(font),
                ..Label::default()
            }],
            image: None,
            parts: Vec::new(),
        });
    }
    for e in kids("edge") {
        let of = |k| word(e, k).unwrap_or_default();
        let empty = Vec::new();
        let at = list(e, "graphics").unwrap_or(&empty);
        let line = word(at, "fill").and_then(|c| colour(&c)).unwrap_or(BLACK);
        let mut ink = Ink::new(None, line, number(at, "width").unwrap_or(1.0));
        match word(at, "style").as_deref() {
            Some("dashed") => ink = ink.dashed(&[6.0, 4.0]),
            Some("dotted") => ink = ink.dashed(&[0.1, 3.0]),
            _ => {}
        }
        let arrow = word(at, "arrow").unwrap_or_default();
        let usual = |on: &[&str]| on.contains(&&*arrow).then_some(("block", 10.0, true));
        let end = |k: &str, on: &[&str]| match word(at, k) {
            Some(name) => tip(&name),
            None => usual(on),
        };
        let tips = [
            end("sourceArrow", &["first", "both"]),
            end("targetArrow", &["last", "both"])
                .or_else(|| (directed && at.is_empty()).then_some(("block", 10.0, true))),
        ];
        let mut points: Vec<Point> = list(at, "Line")
            .into_iter()
            .flatten()
            .filter_map(|(n, v)| match v {
                Value::List(p) if *n == "point" => {
                    Some(Point::new(number(p, "x")?, number(p, "y")?))
                }
                _ => None,
            })
            .collect();
        // The first and the last are in the middle of the nodes.
        if points.len() >= 2 {
            points.pop();
            points.remove(0);
        }
        let labels = word(e, "label").filter(|l| !l.trim().is_empty());
        g.ties.push(Tie {
            from: of("source"),
            to: of("target"),
            offs: (Vec2::ZERO, Vec2::ZERO),
            points,
            ink,
            tips,
            bend: Bend::Straight,
            labels: labels
                .map(|text| Label {
                    text,
                    ..Label::default()
                })
                .into_iter()
                .collect(),
        });
    }
    Ok(g)
}

// ----- GEXF ----------------------------------------------------------------------------------

fn gexf(root: Node) -> Graph {
    let mut g = Graph {
        under: true,
        ..Graph::default()
    };
    let Some(graph) = xml::child(root, "graph") else {
        return g;
    };
    let directed = attr(graph, "defaultedgetype") == Some("directed");
    let tint = |n: Node| {
        let c = xml::child(n, "color")?;
        if let Some(h) = attr(c, "hex") {
            return colour(h);
        }
        let v = |k| num(c, k).map(|v| v.clamp(0.0, 255.0) as u8);
        let a = num(c, "a").map_or(255, |a| (a.clamp(0.0, 1.0) * 255.0) as u8);
        Some([v("r")?, v("g")?, v("b")?, a])
    };
    let value = |n: Node, k: &str| xml::child(n, k).and_then(|s| num(s, "value"));
    let mut colours: HashMap<String, Rgba> = HashMap::new();
    for n in root
        .descendants()
        .filter(Node::is_element)
        .take(MAX_ELEMENTS * 20)
    {
        match n.tag_name().name() {
            "node" => {
                let id = attr(n, "id").unwrap_or("").to_owned();
                let Some(at) = xml::child(n, "position") else {
                    continue;
                };
                let (Some(x), Some(y)) = (num(at, "x"), num(at, "y")) else {
                    continue;
                };
                let half = value(n, "size").unwrap_or(5.0).clamp(0.1, 1e5);
                let fill = tint(n).unwrap_or([153, 153, 153, 255]);
                colours.insert(id.clone(), fill);
                let font = Font::new("Arial", (half * 0.9).clamp(4.0, 60.0), BLACK);
                g.spots.push(Spot {
                    id,
                    // Up is up here.
                    r: Rect::from_center_size((x, -y), (half * 2.0, half * 2.0)),
                    shape: match xml::child(n, "shape").and_then(|s| attr(s, "value")) {
                        Some("square") => ("rect", ""),
                        Some("diamond") => ("rhombus", ""),
                        Some("triangle") => ("up", ""),
                        _ => ("ellipse", ""),
                    },
                    ink: Ink::new(Some(fill), BLACK, (half * 0.06).min(1.0)),
                    labels: vec![Label {
                        text: attr(n, "label").unwrap_or("").to_owned(),
                        font: Some(font),
                        ..Label::default()
                    }],
                    image: None,
                    parts: Vec::new(),
                });
            }
            "edge" => {
                let of = |k| attr(n, k).unwrap_or("").to_owned();
                let (from, to) = (of("source"), of("target"));
                let thick = value(n, "thickness")
                    .or_else(|| num(n, "weight"))
                    .unwrap_or(1.0);
                // Without a colour of its own it takes that of where it starts.
                let line = tint(n)
                    .or_else(|| colours.get(&from).copied())
                    .unwrap_or(BLACK);
                let kind = attr(n, "type").map_or(directed, |t| t == "directed");
                let ink = Ink::new(None, line, thick.clamp(0.2, 20.0));
                let long = 3.0 * ink.width + 3.0;
                let labels = attr(n, "label").filter(|l| !l.trim().is_empty());
                g.ties.push(Tie {
                    from,
                    to,
                    offs: (Vec2::ZERO, Vec2::ZERO),
                    points: Vec::new(),
                    ink: match xml::child(n, "shape").and_then(|s| attr(s, "value")) {
                        Some("dashed") => ink.dashed(&[6.0, 4.0]),
                        Some("dotted") => ink.dashed(&[0.1, 3.0]),
                        _ => ink,
                    },
                    tips: [None, kind.then_some(("block", long, true))],
                    bend: Bend::Straight,
                    labels: labels
                        .map(|l| Label {
                            text: l.to_owned(),
                            ..Label::default()
                        })
                        .into_iter()
                        .collect(),
                });
            }
            _ => {}
        }
    }
    g
}

#[cfg(test)]
mod tests {
    use super::*;
    use specular_drawpage::{Op, Paint};

    fn words(d: &Diagram) -> Vec<&str> {
        let texts = d.pages[0].ops.iter().filter_map(|o| match o {
            Op::Text(t) => Some(&t.paragraphs[0].runs[0].text),
            _ => None,
        });
        texts.map(String::as_str).collect()
    }

    /// The first line drawn in `c`.
    fn line(d: &Diagram, c: Rgba) -> Rect {
        let all = d.pages[0].ops.iter().find_map(|o| match o {
            Op::Stroke {
                path,
                paint: Paint::Solid(p),
                ..
            } if *p == c => Some(path.bounding_box()),
            _ => None,
        });
        all.unwrap()
    }

    #[test]
    fn a_graph_of_yed() {
        let d = include_bytes!("samples/way.graphml");
        assert!(is_graph(d));
        let images: ImageDecoder = Arc::new(|b| b.starts_with(b"<svg").then(|| (1, 1, vec![9; 4])));
        let g = open_graph(d, Some(images)).unwrap();
        assert_eq!((g.shapes, g.connectors, g.missing_pictures), (5, 4, 0));
        let w = words(&g);
        for t in [
            "Start",
            "Group",
            "Left?",
            "Way",
            "+ length: int",
            "+ walk()",
            "Tree",
            "then",
        ] {
            assert!(w.contains(&t), "{t} in {w:?}");
        }
        // Of a group only the face that is active.
        assert!(!w.contains(&"Folded"));
        assert_eq!(open_graph(d, None).unwrap().missing_pictures, 1);
    }

    #[test]
    fn a_graph_in_gml() {
        let d = include_bytes!("samples/way.gml");
        assert!(is_graph(d));
        let g = open_graph(d, None).unwrap();
        // The node without a place stays out, and so does the line to it.
        assert_eq!((g.shapes, g.connectors), (2, 1));
        assert_eq!(words(&g), ["A & B", "C", "ab"]);
        // From the rim of the ellipse to that of the box, the head taken off.
        let r = line(&g, [255, 0, 0, 255]);
        let m = crate::MARGIN;
        let left = r.x0 - m + 10.0;
        assert!(
            (left - 50.0).abs() < 1.0 && (r.width() - 120.0).abs() < 2.0,
            "{r:?}"
        );
        assert!(!is_graph(
            b"<?xml version=\"1.0\"?><gml:FeatureCollection/>"
        ));
        assert!(!is_graph(b"graph G { a -- b }") && !is_graph(b"graph paper"));
    }

    #[test]
    fn a_graph_of_gephi() {
        let d = include_bytes!("samples/way.gexf");
        assert!(is_graph(d));
        let g = open_graph(d, None).unwrap();
        assert_eq!(words(&g), ["Up", "Down"]);
        // Up is up; the line has the colour of its start.
        let r = line(&g, [192, 80, 77, 255]);
        assert!(r.y0 < 100.0 && r.height() > 80.0, "{r:?}");
    }

    #[test]
    fn odd_graphs_are_harmless() {
        let none = |d: &[u8]| matches!(open_graph(d, None), Err(Error::Unsupported(_)));
        assert!(none(b"graph [ node [ id 1 ] ]"));
        assert!(none(b"<graphml><graph><node id=\"a\"/></graph></graphml>"));
        for d in [
            &include_bytes!("samples/way.graphml")[..],
            include_bytes!("samples/way.gml"),
            include_bytes!("samples/way.gexf"),
        ] {
            for i in (0..d.len()).step_by(61) {
                let _ = open_graph(&d[..i], None);
                let mut b = d.to_vec();
                b[i] = b'9';
                let _ = open_graph(&b, None);
            }
        }
        let deep = "a [ ".repeat(50_000);
        assert!(open_graph(format!("graph [ {deep}").as_bytes(), None).is_err());
    }
}
