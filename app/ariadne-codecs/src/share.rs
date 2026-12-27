//! 和解码进程共用的一块内存：压缩的数据写进去，解出来的画面拿出来，都不经过管道。
//!
//! 这边只拷贝，不借出引用：那边随时可能改（它要是被坏文件控制了，更不能信）。

use std::fs::File;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::NonNull;

use windows::Win32::Foundation::{
    DUPLICATE_HANDLE_OPTIONS, DuplicateHandle, HANDLE, INVALID_HANDLE_VALUE,
};
use windows::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_READ, FILE_MAP_WRITE, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
    PAGE_READONLY, PAGE_READWRITE, UnmapViewOfFile,
};
use windows::core::PCWSTR;

/// `GetCurrentProcess()`：代表本进程的常量，不用关。
const THIS: HANDLE = HANDLE(-1isize as *mut _);

/// 还没映射进来的一块：只有句柄。
pub struct Block {
    handle: OwnedHandle,
    pub len: usize,
}

/// 映射进来的一块。
pub struct Shared {
    at: NonNull<u8>,
    len: usize,
    /// 能不能往里写。
    writes: bool,
}

// SAFETY: 映射归这一个 `Shared`，地址到它消失都不变；读写都经过 `&self`、`&mut self`。
#[allow(unsafe_code)]
unsafe impl Send for Shared {}

fn made(
    file: HANDLE,
    how: windows::Win32::System::Memory::PAGE_PROTECTION_FLAGS,
    len: usize,
) -> io::Result<OwnedHandle> {
    let n = len as u64;
    // SAFETY: 句柄在调用期间是活的（或者是“用页面文件”的那个常量），没有名字，也没有别的指针。
    #[allow(unsafe_code)]
    let h =
        unsafe { CreateFileMappingW(file, None, how, (n >> 32) as u32, n as u32, PCWSTR::null()) }?;
    // SAFETY: 刚拿到的句柄，只归这里，用完关一次。
    #[allow(unsafe_code)]
    Ok(unsafe { OwnedHandle::from_raw_handle(h.0) })
}

impl Block {
    /// 一块新的内存，全是零。
    pub fn new(len: usize) -> io::Result<Block> {
        let len = len.max(1);
        let handle = made(INVALID_HANDLE_VALUE, PAGE_READWRITE, len)?;
        Ok(Block { handle, len })
    }

    /// 整个文件，只能读。
    pub fn file(f: &File) -> io::Result<Block> {
        let len = usize::try_from(f.metadata()?.len()).unwrap_or(usize::MAX);
        let handle = made(HANDLE(f.as_raw_handle()), PAGE_READONLY, len)?;
        Ok(Block { handle, len })
    }

    /// 给 `process` 一份句柄，返回它在那边的号码；`write`：那边能不能写。
    pub fn give(&self, process: &impl AsRawHandle, write: bool) -> io::Result<u64> {
        let mut there = HANDLE::default();
        let access = if write {
            FILE_MAP_READ.0 | FILE_MAP_WRITE.0
        } else {
            FILE_MAP_READ.0
        };
        // SAFETY: 两个句柄都借着，调用期间是活的；结果写进这边的变量。
        #[allow(unsafe_code)]
        unsafe {
            DuplicateHandle(
                THIS,
                HANDLE(self.handle.as_raw_handle()),
                HANDLE(process.as_raw_handle()),
                &raw mut there,
                access,
                false,
                DUPLICATE_HANDLE_OPTIONS(0),
            )
        }?;
        Ok(there.0 as usize as u64)
    }

    /// 解码进程那边：主程序给的句柄。
    pub fn given(handle: u64, len: usize) -> Block {
        // SAFETY: 号码是主程序用 `give` 放进本进程的，只归这里；它写错了的话，后面映射会失败。
        #[allow(unsafe_code)]
        let handle = unsafe { OwnedHandle::from_raw_handle(handle as usize as *mut _) };
        Block { handle, len }
    }

    /// 映射进来；映射好了，句柄关不关都行。
    pub fn map(&self, writes: bool) -> io::Result<Shared> {
        let access = if writes {
            FILE_MAP_READ | FILE_MAP_WRITE
        } else {
            FILE_MAP_READ
        };
        // SAFETY: 句柄是活的；给了长度，比实际的长就会失败，不会映射出去。
        #[allow(unsafe_code)]
        let v =
            unsafe { MapViewOfFile(HANDLE(self.handle.as_raw_handle()), access, 0, 0, self.len) };
        let at = NonNull::new(v.Value.cast()).ok_or_else(io::Error::last_os_error)?;
        Ok(Shared {
            at,
            len: self.len,
            writes,
        })
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        // SAFETY: 地址来自 `MapViewOfFile`，只在这里放掉一次。
        #[allow(unsafe_code)]
        let _ = unsafe {
            UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS {
                Value: self.at.as_ptr().cast(),
            })
        };
    }
}

impl Shared {
    pub fn len(&self) -> usize {
        self.len
    }

    /// 从 `at` 起写进去；放不下就什么都不写。
    #[must_use]
    pub fn put(&mut self, at: usize, b: &[u8]) -> bool {
        if !self.writes || at.checked_add(b.len()).is_none_or(|end| end > self.len) {
            return false;
        }
        let to = self.at.as_ptr().wrapping_add(at);
        // SAFETY: 上面核对过整段都在映射里，而且能写；`b` 是这边的内存，两段不会重叠。
        #[allow(unsafe_code)]
        unsafe {
            std::ptr::copy_nonoverlapping(b.as_ptr(), to, b.len());
        }
        true
    }

    /// 从 `at` 起拷 `n` 个字节出来；超出去的是 `None`。
    pub fn get(&self, at: usize, n: usize) -> Option<Vec<u8>> {
        if at.checked_add(n)? > self.len {
            return None;
        }
        let mut v: Vec<u8> = Vec::new();
        v.try_reserve_exact(n).ok()?;
        let from = self.at.as_ptr().wrapping_add(at);
        // SAFETY: 整段都在映射里，`v` 刚留了这么多地方。那边同时在改的话，拿到的只是乱的字节，
        // 任何字节都是合法的 `u8`。
        #[allow(unsafe_code)]
        unsafe {
            std::ptr::copy_nonoverlapping(from, v.as_mut_ptr(), n);
        }
        // SAFETY: 前 `n` 个字节刚刚写好。
        #[allow(unsafe_code)]
        unsafe {
            v.set_len(n);
        }
        Some(v)
    }

    /// 只给解码进程用：主程序在等回话，这时不会改。
    pub fn bytes(&self) -> &[u8] {
        // SAFETY: 整块都映射着，活得和 `self` 一样长；对面守着“说完话之前不写”的规矩。
        #[allow(unsafe_code)]
        unsafe {
            std::slice::from_raw_parts(self.at.as_ptr(), self.len)
        }
    }

    /// 只给解码进程用，同上。
    pub fn bytes_mut(&mut self) -> Option<&mut [u8]> {
        if !self.writes {
            return None;
        }
        // SAFETY: 同 `bytes`；能写，而且 `&mut self` 保证没有别的引用。
        #[allow(unsafe_code)]
        Some(unsafe { std::slice::from_raw_parts_mut(self.at.as_ptr(), self.len) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_ends_see_the_same_bytes() {
        let block = Block::new(100_000).unwrap();
        // 自己给自己一份句柄，和给另一个进程是同一条路。
        let there = block.give(&This, true).unwrap();
        let read = block.give(&This, false).unwrap();
        let mut a = block.map(true).unwrap();
        let mut b = Block::given(there, 100_000).map(true).unwrap();
        let mut c = Block::given(read, 100_000).map(false).unwrap();
        assert!(a.put(99_990, &[7; 10]));
        assert!(!a.put(99_991, &[7; 10]) && !a.put(usize::MAX, &[1]));
        assert_eq!(b.get(99_989, 11).unwrap()[..3], [0, 7, 7]);
        b.bytes_mut().unwrap()[5] = 9;
        assert_eq!((a.bytes()[5], c.bytes()[5]), (9, 9));
        assert!(!c.put(0, &[1]) && c.bytes_mut().is_none());
        assert!(a.get(1, 100_000).is_none() && a.get(usize::MAX, 2).is_none());
    }

    #[test]
    fn a_wrong_length_or_right_is_refused() {
        let block = Block::new(4096).unwrap();
        let there = block.give(&This, false).unwrap();
        assert!(Block::given(there, 1 << 20).map(false).is_err());
        let there = block.give(&This, false).unwrap();
        assert!(Block::given(there, 4096).map(true).is_err());
    }

    struct This;

    impl AsRawHandle for This {
        fn as_raw_handle(&self) -> std::os::windows::io::RawHandle {
            -1isize as *mut _
        }
    }
}
