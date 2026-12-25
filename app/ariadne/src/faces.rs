//! 歌词和字幕用哪个字体：看内容是哪种语言，不看界面。
//!
//! 界面字体里缺的字，系统会一个个换成别的字体。日文界面里放中文歌，“觉”“飞”这样的简体字就和
//! 旁边的字粗细不一。所以按整个文件认出是哪种文字，一行字从头到尾用同一个字体。

use encoding_rs::{BIG5, Encoding, SHIFT_JIS};

const SIMPLIFIED: &str = "Microsoft YaHei UI";
const TRADITIONAL: &str = "Microsoft JhengHei UI";
const JAPANESE: &str = "Yu Gothic UI";
const KOREAN: &str = "Malgun Gothic";

/// 一个文件里的汉字该用的字体；空的就是用界面的字体。
#[derive(Clone, Copy, Debug, Default)]
pub struct Faces {
    han: &'static str,
}

impl Faces {
    pub fn of<'a>(lines: impl IntoIterator<Item = &'a str>) -> Faces {
        Faces::seen_from(ariadne_lang::current().font, lines)
    }

    fn seen_from<'a>(ui: &str, lines: impl IntoIterator<Item = &'a str>) -> Faces {
        let (mut japanese, mut chinese) = (false, String::new());
        for l in lines {
            if l.chars().any(kana) {
                japanese = true;
            } else if !l.chars().any(hangul) && !holds(SHIFT_JIS, l) {
                // 没有假名，又有日文里没有的字。
                chinese.extend(l.chars().filter(|c| han(*c)));
            }
        }
        let han = if chinese.is_empty() {
            if japanese { JAPANESE } else { "" }
        } else if holds(BIG5, &chinese) {
            TRADITIONAL
        } else {
            SIMPLIFIED
        };
        // 雅黑里简体、繁体都有，用惯它的人看繁体也是它。
        let same = han == TRADITIONAL && ui == SIMPLIFIED;
        Faces {
            han: if same { "" } else { han },
        }
    }

    /// 这一行用的字体。
    pub fn line(self, text: &str) -> &'static str {
        if text.chars().any(kana) {
            JAPANESE
        } else if text.chars().any(hangul) {
            KOREAN
        } else if text.chars().any(han) {
            self.han
        } else {
            ""
        }
    }
}

/// `text` 里的汉字，这种编码是不是都有。
fn holds(e: &'static Encoding, text: &str) -> bool {
    let all: String = text.chars().filter(|c| han(*c)).collect();
    !e.encode(&all).2
}

fn han(c: char) -> bool {
    matches!(u32::from(c), 0x3400..=0x9FFF | 0xF900..=0xFAFF | 0x2_0000..=0x3_FFFF)
}

fn kana(c: char) -> bool {
    // 中点和长音符中文里也有人用。
    matches!(u32::from(c), 0x3041..=0x3096 | 0x30A1..=0x30FA)
}

fn hangul(c: char) -> bool {
    matches!(u32::from(c), 0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7AF)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_line_never_mixes_faces() {
        let in_japanese = |l: &[&str]| Faces::seen_from(JAPANESE, l.iter().copied());
        // 第二句里没有简体字，也和第一句一个字体。
        let song = in_japanese(&["不觉江天一色无纤尘", "春江花月夜", "La la la"]);
        assert_eq!(song.line("春江花月夜"), SIMPLIFIED);
        assert_eq!(song.line("La la la"), "");
        let old = in_japanese(&["妳說的話", "天空"]);
        assert_eq!(old.line("天空"), TRADITIONAL);
        // 日文歌连着中文翻译：各用各的。
        let both = in_japanese(&["さくら", "樱花", "桜"]);
        assert_eq!(both.line("さくら"), JAPANESE);
        assert_eq!(both.line("樱花"), SIMPLIFIED);
    }

    #[test]
    fn other_languages_follow_their_own() {
        let f = |ui, l: &[&str]| Faces::seen_from(ui, l.iter().copied());
        assert_eq!(
            f(SIMPLIFIED, &["夜に駆ける", "東京"]).line("東京"),
            JAPANESE
        );
        assert_eq!(f(SIMPLIFIED, &["妳說的話"]).line("妳說的話"), "");
        assert_eq!(f(SIMPLIFIED, &["사랑"]).line("사랑"), KOREAN);
        // 分不出是中文还是日文，用界面的。
        assert_eq!(f(JAPANESE, &["春江花月夜"]).line("春江花月夜"), "");
    }
}
