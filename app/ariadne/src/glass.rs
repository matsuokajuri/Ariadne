//! 玻璃：控件、菜单和悬浮窗用的材质，把它底下的画面磨砂、弯折以后当作自己的底。
//!
//! 界面里 `backdrop-blur` 写的不是模糊多少，而是哪一种玻璃（`parts.slint` 的 `Glass`）；
//! 画界面画到它时，渲染器把已经画好的交过来，这里取走那一块，画完放回去。材质和算法是
//! rust-glass 的，见 `glass/material.rs` 和 `glass/rust-glass.wgsl`；取画面在 `glass.wgsl`。

pub mod flow;
mod material;

use std::cell::Cell;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use i_slint_renderer_femtovg::glass::{self, Pane};
use slint::wgpu_30::wgpu;

use material::{LEVELS, Material, Now, Shape};

/// 按下的光漏出去、影子落下去，最多管到多远，逻辑像素。
const AROUND: f32 = 60.0;
/// 挨着的两块按钮靠到一半以内就连起来，逻辑像素。
const FUSE: f32 = 12.0;
/// 一起画的几块最多几块，和 `glass.wgsl` 里的一样。
const TOGETHER: usize = 8;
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
    /// 按钮和工具
    Control,
    /// 菜单、提示、面板：上面有字，厚一些，磨得多
    Sheet,
    /// 镜片：滑块、选中的标记动着的时候
    Lens,
    /// 染了强调色的按钮
    Accent,
    /// 设置：最厚的一整块
    Dialog,
    /// 只把底下的磨砂：菜单里的字刚出来的时候
    Veil,
}

/// `backdrop-blur` 和多出来的三个圆角里写的数拆开，见 `parts.slint` 的 `Glass`。
struct Told {
    kind: Kind,
    /// 不管主题，一律深色。
    over: bool,
    /// 按着多少；镜片是提起来多少，会冲过头一点。
    lit: f32,
    /// 按在哪儿：横着、竖着各走了几分之几。
    spot: [f32; 2],
    /// 按下的光多亮。
    glow: f32,
    /// 边上的光转过去多少，弧度。
    bend: f32,
    /// 各种玻璃自己的一个数：按钮是底下有多少字；菜单是还有几分像按钮；镜片是哪一种；只磨砂的是
    /// 磨多少。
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
        lit: part(12) * 1.25,
        spot: [part(6), part(0)],
        glow: more[0],
        // 圆角不能是负的，界面那边加了 1
        bend: more[1] - 1.0,
        own: more[2],
    }
}

/// 和 `glass.wgsl` 里的 `U` 一样。
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    size: [f32; 2],
    tex_size: [f32; 2],
    light: [f32; 2],
    ppp: f32,
    quality: f32,
    base: [f32; 4],
    onto: [f32; 4],
    glass: material::Glass,
    shapes: [Shape; TOGETHER],
}

/// 一块按钮、菜单或镜片用什么材质，此刻什么样。
fn dressed(pane: &Pane, look: Look) -> (Kind, Material, Now) {
    let Told {
        kind,
        over,
        lit,
        spot,
        glow,
        bend,
        own,
    } = told(pane.kind, pane.more);
    let ppp = pane.scale.max(0.1);
    let [x, y, w, h] = pane.place;
    let short = (w.min(h) / ppp).max(1.0);
    let m = match kind {
        Kind::Control => {
            // 底下是字的时候磨得多一些，上面的才看得清
            let busy = Material {
                blur: 8.0,
                haze: 0.8,
                ..Material::REGULAR
            };
            Material::REGULAR.lerp(busy, own.clamp(0.0, 1.0))
        }
        Kind::Accent => Material::REGULAR.tinted(look.accent),
        // 上面有小字：深色的盖在白纸上、浅色的盖在黑画面上，字也要看得清
        Kind::Sheet => Material {
            light_range: [0.7, 0.992],
            dark_range: [0.114, 0.3],
            ..Material::THICK
        }
        .lerp(Material::REGULAR, own.clamp(0.0, 1.0)),
        // 满是小字的，后面只留一点颜色
        Kind::Dialog => Material {
            blur: Material::THICK.blur * 2.0,
            light_range: [0.76, 0.996],
            dark_range: [0.11, 0.25],
            ..Material::THICK.muted(0.7)
        },
        // 控件放大几倍，从它此刻多高算：平着多高，提起来又高多少，是 rust-glass 里的大小
        Kind::Lens => match own.round() as u32 {
            0 => Material::segment(short / (33.0 + 11.4 * lit), lit),
            1 => Material::thumb(short / (24.0 + 13.0 * lit), lit),
            _ => Material {
                shadow: Material::LENS.shadow * lit.min(1.0),
                ..Material::thumb(short / (23.0 + 10.8 * lit), lit)
            },
        },
        Kind::Veil => Material::blurred(own),
    };
    let plain = !look.bends && !matches!(kind, Kind::Lens | Kind::Veil);
    let now = Now {
        place: pane.place,
        radius: pane.radius,
        ppp,
        dark: f32::from(u8::from(look.dark || over)),
        opacity: pane.opacity,
        press: if matches!(kind, Kind::Lens | Kind::Veil) {
            0.0
        } else {
            lit.min(1.2)
        },
        glow: ([x + w * spot[0], y + h * spot[1]], glow),
        bend,
    };
    (kind, if plain { m.frosted() } else { m }, now)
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
    /// 从原来的画面缩小一半，和接着再缩小一半。
    halve: [wgpu::RenderPipeline; 2],
    /// 把一大块玻璃的中间按一半大小先画好。
    small: wgpu::RenderPipeline,
    /// 画到这种格式上：影子、带边的、离边远的中间，和把一半大小的中间放大。
    draw: Vec<(wgpu::TextureFormat, [wgpu::RenderPipeline; 4])>,
    kept: Option<Kept>,
}

/// 模糊有几层，不算原来的画面。
const SOFTER: usize = LEVELS as usize - 1;

/// 取来的画面和一层层缩小的，几块玻璃轮流用。
struct Kept {
    size: (u32, u32),
    format: wgpu::TextureFormat,
    whole: wgpu::TextureView,
    /// 画到每一层，和那时候要读什么。
    levels: [(wgpu::TextureView, wgpu::BindGroup); SOFTER],
    /// 画玻璃的时候要读什么。
    all: wgpu::BindGroup,
    /// 一半大小的中间画在哪儿，和放大时要读什么。
    half: (wgpu::TextureView, wgpu::BindGroup),
}

/// 磨得这么糊、两边都有这么长的，中间按一半大小画，看不出来。像素。
const SOFT: f32 = 6.0;
const LARGE: u32 = 64;

/// 着色器每次读的数要从这个字节数的倍数开始。
const SLOT: usize = 1024;
/// 一共放得下几格。一块玻璃用一格，一块取来的画面至多用六格，一帧实际上用不到一百。
const SLOTS: usize = 512;

/// 缩小的用浮点：深色里 8 位会看出一圈圈的色阶。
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

/// 要画的一块玻璃：一块面板，或者挨着的几块按钮。
struct Piece {
    glass: material::Glass,
    shapes: Vec<Shape>,
    ppp: f32,
    /// 云母上深色还是浅色的底，见 [`base`]
    dark: bool,
    quality: f32,
    /// 画在哪儿：连影子，和玻璃自己。
    onto: Room,
    body: Room,
    /// 中间不用管边的一块。
    middle: Option<Room>,
    /// 要取多大一块画面，用到第几层模糊。
    room: Room,
    lod: u32,
}

/// 从窗口里取来的一块画面，挨得近的几块玻璃共用。
struct Patch {
    room: Room,
    lod: u32,
    pieces: Vec<Piece>,
}

fn area([l, t, r, b]: Room) -> u64 {
    u64::from(r - l) * u64::from(b - t)
}

fn close(a: Room, b: Room) -> bool {
    // 最小的那层一个点是原来的好多个，要隔开一些
    let gap = 1 << SOFTER;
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
/// 取的画面不重叠。重叠的并成一块；并起来大得多的（一横一竖）不值得，下一轮再画。
fn grouped(pieces: Vec<Piece>) -> (Vec<Patch>, Vec<Piece>) {
    let mut patches: Vec<Patch> = Vec::new();
    let mut later = Vec::new();
    for p in pieces {
        let near = patches.iter().position(|a| close(a.room, p.room));
        let Some(i) = near else {
            patches.push(Patch {
                room: p.room,
                lod: p.lod,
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
            let a = &mut patches[i];
            a.room = room;
            a.lod = a.lod.max(p.lod);
            a.pieces.push(p);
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
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("glass.wgsl"),
                    include_str!("glass/rust-glass.wgsl")
                )
                .into(),
            ),
        });
        Tools {
            halve: ["first", "next"].map(|e| pipe(device, &layout, &module, e, FINE.into())),
            small: pipe(device, &layout, &module, "small", FINE.into()),
            draw: Vec::new(),
            take: Vec::new(),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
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
        let texture = |(width, height), levels, format, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("ariadne glass"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: levels,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | usage,
                view_formats: &[],
            })
        };
        let whole = texture(
            size,
            1,
            format,
            wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::RENDER_ATTACHMENT,
        )
        .create_view(&Default::default());
        let chain = texture(
            (size.0 / 2, size.1 / 2),
            SOFTER as u32,
            FINE,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        );
        let level = |i: usize| {
            chain.create_view(&wgpu::TextureViewDescriptor {
                base_mip_level: i as u32,
                mip_level_count: Some(1),
                ..Default::default()
            })
        };
        // 正画着的那张不能同时读，所以没用到的一格放原来的画面。
        let levels = std::array::from_fn(|i| {
            let from = if i == 0 { whole.clone() } else { level(i - 1) };
            (level(i), self.reads(device, &from, &whole))
        });
        let all = self.reads(device, &whole, &chain.create_view(&Default::default()));
        let half = texture(
            (size.0 / 2, size.1 / 2),
            1,
            FINE,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        )
        .create_view(&Default::default());
        let half = (half.clone(), self.reads(device, &whole, &half));
        self.kept = Some(Kept {
            size,
            format,
            whole,
            levels,
            all,
            half,
        });
    }

    /// 一步要读的东西。
    fn reads(
        &self,
        device: &wgpu::Device,
        from: &wgpu::TextureView,
        chain: &wgpu::TextureView,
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
                    resource: wgpu::BindingResource::TextureView(chain),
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
            let all = [
                of("around", over),
                of("fs", None),
                of("inner", None),
                of("large", None),
            ];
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
        let window = [0.0, 0.0, w as f32, h as f32];
        let mut left: Vec<Piece> = joined(panes, look)
            .iter()
            .filter_map(|g| piece(g, look, window))
            .collect();
        let mut enc = device.create_command_encoder(&Default::default());
        while !left.is_empty() {
            let (patches, later) = grouped(left);
            self.round(device, queue, &mut enc, target, layer, &patches)?;
            left = later;
        }
        Some(enc.finish())
    }

    /// 画一轮：取画面、一层层缩小、投影子、画玻璃，每一步几块一起。
    fn round(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        layer: bool,
        patches: &[Patch],
    ) -> Option<()> {
        let from = target.texture();
        let (w, h, format) = (from.width(), from.height(), from.format());
        let kept = self.kept.as_ref()?;
        let (_, [shade, edge, inner, large]) = self.draw.iter().find(|(f, _)| *f == format)?;

        // 每块画面每层一格，至少一格；每块玻璃一格
        let need: usize = patches
            .iter()
            .map(|a| a.lod.max(1) as usize + a.pieces.len())
            .sum();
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
        let mut softer = [const { Vec::new() }; SOFTER];
        let (mut shades, mut bodies, mut smalls) = (Vec::new(), Vec::new(), Vec::new());
        let common = Uniforms {
            size: [w as f32, h as f32],
            tex_size: [kept.size.0 as f32, kept.size.1 as f32],
            // 光从正上方来
            light: [0.0, -1.0],
            onto: [h as f32, f32::from(u8::from(layer)), 1.0, 0.0],
            ..Default::default()
        };
        for a in patches {
            for (i, steps) in softer.iter_mut().enumerate().take(a.lod.max(1) as usize) {
                let mut u = Uniforms {
                    base: base(a.pieces[0].dark),
                    ..common
                };
                u.onto[2] = (1 << i) as f32;
                let slot = put(&u);
                if i < a.lod as usize {
                    let half = 2 << i;
                    let [l, t, r, b] = a.room;
                    steps.push(Step {
                        bind: &kept.levels[i].1,
                        slot,
                        pipe: &self.halve[usize::from(i > 0)],
                        room: [l / half, t / half, r.div_ceil(half), b.div_ceil(half)],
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
                let mut u = Uniforms {
                    base: base(p.dark),
                    ppp: p.ppp,
                    quality: p.quality,
                    glass: p.glass,
                    ..common
                };
                u.shapes[..p.shapes.len()].copy_from_slice(&p.shapes);
                let slot = put(&u);
                let step = |pipe, room| Step {
                    bind: &kept.all,
                    slot,
                    pipe,
                    room: flip(room),
                };
                shades.extend(around(p.onto, p.body).map(|room| step(shade, room)));
                match p.middle {
                    None => bodies.push(step(edge, p.body)),
                    Some(hole) => {
                        bodies.extend(around(p.body, hole).map(|room| step(edge, room)));
                        let [l, t, r, b] = hole;
                        if p.glass.blur >= SOFT && (r - l).min(b - t) >= LARGE {
                            smalls.push(Step {
                                bind: &kept.all,
                                slot,
                                pipe: &self.small,
                                // 放大时要用到旁边一个点
                                room: [
                                    (l / 2).saturating_sub(1),
                                    (t / 2).saturating_sub(1),
                                    (r.div_ceil(2) + 1).min(kept.size.0 / 2),
                                    (b.div_ceil(2) + 1).min(kept.size.1 / 2),
                                ],
                            });
                            bodies.push(Step {
                                bind: &kept.half.1,
                                ..step(large, hole)
                            });
                        } else {
                            bodies.push(step(inner, hole));
                        }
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
        for (steps, (to, _)) in softer.iter().zip(&kept.levels) {
            if !steps.is_empty() {
                pass(enc, to, steps);
            }
        }
        if !smalls.is_empty() {
            pass(enc, &kept.half.0, &smalls);
        }
        // 影子先都投好，不会盖到旁边那块玻璃上
        shades.append(&mut bodies);
        pass(enc, target, &shades);
        queue.write_buffer(&self.uniforms, (first * SLOT) as u64, &numbers);
        Some(())
    }
}

/// 云母的颜色跟着桌面走，这里只要个大概：透出来的那部分按它调色，真正的颜色由系统垫。
fn base(dark: bool) -> [f32; 4] {
    if dark {
        [0.133, 0.125, 0.157, 0.0]
    } else {
        [0.925, 0.937, 0.965, 0.0]
    }
}

/// 哪几块按钮连成一块画：一样的玻璃，挨得近到边会连起来。其余的各画各的。
fn joined(panes: &[Pane], look: Look) -> Vec<Vec<&Pane>> {
    let mut all: Vec<Vec<&Pane>> = Vec::new();
    let near = |a: &Pane, b: &Pane| {
        let gap = FUSE * 0.5 * a.scale;
        (0..2).all(|i| {
            a.place[i] < b.place[i] + b.place[i + 2] + gap
                && b.place[i] < a.place[i] + a.place[i + 2] + gap
        })
    };
    let alike = |a: &Pane, b: &Pane| {
        let (x, y) = (told(a.kind, a.more), told(b.kind, b.more));
        let short = |p: &Pane| p.place[2].min(p.place[3]);
        x.kind == Kind::Control
            && y.kind == Kind::Control
            && (x.over, x.own) == (y.over, y.own)
            && a.opacity.min(b.opacity) >= 1.0
            && a.clip == b.clip
            && short(a).max(short(b)) < short(a).min(short(b)) * 1.5
    };
    for p in panes {
        let mate = all.iter_mut().find(|g| {
            look.bends && g.len() < TOGETHER && g.iter().any(|q| near(p, q)) && alike(p, g[0])
        });
        match mate {
            Some(g) => g.push(p),
            None => all.push(vec![p]),
        }
    }
    all
}

/// 这几块画在哪儿、要取多大的画面；整个在外面的没有。
fn piece(panes: &[&Pane], look: Look, window: [f32; 4]) -> Option<Piece> {
    let dressed: Vec<_> = panes.iter().map(|p| dressed(p, look)).collect();
    let press = |i: usize| dressed[i].2.press;
    let lead = (0..panes.len()).max_by(|a, b| press(*a).total_cmp(&press(*b)))?;
    let (kind, m, now) = &dressed[lead];
    let (mut glass, shape) = material::made(m, now);
    let mut shapes = Vec::with_capacity(panes.len());
    let mut place = now.place;
    if panes.len() > 1 {
        glass.shape_count = panes.len() as u32;
        glass.fuse = FUSE * now.ppp;
        for (_, m, now) in &dressed {
            let (g, mut s) = material::made(m, now);
            // 各按各的：按着的那块弯得多，影子也深
            s.refraction = g.inner_amount / glass.inner_amount.max(1e-3);
            s.shadow = g.shadow / glass.shadow.max(1e-3);
            shapes.push(s);
            let [x, y, w, h] = now.place;
            let (r, b) = (place[0] + place[2], place[1] + place[3]);
            let (l, t) = (place[0].min(x), place[1].min(y));
            place = [l, t, r.max(x + w) - l, b.max(y + h) - t];
        }
    } else {
        shapes.push(shape);
    }
    let clip = panes[0].clip;
    let clip = [
        clip[0].max(0.0),
        clip[1].max(0.0),
        clip[2].min(window[2]),
        clip[3].min(window[3]),
    ];
    let ppp = now.ppp;
    let spread = glass.spreads(ppp).min(AROUND * ppp) + 1.0;
    let fallen = [place[0], place[1] + glass.falls(), place[2], place[3]];
    let onto = both(
        grown(place, 3.0 * ppp + 1.0, clip)?,
        grown(fallen, spread, clip)?,
    );
    let body = grown(place, 1.0, clip).unwrap_or([onto[0], onto[1], onto[0], onto[1]]);
    let short = now.place[2].min(now.place[3]);
    let (lod, reach) = glass.reads(short, ppp);
    let room = grown(place, reach, window)?;
    // 离边远的中间一块换简单的画法；小的不值得分开
    let middle = glass
        .calm(&shapes[0], now.radius, ppp)
        .and_then(|calm| grown(place, -calm.ceil() - 1.0, clip))
        .filter(|m| area(*m) * 3 > area(body));
    Some(Piece {
        glass,
        shapes,
        ppp,
        dark: now.dark > 0.5,
        quality: match (look.bends, kind) {
            (true, _) => 0.0,
            (false, Kind::Lens) => 1.0,
            (false, _) => 2.0,
        },
        onto,
        body,
        middle,
        room,
        lod,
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
        let t = told(v, [0.5, 1.25, 1.0]);
        assert_eq!(t.kind, Kind::Sheet);
        assert!(t.over);
        assert_eq!(t.lit, 1.25);
        assert_eq!(t.spot, [32.0 / 63.0, 0.0]);
        assert_eq!((t.glow, t.bend, t.own), (0.5, 0.25, 1.0));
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
            let (now, later) = grouped(wide.filter_map(|p| piece(&[&p], look, window)).collect());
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
        // 离得远的面板，和菜单里只磨字的，都从同一层层缩小的画面里取，一轮画完
        let sheet = at(2, [600.0, 60.0, 200.0, 300.0]);
        assert_eq!(of(&[foot, sheet]), (vec![1, 1], 0));
        let mut veil = at(6, [600.0, 300.0, 200.0, 300.0]);
        veil.more[2] = 3.0;
        assert_eq!(of(&[foot, veil]), (vec![1, 1], 0));
    }

    #[test]
    fn only_buttons_that_touch_melt_together() {
        let bends = |bends| Look {
            bends,
            ..LOOK.get()
        };
        let of = |panes: &[Pane], look| -> Vec<usize> {
            joined(panes, look).iter().map(Vec::len).collect()
        };
        let button = |x| at(0, [x, 6.0, 40.0, 32.0]);
        let near = [button(8.0), button(52.0), button(200.0)];
        assert_eq!(of(&near, bends(true)), [2, 1]);
        // 只磨砂的不连
        assert_eq!(of(&near, bends(false)), [1, 1, 1]);
        // 菜单、染了颜色的、正淡进来的和高矮差得多的，各画各的
        let sheet = at(2, [52.0, 6.0, 40.0, 32.0]);
        let accent = at(4, [52.0, 6.0, 40.0, 32.0]);
        let mut fading = button(52.0);
        fading.opacity = 0.5;
        let tall = at(0, [52.0, 6.0, 80.0, 90.0]);
        for other in [sheet, accent, fading, tall] {
            assert_eq!(of(&[button(8.0), other], bends(true)), [1, 1]);
        }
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
