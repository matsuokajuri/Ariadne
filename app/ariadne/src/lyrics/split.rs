//! 几个汉字、假名或谚文合写成一个词的，拆成一个个字，平分这个词的时间；拼音文字的词保持完整。
//! 照搬自 Lyriplume 的 `LyricWordSplitter`。

use unicode_segmentation::UnicodeSegmentation;

use super::Word;

/// 夹在里面的字母，唱几个的时间和唱一个字差不多。
const LETTERS: usize = 3;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// 单独唱的：汉字、假名、谚文。
    Character,
    /// 把前面一个字拖长。
    Prolonged,
    /// 自己不占时间：小假名、标点、空格。
    Attached,
    /// 词的一部分，整个词一起动。
    Letter,
}

fn kind(c: char) -> Kind {
    match c {
        'ー' | 'ｰ' | '〜' | '～' => Kind::Prolonged,
        // 促音单独占一拍，不算在里面。
        'ぁ' | 'ぃ' | 'ぅ' | 'ぇ' | 'ぉ' | 'ゃ' | 'ゅ' | 'ょ' | 'ゎ' | 'ァ' | 'ィ' | 'ゥ'
        | 'ェ' | 'ォ' | 'ャ' | 'ュ' | 'ョ' | 'ヮ' | 'ｧ' | 'ｨ' | 'ｩ' | 'ｪ' | 'ｫ' | 'ｬ' | 'ｭ'
        | 'ｮ' => Kind::Attached,
        '々'..='〇'
        | '\u{3041}'..='\u{3096}'
        | '\u{30A1}'..='\u{30FA}'
        | '\u{31F0}'..='\u{31FF}'
        | '\u{FF66}'..='\u{FF9D}'
        | '\u{3400}'..='\u{4DBF}'
        | '\u{4E00}'..='\u{9FFF}'
        | '\u{F900}'..='\u{FAFF}'
        | '\u{20000}'..='\u{3FFFF}'
        | '\u{AC00}'..='\u{D7A3}' => Kind::Character,
        c if c.is_alphanumeric() => Kind::Letter,
        _ => Kind::Attached,
    }
}

/// 这个词拆成哪几段：从哪到哪，各占几份时间。没有要拆的是空的。
fn cut(text: &str, word: &Word) -> Vec<(usize, usize, usize)> {
    let mut parts: Vec<(usize, usize, usize)> = Vec::new();
    let mut letters = 0;
    let mut any = false;
    for (i, g) in text[word.range.clone()].grapheme_indices(true) {
        let (from, to) = (word.range.start + i, word.range.start + i + g.len());
        let k = g.chars().next().map_or(Kind::Attached, kind);
        any |= k == Kind::Character;
        let on = k == Kind::Letter && letters > 0;
        letters = if k == Kind::Letter { letters + 1 } else { 0 };
        let one = parts.len() == 1;
        match parts.last_mut() {
            Some(p) if on || matches!(k, Kind::Attached | Kind::Prolonged) => {
                p.1 = to;
                p.2 += usize::from(k == Kind::Prolonged || on && letters % LETTERS == 1);
            }
            // 开头的标点和后面的字在一起。
            Some(p) if one && p.2 == 0 => (p.1, p.2) = (to, 1),
            _ => parts.push((from, to, usize::from(k != Kind::Attached))),
        }
    }
    if any { parts } else { Vec::new() }
}

pub(super) fn split(text: &str, words: Vec<Word>) -> Vec<Word> {
    let mut out = Vec::with_capacity(words.len());
    for w in words {
        let parts = cut(text, &w);
        if parts.len() < 2 || w.end <= w.at {
            out.push(w);
            continue;
        }
        let total: usize = parts.iter().map(|p| p.2).sum();
        let (mut done, mut at) = (0, w.at);
        for (from, to, share) in parts {
            done += share;
            let end = match done == total {
                true => w.end,
                false => w.at + (w.end - w.at) * (done as f64 / total as f64),
            };
            out.push(Word {
                at,
                end,
                range: from..to,
            });
            at = end;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cut_up(text: &str) -> Vec<(&str, f64, f64)> {
        let whole = Word {
            at: 0.0,
            end: 6.0,
            range: 0..text.len(),
        };
        let round = |t: f64| (t * 100.0).round() / 100.0;
        split(text, vec![whole])
            .into_iter()
            .map(|w| (&text[w.range], round(w.at), round(w.end)))
            .collect()
    }

    #[test]
    fn characters_share_the_time() {
        assert_eq!(cut_up("月光"), [("月", 0.0, 3.0), ("光", 3.0, 6.0)]);
        assert_eq!(cut_up("moonlight"), [("moonlight", 0.0, 6.0)]);
        // 长音多占一份，小假名不占。
        assert_eq!(cut_up("しゃー"), [("しゃー", 0.0, 6.0)]);
        assert_eq!(
            cut_up("「月、光」"),
            [("「月、", 0.0, 3.0), ("光」", 3.0, 6.0)]
        );
        // 夹着的词算它该占的。
        assert_eq!(
            cut_up("爱love你"),
            [("爱", 0.0, 1.5), ("love", 1.5, 4.5), ("你", 4.5, 6.0)]
        );
    }
}
