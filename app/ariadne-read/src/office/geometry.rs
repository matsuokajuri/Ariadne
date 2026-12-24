//! 形状的轮廓：Office 里预先定好的那些（箭头、标注、流程图……）和自己画的。

use std::collections::HashMap;
use std::fmt::Write;

use super::xml::{El, number};

/// 一条轮廓怎么填色。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tone {
    Plain,
    Empty,
    /// 比原来亮（正）或暗（负）多少。
    Shade(f64),
}

#[derive(Clone, Debug)]
pub struct Piece {
    pub d: String,
    pub tone: Tone,
    pub stroke: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Outline {
    pub pieces: Vec<Piece>,
    /// 文字放在哪儿：左、上、右、下离边框多远。
    pub text: [f64; 4],
}

/// 一边画一边记着笔在哪儿。
#[derive(Default)]
struct Pen {
    d: String,
    x: f64,
    y: f64,
}

fn n(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

impl Pen {
    fn m(&mut self, x: f64, y: f64) -> &mut Self {
        let _ = write!(self.d, "M{} {}", n(x), n(y));
        (self.x, self.y) = (x, y);
        self
    }
    fn l(&mut self, x: f64, y: f64) -> &mut Self {
        let _ = write!(self.d, "L{} {}", n(x), n(y));
        (self.x, self.y) = (x, y);
        self
    }
    fn c(&mut self, a: (f64, f64), b: (f64, f64), p: (f64, f64)) -> &mut Self {
        let _ = write!(
            self.d,
            "C{} {} {} {} {} {}",
            n(a.0),
            n(a.1),
            n(b.0),
            n(b.1),
            n(p.0),
            n(p.1)
        );
        (self.x, self.y) = p;
        self
    }
    fn q(&mut self, a: (f64, f64), p: (f64, f64)) -> &mut Self {
        let _ = write!(self.d, "Q{} {} {} {}", n(a.0), n(a.1), n(p.0), n(p.1));
        (self.x, self.y) = p;
        self
    }
    /// 椭圆弧：半径、起始角、转过的角（度，顺时针为正）。
    fn arc(&mut self, rx: f64, ry: f64, from: f64, sweep: f64) -> &mut Self {
        if rx <= 0.0 || ry <= 0.0 || sweep == 0.0 {
            return self;
        }
        // 角度是按没压扁的圆量的，换成参数角。
        let t = |deg: f64| {
            let a = deg.to_radians();
            (a.sin() * rx).atan2(a.cos() * ry)
        };
        let a = t(from);
        let (cx, cy) = (self.x - rx * a.cos(), self.y - ry * a.sin());
        // 分成不超过四分之一圈的几段，绕满一圈也不会退化。
        let steps = (sweep.abs() / 90.0).ceil().max(1.0) as i32;
        for i in 1..=steps {
            let b = t(from + sweep * f64::from(i) / f64::from(steps));
            let (x, y) = (cx + rx * b.cos(), cy + ry * b.sin());
            let _ = write!(
                self.d,
                "A{} {} 0 0 {} {} {}",
                n(rx),
                n(ry),
                i32::from(sweep > 0.0),
                n(x),
                n(y)
            );
            (self.x, self.y) = (x, y);
        }
        self
    }
    fn z(&mut self) -> &mut Self {
        self.d.push('Z');
        self
    }
    fn many(&mut self, p: &[(f64, f64)]) -> &mut Self {
        for (i, &(x, y)) in p.iter().enumerate() {
            if i == 0 {
                self.m(x, y)
            } else {
                self.l(x, y)
            };
        }
        self
    }
}

fn whole(f: impl FnOnce(&mut Pen)) -> Outline {
    of(&[Tone::Plain], [f])
}

fn of<const N: usize>(tones: &[Tone], draw: [impl FnOnce(&mut Pen); N]) -> Outline {
    let mut o = Outline::default();
    for (f, &tone) in draw.into_iter().zip(tones) {
        o.add(tone, true, f);
    }
    o
}

impl Outline {
    fn add(&mut self, tone: Tone, stroke: bool, f: impl FnOnce(&mut Pen)) -> &mut Self {
        let mut p = Pen::default();
        f(&mut p);
        self.pieces.push(Piece {
            d: p.d,
            tone,
            stroke,
        });
        self
    }

    fn inset(mut self, l: f64, t: f64, r: f64, b: f64) -> Outline {
        self.text = [l.max(0.0), t.max(0.0), r.max(0.0), b.max(0.0)];
        self
    }
}

fn polygon(p: &[(f64, f64)]) -> Outline {
    whole(|d| {
        d.many(p).z();
    })
}

/// 正多边形、星形：角在外圈，`inner` 是内圈的比例（没有就是多边形）。
fn star(w: f64, h: f64, points: u32, inner: Option<f64>, start: f64) -> Outline {
    let steps = if inner.is_some() { points * 2 } else { points };
    let v: Vec<(f64, f64)> = (0..steps)
        .map(|i| {
            let a = (start + 360.0 * f64::from(i) / f64::from(steps)).to_radians();
            let r = if i % 2 == 1 {
                inner.unwrap_or(1.0)
            } else {
                1.0
            };
            (w / 2.0 * (1.0 + r * a.cos()), h / 2.0 * (1.0 + r * a.sin()))
        })
        .collect();
    polygon(&v)
}

/// 把轮廓撑满 `w` × `h`（五角星这类的下边本来碰不到框）。
fn stretch(v: Vec<(f64, f64)>, w: f64, h: f64) -> Outline {
    let (mut a, mut b) = ((f64::MAX, f64::MAX), (f64::MIN, f64::MIN));
    for &(x, y) in &v {
        a = (a.0.min(x), a.1.min(y));
        b = (b.0.max(x), b.1.max(y));
    }
    let k = (w / (b.0 - a.0).max(1e-9), h / (b.1 - a.1).max(1e-9));
    polygon(
        &v.iter()
            .map(|&(x, y)| ((x - a.0) * k.0, (y - a.1) * k.1))
            .collect::<Vec<_>>(),
    )
}

fn round_rect(d: &mut Pen, x: f64, y: f64, w: f64, h: f64, r: [f64; 4]) {
    d.m(x, y + r[0]).arc(r[0], r[0], 180.0, 90.0);
    d.l(x + w - r[1], y).arc(r[1], r[1], 270.0, 90.0);
    d.l(x + w, y + h - r[2]).arc(r[2], r[2], 0.0, 90.0);
    d.l(x + r[3], y + h).arc(r[3], r[3], 90.0, 90.0).z();
}

fn ellipse(d: &mut Pen, cx: f64, cy: f64, rx: f64, ry: f64) {
    d.m(cx - rx, cy).arc(rx, ry, 180.0, 360.0).z();
}

/// 调整量：`avLst` 里给的，没有就用默认的。
pub type Adjust = HashMap<String, f64>;

/// 预设形状 `name`，画在 `w` × `h` 里；不认识的当矩形。
pub fn preset(name: &str, w: f64, h: f64, adjust: &Adjust) -> Outline {
    let get = |k: &str, d: f64| adjust.get(k).copied().unwrap_or(d);
    let a1 = |d: f64| {
        adjust
            .get("adj")
            .or_else(|| adjust.get("adj1"))
            .copied()
            .unwrap_or(d)
            / 100_000.0
    };
    let a2 = |d: f64| get("adj2", d) / 100_000.0;
    let a3 = |d: f64| get("adj3", d) / 100_000.0;
    let a4 = |d: f64| get("adj4", d) / 100_000.0;
    let ss = w.min(h);
    let (cx, cy) = (w / 2.0, h / 2.0);
    // 图案朝右的箭头，转成别的方向。
    let turned = |o: Outline, how: &str| turn(o, w, h, how);
    match name {
        "ellipse" | "flowChartConnector" => {
            let k = 0.146_45;
            whole(|d| ellipse(d, cx, cy, cx, cy)).inset(w * k, h * k, w * k, h * k)
        }
        "roundRect" | "flowChartAlternateProcess" => {
            let r = ss * a1(16667.0).clamp(0.0, 0.5);
            let i = r * 0.292_89;
            whole(|d| round_rect(d, 0.0, 0.0, w, h, [r; 4])).inset(i, i, i, i)
        }
        "round1Rect" => {
            let r = ss * a1(16667.0).clamp(0.0, 0.5);
            whole(|d| round_rect(d, 0.0, 0.0, w, h, [0.0, r, 0.0, 0.0]))
        }
        "round2SameRect" => {
            let (r, q) = (
                ss * a1(16667.0).clamp(0.0, 0.5),
                ss * a2(0.0).clamp(0.0, 0.5),
            );
            whole(|d| round_rect(d, 0.0, 0.0, w, h, [r, r, q, q]))
        }
        "round2DiagRect" => {
            let (r, q) = (
                ss * a1(16667.0).clamp(0.0, 0.5),
                ss * a2(0.0).clamp(0.0, 0.5),
            );
            whole(|d| round_rect(d, 0.0, 0.0, w, h, [r, q, r, q]))
        }
        "flowChartTerminator" => whole(|d| {
            let (rx, ry) = (w * 3475.0 / 21600.0, cy);
            d.m(rx, 0.0)
                .l(w - rx, 0.0)
                .arc(rx, ry, 270.0, 180.0)
                .l(rx, h)
                .arc(rx, ry, 90.0, 180.0)
                .z();
        })
        .inset(w * 0.05, h * 0.146, w * 0.05, h * 0.146),
        "snip1Rect" => {
            let s = ss * a1(16667.0).clamp(0.0, 0.5);
            polygon(&[(0.0, 0.0), (w - s, 0.0), (w, s), (w, h), (0.0, h)])
        }
        "snip2SameRect" => {
            let (s, t) = (
                ss * a1(16667.0).clamp(0.0, 0.5),
                ss * a2(0.0).clamp(0.0, 0.5),
            );
            polygon(&[
                (s, 0.0),
                (w - s, 0.0),
                (w, s),
                (w, h - t),
                (w - t, h),
                (t, h),
                (0.0, h - t),
                (0.0, s),
            ])
        }
        "snip2DiagRect" => {
            let (s, t) = (
                ss * a1(0.0).clamp(0.0, 0.5),
                ss * a2(16667.0).clamp(0.0, 0.5),
            );
            polygon(&[
                (s, 0.0),
                (w - t, 0.0),
                (w, t),
                (w, h - s),
                (w - s, h),
                (t, h),
                (0.0, h - t),
                (0.0, s),
            ])
        }
        "snipRoundRect" => {
            let (r, s) = (
                ss * a1(16667.0).clamp(0.0, 0.5),
                ss * a2(16667.0).clamp(0.0, 0.5),
            );
            whole(|d| {
                d.m(0.0, r)
                    .arc(r, r, 180.0, 90.0)
                    .l(w - s, 0.0)
                    .l(w, s)
                    .l(w, h)
                    .l(0.0, h)
                    .z();
            })
        }
        "triangle" | "flowChartExtract" => {
            let x = w * if name == "triangle" {
                a1(50000.0).clamp(0.0, 1.0)
            } else {
                0.5
            };
            polygon(&[(0.0, h), (x, 0.0), (w, h)]).inset(x / 2.0, cy, (w - x) / 2.0, 0.0)
        }
        "flowChartMerge" => {
            polygon(&[(0.0, 0.0), (w, 0.0), (cx, h)]).inset(w / 4.0, 0.0, w / 4.0, cy)
        }
        "rtTriangle" => polygon(&[(0.0, h), (0.0, 0.0), (w, h)]).inset(
            w / 12.0,
            h * 7.0 / 12.0,
            w * 5.0 / 12.0,
            h / 12.0,
        ),
        "diamond" | "flowChartDecision" => polygon(&[(0.0, cy), (cx, 0.0), (w, cy), (cx, h)])
            .inset(w / 4.0, h / 4.0, w / 4.0, h / 4.0),
        "parallelogram" | "flowChartInputOutput" => {
            let x = if name == "parallelogram" {
                (ss * a1(25000.0).max(0.0)).min(w)
            } else {
                w / 5.0
            };
            polygon(&[(0.0, h), (x, 0.0), (w, 0.0), (w - x, h)]).inset(x / 2.0, 0.0, x / 2.0, 0.0)
        }
        "trapezoid" => {
            let x = (ss * a1(25000.0).max(0.0)).min(cx);
            polygon(&[(0.0, h), (x, 0.0), (w - x, 0.0), (w, h)]).inset(x * 0.67, 0.0, x * 0.67, 0.0)
        }
        "nonIsoscelesTrapezoid" => {
            let (x, y) = ((ss * a1(25000.0)).min(w), (ss * a2(25000.0)).min(w));
            polygon(&[(0.0, h), (x, 0.0), (w - y, 0.0), (w, h)])
        }
        "flowChartManualOperation" => polygon(&[(0.0, 0.0), (w, 0.0), (w * 0.8, h), (w * 0.2, h)])
            .inset(w * 0.2, 0.0, w * 0.2, 0.0),
        "flowChartManualInput" => {
            polygon(&[(0.0, h * 0.2), (w, 0.0), (w, h), (0.0, h)]).inset(0.0, h * 0.2, 0.0, 0.0)
        }
        "flowChartPunchedCard" => {
            polygon(&[(w * 0.2, 0.0), (w, 0.0), (w, h), (0.0, h), (0.0, h * 0.2)])
        }
        "flowChartOffpageConnector" => {
            polygon(&[(0.0, 0.0), (w, 0.0), (w, h * 0.8), (cx, h), (0.0, h * 0.8)]).inset(
                0.0,
                0.0,
                0.0,
                h * 0.2,
            )
        }
        "pentagon" => {
            let v = (0..5)
                .map(|i| (-90.0 + 72.0 * f64::from(i)).to_radians())
                .map(|a: f64| (a.cos(), a.sin()));
            stretch(v.collect(), w, h).inset(w * 0.19, h * 0.19, w * 0.19, 0.0)
        }
        "hexagon" | "flowChartPreparation" => {
            let x = if name == "hexagon" {
                (ss * a1(25000.0)).clamp(0.0, cx)
            } else {
                w * 0.2
            };
            polygon(&[
                (0.0, cy),
                (x, 0.0),
                (w - x, 0.0),
                (w, cy),
                (w - x, h),
                (x, h),
            ])
            .inset(x * 0.7, h * 0.1, x * 0.7, h * 0.1)
        }
        "heptagon" => {
            let v = (0..7)
                .map(|i| (-90.0 + 360.0 / 7.0 * f64::from(i)).to_radians())
                .map(|a: f64| (a.cos(), a.sin()));
            stretch(v.collect(), w, h)
        }
        "octagon" => {
            let s = ss * a1(29289.0).clamp(0.0, 0.5);
            polygon(&[
                (0.0, s),
                (s, 0.0),
                (w - s, 0.0),
                (w, s),
                (w, h - s),
                (w - s, h),
                (s, h),
                (0.0, h - s),
            ])
            .inset(s / 2.0, s / 2.0, s / 2.0, s / 2.0)
        }
        "decagon" => star(w, h, 10, None, 180.0),
        "dodecagon" => star(w, h, 12, None, 165.0),
        "star4" => star(w, h, 4, Some(a1(12500.0) * 2.0), -90.0).inset(
            w * 0.36,
            h * 0.36,
            w * 0.36,
            h * 0.36,
        ),
        "star5" | "star7" => {
            let k = if name == "star5" {
                a1(19098.0)
            } else {
                a1(34601.0)
            } * 2.0;
            let p = if name == "star5" { 5 } else { 7 };
            let v = (0..p * 2).map(|i| {
                let a = (-90.0 + 180.0 * f64::from(i) / f64::from(p)).to_radians();
                let r = if i % 2 == 1 { k } else { 1.0 };
                (r * a.cos(), r * a.sin())
            });
            stretch(v.collect(), w, h).inset(w * 0.31, h * 0.38, w * 0.31, h * 0.24)
        }
        "star6" => star(w, h, 6, Some(a1(28868.0) * 2.0), -90.0).inset(
            w * 0.25,
            h * 0.25,
            w * 0.25,
            h * 0.25,
        ),
        "star8" => {
            star(w, h, 8, Some(a1(37500.0) * 2.0), -90.0).inset(w * 0.2, h * 0.2, w * 0.2, h * 0.2)
        }
        "star10" => {
            star(w, h, 10, Some(a1(42533.0) * 2.0), -90.0).inset(w * 0.2, h * 0.2, w * 0.2, h * 0.2)
        }
        "star12" => {
            star(w, h, 12, Some(a1(37500.0) * 2.0), -90.0).inset(w * 0.2, h * 0.2, w * 0.2, h * 0.2)
        }
        "star16" => {
            star(w, h, 16, Some(a1(37500.0) * 2.0), -90.0).inset(w * 0.2, h * 0.2, w * 0.2, h * 0.2)
        }
        "star24" => {
            star(w, h, 24, Some(a1(37500.0) * 2.0), -90.0).inset(w * 0.2, h * 0.2, w * 0.2, h * 0.2)
        }
        "star32" => {
            star(w, h, 32, Some(a1(37500.0) * 2.0), -90.0).inset(w * 0.2, h * 0.2, w * 0.2, h * 0.2)
        }
        "irregularSeal1" => {
            star(w, h, 12, Some(0.62), -80.0).inset(w * 0.24, h * 0.24, w * 0.24, h * 0.24)
        }
        "irregularSeal2" => {
            star(w, h, 14, Some(0.66), -70.0).inset(w * 0.24, h * 0.24, w * 0.24, h * 0.24)
        }
        "gear6" | "gear9" => star(
            w,
            h,
            if name == "gear6" { 12 } else { 18 },
            Some(0.8),
            -90.0,
        )
        .inset(w * 0.2, h * 0.2, w * 0.2, h * 0.2),
        "plus" => {
            let s = ss * a1(25000.0).clamp(0.0, 0.5);
            cross(w, h, s, s).inset(0.0, s, 0.0, s)
        }
        "mathPlus" => {
            let t = ss * a1(23520.0) / 2.0;
            let r = (cx * 0.7354, cy * 0.7354);
            let q = |sx: f64, sy: f64| (cx + sx, cy + sy);
            polygon(&[
                q(-r.0, -t),
                q(-t, -t),
                q(-t, -r.1),
                q(t, -r.1),
                q(t, -t),
                q(r.0, -t),
                q(r.0, t),
                q(t, t),
                q(t, r.1),
                q(-t, r.1),
                q(-t, t),
                q(-r.0, t),
            ])
        }
        "mathMinus" => {
            let (t, x) = (h * a1(23520.0) / 2.0, w * 0.1323);
            polygon(&[(x, cy - t), (w - x, cy - t), (w - x, cy + t), (x, cy + t)])
        }
        "mathEqual" => {
            let (t, g, x) = (h * a1(23520.0), h * a2(11760.0) / 2.0, w * 0.1323);
            whole(|d| {
                d.many(&[
                    (x, cy - g - t),
                    (w - x, cy - g - t),
                    (w - x, cy - g),
                    (x, cy - g),
                ])
                .z();
                d.many(&[
                    (x, cy + g),
                    (w - x, cy + g),
                    (w - x, cy + g + t),
                    (x, cy + g + t),
                ])
                .z();
            })
        }
        "mathNotEqual" => {
            let (t, g, x) = (h * a1(23520.0), h * a3(11760.0) / 2.0, w * 0.1323);
            whole(|d| {
                d.many(&[
                    (x, cy - g - t),
                    (w - x, cy - g - t),
                    (w - x, cy - g),
                    (x, cy - g),
                ])
                .z();
                d.many(&[
                    (x, cy + g),
                    (w - x, cy + g),
                    (w - x, cy + g + t),
                    (x, cy + g + t),
                ])
                .z();
                let s = h * 0.18;
                d.many(&[
                    (cx + s - t / 2.0, h * 0.1),
                    (cx + s + t / 2.0, h * 0.1),
                    (cx - s + t / 2.0, h * 0.9),
                    (cx - s - t / 2.0, h * 0.9),
                ])
                .z();
            })
        }
        "mathMultiply" => {
            let t = ss * a1(23520.0) / 2.0 * std::f64::consts::SQRT_2;
            let r = (w * 0.26, h * 0.26);
            let q = |x: f64, y: f64| (cx + x, cy + y);
            polygon(&[
                q(0.0, -t),
                q(r.0, -r.1 - t),
                q(r.0 + t, -r.1),
                q(t, 0.0),
                q(r.0 + t, r.1),
                q(r.0, r.1 + t),
                q(0.0, t),
                q(-r.0, r.1 + t),
                q(-r.0 - t, r.1),
                q(-t, 0.0),
                q(-r.0 - t, -r.1),
                q(-r.0, -r.1 - t),
            ])
        }
        "mathDivide" => {
            let (t, x, r) = (h * a1(23520.0) / 2.0, w * 0.1323, h * a3(11760.0));
            whole(|d| {
                d.many(&[(x, cy - t), (w - x, cy - t), (w - x, cy + t), (x, cy + t)])
                    .z();
                ellipse(d, cx, cy - t - h * a2(5880.0) - r, r, r);
                ellipse(d, cx, cy + t + h * a2(5880.0) + r, r, r);
            })
        }
        "homePlate" => {
            let x = (ss * a1(50000.0)).clamp(0.0, w);
            polygon(&[(0.0, 0.0), (w - x, 0.0), (w, cy), (w - x, h), (0.0, h)]).inset(
                0.0,
                0.0,
                x / 2.0,
                0.0,
            )
        }
        "chevron" => {
            let x = (ss * a1(50000.0)).clamp(0.0, w);
            polygon(&[
                (0.0, 0.0),
                (w - x, 0.0),
                (w, cy),
                (w - x, h),
                (0.0, h),
                (x, cy),
            ])
            .inset(x, 0.0, x, 0.0)
        }
        "rightArrow" | "leftArrow" | "upArrow" | "downArrow" | "notchedRightArrow"
        | "stripedRightArrow" => {
            // 先按朝右的画。
            let upright = matches!(name, "upArrow" | "downArrow");
            let (w, h) = if upright { (h, w) } else { (w, h) };
            let t = h * a1(50000.0).clamp(0.0, 1.0) / 2.0;
            let x = (w.min(h) * a2(50000.0)).clamp(0.0, w);
            let c = h / 2.0;
            let mut v = vec![
                (0.0, c - t),
                (w - x, c - t),
                (w - x, 0.0),
                (w, c),
                (w - x, h),
                (w - x, c + t),
                (0.0, c + t),
            ];
            if name == "notchedRightArrow" {
                v.push((if c > 0.0 { t * x / c } else { 0.0 }, c));
            }
            let o = if name == "stripedRightArrow" {
                let s = w.min(h) / 32.0;
                v[0].0 = s * 5.0;
                v[6].0 = s * 5.0;
                whole(|d| {
                    d.many(&[(0.0, c - t), (s, c - t), (s, c + t), (0.0, c + t)])
                        .z();
                    d.many(&[
                        (s * 2.0, c - t),
                        (s * 4.0, c - t),
                        (s * 4.0, c + t),
                        (s * 2.0, c + t),
                    ])
                    .z();
                    d.many(&v).z();
                })
            } else {
                polygon(&v)
            }
            .inset(0.0, c - t, x * (1.0 - t / c.max(1e-9)), c - t);
            match name {
                "leftArrow" => turned(o, "left"),
                "upArrow" => turned(o, "up"),
                "downArrow" => turned(o, "down"),
                _ => o,
            }
        }
        "leftRightArrow" | "upDownArrow" => {
            let (w, h) = if name == "upDownArrow" {
                (h, w)
            } else {
                (w, h)
            };
            let (c, t) = (h / 2.0, h * a1(50000.0).clamp(0.0, 1.0) / 2.0);
            let x = (w.min(h) * a2(50000.0)).clamp(0.0, w / 2.0);
            let o = polygon(&[
                (0.0, c),
                (x, 0.0),
                (x, c - t),
                (w - x, c - t),
                (w - x, 0.0),
                (w, c),
                (w - x, h),
                (w - x, c + t),
                (x, c + t),
                (x, h),
            ])
            .inset(x / 2.0, c - t, x / 2.0, c - t);
            if name == "upDownArrow" {
                turned(o, "down")
            } else {
                o
            }
        }
        "quadArrow" => {
            let (t, hw, x) = (ss * a1(22500.0) / 2.0, ss * a2(22500.0), ss * a3(22500.0));
            polygon(&[
                (0.0, cy),
                (x, cy - hw),
                (x, cy - t),
                (cx - t, cy - t),
                (cx - t, x),
                (cx - hw, x),
                (cx, 0.0),
                (cx + hw, x),
                (cx + t, x),
                (cx + t, cy - t),
                (w - x, cy - t),
                (w - x, cy - hw),
                (w, cy),
                (w - x, cy + hw),
                (w - x, cy + t),
                (cx + t, cy + t),
                (cx + t, h - x),
                (cx + hw, h - x),
                (cx, h),
                (cx - hw, h - x),
                (cx - t, h - x),
                (cx - t, cy + t),
                (x, cy + t),
                (x, cy + hw),
            ])
        }
        "leftRightUpArrow" => {
            let (t, hw, x) = (ss * a1(25000.0) / 2.0, ss * a2(25000.0), ss * a3(25000.0));
            let y = h - hw;
            polygon(&[
                (0.0, y),
                (x, y - hw),
                (x, y - t),
                (cx - t, y - t),
                (cx - t, x),
                (cx - hw, x),
                (cx, 0.0),
                (cx + hw, x),
                (cx + t, x),
                (cx + t, y - t),
                (w - x, y - t),
                (w - x, y - hw),
                (w, y),
                (w - x, h),
                (w - x, y + t),
                (x, y + t),
                (x, h),
            ])
        }
        "bentUpArrow" => {
            let (t, hw, x) = (ss * a1(25000.0), ss * a2(25000.0), ss * a3(25000.0));
            polygon(&[
                (0.0, h - t),
                (w - hw - t / 2.0, h - t),
                (w - hw - t / 2.0, x),
                (w - hw * 2.0, x),
                (w - hw, 0.0),
                (w, x),
                (w - hw + t / 2.0, x),
                (w - hw + t / 2.0, h),
                (0.0, h),
            ])
        }
        "bentArrow" => {
            let (t, hw, x) = (ss * a1(25000.0), ss * a2(25000.0), ss * a3(25000.0));
            let r = (ss * a4(43750.0)).min(w - x).min(h - hw + t / 2.0).max(t);
            whole(|d| {
                d.m(0.0, h)
                    .l(0.0, hw - t / 2.0 + r)
                    .arc(r, r, 180.0, 90.0)
                    .l(w - x, hw - t / 2.0)
                    .l(w - x, 0.0);
                d.l(w, hw)
                    .l(w - x, hw * 2.0)
                    .l(w - x, hw + t / 2.0)
                    .l(r, hw + t / 2.0);
                d.arc(r - t, r - t, 270.0, -90.0).l(t, h).z();
            })
        }
        "uturnArrow" => {
            let (t, hw, x) = (ss * a1(25000.0), ss * a2(25000.0), ss * a3(25000.0));
            let end = h * get("adj5", 75000.0) / 100_000.0;
            let outer = w - hw + t / 2.0;
            let r = (ss * a4(43750.0)).min(outer / 2.0).max(t);
            whole(|d| {
                d.m(0.0, h)
                    .l(0.0, r)
                    .arc(r, r, 180.0, 90.0)
                    .l(outer - r, 0.0)
                    .arc(r, r, 270.0, 90.0);
                d.l(outer, end - x)
                    .l(w, end - x)
                    .l(w - hw, end)
                    .l(w - hw * 2.0, end - x)
                    .l(outer - t, end - x);
                d.l(outer - t, r)
                    .arc(r - t, r - t, 0.0, -90.0)
                    .l(r, t)
                    .arc(r - t, r - t, 270.0, -90.0)
                    .l(t, h)
                    .z();
            })
        }
        "curvedRightArrow" | "curvedLeftArrow" | "curvedDownArrow" | "curvedUpArrow" => {
            let side = matches!(name, "curvedDownArrow" | "curvedUpArrow");
            let (w, h) = if side { (h, w) } else { (w, h) };
            let (t, hw, x) = (
                w.min(h) * a1(25000.0),
                w.min(h) * a2(50000.0) / 2.0,
                w.min(h) * a3(25000.0),
            );
            let end = h - hw;
            let mut o = Outline::default();
            o.add(Tone::Plain, true, |d| {
                let ry = (end - t / 2.0) / 2.0;
                d.m(w, 0.0).arc(w, ry, 270.0, -90.0).l(0.0, ry + t).c(
                    (0.0, ry + t + ry * 0.5),
                    (w * 0.4, end + t / 2.0),
                    (w - x, end + t / 2.0),
                );
                d.l(w - x, h)
                    .l(w, end)
                    .l(w - x, end - hw)
                    .l(w - x, end - t / 2.0);
                d.c(
                    (w * 0.45, end - t / 2.0),
                    (w * 0.1, ry + t * 1.4),
                    (w * 0.02, ry + t / 2.0),
                );
                d.c((w * 0.1, t * 1.6), (w * 0.5, t), (w, t)).z();
            });
            match name {
                "curvedLeftArrow" => turned(o, "left"),
                "curvedDownArrow" => turned(o, "flat"),
                "curvedUpArrow" => turned(turned(o, "flat"), "over"),
                _ => o,
            }
        }
        "rightArrowCallout" | "leftArrowCallout" | "upArrowCallout" | "downArrowCallout" => {
            let upright = matches!(name, "upArrowCallout" | "downArrowCallout");
            let (w, h) = if upright { (h, w) } else { (w, h) };
            let s = w.min(h);
            let (t, hw, x) = (s * a1(25000.0) / 2.0, s * a2(25000.0), s * a3(25000.0));
            let (b, c) = (w * a4(64977.0), h / 2.0);
            let o = polygon(&[
                (0.0, 0.0),
                (b, 0.0),
                (b, c - t),
                (w - x, c - t),
                (w - x, c - hw),
                (w, c),
                (w - x, c + hw),
                (w - x, c + t),
                (b, c + t),
                (b, h),
                (0.0, h),
            ])
            .inset(0.0, 0.0, w - b, 0.0);
            match name {
                "leftArrowCallout" => turned(o, "left"),
                "upArrowCallout" => turned(o, "up"),
                "downArrowCallout" => turned(o, "down"),
                _ => o,
            }
        }
        "line" | "straightConnector1" | "lineInv" => {
            let (a, b) = if name == "lineInv" {
                (h, 0.0)
            } else {
                (0.0, h)
            };
            of(
                &[Tone::Empty],
                [|d: &mut Pen| {
                    d.m(0.0, a).l(w, b);
                }],
            )
        }
        "bentConnector2" => bare(&[(0.0, 0.0), (w, 0.0), (w, h)]),
        "bentConnector3" => {
            let x = w * a1(50000.0);
            bare(&[(0.0, 0.0), (x, 0.0), (x, h), (w, h)])
        }
        "bentConnector4" => {
            let (x, y) = (w * a1(50000.0), h * a2(50000.0));
            bare(&[(0.0, 0.0), (x, 0.0), (x, y), (w, y), (w, h)])
        }
        "bentConnector5" => {
            let (x, y, z) = (w * a1(50000.0), h * a2(50000.0), w * a3(50000.0));
            bare(&[(0.0, 0.0), (x, 0.0), (x, y), (z, y), (z, h), (w, h)])
        }
        "curvedConnector2" => of(
            &[Tone::Empty],
            [|d: &mut Pen| {
                d.m(0.0, 0.0).c((cx, 0.0), (w, cy), (w, h));
            }],
        ),
        "curvedConnector3" | "curvedConnector4" | "curvedConnector5" => {
            let x = w * a1(50000.0);
            of(
                &[Tone::Empty],
                [|d: &mut Pen| {
                    d.m(0.0, 0.0).c((x / 2.0, 0.0), (x, h / 4.0), (x, cy)).c(
                        (x, h * 0.75),
                        ((w + x) / 2.0, h),
                        (w, h),
                    );
                }],
            )
        }
        "donut" => {
            let t = ss * a1(25000.0).clamp(0.0, 0.5);
            whole(|d| {
                ellipse(d, cx, cy, cx, cy);
                d.m(t, cy).arc(cx - t, cy - t, 180.0, -360.0).z();
            })
        }
        "noSmoking" => {
            let t = ss * a1(18750.0).clamp(0.0, 0.5);
            let (rx, ry) = (cx - t, cy - t);
            whole(|d| {
                ellipse(d, cx, cy, cx, cy);
                // 圈里去掉一道斜杠，剩下两块洞。
                let half = (t / 2.0 / rx.min(ry).max(1e-9))
                    .clamp(-1.0, 1.0)
                    .asin()
                    .to_degrees();
                for turn in [0.0, 180.0] {
                    let a: f64 = 45.0 + turn + half;
                    let r = a.to_radians();
                    d.m(cx + rx * r.cos(), cy + ry * r.sin())
                        .arc(rx, ry, a, 180.0 - half * 2.0)
                        .z();
                }
            })
        }
        "blockArc" => {
            let (st, en) = (
                get("adj1", 10_800_000.0) / 60000.0,
                get("adj2", 0.0) / 60000.0,
            );
            let t = ss * a3(25000.0).clamp(0.0, 0.5);
            let sweep = (en - st).rem_euclid(360.0);
            whole(|d| {
                let p = |rx: f64, ry: f64, a: f64| on_ellipse(cx, cy, rx, ry, a);
                let (a, b) = (p(cx, cy, st), p(cx - t, cy - t, en));
                d.m(a.0, a.1)
                    .arc(cx, cy, st, sweep)
                    .l(b.0, b.1)
                    .arc(cx - t, cy - t, en, -sweep)
                    .z();
            })
        }
        "arc" => {
            let (st, en) = (
                get("adj1", 16_200_000.0) / 60000.0,
                get("adj2", 0.0) / 60000.0,
            );
            let sweep = (en - st).rem_euclid(360.0);
            let a = on_ellipse(cx, cy, cx, cy, st);
            let mut o = Outline::default();
            o.add(Tone::Plain, false, |d| {
                d.m(a.0, a.1).arc(cx, cy, st, sweep).l(cx, cy).z();
            });
            o.add(Tone::Empty, true, |d| {
                d.m(a.0, a.1).arc(cx, cy, st, sweep);
            });
            o
        }
        "pie" | "chord" => {
            let (d1, d2) = if name == "pie" {
                (0.0, 16_200_000.0)
            } else {
                (2_700_000.0, 16_200_000.0)
            };
            let (st, en) = (get("adj1", d1) / 60000.0, get("adj2", d2) / 60000.0);
            let a = on_ellipse(cx, cy, cx, cy, st);
            whole(|d| {
                d.m(a.0, a.1).arc(cx, cy, st, (en - st).rem_euclid(360.0));
                if name == "pie" {
                    d.l(cx, cy);
                }
                d.z();
            })
        }
        "pieWedge" => whole(|d| {
            d.m(0.0, h).arc(w, h, 180.0, 90.0).l(w, h).z();
        }),
        "teardrop" => {
            let k = a1(100_000.0);
            whole(|d| {
                d.m(0.0, cy).arc(cx, cy, 180.0, 90.0);
                d.q((cx + cx * k / 2.0, 0.0), (cx + cx * k, cy - cy * k))
                    .q((w, cy - cy * k / 2.0), (w, cy));
                d.arc(cx, cy, 0.0, 180.0).z();
            })
            .inset(w * 0.146, h * 0.146, w * 0.146, h * 0.146)
        }
        "frame" => {
            let t = ss * a1(12500.0).clamp(0.0, 0.5);
            whole(|d| {
                d.many(&[(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)]).z();
                d.many(&[(t, t), (t, h - t), (w - t, h - t), (w - t, t)])
                    .z();
            })
            .inset(t, t, t, t)
        }
        "halfFrame" => {
            let (t, s) = (ss * a1(33333.0), ss * a2(33333.0));
            polygon(&[
                (0.0, 0.0),
                (w, 0.0),
                (w - t * w / h.max(1e-9), t),
                (s, t),
                (s, h - s * h / w.max(1e-9)),
                (0.0, h),
            ])
        }
        "corner" => {
            let (t, s) = (ss * a1(50000.0), ss * a2(50000.0));
            polygon(&[
                (0.0, 0.0),
                (s, 0.0),
                (s, h - t),
                (w, h - t),
                (w, h),
                (0.0, h),
            ])
        }
        "diagStripe" => {
            let k = a1(50000.0);
            polygon(&[(0.0, h * k), (w * k, 0.0), (w, 0.0), (0.0, h)])
        }
        "plaque" => {
            let r = ss * a1(16667.0).clamp(0.0, 0.5);
            whole(|d| {
                d.m(0.0, r)
                    .arc(r, r, 90.0, -90.0)
                    .l(w - r, 0.0)
                    .arc(r, r, 180.0, -90.0)
                    .l(w, h - r);
                d.arc(r, r, 270.0, -90.0).l(r, h).arc(r, r, 0.0, -90.0).z();
            })
            .inset(r * 0.7, r * 0.7, r * 0.7, r * 0.7)
        }
        "can" | "flowChartMagneticDisk" => {
            let r = if name == "can" {
                ss * a1(25000.0) / 2.0
            } else {
                h / 6.0
            };
            let mut o = Outline::default();
            o.add(Tone::Plain, true, |d| {
                d.m(0.0, r)
                    .arc(cx, r, 180.0, 180.0)
                    .l(w, h - r)
                    .arc(cx, r, 0.0, 180.0)
                    .z();
            });
            o.add(Tone::Shade(0.4), true, |d| ellipse(d, cx, r, cx, r));
            o.inset(0.0, r * 2.0, 0.0, r)
        }
        "flowChartMagneticDrum" => {
            let r = w / 6.0;
            let mut o = whole(|d| {
                d.m(r, 0.0)
                    .l(w - r, 0.0)
                    .arc(r, cy, 270.0, 180.0)
                    .l(r, h)
                    .arc(r, cy, 90.0, 180.0)
                    .z();
            });
            o.add(Tone::Empty, true, |d| {
                d.m(w - r, h).arc(r, cy, 90.0, 180.0);
            });
            o.inset(r, 0.0, r * 2.0, 0.0)
        }
        "cube" => {
            let t = ss * a1(25000.0).clamp(0.0, 1.0);
            let mut o = Outline::default();
            o.add(Tone::Plain, true, |d| {
                d.many(&[(0.0, t), (w - t, t), (w - t, h), (0.0, h)]).z();
            });
            o.add(Tone::Shade(-0.2), true, |d| {
                d.many(&[(w - t, t), (w, 0.0), (w, h - t), (w - t, h)]).z();
            });
            o.add(Tone::Shade(0.2), true, |d| {
                d.many(&[(0.0, t), (t, 0.0), (w, 0.0), (w - t, t)]).z();
            });
            o.inset(0.0, t, t, 0.0)
        }
        "bevel" => {
            let t = ss * a1(12500.0).clamp(0.0, 0.5);
            let mut o = Outline::default();
            let (i, e) = (
                [(t, t), (w - t, t), (w - t, h - t), (t, h - t)],
                [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)],
            );
            o.add(Tone::Plain, true, |d| {
                d.many(&i).z();
            });
            for (k, shade) in [0.2, -0.2, -0.4, 0.4].into_iter().enumerate() {
                let m = (k + 1) % 4;
                o.add(Tone::Shade(shade), true, |d| {
                    d.many(&[e[k], e[m], i[m], i[k]]).z();
                });
            }
            o.inset(t, t, t, t)
        }
        "foldedCorner" => {
            let s = ss * a1(16667.0).clamp(0.0, 0.5);
            let mut o = polygon(&[(0.0, 0.0), (w, 0.0), (w, h - s), (w - s, h), (0.0, h)]);
            o.add(Tone::Shade(-0.2), true, |d| {
                d.many(&[(w - s, h), (w - s * 0.8, h - s * 0.8), (w, h - s)])
                    .z();
            });
            o.inset(0.0, 0.0, 0.0, s)
        }
        "smileyFace" => {
            let k = a1(4653.0);
            let mut o = whole(|d| ellipse(d, cx, cy, cx, cy));
            for x in [0.33, 0.67] {
                o.add(Tone::Shade(-0.2), true, |d| {
                    ellipse(d, w * x, h * 0.35, w * 0.052, h * 0.052)
                });
            }
            let y = h * 0.766;
            o.add(Tone::Empty, true, |d| {
                d.m(w * 0.23, y - h * k)
                    .q((cx, y + h * k * 2.6), (w * 0.77, y - h * k));
            });
            o.inset(w * 0.146, h * 0.146, w * 0.146, h * 0.146)
        }
        "heart" => whole(|d| {
            d.m(cx, h / 4.0)
                .c((w * 0.7083, -h / 3.0), (w * 1.4167, h / 4.0), (cx, h));
            d.c(
                (-w * 0.4167, h / 4.0),
                (w * 0.2917, -h / 3.0),
                (cx, h / 4.0),
            )
            .z();
        })
        .inset(w * 0.17, h * 0.25, w * 0.17, h * 0.34),
        "lightningBolt" => polygon(
            &[
                (8472, 0),
                (12860, 6080),
                (11050, 6797),
                (16577, 12007),
                (14767, 12877),
                (21600, 21600),
                (10012, 14915),
                (12222, 13987),
                (5022, 9705),
                (7602, 8382),
                (0, 3890),
            ]
            .map(|(x, y)| (f64::from(x) / 21600.0 * w, f64::from(y) / 21600.0 * h)),
        ),
        "sun" => {
            let k = a1(25000.0).clamp(0.125, 0.469);
            whole(|d| {
                for i in 0..8 {
                    let a = (45.0 * f64::from(i)).to_radians();
                    let s = 0.16;
                    let p = |r: f64, a: f64| (cx + w * r * a.cos(), cy + h * r * a.sin());
                    let base = (0.5 - k) * 1.17;
                    d.many(&[p(0.5, a), p(base, a - s * 2.0), p(base, a + s * 2.0)])
                        .z();
                }
                ellipse(d, cx, cy, w * (0.5 - k), h * (0.5 - k));
            })
        }
        "moon" => {
            let k = a1(50000.0).clamp(0.0, 0.875);
            whole(|d| {
                d.m(w, h).arc(w, cy, 90.0, 180.0);
                d.c(
                    (w * (k * 0.6 + 0.4), h * 0.2),
                    (w * k, h * 0.35),
                    (w * k, cy),
                );
                d.c((w * k, h * 0.65), (w * (k * 0.6 + 0.4), h * 0.8), (w, h))
                    .z();
            })
        }
        "cloud" | "cloudCallout" => {
            // 一圈大小不一的弧。
            let p = [
                (0.09, 0.35),
                (0.10, 0.17),
                (0.28, 0.09),
                (0.41, 0.06),
                (0.52, 0.03),
                (0.63, 0.04),
                (0.74, 0.02),
                (0.86, 0.09),
                (0.90, 0.21),
                (0.99, 0.33),
                (0.96, 0.52),
                (0.98, 0.70),
                (0.85, 0.77),
                (0.76, 0.90),
                (0.62, 0.87),
                (0.51, 1.0),
                (0.38, 0.93),
                (0.22, 0.97),
                (0.13, 0.82),
                (0.02, 0.70),
                (0.05, 0.55),
                (0.0, 0.43),
            ];
            let mut o = whole(|d| {
                d.m(p[0].0 * w, p[0].1 * h);
                for i in 0..p.len() {
                    let (a, b) = (p[i], p[(i + 1) % p.len()]);
                    let r = ((b.0 - a.0).hypot(b.1 - a.1) * 0.56).max(0.01);
                    let _ = write!(
                        d.d,
                        "A{} {} 0 0 1 {} {}",
                        n(r * w),
                        n(r * h),
                        n(b.0 * w),
                        n(b.1 * h)
                    );
                }
                d.z();
            });
            if name == "cloudCallout" {
                let (tx, ty) = (cx + w * a1(-20833.0), cy + h * a2(62500.0));
                for (k, r) in [(0.72, 0.05), (0.88, 0.033), (1.0, 0.017)] {
                    o.add(Tone::Plain, true, |d| {
                        ellipse(d, cx + (tx - cx) * k, cy + (ty - cy) * k, ss * r, ss * r)
                    });
                }
            }
            o.inset(w * 0.14, h * 0.16, w * 0.2, h * 0.2)
        }
        "leftBracket" | "rightBracket" => {
            let r = (ss * a1(8333.0)).min(cy);
            let o = open_side(|d| {
                d.m(w, 0.0)
                    .arc(w, r, 270.0, -90.0)
                    .l(0.0, h - r)
                    .arc(w, r, 180.0, -90.0);
            });
            if name == "rightBracket" {
                turned(o, "left")
            } else {
                o
            }
        }
        "leftBrace" | "rightBrace" => {
            let r = (ss * a1(8333.0)).min(h / 4.0);
            let y = h * a2(50000.0);
            let o = open_side(|d| {
                d.m(w, 0.0)
                    .arc(cx, r, 270.0, -90.0)
                    .l(cx, y - r)
                    .arc(cx, r, 0.0, 90.0);
                d.arc(cx, r, 270.0, 90.0)
                    .l(cx, h - r)
                    .arc(cx, r, 180.0, -90.0);
            });
            if name == "rightBrace" {
                turned(o, "left")
            } else {
                o
            }
        }
        "bracketPair" => {
            let r = ss * a1(16667.0).clamp(0.0, 0.5);
            let mut o = Outline::default();
            o.add(Tone::Plain, false, |d| {
                round_rect(d, 0.0, 0.0, w, h, [r; 4])
            });
            o.add(Tone::Empty, true, |d| {
                d.m(r, h)
                    .arc(r, r, 90.0, 90.0)
                    .l(0.0, r)
                    .arc(r, r, 180.0, 90.0);
                d.m(w - r, 0.0)
                    .arc(r, r, 270.0, 90.0)
                    .l(w, h - r)
                    .arc(r, r, 0.0, 90.0);
            });
            o.inset(r * 0.3, r * 0.3, r * 0.3, r * 0.3)
        }
        "bracePair" => {
            let r = ss * a1(8333.0).clamp(0.0, 0.25);
            of(
                &[Tone::Empty],
                [|d: &mut Pen| {
                    d.m(r * 2.0, h)
                        .arc(r, r, 90.0, 90.0)
                        .l(r, cy + r)
                        .arc(r, r, 0.0, -90.0)
                        .arc(r, r, 90.0, -90.0);
                    d.l(r, r).arc(r, r, 180.0, 90.0);
                    d.m(w - r * 2.0, 0.0)
                        .arc(r, r, 270.0, 90.0)
                        .l(w - r, cy - r)
                        .arc(r, r, 180.0, -90.0);
                    d.arc(r, r, 270.0, -90.0)
                        .l(w - r, h - r)
                        .arc(r, r, 0.0, 90.0);
                }],
            )
            .inset(r * 1.3, r * 0.3, r * 1.3, r * 0.3)
        }
        "wedgeRectCallout" | "wedgeRoundRectCallout" => {
            let (x, y) = (cx + w * a1(-20833.0), cy + h * a2(62500.0));
            let r = if name == "wedgeRoundRectCallout" {
                ss * a3(16667.0)
            } else {
                0.0
            };
            whole(|d| callout(d, w, h, x, y, r))
        }
        "wedgeEllipseCallout" => {
            let (x, y) = (cx + w * a1(-20833.0), cy + h * a2(62500.0));
            whole(|d| {
                let a = ((y - cy) * w).atan2((x - cx) * h).to_degrees();
                let p = on_ellipse(cx, cy, cx, cy, a + 11.0);
                d.m(x, y).l(p.0, p.1).arc(cx, cy, a + 11.0, 338.0).z();
            })
            .inset(w * 0.146, h * 0.146, w * 0.146, h * 0.146)
        }
        "borderCallout1"
        | "callout1"
        | "accentCallout1"
        | "accentBorderCallout1"
        | "borderCallout2"
        | "callout2"
        | "accentCallout2"
        | "accentBorderCallout2"
        | "borderCallout3"
        | "callout3"
        | "accentCallout3"
        | "accentBorderCallout3" => {
            let border = name.contains("order");
            let mut o = Outline::default();
            o.add(Tone::Plain, border, |d| {
                d.many(&[(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)]).z();
            });
            let default = [
                18750.0, -8333.0, 18750.0, -16667.0, 112_500.0, -46667.0, 112_963.0, -8333.0,
            ];
            let first = [18750.0, -8333.0, 112_500.0, -38333.0];
            let joints = name
                .chars()
                .last()
                .and_then(|c| c.to_digit(10))
                .unwrap_or(1) as usize
                + 1;
            let v: Vec<_> = (0..joints)
                .map(|i| {
                    let d = |k: usize| if joints == 2 { first[k] } else { default[k] };
                    let g = |k: usize| get(&format!("adj{}", k + 1), d(k)) / 100_000.0;
                    (w * g(i * 2 + 1), h * g(i * 2))
                })
                .collect();
            o.add(Tone::Empty, true, |d| {
                d.many(&v);
            });
            if name.contains("ccent") {
                o.add(Tone::Empty, true, |d| {
                    d.m(v[0].0, 0.0).l(v[0].0, h);
                });
            }
            o
        }
        "ribbon" | "ribbon2" => {
            let (t, k) = (h * a1(16667.0), w * a2(50000.0) / 2.0);
            let e = w / 8.0;
            let mut o = Outline::default();
            o.add(Tone::Plain, true, |d| {
                d.many(&[
                    (0.0, t),
                    (cx - k + e / 4.0, t),
                    (cx - k + e / 4.0, h),
                    (0.0, h),
                    (e, (h + t) / 2.0),
                ])
                .z();
                d.many(&[
                    (w, t),
                    (cx + k - e / 4.0, t),
                    (cx + k - e / 4.0, h),
                    (w, h),
                    (w - e, (h + t) / 2.0),
                ])
                .z();
            });
            o.add(Tone::Plain, true, |d| {
                d.many(&[
                    (cx - k, 0.0),
                    (cx + k, 0.0),
                    (cx + k, h - t),
                    (cx - k, h - t),
                ])
                .z();
            });
            let o = o.inset(cx - k, 0.0, cx - k, t);
            if name == "ribbon2" {
                turned(o, "over")
            } else {
                o
            }
        }
        "ellipseRibbon" | "ellipseRibbon2" => {
            let (b, k, t) = (h * a1(25000.0), w * a2(50000.0) / 2.0, h * a3(12500.0));
            let o = whole(|d| {
                d.m(0.0, 0.0)
                    .q((cx, b * 2.0), (w, 0.0))
                    .l(w * 0.875, h * 0.4)
                    .l(w, h - b)
                    .q((cx + k * 1.5, h - t), (cx + k, h - t));
                d.l(cx + k, h)
                    .q((cx, h + t), (cx - k, h))
                    .l(cx - k, h - t)
                    .q((cx - k * 1.5, h - t), (0.0, h - b))
                    .l(w * 0.125, h * 0.4)
                    .z();
            })
            .inset(cx - k, b, cx - k, 0.0);
            if name == "ellipseRibbon" {
                o
            } else {
                turned(o, "over")
            }
        }
        "wave" | "doubleWave" | "flowChartPunchedTape" => {
            let k = h * match name {
                "wave" => a1(12500.0),
                "doubleWave" => a1(6250.0),
                _ => 0.1,
            };
            let turns = if name == "doubleWave" { 2 } else { 1 };
            let step = w / f64::from(turns);
            whole(|d| {
                d.m(0.0, k);
                for i in 0..turns {
                    let x = f64::from(i) * step;
                    d.c(
                        (x + step / 3.0, -k * 2.33),
                        (x + step * 2.0 / 3.0, k * 4.33),
                        (x + step, k),
                    );
                }
                d.l(w, h - k);
                for i in (0..turns).rev() {
                    let x = f64::from(i) * step;
                    d.c(
                        (x + step * 2.0 / 3.0, h + k * 2.33),
                        (x + step / 3.0, h - k * 4.33),
                        (x, h - k),
                    );
                }
                d.z();
            })
            .inset(0.0, k * 2.0, 0.0, k * 2.0)
        }
        "horizontalScroll" | "verticalScroll" => {
            let r = ss * a1(12500.0) / 2.0;
            let mut o = whole(|d| round_rect(d, 0.0, r, w, h - r * 2.0, [r; 4]));
            o.add(Tone::Shade(-0.2), true, |d| ellipse(d, r, r * 2.0, r, r));
            o.inset(r * 2.0, r * 2.0, r, r * 2.0)
        }
        "flowChartPredefinedProcess" => {
            let mut o = polygon(&[(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)]);
            o.add(Tone::Empty, true, |d| {
                d.m(w / 8.0, 0.0)
                    .l(w / 8.0, h)
                    .m(w * 0.875, 0.0)
                    .l(w * 0.875, h);
            });
            o.inset(w / 8.0, 0.0, w / 8.0, 0.0)
        }
        "flowChartInternalStorage" => {
            let mut o = polygon(&[(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)]);
            o.add(Tone::Empty, true, |d| {
                d.m(w / 8.0, 0.0)
                    .l(w / 8.0, h)
                    .m(0.0, h / 8.0)
                    .l(w, h / 8.0);
            });
            o.inset(w / 8.0, h / 8.0, 0.0, 0.0)
        }
        "flowChartDocument" => whole(|d| {
            d.m(0.0, 0.0)
                .l(w, 0.0)
                .l(w, h * 0.802)
                .c((cx, h * 0.802), (cx, h * 1.08), (0.0, h * 0.935))
                .z();
        })
        .inset(0.0, 0.0, 0.0, h * 0.2),
        "flowChartMultidocument" => {
            let mut o = Outline::default();
            for (x, y) in [(0.14, 0.0), (0.07, 0.085), (0.0, 0.17)] {
                let (ww, hh) = (w * 0.86, h * 0.83);
                let (x, y) = (w * x, h * y);
                o.add(Tone::Plain, true, |d| {
                    d.m(x, y).l(x + ww, y).l(x + ww, y + hh * 0.82);
                    d.c(
                        (x + ww / 2.0, y + hh * 0.82),
                        (x + ww / 2.0, y + hh * 1.1),
                        (x, y + hh * 0.94),
                    )
                    .z();
                });
            }
            o.inset(0.0, h * 0.17, w * 0.14, h * 0.17)
        }
        "flowChartSummingJunction" | "flowChartOr" => {
            let mut o = whole(|d| ellipse(d, cx, cy, cx, cy));
            let k = if name == "flowChartOr" { 0.0 } else { 0.146_45 };
            o.add(Tone::Empty, true, |d| {
                if k == 0.0 {
                    d.m(cx, 0.0).l(cx, h).m(0.0, cy).l(w, cy);
                } else {
                    d.m(w * k, h * k)
                        .l(w * (1.0 - k), h * (1.0 - k))
                        .m(w * (1.0 - k), h * k)
                        .l(w * k, h * (1.0 - k));
                }
            });
            o
        }
        "flowChartCollate" => polygon(&[(0.0, 0.0), (w, 0.0), (0.0, h), (w, h)]),
        "flowChartSort" => {
            let mut o = polygon(&[(0.0, cy), (cx, 0.0), (w, cy), (cx, h)]);
            o.add(Tone::Empty, true, |d| {
                d.m(0.0, cy).l(w, cy);
            });
            o
        }
        "flowChartOnlineStorage" => whole(|d| {
            let r = w / 6.0;
            d.m(r, 0.0)
                .l(w, 0.0)
                .arc(r, cy, 270.0, -180.0)
                .l(r, h)
                .arc(r, cy, 90.0, 180.0)
                .z();
        })
        .inset(w / 6.0, 0.0, w / 6.0, 0.0),
        "flowChartDelay" => whole(|d| {
            d.m(0.0, 0.0)
                .l(cx, 0.0)
                .arc(cx, cy, 270.0, 180.0)
                .l(0.0, h)
                .z();
        })
        .inset(0.0, h * 0.146, w * 0.146, h * 0.146),
        "flowChartMagneticTape" => whole(|d| {
            d.m(cx, h).arc(cx, cy, 90.0, 315.0).l(w, h).z();
        }),
        "flowChartDisplay" => whole(|d| {
            d.m(0.0, cy)
                .l(w / 6.0, 0.0)
                .l(w * 5.0 / 6.0, 0.0)
                .arc(w / 6.0, cy, 270.0, 180.0)
                .l(w / 6.0, h)
                .z();
        })
        .inset(w / 6.0, 0.0, w / 6.0, 0.0),
        "funnel" => whole(|d| {
            d.m(0.0, h * 0.2)
                .arc(cx, h * 0.2, 180.0, 180.0)
                .l(w * 0.62, h * 0.85)
                .arc(w * 0.12, h * 0.1, 0.0, 180.0)
                .z();
            d.m(w * 0.06, h * 0.2)
                .arc(w * 0.44, h * 0.14, 180.0, -360.0)
                .z();
        }),
        s if s.starts_with("actionButton") => action(s, w, h),
        // 普通矩形，也是没见过的形状的替身。
        _ => polygon(&[(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)]),
    }
}

fn bare(p: &[(f64, f64)]) -> Outline {
    of(
        &[Tone::Empty],
        [|d: &mut Pen| {
            d.many(p);
        }],
    )
}

/// 括号：填色的部分是封口的，描边的不封。
fn open_side(f: impl Fn(&mut Pen)) -> Outline {
    let mut o = Outline::default();
    o.add(Tone::Plain, false, |d| {
        f(d);
        d.z();
    });
    o.add(Tone::Empty, true, |d| f(d));
    o
}

fn on_ellipse(cx: f64, cy: f64, rx: f64, ry: f64, deg: f64) -> (f64, f64) {
    let a = deg.to_radians();
    let t = (a.sin() * rx).atan2(a.cos() * ry);
    (cx + rx * t.cos(), cy + ry * t.sin())
}

fn cross(w: f64, h: f64, x: f64, y: f64) -> Outline {
    polygon(&[
        (0.0, y),
        (x, y),
        (x, 0.0),
        (w - x, 0.0),
        (w - x, y),
        (w, y),
        (w, h - y),
        (w - x, h - y),
        (w - x, h),
        (x, h),
        (x, h - y),
        (0.0, h - y),
    ])
}

/// 带尖角的方框，尖在 (x, y)。
fn callout(d: &mut Pen, w: f64, h: f64, x: f64, y: f64, r: f64) {
    let (dx, dy) = ((x - w / 2.0) / w.max(1e-9), (y - h / 2.0) / h.max(1e-9));
    let beside = dx.abs() > dy.abs();
    // 尖角根部在边上的位置：靠近尖的那一半。
    let root = |v: f64, len: f64| {
        if v > 0.0 {
            (len * 7.0 / 12.0, len * 10.0 / 12.0)
        } else {
            (len * 2.0 / 12.0, len * 5.0 / 12.0)
        }
    };
    d.m(0.0, r).arc(r, r, 180.0, 90.0);
    if !beside && dy < 0.0 {
        let (a, b) = root(dx, w);
        d.l(a, 0.0).l(x, y).l(b, 0.0);
    }
    d.l(w - r, 0.0).arc(r, r, 270.0, 90.0);
    if beside && dx > 0.0 {
        let (a, b) = root(dy, h);
        d.l(w, a).l(x, y).l(w, b);
    }
    d.l(w, h - r).arc(r, r, 0.0, 90.0);
    if !beside && dy >= 0.0 {
        let (a, b) = root(dx, w);
        d.l(b, h).l(x, y).l(a, h);
    }
    d.l(r, h).arc(r, r, 90.0, 90.0);
    if beside && dx <= 0.0 {
        let (a, b) = root(dy, h);
        d.l(0.0, b).l(x, y).l(0.0, a);
    }
    d.z();
}

fn action(name: &str, w: f64, h: f64) -> Outline {
    let mut o = polygon(&[(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)]);
    let s = w.min(h) * 0.375;
    let (cx, cy) = (w / 2.0, h / 2.0);
    let p = |x: f64, y: f64| (cx + x * s, cy + y * s);
    let mark: Vec<(f64, f64)> = match &name["actionButton".len()..] {
        "ForwardNext" => vec![p(-0.75, -1.0), p(0.75, 0.0), p(-0.75, 1.0)],
        "BackPrevious" => vec![p(0.75, -1.0), p(-0.75, 0.0), p(0.75, 1.0)],
        "End" => vec![
            p(-0.8, -1.0),
            p(0.45, 0.0),
            p(0.45, -1.0),
            p(0.8, -1.0),
            p(0.8, 1.0),
            p(0.45, 1.0),
            p(0.45, 0.0),
            p(-0.8, 1.0),
        ],
        "Beginning" => vec![
            p(0.8, -1.0),
            p(-0.45, 0.0),
            p(-0.45, -1.0),
            p(-0.8, -1.0),
            p(-0.8, 1.0),
            p(-0.45, 1.0),
            p(-0.45, 0.0),
            p(0.8, 1.0),
        ],
        "Home" => vec![
            p(0.0, -1.0),
            p(1.0, 0.0),
            p(0.75, 0.0),
            p(0.75, 1.0),
            p(-0.75, 1.0),
            p(-0.75, 0.0),
            p(-1.0, 0.0),
        ],
        _ => Vec::new(),
    };
    if !mark.is_empty() {
        o.add(Tone::Shade(-0.4), true, |d| {
            d.many(&mark).z();
        });
    }
    o
}

/// 按朝右画好的图案转个方向；`w` × `h` 是转完以后的大小。
fn turn(o: Outline, w: f64, h: f64, how: &str) -> Outline {
    let f = |x: f64, y: f64| match how {
        "left" => (w - x, y),
        "down" | "flat" => (y, x),
        "up" => (y, h - x),
        _ => (x, h - y),
    };
    let flips = !matches!(how, "up");
    let swaps = matches!(how, "down" | "up" | "flat");
    let t = o.text;
    let text = match how {
        "left" => [t[2], t[1], t[0], t[3]],
        "down" | "flat" => [t[1], t[0], t[3], t[2]],
        "up" => [t[1], t[2], t[3], t[0]],
        _ => [t[0], t[3], t[2], t[1]],
    };
    let pieces = o
        .pieces
        .into_iter()
        .map(|p| Piece {
            d: remap(&p.d, f, flips, swaps),
            ..p
        })
        .collect();
    Outline { pieces, text }
}

/// 自己写出来的路径，点按 `f` 换位置。
fn remap(d: &str, f: impl Fn(f64, f64) -> (f64, f64), flips: bool, swaps: bool) -> String {
    let mut out = String::with_capacity(d.len() + 8);
    let mut rest = d;
    while let Some(c) = rest.chars().next() {
        rest = &rest[1..];
        let end = rest
            .find(|c: char| c.is_ascii_uppercase())
            .unwrap_or(rest.len());
        let v: Vec<f64> = rest[..end].split(' ').filter_map(number).collect();
        rest = &rest[end..];
        out.push(c);
        if c == 'A' && v.len() == 7 {
            let (x, y) = f(v[5], v[6]);
            let (a, b) = if swaps { (v[1], v[0]) } else { (v[0], v[1]) };
            let sweep = if flips { 1.0 - v[4] } else { v[4] };
            let _ = write!(out, "{a} {b} 0 {} {sweep} {} {}", v[3], n(x), n(y));
        } else {
            let mut first = true;
            for p in v.chunks_exact(2) {
                let (x, y) = f(p[0], p[1]);
                let _ = write!(out, "{}{} {}", if first { "" } else { " " }, n(x), n(y));
                first = false;
            }
        }
    }
    out
}

pub fn adjustments(list: Option<&El>) -> Adjust {
    list.iter()
        .flat_map(|l| l.all("gd"))
        .filter_map(|g| {
            Some((
                g.at("name")?.to_owned(),
                number(g.at("fmla")?.strip_prefix("val ")?)?,
            ))
        })
        .collect()
}

/// 自己画的形状（`custGeom`）。
pub fn custom(e: &El, w: f64, h: f64) -> Outline {
    // 公式按 EMU 算，角度常数和它在一个量级。
    const EMU: f64 = 12700.0;
    let mut names = Guides::new(w * EMU, h * EMU);
    for list in ["avLst", "gdLst"] {
        for g in e.kid(list).iter().flat_map(|l| l.all("gd")) {
            if let (Some(name), Some(f)) = (g.at("name"), g.at("fmla")) {
                let v = names.formula(f);
                names.0.insert(name.to_owned(), v);
            }
        }
    }
    let mut o = Outline::default();
    for p in e.kid("pathLst").iter().flat_map(|l| l.all("path")) {
        let (pw, ph) = (p.num("w").unwrap_or(0.0), p.num("h").unwrap_or(0.0));
        let kx = if pw > 0.0 { w / pw } else { 1.0 / EMU };
        let ky = if ph > 0.0 { h / ph } else { 1.0 / EMU };
        let tone = match p.at("fill") {
            Some("none") => Tone::Empty,
            Some("lighten") => Tone::Shade(0.4),
            Some("lightenLess") => Tone::Shade(0.2),
            Some("darken") => Tone::Shade(-0.4),
            Some("darkenLess") => Tone::Shade(-0.2),
            _ => Tone::Plain,
        };
        o.add(tone, p.flag("stroke").unwrap_or(true), |d| {
            for k in &p.kids {
                let pts: Vec<(f64, f64)> = k
                    .all("pt")
                    .map(|t| {
                        (
                            names.value(t.at("x").unwrap_or("0")) * kx,
                            names.value(t.at("y").unwrap_or("0")) * ky,
                        )
                    })
                    .collect();
                match (&*k.name, &pts[..]) {
                    ("moveTo", [p, ..]) => {
                        d.m(p.0, p.1);
                    }
                    ("lnTo", [p, ..]) => {
                        d.l(p.0, p.1);
                    }
                    ("cubicBezTo", [a, b, c, ..]) => {
                        d.c(*a, *b, *c);
                    }
                    ("quadBezTo", [a, b, ..]) => {
                        d.q(*a, *b);
                    }
                    ("arcTo", _) => {
                        let v = |n: &str| names.value(k.at(n).unwrap_or("0"));
                        d.arc(
                            v("wR") * kx,
                            v("hR") * ky,
                            v("stAng") / 60000.0,
                            v("swAng") / 60000.0,
                        );
                    }
                    ("close", _) => {
                        d.z();
                    }
                    _ => {}
                }
            }
        });
    }
    if let Some(r) = e.kid("rect") {
        let v = |n: &str| names.value(r.at(n).unwrap_or("0")) / EMU;
        o.text = [v("l"), v("t"), w - v("r"), h - v("b")].map(|t| t.clamp(0.0, w.max(h)));
        if o.text[0] + o.text[2] >= w || o.text[1] + o.text[3] >= h {
            o.text = [0.0; 4];
        }
    }
    o
}

/// 形状公式里的变量。
struct Guides(HashMap<String, f64>);

impl Guides {
    fn new(w: f64, h: f64) -> Guides {
        let (s, l) = (w.min(h), w.max(h));
        let mut m: HashMap<String, f64> = [
            ("l", 0.0),
            ("t", 0.0),
            ("r", w),
            ("b", h),
            ("w", w),
            ("h", h),
            ("hc", w / 2.0),
            ("vc", h / 2.0),
            ("ss", s),
            ("ls", l),
            ("cd2", 10_800_000.0),
            ("cd4", 5_400_000.0),
            ("cd8", 2_700_000.0),
            ("3cd4", 16_200_000.0),
            ("3cd8", 8_100_000.0),
            ("5cd8", 13_500_000.0),
            ("7cd8", 18_900_000.0),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
        for k in [2, 3, 4, 5, 6, 8, 10, 12, 16, 32] {
            for (name, v) in [("wd", w), ("hd", h), ("ssd", s)] {
                m.insert(format!("{name}{k}"), v / f64::from(k));
            }
        }
        Guides(m)
    }

    fn value(&self, s: &str) -> f64 {
        self.0.get(s).copied().or_else(|| number(s)).unwrap_or(0.0)
    }

    fn formula(&self, f: &str) -> f64 {
        let mut p = f.split_whitespace();
        let op = p.next().unwrap_or("");
        let v: Vec<f64> = p.map(|s| self.value(s)).collect();
        let a = |i: usize| v.get(i).copied().unwrap_or(0.0);
        // 角度的单位是 1/60000 度。
        let rad = |x: f64| (x / 60000.0).to_radians();
        let deg = |x: f64| x.to_degrees() * 60000.0;
        let r = match op {
            "val" => a(0),
            "*/" => a(0) * a(1) / a(2),
            "+-" => a(0) + a(1) - a(2),
            "+/" => (a(0) + a(1)) / a(2),
            "?:" => {
                if a(0) > 0.0 {
                    a(1)
                } else {
                    a(2)
                }
            }
            "abs" => a(0).abs(),
            "at2" => deg(a(1).atan2(a(0))),
            "cat2" => a(0) * a(2).atan2(a(1)).cos(),
            "sat2" => a(0) * a(2).atan2(a(1)).sin(),
            "cos" => a(0) * rad(a(1)).cos(),
            "sin" => a(0) * rad(a(1)).sin(),
            "tan" => a(0) * rad(a(1)).tan(),
            "max" => a(0).max(a(1)),
            "min" => a(0).min(a(1)),
            "mod" => (a(0).powi(2) + a(1).powi(2) + a(2).powi(2)).sqrt(),
            "pin" => a(1).max(a(0)).min(a(2)),
            "sqrt" => a(0).max(0.0).sqrt(),
            _ => 0.0,
        };
        if r.is_finite() { r } else { 0.0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrows_point_where_they_should() {
        let a = Adjust::new();
        let d = |name| preset(name, 100.0, 50.0, &a).pieces[0].d.clone();
        assert!(d("rightArrow").contains("L100 25"));
        assert!(d("leftArrow").contains("L0 25"));
        assert!(d("upArrow").contains("L50 0"));
        assert!(d("downArrow").contains("L50 50"));
    }

    #[test]
    fn arcs_end_where_they_should() {
        let mut p = Pen::default();
        p.m(0.0, 50.0).arc(50.0, 50.0, 180.0, 90.0);
        assert!((p.x - 50.0).abs() < 1e-6 && p.y.abs() < 1e-6);
    }

    #[test]
    fn formulas() {
        let g = Guides::new(200.0, 100.0);
        assert_eq!(g.formula("*/ w 1 4"), 50.0);
        assert_eq!(g.formula("pin 0 150 ss"), 100.0);
        assert!((g.formula("cos 10 cd2") + 10.0).abs() < 1e-9);
    }
}
