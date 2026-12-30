//! 围棋网站各自的棋谱：弈城的 `.gib`、`.ngf` 和 PANDANET 的 `.ugi`。换成 SGF 的写法，后面就一样了。

use std::fmt::Write;

/// 一局：标签、让子和一手手。
struct Game {
    size: usize,
    out: String,
    moves: String,
}

impl Game {
    fn new(size: usize) -> Self {
        Self {
            size,
            out: String::new(),
            moves: String::new(),
        }
    }

    fn tag(&mut self, key: &str, value: &str) {
        let value = value.trim();
        if !value.is_empty() {
            let _ = write!(self.out, "{key}[{}]", quoted(value));
        }
    }

    /// 从左上角数起的第几列、第几行；棋盘外面的是停一手。
    fn play(&mut self, black: bool, at: Option<(usize, usize)>) {
        let key = if black { 'B' } else { 'W' };
        let _ = write!(self.moves, ";{key}[{}]", self.spot(at));
    }

    fn spot(&self, at: Option<(usize, usize)>) -> String {
        let letter = |v: usize| char::from(b'a' + v as u8);
        match at {
            Some((x, y)) if x < self.size && y < self.size => {
                format!("{}{}", letter(x), letter(y))
            }
            _ => String::new(),
        }
    }

    /// 让几个子：放在星位上。弈城的第三个子在左上角，别处在右下角。
    fn handicap(&mut self, n: usize, own: bool) {
        if !(2..=9).contains(&n) || self.size < 7 {
            return;
        }
        let near = if self.size < 13 { 2 } else { 3 };
        let (far, mid) = (self.size - 1 - near, self.size / 2);
        let mut all = vec![(far, near), (near, far)];
        let corners = match own {
            true => [(near, near), (far, far)],
            false => [(far, far), (near, near)],
        };
        all.extend(corners.iter().take(n - 2));
        if matches!(n, 5 | 7 | 9) {
            all.push((mid, mid));
        }
        if n >= 6 {
            all.extend([(near, mid), (far, mid)]);
        }
        if n >= 8 {
            all.extend([(mid, near), (mid, far)]);
        }
        let _ = write!(self.out, "HA[{n}]AB");
        for at in all {
            let _ = write!(self.out, "[{}]", self.spot(Some(at)));
        }
    }

    fn done(self) -> Option<String> {
        (!self.moves.is_empty() || self.out.contains("AB["))
            .then(|| format!("(;GM[1]SZ[{}]{}{})", self.size, self.out, self.moves))
    }
}

fn quoted(s: &str) -> String {
    s.replace('\\', "\\\\").replace(']', "\\]")
}

/// 不是这几种的给 `None`。
pub fn sgf(ext: &str, text: &str) -> Option<String> {
    match ext {
        "gib" => gib(text),
        "ngf" => ngf(text),
        _ => ugi(text),
    }
}

/// `名字 (9D)`：名字和段位。
fn ranked(s: &str) -> (&str, &str) {
    match s.trim().strip_suffix(')').and_then(|s| s.rsplit_once('(')) {
        Some((name, rank)) => (name.trim(), rank.trim()),
        None => (s.trim(), ""),
    }
}

fn gib(text: &str) -> Option<String> {
    let mut g = Game::new(19);
    let mut moves = 0;
    for line in text.lines().map(str::trim) {
        if let Some(own) = line
            .strip_prefix("\\[")
            .and_then(|l| l.strip_suffix("\\]").or(l.strip_suffix(']')))
        {
            let Some((key, v)) = own.split_once('=') else {
                continue;
            };
            match key.trim() {
                k @ ("GAMEBLACKNAME" | "GAMEWHITENAME") => {
                    let (name, rank) = ranked(v);
                    let black = k == "GAMEBLACKNAME";
                    g.tag(if black { "PB" } else { "PW" }, name);
                    g.tag(if black { "BR" } else { "WR" }, rank);
                }
                "GAMENAME" => g.tag("EV", v),
                "GAMEPLACE" => g.tag("PC", v),
                "GAMEDATE" => {
                    // `2016- 3-26-16-43-12`
                    let day: Vec<u32> = v.split('-').map_while(|n| n.trim().parse().ok()).collect();
                    if let [y, m, d, ..] = day[..] {
                        g.tag("DT", &format!("{y:04}-{m:02}-{d:02}"));
                    }
                }
                "GAMEINFOMAIN" => {
                    let of = |k: &str| {
                        let mut all = v.split(',').filter_map(|p| p.split_once(':'));
                        let one = all.find(|p| p.0.trim() == k)?.1;
                        one.trim().parse::<f64>().ok()
                    };
                    let score = of("ZIPSU").unwrap_or(0.0) / 10.0;
                    let result = match of("GRLT").map(|v| v as i64) {
                        Some(0) => format!("B+{score}"),
                        Some(1) => format!("W+{score}"),
                        Some(3) => "B+R".into(),
                        Some(4) => "W+R".into(),
                        Some(7) => "B+T".into(),
                        Some(8) => "W+T".into(),
                        _ => String::new(),
                    };
                    g.tag("RE", &result);
                    if let Some(komi) = of("GONGJE").filter(|k| *k > 0.0) {
                        g.tag("KM", &(komi / 10.0).to_string());
                    }
                }
                _ => {}
            }
            continue;
        }
        let words: Vec<&str> = line.split_whitespace().collect();
        let n = |i: usize| words.get(i)?.parse::<usize>().ok();
        match words.first() {
            Some(&"INI") if moves == 0 => g.handicap(n(3).unwrap_or(0), true),
            // `STO 0 第几手 1黑2白 列 行`
            Some(&"STO") => {
                g.play(n(3) != Some(2), n(4).zip(n(5)));
                moves += 1;
            }
            Some(&"SKI") => {
                g.play(n(3) != Some(2), None);
                moves += 1;
            }
            _ => {}
        }
    }
    g.done()
}

fn ngf(text: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let of = |i: usize| lines.get(i).copied().unwrap_or_default();
    let size = of(1).parse().ok().filter(|n| (2..=25).contains(n))?;
    let mut g = Game::new(size);
    g.tag("EV", of(0));
    let name = |s: &str| {
        let mut w = s.split_whitespace();
        let name = w.next().unwrap_or_default().to_owned();
        (name, w.next().unwrap_or_default().replace('*', ""))
    };
    for (i, who, rank) in [(2, "PW", "WR"), (3, "PB", "BR")] {
        let (name, own) = name(of(i));
        g.tag(who, &name);
        g.tag(rank, &own);
    }
    g.tag("PC", of(4));
    g.handicap(of(5).parse().unwrap_or(0), true);
    if let Ok(k) = of(7).parse::<f64>() {
        // 半目不写进去。
        let half = k > 0.0 && k.fract() == 0.0 && matches!(of(5), "0" | "");
        g.tag("KM", &(k + if half { 0.5 } else { 0.0 }).to_string());
    }
    let end = of(10).to_ascii_lowercase();
    if let Some((who, by)) = end.split_once(" win") {
        let side = if who.ends_with("white") { 'W' } else { 'B' };
        let count = by.split_whitespace().find_map(|w| w.parse::<f64>().ok());
        let by = match count {
            Some(v) => v.to_string(),
            None if by.contains("resign") => "R".to_owned(),
            None if by.contains("time") => "T".to_owned(),
            None => String::new(),
        };
        g.tag("RE", &format!("{side}+{by}"));
    }
    let day = of(8);
    if day.len() >= 8 && day.as_bytes()[..8].iter().all(u8::is_ascii_digit) {
        g.tag(
            "DT",
            &format!("{}-{}-{}", &day[..4], &day[4..6], &day[6..8]),
        );
    }
    for line in &lines {
        // `PMABBQDQD`：黑、第几列、第几行，从 B 数起；AA 是停一手。
        let b = line.as_bytes();
        if b.len() >= 7 && b.starts_with(b"PM") && matches!(b[4], b'B' | b'W') {
            let of = |c: u8| usize::from(c.to_ascii_uppercase()).checked_sub(usize::from(b'B'));
            g.play(b[4] == b'B', of(b[5]).zip(of(b[6])));
        }
    }
    (!g.moves.is_empty()).then_some(())?;
    g.done()
}

fn ugi(text: &str) -> Option<String> {
    let low = |s: &str| s.trim().to_ascii_lowercase();
    let mut part = String::new();
    let mut tags: Vec<(String, &str)> = Vec::new();
    let mut data = Vec::new();
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') && line.ends_with(']') {
            part = low(line);
        } else if part == "[data]" {
            data.push(line);
        } else if part == "[header]"
            && let Some((k, v)) = line.split_once('=')
        {
            tags.push((low(k), v.trim()));
        }
    }
    let of = |k: &str| tags.iter().find(|t| t.0 == k).map(|t| t.1);
    // 早年的软件把 Size 拼错了，后来的照着写。
    let size = of("size").or(of("szie")).and_then(|v| v.parse().ok());
    let size = size.filter(|n| (2..=25).contains(n)).unwrap_or(19);
    let top = of("coordinatetype").is_some_and(|v| v.eq_ignore_ascii_case("igs"));
    let mut g = Game::new(size);
    for (key, who, rank) in [("playerb", "PB", "BR"), ("playerw", "PW", "WR")] {
        let mut v = of(key).unwrap_or_default().split(',');
        g.tag(who, v.next().unwrap_or_default());
        g.tag(rank, v.next().unwrap_or_default());
    }
    for (key, to) in [("title", "EV"), ("place", "PC")] {
        g.tag(to, of(key).unwrap_or_default().trim_matches(','));
    }
    if let Some(d) = of("date") {
        g.tag(
            "DT",
            &d.split(',').next().unwrap_or_default().replace('/', "-"),
        );
    }
    if let Some((who, by)) = of("winner").map(|w| w.split_once(',').unwrap_or((w, ""))) {
        let by = match by.trim().to_ascii_uppercase().chars().next() {
            Some('C') => "R".to_owned(),
            _ => by.trim().trim_matches(',').to_owned(),
        };
        g.tag("RE", &format!("{}+{by}", who.trim().to_ascii_uppercase()));
    }
    // 让几个子，贴几目。
    let mut hands = of("hdcp").unwrap_or_default().split(',').map(str::trim);
    let given: usize = hands.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    g.tag("KM", hands.next().unwrap_or_default());
    let mut placed = Vec::new();
    let mut said = String::new();
    let mut saying = false;
    for line in data {
        // 说明文字写在 `.Text` 和 `.EndText` 中间。
        if let Some(own) = line.strip_prefix('.') {
            let own = low(own);
            if own.starts_with("endtext") && !said.trim().is_empty() {
                let _ = write!(g.moves, "C[{}]", quoted(said.trim()));
            }
            saying = own.starts_with("text");
            said.clear();
            continue;
        }
        if saying {
            said.push_str(line);
            said.push('\n');
            continue;
        }
        let mut v = line.split(',');
        let (Some(at), Some(who)) = (v.next(), v.next()) else {
            continue;
        };
        let (at, who) = (at.trim().as_bytes(), who.trim().as_bytes());
        let (&[x, y], Some(side @ (b'B' | b'W' | b'b' | b'w'))) = (at, who.first()) else {
            continue;
        };
        let nth = |c: u8| usize::from(c.to_ascii_uppercase()).checked_sub(usize::from(b'A'));
        let at = nth(x).zip(nth(y)).and_then(|(x, y)| match top {
            true => Some((x, y)),
            false => Some((x, size.checked_sub(y + 1)?)),
        });
        let black = side.eq_ignore_ascii_case(&b'B');
        // 让的子记在第零手。
        if black && who.get(1) == Some(&b'0') && placed.len() < given {
            placed.push(g.spot(at));
        } else {
            g.play(black, at);
        }
    }
    if !placed.is_empty() {
        let _ = write!(g.out, "HA[{}]AB[{}]", placed.len(), placed.join("]["));
    }
    g.done()
}
