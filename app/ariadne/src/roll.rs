//! MIDI 钢琴卷帘：从事件里配出音符，再按此刻的时间算出要画哪些方块。
//! 这里只算位置和颜色，画在 [`crate::gpu`]。

use std::collections::VecDeque;

use ariadne_lang::Key;
use specular_synth::smf::{self, Kind, Song};

use crate::lyrics::Words;

/// 100% 时一秒有多宽（逻辑像素）。
const SECOND: f32 = 110.0;
/// 左边琴键的宽度（逻辑像素）。
const KEYS: f32 = 56.0;
/// 正在响的位置在卷帘的几分之几处：左边看得到刚弹过的，右边留给要来的。
const HEAD: f32 = 0.25;
/// 至少显示四个八度，只有几个音的曲子也不会变成几条粗杠。
const MIN_KEYS: u8 = 48;

pub const ZOOM: std::ops::RangeInclusive<f32> = 0.2..=8.0;

pub const BACK: [f32; 3] = [0.094, 0.102, 0.110];
const BLACK_ROW: [f32; 3] = [0.071, 0.075, 0.082];
const OCTAVE: [f32; 3] = [0.20, 0.215, 0.235];
const WHITE_KEY: [f32; 3] = [0.85, 0.86, 0.875];
const BLACK_KEY: [f32; 3] = [0.10, 0.105, 0.115];
const KEY_LINE: [f32; 3] = [0.55, 0.565, 0.585];
const LINE: [f32; 3] = [0.95, 0.96, 0.98];

/// 每个通道一种颜色，相邻通道差别要大。
const COLORS: [[f32; 3]; 16] = [
    [0.31, 0.63, 1.00],
    [1.00, 0.62, 0.26],
    [0.36, 0.82, 0.48],
    [0.95, 0.42, 0.55],
    [0.70, 0.53, 1.00],
    [0.96, 0.83, 0.32],
    [0.25, 0.80, 0.82],
    [0.95, 0.52, 0.88],
    [0.62, 0.80, 0.28],
    [0.50, 0.53, 0.57],
    [1.00, 0.47, 0.36],
    [0.45, 0.72, 0.95],
    [0.85, 0.70, 0.52],
    [0.40, 0.90, 0.72],
    [0.60, 0.62, 1.00],
    [0.88, 0.60, 0.72],
];

/// 通用 MIDI 规定的一百二十八种乐器。
const INSTRUMENTS: [Key; 128] = [
    key!("大钢琴"),
    key!("亮音钢琴"),
    key!("电子大钢琴"),
    key!("酒吧钢琴"),
    key!("电钢琴 1"),
    key!("电钢琴 2"),
    key!("羽管键琴"),
    key!("击弦古钢琴"),
    key!("钢片琴"),
    key!("钟琴"),
    key!("八音盒"),
    key!("颤音琴"),
    key!("马林巴"),
    key!("木琴"),
    key!("管钟"),
    key!("扬琴"),
    key!("拉杆风琴"),
    key!("打击风琴"),
    key!("摇滚风琴"),
    key!("管风琴"),
    key!("簧风琴"),
    key!("手风琴"),
    key!("口琴"),
    key!("探戈手风琴"),
    key!("尼龙弦吉他"),
    key!("钢弦吉他"),
    key!("爵士电吉他"),
    key!("清音电吉他"),
    key!("闷音电吉他"),
    key!("过载吉他"),
    key!("失真吉他"),
    key!("吉他泛音"),
    key!("原声贝斯"),
    key!("指弹电贝斯"),
    key!("拨片电贝斯"),
    key!("无品贝斯"),
    key!("击弦贝斯 1"),
    key!("击弦贝斯 2"),
    key!("合成贝斯 1"),
    key!("合成贝斯 2"),
    key!("小提琴"),
    key!("中提琴"),
    key!("大提琴"),
    key!("低音提琴"),
    key!("弦乐震音"),
    key!("弦乐拨奏"),
    key!("竖琴"),
    key!("定音鼓"),
    key!("弦乐合奏 1"),
    key!("弦乐合奏 2"),
    key!("合成弦乐 1"),
    key!("合成弦乐 2"),
    key!("人声“啊”"),
    key!("人声“嘟”"),
    key!("合成人声"),
    key!("乐队齐奏"),
    key!("小号"),
    key!("长号"),
    key!("大号"),
    key!("弱音小号"),
    key!("圆号"),
    key!("铜管组"),
    key!("合成铜管 1"),
    key!("合成铜管 2"),
    key!("高音萨克斯"),
    key!("中音萨克斯"),
    key!("次中音萨克斯"),
    key!("上低音萨克斯"),
    key!("双簧管"),
    key!("英国管"),
    key!("大管"),
    key!("单簧管"),
    key!("短笛"),
    key!("长笛"),
    key!("竖笛"),
    key!("排箫"),
    key!("吹瓶"),
    key!("尺八"),
    key!("口哨"),
    key!("陶笛"),
    key!("方波主音"),
    key!("锯齿波主音"),
    key!("汽笛主音"),
    key!("吹管主音"),
    key!("电吉他主音"),
    key!("人声主音"),
    key!("五度主音"),
    key!("贝斯加主音"),
    key!("新世纪铺底"),
    key!("温暖铺底"),
    key!("复音铺底"),
    key!("合唱铺底"),
    key!("弓弦铺底"),
    key!("金属铺底"),
    key!("光环铺底"),
    key!("扫频铺底"),
    key!("雨滴"),
    key!("电影声轨"),
    key!("水晶"),
    key!("大气"),
    key!("明亮"),
    key!("精灵"),
    key!("回声"),
    key!("科幻"),
    key!("西塔琴"),
    key!("班卓琴"),
    key!("三味线"),
    key!("日本筝"),
    key!("卡林巴"),
    key!("风笛"),
    key!("民间提琴"),
    key!("唢呐"),
    key!("碎铃"),
    key!("阿哥哥铃"),
    key!("钢鼓"),
    key!("木鱼"),
    key!("太鼓"),
    key!("旋律筒鼓"),
    key!("合成鼓"),
    key!("反镲"),
    key!("吉他换把声"),
    key!("呼吸声"),
    key!("海浪"),
    key!("鸟鸣"),
    key!("电话铃"),
    key!("直升机"),
    key!("掌声"),
    key!("枪声"),
];

/// 一个方块：左上右下（物理像素）、颜色和不透明度、圆角半径。
pub type Quad = [f32; 9];

fn quad(r: [f32; 4], c: [f32; 3], a: f32, radius: f32) -> Quad {
    [r[0], r[1], r[2], r[3], c[0], c[1], c[2], a, radius]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Note {
    /// 微秒。
    start: u64,
    end: u64,
    key: u8,
    channel: u8,
}

/// 一个声部：一个通道上的音。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Voice {
    pub channel: u8,
    /// 用什么乐器。
    pub name: &'static str,
    pub notes: usize,
    pub color: [u8; 3],
}

/// 一首曲子的音符，按开始时间排好。
pub struct Roll {
    notes: Vec<Note>,
    pub voices: Vec<Voice>,
    /// 到这个音为止，最晚结束在什么时候；用来跳过已经过去的。
    reach: Vec<u64>,
    low: u8,
    high: u8,
    /// 哪些通道是鼓（一位一个）。鼓的“音高”其实是不同的鼓，不点亮琴键。
    drums: u16,
}

/// 画多大、放大多少。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// 物理像素。
    pub w: f32,
    pub h: f32,
    /// 一个逻辑像素有几个物理像素。
    pub unit: f32,
    pub zoom: f32,
}

impl Look {
    /// 一秒有多少物理像素。
    fn second(&self) -> f32 {
        SECOND * self.unit * self.zoom
    }

    fn keys(&self) -> f32 {
        (KEYS * self.unit).round()
    }

    fn head(&self) -> f32 {
        (self.keys() + (self.w - self.keys()) * HEAD).round()
    }

    /// 拖动 `dx` 个逻辑像素相当于多少秒。
    pub fn seconds(&self, dx: f32) -> f64 {
        f64::from(dx * self.unit / self.second())
    }
}

fn is_black(key: u8) -> bool {
    matches!(key % 12, 1 | 3 | 6 | 8 | 10)
}

impl Roll {
    /// 音符，和存在曲子里的歌词；不是 MIDI、或者一个音都没有时给 `None`。
    pub fn read(file: &[u8]) -> Option<(Roll, Option<Words>)> {
        if !smf::is_midi(file) {
            return None;
        }
        let song = smf::parse(file).ok()?;
        Some((Roll::new(&song)?, Words::sung(&song.lyrics)))
    }

    fn new(song: &Song) -> Option<Roll> {
        let mut notes: Vec<Note> = Vec::with_capacity(song.notes);
        // 每个通道每个键按下还没松开的音；同一个键重复按下时，先按的先松开。
        let mut held: Vec<VecDeque<usize>> = vec![VecDeque::new(); 16 * 128];
        // 每个通道此刻的乐器、弹第一个音时的乐器、有多少音。
        let (mut program, mut first, mut count) = ([0u8; 16], [None; 16], [0usize; 16]);
        let slot = |channel: u8, key: u8| usize::from(channel & 15) * 128 + usize::from(key & 127);
        for e in &song.events {
            match e.kind {
                Kind::Program(p) => program[usize::from(e.channel & 15)] = p & 127,
                Kind::NoteOn { key, .. } => {
                    let c = usize::from(e.channel & 15);
                    first[c].get_or_insert(program[c]);
                    count[c] += 1;
                    held[slot(e.channel, key)].push_back(notes.len());
                    notes.push(Note {
                        start: e.us,
                        end: u64::MAX,
                        key: key & 127,
                        channel: e.channel & 15,
                    });
                }
                Kind::NoteOff { key } => {
                    if let Some(i) = held[slot(e.channel, key)].pop_front() {
                        notes[i].end = e.us;
                    }
                }
                // 全部停声、全部松开。
                Kind::Control { cc: 120 | 123, .. } => {
                    let from = slot(e.channel, 0);
                    for i in held[from..from + 128].iter_mut().flat_map(|q| q.drain(..)) {
                        notes[i].end = e.us;
                    }
                }
                _ => {}
            }
        }
        // 到最后也没松开的，响到曲终。
        for n in &mut notes {
            if n.end == u64::MAX {
                n.end = song.length_us.max(n.start);
            }
        }
        let mut far = 0;
        let reach = notes
            .iter()
            .map(|n| {
                far = far.max(n.end);
                far
            })
            .collect();
        let (low, high) = range(
            notes.iter().map(|n| n.key).min()?,
            notes.iter().map(|n| n.key).max()?,
        );
        let voices = (0..16u8)
            .filter_map(|channel| {
                let c = usize::from(channel);
                Some(Voice {
                    channel,
                    name: if song.drums >> channel & 1 == 1 {
                        t!("鼓")
                    } else {
                        INSTRUMENTS[usize::from(first[c]?)].text()
                    },
                    notes: count[c],
                    color: COLORS[c].map(|v| (v * 255.0) as u8),
                })
                .filter(|v| v.notes > 0)
            })
            .collect();
        Some(Roll {
            notes,
            voices,
            reach,
            low,
            high,
            drums: song.drums,
        })
    }

    #[cfg(feature = "script")]
    pub fn describe(&self) -> String {
        tf!(
            "{n} 个音 键 {low}–{high}",
            n = self.notes.len(),
            low = self.low,
            high = self.high
        )
    }

    /// 这个键那一行的上下边，对齐到整像素。
    fn row(&self, key: u8, h: f32) -> (f32, f32) {
        let k = h / f32::from(self.high - self.low + 1);
        let i = f32::from(self.high - key);
        ((i * k).round(), ((i + 1.0) * k).round())
    }

    /// 在 `left..right`（微秒）里露面的音。
    fn within(&self, left: u64, right: u64) -> impl Iterator<Item = &Note> {
        let from = self.reach.partition_point(|&e| e < left);
        let to = self.notes.partition_point(|n| n.start < right);
        self.notes[from.min(to)..to]
            .iter()
            .filter(move |n| n.end >= left)
    }

    /// 时间走到 `t` 秒时的画面，按先后顺序叠上去。`faded` 里的通道（一位一个）只留个影子。
    pub fn scene(&self, t: f64, look: Look, faded: u16, out: &mut Vec<Quad>) {
        out.clear();
        let (w, h, u) = (look.w, look.h, look.unit);
        let (keys, head, second) = (look.keys(), look.head(), look.second());
        let hair = u.round().max(1.0);

        for key in self.low..=self.high {
            let (y0, y1) = self.row(key, h);
            if is_black(key) {
                out.push(quad([keys, y0, w, y1], BLACK_ROW, 1.0, 0.0));
            }
            if key % 12 == 0 {
                out.push(quad([keys, y1 - hair, w, y1], OCTAVE, 1.0, 0.0));
            }
        }

        let us = |x: f32| ((t + f64::from((x - head) / second)) * 1e6).max(0.0) as u64;
        let now = (t * 1e6) as u64;
        let x_of = |at: u64| head + ((at as f64 / 1e6 - t) * f64::from(second)) as f32;
        let mut lit = [None; 128];
        for drums in [true, false] {
            for n in self.within(us(keys), us(w)) {
                if (self.drums >> n.channel & 1 == 1) != drums {
                    continue;
                }
                let (y0, y1) = self.row(n.key, h);
                let gap = if y1 - y0 >= 6.0 * u { hair } else { 0.0 };
                let x0 = x_of(n.start);
                // 右边留一条缝，连着弹的同一个音才分得开；再短的音也看得见。
                let x1 = (x_of(n.end) - hair).max(x0 + 3.0 * u);
                let mut c = COLORS[usize::from(n.channel)];
                let pale = faded >> n.channel & 1 == 1;
                let sounding = n.start <= now && now < n.end;
                if sounding && !pale {
                    if !drums {
                        lit[usize::from(n.key)] = Some(c);
                    }
                    c = c.map(|v| v + (1.0 - v) * 0.45);
                }
                let a = if n.end <= now { 0.38 } else { 1.0 };
                let a = if pale { a * 0.18 } else { a };
                let r = (3.0 * u).min((y1 - y0) / 2.0 - gap).min((x1 - x0) / 2.0);
                out.push(quad([x0, y0 + gap, x1, y1 - gap], c, a, r.max(0.0)));
            }
        }
        out.push(quad([head - hair, 0.0, head + hair, h], LINE, 0.75, 0.0));
        self.keyboard(h, keys, hair, &lit, out);
    }

    fn keyboard(
        &self,
        h: f32,
        w: f32,
        hair: f32,
        lit: &[Option<[f32; 3]>; 128],
        out: &mut Vec<Quad>,
    ) {
        out.push(quad([0.0, 0.0, w, h], WHITE_KEY, 1.0, 0.0));
        let middle = |k: u8| {
            let (a, b) = self.row(k, h);
            ((a + b) / 2.0).round()
        };
        for key in (self.low..=self.high).filter(|k| !is_black(*k)) {
            // 白键在黑键那一行里各占一半。
            let (mut y0, mut y1) = self.row(key, h);
            if key < self.high && is_black(key + 1) {
                y0 = middle(key + 1);
            }
            if key > self.low && is_black(key - 1) {
                y1 = middle(key - 1);
            }
            if let Some(c) = lit[usize::from(key)] {
                out.push(quad([0.0, y0, w, y1], c, 1.0, 0.0));
            }
            out.push(quad([0.0, y1 - hair, w, y1], KEY_LINE, 1.0, 0.0));
        }
        for key in (self.low..=self.high).filter(|k| is_black(*k)) {
            let (y0, y1) = self.row(key, h);
            let c = lit[usize::from(key)].unwrap_or(BLACK_KEY);
            out.push(quad([0.0, y0, (w * 0.6).round(), y1], c, 1.0, 0.0));
        }
        out.push(quad([w - hair, 0.0, w, h], BLACK_ROW, 1.0, 0.0));
    }

    /// 琴键上的音名（每个 C）和它的中线（逻辑像素）；挤不下时不标。
    pub fn names(&self, look: Look) -> Vec<(String, f32)> {
        let row = look.h / f32::from(self.high - self.low + 1);
        if row * 12.0 / 7.0 < 10.0 * look.unit {
            return Vec::new();
        }
        (self.low..=self.high)
            .filter(|k| k % 12 == 0)
            .map(|k| {
                let (y0, y1) = self.row(k, look.h);
                // 中央 C（60）是 C4。
                let name = format!("C{}", i16::from(k / 12) - 1);
                (name, (y0 + y1) / 2.0 / look.unit)
            })
            .collect()
    }
}

/// 显示哪些键：凑成整八度，并且不少于 [`MIN_KEYS`]。
fn range(min: u8, max: u8) -> (u8, u8) {
    let (mut low, mut high) = (min / 12 * 12, (max / 12 * 12 + 11).min(127));
    while high - low + 1 < MIN_KEYS {
        // 往离边远的一侧加，曲子大致留在中间。
        if min - low <= high - max && low >= 12 || high == 127 {
            low -= 12;
        } else {
            high = (high + 12).min(127);
        }
    }
    (low, high)
}

#[cfg(test)]
mod tests {
    use super::*;
    use specular_synth::smf::Event;

    const LOOK: Look = Look {
        w: 1056.0,
        h: 480.0,
        unit: 1.0,
        zoom: 1.0,
    };

    fn on(us: u64, channel: u8, key: u8) -> Event {
        Event {
            us,
            channel,
            kind: Kind::NoteOn { key, vel: 90 },
        }
    }

    fn off(us: u64, channel: u8, key: u8) -> Event {
        Event {
            us,
            channel,
            kind: Kind::NoteOff { key },
        }
    }

    const DRUMS: u8 = 9;

    fn roll(events: Vec<Event>) -> Roll {
        let length_us = events.last().map_or(0, |e| e.us);
        Roll::new(&Song {
            events,
            length_us,
            drums: 1 << DRUMS,
            ..Song::default()
        })
        .unwrap()
    }

    fn spans(r: &Roll) -> Vec<(u64, u64)> {
        r.notes.iter().map(|n| (n.start, n.end)).collect()
    }

    /// 颜色和不透明度都对得上的方块。
    fn boxes(r: &Roll, t: f64, color: [f32; 3], a: f32) -> Vec<Quad> {
        let mut v = Vec::new();
        r.scene(t, LOOK, 0, &mut v);
        v.retain(|q| q[4..8] == [color[0], color[1], color[2], a] && q[0] >= 0.0);
        v
    }

    #[test]
    fn pairs_presses_with_releases() {
        // 同一个键重叠着按两次，另一个通道的同一个键互不影响。
        let r = roll(vec![
            on(0, 0, 60),
            on(100, 0, 60),
            on(150, 1, 60),
            off(200, 0, 60),
            off(300, 0, 60),
            off(400, 1, 60),
        ]);
        assert_eq!(spans(&r), [(0, 200), (100, 300), (150, 400)]);
    }

    #[test]
    fn unreleased_notes_end_with_the_song_or_all_notes_off() {
        let r = roll(vec![
            on(0, 0, 60),
            on(0, 1, 64),
            Event {
                us: 500,
                channel: 0,
                kind: Kind::Control { cc: 123, value: 0 },
            },
            off(900, 5, 1),
        ]);
        assert_eq!(spans(&r), [(0, 500), (0, 900)]);
    }

    #[test]
    fn a_real_file_reads() {
        let f = smf::build("x", 0, &[(60, 0, 480), (64, 480, 480)]);
        let (r, words) = Roll::read(&f).unwrap();
        assert_eq!(words, None);
        assert_eq!(spans(&r), [(0, 500_000), (500_000, 1_000_000)]);
        assert!(Roll::read(b"not midi").is_none());
        // 只有名字、没有音符。
        assert!(Roll::read(&smf::build("x", 0, &[])).is_none());
    }

    #[test]
    fn key_range_is_whole_octaves() {
        assert_eq!(range(60, 60), (36, 83));
        assert_eq!(range(21, 108), (12, 119));
        assert_eq!(range(0, 5), (0, 47));
        assert_eq!(range(125, 127), (72, 127));
        assert_eq!(range(0, 127), (0, 127));
    }

    /// 每个音在自己开始的那一刻，左边正好碰到竖线。
    #[test]
    fn a_note_meets_the_line_when_it_starts() {
        let r = roll(vec![on(2_000_000, 0, 60), off(3_000_000, 0, 60)]);
        let head = LOOK.head();
        assert_eq!(head, 56.0 + 250.0);
        let blue = COLORS[0];
        let early = boxes(&r, 1.0, blue, 1.0);
        assert_eq!(early.len(), 1);
        assert!((early[0][0] - (head + SECOND)).abs() < 0.01);
        // 开始之后变亮，结束之后变暗。
        let bright = blue.map(|v| v + (1.0 - v) * 0.45);
        let now = boxes(&r, 2.0, bright, 1.0);
        assert!((now[0][0] - head).abs() < 0.01);
        assert!((now[0][2] - (head + SECOND - 1.0)).abs() < 0.01);
        assert_eq!(boxes(&r, 3.5, blue, 0.38).len(), 1);
    }

    #[test]
    fn long_notes_stay_visible_and_far_ones_are_skipped() {
        // 一个从头响到尾的长音，后面一千个短音。
        let mut ev = vec![on(0, 0, 40)];
        for i in 0..1000u64 {
            ev.push(on(i * 1_000_000, 1, 70));
            ev.push(off(i * 1_000_000 + 400_000, 1, 70));
        }
        ev.push(off(1_000_000_000, 0, 40));
        let r = roll(ev);
        let seen: Vec<_> = r.within(500_000_000, 509_000_000).collect();
        assert_eq!(seen.iter().filter(|n| n.key == 40).count(), 1);
        assert_eq!(seen.iter().filter(|n| n.key == 70).count(), 9);
    }

    #[test]
    fn only_real_notes_light_the_keyboard() {
        let whole = |r: &Roll, c: [f32; 3]| {
            let mut v = Vec::new();
            r.scene(0.5, LOOK, 0, &mut v);
            v.iter().any(|q| q[0] == 0.0 && q[4..7] == c)
        };
        let piano = roll(vec![on(0, 0, 60), off(1_000_000, 0, 60)]);
        assert!(whole(&piano, COLORS[0]));
        let drum = roll(vec![on(0, DRUMS, 60), off(1_000_000, DRUMS, 60)]);
        assert!(!whole(&drum, COLORS[usize::from(DRUMS)]));
    }

    #[test]
    fn names_the_cs() {
        let r = roll(vec![on(0, 0, 60), off(9, 0, 60)]);
        let n: Vec<_> = r.names(LOOK).into_iter().map(|n| n.0).collect();
        assert_eq!(n, ["C2", "C3", "C4", "C5"]);
        // 太矮时不标，免得叠在一起。
        assert!(r.names(Look { h: 200.0, ..LOOK }).is_empty());
    }
}
