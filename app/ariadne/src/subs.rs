//! 字幕：片子里自带的，和旁边同名的文件。选一条，按时间给出该显示的内容。
//! 来源的取法参考 Specular 的 `app/specular/src/app/player/subs.rs`（MIT）。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ariadne_read::ass::{Ass, Script, View};
use slint::{Color, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, VecModel};
use specular_anim::Waker;
use specular_core::Source as File;
use specular_subs::{Bitmap, Body, Cue, FileKind, Flow, Language, Span, TextCue, Track};
use specular_video::extras::{Extras, SubStream, TrackInfo, iso639_2, lang_matches};

use crate::faces::Faces;
use crate::settings;
use crate::signs::{self, Painter, Sign};
use crate::{Caption, Piece};

/// 每行字占画面高度的多少。
const LINE: f32 = 0.048;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Origin {
    /// 片子里的第几条。
    Inside(usize),
    /// 文件，和里面的第几种语言。
    File(PathBuf, usize),
}

/// 一个字幕文件；`inside` 是里面的各种语言，只有一种就空着（DVD 的 `.idx`、韩国的 `.smi`
/// 里可能有好几种）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    path: PathBuf,
    inside: Vec<Language>,
    /// 只装着字幕的 Matroska（`.mks`）里的每一条。
    tracks: Vec<TrackInfo>,
}

impl Found {
    pub fn of(path: &Path) -> Found {
        let tracks = if is_mks(path) {
            tracks(path)
        } else {
            Vec::new()
        };
        Found {
            inside: specular_subs::languages(path),
            tracks: tracks.into_iter().map(|s| s.info).collect(),
            path: path.to_path_buf(),
        }
    }
}

fn is_mks(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("mks"))
}

/// `.mks` 里的字幕；读不了就是一条也没有。
fn tracks(path: &Path) -> Vec<SubStream> {
    let file = File::open(path);
    file.map_or_else(
        |_| Vec::new(),
        |f| specular_video::extras::read(f.bytes()).subtitles,
    )
}

/// 片子旁边的 `.mks`：同名，或者名字后面再加语言。
fn mks_beside(movie: &Path) -> Vec<PathBuf> {
    let (Some(dir), Some(stem)) = (movie.parent(), movie.file_stem()) else {
        return Vec::new();
    };
    let stem = stem.to_string_lossy();
    let own = |p: &PathBuf| {
        let s = p.file_stem().unwrap_or_default().to_string_lossy();
        is_mks(p) && (s.strip_prefix(&*stem)).is_some_and(|r| r.is_empty() || r.starts_with('.'))
    };
    let all = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let mut all: Vec<PathBuf> = all.map(|e| e.path()).filter(own).collect();
    all.sort();
    all
}

/// 记住选了哪个文件里的第几种语言；文件名里不会有竖线。
fn file_key(path: &Path, which: usize) -> String {
    match which {
        0 => format!("file:{}", path.display()),
        n => format!("file:{}|{n}", path.display()),
    }
}

/// `file_key` 里的文件。
fn key_file(key: &str) -> Option<&str> {
    let file = key.strip_prefix("file:")?;
    Some(file.split_once('|').map_or(file, |(f, _)| f))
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
    /// 文件里写的语言代码。
    code: Option<String>,
    /// 知道是中文以外的语言。
    foreign: bool,
    default: bool,
    forced: bool,
    sdh: bool,
    /// 说的是影片创作者的评论，不是片中的对白。
    comments: bool,
    /// 藏在画面里的隐藏字幕（CC）。
    caption: bool,
}

impl Source {
    /// 片子（或 `.mks`）里的第 `i` 条。
    fn track(i: usize, info: &TrackInfo) -> Source {
        let caption = [specular_subs::CEA_608, specular_subs::CEA_708].contains(&&*info.codec);
        let (code, name) = (info.lang.as_deref(), info.name.as_deref());
        let (chinese, foreign) = language(code, name);
        let mut l = label(code, chinese, name).unwrap_or_else(|| tf!("字幕 {n}", n = i + 1));
        if info.forced {
            l = ariadne_lang::aside(l, t!("仅外语部分"));
        }
        if info.commentary && name.is_none() {
            l = ariadne_lang::aside(l, t!("创作者评论"));
        }
        Source {
            code: code.map(str::to_owned),
            origin: Origin::Inside(i),
            key: format!("track:{}", info.id),
            label: l,
            note: if caption { "CC" } else { t!("内嵌") }.into(),
            chinese,
            foreign,
            default: info.default,
            forced: info.forced,
            sdh: info.hearing_impaired,
            comments: info.commentary,
            caption,
        }
    }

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
            key: file_key(path, 0),
            label: label(code.as_deref(), chinese, named.as_deref())
                .unwrap_or_else(|| t!("同名字幕文件").into()),
            note: tf!("{kind} 文件", kind = ext),
            chinese,
            code,
            foreign,
            default: false,
            forced: flags.forced,
            sdh: flags.sdh,
            comments: false,
            caption: false,
            origin: Origin::File(path.to_path_buf(), 0),
        }
    }

    /// 一个文件里的各种语言，每种一条。
    fn files(movie: &Path, f: &Found) -> Vec<Source> {
        let whole = Source::file(movie, &f.path);
        if !f.tracks.is_empty() {
            let each = f.tracks.iter().enumerate().map(|(i, t)| Source {
                origin: Origin::File(f.path.clone(), i),
                key: file_key(&f.path, i),
                note: whole.note.clone(),
                ..Source::track(i, t)
            });
            return each.collect();
        }
        if f.inside.is_empty() {
            return vec![whole];
        }
        let each = f.inside.iter().enumerate().map(|(i, l)| {
            let (code, name) = (l.code.as_deref(), l.name.as_deref());
            let (chinese, foreign) = language(code, name);
            Source {
                origin: Origin::File(f.path.clone(), i),
                key: file_key(&f.path, i),
                label: label(code, chinese, name).unwrap_or_else(|| tf!("字幕 {n}", n = i + 1)),
                chinese,
                code: l.code.clone(),
                foreign,
                ..whole.clone()
            }
        });
        each.collect()
    }

    /// 自动选字幕时的先后，越小越先；`None` 不自动选。`want` 是设置里说先看哪种
    /// （`settings::SUBTITLES`），`own` 是界面用的那种。
    fn rank(&self, want: &str, own: &str) -> Option<u8> {
        if self.forced || self.caption {
            return None;
        }
        match want {
            "hans" => self.chinese_rank(),
            "hant" => self.chinese_rank().map(|r| match r {
                0 => 2,
                2 => 0,
                r => r,
            }),
            "" if self.default => Some(0),
            w if !w.is_empty() && self.speaks(w) => Some(0),
            _ if want == own => self.other_rank(),
            _ => self.rank(own, own).map(|r| r + 1),
        }
    }

    fn speaks(&self, lang: &str) -> bool {
        self.code.as_deref().is_some_and(|c| lang_matches(c, lang))
    }

    /// 不是要找的语言时。
    fn other_rank(&self) -> Option<u8> {
        match self.origin {
            // 专门放在片子旁边、又没写语言的，多半就是想看的。
            Origin::File(..) if !self.foreign && self.chinese.is_none() => Some(1),
            Origin::File(..) => Some(3),
            _ => self.default.then_some(2),
        }
    }

    fn chinese_rank(&self) -> Option<u8> {
        let file = matches!(self.origin, Origin::File(..));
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
        (Some(Chinese::Simplified), _) => Some(t!("简体中文").to_owned()),
        (Some(Chinese::Traditional), _) => Some(t!("繁体中文").to_owned()),
        (Some(Chinese::Unknown), _) => Some(t!("中文").to_owned()),
        (None, Some(c)) if c != "und" => Some(language_name(c)),
        _ => None,
    };
    match (lang, name) {
        // 名字只是把语言又说了一遍就不重复。
        (Some(l), Some(n)) if !l.contains(n) && n.chars().count() > 1 => {
            Some(ariadne_lang::aside(l, n))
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
        "en" => t!("英语"),
        "ja" => t!("日语"),
        "ko" => t!("韩语"),
        "fr" => t!("法语"),
        "de" => t!("德语"),
        "es" => t!("西班牙语"),
        "pt" => t!("葡萄牙语"),
        "it" => t!("意大利语"),
        "ru" => t!("俄语"),
        "th" => t!("泰语"),
        "vi" => t!("越南语"),
        "id" => t!("印尼语"),
        "ms" => t!("马来语"),
        "ar" => t!("阿拉伯语"),
        "tr" => t!("土耳其语"),
        "nl" => t!("荷兰语"),
        "pl" => t!("波兰语"),
        "sv" => t!("瑞典语"),
        "da" => t!("丹麦语"),
        "no" | "nb" => t!("挪威语"),
        "fi" => t!("芬兰语"),
        "cs" => t!("捷克语"),
        "el" => t!("希腊语"),
        "he" => t!("希伯来语"),
        "hi" => t!("印地语"),
        "hu" => t!("匈牙利语"),
        "ro" => t!("罗马尼亚语"),
        "uk" => t!("乌克兰语"),
        "bn" => t!("孟加拉语"),
        _ => code,
    }
    .to_owned()
}

/// 拖进来的是不是字幕文件。
pub fn is_subtitle(p: &Path) -> bool {
    is_mks(p) || FileKind::of_file(p).is_some()
}

/// 哪一条字幕，和读它的结果。
pub type Fetched = (String, Result<Words, String>);

/// 读好的一条字幕。
pub enum Words {
    Plain(Track),
    /// 带特效的，照作者写的样子画。
    Drawn(Arc<Ass>),
}

/// 画面此刻的情况。
pub struct Now {
    pub seconds: f64,
    /// 下一帧的时间；停着就没有。
    pub next: Option<f64>,
    pub on: bool,
    pub view: View,
}

/// 一部片子的字幕。
pub struct Subs {
    movie: PathBuf,
    extras: Option<Arc<Extras>>,
    pub sources: Vec<Source>,
    /// 片子旁边同名的文件。
    beside: Vec<Found>,
    /// 用户另外指定的文件。
    added: Vec<Found>,
    /// 读不了的，不再列出来。
    broken: Vec<String>,
    /// 选中的那条的 `key`。
    pub chosen: Option<String>,
    by_hand: bool,
    /// 每条字幕晚多少毫秒出来，负的是早。
    late: HashMap<String, i64>,
    /// 字放大多少。
    pub size: f32,
    track: Option<(String, Words)>,
    /// 读它的时候片子里找到了多少条；边放边找，后来还会多。
    heard: usize,
    faces: Faces,
    /// 画特效字幕的。
    painter: Option<Painter>,
    /// 上次是照怎样的画面摆的。
    view: View,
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
    pub signs: Vec<Sign>,
}

impl Subs {
    pub fn new(movie: &Path, remembered: Option<String>, late: i64, size: f32) -> Subs {
        let mut s = Subs {
            movie: movie.to_path_buf(),
            extras: None,
            sources: Vec::new(),
            beside: Vec::new(),
            added: Vec::new(),
            broken: Vec::new(),
            faces: Faces::default(),
            by_hand: remembered.is_some(),
            late: remembered.iter().map(|k| (k.clone(), late)).collect(),
            size,
            chosen: remembered,
            track: None,
            heard: 0,
            painter: None,
            view: View::default(),
            shown: Vec::new(),
        };
        s.list();
        s
    }

    /// 找片子旁边的字幕文件，和上次选的那个；网络盘上要等一阵子，在后台做。
    pub fn search(&self) -> impl FnOnce() -> (Vec<Found>, Option<Found>) + Send + use<> {
        let movie = self.movie.clone();
        let chosen = self.chosen.as_deref();
        let chosen = chosen.and_then(key_file).map(PathBuf::from);
        move || {
            let mut near = specular_subs::beside(&movie);
            near.extend(mks_beside(&movie));
            let near = near.iter().map(|f| Found::of(f)).collect();
            let chosen = chosen.filter(|f| f.is_file());
            (near, chosen.map(|f| Found::of(&f)))
        }
    }

    /// 找到了。
    pub fn near(&mut self, files: Vec<Found>, chosen: Option<Found>) {
        self.beside = files;
        // 一起拖进来的可能就是它。
        let new = chosen.filter(|f| !self.added.contains(f));
        self.added.extend(new);
        self.list();
    }

    fn list(&mut self) {
        self.sources.clear();
        if let Some(x) = &self.extras {
            let all = x.subtitles.iter().enumerate();
            self.sources
                .extend(all.map(|(i, s)| Source::track(i, &s.info)));
        }
        let found = self.beside.iter().filter(|f| !self.added.contains(f));
        for f in found.chain(&self.added) {
            self.sources.extend(Source::files(&self.movie, f));
        }
        self.sources.retain(|s| !self.broken.contains(&s.key));
        // 还在找的时候，上次选的那条可能等会儿才出来。
        let all = self.extras.as_ref().is_some_and(|x| !x.more);
        if !self.by_hand || self.current().is_none() && all {
            self.chosen = pick(
                &self.sources,
                settings::now().sub_lang(),
                settings::own_words(),
            )
            .map(|i| self.sources[i].key.clone());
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
        let own = |k: &str| key_file(k) == Some(&*file.to_string_lossy());
        self.broken.retain(|k| !own(k));
        if !self.sources.iter().any(|s| own(&s.key)) {
            self.added.push(Found::of(file));
        }
        self.chosen = Some(file_key(file, 0));
        self.by_hand = true;
        self.list();
        // 里面有好几种语言的，先看设置里说的那种。
        let mine: Vec<Source> = self
            .sources
            .iter()
            .filter(|s| own(&s.key))
            .cloned()
            .collect();
        let set = settings::now();
        if let Some(i) = pick(&mine, set.sub_lang(), settings::own_words()) {
            self.chosen = Some(mine[i].key.clone());
        }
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
        self.track.as_ref().is_none_or(|(_, t)| match t {
            Words::Plain(t) => !pictured(t),
            Words::Drawn(_) => true,
        })
    }

    /// 选中的这条还没读，给出读它的办法（在后台做）。
    ///
    /// 带特效的，设置里可以说不照作者画，当普通的字幕看。
    pub fn job(
        &self,
        movie: Option<Arc<File>>,
    ) -> Option<(usize, impl FnOnce() -> Fetched + Send + use<>)> {
        let s = self.current()?.clone();
        let count = match s.origin {
            Origin::Inside(i) => {
                let x = self.extras.as_ref().and_then(|x| x.subtitles.get(i));
                x.map_or(0, |x| x.packets.len())
            }
            Origin::File(..) => 0,
        };
        if self.track.as_ref().is_some_and(|(k, _)| *k == s.key) && count == self.heard {
            return None;
        }
        let simple = settings::now().sub_ass == 1;
        let extras = self.extras.clone();
        let (path, key) = (self.movie.clone(), s.key.clone());
        let job = move || {
            let draw =
                |s: Script, beside: &Path| Arc::new(Ass::new(s, signs::fonts(&movie, beside)));
            let r = match &s.origin {
                Origin::File(p, which) if is_mks(p) => {
                    let file = match File::open(p) {
                        Ok(f) => Arc::new(f),
                        Err(e) => {
                            let e = specular_subs::Error::Io(e.to_string());
                            return (key, Err(explain(e)));
                        }
                    };
                    let all = specular_video::extras::read(file.bytes()).subtitles;
                    let Some(s) = all.get(*which) else {
                        return (key, Err(t!("未找到此字幕").into()));
                    };
                    // 它自己也可以带着字体。
                    let from = [movie.as_ref(), Some(&file)];
                    let own =
                        |s| Arc::new(Ass::new(s, signs::fonts(from.into_iter().flatten(), p)));
                    return (key, unpack(s, simple, own).map_err(explain));
                }
                Origin::File(p, which) => {
                    let hint = s.chinese.map(|c| match c {
                        Chinese::Traditional => "zh-TW",
                        _ => "zh-CN",
                    });
                    // 没写语言的，多半是界面那种语言。
                    let hint = hint
                        .or(s.code.as_deref())
                        .or(Some(ariadne_lang::current().tag));
                    let script = script(p, hint);
                    let styled = script.is_some();
                    if let Some(script) = script.filter(|_| !simple) {
                        return (key, Ok(Words::Drawn(draw(script, p))));
                    }
                    let t = specular_subs::read_language(p, *which, None, hint);
                    let t = t.map(|(t, _)| t);
                    t.map(|t| if styled { bare(t) } else { t })
                }
                Origin::Inside(i) => {
                    let Some(s) = extras.as_ref().and_then(|x| x.subtitles.get(*i)) else {
                        return (key, Err(t!("未找到此字幕").into()));
                    };
                    let read = unpack(s, simple, |s| draw(s, &path));
                    return (key, read.map_err(explain));
                }
            };
            (key, r.map(Words::Plain).map_err(explain))
        };
        Some((count, job))
    }

    /// `count`：读的时候片子里找到了多少条。
    pub fn loaded(&mut self, key: String, count: usize, words: Words, wake: Waker) {
        // 先读的后到，里面的少。
        if self.track.as_ref().is_some_and(|(k, _)| *k == key) && count < self.heard {
            return;
        }
        self.heard = count;
        self.painter = match &words {
            Words::Plain(_) => None,
            Words::Drawn(a) => Some(Painter::new(Arc::clone(a), wake)),
        };
        if let Words::Plain(t) = &words {
            let texts = t.cues.iter().filter_map(|c| match &c.body {
                Body::Text(t) => Some(t.plain_text()),
                Body::Bitmap(_) => None,
            });
            let texts: Vec<String> = texts.collect();
            self.faces = Faces::of(texts.iter().flat_map(|t| t.lines()));
        }
        self.track = Some((key, words));
        self.refresh();
    }

    /// 设置里改了怎么看，照新的重新读。
    pub fn again(&mut self) {
        self.track = None;
        self.painter = None;
        self.refresh();
    }

    /// 设置里改了先看哪种语言；亲自选过的不动。
    pub fn repick(&mut self) {
        self.list();
    }

    /// 这条读不了：退回原来那条；原来没有就另选一条。
    pub fn failed(&mut self, key: String) {
        self.added
            .retain(|f| f.inside.len() + f.tracks.len() > 0 || key != file_key(&f.path, 0));
        self.broken.push(key);
        self.chosen = self.track.as_ref().map(|(k, _)| k.clone());
        self.list();
    }

    /// 下次一定重画（换了字幕、开关过）。
    pub fn refresh(&mut self) {
        self.shown = vec![usize::MAX];
        if let Some(p) = &mut self.painter {
            p.refresh();
        }
    }

    /// 此刻该显示什么；和上次一样就是 `None`。
    pub fn at(&mut self, now: &Now) -> Option<Screen> {
        let start = self.extras.as_ref().map_or(0, |x| x.picture_start_us);
        let shift = start - self.late() * 1000;
        let us = |s: f64| (s * 1e6) as i64 + shift;
        let words = match &self.track {
            Some((k, w)) if now.on && Some(k) == self.chosen.as_ref() => Some(w),
            _ => None,
        };
        if let (Some(Words::Drawn(_)), Some(p)) = (words, &mut self.painter) {
            // 关掉、换成别的时要重新来过。
            self.shown = vec![usize::MAX];
            let ms = |s: f64| (us(s) + 500).div_euclid(1000);
            let view = View {
                zoom: f64::from(self.size),
                ..now.view
            };
            return p
                .at(ms(now.seconds), now.next.map(ms), &view)
                .map(|signs| Screen {
                    signs,
                    ..Screen::default()
                });
        }
        let none = Track::default();
        let track = match words {
            Some(Words::Plain(t)) => t,
            _ => &none,
        };
        let (t, cues) = (us(now.seconds), &track.cues[..]);
        let end = cues.partition_point(|c| c.start_us <= t);
        let up: Vec<usize> = (0..end).filter(|&i| cues[i].end_us > t).collect();
        // 图形字幕跟着画面挪、放大。
        let moved =
            self.view != now.view && up.iter().any(|&i| matches!(cues[i].body, Body::Bitmap(_)));
        if up == self.shown && !moved {
            return None;
        }
        self.view = now.view;
        let mut screen = screen(up.iter().map(|&i| &cues[i]), &now.view, self.size);
        for c in [&mut screen.bottom, &mut screen.top, &mut screen.free]
            .into_iter()
            .flatten()
        {
            c.font = self.faces.line(&c.text).into();
        }
        self.shown = up;
        Some(screen)
    }

    /// 要画的都画完了。
    #[cfg(feature = "script")]
    pub fn idle(&self) -> bool {
        self.painter.as_ref().is_none_or(Painter::idle)
    }
}

/// 读片子（或 `.mks`）里的一条。`simple` 是带特效的也当普通的字幕看。
fn unpack(
    s: &SubStream,
    simple: bool,
    draw: impl FnOnce(Script) -> Arc<Ass>,
) -> specular_subs::Result<Words> {
    // 正看着的地方还没读到。
    if s.packets.is_empty() {
        return Ok(Words::Plain(Track::default()));
    }
    let styled = ["S_TEXT/ASS", "S_TEXT/SSA", "S_ASS", "S_SSA"].contains(&&*s.info.codec);
    if styled && !simple {
        let lines = s.packets.iter().filter_map(|p| {
            let start = p.start_us / 1000;
            let end = start + p.dur_us? / 1000;
            Some((start, end, String::from_utf8_lossy(&p.data)))
        });
        let lines: Vec<_> = lines.collect();
        let head = String::from_utf8_lossy(&s.private);
        let lines = lines.iter().map(|(a, b, t)| (*a, *b, &**t));
        return Ok(Words::Drawn(draw(Script::packets(&head, lines))));
    }
    // 日本电视的字幕：每个字都有自己的位置，照着画。
    if s.info.codec == specular_subs::ARIB {
        let packets = s.packets.iter().map(|p| (p.start_us, &*p.data));
        let a = specular_subs::arib::script(&s.private, packets, "BIZ UDGothic");
        let lines = a.events.iter();
        let lines = lines.map(|(a, b, t)| (a / 1000, b / 1000, &**t));
        return Ok(Words::Drawn(draw(Script::packets(&a.header, lines))));
    }
    let packets = s.packets.iter().map(|p| (p.start_us, p.dur_us, &*p.data));
    let t = specular_subs::decode_stream(&s.info.codec, &s.private, packets)?;
    Ok(Words::Plain(if styled { bare(t) } else { t }))
}

/// 一张张图的字幕。
fn pictured(t: &Track) -> bool {
    t.cues.iter().any(|c| matches!(c.body, Body::Bitmap(_)))
}

/// 文件里是不是带特效的字幕（不管扩展名是什么），是就读出来。
fn script(p: &Path, hint: Option<&str>) -> Option<Script> {
    let kind = FileKind::of_file(p)?;
    if matches!(kind, FileKind::Idx | FileKind::Sup) {
        return None;
    }
    let bytes = std::fs::read(p).ok()?;
    let (text, _) = specular_subs::charset::decode(&bytes, None, hint);
    let head: String = text.chars().take(4096).collect::<String>().to_lowercase();
    if !matches!(kind, FileKind::Ass | FileKind::Ssa) && !head.contains("[script info]") {
        return None;
    }
    let s = Script::read(&text);
    (!s.events.is_empty()).then_some(s)
}

/// 自动选哪一条：设置里说的那种；中文是简体、没写明的中文、繁体，再到旁边的外语文件和片子标为默认的。
fn pick(sources: &[Source], want: &str, own: &str) -> Option<usize> {
    sources
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            let file = matches!(s.origin, Origin::File(..));
            Some(((s.rank(want, own)?, s.comments, s.sdh, !file, i), i))
        })
        .min()
        .map(|(_, i)| i)
}

fn explain(e: specular_subs::Error) -> String {
    use specular_subs::Error::{Io, Malformed, NoIndex, Unsupported};
    match e {
        Unsupported(what) => tf!("不支持此字幕格式：{what}", what),
        Malformed(_) => t!("无法读取字幕：文件已损坏，或内容与扩展名不符").into(),
        NoIndex => t!("无法读取字幕：.sub 文件旁边缺少同名的 .idx 文件").into(),
        Io(why) => tf!("无法读取字幕：{why}", why),
    }
}

fn screen<'a>(cues: impl Iterator<Item = &'a Cue>, view: &View, size: f32) -> Screen {
    let aspect = (view.picture[2] / view.picture[3].max(1.0)) as f32;
    let mut s = Screen::default();
    for c in cues {
        match &c.body {
            Body::Bitmap(b) => s.signs.extend(sign(b, view)),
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

/// 图形字幕（蓝光、DVD）放在画面的哪里。
fn sign(b: &Bitmap, view: &View) -> Option<Sign> {
    if b.w == 0 || b.h == 0 || b.rgba.len() != b.w as usize * b.h as usize * 4 {
        return None;
    }
    let (cw, ch) = (f64::from(b.canvas.0.max(1)), f64::from(b.canvas.1.max(1)));
    let [x, y, w, h] = view.picture;
    let near = |a: f64, b: f64| (a / b - 1.0).abs() < 0.02;
    let film = f64::from(view.film.size.0) / f64::from(view.film.size.1.max(1));
    let (mut kx, mut ky) = (w / cw, h / ch);
    // 黑边裁掉了的片子，字幕还是照没裁以前的画面放的：一边对上，另一边居中。
    if !near(film, cw / ch) && !near(w / h, cw / ch) {
        let k = if w / h > cw / ch { kx } else { ky };
        (kx, ky) = (k, k);
    }
    let (left, top) = (x + (w - cw * kx) / 2.0, y + (h - ch * ky) / 2.0);
    let (sw, sh) = (f64::from(b.w) * kx, f64::from(b.h) * ky);
    // 落在看不见的地方就挪回来。
    let seen = view.seen.map(f64::from);
    let into = |v: f64, size: f64, from: f64, room: f64| {
        if size >= room {
            v
        } else {
            v.clamp(from, from + room - size)
        }
    };
    let mut image = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&b.rgba, b.w, b.h);
    for p in image.make_mut_slice() {
        let k = |v: u8| ((u16::from(v) * u16::from(p.a) + 127) / 255) as u8;
        (p.r, p.g, p.b) = (k(p.r), k(p.g), k(p.b));
    }
    Some(Sign {
        x: into(left + f64::from(b.x) * kx, sw, seen[0], seen[2]).round() as i32,
        y: into(
            top + f64::from(b.y) * ky,
            sh,
            seen[1],
            seen[3] - view.covered,
        )
        .round() as i32,
        w: sw.round() as u32,
        h: sh.round() as u32,
        image,
    })
}

/// 只留下话和它在哪儿，作者挑的颜色、大小、边距都不要。
fn bare(mut t: Track) -> Track {
    for c in &mut t.cues {
        if let Body::Text(t) = &mut c.body {
            t.margin_v = None;
            for s in t.lines.iter_mut().flatten() {
                (s.colour, s.outline, s.scale) = (None, None, 1.0);
            }
        }
    }
    t
}

fn color(c: Option<[u8; 4]>, or: Color) -> Color {
    // 带样式的文件把“默认颜色”写成白色。
    c.filter(|c| *c != [255; 4])
        .map_or(or, |[r, g, b, a]| Color::from_argb_u8(a.max(64), r, g, b))
}

/// 竖着写的：一列一段，每个字一行，从左往右数。
fn columns(t: &TextCue) -> Vec<SharedString> {
    let upright = |s: &str| {
        let standing = |c| match c {
            'ー' => '\u{FE31}',
            '〜' | '～' => '\u{FE34}',
            c => ariadne_read::standing(c),
        };
        let mut v = String::new();
        for c in s.chars() {
            if !v.is_empty() {
                v.push('\n');
            }
            v.push(standing(c));
        }
        v.into()
    };
    let line = |l: &Vec<Span>| l.iter().map(|s| s.text.as_str()).collect::<String>();
    let mut v: Vec<SharedString> = t.lines.iter().map(|l| upright(&line(l))).collect();
    if t.flow == Flow::Leftwards {
        v.reverse();
    }
    v
}

fn caption(t: &TextCue, aspect: f32, size: f32) -> Caption {
    let set = settings::now();
    let (white, black) = (
        Color::from_argb_encoded(0xff00_0000 | set.sub_ink()),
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
    let lined = |s: &Span| s.underline || s.strike || s.over.is_some();
    let mixed = spans().any(|s| Some(style(s)) != first.map(style) || lined(s));
    let upright = t.flow != Flow::Across;
    let scale = spans().map(|s| s.scale).fold(0.0, f32::max);
    let scale = if scale > 0.0 { scale } else { 1.0 } * size;
    // 混着几种样式的行不会自动换行，放不下就整段用同一种样式。
    let fits = t.lines.iter().all(|l| {
        let w: f32 = l.iter().flat_map(|s| s.text.chars()).map(em).sum();
        w * scale * LINE <= 0.9 * aspect
    });
    let mixed = mixed && fits && !upright;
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
        let tall = l.iter().any(|s| s.over.is_some());
        ModelRc::new(VecModel::from_iter(l.iter().map(|s| Piece {
            text: keep_edges(&s.text).into(),
            over: s.over.as_deref().unwrap_or_default().into(),
            tall,
            color: color(s.colour, white),
            bold: s.bold,
            italic: s.italic,
            underline: s.underline,
            strike: s.strike,
        })))
    });
    let columns = match upright {
        true => columns(t),
        false => Vec::new(),
    };
    let row = (t.align.clamp(1, 9) - 1) / 3;
    let (x, y) = t.pos.unwrap_or((
        [0.05, 0.5, 0.95][usize::from((t.align.clamp(1, 9) - 1) % 3)],
        0.5,
    ));
    Caption {
        text: t.plain_text().into(),
        font: SharedString::default(),
        mixed,
        lines: ModelRc::new(VecModel::from_iter(pieces)),
        columns: ModelRc::new(VecModel::from(columns)),
        color: color(first.and_then(|s| s.colour), white),
        outline: color(spans().find_map(|s| s.outline), black),
        bold: most(|s| s.bold),
        italic: most(|s| s.italic),
        scale,
        col: i32::from((t.align.clamp(1, 9) - 1) % 3),
        row: i32::from(row),
        x,
        y,
        margin: t
            .margin_v
            .unwrap_or(set.sub_margin as f32 / 100.0)
            .clamp(0.0, 0.9),
    }
}

/// 设置页里给人看的一句。
pub fn sample(size: f32) -> Caption {
    let t = TextCue {
        lines: [t!("字幕预览示例"), "This is how subtitles look"]
            .map(|l| vec![Span::plain(l)])
            .into(),
        align: 2,
        pos: None,
        margin_v: None,
        flow: Default::default(),
    };
    caption(&t, 16.0 / 9.0, size)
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
    "srt", "ass", "ssa", "vtt", "sub", "idx", "sup", "ttml", "dfxp", "lrc", "smi", "sami", "sbv",
    "mpl", "scc", "mks",
];

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> View {
        View {
            film: ariadne_read::ass::Film {
                size: (1920, 1080),
                hd: true,
            },
            picture: [0.0, 100.0, 1920.0, 1080.0],
            seen: [0, 100, 1920, 1080],
            covered: 0.0,
            zoom: 1.0,
        }
    }

    #[test]
    fn a_matroska_of_words_beside_the_film() {
        // 一个 EBML 元素；长度一律写成八个字节。
        fn el(id: &[u8], b: &[u8]) -> Vec<u8> {
            [id, &(b.len() as u64 | 1 << 56).to_be_bytes(), b].concat()
        }
        let track = |n: u8, lang: &str, name: &str| {
            let own = [
                el(&[0xD7], &[n]),
                el(&[0x73, 0xC5], &[n]),
                el(&[0x83], &[0x11]),
                el(&[0x86], b"S_TEXT/UTF8"),
                el(&[0x22, 0xB5, 0x9C], lang.as_bytes()),
                el(&[0x53, 0x6E], name.as_bytes()),
            ];
            el(&[0xAE], &own.concat())
        };
        let line = |n: u8, at: u8, text: &str| {
            let block = [&[0x80 | n, 0, at, 0], text.as_bytes()].concat();
            el(&[0xA0], &[el(&[0xA1], &block), el(&[0x9B], &[50])].concat())
        };
        let head = el(&[0x1A, 0x45, 0xDF, 0xA3], &el(&[0x42, 0x82], b"matroska"));
        let body = [
            el(
                &[0x15, 0x49, 0xA9, 0x66],
                &el(&[0x2A, 0xD7, 0xB1], &[0x0F, 0x42, 0x40]),
            ),
            el(
                &[0x16, 0x54, 0xAE, 0x6B],
                &[track(1, "eng", ""), track(2, "chi", "\u{7b80}")].concat(),
            ),
            el(
                &[0x1F, 0x43, 0xB6, 0x75],
                &[
                    el(&[0xE7], &[0]),
                    line(1, 10, "One"),
                    line(2, 10, "\u{4e00}"),
                ]
                .concat(),
            ),
        ];
        let made = [head, el(&[0x18, 0x53, 0x80, 0x67], &body.concat())].concat();
        let dir = std::env::temp_dir().join(format!("ariadne-mks-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let film = dir.join("a.mkv");
        for name in ["a.mks", "a.en.mks", "ab.mks"] {
            std::fs::write(dir.join(name), &made).unwrap();
        }
        let near = mks_beside(&film);
        let names: Vec<_> = near.iter().map(|p| p.file_name().unwrap()).collect();
        assert_eq!(names, ["a.en.mks", "a.mks"]);
        let mut s = Subs::new(&film, None, 0, 1.0);
        s.near(vec![Found::of(&near[1])], None);
        assert_eq!(s.sources.len(), 2);
        assert_eq!(s.sources[0].code.as_deref(), Some("eng"));
        assert_eq!(s.sources[1].chinese, Some(Chinese::Simplified));
        s.choose(1);
        let (_, job) = s.job(None).unwrap();
        let (key, read) = job();
        assert_eq!(key, file_key(&near[1], 1));
        let Ok(Words::Plain(t)) = read else {
            panic!("words");
        };
        assert_eq!(t.cues.len(), 1);
        assert_eq!((t.cues[0].start_us, t.cues[0].end_us), (10_000, 60_000));
        assert_eq!(t.cues[0].text().unwrap().plain_text(), "\u{4e00}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn pictures_on_cropped_films() {
        let bit = Bitmap {
            canvas: (1920, 1080),
            x: 600,
            y: 900,
            w: 2,
            h: 1,
            rgba: vec![200, 100, 0, 128, 0, 0, 0, 0].into(),
        };
        let at = |v: &View| sign(&bit, v).map(|s| (s.x, s.y, s.w, s.h)).unwrap();
        assert_eq!(at(&view()), (600, 1000, 2, 1));
        let px = sign(&bit, &view()).unwrap().image.as_slice()[0];
        assert_eq!(
            (px.r, px.g, px.b, px.a),
            (100, 50, 0, 128),
            "颜色乘过不透明度"
        );
        // 上下裁掉黑边的片子，画面只剩 800 行：不压扁，照原来的地方放，太靠下就挪进来。
        let mut v = view();
        v.film.size = (1920, 800);
        v.picture = [0.0, 0.0, 1920.0, 800.0];
        v.seen = [0, 0, 1920, 800];
        assert_eq!(at(&v), (600, 760, 2, 1));
        let low = Bitmap {
            y: 1000,
            ..bit.clone()
        };
        assert_eq!(sign(&low, &v).unwrap().y, 799);
        // 像素不方的 DVD：跟着画面一起拉宽。
        let dvd = Bitmap {
            canvas: (720, 576),
            x: 360,
            y: 288,
            ..bit.clone()
        };
        let mut v = view();
        v.film.size = (720, 576);
        v.picture = [0.0, 0.0, 1024.0, 576.0];
        v.seen = [0, 0, 1024, 576];
        assert_eq!(sign(&dvd, &v).unwrap().x, 512);
    }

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

    /// 一个文件里有好几种语言，每种一条，各记各的；自动选里面想看的那种。
    #[test]
    fn many_languages_in_one_file() {
        let movie = Path::new("D:/片/电影.mkv");
        let l = |code: Option<&str>, name: Option<&str>| Language {
            code: code.map(str::to_owned),
            name: name.map(str::to_owned),
        };
        let path = PathBuf::from("D:/片/电影.idx");
        let f = Found {
            tracks: Vec::new(),
            inside: vec![l(Some("en"), None), l(Some("zh"), None), l(None, None)],
            path: path.clone(),
        };
        let v = Source::files(movie, &f);
        let labels: Vec<&str> = v.iter().map(|s| &*s.label).collect();
        assert_eq!(labels, ["英语", "中文", "字幕 3"]);
        assert_eq!(v[1].origin, Origin::File(path, 1));
        assert_eq!(v[1].key, "file:D:/片/电影.idx|1");
        assert_eq!(key_file(&v[0].key), Some("D:/片/电影.idx"));
        assert_eq!(key_file(&v[1].key), Some("D:/片/电影.idx"));
        assert_eq!(key_file("track:2"), None);
        assert_eq!(pick(&v, "hans", "hans"), Some(1));
        assert_eq!(pick(&v, "en", "hans"), Some(0));
        // 只有一种的，照文件名说。
        let f = Found {
            tracks: Vec::new(),
            inside: Vec::new(),
            path: "D:/片/电影.en.srt".into(),
        };
        let v = Source::files(movie, &f);
        assert_eq!((v.len(), &*v[0].label), (1, "英语"));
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
            pick(&v, "hans", "hans").map(|i| names[i].to_owned())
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
        // 设置里说先看别的。
        let v: Vec<_> = ["电影.chs.srt", "电影.cht.srt", "电影.eng.srt"]
            .iter()
            .map(|n| file(n))
            .collect();
        let want = |w| pick(&v, w, "hans");
        assert_eq!(
            [want("hant"), want("en"), want("ja"), want("")],
            [Some(1), Some(2), Some(0), Some(0)]
        );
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
    fn columns_run_from_right_to_left() {
        use slint::Model;
        let t = specular_subs::vtt::cue_text("你好，\n世ー", "vertical:rl line:0");
        let c = caption(&t, 1.8, 1.0);
        let v: Vec<_> = c.columns.iter().collect();
        assert_eq!(v, ["世\n\u{FE31}", "你\n好\n\u{FE10}"]);
        assert_eq!((c.col, c.row, c.mixed), (2, 1, false));
        let t = specular_subs::vtt::cue_text("<ruby>漢<rt>かん</rt></ruby>を", "");
        let c = caption(&t, 1.8, 1.0);
        assert!(c.mixed && c.columns.iter().len() == 0);
        let l = c.lines.row_data(0).unwrap();
        let v: Vec<_> = l.iter().map(|p| (p.text, p.over, p.tall)).collect();
        assert_eq!(
            v,
            [
                ("漢".into(), "かん".into(), true),
                ("を".into(), "".into(), true)
            ]
        );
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
            screen(v.iter(), &view(), 1.0)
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
        s.loaded(key, 0, Words::Plain(track), Arc::new(|| {}));
        let seen = |s: &mut Subs, seconds: f64| {
            s.refresh();
            let now = Now {
                seconds,
                next: None,
                on: true,
                view: view(),
            };
            !s.at(&now).unwrap().bottom.is_empty()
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
        // 旁边的文件在后台找到了才列出来；上次选的那个已经不在了，不算数。
        let gone = Some(key("没有这个.srt"));
        let mut s = Subs::new(&dir.join("片.mkv"), gone, 0, 1.0);
        let (files, chosen) = s.search()();
        assert_eq!((files.len(), &chosen), (2, &None));
        s.near(files, chosen);
        let mut s = Subs::new(&dir.join("片.mkv"), None, 0, 1.0);
        assert!(s.sources.is_empty());
        let (files, chosen) = s.search()();
        s.near(files, chosen);
        assert_eq!(s.chosen, Some(key("片.chs.srt")));
        // 自动选的读不了：换下一条合适的，不再列出坏的。
        s.failed(key("片.chs.srt"));
        assert_eq!(s.chosen, Some(key("片.en.srt")));
        assert_eq!(s.sources.len(), 1);
        // 另外加的读不了：退回正在用的那条。
        s.loaded(
            key("片.en.srt"),
            0,
            Words::Plain(Track::default()),
            Arc::new(|| {}),
        );
        s.add(&dir.join("另外.srt"));
        assert_eq!(s.chosen, Some(key("另外.srt")));
        s.failed(key("另外.srt"));
        assert_eq!(s.chosen, Some(key("片.en.srt")));
        // 文件修好了再加，还能用。
        s.add(&dir.join("另外.srt"));
        assert_eq!(s.current().map(|c| c.key.clone()), Some(key("另外.srt")));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 很长的录像边放边找字幕：找到一些先显示一些，后来的补进去，不退回去。
    #[test]
    fn words_found_bit_by_bit() {
        use specular_video::extras::{Packet, SubStream, TrackInfo};
        let extras = |count: i64, more: bool| Extras {
            subtitles: vec![SubStream {
                info: TrackInfo {
                    id: 7,
                    codec: "S_TEXT/UTF8".into(),
                    ..TrackInfo::default()
                },
                packets: (0..count)
                    .map(|k| Packet {
                        start_us: k * 1_000_000,
                        dur_us: Some(500_000),
                        data: format!("第 {k} 句").into_bytes().into(),
                    })
                    .collect(),
                ..SubStream::default()
            }],
            more,
            ..Extras::default()
        };
        // 上次选的那条等会儿才出来，先不换成别的。
        let last = Some("track:9".to_owned());
        let mut s = Subs::new(Path::new("没有这个.ts"), last.clone(), 0, 1.0);
        s.found(extras(0, true));
        assert_eq!(s.chosen, last);
        s.choose(0);
        let read = |s: &Subs| {
            let (count, job) = s.job(None)?;
            let (key, r) = job();
            Some((key, count, r.ok()?))
        };
        let lines = |s: &Subs| match &s.track {
            Some((_, Words::Plain(t))) => t.cues.len(),
            _ => 0,
        };
        let put = |s: &mut Subs, (key, count, w)| s.loaded(key, count, w, Arc::new(|| {}));
        let empty = read(&s).unwrap();
        put(&mut s, empty);
        assert!(read(&s).is_none(), "没有新的，不重读");
        s.found(extras(2, true));
        let early = read(&s).unwrap();
        s.found(extras(5, false));
        let late = read(&s).unwrap();
        put(&mut s, late);
        put(&mut s, early);
        assert_eq!(lines(&s), 5);
        assert!(read(&s).is_none());
    }
}
