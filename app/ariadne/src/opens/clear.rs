//! 登记写在哪几个地方，怎么清掉。安装程序（`app/ariadne-setup`）卸载时用的也是这个文件。

use std::io;

use crate::registry::Key;

/// “打开方式”里显示的名字。
const NAME: &str = "Ariadne";
pub const OWN: &str = r"Software\Ariadne";
pub const ABLE: &str = r"Software\Ariadne\Capabilities";
pub const TYPES: &str = r"Software\Ariadne\Capabilities\FileAssociations";
pub const LISTED: &str = r"Software\RegisteredApplications";
pub const CLASSES: &str = r"Software\Classes";

/// 照单子清掉。有哪样没删成，单子就留着，下次还能接着清。
pub fn clear(root: &Key) -> io::Result<()> {
    let Some(own) = root.open(OWN)? else {
        return Ok(());
    };
    let mut bad = Ok(());
    let mut did = |r: io::Result<()>| {
        if bad.is_ok() {
            bad = r;
        }
    };
    if let Some(k) = root.open(LISTED)?
        && k.text(NAME).as_deref() == Some(ABLE)
    {
        did(k.unset(NAME));
    }
    if let Some(list) = root.open(TYPES)? {
        for ext in list.names()? {
            let Some(id) = list.text(&ext).filter(|id| ours(&ext, id)) else {
                continue;
            };
            did(root
                .open(&format!(r"{CLASSES}\{ext}\OpenWithProgids"))
                .and_then(|k| k.map_or(Ok(()), |k| k.unset(&id))));
            did(root.remove_all(&format!(r"{CLASSES}\{id}")));
        }
    }
    // 里面的先删。别的程序后来也用上了的键不是空的，留着。
    let mut made = own.list("Made");
    made.sort_by_key(|k| std::cmp::Reverse(k.len()));
    let (mine, others): (Vec<_>, Vec<_>) = made.into_iter().partition(|k| k == OWN);
    for k in others.iter().filter(|k| known_place(k)) {
        did(root.remove_empty(k));
    }
    bad?;
    root.remove_all(ABLE)?;
    own.unset("Exe")?;
    own.unset("Made")?;
    drop(own);
    mine.iter().try_for_each(|k| root.remove_empty(k))
}

/// 单子存在注册表里，谁都能改；只认自己会写的那种，免得删到别的上面去。
fn ours(ext: &str, id: &str) -> bool {
    let plain = |s: &str| !s.is_empty() && !s.contains(['\\', '/']);
    ext.starts_with('.') && plain(ext) && id.strip_prefix("Ariadne.").is_some_and(plain)
}

fn known_place(k: &str) -> bool {
    k == LISTED
        || k.strip_prefix(CLASSES)
            .is_some_and(|r| r.starts_with(r"\."))
}
