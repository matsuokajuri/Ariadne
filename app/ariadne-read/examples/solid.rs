//! 检查零件读得对不对：体积、面积、大小，和没对上的边。
use std::collections::HashMap;
use std::sync::Arc;

fn main() {
    for p in std::env::args().skip(1) {
        let name = std::path::Path::new(&p)
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let t = std::time::Instant::now();
        let s = match ariadne_read::open(Arc::new(
            specular_core::Source::open(std::path::Path::new(&p)).unwrap(),
        )) {
            Ok(s) => s,
            Err(e) => {
                println!("{name}：{e}");
                continue;
            }
        };
        let ms = t.elapsed().as_millis();
        let Some(m) = s.mesh() else {
            println!("{name}：不是模型");
            continue;
        };
        let m = &m.mesh;
        let at = |i: u32| m.positions[i as usize].map(f64::from);
        let (mut volume, mut area) = (0.0, 0.0);
        let size = (0..3)
            .map(|i| (m.bounds.max[i] - m.bounds.min[i]).powi(2))
            .sum::<f32>()
            .sqrt();
        let key = |i: u32| m.positions[i as usize].map(|v| (v / size * 2e5).round() as i64);
        let mut sides: HashMap<([i64; 3], [i64; 3]), i32> = HashMap::new();
        for t in m.indices.chunks_exact(3) {
            let [a, b, c] = [at(t[0]), at(t[1]), at(t[2])];
            let (d, e) = (
                [0, 1, 2].map(|i| b[i] - a[i]),
                [0, 1, 2].map(|i| c[i] - a[i]),
            );
            let n = [
                d[1] * e[2] - d[2] * e[1],
                d[2] * e[0] - d[0] * e[2],
                d[0] * e[1] - d[1] * e[0],
            ];
            volume += (0..3).map(|i| a[i] * n[i]).sum::<f64>() / 6.0;
            area += n.iter().map(|v| v * v).sum::<f64>().sqrt() / 2.0;
            for (x, y) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                let (x, y) = (key(x), key(y));
                if x < y {
                    *sides.entry((x, y)).or_default() += 1
                } else if y < x {
                    *sides.entry((y, x)).or_default() -= 1
                }
            }
        }
        let open = sides.values().filter(|v| **v != 0).count();
        if std::env::var_os("OPEN").is_some() {
            let show = |k: [i64; 3]| {
                k.map(|v| ((v as f64) * f64::from(size) / 2e5 * 1000.0).round() / 1000.0)
            };
            sides
                .iter()
                .filter(|s| *s.1 != 0)
                .for_each(|(k, v)| println!("  {:?} {:?} {v}", show(k.0), show(k.1)));
        }
        println!(
            "{name}：{ms} 毫秒，{} 三角形，体积 {volume:.2}，面积 {area:.2}，大小 {:?}，缺口 {open}/{}，颜色 {}，{:?} {:?}",
            m.triangle_count(),
            [0, 1, 2].map(|i| ((m.bounds.max[i] - m.bounds.min[i]) * 100.0).round() / 100.0),
            sides.len(),
            m.materials.len(),
            m.title,
            m.notes
        );
    }
}
