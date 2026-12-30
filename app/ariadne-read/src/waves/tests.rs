use std::sync::Arc;

use specular_core::{CancelToken, Source};
use specular_decode::DecodeRequest;

use super::*;

/// 信息面板里的各行。
fn about(s: &dyn Session) -> Vec<(String, String)> {
    let all = crate::facts::facts(s.source().path(), s);
    all.into_iter().flat_map(|f| f.rows).collect()
}

fn words(s: &Arc<dyn Session>) -> String {
    let own = s.as_any().and_then(|a| a.downcast_ref());
    let own: &crate::page::PageSession = own.unwrap();
    own.raw().unwrap()
}

fn edf() -> Vec<u8> {
    let mut b = Vec::new();
    let mut put = |s: &str, n: usize| {
        b.extend(s.as_bytes());
        b.resize(b.len() + n - s.len(), b' ');
    };
    put("0", 8);
    put("X F 01-JAN-1970 Someone", 80);
    put("Startdate 02-MAR-2021", 80);
    put("02.03.21", 8);
    put("23.59.55", 8);
    put(&(256 * 4).to_string(), 8);
    put("EDF+C", 44);
    put("25", 8);
    put("1", 8);
    put("3", 4);
    for s in ["Fp1", "ECG", "EDF Annotations"] {
        put(s, 16);
    }
    for _ in 0..3 {
        put("", 80);
    }
    for s in ["uV", "mV", ""] {
        put(s, 8);
    }
    for s in ["-100", "-5", "-1", "100", "5", "1"] {
        put(s, 8);
    }
    for s in ["-32768"; 3].into_iter().chain(["32767"; 3]) {
        put(s, 8);
    }
    for _ in 0..3 {
        put("", 80);
    }
    for s in ["100", "50", "20"] {
        put(s, 8);
    }
    for _ in 0..3 {
        put("", 32);
    }
    for r in 0..25 {
        for i in 0..100 {
            let v = (f64::from(r * 100 + i) * 0.3).sin() * 16000.0;
            b.extend((v as i16).to_le_bytes());
        }
        for i in 0..50 {
            b.extend((if i == 25 { 20000i16 } else { 0 }).to_le_bytes());
        }
        let mut note = format!("+{r}\x14\x14\0").into_bytes();
        if r == 12 {
            note.extend("+12.5\x151\x14眨眼\x14\0".as_bytes());
        }
        note.resize(40, 0);
        b.extend(note);
    }
    b
}

#[test]
fn ten_seconds_a_page() {
    let b = edf();
    assert!(edf::sniff(&b) && !edf::sniff(&b[..200]));
    let source = Arc::new(Source::from_vec("a.edf", b.clone()));
    let s = open(&source).unwrap();
    assert_eq!(s.page_count(), 3);
    let all = s.contents().unwrap();
    assert_eq!(
        (all.len(), &*all[0].title, all[0].page),
        (1, "0:00:12.5  眨眼", Some(1))
    );
    // 少了一截的照样看，说一声。
    let source = Arc::new(Source::from_vec("a.edf", b[..b.len() - 9].to_vec()));
    let s = open(&source).unwrap();
    assert_eq!(crate::remarks::of(&*s).len(), 1);
    for i in (0..1024).step_by(3) {
        let mut b = b.clone();
        b[i] = b'9';
        if edf::sniff(&b) {
            drop(open(&Arc::new(Source::from_vec("a.edf", b))));
        }
    }
}

/// 第二版 MiniSEED 的一块：Steim-1 压缩。
fn block(name: &[u8; 12], second: u8, big: bool, values: &[i32]) -> Vec<u8> {
    let two = |v: u16| {
        if big {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    };
    let four = |v: u32| {
        if big {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    };
    let mut b = b"000001D ".to_vec();
    b.extend(name);
    b.extend(two(2020));
    b.extend(two(60));
    b.extend([10, 0, second, 0]);
    b.extend(two(5000));
    b.extend(two(values.len() as u16));
    b.extend(two(20));
    b.extend(two(1));
    b.extend([0, 0, 0, 1]);
    b.extend(four(0));
    b.extend(two(64));
    b.extend(two(48));
    b.extend(two(1000));
    b.extend(two(0));
    b.extend([10, u8::from(big), 9, 0]);
    b.resize(64, 0);
    let last = *values.last().unwrap();
    let mut words = vec![values[0].cast_unsigned(), last.cast_unsigned()];
    let mut marks = 0u32;
    let differences: Vec<i32> = (0..values.len())
        .map(|i| if i == 0 { 7 } else { values[i] - values[i - 1] })
        .collect();
    let mut rest = &differences[..];
    while !rest.is_empty() {
        let (n, kind) = match () {
            () if rest.len() >= 4 && rest[..4].iter().all(|d| d.abs() < 128) => (4, 1),
            () if rest.len() >= 2 && rest[..2].iter().all(|d| d.abs() < 32768) => (2, 2),
            () => (1, 3),
        };
        let bits = 32 / n as u32;
        let word = rest[..n].iter().fold(0u64, |w, d| {
            w << bits | u64::from(d.cast_unsigned()) & ((1u64 << bits) - 1)
        });
        words.push(word as u32);
        marks |= kind << (30 - 2 * words.len());
        rest = &rest[n..];
    }
    assert!(words.len() < 16);
    b.extend(four(marks));
    for w in words {
        b.extend(four(w));
    }
    b.resize(512, 0);
    b
}

#[test]
fn records_of_a_quake() {
    let a = [5, 6, 4, -100, 30000, 30001, -70000, -70001, 3];
    let mut b = Vec::new();
    for (second, big) in [(1, true), (2, false), (9, true)] {
        b.extend(block(b"ABCDE00BHZXX", second, big, &a));
        b.extend(block(b"ABCDE00BHNXX", second, big, &a));
    }
    assert!(quake::is(&b));
    let source = Arc::new(Source::from_vec("a.mseed", b.clone()));
    let s = open(&source).unwrap();
    assert_eq!(s.page_count(), 1);
    let about = about(&*s);
    let get = |k: &str| about.iter().find(|r| r.0 == k).unwrap().1.clone();
    assert_eq!(get("开始时间"), "2020-02-29 10:00:01.5 UTC");
    assert_eq!((&*get("通道数量"), &*get("采样率")), ("2", "20 Hz"));
    // 每块不到半秒，块和块之间隔着一秒以上。
    assert_eq!(get("数据中断次数"), "4");
    // 坏的、少了一截的不会出错。
    for i in 0..b.len().min(600) {
        let mut b = b.clone();
        b[i] ^= 0x55;
        let _ = open(&Arc::new(Source::from_vec("a.mseed", b)));
    }
    let short = Arc::new(Source::from_vec("a.mseed", b[..b.len() - 300].to_vec()));
    let s = open(&short).unwrap();
    assert_eq!(crate::remarks::of(&*s).len(), 1);
    assert!(!quake::is(
        b"000001 D this is only a text of some length, long enough to look at"
    ));
}

#[test]
fn a_block_of_version_three() {
    let s = open(&third(-10.0)).unwrap();
    assert_eq!(words(&s), "XX.ABCDE..BHZ");
    let about = about(&*s);
    assert!(about.iter().any(|r| r.1 == "2021-01-01 00:00:01.25 UTC"));
    assert!(about.iter().any(|r| r.1 == "0.1 Hz"));
    // 坏了的文件：说有四十亿个数，其实只有几个。
    for kind in [3, 11] {
        let mut b = third(1.0).bytes().to_vec();
        b[15] = kind;
        b[24..28].fill(0xFF);
        assert!(open(&Arc::new(Source::from_vec("a.ms3", b))).is_ok());
    }
    // 两个数之间短得不能再短，或者长得没有边。
    for rate in [-2.3e-308, -1e-200, -1e300, 1e-300, 1e300] {
        if let Ok(s) = open(&third(rate)) {
            let _ = s.decode(&DecodeRequest::full(1), &CancelToken::new());
        }
    }
}

fn third(rate: f64) -> Arc<Source> {
    let id = b"FDSN:XX_ABCDE__B_H_Z";
    let mut b = b"MS\x03\x00".to_vec();
    b.extend(250_000_000u32.to_le_bytes());
    b.extend(2021u16.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend([0, 0, 1, 3]);
    b.extend(rate.to_le_bytes());
    b.extend(4u32.to_le_bytes());
    b.extend([0; 4]);
    b.extend([1, id.len() as u8, 2, 0]);
    b.extend(16u32.to_le_bytes());
    b.extend(id);
    b.extend(b"{}");
    for v in [1i32, -2, 3, 70000] {
        b.extend(v.to_le_bytes());
    }
    Arc::new(Source::from_vec("a.ms3", b))
}

#[test]
fn one_line_with_arrivals() {
    let mut words = [0u32; 158];
    let real = |v: f32| v.to_bits();
    for w in words.iter_mut().take(110) {
        *w = real(-12345.0);
    }
    for w in words.iter_mut().skip(70).take(40) {
        *w = (-12345i32).cast_unsigned();
    }
    (words[0], words[5], words[8]) = (real(0.01), real(-1.0), real(2.5));
    (words[10], words[39]) = (real(4.0), real(6.25));
    for (i, v) in [2019, 32, 23, 59, 58, 500, 7 - 1].into_iter().enumerate() {
        words[70 + i] = v;
    }
    (words[79], words[85], words[86], words[105]) = (1000, 1, 7, 1);
    let mut b: Vec<u8> = words[..110].iter().flat_map(|w| w.to_be_bytes()).collect();
    b.resize(632, b' ');
    for (at, s) in [
        (440, "HGN     "),
        (488, "S-ScS   "),
        (600, "BHZ     "),
        (608, "NL      "),
    ] {
        b[at..at + 8].copy_from_slice(s.as_bytes());
    }
    b[480..488].copy_from_slice(b"-12345  ");
    for i in 0..1000 {
        b.extend(((i as f32) * 0.05).sin().to_be_bytes());
    }
    assert!(quake::is(&b) && !quake::is(&b[..b.len() - 8]));
    let source = Arc::new(Source::from_vec("a.sac", b));
    let s = open(&source).unwrap();
    let all = s.contents().unwrap();
    let titles: Vec<&str> = all.iter().map(|c| &*c.title).collect();
    assert_eq!(titles, ["0:00:03.5  P", "0:00:05  S-ScS"]);
    let about = about(&*s);
    let rows: Vec<&str> = about.iter().map(|r| &*r.1).collect();
    assert!(rows.contains(&"2019-02-01 23:59:57.5 UTC"), "{rows:?}");
    assert!(rows.contains(&"6.25"));
}

#[test]
fn a_heart_with_its_beats() {
    let dir = std::env::temp_dir().join(format!("ariadne-hea-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let text = "100 2 360 4 10:05:09 28/02/1991\n\
                100.dat 212 200 11 1024 995 -22131 0 MLII\n\
                100.dat 212 100(5)/uV 11 1024 1011 20052 0 V5\n# 69 M\n";
    std::fs::write(dir.join("100.hea"), text).unwrap();
    // 十二位的数两个一组：1224、-3，-2048（没有）、2047……
    let pair = |a: i32, b: i32| {
        let (a, b) = (a.cast_unsigned() & 0xFFF, b.cast_unsigned() & 0xFFF);
        [a as u8, (a >> 8 | b >> 4 & 0xF0) as u8, b as u8]
    };
    let own = [
        pair(1224, -3),
        pair(-2048, 105),
        pair(1024, 5),
        pair(824, 205),
    ];
    std::fs::write(dir.join("100.dat"), own.as_flattened()).unwrap();
    // 隔 1 个点的正常心跳、写了字的一处、隔得远的一次早搏。
    let mut atr = Vec::new();
    for w in [1u16 << 10 | 1, 28 << 10, 63 << 10 | 3] {
        atr.extend(w.to_le_bytes());
    }
    atr.extend(b"(N\0\0");
    for w in [59u16 << 10, 0, 2, 5 << 10, 0] {
        atr.extend(w.to_le_bytes());
    }
    std::fs::write(dir.join("100.atr"), atr).unwrap();
    let source = Arc::new(Source::open(dir.join("100.hea")).unwrap());
    let s = physio(&source).unwrap().unwrap();
    let all = s.contents().unwrap();
    let titles: Vec<&str> = all.iter().map(|c| &*c.title).collect();
    assert_eq!(titles, ["0:00:00.003  + (N", "0:00:00.008  V"]);
    assert_eq!(words(&s), "+ (N\nV\nMLII\nV5");
    let about = about(&*s);
    assert!(about.iter().any(|r| r.1 == "1991-02-28 10:05:09"));
    assert!(about.iter().any(|r| r.1 == "69 M"));
    // 打开的是数据、标注，也找得到说明；写着别的名字的也一样。
    for name in ["100.dat", "100.atr"] {
        let own = Arc::new(Source::open(dir.join(name)).unwrap());
        let s = described(&own).unwrap().unwrap();
        assert_eq!(s.contents().unwrap().len(), 2, "{name}");
    }
    std::fs::rename(dir.join("100.hea"), dir.join("a.hea")).unwrap();
    let own = Arc::new(Source::open(dir.join("100.dat")).unwrap());
    let s2 = described(&own).unwrap().unwrap();
    assert!(words(&s2).ends_with("MLII\nV5"));
    std::fs::write(dir.join("b.dat"), "x").unwrap();
    let own = Arc::new(Source::open(dir.join("b.dat")).unwrap());
    assert!(described(&own).is_none());
    drop(s2);
    // 只列出通道的那一段。
    let layout = "a 1 125 0\n~ 0 83/mV 15 0 -16384 0 0 II\n";
    let layout = Arc::new(Source::from_vec("a.hea", layout.as_bytes().to_vec()));
    let Err(e) = physio(&layout).unwrap() else {
        panic!("nothing to show");
    };
    assert!(e.to_string().contains("没有波形数据"), "{e}");
    // 数据不在旁边的，说清楚缺哪个。
    std::fs::remove_file(dir.join("100.dat")).unwrap();
    let Err(e) = physio(&source).unwrap() else {
        panic!("nothing to show");
    };
    assert!(e.to_string().contains("100.dat"), "{e}");
    let other = Arc::new(Source::from_vec(
        "a.hea",
        b"just some words\nof text".to_vec(),
    ));
    assert!(physio(&other).is_none());
    drop(s);
    let _ = std::fs::remove_dir_all(dir);
}

/// 两个通道、每帧各两个数，原样写在一帧 FLAC 里。
#[test]
fn a_heart_in_flac() {
    let crc = |b: &[u8], poly: u32, bits: u32| {
        b.iter().fold(0u32, |c, b| {
            (0..8).fold(c ^ u32::from(*b) << (bits - 8), |c, _| {
                let top = c >> (bits - 1) & 1;
                ((c << 1) ^ (top * poly)) & ((1 << bits) - 1)
            })
        })
    };
    let (a, b) = (
        [1i16, 2, 3, -4, 5, -32768, 7, 8],
        [10i16, 20, 30, 40, 50, 60, 70, 80],
    );
    let mut frame = vec![0xFF, 0xF8, 0x60, 0x18, 0, a.len() as u8 - 1];
    frame.push(crc(&frame, 0x07, 8) as u8);
    for own in [a, b] {
        frame.push(2);
        frame.extend(own.iter().flat_map(|v| v.to_be_bytes()));
    }
    let sum = crc(&frame, 0x8005, 16) as u16;
    frame.extend(sum.to_be_bytes());
    let mut file = b"fLaC\x80\0\0\x22".to_vec();
    file.extend([0, 8, 0, 8, 0, 0, 0, 0, 0, 0]);
    // 采样率 8000、2 个通道、16 位、共 8 个。
    let info = 8000u64 << 44 | 1 << 41 | 15 << 36 | 8;
    file.extend(info.to_be_bytes());
    file.extend([0; 16]);
    file.extend(frame);
    let text = "f 2 100 4\nf.dat 516x2 1 16 0 0 0 0 A\nf.dat 516x2 10 16 0 0 0 0 B\n";
    let h = super::leads::head(text).unwrap();
    let (data, whole) = super::leads::unpacked(&file, &h.signals);
    assert!(whole);
    let data: Vec<i32> = data
        .as_chunks()
        .0
        .iter()
        .map(|c| i32::from_le_bytes(*c))
        .collect();
    assert_eq!(data[..8], [1, 2, 10, 20, 3, -4, 30, 40]);
    assert_eq!(data[8..], [5, -32768, 50, 60, 7, 8, 70, 80]);
    let cut = file.len() - 9;
    assert!(!super::leads::unpacked(&file[..cut], &h.signals).1);
}

#[test]
fn a_brain_with_markers() {
    let dir = std::env::temp_dir().join(format!("ariadne-vhdr-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let head = "Brain Vision Data Exchange Header File Version 1.0\n[Common Infos]\n\
        DataFile=$b.eeg\nMarkerFile=a.vmrk\nDataFormat=BINARY\nDataOrientation=MULTIPLEXED\n\
        NumberOfChannels=2\nSamplingInterval=1000\n[Binary Infos]\nBinaryFormat=INT_16\n\
        [Channel Infos]\nCh1=Fp1,,0.5,µV\nCh2=A\\1B,,1\n";
    std::fs::write(dir.join("a.vhdr"), head).unwrap();
    let notes = "Brain Vision Data Exchange Marker File, Version 1.0\n[Marker Infos]\n\
        Mk1=New Segment,,1,1,0,20130102030405000000\nMk2=Stimulus,S  1,501,1,0\n";
    std::fs::write(dir.join("a.vmrk"), notes).unwrap();
    let own = (0..2000i16)
        .flat_map(|i| [i, -i])
        .flat_map(i16::to_le_bytes);
    std::fs::write(dir.join("a.eeg"), own.collect::<Vec<u8>>()).unwrap();
    let source = Arc::new(Source::open(dir.join("a.vhdr")).unwrap());
    let s = brain(&source).unwrap().unwrap();
    let all = s.contents().unwrap();
    assert_eq!((all.len(), &*all[0].title), (1, "0:00:00.5  S 1"));
    assert_eq!(words(&s), "S 1\nFp1\nA,B");
    let about = about(&*s);
    assert!(about.iter().any(|r| r.1 == "2013-01-02 03:04:05"));
    assert!(about.iter().any(|r| r.1 == "1000 Hz"));
    drop(s);
    let _ = std::fs::remove_dir_all(dir);
}
