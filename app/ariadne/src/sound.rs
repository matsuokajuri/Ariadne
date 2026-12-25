//! 声卡输出，用设置里选的设备，没选、没接上就用系统默认的。做法取自 Specular 的 `app/specular/src/sound.rs`（MIT）。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, StreamConfig};
use specular_video::audio::{AudioOutput, DeviceFormat, Render};

use crate::settings;

/// 声音流不能跨线程，所以单独占一个线程，直到播放器放手。
#[derive(Default)]
pub struct Speaker {
    lost: Arc<AtomicBool>,
    stop: Option<mpsc::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

fn build<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: &StreamConfig,
    mut render: Render,
    lost: Arc<AtomicBool>,
) -> Result<cpal::Stream, String> {
    let mut scratch: Vec<f32> = Vec::new();
    device
        .build_output_stream(
            config,
            move |data: &mut [T], info: &cpal::OutputCallbackInfo| {
                let ts = info.timestamp();
                let latency = ts.playback.duration_since(&ts.callback).unwrap_or_default();
                scratch.clear();
                scratch.resize(data.len(), 0.0);
                render(&mut scratch, Instant::now() + latency);
                for (d, s) in data.iter_mut().zip(&scratch) {
                    *d = T::from_sample(*s);
                }
            },
            move |e| {
                if matches!(
                    e,
                    cpal::StreamError::DeviceNotAvailable | cpal::StreamError::StreamInvalidated
                ) {
                    lost.store(true, Ordering::Relaxed);
                }
            },
            Some(Duration::from_secs(2)),
        )
        .map_err(|e| e.to_string())
}

/// 能出声的设备：编号和名字。要问一圈驱动，在后台叫。
pub fn devices() -> Vec<(String, String)> {
    let Ok(all) = cpal::default_host().output_devices() else {
        return Vec::new();
    };
    all.filter_map(|d| {
        let name = d.description().ok()?.name().to_owned();
        Some((d.id().ok()?.to_string(), name))
    })
    .collect()
}

fn chosen(host: &cpal::Host) -> Option<cpal::Device> {
    let id = settings::now().device.parse().ok()?;
    host.device_by_id(&id)
}

fn open(render: Render, lost: Arc<AtomicBool>) -> Result<(cpal::Stream, DeviceFormat), String> {
    let host = cpal::default_host();
    let device = chosen(&host)
        .or_else(|| host.default_output_device())
        .ok_or(t!("未找到音频输出设备"))?;
    let supported = device.default_output_config().map_err(|e| e.to_string())?;
    let c = supported.config();
    let stream = match supported.sample_format() {
        SampleFormat::F32 => build::<f32>(&device, &c, render, lost)?,
        SampleFormat::I16 => build::<i16>(&device, &c, render, lost)?,
        SampleFormat::U16 => build::<u16>(&device, &c, render, lost)?,
        SampleFormat::I32 => build::<i32>(&device, &c, render, lost)?,
        f => return Err(tf!("不支持音频设备的格式 {format}", format = f)),
    };
    stream.play().map_err(|e| e.to_string())?;
    let format = DeviceFormat {
        rate: c.sample_rate,
        channels: c.channels,
    };
    Ok((stream, format))
}

impl AudioOutput for Speaker {
    fn start(&mut self, render: Render, _source_channels: u16) -> Result<DeviceFormat, String> {
        let (stop, stopped) = mpsc::channel::<()>();
        let (tx, rx) = mpsc::channel();
        let lost = Arc::clone(&self.lost);
        let thread = specular_thread::builder("anim-sound")
            .spawn(move || match open(render, lost) {
                Ok((stream, format)) => {
                    let _ = tx.send(Ok(format));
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
                r
            }
            // 设备卡住：不等它，线程自己会结束。
            Err(_) => Err(t!("音频设备没有响应").into()),
        }
    }

    fn lost(&self) -> bool {
        self.lost.load(Ordering::Relaxed)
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
