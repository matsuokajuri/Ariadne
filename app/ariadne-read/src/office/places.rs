//! 数字格式里跟着地区走的东西：月份和星期怎么叫、年号、用哪种数字写。

use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

/// 某地的叫法。星期从星期日数起。
pub struct Names {
    pub months: [String; 12],
    pub short_months: [String; 12],
    pub days: [String; 7],
    pub short_days: [String; 7],
    pub half: [String; 2],
}

/// 地区编号去掉排序方式，只留语言和国家。
pub const JAPAN: u32 = 0x411;

/// `id` 地的叫法；0 是英语（格式里的 `mmm`、`dddd` 本来就写英语）。
pub fn names(id: u32) -> &'static Names {
    static KNOWN: OnceLock<RwLock<HashMap<u32, &'static Names>>> = OnceLock::new();
    let known = KNOWN.get_or_init(RwLock::default);
    if let Some(n) = known.read().ok().and_then(|k| k.get(&id).copied()) {
        return n;
    }
    // 地区就那么多，记住不放。
    let n: &'static Names = Box::leak(Box::new(ask(id)));
    if let Ok(mut k) = known.write() {
        return k.entry(id).or_insert(n);
    }
    n
}

fn english() -> Names {
    let months = [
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
    let days = [
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
    ];
    Names {
        months: months.map(str::to_owned),
        short_months: months.map(|m| m[..3].to_owned()),
        days: days.map(str::to_owned),
        short_days: days.map(|d| d[..3].to_owned()),
        half: ["AM".into(), "PM".into()],
    }
}

#[cfg(windows)]
fn get(id: u32, what: u32) -> String {
    let mut b = [0u16; 96];
    // SAFETY: 写进来的字数由切片的长度限定；不认识的编号返回 0。
    #[allow(unsafe_code)]
    let n = unsafe { windows::Win32::Globalization::GetLocaleInfoW(id, what, Some(&mut b)) };
    let n = usize::try_from(n).unwrap_or(0).saturating_sub(1);
    String::from_utf16_lossy(&b[..n.min(b.len())])
}

#[cfg(windows)]
fn ask(id: u32) -> Names {
    use windows::Win32::Globalization as g;
    let known = english();
    if id == 0 || get(id, g::LOCALE_SDAYNAME1).is_empty() {
        return known;
    }
    // 系统从星期一数起。
    let day = |first: u32, i: usize| get(id, first + (i as u32 + 6) % 7);
    let or = |s: String, d: &str| if s.is_empty() { d.to_owned() } else { s };
    Names {
        months: std::array::from_fn(|i| get(id, g::LOCALE_SMONTHNAME1 + i as u32)),
        short_months: std::array::from_fn(|i| get(id, g::LOCALE_SABBREVMONTHNAME1 + i as u32)),
        days: std::array::from_fn(|i| day(g::LOCALE_SDAYNAME1, i)),
        short_days: std::array::from_fn(|i| day(g::LOCALE_SABBREVDAYNAME1, i)),
        half: [
            or(get(id, g::LOCALE_S1159), &known.half[0]),
            or(get(id, g::LOCALE_S2359), &known.half[1]),
        ],
    }
}

#[cfg(not(windows))]
fn ask(_: u32) -> Names {
    english()
}

/// 这台电脑的长日期（或带秒的时间），写成格式的样子。
#[cfg(windows)]
pub fn system(time: bool) -> String {
    use windows::Win32::Globalization as g;
    let user = 0x400;
    let s = get(
        user,
        if time {
            g::LOCALE_STIMEFORMAT
        } else {
            g::LOCALE_SLONGDATE
        },
    );
    if s.is_empty() {
        return if time { "h:mm:ss" } else { "yyyy/m/d" }.into();
    }
    let mut out = String::new();
    for (i, part) in s.split('\'').enumerate() {
        if i % 2 == 1 {
            out.push_str(&format!("\"{part}\""));
        } else {
            let p = part.replace('M', "m").replace('H', "h");
            out.push_str(&p.replace("tt", "AM/PM").replace('t', "A/P"));
        }
    }
    out
}

#[cfg(not(windows))]
pub fn system(time: bool) -> String {
    if time {
        "h:mm:ss"
    } else {
        "yyyy\"年\"m\"月\"d\"日\""
    }
    .into()
}

/// 用户所在地的编号。
#[cfg(windows)]
pub fn here() -> u32 {
    // SAFETY: 不带参数，只读系统设置。
    #[allow(unsafe_code)]
    unsafe {
        windows::Win32::Globalization::GetUserDefaultLCID()
    }
}

#[cfg(not(windows))]
pub fn here() -> u32 {
    0x804
}

/// `zh-CN` 这样的名字对应的编号。
#[cfg(windows)]
pub fn id_of(name: &str) -> u32 {
    let w: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: `w` 以 0 结尾，调用期间一直有效。
    #[allow(unsafe_code)]
    unsafe {
        windows::Win32::Globalization::LocaleNameToLCID(windows::core::PCWSTR(w.as_ptr()), 0)
    }
}

#[cfg(not(windows))]
pub fn id_of(name: &str) -> u32 {
    match name {
        n if n.starts_with("ja") => JAPAN,
        "zh-TW" => 0x404,
        n if n.starts_with("zh") => 0x804,
        n if n.starts_with("ko") => 0x412,
        _ => 0,
    }
}

/// 年号：几个字的写法，和这一年是第几年。
pub fn era(y: i64, m: u32, d: u32) -> ([&'static str; 3], i64) {
    let (names, first) = match (y, m, d) {
        t if t >= (2019, 5, 1) => (["R", "令", "令和"], 2019),
        t if t >= (1989, 1, 8) => (["H", "平", "平成"], 1989),
        t if t >= (1926, 12, 25) => (["S", "昭", "昭和"], 1926),
        t if t >= (1912, 7, 30) => (["T", "大", "大正"], 1912),
        _ => (["M", "明", "明治"], 1868),
    };
    (names, y - first + 1)
}

/// 东亚的一种数字写法（`[DBNum1]` 这些）。
pub struct Digits {
    pub ten: [char; 10],
    /// 十、百、千。
    units: [char; 3],
    /// 万、亿、兆。
    big: [char; 3],
    /// 一十、一百的“一”写不写。
    one: bool,
    /// 中间空着的位写不写零。
    fill: bool,
    /// 日期里的两位数一位位写（只是换成全角的）。
    plain: bool,
}

fn ten(s: &str) -> [char; 10] {
    let mut c = s.chars();
    std::array::from_fn(|_| c.next().unwrap_or('0'))
}

fn three(s: &str) -> [char; 3] {
    let mut c = s.chars();
    std::array::from_fn(|_| c.next().unwrap_or(' '))
}

impl Digits {
    /// `kind` 是 `[DBNum…]` 的号码，`id` 是哪里的。没有这一种的返回空。
    pub fn new(kind: u8, id: u32) -> Option<Digits> {
        const WIDE: &str = "０１２３４５６７８９";
        // 0 日本，1 大陆，2 台港澳，3 韩国。
        let place = match id & 0x3FF {
            0x04 if matches!(id & 0xFFFF, 0x404 | 0xC04 | 0x1404) => 2,
            0x04 => 1,
            0x12 => 3,
            _ => 0,
        };
        let big = three(["万億兆", "万亿兆", "萬億兆", "万億兆"][place]);
        Some(match (kind, place) {
            (1, _) => Digits {
                ten: ten([
                    "〇一二三四五六七八九",
                    "○一二三四五六七八九",
                    "○一二三四五六七八九",
                    "０一二三四五六七八九",
                ][place]),
                units: three("十百千"),
                big,
                one: place != 0,
                fill: matches!(place, 1 | 2),
                plain: false,
            },
            (2, _) => Digits {
                ten: ten([
                    "〇壱弐参四伍六七八九",
                    "零壹贰叁肆伍陆柒捌玖",
                    "零壹貳參肆伍陸柒捌玖",
                    "零壹貳參四伍六七八九",
                ][place]),
                units: three(["拾百阡", "拾佰仟", "拾佰仟", "拾百阡"][place]),
                big: three(["萬億兆", "万亿兆", "萬億兆", "萬億兆"][place]),
                one: true,
                fill: matches!(place, 1 | 2),
                plain: false,
            },
            (3, _) => Digits {
                ten: ten(WIDE),
                units: three("十百千"),
                big,
                one: matches!(place, 1 | 2),
                fill: matches!(place, 1 | 2),
                plain: true,
            },
            (4, 3) => Digits {
                ten: ten("영일이삼사오육칠팔구"),
                units: three("십백천"),
                big: three("만억조"),
                one: false,
                fill: false,
                plain: false,
            },
            _ => return None,
        })
    }

    /// `[$-…]` 的最高一个字节指定的数字，低两位十六进制是编号。
    pub fn shaped(kind: u8) -> Option<Digits> {
        let zero = match kind {
            2 => '\u{660}',
            3 => '\u{6F0}',
            4 => '\u{966}',
            5 => '\u{9E6}',
            6 => '\u{A66}',
            7 => '\u{AE6}',
            8 => '\u{B66}',
            9 => '\u{BE6}',
            0xA => '\u{C66}',
            0xB => '\u{CE6}',
            0xC => '\u{D66}',
            0xD => '\u{E50}',
            0xE => '\u{ED0}',
            0xF => '\u{F20}',
            0x10 => '\u{1040}',
            0x12 => '\u{17E0}',
            0x13 => '\u{1810}',
            0x1B..=0x1D => return Digits::new(kind - 0x1A, JAPAN),
            0x1E..=0x20 => return Digits::new(kind - 0x1D, 0x804),
            0x21..=0x23 => return Digits::new(kind - 0x20, 0x404),
            0x24..=0x27 => return Digits::new(kind - 0x23, 0x412),
            _ => return None,
        };
        Some(Digits {
            ten: std::array::from_fn(|i| char::from_u32(zero as u32 + i as u32).unwrap_or(zero)),
            units: ['\0'; 3],
            big: ['\0'; 3],
            one: false,
            fill: false,
            plain: true,
        })
    }

    /// 一位位换过去。
    pub fn swap(&self, s: &str) -> String {
        s.chars()
            .map(|c| c.to_digit(10).map_or(c, |d| self.ten[d as usize]))
            .collect()
    }

    /// 带单位的：一万二千三百四十五。
    pub fn count(&self, n: u64) -> String {
        if n == 0 {
            return self.ten[0].to_string();
        }
        let mut out = String::new();
        let mut gap = false;
        for k in (0..5).rev() {
            let base = 10_000u64.pow(k);
            // 最高的一组可以超过四位。
            let part = if k == 4 { n / base } else { n / base % 10_000 };
            if part == 0 {
                gap |= !out.is_empty();
                continue;
            }
            let mut empty = gap || (!out.is_empty() && part < 1000);
            for (i, unit) in [(1000, 2), (100, 1), (10, 0), (1, 9)] {
                let d = (part / i % 10) as usize;
                if d == 0 {
                    empty |= !out.is_empty() && part % i != 0;
                    continue;
                }
                if empty && self.fill {
                    out.push(self.ten[0]);
                }
                empty = false;
                if d > 1 || self.one || unit == 9 {
                    out.push(self.ten[d]);
                }
                if let Some(u) = self.units.get(unit) {
                    out.push(*u);
                }
            }
            if let Some(b) = (k as usize).checked_sub(1).and_then(|k| self.big.get(k)) {
                out.push(*b);
            }
            gap = false;
        }
        out
    }

    /// 日期里的一段：`s` 是写好的数字。
    pub fn dated(&self, s: &str) -> String {
        let n: u32 = s.parse().unwrap_or(100);
        if self.plain || !(10..100).contains(&n) || s.len() != 2 {
            return self.swap(s);
        }
        let (t, u) = (n / 10, n % 10);
        let mut out = String::new();
        // “十”前面不写“一”，大写的例外。
        if t > 1 || self.units[0] == '拾' {
            out.push(self.ten[t as usize]);
        }
        out.push(self.units[0]);
        if u > 0 {
            out.push(self.ten[u as usize]);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counting() {
        let f = |k, id, n| Digits::new(k, id).unwrap().count(n);
        // 都是 Excel 写的。
        assert_eq!(f(1, 0x411, 45678), "四万五千六百七十八");
        assert_eq!(f(1, 0x411, 100_010), "十万十");
        assert_eq!(f(2, 0x411, 1234), "壱阡弐百参拾四");
        assert_eq!(f(3, 0x411, 105), "百５");
        assert_eq!(f(1, 0x804, 100_010), "一十万○一十");
        assert_eq!(f(1, 0x804, 1001), "一千○一");
        assert_eq!(
            f(2, 0x804, 1_234_567_890_123),
            "壹兆贰仟叁佰肆拾伍亿陆仟柒佰捌拾玖万零壹佰贰拾叁"
        );
        assert_eq!(f(2, 0x404, 105), "壹佰零伍");
        assert_eq!(f(1, 0x412, 105), "一百五");
        assert_eq!(f(1, 0x411, 0), "〇");
        let d = |k, id, s| Digits::new(k, id).unwrap().dated(s);
        assert_eq!(d(1, 0x804, "21"), "二十一");
        assert_eq!(d(1, 0x804, "10"), "十");
        assert_eq!(d(1, 0x804, "08"), "○八");
        assert_eq!(d(2, 0x804, "10"), "壹拾");
        assert_eq!(d(1, 0x411, "155"), "一五五");
        assert_eq!(d(3, 0x411, "21"), "２１");
        assert_eq!(Digits::shaped(0xD).unwrap().swap("21/1"), "๒๑/๑");
    }

    #[test]
    fn eras() {
        assert_eq!(era(2019, 4, 30).1, 31);
        assert_eq!(era(2019, 5, 1), (["R", "令", "令和"], 1));
        assert_eq!(era(1900, 1, 0).1, 33);
    }
}
