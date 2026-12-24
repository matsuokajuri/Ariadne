//! 趋势线和误差线：按 Excel 的算法拟合。

use std::fmt::Write;

use super::super::draw::{Line, r2};
use super::super::format;
use super::super::xml::El;
use super::{Canvas, Series, numbers, path};

/// 拟合出来的一条线。
#[derive(Clone, Debug, PartialEq)]
pub enum Curve {
    /// 系数从常数项开始。
    Poly(Vec<f64>),
    /// `a·e^(bx)`。
    Exp(f64, f64),
    /// `a·ln x + b`。
    Log(f64, f64),
    /// `a·x^b`。
    Power(f64, f64),
    /// 移动平均：算好的点。
    Dots(Vec<(f64, f64)>),
}

impl Curve {
    pub fn at(&self, x: f64) -> Option<f64> {
        let y = match self {
            Self::Poly(k) => k.iter().rev().fold(0.0, |s, k| s * x + k),
            Self::Exp(a, b) => a * (b * x).exp(),
            Self::Log(a, b) => a * x.ln() + b,
            Self::Power(a, b) => a * x.powf(*b),
            Self::Dots(_) => return None,
        };
        y.is_finite().then_some(y)
    }
}

/// 解线性方程组，列主元消去。
fn solve(mut a: Vec<Vec<f64>>) -> Option<Vec<f64>> {
    let n = a.len();
    for i in 0..n {
        let p = (i..n).max_by(|x, y| a[*x][i].abs().total_cmp(&a[*y][i].abs()))?;
        a.swap(i, p);
        if a[i][i].abs() < 1e-300 {
            return None;
        }
        let head = a[i].clone();
        for (j, row) in a.iter_mut().enumerate() {
            if j != i {
                let k = row[i] / head[i];
                for (v, h) in row.iter_mut().zip(&head) {
                    *v -= k * h;
                }
            }
        }
    }
    Some((0..n).map(|i| a[i][n] / a[i][i]).collect())
}

/// 多项式；`through`：过 y 轴上的这一点。
fn poly(v: &[(f64, f64)], order: usize, through: Option<f64>) -> Option<Vec<f64>> {
    // 横坐标先缩到 1 附近，次数高了也不丢精度。
    let far = v.iter().map(|p| p.0.abs()).fold(0.0, f64::max).max(1e-300);
    let base = through.unwrap_or(0.0);
    let low = usize::from(through.is_some());
    let powers: Vec<usize> = (low..=order).collect();
    let rows = powers
        .iter()
        .map(|r| {
            let sum = |k: usize| v.iter().map(|p| (p.0 / far).powi((r + k) as i32)).sum();
            let mut row: Vec<f64> = powers.iter().map(|k| sum(*k)).collect();
            row.push(
                v.iter()
                    .map(|p| (p.1 - base) * (p.0 / far).powi(*r as i32))
                    .sum(),
            );
            row
        })
        .collect();
    let mut k = solve(rows)?;
    if low == 1 {
        k.insert(0, base);
    }
    Some(
        k.iter()
            .enumerate()
            .map(|(i, k)| k / far.powi(i as i32))
            .collect(),
    )
}

/// 决定系数。
fn fitness(v: &[(f64, f64)], f: impl Fn(f64) -> f64, through: Option<f64>) -> f64 {
    let mean = through.map_or_else(
        || v.iter().map(|p| p.1).sum::<f64>() / v.len().max(1) as f64,
        |_| 0.0,
    );
    let all: f64 = v.iter().map(|p| (p.1 - mean).powi(2)).sum();
    let rest: f64 = v.iter().map(|p| (p.1 - f(p.0)).powi(2)).sum();
    if all <= 0.0 { 1.0 } else { 1.0 - rest / all }
}

/// 一条趋势线和它的决定系数。
pub fn fit(t: &El, v: &[(f64, f64)]) -> Option<(Curve, f64)> {
    if v.len() < 2 {
        return None;
    }
    let through = t.val_num("intercept");
    let logs = |x: bool, y: bool| -> Option<Vec<(f64, f64)>> {
        v.iter()
            .map(|p| {
                let l = |on: bool, v: f64| {
                    if on {
                        (v > 0.0).then(|| v.ln())
                    } else {
                        Some(v)
                    }
                };
                Some((l(x, p.0)?, l(y, p.1)?))
            })
            .collect()
    };
    let straight = |w: &[(f64, f64)], through: Option<f64>| {
        let k = poly(w, 1, through)?;
        let r = fitness(w, |x| k[0] + k[1] * x, through);
        Some((k[0], k[1], r))
    };
    Some(match t.val("trendlineType").unwrap_or("linear") {
        "exp" => {
            let (a, b, r) = straight(
                &logs(false, true)?,
                through.filter(|t| *t > 0.0).map(f64::ln),
            )?;
            (Curve::Exp(a.exp(), b), r)
        }
        "log" => {
            let (b, a, r) = straight(&logs(true, false)?, None)?;
            (Curve::Log(a, b), r)
        }
        "power" => {
            let (a, b, r) = straight(&logs(true, true)?, None)?;
            (Curve::Power(a.exp(), b), r)
        }
        "movingAvg" => {
            let n = t.val_num("period").unwrap_or(2.0).max(2.0) as usize;
            let dots = v
                .windows(n)
                .map(|w| (w[n - 1].0, w.iter().map(|p| p.1).sum::<f64>() / n as f64))
                .collect();
            (Curve::Dots(dots), 1.0)
        }
        kind => {
            let order = if kind == "poly" {
                t.val_num("order").unwrap_or(2.0).clamp(1.0, 6.0) as usize
            } else {
                1
            };
            let k = poly(v, order.min(v.len() - 1).max(1), through)?;
            let c = Curve::Poly(k);
            let r = fitness(v, |x| c.at(x).unwrap_or(0.0), through);
            (c, r)
        }
    })
}

/// 公式里的一个数：Excel 给五位数字，小数最多四位。
fn figure(v: f64, code: &str) -> String {
    if !code.is_empty() && code != "General" {
        return format::show(v, code, false).text;
    }
    let a = v.abs();
    if a < 5e-5 && a > 0.0 {
        return format::show(v, "0E+00", false).text;
    }
    let digits = if a >= 1.0 {
        (4 - a.log10().floor() as i32).max(0)
    } else {
        4
    };
    let s = format!("{v:.*}", digits as usize);
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        s
    }
}

/// 写在图上的公式。
pub fn formula(c: &Curve, code: &str) -> String {
    let f = |v: f64| figure(v, code);
    let raised = |s: &str| {
        s.chars()
            .map(|d| match d {
                '0'..='9' => {
                    ['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'][d as usize - '0' as usize]
                }
                '.' => '·',
                '-' => '⁻',
                'x' => 'ˣ',
                'E' => 'ᴱ',
                _ => d,
            })
            .collect::<String>()
    };
    let tail = |b: f64| {
        if b == 0.0 {
            String::new()
        } else {
            format!(" {} {}", if b < 0.0 { '-' } else { '+' }, f(b.abs()))
        }
    };
    match c {
        Curve::Poly(k) => {
            let mut s = String::from("y =");
            for (i, k) in k.iter().enumerate().rev().filter(|(_, k)| **k != 0.0) {
                let first = s.ends_with('=');
                let sign = match (first, *k < 0.0) {
                    (true, true) => " -",
                    (true, false) => " ",
                    (false, true) => " - ",
                    (false, false) => " + ",
                };
                let n = f(k.abs());
                let n = if n == "1" && i > 0 { "" } else { &n };
                let x = match i {
                    0 => String::new(),
                    1 => "x".into(),
                    _ => format!("x{}", raised(&i.to_string())),
                };
                let _ = write!(s, "{sign}{n}{x}");
            }
            s
        }
        Curve::Exp(a, b) => format!("y = {}e{}", f(*a), raised(&format!("{}x", f(*b)))),
        Curve::Log(a, b) => format!("y = {}ln(x){}", f(*a), tail(*b)),
        Curve::Power(a, b) => format!("y = {}x{}", f(*a), raised(&f(*b))),
        Curve::Dots(_) => String::new(),
    }
}

/// 趋势线画到哪里：前后各延长多少。
pub fn stretch(t: &El, v: &[(f64, f64)]) -> (f64, f64) {
    let (lo, hi) = v
        .iter()
        .fold((f64::MAX, f64::MIN), |(l, h), p| (l.min(p.0), h.max(p.0)));
    (
        lo - t.val_num("backward").unwrap_or(0.0).max(0.0),
        hi + t.val_num("forward").unwrap_or(0.0).max(0.0),
    )
}

/// 一条线上的点，够密。
pub fn sample(c: &Curve, (lo, hi): (f64, f64)) -> Vec<(f64, f64)> {
    match c {
        Curve::Dots(v) => v.clone(),
        Curve::Poly(k) if k.len() == 2 => [lo, hi]
            .iter()
            .filter_map(|x| Some((*x, c.at(*x)?)))
            .collect(),
        _ => (0..=60)
            .map(|i| lo + (hi - lo) * f64::from(i) / 60.0)
            .filter_map(|x| Some((x, c.at(x)?)))
            .collect(),
    }
}

/// 把一个系列的趋势线都画上。`at`：数据里的一点落在图上哪里。
pub fn trends(
    c: &mut Canvas<'_, '_>,
    ser: &Series,
    v: &[(f64, f64)],
    at: &dyn Fn(f64, f64) -> (f64, f64),
    room: super::Area,
    labels: &mut super::Labels,
) {
    let color = c.accent(ser.index);
    let list: Vec<El> = ser.e.all("trendline").cloned().collect();
    for t in &list {
        let Some((curve, r)) = fit(t, v) else {
            continue;
        };
        let pts: Vec<(f64, f64)> = sample(&curve, stretch(t, v))
            .iter()
            .map(|p| at(p.0, p.1))
            .collect();
        if pts.len() < 2 {
            continue;
        }
        if let Some(l) = c.stroke(t.kid("spPr"), Some(Line::plain(color, 1.5))) {
            let from = c.out.len();
            let _ = write!(
                c.out,
                r#"<path d="{}" fill="none"{}/>"#,
                path(&pts, false),
                l.attrs()
            );
            if super::outside(&pts, room) {
                c.cut(from, room);
            }
        }
        let own = t.kid("trendlineLbl");
        let code = own
            .and_then(|l| l.kid("numFmt"))
            .and_then(|f| f.at("formatCode"))
            .unwrap_or("");
        let mut text = Vec::new();
        if let Some(r) = own.and_then(|l| l.down("tx/rich")) {
            text.push(super::rich(r));
        } else if !matches!(curve, Curve::Dots(_)) {
            if t.on("dispEq") == Some(true) {
                text.push(formula(&curve, code));
            }
            if t.on("dispRSqr") == Some(true) {
                text.push(format!("R² = {}", figure(r, code)));
            }
        }
        if text.is_empty() {
            continue;
        }
        let mut ty = c.font(
            own.and_then(|l| l.kid("txPr").or_else(|| l.down("tx/rich"))),
            10.0,
            false,
        );
        c.tag(&mut ty, own, None, None);
        let text = text.join("\n");
        let end = pts[pts.len() - 1];
        let end = (
            end.0.clamp(room.x, room.x + room.w),
            end.1.clamp(room.y, room.y + room.h),
        );
        let wide = text
            .split('\n')
            .map(|l| super::width(l, ty.size))
            .fold(0.0, f64::max);
        let tall = text.split('\n').count() as f64 * ty.size * 1.2;
        labels.push((
            (end.0 - wide / 2.0 - 5.0).max(wide / 2.0 + 4.0),
            (end.1 + tall / 2.0 - ty.size * 0.6).max(tall / 2.0 + 2.0),
            "middle",
            ty,
            text,
        ));
    }
}

/// 每个点的误差：往下多少、往上多少。标准偏差的是以平均数为中心，`(None, 平均数)`。
fn errors(e: &El, v: &[Option<f64>]) -> (Vec<(f64, f64)>, Option<f64>) {
    let k = e.val_num("val").unwrap_or(0.0);
    let real: Vec<f64> = v.iter().flatten().copied().collect();
    let n = real.len() as f64;
    let mean = real.iter().sum::<f64>() / n.max(1.0);
    let spread = (real.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1.0).max(1.0)).sqrt();
    let mut center = None;
    let list = match e.val("errValType").unwrap_or("fixedVal") {
        "cust" => {
            let get = |n: &str| numbers(e.kid(n)).0;
            let (up, down) = (get("plus"), get("minus"));
            let one = |list: &[Option<f64>], i: usize| {
                let single = (list.len() == 1).then(|| list[0]).flatten();
                list.get(i)
                    .copied()
                    .flatten()
                    .or(single)
                    .unwrap_or(0.0)
                    .abs()
            };
            (0..v.len()).map(|i| (one(&down, i), one(&up, i))).collect()
        }
        "percentage" => v
            .iter()
            .map(|x| {
                let d = x.unwrap_or(0.0).abs() * k / 100.0;
                (d, d)
            })
            .collect(),
        "stdDev" => {
            center = Some(mean);
            vec![(spread * k, spread * k); v.len()]
        }
        "stdErr" => vec![(spread / n.max(1.0).sqrt(), spread / n.max(1.0).sqrt()); v.len()],
        _ => vec![(k.abs(), k.abs()); v.len()],
    };
    let kind = e.val("errBarType").unwrap_or("both");
    let list: Vec<(f64, f64)> = list;
    let list = list
        .into_iter()
        .map(|(d, u)| match kind {
            "plus" => (0.0, u),
            "minus" => (d, 0.0),
            _ => (d, u),
        })
        .collect();
    (list, center)
}

/// 误差线伸到哪里，定刻度时要算上。
pub fn reach(ser: &Series, x: bool, v: &[Option<f64>]) -> Vec<f64> {
    let mut out = Vec::new();
    for e in ser
        .e
        .all("errBars")
        .filter(|e| (e.val("errDir") == Some("x")) == x)
    {
        let (list, center) = errors(e, v);
        for (v, (d, u)) in v.iter().zip(list) {
            if let Some(v) = v {
                let m = center.unwrap_or(*v);
                out.extend([m - d, m + u]);
            }
        }
    }
    out
}

/// 画一个系列的误差线。`tops` 是堆起来以后的位置；`at`：第几个点、值是多少，落在图上哪里。
pub fn bars(
    c: &mut Canvas<'_, '_>,
    ser: &Series,
    x: bool,
    v: &[Option<f64>],
    tops: &[Option<f64>],
    at: &dyn Fn(usize, f64) -> (f64, f64),
) {
    let list: Vec<El> = ser
        .e
        .all("errBars")
        .filter(|e| (e.val("errDir") == Some("x")) == x)
        .cloned()
        .collect();
    for e in &list {
        let Some(l) = c.stroke(e.kid("spPr"), Some(Line::plain(super::Color::BLACK, 0.75))) else {
            continue;
        };
        let (list, center) = errors(e, v);
        let cap = e.on("noEndCap") != Some(true);
        let mut d = String::new();
        for (i, (down, up)) in list.iter().enumerate() {
            let Some(top) = tops.get(i).copied().flatten() else {
                continue;
            };
            let m = center.unwrap_or(top);
            let (a, b) = (at(i, m - down), at(i, m + up));
            let _ = write!(d, "M{} {}L{} {}", r2(a.0), r2(a.1), r2(b.0), r2(b.1));
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let long = dx.hypot(dy);
            if !cap || long < 0.01 {
                continue;
            }
            let (nx, ny) = (-dy / long * 2.5, dx / long * 2.5);
            for (q, on) in [(a, *down > 0.0), (b, *up > 0.0)] {
                if on {
                    let _ = write!(
                        d,
                        "M{} {}L{} {}",
                        r2(q.0 - nx),
                        r2(q.1 - ny),
                        r2(q.0 + nx),
                        r2(q.1 + ny)
                    );
                }
            }
        }
        if !d.is_empty() {
            let _ = write!(c.out, r#"<path d="{d}" fill="none"{}/>"#, l.attrs());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::xml::parse;
    use super::*;

    fn line(kind: &str) -> El {
        parse(&format!(
            r#"<c:trendline xmlns:c="c"><c:trendlineType val="{kind}"/><c:order val="3"/></c:trendline>"#
        ))
        .unwrap()
    }

    /// 和 Excel 写在图上的一样。
    #[test]
    fn matches_excel() {
        let v: Vec<(f64, f64)> = [12.0, 18.0, 15.0, 22.0, 27.0, 34.0, 45.0]
            .iter()
            .enumerate()
            .map(|(i, y)| (i as f64 + 1.0, *y))
            .collect();
        let (c, r) = fit(&line("poly"), &v).unwrap();
        assert_eq!(
            formula(&c, "General"),
            "y = 0.1389x³ - 0.8214x² + 4.0397x + 9.4286"
        );
        assert_eq!(figure(r, ""), "0.9791");
        let (c, _) = fit(&line("exp"), &v).unwrap();
        assert!((c.at(8.0).unwrap() - 51.0).abs() < 1.0);
        let (c, _) = fit(&line("movingAvg"), &v).unwrap();
        assert_eq!(c, {
            let d = v
                .windows(2)
                .map(|w| (w[1].0, (w[0].1 + w[1].1) / 2.0))
                .collect();
            Curve::Dots(d)
        });
    }

    #[test]
    fn figures_are_short() {
        assert_eq!(figure(12.571_43, ""), "12.571");
        assert_eq!(figure(0.000_012, ""), "1E-05");
        assert_eq!(figure(123_456.7, ""), "123457");
        assert_eq!(formula(&Curve::Poly(vec![0.0, 1.0]), ""), "y = x");
        assert_eq!(formula(&Curve::Log(2.0, -3.5), ""), "y = 2ln(x) - 3.5");
    }
}
