use std::sync::Arc;

use specular_archive::{Archive, Options};
use specular_core::Source;

use super::read::read;
use super::{Design, Step, blocks};

/// 同一个图案，存成各家的文件。
fn samples() -> Vec<(String, Vec<u8>)> {
    let b = include_bytes!("samples.zip").to_vec();
    let a = Archive::from_bytes(b, Options::default()).unwrap();
    let names: Vec<String> = a.entries().iter().map(|e| e.name.clone()).collect();
    let all = names.into_iter().enumerate();
    all.map(|(i, n)| (n, a.read(i).unwrap())).collect()
}

fn ext(name: &str) -> &str {
    name.rsplit_once('.').unwrap().1
}

#[test]
fn every_maker_tells_the_same_design() {
    for (name, b) in samples() {
        let d = read(&b, ext(&name)).unwrap_or_else(|| panic!("{name}"));
        let all = blocks(&d);
        assert_eq!(all.len(), 3, "{name}");
        // 心、螺旋、四条边。
        let runs: Vec<usize> = all.iter().map(|b| b.runs.len()).collect();
        assert_eq!(runs, [1, 1, 4], "{name}");
        let points = all.iter().flat_map(|b| b.runs.iter().flatten());
        let (mut lo, mut hi) = ((f64::MAX, f64::MAX), (f64::MIN, f64::MIN));
        for p in points {
            lo = (lo.0.min(p.0), lo.1.min(p.1));
            hi = (hi.0.max(p.0), hi.1.max(p.1));
        }
        // 外框 44 毫米见方；心的尖朝下，没有上下颠倒。
        let size = (hi.0 - lo.0, hi.1 - lo.1);
        assert!(
            (size.0 - 440.0).abs() < 2.0 && (size.1 - 440.0).abs() < 2.0,
            "{name} {size:?}"
        );
        let heart = &all[0].runs[0];
        let wide = |from: f64, to: f64| {
            let y = |p: &&(f64, f64)| (from..to).contains(&((p.1 - lo.1) / size.1));
            let x: Vec<f64> = heart.iter().filter(y).map(|p| p.0).collect();
            x.iter().fold(f64::MIN, |a, b| a.max(*b)) - x.iter().fold(f64::MAX, |a, b| a.min(*b))
        };
        assert!(wide(0.2, 0.4) > wide(0.7, 0.9), "{name}");
        // 没有写颜色的两种，别的都有三种线。
        let threads = if matches!(name.as_str(), "plain.dst" | "melco.exp") {
            0
        } else {
            3
        };
        assert_eq!(d.threads.len(), threads, "{name}");
        if threads > 0 {
            let [r, g, b] = d.threads[0].rgb;
            assert!(r > 150 && g < 90 && b < 90, "{name} {:?}", d.threads);
        }
    }
}

#[test]
fn names_of_threads() {
    let all = samples();
    let of = |n: &str| {
        let b = &all.iter().find(|s| s.0 == n).unwrap().1;
        read(b, ext(n)).unwrap()
    };
    let d = of("v6.pes");
    assert_eq!(
        (d.title.as_str(), d.threads[1].name.as_str()),
        ("Heart", "Brand 101 Leaf")
    );
    assert_eq!(d.threads[2].rgb, [20, 60, 160]);
    let d = of("viking.vp3");
    assert_eq!(
        (d.title.as_str(), d.threads[0].name.as_str()),
        ("心形", "Rayon 40 1147 Red")
    );
    assert_eq!(of("colour.dst").threads[2].name, "Blue 2");
}

#[test]
fn opens_as_a_picture() {
    let all = samples();
    let open = |n: &str| {
        let b = all.iter().find(|s| s.0 == n).unwrap().1.clone();
        crate::open(Arc::new(Source::from_vec(n, b))).unwrap()
    };
    let s = open("colour.dst");
    assert!(crate::missing(&*s, false).is_empty());
    let f = crate::facts(std::path::Path::new("colour.dst"), &*s);
    let own = f.iter().find(|g| g.title == "绣花图案").unwrap();
    let row = |k: &str| own.rows.iter().find(|r| r.0 == k).unwrap().1.clone();
    assert_eq!(
        (row("名称"), row("尺寸")),
        ("HEART".into(), "44 × 44 mm".into())
    );
    assert_eq!(row("绣线").lines().count(), 3);
    // 没有颜色的要说一声。
    assert_eq!(crate::missing(&*open("plain.dst"), false).len(), 1);
}

/// Brother、Singer、Toyota 自己的几种：写着一样的几针。
#[test]
fn the_less_common_machines() {
    // 开始、挪到、两针、换线、一针、结束。
    let marked: Vec<u8> = [
        [0x8A, 0, 0],
        [0x90, 10, 20],
        [0xE0, 30, 5],
        [0xA0, 7, 6],
        [0x85, 0, 0],
        [0x80, 1, 2],
        [0x87, 0, 0],
    ]
    .concat();
    let want = [
        Step::Jump(20.0, -10.0),
        Step::Sew(-5.0, 30.0),
        Step::Sew(-6.0, -7.0),
        Step::Colour,
        Step::Sew(2.0, -1.0),
    ];
    assert_eq!(read(&marked, "10o").unwrap().steps, want);

    let mut own = vec![0; 56];
    own[..3].copy_from_slice(&[0x7C, 0x4B, 0xC3]);
    own[8..14].copy_from_slice(&[200, 1, 2, 3, 4, 250]);
    own.extend([0, 0, 1, 0]);
    own.resize(72, 0);
    own.extend(&marked);
    let mut seed = 12u32;
    let mut all = Vec::new();
    for _ in 0..980 {
        seed = seed.wrapping_mul(0x41C6_4E6D).wrapping_add(0x3039);
        all.push((seed >> 16) as u8);
    }
    let packed: Vec<u8> = (own.iter().enumerate())
        .map(|(n, v)| match n {
            0..8 => *v,
            _ => v.wrapping_add(all[n % 479]) ^ all[479 + n % 501],
        })
        .collect();
    let d = read(&packed, "csd").unwrap();
    assert_eq!(d.steps, want);
    let inks: Vec<[u8; 3]> = d.threads.iter().map(|t| t.rgb).collect();
    assert_eq!(inks, [[3, 4, 250], [200, 1, 2]]);
    // Csound 的乐谱也叫这个名字。
    assert!(read(b"<CsoundSynthesizer>\n<CsOptions>\x01\n", "csd").is_none());

    let pec = [
        0x90, 20, 0x9F, 0xF6, 0x7B, 30, 0x7A, 0x79, 0xFE, 0xB0, 1, 2, 0x7F, 0xFF, 0,
    ];
    let mut b = vec![0; 0x5A];
    b[..11].copy_from_slice(b"#PHB0003LA:");
    b[11..15].copy_from_slice(b"Star");
    b[0x54] = 0x40;
    b.resize(0x71, 0);
    b.extend([2, 0, 5, 20]);
    b.resize(0x92, 0);
    // 后面三段都很短。
    b.extend([2, 0, 0, 0, 4, 0, 0, 0]);
    b.resize(0x96 + 4 + 14, 0);
    b.extend([3; 25]);
    b.extend(pec);
    let d = read(&b, "phb").unwrap();
    assert_eq!((&*d.title, d.threads.len()), ("Star", 2));
    assert_eq!(d.threads[1].rgb, [0, 0, 0]);
    assert_eq!(d.steps, want);

    let mut b = vec![0; 0x4D];
    b[..11].copy_from_slice(b"#PHC0001LA:");
    b[0x30] = 0x50 - 0x2C;
    b.extend([1, 0, 5]);
    b.resize(0x50, 0);
    // 第一段：它的长度，到末尾还有多少。
    b.extend([1, 0, 9, 0, 0, 0, 0x3A + pec.len() as u8, 0, 0, 0, 7]);
    b.extend([1, 0, 2, 0, 0, 0]);
    b.extend([0; 12]);
    b.push(1);
    b.extend([0; 30]);
    b.extend(pec);
    assert_eq!(read(&b, "phc").unwrap().steps, want);

    let mut b = b"STX1.00\0".to_vec();
    b.resize(0x20, 0);
    b[0x14] = 0x20;
    b.extend([0x80, 4, 20, 10, 0xFB, 0xE2, 0xFA, 7, 0x80, 1, 0, 0, 2, 1]);
    assert_eq!(read(&b, "stx").unwrap().steps, want);
}

/// 扩展名一样的别的文件，不当成绣花。
#[test]
fn others_with_the_same_name() {
    let text = "expect \"login:\"\nsend \"me\\r\"\n".repeat(40);
    assert!(read(text.as_bytes(), "exp").is_none());
    let wave: Vec<u8> = (0..9000).map(|i| (i * 7 % 251) as u8).collect();
    assert!(read(&wave, "pcm").is_none() && read(&wave, "pcd").is_none());
    assert!(read(&wave, "hus").is_none() && read(&wave, "jef").is_none());
}

#[test]
fn jumps_carry_or_cut_the_thread() {
    let mut d = Design::default();
    let sew = Step::Sew(20.0, 0.0);
    // 针距长的，写成跳一下再落针：线没有断。
    d.steps = vec![
        sew,
        Step::Jump(100.0, 0.0),
        sew,
        Step::Jump(400.0, 0.0),
        sew,
    ];
    assert_eq!(blocks(&d)[0].runs.len(), 2);
    d.steps = vec![sew, sew, Step::Cut, sew];
    assert_eq!(blocks(&d)[0].runs.len(), 2);
}
