//! 不带界面，只用后端打开文件：信息、首帧、翻页、连续视频帧、整段声音。
use std::sync::Arc;
use std::time::Instant;

use specular_core::{CancelToken, Source};
use specular_decode::{DecodeRequest, Frames, Registry};

type Prints = Vec<(u32, u64)>;

/// 一帧画面的指纹。
fn print(r: &specular_core::Raster) -> u64 {
    let bytes = match r.layout {
        specular_core::PixelLayout::Yuv(e) => e.sample_bytes(),
        _ => 4,
    };
    let mut h = 0xcbf2_9ce4_8422_2325_u64;
    let mut eat = |b: u8| h = (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
    for p in r.planes.iter() {
        p.width.to_le_bytes().into_iter().for_each(&mut eat);
        let row = p.width as usize * bytes;
        for y in 0..p.height as usize {
            p.data[y * p.stride..][..row].iter().for_each(|b| eat(*b));
        }
    }
    h
}

fn frames(path: &str, hardware: bool) -> Result<specular_video::play::VideoFrames, String> {
    specular_hwdec::set_enabled(hardware);
    let src = Arc::new(Source::open(path).map_err(|e| e.to_string())?);
    let format = Registry::default()
        .open(src.clone())
        .map_err(|e| e.to_string())?
        .info()
        .format;
    let v = specular_video::session::open(src, format).map_err(|e| e.to_string())?;
    v.video_frames().map_err(|e| e.to_string())
}

/// 跳到第 `at` 帧（`None`：从头），往下解 `n` 帧。
fn run(f: &mut dyn Frames, at: Option<u32>, n: usize) -> Result<Prints, String> {
    let c = CancelToken::new();
    if let Some(at) = at {
        f.seek(at).map_err(|e| e.to_string())?;
    }
    let mut out = Vec::new();
    while out.len() < n
        && let Some(r) = f.next_frame(&c)
    {
        let r = r.map_err(|e| e.to_string())?;
        out.push((r.index, print(&r.raster)));
    }
    Ok(out)
}

/// 每帧画面的指纹；`seeks` 是连续解完之后再跳去看的几帧。
fn prints(
    path: &str,
    hardware: bool,
    seeks: &[f64],
) -> Result<(String, Vec<u64>, Prints, f64), String> {
    let mut f = frames(path, hardware)?;
    let name = f.backend().to_string();
    let t = Instant::now();
    let all = run(&mut f, None, usize::MAX)?;
    let fps = all.len() as f64 / t.elapsed().as_secs_f64();
    let mut jumps = Vec::new();
    for k in seeks {
        jumps.extend(run(&mut f, Some((all.len() as f64 * k) as u32), 1)?);
    }
    Ok((name, all.into_iter().map(|a| a.1).collect(), jumps, fps))
}
/// 显卡解码和软件解码的每一帧是否一样，跳转后是否还一样。
fn same(path: &str) {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let seeks = [0.8, 0.1, 0.55, 0.5, 0.95, 0.0, 0.33];
    let (soft, hard) = (prints(path, false, &seeks), prints(path, true, &seeks));
    match (soft, hard) {
        (Ok(s), Ok(h)) => {
            // 跳转后的画面应当和从头连续解出来的同一帧一样。
            for (who, r) in [("软件", &s), ("硬件", &h)] {
                for (k, (i, print)) in seeks.iter().zip(&r.2) {
                    if s.1.get(*i as usize) != Some(print) {
                        println!("    {name}: {who}跳到 {k} 得到第 {i} 帧，画面不对");
                    }
                }
            }
            let differ = s.1.iter().zip(&h.1).filter(|(a, b)| a != b).count();
            let ok = differ == 0 && s.1.len() == h.1.len() && s.2 == h.2;
            println!(
                "{} {name}: {} {} 帧 {:.0} fps | {} {} 帧 {:.0} fps | 不同 {differ} 帧，跳转{}",
                if ok { "一致" } else { "不同！" },
                s.0,
                s.1.len(),
                s.3,
                h.0,
                h.1.len(),
                h.3,
                if s.2 == h.2 { "一致" } else { "不同" }
            );
        }
        (s, h) => println!("？ {name}: 软件 {:?} | 硬件 {:?}", s.err(), h.err()),
    }
}

/// 新打开后跳到每个位置，接着往下放，看哪些帧和从头解出来的不一样。
fn after_seek(path: &str) -> Result<(), String> {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let (_, all, _, _) = prints(path, false, &[])?;
    let n = all.len();
    for hardware in [false, true] {
        let mut bad = Vec::new();
        for at in (0..n).step_by((n / 12).max(1)) {
            let got = run(&mut frames(path, hardware)?, Some(at as u32), 45)?;
            let wrong = got.iter().filter(|(i, p)| all.get(*i as usize) != Some(p));
            if let Some((first, _)) = wrong.clone().next() {
                bad.push(format!("跳{at}:从{first}起{}帧", wrong.count()));
            }
        }
        let who = if hardware { "硬件" } else { "软件" };
        println!("{name} {who} 不对的 {bad:?}");
    }
    Ok(())
}
/// 按播放时的整条声音链路把文件变速渲染成 48 kHz 双声道 `f32` 原始数据。
fn tempo(input: &str, speed: f64, output: &str) -> Result<(), String> {
    use specular_video::audio::FakeOutput;
    let src = Arc::new(Source::open(input).map_err(|e| e.to_string())?);
    let out = FakeOutput::new(48_000, 2);
    let p = specular_video::session::open_sound(src, Box::new(out.clone()))
        .map_err(|e| format!("{e:?}"))?;
    p.set_speed(speed);
    p.play(std::time::Duration::ZERO);
    let t0 = Instant::now();
    let mut quiet = 0;
    for k in 0..200_000u64 {
        let more = p.wait_queued(12_000);
        let before = out.played.lock().len();
        out.pull(480, t0 + std::time::Duration::from_millis(10 * k));
        let silent = out.played.lock()[before..].iter().all(|&v| v == 0.0);
        quiet = if !more && silent { quiet + 1 } else { 0 };
        if quiet > 20 {
            break;
        }
    }
    let bytes: Vec<u8> = out
        .played
        .lock()
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    std::fs::write(output, bytes).map_err(|e| e.to_string())
}
fn main() {
    specular_video::install();
    let mut args = std::env::args().skip(1).peekable();
    if args.next_if_eq("--seek").is_some() {
        return args.for_each(|p| {
            if let Err(e) = after_seek(&p) {
                println!("{p}: {e}");
            }
        });
    }
    if args.next_if_eq("--tempo").is_some() {
        let a: Vec<String> = args.collect();
        let [i, v, o] = a.as_slice() else {
            return println!("--tempo 输入 倍速 输出");
        };
        return println!("{:?}", tempo(i, v.parse().unwrap_or(1.0), o));
    }
    if args.next_if_eq("--same").is_some() {
        return args.for_each(|p| same(&p));
    }
    let c = CancelToken::new();
    for path in std::env::args().skip(1) {
        let name = path.rsplit(['/', '\\']).next().unwrap_or(&path).to_string();
        let t = Instant::now();
        let src = match Source::open(&path) {
            Ok(s) => Arc::new(s),
            Err(e) => {
                println!("{name}: 读取失败 {e}");
                continue;
            }
        };
        let s = match Registry::default().open(src.clone()) {
            Ok(s) => s,
            Err(e) => {
                println!("{name}: 打不开 -> {e}");
                continue;
            }
        };
        let (w, h) = s.info().display_size();
        let format = s.info().format;
        let first = s.decode(&DecodeRequest::full(1), &c);
        let ms = t.elapsed().as_secs_f64() * 1e3;
        let first = match first {
            Ok(_) => "首图 OK".to_string(),
            Err(e) => format!("首图失败: {e}"),
        };
        println!(
            "{name}: {format:?} {w}x{h} | {first} {ms:.0} ms | 页数 {}",
            s.page_count()
        );
        if s.page_count() > 1 {
            let r = s
                .open_page(1)
                .and_then(|p| p.decode(&DecodeRequest::full(1), &c));
            println!(
                "    第 2 页: {}",
                r.map_or_else(|e| e.to_string(), |_| "OK".into())
            );
        }
        if s.animation().is_some() {
            match s.frames(1) {
                Ok(mut f) => {
                    let t = Instant::now();
                    let (mut n, mut err) = (0u32, None);
                    while let Some(r) = f.next_frame(&c) {
                        match r {
                            Ok(_) => n += 1,
                            Err(e) => {
                                err = Some(e.to_string());
                                break;
                            }
                        }
                    }
                    let fps = f64::from(n) / t.elapsed().as_secs_f64();
                    println!("    视频帧: {n} 帧, 解码 {fps:.0} fps, 错误 {err:?}");
                }
                Err(e) => println!("    视频帧失败: {e}"),
            }
        }
        if let Ok((movie, _)) = specular_video::session::sound_movie(&src)
            && let Some(a) = &movie.audio
        {
            match specular_video::audio::decode_track(a, &src) {
                Ok((pcm, ch, rate)) => {
                    let peak = pcm.iter().fold(0f32, |m, v| m.max(v.abs()));
                    let secs = pcm.len() as f64 / f64::from(ch.max(1)) / f64::from(rate.max(1));
                    println!("    声音: {secs:.2} 秒 {ch} 声道 {rate} Hz 峰值 {peak:.2}");
                }
                Err(e) => println!("    没声音: {e:?}"),
            }
        }
    }
}
