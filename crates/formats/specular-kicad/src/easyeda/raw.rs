//! Version 3 of the professional edition: one stream of `{"type", "id", "ticket"}||{…}|`
//! lines, the documents one after another. Each line is turned into the list that version 2
//! has for the same thing, so that both are drawn by the same code.

use std::collections::HashMap;

use serde_json::{Map, Value, json};

use super::pro::{Doc, Kind};

type Row = Vec<Value>;
/// The kind and the id of a line, its ticket, what it holds (none once deleted).
type Line = (String, String, i64, Option<Map<String, Value>>);

/// One document as it is stored: what lines there are, the latest of each id.
#[derive(Default)]
struct Stored {
    kind: String,
    id: String,
    rows: Vec<Line>,
    place: HashMap<String, usize>,
}

fn text(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

/// The documents of a stream.
fn split(stream: &str) -> Vec<Stored> {
    let mut all: Vec<Stored> = Vec::new();
    for (i, line) in stream.lines().enumerate() {
        let line = line.trim();
        let line = line.strip_suffix('|').unwrap_or(line);
        let Some((outer, inner)) = line.split_once("||") else {
            continue;
        };
        let Ok(Value::Object(outer)) = serde_json::from_str(outer) else {
            continue;
        };
        let inner = match serde_json::from_str(inner) {
            Ok(Value::Object(o)) => Some(o),
            _ => None,
        };
        let kind = text(outer.get("type"));
        if kind == "DOCHEAD" {
            let of = |k: &str| text(inner.as_ref().and_then(|o| o.get(k)));
            all.push(Stored {
                kind: of("docType"),
                id: of("uuid"),
                ..Stored::default()
            });
            continue;
        }
        let Some(doc) = all.last_mut() else {
            continue;
        };
        let id = match text(outer.get("id")) {
            s if s.is_empty() => format!("__line_{i}"),
            s => s,
        };
        let ticket = outer.get("ticket").and_then(Value::as_i64).unwrap_or(0);
        // Kinds of rows count on their own: a layer and a net may have the same id.
        let key = format!("{kind}\n{id}");
        match doc.place.get(&key) {
            Some(&at) => {
                if ticket >= doc.rows[at].2 {
                    doc.rows[at] = (kind, id, ticket, inner);
                }
            }
            None => {
                doc.place.insert(key, doc.rows.len());
                doc.rows.push((kind, id, ticket, inner));
            }
        }
    }
    all
}

/// What the streams of a project or a library hold.
#[derive(Default)]
pub(super) struct Found {
    pub docs: Vec<Doc>,
    pub devices: HashMap<String, Map<String, Value>>,
    pub pictures: HashMap<String, String>,
}

pub(super) fn read(stream: &str, out: &mut Found) {
    let stored = split(stream);
    // The schematics' names, for their sheets.
    let mut names: HashMap<String, String> = HashMap::new();
    for d in stored.iter().filter(|d| d.kind == "SCH") {
        names.insert(d.id.clone(), text(d.about("title")));
    }
    for d in stored {
        let title = text(d.about("title"));
        match &*d.kind {
            "BLOB" => {
                for (kind, id, _, inner) in &d.rows {
                    if let (true, Some(o)) = (kind == "BLOB", inner) {
                        out.pictures.insert(id.clone(), text(o.get("content")));
                    }
                }
            }
            "DEVICE" => {
                let about = d.about("attributes").and_then(Value::as_object);
                let about = about.cloned().unwrap_or_default();
                out.devices.insert(d.id, about);
            }
            "SCH_PAGE" | "SYMBOL" | "PCB" | "FOOTPRINT" => {
                let (kind, flat) = match &*d.kind {
                    "SCH_PAGE" => (Kind::Sheet, true),
                    "SYMBOL" => (Kind::Symbol, true),
                    "PCB" => (Kind::Board, false),
                    _ => (Kind::Footprint, false),
                };
                let schematic = text(d.about("schematic"));
                let place = d.about("zIndex").and_then(Value::as_f64).unwrap_or(0.0);
                let mut rows = Vec::new();
                let mut wires: Vec<(String, Vec<Value>, Value)> = Vec::new();
                for (kind, id, _, inner) in d.rows {
                    let Some(o) = inner else {
                        continue;
                    };
                    match flat {
                        true => drawn(&kind, &id, &o, &mut rows, &mut wires),
                        false => built(&kind, &id, &o, &mut rows),
                    }
                }
                rows.extend(
                    wires.into_iter().map(|(id, lines, style)| {
                        vec![json!("WIRE"), json!(id), json!(lines), style]
                    }),
                );
                out.docs.push(Doc {
                    kind,
                    id: d.id,
                    title,
                    group: names.get(&schematic).cloned().unwrap_or_default(),
                    place,
                    rows,
                });
            }
            _ => {}
        }
    }
}

impl Stored {
    /// What the document says of itself.
    fn about(&self, key: &str) -> Option<&Value> {
        let mut all = self.rows.iter().filter(|r| r.0 == "META");
        all.find_map(|r| r.3.as_ref()?.get(key))
    }
}

/// The values of `keys`, `null` for those that are missing.
fn pick(o: &Map<String, Value>, keys: &[&str]) -> Row {
    keys.iter()
        .map(|k| o.get(*k).cloned().unwrap_or(Value::Null))
        .collect()
}

fn row(kind: &str, id: &str, rest: Row) -> Row {
    let mut r = vec![json!(kind), json!(id)];
    r.extend(rest);
    r
}

/// The style of a line, as a row of its own; its id.
fn pen(id: &str, o: &Map<String, Value>, rows: &mut Vec<Row>) -> Value {
    let style = match o.get("strokeStyle") {
        Some(Value::String(s)) => match s.to_ascii_uppercase().as_str() {
            "DASH" | "DASHED" => json!(1),
            "DOT" | "DOTTED" => json!(2),
            "DASHDOT" | "DASH_DOT" | "DASH_DOTTED" => json!(3),
            s => json!(s.parse().unwrap_or(0)),
        },
        v => v.cloned().unwrap_or(Value::Null),
    };
    let own = format!("pen {id}");
    rows.push(vec![
        json!("LINESTYLE"),
        json!(own),
        o.get("strokeColor").cloned().unwrap_or(Value::Null),
        style,
        o.get("fillColor").cloned().unwrap_or(Value::Null),
        o.get("strokeWidth").cloned().unwrap_or(Value::Null),
    ]);
    json!(own)
}

/// `LEFT_BOTTOM` and the like as (vertical, horizontal): 0 top or left, 1 middle, 2.
fn corner(s: &str) -> (u8, u8) {
    let s = s.to_ascii_uppercase();
    let v = if s.contains("TOP") {
        0
    } else if s.contains("BOTTOM") {
        2
    } else {
        1
    };
    let h = if s.contains("LEFT") {
        0
    } else if s.contains("RIGHT") {
        2
    } else {
        1
    };
    (v, h)
}

/// The style of a text, as a row of its own; its id.
fn letters(id: &str, o: &Map<String, Value>, rows: &mut Vec<Row>) -> Value {
    let own = format!("letters {id}");
    let (v, h) = match o.get("align").and_then(Value::as_str) {
        Some(s) if !s.is_empty() => corner(s),
        _ => (2, 0),
    };
    let mut r = row("FONTSTYLE", &own, vec![Value::Null]);
    r.extend(pick(o, &["color", "fontFamily", "fontSize"]));
    r.extend([Value::Null, Value::Null, Value::Null, Value::Null]);
    r.extend([json!(v), json!(h)]);
    rows.push(r);
    json!(own)
}

/// Points in a row, however they are written: numbers, pairs or objects.
fn flat(v: Option<&Value>) -> Value {
    let mut out = Vec::new();
    for p in v.and_then(Value::as_array).into_iter().flatten() {
        match p {
            Value::Array(a) => out.extend(a.iter().take(2).cloned()),
            Value::Object(o) => out.extend(pick(o, &["x", "y"])),
            v => out.push(v.clone()),
        }
    }
    Value::Array(out)
}

/// A line of a schematic or a symbol.
fn drawn(
    kind: &str,
    id: &str,
    o: &Map<String, Value>,
    rows: &mut Vec<Row>,
    wires: &mut Vec<(String, Vec<Value>, Value)>,
) {
    let nothing = || Value::Null;
    let made = match kind {
        "META" | "CANVAS" | "HEAD" | "GROUP" => return,
        "PART" => vec![],
        "PIN" => {
            let turned = text(o.get("pinShape"));
            let mut r = vec![nothing(), nothing()];
            r.extend(pick(o, &["x", "y", "length", "rotation"]));
            r.extend([
                nothing(),
                json!(if turned.starts_with("INVERTED") { 2 } else { 0 }),
            ]);
            r
        }
        "ATTR" => {
            let style = letters(id, o, rows);
            let mut r = pick(
                o,
                &[
                    "parentId",
                    "key",
                    "value",
                    "keyVisible",
                    "valueVisible",
                    "x",
                    "y",
                    "rotation",
                ],
            );
            r.push(style);
            r
        }
        "RECT" => {
            let style = pen(id, o, rows);
            let mut r = pick(
                o,
                &[
                    "dotX1", "dotY1", "dotX2", "dotY2", "radiusX", "radiusY", "rotation",
                ],
            );
            r.push(style);
            r
        }
        "CIRCLE" => {
            let style = pen(id, o, rows);
            let mut r = pick(o, &["centerX", "centerY", "radius"]);
            r.push(style);
            r
        }
        "ARC" => {
            let style = pen(id, o, rows);
            let keys = ["startX", "startY", "referX", "referY", "endX", "endY"];
            let mut r = pick(o, &keys);
            r.push(style);
            r
        }
        "BEZIER" => {
            let style = pen(id, o, rows);
            vec![flat(o.get("controls")), style]
        }
        "POLY" => {
            let style = pen(id, o, rows);
            vec![flat(o.get("points")), nothing(), style]
        }
        "TEXT" => {
            let style = letters(id, o, rows);
            let mut r = pick(o, &["x", "y", "rotation", "value"]);
            r.push(style);
            r
        }
        "OBJ" => {
            let mut r = vec![nothing()];
            r.extend(pick(
                o,
                &[
                    "startX", "startY", "width", "height", "rotation", "isMirror", "content",
                ],
            ));
            r
        }
        "WIRE" | "BUS" => return,
        "LINE" => {
            let own = text(o.get("lineGroup"));
            let own = if own.is_empty() { id.to_owned() } else { own };
            let line = Value::Array(pick(o, &["startX", "startY", "endX", "endY"]));
            match wires.iter_mut().rev().find(|w| w.0 == own) {
                Some(w) => w.1.push(line),
                None => {
                    let style = pen(&own, o, rows);
                    wires.push((own, vec![line], style));
                }
            }
            return;
        }
        "COMPONENT" => {
            let name = o.get("partId").or_else(|| o.get("name"));
            let mut r = vec![name.cloned().unwrap_or(Value::Null)];
            r.extend(pick(o, &["x", "y", "rotation", "isMirror", "attrs"]));
            r
        }
        _ => {
            rows.push(row(kind, id, Vec::new()));
            return;
        }
    };
    rows.push(row(kind, id, made));
}

/// `LEFT_BOTTOM` as the number that version 2 has: 1 to 9, columns first.
fn origin(o: &Map<String, Value>) -> Value {
    match o.get("origin") {
        Some(Value::String(s)) => {
            let (v, h) = corner(s);
            json!(h * 3 + v + 1)
        }
        Some(v) => v.clone(),
        None => json!(3),
    }
}

/// A line of a board or a footprint.
fn built(kind: &str, id: &str, o: &Map<String, Value>, rows: &mut Vec<Row>) {
    let none = || Value::Null;
    let get = |k: &str| o.get(k).cloned().unwrap_or(Value::Null);
    let first = |keys: &[&str]| {
        let mut all = keys.iter().filter_map(|k| o.get(*k));
        all.next().cloned().unwrap_or(Value::Null)
    };
    let layer = o.get("layerId").cloned().unwrap_or(json!(1));
    let made: Row = match kind {
        // Rows whose second value is not their id.
        "CANVAS" => {
            rows.push(vec![json!(kind), get("originX"), get("originY")]);
            return;
        }
        "LAYER" => {
            let n = match o.get("layerId") {
                Some(v) => v.clone(),
                None => id.parse::<u32>().map_or(Value::Null, |n| json!(n)),
            };
            rows.push(vec![
                json!(kind),
                n,
                get("layerType"),
                first(&["layerName", "name"]),
                none(),
                first(&["activeColor", "color"]),
            ]);
            return;
        }
        "NET" => {
            let name = match text(o.get("name")) {
                s if s.is_empty() => id.to_owned(),
                s => s,
            };
            rows.push(vec![json!(kind), json!(name)]);
            return;
        }
        "META" | "HEAD" | "RULE" | "RULE_SELECTOR" | "PAD_NET" | "PREFERENCE" | "GROUP" => return,
        "PAD" => {
            let hole = match o.get("hole").and_then(Value::as_object) {
                Some(h) => {
                    let mut r = vec![match &*text(h.get("holeType")) {
                        "RECT" | "SLOT" => json!("SLOT"),
                        _ => json!("ROUND"),
                    }];
                    r.extend(pick(h, &["width", "height"]));
                    Value::Array(r)
                }
                None => Value::Null,
            };
            let shape = match o.get("defaultPad").and_then(Value::as_object) {
                Some(p) => {
                    let kind = text(p.get("padType"));
                    if kind.starts_with("POLY") {
                        json!([kind, p.get("path").cloned().unwrap_or(Value::Null)])
                    } else {
                        let mut r = vec![json!(kind)];
                        r.extend(pick(p, &["width", "height", "radius"]));
                        Value::Array(r)
                    }
                }
                None => Value::Null,
            };
            let plated = !matches!(o.get("plated"), Some(Value::Bool(false)));
            vec![
                none(),
                get("netName"),
                layer,
                get("num"),
                get("centerX"),
                get("centerY"),
                get("padAngle"),
                hole,
                shape,
                none(),
                none(),
                none(),
                get("relativeAngle"),
                json!(u8::from(plated)),
            ]
        }
        "VIA" => vec![
            none(),
            get("netName"),
            none(),
            get("centerX"),
            get("centerY"),
            get("holeDiameter"),
            get("viaDiameter"),
        ],
        "LINE" | "ARC" => {
            let mut r = vec![none(), get("netName"), layer];
            r.extend(pick(o, &["startX", "startY", "endX", "endY"]));
            if kind == "ARC" {
                r.push(get("angle"));
            }
            r.push(get("width"));
            r
        }
        "POLY" => vec![
            none(),
            get("netName"),
            layer,
            first(&["width", "strokeWidth"]),
            get("path"),
        ],
        "FILL" => vec![none(), get("netName"), layer, none(), none(), get("path")],
        "POUR" => vec![
            none(),
            get("netName"),
            layer,
            none(),
            none(),
            none(),
            get("path"),
        ],
        "POURED" => {
            for (i, fill) in (o.get("pourFill").and_then(Value::as_array))
                .into_iter()
                .flatten()
                .enumerate()
            {
                let Some(f) = fill.as_object() else {
                    continue;
                };
                let parent = match text(o.get("parentId")) {
                    s if s.is_empty() => id.to_owned(),
                    s => s,
                };
                let whole = !matches!(f.get("fill"), Some(Value::Bool(false)));
                let path = f.get("path").cloned().unwrap_or(Value::Null);
                rows.push(vec![
                    json!("POURED"),
                    json!(format!("{id} {i}")),
                    json!(parent),
                    f.get("strokeWidth").cloned().unwrap_or(Value::Null),
                    json!(whole),
                    path,
                ]);
            }
            return;
        }
        "TEARDROP" => vec![get("netName"), layer, get("path")],
        "REGION" => vec![none(), layer, none(), none(), get("path")],
        "IMAGE" => vec![
            none(),
            layer,
            get("startX"),
            get("startY"),
            get("width"),
            get("height"),
            get("angle"),
            get("mirror"),
            get("path"),
        ],
        "OBJ" => vec![
            none(),
            layer,
            none(),
            get("startX"),
            get("startY"),
            get("width"),
            get("height"),
            get("angle"),
            get("mirror"),
            first(&["content", "path"]),
        ],
        "TEXT" | "STRING" => {
            let layer = o.get("layerId").cloned().unwrap_or(json!(3));
            let height = o.get("fontSize").cloned().unwrap_or(json!(45.0));
            let mut r = vec![none(), layer];
            r.extend(pick(o, &["x", "y", "text", "fontFamily"]));
            r.extend([height, get("strokeWidth"), none(), none(), origin(o)]);
            r.extend([get("angle"), get("reverse"), none(), get("mirror")]);
            rows.push(row("STRING", id, r));
            return;
        }
        "COMPONENT" => {
            let mut r = vec![none(), layer];
            r.extend(pick(o, &["x", "y", "angle", "attrs"]));
            r
        }
        "ATTR" => {
            let mut r = vec![none(), get("parentId"), layer];
            r.extend(pick(
                o,
                &[
                    "x",
                    "y",
                    "key",
                    "value",
                    "keyVisible",
                    "valueVisible",
                    "fontFamily",
                    "fontSize",
                    "strokeWidth",
                ],
            ));
            r.extend([none(), none(), origin(o)]);
            r.extend(pick(o, &["angle", "reverse"]));
            r.extend([none(), get("mirror")]);
            r
        }
        _ => Vec::new(),
    };
    rows.push(row(kind, id, made));
}
