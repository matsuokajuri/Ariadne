// Added by Ariadne (see patches/ariadne-glass.patch), under the crate's licence.
// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

//! Lets an application draw some of the `backdrop-blur`s itself, with what is under them at
//! hand: glass that bends what lies behind it instead of only blurring it.

#[cfg(feature = "wgpu-30")]
use std::cell::RefCell;

#[cfg(feature = "wgpu-30")]
use wgpu_30 as wgpu;

/// A `backdrop-blur` of at least this many logical pixels is not a blur but the number of a
/// kind of glass, for [`Glass::draw`]. Without one installed nothing is drawn for it.
pub const FIRST_KIND: f32 = 1000.0;

/// A piece of glass, in device pixels of the target.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pane {
    /// The value of `backdrop-blur`, in logical pixels.
    pub kind: f32,
    /// Left, top, width and height.
    pub place: [f32; 4],
    /// Of every corner: the top left one of the element.
    pub radius: f32,
    /// The radii of the other corners, in logical pixels: glass is alike at all of them, which
    /// leaves these to tell [`Glass::draw`] something else.
    pub more: [f32; 3],
    /// Device pixels per logical pixel, the scaling of the element included.
    pub scale: f32,
    pub opacity: f32,
    /// Left, top, right and bottom of what may be drawn on.
    pub clip: [f32; 4],
    /// The target is a layer: something that fades as a whole, or has its corners cut off. What to
    /// add to a place in it to come to where that shows in the window, right for the middle of the
    /// pane. A layer holds its rows from the bottom up; the numbers above count from the top all
    /// the same.
    pub layer: Option<[f32; 2]>,
}

/// See [`set`].
#[cfg(feature = "wgpu-30")]
pub trait Glass {
    /// Records how to draw `panes` onto `target`: the window, or a layer that will be laid onto it.
    /// `window` will hold everything that lies under them but one another and what else is in the
    /// layer: where they overlap, a later one lies on top. All the commands of a frame are submitted
    /// together: what is written to a buffer in one call must not be written over in the next.
    fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        window: &wgpu::TextureView,
        target: &wgpu::TextureView,
        panes: &[Pane],
    ) -> Option<wgpu::CommandBuffer>;

    /// Whether `pane` shows nothing for now. It is still handed to [`Self::draw`], but what lies
    /// under it need not be there yet.
    fn rests(&mut self, _pane: &Pane) -> bool {
        false
    }
}

#[cfg(feature = "wgpu-30")]
thread_local! {
    static GLASS: RefCell<Option<Box<dyn Glass>>> = const { RefCell::new(None) };
}

/// Installs what draws the glass in the windows of this thread. `None` takes it away again,
/// which has to happen before the thread ends: wgpu can't free its textures while
/// thread-locals are being destroyed.
#[cfg(feature = "wgpu-30")]
pub fn set(glass: Option<Box<dyn Glass>>) {
    let before = GLASS.with(|g| std::mem::replace(&mut *g.borrow_mut(), glass));
    drop(before);
}

#[cfg(feature = "wgpu-30")]
pub(crate) fn installed() -> bool {
    GLASS.with(|g| g.borrow().is_some())
}

#[cfg(feature = "wgpu-30")]
pub(crate) fn rests(pane: &Pane) -> bool {
    GLASS.with(|g| g.borrow_mut().as_mut().is_some_and(|g| g.rests(pane)))
}

#[cfg(feature = "wgpu-30")]
pub(crate) fn draw(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    window: &wgpu::TextureView,
    target: &wgpu::TextureView,
    panes: &[Pane],
) -> Option<wgpu::CommandBuffer> {
    GLASS.with(|g| g.borrow_mut().as_mut()?.draw(device, queue, window, target, panes))
}
