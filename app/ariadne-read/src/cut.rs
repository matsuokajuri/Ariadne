//! 文件是不是断在半路（没下载完、没拷完）：看文件自己记着的长度，和实际有多长对不对得上。
//!
//! 只看文件头和几处记长度的地方，不通读。拿不准的一律当成完整的。

fn u32be(b: &[u8], i: usize) -> Option<u64> {
    Some(u32::from_be_bytes(b.get(i..i.checked_add(4)?)?.try_into().ok()?).into())
}
fn u32le(b: &[u8], i: usize) -> Option<u64> {
    Some(u32::from_le_bytes(b.get(i..i.checked_add(4)?)?.try_into().ok()?).into())
}
fn u64be(b: &[u8], i: usize) -> Option<u64> {
    Some(u64::from_be_bytes(
        b.get(i..i.checked_add(8)?)?.try_into().ok()?,
    ))
}
fn u64le(b: &[u8], i: usize) -> Option<u64> {
    Some(u64::from_le_bytes(
        b.get(i..i.checked_add(8)?)?.try_into().ok()?,
    ))
}

pub fn short(b: &[u8]) -> bool {
    check(b).unwrap_or(false)
}

fn check(b: &[u8]) -> Option<bool> {
    let len = b.len() as u64;
    let head = b.get(..12)?;
    let past = |size: u64, extra: u64| Some(size.checked_add(extra)? > len);
    if is_words(b) {
        return None;
    }
    if let Some(cut) = metafile(b) {
        return Some(cut);
    }
    match head {
        [b'R', b'I', b'F', b'F', ..] => riff(b),
        [b'R', b'F', b'6', b'4', ..] => past(u64le(b, 20)?, 8),
        [b'F', b'O', b'R', b'M', ..] => past(u32be(b, 4)?, 8),
        [b'A', b'T', b'&', b'T', b'F', b'O', b'R', b'M', ..] => past(u32be(b, 8)?, 12),
        [b'F', b'R', b'M', b'8', ..] => past(u64be(b, 4)?, 12),
        [b'D', b'S', b'D', b' ', ..] => past(u64le(b, 12)?, 0),
        [b'g', b'l', b'T', b'F', ..] => past(u32le(b, 8)?, 0),
        [b'.', b's', b'n', b'd', ..] => {
            let size = u32be(b, 8).filter(|&n| n != 0xFFFF_FFFF)?;
            past(size, u32be(b, 4)?)
        }
        [b'M', b'T', b'h', b'd', ..] => midi(b),
        [b'O', b'g', b'g', b'S', ..] => ogg(b),
        [b'F', b'L', b'V', 1, ..] => flv(b),
        [b'G', b'I', b'F', b'8', ..] => gif(b),
        [0x89, b'P', b'N', b'G', ..] => png(b),
        [b'I', b'T', b'S', b'F', ..] => {
            // 有的做出来就比写的少一两个字节，内容不缺；真解不开的页另外会说。
            let at = usize::try_from(u64le(b, 0x38)?).ok()?;
            past(u64le(b, at.checked_add(8)?)?.saturating_sub(16), 0)
        }
        [b'%', b'P', b'D', b'F', ..] => pdf(b),
        // 表格搬家用的 DIF 和 SYLK，最后一条是 `EOD`、`E`。
        [b'T', b'A', b'B', b'L', b'E', b'\r' | b'\n', ..] => {
            let end = &b[b.len().saturating_sub(64)..];
            Some(memchr::memmem::rfind(end, b"EOD").is_none())
        }
        [b'I', b'D', b';', ..] => {
            let end = b.trim_ascii_end();
            Some(!end.ends_with(b"\nE") && !end.ends_with(b"\rE") && !b.ends_with(b"\n"))
        }
        [0x1A, 0x45, 0xDF, 0xA3, ..] => matroska(b),
        [0x30, 0x26, 0xB2, 0x75, ..] => asf(b),
        [b'P', b'K', 3, 4, ..] => {
            // 压缩包（docx、epub……）的目录在最后面。
            let end = &b[b.len().saturating_sub(70_000)..];
            Some(memchr::memmem::rfind(end, b"PK\x05\x06").is_none())
        }
        [0xD0, 0xCF, 0x11, 0xE0, ..] => compound(b),
        [b'c', b'a', b'f', b'f', ..] => caf(b),
        [b'T', b'T', b'A', b'1', ..] => tta(b),
        [b'{', b'\\', b'r', b't', b'f', ..] => {
            let last = b.iter().rfind(|c| !c.is_ascii_whitespace() && **c != 0);
            Some(last != Some(&b'}'))
        }
        [0, 1, 0, 0, 0, _, ..] | [b'O', b'T', b'T', b'O', 0, _, ..] => font(b),
        [6, 0x0E, 0x2B, 0x34, 2, 5, 1, 1, ..] => mxf(b),
        _ if b.get(60..68) == Some(b"BOOKMOBI") => {
            let n = usize::from(u16::from_be_bytes([b[76], b[77]]));
            past(u32be(b, 78 + 8 * n.checked_sub(1)?)?, 0)
        }
        [b'I', b'I', b'*', 0, ..] => past(u32le(b, 4)?, 2),
        [b'M', b'M', 0, b'*', ..] => past(u32be(b, 4)?, 2),
        [b'I', b'I', b'+', 0, ..] => past(u64le(b, 8)?, 8),
        [b'M', b'M', 0, b'+', ..] => past(u64be(b, 8)?, 8),
        [b'M', b'A', b'C', b' ', ..] => ape(b),
        [b'D', b'K', b'I', b'F', ..] => {
            let head = u16::from_le_bytes([*b.get(6)?, *b.get(7)?]);
            let mut at = u64::from(head);
            while at < b.len() as u64 {
                at += 12 + u32le(b, usize::try_from(at).ok()?).unwrap_or(0);
            }
            Some(at > b.len() as u64)
        }
        [b'I', b'M', b'P', b'M', ..] => module(b, it_end(b)?),
        _ if b.starts_with(b"Extended Module: ") => module(b, xm_end(b)?),
        _ if b.get(44..48) == Some(b"SCRM") => module(b, s3m_end(b)?),
        _ if b.get(1080..1084).is_some_and(|s| mod_channels(s).is_some()) => module(b, mod_end(b)?),
        [3 | 0x30..=0x32 | 0x83 | 0x8B | 0xF5, _, 1..=12, 1..=31, ..] => table(b),
        _ if xml_start(b) => xml(b),
        _ if dxf_start(b) => {
            let end = &b[b.len().saturating_sub(256)..];
            Some(memchr::memmem::rfind(end, b"EOF").is_none())
        }
        [b'I', b'D', b'3', ..] | [0xFF, 0xE0..=0xFF, ..] => mp3(b),
        _ if boxes_start(b) => boxes(b),
        _ => packets(b, 0, 188).or_else(|| packets(b, 4, 192)),
    }
}

/// 图元文件：写明的长度比实际的长，末尾也没有“到此为止”那一条。
fn metafile(b: &[u8]) -> Option<bool> {
    let len = b.len() as u64;
    if b.starts_with(&[1, 0, 0, 0]) && b.get(40..44) == Some(b" EMF") {
        let end = b.get(b.len().checked_sub(20)?..)?;
        return Some(u32le(b, 48)? > len && end.get(..4) != Some(&[14, 0, 0, 0]));
    }
    let at = match b.get(..6)? {
        [0xD7, 0xCD, 0xC6, 0x9A, ..] => 22,
        [1 | 2, 0, 9, 0, 0, 1 | 3] => 0,
        _ => return None,
    };
    let size = u32le(b, at + 6)? * 2 + at as u64;
    Some(size > len && !b.ends_with(&[3, 0, 0, 0, 0, 0]))
}

/// 一份文字，开头碰巧和某种格式的记号一样（“MAC 地址”“FORM 1099”）。那些格式的记号后面
/// 紧跟着长度，不会一直是字。
fn is_words(b: &[u8]) -> bool {
    const MARKS: [&[u8]; 21] = [
        b"RIFF",
        b"RF64",
        b"FORM",
        b"AT&TFORM",
        b"FRM8",
        b"DSD ",
        b"glTF",
        b".snd",
        b"MThd",
        b"OggS",
        b"FLV",
        b"GIF8",
        b"ITSF",
        b"caff",
        b"TTA1",
        b"OTTO",
        b"MAC ",
        b"DKIF",
        b"IMPM",
        b"ID3",
        b"PK",
    ];
    let word = |c: &u8| matches!(c, b'\t' | b'\n' | b'\r' | 0x20..=0x7E | 0x80..);
    MARKS.iter().any(|m| b.starts_with(m)) && b[..b.len().min(32)].iter().all(word)
}

/// 老的 Office 文档：分成一格一格的，开头记着哪些格子里是目录。
fn compound(b: &[u8]) -> Option<bool> {
    let shift = u32::from(*b.get(30)?);
    if !(7..=16).contains(&shift) {
        return None;
    }
    let past = |sector: u64| (sector + 1) << shift >= b.len() as u64;
    let tables = (u32le(b, 44)? as usize).min(109);
    let used = (0..tables).filter_map(|i| u32le(b, 76 + 4 * i));
    let used = used.chain(u32le(b, 48)).filter(|&s| s < 0xFFFF_FFFA);
    Some(used.into_iter().any(past))
}

/// 一段一段的，每段开头写着多长；最后一段声音可以写 -1，到文件末尾为止。
fn caf(b: &[u8]) -> Option<bool> {
    let mut at = 8u64;
    while at < b.len() as u64 {
        let i = usize::try_from(at).ok()?;
        let size = u64be(b, i + 4)?;
        if size == u64::MAX {
            return Some(false);
        }
        at = at.checked_add(12)?.checked_add(size)?;
    }
    Some(at > b.len() as u64)
}

/// 3.98 以后的开头写着每一部分各有多长。
fn ape(b: &[u8]) -> Option<bool> {
    if u16::from_le_bytes([*b.get(4)?, *b.get(5)?]) < 3980 {
        return None;
    }
    // 开头、参数、跳转表、原来 WAV 的头、声音、声音长度的高位、原来 WAV 的尾。
    let part = |at| u32le(b, at);
    let sound = part(24)? | part(28)? << 32;
    let rest = part(8)? + part(12)? + part(16)? + part(20)? + part(32)?;
    Some(sound.checked_add(rest)? > b.len() as u64)
}

/// dBASE 数据表：开头写着有多少行、一行多长。
fn table(b: &[u8]) -> Option<bool> {
    let word = |at: usize| Some(u16::from_le_bytes([*b.get(at)?, *b.get(at + 1)?]));
    let (head, line) = (usize::from(word(8)?), u64::from(word(10)?));
    // 列的说明以 0x0D 结尾，Visual FoxPro 的后面还有 263 个字节。
    let ends = |n: usize| head.checked_sub(n).and_then(|i| b.get(i)) == Some(&0x0D);
    if head < 33 || line < 2 || !(ends(1) || ends(2) || ends(264)) {
        return None;
    }
    Some(head as u64 + u32le(b, 4)? * line > b.len() as u64)
}

/// 模块音乐：`end` 是照开头写的，最后一段采样该在哪儿结束。
///
/// 流传的文件里末尾少几个字节的不少，听不出来，不算。
fn module(b: &[u8], end: u64) -> Option<bool> {
    Some(end > b.len() as u64 + (end / 64).max(16))
}

fn mod_channels(sign: &[u8]) -> Option<u64> {
    Some(match sign {
        b"M.K." | b"M!K!" | b"M&K!" | b"FLT4" | b"4CHN" => 4,
        b"6CHN" => 6,
        b"8CHN" | b"CD81" | b"OKTA" => 8,
        _ => return None,
    })
}

fn mod_end(b: &[u8]) -> Option<u64> {
    let patterns = u64::from(*b.get(952..1080)?.iter().max()?) + 1;
    let long = |i: usize| u64::from(u16::from_be_bytes([b[42 + 30 * i], b[43 + 30 * i]])) * 2;
    let samples: u64 = (0..31).map(long).sum();
    Some(1084 + patterns * 256 * mod_channels(&b[1080..1084])? + samples)
}

fn s3m_end(b: &[u8]) -> Option<u64> {
    let word = |at: usize| {
        Some(usize::from(u16::from_le_bytes([
            *b.get(at)?,
            *b.get(at + 1)?,
        ])))
    };
    let (orders, n) = (word(32)?, word(34)?);
    let mut end = 0;
    for i in 0..n {
        let at = word(96 + orders + 2 * i)? * 16;
        // 采样的说明都在前面；连这个都没有，那就是断了。
        let Some(h) = b.get(at..at + 80) else {
            return Some(at as u64 * 2 + 4096);
        };
        if h[0] == 1 {
            let from = (u64::from(h[13]) << 16 | u64::from(h[15]) << 8 | u64::from(h[14])) * 16;
            let wide = u64::from(h[31] >> 2 & 1) + u64::from(h[31] >> 1 & 1);
            end = end.max(from + (u32le(h, 16)? << wide));
        }
    }
    Some(end)
}

fn it_end(b: &[u8]) -> Option<u64> {
    let word = |at: usize| {
        Some(usize::from(u16::from_le_bytes([
            *b.get(at)?,
            *b.get(at + 1)?,
        ])))
    };
    let (orders, instruments, n) = (word(32)?, word(34)?, word(36)?);
    let mut end = 0;
    for i in 0..n {
        let at = u32le(b, 192 + orders + 4 * instruments + 4 * i)?;
        let i = usize::try_from(at).ok()?;
        let Some(h) = b.get(i..i.checked_add(80)?) else {
            return Some(at * 2 + 4096);
        };
        if h.starts_with(b"IMPS") && h[18] & 1 != 0 {
            // 压缩过的不知道占多少，只看从哪儿开始。
            let long = if h[18] & 8 != 0 { 0 } else { u32le(h, 48)? };
            let wide = u64::from(h[18] >> 1 & 1) + u64::from(h[18] >> 2 & 1);
            end = end.max(u32le(h, 72)? + (long << wide));
        }
    }
    Some(end)
}

fn xm_end(b: &[u8]) -> Option<u64> {
    let long = |at: u64| u32le(b, usize::try_from(at).ok()?);
    let word = |at: u64| {
        let i = usize::try_from(at).ok()?;
        Some(u64::from(u16::from_le_bytes([*b.get(i)?, *b.get(i + 1)?])))
    };
    let mut at = 60 + long(60)?;
    // 断在哪一段说明里都一样是断了。
    let cut = Some(b.len() as u64 * 2 + 4096);
    for _ in 0..word(70)? {
        let (Some(head), Some(body)) = (long(at), word(at + 7)) else {
            return cut;
        };
        at += head + body;
    }
    for _ in 0..word(72)? {
        let (Some(head), Some(n)) = (long(at), word(at + 27)) else {
            return cut;
        };
        at += head;
        if n == 0 {
            continue;
        }
        let mut sound = 0;
        for k in 0..n {
            let Some(size) = long(at + 40 * k) else {
                return cut;
            };
            sound += size;
        }
        at += 40 * n + sound;
    }
    Some(at)
}

/// 开头有一张表，写着每一帧多长。
fn tta(b: &[u8]) -> Option<bool> {
    let (rate, samples) = (u32le(b, 10)?, u32le(b, 14)?);
    let frames = samples.div_ceil((rate * 256 / 245).max(1)) as usize;
    let table = b.get(22..)?.chunks_exact(4).take(frames);
    if table.len() < frames {
        return Some(true);
    }
    let sound: u64 = table.filter_map(|c| u32le(c, 0)).sum();
    Some(22 + 4 * (frames as u64 + 1) + sound > b.len() as u64)
}

/// 字体：开头列着每张表在哪儿、多长。
fn font(b: &[u8]) -> Option<bool> {
    let n = usize::from(b[5]);
    let mut tables = b.get(12..12 + 16 * n)?.chunks_exact(16);
    Some(tables.any(|t| {
        let end = u32be(t, 8).zip(u32be(t, 12)).map(|(at, len)| at + len);
        end.is_some_and(|e| e > b.len() as u64)
    }))
}

fn mxf(b: &[u8]) -> Option<bool> {
    let long = *b.get(16)?;
    let at = 17
        + if long & 0x80 != 0 {
            usize::from(long & 0x7F)
        } else {
            0
        };
    // 结尾那一段从哪儿开始；没写的是零。
    Some(u64be(b, at + 24)? >= b.len() as u64)
}

/// 写成文字的图纸，最后一定有 `EOF`。
fn dxf_start(b: &[u8]) -> bool {
    let head = &b[..b.len().min(4096)];
    let first = head
        .trim_ascii_start()
        .split(|c| c.is_ascii_whitespace())
        .next();
    matches!(first, Some(b"0" | b"999")) && memchr::memmem::find(head, b"SECTION").is_some()
}

fn xml_start(b: &[u8]) -> bool {
    let b = b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(b);
    let b = b.trim_ascii_start();
    b.starts_with(b"<?xml") || b.starts_with(b"<svg")
}

/// 最外面那一层没有关上。网页不算，本来就可以不关。
fn xml(b: &[u8]) -> Option<bool> {
    let mut rest = b;
    let name = loop {
        rest = &rest[memchr::memchr(b'<', rest)? + 1..];
        match rest.first()? {
            b'?' => rest = &rest[memchr::memmem::find(rest, b"?>")?..],
            b'!' if rest.starts_with(b"!--") => {
                rest = &rest[memchr::memmem::find(rest, b"-->")?..];
            }
            // 开头写着是哪种文档，里面可能还有一层方括号。
            b'!' => {
                let end = memchr::memchr2(b'>', b'[', rest)?;
                let end = match rest[end] {
                    b'[' => end + memchr::memchr(b']', &rest[end..])?,
                    _ => end,
                };
                rest = &rest[end..];
            }
            _ => {
                let end = |c: &u8| c.is_ascii_whitespace() || matches!(c, b'>' | b'/');
                break &rest[..rest.iter().position(end)?];
            }
        }
    };
    if name.eq_ignore_ascii_case(b"html") {
        return None;
    }
    let close = [b"</", name].concat();
    let end = &b[b.len().saturating_sub(4096 + close.len())..];
    if memchr::memmem::rfind(end, &close).is_some() {
        return Some(false);
    }
    // 只有一个空的标签，自己就关上了。
    let tag = &rest[..memchr::memchr(b'>', rest).unwrap_or(rest.len())];
    Some(!tag.ends_with(b"/"))
}

/// WAV、AVI、WebP。边录边写、最后没来得及补上长度的不算。
fn riff(b: &[u8]) -> Option<bool> {
    let known = |n: u64| (n != 0 && n < 0x7FFF_0000).then_some(n);
    let mut at = 0;
    // 大的 AVI 是一段接一段的。
    while b.get(at..)?.starts_with(b"RIFF") {
        let end = known(u32le(b, at + 4)?)? + 8 + at as u64;
        if end > b.len() as u64 + 1 {
            return Some(true);
        }
        at = usize::try_from(end + (end & 1)).ok()?;
    }
    Some(false)
}

fn midi(b: &[u8]) -> Option<bool> {
    let mut at = 0u64;
    loop {
        let i = usize::try_from(at).ok()?;
        let name = b.get(i..i + 4)?;
        if name != b"MThd" && name != b"MTrk" {
            return Some(false);
        }
        at += 8 + u32be(b, i + 4)?;
        if at > b.len() as u64 {
            return Some(true);
        }
    }
}

/// 最后一页的内容不够它自己说的长。
fn ogg(b: &[u8]) -> Option<bool> {
    let tail = b.len().saturating_sub(70_000);
    for i in memchr::memmem::rfind_iter(&b[tail..], b"OggS") {
        let page = &b[tail + i..];
        let Some(n) = page.get(26).map(|&n| usize::from(n)) else {
            return Some(true);
        };
        if page[4] != 0 {
            continue;
        }
        let Some(sizes) = page.get(27..27 + n) else {
            return Some(true);
        };
        let size: usize = sizes.iter().map(|&s| usize::from(s)).sum();
        return Some(27 + n + size > page.len());
    }
    None
}

/// 每一段后面都记着这一段有多长；结尾处对不上就是断了。
fn flv(b: &[u8]) -> Option<bool> {
    let size = |i: usize| Some(u32be(b, i)? as usize & 0xFF_FFFF);
    let first = u32be(b, 5)? as usize + 4;
    // 有的软件不好好写这个数，那就没法判断。
    let one = size(first)?;
    if u32be(b, first + 11 + one)? as usize != one + 11 {
        return None;
    }
    let last = u32be(b, b.len() - 4)? as usize;
    let whole = (b.len() - 4)
        .checked_sub(last)
        .filter(|_| last > 11)
        .is_some_and(|i| matches!(b[i] & 0x1F, 8 | 9 | 18) && size(i) == Some(last - 11));
    Some(!whole)
}

fn gif(b: &[u8]) -> Option<bool> {
    let table = |f: u8| if f & 0x80 != 0 { 6 << (f & 7) } else { 0 };
    let mut at = 13 + table(*b.get(10)?);
    let step = |at: usize| -> Option<Option<usize>> {
        let mut at = match b.get(at) {
            Some(0x21) => at + 2,
            Some(0x2C) => at + 11 + table(*b.get(at + 9)?),
            _ => return Some(None),
        };
        loop {
            let n = usize::from(*b.get(at)?);
            at += 1 + n;
            if n == 0 {
                return Some(Some(at));
            }
        }
    };
    loop {
        match step(at) {
            Some(Some(next)) => at = next,
            Some(None) => return Some(false),
            None => return Some(true),
        }
    }
}

fn png(b: &[u8]) -> Option<bool> {
    let mut at = 8usize;
    loop {
        let (Some(n), Some(name)) = (u32be(b, at), b.get(at + 4..at + 8)) else {
            return Some(true);
        };
        if !name.iter().all(u8::is_ascii_alphabetic) {
            return None;
        }
        at = at.checked_add(12 + n as usize)?;
        if at > b.len() {
            return Some(true);
        }
        if name == b"IEND" {
            return Some(false);
        }
    }
}

fn pdf(b: &[u8]) -> Option<bool> {
    let end = &b[b.len().saturating_sub(1 << 16)..];
    // 改过以后接在后面的一段，自己也要有结尾。
    let last = memchr::memmem::rfind(end, b"startxref");
    if last.is_none_or(|i| memchr::memmem::find(&end[i..], b" obj").is_some()) {
        return Some(true);
    }
    // 为网上边下边看排过的，开头写着总共多长；后来又改过的只会更长。
    let head = &b[..b.len().min(1024)];
    let own = memchr::memmem::find(head, b"/Linearized")?;
    let rest = &head[own..];
    let rest = &rest[memchr::memmem::find(rest, b"/L ")? + 3..];
    let digits = rest.trim_ascii_start();
    let n = digits.iter().take_while(|c| c.is_ascii_digit()).count();
    let size: usize = std::str::from_utf8(&digits[..n]).ok()?.parse().ok()?;
    Some(size > b.len())
}

/// MKV、WebM。直播录下来的不写长度，不算。
fn matroska(b: &[u8]) -> Option<bool> {
    // 数的长短看第一个字节里最高的那个 1 在哪一位。
    let size = |i: usize| -> Option<(u64, usize)> {
        let first = *b.get(i)?;
        let n = first.leading_zeros() as usize + 1;
        if n > 8 {
            return None;
        }
        let mut v = u64::from(first) & ((1 << (8 - n)) - 1);
        for &c in b.get(i + 1..i + n)? {
            v = v << 8 | u64::from(c);
        }
        (v != (1 << (7 * n)) - 1).then_some((v, i + n))
    };
    let (n, at) = size(4)?;
    let mut at = at.checked_add(usize::try_from(n).ok()?)?;
    // 中间可能垫着空的一段。
    while b.get(at) == Some(&0xEC) {
        let (n, next) = size(at + 1)?;
        at = next.checked_add(usize::try_from(n).ok()?)?;
    }
    if b.get(at..at.checked_add(4)?)? != [0x18, 0x53, 0x80, 0x67] {
        return None;
    }
    let (n, at) = size(at + 4)?;
    Some(n.checked_add(at as u64)? > b.len() as u64)
}

/// WMV、WMA。
fn asf(b: &[u8]) -> Option<bool> {
    const ABOUT: [u8; 16] = [
        0xA1, 0xDC, 0xAB, 0x8C, 0x47, 0xA9, 0xCF, 0x11, 0x8E, 0xE4, 0x00, 0xC0, 0x0C, 0x20, 0x53,
        0x65,
    ];
    let end = usize::try_from(u64le(b, 16)?).ok()?;
    let mut at = 30usize;
    while at < end {
        if b.get(at..at + 16)? == ABOUT {
            let live = u32le(b, at + 88)? & 1 != 0;
            return Some(!live && u64le(b, at + 40)? > b.len() as u64);
        }
        at = at.checked_add(usize::try_from(u64le(b, at + 16)?).ok()?.max(24))?;
    }
    None
}

/// 开头那一帧里记着总共多少字节的才能判断。
fn mp3(b: &[u8]) -> Option<bool> {
    let mut at = 0;
    if b.starts_with(b"ID3") {
        let size = b[6..10]
            .iter()
            .fold(0, |n, &c| n << 7 | usize::from(c & 0x7F));
        at = 10 + size + if b[5] & 0x10 != 0 { 10 } else { 0 };
    }
    // 标签后面可能垫着几个零。
    let near = b.get(at..)?;
    at += near.iter().take(4096).position(|&c| c != 0)?;
    let frame = b.get(at..at.checked_add(200)?)?;
    if frame[0] != 0xFF || frame[1] & 0xE0 != 0xE0 {
        return None;
    }
    let size = [13, 21, 36].into_iter().find_map(|i| {
        let t = &frame[i..];
        if t.starts_with(b"VBRI") {
            return u32be(t, 10);
        }
        if !t.starts_with(b"Xing") && !t.starts_with(b"Info") {
            return None;
        }
        let has = u32be(t, 4)?;
        if has & 2 == 0 {
            return None;
        }
        u32be(t, if has & 1 != 0 { 12 } else { 8 })
    })?;
    // 剪过、改过标签的会差一点点。
    Some(size > (b.len() - at) as u64 + size / 200 + 4096)
}

fn boxes_start(b: &[u8]) -> bool {
    matches!(
        &b[4..8],
        b"ftyp" | b"moov" | b"mdat" | b"wide" | b"free" | b"skip" | b"jP  " | b"JXL " | b"styp"
    )
}

/// MP4、MOV、M4A、HEIC、AVIF、JPEG 2000：一盒一盒的，每盒开头写着多长。
fn boxes(b: &[u8]) -> Option<bool> {
    let mut at = 0u64;
    loop {
        let i = usize::try_from(at).ok()?;
        let name = b.get(i..i.checked_add(8)?)?.get(4..)?;
        if !name.iter().all(|&c| matches!(c, 0x20..=0x7E | 0xA9)) {
            return Some(false);
        }
        let size = match u32be(b, i)? {
            0 => return Some(false),
            1 => u64be(b, i + 8)?,
            n => n,
        };
        if size < 8 {
            return Some(false);
        }
        at = at.checked_add(size)?;
        if at > b.len() as u64 {
            return Some(true);
        }
    }
}

/// 一包一包等长的（TS、M2TS）：最后一包只有一截。正好断在两包中间的看不出来。
fn packets(b: &[u8], skip: usize, size: usize) -> Option<bool> {
    let marked = |i: usize| b.get(i * size + skip) == Some(&0x47);
    if !(0..4).all(marked) {
        return None;
    }
    Some(!b.len().is_multiple_of(size) && marked(b.len() / size))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 完整的不说，去掉末尾一截的都要说。
    #[track_caller]
    fn both(whole: &[u8], cuts: &[usize]) {
        assert!(!short(whole), "完整的");
        for &n in cuts {
            assert!(short(&whole[..whole.len() - n]), "少 {n} 个字节");
        }
    }

    #[test]
    fn a_help_book_may_lack_its_padding() {
        let mut b = vec![0; 1000];
        b[..4].copy_from_slice(b"ITSF");
        b[0x38] = 0x60;
        b[0x68..0x6A].copy_from_slice(&1002u16.to_le_bytes());
        assert!(!short(&b));
        b.truncate(900);
        assert!(short(&b));
    }

    #[test]
    fn sizes_written_in_the_file() {
        let mut wav = b"RIFF\x24\x01\0\0WAVEfmt ".to_vec();
        wav.resize(0x12C, 0);
        both(&wav, &[2, 100]);
        // 边录边写的，长度还没填。
        wav[4..8].fill(0xFF);
        assert!(!short(&wav[..100]));

        let mut mp4 = b"\0\0\0\x10ftypisom\0\0\0\0\0\0\0\x10moov\0\0\0\0\0\0\0\0".to_vec();
        mp4.extend(b"\0\0\x01\0mdat");
        mp4.resize(32 + 256, 7);
        both(&mp4, &[1, 200]);
        mp4.extend(b"\0\0\0\0");
        assert!(!short(&mp4), "QuickTime 末尾的零");

        let mut mkv = vec![0x1A, 0x45, 0xDF, 0xA3, 0x84, 1, 2, 3, 4];
        mkv.extend([0x18, 0x53, 0x80, 0x67, 0x41, 0x00]);
        mkv.resize(mkv.len() + 256, 0);
        both(&mkv, &[1, 100]);
        mkv[13] = 0x7F;
        mkv[14] = 0xFF;
        assert!(!short(&mkv[..100]), "直播录的不写长度");

        let mut ts = [[0x47u8; 1].as_slice(), &[0; 187]].concat().repeat(6);
        both(&ts, &[1, 100, 400]);
        ts.truncate(188 * 5);
        assert!(!short(&ts));
    }

    #[test]
    fn blocks_that_end_early() {
        let mut gif = b"GIF89a\x01\0\x01\0\x80\0\0".to_vec();
        gif.extend([0; 6]);
        gif.extend(b"\x21\xF9\x04\0\0\0\0\0");
        gif.extend(b"\x2C\0\0\0\0\x01\0\x01\0\0\x02\x02\x44\x01\0");
        assert!(!short(&gif), "没写结尾，但是一块不缺");
        gif.push(0x3B);
        both(&gif, &[2, 5, 18]);

        let mut ogg = b"OggS\0\x02".to_vec();
        ogg.resize(26, 0);
        ogg.extend([2, 255, 45]);
        ogg.resize(ogg.len() + 300, 1);
        let ogg = ogg.repeat(3);
        both(&ogg, &[1, 299, 320]);

        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend(b"\0\0\0\x02IDATabcrc_");
        png.extend(b"\0\0\0\0IENDcrc_");
        both(&png, &[1, 13]);

        let mut mid = b"MThd\0\0\0\x06\0\0\0\x01\0\x60".to_vec();
        mid.extend(b"MTrk\0\0\0\x20");
        mid.resize(mid.len() + 32, 0);
        both(&mid, &[1, 30]);
    }

    #[test]
    fn documents() {
        let mut pdf =
            b"%PDF-1.5\n1 0 obj<</Linearized 1/L 900/H[1 2]>>endobj\nstartxref\n0\n%%EOF".to_vec();
        pdf.resize(880, b' ');
        pdf.extend(b"\nstartxref\n1\n%%EOF\n");
        pdf.resize(900, b'\n');
        both(&pdf, &[1, 300]);
        assert!(!short(b"%PDF-1.4\n1 0 obj<<>>endobj\nstartxref\n9\n%%EOF"));
        assert!(short(b"%PDF-1.4\n1 0 obj<<>>endobj\n2 0 obj<<>>stream abc"));
    }

    #[test]
    fn text_with_tags() {
        both(
            b"<?xml version='1.0'?><!DOCTYPE a [<!-- x -->]><a><b/></a>",
            &[5],
        );
        both(
            b"<svg xmlns='http://www.w3.org/2000/svg'><g/></svg>\n",
            &[8, 12],
        );
        assert!(!short(b"<?xml version='1.0'?><!-- <b> --><a x='1'/>"));
        assert!(!short(b"<?xml version='1.0'?><html><body><p>abc"));
        both(b"{\\rtf1\\ansi abc {\\b d}}\r\n", &[4, 8]);
    }

    /// 名字和开头像某种格式，其实是一段话的，不说它不完整。
    #[test]
    fn words_that_begin_like_a_format() {
        assert!(is_words(b"MThd is how a MIDI file starts.\nThe rest is"));
        assert!(is_words("RIFF 文件由若干块组成，每一块".as_bytes()));
        assert!(!is_words(b"MThd\0\0\0\x06\0\x01\0\x02\0\x60MTrk\0\0\0\x10"));
        assert!(!is_words(b"RIFF\x24\x08\0\0WAVEfmt \x10\0\0\0\x01\0\x02\0"));
    }

    #[test]
    fn any_bytes() {
        let starts: [&[u8]; 36] = [
            b"MAC \x96\x0F",
            b"DKIF\0\0\x20\0",
            b"IMPM",
            b"Extended Module: ",
            b"\x03\x7A\x01\x01",
            b"\x30\x7A\x0C\x1F",
            b"0\nSECTION\n",
            b"II*\0",
            b"PK\x03\x04",
            b"\xD0\xCF\x11\xE0",
            b"caff",
            b"TTA1",
            b"OTTO\0\x10",
            b"\x06\x0E\x2B\x34\x02\x05\x01\x01",
            b"<?xml ",
            b"{\\rtf1",
            b"RIFF",
            b"RF64",
            b"FORM",
            b"AT&TFORM",
            b"FRM8",
            b"DSD ",
            b"glTF",
            b".snd",
            b"MThd",
            b"OggS",
            b"FLV\x01",
            b"GIF89a",
            b"\x89PNG\r\n\x1a\n",
            b"ITSF",
            b"%PDF-",
            b"\x1A\x45\xDF\xA3",
            b"\x30\x26\xB2\x75",
            b"ID3\x04",
            b"\xFF\xFB",
            b"\0\0\0\x08ftyp",
        ];
        for s in starts {
            for fill in [0, 1, 0x47, 0x7F, 0x80, 0xFF] {
                for n in [0, 1, 7, 8, 11, 12, 13, 40, 200, 700, 1200] {
                    let mut b = s.to_vec();
                    b.resize(s.len() + n, fill);
                    let _ = short(&b);
                }
            }
        }
    }
}
