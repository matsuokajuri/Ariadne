//! The professional edition: a package of documents, each a list of JSON arrays, one to a
//! line. Schematics count in ten mils, boards in mils, y up.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde_json::{Map, Value};
use specular_vector::kurbo::{Affine, BezPath, Circle, Point, Shape as _, Vec2};
use specular_vector::{Color, HAlign, SheetKind, VAlign, VectorScene};

use super::raw::{self, Found};
use super::{
    DRAWN, Edition, JOINTS, LABELS, MIL, NAMES, PARTS, PINS, Pages, TEN_MILS, WIRES, bent, colour,
    face, seen, upright, written,
};
use crate::altium::paint::{Stand, through};
use crate::geom::{TOLERANCE, arc3, oval, place, round_rect};
use crate::{Error, Limits};

type Row = Vec<Value>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Sheet,
    Symbol,
    Board,
    Footprint,
}

/// One document.
pub(super) struct Doc {
    pub kind: Kind,
    pub id: String,
    pub title: String,
    /// The schematic a sheet belongs to.
    pub group: String,
    pub place: f64,
    pub rows: Vec<Row>,
}

/// Whether a package is one of its projects or libraries, by the names of its files.
pub fn is_pro<'a>(names: impl Iterator<Item = &'a str>) -> bool {
    let (mut index, mut part) = (false, false);
    for n in names {
        let n = n.to_ascii_lowercase();
        let base = n.rsplit(['/', '\\']).next().unwrap_or_default();
        index |= matches!(
            base,
            "project.json"
                | "project2.json"
                | "device.json"
                | "device2.json"
                | "symbol.json"
                | "symbol2.json"
                | "footprint.json"
                | "footprint2.json"
        );
        let ext = base.rsplit('.').next().unwrap_or_default();
        part |= matches!(
            ext,
            "esch" | "esym" | "efoo" | "epcb" | "epru" | "elibu" | "eblob"
        );
    }
    index && part
}

fn text(r: &[Value], i: usize) -> String {
    match r.get(i) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn amount(v: &Value) -> Option<f64> {
    let n = match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    };
    n.filter(|n: &f64| n.is_finite())
}

fn num(r: &[Value], i: usize) -> Option<f64> {
    amount(r.get(i)?)
}

fn len(r: &[Value], i: usize) -> f64 {
    num(r, i).unwrap_or(0.0)
}

fn spot(r: &[Value], i: usize) -> Option<Point> {
    Some(Point::new(num(r, i)?, num(r, i + 1)?))
}

fn yes(r: &[Value], i: usize) -> bool {
    match r.get(i) {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => matches!(&**s, "1" | "true"),
        v => v.and_then(Value::as_f64).is_some_and(|n| n != 0.0),
    }
}

fn kind_of(r: &[Value]) -> &str {
    r.first().and_then(Value::as_str).unwrap_or_default()
}

/// The lines of a document.
fn rows(data: &[u8]) -> Vec<Row> {
    let text = String::from_utf8_lossy(data);
    text.lines()
        .filter_map(|l| serde_json::from_str::<Row>(l.trim()).ok())
        .filter(|r| r.first().is_some_and(Value::is_string))
        .collect()
}

struct Project {
    title: String,
    docs: Vec<Doc>,
    devices: HashMap<String, Map<String, Value>>,
    /// Pictures by their number, as addresses.
    pictures: HashMap<String, String>,
    /// Poured copper that is kept apart from the boards.
    poured: Vec<Row>,
}

fn titled(v: &Value) -> String {
    let of = |k: &str| {
        let s = v.get(k)?.as_str()?.trim();
        (!s.is_empty()).then(|| s.to_owned())
    };
    match v {
        Value::String(s) => s.clone(),
        _ => of("display_title")
            .or_else(|| of("title"))
            .or_else(|| of("name"))
            .unwrap_or_default(),
    }
}

impl Project {
    fn read(names: &[String], get: &dyn Fn(&str) -> Option<Vec<u8>>) -> Project {
        let mut p = Project {
            title: String::new(),
            docs: Vec::new(),
            devices: HashMap::new(),
            pictures: HashMap::new(),
            poured: Vec::new(),
        };
        let mut index = Map::new();
        for n in names {
            let base = n.rsplit(['/', '\\']).next().unwrap_or_default();
            let Some(stem) = base
                .to_ascii_lowercase()
                .strip_suffix(".json")
                .map(str::to_owned)
            else {
                continue;
            };
            let known = ["project", "device", "symbol", "footprint"];
            if !known.contains(&stem.trim_end_matches('2')) {
                continue;
            }
            let read = get(n).and_then(|d| serde_json::from_slice(&d).ok());
            if let Some(Value::Object(o)) = read {
                for (k, v) in o {
                    match (index.get_mut(&k), v) {
                        (Some(Value::Object(had)), Value::Object(more)) => had.extend(more),
                        (_, v) => {
                            index.insert(k, v);
                        }
                    }
                }
            }
        }
        p.title = (index.get("project"))
            .or_else(|| index.get("title"))
            .or_else(|| index.get("name"))
            .map(titled)
            .unwrap_or_default();
        for (id, d) in index
            .get("devices")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
        {
            let about = d.get("attributes").and_then(Value::as_object);
            p.devices
                .insert(id.clone(), about.cloned().unwrap_or_default());
        }
        let name = |list: &str, id: &str| {
            let v = index.get(list).and_then(|l| l.get(id));
            v.map(titled).unwrap_or_default()
        };
        let mut found = Found::default();
        for n in names {
            let parts: Vec<&str> = n.split(['/', '\\']).collect();
            let base = parts.last().copied().unwrap_or_default();
            let Some((stem, ext)) = base.rsplit_once('.') else {
                continue;
            };
            let ext = ext.to_ascii_lowercase();
            let mut add = |kind, title, group, place, rows| {
                p.docs.push(Doc {
                    kind,
                    id: stem.to_owned(),
                    title,
                    group,
                    place,
                    rows,
                });
            };
            let lines = || get(n).map(|d| rows(&d)).unwrap_or_default();
            match &*ext {
                "esch" => {
                    let whole = parts.len().checked_sub(2).map(|i| parts[i]);
                    let whole = whole.unwrap_or_default();
                    let about = index.get("schematics").and_then(|s| s.get(whole));
                    let sheets = about
                        .and_then(|s| s.get("sheets"))
                        .and_then(Value::as_array);
                    let own = sheets.into_iter().flatten().find(|s| {
                        let id = s.get("id").map(|v| match v {
                            Value::String(s) => s.clone(),
                            v => v.to_string(),
                        });
                        id.as_deref() == Some(stem)
                    });
                    let title = own.map(titled).unwrap_or_default();
                    let group = about.map(titled).unwrap_or_default();
                    add(
                        Kind::Sheet,
                        title,
                        group,
                        stem.parse().unwrap_or(0.0),
                        lines(),
                    );
                }
                "esym" => add(
                    Kind::Symbol,
                    name("symbols", stem),
                    String::new(),
                    0.0,
                    lines(),
                ),
                "efoo" => {
                    let title = name("footprints", stem);
                    add(Kind::Footprint, title, String::new(), 0.0, lines());
                }
                "epcb" => add(Kind::Board, name("pcbs", stem), String::new(), 0.0, lines()),
                "ecop" => p.poured.extend(lines()),
                "eblob" => {
                    for r in lines().iter().filter(|r| kind_of(r) == "BLOB") {
                        p.pictures.insert(text(r, 1), text(r, 3));
                    }
                }
                "epru" | "elibu" => {
                    if let Some(d) = get(n) {
                        raw::read(&String::from_utf8_lossy(&d), &mut found);
                    }
                }
                _ => {}
            }
        }
        p.docs.extend(found.docs);
        for (id, about) in found.devices {
            p.devices.entry(id).or_default().extend(about);
        }
        p.pictures.extend(found.pictures);
        p
    }

    fn find(&self, kind: Kind, id: &str) -> Option<&Doc> {
        self.docs.iter().find(|d| d.kind == kind && d.id == id)
    }

    /// An address as it is, or the picture it stands for.
    fn picture<'a>(&'a self, url: &'a str) -> &'a str {
        let id = url.strip_prefix("blob:").unwrap_or(url);
        self.pictures.get(id).map_or(url, String::as_str)
    }
}

/// A project or a library: `names` are its files, `get` reads one.
pub fn scene(
    names: &[String],
    get: &dyn Fn(&str) -> Option<Vec<u8>>,
    limits: &Limits,
) -> Result<VectorScene, Error> {
    if !is_pro(names.iter().map(String::as_str)) {
        return Err(Error::NotThisFormat);
    }
    let project = Project::read(names, get);
    let mut r = Reader {
        all: Pages::new(limits, Edition::Pro),
        project: &project,
        nets: HashSet::new(),
    };
    // A library shows what it holds, a project its sheets and boards.
    let library = !(project.docs.iter()).any(|d| matches!(d.kind, Kind::Sheet | Kind::Board));
    let mut docs: Vec<&Doc> = (project.docs.iter())
        .filter(|d| library || matches!(d.kind, Kind::Sheet | Kind::Board))
        .collect();
    let rank = |d: &Doc| match d.kind {
        Kind::Sheet | Kind::Symbol => 0,
        Kind::Board | Kind::Footprint => 1,
    };
    docs.sort_by(|a, b| {
        (rank(a), &a.group)
            .cmp(&(rank(b), &b.group))
            .then(a.place.total_cmp(&b.place))
            .then_with(|| a.title.cmp(&b.title))
    });
    let groups: HashSet<&str> = (docs.iter())
        .filter(|d| d.kind == Kind::Sheet)
        .map(|d| &*d.group)
        .collect();
    if docs.len() > limits.sheets {
        r.all.p.warn("too many sheets: the rest is left out");
        docs.truncate(limits.sheets);
    }
    for d in docs {
        let name = match (d.kind, d.title.trim(), d.group.trim()) {
            (Kind::Sheet, "", "") => "Schematic".to_owned(),
            (Kind::Sheet, "", g) => g.to_owned(),
            (Kind::Sheet, t, g) if groups.len() > 1 && !g.is_empty() => format!("{g} / {t}"),
            (Kind::Symbol, "", _) => "Symbol".to_owned(),
            (Kind::Board, "", _) => "Board".to_owned(),
            (Kind::Footprint, "", _) => "Footprint".to_owned(),
            (_, t, _) => t.to_owned(),
        };
        match d.kind {
            Kind::Sheet => {
                r.sheet(d);
                r.all.end(&name, SheetKind::Layout);
            }
            Kind::Symbol => {
                // A page for each of its parts.
                let parts = parts(d);
                for (i, part) in parts.iter().enumerate() {
                    r.symbol(d, part, Affine::scale(TEN_MILS), true);
                    let name = match parts.len() {
                        1 => name.clone(),
                        _ => format!("{name} ({})", i + 1),
                    };
                    r.all.end(&name, SheetKind::Layout);
                }
            }
            Kind::Board => {
                r.board(d);
                r.all.board(&name);
            }
            Kind::Footprint => {
                r.layers(d);
                r.footprint(d, Affine::scale(MIL), false, true);
                r.all.board(&name);
            }
        }
    }
    let title = Some(project.title.trim().to_owned()).filter(|t| !t.is_empty());
    let nets = r.nets.len();
    r.all.scene(title, nets)
}

/// The parts of a symbol; one without a name when it is not divided.
fn parts(d: &Doc) -> Vec<String> {
    let mut all: Vec<String> = (d.rows.iter())
        .filter(|r| kind_of(r) == "PART")
        .map(|r| text(r, 1))
        .collect();
    if all.is_empty() {
        all.push(String::new());
    }
    all
}

#[derive(Clone, Copy, Debug, Default)]
struct Pen {
    color: Option<Color>,
    inside: Option<Color>,
    dash: Option<&'static [f64]>,
    /// In units.
    width: Option<f64>,
}

#[derive(Clone, Debug)]
struct Letters {
    color: Option<Color>,
    family: String,
    size: f64,
    h: HAlign,
    v: VAlign,
}

impl Default for Letters {
    fn default() -> Letters {
        Letters {
            color: None,
            family: String::new(),
            size: 10.0,
            h: HAlign::Left,
            v: VAlign::Baseline,
        }
    }
}

/// The styles a document names.
#[derive(Default)]
struct Styles {
    pens: HashMap<String, Pen>,
    letters: HashMap<String, Letters>,
}

impl Styles {
    fn of(rows: &[Row]) -> Styles {
        let mut s = Styles::default();
        for r in rows {
            match kind_of(r) {
                "LINESTYLE" => {
                    let pen = Pen {
                        color: colour(&text(r, 2)).map(seen),
                        inside: colour(&text(r, 4)),
                        dash: match len(r, 3) as i64 {
                            1 => Some(&[8.0, 5.0]),
                            2 => Some(&[2.0, 3.0]),
                            3 => Some(&[8.0, 4.0, 2.0, 4.0]),
                            _ => None,
                        },
                        width: num(r, 5),
                    };
                    s.pens.insert(text(r, 1), pen);
                }
                "FONTSTYLE" => {
                    let letters = Letters {
                        color: colour(&text(r, 3)).map(seen),
                        family: text(r, 4),
                        size: num(r, 5).filter(|n| *n > 0.0).unwrap_or(10.0),
                        v: match num(r, 10) {
                            Some(0.0) => VAlign::Top,
                            Some(1.0) => VAlign::Middle,
                            _ => VAlign::Baseline,
                        },
                        h: match num(r, 11) {
                            Some(1.0) => HAlign::Center,
                            Some(2.0) => HAlign::Right,
                            _ => HAlign::Left,
                        },
                    };
                    s.letters.insert(text(r, 1), letters);
                }
                _ => {}
            }
        }
        s
    }

    fn pen(&self, r: &[Value], i: usize) -> Pen {
        self.pens.get(&text(r, i)).copied().unwrap_or_default()
    }

    fn letters(&self, r: &[Value], i: usize) -> Letters {
        self.letters.get(&text(r, i)).cloned().unwrap_or_default()
    }
}

struct Reader<'a> {
    all: Pages,
    project: &'a Project,
    nets: HashSet<String>,
}

fn coordinates(v: Option<&Value>) -> Vec<Point> {
    let all: Vec<f64> = (v.and_then(Value::as_array).into_iter().flatten())
        .map_while(amount)
        .collect();
    (all.as_chunks::<2>().0.iter())
        .map(|[x, y]| Point::new(*x, *y))
        .collect()
}

impl Reader<'_> {
    fn net(&mut self, name: &str) {
        if !name.is_empty() && !self.nets.contains(name) {
            self.nets.insert(name.to_owned());
        }
    }

    // ---- schematics and symbols

    fn painted(&mut self, layer: u32, p: BezPath, pen: Pen) {
        if let Some(c) = pen.inside {
            self.all.p.fill(layer, c, p.clone());
        }
        let color = pen.color.unwrap_or(self.all.p.color(layer));
        let width = pen.width.unwrap_or(1.0) * TEN_MILS;
        self.all.p.line(layer, color, p, width, pen.dash);
    }

    fn write(&mut self, layer: u32, s: &str, stand: Stand, how: &Letters) {
        let color = how.color.unwrap_or(self.all.p.color(layer));
        let face = face(how.size * 0.62 * TEN_MILS, &how.family);
        self.all.p.text(layer, color, &written(s), stand, &face);
    }

    /// What sheets and symbols are both drawn with. `false`: it is something else.
    fn shape(&mut self, layer: u32, r: &[Value], s: &Styles, t: Affine) -> bool {
        let drawn = match kind_of(r) {
            "RECT" => spot(r, 2).zip(spot(r, 4)).map(|(a, b)| {
                let d = b - a;
                let turn = Affine::rotate_about(len(r, 8).to_radians(), a);
                let middle = Affine::translate(a.midpoint(b).to_vec2());
                let p = round_rect(d.x.abs(), d.y.abs(), len(r, 6).max(len(r, 7)));
                (turn * middle * p, s.pen(r, 9))
            }),
            "CIRCLE" => spot(r, 2).map(|c| {
                let p = Circle::new(c, len(r, 4).abs()).to_path(TOLERANCE);
                (p, s.pen(r, 5))
            }),
            "ARC" => (|| Some((arc3(spot(r, 2)?, spot(r, 4)?, spot(r, 6)?), s.pen(r, 8))))(),
            "BEZIER" => match coordinates(r.get(2))[..] {
                [a, b, c, d] => {
                    let mut p = BezPath::new();
                    p.move_to(a);
                    p.curve_to(b, c, d);
                    Some((p, s.pen(r, 3)))
                }
                _ => None,
            },
            "POLY" => Some((through(&coordinates(r.get(2))), s.pen(r, 4))),
            "TEXT" => {
                if let Some(at) = spot(r, 2) {
                    let how = s.letters(r, 6);
                    let stand = upright(t, at, len(r, 4), how.h, how.v);
                    self.write(DRAWN, &text(r, 5), stand, &how);
                }
                return true;
            }
            "OBJ" => return self.picture(r, t),
            _ => return false,
        };
        if let Some((p, pen)) = drawn {
            self.painted(layer, t * p, pen);
        }
        true
    }

    fn picture(&mut self, r: &[Value], t: Affine) -> bool {
        let (i, url) = match r.get(3) {
            // The older way: its kind and its bytes.
            Some(Value::String(kind)) => {
                let kind = kind.split(';').next().unwrap_or_default();
                (4, format!("data:{kind};base64,{}", text(r, 9)))
            }
            _ => (3, self.project.picture(&text(r, 9)).to_owned()),
        };
        let (Some(a), w, h) = (spot(r, i), len(r, i + 2), len(r, i + 3)) else {
            return false;
        };
        let turn = Affine::rotate_about(len(r, i + 4).to_radians(), a);
        let own = match i == 3 && yes(r, 8) {
            true => Affine::new([-w, 0.0, 0.0, -h, a.x + w, a.y]),
            false => Affine::new([w, 0.0, 0.0, -h, a.x, a.y]),
        };
        self.all.picture(DRAWN, &url, t * turn * own);
        true
    }

    /// The part `unit` of a symbol. `alone`: with its own texts, which a sheet has for each
    /// component.
    fn symbol(&mut self, d: &Doc, unit: &str, t: Affine, alone: bool) {
        let s = Styles::of(&d.rows);
        let parts = parts(d);
        let wanted = match parts.iter().any(|p| p == unit) {
            true => unit,
            false => &parts[0],
        };
        let mut now: Option<String> = None;
        let mut pins: HashSet<String> = HashSet::new();
        for r in &d.rows {
            if kind_of(r) == "PART" {
                now = Some(text(r, 1));
                continue;
            }
            if now.as_ref().is_some_and(|n| n != wanted) {
                continue;
            }
            match kind_of(r) {
                "PIN" => {
                    pins.insert(text(r, 1));
                    self.pin(r, t);
                }
                "ATTR" => {
                    let of_pin = pins.contains(&text(r, 2));
                    let shown = yes(r, 6) && (of_pin || alone);
                    let value = text(r, 4);
                    if let Some(at) = spot(r, 7).filter(|_| shown && !value.is_empty()) {
                        let how = s.letters(r, 10);
                        let stand = upright(t, at, len(r, 9), how.h, how.v);
                        self.write(if of_pin { NAMES } else { LABELS }, &value, stand, &how);
                    }
                }
                "DOCTYPE" | "HEAD" | "LINESTYLE" | "FONTSTYLE" | "GROUP" | "CANVAS" => {}
                _ => {
                    if !self.shape(PARTS, r, &s, t) {
                        self.all.unknown += 1;
                    }
                }
            }
        }
    }

    fn pin(&mut self, r: &[Value], t: Affine) {
        let Some(at) = spot(r, 4) else {
            return;
        };
        let (sin, cos) = len(r, 7).to_radians().sin_cos();
        let way = Vec2::new(cos, sin);
        let mut end = at + way * len(r, 6);
        let pen = Pen::default();
        if len(r, 9) == 2.0 {
            // A small ring between the pin and the part.
            let ring = Circle::new(end - way * 3.0, 3.0).to_path(TOLERANCE);
            self.painted(PINS, t * ring, pen);
            end -= way * 6.0;
        }
        self.painted(PINS, t * through(&[at, end]), pen);
        self.all.p.count("pin");
    }

    fn sheet(&mut self, d: &Doc) {
        let s = Styles::of(&d.rows);
        let to = Affine::scale(TEN_MILS);
        // What is said of each component and wire.
        let mut said: HashMap<String, Vec<&Row>> = HashMap::new();
        for r in d.rows.iter().filter(|r| kind_of(r) == "ATTR") {
            said.entry(text(r, 2)).or_default().push(r);
        }
        let mut about: HashMap<String, BTreeMap<String, String>> = HashMap::new();
        for r in &d.rows {
            if self.all.p.full() {
                return;
            }
            match kind_of(r) {
                "COMPONENT" => {
                    let id = text(r, 1);
                    let own = said.get(&id).map(Vec::as_slice).unwrap_or_default();
                    let words = self.about(r.get(7), own);
                    self.component(r, &words, to);
                    about.insert(id, words);
                }
                "WIRE" | "BUS" => {
                    let mut pen = s.pen(r, 3);
                    if kind_of(r) == "BUS" {
                        pen.width = pen.width.or(Some(3.0));
                    }
                    let lines = r.get(2).and_then(Value::as_array);
                    let lines: Vec<Vec<Point>> = (lines.into_iter().flatten())
                        .map(|l| coordinates(Some(l)))
                        .filter(|l| l.len() > 1)
                        .collect();
                    for l in &lines {
                        self.painted(WIRES, to * through(l), pen);
                    }
                    self.joints(&lines, to);
                    self.all.p.count("wire");
                }
                "DOCTYPE" | "HEAD" | "LINESTYLE" | "FONTSTYLE" | "GROUP" | "CANVAS" | "ATTR" => {}
                _ => {
                    if !self.shape(DRAWN, r, &s, to) {
                        self.all.unknown += 1;
                    }
                }
            }
        }
        for r in d.rows.iter().filter(|r| kind_of(r) == "ATTR") {
            let (key, parent) = (text(r, 3), text(r, 2));
            let words = about.get(&parent);
            let mut value = text(r, 4);
            if key == "NET" {
                self.net(&value);
            }
            if let Some(w) = words {
                if value.is_empty() {
                    value = w.get(&key).cloned().unwrap_or_default();
                }
                value = filled(&value, w);
            }
            let (named, valued) = (yes(r, 5), yes(r, 6));
            let shown = match (named, valued) {
                (true, true) if key != "NET" => format!("{key}: {value}"),
                (true, false) if key != "NET" => key,
                (_, true) => value,
                _ => continue,
            };
            if let Some(at) = spot(r, 7) {
                let how = s.letters(r, 10);
                let stand = upright(to, at, len(r, 9), how.h, how.v);
                self.write(LABELS, &shown, stand, &how);
            }
        }
    }

    /// All that is said of a component: of its device first, then by itself.
    fn about(&self, more: Option<&Value>, own: &[&Row]) -> BTreeMap<String, String> {
        let mut words = BTreeMap::new();
        let mut put = |k: &str, v: &Value| {
            let v = match v {
                Value::String(s) => s.clone(),
                Value::Number(n) => n.to_string(),
                _ => return,
            };
            if !v.is_empty() {
                words.insert(k.to_owned(), v);
            }
        };
        let none = Map::new();
        let more = more.and_then(Value::as_object).unwrap_or(&none);
        let device = (own.iter())
            .find(|r| text(r, 3) == "Device")
            .map(|r| text(r, 4))
            .or_else(|| Some(more.get("Device")?.as_str()?.to_owned()));
        if let Some(d) = device.and_then(|d| self.project.devices.get(&d)) {
            d.iter().for_each(|(k, v)| put(k, v));
        }
        more.iter().for_each(|(k, v)| put(k, v));
        for r in own {
            put(&text(r, 3), r.get(4).unwrap_or(&Value::Null));
        }
        words
    }

    fn component(&mut self, r: &[Value], words: &BTreeMap<String, String>, to: Affine) {
        self.all.p.count("component");
        let symbol = words.get("Symbol");
        let Some(d) = symbol.and_then(|s| self.project.find(Kind::Symbol, s)) else {
            self.all.p.count("lost");
            let n = self.all.p.counted("lost");
            self.lost(n, "symbol");
            return;
        };
        let at = spot(r, 3).unwrap_or_default();
        let mirror = match yes(r, 6) {
            true => Affine::scale_non_uniform(-1.0, 1.0),
            false => Affine::IDENTITY,
        };
        let turn = Affine::rotate(len(r, 5).to_radians());
        let t = to * Affine::translate(at.to_vec2()) * mirror * turn;
        self.symbol(d, &text(r, 2), t, false);
    }

    /// Says how many parts there is nothing to draw for.
    fn lost(&mut self, n: u64, what: &str) {
        let tail = format!(" parts without a {what} are not drawn");
        self.all.p.warnings.retain(|w| !w.ends_with(&tail));
        self.all.p.warn(format!("{n}{tail}"));
    }

    /// A dot where three ends of a wire meet, or one lies on the middle of another.
    fn joints(&mut self, lines: &[Vec<Point>], to: Affine) {
        let parts: Vec<(Point, Point)> = (lines.iter())
            .flat_map(|l| l.windows(2).map(|w| (w[0], w[1])))
            .take(4000)
            .collect();
        let near = |a: Point, b: Point| (a - b).hypot() < 1e-3;
        let mut dots: Vec<Point> = Vec::new();
        for p in parts.iter().flat_map(|(a, b)| [*a, *b]) {
            if dots.iter().any(|d| near(*d, p)) {
                continue;
            }
            let ends = (parts.iter())
                .filter(|(a, b)| near(*a, p) || near(*b, p))
                .count();
            let over = parts.iter().any(|(a, b)| {
                let (d, e) = (*b - *a, p - *a);
                let long = d.hypot();
                let along = d.dot(e) / long.max(1e-9);
                along > 1e-3 && along < long - 1e-3 && d.cross(e).abs() / long < 1e-3
            });
            if ends >= 3 || over {
                dots.push(p);
            }
        }
        let color = self.all.p.color(JOINTS);
        for p in dots {
            let dot = to * Circle::new(p, 2.5).to_path(TOLERANCE);
            self.all.p.fill(JOINTS, color, dot);
        }
    }

    // ---- boards and footprints

    /// The names and the colours of the layers.
    fn layers(&mut self, d: &Doc) {
        for r in d.rows.iter().filter(|r| kind_of(r) == "LAYER") {
            let Some(n) = num(r, 1).filter(|n| (1.0..1000.0).contains(n)) else {
                continue;
            };
            let n = n as u32;
            if self.all.p.coats.contains_key(&n) {
                continue;
            }
            let copper = self.all.copper.contains(&n);
            self.all.layer(n);
            if !copper {
                self.all.copper.remove(&n);
            }
            if let (Some(c), Some(coat)) = (colour(&text(r, 5)), self.all.p.coats.get_mut(&n)) {
                coat.color = seen(c);
            }
        }
    }

    fn board(&mut self, d: &Doc) {
        self.layers(d);
        let to = Affine::scale(MIL);
        let mut said: HashMap<String, Vec<&Row>> = HashMap::new();
        for r in d.rows.iter().filter(|r| kind_of(r) == "ATTR") {
            // The rest has the places that `about` looks at.
            said.entry(text(r, 3)).or_default().push(r);
        }
        // Copper as it was poured, by the area it belongs to.
        let mut poured: HashMap<String, Vec<&Row>> = HashMap::new();
        let kept = self.project.poured.iter();
        for r in kept.chain(&d.rows).filter(|r| kind_of(r) == "POURED") {
            poured.entry(text(r, 2)).or_default().push(r);
        }
        for r in &d.rows {
            if self.all.p.full() {
                return;
            }
            match kind_of(r) {
                "COMPONENT" => {
                    let own = said.get(&text(r, 1)).map(Vec::as_slice);
                    self.placed(r, own.unwrap_or_default(), to);
                }
                "ATTR" => {
                    if yes(r, 10)
                        && let Some(at) = spot(r, 5)
                    {
                        let n = len(r, 4) as u32;
                        let how = [16, 17, 20];
                        self.words(n, &text(r, 8), at, r, [11, 12], how, to);
                    }
                }
                "POUR" => {
                    let n = len(r, 4) as u32;
                    let edge = area(r.get(8), 1.0);
                    match poured.get(&text(r, 1)) {
                        Some(all) => self.poured(n, all, &edge, to),
                        None => {
                            self.all.line(n, to * edge, 0.0);
                            self.all.p.warn("Copper pours are drawn as outlines");
                        }
                    }
                    self.net(&text(r, 3));
                }
                "NET" => self.net(&text(r, 1)),
                _ => self.item(r, to, false),
            }
        }
    }

    /// The copper poured into an area.
    fn poured(&mut self, n: u32, all: &[&Row], edge: &BezPath, to: Affine) {
        let long = |p: &BezPath| {
            let b = p.bounding_box();
            b.width().max(b.height())
        };
        let mut own = BezPath::new();
        for r in all {
            own.extend(area(r.get(5), 1.0));
        }
        // Its points are counted in tens as a rule, and then so are the degrees of its arcs.
        let (k, turn) = match long(&own) * 4.0 < long(edge) {
            true => (10.0, 0.1),
            false => (1.0, 1.0),
        };
        for r in all {
            let p = to * Affine::scale(k) * area(r.get(5), turn);
            if yes(r, 4) {
                self.all.fill(n, p);
            } else {
                self.all.line(n, p, 0.2);
            }
        }
    }

    fn placed(&mut self, r: &[Value], own: &[&Row], to: Affine) {
        self.all.p.count("component");
        // A board's texts have their key and value four places further on than a sheet's.
        let moved: Vec<Row> = (own.iter())
            .map(|r| {
                let at = |i: usize| r.get(i).cloned().unwrap_or(Value::Null);
                vec![Value::Null, Value::Null, Value::Null, at(7), at(8)]
            })
            .collect();
        let words = self.about(r.get(7), &moved.iter().collect::<Vec<_>>());
        let named = words.get("Footprint");
        let Some(d) = named.and_then(|f| self.project.find(Kind::Footprint, f)) else {
            self.all.p.count("bare");
            let n = self.all.p.counted("bare");
            self.lost(n, "footprint");
            return;
        };
        let under = len(r, 3) == 2.0;
        let at = spot(r, 4).unwrap_or_default();
        let flip = match under {
            true => Affine::scale_non_uniform(1.0, -1.0),
            false => Affine::IDENTITY,
        };
        self.footprint(d, to * place(at, len(r, 6)) * flip, under, false);
    }

    fn footprint(&mut self, d: &Doc, t: Affine, under: bool, alone: bool) {
        let canvas = d.rows.iter().find(|r| kind_of(r) == "CANVAS");
        let from = canvas.and_then(|r| spot(r, 1)).unwrap_or_default();
        let t = t * Affine::translate(-from.to_vec2());
        for r in &d.rows {
            if kind_of(r) == "ATTR" {
                if let Some(at) = spot(r, 5).filter(|_| alone && yes(r, 10)) {
                    let n = len(r, 4) as u32;
                    self.words(n, &text(r, 8), at, r, [11, 12], [16, 17, 20], t);
                }
                continue;
            }
            self.item(r, t, under);
        }
    }

    /// Anything of a board or a footprint. `under`: of one on the other side.
    fn item(&mut self, r: &[Value], t: Affine, under: bool) {
        let side = |i: usize| {
            let n = len(r, i) as u32;
            if under { Edition::Pro.under(n) } else { n }
        };
        match kind_of(r) {
            "LINE" => {
                if let (Some(a), Some(b)) = (spot(r, 5), spot(r, 7)) {
                    let p = t * through(&[a, b]);
                    self.all.line(side(4), p, len(r, 9).abs() * MIL);
                    self.all.p.count("track");
                }
            }
            "ARC" => {
                if let (Some(a), Some(b)) = (spot(r, 5), spot(r, 7)) {
                    let p = t * bent(a, b, len(r, 9));
                    self.all.line(side(4), p, len(r, 10).abs() * MIL);
                    self.all.p.count("track");
                }
            }
            "VIA" => {
                let Some(c) = spot(r, 5) else {
                    return;
                };
                let (drill, d) = (len(r, 7).abs(), len(r, 8).abs());
                let mut p = Circle::new(c, d / 2.0).to_path(TOLERANCE);
                p.extend(Circle::new(c, drill / 2.0).to_path(TOLERANCE));
                self.all.fill(Edition::Pro.multi(), t * p);
                self.all.p.count("via");
                self.all.hole(drill * MIL);
            }
            "POLY" => {
                let p = t * area(r.get(6), 1.0);
                self.all.line(side(4), p, len(r, 5).abs() * MIL);
            }
            "FILL" => self.all.fill(side(4), t * area(r.get(7), 1.0)),
            "TEARDROP" => self.all.fill(side(3), t * area(r.get(4), 1.0)),
            "REGION" => self.all.line(side(3), t * area(r.get(6), 1.0), 0.0),
            "PAD" => self.pad(r, t, side(4)),
            "IMAGE" => self.mark(r, t, side(3)),
            "OBJ" => {
                let Some(a) = spot(r, 5) else {
                    return;
                };
                let (w, h) = (len(r, 7), len(r, 8));
                let own = match yes(r, 10) {
                    true => Affine::new([-w, 0.0, 0.0, -h, a.x + w, a.y]),
                    false => Affine::new([w, 0.0, 0.0, -h, a.x, a.y]),
                };
                let to = t * Affine::rotate_about(len(r, 9).to_radians(), a) * own;
                let n = self.all.layer(side(3));
                let url = text(r, 11);
                self.all.picture(n, self.project.picture(&url), to);
            }
            "STRING" => {
                if let Some(at) = spot(r, 4) {
                    let how = [12, 13, 16];
                    self.words(side(3), &text(r, 6), at, r, [7, 8], how, t);
                }
            }
            "DOCTYPE" | "HEAD" | "CANVAS" | "LAYER" | "LAYER_PHYS" | "ACTIVE_LAYER" | "NET"
            | "PRIMITIVE" | "RULE" | "RULE_TEMPLATE" | "RULE_SELECTOR" | "PAD_NET" | "POURED"
            | "SILK_OPTS" | "PREFERENCE" | "PARTITION" | "PANELIZE" | "PANELIZE_STAMP"
            | "PANELIZE_SIDE" | "GROUP" | "CONNECT" | "PROP" | "EQLEN_GRP" | "DIFF_PAIR"
            | "NETCLASS" | "PAD_PAIR_GRP" => {}
            _ => self.all.unknown += 1,
        }
    }

    /// A text: `font` its family and height, `how` its corner, its turn and whether it is
    /// mirrored.
    #[expect(clippy::too_many_arguments, reason = "all that a text is")]
    fn words(
        &mut self,
        n: u32,
        s: &str,
        at: Point,
        r: &[Value],
        font: [usize; 2],
        how: [usize; 3],
        t: Affine,
    ) {
        let corner = num(r, how[0])
            .filter(|c| (1.0..=9.0).contains(c))
            .unwrap_or(3.0) as u8
            - 1;
        let h = [HAlign::Left, HAlign::Center, HAlign::Right][usize::from(corner / 3)];
        let v = [VAlign::Top, VAlign::Middle, VAlign::Baseline][usize::from(corner % 3)];
        let n = self.all.layer(n);
        // Text space is in millimetres already.
        let [a, b, c, d, ..] = t.as_coeffs();
        let bare = Affine::new([a / MIL, b / MIL, c / MIL, d / MIL, 0.0, 0.0]);
        let mut to = Affine::translate((t * at).to_vec2())
            * bare
            * Affine::rotate(len(r, how[1]).to_radians());
        if yes(r, how[2]) {
            to *= Affine::scale_non_uniform(-1.0, 1.0);
        }
        let stand = Stand {
            to,
            h,
            v,
            wrap: 0.0,
        };
        let face = face(len(r, font[1]).abs() * 0.7 * MIL, &text(r, font[0]));
        let color = self.all.p.color(n);
        self.all.p.text(n, color, &written(s), stand, &face);
    }

    fn pad(&mut self, r: &[Value], t: Affine, layer: u32) {
        let Some(c) = spot(r, 6) else {
            return;
        };
        let own = place(c, len(r, 8));
        let shape = r.get(10).and_then(Value::as_array);
        let shape = shape.map(Vec::as_slice).unwrap_or_default();
        let (w, h) = (len(shape, 1).abs(), len(shape, 2).abs());
        let mut p = match kind_of(shape) {
            "RECT" => {
                let part = len(shape, 3).clamp(0.0, 50.0) / 100.0;
                own * round_rect(w, h, w.min(h) * part)
            }
            "ELLIPSE" | "OVAL" => own * oval(w, h),
            "POLY" | "POLYGON" => {
                let p = area(shape.get(1), 1.0);
                // Counted from the pad, or from where the footprint is.
                let middle = p.bounding_box().center();
                match (middle - c).hypot() <= middle.to_vec2().hypot() {
                    true => p,
                    false => own * p,
                }
            }
            _ => BezPath::new(),
        };
        let hole = r.get(9).and_then(Value::as_array);
        let hole = hole.map(Vec::as_slice).unwrap_or_default();
        let (x, y) = (len(hole, 1).abs(), len(hole, 2).abs());
        let mut layer = layer;
        if x > 0.0 || y > 0.0 {
            let (x, y) = (if x > 0.0 { x } else { y }, if y > 0.0 { y } else { x });
            let turn = Affine::rotate(len(r, 14).to_radians());
            let round = match kind_of(hole) {
                "SLOT" => oval(x, y),
                _ => Circle::new(Point::ORIGIN, x / 2.0).to_path(TOLERANCE),
            };
            p.extend(own * turn * round);
            self.all.hole(x.min(y) * MIL);
            layer = Edition::Pro.multi();
        }
        self.all.fill(layer, t * p);
        self.all.p.count("pad");
    }

    /// A drawing scaled into its frame.
    fn mark(&mut self, r: &[Value], t: Affine, layer: u32) {
        let Some(at) = spot(r, 4) else {
            return;
        };
        let p = area(r.get(10), 1.0);
        let b = p.bounding_box();
        if b.width() <= 0.0 || b.height() <= 0.0 {
            return;
        }
        let (w, h) = (len(r, 6).abs(), len(r, 7).abs());
        // Its upper left corner on the place.
        let mut own = Affine::translate(at.to_vec2())
            * Affine::scale_non_uniform(w / b.width(), h / b.height())
            * Affine::translate((-b.x0, -b.y1));
        if yes(r, 9) {
            own = Affine::translate((at.x * 2.0 + w, 0.0))
                * Affine::scale_non_uniform(-1.0, 1.0)
                * own;
        }
        let turn = Affine::rotate_about(len(r, 8).to_radians(), at);
        self.all.fill(layer, t * turn * own * p);
    }
}

/// `={Manufacturer Part}` and the like with what the names stand for.
fn filled(s: &str, words: &BTreeMap<String, String>) -> String {
    let Some(mut rest) = s.strip_prefix('=') else {
        return s.to_owned();
    };
    let mut out = String::new();
    while let Some((before, more)) = rest.split_once('{') {
        let Some((name, after)) = more.split_once('}') else {
            break;
        };
        out.push_str(before);
        out.push_str(words.get(name).map_or("", String::as_str));
        rest = after;
    }
    out.push_str(rest);
    out
}

/// One outline, or a list of them: `x, y, "L", x, y …, "ARC", angle, x, y, "C", …`, whole
/// circles and rectangles. `turn`: what angles are multiplied by.
fn area(v: Option<&Value>, turn: f64) -> BezPath {
    let mut p = BezPath::new();
    let Some(all) = v.and_then(Value::as_array) else {
        return p;
    };
    if all.first().is_some_and(Value::is_array) {
        for one in all {
            p.extend(area(Some(one), turn));
        }
        return p;
    }
    let get = |i: usize| all.get(i).and_then(amount);
    let two = |i: usize| Some(Point::new(get(i)?, get(i + 1)?));
    let mut now = Point::ORIGIN;
    let mut begun = false;
    let mut line = false;
    let mut i = 0;
    let begin = |p: &mut BezPath, now: Point, begun: &mut bool| {
        if !*begun {
            p.move_to(now);
            *begun = true;
        }
    };
    while i < all.len() {
        let Value::String(word) = &all[i] else {
            let Some(q) = two(i) else {
                break;
            };
            if line {
                begin(&mut p, now, &mut begun);
                p.line_to(q);
            } else {
                begun = false;
            }
            now = q;
            i += 2;
            continue;
        };
        i += 1;
        line = false;
        match &**word {
            "L" => line = true,
            "ARC" | "CARC" => {
                let (Some(deg), Some(q)) = (get(i), two(i + 1)) else {
                    break;
                };
                begin(&mut p, now, &mut begun);
                p.extend(bent(now, q, deg * turn).into_iter().skip(1));
                now = q;
                i += 3;
            }
            "C" => {
                let (Some(a), Some(b), Some(q)) = (two(i), two(i + 2), two(i + 4)) else {
                    break;
                };
                begin(&mut p, now, &mut begun);
                p.curve_to(a, b, q);
                now = q;
                i += 6;
            }
            "CIRCLE" => {
                let (Some(c), Some(r)) = (two(i), get(i + 2)) else {
                    break;
                };
                p.extend(Circle::new(c, r.abs()).to_path(TOLERANCE));
                begun = false;
                i += 3;
            }
            "R" => {
                let (Some(a), Some(w), Some(h)) = (two(i), get(i + 2), get(i + 3)) else {
                    break;
                };
                let deg = get(i + 4).unwrap_or(0.0);
                let round = get(i + 5).unwrap_or(0.0);
                // From its upper left corner, about which it is turned.
                let middle = Affine::translate(a.to_vec2() + Vec2::new(w, -h) / 2.0);
                let own = middle * round_rect(w.abs(), h.abs(), round);
                p.extend(Affine::rotate_about(deg.to_radians(), a) * own);
                begun = false;
                i += 4;
                while i < all.len() && all[i].is_number() {
                    i += 1;
                }
            }
            _ => {}
        }
    }
    p
}

#[cfg(test)]
pub(super) fn outline(v: &Value) -> BezPath {
    area(Some(v), 1.0)
}
