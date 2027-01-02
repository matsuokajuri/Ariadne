//! ASS / SSA 字幕：照作者写的样子画——位置、动画、卡拉OK、旋转透视、描边模糊、画出来的图形。
//! 行为对着 libass 来。

pub(crate) mod faces;
pub(crate) mod ink;
mod lay;
mod script;
mod tags;

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use rayon::prelude::*;
use specular_drawpage::kurbo::{Affine, BezPath, PathEl, Rect, Shape, Vec2};

pub use faces::Bytes;
use faces::Faces;
use ink::{Area, Mask, meet};
use lay::{Laid, Stage};
pub use script::Script;
use script::{Colour, Matrix};
use tags::{Clip, Song};

/// 视频的情况。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Film {
    /// 原来有多大。
    pub size: (u32, u32),
    /// 高清电视的颜色（BT.709、窄范围）：老字幕的颜色要跟着换算。
    pub hd: bool,
}

/// 画面此刻怎么摆在屏幕上，长度都是屏幕的像素。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct View {
    pub film: Film,
    /// 整幅画面：左、上、宽、高。放大了会伸到窗口外面。
    pub picture: [f64; 4],
    /// 其中看得见的：左、上、宽、高。没有指定位置的句子按它排。
    pub seen: [i32; 4],
    /// 看得见的部分底下，被控件盖住多高。
    pub covered: f64,
    /// 没有指定位置的句子放大多少。
    pub zoom: f64,
}

/// 画好的一块，颜色乘过不透明度。
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

/// 字幕自己用的几个线程。和界面、解码共用的话，翻字体的时候画面会停一下。
static CREW: LazyLock<Option<rayon::ThreadPool>> = LazyLock::new(|| {
    let n = std::thread::available_parallelism().map_or(2, |n| n.get() / 4);
    specular_thread::rayon_pool("ariadne-ass")
        .num_threads(n.clamp(1, 4))
        .build()
        .ok()
});

/// 算好的深浅，和要挪多少。
type Placed = (Arc<Mask>, (i32, i32));

/// 一层颜色。
#[derive(Clone)]
struct Paint {
    mask: Arc<Mask>,
    /// 轮廓挪过来多少。
    shift: (i32, i32),
    colour: Colour,
    /// 从这一列起换成另一种颜色。
    sung: Option<(i32, Colour)>,
    /// 半透明的字，下面的边要挖掉。
    minus: Option<Placed>,
    clip: Area,
    shape: Option<(Arc<Mask>, bool)>,
}

#[derive(Default)]
struct State {
    view: View,
    /// 不会动的句子排一次就够。
    still: HashMap<usize, Arc<Vec<Paint>>>,
    /// 每句该让开多少。
    shifts: HashMap<usize, (Rect, f64)>,
    masks: HashMap<u64, (Arc<Mask>, u64)>,
    round: u64,
    /// 上次画的是什么。
    last: Option<u64>,
}

pub struct Ass {
    script: Script,
    faces: Faces,
    moves: Vec<bool>,
    state: Mutex<State>,
}

impl Ass {
    /// `fonts` 是附在视频里的字体。
    pub fn new(mut script: Script, mut fonts: Vec<Bytes>) -> Ass {
        for f in std::mem::take(&mut script.fonts) {
            fonts.push(Arc::new(f));
        }
        Ass {
            faces: Faces::new(fonts),
            moves: script.events.iter().map(tags::moves).collect(),
            script,
            state: Mutex::default(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.script.events.is_empty()
    }

    /// `ms` 时在画面上的句子，先画的在前。
    fn active(&self, ms: i64) -> Vec<usize> {
        let e = &self.script.events;
        let end = e.partition_point(|e| e.start <= ms);
        let mut v: Vec<usize> = (0..end).filter(|&i| e[i].end > ms).collect();
        v.sort_by_key(|&i| (e[i].layer, e[i].order));
        v
    }

    /// 此刻有没有会动的。
    pub fn moving(&self, ms: i64) -> bool {
        self.active(ms).iter().any(|&i| self.moves[i])
    }

    /// 画出 `ms` 时的字幕；和上次画的一样就是 `None`。
    pub fn draw(&self, ms: i64, view: &View) -> Option<Vec<Piece>> {
        match &*CREW {
            Some(c) => c.install(|| self.paint(ms, view)),
            None => self.paint(ms, view),
        }
    }

    fn paint(&self, ms: i64, view: &View) -> Option<Vec<Piece>> {
        let mut s = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if s.view != *view {
            *s = State {
                view: *view,
                round: s.round,
                ..State::default()
            };
        }
        s.round += 1;
        let mut paints = Vec::new();
        if view.seen[2] > 0 && view.seen[3] > 0 {
            for i in self.active(ms) {
                paints.extend(self.event(&mut s, i, ms).iter().cloned());
            }
        }
        let round = s.round;
        // 隔了几十帧没用过的扔掉。
        s.masks.retain(|_, (_, r)| *r + 60 > round);
        let key = signature(&paints);
        if s.last == Some(key) {
            return None;
        }
        s.last = Some(key);
        drop(s);
        let mut out = compose(&paints);
        for p in &mut out {
            p.x += view.seen[0];
            p.y += view.seen[1];
        }
        Some(out)
    }

    /// 下次一定重画。
    pub fn forget(&self) {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .last = None;
    }

    /// 指定了位置的跟着整幅画面，别的排在看得见的地方。都以看得见的左上角为原点。
    fn lay(&self, s: &State, i: usize, ms: i64) -> Option<(tags::Line, Stage, Laid)> {
        let e = &self.script.events[i];
        let line = tags::read(&self.script, e, ms - e.start);
        let v = &s.view;
        let film = (f64::from(v.film.size.0), f64::from(v.film.size.1));
        let [x, y, w, h] = v.picture;
        let seen = v.seen.map(f64::from);
        let mut stage = Stage::new(&self.script, film, (w, h));
        if line.placed {
            stage.from = (x - seen[0], y - seen[1]);
        } else {
            stage.fit(&self.script, (seen[2], seen[3]), v.zoom);
            stage.covered = v.covered;
        }
        let laid = lay::lay(&self.script, e, &line, &self.faces, &stage)?;
        Some((line, stage, laid))
    }

    /// 自己没有指定位置的，给先出来的让路：它占的框，和挪了多少。
    fn shift(&self, s: &mut State, i: usize) -> (Rect, f64) {
        if let Some(r) = s.shifts.get(&i) {
            return *r;
        }
        let e = &self.script.events;
        let me = &e[i];
        let none = (Rect::ZERO, 0.0);
        // 先占个位置，免得互相等。
        s.shifts.insert(i, none);
        let Some((_, st, laid)) = self.lay(s, i, me.start) else {
            return none;
        };
        if !laid.yields {
            return none;
        }
        let end = e.partition_point(|o| o.start <= me.start);
        let mut others: Vec<Rect> = (0..end)
            .filter(|&j| {
                let o = &e[j];
                j != i
                    && o.layer == me.layer
                    && o.end > me.start
                    && (o.start, o.order) < (me.start, me.order)
            })
            .map(|j| self.shift(s, j).0)
            .filter(|r| r.area() > 0.0)
            .collect();
        others.sort_by(|a, b| a.y0.total_cmp(&b.y0));
        if !laid.downwards {
            others.reverse();
        }
        let r = laid.rect + Vec2::new(st.from.0, st.from.1);
        let mut by = 0.0;
        for o in &others {
            let apart = r.y1 + by <= o.y0 || r.y0 + by >= o.y1 || r.x1 <= o.x0 || r.x0 >= o.x1;
            if !apart {
                by = if laid.downwards {
                    o.y1 - r.y0
                } else {
                    o.y0 - r.y1
                };
            }
        }
        let by = by.round();
        let got = (r + Vec2::new(0.0, by), by);
        s.shifts.insert(i, got);
        got
    }

    fn event(&self, s: &mut State, i: usize, ms: i64) -> Arc<Vec<Paint>> {
        if let Some(p) = s.still.get(&i) {
            let p = Arc::clone(p);
            for q in p.iter() {
                let round = s.round;
                let hold = |m: &Arc<Mask>| Arc::as_ptr(m);
                let ptr = hold(&q.mask);
                if let Some(v) = s.masks.values_mut().find(|v| Arc::as_ptr(&v.0) == ptr) {
                    v.1 = round;
                }
            }
            return p;
        }
        let paints = Arc::new(self.paints(s, i, ms).unwrap_or_default());
        if !self.moves[i] {
            s.still.insert(i, Arc::clone(&paints));
        }
        paints
    }

    fn paints(&self, s: &mut State, i: usize, ms: i64) -> Option<Vec<Paint>> {
        let (line, st, laid) = self.lay(s, i, ms)?;
        let by = if laid.yields { self.shift(s, i).1 } else { 0.0 };
        let [.., w, h] = s.view.seen;
        let mut clip = [0, 0, w, h];
        let from = st.from;
        if let Some((a, b)) = laid.band {
            clip = meet(
                clip,
                [
                    0,
                    (a + from.1).round() as i32,
                    w,
                    (b + from.1).round() as i32,
                ],
            )?;
        }
        let round = |v: f64| v.round().clamp(-1e6, 1e6) as i32;
        let mut shape = None;
        match &line.clip {
            Clip::None => {}
            Clip::Rect(r) => {
                let r = [
                    round(r[0] * st.place.0 + from.0),
                    round(r[1] * st.place.1 + from.1),
                    round(r[2] * st.place.0 + from.0),
                    round(r[3] * st.place.1 + from.1),
                ];
                if line.outside {
                    if let Some(m) = meet(r, clip) {
                        let (w, h) = ((m[2] - m[0]) as usize, (m[3] - m[1]) as usize);
                        let mask = Mask {
                            x: m[0],
                            y: m[1],
                            w,
                            h,
                            a: vec![255; w * h],
                        };
                        shape = Some((Arc::new(mask), true));
                    }
                } else {
                    clip = meet(clip, r)?;
                }
            }
            Clip::Shape(d, deep) => {
                let k = 0.5f64.powi(*deep as i32 - 1);
                let p = Affine::translate(from)
                    * Affine::scale_non_uniform(st.place.0 * k, st.place.1 * k)
                    * lay::drawing(d);
                match ink::fill(&p, clip) {
                    Some(m) => {
                        if !line.outside {
                            clip = meet(clip, m.area())?;
                        }
                        shape = Some((Arc::new(m), line.outside));
                    }
                    None if line.outside => {}
                    None => return None,
                }
            }
        }
        // 先算出要哪些深浅，再一起算。
        let mut needs: Vec<Need> = Vec::new();
        let mut plans = Vec::new();
        let up = Affine::translate((from.0, from.1 + by));
        for r in &laid.runs {
            let l = &r.look;
            let mut fill = up * &r.fill;
            let edge = up * &r.edge;
            let bordered = !edge.elements().is_empty();
            let soft = (l.soft + 0.5) as usize;
            // 模糊的单位换成标准差。
            let k = 2.0 / 256f64.ln().sqrt();
            let blur = (l.blur * k * st.blur.0, l.blur * k * st.blur.1);
            let mut need = |p: BezPath, also: Option<BezPath>, soft, blur| {
                let n = Need::new(p, also, soft, blur, clip)?;
                needs.push(n);
                Some(needs.len() - 1)
            };
            let body = if bordered {
                need(fill.clone(), None, 0, (0.0, 0.0))
            } else {
                need(fill.clone(), None, soft, blur)
            };
            let border = bordered
                .then(|| {
                    let inner = if r.boxed {
                        BezPath::new()
                    } else {
                        std::mem::take(&mut fill)
                    };
                    need(edge, Some(inner), soft, blur)
                })
                .flatten();
            plans.push((r, body, border));
        }
        let masks = self.masks(s, needs);
        let mask = |n: Option<usize>| n.and_then(|n| masks[n].clone());
        let colour = |c: Colour| Colour {
            rgb: self.tint(c.rgb, s.view.film.hd),
            ..c
        };
        let (mut shadows, mut borders, mut bodies) = (Vec::new(), Vec::new(), Vec::new());
        for (r, body, border) in plans {
            let l = &r.look;
            let (body, border) = (mask(body), mask(border));
            let paint = |(m, shift): Placed, c: Colour| Paint {
                mask: m,
                shift,
                colour: colour(c),
                sung: None,
                minus: None,
                clip,
                shape: shape.clone(),
            };
            let shadow = (l.shadow.0 * st.edge.0, l.shadow.1 * st.edge.1);
            // 字全透明又没有边，就没有影子。
            let casts = (shadow.0 != 0.0 || shadow.1 != 0.0)
                && (border.is_some() || l.colours[0].clear < 255);
            if casts && let Some((m, at)) = border.clone().or_else(|| body.clone()) {
                let at = (at.0 + round(shadow.0), at.1 + round(shadow.1));
                let mut p = paint((m, at), l.colours[3]);
                if border.is_some() && !r.boxed && l.colours[0].clear == 255 {
                    p.minus = body
                        .clone()
                        .map(|(m, a)| (m, (a.0 + round(shadow.0), a.1 + round(shadow.1))));
                }
                shadows.push(p);
            }
            // 描边的卡拉OK，没唱到的没有边，影子还在。
            if let Some(m) = border.filter(|_| r.song != Song::Edge || r.sung > 0.0) {
                let mut p = paint(m, l.colours[2]);
                if !r.boxed && l.colours[0].clear > 0 {
                    p.minus = body.clone();
                }
                borders.push(p);
            }
            if let Some(m) = body {
                let mut p = paint(m, l.colours[0]);
                match r.song {
                    Song::Step | Song::Edge | Song::Fill if r.sung == f64::NEG_INFINITY => {
                        p.colour = colour(l.colours[1]);
                    }
                    Song::Fill if r.sung.is_finite() => {
                        let (sung, rest) = (p.colour, colour(l.colours[1]));
                        let (left, right) = match l.backwards() {
                            true => (rest, sung),
                            false => (sung, rest),
                        };
                        p.colour = left;
                        p.sung = Some((round(r.sung + from.0), right));
                    }
                    _ => {}
                }
                bodies.push(p);
            }
        }
        shadows.append(&mut borders);
        shadows.append(&mut bodies);
        shadows.retain(|p| p.colour.clear < 255 || p.sung.is_some_and(|s| s.1.clear < 255));
        Some(shadows)
    }

    /// 算出每一块深浅；算过的直接拿来用。
    fn masks(&self, s: &mut State, needs: Vec<Need>) -> Vec<Option<Placed>> {
        let round = s.round;
        let made: Vec<Option<Arc<Mask>>> = needs
            .par_iter()
            .map(|n| match s.masks.get(&n.key) {
                Some((m, _)) => Some(Arc::clone(m)),
                None => n.make().map(Arc::new),
            })
            .collect();
        made.into_iter()
            .zip(needs)
            .map(|(m, n)| {
                let m = m?;
                s.masks.insert(n.key, (Arc::clone(&m), round));
                Some((m, n.at))
            })
            .collect()
    }

    /// 老的播放器把字幕的颜色照标清的公式换算，再当高清的显示，字幕组照着那个样子挑的颜色。
    fn tint(&self, c: [u8; 3], hd: bool) -> [u8; 3] {
        if !hd || self.script.matrix == Matrix::Other {
            return c;
        }
        let [r, g, b] = c.map(f64::from);
        let y = 0.299 * r + 0.587 * g + 0.114 * b;
        let (u, v) = ((b - y) / 1.772, (r - y) / 1.402);
        let out = [
            y + 1.5748 * v,
            y - 0.187_324 * u - 0.468_124 * v,
            y + 1.8556 * u,
        ];
        out.map(|v| v.round().clamp(0.0, 255.0) as u8)
    }
}

/// 一块要算的深浅。
struct Need {
    path: BezPath,
    /// 和它合在一起的另一块。
    also: Option<BezPath>,
    soft: usize,
    blur: (f64, f64),
    room: Area,
    /// 轮廓挪到原点附近，这里记着挪了多少。
    at: (i32, i32),
    key: u64,
}

impl Need {
    fn new(
        path: BezPath,
        also: Option<BezPath>,
        soft: usize,
        blur: (f64, f64),
        clip: Area,
    ) -> Option<Need> {
        let also = also.filter(|p| !p.elements().is_empty());
        if path.elements().is_empty() {
            return None;
        }
        let mut b = path.bounding_box();
        if let Some(p) = &also {
            b = b.union(p.bounding_box());
        }
        // 虚开的部分在画面里，轮廓在外面的，也要算。
        let more = soft as f64 + 3.5 * blur.0.max(blur.1) + 2.0;
        let clip = clip.map(f64::from);
        let room = Rect::new(clip[0], clip[1], clip[2], clip[3]).inflate(more, more);
        let seen = b.intersect(room);
        if !b.is_finite()
            || b.x0 >= room.x1
            || b.x1 <= room.x0
            || b.y0 >= room.y1
            || b.y1 <= room.y0
        {
            return None;
        }
        let at = (
            seen.x0.floor().clamp(-1e6, 1e6) as i32,
            seen.y0.floor().clamp(-1e6, 1e6) as i32,
        );
        let t = Affine::translate((-f64::from(at.0), -f64::from(at.1)));
        let (path, also) = (t * path, also.map(|p| t * p));
        let room = [
            -1,
            -1,
            seen.x1.ceil() as i32 - at.0 + 1,
            seen.y1.ceil() as i32 - at.1 + 1,
        ];
        let mut h = std::hash::DefaultHasher::new();
        for p in [Some(&path), also.as_ref()] {
            for e in p.into_iter().flat_map(|p| p.elements()) {
                std::mem::discriminant(e).hash(&mut h);
                let mut put = |p: specular_drawpage::kurbo::Point| {
                    ((p.x * 16.0).round() as i64, (p.y * 16.0).round() as i64).hash(&mut h);
                };
                match *e {
                    PathEl::MoveTo(a) | PathEl::LineTo(a) => put(a),
                    PathEl::QuadTo(a, b) => {
                        put(a);
                        put(b);
                    }
                    PathEl::CurveTo(a, b, c) => {
                        put(a);
                        put(b);
                        put(c);
                    }
                    PathEl::ClosePath => {}
                }
            }
            0u8.hash(&mut h);
        }
        (soft, blur.0.to_bits(), blur.1.to_bits(), room).hash(&mut h);
        Some(Need {
            path,
            also,
            soft,
            blur,
            room,
            at,
            key: h.finish(),
        })
    }

    fn make(&self) -> Option<Mask> {
        let mut m = ink::fill(&self.path, self.room);
        if let Some(p) = &self.also {
            let o = ink::fill(p, self.room);
            m = match (m, o) {
                (Some(m), Some(o)) => Some(m.join(&o)),
                (m, o) => m.or(o),
            };
        }
        Some(m?.soften(self.soft).blur(self.blur.0, self.blur.1))
    }
}

impl Paint {
    fn area(&self) -> Option<Area> {
        let a = self.mask.area();
        let (x, y) = self.shift;
        meet([a[0] + x, a[1] + y, a[2] + x, a[3] + y], self.clip)
    }
}

fn signature(paints: &[Paint]) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    for p in paints {
        Arc::as_ptr(&p.mask).hash(&mut h);
        (p.shift, p.colour, p.sung, p.clip).hash(&mut h);
        if let Some((m, at)) = &p.minus {
            (Arc::as_ptr(m), at).hash(&mut h);
        }
        if let Some((m, out)) = &p.shape {
            (m.x, m.y, &m.a, out).hash(&mut h);
        }
    }
    h.finish()
}

/// 离得远的分开成几块，重叠的合在一块里，照先后画。
fn compose(paints: &[Paint]) -> Vec<Piece> {
    let mut groups: Vec<(Area, Vec<&Paint>)> = Vec::new();
    for p in paints {
        let Some(mut a) = p.area() else { continue };
        let mut mine = vec![p];
        // 和它碰到的几组并成一组，先画的还在前面。
        let mut i = 0;
        while i < groups.len() {
            if meet(groups[i].0, a).is_some() {
                let (b, mut old) = groups.remove(i);
                a = [
                    a[0].min(b[0]),
                    a[1].min(b[1]),
                    a[2].max(b[2]),
                    a[3].max(b[3]),
                ];
                old.append(&mut mine);
                mine = old;
                i = 0;
            } else {
                i += 1;
            }
        }
        groups.push((a, mine));
    }
    // 并组会打乱先后，照原来的顺序排回来。
    let place: HashMap<*const Paint, usize> = paints
        .iter()
        .enumerate()
        .map(|(i, p)| (p as *const Paint, i))
        .collect();
    groups
        .into_iter()
        .map(|(a, mut list)| {
            list.sort_by_key(|p| place[&(*p as *const Paint)]);
            let (w, h) = ((a[2] - a[0]) as usize, (a[3] - a[1]) as usize);
            let mut rgba = vec![0u8; w * h * 4];
            rgba.par_chunks_exact_mut(w * 4)
                .enumerate()
                .for_each(|(y, row)| {
                    for p in &list {
                        p.row(row, a[0], a[1] + y as i32);
                    }
                });
            Piece {
                x: a[0],
                y: a[1],
                w: w as u32,
                h: h as u32,
                rgba,
            }
        })
        .collect()
}

fn over(px: &mut [u8], c: Colour, cover: u32) {
    // 盖住多少 × 不透明度，都是 0 到 255。
    let a = cover * (255 - u32::from(c.clear)) + 127;
    let a = a / 255;
    if a == 0 {
        return;
    }
    let keep = 255 - a;
    for (o, v) in px.iter_mut().zip([c.rgb[0], c.rgb[1], c.rgb[2], 255]) {
        *o = ((u32::from(*o) * keep + u32::from(v) * a + 127) / 255) as u8;
    }
}

impl Paint {
    /// 把第 `y` 行画到 `row` 上，它的左边是 `left`。
    fn row(&self, row: &mut [u8], left: i32, y: i32) {
        let Some([x0, y0, x1, y1]) = self.area() else {
            return;
        };
        if y < y0 || y >= y1 {
            return;
        }
        let m = &*self.mask;
        let line = &m.a[(y - self.shift.1 - m.y) as usize * m.w..][..m.w];
        for x in x0..x1 {
            let mut c = u32::from(line[(x - self.shift.0 - m.x) as usize]);
            if c == 0 {
                continue;
            }
            if let Some((m, at)) = &self.minus {
                let f = u32::from(m.at(x - at.0, y - at.1));
                c = if c > f { c - f / 2 } else { 0 };
            }
            if let Some((m, outside)) = &self.shape {
                let k = u32::from(m.at(x, y));
                let k = if *outside { 255 - k } else { k };
                c = (c * k + 127) / 255;
            }
            let colour = match self.sung {
                Some((at, after)) if x >= at => after,
                _ => self.colour,
            };
            over(&mut row[(x - left) as usize * 4..][..4], colour, c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(w: u32, h: u32) -> View {
        View {
            film: Film {
                size: (w, h),
                hd: false,
            },
            picture: [0.0, 0.0, f64::from(w), f64::from(h)],
            seen: [0, 0, w as i32, h as i32],
            covered: 0.0,
            zoom: 1.0,
        }
    }

    fn ass(events: &[&str]) -> Ass {
        let lines: String = events
            .iter()
            .map(|e| format!("Dialogue: 0,0:00:00.00,0:00:05.00,Default,,0,0,0,,{e}\n"))
            .collect();
        let head = "[Script Info]\nPlayResX: 640\nPlayResY: 360\n[V4+ Styles]\n\
            Style: Default,Arial,24,&HFFFFFF,&HFF,&H0,&H0,0,0,0,0,100,100,0,0,1,2,0,2,10,10,10,1\n\
            [Events]\n";
        Ass::new(Script::read(&format!("{head}{lines}")), Vec::new())
    }

    /// 墨迹的外框：左、上、右、下。
    fn frame(p: &[Piece]) -> [i32; 4] {
        p.iter().fold([i32::MAX, i32::MAX, 0, 0], |a, p| {
            let (r, b) = (p.x + p.w as i32, p.y + p.h as i32);
            [a[0].min(p.x), a[1].min(p.y), a[2].max(r), a[3].max(b)]
        })
    }

    /// 音调单独写在字母后面的（老越南文字幕、苹果电脑存的），画出来和整个写的一样。
    #[test]
    fn accents_written_apart_look_the_same() {
        let v = view(1280, 720);
        let draw = |s: &str| {
            let p = ass(&[&format!(r"{{\fnGeorgia}}{s}")])
                .draw(1000, &v)
                .unwrap();
            (frame(&p), p.into_iter().map(|p| p.rgba.to_vec()).collect())
        };
        let whole: ([i32; 4], Vec<Vec<u8>>) = draw("Tiếng Việt が");
        assert!(whole == draw("Tie\u{302}\u{301}ng Vie\u{323}\u{302}t か\u{3099}"));
        assert!(whole == draw("Ti\u{ea}\u{301}ng Vi\u{ea}\u{323}t が"));
    }

    #[test]
    fn stands_where_told() {
        let v = view(1280, 720);
        // 画出来的方块，位置和大小都说得准。
        let a = ass(&[r"{\an7\pos(100,50)\bord0\p1}m 0 0 l 60 0 60 40 0 40"]);
        let p = a.draw(1000, &v).unwrap();
        assert_eq!(frame(&p), [200, 100, 320, 180]);
        assert_eq!(p[0].rgba[..4], [255, 255, 255, 255]);
        // 没有变就不重画；放完了是空的。
        assert!(a.draw(1500, &v).is_none());
        assert!(a.draw(6000, &v).unwrap().is_empty());
        // 对白在底下正中。
        let a = ass(&["Hello"]);
        let [l, t, r, b] = frame(&a.draw(0, &v).unwrap());
        assert!(
            (l + r - 1280).abs() < 12 && t > 600 && b <= 704,
            "{l} {t} {r} {b}"
        );
    }

    #[test]
    fn later_lines_give_way() {
        let v = view(1280, 720);
        let a = ass(&["First", "Second", r"{\an8}Top", r"{\an8}Under"]);
        let p = a.draw(0, &v).unwrap();
        assert_eq!(p.len(), 4, "互相不挨着");
        // 跳到中间，摆法也一样。
        let q = ass(&["First", "Second", r"{\an8}Top", r"{\an8}Under"]);
        assert_eq!(q.draw(3000, &v).unwrap(), p);
    }

    #[test]
    fn follows_the_picture_when_zoomed() {
        let sign = r"{\an7\pos(320,180)\bord0\p1}m 0 0 l 32 0 32 18 0 18";
        let a = ass(&[sign, "Words"]);
        let mut v = view(1280, 720);
        // 放大一倍，只看得见右下角。
        v.picture = [-1280.0, -720.0, 2560.0, 1440.0];
        let p = a.draw(0, &v).unwrap();
        assert!(p.iter().any(|p| (p.x, p.y, p.w, p.h) == (0, 0, 128, 72)));
        // 对白还在看得见的地方，大小照窗口。
        let words = p.iter().find(|p| p.y > 100).unwrap();
        assert!(words.y > 600 && words.h < 70);
        // 控件盖住了底下，往上让。
        v.covered = 200.0;
        let q = a.draw(0, &v).unwrap();
        let up = q.iter().find(|p| p.y > 100).unwrap();
        assert!(up.y + up.h as i32 <= 524);
    }

    #[test]
    fn old_colours_are_converted_for_hd() {
        let text = r"{\an7\pos(0,0)\bord0\1c&H0000FF&\p1}m 0 0 l 60 0 60 40 0 40";
        let mut v = view(640, 360);
        let px = |a: &Ass, v: &View| a.draw(0, v).unwrap()[0].rgba[..3].to_vec();
        assert_eq!(px(&ass(&[text]), &v), [255, 0, 0]);
        v.film.hd = true;
        assert_ne!(px(&ass(&[text]), &v), [255, 0, 0]);
    }

    /// 乱写的标记不能崩，也不能卡住。
    #[test]
    fn nonsense_is_survived() {
        let names = [
            "fs", "fscx", "fscy", "fsp", "bord", "xbord", "shad", "yshad", "blur", "be", "frx",
            "fry", "frz", "fax", "fay", "an", "a", "pos", "move", "org", "clip", "iclip", "t",
            "fad", "fade", "k", "kf", "ko", "kt", "p", "pbo", "r", "q", "fn", "b", "i", "u", "s",
            "c", "1a", "alpha", "fe", "fsc",
        ];
        let values = [
            "",
            "0",
            "-1",
            "1",
            "1e30",
            "-1e30",
            "99999999",
            "-99999999",
            "0.0001",
            "NaN",
            "inf",
            "(",
            "()",
            "(1)",
            "(1,2)",
            "(1,2,3)",
            "(1,2,3,4)",
            "(-1e9,1e9,1e9,-1e9)",
            "(1e300,0)",
            "(0,0,0,0,0,0)",
            "(0,500,3,\\fs1e9\\blur1e9)",
            "(m 0 0 l 1e9 0 1e9 1e9)",
            "(5,m 0 0 b 1 2 3 4 5 6 s 1 1 2 2 3 3 p 4 4 c)",
            "&HFFFFFFFFFF&",
            "&H-1&",
            "@Arial",
            "7",
            "300",
        ];
        // 够乱、每次又都一样的数。
        let mut seed = 12345u64;
        let mut next = |n: usize| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as usize % n
        };
        let v = view(640, 360);
        let mut slow = std::time::Duration::ZERO;
        for _ in 0..1500 {
            let mut e = String::new();
            for _ in 0..1 + next(3) {
                e.push('{');
                for _ in 0..next(6) {
                    e += "\\";
                    e += names[next(names.len())];
                    e += values[next(values.len())];
                }
                e += if next(8) == 0 { "" } else { "}" };
                e += [
                    "Text ",
                    "m 0 0 l 100 0 100 100",
                    r"a\N\Nb",
                    "字，字",
                    "مرحبا",
                    "",
                ][next(6)];
            }
            let from = std::time::Instant::now();
            let a = ass(&[&e]);
            for ms in [0, 700, 4999] {
                a.draw(ms, &v);
            }
            let took = from.elapsed();
            if took > slow {
                slow = took;
            }
        }
        // 第一次要翻一遍装了的字体，机器忙时更慢。
        assert!(slow.as_secs() < 5, "太慢了：{slow:?}");
    }
}
