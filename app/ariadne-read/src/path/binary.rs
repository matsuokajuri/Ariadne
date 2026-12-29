//! 二进制的 G-code（`.bgcode`）：一块块压缩过的文字，解开还是 G-code。

/// 解开以后一共最多多大。
const MOST: usize = 2 << 30;

pub fn sniff(b: &[u8]) -> bool {
    b.starts_with(b"GCDE")
}

/// 拼回来的文字，和是不是完整的。
pub fn text(b: &[u8]) -> Option<(Vec<u8>, bool)> {
    let n2 = |at: usize| Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?));
    let n4 = |at: usize| Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?));
    // 版本，后面一项说每块末尾有没有校验值。
    let tail = if n2(8)? == 1 { 4 } else { 0 };
    let mut at = 10;
    let mut out = Vec::new();
    let mut whole = true;
    while at < b.len() {
        let block = || {
            let (kind, packed, long) = (n2(at)?, n2(at + 2)?, n4(at + 4)? as usize);
            let (stored, mut from) = match packed {
                0 => (long, at + 8),
                _ => (n4(at + 8)? as usize, at + 12),
            };
            // 缩略图写着宽高，别的写着用的什么编码。
            let coding = n2(from)?;
            from += if kind == 5 { 6 } else { 2 };
            let data = b.get(from..from.checked_add(stored)?)?;
            Some((kind, packed, long, coding, data, from + stored + tail))
        };
        let Some((kind, packed, long, coding, data, next)) = block() else {
            whole = false;
            break;
        };
        at = next;
        if kind == 5 || out.len() + long.min(MOST) > MOST {
            whole &= kind == 5;
            continue;
        }
        let plain = match packed {
            0 => data.to_vec(),
            1 => inflated(data, long),
            2 => shrunk(data, 11, long),
            3 => shrunk(data, 12, long),
            _ => Vec::new(),
        };
        whole &= plain.len() == long;
        if kind == 1 {
            match coding {
                0 => out.extend_from_slice(&plain),
                _ => unmeat(&plain, &mut out),
            }
        } else {
            // 一行一项的设置，写成注释的样子，和普通的 G-code 一样读。
            for l in plain.split(|c| *c == b'\n').filter(|l| !l.is_empty()) {
                out.extend_from_slice(b"; ");
                out.extend_from_slice(l);
                out.push(b'\n');
            }
        }
        out.push(b'\n');
    }
    (!out.is_empty()).then_some((out, whole))
}

fn inflated(d: &[u8], long: usize) -> Vec<u8> {
    use std::io::Read;
    let mut out = Vec::new();
    let _ = flate2::read::ZlibDecoder::new(d)
        .take(long as u64)
        .read_to_end(&mut out);
    out
}

/// heatshrink：一位说明是原样的一个字，还是照抄前面的一段。
fn shrunk(d: &[u8], window: u32, long: usize) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::with_capacity(long.min(1 << 24));
    let (mut held, mut have, mut left) = (0u32, 0u32, d.iter());
    let mut bits = |n: u32| {
        while have < n {
            held = held << 8 | u32::from(*left.next()?);
            have += 8;
        }
        have -= n;
        Some(held >> have & ((1 << n) - 1))
    };
    while out.len() < long {
        let Some(literal) = bits(1) else { break };
        if literal == 1 {
            let Some(c) = bits(8) else { break };
            out.push(c as u8);
            continue;
        }
        let (Some(back), Some(n)) = (bits(window), bits(4)) else {
            break;
        };
        for _ in 0..=n {
            // 往前超出开头的当成 0。
            let from = out.len().checked_sub(back as usize + 1);
            out.push(from.map_or(0, |i| out[i]));
        }
    }
    out.truncate(long);
    out
}

/// MeatPack：常用的 15 个字各占半个字节。
fn unmeat(d: &[u8], out: &mut Vec<u8>) {
    let (mut on, mut tight) = (false, false);
    // 连着两个 0xFF 后面是一条命令。
    let (mut marks, mut command) = (0, false);
    // 还有几个原样的字；它后面跟着的第二个字。
    let (mut plain, mut second) = (0, None::<u8>);
    let half = |c: u8, tight: bool| match c {
        0..=9 => b'0' + c,
        10 => b'.',
        11 if tight => b'E',
        11 => b' ',
        12 => b'\n',
        13 => b'G',
        _ => b'X',
    };
    let mut take = |c: u8, on: bool, tight: bool| {
        if !on {
            out.push(c);
        } else if plain > 0 {
            out.push(c);
            out.extend(second.take());
            plain -= 1;
        } else {
            let (low, high) = (c & 15, c >> 4);
            match (low, high) {
                (15, 15) => plain = 2,
                (15, h) => (plain, second) = (1, Some(half(h, tight))),
                (l, h) => {
                    let l = half(l, tight);
                    out.push(l);
                    // 换行后面那半个是凑数的。
                    if l != b'\n' {
                        match h {
                            15 => plain = 1,
                            h => out.push(half(h, tight)),
                        }
                    }
                }
            }
        }
    };
    for &c in d {
        if c == 0xFF {
            if marks == 1 {
                (marks, command) = (0, true);
            } else {
                marks = 1;
            }
            continue;
        }
        if command {
            command = false;
            match c {
                251 => on = true,
                250 => on = false,
                249 => (on, tight) = (false, false),
                247 => tight = true,
                246 => tight = false,
                _ => {}
            }
            continue;
        }
        if marks == 1 {
            marks = 0;
            take(0xFF, on, tight);
        }
        take(c, on, tight);
    }
}

#[cfg(test)]
pub(super) mod made {
    /// 照同样的规矩压一遍，测试用。
    pub fn meat(text: &str) -> Vec<u8> {
        let half = |c: u8| match c {
            b'0'..=b'9' => c - b'0',
            b'.' => 10,
            b' ' => 11,
            b'\n' => 12,
            b'G' => 13,
            b'X' => 14,
            _ => 15,
        };
        let mut out = vec![0xFF, 0xFF, 251];
        let b = text.as_bytes();
        let mut i = 0;
        while i < b.len() {
            let a = b[i];
            if a == b'\n' {
                out.push(12);
                i += 1;
                continue;
            }
            let c = b.get(i + 1).copied().unwrap_or(b'\n');
            out.push(half(a) | half(c) << 4);
            out.extend([a, c].into_iter().filter(|c| half(*c) == 15));
            i += 2;
        }
        out
    }
}
