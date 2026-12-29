//! 网址的快捷方式：`.url`、`.webloc` 和 `.desktop`。只显示网址，点了才打开。

use std::sync::Arc;

use ariadne_lang::t;
use specular_core::Source;
use specular_decode::{Result, Session};

use crate::mail::view::{STYLE, apart, row};
use crate::mail::{Page, print};
use crate::office::xml::escape;
use crate::plist;

/// 一处网址，和写着的名字。
#[derive(Debug, PartialEq)]
struct Spot {
    to: String,
    name: String,
}

/// UTF-7：`.url` 里不是英文的网址用它写在 `[InternetShortcut.W]` 里。
fn utf7(t: &str) -> Option<String> {
    use base64::Engine as _;
    let mut out = String::new();
    let mut rest = t;
    while let Some(i) = rest.find('+') {
        out.push_str(&rest[..i]);
        rest = &rest[i + 1..];
        let end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '+' || c == '/'))
            .unwrap_or(rest.len());
        if end == 0 {
            out.push('+');
        } else {
            let engine = base64::engine::general_purpose::GeneralPurpose::new(
                &base64::alphabet::STANDARD,
                base64::engine::general_purpose::NO_PAD.with_decode_allow_trailing_bits(true),
            );
            let b = engine.decode(&rest[..end]).ok()?;
            let units: Vec<u16> = b
                .chunks_exact(2)
                .map(|p| u16::from_be_bytes([p[0], p[1]]))
                .collect();
            out.push_str(&String::from_utf16(&units).ok()?);
        }
        rest = &rest[end..];
        rest = rest.strip_prefix('-').unwrap_or(rest);
    }
    out.push_str(rest);
    Some(out)
}

/// 一节里的一项。
fn value<'a>(text: &'a str, part: &str, name: &str) -> Option<&'a str> {
    let mut own = false;
    for line in text.lines().map(str::trim) {
        if let Some(p) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            own = p.eq_ignore_ascii_case(part);
        } else if own
            && let Some((k, v)) = line.split_once('=')
            && k.trim().eq_ignore_ascii_case(name)
        {
            return Some(v.trim()).filter(|v| !v.is_empty());
        }
    }
    None
}

fn windows(text: &str) -> Option<Spot> {
    let wide = value(text, "InternetShortcut.W", "URL").and_then(utf7);
    let to = wide.or_else(|| value(text, "InternetShortcut", "URL").map(str::to_owned))?;
    Some(Spot {
        to,
        name: String::new(),
    })
}

fn linux(text: &str) -> Option<Spot> {
    let get = |name: &str| value(text, "Desktop Entry", name);
    if !get("Type")?.eq_ignore_ascii_case("Link") {
        return None;
    }
    // 先找界面语言的名字。
    let tag = ariadne_lang::current().tag;
    let short = tag.split('-').next().unwrap_or(tag);
    let name = get(&format!("Name[{}]", tag.replace('-', "_")))
        .or_else(|| get(&format!("Name[{short}]")))
        .or_else(|| get("Name"));
    Some(Spot {
        to: get("URL")?.to_owned(),
        name: name.unwrap_or_default().to_owned(),
    })
}

fn apple(b: &[u8]) -> Option<Spot> {
    let v = plist::read(b)?;
    Some(Spot {
        to: v.get("URL")?.text()?.to_owned(),
        name: String::new(),
    })
}

pub fn open(source: &Arc<Source>, ext: &str) -> Option<Result<Arc<dyn Session>>> {
    let b = source.bytes();
    let spot = if ext == "webloc" {
        apple(b)?
    } else {
        let text = crate::plain::source_file(source, false).ok()?;
        let text = text.head_text(64 << 10);
        if ext == "url" {
            windows(&text)?
        } else {
            linux(&text)?
        }
    };
    let stem = source.path().file_stem();
    let stem = stem.map(|s| s.to_string_lossy().into_owned());
    let title = if spot.name.is_empty() {
        stem.unwrap_or_default()
    } else {
        spot.name
    };
    let to = escape(&spot.to);
    // 不是网页的（`file:`、`steam:` 之类），只显示，不能点。
    let low = spot.to.to_ascii_lowercase();
    let net = ["https://", "http://", "ftp://", "mailto:"];
    let net = net.iter().any(|p| low.starts_with(p));
    let at = net.then(|| crate::links::noted(&spot.to)).flatten();
    let link = match at {
        Some(at) => format!("<a href=\"{}\">{to}</a>", escape(&at)),
        None => to,
    };
    let mut head = format!("<header><h1 dir=\"auto\">{}</h1>", escape(&title));
    row(&mut head, t!("网址"), &link);
    head.push_str("</header>");
    let page = Page {
        html: format!(
            "<!DOCTYPE html><html><body>{}</body></html>",
            apart(&head, STYLE)
        ),
        titles: vec![(title, 0)],
        files: Vec::new(),
    };
    Some(print(source, &[page], Vec::new()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_three() {
        let s =
            windows("[Other]\r\nURL=no\r\n[InternetShortcut]\r\nurl = https://a.test/?a=b&c\r\n");
        assert_eq!(s.unwrap().to, "https://a.test/?a=b&c");
        let s = windows(
            "[InternetShortcut]\nURL=https://a.test/??\n[InternetShortcut.W]\nURL=https://a.test/+bUuL1Q-+-x\n",
        );
        assert_eq!(s.unwrap().to, "https://a.test/\u{6d4b}\u{8bd5}+x");
        assert_eq!(windows("[InternetShortcut]\nURL=\n"), None);
        let s = linux("[Desktop Entry]\nType=Link\nName=A place\nURL=https://b.test/\n");
        let s = s.unwrap();
        assert_eq!(
            (s.to.as_str(), s.name.as_str()),
            ("https://b.test/", "A place")
        );
        assert_eq!(linux("[Desktop Entry]\nType=Application\nURL=x\n"), None);
        let b = b"<plist version=\"1.0\"><dict><key>URL</key><string>https://c.test/</string></dict></plist>";
        assert_eq!(apple(b).unwrap().to, "https://c.test/");
    }
}
