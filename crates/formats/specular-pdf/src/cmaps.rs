//! Adobe's CMaps that a PDF shouldn't name without carrying them, like the old Japanese
//! `78-RKSJ-V`. Some name them all the same, and their text would be missing.

use std::collections::HashMap;
use std::sync::LazyLock;

/// See `assets/cmaps-LICENSE.txt` for the source and the format.
static PACKED: &[u8] = include_bytes!("../assets/cmaps.br");

static ALL: LazyLock<HashMap<&'static [u8], &'static [u8]>> = LazyLock::new(|| {
    let unpacked = specular_brotli::decompress(PACKED, 8 << 20).unwrap_or_default();
    let mut rest: &'static [u8] = Vec::leak(unpacked);
    let mut all = HashMap::new();
    while let Some((name, text, after)) = next(rest) {
        all.insert(name, text);
        rest = after;
    }
    all
});

fn next(b: &[u8]) -> Option<(&[u8], &[u8], &[u8])> {
    let (head, body) = b.split_at_checked(b.iter().position(|c| *c == b'\n')? + 1)?;
    let (name, len) = head.split_at_checked(head.iter().position(|c| *c == b' ')?)?;
    let len = std::str::from_utf8(len).ok()?.trim().parse().ok()?;
    let (text, after) = body.split_at_checked(len)?;
    Some((name, text, after))
}

pub(crate) fn find(name: &[u8]) -> Option<&'static [u8]> {
    ALL.get(name).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unpacks_all() {
        assert_eq!(ALL.len(), 119);
        for name in ["RKSJ-H", "RKSJ-V", "78-RKSJ-V", "90pv-RKSJ-V", "GBT-EUC-V"] {
            let text = find(name.as_bytes()).unwrap_or_default();
            let named = format!("/CMapName /{name} def\n");
            assert!(
                text.windows(named.len()).any(|w| w == named.as_bytes()),
                "{name}"
            );
            assert!(text.ends_with(b"end\n"), "{name}");
        }
        assert!(find(b"No-Such-CMap").is_none());
    }
}
