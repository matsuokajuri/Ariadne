//! 画玻璃用的着色器。一种组合编译一次要半秒到一秒，第一次点开菜单时才编就会顿一下，
//! 所以一启动就在后台编好；用到时还没好的，只等那一种。编好的由显卡接口那边存到盘上，
//! 下次启动直接读。

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use slint::wgpu_30::wgpu;

use super::view::Parts;

/// 界面最后画到的格式，和自己另开的图（滚动区、淡出的东西也是这种）的格式。
pub const WINDOW: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;
pub const PLAIN: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// 有正有负的。
pub const SIGNED: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// 后台最多用几个线程。
const HANDS: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pipe {
    /// 一块玻璃。
    Lens(Parts),
    /// 滑块、开关上的那颗。
    Knob,
    /// `page.wgsl` 里的各步。
    Page(&'static str),
}

type Key = (wgpu::TextureFormat, Pipe);
type Cell = Arc<OnceLock<wgpu::RenderPipeline>>;

pub struct Pipes {
    device: wgpu::Device,
    /// 一格参数、取样方式，加四张图或一张图。
    pub bind: wgpu::BindGroupLayout,
    pub small: wgpu::BindGroupLayout,
    layout: wgpu::PipelineLayout,
    small_layout: wgpu::PipelineLayout,
    lens: OnceLock<wgpu::ShaderModule>,
    knob: OnceLock<wgpu::ShaderModule>,
    page: OnceLock<wgpu::ShaderModule>,
    made: Mutex<HashMap<Key, Cell>>,
    /// 哪几档已经在后台编过：只磨砂、折射。
    begun: [AtomicBool; 2],
}

/// 窗口用的那一套。
static MAIN: Mutex<Option<Arc<Pipes>>> = Mutex::new(None);

/// 有了显卡就先编起来，编过的不再编。`bends` 是玻璃要不要折射。
pub fn prepare(device: &wgpu::Device, bends: bool) {
    let pipes = main(device);
    if !pipes.begun[usize::from(bends)].swap(true, Ordering::Relaxed) {
        make(pipes, likely(bends));
    }
}

/// 只编按钮和开关用得到的，最慢的在前。安装程序只有这两样，没有地方留着编好的，每次都要编。
#[allow(dead_code)]
pub fn prepare_few(device: &wgpu::Device) {
    make(main(device), few());
}

/// [`prepare_few`] 的都编好了没有。
#[allow(dead_code)]
pub fn few_made() -> bool {
    let main = MAIN.lock().unwrap_or_else(PoisonError::into_inner);
    main.as_ref().is_some_and(|p| {
        let made = p.made.lock().unwrap_or_else(PoisonError::into_inner);
        let done = |k: &Key| made.get(k).is_some_and(|c| c.get().is_some());
        few().iter().all(done)
    })
}

fn few() -> Vec<Key> {
    let lit = Parts {
        lit: true,
        ..Parts::default()
    };
    let face = Parts { face: true, ..lit };
    let plain = Parts { lit: false, ..face };
    let mut keys = vec![(WINDOW, Pipe::Lens(face))];
    keys.extend(["half_", "thrown", "laid"].map(|p| (WINDOW, Pipe::Page(p))));
    keys.extend(["shrunk", "mirrored"].map(|p| (PLAIN, Pipe::Page(p))));
    keys.push((WINDOW, Pipe::Knob));
    let more = [lit, plain];
    keys.extend(more.map(|p| (WINDOW, Pipe::Lens(p))));
    keys
}

/// 窗口的那一套，还没有就建起来。
fn main(device: &wgpu::Device) -> Arc<Pipes> {
    let mut main = MAIN.lock().unwrap_or_else(PoisonError::into_inner);
    match &*main {
        Some(p) if p.device == *device => Arc::clone(p),
        _ => Arc::clone(main.insert(Arc::new(Pipes::new(device)))),
    }
}

/// 在后台编。
fn make(pipes: Arc<Pipes>, todo: Vec<Key>) {
    let todo: Arc<[Key]> = todo.into();
    let next = Arc::new(AtomicUsize::new(0));
    let hands = std::thread::available_parallelism().map_or(1, |n| n.get() / 2);
    for _ in 0..hands.clamp(1, HANDS) {
        let (pipes, todo, next) = (Arc::clone(&pipes), Arc::clone(&todo), Arc::clone(&next));
        specular_thread::spawn("ariadne-glass", move || {
            while let Some(k) = todo.get(next.fetch_add(1, Ordering::Relaxed)) {
                pipes.get(k.0, k.1);
            }
        });
    }
}

/// 界面会用到的，先用到的在前。窗口的格式全部在前：同一种组合换个格式不用再编，几毫秒就好。
fn likely(bends: bool) -> Vec<Key> {
    let none = Parts::default();
    let lit = Parts { lit: true, ..none };
    let face = Parts { face: true, ..lit };
    let plain = Parts { lit: false, ..face };
    let frame = Parts {
        frame: true,
        ..face
    };
    let radial = Parts {
        bend: true,
        ..frame
    };
    let blob = Parts {
        blob: true,
        ..frame
    };
    let pass = |p: Parts| Parts { pass: true, ..p };
    let mut lens = vec![lit, face, blob, plain, pass(frame)];
    lens.extend(if bends {
        vec![radial, pass(radial), frame, pass(face)]
    } else {
        vec![pass(plain), frame]
    });
    // 挨着的两块涨大以后会融到一起。
    lens.extend([face, plain, lit].map(|p| Parts { near: true, ..p }));
    let mut keys = vec![
        (WINDOW, Pipe::Page("half_")),
        (PLAIN, Pipe::Page("shrunk")),
        (PLAIN, Pipe::Page("mirrored")),
        (WINDOW, Pipe::Page("thrown")),
        (WINDOW, Pipe::Knob),
    ];
    for format in [WINDOW, PLAIN] {
        keys.extend(lens.iter().map(|p| (format, Pipe::Lens(*p))));
    }
    keys.extend([
        (PLAIN, Pipe::Knob),
        (PLAIN, Pipe::Page("thrown")),
        (WINDOW, Pipe::Page("laid")),
        (PLAIN, Pipe::Page("laid")),
        (WINDOW, Pipe::Page("inlaid")),
        (WINDOW, Pipe::Page("soft")),
        (WINDOW, Pipe::Page("faded")),
        (WINDOW, Pipe::Page("taken")),
        (SIGNED, Pipe::Page("added")),
        (SIGNED, Pipe::Page("half_")),
    ]);
    keys
}

impl Pipes {
    /// 窗口那块显卡的就用窗口那一套，别的另起一套。
    pub fn of(device: &wgpu::Device) -> Arc<Pipes> {
        let main = MAIN.lock().unwrap_or_else(PoisonError::into_inner);
        match &*main {
            Some(p) if p.device == *device => Arc::clone(p),
            _ => Arc::new(Pipes::new(device)),
        }
    }

    fn new(device: &wgpu::Device) -> Pipes {
        let picture = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let binds = |pictures: std::ops::Range<u32>| {
            let mut entries = vec![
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
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ];
            entries.extend(pictures.map(picture));
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("ariadne glass"),
                entries: &entries,
            })
        };
        let layout = |bind| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("ariadne glass"),
                bind_group_layouts: &[Some(bind)],
                immediate_size: 0,
            })
        };
        let (bind, small) = (binds(2..6), binds(2..3));
        Pipes {
            layout: layout(&bind),
            small_layout: layout(&small),
            bind,
            small,
            device: device.clone(),
            lens: OnceLock::new(),
            knob: OnceLock::new(),
            page: OnceLock::new(),
            made: Mutex::default(),
            begun: Default::default(),
        }
    }

    /// 后台正在编的就等它编完，还没轮到的自己编。
    pub fn get(&self, format: wgpu::TextureFormat, pipe: Pipe) -> wgpu::RenderPipeline {
        let cell = {
            let mut made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
            Arc::clone(made.entry((format, pipe)).or_default())
        };
        cell.get_or_init(|| self.build(format, pipe)).clone()
    }

    fn build(&self, format: wgpu::TextureFormat, pipe: Pipe) -> wgpu::RenderPipeline {
        let module = |kept: &OnceLock<wgpu::ShaderModule>, code: &'static str| {
            kept.get_or_init(|| {
                self.device
                    .create_shader_module(wgpu::ShaderModuleDescriptor {
                        label: Some("ariadne glass"),
                        source: wgpu::ShaderSource::Wgsl(code.into()),
                    })
            })
            .clone()
        };
        let (whole, small) = (&self.layout, &self.small_layout);
        let mut constants = Vec::new();
        let (layout, module, entry, mixed) = match pipe {
            Pipe::Lens(parts) => {
                constants.extend(parts.constants());
                let m = module(&self.lens, include_str!("lens.wgsl"));
                (whole, m, "fs", true)
            }
            Pipe::Knob => {
                let m = module(&self.knob, include_str!("knob.wgsl"));
                (whole, m, "fs", true)
            }
            Pipe::Page(step) => {
                let m = module(&self.page, include_str!("page.wgsl"));
                match step {
                    "thrown" | "laid" => (small, m, step, true),
                    "inlaid" => (whole, m, step, true),
                    "mirrored" | "soft" | "added" | "faded" => (whole, m, step, false),
                    _ => (small, m, step, false),
                }
            }
        };
        let target = wgpu::ColorTargetState {
            format,
            blend: mixed.then_some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            write_mask: wgpu::ColorWrites::ALL,
        };
        self.device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("ariadne glass"),
                layout: Some(layout),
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
                    entry_point: Some(entry),
                    compilation_options: wgpu::PipelineCompilationOptions {
                        constants: &constants,
                        ..Default::default()
                    },
                    targets: &[Some(target)],
                }),
                multiview_mask: None,
                cache: None,
            })
    }
}
