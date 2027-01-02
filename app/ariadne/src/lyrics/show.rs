//! 歌词怎么滚、哪句亮着。动作照搬自作者的另一个项目 Lyriplume（MIT 许可证）的
//! `RetainedLyricsControl`：每一句自己有弹簧，各自淡入淡出，唱到哪句就移过去。
//!
//! 有两种摆法：音乐页是整首歌的一长列，唱到的那句停在中间偏上；MIDI 页和 Lyriplume
//! 一样是两排，上面是正唱的，下面是下一句。

use std::time::{Duration, Instant};

use slint::wgpu_30::wgpu;

use super::motion::{self, Dots};
use super::paint::{Canvas, Painter};
use super::spring::{FADE, Fade, REPLACED, Spring};
use super::stage::{self, Stage};
use super::voice::{Beads, Block, Coat, Note, Skin, Voice, Where};
use super::{Line, Words};
use crate::faces::Faces;

/// 一句的四周留多少：左右，上下（字大就跟着字）；原文和翻译隔多远。
const SIDE: f64 = 14.0;
const ROOM: f64 = 9.0;
const ROOMY: f64 = 0.285;
const GAP: f64 = 4.0;
/// 唱到的那句停在这么高的地方。
const MIDDLE: f64 = 0.42;
/// 上下两头这么宽的一段里渐渐隐去。
const DIM: f64 = 56.0;
/// 翻看了别的地方，多久以后回来。
const BACK: Duration = Duration::from_secs(3);
/// 没有时间的歌词，头尾露出多少空白。
const LOOSE: f64 = 40.0;

/// 两排时：一排最少多高，两头留多少，从旁边直接进来的从多远开始。
const LEAST_ROW: f64 = 52.0;
const MARGIN: f64 = 8.0;
const PADDING: f64 = 8.0;
const ENTRY: f64 = 0.35;
/// 离开的那句缩到多大。
const LEAVING: f64 = 0.96;
/// 一行放不下就缩小；没有词的时间的，最多缩到这么小，再长就折行。
const LEAST_FIT: f64 = 0.5;

/// 时间一下子跳了这么多，就不慢慢滚过去了。
const JUMP: f64 = 1.5;
/// 词在染的时候，隔这么久画一次。
pub const SHORT: Duration = Duration::from_millis(15);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    Gone,
    /// 正唱的，在上面。
    Top,
    /// 和上面那句同时唱的。
    Bottom,
    /// 下一句。
    Preview,
}

impl Place {
    fn of(s: &Stage, i: usize) -> Place {
        match i {
            _ if i == s.top => Place::Top,
            _ if s.bottom != Some(i) => Place::Gone,
            _ if s.both => Place::Bottom,
            _ => Place::Preview,
        }
    }

    fn sung(self) -> bool {
        matches!(self, Place::Top | Place::Bottom)
    }
}

/// 一句，和它此刻的动作。
struct One {
    voice: Voice,
    /// 翻译、读音。
    notes: Vec<Note>,
    place: Place,
    /// 在整列里的上边和高。
    top: f64,
    high: f64,
    offset: Spring,
    size: Spring,
    /// 当作正唱的、当作下一句、发的光各有多浓。
    main: Fade,
    second: Fade,
    glow: Fade,
    dots: Fade,
}

impl One {
    fn step(&mut self, dt: f64) {
        self.offset.step(dt);
        self.size.step(dt);
        for f in [
            &mut self.main,
            &mut self.second,
            &mut self.glow,
            &mut self.dots,
        ] {
            f.step(dt);
        }
    }

    fn moves(&self) -> bool {
        !self.offset.settled() || !self.size.settled()
    }

    fn fades(&self) -> bool {
        [&self.main, &self.second, &self.glow, &self.dots]
            .iter()
            .any(|f| !f.settled())
    }
}

/// 还要不要接着画。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Busy {
    /// 停着，等 [`Show::next`]。
    Still,
    /// 词在慢慢地染：一秒几十次就看不出区别。
    Sings,
    /// 在滚，跟着屏幕的节奏走。
    Moves,
}

/// 一句歌词的区域，给界面放可以点的框。
pub struct Spot<'a> {
    pub line: &'a Line,
    pub top: f64,
    pub high: f64,
}

pub struct Show {
    all: Vec<One>,
    stages: Vec<Stage>,
    timed: bool,
    /// 两排的那种。
    pair: bool,
    skin: Option<Skin>,
    unit: f64,
    /// 多宽、多高。
    size: (f64, f64),
    /// 两排时一排多高。
    row: f64,
    /// 整列的总高。
    long: f64,
    now: Option<usize>,
    faces: Faces,
    /// 整列往下移了多少。
    camera: Spring,
    browse: Option<(Instant, f64)>,
    /// 翻看的时候每句都清楚。
    clear: Fade,
    beads: Beads,
    last: Option<(Instant, f64)>,
    /// 上次画完的时候忙不忙，到第几秒以前都不用再画。
    busy: Busy,
    until: f64,
    canvas: Canvas,
}

/// 前奏、间奏、尾奏够长时也占一句，没有字，只有三个点。
/// 两排的，前奏短的时候上面一排先放一个音符。
fn with_breaks(words: &Words, long: f64, pair: bool) -> Vec<Line> {
    if !words.timed {
        return words.lines.clone();
    }
    let gap = |at: f64, end: f64| Line {
        at,
        end,
        ..Line::default()
    };
    let mut all = Vec::with_capacity(words.lines.len() + 4);
    let first = words.lines.first().map_or(0.0, |l| l.at);
    if first >= motion::INTERLUDE {
        all.push(gap(0.0, first));
    } else if first > 0.0 && pair {
        all.push(Line {
            text: "♪".to_owned(),
            ..gap(0.0, first)
        });
    }
    let mut sung = 0.0f64;
    for (i, l) in words.lines.iter().enumerate() {
        all.push(l.clone());
        // 另外一个人可能还在唱前面的一句。
        sung = sung.max(l.end);
        let next = words.lines.get(i + 1).map_or(long, |n| n.at);
        if next - sung >= motion::INTERLUDE {
            all.push(gap(sung, next));
        }
    }
    all
}

impl Show {
    /// `long`：整首多少秒，不知道就是 0。
    pub fn new(words: &Words, faces: Faces, long: f64, pair: bool) -> Show {
        let lines = with_breaks(words, long, pair);
        let stages = match words.timed {
            true => stage::build(&lines),
            false => Vec::new(),
        };
        let all = lines.into_iter().map(|l| One {
            voice: Voice::new(l.clone(), faces.line(&l.text).to_owned()),
            notes: Vec::new(),
            place: Place::Gone,
            top: 0.0,
            high: 0.0,
            offset: Spring::moving(0.0),
            size: Spring::sizing(LEAVING),
            main: Fade::new(0.0),
            second: Fade::new(0.0),
            glow: Fade::new(0.0),
            dots: Fade::new(if pair { 0.0 } else { 1.0 }),
        });
        Show {
            all: all.collect(),
            stages,
            timed: words.timed,
            pair,
            skin: None,
            unit: 1.0,
            size: (0.0, 0.0),
            row: 0.0,
            long: 0.0,
            now: None,
            faces,
            camera: Spring::moving(0.0),
            browse: None,
            clear: Fade::new(0.0),
            beads: Beads::default(),
            last: None,
            busy: Busy::Moves,
            until: 0.0,
            canvas: Canvas::default(),
        }
    }

    pub fn is_pair(&self) -> bool {
        self.pair
    }

    /// 两排一共多高，连上面留给光的一块。
    pub fn pair_height(&self) -> f64 {
        self.row * 2.0 + self.skin.as_ref().map_or(0.0, |s| s.size)
    }

    /// 每句在整列里的位置。
    pub fn spots(&self) -> impl Iterator<Item = Spot<'_>> {
        self.all.iter().map(|o| Spot {
            line: &o.voice.line,
            top: o.top,
            high: o.high,
        })
    }

    /// 整列此刻的上边。
    pub fn shift(&self) -> f64 {
        self.camera.at
    }

    /// `t` 秒时唱的是第几句；还没开始唱就没有。
    pub fn at(&self, t: f64) -> Option<usize> {
        let first = self.stages.first()?;
        let found = || &self.stages[stage::find(&self.stages, t)];
        (t >= first.at).then(|| found().top)
    }

    /// 第 `i` 句从第几秒唱起。
    pub fn start(&self, i: usize) -> Option<f64> {
        let o = self.all.get(i).filter(|_| self.timed)?;
        Some(o.voice.line.at)
    }

    /// 样子换了就重新量每句有多长。
    pub fn measure(&mut self, skin: &Skin) {
        if self.skin.as_ref() == Some(skin) {
            return;
        }
        for o in &mut self.all {
            if !o.voice.is_break() {
                o.voice.measure(skin);
            }
            let l = &o.voice.line;
            let sound = skin.sound.then_some(&l.sound);
            let more = skin.more.then_some(&l.more);
            let all = sound.into_iter().chain(more).filter(|t| !t.is_empty());
            let faces = self.faces;
            o.notes = all
                .map(|t| Note::new(t, faces.line(t), skin.note))
                .collect();
        }
        self.skin = Some(skin.clone());
        // 让 `fit` 重排。
        self.size = (0.0, 0.0);
    }

    /// 大小换了就重排，返回有没有换。先得量过。
    pub fn fit(&mut self, unit: f64, size: (f64, f64)) -> bool {
        let Some(skin) = self.skin.clone() else {
            return false;
        };
        if self.unit == unit && self.size == size {
            return false;
        }
        let tall = self.unit == unit && self.size.0 == size.0;
        let before = self.middle().map(|m| self.camera.at + m);
        (self.size, self.unit) = (size, unit);
        if !tall {
            if self.pair {
                self.lay_pair(&skin);
            } else {
                self.lay_list(&skin);
            }
        }
        self.busy = Busy::Moves;
        // 正看着的那句留在原处，不从头滚过来。
        match (self.pair, self.target(), before) {
            (true, ..) => {}
            (_, Some(to), Some(_)) if self.camera.settled() => self.camera.jump(to),
            (_, Some(to), Some(before)) => {
                let at = before - self.middle().unwrap_or(0.0);
                self.camera.at = at;
                self.camera.to = to;
            }
            (_, Some(to), None) => self.camera.jump(to),
            (_, None, _) => self.camera.jump(self.ends().1),
        }
        true
    }

    /// 像素对齐的长度。
    fn snap(&self, v: f64) -> f64 {
        (v * self.unit).round() / self.unit
    }

    fn lay_list(&mut self, skin: &Skin) {
        let room = (self.size.0 - 2.0 * SIDE).max(skin.size);
        let unit = self.unit;
        let snap = |v: f64| (v * unit).round() / unit;
        let (side, edge) = (snap(SIDE), snap(ROOM.max(skin.size * ROOMY)));
        let mut top = 0.0;
        for o in &mut self.all {
            o.voice.lay(skin, room, false);
            // 从右往左写的靠右，翻译和读音跟着它，合起来还是一句。
            let right = o.voice.text.is_rtl();
            o.voice.text.at = (snap(side + o.voice.text.start(room, right)), edge);
            let mut high = edge
                + match o.voice.is_break() {
                    true => skin.size * 1.35,
                    false => o.voice.text.laid.height,
                };
            for n in &mut o.notes {
                n.lay(skin.note, room, false);
                n.block.at = (snap(side + n.block.start(room, right)), snap(high + GAP));
                high = n.block.at.1 + n.block.laid.height;
            }
            (o.top, o.high) = (top, snap(high + edge));
            top += o.high;
            o.size.jump(if o.place == Place::Gone && self.timed {
                skin.other
            } else {
                1.0
            });
        }
        self.long = top;
    }

    fn lay_pair(&mut self, skin: &Skin) {
        let most = skin.other.max(1.0);
        let ruby = self.all.iter().any(|o| !o.voice.line.ruby.is_empty());
        let thick = match &skin.edge {
            Some(e) if !e.under => e.width,
            _ => 0.0,
        };
        let need = skin.size * most * 1.5
            + if ruby { skin.size * 0.5 } else { 0.0 }
            + 4.0
            + thick * 2.0 * most;
        let h = need.ceil().max(LEAST_ROW);
        let w = self.size.0 - 2.0 * MARGIN;
        // 翻译挨着原文，在它下面。
        let mut below = 0.0f64;
        for o in &mut self.all {
            let mut y = h - skin.size * 0.15;
            for n in &mut o.notes {
                n.lay(skin.note, w, true);
                let fit = (w / n.flat.width.max(1.0)).clamp(LEAST_FIT, 1.0);
                n.lay(skin.note, w / fit, true);
                n.block.fit = fit;
                let wide = n.block.laid.width * fit;
                n.block.at = (MARGIN + (w - wide) / 2.0, y);
                y += n.block.laid.height * fit;
                below = below.max(y - h);
            }
        }
        self.row = h + below.ceil();
        for o in &mut self.all {
            if o.voice.is_break() {
                continue;
            }
            let room = (w - 2.0 * PADDING).max(1.0);
            let mut fit = (room / o.voice.flat.width.max(1.0)).min(1.0);
            let whole = o.voice.is_worded() || !o.voice.line.ruby.is_empty();
            if !whole && fit < LEAST_FIT {
                fit = LEAST_FIT;
            }
            o.voice
                .lay(skin, if whole { f64::MAX } else { room / fit + 1.0 }, true);
            let laid = &o.voice.text.laid;
            let x = (w / fit - laid.width) / 2.0 * fit;
            let y = ((h / fit - laid.height) / 2.0).max(0.0) * fit;
            o.voice.text.at = (MARGIN + x, y);
            o.voice.text.fit = fit;
        }
        if let Some(n) = self.now {
            // 大小换了，都摆到该在的地方。
            let s = self.stages[n].clone();
            for i in 0..self.all.len() {
                let place = Place::of(&s, i);
                if place != Place::Gone {
                    let to = self.home(place);
                    let o = &mut self.all[i];
                    o.offset.jump(to);
                    o.size.jump(if place == Place::Preview {
                        skin.other
                    } else {
                        1.0
                    });
                }
            }
        }
    }

    /// 两排时每排的上边。
    fn home(&self, place: Place) -> f64 {
        match place {
            Place::Top => 0.0,
            _ => self.row,
        }
    }

    /// 正唱的几句合起来的中线，从第一句的上边算起。
    fn middle(&self) -> Option<f64> {
        let s = self.now.map(|n| &self.stages[n])?;
        let both = s.bottom.filter(|_| s.both).unwrap_or(s.top);
        let (a, b) = (s.top.min(both), s.top.max(both));
        Some((self.all[a].top + self.all[b].top + self.all[b].high) / 2.0)
    }

    /// 整列该在哪；没有时间的没有。
    fn target(&self) -> Option<f64> {
        self.timed
            .then(|| self.snap(self.size.1 * MIDDLE - self.middle().unwrap_or(0.0)))
    }

    /// 翻看时最低和最高能到哪儿。
    fn ends(&self) -> (f64, f64) {
        if self.timed {
            let center = self.size.1 * MIDDLE;
            return (center - self.long, center);
        }
        let low = (self.size.1 - self.long - LOOSE).min(LOOSE);
        (low, LOOSE)
    }

    /// 滚轮翻看：往下移 `by`。
    pub fn roll(&mut self, now: Instant, by: f64) {
        let from = self.browse.map_or(self.camera.at, |b| b.1);
        let (low, high) = self.ends();
        let to = self.snap((from + by * 1.5).min(high).max(low));
        self.browse = Some((now, to));
    }

    /// 不看别处了，回到正唱的那句。
    pub fn come_back(&mut self) {
        if self.timed {
            self.browse = None;
        }
    }

    /// 到了 `t` 秒。`still`：不要动画。
    fn follow(&mut self, now: Instant, t: f64, speed: f64, still: bool) -> f64 {
        let gone = self
            .last
            .map_or(0.0, |l| now.duration_since(l.0).as_secs_f64());
        // 中间可能停过，所以只看有没有往回、有没有快得不像话。
        let jumped = self.last.is_some_and(|l| {
            let by = t - l.1;
            by <= -JUMP || by >= gone * speed.max(1.0) + JUMP
        });
        let first = self.last.is_none();
        self.last = Some((now, t));
        for o in &mut self.all {
            o.step(gone);
        }
        let to = match self.stages.first() {
            Some(s) if self.pair || t >= s.at => Some(stage::find(&self.stages, t)),
            _ => None,
        };
        if to == self.now {
            return gone;
        }
        let near = matches!((self.now, to), (Some(a), Some(b)) if a.abs_diff(b) == 1);
        if self.pair {
            if let Some(n) = to {
                self.turn_pair(n, near && !jumped && !still);
            }
        } else {
            self.turn_list(to, !still && !first);
        }
        gone
    }

    fn newest(s: &Stage) -> usize {
        let below = s.bottom.filter(|_| s.both).unwrap_or(0);
        s.top.max(below)
    }

    fn turn_list(&mut self, to: Option<usize>, moves: bool) {
        let Some(skin) = self.skin.clone() else {
            return;
        };
        let long = if moves { FADE } else { 0.0 };
        let s = to.map(|n| self.stages[n].clone());
        let newest = s.as_ref().map_or(0, Show::newest);
        self.now = to;
        for (i, o) in self.all.iter_mut().enumerate() {
            let place = match s.as_ref().map_or(Place::Gone, |s| Place::of(s, i)) {
                Place::Preview => Place::Gone,
                p => p,
            };
            let before = std::mem::replace(&mut o.place, place);
            match (before.sung(), place.sung()) {
                (false, true) => {
                    o.voice.start();
                    o.main.go(1.0, if o.voice.is_worded() { 0.0 } else { long });
                    o.second.go(1.0, long);
                    o.glow.go(1.0, long);
                    o.dots.go(1.0, 0.0);
                    o.size.to = 1.0;
                }
                (true, false) => {
                    for f in [&mut o.main, &mut o.second, &mut o.glow] {
                        f.go(0.0, long);
                    }
                    o.size.to = skin.other;
                }
                _ => {}
            }
            if before.sung() && !place.sung() {
                // 点走完时已经收起来了，重新淡淡地露出来。
                o.dots.go(0.0, 0.0);
                o.dots.go(1.0, long);
            }
            if !place.sung() {
                // 唱过的词留在高处。
                if i < newest {
                    o.voice.complete(&skin);
                } else {
                    o.voice.rest();
                }
            }
            if long == 0.0 {
                o.size.jump(o.size.to);
            }
        }
        if let Some(to) = self.target() {
            if long == 0.0 {
                self.camera.jump(to);
            } else {
                self.camera.to = to;
            }
        }
    }

    fn turn_pair(&mut self, n: usize, moves: bool) {
        let Some(skin) = self.skin.clone() else {
            return;
        };
        let s = self.stages[n].clone();
        let newest = Show::newest(&s);
        let forward = self
            .now
            .is_none_or(|p| newest >= Show::newest(&self.stages[p]));
        self.now = Some(n);
        let row = self.row;
        let go = |spring: &mut Spring, to: f64| match moves {
            true => spring.to = to,
            false => spring.jump(to),
        };
        for i in 0..self.all.len() {
            let place = Place::of(&s, i);
            let home = self.home(place);
            let o = &mut self.all[i];
            let before = std::mem::replace(&mut o.place, place);
            let mut long = FADE;
            if place == Place::Gone {
                match before {
                    Place::Gone => {}
                    Place::Top => go(&mut o.offset, if forward { -row } else { row }),
                    _ => {
                        go(&mut o.offset, if forward { row } else { row * 2.0 });
                        long = REPLACED;
                    }
                }
                if before != Place::Gone {
                    let to = match before {
                        Place::Preview => skin.other,
                        _ => LEAVING,
                    };
                    go(&mut o.size, to);
                }
            } else {
                if before == Place::Gone {
                    o.offset.jump(match place {
                        Place::Top => row * if forward { ENTRY } else { -1.0 },
                        _ => row * 2.0,
                    });
                }
                go(&mut o.offset, home);
                let to = if place == Place::Preview {
                    skin.other
                } else {
                    1.0
                };
                go(&mut o.size, to);
            }
            let long = if moves { long } else { 0.0 };
            let on = |yes: bool| if yes { 1.0 } else { 0.0 };
            if o.voice.is_worded() {
                o.main.go(on(place != Place::Gone), long);
            } else {
                o.main.go(on(place.sung()), long);
                o.second.go(on(place == Place::Preview), long);
            }
            o.glow.go(on(place.sung()), long);
            o.dots.go(on(place != Place::Gone), long);
            match (place.sung(), before.sung()) {
                (true, false) => o.voice.start(),
                (true, true) => {}
                (false, _) if place == Place::Gone && i < newest => o.voice.complete(&skin),
                (false, _) => o.voice.rest(),
            }
        }
    }

    /// 和上次画的一样，不用再画。
    pub fn is_idle(&self, now: Instant, t: f64) -> bool {
        let Some((at, was)) = self.last else {
            return false;
        };
        let back = self.back().is_some_and(|b| now >= b);
        match self.busy {
            Busy::Still => !back && t >= was && t < self.until,
            // 别处在动，整个窗口跟着重画；词染得没有那么快。
            Busy::Sings => t >= was && now.duration_since(at) < SHORT,
            Busy::Moves => false,
        }
    }

    /// 画到此刻。`t`：唱到第几秒；`speed`：放得多快，停着是 0。没有显卡、没有地方画就没有。
    pub fn frame(
        &mut self,
        painter: &mut Painter,
        now: Instant,
        (t, speed): (f64, f64),
        still: bool,
    ) -> (Option<wgpu::Texture>, Busy) {
        let Some(skin) = self.skin.clone() else {
            return (None, Busy::Still);
        };
        let gone = self.follow(now, t, speed, still);
        let mut busy = Busy::Still;
        if !self.pair && self.scroll(now, gone, still) {
            busy = Busy::Moves;
        }
        let clear = if self.browse.is_some() { 1.0 } else { 0.0 };
        self.clear.step(gone);
        if self.clear.to != clear {
            self.clear.go(clear, if still { 0.0 } else { FADE });
        }
        if !self.clear.settled() {
            busy = Busy::Moves;
        }
        painter.tidy();
        let mut out = std::mem::take(&mut self.canvas);
        out.clear();
        for o in &mut self.all {
            if o.place.sung() {
                o.voice.sing(&skin, t);
            }
            if o.moves() || o.fades() {
                busy = Busy::Moves;
            }
        }
        if speed > 0.0 {
            busy = busy.max(self.sings(&skin, t));
        }
        if self.pair {
            self.paint_pair(&mut out, painter, &skin, t);
        } else {
            self.paint_list(&mut out, painter, &skin, t);
        }
        let (w, h) = self.size;
        let h = if self.pair { self.pair_height() } else { h };
        let px = |v: f64| (v * self.unit).round().max(1.0) as u32;
        let texture = painter.draw(&out, (px(w), px(h)));
        self.canvas = out;
        (self.busy, self.until) = (busy, self.next(t).unwrap_or(f64::INFINITY));
        (texture, busy)
    }

    /// 整列走一步，返回还动不动。
    fn scroll(&mut self, now: Instant, gone: f64, still: bool) -> bool {
        if let Some((since, to)) = self.browse {
            if self.timed && now.duration_since(since) >= BACK {
                self.browse = None;
                if let Some(to) = self.target() {
                    self.camera.to = to;
                }
            } else {
                // 滚轮拨一下，十分之一秒里走到。
                let at = self.camera.at;
                let left = (to - at) * (-gone / 0.022).exp();
                let there = still || left.abs() < 0.25;
                self.camera.jump(if there { to } else { to - left });
                return !there;
            }
        }
        if still {
            self.camera.jump(self.camera.to);
        }
        self.camera.step(gone);
        !self.camera.settled()
    }

    /// 有没有词正在染、点正在亮。
    fn sings(&self, skin: &Skin, t: f64) -> Busy {
        let on = self.all.iter().filter(|o| o.place.sung()).any(|o| {
            let l = &o.voice.line;
            match o.voice.is_break() {
                true => t < l.end,
                false => {
                    let first = l.words.iter().map(|w| w.at).fold(f64::INFINITY, f64::min);
                    o.voice.is_worded() && t >= first && t < o.voice.settles(skin.moves)
                }
            }
        });
        if on { Busy::Sings } else { Busy::Still }
    }

    /// 停着的时候，下一次有变化是第几秒。
    pub fn next(&self, t: f64) -> Option<f64> {
        let stages = self.stages.iter().map(|s| s.at);
        let on = self.all.iter().filter(|o| o.place.sung());
        let words = on.flat_map(|o| o.voice.line.words.iter().map(|w| w.at));
        stages.chain(words).filter(|a| *a > t).reduce(f64::min)
    }

    /// 翻看了别处的，什么时候该回来。
    pub fn back(&self) -> Option<Instant> {
        self.browse.filter(|_| self.timed).map(|b| b.0 + BACK)
    }

    fn dots(o: &One, t: f64) -> Dots {
        match o.place.sung() {
            true => Dots::at(o.voice.line.at, o.voice.line.end, t),
            false => Dots::REST,
        }
    }

    fn paint_list(&mut self, out: &mut Canvas, painter: &mut Painter, skin: &Skin, t: f64) {
        let shift = self.camera.at;
        let (_, tall) = self.size;
        let unit = self.unit;
        let clear = self.clear.now();
        for o in &mut self.all {
            let y = o.top + shift;
            if y > tall || y + o.high < 0.0 {
                continue;
            }
            let off = (y + o.high / 2.0 - tall / 2.0).abs();
            let seen = ((tall / 2.0 - off) / DIM).clamp(0.0, 1.0);
            if seen <= 0.0 {
                continue;
            }
            // 离正唱的样子差多少：差多少就淡多少、模糊多少。
            let away = match self.timed {
                true => 1.0 - o.second.now().max(clear),
                false => 0.0,
            };
            let level = seen * (1.0 + (skin.faint - 1.0) * away);
            let blur = skin.blur * away * unit;
            let blurs = Canvas::blurs(blur);
            let seen = if blurs { 1.0 } else { level };
            let from = out.len();
            let scale = o.size.at;
            // 绕着开头那一边的中点缩放；挪一点点，停下来时正好对准像素。
            let way = (1.0 - skin.other) * unit;
            let half = o.high / 2.0;
            let half = match way.abs() > 1e-6 {
                true => (half * way).round() / way,
                false => half,
            };
            let right = o.voice.text.is_rtl();
            let edge = |b: &Block| match right {
                true => b.at.0 + b.laid.width,
                false => b.at.0,
            };
            let place = Where {
                unit,
                at: (0.0, y),
                scale,
                pivot: (edge(&o.voice.text), half),
                still: o.size.settled() && !o.place.sung(),
            };
            if o.voice.is_break() {
                let middle = (
                    o.voice.text.at.0 + skin.size * (motion::DOT_STEP + motion::DOT / 2.0),
                    o.high / 2.0,
                );
                let shown = o.dots.now() * seen;
                if shown > 0.0 {
                    let d = Show::dots(o, t);
                    self.beads
                        .paint(out, painter, skin, &place, middle, &d, shown);
                }
                if blurs {
                    out.blur(from, blur, level);
                }
                continue;
            }
            let mix = |from: [f32; 4], to: [f32; 4], k: f64| -> [f32; 4] {
                std::array::from_fn(|i| from[i] + (to[i] - from[i]) * k as f32)
            };
            let lit = if self.timed { o.main.now() } else { 1.0 };
            let sung = mix(skin.unsung, skin.sung, lit);
            let coat = Coat {
                sung: if o.voice.is_worded() || lit > 0.0 {
                    sung
                } else {
                    skin.unsung
                },
                unsung: if o.voice.is_worded() {
                    skin.unsung
                } else {
                    sung
                },
                opacity: seen,
            };
            o.voice
                .paint(out, painter, skin, &place, &coat, o.glow.now() * seen);
            let lit = if self.timed { o.second.now() } else { 1.0 };
            let ink = mix(skin.notes[1], skin.notes[0], lit);
            let coat = Coat {
                sung: ink,
                unsung: ink,
                opacity: seen,
            };
            for n in &mut o.notes {
                let place = Where {
                    pivot: (edge(&n.block), half),
                    ..place
                };
                n.block.show(out, painter, skin, &place, &coat);
            }
            if blurs {
                out.blur(from, blur, level);
            }
        }
        // 下一句的图趁现在做好。
        if let Some(next) = self.stages.get(self.now.map_or(0, |n| n + 1)) {
            self.all[next.top].voice.prepare(painter, skin, unit);
        }
    }

    fn paint_pair(&mut self, out: &mut Canvas, painter: &mut Painter, skin: &Skin, t: f64) {
        let (w, _) = self.size;
        for o in &mut self.all {
            let seen = [&o.main, &o.second, &o.dots];
            if o.place == Place::Gone && seen.iter().all(|f| f.now() <= 0.0) {
                continue;
            }
            let place = Where {
                unit: self.unit,
                at: (0.0, skin.size + o.offset.at),
                scale: o.size.at,
                pivot: (w / 2.0, self.row / 2.0),
                still: o.offset.settled() && o.size.settled(),
            };
            if o.voice.is_break() {
                let (middle, d) = ((w / 2.0, self.row / 2.0), Show::dots(o, t));
                self.beads
                    .paint(out, painter, skin, &place, middle, &d, o.dots.now());
                continue;
            }
            let coats = match o.voice.is_worded() {
                true => [Some((skin.sung, skin.unsung, &o.main)), None],
                false => [
                    Some((skin.unsung, skin.unsung, &o.second)),
                    Some((skin.sung, skin.sung, &o.main)),
                ],
            };
            for (sung, unsung, fade) in coats.into_iter().flatten() {
                let coat = Coat {
                    sung,
                    unsung,
                    opacity: fade.now(),
                };
                o.voice
                    .paint(out, painter, skin, &place, &coat, o.glow.now());
            }
            let ink = skin.notes[0];
            let coat = Coat {
                sung: ink,
                unsung: ink,
                opacity: o.glow.now(),
            };
            for n in &mut o.notes {
                n.block.show(out, painter, skin, &place, &coat);
            }
        }
    }
}
