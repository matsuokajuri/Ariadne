//! 把影音文件整个解一遍，写成裸数据，好和别的解码器比：`av 文件 输出前缀`。

use std::io::Write;
use std::sync::Arc;
use std::time::Instant;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // `ARIADNE_HERE=1`：不另开进程，好比较两种做法。
    if std::env::var_os("ARIADNE_HERE").is_none() {
        ariadne_codecs::host();
    }
    specular_video::install();
    ariadne_codecs::install();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [file, out] = &args[..] else {
        return Err("av 文件 输出前缀".into());
    };
    let source = Arc::new(specular_core::Source::open(file)?);
    let m = specular_video::parse_source(&source, true, None)?;
    if let Some(v) = &m.video {
        let own = ariadne_codecs::any::name(&v.config);
        let name = own.unwrap_or_else(|| v.codec.map(|c| c.name()).unwrap_or_default());
        println!(
            "画面 {name} {}x{} {} 帧，附加数据 {} 字节",
            v.width,
            v.height,
            v.samples.len(),
            v.config.len()
        );
        let t = Instant::now();
        match specular_video::vpx::Vpx::for_track(v) {
            Err(e) => println!("  打不开：{e}"),
            Ok(mut d) => {
                let mut f = std::io::BufWriter::new(std::fs::File::create(format!("{out}.yuv"))?);
                let mut n = 0;
                // 解出来是存放的顺序，写成显示的顺序；时间另外记一份（毫秒）。
                let mut wait = std::collections::BTreeMap::new();
                let mut times = String::new();
                for s in &v.samples {
                    let b = v.sample_data(source.bytes(), s).ok_or("没有数据")?;
                    if let Some(p) = d.decode(&b)? {
                        if n == 0 {
                            let rgb = p.signal.is_some_and(|s| s.matrix == Some(0));
                            let (w, h) = (p.width, p.height);
                            println!("  格式 {:?} {} {rgb} {w}x{h}", p.chroma, p.bit_depth);
                        }
                        n += 1;
                        wait.insert(s.cts, p.planes);
                    }
                    // B 帧最多往回几帧，攒够了就能写前面的。
                    while wait.len() > 8 {
                        let Some((at, p)) = wait.pop_first() else {
                            break;
                        };
                        times += &format!("{}\n", v.us(at) / 1000);
                        p.iter().try_for_each(|q| f.write_all(q))?;
                    }
                }
                println!("  解出 {n} 帧，{} 毫秒", t.elapsed().as_millis());
                for (at, p) in wait {
                    times += &format!("{}\n", v.us(at) / 1000);
                    p.iter().try_for_each(|q| f.write_all(q))?;
                }
                std::fs::write(format!("{out}.pts"), times)?;
                // 跳到每个关键帧再解几帧，要和从头解的一样。
                let sum = |p: Option<specular_hwdec::video::VideoFrame>| {
                    p.map(|p| {
                        p.planes
                            .iter()
                            .flatten()
                            .fold(7u64, |a, &b| a.wrapping_mul(31).wrapping_add(b.into()))
                    })
                };
                d.reset();
                let mut all = Vec::new();
                for s in &v.samples {
                    all.push(sum(
                        d.decode(&v.sample_data(source.bytes(), s).ok_or("没有数据")?)?
                    ));
                }
                let (mut jumps, mut bad) = (0, 0);
                for (i, _) in v.samples.iter().enumerate().filter(|(_, s)| s.sync) {
                    d.reset();
                    jumps += 1;
                    for (k, s) in v.samples.iter().enumerate().skip(i).take(5) {
                        let p =
                            sum(d.decode(&v.sample_data(source.bytes(), s).ok_or("没有数据")?)?);
                        bad += usize::from(p != all[k]);
                    }
                }
                println!("  跳转 {jumps} 次，不一样的 {bad} 帧");
            }
        }
    }
    if let Some(a) = &m.audio {
        println!(
            "声音 {} {} 声道 {} Hz，{} 包",
            ariadne_codecs::any::name(&a.extra.head).unwrap_or_else(|| a.codec.name()),
            a.channels,
            a.sample_rate,
            a.samples.len()
        );
        for (which, multi) in [("2", false), ("m", true)] {
            let t = Instant::now();
            let r = if multi {
                specular_video::audio::decode_track_surround(a, &source)
            } else {
                specular_video::audio::decode_track(a, &source)
            };
            match r {
                Err(e) => println!("  {which}：{e}"),
                Ok((s, ch, rate)) => {
                    println!(
                        "  {which}：{} 声道 {rate} Hz {} 帧，{} 毫秒",
                        ch,
                        s.len() / usize::from(ch.max(1)),
                        t.elapsed().as_millis()
                    );
                    let b: Vec<u8> = s.iter().flat_map(|v| v.to_le_bytes()).collect();
                    std::fs::write(format!("{out}.{which}.f32"), b)?;
                }
            }
        }
    }
    Ok(())
}
