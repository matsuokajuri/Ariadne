//! 声卡输出，用设置里选的设备，没选、没接上就用系统默认的。做法取自 Specular 的 `app/specular/src/sound.rs`（MIT）。

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, StreamConfig};
use specular_video::audio::{AudioOutput, DeviceFormat, OutputDevice, Render};

use crate::settings;

/// 声音流不能跨线程，所以单独占一个线程，直到播放器放手。
#[derive(Default)]
pub struct Speaker {
    lost: Arc<AtomicBool>,
    pulse: Arc<Pulse>,
    opened: OutputDevice,
    stop: Option<mpsc::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Speaker {
    pub fn pulse(&self) -> Arc<Pulse> {
        Arc::clone(&self.pulse)
    }
}

/// 设备隔几毫秒就来要一次声音；很久没来要，就是电脑睡着了，或者设备停了。
#[derive(Debug, Default)]
pub struct Pulse {
    /// 上一次来要是什么时候，从程序开始算的毫秒数加一；零是还没来过。
    last: AtomicU64,
    /// 中间断过。
    broke: AtomicBool,
}

/// 隔这么久没来要，算断过。
const BREAK: Duration = Duration::from_millis(1500);

impl Pulse {
    fn at(now: Instant) -> u64 {
        static START: LazyLock<Instant> = LazyLock::new(Instant::now);
        let start = *START;
        now.saturating_duration_since(start).as_millis() as u64 + 1
    }

    fn beat(&self, now: Instant) {
        let now = Pulse::at(now);
        let last = self.last.swap(now, Ordering::Relaxed);
        if last != 0 && now.saturating_sub(last) > BREAK.as_millis() as u64 {
            self.broke.store(true, Ordering::Relaxed);
        }
    }

    /// 从上回问到现在，断过没有。同一次只说一回。
    pub fn broke(&self, now: Instant) -> bool {
        let last = self.last.load(Ordering::Relaxed);
        let now = Pulse::at(now);
        let late = last != 0 && now.saturating_sub(last) > BREAK.as_millis() as u64;
        if late {
            self.last.fetch_max(now, Ordering::Relaxed);
        }
        self.broke.swap(false, Ordering::Relaxed) || late
    }
}

fn build<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: &StreamConfig,
    mut render: Render,
    lost: Arc<AtomicBool>,
    pulse: Arc<Pulse>,
) -> Result<cpal::Stream, String> {
    let mut scratch: Vec<f32> = Vec::new();
    device
        .build_output_stream(
            config,
            move |data: &mut [T], info: &cpal::OutputCallbackInfo| {
                let ts = info.timestamp();
                let latency = ts.playback.duration_since(&ts.callback).unwrap_or_default();
                let now = Instant::now();
                pulse.beat(now);
                scratch.clear();
                scratch.resize(data.len(), 0.0);
                render(&mut scratch, now + latency);
                for (d, s) in data.iter_mut().zip(&scratch) {
                    *d = T::from_sample(*s);
                }
            },
            // 不管是哪一种，出了错 cpal 就不再放了。
            move |e| {
                eprintln!("音频设备停止工作：{e}");
                lost.store(true, Ordering::Relaxed);
            },
            Some(Duration::from_secs(2)),
        )
        .map_err(|e| e.to_string())
}

/// 能出声的设备：编号和名字；还有系统默认的是哪一个。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Devices {
    pub list: Vec<(String, String)>,
    pub usual: Option<String>,
}

fn id(d: &cpal::Device) -> Option<String> {
    Some(d.id().ok()?.to_string())
}

/// 和 Windows 里写的一样：“扬声器 (Realtek(R) Audio)”。只叫“扬声器”的话，几个设备分不清。
fn name(d: &cpal::Device) -> Option<String> {
    let d = d.description().ok()?;
    let full = d.extended().iter().find(|l| l.starts_with(d.name()));
    Some(full.map_or(d.name(), String::as_str).to_owned())
}

/// 要问一圈驱动，在后台叫。
fn devices() -> Devices {
    let host = cpal::default_host();
    let all = host.output_devices().into_iter().flatten();
    let own = missing().then(|| settings::now().device.clone());
    Devices {
        list: all
            .filter_map(|d| Some((id(&d)?, name(&d)?)))
            .filter(|(id, _)| own.as_ref() != Some(id))
            .collect(),
        usual: host.default_output_device().as_ref().and_then(id),
    }
}

/// 隔多久看一次设备有没有变。
const LOOK: Duration = Duration::from_secs(2);

/// 在后台看着有哪些设备。系统默认的换了，cpal 不会说，只能隔一会儿问一次；
/// 没有声音在放、设置页也没开着的时候不问。
pub struct Watch {
    on: Arc<AtomicBool>,
    poke: mpsc::Sender<()>,
}

impl Watch {
    /// 和上次不一样了就交给 `tell`。
    pub fn start(tell: impl Fn(Devices) + Send + 'static) -> Watch {
        let on = Arc::new(AtomicBool::new(false));
        let (poke, poked) = mpsc::channel();
        let ask = Arc::clone(&on);
        specular_thread::spawn("ariadne-devices", move || {
            let mut last = None;
            loop {
                let now = devices();
                if last.as_ref() != Some(&now) {
                    last = Some(now.clone());
                    tell(now);
                }
                let wait = if ask.load(Ordering::Relaxed) {
                    poked.recv_timeout(LOOK)
                } else {
                    poked
                        .recv()
                        .map_err(|_| mpsc::RecvTimeoutError::Disconnected)
                };
                if wait == Err(mpsc::RecvTimeoutError::Disconnected) {
                    return;
                }
            }
        });
        Watch { on, poke }
    }

    /// 要不要一直看着；刚开始看的时候马上问一次。
    pub fn keep(&self, on: bool) {
        if !self.on.swap(on, Ordering::Relaxed) && on {
            let _ = self.poke.send(());
        }
    }
}

/// 声音要换到哪儿去放。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    /// 设置里选的那个（又）接上了。
    Chosen,
    /// 系统默认的：原来的断开了，或者用户换了默认的。
    Usual,
}

/// 正在 `opened` 上放的声音要不要换地方。`chosen` 是设置里选的，空的是跟着系统。
pub fn decide(chosen: &str, opened: &str, all: &Devices) -> Option<Move> {
    let there = |id: &str| all.list.iter().any(|(i, _)| i == id);
    if !chosen.is_empty() && there(chosen) {
        return (opened != chosen).then_some(Move::Chosen);
    }
    let usual = all.usual.as_deref()?;
    (opened != usual).then_some(Move::Usual)
}

/// 检查用：让正开着的设备当作断开了；选定的那个在插回来以前找不到。
#[cfg(feature = "script")]
pub static UNPLUGGED: AtomicBool = AtomicBool::new(false);
#[cfg(feature = "script")]
pub static MISSING: AtomicBool = AtomicBool::new(false);

fn missing() -> bool {
    #[cfg(feature = "script")]
    return MISSING.load(Ordering::Relaxed);
    #[cfg(not(feature = "script"))]
    false
}

fn chosen(host: &cpal::Host) -> Option<cpal::Device> {
    if missing() {
        return None;
    }
    let id = settings::now().device.parse().ok()?;
    host.device_by_id(&id)
}

type Opened = (cpal::Stream, DeviceFormat, OutputDevice);

fn open(render: Render, lost: Arc<AtomicBool>, pulse: Arc<Pulse>) -> Result<Opened, String> {
    let host = cpal::default_host();
    let own = chosen(&host);
    let default = own.is_none();
    let device = own
        .or_else(|| host.default_output_device())
        .ok_or(t!("未找到音频输出设备"))?;
    let supported = device.default_output_config().map_err(|e| e.to_string())?;
    let c = supported.config();
    let stream = match supported.sample_format() {
        SampleFormat::F32 => build::<f32>(&device, &c, render, lost, pulse)?,
        SampleFormat::I16 => build::<i16>(&device, &c, render, lost, pulse)?,
        SampleFormat::U16 => build::<u16>(&device, &c, render, lost, pulse)?,
        SampleFormat::I32 => build::<i32>(&device, &c, render, lost, pulse)?,
        f => return Err(tf!("不支持音频设备的格式 {format}", format = f)),
    };
    stream.play().map_err(|e| e.to_string())?;
    let format = DeviceFormat {
        rate: c.sample_rate,
        channels: c.channels,
    };
    let opened = OutputDevice {
        id: id(&device).unwrap_or_default(),
        name: name(&device).unwrap_or_default(),
        default,
    };
    Ok((stream, format, opened))
}

impl AudioOutput for Speaker {
    fn start(&mut self, render: Render, _source_channels: u16) -> Result<DeviceFormat, String> {
        let (stop, stopped) = mpsc::channel::<()>();
        let (tx, rx) = mpsc::channel();
        let (lost, pulse) = (Arc::clone(&self.lost), self.pulse());
        let thread = specular_thread::builder("anim-sound")
            .spawn(move || match open(render, lost, pulse) {
                Ok((stream, format, opened)) => {
                    let _ = tx.send(Ok((format, opened)));
                    let _ = stopped.recv();
                    drop(stream);
                }
                Err(e) => {
                    let _ = tx.send(Err(e));
                }
            })
            .map_err(|e| e.to_string())?;
        match rx.recv_timeout(Duration::from_secs(3)) {
            Ok(r) => {
                self.stop = Some(stop);
                self.thread = Some(thread);
                r.map(|(format, opened)| {
                    self.opened = opened;
                    format
                })
            }
            // 设备卡住：不等它，线程自己会结束。
            Err(_) => Err(t!("音频设备没有响应").into()),
        }
    }

    fn lost(&self) -> bool {
        #[cfg(feature = "script")]
        if self.stop.is_some() && UNPLUGGED.swap(false, Ordering::Relaxed) {
            self.lost.store(true, Ordering::Relaxed);
        }
        self.lost.load(Ordering::Relaxed)
    }

    fn device(&self) -> OutputDevice {
        self.opened.clone()
    }
}

impl Drop for Speaker {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(names: &[&str], usual: Option<&str>) -> Devices {
        Devices {
            list: names.iter().map(|n| ((*n).into(), (*n).into())).collect(),
            usual: usual.map(Into::into),
        }
    }

    #[test]
    fn sound_follows_the_devices() {
        let both = all(&["音箱", "耳机"], Some("音箱"));
        assert_eq!(decide("", "音箱", &both), None);
        assert_eq!(decide("耳机", "耳机", &both), None);
        // 选了耳机，拔掉，再插回来。
        let one = all(&["音箱"], Some("音箱"));
        assert_eq!(decide("耳机", "耳机", &one), Some(Move::Usual));
        assert_eq!(decide("耳机", "音箱", &one), None);
        assert_eq!(decide("耳机", "音箱", &both), Some(Move::Chosen));
        // 跟着系统：系统默认的换了。
        let turned = all(&["音箱", "耳机"], Some("耳机"));
        assert_eq!(decide("", "音箱", &turned), Some(Move::Usual));
        // 选了的，不跟着系统换。
        assert_eq!(decide("音箱", "音箱", &turned), None);
        // 一个设备也没有：没处可换。
        assert_eq!(decide("", "音箱", &all(&[], None)), None);
        assert_eq!(decide("耳机", "耳机", &all(&[], None)), None);
    }

    #[test]
    fn a_long_silence_is_noticed_once() {
        let p = Pulse::default();
        let t = Instant::now();
        let after = |ms| t + Duration::from_millis(ms);
        assert!(!p.broke(after(60_000)), "还没开始放");
        p.beat(after(0));
        p.beat(after(10));
        assert!(!p.broke(after(500)));
        // 睡了一觉，界面先醒：声音随后再来要，不算又一次。
        assert!(p.broke(after(9_000)));
        p.beat(after(9_010));
        assert!(!p.broke(after(9_020)));
        // 声音先醒：来要过了，也还记得断过。
        p.beat(after(20_000));
        assert!(p.broke(after(20_010)));
        assert!(!p.broke(after(20_020)));
    }
}
