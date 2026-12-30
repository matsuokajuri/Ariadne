//! 照时间线把各条轨道混在一起，要哪一段混哪一段。

use std::collections::HashMap;
use std::sync::Arc;

use specular_video::stretch::stretched;

use super::project::{Block, Clip, Project, Track};

/// 去哪儿拿一小块录音。
pub(super) trait Shelf: Send {
    /// `None`：没有，或者读不出来。
    fn get(&mut self, b: &Block) -> Option<Vec<f32>>;
}

/// 改过速度、音高的片段，这么长以内才整个算出来。
const WHOLE: f64 = 30.0 * 60.0;
/// 换采样率时左右各看几个采样。
const TAPS: i64 = 16;

/// 一块采样，和最近一次是第几次混的时候用的。
type Used = (Arc<Vec<f32>>, u64);

pub(super) struct Mixer {
    pub rate: f64,
    tracks: Vec<Track>,
    shelf: Box<dyn Shelf>,
    /// 最近用过的，和是第几次混的时候用的。
    near: HashMap<(usize, usize, usize), Used>,
    /// 变了速度、音高的片段算好的样子。
    bent: HashMap<(usize, usize), Arc<Vec<f32>>>,
    turn: u64,
}

/// 片段从第几秒响到第几秒。
pub(super) fn span(c: &Clip, rate: f64) -> (f64, f64) {
    let end = c.at + c.len as f64 / rate * c.stretch;
    (c.at + c.trim.0, end - c.trim.1)
}

impl Mixer {
    pub fn new(p: &mut Project, shelf: Box<dyn Shelf>) -> Mixer {
        let mut tracks = std::mem::take(&mut p.tracks);
        // 全都静音了的，照样放出来。
        if tracks.iter().all(|t| t.muted) {
            tracks.iter_mut().for_each(|t| t.muted = false);
        }
        tracks.retain(|t| !t.muted && !t.clips.is_empty());
        Mixer {
            rate: p.rate,
            tracks,
            shelf,
            near: HashMap::new(),
            bent: HashMap::new(),
            turn: 0,
        }
    }

    /// 一共几秒。
    pub fn long(&self) -> f64 {
        let ends = self.tracks.iter().flat_map(|t| {
            let ends = t.clips.iter().map(|c| span(c, t.rate).1);
            ends.collect::<Vec<_>>()
        });
        ends.fold(0.0, f64::max)
    }

    /// 左右不一样。
    pub fn wide(&self) -> bool {
        self.tracks.iter().any(|t| t.gain[0] != t.gain[1])
    }

    /// 从第 `from` 个采样起混 `out.len()` 个。
    pub fn mix(&mut self, from: u64, out: &mut [[f32; 2]]) {
        self.turn += 1;
        out.fill([0.0; 2]);
        let rate = self.rate;
        for t in 0..self.tracks.len() {
            for c in 0..self.tracks[t].clips.len() {
                let track = &self.tracks[t];
                let clip = &track.clips[c];
                let gain = track.gain.map(|g| g as f32);
                let (start, end) = span(clip, track.rate);
                let first = ((start * rate).round().max(0.0) as u64).max(from);
                let last = ((end * rate).round().max(0.0) as u64).min(from + out.len() as u64);
                if first >= last {
                    continue;
                }
                let room = &mut out[(first - from) as usize..(last - from) as usize];
                // 每前进一个采样，录音里前进几个。
                let pace = track.rate / rate / clip.stretch;
                let at = (first as f64 / rate - clip.at) * track.rate / clip.stretch;
                let own = self.clip((t, c), at, pace, room.len());
                let clip = &self.tracks[t].clips[c];
                if clip.curve.is_empty() {
                    for (o, v) in room.iter_mut().zip(own) {
                        o[0] += v * gain[0];
                        o[1] += v * gain[1];
                    }
                    continue;
                }
                let mut k = 0;
                for (i, (o, v)) in room.iter_mut().zip(own).enumerate() {
                    let sec = (first + i as u64) as f64 / rate - clip.at;
                    let v = v * loud(&clip.curve, sec, &mut k) as f32;
                    o[0] += v * gain[0];
                    o[1] += v * gain[1];
                }
            }
        }
        let turn = self.turn;
        self.near.retain(|_, v| v.1 + 1 >= turn);
    }

    /// 片段里从第 `at` 个采样起，隔 `pace` 个取一个，取 `n` 个。
    fn clip(&mut self, id: (usize, usize), at: f64, pace: f64, n: usize) -> Vec<f32> {
        let track = &self.tracks[id.0];
        let clip = &track.clips[id.1];
        let up = 2f64.powf(clip.cents / 1200.0);
        let bent = (clip.stretch * up - 1.0).abs() > 1e-6;
        if bent && clip.len as f64 / track.rate <= WHOLE {
            let speed = 1.0 / (clip.stretch * up);
            let (len, rate) = (clip.len as usize, track.rate as u32);
            let own = match self.bent.get(&id) {
                Some(own) => Arc::clone(own),
                None => {
                    let all = self.raw(id, 0, len);
                    let own = Arc::new(stretched(&all, 1, rate, speed));
                    self.bent.insert(id, Arc::clone(&own));
                    own
                }
            };
            let (at, pace) = (at / speed, pace / speed);
            let from = at.floor() as i64 - margin(pace);
            let need = (n as f64 * pace).ceil() as usize + 2 * margin(pace) as usize + 2;
            let part: Vec<f32> = (0..need as i64)
                .map(|i| usize::try_from(from + i).ok())
                .map(|i| i.and_then(|i| own.get(i)).copied().unwrap_or(0.0))
                .collect();
            return resampled(&part, at - from as f64, pace, n);
        }
        if (pace - 1.0).abs() < 1e-12 {
            return self.raw(id, at.round() as i64, n);
        }
        let from = at.floor() as i64 - margin(pace);
        let need = (n as f64 * pace).ceil() as usize + 2 * margin(pace) as usize + 2;
        let part = self.raw(id, from, need);
        resampled(&part, at - from as f64, pace, n)
    }

    /// 录音里从第 `from` 个起的 `n` 个采样，没有的地方是零。
    fn raw(&mut self, id: (usize, usize), from: i64, n: usize) -> Vec<f32> {
        let mut out = vec![0.0; n];
        let end = from + n as i64;
        let blocks = &self.tracks[id.0].clips[id.1].blocks;
        let first = blocks
            .partition_point(|b| (b.0 as i64) <= from)
            .saturating_sub(1);
        for i in first..blocks.len() {
            let (at, block) = &self.tracks[id.0].clips[id.1].blocks[i];
            let at = *at as i64;
            if at >= end {
                break;
            }
            if matches!(block, Block::Silent(_) | Block::Away(_)) {
                continue;
            }
            let key = (id.0, id.1, i);
            let own = match self.near.get_mut(&key) {
                Some(own) => {
                    own.1 = self.turn;
                    Arc::clone(&own.0)
                }
                None => {
                    let own = Arc::new(self.shelf.get(block).unwrap_or_default());
                    self.near.insert(key, (Arc::clone(&own), self.turn));
                    own
                }
            };
            let a = at.max(from);
            let b = (at + own.len() as i64).min(end);
            if a < b {
                out[(a - from) as usize..(b - from) as usize]
                    .copy_from_slice(&own[(a - at) as usize..(b - at) as usize]);
            }
        }
        out
    }
}

fn margin(pace: f64) -> i64 {
    (TAPS as f64 * pace.max(1.0)).ceil() as i64 + 1
}

/// `part` 里从 `at` 起隔 `pace` 取一个：加窗的 sinc，变稀时先滤掉装不下的高音。
fn resampled(part: &[f32], at: f64, pace: f64, n: usize) -> Vec<f32> {
    use std::f64::consts::PI;
    let cut = 1.0 / pace.max(1.0);
    let reach = TAPS as f64 / cut;
    let take = |i: usize| {
        let x = at + i as f64 * pace;
        let (a, b) = ((x - reach).ceil().max(0.0) as usize, (x + reach).floor());
        let b = (b.max(0.0) as usize).min(part.len().saturating_sub(1));
        let mut sum = 0.0;
        for (k, v) in part.iter().enumerate().take(b + 1).skip(a) {
            let d = (x - k as f64) * cut;
            let w = 1.0 - (d / TAPS as f64).powi(2);
            let s = if d.abs() < 1e-9 {
                1.0
            } else {
                (PI * d).sin() / (PI * d)
            };
            sum += f64::from(*v) * s * w * w;
        }
        (sum * cut) as f32
    };
    (0..n).map(take).collect()
}

/// 音量曲线在第 `t` 秒的值：两点之间按分贝走直线。`k` 是上次用到第几个点。
fn loud(curve: &[(f64, f64)], t: f64, k: &mut usize) -> f64 {
    while *k < curve.len() && curve[*k].0 <= t {
        *k += 1;
    }
    let (Some(a), b) = (k.checked_sub(1).map(|i| curve[i]), curve.get(*k)) else {
        return curve.first().map_or(1.0, |c| c.1);
    };
    match b {
        Some(b) if b.0 > a.0 => a.1 * (b.1 / a.1).powf((t - a.0) / (b.0 - a.0)),
        _ => a.1,
    }
}
