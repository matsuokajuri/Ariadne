//! 数字、日期、时长的写法，换成 Excel 的数字格式。

use super::super::format;
use super::model::Value;

/// 一格显示成什么字。
pub fn shown(v: &Value, code: Option<&str>) -> String {
    let as_code = |n: f64, usual: &str| {
        let s = format::show(n, code.unwrap_or(usual), false);
        s.text
    };
    match v {
        Value::None => String::new(),
        Value::Text(t) => t.clone(),
        Value::Number(n) => match code {
            Some(_) => as_code(*n, ""),
            None => format::general(*n),
        },
        Value::Date(d) => as_code(*d, "yyyy-mm-dd"),
        Value::Bool(b) => if *b { "TRUE" } else { "FALSE" }.to_owned(),
        Value::Span(d) => as_code(*d, "[h]:mm:ss"),
        Value::Error => "\u{26A0}".to_owned(),
    }
}

/// 数字格式的几样设置。
#[derive(Clone, Debug)]
pub struct Digits {
    /// 小数几位；没有的看数字自己。
    pub places: Option<u32>,
    pub comma: bool,
    /// 0 减号，1 红字，2 括号，3 红字加括号。
    pub minus: u32,
    /// 前后加的字。
    pub before: String,
    pub after: String,
}

impl Digits {
    pub fn code(&self) -> String {
        let mut n = String::from(if self.comma { "#,##0" } else { "0" });
        match self.places {
            Some(p) if p > 0 => {
                n.push('.');
                n.push_str(&"0".repeat(p.min(30) as usize));
            }
            Some(_) => {}
            None => n.push_str(".##########"),
        }
        let quote = |s: &str| {
            if s.is_empty() || s == "%" {
                s.to_owned()
            } else {
                format!("\"{}\"", s.replace('"', ""))
            }
        };
        let n = format!("{}{n}{}", quote(&self.before), quote(&self.after));
        match self.minus {
            1 => format!("{n};[Red]{n}"),
            2 => format!("{n};({n})"),
            3 => format!("{n};[Red]({n})"),
            _ => n,
        }
    }
}

/// 科学记数法。
pub fn science(places: Option<u32>) -> String {
    match places {
        Some(0) => "0E+00".to_owned(),
        Some(p) => format!("0.{}E+00", "0".repeat(p.min(30) as usize)),
        None => "0.##########E+00".to_owned(),
    }
}

/// 分数：精度是负的表示分母几位，正的表示固定的分母。
pub fn fraction(accuracy: i32) -> String {
    match accuracy {
        -1 => "# ?/?".to_owned(),
        -2 => "# ??/??".to_owned(),
        n if n > 0 => format!("# ?/{n}"),
        _ => "# ???/???".to_owned(),
    }
}

/// 货币的符号；没有的写代号。
pub fn currency(code: &str) -> String {
    match code {
        "USD" => "$",
        "EUR" => "€",
        "GBP" => "£",
        "JPY" | "CNY" => "¥",
        "KRW" => "₩",
        "INR" => "₹",
        "RUB" => "₽",
        "BRL" => "R$",
        "TWD" => "NT$",
        "HKD" => "HK$",
        "AUD" => "A$",
        "CAD" => "CA$",
        "THB" => "฿",
        "VND" => "₫",
        "UAH" => "₴",
        "TRY" => "₺",
        "ILS" => "₪",
        "" => "$",
        c => return format!("{c} "),
    }
    .to_owned()
}

/// 苹果的日期写法（`EEEE, MMMM d, y h:mm a`）换成 Excel 的。
pub fn date(f: &str) -> String {
    let c: Vec<char> = f.chars().collect();
    let mut o = String::new();
    let mut i = 0;
    while i < c.len() {
        let k = c[i];
        if k == '\'' {
            // 引号里的照抄，两个连着的是引号自己。
            i += 1;
            if c.get(i) == Some(&'\'') {
                o.push_str("\"'\"");
                i += 1;
                continue;
            }
            o.push('"');
            while i < c.len() && c[i] != '\'' {
                if c[i] != '"' {
                    o.push(c[i]);
                }
                i += 1;
            }
            o.push('"');
            i += 1;
            continue;
        }
        let n = c[i..].iter().take_while(|v| **v == k).count();
        i += n;
        match k {
            'y' | 'Y' | 'u' => o.push_str(if n == 2 { "yy" } else { "yyyy" }),
            'M' | 'L' => o.push_str(&"m".repeat(n.min(5))),
            'd' => o.push_str(&"d".repeat(n.min(2))),
            'E' | 'c' | 'e' => o.push_str(if n >= 4 { "dddd" } else { "ddd" }),
            'H' | 'k' | 'h' | 'K' => o.push_str(&"h".repeat(n.min(2))),
            'm' => o.push_str(&"m".repeat(n.min(2))),
            's' => o.push_str(&"s".repeat(n.min(2))),
            'S' => o.push_str(&"0".repeat(n.min(3))),
            'a' => o.push_str("AM/PM"),
            'z' | 'Z' | 'G' | 'v' | 'w' | 'W' | 'D' | 'F' | 'q' | 'Q' => {}
            ' ' | '/' | '-' | ':' | '.' | ',' => o.extend(std::iter::repeat_n(k, n)),
            _ => {
                o.push('"');
                o.extend(std::iter::repeat_n(k, n).filter(|c| *c != '"'));
                o.push('"');
            }
        }
    }
    let o = o.trim().to_owned();
    if o.is_empty() {
        "yyyy-mm-dd".to_owned()
    } else {
        o
    }
}
