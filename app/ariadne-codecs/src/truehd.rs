//! Dolby TrueHD 和它的前身 MLP。

use ::truehd::process::PresentationType;
use ::truehd::process::describe::StreamDescription;
use ::truehd::process::stream::{StreamDecoder, StreamError};
use ::truehd::structs::channel::ChannelLabel as L;
use specular_video::foreign::{Opened, Sounds};
use specular_video::mp4::AudioTrack;

/// 开头读多少来弄清是什么流。
const HEAD: usize = 256 * 1024;

/// 一路声音在输出的哪几个位置，各占多少。
type Places = Vec<(usize, f32)>;

struct TrueHd {
    dec: StreamDecoder,
    presentation: usize,
    channels: usize,
    /// 上一次的声道名单和它对应的位置。
    labels: Vec<L>,
    places: Vec<Places>,
    /// 跳到中间要早几个样本开始解。
    preroll: usize,
}

/// 蓝光里 TrueHD 和给老设备听的 AC-3 混在同一路，后者跳过。
fn is_core(b: &[u8]) -> bool {
    b.starts_with(&[0x0B, 0x77]) && b.len() != 0xB77 * 2
}

pub fn open(t: &AudioTrack, data: &[u8], multi: bool) -> Result<Opened, String> {
    let mut head = Vec::new();
    for s in &t.samples {
        if let Some(b) = t.sample_data(data, s).filter(|b| !is_core(b)) {
            head.extend_from_slice(&b);
        }
        if head.len() > HEAD {
            break;
        }
    }
    let d = StreamDescription::from_bytes(&head)
        .map_err(|e| e.to_string())?
        .ok_or("no sync in the first frames")?;
    // 第 0 套是混音师自己做的双声道，后面几套是 5.1、7.1。第 3 套是全景声的对象，不需要。
    let had = |i: &usize| d.presentations.get(*i).and_then(|p| p.channels).is_some();
    let mut order = [2, 1, 0];
    if !multi {
        order.reverse();
    }
    let mut presentation = order.into_iter().find(had).unwrap_or(0);
    // 没有 7.1 的流，第 2 套只是第 1 套的别名，解码器只认本尊。
    while let Some(PresentationType::CopyOf(of)) = d
        .presentations
        .get(presentation)
        .map(|p| p.presentation_type)
        && of < presentation
    {
        presentation = of;
    }
    let count = d.presentations.get(presentation).map_or(0, |p| {
        p.channel_assignment
            .len()
            .max(p.channels.unwrap_or(0).into())
    });
    let channels = match count {
        0..=1 => 1,
        2 => 2,
        3..=6 => 6,
        _ => 8,
    };
    let dec = StreamDecoder::for_presentation(presentation).map_err(|e| e.to_string())?;
    // 同步点最多隔 128 个单元，一个单元 1/1200 秒，一个样本里有好几个单元。
    let seconds = t.duration as f64 / f64::from(t.timescale.max(1));
    let units = (seconds * 1200.0 / t.samples.len().max(1) as f64).max(1.0);
    let preroll = (200.0 / units).ceil().min(136.0) as usize;
    let sound = TrueHd {
        dec,
        presentation,
        channels,
        labels: Vec::new(),
        places: Vec::new(),
        preroll,
    };
    Ok((Box::new(sound), channels as u16, d.sampling_frequency))
}

/// 每个声道放到播放器的哪个位置（WAVE 的顺序：左、右、中、低音、后左、后右、侧左、侧右；
/// 5.1 时后两个就是环绕）。没有对应喇叭的分到旁边的两个。
fn place(l: L, channels: usize) -> Places {
    let half = std::f32::consts::FRAC_1_SQRT_2;
    match channels {
        1 => return vec![(0, 1.0)],
        2 => {
            return match l {
                L::L => vec![(0, 1.0)],
                L::R => vec![(1, 1.0)],
                _ => vec![(0, half), (1, half)],
            };
        }
        _ => {}
    }
    let (side, back) = if channels == 8 { (6, 4) } else { (4, 4) };
    match l {
        L::L | L::Tfl | L::Lw | L::Lsc => vec![(0, 1.0)],
        L::R | L::Tfr | L::Rw | L::Rsc => vec![(1, 1.0)],
        L::C | L::Tfc => vec![(2, 1.0)],
        L::LFE | L::LFE2 => vec![(3, 1.0)],
        L::Ls | L::Lsd | L::Tsl => vec![(side, 1.0)],
        L::Rs | L::Rsd | L::Tsr => vec![(side + 1, 1.0)],
        L::Lb | L::Tbl => vec![(back, 1.0)],
        L::Rb | L::Tbr => vec![(back + 1, 1.0)],
        L::Cb => vec![(back, half), (back + 1, half)],
        L::Tc => vec![(side, half), (side + 1, half)],
    }
}

impl Sounds for TrueHd {
    fn decode(&mut self, data: &[u8], out: &mut Vec<f32>) -> Result<(), String> {
        if is_core(data) {
            return Ok(());
        }
        let Self {
            dec,
            presentation,
            channels,
            labels,
            places,
            ..
        } = self;
        let (which, n) = (*presentation, *channels);
        let r = dec.push_bytes_with(data, |frame| {
            let Some(p) = frame.presentations.get(which) else {
                return Ok::<_, StreamError>(());
            };
            let d = p.decoded;
            if d.is_duplicate {
                return Ok(());
            }
            if *labels != d.channel_labels || places.is_empty() {
                labels.clone_from(&d.channel_labels);
                *places = labels.iter().map(|&l| place(l, n)).collect();
            }
            for row in &d.pcm_data[..d.sample_length] {
                let at = out.len();
                out.resize(at + n, 0.0);
                for (v, to) in row.iter().zip(places.iter()) {
                    for &(k, gain) in to {
                        out[at + k] += *v as f32 / 8_388_608.0 * gain;
                    }
                }
            }
            Ok(())
        });
        if let Err(e) = r {
            // 坏了一段：从下一个同步点接着放。
            specular_log::debug!(target: specular_log::DECODE, "TrueHD: {e}");
            dec.reset();
        }
        Ok(())
    }

    fn flush(&mut self, _: &mut Vec<f32>) {}

    fn reset(&mut self) {
        self.dec.reset();
    }

    fn preroll(&self) -> usize {
        self.preroll
    }
}
