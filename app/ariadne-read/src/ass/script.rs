//! 读字幕脚本：开头的说明、样式、每一句什么时候出现，和附在里面的字体。

/// 不透明度是反着的：0 不透明，255 全透明，和文件里写的一样。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Colour {
    pub rgb: [u8; 3],
    pub clear: u8,
}

impl Colour {
    /// `&HAABBGGRR&`、`&HBBGGRR`，或者十进制的数。
    pub fn read(s: &str) -> Colour {
        let v = number(s);
        Colour {
            rgb: [v as u8, (v >> 8) as u8, (v >> 16) as u8],
            clear: (v >> 24) as u8,
        }
    }
}

/// `&H` 开头的是十六进制；后面不认识的不管。
pub fn number(s: &str) -> u32 {
    let s = s.trim_start_matches([' ', '&']);
    let hex = s.strip_prefix(['H', 'h']).or_else(|| s.strip_prefix("0x"));
    if let Some(h) = hex {
        let n = h.bytes().take_while(u8::is_ascii_hexdigit).count();
        // 太长的只看最后八位。
        let from = n.saturating_sub(8);
        return u32::from_str_radix(&h[from..n], 16).unwrap_or(0);
    }
    whole(s) as u32
}

/// 开头的整数，后面不认识的不管。
pub fn whole(s: &str) -> i64 {
    let s = s.trim_start();
    let sign = usize::from(s.starts_with(['-', '+']));
    let n = s[sign..].bytes().take_while(u8::is_ascii_digit).count();
    let v: i64 = s[..sign + n].trim_start_matches('+').parse().unwrap_or(0);
    // 离谱的数后面乘来乘去会溢出。
    v.clamp(-1_000_000_000_000, 1_000_000_000_000)
}

/// 开头的小数，后面不认识的不管。
pub fn real(s: &str) -> f64 {
    let s = s.trim_start();
    let b = s.as_bytes();
    let digits = |mut i: usize| {
        while b.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        i
    };
    let mut i = digits(usize::from(s.starts_with(['-', '+'])));
    if b.get(i) == Some(&b'.') {
        i = digits(i + 1);
    }
    if matches!(b.get(i), Some(b'e' | b'E')) {
        let from = i + 1 + usize::from(matches!(b.get(i + 1), Some(b'-' | b'+')));
        let end = digits(from);
        if end > from {
            i = end;
        }
    }
    let v: f64 = s[..i].parse().unwrap_or(0.0);
    if v.is_finite() { v } else { 0.0 }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    pub name: String,
    pub font: String,
    pub size: f64,
    /// 字、卡拉OK没唱到的字、边、影子。
    pub colours: [Colour; 4],
    /// 字重：400 是普通，700 是粗。
    pub bold: i32,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub scale: (f64, f64),
    pub spacing: f64,
    pub angle: f64,
    /// 1 描边，3 每段字一个底框，4 整句一个底框。
    pub border: i32,
    pub outline: f64,
    pub shadow: f64,
    /// 和小键盘上的位置一样。
    pub align: u8,
    /// 左、右、上下。
    pub margins: [f64; 3],
    pub encoding: i32,
}

impl Default for Style {
    fn default() -> Style {
        let c = |r, g, b, clear| Colour {
            rgb: [r, g, b],
            clear,
        };
        Style {
            name: "Default".into(),
            font: "Arial".into(),
            size: 18.0,
            colours: [
                c(255, 255, 255, 0),
                c(255, 255, 0, 0),
                c(0, 0, 0, 0),
                c(0, 0, 0, 128),
            ],
            bold: 400,
            italic: false,
            underline: false,
            strike: false,
            scale: (1.0, 1.0),
            spacing: 0.0,
            angle: 0.0,
            border: 1,
            outline: 2.0,
            shadow: 3.0,
            align: 2,
            margins: [20.0; 3],
            encoding: 1,
        }
    }
}

/// 写在文件里的真假和字重：`-1`、`1` 是真，一百以上是字重。
pub fn weight(v: i64) -> i32 {
    match v {
        0 => 400,
        1 | -1 => 700,
        v => i32::try_from(v).unwrap_or(400).clamp(1, 1000),
    }
}

/// SSA 的对齐：1 到 3 在下，加 4 在上，加 8 在中间。
pub fn old_align(v: i64) -> u8 {
    let col = match v & 3 {
        0 => 2,
        c => c as u8,
    };
    col + if v & 4 != 0 {
        6
    } else if v & 8 != 0 {
        3
    } else {
        0
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub layer: i64,
    /// 文件里的先后。
    pub order: i64,
    /// 毫秒。
    pub start: i64,
    pub end: i64,
    pub style: usize,
    /// 左、右、上下；0 是用样式里的。
    pub margins: [f64; 3],
    pub effect: String,
    pub text: String,
}

/// 字幕的颜色是照哪种电视标准挑的。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Matrix {
    /// 没写：老规矩，当成 `TV.601`。
    Unsaid,
    Tv601,
    /// 照原样。
    Other,
}

#[derive(Clone, Debug)]
pub struct Script {
    /// 坐标照多大的画面写。
    pub play: (f64, f64),
    pub layout: Option<(f64, f64)>,
    pub wrap: u8,
    /// 描边和影子跟着画面一起放大。
    pub scaled: bool,
    pub kerning: bool,
    pub matrix: Matrix,
    pub styles: Vec<Style>,
    pub events: Vec<Event>,
    pub fonts: Vec<Vec<u8>>,
}

#[derive(Clone, Copy, PartialEq)]
enum Part {
    None,
    Info,
    Styles,
    Events,
    Fonts,
    Other,
}

struct Reader {
    script: Script,
    part: Part,
    /// 样式和句子每一栏是什么。
    looks: Vec<String>,
    lines: Vec<String>,
    /// 老的 SSA。
    old: bool,
    play: (f64, f64),
    layout: (f64, f64),
    font: Option<Vec<u8>>,
}

const STYLE_COLUMNS: &str = "Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, \
    OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, \
    Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding";
const OLD_STYLE_COLUMNS: &str = "Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, \
    TertiaryColour, BackColour, Bold, Italic, BorderStyle, Outline, Shadow, Alignment, MarginL, \
    MarginR, MarginV, AlphaLevel, Encoding";
const EVENT_COLUMNS: &str =
    "Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text";
const OLD_EVENT_COLUMNS: &str =
    "Marked, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text";

fn columns(s: &str) -> Vec<String> {
    s.split(',')
        .map(|c| c.trim().to_ascii_lowercase())
        .collect()
}

/// `0:01:02.34`，毫秒。
fn time(s: &str) -> i64 {
    let mut p = s.trim().split(':');
    let (h, m, s) = (p.next(), p.next(), p.next());
    let (Some(h), Some(m), Some(s)) = (h, m, s) else {
        return 0;
    };
    (whole(h) * 60 + whole(m)) * 60_000 + (real(s) * 1000.0).round() as i64
}

impl Script {
    /// 整个文件。
    pub fn read(text: &str) -> Script {
        let mut r = Reader::new();
        for l in text.lines() {
            r.line(l);
        }
        r.done()
    }

    /// 装在视频里的：开头单独存，每一句是一个数据包（毫秒、毫秒、内容）。
    pub fn packets<'a>(header: &str, packets: impl Iterator<Item = (i64, i64, &'a str)>) -> Script {
        let mut s = Script::read(header);
        for (start, end, text) in packets {
            let text = text.trim_end_matches(['\0', '\r', '\n']);
            let mut f = text.splitn(9, ',');
            let mut next = || f.next().unwrap_or_default();
            let (order, layer, style, _name) = (whole(next()), whole(next()), next(), next());
            let margins = [real(next()), real(next()), real(next())];
            let (effect, text) = (next().trim().to_owned(), next().to_owned());
            s.events.push(Event {
                layer,
                order,
                start,
                end,
                style: s.style(style),
                margins,
                effect,
                text,
            });
        }
        s.sort();
        s
    }

    /// 找不到就用 `Default`。名字一样的，后面写的算数。
    pub fn style(&self, name: &str) -> usize {
        let name = name.trim_start_matches([' ', '*']).trim_end();
        let find = |n: &str| self.styles.iter().rposition(|s| s.name == n);
        find(name).or_else(|| find("Default")).unwrap_or(0)
    }

    fn sort(&mut self) {
        self.events
            .retain(|e| e.end > e.start && !e.text.trim().is_empty());
        self.events.sort_by_key(|e| (e.start, e.order));
    }
}

impl Reader {
    fn new() -> Reader {
        Reader {
            script: Script {
                play: (384.0, 288.0),
                layout: None,
                wrap: 0,
                scaled: false,
                kerning: false,
                matrix: Matrix::Unsaid,
                styles: Vec::new(),
                events: Vec::new(),
                fonts: Vec::new(),
            },
            part: Part::None,
            looks: columns(STYLE_COLUMNS),
            lines: columns(EVENT_COLUMNS),
            old: false,
            play: (0.0, 0.0),
            layout: (0.0, 0.0),
            font: None,
        }
    }

    fn line(&mut self, l: &str) {
        let l = l
            .trim_start_matches('\u{feff}')
            .trim_end_matches(['\r', '\0']);
        let head = l.trim();
        // 字体的内容里也可能有方括号，长得像栏目名的才算。
        let title = head.strip_prefix('[').and_then(|h| h.strip_suffix(']'));
        if let Some(t) = title.map(str::to_ascii_lowercase) {
            let part = match t.trim() {
                "script info" => Part::Info,
                "v4+ styles" | "v4++ styles" => Part::Styles,
                "v4 styles" => {
                    self.old = true;
                    self.looks = columns(OLD_STYLE_COLUMNS);
                    self.lines = columns(OLD_EVENT_COLUMNS);
                    Part::Styles
                }
                "events" => Part::Events,
                "fonts" => Part::Fonts,
                "graphics" | "aegisub project garbage" | "aegisub extradata" => Part::Other,
                _ if self.part == Part::Fonts => return self.font_line(l),
                _ => Part::Other,
            };
            self.end_font();
            self.part = part;
            return;
        }
        if head.is_empty() || self.part != Part::Fonts && head.starts_with([';', '!']) {
            return;
        }
        match self.part {
            Part::Info | Part::None => self.info(head),
            Part::Styles => self.style(head),
            Part::Events => self.event(l.trim_start()),
            Part::Fonts => self.font_line(l),
            Part::Other => {}
        }
    }

    fn info(&mut self, l: &str) {
        let Some((k, v)) = l.split_once(':') else {
            return;
        };
        let yes = |v: &str| {
            let v = v.trim().to_ascii_lowercase();
            v.starts_with("yes") || whole(&v) != 0
        };
        match k.trim().to_ascii_lowercase().as_str() {
            "playresx" => self.play.0 = real(v),
            "playresy" => self.play.1 = real(v),
            "layoutresx" => self.layout.0 = real(v),
            "layoutresy" => self.layout.1 = real(v),
            "wrapstyle" => self.script.wrap = whole(v).clamp(0, 3) as u8,
            "scaledborderandshadow" => self.script.scaled = yes(v),
            "kerning" => self.script.kerning = yes(v),
            "ycbcr matrix" => {
                self.script.matrix = match v.trim().to_ascii_lowercase().as_str() {
                    "tv.601" => Matrix::Tv601,
                    _ => Matrix::Other,
                };
            }
            "scripttype" => self.old = v.trim().eq_ignore_ascii_case("v4.00"),
            _ => {}
        }
    }

    fn style(&mut self, l: &str) {
        let Some((k, v)) = l.split_once(':') else {
            return;
        };
        match k.trim().to_ascii_lowercase().as_str() {
            "format" => self.looks = columns(v),
            "style" => {
                let mut s = Style::default();
                let on = |v: &str| whole(v) != 0;
                for (name, v) in self.looks.iter().zip(v.split(',')) {
                    let v = v.trim();
                    match name.as_str() {
                        "name" => s.name = v.trim_start_matches('*').to_owned(),
                        "fontname" => s.font = v.to_owned(),
                        "fontsize" => s.size = real(v).max(0.0),
                        "primarycolour" => s.colours[0] = Colour::read(v),
                        "secondarycolour" => s.colours[1] = Colour::read(v),
                        "outlinecolour" => s.colours[2] = Colour::read(v),
                        "backcolour" => {
                            s.colours[3] = Colour::read(v);
                            // 老格式的边和影子是同一个颜色。
                            if self.old {
                                s.colours[2] = s.colours[3];
                                s.colours[3].clear = 0x80;
                            }
                        }
                        "bold" => s.bold = weight(whole(v)),
                        "italic" => s.italic = on(v),
                        "underline" => s.underline = on(v),
                        "strikeout" => s.strike = on(v),
                        "scalex" => s.scale.0 = real(v).max(0.0) / 100.0,
                        "scaley" => s.scale.1 = real(v).max(0.0) / 100.0,
                        "spacing" => s.spacing = real(v),
                        "angle" => s.angle = real(v),
                        "borderstyle" => s.border = whole(v) as i32,
                        "outline" => s.outline = real(v).max(0.0),
                        "shadow" => s.shadow = real(v),
                        "alignment" => {
                            s.align = if self.old {
                                old_align(whole(v))
                            } else {
                                whole(v).clamp(1, 9) as u8
                            };
                        }
                        "marginl" => s.margins[0] = real(v),
                        "marginr" => s.margins[1] = real(v),
                        "marginv" => s.margins[2] = real(v),
                        "encoding" => s.encoding = whole(v) as i32,
                        _ => {}
                    }
                }
                self.script.styles.push(s);
            }
            _ => {}
        }
    }

    fn event(&mut self, l: &str) {
        let Some((k, v)) = l.split_once(':') else {
            return;
        };
        match k.trim().to_ascii_lowercase().as_str() {
            "format" => self.lines = columns(v),
            "dialogue" => {
                let mut e = Event {
                    layer: 0,
                    order: self.script.events.len() as i64,
                    start: 0,
                    end: 0,
                    style: usize::MAX,
                    margins: [0.0; 3],
                    effect: String::new(),
                    text: String::new(),
                };
                // 最后一栏是内容，里面的逗号不分栏。
                let n = self.lines.len().max(1);
                for (name, v) in self.lines.iter().zip(v.splitn(n, ',')) {
                    match name.as_str() {
                        "layer" => e.layer = whole(v),
                        "start" => e.start = time(v),
                        "end" => e.end = time(v),
                        "style" => e.style = self.script.style(v),
                        "marginl" => e.margins[0] = real(v),
                        "marginr" => e.margins[1] = real(v),
                        "marginv" => e.margins[2] = real(v),
                        "effect" => e.effect = v.trim().to_owned(),
                        "text" => e.text = v.to_owned(),
                        _ => {}
                    }
                }
                self.script.events.push(e);
            }
            _ => {}
        }
    }

    /// 字体用一种类似 uuencode 的办法写成文字，一行 80 个字符。
    fn font_line(&mut self, l: &str) {
        if l.to_ascii_lowercase().starts_with("fontname:") {
            self.end_font();
            self.font = Some(Vec::new());
        } else if let Some(f) = &mut self.font {
            f.extend(l.bytes());
        }
    }

    fn end_font(&mut self) {
        let Some(f) = self.font.take() else { return };
        let mut out = Vec::with_capacity(f.len() / 4 * 3);
        for c in f.chunks(4) {
            let v = c
                .iter()
                .fold(0u32, |a, b| a << 6 | u32::from(b.wrapping_sub(33) & 63))
                << (6 * (4 - c.len()));
            out.extend(&v.to_be_bytes()[1..][..c.len().saturating_sub(1)]);
        }
        if !out.is_empty() {
            self.script.fonts.push(out);
        }
    }

    fn done(mut self) -> Script {
        self.end_font();
        let mut s = self.script;
        let (x, y) = (self.play.0.max(0.0), self.play.1.max(0.0));
        // 只写了一个的，另一个照 4:3 算，1024 高的例外。
        s.play = match (x > 0.0, y > 0.0) {
            (true, true) => (x, y),
            (false, true) if y == 1024.0 => (1280.0, y),
            (false, true) => ((y * 4.0 / 3.0).floor().max(1.0), y),
            (true, false) if x == 1280.0 => (x, 1024.0),
            (true, false) => (x, (x * 3.0 / 4.0).floor().max(1.0)),
            _ => (384.0, 288.0),
        };
        if self.layout.0 > 0.0 && self.layout.1 > 0.0 {
            s.layout = Some(self.layout);
        }
        if s.styles.is_empty() {
            s.styles.push(Style::default());
        }
        let n = s.styles.len();
        for e in &mut s.events {
            if e.style >= n {
                e.style = 0;
            }
        }
        s.sort();
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_colours() {
        assert_eq!(number("&H80112233&"), 0x8011_2233);
        assert_eq!(number("255"), 255);
        assert_eq!(number("-1"), u32::MAX);
        assert_eq!(real("1.5e2x"), 150.0);
        assert_eq!(real(".5"), 0.5);
        assert_eq!(real("-3px"), -3.0);
        assert_eq!(real("1e"), 1.0);
        let c = Colour::read("&H80FF0010");
        assert_eq!((c.rgb, c.clear), ([0x10, 0, 0xff], 0x80));
        assert_eq!((old_align(2), old_align(6), old_align(10)), (2, 8, 5));
    }

    #[test]
    fn reads_a_file() {
        let s = Script::read(
            "\u{feff}[Script Info]\n; 说明\nPlayResY: 720\nScaledBorderAndShadow: yes\n\
             [V4+ Styles]\nFormat: Name, Fontname, Fontsize, Bold, Alignment\n\
             Style: 甲,微软雅黑,40,-1,8\nStyle: Default,Arial,20,0,2\n[Events]\n\
             Format: Layer, Start, End, Style, Text\n\
             Dialogue: 1,0:00:02.00,0:00:03.50,*甲,你好, 世界\n\
             Comment: 0,0:00:00.00,0:00:09.00,甲,不显示\n\
             Dialogue: 0,0:00:01.00,0:00:02.00,没有,b\n\
             [Fonts]\nfontname: a.ttf\n!!!!\n",
        );
        assert_eq!(s.play, (960.0, 720.0));
        assert!(s.scaled);
        assert_eq!(s.events.len(), 2);
        assert_eq!(s.events[0].style, 1);
        let e = &s.events[1];
        assert_eq!((e.start, e.end, e.style, e.layer), (2000, 3500, 0, 1));
        assert_eq!(e.text, "你好, 世界");
        assert_eq!((s.styles[0].bold, s.styles[0].align), (700, 8));
        assert_eq!(s.fonts, [vec![0, 0, 0]]);
    }

    #[test]
    fn reads_packets() {
        let head = "[Script Info]\n[V4+ Styles]\nStyle: A,Arial,20\n[Events]\n";
        let p = [(500, 900, "1,2,A,名,0,0,30,,{\\b1}一, 二\0")];
        let s = Script::packets(head, p.into_iter());
        let e = &s.events[0];
        assert_eq!((e.order, e.layer, e.margins[2]), (1, 2, 30.0));
        assert_eq!(e.text, "{\\b1}一, 二");
    }
}
