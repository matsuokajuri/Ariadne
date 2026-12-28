//! Bullets and the numbers of lists: [MS-ONE] 2.3.20 for the format, [MS-OSHARED] 2.2.1.3
//! (MSONFC) for the ways of writing a number.

/// Stands where the number goes; the way of writing it follows.
const HERE: u16 = 0xFFFD;

/// The numbers handed out so far, by depth in the outline.
#[derive(Default)]
pub struct Lists(Vec<(u32, Vec<u16>, u32)>);

impl Lists {
    /// An element at `depth` was reached: lists that lie deeper have ended.
    pub fn reach(&mut self, depth: u32) {
        self.0.retain(|(d, ..)| *d <= depth);
    }

    /// The bullet or number of the next element at `depth`. Lists of the same format go on
    /// over elements without a number until the file says to restart.
    pub fn next(&mut self, depth: u32, format: &[u16], restart: Option<u32>) -> String {
        // The first unit says how many follow.
        let (count, rest) = format.split_first().unwrap_or((&0, &[]));
        let format = rest.get(..usize::from(*count)).unwrap_or(rest);
        // Real ones have a handful of characters.
        let format = format.get(..32).unwrap_or(format);
        if !format.contains(&HERE) {
            return text(format, 0);
        }
        let last = self.0.iter_mut().find(|(d, ..)| *d == depth);
        let n = match (&last, restart) {
            (_, Some(n)) => n,
            (Some((_, f, n)), None) if f == format => n.saturating_add(1),
            _ => 1,
        };
        match last {
            Some(l) => *l = (depth, format.to_vec(), n),
            None => self.0.push((depth, format.to_vec(), n)),
        }
        text(format, n)
    }
}

fn text(format: &[u16], n: u32) -> String {
    let mut out = String::new();
    let mut units = format.iter().copied();
    let mut plain = Vec::new();
    while let Some(u) = units.next() {
        if u == HERE {
            out.push_str(&String::from_utf16_lossy(&plain));
            plain.clear();
            out.push_str(&number(units.next().unwrap_or(0), n));
        } else {
            plain.push(u);
        }
    }
    out.push_str(&String::from_utf16_lossy(&plain));
    out
}

/// `n` written the way `code` says; in Arabic digits where the way isn't known or has no
/// sign for it.
fn number(code: u16, n: u32) -> String {
    let nth = |signs: &str| {
        let i = n.checked_sub(1)? as usize;
        signs.chars().nth(i).map(String::from)
    };
    let special = match code {
        1 => roman(n),
        2 => roman(n).map(|s| s.to_lowercase()),
        3 => letters(n),
        4 => letters(n).map(|s| s.to_lowercase()),
        5 => Some(format!("{n}{}", ordinal(n))),
        // Full-width digits.
        14 => Some(
            n.to_string()
                .bytes()
                .filter_map(|b| char::from_u32(0xFF10 + u32::from(b - b'0')))
                .collect(),
        ),
        10 | 11 | 35..=39 => chinese(n),
        12 => nth(
            "アイウエオカキクケコサシスセソタチツテトナニヌネノハヒフヘホマミムメモヤユヨラリルレロワヲン",
        ),
        13 => nth(
            "イロハニホヘトチリヌルヲワカヨタレソツネナラムウヰノオクヤマケフコエテアサキユメミシヱヒモセス",
        ),
        18 | 28 | 29 => nth("①②③④⑤⑥⑦⑧⑨⑩⑪⑫⑬⑭⑮⑯⑰⑱⑲⑳"),
        22 => Some(format!("{n:02}")),
        24 => nth("가나다라마바사아자차카타파하"),
        25 => nth("ㄱㄴㄷㄹㅁㅂㅅㅇㅈㅊㅋㅌㅍㅎ"),
        30 => nth("甲乙丙丁戊己庚辛壬癸"),
        31 => nth("子丑寅卯辰巳午未申酉戌亥"),
        _ => None,
    };
    special.unwrap_or_else(|| n.to_string())
}

fn roman(mut n: u32) -> Option<String> {
    if !(1..4000).contains(&n) {
        return None;
    }
    const SIGNS: [(u32, &str); 13] = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut out = String::new();
    for (value, sign) in SIGNS {
        while n >= value {
            out.push_str(sign);
            n -= value;
        }
    }
    Some(out)
}

/// A to Z, then AA, BB and so on.
fn letters(n: u32) -> Option<String> {
    let i = n.checked_sub(1).filter(|i| *i < 26 * 30)?;
    let letter = char::from(b'A' + (i % 26) as u8);
    Some(String::from(letter).repeat((i / 26 + 1) as usize))
}

fn ordinal(n: u32) -> &'static str {
    match (n % 100, n % 10) {
        (11..=13, _) => "th",
        (_, 1) => "st",
        (_, 2) => "nd",
        (_, 3) => "rd",
        _ => "th",
    }
}

/// Counting in Chinese characters up to 9999.
fn chinese(n: u32) -> Option<String> {
    if !(1..10_000).contains(&n) {
        return None;
    }
    let digits: Vec<char> = "〇一二三四五六七八九".chars().collect();
    let mut out = String::new();
    let mut gap = false;
    for (unit, sign) in [(1000, "千"), (100, "百"), (10, "十"), (1, "")] {
        let d = n / unit % 10;
        if d == 0 {
            gap = !out.is_empty();
            continue;
        }
        if std::mem::take(&mut gap) {
            out.push('〇');
        }
        // Ten to nineteen start with the ten.
        if !(unit == 10 && d == 1 && out.is_empty()) {
            out.extend(digits.get(d as usize));
        }
        out.push_str(sign);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn format(s: &str, code: u16) -> Vec<u16> {
        let units = s.encode_utf16();
        let mut f: Vec<u16> = units
            .flat_map(|u| {
                if u == u16::from(b'#') {
                    vec![HERE, code]
                } else {
                    vec![u]
                }
            })
            .collect();
        f.insert(0, f.len() as u16);
        f
    }

    #[test]
    fn numbers_as_written() {
        let table = [
            (0, 7, "7"),
            (1, 1994, "MCMXCIV"),
            (2, 4, "iv"),
            (3, 27, "AA"),
            (4, 26, "z"),
            (5, 112, "112th"),
            (5, 23, "23rd"),
            (14, 10, "１０"),
            (22, 3, "03"),
            (18, 3, "③"),
            (18, 99, "99"),
            (39, 12, "十二"),
            (39, 305, "三百〇五"),
            (39, 1010, "一千〇一十"),
            (200, 5, "5"),
        ];
        for (code, n, want) in table {
            assert_eq!(number(code, n), want, "{code} {n}");
        }
        for code in 0..100 {
            number(code, 0);
            number(code, u32::MAX);
        }
    }

    #[test]
    fn lists_count_on_until_something_ends_them() {
        let mut l = Lists::default();
        let dot = format("#.", 0);
        let bracket = format("(#)", 4);
        assert_eq!(l.next(1, &dot, None), "1.");
        assert_eq!(l.next(1, &dot, None), "2.");
        assert_eq!(l.next(2, &bracket, None), "(a)");
        assert_eq!(l.next(2, &bracket, None), "(b)");
        l.reach(1);
        assert_eq!(l.next(1, &dot, None), "3.");
        assert_eq!(l.next(2, &bracket, None), "(a)");
        assert_eq!(l.next(1, &dot, Some(10)), "10.");
        assert_eq!(l.next(1, &dot, None), "11.");
        assert_eq!(l.next(1, &bracket, None), "(a)");
        assert_eq!(l.next(1, &format("\u{2022}", 0), None), "\u{2022}");
        assert_eq!(l.next(1, &bracket, None), "(b)");
        assert_eq!(l.next(1, &[], None), "");
        assert_eq!(l.next(1, &[9, HERE], None), "1");
    }
}
