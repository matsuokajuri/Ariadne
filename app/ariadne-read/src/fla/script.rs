//! 脚本只认控制播放的几句：`stop();`、`gotoAndPlay(5);`、`片段.stop();` 这些。
//! 别的一律不运行，也不翻译，只报有多少处。

/// 一段脚本里认得的几句，换成播放器的指令；`more`：还有别的。
#[derive(Debug, Default, PartialEq)]
pub struct Known {
    pub code: Vec<u8>,
    pub more: bool,
}

/// 去掉注释，字里的不算。
fn bare(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut c = s.chars().peekable();
    let mut quote = None;
    while let Some(x) = c.next() {
        if let Some(q) = quote {
            out.push(x);
            if x == '\\' {
                out.extend(c.next());
            } else if x == q || x == '\n' {
                quote = None;
            }
            continue;
        }
        match (x, c.peek()) {
            ('/', Some('/')) => {
                while c.peek().is_some_and(|c| !matches!(c, '\n' | '\r')) {
                    c.next();
                }
            }
            ('/', Some('*')) => {
                c.next();
                let mut last = ' ';
                for x in c.by_ref() {
                    if last == '*' && x == '/' {
                        break;
                    }
                    last = x;
                }
                out.push(' ');
            }
            _ => {
                if matches!(x, '"' | '\'') {
                    quote = Some(x);
                }
                out.push(x);
            }
        }
    }
    out
}

/// 最外面一层的一句句；带大括号的整块算一句。
fn sentences(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut now = String::new();
    let (mut deep, mut quote) = (0i32, None);
    for x in s.chars() {
        if let Some(q) = quote {
            now.push(x);
            quote = (x != q).then_some(q);
            continue;
        }
        match x {
            '"' | '\'' => quote = Some(x),
            '{' | '(' | '[' => deep += 1,
            '}' | ')' | ']' => deep -= 1,
            _ => {}
        }
        if deep <= 0 && matches!(x, ';' | '\n' | '\r') {
            out.push(std::mem::take(&mut now));
        } else {
            now.push(x);
        }
        if deep == 0 && x == '}' {
            out.push(std::mem::take(&mut now));
        }
    }
    out.push(now);
    out.retain(|s| !s.trim().is_empty());
    out
}

fn name(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '$')
}

fn put(out: &mut Vec<u8>, code: u8, body: &[u8]) {
    out.push(code);
    if code >= 0x80 {
        out.extend_from_slice(&(body.len() as u16).to_le_bytes());
        out.extend_from_slice(body);
    }
}

fn words(s: &str) -> Vec<u8> {
    let mut b = Vec::new();
    super::swf::text(&mut b, s);
    b
}

/// 一句：`路径.动作(参数)`。`first`：这一场从第几帧开始。
fn one(s: &str, first: usize) -> Option<Vec<u8>> {
    let s = s.trim();
    let (head, rest) = s.split_once('(')?;
    let args = rest.trim_end().strip_suffix(')')?.trim();
    let mut path: Vec<&str> = head.split('.').map(str::trim).collect();
    let verb = path.pop()?;
    if !path.iter().all(|p| name(p)) {
        return None;
    }
    let mut out = Vec::new();
    match verb {
        "stop" | "play" | "nextFrame" | "prevFrame" if args.is_empty() => {
            let code = match verb {
                "stop" => 0x07,
                "play" => 0x06,
                "nextFrame" => 0x04,
                _ => 0x05,
            };
            put(&mut out, code, &[]);
        }
        "stopAllSounds" if args.is_empty() && path.is_empty() => {
            put(&mut out, 0x09, &[]);
        }
        "gotoAndPlay" | "gotoAndStop" => {
            if let Ok(n) = args.parse::<usize>() {
                // 自己这条时间轴里的，从这一场的头一帧数起。
                let from = if path.iter().all(|p| *p == "this") {
                    first
                } else {
                    0
                };
                let n = (n.max(1) - 1 + from).min(65535) as u16;
                put(&mut out, 0x81, &n.to_le_bytes());
            } else {
                let q = args.chars().next().filter(|c| matches!(c, '"' | '\''))?;
                let label = args.strip_prefix(q)?.strip_suffix(q)?;
                if label.contains([q, '\\']) || label.is_empty() {
                    return None;
                }
                put(&mut out, 0x8C, &words(label));
            }
            put(
                &mut out,
                if verb == "gotoAndPlay" { 0x06 } else { 0x07 },
                &[],
            );
        }
        _ => return None,
    }
    let path: Vec<&str> = (path.into_iter()).filter(|p| *p != "this").collect();
    if path.is_empty() {
        return Some(out);
    }
    let mut to = String::new();
    for (i, p) in path.iter().enumerate() {
        match *p {
            "_root" | "root" if i == 0 => to.push('/'),
            "_parent" | "parent" => to.push_str("../"),
            p => {
                to.push_str(p);
                to.push('/');
            }
        }
    }
    let to = if to.len() > 1 {
        to.trim_end_matches('/')
    } else {
        &to
    };
    let mut all = Vec::new();
    put(&mut all, 0x8B, &words(to));
    all.append(&mut out);
    put(&mut all, 0x8B, &words(""));
    Some(all)
}

/// 帧上的脚本。
pub fn frame(s: &str, first: usize) -> Known {
    let mut k = Known::default();
    for s in sentences(&bare(s)) {
        match one(&s, first) {
            Some(mut c) => k.code.append(&mut c),
            None => k.more = true,
        }
    }
    k
}

/// 按钮上的脚本：`on (release) { … }`，什么时候做、做什么。
pub fn button(s: &str) -> (Vec<(u16, Vec<u8>)>, bool) {
    let (mut out, mut more) = (Vec::new(), false);
    for s in sentences(&bare(s)) {
        let s = s.trim();
        let found = (|| {
            let rest = s.strip_prefix("on")?.trim_start().strip_prefix('(')?;
            let (when, body) = rest.split_once(')')?;
            let body = body.trim().strip_prefix('{')?.strip_suffix('}')?;
            let mut bits = 0u16;
            for w in when.split(',') {
                bits |= match w.trim() {
                    "press" => 0x04,
                    "release" => 0x08,
                    "rollOver" => 0x01,
                    "rollOut" => 0x02,
                    "releaseOutside" => 0x40,
                    "dragOut" => 0x10,
                    "dragOver" => 0x20,
                    _ => return None,
                };
            }
            Some((bits, frame(body, 0)))
        })();
        match found {
            Some((bits, k)) => {
                more |= k.more;
                if !k.code.is_empty() {
                    out.push((bits, k.code));
                }
            }
            None => more = true,
        }
    }
    (out, more)
}
