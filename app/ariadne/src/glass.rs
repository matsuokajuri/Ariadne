//! 玻璃：控件、菜单和悬浮窗用的材质，把它底下的画面磨砂、弯折以后当作自己的底。
//!
//! 逐行照搬 liquid-glass（https://github.com/bilalgursen/liquid-glass，MIT，见
//! `licenses/liquid-glass.txt`），数值一个没改：
//!
//! - 样子：`lens.wgsl` 是它的玻璃，`knob.wgsl` 是滑块、开关、复选框上的那颗钮，`page.wgsl` 取画面、
//!   一级级缩小；[`draw`] 管每一步画什么、画在哪，[`pipes`] 在启动时就到后台编译着色器。
//! - 参数：[`view`]、[`surface`]、[`layer`]、[`makes`]。
//! - 怎么动：[`spring`]、[`press`]（按下、拖拽、光）、[`popup`]（打开面板）、[`tabs`]（分段选择）、
//!   [`knob`]，由 [`engine`] 一帧帧推着走。
//!
//! 界面里 `backdrop-blur` 写的不是模糊多少，而是这块玻璃的编号（`ui/glass.slint` 的 `Glass`）；
//! 画界面画到它时，渲染器把已经画好的交给 [`stage`]，那里取走一块，画完放回去。
//!
//! 这个文件管用哪种材质：看设置，看系统，再看显卡画得动哪种。

mod draw;
mod engine;
mod knob;
mod layer;
pub mod makes;
mod pipes;
mod popup;
mod press;
mod spring;
pub mod stage;
pub mod surface;
pub mod tabs;
pub mod view;

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use slint::wgpu_30::wgpu;

pub use pipes::prepare;
pub use stage::{Look, install, uninstall};
use stage::{Sort, Trial, pane};

/// 界面用哪种材质。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// 折射后面的内容
    Bends = 1,
    /// 只磨砂
    Frosted = 2,
    /// 不透
    Solid = 3,
}

impl Style {
    fn of(n: u8) -> Option<Style> {
        [Style::Bends, Style::Frosted, Style::Solid]
            .into_iter()
            .find(|s| *s as u8 == n)
    }
}

/// 设置里选过的，就照选的。没选过的看显卡；还没量过，先当作够用。
pub fn style() -> Style {
    let own = || match banned() {
        true => Some(Style::Solid),
        false => Style::of(OWN.load(Ordering::Relaxed)),
    };
    Style::of(crate::settings::now().panes)
        .or_else(own)
        .unwrap_or(Style::Bends)
}

/// 告诉界面，也告诉画玻璃的。
pub fn dress(p: &crate::P<'_>) {
    let style = style();
    p.set_liquid(style != Style::Solid);
    p.set_bends(style == Style::Bends);
}

/// 界面此刻的颜色，每次画以前取。
pub fn look(p: &crate::P<'_>) -> Look {
    let rgb = |c: slint::Color| [c.red(), c.green(), c.blue()].map(|v| f64::from(v) / 255.0);
    let dark = p.get_dark();
    Look {
        dark,
        bends: p.get_bends(),
        accent: rgb(p.get_accent()),
        // 云母的颜色跟着桌面走，这里只要个大概。
        page: match (p.get_glass(), dark) {
            (true, true) => [0.133, 0.125, 0.157],
            (true, false) => [0.925, 0.937, 0.965],
            (false, _) => rgb(p.get_surface()),
        },
    }
}

/// 寻常的一屏玻璃画一遍要多久：标题栏的几块、底下的控件和一个菜单，按这么大的窗口算。
///
/// 重复几次取最快的：显卡闲着的时候跑得慢，也可能正忙着别的。快过 `enough` 就不再量。
fn gauge(card: &Card, size: (u32, u32), scale: f32, bends: bool, enough: Duration) -> Duration {
    let (device, queue) = (&card.device, &card.queue);
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("ariadne glass gauge"),
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Bgra8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = texture.create_view(&Default::default());
    let (w, h) = (size.0 as f32, size.1 as f32);
    let r = 16.0 * scale;
    let at = |id, sort, [x, y, w, h]: [f32; 4]| pane(id, sort, [x, y, w, h], r, size);
    let bar = |id, x: f32, wide: f32| {
        let place = [x, 6.0 * scale, wide * scale, 32.0 * scale];
        at(id, Sort::Button, place)
    };
    let foot = [
        16.0 * scale,
        h - 68.0 * scale,
        w - 32.0 * scale,
        52.0 * scale,
    ];
    let bars = [
        bar(2, 8.0 * scale, 72.0),
        bar(4, 88.0 * scale, 260.0),
        bar(6, w - 560.0 * scale, 230.0),
        bar(8, w - 322.0 * scale, 176.0),
        bar(10, w - 138.0 * scale, 132.0),
        at(12, Sort::Button, foot),
    ];
    // 菜单盖在别的上面，要另画一次
    let menu = [w * 0.4, h * 0.3, 240.0 * scale, 400.0 * scale];
    let menu = [at(14, Sort::Sheet, menu)];
    let look = Look {
        bends,
        ..Look::default()
    };
    let mut trial = Trial::new(size, f64::from(scale), look);
    let mut best = Duration::MAX;
    let mut began = Instant::now();
    // 前几遍不算：要编译着色器，而且每块玻璃要到下一遍才知道旁边有谁，又会多用到几种
    const FIRST: usize = 3;
    for i in 0..FIRST + 7 {
        let now = Instant::now();
        queue.submit(trial.draw(device, queue, &view, &[&bars, &menu]));
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        if i < FIRST {
            began = Instant::now();
            continue;
        }
        best = best.min(now.elapsed());
        // 够快、明显太慢，或者量得太久了
        let slow = i > FIRST && best > enough * 3;
        if best <= enough || slow || began.elapsed() > Duration::from_millis(400) {
            break;
        }
    }
    best
}

/// 界面用的显卡。
struct Card {
    device: wgpu::Device,
    queue: wgpu::Queue,
    /// 哪一块、哪一版驱动，换了要重新量。
    id: String,
    /// 没有显卡，全靠处理器画。
    software: bool,
}

static CARD: OnceLock<Card> = OnceLock::new();
/// 设置里没选过的时候用哪种，[`Style`] 的数；0 是还不知道。
static OWN: AtomicU8 = AtomicU8::new(0);
/// 按多大的屏幕量的。
static SCREEN: Mutex<(u32, u32)> = Mutex::new((0, 0));
/// 量出来的，等界面来取。
static FOUND: AtomicU8 = AtomicU8::new(0);

/// 开好显卡之后调用一次。
pub fn meet(info: &wgpu::AdapterInfo, device: &wgpu::Device, queue: &wgpu::Queue) {
    let software = info.device_type == wgpu::DeviceType::Cpu;
    if software {
        OWN.store(Style::Solid as u8, Ordering::Relaxed);
    }
    let _ = CARD.set(Card {
        device: device.clone(),
        queue: queue.clone(),
        id: format!("{:x}-{:x} {}", info.vendor, info.device, info.driver),
        software,
    });
}

/// 上次在这块显卡上量过，先用当时的结果；换了屏幕的，等 [`weigh`] 重新量。
pub fn recall(saved: Option<(&str, u8)>) {
    let Some(card) = CARD.get().filter(|c| !c.software) else {
        return;
    };
    if let Some((_, style)) = saved.filter(|(k, _)| k.starts_with(&card.id)) {
        OWN.store(style, Ordering::Relaxed);
    }
}

/// 量的结果记在什么名下。
pub fn key((w, h): (u32, u32)) -> Option<String> {
    CARD.get().map(|c| format!("{} {w}x{h}", c.id))
}

/// 折射的一屏玻璃，至多用掉一帧（六十分之一秒）的四分之一，其余的留给内容。
const EASY: Duration = Duration::from_millis(4);
/// 只磨砂的放宽一些，再慢就干脆不透明。
const FAIR: Duration = Duration::from_millis(8);

fn judge(bends: Duration, frosted: impl FnOnce() -> Duration) -> Style {
    if bends <= EASY {
        Style::Bends
    } else if frosted() <= FAIR {
        Style::Frosted
    } else {
        Style::Solid
    }
}

/// 在后台量一量显卡，量完了叫 `wake`，结果用 [`found`] 取。
///
/// `saved` 是上次量的。够用的不再量；不够的每次启动都重新量，可能只是那时候正忙着别的。
pub fn weigh(
    saved: Option<(&str, u8)>,
    screen: (u32, u32),
    scale: f32,
    wake: impl FnOnce() + Send + 'static,
) {
    let Some(card) = CARD.get().filter(|c| !c.software) else {
        return;
    };
    let fine = saved == key(screen).as_deref().map(|k| (k, Style::Bends as u8));
    if crate::settings::now().panes != 0 || fine {
        return;
    }
    if let Ok(mut s) = SCREEN.lock() {
        *s = screen;
    }
    specular_thread::spawn("ariadne-gauge", move || {
        let time = |bends, enough| gauge(card, screen, scale, bends, enough);
        let mut bends = time(true, EASY);
        if bends > EASY {
            std::thread::sleep(Duration::from_secs(3));
            bends = bends.min(time(true, EASY));
        }
        let style = judge(bends, || time(false, FAIR));
        FOUND.store(style as u8, Ordering::Relaxed);
        wake();
    });
}

/// 新量出来的结果，只给一次。
pub fn found() -> Option<(String, Style)> {
    let style = Style::of(FOUND.swap(0, Ordering::Relaxed))?;
    OWN.store(style as u8, Ordering::Relaxed);
    let on = SCREEN.lock().map_or((0, 0), |s| *s);
    Some((key(on)?, style))
}

/// 当作量出来是这样，自动检查用。
#[cfg(feature = "script")]
pub fn pretend(style: u8) {
    FOUND.store(style, Ordering::Relaxed);
}

/// Windows 的“透明效果”关了。
pub fn banned() -> bool {
    let at = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
    cfg!(not(feature = "script")) && crate::shell::number(at, "EnableTransparency") == Some(0)
}

#[cfg(test)]
mod tests {
    use i_slint_renderer_femtovg::glass::Pane;

    use super::*;

    const SIZE: (u32, u32) = (480, 320);

    /// 一张有起伏的画面，在上面画好玻璃，读回来。显卡中途丢了就没有。
    fn drawn(
        card: &(wgpu::Device, wgpu::Queue),
        batches: &[&[Pane]],
        flat: bool,
    ) -> Option<Vec<[u8; 4]>> {
        drawn_on(card, batches, flat, None)
    }

    /// `layer` 是先画进这么大的图层，再盖上去，左上角放在哪儿。
    fn drawn_on(
        card: &(wgpu::Device, wgpu::Queue),
        batches: &[&[Pane]],
        flat: bool,
        layer: Option<[u32; 4]>,
    ) -> Option<Vec<[u8; 4]>> {
        let (device, queue) = card;
        let (w, h) = SIZE;
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Bgra8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let wave = |v: u32, by: f32| (128.0 + 100.0 * (v as f32 / by).sin()) as u8;
        let dots: Vec<u8> = (0..w * h)
            .flat_map(|i| match (i % w, i / w) {
                _ if flat => [90, 120, 150, 255],
                (x, y) => [wave(x, 23.0), wave(y, 31.0), wave(x + y, 47.0), 255],
            })
            .collect();
        let layout = wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(w * 4),
            rows_per_image: None,
        };
        queue.write_texture(texture.as_image_copy(), &dots, layout, texture.size());
        let view = texture.create_view(&Default::default());
        let look = Look {
            dark: false,
            page: [0.9, 0.9, 0.92],
            ..Look::default()
        };
        let mut trial = Trial::new(SIZE, 1.0, look);
        if let Some([left, top, wide, tall]) = layer {
            let onto = device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d {
                    width: wide,
                    height: tall,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::COPY_SRC
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let on = [&view, &onto.create_view(&Default::default())];
            queue.submit(
                batches
                    .iter()
                    .filter_map(|b| trial.lay(device, queue, on, b)),
            );
            let laid = crate::gpu::read_back(device, queue, &onto)?;
            let mut all: Vec<[u8; 4]> = dots.chunks(4).map(|c| [c[0], c[1], c[2], c[3]]).collect();
            for (i, c) in laid.chunks(4).enumerate() {
                let (x, y) = (i as u32 % wide, tall - 1 - i as u32 / wide);
                let under = &mut all[((top + y) * w + left + x) as usize];
                let rest = 1.0 - f32::from(c[3]) / 255.0;
                for (k, v) in [c[2], c[1], c[0]].into_iter().enumerate() {
                    under[k] = (f32::from(v) + f32::from(under[k]) * rest).round() as u8;
                }
            }
            return Some(all);
        }
        // 第一遍还不知道旁边有谁
        queue.submit(trial.draw(device, queue, &view, batches));
        queue.write_texture(texture.as_image_copy(), &dots, layout, texture.size());
        queue.submit(trial.draw(device, queue, &view, batches));
        let bytes = crate::gpu::read_back(device, queue, &texture)?;
        let dots = bytes.chunks(4).map(|c| [c[0], c[1], c[2], c[3]]);
        Some(dots.collect())
    }

    fn at(id: u32, sort: Sort, place: [f32; 4]) -> Pane {
        pane(id, sort, place, 16.0, SIZE)
    }

    #[test]
    fn panes_drawn_together_look_like_panes_drawn_one_by_one() {
        let Some(card) = crate::gpu::soft() else {
            return;
        };
        let panes = [
            at(2, Sort::Button, [12.0, 8.0, 72.0, 32.0]),
            at(4, Sort::Button, [140.0, 8.0, 160.0, 32.0]),
            at(6, Sort::Card, [20.0, 120.0, 180.0, 160.0]),
            at(8, Sort::Sheet, [260.0, 110.0, 180.0, 160.0]),
        ];
        let one = panes.each_ref().map(std::slice::from_ref);
        let (Some(together), Some(apart), Some(bare)) = (
            drawn(&card, &[&panes], false),
            drawn(&card, &one, false),
            drawn(&card, &[], false),
        ) else {
            return;
        };
        let off = |a: &[[u8; 4]], b: &[[u8; 4]]| {
            let far = |(a, b): &(&[u8; 4], &[u8; 4])| (0..4).any(|i| a[i].abs_diff(b[i]) > 6);
            a.iter().zip(b).filter(far).count()
        };
        // 挨着的两块之间，影子和映的颜色差一点点
        assert!(off(&together, &apart) < 60, "{}", off(&together, &apart));
        assert!(off(&together, &bare) > 20_000);
    }

    #[test]
    fn glass_in_a_layer_looks_like_glass_on_the_window() {
        let Some(card) = crate::gpu::soft() else {
            return;
        };
        let place = [180.0, 100.0, 160.0, 90.0];
        for sort in [Sort::Card, Sort::Button] {
            let there = at(2, sort, place);
            let layer = [100, 40, 320, 240];
            let by = [layer[0] as f32, layer[1] as f32];
            let inside = Pane {
                place: [place[0] - by[0], place[1] - by[1], place[2], place[3]],
                clip: [0.0, 0.0, 320.0, 240.0],
                layer: Some(by),
                ..there
            };
            let (Some(on_window), Some(in_layer), Some(bare)) = (
                drawn(&card, &[&[there]], false),
                drawn_on(&card, &[&[inside]], false, Some(layer)),
                drawn(&card, &[], false),
            ) else {
                return;
            };
            let off = |a: &[[u8; 4]], b: &[[u8; 4]]| {
                let far = |(a, b): &(&[u8; 4], &[u8; 4])| (0..3).any(|i| a[i].abs_diff(b[i]) > 2);
                a.iter().zip(b).filter(far).count()
            };
            assert!(off(&on_window, &bare) > 5_000, "{sort:?}");
            let wrong = off(&in_layer, &on_window);
            // 差得最多的几处：在哪，差多少
            let mut worst: Vec<(u8, usize, usize)> = in_layer
                .iter()
                .zip(&on_window)
                .enumerate()
                .map(|(i, (a, b))| {
                    let far = (0..3).map(|k| a[k].abs_diff(b[k])).max().unwrap_or(0);
                    (far, i % SIZE.0 as usize, i / SIZE.0 as usize)
                })
                .collect();
            worst.sort_unstable_by(|a, b| b.cmp(a));
            worst.truncate(12);
            assert!(wrong < 30, "{sort:?} {wrong} {worst:?}");
        }
    }

    #[test]
    fn glass_over_one_colour_is_even_and_leaves_the_rest_alone() {
        let Some(card) = crate::gpu::soft() else {
            return;
        };
        let pane = at(2, Sort::Card, [120.0, 80.0, 200.0, 140.0]);
        let (Some(bare), Some(got)) = (drawn(&card, &[], true), drawn(&card, &[&[pane]], true))
        else {
            return;
        };
        let bare = bare[0];
        let dot = |x: u32, y: u32| got[(y * SIZE.0 + x) as usize];
        let inside = dot(220, 150);
        assert_ne!(inside, bare);
        for (x, y) in [(150, 110), (290, 110), (150, 190), (290, 190)] {
            assert!((0..4).all(|i| dot(x, y)[i].abs_diff(inside[i]) <= 1));
        }
        for (x, y) in [(0, 0), (479, 0), (0, 319), (479, 319), (60, 150)] {
            assert_eq!(dot(x, y), bare, "{x},{y}");
        }
        // 底下贴着边的地方有影子
        assert!(dot(220, 226)[1] < bare[1]);
    }

    /// 软件显卡上折射和只磨砂各要多久：cargo test how_long -- --ignored --nocapture
    #[test]
    #[ignore = "只是量一量"]
    fn how_long() {
        let Some((device, queue)) = crate::gpu::soft() else {
            return;
        };
        let card = Card {
            device,
            queue,
            id: String::new(),
            software: true,
        };
        for bends in [true, false] {
            let took = gauge(&card, (1770, 1170), 1.5, bends, Duration::ZERO);
            println!("bends={bends} {took:?}");
        }
    }

    #[test]
    fn slow_cards_get_plainer_glass() {
        let ms = Duration::from_millis;
        assert_eq!(judge(ms(1), || panic!("不用再量")), Style::Bends);
        assert_eq!(judge(ms(4), || panic!("不用再量")), Style::Bends);
        assert_eq!(judge(ms(6), || ms(5)), Style::Frosted);
        assert_eq!(judge(ms(40), || ms(30)), Style::Solid);
    }
}
