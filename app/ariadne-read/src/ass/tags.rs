//! 一句字幕里花括号括着的标记：读成一个个字，和每个字此刻的样子。

use super::script::{Colour, Event, Script, Style, number, old_align, real, weight, whole};

/// 字此刻的样子。长度都是脚本坐标里的。
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub font: String,
    pub size: f64,
    pub bold: i32,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub scale: (f64, f64),
    pub spacing: f64,
    /// 绕 x、y、z 轴转的角度。
    pub turn: [f64; 3],
    /// 斜切。
    pub shear: (f64, f64),
    /// 字、没唱到的字、边、影子。
    pub colours: [Colour; 4],
    pub outline: (f64, f64),
    pub shadow: (f64, f64),
    /// 边缘柔化几遍。
    pub soft: f64,
    pub blur: f64,
    pub border: i32,
    pub encoding: i32,
    /// 画图模式的精度，0 是写字。
    pub draw: u32,
    /// 画的图往下挪多少。
    pub drop: f64,
}

/// 卡拉OK的时间，百分之一秒变成毫秒。写得离谱的当作一个月，免得加起来溢出。
fn tenths(n: f64) -> i64 {
    (n * 10.0).clamp(-2.6e9, 2.6e9) as i64
}

impl Look {
    /// 转得倒过来了。
    pub fn backwards(&self) -> bool {
        let a = self.turn[2].rem_euclid(360.0);
        a > 90.0 && a < 270.0
    }

    pub fn of(s: &Style) -> Look {
        Look {
            font: s.font.clone(),
            size: s.size,
            bold: s.bold,
            italic: s.italic,
            underline: s.underline,
            strike: s.strike,
            scale: s.scale,
            spacing: s.spacing,
            turn: [0.0, 0.0, s.angle],
            shear: (0.0, 0.0),
            colours: s.colours,
            outline: (s.outline, s.outline),
            shadow: (s.shadow, s.shadow),
            soft: 0.0,
            blur: 0.0,
            border: s.border,
            encoding: s.encoding,
            draw: 0,
            drop: 0.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum What {
    Char(char),
    Drawing(String),
}

/// 卡拉OK：从哪个字开始，怎么变。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Song {
    #[default]
    None,
    /// 唱到就变色。
    Step,
    /// 从左往右慢慢填满。
    Fill,
    /// 唱到才有边。
    Edge,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Beat {
    pub song: Song,
    /// 毫秒。
    pub long: i64,
    pub skip: i64,
    pub reset: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bit {
    pub what: What,
    /// 第几种样子。
    pub look: usize,
    pub beat: Beat,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Clip {
    None,
    Rect([f64; 4]),
    /// 画出来的形状，和它的精度。
    Shape(String, u32),
}

/// 自己滚动的字幕。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scroll {
    /// 走了多远；从左往右还是从右往左。
    Across(f64, bool),
    /// 走了多远，上下边界；往下还是往上。
    Along(f64, f64, f64, bool),
}

/// 一句字幕此刻的样子。
#[derive(Clone, Debug)]
pub struct Line {
    /// 出来以后多少毫秒。
    pub now: i64,
    pub bits: Vec<Bit>,
    pub looks: Vec<Look>,
    pub align: u8,
    pub pos: Option<(f64, f64)>,
    pub origin: Option<(f64, f64)>,
    pub clip: Clip,
    /// 只留形状外面的。
    pub outside: bool,
    pub wrap: u8,
    pub scroll: Option<Scroll>,
    /// 作者自己摆的：画面上的招牌、特效，不跟着用户放大。
    pub placed: bool,
}

/// 这一句会不会随时间变。
pub fn moves(e: &Event) -> bool {
    let effect = e.effect.to_ascii_lowercase();
    if ["banner", "scroll"].iter().any(|k| effect.starts_with(k)) {
        return true;
    }
    let mut rest = e.text.as_str();
    while let Some(i) = rest.find('\\') {
        rest = rest[i + 1..].trim_start();
        if ["t(", "move", "fad", "k", "K"]
            .iter()
            .any(|k| rest.starts_with(k))
            || rest.starts_with("t ")
        {
            return true;
        }
    }
    false
}

/// 离开始、离结束各多远，头尾之间平着。
fn fade(now: i64, t: [i64; 4], a: [f64; 3]) -> f64 {
    let part = |from: i64, to: i64| (now - from) as f64 / (to - from) as f64;
    if now < t[0] {
        a[0]
    } else if now < t[1] {
        a[0] + (a[1] - a[0]) * part(t[0], t[1])
    } else if now < t[2] {
        a[1]
    } else if now < t[3] {
        a[1] + (a[2] - a[1]) * part(t[2], t[3])
    } else {
        a[2]
    }
}

struct Reader<'a> {
    script: &'a Script,
    /// 这一句用的样式。
    style: usize,
    /// 毫秒：出来多久了，一共多长。
    now: i64,
    long: i64,
    look: Look,
    /// `look` 变过，还没记下来。
    fresh: bool,
    /// 现在照哪个样式。
    base: usize,
    beat: Beat,
    aligned: bool,
    fade: Option<f64>,
    line: Line,
}

/// 读出这一句在 `now`（出来以后多少毫秒）时的样子。
pub fn read(script: &Script, e: &Event, now: i64) -> Line {
    let style = &script.styles[e.style];
    let mut r = Reader {
        script,
        style: e.style,
        now,
        long: e.end - e.start,
        look: Look::of(style),
        fresh: true,
        base: e.style,
        beat: Beat::default(),
        aligned: false,
        fade: None,
        line: Line {
            now,
            bits: Vec::new(),
            looks: Vec::new(),
            align: style.align,
            pos: None,
            origin: None,
            clip: Clip::None,
            outside: false,
            wrap: script.wrap,
            scroll: None,
            placed: false,
        },
    };
    r.effect(&e.effect);
    r.text(&e.text);
    let mut line = r.line;
    if let Some(f) = r.fade.filter(|f| *f > 0.0) {
        for c in line.looks.iter_mut().flat_map(|l| &mut l.colours) {
            let a = f64::from(c.clear);
            c.clear = (a + f - a * f / 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    line
}

fn mix(from: f64, to: f64, k: f64) -> f64 {
    from * (1.0 - k) + to * k
}

/// 逗号隔开的几项；碰到反斜杠，后面的整个算一项（`\t` 里的标记）。
fn items(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = s;
    loop {
        let cut = rest.find([',', '\\']);
        match cut {
            Some(i) if rest.as_bytes()[i] == b',' => {
                out.push(rest[..i].trim());
                rest = &rest[i + 1..];
            }
            _ => break,
        }
    }
    let last = rest.trim();
    if !last.is_empty() {
        out.push(last);
    }
    out.retain(|a| !a.is_empty());
    out
}

/// 名字开头对得上的，返回后面剩下的。长的排在前面。
const NAMES: &[&str] = &[
    "xbord", "ybord", "xshad", "yshad", "fax", "fay", "iclip", "blur", "fscx", "fscy", "fsc",
    "fsp", "fs", "bord", "move", "frx", "fry", "frz", "fr", "fn", "fe", "fade", "fad", "alpha",
    "an", "a", "pos", "pbo", "p", "org", "t", "clip", "c", "1c", "2c", "3c", "4c", "1a", "2a",
    "3a", "4a", "r", "be", "b", "i", "kt", "kf", "ko", "k", "K", "shad", "s", "u", "q",
];

impl Reader<'_> {
    fn base(&self) -> &Style {
        &self.script.styles[self.base]
    }

    fn effect(&mut self, e: &str) {
        let mut p = e.split(';').map(str::trim);
        let name = p.next().unwrap_or_default().to_ascii_lowercase();
        let v: Vec<f64> = p.map(real).collect();
        let at = |i: usize| v.get(i).copied().unwrap_or(0.0);
        // 每走一个单位要多少毫秒。
        let gone = |delay: f64| self.now as f64 / delay.abs().max(1.0);
        if name.starts_with("banner") && !v.is_empty() {
            self.line.scroll = Some(Scroll::Across(gone(at(0)), at(1) != 0.0));
            self.line.wrap = 2;
        } else if name.starts_with("scroll") && v.len() >= 3 {
            let (a, b) = (at(0).min(at(1)), at(0).max(at(1)));
            let b = if b == 0.0 { self.script.play.1 } else { b };
            self.line.scroll = Some(Scroll::Along(gone(at(2)), a, b, name.contains("down")));
        }
        self.line.placed = self.line.scroll.is_some();
    }

    fn push(&mut self, what: What) {
        if self.fresh {
            if self.line.looks.last() != Some(&self.look) {
                self.line.looks.push(self.look.clone());
            }
            self.fresh = false;
        }
        self.line.bits.push(Bit {
            what,
            look: self.line.looks.len() - 1,
            beat: std::mem::take(&mut self.beat),
        });
    }

    fn text(&mut self, s: &str) {
        let mut rest = s;
        while let Some(c) = rest.chars().next() {
            if c == '{'
                && let Some(end) = rest.find('}')
            {
                self.tags(&rest[1..end], None);
                rest = &rest[end + 1..];
                continue;
            }
            if self.look.draw > 0 {
                let first = c.len_utf8();
                let end = rest[first..].find('{').map_or(rest.len(), |i| i + first);
                let d = rest[..end].trim();
                if !d.is_empty() {
                    self.push(What::Drawing(d.into()));
                    self.line.placed = true;
                }
                rest = &rest[end..];
                continue;
            }
            let (c, used) = if c == '\\' {
                match rest[1..].chars().next() {
                    Some('N') => ('\n', 2),
                    Some('n') if self.line.wrap == 2 => ('\n', 2),
                    Some('n') => (' ', 2),
                    Some('h') => ('\u{a0}', 2),
                    Some(b @ ('{' | '}')) => (b, 2),
                    _ => ('\\', 1),
                }
            } else {
                (if c == '\t' { ' ' } else { c }, c.len_utf8())
            };
            rest = &rest[used..];
            if !matches!(c, '\r' | '\0') {
                self.push(What::Char(c));
            }
        }
    }

    /// 花括号里的一串标记。`k` 是正在变的，变到了几成。
    fn tags(&mut self, s: &str, k: Option<f64>) {
        let mut rest = s;
        while let Some(i) = rest.find('\\') {
            rest = rest[i + 1..].trim_start();
            let end = rest.find(['\\', '(']).unwrap_or(rest.len());
            let name = rest[..end].trim_end();
            let mut args = Vec::new();
            rest = &rest[end..];
            if rest.starts_with('(') {
                // 找和它配对的括号；没有就一直到头。
                let mut deep = 0;
                let close = rest.char_indices().find(|(_, c)| {
                    deep += match c {
                        '(' => 1,
                        ')' => -1,
                        _ => 0,
                    };
                    deep == 0
                });
                let close = close.map_or(rest.len(), |(i, _)| i);
                args = items(&rest[1..close]);
                rest = rest.get(close + 1..).unwrap_or_default();
            }
            let Some((name, tail)) = NAMES
                .iter()
                .find_map(|n| Some((*n, name.strip_prefix(n)?.trim())))
            else {
                continue;
            };
            if !tail.is_empty() {
                args.push(tail);
            }
            self.fresh = true;
            self.tag(name, &args, k);
        }
    }

    fn tag(&mut self, name: &str, args: &[&str], within: Option<f64>) {
        let k = within.unwrap_or(1.0);
        let n = args.first().map(|a| real(a));
        let v = |i: usize| args.get(i).map_or(0.0, |a| real(a));
        let ms = |i: usize| args.get(i).map_or(0, |a| whole(a));
        let s = self.script.styles[self.base].clone();
        let l = &mut self.look;
        match name {
            "xbord" => l.outline.0 = n.map_or(s.outline, |n| mix(l.outline.0, n, k).max(0.0)),
            "ybord" => l.outline.1 = n.map_or(s.outline, |n| mix(l.outline.1, n, k).max(0.0)),
            "bord" => {
                l.outline = n.map_or((s.outline, s.outline), |n| {
                    (
                        mix(l.outline.0, n, k).max(0.0),
                        mix(l.outline.1, n, k).max(0.0),
                    )
                });
            }
            "xshad" => l.shadow.0 = n.map_or(s.shadow, |n| mix(l.shadow.0, n, k)),
            "yshad" => l.shadow.1 = n.map_or(s.shadow, |n| mix(l.shadow.1, n, k)),
            "shad" => {
                l.shadow = n.map_or((s.shadow, s.shadow), |n| {
                    (
                        mix(l.shadow.0, n, k).max(0.0),
                        mix(l.shadow.1, n, k).max(0.0),
                    )
                });
            }
            "fax" => l.shear.0 = n.map_or(0.0, |n| mix(l.shear.0, n, k)),
            "fay" => l.shear.1 = n.map_or(0.0, |n| mix(l.shear.1, n, k)),
            "blur" => l.blur = n.map_or(0.0, |n| mix(l.blur, n, k).clamp(0.0, 100.0)),
            "be" => l.soft = n.map_or(0.0, |n| mix(l.soft, n, k).clamp(0.0, 127.0)),
            "fscx" => {
                l.scale.0 = n.map_or(s.scale.0, |n| mix(l.scale.0, n.max(0.0) / 100.0, k));
            }
            "fscy" => {
                l.scale.1 = n.map_or(s.scale.1, |n| mix(l.scale.1, n.max(0.0) / 100.0, k));
            }
            "fsc" => l.scale = s.scale,
            "fsp" => l.spacing = n.map_or(s.spacing, |n| mix(l.spacing, n, k)),
            "fs" => {
                let to = match (n, args.first()) {
                    (Some(n), Some(a)) if a.starts_with(['+', '-']) => {
                        l.size * (1.0 + k * n / 10.0)
                    }
                    (Some(n), _) => mix(l.size, n, k),
                    _ => 0.0,
                };
                l.size = if to > 0.0 { to } else { s.size };
            }
            "frx" => l.turn[0] = n.map_or(0.0, |n| mix(l.turn[0], n, k)),
            "fry" => l.turn[1] = n.map_or(0.0, |n| mix(l.turn[1], n, k)),
            "frz" | "fr" => l.turn[2] = n.map_or(s.angle, |n| mix(l.turn[2], n, k)),
            "fn" => {
                l.font = match args.first() {
                    Some(f) if *f != "0" => (*f).into(),
                    _ => s.font,
                };
            }
            "fe" => l.encoding = n.map_or(s.encoding, |n| n as i32),
            "b" => {
                l.bold = match args.first().map(|a| whole(a)) {
                    Some(v) if v == 0 || v == 1 || v >= 100 => weight(v),
                    _ => s.bold,
                };
            }
            "i" => l.italic = flag(args, s.italic),
            "u" => l.underline = flag(args, s.underline),
            "s" => l.strike = flag(args, s.strike),
            "c" | "1c" | "2c" | "3c" | "4c" => {
                let i = colour_index(name);
                l.colours[i].rgb = match args.first() {
                    Some(a) => {
                        let to = Colour::read(a).rgb;
                        [0, 1, 2].map(|c| {
                            mix(f64::from(l.colours[i].rgb[c]), f64::from(to[c]), k).round() as u8
                        })
                    }
                    None => s.colours[i].rgb,
                };
            }
            "alpha" | "1a" | "2a" | "3a" | "4a" => {
                let which = if name == "alpha" {
                    0..4
                } else {
                    let i = colour_index(name);
                    i..i + 1
                };
                for i in which {
                    let c = &mut l.colours[i].clear;
                    *c = match args.first() {
                        // 写成 `&HFF&`，只看最低的一个字节。
                        Some(a) => mix(f64::from(*c), f64::from(alpha(a)), k).round() as u8,
                        None => s.colours[i].clear,
                    };
                }
            }
            "pbo" => l.drop = n.unwrap_or(0.0),
            "p" => l.draw = n.map_or(0, |n| n.clamp(0.0, 30.0) as u32),
            "r" => {
                self.base = match args.first() {
                    Some(a) => {
                        let name = a.trim_start_matches('*');
                        let mut at = self.script.styles.iter();
                        at.rposition(|s| s.name == name).unwrap_or(self.style)
                    }
                    None => self.style,
                };
                self.look = Look::of(self.base());
            }
            "an" | "a" if !self.aligned => {
                let a = args.first().map_or(0, |a| whole(a));
                let to = match name {
                    "an" if (1..=9).contains(&a) => Some(a as u8),
                    "a" if a != 0 => Some(old_align(a)),
                    _ => None,
                };
                // 写错了也算写过，后面的不再管用。
                self.aligned = true;
                self.line.align = to.unwrap_or(self.script.styles[self.style].align);
            }
            "q" => {
                self.line.wrap = match args.first().map(|a| whole(a)) {
                    Some(q @ 0..=3) => q as u8,
                    _ => self.script.wrap,
                };
            }
            "pos" if args.len() == 2 => self.place((v(0), v(1))),
            "move" if args.len() == 4 || args.len() == 6 => {
                let (mut a, mut b) = (ms(4), ms(5));
                if a > b {
                    std::mem::swap(&mut a, &mut b);
                }
                if a <= 0 && b <= 0 {
                    (a, b) = (0, self.long);
                }
                let k = if self.now <= a {
                    0.0
                } else if self.now >= b {
                    1.0
                } else {
                    (self.now - a) as f64 / (b - a) as f64
                };
                self.place((mix(v(0), v(2), k), mix(v(1), v(3), k)));
            }
            "org" if args.len() == 2 => {
                self.line.origin.get_or_insert((v(0), v(1)));
                self.line.placed = true;
            }
            "fad" | "fade" if self.fade.is_none() => {
                self.fade = match args.len() {
                    2 => {
                        let t = [0, ms(0), self.long - ms(1), self.long];
                        Some(fade(self.now, t, [255.0, 0.0, 255.0]))
                    }
                    7 => {
                        let mut t = [ms(3), ms(4), ms(5), ms(6)];
                        if t[0] == -1 && t[3] == -1 {
                            t = [0, t[1], self.long - t[2], self.long];
                        }
                        Some(fade(self.now, t, [v(0), v(1), v(2)]))
                    }
                    _ => None,
                };
            }
            "t" => {
                let Some(inner) = args.last().filter(|a| a.contains('\\')) else {
                    return;
                };
                let (from, to, speed) = match args.len() {
                    2 => (0, 0, v(0)),
                    3 => (ms(0), ms(1), 1.0),
                    4 => (ms(0), ms(1), v(2)),
                    _ => (0, 0, 1.0),
                };
                let to = if to == 0 { self.long } else { to };
                let here = if self.now < from {
                    0.0
                } else if self.now >= to {
                    1.0
                } else {
                    ((self.now - from) as f64 / (to - from) as f64).powf(speed.max(0.0))
                };
                self.tags(inner, Some(here));
            }
            "clip" | "iclip" => {
                let outside = name == "iclip";
                match args.len() {
                    4 => {
                        let old = match (&self.line.clip, self.line.outside == outside) {
                            (Clip::Rect(r), true) => *r,
                            _ => [0.0, 0.0, self.script.play.0, self.script.play.1],
                        };
                        self.line.clip = Clip::Rect([0, 1, 2, 3].map(|i| mix(old[i], v(i), k)));
                    }
                    2 => {
                        let deep = ms(0).clamp(1, 30) as u32;
                        self.line.clip = Clip::Shape(args[1].into(), deep);
                    }
                    1 => self.line.clip = Clip::Shape(args[0].into(), 1),
                    _ => return,
                }
                self.line.outside = outside;
                self.line.placed = true;
            }
            "k" | "K" | "kf" | "ko" => {
                self.beat.skip += self.beat.long;
                self.beat.song = match name {
                    "k" => Song::Step,
                    "ko" => Song::Edge,
                    _ => Song::Fill,
                };
                self.beat.long = n.map_or(1000, tenths);
            }
            "kt" => {
                self.beat.song = Song::None;
                self.beat.skip = n.map_or(0, tenths);
                self.beat.long = 0;
                self.beat.reset = true;
            }
            _ => {}
        }
    }

    /// 只认第一次写的位置。
    fn place(&mut self, p: (f64, f64)) {
        self.line.pos.get_or_insert(p);
        self.line.placed = true;
    }
}

fn flag(args: &[&str], or: bool) -> bool {
    match args.first().map(|a| whole(a)) {
        Some(0) => false,
        Some(1) => true,
        _ => or,
    }
}

fn colour_index(name: &str) -> usize {
    match name.as_bytes()[0] {
        c @ b'1'..=b'4' => usize::from(c - b'1'),
        _ => 0,
    }
}

fn alpha(a: &str) -> u8 {
    let a = a.trim_start_matches([' ', '&', 'H', 'h']);
    number(&format!("&H{a}")) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str, now: i64) -> Line {
        let s = Script::read(&format!(
            "[Script Info]\nPlayResX: 640\nPlayResY: 480\n[V4+ Styles]\n\
             Format: Name, Fontname, Fontsize, PrimaryColour\n\
             Style: Default,Arial,20,&H00FFFFFF\nStyle: 大,Arial,60,&H000000FF\n[Events]\n\
             Dialogue: 0,0:00:00.00,0:00:01.00,Default,,0,0,0,,{text}\n"
        ));
        read(&s, &s.events[0], now)
    }

    fn said(l: &Line) -> String {
        l.bits
            .iter()
            .map(|b| match &b.what {
                What::Char(c) => c.to_string(),
                What::Drawing(d) => format!("<{d}>"),
            })
            .collect()
    }

    #[test]
    fn letters_and_marks() {
        let l = at(r"{说明}a\Nb\nc\h{\p1}m 0 0 l 1 1{\p0}d{没关", 0);
        assert_eq!(said(&l), "a\nb c\u{a0}<m 0 0 l 1 1>d{没关");
        assert_eq!(l.looks.len(), 3);
        // 同样的样子不重复记。
        assert_eq!(at(r"a{\b0}b{\i0}c", 0).looks.len(), 1);
    }

    #[test]
    fn looks_change() {
        let l = at(
            r"{\fs40\1c&H0000FF&\fnTimes New Roman\b1\3a&H80&}a{\r}b{\r大}c",
            0,
        );
        let [a, b, c] = &l.looks[..] else { panic!() };
        assert_eq!(
            (a.size, a.bold, a.font.as_str()),
            (40.0, 700, "Times New Roman")
        );
        assert_eq!((a.colours[0].rgb, a.colours[2].clear), ([255, 0, 0], 128));
        assert_eq!((b.size, b.bold), (20.0, 400));
        assert_eq!((c.size, c.colours[0].rgb), (60.0, [255, 0, 0]));
        assert_eq!(at(r"{\fs+5}a", 0).looks[0].size, 30.0);
    }

    #[test]
    fn things_move() {
        let x = |t: i64| at(r"{\move(0,0,100,200)}a", t).pos.unwrap();
        assert_eq!(
            (x(0), x(500), x(1000)),
            ((0.0, 0.0), (50.0, 100.0), (100.0, 200.0))
        );
        let x = |t: i64| {
            at(r"{\move(0,0,100,0,200,400)\pos(1,1)}a", t)
                .pos
                .unwrap()
                .0
        };
        assert_eq!((x(100), x(300), x(900)), (0.0, 50.0, 100.0));
        let a = |t: i64| at(r"{\fad(200,200)}a", t).looks[0].colours[0].clear;
        assert_eq!((a(0), a(100), a(500), a(900)), (255, 128, 0, 128));
        let s = |t: i64| at(r"{\t(0,500,2,\fscx200\clip(10,0,20,20))}a", t);
        assert_eq!(s(250).looks[0].scale.0, 1.25);
        assert_eq!(s(600).clip, Clip::Rect([10.0, 0.0, 20.0, 20.0]));
    }

    #[test]
    fn songs() {
        let l = at(r"{\k20}a{\kf30\k10}b{\ko5}c", 0);
        let b: Vec<_> = l
            .bits
            .iter()
            .map(|b| (b.beat.song, b.beat.skip, b.beat.long))
            .collect();
        assert_eq!(
            b,
            [
                (Song::Step, 0, 200),
                (Song::Step, 300, 100),
                (Song::Edge, 0, 50)
            ]
        );
    }

    #[test]
    fn what_moves() {
        let s = Script::read(
            "[Events]\nDialogue: 0,0:00:00.00,0:00:01.00,,,0,0,0,,{\\pos(1,2)\\bord1}a\n\
             Dialogue: 0,0:00:00.00,0:00:01.00,,,0,0,0,,{\\t(\\fs3)}a\n\
             Dialogue: 0,0:00:00.00,0:00:01.00,,,0,0,0,Banner;5,a\n",
        );
        assert_eq!(
            s.events.iter().map(moves).collect::<Vec<_>>(),
            [false, true, true]
        );
    }
}
