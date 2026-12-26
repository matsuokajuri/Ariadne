//! 自带的 MIDI 音色库：每件乐器都有声音，音高对得上。

use std::sync::Arc;

use specular_core::Source;
use specular_synth::smf;
use specular_video::{audio, parse_source, synth_sound};

/// 左声道的音高：自相关最大的那个周期。
fn pitch(x: &[f32], rate: f32) -> f32 {
    let mean = x.iter().sum::<f32>() / x.len() as f32;
    let x: Vec<f32> = x.iter().map(|v| v - mean).collect();
    let much = |lag: usize| -> f32 {
        let pairs = x.iter().zip(&x[lag..]);
        pairs.map(|(a, b)| a * b).sum::<f32>() / (x.len() - lag) as f32
    };
    let all: Vec<f32> = (60..900).map(much).collect();
    let top = all.iter().copied().fold(0.0, f32::max);
    // 两个、三个周期也一样像，取最短的。
    let k = (1..all.len() - 1)
        .find(|&k| all[k] > 0.9 * top && all[k] >= all[k - 1] && all[k] >= all[k + 1])
        .expect("听不出音高");
    rate / (k + 60) as f32
}

fn render(program: u8, key: u8) -> Vec<f32> {
    let song = smf::build("t", program, &[(key, 0, 1920)]);
    let source = Arc::new(Source::from_vec("t.mid", song));
    let movie = parse_source(&source, true, None).unwrap();
    let track = movie.audio.unwrap();
    assert_eq!(track.codec.name(), "MIDI (MuseScore General)");
    let (x, channels, rate) = audio::decode_track(&track, &source).unwrap();
    assert_eq!((channels, rate), (2, 44_100));
    x.into_iter().step_by(2).collect()
}

#[test]
fn every_instrument_sounds_in_tune() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/sounds/MuseScore_General.sf3");
    let font = std::fs::read(file).unwrap().leak();
    synth_sound::set_own_soundfont("MuseScore General", font);
    // 琴、风琴、吉他、贝斯、提琴、合唱、小号、萨克斯、长笛。
    for (program, key) in [
        (0, 69),
        (19, 57),
        (24, 57),
        (33, 45),
        (40, 69),
        (42, 57),
        (52, 69),
        (56, 69),
        (66, 57),
        (73, 69),
    ] {
        let x = render(program, key);
        let hz = pitch(&x[11_025..22_050], 44_100.0);
        let want = 440.0 * 2f32.powf((f32::from(key) - 69.0) / 12.0);
        let cents = 1200.0 * (hz / want).log2();
        assert!(cents.abs() < 35.0, "{program}：{hz}，应该是 {want}");
        let end = &x[x.len() - 2000..];
        assert!(end.iter().all(|v| v.abs() < 0.01), "{program} 停不下来");
    }
    // 其余的至少有声音，也不过载。
    for program in 0..128 {
        let x = render(program, 60);
        let top = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!((0.005..1.0).contains(&top), "{program}：{top}");
    }
}
