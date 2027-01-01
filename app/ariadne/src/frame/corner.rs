//! 窗口的圆角。
//!
//! Windows 11 给窗口的圆角固定是 8 像素，和里面 16、24 像素的玻璃对不上，程序也没有办法让它改大。
//! 这里改由自己来：画面（wgpu 的那一层，见它的 `dx12::round`）和窗口的背景都由系统的合成器裁成
//! [`ROUND`] 那么圆，边缘是平滑的，界面自己不用多画什么。
//!
//! - 背景：系统的云母也只按 8 像素裁，所以不用它，拿系统公开的“模糊过的壁纸”按同一个配方调出来，
//!   颜色和系统铺的逐点一样；窗口不在前面、关掉了“透明效果”、省电的时候，同样换成纯色。
//! - 影子：仍由系统画，从 8 像素的圆角往外。我们的圆角让出来的那一小块它不管，在四个角上补。
//!
//! 最大化、贴边分屏和全屏时没有圆角。

use std::cell::RefCell;
use std::mem::ManuallyDrop;

use slint::wgpu_30::wgpu;
use windows::Foundation::{PropertyValue, TimeSpan};
use windows::Graphics::Effects::{IGraphicsEffect, IGraphicsEffectSource};
use windows::System::DispatcherQueueController;
use windows::System::Power::{EnergySaverStatus, PowerManager};
use windows::UI::Color;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{
    CompositionBrush, CompositionColorBrush, CompositionColorGradientStop,
    CompositionEffectSourceParameter, CompositionMappingMode, CompositionRadialGradientBrush,
    CompositionRoundedRectangleGeometry, Compositor, ContainerVisual, SpriteVisual,
};
use windows::UI::ViewManagement::UISettings;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_BLEND_MODE, D2D1_BLEND_MODE_COLOR, D2D1_BLEND_MODE_LUMINOSITY,
};
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetForegroundWindow, IsWindowArranged, IsZoomed,
};
use windows::core::{GUID, HSTRING, IInspectable, Interface, Result};
use windows_numerics::{Vector2, Vector3};

/// 多圆，界面坐标：和板子一样，也正好比标题栏的长条大出它离窗口边的那一圈。
pub const ROUND: f32 = 24.0;
/// 系统的影子从哪里开始画：离窗口边多远，那里的圆角多大。
const INSET: f32 = 2.0;
const SYSTEM: f32 = 8.0;
/// 云母换成纯色、换回来用多久，毫秒。
const TURN: i64 = 167;

/// 影子在角上多深，照系统画的量出来再往里接：深色、浅色，不在前面、在前面；上面两角、下面两角；
/// 挨着窗口的地方、挨着系统影子的地方。
const SHADE: [[[[f32; 2]; 2]; 2]; 2] = [
    [
        [[0.086, 0.058], [0.182, 0.147]],
        [[0.120, 0.096], [0.241, 0.206]],
    ],
    [
        [[0.195, 0.139], [0.365, 0.298]],
        [[0.262, 0.205], [0.487, 0.410]],
    ],
];

/// D2D 的一种效果，交给合成器去编。
///
/// 这里自己没有不安全的代码，是 `implement` 展开出来的：替 COM 对象写引用计数和接口表。
#[allow(unsafe_code)]
mod effect {
    use windows::Foundation::IPropertyValue;
    use windows::Graphics::Effects::{
        IGraphicsEffect, IGraphicsEffect_Impl, IGraphicsEffectSource, IGraphicsEffectSource_Impl,
    };
    use windows::Win32::Foundation::{E_BOUNDS, E_INVALIDARG};
    use windows::Win32::System::WinRT::Graphics::Direct2D::{
        GRAPHICS_EFFECT_PROPERTY_MAPPING, IGraphicsEffectD2D1Interop,
        IGraphicsEffectD2D1Interop_Impl,
    };
    use windows::core::{GUID, HSTRING, PCWSTR, Result, implement};

    #[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
    pub struct Effect {
        pub id: GUID,
        pub values: Vec<IPropertyValue>,
        pub from: Vec<IGraphicsEffectSource>,
    }

    impl IGraphicsEffectSource_Impl for Effect_Impl {}

    impl IGraphicsEffect_Impl for Effect_Impl {
        fn Name(&self) -> Result<HSTRING> {
            Ok(HSTRING::new())
        }
        fn SetName(&self, _: &HSTRING) -> Result<()> {
            Ok(())
        }
    }

    impl IGraphicsEffectD2D1Interop_Impl for Effect_Impl {
        fn GetEffectId(&self) -> Result<GUID> {
            Ok(self.id)
        }
        fn GetNamedPropertyMapping(
            &self,
            _: &PCWSTR,
            _: *mut u32,
            _: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING,
        ) -> Result<()> {
            Err(E_INVALIDARG.into())
        }
        fn GetPropertyCount(&self) -> Result<u32> {
            Ok(self.values.len() as u32)
        }
        fn GetProperty(&self, i: u32) -> Result<IPropertyValue> {
            let value = self.values.get(i as usize).cloned();
            value.ok_or(E_BOUNDS.into())
        }
        fn GetSource(&self, i: u32) -> Result<IGraphicsEffectSource> {
            self.from.get(i as usize).cloned().ok_or(E_BOUNDS.into())
        }
        fn GetSourceCount(&self) -> Result<u32> {
            Ok(self.from.len() as u32)
        }
    }
}
use effect::Effect;

const FLOOD: GUID = GUID::from_u128(0x61c23c20_ae69_4d8e_94cf_50078df638f2);
const OPACITY: GUID = GUID::from_u128(0x811d79a4_de28_4454_8094_c64685f8bd4c);
const BLEND: GUID = GUID::from_u128(0x81c5b77b_13f8_4cdd_ad20_c890547ac65d);

fn effect(
    id: GUID,
    value: IInspectable,
    from: Vec<IGraphicsEffectSource>,
) -> Result<IGraphicsEffectSource> {
    let values = vec![value.cast()?];
    IGraphicsEffect::from(Effect { id, values, from }).cast()
}

fn flood(gray: f32, deep: f32) -> Result<IGraphicsEffectSource> {
    let all = effect(
        FLOOD,
        PropertyValue::CreateSingleArray(&[gray, gray, gray, 1.0])?,
        vec![],
    )?;
    effect(OPACITY, PropertyValue::CreateSingle(deep)?, vec![all])
}

fn blend(
    mode: D2D1_BLEND_MODE,
    back: IGraphicsEffectSource,
    front: IGraphicsEffectSource,
) -> Result<IGraphicsEffectSource> {
    let mode = PropertyValue::CreateUInt32(mode.0 as u32)?;
    effect(BLEND, mode, vec![back, front])
}

/// 云母的底色，也是它换成的纯色。
fn gray(dark: bool) -> u8 {
    if dark { 32 } else { 243 }
}

/// 系统的云母：模糊过的壁纸，明暗换成底色的，再拿底色把颜色压淡。
fn mica(c: &Compositor, dark: bool) -> Result<CompositionBrush> {
    let tint = f32::from(gray(dark)) / 255.0;
    let name = HSTRING::from("paper");
    let paper = CompositionEffectSourceParameter::Create(&name)?.cast()?;
    let lit = blend(D2D1_BLEND_MODE_COLOR, paper, flood(tint, 1.0)?)?;
    let pale = flood(tint, if dark { 0.8 } else { 0.5 })?;
    let all: IGraphicsEffect = blend(D2D1_BLEND_MODE_LUMINOSITY, lit, pale)?.cast()?;
    let brush = c.CreateEffectFactory(&all)?.CreateBrush()?;
    brush.SetSourceParameter(&name, &c.TryCreateBlurredWallpaperBackdropBrush()?)?;
    brush.cast()
}

/// 角上的一块影子。
struct Patch {
    at: SpriteVisual,
    brush: CompositionRadialGradientBrush,
    stops: [CompositionColorGradientStop; 2],
}

struct Own {
    window: HWND,
    c: Compositor,
    _queue: Option<DispatcherQueueController>,
    _target: DesktopWindowTarget,
    /// 背景：纯色在下，云母在上。
    back: ContainerVisual,
    shape: CompositionRoundedRectangleGeometry,
    solid: SpriteVisual,
    plain: CompositionColorBrush,
    paper: SpriteVisual,
    micas: [CompositionBrush; 2],
    /// 四角的影子，只在系统不画的地方露出来。
    shade: ContainerVisual,
    hole: CompositionRoundedRectangleGeometry,
    patches: [Patch; 4],
    /// 要不要云母（设置里可以关）。
    mica: bool,
    dark: bool,
    live: bool,
    /// 系统让不让透明。
    clear: bool,
    /// 宽、高、圆角，物理像素。
    now: [f32; 3],
}

thread_local! {
    /// 不释放，随进程一起由系统回收：线程结束时合成器可能已经不在了。
    static OWN: RefCell<ManuallyDrop<Option<Own>>> = const { RefCell::new(ManuallyDrop::new(None)) };
}

/// 系统现在给不给透明：关掉了“透明效果”，或者在省电，就不给。问不到是 `None`。
fn clear() -> Option<bool> {
    let on = UISettings::new().and_then(|s| s.AdvancedEffectsEnabled());
    let saving = PowerManager::EnergySaverStatus().is_ok_and(|s| s == EnergySaverStatus::On);
    on.ok().map(|on| on && !saving)
}

fn black(deep: f32) -> Color {
    Color {
        A: (deep * 255.0).round() as u8,
        R: 0,
        G: 0,
        B: 0,
    }
}

impl Own {
    #[allow(unsafe_code)]
    fn new(window: HWND, mica_on: bool, dark: bool) -> Result<Self> {
        // 合成器要线程上有一个任务队列；已经有了就用那个。
        let options = DispatcherQueueOptions {
            dwSize: size_of::<DispatcherQueueOptions>() as u32,
            threadType: DQTYPE_THREAD_CURRENT,
            apartmentType: DQTAT_COM_NONE,
        };
        // SAFETY: 参数填好了大小，只在调用期间用。
        let queue = unsafe { CreateDispatcherQueueController(options) }.ok();
        let c = Compositor::new()?;
        let maker: ICompositorDesktopInterop = c.cast()?;
        // SAFETY: `window` 是这个线程上正开着的窗口；放在画面那一层的下面。
        let target = unsafe { maker.CreateDesktopWindowTarget(window, false) }?;
        let root = c.CreateContainerVisual()?;
        target.SetRoot(&root)?;

        let shade = c.CreateContainerVisual()?;
        let hole = c.CreateRoundedRectangleGeometry()?;
        shade.SetClip(&c.CreateGeometricClipWithGeometry(&hole)?)?;
        let patch = || -> Result<Patch> {
            let brush = c.CreateRadialGradientBrush()?;
            brush.SetMappingMode(CompositionMappingMode::Absolute)?;
            let stop = |at| c.CreateColorGradientStopWithOffsetAndColor(at, black(0.0));
            let stops = [stop(0.0)?, stop(1.0)?];
            for s in &stops {
                brush.ColorStops()?.Append(s)?;
            }
            let at = c.CreateSpriteVisual()?;
            at.SetBrush(&brush)?;
            shade.Children()?.InsertAtTop(&at)?;
            Ok(Patch { at, brush, stops })
        };
        let patches = [patch()?, patch()?, patch()?, patch()?];

        let back = c.CreateContainerVisual()?;
        let shape = c.CreateRoundedRectangleGeometry()?;
        back.SetClip(&c.CreateGeometricClipWithGeometry(&shape)?)?;
        let solid = c.CreateSpriteVisual()?;
        let plain = c.CreateColorBrush()?;
        solid.SetBrush(&plain)?;
        let paper = c.CreateSpriteVisual()?;
        back.Children()?.InsertAtTop(&solid)?;
        back.Children()?.InsertAtTop(&paper)?;
        root.Children()?.InsertAtTop(&shade)?;
        root.Children()?.InsertAtTop(&back)?;
        let own = Self {
            window,
            micas: [mica(&c, false)?, mica(&c, true)?],
            c,
            _queue: queue,
            _target: target,
            back,
            shape,
            solid,
            plain,
            paper,
            shade,
            hole,
            patches,
            mica: mica_on,
            dark,
            // SAFETY: 只问系统哪个窗口在前面。
            live: unsafe { GetForegroundWindow() } == window,
            clear: clear().unwrap_or(true),
            now: [0.0; 3],
        };
        own.dress()?;
        let paper = if own.papered() { 1.0 } else { 0.0 };
        own.paper.SetOpacity(paper)?;
        Ok(own)
    }

    /// 现在是不是云母。
    fn papered(&self) -> bool {
        self.mica && self.live && self.clear
    }

    /// 深浅、在不在前面变了：换颜色。
    fn dress(&self) -> Result<()> {
        let [r, g, b] = match (self.mica, self.dark) {
            (true, dark) => [gray(dark); 3],
            // 不要云母时，界面自己铺满底色（look.slint 的 `surface`），这里只在圆角边上露出一点点。
            (false, true) => [0x1b, 0x1b, 0x1e],
            (false, false) => [0xf6, 0xf4, 0xf1],
        };
        let plain = Color {
            A: 255,
            R: r,
            G: g,
            B: b,
        };
        self.plain.SetColor(plain)?;
        self.paper.SetBrush(&self.micas[usize::from(self.dark)])?;
        let deep = SHADE[usize::from(self.dark)][usize::from(self.live)];
        for (i, p) in self.patches.iter().enumerate() {
            for (stop, deep) in p.stops.iter().zip(deep[i / 2]) {
                stop.SetColor(black(deep))?;
            }
        }
        Ok(())
    }

    /// 云母和纯色之间慢慢换过去，和系统的一样。
    fn turn(&self) -> Result<()> {
        self.dress()?;
        let a = self.c.CreateScalarKeyFrameAnimation()?;
        a.InsertKeyFrame(1.0, if self.papered() { 1.0 } else { 0.0 })?;
        a.SetDuration(TimeSpan {
            Duration: TURN * 10_000,
        })?;
        self.paper.StartAnimation(&"Opacity".into(), &a)
    }

    /// 窗口的大小、圆角变了，物理像素；`scale` 是一个界面坐标多少像素。
    fn fit(&mut self, now: [f32; 3], scale: f32) -> Result<()> {
        if std::mem::replace(&mut self.now, now) == now {
            return Ok(());
        }
        let [w, h, r] = now;
        let size = Vector2 { X: w, Y: h };
        let same = |r| Vector2 { X: r, Y: r };
        for v in [&self.solid, &self.paper] {
            v.SetSize(size)?;
        }
        self.back.SetSize(size)?;
        self.shape.SetSize(size)?;
        self.shape.SetCornerRadius(same(r))?;
        self.shade.SetIsVisible(r > 0.0)?;
        if r > 0.0 {
            let inset = (INSET * scale).round();
            // （两边的弧各有一圈半透明的边，正好重合会透出亮的，所以这边的弧小半个像素。）
            let hole = SYSTEM * scale - inset - 0.5;
            self.shade.SetSize(size)?;
            self.hole.SetOffset(same(inset))?;
            self.hole.SetSize(Vector2 {
                X: w - 2.0 * inset,
                Y: h - 2.0 * inset,
            })?;
            self.hole.SetCornerRadius(same(hole))?;
            // 渐变的圆心就是圆角的圆心，从我们的圆弧画到系统的圆弧。
            let far = (r - inset - hole) * std::f32::consts::SQRT_2 + hole;
            for (i, p) in self.patches.iter().enumerate() {
                let (right, below) = (i % 2 == 1, i / 2 == 1);
                p.at.SetSize(same(r))?;
                p.at.SetOffset(Vector3 {
                    X: if right { w - r } else { 0.0 },
                    Y: if below { h - r } else { 0.0 },
                    Z: 0.0,
                })?;
                p.brush.SetEllipseCenter(Vector2 {
                    X: if right { 0.0 } else { r },
                    Y: if below { 0.0 } else { r },
                })?;
                p.brush.SetEllipseRadius(same(far))?;
                p.stops[0].SetOffset(r / far)?;
            }
        }
        wgpu::hal::dx12::round(self.window.0 as isize, [w, h], r);
        Ok(())
    }
}

/// 从现在起圆角归这里管。系统不行的话就还是系统的，返回的是成没成。
pub fn install(window: isize, mica: bool, dark: bool) -> bool {
    let own = Own::new(HWND(window as *mut _), mica, dark);
    if let Err(e) = &own {
        eprintln!("无法绘制窗口圆角：{e}");
    }
    let done = own.is_ok();
    OWN.set(ManuallyDrop::new(own.ok()));
    done
}

/// 圆角是不是归这里管。
pub fn ours() -> bool {
    OWN.with_borrow(|o| o.is_some())
}

/// 改一点什么。正在改的时候又绕回来就算了，那一次会做完。
fn with(f: impl FnOnce(&mut Own) -> Result<()>) {
    OWN.with(|o| {
        if let Ok(mut o) = o.try_borrow_mut()
            && let Some(o) = o.as_mut()
            && let Err(e) = f(o)
        {
            eprintln!("无法绘制窗口圆角：{e}");
        }
    });
}

/// 窗口的轮廓：四周有没有细线；圆角多大，界面坐标。
pub type Outline = (bool, f32);

/// 窗口动过了（大小、缩放、是不是占满屏幕或者贴着边），背景和圆角跟上。返回现在的轮廓。
#[allow(unsafe_code)]
pub fn follow(window: HWND) -> Outline {
    let mut r = RECT::default();
    // SAFETY: `window` 是这个线程上的窗口，结果写进 `r`。
    let known = unsafe { GetClientRect(window, &mut r) }.is_ok();
    // SAFETY: 只读窗口的状态。
    let scale = unsafe { GetDpiForWindow(window) } as f32 / 96.0;
    // SAFETY: 同上。
    let whole = unsafe { IsZoomed(window) }.as_bool() || super::is_full();
    // SAFETY: 同上。
    let aside = unsafe { IsWindowArranged(window) }.as_bool();
    let mut ours = false;
    with(|o| {
        ours = o.window == window;
        // 最小化时大小是零，还是原来的样子。
        if ours && known && r.right > 0 && r.bottom > 0 {
            let round = if whole || aside {
                0.0
            } else {
                (ROUND * scale).round()
            };
            o.fit([r.right as f32, r.bottom as f32, round], scale)?;
        }
        Ok(())
    });
    match (ours && !whole, aside) {
        (false, _) => (false, 0.0),
        (true, true) => (true, 0.0),
        (true, false) => (true, ROUND),
    }
}

/// 窗口到前面来了，或者不在前面了。
pub fn live(on: bool) {
    with(|o| match std::mem::replace(&mut o.live, on) == on {
        true => Ok(()),
        false => o.turn(),
    });
}

/// 换了深浅。
pub fn dark(on: bool) {
    with(|o| match std::mem::replace(&mut o.dark, on) == on {
        true => Ok(()),
        false => o.turn(),
    });
}

/// 系统的设置变了，可能是“透明效果”或者省电。
pub fn again() {
    with(|o| {
        let clear = clear().unwrap_or(o.clear);
        match std::mem::replace(&mut o.clear, clear) == clear {
            true => Ok(()),
            false => o.turn(),
        }
    });
}
