//! Small pieces of HTML and CSS: escaped text, lengths, colours, languages.

use std::fmt;

/// A length in points, with as many digits as a page needs.
#[derive(Clone, Copy)]
pub struct Pt(pub f64);

/// Farther out than any page reaches; keeps wrong numbers from asking for endless paper.
pub const FARTHEST: f64 = 100_000.0;

impl fmt::Display for Pt {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let v = short(self.0.clamp(-FARTHEST, FARTHEST), 100.0);
        if v == 0.0 {
            f.write_str("0")
        } else {
            write!(f, "{v}pt")
        }
    }
}

/// Rounded to parts of `1 / per`; zero for what isn't a number.
pub fn short(v: f64, per: f64) -> f64 {
    let v = (v * per).round() / per;
    // Also turns a negative zero into a plain one.
    if v.is_finite() { v + 0.0 } else { 0.0 }
}

/// Appends `s` so that it is safe in text and in quoted attributes.
pub fn escape(out: &mut String, s: &str) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' | '\n' => out.push(c),
            // Controls and the characters Unicode sets aside are not allowed in HTML.
            '\0'..='\u{1F}' | '\u{7F}'..='\u{9F}' | '\u{FDD0}'..='\u{FDEF}' => {}
            c if u32::from(c) & 0xFFFE == 0xFFFE => {}
            _ => out.push(c),
        }
    }
}

pub fn escaped(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    escape(&mut out, s);
    out
}

/// The first `n` characters.
pub fn clip(s: &str, n: usize) -> &str {
    s.char_indices().nth(n).map_or(s, |(end, _)| &s[..end])
}

/// The colour itself; `None` for "automatic".
pub fn known(c: u32) -> Option<u32> {
    (c >> 24 != 0xFF).then_some(c & 0xFF_FFFF)
}

pub fn colour(c: u32) -> String {
    let [r, g, b, _] = c.to_le_bytes();
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// The address if a page may link to it. Notes also link to files and other notes; those
/// addresses only mean something on the computer they were written on.
pub fn web(address: &str) -> Option<&str> {
    let address = address.trim();
    let is = |scheme: &str| {
        address
            .get(..scheme.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(scheme))
    };
    ["http://", "https://", "mailto:"]
        .into_iter()
        .any(is)
        .then_some(address)
}

/// A BCP 47 tag for a Windows language number. It mainly matters for characters that Chinese,
/// Japanese and Korean draw differently, and for hyphens and quotes.
pub fn language(lcid: u32) -> Option<&'static str> {
    Some(match lcid & 0xFFFF {
        0x0404 => "zh-TW",
        0x0804 => "zh-CN",
        0x0C04 => "zh-HK",
        0x1004 => "zh-SG",
        0x1404 => "zh-MO",
        0x0409 => "en-US",
        0x0809 => "en-GB",
        0x0416 => "pt-BR",
        0x0816 => "pt-PT",
        0x0814 => "nn",
        0x081A | 0x241A => "sr-Latn",
        0x0C1A | 0x281A => "sr-Cyrl",
        0x101A => "hr-BA",
        0x141A => "bs",
        n => match n & 0x3FF {
            0x01 => "ar",
            0x02 => "bg",
            0x03 => "ca",
            0x05 => "cs",
            0x06 => "da",
            0x07 => "de",
            0x08 => "el",
            0x09 => "en",
            0x0A => "es",
            0x0B => "fi",
            0x0C => "fr",
            0x0D => "he",
            0x0E => "hu",
            0x0F => "is",
            0x10 => "it",
            0x11 => "ja",
            0x12 => "ko",
            0x13 => "nl",
            0x14 => "nb",
            0x15 => "pl",
            0x18 => "ro",
            0x19 => "ru",
            0x1A => "hr",
            0x1B => "sk",
            0x1C => "sq",
            0x1D => "sv",
            0x1E => "th",
            0x1F => "tr",
            0x20 => "ur",
            0x21 => "id",
            0x22 => "uk",
            0x23 => "be",
            0x24 => "sl",
            0x25 => "et",
            0x26 => "lv",
            0x27 => "lt",
            0x29 => "fa",
            0x2A => "vi",
            0x2B => "hy",
            0x2C => "az",
            0x2D => "eu",
            0x2F => "mk",
            0x36 => "af",
            0x37 => "ka",
            0x39 => "hi",
            0x3C => "ga",
            0x3E => "ms",
            0x3F => "kk",
            0x41 => "sw",
            0x43 => "uz",
            0x45 => "bn",
            0x46 => "pa",
            0x47 => "gu",
            0x49 => "ta",
            0x4A => "te",
            0x4B => "kn",
            0x4C => "ml",
            0x4E => "mr",
            0x50 => "mn",
            0x52 => "cy",
            0x53 => "km",
            0x54 => "lo",
            0x55 => "my",
            0x56 => "gl",
            0x5B => "si",
            0x61 => "ne",
            _ => return None,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_are_short_and_finite() {
        assert_eq!(Pt(86.400_001).to_string(), "86.4pt");
        assert_eq!(Pt(-0.001).to_string(), "0");
        assert_eq!(Pt(f64::NAN).to_string(), "0");
        assert_eq!(Pt(f64::INFINITY).to_string(), "100000pt");
    }

    #[test]
    fn text_cannot_break_out() {
        assert_eq!(
            escaped("a<b>&\"\u{0}\u{FDDF}\u{FFFF}\tc"),
            "a&lt;b&gt;&amp;&quot;\tc"
        );
        assert_eq!(clip("äöü", 2), "äö");
        assert_eq!(clip("ä", 2), "ä");
    }

    #[test]
    fn only_web_addresses_are_links() {
        assert_eq!(web(" HTTPS://a.example "), Some("HTTPS://a.example"));
        assert_eq!(web("javascript:alert(1)"), None);
        assert_eq!(web("file:///C:/a"), None);
        assert_eq!(web("onenote:#x"), None);
        assert_eq!(web("höh"), None);
    }

    #[test]
    fn colours() {
        assert_eq!(colour(0x0033_2211), "#112233");
        assert_eq!(known(0xFF00_0000), None);
    }
}
