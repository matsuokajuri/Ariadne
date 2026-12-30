//! One frame of an animation as a page: layers bottom to top, each through its parents'
//! transforms, its masks, effects, styles, matte and blend mode.

use std::cell::Cell;

use specular_drawpage::kurbo::{self, Vec2};
use specular_drawpage::{Affine, BezPath, Filter, Mask, Op, Page, Paint, Point, Stop, Stroke};

use crate::prop::Prop;
use crate::shape::{Shapes, placed, sheet};
use crate::{Animation, Content, Gradient, Layer, MAX_DEPTH, Transform, colour01, effect, text};

/// Most layers drawn for one frame, those of precompositions each time they are shown.
const MOST_LAYERS: u32 = 100_000;
/// A feather's deviation for each unit of it.
const FEATHER: f64 = 0.3;

/// A slant by `angle` along `axis`, degrees.
pub(crate) fn slant(angle: f64, axis: f64) -> Affine {
    let (sk, sa) = (angle.to_radians(), axis.to_radians());
    if sk.abs() < 1e-9 {
        return Affine::IDENTITY;
    }
    Affine::rotate(sa) * Affine::new([1.0, 0.0, (-sk).tan(), 1.0, 0.0, 0.0]) * Affine::rotate(-sa)
}

/// Where a transform puts its origin.
fn position(tr: &Transform, t: f64) -> Vec<f64> {
    match &tr.split {
        Some((x, y)) => vec![x.num(t), y.num(t)],
        None => tr.position.at(t),
    }
}

/// A transform's matrix and opacity at `t`.
pub(crate) fn matrix(tr: &Transform, t: f64) -> (Affine, f64) {
    let a = tr.anchor.at(t);
    let p = position(tr, t);
    let s = tr.scale.at(t);
    let g = |v: &[f64], i: usize, d: f64| v.get(i).copied().unwrap_or(d);
    let m = Affine::translate((g(&p, 0, 0.0), g(&p, 1, 0.0)))
        * Affine::rotate(tr.rotation.num(t).to_radians())
        * slant(tr.skew.num(t), tr.skew_axis.num(t))
        * Affine::scale_non_uniform(g(&s, 0, 100.0) / 100.0, g(&s, 1, 100.0) / 100.0)
        * Affine::translate((-g(&a, 0, 0.0), -g(&a, 1, 0.0)));
    (m, (tr.opacity.num(t) / 100.0).clamp(0.0, 1.0))
}

/// Rows of a matrix in space, the last one left out.
type Space = [[f64; 4]; 3];

fn times(a: &Space, b: &Space) -> Space {
    let mut out = [[0.0; 4]; 3];
    for (r, row) in out.iter_mut().enumerate() {
        for (c, v) in row.iter_mut().enumerate() {
            *v =
                (0..3).map(|k| a[r][k] * b[k][c]).sum::<f64>() + if c == 3 { a[r][3] } else { 0.0 };
        }
    }
    out
}

fn moved(x: f64, y: f64, z: f64) -> Space {
    [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, y], [0.0, 0.0, 1.0, z]]
}

/// A turn about an axis (0 x, 1 y, 2 z), degrees.
fn turned(axis: usize, angle: f64) -> Space {
    let (s, c) = angle.to_radians().sin_cos();
    let mut m = moved(0.0, 0.0, 0.0);
    let (i, j) = ((axis + 1) % 3, (axis + 2) % 3);
    m[i][i] = c;
    m[i][j] = -s;
    m[j][i] = s;
    m[j][j] = c;
    m
}

/// A plane matrix in space.
fn flat(m: Affine, z: f64) -> Space {
    let c = m.as_coeffs();
    [
        [c[0], c[2], 0.0, c[4]],
        [c[1], c[3], 0.0, c[5]],
        [0.0, 0.0, z, 0.0],
    ]
}

/// Which way a layer that follows its path goes, radians.
fn heading(l: &Layer, t: f64) -> f64 {
    if !l.orient {
        return 0.0;
    }
    let keys = match &l.transform.position {
        Prop::Keys(k) if l.transform.split.is_none() => k,
        _ => return 0.0,
    };
    let (first, last) = (keys[0].t, keys[keys.len() - 1].t);
    let near = 0.01;
    let t = t.min(last - near).max(first + near);
    let at = |t: f64| {
        let v = position(&l.transform, t);
        Vec2::new(
            v.first().copied().unwrap_or(0.0),
            v.get(1).copied().unwrap_or(0.0),
        )
    };
    let d = at(t + near) - at(t - near);
    if d.hypot2() > 0.0 { d.atan2() } else { 0.0 }
}

/// A layer's own matrix in space.
fn own_matrix(l: &Layer, t: f64) -> Space {
    let tr = &l.transform;
    let Some([rx, ry, or]) = &tr.space else {
        let m = matrix(tr, t).0;
        let turn = heading(l, t);
        if turn == 0.0 {
            return flat(m, 1.0);
        }
        let p = position(tr, t);
        let p = Vec2::new(
            p.first().copied().unwrap_or(0.0),
            p.get(1).copied().unwrap_or(0.0),
        );
        let about = Affine::translate(p) * Affine::rotate(turn) * Affine::translate(-p);
        return flat(about * m, 1.0);
    };
    let (a, p, s) = (tr.anchor.at(t), position(tr, t), tr.scale.at(t));
    let g = |v: &[f64], i: usize, d: f64| v.get(i).copied().unwrap_or(d);
    let or = or.at(t);
    let size = Affine::scale_non_uniform(g(&s, 0, 100.0) / 100.0, g(&s, 1, 100.0) / 100.0);
    [
        moved(g(&p, 0, 0.0), g(&p, 1, 0.0), g(&p, 2, 0.0)),
        turned(0, g(&or, 0, 0.0)),
        turned(1, g(&or, 1, 0.0)),
        turned(2, g(&or, 2, 0.0)),
        turned(0, rx.num(t)),
        turned(1, ry.num(t)),
        turned(2, tr.rotation.num(t) + heading(l, t).to_degrees()),
        flat(slant(tr.skew.num(t), tr.skew_axis.num(t)), 1.0),
        flat(size, g(&s, 2, 100.0) / 100.0),
    ]
    .iter()
    .chain([&moved(-g(&a, 0, 0.0), -g(&a, 1, 0.0), -g(&a, 2, 0.0))])
    .fold(moved(0.0, 0.0, 0.0), |m, n| times(&m, n))
}

/// A layer's matrix through its parents, seen from straight ahead.
fn layer_matrix(layers: &[Layer], l: &Layer, t: f64) -> Affine {
    // Layer properties are keyed in the composition's time; the layer's start time only
    // shifts what a precomposition shows.
    let mut m = own_matrix(l, t);
    let mut parent = l.parent;
    let mut hops = 0;
    while let Some(p) = parent.and_then(|n| layers.iter().find(|x| x.index == Some(n))) {
        m = times(&own_matrix(p, t), &m);
        parent = p.parent;
        hops += 1;
        if hops > 64 {
            break;
        }
    }
    Affine::new([m[0][0], m[1][0], m[0][1], m[1][1], m[0][3], m[1][3]])
}

/// The scale a matrix gives lengths (for line widths).
pub(crate) fn scale_of(m: Affine) -> f64 {
    m.determinant().abs().sqrt()
}

/// Whether a matrix makes things wider one way than the other, so that lines in it are.
pub(crate) fn uneven(m: Affine) -> bool {
    let c = m.as_coeffs();
    let (x, y) = (c[0].hypot(c[1]), c[2].hypot(c[3]));
    let square = (c[0] * c[2] + c[1] * c[3]).abs() <= 0.01 * x * y;
    let even = (x - y).abs() <= 0.01 * x.max(y) && square;
    !even && scale_of(m) > 1e-6 && m.determinant().is_finite()
}

/// A gradient in its own measure, `opacity` times as opaque.
pub(crate) fn gradient_paint(g: &Gradient, t: f64, opacity: f64) -> Paint {
    let v = g.stops.at(t);
    let n = g.count.min(v.len() / 4);
    let colours: Vec<(f64, [f64; 3])> = (0..n)
        .map(|k| {
            let s = &v[4 * k..4 * k + 4];
            (s[0], [s[1], s[2], s[3]])
        })
        .collect();
    // Opacities have places of their own after the colours.
    let alphas: Vec<(f64, f64)> = v[4 * n..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| (c[0], c[1]))
        .collect();
    let mut at: Vec<f64> = colours
        .iter()
        .map(|c| c.0)
        .chain(alphas.iter().map(|a| a.0))
        .collect();
    at.sort_by(f64::total_cmp);
    // Twice the same place is a hard edge.
    let hard = |o: f64| {
        colours.iter().filter(|c| c.0 == o).count() > 1
            || alphas.iter().filter(|a| a.0 == o).count() > 1
    };
    at.dedup();
    let mut stops = Vec::new();
    for o in at {
        for after in [false, true] {
            if after && !hard(o) {
                continue;
            }
            let c = along(&colours, o, after, |a, b, f| {
                [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * f)
            });
            let a = along(&alphas, o, after, |a, b, f| a + (b - a) * f).unwrap_or(1.0);
            let c = c.unwrap_or_default();
            let mut color = colour01(&[c[0], c[1], c[2], 1.0]);
            color[3] = (a * opacity * 255.0).round().clamp(0.0, 255.0) as u8;
            stops.push(Stop {
                offset: o as f32,
                color,
            });
        }
    }
    if stops.is_empty() {
        stops.push(Stop {
            offset: 0.0,
            color: [0, 0, 0, (opacity * 255.0).round().clamp(0.0, 255.0) as u8],
        });
    }
    let (s, e) = (g.start.point(t), g.end.point(t));
    if !g.radial {
        return Paint::Linear {
            start: s,
            end: e,
            stops,
        };
    }
    let transform = Affine::translate(s.to_vec2()) * Affine::scale(s.distance(e).max(1e-3));
    match &g.highlight {
        Some((h, a)) if h.num(t) != 0.0 => {
            let far = (h.num(t) / 100.0).clamp(-0.99, 0.99);
            let turn = (e - s).atan2() + a.num(t).to_radians();
            Paint::Focal {
                transform,
                focal: Point::new(turn.cos() * far, turn.sin() * far),
                stops,
            }
        }
        _ => Paint::Radial { transform, stops },
    }
}

/// The value at `o` between places with values; at a place that is there twice the first
/// one, or the last when `after`.
fn along<T: Copy>(v: &[(f64, T)], o: f64, after: bool, mix: impl Fn(T, T, f64) -> T) -> Option<T> {
    let exact = |v: &&(f64, T)| v.0 == o;
    let hit = if after {
        v.iter().rfind(exact)
    } else {
        v.iter().find(exact)
    };
    if let Some(h) = hit {
        return Some(h.1);
    }
    let i = v.iter().position(|v| v.0 > o).unwrap_or(v.len());
    if i == 0 || i == v.len() {
        return Some(v.get(i.min(v.len().checked_sub(1)?))?.1);
    }
    let (a, b) = (v[i - 1], v[i]);
    Some(mix(a.1, b.1, (o - a.0) / (b.0 - a.0)))
}

/// The frame `f` (in the animation's frame numbers) as a page.
pub fn frame_page(anim: &Animation, f: f64) -> Page {
    let mut page = Page::new("frame", (anim.width, anim.height));
    // What is behind it is not its own.
    page.background = [0; 4];
    let scene = Scene {
        anim,
        left: Cell::new(MOST_LAYERS),
    };
    scene.layers(&anim.layers, f, &mut page.ops, 0);
    page
}

struct Scene<'a> {
    anim: &'a Animation,
    left: Cell<u32>,
}

impl Scene<'_> {
    fn layers(&self, layers: &[Layer], t: f64, ops: &mut Vec<Op>, depth: usize) {
        for i in (0..layers.len()).rev() {
            if !layers[i].hidden && !layers[i].is_matte {
                self.layer(layers, i, t, ops, depth);
            }
        }
    }

    /// Draws layer `i`, whether or not it is a matte or hidden.
    fn layer(&self, layers: &[Layer], i: usize, t: f64, ops: &mut Vec<Op>, depth: usize) {
        let l = &layers[i];
        if depth > MAX_DEPTH || t < l.in_point || t >= l.out_point || self.left.get() == 0 {
            return;
        }
        self.left.set(self.left.get() - 1);
        let opacity = (l.transform.opacity.num(t) / 100.0).clamp(0.0, 1.0);
        if opacity <= 0.0 {
            return;
        }
        let m = layer_matrix(layers, l, t);
        let mut body = self.content(l, m, t, depth);
        if body.is_empty() && l.effects.is_empty() {
            return;
        }
        // From the inside out: masks, effects, styles, opacity, matte, blend mode.
        let masks = masked(l, m, t);
        if !masks.is_empty() {
            let ends = masks.len();
            body.splice(0..0, masks);
            body.extend((0..ends).map(|_| Op::Pop));
        }
        let body = effect::apply(&l.effects, body, &l.masks, m, t);
        let body = effect::apply(&l.styles, body, &l.masks, m, t);
        let mut pushes = 0;
        if let Some(b) = l.blend {
            ops.push(Op::PushBlend(b));
            pushes += 1;
        }
        // Track matte: the layer it names, or the one above.
        if l.matte > 0 {
            let named = |n: i64| layers.iter().position(|l| l.index == Some(n));
            let above = || i.checked_sub(1).filter(|&k| layers[k].is_matte);
            if let Some(k) = l.matte_by.map_or_else(above, named).filter(|&k| k != i) {
                let mut own = Vec::new();
                self.layer(layers, k, t, &mut own, depth + 1);
                ops.push(Op::PushMask(Box::new(Mask {
                    ops: own,
                    luminance: matches!(l.matte, 3 | 4),
                    inverted: matches!(l.matte, 2 | 4),
                })));
                pushes += 1;
            }
        }
        if opacity < 1.0 {
            ops.push(Op::PushOpacity(opacity as f32));
            pushes += 1;
        }
        ops.extend(body);
        ops.extend((0..pushes).map(|_| Op::Pop));
    }

    /// What a layer shows, where `m` puts it.
    fn content(&self, l: &Layer, m: Affine, t: f64, depth: usize) -> Vec<Op> {
        let mut body = Vec::new();
        match &l.content {
            Content::Shapes(items) => {
                let mut s = Shapes::default();
                s.read(items, m, 1.0, t, 0);
                s.emit(&mut body);
            }
            Content::Solid { colour, w, h } => body.push(Op::Fill {
                path: m * sheet(*w, *h),
                even_odd: false,
                paint: Paint::Solid(*colour),
            }),
            Content::Image(id) => {
                let Some(p) = self.anim.images.get(id) else {
                    return body;
                };
                let (iw, ih) = (f64::from(p.image.width), f64::from(p.image.height));
                let (w, h) = p.size.unwrap_or((iw, ih));
                let m = m * Affine::translate(p.at);
                // Fills its size, what is too much on two sides cut off.
                let k = (w / iw).max(h / ih);
                let (x, y) = ((w - iw * k) / 2.0, (h - ih * k) / 2.0);
                let cut = x < -0.01 * w || y < -0.01 * h;
                if cut {
                    body.push(Op::PushClip {
                        path: m * sheet(w, h),
                        even_odd: false,
                    });
                }
                body.push(Op::Image {
                    image: p.image.clone(),
                    transform: m * if cut {
                        Affine::translate((x, y)) * Affine::scale(k)
                    } else {
                        Affine::scale_non_uniform(w / iw, h / ih)
                    },
                    opacity: 1.0,
                });
                if cut {
                    body.push(Op::Pop);
                }
            }
            Content::Text(x) => text::draw(x, &self.anim.fonts, &l.masks, m, t, &mut body),
            Content::Precomp { id, w, h, remap } => {
                let at = match remap {
                    // At its very end the last frame stays.
                    Some(r) => match r.num(t) * self.anim.frame_rate {
                        v if v == l.out_point => v - 1.0,
                        v => v,
                    },
                    None => (t - l.start) / l.stretch,
                };
                let mut inner = Vec::new();
                if let Some(sub) = self.anim.precomps.get(id) {
                    self.layers(sub, at, &mut inner, depth + 1);
                } else if let Some(film) = self.anim.films.get(id)
                    && let Some(image) = film.at(at)
                {
                    let (x, y) = film.scale();
                    inner.push(Op::Image {
                        image,
                        transform: Affine::scale_non_uniform(x, y),
                        opacity: 1.0,
                    });
                }
                let inner = inner.into_iter().map(|o| carried(o, m));
                if *w > 0.0 && *h > 0.0 && !l.open {
                    body.push(Op::PushClip {
                        path: m * sheet(*w, *h),
                        even_odd: false,
                    });
                    body.extend(inner);
                    body.push(Op::Pop);
                } else {
                    body.extend(inner);
                }
            }
            Content::Null | Content::Unsupported => {}
        }
        body
    }
}

/// Moves a precomposition's op into its layer's space.
fn carried(o: Op, m: Affine) -> Op {
    match o {
        Op::Fill {
            path,
            even_odd,
            paint,
        } => Op::Fill {
            path: m * path,
            even_odd,
            paint: placed(paint, m),
        },
        Op::Stroke {
            path,
            stroke,
            paint,
        } => lined(path, stroke, m, placed(paint, m)),
        Op::Image {
            image,
            transform,
            opacity,
        } => Op::Image {
            image,
            transform: m * transform,
            opacity,
        },
        Op::PushClip { path, even_odd } => Op::PushClip {
            path: m * path,
            even_odd,
        },
        Op::PushMask(mut own) => {
            own.ops = own.ops.into_iter().map(|o| carried(o, m)).collect();
            Op::PushMask(own)
        }
        Op::PushFilter(Filter::Shadow {
            dx,
            dy,
            blur,
            color,
            alone,
        }) => {
            let c = m.as_coeffs();
            Op::PushFilter(Filter::Shadow {
                dx: c[0] * dx + c[2] * dy,
                dy: c[1] * dx + c[3] * dy,
                blur: blur * scale_of(m),
                color,
                alone,
            })
        }
        Op::PushFilter(f) => Op::PushFilter(f.scaled(scale_of(m))),
        o => o,
    }
}

/// A line drawn in the measure of `m` and placed there; `paint` is there already. Where `m`
/// is wider one way than the other its outline is filled.
pub(crate) fn lined(path: BezPath, mut stroke: Stroke, m: Affine, paint: Paint) -> Op {
    let k = scale_of(m);
    if uneven(m) {
        let edge = kurbo::stroke(path.iter(), &stroke, &kurbo::StrokeOpts::default(), 0.1 / k);
        return Op::Fill {
            path: m * edge,
            even_odd: false,
            paint,
        };
    }
    stroke.width = (stroke.width * k).max(0.01);
    stroke.dash_pattern.iter_mut().for_each(|d| *d *= k);
    stroke.dash_offset *= k;
    Op::Stroke {
        path: m * path,
        stroke,
        paint,
    }
}

/// More than any picture is wide.
const WIDE: f64 = 1e5;

fn everywhere() -> BezPath {
    Affine::translate((-WIDE, -WIDE)) * sheet(2.0 * WIDE, 2.0 * WIDE)
}

const WHITE: [u8; 4] = [255; 4];

fn white(path: BezPath, opacity: f64) -> Op {
    let mut c = WHITE;
    c[3] = (opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
    Op::Fill {
        path,
        even_odd: false,
        paint: Paint::Solid(c),
    }
}

/// `ops` seen only where `mask` is (or is not).
fn through(mask: Vec<Op>, inverted: bool, mut ops: Vec<Op>) -> Vec<Op> {
    ops.insert(
        0,
        Op::PushMask(Box::new(Mask {
            ops: mask,
            luminance: false,
            inverted,
        })),
    );
    ops.push(Op::Pop);
    ops
}

/// The layers to push for the masks of a layer: clips where every mask is hard, all or
/// nothing, and the first ones add; else one soft mask.
fn masked(l: &Layer, m: Affine, t: f64) -> Vec<Op> {
    let masks: Vec<_> = l.masks.iter().filter(|k| k.mode != 'n').collect();
    if masks.is_empty() {
        return Vec::new();
    }
    let hard = |k: &&&crate::Mask| {
        k.opacity.num(t) >= 100.0
            && k.expansion.num(t) == 0.0
            && k.feather.at(t).iter().all(|f| *f == 0.0)
            && matches!((k.mode, k.inverted), ('a', false) | ('s' | 'i', _))
    };
    let adds = masks.iter().take_while(|k| k.mode == 'a').count();
    let later = masks[adds..].iter().any(|k| k.mode == 'a');
    if masks.iter().filter(hard).count() == masks.len() && !later {
        let mut out = Vec::new();
        let mut all = BezPath::new();
        for k in &masks[..adds] {
            k.path.at(t).moved(m).draw(&mut all);
        }
        if adds > 0 {
            out.push(Op::PushClip {
                path: all,
                even_odd: false,
            });
        }
        for k in &masks[adds..] {
            let own = k.path.at(t).moved(m).path();
            let cut = (k.mode == 's') != k.inverted;
            let mut path = if cut { everywhere() } else { BezPath::new() };
            path.extend(own.elements().iter().copied());
            out.push(Op::PushClip {
                path,
                even_odd: cut,
            });
        }
        return out;
    }
    let k = scale_of(m);
    let shape = |s: &crate::Mask| -> Vec<Op> {
        let opacity = s.opacity.num(t) / 100.0;
        let path = s.path.at(t).moved(m).path();
        let wider = s.expansion.num(t) * k;
        let edge = |path: &BezPath| Op::Stroke {
            path: path.clone(),
            stroke: Stroke::new(wider.abs() * 2.0),
            paint: Paint::Solid(WHITE),
        };
        let mut ops = vec![white(path.clone(), 1.0)];
        if wider > 0.01 {
            ops.push(edge(&path));
        } else if wider < -0.01 {
            ops = through(vec![edge(&path)], true, ops);
        }
        let soft = s.feather.at(t);
        let sd = |i: usize| (soft.get(i).copied().unwrap_or(0.0) * FEATHER * k).max(0.0);
        if sd(0).max(sd(1)) > 0.0 {
            ops.insert(0, Op::PushFilter(Filter::Blur { x: sd(0), y: sd(1) }));
            ops.push(Op::Pop);
        }
        if s.inverted {
            ops = through(ops, true, vec![white(everywhere(), 1.0)]);
        }
        if opacity < 1.0 {
            ops.insert(0, Op::PushOpacity(opacity as f32));
            ops.push(Op::Pop);
        }
        ops
    };
    let mut sum: Vec<Op> = if masks[0].mode == 'a' {
        Vec::new()
    } else {
        vec![white(everywhere(), 1.0)]
    };
    for s in masks {
        let own = shape(s);
        sum = match s.mode {
            's' => through(own, true, sum),
            'i' | 'd' => through(own, false, sum),
            'f' => {
                let mut left = through(own.clone(), true, sum.clone());
                left.extend(through(sum, true, own));
                left
            }
            _ => {
                sum.extend(own);
                sum
            }
        };
    }
    vec![Op::PushMask(Box::new(Mask {
        ops: sum,
        luminance: false,
        inverted: false,
    }))]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(layers: &str, more: &str) -> Animation {
        let json = format!(
            r#"{{"v":"5.7.0","fr":10,"ip":0,"op":10,"w":100,"h":100,{more}"layers":[{layers}]}}"#
        );
        crate::open_json(json.as_bytes(), None, &|_| None).unwrap()
    }

    /// The colours of a frame at places of it.
    fn seen(a: &Animation, f: f64, at: &[(u32, u32)]) -> Vec<[u8; 3]> {
        let req = specular_drawpage::RenderRequest {
            scale_x: 1.0,
            scale_y: 1.0,
            x: 0,
            y: 0,
            width: 100,
            height: 100,
        };
        let px = specular_drawpage::render(&frame_page(a, f), req, &|| false).unwrap();
        at.iter()
            .map(|(x, y)| {
                let i = ((y * 100 + x) * 4) as usize;
                [px[i], px[i + 1], px[i + 2]]
            })
            .collect()
    }

    const RED: [u8; 3] = [255, 0, 0];
    const NONE: [u8; 3] = [255; 3];

    fn shapes(items: &str) -> Animation {
        open(
            &format!(r#"{{"ty":4,"ind":1,"ip":0,"op":10,"ks":{{}},"shapes":[{items}]}}"#),
            "",
        )
    }

    const FILL: &str = r#"{"ty":"fl","c":{"k":[1,0,0,1]},"o":{"k":100}}"#;

    fn rect(x: i32, y: i32, w: i32, h: i32) -> String {
        format!(r#"{{"ty":"rc","p":{{"k":[{x},{y}]}},"s":{{"k":[{w},{h}]}},"r":{{"k":0}}}}"#)
    }

    /// A trimmed circle begins at its top and goes clockwise; one drawn backwards does not.
    #[test]
    fn trims_begin_at_the_top() {
        let of = |d: u8| {
            shapes(&format!(
                r#"{{"ty":"el","d":{d},"p":{{"k":[50,50]}},"s":{{"k":[80,80]}}}},{{"ty":"tm","s":{{"k":0}},"e":{{"k":25}},"o":{{"k":0}}}},
                {{"ty":"st","lc":1,"c":{{"k":[1,0,0,1]}},"o":{{"k":100}},"w":{{"k":10}}}}"#
            ))
        };
        // Half way to the right and half way to the left of the top.
        let at = [(78, 22), (22, 22)];
        assert_eq!(seen(&of(1), 0.0, &at), [RED, NONE]);
        assert_eq!(seen(&of(3), 0.0, &at), [NONE, RED]);
    }

    /// Trims of several paths one after the other take the first one first.
    #[test]
    fn trims_run_on() {
        let line = |y: i32| {
            format!(
                r#"{{"ty":"sh","ks":{{"k":{{"c":false,"v":[[0,{y}],[100,{y}]],"i":[[0,0],[0,0]],"o":[[0,0],[0,0]]}}}}}}"#
            )
        };
        let of = |m: u8| {
            shapes(&format!(
                r#"{},{},{{"ty":"tm","m":{m},"s":{{"k":0}},"e":{{"k":75}},"o":{{"k":0}}}},{{"ty":"st","lc":1,"c":{{"k":[1,0,0,1]}},"o":{{"k":100}},"w":{{"k":10}}}}"#,
                line(20),
                line(80)
            ))
        };
        let at = [(90, 20), (40, 80), (60, 80), (90, 80)];
        assert_eq!(seen(&of(1), 0.0, &at), [NONE, RED, RED, NONE]);
        assert_eq!(seen(&of(2), 0.0, &at), [RED, RED, NONE, NONE]);
    }

    #[test]
    fn repeaters_copy_what_is_before_them() {
        let a = shapes(&format!(
            r#"{},{FILL},{{"ty":"rp","c":{{"k":3}},"o":{{"k":0}},"m":1,"tr":{{"p":{{"k":[30,0]}},"a":{{"k":[0,0]}},"s":{{"k":[100,100]}},"r":{{"k":0}},"so":{{"k":100}},"eo":{{"k":0}}}}}}"#,
            rect(15, 50, 20, 20)
        ));
        let v = seen(&a, 0.0, &[(15, 50), (30, 50), (45, 50), (75, 50), (95, 50)]);
        assert_eq!((v[0], v[1], v[4]), (RED, NONE, NONE));
        // Each one paler than the one before.
        assert!(v[2][1] > 60 && v[3][1] > v[2][1] && v[3][1] < 250, "{v:?}");
    }

    #[test]
    fn paths_are_merged() {
        let of = |mm: u8| {
            shapes(&format!(
                r#"{},{},{{"ty":"mm","mm":{mm}}},{FILL}"#,
                rect(40, 50, 40, 40),
                rect(60, 50, 40, 40)
            ))
        };
        let at = [(30, 50), (50, 50), (70, 50)];
        assert_eq!(seen(&of(2), 0.0, &at), [RED, RED, RED]);
        assert_eq!(seen(&of(3), 0.0, &at), [RED, NONE, NONE]);
        assert_eq!(seen(&of(4), 0.0, &at), [NONE, RED, NONE]);
        assert_eq!(seen(&of(5), 0.0, &at), [RED, NONE, RED]);
    }

    #[test]
    fn corners_and_edges_change() {
        let of = |what: &str| shapes(&format!("{},{what},{FILL}", rect(50, 50, 60, 60)));
        let corner = [(22, 22), (50, 22)];
        let round = of(r#"{"ty":"rd","r":{"k":20}}"#);
        assert_eq!(seen(&round, 0.0, &corner), [NONE, RED]);
        let wide = of(r#"{"ty":"op","a":{"k":10},"lj":1,"ml":{"k":4}}"#);
        assert_eq!(seen(&wide, 0.0, &[(12, 12), (8, 50)]), [RED, NONE]);
        let slim = of(r#"{"ty":"op","a":{"k":-10},"lj":1,"ml":{"k":4}}"#);
        assert_eq!(seen(&slim, 0.0, &[(25, 50), (35, 50)]), [NONE, RED]);
        // Inwards at the corners, outwards at the sides.
        let bent = of(r#"{"ty":"pb","a":{"k":40}}"#);
        assert_eq!(seen(&bent, 0.0, &[(22, 22), (50, 16)]), [NONE, RED]);
        let teeth = of(r#"{"ty":"zz","r":{"k":3},"s":{"k":8},"pt":{"k":1}}"#);
        assert_ne!(
            seen(&teeth, 0.0, &[(50, 16)]),
            seen(&teeth, 0.0, &[(65, 16)])
        );
        assert!(
            !seen(
                &of(r#"{"ty":"tw","a":{"k":90},"c":{"k":[50,50]}}"#),
                0.0,
                &corner
            )
            .is_empty()
        );
    }

    /// Opacities between the colours of a gradient, and a hard edge.
    #[test]
    fn gradients_have_their_own_opacities() {
        let g = |k: &str, n: u8| {
            shapes(&format!(
                r#"{},{{"ty":"gf","t":1,"s":{{"k":[0,0]}},"e":{{"k":[100,0]}},"o":{{"k":100}},"g":{{"p":{n},"k":{{"k":{k}}}}}}}"#,
                rect(50, 50, 100, 100)
            ))
        };
        let v = seen(
            &g("[0,1,0,0, 1,1,0,0, 0,1, 0.5,0, 1,1]", 2),
            0.0,
            &[(1, 50), (50, 50)],
        );
        assert!(v[0][1] < 12 && v[1][1] > 245, "{v:?}");
        let v = seen(
            &g("[0,1,0,0, 0.5,1,0,0, 0.5,0,0,1, 1,0,0,1]", 4),
            0.0,
            &[(48, 50), (52, 50)],
        );
        assert_eq!(v, [RED, [0, 0, 255]]);
    }

    fn solid(more: &str) -> String {
        format!(
            r##"{{"ty":1,"ind":1,"sc":"#ff0000","sw":100,"sh":100,"ip":0,"op":10,"ks":{{}}{more}}}"##
        )
    }

    const LEFT_HALF: &str = r#""pt":{"k":{"c":true,"v":[[0,0],[50,0],[50,100],[0,100]],"i":[[0,0],[0,0],[0,0],[0,0]],"o":[[0,0],[0,0],[0,0],[0,0]]}}"#;

    #[test]
    fn masks_are_soft() {
        let of = |more: &str| {
            open(
                &solid(&format!(r#","masksProperties":[{{{more},{LEFT_HALF}}}]"#)),
                "",
            )
        };
        let at = [(25, 50), (75, 50)];
        assert_eq!(
            seen(&of(r#""mode":"a","o":{"k":100}"#), 0.0, &at),
            [RED, NONE]
        );
        assert_eq!(
            seen(&of(r#""mode":"s","o":{"k":100}"#), 0.0, &at),
            [NONE, RED]
        );
        let v = seen(&of(r#""mode":"a","o":{"k":50}"#), 0.0, &at);
        assert!(v[0][1].abs_diff(128) < 3 && v[1] == NONE, "{v:?}");
        let v = seen(&of(r#""mode":"a","inv":true,"o":{"k":50}"#), 0.0, &at);
        assert!(v[1][1].abs_diff(128) < 3 && v[0] == NONE, "{v:?}");
        let v = seen(
            &of(r#""mode":"a","o":{"k":100},"x":{"k":30}"#),
            0.0,
            &[(75, 50), (85, 50)],
        );
        assert_eq!(v, [RED, NONE]);
        let v = seen(
            &of(r#""mode":"a","o":{"k":100},"f":{"k":[30,30]}"#),
            0.0,
            &[(20, 50), (50, 50), (80, 50)],
        );
        assert!(
            v[0][1] < 3 && v[1][1].abs_diff(128) < 12 && v[2][1] > 252,
            "{v:?}"
        );
    }

    #[test]
    fn effects_change_the_layer() {
        let fx = |ty: u8, values: &[&str]| {
            let v: Vec<String> = values
                .iter()
                .map(|v| format!(r#"{{"v":{{"k":{v}}}}}"#))
                .collect();
            format!(r#","ef":[{{"ty":{ty},"en":1,"ef":[{}]}}]"#, v.join(","))
        };
        let blue = open(
            &solid(&fx(21, &["0", "0", "[0,0,1,1]", "0", "0", "0", "1"])),
            "",
        );
        assert_eq!(seen(&blue, 0.0, &[(50, 50)]), [[0, 0, 255]]);
        // A shadow straight down, ten away.
        let small = |fx: &str| {
            open(
                &format!(
                    r##"{{"ty":1,"ind":1,"sc":"#ff0000","sw":40,"sh":40,"ip":0,"op":10,"ks":{{"p":{{"k":[30,20]}}}}{fx}}}"##
                ),
                "",
            )
        };
        let shade = small(&fx(25, &["[0,0,0,1]", "255", "180", "10", "0", "0"]));
        assert_eq!(
            seen(&shade, 0.0, &[(50, 50), (50, 65), (50, 75)]),
            [RED, [0; 3], NONE]
        );
        let soft = small(&fx(29, &["20", "1", "0"]));
        let v = seen(&soft, 0.0, &[(50, 40), (30, 40), (22, 40)]);
        assert!(
            v[0][1] < 8 && v[1][1].abs_diff(128) < 12 && v[2][1] > 150,
            "{v:?}"
        );
        assert!(soft.not_drawn.is_empty(), "{:?}", soft.not_drawn);
        let other = small(
            r#","ef":[{"ty":26,"en":1,"ef":[]},{"ty":5,"mn":"ADBE Slider Control","ef":[]}]"#,
        );
        assert_eq!(other.not_drawn, ["effects"]);
    }

    /// A layer turned about the vertical is narrower; a parent's turn counts too.
    #[test]
    fn layers_turn_in_space() {
        let a = open(
            r##"{"ty":1,"ind":1,"parent":2,"sc":"#ff0000","sw":80,"sh":80,"ip":0,"op":10,"ks":{"a":{"k":[40,40,0]},"p":{"k":[0,0,0]},"ry":{"k":0},"rx":{"k":0},"rz":{"k":0},"or":{"k":[0,0,0]}}},
               {"ty":3,"ind":2,"ip":0,"op":10,"ks":{"a":{"k":[0,0,0]},"p":{"k":[50,50,0]},"ry":{"k":60},"rx":{"k":0},"rz":{"k":0},"or":{"k":[0,0,0]}}}"##,
            "",
        );
        assert_eq!(
            seen(&a, 0.0, &[(50, 50), (35, 50), (25, 50), (50, 15)]),
            [RED, RED, NONE, RED]
        );
    }

    /// Text from the file's own letters, letters coming in one after the other.
    #[test]
    fn text_comes_in_letter_by_letter() {
        let more = r##""fonts":{"list":[{"fName":"F-R","fFamily":"F","fStyle":"Regular","ascent":75}]},
            "chars":[{"ch":"I","size":20,"style":"Regular","w":100,"fFamily":"F","data":{"shapes":[{"ty":"gr","it":[{"ty":"sh","ks":{"k":{"c":true,"v":[[0,-100],[100,-100],[100,0],[0,0]],"i":[[0,0],[0,0],[0,0],[0,0]],"o":[[0,0],[0,0],[0,0],[0,0]]}}}]}]}}],"##;
        let a = open(
            r##"{"ty":5,"ind":1,"ip":0,"op":10,"ks":{"p":{"k":[50,60]}},"t":{"d":{"k":[{"t":0,"s":{"s":20,"f":"F-R","t":"III","j":2,"tr":0,"lh":24,"ls":0,"fc":[1,0,0]}},{"t":8,"s":{"s":20,"f":"F-R","t":"I","j":0,"tr":0,"lh":24,"ls":0,"fc":[1,0,0]}}]},
               "p":{},"m":{"g":1,"a":{"k":[0,0]}},"a":[{"s":{"t":0,"b":1,"sh":1,"r":1,"s":{"a":1,"k":[{"t":0,"s":[0],"o":{"x":0,"y":0},"i":{"x":1,"y":1}},{"t":6,"s":[100]}]},"e":{"k":100},"a":{"k":100}},"a":{"o":{"k":0}}}]}}"##,
            more,
        );
        let at = [(30, 50), (50, 50), (70, 50), (30, 70)];
        assert_eq!(seen(&a, 0.0, &at), [NONE; 4]);
        assert_eq!(seen(&a, 2.0, &at), [RED, NONE, NONE, NONE]);
        assert_eq!(seen(&a, 6.0, &at), [RED, RED, RED, NONE]);
        // The next text, from the left.
        assert_eq!(seen(&a, 8.0, &[(30, 50), (60, 50)]), [NONE, RED]);
        assert!(a.not_drawn.is_empty(), "{:?}", a.not_drawn);
    }

    /// A key that comes round again, a slot, and an expression too much for us.
    #[test]
    fn expressions_and_slots() {
        let a = open(
            r##"{"ty":4,"ind":1,"ip":0,"op":10,"ks":{"p":{"a":1,"x":"var $bm_rt;\n$bm_rt = loopOut('cycle');","k":[{"t":0,"s":[0,50],"o":{"x":0,"y":0},"i":{"x":1,"y":1}},{"t":4,"s":[100,50]}]},"r":{"k":0,"x":"thisComp.layer('b').transform.rotation"}},
               "shapes":[{"ty":"rc","p":{"k":[0,0]},"s":{"k":[10,10]},"r":{"k":0}},{"ty":"fl","c":{"sid":"main"},"o":{"k":100}}]}"##,
            r#""slots":{"main":{"p":{"a":0,"k":[1,0,0,1]}}},"#,
        );
        assert_eq!(seen(&a, 6.0, &[(50, 50), (0, 50)]), [RED, NONE]);
        assert_eq!(a.not_drawn, ["expressions"]);
    }

    /// Lines in a layer stretched one way are wider that way.
    #[test]
    fn lines_stretch_with_their_layer() {
        let a = open(
            r##"{"ty":4,"ind":1,"ip":0,"op":10,"ks":{"p":{"k":[50,50]},"s":{"k":[400,100]}},"shapes":[{"ty":"rc","p":{"k":[0,0]},"s":{"k":[12,60]},"r":{"k":0}},{"ty":"st","c":{"k":[1,0,0,1]},"o":{"k":100},"w":{"k":4}}]}"##,
            "",
        );
        assert_eq!(
            seen(&a, 0.0, &[(20, 50), (31, 50), (50, 21), (50, 25)]),
            [RED, RED, RED, NONE]
        );
    }

    #[test]
    fn the_square_turns() {
        let a = crate::open_json(crate::tests::SQUARE.as_bytes(), None, &|_| None).unwrap();
        let box_at = |f: f64| {
            let p = frame_page(&a, f);
            match &p.ops[0] {
                Op::Fill { path, .. } => kurbo::Shape::bounding_box(path),
                o => panic!("{o:?}"),
            }
        };
        let b0 = box_at(0.0);
        assert!((b0.width() - 40.0).abs() < 1e-6);
        // At 45° the square's box is √2 wider.
        let b = box_at(15.0);
        assert!((b.width() - 40.0 * 2f64.sqrt()).abs() < 0.5, "{b:?}");
    }

    /// A layer's matte is the one above it or the one it names, and lets nothing through
    /// when it is not there.
    #[test]
    fn mattes_mask_softly() {
        let json = r##"{"v":"5.7.0","fr":10,"ip":0,"op":10,"w":100,"h":100,"assets":[],"layers":[
            {"ty":1,"ind":1,"td":1,"sc":"#808080","sw":50,"sh":100,"ip":0,"op":5,"ks":{}},
            {"ty":1,"ind":2,"tt":3,"sc":"#000000","sw":100,"sh":100,"ip":0,"op":10,"ks":{}},
            {"ty":1,"ind":3,"tt":2,"tp":1,"bm":1,"sc":"#ff0000","sw":100,"sh":100,"ip":0,"op":10,"ks":{}}]}"##;
        let a = crate::open_json(json.as_bytes(), None, &|_| None).unwrap();
        let dots = |f: f64| {
            let req = specular_drawpage::RenderRequest {
                scale_x: 1.0,
                scale_y: 1.0,
                x: 0,
                y: 0,
                width: 100,
                height: 100,
            };
            let b = specular_drawpage::render(&frame_page(&a, f), req, &|| false).unwrap();
            [25, 75].map(|x| [b[(5000 + x) * 4], b[(5000 + x) * 4 + 1]])
        };
        let [l, r] = dots(0.0);
        // Half black over white on the left, where the red is cut out.
        assert!(
            l[0].abs_diff(127) < 4 && l[0] == l[1] && r == [255, 0],
            "{l:?} {r:?}"
        );
        assert_eq!(dots(7.0), [[255, 0]; 2]);
    }
}
