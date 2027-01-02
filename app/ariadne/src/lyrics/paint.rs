//! 在显卡上画歌词：字的图只做一次，以后每帧只管它们在哪、什么颜色。

use ariadne_read::lyric::Picture;
use std::ops::Range;
use std::sync::atomic::{AtomicU32, Ordering};

use slint::wgpu_30::wgpu;

/// 一块字，或者它的描边、影子、光。
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Sprite {
    /// 左、上、右、下，像素。
    pub place: [f32; 4],
    pub uv: [f32; 4],
    /// 唱过的和没唱的颜色；画光时是远处的和近处的。没有乘过透明度。
    pub inks: [[f32; 4]; 2],
    /// 左右两边各在渐变的几分之几。
    pub along: [f32; 2],
    /// 光有多亮；0 是画字。
    pub light: f32,
    /// 图在哪一张里。
    pub sheet: u32,
}

/// 要画的一帧：按顺序叠的图，其中几段要先单独画好，再一起变淡。
#[derive(Default)]
pub struct Canvas {
    sprites: Vec<Sprite>,
    /// 从第几张到第几张、；紧接着的那张是整段，位置是它盖住的地方。
    groups: Vec<(u32, u32)>,
}

impl Canvas {
    pub fn clear(&mut self) {
        self.sprites.clear();
        self.groups.clear();
    }

    pub fn push(&mut self, s: Sprite) {
        self.sprites.push(s);
    }

    pub fn len(&self) -> usize {
        self.sprites.len()
    }

    /// 第 `from` 张以后的这些合在一起，浓淡从 `inks[0]` 到 `inks[1]`，在横着的 `edge` 之间渐变。
    pub fn group(&mut self, from: usize, inks: [f32; 2], edge: [f32; 2]) {
        let own = self.sprites[from..].iter().map(|s| s.place);
        let all = own.reduce(|a, b| {
            [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]
        });
        if let Some(place) = all {
            self.groups.push((from as u32, self.sprites.len() as u32));
            self.sprites.push(Sprite {
                place,
                inks: inks.map(|a| [0.0, 0.0, 0.0, a]),
                along: [place[0], place[2]].map(|x| (x - edge[0]) / (edge[1] - edge[0])),
                ..Sprite::default()
            });
        }
    }
}

/// 一张图放在哪儿。
#[derive(Clone, Copy, Debug)]
pub struct Spot {
    sheet: u32,
    /// 第一张的左上角、宽和高，占整张的几分之几。
    at: [f32; 4],
    /// 盖住字的哪一块。
    pub place: [f64; 4],
}

impl Spot {
    /// 第 `level` 张，画在 `place`。
    pub fn sprite(&self, level: usize, place: [f32; 4]) -> Sprite {
        let [x, y, w, h] = self.at;
        let y = y + h * level as f32;
        Sprite {
            place,
            uv: [x, y, x + w, y + h],
            sheet: self.sheet,
            ..Sprite::default()
        }
    }
}

/// 一大张，很多小图挤在一起。
struct Sheet {
    texture: wgpu::Texture,
    bind: wgpu::BindGroup,
    bytes: usize,
    /// 一层一层的架子：上边在哪、多高、放到哪儿了。
    shelves: Vec<[u32; 3]>,
}

const SIDE: u32 = 2048;
/// 这么多张还不够就全部重来：早就滚过去的那些不要了。
const MOST: usize = 8;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const OUTPUTS: usize = 3;

pub struct Painter {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipe: wgpu::RenderPipeline,
    grouped: wgpu::RenderPipeline,
    whole: wgpu::RenderPipeline,
    sheet_layout: wgpu::BindGroupLayout,
    plain_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    screen: wgpu::Buffer,
    screen_bind: wgpu::BindGroup,
    sprites: wgpu::Buffer,
    sheets: Vec<Sheet>,
    /// 换过几次：以前放进来的图都不在了。
    pub age: u32,
    /// 先画在这里，再换成界面要的样子。
    draft: Option<(wgpu::Texture, wgpu::BindGroup)>,
    /// 要一起变淡的先画在这里。
    aside: Option<(wgpu::Texture, wgpu::BindGroup)>,
    out: Vec<wgpu::Texture>,
    next: usize,
}

fn sprites(device: &wgpu::Device, count: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("ariadne lyrics"),
        size: (count * size_of::<Sprite>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// 每次都不一样：换了显卡，以前那块的图也不会当成还在。
fn age() -> u32 {
    static AGE: AtomicU32 = AtomicU32::new(0);
    AGE.fetch_add(1, Ordering::Relaxed)
}

impl Painter {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Painter {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ariadne lyrics"),
            source: wgpu::ShaderSource::Wgsl(include_str!("sing.wgsl").into()),
        });
        let attributes = wgpu::vertex_attr_array![
            0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Float32x2, 5 => Float32
        ];
        let texture = wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = |entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("ariadne lyrics"),
                entries,
            })
        };
        let screen_layout = layout(&[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }]);
        let sheet_layout = layout(&[
            texture,
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ]);
        let plain_layout = layout(&[texture]);
        let pipe = |vs: &str, fs: &str, groups: &[Option<&wgpu::BindGroupLayout>]| {
            let sprites = groups.len() > 1;
            let whole = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("ariadne lyrics"),
                bind_group_layouts: groups,
                immediate_size: 0,
            });
            let layout = [Some(wgpu::VertexBufferLayout {
                array_stride: size_of::<Sprite>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &attributes,
            })];
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("ariadne lyrics"),
                layout: Some(&whole),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers: if sprites { &layout } else { &[] },
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: FORMAT,
                        blend: sprites.then_some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let grouped = [Some(&screen_layout), Some(&plain_layout)];
        let grouped = pipe("vs", "fs_group", &grouped);
        let whole = pipe("vs_whole", "fs_whole", &[Some(&plain_layout)]);
        let pipe = pipe("vs", "fs", &[Some(&screen_layout), Some(&sheet_layout)]);
        let screen = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ariadne lyrics"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let screen_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ariadne lyrics"),
            layout: &screen_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: screen.as_entire_binding(),
            }],
        });
        Painter {
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("ariadne lyrics"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            sprites: sprites(device, 512),
            device: device.clone(),
            queue: queue.clone(),
            pipe,
            grouped,
            whole,
            sheet_layout,
            plain_layout,
            screen,
            screen_bind,
            sheets: Vec::new(),
            age: age(),
            draft: None,
            aside: None,
            out: Vec::new(),
            next: 0,
        }
    }

    /// 放进来的图太多了就全部扔掉，返回有没有扔。一帧里只在开头问一次。
    pub fn tidy(&mut self) -> bool {
        let full = self.sheets.len() > MOST;
        if full {
            self.sheets.clear();
            self.age = age();
        }
        full
    }

    /// 放一张图。大得显卡放不下的没有。
    pub fn put(&mut self, p: &Picture) -> Option<Spot> {
        let (w, h) = (p.w as u32, (p.h * p.levels) as u32);
        let most = self.device.limits().max_texture_dimension_2d;
        if w == 0 || h == 0 || w.max(h) > most {
            return None;
        }
        let found = self.sheets.iter_mut().enumerate().find_map(|(i, s)| {
            let at = (s.bytes == p.bytes).then(|| s.take(w, h)).flatten()?;
            Some((i, at))
        });
        let (i, (x, y)) = match found {
            Some(f) => f,
            None => {
                let sheet = self.sheet(w.max(SIDE).min(most), h.max(SIDE).min(most), p.bytes);
                self.sheets.push(sheet);
                let i = self.sheets.len() - 1;
                (i, self.sheets[i].take(w, h)?)
            }
        };
        let t = &self.sheets[i].texture;
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: t,
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            &p.data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * p.bytes as u32),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        let (tw, th) = (t.width() as f32, t.height() as f32);
        Some(Spot {
            sheet: i as u32,
            at: [x as f32 / tw, y as f32 / th, w as f32 / tw, p.h as f32 / th],
            place: [p.place.x0, p.place.y0, p.place.x1, p.place.y1],
        })
    }

    fn sheet(&self, w: u32, h: u32, bytes: usize) -> Sheet {
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ariadne lyrics"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: if bytes == 2 {
                wgpu::TextureFormat::Rg8Unorm
            } else {
                wgpu::TextureFormat::R8Unorm
            },
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ariadne lyrics"),
            layout: &self.sheet_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(
                        &texture.create_view(&wgpu::TextureViewDescriptor::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        Sheet {
            texture,
            bind,
            bytes,
            shelves: Vec::new(),
        }
    }

    /// 大小换了就换一批。
    fn fit(&mut self, w: u32, h: u32) {
        let same = |t: &wgpu::Texture| (t.width(), t.height()) == (w, h);
        if self.draft.as_ref().is_some_and(|d| same(&d.0)) {
            return;
        }
        let new = |more: wgpu::TextureUsages| {
            self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("ariadne lyrics"),
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::RENDER_ATTACHMENT
                    | more,
                view_formats: &[],
            })
        };
        let own = || {
            let texture = new(wgpu::TextureUsages::empty());
            let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("ariadne lyrics"),
                layout: &self.plain_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(
                        &texture.create_view(&wgpu::TextureViewDescriptor::default()),
                    ),
                }],
            });
            Some((texture, bind))
        };
        let (draft, aside) = (own(), own());
        self.out = (0..OUTPUTS)
            .map(|_| new(wgpu::TextureUsages::COPY_SRC))
            .collect();
        (self.draft, self.aside) = (draft, aside);
    }

    /// 底是透明的。
    pub fn draw(&mut self, all: &Canvas, (w, h): (u32, u32)) -> Option<wgpu::Texture> {
        let most = self.device.limits().max_texture_dimension_2d;
        if w == 0 || h == 0 || w.max(h) > most {
            return None;
        }
        self.fit(w, h);
        let bytes: &[u8] = bytemuck::cast_slice(&all.sprites);
        if self.sprites.size() < bytes.len() as u64 {
            self.sprites = sprites(&self.device, all.len().next_power_of_two());
        }
        self.queue.write_buffer(&self.sprites, 0, bytes);
        let size = [w as f32, h as f32, 0.0, 0.0];
        self.queue
            .write_buffer(&self.screen, 0, bytemuck::cast_slice(&size));
        self.next = (self.next + 1) % OUTPUTS;
        let target = self.out[self.next].clone();
        let (draft, whole) = self.draft.as_ref()?;
        let (aside, grouped) = self.aside.as_ref()?;
        let mut enc = self.device.create_command_encoder(&Default::default());
        let clear = wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT);
        {
            let mut pass = begin(&mut enc, draft, clear);
            let mut from = 0;
            for &(a, b) in &all.groups {
                self.put_all(&mut pass, all, from..a);
                drop(pass);
                let mut apart = begin(&mut enc, aside, clear);
                self.put_all(&mut apart, all, a..b);
                drop(apart);
                pass = begin(&mut enc, draft, wgpu::LoadOp::Load);
                pass.set_pipeline(&self.grouped);
                pass.set_bind_group(0, &self.screen_bind, &[]);
                pass.set_bind_group(1, grouped, &[]);
                pass.set_vertex_buffer(0, self.sprites.slice(..));
                pass.draw(0..4, b..b + 1);
                from = b + 1;
            }
            self.put_all(&mut pass, all, from..all.len() as u32);
        }
        let mut pass = begin(&mut enc, &target, clear);
        pass.set_pipeline(&self.whole);
        pass.set_bind_group(0, whole, &[]);
        pass.draw(0..3, 0..1);
        drop(pass);
        self.queue.submit([enc.finish()]);
        Some(target)
    }

    fn put_all(&self, pass: &mut wgpu::RenderPass<'_>, all: &Canvas, range: Range<u32>) {
        if range.is_empty() {
            return;
        }
        pass.set_pipeline(&self.pipe);
        pass.set_bind_group(0, &self.screen_bind, &[]);
        pass.set_vertex_buffer(0, self.sprites.slice(..));
        let mut from = range.start;
        let own = &all.sprites[range.start as usize..range.end as usize];
        for run in own.chunk_by(|a, b| a.sheet == b.sheet) {
            let to = from + run.len() as u32;
            if let Some(s) = self.sheets.get(run[0].sheet as usize) {
                pass.set_bind_group(1, &s.bind, &[]);
                pass.draw(0..4, from..to);
            }
            from = to;
        }
    }
}

fn begin<'a>(
    enc: &'a mut wgpu::CommandEncoder,
    to: &wgpu::Texture,
    load: wgpu::LoadOp<wgpu::Color>,
) -> wgpu::RenderPass<'a> {
    let view = to.create_view(&wgpu::TextureViewDescriptor::default());
    enc.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("ariadne lyrics"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    })
}

impl Sheet {
    /// 找个空位，图和图之间隔一格。
    fn take(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        let (sw, sh) = (self.texture.width(), self.texture.height());
        let fits = |s: &&mut [u32; 3]| h <= s[1] && s[1] <= h * 5 / 4 + 8 && s[2] + w <= sw;
        if let Some(s) = self.shelves.iter_mut().filter(fits).min_by_key(|s| s[1]) {
            let x = s[2];
            s[2] += w + 1;
            return Some((x, s[0]));
        }
        let y = self.shelves.last().map_or(0, |s| s[0] + s[1] + 1);
        if y + h > sh || w > sw {
            return None;
        }
        self.shelves.push([y, h, w + 1]);
        Some((0, y))
    }
}
