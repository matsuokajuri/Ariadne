//! 这次用过的密码：只记在内存里，关掉程序就没有了。

use std::sync::{Mutex, PoisonError};

use specular_decode::DecodeError;

/// 没有对得上的密码时，错误里就写这一句。
const LOCKED: &str = "password-protected";
/// 记几个就够了，多了每个文件都要挨个试一遍。
const MOST: usize = 8;

static USED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// 记下一个密码；重新打开文件时会用它试。一起加密的一批文件只用输一次。
pub fn remember(password: &str) {
    let mut v = USED.lock().unwrap_or_else(PoisonError::into_inner);
    v.retain(|p| p != password);
    v.insert(0, password.to_owned());
    v.truncate(MOST);
}

/// 密码不对，不用留着。
pub fn forget(password: &str) {
    let mut v = USED.lock().unwrap_or_else(PoisonError::into_inner);
    v.retain(|p| p != password);
}

/// 新的在前。
pub(crate) fn used() -> Vec<String> {
    USED.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

pub(crate) fn locked() -> DecodeError {
    DecodeError::Unsupported(LOCKED.into())
}

/// 是不是因为没有密码才打不开。
pub fn is_locked(e: &DecodeError) -> bool {
    let pdf = specular_pdf::OpenError::Protected;
    matches!(e, DecodeError::Unsupported(s) if s == LOCKED || *s == pdf.to_string())
}
