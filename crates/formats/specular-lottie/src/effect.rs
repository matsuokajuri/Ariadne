//! Effects and layer styles: fills, tints, shadows, blurs and lines along masks.

use serde_json::Value;
use specular_drawpage::{Affine, BezPath, Filter, Op, Paint, Stroke};

use crate::prop::{Prop, Reader};
use crate::render::scale_of;
use crate::{Mask, colour01};

/// A blur's deviation for each unit of After Effects' measures.
const BLURRINESS: f64 = 0.3;
const SOFTNESS: f64 = 0.25;

#[derive(Clone, Debug)]
pub(crate) enum Effect {
    /// Everything in one colour.
    Fill { colour: Prop, opacity: Prop },
    /// By brightness, dark first; the amount in per cent.
    Tones { colours: Vec<Prop>, amount: Prop },
    Shadow {
        colour: Prop,
        /// Of `full`.
        opacity: Prop,
        full: f64,
        /// Degrees; 0 is `up` or to the right.
        angle: Prop,
        light: bool,
        distance: Prop,
        softness: Prop,
        by: f64,
        alone: Prop,
    },
    Blur {
        amount: Prop,
        /// 1 both ways, 2 across, 3 up and down.
        way: Prop,
    },
    /// Lines along the layer's masks.
    Stroke {
        mask: Prop,
        all: Prop,
        colour: Prop,
        size: Prop,
        opacity: Prop,
        start: Prop,
        end: Prop,
        /// 1 over the layer, 2 alone, 3 uncovering the layer.
        style: Prop,
    },
}

/// The effects of a layer; those that cannot be drawn are counted.
pub(crate) fn read(v: Option<&Value>, rd: &Reader) -> Vec<Effect> {
    let mut out = Vec::new();
    for e in v.and_then(Value::as_array).into_iter().flatten() {
        if e.get("en").and_then(Value::as_i64) == Some(0) {
            continue;
        }
        let ty = e.get("ty").and_then(Value::as_i64).unwrap_or(5);
        let p = |i: usize, d: &[f64]| rd.prop(e.pointer(&format!("/ef/{i}/v")), d);
        let name = e.get("mn").and_then(Value::as_str).unwrap_or("");
        let black = &[0.0, 0.0, 0.0, 1.0];
        out.push(match ty {
            20 => Effect::Tones {
                colours: vec![p(0, black), p(1, &[1.0; 4])],
                amount: p(2, &[100.0]),
            },
            21 => Effect::Fill {
                colour: p(2, black),
                opacity: p(6, &[1.0]),
            },
            22 => Effect::Stroke {
                mask: p(0, &[1.0]),
                all: p(1, &[0.0]),
                colour: p(3, &[1.0; 4]),
                size: p(4, &[2.0]),
                opacity: p(6, &[1.0]),
                start: p(7, &[0.0]),
                end: p(8, &[100.0]),
                style: p(10, &[1.0]),
            },
            23 => Effect::Tones {
                colours: vec![p(2, black), p(1, &[0.5, 0.5, 0.5, 1.0]), p(0, &[1.0; 4])],
                amount: Prop::Fixed(vec![100.0]),
            },
            25 => Effect::Shadow {
                colour: p(0, black),
                opacity: p(1, &[127.5]),
                full: 255.0,
                angle: p(2, &[135.0]),
                light: false,
                distance: p(3, &[5.0]),
                softness: p(4, &[0.0]),
                by: SOFTNESS,
                alone: p(5, &[0.0]),
            },
            29 => Effect::Blur {
                amount: p(0, &[0.0]),
                way: p(1, &[1.0]),
            },
            // What expressions read, and what is not switched on at all.
            5 if name.contains("Control") || name.starts_with("Pseudo/") || name.is_empty() => {
                continue;
            }
            _ => {
                rd.note("effects");
                continue;
            }
        });
    }
    out
}

/// The layer styles.
pub(crate) fn styles(v: Option<&Value>, rd: &Reader) -> Vec<Effect> {
    let mut out = Vec::new();
    for s in v.and_then(Value::as_array).into_iter().flatten() {
        if s.get("hd").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let p = |k: &str, d: &[f64]| rd.prop(s.get(k), d);
        let (angle, distance, d) = match s.get("ty").and_then(Value::as_i64) {
            Some(1) => (p("a", &[120.0]), p("d", &[5.0]), 0.0),
            // A glow lies all round.
            Some(3) => (Prop::Fixed(vec![0.0]), Prop::Fixed(vec![0.0]), 1.0),
            _ => {
                rd.note("layer styles");
                continue;
            }
        };
        out.push(Effect::Shadow {
            colour: p("c", &[d, d, d, 1.0]),
            opacity: p("o", &[75.0]),
            full: 100.0,
            angle,
            light: true,
            distance,
            softness: p("s", &[5.0]),
            by: 0.5,
            alone: Prop::Fixed(vec![0.0]),
        });
    }
    out
}

/// `body` after the effects; `m` is where the layer is.
pub(crate) fn apply(
    all: &[Effect],
    mut body: Vec<Op>,
    masks: &[Mask],
    m: Affine,
    t: f64,
) -> Vec<Op> {
    let k = scale_of(m);
    let within = |f: Filter, mut body: Vec<Op>| {
        body.insert(0, Op::PushFilter(f));
        body.push(Op::Pop);
        body
    };
    for e in all {
        body = match e {
            Effect::Fill { colour, opacity } => {
                let mut c = colour01(&colour.at(t));
                c[3] = 255;
                let amount = opacity.num(t).clamp(0.0, 1.0) as f32;
                within(
                    Filter::Tones {
                        colors: vec![c],
                        amount,
                    },
                    body,
                )
            }
            Effect::Tones { colours, amount } => within(
                Filter::Tones {
                    colors: colours.iter().map(|c| colour01(&c.at(t))).collect(),
                    amount: (amount.num(t) / 100.0).clamp(0.0, 1.0) as f32,
                },
                body,
            ),
            Effect::Blur { amount, way } => {
                let sd = (amount.num(t) * BLURRINESS * k).max(0.0);
                let way = way.num(t) as i32;
                within(
                    Filter::Blur {
                        x: if way == 3 { 0.0 } else { sd },
                        y: if way == 2 { 0.0 } else { sd },
                    },
                    body,
                )
            }
            Effect::Shadow {
                colour,
                opacity,
                full,
                angle,
                light,
                distance,
                softness,
                by,
                alone,
            } => {
                let mut c = colour01(&colour.at(t));
                c[3] = (opacity.num(t) / full * 255.0).round().clamp(0.0, 255.0) as u8;
                let d = distance.num(t);
                // Where the light comes from, measured from the right; or where the shadow
                // falls, from the top.
                let (x, y) = if *light {
                    let a = angle.num(t).to_radians();
                    (-a.cos() * d, a.sin() * d)
                } else {
                    let a = (angle.num(t) - 90.0).to_radians();
                    (a.cos() * d, a.sin() * d)
                };
                let v = m.as_coeffs();
                let (dx, dy) = (v[0] * x + v[2] * y, v[1] * x + v[3] * y);
                within(
                    Filter::Shadow {
                        dx,
                        dy,
                        blur: (softness.num(t) * by * k).max(0.0),
                        color: c,
                        alone: alone.num(t) != 0.0,
                    },
                    body,
                )
            }
            Effect::Stroke {
                mask,
                all,
                colour,
                size,
                opacity,
                start,
                end,
                style,
            } => {
                let one = (mask.num(t) as usize).saturating_sub(1);
                let take = |i: usize| all.num(t) == 1.0 || i == one;
                let mut path = BezPath::new();
                for (i, k) in masks.iter().enumerate() {
                    if take(i) {
                        let (a, b) = (start.num(t) / 100.0, end.num(t) / 100.0);
                        for p in crate::shape::part(&k.path.at(t), a, b) {
                            p.moved(m).draw(&mut path);
                        }
                    }
                }
                let style = style.num(t) as i32;
                let mut c = colour01(&colour.at(t));
                c[3] = (opacity.num(t).clamp(0.0, 1.0) * 255.0).round() as u8;
                let line = Op::Stroke {
                    path,
                    stroke: Stroke::new((size.num(t) * 2.0 * k).max(0.01)),
                    paint: Paint::Solid(c),
                };
                match style {
                    2 => vec![line],
                    3 => {
                        body.insert(
                            0,
                            Op::PushMask(Box::new(specular_drawpage::Mask {
                                ops: vec![line],
                                luminance: false,
                                inverted: false,
                            })),
                        );
                        body.push(Op::Pop);
                        body
                    }
                    _ => {
                        body.push(line);
                        body
                    }
                }
            }
        };
    }
    body
}
