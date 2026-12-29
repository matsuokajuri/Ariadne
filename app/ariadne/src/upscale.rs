//! NVIDIA RTX 视频超分：视频放大着看时，由显卡驱动重建细节。
//!
//! 走驱动自己的 D3D11 视频处理器，不附带 NVIDIA 的任何组件。接口和 Chromium、mpv、VLC 用的是同一个
//! （`swap_chain_presenter.cc`、`vf_d3d11vpp.c`、`d3d11_scaler.cpp`）：给视频处理器的那一路设一个扩展。
//! 转好颜色的画面先抄进两边共用的贴图，处理完的那张直接交给界面，全程不绕回内存；谁先谁后由显卡上的
//! 栅栏排，界面不等。
//!
//! 驱动在片子太小、太大时照样回答“好”，却只做普通的放大。所以头几帧同一幅画面做两遍，真有差别才算
//! 起了作用；没有差别、显卡跟不上、哪一步出错，都退回原来的缩放。

use std::sync::mpsc;
use std::time::{Duration, Instant};

use slint::wgpu_30::wgpu;

type Size = (u32, u32);

/// 为什么没有起作用。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// 画面没有放大。
    Small,
    /// HDR 的片子先不处理。
    Hdr,
    /// 不是 RTX 显卡，或者驱动太旧。
    Unsupported,
    /// 界面没有走 DirectX 12，下次启动才行。
    Restart,
    /// 驱动对这么大的片子不起作用。
    Range,
    /// 显卡来不及。
    Slow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// 正在启用，还没看出有没有作用。
    Trying,
    On(Size, Size),
    Off(Why),
}

impl Status {
    pub fn text(self) -> String {
        let why = match self {
            Status::Trying => return t!("正在启用").into(),
            Status::On(a, b) => {
                let size = |s: Size| format!("{}×{}", s.0, s.1);
                return tf!("已生效，{from} → {to}", from = size(a), to = size(b));
            }
            Status::Off(w) => w,
        };
        let why = match why {
            Why::Small => t!("未生效：画面没有放大"),
            Why::Hdr => t!("未生效：不处理 HDR 和广色域视频"),
            Why::Unsupported => t!("未生效：需要 NVIDIA RTX 显卡和较新的驱动程序"),
            Why::Restart => t!("未生效：需要重新启动 Ariadne"),
            Why::Range => t!("未生效：显卡驱动不处理此分辨率的视频"),
            Why::Slow => t!("未生效：显卡来不及处理此视频"),
        };
        why.into()
    }
}

/// 拖着窗口的边、滚着滚轮时大小一直在变，停下来这么久才换。
const STEADY: Duration = Duration::from_millis(200);
/// 显卡一次最多处理到多大的边长。
const MOST: f32 = 8192.0;

/// `from` 那么大的画面在屏幕上占 `shown`，窗口是 `win`（都是实际像素）：该放大到多大。
/// 没有放大就不用。放得比窗口大很多时只处理到窗口的一倍半，再往上看不出来，显存却成倍地涨。
pub fn target(from: Size, shown: (f32, f32), win: (f32, f32)) -> Option<Size> {
    let (w, h) = (from.0 as f32, from.1 as f32);
    // 差一两个像素是取整来的。
    let bigger =
        shown.0 > w * 1.01 && shown.1 > h * 0.99 || shown.1 > h * 1.01 && shown.0 > w * 0.99;
    if !bigger || w < 1.0 || h < 1.0 {
        return None;
    }
    let most = |win: f32| (win * 1.5).min(MOST);
    let k = (most(win.0) / shown.0).min(most(win.1) / shown.1).min(1.0);
    let k = k.max((w / shown.0).max(h / shown.1).min(1.0));
    let even = |v: f32| ((v * k / 2.0).round() as u32 * 2).max(2);
    let to = (even(shown.0), even(shown.1));
    (to.0.max(to.1) as f32 <= MOST).then_some(to)
}

#[derive(Default)]
enum State {
    #[default]
    Idle,
    Opening(mpsc::Receiver<Option<driver::Upscaler>>),
    Ready(Box<driver::Upscaler>),
    Never(Why),
}

#[derive(Default)]
pub struct Upscale {
    state: State,
    status: Option<Status>,
    /// 正在用的：从多大放到多大。
    size: Option<(Size, Size)>,
    /// 窗口变了大小，想换成多大，从什么时候起。
    asked: Option<(Size, Instant)>,
    /// 这么大、隔这么久一帧的片子试过了，不行。
    refused: Option<(Size, Why, Pace)>,
    /// 停着的画面试了几次。
    tries: u32,
}

/// 画面走得多快。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pace {
    /// 停着。
    Still,
    /// 隔这么久一帧。
    Every(Duration),
}

impl Pace {
    /// 按这个快慢试过不行，现在是 `now`，还是不行：放慢了不少才值得再试。`Still` 是和快慢无关。
    fn holds(self, now: Pace) -> bool {
        match (self, now) {
            (Pace::Every(then), Pace::Every(now)) => now < then.mul_f32(1.2),
            _ => true,
        }
    }
}

/// 画面处理的结果。
enum Done {
    Picture(wgpu::Texture),
    /// 不行，记下原因。
    Refused(Why),
    /// 驱动出错，以后都不用了。
    Broken,
}

impl Upscale {
    /// 换了片子：显卡跟不跟得上要重新看。
    pub fn anew(&mut self) {
        self.size = None;
        self.asked = None;
        self.status = None;
        self.tries = 0;
        if self.refused.is_some_and(|r| r.1 == Why::Slow) {
            self.refused = None;
        }
    }

    /// 关掉了：显存还回去，设备留着，再打开时不用等。
    pub fn rest(&mut self) {
        self.anew();
        self.refused = None;
        if let State::Ready(u) = &mut self.state {
            u.forget();
        }
    }

    pub fn status(&self) -> Option<Status> {
        self.status
    }

    /// 显卡处理一帧用了多久（检查用）。
    #[cfg(feature = "script")]
    pub fn took(&self) -> Option<Duration> {
        #[cfg(windows)]
        if let State::Ready(u) = &self.state {
            return u.took();
        }
        None
    }

    /// 不处理，记下原因。
    pub fn off(&mut self, why: Why) {
        self.status = Some(Status::Off(why));
        self.size = None;
        self.asked = None;
    }

    /// 画面停着时，过一会儿还要再来看看：设备还没开好，或者还没看出有没有作用。
    pub fn restless(&self) -> bool {
        self.status == Some(Status::Trying) && self.tries < 40
    }

    /// 处理一帧，不行就是 `None`，照原来的办法缩放。`want` 是要放到多大。
    pub fn run(
        &mut self,
        (device, queue): (&wgpu::Device, &wgpu::Queue),
        picture: &wgpu::Texture,
        want: Option<Size>,
        pace: Pace,
    ) -> Option<wgpu::Texture> {
        let still = pace == Pace::Still;
        let from = (picture.width(), picture.height());
        let Some(want) = want else {
            self.off(Why::Small);
            return None;
        };
        if let Some((_, why, _)) = self.refused.filter(|r| r.0 == from && r.2.holds(pace)) {
            self.off(why);
            return None;
        }
        self.tries = if still { self.tries + 1 } else { 0 };
        if !self.ready(device) {
            return None;
        }
        let to = self.steady(from, want, still);
        let State::Ready(u) = &mut self.state else {
            return None;
        };
        let every = match pace {
            Pace::Every(t) => t,
            Pace::Still => Duration::MAX,
        };
        match u.run(device, queue, picture, to, every) {
            Done::Picture(t) => {
                self.status = Some(if u.proven() {
                    Status::On(from, to)
                } else {
                    Status::Trying
                });
                Some(t)
            }
            Done::Refused(why) => {
                u.forget();
                self.refused = Some((from, why, if why == Why::Slow { pace } else { Pace::Still }));
                self.off(why);
                None
            }
            Done::Broken => {
                self.state = State::Never(Why::Unsupported);
                self.off(Why::Unsupported);
                None
            }
        }
    }

    /// 设备开好了没有；没开过就在后台开，要两三百毫秒。
    fn ready(&mut self, device: &wgpu::Device) -> bool {
        if matches!(self.state, State::Idle) {
            let (tx, rx) = mpsc::channel();
            self.state = match driver::start(device) {
                Ok(open) => {
                    specular_thread::spawn("ariadne-upscale", move || {
                        let _ = tx.send(open());
                    });
                    State::Opening(rx)
                }
                Err(why) => State::Never(why),
            };
        }
        if let State::Opening(rx) = &self.state {
            match rx.try_recv() {
                Ok(Some(u)) => self.state = State::Ready(Box::new(u)),
                Err(mpsc::TryRecvError::Empty) => {
                    self.status = Some(Status::Trying);
                    return false;
                }
                Ok(None) | Err(_) => self.state = State::Never(Why::Unsupported),
            }
        }
        if let State::Never(why) = self.state {
            self.off(why);
            return false;
        }
        true
    }

    /// 大小还在变就先用着原来的，免得每一帧都换一批贴图。
    fn steady(&mut self, from: Size, want: Size, still: bool) -> Size {
        let now = Instant::now();
        let to = match (self.size, self.asked) {
            (Some((f, old)), _) if f == from && old != want && !still => match self.asked {
                Some((a, since)) if a == want => {
                    if now.duration_since(since) >= STEADY {
                        want
                    } else {
                        old
                    }
                }
                _ => {
                    self.asked = Some((want, now));
                    old
                }
            },
            _ => want,
        };
        if to == want {
            self.asked = None;
        }
        self.size = Some((from, to));
        to
    }
}

#[cfg(windows)]
#[allow(unsafe_code)] // UNSAFE.md
#[allow(
    clippy::multiple_unsafe_ops_per_block,
    reason = "填参数、调用、取结果是一回事，拆开反而看不出先后"
)]
mod driver;

#[cfg(not(windows))]
mod driver {
    use super::{Done, Duration, Size, Why, wgpu};

    pub struct Upscaler;

    pub fn start(_: &wgpu::Device) -> Result<impl FnOnce() -> Option<Upscaler> + Send, Why> {
        Err::<fn() -> Option<Upscaler>, Why>(Why::Unsupported)
    }

    impl Upscaler {
        pub fn forget(&mut self) {}

        pub fn proven(&self) -> bool {
            false
        }

        pub fn run(
            &mut self,
            _: &wgpu::Device,
            _: &wgpu::Queue,
            _: &wgpu::Texture,
            _: Size,
            _: Duration,
        ) -> Done {
            Done::Broken
        }
    }
}

#[cfg(test)]
mod tests;
