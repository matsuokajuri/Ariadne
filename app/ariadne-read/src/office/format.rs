//! Excel 的数字格式：`#,##0.00`、`yyyy"年"m"月"`、`0.0%`……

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

/// 内置格式的编号，按中文版 Excel 的写法。
pub fn builtin(id: u32) -> &'static str {
    match id {
        1 => "0",
        2 => "0.00",
        3 => "#,##0",
        4 => "#,##0.00",
        5 | 6 | 37 | 38 => "#,##0;-#,##0",
        7 | 8 | 39 | 40 => "#,##0.00;-#,##0.00",
        9 => "0%",
        10 => "0.00%",
        11 => "0.00E+00",
        12 => "# ?/?",
        13 => "# ??/??",
        14 | 27 | 30 | 36 | 50 | 57 => "yyyy/m/d",
        15 => "d-mmm-yy",
        16 => "d-mmm",
        17 => "mmm-yy",
        18 => "h:mm AM/PM",
        19 => "h:mm:ss AM/PM",
        20 => "h:mm",
        21 => "h:mm:ss",
        22 => "yyyy/m/d h:mm",
        28 | 29 | 51 | 54 | 58 => "m\"月\"d\"日\"",
        31 => "yyyy\"年\"m\"月\"d\"日\"",
        32 | 33 => "h\"时\"mm\"分\"",
        34 | 55 => "上午/下午h\"时\"mm\"分\"",
        35 | 56 => "上午/下午h\"时\"mm\"分\"ss\"秒\"",
        52 => "yyyy\"年\"m\"月\"",
        41 | 42 => "_ * #,##0_ ;_ * -#,##0_ ;_ * \"-\"_ ;_ @_ ",
        43 | 44 => "_ * #,##0.00_ ;_ * -#,##0.00_ ;_ * \"-\"??_ ;_ @_ ",
        45 => "mm:ss",
        46 => "[h]:mm:ss",
        47 => "mm:ss.0",
        48 => "##0.0E+0",
        49 => "@",
        _ => "General",
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Bit {
    /// 数字的占位：`0`、`#`、`?`。
    Digit(char),
    Point,
    Comma,
    Percent,
    /// 科学计数，`+` 是正数也写符号。
    Exp(bool),
    Slash,
    Text(String),
    /// 单元格的文字。
    At,
    General,
    Date(String),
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
}

fn color(name: &str) -> Option<[u8; 3]> {
    Some(match name.to_lowercase().as_str() {
        "red" | "红色" | "赤" => [255, 0, 0],
        "blue" | "蓝色" | "青" => [0, 0, 255],
        "green" | "绿色" | "緑" => [0, 128, 0],
        "yellow" | "黄色" | "黄" => [255, 255, 0],
        "magenta" | "洋红色" | "紫" => [255, 0, 255],
        "cyan" | "蓝绿色" | "水" => [0, 255, 255],
        "white" | "白色" | "白" => [255, 255, 255],
        "black" | "黑色" | "黒" => [0, 0, 0],
        "color3" => [255, 0, 0],
        "color10" => [0, 128, 0],
        _ => return None,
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
                    text(s, m.split('-').next().unwrap_or(""));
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
                s.bits.push(Bit::Exp(c[i + 1] == '+'));
                i += 1;
            }
            _ if low.starts_with("general") => {
                s.bits.push(Bit::General);
                i += 6;
            }
            _ if low.starts_with("g/通用格式") => {
                s.bits.push(Bit::General);
                i += 6;
            }
            _ if low.starts_with("am/pm") => {
                s.bits.push(Bit::AmPm("AM", "PM"));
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
    let z = z + 719_468;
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
    sections(code)[0]
        .bits
        .iter()
        .any(|b| matches!(b, Bit::Date(_) | Bit::Total(..) | Bit::AmPm(..)))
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
const DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

fn date(v: f64, s: &Section, old_mac: bool) -> Option<String> {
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
    // Excel 以为 1900 年有 2 月 29 日。
    let (y, m, d) = if serial == 60 {
        (1900, 2, 29)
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
    let mut out = String::new();
    for (i, b) in s.bits.iter().enumerate() {
        match b {
            Bit::Date(p) => {
                let n = p.len();
                match p.as_bytes()[0] {
                    b'y' | b'e' => out.push_str(&if n <= 2 && p.starts_with('y') {
                        format!("{:02}", y % 100)
                    } else {
                        y.to_string()
                    }),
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
                        let name = MONTHS[m as usize - 1];
                        out.push_str(&match n {
                            1 => v.to_string(),
                            2 => format!("{v:02}"),
                            3 => name[..3].to_owned(),
                            4 => name.to_owned(),
                            _ => name[..1].to_owned(),
                        });
                    }
                    b'd' => out.push_str(&match n {
                        1 => d.to_string(),
                        2 => format!("{d:02}"),
                        3 => DAYS[week][..3].to_owned(),
                        _ => DAYS[week].to_owned(),
                    }),
                    b'a' => {
                        let c = ["日", "一", "二", "三", "四", "五", "六"][week];
                        out.push_str(&if n >= 4 {
                            format!("星期{c}")
                        } else {
                            c.to_owned()
                        });
                    }
                    b'h' => {
                        let h = if half { (h + 11) % 12 + 1 } else { h };
                        out.push_str(&if n == 1 {
                            h.to_string()
                        } else {
                            format!("{h:02}")
                        });
                    }
                    b's' => out.push_str(&if n == 1 {
                        sec.to_string()
                    } else {
                        format!("{sec:02}")
                    }),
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
    if !(1e-9..1e11).contains(&a) {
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
    let exp = b.iter().position(|x| matches!(x, Bit::Exp(_)));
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
            a /= 10.0;
            power += 1;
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
    let least = wholes
        .iter()
        .position(|&i| b[i] == Bit::Digit('0'))
        .map_or(0, |p| wholes.len() - p);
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
            Bit::Point => out.push('.'),
            Bit::Percent => out.push('%'),
            Bit::Exp(plus) => {
                out.push('E');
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
    let k = 10f64.powi(places.min(15) as i32);
    let x = a * k;
    if x < 1e14 && (x.fract() - 0.5).abs() < x.max(1.0) * 1e-14 {
        return format!("{:.places$}", (x.floor() + 1.0) / k);
    }
    format!("{a:.places$}")
}

/// 分数：`# ?/?`。
fn fraction(v: f64, b: &[Bit], slash: usize) -> String {
    let den: String = b[slash + 1..]
        .iter()
        .take_while(|x| matches!(x, Bit::Digit(_) | Bit::Text(_)))
        .map(|x| match x {
            Bit::Text(t) => t.trim().to_owned(),
            Bit::Digit(c) => c.to_string(),
            _ => String::new(),
        })
        .collect();
    let fixed: Option<f64> = den.parse().ok().filter(|d| *d > 0.0);
    let most = 10f64.powi(den.chars().count().clamp(1, 4) as i32) - 1.0;
    let has_whole = b[..slash]
        .iter()
        .any(|x| matches!(x, Bit::Text(t) if t.contains(' ')));
    let a = v.abs();
    let (whole, rest) = if has_whole {
        (a.floor(), a.fract())
    } else {
        (0.0, a)
    };
    let (mut best, mut n, mut d) = (f64::MAX, 0.0, 1.0);
    let range = fixed.map_or(1..=most as u32, |f| f as u32..=f as u32);
    for q in range {
        let q = f64::from(q);
        let p = (rest * q).round();
        let e = (rest - p / q).abs();
        if e < best - 1e-9 {
            (best, n, d) = (e, p, q);
        }
    }
    let whole = if n == d && has_whole {
        whole + 1.0
    } else {
        whole
    };
    if n == 0.0 || (n == d && has_whole) {
        return format!("{whole}");
    }
    if whole > 0.0 {
        format!("{whole} {n}/{d}")
    } else {
        format!("{n}/{d}")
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
    let all = sections(code);
    let n = all.len();
    let custom = all.iter().any(|s| s.when.is_some());
    let mut minus = v < 0.0;
    let s = if custom {
        let i = all
            .iter()
            .take(3)
            .position(|s| s.when.as_ref().is_none_or(|w| meets(w, v)))
            .unwrap_or(n - 1);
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
    let dated = s
        .bits
        .iter()
        .any(|b| matches!(b, Bit::Date(_) | Bit::Total(..) | Bit::AmPm(..)));
    let mut text = if dated {
        date(v, s, old_mac).unwrap_or_else(|| "########".into())
    } else if s.bits.contains(&Bit::At) {
        s.bits
            .iter()
            .map(|b| match b {
                Bit::At => general(v),
                Bit::Text(t) => t.clone(),
                _ => String::new(),
            })
            .collect()
    } else {
        let t = number(v, s);
        // 四舍五入成零的负数不带负号。
        let zero = !t.chars().any(|c| ('1'..='9').contains(&c)) && t.contains('0');
        if minus && !zero { format!("-{t}") } else { t }
    };
    if s.chinese > 0 && s.bits.contains(&Bit::General) && v.abs() < 1e12 {
        // “常规”写成带单位的：一万二千三百四十五；`0` 才是一个个数字换过去。
        let kind = if s.chinese == 2 {
            "chineseLegalSimplified"
        } else {
            "chineseCountingThousand"
        };
        let (whole, part) = general(v.abs())
            .split_once('.')
            .map_or((general(v.abs()), None), |(a, b)| {
                (a.to_owned(), Some(b.to_owned()))
            });
        let mut t = super::numbers::count(whole.parse().unwrap_or(0), kind);
        if let Some(p) = part {
            t.push('.');
            t.push_str(&p);
        }
        text = if v < 0.0 { format!("-{t}") } else { t };
    }
    if s.chinese > 0 {
        let list: Vec<char> = if s.chinese == 2 {
            "零壹贰叁肆伍陆柒捌玖"
        } else {
            "〇一二三四五六七八九"
        }
        .chars()
        .collect();
        text = text
            .chars()
            .map(|c| c.to_digit(10).map_or(c, |d| list[d as usize]))
            .collect();
    }
    Shown::new(text, s.color)
}

/// 文字按格式的第四段显示（多半是原样）。
pub fn show_text(t: &str, code: &str) -> Shown {
    let all = sections(code);
    let s = all
        .get(3)
        .or_else(|| all.iter().find(|s| s.bits.contains(&Bit::At)));
    match s.filter(|s| s.bits.contains(&Bit::At)) {
        Some(s) => {
            let one = |b: &Bit| match b {
                Bit::At => t.to_owned(),
                Bit::Text(x) => x.clone(),
                _ => String::new(),
            };
            Shown::new(s.bits.iter().map(one).collect(), s.color)
        }
        None => Shown::new(t.to_owned(), None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(f(44927.0, "aaaa"), "星期日");
        assert_eq!(f(1.5, "[h]:mm:ss"), "36:00:00");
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
    fn plain_numbers() {
        assert_eq!(general(0.1 + 0.2), "0.3");
        assert_eq!(general(1e15), "1E+15");
        assert_eq!(general(123_456_789.0), "123456789");
        assert_eq!(general(-2.5), "-2.5");
    }

    #[test]
    fn text_in_formats() {
        assert_eq!(show_text("甲", "0;0;0;@\"先生\"").text, "甲先生");
        assert_eq!(show_text("甲", "0.00").text, "甲");
    }
}
