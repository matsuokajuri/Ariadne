//! 和驱动打交道的那一半：开一个 D3D11 设备，和界面用的 D3D12 设备共用贴图和栅栏。

use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, GENERIC_ALL, HANDLE, HMODULE, LUID, WAIT_OBJECT_0};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Direct3D12::{
    D3D12_FENCE_FLAG_SHARED, D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS, ID3D12Device,
    ID3D12Fence, ID3D12Resource,
};
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_SHARED_RESOURCE_READ, DXGI_SHARED_RESOURCE_WRITE, IDXGIAdapter1,
    IDXGIFactory4, IDXGIResource1,
};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::core::{Error, GUID, Interface, PCWSTR, Result};

use super::{Done, Size, Why, wgpu};
use wgpu::hal::api::Dx12;

const NVIDIA: u32 = 0x10de;
/// NVIDIA 给视频处理器加的扩展；Chromium、mpv、VLC 里是同一个。
const PPE: GUID = GUID::from_u128(0xd43ce1b3_1f4b_48ac_baee_c3c25375e6f7);
const VERSION: u32 = 1;
/// 扩展里的第几种处理：2 是超分。
const SUPER_RESOLUTION: u32 = 2;

/// 轮流写的输出：界面可能还在用上一张。
const OUTPUTS: usize = 3;
/// 看有没有作用时，比画面正中这么大的一块。
const PATCH: Size = (512, 288);
/// 看得出花样的画面比了这么多次都一模一样，就是不起作用。
const SAME: u32 = 3;
/// 接连这么多次量下来都来不及，就不做了。
const LATE: u32 = 8;

pub struct Upscaler {
    dx12: ID3D12Device,
    device: ID3D11Device5,
    context: ID3D11DeviceContext4,
    video: ID3D11VideoDevice,
    processor: ID3D11VideoContext1,
    /// 同一个栅栏，两边各一份。
    theirs: ID3D11Fence,
    ours: ID3D12Fence,
    value: u64,
    way: Option<Way>,
    /// 显卡处理一帧要多久。
    cost: Cost,
}

/// 量显卡处理一帧要多久。驱动把超分放在另一个引擎上做，显卡自己的时间戳量不到，所以有一个线程等着
/// 栅栏走到开头和结尾，各看一次钟。
struct Cost {
    ask: mpsc::Sender<(u64, u64)>,
    told: mpsc::Receiver<Duration>,
    waiting: bool,
    /// 接连多少次来不及。
    over: u32,
    /// 最近一次量的。
    #[cfg(feature = "script")]
    last: Option<Duration>,
}

impl Cost {
    fn new(fence: ID3D11Fence) -> Cost {
        let (ask, asked) = mpsc::channel::<(u64, u64)>();
        let (tell, told) = mpsc::channel();
        specular_thread::spawn("ariadne-upscale-clock", move || {
            // SAFETY: 没有名字的事件，句柄由 `Handle` 关掉。
            let event = unsafe { CreateEventW(None, false, false, PCWSTR::null()) };
            let Ok(event) = event.map(Handle) else {
                return;
            };
            let reach = |value: u64| {
                // SAFETY: 事件和栅栏都活到这个线程结束。
                let there = unsafe {
                    fence.SetEventOnCompletion(value, event.0).is_ok()
                        && WaitForSingleObject(event.0, 1000) == WAIT_OBJECT_0
                };
                there.then(Instant::now)
            };
            while let Ok((from, to)) = asked.recv() {
                let took = reach(from)
                    .zip(reach(to))
                    .map_or(Duration::from_secs(1), |(a, b)| b - a);
                if tell.send(took).is_err() {
                    return;
                }
            }
        });
        Cost {
            ask,
            told,
            waiting: false,
            over: 0,
            #[cfg(feature = "script")]
            last: None,
        }
    }

    /// 上一次量的要是到了，就给出来。
    fn read(&mut self) -> Option<Duration> {
        let took = self.told.try_recv().ok()?;
        self.waiting = false;
        Some(took)
    }

    /// 从 `from` 到 `to` 要多久。
    fn measure(&mut self, from: u64, to: u64) {
        if !self.waiting {
            self.waiting = self.ask.send((from, to)).is_ok();
        }
    }
}

/// 从多大放到多大用的一套东西。
struct Way {
    size: (Size, Size),
    better: ID3D11VideoProcessor,
    input: Shared,
    input_view: ID3D11VideoProcessorInputView,
    outputs: Vec<(Shared, ID3D11VideoProcessorOutputView)>,
    next: usize,
    frame: u32,
    proof: Proof,
}

/// 有没有真的起作用。
enum Proof {
    /// 关掉超分再做一遍，和做好的比：各抄出正中的一块，左右摆在一张能读的贴图里。
    Seeking {
        plain: ID3D11VideoProcessor,
        picture: ID3D11Texture2D,
        view: ID3D11VideoProcessorOutputView,
        patch: ID3D11Texture2D,
        size: Size,
        waiting: bool,
        same: u32,
    },
    Yes,
}

/// 两边共用的一张贴图。
struct Shared {
    theirs: ID3D11Texture2D,
    ours: wgpu::Texture,
}

/// 界面用的设备行不行，行就给出接着在后台做的事。
pub fn start(
    device: &wgpu::Device,
) -> std::result::Result<impl FnOnce() -> Option<Upscaler> + Send + use<>, Why> {
    // SAFETY: 只多拿一份 D3D12 设备的引用，不用它做会打乱 wgpu 的事。
    let dx12 = unsafe { device.as_hal::<Dx12>() }
        .map(|d| d.raw_device().clone())
        .ok_or(Why::Restart)?;
    Ok(move || Upscaler::new(dx12).ok().flatten())
}

/// 开着的句柄，用完就关。
struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: 句柄是刚建出来的，只在这里关一次。
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn some<T>(v: Option<T>) -> Result<T> {
    v.ok_or_else(Error::empty)
}

impl Upscaler {
    /// 不是 NVIDIA 的显卡、驱动没有这个扩展，都是 `None`。
    fn new(dx12: ID3D12Device) -> Result<Option<Upscaler>> {
        // SAFETY: 传进去的指针都指着活到调用之后的局部变量；共用的栅栏经句柄打开，句柄随后关掉。
        unsafe {
            let luid: LUID = dx12.GetAdapterLuid();
            let factory: IDXGIFactory4 = CreateDXGIFactory1()?;
            let adapter: IDXGIAdapter1 = factory.EnumAdapterByLuid(luid)?;
            if adapter.GetDesc1()?.VendorId != NVIDIA {
                return Ok(None);
            }
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
            let device: ID3D11Device5 = some(device)?.cast()?;
            let context: ID3D11DeviceContext4 = some(context)?.cast()?;
            let ours: ID3D12Fence = dx12.CreateFence(0, D3D12_FENCE_FLAG_SHARED)?;
            let handle =
                Handle(dx12.CreateSharedHandle(&ours, None, GENERIC_ALL.0, PCWSTR::null())?);
            let mut theirs = None;
            device.OpenSharedFence(handle.0, &mut theirs)?;
            let theirs: ID3D11Fence = some(theirs)?;
            let it = Upscaler {
                cost: Cost::new(theirs.clone()),
                video: device.cast()?,
                processor: context.cast()?,
                dx12,
                device,
                context,
                theirs,
                ours,
                value: 0,
                way: None,
            };
            let probe = it.enumerator(((1280, 720), (1920, 1080)))?;
            let probe = it.video.CreateVideoProcessor(&probe, 0)?;
            let mut can = 0u32;
            let said = it.processor.VideoProcessorGetStreamExtension(
                &probe,
                0,
                &PPE,
                size_of::<u32>() as u32,
                (&raw mut can).cast::<c_void>(),
            );
            if said < 0 || can == 0 {
                return Ok(None);
            }
            it.warm_up()?;
            Ok(Some(it))
        }
    }

    /// 先空跑一遍：第一次用时驱动要装它的模型，一百多毫秒，别让正放的片子卡一下。
    fn warm_up(&self) -> Result<()> {
        let (from, to) = ((1280, 720), (1920, 1080));
        let e = self.enumerator((from, to))?;
        let p = self.processor(&e, true)?;
        let (input, output) = (
            self.texture(from, Kind::Drawn)?,
            self.texture(to, Kind::Drawn)?,
        );
        let (input, output) = (self.source(&e, &input)?, self.view(&e, &output)?);
        // SAFETY: 都是这个设备、这个枚举器刚建的；事件由 `Handle` 关掉。
        unsafe {
            blit(&self.processor, &p, &output, &input, 0)?;
            let done = Handle(CreateEventW(None, false, false, PCWSTR::null())?);
            self.context.Flush1(D3D11_CONTEXT_TYPE_ALL, Some(done.0));
            WaitForSingleObject(done.0, 3000);
        }
        Ok(())
    }

    pub fn forget(&mut self) {
        self.way = None;
        self.cost.over = 0;
    }

    #[cfg(feature = "script")]
    pub fn took(&self) -> Option<Duration> {
        self.cost.last
    }

    /// 比过了，画面真的不一样。
    pub fn proven(&self) -> bool {
        self.way
            .as_ref()
            .is_some_and(|w| matches!(w.proof, Proof::Yes))
    }

    pub fn run(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        picture: &wgpu::Texture,
        to: Size,
        every: Duration,
    ) -> Done {
        let size = ((picture.width(), picture.height()), to);
        if self.way.as_ref().is_none_or(|w| w.size != size) {
            // 只是窗口变了大小，不用再比一遍。
            let known = self.proven() && self.way.as_ref().is_some_and(|w| w.size.0 == size.0);
            self.way = None;
            match self.prepare(device, size, known) {
                Ok(w) => self.way = Some(w),
                Err(_) => return Done::Broken,
            }
        }
        if self.is_late(every) {
            return Done::Refused(Why::Slow);
        }
        match self.draw(device, queue, picture) {
            Ok(Some(t)) => Done::Picture(t),
            Ok(None) => Done::Refused(Why::Range),
            Err(_) => Done::Broken,
        }
    }

    /// 片子每 `every` 一帧，处理一帧差不多就要这么久，一再这样就是跟不上。显卡还要画界面，留一点余地。
    fn is_late(&mut self, every: Duration) -> bool {
        if let Some(took) = self.cost.read() {
            #[cfg(feature = "script")]
            {
                self.cost.last = Some(took);
            }
            if took.mul_f32(1.15) > every {
                self.cost.over += 1;
            } else {
                self.cost.over = 0;
            }
        }
        self.cost.over >= LATE
    }

    fn enumerator(&self, (from, to): (Size, Size)) -> Result<ID3D11VideoProcessorEnumerator> {
        // 只是给驱动参考的快慢。
        let rate = DXGI_RATIONAL {
            Numerator: 30,
            Denominator: 1,
        };
        let desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: rate,
            InputWidth: from.0,
            InputHeight: from.1,
            OutputFrameRate: rate,
            OutputWidth: to.0,
            OutputHeight: to.1,
            Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
        };
        // SAFETY: 描述活到调用之后。
        unsafe { self.video.CreateVideoProcessorEnumerator(&desc) }
    }

    /// 建一个视频处理器：颜色原样进、原样出，超分开或者关。
    fn processor(
        &self,
        e: &ID3D11VideoProcessorEnumerator,
        on: bool,
    ) -> Result<ID3D11VideoProcessor> {
        let said = [VERSION, SUPER_RESOLUTION, u32::from(on)];
        // SAFETY: 扩展的内容是三个数，长度就是这个数组的，活到调用之后。
        unsafe {
            let p = self.video.CreateVideoProcessor(e, 0)?;
            let c = &self.processor;
            // 驱动自作主张的降噪、调色都不要（mpv 也关掉它）。
            c.VideoProcessorSetStreamAutoProcessingMode(&p, 0, false);
            let same = DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709;
            c.VideoProcessorSetStreamColorSpace1(&p, 0, same);
            c.VideoProcessorSetOutputColorSpace1(&p, same);
            let r = c.VideoProcessorSetStreamExtension(
                &p,
                0,
                &PPE,
                size_of_val(&said) as u32,
                said.as_ptr().cast::<c_void>(),
            );
            windows::core::HRESULT(r).ok()?;
            Ok(p)
        }
    }

    fn texture(&self, (w, h): Size, kind: Kind) -> Result<ID3D11Texture2D> {
        let drawn = (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32;
        let shared = (D3D11_RESOURCE_MISC_SHARED.0 | D3D11_RESOURCE_MISC_SHARED_NTHANDLE.0) as u32;
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: match kind {
                Kind::Read => D3D11_USAGE_STAGING,
                _ => D3D11_USAGE_DEFAULT,
            },
            BindFlags: match kind {
                Kind::Read => 0,
                _ => drawn,
            },
            CPUAccessFlags: match kind {
                Kind::Read => D3D11_CPU_ACCESS_READ.0 as u32,
                _ => 0,
            },
            MiscFlags: match kind {
                Kind::Shared => shared,
                _ => 0,
            },
        };
        let mut t = None;
        // SAFETY: 描述和放结果的地方活到调用之后。
        unsafe { self.device.CreateTexture2D(&desc, None, Some(&mut t))? };
        some(t)
    }

    /// 两边共用的一张：这边建，经句柄在 D3D12 那边打开，再交给 wgpu。
    fn shared(&self, device: &wgpu::Device, size: Size) -> Result<Shared> {
        let theirs = self.texture(size, Kind::Shared)?;
        let access = DXGI_SHARED_RESOURCE_READ.0 | DXGI_SHARED_RESOURCE_WRITE.0;
        let extent = wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        };
        let format = wgpu::TextureFormat::Rgba8Unorm;
        // SAFETY: 句柄打开后就关掉，贴图自己还有引用。描述和贴图建的时候一致：同一个设备、大小和格式，
        // 一层。两边同时能用的贴图每次提交完都回到 COMMON，也就是 wgpu 说的 PRESENT。
        let ours = unsafe {
            let from: IDXGIResource1 = theirs.cast()?;
            let handle = Handle(from.CreateSharedHandle(None, access, PCWSTR::null())?);
            let mut opened: Option<ID3D12Resource> = None;
            self.dx12.OpenSharedHandle(handle.0, &mut opened)?;
            let opened = some(opened)?;
            if !opened
                .GetDesc()
                .Flags
                .contains(D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS)
            {
                return Err(Error::empty());
            }
            let raw = wgpu::hal::dx12::Device::texture_from_raw(
                opened,
                format,
                wgpu::TextureDimension::D2,
                extent,
                1,
                1,
            );
            device.create_texture_from_hal::<Dx12>(
                raw,
                &wgpu::TextureDescriptor {
                    label: Some("ariadne upscale"),
                    size: extent,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING
                        | wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::COPY_SRC
                        | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                },
                wgpu::TextureUses::PRESENT,
            )
        };
        Ok(Shared { theirs, ours })
    }

    fn view(
        &self,
        e: &ID3D11VideoProcessorEnumerator,
        t: &ID3D11Texture2D,
    ) -> Result<ID3D11VideoProcessorOutputView> {
        let desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
            ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
            ..Default::default()
        };
        let mut v = None;
        // SAFETY: 描述和放结果的地方活到调用之后；全零就是第 0 级。
        unsafe {
            self.video
                .CreateVideoProcessorOutputView(t, e, &desc, Some(&mut v))?;
        }
        some(v)
    }

    fn source(
        &self,
        e: &ID3D11VideoProcessorEnumerator,
        t: &ID3D11Texture2D,
    ) -> Result<ID3D11VideoProcessorInputView> {
        let desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
            FourCC: 0,
            ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
            ..Default::default()
        };
        let mut v = None;
        // SAFETY: 描述和放结果的地方活到调用之后；全零就是第 0 级、第 0 层。
        unsafe {
            self.video
                .CreateVideoProcessorInputView(t, e, &desc, Some(&mut v))?;
        }
        some(v)
    }

    fn prepare(&self, device: &wgpu::Device, size: (Size, Size), known: bool) -> Result<Way> {
        let (from, to) = size;
        let enumerator = self.enumerator(size)?;
        let better = self.processor(&enumerator, true)?;
        let input = self.shared(device, from)?;
        let input_view = self.source(&enumerator, &input.theirs)?;
        let outputs = (0..OUTPUTS)
            .map(|_| {
                let t = self.shared(device, to)?;
                let v = self.view(&enumerator, &t.theirs)?;
                Ok((t, v))
            })
            .collect::<Result<_>>()?;
        let proof = if known {
            Proof::Yes
        } else {
            let picture = self.texture(to, Kind::Drawn)?;
            let patch = (PATCH.0.min(to.0), PATCH.1.min(to.1));
            Proof::Seeking {
                plain: self.processor(&enumerator, false)?,
                view: self.view(&enumerator, &picture)?,
                picture,
                patch: self.texture((patch.0 * 2, patch.1), Kind::Read)?,
                size: patch,
                waiting: false,
                same: 0,
            }
        };
        Ok(Way {
            size,
            better,
            input,
            input_view,
            outputs,
            next: 0,
            frame: 0,
            proof,
        })
    }

    /// 处理一帧；看清楚了没有作用就是 `None`。
    fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        picture: &wgpu::Texture,
    ) -> Result<Option<wgpu::Texture>> {
        let way = some(self.way.as_mut())?;
        if !way.look(&self.context)? {
            return Ok(None);
        }
        let (copied, drawn) = (self.value + 1, self.value + 2);
        let mut enc = device.create_command_encoder(&Default::default());
        enc.copy_texture_to_texture(
            picture.as_image_copy(),
            way.input.ours.as_image_copy(),
            picture.size(),
        );
        {
            // SAFETY: 只给下一次提交加一个信号，不碰队列里别的东西。
            let hal = unsafe { queue.as_hal::<Dx12>() };
            some(hal)?.add_signal_fence(self.ours.clone(), copied);
        }
        queue.submit([enc.finish()]);
        way.next = (way.next + 1) % OUTPUTS;
        way.frame = way.frame.wrapping_add(1);
        let (out, view) = &way.outputs[way.next];
        let (theirs, ours) = (out.theirs.clone(), out.ours.clone());
        // SAFETY: 界面抄好画面以后才开始读；做完了发信号，界面的下一次提交等到信号才用这一张。
        // 输出轮流用，写到的这一张，界面上一次用它的提交排在抄画面之前。
        unsafe {
            self.context.Wait(&self.theirs, copied)?;
            let r = blit(
                &self.processor,
                &way.better,
                view,
                &way.input_view,
                way.frame,
            );
            let r = r.and_then(|()| way.compare(&self.context, &self.processor, &theirs));
            // 哪怕没做成也要发信号，不能让界面一直等下去。
            self.context.Signal(&self.theirs, drawn)?;
            self.context.Flush();
            self.value = drawn;
            self.cost.measure(copied, drawn);
            r?;
            let hal = queue.as_hal::<Dx12>();
            some(hal)?.add_wait_fence(self.ours.clone(), drawn);
        }
        Ok(Some(ours))
    }
}

enum Kind {
    /// 两边共用。
    Shared,
    /// 只在这边画。
    Drawn,
    /// 读回内存。
    Read,
}

/// 视频处理器做一遍。
///
/// # Safety
///
/// 几样东西要是同一个设备、同一个枚举器建出来的。
unsafe fn blit(
    c: &ID3D11VideoContext1,
    p: &ID3D11VideoProcessor,
    to: &ID3D11VideoProcessorOutputView,
    from: &ID3D11VideoProcessorInputView,
    frame: u32,
) -> Result<()> {
    let mut stream = [D3D11_VIDEO_PROCESSOR_STREAM {
        Enable: true.into(),
        pInputSurface: ManuallyDrop::new(Some(from.clone())),
        ..Default::default()
    }];
    // SAFETY: 数组活到调用之后，里面多拿的一份引用随后放掉，只放一次。
    unsafe {
        let r = c.VideoProcessorBlt(p, to, frame, &stream);
        ManuallyDrop::drop(&mut stream[0].pInputSurface);
        r
    }
}

impl Way {
    /// 上一次抄出来的两块要是到了，就比一比。确定没有作用是 `false`。
    fn look(&mut self, c: &ID3D11DeviceContext4) -> Result<bool> {
        let Proof::Seeking {
            patch,
            size: (w, h),
            waiting,
            same,
            ..
        } = &mut self.proof
        else {
            return Ok(true);
        };
        if !*waiting {
            return Ok(true);
        }
        let (w, h) = (*w as usize, *h as usize);
        let mut m = D3D11_MAPPED_SUBRESOURCE::default();
        let flags = D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32;
        // SAFETY: 映射成功后有 `h` 行、每行 `RowPitch` 字节，一行里是左右两块；读完就还回去。
        let seen = unsafe {
            if let Err(e) = c.Map(&*patch, 0, D3D11_MAP_READ, flags, Some(&mut m)) {
                // 还没做完，下一帧再看。
                let busy = e.code() == windows::Win32::Graphics::Dxgi::DXGI_ERROR_WAS_STILL_DRAWING;
                return if busy { Ok(true) } else { Err(e) };
            }
            let pitch = m.RowPitch as usize;
            let all = std::slice::from_raw_parts(m.pData.cast::<u8>(), pitch * (h - 1) + w * 8);
            let seen = judge(all, pitch, w);
            c.Unmap(&*patch, 0);
            seen
        };
        *waiting = false;
        match seen {
            Seen::Different => self.proof = Proof::Yes,
            Seen::Same => *same += 1,
            Seen::Flat => {}
        }
        Ok(!matches!(&self.proof, Proof::Seeking { same, .. } if *same >= SAME))
    }

    /// 关掉超分再做一遍，把两边正中的一块抄出来。
    fn compare(
        &mut self,
        c: &ID3D11DeviceContext4,
        p: &ID3D11VideoContext1,
        better: &ID3D11Texture2D,
    ) -> Result<()> {
        let Proof::Seeking {
            plain,
            picture,
            view,
            patch,
            size: (w, h),
            waiting,
            ..
        } = &mut self.proof
        else {
            return Ok(());
        };
        if *waiting {
            return Ok(());
        }
        let to = self.size.1;
        let (left, top) = ((to.0 - *w) / 2, (to.1 - *h) / 2);
        let part = D3D11_BOX {
            left,
            top,
            front: 0,
            right: left + *w,
            bottom: top + *h,
            back: 1,
        };
        // SAFETY: 都是同一个设备建的；要抄的一块在画面以内，`patch` 正好放得下两块。
        unsafe {
            blit(p, plain, view, &self.input_view, self.frame)?;
            c.CopySubresourceRegion(&*patch, 0, 0, 0, 0, better, 0, Some(&part));
            c.CopySubresourceRegion(&*patch, 0, *w, 0, 0, &*picture, 0, Some(&part));
        }
        *waiting = true;
        Ok(())
    }
}

#[derive(Debug, PartialEq)]
pub(super) enum Seen {
    Different,
    Same,
    /// 一片黑或者一片纯色，做没做都一样，看不出来。
    Flat,
}

/// 每行左边 `w` 个点是做过的，右边 `w` 个点是没做的。
pub(super) fn judge(all: &[u8], pitch: usize, w: usize) -> Seen {
    let (mut apart, mut count) = (0u64, 0u64);
    let (mut low, mut high) = (255u8, 0u8);
    for line in all.chunks(pitch) {
        let (a, b) = line[..w * 8].split_at(w * 4);
        for (a, b) in a.chunks_exact(4).zip(b.chunks_exact(4)) {
            for i in 0..3 {
                apart += u64::from(a[i].abs_diff(b[i])).pow(2);
            }
            low = low.min(b[1]);
            high = high.max(b[1]);
            count += 3;
        }
    }
    // 均方差过了 0.05 就不是取整的零头。
    if apart * 20 > count {
        Seen::Different
    } else if high.saturating_sub(low) < 24 {
        Seen::Flat
    } else {
        Seen::Same
    }
}
