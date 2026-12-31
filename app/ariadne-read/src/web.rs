//! 网页：让 Windows 自带的 Edge 在后台排好版，印成 PDF 再显示。
//!
//! 没有窗口、断网、资料夹在临时目录里用完就删，不碰用户自己的 Edge。
//! 网页里引用的联网图片因此不会加载，但也不会有人知道文件被打开过。
//! 网页旁边的图片和样式由 [`site`](crate::site) 递过去，网页读不到这台电脑上别的文件。

use std::ffi::OsString;
use std::io::{BufRead, BufReader, PipeReader, PipeWriter, Write, pipe};
use std::ops::Range;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use base64::Engine;
use serde_json::{Value, json};
use specular_core::Source;
use specular_decode::page_text::Area;
use specular_decode::{DecodeError, Result, Session};
use specular_textdoc::tex::Tex;

use crate::accents;
use crate::aside;
use crate::coding;
use crate::remarks;
use crate::scratch::{Scratch, closing};
use crate::site::{self, Kind, Lost, PART, Site};

/// 整个过程最多等多久。
const PATIENCE: Duration = Duration::from_secs(20);
/// 印一份网页最多等多久：几万行的表格要十来秒。
const PRINTING: Duration = Duration::from_secs(120);
/// 网页装完以后，动画、计时器最多等它们这么久。
const SETTLE: Duration = Duration::from_millis(2500);
/// 浏览器这么久没有一点回音，就当网页自己的脚本停不下来了，把它停掉。
const STUCK: Duration = Duration::from_secs(5);
/// 赶在网页自己的脚本前面跑的。
const AHEAD: &str = include_str!("web/ahead.js");
/// 网页还有没有在变：字体装好了没有、有没有动静、有没有脚本、整页多高。
const STILL: &str = include_str!("web/still.js");
const SEEN: &str = include_str!("web/seen.js");
/// 把页内滚动的、折叠的摊开，数一数标题和音视频。
const UNFOLD: &str = include_str!("web/unfold.js");
/// 找出要靠网上的程序来排的公式，换成排好的。
const FORMULAS: &str = include_str!("web/formulas.js");
/// 量一量网页：宽、是不是有底色、内容到哪儿为止。
const LOOK: &str = r"(() => {
    const e = document.documentElement, b = document.body || e;
    const r = document.createRange();
    r.selectNodeContents(b);
    const low = x => x.getBoundingClientRect().bottom;
    const end = Math.max(low(r), ...[...b.children].slice(0, 999).map(low));
    const back = [e, b].map(x => getComputedStyle(x)).some(s =>
        s.backgroundImage != 'none' || !/^(rgba\(0, 0, 0, 0\)|rgb\(255, 255, 255\)|transparent)$/.test(s.backgroundColor));
    return [Math.max(e.scrollWidth, b.scrollWidth), back ? 1 : 0, end];
})()";
/// 给浏览器的一样东西最多多大：一句话超过一百兆，它就退出了。
pub const MOST: usize = PART * 2;
/// 网页（连同写在里面的图片）再长，印成一份 PDF 太费内存，浏览器常常印不出来。
const AT_ONCE: usize = 300 << 20;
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
    lost: Lost,
    /// 几个公式排不了。
    unset: usize,
    /// 网页里有几段音频、视频。
    media: u64,
    /// 有几处要点一下才显示：没选中的标签页、轮播。
    folded: u64,
    /// 各级标题：在 PDF 里叫什么、第几级、写的是什么。
    heads: Vec<(String, u32, String)>,
    /// 写没写哪里是标题、图片的替代文字。
    tagged: bool,
}

impl Printed {
    /// 要告诉用户的几件事。
    fn told(&self) -> Vec<String> {
        let mut told = Vec::new();
        if self.lost.pictures > 0 {
            told.push(tf!(
                "{n} 个图片或样式文件未加载（文件不存在，或需要连接网络）",
                n = self.lost.pictures
            ));
        }
        if self.lost.others > 0 {
            told.push(tf!(
                "{n} 个脚本、内嵌网页或数据文件未加载，部分内容可能缺失",
                n = self.lost.others
            ));
        }
        if self.unset > 0 {
            told.push(tf!(
                "{n} 个公式包含不支持的命令，按原文显示",
                n = self.unset
            ));
        }
        if self.media > 0 {
            told.push(t!("不支持播放文档中的视频和音频").to_owned());
        }
        if self.folded > 0 {
            told.push(tf!(
                "{n} 处内容在网页中处于隐藏状态（例如未选中的标签页），未显示",
                n = self.folded
            ));
        }
        told
    }

    fn show(self, source: &Source) -> Result<Arc<dyn Session>> {
        let name = source.path().with_extension("pdf");
        let told = self.told();
        let pdf = Arc::new(Source::from_vec(name, self.pdf));
        remarks::put(&pdf, told);
        if let Some(name) = self.coding {
            coding::note(&pdf, source, &name);
        }
        printed(&pdf, self.tagged);
        crate::book::titled(pdf, &self.heads)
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

/// 打开换成了单文件网页的几页，一页接一页。
pub fn open_saved(source: &Arc<Source>, pages: &[Vec<u8>]) -> Result<Arc<dyn Session>> {
    let none = || crate::told(t!("排版需要 Microsoft Edge，但未在此计算机上找到"));
    let browser = find().ok_or_else(none)?;
    if let [one] = pages {
        return packed(&browser, one, false)?.show(source);
    }
    let mut told: Vec<String> = Vec::new();
    let mut pdfs = Vec::new();
    for p in pages {
        let mut own = packed(&browser, p, false)?;
        pdfs.push(std::mem::take(&mut own.pdf));
        let more = own.told();
        told.extend(
            more.into_iter()
                .filter(|t| !told.contains(t))
                .collect::<Vec<_>>(),
        );
    }
    let links = Vec::new();
    let s = crate::chain::open(source, Parts { pdfs, links })?;
    remarks::put(s.source(), told);
    Ok(s)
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
    /// 它说的话；空的（`null`）是它已经走了。
    from: Receiver<Value>,
    door: Sender<Value>,
    next: u32,
    page: Option<String>,
    until: Instant,
    past: Vec<String>,
    /// 正在开的网页要的东西找它拿。
    site: Option<Site>,
    /// 网页自己的脚本停不下来时把它停掉：上一次有回音是什么时候，停过几次。
    guard: Option<(Instant, u32)>,
    _dir: Scratch,
}

impl Browser {
    fn start(exe: &Path) -> std::io::Result<Browser> {
        Browser::start_with(exe, &["--mute-audio"])
    }

    /// 放动画用的：开着一页，能出声（`silent` 时不出）。
    pub fn stage(silent: bool) -> Result<Browser> {
        let exe = find().ok_or_else(|| failed(t!("无法启动浏览器")))?;
        // 声音的钟得走着：动画跟着自己的声音走，不许自动出声时它停在第一帧。
        let mut more = vec![
            "--autoplay-policy=no-user-gesture-required",
            "--force_high_performance_gpu",
        ];
        if silent {
            more.push("--mute-audio");
        }
        let mut b = Browser::start_with(&exe, &more).map_err(failed)?;
        b.blank()?;
        Ok(b)
    }

    fn start_with(exe: &Path, more: &[&str]) -> std::io::Result<Browser> {
        if closing() {
            return Err(std::io::Error::other("closing"));
        }
        let mut dir = Scratch::new()?;
        let (theirs_in, to) = pipe()?;
        let (from, theirs_out) = pipe()?;
        let mut data = OsString::from("--user-data-dir=");
        data.push(&dir.dir);
        let pipes = format!(
            "--remote-debugging-io-pipes={},{}",
            theirs_in.as_raw_handle() as usize,
            theirs_out.as_raw_handle() as usize
        );
        let mut args: Vec<OsString> = [
            "--headless=new",
            "--remote-debugging-pipe",
            &pipes,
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
            // 几页同时排，看不见的那几页平常排在别的程序后头：电脑一忙，它们就再也轮不到了。
            "--disable-renderer-backgrounding",
            "--no-first-run",
            "--no-default-browser-check",
            "--no-pings",
            "--hide-scrollbars",
        ]
        .iter()
        .chain(more)
        .map(OsString::from)
        .collect();
        // 网页没写语言时用哪国的字形。
        args.push(format!("--lang={}", crate::home::home().tag).into());
        args.push(data);
        args.push("about:blank".into());
        // 它自己的临时文件也放进来，一起删。
        let temp = dir.dir.join("temp");
        let env = [("TEMP", temp.as_os_str()), ("TMP", temp.as_os_str())];
        let child = aside::start(exe, &args, &env, &[&theirs_in, &theirs_out])?;
        drop((theirs_in, theirs_out));
        dir.lodge(child, None);
        let (door, told) = channel();
        listen(from, door.clone());
        Ok(Browser {
            to,
            from: told,
            door,
            next: 0,
            page: None,
            until: Instant::now() + PATIENCE,
            past: Vec::new(),
            site: None,
            guard: None,
            _dir: dir,
        })
    }

    fn wait(&mut self, what: &str, take: impl Fn(&mut Value) -> Option<Value>) -> Result<Value> {
        loop {
            let left = self.until.saturating_duration_since(Instant::now());
            let mut m = match self.next(left.min(Duration::from_millis(100))) {
                Ok(m) => m,
                Err(RecvTimeoutError::Timeout) if !left.is_zero() && !closing() => {
                    self.unstick()?;
                    continue;
                }
                Err(_) => return Err(failed(tf!("等待浏览器响应超时（{what}）", what))),
            };
            if let Some(g) = &mut self.guard {
                g.0 = Instant::now();
            }
            // 网页弹出来的框没有人去点，替它点“确定”。
            if m["method"] == json!("Page.javascriptDialogOpening") {
                let words = &m["params"]["defaultPrompt"];
                let answer = json!({ "accept": true, "promptText": words.as_str().unwrap_or("") });
                self.send("Page.handleJavaScriptDialog", answer)?;
                continue;
            }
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

    /// 它说的下一句话。
    pub fn next(&self, most: Duration) -> std::result::Result<Value, RecvTimeoutError> {
        match self.from.recv_timeout(most) {
            Ok(Value::Null) => Err(RecvTimeoutError::Disconnected),
            m => m,
        }
    }

    /// 从别的线程往 [`next`](Browser::next) 那里插话。
    pub fn door(&self) -> Sender<Value> {
        self.door.clone()
    }

    /// 太久没有回音：停掉网页里正在跑的脚本；停过还这样，网页的脚本就都不要了。
    fn unstick(&mut self) -> Result<()> {
        let Some((heard, times)) = self.guard else {
            return Ok(());
        };
        if heard.elapsed() < STUCK || times > 4 {
            return Ok(());
        }
        self.guard = Some((Instant::now(), times + 1));
        self.send("Runtime.terminateExecution", json!({}))?;
        if times > 0 {
            let off = json!({ "value": true });
            self.send("Emulation.setScriptExecutionDisabled", off)?;
        }
        Ok(())
    }

    /// 在网页里跑一段，返回它的结果；出错的当作没有结果。
    fn run(&mut self, js: &str) -> Result<Value> {
        let ask = json!({ "expression": js, "awaitPromise": true, "returnByValue": true });
        match self.ask("Runtime.evaluate", ask) {
            Ok(mut r) => Ok(r["result"]["value"].take()),
            // 停掉网页脚本的时候，这一段也跟着停了。
            Err(_) if self.stopped() => Ok(Value::Null),
            Err(e) => Err(e),
        }
    }

    /// 网页的脚本是不是被停掉过。
    fn stopped(&self) -> bool {
        self.guard.is_some_and(|g| g.1 > 0)
    }

    /// 等网页安静下来，最多等 `most`。返回 [`STILL`] 看到的。
    fn settle(&mut self, most: Duration) -> Result<Value> {
        let start = Instant::now();
        loop {
            let seen = self.run(STILL)?;
            let done = seen[0] == json!(1) && seen[1] != json!(1);
            if done || start.elapsed() > most {
                return Ok(seen);
            }
            std::thread::sleep(Duration::from_millis(60));
        }
    }

    fn window(&mut self, height: u32) -> Result<()> {
        let size = json!({
            "width": WIDTH as u32, "height": height, "deviceScaleFactor": 1, "mobile": false,
        });
        self.ask("Emulation.setDeviceMetricsOverride", size)
            .map(drop)
    }

    pub fn send(&mut self, method: &str, params: Value) -> Result<u32> {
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

    pub fn ask(&mut self, method: &str, params: Value) -> Result<Value> {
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

    /// 把排好的网页照它自己定的纸张印出来，`some` 是只印哪几页，从 0 数。
    fn sheets(&mut self, tagged: bool, some: Option<&Range<usize>>) -> Result<Vec<u8>> {
        self.until = Instant::now() + PRINTING;
        let some = some.map_or(String::new(), |r| format!("{}-{}", r.start + 1, r.end));
        self.paper(json!({
            "printBackground": true, "preferCSSPageSize": true, "pageRanges": some,
            "marginTop": 0, "marginBottom": 0, "marginLeft": 0, "marginRight": 0,
            "generateTaggedPDF": tagged,
        }))
    }

    /// 印成 PDF，分几段拿回来：图片多的有几百兆。
    fn paper(&mut self, mut how: Value) -> Result<Vec<u8>> {
        how["transferMode"] = json!("ReturnAsStream");
        let made = self.ask("Page.printToPDF", how)?;
        let handle = &made["stream"];
        let mut out = Vec::new();
        loop {
            let r = self.ask("IO.read", json!({ "handle": handle, "size": PART / 2 }))?;
            let data = r["data"].as_str().unwrap_or("");
            if r["base64Encoded"] == json!(true) {
                let data = base64::engine::general_purpose::STANDARD.decode(data);
                out.extend(data.map_err(failed)?);
            } else {
                out.extend(data.bytes());
            }
            if r["eof"] == json!(true) {
                break;
            }
        }
        self.send("IO.close", json!({ "handle": handle }))?;
        if out.is_empty() {
            return Err(failed(t!("没有内容")));
        }
        Ok(out)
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

fn listen(from: PipeReader, tx: Sender<Value>) {
    specular_thread::spawn("ariadne-web", move || {
        let mut from = BufReader::with_capacity(1 << 16, from);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            if !matches!(from.read_until(0, &mut buf), Ok(n) if n > 0) {
                let _ = tx.send(Value::Null);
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
        let (mut b, seen) = self.laid(html)?;
        Ok((b.sheets(tagged, None)?, seen))
    }

    /// 同上，图片太多、一次印不出来的分几份印。网页里一页是一个 `.page` 或者 `.sheet`。
    pub fn typeset_all(self, html: &str, tagged: bool) -> Result<(Parts, Value)> {
        self.typeset_by(html, tagged, AT_ONCE)
    }

    fn typeset_by(self, html: &str, tagged: bool, at_once: usize) -> Result<(Parts, Value)> {
        let (mut b, seen) = self.laid(html)?;
        if html.len() <= at_once {
            let whole = b.sheets(tagged, None);
            if whole.is_ok() || html.len() <= PART {
                let pdfs = vec![whole?];
                return Ok((
                    Parts {
                        pdfs,
                        ..Parts::default()
                    },
                    seen,
                ));
            }
        }
        let count = "document.querySelectorAll('.page,.sheet').length";
        let pages = b.run(count)?.as_u64().unwrap_or(0) as usize;
        // 指到别的一份里的，印出来就断了。
        let links = b.run(LINKS).unwrap_or_default();
        let links = links.as_array().into_iter().flatten().filter_map(cross);
        let links = links.collect();
        let many = html.len().div_ceil(at_once / 2).max(2);
        let step = pages.div_ceil(many).max(1);
        // 倒着放，先拿到的是最前面的。
        let mut left: Vec<_> = (0..pages)
            .step_by(step)
            .map(|from| from..(from + step).min(pages))
            .rev()
            .collect();
        let mut out = Vec::new();
        while let Some(some) = left.pop() {
            match b.sheets(tagged, Some(&some)) {
                Ok(pdf) => out.push(pdf),
                Err(_) if some.len() > 1 && !closing() => {
                    let middle = some.start + some.len() / 2;
                    left.extend([middle..some.end, some.start..middle]);
                }
                Err(e) => return Err(e),
            }
        }
        if out.is_empty() {
            return Err(failed(t!("没有内容")));
        }
        Ok((Parts { pdfs: out, links }, seen))
    }

    /// 只要 `lay()` 的结果，不印。
    pub fn reckon(self, html: &str) -> Result<Value> {
        Ok(self.laid(html)?.1)
    }

    fn laid(self, html: &str) -> Result<(Browser, Value)> {
        let mut b = self.0.join().map_err(|_| failed(t!("无法启动浏览器")))??;
        b.until = Instant::now() + PATIENCE * 3;
        if html.len() <= PART {
            let tree = b.ask("Page.getFrameTree", json!({}))?;
            let frame = &tree["frameTree"]["frame"]["id"];
            b.ask(
                "Page.setDocumentContent",
                json!({ "frameId": frame, "html": html }),
            )?;
        } else {
            let mut write = |js: String| b.ask("Runtime.evaluate", json!({ "expression": js }));
            write("document.open()".into())?;
            for part in site::parts(html) {
                write(format!("document.write({})", json!(part)))?;
            }
            write("document.close()".into())?;
        }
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
        let seen = seen["result"]["value"].clone();
        Ok((b, seen))
    }
}

/// 印好的一份或者几份。
#[derive(Default)]
pub struct Parts {
    pub pdfs: Vec<Vec<u8>>,
    /// 几份的时候才有：文档里指到自己别处的链接，从哪一页的哪一块，到哪一页的哪个高度
    /// （千分之几）。页数从头数起。
    pub links: Vec<(u32, Area, u32, u16)>,
}

const LINKS: &str = include_str!("web/links.js");

fn cross(l: &Value) -> Option<(u32, Area, u32, u16)> {
    let n = |i: usize| l[i].as_f64();
    let area = [n(1)?, n(2)?, n(3)?, n(4)?].map(|v| v.clamp(0.0, 1.0) as f32);
    let down = (n(6)?.clamp(0.0, 1.0) * 1000.0) as u16;
    Some((l[0].as_u64()? as u32, area, l[5].as_u64()? as u32, down))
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
    /// 网址里是什么：内容和类型，不能大过 [`MOST`]。`picture`：是当图片要的。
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
    /// 开的已经是这一份：在这以前说的装好了，是上一份或者空白页的。
    here: bool,
    /// 正文都到了。
    ready: bool,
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
/// 正文到齐了，最多再等这么久。
const QUIET: Duration = Duration::from_secs(4);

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
        let mut asked = Vec::new();
        for page in &pages {
            for (what, how) in [
                ("Page.enable", json!({})),
                (
                    "Emulation.setScriptExecutionDisabled",
                    json!({ "value": true }),
                ),
                ("Emulation.setEmulatedMedia", json!({ "media": "screen" })),
                (
                    "Fetch.enable",
                    json!({ "patterns": [{ "urlPattern": "*" }] }),
                ),
            ] {
                asked.push(json!(b.tell(page, what, how)?));
            }
        }
        // 都答应了再打开东西：电脑忙的时候，网页会赶在这之前装好，就收不到它装好的消息了。
        while !asked.is_empty() {
            let id = b.wait(t!("页面输出"), |m| m.get("id").cloned())?;
            asked.retain(|a| *a != id);
        }
        let mut done: Vec<Option<Vec<u8>>> = vec![None; n];
        let mut next = 0;
        let mut benches = Vec::new();
        for page in pages {
            let mut d = Bench {
                page,
                doc: next,
                again: false,
                step: Step::Load,
                here: false,
                ready: false,
                id: 0,
                how: Value::Null,
            };
            d.load(&mut b, batch)?;
            next += 1;
            benches.push(d);
        }
        let mut heard = Instant::now();
        while benches.iter().any(|d| d.step != Step::Done) {
            // 正文都到了、却一直不说装好了：几页同时要一样没有的东西时，它会忘了说。
            let quiet = |d: &Bench| d.step == Step::Load && d.ready;
            let end = heard + PATIENCE;
            let soon = Instant::now() + QUIET;
            let some = benches.iter().any(quiet) && soon < end;
            b.until = if some { soon } else { end };
            let mut m = match b.wait(t!("页面输出"), |m| Some(m.take())) {
                Ok(m) => m,
                Err(_) if some && !closing() => {
                    for d in benches.iter_mut().filter(|d| quiet(d)) {
                        d.run(&mut b, batch.look(d.doc), Step::Look)?;
                    }
                    continue;
                }
                Err(e) => return Err(e),
            };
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
                    // 没有的样式表当作空的。
                    let style = m["params"]["resourceType"] == json!("Stylesheet");
                    let empty = || style.then(|| (Vec::new(), "text/css".to_owned()));
                    match batch.serve(what, picture).or_else(empty) {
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
                Some("Page.frameNavigated") if m["params"]["frame"]["parentId"].is_null() => {
                    d.here = true;
                }
                Some("Page.loadEventFired") if d.step == Step::Load && d.here => {
                    d.run(&mut b, batch.look(d.doc), Step::Look)?;
                }
                Some("Page.domContentEventFired") => d.ready = d.here,
                Some("Inspector.targetCrashed") => return Err(failed(t!("浏览器出错"))),
                Some(_) => {}
                None if m["id"] == json!(d.id) => {
                    if let Some(e) = m.get("error") {
                        return Err(failed(&e["message"]));
                    }
                    // 有进展就接着等。
                    heard = Instant::now();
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
        self.here = false;
        self.ready = false;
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

/// 要从网上拿 MathJax、KaTeX 来排的公式，自己排好放进去。返回有几个排不了，按原文留着。
fn formulas(b: &mut Browser) -> Result<usize> {
    b.run(&format!("{FORMULAS}0"))?;
    let all = b.run("formulas()")?;
    let all = all.as_array().map_or(&[][..], Vec::as_slice);
    let mut tex = Tex::default();
    let set = |f: &Value| tex.convert(f[0].as_str()?, f[1] == json!(true));
    let done: Vec<Option<String>> = all.iter().map(set).collect();
    let unset = done.iter().filter(|d| d.is_none()).count();
    if unset < done.len() {
        let done = json!(done).to_string();
        // 几兆的公式没有见过；真有，照原文显示。
        if done.len() > MOST {
            return Ok(all.len());
        }
        b.run(&format!("formulas({done})"))?;
    }
    if unset == 0
        && let Some(site) = &b.site
    {
        site.forget(|url| {
            let url = url.to_ascii_lowercase();
            url.contains("mathjax") || url.contains("katex")
        });
    }
    Ok(unset)
}

/// `scripts`：网页里的脚本跑不跑。
fn print(exe: &Path, site: Site, scripts: bool) -> Result<Printed> {
    let mut b = Browser::start(exe).map_err(failed)?;
    b.blank()?;
    let site = if scripts { site } else { site.quiet() };
    if scripts || site.large() {
        let ahead = json!({ "source": AHEAD });
        b.ask("Page.addScriptToEvaluateOnNewDocument", ahead)?;
    } else {
        let off = json!({ "value": true });
        b.ask("Emulation.setScriptExecutionDisabled", off)?;
    }
    let page = site.address();
    // 单文件网页里的脚本从来不跑，也就不会回话。
    let alive = scripts && !site.packed();
    let told = site.told().map(str::to_owned);
    let main = b.ask("Page.getFrameTree", json!({}))?["frameTree"]["frame"]["id"].clone();
    b.site = Some(site.within(main.as_str().unwrap_or("")));
    b.ask(
        "Fetch.enable",
        json!({ "patterns": [{ "urlPattern": "*" }] }),
    )?;
    // 照屏幕上的样子，不用网页给打印机准备的那一套。
    b.ask("Emulation.setEmulatedMedia", json!({ "media": "screen" }))?;
    let window = (WIDTH * TALL) as u32;
    b.window(window)?;
    b.ask("Browser.setDownloadBehavior", json!({ "behavior": "deny" }))
        .ok();
    b.past.clear();
    b.guard = Some((Instant::now(), 0));
    b.until = Instant::now() + PATIENCE * 2;
    let went = b.ask("Page.navigate", json!({ "url": page }))?;
    if let Some(e) = went["errorText"].as_str() {
        return Err(failed(e));
    }
    b.event("Page.loadEventFired")?;
    b.until = Instant::now() + PATIENCE * 2;
    // 单文件网页（MHTML）里脚本一律不跑，也就没有计时器可等，所以在这边等。
    let seen = b.settle(SETTLE)?;
    let high = seen[3].as_f64().unwrap_or(0.0);
    if alive && seen[2] == json!(1) && high > f64::from(window) && !b.stopped() {
        // 滚动到才出现的内容：把窗口拉到整页那么高，让它们都出来。
        b.run(SEEN)?;
        b.window(high.min(30_000.0) as u32)?;
        b.run(SEEN)?;
        b.settle(SETTLE / 2)?;
        b.window(window)?;
        b.run(SEEN)?;
        b.settle(SETTLE / 2)?;
    }
    let coding = match told {
        Some(t) if t.is_empty() => {
            let name = b.run("document.characterSet")?;
            name.as_str().map(str::to_owned)
        }
        t => t,
    };
    // 从这里起跑的都是自己的，慢也要等它做完。
    b.guard = None;
    let unset = formulas(&mut b)?;
    b.mend()?;
    let inside = b.run(UNFOLD)?;
    let heads = inside["heads"].as_array().into_iter().flatten();
    let heads: Vec<_> = heads
        .filter_map(|h| {
            Some((
                h[0].as_str()?.to_owned(),
                h[1].as_u64()? as u32,
                h[2].as_str()?.to_owned(),
            ))
        })
        .collect();
    let seen = b.run(LOOK)?;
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
    let mut how = json!({
        "printBackground": true,
        "paperWidth": wide / 96.0,
        "paperHeight": tall / 96.0,
        "marginTop": edge, "marginBottom": edge, "marginLeft": 0, "marginRight": 0,
        "generateTaggedPDF": tagged(),
    });
    b.until = Instant::now() + PRINTING;
    let mut tagged = tagged();
    let mut pdf = b.paper(how.clone());
    if tagged && pdf.is_err() {
        // 几万行的表格，写不下哪里是什么。
        tagged = false;
        how["generateTaggedPDF"] = json!(false);
        b.until = Instant::now() + PRINTING;
        pdf = b.paper(how);
    }
    Ok(Printed {
        pdf: pdf?,
        coding,
        lost: b.site.as_ref().map_or_else(Lost::default, Site::lost),
        unset,
        media: inside["media"].as_u64().unwrap_or(0),
        folded: inside["folded"].as_u64().unwrap_or(0),
        heads,
        tagged,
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

    /// 资源管理器里标题含 `title` 的标签页窗口有几个。
    #[allow(unsafe_code)]
    fn left_in_explorer(title: &str) -> usize {
        use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, InternalGetWindowText};
        use windows::core::w;
        let class = w!("Windows.Internal.Shell.TabProxyWindow");
        let (mut last, mut n) = (None, 0);
        // SAFETY: 类名是以 0 结尾的常量；只是接着上一个往下找，上一个没了就停。
        while let Ok(h) = unsafe { FindWindowExW(None, last, class, None) } {
            let mut text = [0_u16; 256];
            // SAFETY: 只往 `text` 里写，不给那个窗口发消息。
            let len = unsafe { InternalGetWindowText(h, &mut text) };
            let text = String::from_utf16_lossy(&text[..len.max(0) as usize]);
            n += usize::from(text.contains(title));
            last = Some(h);
        }
        n
    }

    /// 见 [`aside`]：留下的窗口要到重新登录才会没，攒多了整台电脑都卡。
    #[test]
    fn pages_leave_no_window_in_explorer() {
        let Some(exe) = find() else { return };
        let title = format!("ariadne-page-{}", std::process::id());
        let mut b = Browser::start(&exe).unwrap();
        b.blank().unwrap();
        let url = format!("data:text/html,<title>{title}</title>");
        b.ask("Page.navigate", json!({ "url": url })).unwrap();
        b.event("Page.loadEventFired").unwrap();
        let shown = json!({ "expression": "document.title" });
        let shown = b.ask("Runtime.evaluate", shown).unwrap();
        assert_eq!(shown["result"]["value"], json!(title));
        // 资源管理器要一两秒才建好它。
        std::thread::sleep(Duration::from_secs(4));
        assert_eq!(left_in_explorer(&title), 0);
    }

    /// 一句话装不下的网页，分几段交过去。
    #[test]
    fn links_lead_from_part_to_part() {
        use specular_decode::page_text::LinkTarget;
        let Some(setter) = typesetter() else {
            return;
        };
        let page = |n: usize, body: &str| {
            format!(
                "<div class=page style='width:200pt;height:100pt'><p id=p{n}>{n}</p>{body}</div>"
            )
        };
        let html = format!(
            "<!DOCTYPE html><style>@page{{size:200pt 100pt;margin:0}}*{{margin:0}}\
             .page{{break-after:page;position:relative;overflow:hidden}}\
             a{{position:absolute;left:50pt;top:25pt;width:50pt;height:25pt;background:red}}</style>\
             <script>function lay(){{return 1}}</script>{}{}{}{}",
            page(1, "<a href='#p2'>2</a>"),
            page(2, "<a href='#p4'>4</a>"),
            page(3, "<b id='mid' style='position:absolute;top:50pt'>x</b>"),
            page(4, "<a href='#mid'>3</a>"),
        );
        let (made, _) = setter.typeset_by(&html, false, html.len() - 1).unwrap();
        assert!(made.pdfs.len() > 1, "{}", made.pdfs.len());
        let s = crate::chain::open(&Source::from_vec("a.html", Vec::new()), made).unwrap();
        assert_eq!(s.page_count(), 4);
        let links = |n: u32| {
            let s = s.open_page(n).unwrap();
            let text = s.page_text(&specular_core::CancelToken::new()).unwrap();
            let links = text.unwrap().links.clone();
            let own = links.into_iter().map(|l| {
                let LinkTarget::Page(to, down) = l.to else {
                    panic!("{l:?}")
                };
                (l.areas[0], to, down.unwrap_or(0))
            });
            own.collect::<Vec<_>>()
        };
        for (from, to, down) in [(0, 1, 0), (1, 3, 0), (3, 2, 500)] {
            let found = links(from);
            assert_eq!(found.len(), 1, "{from}: {found:?}");
            let (a, t, d) = found[0];
            assert_eq!(t, to, "{from}");
            assert!(
                (a[0] - 0.25).abs() < 0.02 && (a[1] - 0.25).abs() < 0.02,
                "{a:?}"
            );
            assert!(d.abs_diff(down) < 60, "{from}: {d}");
        }
    }

    #[test]
    fn long_pages_arrive_whole() {
        let Some(setter) = typesetter() else {
            return;
        };
        let long = "中a".repeat(PART / 4 + 1000);
        let html = format!(
            "<!DOCTYPE html><html><body><script>const A=\"{long}\"</script><p>尾</p><script>\
             async function lay(){{return [A.length,A[0]+A.at(-1),document.compatMode,\
             document.querySelector('p').textContent]}}</script></body></html>"
        );
        let (pdf, seen) = setter.typeset(&html, false).unwrap();
        let n = PART / 2 + 2000;
        assert_eq!(seen, json!([n, "中a", "CSS1Compat", "尾"]));
        assert!(pdf.starts_with(b"%PDF"));
        // 自己带着规矩不许再要东西的网页，写的是 GBK。
        let dir = Scratch::new().unwrap();
        let path = dir.dir.join("a.html");
        let mut page = b"<!DOCTYPE html><html><head><meta charset=gbk><meta \
            http-equiv=content-security-policy content=\"default-src 'none'; \
            script-src 'unsafe-inline'\"></head><body><!--"
            .to_vec();
        page.resize(PART + 1000, b'x');
        page.extend(
            b"--><p>\xD6\xD0</p><script>document.write(document.compatMode, ' ', \
            document.characterSet, document.scripts.length)</script>",
        );
        std::fs::write(&path, page).unwrap();
        let text = read(&path, open);
        assert!(text.contains("中"), "{text}");
        assert!(text.contains("CSS1Compat GBK1"), "{text}");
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

    /// 每一页的字。
    fn pages(s: &Arc<dyn Session>) -> Vec<String> {
        (0..s.page_count())
            .map(|i| {
                let page = s.open_page(i).unwrap();
                let text = page.page_text(&CancelToken::new()).unwrap();
                text.map(|t| t.chars.iter().collect()).unwrap_or_default()
            })
            .collect()
    }

    #[test]
    fn pages_are_shown_in_full() {
        if find().is_none() {
            return;
        }
        let dir = Scratch::new().unwrap();
        let show = |name: &str, html: &str| {
            let to = dir.dir.join(name);
            std::fs::write(&to, format!("<!doctype html><meta charset=utf-8>{html}")).unwrap();
            open(&Arc::new(Source::open(&to).unwrap()))
                .unwrap()
                .unwrap()
        };
        // 弹出来的框、打印、过一会儿才写上去的、滚动到才出现的、停不下来的。
        let s = show(
            "a.html",
            r#"<h1>一</h1><p id=a></p><p id=b></p><p id=c></p><p id=d style="margin-top:4000px"></p>
<h2 id=two>二</h2><video src=x.mp4></video>
<script src="https://a.invalid/x.js"></script>
<script>
a.textContent = "CONFIRM " + confirm("?") + " " + prompt("?", "GIVEN");
print();
setTimeout(() => { b.textContent = "LATER"; }, 700);
new IntersectionObserver(e => { if (e[0].isIntersecting) d.textContent = "SEEN"; }).observe(d);
let n = 0;
(function step() { if (++n < 40) requestAnimationFrame(step); else c.textContent = "DRAWN"; })();
</script>"#,
        );
        let text = pages(&s).concat();
        for there in ["CONFIRM true GIVEN", "LATER", "DRAWN", "SEEN"] {
            assert!(text.contains(there), "没有 {there}：{text}");
        }
        let told = remarks::of(&*s);
        assert_eq!(told.len(), 2, "{told:?}");
        let contents = s.contents().unwrap();
        let seen: Vec<_> = contents
            .iter()
            .map(|e| (&*e.title, e.depth, e.page.unwrap()))
            .collect();
        assert_eq!(seen[0], ("一", 0, 0));
        assert_eq!((seen[1].0, seen[1].1), ("二", 1));
        assert!(seen[1].2 > 0);
        // 页内滚动的整个摊开，折叠的打开，不照网页给打印机的纸。
        let lines: String = (0..200).map(|i| format!("<p>L{i}.")).collect();
        let s = show(
            "b.html",
            &format!(
                "<style>@page {{ size: A5 landscape }} html, body {{ height: 100%; overflow: hidden }}</style>\
                 <div style='height:100vh;overflow:auto'>{lines}<details><summary>S</summary>INSIDE</details></div>"
            ),
        );
        let text = pages(&s).concat();
        for there in ["L0.", "L199.", "INSIDE"] {
            assert!(text.contains(there), "没有 {there}：{text}");
        }
        let (w, h) = s.info().display_size();
        assert!(h > w, "{w} × {h}");
        // 停不下来的脚本：停掉它，字还在。
        let s = show(
            "c.html",
            "<p>BEFORE</p><script>for (;;) {}</script><p>AFTER</p>",
        );
        let text = pages(&s).concat();
        assert!(text.contains("BEFORE") && text.contains("AFTER"), "{text}");
        assert!(remarks::of(&*s).is_empty());
        // 没选中的标签页看不到，要说一声；藏起来的菜单、一样的内容不算。
        let s = show(
            "d.html",
            "<div class='tab on'>ONE</div><div class='tab' style='display:none'>TWO</div>\
             <nav><div class=m>A</div><div class=m style='display:none'>B</div></nav>\
             <div class='x wide'>SAME</div><div class='x narrow' hidden>SAME</div>",
        );
        assert!(!pages(&s).concat().contains("TWO"));
        assert_eq!(
            remarks::of(&*s),
            ["1 处内容在网页中处于隐藏状态（例如未选中的标签页），未显示"]
        );
    }

    /// 要从网上拿程序来排的公式、来画的图表。
    #[test]
    fn formulas_and_charts_need_no_network() {
        if find().is_none() {
            return;
        }
        let dir = Scratch::new().unwrap();
        let show = |html: &str| {
            let to = dir.dir.join("a.html");
            std::fs::write(&to, format!("<!doctype html><meta charset=utf-8>{html}")).unwrap();
            let s = open(&Arc::new(Source::open(&to).unwrap()))
                .unwrap()
                .unwrap();
            (pages(&s).concat(), remarks::of(&*s))
        };
        let (text, told) = show(
            r#"<script>window.MathJax = {tex: {inlineMath: [['$', '$'], ['\\(', '\\)']]}};</script>
<script async src="https://cdn.jsdelivr.net/npm/mathjax@3/es5/tex-mml-chtml.js"></script>
<p>A \(x_1+\alpha\) B $\beta^2$ C \$5 and \$6 D</p><p>\[\frac{p}{q}\]</p>
<p>\begin{align}u&=v\\w&=z\end{align}</p><pre>\(kept\)</pre>
<span class="MathJax_Preview">GONE</span><script type="math/tex; mode=display">\gamma</script>"#,
        );
        for there in ["𝛼", "𝛽", "𝛾", "𝑝", "𝑞", r"\(kept\)", "$5 and"] {
            assert!(text.contains(there), "没有 {there}：{text}");
        }
        for gone in [r"\alpha", r"\beta", r"\frac", r"\begin", "GONE"] {
            assert!(!text.contains(gone), "{gone}：{text}");
        }
        assert!(told.is_empty(), "{told:?}");
        // 价钱不是公式；Pandoc 给 KaTeX 的不写记号；排不了的留着原文。
        let (text, told) = show(
            r#"<link rel=stylesheet href="https://cdn.jsdelivr.net/npm/katex@0.16/dist/katex.min.css">
<script defer src="https://cdn.jsdelivr.net/npm/katex@0.16/dist/katex.min.js"></script>
<p>costs $5 to $6 <span class="math inline">\delta</span> \(\nosuchthing{1}\)</p>"#,
        );
        assert!(text.contains("$5 to $6") && text.contains("𝛿"), "{text}");
        assert!(text.contains(r"\nosuchthing"), "{text}");
        assert_eq!(told.last().unwrap(), "1 个公式包含不支持的命令，按原文显示");
        // 没有用到它们的网页，写的是什么就是什么。
        assert!(show(r"<p>\(x\) and $$y$$").0.contains(r"\(x\) and $$y$$"));
        for load in [
            r#"<script src="https://cdn.jsdelivr.net/npm/mermaid@10/dist/mermaid.min.js"></script>
               <script>mermaid.initialize({startOnLoad: true});</script>"#,
            r#"<script type=module>
               import mermaid from 'https://cdn.jsdelivr.net/npm/mermaid@11/dist/mermaid.esm.min.mjs';
               mermaid.initialize({startOnLoad: true});</script>"#,
        ] {
            let chart = "<pre class=mermaid>graph LR; A[ONE] --> B[TWO]</pre>";
            let (text, told) = show(&format!("{chart}{load}"));
            assert!(text.contains("ONE") && text.contains("TWO"), "{text}");
            assert!(!text.contains("graph"), "{text}");
            assert!(told.is_empty(), "{told:?}");
        }
    }

    fn file_url(path: &Path) -> String {
        format!("file:///{}", path.to_string_lossy().replace('\\', "/"))
    }
}
