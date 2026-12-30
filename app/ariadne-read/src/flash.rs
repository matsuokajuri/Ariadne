//! Flash 动画：让 [Ruffle](https://ruffle.rs) 在后台的 Edge 里放，画面一帧帧传过来，
//! 鼠标、键盘和音量传过去。声音由 Edge 直接放出来。
//!
//! 动画里的程序关在 Edge 的沙箱里，连不上网；它要别的文件，只给动画自己那个文件夹里的。

use std::collections::HashSet;
use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::mpsc::{RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use base64::Engine;
use serde_json::{Value, json};
use specular_core::{CancelToken, Source};
use specular_decode::{Format, Session};

use crate::page::{Pages, Sheet};
use crate::scratch::closing;
use crate::site::{self, HOME, PART, WHICH};
use crate::web::Browser;

const AHEAD: &str = include_str!("flash/ahead.js");
const STAGE: &str = include_str!("flash/stage.js");
const RUFFLE: &[u8] = include_bytes!("../components/ruffle.js.gz");
const ENGINE: &[u8] = include_bytes!("../components/ruffle_web_bg.wasm.gz");
/// 动画旁边的文件，再大的不给。
const BIG: u64 = 256 << 20;
/// 要过的文件记到这么多个为止，再多的不数了。
const MOST_ASKED: usize = 1 << 16;

/// 影片自己的宽和高；静态的画面是放大了画的。
pub fn stage(s: &dyn Session) -> Option<(u32, u32)> {
    let coding = &s.info().coding;
    let size = coding.split("; ").find_map(|p| p.strip_prefix("stage "))?;
    let (w, h) = size.split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

/// 这台电脑能不能放。
pub fn ready() -> bool {
    crate::web::ready()
}

/// 画面和状态，放的那一边随时更新。
#[derive(Default)]
pub struct Seen {
    /// 新来的一帧：RGBA，宽，高。拿走就没了。
    pub frame: Option<(Vec<u8>, u32, u32)>,
    /// 收到过几帧。
    pub count: u64,
    /// 开始放了。
    pub ready: Option<Movie>,
    /// 鼠标指着的地方该是什么形状（CSS 的叫法）。
    pub cursor: String,
    /// 动画要过、没给成的文件有几个。
    pub lost: usize,
    /// 刚才那一帧走成了没有。
    pub stepped: Option<bool>,
    /// 放不下去了，为什么。
    pub failed: Option<String>,
}

/// 动画自己写着的。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Movie {
    pub frames: u32,
    /// 每秒几帧。
    pub rate: f64,
    pub size: (f32, f32),
}

/// 鼠标做了什么。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mouse {
    Move,
    Down,
    Up,
}

/// 键盘上的一下。
#[derive(Clone, Debug, Default)]
pub struct Key {
    pub down: bool,
    pub repeat: bool,
    /// 网页里的叫法：`ArrowLeft`、`a`、`Enter`。
    pub key: String,
    /// 键在哪儿：`KeyA`、`ArrowLeft`。
    pub code: String,
    /// Windows 的键码。
    pub vk: u16,
    /// 打出来的字。
    pub text: String,
}

/// Ctrl、Alt、Shift 按着没有。
#[derive(Clone, Copy, Debug, Default)]
pub struct Held {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

impl Held {
    fn bits(self) -> u8 {
        u8::from(self.alt) | u8::from(self.ctrl) << 1 | u8::from(self.shift) << 3
    }
}

/// 正在放的一部动画；丢掉就停。
pub struct Stage {
    door: Arc<Mutex<Door>>,
    seen: Arc<Mutex<Seen>>,
}

/// 浏览器还没开好时先攒着的话。
#[derive(Default)]
struct Door {
    to: Option<Sender<Value>>,
    early: Vec<Value>,
    shut: bool,
}

/// 开头是怎样的。
#[derive(Clone, Debug)]
pub struct Start {
    /// 画面多大（物理像素）。
    pub size: (u32, u32),
    pub volume: f32,
    /// 从哪个设备出声；空的跟着系统。
    pub device: String,
    pub playing: bool,
    /// 完全不出声，也不碰声音设备（测试用）。
    pub silent: bool,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Stage {
    /// `wake`：有新的画面或者状态时叫一声。
    pub fn open(source: Arc<Source>, start: Start, wake: Arc<dyn Fn() + Send + Sync>) -> Stage {
        let stage = Stage {
            door: Arc::default(),
            seen: Arc::default(),
        };
        let (door, seen) = (Arc::clone(&stage.door), Arc::clone(&stage.seen));
        specular_thread::spawn("ariadne-flash", move || {
            let show = Show {
                own: site::slashed_path(source.path()),
                source,
                seen,
                wake,
                asked: HashSet::new(),
                size: start.size,
            };
            show.run(&door, start);
        });
        stage
    }

    fn tell(&self, what: Value) {
        let mut d = lock(&self.door);
        match &d.to {
            Some(to) => drop(to.send(what)),
            None => d.early.push(what),
        }
    }

    pub fn seen(&self) -> MutexGuard<'_, Seen> {
        lock(&self.seen)
    }

    pub fn resize(&self, size: (u32, u32)) {
        self.tell(json!({ "own": "size", "w": size.0, "h": size.1 }));
    }

    pub fn play(&self, on: bool) {
        self.tell(json!({ "own": "run", "js": format!("run({on})") }));
    }

    pub fn volume(&self, v: f32) {
        self.tell(json!({ "own": "run", "js": format!("loud({v})") }));
    }

    /// 换到这个名字的设备上出声，空的跟着系统。
    pub fn device(&self, name: &str) {
        self.tell(json!({ "own": "run", "js": pick(name) }));
    }

    /// 停着走一帧；走成了没有，在 [`Seen::stepped`] 里。
    pub fn step(&self, ahead: bool) {
        let js = if ahead {
            "onward()".to_owned()
        } else {
            format!("backward({})", words())
        };
        self.tell(json!({ "own": "run", "js": js }));
    }

    pub fn again(&self) {
        self.tell(json!({ "own": "run", "js": "api.reload().catch(failed)" }));
    }

    /// `at` 是占画面宽、高的几分之几；`button`：0 没有、1 左、2 右、4 中。
    pub fn mouse(&self, what: Mouse, at: (f32, f32), button: u8, count: u32, held: Held) {
        self.tell(json!({
            "own": "mouse", "x": at.0, "y": at.1, "button": button, "count": count,
            "modifiers": held.bits(),
            "type": match what {
                Mouse::Move => "mouseMoved",
                Mouse::Down => "mousePressed",
                Mouse::Up => "mouseReleased",
            },
        }));
    }

    /// 滚轮：往下是正的，一格 120。
    pub fn wheel(&self, at: (f32, f32), dy: f32, held: Held) {
        self.tell(json!({
            "own": "mouse", "x": at.0, "y": at.1, "button": 0, "count": 0,
            "modifiers": held.bits(), "type": "mouseWheel", "dy": dy,
        }));
    }

    pub fn key(&self, k: &Key, held: Held) {
        self.tell(json!({
            "own": "send", "method": "Input.dispatchKeyEvent",
            "params": {
                "type": if !k.down { "keyUp" } else if k.text.is_empty() { "rawKeyDown" } else { "keyDown" },
                "modifiers": held.bits(), "key": k.key, "code": k.code, "text": k.text,
                "windowsVirtualKeyCode": k.vk, "autoRepeat": k.repeat,
            },
        }));
    }
}

fn pick(device: &str) -> String {
    format!("speakers.pick({})", json!(device))
}

impl Drop for Stage {
    fn drop(&mut self) {
        let mut d = lock(&self.door);
        d.shut = true;
        if let Some(to) = d.to.take() {
            let _ = to.send(json!({ "own": "quit" }));
        }
    }
}

/// 后台那一边。
struct Show {
    source: Arc<Source>,
    /// 动画自己的路径，照网址的写法。
    own: String,
    seen: Arc<Mutex<Seen>>,
    wake: Arc<dyn Fn() + Send + Sync>,
    /// 要过、没给成的，只记网址的散列值：网址可以很长。
    asked: HashSet<u64>,
    size: (u32, u32),
}

impl Show {
    fn run(mut self, door: &Mutex<Door>, start: Start) {
        if let Err(e) = self.play(door, start)
            && !closing()
            && !lock(door).shut
        {
            let mut seen = lock(&self.seen);
            seen.failed.get_or_insert(crate::explain(&e));
            drop(seen);
            (self.wake)();
        }
    }

    fn play(&mut self, door: &Mutex<Door>, start: Start) -> specular_decode::Result<()> {
        let mut b = Browser::stage(start.silent)?;
        b.ask("Runtime.enable", json!({}))?;
        b.ask("Runtime.addBinding", json!({ "name": "told" }))?;
        b.ask(
            "Fetch.enable",
            json!({ "patterns": [{ "urlPattern": "*" }] }),
        )?;
        b.ask("Browser.setDownloadBehavior", json!({ "behavior": "deny" }))
            .ok();
        // 不许可就看不到设备叫什么。只用来看名字，页面里没有东西会录音。
        let origin = HOME.trim_end_matches('/');
        b.ask(
            "Browser.grantPermissions",
            json!({ "origin": origin, "permissions": ["audioCapture"] }),
        )
        .ok();
        // 网页要以为自己正被看着，才收按键。
        b.ask(
            "Emulation.setFocusEmulationEnabled",
            json!({ "enabled": true }),
        )
        .ok();
        self.resize(&mut b, start.size)?;
        b.send("Page.navigate", json!({ "url": format!("{HOME}~/") }))?;
        {
            // 从现在起外面的话直接进来。
            let mut d = lock(door);
            if d.shut {
                return Ok(());
            }
            let to = b.door();
            let first = [
                json!({ "own": "run", "js": format!("loud({})", start.volume) }),
                json!({ "own": "run", "js": pick(&start.device) }),
                json!({ "own": "run", "js": format!("run({})", start.playing) }),
            ];
            // 先装动画，再说别的。
            let load = format!(
                "play({})",
                json!(format!("{HOME}{}", site::escaped(&self.own)))
            );
            let load = json!({ "own": "load", "js": load, "then": first });
            let _ = to.send(load);
            for m in d.early.drain(..) {
                let _ = to.send(m);
            }
            d.to = Some(to);
        }
        let mut loaded = false;
        let mut waiting: Vec<Value> = Vec::new();
        loop {
            // 画面一帧接一帧地来，要停的那句话排在后面，所以每次都先看一眼。
            if closing() || lock(door).shut {
                return Ok(());
            }
            let mut m = match b.next(Duration::from_millis(500)) {
                Ok(m) => m,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(_) if closing() || lock(door).shut => return Ok(()),
                Err(_) => return Err(crate::told(t!("Microsoft Edge 已意外退出"))),
            };
            if let Some(own) = m["own"].as_str() {
                match own {
                    "quit" => return Ok(()),
                    // 网页还没装好，它的函数都还没有。
                    "run" | "load" if !loaded => waiting.push(m),
                    _ => self.obey(&mut b, &m)?,
                }
                continue;
            }
            match m["method"].as_str().unwrap_or("") {
                "Page.loadEventFired" if !loaded => {
                    loaded = true;
                    b.send(
                        "Page.startScreencast",
                        json!({ "format": "png", "everyNthFrame": 1 }),
                    )?;
                    for m in std::mem::take(&mut waiting) {
                        self.obey(&mut b, &m)?;
                    }
                }
                "Page.screencastFrame" => {
                    let id = m["params"]["sessionId"].take();
                    b.send("Page.screencastFrameAck", json!({ "sessionId": id }))?;
                    if let Some(f) = m["params"]["data"].as_str().and_then(picture) {
                        let mut seen = lock(&self.seen);
                        seen.frame = Some(f);
                        seen.count += 1;
                        drop(seen);
                        (self.wake)();
                    }
                }
                "Fetch.requestPaused" => {
                    let (how, answer) = self.answer(&m["params"]);
                    b.send(how, answer)?;
                }
                "Page.javascriptDialogOpening" => {
                    b.send("Page.handleJavaScriptDialog", json!({ "accept": true }))?;
                }
                "Runtime.bindingCalled" => {
                    let words = m["params"]["payload"].as_str().unwrap_or("");
                    self.hear(&serde_json::from_str(words).unwrap_or_default());
                }
                "Inspector.targetCrashed" => {
                    return Err(crate::told(t!("动画已意外终止")));
                }
                _ => {}
            }
        }
    }

    fn hear(&self, m: &Value) {
        let mut seen = lock(&self.seen);
        if m["ready"] == json!(true) {
            let n = |k: &str| m[k].as_f64().unwrap_or(0.0);
            seen.ready = Some(Movie {
                frames: n("frames") as u32,
                rate: n("rate"),
                size: (n("w") as f32, n("h") as f32),
            });
        }
        if let Some(done) = m["stepped"].as_bool() {
            seen.stepped = Some(done);
        }
        if let Some(c) = m["cursor"].as_str() {
            c.clone_into(&mut seen.cursor);
        }
        if let Some(e) = m["failed"].as_str() {
            seen.failed = Some(tf!(
                "动画无法播放（{why}）",
                why = e.lines().next().unwrap_or("")
            ));
        }
        drop(seen);
        (self.wake)();
    }

    fn resize(&mut self, b: &mut Browser, (w, h): (u32, u32)) -> specular_decode::Result<()> {
        self.size = (w.clamp(16, 4096), h.clamp(16, 4096));
        let size = json!({
            "width": self.size.0, "height": self.size.1, "deviceScaleFactor": 1, "mobile": false,
        });
        b.send("Emulation.setDeviceMetricsOverride", size).map(drop)
    }

    fn obey(&mut self, b: &mut Browser, m: &Value) -> specular_decode::Result<()> {
        match m["own"].as_str().unwrap_or("") {
            "size" => {
                let n = |k: &str| m[k].as_u64().unwrap_or(0) as u32;
                self.resize(b, (n("w"), n("h")))?;
            }
            "load" => {
                b.send("Runtime.evaluate", json!({ "expression": m["js"] }))?;
                for next in m["then"].as_array().into_iter().flatten() {
                    self.obey(b, next)?;
                }
            }
            "run" => {
                b.send("Runtime.evaluate", json!({ "expression": m["js"] }))?;
            }
            "send" => {
                let how = m["method"].as_str().unwrap_or("");
                b.send(how, m["params"].clone())?;
            }
            "mouse" => {
                let at = |k: &str, of: u32| m[k].as_f64().unwrap_or(0.0) * f64::from(of);
                let held = m["button"].as_u64().unwrap_or(0);
                let moved = m["type"] == json!("mouseMoved");
                let mut p = json!({
                    "type": m["type"], "x": at("x", self.size.0), "y": at("y", self.size.1),
                    "modifiers": m["modifiers"], "clickCount": m["count"],
                    "button": match held { 1 => "left", 2 => "right", 4 => "middle", _ => "none" },
                    "buttons": if m["type"] == json!("mouseReleased") { 0 } else { held },
                    "pointerType": "mouse",
                });
                if moved && held == 0 {
                    p["button"] = json!("none");
                }
                if let Some(dy) = m["dy"].as_f64() {
                    p["deltaX"] = json!(0);
                    p["deltaY"] = json!(dy);
                }
                b.send("Input.dispatchMouseEvent", p)?;
            }
            _ => {}
        }
        Ok(())
    }

    /// 浏览器要一样东西，该对它说什么。
    fn answer(&mut self, asked: &Value) -> (&'static str, Value) {
        let id = &asked["requestId"];
        let url = asked["request"]["url"].as_str().unwrap_or("");
        if url.starts_with("data:") || url.starts_with("blob:") {
            return ("Fetch.continueRequest", json!({ "requestId": id }));
        }
        if let Some(a) = self.serve(url) {
            return (
                "Fetch.fulfillRequest",
                json!({
                    "requestId": id, "responseCode": 200,
                    "responseHeaders": [
                        { "name": "Content-Type", "value": a.kind },
                        { "name": "X-Content-Type-Options", "value": "nosniff" },
                        { "name": "X-Parts", "value": a.parts.to_string() },
                    ],
                    "body": base64::engine::general_purpose::STANDARD.encode(a.body),
                }),
            );
        }
        let name = BuildHasherDefault::<DefaultHasher>::new().hash_one(url);
        if !url.ends_with("/favicon.ico")
            && self.asked.len() < MOST_ASKED
            && self.asked.insert(name)
        {
            lock(&self.seen).lost = self.asked.len();
            (self.wake)();
        }
        (
            "Fetch.failRequest",
            json!({ "requestId": id, "errorReason": "Failed" }),
        )
    }

    fn serve(&self, url: &str) -> Option<Answer> {
        let (url, part) = match url.rsplit_once(WHICH) {
            Some((url, n)) => (url, n.parse().ok()?),
            None => (url, 0),
        };
        let asked = url.strip_prefix(HOME)?.split(['?', '#']).next()?;
        if let Some(ours) = asked.strip_prefix("~/") {
            let (body, kind) = match ours {
                "" => (page().into_bytes(), "text/html; charset=utf-8"),
                "ruffle.js" => (unpacked(RUFFLE), "text/javascript; charset=utf-8"),
                s if s.ends_with(".wasm") => (unpacked(ENGINE), "application/wasm"),
                _ => return None,
            };
            return Some(Answer {
                body,
                kind,
                parts: 1,
            });
        }
        let asked = site::plain(asked)?;
        let from = PART.checked_mul(part)?;
        if asked == self.own {
            let all = self.source.bytes();
            return Some(Answer {
                body: all.get(from..)?.iter().copied().take(PART).collect(),
                kind: "application/x-shockwave-flash",
                parts: all.len().div_ceil(PART),
            });
        }
        let path = beside(&self.own, &asked)?;
        let mut file = std::fs::File::open(&path).ok()?;
        let size = file.metadata().ok().filter(|m| m.is_file())?.len();
        if size > BIG {
            return None;
        }
        let mut body = Vec::new();
        file.seek(SeekFrom::Start(from as u64)).ok()?;
        file.take(PART as u64).read_to_end(&mut body).ok()?;
        Some(Answer {
            body,
            kind: "application/octet-stream",
            parts: (size as usize).div_ceil(PART),
        })
    }
}

/// 给浏览器的一个文件，或者其中一段。
struct Answer {
    body: Vec<u8>,
    kind: &'static str,
    /// 整个文件分成几段。
    parts: usize,
}

/// 动画要的 `asked` 是哪个文件：只认它自己那个文件夹里、下面的。
fn beside(own: &str, asked: &str) -> Option<PathBuf> {
    let dir = &own[..=own.rfind('/')?];
    let head = asked.get(..dir.len())?;
    head.eq_ignore_ascii_case(dir)
        .then(|| site::beside(own, asked))
        .flatten()
}

fn unpacked(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let _ = flate2::read::GzDecoder::new(b).read_to_end(&mut out);
    out
}

/// Ruffle 的菜单跟着系统的语言走；它给“前进”“后退”准备的各种译名都写在程序里。
fn words() -> &'static Value {
    static WORDS: OnceLock<Value> = OnceLock::new();
    WORDS.get_or_init(|| {
        let engine = unpacked(ENGINE);
        let all = |key: &str| {
            let key = format!("context-menu-{key} = ");
            memchr::memmem::find_iter(&engine, key.as_bytes())
                .filter_map(|i| {
                    let rest = &engine[i + key.len()..];
                    let line = rest.split(|&b| b == b'\n').next()?;
                    Some(std::str::from_utf8(line).ok()?.trim().to_owned())
                })
                .collect::<Vec<_>>()
        };
        json!({ "forward": all("forward"), "back": all("back") })
    })
}

fn page() -> String {
    format!(
        "<!doctype html><meta charset=\"utf-8\"><style>\
         html,body{{margin:0;height:100%;overflow:hidden;background:#000}}\
         body>*{{display:block;width:100%;height:100%}}</style><body>\
         <script style=\"display:none\">{AHEAD}</script>\
         <script style=\"display:none\" src=\"/~/ruffle.js\"></script>\
         <script style=\"display:none\">{STAGE}</script>"
    )
}

/// 截到的一帧（Base64 的 PNG）。
fn picture(data: &str) -> Option<(Vec<u8>, u32, u32)> {
    let b = base64::engine::general_purpose::STANDARD
        .decode(data)
        .ok()?;
    let mut d = png::Decoder::new(std::io::Cursor::new(b));
    d.set_transformations(
        png::Transformations::normalize_to_color8() | png::Transformations::ALPHA,
    );
    let mut r = d.read_info().ok()?;
    let mut out = vec![0; r.output_buffer_size()?];
    let f = r.next_frame(&mut out).ok()?;
    out.truncate(f.buffer_size());
    (f.color_type == png::ColorType::Rgba).then_some((out, f.width, f.height))
}

/// 打开一部动画：先看得到第一帧，放起来以后由 [`Stage`] 给画面。
/// 有的动画加了一层壳，上游读不出第一帧，就先给一张白纸。
pub(crate) fn open(
    source: &Arc<Source>,
) -> Option<specular_decode::Result<Arc<dyn specular_decode::Session>>> {
    let b = source.bytes();
    if !matches!(b.get(..3), Some(b"FWS" | b"CWS" | b"ZWS")) || !ready() {
        return None;
    }
    let first = crate::registry().open(Arc::clone(source));
    Some(first.or_else(|e| match e {
        specular_decode::DecodeError::Io(_) => Err(e),
        _ => crate::page::session(
            Arc::new(Blank(size(b).unwrap_or((550.0, 400.0)))),
            Arc::clone(source),
            Format::Swf,
        ),
    }))
}

struct Blank((f32, f32));

impl Pages for Blank {
    fn count(&self) -> u32 {
        1
    }

    fn size(&self, _: u32) -> (f32, f32) {
        self.0
    }

    fn draw(&self, _: u32, _: &CancelToken) -> specular_decode::Result<Sheet> {
        Ok(Sheet::new(self.0))
    }
}

/// 开头 8 个字节以后的内容；LZMA 压缩的不认。
fn body(b: &[u8]) -> Option<Box<dyn Read + '_>> {
    let rest = b.get(8..)?;
    match b.get(..3)? {
        b"FWS" => Some(Box::new(rest)),
        b"CWS" => Some(Box::new(flate2::read::ZlibDecoder::new(rest))),
        _ => None,
    }
}

/// 画面多大：最前面的一个框。
fn size(b: &[u8]) -> Option<(f32, f32)> {
    let mut head = Vec::new();
    body(b)?.take(17).read_to_end(&mut head).ok()?;
    let bit = |i: usize| Some(i64::from(head.get(i / 8)? >> (7 - i % 8) & 1));
    let number = |at: usize, n: usize| {
        let v = (at..at + n).try_fold(0, |v, i| Some(v << 1 | bit(i)?))?;
        // 最高的一位是正负号。
        Some(if n > 0 && bit(at)? == 1 {
            v - (1 << n)
        } else {
            v
        })
    };
    let n = (0..5).try_fold(0, |v, i| Some(v << 1 | bit(i)? as usize))?;
    let [x0, x1, y0, y1] = [0, 1, 2, 3].map(|i| number(5 + i * n, n));
    let (w, h) = ((x1? - x0?) as f32 / 20.0, (y1? - y0?) as f32 / 20.0);
    (w >= 1.0 && h >= 1.0 && w <= 32_000.0 && h <= 32_000.0).then_some((w, h))
}

/// 里面只有一段视频，没有图形、按钮和程序：当影片放，能拖进度。
pub(crate) fn is_video(b: &[u8]) -> bool {
    fn read(b: &[u8]) -> Option<bool> {
        let mut r = body(b)?;
        let skip = |r: &mut dyn Read, n: u64| {
            let gone = std::io::copy(&mut r.take(n), &mut std::io::sink()).ok()?;
            (gone == n).then_some(())
        };
        let mut two = [0; 2];
        r.read_exact(&mut two[..1]).ok()?;
        // 框、每秒几帧、一共几帧。
        skip(&mut r, (5 + 4 * u64::from(two[0] >> 3)).div_ceil(8) - 1 + 4)?;
        let mut film = false;
        while r.read_exact(&mut two).is_ok() {
            let head = u16::from_le_bytes(two);
            let long = head & 0x3f == 0x3f;
            let mut n = [0; 4];
            if long {
                r.read_exact(&mut n).ok()?;
            }
            let len = if long {
                u32::from_le_bytes(n)
            } else {
                u32::from(head & 0x3f)
            };
            match head >> 6 {
                0 => break,
                60 => film = true,
                // 换帧、底色、声音、视频的每一帧、放在哪儿、说明。
                1 | 4 | 5 | 9 | 18 | 19 | 26 | 28 | 41 | 43 | 45 | 61 | 69 | 70 | 77 => {}
                _ => return Some(false),
            }
            if skip(&mut r, u64::from(len)).is_none() {
                break;
            }
        }
        Some(film)
    }
    matches!(b.get(..3), Some(b"FWS" | b"CWS")) && read(b).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    /// 手写的 SWF：一条条标签。
    #[derive(Default)]
    struct Swf(Vec<u8>);

    /// 一位位写的数。
    #[derive(Default)]
    struct Bits(Vec<u8>, u32);

    impl Bits {
        fn put(&mut self, n: u32, v: i32) {
            for i in (0..n).rev() {
                if self.1.is_multiple_of(8) {
                    self.0.push(0);
                }
                let bit = (v >> i & 1) as u8;
                *self.0.last_mut().unwrap() |= bit << (7 - self.1 % 8);
                self.1 += 1;
            }
        }
    }

    /// 从 0 到 `w`、`h` 的框（二十分之一像素）。
    fn frame(w: i32, h: i32) -> Vec<u8> {
        let mut b = Bits::default();
        b.put(5, 16);
        for v in [0, w, 0, h] {
            b.put(16, v);
        }
        b.0
    }

    impl Swf {
        fn tag(&mut self, code: u16, body: &[u8]) -> &mut Swf {
            self.0.extend((code << 6 | 0x3f).to_le_bytes());
            self.0.extend((body.len() as u32).to_le_bytes());
            self.0.extend(body);
            self
        }

        /// 一个涂满颜色的方块，边长 `side` 像素。
        fn square(&mut self, id: u16, side: i32, color: [u8; 3]) -> &mut Swf {
            let mut b = Bits::default();
            // 填充和线条的编号各占一位、零位。
            b.put(8, 1 << 4);
            b.put(1, 0);
            b.put(5, 0b00010);
            b.put(1, 1);
            let t = side * 20;
            for (vertical, d) in [(0, t), (1, t), (0, -t), (1, -t)] {
                b.put(2, 0b11);
                b.put(4, 14);
                b.put(1, 0);
                b.put(1, vertical);
                b.put(16, d);
            }
            b.put(6, 0);
            let mut body = id.to_le_bytes().to_vec();
            body.extend(frame(t, t));
            body.extend([1, 0]);
            body.extend(color);
            body.push(0);
            body.extend(b.0);
            self.tag(2, &body)
        }

        /// 把东西放到第 `depth` 层，替掉原来的。
        fn place(&mut self, id: u16, depth: u16, first: bool) -> &mut Swf {
            if !first {
                self.tag(28, &depth.to_le_bytes());
            }
            let mut body = vec![2];
            body.extend(depth.to_le_bytes());
            body.extend(id.to_le_bytes());
            self.tag(26, &body)
        }

        fn show(&mut self) -> &mut Swf {
            self.tag(1, &[])
        }

        fn done(&mut self, frames: u16) -> Vec<u8> {
            self.tag(0, &[]);
            let mut out = frame(100 * 20, 80 * 20);
            out.extend([0, 5]);
            out.extend(frames.to_le_bytes());
            out.extend(&self.0);
            let mut all = b"FWS\x06".to_vec();
            all.extend((out.len() as u32 + 8).to_le_bytes());
            all.extend(out);
            all
        }
    }

    /// 动作：码、跟着的数据。
    fn action(code: u8, body: &[u8]) -> Vec<u8> {
        let mut v = vec![code];
        v.extend((body.len() as u16).to_le_bytes());
        v.extend(body);
        v
    }

    /// 三帧，红、绿、蓝；`first` 是第一帧的动作。点一下去第三帧，按 a 去第二帧。
    fn movie(first: &[Vec<u8>]) -> Vec<u8> {
        let goto = |n: u16| [action(0x81, &n.to_le_bytes()), vec![7, 0]].concat();
        let mut s = Swf::default();
        s.square(1, 100, [255, 0, 0])
            .square(2, 100, [0, 255, 0])
            .square(3, 100, [0, 0, 255]);
        // 看不见的按钮，盖满整个画面。
        let click = goto(2);
        let mut b = vec![4, 0, 0, 10, 0];
        b.extend([8, 1, 0, 1, 0, 0, 0, 0]);
        b.extend((click.len() as u16 + 4).to_le_bytes());
        b.extend(0x0008_u16.to_le_bytes());
        b.extend(&click);
        b.extend([0, 0]);
        b.extend((u16::from(b'a') << 9).to_le_bytes());
        b.extend(goto(1));
        s.tag(34, &b);
        s.place(1, 1, true).place(4, 9, true);
        let mut act = first.concat();
        act.push(0);
        s.tag(12, &act).show();
        s.place(2, 1, false).show().place(3, 1, false).show();
        s.done(3)
    }

    struct Playing {
        stage: Stage,
        _dir: crate::scratch::Scratch,
    }

    impl Playing {
        fn new(movie: &[u8], beside: &[(&str, Vec<u8>)], playing: bool) -> Playing {
            let dir = crate::scratch::Scratch::new().unwrap();
            for (name, b) in beside {
                std::fs::write(dir.dir.join(name), b).unwrap();
            }
            let path = dir.dir.join("动画 1.swf");
            std::fs::write(&path, movie).unwrap();
            let source = Arc::new(Source::open(&path).unwrap());
            let start = Start {
                size: (200, 160),
                volume: 0.5,
                device: String::new(),
                playing,
                silent: true,
            };
            Playing {
                stage: Stage::open(source, start, Arc::new(|| ())),
                _dir: dir,
            }
        }

        #[track_caller]
        fn until(&self, what: &str, f: impl Fn(&Seen) -> bool) {
            let t = Instant::now();
            loop {
                let s = self.stage.seen();
                assert!(s.failed.is_none(), "{what}：{:?}", s.failed);
                if f(&s) {
                    return;
                }
                let at = s.frame.as_ref().map(|f| f.0[..4].to_vec());
                let stepped = s.stepped;
                drop(s);
                assert!(
                    t.elapsed() < Duration::from_secs(20),
                    "没有等到{what}：{at:?}，{stepped:?}"
                );
                std::thread::sleep(Duration::from_millis(20));
            }
        }

        /// 等到画面上 `at`（几分之几）那里是这个颜色。
        #[track_caller]
        fn sees(&self, at: (f32, f32), color: [u8; 3]) {
            self.until(&format!("{color:?}"), |s| {
                s.frame.as_ref().is_some_and(|(b, w, h)| {
                    let (x, y) = ((at.0 * *w as f32) as u32, (at.1 * *h as f32) as u32);
                    let i = ((y * w + x) * 4) as usize;
                    (b[i..i + 3].iter().zip(color)).all(|(a, b)| a.abs_diff(b) < 24)
                })
            });
        }
    }

    const MIDDLE: (f32, f32) = (0.5, 0.5);
    const RED: [u8; 3] = [255, 0, 0];
    const GREEN: [u8; 3] = [0, 255, 0];
    const BLUE: [u8; 3] = [0, 0, 255];

    #[test]
    fn steps_and_answers_the_mouse_and_the_keys() {
        if !ready() {
            return;
        }
        let p = Playing::new(&movie(&[]), &[], false);
        p.sees(MIDDLE, RED);
        let told = Movie {
            frames: 3,
            rate: 5.0,
            size: (100.0, 80.0),
        };
        assert_eq!(p.stage.seen().ready, Some(told));
        let ways = [
            (true, GREEN),
            (true, BLUE),
            (false, GREEN),
            // 退过以后还能接着往后走。
            (true, BLUE),
            (false, GREEN),
            (false, RED),
        ];
        for (ahead, color) in ways {
            p.stage.seen().stepped = None;
            p.stage.step(ahead);
            p.sees(MIDDLE, color);
            p.until("走了一帧", |s| s.stepped == Some(true));
        }
        // 已经是第一帧。
        p.stage.seen().stepped = None;
        p.stage.step(false);
        p.until("退不动", |s| s.stepped == Some(false));
        // 停在第一帧放着，才点得动。
        let p = Playing::new(&movie(&[vec![7]]), &[], true);
        p.sees(MIDDLE, RED);
        let held = Held::default();
        p.stage.mouse(Mouse::Move, MIDDLE, 0, 0, held);
        p.until("手形", |s| s.cursor == "pointer");
        p.stage.mouse(Mouse::Down, MIDDLE, 1, 1, held);
        p.stage.mouse(Mouse::Up, MIDDLE, 1, 1, held);
        p.sees(MIDDLE, BLUE);
        let mut key = Key {
            down: true,
            key: "a".into(),
            code: "KeyA".into(),
            vk: 0x41,
            text: "a".into(),
            ..Key::default()
        };
        p.stage.key(&key, held);
        key.down = false;
        key.text.clear();
        p.stage.key(&key, held);
        p.sees(MIDDLE, GREEN);
        p.stage.resize((300, 240));
        p.until("新的大小", |s| {
            s.frame.as_ref().is_some_and(|f| (f.1, f.2) == (300, 240))
        });
    }

    #[test]
    fn only_its_own_folder_is_open_to_it() {
        if !ready() {
            return;
        }
        let load = |url: &str, level: &str| action(0x83, format!("{url}\0{level}\0").as_bytes());
        let mut side = Swf::default();
        side.square(1, 40, [255, 255, 0]).place(1, 1, true).show();
        let first = [
            load("side.swf", "_level1"),
            load("../../outside.swf", "_level2"),
            load("https://example.com/far.swf", "_level3"),
            vec![7],
        ];
        let p = Playing::new(&movie(&first), &[("side.swf", side.done(1))], true);
        p.sees(MIDDLE, RED);
        p.sees((0.1, 0.1), [255, 255, 0]);
        p.until("两个没给", |s| s.lost == 2);
    }

    /// 比一次能传的还大的，分几段传过去。
    #[test]
    fn large_files_come_in_parts() {
        if !ready() {
            return;
        }
        let filler = vec![7; 2 * PART + 40 * 1000 * 1000];
        let mut side = Swf::default();
        side.tag(1000, &filler);
        side.square(1, 40, [255, 255, 0]).place(1, 1, true).show();
        let mut whole = Swf::default();
        let load = action(0x83, b"side.swf\0_level1\0");
        whole.tag(1000, &filler).square(1, 100, [255, 0, 0]);
        whole
            .place(1, 1, true)
            .tag(12, &[load, vec![7, 0]].concat());
        whole.show();
        let p = Playing::new(&whole.done(1), &[("side.swf", side.done(1))], true);
        p.sees(MIDDLE, RED);
        p.sees((0.1, 0.1), [255, 255, 0]);
        assert_eq!(p.stage.seen().lost, 0);
    }

    #[test]
    fn the_size_and_what_is_only_a_video() {
        let whole = movie(&[]);
        assert_eq!(size(&whole), Some((100.0, 80.0)));
        assert!(!is_video(&whole));
        let mut z = b"CWS\x06\0\0\0\0".to_vec();
        let mut e = flate2::write::ZlibEncoder::new(&mut z, flate2::Compression::fast());
        std::io::Write::write_all(&mut e, &whole[8..]).unwrap();
        drop(e);
        assert_eq!(size(&z), Some((100.0, 80.0)));
        let mut film = Swf::default();
        film.tag(9, &[0; 3])
            .tag(60, &[0; 10])
            .show()
            .tag(61, &[0; 80])
            .show();
        assert!(is_video(&film.done(2)));
        let mut game = Swf::default();
        game.tag(60, &[0; 10]).tag(82, &[0; 9]).show();
        assert!(!is_video(&game.done(1)));
        for cut in 0..whole.len() {
            size(&whole[..cut]);
            is_video(&whole[..cut]);
        }
    }

    #[test]
    fn a_broken_movie_says_so() {
        if !ready() {
            return;
        }
        let p = Playing::new(b"FWS\x06\x10\0\0\0\x7f\xff\xff\xff", &[], true);
        let t = Instant::now();
        while p.stage.seen().failed.is_none() {
            assert!(t.elapsed() < Duration::from_secs(40));
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}
