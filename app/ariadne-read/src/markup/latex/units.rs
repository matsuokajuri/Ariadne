//! siunitx 写的数和单位：`\SI{9.8}{\metre\per\second\squared}` 写成 9.8 m/s²。

use super::expand::{must, word};

const UNITS: &[(&str, &str)] = &[
    ("metre", "m"),
    ("meter", "m"),
    ("second", "s"),
    ("kilogram", "kg"),
    ("gram", "g"),
    ("ampere", "A"),
    ("kelvin", "K"),
    ("mole", "mol"),
    ("candela", "cd"),
    ("hertz", "Hz"),
    ("newton", "N"),
    ("pascal", "Pa"),
    ("joule", "J"),
    ("watt", "W"),
    ("coulomb", "C"),
    ("volt", "V"),
    ("farad", "F"),
    ("ohm", "Ω"),
    ("siemens", "S"),
    ("weber", "Wb"),
    ("tesla", "T"),
    ("henry", "H"),
    ("celsius", "°C"),
    ("degreeCelsius", "°C"),
    ("lumen", "lm"),
    ("lux", "lx"),
    ("becquerel", "Bq"),
    ("gray", "Gy"),
    ("sievert", "Sv"),
    ("katal", "kat"),
    ("radian", "rad"),
    ("steradian", "sr"),
    ("percent", "%"),
    ("degree", "°"),
    ("arcminute", "′"),
    ("arcsecond", "″"),
    ("minute", "min"),
    ("hour", "h"),
    ("day", "d"),
    ("litre", "L"),
    ("liter", "L"),
    ("tonne", "t"),
    ("hectare", "ha"),
    ("electronvolt", "eV"),
    ("dalton", "Da"),
    ("atomicmassunit", "u"),
    ("bar", "bar"),
    ("angstrom", "Å"),
    ("decibel", "dB"),
    ("bel", "B"),
    ("neper", "Np"),
    ("astronomicalunit", "au"),
    ("bit", "bit"),
    ("byte", "B"),
    ("mmHg", "mmHg"),
    // 常用的简写。
    ("m", "m"),
    ("cm", "cm"),
    ("mm", "mm"),
    ("um", "µm"),
    ("nm", "nm"),
    ("km", "km"),
    ("kg", "kg"),
    ("g", "g"),
    ("mg", "mg"),
    ("s", "s"),
    ("ms", "ms"),
    ("us", "µs"),
    ("ns", "ns"),
    ("Hz", "Hz"),
    ("kHz", "kHz"),
    ("MHz", "MHz"),
    ("GHz", "GHz"),
    ("V", "V"),
    ("mV", "mV"),
    ("A", "A"),
    ("mA", "mA"),
    ("K", "K"),
    ("N", "N"),
    ("J", "J"),
    ("kJ", "kJ"),
    ("W", "W"),
    ("kW", "kW"),
    ("MW", "MW"),
    ("eV", "eV"),
    ("keV", "keV"),
    ("MeV", "MeV"),
    ("GeV", "GeV"),
    ("Pa", "Pa"),
    ("kPa", "kPa"),
    ("MPa", "MPa"),
];

const BEFORE: &[(&str, &str)] = &[
    ("yocto", "y"),
    ("zepto", "z"),
    ("atto", "a"),
    ("femto", "f"),
    ("pico", "p"),
    ("nano", "n"),
    ("micro", "µ"),
    ("milli", "m"),
    ("centi", "c"),
    ("deci", "d"),
    ("deca", "da"),
    ("hecto", "h"),
    ("kilo", "k"),
    ("mega", "M"),
    ("giga", "G"),
    ("tera", "T"),
    ("peta", "P"),
    ("exa", "E"),
    ("zetta", "Z"),
    ("yotta", "Y"),
    ("kibi", "Ki"),
    ("mebi", "Mi"),
    ("gibi", "Gi"),
    ("tebi", "Ti"),
];

fn raised(n: &str) -> String {
    n.chars()
        .map(|c| match c {
            '-' | '\u{2212}' => '⁻',
            '1' => '¹',
            '2' => '²',
            '3' => '³',
            '0' | '4'..='9' => char::from_u32(0x2070 + u32::from(c) - 48).unwrap_or(c),
            c => c,
        })
        .collect()
}

/// 认不得的单位返回 `None`，照原样写。
fn unit(s: &str) -> Option<String> {
    // 每个单位：字、次方、在不在分母里。
    let mut all: Vec<(String, String, bool)> = Vec::new();
    let (mut front, mut power, mut under) = (String::new(), String::new(), false);
    let mut s = s.trim();
    while let Some(c) = s.chars().next() {
        if c != '\\' {
            // 直接写的：`m/s^2`、`kg.m`。
            s = &s[c.len_utf8()..];
            match c {
                '.' | '~' => all.push(("\u{b7}".into(), String::new(), under)),
                '/' => under = true,
                '^' => {
                    let (p, n) = must(s)?;
                    all.last_mut()?.1 = p.to_owned();
                    s = &s[n..];
                }
                c if c.is_whitespace() => {}
                c => match all.last_mut() {
                    Some((w, p, u))
                        if p.is_empty()
                            && *u == under
                            && w.chars().all(char::is_alphabetic)
                            && c.is_alphabetic() =>
                    {
                        w.push(c);
                    }
                    _ => all.push((c.to_string(), String::new(), under)),
                },
            }
            continue;
        }
        let (name, n) = word(s);
        s = &s[n..];
        let last = |all: &mut Vec<(String, String, bool)>, p: &str| {
            all.last_mut().map(|l| p.clone_into(&mut l.1))
        };
        match name {
            "per" => under = true,
            "squared" => last(&mut all, "2")?,
            "cubed" => last(&mut all, "3")?,
            "square" => power = "2".into(),
            "cubic" => power = "3".into(),
            "tothe" => {
                let (p, n) = must(s)?;
                last(&mut all, p)?;
                s = &s[n..];
            }
            "raiseto" => {
                let (p, n) = must(s)?;
                power = p.to_owned();
                s = &s[n..];
            }
            "of" => {
                let (what, n) = must(s)?;
                all.last_mut()?.0.push_str(&format!("({what})"));
                s = &s[n..];
            }
            "," | "%" | "cdot" | "highlight" | "cancel" => {
                if name == "%" {
                    all.push(("%".into(), String::new(), under));
                }
            }
            _ => {
                if let Some((_, p)) = BEFORE.iter().find(|p| p.0 == name) {
                    front.push_str(p);
                    continue;
                }
                let u = UNITS.iter().find(|u| u.0 == name)?.1;
                all.push((format!("{front}{u}"), std::mem::take(&mut power), under));
                front.clear();
                // `\per` 只管后面这一个。
                under = false;
            }
        }
    }
    let mut out = String::new();
    let below = all.iter().filter(|u| u.2).count();
    let mut last = String::new();
    for (w, p, u) in &all {
        let sign = w == "\u{b7}";
        let spaced = !out.is_empty() && !sign && last != "\u{b7}";
        match (*u, below) {
            // 只有一个在分母里的写斜线，多了的写负次方。
            (true, 1) if !out.is_empty() => {
                out.push('/');
                out.push_str(w);
                out.push_str(&raised(p));
            }
            (true, _) => {
                if spaced {
                    out.push('\u{2009}');
                }
                out.push_str(w);
                let p = if p.is_empty() { "1" } else { p };
                out.push_str(&raised(&format!("-{p}")));
            }
            _ => {
                if spaced {
                    out.push('\u{2009}');
                }
                out.push_str(w);
                out.push_str(&raised(p));
            }
        }
        last.clone_from(w);
    }
    // 文字里的百分号要转义。
    Some(out.replace('%', "\\%"))
}

/// `1.2e-3`、`1.23(4)`、`5 +- 1`。
fn number(s: &str) -> String {
    let s: String = s.split_whitespace().collect();
    let s = s.replace("\\pm", "±").replace("+-", "±");
    let (m, e) = match s.find(['e', 'E', 'd', 'D']) {
        Some(i) => (s[..i].to_owned(), Some(s[i + 1..].to_owned())),
        None => (s, None),
    };
    let mut out = m.replace('-', "\u{2212}").replace('x', " × ");
    if let Some(e) = e {
        if !out.is_empty() {
            out.push_str(" × ");
        }
        out.push_str("10");
        out.push_str(&raised(e.trim_start_matches('+')));
    }
    out
}

pub(super) fn written(name: &str, all: &[&str]) -> Option<String> {
    let joined = |n: String, u: &str| {
        let u = unit(u)?;
        // 角度的记号紧跟着数。
        let gap = if u.starts_with(['°', '′', '″']) && u.chars().count() == 1 {
            ""
        } else {
            "\u{a0}"
        };
        Some(format!("{n}{gap}{u}"))
    };
    let list = |s: &str| {
        let own: Vec<String> = s.split(';').map(number).collect();
        own.join(", ")
    };
    match (name, all) {
        ("num", [n]) => Some(number(n)),
        ("numlist", [n]) => Some(list(n)),
        ("ang", [a]) => {
            let mut out = String::new();
            for (p, sign) in a.split(';').zip(['°', '′', '″']) {
                if !p.trim().is_empty() {
                    out.push_str(&number(p));
                    out.push(sign);
                }
            }
            Some(out)
        }
        ("si" | "unit", [u]) => unit(u),
        ("SI" | "qty", [n, u]) => joined(number(n), u),
        ("SIlist", [n, u]) => joined(list(n), u),
        ("numrange", [a, b]) => Some(format!("{}–{}", number(a), number(b))),
        ("SIrange" | "qtyrange", [a, b, u]) => joined(format!("{}–{}", number(a), number(b)), u),
        _ => None,
    }
}
