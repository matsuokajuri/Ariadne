//! 编号的各种写法：1、a、IV、三、甲、①、א、ก……

const LATIN: &str = "abcdefghijklmnopqrstuvwxyz";
const RUSSIAN: &str = "абвгдежзиклмнопрстуфхцчшщыэюя";
const GREEK: &str = "αβγδεζηθικλμνξοπρστυφχψω";
const HEBREW: &str = "אבגדהוזחטיכלמנסעפצקרשת";
const ARABIC: &str = "أبتثجحخدذرزسشصضطظعغفقكلمنهوي";
const ABJAD: &str = "أبجدهوزحطيكلمنسعفصقرشتثخذضظغ";
const THAI: &str = "กขคงจฉชซฌญฎฏฐฑฒณดตถทธนบปผฝพฟภมยรลวศษสหฬอฮ";
const HINDI: &str = "कखगघङचछजझञटठडढणतथदधनपफबभमयरलवशषसह";
const HINDI_VOWELS: &str = "अआइईउऊऋऌऍऎएऐऑऒओऔ";

/// Word 数完 z 是 aa、bb，不是 aa、ab。
fn letters(n: u32, list: &str) -> String {
    let all = list.chars().count() as u32;
    let c = nth(list, n);
    c.repeat(((n - 1) / all + 1).min(30) as usize)
}

/// 用别的文字的数字写：`zero` 是那种文字的 0。
fn figures(n: u32, zero: char) -> String {
    n.to_string()
        .bytes()
        .filter_map(|b| char::from_u32(zero as u32 + u32::from(b - b'0')))
        .collect()
}

/// 希伯来文用字母表示的数：十五、十六写成九加六、九加七，不写神的名字。
fn hebrew(mut n: u32) -> String {
    let mut s = String::new();
    for (v, c) in [
        (400, 'ת'),
        (300, 'ש'),
        (200, 'ר'),
        (100, 'ק'),
        (90, 'צ'),
        (80, 'פ'),
        (70, 'ע'),
        (60, 'ס'),
        (50, 'נ'),
        (40, 'מ'),
        (30, 'ל'),
        (20, 'כ'),
        (16, 'ט'),
        (15, 'ט'),
        (10, 'י'),
        (9, 'ט'),
        (8, 'ח'),
        (7, 'ז'),
        (6, 'ו'),
        (5, 'ה'),
        (4, 'ד'),
        (3, 'ג'),
        (2, 'ב'),
        (1, 'א'),
    ] {
        if v == 15 || v == 16 {
            if n == v {
                s.push(c);
                n -= 9;
            }
            continue;
        }
        while n >= v {
            s.push(c);
            n -= v;
        }
    }
    s
}

const ONES: [&str; 20] = [
    "",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];
const TENS: [&str; 10] = [
    "", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
];

fn english(n: u32) -> String {
    let join = |head: String, rest: u32, by: &str| match rest {
        0 => head,
        r => head + by + &english(r),
    };
    match n {
        0..20 => ONES[n as usize].to_owned(),
        20..100 => join(TENS[n as usize / 10].to_owned(), n % 10, "-"),
        100..1000 => join(format!("{} hundred", ONES[n as usize / 100]), n % 100, " "),
        1000..1_000_000 => join(format!("{} thousand", english(n / 1000)), n % 1000, " "),
        _ => n.to_string(),
    }
}

/// 英文单词写的数，头一个字母大写；`nth` 是第几。
fn words(n: u32, nth: bool) -> String {
    let mut s = english(n);
    if nth && n < 1_000_000 {
        let at = s.rfind([' ', '-']).map_or(0, |i| i + 1);
        let last = match &s[at..] {
            "one" => "first".to_owned(),
            "two" => "second".into(),
            "three" => "third".into(),
            "five" => "fifth".into(),
            "eight" => "eighth".into(),
            "nine" => "ninth".into(),
            "twelve" => "twelfth".into(),
            w => match w.strip_suffix('y') {
                Some(w) => format!("{w}ieth"),
                None => format!("{w}th"),
            },
        };
        s.truncate(at);
        s.push_str(&last);
    }
    let mut c = s.chars();
    match c.next() {
        Some(first) => first.to_uppercase().chain(c).collect(),
        None => s,
    }
}

/// 泰文单词写的数。
fn thai(n: u32) -> String {
    const ONE: [&str; 10] = [
        "",
        "หนึ่ง",
        "สอง",
        "สาม",
        "สี่",
        "ห้า",
        "หก",
        "เจ็ด",
        "แปด",
        "เก้า",
    ];
    if n >= 1_000_000 {
        return figures(n, '๐');
    }
    let mut s = String::new();
    for (v, name) in [
        (100_000, "แสน"),
        (10_000, "หมื่น"),
        (1000, "พัน"),
        (100, "ร้อย"),
        (10, "สิบ"),
        (1, ""),
    ] {
        let d = (n / v % 10) as usize;
        s += match (v, d) {
            (_, 0) => continue,
            (10, 1) => "",
            (10, 2) => "ยี่",
            (1, 1) if !(n / 10).is_multiple_of(10) => "เอ็ด",
            _ => ONE[d],
        };
        s += name;
    }
    s
}

/// 越南文单词写的数。
fn vietnamese(n: u32) -> String {
    const ONE: [&str; 10] = [
        "không", "một", "hai", "ba", "bốn", "năm", "sáu", "bảy", "tám", "chín",
    ];
    if n >= 1000 {
        return n.to_string();
    }
    let (h, t, u) = (n / 100, n / 10 % 10, n % 10);
    let mut v: Vec<&str> = Vec::new();
    if h > 0 {
        v.extend([ONE[h as usize], "trăm"]);
    }
    match t {
        0 if h > 0 && u > 0 => v.push("lẻ"),
        0 => {}
        1 => v.push("mười"),
        _ => v.extend([ONE[t as usize], "mươi"]),
    }
    match u {
        0 => {}
        1 if t > 1 => v.push("mốt"),
        5 if t > 0 => v.push("lăm"),
        _ => v.push(ONE[u as usize]),
    }
    v.join(" ")
}

/// 韩文固有的数：하나、둘、셋……
fn native_korean(n: u32) -> String {
    const ONE: [&str; 10] = [
        "", "하나", "둘", "셋", "넷", "다섯", "여섯", "일곱", "여덟", "아홉",
    ];
    const TEN: [&str; 10] = [
        "", "열", "스물", "서른", "마흔", "쉰", "예순", "일흔", "여든", "아흔",
    ];
    if n >= 100 {
        return n.to_string();
    }
    format!("{}{}", TEN[n as usize / 10], ONE[n as usize % 10])
}

pub fn roman(mut n: u32) -> String {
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
const OLD_FORMAL: [char; 10] = ['零', '壹', '貳', '參', '肆', '伍', '陸', '柒', '捌', '玖'];
const JAPANESE_FORMAL: [char; 10] = ['零', '壱', '弐', '参', '四', '伍', '六', '七', '八', '九'];
const KOREAN: [char; 10] = ['영', '일', '이', '삼', '사', '오', '육', '칠', '팔', '구'];

fn nth(list: &str, n: u32) -> String {
    let v: Vec<char> = list.chars().collect();
    v[(n as usize - 1) % v.len()].to_string()
}

/// 逐位换成 `list` 里的字。
fn digits(n: u32, list: &[char; 10]) -> String {
    n.to_string()
        .bytes()
        .map(|b| list[usize::from(b - b'0')])
        .collect()
}

/// 连着排的一串现成的字符，从 `first` 起共 `many` 个；数过头的写成数字。
fn ready(n: u32, first: u32, many: u32) -> String {
    let c = (n <= many).then(|| char::from_u32(first + n - 1)).flatten();
    c.map_or_else(|| n.to_string(), String::from)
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

/// 域代码里 `\*` 后面的写法，对应编号的哪一种格式；不是数的写法返回 `None`。
pub fn switch(word: &str) -> Option<&'static str> {
    // 罗马数字和字母的大小写跟着开头那个字母走。
    let upper = word.starts_with(|c: char| c.is_uppercase());
    Some(match word.to_lowercase().as_str() {
        "roman" if upper => "upperRoman",
        "roman" => "lowerRoman",
        "alphabetic" if upper => "upperLetter",
        "alphabetic" => "lowerLetter",
        "arabic" | "sbchar" => "decimal",
        "arabicdash" => "numberInDash",
        "cardtext" => "cardinalText",
        "ordtext" => "ordinalText",
        "ordinal" => "ordinal",
        "hex" => "hex",
        "dbchar" => "decimalFullWidth",
        "circlenum" | "gb3" => "decimalEnclosedCircle",
        "gb1" => "decimalEnclosedFullstop",
        "gb2" => "decimalEnclosedParen",
        "gb4" => "ideographEnclosedCircle",
        "chinesenum1" | "dbnum1" | "kanjinum1" => "ideographDigital",
        "chinesenum2" => "chineseLegalSimplified",
        "chinesenum3" => "chineseCountingThousand",
        "dbnum2" | "kanjinum2" => "japaneseCounting",
        "dbnum3" | "kanjinum3" => "japaneseLegal",
        "aiueo" => "aiueo",
        "iroha" => "iroha",
        "ganada" => "ganada",
        "chosung" => "chosung",
        "zodiac1" => "ideographTraditional",
        "zodiac2" => "ideographZodiac",
        "zodiac3" => "ideographZodiacTraditional",
        "arabicalpha" => "arabicAlpha",
        "arabicabjad" => "arabicAbjad",
        "hebrew1" => "hebrew1",
        "hebrew2" => "hebrew2",
        "hindiarabic" => "hindiNumbers",
        "hindiletter1" => "hindiVowels",
        "hindiletter2" => "hindiConsonants",
        "thaiarabic" => "thaiNumbers",
        "thailetter" => "thaiLetters",
        "thaicardtext" => "thaiCounting",
        "vietcardtext" => "vietnameseCounting",
        _ => return None,
    })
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
        "lowerLetter" => letters(u, LATIN),
        "upperLetter" => letters(u, LATIN).to_uppercase(),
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
        | "taiwaneseCountingThousand" => {
            chinese(u, &PLAIN, [' ', '十', '百', '千']).replace('〇', "零")
        }
        // 百和千前面的“一”不念。
        "koreanCounting" => chinese(u, &KOREAN, [' ', '십', '백', '천'])
            .replace('영', "")
            .replace("일백", "백")
            .replace("일천", "천"),
        "chineseLegalSimplified" => chinese(u, &FORMAL, [' ', '拾', '佰', '仟']),
        "ideographLegalTraditional" => chinese(u, &OLD_FORMAL, [' ', '拾', '佰', '仟']),
        "japaneseLegal" => chinese(u, &JAPANESE_FORMAL, [' ', '拾', '百', '千']),
        "ideographDigital"
        | "japaneseDigitalTenThousand"
        | "taiwaneseDigital"
        | "koreanDigital2" => digits(u, &PLAIN),
        "koreanDigital" => digits(u, &KOREAN),
        "koreanLegal" => native_korean(u),
        "ideographTraditional" => nth("甲乙丙丁戊己庚辛壬癸", u),
        "ideographZodiacTraditional" => {
            nth("甲乙丙丁戊己庚辛壬癸", u) + &nth("子丑寅卯辰巳午未申酉戌亥", u)
        }
        "ideographZodiac" => nth("子丑寅卯辰巳午未申酉戌亥", u),
        "decimalEnclosedCircle" | "decimalEnclosedCircleChinese" => circled(u),
        "ideographEnclosedCircle" => ready(u, 0x3280, 10),
        "decimalEnclosedParen" => ready(u, 0x2474, 20),
        "decimalEnclosedFullstop" => ready(u, 0x2488, 20),
        "decimalFullWidth" | "decimalFullWidth2" => figures(u, '０'),
        "aiueo" | "aiueoFullWidth" => nth(
            "アイウエオカキクケコサシスセソタチツテトナニヌネノハヒフヘホマミムメモヤユヨラリルレロワヲン",
            u,
        ),
        "iroha" | "irohaFullWidth" => nth(
            "イロハニホヘトチリヌルヲワカヨタレソツネナラムウヰノオクヤマケフコエテアサキユメミシヱヒモセスン",
            u,
        ),
        "ganada" => nth("가나다라마바사아자차카타파하", u),
        "chosung" => nth("ㄱㄴㄷㄹㅁㅂㅅㅇㅈㅊㅋㅌㅍㅎ", u),
        // Hangul 另有几种套圈的。
        "circledUpper" => ready(u, 0x24B6, 26),
        "circledLower" => ready(u, 0x24D0, 26),
        "circledGanada" => ready(u, 0x326E, 14),
        "circledChosung" => ready(u, 0x3260, 14),
        "koreanStems" => nth("갑을병정무기경신임계", u),
        "russianLower" => letters(u, RUSSIAN),
        "russianUpper" => letters(u, RUSSIAN).to_uppercase(),
        "greekLower" => letters(u, GREEK),
        "greekUpper" => letters(u, GREEK).to_uppercase(),
        "hebrew1" => hebrew(u),
        "hebrew2" => letters(u, HEBREW),
        "arabicAlpha" => letters(u, ARABIC),
        "arabicAbjad" => letters(u, ABJAD),
        "arabicNumbers" => figures(u, '٠'),
        "thaiLetters" => letters(u, THAI),
        "thaiNumbers" => figures(u, '๐'),
        "thaiCounting" => thai(u),
        // 标准里这两个名字和内容是反过来的，Word 也是这样。
        "hindiVowels" => letters(u, HINDI),
        "hindiConsonants" => letters(u, HINDI_VOWELS),
        "hindiNumbers" | "hindiCounting" => figures(u, '०'),
        "vietnameseCounting" => vietnamese(u),
        "cardinalText" => words(u, false),
        "ordinalText" => words(u, true),
        "hex" => format!("{u:X}"),
        "chicago" => letters(u, "*†‡§"),
        "numberInDash" => format!("- {u} -"),
        _ => u.to_string(),
    }
}

/// PowerPoint 的自动编号。别的格式里它没有的写法，写成 `=名字|前面|后面`。
pub fn slide_count(n: i64, kind: &str) -> String {
    if let Some(own) = kind.strip_prefix('=') {
        let mut v = own.splitn(3, '|');
        let mut next = || v.next().unwrap_or("");
        let (name, before, after) = (next(), next(), next());
        return format!("{before}{}{after}", count(n, name));
    }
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
            "circleNumDb" | "circleNumWdWhite" => "decimalEnclosedCircle",
            "circleNumWdBlack" => match n {
                1..=10 => return ready(n as u32, 0x2776, 10),
                11..=20 => return ready(n as u32 - 10, 0x24EB, 10),
                _ => "decimalEnclosedCircle",
            },
            "ea1Chs" | "ea1Cht" | "ea1JpnChsDb" | "ea1JpnKor" => "chineseCounting",
            "arabicDb" => "decimalFullWidth",
            "arabic1" => "arabicAlpha",
            "arabic2" => "arabicAbjad",
            "hebrew2" => "hebrew2",
            "thaiAlpha" => "thaiLetters",
            "thaiNum" => "thaiNumbers",
            "hindiAlpha" => "hindiConsonants",
            "hindiAlpha1" => "hindiVowels",
            "hindiNum" => "hindiNumbers",
            _ => "decimal",
        },
    );
    match dress {
        "Period" if base.starts_with("ea1") => format!("{s}、"),
        "Period" => format!("{s}."),
        "ParenBoth" => format!("({s})"),
        "ParenR" => format!("{s})"),
        "Minus" => format!("{s}-"),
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
        assert_eq!(c(30, "russianUpper"), "АА");
        assert_eq!(c(15, "hebrew1"), "טו");
        assert_eq!(c(116, "hebrew1"), "קטז");
        assert_eq!(c(3, "arabicAlpha"), "ت");
        assert_eq!(c(3, "arabicAbjad"), "ج");
        assert_eq!(c(12, "thaiNumbers"), "๑๒");
        assert_eq!(c(21, "thaiCounting"), "ยี่สิบเอ็ด");
        assert_eq!(c(41, "thaiLetters"), "ฮ");
        assert_eq!(c(25, "vietnameseCounting"), "hai mươi lăm");
        assert_eq!(c(21, "koreanCounting"), "이십일");
        assert_eq!(c(105, "koreanCounting"), "백오");
        assert_eq!(c(23, "koreanLegal"), "스물셋");
        assert_eq!(c(13, "ideographZodiacTraditional"), "丙子");
        assert_eq!(c(12, "japaneseLegal"), "拾弐");
        assert_eq!(c(342, "cardinalText"), "Three hundred forty-two");
        assert_eq!(c(20, "ordinalText"), "Twentieth");
        assert_eq!(c(1005, "ordinalText"), "One thousand fifth");
        assert_eq!(c(5, "chicago"), "**");
        assert_eq!(slide_count(2, "=chineseLegalSimplified|第|章"), "第贰章");
        let s = |n, w| count(n, switch(w).unwrap_or(""));
        assert_eq!((s(4, "ROMAN"), s(4, "roman")), ("IV".into(), "iv".into()));
        assert_eq!(
            (s(3, "CHINESENUM3"), s(3, "alphabetic")),
            ("三".into(), "c".into())
        );
        assert_eq!(switch("MERGEFORMAT"), None);
        assert_eq!(slide_count(2, "hebrew2Minus"), "ב-");
        assert_eq!(slide_count(3, "ea1ChsPeriod"), "三、");
        assert_eq!(slide_count(3, "arabicParenBoth"), "(3)");
    }
}
