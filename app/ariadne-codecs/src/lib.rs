//! 播放引擎自己没有的解码器：
//!
//! - 老视频（WMV 7/8、微软 MPEG-4 v1–v3，也就是 DivX 3）和 WMA：用 Windows 自带的解码器；
//! - Dolby TrueHD 和 MLP：用 `truehd` 库自己解；
//! - RealVideo、RealAudio 和 DNxHD：用编进来的 ffmpeg 解码器，RealMedia 文件自己拆；
//! - 其余谁都放不了的编码、谁都不认识的容器：整个交给 ffmpeg（[`any`]）。
//!
//! ffmpeg 不在主程序里运行，而在一个碰不到文件和网络的进程里（[`helper`]）；`main` 开头要叫 [`host`]。

#[cfg(windows)]
pub mod any;
#[cfg(windows)]
mod far;
#[cfg(windows)]
mod ffmpeg;
#[cfg(windows)]
pub mod helper;
mod real;
#[cfg(windows)]
mod share;
mod truehd;
#[cfg(windows)]
pub mod wire;
#[cfg(windows)]
mod wmf;
#[cfg(windows)]
mod works;

use ariadne_ffmpeg as _;
use specular_video::foreign::{Decoders, OWN, Opened, Pictures};
use specular_video::mp4::{AudioCodec, AudioTrack, Codec, VideoTrack};

/// 要放在 `main` 的开头，见 [`helper::host`]。
pub fn host() {
    #[cfg(windows)]
    helper::host();
}

/// 装进播放引擎，程序开头调用一次。
pub fn install() {
    specular_video::foreign::install(Decoders {
        movie: real::movie,
        complete: real::complete,
        shows,
        pictures,
        sounds,
        #[cfg(windows)]
        rescue: any::rescue,
        #[cfg(windows)]
        last: any::last,
        #[cfg(windows)]
        tracks: any::tracks,
        #[cfg(windows)]
        name: any::name,
        #[cfg(not(windows))]
        rescue: |_, _, _| {},
        #[cfg(not(windows))]
        last: |_, _, _| None,
        #[cfg(not(windows))]
        tracks: |_| Vec::new(),
        #[cfg(not(windows))]
        name: |_| None,
    });
}

#[cfg(windows)]
fn shows(c: [u8; 4]) -> bool {
    matches!(&c, b"WMV1" | b"WMV2" | b"MP43" | b"MP42" | b"MPG4" | &OWN) || far::shows(c)
}

#[cfg(not(windows))]
fn shows(_: [u8; 4]) -> bool {
    false
}

#[cfg(windows)]
fn pictures(t: &VideoTrack) -> Result<Box<dyn Pictures>, String> {
    match t.codec {
        Some(Codec::Other(c)) if c == OWN || far::shows(c) => far::pictures(t),
        // 精简过的系统里没有这几个解码器，就用 ffmpeg 的。
        _ => match wmf::Video::new(t) {
            Ok(v) => Ok(Box::new(v)),
            Err(e) => far::pictures(t).map_err(|_| e),
        },
    }
}

#[cfg(not(windows))]
fn pictures(_: &VideoTrack) -> Result<Box<dyn Pictures>, String> {
    Err("only on Windows".into())
}

fn sounds(t: &AudioTrack, data: &[u8], multi: bool) -> Option<Result<Opened, String>> {
    match &t.codec {
        AudioCodec::Other([b'm', b'l', b'p', b'a' | b' '], _) => Some(truehd::open(t, data, multi)),
        #[cfg(windows)]
        AudioCodec::Other([b'W', b'M', b'A', b' ' | b'V'], _) => Some(wmf::sound(t)),
        #[cfg(windows)]
        AudioCodec::Other(OWN, _) => any::sounds(t, data),
        #[cfg(windows)]
        AudioCodec::Other(c, _) => far::sounds(*c, t),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use specular_video::foreign::Sounds;

    fn file(name: &str) -> Vec<u8> {
        std::fs::read(format!("{}/tests/data/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    /// 从头解一遍，记下每一包的声音从第几帧开始。
    fn whole(d: &mut dyn Sounds, t: &AudioTrack, b: &[u8]) -> (Vec<f32>, Vec<usize>) {
        let (mut out, mut starts) = (Vec::new(), Vec::new());
        for s in &t.samples {
            starts.push(out.len());
            d.decode(&t.sample_data(b, s).unwrap(), &mut out).unwrap();
        }
        d.flush(&mut out);
        (out, starts)
    }

    /// 跳到中间接着放：声音要和从头放到那里的一样，也不能错开。
    fn jumps(name: &str, multi: bool, channels: u16, rate: u32) {
        let b = file(name);
        let m = specular_video::parse_movie(&b, true).unwrap();
        let t = m.audio.unwrap();
        let (mut d, ch, hz) = sounds(&t, &b, multi).unwrap().unwrap();
        assert_eq!((ch, hz), (channels, rate), "{name}");
        let (all, starts) = whole(&mut *d, &t, &b);
        let peak = all.iter().fold(0f32, |a, v| a.max(v.abs()));
        assert!((0.3..=1.0).contains(&peak), "{name} {peak}");
        for k in [
            t.samples.len() / 3,
            t.samples.len() / 2,
            t.samples.len() * 3 / 4,
        ] {
            let at = t.samples[k].dts as f64 * f64::from(hz) / f64::from(t.timescale);
            let real = starts[k] / usize::from(ch);
            // 解码器自己说晚多少，播放器就跳过多少，补上以后和标的时间对得上（标的只到毫秒）。
            let meant = real as f64 + d.lag() as f64;
            assert!(
                (at - meant).abs() < 60.0,
                "{name} 第 {k} 包：标的 {at}，补完 {meant}"
            );
            d.reset();
            let mut skip = Vec::new();
            for s in &t.samples[k.saturating_sub(d.preroll())..k] {
                d.decode(&t.sample_data(&b, s).unwrap(), &mut skip).unwrap();
            }
            let mut got = Vec::new();
            for s in t.samples[k..].iter().take(3) {
                d.decode(&t.sample_data(&b, s).unwrap(), &mut got).unwrap();
            }
            let n = got.len().min(all.len() - starts[k]);
            // 语音编码靠记着前面的声音，刚跳过去会有一点不同。
            let close = if name.contains("voice") { 0.5 } else { 1e-3 };
            let off = (0..n)
                .filter(|&i| (got[i] - all[starts[k] + i]).abs() > close)
                .count();
            assert!(n > 0 && off == 0, "{name} 第 {k} 包：{off}/{n} 不一样");
        }
    }

    #[test]
    fn truehd_plays_and_seeks() {
        jumps("truehd.mka", false, 2, 48_000);
        jumps("truehd.mka", true, 6, 48_000);
        jumps("truehd96.thd", true, 2, 96_000);
        jumps("mlp.mlp", false, 2, 44_100);
    }

    #[cfg(windows)]
    #[test]
    fn wma_plays_and_seeks() {
        jumps("wma2.wma", false, 2, 44_100);
        jumps("wma1.wma", false, 2, 44_100);
        jumps("wma-22k.wma", false, 1, 22_050);
        jumps("wma-pool.wma", false, 2, 44_100);
        jumps("wma-pro.wma", false, 6, 48_000);
        jumps("wma-voice.wma", false, 1, 16_000);
    }

    #[cfg(windows)]
    #[test]
    fn old_video_plays_and_seeks() {
        for name in ["wmv7.wmv", "wmv8.wmv", "divx3.avi", "mp42.avi"] {
            let b = file(name);
            let m = specular_video::parse_movie(&b, true).unwrap();
            let t = m.video.unwrap();
            let mut d = pictures(&t).unwrap();
            let show = |d: &mut dyn Pictures, k: usize| {
                let s = t.sample_data(&b, &t.samples[k]).unwrap();
                d.decode(&s).unwrap().expect(name).planes
            };
            let all: Vec<_> = (0..t.samples.len()).map(|k| show(&mut *d, k)).collect();
            assert_eq!(all.len(), 20, "{name}");
            // 测试图最左边是红的：亮度约 81，蓝 90，红 240。
            let y = all[0][0][40 * 96 + 5];
            assert!((70..95).contains(&y), "{name} {y}");
            let row = if all[0][1].len() == 48 * 64 { 40 } else { 20 };
            let (u, v) = (all[0][1][row * 48 + 3], all[0][2][row * 48 + 3]);
            assert!((75..105).contains(&u) && v > 215, "{name} {u} {v}");
            for k in (0..t.samples.len()).filter(|&k| t.samples[k].sync) {
                d.reset();
                for (i, want) in all.iter().enumerate().skip(k).take(4) {
                    assert!(show(&mut *d, i) == *want, "{name} 跳到 {k} 后第 {i} 帧不对");
                }
            }
        }
    }

    /// 画面按显示顺序、每帧的时间都和 ffmpeg 解出来的一样（校验值是它的输出算的）。
    /// `rv40.rmvb` 是照格式造的：一帧拆成几片、一包几帧、每两帧参考帧之间夹两个 B 帧。
    #[cfg(windows)]
    #[test]
    fn real_and_avid_pictures_match_ffmpeg() {
        install();
        let sum = |all: &[[Vec<u8>; 3]]| {
            all.iter()
                .flatten()
                .flatten()
                .fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
                    (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3)
                })
        };
        for (name, count, step, want) in [
            ("rv40.rmvb", 25, 40, 0xb84e_f17d_432a_bf81),
            ("rv20.rm", 20, 40, 0x259d_f998_03a2_8827),
            ("dnxhr.mov", 3, 40, 0x1a5b_79a0_aaf0_2133_u64),
        ] {
            let b = file(name);
            let t = specular_video::parse_movie(&b, true)
                .unwrap()
                .video
                .unwrap();
            let mut d = pictures(&t).unwrap();
            let mut all: Vec<_> = t
                .samples
                .iter()
                .map(|s| {
                    let p = d.decode(&t.sample_data(&b, s).unwrap()).unwrap();
                    let p = p.expect(name);
                    assert_eq!(p.signal.unwrap().full_range, name == "dnxhr.mov");
                    (t.us(s.cts) / 1000, p.planes)
                })
                .collect();
            all.sort_by_key(|p| p.0);
            let times: Vec<i64> = all.iter().map(|p| p.0).collect();
            let even: Vec<i64> = (0..count).map(|k| k * step).collect();
            assert_eq!(times, even, "{name}");
            let planes: Vec<_> = all.into_iter().map(|p| p.1).collect();
            assert_eq!(sum(&planes), want, "{name}");
        }
    }

    /// 打散存放的声音要排回原样：长度和总的响度都和 ffmpeg 一样。
    #[cfg(windows)]
    #[test]
    fn real_sound_matches_ffmpeg() {
        install();
        for (name, code, count, loud) in [
            ("ra288.ra", b"28_8", 57_600, 2.519_669_5),
            ("sipr.mka", b"sipr", 69_120, 0.021_793_01),
            // 随机内容，一多半是坏块：补静音，长度不能短。
            ("rv40.rmvb", b"cook", 98_304, 0.0),
        ] {
            let b = file(name);
            let m = specular_video::parse_movie(&b, true).unwrap();
            let t = m.audio.unwrap();
            let AudioCodec::Other(c, _) = t.codec else {
                panic!("{name}")
            };
            assert_eq!(&c, code, "{name}");
            let (mut d, ..) = sounds(&t, &b, false).unwrap().unwrap();
            let (all, _) = whole(&mut *d, &t, &b);
            assert_eq!(all.len(), count, "{name}");
            let power = all.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>();
            let got = (power / all.len() as f64).sqrt();
            assert!(
                loud == 0.0 || (got / loud - 1.0).abs() < 1e-3,
                "{name} {got}"
            );
        }
        let b = file("ra288.ra");
        let m = specular_video::parse_movie(&b, true).unwrap();
        assert_eq!(m.tags[0], ("TITLE".into(), "老歌".into()));
        assert_eq!(m.duration_us, Some(7_200_000));
    }

    /// 坏文件、半截文件都不能让程序崩掉。
    #[test]
    fn broken_real_files_do_not_panic() {
        install();
        for name in ["rv40.rmvb", "rv20.rm", "ra288.ra", "sipr.mka"] {
            let whole = file(name);
            for k in 1..60 {
                let _ = specular_video::parse_movie(&whole[..whole.len() * k / 60], true);
                let mut b = whole.clone();
                let mut x = k as u32 * 7919;
                for _ in 0..40 {
                    x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                    let at =
                        (x >> 8) as usize % b.len().min(if k % 2 == 0 { 600 } else { 1 << 30 });
                    b[at] = x as u8;
                }
                let Ok(m) = specular_video::parse_movie(&b, true) else {
                    continue;
                };
                if let Some(t) = &m.video
                    && let Ok(mut d) = pictures(t)
                {
                    for s in &t.samples {
                        if let Some(b) = t.sample_data(&b, s) {
                            let _ = d.decode(&b);
                        }
                    }
                }
                if let Some(t) = &m.audio
                    && let Some(Ok((mut d, ..))) = sounds(t, &b, false)
                {
                    let mut out = Vec::new();
                    for s in &t.samples {
                        if let Some(b) = t.sample_data(&b, s) {
                            let _ = d.decode(&b, &mut out);
                            out.clear();
                        }
                    }
                }
            }
        }
    }
}
