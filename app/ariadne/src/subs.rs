//! 字幕：片子里自带的，和旁边同名的文件。选一条，按时间给出该显示的内容。
//! 来源的取法参考 Specular 的 `app/specular/src/app/player/subs.rs`（MIT）。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use slint::{Color, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};
use specular_subs::{Bitmap, Body, Cue, FileKind, Span, TextCue, Track};
use specular_video::extras::{Extras, iso639_2};

use crate::{Caption, Picture, Piece};

/// 每行字占画面高度的多少。
const LINE: f32 = 0.048;
/// 没有另外指定时，底部字幕离画面底边多远（占画面高度）。
const MARGIN: f32 = 0.05;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Origin {
    /// 片子里的第几条。
    Inside(usize),
    File(PathBuf),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Chinese {
    Simplified,
    Traditional,
    Unknown,
}

/// 一条可选的字幕。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    origin: Origin,
    /// 记住选了哪条用的，重开文件也不变。
    pub key: String,
    pub label: String,
    /// 从哪儿来：“内嵌”“SRT 文件”。
    pub note: String,
    chinese: Option<Chinese>,
    /// 知道是中文以外的语言。
    foreign: bool,
    default: bool,
    forced: bool,
    sdh: bool,
    /// 藏在画面里的隐藏字幕（CC）。
    caption: bool,
}

impl Source {
    fn file(movie: &Path, path: &Path) -> Source {
        let stem = movie.file_stem().unwrap_or_default().to_string_lossy();
        let own = path.file_stem().unwrap_or_default().to_string_lossy();
        // 片名后面剩下的部分，比如 `片名.简英.ass` 里的“简英”。
        let rest = match own.strip_prefix(&*stem) {
            Some(r) => r.trim_matches(['.', ' ', '_', '-']).to_owned(),
            None => own.into_owned(),
        };
        let code = specular_subs::file_language(&stem, path)
            .or_else(|| rest.split(['.', ' ', '_', '&']).find_map(chinese_tag));
        let flags = specular_subs::file_flags(path);
        let ext = path
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_uppercase();
        let named = (!rest.is_empty() && code.as_deref() != Some(&rest)).then_some(rest);
        let (chinese, foreign) = language(code.as_deref(), named.as_deref());
        Source {
            key: format!("file:{}", path.display()),
            label: label(code.as_deref(), chinese, named.as_deref())
                .unwrap_or_else(|| "同名字幕文件".into()),
            note: format!("{ext} 文件"),
            chinese,
            foreign,
            default: false,
            forced: flags.forced,
            sdh: flags.sdh,
            caption: false,
            origin: Origin::File(path.to_path_buf()),
        }
    }

    /// 自动选字幕时的先后，越小越先；`None` 不自动选。
    fn rank(&self) -> Option<u8> {
        if self.forced || self.caption {
            return None;
        }
        let file = matches!(self.origin, Origin::File(_));
        match self.chinese {
            Some(Chinese::Simplified) => Some(0),
            Some(Chinese::Unknown) => Some(1),
            // 专门放在片子旁边、又没写语言的，多半就是想看的。
            None if file && !self.foreign => Some(1),
            Some(Chinese::Traditional) => Some(2),
            None if file => Some(3),
            None => self.default.then_some(4),
        }
    }
}

/// 文件名里常见的中文写法，换成语言代码。
fn chinese_tag(part: &str) -> Option<String> {
    let p = part.to_ascii_lowercase();
    let hans = ["chs", "sc", "gb", "zhs", "简", "simplified"];
    let hant = ["cht", "tc", "big5", "zht", "繁", "traditional"];
    let hit = |list: &[&str]| {
        list.iter()
            .any(|t| if t.is_ascii() { p == *t } else { p.contains(t) })
    };
    if hit(&hans) {
        Some("zh-Hans".into())
    } else if hit(&hant) {
        Some("zh-Hant".into())
    } else {
        p.contains('中').then(|| "zh".into())
    }
}

/// 是不是中文、哪一种；以及是不是确定的外语。
fn language(code: Option<&str>, name: Option<&str>) -> (Option<Chinese>, bool) {
    let by_name = name.and_then(|n| {
        n.split([' ', '.', '_', '&', '(', ')', '/'])
            .find_map(chinese_tag)
    });
    let Some(code) = code.filter(|c| *c != "und").or(by_name.as_deref()) else {
        return (None, false);
    };
    let tagged = chinese_tag(code).unwrap_or_else(|| code.to_owned());
    let mut parts = tagged.split(['-', '_']);
    let base = parts.next().unwrap_or_default().to_ascii_lowercase();
    if base != "zh" && iso639_2(&base) != Some("zh") {
        return (None, true);
    }
    let region = parts.next().unwrap_or_default().to_ascii_lowercase();
    let kind = match region.as_str() {
        "hans" | "cn" | "sg" => Chinese::Simplified,
        "hant" | "tw" | "hk" | "mo" => Chinese::Traditional,
        // 代码只说是中文，看名字里写没写。
        _ => match by_name.as_deref() {
            Some("zh-Hans") => Chinese::Simplified,
            Some("zh-Hant") => Chinese::Traditional,
            _ => Chinese::Unknown,
        },
    };
    (Some(kind), false)
}

fn label(code: Option<&str>, chinese: Option<Chinese>, name: Option<&str>) -> Option<String> {
    let lang = match (chinese, code) {
        (Some(Chinese::Simplified), _) => Some("简体中文".to_owned()),
        (Some(Chinese::Traditional), _) => Some("繁体中文".to_owned()),
        (Some(Chinese::Unknown), _) => Some("中文".to_owned()),
        (None, Some(c)) if c != "und" => Some(language_name(c)),
        _ => None,
    };
    match (lang, name) {
        // 名字只是把语言又说了一遍就不重复。
        (Some(l), Some(n)) if !l.contains(n) && n.chars().count() > 1 => {
            Some(format!("{l}（{n}）"))
        }
        (Some(l), _) => Some(l),
        (None, n) => n.map(str::to_owned),
    }
}

pub fn language_name(code: &str) -> String {
    let base = code
        .split(['-', '_'])
        .next()
        .unwrap_or(code)
        .to_ascii_lowercase();
    let two = iso639_2(&base).unwrap_or(&base);
    match two {
        "en" => "英语",
        "ja" => "日语",
        "ko" => "韩语",
        "fr" => "法语",
        "de" => "德语",
        "es" => "西班牙语",
        "pt" => "葡萄牙语",
        "it" => "意大利语",
        "ru" => "俄语",
        "th" => "泰语",
        "vi" => "越南语",
        "id" => "印尼语",
        "ms" => "马来语",
        "ar" => "阿拉伯语",
        "tr" => "土耳其语",
        "nl" => "荷兰语",
        "pl" => "波兰语",
        "sv" => "瑞典语",
        "da" => "丹麦语",
        "no" | "nb" => "挪威语",
        "fi" => "芬兰语",
        "cs" => "捷克语",
        "el" => "希腊语",
        "he" => "希伯来语",
        "hi" => "印地语",
        "hu" => "匈牙利语",
        "ro" => "罗马尼亚语",
        "uk" => "乌克兰语",
        _ => code,
    }
    .to_owned()
}

/// 拖进来的是不是字幕文件。
pub fn is_subtitle(p: &Path) -> bool {
    FileKind::of(p).is_some()
}

/// 一部片子的字幕。
pub struct Subs {
    movie: PathBuf,
    extras: Option<Arc<Extras>>,
    pub sources: Vec<Source>,
    /// 用户另外指定的文件。
    added: Vec<PathBuf>,
    /// 读不了的，不再列出来。
    broken: Vec<String>,
    /// 选中的那条的 `key`。
    pub chosen: Option<String>,
    by_hand: bool,
    /// 每条字幕晚多少毫秒出来，负的是早。
    late: HashMap<String, i64>,
    /// 字放大多少。
    pub size: f32,
    track: Option<(String, Track)>,
    /// 此刻屏幕上的是第几条字幕，没变就不重画。
    shown: Vec<usize>,
}

/// 屏幕上此刻的字幕。
#[derive(Default)]
pub struct Screen {
    /// 从上到下。
    pub bottom: Vec<Caption>,
    pub top: Vec<Caption>,
    /// 自己指定了位置的。
    pub free: Vec<Caption>,
    pub pictures: Vec<Picture>,
}

impl Subs {
    pub fn new(movie: &Path, remembered: Option<String>, late: i64, size: f32) -> Subs {
        let mut s = Subs {
            movie: movie.to_path_buf(),
            extras: None,
            sources: Vec::new(),
            added: Vec::new(),
            broken: Vec::new(),
            by_hand: remembered.is_some(),
            late: remembered.iter().map(|k| (k.clone(), late)).collect(),
            size,
            chosen: remembered,
            track: None,
            shown: Vec::new(),
        };
        if let Some(f) = s.chosen.as_deref().and_then(|k| k.strip_prefix("file:")) {
            let f = PathBuf::from(f);
            if f.is_file() {
                s.added.push(f);
            }
        }
        s.list();
        s
    }

    fn list(&mut self) {
        self.sources.clear();
        if let Some(x) = &self.extras {
            for (i, s) in x.subtitles.iter().enumerate() {
                let caption = [specular_subs::CEA_608, specular_subs::CEA_708]
                    .contains(&s.info.codec.as_str());
                let (code, name) = (s.info.lang.as_deref(), s.info.name.as_deref());
                let (chinese, foreign) = language(code, name);
                let mut l = label(code, chinese, name).unwrap_or_else(|| format!("字幕 {}", i + 1));
                if s.info.forced {
                    l += "（仅外语部分）";
                }
                self.sources.push(Source {
                    origin: Origin::Inside(i),
                    key: format!("track:{}", s.info.id),
                    label: l,
                    note: if caption { "CC" } else { "内嵌" }.into(),
                    chinese,
                    foreign,
                    default: s.info.default,
                    forced: s.info.forced,
                    sdh: s.info.hearing_impaired,
                    caption,
                });
            }
        }
        let mut found = specular_subs::beside(&self.movie);
        found.retain(|f| !self.added.contains(f));
        for f in found.iter().chain(&self.added) {
            self.sources.push(Source::file(&self.movie, f));
        }
        self.sources.retain(|s| !self.broken.contains(&s.key));
        if !self.by_hand || self.current().is_none() && self.extras.is_some() {
            self.chosen = pick(&self.sources).map(|i| self.sources[i].key.clone());
        }
    }

    /// 片子里的字幕读出来了。
    pub fn found(&mut self, x: Extras) {
        self.extras = Some(Arc::new(x));
        self.list();
    }

    pub fn current(&self) -> Option<&Source> {
        let k = self.chosen.as_deref()?;
        self.sources.iter().find(|s| s.key == k)
    }

    pub fn choose(&mut self, row: usize) {
        if let Some(s) = self.sources.get(row) {
            self.chosen = Some(s.key.clone());
            self.by_hand = true;
        }
    }

    /// 加上并选中一个字幕文件。
    pub fn add(&mut self, file: &Path) {
        let key = format!("file:{}", file.display());
        self.broken.retain(|k| *k != key);
        if !self.sources.iter().any(|s| s.key == key) {
            self.added.push(file.to_path_buf());
        }
        self.chosen = Some(key);
        self.by_hand = true;
        self.list();
    }

    /// 用户亲自选过的才值得记住。
    pub fn remembered(&self) -> Option<String> {
        self.chosen.clone().filter(|_| self.by_hand)
    }

    /// 现在这条晚多少毫秒出来。
    pub fn late(&self) -> i64 {
        let k = self.chosen.as_ref();
        k.and_then(|k| self.late.get(k)).copied().unwrap_or(0)
    }

    /// 让现在这条晚 `ms` 毫秒出来。调过的就是选定了的，下次还用它。
    pub fn set_late(&mut self, ms: i64) {
        if let Some(k) = self.current().map(|s| s.key.clone()) {
            self.chosen = Some(k.clone());
            self.late.insert(k, ms);
            self.by_hand = true;
            self.refresh();
        }
    }

    /// 现在这条是文字，不是一张张图：能放大。
    pub fn is_text(&self) -> bool {
        self.track.as_ref().is_none_or(|(_, t)| {
            let mut c = t.cues.iter();
            !c.any(|c| matches!(c.body, Body::Bitmap(_)))
        })
    }

    /// 选中的这条还没读，给出读它的办法（在后台做）。
    pub fn job(&self) -> Option<impl FnOnce() -> (String, Result<Track, String>) + Send + use<>> {
        let s = self.current()?.clone();
        if self.track.as_ref().is_some_and(|(k, _)| *k == s.key) {
            return None;
        }
        let extras = self.extras.clone();
        Some(move || {
            let r = match &s.origin {
                Origin::File(p) => {
                    let hint = s.chinese.map(|c| match c {
                        Chinese::Traditional => "zh-TW",
                        _ => "zh-CN",
                    });
                    specular_subs::read_file(p, None, hint.or(Some("zh-CN"))).map(|(t, _)| t)
                }
                Origin::Inside(i) => {
                    let Some(s) = extras.as_ref().and_then(|x| x.subtitles.get(*i)) else {
                        return (s.key, Err("找不到这条字幕".into()));
                    };
                    let packets = s
                        .packets
                        .iter()
                        .map(|p| (p.start_us, p.dur_us, p.data.as_slice()));
                    specular_subs::decode_stream(&s.info.codec, &s.private, packets)
                }
            };
            (s.key, r.map_err(explain))
        })
    }

    pub fn loaded(&mut self, key: String, track: Track) {
        self.track = Some((key, track));
        self.shown.clear();
    }

    /// 这条读不了：退回原来那条；原来没有就另选一条。
    pub fn failed(&mut self, key: String) {
        self.added
            .retain(|f| key != format!("file:{}", f.display()));
        self.broken.push(key);
        self.chosen = self.track.as_ref().map(|(k, _)| k.clone());
        self.list();
    }

    /// 下次一定重画（换了字幕、开关过）。
    pub fn refresh(&mut self) {
        self.shown = vec![usize::MAX];
    }

    /// 播放到 `seconds` 时该显示什么；和上次一样就是 `None`。`aspect` 是画面的宽高比。
    pub fn at(&mut self, seconds: f64, on: bool, aspect: f32) -> Option<Screen> {
        let start = self.extras.as_ref().map_or(0, |x| x.picture_start_us);
        let t = (seconds * 1e6) as i64 + start - self.late() * 1000;
        let cues: &[Cue] = match &self.track {
            Some((k, t)) if on && Some(k) == self.chosen.as_ref() => &t.cues,
            _ => &[],
        };
        let end = cues.partition_point(|c| c.start_us <= t);
        let now: Vec<usize> = (0..end).filter(|&i| cues[i].end_us > t).collect();
        if now == self.shown {
            return None;
        }
        let screen = screen(now.iter().map(|&i| &cues[i]), aspect, self.size);
        self.shown = now;
        Some(screen)
    }
}

/// 自动选哪一条：简体、没写明的中文、繁体，再到旁边的外语文件和片子标为默认的。
fn pick(sources: &[Source]) -> Option<usize> {
    sources
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            let file = matches!(s.origin, Origin::File(_));
            Some(((s.rank()?, s.sdh, !file, i), i))
        })
        .min()
        .map(|(_, i)| i)
}

fn explain(e: specular_subs::Error) -> String {
    use specular_subs::Error::{Io, Malformed, Unsupported};
    match e {
        Unsupported(what) => format!("暂时不支持：{what}"),
        Malformed(_) => "读不了：文件已损坏，或者内容和扩展名对不上".into(),
        Io(why) => format!("读不了：{why}"),
    }
}

fn screen<'a>(cues: impl Iterator<Item = &'a Cue>, aspect: f32, size: f32) -> Screen {
    let mut s = Screen::default();
    for c in cues {
        match &c.body {
            Body::Bitmap(b) => s.pictures.push(picture(b)),
            Body::Text(t) if t.is_empty() => {}
            Body::Text(t) => {
                let v = caption(t, aspect, size);
                match (t.pos, t.align) {
                    (Some(_), _) | (None, 4..=6) => s.free.push(v),
                    (None, 7..=9) => s.top.push(v),
                    _ => s.bottom.push(v),
                }
            }
        }
    }
    // 边距大的离边远；一样时先出现的在下面，后来的往上摞。
    s.bottom.reverse();
    s.bottom.sort_by(|a, b| b.margin.total_cmp(&a.margin));
    s.top.sort_by(|a, b| a.margin.total_cmp(&b.margin));
    s
}

fn picture(b: &Bitmap) -> Picture {
    let (cw, ch) = (b.canvas.0.max(1) as f32, b.canvas.1.max(1) as f32);
    let image = if b.rgba.len() == b.w as usize * b.h as usize * 4 {
        Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
            &b.rgba, b.w, b.h,
        ))
    } else {
        Image::default()
    };
    Picture {
        image,
        x: b.x as f32 / cw,
        y: b.y as f32 / ch,
        w: b.w as f32 / cw,
        h: b.h as f32 / ch,
    }
}

fn color(c: Option<[u8; 4]>, or: Color) -> Color {
    // 带样式的文件把“默认颜色”写成白色。
    c.map_or(or, |[r, g, b, a]| Color::from_argb_u8(a.max(64), r, g, b))
}

fn caption(t: &TextCue, aspect: f32, size: f32) -> Caption {
    let (white, black) = (
        Color::from_rgb_u8(255, 255, 255),
        Color::from_argb_u8(235, 0, 0, 0),
    );
    let spans = || {
        t.lines
            .iter()
            .flatten()
            .filter(|s| !s.text.trim().is_empty())
    };
    let first = spans().next();
    let style = |s: &Span| (s.colour, s.bold, s.italic);
    let mixed = spans().any(|s| Some(style(s)) != first.map(style));
    let scale = spans().map(|s| s.scale).fold(0.0, f32::max);
    let scale = if scale > 0.0 { scale } else { 1.0 } * size;
    // 混着几种样式的行不会自动换行，放不下就整段用同一种样式。
    let fits = t.lines.iter().all(|l| {
        let w: f32 = l.iter().flat_map(|s| s.text.chars()).map(em).sum();
        w * scale * LINE <= 0.9 * aspect
    });
    let mixed = mixed && fits;
    let most = |f: fn(&Span) -> bool| {
        let n = |on: bool| {
            spans()
                .filter(|s| f(s) == on)
                .map(|s| s.text.chars().count())
                .sum::<usize>()
        };
        n(true) > n(false)
    };
    let lines = if mixed { &t.lines[..] } else { &[] };
    let pieces = lines.iter().map(|l| {
        ModelRc::new(VecModel::from_iter(l.iter().map(|s| Piece {
            text: keep_edges(&s.text).into(),
            color: color(s.colour, white),
            bold: s.bold,
            italic: s.italic,
        })))
    });
    let row = (t.align.clamp(1, 9) - 1) / 3;
    let (x, y) = t.pos.unwrap_or((
        [0.05, 0.5, 0.95][usize::from((t.align.clamp(1, 9) - 1) % 3)],
        0.5,
    ));
    Caption {
        text: t.plain_text().into(),
        mixed,
        lines: ModelRc::new(VecModel::from_iter(pieces)),
        color: color(first.and_then(|s| s.colour), white),
        outline: color(spans().find_map(|s| s.outline), black),
        bold: most(|s| s.bold),
        italic: most(|s| s.italic),
        scale,
        col: i32::from((t.align.clamp(1, 9) - 1) % 3),
        row: i32::from(row),
        x,
        y,
        margin: t.margin_v.unwrap_or(MARGIN).clamp(0.0, 0.9),
    }
}

/// 一个字大约多宽（以字号为单位）。
fn em(c: char) -> f32 {
    if (c as u32) < 0x1100 { 0.55 } else { 1.0 }
}

/// 首尾的空格排版时会被去掉，换成不会去掉的。
fn keep_edges(s: &str) -> String {
    let inner = s.trim_matches(' ');
    if inner.is_empty() {
        return "\u{a0}".repeat(s.len());
    }
    let left = s.len() - s.trim_start_matches(' ').len();
    let right = s.len() - s.trim_end_matches(' ').len();
    format!("{}{inner}{}", "\u{a0}".repeat(left), "\u{a0}".repeat(right))
}

/// 选字幕文件的对话框里列出的类型。
pub const TYPES: &[&str] = &[
    "srt", "ass", "ssa", "vtt", "sub", "idx", "sup", "ttml", "dfxp", "lrc",
];

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str) -> Source {
        Source::file(Path::new("D:/片/电影.mkv"), &Path::new("D:/片").join(name))
    }

    #[test]
    fn names_of_files() {
        assert_eq!(file("电影.srt").label, "同名字幕文件");
        assert_eq!(file("电影.chs.srt").label, "简体中文");
        assert_eq!(file("电影.简英.ass").label, "简体中文（简英）");
        assert_eq!(file("电影.zh-TW.srt").label, "繁体中文");
        assert_eq!(file("电影.en.srt").label, "英语");
        assert_eq!(file("电影.eng.srt").label, "英语");
        assert_eq!(file("电影.ass").note, "ASS 文件");
    }

    #[test]
    fn languages() {
        let l =
            |c: &str, n: &str| language((!c.is_empty()).then_some(c), (!n.is_empty()).then_some(n));
        assert_eq!(l("chi", "简体"), (Some(Chinese::Simplified), false));
        assert_eq!(l("zho", "Traditional"), (Some(Chinese::Traditional), false));
        assert_eq!(l("zh", ""), (Some(Chinese::Unknown), false));
        assert_eq!(l("zh-HK", ""), (Some(Chinese::Traditional), false));
        assert_eq!(l("eng", ""), (None, true));
        assert_eq!(l("und", ""), (None, false));
        assert_eq!(l("", ""), (None, false));
    }

    #[test]
    fn picks_what_you_would() {
        let picked = |names: &[&str]| {
            let v: Vec<_> = names.iter().map(|n| file(n)).collect();
            pick(&v).map(|i| names[i].to_owned())
        };
        assert_eq!(
            picked(&["电影.en.srt", "电影.cht.srt", "电影.chs.srt"]),
            Some("电影.chs.srt".into())
        );
        assert_eq!(
            picked(&["电影.en.srt", "电影.srt"]),
            Some("电影.srt".into())
        );
        assert_eq!(picked(&["电影.en.srt"]), Some("电影.en.srt".into()));
        assert_eq!(picked(&["电影.zh.forced.srt"]), None);
        assert_eq!(picked(&[]), None);
    }

    #[test]
    fn one_style_wraps_and_mixed_styles_keep_colours() {
        let plain = specular_subs::markup::parse("你好\n世界");
        let c = caption(&plain, 16.0 / 9.0, 1.0);
        assert!(!c.mixed);
        assert_eq!(c.text, "你好\n世界");
        let two = specular_subs::markup::parse("<i>a</i> <font color=\"red\">b</font>");
        assert!(caption(&two, 16.0 / 9.0, 1.0).mixed);
        // 太长：放弃逐段上色，好让它换行。
        let long = format!("<i>斜</i>{}", "很长".repeat(30));
        assert!(!caption(&specular_subs::markup::parse(&long), 16.0 / 9.0, 1.0).mixed);
    }

    #[test]
    fn stacks_upwards() {
        let cue = |s: &str, margin| {
            let mut t = specular_subs::markup::parse(s);
            t.margin_v = margin;
            Cue {
                start_us: 0,
                end_us: 1,
                body: Body::Text(t),
            }
        };
        let order = |v: &[Cue]| {
            screen(v.iter(), 1.8, 1.0)
                .bottom
                .iter()
                .map(|c| c.text.to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(order(&[cue("先", None), cue("后", None)]), ["后", "先"]);
        // 双语字幕按边距分上下。
        assert_eq!(
            order(&[cue("下", Some(0.02)), cue("上", Some(0.1))]),
            ["上", "下"]
        );
    }

    #[test]
    fn spaces_at_the_edges_stay() {
        assert_eq!(keep_edges(" a b "), "\u{a0}a b\u{a0}");
        assert_eq!(keep_edges("  "), "\u{a0}\u{a0}");
    }

    #[test]
    fn late_subtitles() {
        let cue = Cue {
            start_us: 2_000_000,
            end_us: 3_000_000,
            body: Body::Text(specular_subs::markup::parse("字")),
        };
        let mut s = Subs::new(Path::new("没有这个.mkv"), None, 0, 1.0);
        s.sources = vec![file("片.srt")];
        s.choose(0);
        let key = s.chosen.clone().unwrap();
        let track = Track {
            cues: vec![cue],
            ..Track::default()
        };
        s.loaded(key, track);
        let seen = |s: &mut Subs, t: f64| {
            s.refresh();
            !s.at(t, true, 1.8).unwrap().bottom.is_empty()
        };
        assert!(seen(&mut s, 2.1) && !seen(&mut s, 3.1));
        s.set_late(500);
        assert!(!seen(&mut s, 2.4) && seen(&mut s, 3.4));
        s.set_late(-500);
        assert!(seen(&mut s, 1.6) && !seen(&mut s, 2.6));
    }

    #[test]
    fn an_unreadable_file_gives_way() {
        let dir = std::env::temp_dir().join(format!("ariadne-subs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for f in ["片.chs.srt", "片.en.srt", "另外.srt"] {
            std::fs::write(dir.join(f), "").unwrap();
        }
        let key = |f: &str| format!("file:{}", dir.join(f).display());
        let mut s = Subs::new(&dir.join("片.mkv"), None, 0, 1.0);
        assert_eq!(s.chosen, Some(key("片.chs.srt")));
        // 自动选的读不了：换下一条合适的，不再列出坏的。
        s.failed(key("片.chs.srt"));
        assert_eq!(s.chosen, Some(key("片.en.srt")));
        assert_eq!(s.sources.len(), 1);
        // 另外加的读不了：退回正在用的那条。
        s.loaded(key("片.en.srt"), Track::default());
        s.add(&dir.join("另外.srt"));
        assert_eq!(s.chosen, Some(key("另外.srt")));
        s.failed(key("另外.srt"));
        assert_eq!(s.chosen, Some(key("片.en.srt")));
        // 文件修好了再加，还能用。
        s.add(&dir.join("另外.srt"));
        assert_eq!(s.current().map(|c| c.key.clone()), Some(key("另外.srt")));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
