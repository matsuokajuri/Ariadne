//! Several files seen as one: a film on a disc lies in files of a gigabyte each, and a reader
//! that takes one slice should not have to know.
//!
//! Every file is mapped read-only at its place in one stretch of addresses, after some bytes
//! of the caller's own. Each starts at a multiple of [`STEP`]; what a file leaves of its last
//! step reads as zeros. Nothing is read until it is looked at, but for the end of a file that
//! only half fills its last page (the system maps whole pages here).
//!
//! Windows only; elsewhere [`Joined::new`] says it is unsupported.

use std::fs::File;
use std::io;

/// Files start at multiples of this (the system maps nothing in between).
pub const STEP: usize = 64 << 10;

/// Where parts of these lengths start, the first at 0, and where the last one's step ends.
/// `None` when that is more than there are addresses.
pub fn places(lens: impl IntoIterator<Item = u64>) -> Option<(Vec<usize>, usize)> {
    let mut at = 0usize;
    let mut out = Vec::new();
    for len in lens {
        out.push(at);
        let len = usize::try_from(len).ok()?;
        at = at.checked_add(len.checked_next_multiple_of(STEP)?)?;
    }
    (at <= isize::MAX as usize).then_some((out, at))
}

/// The files, one after another.
#[derive(Debug)]
pub struct Joined {
    #[cfg(windows)]
    view: windows::View,
}

impl Joined {
    /// `head`, then `files` with the bytes to take of each (all it has).
    pub fn new(head: &[u8], files: &[(File, u64)]) -> io::Result<Joined> {
        #[cfg(windows)]
        return windows::View::new(head, files).map(|view| Joined { view });
        #[cfg(not(windows))]
        {
            let _ = (head, files);
            Err(io::ErrorKind::Unsupported.into())
        }
    }

    pub fn bytes(&self) -> &[u8] {
        #[cfg(windows)]
        return self.view.bytes();
        #[cfg(not(windows))]
        &[]
    }

    /// The part of [`Joined::bytes`] each file takes.
    pub fn files(&self) -> Vec<std::ops::Range<usize>> {
        #[cfg(windows)]
        return self.view.files();
        #[cfg(not(windows))]
        Vec::new()
    }
}

#[cfg(windows)]
mod windows {
    use std::ffi::c_void;
    use std::fs::File;
    use std::io;
    use std::os::windows::fs::FileExt;
    use std::os::windows::io::AsRawHandle;

    use ::windows::Win32::Foundation::{CloseHandle, HANDLE};
    use ::windows::Win32::System::Memory::{
        CreateFileMappingW, MEM_COMMIT, MEM_PRESERVE_PLACEHOLDER, MEM_RELEASE,
        MEM_REPLACE_PLACEHOLDER, MEM_RESERVE, MEM_RESERVE_PLACEHOLDER, MEMORY_MAPPED_VIEW_ADDRESS,
        MapViewOfFile3, PAGE_NOACCESS, PAGE_PROTECTION_FLAGS, PAGE_READONLY, PAGE_READWRITE,
        UnmapViewOfFile, VIRTUAL_FREE_TYPE, VirtualAlloc2, VirtualFree, VirtualProtect,
    };

    use super::{STEP, places};

    const PAGE: usize = 4096;

    /// What stands at a stretch of the addresses.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Kind {
        /// Reserved, nothing there yet.
        Held,
        /// Memory of our own: the head, and the zeros after a file.
        Memory,
        /// A file.
        File,
    }

    #[derive(Debug)]
    struct Piece {
        at: usize,
        kind: Kind,
    }

    #[derive(Debug)]
    pub struct View {
        base: usize,
        size: usize,
        pieces: Vec<Piece>,
        /// Where each file's bytes are.
        files: Vec<std::ops::Range<usize>>,
        /// What is still reserved in one piece.
        rest: Option<usize>,
    }

    impl View {
        pub fn new(head: &[u8], files: &[(File, u64)]) -> io::Result<View> {
            let lens = std::iter::once(head.len() as u64).chain(files.iter().map(|f| f.1));
            let (_, size) = places(lens).ok_or(io::ErrorKind::FileTooLarge)?;
            if size == 0 {
                return Err(io::ErrorKind::InvalidInput.into());
            }
            #[allow(unsafe_code)]
            // SAFETY: reserves addresses the system picks; nothing else is touched.
            let base = unsafe {
                VirtualAlloc2(
                    None,
                    None,
                    size,
                    MEM_RESERVE | MEM_RESERVE_PLACEHOLDER,
                    PAGE_NOACCESS.0,
                    None,
                )
            };
            if base.is_null() {
                return Err(io::Error::last_os_error());
            }
            let base = base as usize;
            // Dropped on the way out, it gives back whatever is there by then.
            let mut view = View {
                base,
                size,
                pieces: Vec::with_capacity(2 * files.len() + 2),
                files: Vec::with_capacity(files.len()),
                rest: Some(base),
            };
            if !head.is_empty() {
                view.memory(head.len().next_multiple_of(STEP), head)?;
            }
            for (file, len) in files {
                let len = usize::try_from(*len).map_err(|_| io::ErrorKind::FileTooLarge)?;
                let start = view.rest.map_or(size, |at| at - base);
                view.files.push(start..start + len);
                // Asked for more than the file has, the system would map none of it.
                let whole = len / PAGE * PAGE;
                if whole > 0 {
                    view.file(file, whole)?;
                }
                let gap = len.next_multiple_of(STEP) - whole;
                if gap > 0 {
                    let mut end = vec![0; len - whole];
                    read_at(file, &mut end, whole as u64)?;
                    view.memory(gap, &end)?;
                }
            }
            Ok(view)
        }

        /// The next `pages` bytes of the reserved addresses, as a piece of their own.
        fn cut(&mut self, pages: usize) -> io::Result<usize> {
            let at = self.rest.ok_or(io::ErrorKind::InvalidInput)?;
            let left = self.base + self.size - at;
            if pages < left {
                #[allow(unsafe_code)]
                // SAFETY: `at` starts the reserved piece of `left` bytes this view owns;
                // splitting it changes no memory anybody can see.
                unsafe {
                    VirtualFree(
                        at as *mut c_void,
                        pages,
                        VIRTUAL_FREE_TYPE(MEM_RELEASE.0 | MEM_PRESERVE_PLACEHOLDER.0),
                    )?;
                }
            }
            self.rest = (pages < left).then_some(at + pages);
            self.pieces.push(Piece {
                at,
                kind: Kind::Held,
            });
            Ok(at)
        }

        fn memory(&mut self, pages: usize, holds: &[u8]) -> io::Result<()> {
            let at = self.cut(pages)?;
            let kinds = MEM_RESERVE | MEM_COMMIT | MEM_REPLACE_PLACEHOLDER;
            #[allow(unsafe_code)]
            // SAFETY: takes the place of the piece `cut` just made, of the same size.
            let p = unsafe {
                VirtualAlloc2(
                    None,
                    Some(at as *const c_void),
                    pages,
                    kinds,
                    PAGE_READWRITE.0,
                    None,
                )
            };
            if p.is_null() {
                return Err(io::Error::last_os_error());
            }
            if let Some(last) = self.pieces.last_mut() {
                last.kind = Kind::Memory;
            }
            let n = holds.len().min(pages);
            let mut old = PAGE_PROTECTION_FLAGS(0);
            #[allow(unsafe_code)]
            // SAFETY: `n` fits the memory just made at `at`, which nobody else has yet.
            unsafe {
                std::ptr::copy_nonoverlapping(holds.as_ptr(), at as *mut u8, n);
            }
            #[allow(unsafe_code)]
            // SAFETY: the same memory; from here on it is only read.
            unsafe { VirtualProtect(at as *const c_void, pages, PAGE_READONLY, &mut old) }?;
            Ok(())
        }

        /// The first `pages` bytes of `file`, whole pages.
        fn file(&mut self, file: &File, pages: usize) -> io::Result<()> {
            let at = self.cut(pages)?;
            let len = pages as u64;
            let handle = HANDLE(file.as_raw_handle());
            #[allow(unsafe_code)]
            // SAFETY: a live file handle; the section is closed below, the view keeps it.
            let section = unsafe {
                CreateFileMappingW(
                    handle,
                    None,
                    PAGE_READONLY,
                    (len >> 32) as u32,
                    len as u32,
                    None,
                )
            }?;
            #[allow(unsafe_code)]
            // SAFETY: takes the place of the piece `cut` just made, of the same size, and is
            // read-only. (What another program does to the file meanwhile is every mapped
            // file's risk, recorded in UNSAFE.md.)
            let view = unsafe {
                MapViewOfFile3(
                    section,
                    None,
                    Some(at as *const c_void),
                    0,
                    pages,
                    MEM_REPLACE_PLACEHOLDER,
                    PAGE_READONLY.0,
                    None,
                )
            };
            let failed = view.Value.is_null().then(io::Error::last_os_error);
            #[allow(unsafe_code)]
            // SAFETY: made above, closed once.
            unsafe {
                let _ = CloseHandle(section);
            }
            if let Some(e) = failed {
                return Err(e);
            }
            if let Some(last) = self.pieces.last_mut() {
                last.kind = Kind::File;
            }
            Ok(())
        }

        pub fn bytes(&self) -> &[u8] {
            #[allow(unsafe_code)]
            // SAFETY: `new` filled every page from `base` on with files or memory, all
            // readable, and they stay until `self` is dropped.
            unsafe {
                std::slice::from_raw_parts(self.base as *const u8, self.size)
            }
        }

        pub fn files(&self) -> Vec<std::ops::Range<usize>> {
            self.files.clone()
        }
    }

    /// All of `to` from `at` on, or an error.
    fn read_at(file: &File, to: &mut [u8], at: u64) -> io::Result<()> {
        let mut done = 0;
        while done < to.len() {
            match file.seek_read(&mut to[done..], at + done as u64)? {
                0 => return Err(io::ErrorKind::UnexpectedEof.into()),
                n => done += n,
            }
        }
        Ok(())
    }

    impl Drop for View {
        fn drop(&mut self) {
            let held = self.rest.map(|at| (at, Kind::Held));
            for (at, kind) in self.pieces.iter().map(|p| (p.at, p.kind)).chain(held) {
                // SAFETY (both): each piece is this view's own and given back once, the way it
                // was made; the slice of `bytes` cannot outlive `self`. (A file whose drive
                // went away is no view any more: the call fails and changes nothing.)
                let at = at as *mut c_void;
                #[allow(unsafe_code)]
                let _ = match kind {
                    // SAFETY: see above.
                    Kind::File => unsafe {
                        UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: at })
                    },
                    // SAFETY: see above.
                    _ => unsafe { VirtualFree(at, 0, MEM_RELEASE) },
                };
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn files_follow_each_other() {
            let dir = std::env::temp_dir().join(format!("joined-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            // A length off every grid, one on it, one of a sector short of a page, a tiny one.
            let lens = [200_001usize, 2 * STEP, 300 * PAGE - 2048, 3];
            let files: Vec<(File, u64)> = lens
                .iter()
                .enumerate()
                .map(|(i, &n)| {
                    let p = dir.join(format!("{i}.bin"));
                    std::fs::write(&p, vec![i as u8 + 1; n]).unwrap();
                    (File::open(&p).unwrap(), n as u64)
                })
                .collect();
            let before = places(lens.iter().map(|&n| n as u64)).unwrap();
            for round in 0..50 {
                let head = vec![9u8; 70_000];
                let v = View::new(&head, &files).unwrap();
                let base = head.len().next_multiple_of(STEP);
                assert_eq!(v.bytes().len(), base + before.1);
                assert_eq!(v.bytes()[..head.len()], head);
                assert!(v.bytes()[head.len()..base].iter().all(|&b| b == 0));
                for (i, r) in v.files().into_iter().enumerate() {
                    assert_eq!(r.start, base + before.0[i]);
                    assert_eq!(r.len(), lens[i]);
                    assert!(v.bytes()[r.clone()].iter().all(|&b| b == i as u8 + 1));
                    let after = r.end..r.end.next_multiple_of(STEP);
                    assert!(v.bytes()[after].iter().all(|&b| b == 0));
                }
                if round == 0 {
                    // A file that is shorter than said is refused, and leaves nothing behind.
                    assert!(View::new(&head, &[(files[3].0.try_clone().unwrap(), 5000)]).is_err());
                }
            }
            drop(files);
            // Nothing holds them any more.
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }
}
