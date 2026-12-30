//! 曲线图（谱图、波形）的坐标轴：刻度跟着放大的倍数走，图框移出窗口时贴着窗口的边。

use ariadne_read::spectra;
use specular_decode::drawing::specular_vector::kurbo::{Affine, Point, Rect};
use specular_decode::drawing::specular_vector::{Chart, ChartAxis};

/// 横向、纵向每隔这么多逻辑像素一个刻度。
const APART: (f64, f64) = (96.0, 56.0);
/// 一次最多标这么多个峰。
const PEAKS: usize = 40;

/// 一个刻度，或者标着字的一处。
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub x: f64,
    pub y: f64,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Axes {
    /// 图框看得见的那一块。
    pub frame: Rect,
    pub across: Vec<Mark>,
    pub up: Vec<Mark>,
    pub titles: [String; 2],
    pub peaks: Vec<Mark>,
}

/// `to`：图里的坐标变成窗口里的。
pub fn of(chart: &Chart, to: Affine, win: (f64, f64)) -> Option<Axes> {
    if to.determinant().abs() < 1e-300 {
        return None;
    }
    let from = to.inverse();
    let all = to.transform_rect_bbox(chart.frame);
    let frame = all.intersect(Rect::new(0.0, 0.0, win.0, win.1));
    if frame.width() < 24.0 || frame.height() < 24.0 {
        return None;
    }
    let values = |x: f64, y: f64| chart.to_values(from * Point::new(x, y));
    let (low, high) = (values(frame.x0, frame.y1), values(frame.x1, frame.y0));
    let n = |long: f64, apart: f64| (long / apart).round().max(2.0) as usize;
    let (x, xs) = scale(&chart.x, low.0, high.0, n(frame.width(), APART.0));
    let (y, ys) = scale(&chart.y, low.1, high.1, n(frame.height(), APART.1));
    let spot = |vx: f64, vy: f64| to * chart.to_sheet(vx, vy);
    let within = |v: f64, a: f64, b: f64| v >= a - 0.5 && v <= b + 0.5;
    let across = (xs.into_iter())
        .map(|(v, text)| Mark {
            x: spot(v, chart.y.start).x,
            y: frame.y1,
            text,
        })
        .filter(|m| within(m.x, frame.x0, frame.x1));
    let up = (ys.into_iter())
        .map(|(v, text)| Mark {
            x: frame.x0,
            y: spot(chart.x.start, v).y,
            text,
        })
        .filter(|m| within(m.y, frame.y0, frame.y1));
    // 高的峰先写，和已经写上的挤在一起就不写。
    let mut peaks: Vec<Mark> = (chart.marks.iter())
        .map(|m| (spot(m.x, m.y), &m.label))
        .filter(|(p, _)| frame.contains(*p))
        .map(|(p, text)| Mark {
            x: p.x,
            y: p.y,
            text: ariadne_lang::decimal(text),
        })
        .collect();
    peaks.sort_by(|a, b| a.y.total_cmp(&b.y));
    let mut shown: Vec<Mark> = Vec::new();
    for p in peaks {
        let long = |t: &str| t.chars().count() as f64 * 6.5 + 8.0;
        let clash = shown.iter().any(|o| {
            let apart = (long(&o.text) + long(&p.text)) / 2.0;
            (o.x - p.x).abs() < apart && (o.y - p.y).abs() < 18.0
        });
        if shown.len() < PEAKS && !clash {
            shown.push(p);
        }
    }
    Some(Axes {
        frame,
        across: across.collect(),
        up: up.collect(),
        titles: [x.title(&chart.x), y.title(&chart.y)],
        peaks: shown,
    })
}

/// 指着的地方是多少；`near` 是旁边一个像素的地方，差别小于它的位数不写。
pub fn reading(chart: &Chart, at: Point, near: Point) -> String {
    let (v, w) = (chart.to_values(at), chart.to_values(near));
    let one = |a: &ChartAxis, v: f64, w: f64| {
        let k = Factor::of(a, v.abs());
        let digits = digits((v - w).abs() * k.times);
        let n = number(v * k.times, digits);
        format!("{n} {}", k.unit(a)).trim_end().to_owned()
    };
    format!("{}    {}", one(&chart.x, v.0, w.0), one(&chart.y, v.1, w.1))
}

/// 两处之间差多少。
pub fn apart(chart: &Chart, a: Point, b: Point) -> String {
    let (v, w) = (chart.to_values(a), chart.to_values(b));
    let one = |a: &ChartAxis, d: f64| {
        let k = Factor::of(a, d.abs());
        let n = number(d * k.times, digits((d * k.times).abs() / 1000.0));
        format!("Δ {n} {}", k.unit(a)).trim_end().to_owned()
    };
    format!(
        "{}    {}",
        one(&chart.x, w.0 - v.0),
        one(&chart.y, w.1 - v.1)
    )
}

/// 太大太小的数怎么写：基本单位换成千、毫、微；别的写上乘十的几次方。
#[derive(Clone, Copy, Debug, PartialEq)]
struct Factor {
    times: f64,
    prefix: &'static str,
    power: i32,
}

const PLAIN: Factor = Factor {
    times: 1.0,
    prefix: "",
    power: 0,
};

impl Factor {
    /// `most`：这根轴上最大的数。
    fn of(a: &ChartAxis, most: f64) -> Factor {
        if !(most.is_finite() && most > 0.0) || (1e-2..1e5).contains(&most) {
            return PLAIN;
        }
        Factor::at(a, (most.log10() / 3.0 + 1e-9).floor() as i32 * 3)
    }

    /// 数都除以十的 `power` 次方。
    fn at(a: &ChartAxis, power: i32) -> Factor {
        let base = matches!(
            &*a.unit,
            "s" | "Hz" | "V" | "A" | "W" | "Ω" | "F" | "H" | "eV"
        );
        let prefix = match power {
            0 => return PLAIN,
            _ if !base => "",
            -15 => "f",
            -12 => "p",
            -9 => "n",
            -6 => "µ",
            -3 => "m",
            3 => "k",
            6 => "M",
            9 => "G",
            12 => "T",
            _ => "",
        };
        Factor {
            times: 10f64.powi(-power),
            prefix,
            power,
        }
    }

    fn unit(self, a: &ChartAxis) -> String {
        match (self.power, self.prefix) {
            (0, _) => a.unit.clone(),
            (p, "") => format!("×10{} {}", raised(p), a.unit).trim_end().to_owned(),
            (_, p) => format!("{p}{}", a.unit),
        }
    }

    fn title(self, a: &ChartAxis) -> String {
        let name = spectra::axis(&a.title);
        match self.unit(a) {
            unit if unit.is_empty() => name,
            unit if name.is_empty() => unit,
            unit => format!("{name} ({unit})"),
        }
    }
}

/// 写在右上角的小数字。
fn raised(n: i32) -> String {
    let own = |c: char| match c {
        '-' => '⁻',
        '1' => '¹',
        '2' => '²',
        '3' => '³',
        c => char::from_u32('⁰' as u32 + (c as u32 - '0' as u32)).unwrap_or(c),
    };
    n.to_string().chars().map(own).collect()
}

/// 相差 `step` 的数要写几位小数才分得开。
fn digits(step: f64) -> usize {
    if !(step.is_finite() && step > 0.0) {
        return 0;
    }
    (-(step.log10() + 1e-9).floor()).clamp(0.0, 9.0) as usize
}

fn number(v: f64, digits: usize) -> String {
    let s = format!("{v:.digits$}");
    let zero = s.chars().all(|c| matches!(c, '-' | '0' | '.'));
    let s = if zero { s.replace('-', "") } else { s };
    ariadne_lang::decimal(&s).replace('-', "−")
}

/// 从 `a` 到 `b`（可以倒着）大约 `n` 个刻度：各是多少、怎么写。
fn scale(axis: &ChartAxis, a: f64, b: f64, n: usize) -> (Factor, Vec<(f64, String)>) {
    let (lo, hi) = (a.min(b), a.max(b));
    if !(lo.is_finite() && hi.is_finite()) || hi <= lo {
        return (PLAIN, Vec::new());
    }
    if axis.log && lo > 0.0 && hi / lo >= 20.0 {
        return (PLAIN, decades(axis, lo, hi, n));
    }
    let most = axis
        .start
        .abs()
        .max(axis.end.abs())
        .min(lo.abs().max(hi.abs()));
    let k = Factor::of(axis, most);
    let step = {
        let raw = (hi - lo) / n as f64;
        let size = 10f64.powf(raw.log10().floor());
        let own = [1.0, 2.0, 5.0, 10.0].map(|m| m * size);
        own.into_iter().find(|s| *s >= raw).unwrap_or(raw)
    };
    let fine = digits(step * k.times);
    let (from, to) = ((lo / step).ceil(), (hi / step + 1e-9).floor());
    // 放大到数都分不开了。
    if (to - from).is_nan() || to - from >= 1000.0 || from.abs() > 1e15 {
        return (k, Vec::new());
    }
    let all = (from as i64..=to as i64).map(|i| {
        let v = i as f64 * step;
        (v, number(v * k.times, fine))
    });
    (k, all.collect())
}

/// 对数的轴：十的整数次方，地方够就加上两倍、五倍的。
fn decades(axis: &ChartAxis, lo: f64, hi: f64, n: usize) -> Vec<(f64, String)> {
    let (from, to) = (lo.log10().floor() as i32, hi.log10().ceil() as i32);
    let many = (hi / lo).log10();
    let parts: &[f64] = if many * 3.0 <= n as f64 * 1.3 {
        &[1.0, 2.0, 5.0]
    } else {
        &[1.0]
    };
    let every = (many / n as f64).ceil().max(1.0) as i32;
    (from..=to)
        .filter(|p| p.rem_euclid(every) == 0)
        .flat_map(|p| parts.iter().map(move |m| m * 10f64.powi(p)))
        .filter(|v| (lo * 0.999..=hi * 1.001).contains(v))
        .map(|v| {
            // 每个刻度自己写千、毫：100、1k、10k。
            let k = Factor::at(axis, ((v.log10() + 1e-9) / 3.0).floor() as i32 * 3);
            let k = if k.prefix.is_empty() && k.power.abs() < 6 {
                PLAIN
            } else {
                k
            };
            let own = v * k.times;
            let text = number(own, digits(own.min(1.0)));
            let text = match (k.power, k.prefix) {
                (0, _) => text,
                (p, "") => format!("{text}×10{}", raised(p)),
                (_, p) => format!("{text}{p}"),
            };
            (v, text)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn axis(unit: &str, start: f64, end: f64) -> ChartAxis {
        ChartAxis {
            title: "Time".into(),
            unit: unit.into(),
            start,
            end,
            log: false,
        }
    }

    fn said(all: &[(f64, String)]) -> Vec<&str> {
        all.iter().map(|t| &*t.1).collect()
    }

    #[test]
    fn numbers_on_an_axis() {
        let (k, t) = scale(&axis("cm⁻¹", 4000.0, 400.0), 4000.0, 400.0, 8);
        assert_eq!(k, PLAIN);
        assert_eq!(said(&t)[..3], ["500", "1000", "1500"]);
        let (k, t) = scale(&axis("s", 0.0, 2e-6), 0.0, 2e-6, 4);
        assert_eq!(
            (k.unit(&axis("s", 0.0, 1.0)).as_str(), k.times),
            ("µs", 1e6)
        );
        assert_eq!(said(&t), ["0.0", "0.5", "1.0", "1.5", "2.0"]);
        let (k, t) = scale(&axis("", 0.0, 1.2e7), 0.0, 1.2e7, 3);
        assert_eq!(k.unit(&axis("", 0.0, 1.0)), "×10⁶");
        assert_eq!(said(&t), ["0", "5", "10"]);
        let (_, t) = scale(&axis("", -0.2, 0.2), -0.2, 0.2, 4);
        assert_eq!(said(&t), ["−0.2", "−0.1", "0.0", "0.1", "0.2"]);
    }

    #[test]
    fn decades_have_their_own_prefix() {
        let own = ChartAxis {
            log: true,
            ..axis("Hz", 1.0, 1e6)
        };
        let (_, t) = scale(&own, 1.0, 1e6, 8);
        assert_eq!(said(&t), ["1", "10", "100", "1k", "10k", "100k", "1M"]);
        let (_, t) = scale(&own, 100.0, 1e4, 8);
        assert_eq!(said(&t), ["100", "200", "500", "1k", "2k", "5k", "10k"]);
        // 放大到不到一个半数量级，和普通的一样。
        let (_, t) = scale(&own, 1000.0, 2000.0, 4);
        assert_eq!(said(&t), ["1000", "1500", "2000"]);
    }

    #[test]
    fn it_stays_on_the_window() {
        let chart = Chart {
            frame: Rect::new(0.0, 0.0, 1600.0, 1000.0),
            x: axis("s", 0.0, 16.0),
            y: axis("V", 0.0, 10.0),
            ..Chart::default()
        };
        // 一比一，图里向上，窗口里向下；左边和底下都在窗口外面。
        let to = Affine::new([1.0, 0.0, 0.0, -1.0, -200.0, 1000.0]);
        let a = of(&chart, to, (800.0, 600.0)).unwrap();
        assert_eq!(a.frame, Rect::new(0.0, 0.0, 800.0, 600.0));
        assert_eq!((a.across[0].x, &*a.across[0].text), (0.0, "2"));
        assert_eq!(a.across.last().unwrap().text, "10");
        let y = a.up.iter().find(|m| m.text == "5").unwrap();
        assert_eq!(y.y, 500.0);
        let from = Point::new(500.0, 250.0);
        assert_eq!(reading(&chart, from, from + (1.0, 1.0)), "5.00 s    2.50 V");
        assert!(apart(&chart, from, Point::new(600.0, 200.0)).starts_with("Δ 1.000 s"));
        assert!(of(&chart, to, (0.0, 0.0)).is_none());
    }
}
