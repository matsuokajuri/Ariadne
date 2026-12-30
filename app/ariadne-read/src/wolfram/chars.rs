//! 命名字符：`\[Alpha]` 一类的写法，和 Mathematica 放在私有区里的字符，换成通用的字符。

use std::collections::HashMap;
use std::sync::LazyLock;

use icu_normalizer::ComposingNormalizerBorrowed;

/// 每行一个：名字、字符。
static NAMED: LazyLock<HashMap<&str, &str>> = LazyLock::new(|| {
    let lines = include_str!("names.txt").lines();
    lines.filter_map(|l| l.split_once(' ')).collect()
});

/// 空白的、看不见的。
fn blank(name: &str) -> Option<&'static str> {
    Some(match name {
        "NewLine" | "IndentingNewLine" | "LineSeparator" | "ParagraphSeparator" | "RawReturn" => {
            "\n"
        }
        "RawTab" => "\t",
        "RawSpace" | "LetterSpace" => " ",
        "NonBreakingSpace" => "\u{a0}",
        "ThickSpace" => "\u{2005}",
        "MediumSpace" => "\u{205f}",
        "ThinSpace" => "\u{2009}",
        "VeryThinSpace" => "\u{200a}",
        "DiscretionaryHyphen" => "\u{ad}",
        "AutoSpace" | "NoBreak" | "AlignmentMarker" | "Null" | "AutoPlaceholder"
        | "AutoOperand" | "AutoLeftMatch" | "AutoRightMatch" | "EntityStart" | "EntityEnd"
        | "ErrorIndicator" | "AliasDelimiter" | "AliasIndicator" | "ImplicitPlus" => "",
        n if n.starts_with("Invisible")
            || n.starts_with("Negative") && n.ends_with("Space")
            || n.starts_with("Discretionary") =>
        {
            ""
        }
        _ => return None,
    })
}

/// `name` 是哪个字符。
pub fn named(name: &str) -> Option<String> {
    if let Some(s) = blank(name).or_else(|| NAMED.get(name).copied()) {
        return Some(s.to_owned());
    }
    // 几套花体字母、数字。
    for (family, small, capital, zero) in [
        ("DoubleStruck", 0x1d552, 0x1d538, 0x1d7d8),
        ("Script", 0x1d4b6, 0x1d49c, 0x30),
        ("Gothic", 0x1d51e, 0x1d504, 0x30),
        ("Formal", 0x61, 0x41, 0x30),
    ] {
        let Some(rest) = name.strip_prefix(family) else {
            continue;
        };
        let (rest, from) = match rest.strip_prefix("Capital") {
            Some(r) => (r, capital),
            None => (rest, small),
        };
        if let &[c @ b'A'..=b'Z'] = rest.as_bytes() {
            return Some(math_letter(from, u32::from(c - b'A')));
        }
        const DIGITS: [&str; 10] = [
            "Zero", "One", "Two", "Three", "Four", "Five", "Six", "Seven", "Eight", "Nine",
        ];
        if let Some(n) = DIGITS.iter().position(|d| *d == rest) {
            return char::from_u32(zero + n as u32).map(String::from);
        }
        // 希腊字母也有一套。
        return named(name.strip_prefix(family)?);
    }
    // 带音调的字母：`EAcute`、`CapitalNTilde`。
    let (rest, big) = match name.strip_prefix("Capital") {
        Some(r) => (r, true),
        None => (name, false),
    };
    let letter = rest.chars().next().filter(char::is_ascii_uppercase)?;
    let mark = match &rest[1..] {
        "Grave" => '\u{300}',
        "Acute" => '\u{301}',
        "Hat" => '\u{302}',
        "Tilde" => '\u{303}',
        "Bar" => '\u{304}',
        "Cup" => '\u{306}',
        "DoubleDot" => '\u{308}',
        "Ring" => '\u{30a}',
        "DoubleAcute" => '\u{30b}',
        "Hacek" => '\u{30c}',
        "Cedilla" => '\u{327}',
        _ => return None,
    };
    let letter = if big {
        letter
    } else {
        letter.to_ascii_lowercase()
    };
    let both = String::from_iter([letter, mark]);
    Some(
        ComposingNormalizerBorrowed::new_nfc()
            .normalize(&both)
            .into_owned(),
    )
}

/// 数学字母表里从 `from` 起的第 `n` 个；早先就有的几个另有位置。
fn math_letter(from: u32, n: u32) -> String {
    let c = match from + n {
        0x1d4ba => 0x212f,
        0x1d4bc => 0x210a,
        0x1d4c4 => 0x2134,
        0x1d49d => 0x212c,
        0x1d4a0 => 0x2130,
        0x1d4a1 => 0x2131,
        0x1d4a3 => 0x210b,
        0x1d4a4 => 0x2110,
        0x1d4a7 => 0x2112,
        0x1d4a8 => 0x2133,
        0x1d4ad => 0x211b,
        0x1d53a => 0x2102,
        0x1d53f => 0x210d,
        0x1d545 => 0x2115,
        0x1d547 => 0x2119,
        0x1d548 => 0x211a,
        0x1d549 => 0x211d,
        0x1d551 => 0x2124,
        0x1d506 => 0x212d,
        0x1d50b => 0x210c,
        0x1d50c => 0x2111,
        0x1d515 => 0x211c,
        0x1d51d => 0x2128,
        c => c,
    };
    char::from_u32(c).map(String::from).unwrap_or_default()
}

/// 私有区里的字符。
fn private(c: u32) -> Option<String> {
    let family = |first: u32, from: u32| Some(math_letter(from, c - first));
    match c {
        0xf6b2..=0xf6cb => return family(0xf6b2, 0x1d4b6),
        0xf770..=0xf789 => return family(0xf770, 0x1d49c),
        0xf6e6..=0xf6ff => return family(0xf6e6, 0x1d552),
        0xf7a4..=0xf7bd => return family(0xf7a4, 0x1d538),
        0xf6cc..=0xf6e5 => return family(0xf6cc, 0x1d51e),
        0xf78a..=0xf7a3 => return family(0xf78a, 0x1d504),
        0xf800..=0xf819 => return family(0xf800, 0x61),
        0xf81a..=0xf833 => return family(0xf81a, 0x41),
        0xf7db..=0xf7e4 => return family(0xf7db, 0x1d7d8),
        0xf7f0..=0xf7f9 => return family(0xf7f0, 0x30),
        _ => {}
    }
    let name = match c {
        0xf522 => "Rule",
        0xf51f => "RuleDelayed",
        0xf113 => "LeftAssociation",
        0xf114 => "RightAssociation",
        0xf4a1 => "Function",
        0xf431 => "Equal",
        0xf7d9 => "LongEqual",
        0xf523 => "Implies",
        0xf3d4 => "UndirectedEdge",
        0xf3d5 => "DirectedEdge",
        0xf3c7 => "Transpose",
        0xf3c8 => "Conjugate",
        0xf3c9 => "ConjugateTranspose",
        0xf3ce => "HermitianConjugate",
        0xf361 => "Piecewise",
        0xf74d => "ExponentialE",
        0xf74e => "ImaginaryI",
        0xf74f => "ImaginaryJ",
        0xf74c => "DifferentialD",
        0xf74b => "CapitalDifferentialD",
        0xf74a => "DoubledGamma",
        0xf749 => "DoubledPi",
        0xf7da => "ConstantC",
        0xf700 | 0xf731 => "DotlessJ",
        0xf730 => "DotlessI",
        0xf3d0 => "VerticalBar",
        0xf3d1 => "NotVerticalBar",
        0xf432 => "VerticalSeparator",
        0xf3b1 => "Continuation",
        0xf3ba => "SpanFromLeft",
        0xf3bb => "SpanFromAbove",
        0xf3bc => "SpanFromBoth",
        0xf528 => "Placeholder",
        0xf527 => "SelectionPlaceholder",
        0xf724 => "NumberSign",
        0xf758 => "TripleDot",
        0xf520 => "Square",
        0xf752 => "GraySquare",
        0xf753 => "GrayCircle",
        0xf750 => "FilledSmallCircle",
        0xf751 => "DottedSquare",
        0xf603 => "LeftBracketingBar",
        0xf604 => "RightBracketingBar",
        0xf605 => "LeftDoubleBracketingBar",
        0xf606 => "RightDoubleBracketingBar",
        0xf761 => "LeftSkeleton",
        0xf762 => "RightSkeleton",
        0xf525 => "ShortRightArrow",
        0xf526 => "ShortLeftArrow",
        0xf52a => "ShortUpArrow",
        0xf52b => "ShortDownArrow",
        0xf4a0 => "Cross",
        0xf3da => "TensorProduct",
        0xf3db => "TensorWedge",
        0xf3de => "PermutationProduct",
        0xf3d3 => "Conditioned",
        0xf3d2 => "Distributed",
        0xf4a3 => "DiscreteShift",
        0xf4a4 => "DiscreteRatio",
        0xf4a2 => "Xnor",
        0xf766 => "ReturnKey",
        0xf7d4 => "EnterKey",
        0xf769 => "EscapeKey",
        0xf763 => "ControlKey",
        0xf76a => "CommandKey",
        0xf7d1 => "AltKey",
        0xf7d2 => "OptionKey",
        0xf7d0 => "DeleteKey",
        0xf7be => "TabKey",
        0xf7bf => "SpaceKey",
        0xf3b2 => "RoundSpaceIndicator",
        0xf754 => "LetterSpace",
        0xf720 => "Wolf",
        0xf721 => "FreakedSmiley",
        0xf722 => "NeutralSmiley",
        0xf723 => "LightBulb",
        0xf725 => "WarningSign",
        0xf76e | 0xf76f => "NewLine",
        0xf360 | 0xf39e..=0xf3b9 | 0xf380..=0xf384 | 0xf760..=0xf76d => "NoBreak",
        _ => return None,
    };
    named(name)
}

fn numbered(c: u32) -> String {
    private(c).unwrap_or_else(|| char::from_u32(c).map(String::from).unwrap_or_default())
}

/// 直接写在文件里的私有区字符换掉。
pub fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\u{e000}'..='\u{f8ff}' => out += &numbered(c as u32),
            c => out.push(c),
        }
    }
    out
}

/// 反斜杠后面的写法：是什么字、占几个字节。不认识的名字照原样。
pub fn escape(s: &str) -> Option<(String, usize)> {
    let b = s.as_bytes();
    let hex = |from: usize, n: usize| {
        let digits = s.get(from..from + n)?;
        Some((numbered(u32::from_str_radix(digits, 16).ok()?), from + n))
    };
    let one = |c: char| Some((c.to_string(), 1));
    match *b.first()? {
        b'[' => {
            let end = s.find(']').filter(|e| *e < 60)?;
            let name = &s[1..end];
            Some((
                named(name).unwrap_or_else(|| format!("\\[{name}]")),
                end + 1,
            ))
        }
        b':' => hex(1, 4),
        b'.' => hex(1, 2),
        b'|' => hex(1, 6),
        b'0'..=b'7' if b.len() >= 3 && b[1..3].iter().all(|c| matches!(c, b'0'..=b'7')) => {
            let v = u32::from_str_radix(&s[..3], 8).ok()?;
            Some((numbered(v), 3))
        }
        b'n' => one('\n'),
        b't' => one('\t'),
        b'r' => one('\n'),
        b'b' | b'f' => Some((String::new(), 1)),
        // `\!\(…\)` 在字符串里：解释成盒子，记号不留。
        b'!' => Some((String::new(), 1)),
        _ => {
            let c = s.chars().next()?;
            Some((c.to_string(), c.len_utf8()))
        }
    }
}
