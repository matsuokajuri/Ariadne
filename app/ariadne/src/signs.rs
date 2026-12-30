//! 带特效的字幕（ASS）在后台画：放着的时候先画好下一帧的，到时间换上，不拖慢画面。

use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use ariadne_read::ass::{Ass, Bytes, Piece, View};
use slint::{Rgba8Pixel, SharedPixelBuffer};
use specular_anim::Waker;
use specular_core::Source;

/// 画好的一块，位置是窗口里的物理像素。
#[derive(Clone)]
pub struct Sign {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub image: SharedPixelBuffer<Rgba8Pixel>,
}

impl Sign {
    /// 是不是同一块图（不比内容）。
    pub fn same(&self, o: &Sign) -> bool {
        (self.x, self.y, self.w, self.h) == (o.x, o.y, o.w, o.h)
            && self.image.as_bytes().as_ptr() == o.image.as_bytes().as_ptr()
    }
}

/// 要画的一刻。
#[derive(Clone, PartialEq)]
struct Ask {
    ms: i64,
    view: View,
    /// 跳到别处、换了大小就加一，以前要的都不算数。
    turn: u64,
    /// 画好了马上叫醒界面。
    hurry: bool,
}

/// 画好的一刻；和前一刻一样就没有内容。
struct Done {
    ms: i64,
    turn: u64,
    signs: Option<Vec<Sign>>,
}

#[derive(Default)]
struct Desk {
    want: Option<Ask>,
    done: VecDeque<Done>,
    busy: bool,
    gone: bool,
}

type Shared = Arc<(Mutex<Desk>, Condvar)>;

pub struct Painter {
    shared: Shared,
    turn: u64,
    view: View,
    /// 上次给出的是哪一刻，那时是不是在放。
    last: i64,
    live: bool,
}

fn lock(s: &Shared) -> MutexGuard<'_, Desk> {
    s.0.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Painter {
    pub fn new(ass: Arc<Ass>, wake: Waker) -> Painter {
        let shared = Shared::default();
        let theirs = Arc::clone(&shared);
        specular_thread::spawn("ariadne-signs", move || paint(&ass, &theirs, &wake));
        Painter {
            shared,
            turn: 0,
            view: View::default(),
            last: i64::MIN / 2,
            live: false,
        }
    }

    /// 下次一定重新给出。
    pub fn refresh(&mut self) {
        self.view = View::default();
    }

    /// 放到 `ms` 时该换上的；不用换就是 `None`。`next` 是下一帧的时间，没有就是停着的。
    pub fn at(&mut self, ms: i64, next: Option<i64>, view: &View) -> Option<Vec<Sign>> {
        let mut d = lock(&self.shared);
        let jumped = ms < self.last || ms > self.last + 1000;
        let anew = jumped || self.view != *view || self.live != next.is_some();
        self.live = next.is_some();
        if anew {
            self.turn += 1;
            self.view = *view;
            d.done.clear();
        }
        let mut show = None;
        while d
            .done
            .front()
            .is_some_and(|f| f.ms <= ms + 2 || next.is_none())
        {
            let Some(f) = d.done.pop_front().filter(|f| f.turn == self.turn) else {
                continue;
            };
            if f.signs.is_some() {
                show = f.signs;
            }
        }
        let moved = ms != self.last;
        self.last = ms;
        let want = match next {
            // 刚跳过来：先要眼前的。
            _ if anew => Some(ms),
            Some(n) => Some(n.max(ms)),
            None => moved.then_some(ms),
        };
        if let Some(at) = want {
            d.want = Some(Ask {
                ms: at,
                view: *view,
                turn: self.turn,
                hurry: anew || next.is_none(),
            });
            self.shared.1.notify_one();
        }
        show
    }

    /// 要的都画完了。
    #[cfg(feature = "script")]
    pub fn idle(&self) -> bool {
        let d = lock(&self.shared);
        d.want.is_none() && !d.busy && d.done.is_empty()
    }
}

impl Drop for Painter {
    fn drop(&mut self) {
        lock(&self.shared).gone = true;
        self.shared.1.notify_one();
    }
}

fn paint(ass: &Ass, shared: &Shared, wake: &Waker) {
    let mut turn = 0;
    // 上次画的，没变的块接着用，不用再传给显卡。
    let mut old: Vec<(Piece, Sign)> = Vec::new();
    loop {
        let mut d = lock(shared);
        d.busy = false;
        let ask = loop {
            if d.gone {
                return;
            }
            if let Some(a) = d.want.take() {
                break a;
            }
            d = shared.1.wait(d).unwrap_or_else(PoisonError::into_inner);
        };
        d.busy = true;
        drop(d);
        if ask.turn != turn {
            turn = ask.turn;
            ass.forget();
        }
        let signs = ass.draw(ask.ms, &ask.view).map(|pieces| {
            let new: Vec<(Piece, Sign)> = pieces
                .into_iter()
                .map(|p| {
                    let kept = old.iter().find(|(o, _)| *o == p).map(|(_, s)| s.clone());
                    let sign = kept.unwrap_or_else(|| Sign {
                        x: p.x,
                        y: p.y,
                        w: p.w,
                        h: p.h,
                        image: SharedPixelBuffer::clone_from_slice(&p.rgba, p.w, p.h),
                    });
                    (p, sign)
                })
                .collect();
            old = new;
            old.iter().map(|(_, s)| s.clone()).collect()
        });
        let mut d = lock(shared);
        d.done.push_back(Done {
            ms: ask.ms,
            turn: ask.turn,
            signs,
        });
        // 界面忙着的时候不攒太多。
        while d.done.len() > 32 {
            d.done.pop_front();
        }
        drop(d);
        if ask.hurry {
            wake();
        }
    }
}

/// 映射进来的片子里的一段，当字体用。
struct Within {
    movie: Arc<Source>,
    at: std::ops::Range<usize>,
}

impl AsRef<[u8]> for Within {
    fn as_ref(&self) -> &[u8] {
        self.movie.bytes().get(self.at.clone()).unwrap_or_default()
    }
}

fn is_font(name: &str) -> bool {
    let ext = name.rsplit('.').next().unwrap_or_default();
    ["ttf", "otf", "ttc", "otc"]
        .iter()
        .any(|e| ext.eq_ignore_ascii_case(e))
}

/// 附在片子（和 `.mks`）里的字体，和字幕旁边“fonts”文件夹里的。
pub fn fonts<'a>(movies: impl IntoIterator<Item = &'a Arc<Source>>, beside: &Path) -> Vec<Bytes> {
    let mut out: Vec<Bytes> = Vec::new();
    for m in movies {
        let all = m.bytes();
        let tags = specular_video::mkv::file_tags(all);
        for (name, mime, bytes) in tags.map(|t| t.attachments).unwrap_or_default() {
            let mime = mime.to_ascii_lowercase();
            let font = is_font(&name)
                || ["font", "truetype", "opentype"]
                    .iter()
                    .any(|w| mime.contains(w));
            let at = (bytes.as_ptr() as usize).checked_sub(all.as_ptr() as usize);
            if let Some(at) = at.filter(|_| font) {
                out.push(Arc::new(Within {
                    movie: Arc::clone(m),
                    at: at..at + bytes.len(),
                }));
            }
        }
    }
    let dir = beside.parent().unwrap_or(beside);
    for name in ["fonts", "字体"] {
        let Ok(list) = std::fs::read_dir(dir.join(name)) else {
            continue;
        };
        let files = list.flatten().map(|e| e.path());
        for f in files.filter(|p| is_font(&p.to_string_lossy())).take(500) {
            if let Ok(s) = Source::open(&f) {
                let n = s.bytes().len();
                out.push(Arc::new(Within {
                    movie: Arc::new(s),
                    at: 0..n,
                }));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ariadne_read::ass::{Film, Script};
    use std::time::{Duration, Instant};

    #[test]
    fn next_frame_is_ready_in_time() {
        let text = "[V4+ Styles]\n[Events]\n\
            Dialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,{\\move(0,0,300,0)}A\n\
            Dialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,B\n";
        let ass = Arc::new(Ass::new(Script::read(text), Vec::new()));
        let mut p = Painter::new(ass, Arc::new(|| {}));
        let view = View {
            film: Film {
                size: (384, 288),
                hd: false,
            },
            picture: [0.0, 0.0, 384.0, 288.0],
            seen: [0, 0, 384, 288],
            covered: 0.0,
            zoom: 1.0,
        };
        let wait = |p: &Painter| {
            let from = Instant::now();
            while lock(&p.shared).done.is_empty() && from.elapsed() < Duration::from_secs(20) {
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        // 停在 0.9 秒：没有字幕。
        assert!(p.at(900, None, &view).is_none());
        wait(&p);
        assert_eq!(p.at(900, None, &view).unwrap().len(), 0);
        // 放起来：先要眼前的，再要好 1.0 秒的，到了就换上。
        assert!(p.at(960, Some(1000), &view).is_none());
        wait(&p);
        assert_eq!(p.at(965, Some(1000), &view).unwrap().len(), 0);
        wait(&p);
        assert!(p.at(970, Some(1000), &view).is_none());
        let a = p.at(1000, Some(1040), &view).unwrap();
        assert_eq!(a.len(), 2);
        wait(&p);
        let b = p.at(1040, Some(1080), &view).unwrap();
        // 动了的换新的，没动的还是那一块。
        let kept = b.iter().filter(|s| a.iter().any(|o| o.same(s))).count();
        assert_eq!(kept, 1);
    }
}
