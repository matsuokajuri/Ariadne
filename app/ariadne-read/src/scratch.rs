//! 借别的程序帮忙时用的临时资料夹：在系统的临时目录里，用完就删。

use std::fs::File;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOB_OBJECT_LIMIT_PROCESS_MEMORY, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows::core::PCWSTR;

pub use crate::aside::Guest;

/// 启动进程时用：不要黑色的命令行窗口。
pub const NO_WINDOW: u32 = 0x0800_0000;
/// 临时资料夹的名字都这样开头，后面是进程号和序号。
const NAME: &str = "ariadne-tmp-";
/// 正用着的资料夹里有这个文件，被它的主人独占着。
const HELD: &str = "ariadne-in-use";

/// 还有几个资料夹没删完。
static LEFT: (Mutex<usize>, Condvar) = (Mutex::new(0), Condvar::new());
/// 程序要退出了：排到一半的也别等了。
static CLOSING: AtomicBool = AtomicBool::new(false);

/// 用完就删的资料夹。
pub struct Scratch {
    pub dir: PathBuf,
    held: Option<File>,
    /// 在里面干活的进程。
    guest: Option<(Guest, Option<OwnedHandle>)>,
}

impl Scratch {
    pub fn new() -> std::io::Result<Scratch> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("{NAME}{}-{n}", std::process::id()));
        std::fs::create_dir_all(dir.join("temp"))?;
        *count() += 1;
        let mut new = Scratch {
            dir,
            held: None,
            guest: None,
        };
        let mut held = File::options();
        held.create(true).write(true).share_mode(0);
        new.held = Some(held.open(new.dir.join(HELD))?);
        Ok(new)
    }

    /// 让一个进程（和它的帮手们）在这里干活：资料夹没了，它们也得走。
    pub fn lodge(&mut self, guest: Guest, memory: Option<usize>) {
        let job = tie(&guest, memory).ok();
        self.guest = Some((guest, job));
    }

    pub fn guest(&mut self) -> Option<&mut Guest> {
        self.guest.as_mut().map(|g| &mut g.0)
    }

    /// 不等它自己收尾，这就结束。
    pub fn evict(&mut self) {
        if let Some((child, _)) = &mut self.guest {
            let _ = child.kill();
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let (dir, held, guest) = (
            std::mem::take(&mut self.dir),
            self.held.take(),
            self.guest.take(),
        );
        // 进程收尾、放开文件都要一会儿，不让看文件的人等。
        specular_thread::spawn("ariadne-clean", move || {
            if let Some((mut child, job)) = guest {
                for _ in 0..40 {
                    if matches!(child.try_wait(), Ok(Some(_))) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                if job.is_none() {
                    let _ = child.kill();
                }
                // 它的帮手有时比它走得晚；放开这个，剩下的都会被系统结束。
                drop(job);
            }
            drop(held);
            for _ in 0..40 {
                if std::fs::remove_dir_all(&dir).is_ok() || !dir.exists() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            *count() -= 1;
            LEFT.1.notify_all();
        });
    }
}

fn count() -> MutexGuard<'static, usize> {
    LEFT.0.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 程序是不是要退出了。
pub fn closing() -> bool {
    CLOSING.load(Ordering::Relaxed)
}

/// 退出前调用：停下排到一半的，等临时资料夹删干净。
pub fn tidy() {
    CLOSING.store(true, Ordering::Relaxed);
    let _ = LEFT
        .1
        .wait_timeout_while(count(), Duration::from_secs(5), |n| *n > 0);
}

/// 上次没来得及删的资料夹（断电、程序被强行结束），这次删掉。
pub fn sweep() {
    let Ok(list) = std::fs::read_dir(std::env::temp_dir()) else {
        return;
    };
    for e in list.flatten() {
        let ours = e
            .file_name()
            .to_str()
            .and_then(|n| n.strip_prefix(NAME))
            .is_some_and(|n| {
                n.split_once('-')
                    .is_some_and(|(a, b)| [a, b].iter().all(|s| s.parse::<u32>().is_ok()))
            });
        let dir = e.path();
        if !ours || !e.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let free = match std::fs::remove_file(dir.join(HELD)) {
            Ok(()) => true,
            // 没有这个文件：主人正要写，或者写了又删了一半。放一阵子的才动。
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let age = std::fs::metadata(&dir)
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.elapsed().ok());
                age.is_some_and(|a| a > Duration::from_secs(60))
            }
            Err(_) => false,
        };
        if free {
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

/// 把进程和它的帮手们拴在一起：句柄一关（包括 Ariadne 意外退出），它们都结束。
/// `memory`：每个进程最多用多少字节内存。
#[allow(unsafe_code)]
fn tie(child: &Guest, memory: Option<usize>) -> std::io::Result<OwnedHandle> {
    // SAFETY: 不带参数地新建一个作业对象。
    let job = unsafe { CreateJobObjectW(None, PCWSTR::null()) }?;
    // SAFETY: 刚建好的句柄，只归这里所有。
    let job = unsafe { OwnedHandle::from_raw_handle(job.0) };
    let mut limit = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limit.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    if let Some(n) = memory {
        limit.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_PROCESS_MEMORY;
        limit.ProcessMemoryLimit = n;
    }
    // SAFETY: 结构和大小与所说的种类一致，调用期间都活着。
    unsafe {
        SetInformationJobObject(
            HANDLE(job.as_raw_handle()),
            JobObjectExtendedLimitInformation,
            std::ptr::from_ref(&limit).cast(),
            size_of_val(&limit) as u32,
        )
    }?;
    // SAFETY: 两个句柄都活着。
    unsafe {
        AssignProcessToJobObject(HANDLE(job.as_raw_handle()), HANDLE(child.as_raw_handle()))
    }?;
    Ok(job)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leftovers_go_but_not_what_is_in_use() {
        let mine = Scratch::new().unwrap();
        let old = std::env::temp_dir().join(format!("{NAME}{}-4000000000", std::process::id()));
        std::fs::create_dir_all(old.join("temp")).unwrap();
        std::fs::write(old.join(HELD), "").unwrap();
        let other = std::env::temp_dir().join(format!("{NAME}not-ours-{}", std::process::id()));
        std::fs::create_dir_all(&other).unwrap();
        sweep();
        assert!(!old.exists());
        assert!(mine.dir.exists() && other.exists());
        std::fs::remove_dir(&other).unwrap();
        let dir = mine.dir.clone();
        drop(mine);
        let _ = LEFT
            .1
            .wait_timeout_while(count(), Duration::from_secs(5), |n| *n > 0);
        assert!(!dir.exists());
    }
}
