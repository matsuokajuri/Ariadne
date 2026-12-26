//! Mapped files whose storage goes away: a USB stick pulled out, a network share dropped, a
//! sector that cannot be read.
//!
//! Touching a page of such a file that is not in memory yet raises
//! `EXCEPTION_IN_PAGE_ERROR`, which ends the process: there is no error to return from a
//! plain memory read. A mapping announced with [`guard`] survives it. The first failing read
//! takes the file's view down and puts empty memory at the same addresses, so readers go on
//! and find zeros; [`Guard::lost`] then says that what was read is not the file, and the app
//! tells the user instead of showing it.
//!
//! Windows only; elsewhere [`guard`] does nothing (a lost mapping raises SIGBUS there).

/// Keeps one mapping announced. Drop it before the mapping itself.
#[derive(Debug)]
pub struct Guard {
    #[cfg(windows)]
    slot: usize,
}

/// Announces the mapped `bytes` of a file. `None` when nothing watches them: too many
/// mappings at once, or not on Windows.
///
/// `bytes` must be a whole read-only view as the system mapped it, and stay mapped until the
/// guard is dropped.
pub fn guard(bytes: &[u8]) -> Option<Guard> {
    #[cfg(windows)]
    return windows::guard(bytes);
    #[cfg(not(windows))]
    {
        let _ = bytes;
        None
    }
}

impl Guard {
    /// Reading the file failed at some point: its bytes read as zeros since.
    pub fn lost(&self) -> bool {
        #[cfg(windows)]
        return windows::lost(self.slot);
        #[cfg(not(windows))]
        false
    }
}

#[cfg(windows)]
impl Drop for Guard {
    fn drop(&mut self) {
        windows::release(self.slot);
    }
}

#[cfg(windows)]
mod windows {
    use std::sync::Once;
    use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};

    use ::windows::Win32::Foundation::{EXCEPTION_ACCESS_VIOLATION, EXCEPTION_IN_PAGE_ERROR};
    use ::windows::Win32::System::Diagnostics::Debug::{
        AddVectoredExceptionHandler, EXCEPTION_CONTINUE_EXECUTION, EXCEPTION_CONTINUE_SEARCH,
        EXCEPTION_POINTERS,
    };
    use ::windows::Win32::System::Memory::{
        MEM_COMMIT, MEM_RESERVE, MEMORY_MAPPED_VIEW_ADDRESS, PAGE_READONLY, UnmapViewOfFile,
        VirtualAlloc,
    };

    use super::Guard;

    /// Free: nobody uses the slot.
    const FREE: u8 = 0;
    /// Being filled in, or being emptied.
    const HELD: u8 = 1;
    /// The file is mapped and readable as far as we know.
    const LIVE: u8 = 2;
    /// A thread is replacing the view; others wait.
    const SWAPPING: u8 = 3;
    /// Empty memory stands where the file was.
    const LOST: u8 = 4;
    /// The addresses could not be taken again: the fault goes on as if we were not here.
    const FAILED: u8 = 5;

    struct Slot {
        state: AtomicU8,
        base: AtomicUsize,
        len: AtomicUsize,
    }

    /// The handler may run on any thread at any instruction, so it takes no locks and
    /// allocates nothing from the heap: a fixed table of atomics.
    static SLOTS: [Slot; 512] = [const {
        Slot {
            state: AtomicU8::new(FREE),
            base: AtomicUsize::new(0),
            len: AtomicUsize::new(0),
        }
    }; 512];

    /// Empty memory is handed out this much at a time.
    const PIECE: usize = 64 << 10;

    pub fn guard(bytes: &[u8]) -> Option<Guard> {
        static INSTALLED: Once = Once::new();
        if bytes.is_empty() {
            return None;
        }
        INSTALLED.call_once(install);
        let slot = SLOTS.iter().position(|s| {
            s.state
                .compare_exchange(FREE, HELD, Ordering::Acquire, Ordering::Relaxed)
                .is_ok()
        })?;
        let s = &SLOTS[slot];
        s.base.store(bytes.as_ptr() as usize, Ordering::Relaxed);
        s.len.store(bytes.len(), Ordering::Relaxed);
        s.state.store(LIVE, Ordering::Release);
        Some(Guard { slot })
    }

    pub fn lost(slot: usize) -> bool {
        matches!(
            SLOTS[slot].state.load(Ordering::Acquire),
            SWAPPING | LOST | FAILED
        )
    }

    /// The memory that took a lost file's place stays reserved: the owner of the mapping will
    /// still ask the system to unmap that address, which fails for memory that is no view.
    /// Freed, the address could belong to somebody else's view by then.
    pub fn release(slot: usize) {
        SLOTS[slot].state.store(FREE, Ordering::Release);
    }

    fn install() {
        #[allow(unsafe_code)]
        // SAFETY: `on_fault` has the documented signature and lives as long as the process;
        // it is never removed.
        unsafe {
            AddVectoredExceptionHandler(1, Some(on_fault))
        };
    }

    /// The slot whose view holds the address `at`.
    fn find(at: usize) -> Option<&'static Slot> {
        SLOTS.iter().find(|s| {
            let state = s.state.load(Ordering::Acquire);
            let base = s.base.load(Ordering::Relaxed);
            // The view ends with its last page.
            let len = s.len.load(Ordering::Relaxed).next_multiple_of(4096);
            state >= LIVE && (base..base + len).contains(&at)
        })
    }

    #[allow(unsafe_code)]
    // SAFETY (of being called): only the system calls it, with pointers valid for the call.
    unsafe extern "system" fn on_fault(info: *mut EXCEPTION_POINTERS) -> i32 {
        // SAFETY: the system passes a valid pointer that outlives the handler.
        let info = unsafe { &*info };
        // SAFETY: the same goes for the record it points to.
        let record = unsafe { &*info.ExceptionRecord };
        let code = record.ExceptionCode;
        if code != EXCEPTION_IN_PAGE_ERROR && code != EXCEPTION_ACCESS_VIOLATION {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        // Reads only: 0. Nobody writes to these views or runs them.
        let [0, at, ..] = record.ExceptionInformation else {
            return EXCEPTION_CONTINUE_SEARCH;
        };
        let Some(slot) = find(at) else {
            return EXCEPTION_CONTINUE_SEARCH;
        };
        let state = slot.state.load(Ordering::Acquire);
        // A live view that denies a read is a different fault, not ours.
        if state == LIVE && code != EXCEPTION_IN_PAGE_ERROR {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        if replace(slot) && commit(slot, at) {
            EXCEPTION_CONTINUE_EXECUTION
        } else {
            EXCEPTION_CONTINUE_SEARCH
        }
    }

    /// Puts reserved memory in place of the view, once; other threads wait for it.
    fn replace(slot: &Slot) -> bool {
        let first = slot
            .state
            .compare_exchange(LIVE, SWAPPING, Ordering::AcqRel, Ordering::Acquire)
            .is_ok();
        if !first {
            loop {
                match slot.state.load(Ordering::Acquire) {
                    SWAPPING => std::thread::yield_now(),
                    state => return state == LOST,
                }
            }
        }
        let base = slot.base.load(Ordering::Relaxed);
        let len = slot.len.load(Ordering::Relaxed);
        let view = MEMORY_MAPPED_VIEW_ADDRESS {
            Value: base as *mut _,
        };
        #[allow(unsafe_code)]
        // SAFETY: `base` is the start of a live view (the guard's contract). Its bytes are
        // only ever read, and a read that meets the gap, or what follows, faults and waits
        // above until the same addresses are readable again.
        let gone = unsafe { UnmapViewOfFile(view) }.is_ok();
        #[allow(unsafe_code)]
        // SAFETY: asks for free addresses; when somebody else took them meanwhile it fails.
        let taken = gone
            && !unsafe { VirtualAlloc(Some(base as *const _), len, MEM_RESERVE, PAGE_READONLY) }
                .is_null();
        slot.state
            .store(if taken { LOST } else { FAILED }, Ordering::Release);
        taken
    }

    /// Makes the piece of a lost view around `at` readable: zeros.
    fn commit(slot: &Slot, at: usize) -> bool {
        let base = slot.base.load(Ordering::Relaxed);
        let len = slot.len.load(Ordering::Relaxed);
        let from = (at - base) / PIECE * PIECE;
        let size = PIECE.min(len.next_multiple_of(4096) - from);
        #[allow(unsafe_code)]
        // SAFETY: the piece lies inside the region `replace` reserved at `base`; committing
        // pages that are committed already changes nothing.
        let p = unsafe {
            VirtualAlloc(
                Some((base + from) as *const _),
                size,
                MEM_COMMIT,
                PAGE_READONLY,
            )
        };
        !p.is_null()
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use ::windows::Win32::System::Diagnostics::Debug::RaiseException;

        /// What the system does when a page of `at` cannot be read in.
        #[allow(unsafe_code)]
        fn fail_at(at: usize) {
            let args = [0, at, 0xc000_000e_usize];
            // SAFETY: a continuable exception with the documented three arguments; the
            // handler under test accepts it, and the call returns.
            unsafe { RaiseException(EXCEPTION_IN_PAGE_ERROR.0 as u32, 0, Some(&args)) };
        }

        #[test]
        fn a_file_that_goes_away_reads_as_zeros() {
            let path = std::env::temp_dir().join(format!("lost-pages-{}", std::process::id()));
            let len = 700_001;
            std::fs::write(&path, vec![7u8; len]).unwrap();
            let file = std::fs::File::open(&path).unwrap();
            #[allow(unsafe_code)]
            // SAFETY: read-only, and nobody else writes to the test's own file.
            let map = unsafe { memmap2::Mmap::map(&file) }.unwrap();
            drop(file);
            let g = guard(&map).unwrap();
            assert!(!g.lost());
            assert!(map.iter().all(|b| *b == 7));
            // Several threads read while one of them meets the failure.
            std::thread::scope(|s| {
                for _ in 0..4 {
                    specular_thread::spawn_scoped(s, "reader", || {
                        for _ in 0..200 {
                            assert!(map.iter().step_by(4096).all(|b| *b == 7 || *b == 0));
                        }
                    });
                }
                specular_thread::spawn_scoped(s, "failing", || {
                    fail_at(map.as_ptr() as usize + 300_000)
                });
            });
            assert!(g.lost());
            assert!(map.iter().all(|b| *b == 0));
            // The view is gone, so the file can go too.
            std::fs::remove_file(&path).unwrap();
            drop(g);
            drop(map);
        }

        #[test]
        fn a_slot_is_used_again() {
            let bytes = [0u8; 10];
            for _ in 0..2000 {
                assert!(guard(&bytes).is_some());
            }
            assert!(guard(&[]).is_none());
        }
    }
}
