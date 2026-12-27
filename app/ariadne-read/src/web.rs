//! 网页：让 Windows 自带的 Edge 在后台排好版，印成 PDF 再显示。
//!
//! 没有窗口、断网、资料夹在临时目录里用完就删，不碰用户自己的 Edge。
//! 网页里引用的联网图片因此不会加载，但也不会有人知道文件被打开过。
//! 网页旁边的图片和样式由 [`site`](crate::site) 递过去，网页读不到这台电脑上别的文件。

use std::io::{BufRead, BufReader, PipeReader, PipeWriter, Write, pipe};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use base64::Engine;
use serde_json::{Value, json};
use specular_core::Source;
use specular_decode::{DecodeError, Format, Result, Session};
use windows::Win32::Foundation::{HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation};

use crate::accents;
use crate::coding;
use crate::remarks;
use crate::scratch::{NO_WINDOW, Scratch, closing};
use crate::site::{self, Kind, Site};

/// 整个过程最多等多久。
const PATIENCE: Duration = Duration::from_secs(20);
/// 网页装完以后，再给脚本一点时间把图表画出来。
const SETTLE: Duration = Duration::from_millis(250);
/// 量一量网页：宽、是不是有底色、内容到哪儿为止、字体是否都装好了。
const LOOK: &str = r"(() => {
    const e = document.documentElement, b = document.body || e;
    const r = document.createRange();
    r.selectNodeContents(b);
    const low = x => x.getBoundingClientRect().bottom;
    const end = Math.max(low(r), ...[...b.children].slice(0, 999).map(low));
    const back = [e, b].map(x => getComputedStyle(x)).some(s =>
        s.backgroundImage != 'none' || !/^(rgba\(0, 0, 0, 0\)|rgb\(255, 255, 255\)|transparent)$/.test(s.backgroundColor));
    // 没有脚本、字体也装好了，就不会再变。
    const still = document.fonts.status == 'loaded' && ![...document.scripts].length;
    return [Math.max(e.scrollWidth, b.scrollWidth), back ? 1 : 0, end, document.fonts.status == 'loaded' ? 1 : 0, still ? 1 : 0];
})()";
/// 排版的宽度（CSS 像素）；网页自己更宽时照它的，但有个头。
const WIDTH: f64 = 1100.0;
const WIDEST: f64 = 2600.0;
/// 一页的高是宽的多少倍。
const TALL: f64 = 1.36;

pub fn is_page(ext: &str) -> bool {
    matches!(
        ext,
        "html" | "htm" | "xhtml" | "xht" | "mhtml" | "mht" | "shtml"
    )
}

/// 没装 Edge 时返回 `None`，调用者退回去显示源代码。
pub fn open(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let browser = find()?;
    let kind = Kind::of(&crate::extension(source.path()));
    if kind == Kind::Packed && !source.path().is_file() {
        return None;
    }
    if kind == Kind::Packed
        && let Some(b) = site::mended(source.bytes())
    {
        return Some(packed(&browser, &b, true).and_then(|p| p.show(source)));
    }
    let site = Site::new(source, kind);
    Some(print(&browser, site, true).and_then(|p| p.show(source)))
}

/// 印好的网页。
struct Printed {
    pdf: Vec<u8>,
    /// 网页是什么编码；不归用户指定的（单文件网页）没有。
    coding: Option<String>,
    /// 有几个图片和样式没加载。
    lost: usize,
}

impl Printed {
    fn show(self, source: &Source) -> Result<Arc<dyn Session>> {
        let name = source.path().with_extension("pdf");
        let pdf = Arc::new(Source::from_vec(name, self.pdf));
        let lost = (self.lost > 0).then(|| {
            tf!(
                "{n} 个图片或样式文件未加载（文件不存在，或需要连接网络）",
                n = self.lost
            )
        });
        remarks::put(&pdf, lost.into_iter().collect());
        if let Some(name) = self.coding {
            coding::note(&pdf, source, &name);
        }
        crate::registry().open_as(pdf, Format::Pdf)
    }
}

/// 扩展名是别的、内容其实是网页的文件，该当哪种网页打开。
pub fn disguised(b: &[u8]) -> Option<&'static str> {
    let head = &b[..b.len().min(2048)];
    let text = if head.starts_with(&[0xFF, 0xFE]) {
        encoding_rs::UTF_16LE.decode(head).0
    } else {
        String::from_utf8_lossy(head)
    };
    let text = text
        .trim_start_matches(|c: char| c == '\u{feff}' || c.is_whitespace())
        .to_ascii_lowercase();
    if text.starts_with("mime-version:") || text.contains("content-type: multipart/related") {
        return Some("mht");
    }
    let tags = [
        "<!doctype html",
        "<html",
        "<head",
        "<body",
        "<table",
        "<meta",
        "<style",
        "<div",
        "<center",
        "<font",
        "<p>",
    ];
    (tags.iter().any(|t| text.starts_with(t))
        || text.starts_with("<?xml") && text.contains("<html"))
    .then_some("html")
}

/// Excel 存成的网页。
pub fn is_workbook(b: &[u8]) -> bool {
    let head = String::from_utf8_lossy(&b[..b.len().min(4096)]);
    // 打包成一个文件的，等号写成了 `=3D`。
    head.contains("content=Excel.Sheet")
        || head.contains("content=3DExcel.Sheet")
        || head.contains("content=\"Excel.Sheet\"")
}

/// 打开叫作 .xls、.doc 之类的网页；内容不是网页、没装 Edge 时返回 `None`。
pub fn open_disguised(source: &Arc<Source>) -> Option<Result<Arc<dyn Session>>> {
    let kind = disguised(source.bytes())?;
    let browser = find()?;
    let run = || {
        let page = if kind == "mht" {
            let fixed = site::mended(source.bytes());
            packed(&browser, fixed.as_deref().unwrap_or(source.bytes()), false)?
        } else {
            // Word、Excel 的文件里用不着脚本。
            print(&browser, Site::new(source, Kind::Html), false)?
        };
        page.show(source)
    };
    Some(run())
}

/// 单文件网页只能从文件里开，还得叫这个扩展名，所以在临时目录里放一份。
fn packed(browser: &Path, b: &[u8], scripts: bool) -> Result<Printed> {
    let dir = Scratch::new().map_err(failed)?;
    let page = dir.dir.join("page.mht");
    std::fs::write(&page, b).map_err(failed)?;
    let page = Arc::new(Source::open(&page).map_err(failed)?);
    print(browser, Site::new(&page, Kind::Packed), scripts)
}

/// 这台电脑能不能排版网页。
pub fn ready() -> bool {
    find().is_some()
}

fn find() -> Option<PathBuf> {
    ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"]
        .iter()
        .filter_map(std::env::var_os)
        .map(|d| Path::new(&d).join(r"Microsoft\Edge\Application\msedge.exe"))
        .find(|p| p.is_file())
}

fn failed(what: impl std::fmt::Display) -> DecodeError {
    crate::told(tf!("网页排版失败（{why}）", why = what))
}

pub struct Browser {
    to: PipeWriter,
    from: Receiver<Value>,
    next: u32,
    page: Option<String>,
    until: Instant,
    past: Vec<String>,
    /// 正在开的网页要的东西找它拿。
    site: Option<Site>,
    _dir: Scratch,
}

impl Browser {
    fn start(exe: &Path) -> std::io::Result<Browser> {
        if closing() {
            return Err(std::io::Error::other("closing"));
        }
        let mut dir = Scratch::new()?;
        let (theirs_in, to) = pipe()?;
        let (from, theirs_out) = pipe()?;
        hand_down(&theirs_in)?;
        hand_down(&theirs_out)?;
        let mut data = std::ffi::OsString::from("--user-data-dir=");
        data.push(&dir.dir);
        let child = Command::new(exe)
            .args([
                "--headless=new",
                "--remote-debugging-pipe",
                &format!(
                    "--remote-debugging-io-pipes={},{}",
                    theirs_in.as_raw_handle() as usize,
                    theirs_out.as_raw_handle() as usize
                ),
                // 断网：所有名字都查不到，直接写地址的也走一个不存在的代理。
                "--host-resolver-rules=MAP * ~NOTFOUND",
                "--proxy-server=127.0.0.1:9",
                "--proxy-bypass-list=<-loopback>",
                "--disable-background-networking",
                "--disable-component-update",
                "--disable-sync",
                "--disable-extensions",
                // Edge 自带的扩展（朗读、付款之类）用不上，不装能早好几十毫秒。
                "--disable-component-extensions-with-background-pages",
                // 分框里的网页留在同一个进程里，它要的东西才问得到这边来。
                "--disable-features=msSmartScreenProtection,Translate,msEdgeUpdateLaunchServicesPreferredVersion,IsolateSandboxedIframes",
                // 视频通话那一套直接发数据包，不经过上面的代理。
                "--webrtc-ip-handling-policy=disable_non_proxied_udp",
                "--no-first-run",
                "--no-default-browser-check",
                "--no-pings",
                "--mute-audio",
                "--hide-scrollbars",
            ])
            // 网页没写语言时用哪国的字形。
            .arg(format!("--lang={}", crate::home::home().tag))
            .arg(data)
            .arg("about:blank")
            // 它自己的临时文件也放进来，一起删。
            .env("TEMP", dir.dir.join("temp"))
            .env("TMP", dir.dir.join("temp"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(NO_WINDOW)
            .spawn()?;
        drop((theirs_in, theirs_out));
        dir.lodge(child, None);
        Ok(Browser {
            to,
            from: listen(from),
            next: 0,
            page: None,
            until: Instant::now() + PATIENCE,
            past: Vec::new(),
            site: None,
            _dir: dir,
        })
    }

    fn wait(&mut self, what: &str, take: impl Fn(&mut Value) -> Option<Value>) -> Result<Value> {
        loop {
            let left = self.until.saturating_duration_since(Instant::now());
            let mut m = match self.from.recv_timeout(left.min(Duration::from_millis(100))) {
                Ok(m) => m,
                Err(RecvTimeoutError::Timeout) if !left.is_zero() && !closing() => {
                    continue;
                }
                Err(_) => return Err(failed(tf!("等待浏览器响应超时（{what}）", what))),
            };
            if let Some(site) = &self.site
                && m["method"] == json!("Fetch.requestPaused")
            {
                let (how, answer) = site.answer(&m["params"]);
                self.send(how, answer)?;
                continue;
            }
            if let Some(v) = take(&mut m) {
                return Ok(v);
            }
            // 等别的消息时先到的事件，记下来。
            if let Some(e) = m["method"].as_str() {
                self.past.push(e.to_owned());
            }
        }
    }

    fn send(&mut self, method: &str, params: Value) -> Result<u32> {
        self.next += 1;
        let mut m = json!({ "id": self.next, "method": method, "params": params });
        if let Some(p) = &self.page {
            m["sessionId"] = json!(p);
        }
        let mut line = m.to_string().into_bytes();
        line.push(0);
        self.to.write_all(&line).map_err(failed)?;
        Ok(self.next)
    }

    fn ask(&mut self, method: &str, params: Value) -> Result<Value> {
        let id = self.send(method, params)?;
        let r = self.wait(method, |m| (m["id"] == json!(id)).then(|| m.take()))?;
        match r.get("error") {
            Some(e) => Err(failed(format!("{method}: {}", e["message"]))),
            None => Ok(r["result"].clone()),
        }
    }

    /// 再开一页，返回跟它说话用的号码。
    fn another(&mut self) -> Result<String> {
        let main = self.page.take();
        let new = (|| {
            let t = self.ask("Target.createTarget", json!({ "url": "about:blank" }))?;
            let ask = json!({ "targetId": t["targetId"], "flatten": true });
            let s = self.ask("Target.attachToTarget", ask)?;
            s["sessionId"]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| failed(t!("无法新建页面")))
        })();
        self.page = main;
        new
    }

    /// 对某一页说，不等回答。
    fn tell(&mut self, page: &str, method: &str, params: Value) -> Result<u32> {
        let main = self.page.replace(page.to_owned());
        let id = self.send(method, params);
        self.page = main;
        id
    }

    /// 找到启动时开的空白页，后面的命令都对它说。
    fn blank(&mut self) -> Result<()> {
        let all = self.ask("Target.getTargets", json!({}))?;
        let first = all["targetInfos"]
            .as_array()
            .and_then(|v| v.iter().find(|t| t["type"] == json!("page")));
        let target = match first {
            Some(t) => t["targetId"].clone(),
            None => self.ask("Target.createTarget", json!({ "url": "about:blank" }))?["targetId"]
                .clone(),
        };
        let session = self.ask(
            "Target.attachToTarget",
            json!({ "targetId": target, "flatten": true }),
        )?;
        self.page = session["sessionId"].as_str().map(str::to_owned);
        self.ask("Page.enable", json!({})).map(drop)
    }

    /// 换掉网页里字体写不好的带音调的字母。脚本出错就算了，不耽误看别的。
    fn mend(&mut self) -> Result<()> {
        let run =
            |js: String| json!({ "expression": js, "awaitPromise": true, "returnByValue": true });
        let seen = self.ask("Runtime.evaluate", run(accents::ask()))?;
        if let Some(js) = accents::answer(&seen["result"]["value"]) {
            self.ask("Runtime.evaluate", run(js))?;
        }
        Ok(())
    }

    fn event(&mut self, name: &str) -> Result<()> {
        if self.past.iter().any(|e| e == name) {
            return Ok(());
        }
        self.wait(name, |m| {
            (m["method"] == json!(name)).then_some(Value::Null)
        })
        .map(drop)
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        self.page = None;
        let _ = self.send("Browser.close", json!({}));
    }
}

/// 让这个管道传给接下来启动的浏览器。
#[allow(unsafe_code)]
fn hand_down(pipe: &impl AsRawHandle) -> std::io::Result<()> {
    // SAFETY: 句柄来自活着的 `pipe`，只改它“能否继承”的标志。
    unsafe {
        SetHandleInformation(
            HANDLE(pipe.as_raw_handle()),
            HANDLE_FLAG_INHERIT.0,
            HANDLE_FLAG_INHERIT,
        )
    }
    .map_err(std::io::Error::other)
}

fn listen(from: PipeReader) -> Receiver<Value> {
    let (tx, rx) = channel();
    specular_thread::spawn("ariadne-web", move || {
        let mut from = BufReader::with_capacity(1 << 16, from);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            if !matches!(from.read_until(0, &mut buf), Ok(n) if n > 0) {
                return;
            }
            buf.pop();
            if let Ok(v) = serde_json::from_slice(&buf)
                && tx.send(v).is_err()
            {
                return;
            }
        }
    });
    rx
}

/// 先启动着的浏览器。启动要三四百毫秒，这期间正好把网页写好。
pub struct Typesetter(JoinHandle<Result<Browser>>);

/// 没装 Edge 时返回 `None`。
pub fn typesetter() -> Option<Typesetter> {
    let exe = find()?;
    Some(Typesetter(specular_thread::spawn(
        "ariadne-edge",
        move || {
            let mut b = Browser::start(&exe).map_err(failed)?;
            b.blank()?;
            Ok(b)
        },
    )))
}

impl Typesetter {
    /// 排好我们自己写的网页：脚本里的 `lay()` 先跑完，再照网页里定的纸张大小印。
    /// 返回 PDF 和 `lay()` 的结果。`tagged`：写上哪里是标题、图片的替代文字。
    pub fn typeset(self, html: &str, tagged: bool) -> Result<(Vec<u8>, Value)> {
        let mut b = self.0.join().map_err(|_| failed(t!("无法启动浏览器")))??;
        b.until = Instant::now() + PATIENCE * 3;
        let frame = b.ask("Page.getFrameTree", json!({}))?["frameTree"]["frame"]["id"].clone();
        b.ask(
            "Page.setDocumentContent",
            json!({ "frameId": frame, "html": html }),
        )?;
        // 换了字体的字母宽窄不同，要在排版以前换。
        b.mend()?;
        let ask = json!({ "expression": "lay()", "awaitPromise": true, "returnByValue": true });
        let seen = b.ask("Runtime.evaluate", ask)?;
        if let Some(e) = seen.get("exceptionDetails") {
            return Err(failed(
                e["exception"]["description"]
                    .as_str()
                    .unwrap_or(t!("脚本出错")),
            ));
        }
        let pdf = b.ask(
            "Page.printToPDF",
            json!({
                "printBackground": true, "preferCSSPageSize": true,
                "marginTop": 0, "marginBottom": 0, "marginLeft": 0, "marginRight": 0,
                "generateTaggedPDF": tagged,
            }),
        )?;
        Ok((bytes_of(&pdf)?, seen["result"]["value"].clone()))
    }
}

/// 印的时候要不要写上哪里是标题、图片的替代文字。只有屏幕阅读器用得着，而几百页的文档里
/// 写它要花一半时间，所以平常不写。
static TAGGED: AtomicBool = AtomicBool::new(false);

/// 有没有屏幕阅读器在用。
pub fn set_heard(on: bool) {
    TAGGED.store(on, Ordering::Relaxed);
}

pub fn tagged() -> bool {
    TAGGED.load(Ordering::Relaxed)
}

/// 印的时候没有写的是哪几份内容。
static UNTAGGED: Mutex<Vec<Weak<Source>>> = Mutex::new(Vec::new());

/// 记下 `source` 印好了，写没写。
pub fn printed(source: &Arc<Source>, tagged: bool) {
    let mut all = UNTAGGED.lock().unwrap_or_else(PoisonError::into_inner);
    let own = Arc::as_ptr(source);
    all.retain(|w| w.strong_count() > 0 && w.as_ptr() != own);
    if !tagged {
        all.push(Arc::downgrade(source));
    }
}

/// 这份内容重新打开一次，屏幕阅读器就能知道哪里是标题、图片上是什么。
pub fn untagged(s: &dyn Session) -> bool {
    let all = UNTAGGED.lock().unwrap_or_else(PoisonError::into_inner);
    all.iter().any(|w| w.as_ptr() == Arc::as_ptr(s.source()))
}

/// 一批网页，一份份印：电子书的每一章。
pub trait Batch {
    /// 第 `i` 份的网址；`again` 是照严格的写法读不通，换宽松的再来。
    fn address(&self, i: usize, again: bool) -> String;
    /// 网址里是什么：内容和类型。`picture`：是当图片要的。
    fn serve(&self, address: &str, picture: bool) -> Option<(Vec<u8>, String)>;
    /// 装好以后跑的脚本。
    fn look(&self, i: usize) -> String;
    /// 看过脚本的结果，说怎么印。
    fn paper(&self, i: usize, seen: &Value) -> Paper;
}

pub enum Paper {
    /// `Page.printToPDF` 的参数。
    Print(Value),
    Blank,
    Again,
}

/// 一页正在做的那一份做到哪儿了。
struct Bench {
    page: String,
    doc: usize,
    again: bool,
    step: Step,
    /// 等哪一句的回答。
    id: u32,
    /// 看过以后定下的印法。
    how: Value,
}

#[derive(Clone, Copy, PartialEq)]
enum Step {
    Load,
    Look,
    /// 问用了哪些带音调的字母。
    Ask,
    /// 给写不好的换字体。
    Mend,
    Print,
    Done,
}

/// 最多同时开几页。
const BENCHES: usize = 6;

impl Typesetter {
    /// 印一批网页，几份同时印；空白的那份返回 `None`。`n` 不能是 0。
    /// 网页里的东西全从 `batch` 拿，它没有的就当没有。
    pub fn print_all(self, n: usize, batch: &dyn Batch) -> Result<Vec<Option<Vec<u8>>>> {
        let mut b = self.0.join().map_err(|_| failed(t!("无法启动浏览器")))??;
        b.until = Instant::now() + PATIENCE;
        let cores = std::thread::available_parallelism().map_or(4, |c| c.get());
        let many = n.min(BENCHES).min(cores.div_ceil(2));
        let mut pages: Vec<String> = b.page.clone().into_iter().collect();
        while pages.len() < many {
            pages.push(b.another()?);
        }
        let mut done: Vec<Option<Vec<u8>>> = vec![None; n];
        let mut next = 0;
        let mut benches = Vec::new();
        for page in pages {
            b.tell(&page, "Page.enable", json!({}))?;
            b.tell(
                &page,
                "Emulation.setScriptExecutionDisabled",
                json!({ "value": true }),
            )?;
            b.tell(
                &page,
                "Emulation.setEmulatedMedia",
                json!({ "media": "screen" }),
            )?;
            let all = json!({ "patterns": [{ "urlPattern": "*" }] });
            b.tell(&page, "Fetch.enable", all)?;
            let mut d = Bench {
                page,
                doc: next,
                again: false,
                step: Step::Load,
                id: 0,
                how: Value::Null,
            };
            d.load(&mut b, batch)?;
            next += 1;
            benches.push(d);
        }
        while benches.iter().any(|d| d.step != Step::Done) {
            let mut m = b.wait(t!("页面输出"), |m| Some(m.take()))?;
            let Some(d) = m["sessionId"]
                .as_str()
                .and_then(|s| benches.iter_mut().find(|d| d.page == s))
            else {
                continue;
            };
            match m["method"].as_str() {
                Some("Fetch.requestPaused") => {
                    let id = &m["params"]["requestId"];
                    let what = m["params"]["request"]["url"].as_str().unwrap_or("");
                    let picture = m["params"]["resourceType"] == json!("Image");
                    match batch.serve(what, picture) {
                        Some((body, kind)) => {
                            let body = base64::engine::general_purpose::STANDARD.encode(body);
                            let answer = json!({
                                "requestId": id, "responseCode": 200, "body": body,
                                "responseHeaders": [
                                    { "name": "Content-Type", "value": kind },
                                    { "name": "Cache-Control", "value": "max-age=3600" },
                                ],
                            });
                            b.tell(&d.page, "Fetch.fulfillRequest", answer)?;
                        }
                        None => {
                            let answer = json!({ "requestId": id, "errorReason": "Failed" });
                            b.tell(&d.page, "Fetch.failRequest", answer)?;
                        }
                    }
                }
                Some("Page.loadEventFired") if d.step == Step::Load => {
                    d.run(&mut b, batch.look(d.doc), Step::Look)?;
                }
                Some("Inspector.targetCrashed") => return Err(failed(t!("浏览器出错"))),
                Some(_) => {}
                None if m["id"] == json!(d.id) => {
                    if let Some(e) = m.get("error") {
                        return Err(failed(&e["message"]));
                    }
                    // 有进展就接着等。
                    b.until = Instant::now() + PATIENCE;
                    let r = m["result"].take();
                    // 字母换不成，照原来的印。
                    if matches!(d.step, Step::Ask | Step::Mend) {
                        let js = accents::answer(&r["result"]["value"]);
                        if let (Step::Ask, Some(js)) = (d.step, js) {
                            d.run(&mut b, js, Step::Mend)?;
                        } else {
                            d.id = b.tell(&d.page, "Page.printToPDF", d.how.take())?;
                            d.step = Step::Print;
                        }
                        continue;
                    }
                    if let Some(e) = r.get("exceptionDetails") {
                        return Err(failed(&e["exception"]["description"]));
                    }
                    let paper = match d.step {
                        Step::Look => batch.paper(d.doc, &r["result"]["value"]),
                        Step::Print => {
                            done[d.doc] = Some(bytes_of(&r)?);
                            Paper::Blank
                        }
                        _ => continue,
                    };
                    match paper {
                        Paper::Print(how) => {
                            d.how = how;
                            d.run(&mut b, accents::ask(), Step::Ask)?;
                        }
                        Paper::Again if !d.again => {
                            d.again = true;
                            d.load(&mut b, batch)?;
                        }
                        _ if next < n => {
                            (d.doc, d.again) = (next, false);
                            next += 1;
                            d.load(&mut b, batch)?;
                        }
                        _ => d.step = Step::Done,
                    }
                }
                None => {}
            }
        }
        Ok(done)
    }
}

impl Bench {
    fn load(&mut self, b: &mut Browser, batch: &dyn Batch) -> Result<()> {
        let to = json!({ "url": batch.address(self.doc, self.again) });
        b.tell(&self.page, "Page.navigate", to)?;
        self.step = Step::Load;
        self.id = 0;
        Ok(())
    }

    /// 在这一页里跑脚本，等它的回答时算做到了 `step`。
    fn run(&mut self, b: &mut Browser, js: String, step: Step) -> Result<()> {
        let ask = json!({ "expression": js, "awaitPromise": true, "returnByValue": true });
        self.id = b.tell(&self.page, "Runtime.evaluate", ask)?;
        self.step = step;
        Ok(())
    }
}

fn bytes_of(pdf: &Value) -> Result<Vec<u8>> {
    let data = pdf["data"].as_str().ok_or_else(|| failed(t!("没有内容")))?;
    base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(failed)
}

/// `scripts`：网页里的脚本跑不跑。
fn print(exe: &Path, site: Site, scripts: bool) -> Result<Printed> {
    let mut b = Browser::start(exe).map_err(failed)?;
    b.blank()?;
    if !scripts {
        let off = json!({ "value": true });
        b.ask("Emulation.setScriptExecutionDisabled", off)?;
    }
    let page = site.address();
    let told = site.told().map(str::to_owned);
    b.site = Some(site);
    b.ask(
        "Fetch.enable",
        json!({ "patterns": [{ "urlPattern": "*" }] }),
    )?;
    // 照屏幕上的样子，不用网页给打印机准备的那一套。
    b.ask("Emulation.setEmulatedMedia", json!({ "media": "screen" }))?;
    let size = json!({
        "width": WIDTH as u32, "height": (WIDTH * TALL) as u32, "deviceScaleFactor": 1, "mobile": false,
    });
    b.ask("Emulation.setDeviceMetricsOverride", size)?;
    b.ask("Browser.setDownloadBehavior", json!({ "behavior": "deny" }))
        .ok();
    b.past.clear();
    let went = b.ask("Page.navigate", json!({ "url": page }))?;
    if let Some(e) = went["errorText"].as_str() {
        return Err(failed(e));
    }
    b.event("Page.loadEventFired")?;
    // 单文件网页（MHTML）里脚本一律不跑，也就没有计时器可等，所以在这边等。
    let mut seen = Value::Null;
    for i in 0..13 {
        if i > 0 {
            std::thread::sleep(SETTLE);
        }
        seen = b.ask(
            "Runtime.evaluate",
            json!({ "expression": LOOK, "returnByValue": true }),
        )?;
        if seen["result"]["value"][if i == 0 { 4 } else { 3 }] == json!(1) {
            break;
        }
    }
    let coding = match told {
        Some(t) if t.is_empty() => {
            let ask = json!({ "expression": "document.characterSet", "returnByValue": true });
            let r = b.ask("Runtime.evaluate", ask)?;
            r["result"]["value"].as_str().map(str::to_owned)
        }
        t => t,
    };
    b.mend()?;
    let seen = &seen["result"]["value"];
    let wide = seen[0].as_f64().unwrap_or(WIDTH).clamp(WIDTH, WIDEST);
    // 白底的网页上下留一点边；有底色的铺满，免得露出白条。
    let edge = if seen[1] == json!(1) { 0.0 } else { 0.35 };
    // 只有一小段的网页，纸也短一些。
    let long = seen[2].as_f64().unwrap_or(f64::MAX) + edge * 2.0 * 96.0 + 24.0;
    let tall = if wide > WIDTH {
        wide * TALL
    } else {
        long.clamp(WIDTH * 0.62, WIDTH * TALL)
    };
    let pdf = b.ask(
        "Page.printToPDF",
        json!({
            "printBackground": true,
            "paperWidth": wide / 96.0,
            "paperHeight": tall / 96.0,
            "marginTop": edge, "marginBottom": edge, "marginLeft": 0, "marginRight": 0,
            "generateDocumentOutline": true,
            "generateTaggedPDF": true,
        }),
    )?;
    Ok(Printed {
        pdf: bytes_of(&pdf)?,
        coding,
        lost: b.site.as_ref().map_or(0, Site::lost),
    })
}

#[cfg(test)]
mod tests {
    use specular_core::CancelToken;

    use super::*;

    type Open = fn(&Arc<Source>) -> Option<Result<Arc<dyn Session>>>;

    fn read(path: &Path, open: Open) -> String {
        let source = Arc::new(Source::open(path).unwrap());
        let page = open(&source).unwrap().unwrap();
        let text = page.page_text(&CancelToken::new()).unwrap().unwrap();
        text.chars.iter().collect()
    }

    #[test]
    fn pages_read_nothing_else_on_this_computer() {
        if find().is_none() {
            return;
        }
        let dir = Scratch::new().unwrap();
        let at = |n: &str| dir.dir.join(n);
        for d in ["page", "other"] {
            std::fs::create_dir(at(d)).unwrap();
        }
        std::fs::write(at("other/secret.txt"), "SECRET").unwrap();
        std::fs::write(at("page/a.css"), "#css::after { content: 'STYLED' }").unwrap();
        std::fs::write(at("page/f.html"), "<p>FRAMED").unwrap();
        std::fs::write(
            at("page/a.svg"),
            "<svg xmlns='http://www.w3.org/2000/svg' width='7' height='7'/>",
        )
        .unwrap();
        let full = file_url(&at("other/secret.txt"));
        let html = format!(
            r#"<!doctype html><link rel=stylesheet href=a.css>
<p id=css></p><p id=picture></p><p id=a></p><p id=b></p><iframe src=f.html></iframe>
<img src=a.svg onload="picture.textContent = 'WIDE' + this.naturalWidth">
<script>
for (const [id, url] of [["a", "{full}"], ["b", "../other/secret.txt"]]) {{
    let s;
    try {{
        const x = new XMLHttpRequest();
        x.open("GET", url, false);
        x.send();
        s = "GOT " + x.responseText;
    }} catch (e) {{ s = "REFUSED"; }}
    document.getElementById(id).textContent = s;
}}
</script>"#
        );
        std::fs::write(at("page/1.html"), &html).unwrap();
        let seen = read(&at("page/1.html"), open);
        assert!(!seen.contains("SECRET"), "{seen}");
        assert_eq!(seen.matches("REFUSED").count(), 2, "{seen}");
        for there in ["STYLED", "WIDE7", "FRAMED"] {
            assert!(seen.contains(there), "没有 {there}：{seen}");
        }
        // 其实是网页的 .doc：样子照旧，脚本不跑。
        std::fs::write(at("page/2.doc"), &html).unwrap();
        let seen = read(&at("page/2.doc"), open_disguised);
        assert!(seen.contains("STYLED"), "{seen}");
        for gone in ["SECRET", "REFUSED", "GOT"] {
            assert!(!seen.contains(gone), "{seen}");
        }
    }

    fn file_url(path: &Path) -> String {
        format!("file:///{}", path.to_string_lossy().replace('\\', "/"))
    }
}
