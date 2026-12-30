//! Lottie animations (Bodymovin JSON, the Lottie specification's model) and `.lottie`
//! packages (a ZIP with a manifest and `animations/*.json`), read into a layer tree and
//! drawn frame by frame as `specular-drawpage` pages.
//!
//! Drawn: shape layers (groups with transforms; rectangles, ellipses, polystars and paths;
//! solid and gradient fills and strokes with dashes; trims, rounded corners, pucker and
//! bloat, twists, zig-zags, offset and merged paths, repeaters), solid layers, image layers
//! with embedded pictures, text layers (the file's own letters or fonts of the computer,
//! boxes, text on paths, animators), precompositions (with their own time and size), null
//! layers as parents, layer transforms through the parent chain (those in space seen from
//! straight ahead), masks (with opacity, feather and expansion), track mattes, blend modes,
//! fills, tints, tritones, shadows, glows, blurs and strokes as effects. Keyframes ease
//! along their cubic beziers; positions follow their spatial tangents. Expressions that
//! only do sums, or ask about the property's own keys, its layer's effects and the time,
//! are worked out; the others leave the keys as they are.
//!
//! Not drawn, and counted: cameras, other effects and styles, sounds. Nothing is fetched:
//! pictures referenced by URL are left out.

mod cut;
mod effect;
mod expr;
mod film;
mod pag;
mod prop;
mod render;
mod shape;
mod text;

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use serde_json::Value;
use specular_drawpage::{Blend, ImageDecoder};

pub use pag::{is_pag, open_pag};
pub use render::frame_page;

use cut::How;
use effect::Effect;
use expr::{Around, Control};
use film::Film;
use prop::{PathProp, Prop, Reader};
use text::{Fonts, Text};

/// Why an animation was not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Malformed(String),
    Unsupported(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Malformed(s) => write!(f, "damaged Lottie animation: {s}"),
            Error::Unsupported(s) => f.write_str(s),
        }
    }
}

impl std::error::Error for Error {}

/// Largest JSON read.
const MAX_JSON: usize = 128 << 20;
/// Most frames played.
pub const MAX_FRAMES: u32 = 36_000;
/// Deepest nesting of groups and precompositions followed.
const MAX_DEPTH: usize = 32;

/// Whether `d` is a Lottie animation: a JSON object naming the version, frame rate, in and
/// out points and size near its start, or near its end (exporters that write the assets
/// first put them last), or some here and some there.
pub fn is_lottie_json(d: &[u8]) -> bool {
    let h = &d[..d.len().min(4096)];
    let start = h
        .iter()
        .position(|b| !b.is_ascii_whitespace() && *b != 0xEF && *b != 0xBB && *b != 0xBF);
    if start.is_none_or(|i| h[i] != b'{') {
        return false;
    }
    let tail = &d[d.len().saturating_sub(4096)..];
    let has = |h: &[u8], k: &[u8]| h.windows(k.len()).any(|w| w == k);
    let keys: [&[u8]; 6] = [
        b"\"v\"", b"\"fr\"", b"\"ip\"", b"\"op\"", b"\"w\"", b"\"h\"",
    ];
    keys.iter().all(|k| has(h, k))
        || keys.iter().all(|k| has(tail, k))
        // Some at the start and the rest after the layers.
        || has(h, b"\"layers\"") && keys.iter().all(|k| has(h, k) || has(tail, k))
}

/// Whether `d` is a `.lottie` package: a ZIP holding `manifest.json` and an animation.
pub fn is_dotlottie(d: &[u8]) -> bool {
    d.starts_with(b"PK\x03\x04")
        && specular_ora::zip::Zip::parse(d).is_ok_and(|z| {
            z.find("manifest.json").is_some() && z.entries.iter().any(|e| is_animation(&e.name))
        })
}

/// Whether a package's part is an animation (`a/` since version 2).
fn is_animation(name: &str) -> bool {
    (name.starts_with("animations/") || name.starts_with("a/")) && name.ends_with(".json")
}

/// A layer transform.
#[derive(Clone, Debug)]
pub(crate) struct Transform {
    pub anchor: Prop,
    pub position: Prop,
    /// Split position: x and y apart.
    pub split: Option<(Prop, Prop)>,
    pub scale: Prop,
    pub rotation: Prop,
    pub opacity: Prop,
    pub skew: Prop,
    pub skew_axis: Prop,
    /// Turned in space: about x and y, and the orientation about all three.
    pub space: Option<[Prop; 3]>,
}

impl Transform {
    /// The one that changes nothing.
    pub fn still() -> Transform {
        let zero = || Prop::Fixed(vec![0.0, 0.0]);
        Transform {
            anchor: zero(),
            position: zero(),
            split: None,
            scale: Prop::Fixed(vec![100.0, 100.0]),
            rotation: zero(),
            opacity: Prop::Fixed(vec![100.0]),
            skew: zero(),
            skew_axis: zero(),
            space: None,
        }
    }

    fn parse(v: Option<&Value>, rd: &Reader) -> Transform {
        let g = |k: &str| v.and_then(|v| v.get(k));
        let p = g("p");
        let split = p
            .filter(|p| p.get("s").and_then(Value::as_bool) == Some(true))
            .map(|p| (rd.prop(p.get("x"), &[0.0]), rd.prop(p.get("y"), &[0.0])));
        let space = ["rx", "ry", "or"].iter().any(|k| g(k).is_some());
        Transform {
            anchor: rd.prop(g("a"), &[0.0, 0.0]),
            position: rd.prop(p, &[0.0, 0.0]),
            split,
            scale: rd.prop(g("s"), &[100.0, 100.0]),
            rotation: rd.prop(g("r").or(g("rz")), &[0.0]),
            opacity: rd.prop(g("o"), &[100.0]),
            skew: rd.prop(g("sk"), &[0.0]),
            skew_axis: rd.prop(g("sa"), &[0.0]),
            space: space.then(|| {
                [
                    rd.prop(g("rx"), &[0.0]),
                    rd.prop(g("ry"), &[0.0]),
                    rd.prop(g("or"), &[0.0, 0.0, 0.0]),
                ]
            }),
        }
    }
}

/// A gradient: start, end, colour stops (count, values), radial or linear.
#[derive(Clone, Debug)]
pub(crate) struct Gradient {
    pub radial: bool,
    pub start: Prop,
    pub end: Prop,
    pub count: usize,
    pub stops: Prop,
    /// Where a radial one is brightest: how far out, per cent, and its angle to the end.
    pub highlight: Option<(Prop, Prop)>,
}

/// A star or polygon.
#[derive(Clone, Debug)]
pub(crate) struct Star {
    pub star: bool,
    pub points: Prop,
    pub position: Prop,
    pub rotation: Prop,
    pub inner: Prop,
    pub outer: Prop,
    pub inner_round: Prop,
    pub outer_round: Prop,
    /// Drawn the other way round.
    pub back: bool,
}

/// What a line is painted with.
#[derive(Clone, Debug)]
pub(crate) enum Ink {
    Colour(Prop),
    Gradient(Gradient),
}

/// How a line is drawn.
#[derive(Clone, Debug)]
pub(crate) struct Style {
    pub width: Prop,
    pub cap: u8,
    pub join: u8,
    pub miter: f64,
    pub dashes: Vec<(char, Prop)>,
}

#[derive(Clone, Debug)]
pub(crate) enum Item {
    Group {
        items: Vec<Item>,
        transform: Option<Box<Transform>>,
    },
    Rect {
        position: Prop,
        size: Prop,
        round: Prop,
        back: bool,
    },
    Ellipse {
        position: Prop,
        size: Prop,
        back: bool,
    },
    Star(Box<Star>),
    Path(PathProp, bool),
    Fill {
        colour: Prop,
        opacity: Prop,
        even_odd: bool,
    },
    GradientFill {
        g: Box<Gradient>,
        opacity: Prop,
        even_odd: bool,
    },
    Stroke {
        paint: Box<Ink>,
        opacity: Prop,
        line: Box<Style>,
    },
    /// The paint before it goes on top of its group's others.
    Above,
    Trim {
        start: Prop,
        end: Prop,
        offset: Prop,
        /// All paths one after the other, not each for itself.
        together: bool,
    },
    Round(Prop),
    Pucker(Prop),
    Twist {
        angle: Prop,
        centre: Prop,
    },
    ZigZag {
        ridges: Prop,
        size: Prop,
        smooth: Prop,
    },
    Offset {
        amount: Prop,
        join: u8,
        miter: Prop,
    },
    /// Paths made one; without a way they are only taken together.
    Merge(Option<How>),
    Repeat {
        copies: Prop,
        offset: Prop,
        transform: Box<Transform>,
        start: Prop,
        end: Prop,
        /// Later copies on top.
        above: bool,
    },
}

#[derive(Clone, Debug)]
pub(crate) struct Mask {
    pub mode: char,
    pub inverted: bool,
    pub path: PathProp,
    pub opacity: Prop,
    pub feather: Prop,
    pub expansion: Prop,
}

#[derive(Clone, Debug)]
pub(crate) enum Content {
    Shapes(Vec<Item>),
    Solid {
        colour: [u8; 4],
        w: f64,
        h: f64,
    },
    Image(String),
    Precomp {
        id: String,
        w: f64,
        h: f64,
        remap: Option<Prop>,
    },
    Text(Box<Text>),
    Null,
    /// Not drawn.
    Unsupported,
}

#[derive(Clone, Debug)]
pub(crate) struct Layer {
    pub index: Option<i64>,
    pub parent: Option<i64>,
    pub content: Content,
    pub transform: Transform,
    pub in_point: f64,
    pub out_point: f64,
    pub start: f64,
    pub stretch: f64,
    pub hidden: bool,
    pub masks: Vec<Mask>,
    /// Matte type of this layer (1 alpha, 2 inverted alpha, 3 luma, 4 inverted luma).
    pub matte: u8,
    /// The layer that is this one's matte, by its index (newer exports).
    pub matte_by: Option<i64>,
    /// This layer is the matte of the next.
    pub is_matte: bool,
    pub blend: Option<Blend>,
    pub effects: Vec<Effect>,
    pub styles: Vec<Effect>,
    /// Turned along its way.
    pub orient: bool,
    /// A precomposition that is not cut off at its edges.
    pub open: bool,
}

/// A picture and the size it is shown at.
#[derive(Clone)]
pub(crate) struct Picture {
    pub image: Arc<specular_drawpage::Image>,
    pub size: Option<(f64, f64)>,
    /// Where its corner is.
    pub at: (f64, f64),
}

/// A read animation.
pub struct Animation {
    pub width: f64,
    pub height: f64,
    pub frame_rate: f64,
    pub in_point: f64,
    pub out_point: f64,
    pub name: String,
    pub version: String,
    pub(crate) layers: Vec<Layer>,
    pub(crate) precomps: HashMap<String, Vec<Layer>>,
    pub(crate) images: HashMap<String, Picture>,
    /// Compositions kept as finished frames.
    pub(crate) films: HashMap<String, Film>,
    pub(crate) fonts: Fonts,
    /// Layers and features read but not drawn (cameras, effects, missing pictures).
    pub not_drawn: Vec<String>,
}

impl Animation {
    /// Frames played (out point less in point, at most [`MAX_FRAMES`]).
    pub fn frames(&self) -> u32 {
        ((self.out_point - self.in_point).ceil().max(1.0) as u32).min(MAX_FRAMES)
    }

    /// Seconds a frame.
    pub fn frame_seconds(&self) -> f64 {
        1.0 / self.frame_rate
    }
}

fn colour01(v: &[f64]) -> [u8; 4] {
    let c = |i: usize, d: f64| {
        let x = v.get(i).copied().unwrap_or(d);
        // Some exports write 0–255.
        let x = if v.iter().take(3).any(|&y| y > 1.0) {
            x / 255.0
        } else {
            x
        };
        (x.clamp(0.0, 1.0) * 255.0).round() as u8
    };
    [c(0, 0.0), c(1, 0.0), c(2, 0.0), c(3, 1.0)]
}

/// The items of a shape group.
pub(crate) fn parse_items(v: Option<&Value>, depth: usize, rd: &Reader) -> Vec<Item> {
    let Some(Value::Array(items)) = v else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(items.len());
    for it in items {
        if it.get("hd").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let g = |k: &str| it.get(k);
        let p = |k: &str, d: &[f64]| rd.prop(it.get(k), d);
        let small = |k: &str, d: u8| g(k).and_then(Value::as_u64).unwrap_or(d.into()) as u8;
        let even_odd = g("r").and_then(Value::as_i64) == Some(2);
        // Drawn the other way round.
        let back = g("d").and_then(Value::as_i64) == Some(3);
        let gradient = || Gradient {
            radial: g("t").and_then(Value::as_i64) == Some(2),
            start: p("s", &[0.0, 0.0]),
            end: p("e", &[0.0, 0.0]),
            count: it.pointer("/g/p").and_then(Value::as_u64).unwrap_or(0) as usize,
            stops: rd.prop(it.pointer("/g/k"), &[]),
            highlight: g("h").map(|h| (rd.prop(Some(h), &[0.0]), p("a", &[0.0]))),
        };
        let line = || Style {
            width: p("w", &[1.0]),
            cap: small("lc", 2),
            join: small("lj", 2),
            miter: g("ml").and_then(Value::as_f64).unwrap_or(4.0).max(1.0),
            dashes: g("d")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .map(|d| {
                            let n = d.get("n").and_then(Value::as_str).unwrap_or("d");
                            (n.chars().next().unwrap_or('d'), rd.prop(d.get("v"), &[0.0]))
                        })
                        .collect()
                })
                .unwrap_or_default(),
        };
        out.push(match it.get("ty").and_then(Value::as_str).unwrap_or("") {
            "gr" if depth < MAX_DEPTH => {
                // The group's transform is its "tr" item.
                let tr = it.get("it").and_then(Value::as_array).and_then(|a| {
                    a.iter()
                        .find(|i| i.get("ty").and_then(Value::as_str) == Some("tr"))
                });
                Item::Group {
                    items: parse_items(g("it"), depth + 1, rd),
                    transform: tr.map(|t| Box::new(Transform::parse(Some(t), rd))),
                }
            }
            "rc" => Item::Rect {
                position: p("p", &[0.0, 0.0]),
                size: p("s", &[0.0, 0.0]),
                round: p("r", &[0.0]),
                back,
            },
            "el" => Item::Ellipse {
                position: p("p", &[0.0, 0.0]),
                size: p("s", &[0.0, 0.0]),
                back,
            },
            "sr" => Item::Star(Box::new(Star {
                star: g("sy").and_then(Value::as_i64) != Some(2),
                points: p("pt", &[5.0]),
                position: p("p", &[0.0, 0.0]),
                rotation: p("r", &[0.0]),
                inner: p("ir", &[0.0]),
                outer: p("or", &[0.0]),
                inner_round: p("is", &[0.0]),
                outer_round: p("os", &[0.0]),
                back,
            })),
            "sh" => {
                let mut path = rd.path(g("ks"));
                if g("closed").and_then(Value::as_bool) == Some(true) {
                    path.close();
                }
                Item::Path(path, back)
            }
            "fl" => Item::Fill {
                colour: p("c", &[0.0, 0.0, 0.0, 1.0]),
                opacity: p("o", &[100.0]),
                even_odd,
            },
            "gf" => Item::GradientFill {
                g: Box::new(gradient()),
                opacity: p("o", &[100.0]),
                even_odd,
            },
            "st" => Item::Stroke {
                paint: Box::new(Ink::Colour(p("c", &[0.0, 0.0, 0.0, 1.0]))),
                opacity: p("o", &[100.0]),
                line: Box::new(line()),
            },
            "gs" => Item::Stroke {
                paint: Box::new(Ink::Gradient(gradient())),
                opacity: p("o", &[100.0]),
                line: Box::new(line()),
            },
            "tm" => Item::Trim {
                start: p("s", &[0.0]),
                end: p("e", &[100.0]),
                offset: p("o", &[0.0]),
                together: small("m", 1) == 2,
            },
            "rd" => Item::Round(p("r", &[0.0])),
            "pb" => Item::Pucker(p("a", &[0.0])),
            "tw" => Item::Twist {
                angle: p("a", &[0.0]),
                centre: p("c", &[0.0, 0.0]),
            },
            "zz" => Item::ZigZag {
                ridges: p("r", &[0.0]),
                size: p("s", &[0.0]),
                smooth: p("pt", &[1.0]),
            },
            "op" => Item::Offset {
                amount: p("a", &[0.0]),
                join: small("lj", 1),
                miter: p("ml", &[4.0]),
            },
            "mm" => Item::Merge(match small("mm", 1) {
                2 => Some(How::Add),
                3 => Some(How::Subtract),
                4 => Some(How::Intersect),
                5 => Some(How::Exclude),
                _ => None,
            }),
            "rp" => {
                let tr = g("tr");
                let o = |k: &str| rd.prop(tr.and_then(|t| t.get(k)), &[100.0]);
                Item::Repeat {
                    copies: p("c", &[0.0]),
                    offset: p("o", &[0.0]),
                    transform: Box::new(Transform::parse(tr, rd)),
                    start: o("so"),
                    end: o("eo"),
                    above: small("m", 1) != 2,
                }
            }
            "tr" | "no" => continue,
            _ => {
                rd.note("shape items");
                continue;
            }
        });
    }
    out
}

/// The effects of a layer as its expressions see them.
fn controls(v: Option<&Value>) -> Vec<Control> {
    let names =
        |v: &Value| ["nm", "mn"].map(|k| v.get(k).and_then(Value::as_str).unwrap_or("").to_owned());
    v.and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|e| Control {
            names: names(e),
            values: e
                .get("ef")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|p| (names(p), Prop::parse(p.get("v"), &[0.0])))
                .collect(),
        })
        .collect()
}

fn parse_layers(v: Option<&Value>, around: &Around, notes: &RefCell<Vec<String>>) -> Vec<Layer> {
    let Some(Value::Array(layers)) = v else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(layers.len());
    for l in layers {
        let g = |k: &str| l.get(k);
        let num = |k: &str, d: f64| g(k).and_then(Value::as_f64).unwrap_or(d);
        let text = |k: &str| g(k).and_then(Value::as_str).unwrap_or("").to_owned();
        let on = |k: &str| g(k).and_then(|v| v.as_i64().or(v.as_bool().map(i64::from))) == Some(1);
        let rd = &Reader {
            around: Arc::new(Around {
                times: (num("ip", 0.0), num("op", around.duration), num("st", 0.0)),
                index: num("ind", 0.0),
                name: text("nm"),
                controls: controls(g("ef")),
                ..around.clone()
            }),
            notes,
        };
        let content = match g("ty").and_then(Value::as_i64).unwrap_or(-1) {
            0 => Content::Precomp {
                id: text("refId"),
                w: num("w", 0.0),
                h: num("h", 0.0),
                remap: g("tm").map(|t| rd.prop(Some(t), &[0.0])),
            },
            1 => Content::Solid {
                colour: g("sc")
                    .and_then(Value::as_str)
                    .and_then(hex)
                    .unwrap_or([0, 0, 0, 255]),
                w: num("sw", 0.0),
                h: num("sh", 0.0),
            },
            2 => Content::Image(text("refId")),
            3 => Content::Null,
            4 => Content::Shapes(parse_items(g("shapes"), 0, rd)),
            5 => Content::Text(Box::new(Text::read(g("t"), rd))),
            n => {
                rd.note(match n {
                    6 => "sounds",
                    13 => "cameras",
                    _ => "layers",
                });
                Content::Unsupported
            }
        };
        let masks = g("masksProperties")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|m| {
                let mut path = rd.path(m.get("pt"));
                if m.get("cl").and_then(Value::as_bool) == Some(true) {
                    path.close();
                }
                Mask {
                    mode: m
                        .get("mode")
                        .and_then(Value::as_str)
                        .and_then(|s| s.chars().next())
                        .unwrap_or('a'),
                    inverted: m.get("inv").and_then(Value::as_bool).unwrap_or(false),
                    path,
                    opacity: rd.prop(m.get("o"), &[100.0]),
                    feather: rd.prop(m.get("f"), &[0.0, 0.0]),
                    expansion: rd.prop(m.get("x"), &[0.0]),
                }
            })
            .collect();
        out.push(Layer {
            index: g("ind").and_then(Value::as_i64),
            parent: g("parent").and_then(Value::as_i64),
            content,
            transform: Transform::parse(g("ks"), rd),
            in_point: num("ip", f64::NEG_INFINITY),
            out_point: num("op", f64::INFINITY),
            start: num("st", 0.0),
            stretch: num("sr", 1.0).max(1e-3),
            hidden: g("hd").and_then(Value::as_bool) == Some(true),
            masks,
            matte: g("tt").and_then(Value::as_u64).unwrap_or(0) as u8,
            matte_by: g("tp").and_then(Value::as_i64),
            is_matte: on("td"),
            blend: blend(g("bm").and_then(Value::as_u64).unwrap_or(0)),
            effects: effect::read(g("ef"), rd),
            styles: effect::styles(g("sy"), rd),
            orient: on("ao"),
            open: on("ct"),
        });
    }
    out
}

/// Puts the values of named slots where they are asked for.
fn fill_slots(v: &mut Value, slots: &serde_json::Map<String, Value>) {
    match v {
        Value::Object(o) => {
            let slot = o
                .get("sid")
                .and_then(Value::as_str)
                .and_then(|s| slots.get(s)?.get("p"));
            if let Some(Value::Object(p)) = slot {
                *o = p.clone();
                return;
            }
            o.values_mut().for_each(|v| fill_slots(v, slots));
        }
        Value::Array(a) => a.iter_mut().for_each(|v| fill_slots(v, slots)),
        _ => {}
    }
}

fn blend(n: u64) -> Option<Blend> {
    Some(match n {
        1 => Blend::Multiply,
        2 => Blend::Screen,
        3 => Blend::Overlay,
        4 => Blend::Darken,
        5 => Blend::Lighten,
        6 => Blend::ColorDodge,
        7 => Blend::ColorBurn,
        8 => Blend::HardLight,
        9 => Blend::SoftLight,
        10 => Blend::Difference,
        11 => Blend::Exclusion,
        12 => Blend::Hue,
        13 => Blend::Saturation,
        14 => Blend::Color,
        15 => Blend::Luminosity,
        16 => Blend::Add,
        _ => return None,
    })
}

fn hex(s: &str) -> Option<[u8; 4]> {
    let h = s.strip_prefix('#')?;
    let v = |i: usize| u8::from_str_radix(h.get(i..i + 2)?, 16).ok();
    Some([v(0)?, v(2)?, v(4)?, 255])
}

fn base64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            c if c.is_ascii_whitespace() => continue,
            _ => return None,
        };
        acc = acc << 6 | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

/// Reads a Lottie JSON animation; `images` decodes embedded pictures; `files` gives a
/// package's own image files by name (`.lottie`).
pub fn open_json(
    d: &[u8],
    images: Option<&ImageDecoder>,
    files: &dyn Fn(&str) -> Option<Vec<u8>>,
) -> Result<Animation, Error> {
    if d.len() > MAX_JSON {
        return Err(Error::Unsupported(format!(
            "Lottie files over {} MB are not read",
            MAX_JSON >> 20
        )));
    }
    let mut v: Value =
        serde_json::from_slice(d).map_err(|e| Error::Malformed(format!("not valid JSON: {e}")))?;
    let num = |k: &str| v.get(k).and_then(Value::as_f64);
    let (Some(w), Some(h), Some(fr), Some(ip), Some(op)) =
        (num("w"), num("h"), num("fr"), num("ip"), num("op"))
    else {
        return Err(Error::Malformed(
            "no size, frame rate or in and out points".into(),
        ));
    };
    if !(w > 0.0 && h > 0.0 && w <= 16384.0 && h <= 16384.0) {
        return Err(Error::Malformed(format!("canvas {w}×{h}")));
    }
    if !(fr > 0.0 && fr <= 1000.0) || op <= ip {
        return Err(Error::Malformed("frame rate or in and out points".into()));
    }
    if let Some(Value::Object(slots)) = v.get("slots").cloned() {
        fill_slots(&mut v, &slots);
    }
    let around = Around {
        frame_rate: fr,
        size: (w, h),
        duration: op - ip,
        ..Around::default()
    };
    let notes = RefCell::new(Vec::new());
    let mut precomps = HashMap::new();
    let mut pics = HashMap::new();
    let mut missing = 0;
    for a in v
        .get("assets")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(id) = a.get("id").and_then(Value::as_str) else {
            continue;
        };
        // Sounds have layers of their own.
        let p = a.get("p").and_then(Value::as_str).unwrap_or("");
        let heard = [".mp3", ".wav", ".m4a", ".aac", ".ogg"];
        if p.starts_with("data:audio") || heard.iter().any(|e| p.to_ascii_lowercase().ends_with(e))
        {
            continue;
        }
        if let Some(l) = a.get("layers") {
            precomps.insert(id.to_owned(), parse_layers(Some(l), &around, &notes));
            continue;
        }
        let u = a.get("u").and_then(Value::as_str).unwrap_or("");
        let bytes = if let Some(rest) = p.strip_prefix("data:") {
            rest.split_once(',').and_then(|(_, b)| base64(b))
        } else {
            files(&format!("{u}{p}")).or_else(|| files(p))
        };
        match (bytes, images) {
            (Some(b), Some(dec)) => match specular_drawpage::Image::decode(dec, &b) {
                Some(img) => {
                    let side = |k: &str| a.get(k).and_then(Value::as_f64).filter(|v| *v > 0.0);
                    pics.insert(
                        id.to_owned(),
                        Picture {
                            image: Arc::new(img),
                            size: side("w").zip(side("h")),
                            at: (0.0, 0.0),
                        },
                    );
                }
                None => missing += 1,
            },
            _ => missing += 1,
        }
    }
    let layers = parse_layers(v.get("layers"), &around, &notes);
    let fonts = Fonts::read(
        &v,
        &Reader {
            around: Arc::new(around),
            notes: &notes,
        },
    );
    let mut notes = notes.into_inner();
    if missing > 0 {
        notes.push(format!("{missing} pictures"));
    }
    if v.get("layers").and_then(Value::as_array).is_none() {
        return Err(Error::Malformed("no layers".into()));
    }
    Ok(Animation {
        width: w,
        height: h,
        frame_rate: fr,
        in_point: ip,
        out_point: op,
        name: v.get("nm").and_then(Value::as_str).unwrap_or("").to_owned(),
        version: v.get("v").and_then(Value::as_str).unwrap_or("").to_owned(),
        layers,
        precomps,
        images: pics,
        films: HashMap::new(),
        fonts,
        not_drawn: notes,
    })
}

/// Reads a `.lottie` package's first (or manifest-named) animation.
pub fn open_dotlottie(d: &[u8], images: Option<&ImageDecoder>) -> Result<Animation, Error> {
    use specular_ora::zip::Zip;
    let z = Zip::parse(d).map_err(|e| Error::Malformed(format!("ZIP: {e}")))?;
    let read = |name: &str| -> Option<Vec<u8>> {
        let e = z.find(name)?;
        z.read(d, e, MAX_JSON as u64).ok().map(|c| c.into_owned())
    };
    let manifest: Option<Value> =
        read("manifest.json").and_then(|m| serde_json::from_slice(&m).ok());
    // The one it starts with, else the first.
    let first = manifest.as_ref().and_then(|m| {
        [
            "/initial/animation",
            "/activeAnimationId",
            "/animations/0/id",
        ]
        .iter()
        .find_map(|p| m.pointer(p)?.as_str())
    });
    let all = || z.entries.iter().filter(|e| is_animation(&e.name));
    let name = first
        .and_then(|id| {
            ["animations", "a"]
                .iter()
                .map(|d| format!("{d}/{id}.json"))
                .find(|n| z.find(n).is_some())
        })
        .or_else(|| all().next().map(|e| e.name.clone()))
        .ok_or_else(|| Error::Malformed("a .lottie without animations".into()))?;
    let json = read(&name).ok_or_else(|| Error::Malformed("animation unreadable".into()))?;
    let files = |p: &str| {
        let p = p.trim_start_matches('/');
        let own = p.rsplit('/').next().unwrap_or(p);
        ["images", "i"]
            .iter()
            .find_map(|d| read(&format!("{d}/{own}")))
            .or_else(|| read(p))
    };
    let mut anim = open_json(&json, images, &files)?;
    let more = all().count().saturating_sub(1);
    if more > 0 {
        anim.not_drawn.push(format!("{more} more animations"));
    }
    Ok(anim)
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) const SQUARE: &str = r#"{"v":"5.7.4","fr":30,"ip":0,"op":30,"w":100,"h":100,"nm":"sq","ddd":0,"assets":[],
      "layers":[{"ddd":0,"ind":1,"ty":4,"nm":"box","sr":1,"ks":{
        "o":{"a":0,"k":100},"r":{"a":1,"k":[{"t":0,"s":[0],"o":{"x":[0],"y":[0]},"i":{"x":[1],"y":[1]}},{"t":30,"s":[90]}]},
        "p":{"a":0,"k":[50,50,0]},"a":{"a":0,"k":[0,0,0]},"s":{"a":0,"k":[100,100,100]}},
        "ao":0,"shapes":[{"ty":"gr","it":[
          {"ty":"rc","d":1,"s":{"a":0,"k":[40,40]},"p":{"a":0,"k":[0,0]},"r":{"a":0,"k":0}},
          {"ty":"fl","c":{"a":0,"k":[1,0,0,1]},"o":{"a":0,"k":100},"r":1},
          {"ty":"tr","p":{"a":0,"k":[0,0]},"a":{"a":0,"k":[0,0]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}}]}],
        "ip":0,"op":30,"st":0,"bm":0}]}"#;

    #[test]
    fn reads_a_square() {
        assert!(is_lottie_json(SQUARE.as_bytes()));
        let a = open_json(SQUARE.as_bytes(), None, &|_| None).unwrap();
        assert_eq!(a.frames(), 30);
        assert_eq!((a.width, a.height), (100.0, 100.0));
        let p = frame_page(&a, 0.0);
        assert!(!p.ops.is_empty());
        assert!(!is_lottie_json(b"{\"a\": 1}"));
    }
}
