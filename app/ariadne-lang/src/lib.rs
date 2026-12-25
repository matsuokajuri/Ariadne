//! 多语言。代码里写中文原文，译文在 `locales/` 下，每种语言一个 PO 文件。
//!
//! - `t!("打开文件")` 得到译文；
//! - `tf!("第 {n} 页", n)` 得到译文并填好数值；
//! - 同一句原文在不同场合译法不同时，前面加上场合：`t!("粗细", "中")`；
//! - `key!("打开文件")` 只登记原文，用在 `const` 表里，显示时再用 [`Key::text`] 取译文；
//! - 表里不用翻译的（`MIDI`、`10%`）写成 `Key("MIDI")`。
//!
//! 译文里可以写 `{n|one page|# pages}`：按 `n` 选一种说法，`#` 是这个数。
//! 有几种说法、怎么选，由 [`Lang::plural`] 决定。

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

/// 译文。没有译文时就是原文。
#[macro_export]
macro_rules! t {
    ($($text:literal),+) => {
        $crate::key!($($text),+).text()
    };
}

/// 登记一句原文，得到用来取译文的 [`Key`]。
#[macro_export]
macro_rules! key {
    ($text:literal) => {
        $crate::Key($text)
    };
    ($place:literal, $text:literal) => {
        $crate::Key(::std::concat!($place, "\u{4}", $text))
    };
}

/// 译文，并填入数值。写法和 `format!` 一样，但占位符必须有名字，也不能带格式。
#[macro_export]
macro_rules! tf {
    (@value $name:ident) => { $name };
    (@value $name:ident $value:expr) => { $value };
    ($text:literal $(, $name:ident $(= $value:expr)?)+ $(,)?) => {{
        // 从不执行，只为让编译器核对原文里的占位符。
        if false {
            let _ = ::std::format!($text $(, $name = $crate::tf!(@value $name $($value)?))+);
        }
        $crate::fill(
            $crate::key!($text).text(),
            &[$((
                ::std::stringify!($name),
                &$crate::tf!(@value $name $($value)?) as &dyn ::std::fmt::Display,
            )),+],
        )
    }};
}

/// 一句原文，前面可能带着场合。它不是字符串，忘了取译文就通不过编译。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key(pub &'static str);

impl Key {
    pub fn text(self) -> &'static str {
        known(self.0).unwrap_or_else(|| source(self.0))
    }

    pub const fn is_empty(self) -> bool {
        self.0.is_empty()
    }
}

/// 一种语言怎样区分单复数。
pub struct Plural {
    pub forms: usize,
    /// 得到第几种说法，从 0 数起。
    pub pick: fn(u64) -> usize,
}

/// 不区分。
const SAME: Plural = Plural {
    forms: 1,
    pick: |_| 0,
};
/// 1，其他。
const ONE: Plural = Plural {
    forms: 2,
    pick: |n| usize::from(n != 1),
};
/// 0 和 1，其他。
const UP_TO_ONE: Plural = Plural {
    forms: 2,
    pick: |n| usize::from(n > 1),
};
/// 末位是 1，末位是 2 到 4，其他。十几都算其他。
const EAST_SLAVIC: Plural = Plural {
    forms: 3,
    pick: |n| match (n % 10, n % 100) {
        (1, r) if r != 11 => 0,
        (2..=4, r) if !(12..=14).contains(&r) => 1,
        _ => 2,
    },
};
/// 1，末位是 2 到 4，其他。
const POLISH: Plural = Plural {
    forms: 3,
    pick: |n| match (n % 10, n % 100) {
        _ if n == 1 => 0,
        (2..=4, r) if !(12..=14).contains(&r) => 1,
        _ => 2,
    },
};
/// 1，2，末两位是 3 到 10，末两位是 11 到 99，其他。
const ARABIC: Plural = Plural {
    forms: 5,
    pick: |n| match (n, n % 100) {
        (1, _) => 0,
        (2, _) => 1,
        (_, 3..=10) => 2,
        (_, 11..=99) => 3,
        _ => 4,
    },
};

pub struct Lang {
    /// 存在设置里的名字，也是译文的文件名。
    pub tag: &'static str,
    /// 用它自己写的名字。
    pub name: &'static str,
    pub po: &'static str,
    pub plural: Plural,
    /// 界面字体，都是 Windows 自带的。
    pub font: &'static str,
    /// 从右往左写。
    pub rtl: bool,
}

macro_rules! lang {
    ($tag:literal, $name:literal, $plural:expr) => {
        lang!($tag, $name, $plural, "Segoe UI")
    };
    ($tag:literal, $name:literal, $plural:expr, $font:literal) => {
        Lang {
            tag: $tag,
            name: $name,
            po: include_str!(concat!("../locales/", $tag, ".po")),
            plural: $plural,
            font: $font,
            rtl: false,
        }
    };
}

/// 第一种是原文。加一种语言，就是在这里加一行，再加一个译文文件。
pub static ALL: [Lang; 20] = [
    Lang {
        tag: "zh-CN",
        name: "简体中文",
        po: "",
        plural: SAME,
        font: "Microsoft YaHei UI",
        rtl: false,
    },
    lang!("zh-TW", "繁體中文", SAME, "Microsoft JhengHei UI"),
    lang!("en", "English", ONE),
    lang!("ja", "日本語", SAME, "Yu Gothic UI"),
    lang!("ko", "한국어", SAME, "Malgun Gothic"),
    lang!("de", "Deutsch", ONE),
    lang!("es", "Español", ONE),
    lang!("fr", "Français", UP_TO_ONE),
    lang!("it", "Italiano", ONE),
    lang!("pt-BR", "Português (Brasil)", UP_TO_ONE),
    lang!("pl", "Polski", POLISH),
    lang!("ru", "Русский", EAST_SLAVIC),
    lang!("uk", "Українська", EAST_SLAVIC),
    lang!("tr", "Türkçe", ONE),
    lang!("vi", "Tiếng Việt", SAME),
    lang!("id", "Bahasa Indonesia", SAME),
    lang!("th", "ไทย", SAME, "Leelawadee UI"),
    lang!("hi", "हिन्दी", UP_TO_ONE, "Nirmala UI"),
    lang!("bn", "বাংলা", UP_TO_ONE, "Nirmala UI"),
    Lang {
        rtl: true,
        ..lang!("ar", "العربية", ARABIC)
    },
];

static CURRENT: AtomicUsize = AtomicUsize::new(0);

pub fn current() -> &'static Lang {
    &ALL[index()]
}

/// 现在是 [`ALL`] 里的第几种。
pub fn index() -> usize {
    CURRENT.load(Ordering::Relaxed)
}

/// 换一种语言，返回是否真的变了。已经生成的文字不会跟着变，要重新生成。
pub fn set(lang: &'static Lang) -> bool {
    let index = ALL.iter().position(|l| std::ptr::eq(l, lang)).unwrap_or(0);
    CURRENT.swap(index, Ordering::Relaxed) != index
}

/// 按存下的名字找语言。
pub fn by_tag(tag: &str) -> Option<&'static Lang> {
    ALL.iter().find(|l| l.tag == tag)
}

/// Windows 的显示语言。用户排在前面的都不支持时用英文。
pub fn system() -> &'static Lang {
    sys_locale::get_locales()
        .find_map(|n| closest(&n))
        .or_else(|| by_tag("en"))
        .unwrap_or(&ALL[0])
}

/// `de-AT` 用德语，`zh-Hant-HK` 用繁体中文。
fn closest(name: &str) -> Option<&'static Lang> {
    let mut parts = name.split('-');
    let main = parts.next()?.to_ascii_lowercase();
    if main == "zh" {
        let old = parts.any(|p| {
            ["hant", "tw", "hk", "mo"]
                .iter()
                .any(|o| p.eq_ignore_ascii_case(o))
        });
        return by_tag(if old { "zh-TW" } else { "zh-CN" });
    }
    ALL.iter().find(|l| l.tag.split('-').next() == Some(&main))
}

type Table = HashMap<String, &'static str>;

fn table(index: usize) -> &'static Table {
    static TABLES: [OnceLock<Table>; ALL.len()] = [const { OnceLock::new() }; ALL.len()];
    TABLES[index].get_or_init(|| {
        let entries = entries(ALL[index].po).into_iter();
        // 译文要一直用到程序结束，每种语言只读一次。
        entries
            .filter(|(key, text)| !key.is_empty() && !text.is_empty())
            .map(|(key, text)| (key, &*text.leak()))
            .collect()
    })
}

fn known(key: &str) -> Option<&'static str> {
    let index = index();
    (index > 0).then(|| table(index).get(key).copied())?
}

/// 界面文件里的文字，写法同 [`Key`]。
pub fn look(key: &str) -> &str {
    known(key).unwrap_or_else(|| source(key))
}

/// 去掉前面说明场合的部分。
pub fn source(key: &str) -> &str {
    key.split_once('\u{4}').map_or(key, |(_, text)| text)
}

/// 读出 PO 文件的全部条目：原文（有场合时是“场合、U+0004、原文”）和译文。
pub fn entries(po: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut place = None;
    let mut into = "";
    for line in po.lines() {
        let line = line.trim();
        let (word, rest) = match line.find('"') {
            Some(at) if !line.starts_with('#') => (line[..at].trim(), &line[at..]),
            _ => continue,
        };
        match word {
            "msgctxt" => place = Some(String::new()),
            "msgid" => {
                let place = place.take().map(|p| p + "\u{4}");
                out.push((place.unwrap_or_default(), String::new()));
            }
            _ => {}
        }
        if !word.is_empty() {
            into = word;
        }
        let text = unquote(rest);
        match (into, out.last_mut()) {
            ("msgctxt", _) => place.get_or_insert_default().push_str(&text),
            ("msgid", Some((key, _))) => key.push_str(&text),
            ("msgstr", Some((_, value))) => value.push_str(&text),
            _ => {}
        }
    }
    out
}

fn unquote(text: &str) -> String {
    let inner = text.trim().trim_start_matches('"');
    let inner = inner.strip_suffix('"').unwrap_or(inner);
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        out.push(match c {
            '\\' => match chars.next() {
                Some('n') => '\n',
                Some(other) => other,
                None => '\\',
            },
            c => c,
        });
    }
    out
}

/// [`tf!`] 的实现：换掉 `{名字}` 和 `{名字|说法|说法}`。
pub fn fill(template: &str, values: &[(&str, &dyn Display)]) -> String {
    fill_with(template, values, &current().plural)
}

/// 只有一个空的句子，不管它叫什么名字都填上。
pub fn fill_one(template: &str, value: &dyn Display) -> String {
    let name = template.split(['{', '}', '|']).nth(1).unwrap_or_default();
    fill(template, &[(name, value)])
}

pub fn fill_with(template: &str, values: &[(&str, &dyn Display)], plural: &Plural) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    while let Some(at) = rest.find('{') {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        let end = rest.find('}').unwrap_or(rest.len());
        let mut parts = rest[..end].split('|');
        rest = rest.get(end + 1..).unwrap_or_default();
        let name = parts.next().unwrap_or_default();
        let Some((_, value)) = values.iter().find(|(n, _)| *n == name) else {
            continue;
        };
        let forms: Vec<&str> = parts.collect();
        if forms.is_empty() {
            out.push_str(&apart(value));
            continue;
        }
        let shown = value.to_string();
        // 大的数可能带有千位分隔。
        let digits: String = shown.chars().filter(char::is_ascii_digit).collect();
        let form = (plural.pick)(digits.parse().unwrap_or(0)).min(forms.len() - 1);
        out.push_str(&forms[form].replace('#', &shown));
    }
    out.push_str(rest);
    out
}

/// 从右往左写的语言里，夹在句中的外文自成一段，不和前后的字打乱次序。数字本来就不会乱。
pub fn apart(piece: impl Display) -> String {
    apart_in(current(), piece.to_string())
}

fn apart_in(lang: &Lang, s: String) -> String {
    match lang.rtl && s.chars().any(|c| !c.is_ascii_digit() && !".,%".contains(c)) {
        true => format!("\u{2068}{s}\u{2069}"),
        false => s,
    }
}

/// 一行里并排的几样，中间用点隔开。
pub fn row<S: Display>(items: &[S], between: &str) -> String {
    let items: Vec<String> = items.iter().map(apart).collect();
    items.join(between)
}

/// 小数点和千位分隔写什么。
fn marks(lang: &Lang) -> (char, char) {
    match lang.tag {
        "de" | "es" | "it" | "pt-BR" | "tr" | "vi" | "id" => (',', '.'),
        // 用不换行的空格分隔。
        "fr" => (',', '\u{202f}'),
        "pl" | "ru" | "uk" => (',', '\u{a0}'),
        _ => ('.', ','),
    }
}

/// 写好的小数（`1.5`、`8.19 MB`）换成现在语言的小数点。
pub fn decimal(number: impl Display) -> String {
    decimal_in(current(), &number.to_string())
}

fn decimal_in(lang: &Lang, s: &str) -> String {
    match marks(lang).0 {
        '.' => s.to_owned(),
        point => s.replace('.', point.encode_utf8(&mut [0; 4])),
    }
}

/// 文件大小的单位，参数是 `B`、`KB`、`MB`、`GB`、`TB`。
pub fn unit(name: &'static str) -> &'static str {
    unit_in(current(), name)
}

fn unit_in(lang: &Lang, name: &'static str) -> &'static str {
    match (lang.tag, name) {
        ("fr", "B") => "o",
        ("fr", "KB") => "Ko",
        ("fr", "MB") => "Mo",
        ("fr", "GB") => "Go",
        ("fr", "TB") => "To",
        ("ru" | "uk", "B") => "Б",
        ("ru" | "uk", "KB") => "КБ",
        ("ru" | "uk", "MB") => "МБ",
        ("ru" | "uk", "GB") => "ГБ",
        ("ru" | "uk", "TB") => "ТБ",
        _ => name,
    }
}

/// 整数，每三位分隔开：`1,234,567`。
pub fn grouped(n: u64) -> String {
    grouped_in(current(), n)
}

fn grouped_in(lang: &Lang, n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(marks(lang).1);
        }
        out.push(c);
    }
    out
}

/// 几样东西并列。
pub fn list<S: AsRef<str>>(items: &[S]) -> String {
    let items: Vec<&str> = items.iter().map(AsRef::as_ref).collect();
    items.join(t!("列举", "、"))
}

/// 只列前三样，多了就说“等”。
pub fn some<S: AsRef<str>>(items: &[S]) -> String {
    match items {
        [a, b, c, _, ..] => tf!("{list} 等", list = list(&[a, b, c])),
        all => list(all),
    }
}

/// 几个短句连成一句。
pub fn clauses<S: AsRef<str>>(items: &[S]) -> String {
    let items: Vec<&str> = items.iter().map(AsRef::as_ref).collect();
    items.join(t!("分句", "，"))
}

/// 几句话接着说。
pub fn sentences<S: AsRef<str>>(items: &[S]) -> String {
    let items: Vec<&str> = items.iter().map(AsRef::as_ref).collect();
    items.join(t!("分句", "；"))
}

/// `名称：内容`
pub fn pair(label: impl Display, value: impl Display) -> String {
    tf!("{label}：{value}", label, value)
}

/// `名称（补充）`
pub fn aside(name: impl Display, note: impl Display) -> String {
    tf!("{name}（{note}）", name, note)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn po_files_are_read_with_contexts_and_escapes() {
        let po = r#"
# 说明
msgid ""
msgstr "Language: xx\n"

#: a.rs
msgid "一行"
msgstr "one \"line\""

msgctxt "场合"
msgid "一"
"行"
msgstr ""
"two\n"
"lines"

#, fuzzy
msgid "没译"
msgstr ""
"#;
        let read = entries(po);
        let pairs: Vec<_> = read.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        assert_eq!(
            pairs,
            [
                ("", "Language: xx\n"),
                ("一行", "one \"line\""),
                ("场合\u{4}一行", "two\nlines"),
                ("没译", ""),
            ]
        );
        assert_eq!(source("场合\u{4}一行"), "一行");
        assert_eq!(key!("场合", "一行"), Key("场合\u{4}一行"));
    }

    #[test]
    fn values_fill_the_blanks() {
        let fill = |text, n: &str, plural: &Plural| {
            fill_with(text, &[("n", &n), ("who", &"a{n}b")], plural)
        };
        assert_eq!(fill("{who}：{n} 次", "3", &SAME), "a{n}b：3 次");
        let english = "{n|once|# times} by {who}";
        assert_eq!(fill(english, "1", &ONE), "once by a{n}b");
        assert_eq!(fill(english, "1,200", &ONE), "1,200 times by a{n}b");
        assert_eq!(fill_one("第 {n} 页", &7), "第 7 页");
        assert_eq!(some(&["甲", "乙", "丙"]), "甲、乙、丙");
        assert_eq!(some(&["甲", "乙", "丙", "丁"]), "甲、乙、丙 等");
    }

    #[test]
    fn foreign_words_keep_their_order_in_arabic() {
        let ar = by_tag("ar").unwrap();
        assert_eq!(apart_in(ar, "PDF".into()), "\u{2068}PDF\u{2069}");
        assert_eq!(apart_in(ar, "12".into()), "12");
        assert_eq!(apart_in(by_tag("en").unwrap(), "PDF".into()), "PDF");
    }

    #[test]
    fn numbers_follow_each_language() {
        let of = |tag| by_tag(tag).unwrap();
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1_234_567), "1,234,567");
        assert_eq!(grouped_in(of("de"), 1_234_567), "1.234.567");
        assert_eq!(grouped_in(of("ru"), 12_345), "12\u{a0}345");
        assert_eq!(decimal(1.5), "1.5");
        assert_eq!(decimal_in(of("fr"), "8.19 MB"), "8,19 MB");
        assert_eq!(unit_in(of("fr"), "MB"), "Mo");
        assert_eq!(unit("MB"), "MB");
        // 分隔符换了，单复数照样选得对。
        let one = fill_with("{n|a|# b}", &[("n", &"1.234")], &ONE);
        assert_eq!(one, "1.234 b");
    }

    #[test]
    fn plural_forms_follow_each_language() {
        let forms = |p: &Plural, all: &[u64]| -> Vec<usize> {
            all.iter()
                .map(|&n| (p.pick)(n))
                .inspect(|&f| assert!(f < p.forms))
                .collect()
        };
        assert_eq!(forms(&ONE, &[0, 1, 2]), [1, 0, 1]);
        assert_eq!(forms(&UP_TO_ONE, &[0, 1, 2]), [0, 0, 1]);
        let slavic = [1, 2, 5, 11, 12, 21, 22, 112, 101];
        assert_eq!(forms(&EAST_SLAVIC, &slavic), [0, 1, 2, 2, 2, 0, 1, 2, 0]);
        assert_eq!(forms(&POLISH, &slavic), [0, 1, 2, 2, 2, 2, 1, 2, 2]);
        let arabic = [0, 1, 2, 3, 10, 11, 99, 100, 102, 103];
        assert_eq!(forms(&ARABIC, &arabic), [4, 0, 1, 2, 2, 3, 3, 4, 4, 2]);
    }

    #[test]
    fn the_closest_language_is_found() {
        let tag = |name| closest(name).map(|l| l.tag);
        assert_eq!(tag("de-AT"), Some("de"));
        assert_eq!(tag("pt-PT"), Some("pt-BR"));
        assert_eq!(tag("zh-Hant-HK"), Some("zh-TW"));
        assert_eq!(tag("zh-TW"), Some("zh-TW"));
        assert_eq!(tag("zh-Hans-SG"), Some("zh-CN"));
        assert_eq!(tag("id-ID"), Some("id"));
        assert_eq!(tag("sv-SE"), None);
        // 不管这台电脑用什么语言，都要得到一种。
        assert!(!system().name.is_empty());
    }
}
