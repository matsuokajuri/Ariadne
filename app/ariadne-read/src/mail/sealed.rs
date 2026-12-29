//! 签了名、加了密的信（S/MIME）：外面是一层 ASN.1，里面是原来的信。

use crate::envelope;

/// 一层套一层最多多深。
const DEEPEST: usize = 24;

/// 一段：种类、是不是由几段组成、内容、后面剩下的。长度可以不写，用两个零结尾。
pub struct Piece<'a> {
    pub kind: u8,
    pub body: &'a [u8],
    pub rest: &'a [u8],
}

impl Piece<'_> {
    fn made(&self) -> bool {
        self.kind & 0x20 != 0
    }
}

pub fn piece(b: &[u8], depth: usize) -> Option<Piece<'_>> {
    let (kind, first) = (*b.first()?, usize::from(*b.get(1)?));
    if first == 0x80 {
        if depth > DEEPEST || kind & 0x20 == 0 {
            return None;
        }
        // 一段段跳过去，直到结尾的两个零。
        let mut rest = &b[2..];
        while !rest.starts_with(&[0, 0]) {
            rest = piece(rest, depth + 1)?.rest;
        }
        let len = b.len() - 2 - rest.len();
        return Some(Piece {
            kind,
            body: &b[2..2 + len],
            rest: &rest[2..],
        });
    }
    let (len, at) = if first < 0x80 {
        (first, 2)
    } else {
        let n = first & 0x7F;
        if n > 4 {
            return None;
        }
        let len = b.get(2..2 + n)?.iter();
        (len.fold(0, |l, b| l << 8 | usize::from(*b)), 2 + n)
    };
    let end = at.checked_add(len)?;
    Some(Piece {
        kind,
        body: b.get(at..end)?,
        rest: &b[end..],
    })
}

/// 分成几段写的字节串接起来。
fn octets(p: &Piece<'_>, depth: usize, out: &mut Vec<u8>) -> Option<()> {
    if !p.made() {
        out.extend_from_slice(p.body);
        return Some(());
    }
    let mut rest = p.body;
    while !rest.is_empty() && depth < DEEPEST {
        let one = piece(rest, 0)?;
        octets(&one, depth + 1, out)?;
        rest = one.rest;
    }
    Some(())
}

/// 取出里面的信；加了密的用这台电脑上的证书解，解不开返回 `None`。
pub fn open(b: &[u8]) -> Option<Vec<u8>> {
    // 1.2.840.113549.1.7.2：签了名的，内容就在里面。
    const SIGNED: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 1, 7, 2];
    let whole = piece(b, 0)?;
    let kind = piece(whole.body, 0)?;
    if kind.body != SIGNED {
        return envelope::open(&[b]);
    }
    let signed = piece(piece(kind.rest, 0)?.body, 0)?;
    let version = piece(signed.body, 0)?;
    let digests = piece(version.rest, 0)?;
    let content = piece(digests.rest, 0)?;
    let kind = piece(content.body, 0)?;
    let mut out = Vec::new();
    octets(&piece(piece(kind.rest, 0)?.body, 0)?, 0, &mut out)?;
    Some(out)
}
