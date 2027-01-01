//! 看看有没有新版本。
//!
//! 只向 GitHub 问最新的版本号，不带任何别的东西，也不下载、不安装；要不要更新由用户自己决定。
//! 用的是系统自带的网络接口（Windows.Web.Http），代理和证书都照系统的设置。

use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// 这一版。
pub const OWN: &str = env!("CARGO_PKG_VERSION");
/// 正式编译时记下的提交编号，反馈问题时好对上是哪一份；平时编的没有。
pub const BUILD: Option<&str> = option_env!("ARIADNE_BUILD");

/// 新版本在哪里看。
pub const PAGE: &str = "https://github.com/matsuokajuri/Ariadne/releases/latest";

/// 反馈问题要填的表。
const FORM: &str = "https://github.com/matsuokajuri/Ariadne/issues/new?template=bug.yml";

/// 自动问过以后，隔多少秒再问。
const EVERY: u64 = 24 * 60 * 60;
/// 刚打开时不和看文件抢着用网络、处理器。
pub const SETTLE: Duration = Duration::from_secs(8);

/// 问到了什么。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Asked {
    #[default]
    Not,
    Asking,
    /// 没有比这一版更新的。
    Newest,
    Newer(String),
    Failed,
}

/// 现在是 1970 年以来的第几秒。
pub fn now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |d| d.as_secs())
}

/// 上次是 `last` 问的，现在该不该再问。系统的时间往回调过的也再问一次。
pub fn due(last: u64, now: u64) -> bool {
    last > now || now - last >= EVERY
}

/// 显示给用户看的、写在记录里的版本：`0.1.0 (1a2b3c4d)`。
pub fn named() -> String {
    match BUILD.filter(|b| !b.is_empty()) {
        Some(b) => format!("{OWN} ({b})"),
        None => OWN.to_owned(),
    }
}

/// 是哪一版系统：`Windows 11 Pro (26100)`。
pub fn system() -> String {
    let name = sysinfo::System::long_os_version().unwrap_or_default();
    match sysinfo::System::kernel_version() {
        Some(build) if !name.contains(&build) => format!("{name} ({build})"),
        _ => name,
    }
}

/// 反馈问题的网页，版本和系统都填好了。别的都不带。
pub fn report() -> String {
    format!(
        "{FORM}&version={}&system={}",
        quoted(&named()),
        quoted(&system())
    )
}

/// 写进网址里的字：除了字母和数字都换成 `%` 加编号。
fn quoted(text: &str) -> String {
    use std::fmt::Write;
    let mut s = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b".-_".contains(&b) {
            s.push(b.into());
        } else {
            let _ = write!(s, "%{b:02X}");
        }
    }
    s
}

/// `v1.2.3` → `[1, 2, 3]`。带后缀的（`-beta`）和写得不对的不算。
fn numbers(tag: &str) -> Option<[u64; 3]> {
    let mut parts = tag.trim().trim_start_matches(['v', 'V']).split('.');
    let mut next = || parts.next()?.parse().ok();
    let v = [next()?, next()?, next()?];
    parts.next().is_none().then_some(v)
}

/// 最新的是 `tag`，比 `own` 新就说是哪一版。
pub fn newer(tag: &str, own: &str) -> Option<String> {
    let (new, own) = (numbers(tag)?, numbers(own)?);
    (new > own).then(|| new.map(|n| n.to_string()).join("."))
}

/// 回答里最新的版本号。
fn tag(answer: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(answer).ok()?;
    Some(v.get("tag_name")?.as_str()?.to_owned())
}

/// 去问。要等网络，在后台叫。
pub fn ask() -> Asked {
    match fetch() {
        Ok(Some(answer)) => match tag(&answer) {
            Some(t) => newer(&t, OWN).map_or(Asked::Newest, Asked::Newer),
            None => Asked::Failed,
        },
        // 一版也没有发布过。
        Ok(None) => Asked::Newest,
        Err(e) => {
            eprintln!("无法检查更新：{e}");
            Asked::Failed
        }
    }
}

/// 自动检查时不上网：回答照环境变量里给的。
#[cfg(feature = "script")]
fn fetch() -> Result<Option<String>, String> {
    match std::env::var("ARIADNE_LATEST").as_deref() {
        Ok("") | Err(_) => Err("没有网络".into()),
        Ok("none") => Ok(None),
        Ok(v) => Ok(Some(format!("{{\"tag_name\":\"{v}\"}}"))),
    }
}

#[cfg(all(windows, not(feature = "script")))]
fn fetch() -> Result<Option<String>, String> {
    web::fetch("https://api.github.com/repos/matsuokajuri/Ariadne/releases/latest")
        .map_err(|e| e.message())
}

#[cfg(not(any(windows, feature = "script")))]
fn fetch() -> Result<Option<String>, String> {
    Err("unsupported".into())
}

#[cfg(all(windows, any(test, not(feature = "script"))))]
mod web {
    use std::time::{Duration, Instant};

    use windows::Foundation::Uri;
    use windows::Web::Http::Filters::HttpBaseProtocolFilter;
    use windows::Web::Http::{HttpClient, HttpStatusCode};
    use windows::core::{HSTRING, Result};

    /// 最多等多久。
    const PATIENCE: Duration = Duration::from_secs(20);
    /// `AsyncStatus::Started`：还没有结果。
    const STARTED: i32 = 0;

    /// 取一个网址的内容；没有这一页是 `None`。
    pub fn fetch(address: &str) -> Result<Option<String>> {
        use windows::Win32::Foundation::{E_FAIL, ERROR_TIMEOUT};
        // 要登录的代理、网页一律不弹窗口。
        let plain = HttpBaseProtocolFilter::new()?;
        plain.SetAllowUI(false)?;
        let client = HttpClient::Create(&plain)?;
        // GitHub 要求写明是什么程序在问。
        let agent = HSTRING::from(format!("Ariadne/{}", super::OWN));
        client
            .DefaultRequestHeaders()?
            .UserAgent()?
            .TryParseAdd(&agent)?;
        let asked = client.GetAsync(&Uri::CreateUri(&HSTRING::from(address))?)?;
        let since = Instant::now();
        while asked.Status()?.0 == STARTED {
            if since.elapsed() > PATIENCE {
                let _ = asked.Cancel();
                return Err(ERROR_TIMEOUT.to_hresult().into());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let answer = asked.GetResults()?;
        match answer.StatusCode()? {
            HttpStatusCode::NotFound => Ok(None),
            _ if !answer.IsSuccessStatusCode()? => Err(E_FAIL.into()),
            // 平常的 GetAsync 连内容一起收完才算好，这里不用再等。
            _ => Ok(Some(
                answer
                    .Content()?
                    .ReadAsStringAsync()?
                    .join()?
                    .to_string_lossy(),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_higher_numbers_are_newer() {
        assert_eq!(newer("v0.2.0", "0.1.9").as_deref(), Some("0.2.0"));
        assert_eq!(newer("0.1.10", "0.1.9").as_deref(), Some("0.1.10"));
        for same_or_odd in ["v0.1.9", "v0.1.8", "v0.2.0-beta", "latest", "v1", "1.2.3.4"] {
            assert_eq!(newer(same_or_odd, "0.1.9"), None, "{same_or_odd}");
        }
        assert!(numbers(OWN).is_some());
    }

    #[test]
    fn the_tag_is_read_from_the_answer() {
        let answer = r#"{"url":"x","tag_name":"v0.3.1","assets":[{"name":"a"}]}"#;
        assert_eq!(tag(answer).as_deref(), Some("v0.3.1"));
        assert_eq!(tag("<html>"), None);
        assert_eq!(tag("{}"), None);
    }

    #[test]
    fn the_report_page_is_filled_in() {
        assert_eq!(quoted("0.1.0 (1a2b)&x=1#"), "0.1.0%20%281a2b%29%26x%3D1%23");
        let r = report();
        assert!(r.contains("&version=0."), "{r}");
        assert!(ariadne_read::words::safe(&r).is_some(), "{r}");
    }

    #[test]
    fn asks_once_a_day() {
        assert!(due(0, 1_800_000_000));
        assert!(!due(1_800_000_000, 1_800_000_000 + EVERY - 1));
        assert!(due(1_800_000_000, 1_800_000_000 + EVERY));
        // 时间往回调过。
        assert!(due(1_900_000_000, 1_800_000_000));
    }

    /// 真的上网问，平时不跑：`cargo test -- --ignored github_answers`。
    #[cfg(windows)]
    #[test]
    #[ignore = "要上网"]
    fn github_answers() {
        let at = |repo: &str| format!("https://api.github.com/repos/{repo}/releases/latest");
        let found = web::fetch(&at("rust-lang/rust")).unwrap().unwrap();
        assert!(numbers(&tag(&found).unwrap()).is_some());
        // 没有发布过的、没有的仓库都是 404。
        assert_eq!(
            web::fetch(&at("rust-lang/no-such-repository")).unwrap(),
            None
        );
    }
}
