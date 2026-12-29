//! 解开 bzip2。

struct Bits<'a> {
    b: &'a [u8],
    at: usize,
    hold: u64,
    have: u32,
}

impl Bits<'_> {
    fn take(&mut self, n: u32) -> Option<u32> {
        while self.have < n {
            let v = self.b.get(self.at)?;
            self.at += 1;
            self.hold = self.hold << 8 | u64::from(*v);
            self.have += 8;
        }
        self.have -= n;
        Some((self.hold >> self.have & ((1 << n) - 1)) as u32)
    }

    fn bit(&mut self) -> Option<bool> {
        self.take(1).map(|v| v == 1)
    }
}

/// 一张哈夫曼表。
struct Code {
    /// 每种长度最大的一个码，后面多一位的地方；每种长度从第几个数起。
    most: [i64; 22],
    from: [i64; 22],
    list: Vec<u16>,
}

impl Code {
    fn new(sizes: &[u8]) -> Code {
        let mut list = Vec::with_capacity(sizes.len());
        let mut c = Code {
            most: [-1; 22],
            from: [0; 22],
            list: Vec::new(),
        };
        let mut code = 0i64;
        for n in 1..=20usize {
            let count = sizes.iter().filter(|s| usize::from(**s) == n).count() as i64;
            c.from[n] = list.len() as i64 - code;
            code += count;
            c.most[n] = if count == 0 { -1 } else { code - 1 };
            list.extend(
                (0..sizes.len() as u16).filter(|i| usize::from(sizes[usize::from(*i)]) == n),
            );
            code <<= 1;
        }
        c.list = list;
        c
    }

    fn next(&self, r: &mut Bits<'_>) -> Option<u16> {
        let mut v = 0i64;
        for n in 1..=20 {
            v = v << 1 | i64::from(r.take(1)?);
            if v <= self.most[n] {
                return self
                    .list
                    .get(usize::try_from(v + self.from[n]).ok()?)
                    .copied();
            }
        }
        None
    }
}

/// 解开，最多 `most` 个字节；坏了的给出坏之前的。
pub fn unpack(b: &[u8], most: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut r = Bits {
        b,
        at: 0,
        hold: 0,
        have: 0,
    };
    while r.take(24) == Some(0x42_5A68) {
        let Some(level) = r.take(8).filter(|l| (0x31..=0x39).contains(l)) else {
            break;
        };
        while block(&mut r, (level as usize - 0x30) * 100_000, &mut out, most).is_some() {}
        if out.len() >= most {
            break;
        }
        // 一份完了，从下一个字节起可以再接一份。
        r.have -= r.have % 8;
    }
    out.truncate(most);
    out
}

fn block(r: &mut Bits<'_>, room: usize, out: &mut Vec<u8>, most: usize) -> Option<()> {
    let mark = (r.take(24)?, r.take(24)?);
    r.take(32)?;
    if mark != (0x31_4159, 0x26_5359) || out.len() >= most {
        return None;
    }
    // 很老的版本会把太有规律的内容先打乱，早就不用了，也没有见过。
    if r.bit()? {
        return None;
    }
    let start = r.take(24)? as usize;
    let used = r.take(16)?;
    let mut bytes = Vec::new();
    for i in 0..16 {
        if used >> (15 - i) & 1 == 1 {
            let part = r.take(16)?;
            bytes.extend(
                (0..16u32)
                    .filter(|k| part >> (15 - k) & 1 == 1)
                    .map(|k| (i * 16 + k) as u8),
            );
        }
    }
    let kinds = bytes.len() + 2;
    let tables = r.take(3)? as usize;
    let picks = r.take(15)? as usize;
    if !(2..=6).contains(&tables) || bytes.is_empty() {
        return None;
    }
    let mut order: Vec<u8> = (0..tables as u8).collect();
    let mut chosen = Vec::with_capacity(picks);
    for _ in 0..picks {
        let mut k = 0;
        while r.bit()? {
            k += 1;
        }
        if k >= tables {
            return None;
        }
        order[..=k].rotate_right(1);
        chosen.push(usize::from(order[0]));
    }
    let mut codes = Vec::with_capacity(tables);
    for _ in 0..tables {
        let mut n = r.take(5)?;
        let mut sizes = Vec::with_capacity(kinds);
        for _ in 0..kinds {
            while r.bit()? {
                n = if r.bit()? { n.checked_sub(1)? } else { n + 1 };
            }
            if !(1..=20).contains(&n) {
                return None;
            }
            sizes.push(n as u8);
        }
        codes.push(Code::new(&sizes));
    }
    // 一段段的数，换回字节。
    let mut v: Vec<u32> = Vec::new();
    let (mut run, mut step) = (0usize, 1usize);
    'all: for t in chosen {
        for _ in 0..50 {
            let s = usize::from(codes[t].next(r)?);
            if s < 2 {
                run += step << s;
                step <<= 1;
                if run > room {
                    return None;
                }
                continue;
            }
            v.extend(std::iter::repeat_n(u32::from(bytes[0]), run));
            (run, step) = (0, 1);
            if v.len() > room {
                return None;
            }
            if s == kinds - 1 {
                break 'all;
            }
            bytes[..s].rotate_right(1);
            v.push(u32::from(bytes[0]));
        }
    }
    if start >= v.len() {
        return None;
    }
    // 倒着排过序的，排回来。
    let mut sums = [0u32; 256];
    for c in &v {
        sums[*c as usize] += 1;
    }
    let mut total = 0;
    for s in &mut sums {
        total += std::mem::replace(s, total);
    }
    for i in 0..v.len() {
        let c = (v[i] & 0xFF) as usize;
        let to = sums[c] as usize;
        v[to] |= (i as u32) << 8;
        sums[c] += 1;
    }
    let mut at = v[start] >> 8;
    let (mut last, mut same) = (None, 0);
    for _ in 0..v.len() {
        let e = v[at as usize];
        at = e >> 8;
        let c = e as u8;
        if same == 4 {
            // 连着四个一样的，后面跟着还有几个。
            out.extend(std::iter::repeat_n(last.unwrap_or(0), c.into()));
            same = 0;
            last = None;
            continue;
        }
        same = if last == Some(c) { same + 1 } else { 1 };
        last = Some(c);
        out.push(c);
        if out.len() > most {
            return None;
        }
    }
    Some(())
}
