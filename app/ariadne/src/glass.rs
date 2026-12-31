//! 玻璃：控件、菜单和悬浮窗用的材质，把它底下的画面磨砂、弯折以后当作自己的底。
//!
//! 界面里 `backdrop-blur` 写的不是模糊多少，而是哪一种玻璃（`parts.slint` 的 `Glass`）；
//! 画界面画到它时，渲染器把已经画好的交过来，这里取走那一块，画完放回去。算法在 `glass.wgsl`。

use std::cell::Cell;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use i_slint_renderer_femtovg::glass::{self, Pane};
use slint::wgpu_30::wgpu;

/// 小图是大图的几分之一：要折射的细一些；只磨砂的粗一倍，显卡要算的少得多，看不出差别。
const FINER: u32 = 4;
const COARSER: u32 = 8;
/// 周围多远的颜色会映到边上来、按下的光漏出去多远，逻辑像素。
const AROUND: f32 = 60.0;
/// 磨砂的标准差，逻辑像素。都一样，几块才能一起磨。
const FROST: f32 = 10.0;
/// 贴图按这个数的倍数开，拖动窗口边的时候不用一直重开。
const STEP: u32 = 256;

/// 界面此刻的颜色，每次画以前由 `main.rs` 给。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    pub dark: bool,
    /// 折射，还是只磨砂。
    pub bends: bool,
    pub accent: [f32; 3],
}

impl Look {
    pub fn of(p: &crate::P<'_>) -> Look {
        let a = p.get_accent();
        Look {
            dark: p.get_dark(),
            bends: p.get_bends(),
            accent: [a.red(), a.green(), a.blue()].map(|v| f32::from(v) / 255.0),
        }
    }
}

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

thread_local! {
    static LOOK: Cell<Look> = const {
        Cell::new(Look { dark: true, bends: true, accent: [0.2, 0.5, 1.0] })
    };
}

pub fn wear(look: Look) {
    LOOK.set(look);
}

pub fn install() {
    glass::set(Some(Box::new(Glazier::default())));
}

/// 退出前叫，和 `shine::uninstall` 一样的原因。
pub fn uninstall() {
    glass::set(None);
}

/// 哪一种玻璃。
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    /// 按钮和工具：透明的，边上弯得深
    Control,
    /// 菜单、提示、面板：上面有字，磨砂、染得浓一些
    Sheet,
    /// 透明的镜片：滑块、选中的标记动着的时候
    Lens,
    /// 染了强调色
    Accent,
    /// 设置：一整块，后面只剩颜色
    Dialog,
    /// 只把底下的磨砂：菜单里的字刚出来的时候
    Veil,
}

/// 镜片原来是什么，尺寸和弯折照它的来。
#[derive(Clone, Copy, Debug, PartialEq)]
enum Was {
    /// 几选一里选中的那一块
    Slot,
    /// 进度条、音量的滑块
    Thumb,
    /// 开关的圆点
    Knob,
}

/// `backdrop-blur` 和多出来的三个圆角里写的数拆开，见 `parts.slint` 的 `Glass`。
struct Told {
    kind: Kind,
    /// 不管主题，一律深色。
    over: bool,
    /// 按着多少；镜片是鼓起来多少，会冲过头一点。
    lit: f32,
    /// 从哪儿亮起：横着、竖着各走了几分之几。
    spot: [f32; 2],
    /// 底下亮起来多少、多远（逻辑像素）。
    glow: [f32; 2],
    /// 各种玻璃自己的一个数：按钮是底下有多少字；菜单是还有几分像按钮；镜片是盖着几分本色，
    /// 每多 2 换一种；只磨砂的是磨多少。
    own: f32,
}

fn told(v: f32, more: [f32; 3]) -> Told {
    let v = v.round() as u32;
    let part = |by: u32| (v >> by & 63) as f32 / 63.0;
    let kind = match v >> 19 {
        2 => Kind::Sheet,
        3 => Kind::Lens,
        4 => Kind::Accent,
        5 => Kind::Dialog,
        6 => Kind::Veil,
        _ => Kind::Control,
    };
    Told {
        kind,
        over: v >> 18 & 1 == 1,
        lit: part(12) * if kind == Kind::Lens { 1.25 } else { 1.0 },
        spot: [part(6), part(0)],
        glow: [more[0], more[1]],
        own: more[2],
    }
}

/// 和 `glass.wgsl` 里的 `U` 一样。
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    place: [f32; 4],
    radius: [f32; 4],
    room: [f32; 4],
    tint: [f32; 4],
    base: [f32; 4],
    tone: [f32; 4],
    frame: [f32; 4],
    shade: [f32; 4],
    optic: [f32; 4],
    bend: [f32; 4],
    light: [f32; 4],
    cast: [f32; 4],
    frost: [f32; 4],
    press: [f32; 4],
    glow: [f32; 4],
    blur: [f32; 4],
    onto: [f32; 4],
    less: [f32; 4],
    whole: [f32; 4],
}

/// 一块玻璃怎么画：给着色器的数、磨砂多少（逻辑像素，0 是不用磨）、影子和漏出来的光伸出去多远、
/// 离边多远就只剩磨砂和染色了（没有这样一块的是 `None`）。
struct Made {
    u: Uniforms,
    frost: f32,
    reach: f32,
    calm: Option<f32>,
}

/// 从 `a` 到 `b` 走了 `k`。
fn mix<const N: usize>(a: [f32; N], b: [f32; N], k: f32) -> [f32; N] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * k)
}

/// 一片玻璃的样子，长度以“单位”计：最窄的一边是 120 个单位。
#[derive(Clone, Copy)]
struct Face {
    /// 斜面多宽、弯折的一圈多宽、最多弯多远
    optic: [f32; 3],
    /// 往里弯得多快、颜色分开几分之几、中间放大多少、染的颜色到了边上淡多少
    bend: [f32; 4],
    /// 光：边上一条、里面的暗、上面的反光、底下聚起来的
    light: [f32; 4],
    /// 影子：多浓、多软、往下多远
    cast: [f32; 3],
    /// 磨砂的占几分之几、饱和度、映多少周围的颜色
    frost: [f32; 3],
    tint: [f32; 4],
    /// 板子的边：一条光、里面一片光、外面一圈暗线、周围的颜色映上来多少
    frame: [f32; 4],
    /// 板子的影子：往下多远、多软、多浓
    shade: [f32; 3],
}

impl Face {
    /// 透明的玻璃，按着 `p`。
    fn clear(p: f32, tint: [f32; 4]) -> Face {
        let [bevel, refract] = mix([50.4, 44.0], [62.0, 37.0], p);
        Face {
            optic: [bevel, bevel * 0.35, refract],
            bend: [1.6, 0.042, 0.0, 0.0],
            light: [0.55, 0.1, 0.3, 0.08],
            cast: mix([0.066, 20.4, 11.0], [0.12, 34.0, 22.0], p),
            frost: [0.0, 1.0, 1.0],
            tint,
            frame: [0.0; 4],
            shade: [0.0, 1.0, 0.0],
        }
    }

    /// 浮在上面的板子，`round` 是圆角有几个单位。
    fn sheet(dark: bool, round: f32, tint: [f32; 4], shade: [f32; 3]) -> Face {
        Face {
            optic: [50.4f32.min(round * 1.2), 12.35, 44.0],
            bend: [12.0, 0.042, 0.0, 0.0],
            light: [0.0; 4],
            cast: [0.0, 1.0, 0.0],
            frost: [0.89, 1.5, 0.0],
            tint,
            frame: if dark {
                [0.275, 0.0825, 0.7, 1.0]
            } else {
                [0.198, 0.099, 0.45, 1.0]
            },
            shade,
        }
    }

    /// 镜片，鼓起来 `p`，盖着 `cover` 的本色。
    fn lens(was: Was, p: f32, cover: f32) -> Face {
        // 斜面多宽、弯多远：平着的时候和鼓起来的时候；放大多少；影子多软、往下多远
        let (flat, full, large, soft, down) = match was {
            Was::Slot => ([33.6, 5.4], [55.8, 33.3], 0.12, 30.6, 19.8),
            Was::Thumb => ([28.6, 6.0], [62.0, 37.0], 0.0, 34.0, 22.0),
            Was::Knob => ([21.4, 4.0], [40.8, 26.0], 0.0, 22.4, 14.5),
        };
        let [bevel, refract] = mix(flat, full, p);
        let clear = 1.0 - cover;
        Face {
            optic: [bevel, bevel * 0.35, refract * (0.06 + 0.94 * p)],
            bend: [1.6, 0.042 * p, large * p, 0.0],
            light: [0.55, 0.1, 0.3, 0.08].map(|v| v * p),
            cast: mix([0.066, soft * 0.6, down * 0.5], [0.12, soft, down], p)
                .map(|v| v * clear.max(0.001)),
            frost: [0.0, 1.0, 0.0],
            tint: [1.0, 1.0, 1.0, cover],
            frame: [0.0; 4],
            shade: [0.0, 1.0, 0.0],
        }
    }

    fn toward(self, to: Face, k: f32) -> Face {
        Face {
            optic: mix(self.optic, to.optic, k),
            bend: mix(self.bend, to.bend, k),
            light: mix(self.light, to.light, k),
            cast: mix(self.cast, to.cast, k),
            frost: mix(self.frost, to.frost, k),
            tint: mix(self.tint, to.tint, k),
            frame: mix(self.frame, to.frame, k),
            shade: mix(self.shade, to.shade, k),
        }
    }
}

fn made(pane: &Pane, look: Look) -> Made {
    let Told {
        kind,
        over,
        lit,
        spot,
        glow,
        own,
    } = told(pane.kind, pane.more);
    let dark = look.dark || over;
    let unit = pane.scale.max(0.1);
    let [x, y, w, h] = pane.place;
    let short = (w.min(h) / unit).max(1.0);
    let p = lit.clamp(0.0, 1.0);
    // 一个单位有几个逻辑像素
    let mut s = short / 120.0;
    let round = pane.radius.min(w.min(h) / 2.0) / unit / s;
    // 染的是周围的颜色，只染一点，后面的看得清；压在画面上的染得多些，亮的画面上字才看得清
    let mut clear = Face::clear(
        p,
        if dark {
            [0.067, 0.07, 0.078, if over { 0.54 } else { 0.42 }]
        } else {
            [1.0, 1.0, 1.0, 0.5]
        },
    );
    if !dark {
        // 白底上斜面的暗部显得脏，收着点
        clear.light[1] *= 0.45;
        clear.light[2] *= 0.4;
    }
    let mut face = match kind {
        Kind::Control => {
            // 底下是字的时候盖得浓一些，上面的才看得清
            let busy = Face {
                tint: [clear.tint[0], clear.tint[1], clear.tint[2], 0.82],
                frost: [0.85, 1.0, 0.4],
                ..clear
            };
            clear.toward(busy, own.clamp(0.0, 1.0))
        }
        Kind::Accent => {
            let [r, g, b] = look.accent;
            Face {
                bend: [1.6, 0.0, 0.0, 0.2],
                frost: [0.0, 1.0, 0.0],
                ..Face::clear(p, [r, g, b, 1.0])
            }
        }
        Kind::Sheet => {
            let (tint, shade) = if dark {
                ([0.2, 0.2, 0.205, 0.74], [10.0, 20.0, 0.36])
            } else {
                ([1.0, 1.0, 1.0, 0.66], [8.0, 20.0, 0.15])
            };
            Face::sheet(dark, round, tint, shade).toward(clear, own.clamp(0.0, 1.0))
        }
        Kind::Dialog => {
            let (tint, shade) = if dark {
                ([0.15, 0.15, 0.16, 0.78], [16.0, 30.0, 0.46])
            } else {
                ([0.97, 0.965, 0.955, 0.74], [14.0, 30.0, 0.2])
            };
            Face::sheet(dark, round, tint, shade)
        }
        Kind::Lens => {
            let was = match own as u32 / 2 {
                0 => Was::Slot,
                1 => Was::Thumb,
                _ => Was::Knob,
            };
            // 它自己的一个单位：平着的时候多高，鼓起来多高
            s = short
                / match was {
                    Was::Slot => 80.0 * (1.0 + 0.35 * lit),
                    Was::Thumb => 68.0 + 52.0 * lit,
                    Was::Knob => 51.0 + 28.0 * lit,
                };
            Face::lens(was, p, (own % 2.0).clamp(0.0, 1.0))
        }
        Kind::Veil => Face {
            light: [0.0; 4],
            cast: [0.0, 1.0, 0.0],
            optic: [1.0, 1.0, 0.0],
            bend: [1.0, 0.0, 0.0, 0.0],
            frost: [(own / 2.0).clamp(0.0, 1.0), 1.0, 0.0],
            tint: [0.0; 4],
            ..clear
        },
    };
    let mut tone = [0.0; 4];
    if !look.bends && !matches!(kind, Kind::Lens | Kind::Veil) {
        // 普通的毛玻璃：不弯，边上也不映周围的颜色
        face.optic[2] = 0.0;
        face.bend = [1.0, 0.0, 0.0, 0.0];
        face.frost = [1.0, 1.0, 0.0];
        face.frame[3] = 0.0;
        match kind {
            Kind::Control => {
                tone = if dark {
                    [0.1176, 0.62, 0.34, 1.3]
                } else {
                    [0.502, 0.55, 0.06, 1.2]
                };
                face.tint = [0.0; 4];
            }
            Kind::Sheet | Kind::Dialog => face.frost[1] = 1.5,
            _ => {}
        }
    }
    // 云母的颜色跟着桌面走，这里只要个大概：透出来的那部分按它调色，真正的颜色由系统垫。
    let base = if dark {
        [0.133, 0.125, 0.157]
    } else {
        [0.925, 0.937, 0.965]
    };
    let halo = match kind {
        Kind::Sheet => 0.35,
        _ => 0.0,
    };
    // 软的光：从按的地方一直到这么远
    let side = (w.max(h) / unit * 0.9).clamp(36.0, 180.0);
    let white = match kind {
        Kind::Veil => 0.0,
        Kind::Lens if own < 1.0 => 0.0,
        _ => p * if dark { 0.16 } else { 0.3 },
    };
    let k = s * unit;
    let [bevel, band, refract] = face.optic.map(|v| v * k);
    let [amount, soft, down] = [face.cast[0], face.cast[1] * k, face.cast[2] * k];
    let frosted = face.frost[0] > 0.0 || face.frost[2] > 0.0 || face.frame[3] > 0.0;
    let fall = face.shade[0] + face.shade[1] * 2.5;
    let spill = if glow[0] * halo > 0.0 { AROUND } else { 0.0 };
    let edge = (18.0 * unit).max(band * 0.55);
    // 圆角里面：离两边都这么远，离圆角才有 `edge` 那么远
    let inset =
        edge.max(pane.radius * 1.06 - (pane.radius - edge) * std::f32::consts::FRAC_1_SQRT_2);
    Made {
        u: Uniforms {
            place: pane.place,
            radius: [
                pane.radius,
                // 板子的圆角慢慢弯进直边
                f32::from(u8::from(matches!(kind, Kind::Sheet | Kind::Dialog))),
                0.0,
                0.0,
            ],
            tint: face.tint,
            base: [base[0], base[1], base[2], unit],
            tone,
            frame: face.frame,
            shade: [
                face.shade[0],
                face.shade[1],
                face.shade[2],
                pane.opacity.clamp(0.0, 1.0),
            ],
            optic: [k, bevel.max(1.0), band.max(1.0), refract],
            bend: face.bend,
            light: face.light,
            cast: [amount, soft, down, 0.0],
            frost: [
                face.frost[0],
                face.frost[1],
                face.frost[2],
                (short * 0.55).clamp(24.0, AROUND) * unit,
            ],
            press: [x + w * spot[0], y + h * spot[1], side * unit, white],
            glow: [
                glow[1].max(1.0) * unit,
                glow[0],
                halo,
                if dark { 0.62 } else { 1.0 },
            ],
            ..Default::default()
        },
        frost: match kind {
            Kind::Veil => own,
            _ if frosted => FROST,
            _ => 0.0,
        },
        reach: fall.max((soft * 1.5 + down * 1.6) / unit).max(spill),
        calm: (face.light[0] <= 0.0 && face.frost[0] > 0.0).then_some(inset),
    }
}

/// 一块长方形，像素：左、上、右、下。
type Room = [u32; 4];

/// 往四边放宽，收在 `most` 里；什么也不剩就是 `None`。
fn grown(p: [f32; 4], by: f32, most: [f32; 4]) -> Option<Room> {
    let l = (p[0] - by).max(most[0]).max(0.0).floor();
    let t = (p[1] - by).max(most[1]).max(0.0).floor();
    let r = (p[0] + p[2] + by).min(most[2]).ceil();
    let b = (p[1] + p[3] + by).min(most[3]).ceil();
    (r > l && b > t).then_some([l as u32, t as u32, r as u32, b as u32])
}

#[derive(Default)]
struct Glazier {
    tools: Option<Tools>,
}

struct Tools {
    module: wgpu::ShaderModule,
    bind: wgpu::BindGroupLayout,
    layout: wgpu::PipelineLayout,
    sampler: wgpu::Sampler,
    /// 每一步要的数，一帧里依次往后放：整帧一起提交，不能写在同一处。
    uniforms: wgpu::Buffer,
    /// 用到第几格了。
    used: usize,
    take: Vec<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
    shrink: wgpu::RenderPipeline,
    smear: wgpu::RenderPipeline,
    /// 画到这种格式上：影子、带边的、离边远的中间。
    draw: Vec<(wgpu::TextureFormat, [wgpu::RenderPipeline; 3])>,
    kept: Option<Kept>,
}

/// 取来的画面和两张小图，几块玻璃轮流用。
struct Kept {
    size: (u32, u32),
    format: wgpu::TextureFormat,
    whole: wgpu::TextureView,
    /// 缩小、横着抹、竖着抹、画上去，各要读什么。
    binds: [wgpu::BindGroup; 4],
    small: [wgpu::TextureView; 2],
}

/// 着色器每次读的数要从这个字节数的倍数开始。
const SLOT: usize = 512;
/// 一共放得下几格。一块玻璃用一格，一块取来的画面用三格，一帧实际上用不到一百。
const SLOTS: usize = 512;

/// 小图用浮点：深色里 8 位会看出一圈圈的色阶。
const FINE: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

impl glass::Glass for Glazier {
    fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &wgpu::TextureView,
        panes: &[Pane],
    ) -> Option<wgpu::CommandBuffer> {
        let needs = if panes.first()?.upside_down {
            wgpu::TextureUsages::TEXTURE_BINDING
        } else {
            wgpu::TextureUsages::COPY_SRC
        };
        if !target.texture().usage().contains(needs) {
            return None;
        }
        let tools = self.tools.get_or_insert_with(|| Tools::new(device));
        tools.draw(device, queue, target, panes, LOOK.get())
    }
}

fn pipe(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
    entry: &str,
    target: wgpu::ColorTargetState,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("ariadne glass"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            targets: &[Some(target)],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// 画一块：读什么、用第几格的数、怎么算、画在哪儿。
struct Step<'a> {
    bind: &'a wgpu::BindGroup,
    slot: usize,
    pipe: &'a wgpu::RenderPipeline,
    room: Room,
}

/// 只在说的地方画，别处照旧。
fn pass(enc: &mut wgpu::CommandEncoder, to: &wgpu::TextureView, steps: &[Step<'_>]) {
    let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("ariadne glass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: to,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Load,
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    });
    for s in steps {
        let [l, t, r, b] = s.room;
        if r > l && b > t {
            pass.set_bind_group(0, s.bind, &[(s.slot * SLOT) as u32]);
            pass.set_scissor_rect(l, t, r - l, b - t);
            pass.set_pipeline(s.pipe);
            pass.draw(0..3, 0..1);
        }
    }
}

/// 要画的一块玻璃。
struct Piece {
    made: Made,
    /// 画在哪儿：连影子，和玻璃自己。
    onto: Room,
    body: Room,
    /// 中间不用管边的一块。
    middle: Option<Room>,
    /// 要取多大一块画面。
    room: Room,
}

/// 从窗口里取来的一块画面，挨得近的几块玻璃共用，只磨砂一次。
struct Patch {
    room: Room,
    pieces: Vec<Piece>,
}

fn area([l, t, r, b]: Room) -> u64 {
    u64::from(r - l) * u64::from(b - t)
}

fn close(a: Room, b: Room) -> bool {
    // 小图上的一个点是大图上好几个，要隔开一些
    let gap = 2 * COARSER;
    a[0] < b[2] + gap && b[0] < a[2] + gap && a[1] < b[3] + gap && b[1] < a[3] + gap
}

fn both(a: Room, b: Room) -> Room {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

/// 这一轮能一起画的几块画面，和留到下一轮的玻璃。
///
/// 磨砂得一样，取的画面不重叠。重叠的并成一块；并起来大得多的（一横一竖）不值得，下一轮再画。
fn grouped(pieces: Vec<Piece>) -> (Vec<Patch>, Vec<Piece>) {
    let mut patches: Vec<Patch> = Vec::new();
    let mut later = Vec::new();
    let mut frost = None;
    for p in pieces {
        if *frost.get_or_insert(p.made.frost) != p.made.frost {
            later.push(p);
            continue;
        }
        let near = patches.iter().position(|a| close(a.room, p.room));
        let Some(i) = near else {
            patches.push(Patch {
                room: p.room,
                pieces: vec![p],
            });
            continue;
        };
        let room = both(patches[i].room, p.room);
        let large = area(room) * 2 > (area(patches[i].room) + area(p.room)) * 3;
        let clear = |(j, a): (usize, &Patch)| j == i || !close(a.room, room);
        if large || !patches.iter().enumerate().all(clear) {
            later.push(p);
        } else {
            patches[i].room = room;
            patches[i].pieces.push(p);
        }
    }
    (patches, later)
}

/// `all` 里挖掉 `hole`，剩下上、下、左、右四块。
fn around(all: Room, hole: Room) -> [Room; 4] {
    let [l, t, r, b] = all;
    let [hl, ht, hr, hb] = hole;
    [
        [l, t, r, ht],
        [l, hb, r, b],
        [l, ht, hl, hb],
        [hr, ht, r, hb],
    ]
}

impl Tools {
    fn new(device: &wgpu::Device) -> Tools {
        let texture = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let bind = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ariadne glass"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: None,
                    },
                    count: None,
                },
                texture(1),
                texture(2),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ariadne glass"),
            bind_group_layouts: &[Some(&bind)],
            immediate_size: 0,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ariadne glass"),
            source: wgpu::ShaderSource::Wgsl(include_str!("glass.wgsl").into()),
        });
        Tools {
            shrink: pipe(device, &layout, &module, "shrink", FINE.into()),
            smear: pipe(device, &layout, &module, "smear", FINE.into()),
            draw: Vec::new(),
            take: Vec::new(),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            uniforms: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("ariadne glass"),
                size: (SLOT * SLOTS) as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            used: 0,
            kept: None,
            module,
            bind,
            layout,
        }
    }

    /// 放得下整个窗口的贴图，格式和窗口的一样。
    fn keep(&mut self, device: &wgpu::Device, size: (u32, u32), format: wgpu::TextureFormat) {
        let size = (size.0.next_multiple_of(STEP), size.1.next_multiple_of(STEP));
        if self
            .kept
            .as_ref()
            .is_some_and(|k| k.size == size && k.format == format)
        {
            return;
        }
        self.kept = None;
        let texture = |(width, height), format, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("ariadne glass"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | usage,
                view_formats: &[],
            })
        };
        let whole = texture(
            size,
            format,
            wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::RENDER_ATTACHMENT,
        );
        let less = (size.0 / FINER, size.1 / FINER);
        let small = [(); 2].map(|()| {
            texture(less, FINE, wgpu::TextureUsages::RENDER_ATTACHMENT)
                .create_view(&Default::default())
        });
        let view = whole.create_view(&Default::default());
        // 正画着的那张不能同时读，所以没用到的一格放大图。
        let binds = [
            self.reads(device, &view, &view),
            self.reads(device, &small[0], &view),
            self.reads(device, &small[1], &view),
            self.reads(device, &view, &small[0]),
        ];
        self.kept = Some(Kept {
            size,
            format,
            whole: view,
            binds,
            small,
        });
    }

    /// 一步要读的东西。
    fn reads(
        &self,
        device: &wgpu::Device,
        from: &wgpu::TextureView,
        soft: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ariadne glass"),
            layout: &self.bind,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &self.uniforms,
                        offset: 0,
                        size: wgpu::BufferSize::new(size_of::<Uniforms>() as u64),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(from),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(soft),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        })
    }

    /// 画到这种格式上要用的。
    fn ready(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat, layer: bool) {
        let of = |entry, blend| {
            let target = wgpu::ColorTargetState {
                format,
                blend,
                write_mask: wgpu::ColorWrites::ALL,
            };
            pipe(device, &self.layout, &self.module, entry, target)
        };
        if !self.draw.iter().any(|(f, _)| *f == format) {
            let over = Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
            let all = [of("shade", over), of("fs", None), of("inner", None)];
            self.draw.push((format, all));
        }
        if layer && !self.take.iter().any(|(f, _)| *f == format) {
            let p = of("take", None);
            self.take.push((format, p));
        }
    }

    /// 这几块互相不重叠。
    fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &wgpu::TextureView,
        panes: &[Pane],
        look: Look,
    ) -> Option<wgpu::CommandBuffer> {
        let from = target.texture();
        let (w, h) = (from.width(), from.height());
        let layer = panes.first()?.upside_down;
        self.keep(device, (w, h), from.format());
        self.ready(device, from.format(), layer);
        let mut left: Vec<Piece> = panes
            .iter()
            .filter_map(|p| piece(p, look, [0.0, 0.0, w as f32, h as f32]))
            .collect();
        let mut enc = device.create_command_encoder(&Default::default());
        while !left.is_empty() {
            let (patches, later) = grouped(left);
            self.round(device, queue, &mut enc, target, layer, &patches, look)?;
            left = later;
        }
        Some(enc.finish())
    }

    /// 画一轮：取画面、磨砂、投影子、画玻璃，每一步几块一起。
    #[allow(clippy::too_many_arguments, reason = "只在一处用")]
    fn round(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        layer: bool,
        patches: &[Patch],
        look: Look,
    ) -> Option<()> {
        let from = target.texture();
        let (h, format) = (from.height(), from.format());
        let kept = self.kept.as_ref()?;
        let (_, [shade, edge, inner]) = self.draw.iter().find(|(f, _)| *f == format)?;
        let less = if look.bends { FINER } else { COARSER };

        // 每块画面三格：缩小、横着抹、竖着抹；每块玻璃一格
        let need: usize = patches.iter().map(|a| 3 + a.pieces.len()).sum();
        if need > SLOTS {
            return None;
        }
        if self.used + need > SLOTS {
            self.used = 0;
        }
        let first = self.used;
        self.used += need;
        let mut numbers = vec![0; need * SLOT];
        let mut slot = first;
        let mut put = |u: &Uniforms| {
            let at = (slot - first) * SLOT;
            numbers[at..at + size_of::<Uniforms>()].copy_from_slice(bytemuck::bytes_of(u));
            slot += 1;
            slot - 1
        };

        let take = self.take.iter().find(|(f, _)| layer && *f == format);
        let whole = take.map(|_| self.reads(device, target, target));
        let flip = |[l, t, r, b]: Room| {
            if layer {
                [l, h - b, r, h - t]
            } else {
                [l, t, r, b]
            }
        };
        let mut taken = Vec::new();
        let mut blurs = [const { Vec::new() }; 3];
        let (mut shades, mut bodies) = (Vec::new(), Vec::new());
        for a in patches {
            let (w1, h1) = (1.0 / kept.size.0 as f32, 1.0 / kept.size.1 as f32);
            let k = FINER as f32;
            let common = |made: &Made| {
                let mut u = made.u;
                u.onto[0] = h as f32;
                u.onto[1] = f32::from(u8::from(layer));
                u.room = a.room.map(|v| v as f32);
                u.less[0] = less as f32;
                u.whole = [w1, h1, w1 * k, h1 * k];
                u
            };
            let frost = a.pieces[0].made.frost;
            let mut u = common(&a.pieces[0].made);
            let spread = (frost * u.base[3] / u.less[0]).max(0.6);
            let [l, t, r, b] = a.room;
            let small = [l / less, t / less, r.div_ceil(less), b.div_ceil(less)];
            let ways = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
            for (i, [x, y]) in ways.into_iter().enumerate() {
                u.blur = [x, y, spread, (spread * 2.6).ceil().min(48.0)];
                let slot = put(&u);
                if frost > 0.0 {
                    blurs[i].push(Step {
                        bind: &kept.binds[i],
                        slot,
                        pipe: if i == 0 { &self.shrink } else { &self.smear },
                        room: small,
                    });
                }
                if let (0, Some((_, pipe)), Some(bind)) = (i, take, &whole) {
                    let room = a.room;
                    taken.push(Step {
                        bind,
                        slot,
                        pipe,
                        room,
                    });
                }
            }
            for p in &a.pieces {
                let slot = put(&common(&p.made));
                let step = |pipe, room| Step {
                    bind: &kept.binds[3],
                    slot,
                    pipe,
                    room: flip(room),
                };
                shades.extend(around(p.onto, p.body).map(|room| step(shade, room)));
                match p.middle {
                    None => bodies.push(step(edge, p.body)),
                    Some(hole) => {
                        bodies.extend(around(p.body, hole).map(|room| step(edge, room)));
                        bodies.push(step(inner, hole));
                    }
                }
            }
        }

        if take.is_some() {
            pass(enc, &kept.whole, &taken);
        } else {
            for [l, t, r, b] in patches.iter().map(|a| a.room) {
                let spot = |texture| wgpu::TexelCopyTextureInfo {
                    texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d { x: l, y: t, z: 0 },
                    aspect: wgpu::TextureAspect::All,
                };
                enc.copy_texture_to_texture(
                    spot(from),
                    spot(kept.whole.texture()),
                    wgpu::Extent3d {
                        width: r - l,
                        height: b - t,
                        depth_or_array_layers: 1,
                    },
                );
            }
        }
        for (steps, to) in blurs.iter().zip([0, 1, 0]) {
            if !steps.is_empty() {
                pass(enc, &kept.small[to], steps);
            }
        }
        // 影子先都投好，不会盖到旁边那块玻璃上
        shades.append(&mut bodies);
        pass(enc, target, &shades);
        queue.write_buffer(&self.uniforms, (first * SLOT) as u64, &numbers);
        Some(())
    }
}

/// 这一块画在哪儿、要取多大的画面；整个在外面的没有。
fn piece(pane: &Pane, look: Look, window: [f32; 4]) -> Option<Piece> {
    let made = made(pane, look);
    let unit = made.u.base[3];
    let clip = [
        pane.clip[0].max(0.0),
        pane.clip[1].max(0.0),
        pane.clip[2].min(window[2]),
        pane.clip[3].min(window[3]),
    ];
    let onto = grown(pane.place, made.reach.min(AROUND) * unit + 2.0, clip)?;
    let body = grown(pane.place, 1.0, clip).unwrap_or([onto[0], onto[1], onto[0], onto[1]]);
    // 磨砂还要更外面的
    let more = if made.frost > 0.0 { AROUND } else { 4.0 };
    let room = grown(pane.place, more * unit + 4.0, window)?;
    // 离边远的中间一块换简单的画法；半透明的没有这一块，小的不值得分开
    let middle = made
        .calm
        .filter(|_| made.u.shade[3] >= 1.0)
        .and_then(|calm| grown(pane.place, -calm.ceil() - 1.0, clip))
        .filter(|m| area(*m) * 3 > area(body));
    Some(Piece {
        made,
        onto,
        body,
        middle,
        room,
    })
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
    let pane = |kind: u32, [x, y, w, h]: [f32; 4]| Pane {
        kind: (kind << 19) as f32,
        place: [x, y, w, h],
        radius: 16.0 * scale,
        more: [0.0; 3],
        scale,
        opacity: 1.0,
        clip: [0.0, 0.0, size.0 as f32, size.1 as f32],
        upside_down: false,
    };
    let bar = |x: f32, wide: f32| pane(0, [x, 6.0 * scale, wide * scale, 32.0 * scale]);
    // 菜单盖在别的上面，要另画一次
    let menu = pane(2, [w * 0.4, h * 0.3, 240.0 * scale, 400.0 * scale]);
    let bars = [
        bar(8.0 * scale, 72.0),
        bar(88.0 * scale, 260.0),
        bar(w - 560.0 * scale, 230.0),
        bar(w - 322.0 * scale, 176.0),
        bar(w - 138.0 * scale, 132.0),
        pane(
            0,
            [
                16.0 * scale,
                h - 68.0 * scale,
                w - 32.0 * scale,
                52.0 * scale,
            ],
        ),
    ];
    let look = Look {
        bends,
        ..LOOK.get()
    };
    let mut tools = Tools::new(device);
    let mut best = Duration::MAX;
    let began = Instant::now();
    // 第一遍要编译着色器，不算
    for i in 0..8 {
        let now = Instant::now();
        let mut draw = |panes: &[Pane]| tools.draw(device, queue, &view, panes, look);
        queue.submit([draw(&bars), draw(&[menu])].into_iter().flatten());
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        if i > 0 {
            best = best.min(now.elapsed());
        }
        // 够快、明显太慢，或者量得太久了
        let slow = i > 1 && best > enough * 3;
        if best <= enough || slow || i > 0 && began.elapsed() > Duration::from_millis(400) {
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
    use super::*;

    #[test]
    fn a_kind_of_glass_survives_the_trip_through_a_blur_radius() {
        // 和 `parts.slint` 的 `Glass` 里拼的一样
        let v = (2 << 19 | 1 << 18 | 63 << 12 | 32 << 6) as f32;
        let t = told(v, [3.5, 80.0, 1.0]);
        assert_eq!(t.kind, Kind::Sheet);
        assert!(t.over);
        assert_eq!(t.lit, 1.0);
        assert_eq!(t.spot, [32.0 / 63.0, 0.0]);
        assert_eq!((t.glow, t.own), ([3.5, 80.0], 1.0));
    }

    const SIZE: (u32, u32) = (480, 320);

    /// 一张有起伏的画面，在上面画好玻璃，读回来。
    fn drawn(card: &(wgpu::Device, wgpu::Queue), batches: &[&[Pane]], flat: bool) -> Vec<[u8; 4]> {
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
        queue.write_texture(
            texture.as_image_copy(),
            &dots,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 4),
                rows_per_image: None,
            },
            texture.size(),
        );
        let view = texture.create_view(&Default::default());
        let look = Look {
            dark: false,
            bends: true,
            accent: [0.2, 0.5, 1.0],
        };
        let mut tools = Tools::new(device);
        let all = batches.iter();
        queue.submit(all.filter_map(|b| tools.draw(device, queue, &view, b, look)));
        let bytes = crate::gpu::read_back(device, queue, &texture);
        bytes.chunks(4).map(|c| [c[0], c[1], c[2], c[3]]).collect()
    }

    fn at(kind: u32, place: [f32; 4]) -> Pane {
        Pane {
            kind: (kind << 19) as f32,
            place,
            radius: 16.0,
            more: [0.0; 3],
            scale: 1.0,
            opacity: 1.0,
            clip: [0.0, 0.0, SIZE.0 as f32, SIZE.1 as f32],
            upside_down: false,
        }
    }

    #[test]
    fn panes_drawn_together_look_like_panes_drawn_one_by_one() {
        let Some(card) = crate::gpu::soft() else {
            return;
        };
        let panes = [
            at(0, [8.0, 6.0, 72.0, 32.0]),
            at(0, [88.0, 6.0, 200.0, 32.0]),
            at(4, [330.0, 6.0, 90.0, 32.0]),
            at(2, [20.0, 120.0, 180.0, 160.0]),
            at(3, [260.0, 200.0, 60.0, 36.0]),
        ];
        let together = drawn(&card, &[&panes], false);
        let apart = panes.each_ref().map(std::slice::from_ref);
        let apart = drawn(&card, &apart, false);
        let bare = drawn(&card, &[], false);
        let off = |a: &[[u8; 4]], b: &[[u8; 4]]| {
            let far = |(a, b): &(&[u8; 4], &[u8; 4])| (0..4).any(|i| a[i].abs_diff(b[i]) > 6);
            a.iter().zip(b).filter(far).count()
        };
        // 挨着的两块之间，影子和映的颜色差一点点
        assert!(off(&together, &apart) < 60, "{}", off(&together, &apart));
        assert!(off(&together, &bare) > 20_000);
    }

    #[test]
    fn glass_over_one_colour_is_even_and_leaves_the_rest_alone() {
        let Some(card) = crate::gpu::soft() else {
            return;
        };
        let bare = drawn(&card, &[], true)[0];
        let got = drawn(&card, &[&[at(2, [120.0, 80.0, 200.0, 140.0])]], true);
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

    #[test]
    fn panes_close_to_each_other_share_what_is_behind_them() {
        let window = [0.0, 0.0, 1600.0, 1000.0];
        let look = LOOK.get();
        let of = |panes: &[Pane]| {
            let wide = panes.iter().map(|p| Pane { clip: window, ..*p });
            let (now, later) = grouped(wide.filter_map(|p| piece(&p, look, window)).collect());
            let now: Vec<usize> = now.iter().map(|a| a.pieces.len()).collect();
            (now, later.len())
        };
        // 标题栏的几块，和远处底下的一条
        let bar = |x| at(0, [x, 6.0, 120.0, 32.0]);
        let foot = at(0, [400.0, 900.0, 800.0, 80.0]);
        assert_eq!(
            of(&[bar(8.0), bar(136.0), foot, bar(264.0)]),
            (vec![3, 1], 0)
        );
        // 一横一竖，合起来是整个窗口
        let long = at(0, [8.0, 6.0, 1580.0, 32.0]);
        let tall = at(0, [8.0, 46.0, 200.0, 940.0]);
        assert_eq!(of(&[long, tall]), (vec![1], 1));
        // 离得远的面板磨砂和按钮一样，一轮画完；菜单里只磨字的磨得浅，另画
        let sheet = at(2, [600.0, 300.0, 200.0, 300.0]);
        assert_eq!(of(&[foot, sheet]), (vec![1, 1], 0));
        let mut veil = at(6, [600.0, 300.0, 200.0, 300.0]);
        veil.more[2] = 3.0;
        assert_eq!(of(&[foot, veil]), (vec![1], 1));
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

    #[test]
    fn the_middle_and_what_is_around_it_cover_the_whole_once() {
        let (all, hole) = ([3, 4, 40, 50], [10, 12, 30, 20]);
        let parts = around(all, hole);
        let sum: u64 = parts.iter().map(|p| area(*p)).sum();
        assert_eq!(sum + area(hole), area(all));
    }
}
