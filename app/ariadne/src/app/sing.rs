//! 歌词：音乐页右边的一长列，MIDI 页底下的两排。排在哪、怎么动都在 `src/lyrics` 里，
//! 界面只管摆上画好的图，再在每一句上面放一个能点、能念的框。

use super::*;
use crate::P;
use crate::faces::Faces;
use crate::lyrics::motion;
use crate::lyrics::show::{Busy, SHORT, Show};
use crate::lyrics::voice::{Edge, Ink, Skin};

/// 字多大：音乐页的原文（跟着窗口放大缩小，再小也有这么大）、翻译是原文的几倍；
/// MIDI 页正唱的、下一句、翻译。
const SONG: f64 = 58.5;
const LEAST: f64 = 18.0;
const NOTE: f64 = 14.0 / 18.0;
const ROLL: f64 = 26.0;
const NEXT: f64 = 17.0;
/// 没唱到的有多淡。
const DIM: f32 = 0.42;
const DIM_NOTE: f32 = 0.55;
/// 音乐页上不在唱的句子缩小一点，再淡到三成，模糊的半径是字号的几倍。
const OTHER: f64 = 0.96;
const FAINT: f64 = 0.3;
const BLUR: f64 = 0.054;

/// 正显示着的歌词。
#[derive(Default)]
pub(super) struct Singing {
    show: Option<Show>,
    wake: Timer,
}

fn ink(c: slint::Color, dim: f32) -> Ink {
    let c = c.to_argb_f32();
    [c.red, c.green, c.blue, c.alpha * dim]
}

impl App {
    pub(super) fn add_lyrics(&mut self, file: &Path) {
        let Some(words) = Words::read(file) else {
            let sealed = lyrics::is_sealed(file);
            return self.toast(match sealed {
                true => t!("此歌词文件已加密，无法读取"),
                false => t!("无法读取此歌词文件"),
            });
        };
        if !words.timed && self.roll().is_some() {
            return self.toast(t!("此歌词文件没有时间信息，无法随 MIDI 乐曲显示"));
        }
        if let Some(s) = self.item.as_mut().and_then(|i| i.song.as_mut()) {
            s.words = Some(words);
        }
        self.show_lyrics();
        self.layout();
        self.show_transport(Instant::now());
        self.toast(t!("已载入歌词"));
    }

    /// 换了一首歌，或者换了歌词。
    pub(super) fn show_lyrics(&mut self) {
        let ui = self.ui();
        let words = self.song().and_then(|s| s.words.as_ref());
        ui.set_lyric_at(-1);
        ui.set_lyrics_timed(words.is_some_and(|w| w.timed));
        ui.set_lyric_picture(Image::default());
        let show = words.map(|w| {
            let all = || w.lines.iter().flat_map(|l| [l.text.as_str(), &l.more]);
            let long = self.playing.as_ref().and_then(Playing::duration);
            let long = long.unwrap_or_default().as_secs_f64();
            Show::new(w, Faces::of(all()), long, self.roll().is_some())
        });
        self.singing.show = show;
        self.place_lyrics();
        if self.singing.show.is_none() {
            ui.set_lyrics(ModelRc::default());
        }
        ui.window().request_redraw();
    }

    /// 字的样子照设置和深浅色来。
    fn skin(&self, ui: &AppWindow, pair: bool) -> Skin {
        let set = settings::now();
        let moves = !crate::calm::still();
        let scale = f64::from(set.lyric_scale());
        if pair {
            let size = ROLL * scale;
            let white = [1.0; 4];
            return Skin {
                size,
                weight: 600.0,
                sung: white,
                unsung: ink(slint::Color::from_rgb_u8(0xc4, 0xc9, 0xce), 1.0),
                other: NEXT / ROLL,
                faint: 1.0,
                blur: 0.0,
                edge: Some(Edge {
                    width: 6.0,
                    ink: [0.0, 0.0, 0.0, 0.69],
                    under: true,
                }),
                shadow: None,
                rise: size * motion::RISE,
                note: NEXT * scale,
                notes: [white; 2],
                more: set.lyric_more,
                sound: set.lyric_sound,
                worded: set.lyric_words,
                moves,
            };
        }
        let p = ui.global::<P>();
        let size = (SONG * f64::from(ui.get_song_fit())).max(LEAST) * scale;
        Skin {
            size,
            weight: 600.0,
            sung: ink(p.get_ink(), 1.0),
            unsung: ink(p.get_ink(), DIM),
            other: OTHER,
            faint: FAINT,
            blur: size * BLUR,
            edge: None,
            shadow: None,
            rise: size * motion::RISE,
            note: size * NOTE,
            notes: [ink(p.get_ink2(), 1.0), ink(p.get_ink2(), DIM_NOTE)],
            more: set.lyric_more,
            sound: set.lyric_sound,
            worded: set.lyric_words,
            moves,
        }
    }

    /// 大小、样子变了就重新排。
    fn place_lyrics(&mut self) {
        let ui = self.ui();
        let Some(pair) = self.singing.show.as_ref().map(Show::is_pair) else {
            return;
        };
        let skin = self.skin(&ui, pair);
        let unit = f64::from(ui.window().scale_factor()).max(0.1);
        let Some(show) = &mut self.singing.show else {
            return;
        };
        show.measure(&skin);
        let size = match pair {
            true => (f64::from(ui.get_page_w()) - 96.0, 0.0),
            false => (f64::from(ui.get_lyrics_w()), f64::from(ui.get_lyrics_h())),
        };
        if size.0 < 1.0 || !show.fit(unit, size) {
            return;
        }
        ui.set_lyric_high(show.pair_height() as f32);
        ui.set_lyrics(ModelRc::new(VecModel::from_iter(show.spots().map(|s| {
            let mut said = vec![s.line.text.as_str()];
            said.extend(
                [s.line.more.as_str()]
                    .into_iter()
                    .filter(|m| skin.more && !m.is_empty()),
            );
            Lyric {
                text: said.join("\n").trim().into(),
                top: s.top as f32,
                high: s.high as f32,
            }
        }))));
    }

    /// 把歌词画到此刻；没有东西在动就等到下一个词再画。
    pub(super) fn paint_lyrics(&mut self) {
        if self.singing.show.is_none() {
            return;
        }
        self.place_lyrics();
        let now = Instant::now();
        let time = match &self.playing {
            Some(p) => (
                p.time(now).as_secs_f64(),
                if p.is_playing() { self.speed } else { 0.0 },
            ),
            None => (0.0, 0.0),
        };
        let (Some(show), Some(gpu)) = (&mut self.singing.show, &mut self.gpu) else {
            return;
        };
        if show.is_idle(now, time.0) {
            return;
        }
        let ui = self.ui.unwrap();
        let (texture, busy) = show.frame(gpu.singer(), now, time, crate::calm::still());
        if !show.is_pair() {
            ui.set_lyric_shift(show.shift() as f32);
        }
        match texture.map(Image::try_from) {
            Some(Ok(i)) => ui.set_lyric_picture(i),
            Some(Err(e)) => eprintln!("无法渲染歌词：{e}"),
            None => {}
        }
        let next = show.next(time.0).filter(|_| time.1 > 0.0);
        let next = next.map(|t| Duration::from_secs_f64((t - time.0) / time.1));
        let back = show.back().map(|b| b.saturating_duration_since(now));
        let wait = match busy {
            Busy::Moves => return ui.window().request_redraw(),
            Busy::Sings => Some(SHORT),
            Busy::Still => next.into_iter().chain(back).min(),
        };
        if let Some(d) = wait {
            self.after(&self.singing.wake, d, |a| a.ui().window().request_redraw());
        }
    }

    /// `t` 秒时唱的是第几句，没有是 -1。
    pub(super) fn lyric_at(&self, t: f64) -> i32 {
        let show = self.singing.show.as_ref();
        show.and_then(|s| s.at(t)).map_or(-1, |i| i as i32)
    }

    /// 点了第 `row` 句：从那里唱。
    pub fn pick_lyric(&mut self, row: i32) {
        let Some(show) = &mut self.singing.show else {
            return;
        };
        let at = usize::try_from(row).ok().and_then(|i| show.start(i));
        if let (Some(t), Some(p)) = (at, &mut self.playing) {
            show.come_back();
            p.seek(Duration::from_secs_f64(t));
            self.tick();
            self.ui().window().request_redraw();
        }
    }

    /// 滚轮翻看歌词。
    pub fn roll_lyrics(&mut self, by: f32) {
        if let Some(show) = &mut self.singing.show {
            show.roll(Instant::now(), f64::from(by));
            self.ui().window().request_redraw();
        }
    }
}
