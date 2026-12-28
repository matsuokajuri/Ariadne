//! 形状的轮廓：Office 里预先定好的那些（箭头、标注、流程图……）和自己画的。

use std::collections::HashMap;
use std::fmt::Write;

use specular_drawpage::kurbo::{Affine, BezPath, PathEl};

use super::draw::r2;
use super::xml::{El, number};

mod figures;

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
        self.arc_as(rx, ry, (rx, ry), from, sweep)
    }
    /// 同上，角度是在半径为 `k` 的椭圆上量的（图案拉伸以前的样子）。
    fn arc_as(
        &mut self,
        rx: f64,
        ry: f64,
        (kx, ky): (f64, f64),
        from: f64,
        sweep: f64,
    ) -> &mut Self {
        if rx <= 0.0 || ry <= 0.0 || sweep == 0.0 {
            return self;
        }
        // 角度是按没压扁的圆量的，换成参数角。
        let t = |deg: f64| {
            let a = deg.to_radians();
            (a.sin() * kx).atan2(a.cos() * ky)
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

    /// 离中线 `mid` 的距离放大：横着 `kx` 倍，竖着 `ky` 倍（其中一个是 1）。
    fn wider(mut self, mid: f64, kx: f64, ky: f64) -> Outline {
        let f = |x: f64, y: f64| {
            let k = |v: f64, k: f64| if k == 1.0 { v } else { mid + (v - mid) * k };
            (k(x, kx), k(y, ky))
        };
        for p in &mut self.pieces {
            p.d = remap(&p.d, f, false, false);
        }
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
    if let Some(o) = figures::figure(name, w, h, adjust) {
        return o;
    }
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
        // 老格式的梯形上边宽。
        "oldTrapezoid" => turned(preset("trapezoid", w, h, adjust), "over"),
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
        // 角顶到框边上。
        "decagon" => star(w, h, 10, None, 180.0).wider(cy, 1.0, 1.05146),
        "dodecagon" => {
            let k = 1.0 / 15f64.to_radians().cos();
            star(w, h, 12, None, 165.0)
                .wider(cy, 1.0, k)
                .wider(cx, k, 1.0)
        }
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
        "star6" => star(w, h, 6, Some(a1(28868.0) * 2.0), -90.0)
            .wider(cx, get("hf", 115_470.0) / 100_000.0, 1.0)
            .inset(w * 0.2113, h * 0.25, w * 0.2113, h * 0.25),
        "star8" => {
            star(w, h, 8, Some(a1(37500.0) * 2.0), -90.0).inset(w * 0.2, h * 0.2, w * 0.2, h * 0.2)
        }
        "star10" => star(w, h, 10, Some(a1(42533.0) * 2.0), -90.0)
            .wider(cx, get("hf", 105_146.0) / 100_000.0, 1.0)
            .inset(w * 0.2, h * 0.2, w * 0.2, h * 0.2),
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
            // 尖比身子长的，中间没有放字的地方，用整个框。
            let side = if x * 2.0 < w { x } else { 0.0 };
            polygon(&[
                (0.0, 0.0),
                (w - x, 0.0),
                (w, cy),
                (w - x, h),
                (0.0, h),
                (x, cy),
            ])
            .inset(side, 0.0, side, 0.0)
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
        "leftUpArrow" => {
            let a2 = a2(25000.0).clamp(0.0, 0.5);
            let a1 = a1(25000.0).clamp(0.0, a2 * 2.0);
            let x1 = ss * a3(25000.0).clamp(0.0, 1.0 - a2 * 2.0);
            let (hw, t) = (ss * a2, ss * a1 / 2.0);
            let (x4, y4) = (w - hw, h - hw);
            polygon(&[
                (0.0, y4),
                (x1, y4 - hw),
                (x1, y4 - t),
                (x4 - t, y4 - t),
                (x4 - t, x1),
                (x4 - hw, x1),
                (x4, 0.0),
                (w, x1),
                (x4 + t, x1),
                (x4 + t, y4 + t),
                (x1, y4 + t),
                (x1, h),
            ])
            .inset(x1 / 2.0, y4 - t, hw - t, hw - t)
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
        "leftRightArrowCallout" | "upDownArrowCallout" => {
            let upright = name == "upDownArrowCallout";
            let (w, h) = if upright { (h, w) } else { (w, h) };
            let c = h / 2.0;
            let hw = (ss * a2(25000.0)).clamp(0.0, c);
            let t = (ss * a1(25000.0) / 2.0).clamp(0.0, hw);
            let x = (ss * a3(25000.0)).clamp(0.0, w / 2.0);
            let half = (w * a4(48123.0) / 2.0).clamp(0.0, w / 2.0 - x);
            let (x2, x3) = (w / 2.0 - half, w / 2.0 + half);
            let o = polygon(&[
                (0.0, c),
                (x, c - hw),
                (x, c - t),
                (x2, c - t),
                (x2, 0.0),
                (x3, 0.0),
                (x3, c - t),
                (w - x, c - t),
                (w - x, c - hw),
                (w, c),
                (w - x, c + hw),
                (w - x, c + t),
                (x3, c + t),
                (x3, h),
                (x2, h),
                (x2, c + t),
                (x, c + t),
                (x, c + hw),
            ])
            .inset(x2, 0.0, x2, 0.0);
            if upright { turned(o, "down") } else { o }
        }
        "quadArrowCallout" => {
            let a2 = a2(18515.0).clamp(0.0, 0.5);
            let a1 = a1(18515.0).clamp(0.0, a2 * 2.0);
            let a3 = a3(18515.0).clamp(0.0, 0.5 - a2);
            let a4 = a4(48123.0).clamp(a1.min(1.0 - a3 * 2.0), 1.0 - a3 * 2.0);
            let (hw, t, x) = (ss * a2, ss * a1 / 2.0, ss * a3);
            let (dx, dy) = (w * a4 / 2.0, h * a4 / 2.0);
            // 一个角上的六个点，其余三个角是它的镜像。
            let corner = [
                (0.0, cy),
                (x, cy - hw),
                (x, cy - t),
                (cx - dx, cy - t),
                (cx - dx, cy - dy),
                (cx - t, cy - dy),
                (cx - t, x),
                (cx - hw, x),
                (cx, 0.0),
            ];
            let right = corner.iter().rev().skip(1).map(|p| (w - p.0, p.1));
            let top: Vec<_> = corner.iter().copied().chain(right).collect();
            let under = top.iter().rev().skip(1).map(|p| (p.0, h - p.1));
            let all: Vec<_> = top.iter().copied().chain(under).collect();
            polygon(&all).inset(cx - dx, cy - dy, cx - dx, cy - dy)
        }
        "circularArrow" | "leftCircularArrow" | "leftRightCircularArrow" => {
            let d = match name {
                "circularArrow" => (1_142_319.0, 20_457_681.0, 10_800_000.0),
                "leftCircularArrow" => (-1_142_319.0, 1_142_319.0, 10_800_000.0),
                _ => (1_142_319.0, 20_457_681.0, 11_942_319.0),
            };
            let angle = |k: &str, d: f64| get(k, d) / 60000.0;
            let tip = angle("adj2", d.0).clamp(-90.0, 90.0);
            let (en, st) = (angle("adj3", d.1), angle("adj4", d.2));
            let head = ss * get("adj5", 12500.0).clamp(0.0, 25000.0) / 100_000.0;
            let t = (ss * a1(12500.0) / 2.0).clamp(0.0, head);
            let (rx, ry) = (cx - head, cy - head);
            let sweep = if name == "leftCircularArrow" {
                -(st - en).rem_euclid(360.0)
            } else {
                (en - st).rem_euclid(360.0)
            };
            // 环带的中线往外 `by`，角度 `deg` 的那一点。
            let at = |by: f64, deg: f64| {
                let p = on_ellipse(cx, cy, rx, ry, deg);
                let a = deg.to_radians();
                (p.0 + by * a.cos(), p.1 + by * a.sin())
            };
            whole(|d| {
                let go = |d: &mut Pen, p: (f64, f64)| {
                    d.l(p.0, p.1);
                };
                if name == "leftRightCircularArrow" {
                    let (a, b) = (at(-head, st), at(0.0, st - tip));
                    d.m(at(-t, st).0, at(-t, st).1).l(a.0, a.1).l(b.0, b.1);
                    go(d, at(head, st));
                    go(d, at(t, st));
                } else {
                    let a = at(t, st);
                    d.m(a.0, a.1);
                }
                d.arc(rx + t, ry + t, st, sweep);
                go(d, at(head, en));
                go(d, at(0.0, en + tip));
                go(d, at(-head, en));
                go(d, at(-t, en));
                d.arc(rx - t, ry - t, en, -sweep).z();
            })
        }
        "swooshArrow" => {
            let up = h * a1(25000.0).clamp(0.0, 0.75);
            let x = w - (ss * a2(16667.0)).clamp(0.0, w * 0.7);
            // 箭头朝右上斜一点。
            let lean = (90.0f64 / 14.0).to_radians().tan();
            let y = ss / 8.0;
            let (fx, fy) = (x + up * lean, y + up);
            let (ex, ey) = (fx + y * lean, fy + y);
            whole(|d| {
                d.m(0.0, h)
                    .q((w / 6.0, h / 3.0), (x, y))
                    .l(x - y * lean, 0.0)
                    .l(w, ey / 2.0 - h / 20.0)
                    .l(ex, ey)
                    .l(fx, fy)
                    .q((w / 4.0, fy + h / 12.0), (0.0, h))
                    .z();
            })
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
        "curvedConnector3" => {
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
            .inset(
                0.0,
                if w > h { h - t } else { 0.0 },
                if w > h { 0.0 } else { w - s },
                0.0,
            )
        }
        "diagStripe" => {
            let k = a1(50000.0);
            polygon(&[(0.0, h * k), (w * k, 0.0), (w, 0.0), (0.0, h)]).inset(
                0.0,
                0.0,
                w * (1.0 - k) / 2.0,
                h * (1.0 - k) / 2.0,
            )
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
            let top = if name == "can" {
                Tone::Shade(0.2)
            } else {
                Tone::Plain
            };
            o.add(top, true, |d| ellipse(d, cx, r, cx, r));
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
            for (k, shade) in [0.2, -0.4, -0.2, 0.4].into_iter().enumerate() {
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
                .c((w * 0.7083, -h / 3.0), (w * 1.5208, h / 4.0), (cx, h));
            d.c(
                (-w * 0.5208, h / 4.0),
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
            let k = 0.5 - a1(25000.0).clamp(0.125, 0.46875);
            // 字放在圆里最大的方框里。
            let room = 0.5 - k * std::f64::consts::FRAC_1_SQRT_2;
            // 尖在外圈，底边在离心 `g` 的地方。
            let near = |v: f64| (0.5 - k * v / 32768.0) * 0.75;
            let (far, side) = (near(30274.0), near(12540.0));
            let e = 0.036_62;
            let (x, y) = (18436.0 / 21600.0, 3163.0 / 21600.0);
            whole(|d| {
                let mut ray = |v: [(f64, f64); 3]| {
                    d.many(&v.map(|(x, y)| (x * w, y * h))).z();
                };
                for (up, over) in [(false, false), (true, false), (false, true), (true, true)] {
                    let f = |p: (f64, f64)| {
                        let p = if over { (p.1, p.0) } else { p };
                        if up { (1.0 - p.0, 1.0 - p.1) } else { p }
                    };
                    ray([
                        (1.0, 0.5),
                        (1.0 - far, 1.0 - side - 0.125),
                        (1.0 - far, side + 0.125),
                    ]
                    .map(f));
                }
                for (right, low) in [(true, false), (false, false), (false, true), (true, true)] {
                    ray(
                        [(x, y), (1.0 - far - e, side + e), (1.0 - side - e, far + e)].map(
                            |(x, y)| {
                                (
                                    if right { x } else { 1.0 - x },
                                    if low { 1.0 - y } else { y },
                                )
                            },
                        ),
                    );
                }
                ellipse(d, cx, cy, w * k, h * k);
            })
            .inset(w * room, h * room, w * room, h * room)
        }
        "moon" => {
            let k = a1(50000.0).clamp(0.0, 0.875);
            whole(|d| {
                // 里面那条是过两个尖和 `k` 的圆弧，和外框一起压扁。
                let c = (2.0 - k * k) / (2.0 * (1.0 - k));
                let a = 1f64.atan2(c - 1.0).to_degrees();
                d.m(w, h).arc(w, cy, 90.0, 180.0);
                d.arc_as(w * (c - k), cy * (c - k), (1.0, 1.0), 180.0 + a, -2.0 * a)
                    .z();
            })
            .inset(w * k * 0.29, h * 0.15, w * (1.0 - k), h * 0.15)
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
            // 一到三段的引线，没写的时候往左下伸。
            let default: [&[f64]; 3] = [
                &[18750.0, -8333.0, 112_500.0, -38333.0],
                &[18750.0, -8333.0, 18750.0, -16667.0, 112_500.0, -46667.0],
                &[
                    18750.0, -8333.0, 18750.0, -16667.0, 100_000.0, -16667.0, 112_963.0, -8333.0,
                ],
            ];
            let default = match name.as_bytes().last() {
                Some(b'2') => default[1],
                Some(b'3') => default[2],
                _ => default[0],
            };
            let v: Vec<_> = (0..default.len() / 2)
                .map(|i| {
                    let g = |k: usize| get(&format!("adj{}", k + 1), default[k]) / 100_000.0;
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
        "leftRightRibbon" => {
            let a3 = a3(16667.0).clamp(0.0, 0.33333);
            let a1 = a1(50000.0).clamp(0.0, 1.0 - a3);
            let fold = w / 32.0;
            let x1 = (ss * a2(50000.0)).clamp(0.0, cx - fold);
            let (dy, down) = (h * a1 / 2.0, h * a3 / 2.0);
            let r = a3 * ss / 4.0;
            // 左半条的上沿、箭头尖、下沿；右半条是它转半圈。
            let ly1 = cy - down - dy;
            let ly2 = ly1 + dy;
            let ly3 = ly2 * 2.0 - ly1;
            let ly4 = ly2 * 2.0;
            let edge = |d: &mut Pen| {
                d.m(0.0, ly2)
                    .l(x1, 0.0)
                    .l(x1, ly1)
                    .l(cx, ly1)
                    .arc(fold, r, 270.0, 180.0)
                    .arc(fold, r, 270.0, -180.0)
                    .l(w - x1, h - ly3)
                    .l(w - x1, h - ly4)
                    .l(w, h - ly2)
                    .l(w - x1, h)
                    .l(w - x1, h - ly1)
                    .l(cx, h - ly1)
                    .arc(fold, r, 90.0, 90.0)
                    .l(cx - fold, ly3)
                    .l(x1, ly3)
                    .l(x1, ly4)
                    .z();
            };
            let mut o = Outline::default();
            o.add(Tone::Plain, false, edge);
            o.add(Tone::Shade(-0.2), false, |d| {
                d.m(cx + fold, ly1 + r)
                    .arc(fold, r, 0.0, 90.0)
                    .arc(fold, r, 270.0, -180.0)
                    .l(cx + fold, h - ly3)
                    .z();
            });
            o.add(Tone::Empty, true, |d| {
                edge(d);
                d.m(cx + fold, ly1 + r)
                    .l(cx + fold, h - ly3)
                    .m(cx - fold, h - ly1 - r)
                    .l(cx - fold, ly3);
            });
            o.inset(x1, ly1, x1, ly1)
        }
        "wave" | "doubleWave" => {
            let k = h * a1(if name == "wave" { 12500.0 } else { 6250.0 });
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
        "flowChartOfflineStorage" => {
            let mut o = polygon(&[(0.0, 0.0), (w, 0.0), (cx, h)]);
            o.add(Tone::Empty, true, |d| {
                d.m(w * 0.4, h * 0.8).l(w * 0.6, h * 0.8);
            });
            o.inset(w / 4.0, 0.0, w / 4.0, cy)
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
        "flowChartDisplay" => whole(|d| {
            d.m(0.0, cy)
                .l(w / 6.0, 0.0)
                .l(w * 5.0 / 6.0, 0.0)
                .arc(w / 6.0, cy, 270.0, 180.0)
                .l(w / 6.0, h)
                .z();
        })
        .inset(w / 6.0, 0.0, w / 6.0, 0.0),
        "chartPlus" | "chartStar" | "chartX" => {
            let mut o = Outline::default();
            o.add(Tone::Plain, false, |d| {
                d.many(&[(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)]).z();
            });
            o.add(Tone::Empty, true, |d| {
                if name != "chartPlus" {
                    d.m(0.0, 0.0).l(w, h).m(0.0, h).l(w, 0.0);
                }
                if name != "chartX" {
                    d.m(cx, 0.0).l(cx, h);
                }
                if name == "chartPlus" {
                    d.m(0.0, cy).l(w, cy);
                }
            });
            o
        }
        "cornerTabs" | "squareTabs" | "plaqueTabs" => {
            // 四个角上各一小块，边长是对角线的二十分之一。
            let r = w.hypot(h) / 20.0;
            whole(|d| {
                for (x, y, start) in [
                    (0.0, 0.0, 0.0),
                    (w, 0.0, 90.0),
                    (w, h, 180.0),
                    (0.0, h, 270.0),
                ] {
                    let (sx, sy) = (if x > 0.0 { -r } else { r }, if y > 0.0 { -r } else { r });
                    match name {
                        "cornerTabs" => d.many(&[(x, y), (x + sx, y), (x, y + sy)]),
                        "squareTabs" => {
                            d.many(&[(x, y), (x + sx, y), (x + sx, y + sy), (x, y + sy)])
                        }
                        _ => {
                            let a = if start % 180.0 == 0.0 {
                                (x + sx, y)
                            } else {
                                (x, y + sy)
                            };
                            d.m(x, y).l(a.0, a.1).arc(r, r, start, 90.0)
                        }
                    }
                    .z();
                }
            })
        }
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

type Point = (f64, f64);

/// 路径里的一段，都化成三次曲线。
fn cubic(op: char, v: &[f64], from: Point) -> Option<[Point; 4]> {
    let mix = |a: Point, b: Point, k: f64| (a.0 + (b.0 - a.0) * k, a.1 + (b.1 - a.1) * k);
    Some(match (op, v) {
        ('L', &[x, y]) => [
            from,
            mix(from, (x, y), 1.0 / 3.0),
            mix(from, (x, y), 2.0 / 3.0),
            (x, y),
        ],
        ('C', &[a, b, c, d, x, y]) => [from, (a, b), (c, d), (x, y)],
        ('Q', &[a, b, x, y]) => {
            let k = 2.0 / 3.0;
            [from, mix(from, (a, b), k), mix((x, y), (a, b), k), (x, y)]
        }
        // 画笔写的弧都不超过四分之一圈。
        ('A', &[rx, ry, _, _, sweep, x, y]) if rx > 0.0 && ry > 0.0 => {
            let (a, b) = ((from.0 / rx, from.1 / ry), (x / rx, y / ry));
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let half = (dx.hypot(dy) / 2.0).min(1.0).asin();
            let k = 4.0 / 3.0 * (half / 2.0).tan();
            let (along, turn) = (dy.atan2(dx), if sweep > 0.5 { half } else { -half });
            let (p, q) = (along - turn, along + turn);
            [
                from,
                ((a.0 + k * p.cos()) * rx, (a.1 + k * p.sin()) * ry),
                ((b.0 - k * q.cos()) * rx, (b.1 - k * q.sin()) * ry),
                (x, y),
            ]
        }
        _ => return None,
    })
}

/// 一条不封口的线，拆成一段段曲线，连着原来的画法；封口的、分成几条的返回 `None`。
fn steps(d: &str) -> Option<Vec<(char, [Point; 4])>> {
    let mut parts: Vec<(char, [Point; 4])> = Vec::new();
    let mut at = (0.0, 0.0);
    let mut rest = d;
    while let Some(op) = rest.chars().next() {
        let to = rest[1..]
            .find(|c: char| c.is_ascii_uppercase())
            .map_or(rest.len(), |i| i + 1);
        let v: Vec<f64> = rest[1..to].split(' ').filter_map(number).collect();
        rest = &rest[to..];
        if op == 'M' {
            if !parts.is_empty() {
                return None;
            }
            at = (*v.first()?, *v.get(1)?);
            continue;
        }
        let c = cubic(op, &v, at)?;
        at = c[3];
        parts.push((op, c));
    }
    Some(parts)
}

/// 曲线上的一点。
fn point(c: &[Point; 4], t: f64) -> Point {
    let s = 1.0 - t;
    let k = [s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t];
    c.iter()
        .zip(k)
        .fold((0.0, 0.0), |p, (q, k)| (p.0 + q.0 * k, p.1 + q.1 * k))
}

/// 一条不封口的线往旁边挪 `by`：正的往前进方向的右边。
pub fn aside(d: &str, by: f64) -> Option<String> {
    let parts = steps(d)?;
    let mut line = vec![parts.first()?.1[0]];
    for (op, c) in &parts {
        let n = if *op == 'L' { 1 } else { 16 };
        line.extend((1..=n).map(|i| point(c, f64::from(i) / f64::from(n))));
    }
    line.dedup_by(|a, b| (a.0 - b.0).hypot(a.1 - b.1) < 1e-6);
    let sides: Vec<Point> = line
        .windows(2)
        .map(|w| {
            let (dx, dy) = (w[1].0 - w[0].0, w[1].1 - w[0].1);
            let l = dx.hypot(dy);
            (-dy / l, dx / l)
        })
        .collect();
    let mut out = String::new();
    for (i, p) in line.iter().enumerate() {
        let (a, b) = (
            *sides.get(i.wrapping_sub(1)).or(sides.first())?,
            *sides.get(i).or(sides.last())?,
        );
        // 拐角处挪到两条平行线的交点；折回来的角不往外伸。
        let k = by / (1.0 + a.0 * b.0 + a.1 * b.1).max(0.3);
        let _ = write!(
            out,
            "{}{} {}",
            if i == 0 { 'M' } else { 'L' },
            r2(p.0 + (a.0 + b.0) * k),
            r2(p.1 + (a.1 + b.1) * k)
        );
    }
    Some(out)
}

/// 一条不封口的线，从两头各剪掉一截，给箭头让出地方；封口的、分成几条的、太短的不剪。
pub fn trim(d: &str, start: f64, end: f64) -> Option<String> {
    let mut parts: Vec<[Point; 4]> = steps(d)?.into_iter().map(|s| s.1).collect();
    const STEPS: u32 = 48;
    let long = |c: &[Point; 4]| -> f64 {
        (1..=STEPS)
            .map(|i| {
                let (a, b) = (
                    point(c, f64::from(i - 1) / f64::from(STEPS)),
                    point(c, f64::from(i) / f64::from(STEPS)),
                );
                (b.0 - a.0).hypot(b.1 - a.1)
            })
            .sum()
    };
    if parts.iter().map(long).sum::<f64>() <= (start + end) * 1.01 {
        return None;
    }
    let back = |c: [Point; 4]| [c[3], c[2], c[1], c[0]];
    for cut in [end, start] {
        // 先剪尾，再掉过头来剪头。
        let mut left = cut;
        while left > 0.0 {
            let c = *parts.last()?;
            let l = long(&c);
            if l <= left {
                left -= l;
                parts.pop();
                continue;
            }
            // 从末尾往回走够 `left`，在那儿断开。
            let (mut t, mut p) = (1.0, c[3]);
            while left > 0.0 && t > 0.0 {
                let next = t - 1.0 / f64::from(STEPS);
                let q = point(&c, next.max(0.0));
                let step = (p.0 - q.0).hypot(p.1 - q.1);
                if step >= left {
                    t -= left / step.max(1e-9) / f64::from(STEPS);
                    break;
                }
                left -= step;
                (t, p) = (next, q);
            }
            let mix = |a: Point, b: Point| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
            let (a, b, e) = (mix(c[0], c[1]), mix(c[1], c[2]), mix(c[2], c[3]));
            let (f, g) = (mix(a, b), mix(b, e));
            *parts.last_mut()? = [c[0], a, f, mix(f, g)];
            break;
        }
        parts = parts.into_iter().rev().map(back).collect();
    }
    let mut pen = Pen::default();
    pen.m(parts.first()?[0].0, parts.first()?[0].1);
    for c in &parts {
        // 直线还写成直线。
        let (dx, dy) = (c[3].0 - c[0].0, c[3].1 - c[0].1);
        let off = |p: Point| (dx * (p.1 - c[0].1) - dy * (p.0 - c[0].0)).abs();
        if off(c[1]) + off(c[2]) <= 1e-3 * dx.hypot(dy) {
            pen.l(c[3].0, c[3].1);
        } else {
            pen.c(c[1], c[2], c[3]);
        }
    }
    Some(pen.d)
}

/// 一条 SVG 路径里的每一笔，坐标从 0～1 放大到 `w` × `h`。
pub fn strokes(d: &str, w: f64, h: f64) -> Vec<BezPath> {
    let Ok(mut p) = BezPath::from_svg(d) else {
        return Vec::new();
    };
    p.apply_affine(Affine::scale_non_uniform(w, h));
    let mut out: Vec<BezPath> = Vec::new();
    for e in p.elements() {
        match (e, out.last_mut()) {
            (PathEl::MoveTo(_), _) | (_, None) => out.push(BezPath::from_vec(vec![*e])),
            (_, Some(o)) => o.push(*e),
        }
    }
    out.retain(|p| p.elements().len() > 1);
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
    use specular_drawpage::kurbo::Shape;

    #[test]
    fn arrows_point_where_they_should() {
        let a = Adjust::new();
        let d = |name| preset(name, 100.0, 50.0, &a).pieces[0].d.clone();
        assert!(d("rightArrow").contains("L100 25"));
        assert!(d("leftArrow").contains("L0 25"));
        assert!(d("upArrow").contains("L50 0"));
        assert!(d("downArrow").contains("L50 50"));
    }

    /// ECMA-376 里全部预设形状的名字。
    const NAMES: &str = "\
        accentBorderCallout1 accentBorderCallout2 accentBorderCallout3 accentCallout1 \
        accentCallout2 accentCallout3 actionButtonBackPrevious actionButtonBeginning \
        actionButtonBlank actionButtonDocument actionButtonEnd actionButtonForwardNext \
        actionButtonHelp actionButtonHome actionButtonInformation actionButtonMovie \
        actionButtonReturn actionButtonSound arc bentArrow bentConnector2 bentConnector3 \
        bentConnector4 bentConnector5 bentUpArrow bevel blockArc borderCallout1 \
        borderCallout2 borderCallout3 bracePair bracketPair callout1 callout2 callout3 can \
        chartPlus chartStar chartX chevron chord circularArrow cloud cloudCallout corner \
        cornerTabs cube curvedConnector2 curvedConnector3 curvedConnector4 curvedConnector5 \
        curvedDownArrow curvedLeftArrow curvedRightArrow curvedUpArrow decagon diagStripe \
        diamond dodecagon donut doubleWave downArrow downArrowCallout ellipse ellipseRibbon \
        ellipseRibbon2 flowChartAlternateProcess flowChartCollate flowChartConnector \
        flowChartDecision flowChartDelay flowChartDisplay flowChartDocument flowChartExtract \
        flowChartInputOutput flowChartInternalStorage flowChartMagneticDisk \
        flowChartMagneticDrum flowChartMagneticTape flowChartManualInput \
        flowChartManualOperation flowChartMerge flowChartMultidocument \
        flowChartOfflineStorage flowChartOffpageConnector flowChartOnlineStorage flowChartOr \
        flowChartPredefinedProcess flowChartPreparation flowChartProcess \
        flowChartPunchedCard flowChartPunchedTape flowChartSort flowChartSummingJunction \
        flowChartTerminator foldedCorner frame funnel gear6 gear9 halfFrame heart heptagon \
        hexagon homePlate horizontalScroll irregularSeal1 irregularSeal2 leftArrow \
        leftArrowCallout leftBrace leftBracket leftCircularArrow leftRightArrow \
        leftRightArrowCallout leftRightCircularArrow leftRightRibbon leftRightUpArrow \
        leftUpArrow lightningBolt line lineInv mathDivide mathEqual mathMinus mathMultiply \
        mathNotEqual mathPlus moon noSmoking nonIsoscelesTrapezoid notchedRightArrow octagon \
        parallelogram pentagon pie pieWedge plaque plaqueTabs plus quadArrow \
        quadArrowCallout rect ribbon ribbon2 rightArrow rightArrowCallout rightBrace \
        rightBracket round1Rect round2DiagRect round2SameRect roundRect rtTriangle \
        smileyFace snip1Rect snip2DiagRect snip2SameRect snipRoundRect squareTabs star10 \
        star12 star16 star24 star32 star4 star5 star6 star7 star8 straightConnector1 \
        stripedRightArrow sun swooshArrow teardrop trapezoid triangle upArrow upArrowCallout \
        upDownArrow upDownArrowCallout uturnArrow verticalScroll wave wedgeEllipseCallout \
        wedgeRectCallout wedgeRoundRectCallout";

    #[test]
    fn every_preset_has_its_own_outline() {
        for (w, h) in [(300.0, 100.0), (60.0, 200.0), (100.0, 100.0)] {
            let whole = preset("rect", w, h, &Adjust::new()).pieces[0].d.clone();
            for name in NAMES.split_whitespace() {
                let o = preset(name, w, h, &Adjust::new());
                let plain = o.pieces.len() == 1 && o.pieces[0].d == whole;
                let square = ["rect", "flowChartProcess", "actionButtonBlank"].contains(&name);
                assert_eq!(plain, square, "{name}");
                // 都是正常的数，离框不会太远（引线、尖角伸出去一些）。
                for p in o.pieces.iter().flat_map(|p| strokes(&p.d, 1.0, 1.0)) {
                    let b = p.bounding_box();
                    let inside = b.x0 > -w * 0.6 && b.y0 > -h * 0.4;
                    assert!(
                        inside && b.x1 < w * 1.6 && b.y1 < h * 1.4,
                        "{name} {w}x{h} {b:?}"
                    );
                }
                assert!(
                    o.text[0] + o.text[2] < w && o.text[1] + o.text[3] < h,
                    "{name}"
                );
            }
        }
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
