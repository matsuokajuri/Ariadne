//! 加了密码的文档：用密码还原成没加密的样子，只在内存里。
//!
//! 新格式（ECMA-376 的两种）和开放文档还原成一个压缩包，后面照常读；97–2003 的格式把几条流
//! 还原出来（见 [`Streams`]）。

use std::borrow::Cow;
use std::collections::HashMap;
use std::io::{Cursor, Read, Write};

use aes::cipher::{Array, BlockCipherDecrypt, BlockCipherEncrypt, KeyInit};
use sha2::Digest;
use specular_cfb::Cfb;
use specular_decode::DecodeError;

use super::old::{u16_at, u32_at};
use super::xml::{El, Node, Package};
use crate::keys;

/// 只设了“建议只读”之类的保护时，软件自己填的密码。
const BUILT_IN: [&str; 2] = ["VelvetSweatshop", "/01Hannes Ruescher/01"];
/// 反复计算的次数再多就不是正常的文件了。
const MOST_SPINS: u32 = 10_000_000;

type Result<T> = std::result::Result<T, DecodeError>;

pub(crate) fn unknown() -> DecodeError {
    crate::told(t!("不支持此文件的加密方式"))
}

/// 挨个试手头的密码。
fn first<T>(mut open: impl FnMut(&str) -> Option<T>) -> Result<T> {
    let used = keys::used();
    let all = used.iter().map(String::as_str).chain(BUILT_IN);
    all.into_iter().find_map(&mut open).ok_or_else(keys::locked)
}

/// 新格式和开放文档：加了密码的，还原成普通的压缩包；没加密的返回 `None`。
pub fn unlock(bytes: &[u8]) -> Result<Option<Vec<u8>>> {
    if specular_cfb::sniff(bytes) {
        return match Cfb::open(bytes) {
            Ok(f) if f.exists("EncryptedPackage") => modern(&f).map(Some),
            _ => Ok(None),
        };
    }
    // Hangul 的 .hwpx 加密的办法和开放文档一样。
    if bytes.starts_with(b"PK") && (super::odf::sniff(bytes) || super::hwp::sniff(bytes)) {
        return open_document(bytes);
    }
    Ok(None)
}

// --- 算法 ---

fn utf16(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

fn once<D: Digest>(parts: &[&[u8]]) -> Vec<u8> {
    let h = parts.iter().fold(D::new(), |h, p| h.chain_update(p));
    h.finalize().to_vec()
}

/// 加盐算一次，再连着序号反复算 `n` 次。
fn spin<D: Digest>(salt: &[u8], password: &[u8], n: u32) -> Vec<u8> {
    let mut h = D::new()
        .chain_update(salt)
        .chain_update(password)
        .finalize();
    for i in 0..n {
        h = D::new()
            .chain_update(i.to_le_bytes())
            .chain_update(&h)
            .finalize();
    }
    h.to_vec()
}

enum Aes {
    A(aes::Aes128),
    B(aes::Aes192),
    C(aes::Aes256),
}

impl Aes {
    fn new(key: &[u8]) -> Option<Aes> {
        Some(match key.len() {
            16 => Aes::A(aes::Aes128::new_from_slice(key).ok()?),
            24 => Aes::B(aes::Aes192::new_from_slice(key).ok()?),
            32 => Aes::C(aes::Aes256::new_from_slice(key).ok()?),
            _ => return None,
        })
    }

    fn open(&self, block: &mut [u8; 16]) {
        let mut b = Array::from(*block);
        match self {
            Aes::A(k) => k.decrypt_block(&mut b),
            Aes::B(k) => k.decrypt_block(&mut b),
            Aes::C(k) => k.decrypt_block(&mut b),
        }
        *block = b.into();
    }

    fn seal(&self, block: [u8; 16]) -> [u8; 16] {
        let mut b = Array::from(block);
        match self {
            Aes::A(k) => k.encrypt_block(&mut b),
            Aes::B(k) => k.encrypt_block(&mut b),
            Aes::C(k) => k.encrypt_block(&mut b),
        }
        b.into()
    }

    /// 一块块各自解开；带着 `iv` 时，每块再和前一块密文混一次（CBC）。
    fn blocks(&self, data: &mut [u8], iv: Option<&[u8]>) {
        let mut last = iv.map(|iv| {
            let mut v = [0; 16];
            let n = iv.len().min(16);
            v[..n].copy_from_slice(&iv[..n]);
            v
        });
        for b in data.as_chunks_mut::<16>().0 {
            let sealed = *b;
            self.open(b);
            if let Some(last) = &mut last {
                b.iter_mut().zip(*last).for_each(|(b, l)| *b ^= l);
                *last = sealed;
            }
        }
    }

    /// 数着数生成的一串字节，和 `data` 混起来（GCM 里的加密部分）。
    fn count(&self, iv: &[u8; 12], data: &mut [u8]) {
        for (i, c) in data.chunks_mut(16).enumerate() {
            let mut n = [0; 16];
            n[..12].copy_from_slice(iv);
            n[12..].copy_from_slice(&(i as u32).wrapping_add(2).to_be_bytes());
            c.iter_mut().zip(self.seal(n)).for_each(|(b, k)| *b ^= k);
        }
    }
}

fn rc4(key: &[u8], data: &mut [u8]) {
    let mut s: [u8; 256] = std::array::from_fn(|i| i as u8);
    let mut j = 0u8;
    for i in 0..256 {
        j = j.wrapping_add(s[i]).wrapping_add(key[i % key.len()]);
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

// --- 新格式 ---

fn modern(f: &Cfb<'_>) -> Result<Vec<u8>> {
    let Ok(info) = f.read("EncryptionInfo") else {
        // 公司的权限管理：钥匙在服务器上。
        return Err(crate::told(t!(
            "此文件受 Microsoft 权限管理保护，需使用发布方的组织账户查看"
        )));
    };
    let broken = || DecodeError::Malformed("damaged encryption".into());
    let sealed = f.read("EncryptedPackage").map_err(|_| broken())?;
    let size = sealed.first_chunk::<8>().ok_or_else(broken)?;
    let size = usize::try_from(u64::from_le_bytes(*size)).map_err(|_| broken())?;
    let mut data = sealed[8..].to_vec();
    match (u16_at(&info, 0), u16_at(&info, 2)) {
        (Some(4), Some(4)) => {
            let xml = String::from_utf8_lossy(info.get(8..).unwrap_or_default());
            let xml = super::xml::parse(&xml).ok_or_else(broken)?;
            let whole = Agile::read(xml.kid("keyData").ok_or_else(broken)?)?;
            let locks: Vec<&El> = {
                let mut v = Vec::new();
                xml.find_all("encryptedKey", &mut v);
                v.retain(|k| k.at("spinCount").is_some());
                v
            };
            let lock = locks.first().ok_or_else(unknown)?;
            let how = Agile::read(lock)?;
            let key = first(|p| how.key(lock, p))?;
            let aes = Aes::new(&key).ok_or_else(broken)?;
            for (i, c) in data.chunks_mut(4096).enumerate() {
                let iv = how_iv(&whole, &(i as u32).to_le_bytes());
                aes.blocks(c, Some(&iv));
            }
        }
        (Some(2..=4), Some(2)) => {
            let info = Api::read(&info).filter(|i| i.aes).ok_or_else(unknown)?;
            let key = first(|p| info.aes_key(p))?;
            Aes::new(&key).ok_or_else(broken)?.blocks(&mut data, None);
        }
        _ => return Err(unknown()),
    }
    data.truncate(size);
    Ok(data)
}

fn how_iv(a: &Agile, block: &[u8]) -> Vec<u8> {
    a.fit(a.once(&[&a.salt, block]), a.block)
}

/// “灵活”的那种加密：算法和长短都写在 XML 里。
struct Agile {
    hash: String,
    salt: Vec<u8>,
    bits: usize,
    block: usize,
    spins: u32,
}

impl Agile {
    fn read(e: &Node) -> Result<Agile> {
        let num = |n: &str| e.at(n).and_then(|v| v.parse::<u32>().ok());
        let cbc = e.at("cipherChaining") == Some("ChainingModeCBC");
        if e.at("cipherAlgorithm") != Some("AES") || !cbc {
            return Err(unknown());
        }
        let hash = e.at("hashAlgorithm").unwrap_or_default().replace('-', "");
        if !matches!(&*hash, "SHA1" | "SHA256" | "SHA384" | "SHA512") {
            return Err(unknown());
        }
        Ok(Agile {
            hash,
            salt: plain(e, "saltValue").ok_or_else(unknown)?,
            bits: num("keyBits").unwrap_or(256) as usize,
            block: num("blockSize").unwrap_or(16).min(64) as usize,
            spins: num("spinCount").unwrap_or(0).min(MOST_SPINS),
        })
    }

    fn once(&self, parts: &[&[u8]]) -> Vec<u8> {
        match &*self.hash {
            "SHA1" => once::<sha1::Sha1>(parts),
            "SHA256" => once::<sha2::Sha256>(parts),
            "SHA384" => once::<sha2::Sha384>(parts),
            _ => once::<sha2::Sha512>(parts),
        }
    }

    /// 长了截短，短了补上。
    fn fit(&self, mut v: Vec<u8>, n: usize) -> Vec<u8> {
        v.resize(n, 0x36);
        v
    }

    /// 密码对的话，得到整个文件的密钥。
    fn key(&self, e: &Node, password: &str) -> Option<Vec<u8>> {
        let p = utf16(password);
        let h = match &*self.hash {
            "SHA1" => spin::<sha1::Sha1>(&self.salt, &p, self.spins),
            "SHA256" => spin::<sha2::Sha256>(&self.salt, &p, self.spins),
            "SHA384" => spin::<sha2::Sha384>(&self.salt, &p, self.spins),
            _ => spin::<sha2::Sha512>(&self.salt, &p, self.spins),
        };
        let open = |name: &str, step: [u8; 8]| {
            let key = self.fit(self.once(&[&h, &step]), self.bits / 8);
            let mut v = plain(e, name)?;
            Aes::new(&key)?.blocks(&mut v, Some(&self.salt));
            Some(v)
        };
        let test = open(
            "encryptedVerifierHashInput",
            [0xfe, 0xa7, 0xd2, 0x76, 0x3b, 0x4b, 0x9e, 0x79],
        )?;
        let want = open(
            "encryptedVerifierHashValue",
            [0xd7, 0xaa, 0x0f, 0x6d, 0x30, 0x61, 0x34, 0x4e],
        )?;
        let got = self.once(&[&test]);
        if want.get(..got.len()) != Some(&got) {
            return None;
        }
        let key = open(
            "encryptedKeyValue",
            [0x14, 0x6e, 0x0b, 0xe7, 0xab, 0xac, 0xd0, 0xd6],
        )?;
        Some(key.get(..self.bits / 8)?.to_vec())
    }
}

fn plain(e: &Node, name: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    let s = base64::engine::general_purpose::STANDARD;
    s.decode(e.at(name)?.trim()).ok()
}

/// 系统加密接口的那种：老格式用 RC4，2007 的新格式用 AES。
struct Api<'a> {
    aes: bool,
    /// 密钥多少字节。
    long: usize,
    salt: &'a [u8],
    test: &'a [u8],
    want: &'a [u8],
}

impl<'a> Api<'a> {
    fn read(d: &'a [u8]) -> Option<Api<'a>> {
        let head = u32_at(d, 8)? as usize;
        let aes = match u32_at(d, 20)? {
            0x6801 => false,
            0x660E..=0x6610 => true,
            // 没写的看标志。
            0 => u32_at(d, 12)? & 0x20 != 0,
            _ => return None,
        };
        let bits = u32_at(d, 28)? as usize;
        let d = d.get(12 + head..)?;
        let salt = u32_at(d, 0)? as usize;
        let d = d.get(4..)?;
        let long = if bits == 0 { 5 } else { bits / 8 };
        Some(Api {
            aes,
            long: long.clamp(5, 32),
            salt: d.get(..salt)?,
            test: d.get(salt..salt + 16)?,
            want: d.get(salt + 20..salt + if aes { 52 } else { 40 })?,
        })
    }

    fn aes_key(&self, password: &str) -> Option<Vec<u8>> {
        let h = spin::<sha1::Sha1>(self.salt, &utf16(password), 50_000);
        let h = once::<sha1::Sha1>(&[&h, &[0; 4]]);
        let half = |fill: u8| {
            let mut b = [fill; 64];
            b.iter_mut().zip(&h).for_each(|(b, h)| *b ^= h);
            once::<sha1::Sha1>(&[&b])
        };
        let mut key = [half(0x36), half(0x5C)].concat();
        key.truncate(self.long);
        let aes = Aes::new(&key)?;
        let (mut test, mut want) = (self.test.to_vec(), self.want.to_vec());
        aes.blocks(&mut test, None);
        aes.blocks(&mut want, None);
        (once::<sha1::Sha1>(&[&test]) == want[..20]).then_some(key)
    }
}

// --- 97–2003 ---

/// 老格式的钥匙：每一段各算一把。
enum Old {
    /// 最早的 40 位。
    Short([u8; 5]),
    Api {
        hash: Vec<u8>,
        long: usize,
    },
}

impl Old {
    /// `d` 从版本号开始。
    fn open(d: &[u8]) -> Result<Old> {
        if (u16_at(d, 0), u16_at(d, 2)) == (Some(1), Some(1)) {
            let d = d.get(4..52).ok_or_else(unknown)?;
            return first(|p| {
                use md5::Digest as _;
                let h = md5::Md5::digest(utf16(p));
                let all = [&h[..5], &d[..16]].concat().repeat(16);
                let old = Old::Short(*md5::Md5::digest(all).first_chunk()?);
                let mut v = d[16..].to_vec();
                old.section(0, &mut v);
                (md5::Md5::digest(&v[..16])[..] == v[16..]).then_some(old)
            });
        }
        let info = Api::read(d).filter(|i| !i.aes).ok_or_else(unknown)?;
        first(|p| {
            let old = Old::Api {
                hash: once::<sha1::Sha1>(&[info.salt, &utf16(p)]),
                long: info.long.min(16),
            };
            let mut v = [info.test, info.want].concat();
            old.section(0, &mut v);
            (once::<sha1::Sha1>(&[&v[..16]]) == v[16..]).then_some(old)
        })
    }

    /// 解开第 `n` 段。
    fn section(&self, n: u32, data: &mut [u8]) {
        let key = match self {
            Old::Short(h) => {
                use md5::Digest as _;
                md5::Md5::digest([&h[..], &n.to_le_bytes()].concat()).to_vec()
            }
            Old::Api { hash, long } => {
                let mut k = once::<sha1::Sha1>(&[hash, &n.to_le_bytes()]);
                k.truncate(*long);
                if *long == 5 {
                    k.resize(16, 0);
                }
                k
            }
        };
        rc4(&key, data);
    }

    /// 整条流，每 `step` 字节换一把钥匙。
    fn stream(&self, step: usize, data: &mut [u8]) {
        for (i, c) in data.chunks_mut(step).enumerate() {
            self.section(i as u32, c);
        }
    }
}

/// 最老的办法：和密码算出来的十六个字节混一混。
struct Xor([u8; 16]);

impl Xor {
    /// `key`、`check` 是文件里写的，对不上就是密码不对。`turn` 是每个字节转几位。
    fn open(key: u16, check: u16, turn: u32) -> Result<Xor> {
        first(|p| {
            let p = narrow(p);
            (xor_key(&p) == key && xor_check(&p) == check).then(|| Xor::new(&p, turn))
        })
    }

    fn new(password: &[u8], turn: u32) -> Xor {
        const FILL: [u8; 15] = [
            0xBB, 0xFF, 0xFF, 0xBA, 0xFF, 0xFF, 0xB9, 0x80, 0, 0xBE, 0x0F, 0, 0xBF, 0x0F, 0,
        ];
        let key = xor_key(password).to_le_bytes();
        let all = password.iter().chain(&FILL).take(16);
        let mut out = [0; 16];
        for (i, (o, b)) in out.iter_mut().zip(all).enumerate() {
            *o = (b ^ key[i % 2]).rotate_left(turn);
        }
        Xor(out)
    }

    /// Word 的一条流，开头的 `bare` 个字节不加密；0 和会变成 0 的都不动。
    fn word(&self, d: &mut [u8], bare: usize) {
        for (i, b) in d.iter_mut().enumerate().skip(bare) {
            let v = *b ^ self.0[i % 16];
            if *b != 0 && v != 0 {
                *b = v;
            }
        }
    }
}

/// 一个字一个字节，最多十五个。
fn narrow(p: &str) -> Vec<u8> {
    let one = |c: u16| match c.to_le_bytes() {
        [0, b] => b,
        [b, _] => b,
    };
    p.encode_utf16().take(15).map(one).collect()
}

fn xor_key(p: &[u8]) -> u16 {
    let turn = |v: u16| {
        let v = v.rotate_left(1);
        if v & 1 == 1 { v ^ 0x1020 } else { v }
    };
    let (mut key, mut base, mut end) = (0, 0x8000, 0xFFFF);
    for b in p.iter().rev() {
        for bit in 0..8 {
            base = turn(base);
            if bit < 7 && b >> bit & 1 == 1 {
                key ^= base;
            }
            end = turn(end);
        }
    }
    if p.is_empty() { 0 } else { key ^ end }
}

fn xor_check(p: &[u8]) -> u16 {
    if p.is_empty() {
        return 0;
    }
    let mut h = p.len() as u16 ^ 0xCE4B;
    for (i, b) in p.iter().enumerate() {
        // 十五位里转。
        let n = (i as u32 + 1) % 15;
        let v = u32::from(*b) << n;
        h ^= (v & 0x7FFF | v >> 15) as u16;
    }
    h
}

/// 老格式的文件，加了密的那几条流已经解开。
pub struct Streams<'a> {
    file: &'a Cfb<'a>,
    open: HashMap<&'static str, Vec<u8>>,
}

impl<'a> Streams<'a> {
    pub fn new(file: &'a Cfb<'a>) -> Result<Streams<'a>> {
        let mut s = Streams {
            file,
            open: HashMap::new(),
        };
        if file.exists("WordDocument") {
            s.word()?;
        } else {
            let book = ["Workbook", "Book"].into_iter();
            for name in book.filter(|n| file.exists(n)) {
                if let Some(v) = file.read(name).ok().and_then(|d| excel(&d).transpose()) {
                    s.open.insert(name, v?);
                }
            }
        }
        Ok(s)
    }

    pub fn read(&self, name: &str) -> Option<Cow<'_, [u8]>> {
        match self.open.get(name) {
            Some(v) => Some(Cow::Borrowed(v)),
            None => self.file.read(name).ok(),
        }
    }

    fn word(&mut self) -> Result<()> {
        /// 开头这些不加密。
        const BARE: usize = 68;
        const BARE_OLD: usize = 52;
        let Ok(main) = self.file.read("WordDocument") else {
            return Ok(());
        };
        let flags = u16_at(&main, 0x0A).unwrap_or(0);
        if flags & 0x100 == 0 || main.len() < BARE {
            return Ok(());
        }
        let lock = u32_at(&main, 0x0E).unwrap_or(0);
        if u16_at(&main, 0) != Some(0xA5EC) {
            // Word 6.0 和 95：只有一条流，办法只有一种。
            let x = Xor::open((lock >> 16) as u16, lock as u16, 7)?;
            let mut main = main.into_owned();
            x.word(&mut main, BARE_OLD);
            self.open.insert("WordDocument", main);
            return Ok(());
        }
        let table = if flags & 0x200 != 0 {
            "1Table"
        } else {
            "0Table"
        };
        let read = |n: &str| self.file.read(n).unwrap_or_default().into_owned();
        let mut all = [
            ("WordDocument", BARE, read("WordDocument")),
            (table, 0, read(table)),
            ("Data", 0, read("Data")),
        ];
        if flags & 0x8000 != 0 {
            let x = Xor::open((lock >> 16) as u16, lock as u16, 7)?;
            for (_, bare, d) in &mut all {
                x.word(d, *bare);
            }
        } else {
            all[1].1 = lock as usize;
            let old = Old::open(&all[1].2)?;
            for (_, bare, d) in &mut all {
                let head = d[..(*bare).min(d.len())].to_vec();
                old.stream(512, d);
                d[..head.len()].copy_from_slice(&head);
            }
        }
        self.open.extend(all.map(|(name, _, d)| (name, d)));
        Ok(())
    }
}

/// 工作簿：每条记录的编号和长短不加密，有几种记录整条不加密。
fn excel(raw: &[u8]) -> Result<Option<Vec<u8>>> {
    let mut list = Vec::new();
    let mut at = 0;
    while let (Some(id), Some(n)) = (u16_at(raw, at), u16_at(raw, at + 2)) {
        list.push((id, at + 4, usize::from(n)));
        at += 4 + usize::from(n);
    }
    // 在第一段里，藏得再深也不过几条。
    let Some(i) = list.iter().take(16).position(|r| r.0 == 0x2F) else {
        return Ok(None);
    };
    let (_, at, n) = list[i];
    let lock = raw.get(at..at + n).ok_or_else(unknown)?;
    let word = |i| u16_at(lock, i).unwrap_or(0);
    let xor = match (n, word(0)) {
        (..6, _) => Some((word(0), word(2))),
        (_, 0) => Some((word(2), word(4))),
        _ => None,
    };
    let mut out = raw.to_vec();
    let xor = match xor {
        Some((key, check)) => Some(Xor::open(key, check, 2)?),
        None => {
            Old::open(&lock[2..])?.stream(1024, &mut out);
            None
        }
    };
    for (k, (id, at, n)) in list.iter().enumerate() {
        let end = (at + n).min(raw.len());
        out[at - 4..*at].copy_from_slice(&raw[at - 4..*at]);
        let bare = match id {
            _ if k <= i => *n,
            0x809 | 0x2F | 0xE1 | 0x138 | 0x194 | 0x195 | 0x196 => *n,
            // 工作表从哪里开始。
            0x85 => 4,
            _ => 0,
        };
        let from = (at + bare).min(end);
        out[*at..from].copy_from_slice(&raw[*at..from]);
        if let Some(x) = &xor {
            for (i, b) in out[from..end].iter_mut().enumerate() {
                *b = b.rotate_left(3) ^ x.0[(from + i + n) % 16];
            }
        }
    }
    Ok(Some(out))
}

/// 幻灯片：`places` 是每个对象在哪，`session` 是写着加密方式的那个。
pub fn slides(
    main: &mut [u8],
    pictures: &mut [u8],
    places: &HashMap<u32, usize>,
    session: u32,
) -> Result<()> {
    let at = *places.get(&session).ok_or_else(unknown)?;
    let long = u32_at(main, at + 4).unwrap_or(0) as usize;
    let info = main.get(at + 8..(at + 8).saturating_add(long));
    let old = Old::open(info.ok_or_else(unknown)?)?;
    let long = |d: &[u8], at: usize| u32_at(d, at + 4).unwrap_or(0) as usize;
    for (id, at) in places.iter().filter(|p| *p.0 != session) {
        let Some(head) = main.get(*at..at + 8) else {
            continue;
        };
        let mut head = head.to_vec();
        old.section(*id, &mut head);
        let end = (at + 8).saturating_add(long(&head, 0)).min(main.len());
        old.section(*id, &mut main[*at..end]);
    }
    // 图片一张接一张，里面每个字段都从头来。
    let mut at = 0;
    while at + 8 <= pictures.len() {
        let mut next = at;
        let part = |d: &mut [u8], next: &mut usize, n: usize| {
            let end = (*next + n).min(d.len());
            old.section(0, &mut d[*next..end]);
            *next = end;
        };
        for n in [2, 2, 4] {
            part(pictures, &mut next, n);
        }
        let kind = u16_at(pictures, at + 2).unwrap_or(0);
        let end = (at + 8).saturating_add(long(pictures, at));
        if !(0xF01A..=0xF02A).contains(&kind) || end > pictures.len() {
            break;
        }
        let two = matches!(
            u16_at(pictures, at).unwrap_or(0) >> 4,
            0x217 | 0x3D5 | 0x46B | 0x543 | 0x6E1 | 0x6E3 | 0x6E5 | 0x7A9
        );
        for _ in 0..1 + usize::from(two) {
            part(pictures, &mut next, 16);
        }
        part(pictures, &mut next, if kind <= 0xF01C { 34 } else { 1 });
        let rest = end.saturating_sub(next);
        part(pictures, &mut next, rest);
        at = end;
    }
    Ok(())
}

// --- 开放文档 ---

fn open_document(bytes: &[u8]) -> Result<Option<Vec<u8>>> {
    let broken = || DecodeError::Malformed("damaged encryption".into());
    let pkg = Package::open(bytes.to_vec()).ok_or_else(broken)?;
    let Some(list) = pkg.xml("META-INF/manifest.xml") else {
        return Ok(None);
    };
    let mut sealed: Vec<(&str, Sealed)> = Vec::new();
    for e in list.all("file-entry") {
        if let (Some(name), Some(d)) = (e.at("full-path"), e.kid("encryption-data")) {
            sealed.push((name, Sealed::read(d).ok_or_else(unknown)?));
        }
    }
    let Some((name, one)) = sealed
        .iter()
        .find(|s| s.0 == "content.xml")
        .or(sealed.first())
    else {
        return Ok(None);
    };
    let data = pkg.read(name).ok_or_else(broken)?;
    let (password, text) = first(|p| Some((p.to_owned(), one.open(&data, p)?)))?;
    // 新版把整个文件包成一个。
    if *name == "encrypted-package" {
        return Ok(Some(text));
    }
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let stored =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let mut put = |name: &str, d: &[u8]| {
        out.start_file(name, stored).ok()?;
        out.write_all(d).ok()
    };
    let kind = pkg.read("mimetype").unwrap_or_default();
    put("mimetype", &kind).ok_or_else(broken)?;
    let locks: HashMap<&str, &Sealed> = sealed.iter().map(|(n, s)| (*n, s)).collect();
    for name in pkg.files() {
        if matches!(name, "mimetype" | "META-INF/manifest.xml") {
            continue;
        }
        let Some(raw) = pkg.read(name) else { continue };
        let d = match locks.get(name) {
            // 有几个打不开（图片坏了），别的照样看。
            Some(s) => s.open(&raw, &password).unwrap_or_default(),
            None => raw,
        };
        put(name, &d).ok_or_else(broken)?;
    }
    let out = out.finish().map_err(|_| broken())?;
    Ok(Some(out.into_inner()))
}

#[derive(Clone, Copy, PartialEq)]
enum Way {
    Blowfish,
    Cbc,
    Gcm,
}

/// 压缩包里加了密的一个文件，是怎么加的。
struct Sealed {
    way: Way,
    iv: Vec<u8>,
    salt: Vec<u8>,
    long: usize,
    /// 先把密码算成 SHA-256，不然是 SHA-1。
    new: bool,
    turns: u32,
    /// Argon2：次数、内存、几路。
    argon: Option<[u32; 3]>,
    /// 校验：是不是 SHA-256，和值。
    check: Option<(bool, Vec<u8>)>,
}

impl Sealed {
    fn read(e: &El) -> Option<Sealed> {
        let (how, key) = (e.kid("algorithm")?, e.kid("key-derivation")?);
        let has = |e: &Node, a: &str, w: &str| e.at(a).is_some_and(|v| v.contains(w));
        let name = how.at("algorithm-name")?.to_lowercase();
        let way = if name.contains("blowfish") {
            Way::Blowfish
        } else if name.contains("aes") && name.contains("gcm") {
            Way::Gcm
        } else if name.contains("aes") && name.contains("cbc") {
            Way::Cbc
        } else {
            return None;
        };
        let num = |e: &Node, a: &str| e.at(a).and_then(|v| v.parse::<u32>().ok());
        let argon = has(key, "key-derivation-name", "argon2").then(|| {
            let n = |a, or| num(key, a).unwrap_or(or);
            [
                n("argon2-iterations", 3),
                n("argon2-memory", 65536),
                n("argon2-lanes", 4),
            ]
        });
        Some(Sealed {
            way,
            iv: plain(how, "initialisation-vector")?,
            salt: plain(key, "salt")?,
            long: num(key, "key-size").unwrap_or(16).clamp(5, 32) as usize,
            new: e
                .kid("start-key-generation")
                .is_some_and(|s| has(s, "start-key-generation-name", "sha256")),
            turns: num(key, "iteration-count")
                .unwrap_or(1024)
                .clamp(1, MOST_SPINS),
            argon,
            check: plain(e, "checksum").map(|v| {
                let new = e.at("checksum-type").is_some_and(|t| t.contains("256"));
                (new, v)
            }),
        })
    }

    fn open(&self, sealed: &[u8], password: &str) -> Option<Vec<u8>> {
        let start = if self.new {
            once::<sha2::Sha256>(&[password.as_bytes()])
        } else {
            once::<sha1::Sha1>(&[password.as_bytes()])
        };
        let mut key = vec![0; self.long];
        if let Some([turns, memory, lanes]) = self.argon {
            let most = argon2::Params::new(memory.min(1 << 21), turns, lanes, Some(self.long));
            argon2::Argon2::new(
                argon2::Algorithm::Argon2id,
                argon2::Version::V0x13,
                most.ok()?,
            )
            .hash_password_into(&start, &self.salt, &mut key)
            .ok()?;
        } else {
            pbkdf2::pbkdf2_hmac::<sha1::Sha1>(&start, &self.salt, self.turns, &mut key);
        }
        let mut data = sealed.to_vec();
        match self.way {
            Way::Blowfish => {
                let k: blowfish::Blowfish = KeyInit::new_from_slice(&key).ok()?;
                let mut last = *self.iv.first_chunk::<8>()?;
                for c in data.chunks_mut(8) {
                    let mut b = Array::from(last);
                    k.encrypt_block(&mut b);
                    last[..c.len()].copy_from_slice(c);
                    c.iter_mut().zip(b).for_each(|(c, b)| *c ^= b);
                }
            }
            Way::Cbc => {
                Aes::new(&key)?.blocks(&mut data, Some(&self.iv));
                let more = usize::from(*data.last()?);
                if !(1..=16).contains(&more) {
                    return None;
                }
                data.truncate(data.len().checked_sub(more)?);
            }
            Way::Gcm => {
                // 前面带着初始值，最后十六个字节是校验。
                if data.starts_with(&self.iv) {
                    data.drain(..self.iv.len());
                }
                data.truncate(data.len().checked_sub(16)?);
                Aes::new(&key)?.count(self.iv.first_chunk()?, &mut data);
            }
        }
        if let Some((new, want)) = &self.check {
            let head = &data[..data.len().min(1024)];
            let got = if *new {
                once::<sha2::Sha256>(&[head])
            } else {
                once::<sha1::Sha1>(&[head])
            };
            if got != *want {
                return None;
            }
        }
        if data.starts_with(b"PK\x03\x04") {
            return Some(data);
        }
        let mut out = Vec::new();
        flate2::read::DeflateDecoder::new(&data[..])
            .read_to_end(&mut out)
            .ok()?;
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_opens_with_the_password() {
        macro_rules! file {
            ($n:literal) => {
                include_bytes!(concat!("../../tests/data/locked/", $n)).as_slice()
            };
        }
        let all = [
            file!("blowfish.ods"),
            file!("cbc.ods"),
            file!("gcm.ods"),
            file!("agile.xlsx"),
        ];
        let old = [file!("short.xls"), file!("word.doc")];
        for b in all {
            assert!(keys::is_locked(&unlock(b).unwrap_err()));
        }
        for b in old {
            let e = super::super::old::convert(b).err();
            assert!(e.is_some_and(|e| keys::is_locked(&e)));
        }
        keys::remember("密码 1");
        for b in all {
            let zip = unlock(b).unwrap().unwrap();
            assert!(unlock(&zip).unwrap().is_none());
            let p = Package::open(zip).unwrap();
            let main = ["content.xml", "xl/worksheets/sheet1.xml"];
            assert!(
                main.iter()
                    .filter_map(|n| p.text(n))
                    .any(|t| t.contains("42"))
            );
        }
        let book = super::super::old::convert(old[0]).unwrap();
        let mut parts = book.files().filter_map(|n| book.text(n));
        assert!(parts.any(|t| t.contains("<v>42</v>")));
        let doc = super::super::old::convert(old[1]).unwrap();
        let text = doc.text("word/document.xml").unwrap();
        assert!(text.contains("加了密的一段话"), "{text}");
        keys::forget("密码 1");
        assert!(unlock(all[3]).is_err());
    }

    #[test]
    fn office_2007_key() {
        let hex = |s: &str| -> Vec<u8> {
            (0..s.len() / 2)
                .map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap())
                .collect()
        };
        let salt = hex("e88266490c5bd1eebd2b4394e3f830ef");
        let test = hex("516f732e966fac17b1c5d7d8cc36c928");
        let want = hex("2b6168dabe2911ad2bd37c1746745c14d3cf1bb140a48f4e6f3d23880872b16a");
        let a = Api {
            aes: true,
            long: 16,
            salt: &salt,
            test: &test,
            want: &want,
        };
        assert_eq!(
            a.aes_key("Password1234_"),
            Some(hex("40b13a71f90b966e375408f2d181a1aa"))
        );
        assert_eq!(a.aes_key("Password1234"), None);
    }

    #[test]
    fn rc4_and_xor() {
        let mut b = b"Plaintext".to_vec();
        rc4(b"Key", &mut b);
        assert_eq!(b, [0xBB, 0xF3, 0x16, 0xE8, 0xD9, 0x40, 0xAF, 0x0A, 0xD3]);
        // 保护工作表用的也是这个校验，“test” 是 CBEB。
        assert_eq!(xor_check(b"test"), 0xCBEB);
        assert_eq!((xor_key(b"test"), xor_key(b"hello")), (0x1FC6, 0xD26E));
        assert_eq!(narrow("ab中"), [b'a', b'b', 0x2D]);
    }

    /// Word 6.0 的：开头 52 个字节以外都加密。
    #[test]
    fn an_xor_document() {
        use super::super::old;
        let mut d = old::word6::tests::sample();
        d[0x0B] |= 1;
        let lock = u32::from(xor_key(b"word six")) << 16 | u32::from(xor_check(b"word six"));
        d[0x0E..0x12].copy_from_slice(&lock.to_le_bytes());
        Xor::new(b"word six", 7).word(&mut d, 52);
        let d = old::compound("WordDocument", &d);
        assert!(old::convert(&d).is_err_and(|e| keys::is_locked(&e)));
        keys::remember("word six");
        let doc = old::convert(&d).unwrap().text("word/document.xml").unwrap();
        keys::forget("word six");
        assert!(doc.contains(">in the box<"), "{doc}");
    }

    /// 用同一个办法倒着做一份，再解开。
    #[test]
    fn an_xor_workbook() {
        let x = Xor::new(b"hello", 2);
        let rec =
            |id: u16, d: &[u8]| [&id.to_le_bytes(), &(d.len() as u16).to_le_bytes(), d].concat();
        let lock = [0, 0, 0x6E, 0xD2, 0x4A, 0xC7];
        let plain = [
            rec(0x809, &[0, 6, 5, 0]),
            rec(0x2F, &lock),
            rec(0x85, b"\x10\0\0\0name"),
            rec(0xFC, b"some words"),
        ];
        let all = plain.concat();
        let mut sealed = all.clone();
        let mut at = 0;
        for (r, bare) in plain.iter().zip([4, 6, 4, 0]) {
            let end = at + r.len();
            for (i, b) in sealed[..end].iter_mut().enumerate().skip(at + 4 + bare) {
                *b = (*b ^ x.0[(i + r.len() - 4) % 16]).rotate_right(3);
            }
            at = end;
        }
        assert_ne!(sealed, all);
        assert!(excel(&sealed).is_err());
        keys::remember("hello");
        assert_eq!(excel(&sealed).unwrap(), Some(all.clone()));
        keys::forget("hello");
        assert_eq!(excel(&rec(0x809, &[0, 6])).unwrap(), None);
    }
}
