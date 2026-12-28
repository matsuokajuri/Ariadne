//! Numbers with units, `calc()`, colours, and mixing two values.

use std::f64::consts::{PI, TAU};
use std::fmt::Write;
use std::str::FromStr;

use crate::css::{Screen, split, words};

/// What relative units are relative to.
#[derive(Clone, Copy, Debug)]
pub struct Unit {
    pub em: f64,
    pub rem: f64,
    pub screen: Screen,
    /// What 100% is.
    pub whole: f64,
}

impl Unit {
    pub fn plain(screen: Screen) -> Unit {
        Unit {
            em: 16.0,
            rem: 16.0,
            screen,
            whole: 100.0,
        }
    }
    pub fn of(self, whole: f64) -> Unit {
        Unit { whole, ..self }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Number,
    Length,
    /// In degrees.
    Angle,
    /// In seconds.
    Time,
}

/// A number and what follows it.
fn number(s: &str) -> Option<(f64, &str)> {
    let b = s.as_bytes();
    let mut i = usize::from(matches!(b.first(), Some(b'+' | b'-')));
    let digits = |i: usize| b[i..].iter().take_while(|c| c.is_ascii_digit()).count();
    let whole = digits(i);
    i += whole;
    let mut part = 0;
    if b.get(i) == Some(&b'.') {
        part = digits(i + 1);
        if part > 0 {
            i += 1 + part;
        }
    }
    if whole + part == 0 {
        return None;
    }
    if matches!(b.get(i), Some(b'e' | b'E')) {
        let k = i + 1 + usize::from(matches!(b.get(i + 1), Some(b'+' | b'-')));
        let n = if k <= b.len() { digits(k) } else { 0 };
        if n > 0 {
            i = k + n;
        }
    }
    Some((s[..i].parse().ok()?, &s[i..]))
}

struct Calc<'a> {
    s: &'a str,
    unit: &'a Unit,
    names: &'a [(char, f64)],
    depth: usize,
}

type Got = (f64, Kind);

impl Calc<'_> {
    fn skip(&mut self) {
        self.s = self.s.trim_start();
    }

    fn eat(&mut self, c: char) -> bool {
        self.skip();
        match self.s.strip_prefix(c) {
            Some(r) => {
                self.s = r;
                true
            }
            None => false,
        }
    }

    fn sum(&mut self) -> Option<Got> {
        self.depth += 1;
        if self.depth > 32 {
            return None;
        }
        let mut a = self.product()?;
        loop {
            let sign = match () {
                () if self.eat('+') => 1.0,
                () if self.eat('-') => -1.0,
                () => break,
            };
            let b = self.product()?;
            a = (
                a.0 + sign * b.0,
                if a.1 == Kind::Number { b.1 } else { a.1 },
            );
        }
        self.depth -= 1;
        Some(a)
    }

    fn product(&mut self) -> Option<Got> {
        let mut a = self.atom()?;
        loop {
            if self.eat('*') {
                let b = self.atom()?;
                a = (a.0 * b.0, if a.1 == Kind::Number { b.1 } else { a.1 });
            } else if self.eat('/') {
                let b = self.atom()?;
                let same = a.1 == b.1;
                a = (a.0 / b.0, if same { Kind::Number } else { a.1 });
            } else {
                return Some(a);
            }
        }
    }

    fn atom(&mut self) -> Option<Got> {
        self.skip();
        if self.eat('(') {
            let v = self.sum()?;
            return self.eat(')').then_some(v);
        }
        if let Some((v, rest)) = number(self.s) {
            let n = rest
                .find(|c: char| !(c.is_ascii_alphabetic() || c == '%'))
                .unwrap_or(rest.len());
            let (unit, rest) = rest.split_at(n);
            self.s = rest;
            return self.measure(v, unit);
        }
        let (minus, s) = match self.s.strip_prefix('-') {
            Some(r) if r.starts_with(|c: char| c.is_ascii_alphabetic()) => (-1.0, r),
            _ => (1.0, self.s),
        };
        let n = s
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
            .unwrap_or(s.len());
        let name = s[..n].to_ascii_lowercase();
        self.s = &s[n..];
        if n > 0 && self.s.starts_with('(') {
            self.s = &self.s[1..];
            return self.function(&name).map(|v| (minus * v.0, v.1));
        }
        let mut one = name.chars();
        if let (Some(c), None) = (one.next(), one.next())
            && let Some(v) = self.names.iter().find(|v| v.0 == c)
        {
            return Some((minus * v.1, Kind::Number));
        }
        let v = match name.as_str() {
            "alpha" => self.names.iter().find(|v| v.0 == '/')?.1,
            "none" => 0.0,
            "pi" => PI,
            "e" => std::f64::consts::E,
            "infinity" => f64::MAX,
            _ => return None,
        };
        Some((minus * v, Kind::Number))
    }

    fn measure(&self, v: f64, unit: &str) -> Option<Got> {
        let u = self.unit;
        let (w, h) = (u.screen.width / 100.0, u.screen.height / 100.0);
        let k = match unit.to_ascii_lowercase().as_str() {
            "" => return Some((v, Kind::Number)),
            "%" => u.whole / 100.0,
            "px" => 1.0,
            "em" => u.em,
            "rem" => u.rem,
            "ex" | "ch" => u.em / 2.0,
            "lh" | "ic" | "cap" => u.em,
            "vw" | "svw" | "lvw" | "dvw" | "cqw" | "vi" => w,
            "vh" | "svh" | "lvh" | "dvh" | "cqh" | "vb" => h,
            "vmin" => w.min(h),
            "vmax" => w.max(h),
            "in" => 96.0,
            "cm" => 96.0 / 2.54,
            "mm" => 9.6 / 2.54,
            "q" => 2.4 / 2.54,
            "pt" => 4.0 / 3.0,
            "pc" => 16.0,
            "deg" => return Some((v, Kind::Angle)),
            "grad" => return Some((v * 0.9, Kind::Angle)),
            "rad" => return Some((v.to_degrees(), Kind::Angle)),
            "turn" => return Some((v * 360.0, Kind::Angle)),
            "s" => return Some((v, Kind::Time)),
            "ms" => return Some((v / 1000.0, Kind::Time)),
            _ => return None,
        };
        Some((v * k, Kind::Length))
    }

    fn function(&mut self, name: &str) -> Option<Got> {
        let mut args = vec![self.sum()?];
        while self.eat(',') {
            args.push(self.sum()?);
        }
        if !self.eat(')') {
            return None;
        }
        let (a, kind) = args[0];
        let turn = match kind {
            Kind::Number => a,
            _ => a.to_radians(),
        };
        let kind = args.iter().map(|a| a.1).find(|k| *k != Kind::Number);
        let kind = kind.unwrap_or(Kind::Number);
        let get = |i: usize| args.get(i).map(|a| a.0);
        let plain = |v: f64| Some((v, Kind::Number));
        let angle = |v: f64| Some((v.to_degrees(), Kind::Angle));
        match name {
            "calc" | "-webkit-calc" => Some((a, kind)),
            "min" => Some((args.iter().map(|a| a.0).fold(f64::MAX, f64::min), kind)),
            "max" => Some((args.iter().map(|a| a.0).fold(f64::MIN, f64::max), kind)),
            "clamp" => Some((get(1)?.min(get(2)?).max(a), kind)),
            "abs" => Some((a.abs(), kind)),
            "sign" => plain(a.signum()),
            "round" => {
                let step = get(1).unwrap_or(1.0);
                Some(((a / step).round() * step, kind))
            }
            "mod" => Some((a.rem_euclid(get(1)?), kind)),
            "rem" => Some((a % get(1)?, kind)),
            "sin" => plain(turn.sin()),
            "cos" => plain(turn.cos()),
            "tan" => plain(turn.tan()),
            "asin" => angle(a.asin()),
            "acos" => angle(a.acos()),
            "atan" => angle(a.atan()),
            "atan2" => angle(a.atan2(get(1)?)),
            "sqrt" => plain(a.sqrt()),
            "pow" => plain(a.powf(get(1)?)),
            "exp" => plain(a.exp()),
            "hypot" => Some((args.iter().map(|a| a.0 * a.0).sum::<f64>().sqrt(), kind)),
            _ => None,
        }
    }
}

/// A single value: a number with or without a unit, or a function that makes one.
pub fn measure(s: &str, unit: &Unit) -> Option<Got> {
    named(s, unit, &[])
}

fn named(s: &str, unit: &Unit, names: &[(char, f64)]) -> Option<Got> {
    let mut c = Calc {
        s: s.trim(),
        unit,
        names,
        depth: 0,
    };
    let v = c.atom()?;
    (c.s.trim().is_empty() && v.0.is_finite()).then_some(v)
}

pub fn length(s: &str, unit: &Unit) -> Option<f64> {
    let (v, k) = measure(s, unit)?;
    matches!(k, Kind::Number | Kind::Length).then_some(v)
}

/// In degrees.
pub fn angle(s: &str) -> Option<f64> {
    let unit = Unit::plain(NOWHERE);
    let (v, k) = measure(s, &unit)?;
    (k == Kind::Angle || v == 0.0 || k == Kind::Number).then_some(v)
}

/// In seconds.
pub fn time(s: &str) -> Option<f64> {
    let unit = Unit::plain(NOWHERE);
    let (v, k) = measure(s, &unit)?;
    (k == Kind::Time || v == 0.0).then_some(v)
}

/// Has a unit of time.
pub fn is_time(s: &str) -> bool {
    measure(s, &Unit::plain(NOWHERE)).is_some_and(|v| v.1 == Kind::Time)
}

const NOWHERE: Screen = Screen {
    width: 0.0,
    height: 0.0,
};

/// A length in a media query.
pub fn px(s: &str, screen: Screen) -> Option<f64> {
    length(s, &Unit::plain(screen))
}

/// A number as short as it can be written.
pub fn short(v: f64) -> String {
    if !v.is_finite() {
        return "0".to_owned();
    }
    let digits = match v.abs() {
        a if a >= 1000.0 => 3,
        a if a >= 1.0 => 5,
        _ => 7,
    };
    let s = format!("{v:.digits$}");
    let s = match s.contains('.') {
        true => s.trim_end_matches('0').trim_end_matches('.'),
        false => &s,
    };
    match s {
        "-0" | "" => "0".to_owned(),
        s => s.to_owned(),
    }
}

// --- Colours --------------------------------------------------------------------------------

/// sRGB with its transfer curve, 0 to 1, not multiplied by the alpha.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgba(pub [f64; 4]);

impl Rgba {
    pub const BLACK: Rgba = Rgba([0.0, 0.0, 0.0, 1.0]);

    pub fn css(self) -> String {
        let b = self.0.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8);
        match b[3] {
            255 => format!("#{:02x}{:02x}{:02x}", b[0], b[1], b[2]),
            _ => format!("#{:02x}{:02x}{:02x}{:02x}", b[0], b[1], b[2], b[3]),
        }
    }

    pub fn mix(self, to: Rgba, t: f64) -> Rgba {
        blend(self.0, to.0, t).map_or(self, Rgba)
    }
}

/// Between two colours, each weighted by its alpha.
fn blend(a: [f64; 4], b: [f64; 4], t: f64) -> Option<[f64; 4]> {
    let alpha = a[3] + (b[3] - a[3]) * t;
    let one = |i: usize| (a[i] * a[3] * (1.0 - t) + b[i] * b[3] * t) / alpha;
    match alpha > 0.0 {
        true => Some([one(0), one(1), one(2), alpha]),
        false => Some([a[0], a[1], a[2], 0.0]),
    }
}

fn linear(c: f64) -> f64 {
    let a = c.abs();
    let v = match a <= 0.04045 {
        true => a / 12.92,
        false => ((a + 0.055) / 1.055).powf(2.4),
    };
    v.copysign(c)
}

fn curved(c: f64) -> f64 {
    let a = c.abs();
    let v = match a <= 0.003_130_8 {
        true => a * 12.92,
        false => 1.055 * a.powf(1.0 / 2.4) - 0.055,
    };
    v.copysign(c)
}

type M3 = [[f64; 3]; 3];

fn times(m: &M3, v: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|r| (0..3).map(|c| m[r][c] * v[c]).sum())
}

fn inverse(m: &M3) -> M3 {
    let c = |r: usize, k: usize| {
        let (a, b) = ((r + 1) % 3, (r + 2) % 3);
        let (d, e) = ((k + 1) % 3, (k + 2) % 3);
        m[a][d] * m[b][e] - m[a][e] * m[b][d]
    };
    let det: f64 = (0..3).map(|k| m[0][k] * c(0, k)).sum();
    std::array::from_fn(|r| std::array::from_fn(|k| c(k, r) / det))
}

const SRGB: M3 = [
    [0.412_390_8, 0.357_584_34, 0.180_480_79],
    [0.212_639, 0.715_168_68, 0.072_192_32],
    [0.019_330_82, 0.119_194_78, 0.950_532_15],
];
const P3: M3 = [
    [0.486_570_95, 0.265_667_69, 0.198_217_29],
    [0.228_974_56, 0.691_738_52, 0.079_286_91],
    [0.0, 0.045_113_38, 1.043_944_37],
];
const REC2020: M3 = [
    [0.636_958_05, 0.144_616_9, 0.168_880_98],
    [0.262_700_21, 0.677_998_07, 0.059_301_72],
    [0.0, 0.028_072_69, 1.060_985_06],
];
/// From D65 to D50.
const D50: M3 = [
    [1.047_929_8, 0.022_946_79, -0.050_192_27],
    [0.029_627_82, 0.990_434_48, -0.017_073_83],
    [-0.009_243_06, 0.015_055_14, 0.751_874_28],
];
const WHITE: [f64; 3] = [0.964_295_68, 1.0, 0.825_104_6];
const OK1: M3 = [
    [0.412_221_470_8, 0.536_332_536_3, 0.051_445_992_9],
    [0.211_903_498_2, 0.680_699_545_1, 0.107_396_956_6],
    [0.088_302_461_9, 0.281_718_837_6, 0.629_978_700_5],
];
const OK2: M3 = [
    [0.210_454_255_3, 0.793_617_785, -0.004_072_046_8],
    [1.977_998_495_1, -2.428_592_205, 0.450_593_709_9],
    [0.025_904_037_1, 0.782_771_766_2, -0.808_675_766],
];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Space {
    Srgb,
    Linear,
    P3,
    Rec2020,
    Xyz,
    Xyz50,
    Hsl,
    Hwb,
    Lab,
    Lch,
    Oklab,
    Oklch,
}

impl Space {
    fn named(s: &str) -> Option<Space> {
        Some(match s.to_ascii_lowercase().as_str() {
            "srgb" | "rgb" | "rgba" => Space::Srgb,
            "srgb-linear" => Space::Linear,
            "display-p3" => Space::P3,
            "rec2020" => Space::Rec2020,
            "xyz" | "xyz-d65" => Space::Xyz,
            "xyz-d50" => Space::Xyz50,
            "hsl" | "hsla" => Space::Hsl,
            "hwb" => Space::Hwb,
            "lab" => Space::Lab,
            "lch" => Space::Lch,
            "oklab" => Space::Oklab,
            "oklch" => Space::Oklch,
            _ => return None,
        })
    }

    /// What its channels are called and what 100% of each is.
    fn channels(self) -> [(char, f64); 3] {
        match self {
            Space::Srgb | Space::Linear | Space::P3 | Space::Rec2020 => {
                [('r', 1.0), ('g', 1.0), ('b', 1.0)]
            }
            Space::Xyz | Space::Xyz50 => [('x', 1.0), ('y', 1.0), ('z', 1.0)],
            Space::Hsl => [('h', 360.0), ('s', 100.0), ('l', 100.0)],
            Space::Hwb => [('h', 360.0), ('w', 100.0), ('b', 100.0)],
            Space::Lab => [('l', 100.0), ('a', 125.0), ('b', 125.0)],
            Space::Lch => [('l', 100.0), ('c', 150.0), ('h', 360.0)],
            Space::Oklab => [('l', 1.0), ('a', 0.4), ('b', 0.4)],
            Space::Oklch => [('l', 1.0), ('c', 0.4), ('h', 360.0)],
        }
    }

    fn hue(self) -> Option<usize> {
        self.channels().iter().position(|c| c.0 == 'h')
    }

    fn to_srgb(self, v: [f64; 3]) -> [f64; 3] {
        let from = |m: &M3, v: [f64; 3]| times(&inverse(&SRGB), times(m, v)).map(curved);
        let polar = |v: [f64; 3]| {
            let h = v[2].to_radians();
            [v[0], v[1] * h.cos(), v[1] * h.sin()]
        };
        match self {
            Space::Srgb => v,
            Space::Linear => v.map(curved),
            Space::P3 => from(&P3, v.map(linear)),
            Space::Rec2020 => {
                let l = |c: f64| match c.abs() < 0.081_242_86 {
                    true => c / 4.5,
                    false => ((c.abs() + 0.099_296_83) / 1.099_296_83).powf(1.0 / 0.45),
                };
                from(&REC2020, v.map(l))
            }
            Space::Xyz => times(&inverse(&SRGB), v).map(curved),
            Space::Xyz50 => Space::Xyz.to_srgb(times(&inverse(&D50), v)),
            Space::Hsl => {
                let (h, s, l) = (v[0].rem_euclid(360.0), v[1] / 100.0, v[2] / 100.0);
                let a = s * l.min(1.0 - l);
                [0.0, 8.0, 4.0].map(|n| {
                    let k = (n + h / 30.0) % 12.0;
                    l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
                })
            }
            Space::Hwb => {
                let (w, b) = (v[1] / 100.0, v[2] / 100.0);
                if w + b >= 1.0 {
                    return [w / (w + b); 3];
                }
                let c = Space::Hsl.to_srgb([v[0], 100.0, 50.0]);
                c.map(|c| c * (1.0 - w - b) + w)
            }
            Space::Lch => Space::Lab.to_srgb(polar(v)),
            Space::Oklch => Space::Oklab.to_srgb(polar(v)),
            Space::Lab => {
                let y = (v[0] + 16.0) / 116.0;
                let f = [v[1] / 500.0 + y, y, y - v[2] / 200.0];
                let xyz = std::array::from_fn(|i| {
                    let c = f[i].powi(3);
                    let c = match c > 216.0 / 24389.0 {
                        true => c,
                        false => (116.0 * f[i] - 16.0) * 27.0 / 24389.0,
                    };
                    c * WHITE[i]
                });
                Space::Xyz50.to_srgb(xyz)
            }
            Space::Oklab => {
                let lms = times(&inverse(&OK2), v).map(|c| c.powi(3));
                times(&inverse(&OK1), lms).map(curved)
            }
        }
    }

    fn of_srgb(self, v: [f64; 3]) -> [f64; 3] {
        let xyz = || times(&SRGB, v.map(linear));
        let polar = |v: [f64; 3]| {
            let h = v[2].atan2(v[1]).to_degrees().rem_euclid(360.0);
            [v[0], v[1].hypot(v[2]), h]
        };
        match self {
            Space::Srgb => v,
            Space::Linear => v.map(linear),
            Space::P3 => times(&inverse(&P3), xyz()).map(curved),
            Space::Rec2020 => {
                let c = |c: f64| match c.abs() < 0.018_053_97 {
                    true => c * 4.5,
                    false => 1.099_296_83 * c.abs().powf(0.45) - 0.099_296_83,
                };
                times(&inverse(&REC2020), xyz()).map(c)
            }
            Space::Xyz => xyz(),
            Space::Xyz50 => times(&D50, xyz()),
            Space::Hsl => {
                let (max, min) = (v[0].max(v[1]).max(v[2]), v[0].min(v[1]).min(v[2]));
                let (l, d) = ((max + min) / 2.0, max - min);
                let s = match d > 0.0 && l > 0.0 && l < 1.0 {
                    true => (max - l) / l.min(1.0 - l),
                    false => 0.0,
                };
                [hue(v, max, d), s * 100.0, l * 100.0]
            }
            Space::Hwb => {
                let (max, min) = (v[0].max(v[1]).max(v[2]), v[0].min(v[1]).min(v[2]));
                [hue(v, max, max - min), min * 100.0, (1.0 - max) * 100.0]
            }
            Space::Lab => {
                let x = Space::Xyz50.of_srgb(v);
                let f: [f64; 3] = std::array::from_fn(|i| {
                    let c = x[i] / WHITE[i];
                    match c > 216.0 / 24389.0 {
                        true => c.cbrt(),
                        false => (24389.0 / 27.0 * c + 16.0) / 116.0,
                    }
                });
                let (a, b) = (500.0 * (f[0] - f[1]), 200.0 * (f[1] - f[2]));
                [116.0 * f[1] - 16.0, a, b]
            }
            Space::Lch => polar(Space::Lab.of_srgb(v)),
            Space::Oklab => times(&OK2, times(&OK1, v.map(linear)).map(f64::cbrt)),
            Space::Oklch => polar(Space::Oklab.of_srgb(v)),
        }
    }
}

fn hue(v: [f64; 3], max: f64, d: f64) -> f64 {
    if d <= 0.0 {
        return 0.0;
    }
    let h = match () {
        () if max == v[0] => (v[1] - v[2]) / d,
        () if max == v[1] => (v[2] - v[0]) / d + 2.0,
        () => (v[0] - v[1]) / d + 4.0,
    };
    (h * 60.0).rem_euclid(360.0)
}

/// A colour in any of CSS's notations; `current` is what `currentColor` is.
pub fn color(s: &str, current: Rgba) -> Option<Rgba> {
    crate::tree::deeper(16, || color_at(s.trim(), current))
}

fn color_at(s: &str, current: Rgba) -> Option<Rgba> {
    let low = s.to_ascii_lowercase();
    match low.as_str() {
        "currentcolor" => return Some(current),
        "transparent" => return Some(Rgba([0.0; 4])),
        "rebeccapurple" => return Some(Rgba([0.4, 0.2, 0.6, 1.0])),
        _ => {}
    }
    let Some((name, args)) = low.strip_suffix(')').and_then(|s| s.split_once('(')) else {
        if !low.starts_with('#') && !low.bytes().all(|b| b.is_ascii_lowercase()) {
            return None;
        }
        let c = svgtypes::Color::from_str(&low).ok()?;
        let c = [c.red, c.green, c.blue, c.alpha];
        return Some(Rgba(c.map(|c| f64::from(c) / 255.0)));
    };
    match name {
        "light-dark" => return color(split(args, b',').first()?, current),
        "color-mix" => return color_mix(args, current),
        _ => {}
    }
    // Commas (as they were written once) or spaces, and a slash before the alpha.
    let (args, alpha) = match split(args, b'/')[..] {
        [a, b] => (a, Some(b)),
        _ => (args, None),
    };
    let args = args.replace(',', " ");
    let mut args = words(&args);
    let mut base = None;
    if args.first() == Some(&"from") {
        base = Some(color(args.get(1)?, current)?);
        args.drain(..2);
    }
    let space = match name {
        "color" => Space::named(args.remove(0))?,
        n => Space::named(n).filter(|_| n != "srgb")?,
    };
    let bytes = name.starts_with("rgb");
    let mut names = Vec::new();
    if let Some(b) = base {
        let v = space.of_srgb([b.0[0], b.0[1], b.0[2]]);
        let scale = if bytes { 255.0 } else { 1.0 };
        let all = space.channels().into_iter().zip(v);
        names.extend(all.map(|((n, _), v)| (n, v * scale)));
        names.push(('/', b.0[3]));
    }
    let unit = Unit::plain(NOWHERE);
    let mut v = [0.0; 3];
    for (i, (_, whole)) in space.channels().into_iter().enumerate() {
        let whole = if bytes { 255.0 } else { whole };
        v[i] = named(args.get(i)?, &unit.of(whole), &names)?.0;
        if bytes {
            v[i] /= 255.0;
        }
    }
    let alpha = alpha.map(str::trim).or_else(|| args.get(3).copied());
    let alpha = match alpha {
        Some(a) => named(a, &unit.of(1.0), &names)?.0.clamp(0.0, 1.0),
        None => base.map_or(1.0, |b| b.0[3]),
    };
    let c = space.to_srgb(v);
    Some(Rgba([c[0], c[1], c[2], alpha]))
}

fn color_mix(args: &str, current: Rgba) -> Option<Rgba> {
    let parts = split(args, b',');
    let [how, one, two] = parts[..] else {
        return None;
    };
    let how = words(how);
    let space = Space::named(how.get(1)?)?;
    let read = |s: &str| {
        let unit = Unit::plain(NOWHERE);
        let (mut c, mut share) = (None, None);
        for w in words(s) {
            match w.ends_with('%').then(|| length(w, &unit)).flatten() {
                Some(v) => share = Some(v / 100.0),
                None => c = Some(color(w, current)?),
            }
        }
        Some((c?, share))
    };
    let ((a, p), (b, q)) = (read(one)?, read(two)?);
    let (p, q) = match (p, q) {
        (None, None) => (0.5, 0.5),
        (Some(p), None) => (p, 1.0 - p),
        (None, Some(q)) => (1.0 - q, q),
        (Some(p), Some(q)) => (p, q),
    };
    if p + q <= 0.0 {
        return None;
    }
    let t = q / (p + q);
    let into = |c: Rgba| {
        let v = space.of_srgb([c.0[0], c.0[1], c.0[2]]);
        [v[0], v[1], v[2], c.0[3]]
    };
    let (mut a, mut b) = (into(a), into(b));
    let mut turn = 0.0;
    if let Some(h) = space.hue() {
        // A grey has no hue of its own.
        let chroma = 1;
        if a[chroma].abs() < 1e-4 {
            a[h] = b[h];
        } else if b[chroma].abs() < 1e-4 {
            b[h] = a[h];
        }
        let mut d = b[h] - a[h];
        match how.get(2).copied() {
            Some("longer") if d.abs() < 180.0 => d -= 360.0 * d.signum(),
            Some("increasing") if d < 0.0 => d += 360.0,
            Some("decreasing") if d > 0.0 => d -= 360.0,
            None | Some("shorter") if d.abs() > 180.0 => d -= 360.0 * d.signum(),
            _ => {}
        }
        turn = a[h] + d * t;
    }
    let mut c = blend(a, b, t)?;
    if let Some(h) = space.hue() {
        c[h] = turn;
    }
    let v = space.to_srgb([c[0], c[1], c[2]]);
    Some(Rgba([v[0], v[1], v[2], c[3] * (p + q).min(1.0)]))
}

// --- Between two values ---------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum Piece {
    Num(f64, String),
    Color(Rgba),
    Text(String),
}

/// A value taken apart into what can change bit by bit and what can't.
pub fn pieces(s: &str) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut s = s.trim();
    let mut text = String::new();
    let mut gap = false;
    while let Some(c) = s.chars().next() {
        if c.is_ascii_whitespace() || c == ',' {
            gap = true;
            s = &s[1..];
            continue;
        }
        if gap && !(out.is_empty() && text.is_empty()) {
            text.push(' ');
        }
        gap = false;
        let mut push = |p: Piece| {
            if !text.is_empty() {
                out.push(Piece::Text(std::mem::take(&mut text)));
            }
            out.push(p);
        };
        if let Some((v, rest)) = number(s) {
            let n = rest
                .find(|c: char| !(c.is_ascii_alphabetic() || c == '%'))
                .unwrap_or(rest.len());
            push(Piece::Num(v, rest[..n].to_ascii_lowercase()));
            s = &rest[n..];
            continue;
        }
        let word = |c: char| c.is_ascii_alphanumeric() || matches!(c, '#' | '-' | '_') || c > '~';
        let n = s.find(|c: char| !word(c)).unwrap_or(s.len());
        if n == 0 {
            text.push(c);
            s = &s[c.len_utf8()..];
            continue;
        }
        // A function's name goes with what is in its brackets for links and colours.
        let whole = match s[n..].starts_with('(') {
            true => s[n..].find(')').map(|e| n + e + 1),
            false => Some(n),
        };
        if let Some(e) = whole
            && let Some(c) = color(&s[..e], Rgba::BLACK)
            && !s[..e].eq_ignore_ascii_case("currentcolor")
        {
            push(Piece::Color(c));
            s = &s[e..];
            continue;
        }
        let e = match s[..n].eq_ignore_ascii_case("url") {
            true => whole.unwrap_or(s.len()),
            false => n,
        };
        text.push_str(&s[..e]);
        s = &s[e..];
    }
    if !text.is_empty() {
        out.push(Piece::Text(text));
    }
    out
}

pub fn joined(p: &[Piece]) -> String {
    let mut s = String::new();
    for p in p {
        match p {
            Piece::Num(v, u) => {
                // Two numbers next to each other.
                if s.ends_with(|c: char| c.is_ascii_digit() || c == '.' || c == '%') {
                    s.push(' ');
                }
                let _ = write!(s, "{}{u}", short(*v));
            }
            Piece::Color(c) => s.push_str(&c.css()),
            Piece::Text(t) => s.push_str(t),
        }
    }
    s
}

/// `a` and `b` put together piece by piece, or nothing if they are not built alike.
fn both(
    a: &str,
    b: &str,
    num: impl Fn(f64, f64) -> f64,
    col: impl Fn(Rgba, Rgba) -> Rgba,
) -> Option<String> {
    let (a, b) = (pieces(a), pieces(b));
    if a.len() != b.len() {
        return None;
    }
    let one = |(a, b): (&Piece, &Piece)| match (a, b) {
        (Piece::Num(x, u), Piece::Num(y, v)) => {
            let unit = match (u.as_str(), v.as_str()) {
                (u, v) if u == v => u,
                ("", v) if *x == 0.0 => v,
                (u, "") if *y == 0.0 => u,
                ("", "px") | ("px", "") => "px",
                _ => return None,
            };
            Some(Piece::Num(num(*x, *y), unit.to_owned()))
        }
        (Piece::Color(x), Piece::Color(y)) => Some(Piece::Color(col(*x, *y))),
        (a, b) if a == b => Some(a.clone()),
        _ => None,
    };
    let all: Option<Vec<Piece>> = a.iter().zip(&b).map(one).collect();
    all.map(|a| joined(&a))
}

/// The value `t` of the way from `a` to `b`.
pub fn mix(a: &str, b: &str, t: f64) -> Option<String> {
    if a == b {
        return Some(a.to_owned());
    }
    both(a, b, |a, b| a + (b - a) * t, |a, b| a.mix(b, t))
}

/// `a` and `k` times `b`.
pub fn plus(a: &str, b: &str, k: f64) -> Option<String> {
    let col = |a: Rgba, b: Rgba| {
        let mut c = a.0;
        for (c, b) in c.iter_mut().zip(b.0).take(3) {
            *c += b * k;
        }
        Rgba(c)
    };
    both(a, b, |a, b| a + b * k, col)
}

/// How far apart two values are, for a steady pace.
pub fn apart(a: &str, b: &str) -> f64 {
    let (a, b) = (pieces(a), pieces(b));
    let all = a.iter().zip(&b).map(|(a, b)| match (a, b) {
        (Piece::Num(a, _), Piece::Num(b, _)) => (a - b).powi(2),
        (Piece::Color(a), Piece::Color(b)) => {
            a.0.iter().zip(b.0).map(|(a, b)| (a - b).powi(2)).sum()
        }
        _ => 0.0,
    });
    all.sum::<f64>().sqrt()
}

/// Whole turns taken out of an angle.
pub fn turned(deg: f64) -> f64 {
    (deg.to_radians() % TAU).to_degrees()
}
