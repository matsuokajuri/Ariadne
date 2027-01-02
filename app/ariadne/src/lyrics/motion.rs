//! 唱到的词怎么动、怎么亮，照搬自作者的另一个项目 Lyriplume（MIT 许可证）：词唱到时抬起一点、
//! 胀大一点，唱完落回原来的大小，留在高处；光来得慢、去得也慢，快的词一个接一个地亮，不会一闪一闪。
//!
//! 数字一个都没有改。时间都以秒计。

use std::ops::Range;

use super::Word;

/// 抬起多高、胀多大、虚多少：字号或原来大小的几倍。
pub const RISE: f64 = 0.07;
pub const SWELL: f64 = 0.06;
pub const SOFT: f64 = 0.011;
/// 唱过的颜色到没唱的颜色，中间化开多宽的一半：字号的几倍，至少多少像素。
pub const FEATHER: f64 = 0.35;
pub const LEAST_FEATHER: f64 = 2.0;
/// 词的右边多算出去一点，最后一个字的笔画才全部染上。
pub const OVERHANG: f64 = 0.15;

/// 唱完以后，胀大的落回去要多久；光暗下去要多久。
pub const RELEASE: f64 = 0.35;
pub const AFTERGLOW: f64 = 0.75;

const LEAST_RISE: f64 = 0.25;
const ATTACK: (f64, f64) = (0.06, 0.18);
const GLOW_ATTACK: (f64, f64) = (0.2, 0.8);
/// 一段里的词隔得这么近就算一起唱的。
const JOINED: f64 = 0.05;

/// 光：离字近的一圈和远的一圈，字号的几倍。
pub const NEAR: f64 = 0.28;
pub const FAR: f64 = 1.15;
/// 远处的光从描粗了一点的字上来，细笔画不然就化没了。
pub const FAR_THICK: f64 = 0.14;
/// 各有多浓、掺多少白。
pub const CORE: (f64, f64) = (0.08, 0.9);
pub const NEAR_INK: (f64, f64) = (0.22, 0.6);
pub const FAR_INK: (f64, f64) = (0.26, 0.35);

pub fn smooth(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// 一行里一起动的一段字，和唱在里面的词。
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub range: Range<usize>,
    pub words: Vec<usize>,
}

/// 抬起多少：唱之前是 0，唱完是 1，以后一直是 1。
pub fn rise(start: f64, end: f64, t: f64) -> f64 {
    if t <= start {
        return 0.0;
    }
    smooth((t - start) / (end - start).max(LEAST_RISE))
}

/// 胀大多少：短的词到 0.55，唱一秒以上的到 1，唱完落回 0。
pub fn emphasis(start: f64, end: f64, t: f64) -> f64 {
    if t <= start {
        return 0.0;
    }
    let long = (end - start).max(0.001);
    let attack = (long * 0.5).clamp(ATTACK.0, ATTACK.1);
    let most = 0.55 + 0.45 * smooth((long - 0.2) / 0.8);
    let level = most * smooth((t.min(end) - start) / attack);
    if t < end {
        return level;
    }
    level * (1.0 - smooth((t - end) / RELEASE))
}

/// 唱得长的词最亮时的光。
pub const BRIGHTEST: f64 = 0.6;

/// 光有多亮：短的词到 0.35，唱得长的到 [`BRIGHTEST`]，唱完慢慢暗下去。
pub fn glow(start: f64, end: f64, t: f64) -> f64 {
    if t <= start {
        return 0.0;
    }
    let long = end - start;
    let attack = (long * 0.75).clamp(GLOW_ATTACK.0, GLOW_ATTACK.1);
    let most = 0.35 + (BRIGHTEST - 0.35) * smooth((long - 0.25) / 1.0);
    most * smooth((t - start) / attack) * (1.0 - smooth((t - end) / AFTERGLOW))
}

/// 一段字此刻抬起、胀大、发光各多少：从它的第一个词抬到最后一个词；连着唱的词只胀一次、亮一次。
pub fn evaluate(words: &[Word], piece: &Piece, t: f64) -> (f64, f64, f64) {
    let mut own = piece.words.iter().filter_map(|i| words.get(*i));
    let Some(first) = own.next() else {
        return (0.0, 0.0, 0.0);
    };
    let (mut start, mut end) = (first.at, first.end);
    let mut sung = (first.at, first.end);
    let (mut big, mut lit) = (0.0f64, 0.0f64);
    let mut add = |(from, to): (f64, f64)| {
        big = big.max(emphasis(from, to, t));
        lit = lit.max(glow(from, to, t));
    };
    for w in own {
        start = start.min(w.at);
        end = end.max(w.end);
        if w.at >= sung.0 && w.at <= sung.1 + JOINED {
            sung.1 = sung.1.max(w.end);
        } else {
            add(sung);
            sung = (w.at, w.end);
        }
    }
    add(sung);
    (rise(start, end, t), big, lit)
}

/// 把一行字分成各自动的几段：一个词一段，词和词中间的字跟着前一个词；叠在一起的词、
/// 在 `whole` 的同一段里的（比如一个注音盖着两个词）合成一段。
pub fn pieces(words: &[Word], len: usize, whole: &[Range<usize>]) -> Vec<Piece> {
    let mut order: Vec<usize> = (0..words.len()).collect();
    order.sort_by_key(|i| words[*i].range.start.min(len));
    let mut all: Vec<Piece> = Vec::new();
    for i in order {
        let start = words[i].range.start.min(len);
        let end = words[i].range.end.clamp(start, len);
        match all.last_mut() {
            Some(last) if start < last.range.end || end == start => {
                last.words.push(i);
                last.range.end = last.range.end.max(end);
            }
            _ => all.push(Piece {
                range: start..end,
                words: vec![i],
            }),
        }
    }
    // 盖住整行：开头的字归第一段，词中间的归前一段。
    for i in 0..all.len() {
        if i == 0 {
            all[i].range.start = 0;
        }
        all[i].range.end = all.get(i + 1).map_or(len, |p| p.range.start);
    }
    for r in whole.iter().filter(|r| r.end > r.start) {
        let first = all.iter().position(|p| p.range.end > r.start);
        let last = all.iter().rposition(|p| p.range.start < r.end);
        let (Some(first), Some(last)) = (first, last) else {
            continue;
        };
        if last <= first {
            continue;
        }
        let rest: Vec<Piece> = all.drain(first + 1..=last).collect();
        for p in rest {
            all[first].range.end = p.range.end;
            all[first].words.extend(p.words);
        }
    }
    for p in &mut all {
        p.words.sort_unstable();
    }
    all
}

/// 隔这么近就接着唱，染色的边不停下来。
const REST: f64 = 0.05;
/// 停下来之前、重新开始之后，边在一个词的多长一段里变利、变柔。
const RESTING: f64 = 0.4;

/// 唱到哪儿，和那里的边有多柔：接着往下一个词走时是 1，停着时是 0，唱过的词才染得满。
/// 一个词都没开始是 `None`。`bounds`：每个词的左右两边。
pub fn reveal(words: &[Word], bounds: &[(f64, f64)], t: f64) -> Option<(f64, f64)> {
    let mut found: Option<(f64, usize, f64)> = None;
    for (i, (w, (left, right))) in words.iter().zip(bounds).enumerate() {
        if t < w.at {
            continue;
        }
        let part = if t >= w.end || w.end <= w.at {
            1.0
        } else {
            (t - w.at) / (w.end - w.at)
        };
        let x = left + part * (right - left);
        // 和声可能和主唱同时唱：只有一条边，跟着走得最远的。
        if found.is_none_or(|f| x >= f.0) {
            found = Some((x, i, part));
        }
    }
    found.map(|(x, i, part)| (x, softness(words, i, part)))
}

fn softness(words: &[Word], i: usize, part: f64) -> f64 {
    let w = &words[i];
    let on = words.iter().any(|o| o.end > w.end && o.at <= w.end + REST);
    let from = words.iter().any(|o| o.at < w.at && o.end >= w.at - REST);
    let ease = |on: bool, v: f64| if on { 1.0 } else { smooth(v / RESTING) };
    ease(from, part).min(ease(on, 1.0 - part))
}

/// 整行唱完是什么时候。
pub fn end(words: &[Word]) -> f64 {
    words.iter().map(|w| w.end).fold(0.0, f64::max)
}

/// 每个词的右边多算出去一点，到下一个词最多一半。
pub fn overhang(most: f64, bounds: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let all = bounds.iter().map(|w| {
        let after = bounds.iter().filter(|o| o.0 >= w.1 - 0.01 && o.1 > w.1);
        let next = after.map(|o| o.0).fold(f64::INFINITY, f64::min);
        (w.0, w.1 + ((next - w.1) / 2.0).clamp(0.0, most))
    });
    all.collect()
}

/// 一个词的光照到哪儿：它比字铺得开，词唱完时正好把四周都照到，没唱到时一点也没有。
pub fn light(left: f64, right: f64, edge: f64, feather: f64, size: f64) -> f64 {
    let sung = ((edge - left) / (right - left).max(1.0)).clamp(0.0, 1.0);
    if sung >= 1.0 {
        return f64::INFINITY;
    }
    edge + sung.powi(3) * (FAR * size + feather) - (1.0 - sung).powi(3) * feather
}

/// 间奏短于这么久就没有那三个点。
pub const INTERLUDE: f64 = 8.0;

/// 一个点多大、两个点隔多远：字号的几倍。
pub const DOT: f64 = 0.3;
pub const DOT_STEP: f64 = 0.62;

const BREATH: (f64, f64) = (4.0, 0.12);
const CLOSING: f64 = 1.0;
const CLOSING_PEAK: f64 = 1.25;
const CLOSING_END: f64 = 0.4;

/// 间奏时的三个点：一起多大、多浓，各自亮了多少。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dots {
    pub scale: f64,
    pub opacity: f64,
    pub lit: [f64; 3],
}

impl Dots {
    /// 间奏还没到。
    pub const REST: Dots = Dots {
        scale: 1.0,
        opacity: 1.0,
        lit: [0.0; 3],
    };

    /// 慢慢地一呼一吸，一个接一个亮起来，下一句之前胀一下再消失。
    pub fn at(start: f64, end: f64, t: f64) -> Dots {
        let long = (end - start).max(0.001);
        let gone = (t - start).clamp(0.0, long);
        let closing = CLOSING.min(long / 4.0);
        // 整组要走的时候，最后一个点正好亮完。
        let progress = (gone / (long - closing)).min(1.0) * 3.0;
        let breath = 1.0 + BREATH.1 * (std::f64::consts::TAU * gone / BREATH.0).sin();
        let near = (1.0 - (long - gone) / closing).clamp(0.0, 1.0);
        let last = CLOSING_PEAK + (CLOSING_END - CLOSING_PEAK) * smooth((near - 0.4) / 0.6);
        let blend = smooth(near / 0.4);
        Dots {
            scale: breath + (last - breath) * blend,
            opacity: 1.0 - smooth((near - 0.55) / 0.45),
            lit: [0.0, 1.0, 2.0].map(|i| (progress - i).clamp(0.0, 1.0)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(at: f64, end: f64, range: Range<usize>) -> Word {
        Word { at, end, range }
    }

    /// “Hello bright world”，原项目测试里的那一句。
    fn hello() -> Vec<Word> {
        vec![
            word(10.0, 10.4, 0..5),
            word(10.4, 11.0, 6..12),
            word(11.2, 12.5, 13..18),
        ]
    }

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.0005
    }

    #[test]
    fn the_fill_follows_words_and_rests_in_gaps() {
        let (words, bounds) = (hello(), [(0.0, 50.0), (60.0, 120.0), (130.0, 200.0)]);
        let x = |t| reveal(&words, &bounds, t).map(|r| r.0);
        assert_eq!(x(9.9), None);
        assert!(near(x(10.2).unwrap(), 25.0));
        assert!(near(x(11.1).unwrap(), 120.0));
        assert!(near(x(30.0).unwrap(), 200.0));
        assert_eq!(end(&words), 12.5);
    }

    #[test]
    fn the_edge_is_sharp_where_it_rests() {
        let words = [
            word(1.0, 2.0, 0..1),
            word(2.0, 3.0, 1..2),
            word(4.0, 5.0, 2..3),
        ];
        let bounds = [(0.0, 10.0), (10.0, 20.0), (20.0, 30.0)];
        let soft = |t| reveal(&words, &bounds, t).unwrap().1;
        for (t, want) in [
            (1.0, 0.0),
            (1.5, 1.0),
            (2.0, 1.0),
            (3.0, 0.0),
            (3.5, 0.0),
            (4.5, 1.0),
            (5.0, 0.0),
            (60.0, 0.0),
        ] {
            assert!(near(soft(t), want), "{t}");
        }
        for i in 0..449 {
            let t = 1.0 + f64::from(i) * 0.01;
            assert!((soft(t + 0.01) - soft(t)).abs() <= 0.05, "{t}");
        }
    }

    #[test]
    fn overlapping_voices_do_not_pull_the_fill_back() {
        let words = [word(1.0, 3.0, 0..4), word(1.0, 2.0, 5..9)];
        let r = reveal(&words, &[(0.0, 40.0), (50.0, 90.0)], 2.5);
        assert!(near(r.unwrap().0, 90.0));
    }

    #[test]
    fn sung_words_stay_risen_while_the_swell_fades() {
        let (a, b) = (10.0, 11.0);
        assert_eq!((rise(a, b, 9.9), emphasis(a, b, 9.9)), (0.0, 0.0));
        assert!((0.4..=0.6).contains(&rise(a, b, 10.5)));
        assert!(near(emphasis(a, b, 10.5), 1.0));
        assert_eq!(rise(a, b, 30.0), 1.0);
        assert!((0.1..=0.99).contains(&emphasis(a, b, 11.1)));
        assert_eq!(emphasis(a, b, b + RELEASE), 0.0);
        assert!(emphasis(a, 10.2, 10.15) < emphasis(a, b, 10.5));
    }

    #[test]
    fn the_light_grows_with_a_long_note() {
        let a = 10.0;
        assert_eq!(glow(a, 11.5, a), 0.0);
        assert!((0.1..=0.3).contains(&glow(a, 11.5, 10.3)));
        assert!(near(glow(a, 11.5, 11.4), BRIGHTEST));
        assert!((0.3..=0.4).contains(&glow(a, 10.2, 10.2)));
        assert!((0.25..=0.5).contains(&glow(a, 11.5, 11.8)));
        assert!(glow(a, 11.5, 11.5 + AFTERGLOW).abs() < 1e-12);
    }

    #[test]
    fn pieces_cover_the_text_and_keep_readings_whole() {
        let words = hello();
        let cut =
            |p: &[Piece]| -> Vec<Range<usize>> { p.iter().map(|p| p.range.clone()).collect() };
        assert_eq!(cut(&pieces(&words, 18, &[])), [0..6, 6..13, 13..18]);
        // 一个注音盖着“bright world”，两个词就一起动。
        let merged = pieces(&words, 18, std::slice::from_ref(&(6..18)));
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[1].words, [1, 2]);
        let (up, big, lit) = evaluate(&words, &merged[1], 11.9);
        assert!(up > 0.0 && up < 1.0 && big > 0.0 && lit > 0.0);
    }

    #[test]
    fn characters_under_one_reading_swell_once() {
        let words = [word(1.0, 1.5, 0..1), word(1.5, 2.0, 1..2)];
        let all = pieces(&words, 2, std::slice::from_ref(&(0..2)));
        assert_eq!(all.len(), 1);
        let level = |i: i32| evaluate(&words, &all[0], 1.2 + f64::from(i) * 0.025).1;
        assert!((0..=30).all(|i| (level(i) - level(0)).abs() < 1e-6));
    }

    #[test]
    fn dots_light_up_breathe_and_vanish() {
        let at = |t| Dots::at(10.0, 26.0, t);
        let lit = |t: f64| at(t).lit.map(|v| (v * 1e6).round() / 1e6);
        assert_eq!(lit(10.0), [0.0, 0.0, 0.0]);
        assert_eq!(lit(12.5), [0.5, 0.0, 0.0]);
        assert_eq!(lit(17.5), [1.0, 0.5, 0.0]);
        assert_eq!(lit(22.5), [1.0, 1.0, 0.5]);
        assert_eq!(lit(25.0), [1.0, 1.0, 1.0]);
        for (t, want) in [
            (10.0, 1.0),
            (11.0, 1.12),
            (12.0, 1.0),
            (13.0, 0.88),
            (15.0, 1.12),
        ] {
            assert!((at(t).scale - want).abs() < 1e-6, "{t}");
        }
        for i in 0..479 {
            let t = 10.0 + f64::from(i) / 30.0;
            let step = at(t + 1.0 / 30.0).scale - at(t).scale;
            assert!((-0.08..=0.05).contains(&step), "{t}：{step}");
        }
        assert!((at(25.0).opacity - 1.0).abs() < 1e-6);
        assert!(at(25.4).scale > 1.2);
        assert!(at(25.9).opacity < 0.2);
        assert!(at(26.0).opacity.abs() < 1e-6);
        assert_eq!((at(3.0), at(40.0)), (at(10.0), at(26.0)));
    }
}
