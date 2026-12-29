use specular_decode::drawing::specular_vector::{Shape, VectorScene};

use super::*;

const PLAN: &[u8] = include_bytes!("plan.dgn");
const SOLID: &[u8] = include_bytes!("solid.dgn");

fn scene(b: &[u8], look: impl FnOnce(&VectorScene)) -> Vec<String> {
    let source = Arc::new(Source::from_vec("a.dgn", b.to_vec()));
    let s = crate::open(source).unwrap();
    look(&s.drawing().unwrap().prepared.scene);
    crate::missing(&*s, false)
}

fn texts(s: &VectorScene) -> Vec<String> {
    s.sheets[0]
        .items
        .iter()
        .filter_map(|i| match &i.shape {
            Shape::Text(t) => Some(t.plain()),
            _ => None,
        })
        .collect()
}

#[test]
fn numbers() {
    assert_eq!(int(&[1, 0, 2, 0], 0), Some(65538));
    assert_eq!(int(&[0xFF, 0xFF, 0xFF, 0xFF], 0), Some(-1));
    // 1.0、-2.5。
    assert_eq!(real(&[0x80, 0x40, 0, 0, 0, 0, 0, 0], 0), Some(1.0));
    assert_eq!(real(&[0x20, 0xC1, 0, 0, 0, 0, 0, 0], 0), Some(-2.5));
    assert_eq!(real(&[0; 8], 0), Some(0.0));
}

#[test]
fn a_plan() {
    let lost = scene(PLAN, |s| {
        let page = &s.sheets[0];
        let e = page.extents.unwrap();
        // 单元定义里的线画到了 300，不能算进来。
        assert!(e.x0 > -1.0 && e.x1 < 121.0 && e.y1 < 81.0, "{e:?}");
        assert_eq!(page.units.unwrap().code, 6);
        let t = texts(s);
        assert_eq!(
            t,
            [
                "Fa\u{e7}ade \u{e9}lev\u{e9}e V7",
                "Turned text",
                "Hidden level"
            ]
        );
        let off: Vec<&str> = s
            .layers
            .iter()
            .filter(|l| !l.on)
            .map(|l| l.name.as_str())
            .collect();
        assert_eq!(off, ["9"]);
    });
    assert_eq!(lost.len(), 1, "{lost:?}");
    assert!(
        lost[0].contains(t!("尺寸标注")) && lost[0].contains(t!("共享单元")),
        "{lost:?}"
    );
}

#[test]
fn a_solid_drawing() {
    let lost = scene(SOLID, |s| {
        let page = &s.sheets[0];
        assert_eq!(page.units.unwrap().code, 2);
        assert_eq!(texts(s), ["Solid text", "Up"]);
        // 曲面有横竖各七条线，圆锥两个圆四条线。
        assert!(page.items.len() >= 14 + 6 + 7, "{}", page.items.len());
    });
    assert!(lost.is_empty(), "{lost:?}");
}

#[test]
fn curves() {
    let w = |x: f64, y: f64| [x, y, 0.0];
    // 有理二次样条正好是四分之一圆。
    let mut head = vec![0u8; 48];
    head[40] = 1 | 0x40;
    let look = Look {
        level: 1,
        style: 0,
        weight: 0,
        color: 0,
    };
    let mut b = Bend::new(false, &head, look).unwrap();
    b.poles = vec![w(1.0, 0.0), w(1.0, 1.0), w(0.0, 1.0)];
    b.weights = vec![1.0, 0.5f64.sqrt(), 1.0];
    b.rows = vec![3];
    let all = b.lines();
    assert!(all[0].iter().all(|p| (p[0].hypot(p[1]) - 1.0).abs() < 1e-9));
    // 直线上的点，曲线还是直的。
    let line: Vec<P3> = (0..8).map(|i| w(f64::from(i), 0.0)).collect();
    let all = akima(&line);
    assert_eq!((all[0], all[all.len() - 1]), (w(2.0, 0.0), w(5.0, 0.0)));
}

#[test]
fn broken_files() {
    for b in [PLAN, SOLID] {
        for i in (4..b.len()).step_by(5) {
            let mut b = b.to_vec();
            b[i] ^= 0xFF;
            let source = Arc::new(Source::from_vec("a.dgn", b));
            let _ = open(&source);
        }
        let _ = open(&Arc::new(Source::from_vec(
            "a.dgn",
            b[..b.len() / 2].to_vec(),
        )));
    }
}
