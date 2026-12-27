//! 文件没说自己是哪国文字的时候按哪国的看：跟着界面的语言。
//!
//! 同一个汉字在中国大陆、台湾、日本、韩国写法不一样，老文件的编码也各用各的。
//! 界面不是这几种语言的，按简体中文。

use encoding_rs::Encoding;

/// 一个地方的习惯。
pub struct Home {
    /// 语言标签，和界面的语言一致。
    pub tag: &'static str,
    /// Word 里没写字体的正文用的，像宋体、明朝。
    pub serif: &'static str,
    /// 其余地方用的，前面的没装就用后面的。
    pub sans: &'static [&'static str],
    /// 同上，CSS 的写法；最后几个是给扩展区的生僻字和“㍿”这类符号的。
    pub css: &'static str,
    /// 电子书的：衬线字体。
    pub book: &'static str,
    /// 没有 BOM 的老文件用的编码。
    pub charset: &'static Encoding,
    /// 电子书自己的字体之后依次试这些，也包括扩展区的字体。
    pub fallback: &'static [&'static str],
}

static HOMES: [Home; 4] = [
    Home {
        tag: "zh-CN",
        serif: "SimSun",
        sans: &["Microsoft YaHei", "SimSun", "Microsoft JhengHei"],
        css: "\"Microsoft YaHei\", \"DengXian\", \"SimSun\", \"Yu Gothic\", \"SimSun-ExtB\", \"SimSun-ExtG\", \"MingLiU-ExtB\", \"Segoe UI Symbol\"",
        book: "'Microsoft YaHei'",
        charset: encoding_rs::GBK,
        fallback: &[
            "Microsoft YaHei",
            "Malgun Gothic",
            "Yu Gothic",
            "SimSun-ExtB",
            "SimSun-ExtG",
            "MingLiU-ExtB",
            "Segoe UI Symbol",
            "Segoe UI Emoji",
        ],
    },
    Home {
        tag: "zh-TW",
        serif: "PMingLiU",
        sans: &["Microsoft JhengHei", "Microsoft YaHei", "SimSun"],
        css: "\"Microsoft JhengHei\", \"Microsoft YaHei\", \"SimSun\", \"Yu Gothic\", \"SimSun-ExtB\", \"SimSun-ExtG\", \"MingLiU-ExtB\", \"Segoe UI Symbol\"",
        book: "'Microsoft JhengHei','Microsoft YaHei'",
        charset: encoding_rs::BIG5,
        fallback: &[
            "Microsoft JhengHei",
            "Microsoft YaHei",
            "Malgun Gothic",
            "Yu Gothic",
            "SimSun-ExtB",
            "SimSun-ExtG",
            "MingLiU-ExtB",
            "Segoe UI Symbol",
            "Segoe UI Emoji",
        ],
    },
    Home {
        tag: "ja",
        serif: "MS Mincho",
        sans: &["Yu Gothic", "Meiryo", "Microsoft YaHei"],
        css: "\"Yu Gothic\", \"Meiryo\", \"Microsoft YaHei\", \"SimSun-ExtB\", \"SimSun-ExtG\", \"MingLiU-ExtB\", \"Segoe UI Symbol\"",
        book: "'Yu Mincho','Noto Serif JP','Yu Gothic','Microsoft YaHei'",
        charset: encoding_rs::SHIFT_JIS,
        fallback: &[
            "Yu Gothic",
            "Meiryo",
            "Microsoft YaHei",
            "Malgun Gothic",
            "SimSun-ExtB",
            "SimSun-ExtG",
            "MingLiU-ExtB",
            "Segoe UI Symbol",
            "Segoe UI Emoji",
        ],
    },
    Home {
        tag: "ko",
        serif: "Batang",
        sans: &["Malgun Gothic", "Microsoft YaHei", "SimSun"],
        css: "\"Malgun Gothic\", \"Microsoft YaHei\", \"SimSun\", \"Yu Gothic\", \"SimSun-ExtB\", \"SimSun-ExtG\", \"MingLiU-ExtB\", \"Segoe UI Symbol\"",
        book: "'Malgun Gothic','Microsoft YaHei'",
        charset: encoding_rs::EUC_KR,
        fallback: &[
            "Malgun Gothic",
            "Microsoft YaHei",
            "Yu Gothic",
            "SimSun-ExtB",
            "SimSun-ExtG",
            "MingLiU-ExtB",
            "Segoe UI Symbol",
            "Segoe UI Emoji",
        ],
    },
];

/// 现在按哪里的习惯。
pub fn home() -> &'static Home {
    of(ariadne_lang::current().tag)
}

fn of(tag: &str) -> &'static Home {
    HOMES.iter().find(|h| h.tag == tag).unwrap_or(&HOMES[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_place_is_a_language_of_the_interface() {
        for h in &HOMES {
            assert!(ariadne_lang::by_tag(h.tag).is_some(), "{}", h.tag);
            // CSS 的写法和名单头一个是同一个字体。
            assert!(
                h.css.starts_with(&format!("\"{}\"", h.sans[0])),
                "{}",
                h.tag
            );
        }
        assert_eq!(of("ja").charset, encoding_rs::SHIFT_JIS);
        assert_eq!(of("de").tag, "zh-CN");
    }
}
