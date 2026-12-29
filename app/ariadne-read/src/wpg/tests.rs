use super::*;

const ONE: &[u8] = include_bytes!("samples/one.wpg");
const TWO: &[u8] = include_bytes!("samples/two.wpg");

#[test]
fn the_first_version() {
    let a = read(ONE).unwrap();
    assert_eq!(a.size, (144.0, 108.0));
    assert!(!a.lost);
    let s = &a.svg;
    // 蓝底的矩形，从左下角量起。
    assert!(s.contains("M100 1700L1100 1700L1100 1000L100 1000Z"), "{s}");
    assert!(s.contains("fill=\"#0000ff\""));
    assert_eq!(s.matches("<ellipse").count(), 1);
    assert!(s.contains("stroke-dasharray"));
    assert!(s.contains(">WPG \u{fc}ber</text>"), "{s}");
    assert_eq!(s.matches("<image").count(), 1);
}

#[test]
fn the_second_version() {
    let a = read(TWO).unwrap();
    assert_eq!(a.size, (144.0, 108.0));
    let s = &a.svg;
    assert!(s.contains("<linearGradient"));
    // 挖空的形状是一条路径。
    assert!(
        s.contains("M1300 800L1800 800L1800 300L1300 300ZM1450 650")
            || s.contains("M1300 800L1800 800L1800 300L1300 300M1450 650"),
        "{s}"
    );
    assert!(s.contains("font-weight=\"bold\">Drawn</tspan>"));
    assert!(s.contains("> in WPG 2</tspan>"), "{s}");
    assert_eq!(s.matches("<image").count(), 1);
    // 透明度。
    assert!(s.contains("fill-opacity=\"0.75\""));
}

#[test]
fn opened_on_paper() {
    let s = crate::open(Arc::new(Source::from_vec("a.wpg", TWO.to_vec()))).unwrap();
    assert_eq!(s.info().width * 3, s.info().height * 4);
    let mut b = TWO.to_vec();
    b[12] = 1;
    assert!(crate::open(Arc::new(Source::from_vec("a.wpg", b))).is_err());
}

#[test]
fn squeezed_bits() {
    // 重复上一行、全一、照抄。
    let b = [3, 1, 2, 3, 0, 1, 0x80, 2, 0x83, 7];
    assert_eq!(
        one::unpack(&b, 3, 12),
        [1, 2, 3, 1, 2, 3, 0xFF, 0xFF, 7, 7, 7, 0]
    );
    // 三个字节一个点：照抄两个、重复上一行、再来一个和上一行异或的。
    let b = [0x7D, 3, 1, 1, 2, 3, 4, 5, 6, 0xFE, 0, 0x7E, 0x81, 1, 1, 1];
    assert_eq!(
        two::unpack(&b, 2, 6, 18),
        [1, 2, 3, 4, 5, 6, 1, 2, 3, 4, 5, 6, 0, 3, 2, 5, 4, 7]
    );
}

#[test]
fn torn_pictures() {
    for b in [ONE, TWO] {
        for n in 0..b.len() {
            let _ = read(&b[..n]);
        }
        for i in 16..b.len() {
            for x in [0xFF, 0x7F, 1] {
                let mut v = b.to_vec();
                v[i] ^= x;
                let _ = read(&v);
            }
        }
    }
}
