//! 一句歌词此刻的样子：每个词抬多高、胀多大、染到哪儿、有多亮，变成显卡上的一块块图。
//!
//! 照搬自作者的另一个项目 Lyriplume（MIT 许可证）的 `LineScene` 和 `KaraokeTextControl`。

use std::ops::Range;
use std::sync::mpsc::{self, Receiver};

use ariadne_read::lyric::{self, Ask, Laid};

use super::motion::{self, Dots};
use super::paint::{Canvas, Painter, Spot, Sprite};
use super::{Line, Word};

/// 没有乘过透明度的颜色，0 到 1。
pub type Ink = [f32; 4];

/// 字的图比屏幕细一倍，落在两个像素中间时也清楚。
const DETAIL: f64 = 2.0;
/// 一个词分几级虚下去。
const LEVELS: usize = 6;
/// 光本来就是虚的，近的那圈的半径有这么多格就够细了。
const HAZE: f64 = 6.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Edge {
    pub width: f64,
    pub ink: Ink,
    /// 垫在字的下面，只露出外面的一半；不然盖在字上。
    pub under: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shadow {
    pub blur: f64,
    pub shift: (f64, f64),
    pub ink: Ink,
}

/// 字是什么样子。长短都以逻辑像素计。
#[derive(Clone, Debug, PartialEq)]
pub struct Skin {
    pub size: f64,
    pub weight: f32,
    pub sung: Ink,
    pub unsung: Ink,
    /// 不在唱的那些句子是原来的几倍大。
    pub other: f64,
    /// 它们再淡到几成，模糊的半径；两排的那种不用。
    pub faint: f64,
    pub blur: f64,
    pub edge: Option<Edge>,
    pub shadow: Option<Shadow>,
    /// 唱到的词抬起多高。
    pub rise: f64,
    /// 翻译和读音：多大，唱到时和没唱到时的颜色，要不要。
    pub note: f64,
    pub notes: [Ink; 2],
    pub more: bool,
    pub sound: bool,
    /// 词一个一个地染；关了就整句一起亮。
    pub worded: bool,
    /// 词要不要动、要不要发光。
    pub moves: bool,
}

/// 唱到哪一步了。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reveal {
    Rest,
    Singing,
    Sung,
}

/// 一块字此刻的样子。位置以字排好时的坐标计，从右往左写的行左右反过来。
#[derive(Clone, Copy, Debug, PartialEq)]
struct State {
    rise: f64,
    scale: f64,
    focus: usize,
    glow: f64,
    edge: f64,
    feather: f64,
    light: f64,
}

const REST: State = State {
    rise: 0.0,
    scale: 1.0,
    focus: 0,
    glow: 0.0,
    edge: f64::NEG_INFINITY,
    feather: 0.0,
    light: f64::NEG_INFINITY,
};

/// 一块字的几张图，用到才做。
#[derive(Clone, Copy, Default)]
struct Art {
    fill: Option<Spot>,
    edge: Option<Spot>,
    shadow: Option<Spot>,
    haze: Option<Spot>,
}

/// 还没放到显卡上的几张图，和 [`Art`] 一样的顺序。
type Drawn = Vec<[Option<lyric::Picture>; 4]>;

/// 图要做成什么样。
#[derive(Clone, Copy, Debug, PartialEq)]
struct Cut {
    /// 一个单位几个像素。
    one: f64,
    /// 要不要虚的那几级和光。
    soft: bool,
}

/// 一套图：多细，做了没有。
#[derive(Default)]
struct Set {
    pieces: Vec<Art>,
    soft: bool,
    age: Option<u32>,
}

impl Set {
    /// 已经有了，不用再做。
    fn has(&self, painter: &Painter, soft: bool) -> bool {
        self.age == Some(painter.age) && (self.soft || !soft)
    }
}

/// 一行里唱的词和它们的左右两边，从右往左写的反过来。
struct Row {
    words: Vec<Word>,
    bounds: Vec<(f64, f64)>,
    /// 读的方向：1 往右，-1 往左。
    way: f64,
}

/// 排好的一块字，和它的图。
pub struct Block {
    pub laid: Laid,
    /// 左上角在这一句里的哪儿，缩小了多少。
    pub at: (f64, f64),
    pub fit: f64,
    /// 正常大小的图，和缩小后停着时用的图。
    full: Set,
    small: Set,
    /// 别的线程正在做的。
    soon: Option<(Cut, Receiver<Drawn>)>,
}

/// 做图，每块字一个线程。
fn draw(pieces: &[lyric::Piece], skin: &Skin, fit: f64, cut: Cut) -> Drawn {
    use rayon::prelude::*;
    let (one, soft) = (cut.one, cut.soft);
    let (pixel, density) = (1.0 / one, DETAIL * one);
    let focus = soft.then_some((skin.size * motion::SOFT, LEVELS));
    let edge = skin.edge.as_ref();
    let thick = edge.map_or(0.0, |e| e.width);
    let all = pieces.par_iter().map(|p| {
        [
            Some(p.fill(density, pixel, focus)),
            edge.map(|e| p.edge(e.width, e.under, density, pixel, focus)),
            // 影子很虚，一个像素一格就够。
            skin.shadow
                .as_ref()
                .map(|s| p.shadow(thick, s.blur / fit, one, pixel)),
            soft.then(|| {
                let (far, near) = (motion::FAR * skin.size, motion::NEAR * skin.size);
                let thick = motion::FAR_THICK * skin.size;
                let fine = (one / 2.0).max(0.6);
                p.haze(far, thick, near, fine.min((HAZE / near).max(0.1)))
            }),
        ]
    });
    all.collect()
}

impl Block {
    fn new(laid: Laid) -> Block {
        Block {
            laid,
            at: (0.0, 0.0),
            fit: 1.0,
            full: Set::default(),
            small: Set::default(),
            soon: None,
        }
    }
}

/// 一句画在哪儿：左上角（已经滚过去的都算上）、缩放、绕着哪一点缩放、多浓。
#[derive(Clone, Copy, Debug)]
pub struct Where {
    /// 一个逻辑像素是几个像素。
    pub unit: f64,
    pub at: (f64, f64),
    pub scale: f64,
    pub pivot: (f64, f64),
    /// 停着不动，用对准了像素的图。
    pub still: bool,
}

impl Where {
    fn px(&self, x: f64, y: f64) -> (f32, f32) {
        let go = |v: f64, at: f64, pivot: f64| (at + pivot + (v - pivot) * self.scale) * self.unit;
        (
            go(x, self.at.0, self.pivot.0) as f32,
            go(y, self.at.1, self.pivot.1) as f32,
        )
    }
}

/// 一层字的颜色：唱过的、没唱的，和一起有多浓。
#[derive(Clone, Copy, Debug)]
pub struct Coat {
    pub sung: Ink,
    pub unsung: Ink,
    pub opacity: f64,
}

/// 一句歌词，或者一段间奏。
pub struct Voice {
    pub line: Line,
    /// 正文的字体。
    pub face: String,
    pub text: Block,
    /// 没有折过行的，窗口变宽变窄时还用得上。
    pub flat: Laid,
    pieces: Vec<motion::Piece>,
    rows: Vec<Row>,
    states: Vec<State>,
    pub reveal: Reveal,
}

impl Voice {
    pub fn new(line: Line, face: String) -> Voice {
        Voice {
            line,
            face,
            text: Block::new(Laid::default()),
            flat: Laid::default(),
            pieces: Vec::new(),
            rows: Vec::new(),
            states: Vec::new(),
            reveal: Reveal::Rest,
        }
    }

    /// 间奏：没有字，只有三个点。
    pub fn is_break(&self) -> bool {
        self.line.text.is_empty()
    }

    pub fn is_worded(&self) -> bool {
        !self.pieces.is_empty()
    }

    /// 唱完了、词也都落定了是什么时候。
    pub fn settles(&self, moves: bool) -> f64 {
        let end = motion::end(&self.line.words);
        end + if moves { motion::AFTERGLOW } else { 0.0 }
    }

    /// 排成一行，看有多长。
    pub fn measure(&mut self, skin: &Skin) {
        let worded = skin.worded && !self.line.words.is_empty();
        let whole: Vec<Range<usize>> = self.line.ruby.iter().map(|r| r.0.clone()).collect();
        self.pieces = match worded {
            true => motion::pieces(&self.line.words, self.line.text.len(), &whole),
            false => Vec::new(),
        };
        self.flat = self.ask(skin, None, false);
    }

    fn ask(&self, skin: &Skin, width: Option<f64>, middle: bool) -> Laid {
        let pieces: Vec<Range<usize>> = self.pieces.iter().map(|p| p.range.clone()).collect();
        let words: Vec<Range<usize>> = match self.is_worded() {
            true => self.line.words.iter().map(|w| w.range.clone()).collect(),
            false => Vec::new(),
        };
        lyric::lay(&Ask {
            text: &self.line.text,
            family: &self.face,
            size: skin.size,
            weight: skin.weight,
            width,
            middle,
            pieces: &pieces,
            words: &words,
            ruby: &self.line.ruby,
        })
    }

    /// 量过以后排好，比 `width` 长就折行。`middle`：每行都放在中间。
    pub fn lay(&mut self, skin: &Skin, width: f64, middle: bool) {
        let laid = match self.flat.width > width {
            true => self.ask(skin, Some(width), middle),
            false => self.flat.clone(),
        };
        self.rows = laid
            .rows
            .iter()
            .map(|r| {
                let way = if r.rtl { -1.0 } else { 1.0 };
                let sides = |p: &lyric::Part| match r.rtl {
                    true => (-p.right, -p.left),
                    false => (p.left, p.right),
                };
                let bounds: Vec<(f64, f64)> = r.parts.iter().map(sides).collect();
                let words = r.parts.iter().filter_map(|p| {
                    let w = self.line.words.get(p.word)?;
                    let long = w.end - w.at;
                    Some(Word {
                        at: w.at + long * p.share.0,
                        end: w.at + long * p.share.1,
                        range: w.range.clone(),
                    })
                });
                Row {
                    words: words.collect(),
                    bounds: motion::overhang(skin.size * motion::OVERHANG, &bounds),
                    way,
                }
            })
            .collect();
        self.states = vec![REST; laid.pieces.len()];
        self.text = Block::new(laid);
        if self.reveal == Reveal::Sung {
            self.complete(skin);
        }
    }

    /// 整句都没唱。
    pub fn rest(&mut self) {
        self.reveal = Reveal::Rest;
        self.states.fill(REST);
    }

    /// 整句都唱过了。还胀着、亮着的词，跟着整句一起淡出去。
    pub fn complete(&mut self, skin: &Skin) {
        self.reveal = Reveal::Sung;
        let rise = if skin.moves { skin.rise } else { 0.0 };
        for s in &mut self.states {
            (s.rise, s.edge, s.feather) = (rise, f64::INFINITY, 0.0);
        }
    }

    pub fn start(&mut self) {
        self.rest();
        self.reveal = Reveal::Singing;
    }

    /// 唱到 `t` 秒。
    pub fn sing(&mut self, skin: &Skin, t: f64) {
        if !self.is_worded() || self.reveal != Reveal::Singing {
            return;
        }
        let fit = self.text.fit;
        let feather = (skin.size * motion::FEATHER).max(motion::LEAST_FEATHER);
        let edges: Vec<(f64, f64)> = self
            .rows
            .iter()
            .map(|r| {
                let found = motion::reveal(&r.words, &r.bounds, t);
                let (x, soft) = found.unwrap_or((f64::NEG_INFINITY, 0.0));
                (x, (feather * soft).max(0.5) / fit)
            })
            .collect();
        for (s, p) in self.states.iter_mut().zip(&self.text.laid.pieces) {
            let (edge, soft) = edges[p.row];
            let (rise, big, glow) = match skin.moves {
                true => motion::evaluate(&self.line.words, &self.pieces[p.of], t),
                false => (0.0, 0.0, 0.0),
            };
            let (left, right) = sides(p, self.rows[p.row].way);
            *s = State {
                rise: rise * skin.rise,
                scale: 1.0 + motion::SWELL * big,
                focus: (big * (LEVELS - 1) as f64).round() as usize,
                glow,
                edge,
                feather: soft,
                light: motion::light(left, right, edge, feather / fit, skin.size),
            };
        }
    }

    /// 把 `coat` 这一层画出来；`lit`：发的光有多浓。
    pub fn paint(
        &mut self,
        out: &mut Canvas,
        painter: &mut Painter,
        skin: &Skin,
        place: &Where,
        coat: &Coat,
        lit: f64,
    ) {
        let sings = self.is_worded() && self.reveal != Reveal::Rest;
        let soft = sings && skin.moves && !self.text.picks_small(place);
        self.text.make(painter, skin, place, soft);
        let states = match self.is_worded() {
            true => &self.states[..],
            false => &[],
        };
        let ways: Vec<f64> = self.rows.iter().map(|r| r.way).collect();
        self.text.paint(out, skin, place, coat, states, &ways);
        if lit > 0.0 && sings && skin.moves {
            self.text.shine(out, skin, place, lit, states, &ways);
        }
    }

    /// 让别的线程先把唱起来要用的图做好，轮到它时不耽误。
    pub fn prepare(&mut self, painter: &Painter, skin: &Skin, unit: f64) {
        let soft = self.is_worded() && skin.moves;
        let b = &mut self.text;
        let cut = Cut {
            one: unit * b.fit,
            soft,
        };
        let soon = b.soon.as_ref().is_some_and(|s| s.0 == cut);
        if soon || b.full.has(painter, cut.soft) {
            return;
        }
        let (send, drawn) = mpsc::channel();
        let (pieces, skin, fit) = (b.laid.pieces.clone(), skin.clone(), b.fit);
        rayon::spawn(move || {
            // 没人要了也没关系。
            let _ = send.send(draw(&pieces, &skin, fit, cut));
        });
        b.soon = Some((cut, drawn));
    }
}

/// 一句翻译或者读音：没有词，一起亮。
pub struct Note {
    text: String,
    face: String,
    pub flat: Laid,
    pub block: Block,
}

impl Note {
    pub fn new(text: &str, face: &str, size: f64) -> Note {
        let mut n = Note {
            text: text.to_owned(),
            face: face.to_owned(),
            flat: Laid::default(),
            block: Block::new(Laid::default()),
        };
        n.flat = n.ask(size, None, false);
        n
    }

    fn ask(&self, size: f64, width: Option<f64>, middle: bool) -> Laid {
        lyric::lay(&Ask {
            text: &self.text,
            family: &self.face,
            size,
            weight: 400.0,
            width,
            middle,
            pieces: &[],
            words: &[],
            ruby: &[],
        })
    }

    pub fn lay(&mut self, size: f64, width: f64, middle: bool) {
        self.block = Block::new(match self.flat.width > width {
            true => self.ask(size, Some(width), middle),
            false => self.flat.clone(),
        });
    }
}

/// 一块字的左右两边，照读的方向。
fn sides(p: &lyric::Piece, way: f64) -> (f64, f64) {
    match way < 0.0 {
        true => (-p.bounds.x1, -p.bounds.x0),
        false => (p.bounds.x0, p.bounds.x1),
    }
}

impl Block {
    /// 靠左还是靠右时，左边在哪。
    pub fn start(&self, width: f64, right: bool) -> f64 {
        match right {
            true => (width - self.laid.width).max(0.0),
            false => 0.0,
        }
    }

    /// 从右往左写的。
    pub fn is_rtl(&self) -> bool {
        self.laid.rows.iter().any(|r| r.rtl)
    }

    /// 画一段翻译。
    pub fn show(
        &mut self,
        out: &mut Canvas,
        painter: &mut Painter,
        skin: &Skin,
        place: &Where,
        coat: &Coat,
    ) {
        self.make(painter, skin, place, false);
        self.paint(out, skin, place, coat, &[], &[]);
    }

    /// 停着的时候用小的那套，别的时候用大的。刚停下时差一点点才到 1，那不算小。
    fn picks_small(&self, place: &Where) -> bool {
        place.still && (place.scale - 1.0).abs() > 0.001
    }

    /// 缺的图做出来。`soft`：要不要虚的那几级和光。
    fn make(&mut self, painter: &mut Painter, skin: &Skin, place: &Where, soft: bool) {
        let small = self.picks_small(place);
        let set = if small {
            &mut self.small
        } else {
            &mut self.full
        };
        if set.has(painter, soft) {
            return;
        }
        let scale = if small { place.scale } else { 1.0 };
        let one = place.unit * self.fit * scale;
        let cut = Cut { one, soft };
        // 已经有线程在做，就等它做完。
        let soon = self.soon.take_if(|s| s.0 == cut);
        let drawn = soon.and_then(|s| s.1.recv().ok());
        let drawn = drawn.unwrap_or_else(|| draw(&self.laid.pieces, skin, self.fit, cut));
        let put = |p: Option<lyric::Picture>, painter: &mut Painter| painter.put(&p?);
        set.pieces = drawn
            .into_iter()
            .map(|[fill, edge, shadow, haze]| Art {
                fill: put(fill, painter),
                edge: put(edge, painter),
                shadow: put(shadow, painter),
                haze: put(haze, painter),
            })
            .collect();
        (set.soft, set.age) = (soft, Some(painter.age));
    }

    fn art(&self, place: &Where) -> &Set {
        match self.picks_small(place) {
            true => &self.small,
            false => &self.full,
        }
    }

    /// 一块图落在屏幕的哪儿。
    fn box_of(
        &self,
        place: &Where,
        spot: &Spot,
        p: &lyric::Piece,
        s: &State,
        shift: (f64, f64),
    ) -> [f32; 4] {
        let go = |x: f64, y: f64| {
            let (cx, cy) = p.middle;
            let x = (x + shift.0 - cx) * s.scale + cx;
            let y = (y + shift.1 - cy) * s.scale + cy - s.rise;
            place.px(self.at.0 + x * self.fit, self.at.1 + y * self.fit)
        };
        let [x0, y0, x1, y1] = spot.place;
        let ((a, b), (c, d)) = (go(x0, y0), go(x1, y1));
        [a, b, c, d]
    }

    fn paint(
        &self,
        out: &mut Canvas,
        skin: &Skin,
        place: &Where,
        coat: &Coat,
        states: &[State],
        ways: &[f64],
    ) {
        if coat.opacity <= 0.0 {
            return;
        }
        // 有影子、描边的，整行画好了再一起变淡。
        let layered = skin.shadow.is_some() || skin.edge.is_some();
        let layered = layered && coat.sung[3].min(coat.unsung[3]) * (coat.opacity as f32) < 1.0;
        if !layered {
            self.paint_row(out, skin, place, coat, states, ways, None);
            return;
        }
        let solid = |ink: Ink| [ink[0], ink[1], ink[2], 1.0];
        let whole = Coat {
            sung: solid(coat.sung),
            unsung: solid(coat.unsung),
            opacity: 1.0,
        };
        let inks = [coat.sung, coat.unsung].map(|ink| ink[3] * coat.opacity as f32);
        for row in 0..self.laid.rows.len() {
            let from = out.len();
            self.paint_row(out, skin, place, &whole, states, ways, Some(row));
            let way = ways.get(row).copied().unwrap_or(1.0);
            let mut own = self.laid.pieces.iter().zip(states);
            let s = own.find(|(p, _)| p.row == row).map_or(REST, |(_, s)| *s);
            let (inks, edge) = match s.edge.is_finite() {
                true => {
                    let feather = s.feather.max(0.5);
                    let px = |x: f64| place.px(self.at.0 + x * way * self.fit, 0.0).0;
                    (inks, [px(s.edge - feather), px(s.edge + feather)])
                }
                false => {
                    let sung = s.edge == f64::INFINITY;
                    ([inks[usize::from(!sung)]; 2], [0.0, 1.0])
                }
            };
            out.group(from, inks, edge);
        }
    }

    /// 一行，没说哪行就是全部。
    #[expect(clippy::too_many_arguments, reason = "都是这一刻的样子")]
    fn paint_row(
        &self,
        out: &mut Canvas,
        skin: &Skin,
        place: &Where,
        coat: &Coat,
        states: &[State],
        ways: &[f64],
        row: Option<usize>,
    ) {
        let faded = |ink: Ink| [ink[0], ink[1], ink[2], ink[3] * coat.opacity as f32];
        let all = || {
            let arts = &self.art(place).pieces;
            let own = self.laid.pieces.iter().zip(arts).enumerate();
            own.filter(move |(_, (p, _))| row.is_none_or(|r| p.row == r))
        };
        let state = |i: usize| states.get(i).copied().unwrap_or(REST);
        if let Some(look) = &skin.shadow {
            let shift = (look.shift.0 / self.fit, look.shift.1 / self.fit);
            for (i, (p, a)) in all() {
                if let Some(spot) = &a.shadow {
                    out.push(Sprite {
                        inks: [faded(look.ink); 2],
                        ..spot.sprite(0, self.box_of(place, spot, p, &state(i), shift))
                    });
                }
            }
        }
        let edges = |out: &mut Canvas, i: usize, p: &lyric::Piece, a: &Art| {
            if let (Some(look), Some(spot)) = (&skin.edge, &a.edge) {
                let s = state(i);
                let level = if self.art(place).soft { s.focus } else { 0 };
                out.push(Sprite {
                    inks: [faded(look.ink); 2],
                    ..spot.sprite(level, self.box_of(place, spot, p, &s, (0.0, 0.0)))
                });
            }
        };
        let under = skin.edge.as_ref().is_some_and(|e| e.under);
        if under {
            for (i, (p, a)) in all() {
                edges(out, i, p, a);
            }
        }
        for (i, (p, a)) in all() {
            let Some(spot) = &a.fill else { continue };
            let s = state(i);
            let way = ways.get(p.row).copied().unwrap_or(1.0);
            let level = if self.art(place).soft { s.focus } else { 0 };
            out.push(Sprite {
                inks: [faded(coat.sung), faded(coat.unsung)],
                along: fill_along(p, spot, &s, way, skin),
                ..spot.sprite(level, self.box_of(place, spot, p, &s, (0.0, 0.0)))
            });
            if !under {
                edges(out, i, p, a);
            }
        }
    }

    /// 唱到的词发的光，盖在字上面。
    fn shine(
        &self,
        out: &mut Canvas,
        skin: &Skin,
        place: &Where,
        lit: f64,
        states: &[State],
        ways: &[f64],
    ) {
        for ((p, a), s) in self
            .laid
            .pieces
            .iter()
            .zip(&self.art(place).pieces)
            .zip(states)
        {
            let (Some(haze), Some(fill)) = (&a.haze, &a.fill) else {
                continue;
            };
            let light = (s.glow * lit) as f32;
            if light <= 0.0 {
                continue;
            }
            let way = ways.get(p.row).copied().unwrap_or(1.0);
            out.push(Sprite {
                inks: [
                    white(skin.sung, motion::FAR_INK),
                    white(skin.sung, motion::NEAR_INK),
                ],
                along: light_along(p, haze, s, way, skin, self.fit),
                light,
                ..haze.sprite(0, self.box_of(place, haze, p, s, (0.0, 0.0)))
            });
            let [r, g, b, a] = white(skin.sung, motion::CORE);
            let focus = if self.art(place).soft { s.focus } else { 0 };
            out.push(Sprite {
                inks: [[r, g, b, a * light], [r, g, b, 0.0]],
                along: light_along(p, fill, s, way, skin, self.fit),
                ..fill.sprite(focus, self.box_of(place, fill, p, s, (0.0, 0.0)))
            });
        }
    }
}

/// 掺了白的颜色，和它有多浓。
fn white(ink: Ink, (opacity, share): (f64, f64)) -> Ink {
    let mix = |v: f32| {
        let v = (f64::from(v) * 255.0).round();
        ((v + (255.0 - v) * share).floor() / 255.0) as f32
    };
    [mix(ink[0]), mix(ink[1]), mix(ink[2]), opacity as f32]
}

/// 图的左右两边在从 `edge - feather` 到 `edge + feather` 的渐变的哪里。
fn along(spot: &Spot, way: f64, edge: f64, feather: f64) -> [f32; 2] {
    [spot.place[0], spot.place[2]].map(|x| ((x * way - (edge - feather)) / (2.0 * feather)) as f32)
}

fn fill_along(p: &lyric::Piece, spot: &Spot, s: &State, way: f64, skin: &Skin) -> [f32; 2] {
    let feather = s.feather.max(0.5);
    let thick = skin.edge.as_ref().map_or(0.0, |e| e.width);
    let (left, right) = sides(p, way);
    // 离字远了都是一种颜色，不用真的到无穷远。
    let edge = s
        .edge
        .clamp(left - thick - feather - 1.0, right + thick + feather + 1.0);
    along(spot, way, edge, feather)
}

fn light_along(
    p: &lyric::Piece,
    spot: &Spot,
    s: &State,
    way: f64,
    skin: &Skin,
    fit: f64,
) -> [f32; 2] {
    let feather = (skin.size * motion::FEATHER).max(motion::LEAST_FEATHER) / fit;
    let reach = (motion::FAR + motion::FAR_THICK) * skin.size + feather + 1.0;
    let (left, right) = sides(p, way);
    along(
        spot,
        way,
        s.light.clamp(left - reach, right + reach),
        feather,
    )
}

/// 间奏的三个点，图只有一份。
#[derive(Default)]
pub struct Beads {
    art: Option<(u32, Skin, f64, Art)>,
}

impl Beads {
    /// `middle`：中间那个点的圆心在这一句里的哪儿。
    #[expect(clippy::too_many_arguments, reason = "都是这一刻的样子")]
    pub fn paint(
        &mut self,
        out: &mut Canvas,
        painter: &mut Painter,
        skin: &Skin,
        place: &Where,
        middle: (f64, f64),
        d: &Dots,
        opacity: f64,
    ) {
        let piece = lyric::Piece::dot(skin.size * motion::DOT / 2.0);
        let same = |a: &&(u32, Skin, f64, Art)| {
            a.0 == painter.age && a.2 == place.unit && a.1.size == skin.size
        };
        let art = match self.art.as_ref().filter(same) {
            Some(a) => a.3,
            None => {
                let (unit, pixel) = (place.unit, 1.0 / place.unit);
                let density = DETAIL * unit;
                let edge = skin.edge.as_ref();
                let thick = edge.map_or(0.0, |e| e.width);
                let art = Art {
                    fill: painter.put(&piece.fill(density, pixel, None)),
                    edge: edge.and_then(|e| {
                        painter.put(&piece.edge(e.width, e.under, density, pixel, None))
                    }),
                    shadow: skin
                        .shadow
                        .as_ref()
                        .and_then(|s| painter.put(&piece.shadow(thick, s.blur, unit, pixel))),
                    haze: None,
                };
                self.art = Some((painter.age, skin.clone(), unit, art));
                art
            }
        };
        let step = skin.size * motion::DOT_STEP;
        let go = |spot: &Spot, i: f64, shift: (f64, f64)| {
            let at = |x: f64, y: f64| {
                let x = (i - 1.0) * step + x + shift.0;
                place.px(middle.0 + x * d.scale, middle.1 + (y + shift.1) * d.scale)
            };
            let [x0, y0, x1, y1] = spot.place;
            let ((a, b), (c, e)) = (at(x0, y0), at(x1, y1));
            [a, b, c, e]
        };
        // 没亮的点一直在下面，三个点一起变淡。
        let from = out.len();
        let mut layer = |spot: Option<Spot>, ink: Ink, shift: (f64, f64), level: [f64; 3]| {
            let Some(spot) = spot else { return };
            for (i, level) in level.into_iter().enumerate() {
                let a = ink[3] * level as f32;
                if a > 0.0 {
                    out.push(Sprite {
                        inks: [[ink[0], ink[1], ink[2], a]; 2],
                        ..spot.sprite(0, go(&spot, i as f64, shift))
                    });
                }
            }
        };
        let whole = [1.0; 3];
        if let Some(s) = &skin.shadow {
            let ink = [s.ink[0], s.ink[1], s.ink[2], s.ink[3] * skin.unsung[3]];
            layer(art.shadow, ink, s.shift, whole);
        }
        let edge = skin.edge.as_ref();
        let over = |e: &Edge, a: f32| [e.ink[0], e.ink[1], e.ink[2], e.ink[3] * a];
        if let Some(e) = edge.filter(|e| e.under) {
            layer(art.edge, over(e, skin.unsung[3]), (0.0, 0.0), whole);
        }
        layer(art.fill, skin.unsung, (0.0, 0.0), whole);
        if let Some(e) = edge.filter(|e| !e.under) {
            layer(art.edge, over(e, skin.unsung[3]), (0.0, 0.0), whole);
        }
        layer(art.fill, skin.sung, (0.0, 0.0), d.lit);
        if let Some(e) = edge.filter(|e| !e.under) {
            layer(art.edge, over(e, skin.sung[3]), (0.0, 0.0), d.lit);
        }
        let opacity = (d.opacity * opacity) as f32;
        if opacity < 1.0 {
            out.group(from, [opacity; 2], [0.0, 1.0]);
        }
    }
}
