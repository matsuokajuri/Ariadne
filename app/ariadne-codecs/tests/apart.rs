//! ffmpeg 在单独的进程里解，要和在本进程里解的一模一样；它出了什么事，这边都要好好的。
//!
//! 这个程序也是它自己的解码进程，所以没有用测试框架。

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    apart::main();
}

#[cfg(windows)]
mod apart {
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use ariadne_codecs::helper;
    use specular_core::Source;
    use specular_video::foreign::{Pictures, Sounds};
    use specular_video::mp4::{AudioTrack, Codec, Movie, Sample, VideoTrack};

    pub fn main() {
        helper::child();
        specular_video::install();
        ariadne_codecs::install();
        let here: Vec<String> = FILES.iter().map(|f| told(f)).collect();
        assert_eq!(helper::resting(), 0, "还没有开过解码进程");

        helper::allow_trips();
        helper::host();
        for (f, here) in FILES.iter().zip(here) {
            // 这一个拆开以后，画面归播放引擎自己解。
            let ours = here.contains("画面") || here.contains("声音");
            assert!(ours || *f == "any-b.m4v", "{f} {here}");
            assert_eq!(told(f), here, "{f}：两边解出来的不一样");
        }
        assert!((1..=3).contains(&helper::resting()), "用完的要留着");

        let tests: [(&str, fn()); 7] = [
            ("解码进程碰不到文件、网络和别的程序", confined),
            ("停了、卡住了、内存用光了，接着解后面的", survives),
            ("一直出错就不再试", gives_up),
            ("声音也一样", sound_survives),
            ("打开的时候停了，说得出是怎么回事", says_so),
            ("用完不占着文件", lets_go),
            ("坏文件", broken),
        ];
        for (name, test) in tests {
            let t = Instant::now();
            test();
            println!("{name} … 对（{:.1} 秒）", t.elapsed().as_secs_f64());
        }
        println!("test result: ok. {} passed; 0 failed", tests.len() + 1);
    }

    const FILES: [&str; 22] = [
        "any-a.adx",
        "any-a.aptx",
        "any-b.m4v",
        "any-flash.swf",
        "any-huff.avi",
        "any-plus.avi",
        "any-evc.mp4",
        "any-png.mov",
        "any-raw.avs2",
        "any-raw.evc",
        "any-raw.vvc",
        "any-snow.nut",
        "any-vvc.mkv",
        "any-zmbv.avi",
        "dnxhr.mov",
        "ra288.ra",
        "rv20.rm",
        "rv40.rmvb",
        "sipr.mka",
        "wma2.wma",
        "wmv8.wmv",
        "truehd.mka",
    ];

    fn path(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/data")
            .join(name.strip_prefix('/').unwrap_or(name))
    }

    fn movie(p: &Path) -> Option<(Arc<Source>, Movie)> {
        let s = Arc::new(Source::open(p).ok()?);
        let m = specular_video::parse_source(&s, true, None).ok()?;
        Some((s, m))
    }

    fn pictures(t: &VideoTrack) -> Option<Box<dyn Pictures>> {
        let d = specular_video::foreign::get()?;
        match t.codec {
            Some(Codec::Other(_)) => (d.pictures)(t).ok(),
            _ => None,
        }
    }

    fn sounds(t: &AudioTrack, data: &[u8]) -> Option<Box<dyn Sounds>> {
        let d = specular_video::foreign::get()?;
        Some((d.sounds)(t, data, true)?.ok()?.0)
    }

    fn sum<'a>(from: u64, b: impl Iterator<Item = &'a u8>) -> u64 {
        b.fold(from, |h, b| {
            (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3)
        })
    }

    /// 整个文件解一遍，写成一段话：每帧的时间、大小、颜色、内容，声音的长度和内容。
    fn told(name: &str) -> String {
        let (s, m) = movie(&path(name)).expect(name);
        let list = |s: &[Sample]| {
            let one = |x: &Sample| (x.offset, x.size, x.dts, x.cts, x.duration, x.sync);
            let all: String = s.iter().map(|x| format!("{:?}", one(x))).collect();
            sum(7, all.as_bytes().iter())
        };
        let v = m.video.as_ref().map(|t| list(&t.samples));
        let a = m.audio.as_ref().map(|t| list(&t.samples));
        let mut o = format!("{:?} {:?} {v:?} {a:?} ", m.duration_us, m.tags);
        if let Some(t) = &m.video
            && let Some(mut d) = pictures(t)
        {
            o += &format!("画面 {}x{} ", t.width, t.height);
            for x in t.samples.iter().chain(&t.samples[..3.min(t.samples.len())]) {
                let b = t.sample_data(s.bytes(), x).expect(name);
                if let Some(f) = d.decode(&b).expect(name) {
                    let h = sum(7, f.planes.iter().flatten());
                    let (w, h2) = (f.width, f.height);
                    o += &format!("{} {w}x{h2} {:?} {:?} {h:x};", x.cts, f.chroma, f.signal);
                }
            }
            d.reset();
        }
        if let Some(t) = &m.audio
            && let Some(mut d) = sounds(t, s.bytes())
        {
            let mut out = Vec::new();
            for x in &t.samples {
                let b = t.sample_data(s.bytes(), x).expect(name);
                let _ = d.decode(&b, &mut out);
            }
            d.flush(&mut out);
            let n = out.len();
            d.reset();
            let b = t.sample_data(s.bytes(), &t.samples[0]).expect(name);
            let _ = d.decode(&b, &mut out);
            let b: Vec<u8> = out.iter().flat_map(|v| v.to_le_bytes()).collect();
            let h = sum(7, b.iter());
            o += &format!(
                "声音 {} {} {n} {} {h:x}",
                t.channels,
                d.preroll(),
                out.len()
            );
        }
        o
    }

    /// 叫它做一件事，它怎么说；没有回话是 `None`。
    fn trip(what: &str) -> Option<String> {
        use ariadne_codecs::wire::{In, Op, Out};
        let mut line = helper::Line::open().unwrap();
        let data = [b"\0ARItrip", what.as_bytes()].concat();
        let b = line.ask(&Out::ask(Op::Picture), &[&data], None).ok()?;
        In(&b.unwrap()).text()
    }

    fn confined() {
        let own = path("any-a.adx");
        let new = std::env::temp_dir().join(format!("ariadne-apart-{}", std::process::id()));
        let door = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        // 主程序自己都做得到，那边做不到才说明是关住了。
        assert!(own.is_file() && std::net::TcpStream::connect(door.local_addr().unwrap()).is_ok());
        for what in [
            format!("read {}", own.display()),
            format!("list {}", own.parent().unwrap().display()),
            format!("write {}", new.display()),
            format!("connect {}", door.local_addr().unwrap()),
            "run whoami.exe".to_owned(),
        ] {
            let said = trip(&what).expect(&what);
            assert!(said.starts_with("refused"), "{what}：{said}");
        }
        assert!(!new.exists());
        // 内存有上限；要不到就算了，进程还在。
        let said = trip("fill").unwrap();
        let most = said
            .strip_prefix("refused: ")
            .and_then(|s| s.split(' ').next());
        let most: u32 = most.unwrap().parse().unwrap();
        assert!((128..512).contains(&most), "{said}");
    }

    fn survives() {
        let (s, m) = movie(&path("any-huff.avi")).unwrap();
        let t = m.video.unwrap();
        let mut d = pictures(&t).unwrap();
        let all = t.samples.iter();
        let all: Vec<_> = all.map(|x| t.sample_data(s.bytes(), x).unwrap()).collect();
        let want = d.decode(&all[1]).unwrap().unwrap().planes;
        for what in ["abort", "hang"] {
            let begun = Instant::now();
            let bad = [b"\0ARItrip", what.as_bytes()].concat();
            assert!(d.decode(&bad).unwrap().is_none(), "{what}");
            assert!(begun.elapsed() < Duration::from_secs(8), "{what}");
            // HuffYUV 每帧独立，下一帧马上就好。
            assert!(d.decode(&all[1]).unwrap().unwrap().planes == want, "{what}");
        }
    }

    fn gives_up() {
        let (_, m) = movie(&path("any-huff.avi")).unwrap();
        let mut d = pictures(&m.video.unwrap()).unwrap();
        let n = (0..20)
            .take_while(|_| d.decode(b"\0ARItripabort").is_ok())
            .count();
        assert_eq!(n, 4);
    }

    fn sound_survives() {
        let (s, m) = movie(&path("any-a.adx")).unwrap();
        let t = m.audio.unwrap();
        let mut d = sounds(&t, s.bytes()).unwrap();
        let mut out = Vec::new();
        assert!(d.decode(b"\0ARItripabort", &mut out).is_ok() && out.is_empty());
        let b = t.sample_data(s.bytes(), &t.samples[0]).unwrap();
        d.decode(&b, &mut out).unwrap();
        assert!(!out.is_empty());
    }

    fn says_so() {
        let odd = |b: &[u8]| {
            let s = Arc::new(Source::from_vec("a.xyz", b.to_vec()));
            assert!(!ariadne_codecs::any::recognises(&s, true));
            let r = ariadne_codecs::any::open(&s)?;
            Some(r.map(drop).unwrap_err().to_string())
        };
        assert_eq!(odd(b"nothing anybody knows"), None);
        let why = odd(b"\0ARItripabort").unwrap();
        assert!(why.contains("the FFmpeg process failed"), "{why}");
    }

    /// 映射着的文件 Windows 不让删；拆完就要放开。
    fn lets_go() {
        let p = std::env::temp_dir().join(format!("ariadne-apart-{}.nut", std::process::id()));
        let mut b = std::fs::read(path("any-snow.nut")).unwrap();
        b.resize(b.len().max(200_000), 0);
        let mut f = std::fs::File::create(&p).unwrap();
        f.write_all(&b).unwrap();
        drop(f);
        let (s, m) = movie(&p).unwrap();
        assert!(s.holds_file() && m.video.is_some());
        drop(s);
        assert!(helper::resting() > 0);
        std::fs::remove_file(&p).unwrap();
    }

    fn broken() {
        for name in FILES {
            let whole = std::fs::read(path(name)).unwrap();
            for k in 1..14_u32 {
                let mut b = whole.clone();
                if k % 4 == 0 {
                    b.truncate(whole.len() * k as usize / 14);
                } else {
                    let mut x = k * 7919;
                    for _ in 0..30 {
                        x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                        let most = if k % 2 == 0 { 600 } else { 1 << 30 };
                        let at = (x >> 8) as usize % b.len().min(most);
                        b[at] = x as u8;
                    }
                }
                let s = Arc::new(Source::from_vec(name, b));
                let Ok(m) = specular_video::parse_source(&s, true, None) else {
                    continue;
                };
                if let Some(t) = &m.video
                    && let Some(mut d) = pictures(t)
                {
                    for x in t.samples.iter().take(20) {
                        if let Some(b) = t.sample_data(s.bytes(), x) {
                            let _ = d.decode(&b);
                        }
                    }
                }
                if let Some(t) = &m.audio
                    && let Some(mut d) = sounds(t, s.bytes())
                {
                    let mut out = Vec::new();
                    for x in t.samples.iter().take(100) {
                        if let Some(b) = t.sample_data(s.bytes(), x) {
                            let _ = d.decode(&b, &mut out);
                        }
                    }
                }
            }
        }
    }
}
