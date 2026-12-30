//! 把时间轴一帧帧摆出来，写成 SWF 的放、挪、撤。
//!
//! 图形元件跟着上一层走，拆开直接摆；影片剪辑和按钮各是一个角色，自己放自己的。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

use super::figure::{self, Figure, color};
use super::sound::{self, Sound, Sync};
use super::swf::{Bits, Matrix, PLAIN, Tint, after, back, movie, packed, tag, text, twips};
use super::tween::{self, Rail};
use super::{Element, Filter, Frame, Home, Kind, Lost, Move, Play, Role, Thing, Timeline};
use super::{script, words::Words};
use crate::office::xml::El;

/// 摆在台上的一样东西。
#[derive(Clone, Debug, PartialEq)]
struct Put {
    id: u16,
    matrix: Matrix,
    tint: Tint,
    ratio: Option<u16>,
    name: String,
    blend: u8,
    filters: Rc<Vec<Filter>>,
    /// 遮住到哪一层为止。
    clip: Option<u32>,
}

/// 从外面带进来的：在哪里、什么颜色。
#[derive(Clone, Copy)]
struct World {
    matrix: Matrix,
    tint: Tint,
}

struct Symbol {
    line: Rc<Timeline>,
}

/// 编号只有两个字节；层数播放器只认这么多。
const MOST_DEEP: u32 = 60_000;
const DEEPEST: usize = 40;

struct Stage<'a> {
    home: &'a Home,
    rate: f64,
    tags: Vec<u8>,
    next: u16,
    lost: Lost,
    /// 元件名 → 零件的路径。
    files: HashMap<String, String>,
    named: bool,
    symbols: HashMap<String, Option<Rc<Symbol>>>,
    clips: HashMap<String, Option<u16>>,
    buttons: HashMap<(String, String), Option<u16>>,
    busy: HashSet<String>,
    figures: HashMap<*const Figure, Option<u16>>,
    texts: HashMap<*const Words, Option<u16>>,
    morphs: HashMap<*const Frame, Option<u16>>,
    masks: HashMap<(*const Frame, bool), Option<u16>>,
    media: HashMap<String, El>,
    pictures: HashMap<String, Option<(u16, f64, f64)>>,
    pictured: HashMap<String, Option<u16>>,
    sounds: HashMap<String, Option<Rc<Sound>>>,
    played: HashMap<String, Option<u16>>,
    spans: HashMap<*const Timeline, u32>,
    scripts: HashSet<*const Frame>,
}

pub fn build(home: &Home, doc: &El) -> (Vec<u8>, Lost) {
    let n = |k: &str, or: f64| doc.num(k).filter(|v| *v > 0.0).unwrap_or(or);
    let rate = n("frameRate", 24.0).clamp(0.01, 120.0);
    let size = (
        n("width", 550.0).min(8192.0),
        n("height", 400.0).min(8192.0),
    );
    let ground = color(Some(doc.at("backgroundColor").unwrap_or("#FFFFFF")), None);
    let mut s = Stage {
        home,
        rate,
        tags: Vec::new(),
        next: 1,
        lost: Lost::default(),
        files: HashMap::new(),
        named: false,
        symbols: HashMap::new(),
        clips: HashMap::new(),
        buttons: HashMap::new(),
        busy: HashSet::new(),
        figures: HashMap::new(),
        texts: HashMap::new(),
        morphs: HashMap::new(),
        masks: HashMap::new(),
        media: HashMap::new(),
        pictures: HashMap::new(),
        pictured: HashMap::new(),
        sounds: HashMap::new(),
        played: HashMap::new(),
        spans: HashMap::new(),
        scripts: HashSet::new(),
    };
    for i in doc.kid("symbols").iter().flat_map(|s| s.all("Include")) {
        if let Some(h) = i.at("href") {
            let name = h.strip_suffix(".xml").unwrap_or(h);
            s.files.insert(name.to_owned(), h.to_owned());
        }
    }
    for m in doc.kid("media").iter().flat_map(|m| &m.kids) {
        if let Some(n) = m.at("name") {
            s.media.insert(n.to_owned(), m.clone());
        }
    }
    let scenes: Vec<Rc<Timeline>> = (doc.kid("timelines").iter())
        .flat_map(|t| t.all("DOMTimeline"))
        .map(|t| Rc::new(Timeline::read(t, &mut s.lost)))
        .collect();
    let mut head = Vec::new();
    tag(&mut head, 69, &[0; 4]);
    tag(&mut head, 9, &ground[..3]);
    let (line, frames) = s.play(&scenes, true);
    head.append(&mut s.tags);
    head.extend_from_slice(&line);
    (movie(size, rate, frames, &head), s.lost)
}

impl Stage<'_> {
    fn id(&mut self) -> Option<u16> {
        let id = self.next;
        self.next = id.checked_add(1)?;
        Some(id)
    }

    fn symbol(&mut self, name: &str) -> Option<Rc<Symbol>> {
        if let Some(s) = self.symbols.get(name) {
            return s.clone();
        }
        let file = match self.files.get(name) {
            Some(f) => Some(f.clone()),
            None => {
                self.names();
                self.files.get(name).cloned()
            }
        };
        let made = file
            .and_then(|f| self.home.xml(&format!("LIBRARY/{f}")))
            .and_then(|e| {
                let t = e.down("timeline/DOMTimeline")?;
                Some(Rc::new(Symbol {
                    line: Rc::new(Timeline::read(t, &mut self.lost)),
                }))
            });
        if made.is_none() {
            self.lost.items += 1;
        }
        self.symbols.insert(name.to_owned(), made.clone());
        made
    }

    /// 文件名和元件名对不上的（有特别的字），打开每一个看自己写的名字。
    fn names(&mut self) {
        if std::mem::replace(&mut self.named, true) {
            return;
        }
        let all: Vec<String> = self.files.values().cloned().collect();
        for f in all {
            if let Some(e) = self.home.xml(&format!("LIBRARY/{f}"))
                && let Some(n) = e.at("name")
            {
                self.files.entry(n.to_owned()).or_insert(f);
            }
        }
    }

    // ----- 摆 -----

    /// 一条时间轴要占多少层。
    fn span(&mut self, t: &Rc<Timeline>, deep: usize) -> u32 {
        if deep > DEEPEST {
            return 0;
        }
        if let Some(n) = self.spans.get(&Rc::as_ptr(t)) {
            return *n;
        }
        // 自己套着自己的，先当没有。
        self.spans.insert(Rc::as_ptr(t), 0);
        let mut all = 0u32;
        for l in &t.layers {
            all = all.saturating_add(self.wide(l, deep));
        }
        self.spans.insert(Rc::as_ptr(t), all);
        all
    }

    fn wide(&mut self, l: &super::Layer, deep: usize) -> u32 {
        if matches!(l.role, Role::Guide | Role::Folder) {
            return 0;
        }
        let one = |s: &mut Self, f: &Frame| {
            (f.elements.iter()).fold(0u32, |n, e| n.saturating_add(s.room(e, deep)))
        };
        let most = l.frames.iter().map(|f| one(self, f)).max().unwrap_or(0);
        most.max(1)
    }

    fn room(&mut self, e: &Element, deep: usize) -> u32 {
        match &e.thing {
            Thing::Group(all) => {
                (all.iter()).fold(0, |n: u32, e| n.saturating_add(self.room(e, deep + 1)))
            }
            Thing::Symbol {
                name,
                kind: Kind::Graphic,
                ..
            } => match self.symbol(name) {
                Some(s) => self.span(&s.line, deep + 1).max(1),
                None => 1,
            },
            _ => 1,
        }
    }

    /// 第 `at` 帧有些什么，按层放进 `out`。
    fn show(
        &mut self,
        t: &Rc<Timeline>,
        at: usize,
        w: World,
        base: u32,
        out: &mut BTreeMap<u32, Put>,
        deep: usize,
    ) {
        if deep > DEEPEST {
            return;
        }
        // 从下往上：写在前面的层在上面；遮罩排在它管的几层下面。
        let mut order: Vec<usize> = Vec::new();
        let mut under: HashMap<usize, Vec<usize>> = HashMap::new();
        for i in (0..t.layers.len()).rev() {
            match (t.layers[i].role, t.mask_of(i)) {
                (Role::Guide | Role::Folder, _) => {}
                (Role::Mask, _) => {
                    order.push(i);
                    order.extend(under.remove(&i).unwrap_or_default());
                }
                (_, Some(m)) if m < i => under.entry(m).or_default().push(i),
                _ => order.push(i),
            }
        }
        let mut now = base;
        for i in order {
            let l = &t.layers[i];
            let wide = self.wide(l, deep);
            let from = now;
            now = now.saturating_add(wide);
            if l.role != Role::Mask {
                self.layer(t, i, at, w, from, out, deep);
                continue;
            }
            let mut held = BTreeMap::new();
            self.layer(t, i, at, w, from, &mut held, deep);
            let far: u32 = (0..t.layers.len())
                .filter(|j| t.mask_of(*j) == Some(i))
                .map(|j| self.wide(&t.layers[j], deep))
                .fold(0, u32::saturating_add);
            if far == 0 {
                continue;
            }
            let end = now.saturating_add(far) - 1;
            let one = match held.len() {
                0 => continue,
                1 => held.into_values().next(),
                _ => self.wrapped(l, at, &held),
            };
            if let Some(p) = one {
                let clip = Some(end);
                out.insert(from, Put { clip, ..p });
            }
        }
    }

    /// 遮罩里有好几样：包成一个，才能一起遮。
    fn wrapped(&mut self, l: &super::Layer, at: usize, held: &BTreeMap<u32, Put>) -> Option<Put> {
        let f = frame_at(l, at)?.0;
        let still = f.how == Move::None
            && f.elements.iter().all(|e| {
                !matches!(
                    e.thing,
                    Thing::Symbol {
                        kind: Kind::Graphic,
                        ..
                    }
                )
            });
        let key = (std::ptr::from_ref(f), still);
        let id = match self.masks.get(&key).filter(|_| still) {
            Some(id) => *id,
            None => {
                let mut b = Vec::new();
                for (d, p) in held {
                    place(&mut b, *d, p, None);
                }
                tag(&mut b, 1, &[]);
                let id = self.sprite(1, &b);
                self.masks.insert(key, id);
                id
            }
        }?;
        Some(Put {
            id,
            matrix: PLAIN,
            tint: Tint::NONE,
            ratio: None,
            name: String::new(),
            blend: 0,
            filters: Rc::default(),
            clip: None,
        })
    }

    fn sprite(&mut self, frames: usize, tags: &[u8]) -> Option<u16> {
        let id = self.id()?;
        let mut b = id.to_le_bytes().to_vec();
        b.extend_from_slice(&(frames.clamp(1, 65535) as u16).to_le_bytes());
        b.extend_from_slice(tags);
        b.extend_from_slice(&[0, 0]);
        tag(&mut self.tags, 39, &b);
        Some(id)
    }

    #[expect(clippy::too_many_arguments, reason = "一层里要用的都在这里")]
    fn layer(
        &mut self,
        t: &Rc<Timeline>,
        which: usize,
        at: usize,
        w: World,
        base: u32,
        out: &mut BTreeMap<u32, Put>,
        deep: usize,
    ) {
        let l = &t.layers[which];
        let Some((f, next)) = frame_at(l, at) else {
            return;
        };
        let gone = at - f.index;
        let u = gone as f64 / f.long as f64;
        if f.how == Move::Shape
            && let Some(b) = next.filter(|_| gone > 0)
            && let Some(id) = self.morph(f, b)
        {
            let go = tween::eased(&f.ease, "all", u).clamp(0.0, 1.0);
            let p = Put {
                id,
                matrix: w.matrix,
                tint: w.tint,
                ratio: Some((go * 65535.0) as u16),
                name: String::new(),
                blend: 0,
                filters: Rc::default(),
                clip: None,
            };
            out.insert(base, p);
            return;
        }
        let rail = (f.how == Move::Motion)
            .then(|| rail_of(t, which, at))
            .flatten();
        let mut depth = base;
        for (i, e) in f.elements.iter().enumerate() {
            let wide = self.room(e, deep);
            let mut m = e.matrix;
            let mut tint = e.tint;
            let mut filters = Rc::clone(&e.filters);
            if gone > 0 && f.how == Move::Motion {
                let to = next.and_then(|n| n.elements.get(i)).filter(|b| alike(e, b));
                if let Some(b) = to {
                    let rail = rail.as_ref().map(|line| Rail {
                        line,
                        along: f.along,
                    });
                    m = tween::between(
                        (e.matrix, e.center),
                        (b.matrix, b.center),
                        u,
                        &f.ease,
                        f.turns,
                        rail.as_ref(),
                    );
                    let go = tween::eased(&f.ease, "color", u);
                    tint = e.tint.toward(&b.tint, go);
                    let go = tween::eased(&f.ease, "filters", u);
                    filters = mixed(&e.filters, &b.filters, go);
                }
            }
            if let (Move::Object, Some(core)) = (f.how, &f.core) {
                let (n, c) = core.at(gone, self.rate, (e.matrix, e.center));
                m = n;
                if c != Tint::NONE {
                    tint = c;
                }
            }
            let own = World {
                matrix: after(w.matrix, m),
                tint: w.tint.after(&tint),
            };
            self.one(e, gone, own, filters, depth, out, deep);
            depth = depth.saturating_add(wide);
        }
    }

    #[expect(clippy::too_many_arguments, reason = "摆一样东西要用的都在这里")]
    fn one(
        &mut self,
        e: &Element,
        gone: usize,
        w: World,
        filters: Rc<Vec<Filter>>,
        depth: u32,
        out: &mut BTreeMap<u32, Put>,
        deep: usize,
    ) {
        if depth > MOST_DEEP {
            self.lost.items += 1;
            return;
        }
        let id = match &e.thing {
            Thing::Shape(f) => self.figure(f),
            Thing::Words(t) => self.words(t),
            Thing::Picture(n) => self.pictured(n),
            Thing::Group(all) => {
                // 组里的东西写的是外面的坐标；组自己的矩阵只说从哪里变起。
                let Some(m) = back(e.matrix) else { return };
                let mut depth = depth;
                for k in all {
                    let wide = self.room(k, deep + 1);
                    let own = World {
                        matrix: after(after(w.matrix, m), k.matrix),
                        tint: w.tint.after(&k.tint),
                    };
                    let filters = Rc::clone(&k.filters);
                    self.one(k, gone, own, filters, depth, out, deep + 1);
                    depth = depth.saturating_add(wide);
                }
                return;
            }
            Thing::Symbol {
                name,
                kind: Kind::Graphic,
                play,
                first,
                last,
                ..
            } => {
                let Some(s) = self.symbol(name) else { return };
                let long = s.line.long.max(1);
                let top = last.map_or(long, |l| (l + 1).min(long)).max(first + 1) - first;
                let at = match play {
                    Play::Still => *first,
                    Play::Once => first + gone.min(top - 1),
                    Play::Loop => first + gone % top,
                };
                self.show(&s.line, at.min(long - 1), w, depth, out, deep + 1);
                return;
            }
            Thing::Symbol {
                name,
                kind: Kind::Button,
                script,
                ..
            } => self.button(name, script),
            Thing::Symbol { name, script, .. } => {
                if !script.trim().is_empty() {
                    self.lost.scripts += usize::from(gone == 0);
                }
                self.clip(name)
            }
        };
        let Some(id) = id else { return };
        out.insert(
            depth,
            Put {
                id,
                matrix: w.matrix,
                tint: w.tint,
                ratio: None,
                name: e.name.clone(),
                blend: e.blend,
                filters,
                clip: None,
            },
        );
    }

    // ----- 角色 -----

    fn figure(&mut self, f: &Rc<Figure>) -> Option<u16> {
        if let Some(id) = self.figures.get(&Rc::as_ptr(f)) {
            return *id;
        }
        let made = self.defined(f);
        self.figures.insert(Rc::as_ptr(f), made);
        made
    }

    fn defined(&mut self, f: &Figure) -> Option<u16> {
        let id = self.id()?;
        let b = f.define(id, &mut |n| self.picture(n).map(|p| p.0))?;
        tag(&mut self.tags, 83, &b);
        Some(id)
    }

    fn words(&mut self, t: &Rc<Words>) -> Option<u16> {
        if let Some(id) = self.texts.get(&Rc::as_ptr(t)) {
            return *id;
        }
        let f = t.figure();
        let made = if f.is_empty() { None } else { self.defined(&f) };
        self.texts.insert(Rc::as_ptr(t), made);
        made
    }

    fn morph(&mut self, a: &Frame, b: &Frame) -> Option<u16> {
        let key = std::ptr::from_ref(a);
        if let Some(id) = self.morphs.get(&key) {
            return *id;
        }
        let whole = |f: &Frame| {
            let mut out: Option<Figure> = None;
            for e in &f.elements {
                let Thing::Shape(s) = &e.thing else {
                    return None;
                };
                // 好几块形状合成一块，样式接着往后数。
                let s = figure::turned(s, e.matrix);
                match &mut out {
                    None => out = Some(s),
                    Some(o) => {
                        let (n, m) = (o.fills.len(), o.lines.len());
                        let on = |i: usize, n: usize| if i == 0 { 0 } else { i + n };
                        o.fills.extend(s.fills);
                        o.lines.extend(s.lines);
                        o.edges.extend(s.edges.into_iter().map(|e| figure::Edge {
                            left: on(e.left, n),
                            right: on(e.right, n),
                            line: on(e.line, m),
                            steps: e.steps,
                        }));
                    }
                }
            }
            out
        };
        let made = (|| {
            let (x, y) = (whole(a)?, whole(b)?);
            let own;
            let rings = if a.rings.is_empty() {
                own = figure::paired(&x, &y)?;
                &own
            } else {
                &a.rings
            };
            let id = self.id()?;
            let body = figure::morph(id, (&x, &y), rings, &mut |n| self.picture(n).map(|p| p.0))?;
            tag(&mut self.tags, 84, &body);
            Some(id)
        })();
        if made.is_none() && !b.elements.is_empty() {
            self.lost.morphs += 1;
        }
        self.morphs.insert(key, made);
        made
    }

    fn clip(&mut self, name: &str) -> Option<u16> {
        if let Some(id) = self.clips.get(name) {
            return *id;
        }
        if !self.busy.insert(name.to_owned()) {
            return None;
        }
        let made = self.symbol(name).and_then(|s| {
            let (tags, frames) = self.play(std::slice::from_ref(&s.line), false);
            self.sprite(frames, &tags)
        });
        self.busy.remove(name);
        self.clips.insert(name.to_owned(), made);
        made
    }

    fn button(&mut self, name: &str, code: &str) -> Option<u16> {
        let key = (name.to_owned(), code.trim().to_owned());
        if let Some(id) = self.buttons.get(&key) {
            return *id;
        }
        let busy = format!("\u{1}{name}");
        if !self.busy.insert(busy.clone()) {
            return None;
        }
        let made = (|| {
            let s = self.symbol(name)?;
            let long = s.line.long.max(1);
            // 每样东西在哪几种状态里出现：弹起、经过、按下、点得到的地方。
            let mut all: Vec<(u32, Put, u8)> = Vec::new();
            for (i, bit) in [1u8, 2, 4, 8].into_iter().enumerate() {
                let mut held = BTreeMap::new();
                let w = World {
                    matrix: PLAIN,
                    tint: Tint::NONE,
                };
                self.show(&s.line, i.min(long - 1), w, 1, &mut held, 1);
                for (d, p) in held {
                    match all.iter_mut().find(|a| a.0 == d && a.1 == p) {
                        Some(a) => a.2 |= bit,
                        None => all.push((d, p, bit)),
                    }
                }
            }
            for l in &s.line.layers {
                self.lost.sounds += l.frames.iter().filter(|f| f.cue.is_some()).count();
            }
            let id = self.id()?;
            let mut b = Bits::default();
            b.bytes(&id.to_le_bytes());
            b.bytes(&[0]);
            let mut list = Bits::default();
            for (d, p, bits) in &all {
                list.bytes(&[*bits]);
                list.bytes(&p.id.to_le_bytes());
                list.bytes(&(*d as u16).to_le_bytes());
                list.matrix(p.matrix);
                list.tint(&p.tint);
            }
            list.bytes(&[0]);
            let (acts, more) = script::button(code);
            self.lost.scripts += usize::from(more);
            let far = if acts.is_empty() {
                0
            } else {
                list.out.len() as u16 + 2
            };
            b.bytes(&far.to_le_bytes());
            b.bytes(&list.out);
            let n = acts.len();
            for (i, (when, code)) in acts.into_iter().enumerate() {
                let long = if i + 1 == n { 0 } else { code.len() as u16 + 5 };
                b.bytes(&long.to_le_bytes());
                b.bytes(&when.to_le_bytes());
                b.bytes(&code);
                b.bytes(&[0]);
            }
            tag(&mut self.tags, 34, &b.out);
            Some(id)
        })();
        self.busy.remove(&busy);
        self.buttons.insert(key, made);
        made
    }

    // ----- 图片和声音 -----

    /// 库里的一项；帧上写的名字有时带着多出来的扩展名。
    fn item(&self, name: &str) -> Option<&El> {
        self.media.get(name).or_else(|| {
            let short = name.rsplit_once('.')?.0;
            self.media.get(short)
        })
    }

    fn picture(&mut self, name: &str) -> Option<(u16, f64, f64)> {
        if let Some(p) = self.pictures.get(name) {
            return *p;
        }
        let made = self.drawn(name);
        if made.is_none() {
            self.lost.pictures += 1;
        }
        self.pictures.insert(name.to_owned(), made);
        made
    }

    fn drawn(&mut self, name: &str) -> Option<(u16, f64, f64)> {
        let e = self.item(name)?.clone();
        let raw = (e.at("bitmapDataHRef")).and_then(|h| self.home.read(&format!("bin/{h}")));
        let file = |s: &Self| {
            (e.at("href").into_iter())
                .chain([name])
                .find_map(|h| s.home.read(&format!("LIBRARY/{h}")))
        };
        let id = self.id()?;
        let head = id.to_le_bytes();
        if let Some(b) = &raw
            && b.starts_with(&[0xFF, 0xD8])
        {
            let r = crate::pixels::decode_rgba("a.jpg", b)?;
            tag(&mut self.tags, 21, &[&head, &b[..]].concat());
            return Some((id, f64::from(r.w), f64::from(r.h)));
        }
        let (w, h, px) = raw.as_deref().and_then(plate).or_else(|| {
            let b = file(self)?;
            let r = crate::pixels::decode_rgba(name, &b)?;
            Some((r.w, r.h, r.data))
        })?;
        let mut out = Vec::with_capacity(px.len());
        for p in px.as_chunks::<4>().0 {
            let a = u32::from(p[3]);
            let by = |v: u8| ((u32::from(v) * a + 127) / 255) as u8;
            out.extend_from_slice(&[p[3], by(p[0]), by(p[1]), by(p[2])]);
        }
        let (x, y) = (u16::try_from(w).ok()?, u16::try_from(h).ok()?);
        let mut b = head.to_vec();
        b.push(5);
        b.extend_from_slice(&x.to_le_bytes());
        b.extend_from_slice(&y.to_le_bytes());
        b.extend_from_slice(&packed(&out));
        tag(&mut self.tags, 36, &b);
        Some((id, f64::from(w), f64::from(h)))
    }

    /// 直接摆着的图片：填着它的一个方块。
    fn pictured(&mut self, name: &str) -> Option<u16> {
        if let Some(id) = self.pictured.get(name) {
            return *id;
        }
        let made = self.picture(name).and_then(|(_, w, h)| {
            use figure::{Edge, Fill, Step};
            let (x, y) = (twips(w), twips(h));
            let f = Figure {
                fills: vec![Fill::Picture {
                    name: name.to_owned(),
                    matrix: [20.0, 0.0, 0.0, 20.0, 0.0, 0.0],
                    clipped: true,
                }],
                edges: vec![Edge {
                    right: 1,
                    steps: vec![
                        Step::Move((0, 0)),
                        Step::Line((x, 0)),
                        Step::Line((x, y)),
                        Step::Line((0, y)),
                        Step::Line((0, 0)),
                    ],
                    ..Edge::default()
                }],
                ..Figure::default()
            };
            self.defined(&f)
        });
        self.pictured.insert(name.to_owned(), made);
        made
    }

    fn sound(&mut self, name: &str) -> Option<Rc<Sound>> {
        if let Some(s) = self.sounds.get(name) {
            return s.clone();
        }
        let made = self.item(name).cloned().and_then(|e| {
            let raw = (e.at("soundDataHRef")).and_then(|h| self.home.read(&format!("bin/{h}")));
            let count = e.num("sampleCount").map(|v| v.max(0.0) as usize);
            raw.and_then(|b| Sound::new(e.at("format")?, count, b))
                .or_else(|| {
                    let h = e.at("href")?;
                    Sound::file(self.home.read(&format!("LIBRARY/{h}"))?)
                })
                .map(Rc::new)
        });
        if made.is_none() {
            self.lost.sounds += 1;
        }
        self.sounds.insert(name.to_owned(), made.clone());
        made
    }

    fn heard(&mut self, name: &str) -> Option<u16> {
        if let Some(id) = self.played.get(name) {
            return *id;
        }
        let made = self.sound(name).and_then(|s| {
            let id = self.id()?;
            tag(&mut self.tags, 14, &s.define(id));
            Some(id)
        });
        self.played.insert(name.to_owned(), made);
        made
    }

    // ----- 时间轴 -----

    /// 几场接着放；`main`：最外面那一条，时间最长也有一帧。
    fn play(&mut self, scenes: &[Rc<Timeline>], main: bool) -> (Vec<u8>, usize) {
        let mut out = Vec::new();
        let mut frames = 0;
        let mut old: BTreeMap<u32, Put> = BTreeMap::new();
        let blocks = self.streams(scenes);
        if let Some((head, _)) = &blocks {
            tag(&mut out, 45, head);
        }
        let w = World {
            matrix: PLAIN,
            tint: Tint::NONE,
        };
        for t in scenes {
            let first = frames;
            // 换一场，前一场的东西都撤掉。
            for d in std::mem::take(&mut old).keys() {
                tag(&mut out, 28, &(*d as u16).to_le_bytes());
            }
            for at in 0..t.long.max(usize::from(!main || scenes.len() == 1)) {
                let mut now = BTreeMap::new();
                self.span(t, 0);
                self.show(t, at, w, 1, &mut now, 0);
                for (d, p) in &old {
                    if now.get(d).is_none_or(|n| n.id != p.id || n.clip != p.clip) {
                        tag(&mut out, 28, &(*d as u16).to_le_bytes());
                    }
                }
                for (d, p) in &now {
                    let was = old.get(d).filter(|o| o.id == p.id && o.clip == p.clip);
                    if was != Some(p) {
                        place(&mut out, *d, p, was);
                    }
                }
                old = now;
                self.happen(t, at, first, &mut out);
                if let Some(b) = blocks.as_ref().and_then(|b| b.1.get(frames)) {
                    tag(&mut out, 19, b);
                }
                tag(&mut out, 1, &[]);
                frames += 1;
            }
        }
        (out, frames.max(1))
    }

    /// 这一帧开始的：名字、声音、脚本。
    fn happen(&mut self, t: &Timeline, at: usize, first: usize, out: &mut Vec<u8>) {
        let mut code = Vec::new();
        for l in &t.layers {
            let Ok(i) = l.frames.binary_search_by_key(&at, |f| f.index) else {
                continue;
            };
            let f = &l.frames[i];
            if !f.label.is_empty() {
                let mut b = Vec::new();
                text(&mut b, &f.label);
                tag(out, 43, &b);
            }
            if let Some(c) = &f.cue
                && !(c.sync == Sync::Stream && self.sound(&c.name).is_some_and(|s| !s.mp3))
                && let Some(id) = self.heard(&c.name)
            {
                tag(out, 15, &c.start(id));
            }
            if !f.script.trim().is_empty() {
                let mut k = script::frame(&f.script, first);
                code.append(&mut k.code);
                if k.more && self.scripts.insert(std::ptr::from_ref(f)) {
                    self.lost.scripts += 1;
                }
            }
        }
        if !code.is_empty() {
            code.push(0);
            tag(out, 12, &code);
        }
    }

    /// 跟着画面走的声音，切成一帧一块。
    fn streams(&mut self, scenes: &[Rc<Timeline>]) -> Option<(Vec<u8>, Vec<Vec<u8>>)> {
        let mut first = 0;
        let mut parts = Vec::new();
        for t in scenes {
            for l in &t.layers {
                for f in &l.frames {
                    if let Some(c) = f.cue.as_ref().filter(|c| c.sync == Sync::Stream)
                        && let Some(s) = self.sound(&c.name).filter(|s| !s.mp3)
                    {
                        let from = first + f.index;
                        // 一直响到这一层下一次换声音为止。
                        let next = l
                            .frames
                            .iter()
                            .find(|g| g.index > f.index && g.cue.is_some());
                        let end = first + next.map_or(t.long, |g| g.index);
                        parts.push((from..end, c, s));
                    }
                }
            }
            first += t.long;
        }
        if parts.is_empty() {
            return None;
        }
        let list: Vec<_> = (parts.iter()).map(|p| (p.0.clone(), p.1, &*p.2)).collect();
        Some(sound::stream(&list, self.rate, first))
    }
}

/// 第 `at` 帧归哪个关键帧管，后面一个是什么。
fn frame_at(l: &super::Layer, at: usize) -> Option<(&Frame, Option<&Frame>)> {
    let i = l.frames.partition_point(|f| f.index <= at).checked_sub(1)?;
    let f = &l.frames[i];
    let next = (l.frames.get(i + 1)).filter(|n| n.index == f.index + f.long);
    (at < f.index + f.long).then_some((f, next))
}

/// 前后是不是同一样东西。
fn alike(a: &Element, b: &Element) -> bool {
    match (&a.thing, &b.thing) {
        (Thing::Symbol { name, .. }, Thing::Symbol { name: n, .. }) => name == n,
        (Thing::Picture(a), Thing::Picture(b)) => a == b,
        (Thing::Group(_), Thing::Group(_)) | (Thing::Words(_), Thing::Words(_)) => true,
        _ => false,
    }
}

fn mixed(a: &Rc<Vec<Filter>>, b: &Rc<Vec<Filter>>, t: f64) -> Rc<Vec<Filter>> {
    let same = a.len() == b.len()
        && (a.iter().zip(&**b)).all(|(x, y)| x.id == y.id && x.vary.len() == y.vary.len());
    if !same || a == b {
        return Rc::clone(a);
    }
    let mix = |(x, y): (&f64, &f64)| x + (y - x) * t;
    Rc::new(
        (a.iter().zip(&**b))
            .map(|(x, y)| Filter {
                vary: x.vary.iter().zip(&y.vary).map(mix).collect(),
                ..x.clone()
            })
            .collect(),
    )
}

/// 这一层上面的引导层在这一帧画着的线。
fn rail_of(t: &Timeline, which: usize, at: usize) -> Option<Vec<(f64, f64)>> {
    let up = t.layers.get(t.layers[which].parent?)?;
    if up.role != Role::Guide {
        return None;
    }
    let f = frame_at(up, at)?.0;
    let mut best: Option<Vec<(f64, f64)>> = None;
    for e in &f.elements {
        if let Thing::Shape(s) = &e.thing {
            for l in figure::turned(s, e.matrix).tracks() {
                if best.as_ref().is_none_or(|b| l.len() > b.len()) {
                    best = Some(l);
                }
            }
        }
    }
    best
}

/// 没有压缩的图片：一小段头，后面是一块块压缩过的行，每个像素是不透明度、蓝、绿、红。
fn plate(b: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    use std::io::Read;
    let of = |i: usize| {
        Some(usize::from(u16::from_le_bytes([
            *b.get(i)?,
            *b.get(i + 1)?,
        ])))
    };
    let (major, minor) = (*b.first()?, *b.get(1)?);
    if major > 3 || minor != 5 {
        return None;
    }
    let (w, h) = (of(4)?, of(6)?);
    let mut at = 24;
    let clear = major >= 3 && {
        at += 1;
        b.get(at - 1)? & 1 != 0
    };
    let squeezed = major >= 2 && {
        at += 1;
        b.get(at - 1)? & 1 != 0
    };
    let want = w.checked_mul(h)?.checked_mul(4)?;
    if want == 0 || want > 1 << 30 {
        return None;
    }
    let mut px = if squeezed {
        let mut all = Vec::new();
        while let Some(n) = of(at).filter(|n| *n > 0) {
            all.extend_from_slice(b.get(at + 2..(at + 2 + n).min(b.len()))?);
            at += 2 + n;
        }
        let mut out = Vec::with_capacity(want);
        // 断在半路的，前面的行照样显示。
        let _ = flate2::read::ZlibDecoder::new(&all[..])
            .take(want as u64)
            .read_to_end(&mut out);
        out
    } else {
        b.get(at..)?.to_vec()
    };
    if px.is_empty() {
        return None;
    }
    px.resize(want, 0);
    for p in px.as_chunks_mut::<4>().0 {
        let [a, blue, green, red] = *p;
        let (a, back): (u8, fn(u8, u8) -> u8) = match a {
            _ if !clear => (255, |v, _| v),
            0 | 255 => (a, |v, _| v),
            _ => (a - 1, |v, a| {
                (u32::from(v) * 256 / u32::from(a).max(1)).min(255) as u8
            }),
        };
        *p = [back(red, a), back(green, a), back(blue, a), a];
    }
    Some((w as u32, h as u32, px))
}

/// PlaceObject2 或者 PlaceObject3；`was` 是已经摆在那里的同一个。
fn place(out: &mut Vec<u8>, depth: u32, p: &Put, was: Option<&Put>) {
    let new = was.is_none();
    let old = was.unwrap_or(p);
    let matrix = if new {
        p.matrix != PLAIN
    } else {
        p.matrix != old.matrix
    };
    let tint = if new {
        p.tint != Tint::NONE
    } else {
        p.tint != old.tint
    };
    let ratio = p.ratio.filter(|_| new || p.ratio != old.ratio);
    let name = new && !p.name.is_empty();
    let blend = if new {
        p.blend > 0
    } else {
        p.blend != old.blend
    };
    let filters = if new {
        !p.filters.is_empty()
    } else {
        p.filters != old.filters
    };
    let flags = u8::from(new && p.clip.is_some()) << 6
        | u8::from(name) << 5
        | u8::from(ratio.is_some()) << 4
        | u8::from(tint) << 3
        | u8::from(matrix) << 2
        | u8::from(new) << 1
        | u8::from(!new);
    let mut b = Bits::default();
    b.bytes(&[flags]);
    let more = blend || filters;
    if more {
        b.bytes(&[u8::from(blend) << 1 | u8::from(filters)]);
    }
    b.bytes(&(depth as u16).to_le_bytes());
    if new {
        b.bytes(&p.id.to_le_bytes());
    }
    if matrix {
        b.matrix(p.matrix);
    }
    if tint {
        b.tint(&p.tint);
    }
    if let Some(r) = ratio {
        b.bytes(&r.to_le_bytes());
    }
    if name {
        let mut s = Vec::new();
        text(&mut s, &p.name);
        b.bytes(&s);
    }
    if let Some(c) = p.clip.filter(|_| new) {
        b.bytes(&(c.min(65535) as u16).to_le_bytes());
    }
    if filters {
        b.bytes(&[p.filters.len().min(255) as u8]);
        for f in p.filters.iter().take(255) {
            write_filter(&mut b, f);
        }
    }
    if blend {
        b.bytes(&[p.blend]);
    }
    tag(out, if more { 70 } else { 26 }, &b.out);
}

fn write_filter(b: &mut Bits, f: &Filter) {
    b.bytes(&[f.id]);
    let ink = |b: &mut Bits, c: &[f64]| {
        let c: Vec<u8> = c
            .iter()
            .map(|v| v.round().clamp(0.0, 255.0) as u8)
            .collect();
        b.bytes(&c);
    };
    let long = |b: &mut Bits, v: &[f64]| {
        for v in v {
            b.bytes(&((v * 65536.0) as i32).to_le_bytes());
        }
    };
    let short = |b: &mut Bits, v: f64| b.bytes(&((v * 256.0) as i16).to_le_bytes());
    let v = &f.vary;
    match f.id {
        // 颜色几个数、中间的长数几个、最后是强度。
        0 | 2 | 3 => {
            let inks = if f.id == 3 { 8 } else { 4 };
            ink(b, &v[..inks]);
            long(b, &v[inks..v.len() - 1]);
            short(b, v[v.len() - 1]);
            b.bytes(&f.keep);
        }
        4 | 7 => {
            let n = f.keep.len() - 1;
            b.bytes(&[n as u8]);
            ink(b, &v[..n * 4]);
            b.bytes(&f.keep[1..]);
            long(b, &v[n * 4..v.len() - 1]);
            short(b, v[v.len() - 1]);
            b.bytes(&f.keep[..1]);
        }
        6 => {
            for x in tween::adjusted(v) {
                b.bytes(&(x as f32).to_le_bytes());
            }
        }
        _ => {
            long(b, v);
            b.bytes(&f.keep);
        }
    }
}
