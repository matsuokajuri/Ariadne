//! 不完全守规矩的 JSON：Python 写出来的常有 `NaN`、`Infinity`，标准里没有这几个词。

use serde_json::Value;

/// 照标准读；读不了的，把那几个词当作 `null` 再试一次。
pub fn json(text: &str) -> Option<Value> {
    let text = text.trim_start_matches('\u{feff}');
    let strict = serde_json::from_str(text).ok();
    strict.or_else(|| serde_json::from_str(&tidy(text)?).ok())
}

/// `None`：里面没有这几个词。
fn tidy(text: &str) -> Option<String> {
    const WORDS: [&str; 6] = ["-Infinity", "Infinity", "-Inf", "Inf", "-NaN", "NaN"];
    let (mut out, mut from, mut at) = (String::new(), 0, 0);
    let b = text.as_bytes();
    let mut quoted = false;
    while at < b.len() {
        match b[at] {
            b'\\' if quoted => at += 1,
            b'"' => quoted = !quoted,
            b'-' | b'I' | b'N' if !quoted => {
                if let Some(w) = WORDS.iter().find(|w| b[at..].starts_with(w.as_bytes())) {
                    out += &text[from..at];
                    out += "null";
                    at += w.len();
                    from = at;
                    continue;
                }
            }
            _ => {}
        }
        at += 1;
    }
    (from > 0).then(|| out + &text[from..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_that_are_not_json() {
        let v = json("\u{feff}{\"a\": NaN, \"b\": [-Infinity, Inf, -1], \"c\": \"NaN \\\" Inf\"}")
            .unwrap();
        assert!(v["a"].is_null() && v["b"][1].is_null());
        assert_eq!(v["b"][2], -1);
        assert_eq!(v["c"], "NaN \" Inf");
        assert!(json("{\"a\": Nope}").is_none());
        assert!(json("{").is_none());
    }
}
