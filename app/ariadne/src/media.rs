//! 系统的媒体控件：键盘上的媒体键，任务栏的媒体面板和锁定屏幕上的按钮。
//!
//! 放音乐、视频和 MIDI 的时候才登记，看图、看文档时收起来，不占着媒体键。Windows 把媒体键交给
//! 登记过的程序，所以程序不在最前面也管用。登记和更新都在自己的线程上做，界面不等它。
//! 封面只在内存里交过去，不写到硬盘上。做法参考 Specular 的 `specular-platform/src/media.rs`（MIT）。

use std::sync::mpsc;
use std::time::Duration;

use slint::{Rgba8Pixel, SharedPixelBuffer};
use specular_anim::Waker;

/// 按了系统的控件。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Press {
    Play,
    Pause,
    Next,
    Previous,
    /// 拖到了哪儿。
    Seek(Duration),
}

/// 放的是什么。
pub struct About {
    pub film: bool,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub cover: Option<SharedPixelBuffer<Rgba8Pixel>>,
}

/// 放到哪儿了。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct State {
    pub playing: bool,
    pub at: Duration,
    pub length: Duration,
    pub speed: f64,
    pub next: bool,
    pub previous: bool,
}

// 别的系统上还没有做。
#[cfg_attr(not(windows), allow(dead_code))]
enum Word {
    About(About),
    State(State),
    Off,
}

pub struct Panel {
    tx: mpsc::Sender<Word>,
    presses: mpsc::Receiver<Press>,
}

impl Panel {
    /// `window` 是主窗口的句柄。按了什么以后叫一声 `wake`。
    pub fn start(window: isize, wake: Waker) -> Panel {
        let (tx, rx) = mpsc::channel();
        let (press, presses) = mpsc::channel();
        #[cfg(windows)]
        specular_thread::spawn("ariadne-media", move || {
            // 系统里没有这一项的话，照样能放，只是媒体键不管用。
            if let Err(e) = smtc::run(window, &rx, press, wake) {
                eprintln!("系统媒体控件不可用：{e}");
            }
        });
        #[cfg(not(windows))]
        let _ = (window, wake, rx, press);
        Panel { tx, presses }
    }

    /// 换了一个文件。
    pub fn about(&self, a: About) {
        let _ = self.tx.send(Word::About(a));
    }

    pub fn state(&self, s: State) {
        let _ = self.tx.send(Word::State(s));
    }

    /// 不放了：从系统的控件里撤下来。
    pub fn off(&self) {
        let _ = self.tx.send(Word::Off);
    }

    /// 上次问过以后按了些什么。
    pub fn presses(&self) -> Vec<Press> {
        self.presses.try_iter().collect()
    }
}

/// 封面存成 BMP：系统认识，不用压缩。32 位一个像素，从上往下。
#[cfg_attr(not(windows), allow(dead_code))]
fn bitmap(p: &SharedPixelBuffer<Rgba8Pixel>) -> Vec<u8> {
    const HEAD: u32 = 14 + 40;
    let body = p.width() * p.height() * 4;
    let mut out = Vec::with_capacity((HEAD + body) as usize);
    out.extend(b"BM");
    for n in [HEAD + body, 0, HEAD, 40, p.width()] {
        out.extend(n.to_le_bytes());
    }
    // 高是负的：第一行在最上面。
    out.extend((-(p.height() as i32)).to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(32u16.to_le_bytes());
    for n in [0, body, 0, 0, 0, 0] {
        out.extend(n.to_le_bytes());
    }
    out.extend(p.as_slice().iter().flat_map(|c| [c.b, c.g, c.r, 255]));
    out
}

#[cfg(windows)]
mod smtc {
    use std::sync::mpsc;
    use std::time::Duration;

    use specular_anim::Waker;
    use windows::Foundation::{TimeSpan, TypedEventHandler};
    use windows::Media::{
        MediaPlaybackStatus as Status, MediaPlaybackType as Kind,
        PlaybackPositionChangeRequestedEventArgs as Dragged,
        SystemMediaTransportControls as Controls, SystemMediaTransportControlsButton as Button,
        SystemMediaTransportControlsButtonPressedEventArgs as Pressed,
        SystemMediaTransportControlsTimelineProperties as Timeline,
    };
    use windows::Storage::Streams::{
        DataWriter, InMemoryRandomAccessStream, RandomAccessStreamReference,
    };
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::WinRT::ISystemMediaTransportControlsInterop;
    use windows::core::{HSTRING, Result, factory};

    use super::{About, Press, State, Word, bitmap};

    #[allow(unsafe_code)]
    fn controls(window: isize) -> Result<Controls> {
        let interop = factory::<Controls, ISystemMediaTransportControlsInterop>()?;
        // SAFETY: 只交过去一个句柄。主窗口一直在，直到程序退出；句柄不对的话系统返回错误。
        unsafe { interop.GetForWindow(HWND(window as *mut _)) }
    }

    /// 时间在 Windows 里以 100 纳秒为单位。
    fn span(t: Duration) -> TimeSpan {
        TimeSpan {
            Duration: i64::try_from(t.as_nanos() / 100).unwrap_or(i64::MAX),
        }
    }

    pub(super) fn run(
        window: isize,
        rx: &mpsc::Receiver<Word>,
        presses: mpsc::Sender<Press>,
        wake: Waker,
    ) -> Result<()> {
        let c = controls(window)?;
        c.SetIsEnabled(false)?;
        c.SetIsPlayEnabled(true)?;
        c.SetIsPauseEnabled(true)?;
        c.SetIsStopEnabled(true)?;
        let (tx, up) = (presses.clone(), wake.clone());
        c.ButtonPressed(&TypedEventHandler::<Controls, Pressed>::new(
            move |_, args| {
                let Some(args) = args.as_ref() else {
                    return Ok(());
                };
                let press = match args.Button()? {
                    Button::Play => Press::Play,
                    // 没有“停止”：停住，位置留着。
                    Button::Pause | Button::Stop => Press::Pause,
                    Button::Next => Press::Next,
                    Button::Previous => Press::Previous,
                    _ => return Ok(()),
                };
                let _ = tx.send(press);
                up();
                Ok(())
            },
        ))?;
        c.PlaybackPositionChangeRequested(&TypedEventHandler::<Controls, Dragged>::new(
            move |_, args| {
                if let Some(args) = args.as_ref() {
                    let t = args.RequestedPlaybackPosition()?.Duration;
                    let t = Duration::from_nanos(u64::try_from(t).unwrap_or(0) * 100);
                    let _ = presses.send(Press::Seek(t));
                    wake();
                }
                Ok(())
            },
        ))?;
        let mut on = false;
        while let Ok(w) = rx.recv() {
            // 一次没说成，下次再说；不值得打扰人。
            let _ = match w {
                Word::About(a) => describe(&c, &a),
                Word::State(s) => {
                    let done = follow(&c, s);
                    if !std::mem::replace(&mut on, true) {
                        c.SetIsEnabled(true)?;
                    }
                    done
                }
                Word::Off => {
                    on = false;
                    retire(&c)
                }
            };
        }
        retire(&c)
    }

    fn retire(c: &Controls) -> Result<()> {
        c.SetPlaybackStatus(Status::Closed)?;
        let u = c.DisplayUpdater()?;
        u.ClearAll()?;
        u.Update()?;
        c.SetIsEnabled(false)
    }

    fn describe(c: &Controls, a: &About) -> Result<()> {
        let u = c.DisplayUpdater()?;
        // 上一首的封面、专辑不留给这一首。
        u.ClearAll()?;
        if a.film {
            u.SetType(Kind::Video)?;
            u.VideoProperties()?.SetTitle(&HSTRING::from(&a.title))?;
        } else {
            u.SetType(Kind::Music)?;
            let m = u.MusicProperties()?;
            m.SetTitle(&HSTRING::from(&a.title))?;
            m.SetArtist(&HSTRING::from(&a.artist))?;
            m.SetAlbumTitle(&HSTRING::from(&a.album))?;
        }
        if let Some(p) = &a.cover {
            u.SetThumbnail(&picture(&bitmap(p))?)?;
        }
        u.Update()
    }

    fn picture(bytes: &[u8]) -> Result<RandomAccessStreamReference> {
        let s = InMemoryRandomAccessStream::new()?;
        let w = DataWriter::CreateDataWriter(&s)?;
        w.WriteBytes(bytes)?;
        w.StoreAsync()?.join()?;
        w.DetachStream()?;
        s.Seek(0)?;
        RandomAccessStreamReference::CreateFromStream(&s)
    }

    fn follow(c: &Controls, s: State) -> Result<()> {
        c.SetPlaybackStatus(if s.playing {
            Status::Playing
        } else {
            Status::Paused
        })?;
        c.SetPlaybackRate(s.speed)?;
        c.SetIsNextEnabled(s.next)?;
        c.SetIsPreviousEnabled(s.previous)?;
        let t = Timeline::new()?;
        t.SetStartTime(span(Duration::ZERO))?;
        t.SetMinSeekTime(span(Duration::ZERO))?;
        t.SetEndTime(span(s.length))?;
        t.SetMaxSeekTime(span(s.length))?;
        t.SetPosition(span(s.at.min(s.length)))?;
        c.UpdateTimelineProperties(&t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covers_become_bitmaps() {
        let mut p = SharedPixelBuffer::<Rgba8Pixel>::new(3, 2);
        p.make_mut_slice()[0] = Rgba8Pixel::new(1, 2, 3, 0);
        let b = bitmap(&p);
        assert_eq!(b.len(), 54 + 3 * 2 * 4);
        assert_eq!(&b[..2], b"BM");
        assert_eq!(u32::from_le_bytes(b[2..6].try_into().unwrap()), 78);
        assert_eq!(i32::from_le_bytes(b[22..26].try_into().unwrap()), -2);
        // 蓝绿红，再加一个不透明。
        assert_eq!(&b[54..58], [3, 2, 1, 255]);
    }
}
