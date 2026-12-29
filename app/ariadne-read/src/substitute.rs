//! 没有嵌在文件里的字体，用电脑上装的代替：先找同名的，再按文字和样子挑相近的。
//! PDF 直接用这里找到的；PostScript 把对照表写给 Ghostscript。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use encoding_rs::{BIG5, EUC_KR, Encoding, GBK, SHIFT_JIS};
use rayon::prelude::*;
use skrifa::MetadataProvider;
use skrifa::string::StringId;
use specular_core::Source;
use specular_pdf::{CidFamily, FallbackFontQuery, FontData};

/// Windows 字体文件夹里的文件，和字体是里面的第几个。
pub type Face = (&'static str, u32);

/// 一种文字：Adobe 给每种文字的字编了号，文件里写的是编号。
pub struct Script {
    pub family: CidFamily,
    /// 编号的名字，用到第几版。
    pub order: (&'static str, u32),
    /// 这种文字用的编码；PostScript 的字体名后面接着它们。
    pub codes: &'static [&'static str],
    /// 用老编码写的字体名怎么解。
    text: &'static Encoding,
    /// 有这个字才算支持这种文字。
    sign: char,
    song: &'static [Face],
    hei: &'static [Face],
    /// Windows 没有粗的宋体，照排版的习惯用黑体。
    bold_song: &'static [Face],
    bold_hei: &'static [Face],
}

/// 楷体、仿宋：简体中文 Windows 自带，别处没有就用宋体。
const KAI: Face = ("simkai.ttf", 0);
const FANG: Face = ("simfang.ttf", 0);

pub const SCRIPTS: [Script; 4] = [
    Script {
        family: CidFamily::AdobeGB1,
        order: ("GB1", 5),
        codes: &[
            "GB-EUC", "GBpc-EUC", "GBK-EUC", "GBKp-EUC", "GBK2K", "UniGB-",
        ],
        text: GBK,
        sign: '的',
        song: &[("simsun.ttc", 0), ("msyh.ttc", 0)],
        hei: &[("simhei.ttf", 0), ("msyh.ttc", 0)],
        bold_song: &[("simhei.ttf", 0)],
        bold_hei: &[("msyhbd.ttc", 0)],
    },
    Script {
        family: CidFamily::AdobeCNS1,
        order: ("CNS1", 6),
        codes: &[
            "B5pc",
            "HKscs-B5",
            "ETen-B5",
            "ETenms-B5",
            "CNS-EUC",
            "UniCNS-",
        ],
        text: BIG5,
        sign: '這',
        song: &[("mingliu.ttc", 0), ("msjh.ttc", 0), ("simsun.ttc", 0)],
        hei: &[("msjh.ttc", 0), ("msyh.ttc", 0)],
        bold_song: &[("msjhbd.ttc", 0)],
        bold_hei: &[("msjhbd.ttc", 0), ("msyhbd.ttc", 0)],
    },
    Script {
        family: CidFamily::AdobeJapan1,
        order: ("Japan1", 6),
        codes: &[
            "83pv-RKSJ",
            "90ms-RKSJ",
            "90msp-RKSJ",
            "90pv-RKSJ",
            "Add-RKSJ",
            "Ext-RKSJ",
            "RKSJ",
            "EUC",
            "UniJIS",
        ],
        text: SHIFT_JIS,
        sign: 'の',
        song: &[("msmincho.ttc", 0), ("yumin.ttf", 0), ("msgothic.ttc", 0)],
        hei: &[("msgothic.ttc", 0), ("YuGothM.ttc", 0)],
        bold_song: &[("yumindb.ttf", 0)],
        bold_hei: &[("YuGothB.ttc", 0), ("meiryob.ttc", 0)],
    },
    Script {
        family: CidFamily::AdobeKorea1,
        order: ("Korea1", 2),
        codes: &["KSC-EUC", "KSCms-UHC", "KSCpc-EUC", "UniKS-"],
        text: EUC_KR,
        sign: '가',
        song: &[("batang.ttc", 0), ("malgun.ttf", 0)],
        hei: &[("malgun.ttf", 0)],
        bold_song: &[("malgunbd.ttf", 0)],
        bold_hei: &[("malgunbd.ttf", 0)],
    },
];

/// 字体名里说是黑体、楷体、仿宋、粗体的字。
const HEI: &[&str] = &[
    "hei", "goth", "sans", "kakugo", "kozgo", "yuan", "黑", "雅", "圆", "圓", "ゴシ", "角", "고딕",
    "돋움", "굴림",
];
const KAIS: &[&str] = &["kai", "xingk", "fzkt", "楷"];
const FANGS: &[&str] = &["fang", "fzfs", "仿"];
const BOLD: &[&str] = &["bold", "black", "heavy", "-w7", "-w8", "-w9", "粗"];

/// 按名字猜样子，列出能代替的，最像的在前。
pub fn faces(script: &Script, name: &str, bold: bool) -> Vec<Face> {
    let low = name.to_lowercase();
    let has = |list: &[&str]| list.iter().any(|w| low.contains(w));
    let chinese = script.family == CidFamily::AdobeGB1;
    let bold = bold || has(BOLD);
    let heavy = |f: &'static [Face]| if bold { f } else { &[] };
    if has(HEI) && !low.contains("heiseimin") {
        [heavy(script.bold_hei), script.hei].concat()
    } else if chinese && has(KAIS) {
        [&[KAI], script.song].concat()
    } else if chinese && has(FANGS) {
        [&[FANG], script.song].concat()
    } else {
        [heavy(script.bold_song), script.song].concat()
    }
}

/// 系统的字体文件夹。
pub fn folder() -> PathBuf {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    PathBuf::from(root).join("Fonts")
}

/// 只看字母、数字和汉字：`Arial,Bold`、`Arial-Bold` 和 `Arial Bold` 是同一个。
fn plain(name: &str) -> String {
    let keep = name.chars().filter(|c| c.is_alphanumeric());
    keep.flat_map(char::to_lowercase).collect()
}

/// 装了的字体，按名字找。第一次用到时翻一遍字体文件夹，只读名字，很快。
static INSTALLED: LazyLock<HashMap<String, (PathBuf, u32)>> = LazyLock::new(|| {
    let own =
        std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join(r"Microsoft\Windows\Fonts"));
    let files: Vec<PathBuf> = [Some(folder()), own]
        .into_iter()
        .flatten()
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flat_map(|d| d.flatten().map(|e| e.path()))
        .collect();
    let named: Vec<_> = files.into_par_iter().map(|f| (names(&f), f)).collect();
    let mut all = HashMap::new();
    for (names, file) in named {
        for (n, i) in names {
            all.entry(n).or_insert_with(|| (file.clone(), i));
        }
    }
    all
});

/// 文件里的字体都叫什么，各是第几个。
fn names(file: &Path) -> Vec<(String, u32)> {
    let count = match crate::extension(file).as_str() {
        "ttf" | "otf" => 1,
        "ttc" | "otc" => u32::MAX,
        _ => return Vec::new(),
    };
    let Ok(source) = Source::open(file) else {
        return Vec::new();
    };
    let mut all = Vec::new();
    for i in 0..count {
        let Ok(font) = skrifa::FontRef::from_index(source.bytes(), i) else {
            break;
        };
        let named = |id| font.localized_strings(id).map(|s| s.to_string());
        let mut add = |id| all.extend(named(id).map(|n| (plain(&n), i)));
        add(StringId::POSTSCRIPT_NAME);
        add(StringId::FULL_NAME);
        // 粗体、斜体的家族名和常规的一样，不算它们的。
        if named(StringId::SUBFAMILY_NAME).any(|s| s == "Regular") {
            add(StringId::FAMILY_NAME);
        }
    }
    all
}

struct Mapped(Source);

impl AsRef<[u8]> for Mapped {
    fn as_ref(&self) -> &[u8] {
        self.0.bytes()
    }
}

/// 打开字体文件；开过的一直留着，每画一页都要用。
fn load(file: PathBuf) -> Option<FontData> {
    static OPEN: Mutex<Option<HashMap<PathBuf, FontData>>> = Mutex::new(None);
    let mut open = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
    let open = open.get_or_insert_default();
    if let Some(font) = open.get(&file) {
        return Some(Arc::clone(font));
    }
    let font: FontData = Arc::new(Mapped(Source::open(&file).ok()?));
    open.insert(file, Arc::clone(&font));
    Some(font)
}

/// 给 PDF 里没有嵌的字体找一个代替的；找不到就由 PDF 引擎用自带的西文字体。
pub fn find(q: &FallbackFontQuery) -> Option<(FontData, u32)> {
    let family = q.character_collection.as_ref().map(|c| &c.family);
    let script = SCRIPTS.iter().find(|s| Some(&s.family) == family);
    let decoded = |n: &String| {
        let bytes: Option<Vec<u8>> = n.chars().map(|c| u8::try_from(c).ok()).collect();
        match bytes.filter(|b| !b.is_ascii()) {
            Some(b) => script.map_or(GBK, |s| s.text).decode(&b).0.into_owned(),
            None => n.clone(),
        }
    };
    let bold = q.is_bold || q.font_weight >= 600;
    let mut names: Vec<String> = [&q.post_script_name, &q.font_name]
        .into_iter()
        .flatten()
        .map(decoded)
        .collect();
    let look = names.join(" ");
    if let Some(f) = q.font_family.as_ref().map(decoded) {
        let more = |on, s| if on { s } else { "" };
        names.push(f + more(bold, "Bold") + more(q.is_italic, "Italic"));
    }
    let same = names.iter().find_map(|n| {
        let (file, i) = INSTALLED.get(&plain(n))?;
        let font = load(file.clone())?;
        let covers = script.is_none_or(|s| {
            skrifa::FontRef::from_index((*font).as_ref(), *i)
                .is_ok_and(|f| f.charmap().map(s.sign).is_some())
        });
        covers.then_some((font, *i))
    });
    same.or_else(|| {
        let list = match (script, family?) {
            (Some(s), _) => faces(s, &look, bold),
            // 编号没说是哪种文字：用字最全的。
            (None, CidFamily::AdobeIdentity) if bold => vec![("msyhbd.ttc", 0)],
            (None, CidFamily::AdobeIdentity) => vec![("msyh.ttc", 0)],
            _ => Vec::new(),
        };
        let dir = folder();
        list.into_iter()
            .find_map(|(file, i)| Some((load(dir.join(file))?, i)))
    })
}

/// 装在这台电脑上的字体，按名字找；没有的按样子找一个能写中文的。第三项是字体本身够不够粗。
pub fn named(name: &str, family: &str, bold: bool) -> Vec<(FontData, u32, bool)> {
    let chinese = &SCRIPTS[0];
    let mut out = Vec::new();
    let mut add =
        |file: PathBuf, i: u32, heavy: bool| out.extend(load(file).map(|f| (f, i, heavy)));
    let heavy = |n: &str| BOLD.iter().any(|w| n.to_lowercase().contains(w));
    let names = [name, family].into_iter().filter(|n| !n.is_empty());
    let bolder = |n: &str| (bold && !heavy(n)).then(|| format!("{n}Bold"));
    let own = (names.clone().filter_map(bolder)).chain(names.map(str::to_owned));
    if let Some((n, (file, i))) = own
        .map(|n| (heavy(&n), INSTALLED.get(&plain(&n))))
        .find_map(|(h, f)| Some((h, f?)))
    {
        add(file.clone(), *i, n);
    }
    let look = format!("{name} {family}");
    let list = faces(chinese, &look, bold);
    let thick = bold
        && [chinese.bold_song, chinese.bold_hei]
            .iter()
            .any(|l| l.first() == list.first());
    for (n, (file, i)) in list.into_iter().enumerate() {
        add(folder().join(file), i, thick && n == 0);
    }
    // 上面的都没有的字：各国文字、符号、很少用的汉字。
    for (file, i) in [
        ("msyh.ttc", 0),
        ("segoeui.ttf", 0),
        ("seguisym.ttf", 0),
        ("simsunb.ttf", 0),
    ] {
        add(folder().join(file), i, false);
    }
    out
}

#[cfg(test)]
mod tests {
    use specular_core::CancelToken;
    use specular_decode::DecodeRequest;

    use super::*;

    #[test]
    fn guesses_the_look() {
        let first = |k: usize, name| faces(&SCRIPTS[k], name, false)[0].0;
        assert_eq!(first(0, "STFangsong-Light"), "simfang.ttf");
        assert_eq!(first(0, "SimHei"), "simhei.ttf");
        assert_eq!(first(0, "SimSun"), "simsun.ttc");
        assert_eq!(first(0, "SimSun,Bold"), "simhei.ttf");
        assert_eq!(first(0, "楷体_GB2312"), "simkai.ttf");
        assert_eq!(first(2, "HeiseiMin-W3"), "msmincho.ttc");
        assert_eq!(first(2, "HeiseiKakuGo-W5"), "msgothic.ttc");
        assert_eq!(first(2, "KozGoPro-Bold"), "YuGothB.ttc");
    }

    #[test]
    fn finds_fonts_by_any_spelling() {
        let find = |name: &str| {
            INSTALLED
                .get(&plain(name))
                .map(|f| f.0.file_name().unwrap())
        };
        for name in ["ArialMT", "Arial", "arial"] {
            assert_eq!(find(name).unwrap(), "arial.ttf", "{name}");
        }
        for name in ["Arial,Bold", "Arial-BoldMT", "Arial Bold"] {
            assert_eq!(find(name).unwrap(), "arialbd.ttf", "{name}");
        }
        assert_eq!(find("没有这种字体"), None);
    }

    /// 只有一行字的 PDF，字体没有嵌进去。
    fn line(encoding: &str, text: &str) -> Vec<u8> {
        let font = "<</Type/Font/Subtype/CIDFontType0/BaseFont/HeiseiMin-W3/CIDSystemInfo\
            <</Registry(Adobe)/Ordering(Japan1)/Supplement 2>>>>";
        // 先给一整段，再单独换掉几个字：日文的竖排编码都这么写。
        let cmap = "/WMode 1 def 1 begincodespacerange <8140> <9ffc> endcodespacerange \
            1 begincidrange <829f> <82f1> 842 endcidrange 1 begincidchar <815b> 660 endcidchar \
            3 begincidchar <829f> 7918 <82a7> 7922 <815b> 7891 endcidchar";
        let draw = format!("BT /F 80 Tf 50 90 Td <{text}> Tj ET");
        format!(
            "%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n\
             2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n\
             3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 150 180]/Contents 4 0 R\
             /Resources<</Font<</F 5 0 R>>>>>>endobj\n\
             4 0 obj<</Length {}>>stream\n{draw}\nendstream endobj\n\
             5 0 obj<</Type/Font/Subtype/Type0/BaseFont/HeiseiMin-W3-V/Encoding {encoding}\
             /DescendantFonts[{font}]>>endobj\n\
             6 0 obj<</Type/CMap/CMapName/My-V/WMode 1/Length {}>>stream\n{cmap}\nendstream \
             endobj\ntrailer<</Root 1 0 R>>",
            draw.len(),
            cmap.len()
        )
        .into_bytes()
    }

    /// 画出来，返回像素，和墨迹有多宽多高。
    fn ink(pdf: Vec<u8>) -> (Vec<u8>, u32, u32) {
        crate::install();
        let s = crate::open(Arc::new(Source::from_vec("a.pdf", pdf))).unwrap();
        let r = s
            .decode(&DecodeRequest::full(1), &CancelToken::default())
            .unwrap();
        let p = crate::pixels::shown(&*s, r).unwrap();
        let dark = p
            .data
            .chunks_exact(4)
            .zip(0u32..)
            .filter(|(c, _)| c[0] < 128);
        let at: Vec<_> = dark.map(|(_, i)| (i % p.w, i / p.w)).collect();
        let size = |v: &dyn Fn(&(u32, u32)) -> u32| {
            let (low, high) = (at.iter().map(v).min(), at.iter().map(v).max());
            high.unwrap_or(0) - low.unwrap_or(0)
        };
        let (w, h) = (size(&|a| a.0), size(&|a| a.1));
        (p.data, w, h)
    }

    #[test]
    fn upright_japanese_without_fonts() {
        // き：夹在单独换掉的字中间，曾经查不到。
        let (a, w, h) = ink(line("/UniJIS-UTF16-V", "304d"));
        assert!(w > 100 && h > 100, "{w} × {h}");
        for (encoding, code) in [
            ("/90ms-RKSJ-V", "82ab"),
            ("/78-RKSJ-V", "82ab"),
            ("6 0 R", "82ab"),
            ("/V", "242d"),
        ] {
            assert!(ink(line(encoding, code)).0 == a, "{encoding}");
        }
        // 长音符号竖着写，横排的编码里还是横的。
        for (encoding, code) in [("/90ms-RKSJ-V", "815b"), ("/EUC-V", "a1bc")] {
            let (_, w, h) = ink(line(encoding, code));
            assert!(h > 4 * w, "{encoding}：{w} × {h}");
        }
        let (_, w, h) = ink(line("/90ms-RKSJ-H", "815b"));
        assert!(w > 4 * h, "{w} × {h}");
    }
}
