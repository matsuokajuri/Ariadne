//! Ariadne's addition: windows whose content has rounder corners than the 8 pixels of Windows 11.
//! See [`round`].

use core::{cell::RefCell, mem::ManuallyDrop};
use std::{thread_local, vec::Vec};

use windows::{
    core::Result,
    Win32::{
        Foundation::HWND,
        Graphics::DirectComposition::{
            IDCompositionDevice, IDCompositionVisual, DCOMPOSITION_BORDER_MODE_SOFT,
        },
    },
};

struct Window {
    handle: isize,
    size: [f32; 2],
    radius: f32,
    /// Where the content is shown; none as long as there is no surface.
    shown: Option<(IDCompositionDevice, IDCompositionVisual)>,
}

thread_local! {
    /// Never released: at the end of the thread the composition engine may be gone.
    static WINDOWS: RefCell<ManuallyDrop<Vec<Window>>> =
        const { RefCell::new(ManuallyDrop::new(Vec::new())) };
}

/// Cuts the content of a window of this size (physical pixels) to a rounded rectangle; `0.0`
/// leaves it as it is. To be called on the thread that configures the surface, before or after
/// it exists, and again whenever the size changes. Only has an effect with
/// `Dx12SwapchainKind::DxgiFromVisual`.
pub fn round(window: isize, size: [f32; 2], radius: f32) {
    with(window, |w| {
        (w.size, w.radius) = (size, radius);
        w.cut();
    });
}

/// The surface of a window has a new visual.
pub(super) fn shown(window: HWND, device: &IDCompositionDevice, visual: &IDCompositionVisual) {
    with(window.0 as isize, |w| {
        w.shown = Some((device.clone(), visual.clone()));
        if w.radius > 0.0 {
            w.cut();
        }
    });
}

/// And this is how it goes.
pub(super) fn gone(visual: &IDCompositionVisual) {
    let _ = WINDOWS.try_with(|all| {
        if let Ok(mut all) = all.try_borrow_mut() {
            for w in all.iter_mut() {
                if w.shown.as_ref().is_some_and(|(_, v)| v == visual) {
                    w.shown = None;
                }
            }
        }
    });
}

fn with(handle: isize, f: impl FnOnce(&mut Window)) {
    WINDOWS.with(|all| {
        let Ok(mut all) = all.try_borrow_mut() else {
            return;
        };
        let at = all.iter().position(|w| w.handle == handle);
        let at = at.unwrap_or_else(|| {
            all.push(Window {
                handle,
                size: [0.0; 2],
                radius: 0.0,
                shown: None,
            });
            all.len() - 1
        });
        f(&mut all[at]);
    });
}

impl Window {
    fn cut(&self) {
        if let Some((device, visual)) = &self.shown {
            if let Err(err) = unsafe { cut(device, visual, self.size, self.radius) } {
                log::error!("Rounding the corners of the window failed: {err}");
            }
        }
    }
}

unsafe fn cut(
    device: &IDCompositionDevice,
    visual: &IDCompositionVisual,
    [width, height]: [f32; 2],
    radius: f32,
) -> Result<()> {
    unsafe {
        if radius > 0.0 {
            let clip = device.CreateRectangleClip()?;
            clip.SetLeft2(0.0)?;
            clip.SetTop2(0.0)?;
            clip.SetRight2(width)?;
            clip.SetBottom2(height)?;
            clip.SetTopLeftRadiusX2(radius)?;
            clip.SetTopLeftRadiusY2(radius)?;
            clip.SetTopRightRadiusX2(radius)?;
            clip.SetTopRightRadiusY2(radius)?;
            clip.SetBottomLeftRadiusX2(radius)?;
            clip.SetBottomLeftRadiusY2(radius)?;
            clip.SetBottomRightRadiusX2(radius)?;
            clip.SetBottomRightRadiusY2(radius)?;
            visual.SetBorderMode(DCOMPOSITION_BORDER_MODE_SOFT)?;
            visual.SetClip(&clip)?;
        } else {
            visual.SetClip(None)?;
        }
        device.Commit()
    }
}
