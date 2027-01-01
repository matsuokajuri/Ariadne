//! 音乐、视频、MIDI：播放、倍速、字幕、音轨、歌词、曲目。

use ariadne_read::ass::{self, Film};
use specular_core::{PixelLayout, YuvMatrix};
use specular_video::sound_view::DRM;

use std::sync::atomic::{AtomicI64, Ordering};

use super::*;
use crate::Picture;
use crate::faces::Faces;
use crate::text::Tongue;

/// 加密的声音，编码的位置上写着这个。
const ENCRYPTED: &str = "encrypted";

/// 放完一首以后（记在 `Memory` 里的数）：1 整张循环，2 单曲循环，3 随机。
const LOOP: u8 = 1;
const ONE: u8 = 2;
const SHUFFLE: u8 = 3;

/// 0 到 `n - 1` 里随便一个，挑歌用。
pub(super) fn dice(n: u64) -> u64 {
    use std::hash::{BuildHasher, RandomState};
    RandomState::new().hash_one(Instant::now()) % n.max(1)
}

impl App {
    /// 点了曲目列表的第 `row` 行。
    pub fn play_track(&mut self, row: i32) {
        let at = usize::try_from(row)
            .ok()
            .and_then(|r| self.tracks.get(r).copied());
        if let Some(at) = at.filter(|&at| at != self.at) {
            self.at = at;
            self.load(false);
        }
    }

    /// 按放完以后的规矩换到下一首；没有下一首就停在这里。`auto` 是自己放完的，不是用户按的。
    pub(super) fn next_track(&mut self, auto: bool) -> bool {
        let next = self.following(auto);
        if let Some(at) = next {
            self.at = at;
            self.load(auto);
        }
        next.is_some()
    }

    /// 照放完以后的规矩，接下来是 `files` 里的第几个。
    pub(super) fn following(&self, auto: bool) -> Option<usize> {
        let list: Vec<usize> = if self.queue {
            (0..self.files.len()).collect()
        } else {
            self.tracks.clone()
        };
        // 循环和随机是音乐页上选的，几集视频一集接一集放。
        let order = if list.contains(&self.at) && self.sings() {
            self.memory.order()
        } else {
            0
        };
        // 不挑刚放完的这一首；自己接着放时，刚才没放成的也不挑。
        let bad = |i: usize| auto && self.missed.contains(&self.files[i]);
        let others: Vec<usize> = list
            .into_iter()
            .filter(|&i| i != self.at && !bad(i))
            .collect();
        // 随机挑的，备好了就是它。
        let picked = || others.iter().find(|&&i| self.lined_up(&self.files[i]));
        let next = match order {
            SHUFFLE => picked().or_else(|| others.get(dice(others.len() as u64) as usize)),
            _ => others.iter().find(|&&i| i > self.at),
        };
        next.or_else(|| others.first().filter(|_| order == LOOP))
            .copied()
    }

    /// 自己放完以后接哪一首：单曲循环，或者整张里能放的只有这一首，就还是它。
    pub(super) fn after_this(&self) -> Option<usize> {
        let order = self.memory.order();
        let own = Some(self.at);
        if order == ONE {
            return own;
        }
        self.following(true).or(own.filter(|_| order == LOOP))
    }

    /// 自己接着放的这一个没放成：记下来，去放下一个。都没放成就是 `false`。
    pub(super) fn skip_missed(&mut self) -> bool {
        let Some(own) = self.path().cloned() else {
            return false;
        };
        let film = !self.queue && files::is_video(&own);
        self.missed.insert(own);
        if film {
            self.next_film()
        } else {
            self.next_track(true)
        }
    }

    /// 音乐页上的上一首、下一首：只在曲目里走；整轨唱片先在它里面走。
    pub(super) fn step_track(&mut self, forward: bool) {
        if self.step_piece(forward) {
            return;
        }
        if forward {
            if !self.next_track(false) {
                self.toast(t!("已经是最后一首"));
            }
            return;
        }
        // 放了一会儿的，先回到开头；再按一次才是上一首。
        if let Some(p) = &mut self.playing
            && p.time(Instant::now()) > Duration::from_secs(3)
        {
            p.seek(Duration::ZERO);
            return self.tick();
        }
        let before = self.tracks.iter().rev().find(|&&i| i < self.at);
        match before.copied() {
            Some(at) => {
                self.at = at;
                self.load(false);
            }
            None => self.toast(t!("已经是第一首")),
        }
    }

    pub(super) fn step_order(&mut self) {
        let next = (self.memory.order() + 1) % 4;
        self.set_order(next);
        self.toast(
            [
                t!("顺序播放"),
                t!("列表循环"),
                t!("单曲循环"),
                t!("随机播放"),
            ][usize::from(next)],
        );
        self.save_later();
    }

    pub(super) fn set_order(&mut self, o: u8) {
        self.memory.set_order(o);
        self.ui().set_order(o.into());
        self.go_round_piece();
    }

    // --- 整轨唱片 ---

    /// 正放着整轨唱片里的哪一首。
    pub(super) fn piece(&self) -> Option<&Named> {
        Some(&self.album.as_ref()?.0.get(self.piece?)?.1)
    }

    /// 知道了每一首从哪里开始：列在左边，歌名跟着放到的地方换。
    pub(super) fn show_album(&mut self, mut a: cue::Album) {
        let total = self.playing.as_ref().and_then(Playing::duration);
        let total = total.unwrap_or_default();
        // 单子和文件对不上的，后面几首不在里面。
        a.0.retain(|s| s.0 < total.as_secs_f64());
        let ui = self.ui();
        if a.0.len() < 2 {
            // 一首一个文件的：标签里没有名字才用单子上的。
            let bare = self.song().zip(self.path());
            let bare = bare.is_some_and(|(s, p)| s.named == Named::of_file(p));
            if bare && let Some((_, n)) = a.0.pop() {
                if let Some(s) = self.item.as_mut().and_then(|i| i.song.as_mut()) {
                    s.named = n;
                }
                self.name_song();
            }
            return;
        }
        self.marks = a.0.iter().map(|s| s.0).collect();
        // 每一首的歌手都一样，就不用一首一首地写。
        let alike = a.0.windows(2).all(|w| w[0].1.artist == w[1].1.artist);
        ui.set_chapters(choices(a.0.iter().map(|(t, n)| Choice {
            text: match alike || n.artist.is_empty() {
                true => n.title.as_str().into(),
                false => ariadne_lang::row(&[&n.title, &n.artist], " · ").into(),
            },
            note: clock(Duration::from_secs_f64(*t), total).into(),
            ..Choice::default()
        })));
        self.album = Some(a);
        self.piece = None;
        ui.set_pieces(true);
        self.show_rail(false);
        self.follow_album(Instant::now());
    }

    fn name_song(&mut self) {
        let Some(s) = self.song() else { return };
        let n = self.piece().unwrap_or(&s.named);
        let ui = self.ui();
        ui.set_song_title(n.title.as_str().into());
        ui.set_song_artist(either(&n.artist, &s.named.artist).into());
        ui.set_song_album(either(&n.album, &s.named.album).into());
        // 系统的媒体控件上也换。
        self.recount_controls();
    }

    /// 放到了另一首。
    fn follow_album(&mut self, now: Instant) {
        let (Some(a), Some(p)) = (&self.album, &self.playing) else {
            return;
        };
        let at = a.at(p.time(now).as_secs_f64());
        if at != self.piece {
            self.piece = at;
            self.name_song();
            self.go_round_piece();
        }
    }

    /// 单曲循环时反复放的是这一首，不是整张。
    fn go_round_piece(&mut self) {
        let one = self.memory.order() == ONE;
        let Some(p) = &mut self.playing else { return };
        let end = p.duration().unwrap_or_default().as_secs_f64();
        let span = self.album.as_ref().zip(self.piece.filter(|_| one));
        let span = span.and_then(|(a, i)| a.span(i, end));
        let time = Duration::from_secs_f64;
        p.set_piece(span.map(|(a, b)| (time(a), time(b))));
    }

    /// 在整轨唱片里往前、往后一首；没有就是 `false`。
    fn step_piece(&mut self, forward: bool) -> bool {
        let (Some(a), Some(p)) = (&self.album, &mut self.playing) else {
            return false;
        };
        let t = p.time(Instant::now()).as_secs_f64();
        let i = a.at(t).unwrap_or(0);
        let to = match forward {
            true => i + 1,
            // 放了一会儿的，先回到这一首的开头。
            false if t - a.0[i].0 > 3.0 => i,
            false => match i.checked_sub(1) {
                Some(i) => i,
                None => return false,
            },
        };
        let Some(s) = a.0.get(to) else { return false };
        p.seek(Duration::from_secs_f64(s.0));
        self.tick();
        true
    }

    /// 正看着的照片带着短片的，放那段短片；放完、按 Esc 回到照片。
    pub(super) fn play_clip(&mut self) -> bool {
        let clip = self.item.as_ref().and_then(|i| i.clip.clone());
        let (Some(clip), Some(path)) = (clip, self.path().cloned()) else {
            return false;
        };
        if !self.loading {
            self.depart();
            self.start(Job::Clip(path, clip));
        }
        true
    }

    /// 放完了。
    pub(super) fn ended(&mut self) {
        if self.item.as_ref().is_some_and(|i| i.of_photo) {
            return self.load(false);
        }
        match self.after_this() {
            Some(at) if at == self.at => {
                if let Some(p) = &mut self.playing {
                    p.seek(Duration::ZERO);
                    if !p.is_playing() {
                        p.toggle(Instant::now());
                    }
                }
                self.tick();
            }
            Some(at) => {
                self.at = at;
                self.load(true);
            }
            None => {}
        }
    }

    pub(super) fn stop_playing(&mut self) {
        self.remember();
        self.save_later();
        self.mark = None;
        self.marks.clear();
        self.lead = 0;
        self.album = None;
        self.piece = None;
        self.ui().set_pieces(false);
        self.subs = None;
        self.voices = Voices::default();
        self.searching = false;
        self.voice_late = 0;
        self.show_voices();
        self.show_cues(Screen::default());
        self.tick_timer.stop();
        self.grab = None;
        self.watched = None;
        let old = self.playing.take();
        self.show_span();
        if let Some(p) = old {
            p.set_volume(0.0, true);
            // 关声音设备要等一下，别让界面等。
            specular_thread::spawn("ariadne-drop", move || drop(p));
        }
    }

    /// 刚打开的音视频：换上歌名、封面、歌词，接着上次的地方放。
    /// `stay`：同一个文件改过以后重新读的。
    pub(super) fn open_player(&mut self, stay: Option<&edit::Stay>) {
        self.coming = None;
        let sound = self.take_carried();
        let written = self.path().and_then(|p| Some((p, self.titles.get(p)?)));
        let written = written.map(|(p, n)| (Named::of_file(p), n.clone()));
        let song = self.item.as_mut().and_then(|i| i.song.as_mut());
        if let Some((s, (bare, n))) = song.zip(written)
            && s.named == bare
        {
            s.named = n;
        }
        let Some(item) = &self.item else { return };
        let ui = self.ui();
        let session = Arc::clone(&item.session);
        let video = item.desk == Desk::Video;
        self.faded = 0;
        if let Some(s) = &item.song {
            ui.set_song_title(s.named.title.as_str().into());
            ui.set_song_artist(s.named.artist.as_str().into());
            ui.set_song_album(s.named.album.as_str().into());
            ui.set_cover_aspect(item.size.0 / item.size.1);
            ui.set_cover(Image::default());
            ui.set_haze(s.haze.clone().map(Image::from_rgba8).unwrap_or_default());
        }
        self.show_lyrics();
        self.show_ways();
        if session.animation().is_none() {
            self.toast(t!("不支持此文件的音频"));
            if self.auto {
                self.next_track(true);
            }
            return;
        }
        let mut left = self.recall();
        if stay.is_some() {
            left.position = None;
        }
        let reel = self.item.as_mut().and_then(|i| i.reel.take());
        // 短片是用户要放才打开的。
        let asked = self.item.as_ref().is_some_and(|i| i.of_photo);
        match Playing::new(
            &session,
            true,
            self.auto || asked,
            reel,
            left.voice,
            sound,
            self.waker(),
        ) {
            Ok(p) => self.playing = p,
            Err(e) => self.toast(&ariadne_read::reason(&e.to_string())),
        }
        ui.set_can_play(self.playing.is_some());
        self.show_peek(None);
        self.resume(video, left);
        if let Some(s) = stay {
            self.settle_time(s);
        }
    }

    /// 音乐页的封面、卷帘的音名。
    pub(super) fn lay_song(&mut self, ui: &AppWindow) {
        let Some(item) = &self.item else { return };
        if let Some(roll) = item.song.as_ref().and_then(|s| s.roll.as_ref()) {
            let names = roll.names(look(ui, self.roll_zoom));
            ui.set_key_names(ModelRc::new(VecModel::from_iter(names.into_iter().map(
                |(name, y)| KeyName {
                    name: name.into(),
                    y,
                },
            ))));
            ui.set_zoom(format!("{:.0}%", self.roll_zoom * 100.0).into());
            ui.window().request_redraw();
        }
        let need = ui.get_cover_side() * ui.window().scale_factor();
        let level = item
            .levels
            .iter()
            .rposition(|l| l.width().max(l.height()) as f32 >= need * 0.999)
            .unwrap_or(0);
        if self.level != Some(level)
            && let Some(l) = item.levels.get(level)
        {
            self.level = Some(level);
            ui.set_cover(loader::image(l.clone()));
        }
    }

    /// 把卷帘画到此刻；在放的时候接着要下一次刷新。
    pub(super) fn paint_roll(&mut self) {
        let Some(roll) = self
            .item
            .as_ref()
            .and_then(|i| i.song.as_ref()?.roll.as_ref())
        else {
            return;
        };
        let Some(gpu) = &mut self.gpu else { return };
        let ui = self.ui.unwrap();
        let look = look(&ui, self.roll_zoom);
        let now = Instant::now();
        let t = match (&self.grab, &self.playing) {
            (Some(g), Some(p)) if g.moved => g.time(look, p),
            (_, Some(p)) => p.time(now).as_secs_f64(),
            _ => 0.0,
        };
        let what = Some((t, look, self.seq, self.faded));
        if self.painted != what {
            self.painted = what;
            roll.scene(t, look, self.faded, &mut self.quads);
            let texture = gpu.draw(&self.quads, (look.w as u32, look.h as u32), roll::BACK);
            match Image::try_from(texture) {
                Ok(i) => ui.set_roll(i),
                Err(e) => eprintln!("无法渲染钢琴卷帘：{e}"),
            }
            #[cfg(feature = "script")]
            self.smooth.get_mut().paint(now, t);
        }
        if self.playing.as_ref().is_some_and(Playing::is_playing) {
            ui.window().request_redraw();
        }
    }

    /// 正要放的文件上次的情况。
    pub(super) fn recall(&mut self) -> Left {
        let remember = settings::now().remember;
        let path = self.files.get(self.at).filter(|_| remember);
        self.mark = path.and_then(|p| memory::key(p));
        let titles = self.item.as_ref().and_then(|i| i.titles.as_ref());
        if let (Some(k), Some(t)) = (&mut self.mark, titles) {
            let own = Left {
                title: Some(t.at),
                ..Left::default()
            };
            self.memory.put(k, own);
            k.push_str(&format!("-{}", t.at));
        }
        self.mark
            .as_deref()
            .map(|k| self.memory.get(k))
            .unwrap_or_default()
    }

    /// 刚打开的音视频：接着上次的地方放，找它的字幕和音轨。
    pub(super) fn resume(&mut self, video: bool, left: Left) {
        let Some(path) = self.files.get(self.at).cloned() else {
            return;
        };
        let now = Instant::now();
        if let Some(p) = &mut self.playing {
            p.set_speed(self.speed, now);
            // 自动接着放下一首时从头开始。
            let go_on = !self.auto && settings::now().resume == 0;
            if let Some(at) = left.position.filter(|_| go_on) {
                let (at, d) = (
                    Duration::from_secs_f64(at),
                    p.duration().unwrap_or_default(),
                );
                p.start_from(at);
                self.toast(&tf!("从 {time} 继续播放", time = clock(at, d)));
                self.ui().set_toast_button(t!("从头播放").into());
                self.hide_toast(Duration::from_secs(5));
            }
        }
        // 曲谱里没有这些。
        if !video && (self.song().is_none() || self.roll().is_some()) {
            return self.add_brought();
        }
        self.voices = Voices::new(left.voice);
        self.voice_late = left.voice_late;
        if let Some(p) = self.playing.as_mut().filter(|_| left.voice_late != 0) {
            p.set_late(left.voice_late);
        }
        let search = video.then(|| {
            let size = self.memory.subtitle_size();
            let subs = Subs::new(&path, left.subtitle, left.subtitle_late, size);
            let search = subs.search();
            self.subs = Some(subs);
            search
        });
        self.add_brought();
        self.read_sub();
        if self.films_on_disc().is_some() {
            self.show_marks(&Extras::default());
        }
        self.searching = true;
        let source = self.item.as_ref().map(|i| Arc::clone(i.session.source()));
        if let Some(source) = source {
            let (tx, seq, wake) = (self.tx.clone(), self.seq, self.waker());
            let own = self.cue.clone();
            let watched = Arc::new(AtomicI64::new(
                left.position.map_or(0, |s| (s * 1e6) as i64),
            ));
            let at = Arc::downgrade(&watched);
            self.watched = Some(watched);
            specular_thread::spawn("ariadne-extras", move || {
                // 旁边的字幕文件很快就能找到，先说。
                if let Some(search) = search {
                    let (near, chosen) = search();
                    let _ = tx.send(Reply::Near(seq, near, chosen));
                    wake();
                }
                // 很长的录像边放边找字幕，先找正看着的地方；关掉就不找了。
                let watched = || Some(at.upgrade()?.load(Ordering::Relaxed));
                specular_video::extras::read_along(&source, watched, |x| {
                    let _ = tx.send(Reply::Extras(seq, Box::new(x)));
                    wake();
                });
                // 旁边的 .cue 比标签里的先算。
                if !video && let Some(a) = cue::beside(&path, own.as_deref()) {
                    let _ = tx.send(Reply::Album(seq, a));
                    wake();
                }
            });
        }
    }

    /// 记下这个文件此刻的情况（先记在内存里）。
    pub(super) fn remember(&mut self) {
        let Some(key) = &self.mark else { return };
        let left = if let Some(r) = &self.reader {
            Left {
                // 在开头或者已经看完，就不用记。
                place: (!r.strip.at_end() && r.page() > 0).then(|| r.strip.place()),
                coding: self.coding.clone(),
                ..Left::default()
            }
        } else if let Some(p) = &self.playing {
            let d = p.duration().unwrap_or_default();
            Left {
                position: (!p.finished())
                    .then(|| memory::worth(p.time(Instant::now()), d, self.song().is_some()))
                    .flatten(),
                subtitle: self.subs.as_ref().and_then(Subs::remembered),
                subtitle_late: self.subs.as_ref().map_or(0, Subs::late),
                voice_late: self.voice_late,
                voice: self.voices.remembered(),
                ..Left::default()
            }
        } else {
            return;
        };
        self.memory.put(key, left);
    }

    /// 在后台写到磁盘，不耽误画面。
    pub(super) fn save_later(&mut self) {
        self.saved_at = Instant::now();
        let book = self.memory.book();
        specular_thread::spawn("ariadne-save", move || book.save());
    }

    /// 窗口关了：记住放到哪儿再退出。
    pub fn quit(&mut self) {
        self.remember();
        if let Some(w) = self.sized {
            self.memory.set_window(w);
        }
        if let Some(s) = self.spot {
            self.memory.set_spot(s);
        }
        self.memory.save();
        self.settle_options();
        self.hush_controls();
        // 接下来可能还要等一会儿临时文件，窗口都关了，声音不能还响着。
        if let Some(p) = &self.playing {
            p.set_volume(0.0, true);
        }
        self.drop_flash();
    }

    /// 列出同一文件夹里的曲目，并标出正在放的这一首。
    pub(super) fn show_list(&mut self, on: bool) {
        self.ui().set_song_list(on);
        if !on {
            return;
        }
        self.tracks = (0..self.files.len())
            .filter(|&i| self.queue || i == self.at || files::is_sound(&self.files[i]))
            .collect();
        let at = self.tracks.iter().position(|&i| i == self.at).unwrap_or(0);
        let listed: Vec<_> = self.tracks.iter().map(|&i| self.files[i].clone()).collect();
        if listed != self.listed {
            // 先用文件名顶着，读到歌名再换。
            self.rows.set_vec(
                listed
                    .iter()
                    .map(|p| {
                        row(&self
                            .titles
                            .get(p)
                            .cloned()
                            .unwrap_or_else(|| Named::of_file(p)))
                    })
                    .collect::<Vec<_>>(),
            );
            self.listed = listed;
            self.list_seq += 1;
            self.list_cancel.cancel();
            self.list_cancel = CancelToken::new();
            let (tx, seq, wake) = (self.tx.clone(), self.list_seq, self.waker());
            tracks::read(
                self.listed.clone(),
                at,
                self.cue.clone(),
                Arc::clone(&self.titles),
                self.list_cancel.clone(),
                move |names| {
                    let _ = tx.send(Reply::Names(seq, names));
                    wake();
                },
            );
        }
        let ui = self.ui();
        ui.set_track_at(at as i32);
        ui.invoke_reveal_track();
    }

    pub(super) fn song(&self) -> Option<&Song> {
        self.item.as_ref()?.song.as_ref()
    }

    pub(super) fn roll(&self) -> Option<&Roll> {
        self.song()?.roll.as_ref()
    }

    pub(super) fn show_frame(&mut self, f: &FrameRef) {
        let Some(item) = &self.item else { return };
        if item.song.is_some() {
            return;
        }
        let o: Orientation = item.session.info().orientation;
        // 带色彩配置的动图，显卡那条路不会算。
        let plain = pixels::plain(&*item.session);
        let lit = shine::video(&f.raster, &mut self.most);
        let gpu = self.gpu.as_mut().filter(|_| plain);
        let film = item.desk == Desk::Video;
        // 会动的图不是片子，颜色不调。
        let grade = if film {
            settings::now().grade()
        } else {
            gpu::SAME
        };
        let texture = gpu.and_then(|g| g.convert(&f.raster, o, lit.map(|l| l.0), grade));
        shine::look(lit.filter(|_| texture.is_some()).map(|l| l.1));
        self.frame = Some(f.clone());
        let session = Arc::clone(&item.session);
        let texture = match texture {
            Some(t) if film => Some(self.upscaled(t, lit.is_some())),
            t => t,
        };
        let image = match texture.map(Image::try_from) {
            Some(Ok(i)) => i,
            _ => match pixels::shown(&*session, f.raster.clone()) {
                Ok(r) => {
                    let mut r = pixels::within_limit(r);
                    gpu::regrade(&mut r.data, grade);
                    Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(
                        &r.data, r.w, r.h,
                    ))
                }
                Err(e) => return self.toast(&e),
            },
        };
        let ui = self.ui();
        ui.set_picture(image);
        ui.set_has_picture(true);
    }

    // --- 播放 ---

    /// 到了该换一帧的时候。
    pub(super) fn tick_playing(&mut self) {
        let now = Instant::now();
        let Some(p) = &mut self.playing else { return };
        let r = p.tick(now, self.volume, self.muted || self.silent);
        if p.passed() {
            return self.go_along();
        }
        let silence = p.take_silence();
        let error = p.take_error();
        if let Some(w) = &self.watched {
            w.store(p.time(now).as_micros() as i64, Ordering::Relaxed);
        }
        // 放完了只管一次：停在末尾的时候改了顺序、换了设置，不再自己放起来。
        let ended = p.ended();
        let ended = ended && !std::mem::replace(&mut self.done, ended);
        self.done &= p.ended();
        let song = self.song().is_some();
        if let Some(f) = r.show {
            self.show_frame(&f);
        }
        self.follow_subs(now, r.next_deadline);
        self.follow_device(now);
        self.line_up(now);
        if self.saved_at.elapsed() > SAVE_EVERY
            && self.playing.as_ref().is_some_and(Playing::is_playing)
        {
            self.remember();
            self.save_later();
        }
        if let Some(why) = silence {
            use specular_video::audio::Silence as S;
            match why {
                S::NoTrack => {}
                S::Unsupported(c) if song => {
                    self.toast(&match c.as_str() {
                        ENCRYPTED | DRM => t!("文件受版权保护，无法播放").to_owned(),
                        _ => tf!("无法播放：不支持 {codec} 音频", codec = c),
                    });
                    if self.auto && self.skip_missed() {
                        return;
                    }
                    // 没有声音，进度条就别往前走了。
                    if let Some(p) = self.playing.as_mut().filter(|p| p.is_playing()) {
                        p.toggle(now);
                    }
                }
                S::Unsupported(c) => self.voice_failed(&c),
                S::NoDevice(_) => self.no_device(),
                S::Failed(_) => self.toast(t!("音频解码中断")),
            }
        }
        if let Some(e) = error {
            self.toast(&broken(&e));
        }
        self.show_transport(now);
        self.follow_album(now);
        self.tell_controls();
        if let Some(at) = r.next_deadline {
            self.after(
                &self.tick_timer,
                at.saturating_duration_since(now),
                App::tick,
            );
        }
        if self.roll().is_some() {
            self.ui().window().request_redraw();
        }
        if ended {
            if song {
                self.ended();
            } else if self.desk() == Desk::Video {
                self.film_ended();
            }
        }
    }

    /// 片子放完了：播放列表里的接着放下一个，别的看设置。
    fn film_ended(&mut self) {
        let after = settings::now().after;
        // 影碟里的剧集，一集接一集。
        let next = self.films_on_disc().and_then(|t| t.next);
        if let (true, Some(n), Some(path)) = (self.queue || after == 1, next, self.path()) {
            disc::pick(path, n);
            self.load(true);
        } else if self.queue {
            let _ = self.next_track(true);
        } else if after == 1 {
            let _ = self.next_film();
        } else if after == 2
            && let Some(p) = &mut self.playing
        {
            p.seek(Duration::ZERO);
            if !p.is_playing() {
                p.toggle(Instant::now());
            }
            self.tick();
        }
    }

    /// 文件夹里的下一个视频；中间的图片、音乐跳过去。
    fn next_film(&mut self) -> bool {
        let next = (self.at + 1..self.files.len()).find(|&i| files::is_video(&self.files[i]));
        if let Some(at) = next {
            self.at = at;
            self.load(true);
        }
        next.is_some()
    }

    pub(super) fn show_transport(&self, now: Instant) {
        let Some(p) = &self.playing else { return };
        let ui = self.ui();
        if self.show.is_none() {
            ui.set_playing(p.is_playing());
        }
        let (t, d) = (p.time(now), p.duration().unwrap_or_default());
        // 总长四舍五入（2.99 秒是 3 秒的片子），放完时两边一致。
        let total = Duration::from_secs((d.as_secs_f64() + 0.5) as u64);
        let t = if p.finished() { d } else { t };
        ui.set_time_now(clock(if p.finished() { total } else { t }, d).into());
        ui.set_time_total(clock(total, d).into());
        ui.set_progress(if d.is_zero() {
            0.0
        } else {
            (t.as_secs_f64() / d.as_secs_f64()) as f32
        });
        if let Some(w) = self.song().and_then(|s| s.words.as_ref()) {
            ui.set_lyric_at(w.at(t.as_secs_f64()).map_or(-1, |i| i as i32));
        }
        if !self.marks.is_empty() {
            // 时间落在刚好开头的那一帧上，也算进了这一章。
            let t = t.as_secs_f64() + 0.02;
            let at = (self.lead + self.marks.partition_point(|m| *m <= t)) as i32 - 1;
            if ui.get_chapter_at() != at {
                ui.set_chapter_at(at);
                ui.invoke_reveal_page();
            }
        }
    }

    /// 影碟里不止一部影片时，有哪些。
    pub(super) fn films_on_disc(&self) -> Option<&Titles> {
        let t = self.item.as_ref()?.titles.as_ref()?;
        (t.names.len() > 1).then_some(t)
    }

    /// 片子里的章节，列在左边，点了就从那里放；影碟里别的影片也列着。
    pub(super) fn show_marks(&mut self, x: &Extras) {
        let total = self
            .playing
            .as_ref()
            .and_then(Playing::duration)
            .unwrap_or_default();
        let from = x.picture_start_us;
        self.marks = x
            .chapters
            .iter()
            .map(|c| (c.start_us - from).max(0) as f64 / 1e6)
            .collect();
        let own = ariadne_lang::current().tag;
        let tongue = Tongue::of(x.chapters.iter().filter_map(|c| c.name(own)));
        let rows = x.chapters.iter().zip(&self.marks).enumerate();
        let rows = rows.map(|(i, (c, t))| {
            let name = c
                .name(own)
                .map(|n| tongue.read(n.trim()))
                .filter(|n| !n.is_empty());
            Choice {
                text: name.unwrap_or_else(|| tf!("第 {n} 章", n = i + 1)).into(),
                note: clock(Duration::from_secs_f64(*t), total).into(),
                ..Choice::default()
            }
        });
        let mut rows: Vec<Choice> = rows.collect();
        self.lead = 0;
        if let Some(t) = self.films_on_disc() {
            let own = std::mem::take(&mut rows);
            for (name, length) in &t.names {
                rows.push(Choice {
                    text: name.into(),
                    note: clock(*length, *length).into(),
                    ..Choice::default()
                });
            }
            let lead = t.at + 1;
            let own = own.into_iter().map(|c| Choice {
                text: format!("    {}", c.text).into(),
                said: ariadne_lang::pair(&c.text, &c.note).into(),
                ..c
            });
            rows.splice(lead..lead, own);
            self.lead = lead;
        }
        let ui = self.ui();
        ui.set_chapters(choices(rows.into_iter()));
        ui.set_chapter_at(self.lead as i32 - 1);
        self.show_rail(false);
    }

    pub(super) fn at_fraction(&self, f: f32) -> Option<Duration> {
        let d = self.playing.as_ref()?.duration()?;
        Some(d.mul_f64(f64::from(f).clamp(0.0, 1.0)))
    }

    /// 右边那一条上的位置是第几层。
    pub(super) fn page_at(&self, f: f32) -> Option<u32> {
        let l = self.item.as_ref().filter(|l| l.desk == Desk::Scan)?;
        Some((f.clamp(0.0, 1.0) * (l.pages - 1) as f32).round() as u32)
    }

    pub fn hover_time(&mut self, f: f32) {
        if let Some(n) = self.page_at(f) {
            return self.ui().set_time_hover(format!("{}", n + 1).into());
        }
        if let Some(p) = &mut self.playing {
            p.prepare_scrub();
        }
        if let Some(t) = self.at_fraction(f) {
            let d = self
                .playing
                .as_ref()
                .and_then(Playing::duration)
                .unwrap_or_default();
            self.ui().set_time_hover(clock(t, d).into());
            self.peek_at(t, 0);
        }
    }

    /// 指着进度条时，时间上面放一张那里的小图。还没解出来的，过一会儿再看，看几次就算了。
    fn peek_at(&mut self, t: Duration, tries: u32) {
        if self.desk() != Desk::Video {
            return;
        }
        let f = self.playing.as_mut().and_then(|p| p.peek(t));
        if f.is_none() && tries < 20 {
            self.after(&self.peek_timer, Duration::from_millis(250), move |a| {
                a.peek_at(t, tries + 1);
            });
        } else {
            self.peek_timer.stop();
        }
        self.show_peek(f);
    }

    fn show_peek(&mut self, f: Option<FrameRef>) {
        let same = match (&self.peeked, &f) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        let session = self.item.as_ref().map(|i| &i.session);
        let image = f.as_ref().zip(session).and_then(|(f, s)| {
            let r = pixels::shown(&**s, f.raster.clone()).ok()?;
            let px = slint::SharedPixelBuffer::clone_from_slice(&r.data, r.w, r.h);
            Some(Image::from_rgba8(px))
        });
        self.ui().set_time_peek(image.unwrap_or_default());
        self.peeked = f;
    }

    pub fn scrub(&mut self, f: f32) {
        self.hover_time(f);
        if let Some(n) = self.page_at(f) {
            return self.go_page(n);
        }
        if let (Some(t), Some(p)) = (self.at_fraction(f), &mut self.playing) {
            p.scrub(t);
            self.tick();
        }
    }

    pub fn seek(&mut self, f: f32) {
        if let Some(n) = self.page_at(f) {
            return self.go_page(n);
        }
        if let (Some(t), Some(p)) = (self.at_fraction(f), &mut self.playing) {
            p.seek(t);
            self.tick();
        }
    }

    pub(super) fn seek_by(&mut self, forward: bool) {
        let now = Instant::now();
        let Some(p) = &mut self.playing else { return };
        let step = settings::now().step();
        let (at, d) = (p.time(now), p.duration().unwrap_or_default());
        let t = if forward {
            (at + step).min(d)
        } else {
            at.saturating_sub(step)
        };
        p.seek(t);
        let n = step.as_secs();
        let said = match forward {
            true => tf!("快进 {n} 秒", n),
            false => tf!("快退 {n} 秒", n),
        };
        self.toast(&format!("{said}  {}", clock(t, d)));
        self.tick();
    }

    /// 停住，走一帧：视频和会动的图都行。
    pub(super) fn step_frame(&mut self, forward: bool) {
        if let Some(s) = self.scene().filter(|s| s.acts().is_some()) {
            if !s.act_step(forward) {
                self.toast(match forward {
                    true => t!("已到达末尾"),
                    false => t!("已到达开头"),
                });
            }
            return self.ui().window().request_redraw();
        }
        if !matches!(self.desk(), Desk::Video | Desk::Picture) {
            return;
        }
        let now = Instant::now();
        let Some(p) = &mut self.playing else { return };
        let moved = p.step(forward, now);
        let (at, count) = p.frame();
        self.toast(&match (moved, count) {
            (false, _) if forward => t!("已经是最后一帧").into(),
            (false, _) => t!("已经是第一帧").into(),
            (true, Some(n)) => tf!("第 {n} 帧，共 {all} 帧", n = at + 1, all = n),
            (true, None) => tf!("第 {n} 帧", n = at + 1),
        });
        self.tick();
    }

    /// 反复放一段：第一下定头，第二下定尾，第三下取消。
    pub(super) fn mark_span(&mut self) {
        let now = Instant::now();
        let Some(p) = &mut self.playing else { return };
        let span = p.mark(now);
        let d = p.duration().unwrap_or_default();
        self.toast(&match span {
            Some((a, None)) => tf!("A-B 循环：起点 {from}，再按 B 设置终点", from = fine(a, d)),
            Some((a, Some(b))) => tf!(
                "A-B 循环：{from} 至 {to}",
                from = fine(a, d),
                to = fine(b, d)
            ),
            None => t!("已取消 A-B 循环").into(),
        });
        self.show_span();
        self.tick();
    }

    pub(super) fn show_span(&self) {
        let p = self.playing.as_ref();
        let d = p.and_then(Playing::duration).unwrap_or_default();
        let part = |t: Duration| (t.as_secs_f64() / d.as_secs_f64().max(1e-3)) as f32;
        let span = p.and_then(Playing::span);
        let ui = self.ui();
        let tune = ui.global::<Tune>();
        tune.set_from(span.map_or(-1.0, |(a, _)| part(a)));
        tune.set_to(span.and_then(|(_, b)| b).map_or(-1.0, part));
    }

    // --- 调整 ---

    /// 菜单里调的：`by` 是往哪边走一步，0 是还原。
    pub fn tune(&mut self, what: &str, by: i32) {
        match what {
            "sub-time" => self.shift_subs(by),
            "sub-size" => self.size_subs(by),
            "voice-time" => self.shift_voice(by),
            _ => {}
        }
    }

    pub(super) fn shift_subs(&mut self, by: i32) {
        let on = self.memory.subtitles();
        let Some(s) = self.subs.as_mut().filter(|s| on && s.current().is_some()) else {
            if self.subs.is_some() {
                self.toast(t!("当前没有显示字幕"));
            }
            return;
        };
        s.set_late(moved(s.late(), by));
        let (late, seconds) = (s.late(), seconds(s.late()));
        self.toast(&match late {
            0 => t!("字幕时间已还原").into(),
            1.. => tf!("字幕延后 {n} 秒", n = seconds),
            _ => tf!("字幕提前 {n} 秒", n = seconds),
        });
        self.show_tune();
        self.tick();
    }

    fn size_subs(&mut self, by: i32) {
        let old = (self.memory.subtitle_size() * 100.0).round() as i32;
        self.subs_to(match by.signum() {
            0 => 100,
            s => old + s * 10,
        });
    }

    /// 字幕的字放大到百分之几。
    pub(super) fn subs_to(&mut self, percent: i32) {
        let new = percent.clamp(50, 250) as f32 / 100.0;
        self.memory.set_subtitle_size(new);
        if let Some(s) = &mut self.subs {
            s.size = self.memory.subtitle_size();
            s.refresh();
        }
        self.show_tune();
        self.tick();
    }

    fn shift_voice(&mut self, by: i32) {
        self.voice_late = moved(self.voice_late, by);
        if let Some(p) = &mut self.playing {
            p.set_late(self.voice_late);
        }
        self.show_tune();
        self.tick();
    }

    pub(super) fn show_tune(&self) {
        let ui = self.ui();
        let tune = ui.global::<Tune>();
        let s = self.subs.as_ref();
        tune.set_sub_time(lateness(s.map_or(0, Subs::late)).into());
        tune.set_sub_text(s.is_some_and(Subs::is_text));
        tune.set_sub_size(format!("{:.0}%", self.memory.subtitle_size() * 100.0).into());
        tune.set_voice_time(lateness(self.voice_late).into());
    }

    // --- 倍速 ---

    pub fn pick_speed(&mut self, i: i32) {
        if let Some(&v) = usize::try_from(i).ok().and_then(|i| SPEEDS.get(i)) {
            self.set_speed(v);
        }
    }

    pub(super) fn step_speed(&mut self, up: bool) {
        let next = if up {
            SPEEDS.iter().find(|v| **v > self.speed)
        } else {
            SPEEDS.iter().rev().find(|v| **v < self.speed)
        };
        self.set_speed(next.copied().unwrap_or(self.speed));
    }

    pub(super) fn set_speed(&mut self, v: f64) {
        self.speed = v;
        if settings::now().keep_speed {
            settings::change(|s| s.speed = v);
            self.options_changed();
        }
        if let Some(p) = &mut self.playing {
            p.set_speed(v, Instant::now());
        }
        self.show_speed();
        self.toast(&tf!("播放速度：{speed}×", speed = ariadne_lang::decimal(v)));
        self.tick();
    }

    pub(super) fn show_speed(&self) {
        let ui = self.ui();
        ui.set_speed(format!("{}×", ariadne_lang::decimal(self.speed)).into());
        ui.set_speeds(choices(SPEEDS.iter().map(|v| {
            Choice {
                text: if *v == 1.0 {
                    t!("正常").into()
                } else {
                    format!("{}×", ariadne_lang::decimal(v)).into()
                },
                note: match *v {
                    0.5 => "[",
                    3.0 => "]",
                    _ => "",
                }
                .into(),
                on: *v == self.speed,
                ..Choice::default()
            }
        })));
    }

    // --- 字幕 ---

    /// 菜单里选了第 `row` 条；-1 是不显示。
    pub fn pick_sub(&mut self, row: i32) {
        let Some(s) = &mut self.subs else { return };
        if let Ok(row) = usize::try_from(row) {
            s.choose(row);
        }
        self.show_subs(row >= 0);
    }

    pub(super) fn add_sub(&mut self, file: &Path) {
        if let Some(s) = &mut self.subs {
            s.add(file);
            self.show_subs(true);
        }
    }

    pub(super) fn toggle_subs(&mut self) {
        let Some(s) = &mut self.subs else { return };
        if s.sources.is_empty() {
            return self.toast(t!("此视频没有字幕"));
        }
        let on = !(self.memory.subtitles() && s.current().is_some());
        if on && s.current().is_none() {
            s.choose(0);
        }
        self.show_subs(on);
    }

    pub(super) fn show_subs(&mut self, on: bool) {
        self.memory.set_subtitles(on);
        let name = self
            .subs
            .as_ref()
            .and_then(Subs::current)
            .map(|c| c.label.clone());
        self.toast(&match name.filter(|_| on) {
            Some(n) => tf!("字幕：{name}", name = n),
            None => t!("字幕已关闭").into(),
        });
        self.read_sub();
        self.tick();
    }

    /// 更新菜单；选中的那条还没读就去读。
    pub(super) fn read_sub(&mut self) {
        let on = self.memory.subtitles();
        let Some(s) = &mut self.subs else { return };
        s.refresh();
        let ui = self.ui.unwrap();
        ui.set_subs(choices(s.sources.iter().map(|c| Choice {
            text: c.label.as_str().into(),
            note: c.note.as_str().into(),
            on: Some(&c.key) == s.chosen.as_ref(),
            ..Choice::default()
        })));
        ui.set_subs_on(on && s.current().is_some());
        self.show_tune();
        let s = self.subs.as_ref().unwrap();
        let movie = self.item.as_ref();
        let movie = movie.map(|i| Arc::clone(i.session.source()));
        if let Some((count, job)) = s.job(movie).filter(|_| on) {
            let (tx, seq, wake) = (self.tx.clone(), self.seq, self.waker());
            specular_thread::spawn("ariadne-subs", move || {
                let (key, r) = job();
                let _ = tx.send(Reply::Cues(seq, key, count, r));
                wake();
            });
        }
    }

    pub(super) fn sub_ready(&mut self, key: String, count: usize, r: Result<Cues, String>) {
        let wake = self.waker();
        let Some(s) = &mut self.subs else { return };
        if s.chosen.as_ref() != Some(&key) {
            return;
        }
        match r {
            Ok(w) => {
                s.loaded(key, count, w, wake);
                self.show_tune();
            }
            Err(e) => {
                s.failed(key);
                self.toast(&e);
                self.read_sub();
            }
        }
    }

    /// 换上此刻该显示的字幕；`next` 是下一帧什么时候出来。
    pub(super) fn follow_subs(&mut self, now: Instant, next: Option<Instant>) {
        let on = self.memory.subtitles();
        let Some(view) = self.subs.as_ref().and_then(|_| self.picture_view()) else {
            return;
        };
        let (Some(s), Some(p)) = (&mut self.subs, &self.playing) else {
            return;
        };
        let time = |at| p.time(at).as_secs_f64();
        let screen = s.at(&Now {
            seconds: time(now),
            next: next.filter(|_| p.is_playing()).map(time),
            on,
            view,
        });
        if let Some(screen) = screen {
            self.show_cues(screen);
        }
    }

    /// 视频此刻怎么摆在窗口里。
    fn picture_view(&self) -> Option<ass::View> {
        let ui = self.ui();
        let f = &self.frame.as_ref()?.raster;
        // 横过来放的，宽高也对调。
        let turned = self.item.as_ref()?.session.info().orientation.swaps_axes();
        let size = if turned != (self.turns % 2 == 1) {
            (f.height, f.width)
        } else {
            (f.width, f.height)
        };
        let hd = matches!(f.layout, PixelLayout::Yuv(e) if e.matrix == YuvMatrix::Bt709);
        let unit = f64::from(ui.window().scale_factor());
        let px = |v: f32| f64::from(v) * unit;
        let (x, y) = (px(ui.get_pic_x()), px(ui.get_pic_y()));
        let (w, h) = (px(ui.get_pic_w()), px(ui.get_pic_h()));
        let (win_w, win_h) = (px(ui.get_area_w()), px(ui.get_area_h()));
        let (left, top) = (x.max(0.0).round(), y.max(0.0).round());
        let (right, bottom) = ((x + w).min(win_w).round(), (y + h).min(win_h).round());
        if w < 1.0 || h < 1.0 || right <= left || bottom <= top {
            return None;
        }
        // 控件盖住了窗口底下这么高。
        let covered = if ui.get_controls_up() {
            (bottom - (win_h - px(ui.get_controls_room()))).max(0.0)
        } else {
            0.0
        };
        Some(ass::View {
            film: Film { size, hd },
            picture: [x, y, w, h],
            seen: [left, top, right - left, bottom - top].map(|v| v as i32),
            covered,
            zoom: 1.0,
        })
    }

    pub(super) fn show_cues(&self, s: Screen) {
        let ui = self.ui();
        ui.set_caps_bottom(ModelRc::new(VecModel::from(s.bottom)));
        ui.set_caps_top(ModelRc::new(VecModel::from(s.top)));
        ui.set_caps_free(ModelRc::new(VecModel::from(s.free)));
        self.show_signs(s.signs);
    }

    /// 换上画好的字幕。和刚才一样的块不动，不用重传。
    fn show_signs(&self, new: Vec<Sign>) {
        let mut old = self.signs.borrow_mut();
        let ui = self.ui();
        let unit = ui.window().scale_factor();
        let model = ui.get_cap_pictures();
        let Some(m) = model.as_any().downcast_ref::<VecModel<Picture>>() else {
            // 第一次：换成能一块一块改的。
            ui.set_cap_pictures(ModelRc::new(VecModel::<Picture>::default()));
            drop(old);
            return self.show_signs(new);
        };
        for (i, s) in new.iter().enumerate() {
            if old.get(i).is_some_and(|o| o.same(s)) {
                continue;
            }
            let p = Picture {
                image: Image::from_rgba8_premultiplied(s.image.clone()),
                x: s.x as f32 / unit,
                y: s.y as f32 / unit,
                w: s.w as f32 / unit,
                h: s.h as f32 / unit,
            };
            if i < m.row_count() {
                m.set_row_data(i, p);
            } else {
                m.push(p);
            }
        }
        while m.row_count() > new.len() {
            m.remove(m.row_count() - 1);
        }
        *old = new;
    }

    // --- 音轨 ---

    /// 菜单里选了第 `row` 条。
    pub fn pick_voice(&mut self, row: i32) {
        if let Some(id) = usize::try_from(row)
            .ok()
            .and_then(|r| self.voices.choose(r))
        {
            self.listen(id);
            self.show_voices();
        }
        if let Some(v) = self.voices.current() {
            self.toast(&tf!("音轨：{name}", name = v.label));
        }
    }

    pub(super) fn next_voice(&mut self) {
        if self.subs.is_none() && self.song().is_none() {
            return;
        }
        match self.voices.next() {
            Some(i) => self.pick_voice(i as i32),
            None if self.searching => self.toast(t!("正在读取音轨…")),
            None => self.toast(t!("没有其他音轨")),
        }
    }

    pub(super) fn listen(&mut self, id: u64) {
        if let Some(p) = &mut self.playing {
            p.listen(id);
            self.tick();
        }
    }

    /// 正在听的这条放不了：换一条能放的。
    pub(super) fn voice_failed(&mut self, codec: &str) {
        let next = self.voices.failed();
        let name = self.voices.current().map(|v| v.label.clone());
        self.toast(&match (next, name) {
            (Some(_), Some(n)) => tf!("不支持 {codec} 音频，已切换到：{name}", codec, name = n),
            _ if matches!(codec, ENCRYPTED | DRM) => t!("仅播放画面：音频受版权保护").to_owned(),
            _ => tf!("仅播放画面：不支持 {codec} 音频", codec),
        });
        if let Some(id) = next {
            self.listen(id);
        }
        self.show_voices();
    }

    pub(super) fn show_voices(&self) {
        let at = self.voices.at();
        self.ui()
            .set_voices(choices(self.voices.list.iter().enumerate().map(
                |(i, v)| Choice {
                    text: v.label.as_str().into(),
                    note: v.note.as_str().into(),
                    on: Some(i) == at,
                    ..Choice::default()
                },
            )));
    }

    // --- 歌词 ---

    pub(super) fn add_lyrics(&mut self, file: &Path) {
        let Some(words) = Words::read(file) else {
            return self.toast(t!("无法读取此歌词文件"));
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

    pub(super) fn show_lyrics(&self) {
        let ui = self.ui();
        let words = self.song().and_then(|s| s.words.as_ref());
        let lines = || words.iter().flat_map(|w| &w.lines);
        let faces = Faces::of(lines().flat_map(|l| [l.text.as_str(), l.more.as_str()]));
        ui.set_lyric_at(-1);
        ui.set_lyrics_timed(words.is_some_and(|w| w.timed));
        ui.set_lyrics(ModelRc::new(VecModel::from_iter(lines().map(|l| Lyric {
            text: l.text.as_str().into(),
            font: faces.line(&l.text).into(),
            more: l.more.as_str().into(),
            more_font: faces.line(&l.more).into(),
        }))));
    }

    /// 点了第 `row` 句：从那里唱。
    pub fn pick_lyric(&mut self, row: i32) {
        let at = usize::try_from(row)
            .ok()
            .and_then(|i| self.song()?.words.as_ref()?.start(i));
        if let (Some(t), Some(p)) = (at, &mut self.playing) {
            p.seek(Duration::from_secs_f64(t));
            self.tick();
        }
    }

    // --- 音量 ---

    pub fn set_volume(&mut self, v: f32) {
        // 静音时调音量就是想听到声音。
        self.muted = false;
        let most = settings::now().volume_most();
        self.volume = (v.clamp(0.0, most) * 100.0).round() / 100.0;
        self.memory.set_volume(self.volume);
        self.apply_volume();
    }

    #[cfg(feature = "script")]
    pub fn be_silent(&mut self) {
        self.silent = true;
        self.bar_controls(true);
    }

    pub(super) fn apply_volume(&mut self) {
        if let Some(p) = &self.playing {
            p.set_volume(self.volume, self.muted || self.silent);
        }
        self.loud_flash();
        self.show_volume();
        self.toast(&if self.muted {
            t!("静音").to_owned()
        } else {
            tf!("音量 {n}%", n = format!("{:.0}", self.volume * 100.0))
        });
    }

    pub(super) fn show_volume(&self) {
        let ui = self.ui();
        ui.global::<Tune>().set_most(settings::now().volume_most());
        ui.set_volume(self.volume);
        ui.set_muted(self.muted);
    }

    /// 卷帘的缩放是一秒画多宽。音乐页没有能缩放的东西。
    pub(super) fn zoom_roll(&mut self, z: f32) {
        if self.roll().is_none() {
            return;
        }
        self.roll_zoom = z.clamp(*roll::ZOOM.start(), *roll::ZOOM.end());
        self.layout();
        self.toast(&format!("{:.0}%", self.roll_zoom * 100.0));
    }

    /// 拖动卷帘：画面跟着手走，松手后从那里接着放。
    pub(super) fn drag_roll(&mut self, dx: f32) {
        if self.roll().is_none() {
            return;
        }
        let look = look(&self.ui(), self.roll_zoom);
        let Some(p) = &mut self.playing else { return };
        let mut g = self.grab.unwrap_or_else(|| Grab {
            from: p.time(Instant::now()),
            dx: 0.0,
            moved: false,
        });
        g.dx += dx;
        g.moved |= g.dx.abs() >= CLICK;
        self.grab = Some(g);
        if g.moved {
            p.scrub(Duration::from_secs_f64(g.time(look, p)));
            self.tick();
        }
    }

    pub(super) fn drop_roll(&mut self) {
        let Some(g) = self.grab.take().filter(|g| g.moved) else {
            return;
        };
        let look = look(&self.ui(), self.roll_zoom);
        if let Some(p) = &mut self.playing {
            // 播放位置以十分之一秒为一格，取最近的一格。
            p.seek(Duration::from_secs_f64(g.time(look, p) + 0.05));
            self.tick();
        }
    }
}

/// 一步十分之一秒，往哪边走；0 是还原。
fn moved(ms: i64, by: i32) -> i64 {
    if by == 0 {
        return 0;
    }
    (ms + i64::from(by.signum()) * 100).clamp(-600_000, 600_000)
}

fn lateness(ms: i64) -> String {
    match ms {
        0 => t!("未调整").into(),
        1.. => tf!("延后 {n} 秒", n = seconds(ms)),
        _ => tf!("提前 {n} 秒", n = seconds(ms)),
    }
}

fn seconds(ms: i64) -> String {
    ariadne_lang::decimal(format!("{:.1}", ms.unsigned_abs() as f64 / 1000.0))
}

pub(super) fn row(n: &Named) -> Track {
    Track {
        title: n.title.as_str().into(),
        artist: n.artist.as_str().into(),
    }
}

pub(super) fn choices(v: impl Iterator<Item = Choice>) -> ModelRc<Choice> {
    ModelRc::new(VecModel::from_iter(v))
}

pub(super) fn look(ui: &AppWindow, zoom: f32) -> Look {
    let unit = ui.window().scale_factor().max(0.1);
    let side = |v: f32| (v * unit).round().clamp(1.0, pixels::MAX_SIDE as f32);
    Look {
        w: side(ui.get_page_w()),
        h: side(ui.get_area_h()),
        unit,
        zoom,
    }
}

impl Grab {
    /// 往右拖是往回看。
    pub fn time(&self, look: Look, p: &Playing) -> f64 {
        let end = p.duration().unwrap_or_default().as_secs_f64();
        (self.from.as_secs_f64() - look.seconds(self.dx)).clamp(0.0, end)
    }
}

/// 卷帘滚得匀不匀：相邻两次画的时间差，和真正过去的时间差多少。
#[cfg(feature = "script")]
#[derive(Default)]
pub(super) struct Smooth {
    last: Option<(Instant, f64)>,
    count: u32,
    gap: f64,
    worst: f64,
}

#[cfg(feature = "script")]
impl Smooth {
    pub fn paint(&mut self, now: Instant, t: f64) {
        if let Some((at, was)) = self.last {
            let real = now.duration_since(at).as_secs_f64();
            // 跳转、暂停之后重新算。
            if (t - was - real).abs() < 0.05 && real < 0.2 {
                self.count += 1;
                self.gap = self.gap.max(real);
                self.worst = self.worst.max((t - was - real).abs());
            } else {
                *self = Smooth::default();
            }
        }
        self.last = Some((now, t));
    }
}

#[cfg(feature = "script")]
impl std::fmt::Display for Smooth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "连画 {} 次 最长间隔 {:.1}ms 最大偏差 {:.2}ms",
            self.count,
            self.gap * 1e3,
            self.worst * 1e3
        )
    }
}

/// `1:23` 或 `1:02:03`，位数跟着总长走，数字不会跳动。
pub(super) fn clock(t: Duration, total: Duration) -> String {
    let s = t.as_secs();
    if total.as_secs() >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// 带十分之几秒。
pub(super) fn fine(t: Duration, total: Duration) -> String {
    format!("{}.{}", clock(t, total), t.subsec_millis() / 100)
}

/// 画面放到一半停下来的原因，给人看的。
fn broken(why: &str) -> String {
    if let Some(what) = why.strip_prefix("unsupported: ") {
        ariadne_read::reason(what)
    } else if why.contains("no frames") {
        t!("无法播放：未能解码任何画面，文件可能已损坏").into()
    } else if why.starts_with("i/o") {
        t!("播放中断：读取文件时出错").into()
    } else {
        t!("播放中断：后续画面已损坏").into()
    }
}

fn either<'a>(a: &'a str, b: &'a str) -> &'a str {
    if a.is_empty() { b } else { a }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_is_a_tenth_of_a_second() {
        assert_eq!(moved(0, 1), 100);
        assert_eq!(moved(-200, -1), -300);
        assert_eq!(moved(700, 0), 0);
        assert_eq!(moved(600_000, 1), 600_000);
        let said = [0, 100, -1200].map(lateness);
        assert_eq!(said, ["未调整", "延后 0.1 秒", "提前 1.2 秒"]);
    }

    #[test]
    fn clock_text() {
        let s = Duration::from_secs;
        assert_eq!(clock(s(83), s(200)), "1:23");
        assert_eq!(clock(s(83), s(7200)), "0:01:23");
    }
}
