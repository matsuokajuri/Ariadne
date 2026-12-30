//! Flash 工程（`.fla`、`.xfl`）：把库和时间轴编成 SWF，交给放 Flash 动画的那一页。
//!
//! CS5 起的 `.fla` 是一个 ZIP，里面是 `DOMDocument.xml`、`LIBRARY/*.xml` 和 `bin/*.dat`；
//! `.xfl` 是同样的东西摊在文件夹里。脚本不编译，只认控制播放的几句（见 [`script`]）。

mod figure;
mod script;
mod sound;
mod stage;
mod swf;
mod tween;
mod words;

use std::path::{Component, Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use ariadne_lang::{t, tf};
use specular_core::Source;
use specular_decode::{Format, Result, Session};
use specular_drawpage::kurbo::{self, Shape as _};

use crate::office::xml::{El, Package, parse};
use crate::remarks;
use figure::{Figure, Ring, matrix};
use sound::{Cue, Sync};
use swf::{Matrix, Tint};
use words::Words;

/// 一个零件最大多少。
const BIG: u64 = 512 << 20;

/// 工程放在哪里。
enum Home {
    Zip(Box<Package>),
    Folder(PathBuf),
}

impl Home {
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        match self {
            Home::Zip(p) => p.read(path),
            Home::Folder(d) => {
                let part = Path::new(path);
                let plain = |c: Component| matches!(c, Component::Normal(_));
                if !part.components().all(plain) || path.contains(':') {
                    return None;
                }
                let file = d.join(part);
                let size = std::fs::metadata(&file).ok()?.len();
                (size <= BIG).then(|| std::fs::read(file).ok())?
            }
        }
    }

    fn xml(&self, path: &str) -> Option<El> {
        let b = self.read(path)?;
        parse(&crate::mail::plain_text(&b))
    }
}

/// 没能照原样显示的，各有几处。
#[derive(Debug, Default, PartialEq)]
struct Lost {
    scripts: usize,
    videos: usize,
    components: usize,
    morphs: usize,
    pictures: usize,
    sounds: usize,
    poses: usize,
    flows: usize,
    items: usize,
}

pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let b = source.bytes();
    let home = if b.starts_with(b"PROXY-CS5") {
        Home::Folder(source.path().parent()?.to_owned())
    } else if b.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
        return Some(Err(crate::told(t!(
            "此工程由 Flash CS4 或更早版本保存，暂不支持"
        ))));
    } else if b.starts_with(b"PK") {
        Home::Zip(Box::new(Package::open(b.to_vec())?))
    } else {
        return None;
    };
    let Some(doc) = home.xml("DOMDocument.xml") else {
        return Some(Err(match home {
            Home::Zip(_) => return None,
            Home::Folder(_) => {
                crate::told(tf!("工程文件夹中缺少 {name}", name = "DOMDocument.xml"))
            }
        }));
    };
    let (made, lost) = stage::build(&home, &doc);
    let made = Arc::new(Source::from_vec(source.path(), made));
    let mut told = Vec::new();
    let mut say = |n: usize, f: fn(usize) -> String| {
        if n > 0 {
            told.push(f(n));
        }
    };
    say(lost.scripts, |n| tf!("{n} 段脚本未运行", n = n));
    say(lost.videos, |n| tf!("{n} 段视频未显示", n = n));
    say(lost.components, |n| tf!("{n} 个组件未显示", n = n));
    say(lost.morphs, |n| tf!("{n} 段形状渐变未显示中间过程", n = n));
    say(lost.poses, |n| tf!("{n} 段骨骼动画未显示中间过程", n = n));
    say(lost.pictures, |n| tf!("{n} 张图片无法读取", n = n));
    say(lost.sounds, |n| tf!("{n} 段声音无法读取", n = n));
    say(lost.flows, |n| {
        tf!("{n} 段文字的排版可能与原文件不同", n = n)
    });
    say(lost.items, |n| tf!("{n} 个对象未显示", n = n));
    remarks::put(&made, told);
    Some(crate::registry().open_as(made, Format::Swf))
}

// ----- 文档的样子 -----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Clip,
    Button,
    Graphic,
}

impl Kind {
    fn of(s: Option<&str>) -> Kind {
        match s {
            Some("graphic") => Kind::Graphic,
            Some("button") => Kind::Button,
            _ => Kind::Clip,
        }
    }
}

#[derive(Debug)]
enum Thing {
    Shape(Rc<Figure>),
    Words(Rc<Words>),
    Group(Vec<Element>),
    Picture(String),
    Symbol {
        name: String,
        kind: Kind,
        /// 只放一遍、停在一帧、转着放。
        play: Play,
        first: usize,
        last: Option<usize>,
        script: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Play {
    Loop,
    Once,
    Still,
}

#[derive(Debug)]
struct Element {
    thing: Thing,
    name: String,
    matrix: Matrix,
    /// 变形时绕着转的点，自己的坐标。
    center: (f64, f64),
    tint: Tint,
    blend: u8,
    filters: Rc<Vec<Filter>>,
}

/// 滤镜：编号、能一点点变的数、不能的数。
#[derive(Clone, Debug, PartialEq)]
struct Filter {
    id: u8,
    vary: Vec<f64>,
    keep: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Move {
    None,
    Motion,
    Shape,
    Object,
}

#[derive(Debug)]
struct Frame {
    index: usize,
    long: usize,
    label: String,
    script: String,
    cue: Option<Cue>,
    how: Move,
    ease: Vec<(String, tween::Ease)>,
    /// 正的顺时针，负的逆时针，转几圈；`None` 是走近路。
    turns: Option<i32>,
    along: bool,
    rings: Vec<Ring>,
    core: Option<Rc<tween::Core>>,
    elements: Vec<Element>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    Plain,
    Guide,
    Mask,
    Folder,
}

#[derive(Debug)]
struct Layer {
    role: Role,
    parent: Option<usize>,
    frames: Vec<Frame>,
}

#[derive(Debug, Default)]
struct Timeline {
    layers: Vec<Layer>,
    long: usize,
}

fn center(e: &El) -> (f64, f64) {
    let p = e.down("transformationPoint/Point");
    let of = |k: &str| p.and_then(|p| p.num(k)).unwrap_or(0.0);
    (of("x"), of("y"))
}

fn tint(e: &El) -> Tint {
    let Some(c) = e.down("color/Color") else {
        return Tint::NONE;
    };
    let mut t = Tint::NONE;
    if let Some(b) = c.num("brightness") {
        let b = b.clamp(-1.0, 1.0);
        for i in 0..3 {
            t.mul[i] = 1.0 - b.abs();
            t.add[i] = b.max(0.0) * 255.0;
        }
    }
    if let Some(k) = c.num("tintMultiplier") {
        let k = k.clamp(0.0, 1.0);
        let to = figure::color(c.at("tintColor"), None);
        for (i, c) in to.iter().take(3).enumerate() {
            t.mul[i] = 1.0 - k;
            t.add[i] = f64::from(*c) * k;
        }
    }
    for (i, k) in ["red", "green", "blue", "alpha"].iter().enumerate() {
        if let Some(v) = c.num(&format!("{k}Multiplier")) {
            t.mul[i] = v;
        }
        if let Some(v) = c.num(&format!("{k}Offset")) {
            t.add[i] = v;
        }
    }
    t
}

fn blend(e: &El) -> u8 {
    const MODES: [&str; 14] = [
        "layer",
        "multiply",
        "screen",
        "lighten",
        "darken",
        "difference",
        "add",
        "subtract",
        "invert",
        "alpha",
        "erase",
        "overlay",
        "hardlight",
        "",
    ];
    let m = e.at("blendMode").unwrap_or("normal");
    let at = MODES.iter().position(|x| !x.is_empty() && *x == m);
    at.map_or(0, |i| i as u8 + 2)
}

fn filters(e: &El) -> Vec<Filter> {
    let Some(all) = e.kid("filters") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for f in &all.kids {
        if f.flag("isEnabled") == Some(false) {
            continue;
        }
        let n = |k: &str, or: f64| f.num(k).unwrap_or(or);
        let on = |k: &str| f.flag(k) == Some(true);
        let ink = |k: &str, a: &str, or: &str| {
            figure::color(Some(f.at(k).unwrap_or(or)), f.num(a)).map(f64::from)
        };
        let blur = [n("blurX", 4.0), n("blurY", 4.0)];
        let turn = [n("angle", 45.0).to_radians(), n("distance", 5.0)];
        let strength = n("strength", 1.0);
        let passes = n("quality", 1.0).clamp(1.0, 15.0) as u8;
        // 朝里、挖空、连同原来的画在一起；最低几位是做几遍。
        let flags = |inner: bool| u8::from(inner) << 7 | u8::from(on("knockout")) << 6 | 1 << 5;
        let kind = f.at("type").unwrap_or("inner");
        // 斜角和渐变的：朝里、挖空、连同、画在上面，再是四位的遍数。
        let edge = u8::from(kind == "inner") << 7
            | u8::from(on("knockout")) << 6
            | 1 << 5
            | u8::from(kind == "full") << 4
            | passes;
        out.push(if f.is("DropShadowFilter") {
            let hide = u8::from(!on("hideObject")) << 5;
            Filter {
                id: 0,
                vary: [
                    &ink("color", "alpha", "#000000")[..],
                    &blur,
                    &turn,
                    &[strength],
                ]
                .concat(),
                keep: vec![flags(on("inner")) & 0xC0 | hide | passes],
            }
        } else if f.is("BlurFilter") {
            Filter {
                id: 1,
                vary: blur.to_vec(),
                keep: vec![passes << 3],
            }
        } else if f.is("GlowFilter") {
            Filter {
                id: 2,
                vary: [&ink("color", "alpha", "#FF0000")[..], &blur, &[strength]].concat(),
                keep: vec![flags(on("inner")) | passes],
            }
        } else if f.is("BevelFilter") {
            Filter {
                id: 3,
                vary: [
                    &ink("highlightColor", "highlightAlpha", "#FFFFFF")[..],
                    &ink("shadowColor", "shadowAlpha", "#000000"),
                    &blur,
                    &turn,
                    &[strength],
                ]
                .concat(),
                keep: vec![edge],
            }
        } else if f.is("GradientGlowFilter") || f.is("GradientBevelFilter") {
            let entries: Vec<&El> = f.all("GradientEntry").take(15).collect();
            let mut keep = vec![edge];
            let mut vary = Vec::new();
            for g in &entries {
                let c = figure::color(g.at("color"), g.num("alpha"));
                vary.extend(c.map(f64::from));
                let at = g.num("ratio").unwrap_or(0.0) * 255.0;
                keep.push(at.round().clamp(0.0, 255.0) as u8);
            }
            vary.extend(blur);
            vary.extend(turn);
            vary.push(strength);
            if entries.is_empty() {
                continue;
            }
            Filter {
                id: if f.is("GradientGlowFilter") { 4 } else { 7 },
                vary,
                keep,
            }
        } else if f.is("AdjustColorFilter") {
            let v = ["brightness", "contrast", "saturation", "hue"].map(|k| n(k, 0.0));
            Filter {
                id: 6,
                vary: v.to_vec(),
                keep: Vec::new(),
            }
        } else {
            continue;
        });
    }
    out
}

impl Element {
    fn plain(thing: Thing, matrix: Matrix) -> Element {
        Element {
            thing,
            name: String::new(),
            matrix,
            center: (0.0, 0.0),
            tint: Tint::NONE,
            blend: 0,
            filters: Rc::default(),
        }
    }

    fn read(e: &El, lost: &mut Lost) -> Option<Element> {
        let own = matrix(e.kid("matrix"));
        let thing = if e.is("DOMShape") {
            let f = Figure::read(e);
            if f.is_empty() {
                return None;
            }
            Thing::Shape(Rc::new(f))
        } else if e.is("DOMGroup") {
            Thing::Group(elements(e.kid("members"), lost))
        } else if e.is("DOMSymbolInstance") {
            Thing::Symbol {
                name: e.at("libraryItemName")?.to_owned(),
                kind: Kind::of(e.at("symbolType")),
                play: match e.at("loop") {
                    Some("play once") => Play::Once,
                    Some("single frame") => Play::Still,
                    _ => Play::Loop,
                },
                first: e.num("firstFrame").unwrap_or(0.0).max(0.0) as usize,
                last: e.num("lastFrame").map(|v| v.max(0.0) as usize),
                script: code(e),
            }
        } else if e.is("DOMBitmapInstance") {
            Thing::Picture(e.at("libraryItemName")?.to_owned())
        } else if ["DOMStaticText", "DOMDynamicText", "DOMInputText"]
            .iter()
            .any(|k| e.is(k))
        {
            Thing::Words(Rc::new(Words::read(e)))
        } else if e.is("DOMTLFText") {
            lost.flows += 1;
            Thing::Words(Rc::new(Words::flow(e)))
        } else if e.is("DOMRectangleObject") {
            Thing::Shape(Rc::new(rectangle(e)))
        } else if e.is("DOMOvalObject") {
            Thing::Shape(Rc::new(oval(e)))
        } else {
            if e.is("DOMVideoInstance") {
                lost.videos += 1;
            } else if e.is("DOMCompiledClipInstance") || e.is("DOMComponentInstance") {
                lost.components += 1;
            } else {
                lost.items += 1;
            }
            return None;
        };
        if e.flag("isVisible") == Some(false) {
            return None;
        }
        Some(Element {
            name: e.at("name").unwrap_or("").to_owned(),
            center: center(e),
            tint: tint(e),
            blend: blend(e),
            filters: Rc::new(filters(e)),
            ..Element::plain(thing, own)
        })
    }
}

/// 帧上、按钮上的脚本。
fn code(e: &El) -> String {
    e.down("Actionscript/script")
        .map(|e| e.words())
        .unwrap_or_default()
}

fn elements(e: Option<&El>, lost: &mut Lost) -> Vec<Element> {
    (e.iter())
        .flat_map(|e| &e.kids)
        .filter_map(|k| Element::read(k, lost))
        .collect()
}

fn rectangle(e: &El) -> Figure {
    let n = |k: &str| e.num(k).unwrap_or(0.0);
    let r = kurbo::Rect::from_origin_size((n("x"), n("y")), (n("objectWidth"), n("objectHeight")));
    let round = kurbo::RoundedRectRadii::new(
        n("topLeftRadius").max(0.0),
        n("topRightRadius").max(0.0),
        n("bottomRightRadius").max(0.0),
        n("bottomLeftRadius").max(0.0),
    );
    let path = if round == kurbo::RoundedRectRadii::from_single_radius(0.0) {
        r.to_path(0.05)
    } else {
        r.to_rounded_rect(round).to_path(0.05)
    };
    Figure::made(e, &path, true)
}

/// 椭圆，也可以是缺一块的、中间空的。
fn oval(e: &El) -> Figure {
    let n = |k: &str, or: f64| e.num(k).unwrap_or(or);
    let (w, h) = (n("objectWidth", 0.0) / 2.0, n("objectHeight", 0.0) / 2.0);
    let c = (n("x", 0.0) + w, n("y", 0.0) + h);
    let (from, to) = (n("startAngle", 0.0), n("endAngle", 0.0));
    let hole = (n("innerRadius", 0.0) / 100.0).clamp(0.0, 0.99);
    let closed = e.flag("closePath") != Some(false);
    let mut path = kurbo::BezPath::new();
    let whole = (to - from).rem_euclid(360.0) < 1e-6;
    let sweep = if whole {
        360.0
    } else {
        (to - from).rem_euclid(360.0)
    };
    let arc = |k: f64, from: f64, sweep: f64| {
        kurbo::Arc::new(
            c,
            (w * k, h * k),
            from.to_radians(),
            sweep.to_radians(),
            0.0,
        )
    };
    let outer = arc(1.0, from, sweep);
    let ends = |a: &kurbo::Arc| a.path_elements(0.05).collect::<Vec<_>>();
    path.extend(ends(&outer));
    if whole {
        path.close_path();
        if hole > 0.0 {
            path.extend(ends(&arc(hole, from, -360.0)));
            path.close_path();
        }
    } else if closed {
        if hole > 0.0 {
            // 沿着里面那一圈回来。
            for (i, e) in ends(&arc(hole, from + sweep, -sweep))
                .into_iter()
                .enumerate()
            {
                match e {
                    kurbo::PathEl::MoveTo(p) if i == 0 => path.line_to(p),
                    e => path.push(e),
                }
            }
        } else {
            path.line_to(c);
        }
        path.close_path();
    }
    Figure::made(e, &path, closed || whole)
}

fn cue(f: &El) -> Option<Cue> {
    let sync = match f.at("soundSync") {
        Some("start") => Sync::Start,
        Some("stop") => Sync::Stop,
        Some("stream") => Sync::Stream,
        _ => Sync::Event,
    };
    let n = |k: &str| f.num(k).map(|v| v.clamp(0.0, 4e9) as u32);
    let mut points = Vec::new();
    if let Some(e) = f.kid("SoundEnvelope") {
        e.find_all("SoundEnvelopePoint", &mut points);
    }
    Some(Cue {
        name: f.at("soundName").filter(|n| !n.is_empty())?.to_owned(),
        sync,
        from: n("inPoint44").filter(|v| *v > 0),
        to: n("outPoint44").filter(|v| *v > 0),
        times: if f.at("soundLoopMode") == Some("loop") {
            u16::MAX
        } else {
            f.num("soundLoop").unwrap_or(1.0).clamp(1.0, 65535.0) as u16
        },
        loud: (points.iter())
            .map(|p| {
                let of = |k: &str, top: f64| p.num(k).unwrap_or(0.0).clamp(0.0, top);
                (
                    of("mark44", 4e9) as u32,
                    of("level0", 32768.0) as u16,
                    of("level1", 32768.0) as u16,
                )
            })
            .collect(),
    })
}

impl Frame {
    fn read(f: &El, lost: &mut Lost) -> Frame {
        let n = |k: &str, or: f64| f.num(k).unwrap_or(or);
        let mut how = match f.at("tweenType") {
            Some("motion") => Move::Motion,
            Some("shape") => Move::Shape,
            Some("motion object") => Move::Object,
            _ => Move::None,
        };
        if f.at("tweenType") == Some("IK pose") {
            lost.poses += 1;
        }
        let core = f.kid("motionObjectXML").and_then(tween::Core::read);
        if how == Move::Object && core.is_none() {
            how = Move::None;
        }
        let times = n("motionTweenRotateTimes", 0.0).clamp(0.0, 1000.0) as i32;
        Frame {
            index: n("index", 0.0).clamp(0.0, 1e6) as usize,
            long: n("duration", 1.0).clamp(1.0, 1e6) as usize,
            label: if matches!(f.at("labelType"), Some("comment")) {
                String::new()
            } else {
                f.at("name").unwrap_or("").to_owned()
            },
            script: code(f),
            cue: cue(f),
            how,
            ease: tween::Ease::read(f),
            turns: match f.at("motionTweenRotate") {
                Some("clockwise") => Some(times),
                Some("counter-clockwise") => Some(-times - i32::from(times == 0)),
                _ => None,
            },
            along: f.flag("motionTweenOrientToPath") == Some(true),
            rings: f.kid("MorphShape").map(figure::rings).unwrap_or_default(),
            core: core.map(Rc::new),
            elements: elements(f.kid("elements"), lost),
        }
    }
}

impl Timeline {
    fn read(t: &El, lost: &mut Lost) -> Timeline {
        let mut out = Timeline::default();
        for l in t.kid("layers").iter().flat_map(|l| l.all("DOMLayer")) {
            let role = match l.at("layerType") {
                Some("guide") => Role::Guide,
                Some("mask") => Role::Mask,
                Some("folder") => Role::Folder,
                _ => Role::Plain,
            };
            let mut frames: Vec<Frame> = (l.kid("frames").iter())
                .flat_map(|f| f.all("DOMFrame"))
                .map(|f| Frame::read(f, lost))
                .collect();
            frames.sort_by_key(|f| f.index);
            if role != Role::Guide
                && let Some(f) = frames.last()
            {
                out.long = out.long.max(f.index + f.long);
            }
            out.layers.push(Layer {
                role,
                parent: l.num("parentLayerIndex").map(|v| v.max(0.0) as usize),
                frames,
            });
        }
        // SWF 数得到的帧数有限。
        out.long = out.long.min(16_000);
        out
    }

    /// 往上找，是不是在遮罩里；是的话是哪一层。
    fn mask_of(&self, mut at: usize) -> Option<usize> {
        for _ in 0..32 {
            at = self.layers.get(at)?.parent?;
            if self.layers.get(at)?.role == Role::Mask {
                return Some(at);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests;
