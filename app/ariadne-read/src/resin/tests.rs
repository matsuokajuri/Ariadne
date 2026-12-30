use std::io::Write as _;

use specular_mesh::Mesh;

use super::*;

/// 宽 40、高 30 的图，每像素 0.5 毫米；从 (4,6) 到 (24,16) 是白的，左上角再缺一块看方向。
const WIDE: usize = 40;
const TALL: usize = 30;

fn dot(x: usize, y: usize) -> bool {
    (4..24).contains(&x) && (6..16).contains(&y) && !(x < 14 && y < 11)
}

fn spans() -> Vec<(usize, bool)> {
    let all: Vec<bool> = (0..WIDE * TALL).map(|i| dot(i % WIDE, i / WIDE)).collect();
    all.chunk_by(|a, b| a == b)
        .map(|r| (r.len(), r[0]))
        .collect()
}

/// 三面体积差不多、封闭、缺的那一角在该在的地方。`flip`：图是反着存的。
fn check(name: &str, s: &Stack<'_>) {
    let m = solid(s).unwrap();
    let mut volume = 0.0;
    for t in m.indices.as_chunks::<3>().0 {
        let [a, b, c] = t.map(|i| m.positions[i as usize]);
        volume += a[0] * (b[1] * c[2] - b[2] * c[1])
            + a[1] * (b[2] * c[0] - b[0] * c[2])
            + a[2] * (b[0] * c[1] - b[1] * c[0]);
    }
    let volume = volume / 6.0;
    // 10 × 5 减去 5 × 2.5，高 5 毫米。
    assert!((volume - 187.5).abs() < 12.0, "{name} {volume}");
    assert!(shell::closed(&m.indices), "{name}");
    assert!(
        m.bounds.min[2].abs() < 0.3 && (m.bounds.max[2] - 5.0).abs() < 0.3,
        "{name}"
    );
    let side = if s.mirrored { 1.0 } else { -1.0 };
    let near = |m: &Mesh, x: f32| {
        let far = |p: &&[f32; 3]| (p[0] - x).abs() < 1.0 && p[1] > 2.0;
        m.positions.iter().filter(far).count()
    };
    assert!(
        near(&m, 4.0 * side) == 0 && near(&m, -4.0 * side) > 0,
        "{name}"
    );
}

fn chitu(magic: u32, key: u32) -> Vec<u8> {
    let mut b = vec![0u8; 112];
    let mut put = |at: usize, v: u32| b[at..at + 4].copy_from_slice(&v.to_le_bytes());
    let passes = if magic == 0x12FD_0019 { 2 } else { 1 };
    put(0, magic);
    put(4, 2);
    put(8, 20f32.to_bits());
    put(12, 15f32.to_bits());
    put(32, 0.5f32.to_bits());
    put(52, WIDE as u32);
    put(56, TALL as u32);
    put(64, 112);
    put(68, 10);
    put(76, 3700);
    put(80, 1);
    put(92, passes);
    put(100, key);
    let mut data = Vec::new();
    let from = 112 + 36 * 10 * passes as usize;
    for i in 0..10 * passes {
        let mut d = Vec::new();
        for (n, on) in spans() {
            if passes == 2 {
                let mut n = n;
                while n > 0 {
                    let k = n.min(125);
                    d.push(k as u8 | if on { 0x80 } else { 0 });
                    n -= k;
                }
            } else {
                d.push(if on { 0xFF } else { 0x80 });
                if n < 128 {
                    d.push(n as u8);
                } else {
                    d.extend([0x80 | (n >> 8) as u8, n as u8]);
                }
            }
        }
        if key != 0 {
            d = chitu::stir(&d, key, i);
        }
        b.extend(((i % 10 + 1) as f32 * 0.5).to_le_bytes());
        b.extend([0; 8]);
        b.extend(((from + data.len()) as u32).to_le_bytes());
        b.extend((d.len() as u32).to_le_bytes());
        b.extend([0; 16]);
        data.extend(d);
    }
    b.extend(data);
    b
}

fn goo() -> Vec<u8> {
    let mut b = vec![0u8; 195_477];
    b[4..12].copy_from_slice(b"\x07\0\0\0DLP\0");
    b[92..96].copy_from_slice(b"Mars");
    let mut put = |at: usize, v: u32| b[at..at + 4].copy_from_slice(&v.to_be_bytes());
    put(SHAPE, 10);
    put(SHAPE + 4, (WIDE as u32) << 16 | TALL as u32);
    put(SHAPE + 10, 20f32.to_bits());
    put(SHAPE + 14, 15f32.to_bits());
    put(SHAPE + 22, 0.5f32.to_bits());
    put(195_470, 195_477);
    let mut d = vec![0x55];
    for (n, on) in spans() {
        // 白的分成两串：写明的 250，再亮 5。
        if on {
            d.extend([0x50 | (n as u8 - 1) & 15, 250, (n as u8 - 1) >> 4, 0x80 | 5]);
        } else {
            d.extend([0x10 | (n & 15) as u8, (n >> 4) as u8]);
        }
    }
    d.push(0);
    for i in 0..10 {
        let mut h = [0u8; 70];
        h[6..10].copy_from_slice(&((i + 1) as f32 * 0.5).to_be_bytes());
        h[66..70].copy_from_slice(&(d.len() as u32).to_be_bytes());
        b.extend(h);
        b.extend(&d);
        b.extend(b"\r\n");
    }
    b
}

const SHAPE: usize = 195_310;

fn anycubic() -> Vec<u8> {
    let mut b = b"ANYCUBIC\0\0\0\0".to_vec();
    b.resize(48, 0);
    let put = |b: &mut Vec<u8>, at: usize, v: u32| b[at..at + 4].copy_from_slice(&v.to_le_bytes());
    put(&mut b, 12, 1);
    put(&mut b, 20, 48);
    let own = b.len();
    b.extend(b"HEADER\0\0\0\0\0\0");
    b.resize(own + 96, 0);
    put(&mut b, own + 16, 500f32.to_bits());
    put(&mut b, own + 20, 0.5f32.to_bits());
    put(&mut b, own + 56, 1);
    put(&mut b, own + 60, WIDE as u32);
    put(&mut b, own + 64, TALL as u32);
    let list = b.len();
    put(&mut b, 36, list as u32);
    b.extend(b"LAYERDEF\0\0\0\0");
    b.extend([0; 4]);
    b.extend(10u32.to_le_bytes());
    let mut d = Vec::new();
    for (n, on) in spans() {
        d.extend([if on { 0xF0 } else { 0 } | (n >> 8) as u8, n as u8]);
    }
    let from = (b.len() + 320) as u32;
    for _ in 0..10 {
        for v in [from, d.len() as u32, 0, 0, 0, 0.5f32.to_bits(), 0, 0] {
            b.extend(v.to_le_bytes());
        }
    }
    b.extend(d);
    b
}

fn sl1() -> Vec<u8> {
    let mut png = Vec::new();
    let mut e = png::Encoder::new(&mut png, WIDE as u32, TALL as u32);
    e.set_color(png::ColorType::Grayscale);
    let all: Vec<u8> = (0..WIDE * TALL)
        .map(|i| if dot(i % WIDE, i / WIDE) { 255 } else { 0 })
        .collect();
    let mut w = e.write_header().unwrap();
    w.write_image_data(&all).unwrap();
    w.finish().unwrap();
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let how = zip::write::SimpleFileOptions::default();
    let ini = "display_width = 20\ndisplay_height = 15\ndisplay_pixels_x = 40\ndisplay_pixels_y = 30\ndisplay_mirror_x = 0\nlayer_height = 0.5\n";
    let mut add = |name: &str, b: &[u8]| {
        z.start_file(name, how).unwrap();
        z.write_all(b).unwrap();
    };
    add("prusaslicer.ini", ini.as_bytes());
    add(
        "config.ini",
        b"layerHeight = 0.5\nprintTime = 60.5\nprinterModel = SL1\n",
    );
    add("thumbnail/thumbnail400x400.png", b"no");
    for i in 0..10 {
        add(&format!("job{i:05}.png"), &png);
    }
    z.finish().unwrap().into_inner()
}

#[test]
fn every_kind() {
    let photon = chitu(0x12FD_0019, 0);
    let ctb = chitu(0x12FD_0086, 0);
    let stirred = chitu(0x12FD_0106, 0x1234_5678);
    for (name, b) in [("photon", &photon), ("ctb", &ctb), ("stirred", &stirred)] {
        assert!(chitu::is(b));
        check(name, &chitu::read(b).ok().unwrap());
    }
    check("goo", &goo::read(&goo()).ok().unwrap());
    check("pw0", &anycubic::read(&anycubic(), "pw0").ok().unwrap());
    let zip = sl1();
    let s = zipped::read(&zip).ok().unwrap();
    assert_eq!((s.seconds, s.machine.as_str()), (60, "SL1"));
    check("sl1", &s);
}

/// 中间一层画到一半才发现坏了，画过的地方又在别的层外面。
#[test]
fn a_layer_broken_halfway() {
    let own = Stack {
        wide: WIDE,
        tall: TALL,
        pixel: [0.5; 2],
        heights: vec![1.0, 2.0, 3.0, 4.0, 5.0],
        mirrored: false,
        seconds: 0,
        machine: String::new(),
        layer: Box::new(|i, pen| {
            if i == 2 {
                pen.run(WIDE * TALL, 255);
                return None;
            }
            for (n, on) in spans() {
                pen.run(n, if on { 255 } else { 0 });
            }
            Some(())
        }),
    };
    let m = solid(&own).unwrap();
    assert_eq!(m.notes.len(), 1);
    assert!(m.bounds.max[0] < 5.5 && m.bounds.min[0] > -5.5);
}

#[test]
fn opened_whole() {
    let file = |b: Vec<u8>| Arc::new(Source::from_vec("a.ctb", b));
    let ctb = chitu(0x12FD_0086, 7);
    let s = open(&file(ctb.clone()), "ctb").unwrap().unwrap();
    assert_eq!(s.info().format, Format::Resin);
    // 断在半路的：读得到的几层照样显示。
    let half = ctb.len() - 200;
    assert!(open(&file(ctb[..half].to_vec()), "ctb").unwrap().is_ok());
    for n in [4, 60, 112, 300] {
        assert!(open(&file(ctb[..n].to_vec()), "ctb").unwrap().is_err());
    }
    let mut locked = ctb;
    locked[..4].copy_from_slice(&0x12FD_0107u32.to_le_bytes());
    assert!(open(&file(locked), "ctb").unwrap().is_err());
    assert!(open(&file(b"text".to_vec()), "ctb").is_none());
}
