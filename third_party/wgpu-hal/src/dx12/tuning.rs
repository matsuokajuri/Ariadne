//! Ariadne's additions, for a window that comes up sooner: see [`Tuning`].

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{mpsc, OnceLock},
    time::Duration,
    vec::Vec,
};

/// Set before the first instance is created; without it nothing changes.
pub static TUNING: OnceLock<Tuning> = OnceLock::new();

#[derive(Debug, Default)]
pub struct Tuning {
    /// Open only the adapter Windows ranks first for performance (the user's choice for the
    /// application in the system's graphics settings included). Finding out what an adapter can
    /// do means loading its driver, a tenth of a second or more each. All of them are tried
    /// if that one doesn't work.
    pub one_adapter: bool,
    /// A directory of the application's own, where the output of FXC is kept between runs:
    /// compiling takes most of the time to the first frame.
    pub shader_cache: Option<PathBuf>,
    /// With `Dx12SwapchainKind::DxgiFromVisual`, show the content in the topmost of the two
    /// composition targets a window can have: the application keeps the other, for a background
    /// of its own.
    pub above: bool,
}

const MAGIC: &[u8; 8] = b"ARSHADR1";
/// More files than an application has shaders: those of older versions are among them.
const MOST: usize = 200;

/// The compiled shader kept under `key` (everything that goes into the compiler).
pub(super) fn cached(key: &[u8]) -> Option<Vec<u8>> {
    load(TUNING.get()?.shader_cache.as_deref()?, key)
}

/// Keeps a compiled shader. Failing is fine: it will be compiled again.
///
/// The files are written on a thread of their own. Shaders are compiled on the thread that draws
/// the window, and a new file can take long: a virus scanner looks at it first, and on a busy disk
/// the window would stand still for seconds.
pub(super) fn keep(key: &[u8], code: &[u8]) {
    static WRITER: OnceLock<Option<mpsc::Sender<(Vec<u8>, Vec<u8>)>>> = OnceLock::new();
    let Some(dir) = TUNING.get().and_then(|t| t.shader_cache.as_deref()) else {
        return;
    };
    let writer = WRITER.get_or_init(|| {
        let (sender, shaders) = mpsc::channel::<(Vec<u8>, Vec<u8>)>();
        let write = move || {
            let _ = sweep(dir);
            for (key, code) in shaders {
                let _ = store(dir, &key, &code);
            }
        };
        let name = "shader cache".into();
        let thread = std::thread::Builder::new().name(name).spawn(write);
        thread.ok().map(|_| sender)
    });
    if let Some(writer) = writer {
        let _ = writer.send((key.to_vec(), code.to_vec()));
    }
}

/// Removes what processes that ended while writing left behind.
fn sweep(dir: &Path) -> std::io::Result<()> {
    for e in fs::read_dir(dir)?.flatten() {
        let old = || e.metadata().ok()?.modified().ok()?.elapsed().ok();
        if e.path().extension().is_some_and(|x| x == "part")
            && old().is_some_and(|age| age > Duration::from_secs(60 * 60))
        {
            let _ = fs::remove_file(e.path());
        }
    }
    Ok(())
}

/// FNV-1a.
fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3)
    })
}

fn path(dir: &Path, key: &[u8]) -> PathBuf {
    dir.join(std::format!("{:016x}.shader", hash(key)))
}

fn load(dir: &Path, key: &[u8]) -> Option<Vec<u8>> {
    let file = fs::read(path(dir, key)).ok()?;
    let rest = file.strip_prefix(MAGIC)?;
    let (sum, rest) = rest.split_first_chunk::<8>()?;
    let (len, rest) = rest.split_first_chunk::<4>()?;
    let (kept, code) = rest.split_at_checked(u32::from_le_bytes(*len) as usize)?;
    // The whole key, not just its hash; and a file cut short or damaged is no shader.
    (kept == key && !code.is_empty() && hash(rest) == u64::from_le_bytes(*sum))
        .then(|| code.to_vec())
}

fn store(dir: &Path, key: &[u8], code: &[u8]) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    let ours = |e: &fs::DirEntry| e.path().extension().is_some_and(|x| x == "shader");
    let old: Vec<_> = fs::read_dir(dir)?.flatten().filter(ours).collect();
    if old.len() >= MOST {
        for e in old {
            let _ = fs::remove_file(e.path());
        }
    }
    let mut rest = key.to_vec();
    rest.extend_from_slice(code);
    let mut file = MAGIC.to_vec();
    file.extend_from_slice(&hash(&rest).to_le_bytes());
    file.extend_from_slice(&(key.len() as u32).to_le_bytes());
    file.extend_from_slice(&rest);
    // Under its name only when complete: another process may be reading.
    let to = path(dir, key);
    let part = to.with_extension(std::format!("{}.part", std::process::id()));
    fs::write(&part, file)?;
    fs::rename(&part, &to).inspect_err(|_| {
        let _ = fs::remove_file(&part);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_whole_files_of_the_same_source_count() {
        let dir = std::env::temp_dir().join(std::format!("ariadne-shaders-{}", std::process::id()));
        assert_eq!(load(&dir, b"key"), None);
        store(&dir, b"key", b"code").unwrap();
        assert_eq!(load(&dir, b"key").as_deref(), Some(&b"code"[..]));
        assert_eq!(load(&dir, b"yek"), None);
        let file = path(&dir, b"key");
        let whole = fs::read(&file).unwrap();
        for cut in 0..whole.len() {
            fs::write(&file, &whole[..cut]).unwrap();
            assert_eq!(load(&dir, b"key"), None, "cut to {cut}");
        }
        for at in 0..whole.len() {
            let mut bad = whole.clone();
            bad[at] ^= 0x40;
            fs::write(&file, bad).unwrap();
            assert_eq!(load(&dir, b"key"), None, "byte {at}");
        }
        // Another source under the same name.
        fs::write(&file, &whole).unwrap();
        fs::copy(&file, path(&dir, b"other")).unwrap();
        assert_eq!(load(&dir, b"other"), None);
        fs::remove_dir_all(&dir).unwrap();
    }
}
