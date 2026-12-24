//! OpenFormula 的写法换成 Excel 的：`of:=SUM([.A1:.B3];2)` → `SUM(A1:B3,2)`。

pub fn convert(s: &str) -> String {
    let s = s.trim();
    let s = ["of:", "oooc:", "msoxl:"]
        .iter()
        .find_map(|p| s.strip_prefix(p))
        .unwrap_or(s);
    let s = s.strip_prefix('=').unwrap_or(s);
    let mut o = String::with_capacity(s.len());
    let mut it = s.char_indices().peekable();
    let mut braces = 0;
    while let Some((i, c)) = it.next() {
        match c {
            '"' => {
                // 引号里的照抄。
                o.push(c);
                for (_, c) in it.by_ref() {
                    o.push(c);
                    if c == '"' {
                        break;
                    }
                }
            }
            '[' => {
                let end = s[i..].find(']').map_or(s.len(), |e| i + e);
                o.push_str(&reference(&s[i + 1..end]));
                while it.peek().is_some_and(|(j, _)| *j <= end) {
                    it.next();
                }
            }
            '{' => {
                braces += 1;
                o.push(c);
            }
            '}' => {
                braces -= 1;
                o.push(c);
            }
            // 名字前面的 `$$`。
            '$' if it.peek().is_some_and(|(_, c)| *c == '$') => {
                it.next();
            }
            // 数组里，列用分号，行用竖线。
            ';' => o.push(','),
            '|' if braces > 0 => o.push(';'),
            c => o.push(c),
        }
    }
    for p in [
        "COM.MICROSOFT.",
        "ORG.LIBREOFFICE.",
        "ORG.OPENOFFICE.",
        "COM.SUN.STAR.SHEET.ADDIN.ANALYSIS.GET",
    ] {
        o = o.replace(p, "");
    }
    o
}

/// `$Sheet1.A1:.B2` → `Sheet1!A1:B2`。
pub fn reference(s: &str) -> String {
    let mut o = String::new();
    for (i, part) in split(s, ':').into_iter().enumerate() {
        let parts = split(part, '.');
        let (sheet, cell) = match &parts[..] {
            [cell] => ("", *cell),
            [.., _] => {
                let cell = parts[parts.len() - 1];
                (&part[..part.len() - cell.len() - 1], cell)
            }
            [] => ("", part),
        };
        let sheet = sheet.trim_start_matches('$');
        if i > 0 {
            o.push(':');
        } else if !sheet.is_empty() {
            let plain =
                sheet.starts_with('\'') || sheet.chars().all(|c| c.is_alphanumeric() || c == '_');
            if plain {
                o.push_str(sheet)
            } else {
                o.push_str(&format!("'{sheet}'"))
            }
            o.push('!');
        }
        o.push_str(cell);
    }
    o
}

/// 在引号外面切开。
fn split(s: &str, at: char) -> Vec<&str> {
    let mut quoted = false;
    s.split(move |c| {
        if c == '\'' {
            quoted = !quoted;
        }
        c == at && !quoted
    })
    .collect()
}
