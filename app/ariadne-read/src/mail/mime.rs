//! 一封写成文字的邮件（RFC 5322 和 MIME）：信头，和一层套一层的内容。

use super::words::{self, base64, decode, header, quoted};
use super::{Body, File, Letter, calendar, tnef};

/// 一层套一层最多多深、一封里最多几段。
const DEEPEST: usize = 30;
const MOST_PARTS: usize = 10_000;

/// 一段：信头和内容。
pub struct Part<'a> {
    heads: Vec<(String, Vec<u8>)>,
    body: &'a [u8],
}

/// 名字，和后面 `; a=b` 的几项。
struct Value {
    main: String,
    params: Vec<(String, String)>,
}

impl Value {
    fn get(&self, name: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|p| p.0 == name)
            .map(|p| p.1.as_str())
    }
}

impl<'a> Part<'a> {
    pub fn new(b: &'a [u8]) -> Part<'a> {
        let mut heads: Vec<(String, Vec<u8>)> = Vec::new();
        let mut rest = b;
        while !rest.is_empty() {
            let end = memchr::memchr2(b'\n', b'\r', rest).unwrap_or(rest.len());
            let line = &rest[..end];
            let step = match rest.get(end..end + 2) {
                Some(b"\r\n") => 2,
                _ => usize::from(end < rest.len()),
            };
            if line.is_empty() {
                rest = &rest[end + step..];
                break;
            }
            if let (b' ' | b'\t', Some((_, v))) = (line[0], heads.last_mut()) {
                // 接着上一行的：换行去掉，空白留一个。
                v.push(b' ');
                v.extend_from_slice(line.trim_ascii());
            } else {
                let name = memchr::memchr(b':', line).filter(|c| {
                    let name = line[..*c].trim_ascii_end();
                    !name.is_empty() && name.iter().all(|c| c.is_ascii_graphic())
                });
                match name {
                    Some(c) => {
                        let name = String::from_utf8_lossy(line[..c].trim_ascii()).to_lowercase();
                        heads.push((name, line[c + 1..].trim_ascii().to_vec()));
                    }
                    // 忘了空一行就写内容的。
                    None if !line.starts_with(b"From ") && !line.starts_with(b">From ") => break,
                    None => {}
                }
            }
            rest = &rest[end + step..];
        }
        Part { heads, body: rest }
    }

    /// 像不像一封信：有几样信里才有的信头。
    pub fn is_letter(&self) -> bool {
        let known = [
            "from",
            "to",
            "subject",
            "date",
            "received",
            "message-id",
            "mime-version",
            "return-path",
            "content-type",
            "cc",
            "delivered-to",
        ];
        let mut have: Vec<&str> = self.heads.iter().map(|h| h.0.as_str()).collect();
        have.sort_unstable();
        have.dedup();
        have.iter().filter(|h| known.contains(h)).count() >= 2
    }

    fn raw(&self, name: &str) -> Option<&[u8]> {
        self.heads
            .iter()
            .find(|h| h.0 == name)
            .map(|h| h.1.as_slice())
    }

    pub fn head(&self, name: &str) -> Option<String> {
        let text = header(self.raw(name)?);
        let text = text.trim();
        (!text.is_empty()).then(|| text.to_owned())
    }

    /// 同名的几行合起来：收件人太多的，有的软件分成几行。
    fn people(&self, name: &str) -> Vec<(String, String)> {
        let all = self.heads.iter().filter(|h| h.0 == name);
        all.flat_map(|h| people(&h.1)).collect()
    }

    fn value(&self, name: &str) -> Option<Value> {
        self.raw(name).map(value)
    }

    fn kind(&self) -> Value {
        self.value("content-type").unwrap_or(Value {
            main: String::new(),
            params: Vec::new(),
        })
    }

    /// 解开裹着的内容。
    fn bytes(&self) -> std::borrow::Cow<'a, [u8]> {
        let way = self.raw("content-transfer-encoding").unwrap_or(b"");
        match way.trim_ascii().to_ascii_lowercase().as_slice() {
            b"base64" => base64(self.body).into(),
            b"quoted-printable" => quoted(self.body, false).into(),
            b"x-uuencode" | b"uuencode" | b"x-uue" => match uuencoded(self.body).pop() {
                Some((_, b, _)) => b.into(),
                None => self.body.into(),
            },
            _ => self.body.into(),
        }
    }

    /// 附件叫什么。
    fn name(&self, kind: &Value) -> Option<String> {
        let place = self.value("content-disposition");
        let own = place.as_ref().and_then(|p| p.get("filename"));
        let own = own.or_else(|| kind.get("name"));
        // 名字里带着路径的，只要最后一段。
        let own = own?.rsplit(['/', '\\']).next()?.trim();
        (!own.is_empty()).then(|| own.to_owned())
    }
}

/// `类型; 名字="内容"; 名字*0*=utf-8''%E4…`。
fn value(b: &[u8]) -> Value {
    let mut pieces: Vec<Vec<u8>> = vec![Vec::new()];
    let (mut inside, mut i) = (false, 0);
    while i < b.len() {
        match b[i] {
            b'"' => inside = !inside,
            b'\\' if inside && i + 1 < b.len() => {
                i += 1;
                pieces.last_mut().unwrap().push(b[i]);
            }
            b';' if !inside => pieces.push(Vec::new()),
            c => pieces.last_mut().unwrap().push(c),
        }
        i += 1;
    }
    let main = String::from_utf8_lossy(&pieces[0])
        .trim()
        .to_ascii_lowercase();
    // 太长的分成几段：名字、第几段、是不是转过码。
    let mut long: Vec<(String, u32, bool, Vec<u8>)> = Vec::new();
    let mut params = Vec::new();
    for p in &pieces[1..] {
        let Some(at) = memchr::memchr(b'=', p) else {
            continue;
        };
        let name = String::from_utf8_lossy(&p[..at])
            .trim()
            .to_ascii_lowercase();
        let body = p[at + 1..].trim_ascii();
        match name.split_once('*') {
            None => params.push((name, header(body))),
            Some((name, rest)) => {
                let coded = rest.is_empty() || rest.ends_with('*');
                let n = rest.trim_end_matches('*').parse().unwrap_or(0);
                long.push((name.to_owned(), n, coded, body.to_vec()));
            }
        }
    }
    long.sort_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)));
    for all in long.chunk_by(|a, b| a.0 == b.0) {
        let (mut label, mut bytes) = (None, Vec::new());
        for (i, (_, _, coded, body)) in all.iter().enumerate() {
            let mut body = &body[..];
            if !*coded {
                bytes.extend_from_slice(body);
                continue;
            }
            if i == 0 {
                let mut parts = body.splitn(3, |c| *c == b'\'');
                if let (Some(l), Some(_), Some(rest)) = (parts.next(), parts.next(), parts.next()) {
                    label = Some(String::from_utf8_lossy(l).into_owned()).filter(|l| !l.is_empty());
                    body = rest;
                }
            }
            bytes.extend(percent(body));
        }
        let text = match label {
            Some(l) => decode(&bytes, Some(&l)),
            None => header(&bytes),
        };
        params.retain(|p| p.0 != all[0].0);
        params.push((all[0].0.clone(), text));
    }
    Value { main, params }
}

fn percent(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |i: usize| char::from(*b.get(i)?).to_digit(16);
        if let (b'%', Some(h), Some(l)) = (b[i], hex(i + 1), hex(i + 2)) {
            out.push((h * 16 + l) as u8);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    out
}

/// `"张三" <a@b.c>, d@e.f (李四), 一组: x@y.z;`：名字和地址。
pub fn people(b: &[u8]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    // 名字、尖括号里的、括号里的注解。
    let (mut name, mut address, mut note) = (Vec::new(), None::<Vec<u8>>, Vec::new());
    let (mut inside, mut depth, mut i) = (false, 0usize, 0);
    let mut done = |name: &mut Vec<u8>, address: &mut Option<Vec<u8>>, note: &mut Vec<u8>| {
        let clean = |b: &[u8]| header(b.trim_ascii()).trim().trim_matches('\'').to_owned();
        let (own, extra) = (clean(name), clean(note));
        let place = address.take().map(|a| clean(&a));
        name.clear();
        note.clear();
        let one = match place {
            Some(a) => (if own.is_empty() { extra } else { own }, a),
            None if own.contains('@') => (extra, own),
            None => (own, String::new()),
        };
        if !one.0.is_empty() || !one.1.is_empty() {
            out.push(one);
        }
    };
    while i < b.len() {
        let c = b[i];
        i += 1;
        if inside {
            match c {
                b'"' => inside = false,
                b'\\' if i < b.len() => {
                    name.push(b[i]);
                    i += 1;
                }
                c => name.push(c),
            }
            continue;
        }
        if depth > 0 {
            match c {
                b'(' => depth += 1,
                b')' => depth -= 1,
                _ => {}
            }
            if depth > 0 {
                note.push(c);
            }
            continue;
        }
        match c {
            b'"' => inside = true,
            b'(' => depth = 1,
            b'<' => {
                let end = memchr::memchr(b'>', &b[i..]).map_or(b.len(), |e| i + e);
                address = Some(b[i..end].to_vec());
                i = (end + 1).min(b.len());
            }
            // 一组人：只要里面的人。
            b':' if address.is_none() && !name.contains(&b'@') => name.clear(),
            b',' | b';' => done(&mut name, &mut address, &mut note),
            c => name.push(c),
        }
    }
    done(&mut name, &mut address, &mut note);
    out
}

/// `Tue, 1 Jul 2003 10:52:37 +0200`，换成从 1970 年起多少秒。
pub fn when(text: &str) -> Option<i64> {
    const MONTHS: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    // 括号里的时区名是注解。
    let text = text.split('(').next()?.replace(',', " ").to_lowercase();
    let words: Vec<&str> = text.split_whitespace().collect();
    let m = words
        .iter()
        .position(|w| MONTHS.iter().any(|m| w.starts_with(m)))?;
    let month = MONTHS.iter().position(|k| words[m].starts_with(k))? as u32 + 1;
    // 平常日在月前面；`Tue Jul 1 10:52:37 2003` 在后面。
    let number = |i: usize| words.get(i)?.trim_end_matches('.').parse::<u32>().ok();
    let before = m.checked_sub(1).and_then(number);
    let (day, after) = match before {
        Some(d) => (d, m + 1),
        None => (number(m + 1)?, m + 2),
    };
    let rest = words.get(after..)?;
    let clock = rest.iter().find(|w| w.contains(':'))?;
    let mut c = clock.split(':').map(|p| p.parse::<i64>().ok());
    let (h, min, s) = (c.next()??, c.next()??, c.next().flatten().unwrap_or(0));
    let year = rest
        .iter()
        .find(|w| w.len() <= 4 && w.parse::<i64>().is_ok())?;
    let year = match (year.len(), year.parse::<i64>().ok()?) {
        (4, y) => y,
        (_, y) if y < 50 => 2000 + y,
        (_, y) => 1900 + y,
    };
    let zone = rest
        .iter()
        .rfind(|w| !w.contains(':') && w.parse::<u32>().is_err() || w.starts_with(['+', '-']));
    let shift = zone.map_or(0, |z| match *z {
        "est" => -5 * 60,
        "edt" | "cst" => {
            if *z == "edt" {
                -4 * 60
            } else {
                -6 * 60
            }
        }
        "cdt" => -5 * 60,
        "mst" => -7 * 60,
        "mdt" => -6 * 60,
        "pst" => -8 * 60,
        "pdt" => -7 * 60,
        z => {
            let n = z
                .get(1..)
                .and_then(|d| d.replace(':', "").parse::<i64>().ok());
            let n = n.map_or(0, |n| n / 100 * 60 + n % 100);
            if z.starts_with('-') {
                -n
            } else if z.starts_with('+') {
                n
            } else {
                0
            }
        }
    });
    if !(1..=31).contains(&day) || h > 24 || min > 59 {
        return None;
    }
    let days = crate::office::days(year, month, day);
    Some(days * 86400 + h * 3600 + min * 60 + s - shift * 60)
}

/// 夹在正文里的 uuencode 附件：名字、内容、在正文的哪一段。
fn uuencoded(b: &[u8]) -> Vec<(String, Vec<u8>, std::ops::Range<usize>)> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(i) = memchr::memmem::find(&b[at..], b"begin ").map(|i| at + i) {
        at = i + 6;
        let line_start = i == 0 || b[i - 1] == b'\n';
        let end = memchr::memchr(b'\n', &b[i..]).map(|e| i + e);
        let (true, Some(end)) = (line_start, end) else {
            continue;
        };
        let line = String::from_utf8_lossy(b[at..end].trim_ascii()).into_owned();
        let Some((mode, name)) = line.split_once(' ') else {
            continue;
        };
        if !(3..=4).contains(&mode.len()) || !mode.bytes().all(|c| (b'0'..=b'7').contains(&c)) {
            continue;
        }
        let mut data = Vec::new();
        let mut now = end + 1;
        let done = loop {
            let Some(rest) = b.get(now..).filter(|r| !r.is_empty()) else {
                break None;
            };
            let len = memchr::memchr(b'\n', rest).unwrap_or(rest.len());
            let line = rest[..len].trim_ascii_end();
            now += (len + 1).min(rest.len());
            if line == b"end" {
                break Some(now);
            }
            let Some((&n, body)) = line.split_first() else {
                continue;
            };
            let v = |c: u8| u32::from(c.wrapping_sub(32) & 63);
            let n = v(n) as usize;
            if n == 0 {
                continue;
            }
            let from = data.len();
            for four in body.chunks(4) {
                let get = |i: usize| four.get(i).map_or(0, |c| v(*c));
                let w = get(0) << 18 | get(1) << 12 | get(2) << 6 | get(3);
                data.extend_from_slice(&w.to_be_bytes()[1..]);
            }
            data.truncate(from + n);
        };
        let Some(done) = done else { continue };
        out.push((name.trim().to_owned(), data, i..done));
        at = done;
    }
    out
}

/// 一份正在读的信。
struct Reader {
    left: usize,
}

/// 读出一封信。
pub fn letter(b: &[u8]) -> Letter {
    let mut left = Reader { left: MOST_PARTS };
    left.letter(b, 0)
}

impl Reader {
    fn letter(&mut self, b: &[u8], depth: usize) -> Letter {
        let p = Part::new(b);
        let mut l = Letter {
            subject: p.head("subject").unwrap_or_default(),
            from: p.people("from"),
            to: p.people("to"),
            cc: p.people("cc"),
            bcc: p.people("bcc"),
            date: p.head("date").and_then(|d| when(&d)),
            ..Letter::default()
        };
        if l.from.is_empty() {
            l.from = p.people("sender");
        }
        // 写坏了的日期，照原样给人看。
        if l.date.is_none() {
            l.written = p.head("date");
        }
        self.part(&p, &mut l, depth);
        l
    }

    fn part(&mut self, p: &Part<'_>, l: &mut Letter, depth: usize) {
        if depth > DEEPEST || self.left == 0 {
            l.lost += 1;
            return;
        }
        self.left -= 1;
        let kind = p.kind();
        if let Some(sub) = kind.main.strip_prefix("multipart/")
            && let Some(mark) = kind.get("boundary")
        {
            let parts = split(p.body, mark.as_bytes());
            return self.several(sub, &kind, &parts, l, depth);
        }
        let place = p.value("content-disposition");
        let place = place.as_ref().map_or("", |p| p.main.as_str());
        let name = p.name(&kind);
        let b = p.bytes();
        match kind.main.as_str() {
            "message/rfc822" | "message/global" => {
                l.inside.push(self.letter(&b, depth + 1));
                return;
            }
            "application/pkcs7-mime" | "application/x-pkcs7-mime" => {
                match super::sealed(&b) {
                    Some(own) => self.part(&Part::new(&own), l, depth + 1),
                    None => l.locked = true,
                }
                return;
            }
            "application/pgp-encrypted" => {
                l.locked = true;
                return;
            }
            "application/pkcs7-signature"
            | "application/x-pkcs7-signature"
            | "application/pgp-signature" => return,
            "application/ms-tnef" | "application/vnd.ms-tnef" => {
                if tnef::read(&b, l) {
                    return;
                }
            }
            "text/calendar" => {
                let text = decode(&b, kind.get("charset"));
                l.events.extend(calendar::events(&text));
                if name.is_none() {
                    return;
                }
            }
            _ => {}
        }
        let texts = matches!(
            kind.main.as_str(),
            "" | "text" | "text/plain" | "text/html" | "text/enriched"
        );
        if texts
            && place != "attachment"
            && (name.is_none() || l.bodies.is_empty() && place != "inline")
        {
            let label = kind.get("charset");
            if kind.main == "text/html" {
                l.bodies.push(Body::Html(page(&b, label)));
                return;
            }
            let found = uuencoded(&b);
            let mut text = Vec::new();
            let mut at = 0;
            for (name, data, r) in found {
                text.extend_from_slice(&b[at..r.start]);
                at = r.end;
                l.files.push(File {
                    name,
                    data,
                    ..File::default()
                });
            }
            text.extend_from_slice(&b[at..]);
            let text = decode(&text, label);
            let text = words::even(&text);
            let text = match kind.get("format") {
                Some(f) if f.eq_ignore_ascii_case("flowed") => {
                    let tight = kind
                        .get("delsp")
                        .is_some_and(|d| d.eq_ignore_ascii_case("yes"));
                    flowed(&text, tight)
                }
                _ => text.into_owned(),
            };
            // 空的一段（别的软件加的尾巴）不占地方。
            if !text.trim().is_empty() || l.bodies.is_empty() {
                l.bodies.push(Body::Text(text));
            }
            return;
        }
        let id = p.head("content-id");
        let id = id.map(|i| i.trim_matches(['<', '>', ' ']).to_owned());
        l.files.push(File {
            name: name.unwrap_or_default(),
            kind: kind.main,
            id,
            place: p.head("content-location"),
            data: b.into_owned(),
            size: None,
        });
    }

    fn several(&mut self, sub: &str, kind: &Value, parts: &[&[u8]], l: &mut Letter, depth: usize) {
        let parts: Vec<Part<'_>> = parts.iter().map(|b| Part::new(b)).collect();
        match sub {
            "alternative" => {
                // 同样的内容写了几遍，越往后越好；看得懂的最后一份，有网页的先用网页。
                let mut best: Option<(u8, Vec<Body>)> = None;
                let mut events = Vec::new();
                for p in &parts {
                    let mut own = Letter::default();
                    self.part(p, &mut own, depth + 1);
                    let rank = own.bodies.iter().map(Body::rank).max().unwrap_or(0);
                    if rank > 0 && best.as_ref().is_none_or(|b| rank >= b.0) {
                        best = Some((rank, std::mem::take(&mut own.bodies)));
                    }
                    events = if own.events.is_empty() {
                        events
                    } else {
                        std::mem::take(&mut own.events)
                    };
                    l.files.append(&mut own.files);
                    l.inside.append(&mut own.inside);
                    l.locked |= own.locked;
                    l.lost += own.lost;
                }
                l.bodies.extend(best.into_iter().flat_map(|b| b.1));
                l.events.extend(events);
            }
            "related" => {
                let start = kind
                    .get("start")
                    .map(|s| s.trim_matches(['<', '>']).to_owned());
                let id = |p: &Part<'_>| {
                    p.head("content-id")
                        .map(|i| i.trim_matches(['<', '>']).to_owned())
                };
                let first =
                    start.and_then(|s| parts.iter().position(|p| id(p).as_deref() == Some(&s)));
                let first = first.unwrap_or(0);
                let order = parts.get(first).into_iter().chain(
                    parts
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| *i != first)
                        .map(|(_, p)| p),
                );
                for p in order {
                    self.part(p, l, depth + 1);
                }
            }
            "encrypted" => {
                // PGP：第一段是说明，第二段是加了密的内容。
                l.locked = true;
            }
            "signed" => {
                if let Some(p) = parts.first() {
                    self.part(p, l, depth + 1);
                }
            }
            _ => {
                for p in &parts {
                    self.part(p, l, depth + 1);
                }
            }
        }
    }
}

/// 用一行 `--记号` 隔开的几段。
fn split<'a>(b: &'a [u8], mark: &[u8]) -> Vec<&'a [u8]> {
    let mark = [b"--", mark.trim_ascii_end()].concat();
    let mut out = Vec::new();
    let mut from: Option<usize> = None;
    let mut at = 0;
    while let Some(i) = memchr::memmem::find(&b[at..], &mark).map(|i| at + i) {
        at = i + mark.len();
        if i > 0 && !matches!(b[i - 1], b'\n' | b'\r') {
            continue;
        }
        let last = b[at..].starts_with(b"--");
        let tail = if last { at + 2 } else { at };
        let line = memchr::memchr2(b'\n', b'\r', &b[tail..]).map_or(b.len(), |e| tail + e);
        // 后面还有别的字：是另一个更长的记号。
        if !b[tail..line].trim_ascii().is_empty() {
            continue;
        }
        if let Some(f) = from {
            // 记号前面的换行属于记号。
            let end = i.saturating_sub(1).max(f);
            let end = if end > f && b[end - 1] == b'\r' && b[end] == b'\n' {
                end - 1
            } else {
                end
            };
            out.push(&b[f..end]);
        }
        let step = if b[line..].starts_with(b"\r\n") { 2 } else { 1 };
        at = (line + step).min(b.len());
        from = Some(at);
        if last {
            return out;
        }
    }
    // 没有写完的，剩下的都算最后一段。
    if let Some(f) = from.filter(|f| *f < b.len()) {
        out.push(&b[f..]);
    }
    out
}

/// 网页写的正文：信头没说编码的，看网页自己说的。
fn page(b: &[u8], label: Option<&str>) -> String {
    if label.is_some() {
        return decode(b, label);
    }
    let head = String::from_utf8_lossy(&b[..b.len().min(4096)]).to_ascii_lowercase();
    let own = head.split_once("charset=").map(|(_, r)| {
        let r = r.trim_start_matches(['"', '\'', ' ']);
        let end = r.find(|c: char| !(c.is_ascii_alphanumeric() || "-_:.".contains(c)));
        r[..end.unwrap_or(r.len())].to_owned()
    });
    decode(b, own.as_deref())
}

/// 行末留着空格的，和下一行是同一段。`tight`：接起来时空格不要。
fn flowed(text: &str, tight: bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut open: Option<usize> = None;
    for line in text.split('\n') {
        let body = line.trim_start_matches('>');
        let depth = line.len() - body.len();
        let body = body.strip_prefix(' ').unwrap_or(body);
        let sign = body == "-- ";
        let joins = open == Some(depth) && !sign;
        if !joins {
            if open.is_some() || !out.is_empty() {
                out.push('\n');
            }
            for _ in 0..depth {
                out.push('>');
            }
            if depth > 0 {
                out.push(' ');
            }
        }
        let more = body.ends_with(' ') && !sign;
        out.push_str(if more && tight {
            &body[..body.len() - 1]
        } else {
            body
        });
        open = more.then_some(depth);
    }
    out
}
