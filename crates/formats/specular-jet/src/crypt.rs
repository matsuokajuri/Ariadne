//! Decryption of pages: the RC4 of encrypted .mdb files, whose key is in the header, and the
//! password schemes of .accdb files ([MS-OFFCRYPTO] agile, standard and CryptoAPI RC4, with a
//! key per page instead of per block).
//!
//! The way Access applies the schemes to pages follows jetdb 0.4.0 (MIT OR Apache-2.0,
//! <https://github.com/dominion525/jetdb>).

use aes::cipher::{Array, BlockCipherDecrypt, KeyInit};
use base64::Engine;
use sha1::Digest;

use crate::Error;
use crate::pages::{u16_at, u32_at};

/// Where the encryption description of an .accdb file is on its first page: a length and that
/// many bytes.
const INFO: usize = 0x299;
/// More rounds than this are not a real file's.
const MOST_SPINS: u32 = 10_000_000;

const BAD: Error = Error::Unsupported("encryption");

pub(crate) enum Lock {
    /// RC4 with the header's key.
    Jet { key: u32 },
    /// RC4 with a key made from the password.
    Rc4 {
        key: u32,
        hash: Vec<u8>,
        length: usize,
    },
    /// AES in ECB mode with a key made from the password.
    Standard {
        key: u32,
        hash: Vec<u8>,
        length: usize,
    },
    /// AES in CBC mode with the key that the password opens.
    Agile {
        key: u32,
        aes: Aes,
        salt: Vec<u8>,
        hash: Hash,
        block: usize,
    },
}

impl Lock {
    /// What opens the pages after the first one: `None` when they are not encrypted. `ace` is
    /// the first page of an .accdb file.
    pub fn open(
        ace: Option<&[u8]>,
        key: u32,
        password: Option<&str>,
    ) -> Result<Option<Lock>, Error> {
        let length = ace.and_then(|p| u16_at(p, INFO)).unwrap_or_default();
        let Some(page) = ace.filter(|_| length != 0) else {
            return Ok((key != 0).then_some(Lock::Jet { key }));
        };
        let info = page.get(INFO + 2..).and_then(|p| p.get(..length.into()));
        let info = info.ok_or(BAD)?;
        let version = (u16_at(info, 0), u16_at(info, 2));
        let password = || {
            let p = password.ok_or(Error::PasswordNeeded)?;
            Ok::<_, Error>(p.encode_utf16().flat_map(u16::to_le_bytes).collect())
        };
        match version {
            (Some(4), Some(4)) => agile(info.get(4..).unwrap_or_default(), key, password),
            (Some(2..=4), Some(2)) => api(info, key, password),
            _ => Err(BAD),
        }
        .map(Some)
    }

    /// Decrypts page `n` in place.
    pub fn page(&self, n: u32, page: &mut [u8]) {
        match self {
            Lock::Jet { key } => rc4(&(key ^ n).to_le_bytes(), page),
            Lock::Rc4 { key, hash, length } => {
                rc4(&rc4_key(hash, (key ^ n).to_le_bytes(), *length), page);
            }
            Lock::Standard { key, hash, length } => {
                if let Some(aes) = Aes::new(&derive(hash, (key ^ n).to_le_bytes(), *length)) {
                    aes.open(page, None);
                }
            }
            Lock::Agile {
                key,
                aes,
                salt,
                hash,
                block,
            } => {
                let iv = hash.of(&[salt, &(key ^ n).to_le_bytes()]);
                aes.open(page, Some(&fit(iv, *block)));
            }
        }
    }
}

pub(crate) fn rc4(key: &[u8], data: &mut [u8]) {
    let mut s: [u8; 256] = std::array::from_fn(|i| i as u8);
    let mut j = 0u8;
    for (i, k) in (0..256).zip(key.iter().cycle()) {
        j = j.wrapping_add(s[i]).wrapping_add(*k);
        s.swap(i, usize::from(j));
    }
    let (mut i, mut j) = (0u8, 0u8);
    for b in data {
        i = i.wrapping_add(1);
        j = j.wrapping_add(s[usize::from(i)]);
        s.swap(usize::from(i), usize::from(j));
        *b ^= s[usize::from(s[usize::from(i)].wrapping_add(s[usize::from(j)]))];
    }
}

pub(crate) enum Aes {
    A(Box<aes::Aes128>),
    B(Box<aes::Aes192>),
    C(Box<aes::Aes256>),
}

impl Aes {
    fn new(key: &[u8]) -> Option<Aes> {
        Some(match key.len() {
            16 => Aes::A(Box::new(aes::Aes128::new_from_slice(key).ok()?)),
            24 => Aes::B(Box::new(aes::Aes192::new_from_slice(key).ok()?)),
            32 => Aes::C(Box::new(aes::Aes256::new_from_slice(key).ok()?)),
            _ => return None,
        })
    }

    /// Decrypts the whole blocks of `data`, chained from `iv` when there is one.
    fn open(&self, data: &mut [u8], iv: Option<&[u8]>) {
        let sealed = iv.map(|iv| [iv, data].concat());
        let blocks = Array::slice_as_chunks_mut(data).0;
        match self {
            Aes::A(k) => k.decrypt_blocks(blocks),
            Aes::B(k) => k.decrypt_blocks(blocks),
            Aes::C(k) => k.decrypt_blocks(blocks),
        }
        let whole = data.len() / 16 * 16;
        if let Some(sealed) = sealed {
            data[..whole]
                .iter_mut()
                .zip(sealed)
                .for_each(|(b, s)| *b ^= s);
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Hash {
    Sha1,
    Sha256,
    Sha384,
    Sha512,
}

impl Hash {
    fn of(self, parts: &[&[u8]]) -> Vec<u8> {
        fn once<D: Digest>(parts: &[&[u8]]) -> Vec<u8> {
            let h = parts.iter().fold(D::new(), |h, p| h.chain_update(p));
            h.finalize().to_vec()
        }
        match self {
            Hash::Sha1 => once::<sha1::Sha1>(parts),
            Hash::Sha256 => once::<sha2::Sha256>(parts),
            Hash::Sha384 => once::<sha2::Sha384>(parts),
            Hash::Sha512 => once::<sha2::Sha512>(parts),
        }
    }

    /// The salted password, hashed `n` times more with a counter.
    fn spin(self, salt: &[u8], password: &[u8], n: u32) -> Vec<u8> {
        let first = self.of(&[salt, password]);
        (0..n).fold(first, |h, i| self.of(&[&i.to_le_bytes(), &h]))
    }
}

/// `v` cut or filled up to `n` bytes.
fn fit(mut v: Vec<u8>, n: usize) -> Vec<u8> {
    v.resize(n, 0x36);
    v
}

/// The start tag of the first element called `name` (in any namespace) that has `attribute`.
/// The description is always written by the same program, so no XML parser is needed.
fn tag<'a>(xml: &'a str, name: &str, attribute: &str) -> Option<&'a str> {
    xml.split('<').skip(1).find_map(|t| {
        let t = t.split('>').next()?;
        let full = t.split([' ', '\t', '\r', '\n', '/']).next()?;
        let local = full.rsplit(':').next()?;
        (local == name && value(t, attribute).is_some()).then_some(t)
    })
}

fn value<'a>(tag: &'a str, attribute: &str) -> Option<&'a str> {
    let mut parts = tag.split('"');
    while let (Some(before), Some(value)) = (parts.next(), parts.next()) {
        let name = before.trim_end().strip_suffix('=')?.trim_end();
        if name.rsplit(char::is_whitespace).next() == Some(attribute) {
            return Some(value);
        }
    }
    None
}

/// The algorithms that a tag of the description names.
struct Scheme<'a> {
    tag: &'a str,
    hash: Hash,
    salt: Vec<u8>,
    /// Length of the key.
    length: usize,
    block: usize,
}

impl<'a> Scheme<'a> {
    fn read(xml: &'a str, name: &str, mark: &str) -> Option<Scheme<'a>> {
        let tag = tag(xml, name, mark)?;
        if value(tag, "cipherAlgorithm")? != "AES"
            || value(tag, "cipherChaining")? != "ChainingModeCBC"
        {
            return None;
        }
        Some(Scheme {
            tag,
            hash: match value(tag, "hashAlgorithm")?.replace('-', "").as_str() {
                "SHA1" => Hash::Sha1,
                "SHA256" => Hash::Sha256,
                "SHA384" => Hash::Sha384,
                "SHA512" => Hash::Sha512,
                _ => return None,
            },
            salt: bytes(tag, "saltValue")?,
            length: value(tag, "keyBits")?.parse::<usize>().ok()? / 8,
            block: value(tag, "blockSize")?.parse().ok().filter(|b| *b == 16)?,
        })
    }
}

fn bytes(tag: &str, attribute: &str) -> Option<Vec<u8>> {
    let engine = base64::engine::general_purpose::STANDARD;
    engine.decode(value(tag, attribute)?).ok()
}

fn agile(
    info: &[u8],
    key: u32,
    password: impl Fn() -> Result<Vec<u8>, Error>,
) -> Result<Lock, Error> {
    let xml = String::from_utf8_lossy(info);
    let pages = Scheme::read(&xml, "keyData", "saltValue").ok_or(BAD)?;
    let lock = Scheme::read(&xml, "encryptedKey", "spinCount").ok_or(BAD)?;
    let spins = value(lock.tag, "spinCount").and_then(|v| v.parse().ok());
    let spins = spins.filter(|n| *n <= MOST_SPINS).ok_or(BAD)?;
    let hash = lock.hash.spin(&lock.salt, &password()?, spins);
    let open = |name: &str, step: [u8; 8]| {
        let key = fit(lock.hash.of(&[&hash, &step]), lock.length.min(64));
        let mut v = bytes(lock.tag, name).ok_or(BAD)?;
        let iv = fit(lock.salt.clone(), lock.block);
        Aes::new(&key).ok_or(BAD)?.open(&mut v, Some(&iv));
        Ok::<_, Error>(v)
    };
    let input = open(
        "encryptedVerifierHashInput",
        [0xFE, 0xA7, 0xD2, 0x76, 0x3B, 0x4B, 0x9E, 0x79],
    )?;
    let want = open(
        "encryptedVerifierHashValue",
        [0xD7, 0xAA, 0x0F, 0x6D, 0x30, 0x61, 0x34, 0x4E],
    )?;
    if !want.starts_with(&lock.hash.of(&[&input])) {
        return Err(Error::PasswordWrong);
    }
    let secret = open(
        "encryptedKeyValue",
        [0x14, 0x6E, 0x0B, 0xE7, 0xAB, 0xAC, 0xD0, 0xD6],
    )?;
    let secret = secret.get(..pages.length).ok_or(BAD)?;
    Ok(Lock::Agile {
        key,
        aes: Aes::new(secret).ok_or(BAD)?,
        salt: pages.salt,
        hash: pages.hash,
        block: pages.block,
    })
}

/// The binary description: RC4, or AES with the hash of the password repeated 50,000 times or
/// not at all.
fn api(
    info: &[u8],
    key: u32,
    password: impl Fn() -> Result<Vec<u8>, Error>,
) -> Result<Lock, Error> {
    let flags = u32_at(info, 4).ok_or(BAD)?;
    let header = u32_at(info, 8).ok_or(BAD)? as usize;
    let bits = u32_at(info, 28).ok_or(BAD)?;
    let aes = match u32_at(info, 20) {
        Some(0x6801) => None,
        Some(0x660E) => Some(128),
        Some(0x660F) => Some(192),
        Some(0x6610) => Some(256),
        _ => return Err(BAD),
    };
    let check = header.checked_add(12).and_then(|at| info.get(at..));
    let check = check.ok_or(BAD)?;
    let (Some(16), Some(salt), Some(input)) =
        (u32_at(check, 0), check.get(4..20), check.get(20..36))
    else {
        return Err(BAD);
    };
    let bits = if bits == 0 { aes.unwrap_or(40) } else { bits };
    let length = bits as usize / 8;
    let want = check.get(40..if aes.is_some() { 72 } else { 60 });
    let mut test = [input, want.ok_or(BAD)?].concat();
    let spins = if aes.is_some() && flags & 0x20 != 0 {
        50_000
    } else {
        0
    };
    let hash = Hash::Sha1.spin(salt, &password()?, spins);
    if aes.is_some() {
        let key = derive(&hash, [0; 4], length.min(32));
        Aes::new(&key).ok_or(BAD)?.open(&mut test, None);
    } else {
        if !matches!(length, 5..=16) {
            return Err(BAD);
        }
        rc4(&rc4_key(&hash, [0; 4], length), &mut test);
    }
    if !test[16..].starts_with(&Hash::Sha1.of(&[&test[..16]])) {
        return Err(Error::PasswordWrong);
    }
    Ok(if aes.is_some() {
        Lock::Standard { key, hash, length }
    } else {
        Lock::Rc4 { key, hash, length }
    })
}

fn rc4_key(hash: &[u8], block: [u8; 4], length: usize) -> Vec<u8> {
    let mut key = Hash::Sha1.of(&[hash, &block]);
    key.truncate(length);
    if length == 5 {
        key.resize(16, 0);
    }
    key
}

/// CryptDeriveKey, for the key of an AES page.
fn derive(hash: &[u8], block: [u8; 4], length: usize) -> Vec<u8> {
    let h = Hash::Sha1.of(&[hash, &block]);
    let half = |fill: u8| {
        let mut b = [fill; 64];
        b.iter_mut().zip(&h).for_each(|(b, h)| *b ^= h);
        Hash::Sha1.of(&[&b])
    };
    let mut key = [half(0x36), half(0x5C)].concat();
    key.truncate(length);
    key
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rc4_known_answer() {
        let mut b = *b"Plaintext";
        rc4(b"Key", &mut b);
        assert_eq!(b, [0xBB, 0xF3, 0x16, 0xE8, 0xD9, 0x40, 0xAF, 0x0A, 0xD3]);
    }

    /// A binary description, with the answers of Windows' own cryptographic provider for the
    /// verifier, its hash, and a block of page 5.
    #[test]
    fn windows_answers() {
        let hex = |s: &str| -> Vec<u8> {
            let digits = s.as_bytes().as_chunks::<2>().0.iter();
            let digits = digits.map(|d| str::from_utf8(d).unwrap());
            digits.map(|d| u8::from_str_radix(d, 16).unwrap()).collect()
        };
        for (kind, bits, spun, check, page) in [
            (
                0x6801,
                40,
                false,
                "763971466581131330711e6ff75fb16f5f4bad3ea26e15757ec87fe27a3ec7f6c1011daf",
                "8f4a45e858d52f523e599c81ae77155f",
            ),
            (
                0x6801,
                128,
                false,
                "e6ce7c3ac13221781d29a2cfd421a79f8845227cb264046d1b0aed3b91b29485ff689550",
                "2e22c64d9cee9e8bae40e88c4acf6515",
            ),
            (
                0x660E,
                128,
                false,
                "83065b7a2a755afd71455225346bdca3a8e63696e8ea1c61ffe9ccc1cb5d4a25\
                 e3f274c5b8d7bc1c0c6aa216fadd2dda",
                "bf2e055cae4c7ac21d365ad0c750a8ac",
            ),
            (
                0x660F,
                192,
                false,
                "cae441d521346b8467e120a44dcdd4c76ed812e7ee09c3b83596b2c6f4b91d05\
                 5011b214b8b93268237948c3ffd8b0ab",
                "6fc13ac88bbfb3a8381ac53a5c9795d4",
            ),
            (
                0x6610,
                256,
                true,
                "04b9a837bfec59a19618b6a61c965c789135d2cb3c30503d495b65fde3261fe0\
                 d01b07521bc6406eb5cb92d516b53400",
                "dd3e4321059c64ebb2f0bc8049e85c13",
            ),
        ] {
            let flags = if spun { 0x24 } else { 4 };
            let mut info = [
                2u32 << 16 | 3,
                flags,
                32,
                flags,
                0,
                kind,
                0x8004,
                bits,
                24,
                0,
                0,
                16,
            ]
            .map(u32::to_le_bytes)
            .concat();
            info.extend(0..16);
            let check = hex(check);
            info.extend(&check[..16]);
            info.extend(20u32.to_le_bytes());
            info.extend(&check[16..]);
            let mut first = vec![0; INFO];
            first.extend((info.len() as u16).to_le_bytes());
            first.extend(&info);
            let open = |p| Lock::open(Some(&first), 0x1234_5678, p);
            assert_eq!(open(None).err(), Some(Error::PasswordNeeded));
            assert_eq!(open(Some("Se\u{e9} 2")).err(), Some(Error::PasswordWrong));
            let lock = open(Some("Se\u{e9} 1")).unwrap().unwrap();
            let mut page = hex(page);
            lock.page(5, &mut page);
            assert_eq!(page, b"sixteen bytes!!!", "{kind:x} {bits}");
        }
    }

    #[test]
    fn tags() {
        let xml = r#"<?xml version="1.0"?><e:encryption><keyData saltValue="a b=" hashAlgorithm = "SHA512"/><p:encryptedKey spinCount="1"/></e:encryption>"#;
        let t = tag(xml, "keyData", "saltValue").unwrap();
        assert_eq!(value(t, "saltValue"), Some("a b="));
        assert_eq!(value(t, "hashAlgorithm"), Some("SHA512"));
        assert_eq!(value(t, "Algorithm"), None);
        assert!(tag(xml, "encryptedKey", "spinCount").is_some());
        assert!(tag(xml, "encryptedKey", "saltValue").is_none());
    }
}
