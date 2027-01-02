//! 核对译文：代码里的文字都要接上翻译，每种语言都要译全，占位符和单复数都要对得上。
//!
//! 改动了代码里的原文之后，用 `ARIADNE_UPDATE_LOCALES=1` 运行一次，
//! 会把新的原文加进各个译文文件（译文留空），并去掉不再使用的。

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use ariadne_lang::{ALL, Lang, entries, source};

const FOLDERS: [&str; 7] = [
    "ariadne-lang/src",
    "ariadne-read/src",
    "ariadne-codecs/src",
    "ariadne/src",
    "ariadne/ui",
    "ariadne-setup/src",
    "ariadne-setup/ui",
];

/// 整个文件里的汉字都不是给用户看的：自动检查用的，和认文件内容、排版时要比对的。
const DATA: [&str; 19] = [
    "ariadne/src/script.rs",
    "ariadne/src/shine.rs",
    "ariadne-lang/src/lib.rs",
    "ariadne-read/src/names.rs",
    "ariadne-read/src/plain.rs",
    "ariadne-read/src/substitute.rs",
    "ariadne-read/src/office/format.rs",
    "ariadne-read/src/office/grid.rs",
    "ariadne-read/src/office/numbers.rs",
    "ariadne-read/src/office/places.rs",
    "ariadne-read/src/office/draw.rs",
    "ariadne-read/src/office/odf/slides.rs",
    "ariadne-read/src/office/old/ppt.rs",
    "ariadne-read/src/office/old/rtf.rs",
    // 标文通的元素名都是中文。
    "ariadne-read/src/office/uof/mod.rs",
    "ariadne-read/src/office/uof/cells.rs",
    "ariadne-read/src/office/uof/flat.rs",
    "ariadne-read/src/office/uof/flat/art.rs",
    "ariadne-read/src/office/uof/flat/pages.rs",
];

/// 单独几处不翻译的：在哪个文件，开头是什么。
const KEPT: &[(&str, &[&str])] = &[
    // 自动检查时代替系统文件夹的几个文件夹。
    (
        "ariadne-setup/src/work.rs",
        &["开始菜单", "桌面", "程序", "数据"],
    ),
    // 数据来源的名字。
    ("ariadne-read/src/facts.rs", &["GeoNames"]),
    // 字体的示例文字。
    ("ariadne-read/src/fonts.rs", &["永", "天地玄黄", "Ag 永"]),
    // 量笔画的上边用的字。
    ("ariadne-read/src/lyric.rs", &["国"]),
    // 在网页里执行的代码。
    (
        "ariadne-read/src/web.rs",
        &["(() =>", "window.dispatchEvent"],
    ),
    // 内置标题样式的各种名字，和双行合一外面的括号。
    (
        "ariadne-read/src/office/docx.rs",
        &["标题", "標題", "見出し", "（", "）"],
    ),
    // 不放在行首、行尾的标点。
    ("ariadne-read/src/office/bend.rs", &["，。、", "（《「"]),
    // SYLK 的特殊字符表。
    ("ariadne-read/src/office/exchange.rs", &["¡¢£"]),
    // 猜编码用的常用字。
    ("ariadne/src/text.rs", &["凉涼的一是"]),
    // 存下来的按键名，显示时才翻译。
    ("ariadne/src/keys.rs", &["空格", "Shift+空格"]),
    // 长得一样的部首和字，查找时要对上。
    ("ariadne-read/src/words.rs", &["⺟母"]),
    // 要比对的文件夹名和文件名。
    ("ariadne/src/signs.rs", &["字体"]),
    (
        "ariadne/src/sleeve.rs",
        &["封面", "正面", "表紙", "专辑", "專輯"],
    ),
    ("ariadne/src/subs.rs", &["简", "繁"]),
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// 代码里的一个字符串。
struct Text {
    /// 接上了翻译的，是用来取译文的键；没有接上的，是字符串本身。
    key: String,
    marked: bool,
    line: usize,
}

struct Source {
    file: String,
    texts: Vec<Text>,
}

fn files(folder: &Path, out: &mut Vec<PathBuf>) {
    let mut found: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    found.sort();
    for path in found {
        if path.is_dir() {
            files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs" || e == "slint")
            && !path.ends_with("tests.rs")
        {
            out.push(path);
        }
    }
}

fn sources() -> Vec<Source> {
    let mut found = Vec::new();
    for folder in FOLDERS {
        files(&root().join(folder), &mut found);
    }
    let read = |path: PathBuf| {
        let code = std::fs::read_to_string(&path).unwrap().replace('\r', "");
        let file = path.strip_prefix(root()).unwrap().to_string_lossy();
        Source {
            file: file.replace('\\', "/"),
            texts: texts(&shipped(&code)),
        }
    };
    found.into_iter().map(read).collect()
}

/// 不算测试和自动检查用的部分；测试都写在文件最后。
fn shipped(code: &str) -> String {
    let end = [
        "#[cfg(test)]\nmod",
        "#[cfg(test)]\npub mod",
        "#[cfg(test)]\npub(super) mod",
        "#[cfg(test)]\npub(crate) mod",
        "#[cfg(all(test, windows))]\nmod",
    ]
    .iter()
    .filter_map(|m| code.find(m))
    .min();
    let mut rest = &code[..end.unwrap_or(code.len())];
    let mut out = String::with_capacity(rest.len());
    // 只在自动检查时才有的一段，到缩进一样的右括号为止；空行留着，行号才对得上。
    const SCRIPT: &str = "#[cfg(feature = \"script\")]\n";
    while let Some(at) = rest.find(SCRIPT) {
        let indent = &rest[rest[..at].rfind('\n').map_or(0, |n| n + 1)..at];
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let first = SCRIPT.len() + rest[SCRIPT.len()..].find('\n').unwrap();
        let end = match rest[..first].ends_with('{') {
            true => {
                let close = format!("\n{indent}}}\n");
                rest.find(&close).unwrap() + close.len() - 1
            }
            false => first,
        };
        out.extend(rest[..end].matches('\n'));
        rest = &rest[end..];
    }
    out + rest
}

/// 写法，和它前面几个字符串是一起用的。
const MARKS: [(&str, usize); 6] = [
    ("tf!(", 1),
    ("key!(", 2),
    ("t!(", 2),
    ("T.t(", 1),
    ("T.f(", 1),
    ("T.c(", 2),
];

/// 字符串前面是这些的，用户看不到。
const HIDDEN: [&str; 7] = [
    // 写进日志的。
    "specular_log::DECODE,",
    "reason =",
    ".expect(",
    "println!(",
    "panic!(",
    "keys:",
    "keys: [",
];

fn texts(code: &str) -> Vec<Text> {
    let mut out = Vec::new();
    let mut at = 0;
    let line = |at: usize| code[..at].matches('\n').count() + 1;
    while at < code.len() {
        let rest = &code[at..];
        let word = |c: char| c.is_alphanumeric() || c == '_';
        let fresh = !code[..at].ends_with(word);
        if rest.starts_with("//") {
            at += rest.find('\n').unwrap_or(rest.len());
        } else if rest.starts_with("'\"'")
            || rest.starts_with("'\\''")
            || rest.starts_with("'\\\"'")
        {
            at += if rest.starts_with("'\"'") { 3 } else { 4 };
        } else if fresh && (rest.starts_with("r\"") || rest.starts_with("r#")) {
            let hashes = rest[1..].chars().take_while(|&c| c == '#').count();
            if !rest[1 + hashes..].starts_with('"') {
                at += 1 + hashes;
                continue;
            }
            let body = &rest[2 + hashes..];
            let close = format!("\"{}", "#".repeat(hashes));
            let end = body.find(&close).expect("字符串没有结束");
            out.push(Text {
                key: body[..end].to_owned(),
                marked: false,
                line: line(at),
            });
            at += 2 + hashes + end + close.len();
        } else if rest.starts_with('"') {
            let (text, length) = literal(rest);
            let before = code[..at].trim_end_matches(['\n', ' ']);
            if !HIDDEN.iter().any(|h| before.ends_with(h)) {
                out.push(Text {
                    key: text,
                    marked: false,
                    line: line(at),
                });
            }
            at += length;
        } else if let Some((name, most)) = MARKS
            .iter()
            .find(|(name, _)| fresh && rest.starts_with(name))
        {
            let from = at;
            at += name.len();
            let mut parts = Vec::new();
            for _ in 0..*most {
                let skip = code[at..].find(|c: char| !c.is_whitespace() && c != ',');
                let next = at + skip.unwrap();
                if !code[next..].starts_with('"') {
                    break;
                }
                let (text, length) = literal(&code[next..]);
                parts.push(text);
                at = next + length;
            }
            if !parts.is_empty() {
                out.push(Text {
                    key: parts.join("\u{4}"),
                    marked: true,
                    line: line(from),
                });
            }
        } else {
            at += rest.chars().next().unwrap().len_utf8();
        }
    }
    out
}

/// 读出开头的字符串字面量，以及它在代码里占多长。
fn literal(code: &str) -> (String, usize) {
    let mut text = String::new();
    let mut chars = code.char_indices().skip(1).peekable();
    while let Some((at, c)) = chars.next() {
        match c {
            '"' => return (text, at + 1),
            '\\' => match chars.next().unwrap().1 {
                'n' => text.push('\n'),
                // 行尾的反斜杠：接到下一行，去掉缩进。
                '\n' => while chars.next_if(|(_, c)| c.is_whitespace()).is_some() {},
                other => text.push(other),
            },
            c => text.push(c),
        }
    }
    panic!("字符串没有结束：{code:.40}");
}

/// 一句原文，以及它第一次出现在哪个文件。
struct Entry {
    key: String,
    file: String,
}

/// 要翻译的原文，按出现的先后。
fn wanted() -> Vec<Entry> {
    let mut known = HashSet::new();
    let mut out: Vec<Entry> = Vec::new();
    for s in sources() {
        let file = &s.file;
        let own = s.texts.into_iter().filter(|t| t.marked).filter(|t| {
            // 宏的说明里写的例子。
            file != "ariadne-lang/src/lib.rs" || !t.key.is_ascii()
        });
        for t in own {
            if known.insert(t.key.clone()) {
                out.push(Entry {
                    key: t.key,
                    file: file.clone(),
                });
            }
        }
    }
    assert!(out.len() > 1000, "只找到 {} 句", out.len());
    out
}

fn is_han(c: char) -> bool {
    ('\u{4E00}'..='\u{9FFF}').contains(&c)
}

#[test]
fn every_text_can_be_translated() {
    let mut wrong = Vec::new();
    // 汉字，和只有中文才用的标点。
    let chinese = |c: char| is_han(c) || "，。；：？！（）、《》“”　".contains(c);
    for s in sources().iter().filter(|s| !DATA.contains(&&*s.file)) {
        let kept = KEPT.iter().filter(|k| k.0 == s.file).flat_map(|k| k.1);
        let kept: Vec<&&str> = kept.collect();
        for t in s.texts.iter().filter(|t| !t.marked) {
            if t.key.contains(chinese) && !kept.iter().any(|k| t.key.starts_with(**k)) {
                wrong.push(format!("{}:{}：{}", s.file, t.line, t.key));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} 处没有接上翻译\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// 原文或译文里的占位符：名字，和它有几种说法（0 表示直接填数值）。
fn blanks(text: &str) -> Vec<(&str, usize)> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find('{') {
        rest = &rest[at + 1..];
        let end = rest
            .find('}')
            .unwrap_or_else(|| panic!("缺少右括号：{text}"));
        let mut parts = rest[..end].split('|');
        out.push((parts.next().unwrap(), parts.count()));
        rest = &rest[end + 1..];
    }
    out
}

fn path(lang: &Lang) -> PathBuf {
    root().join(format!("ariadne-lang/locales/{}.po", lang.tag))
}

fn quoted(text: &str) -> String {
    let text = text.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{}\"", text.replace('\n', "\\n"))
}

fn update(lang: &Lang, wanted: &[Entry]) {
    let old = std::fs::read_to_string(path(lang)).unwrap_or_default();
    let old: HashMap<String, String> = entries(&old).into_iter().collect();
    let mut out = format!(
        "msgid \"\"\nmsgstr \"\"\n\"Project-Id-Version: Ariadne\\n\"\n\"Language: {}\\n\"\n\
         \"Content-Type: text/plain; charset=UTF-8\\n\"\n\
         \"Content-Transfer-Encoding: 8bit\\n\"\n",
        lang.tag
    );
    for entry in wanted {
        let (place, text) = match entry.key.split_once('\u{4}') {
            Some((place, text)) => (format!("msgctxt {}\n", quoted(place)), text),
            None => (String::new(), entry.key.as_str()),
        };
        let translated = old.get(&entry.key).map_or("", String::as_str);
        let (text, translated) = (quoted(text), quoted(translated));
        let file = &entry.file;
        write!(
            out,
            "\n#: {file}\n{place}msgid {text}\nmsgstr {translated}\n"
        )
        .unwrap();
    }
    std::fs::write(path(lang), out).unwrap();
}

#[test]
fn every_language_is_complete() {
    let wanted = wanted();
    let translations = ALL.iter().skip(1);
    if std::env::var_os("ARIADNE_UPDATE_LOCALES").is_some() {
        translations.for_each(|lang| update(lang, &wanted));
        return;
    }
    let mut wrong = Vec::new();
    for lang in translations {
        let po = std::fs::read_to_string(path(lang)).unwrap();
        let mut known: HashMap<_, _> = entries(&po).into_iter().collect();
        known.remove("");
        for Entry { key, .. } in &wanted {
            let text = known.remove(key).unwrap_or_default();
            let mut say = |what: &str| wrong.push(format!("{}：{what}：{key} → {text}", lang.tag));
            if text.is_empty() {
                say("没有译文");
                continue;
            }
            let source = source(key);
            let names = |text| -> HashSet<&str> { blanks(text).iter().map(|b| b.0).collect() };
            if names(source) != names(&text) {
                say("占位符不一致");
            }
            let forms = lang.plural.forms;
            if blanks(&text).iter().any(|&(_, n)| n != 0 && n != forms) {
                say(&format!("单复数应该有 {forms} 种说法"));
            }
            if text.matches('\n').count() != source.matches('\n').count() {
                say("行数不一致");
            }
            let spaced = |s: &str| (s.starts_with(' '), s.ends_with(' '));
            if source.chars().count() > 2 && spaced(&text) != (false, false) {
                say("首尾有多余的空格");
            }
            if !matches!(lang.tag, "zh-TW" | "ja") && text.contains(is_han) {
                say("还留着汉字");
            }
        }
        for key in known.keys() {
            wrong.push(format!("{}：代码里没有这一句：{key}", lang.tag));
        }
    }
    assert!(wrong.is_empty(), "{} 处\n{}", wrong.len(), wrong.join("\n"));
}
