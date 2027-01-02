//! 接住拖到窗口上的文件。
//!
//! winit 自己也会接，但收下以后不说是怎么收的，留着对方给的“复制、移动都行”。有的程序据此以为
//! 文件已经被移走，就把原件删了。这里只说“复制”：这个程序只读，别人的文件不能因为给它看了一眼就没了。

use std::path::PathBuf;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Ole::{IDropTarget, RegisterDragDrop, RevokeDragDrop};

/// 拖着东西到了窗口上。
pub enum Drag {
    /// 是文件，松手就能打开。
    Over,
    /// 又拖走了。
    Gone,
    Dropped(Vec<PathBuf>),
}

/// 换掉 winit 接文件的。`tell` 里不要直接动界面：说的时候，界面可能正忙着别的。
#[allow(unsafe_code)]
pub fn listen(h: isize, tell: impl Fn(Drag) + 'static) {
    let w = HWND(h as *mut _);
    let target: IDropTarget = target::new(tell).into();
    // SAFETY: 在创建窗口的线程上，窗口此刻还在；winit 创建窗口时已经在这个线程上准备好了 OLE。
    // 系统自己留着 `target`，窗口没了的时候 winit 照样会注销。
    let _ = unsafe { RevokeDragDrop(w) };
    // SAFETY: 同上。
    let _ = unsafe { RegisterDragDrop(w, &target) };
}

/// 收文件的 COM 对象。`implement` 展开出来的不安全代码，替它写引用计数和接口表。
#[allow(unsafe_code)]
mod target {
    use super::Drag;
    use std::cell::Cell;
    use std::os::windows::ffi::OsStringExt;
    use std::path::PathBuf;
    use windows::Win32::Foundation::POINTL;
    use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL};
    use windows::Win32::System::Ole::{
        CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_NONE, IDropTarget,
        IDropTarget_Impl, ReleaseStgMedium,
    };
    use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
    use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
    use windows::core::{Ref, Result, implement};

    #[implement(IDropTarget)]
    pub struct Target {
        /// 拖着的是文件。
        files: Cell<bool>,
        tell: Box<dyn Fn(Drag)>,
    }

    pub fn new(tell: impl Fn(Drag) + 'static) -> Target {
        Target {
            files: Cell::new(false),
            tell: Box::new(tell),
        }
    }

    /// 对方肯给的办法里挑一种：复制，不行就链接；只肯移动的不要。
    pub fn pick(files: bool, offered: DROPEFFECT) -> DROPEFFECT {
        [DROPEFFECT_COPY, DROPEFFECT_LINK]
            .into_iter()
            .find(|e| files && offered.contains(*e))
            .unwrap_or(DROPEFFECT_NONE)
    }

    /// 对方肯给的写在 `effect` 里，挑好了也写回那里。
    fn answer(files: bool, effect: *mut DROPEFFECT) -> DROPEFFECT {
        // SAFETY: 系统调用时给的指针，空的就跳过；调用期间别处不碰它。
        let Some(effect) = (unsafe { effect.as_mut() }) else {
            return DROPEFFECT_NONE;
        };
        *effect = pick(files, *effect);
        *effect
    }

    /// 看一看里面的文件；不是文件就没有。
    fn read<T>(data: Ref<IDataObject>, see: impl Fn(HDROP) -> T) -> Option<T> {
        let data = data.as_ref()?;
        let want = FORMATETC {
            cfFormat: CF_HDROP.0,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        // SAFETY: `want` 填好了，调用期间一直在；给的是哪一种存法，下面看过才用。
        let mut medium = unsafe { data.GetData(&want) }.ok()?;
        let seen = if medium.tymed == want.tymed {
            // SAFETY: 看过了，给的就是 `TYMED_HGLOBAL`，存的是这一项。
            let block = unsafe { medium.u.hGlobal };
            Some(see(HDROP(block.0)))
        } else {
            None
        };
        // SAFETY: 从 `GetData` 得来的，只放这一次，之后不再用。
        unsafe { ReleaseStgMedium(&mut medium) };
        seen
    }

    fn count(h: HDROP) -> u32 {
        // SAFETY: `h` 是刚从对方拿到、还没有放掉的文件单子；这个和下面两个都只读它。
        unsafe { DragQueryFileW(h, u32::MAX, None) }
    }

    fn paths(h: HDROP) -> Vec<PathBuf> {
        let path = |i| {
            // SAFETY: 同上；不给地方写的时候只回答有多长。
            let long = unsafe { DragQueryFileW(h, i, None) } as usize;
            let mut text = vec![0; long + 1];
            // SAFETY: 同上；最多写满 `text`。
            let long = unsafe { DragQueryFileW(h, i, Some(&mut text)) } as usize;
            PathBuf::from(std::ffi::OsString::from_wide(&text[..long]))
        };
        (0..count(h)).map(path).collect()
    }

    impl IDropTarget_Impl for Target_Impl {
        fn DragEnter(
            &self,
            data: Ref<IDataObject>,
            _keys: MODIFIERKEYS_FLAGS,
            _at: &POINTL,
            effect: *mut DROPEFFECT,
        ) -> Result<()> {
            self.files.set(read(data, count).is_some_and(|n| n > 0));
            if answer(self.files.get(), effect) != DROPEFFECT_NONE {
                (self.tell)(Drag::Over);
            }
            Ok(())
        }

        fn DragOver(
            &self,
            _keys: MODIFIERKEYS_FLAGS,
            _at: &POINTL,
            effect: *mut DROPEFFECT,
        ) -> Result<()> {
            answer(self.files.get(), effect);
            Ok(())
        }

        fn DragLeave(&self) -> Result<()> {
            (self.tell)(Drag::Gone);
            Ok(())
        }

        fn Drop(
            &self,
            data: Ref<IDataObject>,
            _keys: MODIFIERKEYS_FLAGS,
            _at: &POINTL,
            effect: *mut DROPEFFECT,
        ) -> Result<()> {
            let files = read(data, paths).unwrap_or_default();
            if answer(!files.is_empty(), effect) == DROPEFFECT_NONE {
                (self.tell)(Drag::Gone);
            } else {
                (self.tell)(Drag::Dropped(files));
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;
    use windows::Win32::Foundation::POINTL;
    use windows::Win32::System::Com::IDataObject;
    use windows::Win32::System::Ole::{
        DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, DROPEFFECT_NONE,
        OleInitialize, OleUninitialize,
    };
    use windows::Win32::System::SystemServices::MK_LBUTTON;
    use windows::Win32::UI::Shell::{BHID_DataObject, IShellItem, SHCreateItemFromParsingName};
    use windows::core::HSTRING;

    #[test]
    fn a_file_is_never_taken_away() {
        let all = DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK;
        assert_eq!(target::pick(true, all), DROPEFFECT_COPY);
        let both = DROPEFFECT_MOVE | DROPEFFECT_LINK;
        assert_eq!(target::pick(true, both), DROPEFFECT_LINK);
        assert_eq!(target::pick(true, DROPEFFECT_MOVE), DROPEFFECT_NONE);
        assert_eq!(target::pick(false, all), DROPEFFECT_NONE);
    }

    fn long(p: &PathBuf) -> PathBuf {
        std::fs::canonicalize(p).unwrap()
    }

    /// 用资源管理器给的那种数据，从头到尾拖一次。
    #[allow(unsafe_code)]
    #[test]
    fn files_from_explorer_arrive() {
        let file = std::env::temp_dir().join(format!("拖 {}.txt", std::process::id()));
        std::fs::write(&file, "x").unwrap();
        // SAFETY: 在测试自己的线程上，最后成对收掉。
        unsafe { OleInitialize(None) }.unwrap();
        {
            let name = HSTRING::from(file.as_path());
            // SAFETY: 名字以零结尾，调用期间一直在。
            let item: IShellItem = unsafe { SHCreateItemFromParsingName(&name, None) }.unwrap();
            // SAFETY: 只读这一项。
            let data: IDataObject = unsafe { item.BindToHandler(None, &BHID_DataObject) }.unwrap();
            let heard = Rc::new(RefCell::new(Vec::new()));
            let h = Rc::clone(&heard);
            let t: IDropTarget = target::new(move |d| {
                h.borrow_mut().push(match d {
                    Drag::Over => "over".to_owned(),
                    Drag::Gone => "gone".to_owned(),
                    // 临时文件夹可能是 8.3 短名字，系统给回来的是长的，先化成一样的写法。
                    Drag::Dropped(f) => format!("{:?}", f.iter().map(long).collect::<Vec<_>>()),
                });
            })
            .into();
            let all = DROPEFFECT_COPY | DROPEFFECT_MOVE;
            let at = POINTL::default();
            let mut e: DROPEFFECT = all;
            // SAFETY: `e` 调用期间一直在，下面几个一样。
            unsafe { t.DragEnter(&data, MK_LBUTTON, at, &mut e) }.unwrap();
            assert_eq!(e, DROPEFFECT_COPY);
            e = all;
            // SAFETY: 同上。
            unsafe { t.DragOver(MK_LBUTTON, at, &mut e) }.unwrap();
            assert_eq!(e, DROPEFFECT_COPY);
            e = all;
            // SAFETY: 同上。
            unsafe { t.Drop(&data, MK_LBUTTON, at, &mut e) }.unwrap();
            assert_eq!(e, DROPEFFECT_COPY);
            let want = ["over".to_owned(), format!("{:?}", [long(&file)])];
            assert_eq!(*heard.borrow(), want);
            e = DROPEFFECT_MOVE;
            // SAFETY: 同上。
            unsafe { t.DragEnter(&data, MK_LBUTTON, at, &mut e) }.unwrap();
            assert_eq!((e, heard.borrow().len()), (DROPEFFECT_NONE, 2));
        }
        // SAFETY: 和上面的成对，用过的都放掉了。
        unsafe { OleUninitialize() };
        assert!(file.exists());
        std::fs::remove_file(&file).unwrap();
    }
}
