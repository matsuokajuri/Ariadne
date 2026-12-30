//! What of the file an expression can reach by name or number: compositions, layers, their
//! effects and masks, shapes in groups, and the properties of all of them.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::Value;

use super::parse::Code;
use crate::prop::{Bez, PathProp, Prop};

/// The file itself, kept for the expressions, and what they have asked for of it.
#[derive(Debug, Default)]
pub(crate) struct Doc {
    pub json: Value,
    told: Mutex<HashMap<usize, Arc<Told>>>,
}

/// A property as read for another one's expression.
#[derive(Debug)]
pub(super) struct Told {
    pub raw: Raw,
    pub code: Option<Code>,
    /// The time last asked for, and what it was then.
    pub last: Mutex<Option<(u64, Got)>>,
}

#[derive(Debug)]
pub(super) enum Raw {
    Numbers(Prop),
    Path(PathProp),
}

/// What a property is at some time.
#[derive(Clone, Debug)]
pub(crate) enum Got {
    Numbers(Vec<f64>),
    Path(Bez),
}

/// Where a value of the file lies in memory; the file stays where it is.
pub(super) fn place(v: &Value) -> usize {
    std::ptr::from_ref(v).addr()
}

impl Doc {
    pub fn new(json: Value) -> Doc {
        Doc {
            json,
            told: Mutex::default(),
        }
    }

    pub(super) fn told(&self, v: &Value, path: bool) -> Arc<Told> {
        let mut all = self.told.lock().unwrap_or_else(PoisonError::into_inner);
        let one = all.entry(place(v)).or_insert_with(|| {
            let text = v.get("x").and_then(Value::as_str);
            Arc::new(Told {
                raw: match path {
                    true => Raw::Path(PathProp::parse(Some(v))),
                    false => Raw::Numbers(Prop::parse(Some(v), &[0.0])),
                },
                code: text.and_then(Code::read),
                last: Mutex::default(),
            })
        });
        Arc::clone(one)
    }
}

/// A layer and those it is among.
#[derive(Clone, Copy, Debug)]
pub(super) struct Home<'a> {
    pub layers: &'a Value,
    pub layer: &'a Value,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Node<'a> {
    Comp(&'a Value),
    Layer(Home<'a>),
    Effects(Home<'a>),
    Effect(Home<'a>, &'a Value),
    Mask(Home<'a>, &'a Value),
    /// What is in a group, or in the layer.
    Shapes(Home<'a>, &'a Value),
    /// A group, a shape, or a transform (a layer's too).
    Item(Home<'a>, &'a Value),
    /// A property; whether it is a path.
    Prop(Home<'a>, &'a Value, bool),
}

impl PartialEq for Node<'_> {
    fn eq(&self, o: &Self) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(o)
            && place(self.json()) == place(o.json())
    }
}

/// How something is asked for.
#[derive(Clone, Copy, Debug)]
pub(super) enum By<'s> {
    Name(&'s str),
    Number(f64),
}

fn list(v: &Value) -> impl Iterator<Item = &Value> + Clone {
    v.as_array().into_iter().flatten()
}

fn text<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

fn number(v: &Value, k: &str) -> Option<f64> {
    v.get(k).and_then(Value::as_f64)
}

/// One of a list by its name, After Effects' name for it, its own number, or its place.
fn among<'a>(all: impl Iterator<Item = &'a Value> + Clone, by: By) -> Option<&'a Value> {
    match by {
        By::Name(n) => (all.clone())
            .find(|v| text(v, "nm") == n)
            .or_else(|| all.clone().find(|v| text(v, "mn") == n)),
        By::Number(n) => (all.clone())
            .find(|v| number(v, "ix") == Some(n))
            .or_else(|| all.clone().nth((n as usize).checked_sub(1)?)),
    }
}

/// Names without spaces and capitals.
fn plain(n: &str) -> String {
    let n = n.chars().filter(|c| *c != ' ');
    n.flat_map(char::to_lowercase).collect()
}

/// Where the property called `name` is kept in a shape of type `ty`.
fn key(ty: &str, name: &str) -> Option<&'static str> {
    let name = plain(name);
    let n = name.strip_prefix("adbe").unwrap_or(&name);
    let n = n.strip_prefix("vector").unwrap_or(n);
    let own = match ty {
        "rc" => "rect",
        "el" => "ellipse",
        "sr" => "star",
        "tm" => "trim",
        "rp" => "repeater",
        _ => "",
    };
    let n = n.strip_prefix(own).unwrap_or(n);
    Some(match (ty, n) {
        ("sh", "path" | "shape") => "ks",
        ("rc" | "el", "size") => "s",
        ("rc" | "el" | "sr" | "tr", "position") => "p",
        ("rc", "roundness") => "r",
        ("sr", "points") => "pt",
        ("sr", "rotation") => "r",
        ("sr", "outerradius") => "or",
        ("sr", "innerradius") => "ir",
        // One of After Effects' own names is misspelt.
        ("sr", "outerroundness" | "outerroundess") => "os",
        ("sr", "innerroundness" | "innerroundess") => "is",
        ("tm", "start") => "s",
        ("tm", "end") => "e",
        ("tm" | "rp", "offset") => "o",
        ("rp", "copies") => "c",
        ("fl" | "st", "color" | "fillcolor" | "strokecolor") => "c",
        ("fl" | "st" | "gf" | "gs", "opacity" | "fillopacity" | "strokeopacity") => "o",
        ("st" | "gs", "strokewidth" | "width") => "w",
        ("gf" | "gs", "startpoint" | "gradstartpt") => "s",
        ("gf" | "gs", "endpoint" | "gradendpt") => "e",
        ("rd", "radius" | "roundcornerradius") => "r",
        ("tr", "anchorpoint" | "anchor") => "a",
        ("tr", "scale") => "s",
        ("tr", "rotation" | "rotatez" | "zrotation") => "r",
        ("tr", "xrotation" | "rotatex") => "rx",
        ("tr", "yrotation" | "rotatey") => "ry",
        ("tr", "orientation") => "or",
        ("tr", "opacity" | "groupopacity") => "o",
        ("tr", "skew") => "sk",
        ("tr", "skewaxis") => "sa",
        ("tr", "xposition" | "position_0") => "x",
        ("tr", "yposition" | "position_1") => "y",
        _ => return None,
    })
}

impl<'a> Node<'a> {
    pub fn json(&self) -> &'a Value {
        match *self {
            Node::Comp(v)
            | Node::Effect(_, v)
            | Node::Mask(_, v)
            | Node::Shapes(_, v)
            | Node::Item(_, v)
            | Node::Prop(_, v, _) => v,
            Node::Layer(h) | Node::Effects(h) => h.layer,
        }
    }

    /// A layer of a composition.
    pub fn layer(layers: &'a Value, by: By) -> Option<Node<'a>> {
        let mut all = list(layers);
        let layer = match by {
            By::Name(n) => all.find(|l| text(l, "nm") == n)?,
            By::Number(n) => all.find(|l| number(l, "ind") == Some(n))?,
        };
        Some(Node::Layer(Home { layers, layer }))
    }

    pub fn parent(home: Home<'a>) -> Option<Node<'a>> {
        Node::layer(home.layers, By::Number(number(home.layer, "parent")?))
    }

    pub fn effect(home: Home<'a>, by: By) -> Option<Node<'a>> {
        let all = list(home.layer.get("ef")?);
        Some(Node::Effect(home, among(all, by)?))
    }

    pub fn mask(home: Home<'a>, by: By) -> Option<Node<'a>> {
        let all = list(home.layer.get("masksProperties")?);
        Some(Node::Mask(home, among(all, by)?))
    }

    /// One of the shapes in a layer or group.
    pub fn content(self, by: By) -> Option<Node<'a>> {
        match self {
            Node::Layer(h) => Node::Shapes(h, h.layer.get("shapes")?).content(by),
            Node::Item(h, v) => Node::Shapes(h, v.get("it")?).content(by),
            Node::Shapes(h, v) => {
                let all = list(v).filter(|v| text(v, "ty") != "tr");
                Some(Node::Item(h, among(all, by)?))
            }
            _ => None,
        }
    }

    pub fn transform(self) -> Option<Node<'a>> {
        match self {
            Node::Layer(h) => Some(Node::Item(h, h.layer.get("ks")?)),
            Node::Item(h, v) => {
                let tr = list(v.get("it")?).find(|v| text(v, "ty") == "tr")?;
                Some(Node::Item(h, tr))
            }
            _ => None,
        }
    }

    /// `node(name)` and `node(number)`.
    pub fn child(self, by: By) -> Option<Node<'a>> {
        let name = match by {
            By::Name(n) => plain(n),
            By::Number(n) => n.to_string(),
        };
        match self {
            Node::Layer(h) => match &*name {
                "2" | "contents" | "adberootvectorsgroup" => {
                    Some(Node::Shapes(h, h.layer.get("shapes")?))
                }
                "4" | "effects" | "adbeeffectparade" => Some(Node::Effects(h)),
                "1" | "6" | "transform" | "adbetransformgroup" => self.transform(),
                _ => None,
            },
            Node::Effects(h) => Node::effect(h, by),
            Node::Effect(h, v) => {
                let one = among(list(v.get("ef")?), by)?;
                match one.get("v") {
                    Some(v) => Some(Node::Prop(h, v, false)),
                    None => Some(Node::Effect(h, one)),
                }
            }
            Node::Shapes(..) => self.content(by),
            Node::Item(h, v) if v.get("it").is_some() => match &*name {
                "2" | "contents" | "adbevectorsgroup" => Some(Node::Shapes(h, v.get("it")?)),
                "3" | "transform" | "adbevectortransformgroup" => self.transform(),
                _ => None,
            },
            Node::Item(h, v) => match by {
                By::Name(n) => self.named(n),
                By::Number(n) => {
                    let own = |v: &Value| number(v, "ix") == Some(n) && v.get("k").is_some();
                    let (k, v) = v.as_object()?.iter().find(|(_, v)| own(v))?;
                    Some(Node::Prop(h, v, k == "ks"))
                }
            },
            Node::Mask(..) => match by {
                By::Name(n) => self.named(n),
                By::Number(_) => None,
            },
            Node::Comp(_) | Node::Prop(..) => None,
        }
    }

    /// `node.name`, where that is something of the file too.
    pub fn named(self, name: &str) -> Option<Node<'a>> {
        match self {
            Node::Layer(_) if name == "transform" => self.transform(),
            Node::Layer(_) => self.transform()?.named(name),
            Node::Item(_, v) if v.get("it").is_some() => match name {
                "transform" => self.transform(),
                "content" => self.child(By::Number(2.0)),
                _ => None,
            },
            Node::Item(h, v) => {
                // A layer's own transform has no type.
                let ty = v.get("ty").and_then(Value::as_str).unwrap_or("tr");
                let k = key(ty, name)?;
                let one = match k {
                    "x" | "y" => v.get("p")?.get(k)?,
                    "r" if ty == "tr" => v.get("r").or_else(|| v.get("rz"))?,
                    k => v.get(k)?,
                };
                Some(Node::Prop(h, one, k == "ks"))
            }
            Node::Mask(h, v) => {
                let k = match &*plain(name) {
                    "maskpath" | "adbemaskshape" => "pt",
                    "maskopacity" | "adbemaskopacity" => "o",
                    "maskfeather" | "adbemaskfeather" => "f",
                    "maskexpansion" | "adbemaskoffset" => "x",
                    _ => return None,
                };
                Some(Node::Prop(h, v.get(k)?, k == "pt"))
            }
            _ => None,
        }
    }
}

/// The property at `at`, and what it is in, from the nearest: for a shape itself, those with
/// it in a group, the group and so on; the transform of a group is in the group at once.
pub(super) fn around<'a>(home: Home<'a>, at: usize) -> Option<(&'a Value, Vec<Node<'a>>)> {
    fn look<'a>(
        home: Home<'a>,
        all: &'a Value,
        at: usize,
        out: &mut Vec<Node<'a>>,
    ) -> Option<&'a Value> {
        for item in list(all) {
            if let Some(v) = item.as_object()?.values().find(|v| place(v) == at) {
                out.push(Node::Item(home, item));
                if text(item, "ty") != "tr" {
                    out.push(Node::Shapes(home, all));
                }
                return Some(v);
            }
            if let Some(it) = item.get("it")
                && let Some(v) = look(home, it, at, out)
            {
                out.push(Node::Item(home, item));
                out.push(Node::Shapes(home, all));
                return Some(v);
            }
        }
        None
    }
    let mut out = Vec::new();
    let l = home.layer;
    let v = match l.get("shapes").and_then(|s| look(home, s, at, &mut out)) {
        Some(v) => v,
        None => {
            let ks = l.get("ks")?;
            out.push(Node::Item(home, ks));
            ks.as_object()?.values().find(|v| place(v) == at)?
        }
    };
    out.push(Node::Layer(home));
    Some((v, out))
}
