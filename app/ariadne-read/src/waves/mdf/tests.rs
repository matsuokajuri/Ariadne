use super::*;

/// 边写边记住各块的位置，链接最后填。
struct Made(Vec<u8>);

impl Made {
    fn new() -> Made {
        let mut b = b"MDF     4.10    test    \0\0\0\0".to_vec();
        b.extend(410u16.to_le_bytes());
        b.resize(64, 0);
        Made(b)
    }

    fn put(&mut self, id: &str, links: &[u64], data: &[u8]) -> u64 {
        while !self.0.len().is_multiple_of(8) {
            self.0.push(0);
        }
        let at = self.0.len() as u64;
        self.0.extend(b"##");
        self.0.extend(id.as_bytes());
        self.0.extend([0; 4]);
        self.0
            .extend((24 + links.len() as u64 * 8 + data.len() as u64).to_le_bytes());
        self.0.extend((links.len() as u64).to_le_bytes());
        for l in links {
            self.0.extend(l.to_le_bytes());
        }
        self.0.extend(data);
        at
    }

    fn text(&mut self, s: &str) -> u64 {
        self.put("TX", &[], &[s.as_bytes(), b"\0"].concat())
    }

    fn channel(&mut self, next: u64, name: &str, change: u64, kind: [u8; 4], at: [u32; 2]) -> u64 {
        let name = self.text(name);
        let unit = self.put("MD", &[], b"<CNunit><TX>km/h</TX></CNunit>");
        let mut d = kind.to_vec();
        d.extend(at[0].to_le_bytes());
        d.extend(at[1].to_le_bytes());
        d.resize(80, 0);
        self.put("CN", &[next, 0, name, 0, change, 0, unit, 0], &d)
    }

    fn group(
        &mut self,
        next: u64,
        channels: u64,
        id: u64,
        count: u64,
        long: u32,
        words: bool,
    ) -> u64 {
        let mut d = id.to_le_bytes().to_vec();
        d.extend(count.to_le_bytes());
        d.extend(u16::from(words).to_le_bytes());
        d.extend([0; 6]);
        d.extend(long.to_le_bytes());
        d.extend([0; 4]);
        self.put("CG", &[next, channels, 0, 0, 0, 0], &d)
    }

    fn done(mut self, group: u64) -> Vec<u8> {
        // 头必须在 64：先占好位置，内容写在前面留的空里。
        let mut head = Vec::new();
        head.extend(b"##HD\0\0\0\0");
        head.extend(104u64.to_le_bytes());
        head.extend(6u64.to_le_bytes());
        for l in [group, 0, 0, 0, 0, 0] {
            head.extend(l.to_le_bytes());
        }
        head.extend(1_600_000_000_000_000_000u64.to_le_bytes());
        head.resize(104, 0);
        self.0[64..168].copy_from_slice(&head);
        self.0
    }
}

fn start() -> Made {
    let mut m = Made::new();
    m.0.resize(168, 0);
    m
}

fn linear(m: &mut Made, a: f64, k: f64) -> u64 {
    let mut d = vec![1, 0, 0, 0, 0, 0, 2, 0];
    d.extend([0; 16]);
    d.extend(a.to_le_bytes());
    d.extend(k.to_le_bytes());
    m.put("CC", &[0, 0, 0, 0], &d)
}

fn rows() -> Vec<u8> {
    (0..5u16)
        .flat_map(|i| {
            let mut r = (f64::from(i) * 0.5).to_le_bytes().to_vec();
            r.extend((i * 10).to_le_bytes());
            r
        })
        .collect()
}

fn made(pack: impl Fn(&mut Made, Vec<u8>) -> u64) -> Vec<u8> {
    let mut m = start();
    let change = linear(&mut m, 1.0, 2.0);
    let text = m.channel(0, "Note", 0, [0, 0, 6, 0], [0, 16]);
    let speed = m.channel(text, "Speed", change, [0, 0, 0, 0], [8, 16]);
    let time = m.channel(speed, "t", 0, [2, 1, 4, 0], [0, 64]);
    let g = m.group(0, time, 0, 5, 10, false);
    let data = pack(&mut m, rows());
    let dg = m.put("DG", &[0, g, data, 0], &[0; 8]);
    m.done(dg)
}

fn check(b: &[u8]) {
    let r = read(&Arc::new(Source::from_vec("a.mf4", b.to_vec()))).unwrap();
    assert_eq!(r.page_count(), 1);
    assert_eq!(r.facts.date.as_deref(), Some("2020-09-13 12:26:40"));
    assert_eq!(r.facts.warnings.len(), 1);
    let p = r.page(0).unwrap();
    assert_eq!((p.title.as_str(), p.y.unit.as_str()), ("Speed", "km/h"));
    assert_eq!(p.x.title, "t");
    assert_eq!(p.traces[0].x, [0.0, 0.5, 1.0, 1.5, 2.0]);
    assert_eq!(p.traces[0].y, [1.0, 21.0, 41.0, 61.0, 81.0]);
}

#[test]
fn channels_of_every_packing() {
    use std::io::Write as _;
    let zip = |b: &[u8]| {
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        z.write_all(b).unwrap();
        z.finish().unwrap()
    };
    let packed = |kind: u8, wide: u32, long: usize, z: &[u8]| {
        let mut d = b"DT".to_vec();
        d.extend([kind, 0]);
        d.extend(wide.to_le_bytes());
        d.extend((long as u64).to_le_bytes());
        d.extend((z.len() as u64).to_le_bytes());
        d.extend(z);
        d
    };
    check(&made(|m, d| m.put("DT", &[], &d)));
    check(&made(|m, d| {
        let (a, b) = d.split_at(17);
        let a = m.put("DT", &[], a);
        let b = m.put("DZ", &[], &packed(0, 0, b.len(), &zip(b)));
        let l = m.put("DL", &[0, a, b], &[0; 24]);
        m.put("HL", &[l], &[0; 8])
    }));
    check(&made(|m, d| {
        // 一列一列地存。
        let own: Vec<u8> = (0..10)
            .flat_map(|c| d.iter().skip(c).step_by(10).copied())
            .collect();
        m.put("DZ", &[], &packed(1, 10, d.len(), &zip(&own)))
    }));
}

#[test]
fn mixed_records_are_sorted() {
    let mut m = start();
    let a = m.channel(0, "A", 0, [0, 0, 2, 0], [0, 8]);
    let c = m.channel(0, "C", 0, [0, 0, 0, 4], [0, 4]);
    let words = m.group(0, 0, 3, 1, 0, true);
    let two = m.group(words, c, 2, 1, 1, false);
    let one = m.group(two, a, 1, 2, 1, false);
    let mut d = vec![1, 0xff, 3, 2, 0, 0, 0, b'h', b'i', 2, 0x7f, 1, 5];
    d.push(9);
    let data = m.put("DT", &[], &d);
    let dg = m.put("DG", &[0, one, data, 0], &[1, 0, 0, 0, 0, 0, 0, 0]);
    let b = m.done(dg);
    let r = read(&Arc::new(Source::from_vec("a.mf4", b))).unwrap();
    let y = |i| r.page(i).unwrap().traces[0].y.clone();
    assert_eq!(y(0), [-1.0, 5.0]);
    assert_eq!(y(1), [7.0]);
}

#[test]
fn values_and_conversions() {
    let c = |kind, bit, bits| Cell {
        kind,
        byte: 0,
        bit,
        bits,
        void: None,
    };
    let whole = |signed, big| Kind::Whole { signed, big };
    assert_eq!(c(whole(false, true), 0, 16).get(&[1, 2], 0, 0), 258.0);
    assert_eq!(c(whole(true, false), 2, 3).get(&[0b0001_1100], 0, 0), -1.0);
    assert_eq!(
        c(Kind::Real { big: false }, 0, 16).get(&[0, 0xc0], 0, 0),
        -2.0
    );
    let void = Cell {
        void: Some(1),
        ..c(whole(false, false), 0, 8)
    };
    assert!(void.get(&[7, 2], 0, 1).is_nan());
    assert_eq!(void.get(&[7, 1], 0, 1), 7.0);
    let t = |between| Change::Table(vec![(0.0, 0.0), (10.0, 100.0)], between);
    assert_eq!(t(true).of(2.5), 25.0);
    assert_eq!(t(false).of(2.5), 0.0);
    assert_eq!(t(false).of(99.0), 100.0);
    assert_eq!(Change::Ratio([0.0, 1.0, 0.0, 0.0, 0.0, 2.0]).of(4.0), 2.0);
    assert_eq!(Change::Ranges(vec![(1.0, 2.0, 5.0)], -1.0).of(1.5), 5.0);
}

#[test]
fn long_lines_keep_their_ends() {
    let y: Vec<f64> = (0..10_000)
        .map(|i| if i == 777 { 9.0 } else { 0.0 })
        .collect();
    let x = (0..10_000).map(f64::from).collect();
    let (x, y) = thin(x, y, 100);
    assert!(y.len() <= 102);
    let top = y.iter().position(|v| *v == 9.0).unwrap();
    assert_eq!(x[top], 777.0);
}

#[test]
fn broken_ones_end() {
    let whole = made(|m, d| m.put("DT", &[], &d));
    for n in (0..whole.len()).step_by(7) {
        let own = Arc::new(Source::from_vec("a.mf4", whole[..n].to_vec()));
        if let Some(r) = read(&own) {
            for i in 0..r.page_count() {
                let _ = r.page(i);
            }
        }
    }
    let mut seed = 7u32;
    for _ in 0..400 {
        let mut b = whole.clone();
        for _ in 0..4 {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let at = 64 + (seed >> 8) as usize % (b.len() - 64);
            b[at] = seed as u8;
        }
        if let Some(r) = read(&Arc::new(Source::from_vec("a.mf4", b))) {
            for i in 0..r.page_count().min(8) {
                let _ = r.page(i);
            }
        }
    }
}
