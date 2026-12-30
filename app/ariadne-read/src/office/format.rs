//! Excel 的数字格式：`#,##0.00`、`yyyy"年"m"月"`、`0.0%`……

use super::places::{self, Digits};

/// 格式化的结果；`color` 是格式里写的颜色（如 `[红色]`）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    pub text: String,
    pub color: Option<[u8; 3]>,
    /// 在第几个字节处用什么字撑满格子（会计格式的货币符号靠左就是这么来的）。
    pub gap: Option<(usize, char)>,
}

/// 撑满的位置，先用一个不会出现的字记着。
const GAP: char = '\u{1}';

impl Shown {
    fn new(text: String, color: Option<[u8; 3]>) -> Shown {
        let gap = text
            .find(GAP)
            .map(|i| (i, text[i + 1..].chars().next().unwrap_or(' ')));
        let text = match gap {
            Some((i, c)) => format!(
                "{}{}",
                &text[..i],
                &text[(i + 1 + c.len_utf8()).min(text.len())..]
            )
            .replace(GAP, ""),
            None => text,
        };
        Shown { text, color, gap }
    }
}

/// 系统设的是哪里：文件里只写编号的内置格式，各地的写法不一样，Excel 跟着系统走。
struct Place {
    /// 语言。
    tongue: Tongue,
    /// 货币符号；写在数字后面的、和数字隔着空格的。
    money: String,
    after: bool,
    apart: bool,
    /// 短日期。
    day: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tongue {
    China,
    Taiwan,
    Japan,
    Korea,
    America,
    Other,
}

impl Place {
    fn new(name: &str, money: &str, order: &str, day: &str) -> Place {
        let tongue = match name {
            n if n.starts_with("zh-TW") || n.starts_with("zh-Hant") => Tongue::Taiwan,
            n if n.starts_with("zh") => Tongue::China,
            n if n.starts_with("ja") => Tongue::Japan,
            n if n.starts_with("ko") => Tongue::Korea,
            "en-US" => Tongue::America,
            _ => Tongue::Other,
        };
        let day = match tongue {
            Tongue::Korea => "yyyy-mm-dd".into(),
            Tongue::America => "m/d/yyyy".into(),
            Tongue::Other if day.contains('y') => day.replace('M', "m"),
            _ => "yyyy/m/d".into(),
        };
        Place {
            tongue,
            money: money.into(),
            after: matches!(order, "1" | "3"),
            apart: matches!(order, "2" | "3"),
            day,
        }
    }

    /// 现在这台电脑。
    fn here() -> &'static Place {
        static HERE: std::sync::OnceLock<Place> = std::sync::OnceLock::new();
        HERE.get_or_init(Self::ask)
    }

    #[cfg(windows)]
    fn ask() -> Place {
        use windows::Win32::Globalization::{
            GetLocaleInfoEx, LOCALE_ICURRENCY, LOCALE_SCURRENCY, LOCALE_SNAME, LOCALE_SSHORTDATE,
        };
        let get = |what: u32| {
            let mut b = [0u16; 96];
            // SAFETY: 名字留空就是当前用户；写进来的字数由切片的长度限定。
            #[allow(unsafe_code)]
            let n = unsafe { GetLocaleInfoEx(windows::core::PCWSTR::null(), what, Some(&mut b)) };
            let n = usize::try_from(n).unwrap_or(0).saturating_sub(1);
            String::from_utf16_lossy(&b[..n.min(b.len())])
        };
        Place::new(
            &get(LOCALE_SNAME),
            &get(LOCALE_SCURRENCY),
            &get(LOCALE_ICURRENCY),
            &get(LOCALE_SSHORTDATE),
        )
    }

    #[cfg(not(windows))]
    fn ask() -> Place {
        Place::new("zh-CN", "¥", "0", "")
    }

    /// 编号 27–36、50–58：东亚各地自己的日期时间。
    fn local(&self, id: u32) -> &'static str {
        let id = match id {
            50 => 27,
            51 | 54 | 58 => 28,
            57 => 27,
            i => i,
        };
        match (self.tongue, id) {
            (Tongue::Taiwan, 27 | 36) => "[$-404]e/m/d",
            (Tongue::Taiwan, 28 | 29) => "[$-404]e\"年\"m\"月\"d\"日\"",
            (Tongue::Taiwan, 30) => "m/d/yy",
            (Tongue::Taiwan, 32) => "hh\"時\"mm\"分\"",
            (Tongue::Taiwan, 33) => "hh\"時\"mm\"分\"ss\"秒\"",
            (Tongue::Taiwan, 34 | 52 | 55) => "上午/下午hh\"時\"mm\"分\"",
            (Tongue::Taiwan, 35 | 53 | 56) => "上午/下午hh\"時\"mm\"分\"ss\"秒\"",
            (Tongue::Japan, 27 | 36) => "[$-411]ge.m.d",
            (Tongue::Japan, 28 | 29) => "[$-411]ggge\"年\"m\"月\"d\"日\"",
            (Tongue::Japan, 30) => "m/d/yy",
            (Tongue::Japan, 32) => "h\"時\"mm\"分\"",
            (Tongue::Japan, 33) => "h\"時\"mm\"分\"ss\"秒\"",
            (Tongue::Japan, 34 | 52 | 55) => "yyyy\"年\"m\"月\"",
            (Tongue::Japan, 35 | 53 | 56) => "m\"月\"d\"日\"",
            (Tongue::Korea, 27 | 36) => "yyyy\"年\" mm\"月\" dd\"日\"",
            (Tongue::Korea, 28 | 29) => "mm-dd",
            (Tongue::Korea, 30) => "mm-dd-yy",
            (Tongue::Korea, 31) => "yyyy\"년\" mm\"월\" dd\"일\"",
            (Tongue::Korea, 32) => "h\"시\" mm\"분\"",
            (Tongue::Korea, 33) => "h\"시\" mm\"분\" ss\"초\"",
            (Tongue::Korea, _) => "yyyy-mm-dd",
            (_, 27 | 36 | 52) => "yyyy\"年\"m\"月\"",
            (_, 28 | 29 | 53) => "m\"月\"d\"日\"",
            (_, 30) => "m-d-yy",
            (_, 32) => "h\"时\"mm\"分\"",
            (_, 33) => "h\"时\"mm\"分\"ss\"秒\"",
            (_, 34 | 55) => "上午/下午h\"时\"mm\"分\"",
            (_, 35 | 56) => "上午/下午h\"时\"mm\"分\"ss\"秒\"",
            _ => "yyyy\"年\"m\"月\"d\"日\"",
        }
    }

    /// 内置格式的编号对应的写法。
    fn builtin(&self, id: u32) -> String {
        let en = self.tongue == Tongue::America;
        let m = if self.money.is_empty() {
            String::new()
        } else if self.money.chars().all(|c| !c.is_alphanumeric()) {
            self.money.clone()
        } else {
            format!("\"{}\"", self.money)
        };
        let gap = if self.apart { " " } else { "" };
        // 正数、负数两段；`red` 是负数写成红字。
        let two = |digits: &str, money: bool, red: bool| {
            let n = match (money, self.after) {
                (false, _) => digits.to_owned(),
                (true, false) => format!("{m}{gap}{digits}"),
                (true, true) => format!("{digits}{gap}{m}"),
            };
            let red = if red { "[Red]" } else { "" };
            if en {
                return format!("{n}_);{red}({n})");
            }
            // 负号紧挨着数字。
            match (money, self.after) {
                (true, false) => format!("{n};{red}{m}{gap}-{digits}"),
                _ => format!("{n};{red}-{n}"),
            }
        };
        let account = |digits: &str, dash: &str, money: bool| {
            let m = if money { m.as_str() } else { "" };
            if en {
                return format!("_({m}* {digits}_);_({m}* ({digits});_({m}* {dash}_);_(@_)");
            }
            if self.after && money {
                return format!(
                    "_ * {digits}{gap}{m}_ ;_ * -{digits}{gap}{m}_ ;_ * {dash}{gap}{m}_ ;_ @_ "
                );
            }
            format!("_ {m}* {digits}_ ;_ {m}* -{digits}_ ;_ {m}* {dash}_ ;_ @_ ")
        };
        match id {
            1 => "0",
            2 => "0.00",
            3 => "#,##0",
            4 => "#,##0.00",
            5 | 6 => return two("#,##0", true, id == 6),
            7 | 8 => return two("#,##0.00", true, id == 8),
            37 | 38 => return two("#,##0", false, id == 38),
            39 | 40 => return two("#,##0.00", false, id == 40),
            41 | 42 => return account("#,##0", "\"-\"", id == 42),
            43 | 44 => return account("#,##0.00", "\"-\"??", id == 44),
            9 => "0%",
            10 => "0.00%",
            11 => "0.00E+00",
            12 => "# ?/?",
            13 => "# ??/??",
            14 => return self.day.clone(),
            15 => "d-mmm-yy",
            16 => "d-mmm",
            17 => "mmm-yy",
            18 => "h:mm AM/PM",
            19 => "h:mm:ss AM/PM",
            20 => "h:mm",
            21 => "h:mm:ss",
            22 => return format!("{} h:mm", self.day),
            27..=36 | 50..=58 => self.local(id),
            45 => "mm:ss",
            46 => "[h]:mm:ss",
            47 => "mm:ss.0",
            48 => "##0.0E+0",
            49 => "@",
            _ => "General",
        }
        .into()
    }
}

/// 内置格式的编号，按这台电脑设的地区写。
pub fn builtin(id: u32) -> String {
    Place::here().builtin(id)
}

#[derive(Clone, Debug, PartialEq)]
enum Bit {
    /// 数字的占位：`0`、`#`、`?`。
    Digit(char),
    Point,
    Comma,
    Percent,
    /// 科学计数，`+` 是正数也写符号；`e` 大写还是小写。
    Exp(bool, char),
    Slash,
    Text(String),
    /// 单元格的文字。
    At,
    General,
    Date(String),
    /// 上午下午；空着的按所在地的叫法。
    AmPm(&'static str, &'static str),
    /// `[h]` 这样累计的时间。
    Total(char, usize),
    /// 秒后面的小数位。
    Fraction(usize),
}

#[derive(Clone, Debug, Default)]
struct Section {
    bits: Vec<Bit>,
    color: Option<[u8; 3]>,
    when: Option<(String, f64)>,
    chinese: u8,
    /// 哪里的（`[$-804]`），和指定的历法、数字写法；0 是没说。
    place: u32,
    calendar: u8,
    shape: u8,
    /// 年号的第一年写成“元年”。
    gannen: bool,
}

impl Section {
    /// 只有日期、时间才按历法和地区来。
    fn dated(&self) -> bool {
        self.bits
            .iter()
            .any(|b| matches!(b, Bit::Date(_) | Bit::Total(..) | Bit::AmPm(..)))
    }

    /// 数字换成哪种写法。
    fn digits(&self) -> Option<Digits> {
        if self.chinese > 0 {
            let id = if self.place == 0 {
                places::here()
            } else {
                self.place
            };
            return Digits::new(self.chinese, id);
        }
        Digits::shaped(self.shape)
    }
}

/// `[$¥-804]` 里横线后面的：历法、数字写法和地区，或者“跟着系统”。
fn placed(s: &mut Section, code: &str) {
    if code.eq_ignore_ascii_case("x-sysdate") || code.eq_ignore_ascii_case("F800") {
        s.place = u32::MAX;
    } else if code.eq_ignore_ascii_case("x-systime") || code.eq_ignore_ascii_case("F400") {
        s.place = u32::MAX - 1;
    } else if let Ok(n) = u32::from_str_radix(code, 16) {
        s.shape = (n >> 24) as u8;
        s.calendar = (n >> 16) as u8;
        s.place = n & 0xFFFF;
    } else {
        // `ja-JP-x-gannen` 这样的名字，后面的是附加的说明。
        let name = code.split(',').next().unwrap_or("");
        let (name, more) = name.split_once("-x-").unwrap_or((name, ""));
        s.place = places::id_of(name);
        s.gannen = more.eq_ignore_ascii_case("gannen");
    }
}

fn color(name: &str) -> Option<[u8; 3]> {
    Some(match name.to_lowercase().as_str() {
        "red" | "红色" | "赤" => [255, 0, 0],
        "blue" | "蓝色" | "青" => [0, 0, 255],
        "green" | "绿色" | "緑" => [0, 255, 0],
        "yellow" | "黄色" | "黄" => [255, 255, 0],
        "magenta" | "洋红色" | "紫" => [255, 0, 255],
        "cyan" | "蓝绿色" | "水" => [0, 255, 255],
        "white" | "白色" | "白" => [255, 255, 255],
        "black" | "黑色" | "黒" => [0, 0, 0],
        // `[Color 5]`：老式调色板里的第几种。
        n => {
            let n = ["color", "颜色", "色"]
                .iter()
                .find_map(|p| n.strip_prefix(p))?;
            let i = n.trim().parse::<usize>().ok()?.checked_sub(1)?;
            let [_, r, g, b] = super::xlsx::PALETTE.get(i)?.to_be_bytes();
            [r, g, b]
        }
    })
}

fn sections(code: &str) -> Vec<Section> {
    let c: Vec<char> = code.chars().collect();
    let mut out = vec![Section::default()];
    let mut i = 0;
    let text = |s: &mut Section, t: &str| match s.bits.last_mut() {
        Some(Bit::Text(x)) => x.push_str(t),
        _ => s.bits.push(Bit::Text(t.to_owned())),
    };
    while i < c.len() {
        let rest: String = c[i..c.len().min(i + 8)].iter().collect();
        let low = rest.to_lowercase();
        let s = out.last_mut().expect("至少有一段");
        match c[i] {
            ';' => out.push(Section::default()),
            '"' => {
                let end = c[i + 1..]
                    .iter()
                    .position(|&x| x == '"')
                    .map_or(c.len(), |p| i + 1 + p);
                let t: String = c[i + 1..end].iter().collect();
                text(s, &t);
                i = end;
            }
            '\\' | '!' if i + 1 < c.len() => {
                i += 1;
                text(s, &c[i].to_string());
            }
            // 留出一个字的宽度。
            '_' => {
                i += 1;
                text(s, " ");
            }
            '*' if i + 1 < c.len() => {
                i += 1;
                text(s, &format!("{GAP}{}", c[i]));
            }
            '[' => {
                let end = c[i..]
                    .iter()
                    .position(|&x| x == ']')
                    .map_or(c.len(), |p| i + p);
                let t: String = c[(i + 1).min(end)..end].iter().collect();
                let l = t.to_lowercase();
                if let Some(rgb) = color(&t) {
                    s.color = Some(rgb);
                } else if let Some(m) = t.strip_prefix('$') {
                    let (sign, place) = m.split_once('-').unwrap_or((m, ""));
                    text(s, sign);
                    // 带“元年”的格式，Excel 给老版本留的写法就是空空的 `[$]`。
                    s.gannen = m.is_empty();
                    if !place.is_empty() {
                        placed(s, place);
                    }
                } else if let Some(n) = l.strip_prefix("dbnum") {
                    s.chinese = n.parse().unwrap_or(0);
                } else if l.starts_with(['<', '>', '=']) {
                    let n = l.trim_start_matches(['<', '>', '=']);
                    let op = l[..l.len() - n.len()].to_owned();
                    s.when = n.trim().parse().ok().map(|v| (op, v));
                } else if !l.is_empty()
                    && matches!(l.as_bytes()[0], b'h' | b'm' | b's')
                    && l.bytes().all(|b| b == l.as_bytes()[0])
                {
                    s.bits
                        .push(Bit::Total(char::from(l.as_bytes()[0]), l.len()));
                }
                i = end;
            }
            '0' | '#' | '?' => {
                let after_seconds = matches!(&s.bits[..], [.., Bit::Date(d), Bit::Point] if d.starts_with('s'))
                    || matches!(&s.bits[..], [.., Bit::Total('s', _), Bit::Point]);
                if c[i] == '0' && after_seconds {
                    s.bits.pop();
                    s.bits.push(Bit::Fraction(1));
                } else if let (Some(Bit::Fraction(n)), '0') = (s.bits.last_mut(), c[i]) {
                    *n += 1;
                } else {
                    s.bits.push(Bit::Digit(c[i]));
                }
            }
            '.' => s.bits.push(Bit::Point),
            ',' => s.bits.push(Bit::Comma),
            '%' => s.bits.push(Bit::Percent),
            '/' if s.bits.iter().any(|b| matches!(b, Bit::Digit(_))) => s.bits.push(Bit::Slash),
            '@' => s.bits.push(Bit::At),
            'E' | 'e' if matches!(c.get(i + 1), Some('+' | '-')) => {
                s.bits.push(Bit::Exp(c[i + 1] == '+', c[i]));
                i += 1;
            }
            _ if low.starts_with("general") => {
                s.bits.push(Bit::General);
                i += 6;
            }
            _ if low.starts_with("g/標準") => {
                s.bits.push(Bit::General);
                i += 3;
            }
            _ if low.starts_with("g/通用格式") => {
                s.bits.push(Bit::General);
                i += 5;
            }
            _ if low.starts_with("am/pm") => {
                s.bits.push(Bit::AmPm("", ""));
                i += 4;
            }
            _ if low.starts_with("a/p") => {
                s.bits.push(Bit::AmPm("A", "P"));
                i += 2;
            }
            _ if low.starts_with("上午/下午") => {
                s.bits.push(Bit::AmPm("上午", "下午"));
                i += 4;
            }
            k @ ('y' | 'Y' | 'm' | 'M' | 'd' | 'D' | 'h' | 'H' | 's' | 'S' | 'a' | 'A' | 'e'
            | 'g' | 'b') => {
                let k = k.to_ascii_lowercase();
                let n = c[i..]
                    .iter()
                    .take_while(|x| x.to_ascii_lowercase() == k)
                    .count();
                s.bits.push(Bit::Date(std::iter::repeat_n(k, n).collect()));
                i += n - 1;
            }
            x => text(s, &x.to_string()),
        }
        i += 1;
    }
    out
}

/// 1970-01-01 起第 `z` 天是哪年哪月哪日。
pub fn civil(z: i64) -> (i64, u32, u32) {
    // 坏了的文件里会有几千亿年以后的日子。
    let z = z.clamp(-1_000_000_000, 1_000_000_000) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (
        yoe + era * 400 + i64::from(m <= 2),
        m as u32,
        (doy - (153 * mp + 2) / 5 + 1) as u32,
    )
}

/// 反过来：某年某月某日是 1970-01-01 起第几天。
pub fn days(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = i64::from(if m > 2 { m - 3 } else { m + 9 });
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

pub fn is_date(code: &str) -> bool {
    sections(code)[0].dated()
}

fn date(v: f64, s: &Section, old_mac: bool) -> Option<String> {
    // 单独一个累计的时间就是个普通的数，可以是负的。
    if let [Bit::Total(k, n)] = s.bits[..] {
        let one = match k {
            'h' => 24.0,
            'm' => 1440.0,
            _ => 86400.0,
        };
        let t = (v.abs() * one + 1e-6).floor();
        let sign = if v < 0.0 && t > 0.0 { "-" } else { "" };
        return Some(format!("{sign}{t:0n$}"));
    }
    if !(0.0..2_958_466.0).contains(&v) {
        return None;
    }
    let places = s
        .bits
        .iter()
        .find_map(|b| {
            if let Bit::Fraction(n) = b {
                Some(*n)
            } else {
                None
            }
        })
        .unwrap_or(0);
    // 四舍五入到要显示的那一位，免得 59.9999 秒。
    let unit = 10f64.powi(places as i32);
    let ticks = (v * 86400.0 * unit).round() / unit;
    let day = (ticks / 86400.0).floor();
    let secs = ticks - day * 86400.0;
    let mut serial = day as i64 + if old_mac { 1462 } else { 0 };
    let week = (serial + 6).rem_euclid(7) as usize;
    // Excel 以为 1900 年有 2 月 29 日，第 0 天是 1 月 0 日。
    let (y, m, d) = if serial == 60 {
        (1900, 2, 29)
    } else if serial == 0 {
        (1900, 1, 0)
    } else {
        if serial < 60 {
            serial += 1;
        }
        civil(serial - 25569)
    };
    let (h, mi, sec) = (
        (secs / 3600.0) as u32,
        (secs / 60.0) as u32 % 60,
        (secs % 60.0).floor() as u32,
    );
    let half = s.bits.iter().any(|b| matches!(b, Bit::AmPm(..)));
    let digits = s.digits();
    let write = |t: String| match &digits {
        Some(k) => k.dated(&t),
        None => t,
    };
    let names = places::names(s.place);
    // `aaa` 是东亚的写法，没说哪里就按这台电脑的。
    let asian = if s.place == 0 {
        places::here()
    } else {
        s.place
    };
    // 日本用年号记年。
    let japan = s.calendar == 3 || (s.calendar == 0 && asian & 0x3FF == 0x11);
    let (era, nth) = places::era(y, m, d);
    let shown = y + match s.calendar {
        4 => -1911,
        5 => 2333,
        7 => 543,
        _ => 0,
    };
    let roc = asian == 0x404 && places::here() == 0x404;
    let mut out = String::new();
    for (i, b) in s.bits.iter().enumerate() {
        match b {
            Bit::Date(p) => {
                let n = p.len();
                match p.as_bytes()[0] {
                    b'y' if n <= 2 => out.push_str(&write(format!("{:02}", shown % 100))),
                    b'y' => out.push_str(&write(shown.to_string())),
                    b'b' if n <= 2 => {
                        out.push_str(&write(format!("{:02}", (y + 543) % 100)));
                    }
                    b'b' => out.push_str(&write((y + 543).to_string())),
                    b'g' if japan => out.push_str(era[n.min(3) - 1]),
                    b'g' if roc || s.calendar == 4 => {
                        out.push_str(if n == 1 { "" } else { "民國" });
                    }
                    b'e' if japan && nth == 1 && s.gannen => out.push('元'),
                    b'e' if japan => out.push_str(&write(format!("{nth:0n$}"))),
                    b'e' if roc => out.push_str(&write((y - 1911).to_string())),
                    b'e' => out.push_str(&write(shown.to_string())),
                    b'm' => {
                        // 挨着时或秒的 m 是分钟。
                        let near = |mut it: Box<dyn Iterator<Item = &Bit> + '_>, k: char| {
                            it.find_map(|b| match b {
                                Bit::Date(x) => Some(x.starts_with(k)),
                                Bit::Total(x, _) => Some(*x == k),
                                _ => None,
                            })
                            .unwrap_or(false)
                        };
                        let minute = near(Box::new(s.bits[..i].iter().rev()), 'h')
                            || near(Box::new(s.bits[i + 1..].iter()), 's');
                        let v = if minute { mi } else { m };
                        let i = m as usize - 1;
                        match n {
                            1 | 2 => out.push_str(&write(format!("{v:0n$}"))),
                            3 => out.push_str(&names.short_months[i]),
                            4 | 6.. => out.push_str(&names.months[i]),
                            _ => out.extend(names.months[i].chars().next()),
                        }
                    }
                    b'd' => match n {
                        1 | 2 => out.push_str(&write(format!("{d:0n$}"))),
                        3 => out.push_str(&names.short_days[week]),
                        _ => out.push_str(&names.days[week]),
                    },
                    b'a' => {
                        let names = places::names(asian);
                        // 简体中文的 `aaa` 只有“二”，`aaaa` 才是“星期二”。
                        let short = &names.short_days[week];
                        out.push_str(if n >= 4 {
                            &names.days[week]
                        } else {
                            short.strip_prefix('周').unwrap_or(short)
                        });
                    }
                    b'h' => {
                        let h = if half { (h + 11) % 12 + 1 } else { h };
                        out.push_str(&write(format!("{h:0n$}", n = n.min(2))));
                    }
                    b's' => out.push_str(&write(format!("{sec:0n$}", n = n.min(2)))),
                    _ => {}
                }
            }
            Bit::Total(k, n) => {
                let v = match k {
                    'h' => ticks / 3600.0,
                    'm' => ticks / 60.0,
                    _ => ticks,
                };
                out.push_str(&format!("{:0n$}", v.floor() as i64, n = *n));
            }
            Bit::Fraction(n) => {
                let f = format!("{:.*}", *n, secs.fract());
                out.push_str(f.trim_start_matches(['0', '1']));
            }
            Bit::AmPm("", _) => out.push_str(&names.half[usize::from(h >= 12)]),
            Bit::AmPm(a, p) => out.push_str(if h < 12 { a } else { p }),
            Bit::Text(t) => out.push_str(t),
            Bit::Point => out.push('.'),
            Bit::Comma => out.push(','),
            Bit::Slash => out.push('/'),
            Bit::Digit(c) => out.push(*c),
            _ => {}
        }
    }
    Some(out)
}

/// “常规”：最多十一位左右，去掉尾零。
pub fn general(v: f64) -> String {
    if v == 0.0 {
        return "0".into();
    }
    let a = v.abs();
    // 很小的数，写得下的才照小数写：0.00001，1.23457E-05。
    if (1e-9..1e-4).contains(&a) {
        let s = format!("{a:.12}");
        let s = s.trim_end_matches('0');
        if s.len() <= 11 {
            return format!("{}{s}", if v < 0.0 { "-" } else { "" });
        }
    }
    if !(1e-4..1e11).contains(&a) {
        let s = format!("{v:.5E}");
        let (m, e) = s.split_once('E').unwrap_or((&s, "0"));
        let m = if m.contains('.') {
            m.trim_end_matches('0').trim_end_matches('.')
        } else {
            m
        };
        let e: i32 = e.parse().unwrap_or(0);
        return format!("{m}E{}{:02}", if e < 0 { '-' } else { '+' }, e.abs());
    }
    let whole = a.log10().floor().max(0.0) as usize + 1;
    let s = format!("{v:.*}", 10usize.saturating_sub(whole));
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        s
    }
}

/// 去掉第 15 位有效数字后面的零头。
fn fifteen(v: f64) -> f64 {
    format!("{v:.14E}").parse().unwrap_or(v)
}

/// “常规”格式的数完整写出来：内容栏里、复制出去的。
pub fn full(v: f64) -> String {
    let v = fifteen(v);
    let a = v.abs();
    if v == 0.0 || !a.is_finite() {
        return general(v);
    }
    let s = if (1e-9..1e21).contains(&a) {
        let places = (14.0 - a.log10().floor()).clamp(0.0, 30.0) as usize;
        format!("{v:.places$}")
    } else {
        format!("{v:.14E}")
    };
    let (m, e) = s.split_once('E').unwrap_or((&s, ""));
    let m = if m.contains('.') {
        m.trim_end_matches('0').trim_end_matches('.')
    } else {
        m
    };
    match e.parse::<i32>() {
        Ok(e) => format!("{m}E{}{:02}", if e < 0 { '-' } else { '+' }, e.abs()),
        Err(_) => m.to_owned(),
    }
}

fn grouped(s: &str) -> String {
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn number(v: f64, s: &Section) -> String {
    let b = &s.bits;
    if let Some(slash) = b.iter().position(|x| *x == Bit::Slash) {
        return fraction(v, b, slash);
    }
    let digits: Vec<usize> = (0..b.len())
        .filter(|&i| matches!(b[i], Bit::Digit(_)))
        .collect();
    let exp = b.iter().position(|x| matches!(x, Bit::Exp(..)));
    let point = b.iter().position(|x| *x == Bit::Point);
    let in_whole = |i: usize| point.is_none_or(|p| i < p) && exp.is_none_or(|e| i < e);
    let in_part = |i: usize| point.is_some_and(|p| i > p) && exp.is_none_or(|e| i < e);
    // 末尾的逗号是除以一千；中间的是千分位。
    let end = digits
        .iter()
        .copied()
        .rfind(|&i| exp.is_none_or(|e| i < e))
        .unwrap_or(0);
    let mut a = v.abs();
    for (i, x) in b.iter().enumerate() {
        match x {
            Bit::Percent => a *= 100.0,
            Bit::Comma
                if i > end
                    && !digits.is_empty()
                    && b[end + 1..i].iter().all(|x| *x == Bit::Comma) =>
            {
                a /= 1000.0
            }
            _ => {}
        }
    }
    let comma = digits
        .first()
        .is_some_and(|&f| (f..end).any(|i| b[i] == Bit::Comma && in_whole(i)));
    let places = digits.iter().filter(|&&i| in_part(i)).count();
    let wholes: Vec<usize> = digits.iter().copied().filter(|&i| in_whole(i)).collect();
    let mut power = 0i32;
    if exp.is_some() && a > 0.0 {
        let step = wholes.len().max(1) as i32;
        power = a.log10().floor() as i32;
        if step > 1 {
            power = power.div_euclid(step) * step;
        }
        a /= 10f64.powi(power);
        // 9.99 进位成 10.0。
        if (a * 10f64.powi(places as i32)).round() >= 10f64.powi(places as i32 + step) {
            a /= 10f64.powi(step);
            power += step;
        }
    }
    let shown = rounded(a, places);
    let (w, f) = shown.split_once('.').unwrap_or((&shown, ""));
    let w = if w == "0" && !wholes.iter().any(|&i| b[i] == Bit::Digit('0')) {
        ""
    } else {
        w
    };
    // 整数部分从右往左填进占位里，多出来的都放在第一个占位前。
    let mut slots: Vec<String> = vec![String::new(); b.len()];
    let wc: Vec<char> = w.chars().collect();
    let mut least = wholes
        .iter()
        .position(|&i| b[i] == Bit::Digit('0'))
        .map_or(0, |p| wholes.len() - p);
    // `##0.0E+0` 写零时每一位都占着。
    if exp.is_some() && a == 0.0 {
        least = if least > 0 { wholes.len() } else { 1 };
    }
    let total = wc.len().max(least);
    let padded: String = std::iter::repeat_n('0', total - wc.len())
        .chain(wc)
        .collect();
    let mixed = wholes
        .windows(2)
        .any(|p| b[p[0] + 1..p[1]].iter().any(|x| matches!(x, Bit::Text(_))));
    if comma || !mixed {
        if let Some(&first) = wholes.first() {
            slots[first] = if comma { grouped(&padded) } else { padded };
        } else if let Some(p) = point {
            // `.00` 这样前面没留位置的，照样写。
            slots[p] = padded;
        }
    } else {
        let pc: Vec<char> = padded.chars().collect();
        for (k, &i) in wholes.iter().rev().enumerate() {
            let at = pc.len().checked_sub(k + 1);
            slots[i] = match at {
                Some(at) if k + 1 == wholes.len() => pc[..=at].iter().collect(),
                Some(at) => pc[at].to_string(),
                None => String::new(),
            };
        }
    }
    let fc: Vec<char> = f.chars().collect();
    let parts: Vec<usize> = digits.iter().copied().filter(|&i| in_part(i)).collect();
    for (k, &i) in parts.iter().enumerate() {
        let rest_zero = fc[k..].iter().all(|&c| c == '0');
        let must = parts[k..].iter().any(|&j| b[j] == Bit::Digit('0'));
        slots[i] = if rest_zero && !must {
            if b[i] == Bit::Digit('?') {
                " ".into()
            } else {
                String::new()
            }
        } else {
            fc.get(k).map(char::to_string).unwrap_or_default()
        };
    }
    if let Some(e) = exp {
        let n = digits.iter().filter(|&&i| i > e).count();
        if let Some(&i) = digits.iter().find(|&&i| i > e) {
            slots[i] = format!("{:0n$}", power.abs());
        }
    }
    let mut out = String::new();
    for (i, x) in b.iter().enumerate() {
        match x {
            Bit::Digit(_) => out.push_str(&slots[i]),
            Bit::Point => {
                out.push_str(&slots[i]);
                out.push('.');
            }
            Bit::Percent => out.push('%'),
            Bit::Exp(plus, e) => {
                out.push(*e);
                if power < 0 {
                    out.push('-');
                } else if *plus {
                    out.push('+');
                }
            }
            Bit::Text(t) => out.push_str(t),
            Bit::General => out.push_str(&general(v.abs())),
            Bit::Comma if digits.is_empty() => out.push(','),
            _ => {}
        }
    }
    out
}

/// 四舍五入到几位小数。标准库逢 0.5 取偶数，而且 1.005 存下来比 1.005 小一点点；
/// 按写出来的数进位。
fn rounded(a: f64, places: usize) -> String {
    // 最多十五位有效数字，再往后都写零。
    let keep = if a > 0.0 {
        14 - a.log10().floor() as i64
    } else {
        15
    };
    if (places as i64) > keep || keep < 0 {
        let n = keep.max(0) as usize;
        let s = format!("{:.n$}", fifteen(a));
        let point = if n == 0 && places > 0 { "." } else { "" };
        return format!("{s}{point}{}", "0".repeat(places.saturating_sub(n)));
    }
    let k = 10f64.powi(places.min(15) as i32);
    let x = a * k;
    if x < 1e14 && (x.fract() - 0.5).abs() < x.max(1.0) * 1e-14 {
        return format!("{:.places$}", (x.floor() + 1.0) / k);
    }
    format!("{a:.places$}")
}

/// 分数：`# ?/?`。前后、中间夹着的文字照写。
fn fraction(v: f64, b: &[Bit], slash: usize) -> String {
    let (mut den, mut tail) = (String::new(), String::new());
    for x in &b[slash + 1..] {
        match x {
            Bit::Digit(c) if tail.is_empty() => den.push(*c),
            Bit::Text(t) if tail.is_empty() => {
                let t = if den.is_empty() { t.trim_start() } else { t };
                let n = t.bytes().take_while(u8::is_ascii_digit).count();
                den.push_str(&t[..n]);
                tail.push_str(&t[n..]);
            }
            Bit::Text(t) => tail.push_str(t),
            _ => {}
        }
    }
    let fixed: Option<f64> = den.parse().ok().filter(|d| *d > 0.0);
    let most = 10f64.powi(den.chars().count().clamp(1, 4) as i32) - 1.0;
    // 紧挨着斜线的占位是分子，再前面的是整数。
    let digit = |x: &Bit| matches!(x, Bit::Digit(_));
    let over = b[..slash]
        .iter()
        .rposition(|x| !digit(x))
        .map_or(0, |i| i + 1);
    let has_whole = b[..over].iter().any(digit);
    let words = |b: &[Bit]| -> String {
        let text = |x: &Bit| match x {
            Bit::Text(t) => t.clone(),
            _ => String::new(),
        };
        b.iter().map(text).collect()
    };
    let from = b.iter().position(digit).unwrap_or(0).min(over);
    let last = b[..over].iter().rposition(digit).map_or(over, |i| i + 1);
    let (head, mid) = (words(&b[..from]), words(&b[last..over]));
    let a = v.abs();
    let (whole, rest) = if has_whole {
        (a.floor(), a.fract())
    } else {
        (0.0, a)
    };
    let (n, d) = match fixed {
        Some(d) => ((rest * d).round(), d),
        // 连分数一步步逼近，到分母写不下为止。
        None => {
            let (mut last, mut now) = ((1.0, 0.0), (rest.floor(), 1.0));
            let mut left = rest.fract();
            while left > 1e-9 && (rest - now.0 / now.1).abs() > 1e-10 {
                let k = (1.0 / left).floor();
                left = 1.0 / left - k;
                let next = (k * now.0 + last.0, k * now.1 + last.1);
                if next.1 > most {
                    break;
                }
                (last, now) = (now, next);
            }
            now
        }
    };
    let whole = if n == d && has_whole {
        whole + 1.0
    } else {
        whole
    };
    // 占位写的是 0，整的也写成几又零分之一。
    let must = !has_whole || (fixed.is_none() && b[slash + 1..].contains(&Bit::Digit('0')));
    let zero = b[..slash].iter().find(|x| matches!(x, Bit::Digit(_))) == Some(&Bit::Digit('0'));
    let (n, d) = if n == d && has_whole {
        (0.0, 1.0)
    } else {
        (n, d)
    };
    if n == 0.0 && !must {
        return format!("{head}{whole}{tail}");
    }
    if whole > 0.0 || (has_whole && zero) {
        format!("{head}{whole}{mid}{n}/{d}{tail}")
    } else {
        format!("{head}{n}/{d}{tail}")
    }
}

fn meets((op, n): &(String, f64), v: f64) -> bool {
    match op.as_str() {
        "<" => v < *n,
        "<=" => v <= *n,
        ">" => v > *n,
        ">=" => v >= *n,
        "=" => (v - n).abs() < 1e-12,
        _ => (v - n).abs() >= 1e-12,
    }
}

/// 数字 `v` 按格式 `code` 写出来；`old_mac` 是从 1904 年数起的日期。
pub fn show(v: f64, code: &str, old_mac: bool) -> Shown {
    if code.is_empty() || code.eq_ignore_ascii_case("general") {
        return Shown::new(general(v), None);
    }
    let mut all = sections(code);
    // 末尾写着 `@` 的那段是给文字的，数字轮不到。
    if all.len() > 1 && all.last().is_some_and(|s| s.bits.contains(&Bit::At)) {
        all.pop();
    }
    let n = all.len();
    let custom = all.iter().any(|s| s.when.is_some());
    let mut minus = v < 0.0;
    let s = if custom {
        let i = all
            .iter()
            .take(3)
            .position(|s| s.when.as_ref().is_none_or(|w| meets(w, v)))
            .unwrap_or(n - 1);
        // 这一段只轮得到负数的，不写负号。
        let only = match &all[i].when {
            Some((op, w)) => match op.as_str() {
                "<" => *w <= 0.0,
                "<=" | "=" => *w < 0.0,
                _ => false,
            },
            None => all[..i]
                .iter()
                .filter_map(|s| s.when.as_ref())
                .any(|(op, w)| {
                    matches!(op.as_str(), ">=" if *w <= 0.0)
                        || matches!(op.as_str(), ">" if *w < 0.0)
                }),
        };
        minus &= !only;
        &all[i]
    } else {
        match n {
            1 => &all[0],
            2 => {
                minus = false;
                &all[usize::from(v < 0.0)]
            }
            _ => {
                minus = false;
                &all[if v > 0.0 {
                    0
                } else if v < 0.0 {
                    1
                } else {
                    2
                }]
            }
        }
    };
    // 跟着系统走的长日期和时间，后面写的那串只是给别处看的。
    if s.place >= u32::MAX - 1 {
        let color = s.color;
        let mut own = sections(&places::system(s.place < u32::MAX));
        own[0].place = places::here();
        own[0].color = color;
        let text = date(v, &own[0], old_mac).unwrap_or_else(|| "########".into());
        return Shown::new(text, color);
    }
    if s.dated() {
        // 从 1904 年数起的，负的时间也写得出来。
        let text = if old_mac && v < 0.0 {
            date(-v, s, old_mac).map(|t| format!("-{t}"))
        } else {
            date(v, s, old_mac)
        };
        let text = text.unwrap_or_else(|| "########".into());
        return Shown::new(text, s.color);
    }
    let mut text = if s.bits.contains(&Bit::At) {
        // 只管文字的格式，数字照常写。
        general(v)
    } else {
        let t = number(v, s);
        // 四舍五入成零的负数不带负号。
        let zero = !t.chars().any(|c| ('1'..='9').contains(&c))
            && s.bits.iter().any(|b| matches!(b, Bit::Digit(_)));
        if minus && !zero { format!("-{t}") } else { t }
    };
    if let Some(k) = s.digits() {
        text = if s.chinese > 0 && s.bits.contains(&Bit::General) && v.abs() < 1e16 {
            // “常规”写成带单位的：一万二千三百四十五；`0` 才是一个个数字换过去。
            let plain = general(v.abs());
            let part = plain.split_once('.').filter(|_| !plain.contains('E'));
            let mut t = k.count(v.abs().trunc() as u64);
            if let Some((_, p)) = part {
                t.push('.');
                t.push_str(&k.swap(p));
            }
            let sign = if minus { "-" } else { "" };
            let text = |b: &Bit| match b {
                Bit::General => t.clone(),
                Bit::Text(t) => t.clone(),
                _ => String::new(),
            };
            sign.to_owned() + &s.bits.iter().map(text).collect::<String>()
        } else {
            k.swap(&text)
        };
    }
    Shown::new(text, s.color)
}

/// 文字按格式的第四段显示（多半是原样）。
pub fn show_text(t: &str, code: &str) -> Shown {
    let all = sections(code);
    let one = |b: &Bit| match b {
        Bit::At | Bit::General => t.to_owned(),
        Bit::Text(x) => x.clone(),
        _ => String::new(),
    };
    // 第四段管文字；它是空的（`;;;`）就什么也不显示。
    let s = all
        .get(3)
        .or_else(|| all.iter().find(|s| s.bits.contains(&Bit::At)));
    match s {
        Some(s) => Shown::new(s.bits.iter().map(one).collect(), s.color),
        None => Shown::new(t.to_owned(), None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_beyond_all_calendars() {
        assert!(civil(i64::MAX).0 > 9999 && civil(i64::MIN).0 < 0);
        assert_eq!(civil(0), (1970, 1, 1));
    }

    #[test]
    fn numbers_and_dates() {
        let f = |v, c| show(v, c, false).text;
        assert_eq!(f(1234567.891, "#,##0.00"), "1,234,567.89");
        assert_eq!(f(0.5, "#,##0"), "1");
        assert_eq!(f(0.0, "#,##0"), "0");
        assert_eq!(f(0.256, "0.0%"), "25.6%");
        assert_eq!(f(-5.0, "0.00"), "-5.00");
        assert_eq!(f(-0.001, "0.00"), "0.00");
        assert_eq!(f(-5.0, "#,##0;[Red](#,##0)"), "(5)");
        assert_eq!(show(-5.0, "0;[红色]0", false).color, Some([255, 0, 0]));
        assert_eq!(f(12345.0, "0.00E+00"), "1.23E+04");
        assert_eq!(f(1234567.0, "#,##0,"), "1,235");
        assert_eq!(f(5.25, "# ?/?"), "5 1/4");
        assert_eq!(f(1.5, "#.##"), "1.5");
        assert_eq!(f(44927.0, "yyyy/m/d"), "2023/1/1");
        assert_eq!(
            f(44927.75, "yyyy\"年\"m\"月\"d\"日\" h:mm AM/PM"),
            "2023年1月1日 6:00 PM"
        );
        assert_eq!(f(44927.0, "[$-804]aaaa"), "星期日");
        assert_eq!(f(1.5, "[h]:mm:ss"), "36:00:00");
        // 下面这些都是 Excel 写的。
        assert_eq!(f(0.0, "yyyy/m/d"), "1900/1/0");
        assert_eq!(f(60.0, "yyyy/m/d"), "1900/2/29");
        assert_eq!(
            f(45678.756, "[$-411]ggge\"年\"m\"月\"d\"日\""),
            "令和7年1月21日"
        );
        assert_eq!(f(43586.0, "[$-411]ge.m.d"), "R1.5.1");
        assert_eq!(
            f(45678.756, "[DBNum1][$-804]yyyy\"年\"m\"月\"d\"日\""),
            "二○二五年一月二十一日"
        );
        assert_eq!(
            f(45678.756, "[DBNum1][$-804]General"),
            "四万五千六百七十八.七五六"
        );
        assert_eq!(
            f(45678.756, "[DBNum2][$-804]General\"元整\""),
            "肆万伍仟陆佰柒拾捌.柒伍陆元整"
        );
        assert_eq!(f(-1234.5, "[h]"), "-29628");
        assert_eq!(f(45678.756, ".00"), "45678.76");
        assert_eq!(f(0.0, ".00"), ".00");
        assert_eq!(f(0.0, "##0.0E+0"), "000.0E+0");
        assert_eq!(f(0.999_999_9, "00.00E+00"), "01.00E+00");
        assert_eq!(f(1.0, "0 0/0"), "1 0/1");
        assert_eq!(f(2.049, "# ??/??"), "2 2/41");
        assert_eq!(f(-1234.5, "[>=0]0.0;0.0"), "1234.5");
        assert_eq!(f(-1234.5, "[>100]0;0"), "-1235");
        assert_eq!(f(-1234.5, "yyyy;@"), "########");
        assert_eq!(f(-0.04, "#,###"), "");
        assert_eq!(f(0.000_011_574_1 * 61.5, "mm:ss.0"), "01:01.5");
        assert_eq!(f(1.0, "yyyy-mm-dd"), "1900-01-01");
        assert_eq!(f(5551234.0, "000-0000"), "555-1234");
        assert_eq!(f(12.0, "[$¥-804]#,##0.00"), "¥12.00");
        assert_eq!(f(1.005, "0.00"), "1.01");
        let s = show(
            0.0,
            "_(\"¥\"* #,##0_);_(\"¥\"* \\(#,##0\\);_(\"¥\"* \"-\"??_);_(@_)",
            false,
        );
        assert_eq!((s.text.trim(), s.gap), ("¥-", Some((3, ' '))));
        assert_eq!(f(1234.5, "_ * #,##0.00_ ;_ * -#,##0.00_ "), " 1,234.50 ");
        assert_eq!(f(150.0, "[>100]\"高\";[<=100]\"低\""), "高");
    }

    #[test]
    fn units_weekdays_and_colours() {
        let f = |v, c| show(v, c, false).text;
        assert_eq!(f(0.75, "# ?/?\\\""), "3/4\"");
        assert_eq!(f(1.5, "\"约 \"# ?/?\" 杯\""), "约 1 1/2 杯");
        // 2025 年 1 月 21 日是星期二。
        assert_eq!(f(45678.0, "\"周\"[$-804]aaa"), "周二");
        assert_eq!(f(45678.0, "[$-804]aaaa"), "星期二");
        let ink = |c: &str| show(1.0, c, false).color;
        assert_eq!(ink("[Color 5]0"), Some([0, 0, 255]));
        assert_eq!(ink("[Color3]0"), Some([255, 0, 0]));
        assert_eq!(ink("[Green]0"), Some([0, 255, 0]));
        // 从 1904 年数起的，负的时间也有。
        assert_eq!(show(-0.25, "h:mm", true).text, "-6:00");
        assert_eq!(show(-0.25, "h:mm", false).text, "########");
        assert_eq!(f(0.1, "0.00000000000000000000"), "0.10000000000000000000");
        assert_eq!(f(1.0, ";;;"), "");
    }

    #[test]
    fn plain_numbers() {
        assert_eq!(general(0.1 + 0.2), "0.3");
        assert_eq!(general(1e15), "1E+15");
        assert_eq!(general(123_456_789.0), "123456789");
        assert_eq!(general(-2.5), "-2.5");
        assert_eq!(general(0.00001), "0.00001");
        assert_eq!(general(1.234_567_8E-05), "1.23457E-05");
        assert_eq!(general(3.456E-08), "3.456E-08");
        assert_eq!(full(0.1 + 0.2), "0.3");
        assert_eq!(full(1.234_567_89E-05), "0.0000123456789");
        assert_eq!(full(1e21), "1E+21");
    }

    #[test]
    fn text_in_formats() {
        assert_eq!(show_text("甲", "0;0;0;@\"先生\"").text, "甲先生");
        assert_eq!(show_text("甲", "0.00").text, "甲");
        assert_eq!(show_text("甲", ";;;").text, "");
    }
}
