// Added by Ariadne (see patches/ariadne-content-tree.patch), under the crate's licence.
// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

//! A part of the accessibility tree that the application builds itself, for what it draws as
//! pictures: the text of a page, the cells of a table.
//!
//! The item with the accessible-id [`ID`] stands for it. Its place in the tree is taken by the
//! tree the application gives, which has node IDs of its own, and while no item with a role of
//! its own has the focus, the focus is where that tree says.

use std::cell::RefCell;
use std::rc::Rc;

use accesskit::{ActionRequest, TreeId, TreeUpdate, Uuid};
use i_slint_core::api::Window;
use i_slint_core::window::WindowInner;

use crate::winitwindowadapter::WinitWindowAdapter;

/// The accessible-id of the item the content is shown in.
pub const ID: &str = "content";

/// The tree the content's nodes belong to.
pub const TREE: TreeId = TreeId(Uuid::from_u128(0x5a_a5c1_0b7d_4e0e_9d53_6b1f_7a21_a7e1));

/// What the application does for assistive technology.
pub trait Content {
    /// All of the tree, with its `tree` set, for a reader that knows nothing of it yet.
    /// `None` while there is nothing to show: the item is an ordinary one then.
    fn whole(&self) -> Option<TreeUpdate>;
    /// Something is asked of one of the tree's nodes.
    fn act(&self, request: ActionRequest);
}

thread_local! {
    static CONTENT: RefCell<Option<Rc<dyn Content>>> = const { RefCell::new(None) };
}

/// Sets who builds the content. There is one, whichever window has the item.
pub fn install(content: Rc<dyn Content>) {
    CONTENT.with(|c| *c.borrow_mut() = Some(content));
}

pub(crate) fn installed() -> Option<Rc<dyn Content>> {
    CONTENT.with(|c| c.borrow().clone())
}

/// Why the window's adapter can't be had.
enum Away {
    /// There is none.
    Gone,
    /// It is at work. Building the tree can run the application's own callbacks, which may well
    /// come here.
    Busy,
}

fn with_adapter<R>(
    window: &Window,
    f: impl FnOnce(&mut crate::accesskit::AccessKitAdapter) -> R,
) -> Result<R, Away> {
    let adapter = WindowInner::from_pub(window).window_adapter();
    let adapter = adapter.internal(i_slint_core::InternalToken).ok_or(Away::Gone)?;
    let adapter = (adapter as &dyn std::any::Any).downcast_ref::<WinitWindowAdapter>();
    let cell = adapter.and_then(|a| a.accesskit_adapter()).ok_or(Away::Gone)?;
    let mut access = cell.try_borrow_mut().map_err(|_| Away::Busy)?;
    Ok(f(&mut access))
}

/// Whether anything reads the window's accessibility tree at the moment.
pub fn is_read(window: &Window) -> bool {
    match with_adapter(window, |a| a.is_read()) {
        Ok(read) => read,
        // Nobody else has a tree built.
        Err(Away::Busy) => true,
        Err(Away::Gone) => false,
    }
}

/// Sends what has changed of the content. Before the first time and when there was nothing to
/// show, [`Content::whole`] is asked instead.
pub fn update(window: &Window, update: TreeUpdate) {
    if let Err(Away::Busy) = with_adapter(window, |a| a.update_content(update)) {
        reload_later(window);
    }
}

/// The content came to be or is gone: the item is to be looked at again.
pub fn reload(window: &Window) {
    if let Err(Away::Busy) = with_adapter(window, |a| a.reload_tree()) {
        reload_later(window);
    }
}

/// What is being sent right now no longer holds: once that is done, all of it goes again.
fn reload_later(window: &Window) {
    let adapter = Rc::downgrade(&WindowInner::from_pub(window).window_adapter());
    i_slint_core::timers::Timer::single_shot(Default::default(), move || {
        if let Some(adapter) = adapter.upgrade() {
            reload(adapter.window());
        }
    });
}
