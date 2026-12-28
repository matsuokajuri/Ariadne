//! 文档里的链接通向哪里：网址交给浏览器，旁边的文件由这个程序自己打开。
//!
//! 文件只是打开来看，从不交给系统去运行；别的计算机上的不碰，光是去问一声就会把用户的账号报过去。

use std::borrow::Cow;
use std::path::{Component, Path, PathBuf, Prefix};

use specular_textdoc::markdown::BESIDE;

use crate::site::{HOME, device, plain};
use crate::words::safe;

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Goes {
    /// 网址、邮件地址。
    Web(String),
    /// 这台计算机上的一个文件或文件夹。
    File(PathBuf),
    /// 程序，不运行。
    Program(String),
    /// 文件不在了。
    Missing(String),
    /// 在别的计算机上。
    Away(String),
    /// 动作按钮：结束放映、回到刚才看的那一张。
    Stop,
    LastSeen,
    /// 别的协议，或者写得不对。
    Unknown,
}

/// 幻灯片上的动作按钮：结束放映，回到刚才看的那一张。
pub const STOP: &str = "https://page.invalid/?show=stop";
pub const LAST_SEEN: &str = "https://page.invalid/?show=back";

/// 只能运行、没有内容可看的。
const PROGRAMS: &[&str] = &[
    "exe",
    "com",
    "msi",
    "scr",
    "pif",
    "cpl",
    "lnk",
    "url",
    "appx",
    "msix",
    "application",
];
/// 没写协议、看得出是网址的。
const PLACES: &[&str] = &[
    "com", "org", "net", "edu", "gov", "cn", "tw", "hk", "jp", "kr", "de", "fr", "uk", "ru", "eu",
    "io", "info",
];

/// `from`：链接写在哪个文件里。
pub fn goes(address: &str, from: &Path) -> Goes {
    let a = address.trim();
    match a {
        STOP => return Goes::Stop,
        LAST_SEEN => return Goes::LastSeen,
        _ => {}
    }
    let own = after(a, HOME).is_some();
    if let Some(web) = safe(a).filter(|_| !own) {
        return Goes::Web(web.to_owned());
    }
    let Some((path, bare)) = path_of(a) else {
        return Goes::Unknown;
    };
    if path.is_empty() || path.chars().any(char::is_control) {
        return Goes::Unknown;
    }
    let cut = path.split(['#', '?']).next().unwrap_or("");
    // 有的按网址编了码，有的照文件名原样写，名字里也可以有井号。
    let ways = [
        plain(cut),
        Some(cut.to_owned()),
        plain(&path),
        Some(path.clone()),
    ];
    let mut away = false;
    let mut program = false;
    for way in ways.into_iter().flatten().filter(|w| !w.is_empty()) {
        match resolve(&way, from) {
            Some(p) if runs(&p) => program = true,
            Some(p) if p.exists() => return Goes::File(p),
            Some(_) => {}
            None => away |= way.replace('\\', "/").starts_with("//"),
        }
    }
    let told = shown(a).into_owned();
    if away {
        Goes::Away(told)
    } else if program {
        Goes::Program(told)
    } else if bare && like_web(cut) {
        Goes::Web(format!("http://{a}"))
    } else {
        Goes::Missing(told)
    }
}

/// 给人看的写法：编出来的网址换回文件的路径。
pub fn shown(address: &str) -> Cow<'_, str> {
    let a = address.trim();
    match a {
        STOP => return Cow::Borrowed(t!("结束放映")),
        LAST_SEEN => return Cow::Borrowed(t!("上次查看的幻灯片")),
        _ => {}
    }
    if after(a, HOME).is_none() && after(a, BESIDE).is_none() && after(a, "file:").is_none() {
        return Cow::Borrowed(address);
    }
    match path_of(a) {
        Some((p, _)) => Cow::Owned(plain(&p).unwrap_or(p).replace('/', "\\")),
        None => Cow::Borrowed(address),
    }
}

/// Office 文档里写的地址，换成能放进网页的写法；程序和别的协议返回 `None`。
pub fn noted(to: &str) -> Option<String> {
    let to = to.trim();
    if safe(to).is_some()
        || ["http://", "https://", "mailto:"]
            .iter()
            .any(|p| longer(to, p))
    {
        return Some(to.to_owned());
    }
    if longer(to, "www.") {
        return Some(format!("http://{to}"));
    }
    let (path, _) = path_of(to)?;
    let cut = path.split(['#', '?']).next().unwrap_or("");
    if cut.is_empty() || path.chars().any(char::is_control) || runs(Path::new(cut)) {
        return None;
    }
    let path = path.replace('\\', "/");
    Some(match path.strip_prefix("//") {
        Some(away) => format!("file://{away}"),
        None if drive(&path) => format!("file:///{path}"),
        None => format!("{BESIDE}{path}"),
    })
}

/// 地址里写着路径的那一截，和它是不是什么记号也没有、直接写的。别的协议返回 `None`。
fn path_of(a: &str) -> Option<(String, bool)> {
    if let Some(rest) = after(a, HOME) {
        // `/主机/共享/…`
        return Some(if rest.starts_with('/') {
            (format!("/{rest}"), false)
        } else {
            (rest.to_owned(), false)
        });
    }
    if let Some(rest) = after(a, BESIDE) {
        return Some((rest.to_owned(), false));
    }
    if let Some(rest) = after(a, "file:") {
        let rest = rest.replace('\\', "/");
        let bare = rest.trim_start_matches('/');
        let local = after(bare, "localhost/").unwrap_or(bare);
        return Some(if drive(local) || local.get(1..2) == Some("|") {
            (local.replacen('|', ":", 1), false)
        } else if rest.starts_with("//") {
            (format!("//{bare}"), false)
        } else {
            (rest, false)
        });
    }
    let scheme = a.split_once(':').map_or("", |s| s.0);
    let known = scheme.len() > 1
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+-".contains(c));
    (!known).then(|| (a.to_owned(), true))
}

fn after<'a>(a: &'a str, head: &str) -> Option<&'a str> {
    let h = a.get(..head.len())?;
    h.eq_ignore_ascii_case(head).then(|| &a[head.len()..])
}

fn longer(a: &str, head: &str) -> bool {
    after(a, head).is_some_and(|r| !r.is_empty())
}

/// 从盘符写起的。
fn drive(p: &str) -> bool {
    let b = p.as_bytes();
    b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'/' | b'\\')
}

fn runs(p: &Path) -> bool {
    let ext = p.extension().unwrap_or_default().to_string_lossy();
    PROGRAMS.contains(&&*ext.to_ascii_lowercase())
}

/// `www.a.b/c`、`a.com/c`。
fn like_web(path: &str) -> bool {
    let (host, rest) = path.split_once('/').unwrap_or((path, ""));
    let fine = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-');
    let end = host
        .rsplit_once('.')
        .map_or("", |e| e.1)
        .to_ascii_lowercase();
    host.chars().all(fine)
        && !host.starts_with(['.', '-'])
        && (longer(host, "www.") || PLACES.contains(&&*end) && !rest.contains(".."))
}

/// `way` 照 `from` 所在的文件夹找。不在这个盘上的一般地方（设备、别的计算机）的返回 `None`。
fn resolve(way: &str, from: &Path) -> Option<PathBuf> {
    let way = way.replace('/', "\\");
    let from = std::path::absolute(from).ok()?;
    let to = std::path::absolute(from.parent()?.join(&way)).ok()?;
    let mut parts = to.components();
    match parts.next()? {
        Component::Prefix(p) => match p.kind() {
            Prefix::Disk(_) | Prefix::VerbatimDisk(_) => {}
            // 文件自己就在这台计算机的共享里。
            Prefix::UNC(host, _) | Prefix::VerbatimUNC(host, _) => {
                let Some(Component::Prefix(own)) = from.components().next() else {
                    return None;
                };
                let (Prefix::UNC(here, _) | Prefix::VerbatimUNC(here, _)) = own.kind() else {
                    return None;
                };
                if !here.eq_ignore_ascii_case(host) {
                    return None;
                }
            }
            _ => return None,
        },
        _ if cfg!(windows) => return None,
        _ => {}
    }
    let fine = |c: Component| match c {
        Component::Normal(n) => {
            let n = n.to_string_lossy();
            !n.contains([':', '*', '?', '"', '<', '>', '|']) && !device(&n)
        }
        _ => true,
    };
    parts.all(fine).then_some(to)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn links_lead_to_files_beside() {
        let dir = Scratch::new().unwrap();
        let at = |n: &str| dir.dir.join(n);
        std::fs::create_dir(at("子 夹")).unwrap();
        for f in ["子 夹/a.md", "b#1.md", "c.html", "d.exe"] {
            std::fs::write(at(f), "x").unwrap();
        }
        let from = at("子 夹/a.md");
        let to = |a: &str| goes(a, &from);
        let file = |n: &str| Goes::File(std::path::absolute(at(n)).unwrap());
        assert_eq!(to("a.md"), file("子 夹/a.md"));
        assert_eq!(to("a.md#第一节"), file("子 夹/a.md"));
        assert_eq!(to("beside:../c.html?x=1#y"), file("c.html"));
        assert_eq!(to("..\\b#1.md"), file("b#1.md"));
        assert_eq!(to("../b%231.md"), file("b#1.md"));
        assert_eq!(
            goes("beside:%E5%AD%90%20%E5%A4%B9/a.md", &at("c.html")),
            file("子 夹/a.md")
        );
        let full = at("c.html").to_string_lossy().replace('\\', "/");
        assert_eq!(to(&format!("file:///{full}")), file("c.html"));
        assert_eq!(to(&format!("file://localhost/{full}#x")), file("c.html"));
        assert_eq!(
            to(&format!("https://page.invalid/{full}#x")),
            file("c.html")
        );
        assert_eq!(to(&full), file("c.html"));
        // 文件夹也打得开，程序不运行。
        assert_eq!(to(".."), Goes::File(std::path::absolute(&dir.dir).unwrap()));
        assert_eq!(to("../d.exe"), Goes::Program("../d.exe".into()));
        assert_eq!(to("beside:../没有.md"), Goes::Missing("..\\没有.md".into()));
        for away in [
            "//host/share/a.md",
            "\\\\host\\share\\a.md",
            "file://host/share/a.md",
        ] {
            assert!(matches!(to(away), Goes::Away(_)), "{away}：{:?}", to(away));
        }
        for bad in [
            "javascript:x()",
            "ms-settings:privacy",
            "",
            "a.md:stream",
            "NUL",
        ] {
            assert!(!matches!(to(bad), Goes::File(_) | Goes::Web(_)), "{bad}");
        }
    }

    #[test]
    fn addresses_go_to_the_browser() {
        let to = |a: &str| goes(a, Path::new("C:/nowhere/x.pdf"));
        let web = |a: &str| Goes::Web(a.into());
        assert_eq!(to(" https://a.b/c "), web("https://a.b/c"));
        assert_eq!(to("mailto:a@b.c"), web("mailto:a@b.c"));
        assert_eq!(to("www.a.b/c?d=1"), web("http://www.a.b/c?d=1"));
        assert_eq!(to("example.com/a"), web("http://example.com/a"));
        assert_eq!(to("notes.md"), Goes::Missing("notes.md".into()));
        assert_eq!(shown("https://a.b/%20"), "https://a.b/%20");
        assert_eq!(
            shown("https://page.invalid/C:/a%20b/%E4%B8%AD.html#x"),
            "C:\\a b\\中.html#x"
        );
        assert_eq!(
            shown("https://page.invalid//nas/x/1.htm"),
            "\\\\nas\\x\\1.htm"
        );
        assert_eq!(
            noted("..\\甲 乙.docx#x").as_deref(),
            Some("beside:../甲 乙.docx#x")
        );
        assert_eq!(noted("D:\\x\\1.pdf").as_deref(), Some("file:///D:/x/1.pdf"));
        assert_eq!(
            noted("\\\\nas\\x\\1.pdf").as_deref(),
            Some("file://nas/x/1.pdf")
        );
        for none in ["javascript:x()", "a.exe", "macro://x", "", "#x"] {
            assert_eq!(noted(none), None, "{none}");
        }
    }
}
