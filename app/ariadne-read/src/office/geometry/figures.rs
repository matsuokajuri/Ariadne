//! 卷轴、飘带、弯箭头、云、爆炸形、动作按钮这类不能用几条直线说清楚的形状。
//! 名字和调节点照 ECMA-376 第 20.1.10.56 节。

use super::{Adjust, Outline, Pen, Tone, ellipse, polygon, turn, whole};

/// 角度以六万分之一度计。
const DEG: f64 = 60_000.0;
const DARK: Tone = Tone::Shade(-0.4);
const DIM: Tone = Tone::Shade(-0.2);
const LIGHT: Tone = Tone::Shade(0.4);

/// 一圈弧围成的云，在 43200 见方的框里。
const CLOUD: [[f64; 4]; 11] = [
    [6753.0, 9190.0, -11_429_249.0, 7_426_832.0],
    [5333.0, 7267.0, -8_646_143.0, 5_396_714.0],
    [4365.0, 5945.0, -8_748_475.0, 5_983_381.0],
    [4857.0, 6595.0, -7_859_164.0, 7_034_504.0],
    [5333.0, 7273.0, -4_722_533.0, 6_541_615.0],
    [6775.0, 9220.0, -2_776_035.0, 7_816_140.0],
    [5785.0, 7867.0, 37_501.0, 6_842_000.0],
    [6752.0, 9215.0, 1_347_096.0, 6_910_353.0],
    [7720.0, 10543.0, 3_974_558.0, 4_542_661.0],
    [4360.0, 5918.0, -16_496_525.0, 8_804_134.0],
    [4345.0, 5945.0, -14_809_710.0, 9_151_131.0],
];
/// 云里面的几道短弧：起点，再接一段弧。
const PUFFS: [[f64; 6]; 11] = [
    [4693.0, 26177.0, 4345.0, 5945.0, 5_204_520.0, 1_585_770.0],
    [6928.0, 34899.0, 4360.0, 5918.0, 4_416_628.0, 686_848.0],
    [16478.0, 39090.0, 6752.0, 9215.0, 8_257_449.0, 844_866.0],
    [28827.0, 34751.0, 6752.0, 9215.0, 387_196.0, 959_901.0],
    [34129.0, 22954.0, 5785.0, 7867.0, -4_217_541.0, 4_255_042.0],
    [41798.0, 15354.0, 5333.0, 7273.0, 1_819_082.0, 1_665_090.0],
    [38324.0, 5426.0, 4857.0, 6595.0, -824_660.0, 891_534.0],
    [29078.0, 3952.0, 4857.0, 6595.0, -8_950_887.0, 1_091_722.0],
    [22141.0, 4720.0, 4365.0, 5945.0, -9_809_656.0, 1_061_181.0],
    [14000.0, 5192.0, 6753.0, 9190.0, -4_002_417.0, 739_161.0],
    [4127.0, 15789.0, 6753.0, 9190.0, 9_459_261.0, 711_490.0],
];

/// 两种爆炸形，在 21600 见方的框里。
const BURST: [(f64, f64); 24] = [
    (10800.0, 5800.0),
    (14522.0, 0.0),
    (14155.0, 5325.0),
    (18380.0, 4457.0),
    (16702.0, 7315.0),
    (21097.0, 8137.0),
    (17607.0, 10475.0),
    (21600.0, 13290.0),
    (16837.0, 12942.0),
    (18145.0, 18095.0),
    (14020.0, 14457.0),
    (13247.0, 19737.0),
    (10532.0, 14935.0),
    (8485.0, 21600.0),
    (7715.0, 15627.0),
    (4762.0, 17617.0),
    (5667.0, 13937.0),
    (135.0, 14587.0),
    (3722.0, 11775.0),
    (0.0, 8615.0),
    (4627.0, 7617.0),
    (370.0, 2295.0),
    (7312.0, 6320.0),
    (8352.0, 2295.0),
];
const BURST_2: [(f64, f64); 28] = [
    (11462.0, 4342.0),
    (14790.0, 0.0),
    (14525.0, 5777.0),
    (18007.0, 3172.0),
    (16380.0, 6532.0),
    (21600.0, 6645.0),
    (16985.0, 9402.0),
    (18270.0, 11290.0),
    (16380.0, 12310.0),
    (18877.0, 15632.0),
    (14640.0, 14350.0),
    (14942.0, 17370.0),
    (12180.0, 15935.0),
    (11612.0, 18842.0),
    (9872.0, 17370.0),
    (8700.0, 19712.0),
    (7527.0, 18125.0),
    (4917.0, 21600.0),
    (4805.0, 18240.0),
    (1285.0, 17825.0),
    (3330.0, 15370.0),
    (0.0, 12877.0),
    (3935.0, 11592.0),
    (1172.0, 8270.0),
    (5372.0, 7817.0),
    (4502.0, 3625.0),
    (8550.0, 6382.0),
    (9722.0, 1887.0),
];

/// 画得出来的给轮廓，不归这里管的给 `None`。
pub(super) fn figure(name: &str, w: f64, h: f64, adjust: &Adjust) -> Option<Outline> {
    let adj = |i: usize, d: f64| {
        adjust
            .get(&format!("adj{i}"))
            .or_else(|| adjust.get("adj").filter(|_| i == 1))
            .copied()
            .unwrap_or(d)
            / 100_000.0
    };
    let ss = w.min(h);
    let (cx, cy) = (w / 2.0, h / 2.0);
    Some(match name {
        "ribbon" => ribbon(w, h, adj(1, 16667.0), adj(2, 50000.0)),
        "ribbon2" => turn(ribbon(w, h, adj(1, 16667.0), adj(2, 50000.0)), w, h, "over"),
        "ellipseRibbon" | "ellipseRibbon2" => {
            let o = arched(w, h, [adj(1, 25000.0), adj(2, 50000.0), adj(3, 12500.0)]);
            if name == "ellipseRibbon" {
                o
            } else {
                turn(o, w, h, "over")
            }
        }
        "verticalScroll" => scroll(w, h, adj(1, 12500.0)),
        "horizontalScroll" => turn(scroll(h, w, adj(1, 12500.0)), w, h, "flat"),
        "curvedRightArrow" | "curvedLeftArrow" | "curvedDownArrow" | "curvedUpArrow" => {
            let side = matches!(name, "curvedDownArrow" | "curvedUpArrow");
            let (a, b) = if side { (h, w) } else { (w, h) };
            let o = curved_arrow(a, b, [adj(1, 25000.0), adj(2, 50000.0), adj(3, 25000.0)]);
            match name {
                "curvedLeftArrow" => turn(o, w, h, "left"),
                "curvedDownArrow" => turn(o, w, h, "flat"),
                "curvedUpArrow" => turn(turn(o, w, h, "flat"), w, h, "over"),
                _ => o,
            }
        }
        "curvedConnector4" => {
            let (x2, y4) = (w * adj(1, 50000.0), h * adj(2, 50000.0));
            let (x3, y1) = (f64::midpoint(w, x2), y4 / 2.0);
            line(|d| {
                d.m(0.0, 0.0)
                    .c((x2 / 2.0, 0.0), (x2, y1 / 2.0), (x2, y1))
                    .c(
                        (x2, f64::midpoint(y1, y4)),
                        (f64::midpoint(x2, x3), y4),
                        (x3, y4),
                    )
                    .c(
                        (f64::midpoint(x3, w), y4),
                        (w, f64::midpoint(h, y4)),
                        (w, h),
                    );
            })
        }
        "curvedConnector5" => {
            let (x3, y4, x6) = (
                w * adj(1, 50000.0),
                h * adj(2, 50000.0),
                w * adj(3, 50000.0),
            );
            let (y1, x5, y5) = (y4 / 2.0, f64::midpoint(x3, x6), f64::midpoint(h, y4));
            line(|d| {
                d.m(0.0, 0.0)
                    .c((x3 / 2.0, 0.0), (x3, y1 / 2.0), (x3, y1))
                    .c(
                        (x3, f64::midpoint(y1, y4)),
                        (f64::midpoint(x3, x5), y4),
                        (x5, y4),
                    )
                    .c(
                        (f64::midpoint(x6, x5), y4),
                        (x6, f64::midpoint(y5, y4)),
                        (x6, y5),
                    )
                    .c(
                        (x6, f64::midpoint(y5, h)),
                        (f64::midpoint(x6, w), h),
                        (w, h),
                    );
            })
        }
        "irregularSeal1" => scaled(&BURST, w, h, [4627.0, 6320.0, 16702.0, 13937.0]),
        "irregularSeal2" => scaled(&BURST_2, w, h, [5372.0, 6382.0, 14640.0, 15935.0]),
        "cloud" => cloud(w, h),
        "cloudCallout" => {
            let mut o = cloud(w, h);
            bubbles(&mut o, w, h, w * adj(1, -20833.0), h * adj(2, 62500.0));
            o
        }
        "flowChartPunchedTape" => whole(|d| {
            let (rx, ry) = (w / 4.0, h / 10.0);
            d.m(0.0, ry)
                .arc(rx, ry, 180.0, -180.0)
                .arc(rx, ry, 180.0, 180.0)
                .l(w, h * 0.9)
                .arc(rx, ry, 0.0, -180.0)
                .arc(rx, ry, 0.0, 180.0)
                .z();
        })
        .inset(0.0, h / 5.0, 0.0, h / 5.0),
        "flowChartMagneticTape" => {
            let low = cy + cy * std::f64::consts::FRAC_1_SQRT_2;
            whole(|d| {
                d.m(cx, h)
                    .arc(cx, cy, 90.0, 270.0)
                    .arc(cx, cy, 0.0, h.atan2(w).to_degrees())
                    .l(w, low)
                    .l(w, h)
                    .z();
            })
            .inset(w * 0.1464, h * 0.1464, w * 0.1464, h * 0.1464)
        }
        "noSmoking" => {
            let t = ss * adj(1, 18750.0).clamp(0.0, 0.5);
            let (rx, ry) = (cx - t, cy - t);
            whole(|d| {
                ellipse(d, cx, cy, cx, cy);
                if rx <= 0.0 || ry <= 0.0 {
                    return;
                }
                // 斜杠从左上到右下，和环一样粗；圈里剩下两块洞。
                let slope = h.atan2(w);
                let far = |a: f64| rx * ry / (ry * a.cos()).hypot(rx * a.sin());
                let half = (t / 2.0).atan2(far(slope));
                let from = slope - half;
                let (x, y) = (far(from) * from.cos(), far(from) * from.sin());
                let sweep = (2.0 * half).to_degrees() - 180.0;
                let from = from.to_degrees();
                d.m(cx + x, cy + y).arc(rx, ry, from, sweep).z();
                d.m(cx - x, cy - y).arc(rx, ry, from - 180.0, sweep).z();
            })
            .inset(w * 0.1464, h * 0.1464, w * 0.1464, h * 0.1464)
        }
        "mathNotEqual" => {
            let t = adj(1, 23520.0).clamp(0.0, 0.5);
            let lean = adjust.get("adj2").copied().unwrap_or(6_600_000.0);
            let gap = adj(3, 11760.0).clamp(0.0, 1.0 - 2.0 * t);
            not_equal(w, h, h * t, lean.clamp(4_200_000.0, 6_600_000.0), h * gap)
        }
        "mathMultiply" => {
            let t = ss * adj(1, 23520.0).clamp(0.0, 0.51965);
            let (long, a) = (w.hypot(h).max(1e-9), h.atan2(w));
            let (sin, cos, tan) = (a.sin(), a.cos(), a.tan().max(1e-9));
            let m = long * (1.0 - 0.51965) / 2.0;
            let (xa, ya) = (cos * m - sin * t / 2.0, sin * m + cos * t / 2.0);
            let (xb, yb) = (cos * m + sin * t / 2.0, sin * m - cos * t / 2.0);
            let yc = (cx - xb) * tan + yb;
            let side = (cy - ya) / tan;
            polygon(&[
                (xa, ya),
                (xb, yb),
                (cx, yc),
                (w - xb, yb),
                (w - xa, ya),
                (w - xa - side, cy),
                (w - xa, h - ya),
                (w - xb, h - yb),
                (cx, h - yc),
                (xb, h - yb),
                (xa, h - ya),
                (xa + side, cy),
            ])
            .inset(xa, yb, xa, yb)
        }
        "bracePair" => {
            let r = ss * adj(1, 8333.0).clamp(0.0, 0.25);
            let left = |d: &mut Pen| {
                d.m(r * 2.0, h)
                    .arc(r, r, 90.0, 90.0)
                    .l(r, cy + r)
                    .arc(r, r, 0.0, -90.0)
                    .arc(r, r, 90.0, -90.0)
                    .l(r, r)
                    .arc(r, r, 180.0, 90.0);
            };
            let right = |d: &mut Pen| {
                d.arc(r, r, 270.0, 90.0)
                    .l(w - r, cy - r)
                    .arc(r, r, 180.0, -90.0)
                    .arc(r, r, 270.0, -90.0)
                    .l(w - r, h - r)
                    .arc(r, r, 0.0, 90.0);
            };
            let mut o = Outline::default();
            // 填色铺满两个括号之间，描边只有括号。
            o.add(Tone::Plain, false, |d| {
                left(d);
                right(d.l(w - r * 2.0, 0.0));
                d.z();
            });
            o.add(Tone::Empty, true, |d| {
                left(d);
                right(d.m(w - r * 2.0, 0.0));
            });
            let k = r * 1.293;
            o.inset(k, r * 0.293, k, r * 0.293)
        }
        "gear6" => gear(w, h, 6, adj(1, 15000.0), adj(2, 3526.0).min(0.05358)),
        "gear9" => gear(w, h, 9, adj(1, 10000.0), adj(2, 1763.0).min(0.02679)),
        "funnel" => {
            let (d8, edge) = (8f64.to_radians(), ss / 20.0);
            let (ry, rx3, ry3) = (h / 4.0, w / 8.0, h / 16.0);
            let turn = |a: f64, b: f64| (b * d8.sin()).atan2(a * d8.cos()).to_degrees();
            let (up, low) = (turn(cx, ry), turn(rx3, ry3));
            whole(|d| {
                d.m(cx - cx * d8.cos(), ry + ry * d8.sin())
                    .arc(cx, ry, 180.0 - up, 180.0 + up * 2.0)
                    .l(cx + rx3 * d8.cos(), h - ry3 + ry3 * d8.sin())
                    .arc(rx3, ry3, low, 180.0 - low * 2.0)
                    .z();
                d.m(edge, ry).arc(cx - edge, ry - edge, 180.0, -360.0).z();
            })
        }
        _ => {
            let kind = name.strip_prefix("actionButton")?;
            button(kind, w, h)
        }
    })
}

/// 只描边、不填色的一条线。
fn line(f: impl FnOnce(&mut Pen)) -> Outline {
    let mut o = Outline::default();
    o.add(Tone::Empty, true, f);
    o
}

/// 21600 见方的框里的点，撑到 `w` × `h`；`text` 是文字框的左、上、右、下。
fn scaled(p: &[(f64, f64)], w: f64, h: f64, text: [f64; 4]) -> Outline {
    let (kx, ky) = (w / 21600.0, h / 21600.0);
    let v: Vec<_> = p.iter().map(|&(x, y)| (x * kx, y * ky)).collect();
    let [l, t, r, b] = text;
    polygon(&v).inset(l * kx, t * ky, w - r * kx, h - b * ky)
}

/// 飘带：字在下面那一段上，两头折到后面去。
fn ribbon(w: f64, h: f64, fold: f64, wide: f64) -> Outline {
    let (fold, wide) = (fold.clamp(0.0, 0.33333), wide.clamp(0.25, 0.75));
    let half = w * wide / 2.0;
    let (r, ry) = (w / 32.0, h * fold / 4.0);
    let (x2, x9) = (w / 2.0 - half, w / 2.0 + half);
    let (x3, x8, x5, x6) = (x2 + r, x9 - r, x2 + w / 8.0, x9 - w / 8.0);
    let (x4, x7) = (x5 - r, x6 + r);
    let (y1, y2) = (h * fold / 2.0, h * fold);
    let y4 = h - y2;
    let round = |d: &mut Pen| {
        d.m(0.0, 0.0)
            .l(x4, 0.0)
            .arc(r, ry, 270.0, 180.0)
            .l(x3, y1)
            .arc(r, ry, 270.0, -180.0)
            .l(x8, y2)
            .arc(r, ry, 90.0, -180.0)
            .l(x7, y1)
            .arc(r, ry, 90.0, 180.0)
            .l(w, 0.0)
            .l(w * 0.875, y4 / 2.0)
            .l(w, y4)
            .l(x9, y4)
            .l(x9, h - ry)
            .arc(r, ry, 0.0, 90.0)
            .l(x3, h)
            .arc(r, ry, 90.0, 90.0)
            .l(x2, y4)
            .l(0.0, y4)
            .l(w / 8.0, y4 / 2.0)
            .z();
    };
    let mut o = Outline::default();
    o.add(Tone::Plain, false, round);
    o.add(DIM, false, |d| {
        d.m(x5, ry)
            .arc(r, ry, 0.0, 90.0)
            .l(x3, y1)
            .arc(r, ry, 270.0, -180.0)
            .l(x5, y2)
            .z();
        d.m(x6, ry)
            .arc(r, ry, 180.0, -90.0)
            .l(x8, y1)
            .arc(r, ry, 270.0, 180.0)
            .l(x6, y2)
            .z();
    });
    o.add(Tone::Empty, true, |d| {
        round(d);
        d.m(x5, ry).l(x5, y2);
        d.m(x6, y2).l(x6, ry);
        d.m(x2, y4).l(x2, y2 + ry);
        d.m(x9, y2 + ry).l(x9, y4);
    });
    o.inset(x2, y2, w - x9, 0.0)
}

/// 弯成弧的飘带，字在下面那一段上。
fn arched(w: f64, h: f64, [a1, a2, a3]: [f64; 3]) -> Outline {
    let (a1, a2) = (a1.clamp(0.0, 1.0), a2.clamp(0.25, 0.75));
    let a3 = a3.clamp((a1 - (1.0 - a1) / 2.0).max(0.0), a1);
    let cx = w / 2.0;
    let x2 = cx - w * a2 / 2.0;
    let x3 = x2 + w / 8.0;
    let (x4, x5) = (w - x3, w - x2);
    // 抛物线：两头高、中间低 `dy1`。
    let dy1 = h * a3;
    let f1 = if w > 0.0 { 4.0 * dy1 / w } else { 0.0 };
    let at = |x: f64| f1 * (x - x * x / w.max(1e-9));
    let q1 = h * a1;
    let dy3 = q1 - dy1;
    let y1 = at(x3);
    let y3 = at(x2) + dy3;
    let cy3 = 2.0 * dy1 + dy3 - y3 + dy3;
    let rh = h - q1;
    let y2 = f64::midpoint(dy1 * 14.0 / 16.0, rh);
    let (y5, y6, cy4) = (at(x2) + rh, y3 + rh, f1 * x2 / 2.0 + rh);
    let (y7, cx1) = (y1 + dy3, x3 / 2.0);
    let round = |d: &mut Pen| {
        d.m(0.0, 0.0)
            .q((cx1, f1 * cx1), (x3, y1))
            .l(x2, y3)
            .q((cx, cy3), (x5, y3))
            .l(x4, y1)
            .q((w - cx1, f1 * cx1), (w, 0.0))
            .l(w * 0.875, y2)
            .l(w, rh)
            .q((w - x2 / 2.0, cy4), (x5, y5))
            .l(x5, y6)
            .q((cx, cy3 + rh), (x2, y6))
            .l(x2, y5)
            .q((x2 / 2.0, cy4), (0.0, rh))
            .l(w / 8.0, y2)
            .z();
    };
    let mut o = Outline::default();
    o.add(Tone::Plain, false, round);
    o.add(DIM, false, |d| {
        d.m(x3, y7)
            .l(x3, y1)
            .l(x2, y3)
            .q((cx, cy3), (x5, y3))
            .l(x4, y1)
            .l(x4, y7)
            .q((cx, 2.0 * q1 - y7), (x3, y7))
            .z();
    });
    o.add(Tone::Empty, true, |d| {
        round(d);
        d.m(x2, y5).l(x2, y3);
        d.m(x5, y3).l(x5, y5);
        d.m(x3, y1).l(x3, y7);
        d.m(x4, y7).l(x4, y1);
    });
    o.inset(x2, q1, x2, (h - y6).max(0.0))
}

/// 竖着的卷轴。
fn scroll(w: f64, h: f64, a: f64) -> Outline {
    let c = w.min(h) * a.clamp(0.0, 0.25);
    let (c2, c4) = (c / 2.0, c / 4.0);
    let (x6, y4) = (w - c, h - c2);
    let mut o = Outline::default();
    o.add(Tone::Plain, false, |d| {
        d.m(c2, h)
            .arc(c2, c2, 90.0, -90.0)
            .l(c2, y4)
            .arc(c4, c4, 90.0, -180.0)
            .l(c, h - c)
            .l(c, c2)
            .arc(c2, c2, 180.0, 90.0)
            .l(w - c2, 0.0)
            .arc(c2, c2, 270.0, 180.0)
            .l(x6, c)
            .l(x6, y4)
            .arc(c2, c2, 0.0, 90.0)
            .z();
    });
    let curl = |d: &mut Pen| {
        d.m(c * 2.0, c2)
            .arc(c2, c2, 0.0, 90.0)
            .arc(c4, c4, 90.0, 180.0)
            .z();
    };
    o.add(DIM, false, |d| {
        curl(d);
        d.m(c, y4)
            .arc(c2, c2, 0.0, 270.0)
            .arc(c4, c4, 270.0, 180.0)
            .z();
    });
    o.add(Tone::Empty, true, |d| {
        d.m(c, h - c)
            .l(c, c2)
            .arc(c2, c2, 180.0, 90.0)
            .l(w - c2, 0.0)
            .arc(c2, c2, 270.0, 180.0)
            .l(x6, c)
            .l(x6, y4)
            .arc(c2, c2, 0.0, 90.0)
            .l(c2, h)
            .arc(c2, c2, 90.0, 180.0)
            .z();
        d.m(c + c2, 0.0)
            .arc(c2, c2, 270.0, 180.0)
            .arc(c4, c4, 90.0, 180.0)
            .l(c * 2.0, c2);
        d.m(x6, c).l(c + c2, c);
        d.m(c2, h - c).arc(c4, c4, 270.0, 180.0).l(c, y4);
        d.m(c2, h).arc(c2, c2, 90.0, -90.0).l(c, h - c);
    });
    o.inset(c, c, c, c2)
}

/// 朝右的弯箭头：从右上绕到左边，再回到右下；绕过去看得见背面。
fn curved_arrow(w: f64, h: f64, [a1, a2, a3]: [f64; 3]) -> Outline {
    let ss = w.min(h).max(1e-9);
    let a2 = a2.clamp(0.0, 0.5 * h / ss);
    let (t, aw) = (ss * a1.clamp(0.0, a2), ss * a2);
    let r = h / 2.0 - (t + aw) / 4.0;
    let idx = ((r * 2.0).powi(2) - t * t).max(0.0).sqrt() * w / (r * 2.0).max(1e-9);
    let ah = ss * a3.clamp(0.0, idx / ss);
    let y3 = r + t;
    let dy = (w * w - ah * ah).max(0.0).sqrt() * r / w.max(1e-9);
    let (y5, y7) = (r + dy, y3 + dy);
    let dh = (aw - t) / 2.0;
    let x1 = w - ah;
    let sweep = dy.atan2(ah).to_degrees();
    let back = (t / 2.0).atan2(idx).to_degrees();
    let front = |d: &mut Pen| {
        d.m(0.0, r)
            .arc(w, r, 180.0, -sweep)
            .l(x1, y5 - dh)
            .l(w, h - aw / 2.0)
            .l(x1, y7 + dh)
            .l(x1, y7)
            .arc(w, r, 180.0 - sweep, sweep);
    };
    let mut o = Outline::default();
    o.add(Tone::Plain, false, |d| {
        front(d);
        d.z();
    });
    o.add(DIM, false, |d| {
        d.m(w, t)
            .arc(w, r, 270.0, back - 90.0)
            .arc(w, r, 180.0 - back, 90.0 + back)
            .z();
    });
    o.add(Tone::Empty, true, |d| {
        front(d);
        d.l(0.0, r)
            .arc(w, r, 180.0, 90.0)
            .l(w, t)
            .arc(w, r, 270.0, back - 90.0);
    });
    o
}

fn cloud(w: f64, h: f64) -> Outline {
    let (kx, ky) = (w / 43200.0, h / 43200.0);
    // 角度是在没拉伸的框里量的。
    let arc = |d: &mut Pen, [rx, ry, from, sweep]: [f64; 4]| {
        d.arc_as(rx * kx, ry * ky, (rx, ry), from / DEG, sweep / DEG);
    };
    let mut o = whole(|d| {
        d.m(3900.0 * kx, 14370.0 * ky);
        for a in CLOUD {
            arc(d, a);
        }
        d.z();
    });
    o.add(Tone::Empty, true, |d| {
        for [x, y, rx, ry, from, sweep] in PUFFS {
            d.m(x * kx, y * ky);
            arc(d, [rx, ry, from, sweep]);
        }
    });
    o.inset(
        w * 2977.0 / 21600.0,
        h * 3262.0 / 21600.0,
        w * (1.0 - 17087.0 / 21600.0),
        h * (1.0 - 17337.0 / 21600.0),
    )
}

/// 云形标注的三个小圆，从云边排到尖那里。
fn bubbles(o: &mut Outline, w: f64, h: f64, dx: f64, dy: f64) {
    let (cx, cy) = (w / 2.0, h / 2.0);
    let k = w.min(h) / 21600.0;
    let long = dx.hypot(dy);
    let (x, y) = (cx + dx, cy + dy);
    let (cos, sin) = if long > 0.0 {
        (dx / long, dy / long)
    } else {
        (1.0, 0.0)
    };
    // 云边朝着尖的那一点。
    let (a, b) = (cy * cos, cx * sin);
    let e = a.hypot(b).max(1e-9);
    let (gx, gy) = (cx + cx * a / e - x, cy + cy * b / e - y);
    let far = gx.hypot(gy).max(1e-9);
    let step = (far - 6600.0 * k) / 3.0;
    let at = |v: f64| (x + gx * v / far, y + gy * v / far);
    let near = at(step + 1800.0 * k);
    let next = at(step * 2.0 + 4800.0 * k);
    for (p, r) in [((x, y), 600.0), (near, 1200.0), (next, 1800.0)] {
        o.add(Tone::Plain, true, |d| ellipse(d, p.0, p.1, r * k, r * k));
    }
}

/// 不等号：两横一斜，连成一整块。`lean` 是斜杠的角度，`gap` 是两横隔多远。
fn not_equal(w: f64, h: f64, t: f64, lean: f64, gap: f64) -> Outline {
    let (cx, cy, half) = (w / 2.0, h / 2.0, w * 73490.0 / 200_000.0);
    let (y2, y3) = (cy - gap / 2.0, cy + gap / 2.0);
    let (y1, y4) = (y2 - t, y3 + t);
    let over = cy * (lean / DEG - 90.0).to_radians().tan();
    let long = over.hypot(cy).max(1e-9);
    let wide = long * t / cy.max(1e-9);
    let x7 = cx + over - wide / 2.0;
    let at = |y: f64| x7 - over * y / cy.max(1e-9);
    let cut = t * cy / long;
    let slip = t * over / long;
    let (lx, ly, rx, ry) = if over > 0.0 {
        (x7, 0.0, x7 + cut, slip)
    } else {
        (x7 + wide - cut, -slip, x7 + wide, 0.0)
    };
    polygon(&[
        (cx - half, y1),
        (at(y1), y1),
        (lx, ly),
        (rx, ry),
        (at(y1) + wide, y1),
        (cx + half, y1),
        (cx + half, y2),
        (at(y2) + wide, y2),
        (at(y3) + wide, y3),
        (cx + half, y3),
        (cx + half, y4),
        (at(y4) + wide, y4),
        (w - lx, h - ly),
        (w - rx, h - ry),
        (at(y4), y4),
        (cx - half, y4),
        (cx - half, y3),
        (at(y3), y3),
        (at(y2), y2),
        (cx - half, y2),
    ])
    .inset(cx - half, y1.max(0.0), cx - half, y1.max(0.0))
}

/// 齿轮：`n` 个齿，`tall` 是齿高，`slope` 是齿的斜边往里收多少（都是短边的几分之几）。
fn gear(w: f64, h: f64, n: u32, tall: f64, slope: f64) -> Outline {
    let ss = w.min(h);
    let (tall, slope) = (ss * tall.clamp(0.0, 0.2), ss * slope.max(0.0));
    let (rx, ry) = (w / 2.0 - tall, h / 2.0 - tall);
    let half = f64::midpoint(tall, slope)
        .atan2(rx.min(ry).max(0.01))
        .to_degrees();
    let step = 360.0 / f64::from(n);
    let first = if n == 6 { -30.0 } else { -90.0 };
    let foot = |deg: f64| {
        let (sin, cos) = deg.to_radians().sin_cos();
        (w / 2.0 + rx * cos, h / 2.0 + ry * sin)
    };
    whole(|d| {
        for i in 0..n {
            let mid = first + step * f64::from(i);
            let (a, b) = (foot(mid - half), foot(mid + half));
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let long = dx.hypot(dy).max(1e-6);
            let (ux, uy) = (dx / long, dy / long);
            // 往外就是顺着走的方向左转。
            let top = |p: (f64, f64), k: f64| (p.0 + ux * k + uy * tall, p.1 + uy * k - ux * tall);
            let (p, q) = (top(a, slope), top(b, -slope));
            if i == 0 {
                d.m(a.0, a.1);
            }
            d.l(p.0, p.1).l(q.0, q.1).l(b.0, b.1);
            // 齿根的角度是没压扁的圆上的。
            d.arc_as(rx, ry, (1.0, 1.0), mid + half, step - half * 2.0);
        }
        d.z();
    })
}

/// 动作按钮：一个方框，中间一个图标（占短边的四分之三）。
fn button(kind: &str, w: f64, h: f64) -> Outline {
    let mut o = polygon(&[(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)]);
    let s = w.min(h) * 0.75;
    let (x0, y0) = (w / 2.0 - s / 2.0, h / 2.0 - s / 2.0);
    let p = |x: f64, y: f64| (x0 + x * s, y0 + y * s);
    let shape = |d: &mut Pen, v: &[(f64, f64)]| {
        let v: Vec<_> = v.iter().map(|&(x, y)| p(x, y)).collect();
        d.many(&v).z();
    };
    let go = |d: &mut Pen, x: f64, y: f64| {
        let (x, y) = p(x, y);
        d.m(x, y);
    };
    let to = |d: &mut Pen, x: f64, y: f64| {
        let (x, y) = p(x, y);
        d.l(x, y);
    };
    match kind {
        "ForwardNext" => {
            o.add(DARK, true, |d| {
                shape(d, &[(1.0, 0.5), (0.0, 0.0), (0.0, 1.0)]);
            });
        }
        "BackPrevious" => {
            o.add(DARK, true, |d| {
                shape(d, &[(0.0, 0.5), (1.0, 0.0), (1.0, 1.0)]);
            });
        }
        "End" => {
            o.add(DARK, true, |d| {
                shape(d, &[(0.75, 0.5), (0.0, 0.0), (0.0, 1.0)]);
                shape(d, &[(0.875, 0.0), (1.0, 0.0), (1.0, 1.0), (0.875, 1.0)]);
            });
        }
        "Beginning" => {
            o.add(DARK, true, |d| {
                shape(d, &[(0.25, 0.5), (1.0, 0.0), (1.0, 1.0)]);
                shape(d, &[(0.125, 0.0), (0.0, 0.0), (0.0, 1.0), (0.125, 1.0)]);
            });
        }
        "Home" => {
            o.add(DIM, true, |d| {
                shape(
                    d,
                    &[
                        (0.8125, 0.3125),
                        (0.8125, 0.0625),
                        (0.6875, 0.0625),
                        (0.6875, 0.1875),
                    ],
                );
                shape(d, &[(0.125, 0.5), (0.125, 1.0), (0.875, 1.0), (0.875, 0.5)]);
            });
            o.add(DARK, true, |d| {
                shape(d, &[(0.5, 0.0), (0.0, 0.5), (1.0, 0.5)]);
                shape(
                    d,
                    &[(0.4375, 0.75), (0.5625, 0.75), (0.5625, 1.0), (0.4375, 1.0)],
                );
            });
        }
        "Document" => {
            // 纸宽是短边的 9/16，右上角折下来 3/16。
            let (l, r, f) = (0.125, 0.875, 0.25);
            o.add(DIM, true, |d| {
                shape(d, &[(l, 0.0), (r - f, 0.0), (r, f), (r, 1.0), (l, 1.0)]);
            });
            o.add(DARK, true, |d| {
                shape(d, &[(r - f, 0.0), (r - f, f), (r, f)]);
            });
        }
        "Help" => {
            o.add(DARK, true, |d| {
                go(d, 3.0 / 14.0, 2.0 / 7.0);
                d.arc(s * 2.0 / 7.0, s * 2.0 / 7.0, 180.0, 180.0)
                    .arc(s / 7.0, s * 3.0 / 14.0, 0.0, 90.0)
                    .arc(s / 14.0, s * 3.0 / 28.0, 270.0, -90.0);
                to(d, 4.0 / 7.0, 0.75);
                to(d, 3.0 / 7.0, 0.75);
                to(d, 3.0 / 7.0, 17.0 / 28.0);
                d.arc(s / 7.0, s * 3.0 / 14.0, 180.0, 90.0)
                    .arc(s / 14.0, s * 3.0 / 28.0, 90.0, -90.0)
                    .arc(s / 7.0, s / 7.0, 0.0, -180.0)
                    .z();
                let (x, y) = p(0.5, 11.0 / 14.0 + 3.0 / 28.0);
                ellipse(d, x, y, s * 3.0 / 28.0, s * 3.0 / 28.0);
            });
        }
        "Information" => {
            o.add(DARK, true, |d| {
                ellipse(d, w / 2.0, h / 2.0, s / 2.0, s / 2.0);
            });
            o.add(LIGHT, true, |d| {
                let (x, y) = p(0.5, 1.0 / 32.0 + 3.0 / 32.0);
                ellipse(d, x, y, s * 3.0 / 32.0, s * 3.0 / 32.0);
                shape(
                    d,
                    &[
                        (0.3125, 0.3125),
                        (0.3125, 0.375),
                        (0.40625, 0.375),
                        (0.40625, 0.8125),
                        (0.3125, 0.8125),
                        (0.3125, 0.875),
                        (0.6875, 0.875),
                        (0.6875, 0.8125),
                        (0.59375, 0.8125),
                        (0.59375, 0.3125),
                    ],
                );
            });
        }
        "Movie" => {
            let v = [
                (0.0, 5280.0),
                (0.0, 9555.0),
                (1455.0, 9555.0),
                (1905.0, 9067.0),
                (2325.0, 9067.0),
                (2325.0, 15592.0),
                (17010.0, 15592.0),
                (17010.0, 13342.0),
                (19335.0, 13342.0),
                (20595.0, 14580.0),
                (21600.0, 14580.0),
                (21600.0, 6630.0),
                (20595.0, 6630.0),
                (19725.0, 7492.0),
                (17010.0, 7492.0),
                (17010.0, 6630.0),
                (16155.0, 5730.0),
                (1905.0, 5730.0),
                (1455.0, 5280.0),
            ];
            let v: Vec<_> = v.iter().map(|&(x, y)| (x / 21600.0, y / 21600.0)).collect();
            o.add(DARK, true, |d| shape(d, &v));
        }
        "Return" => {
            o.add(DARK, true, |d| {
                go(d, 1.0, 0.25);
                to(d, 0.75, 0.0);
                to(d, 0.5, 0.25);
                to(d, 0.625, 0.25);
                to(d, 0.625, 0.625);
                d.arc(s / 8.0, s / 8.0, 0.0, 90.0);
                to(d, 0.375, 0.75);
                d.arc(s / 8.0, s / 8.0, 90.0, 90.0);
                to(d, 0.25, 0.25);
                to(d, 0.0, 0.25);
                to(d, 0.0, 0.625);
                d.arc(s * 0.375, s * 0.375, 180.0, -90.0);
                to(d, 0.5, 1.0);
                d.arc(s * 0.375, s * 0.375, 90.0, -90.0);
                to(d, 0.875, 0.25);
                d.z();
            });
        }
        "Sound" => {
            o.add(DARK, true, |d| {
                shape(
                    d,
                    &[
                        (0.0, 0.3125),
                        (0.3125, 0.3125),
                        (0.625, 0.0),
                        (0.625, 1.0),
                        (0.3125, 0.6875),
                        (0.0, 0.6875),
                    ],
                );
            });
            o.add(Tone::Empty, true, |d| {
                for (a, b) in [(0.3125, 0.125), (0.5, 0.5), (0.6875, 0.875)] {
                    go(d, 0.75, a);
                    to(d, 1.0, b);
                }
            });
        }
        _ => {}
    }
    o
}
