//! 整份文档转个直角看（扫描时放横了的 PDF），只是显示，文件不动。

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use specular_decode::{Format, Result, Session};

/// 转过的是哪个文件、转了几个直角：只记正看着的这一个。
static TURNED: Mutex<Option<(PathBuf, u8)>> = Mutex::new(None);

/// 以后打开 `path`，每页都顺时针转 `quarters` 个直角。
pub fn turn(path: &Path, quarters: u8) {
    let quarters = quarters % 4;
    let mut t = TURNED.lock().unwrap_or_else(PoisonError::into_inner);
    *t = (quarters > 0).then(|| (path.to_owned(), quarters));
}

/// 现在转了几个直角。
pub fn turns(path: &Path) -> u8 {
    let t = TURNED.lock().unwrap_or_else(PoisonError::into_inner);
    t.as_ref().filter(|(p, _)| p == path).map_or(0, |(_, n)| *n)
}

/// 能不能转。
pub fn can_turn(s: &dyn Session) -> bool {
    s.info().format == Format::Pdf
}

pub(crate) fn applied(s: std::sync::Arc<dyn Session>) -> Result<std::sync::Arc<dyn Session>> {
    match turns(s.source().path()) {
        n @ 1.. if can_turn(&*s) => s.turned(n).unwrap_or(Ok(s)),
        _ => Ok(s),
    }
}
