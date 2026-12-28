//! 每一帧都和 ffmpeg 8.1 解出来的比：每个文件旁边有一个同名加 `.crc` 的，是
//! `ffmpeg -i 文件 -fps_mode passthrough -f framecrc -` 的输出（只留校验值也行）。
//!
//! `tests/data` 里的是自己做的。别人的样本没有许可证，不放进仓库：`ARIADNE_PICTURES` 是它们所在的
//! 目录，没设就不测。xevd 0.8 按标准改过几处运算，用旧版的程序解 EVC Main 档次，会差几个像素。

#![cfg(windows)]

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use specular_core::Source;
use specular_video::mp4::Codec;

/// framecrc 用的那种 Adler-32：从 0 开始，不是从 1。
fn sum(planes: &[Vec<u8>]) -> u32 {
    let (mut a, mut b) = (0_u32, 0_u32);
    for x in planes.iter().flat_map(|p| p.chunks(5000)) {
        for v in x {
            a += u32::from(*v);
            b += a;
        }
        (a, b) = (a % 65521, b % 65521);
    }
    b << 16 | a
}

fn whole(path: &Path) {
    let name = path.display();
    let mut want: Vec<u32> = std::fs::read_to_string(format!("{name}.crc"))
        .unwrap()
        .lines()
        .filter(|l| !l.starts_with('#'))
        .map(|l| u32::from_str_radix(l.rsplit("0x").next().unwrap().trim(), 16).unwrap())
        .collect();
    let source = Arc::new(Source::open(path).unwrap());
    let movie = specular_video::parse_source(&source, true, None).unwrap();
    let (b, t) = (source.bytes(), movie.video.unwrap());
    assert!(matches!(t.codec, Some(Codec::Other(_))), "{name}");
    let own = specular_video::foreign::get().unwrap();
    let mut d = (own.pictures)(&t).unwrap();
    let from = Instant::now();
    let mut got = Vec::new();
    for (k, s) in t.samples.iter().enumerate() {
        let data = t.sample_data(b, s).unwrap();
        let next = |n: usize| -> Option<Cow<'_, [u8]>> { t.sample_data(b, t.samples.get(k + n)?) };
        if let Some(f) = d.decode_with(&data, &next).unwrap() {
            got.push((s.cts, f));
        }
    }
    let time = from.elapsed().as_secs_f64();
    let n = got.len();
    println!(
        "{name}：{n} 帧，{} 包，每秒 {:.0} 帧，{:?} {:?}",
        t.samples.len(),
        n as f64 / time,
        got[0].1.signal,
        t.samples
            .iter()
            .take(6)
            .map(|s| t.us(s.cts))
            .collect::<Vec<_>>(),
    );
    got.sort_by_key(|g| g.0);
    let sums: Vec<u32> = got.iter().map(|g| sum(&g.1.planes)).collect();
    // ffmpeg 自带的接法有时候丢开头或者末尾的几帧。
    let off = sums.iter().zip(&want).position(|(a, b)| a != b);
    let missing = want.iter().filter(|w| !sums.contains(w)).count();
    let more = sums.iter().filter(|w| !want.contains(w)).count();
    assert!(
        off.is_none() && sums.len() == want.len(),
        "{name}：{} 帧，应当 {}；第一处不同 {off:?}，少 {missing}，多 {more}",
        sums.len(),
        want.len()
    );
    // 从别的关键帧开始，画面还是那些。
    let keys: Vec<usize> = (1..t.samples.len())
        .filter(|k| t.samples[*k].sync)
        .collect();
    if let Some(k) = keys.get(keys.len() / 2) {
        d.reset();
        let at = |c: i64| got.iter().position(|g| g.0 == c).unwrap();
        for (i, s) in t.samples.iter().enumerate().skip(*k).take(t.settles + 20) {
            let f = d.decode(&t.sample_data(b, s).unwrap()).unwrap();
            if s.cts >= t.samples[(*k + t.settles).min(t.samples.len() - 1)].cts {
                // 有的包从头解也没有画面；关键帧前面的几帧要用到再前面的，解不出来，末尾就少几帧。
                let Some(f) = f else {
                    assert!(
                        i + t.settles >= t.samples.len() || got.iter().all(|g| g.0 != s.cts),
                        "{name}：跳到第 {k} 包后，第 {i} 包没有画面"
                    );
                    continue;
                };
                assert_eq!(sum(&f.planes), sums[at(s.cts)], "{name}：跳到第 {k} 包后");
            }
        }
    }
    want.clear();
}

const OWN: [&str; 3] = ["any-raw.avs2", "any-raw.evc", "any-evc.mp4"];

fn own(name: &str) -> PathBuf {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    here.join("tests").join("data").join(name)
}

#[test]
fn own_clips_match_ffmpeg() {
    specular_video::install();
    ariadne_codecs::install();
    for name in OWN {
        whole(&own(name));
    }
}

/// 坏了的流：可以没有画面，不能一直等下去。
#[test]
fn damaged_streams_come_to_an_end() {
    specular_video::install();
    ariadne_codecs::install();
    let mut all: Vec<PathBuf> = OWN.iter().map(|n| own(n)).collect();
    if let Some(dir) = std::env::var_os("ARIADNE_PICTURES") {
        let list = std::fs::read_dir(dir).unwrap().map(|f| f.unwrap().path());
        all.extend(list.filter(|p| p.extension().is_none_or(|e| e != "crc")));
    }
    let only = std::env::var("ARIADNE_ONLY").unwrap_or_default();
    all.retain(|p| p.to_string_lossy().contains(&only));
    for p in all {
        let mut bytes = std::fs::read(&p).unwrap();
        bytes.truncate(400_000);
        for k in 1..=ROUNDS {
            let mut b = bytes.clone();
            let mut x = k.wrapping_mul(7919);
            for _ in 0..[1, 4, 30][k as usize % 3] {
                x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let at = (x >> 8) as usize % b.len();
                b[at] = (x >> 4) as u8;
            }
            let (done, wait) = std::sync::mpsc::channel();
            let name = p.clone();
            specular_thread::spawn("broken", move || {
                let s = Arc::new(Source::from_vec("a", b));
                let movie = specular_video::parse_source(&s, true, None);
                let mut n = 0;
                if let Ok(m) = movie
                    && let Some(t) = &m.video
                    && let Ok(mut d) = (specular_video::foreign::get().unwrap().pictures)(t)
                {
                    let list: Vec<_> = t.samples.iter().take(60).collect();
                    for (i, one) in list.iter().enumerate() {
                        let next = |n: usize| t.sample_data(s.bytes(), list.get(i + n)?);
                        if let Some(b) = t.sample_data(s.bytes(), one) {
                            n += usize::from(matches!(d.decode_with(&b, &next), Ok(Some(_))));
                        }
                    }
                }
                let _ = done.send(n);
            });
            let got = wait.recv_timeout(Duration::from_secs(20));
            assert!(got.is_ok(), "{} 第 {k} 种坏法：{got:?}", name.display());
        }
    }
}

const ROUNDS: u32 = 40;

#[test]
fn local_samples_match_ffmpeg() {
    let Some(dir) = std::env::var_os("ARIADNE_PICTURES") else {
        return;
    };
    specular_video::install();
    ariadne_codecs::install();
    let only = std::env::var("ARIADNE_ONLY").unwrap_or_default();
    let mut bad = 0;
    for f in std::fs::read_dir(dir).unwrap() {
        let f = f.unwrap().path();
        let name = f.file_name().unwrap().to_string_lossy().into_owned();
        if !name.ends_with(".crc") && name.contains(&only) {
            bad += u32::from(std::panic::catch_unwind(|| whole(&f)).is_err());
        }
    }
    assert_eq!(bad, 0);
}
