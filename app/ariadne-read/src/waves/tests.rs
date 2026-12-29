use std::sync::Arc;

use specular_core::Source;

use super::*;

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
    assert!(is_edf(&b) && !is_edf(&b[..200]));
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
        if is_edf(&b) {
            drop(open(&Arc::new(Source::from_vec("a.edf", b))));
        }
    }
}
