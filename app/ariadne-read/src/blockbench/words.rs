//! 关键帧：每个时刻三个数，中间照直线、曲线或者跳着变。数可以写成 Molang 算式。

use serde_json::Value;

type V3 = [f64; 3];

#[derive(Clone, Copy, PartialEq)]
enum How {
    Line,
    Curve,
    Step,
    Bezier,
}

struct Key<'a> {
    time: f64,
    how: How,
    /// 到这里时，和从这里出发时。
    points: [&'a Value; 2],
    own: &'a Value,
}

pub struct Keys<'a> {
    all: Vec<Key<'a>>,
    /// 没写的那个数。
    usual: f64,
    /// 要反过来的方向。
    turned: V3,
}

impl<'a> Keys<'a> {
    pub fn new(all: &'a [Value], channel: &str, old: bool) -> Keys<'a> {
        let own = all.iter().filter(|k| k["channel"] == channel);
        let mut all: Vec<Key<'a>> = own
            .filter_map(|k| {
                let points = k["data_points"].as_array()?;
                let first = points.first()?;
                let time = &k["time"];
                let time = time.as_f64().or_else(|| time.as_str()?.parse().ok())?;
                Some(Key {
                    time: time.max(0.0),
                    how: match k["interpolation"].as_str() {
                        Some("catmullrom") => How::Curve,
                        Some("step") => How::Step,
                        Some("bezier") => How::Bezier,
                        _ => How::Line,
                    },
                    points: [first, points.get(1).unwrap_or(first)],
                    own: k,
                })
            })
            .collect();
        all.sort_by(|a, b| a.time.total_cmp(&b.time));
        let turned = match channel {
            "rotation" if old => [-1.0, -1.0, 1.0],
            "position" if old => [-1.0, 1.0, 1.0],
            _ => [1.0; 3],
        };
        Keys {
            all,
            usual: if channel == "scale" { 1.0 } else { 0.0 },
            turned,
        }
    }

    pub fn end(&self) -> Option<f64> {
        self.all.last().map(|k| k.time)
    }

    /// 只有一个时刻，写的又不是随时间变的算式。
    pub fn still(&self) -> bool {
        self.all.len() == 1
            && ["x", "y", "z"].iter().all(|n| {
                let v = &self.all[0].points[0][*n];
                v.is_number() || v.as_str().is_none_or(|s| s.trim().parse::<f64>().is_ok())
            })
    }

    fn value(&self, v: &Value, now: f64) -> V3 {
        let one = |i: usize| {
            let own = match &v[["x", "y", "z"][i]] {
                Value::Number(n) => n.as_f64(),
                Value::String(s) if s.trim().is_empty() => None,
                Value::String(s) => Some(molang(s, now)),
                _ => None,
            };
            own.filter(|v| v.is_finite()).unwrap_or(self.usual) * self.turned[i]
        };
        [one(0), one(1), one(2)]
    }

    pub fn at(&self, now: f64) -> V3 {
        let i = self.all.partition_point(|k| k.time <= now + 1e-6);
        let of = |k: &Key<'_>, side: usize| self.value(k.points[side], now);
        let Some(a) = i.checked_sub(1).map(|i| &self.all[i]) else {
            return of(&self.all[0], 0);
        };
        let Some(b) = self.all.get(i) else {
            return of(a, 1);
        };
        let t = ((now - a.time) / (b.time - a.time)).clamp(0.0, 1.0);
        let (p, q) = (of(a, 1), of(b, 0));
        let mix = |f: &dyn Fn(usize) -> f64| [f(0), f(1), f(2)];
        match (a.how, b.how) {
            (How::Step, _) => p,
            (How::Bezier, _) | (_, How::Bezier) => mix(&|k| {
                let hand = |key: &Key<'_>, side: &str, usual: f64| {
                    let time = key.own[format!("bezier_{side}_time")][k].as_f64();
                    let value = key.own[format!("bezier_{side}_value")][k].as_f64();
                    let own = key.how == How::Bezier;
                    let value = value.unwrap_or(0.0) * self.turned[k];
                    if own {
                        (time.unwrap_or(usual), value)
                    } else {
                        (0.0, 0.0)
                    }
                };
                let long = b.time - a.time;
                let (at, av) = hand(a, "right", 0.1);
                let (bt, bv) = hand(b, "left", -0.1);
                let (at, bt) = (at.clamp(0.0, long), (long + bt).clamp(0.0, long));
                let curve = |s: f64, [a, b, c, d]: [f64; 4]| {
                    let r = 1.0 - s;
                    r * r * r * a + 3.0 * r * r * s * b + 3.0 * r * s * s * c + s * s * s * d
                };
                // 哪一处走到了现在。
                let (mut low, mut high) = (0.0, 1.0);
                for _ in 0..30 {
                    let s = (low + high) / 2.0;
                    if curve(s, [0.0, at, bt, long]) < t * long {
                        low = s;
                    } else {
                        high = s;
                    }
                }
                curve(low, [p[k], p[k] + av, q[k] + bv, q[k]])
            }),
            (How::Curve, _) | (_, How::Curve) => {
                // 两边再远一个的；到头了就是自己。
                let before = i.checked_sub(2).map_or(p, |i| of(&self.all[i], 1));
                let after = self.all.get(i + 1).map_or(q, |k| of(k, 0));
                mix(&|k| {
                    let (m, n) = ((q[k] - before[k]) / 2.0, (after[k] - p[k]) / 2.0);
                    let (t2, t3) = (t * t, t * t * t);
                    (2.0 * t3 - 3.0 * t2 + 1.0) * p[k]
                        + (t3 - 2.0 * t2 + t) * m
                        + (3.0 * t2 - 2.0 * t3) * q[k]
                        + (t3 - t2) * n
                })
            }
            _ => mix(&|k| p[k] + (q[k] - p[k]) * t),
        }
    }
}

/// 算一条 Molang 算式；不认识的名字（游戏里才有的数）算零。
pub fn molang(s: &str, now: f64) -> f64 {
    let mut p = Words {
        rest: s.trim(),
        now,
        deep: 0,
    };
    let v = p.choice();
    if v.is_finite() { v } else { 0.0 }
}

struct Words<'a> {
    rest: &'a str,
    now: f64,
    deep: usize,
}

impl Words<'_> {
    fn take(&mut self, s: &str) -> bool {
        self.rest = self.rest.trim_start();
        match self.rest.strip_prefix(s) {
            Some(r) => {
                self.rest = r;
                true
            }
            None => false,
        }
    }

    fn choice(&mut self) -> f64 {
        self.deep += 1;
        if self.deep > 100 {
            self.rest = "";
            return 0.0;
        }
        let v = self.compare();
        let v = if self.take("?") {
            let a = self.choice();
            let b = if self.take(":") { self.choice() } else { 0.0 };
            if v != 0.0 { a } else { b }
        } else {
            v
        };
        self.deep -= 1;
        v
    }

    fn compare(&mut self) -> f64 {
        let a = self.sum();
        let is = |v: bool| f64::from(u8::from(v));
        for (s, f) in [
            ("<=", (|a, b| a <= b) as fn(f64, f64) -> bool),
            (">=", |a, b| a >= b),
            ("==", |a, b| a == b),
            ("!=", |a, b| a != b),
            ("<", |a, b| a < b),
            (">", |a, b| a > b),
            ("&&", |a, b| a != 0.0 && b != 0.0),
            ("||", |a, b| a != 0.0 || b != 0.0),
        ] {
            if self.take(s) {
                return is(f(a, self.compare()));
            }
        }
        a
    }

    fn sum(&mut self) -> f64 {
        let mut v = self.product();
        loop {
            if self.take("+") {
                v += self.product();
            } else if self.take("-") {
                v -= self.product();
            } else {
                return v;
            }
        }
    }

    fn product(&mut self) -> f64 {
        let mut v = self.one();
        loop {
            if self.take("*") {
                v *= self.one();
            } else if self.take("/") {
                v /= self.one();
            } else {
                return v;
            }
        }
    }

    fn one(&mut self) -> f64 {
        self.deep += 1;
        if self.deep > 100 {
            self.rest = "";
            return 0.0;
        }
        let v = self.alone();
        self.deep -= 1;
        v
    }

    fn alone(&mut self) -> f64 {
        if self.take("-") {
            return -self.one();
        }
        if self.take("!") {
            return f64::from(u8::from(self.one() == 0.0));
        }
        if self.take("(") {
            let v = self.choice();
            self.take(")");
            return v;
        }
        self.rest = self.rest.trim_start();
        let word = |c: char| c.is_ascii_alphanumeric() || c == '.' || c == '_';
        let end = self.rest.find(|c| !word(c)).unwrap_or(self.rest.len());
        let (own, rest) = self.rest.split_at(end);
        if own.is_empty() {
            // 看不懂的，后面都不算了。
            self.rest = "";
            return 0.0;
        }
        self.rest = rest;
        if own.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
            return own.trim_end_matches('f').parse().unwrap_or(0.0);
        }
        let own = own.to_ascii_lowercase();
        let mut a = Vec::new();
        if self.take("(") {
            while !self.rest.is_empty() && !self.take(")") {
                a.push(self.choice());
                if !self.take(",") && !self.rest.trim_start().starts_with(')') {
                    self.rest = "";
                }
            }
        }
        let at = |i: usize| a.get(i).copied().unwrap_or(0.0);
        let Some(name) = own.strip_prefix("math.") else {
            let time = ["anim_time", "life_time", "time_stamp"];
            let time = time.iter().any(|t| own.ends_with(t));
            return if time {
                self.now
            } else {
                f64::from(u8::from(own == "true"))
            };
        };
        match name {
            "sin" => at(0).to_radians().sin(),
            "cos" => at(0).to_radians().cos(),
            "asin" => at(0).asin().to_degrees(),
            "acos" => at(0).acos().to_degrees(),
            "atan" => at(0).atan().to_degrees(),
            "atan2" => at(0).atan2(at(1)).to_degrees(),
            "abs" => at(0).abs(),
            "sqrt" => at(0).sqrt(),
            "exp" => at(0).exp(),
            "ln" => at(0).ln(),
            "pow" => at(0).powf(at(1)),
            "mod" => at(0) % at(1),
            "min" => at(0).min(at(1)),
            "max" => at(0).max(at(1)),
            "clamp" => at(0).max(at(1)).min(at(2)),
            "lerp" => at(0) + (at(1) - at(0)) * at(2),
            "floor" => at(0).floor(),
            "ceil" => at(0).ceil(),
            "round" => at(0).round(),
            "trunc" => at(0).trunc(),
            "pi" => std::f64::consts::PI,
            _ => 0.0,
        }
    }
}
