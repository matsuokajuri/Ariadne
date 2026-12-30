//! Fields in the text of binary drawings: their values with the way to write them.

use std::collections::HashMap;

use crate::binary::formula;
use crate::tree::{Version, u16_at, u32_at};

/// The value is a name: a text.
const NAME: u8 = 232;
const DATE: u8 = 40;
const PERCENT: u8 = 33;

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Field {
    /// What kind of value it is, its unit with it.
    unit: u8,
    value: f64,
    /// The name whose text it is.
    name: Option<u32>,
    /// The name that says how to write the value.
    picture: Option<u32>,
    /// Or the number of a common way.
    way: Option<u16>,
}

pub(crate) fn read(ver: Version, b: &[u8]) -> Field {
    let (at, from) = match ver {
        Version::V5 => (3, None),
        Version::V6 => (7, Some(36)),
        Version::V11 => (7, Some(54)),
    };
    let mut f = Field {
        unit: b.get(at).copied().unwrap_or(0),
        ..Field::default()
    };
    if f.unit == NAME {
        f.name = match ver {
            Version::V5 => u16_at(b, at + 1).map(u32::from),
            _ => u32_at(b, at + 1),
        };
    } else {
        let v = b.get(at + 1..at + 9).and_then(|v| v.first_chunk());
        f.value = v.map_or(0.0, |v| f64::from_le_bytes(*v));
    }
    if let Some(from) = from {
        f.picture = u32_at(b, 18).filter(|p| (*p as i32) >= 0);
        f.way = (0..=16).find_map(|i| match formula(b, from, i)? {
            [0x62, low, high, 0x80, 0xC2, ..] => Some(u16::from_le_bytes([*low, *high])),
            _ => None,
        });
    }
    f
}

impl Field {
    pub fn text(&self, names: &HashMap<u32, String>) -> String {
        if self.unit == NAME {
            let own = self.name.and_then(|n| names.get(&n));
            return own.cloned().unwrap_or_default();
        }
        if !self.value.is_finite() {
            return String::new();
        }
        let picture = self.picture.and_then(|p| names.get(&p));
        let picture = picture.map(|p| p.trim()).filter(|p| !p.is_empty());
        let mut way = self.way;
        if let Some(p) = picture {
            // Some only name one of the common ways.
            let code = p.trim_matches(|c: char| !c.is_ascii_digit());
            if p.starts_with("esc(") || p.starts_with("{<") || p.starts_with('<') {
                way = code.parse().ok().or(way);
            } else if self.unit != DATE && p.contains(['0', '#']) {
                return self.pictured(p);
            }
        }
        match way {
            Some(w)
                if self.unit == DATE || matches!(w, 20..=36 | 44..=46 | 50..=81 | 200..=221) =>
            {
                date(self.value, w)
            }
            None if self.unit == DATE => date(self.value, 200),
            Some(w @ 0..=9) => {
                let places = match w / 2 {
                    0 => None,
                    n => Some(usize::from(n) - 1),
                };
                self.number(places, w % 2 == 1)
            }
            _ => self.number(None, true),
        }
    }

    /// The value in its own unit, and that unit's name.
    fn measured(&self) -> (f64, &'static str) {
        let v = self.value;
        match self.unit {
            PERCENT => (v * 100.0, "%"),
            50 => (v * 72.0, "pt."),
            63..=65 | 67 | 73 => (v, "in."),
            66 => (v / 12.0, "ft."),
            68 | 74 => (v / 63360.0, "mi."),
            69 => (v * 2.54, "cm."),
            70 => (v * 25.4, "mm."),
            71 => (v * 0.0254, "m."),
            72 => (v * 0.0254 / 1000.0, "km."),
            75 => (v / 36.0, "yd."),
            76 => (v * 0.0254 / 1852.0, "nm."),
            80..=82 => (v.to_degrees(), "deg."),
            83 => (v, "rad."),
            _ => (v, ""),
        }
    }

    fn number(&self, places: Option<usize>, unit: bool) -> String {
        let (v, name) = self.measured();
        let mut out = plain(v, places);
        if unit && !name.is_empty() {
            if name != "%" {
                out.push(' ');
            }
            out.push_str(name);
        }
        out
    }

    /// Written as a picture like `0.00 u` says.
    fn pictured(&self, p: &str) -> String {
        let (v, name) = self.measured();
        let mut out = String::new();
        let mut rest = p.chars().peekable();
        let mut done = false;
        while let Some(c) = rest.next() {
            match c {
                '0' | '#' | '.' if !done => {
                    let mut places = (c == '.').then_some(0);
                    while let Some(c) = rest.next_if(|c| matches!(c, '0' | '#' | '.' | ',')) {
                        match (c, &mut places) {
                            ('.', None) => places = Some(0),
                            ('0' | '#', Some(n)) => *n += 1,
                            _ => {}
                        }
                    }
                    out.push_str(&plain(v, Some(places.unwrap_or(0).min(12))));
                    done = true;
                }
                'u' | 'U' => out.push_str(name),
                '"' | '\'' => {
                    while let Some(q) = rest.next_if(|q| *q != c) {
                        out.push(q);
                    }
                    rest.next();
                }
                '\\' => out.extend(rest.next()),
                c => out.push(c),
            }
        }
        out.trim().to_string()
    }
}

/// A number with so many places, or as many as it needs, four at most.
fn plain(v: f64, places: Option<usize>) -> String {
    let s = match places {
        Some(n) => return format!("{v:.n$}"),
        None => format!("{v:.4}"),
    };
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0" } else { s }.to_string()
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// Days since the end of 1899, written in one of the common ways.
fn date(v: f64, way: u16) -> String {
    if !(-657_434.0..2_958_466.0).contains(&v) {
        return String::new();
    }
    let secs = (v * 86400.0).round() as i64;
    let (days, secs) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    // From days to a civil date, in years that start in March.
    let z = days - 25569 + 719_468;
    let era = z.div_euclid(146_097);
    let day = z.rem_euclid(146_097);
    let year = (day - day / 1460 + day / 36524 - day / 146_096) / 365;
    let of_year = day - (365 * year + year / 4 - year / 100);
    let m = (5 * of_year + 2) / 153;
    let d = of_year - (153 * m + 2) / 5 + 1;
    let m = if m < 10 { m + 3 } else { m - 9 };
    let y = year + era * 400 + i64::from(m <= 2);
    let (h, min, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    let yy = y.rem_euclid(100);
    let month = MONTHS[(m - 1) as usize];
    let short = &month[..3];
    let half = if h < 12 { "AM" } else { "PM" };
    let h12 = (h + 11) % 12 + 1;
    match way {
        22 => format!("{m}/{d}/{yy:02}"),
        23 => format!("{m:02}/{d:02}/{yy:02}"),
        24 => format!("{short} {d}, {y}"),
        25 => format!("{month} {d}, {y}"),
        26 => format!("{d}/{m}/{yy:02}"),
        27 => format!("{d:02}/{m:02}/{yy:02}"),
        28 => format!("{d} {short}, {y}"),
        29 => format!("{d} {month}, {y}"),
        30 | 214 => format!("{h12}:{min:02}:{s:02} {half}"),
        31 => format!("{h12}:{min:02}"),
        32 => format!("{h12:02}:{min:02}"),
        33 | 215 => format!("{h}:{min:02}"),
        34 => format!("{h:02}:{min:02}"),
        35 | 213 => format!("{h12}:{min:02} {half}"),
        36 => format!("{h12:02}:{min:02} {half}"),
        44 | 64 => format!("{y}/{m}/{d}"),
        45 | 65 => format!("{yy:02}/{m:02}/{d:02}"),
        205 => format!("{d}-{short}-{yy:02}"),
        207 => format!("{short} {d}, {yy:02}"),
        208 => format!("{d} {month} {y}"),
        209 => format!("{month} {yy:02}"),
        210 => format!("{short}-{yy:02}"),
        211 => format!("{m}/{d}/{yy:02} {h12}:{min:02} {half}"),
        212 => format!("{m}/{d}/{yy:02} {h12}:{min:02}:{s:02} {half}"),
        216 => format!("{h}:{min:02}:{s:02}"),
        // Those that follow the computer's settings, and calendars of eras.
        _ => format!("{y}-{m:02}-{d:02}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_as_told() {
        let names = HashMap::from([
            (1, "Ground floor".to_string()),
            (2, "0.00 u".to_string()),
            (3, "\"about\" # \\u".to_string()),
        ]);
        let field = |unit, value, picture, way| Field {
            unit,
            value,
            picture,
            way,
            name: (unit == NAME).then_some(1),
        };
        let all = [
            (field(NAME, 0.0, None, None), "Ground floor"),
            (field(70, 1.0, None, Some(1)), "25.4 mm."),
            (field(70, 1.0, None, Some(4)), "25.4"),
            (field(70, 1.0, Some(2), None), "25.40 mm."),
            (field(32, 7.6, Some(3), None), "about 8 u"),
            (field(PERCENT, 0.125, None, None), "12.5%"),
            (field(81, std::f64::consts::PI, None, Some(3)), "180 deg."),
            (field(DATE, 38061.5, None, None), "2004-03-15"),
            (field(DATE, 38061.5, None, Some(25)), "March 15, 2004"),
            (field(DATE, 38061.604, None, Some(211)), "3/15/04 2:29 PM"),
            (field(DATE, f64::MAX, None, None), ""),
        ];
        for (f, want) in all {
            assert_eq!(f.text(&names), want, "{f:?}");
        }
    }

    #[test]
    fn as_stored() {
        let mut b = vec![0; 7];
        b.push(DATE);
        b.extend(1.5f64.to_le_bytes());
        b.resize(18, 0);
        b.extend([0xFF; 4]);
        b.resize(54, 0);
        b.extend([12, 0, 0, 0, 2, 3, 0x62, 25, 0, 0x80, 0xC2, 0xFE]);
        let f = read(Version::V11, &b);
        assert_eq!((f.unit, f.value, f.way), (DATE, 1.5, Some(25)));
        assert_eq!((f.picture, f.name), (None, None));
        let f = read(Version::V5, &[0, 0, 0, NAME, 3, 0]);
        assert_eq!(f.name, Some(3));
        assert_eq!(read(Version::V6, &[]), Field::default());
    }
}
