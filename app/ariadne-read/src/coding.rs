//! 文字文件的编码：平常自己认，认错了用户可以指定，只管那一个文件。

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, PoisonError, Weak};

use ariadne_lang::Key;
use specular_core::Source;
use specular_decode::Session;
use specular_textdoc::Charset;

/// 一种可以指定的编码。
pub struct Way {
    /// 记在 `state.json` 里的，不能改。
    pub id: &'static str,
    /// 编码本来的名字，不翻译。
    pub name: &'static str,
    /// 哪种文字用它；各国通用的没有。
    pub region: Option<Key>,
    charset: Charset,
}

/// 能指定的编码，按界面上的顺序。
pub fn ways() -> &'static [Way] {
    static WAYS: LazyLock<Vec<Way>> = LazyLock::new(|| {
        use encoding_rs::*;
        let old = Charset::Legacy;
        let all = [
            ("utf-8", "UTF-8", None, Charset::Utf8),
            ("utf-16le", "UTF-16 LE", None, Charset::Utf16Le),
            ("utf-16be", "UTF-16 BE", None, Charset::Utf16Be),
            ("gb18030", "GB18030", Some(key!("简体中文")), old(GB18030)),
            ("big5", "Big5", Some(key!("繁体中文")), old(BIG5)),
            ("shift_jis", "Shift_JIS", Some(key!("日文")), old(SHIFT_JIS)),
            ("euc-jp", "EUC-JP", Some(key!("日文")), old(EUC_JP)),
            (
                "iso-2022-jp",
                "ISO-2022-JP",
                Some(key!("日文")),
                old(ISO_2022_JP),
            ),
            ("euc-kr", "EUC-KR", Some(key!("韩文")), old(EUC_KR)),
            (
                "windows-1252",
                "Windows-1252",
                Some(key!("西欧")),
                old(WINDOWS_1252),
            ),
            (
                "windows-1250",
                "Windows-1250",
                Some(key!("中欧")),
                old(WINDOWS_1250),
            ),
            (
                "windows-1251",
                "Windows-1251",
                Some(key!("西里尔文")),
                old(WINDOWS_1251),
            ),
            ("koi8-r", "KOI8-R", Some(key!("俄文")), old(KOI8_R)),
            ("ibm866", "IBM866", Some(key!("俄文")), old(IBM866)),
            (
                "windows-1253",
                "Windows-1253",
                Some(key!("希腊文")),
                old(WINDOWS_1253),
            ),
            (
                "windows-1254",
                "Windows-1254",
                Some(key!("土耳其文")),
                old(WINDOWS_1254),
            ),
            (
                "windows-1255",
                "Windows-1255",
                Some(key!("希伯来文")),
                old(WINDOWS_1255),
            ),
            (
                "windows-1256",
                "Windows-1256",
                Some(key!("阿拉伯文")),
                old(WINDOWS_1256),
            ),
            (
                "windows-1257",
                "Windows-1257",
                Some(key!("波罗的海文字")),
                old(WINDOWS_1257),
            ),
            (
                "windows-1258",
                "Windows-1258",
                Some(key!("越南文")),
                old(WINDOWS_1258),
            ),
            (
                "windows-874",
                "Windows-874",
                Some(key!("泰文")),
                old(WINDOWS_874),
            ),
            ("cp437", "CP437", Some(key!("DOS 字符")), Charset::Cp437),
        ];
        all.map(|(id, name, region, charset)| Way {
            id,
            name,
            region,
            charset,
        })
        .into()
    });
    &WAYS
}

/// 用户给哪个文件指定了什么。
static PICKED: LazyLock<Mutex<HashMap<PathBuf, &'static Way>>> = LazyLock::new(Mutex::default);

/// 以后打开 `path` 都按这种编码读；`None` 是自己认。不认识的 `id` 当作没有指定。
pub fn read_as(path: &Path, id: Option<&str>) {
    let way = id.and_then(|id| ways().iter().find(|w| w.id == id));
    let mut all = PICKED.lock().unwrap_or_else(PoisonError::into_inner);
    match way {
        Some(w) => all.insert(path.to_owned(), w),
        None => all.remove(path),
    };
}

fn chosen(source: &Source) -> Option<&'static Way> {
    let all = PICKED.lock().unwrap_or_else(PoisonError::into_inner);
    all.get(source.path()).copied()
}

/// 用户给这个文件指定的编码。
pub(crate) fn picked(source: &Source) -> Option<Charset> {
    chosen(source).map(|w| w.charset)
}

/// 指定过编码的、没写明是 UTF-16 的，先换成普通的文字；别的返回 `None`，照原来的读。
pub(crate) fn decoded(source: &Source) -> Option<(Cow<'_, str>, Charset)> {
    let b = source.bytes();
    let unmarked = || specular_subs::charset::utf16_unmarked(b).map(Charset::of);
    let c = picked(source).or_else(|| {
        let marked = encoding_rs::Encoding::for_bom(b).is_some();
        (!marked).then(unmarked).flatten()
    })?;
    Some((c.decode(&b[c.mark(b)..]), c))
}

/// 一份内容按什么读的。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Read {
    /// 编码的名字；不知道的是空的。
    pub name: String,
    /// 用户指定的是哪一种（[`Way::id`]）；`None` 是自己认的。
    pub picked: Option<&'static str>,
}

type Note = (Weak<Source>, Read);

static NOTES: Mutex<Vec<Note>> = Mutex::new(Vec::new());

/// 记下 `file` 是按什么编码读的（不知道就是空的）；画面的内容放在 `shown` 里，多半就是它自己。
pub(crate) fn note(shown: &Arc<Source>, file: &Source, name: &str) {
    let way = chosen(file);
    let same = ways().iter().find(|w| w.name.eq_ignore_ascii_case(name));
    let read = Read {
        name: way.or(same).map_or(name, |w| w.name).to_owned(),
        picked: way.map(|w| w.id),
    };
    let mut notes = NOTES.lock().unwrap_or_else(PoisonError::into_inner);
    let own = Arc::as_ptr(shown);
    notes.retain(|(w, _)| w.strong_count() > 0 && w.as_ptr() != own);
    notes.push((Arc::downgrade(shown), read));
}

/// 这份内容按什么编码读的；用不着编码、文件自己写明了的返回 `None`。
pub fn coding(s: &dyn Session) -> Option<Read> {
    let own = Arc::as_ptr(s.source());
    let notes = NOTES.lock().unwrap_or_else(PoisonError::into_inner);
    let found = notes.iter().find(|(w, _)| w.as_ptr() == own);
    found.map(|(_, r)| r.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORDS: &str = "第一章　离别\r\n　　他说：“我们走吧。”\r\n";

    fn text(name: &str, body: &[u8]) -> (String, Read) {
        let source = Arc::new(Source::from_vec(name, body.to_vec()));
        let s = crate::open(source).unwrap();
        let page = s.page_text(&specular_core::CancelToken::new());
        let words: String = page.unwrap().unwrap().chars.iter().collect();
        let words = words.chars().filter(|c| !c.is_whitespace()).collect();
        (words, coding(&*s).unwrap())
    }

    fn read(name: &str, picked: Option<&'static str>) -> Read {
        Read {
            name: name.into(),
            picked,
        }
    }

    #[test]
    fn a_file_is_read_as_told() {
        let big5 = encoding_rs::BIG5.encode("中文檔案\n").0.into_owned();
        read_as(Path::new("甲.txt"), Some("big5"));
        let (t, r) = text("甲.txt", &big5);
        assert_eq!((t.as_str(), r), ("中文檔案", read("Big5", Some("big5"))));
        // 只管那一个文件，取消了就又自己认。
        assert_eq!(text("乙.txt", &big5).1.picked, None);
        read_as(Path::new("甲.txt"), None);
        assert_eq!(text("甲.txt", &big5).1.picked, None);
        // 换成不对的，也照用户说的来。
        read_as(Path::new("丙.txt"), Some("windows-1252"));
        let (t, r) = text("丙.txt", "名,值\n一,二\n".as_bytes());
        assert!(t.contains('å') && !t.contains('名'), "{t}");
        assert_eq!(r, read("Windows-1252", Some("windows-1252")));
        // 不认识的（以后的版本记下的）当作没有。
        read_as(Path::new("丁.txt"), Some("klingon"));
        assert_eq!(text("丁.txt", b"abc\n").1, read("UTF-8", None));
    }

    #[test]
    fn unmarked_utf16_is_known() {
        let le: Vec<u8> = WORDS.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let be: Vec<u8> = WORDS.encode_utf16().flat_map(u16::to_be_bytes).collect();
        let words = "第一章离别他说：“我们走吧。”";
        for (body, name) in [(&le, "UTF-16 LE"), (&be, "UTF-16 BE")] {
            assert_eq!(text("戊.txt", body), (words.into(), read(name, None)));
        }
        let gbk = encoding_rs::GBK.encode(WORDS).0.into_owned();
        assert_eq!(text("戊.txt", &gbk), (words.into(), read("GBK", None)));
    }

    #[test]
    fn every_way_has_its_own_name() {
        for w in ways() {
            assert_eq!(ways().iter().filter(|o| o.id == w.id).count(), 1);
            if let Charset::Legacy(e) = w.charset {
                assert_eq!(encoding_rs::Encoding::for_label(w.id.as_bytes()), Some(e));
                assert!(w.name.eq_ignore_ascii_case(e.name()), "{}", w.name);
            }
        }
    }
}
