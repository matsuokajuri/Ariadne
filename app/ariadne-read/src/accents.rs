//! 带音调的字母（越南文、拼音、各种转写）：字体里没有的，换一种样子相近的字体写。
//!
//! 很多字体没有“ế”，却有“ê”和单独的“´”。排字的程序见零件齐了就拿来拼，
//! 字体又没说音调该摆在哪里，“Tiếng”就成了“Tiê´ng”。Edge 也是这样，
//! 所以交给它的网页先问一遍用了哪些字母，这边查过字体，再告诉它哪些换成什么写。

use std::ops::Range;
use std::sync::Arc;

use serde_json::{Value, json};
use skrifa::MetadataProvider;
use skrifa::raw::TableProvider;

use crate::typeset::{Type, setter};

const SCRIPT: &str = include_str!("accents.js");

/// 问网页用到哪些带音调的字母的脚本。
pub fn ask() -> String {
    format!("{SCRIPT}(null)")
}

/// 照网页的回答，要不要换字体、怎么换：再跑一遍的脚本。不用换时返回 `None`。
pub fn answer(seen: &Value) -> Option<String> {
    let own: Vec<String> = seen["own"]
        .as_array()?
        .iter()
        .filter_map(|v| v.as_str().map(str::to_lowercase))
        .collect();
    let mut set = setter();
    let mut out = Vec::new();
    for one in seen["used"].as_array()? {
        let (Some(chain), Some(letters)) = (one[0].as_str(), one[1].as_str()) else {
            continue;
        };
        let names = families(chain);
        let mut parts: Vec<(String, String)> = Vec::new();
        for c in letters.chars() {
            let Some(better) = instead(&mut set, &names, &own, c) else {
                continue;
            };
            match parts.iter_mut().find(|p| p.0 == better) {
                Some(p) => p.1.push(c),
                None => parts.push((better, c.into())),
            }
        }
        if !parts.is_empty() {
            let parts: Vec<Value> = parts
                .iter()
                .map(|(family, letters)| json!([letters, set.faces(family)]))
                .collect();
            out.push(json!([chain, parts]));
        }
    }
    (!out.is_empty()).then(|| format!("{SCRIPT}({})", Value::from(out)))
}

/// 写在字母后面、加到它上面的音调。
pub fn is_mark(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36f}' | '\u{1ab0}'..='\u{1aff}' | '\u{1dc0}'..='\u{1dff}'
        | '\u{20d0}'..='\u{20ff}' | '\u{3099}' | '\u{309a}' | '\u{fe20}'..='\u{fe2f}')
}

/// CSS 的字体列表拆成一个个名字。
fn families(chain: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut quote = None;
    for c in chain.chars() {
        match (quote, c) {
            (Some(q), _) if q == c => quote = None,
            (None, '"' | '\'') => quote = Some(c),
            (None, ',') => out.push(String::new()),
            _ => out.last_mut().into_iter().for_each(|s| s.push(c)),
        }
    }
    out.iter()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect()
}

/// 照 `names` 的次序写 `c` 会写坏时，该换成哪个字体。
fn instead(set: &mut Type, names: &[String], own: &[String], c: char) -> Option<String> {
    let mut first: Option<Arc<Known>> = None;
    for n in names {
        let low = n.to_lowercase();
        if own.contains(&low) {
            return None;
        }
        // 通用的名字 Edge 自己挑字体，挑的都齐全；前面那个会拼坏的除外。
        let generic = matches!(
            &*low,
            "serif" | "sans-serif" | "monospace" | "cursive" | "fantasy" | "system-ui" | "math"
        );
        if generic {
            break;
        }
        let Some(k) = set.known(n) else { continue };
        match &first {
            None if k.shows(c) => return None,
            None => first = Some(k),
            // 写汉字的字体排在后面，是给汉字用的，字母宽窄都不合适。
            Some(_) if !k.east && k.has(c) => return Some(n.clone()),
            Some(_) => {}
        }
    }
    let kin = first?.kin();
    kin.iter()
        .find(|n| set.known(n).is_some_and(|k| k.has(c)))
        .map(|n| (*n).to_owned())
}

/// 一个装了的字体，认字母用。
pub struct Known {
    data: fontique::Blob<u8>,
    index: u32,
    kind: Kind,
    east: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Serif,
    Sans,
    Mono,
}

impl Known {
    fn font(&self) -> Option<skrifa::FontRef<'_>> {
        skrifa::FontRef::from_index(self.data.data(), self.index).ok()
    }

    /// 有没有这个字。
    fn has(&self, c: char) -> bool {
        self.font()
            .and_then(|f| f.charmap().map(c))
            .is_some_and(|g| g.to_u32() != 0)
    }

    /// 能不能写好这个带音调的字母：有整个的，或者拼起来音调在该在的地方。
    fn shows(&self, c: char) -> bool {
        self.has(c) || specular_marks::placed_by(self.data.id(), self.data.data(), self.index, c)
    }

    /// 样子相近、字母又齐全的字体。
    fn kin(&self) -> &'static [&'static str] {
        match self.kind {
            Kind::Serif => &["Times New Roman", "Cambria", "Segoe UI"],
            Kind::Sans => &["Segoe UI", "Arial"],
            Kind::Mono => &["Consolas", "Cascadia Mono", "Courier New"],
        }
    }
}

impl Type {
    /// 查过的字体记着，几百种字体的文件不用反复读。
    fn known(&mut self, family: &str) -> Option<Arc<Known>> {
        let key = family.to_lowercase();
        if let Some(k) = self.known.get(&key) {
            return k.clone();
        }
        let known = self.plain_face(family).and_then(|(data, index)| {
            let font = skrifa::FontRef::from_index(data.data(), index).ok()?;
            let panose = font.os2().ok().map(|o| o.panose_10().to_vec());
            let mono = font.post().is_ok_and(|p| p.is_fixed_pitch() != 0);
            let kind = match panose.as_deref() {
                _ if mono => Kind::Mono,
                // 2 是西文正文字体，第二位 2 到 10 是各种衬线。
                Some([2, 2..=10, ..]) => Kind::Serif,
                _ => Kind::Sans,
            };
            Some(Arc::new(Known {
                kind,
                index,
                east: self.word_line(family).is_some(),
                data,
            }))
        });
        self.known.insert(key, known.clone());
        known
    }

    /// `latin` 这一列字体写不好 `c` 时，插在它后面的字体；写得好就是空的。
    fn accents(&mut self, latin: &Arc<str>, c: char) -> &'static [&'static str] {
        let key = (Arc::clone(latin), c);
        if let Some(k) = self.accented.get(&key) {
            return k;
        }
        let names = families(latin);
        let first = names.iter().find_map(|n| self.known(n));
        let kin = first.filter(|k| !k.shows(c)).map_or(&[][..], |k| k.kin());
        if self.accented.len() >= 4096 {
            self.accented.clear();
        }
        self.accented.insert(key, kin);
        kin
    }

    /// `text` 的 `range` 里哪些字母 `latin` 写不好，要在它后面插进哪些字体。
    pub fn weak(
        &mut self,
        text: &str,
        range: Range<usize>,
        latin: &Arc<str>,
    ) -> Vec<(Range<usize>, &'static [&'static str])> {
        let mut out = Vec::new();
        let s = &text[range.clone()];
        // 西欧的字母哪个西文字体都有。
        if s.chars().all(|c| c < '\u{100}') {
            return out;
        }
        let mut chars = s.char_indices().peekable();
        while let Some((from, c)) = chars.next() {
            let mut to = from + c.len_utf8();
            while let Some((i, m)) = chars.next_if(|(_, m)| is_mark(*m)) {
                to = i + m.len_utf8();
            }
            if (c >= '\u{100}' || to - from > c.len_utf8())
                && let Some(letter) = specular_marks::whole(s[from..to].chars())
            {
                let kin = self.accents(latin, letter);
                if !kin.is_empty() {
                    out.push((range.start + from..range.start + to, kin));
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_family_lists() {
        assert_eq!(
            families(r#"Georgia, "Yu Gothic UI", 'a, b' , serif,"#),
            ["Georgia", "Yu Gothic UI", "a, b", "serif"]
        );
    }

    fn better(chain: &str, own: &[&str], c: char) -> Option<String> {
        let own: Vec<String> = own.iter().map(|s| (*s).to_owned()).collect();
        instead(&mut setter(), &families(chain), &own, c)
    }

    /// 靠 Windows 自带的字体。
    #[test]
    fn finds_a_font_of_the_same_kind() {
        let times = Some("Times New Roman".to_owned());
        let segoe = Some("Segoe UI".to_owned());
        assert_eq!(better("Georgia, SimSun", &[], 'ế'), times);
        assert_eq!(better("Georgia, SimSun", &[], 'ǎ'), times);
        assert_eq!(better("Verdana", &[], 'ǎ'), segoe);
        // 有的、写得好的不动。
        assert_eq!(better("Georgia, SimSun", &[], 'é'), None);
        assert_eq!(better("Segoe UI", &[], 'ế'), None);
        // 作者排在后面的先用；没装的跳过。
        assert_eq!(
            better("没有, Georgia, Arial", &[], 'ế'),
            Some("Arial".into())
        );
        // 网页自带的字体不归我们管。
        assert_eq!(better("Mine, Georgia", &["mine"], 'ế'), None);
    }

    #[test]
    fn picks_out_the_weak_letters() {
        let mut set = setter();
        let mut of = |latin: &str, text: &str| -> Vec<String> {
            set.weak(text, 0..text.len(), &latin.into())
                .into_iter()
                .map(|(r, kin)| {
                    assert_eq!(kin[0], "Times New Roman");
                    text[r].to_owned()
                })
                .collect()
        };
        assert_eq!(of("Georgia", "Tiếng, café, đa"), ["ế"]);
        // 音调分开写的，整个一起换。
        assert_eq!(
            of("Georgia", "Tie\u{302}\u{301}ng ha\u{30c}o"),
            ["e\u{302}\u{301}", "a\u{30c}"]
        );
        assert!(of("\"Segoe UI\", sans-serif", "Tiếng Việt").is_empty());
    }

    #[test]
    fn writes_the_second_script_only_when_needed() {
        let seen = |c: &str| json!({ "used": [["Georgia, SimSun", c]], "own": [] });
        assert_eq!(answer(&seen("éàü")), None);
        let js = answer(&seen("éếǎ")).unwrap();
        assert!(js.contains(r#"[["Georgia, SimSun",[["ếǎ",[["#), "{js}");
        assert!(js.contains(r#"["Times New Roman Bold",700,"normal"]"#));
        assert!(js.contains(r#"["Times New Roman",400,"normal"]"#));
        assert_eq!(answer(&Value::Null), None);
    }
}
