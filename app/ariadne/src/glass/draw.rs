//! 把这一帧的玻璃画到窗口上：取下身后的画面，缩小几级，再一块块画。

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use slint::wgpu_30::wgpu;

use super::knob::KnobUniforms;
use super::pipes::{PLAIN, Pipe, Pipes, SIGNED};
use super::view::{Parts, Uniforms};

/// 一块长方形，像素：左、上、右、下。
pub type Room = [u32; 4];

/// 画什么。
pub enum Job {
    Lens {
        u: Box<Uniforms>,
        parts: Parts,
        /// 大块的磨砂先画成小图：几个像素一个点；0 是不用。
        texel: f64,
        /// 省着画：磨砂到边上也用小图。
        thrifty: bool,
    },
    Knob(Box<KnobUniforms>),
    /// 只取那一块的画面，什么也不画。
    Look,
    /// 记下 `at` 这一块现在的样子。
    Mark,
    /// 留下 `at` 这一块还没写字的样子，给这个编号的分段选择用。
    Bare(u32),
    /// 把记下以后画上去的变模糊：标准差；只露出哪一块（左、上、宽、高）和它的圆角。
    Soft {
        sigma: f32,
        seen: [f64; 4],
        radius: f32,
    },
    /// 留下 `at` 这一块画它以前的样子。
    Before,
    /// 整块画完了，把留下的盖回去几分：整块一起淡。
    Fade(f32),
    /// 一块东西投在四周的影子：标准差、圆角、往下挪多少、多深。`at` 是那块东西自己。
    Cast {
        sigma: f32,
        radius: f32,
        down: f32,
        alpha: f32,
    },
}

impl Job {
    /// 画的时候不看取来的画面。
    fn blind(&self) -> bool {
        self.noted() || matches!(self, Job::Cast { .. })
    }

    /// 自己不画玻璃，只记下或者改动已经画好的；不露出来也要做。
    pub fn noted(&self) -> bool {
        matches!(
            self,
            Job::Look | Job::Mark | Job::Bare(_) | Job::Soft { .. } | Job::Before | Job::Fade(_)
        )
    }
}

/// 一次绘制。
pub struct Shot {
    pub job: Job,
    /// 画布在窗口里：左、上、宽、高，像素。
    pub at: [f64; 4],
    /// 透过它看到的是从哪儿开始的画面：没有取整的左、上。
    pub page: [f64; 2],
    /// 画布放大了几倍。
    pub grow: f64,
    pub shown: f32,
    /// 画在哪几块里。
    pub rooms: Vec<Room>,
    /// 边上映出四周。
    pub mirror: Option<Mirror>,
    /// 要取画布以外多远的画面。
    pub reach: f64,
    /// 透出的不是现在的窗口，是 `Job::Look` 存下的那一张：对话框和它里面的玻璃都透出后面的页面，
    /// 看不见对话框自己（glass-dialog.tsx 的 `data-glass-skip`）。
    pub whole: bool,
    /// 面板在它的按钮那里不重新取，用按钮取到的（按钮的玻璃不该映进它自己打开的面板里），编号是哪颗按钮。
    pub keep: Option<(u32, Room)>,
    /// 取到的留一份，给编号是这个的面板用。
    pub hold: Option<(u32, Room)>,
    /// 先垫几块颜色。
    pub under: Vec<Under>,
    /// 画在图层里的：图层上的位置加上这么多，才是窗口上的。
    pub off: [i32; 2],
}

/// 玻璃底下的一块圆角的纯色。
pub struct Under {
    /// 中心和半宽、半高，像素。
    pub at: [f64; 4],
    pub radius: f64,
    pub color: [f32; 4],
    /// 窗口上也要有：开关的槽。不然只是透过玻璃才看得到：分段选择的镜片还没变清的时候，底下是
    /// 选中那格的底色（glass-lens.tsx 的 `paintTrack`）。
    pub laid: bool,
    /// 垫在字的底下：还没写字的样子留在这个编号下。
    pub bare: Option<u32>,
}

/// 四周的画面：画布往外多远（像素），画成多大一张，一个点是几个像素，旁边有哪几块玻璃和它们的圆角。
pub struct Mirror {
    pub reach: f64,
    pub size: [u32; 2],
    pub one: f64,
    pub near: Vec<(Room, f32)>,
}

/// 映出来的四周，一块玻璃一格，都放在一张图里；缩小到第几级为止（算上原来的）。
const MIRROR_LEVELS: u32 = 7;
/// 每格从这个数的倍数开始，缩到最小一级还是各占各的。
const TILE: u32 = 1 << (MIRROR_LEVELS - 1);
const MIRROR_WIDE: u32 = 2048;
const MIRROR_TALL: u32 = 2048;

/// 缩小几级（算上原来的）。
const LEVELS: u32 = 7;
/// 贴图按这个数的倍数开，拖动窗口边的时候不用一直重开。
const STEP: u32 = 256;
/// 着色器每次读的数要从这个字节数的倍数开始。
const SLOT: usize = size_of::<Uniforms>().next_multiple_of(256);
/// 一共放得下几格，一帧里依次往后放：整帧一起提交，不能写在同一处。
const SLOTS: usize = 768;

#[derive(Default)]
pub struct Easel {
    tools: Option<Tools>,
}

/// 糊一块画上去的东西要的图，都一样大。
struct Inked {
    /// 在窗口的哪儿；没有就是什么也没记。
    room: Option<Room>,
    /// 记下来的，和后来的样子。
    before: wgpu::TextureView,
    now: wgpu::TextureView,
    /// 画上去的东西，一级级缩小。
    ink: wgpu::TextureView,
    levels: Vec<wgpu::TextureView>,
}

struct Tools {
    pipes: Arc<Pipes>,
    sampler: wgpu::Sampler,
    uniforms: wgpu::Buffer,
    used: usize,
    kept: Option<Kept>,
    /// 画好的玻璃留在这里，旁边的映出它；和哪几块是有的。
    after: Option<wgpu::TextureView>,
    left: Vec<Room>,
    around: Option<(wgpu::TextureView, Vec<wgpu::TextureView>)>,
    /// 大块磨砂先画的小图，一块玻璃一张。
    frost: Vec<wgpu::TextureView>,
    /// 要糊的那一块。
    inked: Option<Inked>,
    /// 要整块淡的那一块：在哪儿，画它以前的样子，画完的样子。
    fading: Option<(Room, wgpu::TextureView, wgpu::TextureView)>,
    /// 正滑着的分段选择还没写字、写了字的样子，和在哪儿。
    bare: HashMap<u32, (wgpu::TextureView, wgpu::TextureView, Room)>,
    /// 存下的整个窗口，和多少次没用到了。
    page: Option<(wgpu::Texture, u32)>,
    /// 开着面板的按钮各自取到的画面，和在哪儿。
    held: HashMap<u32, (wgpu::Texture, Room)>,
    empty: wgpu::TextureView,
    /// 读同样几张图的，一帧接一帧都一样，不必每次重新绑。
    binds: RefCell<HashMap<Vec<wgpu::TextureView>, wgpu::BindGroup>>,
}

/// 取下来的画面。
struct Kept {
    size: (u32, u32),
    window: (u32, u32),
    format: wgpu::TextureFormat,
    texture: wgpu::Texture,
    all: wgpu::TextureView,
    levels: Vec<wgpu::TextureView>,
}

/// 画一次：用哪条管线、读什么、第几格的数、画在哪，是不是玻璃自己（`pass`）。
struct Step {
    pipe: wgpu::RenderPipeline,
    bind: wgpu::BindGroup,
    slot: usize,
    room: Room,
    glass: bool,
}

fn pass(enc: &mut wgpu::CommandEncoder, to: &wgpu::TextureView, clear: bool, steps: &[Step]) {
    if steps.is_empty() && !clear {
        return;
    }
    let load = if clear {
        wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
    } else {
        wgpu::LoadOp::Load
    };
    let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("ariadne glass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: to,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    });
    for s in steps {
        let [l, t, r, b] = s.room;
        if r > l && b > t {
            pass.set_pipeline(&s.pipe);
            pass.set_bind_group(0, &s.bind, &[(s.slot * SLOT) as u32]);
            // 显卡两点一列、两点一行地成组算。画布从奇数位置开始时，头一列那组的左边一点不画，
            // 有的软件显卡这时会把右边那点也算错，玻璃外面多出一条亮线。所以玻璃都从偶数位置画起，
            // 真正的起点告诉着色器，多出来的由它空着。
            let (x, y, from) = match s.glass {
                true => (l & !1, t & !1, l | t << 16),
                false => (l, t, 0),
            };
            pass.set_scissor_rect(x, y, r - x, b - y);
            pass.draw(0..3, from..from + 1);
        }
    }
}

/// 从一张图的一处搬到另一张的一处，`room` 那么大。
fn copy(
    enc: &mut wgpu::CommandEncoder,
    (from, [x, y]): (&wgpu::Texture, [u32; 2]),
    (to, [u, v]): (&wgpu::Texture, [u32; 2]),
    [l, t, r, b]: Room,
) {
    let spot = |texture, x, y| wgpu::TexelCopyTextureInfo {
        texture,
        mip_level: 0,
        origin: wgpu::Origin3d { x, y, z: 0 },
        aspect: wgpu::TextureAspect::All,
    };
    let size = wgpu::Extent3d {
        width: r - l,
        height: b - t,
        depth_or_array_layers: 1,
    };
    enc.copy_texture_to_texture(spot(from, x, y), spot(to, u, v), size);
}

fn meet(a: Room, b: Room) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

fn both(a: Room, b: Room) -> Room {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

/// `all` 里挖掉 `hole`，剩下上、下、左、右四块。
pub fn around(all: Room, hole: Room) -> [Room; 4] {
    let [l, t, r, b] = all;
    let [hl, hr] = [hole[0], hole[2]].map(|v| v.clamp(l, r));
    let [ht, hb] = [hole[1], hole[3]].map(|v| v.clamp(t, b));
    [
        [l, t, r, ht],
        [l, hb, r, b],
        [l, ht, hl, hb],
        [hr, ht, r, hb],
    ]
}

/// 画这块玻璃要读到第几级缩小的画面：身后的，和四周的。着色器里挑哪一级的算式，取它最大能到的。
fn deepest(job: &Job) -> [usize; 2] {
    let up = |lod: f32, most: u32| (lod + 0.01).ceil().clamp(0.0, (most - 1) as f32) as usize;
    match job {
        Job::Knob(u) => [up(u.uBlurC.max(u.uBlurE) + u.uBlurShift, LEVELS), 0],
        // 融在一起的，用的是两边的数混出来的。
        Job::Lens { parts, .. } if parts.near => [LEVELS, MIRROR_LEVELS].map(|n| n as usize - 1),
        Job::Lens {
            u, parts, thrifty, ..
        } => {
            let log = |v: f32| v.max(1e-3).log2();
            let sigma = u.uFrostBlur.max(u.uBlobMat[1]) * u.uFrostEdge.max(1.0);
            let sigma = sigma.max(u.uFaceMore[1]);
            let frost = log(sigma * 0.8 * u.uUnit) - 0.5;
            let bent = u.uBlurCenter.max(u.uBlurEdge).max(0.0) + u.uBlurShift;
            let split = log(u.uBezel[1] * u.uBezel[3] * u.uUnit / 3.0);
            let rim = if parts.frame {
                log(12.0 * u.uCssPx * u.uUnit)
            } else {
                0.0
            };
            let soft = u.uSoft.max(u.uFaceMore[1] * 1.6);
            // 不另取四周的，直接读窗口的那张。
            let round = if *thrifty { log(soft * u.uUnit) } else { 0.0 };
            [
                up(frost.max(bent).max(split).max(rim).max(round), LEVELS),
                up(log(soft * u.uAroundScale), MIRROR_LEVELS),
            ]
        }
        // 影子什么也不读；只取画面的，谁要用谁自己缩小。
        _ => [0, 0],
    }
}

/// 有重叠的并成一块，直到都不重叠。
fn merged(rooms: impl IntoIterator<Item = Room>) -> Vec<Room> {
    let mut all: Vec<Room> = Vec::new();
    for mut room in rooms {
        while let Some(i) = all.iter().position(|a| meet(*a, room)) {
            room = both(all.swap_remove(i), room);
        }
        all.push(room);
    }
    all
}

impl Easel {
    /// 这几块互相不重叠，看到的是同一幅画面。
    pub fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        on: [&wgpu::TextureView; 2],
        shots: &[Shot],
    ) -> Option<()> {
        let needs = wgpu::TextureUsages::COPY_SRC;
        if shots.is_empty() || !on[0].texture().usage().contains(needs) {
            return None;
        }
        let tools = self.tools.get_or_insert_with(|| Tools::new(device));
        tools.draw(device, queue, enc, on, shots)
    }

    /// 整个窗口都画完了：把这几块玻璃连同上面的字留一份，下一帧旁边的玻璃边上映出它们。
    /// 正动着、亮着的时候不留（原版也等都停了才重新取）。
    pub fn leave(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        still: bool,
        rooms: &[Room],
    ) -> Option<()> {
        let from = target.texture();
        let (w, h, format) = (from.width(), from.height(), from.format());
        let tools = self.tools.as_mut()?;
        let kept = tools.kept.as_ref()?;
        let fits = from.usage().contains(wgpu::TextureUsages::COPY_SRC);
        if !fits || kept.window != (w, h) || kept.format != format {
            return None;
        }
        let after = tools.after.as_ref()?;
        for [l, t, r, b] in rooms {
            let room = [*l, *t, (*r).min(w), (*b).min(h)];
            let known = tools.left.contains(&room);
            if room[2] <= room[0] || room[3] <= room[1] || known && !still {
                continue;
            }
            if !known {
                tools.left.push(room);
            }
            let at = [room[0], room[1]];
            copy(enc, (from, at), (after.texture(), at), room);
        }
        // 挪过很多地方以后，早先的那些不会再用到。
        let over = tools.left.len().saturating_sub(64);
        tools.left.drain(..over);
        Some(())
    }
}

fn texture(
    device: &wgpu::Device,
    (width, height): (u32, u32),
    levels: u32,
    format: wgpu::TextureFormat,
) -> wgpu::Texture {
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
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    })
}

impl Tools {
    fn new(device: &wgpu::Device) -> Tools {
        Tools {
            pipes: Pipes::of(device),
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
            after: None,
            left: Vec::new(),
            around: None,
            frost: Vec::new(),
            inked: None,
            fading: None,
            bare: HashMap::new(),
            page: None,
            held: HashMap::new(),
            empty: texture(device, (1, 1), 1, PLAIN).create_view(&Default::default()),
            binds: RefCell::default(),
        }
    }

    fn keep(&mut self, device: &wgpu::Device, window: (u32, u32), format: wgpu::TextureFormat) {
        let size = (
            window.0.next_multiple_of(STEP),
            window.1.next_multiple_of(STEP),
        );
        let fits = |k: &Kept| k.size == size && k.format == format && k.window == window;
        if self.kept.as_ref().is_some_and(fits) {
            return;
        }
        // 窗口变了大小，外面那一圈还是旧的画面，索性重开。
        self.after = Some(texture(device, size, 1, format).create_view(&Default::default()));
        self.left.clear();
        self.binds.borrow_mut().clear();
        let texture = texture(device, size, LEVELS, format);
        let level = |i| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                base_mip_level: i,
                mip_level_count: Some(1),
                ..Default::default()
            })
        };
        self.kept = Some(Kept {
            size,
            window,
            format,
            all: texture.create_view(&Default::default()),
            levels: (0..LEVELS).map(level).collect(),
            texture,
        });
    }

    /// 绑好要读的图：一张的是取画面、缩小用的，四张的是画玻璃用的。
    fn reads(&self, device: &wgpu::Device, pictures: &[&wgpu::TextureView]) -> wgpu::BindGroup {
        let mut known = self.binds.borrow_mut();
        // 动画里换来换去的图不会再用到，别一直占着。
        if known.len() > 64 {
            known.clear();
        }
        let key = pictures.iter().map(|p| (*p).clone()).collect();
        let bind = known
            .entry(key)
            .or_insert_with(|| self.bind(device, pictures));
        bind.clone()
    }

    fn bind(&self, device: &wgpu::Device, pictures: &[&wgpu::TextureView]) -> wgpu::BindGroup {
        let layout = if pictures.len() == 1 {
            &self.pipes.small
        } else {
            &self.pipes.bind
        };
        let mut entries = vec![
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &self.uniforms,
                    offset: 0,
                    size: wgpu::BufferSize::new(SLOT as u64),
                }),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(&self.sampler),
            },
        ];
        entries.extend(
            pictures
                .iter()
                .zip(2..)
                .map(|(p, binding)| wgpu::BindGroupEntry {
                    binding,
                    resource: wgpu::BindingResource::TextureView(p),
                }),
        );
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ariadne glass"),
            layout,
            entries: &entries,
        })
    }

    #[allow(clippy::too_many_lines)]
    fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        [window, target]: [&wgpu::TextureView; 2],
        shots: &[Shot],
    ) -> Option<()> {
        let layer = window != target;
        let from = window.texture();
        self.keep(device, (from.width(), from.height()), from.format());
        let to = target.texture();
        let (w, h, format) = (to.width(), to.height(), to.format());

        // 第一格给取画面用，每块玻璃至多四格，垫的颜色和四周缩小的每一级另算。
        let need = |s: &Shot| {
            let levels = s.mirror.as_ref().map_or(0, |_| MIRROR_LEVELS as usize);
            4 + 2 * s.under.len() + levels
        };
        let need = 1 + shots.iter().map(need).sum::<usize>();
        if need > SLOTS {
            return None;
        }
        if self.used + need > SLOTS {
            self.used = 0;
        }
        let first = self.used;
        self.used += need;
        let mut numbers = vec![0; need * SLOT];
        let mut next = first;
        let mut put = |bytes: &[u8]| {
            let at = (next - first) * SLOT;
            numbers[at..at + bytes.len()].copy_from_slice(bytes);
            next += 1;
            next - 1
        };
        let told = |v: [f32; 12]| v;
        let taking = put(bytemuck::cast_slice(&told([
            h as f32, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
        ])));

        // 要取哪些地方：对齐到最小那一级的一个点，缩小出来的才不会因为取的范围变了而变。
        let cell = 1 << (LEVELS - 1);
        let kept_size = self.kept.as_ref()?.size;
        let reach = |s: &Shot| -> Option<Room> {
            if s.job.blind() {
                return None;
            }
            let [x, y, wide, tall] = s.at;
            let lo = |v: f64| ((v - s.reach).max(0.0) as u32) / cell * cell;
            let hi = |v: f64, most: u32| {
                ((v + s.reach).max(0.0).ceil() as u32)
                    .next_multiple_of(cell)
                    .min(most)
            };
            let room = [
                lo(x),
                lo(y),
                hi(x + wide, kept_size.0),
                hi(y + tall, kept_size.1),
            ];
            (room[2] > room[0] && room[3] > room[1]).then_some(room)
        };
        let regions = merged(shots.iter().filter_map(reach));
        let deep = shots.iter().map(|s| deepest(&s.job));
        let [deep, deep_around] = deep.fold([0, 0], |a, b| [a[0].max(b[0]), a[1].max(b[1])]);
        let holes: Vec<Room> = shots.iter().filter_map(|s| Some(s.keep?.1)).collect();

        let halve = self.pipes.get(from.format(), Pipe::Page("half_"));
        self.look(device, enc, from, shots);
        let kept = self.kept.as_ref()?;
        let take = |enc: &mut wgpu::CommandEncoder, from: &wgpu::Texture, [l, t, r, b]: Room| {
            let (w, h) = kept.window;
            let [l, t, r, b] = [l.min(w), t.min(h), r.min(w), b.min(h)];
            if r > l && b > t {
                copy(enc, (from, [l, t]), (&kept.texture, [l, t]), [l, t, r, b]);
            }
        };
        let page = self.page.as_ref().filter(|_| shots.iter().any(|s| s.whole));
        if let Some((page, _)) = page {
            regions.iter().for_each(|r| take(enc, page, *r));
            let now = shots.iter().filter(|s| !s.whole).filter_map(reach);
            now.for_each(|r| take(enc, from, r));
        } else {
            for r in &regions {
                let parts = match holes.iter().find(|hole| meet(**hole, *r)) {
                    Some(hole) => around(*r, *hole).to_vec(),
                    None => vec![*r],
                };
                parts.into_iter().for_each(|r| take(enc, from, r));
            }
        }
        for s in shots {
            if let Some((id, room)) = s.hold {
                self.hold(device, enc, id, room);
            }
            if let Some((id, _)) = s.keep {
                self.back(enc, id);
            }
        }
        // 每块玻璃四周的画面，一格一格排在一张图里。
        let mut tiles: Vec<Option<[u32; 4]>> = Vec::new();
        let (mut x, mut y, mut row) = (0, 0, 0);
        for s in shots {
            let Some(m) = &s.mirror else {
                tiles.push(None);
                continue;
            };
            let [w, h] = m.size.map(|v| v.next_multiple_of(TILE));
            if x + w > MIRROR_WIDE {
                (x, y, row) = (0, y + row, 0);
            }
            let fits = w <= MIRROR_WIDE && y + h <= MIRROR_TALL;
            tiles.push(fits.then_some([x, y, m.size[0], m.size[1]]));
            if fits {
                x += w;
                row = row.max(h);
            }
        }
        let tall = (y + row).next_multiple_of(STEP);
        let small_enough = |a: &(wgpu::TextureView, Vec<_>)| a.0.texture().height() >= tall;
        if tall > 0 && !self.around.as_ref().is_some_and(small_enough) {
            let texture = texture(device, (MIRROR_WIDE, tall), MIRROR_LEVELS, PLAIN);
            let level = |i| {
                texture.create_view(&wgpu::TextureViewDescriptor {
                    base_mip_level: i,
                    mip_level_count: Some(1),
                    ..Default::default()
                })
            };
            let levels = (0..MIRROR_LEVELS).map(level).collect();
            self.around = Some((texture.create_view(&Default::default()), levels));
        }
        let after = self.after.clone()?;
        if let Some((_, levels)) = self.around.clone() {
            let pipe = self.pipes.get(PLAIN, Pipe::Page("mirrored"));
            let shrink = self.pipes.get(PLAIN, Pipe::Page("shrunk"));
            let kept = self.kept.as_ref()?;
            let (all, empty) = (&kept.all, &self.empty);
            let bind = self.reads(device, &[all, &after, empty, empty]);
            let mut steps = Vec::new();
            for (s, tile) in shots.iter().zip(&tiles) {
                let (Some(m), Some([x, y, w, h])) = (&s.mirror, *tile) else {
                    continue;
                };
                let size = m.size.map(|v| v as f32);
                let mut v = [0.0_f32; 52];
                v[8..10].copy_from_slice(&[kept.window.0 as f32, kept.window.1 as f32]);
                v[..8].copy_from_slice(&[
                    x as f32,
                    y as f32,
                    size[0],
                    size[1],
                    (s.page[0] - m.reach * s.grow) as f32,
                    (s.page[1] - m.reach * s.grow) as f32,
                    (m.one * s.grow) as f32,
                    0.0,
                ]);
                let near = m.near.iter().filter(|(room, _)| self.left.contains(room));
                for (i, (room, radius)) in near.take(8).enumerate() {
                    let at = 12 + i * 4;
                    v[at..at + 4].copy_from_slice(&room.map(|v| v as f32));
                    v[44 + i] = *radius;
                }
                steps.push(Step {
                    pipe: pipe.clone(),
                    bind: bind.clone(),
                    slot: put(bytemuck::cast_slice(&v)),
                    room: [x, y, x + w, y + h],
                    glass: false,
                });
            }
            pass(enc, &levels[0], false, &steps);
            // 一块也没有，就不用缩小。
            let deep = if tall > 0 { deep_around } else { 0 };
            for i in 1..=deep {
                let bind = self.reads(device, &[&levels[i - 1]]);
                let part = |[x, y, w, h]: [u32; 4], i: usize| {
                    [x >> i, y >> i, (w >> i).max(1), (h >> i).max(1)]
                };
                let mut steps = Vec::new();
                for tile in tiles.iter().flatten() {
                    let (to, from) = (part(*tile, i), part(*tile, i - 1));
                    let mut v = [0.0_f32; 8];
                    v[..4].copy_from_slice(&to.map(|v| v as f32));
                    v[4..].copy_from_slice(&from.map(|v| v as f32));
                    steps.push(Step {
                        pipe: shrink.clone(),
                        bind: bind.clone(),
                        slot: put(bytemuck::cast_slice(&v)),
                        room: [to[0], to[1], to[0] + to[2], to[1] + to[3]],
                        glass: false,
                    });
                }
                pass(enc, &levels[i], false, &steps);
            }
        }

        // 垫的颜色：取来的画面上都要，开关的槽窗口上也要。
        let blank = self.reads(device, &[&self.empty]);
        let layer_tall = if layer { h as f32 } else { 0.0 };
        let mut laid = Vec::new();
        let mut grooves: Vec<Vec<Step>> = Vec::new();
        for s in shots {
            let mut own = Vec::new();
            for b in &s.under {
                let [x, y, hx, hy] = b.at;
                let v = [x, y, hx, hy, b.radius.min(hx).min(hy)].map(|v| v as f32);
                let [red, green, blue, deep] = b.color;
                let mut slot = |off: [i32; 2], tall| {
                    let [x, y] = [v[0] - off[0] as f32, v[1] - off[1] as f32];
                    put(bytemuck::cast_slice(&told([
                        x, y, v[2], v[3], 0.0, v[4], 0.0, tall, red, green, blue, deep,
                    ])))
                };
                let room = [x - hx - 1.0, y - hy - 1.0, x + hx + 1.0, y + hy + 1.0];
                let room = [
                    room[0].max(0.0) as u32,
                    room[1].max(0.0) as u32,
                    (room[2].max(0.0).ceil() as u32).min(kept_size.0),
                    (room[3].max(0.0).ceil() as u32).min(kept_size.1),
                ];
                let step = |format, slot, room| Step {
                    pipe: self.pipes.get(format, Pipe::Page("laid")),
                    bind: blank.clone(),
                    slot,
                    room,
                    glass: false,
                };
                if let Some((bare, now, at)) = b.bare.and_then(|id| self.bare.get(&id)) {
                    copy(
                        enc,
                        (&self.kept.as_ref()?.texture, [at[0], at[1]]),
                        (now.texture(), [0; 2]),
                        *at,
                    );
                    let empty = &self.empty;
                    laid.push(Step {
                        pipe: self.pipes.get(from.format(), Pipe::Page("inlaid")),
                        bind: self.reads(device, &[bare, now, empty, empty]),
                        slot: put(bytemuck::cast_slice(&[
                            v[0],
                            v[1],
                            v[2],
                            v[3],
                            0.0,
                            v[4],
                            0.0,
                            0.0,
                            red,
                            green,
                            blue,
                            deep,
                            at[0] as f32,
                            at[1] as f32,
                            0.0,
                            0.0,
                        ])),
                        room,
                        glass: false,
                    });
                    continue;
                }
                laid.push(step(from.format(), slot([0; 2], 0.0), room));
                if b.laid {
                    let slot = slot(s.off, layer_tall);
                    let seen = s.rooms.iter().map(|r| {
                        [
                            r[0].max(room[0]),
                            r[1].max(room[1]),
                            r[2].min(room[2]),
                            r[3].min(room[3]),
                        ]
                    });
                    own.extend(
                        seen.filter(|[l, t, r, b]| r > l && b > t)
                            .map(|room| step(format, slot, moved(room, s.off))),
                    );
                }
            }
            grooves.push(own);
        }
        let kept = self.kept.as_ref()?;
        pass(enc, &kept.levels[0], false, &laid);
        for i in 1..=deep {
            let bind = self.reads(device, &[&kept.levels[i - 1]]);
            let steps: Vec<Step> = regions
                .iter()
                .map(|r| Step {
                    pipe: halve.clone(),
                    bind: bind.clone(),
                    slot: taking,
                    room: r.map(|v| v >> i),
                    glass: false,
                })
                .collect();
            pass(enc, &kept.levels[i], false, &steps);
        }

        let all = self.kept.as_ref()?.all.clone();
        // 记下现在的样子；记过的，算出后来画上去了什么。
        for s in shots {
            if let Job::Bare(id) = s.job {
                self.bare(device, enc, from, id, inside(s.at, (w, h)));
                continue;
            }
            if let Job::Before = s.job {
                self.before(device, enc, from, inside(s.at, (w, h)));
                continue;
            }
            if let (Job::Fade(_), Some((at, _, now))) = (&s.job, &self.fading) {
                copy(enc, (from, [at[0], at[1]]), (now.texture(), [0; 2]), *at);
                continue;
            }
            let room = match s.job {
                Job::Mark => inside(s.at, (w, h)),
                Job::Soft { .. } => self.inked.as_ref().and_then(|i| i.room),
                _ => continue,
            };
            let [l, t, ..] = room.unwrap_or_default();
            let slot = put(bytemuck::cast_slice(&[h as f32, l as f32, t as f32, 0.0]));
            if let Job::Mark = s.job {
                self.mark(device, enc, target, layer, room, slot);
            } else if room.is_some() {
                self.ink(device, enc, target, layer, [slot, taking]);
            }
        }
        let around = self.around.as_ref().map_or(&all, |a| &a.0).clone();
        let plain = self.reads(device, &[&all, &self.empty, &around, &self.empty]);
        // 没有另取四周的，四周也从窗口的那张读。
        let bare = self.reads(device, &[&all, &self.empty, &all, &self.empty]);
        let near = self.reads(device, &[&all]);
        let flip = |[l, t, r, b]: Room| {
            if layer {
                [l, h - b.min(h), r.min(w), h - t.min(h)]
            } else {
                [l, t, r.min(w), b.min(h)]
            }
        };
        let tall = layer_tall;
        let mut steps = Vec::new();
        let mut frosts = 0;
        for ((s, tile), grooves) in shots.iter().zip(&tiles).zip(grooves) {
            let [x, y, wide, high] = s.at;
            let [px, py] = s.page;
            let seen = [px, py, wide, high];
            let to_page = |[x, y, w, h]: [f64; 4]| {
                let (pw, ph) = (f64::from(kept_size.0), f64::from(kept_size.1));
                [x / pw, y / ph, w / pw, h / ph].map(|v| v as f32)
            };
            let grow = [s.grow as f32, s.grow as f32, s.shown, tall];
            let at = [x - f64::from(s.off[0]), y - f64::from(s.off[1])].map(|v| v as f32);
            let (pipe, bind, slot) = match &s.job {
                Job::Knob(u) => {
                    let mut u = **u;
                    (u.uPage, u.uGrow, u.uAt, u.uOver) = (to_page(seen), grow, at, 1.0);
                    let slot = put(bytemuck::bytes_of(&u));
                    (self.pipes.get(format, Pipe::Knob), plain.clone(), slot)
                }
                Job::Look | Job::Mark | Job::Bare(_) | Job::Before => continue,
                Job::Fade(left) => {
                    let Some((at, before, now)) = &self.fading else {
                        continue;
                    };
                    let slot = put(bytemuck::cast_slice(&told([
                        0.0,
                        0.0,
                        0.0,
                        0.0,
                        *left,
                        0.0,
                        0.0,
                        0.0,
                        at[0] as f32,
                        at[1] as f32,
                        0.0,
                        0.0,
                    ])));
                    let empty = &self.empty;
                    let bind = self.reads(device, &[now, before, empty, empty]);
                    (self.pipes.get(format, Pipe::Page("faded")), bind, slot)
                }
                Job::Soft {
                    sigma,
                    seen,
                    radius,
                } => {
                    let Some(i) = &self.inked else {
                        continue;
                    };
                    let Some(room) = i.room else {
                        continue;
                    };
                    let half = [seen[2] as f32 / 2.0, seen[3] as f32 / 2.0];
                    let slot = put(bytemuck::cast_slice(&told([
                        seen[0] as f32 + half[0],
                        seen[1] as f32 + half[1],
                        half[0],
                        half[1],
                        *sigma,
                        *radius,
                        0.0,
                        tall,
                        room[0] as f32,
                        room[1] as f32,
                        0.0,
                        0.0,
                    ])));
                    let empty = &self.empty;
                    let bind = self.reads(device, &[&i.ink, &i.before, empty, empty]);
                    (self.pipes.get(format, Pipe::Page("soft")), bind, slot)
                }
                &Job::Cast {
                    sigma,
                    radius,
                    down,
                    alpha,
                } => {
                    let shown = alpha * s.shown;
                    let half = [wide as f32 / 2.0, high as f32 / 2.0];
                    let slot = put(bytemuck::cast_slice(&told([
                        at[0] + half[0],
                        at[1] + half[1],
                        half[0],
                        half[1],
                        sigma,
                        radius,
                        shown,
                        tall,
                        down,
                        0.0,
                        0.0,
                        0.0,
                    ])));
                    (
                        self.pipes.get(format, Pipe::Page("thrown")),
                        near.clone(),
                        slot,
                    )
                }
                Job::Lens {
                    u,
                    parts,
                    texel,
                    thrifty,
                } => {
                    let mut u = **u;
                    (u.uPage, u.uGrow, u.uAt) = (to_page(seen), grow, at);
                    // 原版给大块磨砂的底图是缩小过的，读的时候要少缩几级；这里读的是原样大小的。
                    u.uBackSkip = 0.0;
                    // 四周的画面：画布往外放一圈，单位是设计单位。放不下就直接读窗口的。
                    if let Some(tile) = tile {
                        u.uAroundTile = tile.map(|v| v as f32);
                    } else {
                        u.uAroundScale = u.uUnit;
                        let k = f64::from(u.uUnit) * s.grow;
                        let b = u.uAroundBox.map(f64::from);
                        u.uPageAround = to_page([px + b[0] * k, py + b[1] * k, b[2] * k, b[3] * k]);
                    }
                    let parts = Parts {
                        pass: *texel > 0.0,
                        ..*parts
                    };
                    let pipe = self.pipes.get(format, Pipe::Lens(parts));
                    let plain = if tile.is_some() { &plain } else { &bare };
                    let mut bind = plain.clone();
                    if *texel > 0.0 {
                        let (fw, fh) = (
                            (f64::from(u.uSize[0]) / texel).ceil(),
                            (f64::from(u.uSize[1]) / texel).ceil(),
                        );
                        let view = self.frost_room(device, frosts, (fw as u32, fh as u32));
                        frosts += 1;
                        let size = view.texture().size();
                        let mut before = u;
                        before.uFrostPass = [
                            1.0,
                            *texel as f32,
                            (1.0 / (texel * f64::from(size.width))) as f32,
                            (1.0 / (texel * f64::from(size.height))) as f32,
                        ];
                        u.uFrostPass = before.uFrostPass;
                        u.uFrostPass[0] = 2.0;
                        if *thrifty {
                            u.uFrostPass[1] *= 0.25;
                        }
                        (before.uAt, before.uGrow) = ([0.0; 2], [1.0, 1.0, 1.0, 0.0]);
                        let step = Step {
                            pipe: self.pipes.get(view.texture().format(), Pipe::Lens(parts)),
                            bind: plain.clone(),
                            slot: put(bytemuck::bytes_of(&before)),
                            room: [0, 0, fw as u32, fh as u32],
                            glass: false,
                        };
                        pass(enc, &view, true, &[step]);
                        let around = if tile.is_some() { &around } else { &all };
                        bind = self.reads(device, &[&all, &self.empty, around, &view]);
                    }
                    (pipe, bind, put(bytemuck::bytes_of(&u)))
                }
            };
            steps.extend(grooves.into_iter().map(|g| Step {
                room: flip(g.room),
                ..g
            }));
            let glass = matches!(s.job, Job::Lens { .. } | Job::Knob(_));
            steps.extend(s.rooms.iter().map(|room| Step {
                pipe: pipe.clone(),
                bind: bind.clone(),
                slot,
                room: flip(moved(*room, s.off)),
                glass,
            }));
        }
        pass(enc, target, false, &steps);
        queue.write_buffer(&self.uniforms, (first * SLOT) as u64, &numbers);
        Some(())
    }

    /// 把现在的整个窗口存下来；好一阵没有谁要看，就不占着地方了。
    fn look(
        &mut self,
        device: &wgpu::Device,
        enc: &mut wgpu::CommandEncoder,
        from: &wgpu::Texture,
        shots: &[Shot],
    ) {
        if shots.iter().any(|s| matches!(s.job, Job::Look)) {
            let (w, h, format) = (from.width(), from.height(), from.format());
            let fits = |t: &wgpu::Texture| (t.width(), t.height(), t.format()) == (w, h, format);
            let old = self.page.take().map(|(t, _)| t).filter(fits);
            let to = old.unwrap_or_else(|| texture(device, (w, h), 1, format));
            copy(enc, (from, [0, 0]), (&to, [0, 0]), [0, 0, w, h]);
            self.page = Some((to, 0));
        } else if let Some((_, idle)) = &mut self.page {
            *idle = if shots.iter().any(|s| s.whole) {
                0
            } else {
                *idle + 1
            };
            if *idle > 600 {
                self.page = None;
            }
        }
    }

    /// 留下整块淡的东西画以前的样子。
    fn before(
        &mut self,
        device: &wgpu::Device,
        enc: &mut wgpu::CommandEncoder,
        from: &wgpu::Texture,
        room: Option<Room>,
    ) {
        let old = self.fading.take();
        let Some(at) = room else {
            return;
        };
        let (format, size) = (from.format(), (at[2] - at[0], at[3] - at[1]));
        let fits = |t: &wgpu::Texture| t.format() == format && (t.width(), t.height()) == size;
        let (before, now) = old
            .filter(|(_, t, _)| fits(t.texture()))
            .map(|(_, before, now)| (before, now))
            .unwrap_or_else(|| {
                let one = || texture(device, size, 1, format).create_view(&Default::default());
                (one(), one())
            });
        copy(enc, (from, [at[0], at[1]]), (before.texture(), [0; 2]), at);
        self.fading = Some((at, before, now));
    }

    /// 留下还没写字的样子。
    fn bare(
        &mut self,
        device: &wgpu::Device,
        enc: &mut wgpu::CommandEncoder,
        from: &wgpu::Texture,
        id: u32,
        room: Option<Room>,
    ) {
        let old = self.bare.remove(&id);
        let Some(at) = room else {
            return;
        };
        let (format, size) = (from.format(), (at[2] - at[0], at[3] - at[1]));
        let fits = |(t, _, _): &(wgpu::TextureView, wgpu::TextureView, Room)| {
            let t = t.texture();
            t.format() == format && (t.width(), t.height()) == size
        };
        let (bare, now) = old.filter(fits).map_or_else(
            || {
                let one = || texture(device, size, 1, format).create_view(&Default::default());
                (one(), one())
            },
            |(bare, now, _)| (bare, now),
        );
        copy(enc, (from, [at[0], at[1]]), (bare.texture(), [0; 2]), at);
        // 同时滑着的没有几个，剩下的是早先的。
        if self.bare.len() > 3 {
            self.bare.clear();
        }
        self.bare.insert(id, (bare, now, at));
    }

    /// 取到的画面留一份。
    fn hold(
        &mut self,
        device: &wgpu::Device,
        enc: &mut wgpu::CommandEncoder,
        id: u32,
        [l, t, r, b]: Room,
    ) {
        let Some(kept) = &self.kept else {
            return;
        };
        let (r, b) = (r.min(kept.window.0), b.min(kept.window.1));
        if r <= l || b <= t {
            self.held.remove(&id);
            return;
        }
        let size = [r - l, b - t].map(|v| v.next_multiple_of(64));
        let fits = |t: &wgpu::Texture| {
            t.format() == kept.format && t.width() >= size[0] && t.height() >= size[1]
        };
        let old = self.held.remove(&id).map(|(t, _)| t);
        let to = old
            .filter(fits)
            .unwrap_or_else(|| texture(device, size.into(), 1, kept.format));
        let room = [l, t, r, b];
        copy(enc, (&kept.texture, [l, t]), (&to, [0, 0]), room);
        // 一次开着的没有几个，剩下的是早先的。
        if self.held.len() > 3 {
            self.held.clear();
        }
        self.held.insert(id, (to, room));
    }

    /// 留的那一份放回去。
    fn back(&self, enc: &mut wgpu::CommandEncoder, id: u32) {
        if let (Some(kept), Some((from, room))) = (&self.kept, self.held.get(&id))
            && room[2] <= kept.size.0
            && room[3] <= kept.size.1
            && from.format() == kept.format
        {
            let [l, t, ..] = *room;
            copy(enc, (from, [0, 0]), (&kept.texture, [l, t]), *room);
        }
    }

    /// 把窗口里的一块取到一张自己的图里。
    #[allow(clippy::too_many_arguments)]
    fn grab(
        &mut self,
        device: &wgpu::Device,
        enc: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        layer: bool,
        [l, t, r, b]: Room,
        to: &wgpu::TextureView,
        slot: usize,
    ) {
        let from = target.texture();
        if layer {
            let step = Step {
                pipe: self.pipes.get(from.format(), Pipe::Page("taken")),
                bind: self.bind(device, &[target]),
                slot,
                room: [0, 0, r - l, b - t],
                glass: false,
            };
            return pass(enc, to, false, &[step]);
        }
        copy(enc, (from, [l, t]), (to.texture(), [0, 0]), [l, t, r, b]);
    }

    /// 记下这一块现在的样子。
    fn mark(
        &mut self,
        device: &wgpu::Device,
        enc: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        layer: bool,
        room: Option<Room>,
        slot: usize,
    ) {
        let Some(at) = room else {
            if let Some(i) = &mut self.inked {
                i.room = None;
            }
            return;
        };
        let format = target.texture().format();
        let size = (at[2] - at[0], at[3] - at[1]);
        let fits = |i: &Inked| {
            let t = i.before.texture();
            t.format() == format && (t.width(), t.height()) == size
        };
        let mut i = self.inked.take().filter(fits).unwrap_or_else(|| {
            let one = || texture(device, size, 1, format).create_view(&Default::default());
            let most = 32 - size.0.max(size.1).leading_zeros();
            let ink = texture(device, size, most.min(LEVELS), SIGNED);
            let level = |i| {
                ink.create_view(&wgpu::TextureViewDescriptor {
                    base_mip_level: i,
                    mip_level_count: Some(1),
                    ..Default::default()
                })
            };
            Inked {
                room: None,
                before: one(),
                now: one(),
                levels: (0..ink.mip_level_count()).map(level).collect(),
                ink: ink.create_view(&Default::default()),
            }
        });
        i.room = room;
        self.grab(device, enc, target, layer, at, &i.before, slot);
        self.inked = Some(i);
    }

    /// 记下以后画上去了什么。
    fn ink(
        &mut self,
        device: &wgpu::Device,
        enc: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        layer: bool,
        [slot, any]: [usize; 2],
    ) {
        let Some(i) = self.inked.take() else {
            return;
        };
        if let Some(at) = i.room {
            self.grab(device, enc, target, layer, at, &i.now, slot);
            let (w, h) = (at[2] - at[0], at[3] - at[1]);
            let empty = &self.empty;
            let step = Step {
                bind: self.reads(device, &[&i.now, &i.before, empty, empty]),
                pipe: self.pipes.get(SIGNED, Pipe::Page("added")),
                slot: any,
                room: [0, 0, w, h],
                glass: false,
            };
            pass(enc, &i.levels[0], false, &[step]);
            for n in 1..i.levels.len() {
                let step = Step {
                    pipe: self.pipes.get(SIGNED, Pipe::Page("half_")),
                    bind: self.reads(device, &[&i.levels[n - 1]]),
                    slot: any,
                    room: [0, 0, (w >> n).max(1), (h >> n).max(1)],
                    glass: false,
                };
                pass(enc, &i.levels[n], false, &[step]);
            }
        }
        self.inked = Some(i);
    }

    /// 第几块大玻璃的小图，至少这么大。
    fn frost_room(
        &mut self,
        device: &wgpu::Device,
        i: usize,
        size: (u32, u32),
    ) -> wgpu::TextureView {
        let fits =
            |v: &wgpu::TextureView| v.texture().width() >= size.0 && v.texture().height() >= size.1;
        if !self.frost.get(i).is_some_and(fits) {
            let size = (size.0.next_multiple_of(64), size.1.next_multiple_of(64));
            let view = texture(device, size, 1, PLAIN).create_view(&Default::default());
            self.frost.truncate(i);
            self.frost.push(view);
        }
        self.frost[i].clone()
    }
}

/// 窗口上的一块在图层里是哪一块。
fn moved([l, t, r, b]: Room, [x, y]: [i32; 2]) -> Room {
    [(l, x), (t, y), (r, x), (b, y)].map(|(v, by)| v.saturating_add_signed(-by))
}

/// 在画面里的那一部分。大小对齐到 64 个像素：跟着动画一帧帧变的时候不用每次重开一张图。
fn inside(at: [f64; 4], (w, h): (u32, u32)) -> Option<Room> {
    let lo = |v: f64| v.max(0.0) as u32 / 64 * 64;
    let hi = |v: f64, most: u32| (v.ceil().max(0.0) as u32).next_multiple_of(64).min(most);
    let room = [
        lo(at[0]),
        lo(at[1]),
        hi(at[0] + at[2], w),
        hi(at[1] + at[3], h),
    ];
    (room[2] > room[0] && room[3] > room[1]).then_some(room)
}
