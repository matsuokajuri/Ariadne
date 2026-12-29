use super::*;

const WIN: (f32, f32) = (3840.0, 2160.0);

#[test]
fn only_a_picture_shown_larger_than_it_is_gets_a_target() {
    assert_eq!(
        target((1920, 1080), (3840.0, 2160.0), WIN),
        Some((3840, 2160))
    );
    assert_eq!(target((1920, 1080), (1920.0, 1080.0), WIN), None);
    // 取整差的一两个像素不算放大。
    assert_eq!(target((1920, 1080), (1921.0, 1080.4), WIN), None);
    assert_eq!(target((3840, 2160), (1920.0, 1080.0), WIN), None);
    // 像素不是方的：只在一个方向上放大。
    assert_eq!(target((720, 576), (1024.0, 576.0), WIN), Some((1024, 576)));
}

#[test]
fn a_picture_much_larger_than_the_window_is_held_back() {
    let t = target((1920, 1080), (15360.0, 8640.0), WIN).unwrap();
    assert_eq!(t, (5760, 3240));
    // 窗口比片子还小，又放大看一角：至少有片子那么大。
    let t = target((1920, 1080), (2880.0, 1620.0), (960.0, 540.0)).unwrap();
    assert_eq!(t, (1920, 1080));
}

#[test]
fn the_size_waits_until_the_window_stops_changing() {
    let mut u = Upscale::default();
    let from = (1280, 720);
    assert_eq!(u.steady(from, (1920, 1080), false), (1920, 1080));
    // 一直在变，先用着原来的。
    assert_eq!(u.steady(from, (2000, 1125), false), (1920, 1080));
    assert_eq!(u.steady(from, (2560, 1440), false), (1920, 1080));
    std::thread::sleep(STEADY);
    assert_eq!(u.steady(from, (2560, 1440), false), (2560, 1440));
    // 停着的画面没有下一帧可等；换了片子也马上换。
    assert_eq!(u.steady(from, (1920, 1080), true), (1920, 1080));
    assert_eq!(u.steady((640, 360), (2560, 1440), false), (2560, 1440));
}

#[test]
fn a_film_too_fast_for_the_card_is_tried_again_only_when_slowed_down() {
    let every = |ms| Pace::Every(Duration::from_millis(ms));
    assert!(every(8).holds(every(8)));
    assert!(every(8).holds(every(4)));
    assert!(every(8).holds(Pace::Still));
    assert!(!every(8).holds(every(16)));
    // 大小不合适，快慢都没有用。
    assert!(Pace::Still.holds(every(40)));
}

#[cfg(windows)]
#[test]
fn a_flat_picture_proves_nothing() {
    use driver::{Seen, judge};
    let (w, h, pitch) = (16, 4, 16 * 8 + 32);
    let mut all = vec![40u8; pitch * h];
    assert_eq!(judge(&all, pitch, w), Seen::Flat);
    for y in 0..h {
        for x in 0..w {
            let v = (x * 16) as u8;
            all[y * pitch + x * 4..][..4].fill(v);
            all[y * pitch + (w + x) * 4..][..4].fill(v);
        }
    }
    assert_eq!(judge(&all, pitch, w), Seen::Same);
    for y in 0..h {
        all[y * pitch..][..4].fill(9);
    }
    assert_eq!(judge(&all, pitch, w), Seen::Different);
}
