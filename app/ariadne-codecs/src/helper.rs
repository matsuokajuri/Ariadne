//! 单独的解码进程：ffmpeg 只在那里面运行，不进主程序。
//!
//! ffmpeg 是 C 写的，坏文件或者有意做手脚的文件可能让它出错，甚至被人控制。所以它在一个
//! 什么都碰不到的进程里工作（和读数据库、HEIF 的那个一样，见 `specular_sandbox::win`）：
//! 不能开文件、不能联网、不能启动别的程序，内存有上限，主程序没了它也没了。
//! 要解的内容经过共享的内存送过去（[`crate::share`]），一次一句话（[`crate::wire`]）。
//!
//! 它停了、卡住了，这边只是这一次没有结果；再要用时另开一个。
//!
//! 一个进程一次只管一个解码器或一个文件，用完留着给下一个用，闲一分钟就关掉。
//!
//! 没有叫过 [`host`] 的程序（测试、示例）没有这个进程可开，就在自己里面做。

use std::fs::File;
use std::io;
use std::path::PathBuf;
use std::process::{ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use specular_core::Source;
use specular_sandbox::pipe::Conn;
use specular_sandbox::protocol::SandboxLevel;
use specular_sandbox::win::{self, Job};

use crate::ffmpeg::{self, Data, Room};
use crate::share::{Block, Shared};
use crate::wire::{In, Op, Out};
use crate::works::Works;

/// 程序自己再开一份当解码进程时，第一个参数。
const ARG: &str = "--ffmpeg-host";
/// 第二个参数：听测试用的吩咐。
const TRIPS: &str = "--trips";

/// 那边最多用多少内存。
const MEMORY: u64 = 4 << 30;
/// 共用的内存一开始多大；不够再换大的。
const ROOM: usize = 1 << 20;
/// 用完还给大家时，超过这么大的就不留着了。
const KEEP: usize = 64 << 20;
/// 一次回话最多多大：样本表连同存下的副本。
const LARGE: usize = 3 << 30;
/// 闲着的留几个、留多久。
const IDLE: usize = 3;
const REST: Duration = Duration::from_secs(60);
const START: Duration = Duration::from_secs(20);

// 那边说的话，第一个字节。
const DONE: u8 = 0;
const FAILED: u8 = 1;
/// 地方不够，要多大。
const GROW: u8 = 2;
/// 还在往前走。
const BUSY: u8 = 3;

static EMBEDDED: AtomicBool = AtomicBool::new(false);
static WITH_TRIPS: AtomicBool = AtomicBool::new(false);

/// 最多用多少内存、多久没有动静就是卡住了。
fn bounds() -> (u64, Duration) {
    if WITH_TRIPS.load(Ordering::Relaxed) {
        (512 << 20, Duration::from_secs(3))
    } else {
        (MEMORY, Duration::from_secs(30))
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 要放在 `main` 的开头：这一份程序若是开来当解码进程的，就在这里做完退出，不往下走。
/// 从这以后，ffmpeg 都在另开的进程里运行。
pub fn host() {
    child();
    EMBEDDED.store(true, Ordering::Relaxed);
}

/// [`host`] 的前一半：是开来当解码进程的就去做，不是就什么都不做。
pub fn child() {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|a| a == ARG) {
        let trips = args.next().is_some_and(|a| a == TRIPS);
        let done = std::panic::catch_unwind(|| serve(trips));
        std::process::exit(if done.is_ok_and(|r| r.is_ok()) {
            0
        } else {
            101
        });
    }
}

/// 测试用：以后开的解码进程听 [`crate::works::TRIP`]，内存和耐心都少一些。
pub fn allow_trips() {
    WITH_TRIPS.store(true, Ordering::Relaxed);
}

// ---------- 解码进程那边 ----------

/// 那边写话用的一头，连同是不是正在干活：回了话就不能再说“还在走”。
struct Mouth {
    out: Conn<io::Empty, File>,
    busy: bool,
}

/// 那边给主程序写东西的地方。
struct Desk<'a> {
    from: Shared,
    ear: &'a mut Conn<File, io::Sink>,
    mouth: &'a Mutex<Mouth>,
}

impl Room for Desk<'_> {
    fn take(&mut self, n: usize) -> Option<&mut [u8]> {
        if n > self.from.len() {
            let ask = Out(vec![GROW]).size(n);
            lock(self.mouth).out.send(&ask.0, &[]).ok()?;
            let (b, _) = self.ear.recv().ok()?;
            let mut i = In(&b);
            self.from = given(&mut i, true)??;
        }
        self.from.bytes_mut()?.get_mut(..n)
    }
}

/// 话里送来的一块内存；没有送是 `None`。
fn given(i: &mut In, write: bool) -> Option<Option<Shared>> {
    let (handle, len) = (i.num()?, i.size()?);
    if len == 0 {
        return Some(None);
    }
    Some(Block::given(handle as u64, len).map(write).ok())
}

fn serve(trips: bool) -> io::Result<()> {
    use std::os::windows::io::AsHandle;
    let r = File::from(io::stdin().as_handle().try_clone_to_owned()?);
    let w = File::from(io::stdout().as_handle().try_clone_to_owned()?);
    let mut ear = Conn::new(r, io::sink());
    full_speed();
    let missing = specular_decode_host::sandbox::limit_resources(MEMORY);
    let status = specular_decode_host::sandbox::apply();
    let level = match status.level {
        SandboxLevel::Full if missing.is_empty() => 2,
        SandboxLevel::None => 0,
        _ => 1,
    };
    let mouth = Arc::new(Mutex::new(Mouth {
        out: Conn::new(io::empty(), w),
        busy: false,
    }));
    let hello = Out::default().num(level).text(&status.detail);
    lock(&mouth).out.send(&hello.0, &[])?;
    beat(&mouth)?;

    let mut works = Works::default();
    works.trips = trips;
    let mut to: Option<Shared> = None;
    let mut from = Block::new(1)?.map(true)?;
    loop {
        let Ok((b, _)) = ear.recv() else {
            // 主程序走了。
            return Ok(());
        };
        let bad = || io::Error::from(io::ErrorKind::InvalidData);
        let mut i = In(&b);
        if let Some(new) = given(&mut i, false).ok_or_else(bad)? {
            to = Some(new);
        }
        if let Some(new) = given(&mut i, true).ok_or_else(bad)? {
            from = new;
        }
        let movie = given(&mut i, false).ok_or_else(bad)?.map(Data::Shared);
        let n = i.size().ok_or_else(bad)?;
        let data = match &to {
            Some(t) => t.bytes().get(..n).ok_or_else(bad)?,
            None => &[],
        };
        lock(&mouth).busy = true;
        let mut desk = Desk {
            from,
            ear: &mut ear,
            mouth: &mouth,
        };
        let r = works.answer(i.0, data, movie, &mut desk);
        from = desk.from;
        let answer = match r {
            Ok(o) => [&[DONE][..], &o.0].concat(),
            Err(e) => Out(vec![FAILED]).text(&e).0,
        };
        let mut m = lock(&mouth);
        m.busy = false;
        m.out.send(&answer, &[])?;
    }
}

/// 拆一个大文件要很久：只要还在往前走，就隔一会儿说一声。
fn beat(mouth: &Arc<Mutex<Mouth>>) -> io::Result<()> {
    let mouth = Arc::clone(mouth);
    let run = move || {
        let mut last = ffmpeg::moved();
        loop {
            std::thread::sleep(Duration::from_secs(1));
            let now = ffmpeg::moved();
            let mut m = lock(&mouth);
            if m.busy && now != last && m.out.send(&[BUSY], &[]).is_err() {
                return;
            }
            last = now;
        }
    };
    specular_thread::builder("ff-beat").spawn(run).map(drop)
}

/// 没有窗口的进程，Windows 会放到省电的核上慢慢跑；说明白这里要全速。
fn full_speed() {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Threading::{
        PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        PROCESS_POWER_THROTTLING_STATE, ProcessPowerThrottling, SetProcessInformation,
    };
    let how = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: 0,
    };
    // SAFETY: 句柄是代表本进程的常量；结构和长度是这一项要的，只在调用期间读。
    #[allow(unsafe_code)]
    let _ = unsafe {
        SetProcessInformation(
            HANDLE(-1isize as *mut _),
            ProcessPowerThrottling,
            (&raw const how).cast(),
            size_of_val(&how) as u32,
        )
    };
}

// ---------- 主程序这边 ----------

/// 那边没有回话：停了，或者卡住被关掉了。
#[derive(Debug)]
pub struct Lost(pub String);

impl From<io::Error> for Lost {
    fn from(e: io::Error) -> Lost {
        Lost(match e.kind() {
            io::ErrorKind::TimedOut => "it did not answer in time".into(),
            io::ErrorKind::UnexpectedEof | io::ErrorKind::BrokenPipe => "it stopped".into(),
            _ => e.to_string(),
        })
    }
}

struct Helper {
    conn: Conn<ChildStdout, ChildStdin>,
    child: std::process::Child,
    job: Arc<Job>,
    /// 这边写、那边读的，和那边写、这边读的。
    to: Shared,
    from: Shared,
    /// 还没告诉那边的。
    fresh: (u64, u64),
}

fn command() -> io::Result<Command> {
    let mut c = Command::new(std::env::current_exe()?);
    c.arg(ARG);
    if WITH_TRIPS.load(Ordering::Relaxed) {
        c.arg(TRIPS);
    }
    c.env_clear();
    // 系统自己要用的；`LOCALAPPDATA` 是放受限进程的文件夹的地方，没有它启动不了。
    let pass = ["SystemRoot", "windir", "SystemDrive", "LOCALAPPDATA"];
    for (k, v) in pass.iter().filter_map(|k| Some((k, std::env::var_os(k)?))) {
        c.env(k, v);
    }
    // 受限的进程进不了主程序所在的文件夹。
    if let Some(root) = std::env::var_os("SystemRoot") {
        c.current_dir(PathBuf::from(root).join("System32"));
    }
    c.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    Ok(c)
}

impl Helper {
    fn start() -> Result<Helper, Lost> {
        let t = Instant::now();
        let how = win::Options {
            memory_limit: bounds().0,
            confine: true,
        };
        let (mut child, job) = win::spawn(&mut command()?, &how)?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(Lost("it has no pipes".into()));
        };
        let killer = Arc::clone(&job);
        let mut conn = Conn::with_watchdog(stdout, stdin, move || killer.terminate())?;
        conn.set_timeout(Some(START))?;
        let (hello, _) = conn.recv()?;
        let mut i = In(&hello);
        let (level, detail) = (i.num().unwrap_or(0), i.text().unwrap_or_default());
        if level == 0 {
            job.terminate();
            return Err(Lost(format!("it is not confined ({detail})")));
        }
        if level == 1 {
            specular_log::warn!(target: specular_log::DECODE, "ffmpeg: partly confined ({detail})");
        }
        let ((to, h1), (from, h2)) = (Helper::to(&child, ROOM)?, Helper::from(&child, ROOM)?);
        specular_log::debug!(
            target: specular_log::DECODE,
            "ffmpeg: process {} started in {:.1} ms ({detail})",
            child.id(),
            t.elapsed().as_secs_f64() * 1e3
        );
        Ok(Helper {
            conn,
            to,
            from,
            child,
            job,
            fresh: (h1, h2),
        })
    }

    /// 这边写、那边读的一块，和它在那边的号码。
    fn to(child: &std::process::Child, len: usize) -> io::Result<(Shared, u64)> {
        let b = Block::new(len)?;
        Ok((b.map(true)?, b.give(child, false)?))
    }

    /// 那边写、这边读的一块。
    fn from(child: &std::process::Child, len: usize) -> io::Result<(Shared, u64)> {
        let b = Block::new(len)?;
        Ok((b.map(false)?, b.give(child, true)?))
    }

    /// 说一句话，等回话。`data` 几段连着送过去；`most`：答案最多多大；`limit`：总共最多等多久。
    fn call(
        &mut self,
        ask: &Out,
        data: &[&[u8]],
        movie: Option<&Block>,
        most: usize,
        limit: Duration,
    ) -> Result<Result<Vec<u8>, String>, Lost> {
        let n = data.iter().map(|d| d.len()).sum::<usize>();
        if n > self.to.len() {
            (self.to, self.fresh.0) = Helper::to(&self.child, n.next_power_of_two())?;
        }
        let mut at = 0;
        for d in data {
            if !self.to.put(at, d) {
                return Err(Lost("no room for the request".into()));
            }
            at += d.len();
        }
        let part = |o: Out, h: u64, len: usize| match h {
            0 => o.num(0).size(0),
            h => o.num(h as i64).size(len),
        };
        let (to, from) = std::mem::take(&mut self.fresh);
        let mut o = part(Out::default(), to, self.to.len());
        o = part(o, from, self.from.len());
        o = match movie {
            Some(m) => part(o, m.give(&self.child, false)?, m.len),
            None => part(o, 0, 0),
        };
        o = o.size(n);
        o.0.extend_from_slice(&ask.0);

        let until = Instant::now() + limit;
        let patience = bounds().1;
        self.conn.set_timeout(Some(patience))?;
        self.conn.send(&o.0, &[])?;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            self.conn.set_timeout(Some(patience.min(left)))?;
            let (b, _) = self.conn.recv()?;
            let mut i = In(&b);
            match i.byte() {
                Some(DONE) => return Ok(Ok(i.0.to_vec())),
                Some(FAILED) => return Ok(Err(i.text().unwrap_or_default())),
                Some(BUSY) => {}
                Some(GROW) => {
                    let n = i.size().filter(|n| (1..=most).contains(n));
                    let n = n.ok_or_else(|| Lost("its answer is too large".into()))?;
                    let there;
                    (self.from, there) = Helper::from(&self.child, n)?;
                    let o = Out::default().num(there as i64).size(n);
                    self.conn.send(&o.0, &[])?;
                }
                _ => return Err(Lost("its answer makes no sense".into())),
            }
        }
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        self.job.terminate();
        let _ = self.child.wait();
    }
}

/// 闲着的，和从什么时候起闲着的。
static RESTING: Mutex<Vec<(Instant, Helper)>> = Mutex::new(Vec::new());
/// 有没有线程记着关掉闲久了的；只在拿着上面那把锁时改。
static TIDYING: AtomicBool = AtomicBool::new(false);

/// 用完的留着，给下一个用。
fn rest(h: Helper) {
    let gone = {
        let mut all = lock(&RESTING);
        all.push((Instant::now(), h));
        if !TIDYING.swap(true, Ordering::Relaxed) {
            let tidying = specular_thread::builder("ff-rest").spawn(tidy);
            TIDYING.store(tidying.is_ok(), Ordering::Relaxed);
        }
        (all.len() > IDLE).then(|| all.remove(0))
    };
    drop(gone);
}

fn tidy() {
    loop {
        std::thread::sleep(REST / 4);
        let mut all = lock(&RESTING);
        let old = all.iter().take_while(|(t, _)| t.elapsed() > REST).count();
        let gone: Vec<_> = all.drain(..old).collect();
        let empty = all.is_empty();
        if empty {
            TIDYING.store(false, Ordering::Relaxed);
        }
        drop(all);
        drop(gone);
        if empty {
            return;
        }
    }
}

/// 现在闲着几个。
pub fn resting() -> usize {
    lock(&RESTING).len()
}

/// 一条说话的线：那头是一个解码进程，或者就在这里。
pub struct Line(Option<End>);

enum End {
    Here(Box<Works>, Vec<u8>),
    Apart(Box<Helper>),
}

/// 要送过去的文件。
pub enum Film {
    Block(Block),
    Kept(Vec<u8>),
}

/// 影片整个送过去：文件给它一份只能读的，已经在内存里的就拷一份。
pub fn film(source: &Source) -> io::Result<Film> {
    let b = source.bytes();
    if !EMBEDDED.load(Ordering::Relaxed) {
        return Ok(Film::Kept(b.to_vec()));
    }
    // 只有确实是同一个文件才直接给：嵌在别的文件里的、还没下载完的都不行。
    let same = || {
        let whole = source.holds_file() && specular_core::fill::of_path(source.path()).is_none();
        let f = whole.then(|| File::open(source.path()).ok())??;
        let block = Block::file(&f).ok()?;
        (block.len == b.len() && f.metadata().ok()?.modified().ok() == source.modified())
            .then_some(block)
    };
    if let Some(block) = same() {
        return Ok(Film::Block(block));
    }
    let block = Block::new(b.len())?;
    let mut all = block.map(true)?;
    if !all.put(0, b) {
        return Err(io::ErrorKind::OutOfMemory.into());
    }
    Ok(Film::Block(block))
}

impl Line {
    pub fn open() -> Result<Line, String> {
        if !EMBEDDED.load(Ordering::Relaxed) {
            return Ok(Line(Some(End::Here(Box::default(), Vec::new()))));
        }
        let ready = lock(&RESTING).pop().map(|(_, h)| h);
        let h = match ready {
            Some(h) => h,
            None => Helper::start().map_err(|e| {
                specular_log::warn!(target: specular_log::DECODE, "ffmpeg: cannot start its process: {}", e.0);
                format!("the FFmpeg process cannot be started: {}", e.0)
            })?,
        };
        Ok(Line(Some(End::Apart(Box::new(h)))))
    }

    /// 说一句，等回话；`Err(Lost)` 之后这条线就断了。
    pub fn ask(
        &mut self,
        ask: &Out,
        data: &[&[u8]],
        film: Option<Film>,
    ) -> Result<Result<Vec<u8>, String>, Lost> {
        let op = ask.0.first().copied().and_then(Op::of);
        match &mut self.0 {
            None => Err(Lost("it stopped".into())),
            Some(End::Here(w, room)) => {
                let film = film.and_then(|f| match f {
                    Film::Kept(b) => Some(Data::Kept(b)),
                    Film::Block(b) => b.map(false).ok().map(Data::Shared),
                });
                Ok(w.answer(&ask.0, &data.concat(), film, room).map(|o| o.0))
            }
            Some(End::Apart(h)) => {
                let film = match film {
                    Some(Film::Block(b)) => Some(b),
                    _ => None,
                };
                let large = film.as_ref().map_or(0, |f| f.len as u64);
                let limit = match op {
                    // 只要还在往前走，大文件可以等；坏文件原地打转也有个头。
                    Some(Op::Read) => Duration::from_hours(2),
                    Some(Op::Movie) => Duration::from_secs(60 + (large >> 24)),
                    Some(Op::Heads) => Duration::from_mins(2),
                    _ => bounds().1,
                };
                let r = h.call(ask, data, film.as_ref(), LARGE, limit);
                if let Err(e) = &r {
                    specular_log::warn!(target: specular_log::DECODE, "ffmpeg: {op:?} lost: {}", e.0);
                    self.0 = None;
                }
                r
            }
        }
    }

    /// 上一句回话里大块的内容，从 `at` 起 `n` 个字节。
    pub fn body(&self, at: usize, n: usize) -> Option<Vec<u8>> {
        match self.0.as_ref()? {
            End::Here(_, room) => Some(room.get(at..at.checked_add(n)?)?.to_vec()),
            End::Apart(h) => h.from.get(at, n),
        }
    }

    /// 那边的进程号；就在这里做的是 `None`。
    pub fn process(&self) -> Option<u32> {
        match self.0.as_ref()? {
            End::Here(..) => None,
            End::Apart(h) => Some(h.child.id()),
        }
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        let Some(End::Apart(mut h)) = self.0.take() else {
            return;
        };
        // 太大的换成小的再留着，那边收到新的就放掉旧的。
        let mut close = || {
            if h.to.len() > KEEP {
                (h.to, h.fresh.0) = Helper::to(&h.child, ROOM)?;
            }
            if h.from.len() > KEEP {
                (h.from, h.fresh.1) = Helper::from(&h.child, ROOM)?;
            }
            let soon = Duration::from_secs(5);
            h.call(&Out::ask(Op::Close), &[], None, 0, soon).map(drop)
        };
        if close().is_ok() {
            rest(*h);
        }
    }
}
