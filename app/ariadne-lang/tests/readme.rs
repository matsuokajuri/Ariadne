//! 核对各种语言的 README：每种语言都要有，结构、按键、命令和链接都要和中文版一致。

use std::path::{Path, PathBuf};

use ariadne_lang::{ALL, Lang};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// 从仓库根目录算起的位置。
fn place(lang: &Lang) -> String {
    match lang.tag {
        "zh-CN" => "README.md".into(),
        "en" => "README.en.md".into(),
        tag => format!("translations/README.{tag}.md"),
    }
}

fn read(place: &str) -> String {
    let text = std::fs::read_to_string(root().join(place));
    text.unwrap_or_else(|e| panic!("{place}：{e}"))
        .replace('\r', "")
}

/// 夹在 `open` 和 `close` 之间的每一段。
fn between<'a>(line: &'a str, open: &str, close: &str) -> Vec<&'a str> {
    let after = line.split(open).skip(1);
    after.filter_map(|s| Some(s.split_once(close)?.0)).collect()
}

/// 链接和图片指向哪里，原样。
fn targets(line: &str) -> Vec<&str> {
    let mut found = between(line, "](", ")");
    for name in ["src=\"", "srcset=\"", "href=\""] {
        found.extend(between(line, name, "\""));
    }
    found
}

/// 同一处在各种语言里写法不同的部分去掉，剩下的应当相同。
fn plain(target: &str, tag: &str) -> String {
    if target.starts_with('#') {
        return "#".into();
    }
    target
        .trim_start_matches("../")
        .replace("ariadne/en/", "ariadne/")
        .replace(&format!("ariadne/settings/{tag}-"), "ariadne/settings-")
        .replace("/zh-hans/", "/")
}

/// 一行是什么：标题、列表、表格，以及其中的链接、代码和按键。
fn shape(line: &str, tag: &str) -> String {
    let kind = if line.starts_with('#') {
        line.split(' ').next().unwrap().to_owned()
    } else if line.starts_with('|') {
        format!("表格 {} 列", line.matches('|').count() - 1)
    } else if line.starts_with('<') {
        // 图片的说明文字要翻译，位置在下面核对，这里只看标签和大小。
        let tag = line.split([' ', '>']).next().unwrap();
        format!("{tag} {:?}", between(line, "width=\"", "\""))
    } else if line.starts_with(|c: char| c.is_ascii_digit()) {
        "编号".into()
    } else if let Some(mark) = ["- ", "> "].iter().find(|m| line.starts_with(**m)) {
        (*mark).into()
    } else {
        "正文".into()
    };
    let mut links: Vec<_> = targets(line).iter().map(|t| plain(t, tag)).collect();
    links.sort();
    let mut code: Vec<_> = line.split('`').skip(1).step_by(2).collect();
    code.sort_unstable();
    let keys = line.matches("<kbd>").count();
    let bold = line.matches("**").count();
    format!("{kind} 链接{links:?} 代码{code:?} 按键 {keys} 粗体 {bold}")
}

/// 每一行的结构；命令要一字不差。
fn shapes(text: &str, tag: &str) -> Vec<(String, String)> {
    let mut code = false;
    let mut out = Vec::new();
    for line in text.lines().filter(|l| !l.is_empty()) {
        let fence = line.starts_with("```");
        if fence || code {
            out.push((line.to_owned(), line.to_owned()));
        } else if !line.starts_with("<div") && !line.starts_with("</div") {
            // 换语言的一行另外核对。
            let switch = ALL.iter().all(|l| line.contains(l.name)) && line.contains("](");
            if !switch {
                out.push((shape(line, tag), line.to_owned()));
            }
        }
        code ^= fence;
    }
    out
}

/// 页内链接只比文字和数字：标点和组合符号怎么处理，由 GitHub 决定。
fn letters(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

#[test]
fn same_in_every_language() {
    let source = shapes(&read("README.md"), "zh-CN");
    let mut wrong = Vec::new();
    for lang in &ALL {
        let place = place(lang);
        let found = shapes(&read(&place), lang.tag);
        for (want, have) in source.iter().zip(&found) {
            if want.0 != have.0 {
                wrong.push(format!(
                    "{place}：\n  中文  {}\n  译文  {}\n  应为  {}\n  实为  {}",
                    want.1, have.1, want.0, have.0
                ));
                break;
            }
        }
        if source.len() != found.len() {
            wrong.push(format!(
                "{place}：中文 {} 行，译文 {} 行",
                source.len(),
                found.len()
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn every_link_leads_somewhere() {
    let mut wrong = Vec::new();
    for lang in &ALL {
        let place = place(lang);
        let text = read(&place);
        let at_root = !place.contains('/');
        let folder = root().join(if at_root { "" } else { "translations" });
        let heads = text.lines().filter(|l| l.starts_with('#'));
        let heads: Vec<_> = heads.map(letters).collect();
        for target in text.lines().flat_map(targets) {
            let good = if let Some(anchor) = target.strip_prefix('#') {
                heads.contains(&letters(anchor))
            } else if target.starts_with("https://") {
                true
            } else {
                let file = target.split('#').next().unwrap();
                folder.join(file).exists()
            };
            if !good {
                wrong.push(format!("{place}：{target}"));
            }
        }
        // 顶部可以换到其他每一种语言。
        let switch: Vec<_> = ALL
            .iter()
            .map(|other| {
                let to = self::place(other);
                match to.strip_prefix("translations/") {
                    _ if other.tag == lang.tag => format!("**{}**", other.name),
                    Some(name) if !at_root => format!("[{}]({name})", other.name),
                    None if !at_root => format!("[{}](../{to})", other.name),
                    _ => format!("[{}]({to})", other.name),
                }
            })
            .collect();
        if !text.lines().any(|l| l == switch.join(" · ")) {
            wrong.push(format!(
                "{place}：顶部的语言列表应为 {}",
                switch.join(" · ")
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
