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
