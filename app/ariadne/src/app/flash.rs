//! Flash 动画：画面由后台一帧帧给过来（见 `ariadne_read::flash`）。鼠标点在画面上就是点给动画的；
//! 键盘要打开“键盘操作动画”才交给它，不然每个键还是平时的意思。

use ariadne_read::flash::{Held, Key as Stroke, Mouse, Movie, Stage, Start};
use slint::SharedPixelBuffer;
use slint::winit_030::winit::keyboard::{KeyCode, PhysicalKey};

use super::*;

/// 停下来看了才放：开一个浏览器要花不少力气，一路翻过去的不算。
const STAY: Duration = Duration::from_millis(250);
/// 拖着窗口改大小时，等停下来再让动画换大小。
const SETTLE: Duration = Duration::from_millis(150);
/// 鼠标走得再快，也隔这么久才告诉动画一次。
const PACE: Duration = Duration::from_millis(12);
/// 一帧最多多少像素、边长最多多少，再多就传不过来了。
const MOST: f32 = 2_400_000.0;
const LONGEST: f32 = 4096.0;
/// 两下离得多近、隔多久算双击。
const TWICE: (f32, Duration) = (4.0, Duration::from_millis(500));

pub(super) struct Flash {
    stage: Option<Stage>,
    playing: bool,
    /// 键盘交给动画了。
    pub keyed: bool,
    /// 正按着的键。
    down: Vec<Down>,
    size: (u32, u32),
    /// 最近的一帧。
    pub last: Option<SharedPixelBuffer<slint::Rgba8Pixel>>,
    count: u64,
    movie: Option<Movie>,
    /// 左键正按在画面上。
    held: bool,
    /// 指针最近在哪儿，占画面的几分之几。
    at: (f32, f32),
    /// 指针在画面里。
    inside: bool,
    clicked: Option<(Instant, (f32, f32), u32)>,
    told: Instant,
    /// 因为最小化才停住的。
    pub away: bool,
}

/// 一个按着的键。松手的时候 Shift、大写锁定可能已经变了，字也跟着变，所以认的是键盘上的位置，
/// 松的也照按下去时说的那个键。
struct Down {
    at: Option<PhysicalKey>,
    text: slint::SharedString,
    key: Named,
}

impl Down {
    fn is(&self, at: Option<PhysicalKey>, text: &str) -> bool {
        match (self.at, at) {
            (Some(a), Some(b)) => a == b,
            // 自动检查按的键没有位置。
            _ => self.text.eq_ignore_ascii_case(text),
        }
    }
}

impl Flash {
    pub fn playing(&self) -> bool {
        self.playing
    }

    /// 在放着没有，和是不是因为最小化才停住的。
    pub fn going(&self) -> (bool, bool) {
        (self.playing, self.away)
    }
}

/// 设置里选的输出设备叫什么，跟随系统的是空的。
fn speaker() -> String {
    let s = settings::now();
    if s.device.is_empty() {
        return String::new();
    }
    s.device_name.clone()
}

/// 100% 以内按平方，和别的声音一样响；再往上直接放大。
fn loud(volume: f32, muted: bool) -> f32 {
    match volume {
        _ if muted => 0.0,
        v if v > 1.0 => v,
        v => v * v,
    }
}

impl App {
    /// 刚打开：先显示第一帧，稍等一下再放。`going`：重新读的，原来在放着没有。
    pub(super) fn open_flash(&mut self, going: Option<(bool, bool)>) {
        let (on, away) = going.unwrap_or((settings::now().autoplay, false));
        self.flash = Some(Flash {
            stage: None,
            playing: on,
            keyed: false,
            down: Vec::new(),
            size: (0, 0),
            last: None,
            count: 0,
            movie: None,
            held: false,
            at: (0.0, 0.0),
            inside: false,
            clicked: None,
            told: Instant::now(),
            away,
        });
        let ui = self.ui();
        ui.set_can_play(true);
        ui.set_playing(on);
        self.after(&self.flash_timer, STAY, App::start_flash);
    }

    pub(super) fn drop_flash(&mut self) {
        if self.flash.take().is_some() {
            self.flash_timer.stop();
            self.move_timer.stop();
            let ui = self.ui();
            let side = ui.global::<Side>();
            side.set_keyed(false);
            side.set_pointing(false);
        }
    }

    fn start_flash(&mut self) {
        let size = self.flash_size();
        let Some(source) = self.item.as_ref().map(|i| Arc::clone(i.session.source())) else {
            return;
        };
        let wake = self.waker();
        let volume = loud(self.volume, self.muted);
        let silent = self.silent;
        let Some(f) = &mut self.flash else { return };
        f.size = size;
        let start = Start {
            size,
            volume,
            device: speaker(),
            playing: f.playing,
            silent,
        };
        f.stage = Some(Stage::open(source, start, wake));
    }

    /// 画面现在占多少物理像素。
    fn flash_size(&self) -> (u32, u32) {
        let r = self.view.rect(self.space());
        let unit = self.ui().window().scale_factor();
        let (w, h) = ((r.w * unit).max(16.0), (r.h * unit).max(16.0));
        let k = (MOST / (w * h)).sqrt().min(LONGEST / w.max(h)).min(1.0);
        ((w * k).round() as u32, (h * k).round() as u32)
    }

    /// 画面摆好以后：动画也画成这么大。
    pub(super) fn fit_flash(&self) {
        let size = self.flash_size();
        if (self.flash.as_ref()).is_some_and(|f| f.stage.is_some() && f.size != size) {
            self.after(&self.flash_timer, SETTLE, |a| {
                let size = a.flash_size();
                if let Some(f) = &mut a.flash
                    && let Some(s) = &f.stage
                {
                    f.size = size;
                    s.resize(size);
                }
            });
        }
    }

    /// 后台来了新的画面和消息。
    pub(super) fn take_flash(&mut self) {
        let Some(f) = &mut self.flash else { return };
        let Some(stage) = &f.stage else { return };
        let mut seen = stage.seen();
        let frame = seen.frame.take();
        let pointing = seen.cursor == "pointer";
        let (lost, failed) = (seen.lost, seen.failed.take());
        let (stepped, movie) = (seen.stepped.take(), seen.ready);
        f.count = seen.count;
        drop(seen);
        let ui = self.ui.unwrap();
        ui.global::<Side>().set_pointing(pointing);
        if let Some((data, w, h)) = frame {
            let b = SharedPixelBuffer::clone_from_slice(&data, w, h);
            f.last = Some(b.clone());
            ui.set_picture(Image::from_rgba8(b));
            ui.set_has_picture(true);
        }
        let news = movie.filter(|_| f.movie.is_none());
        f.movie = f.movie.or(movie);
        if failed.is_some() {
            f.stage = None;
            f.playing = false;
            // 没有动画可操作了，键盘还给快捷键。
            f.keyed = false;
            f.down.clear();
        }
        if let Some(why) = failed {
            ui.global::<Side>().set_keyed(false);
            ui.set_playing(false);
            ui.set_can_play(false);
            self.toast(&why);
            self.lack(&why);
        }
        if lost > 0 {
            let old = |t: &String| t.starts_with(t!("动画请求的文件不可用"));
            if let Some(l) = &mut self.item {
                l.lacks.retain(|t| !old(t));
            }
            self.lack(&ariadne_lang::row(
                &[t!("动画请求的文件不可用"), &tf!("{n} 个文件", n = lost)],
                " · ",
            ));
        }
        if stepped == Some(false) {
            self.toast(t!("无法继续后退"));
        }
        // 上游没读出大小的，照动画自己说的来。
        if let Some(m) = news
            && let Some(l) = &mut self.item
            && m.size.0 >= 1.0
            && m.size.1 >= 1.0
            && (l.size.0 / l.size.1 - m.size.0 / m.size.1).abs() > 0.01
        {
            l.size = m.size;
            self.layout();
        }
    }

    pub(super) fn play_flash(&mut self, on: bool) {
        let Some(f) = &mut self.flash else { return };
        if !self.ui.unwrap().get_can_play() {
            return;
        }
        f.playing = on;
        f.away = false;
        if let Some(s) = &f.stage {
            s.play(on);
        }
        self.ui().set_playing(on);
        self.tick();
    }

    pub(super) fn flash_plays(&self) -> bool {
        self.flash.as_ref().is_some_and(|f| f.playing)
    }

    /// 从头放。
    pub(super) fn replay_flash(&mut self) {
        let Some(s) = self.flash.as_ref().and_then(|f| f.stage.as_ref()) else {
            return;
        };
        s.again();
        self.play_flash(true);
        self.toast(t!("从头播放"));
    }

    pub(super) fn step_flash(&mut self, ahead: bool) {
        if self.flash_plays() {
            self.play_flash(false);
        }
        if let Some(s) = self.flash.as_ref().and_then(|f| f.stage.as_ref()) {
            s.step(ahead);
        }
    }

    pub(super) fn loud_flash(&self) {
        if let Some(s) = self.flash.as_ref().and_then(|f| f.stage.as_ref()) {
            s.volume(loud(self.volume, self.muted || self.silent));
        }
    }

    /// 换了输出设备。
    pub(super) fn aim_flash(&self) {
        if let Some(s) = self.flash.as_ref().and_then(|f| f.stage.as_ref()) {
            s.device(&speaker());
        }
    }

    // --- 鼠标 ---

    /// 窗口里的一点占画面的几分之几。
    fn on_flash(&self, (x, y): (f32, f32)) -> (f32, f32) {
        let r = self.view.rect(self.space());
        ((x - r.x) / r.w.max(1.0), (y - r.y) / r.h.max(1.0))
    }

    pub(super) fn point_flash(&mut self, at: (f32, f32)) {
        let to = self.on_flash(at);
        let Some(f) = &mut self.flash else { return };
        let inside = (0.0..1.0).contains(&to.0) && (0.0..1.0).contains(&to.1);
        // 走出画面也要说一声，按钮才变得回来。
        if !(inside || f.inside || f.held) {
            return;
        }
        f.at = to;
        let since = f.told.elapsed();
        if inside == f.inside && since < PACE {
            return self.after(&self.move_timer, PACE - since, move |a| a.point_flash(at));
        }
        f.told = Instant::now();
        f.inside = inside;
        self.move_timer.stop();
        if let Some(s) = &f.stage {
            s.mouse(Mouse::Move, to, u8::from(f.held), 0, held());
        }
    }

    /// 左键按在画面上，是给动画的。
    pub(super) fn press_flash(&mut self, at: (f32, f32)) {
        let to = self.on_flash(at);
        let Some(f) = &mut self.flash else { return };
        if !((0.0..1.0).contains(&to.0) && (0.0..1.0).contains(&to.1)) {
            return;
        }
        let now = Instant::now();
        let n = match f.clicked {
            Some((t, p, n))
                if now.duration_since(t) < TWICE.1 && (p.0 - at.0).hypot(p.1 - at.1) < TWICE.0 =>
            {
                n + 1
            }
            _ => 1,
        };
        f.clicked = Some((now, at, n));
        f.at = to;
        f.held = true;
        if let Some(s) = &f.stage {
            s.mouse(Mouse::Move, to, 0, 0, held());
            s.mouse(Mouse::Down, to, 1, n, held());
        }
    }

    pub(super) fn release_flash(&mut self) {
        let Some(f) = self.flash.as_mut().filter(|f| f.held) else {
            return;
        };
        f.held = false;
        let n = f.clicked.map_or(1, |c| c.2);
        if let Some(s) = &f.stage {
            s.mouse(Mouse::Up, f.at, 1, n, held());
        }
    }

    /// 键盘交给了动画，滚轮也一起给它。
    pub(super) fn wheel_flash(&self, at: (f32, f32), dy: f32) -> bool {
        let to = self.on_flash(at);
        let stage = self.flash.as_ref().and_then(|f| f.stage.as_ref());
        if let Some(s) = stage {
            s.wheel(to, -dy, held());
        }
        stage.is_some()
    }

    // --- 键盘 ---

    pub(super) fn keyed(&self) -> bool {
        self.flash.as_ref().is_some_and(|f| f.keyed)
    }

    /// 键盘交给动画，或者收回来。
    pub(super) fn toggle_keyed(&mut self) {
        self.let_flash_go();
        let Some(f) = &mut self.flash else { return };
        f.keyed = !f.keyed;
        let on = f.keyed;
        let ui = self.ui();
        ui.global::<Side>().set_keyed(on);
        ui.invoke_back_to_keys();
        self.toast(if on {
            t!("键盘已用于操作动画，按 Esc 恢复快捷键")
        } else {
            t!("已恢复快捷键")
        });
    }

    /// 按着的键都松开：窗口不在前面了，松手的那一下就收不到。
    pub fn let_flash_go(&mut self) {
        let down = self.flash.as_mut().map(|f| std::mem::take(&mut f.down));
        for d in down.into_iter().flatten() {
            self.strike(&d, false, false);
        }
    }

    /// 键盘交给了动画时的一下；`false` 是这个键不归它。
    pub(super) fn key_flash(&mut self, text: &str) -> bool {
        let is = |k: Key| slint::SharedString::from(k) == text;
        if is(Key::Escape) {
            self.toggle_keyed();
            return true;
        }
        if is(Key::F11) {
            return false;
        }
        let at = input::at();
        let (Some(f), Some(key)) = (&mut self.flash, stroke(text, at)) else {
            return true;
        };
        let old = f.down.iter().position(|d| d.is(at, text));
        let old = old.map(|i| f.down.remove(i));
        let d = Down {
            at,
            text: text.into(),
            key,
        };
        self.strike(&d, true, old.is_some());
        if let Some(f) = &mut self.flash {
            f.down.push(d);
        }
        true
    }

    pub fn key_up(&mut self, text: &str) {
        if let Some(f) = &mut self.flash
            && let Some(i) = f.down.iter().position(|d| d.is(input::at(), text))
        {
            let d = f.down.remove(i);
            self.strike(&d, false, false);
        }
    }

    fn strike(&self, d: &Down, down: bool, repeat: bool) {
        let Some(f) = &self.flash else { return };
        let (key, code, vk) = d.key.clone();
        let held = held();
        let plain = !held.ctrl && !held.alt;
        let typed = match vk {
            0x0d => "\r",
            _ if key == *d.text && plain => &*d.text,
            _ => "",
        };
        let k = Stroke {
            down,
            repeat,
            text: if down { typed.into() } else { String::new() },
            key,
            code,
            vk,
        };
        if let Some(s) = &f.stage {
            s.key(&k, held);
        }
    }

    /// 给自动检查看的。
    #[cfg(feature = "script")]
    pub(super) fn describe_flash(&self) -> String {
        self.flash.as_ref().map_or_else(String::new, |f| {
            format!(
                " | 动画 {} 帧 {} {:?} {:?} 键盘 {} 按着 {:?}",
                if f.playing { "在放" } else { "停着" },
                f.count,
                f.size,
                f.movie,
                f.keyed,
                f.down.len(),
            )
        })
    }
}

/// 此刻按着的 Ctrl、Alt、Shift。
fn held() -> Held {
    let (ctrl, alt, shift) = input::held();
    Held { ctrl, alt, shift }
}

/// 没有字的键：网页里的叫法、Windows 的键码。左右两个的，写着是哪一个。
const BARE: [(Key, &str, &str, u16); 33] = [
    (Key::Return, "Enter", "Enter", 0x0d),
    (Key::Tab, "Tab", "Tab", 0x09),
    (Key::Backtab, "Tab", "Tab", 0x09),
    (Key::Backspace, "Backspace", "Backspace", 0x08),
    (Key::Delete, "Delete", "Delete", 0x2e),
    (Key::Insert, "Insert", "Insert", 0x2d),
    (Key::LeftArrow, "ArrowLeft", "ArrowLeft", 0x25),
    (Key::UpArrow, "ArrowUp", "ArrowUp", 0x26),
    (Key::RightArrow, "ArrowRight", "ArrowRight", 0x27),
    (Key::DownArrow, "ArrowDown", "ArrowDown", 0x28),
    (Key::PageUp, "PageUp", "PageUp", 0x21),
    (Key::PageDown, "PageDown", "PageDown", 0x22),
    (Key::End, "End", "End", 0x23),
    (Key::Home, "Home", "Home", 0x24),
    (Key::Shift, "Shift", "ShiftLeft", 0x10),
    (Key::ShiftR, "Shift", "ShiftRight", 0x10),
    (Key::Control, "Control", "ControlLeft", 0x11),
    (Key::ControlR, "Control", "ControlRight", 0x11),
    (Key::Alt, "Alt", "AltLeft", 0x12),
    (Key::AltGr, "Alt", "AltRight", 0x12),
    (Key::CapsLock, "CapsLock", "CapsLock", 0x14),
    (Key::Pause, "Pause", "Pause", 0x13),
    (Key::F1, "F1", "F1", 0x70),
    (Key::F2, "F2", "F2", 0x71),
    (Key::F3, "F3", "F3", 0x72),
    (Key::F4, "F4", "F4", 0x73),
    (Key::F5, "F5", "F5", 0x74),
    (Key::F6, "F6", "F6", 0x75),
    (Key::F7, "F7", "F7", 0x76),
    (Key::F8, "F8", "F8", 0x77),
    (Key::F9, "F9", "F9", 0x78),
    (Key::F10, "F10", "F10", 0x79),
    (Key::F12, "F12", "F12", 0x7b),
];

/// 打标点的键：不按和按着 Shift 各是什么。
const MARKS: [(&str, &str, u16); 11] = [
    (";:", "Semicolon", 0xba),
    ("=+", "Equal", 0xbb),
    (",<", "Comma", 0xbc),
    ("-_", "Minus", 0xbd),
    (".>", "Period", 0xbe),
    ("/?", "Slash", 0xbf),
    ("`~", "Backquote", 0xc0),
    ("[{", "BracketLeft", 0xdb),
    ("\\|", "Backslash", 0xdc),
    ("]}", "BracketRight", 0xdd),
    ("'\"", "Quote", 0xde),
];

/// 网页里怎么说一个键：是什么、在哪儿、Windows 的键码。
type Named = (String, String, u16);

/// 界面说的一个键，换成网页里的说法。`at` 是它在键盘上的位置，知道的话照它说。
fn stroke(text: &str, at: Option<PhysicalKey>) -> Option<Named> {
    let (key, mut code, mut vk) = by_text(text)?;
    if let Some(PhysicalKey::Code(c)) = at {
        // 两边都照 W3C 的叫法。
        code = format!("{c:?}");
        // 小键盘上的数字和加减乘除，键码另有一套。
        const PAD: [(KeyCode, u16); 16] = [
            (KeyCode::Numpad0, 0x60),
            (KeyCode::Numpad1, 0x61),
            (KeyCode::Numpad2, 0x62),
            (KeyCode::Numpad3, 0x63),
            (KeyCode::Numpad4, 0x64),
            (KeyCode::Numpad5, 0x65),
            (KeyCode::Numpad6, 0x66),
            (KeyCode::Numpad7, 0x67),
            (KeyCode::Numpad8, 0x68),
            (KeyCode::Numpad9, 0x69),
            (KeyCode::NumpadMultiply, 0x6a),
            (KeyCode::NumpadAdd, 0x6b),
            (KeyCode::NumpadSubtract, 0x6d),
            (KeyCode::NumpadDecimal, 0x6e),
            (KeyCode::NumpadComma, 0x6e),
            (KeyCode::NumpadDivide, 0x6f),
        ];
        // 没开数字锁定时，按出来的是方向键这些。
        if key == text
            && let Some(p) = PAD.iter().find(|p| p.0 == c)
        {
            vk = p.1;
        }
    }
    Some((key.to_owned(), code, vk))
}

fn by_text(text: &str) -> Option<(&str, String, u16)> {
    let c = text.chars().next()?;
    if let Some(b) = BARE.iter().find(|b| char::from(b.0) == c) {
        return Some((b.1, b.2.into(), b.3));
    }
    // 俄文这些键盘上，照键的位置说。
    let plain = input::plain(text);
    let at = plain.chars().next()?;
    let upper = at.to_ascii_uppercase();
    if at == ' ' {
        return Some((text, "Space".into(), 0x20));
    }
    if upper.is_ascii_uppercase() {
        return Some((text, format!("Key{upper}"), upper as u16));
    }
    if let Some(n) = "0123456789".find(at).or_else(|| ")!@#$%^&*(".find(at)) {
        return Some((text, format!("Digit{n}"), 0x30 + n as u16));
    }
    let mark = MARKS.iter().find(|m| m.0.contains(at));
    let (code, vk) = mark.map_or(("", 0), |m| (m.1, m.2));
    (!c.is_control() && !('\u{e000}'..='\u{f8ff}').contains(&c)).then(|| (text, code.into(), vk))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_as_a_page_calls_them() {
        let of = |t: &str| stroke(t, None);
        let is = |k: &str, c: &str, v| Some((k.to_owned(), c.to_owned(), v));
        assert_eq!(of("a"), is("a", "KeyA", 0x41));
        assert_eq!(of("A"), is("A", "KeyA", 0x41));
        assert_eq!(of("7"), is("7", "Digit7", 0x37));
        assert_eq!(of("&"), is("&", "Digit7", 0x37));
        assert_eq!(of(" "), is(" ", "Space", 0x20));
        assert_eq!(of("?"), is("?", "Slash", 0xbf));
        let left = slint::SharedString::from(Key::LeftArrow);
        assert_eq!(of(&left), is("ArrowLeft", "ArrowLeft", 0x25));
        assert_eq!(of(&slint::SharedString::from(Key::Menu)), None);
        assert_eq!(of(""), None);
        let on = |t: &str, c| stroke(t, Some(PhysicalKey::Code(c)));
        assert_eq!(on("4", KeyCode::Numpad4), is("4", "Numpad4", 0x64));
        assert_eq!(
            on(&left, KeyCode::Numpad4),
            is("ArrowLeft", "Numpad4", 0x25)
        );
        let enter = slint::SharedString::from(Key::Return);
        assert_eq!(
            on(&enter, KeyCode::NumpadEnter),
            is("Enter", "NumpadEnter", 0x0d)
        );
    }

    #[test]
    fn a_key_is_let_go_where_it_was_pressed() {
        let down = |at: Option<KeyCode>, text: &str| Down {
            at: at.map(PhysicalKey::Code),
            text: text.into(),
            key: stroke(text, None).unwrap(),
        };
        let one = down(Some(KeyCode::Digit1), "1");
        // 按着的时候又按了 Shift，松开时说的是“!”。
        assert!(one.is(Some(PhysicalKey::Code(KeyCode::Digit1)), "!"));
        assert!(!one.is(Some(PhysicalKey::Code(KeyCode::Numpad1)), "1"));
        assert!(down(None, "a").is(None, "A"));
    }

    #[test]
    fn as_loud_as_the_rest() {
        assert_eq!(loud(0.5, false), 0.25);
        assert_eq!(loud(1.5, false), 1.5);
        assert_eq!(loud(0.8, true), 0.0);
    }
}
