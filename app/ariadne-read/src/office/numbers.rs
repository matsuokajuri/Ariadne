//! 编号的各种写法：1、a、IV、三、甲、①……

fn letters(n: u32, first: char) -> String {
    // Word 数完 z 是 aa、bb，不是 aa、ab。
    let i = (n - 1) % 26;
    let c = char::from_u32(first as u32 + i).unwrap_or('a');
    std::iter::repeat_n(c, ((n - 1) / 26 + 1).min(30) as usize).collect()
}

fn roman(mut n: u32) -> String {
    let mut s = String::new();
    for (v, t) in [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ] {
        while n >= v {
            s.push_str(t);
            n -= v;
        }
    }
    s
}

/// 一百二十三。
fn chinese(n: u32, digits: &[char; 10], units: [char; 4]) -> String {
    if n >= 10_000 {
        return n.to_string();
    }
    let d = [n / 1000, n / 100 % 10, n / 10 % 10, n % 10];
    let unit = [Some(units[3]), Some(units[2]), Some(units[1]), None];
    let mut s = String::new();
    let mut gap = false;
    for (v, u) in d.into_iter().zip(unit) {
        if v == 0 {
            gap = !s.is_empty();
            continue;
        }
        if gap {
            s.push(digits[0]);
            gap = false;
        }
        // 十二，不是一十二。
        if !(v == 1 && u == Some(units[1]) && s.is_empty()) {
            s.push(digits[v as usize]);
        }
        s.extend(u);
    }
    if s.is_empty() {
        digits[0].to_string()
    } else {
        s
    }
}

const PLAIN: [char; 10] = ['〇', '一', '二', '三', '四', '五', '六', '七', '八', '九'];
const FORMAL: [char; 10] = ['零', '壹', '贰', '叁', '肆', '伍', '陆', '柒', '捌', '玖'];

fn nth(list: &str, n: u32) -> String {
    let v: Vec<char> = list.chars().collect();
    v[(n as usize - 1) % v.len()].to_string()
}

fn circled(n: u32) -> String {
    let c = match n {
        1..=20 => 0x2460 + n - 1,
        21..=35 => 0x3251 + n - 21,
        36..=50 => 0x32B1 + n - 36,
        _ => return n.to_string(),
    };
    char::from_u32(c).map(String::from).unwrap_or_default()
}

/// Word 的编号格式 `kind` 里第 `n` 个；没有编号的返回空。
pub fn count(n: i64, kind: &str) -> String {
    let Some(u) = u32::try_from(n).ok().filter(|&u| u > 0) else {
        return if matches!(kind, "none" | "bullet") {
            String::new()
        } else {
            n.to_string()
        };
    };
    match kind {
        "none" | "bullet" => String::new(),
        "decimalZero" => format!("{u:02}"),
        "lowerLetter" => letters(u, 'a'),
        "upperLetter" => letters(u, 'A'),
        "lowerRoman" => roman(u),
        "upperRoman" => roman(u).to_uppercase(),
        "ordinal" => {
            let end = match (u % 10, u % 100) {
                (1, k) if k != 11 => "st",
                (2, k) if k != 12 => "nd",
                (3, k) if k != 13 => "rd",
                _ => "th",
            };
            format!("{u}{end}")
        }
        "chineseCounting"
        | "chineseCountingThousand"
        | "japaneseCounting"
        | "taiwaneseCounting"
        | "taiwaneseCountingThousand"
        | "koreanCounting" => chinese(u, &PLAIN, [' ', '十', '百', '千']).replace('〇', "零"),
        "chineseLegalSimplified" | "ideographLegalTraditional" | "japaneseLegal" => {
            chinese(u, &FORMAL, [' ', '拾', '佰', '仟'])
        }
        "ideographDigital" | "japaneseDigitalTenThousand" | "taiwaneseDigital" => u
            .to_string()
            .bytes()
            .map(|b| PLAIN[usize::from(b - b'0')])
            .collect(),
        "ideographTraditional" => nth("甲乙丙丁戊己庚辛壬癸", u),
        "ideographZodiac" => nth("子丑寅卯辰巳午未申酉戌亥", u),
        "decimalEnclosedCircle" | "decimalEnclosedCircleChinese" | "ideographEnclosedCircle" => {
            circled(u)
        }
        "decimalEnclosedParen" => format!("({u})"),
        "decimalEnclosedFullstop" => format!("{u}."),
        "decimalFullWidth" | "decimalFullWidth2" => u
            .to_string()
            .bytes()
            .filter_map(|b| char::from_u32(0xFF10 + u32::from(b - b'0')))
            .collect(),
        "aiueo" | "aiueoFullWidth" => nth(
            "アイウエオカキクケコサシスセソタチツテトナニヌネノハヒフヘホマミムメモヤユヨラリルレロワヲン",
            u,
        ),
        "iroha" | "irohaFullWidth" => nth(
            "イロハニホヘトチリヌルヲワカヨタレソツネナラムウヰノオクヤマケフコエテアサキユメミシヱヒモセスン",
            u,
        ),
        "ganada" => nth("가나다라마바사아자차카타파하", u),
        "numberInDash" => format!("- {u} -"),
        _ => u.to_string(),
    }
}

/// PowerPoint 的自动编号。
pub fn slide_count(n: i64, kind: &str) -> String {
    let (base, dress) = ["Period", "ParenBoth", "ParenR", "Plain", "Minus"]
        .iter()
        .find_map(|d| kind.strip_suffix(d).map(|b| (b, *d)))
        .unwrap_or((kind, "Plain"));
    let s = count(
        n,
        match base {
            "alphaLc" => "lowerLetter",
            "alphaUc" => "upperLetter",
            "romanLc" => "lowerRoman",
            "romanUc" => "upperRoman",
            "circleNumDb" | "circleNumWdWhite" | "circleNumWdBlack" => "decimalEnclosedCircle",
            "ea1Chs" | "ea1Cht" | "ea1JpnChsDb" | "ea1JpnKor" => "chineseCounting",
            "arabicDb" => "decimalFullWidth",
            _ => "decimal",
        },
    );
    match dress {
        "Period" if base.starts_with("ea1") => format!("{s}、"),
        "Period" => format!("{s}."),
        "ParenBoth" => format!("({s})"),
        "ParenR" => format!("{s})"),
        "Minus" => format!("- {s} -"),
        _ => s,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ways_to_count() {
        let c = |n, k| count(n, k);
        assert_eq!(c(27, "lowerLetter"), "aa");
        assert_eq!(c(1994, "upperRoman"), "MCMXCIV");
        assert_eq!(c(12, "chineseCounting"), "十二");
        assert_eq!(c(105, "chineseCountingThousand"), "一百零五");
        assert_eq!(c(110, "chineseCountingThousand"), "一百一十");
        assert_eq!(c(23, "chineseLegalSimplified"), "贰拾叁");
        assert_eq!(c(21, "decimalEnclosedCircle"), "㉑");
        assert_eq!(c(22, "ordinal"), "22nd");
        assert_eq!(slide_count(3, "ea1ChsPeriod"), "三、");
        assert_eq!(slide_count(3, "arabicParenBoth"), "(3)");
    }
}
