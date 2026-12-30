//! 把一块块的内容拼成一页页的东西，用到的颜色、图片、文字都按编号放好。

use std::collections::HashMap;

use specular_drawpage::kurbo::{Affine, BezPath, Rect};

use super::chunks::{Bytes, Visit};
use super::paint::{self, Color, Dots, Fill, Inks, Line, Picture};
use super::shapes::{self, Shape, Spun};
use super::words::{Story, Styles, arguments};

/// 一份文件最多多少个东西。
const MOST: usize = 4_000_000;

/// 画出来的一个东西。
#[derive(Debug)]
pub struct Thing {
    /// 自己的编号，文字内容靠它找。
    pub id: u32,
    pub shape: Shape,
    pub fill: Option<u32>,
    pub line: Option<u32>,
    pub style: u32,
    /// 从自己的坐标到页面的。
    pub place: Affine,
    pub alpha: f64,
}

#[derive(Debug)]
pub enum Node {
    Group(Vec<Node>),
    Thing(Box<Thing>),
}

pub struct Page {
    pub size: Rect,
    pub body: Vec<Node>,
}

/// 拿来铺满的矢量小图。
pub struct Drawing {
    pub size: Option<Rect>,
    pub body: Vec<Node>,
    /// 小图是另一种文件，颜色、图片用它自己的。
    pub own: Option<Box<Doc>>,
}

/// 没画出来的。
#[derive(Default)]
pub struct Missing {
    /// 剪裁在别的形状里的内容。
    pub clips: u32,
    pub embedded: u32,
    pub words: u32,
    pub others: u32,
}

pub struct Doc {
    pub version: u16,
    size: Rect,
    pub pages: Vec<Page>,
    pub fills: HashMap<u32, Fill>,
    pub lines: HashMap<u32, Line>,
    pub pictures: HashMap<u32, Picture>,
    pub dots: HashMap<u32, Dots>,
    pub arrows: HashMap<u32, BezPath>,
    pub drawings: HashMap<u32, Drawing>,
    pub words: Styles,
    pub stories: Vec<Story>,
    pub spots: HashMap<u32, Color>,
    pub profile: Option<Vec<u8>>,
    pub missing: Missing,
    /// 先写的在上面。
    pub backwards: bool,
    count: usize,
    stack: Vec<Frame>,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Page,
    Layer,
    Group,
    Thing,
    /// 另画的小图，和剪裁在里面的内容。
    Aside,
    Clip,
}

struct Frame {
    kind: Kind,
    nodes: Vec<Node>,
    thing: Option<Thing>,
    place: Affine,
    id: u32,
    /// 看过标记了没有。
    marked: bool,
    hidden: bool,
    size: Option<Rect>,
}

/// 一页默认多大，英寸。
const LETTER: Rect = Rect::new(-4.25, -5.5, 4.25, 5.5);

impl Doc {
    pub fn new(version: u16) -> Doc {
        Doc {
            version,
            size: LETTER,
            pages: Vec::new(),
            fills: HashMap::new(),
            lines: HashMap::new(),
            pictures: HashMap::new(),
            dots: HashMap::new(),
            arrows: HashMap::new(),
            drawings: HashMap::new(),
            words: Styles::default(),
            stories: Vec::new(),
            spots: HashMap::new(),
            profile: None,
            missing: Missing::default(),
            backwards: true,
            count: 0,
            stack: Vec::new(),
        }
    }

    pub fn inks(&self) -> Inks {
        let mut inks = Inks::new(self.profile.as_deref());
        inks.spots.clone_from(&self.spots);
        inks
    }

    /// 都读完了，把文字里另外编了号的颜色放到一起。
    pub fn settle(&mut self) {
        self.fills.extend(self.words.fills.drain(..));
        self.lines.extend(self.words.lines.drain(..));
        while !self.stack.is_empty() {
            self.close();
        }
    }

    fn hidden(&self) -> bool {
        self.stack.iter().any(|f| f.hidden)
    }

    fn close(&mut self) {
        let Some(mut f) = self.stack.pop() else {
            return;
        };
        if let Some(mut t) = f.thing.take() {
            t.id = f.id;
            t.place = f.place;
            f.nodes.push(Node::Thing(Box::new(t)));
        }
        if f.kind == Kind::Page {
            if !f.hidden {
                let size = f.size.unwrap_or(self.size);
                self.pages.push(Page {
                    size,
                    body: f.nodes,
                });
            }
            return;
        }
        if f.nodes.is_empty() {
            return;
        }
        match f.kind {
            Kind::Aside => {
                let drawing = Drawing {
                    size: f.size,
                    body: f.nodes,
                    own: None,
                };
                self.drawings.entry(f.id).or_insert(drawing);
            }
            Kind::Clip => self.missing.clips += 1,
            _ => {
                if let Some(up) = self.stack.last_mut() {
                    if f.kind == Kind::Thing {
                        up.nodes.append(&mut f.nodes);
                    } else {
                        up.nodes.push(Node::Group(f.nodes));
                    }
                }
            }
        }
    }

    /// 另外编一个号，给写在东西里面的填充、轮廓用。
    pub fn own_fill(&mut self, fill: Fill) -> u32 {
        let id = self.words.fresh();
        self.fills.insert(id, fill);
        id
    }

    pub fn own_line(&mut self, line: Line) -> u32 {
        let id = self.words.fresh();
        self.lines.insert(id, line);
        id
    }

    /// 一个东西：形状、填充、轮廓和别的几项。
    fn thing(&mut self, body: &[u8]) -> Option<()> {
        let mut r = Bytes::new(body, self.version);
        r.word()?;
        let (n, args, kinds) = (r.word()?, r.word()? as usize, r.word()? as usize);
        let what = r.word()?;
        let old = self.version < 400;
        let mut all = arguments(&r, n, args, kinds)?;
        // 早先的变换可以写在形状后面，先读形状。
        all.sort_by_key(|(kind, _)| *kind != 0x1E);
        let mut t = Thing {
            id: 0,
            shape: Shape::Path(BezPath::new()),
            fill: None,
            line: None,
            style: 0,
            place: Affine::IDENTITY,
            alpha: 1.0,
        };
        let (mut shaped, mut place, mut spun) = (false, None, None);
        for (kind, at) in all {
            let mut r = Bytes::new(body, self.version);
            r.at = at;
            match kind {
                0x1E if !shaped => {
                    if let Some(s) = shapes::read(what, &mut r) {
                        t.shape = s;
                        shaped = true;
                    }
                }
                0x14 if old => t.fill = Fill::old(&mut r).map(|f| self.own_fill(f)),
                0x14 => t.fill = r.u32(),
                0x0A if old => t.line = Line::old(&mut r).map(|l| self.own_line(l)),
                0x0A => t.line = r.u32(),
                0xC8 => t.style = r.word().unwrap_or(0),
                0x64 if old => place = waldo(&mut r),
                0x2AF8 => spun = Spun::read(&mut r),
                0x1F40 => {
                    let _ = r.skip(if self.version < 1300 { 10 } else { 14 });
                    let v = r.u16().map_or(1.0, |v| f64::from(v) / 1000.0);
                    t.alpha = v.clamp(0.0, 1.0);
                }
                0x4ABA => {
                    if let (Some(w), Some(h)) = (r.coord(), r.coord()) {
                        self.sized(w, h);
                    }
                }
                _ => {}
            }
        }
        if let (0x14, Shape::Path(p), Some(s)) = (what, &t.shape, spun) {
            t.shape = Shape::Path(s.turned(p));
        }
        // 样条的点写在另一块里。
        let later = what == 0x26;
        if !shaped && !later {
            if matches!(what, 0 | 0xB | 0x10 | 0x11 | 0x12 | 0x20) || what > 0x26 {
                return Some(());
            }
            self.missing.others += 1;
            return None;
        }
        self.count += 1;
        if self.count > MOST {
            return None;
        }
        let f = self.stack.last_mut().filter(|f| f.kind == Kind::Thing)?;
        if let Some(m) = place {
            f.place = m * f.place;
        }
        f.thing = Some(t);
        Some(())
    }

    /// 一页多大：正中间是原点。
    fn sized(&mut self, w: f64, h: f64) {
        let (w, h) = (w.abs(), h.abs());
        if !(0.01..1e4).contains(&w) || !(0.01..1e4).contains(&h) {
            return;
        }
        let size = Rect::new(-w / 2.0, -h / 2.0, w / 2.0, h / 2.0);
        match self.stack.iter_mut().find(|f| f.kind == Kind::Page) {
            Some(page) => page.size = Some(size),
            None => self.size = size,
        }
    }

    fn setup(&mut self, r: &mut Bytes) -> Option<()> {
        r.skip(match r.v {
            1300.. => 12,
            900.. => 4,
            600..700 => 0x1C,
            _ => 0,
        })?;
        let (mut w, mut h) = if r.v < 400 {
            r.skip(2)?;
            (r.coord()?, r.coord()?)
        } else {
            (0.0, 0.0)
        };
        w = r.coord()? - w;
        h = r.coord()? - h;
        self.sized(w, h);
        Some(())
    }

    fn flags(&mut self, v: u32) {
        let shown = v & 0x00FF_0000 != 0;
        let later = self.version >= 400;
        let Some(f) = self.stack.last_mut().filter(|f| !f.marked) else {
            return;
        };
        match f.kind {
            Kind::Layer => f.hidden = !shown && v & 0x100 != 0,
            // 主页面，每页都有的参考线之类放在里面，不单算一页。
            Kind::Page => f.hidden = shown && later,
            _ => return,
        }
        f.marked = true;
    }

    fn placed(&mut self, r: &mut Bytes) -> Option<()> {
        r.word()?;
        let (n, args) = (r.word()? as usize, r.word()? as usize);
        let mut m = Affine::IDENTITY;
        r.at = args;
        let at: Option<Vec<u32>> = (0..n.min(r.b.len())).map(|_| r.word()).collect();
        for at in at? {
            r.at = at as usize;
            if r.v >= 1300 {
                r.skip(8)?;
            }
            if r.u16()? != 8 {
                continue;
            }
            if !r.short() {
                r.skip(6)?;
            }
            let v = if r.v >= 500 {
                let per = if r.short() { 1000.0 } else { 254_000.0 };
                let mut v = [0.0; 6];
                for v in &mut v {
                    *v = r.f64()?;
                }
                v[2] /= per;
                v[5] /= per;
                v
            } else {
                turned(r)?
            };
            m = affine(v) * m;
        }
        let f = self.stack.last_mut().filter(|f| f.kind == Kind::Thing)?;
        f.place = m * f.place;
        Some(())
    }

    fn read(&mut self, kind: [u8; 4], body: &[u8]) -> Option<()> {
        let mut r = Bytes::new(body, self.version);
        let r = &mut r;
        match &kind {
            b"vrsn" => self.version = r.u16()?,
            b"loda" | b"lobj" => {
                if self.stack.last().is_some_and(|f| f.kind == Kind::Thing) {
                    self.thing(body)?;
                } else {
                    self.page_size(body)?;
                }
            }
            b"trfd" => self.placed(r)?,
            b"spnd" => {
                let id = r.word()?;
                let f = self.stack.last_mut()?;
                // 小图的编号是头一个，别的以后写的为准。
                if f.id == 0 || f.kind != Kind::Aside {
                    f.id = id;
                }
            }
            b"flgs" => self.flags(r.u32()?),
            b"mcfg" => self.setup(r)?,
            b"bbox" => {
                let at = Rect::new(r.coord()?, r.coord()?, r.coord()?, r.coord()?).abs();
                let aside = self.stack.last_mut().filter(|f| f.kind == Kind::Aside)?;
                aside.size.get_or_insert(at);
            }
            b"ppdt" => {
                let path = shapes::spline(r)?;
                let f = self.stack.last_mut()?;
                f.thing.as_mut()?.shape = Shape::Path(path);
            }
            b"fild" | b"fill" => {
                let (id, fill) = Fill::read(r)?;
                self.fills.insert(id, fill);
            }
            b"outl" => {
                let (id, line) = Line::read(r)?;
                self.lines.insert(id, line);
            }
            b"arrw" if self.version >= 500 => {
                let (id, path) = paint::arrow(r)?;
                self.arrows.insert(id, path);
            }
            b"bmp " => {
                let (id, picture) = if self.version < 500 {
                    let id = self.pictures.len() as u32 + 1;
                    (id, Picture::File(body.to_vec()))
                } else {
                    Picture::read(r)?
                };
                self.pictures.insert(id, picture);
            }
            b"bmpf" => {
                let id = r.u32()?;
                self.dots.insert(id, Dots::read(r)?);
            }
            b"vpat" => {
                let id = r.u32()?;
                let doc = super::cmx::read(r.b.get(r.at..)?)?;
                let mut doc = Box::new(doc);
                let page = doc.pages.pop()?;
                let drawing = Drawing {
                    size: Some(page.size),
                    body: page.body,
                    own: Some(doc),
                };
                self.drawings.insert(id, drawing);
            }
            b"uidr" => {
                let id = r.u32()?;
                r.skip(4 + 36)?;
                self.spots.insert(id, Color::read(r)?);
            }
            b"iccd" => self.profile = Some(body.to_vec()),
            b"font" => self.words.font(r)?,
            b"stlt" => self.words.sheet(r)?,
            b"styd" => self.words.single(r)?,
            b"txsm" => {
                let story = self.words.story(r)?;
                self.stories.push(story);
            }
            _ => {}
        }
        Some(())
    }

    /// 页面自己的那一条里可能写着页面多大。
    fn page_size(&mut self, body: &[u8]) -> Option<()> {
        let mut r = Bytes::new(body, self.version);
        r.word()?;
        let (n, args, kinds) = (r.word()?, r.word()? as usize, r.word()? as usize);
        for (kind, at) in arguments(&r, n, args, kinds)? {
            if kind == 0x4ABA {
                r.at = at;
                let (w, h) = (r.coord()?, r.coord()?);
                self.sized(w, h);
            }
        }
        Some(())
    }
}

impl Visit for Doc {
    fn enter(&mut self, kind: [u8; 4]) -> bool {
        let kind = match &kind {
            b"page" => Kind::Page,
            b"layr" => Kind::Layer,
            b"grp " | b"lnkg" => Kind::Group,
            b"obj " => Kind::Thing,
            b"vect" => Kind::Aside,
            b"clpt" => Kind::Clip,
            [b'C' | b'c', b'D' | b'd', b'R' | b'r', v] => {
                self.version = version(*v);
                return true;
            }
            _ => return true,
        };
        if self.hidden() || self.count > MOST {
            return false;
        }
        self.stack.push(Frame {
            kind,
            nodes: Vec::new(),
            thing: None,
            place: Affine::IDENTITY,
            id: 0,
            marked: false,
            hidden: false,
            size: None,
        });
        true
    }

    fn leave(&mut self, kind: [u8; 4]) {
        if matches!(
            &kind,
            b"page" | b"layr" | b"grp " | b"lnkg" | b"obj " | b"vect" | b"clpt"
        ) {
            self.close();
        }
    }

    fn chunk(&mut self, kind: [u8; 4], body: &[u8]) {
        // 一块读不出，别的照样读。
        let _ = self.read(kind, body);
    }

    fn version(&self) -> u16 {
        self.version
    }
}

/// 文件类型的第四个字母：空格是 3，数字是几就是几，字母从 10 数起。
fn version(v: u8) -> u16 {
    match v {
        b'0'..=b'9' => u16::from(v - b'0') * 100,
        b'A'..=b'Z' => u16::from(v - b'A') * 100 + 1000,
        b'a'..=b'z' => u16::from(v - b'a') * 100 + 1000,
        _ => 300,
    }
}

/// 横的两个系数和挪动，然后是竖的。
fn affine([a, b, x, c, d, y]: [f64; 6]) -> Affine {
    Affine::new([a, c, b, d, x, y])
}

/// 早先用定点数写的变换。
fn turned(r: &mut Bytes) -> Option<[f64; 6]> {
    let (a, b, x) = (r.fixed()?, r.fixed()?, f64::from(r.i32()?) / 1000.0);
    let (c, d, y) = (r.fixed()?, r.fixed()?, f64::from(r.i32()?) / 1000.0);
    Some([a, b, x, c, d, y])
}

fn waldo(r: &mut Bytes) -> Option<Affine> {
    let start = r.at;
    if r.v >= 300 {
        r.skip(10)?;
        r.at = start + r.word()? as usize;
        return turned(r).map(affine);
    }
    let (x, y) = (r.coord()?, r.coord()?);
    let (a, b, dx) = (r.fixed()?, r.fixed()?, r.fixed()? / 1000.0);
    let (c, d, dy) = (r.fixed()?, r.fixed()?, r.fixed()? / 1000.0);
    Some(affine([a, b, x + dx, c, d, y + dy]))
}

/// 哪些框里排着哪一篇文字的第几部分。
pub fn framed(stories: &[Story]) -> HashMap<u32, (usize, usize)> {
    let mut all = HashMap::new();
    for (i, s) in stories.iter().enumerate() {
        for (k, id) in s.frames.iter().enumerate() {
            all.entry(*id).or_insert((i, k));
        }
    }
    all
}

impl Node {
    /// 挨个看一遍。
    pub fn walk(&self, to: &mut dyn FnMut(&Thing)) {
        match self {
            Node::Group(all) => all.iter().for_each(|n| n.walk(to)),
            Node::Thing(t) => to(t),
        }
    }
}
