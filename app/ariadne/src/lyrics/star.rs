//! UltraStar 卡拉OK游戏的 `.txt`：每个音符一行，写着从第几拍开始、唱几拍、哪个音、哪个字。

use super::{Draft, Part};

pub(super) fn sniff(text: &str) -> bool {
    let head = || text.lines().take(60).map(str::trim_start);
    let tag = |t: &str| head().any(|l| l.get(..t.len()).is_some_and(|l| l.eq_ignore_ascii_case(t)));
    tag("#BPM:") && (tag("#TITLE:") || tag("#ARTIST:"))
}

pub(super) fn read(text: &str) -> Vec<Draft> {
    let (mut bpm, mut gap, mut relative) = (0.0, 0.0, false);
    let mut out: Vec<Draft> = Vec::new();
    let mut line = Draft::default();
    let mut singer = "";
    // 相对时间的文件，每一行从上一个换行算起。
    let mut base = 0.0;
    for raw in text.lines() {
        let l = raw.trim_start_matches('\u{FEFF}').trim_end_matches('\r');
        if let Some((key, value)) = l.strip_prefix('#').and_then(|l| l.split_once(':')) {
            let number = || value.trim().replace(',', ".").parse::<f64>().ok();
            match key.trim().to_ascii_uppercase().as_str() {
                "BPM" => bpm = number().unwrap_or(bpm),
                "GAP" => gap = number().unwrap_or(gap),
                "RELATIVE" => relative = value.trim().eq_ignore_ascii_case("yes"),
                _ => {}
            }
            continue;
        }
        if bpm <= 0.0 {
            return Vec::new();
        }
        // 文件里的一拍是四分之一拍。
        let time = |beat: f64| (gap / 1000.0 + beat * 15.0 / bpm).max(0.0);
        let mut done = |line: &mut Draft| {
            let d = std::mem::take(line);
            if !d.parts.is_empty() {
                out.push(d);
            }
        };
        let Some(first) = l.trim_start().chars().next() else {
            continue;
        };
        let rest = &l.trim_start()[first.len_utf8()..];
        match first {
            ':' | '*' | 'F' | 'R' | 'G' => {
                // 拍、几拍、音、一个空格，剩下的都是字，空格也算。
                let mut s = rest.trim_start();
                let mut next = || {
                    let (a, b) = s.split_once(' ')?;
                    s = b;
                    a.parse::<f64>().ok()
                };
                let (Some(beat), Some(long), Some(_)) = (next(), next(), next()) else {
                    continue;
                };
                let at = time(base + beat);
                if line.parts.is_empty() {
                    line.at = Some(at);
                    singer.clone_into(&mut line.singer);
                }
                let end = Some(time(base + beat + long));
                // `~` 是上一个字接着唱。
                match (s.trim_end() == "~", line.parts.last_mut()) {
                    (true, Some(p)) => {
                        p.end = end;
                        p.text += &s.replace('~', "");
                    }
                    _ => line.parts.push(Part {
                        text: s.to_owned(),
                        at: Some(at),
                        end,
                        ..Part::default()
                    }),
                }
            }
            '-' => {
                done(&mut line);
                let mut n = rest
                    .split_whitespace()
                    .filter_map(|n| n.parse::<f64>().ok());
                if relative && let Some(first) = n.next() {
                    base += n.next().unwrap_or(first);
                }
            }
            'P' => {
                done(&mut line);
                base = 0.0;
                singer = match rest.trim() {
                    "1" => "v1",
                    "2" => "v2",
                    _ => "",
                };
            }
            'E' => break,
            _ => {}
        }
    }
    if !line.parts.is_empty() {
        out.push(line);
    }
    out
}
