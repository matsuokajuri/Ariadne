//! 邮件里的文字：各种编码，和把它们裹成 ASCII 的几种写法。

use std::borrow::Cow;

use encoding_rs::Encoding;
use specular_textdoc::Charset;

/// Base64；夹在里面的空白和别的字符跳过。
pub fn base64(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len() / 4 * 3);
    let (mut bits, mut n) = (0u32, 0);
    for c in b {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            // 几段接在一起的，每一段自己补齐。
            b'=' => {
                (bits, n) = (0, 0);
                continue;
            }
            _ => continue,
        };
        bits = bits << 6 | u32::from(v);
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((bits >> n) as u8);
        }
    }
    out
}

/// `=E4=BD=A0`；行末单独一个等号是接着写。`header`：信头里的写法，下划线是空格。
pub fn quoted(b: &[u8], header: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'=' => {
                let hex = |i: usize| char::from(*b.get(i)?).to_digit(16);
                if let (Some(h), Some(l)) = (hex(i + 1), hex(i + 2)) {
                    out.push((h * 16 + l) as u8);
                    i += 3;
                    continue;
                }
                let end = b[i + 1..]
                    .iter()
                    .position(|c| !matches!(c, b' ' | b'\t' | b'\r'));
                match end.map(|e| i + 1 + e) {
                    Some(e) if b[e] == b'\n' => i = e + 1,
                    Some(_) => {
                        out.push(b'=');
                        i += 1;
                    }
                    None => break,
                }
            }
            b'_' if header => {
                out.push(b' ');
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

/// 邮件里写的编码名。
fn named(label: &str) -> Option<&'static Encoding> {
    let label = label.trim().trim_matches(['"', '\'']).to_ascii_lowercase();
    if let Some(e) = Encoding::for_label(label.as_bytes()) {
        // 这一种是“认得但不许用”，由下面自己解。
        return (e != encoding_rs::REPLACEMENT).then_some(e);
    }
    let digits: String = label.chars().filter(char::is_ascii_digit).collect();
    Some(match digits.as_str() {
        "936" | "54936" => encoding_rs::GB18030,
        "950" => encoding_rs::BIG5,
        "932" | "943" => encoding_rs::SHIFT_JIS,
        "949" => encoding_rs::EUC_KR,
        "50220" | "50221" | "50222" => encoding_rs::ISO_2022_JP,
        "874" => encoding_rs::WINDOWS_874,
        "1250" | "1251" | "1252" | "1253" | "1254" | "1255" | "1256" | "1257" | "1258" => {
            return Encoding::for_label(format!("windows-{digits}").as_bytes());
        }
        "65001" => encoding_rs::UTF_8,
        _ if label.starts_with("iso-2022-jp") => encoding_rs::ISO_2022_JP,
        _ => return None,
    })
}

/// 没说是什么编码的，看内容。
pub fn guess(b: &[u8]) -> String {
    if b.is_ascii() && !b.contains(&0x1B) {
        return String::from_utf8_lossy(b).into_owned();
    }
    let sample = &b[..b.len().min(64 << 10)];
    match specular_textdoc::encoding::detect(sample, false, None) {
        Some(d) => d.charset.decode(&b[d.bom..]).into_owned(),
        None => String::from_utf8_lossy(b).into_owned(),
    }
}

/// 照 `label` 说的编码换成文字；没说、不认得、说得不对的，看内容。
pub fn decode(b: &[u8], label: Option<&str>) -> String {
    if let Some((e, n)) = Encoding::for_bom(b) {
        return e.decode_without_bom_handling(&b[n..]).0.into_owned();
    }
    let Some(label) = label else { return guess(b) };
    match label.trim().to_ascii_lowercase().as_str() {
        "utf-7" | "unicode-1-1-utf-7" | "x-unicode-2-0-utf-7" => return utf7(b),
        "hz-gb-2312" | "hz" => return hz(b),
        "iso-2022-kr" => return shifted(b),
        _ => {}
    }
    let e = match named(label) {
        // 说是 ASCII、Latin-1，却有别的字节的，多半是没好好写。
        Some(e) if e == encoding_rs::WINDOWS_1252 && !b.is_ascii() && !label.contains("125") => {
            return guess(b);
        }
        Some(e) => e,
        None => return guess(b),
    };
    let (text, bad) = e.decode_without_bom_handling(b);
    if bad
        && e == encoding_rs::UTF_8
        && std::str::from_utf8(b).is_err_and(|e| e.error_len().is_some())
    {
        return guess(b);
    }
    text.into_owned()
}

/// 夹在 ASCII 里的、一段段 Base64 写的 UTF-16。
fn utf7(b: &[u8]) -> String {
    let mut out = String::new();
    let mut rest = b;
    while let Some((&c, next)) = rest.split_first() {
        rest = next;
        if c != b'+' {
            out.push(char::from(c));
            continue;
        }
        let is = |c: &u8| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'/');
        let end = rest.iter().position(|c| !is(c)).unwrap_or(rest.len());
        if end == 0 {
            out.push('+');
        }
        let wide = base64(&rest[..end]);
        out.push_str(
            &encoding_rs::UTF_16BE
                .decode_without_bom_handling(&wide[..wide.len() / 2 * 2])
                .0,
        );
        rest = &rest[end..];
        if let Some(r) = rest.strip_prefix(b"-") {
            rest = r;
        }
    }
    out
}

/// `~{` 和 `~}` 之间是去掉了最高位的 GB2312。
fn hz(b: &[u8]) -> String {
    let mut out = Vec::with_capacity(b.len());
    let (mut i, mut wide) = (0, false);
    while i < b.len() {
        match (b[i], b.get(i + 1)) {
            (b'~', Some(b'{')) => wide = true,
            (b'~', Some(b'}')) => wide = false,
            (b'~', Some(b'~')) if !wide => out.push(b'~'),
            (b'~', Some(b'\n')) => {}
            (c, _) => {
                if c == b'\n' {
                    wide = false;
                }
                out.push(if wide && c > b' ' { c | 0x80 } else { c });
                i += 1;
                continue;
            }
        }
        i += 2;
    }
    encoding_rs::GBK
        .decode_without_bom_handling(&out)
        .0
        .into_owned()
}

/// ISO-2022-KR：SO 和 SI 之间是去掉了最高位的 KS X 1001。
fn shifted(b: &[u8]) -> String {
    let b = b.strip_prefix(b"\x1B$)C").unwrap_or(b);
    let mut wide = false;
    let mut out = Vec::with_capacity(b.len());
    for &c in b {
        match c {
            0x0E => wide = true,
            0x0F => wide = false,
            b'\n' => {
                wide = false;
                out.push(c);
            }
            c => out.push(if wide && c > b' ' { c | 0x80 } else { c }),
        }
    }
    encoding_rs::EUC_KR
        .decode_without_bom_handling(&out)
        .0
        .into_owned()
}

/// 信头里的一段文字：`=?utf-8?B?5L2g?=` 这样裹着的解开，直接写着的看是什么编码。
pub fn header(b: &[u8]) -> String {
    let mut out = String::new();
    // 同一种编码挨着的几段接起来再解：一个字可能被切成两半。
    let mut held: Option<(String, Vec<u8>)> = None;
    let flush = |held: &mut Option<(String, Vec<u8>)>, out: &mut String| {
        if let Some((label, b)) = held.take() {
            out.push_str(&decode(&b, Some(&label)));
        }
    };
    let mut rest = b;
    loop {
        let at = memchr::memmem::find(rest, b"=?");
        let found = at.and_then(|i| Some((i, wrapped(&rest[i..])?)));
        let Some((i, (label, body, len))) = found else {
            let Some(i) = at else { break };
            // 不是裹着的，照写。
            flush(&mut held, &mut out);
            out.push_str(&guess(&rest[..i + 2]));
            rest = &rest[i + 2..];
            continue;
        };
        let between = &rest[..i];
        if held.is_none() || !between.iter().all(u8::is_ascii_whitespace) {
            flush(&mut held, &mut out);
            out.push_str(&guess(between));
        }
        match &mut held {
            Some((l, b)) if l.eq_ignore_ascii_case(&label) => b.extend(body),
            _ => {
                flush(&mut held, &mut out);
                held = Some((label, body));
            }
        }
        rest = &rest[i + len..];
    }
    flush(&mut held, &mut out);
    out.push_str(&guess(rest));
    out
}

/// 一段裹着的：编码、内容、一共多长。
fn wrapped(b: &[u8]) -> Option<(String, Vec<u8>, usize)> {
    let inner = &b[2..];
    let a = memchr::memchr(b'?', inner).filter(|a| *a < 80)?;
    let label = std::str::from_utf8(&inner[..a]).ok()?;
    let way = inner.get(a + 1)?.to_ascii_uppercase();
    if inner.get(a + 2) != Some(&b'?') {
        return None;
    }
    let body = &inner[a + 3..];
    let end = memchr::memmem::find(body, b"?=")?;
    // 问号后面紧跟着等号编的字（`?=E4`），不是结尾。
    let end = match way {
        b'Q' => {
            let mut end = end;
            while let Some(more) = body.get(end + 2..end + 4)
                && more.iter().all(u8::is_ascii_hexdigit)
                && let Some(n) = memchr::memmem::find(&body[end + 2..], b"?=")
            {
                end += 2 + n;
            }
            end
        }
        _ => end,
    };
    let text = &body[..end];
    let bytes = match way {
        b'B' => base64(text),
        b'Q' => quoted(text, true),
        _ => return None,
    };
    // 编码名后面可以带语言：`utf-8*en`。
    let label = label.split('*').next().unwrap_or(label).to_owned();
    Some((label, bytes, 2 + a + 3 + end + 2))
}

/// 单字节、双字节的文字，照 Windows 的代码页。
pub fn paged(b: &[u8], page: u32) -> String {
    match page {
        1200 => encoding_rs::UTF_16LE
            .decode_without_bom_handling(b)
            .0
            .into_owned(),
        0 | 20127 => guess(b),
        n => decode(b, Some(&format!("cp{n}"))),
    }
}

/// 换成 UTF-8 以后的一行行；`\r\n`、`\n`、单独的 `\r` 都算换行。
pub fn even(text: &str) -> Cow<'_, str> {
    if text.contains('\r') {
        text.replace("\r\n", "\n").replace('\r', "\n").into()
    } else {
        text.into()
    }
}

/// 整份文字文件（日历、名片）是什么编码。
pub fn whole(b: &[u8]) -> String {
    let sample = &b[..b.len().min(1 << 20)];
    let found = specular_textdoc::encoding::detect(sample, false, None);
    let (charset, skip) = found.map_or((Charset::Utf8, 0), |d| (d.charset, d.bom));
    charset.decode(&b[skip..]).into_owned()
}
