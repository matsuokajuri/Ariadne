//! X3D's XML encoding into the scene graph: an element is a node, its attributes raw field
//! values, its child elements node values of the field their `containerField` names (or the
//! default for their type).

use std::collections::HashMap;

use super::proto::Proto;
use super::scene::{Route, SNode, Scene, Val};
use crate::Result;
use crate::xml::Node;

/// The field a child node goes into when it does not say.
fn default_container(kind: &str) -> &'static str {
    match kind {
        "Appearance" => "appearance",
        "Material" | "TwoSidedMaterial" | "PhysicalMaterial" | "UnlitMaterial" => "material",
        "ImageTexture" | "PixelTexture" | "MovieTexture" | "MultiTexture" => "texture",
        "TextureTransform" => "textureTransform",
        "Coordinate" | "CoordinateDouble" | "GeoCoordinate" => "coord",
        "Normal" => "normal",
        "Color" | "ColorRGBA" => "color",
        "TextureCoordinate" | "TextureCoordinateGenerator" | "MultiTextureCoordinate" => "texCoord",
        "FontStyle" => "fontStyle",
        "Box"
        | "Sphere"
        | "Cylinder"
        | "Cone"
        | "IndexedFaceSet"
        | "IndexedTriangleSet"
        | "TriangleSet"
        | "IndexedTriangleFanSet"
        | "IndexedTriangleStripSet"
        | "TriangleFanSet"
        | "TriangleStripSet"
        | "IndexedQuadSet"
        | "QuadSet"
        | "ElevationGrid"
        | "Extrusion"
        | "Text"
        | "PointSet"
        | "IndexedLineSet"
        | "LineSet"
        | "Arc2D"
        | "ArcClose2D"
        | "Circle2D"
        | "Disk2D"
        | "Polyline2D"
        | "Polypoint2D"
        | "Rectangle2D"
        | "TriangleSet2D"
        | "NurbsPatchSurface"
        | "NurbsTrimmedSurface"
        | "NurbsCurve"
        | "GeoElevationGrid" => "geometry",
        "Contour2D" => "trimmingContour",
        _ => "children",
    }
}

/// Elements that are not nodes of the scene.
fn ignored(kind: &str) -> bool {
    matches!(
        kind,
        "ROUTE"
            | "IS"
            | "field"
            | "fieldValue"
            | "connect"
            | "head"
            | "meta"
            | "component"
            | "unit"
            | "IMPORT"
            | "EXPORT"
            | "ProtoInterface"
            | "ProtoBody"
            | "Script"
    )
}

const SKIP_ATTRS: [&str; 6] = ["DEF", "USE", "containerField", "class", "id", "style"];

/// Converts the X3D document `root` into `scene`; the root nodes.
pub(crate) fn convert(root: &Node, scene: &mut Scene) -> Result<Vec<u32>> {
    let mut defs: HashMap<String, u32> = HashMap::new();
    if let Some(head) = root.child("head") {
        for m in head.all("meta") {
            match (m.attr("name"), m.attr("content")) {
                (Some("title"), Some(v)) => scene.title = Some(v.to_owned()),
                (Some("generator"), Some(v)) => scene.generator = Some(v.to_owned()),
                _ => {}
            }
        }
    }
    let scene_el = if root.name == "Scene" {
        Some(root)
    } else {
        root.child("Scene")
    };
    let Some(scene_el) = scene_el else {
        return Ok(Vec::new());
    };
    let mut roots = Vec::new();
    for c in &scene_el.children {
        if let Some((_, n)) = element(c, scene, &mut defs)? {
            roots.push(n);
        }
    }
    let own = routes(scene_el, &defs);
    scene.routes.extend(own);
    Ok(roots)
}

/// The routes in an element, wherever they stand, but not those of prototypes in it.
fn routes(e: &Node, defs: &HashMap<String, u32>) -> Vec<Route> {
    let mut out = Vec::new();
    let mut todo = vec![e];
    while let Some(e) = todo.pop() {
        for c in &e.children {
            if c.name == "ProtoDeclare" {
                continue;
            }
            if c.name != "ROUTE" {
                todo.push(c);
                continue;
            }
            let node = |a: &str| c.attr(a).and_then(|n| defs.get(n)).copied();
            let field = |a: &str| c.attr(a).unwrap_or("").to_owned();
            if let (Some(from), Some(to)) = (node("fromNode"), node("toNode")) {
                out.push(Route {
                    from,
                    out: field("fromField"),
                    to,
                    into: field("toField"),
                });
            }
        }
    }
    out
}

/// A `field` or `fieldValue`: its name, and the value or nodes it has.
fn given(
    e: &Node,
    scene: &mut Scene,
    defs: &mut HashMap<String, u32>,
) -> Result<Option<(String, Val)>> {
    let Some(name) = e.attr("name") else {
        return Ok(None);
    };
    let mut nodes = Vec::new();
    for c in &e.children {
        nodes.extend(element(c, scene, defs)?.map(|(_, n)| n));
    }
    let v = match e.attr("value") {
        _ if !nodes.is_empty() => Val::Nodes(nodes),
        Some(v) => Val::Raw(v.to_owned()),
        None => return Ok(None),
    };
    Ok(Some((name.to_owned(), v)))
}

/// A `ProtoDeclare` or `ExternProtoDeclare`.
fn declared(e: &Node, scene: &mut Scene) -> Result<Proto> {
    let mut p = Proto {
        urls: e
            .attr("url")
            .map(super::scene::raw_strings)
            .unwrap_or_default(),
        ..Proto::default()
    };
    let mut defs = HashMap::new();
    for f in e.all("ProtoInterface").flat_map(|i| i.all("field")) {
        p.defaults.extend(given(f, scene, &mut defs)?);
    }
    if let Some(b) = e.child("ProtoBody") {
        let mut own = Vec::new();
        for c in &b.children {
            own.extend(element(c, scene, &mut defs)?.map(|(_, n)| n));
        }
        p.routes = routes(b, &defs);
        p.body = Some(own);
    }
    Ok(p)
}

/// One element as a node, with the field it goes into.
fn element(
    e: &Node,
    scene: &mut Scene,
    defs: &mut HashMap<String, u32>,
) -> Result<Option<(String, u32)>> {
    let kind = e.name.as_str();
    if ignored(kind) {
        return Ok(None);
    }
    if matches!(kind, "ProtoDeclare" | "ExternProtoDeclare") {
        if let Some(n) = e.attr("name") {
            let p = declared(e, scene)?;
            scene.protos.insert(n.to_owned(), p);
        }
        return Ok(None);
    }
    let field = e
        .attr("containerField")
        .unwrap_or_else(|| default_container(kind))
        .to_owned();
    if let Some(u) = e.attr("USE") {
        return Ok(defs.get(u).map(|&n| (field, n)));
    }
    let instance = kind == "ProtoInstance";
    let mut fields: Vec<(String, Val)> = e
        .attrs
        .iter()
        .filter(|(k, _)| !instance && !SKIP_ATTRS.contains(&k.as_str()))
        .map(|(k, v)| (k.clone(), Val::Raw(v.clone())))
        .collect();
    let mut children: Vec<(String, Vec<u32>)> = Vec::new();
    for c in e.all("fieldValue").filter(|_| instance) {
        fields.extend(given(c, scene, defs)?);
    }
    for c in e.all("IS").flat_map(|c| c.all("connect")) {
        if let (Some(to), Some(from)) = (c.attr("nodeField"), c.attr("protoField")) {
            fields.push((to.to_owned(), Val::Is(from.to_owned())));
        }
    }
    for c in &e.children {
        if let Some((f, n)) = element(c, scene, defs)? {
            match children.iter_mut().find(|(k, _)| *k == f) {
                Some((_, v)) => v.push(n),
                None => children.push((f, vec![n])),
            }
        }
    }
    fields.extend(children.into_iter().map(|(k, v)| (k, Val::Nodes(v))));
    let kind = if instance {
        // Its declaration's name says which prototype.
        e.attr("name").unwrap_or("ProtoInstance").to_owned()
    } else {
        kind.to_owned()
    };
    if instance {
        scene.protos.entry(kind.clone()).or_default();
    }
    let name = e.attr("DEF").map(str::to_owned);
    let n = scene.add(SNode {
        kind,
        name: name.clone(),
        fields,
    })?;
    if let Some(d) = name {
        defs.insert(d, n);
    }
    Ok(Some((field, n)))
}
