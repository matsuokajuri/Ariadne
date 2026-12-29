//! PDF 的作者写没写“不许复制文字”。加密字典总是明文，不用解开文件。

/// 第 5 位管复制文字。
const COPY: i64 = 1 << 4;

pub fn forbids_copying(file: &[u8]) -> bool {
    crate::office::hwp_forbids_copying(file) || permissions(file).is_some_and(|p| p & COPY == 0)
}

/// `/Encrypt` 后面跟着字典，或者“几号 几代 R”。
fn permissions(pdf: &[u8]) -> Option<i64> {
    let at = memchr::memmem::rfind(pdf, b"/Encrypt")? + "/Encrypt".len();
    let rest = pdf.get(at..)?;
    let dict = if rest.trim_ascii_start().starts_with(b"<<") {
        rest
    } else {
        let mut words = rest
            .split(u8::is_ascii_whitespace)
            .filter(|w| !w.is_empty());
        let (n, g) = (
            std::str::from_utf8(words.next()?).ok()?,
            std::str::from_utf8(words.next()?).ok()?,
        );
        let (n, g): (u32, u32) = (n.parse().ok()?, g.parse().ok()?);
        let head = format!("{n} {g} obj");
        // “15 0 obj”里也有“5 0 obj”。
        let own = |i: &usize| *i == 0 || !pdf[i - 1].is_ascii_digit();
        let i = memchr::memmem::rfind_iter(pdf, head.as_bytes()).find(own)?;
        &pdf[i + head.len()..]
    };
    let dict = &dict[..dict.len().min(4096)];
    // 名字正好是 P 的那一项，不是 /Perms、/PublicKey。
    memchr::memmem::find_iter(dict, b"/P").find_map(|i| {
        let v = dict.get(i + 2..)?;
        if v.first().is_some_and(|c| c.is_ascii_alphabetic()) {
            return None;
        }
        let v = v.trim_ascii_start();
        let end = v
            .iter()
            .skip(1)
            .position(|c| !c.is_ascii_digit())
            .map_or(v.len(), |n| n + 1);
        std::str::from_utf8(&v[..end]).ok()?.parse().ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_permission_bits() {
        let file = |p: &str| {
            format!(
                "%PDF-1.4\n15 0 obj\n<</P 0>>\nendobj\n5 0 obj\n<</Filter/Standard/Perms(x)/V 2/R 3/P {p}/O<00>>>\nendobj\ntrailer <</Encrypt 5 0 R/Size 9>>"
            )
            .into_bytes()
        };
        assert!(forbids_copying(&file("-3904")));
        assert!(!forbids_copying(&file("-4")));
        assert!(forbids_copying(b"trailer <</Encrypt <</P -20/V 1>> >>"));
        assert!(!forbids_copying(b"%PDF-1.4 trailer <</Size 1>>"));
        assert!(!forbids_copying(b"/Encrypt"));
    }
}
