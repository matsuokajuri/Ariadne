//! 视频帧在显卡上转色，钢琴卷帘也在显卡上画，得到的贴图直接交给界面，不绕回内存。

use std::num::NonZeroU64;

use slint::wgpu_30::{WGPUConfiguration, wgpu};
use specular_core::{
    HdrEncoding, Orientation, PixelLayout, Raster, RasterPlane, Transfer, YuvEncoding, YuvMatrix,
    hdr,
};

use ariadne_read::PEAK;
use ariadne_read::pixels::Glow;

use crate::roll::Quad;
use crate::shine::Lit;

/// 找显卡、开设备，只做一次。
///
/// 交给 Slint 自动做的话，它会把 Vulkan 和 DX12 都加载并探测两遍，窗口要晚一两秒才出来。
/// 所以一次只试一种；`WGPU_BACKEND` 可以指定。
///
/// `glass`：窗口要能透出后面的云母背景。Windows 上只有 DX12 走 DirectComposition 时画面才能带
/// 透明，所以先试它；返回的第二项是有没有做到。
pub fn start(glass: bool) -> Result<(WGPUConfiguration, bool), String> {
    let order = match wgpu::Backends::from_env() {
        Some(b) if !b.is_empty() => vec![(b, false)],
        _ => {
            let dx = glass.then_some((wgpu::Backends::DX12, true));
            let plain = [wgpu::Backends::VULKAN, wgpu::Backends::PRIMARY];
            dx.into_iter()
                .chain(plain.map(|b| (b, false)))
                .collect::<Vec<_>>()
        }
    };
    quicken();
    let mut why = String::from(t!("没有可用的显卡"));
    for (i, (backends, glass)) in order.iter().enumerate() {
        let last = i + 1 == order.len();
        match pollster::block_on(open(*backends, *glass, last)) {
            Ok(c) => return Ok((c, *glass)),
            Err(e) => why = e,
        }
    }
    Err(why)
}

/// DX12 上启动最慢的两件事：把用不上的显卡也初始化一遍，还有现编译着色器。只开 Windows 认为性能
/// 最高的那块（系统的“图形设置”里给这个程序指定过就用指定的），编好的着色器留着下次用。
fn quicken() {
    #[cfg(windows)]
    {
        let _ = wgpu::hal::dx12::TUNING.set(wgpu::hal::dx12::Tuning {
            one_adapter: true,
            shader_cache: crate::memory::Memory::place().map(|p| p.with_file_name("shaders")),
            // 下面那一层留给窗口自己的背景（src/frame/corner.rs）。
            above: true,
        });
    }
}

async fn open(
    backends: wgpu::Backends,
    glass: bool,
    software_ok: bool,
) -> Result<WGPUConfiguration, String> {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.flags = wgpu::InstanceFlags::empty().with_env();
    desc.backends = backends;
    // 默认会先去 PATH 里找 dxcompiler.dll，找到谁家的都用；只用系统自带的编译器。
    desc.backend_options.dx12.shader_compiler = wgpu::Dx12Compiler::Fxc;
    if glass {
        desc.backend_options.dx12.presentation_system = wgpu::Dx12SwapchainKind::DxgiFromVisual;
        // 系统的编译器优化起来很慢，窗口要晚出来一百多毫秒；显卡驱动反正会再优化一遍。
        desc.flags |= wgpu::InstanceFlags::DEBUG;
    }
    let instance = wgpu::Instance::new(desc);
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        })
        .await
        .map_err(|e| tf!("没有可用的显卡：{why}", why = e))?;
    if !software_ok && adapter.get_info().device_type == wgpu::DeviceType::Cpu {
        return Err(t!("仅有软件模拟的显卡").into());
    }
    // 三维模型要一次读好几块大数据，显卡给多少就要多少。
    let most = adapter.limits();
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            label: Some("ariadne"),
            // 默认会一次预留几百 MB；画面不大也不多，按需要拿就行。
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            // 默认上限的贴图边长不够放照片。
            required_limits: wgpu::Limits {
                max_texture_dimension_2d: crate::pixels::MAX_SIDE,
                max_storage_buffers_per_shader_stage: most
                    .max_storage_buffers_per_shader_stage
                    .min(8),
                max_storage_buffer_binding_size: most.max_storage_buffer_binding_size,
                max_buffer_size: most.max_buffer_size,
                ..wgpu::Limits::downlevel_defaults()
            },
            ..Default::default()
        })
        .await
        .map_err(|e| tf!("无法初始化显卡：{why}", why = e))?;
    crate::anew::watch(&device);
    crate::glass::meet(&adapter.get_info(), &device, &queue);
    crate::scene::install(
        instance.clone(),
        adapter.clone(),
        device.clone(),
        queue.clone(),
    );
    Ok(WGPUConfiguration::Manual {
        instance,
        adapter,
        device,
        queue,
    })
}

pub struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipe: wgpu::RenderPipeline,
    /// 画成浮点的那种，给开着 HDR 的显示器。
    lit_pipe: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    uniforms: wgpu::Buffer,
    planes: Vec<wgpu::Texture>,
    belt: Option<Belt>,
    out: Outputs,
    lit: Vec<Lit>,
    quads: Option<Quads>,
}

/// 往显卡传画面用的内存，几块轮流写。每帧现开的话，DX12 上 4K 的一帧要花十几毫秒，会丢帧。
struct Belt {
    /// 一帧要多少字节；画面大小变了就换一套。
    size: u64,
    belt: wgpu::util::StagingBelt,
}

/// 传给显卡时每行的字节数：要凑成 256 的倍数。
fn row_bytes(p: &RasterPlane, sample: usize) -> usize {
    (p.width as usize * sample).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as usize)
}

/// 轮流写的输出：界面可能还在用上一张。
#[derive(Default)]
struct Outputs {
    textures: Vec<wgpu::Texture>,
    next: usize,
}

const OUTPUTS: usize = 3;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const LIT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

impl Gpu {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Gpu {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ariadne yuv"),
            source: wgpu::ShaderSource::Wgsl(include_str!("yuv.wgsl").into()),
        });
        let plane = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Uint,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ariadne yuv"),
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
                plane(1),
                plane(2),
                plane(3),
            ],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ariadne yuv"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipe = |format: wgpu::TextureFormat| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("ariadne yuv"),
                layout: Some(&pl),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("fs"),
                    compilation_options: Default::default(),
                    targets: &[Some(format.into())],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let (pipe, lit_pipe) = (pipe(FORMAT), pipe(LIT));
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ariadne yuv"),
            size: size_of::<[u32; UNIFORMS]>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Gpu {
            device,
            queue,
            pipe,
            lit_pipe,
            layout,
            uniforms,
            planes: Vec::new(),
            belt: None,
            out: Outputs::default(),
            lit: Vec::new(),
            quads: None,
        }
    }

    pub fn device(&self) -> (&wgpu::Device, &wgpu::Queue) {
        (&self.device, &self.queue)
    }

    /// 按顺序叠画方块（见 [Quad]），底色是 `back`。
    pub fn draw(&mut self, quads: &[Quad], size: (u32, u32), back: [f32; 3]) -> wgpu::Texture {
        self.quads
            .get_or_insert_with(|| Quads::new(&self.device))
            .draw(&self.device, &self.queue, quads, size, back)
    }

    /// 转好的贴图；这种画面不适合走显卡（带透明、少见的色彩矩阵）时为 `None`。
    ///
    /// `lit`：比白更亮、比 sRGB 更艳的都留着，光乘上这个数（见 `shine.rs`）。
    pub fn convert(
        &mut self,
        r: &Raster,
        o: Orientation,
        lit: Option<f32>,
        grade: [f32; 3],
    ) -> Option<wgpu::Texture> {
        let PixelLayout::Yuv(e) = r.layout else {
            return None;
        };
        let [y, cb, cr] = r.planes.get(..3)? else {
            return None;
        };
        let odd = matches!(e.matrix, YuvMatrix::Identity | YuvMatrix::YCgCo);
        let max = self.device.limits().max_texture_dimension_2d;
        if e.alpha || odd || r.width.max(r.height) > max {
            return None;
        }
        let format = if e.bits > 8 {
            wgpu::TextureFormat::R16Uint
        } else {
            wgpu::TextureFormat::R8Uint
        };
        let bytes = e.sample_bytes();
        let size = [y, cb, cr]
            .iter()
            .map(|p| (row_bytes(p, bytes) * p.height as usize) as u64)
            .sum();
        if self.belt.as_ref().is_none_or(|b| b.size != size) {
            self.belt = Some(Belt {
                size,
                belt: wgpu::util::StagingBelt::new(self.device.clone(), size),
            });
        }
        let mut enc = self.device.create_command_encoder(&Default::default());
        for (i, p) in [y, cb, cr].into_iter().enumerate() {
            self.upload(&mut enc, i, p, format, bytes)?;
        }
        if let Some(b) = &mut self.belt {
            b.belt.finish();
        }
        self.queue.write_buffer(
            &self.uniforms,
            0,
            bytemuck::cast_slice(&uniforms(r, e, cb, o, lit.unwrap_or(0.0), grade)),
        );
        let (w, h) = o.display_size(r.width, r.height);
        let format = if lit.is_some() { LIT } else { FORMAT };
        if self.out.fit(&self.device, w, h, format) {
            // 换了一批贴图。
            self.lit = self
                .out
                .textures
                .iter()
                .filter(|_| lit.is_some())
                .map(|t| Lit::new(&self.device, t.clone()))
                .collect();
        }
        let target = self.out.next();
        let view = |t: &wgpu::Texture| t.create_view(&wgpu::TextureViewDescriptor::default());
        let planes: Vec<_> = self.planes.iter().map(view).collect();
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ariadne yuv"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&planes[0]),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&planes[1]),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&planes[2]),
                },
            ],
        });
        let out = view(&target);
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ariadne yuv"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &out,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(if lit.is_some() {
                &self.lit_pipe
            } else {
                &self.pipe
            });
            pass.set_bind_group(0, &bind, &[]);
            pass.draw(0..3, 0..1);
        }
        self.queue.submit([enc.finish()]);
        // 显卡抄完以后，这块内存回来接着用。
        if let Some(b) = &mut self.belt {
            b.belt.recall();
        }
        Some(self.lit.get(self.out.next).map_or(target, Lit::texture))
    }

    /// 比普通屏幕更亮、更艳的一幅静态画面传给显卡。
    pub fn upload_glow(&self, g: &Glow) -> Lit {
        use wgpu::util::DeviceExt;
        let desc = wgpu::TextureDescriptor {
            label: Some("ariadne glow"),
            size: wgpu::Extent3d {
                width: g.w,
                height: g.h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: LIT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        };
        let real = self.device.create_texture_with_data(
            &self.queue,
            &desc,
            wgpu::util::TextureDataOrder::LayerMajor,
            bytemuck::cast_slice(&g.data),
        );
        Lit::new(&self.device, real)
    }

    fn upload(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        i: usize,
        p: &RasterPlane,
        format: wgpu::TextureFormat,
        sample: usize,
    ) -> Option<()> {
        let size = wgpu::Extent3d {
            width: p.width,
            height: p.height,
            depth_or_array_layers: 1,
        };
        if self
            .planes
            .get(i)
            .is_none_or(|t| t.size() != size || t.format() != format)
        {
            let t = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("ariadne plane"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            self.planes.truncate(i);
            self.planes.push(t);
        }
        let used = p.width as usize * sample;
        debug_assert!(p.stride >= used);
        let row = row_bytes(p, sample);
        let len = NonZeroU64::new((row * p.height as usize) as u64)?;
        let align = NonZeroU64::new(u64::from(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT))?;
        let slice = self.belt.as_mut()?.belt.allocate(len, align);
        {
            let mut to = slice.get_mapped_range_mut().ok()?;
            for (k, line) in p.data.chunks(p.stride).take(p.height as usize).enumerate() {
                to.slice(k * row..k * row + used)
                    .copy_from_slice(&line[..used]);
            }
        }
        enc.copy_buffer_to_texture(
            wgpu::TexelCopyBufferInfo {
                buffer: slice.buffer(),
                layout: wgpu::TexelCopyBufferLayout {
                    offset: slice.offset(),
                    bytes_per_row: Some(row as u32),
                    rows_per_image: None,
                },
            },
            self.planes[i].as_image_copy(),
            size,
        );
        Some(())
    }
}

impl Outputs {
    /// 大小或格式变了就换一批，返回有没有换。
    fn fit(&mut self, device: &wgpu::Device, w: u32, h: u32, format: wgpu::TextureFormat) -> bool {
        let new = self
            .textures
            .first()
            .is_none_or(|t| (t.width(), t.height(), t.format()) != (w, h, format));
        if new {
            self.textures = (0..OUTPUTS)
                .map(|_| {
                    device.create_texture(&wgpu::TextureDescriptor {
                        label: Some("ariadne frame"),
                        size: wgpu::Extent3d {
                            width: w,
                            height: h,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format,
                        usage: wgpu::TextureUsages::TEXTURE_BINDING
                            | wgpu::TextureUsages::RENDER_ATTACHMENT
                            | wgpu::TextureUsages::COPY_SRC,
                        view_formats: &[],
                    })
                })
                .collect();
        }
        new
    }

    fn next(&mut self) -> wgpu::Texture {
        self.next = (self.next + 1) % OUTPUTS;
        self.textures[self.next].clone()
    }
}

/// 一次画完很多方块，每个方块是一个实例。
struct Quads {
    pipe: wgpu::RenderPipeline,
    bind: wgpu::BindGroup,
    size: wgpu::Buffer,
    boxes: wgpu::Buffer,
    out: Outputs,
}

impl Quads {
    fn new(device: &wgpu::Device) -> Quads {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ariadne quads"),
            source: wgpu::ShaderSource::Wgsl(include_str!("quads.wgsl").into()),
        });
        let attributes = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32];
        let pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("ariadne quads"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<Quad>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &attributes,
                })],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: FORMAT,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let size = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ariadne quads size"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ariadne quads"),
            layout: &pipe.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: size.as_entire_binding(),
            }],
        });
        Quads {
            bind,
            size,
            boxes: boxes(device, 1024),
            pipe,
            out: Outputs::default(),
        }
    }

    fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        quads: &[Quad],
        (w, h): (u32, u32),
        back: [f32; 3],
    ) -> wgpu::Texture {
        let bytes: &[u8] = bytemuck::cast_slice(quads);
        if self.boxes.size() < bytes.len() as u64 {
            self.boxes = boxes(device, quads.len().next_power_of_two());
        }
        queue.write_buffer(&self.boxes, 0, bytes);
        queue.write_buffer(
            &self.size,
            0,
            bytemuck::cast_slice(&[w as f32, h as f32, 0.0, 0.0]),
        );
        self.out.fit(device, w, h, FORMAT);
        let target = self.out.next();
        let view = target.create_view(&wgpu::TextureViewDescriptor::default());
        let [r, g, b] = back.map(f64::from);
        let mut enc = device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ariadne quads"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a: 1.0 }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipe);
            pass.set_bind_group(0, &self.bind, &[]);
            pass.set_vertex_buffer(0, self.boxes.slice(..));
            pass.draw(0..4, 0..quads.len() as u32);
        }
        queue.submit([enc.finish()]);
        target
    }
}

/// 亮度、对比度、鲜艳程度都不动。
pub const SAME: [f32; 3] = [0.0, 1.0, 1.0];

/// 显卡那条路不认的画面，照同样的算法调颜色。
pub fn regrade(rgba: &mut [u8], [bright, contrast, vivid]: [f32; 3]) {
    if [bright, contrast, vivid] == SAME {
        return;
    }
    for p in rgba.chunks_exact_mut(4) {
        let c = [p[0], p[1], p[2]].map(f32::from);
        let grey = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        for (o, c) in p.iter_mut().zip(c) {
            let v = (grey + (c - grey) * vivid - 127.5) * contrast + 127.5;
            *o = (v + bright * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
}

fn boxes(device: &wgpu::Device, count: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("ariadne quads"),
        size: (count * size_of::<Quad>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// `yuv.wgsl` 里的 `U` 有多少个数。
const UNIFORMS: usize = 36;

fn uniforms(
    r: &Raster,
    e: YuvEncoding,
    cb: &RasterPlane,
    o: Orientation,
    lit: f32,
    [bright, contrast, vivid]: [f32; 3],
) -> [u32; UNIFORMS] {
    let unit = f32::from(1u16 << (e.bits - 8));
    let max = f32::from(u16::MAX >> (16 - e.bits));
    // 亮度和色度各自的零点和跨度。
    let (y0, ys, c0, cs) = if e.full_range {
        (0.0, max, 128.0 * unit, max)
    } else {
        (16.0 * unit, 219.0 * unit, 128.0 * unit, 224.0 * unit)
    };
    let mut u = [0u32; UNIFORMS];
    for (i, m) in e.matrix.to_rgb().into_iter().enumerate() {
        // 调亮度、对比度、鲜艳程度也是一次线性的换算，并在一起算。
        let c = contrast * vivid;
        let k = [m[0] / ys * contrast, m[1] / cs * c, m[2] / cs * c];
        let off = -(k[0] * y0 + (k[1] + k[2]) * c0) + 0.5 * (1.0 - contrast) + bright;
        for (j, v) in [k[0], k[1], k[2], off].into_iter().enumerate() {
            u[i * 4 + j] = v.to_bits();
        }
    }
    let (dx, dy) = (f32::from(cb.h_div.max(1)), f32::from(cb.v_div.max(1)));
    let site = |first: bool, last: bool, d: f32| {
        if first {
            0.0
        } else if last {
            d - 1.0
        } else {
            (d - 1.0) / 2.0
        }
    };
    let (turn, flip) = o.to_rotation_flip();
    u[12] = (r.width as f32).to_bits();
    u[13] = (r.height as f32).to_bits();
    u[14] = dx.to_bits();
    u[15] = dy.to_bits();
    u[16] = site(e.cosited_x, e.right_x, dx).to_bits();
    u[17] = site(e.cosited_y, e.bottom_y, dy).to_bits();
    u[18] = u32::from(turn);
    u[19] = u32::from(flip);
    for (i, m) in hdr::to_bt709(e.colour.primaries).into_iter().enumerate() {
        for (j, v) in m.into_iter().enumerate() {
            u[20 + i * 4 + j] = v.to_bits();
        }
    }
    u[23] = if e.colour.is_hdr() { PEAK } else { 1.0 }.to_bits();
    u[32] = match e.colour.transfer {
        _ if e.colour == HdrEncoding::SRGB => 4,
        Transfer::Srgb => 0,
        Transfer::Linear => 1,
        Transfer::Pq => 2,
        Transfer::Hlg => 3,
    };
    u[33] = lit.to_bits();
    u
}

/// 测试用 Windows 自带的软件显卡，不占用真的那块。
#[cfg(test)]
pub fn soft() -> Option<(wgpu::Device, wgpu::Queue)> {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::DX12;
    let instance = wgpu::Instance::new(desc);
    let ask = instance.request_adapter(&wgpu::RequestAdapterOptions {
        force_fallback_adapter: true,
        ..Default::default()
    });
    let Ok(adapter) = pollster::block_on(ask) else {
        eprintln!("没有软件显卡，跳过");
        return None;
    };
    let card = pollster::block_on(adapter.request_device(&Default::default())).ok()?;
    card.0
        .set_device_lost_callback(|why, said| eprintln!("软件显卡中途丢了：{why:?} {said}"));
    Some(card)
}

/// 贴图里每个像素的四个字节，一行一行。显卡中途丢了就没有：GitHub 的机器上，软件显卡画玻璃时会这样。
#[cfg(test)]
pub fn read_back(device: &wgpu::Device, queue: &wgpu::Queue, t: &wgpu::Texture) -> Option<Vec<u8>> {
    let (w, h) = (t.width(), t.height());
    let row = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(row * h),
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
    let (told, got) = std::sync::mpsc::channel();
    buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = told.send(r.is_ok());
    });
    device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
    got.recv().ok().filter(|ok| *ok)?;
    let all = buffer.slice(..).get_mapped_range().ok()?;
    let rows = all.chunks(row as usize);
    Some(rows.flat_map(|l| l[..w as usize * 4].to_vec()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use specular_core::{Primaries, yuv};

    fn plane(w: u32, h: u32, div: u8, bits: u8, f: impl Fn(u32, u32) -> u16) -> RasterPlane {
        let wide = bits > 8;
        let mut data = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let v = f(x, y);
                if wide {
                    data.extend(v.to_ne_bytes());
                } else {
                    data.push(v as u8);
                }
            }
        }
        RasterPlane {
            width: w,
            height: h,
            stride: w as usize * if wide { 2 } else { 1 },
            h_div: div,
            v_div: div,
            data,
        }
    }

    fn read(gpu: &Gpu, t: &wgpu::Texture) -> Vec<u8> {
        read_back(&gpu.device, &gpu.queue, t).unwrap()
    }

    /// 留着高光的那种也一样：线性的光差不到百分之一。
    fn lit_matches(gpu: &mut Gpu, r: &Raster, rgb: &[u8], c: HdrEncoding) {
        let shown = gpu
            .convert(r, Orientation::NORMAL, Some(2.5), SAME)
            .unwrap();
        assert_eq!(shown.format(), FORMAT, "Slint 只收这种");
        let got = crate::shine::read(&gpu.device, &gpu.queue, &gpu.out.textures[gpu.out.next]);
        let ink = ariadne_read::colour::Ink::coded(c);
        for (p, g) in rgb.chunks_exact(8).zip(got) {
            let w = [0, 2, 4].map(|i| u16::from_ne_bytes([p[i], p[i + 1]]));
            let want = ink.light_of_words(w).map(|v| v * 2.5);
            let most = want.iter().fold(1.0f32, |a, v| a.max(v.abs()));
            for (g, w) in g.iter().zip(want) {
                let l = hdr::srgb_to_linear(g.abs()).copysign(*g);
                assert!((l - w).abs() < 0.012 * most, "{c:?}：{l} 应该是 {w}");
            }
        }
    }

    /// 显卡转出来的颜色和 CPU 精确算的一样：普通、广色域、PQ、HLG，8 位和 10 位。
    #[test]
    fn colours_match_the_cpu() {
        let Some((device, queue)) = soft() else {
            return;
        };
        let mut gpu = Gpu::new(device, queue);
        for transfer in [
            Transfer::Srgb,
            Transfer::Linear,
            Transfer::Pq,
            Transfer::Hlg,
        ] {
            for primaries in [Primaries::Bt709, Primaries::DisplayP3, Primaries::Bt2020] {
                for bits in [8, 10] {
                    let e = YuvEncoding {
                        matrix: YuvMatrix::Bt2020,
                        full_range: false,
                        bits,
                        cosited_x: true,
                        cosited_y: false,
                        bottom_y: false,
                        right_x: false,
                        alpha: false,
                        colour: HdrEncoding {
                            transfer,
                            primaries,
                        },
                    };
                    let k = 1u16 << (bits - 8);
                    let r = Raster {
                        width: 64,
                        height: 32,
                        origin: (0, 0),
                        scale: 1,
                        layout: PixelLayout::Yuv(e),
                        planes: vec![
                            plane(64, 32, 1, bits, |x, y| (16 + (x * 3 + y) as u16) * k),
                            plane(32, 16, 2, bits, |x, _| (96 + 2 * x as u16) * k),
                            plane(32, 16, 2, bits, |_, y| (100 + 4 * y as u16) * k),
                        ],
                        truncated: false,
                    };
                    let t = gpu.convert(&r, Orientation::NORMAL, None, SAME).unwrap();
                    let got = read(&gpu, &t);
                    let rgb = yuv::to_rgb(&r).unwrap();
                    let want: Vec<u8> = if rgb.layout == PixelLayout::Rgba {
                        rgb.planes[0].data.to_vec()
                    } else {
                        rgb.planes[0]
                            .data
                            .chunks_exact(8)
                            .flat_map(|p| hdr::wide_to_srgb8(rgb.layout, p, PEAK))
                            .collect()
                    };
                    let worst = got.iter().zip(&want).map(|(a, b)| a.abs_diff(*b)).max();
                    assert!(worst <= Some(1), "{e:?}: 差 {worst:?}");
                    if let PixelLayout::Rgba16(c) = rgb.layout
                        && c != HdrEncoding::SRGB
                    {
                        lit_matches(&mut gpu, &r, &rgb.planes[0].data, c);
                    }
                }
            }
        }
    }
}
