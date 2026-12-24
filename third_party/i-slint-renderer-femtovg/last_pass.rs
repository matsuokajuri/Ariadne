// Added by Ariadne (see patches/ariadne-last-pass.patch), under the crate's licence.
// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

//! A pass between the scene and the window's surface, for an application that manages colour
//! itself: an HDR surface, or a display with its own profile.
//!
//! While there is one, the scene is drawn into half floats, sRGB-encoded and with
//! premultiplied alpha like it would be on the surface. Images may hold values above 1.

use std::cell::RefCell;
use std::collections::HashMap;

use wgpu_30 as wgpu;

/// See [`set`].
pub trait LastPass {
    /// Asked before each frame of the window: the format and colour space the surface should
    /// have, or `None` to draw on the surface directly, as if there was no last pass.
    fn surface(
        &mut self,
        surface: &wgpu::Surface<'static>,
        adapter: &wgpu::Adapter,
    ) -> Option<(wgpu::TextureFormat, wgpu::SurfaceColorSpace)>;

    /// Draws `scene` onto `surface`, both of the same size.
    fn run(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene: &wgpu::Texture,
        surface: &wgpu::Texture,
    );
}

thread_local! {
    static PASS: RefCell<Option<Box<dyn LastPass>>> = const { RefCell::new(None) };
    static REAL: RefCell<HashMap<wgpu::Texture, wgpu::Texture>> = RefCell::new(HashMap::new());
}

/// Installs the last pass for the windows of this thread.
pub fn set(pass: Option<Box<dyn LastPass>>) {
    PASS.with(|p| *p.borrow_mut() = pass);
}

/// Drops the last pass and the textures of [`stand_in`]. To be called before the thread ends:
/// wgpu can't free them while thread-locals are being destroyed.
pub fn clear() {
    let pass = PASS.with(|p| p.borrow_mut().take());
    let real = REAL.with(|m| std::mem::take(&mut *m.borrow_mut()));
    drop((pass, real));
}

/// An image made from the texture `shown` is drawn with `real` instead, which may have any
/// filterable format; `None` ends that. Slint itself only takes 8-bit textures.
pub fn stand_in(shown: &wgpu::Texture, real: Option<wgpu::Texture>) {
    // An image dropped as the thread ends may come after the map.
    let _ = REAL.try_with(|m| {
        let mut m = m.borrow_mut();
        match real {
            Some(r) => m.insert(shown.clone(), r),
            None => m.remove(shown),
        }
    });
}

pub(crate) fn real(shown: wgpu::Texture) -> wgpu::Texture {
    REAL.with(|m| m.borrow().get(&shown).cloned()).unwrap_or(shown)
}

pub(crate) fn wanted(
    surface: &wgpu::Surface<'static>,
    adapter: &wgpu::Adapter,
) -> Option<(wgpu::TextureFormat, wgpu::SurfaceColorSpace)> {
    PASS.with(|p| p.borrow_mut().as_mut()?.surface(surface, adapter))
}

pub(crate) fn run(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    scene: &wgpu::Texture,
    surface: &wgpu::Texture,
) {
    PASS.with(|p| {
        if let Some(p) = p.borrow_mut().as_mut() {
            p.run(device, queue, scene, surface);
        }
    });
}
