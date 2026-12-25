//! 画面上屏前的最后一步。
//!
//! 显示器开着 HDR、正在看的又是 HDR 或广色域的内容，就按真正的亮度和颜色送出去；没开 HDR 而
//! 显示器有自己的色彩配置，就照着它换算。别的时候不插手，界面直接画到屏幕上。
//!
//! 插手的时候界面先画在浮点的画布上，数值和平时一样是 sRGB 编码，1 是界面的白；HDR 画面里比
//! 白更亮、比 sRGB 更艳的部分就是大于 1 或小于 0 的数。

use std::cell::Cell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use i_slint_renderer_femtovg::last_pass::{self, LastPass};
use slint::wgpu_30::wgpu;
use specular_color::gpu::{CUBE_SIZE, CURVE_SIZE};
use specular_color::{Display, DisplayKind, Intent};
use specular_core::hdr::{self, HdrEncoding, Transfer};
use specular_core::{PixelLayout, Raster};
use specular_platform::display_profile::{DisplayProfile, DisplayQuery, display_profile};

use crate::settings;

/// HDR 内容里“白”是多少尼特；PQ 的视频照这个绝对亮度放。
const WHITE: f32 = hdr::REFERENCE_WHITE_NITS;
/// 多久问一次显示器：用户随时会开关 HDR、调亮度、把窗口拖到另一台上。
const ASK: Duration = Duration::from_secs(1);

/// 开着 HDR 的显示器，单位是尼特。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    /// 普通窗口的白有多亮。
    pub white: f32,
    /// 最亮能到多少。
    pub peak: f32,
}

impl Screen {
    /// 最亮是界面的白的几倍。
    pub fn room(self) -> f32 {
        (self.peak / self.white).max(1.0)
    }

    fn of(info: &wgpu::DisplayHdrInfo) -> Option<Screen> {
        if info.coarse.as_ref()?.high_dynamic_range != Some(true) {
            return None;
        }
        let l = info.luminance.as_ref()?;
        let good = |v: Option<f32>| v.filter(|v| v.is_finite() && *v > 1.0);
        let white = good(l.sdr_white_nits).unwrap_or(80.0);
        // 有的显示器不说自己多亮。
        let peak = good(l.max_nits).unwrap_or(1000.0).clamp(white, 10_000.0);
        Some(Screen { white, peak })
    }
}

thread_local! {
    static SCREEN: Cell<Option<Screen>> = const { Cell::new(None) };
    static CHANGED: Cell<bool> = const { Cell::new(false) };
    static AGAIN: Cell<bool> = const { Cell::new(false) };
    /// 正在看的内容最亮是界面的白的几倍；`None` 是普通内容。
    static BRIGHT: Cell<Option<f32>> = const { Cell::new(None) };
}

/// 给后台线程看的：`Screen::room`，0 是还没问过，负数是没开 HDR。
static ROOM: AtomicU32 = AtomicU32::new(0);

/// 显示器的色彩配置，后台读好了放在这里。
static OWN: Mutex<Option<Display>> = Mutex::new(None);
static OWN_NEW: AtomicBool = AtomicBool::new(false);

/// 后台解图片时问：要不要留着比白更亮的部分，最亮到界面的白的几倍。
pub fn room() -> Option<f32> {
    match f32::from_bits(ROOM.load(Ordering::Relaxed)) {
        // 没开 HDR，但显示器的颜色可能比 sRGB 宽。
        r if r < 0.0 => wide().then_some(1.0),
        // 窗口还没出来，不知道有没有，先准备着。
        0.0 => Some(ariadne_read::PEAK),
        r => Some(r),
    }
}

/// 正在看的内容最亮是界面的白的几倍；普通内容给 `None`。
pub fn look(most: Option<f32>) {
    BRIGHT.set(most);
}

/// 比 sRGB 更艳的颜色有没有地方放。
pub fn wide() -> bool {
    SCREEN.get().is_some() || OWN.lock().is_ok_and(|o| o.is_some())
}

/// 视频的一帧要不要留着高光和艳的颜色：光要乘的数，和最亮是界面的白的几倍。
///
/// `most` 是这个视频到现在最亮有多亮（尼特），开头是 0。
pub fn video(r: &Raster, most: &mut f32) -> Option<(f32, f32)> {
    let PixelLayout::Yuv(e) = r.layout else {
        return None;
    };
    if !e.colour.is_hdr() {
        return (e.colour != HdrEncoding::SRGB && wide()).then_some((1.0, 1.0));
    }
    let s = SCREEN.get()?;
    let seen = match e.colour.transfer {
        Transfer::Pq => brightest(r, e.bits, e.full_range),
        _ => 0.0,
    };
    // 多数片子按 1000 尼特做；真有更亮的，慢慢跟上去，画面不会一闪。
    *most = if *most < 1.0 {
        seen.max(hdr::DEFAULT_HDR_PEAK_NITS)
    } else {
        *most + (seen - *most).max(0.0) * 0.1
    };
    Some((WHITE / s.white, *most / s.white))
}

/// 隔几个像素看一眼亮度平面，最亮的是多少尼特。
fn brightest(r: &Raster, bits: u8, full: bool) -> f32 {
    let Some(p) = r.planes.first().filter(|_| bits > 8) else {
        return 0.0;
    };
    let top = p
        .data
        .chunks(p.stride.max(1))
        .step_by(8)
        .flat_map(|l| l[..(p.width as usize * 2).min(l.len())].chunks_exact(16))
        .map(|c| u16::from_ne_bytes([c[0], c[1]]))
        .max()
        .unwrap_or(0);
    let unit = f32::from(1u16 << (bits - 8));
    let v = if full {
        f32::from(top) / f32::from(u16::MAX >> (16 - bits))
    } else {
        (f32::from(top) / unit - 16.0) / 219.0
    };
    hdr::pq_to_linear(v.clamp(0.0, 1.0)) * WHITE
}

/// 自动检查时打印。
#[cfg(feature = "script")]
pub fn state() -> Option<String> {
    if let Some(s) = SCREEN.get() {
        let most = BRIGHT.get();
        return Some(format!("HDR 白 {} 峰 {} 内容 {most:.2?}", s.white, s.peak));
    }
    wide().then(|| "照显示器的配置".into())
}

/// 设置里开关了 HDR：下一次刷新就重新看，不等。
pub fn again() {
    AGAIN.set(true);
}

/// 显示器的 HDR 刚开、刚关，或者亮度变了。
pub fn changed() -> bool {
    CHANGED.take() | OWN_NEW.swap(false, Ordering::Relaxed)
}

/// 窗口到了哪台显示器上：读它的色彩配置，读好了叫 `wake`。
pub fn on_monitor(name: Option<String>, wake: impl FnOnce() + Send + 'static) {
    specular_thread::spawn("ariadne-monitor", move || {
        let q = DisplayQuery {
            monitor: name,
            index: None,
        };
        let d = match display_profile(&q) {
            DisplayProfile::Icc(icc) => Some(Display::new(&icc, Intent::Relative, true)),
            _ => None,
        };
        let d = d.filter(|d| d.kind != DisplayKind::Identity);
        if let Ok(mut own) = OWN.lock()
            && own.as_ref().map(|o| o.hash) != d.as_ref().map(|d| d.hash)
        {
            *own = d;
            OWN_NEW.store(true, Ordering::Relaxed);
            wake();
        }
    });
}

pub fn install() {
    last_pass::set(Some(Box::new(Last::default())));
}

/// 退出前叫：线程收尾时 wgpu 已经不能工作，贴图要早点放掉。
pub fn uninstall() {
    last_pass::clear();
}

/// 和 `shine.wgsl` 里的 `U` 一样。
#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    /// 0 是 HDR，1 是矩阵加曲线，2 是三维表。
    mode: u32,
    scale: f32,
    room: f32,
    most: f32,
    matrix: [[f32; 4]; 3],
    size: f32,
    pad: [f32; 3],
}

#[derive(Default)]
struct Last {
    asked: Option<Instant>,
    /// 能不能送 HDR。
    offers: bool,
    /// 平时的 8 位格式。
    usual: Option<wgpu::TextureFormat>,
    draw: Option<Draw>,
}

struct Draw {
    module: wgpu::ShaderModule,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniforms: wgpu::Buffer,
    pipes: Vec<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
    /// 显示器的色彩配置和它的编号；没有配置时是一个点，不会用到。
    table: (u64, wgpu::TextureView),
}

impl LastPass for Last {
    fn surface(
        &mut self,
        surface: &wgpu::Surface<'static>,
        adapter: &wgpu::Adapter,
    ) -> Option<(wgpu::TextureFormat, wgpu::SurfaceColorSpace)> {
        let format = wgpu::TextureFormat::Rgba16Float;
        if AGAIN.take() || self.asked.is_none_or(|t| t.elapsed() > ASK) {
            if self.asked.is_none() {
                let caps = surface.get_capabilities(adapter);
                self.offers = caps
                    .color_spaces(format)
                    .contains(wgpu::SurfaceColorSpaces::EXTENDED_SRGB_LINEAR);
                self.usual = caps.formats.into_iter().find(|f| {
                    use wgpu::TextureFormat as F;
                    matches!(f, F::Rgba8Unorm | F::Bgra8Unorm)
                });
            }
            self.asked = Some(Instant::now());
            let now = (self.offers && settings::now().hdr)
                .then(|| Screen::of(&surface.display_hdr_info(adapter)))
                .flatten();
            if SCREEN.replace(now) != now {
                CHANGED.set(true);
            }
            let room = now.map_or(-1.0, Screen::room);
            ROOM.store(room.to_bits(), Ordering::Relaxed);
        }
        if SCREEN.get().is_some() {
            // 普通内容不用管：开着 HDR 时，系统自己会把普通窗口换算好。
            BRIGHT.get()?;
            return Some((format, wgpu::SurfaceColorSpace::ExtendedSrgbLinear));
        }
        OWN.lock().ok()?.as_ref()?;
        Some((self.usual?, wgpu::SurfaceColorSpace::Auto))
    }

    fn run(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene: &wgpu::Texture,
        surface: &wgpu::Texture,
    ) {
        let own = OWN.lock().ok().and_then(|o| o.clone());
        let what = match SCREEN.get() {
            Some(s) => Out::Hdr {
                screen: s,
                most: BRIGHT.get().unwrap_or(1.0),
            },
            None => own.as_ref().map_or(Out::Same, Out::Own),
        };
        let draw = self.draw.get_or_insert_with(|| Draw::new(device, queue));
        draw.run(device, queue, scene, surface, what);
        #[cfg(feature = "script")]
        peek::take(device, queue, draw, scene, what);
    }
}

#[derive(Clone, Copy)]
enum Out<'a> {
    Hdr {
        screen: Screen,
        most: f32,
    },
    Own(&'a Display),
    /// 显示器刚换，配置还没读好的那一帧。
    Same,
}

fn table(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    (w, h, d): (u32, u32, u32),
    data: &[u16],
) -> wgpu::TextureView {
    use wgpu::util::DeviceExt;
    let desc = wgpu::TextureDescriptor {
        label: Some("ariadne display"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: d,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D3,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    };
    let order = wgpu::util::TextureDataOrder::LayerMajor;
    device
        .create_texture_with_data(queue, &desc, order, bytemuck::cast_slice(data))
        .create_view(&Default::default())
}

impl Draw {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Draw {
        let texture = |binding, view_dimension, filterable| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable },
                view_dimension,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ariadne shine"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                texture(1, wgpu::TextureViewDimension::D2, false),
                texture(2, wgpu::TextureViewDimension::D3, true),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        Draw {
            module: device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("ariadne shine"),
                source: wgpu::ShaderSource::Wgsl(include_str!("shine.wgsl").into()),
            }),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            uniforms: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("ariadne shine"),
                size: size_of::<Uniforms>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            pipes: Vec::new(),
            table: (0, table(device, queue, (1, 1, 1), &[0; 4])),
            layout,
        }
    }

    fn pipe(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
        if let Some((_, p)) = self.pipes.iter().find(|(f, _)| *f == format) {
            return p.clone();
        }
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ariadne shine"),
            bind_group_layouts: &[Some(&self.layout)],
            immediate_size: 0,
        });
        let pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("ariadne shine"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &self.module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &self.module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        self.pipes.push((format, pipe.clone()));
        pipe
    }

    fn run(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        from: &wgpu::Texture,
        to: &wgpu::Texture,
        what: Out<'_>,
    ) {
        let mut u = Uniforms {
            mode: 3,
            ..Default::default()
        };
        match what {
            Out::Hdr { screen, most } => {
                u.mode = 0;
                // Windows 的浮点画面里，1 是 80 尼特。
                u.scale = screen.white / 80.0;
                u.room = screen.room();
                u.most = most.max(1.0);
            }
            Out::Own(d) => {
                let (size, data) = match &d.kind {
                    DisplayKind::Identity => ((1, 1, 1), None),
                    DisplayKind::Curves { matrix: m, data } => {
                        u.mode = 1;
                        u.matrix = [0, 3, 6].map(|i| [m[i], m[i + 1], m[i + 2], 0.0]);
                        ((CURVE_SIZE as u32, 1, 1), Some(data))
                    }
                    DisplayKind::Cube { data } => {
                        u.mode = 2;
                        let n = CUBE_SIZE as u32;
                        ((n, n, n), Some(data))
                    }
                };
                u.size = size.0 as f32;
                if let Some(data) = data
                    && self.table.0 != d.hash
                {
                    self.table = (d.hash, table(device, queue, size, data));
                }
            }
            Out::Same => {}
        }
        queue.write_buffer(&self.uniforms, 0, bytemuck::bytes_of(&u));
        let pipe = self.pipe(device, to.format());
        let view = |t: &wgpu::Texture| t.create_view(&Default::default());
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ariadne shine"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view(from)),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&self.table.1),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        let mut enc = device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ariadne shine"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view(to),
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&pipe);
            pass.set_bind_group(0, &bind, &[]);
            pass.draw(0..3, 0..1);
        }
        queue.submit([enc.finish()]);
    }
}

/// 界面只认 8 位的贴图。给它一张一个像素的，真画的时候换成浮点的这张。
pub struct Lit {
    shown: wgpu::Texture,
}

impl Lit {
    pub fn new(device: &wgpu::Device, real: wgpu::Texture) -> Lit {
        let shown = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ariadne stand-in"),
            size: wgpu::Extent3d::default(),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        last_pass::stand_in(&shown, Some(real));
        Lit { shown }
    }

    pub fn texture(&self) -> wgpu::Texture {
        self.shown.clone()
    }
}

impl Drop for Lit {
    fn drop(&mut self) {
        last_pass::stand_in(&self.shown, None);
    }
}

/// 自动检查：把送给屏幕的数值存下来看。
#[cfg(feature = "script")]
pub mod peek {
    use super::*;

    thread_local! {
        static WHERE: Cell<Option<String>> = const { Cell::new(None) };
    }

    pub fn ask(path: &str) {
        WHERE.set(Some(path.into()));
    }

    pub(super) fn take(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        draw: &mut Draw,
        scene: &wgpu::Texture,
        what: Out<'_>,
    ) {
        let Some(path) = WHERE.take() else { return };
        let to = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: scene.size(),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        draw.run(device, queue, scene, &to, what);
        let px = read(device, queue, &to);
        let mut out = format!("PF\n{} {}\n-1.0\n", to.width(), to.height()).into_bytes();
        // PFM 从下往上存。
        for row in px.chunks(to.width() as usize).rev() {
            for p in row {
                p[..3].iter().for_each(|c| out.extend(c.to_le_bytes()));
            }
        }
        if let Err(e) = std::fs::write(&path, out) {
            println!("存不了 {path}：{e}");
        }
    }
}

/// 半精度浮点的贴图读回来。
#[cfg(any(test, feature = "script"))]
pub fn read(device: &wgpu::Device, queue: &wgpu::Queue, t: &wgpu::Texture) -> Vec<[f32; 4]> {
    let row = (t.width() * 8).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(row) * u64::from(t.height()),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        t.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: None,
            },
        },
        t.size(),
    );
    queue.submit([enc.finish()]);
    buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    let Ok(all) = buffer.slice(..).get_mapped_range() else {
        return Vec::new();
    };
    all.chunks(row as usize)
        .flat_map(|l| l[..t.width() as usize * 8].chunks_exact(8))
        .map(|p| [0, 2, 4, 6].map(|i| hdr::f16_to_f32(u16::from_le_bytes([p[i], p[i + 1]]))))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use specular_color::math::Mat3;
    use specular_color::profiles;

    const SCREEN: Screen = Screen {
        white: 200.0,
        peak: 1000.0,
    };

    /// 一张画布：深浅、颜色、超出 0 到 1 的、半透明的都有。
    fn scene(device: &wgpu::Device, queue: &wgpu::Queue) -> (wgpu::Texture, Vec<[f32; 4]>) {
        use wgpu::util::DeviceExt;
        let px: Vec<[f32; 4]> = (0..64 * 16)
            .map(|i| {
                let v = [i % 11, i % 7, i % 5].map(|k| k as f32 * 0.31 - 0.2);
                [v[0], v[1], v[2], if i % 13 == 0 { 0.5 } else { 1.0 }]
            })
            .collect();
        let data: Vec<u16> = px
            .iter()
            .flat_map(|p| [p[0] * p[3], p[1] * p[3], p[2] * p[3], p[3]])
            .map(hdr::f32_to_f16)
            .collect();
        let t = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d {
                    width: 64,
                    height: 16,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            bytemuck::cast_slice(&data),
        );
        (t, px)
    }

    fn through(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        from: &wgpu::Texture,
        what: Out<'_>,
    ) -> Vec<[f32; 4]> {
        let to = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: from.size(),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        Draw::new(device, queue).run(device, queue, from, &to, what);
        read(device, queue, &to)
    }

    fn light(c: f32) -> f32 {
        hdr::srgb_to_linear(c.abs()).copysign(c)
    }

    /// 界面的白和更暗的一点不变，内容放得下时更亮的也不变，放不下才压，压完不超过屏幕最亮。
    #[test]
    fn hdr_keeps_what_fits() {
        let Some((device, queue)) = crate::gpu::soft() else {
            return;
        };
        let (from, px) = scene(&device, &queue);
        for most in [4.0, 20.0] {
            let got = through(
                &device,
                &queue,
                &from,
                Out::Hdr {
                    screen: SCREEN,
                    most,
                },
            );
            assert_eq!(got.len(), px.len());
            for (g, p) in got.iter().zip(&px) {
                let v = [p[0], p[1], p[2]].map(light);
                let top = v.iter().fold(0f32, |a, b| a.max(*b));
                let g: Vec<f32> = g[..3].iter().map(|c| c / p[3] / 2.5).collect();
                assert!(g.iter().all(|c| *c <= SCREEN.room() * 1.01));
                if most < SCREEN.room() && top < SCREEN.room() || top <= 1.0 {
                    for (g, v) in g.iter().zip(v) {
                        assert!((g - v).abs() < 0.01 * top.max(1.0), "{g} 应该是 {v}");
                    }
                }
            }
        }
    }

    /// 照显示器的配置换算，和色彩库在 CPU 上算的一样：矩阵加曲线的，和三维表的。
    #[test]
    fn profiles_match_the_cpu() {
        let Some((device, queue)) = crate::gpu::soft() else {
            return;
        };
        let (from, px) = scene(&device, &queue);
        let warm = Mat3([
            [0.5151, 0.2920, 0.1571],
            [0.2412, 0.6922, 0.0666],
            [-0.0011, 0.0419, 0.7841],
        ]);
        let icc = profiles::matrix_shaper_icc(&warm, 2.2, "test");
        let curves = Display::new(&icc, Intent::Relative, true);
        assert!(matches!(curves.kind, DisplayKind::Curves { .. }));
        let n = CUBE_SIZE;
        let cube = Display {
            kind: DisplayKind::Cube {
                data: (0..n * n * n)
                    .flat_map(|i| {
                        let v = [i % n, i / n % n, i / n / n].map(|v| v as f32 / (n - 1) as f32);
                        [v[0] * 0.9 + 0.05, v[1].sqrt(), v[2] * v[0], 1.0]
                    })
                    .map(hdr::f32_to_f16)
                    .collect(),
            },
            hash: 7,
            ..Display::srgb()
        };
        for d in [&curves, &cube] {
            let got = through(&device, &queue, &from, Out::Own(d));
            for (g, p) in got.iter().zip(&px) {
                let want = d.apply([p[0], p[1], p[2]].map(light));
                for (g, w) in g.iter().zip(want) {
                    // 半个色阶的颗粒，加上半精度的误差。
                    assert!((g / p[3] - w).abs() < 0.008, "{} 应该是 {w}", g / p[3]);
                }
            }
        }
    }
}
