//! 打开一个文件最多用多少内存。
//!
//! 几百个字节的坏文件就能要几十 GB 的内存：一处数据被反复指着，每指一次就复制一份。分配不到
//! 内存时 Rust 的规矩是整个程序立刻结束，正看着的别的东西也跟着没了。这里改两件事：在后台打开、
//! 画一页的线程各有一个额度，用完就当分配不到；分配不到当成普通的出错，由外面的 `catch_unwind`
//! 接住，只是这个文件打不开。

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};

/// 一件事至少能用这么多，再缺内存也试一试。
const LEAST: u64 = 2 << 30;
/// 用完以后再给这么多：出错、收拾现场也要一点内存。
const EXTRA: isize = 256 << 20;

thread_local! {
    /// 这个线程还能用多少字节；平时不限。
    static LEFT: Cell<isize> = const { Cell::new(isize::MAX) };
    static OVER: Cell<bool> = const { Cell::new(false) };
}

struct Bounded;

/// 记下又用了 `n` 字节；额度不够的返回 `false`。
fn take(n: usize) -> bool {
    let left = LEFT.get().saturating_sub_unsigned(n);
    if left < 0 {
        LEFT.set(EXTRA);
        OVER.set(true);
        return false;
    }
    LEFT.set(left);
    true
}

fn give(n: usize) {
    LEFT.set(LEFT.get().saturating_add_unsigned(n));
}

#[allow(unsafe_code)]
// SAFETY: 四个函数都原样转给系统的分配器，条件由调用的一方保证；额度不够时返回空指针，这是
// `GlobalAlloc` 允许的“分配不到”。计数用的两个 `Cell` 不用初始化、没有析构，不会再来分配内存。
unsafe impl GlobalAlloc for Bounded {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if !take(l.size()) {
            return std::ptr::null_mut();
        }
        // SAFETY: 见上。
        unsafe { System.alloc(l) }
    }

    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        if !take(l.size()) {
            return std::ptr::null_mut();
        }
        // SAFETY: 见上。
        unsafe { System.alloc_zeroed(l) }
    }

    unsafe fn realloc(&self, p: *mut u8, l: Layout, size: usize) -> *mut u8 {
        if size > l.size() && !take(size - l.size()) {
            return std::ptr::null_mut();
        }
        give(l.size().saturating_sub(size));
        // SAFETY: 见上。
        unsafe { System.realloc(p, l, size) }
    }

    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        give(l.size());
        // SAFETY: 见上。
        unsafe { System.dealloc(p, l) }
    }
}

#[global_allocator]
static ALL: Bounded = Bounded;

/// 从现在起，分配不到内存不再结束程序，而是出错。
pub fn watch() {
    std::alloc::set_alloc_error_hook(|l| panic!("memory allocation of {} bytes failed", l.size()));
}

/// 没做成的原因。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Broke {
    /// 用完了内存。
    Room,
    Else,
}

/// 做一件和文件有关的事，最多用掉现在空着的内存的四分之三。
pub fn within<T>(f: impl FnOnce() -> T) -> Result<T, Broke> {
    let free = specular_core::available_memory().unwrap_or(0);
    bounded((free / 4 * 3).max(LEAST), f)
}

fn bounded<T>(most: u64, f: impl FnOnce() -> T) -> Result<T, Broke> {
    // 一件事里又做一件的，外面的额度照旧。
    let before = (LEFT.get(), OVER.get());
    LEFT.set(isize::try_from(most).unwrap_or(isize::MAX).min(before.0));
    OVER.set(false);
    let r = catch_unwind(AssertUnwindSafe(f));
    let over = OVER.get();
    LEFT.set(before.0);
    OVER.set(before.1);
    r.map_err(|_| if over { Broke::Room } else { Broke::Else })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn running_out_of_memory_is_an_error() {
        watch();
        let many = || {
            let mut all = Vec::new();
            for i in 0..1000u32 {
                all.push(vec![i; 1 << 18]);
            }
            all.len()
        };
        assert_eq!(bounded(64 << 20, many), Err(Broke::Room));
        let grow = || {
            let mut s = String::new();
            while s.len() < 1 << 30 {
                s.push_str("Ariadne");
            }
            s.len()
        };
        assert_eq!(bounded(64 << 20, grow), Err(Broke::Room));
        assert_eq!(
            bounded(64 << 20, || panic!("别的错")),
            Err::<(), _>(Broke::Else)
        );
        // 用过就还的不算；做完以后不再限制。
        let again = || (0..1000).map(|_| vec![0u8; 1 << 20].len()).sum::<usize>();
        assert_eq!(bounded(64 << 20, again), Ok(1000 << 20));
        assert_eq!(LEFT.get(), isize::MAX);
        assert_eq!(vec![1u8; 80 << 20].len(), 80 << 20);
    }
}
